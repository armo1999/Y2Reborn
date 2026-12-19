//! Remote Library on the player: the screens' requests run against a `MediaLibraryProvider`, and
//! a song plays from the file the provider names, so Now Playing, its seek bar and the buttons
//! work as for any song.
//!
//! With `Remote Library/server.json` on the SD card or Internal Storage the provider is the
//! listener's Subsonic server (Navidrome and the like, `reborn_platform::subsonic`): each song
//! is downloaded to `Remote Library/.cache` before it plays. Without one it is
//! `MockCatalogProvider`: made-up albums with coloured placeholder covers, every song playing
//! one test file. A provider's calls may block, so each runs in a worker and answers through a
//! channel; answers to older requests are dropped. An album plays from the chosen song as soon
//! as that song is ready; the songs after it join the queue one by one as they arrive.
use crate::*;
use reborn_core::remote_library::{
    queue_track, CatalogAlbum, CatalogTrack, CoverArt, MediaLibraryProvider, RemoteRequest,
    SearchResults,
};
use reborn_platform::subsonic::{self, ServerConfig};
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver, Sender};

/// Where the mock looks for its test song, in each storage root (the SD card first).
pub(crate) const PREVIEW_DIR: &str = subsonic::FOLDER;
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

// ---------------------------------------------------------------------------------- server

/// The listener's Subsonic server, its covers decoded for the screens.
pub(crate) struct SubsonicProvider {
    client: subsonic::Client,
}

impl SubsonicProvider {
    /// `folder`: the `Remote Library` folder that holds `server.json`; downloads go in its
    /// hidden cache folder.
    pub(crate) fn new(config: ServerConfig, folder: &Path) -> Self {
        Self {
            client: subsonic::Client::new(config, folder.join(subsonic::CACHE)),
        }
    }
}

/// `rgba`, `w` × `h`, in the middle of a black square of `side`.
fn square(w: u32, h: u32, rgba: &[u8], side: u32) -> Vec<u8> {
    let n = side as usize;
    let mut out = vec![0u8; n * n * 4];
    for px in out.as_chunks_mut::<4>().0 {
        px[3] = 0xFF;
    }
    let (w, h) = (w.min(side) as usize, h.min(side) as usize);
    let (x0, y0) = ((n - w) / 2, (n - h) / 2);
    for y in 0..h {
        let from = y * w * 4;
        let to = ((y0 + y) * n + x0) * 4;
        if let (Some(src), Some(dst)) = (rgba.get(from..from + w * 4), out.get_mut(to..to + w * 4))
        {
            dst.copy_from_slice(src);
        }
    }
    out
}

impl MediaLibraryProvider for SubsonicProvider {
    fn search_catalog(&self, query: &str) -> Result<SearchResults, String> {
        self.client.search(query)
    }
    fn get_album_tracks(&self, album_id: &str) -> Result<Vec<CatalogTrack>, String> {
        self.client.album_tracks(album_id)
    }
    fn get_local_preview_path(&self, track_id: &str) -> Result<PathBuf, String> {
        self.client.song_file(track_id)
    }
    fn get_cover_art(&self, cover_id: &str, side: u32) -> Result<CoverArt, String> {
        let file = self.client.cover_file(cover_id, side)?;
        let (w, h, rgba) = reborn_media::decode_image(&file, side, side).map_err(|_| {
            let _ = std::fs::remove_file(&file);
            "Your server sent a cover that can't be shown".to_owned()
        })?;
        Ok(CoverArt {
            side,
            rgba: square(w, h, &rgba, side),
        })
    }
}

// ---------------------------------------------------------------------------------- runtime

enum Reply {
    Results(u64, Result<SearchResults, String>),
    Tracks(u64, Result<Vec<CatalogTrack>, String>),
    /// The chosen song, ready to play, and what the queue calls the list.
    Play(u64, Result<(Track, String), String>),
    /// The next song of the album being played, ready.
    Append(u64, Track),
    /// A song after the chosen one could not be had: the album stops there.
    Stopped(u64, String),
    Cover(u64, Result<CoverArt, String>),
}

/// The server file as last read, so a new or changed one is noticed.
type Seen = Option<(Result<ServerConfig, String>, PathBuf)>;

struct State {
    provider: Option<Arc<dyn MediaLibraryProvider>>,
    seen: Seen,
    /// The provider needs the network (a server, not the demo catalog).
    networked: bool,
    replies: (Sender<Reply>, Receiver<Reply>),
    sequence: u64,
    /// The latest play asked for: an older one that answers late is dropped.
    play: u64,
    /// Covers asked for and not answered yet.
    covers: HashSet<u64>,
    /// Remote Library's menu was on screen at the last tick.
    shown: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            provider: None,
            seen: None,
            networked: false,
            replies: channel(),
            sequence: 0,
            play: 0,
            covers: HashSet::new(),
            shown: false,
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

/// `song` ready to queue: its file fetched by the provider and read for its length.
fn queueable(provider: &dyn MediaLibraryProvider, song: &CatalogTrack) -> Result<Track, String> {
    let path = provider.get_local_preview_path(&song.id)?;
    let file = probe(&path).map_err(|_| "Couldn't open the song's file".to_owned())?;
    Ok(queue_track(song, path, Some(&file)))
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
    /// Storage roots to look in, the SD card first (looked for at its mount even before the
    /// player lists it).
    fn remote_roots(&self) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = self.storage_roots().into_iter().rev().collect();
        let sd = PathBuf::from("/media/sd");
        if !roots.contains(&sd) {
            roots.insert(0, sd);
        }
        roots
    }

    /// Read `server.json` again; a new, changed or removed one changes the provider.
    fn remote_refresh(&mut self) -> Arc<dyn MediaLibraryProvider> {
        let roots = self.remote_roots();
        let found = subsonic::find_config(&roots);
        let current = STATE.with_borrow(|s| s.provider.clone().filter(|_| s.seen == found));
        if let Some(provider) = current {
            return provider;
        }
        let (provider, networked, source): (Arc<dyn MediaLibraryProvider>, bool, String) =
            match &found {
                Some((Ok(config), folder)) => (
                    Arc::new(SubsonicProvider::new(config.clone(), folder)),
                    true,
                    config.name.clone(),
                ),
                Some((Err(error), _)) => (
                    Arc::new(MockCatalogProvider::new(roots)),
                    false,
                    format!("{error} · showing the demo catalog"),
                ),
                None => (
                    Arc::new(MockCatalogProvider::new(roots)),
                    false,
                    "Demo Catalog · add server.json for your server".into(),
                ),
            };
        if networked {
            self.log.emit(
                Level::Info,
                "library",
                "remote_server_configured",
                "Remote Library uses a Subsonic server",
                None,
                json!({}),
            );
        }
        self.ui.remote.source = source;
        STATE.with_borrow_mut(|s| {
            s.provider = Some(provider.clone());
            s.seen = found;
            s.networked = networked;
        });
        self.dirty.mark_render();
        provider
    }

    /// Run `work` with the provider in a worker; it answers through `send`.
    fn remote_spawn(
        &mut self,
        work: impl FnOnce(&dyn MediaLibraryProvider, &Sender<Reply>) + Send + 'static,
    ) -> Result<(), String> {
        let provider = STATE
            .with_borrow(|s| s.provider.clone())
            .unwrap_or_else(|| self.remote_refresh());
        let networked = STATE.with_borrow(|s| s.networked);
        if networked && self.ui.wifi.status == WifiStatus::Disconnected {
            return Err("Connect to Wi-Fi to reach your server".into());
        }
        let reply = STATE.with_borrow(|s| s.replies.0.clone());
        std::thread::Builder::new()
            .name("remote-library".into())
            .spawn(move || work(provider.as_ref(), &reply))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn remote_list(
        &mut self,
        work: impl FnOnce(&dyn MediaLibraryProvider, u64) -> Reply + Send + 'static,
    ) -> Result<(), String> {
        let n = STATE.with_borrow_mut(|s| {
            s.sequence += 1;
            s.sequence
        });
        let asked = self.remote_spawn(move |p, send| {
            let _ = send.send(work(p, n));
        });
        if let Err(error) = &asked {
            // The page says so in place of Loading.
            self.ui.remote.loading = false;
            self.ui.remote.error = Some(error.clone());
            self.dirty.mark_render();
        }
        Ok(())
    }

    pub(crate) fn remote_library(&mut self, request: RemoteRequest) -> Result<(), String> {
        match request {
            RemoteRequest::Search(query) => {
                self.remote_refresh();
                self.remote_list(move |p, n| Reply::Results(n, p.search_catalog(&query)))
            }
            RemoteRequest::Open(i) => {
                let id = self
                    .ui
                    .remote
                    .results
                    .albums
                    .get(i)
                    .map(|a| a.id.clone())
                    .ok_or("This album is gone")?;
                self.remote_list(move |p, n| Reply::Tracks(n, p.get_album_tracks(&id)))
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

    /// Play `songs[start]` once it is ready, then queue the songs after it as each arrives.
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
        if STATE.with_borrow(|s| s.networked) {
            self.ui.flash("Getting the song from your server…");
        }
        self.remote_spawn(move |p, send| {
            let first = queueable(p, &songs[start]).map(|t| (t, source));
            let ok = first.is_ok();
            if send.send(Reply::Play(play, first)).is_err() || !ok {
                return;
            }
            for song in &songs[start + 1..] {
                // A newer play takes over: this one stops downloading.
                if STATE_PLAY.load(std::sync::atomic::Ordering::Relaxed) != play {
                    return;
                }
                let reply = match queueable(p, song) {
                    Ok(track) => Reply::Append(play, track),
                    Err(error) => {
                        let _ = send.send(Reply::Stopped(play, error));
                        return;
                    }
                };
                if send.send(reply).is_err() {
                    return;
                }
            }
        })?;
        STATE_PLAY.store(play, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    /// Answers from the provider, and covers the last frame wanted.
    pub(crate) fn remote_tick(&mut self) {
        let shown = self.model.screen == Screen::RemoteLibrary && !self.model.screen_off;
        if shown && !STATE.with_borrow(|s| s.shown) {
            // Arriving at the menu: a server.json copied over USB shows at once.
            self.remote_refresh();
        }
        STATE.with_borrow_mut(|s| s.shown = shown);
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
                let job = move |p: &dyn MediaLibraryProvider, send: &Sender<Reply>| {
                    let _ = send.send(Reply::Cover(key, p.get_cover_art(&cover_id, side)));
                };
                if self.remote_spawn(job).is_err() {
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
            Reply::Play(n, _) | Reply::Append(n, _) | Reply::Stopped(n, _) if n != play => return,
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
            Reply::Play(_, Ok((track, source))) => {
                if let Err(error) = self.remote_queue(track, source) {
                    self.ui.flash(error);
                }
            }
            Reply::Play(_, Err(error)) => self.ui.flash(error),
            Reply::Append(_, track) => {
                // Only while the album is still what plays.
                if self.model.queue.iter().all(Track::is_remote)
                    && self.model.append_to_source(track).is_ok()
                {
                    self.upcoming_changed();
                }
            }
            Reply::Stopped(_, error) => {
                self.ui
                    .flash(format!("The rest of the album can't play: {error}"));
            }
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

    fn remote_queue(&mut self, track: Track, source: String) -> Result<(), String> {
        self.save_book();
        self.model.replace_queue(vec![track], 0)?;
        self.model.set_source(source, None);
        self.ui.radio.now = None;
        self.art = false;
        self.load()?;
        self.log.emit(
            Level::Info,
            "library",
            "remote_song_started",
            "Remote Library song started from its local file",
            None,
            json!({"server": STATE.with_borrow(|s| s.networked)}),
        );
        self.dirty.mark_both();
        Ok(())
    }
}

/// The latest play, for the worker downloading an album's songs (it runs off the main thread).
static STATE_PLAY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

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
    fn a_server_cover_sits_square_on_black() {
        // A 2×1 red picture in a 4×4 square: centred, in row 1.
        let red = [0xFF, 0, 0, 0xFF].repeat(2);
        let out = square(2, 1, &red, 4);
        assert_eq!(out.len(), 4 * 4 * 4);
        let px = |x: usize, y: usize| &out[(y * 4 + x) * 4..(y * 4 + x) * 4 + 4];
        assert_eq!(px(1, 1), [0xFF, 0, 0, 0xFF]);
        assert_eq!(px(2, 1), [0xFF, 0, 0, 0xFF]);
        assert_eq!(px(0, 0), [0, 0, 0, 0xFF]);
        assert_eq!(px(1, 2), [0, 0, 0, 0xFF]);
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
