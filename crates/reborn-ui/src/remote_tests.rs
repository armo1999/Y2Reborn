use super::*;
use reborn_core::{Action, Track};

fn model(screen: Screen) -> AppModel {
    AppModel {
        screen,
        ..Default::default()
    }
}

fn press(ui: &mut Ui, m: &mut AppModel, action: Action) -> Effect {
    let tracks: [Track; 0] = [];
    ui.action(m, &tracks, action)
}

fn found() -> SearchResults {
    SearchResults {
        albums: vec![CatalogAlbum {
            id: "al-1".into(),
            title: "Synthwave Demo Album".into(),
            artist: "Test Artist 1".into(),
            year: 2024,
            track_count: 2,
            duration_ms: 400_000,
            cover_id: "al-1".into(),
        }],
        tracks: vec![CatalogTrack {
            id: "tr-9".into(),
            title: "Night Drive".into(),
            artist: "Test Artist 2".into(),
            album: "Lo-Fi Placeholder".into(),
            duration_ms: 187_000,
            cover_id: "al-2".into(),
            ..Default::default()
        }],
    }
}

fn songs() -> Vec<CatalogTrack> {
    ["Neon Grid", "Chrome Sunset"]
        .iter()
        .enumerate()
        .map(|(i, title)| CatalogTrack {
            id: format!("tr-{i}"),
            title: (*title).into(),
            artist: "Test Artist 1".into(),
            album: "Synthwave Demo Album".into(),
            album_id: "al-1".into(),
            number: i as u32 + 1,
            duration_ms: 200_000,
            cover_id: "al-1".into(),
        })
        .collect()
}

fn keys(page: &Page) -> Vec<&str> {
    page.rows.iter().map(|r| r.key.as_str()).collect()
}

#[test]
fn home_opens_the_remote_library_with_search_and_all_albums() {
    let mut ui = Ui::default();
    let mut m = model(Screen::Home);
    let home = crate::pages::home_rows(&m.settings, (false, false));
    let at = home
        .iter()
        .position(|r| r.key == "remote")
        .expect("on Home");
    assert_eq!(home[at].label, "Remote Library");
    m.navigation.focus = at;
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(m.screen, Screen::RemoteLibrary);
    ui.remote.source = "Demo Catalog · no network".into();
    let page = menu(&ui, &m);
    assert_eq!(keys(&page), ["remote_search", "remote_all"]);
    assert_eq!(page.status.as_deref(), Some("Demo Catalog · no network"));
}

#[test]
fn a_search_asks_the_player_and_shows_albums_then_songs() {
    let mut ui = Ui::default();
    let mut m = model(Screen::RemoteLibrary);
    press(&mut ui, &mut m, Action::Select);
    let k = ui.keyboard.as_ref().expect("Search opens the keyboard");
    assert_eq!(k.purpose, keyboard::Purpose::RemoteSearch);
    assert_eq!(ui.remote_search(&mut m, "  ".into()), Effect::None);
    assert!(ui.keyboard.is_some(), "nothing typed: the keyboard stays");
    let effect = ui.remote_search(&mut m, "synth".into());
    assert_eq!(
        effect,
        Effect::RemoteLibrary(RemoteRequest::Search("synth".into()))
    );
    assert_eq!(
        (m.screen, m.navigation.filter.as_str()),
        (Screen::RemoteResults, "“synth”")
    );
    assert!(ui.keyboard.is_none());
    assert_eq!(results(&ui).hero.unwrap().title, "Loading…");
    ui.remote.loading = false;
    ui.remote.results = found();
    let page = results(&ui);
    assert_eq!(keys(&page), ["remote_album:0", "remote_song:0"]);
    assert_eq!(page.rows[0].secondary, "Test Artist 1 · 2024");
    assert_eq!(page.rows[1].secondary, "Test Artist 2 · 3:07");
}

#[test]
fn an_album_opens_and_its_song_plays_in_now_playing() {
    let mut ui = Ui::default();
    ui.remote.results = found();
    let mut m = model(Screen::RemoteResults);
    let effect = press(&mut ui, &mut m, Action::Select);
    assert_eq!(effect, Effect::RemoteLibrary(RemoteRequest::Open(0)));
    assert_eq!(m.screen, Screen::RemoteAlbum);
    assert_eq!(m.navigation.filter, "Synthwave Demo Album");
    ui.remote.loading = false;
    ui.remote.tracks = songs();
    let page = album(&ui);
    assert_eq!(page.rows[1].label, "2. Chrome Sunset");
    assert_eq!(page.rows[1].secondary, "3:20");
    m.navigation.focus = 1;
    let effect = press(&mut ui, &mut m, Action::Select);
    assert_eq!(effect, Effect::RemoteLibrary(RemoteRequest::PlayAlbum(1)));
    assert_eq!(m.screen, Screen::NowPlaying);
    // Back returns to the album, then the results.
    press(&mut ui, &mut m, Action::Back);
    assert_eq!(m.screen, Screen::RemoteAlbum);
    press(&mut ui, &mut m, Action::Back);
    assert_eq!(m.screen, Screen::RemoteResults);
}

#[test]
fn a_song_in_the_results_plays_alone() {
    let mut ui = Ui::default();
    ui.remote.results = found();
    let mut m = model(Screen::RemoteResults);
    m.navigation.focus = 1;
    let effect = press(&mut ui, &mut m, Action::Select);
    assert_eq!(effect, Effect::RemoteLibrary(RemoteRequest::PlayResult(0)));
    assert_eq!(m.screen, Screen::NowPlaying);
}

#[test]
fn a_failed_request_offers_try_again() {
    let mut ui = Ui::default();
    let mut m = model(Screen::RemoteLibrary);
    m.navigation.focus = 1;
    assert_eq!(
        press(&mut ui, &mut m, Action::Select),
        Effect::RemoteLibrary(RemoteRequest::Search(String::new()))
    );
    assert_eq!(m.navigation.filter, "All Albums");
    ui.remote.loading = false;
    ui.remote.error = Some("The server didn't answer".into());
    let page = results(&ui);
    assert_eq!(keys(&page), ["remote_retry", "remote_back"]);
    let effect = press(&mut ui, &mut m, Action::Select);
    assert_eq!(
        effect,
        Effect::RemoteLibrary(RemoteRequest::Search(String::new()))
    );
    assert!(ui.remote.loading && ui.remote.error.is_none());
}

#[test]
fn covers_are_asked_for_until_they_are_resident() {
    let mut ui = Ui::default();
    ui.remote.results = found();
    ui.remote.opened = found().albums.pop();
    ui.remote.tracks = songs();
    for screen in [Screen::RemoteResults, Screen::RemoteAlbum] {
        let m = model(screen);
        let quads = ui.draw(&m, &[], false);
        assert!(!quads.is_empty());
    }
    let wanted = ui.remote.take_wanted_covers();
    let ids: Vec<&str> = wanted.iter().map(|(_, id)| id.as_str()).collect();
    assert_eq!(ids, ["al-1", "al-2"]);
    assert_eq!(wanted[0].0, RemoteView::cover_key("al-1"));
    assert!(wanted[0].0 >> 63 == 1, "never a library cover's key");
    assert!(ui.remote.take_wanted_covers().is_empty());
}
