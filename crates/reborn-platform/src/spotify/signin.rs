//! Signing in from a phone: the player shows a QR code of its own little address; the phone opens
//! it and is sent on to Spotify's sign-in. Spotify only returns to https pages, so it returns to
//! the app's redirect page (`site/spotify-callback.html`), which forwards the code to the player
//! on the same Wi-Fi. The player's address travels in `state` with a random part only it knows;
//! the PKCE verifier never leaves the player.
use super::{crypto, exchange, Config, Tokens};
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
}

/// `<a.b.c.d>-<port>-<random>`: where the redirect page forwards to, and the proof.
pub fn state_for(host: Ipv4Addr, port: u16, nonce: &str) -> String {
    format!("{host}-{port}-{nonce}")
}

impl SignIn {
    pub fn start(config: Config, curl: String) -> io::Result<SignIn> {
        Self::start_on(config, curl, PORT)
    }

    pub fn start_on(config: Config, curl: String, port: u16) -> io::Result<SignIn> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let host = crate::share::own_address().unwrap_or(Ipv4Addr::LOCALHOST);
        let (verifier, challenge) = crypto::pkce()?;
        let nonce = crypto::base64url(&crypto::random(16)?);
        let state = state_for(host, port, &nonce);
        let authorize = super::authorize_url(&config, &challenge, &state);
        let stop = Arc::new(AtomicBool::new(false));
        let (send, result) = channel();
        let serving = stop.clone();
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
                        "/" => http::answer(
                            &mut out,
                            "302 Found",
                            "text/plain",
                            b"",
                            &[format!("Location: {authorize}")],
                        ),
                        "/callback" if request.param("state") == state => {
                            if !request.param("error").is_empty() {
                                page(&mut out, "Sign-in was cancelled. You can close this page.");
                                let _ = send.send(Err(super::Error::Spotify(
                                    0,
                                    "Sign-in was cancelled".into(),
                                )));
                                break;
                            }
                            let code = request.param("code").to_owned();
                            match exchange(&curl, &config, &code, &verifier) {
                                Ok(tokens) => {
                                    page(
                                        &mut out,
                                        "Signed in. Your Y2 is ready, you can close this page.",
                                    );
                                    let _ = send.send(Ok(tokens));
                                    break;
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
        })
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
