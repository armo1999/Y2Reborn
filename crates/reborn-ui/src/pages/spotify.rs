//! Spotify's pages: sign-in, the menu, a list (Playlists, Liked Songs, a search) and the songs of a
//! playlist or album. The sign-in's QR code is drawn by `views_settings::spotify_code`.
use super::*;
use reborn_core::spotify::{SpotifyKind, SpotifyRequest};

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
        rows.push(
            row("Shuffle", "spotify_shuffle_toggle", "").with_kind(RowKind::Toggle(s.shuffle)),
        );
        rows.push(row("Repeat", "spotify_repeat", s.repeat.label()));
    }
    rows.push(row("Recently Played", "spotify_recent", "").with_kind(RowKind::Chevron));
    // The click-wheel players' Music menu: Playlists, Artists, Albums, Songs, then Search.
    rows.extend([
        row("Playlists", "spotify_playlists", "").with_kind(RowKind::Chevron),
        row("Artists", "spotify_artists", "").with_kind(RowKind::Chevron),
        row("Albums", "spotify_albums", "").with_kind(RowKind::Chevron),
        row("Songs", "spotify_liked", "").with_kind(RowKind::Chevron),
        row("Search", "spotify_search", "").with_kind(RowKind::Chevron),
        row("Sign Out", "spotify_signout", user.clone()),
    ]);
    Page::rows(rows)
}

/// The last row while the rest of a long list arrives.
fn loading_more() -> Item {
    row("Loading More…", "spotify_paging", "")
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
            Some(SpotifyRequest::Albums) => "Albums you save on Spotify show up here.",
            Some(SpotifyRequest::Artists) => {
                "Artists of the songs you like and the albums you save show up here."
            }
            Some(SpotifyRequest::Recent) => "Songs you play on Spotify show up here.",
            _ => "Try other words.",
        };
        return Page::hero("Nothing Here", body).with_rows(back());
    }
    let search = matches!(s.last_request, Some(SpotifyRequest::Search(_)));
    let mut rows: Vec<Item> = s
        .items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let key = match item.kind {
                SpotifyKind::Track => format!("spotify_item:{i}"),
                SpotifyKind::Artist if item.id.is_empty() => format!("spotify_lib_artist:{i}"),
                SpotifyKind::Artist => format!("spotify_artist:{i}"),
                _ => format!("spotify_open:{i}"),
            };
            let detail = if search {
                item.kind_summary()
            } else {
                item.summary()
            };
            let r = row(&item.name, &key, detail);
            if item.is_track() {
                r
            } else {
                r.with_kind(RowKind::Chevron)
            }
        })
        .collect();
    if search && !s.no_more {
        let at = s
            .items
            .iter()
            .rposition(|i| i.is_track())
            .map_or(0, |p| p + 1);
        let label = if s.more_loading {
            "Loading More Songs…"
        } else {
            "More Songs"
        };
        rows.insert(at, row(label, "spotify_more", ""));
    }
    if matches!(s.last_request, Some(SpotifyRequest::Liked)) {
        rows.insert(0, row("Shuffle Songs", "spotify_shuffle_songs", ""));
    }
    if s.paging {
        rows.push(loading_more());
    }
    Page::rows(rows)
}

pub(super) fn spotify_artist(ui: &Ui) -> Page {
    let s = &ui.spotify;
    if let Some(page) = waiting(s) {
        return page;
    }
    if s.artist.is_empty() {
        return Page::hero("Nothing Here", "Spotify has no albums for this artist.")
            .with_rows(back());
    }
    Page::rows(
        s.artist
            .iter()
            .enumerate()
            .map(|(i, a)| {
                if a.is_track() {
                    row(
                        &a.name,
                        &format!("spotify_artist_song:{i}"),
                        a.extra.clone(),
                    )
                } else {
                    row(
                        &a.name,
                        &format!("spotify_artist_open:{i}"),
                        a.extra.clone(),
                    )
                    .with_kind(RowKind::Chevron)
                }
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
            row("Shuffle", "spotify_shuffle_all", ""),
            row("Back", "spotify_back", ""),
        ]);
    }
    let mut rows = vec![
        row("Play", "spotify_play_all", "From the first song"),
        row("Shuffle", "spotify_shuffle_all", ""),
    ];
    rows.extend(
        s.tracks
            .iter()
            .enumerate()
            .map(|(i, t)| row(&t.name, &format!("spotify_track:{i}"), t.detail.clone())),
    );
    if s.paging {
        rows.push(loading_more());
    }
    Page::rows(rows)
}
