//! Signing in from a phone: the player shows a QR code of its own little address; the phone opens
//! it and is sent on to Spotify's sign-in. Spotify only returns to https pages, so it returns to
//! the app's redirect page (`site/spotify-callback.html`), which forwards the code to the player
//! on the same Wi-Fi. The player's address travels in `state` with a random part only it knows;
//! the PKCE verifier never leaves the player.
use super::{crypto, exchange, speaker, Config, Tokens};
use crate::share::http;
use std::io::{self, BufReader};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

/// The port the sign-in page listens on while the code is on screen.
pub const PORT: u16 = 8898;

pub struct SignIn {
    /// What the QR code holds: `http://<player>:<port>/`.
    pub address: String,
    stop: Arc<AtomicBool>,
    result: Receiver<Result<Tokens, super::Error>>,
    /// The speaker still waits to be linked (`speaker`), after the Web API sign-in if any.
    speaker_pending: Arc<AtomicBool>,
    /// The speaker was linked: librespot has its token.
    linked: Arc<AtomicBool>,
    /// Only the speaker is being linked (the Web API sign-in is there already).
    pub speaker_only: bool,
}

/// `<a.b.c.d>-<port>-<random>`: where the redirect page forwards to, and the proof.
pub fn state_for(host: Ipv4Addr, port: u16, nonce: &str) -> String {
    format!("{host}-{port}-{nonce}")
}

impl SignIn {
    /// Sign in to the Web API, then link the speaker unless librespot has credentials already.
    pub fn start(config: Config, curl: String) -> io::Result<SignIn> {
        Self::start_with(Some(config), !speaker::linked(), curl, PORT)
    }

    /// Link the speaker only.
    pub fn start_speaker(curl: String) -> io::Result<SignIn> {
        Self::start_with(None, true, curl, PORT)
    }

    pub fn start_on(config: Config, curl: String, port: u16) -> io::Result<SignIn> {
        Self::start_with(Some(config), false, curl, port)
    }

    pub fn start_with(
        config: Option<Config>,
        link_speaker: bool,
        curl: String,
        port: u16,
    ) -> io::Result<SignIn> {
        let speaker_only = config.is_none();
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let host = crate::share::own_address().unwrap_or(Ipv4Addr::LOCALHOST);
        let (verifier, challenge) = crypto::pkce()?;
        let nonce = crypto::base64url(&crypto::random(16)?);
        let state = state_for(host, port, &nonce);
        let authorize = config
            .as_ref()
            .map(|config| super::authorize_url(config, &challenge, &state));
        let pending = if link_speaker {
            Some(speaker::Pending::new()?)
        } else {
            None
        };
        let stop = Arc::new(AtomicBool::new(false));
        let speaker_pending = Arc::new(AtomicBool::new(link_speaker));
        let linked = Arc::new(AtomicBool::new(false));
        let (send, result) = channel();
        let serving = stop.clone();
        let (still_pending, now_linked) = (speaker_pending.clone(), linked.clone());
        let mut web_done = authorize.is_none();
        std::thread::Builder::new()
            .name("spotify-signin".into())
            .spawn(move || {
                while !serving.load(Ordering::Relaxed) {
                    let (stream, _) = match listener.accept() {
                        Ok(pair) => pair,
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(150));
                            continue;
                        }
                        Err(_) => continue,
                    };
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    let Ok(mut out) = stream.try_clone() else {
                        continue;
                    };
                    let mut reader = BufReader::new(stream);
                    let Ok(request) = http::read(&mut reader) else {
                        continue;
                    };
                    match request.path.as_str() {
                        "/" => match (&authorize, &pending) {
                            (Some(authorize), _) if !web_done => http::answer(
                                &mut out,
                                "302 Found",
                                "text/plain",
                                b"",
                                &[format!("Location: {authorize}")],
                            ),
                            (_, Some(pending)) => html(&mut out, &speaker::page(&pending.authorize, None)),
                            _ => page(&mut out, "All set. You can close this page."),
                        },
                        "/link" => {
                            let Some(pending) = &pending else {
                                page(&mut out, "All set. You can close this page.");
                                continue;
                            };
                            let outcome = pending
                                .code_from(request.param("url"))
                                .and_then(|code| pending.finish(&curl, &code).map_err(|e| e.message()));
                            match outcome {
                                Ok(()) => {
                                    page(
                                        &mut out,
                                        "Linked. In a few seconds the Y2 shows up as a speaker in \
                                         Spotify. You can close this page.",
                                    );
                                    still_pending.store(false, Ordering::Relaxed);
                                    now_linked.store(true, Ordering::Relaxed);
                                    if web_done {
                                        break;
                                    }
                                }
                                Err(problem) => html(
                                    &mut out,
                                    &speaker::page(&pending.authorize, Some(&problem)),
                                ),
                            }
                        }
                        "/callback" if !web_done && request.param("state") == state => {
                            if !request.param("error").is_empty() {
                                page(&mut out, "Sign-in was cancelled. You can close this page.");
                                let _ = send.send(Err(super::Error::Spotify(
                                    0,
                                    "Sign-in was cancelled".into(),
                                )));
                                break;
                            }
                            let code = request.param("code").to_owned();
                            let Some(config) = &config else { continue };
                            match exchange(&curl, config, &code, &verifier) {
                                Ok(tokens) => {
                                    let _ = send.send(Ok(tokens));
                                    web_done = true;
                                    match &pending {
                                        Some(pending) => html(
                                            &mut out,
                                            &speaker::page(
                                                &pending.authorize,
                                                Some("Signed in. One more step so the Y2 can play:"),
                                            ),
                                        ),
                                        None => {
                                            page(
                                                &mut out,
                                                "Signed in. Your Y2 is ready, you can close this page.",
                                            );
                                            break;
                                        }
                                    }
                                }
                                Err(e) => {
                                    page(&mut out, &format!("Sign-in failed: {}", e.message()));
                                    let _ = send.send(Err(e));
                                    break;
                                }
                            }
                        }
                        _ => http::answer(&mut out, "404 Not Found", "text/plain", b"", &[]),
                    }
                }
            })?;
        Ok(SignIn {
            address: match port {
                80 => format!("http://{host}/"),
                port => format!("http://{host}:{port}/"),
            },
            stop,
            result,
            speaker_pending,
            linked,
            speaker_only,
        })
    }

    /// Still serving the speaker's link page.
    pub fn speaker_pending(&self) -> bool {
        self.speaker_pending.load(Ordering::Relaxed)
    }

    /// The speaker was linked.
    pub fn linked(&self) -> bool {
        self.linked.load(Ordering::Relaxed)
    }

    /// The outcome once there is one.
    pub fn poll(&self) -> Option<Result<Tokens, super::Error>> {
        match self.result.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(super::Error::Offline("sign-in page stopped".into())))
            }
        }
    }
}

impl Drop for SignIn {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn html(out: &mut std::net::TcpStream, body: &str) {
    http::answer(
        out,
        "200 OK",
        "text/html; charset=utf-8",
        body.as_bytes(),
        &[],
    );
}

fn page(out: &mut std::net::TcpStream, text: &str) {
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let body = format!(
        "<!DOCTYPE html><meta charset=utf-8><meta name=viewport content=\"width=device-width\">\
         <title>Y2Reborn</title><body style=\"font:18px system-ui;margin:40px;text-align:center\">\
         <p>{escaped}</p>"
    );
    http::answer(
        out,
        "200 OK",
        "text/html; charset=utf-8",
        body.as_bytes(),
        &[],
    );
}
