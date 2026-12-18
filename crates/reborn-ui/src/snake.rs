//! Snake: a small game on Home. The wheel steers (clockwise turns right, counter-clockwise turns
//! left, as does Next / Previous), Select starts, pauses and plays again. Music keeps playing; the
//! play and volume buttons keep their usual jobs. The runtime steps the game (`tick`).
use crate::{canvas::Canvas, text::Face, theme::color, Ui};
use reborn_core::{Action, AppModel, Effect, Screen};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const COLS: i32 = 28;
pub const ROWS: i32 = 17;
const CELL: f32 = 16.;
const X0: f32 = (crate::theme::WIDTH - COLS as f32 * CELL) / 2.;
const Y0: f32 = 64.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Ready,
    Playing,
    Paused,
    Over,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dir {
    Up,
    Right,
    Down,
    Left,
}
impl Dir {
    fn right(self) -> Self {
        match self {
            Dir::Up => Dir::Right,
            Dir::Right => Dir::Down,
            Dir::Down => Dir::Left,
            Dir::Left => Dir::Up,
        }
    }
    fn left(self) -> Self {
        self.right().right().right()
    }
    fn step(self) -> (i32, i32) {
        match self {
            Dir::Up => (0, -1),
            Dir::Right => (1, 0),
            Dir::Down => (0, 1),
            Dir::Left => (-1, 0),
        }
    }
}

pub struct Game {
    pub phase: Phase,
    /// Head first.
    body: VecDeque<(i32, i32)>,
    dir: Dir,
    /// Turns asked for and not yet taken: at most two, one per step.
    turns: VecDeque<bool>,
    food: (i32, i32),
    pub score: u32,
    pub best: u32,
    /// The best score changed and should be saved.
    pub best_changed: bool,
    seed: u64,
    next_step: Option<Instant>,
}

impl Default for Game {
    fn default() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64)
            | 1;
        let mut game = Self {
            phase: Phase::Ready,
            body: VecDeque::new(),
            dir: Dir::Right,
            turns: VecDeque::new(),
            food: (0, 0),
            score: 0,
            best: 0,
            best_changed: false,
            seed,
            next_step: None,
        };
        game.reset();
        game
    }
}

impl Game {
    fn random(&mut self) -> u64 {
        // xorshift64
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed = x;
        x
    }
    fn reset(&mut self) {
        let (y, x) = (ROWS / 2, COLS / 2);
        self.body = (0..4).map(|i| (x - i, y)).collect();
        self.dir = Dir::Right;
        self.turns.clear();
        self.score = 0;
        self.place_food();
    }
    fn place_food(&mut self) {
        let free = (COLS * ROWS) as usize - self.body.len();
        if free == 0 {
            return;
        }
        let mut n = (self.random() % free as u64) as usize;
        for y in 0..ROWS {
            for x in 0..COLS {
                if !self.body.contains(&(x, y)) {
                    if n == 0 {
                        self.food = (x, y);
                        return;
                    }
                    n -= 1;
                }
            }
        }
    }
    /// Milliseconds between steps: quicker as the snake grows.
    fn interval(&self) -> Duration {
        Duration::from_millis(u64::from(160u32.saturating_sub(self.score * 4).max(75)))
    }
    pub fn turn(&mut self, right: bool) {
        if self.phase == Phase::Playing && self.turns.len() < 2 {
            self.turns.push_back(right);
        }
    }
    /// Select: start, pause, carry on, or play again.
    pub fn select(&mut self, now: Instant) {
        self.phase = match self.phase {
            Phase::Ready => Phase::Playing,
            Phase::Playing => Phase::Paused,
            Phase::Paused => Phase::Playing,
            Phase::Over => {
                self.reset();
                Phase::Playing
            }
        };
        self.next_step = (self.phase == Phase::Playing).then(|| now + self.interval());
    }
    pub fn pause(&mut self) {
        if self.phase == Phase::Playing {
            self.phase = Phase::Paused;
            self.next_step = None;
        }
    }
    /// One move forward. Returns false when the snake hit a wall or itself.
    fn step(&mut self) -> bool {
        if let Some(right) = self.turns.pop_front() {
            self.dir = if right {
                self.dir.right()
            } else {
                self.dir.left()
            };
        }
        let (dx, dy) = self.dir.step();
        let (hx, hy) = self.body[0];
        let head = (hx + dx, hy + dy);
        let eats = head == self.food;
        if !eats {
            self.body.pop_back();
        }
        if head.0 < 0 || head.0 >= COLS || head.1 < 0 || head.1 >= ROWS || self.body.contains(&head)
        {
            if !eats {
                // Put the tail back so the last picture shows the snake as it was.
                let tail = *self.body.back().unwrap_or(&head);
                self.body.push_back(tail);
            }
            return false;
        }
        self.body.push_front(head);
        if eats {
            self.score += 1;
            if self.score > self.best {
                self.best = self.score;
                self.best_changed = true;
            }
            self.place_food();
        }
        true
    }
    /// Advance by the time that has passed; true when the picture changed.
    pub fn tick(&mut self, now: Instant) -> bool {
        if self.phase != Phase::Playing {
            return false;
        }
        let Some(mut due) = self.next_step else {
            self.next_step = Some(now + self.interval());
            return false;
        };
        let mut moved = false;
        // Catch up at most a few steps after a stall rather than racing ahead.
        for _ in 0..3 {
            if now < due {
                break;
            }
            moved = true;
            if !self.step() {
                self.phase = Phase::Over;
                self.next_step = None;
                return true;
            }
            due += self.interval();
        }
        if now >= due {
            due = now + self.interval();
        }
        self.next_step = Some(due);
        moved
    }
    pub fn playing(&self) -> bool {
        self.phase == Phase::Playing
    }
}

impl Ui {
    pub(crate) fn snake_action(&mut self, model: &AppModel, action: Action) -> Option<Effect> {
        if model.screen != Screen::Snake
            || model.screen_off
            || model.navigation.modal.is_some()
            || self.keyboard.is_some()
            || self.alert.is_some()
        {
            return None;
        }
        let game = &mut self.snake;
        match action {
            Action::WheelClockwise(_) | Action::NextTrack | Action::NavigateRight => {
                game.turn(true)
            }
            Action::WheelCounterClockwise(_) | Action::PreviousTrack | Action::NavigateLeft => {
                game.turn(false)
            }
            Action::Select => game.select(Instant::now()),
            Action::Back | Action::Home | Action::ContextMenu => {
                game.pause();
                return None;
            }
            _ => return None,
        }
        Some(Effect::None)
    }
}

pub(crate) fn draw(c: &mut Canvas, ui: &Ui) {
    let game = &ui.snake;
    c.text(20., 30., "SNAKE", Face::S10, color::ACCENT);
    c.text(
        20.,
        52.,
        &format!("Score {}", game.score),
        Face::S17,
        color::TEXT,
    );
    c.text_right(
        crate::theme::WIDTH - 20.,
        52.,
        &format!("Best {}", game.best),
        Face::R15,
        color::MUTED,
    );
    let (w, h) = (COLS as f32 * CELL, ROWS as f32 * CELL);
    c.rrect(X0 - 3., Y0 - 3., w + 6., h + 6., 6., color::RING_TRACK);
    c.rect(X0, Y0, w, h, color::BG);
    let cell = |c: &mut Canvas, (x, y): (i32, i32), inset: f32, r: f32, colour: u32| {
        c.rrect(
            X0 + x as f32 * CELL + inset,
            Y0 + y as f32 * CELL + inset,
            CELL - 2. * inset,
            CELL - 2. * inset,
            r,
            colour,
        );
    };
    let (fx, fy) = game.food;
    c.disc(
        X0 + fx as f32 * CELL + CELL / 2.,
        Y0 + fy as f32 * CELL + CELL / 2.,
        CELL / 2. - 2.,
        color::DANGER,
    );
    for (i, part) in game.body.iter().enumerate().rev() {
        let colour = if i == 0 {
            color::ACCENT
        } else {
            color::SUCCESS
        };
        cell(c, *part, 1., 4., colour);
    }
    let message = match game.phase {
        Phase::Ready => Some(("Snake", "Press Select to start. Turn the wheel to steer.")),
        Phase::Paused => Some(("Paused", "Press Select to carry on.")),
        Phase::Over => Some(("Game over", "Press Select to play again.")),
        Phase::Playing => None,
    };
    if let Some((title, body)) = message {
        let (cx, cy) = (crate::theme::WIDTH / 2., Y0 + h / 2.);
        c.rrect(cx - 190., cy - 46., 380., 92., 14., color::SHEET);
        c.text_center(cx, cy - 6., title, Face::S25, color::TEXT);
        c.text_center(cx, cy + 26., body, Face::R15, color::MUTED);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_eats_grows_and_ends_at_the_wall() {
        let mut g = Game::default();
        let t0 = Instant::now();
        g.select(t0);
        assert!(g.playing());
        let head = g.body[0];
        g.food = (head.0 + 1, head.1);
        assert!(g.step());
        assert_eq!((g.score, g.body.len()), (1, 5));
        assert!(g.best_changed && g.best == 1);
        // Straight on to the right-hand wall.
        let mut steps = 0;
        while g.step() {
            g.food = (-5, -5);
            steps += 1;
            assert!(steps < COLS);
        }
        assert_eq!(g.body[0].0, COLS - 1);
    }

    #[test]
    fn wheel_turns_one_step_at_a_time() {
        let mut g = Game::default();
        g.select(Instant::now());
        g.food = (-5, -5);
        g.turn(true);
        g.turn(true);
        g.turn(true); // a third turn is dropped
        let (x, y) = g.body[0];
        g.step();
        assert_eq!(g.body[0], (x, y + 1)); // now heading down
        g.step();
        assert_eq!(g.body[0], (x - 1, y + 1)); // then left
        g.step();
        assert_eq!(g.body[0], (x - 2, y + 1));
    }

    #[test]
    fn select_pauses_and_restarts_after_game_over() {
        let mut g = Game::default();
        let now = Instant::now();
        g.select(now);
        g.select(now);
        assert_eq!(g.phase, Phase::Paused);
        assert!(!g.tick(now + Duration::from_secs(5)));
        g.phase = Phase::Over;
        g.score = 7;
        g.select(now);
        assert_eq!((g.phase, g.score, g.body.len()), (Phase::Playing, 0, 4));
    }

    #[test]
    fn food_never_lands_on_the_snake() {
        let mut g = Game::default();
        for _ in 0..500 {
            g.place_food();
            assert!(!g.body.contains(&g.food));
            assert!((0..COLS).contains(&g.food.0) && (0..ROWS).contains(&g.food.1));
        }
    }
}
