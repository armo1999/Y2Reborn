//! Spotify as the screens and the player speak of it: what a list row is (a song, playlist or
//! album from Spotify's Web API) and what the Spotify screens ask for. The sound itself arrives
//! like a radio station's (`SPOTIFY_URL`), from librespot on the player.
use serde::{Deserialize, Serialize};

/// The address of the one "station" Spotify plays through: librespot's sound.
pub const SPOTIFY_URL: &str = "spotify:connect";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpotifyKind {
    #[default]
    Track,
    Playlist,
    Album,
    Artist,
}

/// One row of a Spotify list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotifyItem {
    pub kind: SpotifyKind,
    /// `spotify:track:…`, `spotify:playlist:…`, `spotify:album:…`.
    pub uri: String,
    pub id: String,
    pub name: String,
    /// Artists of a song or an album, owner of a playlist.
    pub detail: String,
    /// A song's or an album's first artist (Artists in the library lists them by it).
    #[serde(default)]
    pub artist: String,
    /// A song's album; a list's number of songs as text.
    pub extra: String,
    /// The smallest picture's https address, empty without one.
    pub image: String,
    pub duration_ms: u64,
    /// A song's album and first artist ids, for Go to Album and Go to Artist.
    #[serde(default)]
    pub album_id: String,
    #[serde(default)]
    pub artist_id: String,
}
impl SpotifyItem {
    /// One line under the name: "Artist · Album", "Owner · 42 songs".
    pub fn summary(&self) -> String {
        match (self.detail.is_empty(), self.extra.is_empty()) {
            (false, false) => format!("{} · {}", self.detail, self.extra),
            (false, true) => self.detail.clone(),
            (true, false) => self.extra.clone(),
            (true, true) => String::new(),
        }
    }
    /// The row's second line in a search, which mixes kinds: "Artist", "Album · …".
    pub fn kind_summary(&self) -> String {
        let kind = match self.kind {
            SpotifyKind::Track => return self.summary(),
            SpotifyKind::Album => "Album",
            SpotifyKind::Playlist => "Playlist",
            SpotifyKind::Artist => return "Artist".into(),
        };
        if self.detail.is_empty() {
            kind.into()
        } else {
            format!("{kind} · {}", self.detail)
        }
    }
    pub fn is_track(&self) -> bool {
        self.kind == SpotifyKind::Track
    }
    /// A song's album as a row of its own (Go to Album), when Spotify named it.
    pub fn album_item(&self) -> Option<SpotifyItem> {
        (!self.album_id.is_empty()).then(|| SpotifyItem {
            kind: SpotifyKind::Album,
            uri: format!("spotify:album:{}", self.album_id),
            id: self.album_id.clone(),
            name: self.extra.clone(),
            detail: self.detail.clone(),
            artist: self.artist.clone(),
            ..Default::default()
        })
    }
    /// A song's first artist as a row of its own (Go to Artist).
    pub fn artist_item(&self) -> Option<SpotifyItem> {
        (!self.artist_id.is_empty()).then(|| SpotifyItem {
            kind: SpotifyKind::Artist,
            uri: format!("spotify:artist:{}", self.artist_id),
            id: self.artist_id.clone(),
            name: self.artist.clone(),
            ..Default::default()
        })
    }
}

/// Spotify's repeat setting: off, the whole playlist or album, or the one song.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpotifyRepeat {
    #[default]
    Off,
    All,
    One,
}
impl SpotifyRepeat {
    /// Spotify's own word for it (`repeat_state`).
    pub fn api(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::All => "context",
            Self::One => "track",
        }
    }
    pub fn from_api(word: &str) -> Self {
        match word {
            "context" => Self::All,
            "track" => Self::One,
            _ => Self::Off,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::All => "All",
            Self::One => "One",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// What the Spotify screens ask the player for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpotifyRequest {
    /// Show the sign-in code (starts the little sign-in page on the player).
    SignIn,
    CancelSignIn,
    /// Link the player's speaker (librespot) to the account, without Connect's discovery.
    LinkSpeaker,
    SignOut,
    Playlists,
    Liked,
    /// The albums saved in the library.
    Albums,
    Search(String),
    /// Ten more songs for the last search.
    MoreSongs,
    /// The albums and singles of the artist at this index of the list.
    Artist(usize),
    /// The artists of the library's liked songs and saved albums.
    Artists,
    /// Play the song at this index of the artist page, and the artist's songs after it.
    PlayArtistSong(usize),
    /// Open the playlist or album at this index of the list (Playlists, Liked Songs, a search).
    Open(usize),
    /// Play the song at this index of the list, and its other songs after it.
    PlayItem(usize),
    /// Play the opened playlist's or album's song at this index, and the rest after it.
    PlayTrack(usize),
    /// Play the opened playlist or album from its first song.
    PlayAll,
    /// The songs played lately, newest first.
    Recent,
    /// Play the opened playlist or album in random order.
    ShuffleOpened,
    /// Play the songs of the list (Songs) in random order.
    ShuffleList,
    /// Turn Spotify's shuffle on or off.
    SetShuffle(bool),
    /// Spotify's repeat to this.
    SetRepeat(SpotifyRepeat),
    /// Put the song after the one playing.
    Queue(SpotifyItem),
    /// Add the song to Liked Songs (true) or take it out.
    Like(SpotifyItem, bool),
    /// The albums and singles of this artist (Go to Artist).
    GoArtist(SpotifyItem),
}
