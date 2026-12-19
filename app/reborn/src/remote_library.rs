//! Remote Library on the player: the screens' requests run against a `MediaLibraryProvider`, and
//! a song plays from the file the provider names, so Now Playing, its seek bar and the buttons
//! work as for any song.
//!
//! Today the provider is `MockCatalogProvider`: made-up albums with coloured placeholder covers,
//! and every song plays one test file from the SD card. Nothing here touches the network. A
//! provider's calls may block (a server round trip), so each runs in a worker and answers
//! through a channel; answers to older list requests are dropped.
use crate::*;
use reborn_core::remote_library::{
    queue_track, CatalogAlbum, CatalogTrack, CoverArt, MediaLibraryProvider, RemoteRequest,
    SearchResults,
};
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver, Sender};

/// Where the mock looks for its test song, in each storage root (the SD card first).
pub(crate) const PREVIEW_DIR: &str = "Remote Library";
const PREVIEW_NAMES: [&str; 6] = [
    "preview.mp3",
    "preview.flac",
    "preview.m4a",
    "preview.ogg",
    "preview.opus",
    "preview.wav",
];

// ------------------------------------------------------------------------------------- mock

struct MockAlbum {
    id: &'static str,
    title: &'static str,
    artist: &'static str,
    year: u16,
    /// The placeholder cover's colour, 0xRRGGBB.
    color: u32,
    /// Song titles and lengths in seconds.
    songs: &'static [(&'static str, u64)],
}

const CATALOG: [MockAlbum; 6] = [
    MockAlbum {
        id: "al-1",
        title: "Synthwave Demo Album",
        artist: "Test Artist 1",
        year: 2024,
        color: 0xE0457B,
        songs: &[
            ("Neon Grid", 245),
            ("Chrome Sunset", 212),
            ("Night Drive", 187),
            ("Arcade Heart", 230),
            ("Outrun the Static", 268),
            ("Afterglow", 301),
        ],
    },
    MockAlbum {
        id: "al-2",
        title: "Lo-Fi Placeholder Tapes",
        artist: "Test Artist 2",
        year: 2023,
        color: 0x3FA7A0,
        songs: &[
            ("Rainy Window", 154),
            ("Coffee Rings", 171),
            ("Tape Hiss", 139),
            ("Study Loop", 202),
        ],
    },
    MockAlbum {
        id: "al-3",
        title: "Ambient Test Signals",
        artist: "Test Artist 3",
        year: 2022,
        color: 0x5468D4,
        songs: &[
            ("Carrier Wave", 412),
            ("Low Orbit", 365),
            ("Pink Noise Garden", 298),
        ],
    },
    MockAlbum {
        id: "al-4",
        title: "Synthwave Demo Album II",
        artist: "Test Artist 1",
        year: 2025,
        color: 0xF29B38,
        songs: &[
            ("Laser Grid Reprise", 233),
            ("Midnight Mall", 219),
            ("VHS Dreams", 256),
            ("Pixel Rain", 204),
            ("Last Level", 287),
        ],
    },
    MockAlbum {
        id: "al-5",
        title: "Sample Jazz Sessions",
        artist: "Test Quartet",
        year: 2019,
        color: 0x8C6A4F,
        songs: &[
            ("Blue Placeholder", 318),
            ("Walking Bass Test", 276),
            ("Brushes", 241),
            ("Late Set", 352),
        ],
    },
    MockAlbum {
        id: "al-6",
        title: "Chiptune Fixtures",
        artist: "Test Artist 4",
        year: 2021,
        color: 0x63C35A,
        songs: &[
            ("Boot Screen", 98),
            ("Overworld", 145),
            ("Boss Theme", 162),
            ("Credits", 124),
        ],
    },
];

fn album_of(a: &MockAlbum) -> CatalogAlbum {
    CatalogAlbum {
        id: a.id.into(),
        title: a.title.into(),
        artist: a.artist.into(),
        year: a.year,
        track_count: a.songs.len() as u32,
        duration_ms: a.songs.iter().map(|(_, s)| s * 1000).sum(),
        cover_id: a.id.into(),
    }
}

fn tracks_of(a: &MockAlbum) -> impl Iterator<Item = CatalogTrack> + '_ {
    a.songs
        .iter()
        .enumerate()
        .map(|(i, (title, seconds))| CatalogTrack {
            id: format!("{}-t{}", a.id, i + 1),
            title: (*title).into(),
            artist: a.artist.into(),
            album: a.title.into(),
            album_id: a.id.into(),
            number: i as u32 + 1,
            duration_ms: seconds * 1000,
            cover_id: a.id.into(),
        })
}

/// A cover standing in for a real one: the album's colour, darker towards the bottom, with a
/// lighter diagonal band and a ring like a record's.
pub(crate) fn placeholder_cover(color: u32, side: u32) -> CoverArt {
    let [_, r, g, b] = color.to_be_bytes();
    let n = side as usize;
    let mut rgba = Vec::with_capacity(n * n * 4);
    let mid = side as f32 / 2.;
    for y in 0..n {
        for x in 0..n {
            let shade = 1. - 0.35 * y as f32 / n as f32;
            let band = (x + y) as f32 / (2 * n) as f32;
            let lift = if (0.45..0.6).contains(&band) {
                0.18
            } else {
                0.
            };
            let d = ((x as f32 - mid).powi(2) + (y as f32 - mid).powi(2)).sqrt() / mid;
            let ring = if (0.52..0.56).contains(&d) { 0.22 } else { 0. };
            let tone = |c: u8| {
                let v = f32::from(c) * shade;
                (v + (255. - v) * (lift + ring)).round().clamp(0., 255.) as u8
            };
            rgba.extend_from_slice(&[tone(r), tone(g), tone(b), 0xFF]);
        }
    }
    CoverArt { side, rgba }
}

/// Made-up albums for trying the Remote Library screens with no server and no network.
pub(crate) struct MockCatalogProvider {
    /// Folders that may hold the test song, the first that has one wins.
    preview_dirs: Vec<PathBuf>,
}

impl MockCatalogProvider {
    /// `roots`: storage roots to look in, each for a `Remote Library/preview.*` file.
    pub(crate) fn new(roots: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            preview_dirs: roots.into_iter().map(|r| r.join(PREVIEW_DIR)).collect(),
        }
    }
    fn album(&self, id: &str) -> Option<&'static MockAlbum> {
        CATALOG.iter().find(|a| a.id == id)
    }
}

impl MediaLibraryProvider for MockCatalogProvider {
    fn search_catalog(&self, query: &str) -> Result<SearchResults, String> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let matches = |fields: &[&str]| {
            let hay = fields.join(" ").to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        };
        let albums = CATALOG
            .iter()
            .filter(|a| matches(&[a.title, a.artist]))
            .map(album_of)
            .collect();
        // All Albums (no words) lists albums only.
        let tracks = if words.is_empty() {
            vec![]
        } else {
            CATALOG
                .iter()
                .flat_map(tracks_of)
                .filter(|t| matches(&[&t.title, &t.artist, &t.album]))
                .collect()
        };
        Ok(SearchResults { albums, tracks })
    }
    fn get_album_tracks(&self, album_id: &str) -> Result<Vec<CatalogTrack>, String> {
        let album = self.album(album_id).ok_or("This album is gone")?;
        Ok(tracks_of(album).collect())
    }
    fn get_local_preview_path(&self, _track_id: &str) -> Result<PathBuf, String> {
        self.preview_dirs
            .iter()
            .flat_map(|dir| PREVIEW_NAMES.iter().map(move |name| dir.join(name)))
            .find(|path| path.is_file())
            .ok_or_else(|| {
                format!(
                    "Put a song named preview.mp3 in a folder named {PREVIEW_DIR} on the SD card"
                )
            })
    }
    fn get_cover_art(&self, cover_id: &str, side: u32) -> Result<CoverArt, String> {
        let album = self.album(cover_id).ok_or("No such cover")?;
        Ok(placeholder_cover(album.color, side))
    }
}

// ---------------------------------------------------------------------------------- runtime

enum Reply {
    Results(u64, Result<SearchResults, String>),
    Tracks(u64, Result<Vec<CatalogTrack>, String>),
    /// Songs ready to queue, and the one to start at.
    Play(u64, Result<(Vec<Track>, usize, String), String>),
    Cover(u64, Result<CoverArt, String>),
}

struct State {
    provider: Option<Arc<dyn MediaLibraryProvider>>,
    replies: (Sender<Reply>, Receiver<Reply>),
    sequence: u64,
    /// The latest play asked for: an older one that answers late is dropped.
    play: u64,
    /// Covers asked for and not answered yet.
    covers: HashSet<u64>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            provider: None,
            replies: channel(),
            sequence: 0,
            play: 0,
            covers: HashSet::new(),
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// A file's own song: its length and format, read from its tags.
fn probe(path: &Path) -> Result<Track, String> {
    let cancel = reborn_media::Cancel::new()?;
    let decoder = reborn_media::Decoder::open(path, 48_000, cancel)?;
    let m = &decoder.metadata;
    Ok(Track {
        duration_ms: m.duration_ms,
        codec: m.codec.clone(),
        sample_rate: m.sample_rate,
        channels: m.channels,
        bitrate: m.bitrate,
        artwork: m.artwork,
        ..Default::default()
    })
}

/// The songs to queue for `songs`, each playing the file its provider names.
fn queueable(
    provider: &dyn MediaLibraryProvider,
    songs: &[CatalogTrack],
) -> Result<Vec<Track>, String> {
    let mut probed: Vec<(PathBuf, Track)> = vec![];
    songs
        .iter()
        .map(|song| {
            let path = provider.get_local_preview_path(&song.id)?;
            let file = match probed.iter().find(|(p, _)| *p == path) {
                Some((_, file)) => file.clone(),
                None => {
                    let file =
                        probe(&path).map_err(|_| "Couldn't open the test song".to_owned())?;
                    probed.push((path.clone(), file.clone()));
                    file
                }
            };
            Ok(queue_track(song, path, Some(&file)))
        })
        .collect()
}

/// A cover at the thumbnail size, by nearest pixel when the provider's is another size.
fn thumbnail(cover: &CoverArt) -> Option<Vec<u8>> {
    let side = reborn_graphics::THUMB_SIZE;
    let from = cover.side as usize;
    if from == 0 || cover.rgba.len() != from * from * 4 {
        return None;
    }
    if from == side {
        return Some(cover.rgba.clone());
    }
    let mut out = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let at = ((y * from / side) * from + x * from / side) * 4;
            out.extend_from_slice(&cover.rgba[at..at + 4]);
        }
    }
    Some(out)
}

impl Runtime {
    fn remote_start(&mut self) -> Arc<dyn MediaLibraryProvider> {
        if let Some(provider) = STATE.with_borrow(|s| s.provider.clone()) {
            return provider;
        }
        // The SD card first; it is looked for at its mount even before it is online.
        let mut roots: Vec<PathBuf> = self.storage_roots().into_iter().rev().collect();
        let sd = PathBuf::from("/media/sd");
        if !roots.contains(&sd) {
            roots.insert(0, sd);
        }
        let provider: Arc<dyn MediaLibraryProvider> = Arc::new(MockCatalogProvider::new(roots));
        self.ui.remote.source = "Demo Catalog · no network".into();
        STATE.with_borrow_mut(|s| s.provider = Some(provider.clone()));
        provider
    }

    /// Run `work` with the provider in a worker; its answer arrives as a `Reply`.
    fn remote_spawn(
        &mut self,
        work: impl FnOnce(&dyn MediaLibraryProvider, u64) -> Reply + Send + 'static,
        list: bool,
    ) -> Result<(), String> {
        let provider = self.remote_start();
        let (reply, sequence) = STATE.with_borrow_mut(|s| {
            if list {
                s.sequence += 1;
            }
            (s.replies.0.clone(), s.sequence)
        });
        std::thread::Builder::new()
            .name("remote-library".into())
            .spawn(move || {
                let _ = reply.send(work(provider.as_ref(), sequence));
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub(crate) fn remote_library(&mut self, request: RemoteRequest) -> Result<(), String> {
        match request {
            RemoteRequest::Search(query) => self.remote_spawn(
                move |p, n| Reply::Results(n, p.search_catalog(&query)),
                true,
            ),
            RemoteRequest::Open(i) => {
                let id = self
                    .ui
                    .remote
                    .results
                    .albums
                    .get(i)
                    .map(|a| a.id.clone())
                    .ok_or("This album is gone")?;
                self.remote_spawn(move |p, n| Reply::Tracks(n, p.get_album_tracks(&id)), true)
            }
            RemoteRequest::PlayAlbum(i) => {
                let songs = self.ui.remote.tracks.clone();
                let source = self
                    .ui
                    .remote
                    .opened
                    .as_ref()
                    .map_or_else(|| "Remote Library".into(), |a| a.title.clone());
                self.remote_play(songs, i, source)
            }
            RemoteRequest::PlayResult(i) => {
                let song = self
                    .ui
                    .remote
                    .results
                    .tracks
                    .get(i)
                    .cloned()
                    .ok_or("This song is gone")?;
                self.remote_play(vec![song], 0, "Remote Library".into())
            }
        }
    }

    fn remote_play(
        &mut self,
        songs: Vec<CatalogTrack>,
        start: usize,
        source: String,
    ) -> Result<(), String> {
        if start >= songs.len() {
            return Err("This song is gone".into());
        }
        let play = STATE.with_borrow_mut(|s| {
            s.play += 1;
            s.play
        });
        self.remote_spawn(
            move |p, _| Reply::Play(play, queueable(p, &songs).map(|t| (t, start, source))),
            false,
        )
    }

    /// Answers from the provider, and covers the last frame wanted.
    pub(crate) fn remote_tick(&mut self) {
        let wanted = self.ui.remote.take_wanted_covers();
        if !wanted.is_empty() && self.graphics.is_some() {
            for (key, cover_id) in wanted {
                let resident = self
                    .graphics
                    .as_ref()
                    .is_some_and(|g| g.thumb_resident(key));
                let asked = STATE.with_borrow_mut(|s| !s.covers.insert(key));
                if resident || asked {
                    continue;
                }
                let side = reborn_graphics::THUMB_SIZE as u32;
                let job = move |p: &dyn MediaLibraryProvider, _| {
                    Reply::Cover(key, p.get_cover_art(&cover_id, side))
                };
                if self.remote_spawn(job, false).is_err() {
                    STATE.with_borrow_mut(|s| s.covers.remove(&key));
                }
            }
        }
        let replies: Vec<Reply> = STATE.with_borrow(|s| s.replies.1.try_iter().collect());
        for reply in replies {
            self.remote_reply(reply);
        }
    }

    fn remote_reply(&mut self, reply: Reply) {
        let (current, play) = STATE.with_borrow(|s| (s.sequence, s.play));
        let r = &mut self.ui.remote;
        match reply {
            Reply::Results(n, _) | Reply::Tracks(n, _) if n != current => return,
            Reply::Play(n, _) if n != play => return,
            Reply::Results(_, answer) => {
                r.loading = false;
                match answer {
                    Ok(results) => r.results = results,
                    Err(error) => r.error = Some(error),
                }
            }
            Reply::Tracks(_, answer) => {
                r.loading = false;
                match answer {
                    Ok(tracks) => r.tracks = tracks,
                    Err(error) => r.error = Some(error),
                }
            }
            Reply::Play(_, Ok((tracks, start, source))) => {
                if let Err(error) = self.remote_queue(tracks, start, source) {
                    self.ui.flash(error);
                }
            }
            Reply::Play(_, Err(error)) => self.ui.flash(error),
            Reply::Cover(key, answer) => {
                STATE.with_borrow_mut(|s| s.covers.remove(&key));
                let round = self.ui.round_covers();
                let pixels = answer.ok().as_ref().and_then(thumbnail);
                if let (Some(mut rgba), Some(renderer)) = (pixels, self.graphics.as_mut()) {
                    if round {
                        reborn_ui::art::round_corners(&mut rgba, reborn_graphics::THUMB_SIZE);
                    }
                    let _ = renderer.upload_thumb(key, &rgba);
                }
            }
        }
        self.dirty.mark_render();
    }

    fn remote_queue(
        &mut self,
        tracks: Vec<Track>,
        start: usize,
        source: String,
    ) -> Result<(), String> {
        self.save_book();
        self.model.replace_queue(tracks, start)?;
        self.model.set_source(source, None);
        self.ui.radio.now = None;
        self.art = false;
        self.load()?;
        self.log.emit(
            Level::Info,
            "library",
            "remote_preview_started",
            "Remote Library song started from its local file",
            None,
            json!({"queued": self.model.queue.len()}),
        );
        self.dirty.mark_both();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mock_finds_albums_and_songs_by_any_word() {
        let mock = MockCatalogProvider::new([]);
        let all = mock.search_catalog("").unwrap();
        assert_eq!(all.albums.len(), CATALOG.len());
        assert!(all.tracks.is_empty(), "All Albums lists albums only");
        let synth = mock.search_catalog("SYNTHWAVE").unwrap();
        let titles: Vec<_> = synth.albums.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(titles, ["Synthwave Demo Album", "Synthwave Demo Album II"]);
        assert_eq!(synth.tracks.len(), 11, "every song of both albums");
        let drive = mock.search_catalog("night drive").unwrap();
        assert!(drive.albums.is_empty());
        assert_eq!(drive.tracks.len(), 1);
        assert_eq!(drive.tracks[0].artist, "Test Artist 1");
        assert!(mock.search_catalog("nothing like this").unwrap().is_empty());
    }

    #[test]
    fn an_album_lists_its_songs_in_order_with_their_lengths() {
        let mock = MockCatalogProvider::new([]);
        let songs = mock.get_album_tracks("al-1").unwrap();
        assert_eq!(songs.len(), 6);
        assert_eq!(
            (songs[1].number, songs[1].title.as_str()),
            (2, "Chrome Sunset")
        );
        assert_eq!(songs[1].duration_ms, 212_000);
        assert_eq!(songs[0].cover_id, "al-1");
        let album = mock.search_catalog("lo-fi").unwrap().albums.remove(0);
        assert_eq!(album.track_count, 4);
        assert_eq!(album.duration_ms, (154 + 171 + 139 + 202) * 1000);
        assert!(mock.get_album_tracks("nope").is_err());
    }

    #[test]
    fn every_song_plays_the_test_file_on_the_card() {
        let root = std::env::temp_dir().join(format!("reborn-remote-{}", std::process::id()));
        let (sd, internal) = (root.join("sd"), root.join("internal"));
        let mock = MockCatalogProvider::new([sd.clone(), internal.clone()]);
        let missing = mock.get_local_preview_path("al-1-t1").unwrap_err();
        assert!(missing.contains("Remote Library"), "{missing}");
        std::fs::create_dir_all(internal.join(PREVIEW_DIR)).unwrap();
        std::fs::write(internal.join(PREVIEW_DIR).join("preview.flac"), b"x").unwrap();
        let path = mock.get_local_preview_path("al-1-t1").unwrap();
        assert_eq!(path, internal.join(PREVIEW_DIR).join("preview.flac"));
        // The SD card's wins.
        std::fs::create_dir_all(sd.join(PREVIEW_DIR)).unwrap();
        std::fs::write(sd.join(PREVIEW_DIR).join("preview.mp3"), b"x").unwrap();
        assert_eq!(
            mock.get_local_preview_path("al-3-t2").unwrap(),
            sd.join(PREVIEW_DIR).join("preview.mp3")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn covers_are_coloured_squares_at_any_size() {
        let mock = MockCatalogProvider::new([]);
        let cover = mock.get_cover_art("al-1", 64).unwrap();
        assert_eq!((cover.side, cover.rgba.len()), (64, 64 * 64 * 4));
        // Top left: the album's own colour (0xE0457B), opaque.
        assert_eq!(&cover.rgba[..4], &[0xE0, 0x45, 0x7B, 0xFF]);
        let other = mock.get_cover_art("al-2", 64).unwrap();
        assert_ne!(cover.rgba, other.rgba);
        assert!(mock.get_cover_art("missing", 64).is_err());
        let thumb = thumbnail(&cover).unwrap();
        let side = reborn_graphics::THUMB_SIZE;
        assert_eq!(thumb.len(), side * side * 4);
        assert_eq!(&thumb[..4], &cover.rgba[..4]);
        let exact = mock.get_cover_art("al-1", side as u32).unwrap();
        assert_eq!(thumbnail(&exact).unwrap(), exact.rgba);
    }
}
