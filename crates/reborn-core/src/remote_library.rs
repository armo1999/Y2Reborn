//! Remote Library: a self-hosted music server's catalog (OpenSubsonic or another REST API) as the
//! screens and the player speak of it. Where the catalog comes from is a `MediaLibraryProvider`;
//! the screens never see one. They ask with a `RemoteRequest`, and the player runs the provider
//! off the main loop and hands back plain records.
//!
//! A provider's calls may block (a network round trip), so the player calls them on a worker
//! thread: it must be `Send + Sync`. Errors are short sentences a listener can read.
use crate::Track;
use std::path::PathBuf;

/// `Track::source_id` of a Remote Library song in the queue. Such a song is not in the library,
/// so it is never scrobbled or counted in the play history.
pub const REMOTE_SOURCE: &str = "remote";

/// An album of the catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogAlbum {
    /// The provider's own id (a Subsonic album id).
    pub id: String,
    pub title: String,
    pub artist: String,
    /// 0 when the server does not know it.
    pub year: u16,
    pub track_count: u32,
    pub duration_ms: u64,
    /// What `get_cover_art` takes; empty without a cover.
    pub cover_id: String,
}

/// A song of the catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogTrack {
    /// The provider's own id (a Subsonic song id).
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_id: String,
    /// Its number on the album, 0 when unknown.
    pub number: u32,
    pub duration_ms: u64,
    pub cover_id: String,
}

/// What a search found: albums, then songs (Subsonic's `search3` shape).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub albums: Vec<CatalogAlbum>,
    pub tracks: Vec<CatalogTrack>,
}

impl SearchResults {
    pub fn is_empty(&self) -> bool {
        self.albums.is_empty() && self.tracks.is_empty()
    }
}

/// A cover as square RGBA pixels, `side` × `side`, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverArt {
    pub side: u32,
    pub rgba: Vec<u8>,
}

/// Where the Remote Library's catalog comes from: a stand-in with made-up albums today, a home
/// server later.
pub trait MediaLibraryProvider: Send + Sync {
    /// Albums and songs whose title, album or artist match `query`; an empty query lists
    /// every album.
    fn search_catalog(&self, query: &str) -> Result<SearchResults, String>;
    /// The songs of an album, in album order.
    fn get_album_tracks(&self, album_id: &str) -> Result<Vec<CatalogTrack>, String>;
    /// A file on the player that plays this song. A server-backed provider downloads or
    /// caches the song first; the mock points at a test file on the SD card.
    fn get_local_preview_path(&self, track_id: &str) -> Result<PathBuf, String>;
    /// The cover `cover_id`, about `side` pixels square (Subsonic's `getCoverArt` with `size`).
    fn get_cover_art(&self, cover_id: &str, side: u32) -> Result<CoverArt, String>;
}

/// What the Remote Library screens ask the player for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteRequest {
    /// Search the catalog; an empty query lists every album.
    Search(String),
    /// Open the album at this index of the results.
    Open(usize),
    /// Play the opened album's song at this index, and the rest of the album after it.
    PlayAlbum(usize),
    /// Play the song at this index of the results' songs.
    PlayResult(usize),
}

/// A Remote Library song as the queue holds it, playing the file at `path`. `file` is the
/// file's own song from the library or its tags, where its length and format come from (the
/// seek bar follows the file, not the catalog).
pub fn queue_track(song: &CatalogTrack, path: PathBuf, file: Option<&Track>) -> Track {
    let mut track = file.cloned().unwrap_or_default();
    let filename = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    track.id = -1;
    track.source_id = REMOTE_SOURCE.into();
    track.path = path;
    track.filename = filename;
    track.title = song.title.clone();
    track.artist = song.artist.clone();
    track.album = song.album.clone();
    track.album_artist = song.artist.clone();
    track.own_album_artist = None;
    track.track = song.number;
    track.online = true;
    track.book = false;
    if track.duration_ms == 0 {
        track.duration_ms = song.duration_ms;
    }
    track
}

impl Track {
    /// A Remote Library song (`REMOTE_SOURCE`).
    pub fn is_remote(&self) -> bool {
        self.source_id == REMOTE_SOURCE
    }
}

/// "3:07", "1:02:45".
pub fn length_text(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_queued_song_keeps_the_file_length_and_the_catalog_names() {
        let song = CatalogTrack {
            id: "t1".into(),
            title: "Neon Grid".into(),
            artist: "Test Artist 1".into(),
            album: "Synthwave Demo Album".into(),
            number: 2,
            duration_ms: 245_000,
            ..Default::default()
        };
        let file = Track {
            id: 42,
            source_id: "internal".into(),
            title: "preview".into(),
            duration_ms: 30_000,
            codec: "mp3".into(),
            online: true,
            ..Default::default()
        };
        let path = PathBuf::from("/media/sd/Remote Library/preview.mp3");
        let t = queue_track(&song, path.clone(), Some(&file));
        assert!(t.is_remote() && !t.is_radio() && t.id < 0);
        assert_eq!(
            (t.title.as_str(), t.artist.as_str()),
            ("Neon Grid", "Test Artist 1")
        );
        assert_eq!((t.duration_ms, t.codec.as_str()), (30_000, "mp3"));
        assert_eq!((t.path, t.filename.as_str()), (path.clone(), "preview.mp3"));
        // Without the file's own length, the catalog's stands in.
        assert_eq!(queue_track(&song, path, None).duration_ms, 245_000);
    }

    #[test]
    fn storage_changes_never_pause_a_remote_song() {
        let song = CatalogTrack {
            title: "Neon Grid".into(),
            ..Default::default()
        };
        let mut m = crate::AppModel::default();
        let path = PathBuf::from("/media/sd/Remote Library/preview.mp3");
        m.replace_queue(vec![queue_track(&song, path, None)], 0)
            .unwrap();
        m.playback = crate::PlaybackState::Playing;
        m.apply(crate::Event::SourceChanged(vec![]));
        assert_eq!(m.playback, crate::PlaybackState::Playing);
    }

    #[test]
    fn an_album_grows_as_its_songs_arrive() {
        let song = |title: &str| CatalogTrack {
            title: title.into(),
            ..Default::default()
        };
        let path = PathBuf::from("/media/sd/Remote Library/.cache/songs/a.song");
        let mut m = crate::AppModel::default();
        m.replace_queue(vec![queue_track(&song("One"), path.clone(), None)], 0)
            .unwrap();
        m.set_source("Album", None);
        m.append_to_source(queue_track(&song("Two"), path.clone(), None))
            .unwrap();
        m.append_to_source(queue_track(&song("Three"), path, None))
            .unwrap();
        let titles: Vec<_> = m.queue.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["One", "Two", "Three"]);
        assert_eq!((m.queue_position, m.queued_count()), (0, 0));
        assert_eq!(m.queue_order.len(), 3);
        let (next, _) = m.upcoming(2);
        assert_eq!(next[0].title, "Two");
    }

    #[test]
    fn lengths_read_as_minutes_and_seconds() {
        assert_eq!(length_text(187_400), "3:07");
        assert_eq!(length_text(3_765_000), "1:02:45");
        assert_eq!(length_text(0), "0:00");
    }
}
