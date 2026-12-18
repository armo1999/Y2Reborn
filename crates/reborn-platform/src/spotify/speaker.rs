//! Linking the player's speaker (librespot) to the listener's Spotify account without Spotify
//! Connect's discovery, which needs multicast that some Wi-Fi networks and chips drop.
//!
//! Spotify's servers accept a sign-in for streaming only from the client ID librespot itself uses,
//! whose sign-in returns to `http://127.0.0.1:8989/login`. On a phone that address leads nowhere,
//! so the listener copies it from the address bar and pastes it into the player's sign-in page;
//! the player swaps the code (with its PKCE verifier) for an access token and leaves it for
//! librespot (`link-token`, 0600). librespot signs in with it once and keeps its own reusable
//! credentials (`credentials.json`); the supervisor deletes the token as it hands it over.
use super::{crypto, error_text, form_encode, request, Error, AUTHORIZE, TOKEN};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// librespot's own client ID (its default; see librespot-core's config).
pub const CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
pub const REDIRECT: &str = "http://127.0.0.1:8989/login";
/// The scopes librespot asks for when it signs in by itself (its `OAUTH_SCOPES`, abridged to what
/// a speaker uses).
pub const SCOPES: &str = "streaming user-read-private user-read-email user-read-playback-state \
                          user-modify-playback-state user-read-currently-playing \
                          app-remote-control user-personalized";
/// librespot's cache (`--cache` in S89librespot / librespot-supervise).
pub const DIR: &str = "/data/reborn/librespot";

fn dir() -> PathBuf {
    std::env::var_os("REBORN_LIBRESPOT_DIR").map_or_else(|| PathBuf::from(DIR), PathBuf::from)
}

/// Whether librespot holds credentials of its own already, or the player plays through Spotify
/// Soloist (the supervisor leaves `soloist` here then), which pairs from the Spotify app instead.
pub fn linked() -> bool {
    linked_in(&dir())
}
pub fn linked_in(dir: &Path) -> bool {
    dir.join("credentials.json").is_file() || soloist_in(dir)
}

/// Spotify Soloist's home on the player (the supervisor's `SOLO`).
pub const SOLOIST_DIR: &str = "/data/reborn/soloist";

/// Ask the player's own Soloist to skip (`next`, `prev`) through its local control, which skips
/// within what it plays even where Spotify's Web API answers "Restriction violated".
pub fn soloist_ctl(command: &str) -> Result<(), String> {
    let home = Path::new(SOLOIST_DIR);
    let mut child = std::process::Command::new(home.join("soloist"))
        .args(["ctl", command, "--data-dir"])
        .arg(home.join("data"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return if status.success() {
                Ok(())
            } else {
                Err(format!("soloist ctl {command}: {status}"))
            };
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("soloist ctl {command}: no answer"));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Whether the player plays through Spotify Soloist.
pub fn soloist() -> bool {
    soloist_in(&dir())
}
pub fn soloist_in(dir: &Path) -> bool {
    dir.join("soloist").is_file()
}

/// Forget the speaker's sign-in (Sign Out); librespot keeps running until the next start.
pub fn unlink() {
    let _ = fs::remove_file(dir().join("credentials.json"));
    let _ = fs::remove_file(dir().join("link-token"));
}

pub struct Pending {
    pub authorize: String,
    verifier: String,
    state: String,
}

impl Pending {
    pub fn new() -> io::Result<Self> {
        let (verifier, challenge) = crypto::pkce()?;
        let state = crypto::base64url(&crypto::random(16)?);
        let authorize = format!(
            "{AUTHORIZE}?client_id={CLIENT_ID}&response_type=code&redirect_uri={}&scope={}\
             &code_challenge_method=S256&code_challenge={}&state={}",
            form_encode(REDIRECT),
            form_encode(SCOPES),
            form_encode(&challenge),
            form_encode(&state),
        );
        Ok(Self {
            authorize,
            verifier,
            state,
        })
    }

    /// The code from what the listener pasted: the whole address, or the bare code.
    pub fn code_from(&self, pasted: &str) -> Result<String, String> {
        let pasted = pasted.trim();
        let query = pasted.split_once('?').map_or("", |(_, q)| q);
        if query.is_empty() {
            if !pasted.is_empty() && !pasted.contains(['/', ':', ' ', '&', '=']) {
                return Ok(pasted.to_owned());
            }
            return Err(
                "That doesn't look like the address. Copy the whole address and try again.".into(),
            );
        }
        let mut code = None;
        let mut state = None;
        let mut error = None;
        for pair in query.split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let v = crate::share::http::decode(v);
            match k {
                "code" => code = Some(v),
                "state" => state = Some(v),
                "error" => error = Some(v),
                _ => {}
            }
        }
        if let Some(error) = error {
            return Err(format!("Spotify said: {error}. Try again."));
        }
        if state.as_deref() != Some(self.state.as_str()) {
            return Err("That address is from an older try. Tap the button above again.".into());
        }
        code.filter(|c| !c.is_empty())
            .ok_or_else(|| "The address has no code in it. Copy the whole address.".into())
    }

    /// Swap the code for an access token and leave it for librespot.
    pub fn finish(&self, curl: &str, code: &str) -> Result<(), Error> {
        let body = format!(
            "grant_type=authorization_code&code={}&redirect_uri={}&client_id={CLIENT_ID}&code_verifier={}",
            form_encode(code),
            form_encode(REDIRECT),
            form_encode(&self.verifier)
        );
        let headers = ["Content-Type: application/x-www-form-urlencoded".to_owned()];
        let (status, reply) = request(curl, "POST", TOKEN, &headers, Some(&body))?;
        if status != 200 {
            return Err(Error::Spotify(status, error_text(&reply)));
        }
        let v: Value =
            serde_json::from_slice(&reply).map_err(|_| Error::Spotify(0, String::new()))?;
        let token = v["access_token"].as_str().unwrap_or("");
        if token.is_empty() {
            return Err(Error::Spotify(0, error_text(&reply)));
        }
        save_token(&dir(), token).map_err(|e| Error::Spotify(0, e.to_string()))
    }
}

pub fn save_token(dir: &Path, token: &str) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join("link-token");
    let tmp = dir.join("link-token.tmp");
    let mut f = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(token.as_bytes())?;
    f.sync_all()?;
    fs::rename(tmp, path)
}

/// The page that walks the listener through linking.
pub fn page(authorize: &str, problem: Option<&str>) -> String {
    let problem = problem.map_or(String::new(), |p| {
        format!("<p style=\"color:#c8321e\">{}</p>", escape(p))
    });
    format!(
        "<!DOCTYPE html><meta charset=utf-8><meta name=viewport content=\"width=device-width\">\
         <title>Y2 speaker</title>\
         <body style=\"font:17px system-ui;margin:28px;line-height:1.45\">\
         <h2>Link the Y2 speaker</h2>{problem}\
         <p><b>1.</b> Tap the button and choose <b>Agree</b>.</p>\
         <p><a href=\"{}\" target=\"_blank\" rel=\"noopener\" style=\"display:inline-block;\
         background:#1db954;color:#fff;padding:12px 20px;border-radius:24px;\
         text-decoration:none;font-weight:600\">Link speaker</a></p>\
         <p><b>2.</b> A page that <b>can't open</b> appears next. That is expected. Tap its \
         address bar, select the whole address and copy it.</p>\
         <p><b>3.</b> Come back to this tab, paste it here and tap Finish.</p>\
         <form action=\"/link\" method=\"get\">\
         <input name=\"url\" autocomplete=\"off\" placeholder=\"Paste the address here\" \
         style=\"width:100%;font:16px system-ui;padding:10px;box-sizing:border-box\">\
         <p><button style=\"font:17px system-ui;padding:10px 22px\">Finish</button></p></form>",
        escape(authorize)
    )
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_comes_from_the_pasted_address_with_its_state() {
        let p = Pending::new().unwrap();
        assert!(p.authorize.contains(CLIENT_ID));
        assert!(p
            .authorize
            .contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A8989%2Flogin"));
        let url = format!("http://127.0.0.1:8989/login?code=AQB-x_9&state={}", p.state);
        assert_eq!(p.code_from(&url).unwrap(), "AQB-x_9");
        assert!(p
            .code_from("http://127.0.0.1:8989/login?code=AQB&state=old")
            .is_err());
        assert!(p
            .code_from(&format!(
                "http://127.0.0.1:8989/login?error=access_denied&state={}",
                p.state
            ))
            .is_err());
        assert_eq!(p.code_from("  AQBbare  ").unwrap(), "AQBbare");
        assert!(p.code_from("").is_err());
    }

    #[test]
    fn the_token_is_left_private_and_linked_follows_credentials() {
        let dir = std::env::temp_dir().join(format!("reborn-speaker-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        save_token(&dir, "tok").unwrap();
        let meta = fs::metadata(dir.join("link-token")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert!(!linked_in(&dir));
        fs::write(dir.join("credentials.json"), "{}").unwrap();
        assert!(linked_in(&dir));
        fs::remove_file(dir.join("credentials.json")).unwrap();
        fs::write(dir.join("soloist"), "").unwrap();
        assert!(linked_in(&dir) && soloist_in(&dir));
        let _ = fs::remove_dir_all(&dir);
    }
}
