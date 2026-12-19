//! Navigation identities shared by the model and the UI.
use serde::{Deserialize, Serialize};
/// Every user-facing route. The tree is documented in
/// `docs/ui/REBORN-PRODUCT-NAVIGATION-V2.md`; Diagnostics is the only
/// technical subtree and is reached through Settings → System.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Screen {
    #[default]
    #[serde(alias = "main")]
    Home,
    Music,
    Artists,
    Albums,
    /// Genres from the files' tags; each opens its albums.
    Genres,
    Tracks,
    Folders,
    Album,
    Artist,
    NowPlaying,
    Lyrics,
    /// Settings → System → Software Update → What's New (Y2Linux #128).
    WhatsNew,
    Queue,
    TrackInfo,
    Settings,
    Wifi,
    Bluetooth,
    PcTransfer,
    SettingsAudio,
    Equalizer,
    SettingsPlayback,
    /// Crossfade length picker.
    Crossfade,
    /// Left/right balance picker.
    Balance,
    /// Screen-off delay picker.
    ScreenTimeout,
    /// Where music plays, and the headphone jack's settings (Settings > Sound).
    Output,
    /// Wired headphone output level picker (Settings > Sound > Output).
    HeadphoneLevel,
    /// DAC interpolation filter picker (Settings > Sound).
    DacFilter,
    /// Skin picker: the built-in look and the installed skins.
    Theme,
    /// Time zone picker (Settings > Display).
    TimeZone,
    /// The date and time set by hand (Settings > Display, #53).
    DateTime,
    /// Which Music lists also stand on Home (Settings > Customize).
    HomeMenu,
    SettingsLibrary,
    SettingsDisplay,
    /// How Reborn behaves: wrap-around lists, Home Menu, Album View.
    Customize,
    /// The audiobooks: in progress first, then new, then finished.
    Audiobooks,
    /// One audiobook (`navigation.filter` is its key): buttons and chapters.
    Book,
    /// The library's films (video files), each opened on Now Playing.
    Videos,
    SettingsSystem,
    Battery,
    Sleep,
    Storage,
    Update,
    About,
    Maintenance,
    Diagnostics,
    /// One Diagnostics section; the navigation filter holds its id.
    DiagnosticSection,
    /// A full-length value; the navigation filter holds label and text.
    ValueDetail,
    TextEntry,
    Pairing,
    /// Internet radio: favorites, own stations, the directory, search.
    Radio,
    /// A list of stations (the list's title is in the navigation filter).
    RadioStations,
    /// Countries or genres of the station directory.
    RadioCategories,
    /// Library search results; the navigation filter holds the search text.
    Search,
    /// One station's details (logo, country, language, genres, format).
    RadioInfo,
    /// Spotify: sign-in, Search, Playlists, Liked Songs.
    Spotify,
    /// A list of Spotify songs, playlists or albums (its title is in the navigation filter).
    SpotifyList,
    /// The songs of a Spotify playlist or album (its name is in the navigation filter).
    SpotifyTracks,
    /// Settings > Wi-Fi > Sign In: the connected network's sign-in page.
    WifiPortal,
    /// A Spotify artist's albums and singles (the artist's name is in the navigation filter).
    SpotifyArtist,
    /// Remote Library: Search and All Albums of a home server's catalog.
    RemoteLibrary,
    /// A Remote Library search's albums and songs.
    RemoteResults,
    /// A Remote Library album's songs.
    RemoteAlbum,
    /// LibriVox: search, Popular and New Releases of free audiobooks to download.
    LibriVox,
    /// A LibriVox search's or list's books.
    LibriVoxResults,
    /// A LibriVox book: its length, reader and chapters, and its download.
    LibriVoxBook,
    /// Games: Snake, Tears of Mithras and Shardfall.
    Games,
    /// The Snake game.
    Snake,
    /// Tears of Mithras, the tower defence game.
    Mithras,
    /// Shardfall, the match-three game.
    Shardfall,
    /// Gym: workout templates and the workout being logged.
    Gym,
    /// Wikipedia: Search, Random Article and the article being read.
    Wikipedia,
    /// A Wikipedia search's articles (the search's words are in the navigation filter).
    WikiResults,
    /// The article being read, on the wheel.
    WikiArticle,
    /// The article's sections, to jump to one.
    WikiSections,
    /// Every playlist file, Favorites first.
    Playlists,
    /// Settings > Last.fm: sign-in, scrobbling and the scrobbler log.
    LastFm,
    /// One playlist; the navigation filter holds its file's path.
    Playlist,
    /// About & Updates > Error Reports; filter "info": what is sent, "save":
    /// where Save Report writes the file.
    ErrorReports,
}
