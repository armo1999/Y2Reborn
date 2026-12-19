//! LibriVox: free public-domain audiobooks on the wheel. Audiobooks (and Home) > LibriVox offers
//! Search Titles, Search Authors, Popular and New Releases; a book shows its author, reader,
//! length and chapters, and Download saves its MP3s into Audiobooks, where it plays in the
//! audiobook player and keeps its place like any book.
//!
//! The screens only ask (`Effect::LibriVox`) and show what the player hands back
//! (`LibriVoxView`); fetching and downloading happen in the player's workers.
use crate::pages::{row, Page};
use crate::{keyboard, Item, RowKind, Ui};
use reborn_core::librivox::{length_words, LibriVoxRequest, LvBook};
use reborn_core::{platform::human_bytes, AppModel, Effect, Screen};

/// A download under way, or the last one's end.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LvDownload {
    pub book: LvBook,
    /// Chapters saved so far (those already on the card count).
    pub done: usize,
    pub total: usize,
    /// Bytes of the chapter being saved.
    pub bytes: u64,
    pub finished: bool,
    pub error: Option<String>,
}

impl LvDownload {
    pub fn active(&self) -> bool {
        !self.finished && self.error.is_none()
    }
    /// "12 of 27 chapters".
    pub fn progress(&self) -> String {
        format!("{} of {} chapters", self.done.min(self.total), self.total)
    }
    fn same(&self, book: &LvBook) -> bool {
        self.book.title == book.title
            && self.book.archive == book.archive
            && self.book.id == book.id
    }
}

/// LibriVox as its screens show it.
#[derive(Debug, Default)]
pub struct LibriVoxView {
    pub results: Vec<LvBook>,
    /// The opened book, with its chapters once they arrive.
    pub opened: Option<LvBook>,
    /// The opened book is already in Audiobooks, whole.
    pub on_device: bool,
    pub download: Option<LvDownload>,
    pub loading: bool,
    pub error: Option<String>,
    pub last_request: Option<LibriVoxRequest>,
}

impl LibriVoxView {
    /// A download is under way (Wi-Fi and the player stay awake for it).
    pub fn downloading(&self) -> bool {
        self.download.as_ref().is_some_and(LvDownload::active)
    }
    /// The download of the opened book, if one is under way or just ended.
    pub fn opened_download(&self) -> Option<&LvDownload> {
        let opened = self.opened.as_ref()?;
        self.download.as_ref().filter(|d| d.same(opened))
    }
    /// A request is on its way: what it replaces is cleared.
    fn asking(&mut self, request: &LibriVoxRequest) {
        self.loading = true;
        self.error = None;
        self.last_request = Some(request.clone());
        match request {
            LibriVoxRequest::Open(_) => self.on_device = false,
            _ => self.results.clear(),
        }
    }
}

impl Ui {
    /// The player's way to a book's Audiobooks page (Continue, Start Over, its chapters), once
    /// a downloaded book is in the library.
    pub fn open_book(&mut self, m: &mut AppModel, key: &str) -> Effect {
        Self::go(m, Screen::Book, key);
        Effect::LoadChapters(key.to_owned())
    }

    fn librivox_ask(
        &mut self,
        m: &mut AppModel,
        screen: Screen,
        title: &str,
        request: LibriVoxRequest,
    ) -> Effect {
        self.librivox.asking(&request);
        Self::go(m, screen, title);
        Effect::LibriVox(request)
    }

    pub(crate) fn librivox_select(&mut self, m: &mut AppModel, key: &str) -> Effect {
        let purpose = match key {
            "lv_title" => Some(keyboard::Purpose::LibriVoxTitle),
            "lv_author" => Some(keyboard::Purpose::LibriVoxAuthor),
            _ => None,
        };
        if let Some(purpose) = purpose {
            self.keyboard = Some(keyboard::Keyboard::new(purpose, String::new()));
            return Effect::None;
        }
        match key {
            "lv_popular" => {
                return self.librivox_ask(
                    m,
                    Screen::LibriVoxResults,
                    "Popular",
                    LibriVoxRequest::Popular,
                )
            }
            "lv_new" => {
                return self.librivox_ask(
                    m,
                    Screen::LibriVoxResults,
                    "New Releases",
                    LibriVoxRequest::New,
                )
            }
            "lv_back" => {
                Self::back(m);
                return Effect::None;
            }
            "lv_retry" => {
                let Some(request) = self.librivox.last_request.clone() else {
                    return Effect::None;
                };
                self.librivox.asking(&request);
                return Effect::LibriVox(request);
            }
            "lv_progress" => {
                let Some(d) = self.librivox.download.clone() else {
                    return Effect::None;
                };
                self.librivox.opened = Some(d.book.clone());
                self.librivox.loading = false;
                self.librivox.error = None;
                self.librivox.on_device = d.finished;
                Self::go(m, Screen::LibriVoxBook, &d.book.title);
                return Effect::None;
            }
            "lv_download" => {
                if self.librivox.downloading() && self.librivox.opened_download().is_none() {
                    self.flash("Wait for the book being downloaded to finish");
                    return Effect::None;
                }
                return Effect::LibriVox(LibriVoxRequest::Download);
            }
            "lv_cancel" => return Effect::LibriVox(LibriVoxRequest::CancelDownload),
            "lv_play" => return Effect::LibriVox(LibriVoxRequest::Play),
            _ => {}
        }
        if let Some(i) = key
            .strip_prefix("lv_book:")
            .and_then(|i| i.parse::<usize>().ok())
        {
            let Some(book) = self.librivox.results.get(i).cloned() else {
                return Effect::None;
            };
            self.librivox.opened = Some(book.clone());
            return self.librivox_ask(
                m,
                Screen::LibriVoxBook,
                &book.title,
                LibriVoxRequest::Open(i),
            );
        }
        Effect::None
    }

    /// A search keyboard closed with Search.
    pub(crate) fn librivox_search(
        &mut self,
        m: &mut AppModel,
        text: String,
        by_author: bool,
    ) -> Effect {
        let text = text.trim().to_owned();
        if text.is_empty() {
            self.flash("Type something to look for");
            return Effect::None;
        }
        self.keyboard = None;
        let title = format!("“{text}”");
        let request = if by_author {
            LibriVoxRequest::SearchAuthor(text)
        } else {
            LibriVoxRequest::SearchTitle(text)
        };
        self.librivox_ask(m, Screen::LibriVoxResults, &title, request)
    }
}

fn waiting(v: &LibriVoxView) -> Option<Page> {
    if v.loading {
        return Some(
            Page::hero("Loading…", "Asking LibriVox.").with_rows(vec![row("Back", "lv_back", "")]),
        );
    }
    v.error.as_ref().map(|error| {
        Page::hero("Couldn't Load This", error).with_rows(vec![
            row("Try Again", "lv_retry", ""),
            row("Back", "lv_back", ""),
        ])
    })
}

/// LibriVox's menu.
pub(crate) fn menu(ui: &Ui) -> Page {
    let mut rows = vec![];
    if let Some(d) = &ui.librivox.download {
        let (label, detail) = match (&d.error, d.finished) {
            (Some(_), _) => ("Download Stopped", d.book.title.clone()),
            (None, true) => ("Downloaded", d.book.title.clone()),
            (None, false) => (
                "Downloading",
                format!("{} · {}", d.book.title, d.progress()),
            ),
        };
        rows.push(row(label, "lv_progress", detail).with_kind(RowKind::Chevron));
    }
    rows.extend([
        row(
            "Search Titles",
            "lv_title",
            "Titles starting with your words",
        )
        .with_kind(RowKind::Chevron),
        row("Search Authors", "lv_author", "By the author's last name").with_kind(RowKind::Chevron),
        row("Popular", "lv_popular", "Most downloaded").with_kind(RowKind::Chevron),
        row("New Releases", "lv_new", "Just finished by LibriVox").with_kind(RowKind::Chevron),
    ]);
    let mut page = Page::rows(rows);
    page.status = Some("Free public-domain audiobooks read by volunteers.".into());
    page
}

/// A search's or a list's books.
pub(crate) fn results(ui: &Ui) -> Page {
    let v = &ui.librivox;
    if let Some(page) = waiting(v) {
        return page;
    }
    if v.results.is_empty() {
        return Page::hero(
            "No Books Found",
            "Titles are matched from their first word, authors by last name.",
        )
        .with_rows(vec![row("Back", "lv_back", "")]);
    }
    Page::rows(
        v.results
            .iter()
            .enumerate()
            .map(|(i, b)| {
                row(&b.title, &format!("lv_book:{i}"), b.detail()).with_kind(RowKind::Chevron)
            })
            .collect(),
    )
}

/// The download row of the opened book: Download, its progress, or Play once it's saved.
fn download_rows(v: &LibriVoxView, book: &LvBook) -> Vec<Item> {
    match v.opened_download() {
        Some(d) if d.active() => {
            let detail = if d.bytes > 0 {
                format!("{} · {}", d.progress(), human_bytes(d.bytes))
            } else {
                d.progress()
            };
            vec![
                row("Downloading…", "lv_progress_here", detail),
                row("Stop Download", "lv_cancel", "Saved chapters stay"),
            ]
        }
        Some(d) if d.error.is_some() && !v.on_device => vec![row(
            "Resume Download",
            "lv_download",
            d.error.clone().unwrap_or_default(),
        )],
        _ if v.on_device => vec![row("Play", "lv_play", "In Audiobooks")],
        _ => vec![row(
            "Download",
            "lv_download",
            format!("About {}", human_bytes(book.estimated_bytes())),
        )],
    }
}

/// The opened book: its facts, Download (or its progress, or Play) and its chapters.
pub(crate) fn book(ui: &Ui) -> Page {
    let v = &ui.librivox;
    let Some(book) = &v.opened else {
        return Page::hero("No Book", "Pick a book first.")
            .with_rows(vec![row("Back", "lv_back", "")]);
    };
    // A book being downloaded is shown as it is, without asking again.
    if v.opened_download().is_none() {
        if let Some(page) = waiting(v) {
            return page;
        }
    }
    let mut page = Page::rows(download_rows(v, book));
    if !book.author.is_empty() {
        page.facts.push(("By".into(), book.author.clone()));
    }
    if !book.reader.is_empty() {
        page.facts.push(("Read by".into(), book.reader.clone()));
    }
    let length = [
        length_words(book.total_secs),
        crate::components::count(book.chapter_count(), "chapter", "chapters"),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    page.facts.push(("Length".into(), length));
    page.rows
        .extend(book.sections.iter().enumerate().map(|(i, s)| {
            let label = if s.title.is_empty() {
                format!("Chapter {}", i + 1)
            } else {
                format!("{}. {}", i + 1, s.title)
            };
            row(
                &label,
                &format!("lv_chapter:{i}"),
                reborn_core::remote_library::length_text(s.secs * 1000),
            )
        }));
    page
}

#[cfg(test)]
#[path = "librivox_tests.rs"]
mod tests;
