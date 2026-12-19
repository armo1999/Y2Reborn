//! Tears of Mithras: a tower defence game under Home > Games. Persian units hold the royal road
//! against Greek raiders marching on a temple of Mithras.
//!
//! The wheel walks the cursor over the tiles a unit can stand on; Previous and Next move it a row
//! up or down. Select places a unit, or upgrades or sells the one under the cursor. Play sends the
//! next wave, then doubles the speed; Menu pauses, with the same choices and the sun's rays. Holding
//! Select calls the rays of Mithras down on the cursor once the sun is full.
//!
//! The field is painted in software (`paint`) into a picture the runtime uploads (`picture`); the
//! bar above it and every card are ordinary drawing. Nothing runs while the screen is elsewhere.
pub mod art;
pub mod game;
pub mod levels;
pub mod paint;
#[cfg(test)]
mod tests;

use crate::{canvas::Canvas, text::Face, theme, Ui};
use game::{Battle, Outcome, SUN_FULL, UNITS};
use levels::LEVELS;
use paint::{Art, Extras, Pixels};
use reborn_core::{Action, AppModel, Effect, Screen};
use reborn_graphics::{Quad, Tex};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// The bar over the field.
pub const BAR: f32 = 40.;
const STEP: Duration = Duration::from_nanos(1_000_000_000 / game::RATE as u64);
/// The field's water and fire move this often between waves.
const IDLE_FRAME: Duration = Duration::from_millis(125);

/// What is kept on the player (`state/mithras.json`): battles opened, best scores and stars.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    #[serde(default)]
    pub opened: usize,
    #[serde(default)]
    pub best: Vec<u32>,
    #[serde(default)]
    pub stars: Vec<u8>,
}
impl Progress {
    pub fn parse(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
    /// Whether battle `i` can be fought: the first always, each after the one before is won.
    pub fn open(&self, i: usize) -> bool {
        i <= self.opened
    }
    fn record(&mut self, level: usize, score: u32, stars: u8) {
        if self.best.len() < LEVELS.len() {
            self.best.resize(LEVELS.len(), 0);
            self.stars.resize(LEVELS.len(), 0);
        }
        self.best[level] = self.best[level].max(score);
        self.stars[level] = self.stars[level].max(stars);
        self.opened = self.opened.max((level + 1).min(LEVELS.len() - 1));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Menu {
    #[default]
    None,
    /// Choosing a unit to place: the one in focus.
    Build(usize),
    /// The unit under the cursor: upgrade, sell or leave.
    Unit(usize),
    /// Menu: resume, send a wave, call the sun, restart or leave.
    Pause(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Resume,
    SendWave,
    Fast,
    Sun,
    Restart,
    Leave,
    Upgrade,
    Sell,
    Next,
    Again,
    List,
}

#[derive(Default)]
pub struct Mithras {
    pub battle: Option<Battle>,
    /// The battle in focus on the list.
    pub focus: usize,
    pub menu: Menu,
    /// Focus on the card at a battle's end.
    end_focus: usize,
    pub progress: Progress,
    /// The progress changed and should be saved.
    pub progress_changed: bool,
    /// The battle's result is in `progress`.
    recorded: bool,
    art: Option<Box<Art>>,
    ground: Pixels,
    ground_for: Option<usize>,
    canvas: Pixels,
    /// The picture under the bar, 480 x 320 RGBA, while `picture_changed` it is to be uploaded.
    pub picture: Vec<u8>,
    pub picture_changed: bool,
    /// The picture should be painted again.
    repaint: bool,
    frame: u32,
    next_step: Option<Instant>,
    next_frame: Option<Instant>,
    /// A message under the bar for a moment (not enough darics).
    note: Option<(&'static str, Instant)>,
}

impl Mithras {
    /// Steps of the battle are due often: the loop should wake for them.
    pub fn running(&self) -> bool {
        self.battle
            .as_ref()
            .is_some_and(|b| b.fighting() && b.outcome.is_none())
            && self.menu == Menu::None
    }
    /// A wave is marching: the screen stays on as if the wheel were turning.
    pub fn busy(&self) -> bool {
        self.running()
    }
    /// The screen was left or went dark: the battle waits.
    pub fn pause(&mut self) {
        if self.running() {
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
        let running = self.running();
        if running {
            let mut due = *self.next_step.get_or_insert(now);
            for _ in 0..4 {
                if now < due {
                    break;
                }
                if let Some(b) = &mut self.battle {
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
            // Water, fire and the cursor still move, slowly.
            let due = *self.next_frame.get_or_insert(now);
            if now >= due {
                self.frame = self.frame.wrapping_add(2);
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
    /// A battle that ended: its score is kept once.
    fn settle(&mut self) {
        let Some(b) = &self.battle else {
            return;
        };
        if let (Some(outcome), false) = (b.outcome, self.recorded) {
            self.recorded = true;
            self.menu = Menu::None;
            self.end_focus = 0;
            if outcome == Outcome::Won {
                self.progress.record(b.level, b.score, b.stars());
                self.progress_changed = true;
            }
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
        match &self.battle {
            Some(b) => {
                if self.ground_for != Some(b.level) {
                    paint::paint_ground(b, art, &mut self.ground);
                    self.ground_for = Some(b.level);
                }
                let extras = Extras {
                    cursor: b.outcome.is_none(),
                    ghost: match self.menu {
                        Menu::Build(i) => Some((UNITS[i], b.can_build(UNITS[i]))),
                        _ => None,
                    },
                    reach: b
                        .unit_at(b.cursor)
                        .filter(|_| b.outcome.is_none())
                        .map(|i| b.units[i].kind.stats(b.units[i].rank).range),
                    sun_aim: self.menu == Menu::Pause(self.sun_row()) && b.sun_ready(),
                };
                paint::paint_battle(b, art, &self.ground, self.frame, &extras, &mut self.canvas);
            }
            None => paint::paint_title(art, self.frame, &mut self.canvas),
        }
        self.canvas.doubled(&mut self.picture);
        self.picture_changed = true;
    }
    fn sun_row(&self) -> usize {
        self.pause_rows()
            .iter()
            .position(|(c, _)| *c == Choice::Sun)
            .unwrap_or(usize::MAX)
    }
    pub fn start(&mut self, level: usize) {
        self.battle = Some(Battle::new(level));
        self.menu = Menu::None;
        self.recorded = false;
        self.next_step = None;
        self.repaint = true;
    }
    fn say(&mut self, text: &'static str) {
        self.note = Some((text, Instant::now() + Duration::from_millis(1600)));
    }

    // ------------------------------------------------------------------------------ the cards

    fn pause_rows(&self) -> Vec<(Choice, String)> {
        let Some(b) = &self.battle else {
            return vec![];
        };
        let mut rows = vec![(Choice::Resume, "Resume".to_owned())];
        if b.fighting() {
            let fast = if b.fast { "On" } else { "Off" };
            rows.push((Choice::Fast, format!("Double Speed: {fast}")));
        } else if b.wave < b.waves {
            rows.push((Choice::SendWave, format!("Send Wave {}", b.wave + 1)));
        }
        let sun = if b.sun_ready() {
            "ready".to_owned()
        } else {
            format!("{}%", b.sun * 100 / SUN_FULL)
        };
        rows.push((Choice::Sun, format!("Rays of Mithras ({sun})")));
        rows.push((Choice::Restart, "Restart Battle".to_owned()));
        rows.push((Choice::Leave, "Leave Battle".to_owned()));
        rows
    }
    fn unit_rows(&self) -> Vec<(Choice, String)> {
        let Some(b) = &self.battle else {
            return vec![];
        };
        let Some(u) = b.unit_at(b.cursor).map(|i| &b.units[i]) else {
            return vec![];
        };
        let mut rows = vec![];
        match u.kind.upgrade(u.rank) {
            Some(price) => rows.push((
                Choice::Upgrade,
                format!("Train to Rank {} - {price} darics", u.rank + 2),
            )),
            None => rows.push((Choice::Resume, "Fully trained".to_owned())),
        }
        rows.push((Choice::Sell, format!("Dismiss for {} darics", u.refund())));
        rows.push((Choice::Resume, "Back".to_owned()));
        rows
    }
    fn end_rows(&self) -> Vec<(Choice, String)> {
        let Some(b) = &self.battle else {
            return vec![];
        };
        let mut rows = vec![];
        if b.outcome == Some(Outcome::Won) && b.level + 1 < LEVELS.len() {
            rows.push((Choice::Next, format!("On to {}", LEVELS[b.level + 1].name)));
        }
        rows.push((Choice::Again, "Fight Again".to_owned()));
        rows.push((Choice::List, "Battle List".to_owned()));
        rows
    }

    fn choose(&mut self, choice: Choice) {
        let Some(b) = &mut self.battle else {
            return;
        };
        self.menu = Menu::None;
        match choice {
            Choice::Resume => {}
            Choice::SendWave => {
                b.send_wave();
            }
            Choice::Fast => b.fast = !b.fast,
            Choice::Sun => {
                if !b.call_sun() {
                    self.say("The sun is still rising");
                }
            }
            Choice::Restart | Choice::Again => {
                let level = b.level;
                self.start(level);
            }
            Choice::Next => {
                let level = b.level + 1;
                self.focus = level;
                self.start(level);
            }
            Choice::Leave | Choice::List => {
                self.focus = b.level.min(self.progress.opened);
                self.battle = None;
            }
            Choice::Upgrade => {
                if let Some(i) = b.unit_at(b.cursor) {
                    if !b.upgrade(i) {
                        self.say("Not enough darics");
                        self.menu = Menu::Unit(0);
                    }
                }
            }
            Choice::Sell => {
                if let Some(i) = b.unit_at(b.cursor) {
                    b.sell(i);
                }
            }
        }
        self.repaint = true;
    }

    /// One press or turn on the game's screen.
    pub fn act(&mut self, action: Action) -> bool {
        let wheel = match action {
            Action::WheelClockwise(n) => i32::from(n.max(1)),
            Action::WheelCounterClockwise(n) => -i32::from(n.max(1)),
            _ => 0,
        };
        let up = matches!(
            action,
            Action::PreviousTrack | Action::NavigateUp | Action::NavigateLeft
        );
        let down = matches!(
            action,
            Action::NextTrack | Action::NavigateDown | Action::NavigateRight
        );
        self.repaint = true;
        let Some(b) = &mut self.battle else {
            // The battle list.
            let n = LEVELS.len() as i32;
            match action {
                _ if wheel != 0 => {
                    self.focus = (self.focus as i32 + wheel).clamp(0, n - 1) as usize
                }
                _ if up => self.focus = self.focus.saturating_sub(1),
                _ if down => self.focus = (self.focus + 1).min(LEVELS.len() - 1),
                Action::Select | Action::PlayPause if self.progress.open(self.focus) => {
                    self.start(self.focus)
                }
                Action::Select | Action::PlayPause => self.say("Win the battle before it first"),
                _ => return false,
            }
            return true;
        };
        if b.outcome.is_some() {
            let rows = self.end_rows();
            match action {
                _ if wheel != 0 || up || down => {
                    let by = if wheel != 0 {
                        wheel
                    } else if up {
                        -1
                    } else {
                        1
                    };
                    self.end_focus =
                        (self.end_focus as i32 + by).clamp(0, rows.len() as i32 - 1) as usize;
                }
                Action::Select | Action::PlayPause => {
                    if let Some((c, _)) = rows.get(self.end_focus) {
                        self.choose(*c);
                    }
                }
                Action::Back => self.choose(Choice::List),
                _ => return false,
            }
            return true;
        }
        let list = |i: usize, by: i32, n: usize| (i as i32 + by).clamp(0, n as i32 - 1) as usize;
        let by = if wheel != 0 {
            wheel
        } else if up {
            -1
        } else {
            1
        };
        let moved = wheel != 0 || up || down;
        if let Menu::Unit(i) | Menu::Pause(i) = self.menu {
            let pause = matches!(self.menu, Menu::Pause(_));
            let rows = if pause {
                self.pause_rows()
            } else {
                self.unit_rows()
            };
            let fighting = self.battle.as_ref().is_some_and(Battle::fighting);
            match action {
                _ if moved => {
                    let i = list(i, by, rows.len());
                    self.menu = if pause { Menu::Pause(i) } else { Menu::Unit(i) };
                }
                Action::Select => {
                    if let Some((c, _)) = rows.get(i) {
                        self.choose(*c);
                    }
                }
                Action::PlayPause if pause => self.choose(if fighting {
                    Choice::Resume
                } else {
                    Choice::SendWave
                }),
                Action::Back | Action::ContextMenu => self.menu = Menu::None,
                _ => {}
            }
            return true;
        }
        let Some(b) = &mut self.battle else {
            return false;
        };
        match self.menu {
            Menu::Build(i) => match action {
                _ if moved => self.menu = Menu::Build(list(i, by, UNITS.len())),
                Action::Select => {
                    if b.build(UNITS[i]) {
                        self.menu = Menu::None;
                    } else {
                        self.say("Not enough darics");
                    }
                }
                Action::Back | Action::ContextMenu => self.menu = Menu::None,
                _ => {}
            },
            _ => match action {
                _ if wheel != 0 => b.move_cursor(wheel),
                _ if up => b.move_row(false),
                _ if down => b.move_row(true),
                Action::Select => {
                    self.menu = if b.unit_at(b.cursor).is_some() {
                        Menu::Unit(0)
                    } else {
                        Menu::Build(0)
                    }
                }
                Action::PlayPause => {
                    if b.fighting() {
                        b.fast = !b.fast;
                    } else if !b.send_wave() {
                        self.say("No more waves");
                    }
                }
                Action::ContextMenu => {
                    if !b.call_sun() {
                        self.say("The sun is still rising");
                    }
                }
                Action::Back => self.menu = Menu::Pause(0),
                _ => return false,
            },
        }
        true
    }
}

impl Ui {
    pub(crate) fn mithras_action(&mut self, model: &AppModel, action: Action) -> Option<Effect> {
        if model.screen != Screen::Mithras
            || model.screen_off
            || model.navigation.modal.is_some()
            || self.keyboard.is_some()
            || self.alert.is_some()
        {
            return None;
        }
        match action {
            // Volume keeps its job; Home leaves with the battle waiting.
            Action::VolumeUp | Action::VolumeDown | Action::Home | Action::ShowNowPlaying => {
                self.mithras.pause();
                None
            }
            Action::Back if self.mithras.battle.is_none() => None,
            _ => self.mithras.act(action).then_some(Effect::None),
        }
    }
}

// ------------------------------------------------------------------------------------ drawing

const GOLD: u32 = 0xF2C440FF;
const PAPER: u32 = 0xF4ECD8FF;
const BAR_BG: u32 = 0x1C1026FF;
const CARD: u32 = 0x1C1026F2;
const CARD_RULE: u32 = 0xB07C20FF;

/// Three suns, the earned ones lit: a battle's stars.
fn suns(c: &mut Canvas, x: f32, cy: f32, earned: u8) {
    for i in 0..3u8 {
        let cx = x + f32::from(i) * 16.;
        if i < earned {
            c.disc(cx, cy, 6., 0xB07C20FF);
            c.disc(cx, cy, 4.5, GOLD);
        } else {
            c.ring(cx, cy, 5.5, 1.5, 0x8A7A6AFF);
        }
    }
}

/// A card of rows with one in focus, at `x`, its middle at `cy`; a row may end in suns.
#[allow(clippy::too_many_arguments)]
fn card(
    c: &mut Canvas,
    x: f32,
    cy: f32,
    w: f32,
    title: &str,
    rows: &[String],
    stars: &[Option<u8>],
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
            c.rrect(x + 6., ry, w - 12., row_h - 2., 7., 0x6A2C8EFF);
        }
        c.text(
            x + 14.,
            ry + 20.,
            row,
            Face::S15,
            if i == focus { 0xFFFFFFFF } else { PAPER },
        );
        if let Some(Some(n)) = stars.get(i) {
            suns(c, x + w - 54., ry + 14., *n);
        }
    }
    if let Some(foot) = foot {
        c.text(x + 14., y + h - 10., foot, Face::R13, 0xC4B49AFF);
    }
    y
}

pub(crate) fn draw(c: &mut Canvas, ui: &Ui) {
    let g = &ui.mithras;
    c.rect(0., 0., theme::WIDTH, theme::HEIGHT, 0x000000FF);
    c.draw.push(Quad {
        tex: Tex::Video,
        ..Quad::rect(0., BAR, theme::WIDTH, theme::HEIGHT - BAR, 0xFFFFFFFF)
    });
    c.rect(0., 0., theme::WIDTH, BAR, BAR_BG);
    c.rect(0., BAR - 2., theme::WIDTH, 2., CARD_RULE);
    match &g.battle {
        None => draw_title(c, g),
        Some(b) => draw_battle(c, g, b),
    }
    if let Some((note, _)) = g.note {
        let w = 300.;
        c.rrect(
            theme::WIDTH / 2. - w / 2.,
            BAR + 10.,
            w,
            30.,
            10.,
            0x7C1E24F0,
        );
        c.text_mid_center(theme::WIDTH / 2., BAR + 25., note, Face::S13, PAPER);
    }
}

fn draw_title(c: &mut Canvas, g: &Mithras) {
    c.text(16., 28., "TEARS OF MITHRAS", Face::S20, GOLD);
    let stars: u32 = g.progress.stars.iter().map(|&s| u32::from(s)).sum();
    c.text_right(
        theme::WIDTH - 16.,
        27.,
        &format!("{stars} / 15 suns"),
        Face::R15,
        PAPER,
    );
    let rows: Vec<String> = LEVELS
        .iter()
        .enumerate()
        .map(|(i, l)| {
            if !g.progress.open(i) {
                return format!("{}. Locked", i + 1);
            }
            format!("{}. {}", i + 1, l.name)
        })
        .collect();
    let stars: Vec<Option<u8>> = (0..LEVELS.len())
        .map(|i| {
            g.progress
                .open(i)
                .then(|| g.progress.stars.get(i).copied().unwrap_or(0))
        })
        .collect();
    let level = &LEVELS[g.focus];
    let best = g.progress.best.get(g.focus).copied().unwrap_or(0);
    let foot = if !g.progress.open(g.focus) {
        "Win the battle before it first".to_owned()
    } else if best > 0 {
        format!("{} waves · best {best}", level.waves)
    } else {
        format!("{} waves", level.waves)
    };
    let _ = card(
        c,
        196.,
        200.,
        270.,
        "Choose a battle",
        &rows,
        &stars,
        g.focus,
        Some(&foot),
    );
}

fn draw_battle(c: &mut Canvas, g: &Mithras, b: &Battle) {
    // Wave, darics, the temple's fire and the sun.
    c.text(
        14.,
        27.,
        &format!("Wave {}/{}", b.wave, b.waves),
        Face::S17,
        PAPER,
    );
    c.disc(134., 20., 8., 0xB07C20FF);
    c.disc(134., 20., 6., GOLD);
    c.text(148., 27., &b.darics.to_string(), Face::S17, GOLD);
    c.disc(222., 21., 7., 0xE04818FF);
    c.disc(222., 19., 4., 0xFFF2A0FF);
    let fire = if b.embers <= game::EMBERS / 4 {
        0xFF7864FF
    } else {
        PAPER
    };
    c.text(236., 27., &b.embers.to_string(), Face::S17, fire);
    let (mx, mw) = (300., 120.);
    c.text(mx - 2., 14., "SUN", Face::S10, GOLD);
    c.rrect(mx + 24., 8., mw, 10., 5., 0x33263CFF);
    let full = b.sun as f32 / SUN_FULL as f32;
    if full > 0. {
        let colour = if b.sun_ready() {
            0xFFF2A0FF
        } else {
            0xF88A20FF
        };
        c.rrect(mx + 24., 8., (mw * full).max(10.), 10., 5., colour);
    }
    let hint = if b.sun_ready() {
        "Hold Select"
    } else if b.fast {
        "Speed x2"
    } else if b.fighting() {
        "Play: speed"
    } else {
        "Play: next wave"
    };
    c.text_right(theme::WIDTH - 12., 33., hint, Face::R11, 0xC4B49AFF);
    // Cards sit on the side away from the cursor.
    let side = if b.cursor.0 < levels::COLS / 2 {
        theme::WIDTH - 262.
    } else {
        18.
    };
    let cy = BAR + 160.;
    match (b.outcome, g.menu) {
        (Some(outcome), _) => {
            let rows: Vec<String> = g.end_rows().into_iter().map(|(_, r)| r).collect();
            let (title, foot) = match outcome {
                Outcome::Won => ("The fire still burns!", format!("Score {}", b.score)),
                Outcome::Lost => (
                    "The fire has gone out",
                    format!("Held {} of {} waves", b.wave.saturating_sub(1), b.waves),
                ),
            };
            c.rect(0., BAR, theme::WIDTH, theme::HEIGHT - BAR, 0x00000070);
            let top = card(
                c,
                90.,
                cy,
                300.,
                title,
                &rows,
                &[],
                g.end_focus,
                Some(&foot),
            );
            if outcome == Outcome::Won {
                suns(c, 90. + 300. - 50., top + 21., b.stars());
            }
        }
        (None, Menu::Build(focus)) => {
            let rows: Vec<String> = UNITS
                .iter()
                .map(|u| format!("{} - {}", u.name(), u.cost()))
                .collect();
            let unit = UNITS[focus];
            let s = unit.stats(0);
            let foot = format!("{} · reach {}", unit.about(), (s.range / 16.).round());
            let _ = card(
                c,
                side,
                cy,
                244.,
                "Place a unit",
                &rows,
                &[],
                focus,
                Some(&foot),
            );
        }
        (None, Menu::Unit(focus)) => {
            if let Some(u) = b.unit_at(b.cursor).map(|i| &b.units[i]) {
                let rows: Vec<String> = g.unit_rows().into_iter().map(|(_, r)| r).collect();
                let title = format!("{} · Rank {}", u.kind.name(), u.rank + 1);
                let _ = card(
                    c,
                    side,
                    cy,
                    244.,
                    &title,
                    &rows,
                    &[],
                    focus,
                    Some(u.kind.about()),
                );
            }
        }
        (None, Menu::Pause(focus)) => {
            let rows: Vec<String> = g.pause_rows().into_iter().map(|(_, r)| r).collect();
            let level = &LEVELS[b.level];
            let _ = card(
                c,
                side,
                cy,
                244.,
                level.name,
                &rows,
                &[],
                focus,
                Some(level.line),
            );
        }
        (None, Menu::None) => {
            if b.wave == 0 && !b.fighting() {
                let msg = "Select: place units · Play: send the first wave";
                let w = 420.;
                c.rrect(
                    theme::WIDTH / 2. - w / 2.,
                    theme::HEIGHT - 40.,
                    w,
                    30.,
                    10.,
                    CARD,
                );
                c.text_mid_center(
                    theme::WIDTH / 2.,
                    theme::HEIGHT - 25.,
                    msg,
                    Face::S13,
                    PAPER,
                );
            }
        }
    }
}
