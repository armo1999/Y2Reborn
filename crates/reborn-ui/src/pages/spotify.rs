//! Spotify's pages: sign-in, the menu, a list (Playlists, Liked Songs, a search) and the songs of a
//! playlist or album. The sign-in's QR code is drawn by `views_settings::spotify_code`.
use super::*;
use reborn_core::spotify::SpotifyRequest;

/// Signing in needs the player's own address on the QR code; the rest needs a sign-in.
pub(super) fn spotify_menu(ui: &Ui) -> Page {
    let s = &ui.spotify;
    if !s.available {
        return Page::hero(
            "Spotify Needs Setting Up",
            "Copy spotify.json with your Spotify app's Client ID into a folder named Spotify on \
             Internal Storage. The guide on GitHub shows how.",
        );
    }
    if s.signin.is_some() {
        return Page::rows(vec![row("Cancel", "spotify_signin_cancel", "")]);
    }
    let Some(user) = &s.user else {
        let mut page = Page::hero(
            "Spotify",
            "Browse and play Spotify here with your Premium account. Sign in once with your phone.",
        )
        .with_rows(vec![row("Sign In with Your Phone", "spotify_signin", "")]);
        if let Some(error) = &s.error {
            page.status = Some(error.clone());
        }
        return page;
    };
    let mut rows = vec![];
    if !s.speaker_linked {
        rows.push(row(
            "Link the Y2 Speaker",
            "spotify_link",
            "Needed once so songs play here",
        ));
    }
    if let Some(now) = &s.now {
        rows.push(row("Now Playing", "spotify_now", now.clone()));
    }
    rows.extend([
        row("Search", "spotify_search", "Songs, albums and playlists"),
        row(
            "Playlists",
            "spotify_playlists",
            "Yours and the ones you follow",
        ),
        row("Liked Songs", "spotify_liked", ""),
        row("Sign Out", "spotify_signout", user.clone()),
    ]);
    Page::rows(rows)
}

fn back() -> Vec<Item> {
    vec![row("Back to Spotify", "spotify_back", "")]
}

fn waiting(s: &crate::SpotifyView) -> Option<Page> {
    if s.loading {
        return Some(Page::hero("Loading…", "Asking Spotify.").with_rows(back()));
    }
    s.error.as_ref().map(|error| {
        Page::hero("Couldn't Load This", error).with_rows(vec![row(
            "Try Again",
            "spotify_retry",
            "",
        )])
    })
}

pub(super) fn spotify_list(ui: &Ui) -> Page {
    let s = &ui.spotify;
    if let Some(page) = waiting(s) {
        return page;
    }
    if s.items.is_empty() {
        let body = match s.last_request {
            Some(SpotifyRequest::Liked) => "Songs you like on Spotify show up here.",
            Some(SpotifyRequest::Playlists) => "Playlists you make or follow show up here.",
            _ => "Try other words.",
        };
        return Page::hero("Nothing Here", body).with_rows(back());
    }
    Page::rows(
        s.items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let key = if item.is_track() {
                    format!("spotify_item:{i}")
                } else {
                    format!("spotify_open:{i}")
                };
                row(&item.name, &key, item.summary())
            })
            .collect(),
    )
}

pub(super) fn spotify_tracks(ui: &Ui) -> Page {
    let s = &ui.spotify;
    if let Some(page) = waiting(s) {
        return page;
    }
    if s.tracks.is_empty() {
        return Page::hero(
            "No Songs to Show",
            "Spotify shows the songs of your own playlists only. Play it as a whole instead.",
        )
        .with_rows(vec![
            row("Play", "spotify_play_all", ""),
            row("Back", "spotify_back", ""),
        ]);
    }
    let mut rows = vec![row("Play", "spotify_play_all", "From the first song")];
    rows.extend(
        s.tracks
            .iter()
            .enumerate()
            .map(|(i, t)| row(&t.name, &format!("spotify_track:{i}"), t.detail.clone())),
    );
    Page::rows(rows)
}
