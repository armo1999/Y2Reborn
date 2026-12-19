//! Spotify: sign-in, browsing and playback control over Spotify's Web API, and librespot's sound.
//!
//! Browsing and control use the official Web API (`https://api.spotify.com/v1`) with the
//! listener's own Spotify app (Development Mode needs Spotify Premium and allows five users per
//! app). The sound comes from librespot, a Spotify Connect receiver that Y2Linux runs as a
//! service: it writes raw PCM into a FIFO, and `Stream` hands that to the decoder as WAV, as FM
//! does with the tuner. Playing a song is therefore "ask the Web API to play it on the device
//! named like this player", then read the FIFO.
//!
//! Requests go through `curl` like Last.fm's: TLS with certificate checks, the access token and
//! every body on curl's standard input (`-K -`), never on its command line.
//!
//! Secrets: the app's Client ID (not a secret; PKCE needs no client secret) comes from
//! `/usr/share/reborn/spotify-api.json` or `Spotify/spotify.json` on a storage. The listener's
//! tokens live only in `/data/reborn/state/spotify.json` (0600). Nothing here logs a token.
pub mod crypto;
pub mod signin;
pub mod speaker;
pub mod stream;

use reborn_core::spotify::{SpotifyItem, SpotifyKind, SpotifyRepeat};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub use signin::SignIn;
pub use stream::Stream;

pub const API: &str = "https://api.spotify.com/v1";
pub const AUTHORIZE: &str = "https://accounts.spotify.com/authorize";
pub const TOKEN: &str = "https://accounts.spotify.com/api/token";
pub const CONFIG: &str = "/usr/share/reborn/spotify-api.json";
/// The file on Internal Storage or the SD card an owner puts their own app's details in.
pub const STORAGE_CONFIG: &str = "Spotify/spotify.json";
pub const SCOPES: &str = "user-read-private user-read-playback-state user-modify-playback-state \
                          user-read-currently-playing playlist-read-private \
                          playlist-read-collaborative user-library-read \
                          user-library-modify user-read-recently-played";
/// Rows a list read whole keeps at most (Spotify pages hold 50).
pub const MAX_ROWS: usize = 500;
/// Rows a list that arrives page by page keeps at most.
pub const MAX_PAGED_ROWS: usize = 3000;
const CURL: &str = "/usr/bin/curl";

fn curl() -> String {
    std::env::var("REBORN_CURL").unwrap_or_else(|_| CURL.into())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

// ---------------------------------------------------------------- config

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Config {
    pub client_id: String,
    /// The https page Spotify sends the browser back to; it forwards the code to the player
    /// (`site/spotify-callback.html`). Must be registered in the app's dashboard.
    pub redirect_uri: String,
    /// The Spotify Connect name librespot announces (its `--name`).
    #[serde(default = "default_device")]
    pub device_name: String,
}
fn default_device() -> String {
    "Y2".into()
}

/// The app's details: the image's file first, then `Spotify/spotify.json` on a storage.
pub fn config(storages: &[PathBuf]) -> Option<Config> {
    std::iter::once(PathBuf::from(CONFIG))
        .chain(storages.iter().map(|s| s.join(STORAGE_CONFIG)))
        .find_map(|path| config_at(&path))
}
pub fn config_at(path: &Path) -> Option<Config> {
    let c: Config = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let id_ok = c.client_id.len() == 32 && c.client_id.bytes().all(|b| b.is_ascii_hexdigit());
    let uri_ok = c.redirect_uri.starts_with("https://") && !c.redirect_uri.contains(['"', ' ']);
    let name_ok = !c.device_name.trim().is_empty() && c.device_name.len() <= 64;
    (id_ok && uri_ok && name_ok).then_some(c)
}

// ---------------------------------------------------------------- tokens

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
    /// Unix seconds after which `access` is renewed.
    pub expires: u64,
    /// The account's display name.
    #[serde(default)]
    pub name: String,
}
impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tokens {{ name: {:?}, .. }}", self.name)
    }
}
pub fn tokens_path(root: &Path) -> PathBuf {
    root.join("state/spotify.json")
}
pub fn load_tokens(path: &Path) -> Option<Tokens> {
    let t: Tokens = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    (!t.refresh.is_empty()).then_some(t)
}
pub fn save_tokens(path: &Path, tokens: &Tokens) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&serde_json::to_vec(tokens).map_err(io::Error::other)?)?;
        file.sync_all()?;
    }
    fs::rename(tmp, path)
}
pub fn forget_tokens(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------- errors

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No connection, DNS or TLS failure.
    Offline(String),
    /// The sign-in is gone (revoked, or the app's user list no longer has this account).
    SignedOut,
    /// Spotify answered with an error; the text is for the screen.
    Spotify(u16, String),
}
impl Error {
    pub fn message(&self) -> String {
        match self {
            Error::Offline(_) => "No connection to Spotify".into(),
            Error::SignedOut => "Sign in to Spotify again".into(),
            Error::Spotify(403, m) if m.to_lowercase().contains("premium") => {
                "Playing needs Spotify Premium".into()
            }
            // A sign-in from before Like and Recently Played lacks their permission.
            Error::Spotify(403, m) if m.to_lowercase().contains("scope") => {
                "Sign out of Spotify and sign in again to allow this".into()
            }
            Error::Spotify(403, m) if m.is_empty() => {
                "Spotify refused: is this account on the app's user list?".into()
            }
            // Spotify's own words say more than a guess (a refused play reads "Player command
            // failed: Restriction violated", a missing user "...user may not be registered").
            Error::Spotify(403, m) => format!("Spotify refused: {m}"),
            Error::Spotify(404, m) if m.contains("evice") => {
                if speaker::soloist() {
                    "Pick Y2 once in your phone's Spotify app".into()
                } else {
                    "The player's Spotify service isn't ready yet".into()
                }
            }
            Error::Spotify(429, _) => "Spotify is busy, try again in a moment".into(),
            Error::Spotify(_, m) if !m.is_empty() => m.clone(),
            Error::Spotify(code, _) => format!("Spotify answered {code}"),
        }
    }
}

// ---------------------------------------------------------------- curl

/// A quoted value for curl's config syntax (`-K`): backslash and quote escaped, no newlines.
pub fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `application/x-www-form-urlencoded` / query value.
pub fn form_encode(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// One HTTPS request. Headers and body travel in curl's config on its standard input.
/// Returns the HTTP status and the body.
pub fn request(
    curl: &str,
    method: &str,
    url: &str,
    headers: &[String],
    body: Option<&str>,
) -> Result<(u16, Vec<u8>), Error> {
    let mut config = String::new();
    for header in headers {
        config.push_str(&format!("header = {}\n", quote(header)));
    }
    if let Some(body) = body {
        config.push_str(&format!("data-binary = {}\n", quote(body)));
    }
    let mut child = Command::new(curl)
        .args(["-sS", "--proto", "=https", "--tlsv1.2", "--max-time", "20"])
        .args(["--connect-timeout", "10", "-X", method])
        .args(["-A", concat!("Y2Reborn/", env!("CARGO_PKG_VERSION"))])
        .args(["-w", "\n%{http_code}", "-K", "-", url])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Error::Offline(e.to_string()))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(config.as_bytes())
            .map_err(|e| Error::Offline(e.to_string()))?;
    }
    let mut reply = vec![];
    if let Some(mut out) = child.stdout.take() {
        let _ = out.by_ref().take(4 * 1024 * 1024).read_to_end(&mut reply);
    }
    let status = child.wait().map_err(|e| Error::Offline(e.to_string()))?;
    let split = reply.iter().rposition(|&b| b == b'\n');
    let code = split
        .and_then(|at| std::str::from_utf8(&reply[at + 1..]).ok())
        .and_then(|c| c.trim().parse::<u16>().ok())
        .unwrap_or(0);
    if code == 0 {
        return Err(Error::Offline(format!(
            "curl {}",
            status.code().unwrap_or(-1)
        )));
    }
    reply.truncate(split.unwrap_or(0));
    Ok((code, reply))
}

fn error_text(body: &[u8]) -> String {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    v["error"]["message"]
        .as_str()
        .or_else(|| v["error_description"].as_str())
        .or_else(|| v["error"].as_str())
        .unwrap_or("")
        .to_owned()
}

// ---------------------------------------------------------------- sign-in exchange

/// The authorize address the phone opens.
pub fn authorize_url(config: &Config, challenge: &str, state: &str) -> String {
    format!(
        "{AUTHORIZE}?client_id={}&response_type=code&redirect_uri={}&scope={}\
         &code_challenge_method=S256&code_challenge={}&state={}",
        form_encode(&config.client_id),
        form_encode(&config.redirect_uri),
        form_encode(SCOPES),
        form_encode(challenge),
        form_encode(state),
    )
}

fn token_reply(body: &[u8], old_refresh: &str) -> Result<Tokens, Error> {
    let v: Value = serde_json::from_slice(body).map_err(|_| Error::Spotify(0, String::new()))?;
    let access = v["access_token"].as_str().unwrap_or("").to_owned();
    if access.is_empty() {
        return Err(Error::Spotify(0, error_text(body)));
    }
    Ok(Tokens {
        access,
        refresh: v["refresh_token"]
            .as_str()
            .unwrap_or(old_refresh)
            .to_owned(),
        expires: now() + v["expires_in"].as_u64().unwrap_or(3600).saturating_sub(60),
        name: String::new(),
    })
}

/// Trade the code from the redirect for tokens.
pub fn exchange(curl: &str, config: &Config, code: &str, verifier: &str) -> Result<Tokens, Error> {
    let body = format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}",
        form_encode(code),
        form_encode(&config.redirect_uri),
        form_encode(&config.client_id),
        form_encode(verifier)
    );
    let headers = ["Content-Type: application/x-www-form-urlencoded".to_owned()];
    let (status, reply) = request(curl, "POST", TOKEN, &headers, Some(&body))?;
    if status != 200 {
        return Err(Error::Spotify(status, error_text(&reply)));
    }
    token_reply(&reply, "")
}

// ---------------------------------------------------------------- the client

/// A signed-in Web API client. Renews its access token by itself and saves it.
pub struct Client {
    pub config: Config,
    pub tokens: Tokens,
    pub path: PathBuf,
    pub curl: String,
}

impl Client {
    pub fn new(config: Config, tokens: Tokens, path: PathBuf) -> Self {
        Self {
            config,
            tokens,
            path,
            curl: curl(),
        }
    }

    fn renew(&mut self) -> Result<(), Error> {
        let body = format!(
            "grant_type=refresh_token&refresh_token={}&client_id={}",
            form_encode(&self.tokens.refresh),
            form_encode(&self.config.client_id)
        );
        let headers = ["Content-Type: application/x-www-form-urlencoded".to_owned()];
        let (status, reply) = request(&self.curl, "POST", TOKEN, &headers, Some(&body))?;
        if status == 400 || status == 401 {
            return Err(Error::SignedOut);
        }
        if status != 200 {
            return Err(Error::Spotify(status, error_text(&reply)));
        }
        let mut fresh = token_reply(&reply, &self.tokens.refresh)?;
        fresh.name = std::mem::take(&mut self.tokens.name);
        self.tokens = fresh;
        let _ = save_tokens(&self.path, &self.tokens);
        Ok(())
    }

    /// One Web API call; JSON back (`Null` for an empty answer).
    pub fn call(&mut self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, Error> {
        let url = if path.starts_with("https://") {
            path.to_owned()
        } else {
            format!("{API}{path}")
        };
        if !url.starts_with(API) {
            return Err(Error::Spotify(0, "unexpected address".into()));
        }
        let text = body.map(Value::to_string);
        for attempt in 0..2 {
            if now() >= self.tokens.expires {
                self.renew()?;
            }
            let mut headers = vec![format!("Authorization: Bearer {}", self.tokens.access)];
            if text.is_some() {
                headers.push("Content-Type: application/json".into());
            } else if method != "GET" {
                headers.push("Content-Length: 0".into());
            }
            let (status, reply) = request(&self.curl, method, &url, &headers, text.as_deref())?;
            match status {
                401 if attempt == 0 => {
                    self.tokens.expires = 0;
                    continue;
                }
                401 => return Err(Error::SignedOut),
                200..=299 => {
                    return Ok(if reply.iter().all(u8::is_ascii_whitespace) {
                        Value::Null
                    } else {
                        serde_json::from_slice(&reply).unwrap_or(Value::Null)
                    })
                }
                code => return Err(Error::Spotify(code, error_text(&reply))),
            }
        }
        Err(Error::SignedOut)
    }

    /// A list over its pages (`next`), at most `MAX_ROWS` rows; `pick` turns one entry into a row.
    fn pages(
        &mut self,
        first: &str,
        pick: impl Fn(&Value) -> Option<SpotifyItem>,
    ) -> Result<Vec<SpotifyItem>, Error> {
        let mut out = vec![];
        let mut next = Some(first.to_owned());
        while let Some(url) = next.take() {
            let (items, more) = self.page(&url, &pick)?;
            out.extend(items);
            if out.len() >= MAX_ROWS {
                out.truncate(MAX_ROWS);
                break;
            }
            next = more;
        }
        Ok(out)
    }

    /// One page of a list: its rows, and the address of the next page.
    pub fn page(
        &mut self,
        url: &str,
        pick: impl Fn(&Value) -> Option<SpotifyItem>,
    ) -> Result<(Vec<SpotifyItem>, Option<String>), Error> {
        let page = self.call("GET", url, None)?;
        let items = page["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(pick)
            .collect();
        Ok((items, page["next"].as_str().map(str::to_owned)))
    }

    pub fn me(&mut self) -> Result<String, Error> {
        let v = self.call("GET", "/me", None)?;
        Ok(v["display_name"]
            .as_str()
            .or_else(|| v["id"].as_str())
            .unwrap_or("")
            .to_owned())
    }

    pub fn playlists(&mut self) -> Result<Vec<SpotifyItem>, Error> {
        self.pages("/me/playlists?limit=50", playlist)
    }

    pub fn liked(&mut self) -> Result<Vec<SpotifyItem>, Error> {
        self.pages("/me/tracks?limit=50", |entry| track(&entry["track"], None))
    }

    /// The songs played lately, newest first, each once.
    pub fn recent(&mut self) -> Result<Vec<SpotifyItem>, Error> {
        let v = self.call("GET", "/me/player/recently-played?limit=50", None)?;
        let mut out: Vec<SpotifyItem> = vec![];
        for item in v["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| track(&e["track"], None))
        {
            if !out.iter().any(|o| o.uri == item.uri) {
                out.push(item);
            }
        }
        Ok(out)
    }

    pub fn albums(&mut self) -> Result<Vec<SpotifyItem>, Error> {
        self.pages("/me/albums?limit=50", |entry| album(&entry["album"]))
    }

    /// Spotify's best match first, then songs, artists, albums and playlists (Development
    /// Mode answers at most ten of each).
    pub fn search(&mut self, query: &str) -> Result<Vec<SpotifyItem>, Error> {
        let path = format!(
            "/search?q={}&type=track,artist,album,playlist&limit=10&best_match=true",
            form_encode(query)
        );
        let v = self.call("GET", &path, None)?;
        let list = |key: &str| v[key]["items"].as_array().cloned().unwrap_or_default();
        let mut out: Vec<SpotifyItem> = v["best_match"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(any_kind)
            .take(1)
            .collect();
        let more: Vec<SpotifyItem> = list("tracks")
            .iter()
            .filter_map(|t| track(t, None))
            .chain(list("artists").iter().filter_map(artist))
            .chain(list("albums").iter().filter_map(album))
            .chain(list("playlists").iter().filter_map(playlist))
            .collect();
        for item in more {
            if !out.iter().any(|o| o.uri == item.uri) {
                out.push(item);
            }
        }
        Ok(out)
    }

    /// The next ten songs for `query`, from `offset`.
    pub fn more_songs(&mut self, query: &str, offset: usize) -> Result<Vec<SpotifyItem>, Error> {
        let path = format!(
            "/search?q={}&type=track&limit=10&offset={offset}",
            form_encode(query)
        );
        let v = self.call("GET", &path, None)?;
        Ok(v["tracks"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| track(t, None))
            .collect())
    }

    /// An artist's albums and singles, newest first as Spotify lists them.
    pub fn artist_albums(&mut self, item: &SpotifyItem) -> Result<Vec<SpotifyItem>, Error> {
        if !item.id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Error::Spotify(0, "unexpected id".into()));
        }
        let path = format!(
            "/artists/{}/albums?include_groups=album,single&limit=10",
            item.id
        );
        self.pages(&path, album)
    }

    /// A playlist's or an album's songs.
    pub fn open(&mut self, item: &SpotifyItem) -> Result<Vec<SpotifyItem>, Error> {
        if !item.id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Error::Spotify(0, "unexpected id".into()));
        }
        match item.kind {
            SpotifyKind::Album | SpotifyKind::Playlist => {
                let listing = Listing::Opened(Box::new(item.clone()));
                self.pages(&listing.first(), |v| listing.pick(v))
            }
            SpotifyKind::Track | SpotifyKind::Artist => Ok(vec![]),
        }
    }

    /// Put a song after the one playing.
    pub fn queue(&mut self, uri: &str) -> Result<(), Error> {
        let path = format!("/me/player/queue?uri={}", form_encode(uri));
        self.call("POST", &path, None).map(|_| ())
    }

    /// Add to Liked Songs (`true`) or take out.
    pub fn like(&mut self, uri: &str, liked: bool) -> Result<(), Error> {
        let path = format!("/me/library?uris={}", form_encode(uri));
        let method = if liked { "PUT" } else { "DELETE" };
        self.call(method, &path, None).map(|_| ())
    }

    /// Whether the song is in Liked Songs.
    pub fn is_liked(&mut self, uri: &str) -> Result<bool, Error> {
        let path = format!("/me/library/contains?uris={}", form_encode(uri));
        let v = self.call("GET", &path, None)?;
        Ok(v[0].as_bool().unwrap_or(false))
    }

    pub fn set_shuffle(&mut self, on: bool, device: Option<&str>) -> Result<(), Error> {
        let mut path = format!("/me/player/shuffle?state={on}");
        if let Some(device) = device {
            path.push_str(&format!("&device_id={}", form_encode(device)));
        }
        self.call("PUT", &path, None).map(|_| ())
    }

    pub fn set_repeat(&mut self, repeat: SpotifyRepeat) -> Result<(), Error> {
        let path = format!("/me/player/repeat?state={}", repeat.api());
        self.call("PUT", &path, None).map(|_| ())
    }

    /// The player's own Spotify Connect device (librespot), by its name.
    pub fn device(&mut self) -> Result<Option<String>, Error> {
        let v = self.call("GET", "/me/player/devices", None)?;
        let name = self.config.device_name.clone();
        Ok(v["devices"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|d| d["name"].as_str() == Some(name.as_str()))
            .and_then(|d| d["id"].as_str())
            .map(str::to_owned))
    }

    /// Play songs (`uris`) on `device`; with a playlist or album (`context`), play that from
    /// its song `uris[0]`, or from its first song.
    pub fn play(
        &mut self,
        device: &str,
        uris: &[String],
        context: Option<&str>,
    ) -> Result<(), Error> {
        let body = match (context, uris.first()) {
            (Some(context), Some(first)) => serde_json::json!({
                "context_uri": context, "offset": {"uri": first}
            }),
            (Some(context), None) => serde_json::json!({
                "context_uri": context, "offset": {"position": 0}
            }),
            (None, _) => serde_json::json!({"uris": uris}),
        };
        let path = format!("/me/player/play?device_id={}", form_encode(device));
        self.call("PUT", &path, Some(&body)).map(|_| ())
    }

    pub fn pause(&mut self) -> Result<(), Error> {
        self.call("PUT", "/me/player/pause", None).map(|_| ())
    }
    pub fn resume(&mut self) -> Result<(), Error> {
        self.call("PUT", "/me/player/play", None).map(|_| ())
    }
    pub fn skip_next(&mut self) -> Result<(), Error> {
        self.call("POST", "/me/player/next", None).map(|_| ())
    }
    pub fn skip_previous(&mut self) -> Result<(), Error> {
        self.call("POST", "/me/player/previous", None).map(|_| ())
    }

    /// The song playing now (title, artists, album, picture), with shuffle and repeat, if any.
    pub fn playing(&mut self) -> Result<Option<Playing>, Error> {
        let v = self.call("GET", "/me/player", None)?;
        Ok(track(&v["item"], None).map(|item| Playing {
            uri: item.uri.clone(),
            title: item.name.clone(),
            artist: item.detail.clone(),
            album: item.extra.clone(),
            image: largest_image(&v["item"]["album"]["images"]),
            progress_ms: v["progress_ms"].as_u64().unwrap_or(0),
            duration_ms: item.duration_ms,
            playing: v["is_playing"].as_bool().unwrap_or(false),
            shuffle: v["shuffle_state"].as_bool().unwrap_or(false),
            repeat: SpotifyRepeat::from_api(v["repeat_state"].as_str().unwrap_or("off")),
            item,
        }))
    }
}

/// What Now Playing shows while Spotify plays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Playing {
    pub uri: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub image: String,
    pub progress_ms: u64,
    pub duration_ms: u64,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat: SpotifyRepeat,
    /// The song as a list row (its album and artist, for Go to and Like).
    pub item: SpotifyItem,
}

/// A long list that arrives page by page: Songs, Playlists, a playlist's or album's songs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listing {
    Liked,
    Playlists,
    Opened(Box<SpotifyItem>),
}
impl Listing {
    /// The first page's address.
    pub fn first(&self) -> String {
        match self {
            Self::Liked => "/me/tracks?limit=50".into(),
            Self::Playlists => "/me/playlists?limit=50".into(),
            Self::Opened(item) if item.kind == SpotifyKind::Album => {
                format!("/albums/{}/tracks?limit=50", item.id)
            }
            // Playlist items moved from `/tracks` to `/items` (February 2026).
            Self::Opened(item) => format!("/playlists/{}/items?limit=50", item.id),
        }
    }
    /// One entry of a page as a row.
    pub fn pick(&self, v: &Value) -> Option<SpotifyItem> {
        match self {
            Self::Liked => track(&v["track"], None),
            Self::Playlists => playlist(v),
            Self::Opened(album) if album.kind == SpotifyKind::Album => {
                let mut song = track(v, Some(&album.name))?;
                song.album_id = album.id.clone();
                Some(song)
            }
            // A playlist's entry holds its song under `item` (February 2026) or `track`.
            Self::Opened(_) => track(
                if v["item"].is_object() {
                    &v["item"]
                } else {
                    &v["track"]
                },
                None,
            ),
        }
    }
    /// Ids go into addresses: only letters and digits.
    pub fn valid(&self) -> bool {
        match self {
            Self::Opened(item) => {
                !item.id.is_empty() && item.id.bytes().all(|b| b.is_ascii_alphanumeric())
            }
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- parsing

fn first_artist(v: &Value) -> String {
    v["artists"][0]["name"].as_str().unwrap_or("").to_owned()
}

fn artists(v: &Value) -> String {
    v["artists"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["name"].as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The smallest picture at least 64 px wide (lists), else any.
fn small_image(images: &Value) -> String {
    let list = images.as_array().cloned().unwrap_or_default();
    let width = |i: &Value| i["width"].as_u64().unwrap_or(0);
    list.iter()
        .filter(|i| width(i) >= 64)
        .min_by_key(|i| width(i))
        .or_else(|| list.last())
        .and_then(|i| i["url"].as_str())
        .filter(|u| u.starts_with("https://"))
        .unwrap_or("")
        .to_owned()
}

/// A picture about 300 px wide for Now Playing.
fn largest_image(images: &Value) -> String {
    let list = images.as_array().cloned().unwrap_or_default();
    let width = |i: &Value| i["width"].as_u64().unwrap_or(0);
    list.iter()
        .filter(|i| width(i) <= 320)
        .max_by_key(|i| width(i))
        .or_else(|| list.first())
        .and_then(|i| i["url"].as_str())
        .filter(|u| u.starts_with("https://"))
        .unwrap_or("")
        .to_owned()
}

fn base(v: &Value, kind: SpotifyKind) -> Option<SpotifyItem> {
    let uri = v["uri"].as_str()?;
    let id = v["id"].as_str()?;
    let name = v["name"].as_str()?;
    Some(SpotifyItem {
        kind,
        uri: uri.to_owned(),
        id: id.to_owned(),
        name: name.to_owned(),
        ..Default::default()
    })
}

/// A song; local files and episodes (no `spotify:track:` address) are left out.
pub fn track(v: &Value, album_name: Option<&str>) -> Option<SpotifyItem> {
    if !v["uri"].as_str()?.starts_with("spotify:track:") {
        return None;
    }
    let mut item = base(v, SpotifyKind::Track)?;
    item.detail = artists(v);
    item.artist = first_artist(v);
    item.extra = album_name
        .map(str::to_owned)
        .or_else(|| v["album"]["name"].as_str().map(str::to_owned))
        .unwrap_or_default();
    item.image = small_image(&v["album"]["images"]);
    item.duration_ms = v["duration_ms"].as_u64().unwrap_or(0);
    item.album_id = v["album"]["id"].as_str().unwrap_or("").to_owned();
    item.artist_id = v["artists"][0]["id"].as_str().unwrap_or("").to_owned();
    Some(item)
}

pub fn album(v: &Value) -> Option<SpotifyItem> {
    let mut item = base(v, SpotifyKind::Album)?;
    item.detail = artists(v);
    item.artist = first_artist(v);
    item.extra = match v["total_tracks"].as_u64() {
        Some(1) => "1 song".into(),
        Some(n) => format!("{n} songs"),
        None => "Album".into(),
    };
    // About 300 px: Cover Flow shows albums large.
    item.image = largest_image(&v["images"]);
    Some(item)
}

pub fn artist(v: &Value) -> Option<SpotifyItem> {
    let mut item = base(v, SpotifyKind::Artist)?;
    item.image = small_image(&v["images"]);
    Some(item)
}

/// A search's best match, of whichever kind it is.
fn any_kind(v: &Value) -> Option<SpotifyItem> {
    match v["type"].as_str()? {
        "track" => track(v, None),
        "artist" => artist(v),
        "album" => album(v),
        "playlist" => playlist(v),
        _ => None,
    }
}

pub fn playlist(v: &Value) -> Option<SpotifyItem> {
    let mut item = base(v, SpotifyKind::Playlist)?;
    item.detail = v["owner"]["display_name"].as_str().unwrap_or("").to_owned();
    // `tracks` became `items` in February 2026; either carries the total.
    let total = v["items"]["total"]
        .as_u64()
        .or_else(|| v["tracks"]["total"].as_u64());
    item.extra = match total {
        Some(1) => "1 song".into(),
        Some(n) => format!("{n} songs"),
        None => "Playlist".into(),
    };
    item.image = small_image(&v["images"]);
    Some(item)
}

#[cfg(test)]
mod tests;
