use super::*;
use reborn_core::Track;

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

fn hits() -> Vec<Hit> {
    ["IPod", "Click wheel"]
        .iter()
        .map(|t| Hit {
            title: (*t).into(),
            description: "Something".into(),
        })
        .collect()
}

/// An article with an introduction and three sections, long enough to scroll.
fn article() -> Article {
    let long = "The click wheel is a round touch surface for moving through menus. ".repeat(6);
    let mut blocks = vec![Block::Text(long.clone()), Block::Text(long.clone())];
    for (level, name) in [(2, "History"), (3, "Early years"), (2, "Design")] {
        blocks.push(Block::Heading {
            level,
            text: name.into(),
        });
        blocks.push(Block::Text(long.clone()));
        blocks.push(Block::Text(long.clone()));
    }
    Article {
        title: "Click wheel".into(),
        blocks,
    }
}

/// `ui` reading `article()` in the reader, from Home > Wikipedia.
fn reading() -> (Ui, AppModel) {
    let mut ui = Ui::default();
    let mut m = model(Screen::Wikipedia);
    ui.wiki.hits = hits();
    m.screen = Screen::WikiResults;
    m.navigation.focus = 1;
    let asked = press(&mut ui, &mut m, Action::Select);
    let request = WikiRequest::Open("Click wheel".into());
    assert_eq!(asked, Effect::Wikipedia(request.clone()));
    assert_eq!(m.screen, Screen::WikiArticle);
    assert!(matches!(ui.wiki.reading, Reading::Loading));
    ui.wiki.opened(&request, Ok(Prepared::new(article())));
    (ui, m)
}

#[test]
fn home_opens_wikipedia_with_search_and_random_article() {
    let mut ui = Ui::default();
    let mut m = model(Screen::Home);
    let home = crate::pages::home_rows(&m.settings, (false, false));
    let at = home
        .iter()
        .position(|r| r.key == "wikipedia")
        .expect("on Home");
    assert_eq!(home[at].label, "Wikipedia");
    m.navigation.focus = at;
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(m.screen, Screen::Wikipedia);
    assert_eq!(keys(&menu(&ui)), ["wiki_search", "wiki_random"]);
    m.navigation.focus = 1;
    assert_eq!(
        press(&mut ui, &mut m, Action::Select),
        Effect::Wikipedia(WikiRequest::Random)
    );
    assert_eq!(m.screen, Screen::WikiArticle);
}

#[test]
fn a_search_asks_wikipedia_and_lists_articles_with_descriptions() {
    let mut ui = Ui::default();
    let mut m = model(Screen::Wikipedia);
    press(&mut ui, &mut m, Action::Select);
    let k = ui.keyboard.as_ref().expect("Search opens the keyboard");
    assert_eq!(k.purpose, keyboard::Purpose::WikiSearch);
    assert_eq!(ui.wiki_search(&mut m, "  ".into()), Effect::None);
    assert!(ui.keyboard.is_some(), "nothing typed: the keyboard stays");
    assert_eq!(
        ui.wiki_search(&mut m, " ipod ".into()),
        Effect::Wikipedia(WikiRequest::Search("ipod".into()))
    );
    assert_eq!(m.screen, Screen::WikiResults);
    assert_eq!(results(&ui).hero.unwrap().title, "Searching…");
    // An older search's answer is not this one's.
    ui.wiki.searched("ip", Ok(vec![]));
    assert!(ui.wiki.searching);
    ui.wiki.searched("ipod", Ok(hits()));
    let page = results(&ui);
    assert_eq!(keys(&page), ["wiki_hit:0", "wiki_hit:1"]);
    assert_eq!(page.rows[1].label, "Click wheel");
}

#[test]
fn a_failed_search_offers_to_try_again() {
    let mut ui = Ui::default();
    let mut m = model(Screen::Wikipedia);
    ui.wiki_search(&mut m, "ipod".into());
    ui.wiki
        .searched("ipod", Err("Couldn't find the server. Check Wi-Fi.".into()));
    let page = results(&ui);
    assert_eq!(page.hero.as_ref().unwrap().title, "Couldn't Search");
    assert_eq!(keys(&page), ["wiki_retry", "wiki_back"]);
    assert_eq!(
        ui.wiki_select(&mut m, "wiki_retry"),
        Effect::Wikipedia(WikiRequest::Search("ipod".into()))
    );
    assert!(ui.wiki.searching);
}

#[test]
fn the_wheel_reads_the_article_within_its_length() {
    let (mut ui, mut m) = reading();
    assert_eq!(ui.wiki.offset.get(), 0.);
    press(&mut ui, &mut m, Action::WheelCounterClockwise(1));
    assert_eq!(ui.wiki.offset.get(), 0., "not above the top");
    press(&mut ui, &mut m, Action::WheelClockwise(1));
    assert_eq!(ui.wiki.offset.get(), STEP);
    for _ in 0..500 {
        press(&mut ui, &mut m, Action::WheelClockwise(3));
    }
    let max = ui.wiki.article().unwrap().maximum();
    assert!(max > 0.);
    assert_eq!(ui.wiki.offset.get(), max, "not past the end");
    assert_eq!(ui.wiki.percent(), 100);
    assert_eq!(m.screen, Screen::WikiArticle);
}

#[test]
fn select_lists_the_sections_and_one_jumps_there() {
    let (mut ui, mut m) = reading();
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(m.screen, Screen::WikiSections);
    let page = sections(&ui);
    assert_eq!(
        keys(&page),
        [
            "wiki_top",
            "wiki_section:2",
            "wiki_section:5",
            "wiki_section:8"
        ]
    );
    assert_eq!(
        page.rows[2].label, "    Early years",
        "a subsection is indented"
    );
    assert_eq!(m.navigation.focus, 0, "at the top: Beginning");
    m.navigation.focus = 3;
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(m.screen, Screen::WikiArticle, "back to the article");
    let prepared = ui.wiki.article().unwrap();
    let design = prepared.headings[2].1.min(prepared.maximum());
    assert_eq!(ui.wiki.offset.get(), design);
    // The section being read is focused next time.
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(m.navigation.focus, 3);
    m.navigation.focus = 0;
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(ui.wiki.offset.get(), 0., "Beginning");
}

#[test]
fn a_late_answer_to_an_older_article_is_dropped() {
    let (mut ui, mut m) = reading();
    Ui::back(&mut m);
    m.screen = Screen::Wikipedia;
    assert_eq!(keys(&menu(&ui))[0], "wiki_continue");
    ui.wiki_select(&mut m, "wiki_random");
    let old = WikiRequest::Open("Click wheel".into());
    ui.wiki.opened(&old, Err("late".into()));
    assert!(matches!(ui.wiki.reading, Reading::Loading));
    ui.wiki.opened(&WikiRequest::Random, Err("No Wi-Fi".into()));
    assert!(matches!(ui.wiki.reading, Reading::Failed(_)));
    // Select tries the same request again.
    assert_eq!(
        press(&mut ui, &mut m, Action::Select),
        Effect::Wikipedia(WikiRequest::Random)
    );
    assert!(matches!(ui.wiki.reading, Reading::Loading));
}

#[test]
fn the_reader_draws_only_the_lines_in_its_window() {
    let (ui, m) = reading();
    let quads = ui.draw(&m, &[], false);
    assert!(!quads.is_empty());
    let prepared = ui.wiki.article().unwrap();
    let shown = prepared.lines.iter().filter(|l| l.y < BOTTOM - TOP).count();
    assert!(shown > 3 && shown < prepared.lines.len());
}
