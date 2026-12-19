//! LibriVox on the player: the screens' requests fetched in workers, and a book's MP3s saved
//! into an Audiobooks folder, after which a library scan adds it to Audiobooks and it plays in
//! the audiobook player like any book (its place is kept the same way).
//!
//! One download runs at a time. Chapters are saved one after another as `NN - Title.mp3` in
//! `Audiobooks/<Title> - <Author>/` on the SD card when it has room, else Internal Storage;
//! a chapter already there is skipped, so a stopped download resumes where it ended.
use crate::*;
use reborn_core::librivox::{self as lv, LibriVoxRequest, LvBook};
use reborn_platform::librivox::{self as net, download, fetch_json, write_error};
use reborn_ui::librivox::LvDownload;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};

/// Room left free on the card beyond the book.
const SPARE_BYTES: u64 = 64 * 1024 * 1024;
/// How long Play waits for the scan to bring a downloaded book into Audiobooks.
const PLAY_WAIT: Duration = Duration::from_secs(90);

enum Reply {
    Books(u64, Result<Vec<LvBook>, String>),
    Opened(u64, Result<LvBook, String>),
    /// Chapters saved, of all; bytes of the chapter under way.
    Progress(usize, usize, u64),
    Finished(PathBuf),
    Failed(String),
}

struct State {
    replies: (Sender<Reply>, Receiver<Reply>),
    sequence: u64,
    cancel: Option<Arc<AtomicBool>>,
    /// A downloaded book Play waits for, until the scan brings it in.
    play: Option<(PathBuf, Instant)>,
    play_checked: Option<Instant>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            replies: channel(),
            sequence: 0,
            cancel: None,
            play: None,
            play_checked: None,
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Words of a title search to try: as typed, and with "The" before them, since many titles
/// start with it and the API matches from the start.
fn title_tries(words: &str) -> Vec<String> {
    let words = words.trim();
    let lower = words.to_lowercase();
    if ["the ", "a ", "an "].iter().any(|a| lower.starts_with(a)) {
        vec![words.to_owned()]
    } else {
        vec![words.to_owned(), format!("The {words}")]
    }
}

fn books_from(url: &str) -> Result<Vec<LvBook>, String> {
    net::parse_feed(&fetch_json(url)?)
}

fn search_titles(words: &str) -> Result<Vec<LvBook>, String> {
    let mut found: Vec<LvBook> = vec![];
    for words in title_tries(words) {
        for book in books_from(&net::title_url(&words))? {
            if !found.iter().any(|b| b.id == book.id) {
                found.push(book);
            }
        }
    }
    Ok(found)
}

/// The opened book with its chapters: from LibriVox by its number, or from archive.org's file
/// list (with its LibriVox entry, found by the exact title, for the readers).
fn open(book: &LvBook) -> Result<LvBook, String> {
    if !book.id.is_empty() {
        if let Some(full) = books_from(&net::book_url(&book.id))?
            .into_iter()
            .find(|b| !b.sections.is_empty())
        {
            return Ok(full);
        }
    }
    if book.archive.is_empty() {
        return Err("LibriVox has no files for this book yet".into());
    }
    if let Ok(entries) = books_from(&net::exact_title_url(&book.title)) {
        if let Some(entry) = net::matching(&entries, &book.archive) {
            return Ok(entry.clone());
        }
    }
    let mut found = net::parse_archive(
        &fetch_json(&net::archive_url(&book.archive))?,
        &book.archive,
    )?;
    if found.title.is_empty() {
        found.title = book.title.clone();
    }
    if found.author.is_empty() {
        found.author = book.author.clone();
    }
    found.reader = "LibriVox volunteers".into();
    Ok(found)
}

/// The Audiobooks folder of a storage root: one already there in any case, else "Audiobooks".
fn audiobooks_dir(root: &Path) -> PathBuf {
    std::fs::read_dir(root)
        .ok()
        .and_then(|entries| {
            entries.flatten().find_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (name.eq_ignore_ascii_case("audiobooks") && e.path().is_dir()).then(|| e.path())
            })
        })
        .unwrap_or_else(|| root.join("Audiobooks"))
}

/// Chapters of `book` already saved whole in `folder`.
fn saved_chapters(book: &LvBook, folder: &Path) -> usize {
    let count = book.sections.len();
    book.sections
        .iter()
        .enumerate()
        .filter(|(i, s)| folder.join(lv::file_name(*i, count, s)).is_file())
        .count()
}

/// Save every chapter not saved yet, telling the player as it goes.
fn download_book(book: LvBook, folder: PathBuf, cancel: Arc<AtomicBool>, reply: Sender<Reply>) {
    let count = book.sections.len();
    if let Err(e) = std::fs::create_dir_all(&folder) {
        let _ = reply.send(Reply::Failed(write_error(&e)));
        return;
    }
    let mut done = saved_chapters(&book, &folder);
    let _ = reply.send(Reply::Progress(done, count, 0));
    for (i, section) in book.sections.iter().enumerate() {
        let dest = folder.join(lv::file_name(i, count, section));
        if dest.is_file() {
            continue;
        }
        let tell = reply.clone();
        if let Err(error) = download(&section.url, &dest, &cancel, |bytes| {
            let _ = tell.send(Reply::Progress(done, count, bytes));
        }) {
            let _ = reply.send(Reply::Failed(error));
            return;
        }
        done += 1;
        let _ = reply.send(Reply::Progress(done, count, 0));
    }
    let _ = reply.send(Reply::Finished(folder));
}

impl Runtime {
    /// Where `book` is or would be saved: a root that has its folder already, else the SD
    /// card, else Internal Storage.
    fn librivox_folders(&self, book: &LvBook) -> Vec<PathBuf> {
        let name = lv::folder_name(book);
        // The SD cards first (`storage_roots` lists Internal Storage first).
        let mut roots = self.storage_roots();
        roots.rotate_left(1);
        roots
            .into_iter()
            .map(|root| audiobooks_dir(&root).join(&name))
            .collect()
    }

    /// The folder holding `book` whole, if one does.
    fn librivox_saved(&self, book: &LvBook) -> Option<PathBuf> {
        if book.sections.is_empty() {
            return None;
        }
        self.librivox_folders(book)
            .into_iter()
            .find(|f| saved_chapters(book, f) == book.sections.len())
    }

    fn librivox_spawn(
        &mut self,
        work: impl FnOnce(u64) -> Reply + Send + 'static,
    ) -> Result<(), String> {
        let (reply, sequence) = STATE.with_borrow_mut(|s| {
            s.sequence += 1;
            (s.replies.0.clone(), s.sequence)
        });
        std::thread::Builder::new()
            .name("librivox".into())
            .spawn(move || {
                let _ = reply.send(work(sequence));
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub(crate) fn librivox(&mut self, request: LibriVoxRequest) -> Result<(), String> {
        match request {
            LibriVoxRequest::SearchTitle(words) => {
                self.librivox_spawn(move |n| Reply::Books(n, search_titles(&words)))
            }
            LibriVoxRequest::SearchAuthor(words) => {
                self.librivox_spawn(move |n| Reply::Books(n, books_from(&net::author_url(&words))))
            }
            LibriVoxRequest::Popular => self.librivox_spawn(|n| {
                Reply::Books(
                    n,
                    fetch_json(&net::popular_url()).and_then(|b| net::parse_popular(&b)),
                )
            }),
            LibriVoxRequest::New => self.librivox_spawn(|n| {
                Reply::Books(
                    n,
                    books_from(&net::new_url()).map(|mut b| {
                        b.truncate(lv::PAGE);
                        b
                    }),
                )
            }),
            LibriVoxRequest::Open(i) => {
                let book = self
                    .ui
                    .librivox
                    .results
                    .get(i)
                    .cloned()
                    .ok_or("This book is gone")?;
                self.librivox_spawn(move |n| Reply::Opened(n, open(&book)))
            }
            LibriVoxRequest::Download => self.librivox_download(),
            LibriVoxRequest::CancelDownload => {
                if let Some(cancel) = STATE.with_borrow(|s| s.cancel.clone()) {
                    cancel.store(true, Ordering::Relaxed);
                }
                Ok(())
            }
            LibriVoxRequest::Play => self.librivox_play(),
        }
    }

    fn librivox_download(&mut self) -> Result<(), String> {
        let book = self
            .ui
            .librivox
            .opened
            .clone()
            .filter(|b| !b.sections.is_empty())
            .ok_or("This book's chapters haven't arrived yet")?;
        if STATE.with_borrow(|s| s.cancel.is_some()) {
            return Err("Wait for the book being downloaded to finish".into());
        }
        let folders = self.librivox_folders(&book);
        let need = book.estimated_bytes() + SPARE_BYTES;
        let folder = folders
            .iter()
            .find(|f| f.is_dir())
            .or_else(|| {
                folders.iter().find(|f| {
                    let root = f.parent().and_then(Path::parent).unwrap_or(f);
                    reborn_platform::free_bytes(root).is_ok_and(|free| free >= need)
                })
            })
            .cloned()
            .ok_or_else(|| {
                format!(
                    "Not enough room: this book needs about {}",
                    reborn_core::platform::human_bytes(book.estimated_bytes())
                )
            })?;
        let cancel = Arc::new(AtomicBool::new(false));
        let reply = STATE.with_borrow_mut(|s| {
            s.cancel = Some(cancel.clone());
            s.replies.0.clone()
        });
        self.ui.librivox.download = Some(LvDownload {
            total: book.sections.len(),
            book: book.clone(),
            ..Default::default()
        });
        self.log.emit(
            Level::Info,
            "library",
            "librivox_download_started",
            "LibriVox book download started",
            None,
            json!({"chapters": book.sections.len(), "folder": folder}),
        );
        let started = std::thread::Builder::new()
            .name("librivox-download".into())
            .spawn(move || download_book(book, folder, cancel, reply));
        if let Err(e) = started {
            STATE.with_borrow_mut(|s| s.cancel = None);
            self.ui.librivox.download = None;
            return Err(e.to_string());
        }
        self.dirty.mark_render();
        Ok(())
    }

    /// Open the downloaded book in Audiobooks; right after a download the scan may still be
    /// adding it, so Play waits for it a while.
    fn librivox_play(&mut self) -> Result<(), String> {
        let book = self.ui.librivox.opened.clone().ok_or("Pick a book first")?;
        let folder = self
            .librivox_saved(&book)
            .ok_or("This book isn't on the player yet")?;
        if !self.librivox_open_book(&folder) {
            STATE.with_borrow_mut(|s| s.play = Some((folder, Instant::now())));
            if !self.model.library.scanning {
                self.librivox_scan();
            }
            self.ui.flash("Adding the book to Audiobooks…");
        }
        Ok(())
    }

    /// Show the book whose files are in `folder` on its Audiobooks page; false while the
    /// library doesn't hold it yet.
    fn librivox_open_book(&mut self, folder: &Path) -> bool {
        let tracks = &self.model.library.tracks;
        if !tracks.iter().any(|t| t.path.starts_with(folder)) {
            return false;
        }
        let Some(key) = reborn_core::books::books(tracks)
            .into_iter()
            .find(|b| {
                b.parts
                    .first()
                    .is_some_and(|&i| tracks[i].path.starts_with(folder))
            })
            .map(|b| b.key)
        else {
            return false;
        };
        let effect = self.ui.open_book(&mut self.model, &key);
        if let Err(error) = self.effect(effect) {
            self.ui.flash(error);
        }
        self.dirty.mark_both();
        true
    }

    fn librivox_scan(&mut self) {
        self.model.apply(Event::LibraryScanStarted);
        if let Err(error) = self.scanner.scan(self.model.sources.clone()) {
            self.model.apply(Event::LibraryScanFailed(error.clone()));
            self.fail("scanner", error);
        }
    }

    /// Answers from the workers, the download's progress and a Play waiting for the scan.
    pub(crate) fn librivox_tick(&mut self) {
        let replies: Vec<Reply> = STATE.with_borrow(|s| s.replies.1.try_iter().collect());
        for reply in replies {
            self.librivox_reply(reply);
        }
        let waiting = STATE.with_borrow(|s| {
            s.play.clone().filter(|_| {
                s.play_checked
                    .is_none_or(|at| at.elapsed() >= Duration::from_secs(1))
            })
        });
        if let Some((folder, since)) = waiting {
            STATE.with_borrow_mut(|s| s.play_checked = Some(Instant::now()));
            if self.librivox_open_book(&folder) {
                STATE.with_borrow_mut(|s| s.play = None);
            } else if since.elapsed() > PLAY_WAIT && !self.model.library.scanning {
                STATE.with_borrow_mut(|s| s.play = None);
                self.ui
                    .flash("The book isn't in Audiobooks yet. Try Scan for Music in Settings.");
                self.dirty.mark_render();
            }
        }
    }

    fn librivox_reply(&mut self, reply: Reply) {
        let current = STATE.with_borrow(|s| s.sequence);
        match reply {
            Reply::Books(n, _) | Reply::Opened(n, _) if n != current => return,
            Reply::Books(_, answer) => {
                let v = &mut self.ui.librivox;
                v.loading = false;
                match answer {
                    Ok(books) => v.results = books,
                    Err(error) => v.error = Some(error),
                }
            }
            Reply::Opened(_, answer) => {
                self.ui.librivox.loading = false;
                match answer {
                    Ok(book) => {
                        self.ui.librivox.on_device = self.librivox_saved(&book).is_some();
                        self.ui.librivox.opened = Some(book);
                    }
                    Err(error) => self.ui.librivox.error = Some(error),
                }
            }
            Reply::Progress(done, total, bytes) => {
                if let Some(d) = self.ui.librivox.download.as_mut() {
                    (d.done, d.total, d.bytes) = (done, total, bytes);
                }
            }
            Reply::Finished(folder) => {
                STATE.with_borrow_mut(|s| s.cancel = None);
                let mut title = String::new();
                if let Some(d) = self.ui.librivox.download.as_mut() {
                    d.finished = true;
                    d.done = d.total;
                    d.bytes = 0;
                    title = d.book.title.clone();
                }
                if self.ui.librivox.opened_download().is_some() {
                    self.ui.librivox.on_device = true;
                }
                self.log.emit(
                    Level::Info,
                    "library",
                    "librivox_download_finished",
                    "LibriVox book downloaded",
                    None,
                    json!({"folder": folder}),
                );
                self.librivox_scan();
                self.ui.flash(format!("“{title}” is in Audiobooks"));
            }
            Reply::Failed(error) => {
                STATE.with_borrow_mut(|s| s.cancel = None);
                let stopped = error == "Stopped";
                if let Some(d) = self.ui.librivox.download.as_mut() {
                    d.bytes = 0;
                    d.error = Some(if stopped {
                        "Stopped. Saved chapters stay.".into()
                    } else {
                        error.clone()
                    });
                }
                self.log.emit(
                    Level::Warn,
                    "library",
                    "librivox_download_stopped",
                    "LibriVox book download stopped",
                    None,
                    json!({"error": error}),
                );
                // Chapters saved so far play already.
                self.librivox_scan();
                if !stopped {
                    self.ui.flash(error);
                }
            }
        }
        self.dirty.mark_render();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_search_also_tries_the_title_with_the() {
        assert_eq!(title_tries(" pride "), ["pride", "The pride"]);
        assert_eq!(title_tries("The Time Machine"), ["The Time Machine"]);
        assert_eq!(title_tries("a tale"), ["a tale"]);
    }

    #[test]
    fn saved_chapters_and_the_audiobooks_folder_are_found_on_the_card() {
        let root = std::env::temp_dir().join(format!("reborn-lv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("audiobooks")).unwrap();
        assert_eq!(audiobooks_dir(&root), root.join("audiobooks"));
        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(audiobooks_dir(&empty), empty.join("Audiobooks"));
        let book = LvBook {
            title: "Emma".into(),
            sections: (0..3)
                .map(|i| lv::LvSection {
                    number: i + 1,
                    title: format!("Chapter {}", i + 1),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let folder = root.join("audiobooks").join(lv::folder_name(&book));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(saved_chapters(&book, &folder), 0);
        std::fs::write(folder.join("01 - Chapter 1.mp3"), b"x").unwrap();
        std::fs::write(folder.join("02 - Chapter 2.part"), b"x").unwrap();
        assert_eq!(
            saved_chapters(&book, &folder),
            1,
            "a part file isn't a chapter"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
