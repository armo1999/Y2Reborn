//! Shardfall's board: eight by eight shards of seven kinds. Two neighbours trade places when that
//! lines up three or more of a kind; those shatter, the shards above fall into the gaps and new
//! ones drop in from the top, which can line up more (a cascade, worth more each step).
//!
//! Four in a line leave a Flare shard behind, which bursts its three by three neighbours when it
//! shatters; an L or a T does the same. Five in a line leave a Prism, which traded with any shard
//! shatters every shard of that kind. Everything here is plain state stepped at `RATE`; the
//! painter only reads it.

/// Steps a second.
pub const RATE: u32 = 30;
pub const SIZE: usize = 8;
/// Kinds of shard (a Prism has none).
pub const KINDS: u8 = 7;
/// One cell, in the field's pixels.
pub const CELL: i32 = 18;
/// Steps a trade takes, there and (when nothing lines up) back.
const SWAP_STEPS: u8 = 5;
/// Steps the shattering takes.
pub const CLEAR_STEPS: u8 = 9;
/// Falling: pixels a step, gained each step, at most.
const GRAVITY: f32 = 0.9;
const MAX_FALL: f32 = 9.;
/// A Rush lasts this long.
pub const RUSH_SECONDS: u32 = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Power {
    #[default]
    None,
    /// Bursts its neighbours when it shatters.
    Flare,
    /// Traded with a shard, shatters all of its kind.
    Prism,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shard {
    /// 0..KINDS; a Prism's is ignored.
    pub kind: u8,
    pub power: Power,
    /// Pixels above its place while it falls.
    pub lift: f32,
    pub speed: f32,
}
impl Shard {
    pub fn new(kind: u8) -> Self {
        Self {
            kind,
            power: Power::None,
            lift: 0.,
            speed: 0.,
        }
    }
    fn matches(&self, other: &Shard) -> bool {
        self.power != Power::Prism && other.power != Power::Prism && self.kind == other.kind
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Levels one after another until no trade is left.
    Journey,
    /// As many points as can be had in ninety seconds; a stuck board is dealt again.
    Rush,
}

/// What the board is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Waiting for a trade.
    Still,
    /// Two shards trading places: `back` when nothing lined up and they return.
    Swap {
        a: (usize, usize),
        b: (usize, usize),
        step: u8,
        back: bool,
    },
    /// The marked shards shattering.
    Clear { step: u8 },
    /// Shards falling into the gaps.
    Fall,
}

/// A sound the board asks for; the screen hands the last one to the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Pick,
    Trade,
    Refused,
    /// A shattering, by the cascade's step (0 the first).
    Shatter(u8),
    Flare,
    Prism,
    Level,
    Over,
}
impl Sound {
    /// The number the player's tone table knows it by.
    pub fn id(self) -> u8 {
        match self {
            Self::Pick => 1,
            Self::Trade => 2,
            Self::Refused => 3,
            Self::Shatter(n) => 10 + n.min(7),
            Self::Flare => 4,
            Self::Prism => 5,
            Self::Level => 6,
            Self::Over => 7,
        }
    }
    /// Which of two sounds in one step is heard.
    fn weight(self) -> u8 {
        match self {
            Self::Pick => 0,
            Self::Trade | Self::Refused => 1,
            Self::Shatter(_) => 2,
            Self::Flare => 3,
            Self::Prism => 4,
            Self::Level | Self::Over => 5,
        }
    }
}

/// A spark from a shattered shard (field pixels, colour by kind).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spark {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub kind: u8,
    pub life: u8,
}

/// Points shown floating up from where they were won.
#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub x: f32,
    pub y: f32,
    pub points: u32,
    pub life: u8,
}

/// A small, fixed random source: the same seed deals the same game.
#[derive(Clone, Debug)]
pub struct Rng(u32);
impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed.max(1))
    }
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: u32) -> u32 {
        self.next_u32() % n.max(1)
    }
    fn unit(&mut self) -> f32 {
        (self.next_u32() % 1000) as f32 / 1000.
    }
}

pub type Grid = [[Option<Shard>; SIZE]; SIZE];

pub struct Board {
    /// `cells[row][col]`.
    pub cells: Grid,
    pub phase: Phase,
    pub mode: Mode,
    pub score: u32,
    pub level: u32,
    /// Points toward the next level (Journey).
    pub progress: u32,
    /// Cascade step of the shattering under way.
    pub chain: u8,
    /// Marked to shatter.
    pub doomed: [[bool; SIZE]; SIZE],
    /// Powers to leave behind when the shattering ends.
    pending: Vec<((usize, usize), Shard)>,
    pub sparks: Vec<Spark>,
    pub popups: Vec<Popup>,
    /// The cursor and the shard picked to trade.
    pub cursor: (usize, usize),
    pub picked: Option<(usize, usize)>,
    /// The neighbour a picked shard would trade with: 0 right, 1 down, 2 left, 3 up.
    pub aim: u8,
    /// A trade the player could make, shown after a hint.
    pub hint: Option<((usize, usize), (usize, usize))>,
    /// Rush: steps left.
    pub time_left: u32,
    pub over: bool,
    /// A level was just reached: steps the banner still shows.
    pub banner: u8,
    /// No trade left: the board is being dealt again (Rush) or the game ends.
    pub shuffled: u8,
    /// A level was reached: the board is dealt again once the cascade ends.
    level_up: bool,
    pub sound: Option<Sound>,
    /// The cell last traded into, where a power is left.
    moved: Option<(usize, usize)>,
    /// Largest cascade and shards shattered, for the end card.
    pub best_chain: u8,
    pub shattered: u32,
    rng: Rng,
}

pub const DIRS: [(i32, i32); 4] = [(0, 1), (1, 0), (0, -1), (-1, 0)];

pub fn neighbour(at: (usize, usize), dir: u8) -> Option<(usize, usize)> {
    let (dr, dc) = DIRS[usize::from(dir % 4)];
    let r = at.0 as i32 + dr;
    let c = at.1 as i32 + dc;
    ((0..SIZE as i32).contains(&r) && (0..SIZE as i32).contains(&c))
        .then_some((r as usize, c as usize))
}

/// Points for a level's goal.
pub fn goal(level: u32) -> u32 {
    600 + level.min(40) * 300
}

impl Board {
    pub fn new(mode: Mode, seed: u32) -> Self {
        let mut b = Self {
            cells: [[None; SIZE]; SIZE],
            phase: Phase::Fall,
            mode,
            score: 0,
            level: 1,
            progress: 0,
            chain: 0,
            doomed: [[false; SIZE]; SIZE],
            pending: vec![],
            sparks: vec![],
            popups: vec![],
            cursor: (3, 3),
            picked: None,
            aim: 0,
            hint: None,
            time_left: RUSH_SECONDS * RATE,
            over: false,
            banner: 0,
            shuffled: 0,
            level_up: false,
            sound: None,
            moved: None,
            best_chain: 0,
            shattered: 0,
            rng: Rng::new(seed),
        };
        b.deal();
        b
    }

    /// A fresh board with no line already made and at least one trade, dropping in from above.
    pub fn deal(&mut self) {
        loop {
            for r in 0..SIZE {
                for c in 0..SIZE {
                    let mut kind = self.rng.below(u32::from(KINDS)) as u8;
                    let mut tries = 0;
                    while tries < 20 && self.would_line(r, c, kind) {
                        kind = self.rng.below(u32::from(KINDS)) as u8;
                        tries += 1;
                    }
                    self.cells[r][c] = Some(Shard::new(kind));
                }
            }
            if find_lines(&self.cells).is_empty() && find_move(&self.cells).is_some() {
                break;
            }
        }
        for r in 0..SIZE {
            for c in 0..SIZE {
                if let Some(s) = &mut self.cells[r][c] {
                    s.lift = (SIZE as i32 * CELL + (SIZE - 1 - r) as i32 * 6 + c as i32 * 3) as f32;
                    s.speed = 0.;
                }
            }
        }
        self.phase = Phase::Fall;
        self.picked = None;
        self.hint = None;
    }

    fn would_line(&self, r: usize, c: usize, kind: u8) -> bool {
        let same = |rr: usize, cc: usize| {
            self.cells[rr][cc].is_some_and(|s| s.kind == kind && s.power != Power::Prism)
        };
        (c >= 2 && same(r, c - 1) && same(r, c - 2)) || (r >= 2 && same(r - 1, c) && same(r - 2, c))
    }

    fn say(&mut self, s: Sound) {
        if self.sound.is_none_or(|old| s.weight() >= old.weight()) {
            self.sound = Some(s);
        }
    }

    /// Waiting for the player.
    pub fn still(&self) -> bool {
        self.phase == Phase::Still && !self.over
    }
    /// Anything is moving that needs steps at `RATE`.
    pub fn moving(&self) -> bool {
        !self.over && (self.phase != Phase::Still || self.mode == Mode::Rush)
            || !self.sparks.is_empty()
            || !self.popups.is_empty()
            || self.banner > 0
    }

    // ---------------------------------------------------------------------------- the player

    pub fn move_cursor(&mut self, by: i32) {
        let n = (SIZE * SIZE) as i32;
        let at = (self.cursor.0 * SIZE + self.cursor.1) as i32;
        let to = (at + by).rem_euclid(n) as usize;
        self.cursor = (to / SIZE, to % SIZE);
    }
    pub fn move_row(&mut self, down: bool) {
        self.cursor.0 = if down {
            (self.cursor.0 + 1) % SIZE
        } else {
            (self.cursor.0 + SIZE - 1) % SIZE
        };
    }
    /// Pick the shard under the cursor; its first neighbour on the board is aimed at.
    pub fn pick(&mut self) -> bool {
        if !self.still() || self.cells[self.cursor.0][self.cursor.1].is_none() {
            return false;
        }
        self.picked = Some(self.cursor);
        self.aim = (0..4)
            .find(|&d| neighbour(self.cursor, d).is_some())
            .unwrap_or(0);
        self.say(Sound::Pick);
        true
    }
    /// Turn the aim to the next (or previous) neighbour on the board.
    pub fn turn_aim(&mut self, by: i32) {
        let Some(at) = self.picked else { return };
        let step = if by < 0 { 3 } else { 1 };
        for _ in 0..by.unsigned_abs().min(4) {
            let mut d = self.aim;
            for _ in 0..4 {
                d = (d + step) % 4;
                if neighbour(at, d).is_some() {
                    break;
                }
            }
            self.aim = d;
        }
    }
    /// Aim straight at the neighbour in `dir`, when there is one.
    pub fn aim_at(&mut self, dir: u8) {
        if let Some(at) = self.picked {
            if neighbour(at, dir).is_some() {
                self.aim = dir;
            }
        }
    }
    pub fn unpick(&mut self) {
        self.picked = None;
    }
    /// Trade the picked shard with the one aimed at.
    pub fn trade(&mut self) -> bool {
        let Some(a) = self.picked.take() else {
            return false;
        };
        let Some(b) = neighbour(a, self.aim) else {
            return false;
        };
        if !self.still() || self.cells[a.0][a.1].is_none() || self.cells[b.0][b.1].is_none() {
            return false;
        }
        self.hint = None;
        self.cursor = b;
        self.phase = Phase::Swap {
            a,
            b,
            step: 0,
            back: false,
        };
        self.say(Sound::Trade);
        true
    }
    /// Show a trade the player could make.
    pub fn show_hint(&mut self) {
        if self.still() {
            self.hint = find_move(&self.cells);
            if let Some((a, _)) = self.hint {
                self.cursor = a;
            }
        }
    }

    // ---------------------------------------------------------------------------- the steps

    pub fn step(&mut self) {
        self.sparks.retain_mut(|s| {
            s.x += s.vx;
            s.y += s.vy;
            s.vy += 0.25;
            s.life = s.life.saturating_sub(1);
            s.life > 0
        });
        self.popups.retain_mut(|p| {
            p.y -= 0.6;
            p.life = p.life.saturating_sub(1);
            p.life > 0
        });
        self.banner = self.banner.saturating_sub(1);
        self.shuffled = self.shuffled.saturating_sub(1);
        if self.over {
            return;
        }
        if self.mode == Mode::Rush {
            self.time_left = self.time_left.saturating_sub(1);
            if self.time_left == 0 && self.phase == Phase::Still {
                self.end();
                return;
            }
        }
        match self.phase {
            Phase::Still => {}
            Phase::Swap { a, b, step, back } => {
                let step = step + 1;
                if step < SWAP_STEPS {
                    self.phase = Phase::Swap { a, b, step, back };
                    return;
                }
                if back {
                    self.phase = Phase::Still;
                    return;
                }
                self.swap_cells(a, b);
                if self.prism_trade(a, b) {
                    return;
                }
                self.moved = Some(b);
                if !self.mark() {
                    self.moved = Some(a);
                    self.swap_cells(a, b);
                    self.phase = Phase::Swap {
                        a,
                        b,
                        step: 0,
                        back: true,
                    };
                    self.say(Sound::Refused);
                } else {
                    self.chain = 0;
                    self.begin_clear();
                }
            }
            Phase::Clear { step } => {
                if step + 1 < CLEAR_STEPS {
                    self.phase = Phase::Clear { step: step + 1 };
                } else {
                    self.shatter();
                    self.phase = Phase::Fall;
                }
            }
            Phase::Fall => {
                let mut falling = false;
                for row in self.cells.iter_mut() {
                    for s in row.iter_mut().flatten() {
                        if s.lift > 0. {
                            s.speed = (s.speed + GRAVITY).min(MAX_FALL);
                            s.lift = (s.lift - s.speed).max(0.);
                            falling |= s.lift > 0.;
                            if s.lift == 0. {
                                s.speed = 0.;
                            }
                        }
                    }
                }
                if falling {
                    return;
                }
                self.moved = None;
                if self.mark() {
                    self.chain = self.chain.saturating_add(1);
                    self.begin_clear();
                } else {
                    self.settle();
                }
            }
        }
    }

    fn swap_cells(&mut self, a: (usize, usize), b: (usize, usize)) {
        let t = self.cells[a.0][a.1];
        self.cells[a.0][a.1] = self.cells[b.0][b.1];
        self.cells[b.0][b.1] = t;
    }

    /// A Prism traded: every shard of the other's kind shatters (two Prisms: the whole board).
    fn prism_trade(&mut self, a: (usize, usize), b: (usize, usize)) -> bool {
        let (sa, sb) = match (self.cells[a.0][a.1], self.cells[b.0][b.1]) {
            (Some(x), Some(y)) => (x, y),
            _ => return false,
        };
        let (prism, other) = match (sa.power == Power::Prism, sb.power == Power::Prism) {
            (true, true) => {
                self.doomed = [[true; SIZE]; SIZE];
                self.chain = 0;
                self.say(Sound::Prism);
                self.begin_clear();
                return true;
            }
            (true, false) => (a, sb),
            (false, true) => (b, sa),
            _ => return false,
        };
        self.doomed = [[false; SIZE]; SIZE];
        self.doomed[prism.0][prism.1] = true;
        for r in 0..SIZE {
            for c in 0..SIZE {
                if self.cells[r][c].is_some_and(|s| s.power != Power::Prism && s.kind == other.kind)
                {
                    self.doomed[r][c] = true;
                }
            }
        }
        self.chain = 0;
        self.say(Sound::Prism);
        self.begin_clear();
        true
    }

    /// Mark every line, and the powers it leaves; false when nothing lines up.
    fn mark(&mut self) -> bool {
        let lines = find_lines(&self.cells);
        if lines.is_empty() {
            return false;
        }
        self.doomed = [[false; SIZE]; SIZE];
        self.pending.clear();
        let mut count = [[0u8; SIZE]; SIZE];
        for line in &lines {
            for &(r, c) in &line.cells {
                self.doomed[r][c] = true;
                count[r][c] += 1;
            }
        }
        for line in &lines {
            let Some(first) = line.cells.first().and_then(|&(r, c)| self.cells[r][c]) else {
                continue;
            };
            // Where the power is left: the shard traded in, else a crossing, else the middle.
            let at = self
                .moved
                .filter(|m| line.cells.contains(m))
                .or_else(|| line.cells.iter().copied().find(|&(r, c)| count[r][c] > 1))
                .unwrap_or(line.cells[line.cells.len() / 2]);
            let crossing = line.cells.iter().any(|&(r, c)| count[r][c] > 1);
            let power = if line.cells.len() >= 5 {
                Power::Prism
            } else if line.cells.len() == 4 || crossing {
                Power::Flare
            } else {
                continue;
            };
            if self.pending.iter().any(|(p, _)| *p == at) {
                continue;
            }
            self.pending.push((
                at,
                Shard {
                    power,
                    ..Shard::new(first.kind)
                },
            ));
        }
        true
    }

    /// Spread Flares through the marked shards, count the points and start shattering.
    fn begin_clear(&mut self) {
        let mut burst = vec![];
        loop {
            let mut more = false;
            for r in 0..SIZE {
                for c in 0..SIZE {
                    let flare = self.doomed[r][c]
                        && self.cells[r][c].is_some_and(|s| s.power == Power::Flare)
                        && !burst.contains(&(r, c));
                    if !flare {
                        continue;
                    }
                    burst.push((r, c));
                    for rr in r.saturating_sub(1)..=(r + 1).min(SIZE - 1) {
                        for cc in c.saturating_sub(1)..=(c + 1).min(SIZE - 1) {
                            if !self.doomed[rr][cc] {
                                self.doomed[rr][cc] = true;
                                more = true;
                            }
                        }
                    }
                }
            }
            if !more {
                break;
            }
        }
        // A power about to be left keeps its place.
        for ((r, c), _) in &self.pending {
            self.doomed[*r][*c] = true;
        }
        let n = self.doomed.iter().flatten().filter(|d| **d).count() as u32;
        let points = n * 10 * (u32::from(self.chain) + 1) * (1 + (self.level - 1) / 3)
            + burst.len() as u32 * 50
            + self
                .pending
                .iter()
                .map(|(_, s)| if s.power == Power::Prism { 150 } else { 40 })
                .sum::<u32>();
        self.score += points;
        self.progress += points;
        self.shattered += n;
        self.best_chain = self.best_chain.max(self.chain + 1);
        // The points float up from the middle of what shattered.
        let (mut sx, mut sy) = (0, 0);
        for r in 0..SIZE {
            for c in 0..SIZE {
                if self.doomed[r][c] {
                    sx += c as i32;
                    sy += r as i32;
                }
            }
        }
        let n = n.max(1) as i32;
        self.popups.push(Popup {
            x: (sx * CELL / n + CELL / 2) as f32,
            y: (sy * CELL / n + CELL / 2) as f32,
            points,
            life: 28,
        });
        if !burst.is_empty() {
            self.say(Sound::Flare);
        }
        self.say(Sound::Shatter(self.chain));
        self.phase = Phase::Clear { step: 0 };
    }

    fn shatter(&mut self) {
        for r in 0..SIZE {
            for c in 0..SIZE {
                if !self.doomed[r][c] {
                    continue;
                }
                if let Some(s) = self.cells[r][c].take() {
                    let kind = if s.power == Power::Prism { 7 } else { s.kind };
                    for i in 0..3 {
                        let a = self.rng.unit() * std::f32::consts::TAU;
                        let v = 1.0 + self.rng.unit() * 1.6;
                        self.sparks.push(Spark {
                            x: (c as i32 * CELL + CELL / 2) as f32,
                            y: (r as i32 * CELL + CELL / 2) as f32,
                            vx: a.cos() * v,
                            vy: a.sin() * v - 1.2,
                            kind,
                            life: 12 + i * 3,
                        });
                    }
                }
            }
        }
        self.sparks.truncate(160);
        for (at, s) in std::mem::take(&mut self.pending) {
            self.cells[at.0][at.1] = Some(s);
        }
        self.doomed = [[false; SIZE]; SIZE];
        // Gravity: each column closes up and is topped up from above.
        for c in 0..SIZE {
            let mut write = SIZE;
            for r in (0..SIZE).rev() {
                if let Some(mut s) = self.cells[r][c].take() {
                    write -= 1;
                    s.lift += ((write - r) as i32 * CELL) as f32;
                    self.cells[write][c] = Some(s);
                }
            }
            let fresh = write;
            for r in 0..fresh {
                let kind = self.rng.below(u32::from(KINDS)) as u8;
                self.cells[r][c] = Some(Shard {
                    lift: (fresh as i32 * CELL + 4) as f32,
                    ..Shard::new(kind)
                });
            }
        }
        // A level reached: the board is dealt again for the next.
        if self.mode == Mode::Journey && self.progress >= goal(self.level) {
            self.progress -= goal(self.level);
            self.level += 1;
            self.banner = 45;
            self.level_up = true;
            self.say(Sound::Level);
        }
    }

    /// The cascade is over: a level change or a stuck board deals again, else back to the player.
    fn settle(&mut self) {
        self.chain = 0;
        if std::mem::take(&mut self.level_up) {
            // Fresh level, fresh board.
            self.deal();
            return;
        }
        if find_move(&self.cells).is_none() {
            match self.mode {
                Mode::Rush => {
                    self.shuffled = 40;
                    self.deal();
                    return;
                }
                Mode::Journey => {
                    self.end();
                    return;
                }
            }
        }
        self.phase = Phase::Still;
        if self.mode == Mode::Rush && self.time_left == 0 {
            self.end();
        }
    }

    fn end(&mut self) {
        self.over = true;
        self.picked = None;
        self.hint = None;
        self.phase = Phase::Still;
        self.say(Sound::Over);
    }

    /// Seconds left of a Rush, rounded up.
    pub fn seconds_left(&self) -> u32 {
        self.time_left.div_ceil(RATE)
    }

    /// Where a shard is drawn, in field pixels from the board's corner, during a trade.
    pub fn offset(&self, r: usize, c: usize) -> (i32, i32) {
        let lift = self.cells[r][c].map_or(0., |s| s.lift) as i32;
        if let Phase::Swap { a, b, step, back } = self.phase {
            let t = i32::from(step) * CELL / i32::from(SWAP_STEPS);
            let t = if back { CELL - t } else { t };
            let toward = |from: (usize, usize), to: (usize, usize)| {
                (
                    (to.1 as i32 - from.1 as i32) * t,
                    (to.0 as i32 - from.0 as i32) * t,
                )
            };
            if (r, c) == a {
                return toward(a, b);
            }
            if (r, c) == b {
                return toward(b, a);
            }
        }
        (0, -lift)
    }
}

/// A run of three or more of a kind in a row or a column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub cells: Vec<(usize, usize)>,
}

pub fn find_lines(cells: &Grid) -> Vec<Line> {
    let mut out = vec![];
    for horizontal in [true, false] {
        for a in 0..SIZE {
            let mut b = 0;
            while b < SIZE {
                let at = |i: usize| if horizontal { (a, i) } else { (i, a) };
                let first = at(b);
                let Some(s) = cells[first.0][first.1] else {
                    b += 1;
                    continue;
                };
                let mut end = b + 1;
                while end < SIZE {
                    let (r, c) = at(end);
                    if cells[r][c].is_some_and(|o| o.matches(&s)) {
                        end += 1;
                    } else {
                        break;
                    }
                }
                if end - b >= 3 && s.power != Power::Prism {
                    out.push(Line {
                        cells: (b..end).map(at).collect(),
                    });
                }
                b = end;
            }
        }
    }
    out
}

/// A trade that lines something up (or uses a Prism), if there is one.
pub fn find_move(cells: &Grid) -> Option<((usize, usize), (usize, usize))> {
    let mut g = *cells;
    for r in 0..SIZE {
        for c in 0..SIZE {
            for dir in [0u8, 1] {
                let Some((r2, c2)) = neighbour((r, c), dir) else {
                    continue;
                };
                let (Some(x), Some(y)) = (g[r][c], g[r2][c2]) else {
                    continue;
                };
                if x.power == Power::Prism || y.power == Power::Prism {
                    return Some(((r, c), (r2, c2)));
                }
                g[r][c] = Some(y);
                g[r2][c2] = Some(x);
                let lined = !find_lines(&g).is_empty();
                g[r][c] = Some(x);
                g[r2][c2] = Some(y);
                if lined {
                    return Some(((r, c), (r2, c2)));
                }
            }
        }
    }
    None
}
