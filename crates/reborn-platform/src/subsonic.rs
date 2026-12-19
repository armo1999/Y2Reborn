//! A Subsonic or OpenSubsonic server (Navidrome, Airsonic, Gonic…) for the Remote Library: its
//! catalog through the REST API, covers and songs downloaded to a cache folder.
//!
//! The listener's server is in `Remote Library/server.json` on Internal Storage or the SD card:
//! `{"url": "http://192.168.1.20:4533", "username": "y2", "password": "…"}`, and optionally a
//! `"name"` for the menu. The password never travels: each request carries Subsonic's token,
//! MD5 of the password and a fresh salt. Requests run through `curl` with the address on its
//! standard input (`--config -`), so neither the token nor the password shows in the process
//! list. Nothing here logs a secret.
use crate::lastfm::{hex, md5};
use reborn_core::remote_library::{CatalogAlbum, CatalogTrack, SearchResults};
use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The folder of `server.json`, the test song and the cache, in a storage root.
pub const FOLDER: &str = "Remote Library";
pub const CONFIG: &str = "server.json";
/// Downloads, hidden from the music library (a dot folder).
pub const CACHE: &str = ".cache";
/// Songs kept in the cache, at most; the oldest go first.
const CACHE_LIMIT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const API_VERSION: &str = "1.16.1";
const CLIENT: &str = "Y2Reborn";
const CURL: &str = "/usr/bin/curl";
/// A catalog answer larger than this is refused (a search of 100 rows is a few dozen kB).
const ANSWER_MAX: u64 = 8 * 1024 * 1024;
const COVER_MAX: u64 = 4 * 1024 * 1024;
const SONG_MAX: u64 = 1024 * 1024 * 1024;

fn curl() -> String {
    std::env::var("REBORN_CURL").unwrap_or_else(|_| CURL.into())
}

/// `server.json`.
#[derive(Clone, Deserialize, PartialEq, Eq)]
pub struct ServerConfig {
    pub url: String,
    pub username: String,
    pub password: String,
    /// What the menu calls it; the address's host without one.
    #[serde(default)]
    pub name: String,
}

impl std::fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerConfig")
            .field("url", &self.url)
            .field("username", &self.username)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl ServerConfig {
    /// A `server.json` read and checked; the error is a sentence for the screen.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut config: Self = serde_json::from_str(text).map_err(|_| {
            "server.json can't be read: it needs \"url\", \"username\" and \"password\"".to_owned()
        })?;
        config.url = config.url.trim().trim_end_matches('/').to_owned();
        let lower = config.url.to_ascii_lowercase();
        let http = lower.starts_with("http://") || lower.starts_with("https://");
        if !http
            || config
                .url
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
        {
            return Err("server.json: \"url\" must start with http:// or https://".into());
        }
        if config.username.is_empty() {
            return Err("server.json: \"username\" is empty".into());
        }
        if config.name.trim().is_empty() {
            let host = config.url.split("://").nth(1).unwrap_or_default();
            config.name = host.split(['/', ':']).next().unwrap_or_default().to_owned();
        }
        Ok(config)
    }
}

/// The first `Remote Library/server.json` in `roots`, with the folder it is in. `None` when
/// there is none; an unreadable one is an error to show.
pub fn find_config(roots: &[PathBuf]) -> Option<(Result<ServerConfig, String>, PathBuf)> {
    roots.iter().find_map(|root| {
        let folder = root.join(FOLDER);
        let text = fs::read_to_string(folder.join(CONFIG)).ok()?;
        Some((ServerConfig::parse(&text), folder))
    })
}

/// A server and where its downloads go.
#[derive(Debug)]
pub struct Client {
    config: ServerConfig,
    cache: PathBuf,
    /// The curl program (tests use a stand-in).
    curl: String,
}

/// `%`-encoding for a query value.
fn encode(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A value inside a curl config file's double quotes.
fn quoted(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 8 random bytes as hex, for the token's salt.
fn salt() -> String {
    let mut bytes = [0u8; 8];
    let random = fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    if random.is_err() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        bytes = (now as u64 ^ u64::from(std::process::id())).to_le_bytes();
    }
    hex(&bytes)
}

/// A song or cover id as a file name: only what is safe in one.
fn file_name(id: &str) -> String {
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    // Two ids that differ only in unsafe characters stay apart.
    format!("{safe}-{}", &hex(&md5(id.as_bytes()))[..8])
}

/// curl's exit code as a sentence.
fn curl_error(code: Option<i32>) -> String {
    match code {
        Some(6) => "Couldn't find your server. Check Wi-Fi and the address.".into(),
        Some(7) | Some(28) => "Your server didn't answer.".into(),
        Some(22) => "Your server refused the request.".into(),
        Some(60) | Some(35) => "Your server's certificate isn't trusted.".into(),
        Some(63) => "The song is too large to download.".into(),
        _ => "Couldn't reach your server.".into(),
    }
}

fn text(v: &Value, key: &str) -> String {
    match &v[key] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn number(v: &Value, key: &str) -> u64 {
    v[key].as_u64().unwrap_or(0)
}

fn album(v: &Value) -> CatalogAlbum {
    let title = text(v, "name");
    CatalogAlbum {
        id: text(v, "id"),
        title: if title.is_empty() {
            text(v, "title")
        } else {
            title
        },
        artist: text(v, "artist"),
        year: number(v, "year").min(u64::from(u16::MAX)) as u16,
        track_count: number(v, "songCount") as u32,
        duration_ms: number(v, "duration") * 1000,
        cover_id: text(v, "coverArt"),
    }
}

fn song(v: &Value) -> CatalogTrack {
    CatalogTrack {
        id: text(v, "id"),
        title: text(v, "title"),
        artist: text(v, "artist"),
        album: text(v, "album"),
        album_id: text(v, "albumId"),
        number: number(v, "track") as u32,
        duration_ms: number(v, "duration") * 1000,
        cover_id: text(v, "coverArt"),
    }
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    // A list of one may come as an object.
    match &v[key] {
        Value::Array(items) => items.iter().collect::<Vec<_>>(),
        Value::Object(_) => vec![&v[key]],
        _ => vec![],
    }
    .into_iter()
}

/// The `subsonic-response` of an answer, or its error as a sentence.
fn response(bytes: &[u8]) -> Result<Value, String> {
    let mut v: Value = serde_json::from_slice(bytes)
        .map_err(|_| "Your server sent something unreadable. Is the address right?".to_owned())?;
    let r = v["subsonic-response"].take();
    if r["status"] == "ok" {
        return Ok(r);
    }
    let code = r["error"]["code"].as_u64();
    Err(match code {
        Some(40) => "Wrong username or password in server.json".into(),
        Some(41) => "Your server wants a different sign-in (token sign-in is off)".into(),
        Some(50) => "This user may not do that on your server".into(),
        Some(70) => "Your server doesn't have that any more".into(),
        _ if r.is_null() => "That address isn't a Subsonic server".into(),
        _ => {
            let message = text(&r["error"], "message");
            if message.is_empty() {
                "Your server refused the request".into()
            } else {
                format!("Your server says: {message}")
            }
        }
    })
}

impl Client {
    /// `cache`: where songs and covers are downloaded (`Remote Library/.cache`).
    pub fn new(config: ServerConfig, cache: PathBuf) -> Self {
        Self {
            config,
            cache,
            curl: curl(),
        }
    }
    pub fn name(&self) -> &str {
        &self.config.name
    }
    /// The full address of `endpoint` with the sign-in and `params`.
    fn address(&self, endpoint: &str, params: &[(&str, &str)]) -> String {
        let salt = salt();
        let token = hex(&md5(format!("{}{salt}", self.config.password).as_bytes()));
        let mut url = format!(
            "{}/rest/{endpoint}?u={}&t={token}&s={salt}&v={API_VERSION}&c={CLIENT}&f=json",
            self.config.url,
            encode(&self.config.username)
        );
        for (k, v) in params {
            url.push_str(&format!("&{k}={}", encode(v)));
        }
        url
    }
    /// Run curl on `url`, its body to `output` (a file) or returned, at most `max` bytes.
    fn curl(
        &self,
        url: &str,
        output: Option<&Path>,
        max: u64,
        seconds: u32,
    ) -> Result<Vec<u8>, String> {
        let mut config = format!("url = \"{}\"\n", quoted(url));
        if let Some(path) = output {
            config.push_str(&format!(
                "output = \"{}\"\n",
                quoted(&path.to_string_lossy())
            ));
        }
        let mut child = Command::new(&self.curl)
            .args([
                "--config",
                "-",
                "--silent",
                "--fail",
                "--location",
                "--max-redirs",
                "3",
            ])
            .args(["--proto", "=http,https", "--proto-redir", "=http,https"])
            .args(["--connect-timeout", "8", "--max-time", &seconds.to_string()])
            .args(["--max-filesize", &max.to_string()])
            .args([
                "--user-agent",
                concat!("Y2Reborn/", env!("CARGO_PKG_VERSION")),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "The network tool is missing on this player".to_owned())?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(config.as_bytes())
                .map_err(|_| "Couldn't reach your server.".to_owned())?;
        }
        let mut body = vec![];
        if let Some(out) = child.stdout.take() {
            let _ = out.take(max + 1).read_to_end(&mut body);
        }
        let status = child
            .wait()
            .map_err(|_| "Couldn't reach your server.".to_owned())?;
        if !status.success() {
            return Err(curl_error(status.code()));
        }
        Ok(body)
    }
    fn get(&self, endpoint: &str, params: &[(&str, &str)]) -> Result<Value, String> {
        let body = self.curl(&self.address(endpoint, params), None, ANSWER_MAX, 20)?;
        response(&body)
    }

    /// Albums and songs matching `query`; every album (A to Z) for an empty one.
    pub fn search(&self, query: &str) -> Result<SearchResults, String> {
        let query = query.trim();
        if query.is_empty() {
            let r = self.get(
                "getAlbumList2",
                &[("type", "alphabeticalByName"), ("size", "500")],
            )?;
            return Ok(SearchResults {
                albums: list(&r["albumList2"], "album").map(album).collect(),
                tracks: vec![],
            });
        }
        let r = self.get(
            "search3",
            &[
                ("query", query),
                ("artistCount", "0"),
                ("albumCount", "40"),
                ("songCount", "60"),
            ],
        )?;
        let found = &r["searchResult3"];
        Ok(SearchResults {
            albums: list(found, "album").map(album).collect(),
            tracks: list(found, "song").map(song).collect(),
        })
    }

    pub fn album_tracks(&self, album_id: &str) -> Result<Vec<CatalogTrack>, String> {
        let r = self.get("getAlbum", &[("id", album_id)])?;
        Ok(list(&r["album"], "song").map(song).collect())
    }

    /// Download `url` to `path` through a `.part` file; an answer that is a Subsonic error
    /// (JSON) is read as one.
    fn download(&self, url: &str, path: &Path, max: u64, seconds: u32) -> Result<(), String> {
        let dir = path.parent().ok_or("No cache folder")?;
        fs::create_dir_all(dir).map_err(|_| "Couldn't make the cache folder".to_owned())?;
        let part = path.with_extension("part");
        let result = self.curl(url, Some(&part), max, seconds);
        if let Err(error) = result {
            let _ = fs::remove_file(&part);
            return Err(error);
        }
        let head = fs::File::open(&part)
            .and_then(|mut f| {
                let mut head = [0u8; 1];
                f.read(&mut head).map(|n| head[..n].to_vec())
            })
            .unwrap_or_default();
        if head.first() == Some(&b'{') {
            let body = fs::read(&part).unwrap_or_default();
            let _ = fs::remove_file(&part);
            return Err(response(&body)
                .err()
                .unwrap_or_else(|| "Your server sent no file".into()));
        }
        if head.is_empty() {
            let _ = fs::remove_file(&part);
            return Err("Your server sent an empty file".into());
        }
        fs::rename(&part, path).map_err(|_| "Couldn't keep the download".to_owned())
    }

    /// The cover `cover_id` about `side` pixels square, as the server sends it (JPEG or PNG).
    pub fn cover_file(&self, cover_id: &str, side: u32) -> Result<PathBuf, String> {
        let path = self
            .cache
            .join("covers")
            .join(format!("{}-{side}.img", file_name(cover_id)));
        if !path.is_file() {
            let side = side.to_string();
            let url = self.address("getCoverArt", &[("id", cover_id), ("size", &side)]);
            self.download(&url, &path, COVER_MAX, 20)?;
        }
        Ok(path)
    }

    /// The song `track_id` as a file on the player, downloaded once (as stored on the server,
    /// not transcoded) and named for its format. The cache keeps the newest songs up to its
    /// limit.
    pub fn song_file(&self, track_id: &str) -> Result<PathBuf, String> {
        let dir = self.cache.join("songs");
        let stem = file_name(track_id);
        let cached = SONG_KINDS
            .iter()
            .map(|kind| dir.join(format!("{stem}.{kind}")))
            .find(|p| p.is_file());
        if let Some(path) = cached {
            // Used again: it is the newest now.
            let _ = fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .and_then(|f| f.set_modified(std::time::SystemTime::now()));
            return Ok(path);
        }
        let fetched = dir.join(format!("{stem}.song"));
        let url = self.address("download", &[("id", track_id)]);
        self.download(&url, &fetched, SONG_MAX, 900)?;
        let path = fetched.with_extension(song_kind(&fetched));
        fs::rename(&fetched, &path).map_err(|_| "Couldn't keep the download".to_owned())?;
        trim_cache(&dir, CACHE_LIMIT_BYTES, &path);
        Ok(path)
    }
}

/// File name extensions of downloaded songs, by what their first bytes say.
const SONG_KINDS: [&str; 7] = ["flac", "mp3", "ogg", "m4a", "wav", "opus", "song"];

/// What a downloaded song is, from its first bytes; `song` when unknown (the decoder then
/// looks for itself).
fn song_kind(path: &Path) -> &'static str {
    let mut head = [0u8; 12];
    let n = fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    let head = &head[..n];
    if head.starts_with(b"fLaC") {
        "flac"
    } else if head.starts_with(b"ID3") || (n >= 2 && head[0] == 0xFF && head[1] & 0xE0 == 0xE0) {
        "mp3"
    } else if head.starts_with(b"OggS") {
        "ogg"
    } else if n >= 8 && &head[4..8] == b"ftyp" {
        "m4a"
    } else if head.starts_with(b"RIFF") {
        "wav"
    } else {
        "song"
    }
}

/// Remove the oldest songs of `dir` until it holds at most `limit` bytes, never `keep`.
fn trim_cache(dir: &Path, limit: u64, keep: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            if !m.is_file() {
                return None;
            }
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    for (_, len, path) in files {
        if total <= limit {
            break;
        }
        if path != keep && fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

#[cfg(test)]
#[path = "subsonic_tests.rs"]
mod tests;
