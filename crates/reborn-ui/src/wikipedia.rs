//! Wikipedia on the wheel, online only. Home > Wikipedia offers Search and Random Article; a
//! search lists articles with their one-line descriptions, and an article is read with the wheel.
//! Select in an article lists its sections to jump to one.
//!
//! The screens only ask (`Effect::Wikipedia`) and show what the player hands back. An article is
//! laid out once (`Prepared::new`, on the player's worker), never while drawing, and the reader
//! moves without easing: one frame per wheel step, as little drawing as the Gym asks for.
use crate::pages::{row, Page};
use crate::{
    canvas::Canvas,
    keyboard,
    text::{self, Face},
    theme::{color, HEIGHT, WIDTH},
    Item, Ui,
};
use reborn_core::wikipedia::{Article, Block, Hit, WikiRequest};
use reborn_core::{Action, AppModel, Effect, Screen};
use std::{cell::Cell, sync::Arc};

const TOP: f32 = 54.;
const BOTTOM: f32 = 326.;
const LEFT: f32 = 24.;
const MEASURE: f32 = WIDTH - 2. * LEFT;
/// A body line's height.
const PITCH: f32 = 25.;
/// One wheel detent moves two lines.
const STEP: f32 = 2. * PITCH;

/// A laid-out line of the article: its text, face and top within the article.
#[derive(Debug, Clone, PartialEq)]
struct Line {
    text: String,
    face: Face,
    y: f32,
}

/// An article laid out for the reader.
#[derive(Debug, PartialEq)]
pub struct Prepared {
    pub article: Article,
    lines: Vec<Line>,
    /// Every heading's block index and top, in order.
    headings: Vec<(usize, f32)>,
    total: f32,
}

impl Prepared {
    pub fn new(article: Article) -> Self {
        let (mut lines, mut headings, mut y) = (vec![], vec![], 0.);
        for (i, block) in article.blocks.iter().enumerate() {
            let (face, pitch, gap, text) = match block {
                Block::Heading { level: 2, text } => (Face::S20, 28., 22., text),
                Block::Heading { text, .. } => (Face::S17, 25., 16., text),
                Block::Text(text) => (Face::R17, PITCH, 10., text),
            };
            if i > 0 {
                y += gap;
            }
            if matches!(block, Block::Heading { .. }) {
                headings.push((i, y));
            }
            for text in text::wrap(face, text, MEASURE, 4096) {
                lines.push(Line { text, face, y });
                y += pitch;
            }
        }
        Self {
            article,
            lines,
            headings,
            total: y + 12.,
        }
    }
    fn maximum(&self) -> f32 {
        (self.total - (BOTTOM - TOP)).max(0.)
    }
    /// The block index of the section `offset` is in, if past the first heading.
    fn section_at(&self, offset: f32) -> Option<usize> {
        self.headings
            .iter()
            .take_while(|(_, y)| *y <= offset + 1.)
            .last()
            .map(|(i, _)| *i)
    }
}

/// The article being read, or why there is none.
#[derive(Debug, Clone, Default)]
pub enum Reading {
    #[default]
    Nothing,
    Loading,
    Ready(Arc<Prepared>),
    Failed(String),
}

/// Wikipedia as its screens show it.
#[derive(Debug, Default)]
pub struct WikiView {
    /// The last search's words.
    pub query: String,
    pub hits: Vec<Hit>,
    pub searching: bool,
    pub search_error: Option<String>,
    pub reading: Reading,
    /// The latest article request, to try again and to drop a late answer to an older one.
    pub opening: Option<WikiRequest>,
    /// How far down the article the reader is.
    offset: Cell<f32>,
}

impl WikiView {
    /// The open article, if it has arrived.
    pub fn article(&self) -> Option<&Prepared> {
        match &self.reading {
            Reading::Ready(prepared) => Some(prepared),
            _ => None,
        }
    }
    /// The player's answer to a search for `query`; an answer to an older search is dropped.
    pub fn searched(&mut self, query: &str, answer: Result<Vec<Hit>, String>) {
        if !self.searching || query != self.query {
            return;
        }
        self.searching = false;
        match answer {
            Ok(hits) => self.hits = hits,
            Err(error) => self.search_error = Some(error),
        }
    }
    /// The player's answer to `request`; an answer to an older one is dropped.
    pub fn opened(&mut self, request: &WikiRequest, answer: Result<Prepared, String>) {
        if self.opening.as_ref() != Some(request) || !matches!(self.reading, Reading::Loading) {
            return;
        }
        self.offset.set(0.);
        self.reading = match answer {
            Ok(prepared) => Reading::Ready(Arc::new(prepared)),
            Err(error) => Reading::Failed(error),
        };
    }
    fn scroll(&self, detents: i32) {
        let Some(prepared) = self.article() else {
            return;
        };
        let next = (self.offset.get() + detents as f32 * STEP).clamp(0., prepared.maximum());
        self.offset.set(next);
    }
    /// How far through the article, in whole percent.
    fn percent(&self) -> u32 {
        self.article().map_or(0, |p| {
            let max = p.maximum();
            if max <= 0. {
                100
            } else {
                (self.offset.get() / max * 100.).round() as u32
            }
        })
    }
}

impl Ui {
    fn wiki_open(&mut self, m: &mut AppModel, request: WikiRequest) -> Effect {
        self.wiki.reading = Reading::Loading;
        self.wiki.opening = Some(request.clone());
        Self::go(m, Screen::WikiArticle, "");
        Effect::Wikipedia(request)
    }

    pub(crate) fn wiki_select(&mut self, m: &mut AppModel, key: &str) -> Effect {
        match key {
            "wiki_search" => {
                self.keyboard = Some(keyboard::Keyboard::new(
                    keyboard::Purpose::WikiSearch,
                    self.wiki.query.clone(),
                ));
                return Effect::None;
            }
            "wiki_random" => return self.wiki_open(m, WikiRequest::Random),
            "wiki_continue" => {
                Self::go(m, Screen::WikiArticle, "");
                return Effect::None;
            }
            "wiki_back" => {
                Self::back(m);
                return Effect::None;
            }
            "wiki_retry" => {
                self.wiki.searching = true;
                self.wiki.search_error = None;
                return Effect::Wikipedia(WikiRequest::Search(self.wiki.query.clone()));
            }
            "wiki_top" => {
                self.wiki.offset.set(0.);
                Self::back(m);
                return Effect::None;
            }
            _ => {}
        }
        let index = |prefix: &str| {
            key.strip_prefix(prefix)
                .and_then(|i| i.parse::<usize>().ok())
        };
        if let Some(hit) = index("wiki_hit:").and_then(|i| self.wiki.hits.get(i)) {
            let title = hit.title.clone();
            return self.wiki_open(m, WikiRequest::Open(title));
        }
        if let Some(block) = index("wiki_section:") {
            let y = self.wiki.article().and_then(|p| {
                p.headings
                    .iter()
                    .find(|(i, _)| *i == block)
                    .map(|(_, y)| y.min(p.maximum()))
            });
            if let Some(y) = y {
                self.wiki.offset.set(y);
            }
            Self::back(m);
        }
        Effect::None
    }

    /// The search keyboard closed with Search.
    pub(crate) fn wiki_search(&mut self, m: &mut AppModel, text: String) -> Effect {
        let text = text.trim().to_owned();
        if text.is_empty() {
            self.flash("Type something to look for");
            return Effect::None;
        }
        self.keyboard = None;
        self.wiki.query = text.clone();
        self.wiki.hits.clear();
        self.wiki.searching = true;
        self.wiki.search_error = None;
        Self::go(m, Screen::WikiResults, format!("“{text}”"));
        Effect::Wikipedia(WikiRequest::Search(text))
    }

    /// In an article the wheel reads, and Select lists the sections (or tries a failed load
    /// again). Back leaves as everywhere.
    pub(crate) fn wiki_action(&mut self, m: &mut AppModel, action: Action) -> Option<Effect> {
        if m.screen != Screen::WikiArticle
            || m.navigation.modal.is_some()
            || self.keyboard.is_some()
            || self.alert.is_some()
        {
            return None;
        }
        match action {
            Action::WheelClockwise(n) => self.wiki.scroll(i32::from(n.max(1))),
            Action::WheelCounterClockwise(n) => self.wiki.scroll(-i32::from(n.max(1))),
            Action::Select => match &self.wiki.reading {
                Reading::Ready(prepared) => {
                    let here = prepared.section_at(self.wiki.offset.get());
                    // The section being read is focused; row 0 is Beginning.
                    let focus = here
                        .and_then(|b| prepared.headings.iter().position(|(i, _)| *i == b))
                        .map_or(0, |i| i + 1);
                    Self::go(m, Screen::WikiSections, "");
                    m.navigation.focus = focus;
                }
                Reading::Failed(_) => {
                    let request = self.wiki.opening.clone()?;
                    return Some(self.wiki_open_again(request));
                }
                _ => {}
            },
            _ => return None,
        }
        Some(Effect::None)
    }

    fn wiki_open_again(&mut self, request: WikiRequest) -> Effect {
        self.wiki.reading = Reading::Loading;
        self.wiki.opening = Some(request.clone());
        Effect::Wikipedia(request)
    }
}

fn back() -> Vec<Item> {
    vec![row("Back", "wiki_back", "")]
}

/// Home > Wikipedia.
pub(crate) fn menu(ui: &Ui) -> Page {
    let mut rows = vec![];
    if let Some(p) = ui.wiki.article() {
        rows.push(row("Continue Reading", "wiki_continue", &p.article.title));
    }
    rows.extend([
        row("Search", "wiki_search", "Look up an article"),
        row("Random Article", "wiki_random", "Something new to read"),
    ]);
    let mut page = Page::rows(rows);
    page.status = Some("Text only · needs Wi-Fi".into());
    page
}

/// A search's articles.
pub(crate) fn results(ui: &Ui) -> Page {
    let w = &ui.wiki;
    if w.searching {
        return Page::hero("Searching…", "Asking Wikipedia.").with_rows(back());
    }
    if let Some(error) = &w.search_error {
        return Page::hero("Couldn't Search", error).with_rows(vec![
            row("Try Again", "wiki_retry", ""),
            row("Back", "wiki_back", ""),
        ]);
    }
    if w.hits.is_empty() {
        return Page::hero("Nothing Found", "Try other words.").with_rows(vec![
            row("Search Again", "wiki_search", ""),
            row("Back", "wiki_back", ""),
        ]);
    }
    Page::rows(
        w.hits
            .iter()
            .enumerate()
            .map(|(i, h)| row(&h.title, &format!("wiki_hit:{i}"), h.description.clone()))
            .collect(),
    )
}

/// The open article's sections, Beginning first.
pub(crate) fn sections(ui: &Ui) -> Page {
    let Some(p) = ui.wiki.article() else {
        return Page::hero("No Article", "Open an article first.").with_rows(back());
    };
    let mut rows = vec![row("Beginning", "wiki_top", "")];
    rows.extend(p.article.sections().map(|(i, level, text)| {
        let label = if level > 2 {
            format!("    {text}")
        } else {
            text.to_owned()
        };
        row(&label, &format!("wiki_section:{i}"), "")
    }));
    Page::rows(rows)
}

/// The reader. Greyscale: the text's own colours only.
pub(crate) fn draw(c: &mut Canvas, ui: &Ui) {
    let view = &ui.wiki;
    let empty = |c: &mut Canvas, title: &str, body: &str| {
        c.text_center(240., 164., title, Face::S25, color::TEXT);
        for (i, row) in text::wrap(Face::R15, body, 390., 4).iter().enumerate() {
            c.text_center(240., 199. + i as f32 * 21., row, Face::R15, color::MUTED);
        }
    };
    let mut title = "Wikipedia".to_owned();
    let hint = match &view.reading {
        Reading::Nothing => {
            empty(c, "No Article", "Search Wikipedia to read an article.");
            "Back · Wikipedia".to_owned()
        }
        Reading::Loading => {
            empty(c, "Loading…", "The article comes from Wikipedia.");
            "Back · Wikipedia".to_owned()
        }
        Reading::Failed(reason) => {
            empty(c, "Couldn't Load This", reason);
            "Select · Try Again     Back · Wikipedia".to_owned()
        }
        Reading::Ready(prepared) => {
            title.clone_from(&prepared.article.title);
            let offset = view.offset.get();
            for line in &prepared.lines {
                let y = TOP + line.y - offset;
                if y + PITCH < TOP {
                    continue;
                }
                if y >= BOTTOM {
                    break;
                }
                c.text(LEFT, y + 18., &line.text, line.face, color::TEXT);
            }
            format!("Wheel · Read     Select · Sections     {}%", view.percent())
        }
    };
    // Bands as in every list window: text scrolls under the title and the hint.
    c.rect(0., 0., WIDTH, TOP, color::BG);
    c.rect(0., BOTTOM, WIDTH, HEIGHT - BOTTOM, color::BG);
    c.text(20., 20., "WIKIPEDIA", Face::S10, color::MUTED);
    c.text_mid(20., 38., 440., &title, Face::S13, color::TEXT);
    c.text_center(240., 348., &hint, Face::R11, color::MUTED);
}

#[cfg(test)]
#[path = "wikipedia_tests.rs"]
mod tests;
