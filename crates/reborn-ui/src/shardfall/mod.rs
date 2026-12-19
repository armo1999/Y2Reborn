//! Shardfall: a match-three game under Home > Games. Trade two neighbouring shards to line up
//! three or more of a kind; they shatter, the rest fall, and cascades score more.
//!
//! The wheel walks the cursor over the board (Previous and Next move a row up or down). Select
//! picks the shard under the cursor; the wheel then turns its aim around its neighbours, and
//! Select trades the two. Play shows a trade that works; Menu (Back) pauses.
//!
//! Journey goes from level to level until no trade is left; Rush lasts ninety seconds. The five
//! best scores of each are kept in `state/shardfall.json`. The board is painted in software
//! (`paint`) into a picture the runtime uploads; the bar and cards are ordinary drawing. Nothing
//! runs while the screen is elsewhere.
pub mod board;
pub mod paint;
#[cfg(test)]
mod tests;

use crate::{canvas::Canvas, text::Face, theme, Ui};
use board::{Board, Mode, Phase, RATE};
use paint::{Art, Extras, Pixels, BOARD_X, BOARD_Y, PANEL_X};
use reborn_core::{Action, AppModel, Effect, Screen};
use reborn_graphics::{Quad, Tex};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// The bar over the field.
pub const BAR: f32 = 40.;
const STEP: Duration = Duration::from_nanos(1_000_000_000 / RATE as u64);
/// The cursor and the cavern's motes move this often while nothing else does.
const IDLE_FRAME: Duration = Duration::from_millis(125);
/// Scores kept for each way of playing.
const KEPT: usize = 5;

/// One finished game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Score {
    pub points: u32,
    #[serde(default)]
    pub level: u32,
}

/// What is kept on the player (`state/shardfall.json`): the best scores and the sound setting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Records {
    #[serde(default)]
    pub journey: Vec<Score>,
    #[serde(default)]
    pub rush: Vec<Score>,
    #[serde(default = "on")]
    pub sound: bool,
}
fn on() -> bool {
    true
}
impl Default for Records {
    fn default() -> Self {
        Self {
            journey: vec![],
            rush: vec![],
            sound: true,
        }
    }
}
impl Records {
    pub fn parse(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
    fn list(&self, mode: Mode) -> &Vec<Score> {
        match mode {
            Mode::Journey => &self.journey,
            Mode::Rush => &self.rush,
        }
    }
    pub fn best(&self, mode: Mode) -> u32 {
        self.list(mode).first().map_or(0, |s| s.points)
    }
    /// Keep a score among the best; its place (0 the best) when it made the list.
    pub fn record(&mut self, mode: Mode, score: Score) -> Option<usize> {
        if score.points == 0 {
            return None;
        }
        let list = match mode {
            Mode::Journey => &mut self.journey,
            Mode::Rush => &mut self.rush,
        };
        let at = list
            .iter()
            .position(|s| score.points > s.points)
            .unwrap_or(list.len());
        if at >= KEPT {
            return None;
        }
        list.insert(at, score);
        list.truncate(KEPT);
        Some(at)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Menu {
    #[default]
    None,
    /// Menu during a game: the row in focus.
    Pause(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Continue,
    Journey,
    Rush,
    Scores,
    Sound,
    Resume,
    Hint,
    Restart,
    Leave,
    Again,
    Title,
}

#[derive(Default)]
pub struct Shardfall {
    pub board: Option<Board>,
    /// A Journey left for the title, to continue.
    pub kept: Option<Board>,
    /// The title's row in focus.
    pub focus: usize,
    /// The best scores are shown on the title.
    pub scores: bool,
    pub menu: Menu,
    end_focus: usize,
    /// The finished game's place among the best, once recorded.
    pub placed: Option<Option<usize>>,
    pub records: Records,
    /// The records changed and should be saved.
    pub records_changed: bool,
    /// The sound to play, by the player's tone number.
    pub sound_out: Option<u8>,
    art: Option<Box<Art>>,
    canvas: Pixels,
    /// The picture under the bar, 480 x 320 RGBA; while `picture_changed` it is to be uploaded.
    pub picture: Vec<u8>,
    pub picture_changed: bool,
    repaint: bool,
    frame: u32,
    next_step: Option<Instant>,
    next_frame: Option<Instant>,
    /// A message under the bar for a moment.
    note: Option<(&'static str, Instant)>,
    /// A seed for the next deal (the clock's, or a fixed one for previews).
    pub seed: u32,
}

impl Shardfall {
    /// Steps are due often: the loop should wake for them.
    pub fn running(&self) -> bool {
        self.menu == Menu::None && self.board.as_ref().is_some_and(Board::moving)
    }
    /// A game is moving: the screen stays on as if the wheel were turning.
    pub fn busy(&self) -> bool {
        self.running()
    }
    /// The screen was left or went dark: the game waits.
    pub fn pause(&mut self) {
        if self.board.as_ref().is_some_and(|b| !b.over) && self.menu == Menu::None {
            self.menu = Menu::Pause(0);
            self.repaint = true;
        }
        self.next_step = None;
        self.next_frame = None;
    }
    /// The time a frame is next due, for the loop's wait.
    pub fn due(&self) -> Option<Instant> {
        match (self.next_step, self.next_frame) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
    /// Move on to `now`; paints the picture when it changed.
    pub fn tick(&mut self, now: Instant) {
        if self.running() {
            let mut due = *self.next_step.get_or_insert(now);
            for _ in 0..4 {
                if now < due {
                    break;
                }
                if let Some(b) = &mut self.board {
                    b.step();
                }
                self.frame = self.frame.wrapping_add(1);
                self.repaint = true;
                due += STEP;
            }
            if now >= due {
                due = now + STEP;
            }
            self.next_step = Some(due);
            self.next_frame = None;
        } else {
            self.next_step = None;
            let due = *self.next_frame.get_or_insert(now);
            if now >= due {
                self.frame = self.frame.wrapping_add(4);
                self.repaint = true;
                self.next_frame = Some(now + IDLE_FRAME);
            }
        }
        self.settle();
        if self.note.is_some_and(|(_, until)| now >= until) {
            self.note = None;
        }
        if self.repaint {
            self.paint();
        }
    }
    /// A sound the board asked for, and a finished game's score, once.
    fn settle(&mut self) {
        let Some(b) = &mut self.board else {
            return;
        };
        if let Some(s) = b.sound.take() {
            if self.records.sound {
                self.sound_out = Some(s.id());
            }
        }
        if b.over && self.placed.is_none() {
            let score = board_score(b);
            let mode = b.mode;
            self.placed = Some(self.records.record(mode, score));
            self.records_changed = true;
            self.end_focus = 0;
            self.menu = Menu::None;
            self.repaint = true;
        }
    }
    fn art(&mut self) -> &Art {
        self.art.get_or_insert_with(Box::default)
    }
    pub fn paint(&mut self) {
        self.repaint = false;
        self.art();
        let Some(art) = self.art.as_deref() else {
            return;
        };
        match &self.board {
            Some(b) => {
                let extras = Extras {
                    cursor: self.menu == Menu::None,
                };
                paint::paint_board(b, art, self.frame, &extras, &mut self.canvas);
            }
            None => paint::paint_title(art, self.frame, &mut self.canvas),
        }
        self.canvas.doubled(&mut self.picture);
        self.picture_changed = true;
    }
    fn next_seed(&mut self) -> u32 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223)
            .max(1);
        self.seed
    }
    pub fn start(&mut self, mode: Mode) {
        let seed = self.next_seed();
        self.board = Some(Board::new(mode, seed));
        if mode == Mode::Journey {
            self.kept = None;
        }
        self.menu = Menu::None;
        self.placed = None;
        self.next_step = None;
        self.repaint = true;
    }
    fn say(&mut self, text: &'static str) {
        self.note = Some((text, Instant::now() + Duration::from_millis(1600)));
    }

    // ------------------------------------------------------------------------------ the cards

    fn title_rows(&self) -> Vec<(Choice, String)> {
        let mut rows = vec![];
        if let Some(k) = &self.kept {
            rows.push((Choice::Continue, format!("Continue · Level {}", k.level)));
        }
        rows.push((Choice::Journey, "Journey".to_owned()));
        rows.push((Choice::Rush, "Rush · 90 seconds".to_owned()));
        rows.push((Choice::Scores, "Best Scores".to_owned()));
        rows.push((Choice::Sound, sound_row(self.records.sound)));
        rows
    }
    fn pause_rows(&self) -> Vec<(Choice, String)> {
        vec![
            (Choice::Resume, "Resume".to_owned()),
            (Choice::Hint, "Show a Trade".to_owned()),
            (Choice::Sound, sound_row(self.records.sound)),
            (Choice::Restart, "Start Over".to_owned()),
            (Choice::Leave, "Leave".to_owned()),
        ]
    }
    fn end_rows(&self) -> Vec<(Choice, String)> {
        vec![
            (Choice::Again, "Play Again".to_owned()),
            (Choice::Title, "Title".to_owned()),
        ]
    }

    fn choose(&mut self, choice: Choice) {
        self.menu = Menu::None;
        self.repaint = true;
        match choice {
            Choice::Continue => {
                if let Some(b) = self.kept.take() {
                    self.board = Some(b);
                    self.placed = None;
                    self.menu = Menu::Pause(0);
                }
            }
            Choice::Journey => self.start(Mode::Journey),
            Choice::Rush => self.start(Mode::Rush),
            Choice::Scores => self.scores = true,
            Choice::Sound => {
                self.records.sound = !self.records.sound;
                self.records_changed = true;
                if self.board.is_some() {
                    self.menu = Menu::Pause(2);
                }
            }
            Choice::Resume => {}
            Choice::Hint => {
                if let Some(b) = &mut self.board {
                    b.show_hint();
                }
            }
            Choice::Restart | Choice::Again => {
                let mode = self.board.as_ref().map_or(Mode::Journey, |b| b.mode);
                self.start(mode);
            }
            Choice::Leave | Choice::Title => {
                if let Some(b) = self.board.take() {
                    // A Journey under way waits on the title; a Rush is over.
                    if b.mode == Mode::Journey && !b.over && b.score > 0 {
                        self.kept = Some(b);
                    }
                }
                self.focus = 0;
            }
        }
    }

    /// One press or turn on the game's screen.
    pub fn act(&mut self, action: Action) -> bool {
        let wheel = match action {
            Action::WheelClockwise(n) => i32::from(n.max(1)),
            Action::WheelCounterClockwise(n) => -i32::from(n.max(1)),
            _ => 0,
        };
        let up = matches!(action, Action::PreviousTrack | Action::NavigateUp);
        let down = matches!(action, Action::NextTrack | Action::NavigateDown);
        let by = if wheel != 0 {
            wheel
        } else if up {
            -1
        } else {
            1
        };
        let moved = wheel != 0 || up || down;
        let list = |i: usize, n: usize| (i as i32 + by).clamp(0, n as i32 - 1) as usize;
        self.repaint = true;
        let Some(b) = &mut self.board else {
            // The title.
            if self.scores {
                return match action {
                    Action::Back | Action::Select | Action::PlayPause => {
                        self.scores = false;
                        true
                    }
                    _ => moved,
                };
            }
            let rows = self.title_rows();
            match action {
                _ if moved => self.focus = list(self.focus, rows.len()),
                Action::Select | Action::PlayPause => {
                    if let Some((c, _)) = rows.get(self.focus) {
                        self.choose(*c);
                    }
                }
                _ => return false,
            }
            return true;
        };
        if b.over {
            let rows = self.end_rows();
            match action {
                _ if moved => self.end_focus = list(self.end_focus, rows.len()),
                Action::Select | Action::PlayPause => {
                    if let Some((c, _)) = rows.get(self.end_focus) {
                        self.choose(*c);
                    }
                }
                Action::Back => self.choose(Choice::Title),
                _ => return false,
            }
            return true;
        }
        if let Menu::Pause(i) = self.menu {
            let rows = self.pause_rows();
            match action {
                _ if moved => self.menu = Menu::Pause(list(i, rows.len())),
                Action::Select => {
                    if let Some((c, _)) = rows.get(i) {
                        self.choose(*c);
                    }
                }
                Action::PlayPause | Action::Back | Action::ContextMenu => self.menu = Menu::None,
                _ => {}
            }
            return true;
        }
        let picked = b.picked.is_some();
        match action {
            _ if wheel != 0 && picked => b.turn_aim(wheel),
            _ if wheel != 0 => b.move_cursor(wheel),
            _ if up && picked => b.aim_at(3),
            _ if down && picked => b.aim_at(1),
            _ if up => b.move_row(false),
            _ if down => b.move_row(true),
            Action::NavigateLeft if picked => b.aim_at(2),
            Action::NavigateRight if picked => b.aim_at(0),
            Action::NavigateLeft => b.move_cursor(-1),
            Action::NavigateRight => b.move_cursor(1),
            Action::Select if picked => {
                if !b.trade() {
                    b.unpick();
                }
            }
            Action::Select => {
                if !b.pick() && !b.still() {
                    // Shards still falling: the pick waits for the player to try again.
                }
            }
            Action::PlayPause | Action::ContextMenu => {
                if b.still() {
                    b.show_hint();
                    if b.hint.is_none() {
                        self.say("No trade left");
                    }
                }
            }
            Action::Back if picked => b.unpick(),
            Action::Back => self.menu = Menu::Pause(0),
            _ => return false,
        }
        true
    }
}

fn board_score(b: &Board) -> Score {
    Score {
        points: b.score,
        level: b.level,
    }
}
fn sound_row(on: bool) -> String {
    format!("Sound: {}", if on { "On" } else { "Off" })
}
/// 12,345.
fn grouped(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

impl Ui {
    pub(crate) fn shardfall_action(&mut self, model: &AppModel, action: Action) -> Option<Effect> {
        if model.screen != Screen::Shardfall
            || model.screen_off
            || model.navigation.modal.is_some()
            || self.keyboard.is_some()
            || self.alert.is_some()
        {
            return None;
        }
        match action {
            // Volume keeps its job; Home leaves with the game waiting.
            Action::VolumeUp | Action::VolumeDown | Action::Home | Action::ShowNowPlaying => {
                self.shardfall.pause();
                None
            }
            Action::Back if self.shardfall.board.is_none() && !self.shardfall.scores => None,
            _ => self.shardfall.act(action).then_some(Effect::None),
        }
    }
}

// ------------------------------------------------------------------------------------ drawing

const ICE: u32 = 0xBFE6FFFF;
const GOLD: u32 = 0xFFD45AFF;
const PAPER: u32 = 0xECF2FFFF;
const DIM: u32 = 0x9AA6C8FF;
const BAR_BG: u32 = 0x0C1024FF;
const CARD: u32 = 0x0E1430F2;
const CARD_RULE: u32 = 0x5A8CFFFF;
const FOCUS: u32 = 0x2E58C8FF;

/// The field's pixel (x, y) on the screen.
fn at(x: f32, y: f32) -> (f32, f32) {
    (x * 2., BAR + y * 2.)
}

/// A card of rows with one in focus, at `x`, its middle at `cy`.
#[allow(clippy::too_many_arguments)]
fn card(
    c: &mut Canvas,
    x: f32,
    cy: f32,
    w: f32,
    title: &str,
    rows: &[String],
    focus: usize,
    foot: Option<&str>,
) -> f32 {
    let row_h = 30.;
    let h = 44. + rows.len() as f32 * row_h + if foot.is_some() { 26. } else { 8. };
    let y = (cy - h / 2.).clamp(BAR + 6., theme::HEIGHT - h - 6.);
    c.rrect(x - 2., y - 2., w + 4., h + 4., 12., CARD_RULE);
    c.rrect(x, y, w, h, 10., CARD);
    c.text(x + 14., y + 27., title, Face::S17, GOLD);
    for (i, row) in rows.iter().enumerate() {
        let ry = y + 38. + i as f32 * row_h;
        if i == focus {
            c.rrect(x + 6., ry, w - 12., row_h - 2., 7., FOCUS);
        }
        c.text(
            x + 14.,
            ry + 20.,
            row,
            Face::S15,
            if i == focus { 0xFFFFFFFF } else { PAPER },
        );
    }
    if let Some(foot) = foot {
        c.text(x + 14., y + h - 10., foot, Face::R13, DIM);
    }
    y
}

pub(crate) fn draw(c: &mut Canvas, ui: &Ui) {
    let g = &ui.shardfall;
    c.rect(0., 0., theme::WIDTH, theme::HEIGHT, 0x000000FF);
    c.draw.push(Quad {
        tex: Tex::Video,
        ..Quad::rect(0., BAR, theme::WIDTH, theme::HEIGHT - BAR, 0xFFFFFFFF)
    });
    c.rect(0., 0., theme::WIDTH, BAR, BAR_BG);
    c.rect(0., BAR - 2., theme::WIDTH, 2., CARD_RULE);
    match &g.board {
        None => draw_title(c, g),
        Some(b) => draw_game(c, g, b),
    }
    if let Some((note, _)) = g.note {
        let w = 260.;
        let (x, y) = at(BOARD_X as f32 + 72., BOARD_Y as f32 + 4.);
        c.rrect(x - w / 2., y, w, 30., 10., 0x7C1E30F0);
        c.text_mid_center(x, y + 15., note, Face::S13, PAPER);
    }
}

fn draw_title(c: &mut Canvas, g: &Shardfall) {
    c.text(16., 28., "SHARDFALL", Face::S20, ICE);
    c.text_right(
        theme::WIDTH - 16.,
        27.,
        &format!("Best {}", grouped(g.records.best(Mode::Journey))),
        Face::R15,
        PAPER,
    );
    if g.scores {
        draw_scores(c, g);
        return;
    }
    let rows: Vec<String> = g.title_rows().into_iter().map(|(_, r)| r).collect();
    let foot = match g.title_rows().get(g.focus).map(|(c, _)| *c) {
        Some(Choice::Journey) => "Level after level, until no trade is left",
        Some(Choice::Continue) => "Pick up the Journey where you left it",
        Some(Choice::Rush) => "As many points as you can in 90 seconds",
        Some(Choice::Scores) => "The five best of each",
        _ => "Sounds play when no music does",
    };
    let _ = card(
        c,
        216.,
        200.,
        250.,
        "Choose a game",
        &rows,
        g.focus,
        Some(foot),
    );
}

fn draw_scores(c: &mut Canvas, g: &Shardfall) {
    let (x, y, w, h) = (40., BAR + 24., 400., 262.);
    c.rrect(x - 2., y - 2., w + 4., h + 4., 12., CARD_RULE);
    c.rrect(x, y, w, h, 10., CARD);
    c.text(x + 16., y + 30., "Best Scores", Face::S20, GOLD);
    for (col, (mode, name)) in [(Mode::Journey, "Journey"), (Mode::Rush, "Rush")]
        .into_iter()
        .enumerate()
    {
        let cx = x + 16. + col as f32 * 196.;
        c.text(cx, y + 64., name, Face::S15, ICE);
        let list = g.records.list(mode);
        if list.is_empty() {
            c.text(cx, y + 94., "No games yet", Face::R13, DIM);
        }
        for (i, s) in list.iter().enumerate() {
            let ry = y + 94. + i as f32 * 28.;
            c.text(cx, ry, &format!("{}.", i + 1), Face::R15, DIM);
            c.text(cx + 24., ry, &grouped(s.points), Face::S15, PAPER);
            if mode == Mode::Journey {
                c.text_right(cx + 176., ry, &format!("Level {}", s.level), Face::R13, DIM);
            }
        }
    }
    c.text(
        x + 16.,
        y + h - 14.,
        "Select or Back to return",
        Face::R13,
        DIM,
    );
}

fn draw_game(c: &mut Canvas, g: &Shardfall, b: &Board) {
    // The bar: the game and how to play the next move.
    let title = match b.mode {
        Mode::Journey => format!("Journey · Level {}", b.level),
        Mode::Rush => "Rush".to_owned(),
    };
    c.text(14., 27., &title, Face::S17, ICE);
    let hint = if b.over {
        ""
    } else if b.picked.is_some() {
        "Wheel: aim · Select: trade"
    } else {
        "Select: pick · Play: hint"
    };
    c.text_right(theme::WIDTH - 12., 26., hint, Face::R13, DIM);

    // The panel's plates.
    let px = PANEL_X as f32 + 6.;
    let (x, y) = at(px, 8.);
    c.text(x, y + 20., "SCORE", Face::S10, DIM);
    c.text(x, y + 52., &grouped(b.score), Face::S20, PAPER);
    c.text(
        x,
        y + 76.,
        &format!("Best {}", grouped(g.records.best(b.mode).max(b.score))),
        Face::R11,
        DIM,
    );
    let (x, y) = at(px, 58.);
    match b.mode {
        Mode::Journey => {
            c.text(x, y + 20., "LEVEL", Face::S10, DIM);
            c.text(x, y + 52., &b.level.to_string(), Face::S20, PAPER);
            let to_go = board::goal(b.level).saturating_sub(b.progress);
            c.text_right(
                x + 120.,
                y + 52.,
                &format!("{} to go", grouped(to_go)),
                Face::R11,
                DIM,
            );
        }
        Mode::Rush => {
            c.text(x, y + 20., "TIME", Face::S10, DIM);
            let s = b.seconds_left();
            let colour = if s <= 10 { 0xFF8070FF } else { PAPER };
            c.text(
                x,
                y + 52.,
                &format!("{}:{:02}", s / 60, s % 60),
                Face::S20,
                colour,
            );
        }
    }
    let (x, y) = at(px, 108.);
    c.text(x, y + 20., "CASCADE", Face::S10, DIM);
    if matches!(b.phase, Phase::Clear { .. } | Phase::Fall) && b.chain > 0 {
        c.text(x, y + 52., &format!("x{}", b.chain + 1), Face::S20, GOLD);
    } else {
        c.text(
            x,
            y + 52.,
            &format!("Best x{}", b.best_chain.max(1)),
            Face::S15,
            PAPER,
        );
    }
    c.text(
        x,
        y + 76.,
        &format!("{} shards", b.shattered),
        Face::R11,
        DIM,
    );

    // Points floating up from the board.
    for p in &b.popups {
        let (x, y) = at(BOARD_X as f32 + p.x, BOARD_Y as f32 + p.y);
        let text = format!("+{}", p.points);
        c.text_mid_center(x + 1., y + 1., &text, Face::S15, 0x000000C0);
        c.text_mid_center(x, y, &text, Face::S15, 0xFFFFFFFF);
    }
    let (mx, my) = at(BOARD_X as f32 + 72., BOARD_Y as f32 + 72.);
    if b.banner > 0 && !b.over {
        c.rrect(mx - 110., my - 28., 220., 56., 12., CARD);
        c.text_mid_center(mx, my - 6., &format!("Level {}", b.level), Face::S25, GOLD);
        c.text_mid_center(mx, my + 16., "A fresh board", Face::R13, PAPER);
    } else if b.shuffled > 0 {
        c.rrect(mx - 120., my - 18., 240., 36., 10., CARD);
        c.text_mid_center(mx, my, "No trades left · new board", Face::S13, PAPER);
    }

    if b.over {
        let rows: Vec<String> = g.end_rows().into_iter().map(|(_, r)| r).collect();
        let title = match b.mode {
            Mode::Journey => "No trades left",
            Mode::Rush => "Time!",
        };
        let foot = match g.placed {
            Some(Some(0)) => format!("{} · a new best!", grouped(b.score)),
            Some(Some(n)) => format!("{} · #{} of your best", grouped(b.score), n + 1),
            _ => format!("Score {}", grouped(b.score)),
        };
        let _ = card(
            c,
            mx - 125.,
            my,
            250.,
            title,
            &rows,
            g.end_focus,
            Some(&foot),
        );
    } else if let Menu::Pause(focus) = g.menu {
        let rows: Vec<String> = g.pause_rows().into_iter().map(|(_, r)| r).collect();
        let foot = match b.mode {
            Mode::Journey => format!("Level {} · {}", b.level, grouped(b.score)),
            Mode::Rush => format!("{}s left · {}", b.seconds_left(), grouped(b.score)),
        };
        let _ = card(c, mx - 125., my, 250., "Paused", &rows, focus, Some(&foot));
    }
}
