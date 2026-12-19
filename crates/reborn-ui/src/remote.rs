//! Remote Library: a home server's catalog on the wheel. Home > Remote Library offers Search and
//! All Albums; a search shows albums, then songs; an album shows its songs under its cover, and
//! a song plays in Now Playing with the album after it.
//!
//! The screens only ask (`Effect::RemoteLibrary`) and show what the player hands back
//! (`RemoteView`); the catalog itself is a `MediaLibraryProvider` in the player.
use crate::pages::{row, Page};
use crate::{keyboard, Item, Ui};
use reborn_core::remote_library::{
    length_text, CatalogAlbum, CatalogTrack, RemoteRequest, SearchResults,
};
use reborn_core::{AppModel, Effect, Screen};
use std::cell::RefCell;

/// The Remote Library as its screens show it.
#[derive(Debug, Default)]
pub struct RemoteView {
    /// The catalog's name, under the menu ("Demo Catalog", a server's name).
    pub source: String,
    /// The last search's words; empty for All Albums.
    pub query: String,
    pub results: SearchResults,
    /// The opened album, and its songs.
    pub opened: Option<CatalogAlbum>,
    pub tracks: Vec<CatalogTrack>,
    pub loading: bool,
    pub error: Option<String>,
    pub last_request: Option<RemoteRequest>,
    /// Covers the last frame drew without their picture: (thumbnail key, cover id).
    wanted_covers: RefCell<Vec<(u64, String)>>,
}

impl RemoteView {
    /// A cover's thumbnail key: never a library cover's (its top bit is set).
    pub fn cover_key(cover_id: &str) -> u64 {
        reborn_core::logo_key(&format!("remote-cover:{cover_id}"))
    }
    pub(crate) fn want_cover(&self, cover_id: &str) {
        let key = Self::cover_key(cover_id);
        let mut wanted = self.wanted_covers.borrow_mut();
        if wanted.len() < 16 && !wanted.iter().any(|(k, _)| *k == key) {
            wanted.push((key, cover_id.to_owned()));
        }
    }
    /// Covers the last `draw` could not show yet; the player asks the provider for them.
    pub fn take_wanted_covers(&self) -> Vec<(u64, String)> {
        std::mem::take(&mut self.wanted_covers.borrow_mut())
    }
    /// A request is on its way: what it replaces is cleared.
    fn asking(&mut self, request: &RemoteRequest) {
        self.loading = true;
        self.error = None;
        self.last_request = Some(request.clone());
        match request {
            RemoteRequest::Search(_) => self.results = SearchResults::default(),
            RemoteRequest::Open(_) => self.tracks.clear(),
            _ => {}
        }
    }
}

/// "Test Artist 1 · 2024".
pub(crate) fn album_detail(a: &CatalogAlbum) -> String {
    if a.year == 0 {
        a.artist.clone()
    } else {
        format!("{} · {}", a.artist, a.year)
    }
}

/// "2024 · 8 songs · 34 min".
pub(crate) fn album_facts(a: &CatalogAlbum, songs: usize) -> String {
    let mut parts = vec![];
    if a.year > 0 {
        parts.push(a.year.to_string());
    }
    parts.push(crate::components::count(songs, "song", "songs"));
    let minutes = a.duration_ms.div_ceil(60_000);
    if minutes > 0 {
        parts.push(format!("{minutes} min"));
    }
    parts.join(" · ")
}

impl Ui {
    /// Ask for `request`, on `screen` titled `title`.
    fn remote_ask(
        &mut self,
        m: &mut AppModel,
        screen: Screen,
        title: &str,
        request: RemoteRequest,
    ) -> Effect {
        self.remote.asking(&request);
        Self::go(m, screen, title);
        Effect::RemoteLibrary(request)
    }

    pub(crate) fn remote_select(&mut self, m: &mut AppModel, key: &str) -> Effect {
        let index = |prefix: &str| {
            key.strip_prefix(prefix)
                .and_then(|i| i.parse::<usize>().ok())
        };
        match key {
            "remote_search" => {
                self.keyboard = Some(keyboard::Keyboard::new(
                    keyboard::Purpose::RemoteSearch,
                    self.remote.query.clone(),
                ));
                return Effect::None;
            }
            "remote_all" => {
                self.remote.query.clear();
                let request = RemoteRequest::Search(String::new());
                return self.remote_ask(m, Screen::RemoteResults, "All Albums", request);
            }
            "remote_now" => {
                Self::go(m, Screen::NowPlaying, "");
                return Effect::None;
            }
            "remote_back" => {
                Self::back(m);
                return Effect::None;
            }
            "remote_retry" => {
                let Some(request) = self.remote.last_request.clone() else {
                    return Effect::None;
                };
                self.remote.asking(&request);
                return Effect::RemoteLibrary(request);
            }
            _ => {}
        }
        if let Some(i) = index("remote_album:") {
            let Some(album) = self.remote.results.albums.get(i).cloned() else {
                return Effect::None;
            };
            self.remote.opened = Some(album.clone());
            return self.remote_ask(m, Screen::RemoteAlbum, &album.title, RemoteRequest::Open(i));
        }
        if let Some(i) = index("remote_song:").filter(|&i| i < self.remote.results.tracks.len()) {
            Self::go(m, Screen::NowPlaying, "");
            return Effect::RemoteLibrary(RemoteRequest::PlayResult(i));
        }
        if let Some(i) = index("remote_track:").filter(|&i| i < self.remote.tracks.len()) {
            Self::go(m, Screen::NowPlaying, "");
            return Effect::RemoteLibrary(RemoteRequest::PlayAlbum(i));
        }
        Effect::None
    }

    /// The search keyboard closed with Search.
    pub(crate) fn remote_search(&mut self, m: &mut AppModel, text: String) -> Effect {
        let text = text.trim().to_owned();
        if text.is_empty() {
            self.flash("Type something to look for");
            return Effect::None;
        }
        self.keyboard = None;
        self.remote.query = text.clone();
        let title = format!("“{text}”");
        self.remote_ask(
            m,
            Screen::RemoteResults,
            &title,
            RemoteRequest::Search(text),
        )
    }
}

fn back() -> Vec<Item> {
    vec![row("Back", "remote_back", "")]
}

fn waiting(r: &RemoteView) -> Option<Page> {
    if r.loading {
        return Some(Page::hero("Loading…", "Asking the library.").with_rows(back()));
    }
    r.error.as_ref().map(|error| {
        Page::hero("Couldn't Load This", error).with_rows(vec![
            row("Try Again", "remote_retry", ""),
            row("Back", "remote_back", ""),
        ])
    })
}

/// Home > Remote Library.
pub(crate) fn menu(ui: &Ui, m: &AppModel) -> Page {
    let mut rows = vec![];
    if let Some(t) = m.current().filter(|t| t.is_remote()) {
        rows.push(row(
            "Now Playing",
            "remote_now",
            format!("{} · {}", t.title, t.artist),
        ));
    }
    rows.extend([
        row("Search", "remote_search", "Albums, artists and songs"),
        row("All Albums", "remote_all", "Everything in the library"),
    ]);
    let mut page = Page::rows(rows);
    if !ui.remote.source.is_empty() {
        page.status = Some(ui.remote.source.clone());
    }
    page
}

/// A search's albums, then its songs.
pub(crate) fn results(ui: &Ui) -> Page {
    let r = &ui.remote;
    if let Some(page) = waiting(r) {
        return page;
    }
    if r.results.is_empty() {
        return Page::hero("Nothing Found", "Try other words.").with_rows(vec![
            row("Search Again", "remote_search", ""),
            row("Back", "remote_back", ""),
        ]);
    }
    let albums = r.results.albums.iter().enumerate().map(|(i, a)| {
        row(&a.title, &format!("remote_album:{i}"), album_detail(a))
            .with_kind(crate::RowKind::Chevron)
    });
    let songs = r.results.tracks.iter().enumerate().map(|(i, t)| {
        row(
            &t.title,
            &format!("remote_song:{i}"),
            format!("{} · {}", t.artist, length_text(t.duration_ms)),
        )
    });
    Page::rows(albums.chain(songs).collect())
}

/// The opened album's songs.
pub(crate) fn album(ui: &Ui) -> Page {
    let r = &ui.remote;
    if let Some(page) = waiting(r) {
        return page;
    }
    if r.tracks.is_empty() {
        return Page::hero("No Songs", "This album has no songs to play.").with_rows(back());
    }
    Page::rows(
        r.tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let label = if t.number > 0 {
                    format!("{}. {}", t.number, t.title)
                } else {
                    t.title.clone()
                };
                row(
                    &label,
                    &format!("remote_track:{i}"),
                    length_text(t.duration_ms),
                )
            })
            .collect(),
    )
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod tests;
