//! Spotify on the player: the Spotify screens' requests, the sign-in page, and Now Playing while
//! librespot plays here.
//!
//! Web API calls block, so each runs in a worker and answers through a channel; answers to older
//! list requests are dropped. Playing is two steps: the Web API is asked to play on the device
//! librespot announces, then the queue gets one radio-like entry (`SPOTIFY_URL`) whose decoder
//! reads librespot's sound (`playback.rs`). Pausing, or playing anything else, pauses Spotify too,
//! so librespot does not keep playing into nothing.
use crate::*;
use reborn_core::spotify::{SpotifyItem, SpotifyRequest, SPOTIFY_URL};
use reborn_platform::spotify::{self, Client, Error, Listing, Playing, SignIn};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};

/// The list request answered now; a list arriving page by page stops when another is asked for.
static CURRENT: AtomicU64 = AtomicU64::new(0);
/// How long Spotify's own shuffle and repeat are not read back after one was changed here (the
/// next answer may still hold the old one).
const SETTING_HOLD: Duration = Duration::from_secs(4);

/// How often Now Playing asks what Spotify plays.
const POLL_EVERY: Duration = Duration::from_secs(3);
/// The longest wait for Soloist's song to get under way before the sound opens anyway.
const OPEN_WAIT: Duration = Duration::from_secs(4);
/// How long the sign-in code stays on screen.
const SIGN_IN_FOR: Duration = Duration::from_secs(10 * 60);

// A song's row rides along with Now Playing's answer; replies are few.
#[allow(clippy::large_enum_variant)]
enum Reply {
    Items(u64, Result<Vec<SpotifyItem>, Error>),
    /// One page of a long list: for the opened playlist or album (`tracks`) or the list; the
    /// first page replaces what was there.
    Page {
        sequence: u64,
        tracks: bool,
        first: bool,
        done: bool,
        items: Result<Vec<SpotifyItem>, Error>,
    },
    /// Whether this song is in Liked Songs.
    Liked(String, bool),
    /// Like or Unlike failed: the song is as it was (in Liked Songs or not).
    LikeFailed(String, bool, Error),
    Artist(u64, Result<Vec<SpotifyItem>, Error>),
    More(u64, Result<Vec<SpotifyItem>, Error>),
    /// Liked songs and saved albums, for Artists.
    Library(u64, Result<(Vec<SpotifyItem>, Vec<SpotifyItem>), Error>),
    Started(Result<(), Error>),
    Playing(Result<Option<Playing>, Error>),
    Name(String),
    /// A pause, resume, next or previous that failed.
    Control(Error),
}

struct State {
    started: bool,
    client: Option<Arc<Mutex<Client>>>,
    signin: Option<(SignIn, Instant)>,
    replies: (Sender<Reply>, Receiver<Reply>),
    sequence: u64,
    /// Spotify played through Reborn at the last tick.
    active: bool,
    /// The next start is the play request's own: no resume needed.
    just_played: bool,
    polling: bool,
    next_poll: Option<Instant>,
    /// When the speaker's link was last looked at.
    speaker_checked: Option<Instant>,
    /// Soloist: the sound opens once Spotify says the song is under way (or at this time at
    /// the latest). Opened at once, the player sat silent until paused and played again.
    open_by: Option<Instant>,
    /// The songs (addresses) of what was played last, in order: Now Playing's "3 of 9".
    context: Vec<String>,
    /// Shuffle or repeat was changed here: polls leave them alone until then.
    setting_held: Option<Instant>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            started: false,
            client: None,
            signin: None,
            replies: channel(),
            sequence: 0,
            active: false,
            just_played: false,
            polling: false,
            next_poll: None,
            speaker_checked: None,
            open_by: None,
            context: vec![],
            setting_held: None,
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// The station Spotify plays as (its picture: the song's album cover).
fn station(image: &str) -> reborn_core::RadioStation {
    reborn_core::RadioStation {
        name: "Spotify".into(),
        url: SPOTIFY_URL.into(),
        favicon: image.into(),
        ..Default::default()
    }
}

pub(crate) fn is_spotify(track: &Track) -> bool {
    track.is_radio() && track.path.as_os_str() == SPOTIFY_URL
}

/// A new list request: older answers, and pages still coming for them, are dropped.
fn next_sequence() -> u64 {
    STATE.with_borrow_mut(|s| {
        s.sequence += 1;
        CURRENT.store(s.sequence, Ordering::SeqCst);
        s.sequence
    })
}

/// A seed for shuffling from the clock.
fn seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
}

impl Runtime {
    fn spotify_client(&self) -> Option<Arc<Mutex<Client>>> {
        STATE.with_borrow(|s| s.client.clone())
    }

    /// Run `work` with the client in a worker; its answer arrives as a `Reply`.
    fn spotify_spawn(
        &self,
        name: &str,
        work: impl FnOnce(&mut Client) -> Reply + Send + 'static,
    ) -> Result<(), String> {
        let client = self.spotify_client().ok_or("Sign in to Spotify first")?;
        let reply = STATE.with_borrow(|s| s.replies.0.clone());
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let answer = {
                    let mut client = client.lock().unwrap_or_else(|e| e.into_inner());
                    work(&mut client)
                };
                let _ = reply.send(answer);
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// The app's details and a saved sign-in, read once.
    fn spotify_start(&mut self) {
        if STATE.with_borrow(|s| s.started) {
            return;
        }
        if spotify::speaker::soloist() {
            spotify::stream::prime();
        }
        let config = spotify::config(&self.storage_roots());
        let path = spotify::tokens_path(&self.root);
        self.ui.spotify.available = config.is_some();
        let client = config
            .zip(spotify::load_tokens(&path))
            .map(|(config, tokens)| {
                self.ui.spotify.user = Some(if tokens.name.is_empty() {
                    "Signed in".into()
                } else {
                    tokens.name.clone()
                });
                Arc::new(Mutex::new(Client::new(config, tokens, path)))
            });
        STATE.with_borrow_mut(|s| {
            s.started = true;
            s.client = client;
        });
    }

    pub(crate) fn spotify(&mut self, request: SpotifyRequest) -> Result<(), String> {
        self.spotify_start();
        match request {
            SpotifyRequest::SignIn => {
                // The details may have been copied since the player started.
                let config = spotify::config(&self.storage_roots())
                    .ok_or("Copy Spotify/spotify.json to Internal Storage first")?;
                if !self.ui.online() {
                    return Err("Connect to Wi-Fi to sign in".into());
                }
                let signin = SignIn::start(config, "/usr/bin/curl".into())
                    .map_err(|e| format!("Couldn't start the sign-in: {e}"))?;
                self.ui.spotify.available = true;
                self.ui.spotify.signin = Some(signin.address.clone());
                self.ui.spotify.signin_speaker = false;
                STATE.with_borrow_mut(|s| s.signin = Some((signin, Instant::now())));
                self.log.emit(
                    Level::Info,
                    "spotify",
                    "signin_started",
                    "Spotify sign-in started",
                    None,
                    json!({}),
                );
            }
            SpotifyRequest::LinkSpeaker => {
                if !self.ui.online() {
                    return Err("Connect to Wi-Fi to link the speaker".into());
                }
                let signin = SignIn::start_speaker("/usr/bin/curl".into())
                    .map_err(|e| format!("Couldn't start linking: {e}"))?;
                self.ui.spotify.signin = Some(signin.address.clone());
                self.ui.spotify.signin_speaker = true;
                STATE.with_borrow_mut(|s| s.signin = Some((signin, Instant::now())));
            }
            SpotifyRequest::CancelSignIn => {
                STATE.with_borrow_mut(|s| s.signin = None);
                self.ui.spotify.signin = None;
                self.ui.spotify.signin_speaker = false;
            }
            SpotifyRequest::SignOut => {
                if self.model.current().is_some_and(is_spotify) {
                    self.spotify_control("spotify-pause", Client::pause);
                }
                spotify::forget_tokens(&spotify::tokens_path(&self.root))
                    .map_err(|e| format!("Couldn't sign out: {e}"))?;
                STATE.with_borrow_mut(|s| s.client = None);
                spotify::speaker::unlink();
                self.ui.spotify.speaker_linked = false;
                self.ui.spotify.user = None;
                self.ui.spotify.items.clear();
                self.ui.spotify.tracks.clear();
                self.ui.flash("Signed out of Spotify");
            }
            SpotifyRequest::Playlists | SpotifyRequest::Liked => {
                let listing = if request == SpotifyRequest::Liked {
                    Listing::Liked
                } else {
                    Listing::Playlists
                };
                self.spotify_pages(listing, false)?;
            }
            SpotifyRequest::Albums | SpotifyRequest::Search(_) | SpotifyRequest::Recent => {
                let sequence = next_sequence();
                self.spotify_spawn("spotify-list", move |c| {
                    Reply::Items(
                        sequence,
                        match request {
                            SpotifyRequest::Recent => c.recent(),
                            SpotifyRequest::Albums => c.albums().map(|mut a| {
                                a.sort_by_cached_key(|i| {
                                    reborn_core::sort::sort_key(
                                        &i.name,
                                        reborn_core::sort::SortAs::Title,
                                    )
                                });
                                a
                            }),
                            SpotifyRequest::Search(text) => c.search(&text),
                            _ => Ok(vec![]),
                        },
                    )
                })?;
            }
            SpotifyRequest::Artists => {
                let sequence = next_sequence();
                self.spotify_spawn("spotify-library", move |c| {
                    Reply::Library(
                        sequence,
                        c.liked().and_then(|songs| Ok((songs, c.albums()?))),
                    )
                })?;
            }
            SpotifyRequest::PlayArtistSong(index) => {
                let songs: Vec<&SpotifyItem> = self
                    .ui
                    .spotify
                    .artist
                    .iter()
                    .filter(|i| i.is_track())
                    .collect();
                let chosen = self.ui.spotify.artist.get(index).ok_or("Not found")?;
                let offset = songs.iter().position(|s| s.uri == chosen.uri).unwrap_or(0);
                let uris = songs.iter().map(|s| s.uri.clone()).collect();
                self.spotify_play(uris, None, offset, self.spotify_unshuffle())?;
            }
            SpotifyRequest::MoreSongs => {
                let Some(SpotifyRequest::Search(query)) = self.ui.spotify.last_request.clone()
                else {
                    self.ui.spotify.more_loading = false;
                    return Ok(());
                };
                let offset = self
                    .ui
                    .spotify
                    .items
                    .iter()
                    .filter(|i| i.is_track())
                    .count();
                let sequence = STATE.with_borrow(|s| s.sequence);
                self.spotify_spawn("spotify-more", move |c| {
                    Reply::More(sequence, c.more_songs(&query, offset))
                })?;
            }
            SpotifyRequest::Artist(_) | SpotifyRequest::GoArtist(_) => {
                let item = match request {
                    SpotifyRequest::GoArtist(item) => item,
                    SpotifyRequest::Artist(index) => self
                        .ui
                        .spotify
                        .items
                        .get(index)
                        .cloned()
                        .ok_or("Not found")?,
                    _ => return Ok(()),
                };
                let sequence = next_sequence();
                self.spotify_spawn("spotify-artist", move |c| {
                    Reply::Artist(sequence, c.artist_albums(&item))
                })?;
            }
            SpotifyRequest::Open(index) => {
                let item = self
                    .ui
                    .spotify
                    .opened
                    .clone()
                    .or_else(|| self.ui.spotify.items.get(index).cloned())
                    .ok_or("Not found")?;
                self.spotify_pages(Listing::Opened(Box::new(item)), true)?;
            }
            SpotifyRequest::PlayItem(index) => {
                // The songs of the list from this one on (albums and playlists skipped).
                let songs: Vec<&SpotifyItem> = self
                    .ui
                    .spotify
                    .items
                    .iter()
                    .filter(|i| i.is_track())
                    .collect();
                let chosen = self.ui.spotify.items.get(index).ok_or("Not found")?;
                let offset = songs.iter().position(|s| s.uri == chosen.uri).unwrap_or(0);
                let uris = songs.iter().map(|s| s.uri.clone()).collect();
                self.spotify_play(uris, None, offset, self.spotify_unshuffle())?;
            }
            SpotifyRequest::PlayTrack(index) => {
                let opened = self.ui.spotify.opened.clone().ok_or("Not found")?;
                // By the song's address: the list leaves out what Spotify can't play here.
                let song = self
                    .ui
                    .spotify
                    .tracks
                    .get(index)
                    .ok_or("Not found")?
                    .uri
                    .clone();
                self.spotify_play(vec![song], Some(opened.uri), 0, self.spotify_unshuffle())?;
            }
            SpotifyRequest::PlayAll => {
                let opened = self.ui.spotify.opened.clone().ok_or("Not found")?;
                self.spotify_play(vec![], Some(opened.uri), 0, self.spotify_unshuffle())?;
            }
            SpotifyRequest::ShuffleOpened => {
                let opened = self.ui.spotify.opened.clone().ok_or("Not found")?;
                // A random first song: Spotify's shuffle goes on from whatever plays first.
                let tracks = &self.ui.spotify.tracks;
                let first: Vec<String> = if tracks.is_empty() {
                    vec![]
                } else {
                    vec![tracks[(seed() % tracks.len() as u64) as usize].uri.clone()]
                };
                self.spotify_play(first, Some(opened.uri), 0, Some(true))?;
            }
            SpotifyRequest::ShuffleList => {
                let mut songs: Vec<String> = self
                    .ui
                    .spotify
                    .items
                    .iter()
                    .filter(|i| i.is_track())
                    .map(|i| i.uri.clone())
                    .collect();
                if songs.is_empty() {
                    return Err("No songs to shuffle".into());
                }
                reborn_core::queue::shuffle_from(&mut songs, 0, seed());
                self.spotify_play(songs, None, 0, Some(true))?;
            }
            SpotifyRequest::SetShuffle(on) => {
                self.ui.spotify.shuffle = on;
                self.spotify_setting("spotify-shuffle", move |c| c.set_shuffle(on, None));
            }
            SpotifyRequest::SetRepeat(repeat) => {
                self.ui.spotify.repeat = repeat;
                self.spotify_setting("spotify-repeat", move |c| c.set_repeat(repeat));
            }
            SpotifyRequest::Queue(song) => {
                self.spotify_spawn("spotify-queue", move |c| match c.queue(&song.uri) {
                    Ok(()) => Reply::Name(String::new()),
                    Err(e) => Reply::Control(e),
                })?;
            }
            SpotifyRequest::Like(song, like) => {
                self.spotify_spawn("spotify-like", move |c| match c.like(&song.uri, like) {
                    Ok(()) => Reply::Liked(song.uri, like),
                    Err(e) => Reply::LikeFailed(song.uri, !like, e),
                })?;
            }
        }
        self.dirty.mark_render();
        Ok(())
    }

    /// A shuffle or repeat change, sent to Spotify; polls leave it be for a moment.
    fn spotify_setting(
        &mut self,
        name: &str,
        op: impl FnOnce(&mut Client) -> Result<(), Error> + Send + 'static,
    ) {
        STATE.with_borrow_mut(|s| s.setting_held = Some(Instant::now() + SETTING_HOLD));
        let _ = self.spotify_spawn(name, move |c| match op(c) {
            Ok(()) => Reply::Name(String::new()),
            Err(e) => Reply::Control(e),
        });
    }

    /// Playing a song or a whole list plays it in order, as the iPod did: shuffle goes off.
    fn spotify_unshuffle(&self) -> Option<bool> {
        self.ui.spotify.shuffle.then_some(false)
    }

    /// A long list page by page: each page shows as it arrives, and the next is asked for only
    /// while this list is still the one wanted. The client is free between pages, so a song
    /// can be played meanwhile.
    fn spotify_pages(&mut self, listing: Listing, tracks: bool) -> Result<(), String> {
        if !listing.valid() {
            return Err("Not found".into());
        }
        let client = self.spotify_client().ok_or("Sign in to Spotify first")?;
        let reply = STATE.with_borrow(|s| s.replies.0.clone());
        let sequence = next_sequence();
        self.ui.spotify.paging = false;
        std::thread::Builder::new()
            .name("spotify-pages".into())
            .spawn(move || {
                let mut next = Some(listing.first());
                let (mut first, mut count) = (true, 0);
                while let Some(url) = next.take() {
                    if CURRENT.load(Ordering::SeqCst) != sequence {
                        return;
                    }
                    let page = {
                        let mut c = client.lock().unwrap_or_else(|e| e.into_inner());
                        c.page(&url, |v| listing.pick(v))
                    };
                    let (items, done) = match page {
                        Ok((items, more)) => {
                            count += items.len();
                            next = more.filter(|_| count < spotify::MAX_PAGED_ROWS);
                            (Ok(items), next.is_none())
                        }
                        Err(e) => (Err(e), true),
                    };
                    let _ = reply.send(Reply::Page {
                        sequence,
                        tracks,
                        first,
                        done,
                        items,
                    });
                    first = false;
                }
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Ask Spotify to play on this player; the sound starts when it answers. `shuffle`: set
    /// Spotify's shuffle so once the song plays.
    fn spotify_play(
        &mut self,
        uris: Vec<String>,
        context: Option<String>,
        offset: usize,
        shuffle: Option<bool>,
    ) -> Result<(), String> {
        if !self.ui.online() {
            return Err("Connect to Wi-Fi to play Spotify".into());
        }
        let context_songs = if context.is_some() {
            self.ui
                .spotify
                .tracks
                .iter()
                .map(|t| t.uri.clone())
                .collect()
        } else {
            uris.clone()
        };
        if let Some(on) = shuffle {
            self.ui.spotify.shuffle = on;
            STATE.with_borrow_mut(|s| s.setting_held = Some(Instant::now() + SETTING_HOLD));
        }
        STATE.with_borrow_mut(|s| s.context = context_songs);
        self.ui.spotify.place = None;
        // Up to 100 songs go with one request, starting with the chosen one.
        let uris: Vec<String> = uris.into_iter().skip(offset).take(100).collect();
        self.spotify_spawn("spotify-play", move |c| {
            // Soloist drops off Spotify's device list once another player takes over or it
            // sits idle; ask it to sign back in as a speaker, then look again.
            let mut found = c.device();
            if matches!(found, Ok(None)) && spotify::speaker::soloist() {
                let _ = spotify::speaker::soloist_ctl("activate");
                for _ in 0..8 {
                    std::thread::sleep(Duration::from_millis(750));
                    found = c.device();
                    if !matches!(found, Ok(None)) {
                        break;
                    }
                }
            }
            let result = found.and_then(|device| match device {
                Some(device) => {
                    c.play(&device, &uris, context.as_deref())?;
                    if let Some(on) = shuffle {
                        let _ = c.set_shuffle(on, Some(&device));
                    }
                    Ok(())
                }
                None => Err(Error::Spotify(404, "No device".into())),
            });
            Reply::Started(result)
        })?;
        self.ui.flash("Starting Spotify…");
        Ok(())
    }

    /// Spotify plays on this player now: one radio-like entry whose sound is librespot's.
    fn spotify_listen(&mut self) -> Result<(), String> {
        self.save_book();
        let entry = station("");
        self.model.replace_queue(vec![Track::radio(&entry)], 0)?;
        self.model.set_source("Spotify", None);
        self.radio_live = None;
        self.radio_list.clear();
        self.radio_current = None;
        self.ui.radio.now = Some(entry);
        self.ui.radio.set_song(None);
        self.radio_art = None;
        self.radio_art_pending = None;
        self.art = false;
        if spotify::speaker::soloist() {
            STATE.with_borrow_mut(|s| {
                s.just_played = true;
                s.open_by = Some(Instant::now() + OPEN_WAIT);
                s.next_poll = Some(Instant::now() + Duration::from_millis(400));
            });
            self.ui.flash("Starting Spotify…");
            return Ok(());
        }
        STATE.with_borrow_mut(|s| {
            s.just_played = true;
            s.next_poll = Some(Instant::now() + Duration::from_secs(1));
        });
        self.load()?;
        self.log.emit(
            Level::Info,
            "spotify",
            "started",
            "Spotify started",
            None,
            json!({}),
        );
        Ok(())
    }

    fn spotify_control(&self, name: &str, op: fn(&mut Client) -> Result<(), Error>) {
        let _ = self.spotify_spawn(name, move |c| match op(c) {
            Ok(()) => Reply::Name(String::new()),
            Err(e) => Reply::Control(e),
        });
    }

    /// Next or Previous while Spotify plays: Spotify's own.
    pub(crate) fn spotify_skip(&mut self, delta: i32) -> bool {
        if !self.model.current().is_some_and(is_spotify) {
            return false;
        }
        // Soloist skips itself first: the Web API refuses skips within songs it was given as a
        // list ("Restriction violated").
        if delta > 0 {
            self.spotify_control("spotify-next", |c| {
                if spotify::speaker::soloist() && spotify::speaker::soloist_ctl("next").is_ok() {
                    return Ok(());
                }
                c.skip_next()
            });
        } else {
            self.spotify_control("spotify-previous", |c| {
                if spotify::speaker::soloist() && spotify::speaker::soloist_ctl("prev").is_ok() {
                    return Ok(());
                }
                c.skip_previous()
            });
        }
        STATE.with_borrow_mut(|s| s.next_poll = Some(Instant::now() + Duration::from_millis(300)));
        true
    }

    fn spotify_error(&mut self, error: &Error) {
        if *error == Error::SignedOut {
            let _ = spotify::forget_tokens(&spotify::tokens_path(&self.root));
            STATE.with_borrow_mut(|s| s.client = None);
            self.ui.spotify.user = None;
        }
        self.log.emit(
            Level::Warn,
            "spotify",
            "request_failed",
            &error.message(),
            None,
            json!({"kind":format!("{error:?}").split('(').next().unwrap_or("")}),
        );
    }

    fn spotify_reply(&mut self, reply: Reply) {
        let sequence = STATE.with_borrow(|s| s.sequence);
        match reply {
            Reply::Items(n, result) | Reply::Artist(n, result) | Reply::More(n, result)
                if n != sequence =>
            {
                let _ = result;
            }
            Reply::Library(n, _) if n != sequence => {}
            Reply::Page { sequence: n, .. } if n != sequence => {}
            Reply::Page {
                tracks,
                first,
                done,
                items,
                ..
            } => {
                self.ui.spotify.loading = false;
                self.ui.spotify.paging = !done;
                match items {
                    Ok(items) => {
                        if !tracks
                            && matches!(self.ui.spotify.last_request, Some(SpotifyRequest::Liked))
                        {
                            self.ui
                                .spotify
                                .liked
                                .extend(items.iter().map(|i| i.uri.clone()));
                        }
                        let list = if tracks {
                            &mut self.ui.spotify.tracks
                        } else {
                            &mut self.ui.spotify.items
                        };
                        if first {
                            *list = items;
                        } else {
                            list.extend(items);
                        }
                    }
                    Err(e) if first => {
                        self.ui.spotify.error = Some(e.message());
                        self.spotify_error(&e);
                    }
                    Err(e) => self.ui.flash(e.message()),
                }
            }
            Reply::LikeFailed(uri, liked, e) => {
                if liked {
                    self.ui.spotify.liked.insert(uri);
                } else {
                    self.ui.spotify.liked.remove(&uri);
                }
                self.ui.flash(e.message());
                self.spotify_error(&e);
            }
            Reply::Liked(uri, liked) => {
                if liked {
                    self.ui.spotify.liked.insert(uri);
                } else {
                    self.ui.spotify.liked.remove(&uri);
                }
            }
            Reply::Library(_, result) => {
                self.ui.spotify.loading = false;
                match result {
                    Ok((songs, albums)) => {
                        self.ui.spotify.items = library_artists(&songs, &albums);
                        self.ui.spotify.library = songs.into_iter().chain(albums).collect();
                    }
                    Err(e) => {
                        self.ui.spotify.error = Some(e.message());
                        self.spotify_error(&e);
                    }
                }
            }
            Reply::Items(_, result) => {
                self.ui.spotify.loading = false;
                match result {
                    Ok(items) => self.ui.spotify.items = items,
                    Err(e) => {
                        self.ui.spotify.error = Some(e.message());
                        self.spotify_error(&e);
                    }
                }
            }
            Reply::Artist(_, result) => {
                self.ui.spotify.loading = false;
                match result {
                    Ok(albums) => self.ui.spotify.artist = albums,
                    Err(e) => {
                        self.ui.spotify.error = Some(e.message());
                        self.spotify_error(&e);
                    }
                }
            }
            Reply::More(_, result) => {
                self.ui.spotify.more_loading = false;
                match result {
                    Ok(songs) => {
                        let items = &mut self.ui.spotify.items;
                        let fresh: Vec<SpotifyItem> = songs
                            .into_iter()
                            .filter(|s| !items.iter().any(|i| i.uri == s.uri))
                            .collect();
                        if fresh.is_empty() {
                            self.ui.spotify.no_more = true;
                        }
                        let at = items
                            .iter()
                            .rposition(|i| i.is_track())
                            .map_or(0, |p| p + 1);
                        items.splice(at..at, fresh);
                    }
                    Err(e) => self.ui.flash(e.message()),
                }
            }
            Reply::Started(Ok(())) => {
                if let Err(e) = self.spotify_listen() {
                    self.ui.flash(e);
                }
            }
            Reply::Started(Err(e)) | Reply::Control(e) => {
                self.ui.flash(e.message());
                self.spotify_error(&e);
            }
            Reply::Playing(result) => {
                STATE.with_borrow_mut(|s| s.polling = false);
                match result {
                    Ok(Some(playing)) => self.spotify_now(playing),
                    Ok(None) => {}
                    Err(e) => self.spotify_error(&e),
                }
            }
            Reply::Name(name) if !name.is_empty() => {
                self.ui.spotify.user = Some(name.clone());
                let path = spotify::tokens_path(&self.root);
                if let Some(mut tokens) = spotify::load_tokens(&path) {
                    tokens.name = name;
                    let _ = spotify::save_tokens(&path, &tokens);
                }
            }
            Reply::Name(_) => {}
        }
        self.dirty.mark_render();
    }

    /// The song Spotify plays, on Now Playing and the Spotify menu.
    /// Open Spotify's sound now (Soloist's song is under way, or the wait ran out).
    fn spotify_open(&mut self) {
        STATE.with_borrow_mut(|s| {
            s.open_by = None;
            s.next_poll = Some(Instant::now() + Duration::from_secs(1));
        });
        if !self.model.current().is_some_and(is_spotify) {
            return;
        }
        if let Err(e) = self.load() {
            self.ui.flash(e);
        }
    }

    fn spotify_now(&mut self, playing: Playing) {
        if !self.model.current().is_some_and(is_spotify) {
            return;
        }
        if playing.playing
            && playing.progress_ms >= 300
            && STATE.with_borrow(|s| s.open_by.is_some())
        {
            self.spotify_open();
        }
        let place = STATE.with_borrow(|s| {
            (!s.context.is_empty()).then(|| {
                (
                    s.context
                        .iter()
                        .position(|u| *u == playing.uri)
                        .map(|i| i + 1),
                    s.context.len(),
                )
            })
        });
        self.ui.spotify.place = place;
        if STATE.with_borrow(|s| s.setting_held.is_none_or(|t| Instant::now() >= t)) {
            self.ui.spotify.shuffle = playing.shuffle;
            self.ui.spotify.repeat = playing.repeat;
        }
        let new_song = self.ui.spotify.playing.as_ref().map(|p| &p.uri) != Some(&playing.uri);
        if new_song {
            let uri = playing.uri.clone();
            let _ = self.spotify_spawn("spotify-liked", move |c| match c.is_liked(&uri) {
                Ok(liked) => Reply::Liked(uri, liked),
                Err(_) => Reply::Name(String::new()),
            });
        }
        self.ui.spotify.playing = Some(playing.item.clone());
        self.ui.spotify.clock = Some(reborn_ui::SpotifyClock {
            progress_ms: playing.progress_ms,
            duration_ms: playing.duration_ms,
            at: Instant::now(),
        });
        self.dirty.mark_render();
        let line = format!("{} - {}", playing.artist, playing.title);
        if self.radio_live.as_deref() != Some(line.as_str()) {
            self.ui.radio.set_song(Some(&line));
            self.radio_live = Some(line);
            self.ui.spotify.now = Some(if playing.artist.is_empty() {
                playing.title.clone()
            } else {
                format!("{} · {}", playing.title, playing.artist)
            });
            let position = self.model.queue_position;
            if let Some(track) = self.model.queue.get_mut(position) {
                track.title = playing.title.clone();
                track.artist = playing.artist.clone();
                track.album = playing.album.clone();
            }
            // The album cover becomes the picture, as a station's logo does.
            if self.ui.radio.now.as_ref().map(|s| s.favicon.as_str()) != Some(&playing.image) {
                self.ui.radio.now = Some(station(&playing.image));
                self.radio_art = None;
                self.radio_art_pending = None;
                self.art = false;
            }
            self.dirty.mark_both();
        }
    }

    pub(crate) fn spotify_tick(&mut self) {
        self.spotify_start();
        let check = STATE.with_borrow_mut(|s| {
            let due = s
                .speaker_checked
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(5));
            if due {
                s.speaker_checked = Some(Instant::now());
            }
            due
        });
        if check {
            let linked = spotify::speaker::linked();
            if linked != self.ui.spotify.speaker_linked {
                self.ui.spotify.speaker_linked = linked;
                self.dirty.mark_render();
            }
        }
        // The sign-in page: done, failed or timed out.
        let outcome = STATE.with_borrow_mut(|s| match &s.signin {
            Some((signin, started)) => {
                if started.elapsed() > SIGN_IN_FOR {
                    s.signin = None;
                    Some(Err(Error::Spotify(0, "The sign-in timed out".into())))
                } else if signin.linked() {
                    s.signin = None;
                    Some(Ok(None))
                } else {
                    let outcome = signin.poll();
                    // Signed in to the Web API: the page goes on to the speaker's step if any.
                    if outcome.as_ref().is_some_and(|o| o.is_err())
                        || (outcome.is_some() && !signin.speaker_pending())
                    {
                        s.signin = None;
                    }
                    outcome.map(|o| o.map(Some))
                }
            }
            None => None,
        });
        let still_open = STATE.with_borrow(|s| s.signin.is_some());
        if let Some(outcome) = outcome {
            if still_open {
                self.ui.spotify.signin_speaker = true;
            } else {
                self.ui.spotify.signin = None;
                self.ui.spotify.signin_speaker = false;
            }
            match outcome {
                Ok(None) => {
                    self.ui.spotify.speaker_linked = true;
                    self.ui.flash("Speaker linked");
                    self.log.emit(
                        Level::Info,
                        "spotify",
                        "speaker_linked",
                        "Spotify speaker linked",
                        None,
                        json!({}),
                    );
                }
                Ok(Some(tokens)) => {
                    let path = spotify::tokens_path(&self.root);
                    let config = spotify::config(&self.storage_roots());
                    match (spotify::save_tokens(&path, &tokens), config) {
                        (Ok(()), Some(config)) => {
                            let client = Arc::new(Mutex::new(Client::new(config, tokens, path)));
                            STATE.with_borrow_mut(|s| s.client = Some(client));
                            self.ui.spotify.user = Some("Signed in".into());
                            self.ui.flash("Signed in to Spotify");
                            let _ = self.spotify_spawn("spotify-me", |c| {
                                Reply::Name(c.me().unwrap_or_default())
                            });
                            self.log.emit(
                                Level::Info,
                                "spotify",
                                "signed_in",
                                "Signed in to Spotify",
                                None,
                                json!({}),
                            );
                        }
                        (Err(e), _) => self.ui.flash(format!("Couldn't save the sign-in: {e}")),
                        (_, None) => self.ui.flash("Spotify's app details went missing"),
                    }
                }
                Err(e) => {
                    self.ui.spotify.error = Some(e.message());
                    self.ui.flash(e.message());
                }
            }
            self.dirty.mark_render();
        }
        let replies: Vec<Reply> = STATE.with_borrow(|s| s.replies.1.try_iter().collect());
        for reply in replies {
            self.spotify_reply(reply);
        }
        // Spotify pauses when its sound stops here, and goes on when it plays again.
        let spotify = self.model.current().is_some_and(is_spotify);
        let active = spotify
            && matches!(
                self.model.playback,
                PlaybackState::Playing | PlaybackState::Buffering
            );
        let (was, just_played) = STATE.with_borrow_mut(|s| {
            let was = std::mem::replace(&mut s.active, active);
            let just = s.just_played;
            if active {
                s.just_played = false;
            }
            (was, just)
        });
        // Soloist pauses and goes on itself first: the Web API's resume can start the song over.
        // While a new song's sound waits to open, nothing plays here, and that is no pause.
        if was && !active && STATE.with_borrow(|s| s.open_by.is_none()) {
            self.spotify_control("spotify-pause", |c| {
                if spotify::speaker::soloist() && spotify::speaker::soloist_ctl("pause").is_ok() {
                    return Ok(());
                }
                c.pause()
            });
        } else if active && !was && !just_played {
            self.spotify_control("spotify-resume", |c| {
                if spotify::speaker::soloist() && spotify::speaker::soloist_ctl("play").is_ok() {
                    return Ok(());
                }
                c.resume()
            });
        }
        if !spotify {
            self.ui.spotify.now = None;
            self.ui.spotify.playing = None;
            return;
        }
        let waiting = STATE.with_borrow(|s| s.open_by);
        if let Some(by) = waiting {
            if Instant::now() >= by {
                self.spotify_open();
            } else if STATE
                .with_borrow(|s| !s.polling && s.next_poll.is_none_or(|t| Instant::now() >= t))
            {
                STATE.with_borrow_mut(|s| {
                    s.polling = true;
                    s.next_poll = Some(Instant::now() + Duration::from_millis(400));
                });
                if self
                    .spotify_spawn("spotify-now", |c| Reply::Playing(c.playing()))
                    .is_err()
                {
                    STATE.with_borrow_mut(|s| s.polling = false);
                }
            }
            return;
        }
        let due = STATE.with_borrow(|s| {
            active && !s.polling && s.next_poll.is_none_or(|t| Instant::now() >= t)
        });
        if due {
            STATE.with_borrow_mut(|s| {
                s.polling = true;
                s.next_poll = Some(Instant::now() + POLL_EVERY);
            });
            if self
                .spotify_spawn("spotify-now", |c| Reply::Playing(c.playing()))
                .is_err()
            {
                STATE.with_borrow_mut(|s| s.polling = false);
            }
        }
    }
}

/// An artist's name as the library sorts it: case, accents and a leading "The " ignored, so the
/// fast-scroll letter matches the order.
fn sort_name(name: &str) -> String {
    reborn_core::sort::sort_key(name, reborn_core::sort::SortAs::Artist)
}

/// The artists of liked songs and saved albums, A to Z, each with how much of theirs is saved.
fn library_artists(songs: &[SpotifyItem], albums: &[SpotifyItem]) -> Vec<SpotifyItem> {
    let mut counts: std::collections::BTreeMap<String, (String, usize, usize)> = Default::default();
    for song in songs.iter().filter(|s| !s.artist.is_empty()) {
        counts
            .entry(sort_name(&song.artist))
            .or_insert((song.artist.clone(), 0, 0))
            .1 += 1;
    }
    for album in albums.iter().filter(|a| !a.artist.is_empty()) {
        counts
            .entry(sort_name(&album.artist))
            .or_insert((album.artist.clone(), 0, 0))
            .2 += 1;
    }
    let plural = |n: usize, one: &str, many: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    };
    counts
        .into_values()
        .map(|(name, songs, albums)| SpotifyItem {
            kind: reborn_core::spotify::SpotifyKind::Artist,
            uri: format!("library:artist:{name}"),
            extra: [
                plural(albums, "album", "albums"),
                plural(songs, "song", "songs"),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · "),
            artist: name.clone(),
            name,
            ..Default::default()
        })
        .collect()
}

#[cfg(test)]
mod library_tests {
    use super::*;
    use reborn_core::spotify::SpotifyKind;

    fn item(kind: SpotifyKind, name: &str, artist: &str) -> SpotifyItem {
        SpotifyItem {
            kind,
            name: name.into(),
            artist: artist.into(),
            ..Default::default()
        }
    }

    #[test]
    fn artists_come_a_to_z_ignoring_the_with_what_is_saved() {
        let songs = [
            item(SpotifyKind::Track, "Edmonton", "Mac DeMarco"),
            item(SpotifyKind::Track, "Chamber", "Mac DeMarco"),
            item(SpotifyKind::Track, "Last Nite", "The Strokes"),
            item(SpotifyKind::Track, "Odd", "Tyler, The Creator"),
        ];
        let albums = [item(SpotifyKind::Album, "Salad Days", "Mac DeMarco")];
        let artists = library_artists(&songs, &albums);
        let names: Vec<&str> = artists.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Mac DeMarco", "The Strokes", "Tyler, The Creator"]);
        assert_eq!(artists[0].extra, "1 album · 2 songs");
        assert!(artists
            .iter()
            .all(|a| a.id.is_empty() && a.kind == SpotifyKind::Artist));
    }
}
