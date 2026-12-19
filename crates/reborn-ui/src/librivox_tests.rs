use super::*;
use reborn_core::librivox::LvSection;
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

fn keys(page: &Page) -> Vec<&str> {
    page.rows.iter().map(|r| r.key.as_str()).collect()
}

fn pride() -> LvBook {
    LvBook {
        id: "52".into(),
        archive: "pride_prejudice_0711_librivox".into(),
        title: "Pride and Prejudice".into(),
        author: "Jane Austen".into(),
        total_secs: 41_712,
        chapters: 2,
        ..Default::default()
    }
}

fn opened() -> LvBook {
    LvBook {
        reader: "Annie Coleman".into(),
        sections: ["Chapter 1", "Chapter 2"]
            .iter()
            .enumerate()
            .map(|(i, t)| LvSection {
                number: i as u32 + 1,
                title: (*t).into(),
                secs: 600 + i as u64,
                url: format!("https://archive.org/download/p/{i}.mp3"),
                reader: "Annie Coleman".into(),
            })
            .collect(),
        ..pride()
    }
}

#[test]
fn home_and_audiobooks_open_librivox() {
    let mut ui = Ui::default();
    let mut m = model(Screen::Home);
    let home = crate::pages::home_rows(&m.settings, (false, false));
    let at = home
        .iter()
        .position(|r| r.key == "librivox")
        .expect("on Home");
    m.navigation.focus = at;
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(m.screen, Screen::LibriVox);
    assert_eq!(
        keys(&menu(&ui)),
        ["lv_title", "lv_author", "lv_popular", "lv_new"]
    );
    // Audiobooks ends with a LibriVox row once it holds a book; an empty shelf keeps its
    // empty state.
    let mut m = model(Screen::Audiobooks);
    assert!(ui.rows(&m, &[]).is_empty());
    let mut book = Track {
        id: 1,
        title: "Chapter 1".into(),
        album: "Emma".into(),
        path: "/data/music/Audiobooks/Emma/01.mp3".into(),
        source_id: "internal".into(),
        online: true,
        ..Default::default()
    };
    book.book = reborn_core::books::is_book(&book);
    let tracks = [book];
    let rows = ui.rows(&m, &tracks);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows.last().map(|r| r.key.as_str()), Some("librivox"));
    m.navigation.focus = 1;
    ui.action(&mut m, &tracks, Action::Select);
    assert_eq!(m.screen, Screen::LibriVox);
}

#[test]
fn a_title_search_asks_the_player_and_lists_books() {
    let mut ui = Ui::default();
    let mut m = model(Screen::LibriVox);
    press(&mut ui, &mut m, Action::Select);
    let k = ui
        .keyboard
        .as_ref()
        .expect("Search Titles opens the keyboard");
    assert_eq!(k.purpose, keyboard::Purpose::LibriVoxTitle);
    assert_eq!(ui.librivox_search(&mut m, " ".into(), false), Effect::None);
    let effect = ui.librivox_search(&mut m, "pride".into(), false);
    assert_eq!(
        effect,
        Effect::LibriVox(LibriVoxRequest::SearchTitle("pride".into()))
    );
    assert_eq!(
        (m.screen, m.navigation.filter.as_str()),
        (Screen::LibriVoxResults, "“pride”")
    );
    assert_eq!(results(&ui).hero.unwrap().title, "Loading…");
    ui.librivox.loading = false;
    assert_eq!(results(&ui).hero.unwrap().title, "No Books Found");
    ui.librivox.results = vec![pride()];
    let page = results(&ui);
    assert_eq!(keys(&page), ["lv_book:0"]);
    assert_eq!(page.rows[0].secondary, "Jane Austen · 11 h 36 min");
    // An author search goes by last name.
    assert_eq!(
        ui.librivox_search(&mut m, "Jane Austen".into(), true),
        Effect::LibriVox(LibriVoxRequest::SearchAuthor("Jane Austen".into()))
    );
}

#[test]
fn a_book_shows_its_facts_and_chapters_and_offers_the_download() {
    let mut ui = Ui::default();
    ui.librivox.results = vec![pride()];
    let mut m = model(Screen::LibriVoxResults);
    let effect = press(&mut ui, &mut m, Action::Select);
    assert_eq!(effect, Effect::LibriVox(LibriVoxRequest::Open(0)));
    assert_eq!(
        (m.screen, m.navigation.filter.as_str()),
        (Screen::LibriVoxBook, "Pride and Prejudice")
    );
    ui.librivox.loading = false;
    ui.librivox.opened = Some(opened());
    let page = book(&ui);
    assert_eq!(
        page.facts,
        [
            ("By".to_owned(), "Jane Austen".to_owned()),
            ("Read by".to_owned(), "Annie Coleman".to_owned()),
            ("Length".to_owned(), "11 h 36 min · 2 chapters".to_owned()),
        ]
    );
    assert_eq!(keys(&page), ["lv_download", "lv_chapter:0", "lv_chapter:1"]);
    assert!(page.rows[0].secondary.starts_with("About "));
    assert_eq!(page.rows[2].label, "2. Chapter 2");
    assert_eq!(page.rows[2].secondary, "10:01");
    m.navigation.focus = 0;
    assert_eq!(
        press(&mut ui, &mut m, Action::Select),
        Effect::LibriVox(LibriVoxRequest::Download)
    );
}

#[test]
fn a_download_shows_its_progress_then_play() {
    let mut ui = Ui::default();
    ui.librivox.opened = Some(opened());
    ui.librivox.download = Some(LvDownload {
        book: opened(),
        done: 1,
        total: 2,
        ..Default::default()
    });
    assert!(ui.librivox.downloading());
    let page = book(&ui);
    assert_eq!(&keys(&page)[..2], ["lv_progress_here", "lv_cancel"]);
    assert_eq!(page.rows[0].secondary, "1 of 2 chapters");
    // The menu shows it too, and leads back to the book.
    let menu_page = menu(&ui);
    assert_eq!(menu_page.rows[0].label, "Downloading");
    let mut m = model(Screen::LibriVox);
    ui.librivox.opened = None;
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(m.screen, Screen::LibriVoxBook);
    assert_eq!(
        ui.librivox.opened.as_ref().map(|b| b.id.as_str()),
        Some("52")
    );
    // Another book waits for this one.
    ui.librivox.opened = Some(LvBook {
        id: "7".into(),
        title: "Emma".into(),
        ..Default::default()
    });
    assert_eq!(ui.librivox_select(&mut m, "lv_download"), Effect::None);
    // Done: the book plays from Audiobooks.
    ui.librivox.opened = Some(opened());
    if let Some(d) = ui.librivox.download.as_mut() {
        d.done = 2;
        d.finished = true;
    }
    ui.librivox.on_device = true;
    assert!(!ui.librivox.downloading());
    assert_eq!(keys(&book(&ui))[0], "lv_play");
    assert_eq!(
        ui.librivox_select(&mut m, "lv_play"),
        Effect::LibriVox(LibriVoxRequest::Play)
    );
}

#[test]
fn a_stopped_download_offers_to_resume() {
    let mut ui = Ui::default();
    ui.librivox.opened = Some(opened());
    ui.librivox.download = Some(LvDownload {
        book: opened(),
        done: 1,
        total: 2,
        error: Some("The server didn't answer.".into()),
        ..Default::default()
    });
    let page = book(&ui);
    assert_eq!(page.rows[0].label, "Resume Download");
    assert_eq!(page.rows[0].secondary, "The server didn't answer.");
    assert_eq!(menu(&ui).rows[0].label, "Download Stopped");
}

#[test]
fn librivox_screens_draw() {
    let mut ui = Ui::default();
    ui.librivox.results = vec![pride()];
    ui.librivox.opened = Some(opened());
    for screen in [
        Screen::LibriVox,
        Screen::LibriVoxResults,
        Screen::LibriVoxBook,
    ] {
        let m = model(screen);
        assert!(!ui.draw(&m, &[], false).is_empty());
    }
}
