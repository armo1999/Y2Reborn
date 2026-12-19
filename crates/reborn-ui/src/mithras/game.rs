//! Tears of Mithras' battle: the field, the Persian units on it, the Greeks on the road, and the
//! fire of the temple they march on. Pure state stepped 30 times a second (`Battle::step`).
use super::levels::{self, Spawn, COLS, LEVELS, ROWS};
use std::collections::VecDeque;

/// A tile's side in picture pixels.
pub const TILE: i32 = 16;
/// Steps a second.
pub const RATE: u32 = 30;
/// The temple's fire at the start: a Greek that reaches it puts out one ember or more.
pub const EMBERS: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    Grass,
    Sand,
    Road,
    Bridge,
    Water,
    Cliff,
    Cypress,
    Olive,
    Column,
    Temple,
}
impl Ground {
    fn of(c: char) -> Self {
        match c {
            ':' => Self::Sand,
            '#' | 'S' => Self::Road,
            '=' => Self::Bridge,
            '~' => Self::Water,
            '^' => Self::Cliff,
            'T' => Self::Cypress,
            'o' => Self::Olive,
            'I' => Self::Column,
            'A' => Self::Temple,
            _ => Self::Grass,
        }
    }
    pub fn buildable(self) -> bool {
        matches!(self, Self::Grass | Self::Sand)
    }
    pub fn road(self) -> bool {
        matches!(self, Self::Road | Self::Bridge)
    }
}

pub struct Field {
    pub ground: [[Ground; COLS]; ROWS],
    /// The road's corners in picture pixels, from off the edge to the temple's door.
    pub path: Vec<(f32, f32)>,
    pub length: f32,
    /// The temple's top-left tile.
    pub temple: (usize, usize),
}

impl Field {
    /// Read a level's field; None when its road does not lead from `S` to the temple alone.
    pub fn parse(rows: &[&str; ROWS]) -> Option<Self> {
        let mut ground = [[Ground::Grass; COLS]; ROWS];
        let mut start = None;
        let mut temple = None;
        for (y, row) in rows.iter().enumerate() {
            if row.chars().count() != COLS {
                return None;
            }
            for (x, c) in row.chars().enumerate() {
                ground[y][x] = Ground::of(c);
                if c == 'S' {
                    start = Some((x, y));
                }
                if c == 'A' && temple.is_none() {
                    temple = Some((x, y));
                }
            }
        }
        let (start, temple) = (start?, temple?);
        let at = |x: i32, y: i32| (0..COLS as i32).contains(&x) && (0..ROWS as i32).contains(&y);
        let mut tiles = vec![start];
        let mut here = start;
        loop {
            let (x, y) = (here.0 as i32, here.1 as i32);
            let steps = [(1, 0), (-1, 0), (0, 1), (0, -1)];
            let by_temple = steps.iter().find(|(dx, dy)| {
                at(x + dx, y + dy) && ground[(y + dy) as usize][(x + dx) as usize] == Ground::Temple
            });
            if let Some((dx, dy)) = by_temple {
                tiles.push(((x + dx) as usize, (y + dy) as usize));
                break;
            }
            let next: Vec<_> = steps
                .iter()
                .map(|(dx, dy)| (x + dx, y + dy))
                .filter(|&(nx, ny)| {
                    at(nx, ny)
                        && ground[ny as usize][nx as usize].road()
                        && !tiles.contains(&(nx as usize, ny as usize))
                })
                .collect();
            if next.len() != 1 {
                return None;
            }
            here = (next[0].0 as usize, next[0].1 as usize);
            tiles.push(here);
        }
        let centre = |(x, y): (usize, usize)| {
            (
                x as f32 * TILE as f32 + TILE as f32 / 2.,
                y as f32 * TILE as f32 + TILE as f32 / 2.,
            )
        };
        // Off the field's edge beside the start, then each corner, then the temple's middle.
        let first = centre(start);
        let off = match start {
            (0, _) => (first.0 - TILE as f32 * 1.5, first.1),
            (x, _) if x == COLS - 1 => (first.0 + TILE as f32 * 1.5, first.1),
            (_, 0) => (first.0, first.1 - TILE as f32 * 1.5),
            _ => (first.0, first.1 + TILE as f32 * 1.5),
        };
        let mut path = vec![off, first];
        for w in tiles.windows(3) {
            let turn = (w[1].0 as i32 - w[0].0 as i32, w[1].1 as i32 - w[0].1 as i32)
                != (w[2].0 as i32 - w[1].0 as i32, w[2].1 as i32 - w[1].1 as i32);
            if turn {
                path.push(centre(w[1]));
            }
        }
        let door = centre(*tiles.last()?);
        let (tx, ty) = (
            temple.0 as f32 * TILE as f32 + TILE as f32,
            temple.1 as f32 * TILE as f32 + TILE as f32,
        );
        path.push(door);
        path.push(((door.0 + tx) / 2., (door.1 + ty) / 2.));
        let length = path
            .windows(2)
            .map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt())
            .sum();
        Some(Self {
            ground,
            path,
            length,
            temple,
        })
    }
    /// The point `d` pixels along the road, and whether the road heads left there.
    pub fn point(&self, d: f32) -> (f32, f32, bool) {
        let mut left = d.max(0.);
        for w in self.path.windows(2) {
            let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let len = (dx * dx + dy * dy).sqrt();
            if left <= len || std::ptr::eq(w, self.path.windows(2).last().unwrap_or(w)) {
                let t = if len > 0. { (left / len).min(1.) } else { 0. };
                return (w[0].0 + dx * t, w[0].1 + dy * t, dx < 0.);
            }
            left -= len;
        }
        let (x, y) = self.path.last().copied().unwrap_or_default();
        (x, y, false)
    }
}

// ------------------------------------------------------------------------------------------ units

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitKind {
    Archer,
    Immortal,
    Chariot,
    Magus,
}
pub const UNITS: [UnitKind; 4] = [
    UnitKind::Archer,
    UnitKind::Immortal,
    UnitKind::Chariot,
    UnitKind::Magus,
];

/// A unit's numbers at one rank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub damage: f32,
    /// Reach in picture pixels from the tile's middle.
    pub range: f32,
    /// Steps between blows.
    pub cooldown: u16,
}

impl UnitKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Archer => "Archers",
            Self::Immortal => "Immortals",
            Self::Chariot => "Scythed Chariot",
            Self::Magus => "Magus of Fire",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Self::Archer => "Quick arrows at long range",
            Self::Immortal => "Heavy spears, close in",
            Self::Chariot => "Blades strike all nearby",
            Self::Magus => "Fire that burns through bronze",
        }
    }
    /// The price to place one.
    pub fn cost(self) -> u32 {
        match self {
            Self::Archer => 40,
            Self::Immortal => 60,
            Self::Chariot => 90,
            Self::Magus => 120,
        }
    }
    /// The price to raise one from `rank` to the next.
    pub fn upgrade(self, rank: u8) -> Option<u32> {
        let base = self.cost();
        match rank {
            0 => Some(base * 9 / 8 + 5),
            1 => Some(base * 7 / 4),
            _ => None,
        }
    }
    pub fn stats(self, rank: u8) -> Stats {
        let r = usize::from(rank.min(2));
        let (damage, range, cooldown) = match self {
            Self::Archer => ([4., 7., 11.], [46., 52., 58.], [17, 15, 13]),
            Self::Immortal => ([11., 18., 28.], [26., 28., 31.], [22, 20, 18]),
            Self::Chariot => ([6., 10., 16.], [24., 27., 30.], [30, 27, 24]),
            Self::Magus => ([9., 14., 21.], [40., 45., 50.], [40, 36, 32]),
        };
        Stats {
            damage: damage[r],
            range: range[r],
            cooldown: cooldown[r],
        }
    }
}

pub struct Unit {
    pub kind: UnitKind,
    pub rank: u8,
    pub col: usize,
    pub row: usize,
    pub wait: u16,
    pub facing_left: bool,
    /// Steps left of the blow being drawn.
    pub striking: u8,
    /// Darics spent on it, for a sale.
    pub spent: u32,
}
impl Unit {
    pub fn centre(&self) -> (f32, f32) {
        (
            self.col as f32 * TILE as f32 + 8.,
            self.row as f32 * TILE as f32 + 8.,
        )
    }
    pub fn refund(&self) -> u32 {
        self.spent * 3 / 5
    }
}

// ------------------------------------------------------------------------------------------ foes

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoeKind {
    Peltast,
    Hoplite,
    Rider,
    Phalanx,
    Spartan,
}
impl FoeKind {
    /// (health, pixels a step, bronze taken off each blow, darics, embers put out)
    fn base(self) -> (f32, f32, f32, u32, u32) {
        match self {
            Self::Peltast => (16., 0.62, 0., 4, 1),
            Self::Hoplite => (34., 0.42, 2., 6, 1),
            Self::Rider => (26., 0.95, 1., 7, 1),
            Self::Phalanx => (110., 0.27, 5., 14, 2),
            Self::Spartan => (190., 0.32, 3., 45, 3),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Peltast => "Peltasts",
            Self::Hoplite => "Hoplites",
            Self::Rider => "Horsemen",
            Self::Phalanx => "Phalanx",
            Self::Spartan => "Spartan champion",
        }
    }
}

pub struct Foe {
    pub id: u32,
    pub kind: FoeKind,
    pub health: f32,
    pub full: f32,
    pub speed: f32,
    pub armour: f32,
    /// Pixels along the road.
    pub along: f32,
    pub x: f32,
    pub y: f32,
    pub facing_left: bool,
    pub burning: u16,
    pub burn: f32,
    pub stunned: u16,
    /// Steps since a blow landed, to flash white.
    pub hurt: u8,
}

// ----------------------------------------------------------------------------------- the battle

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotKind {
    Arrow,
    Fire,
}
pub struct Shot {
    pub kind: ShotKind,
    pub x: f32,
    pub y: f32,
    pub target: u32,
    pub damage: f32,
    pub rank: u8,
    /// Where it was aimed last, should the target fall first.
    pub aim: (f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SparkKind {
    Hit,
    Flame,
    Slash,
    Coin(u32),
    Smoke,
    Sun,
    Ember,
}
pub struct Spark {
    pub kind: SparkKind,
    pub x: f32,
    pub y: f32,
    pub age: u16,
}
impl Spark {
    pub fn life(&self) -> u16 {
        match self.kind {
            SparkKind::Hit | SparkKind::Slash => 8,
            SparkKind::Flame => 14,
            SparkKind::Coin(_) => 26,
            SparkKind::Smoke => 18,
            SparkKind::Sun => 36,
            SparkKind::Ember => 40,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Won,
    Lost,
}

/// The sun's light: full after about three waves, sooner with kills.
pub const SUN_FULL: u32 = 100;
pub const SUN_RADIUS: f32 = 38.;

pub struct Battle {
    pub level: usize,
    pub field: Field,
    pub units: Vec<Unit>,
    pub foes: Vec<Foe>,
    pub shots: Vec<Shot>,
    pub sparks: Vec<Spark>,
    pub darics: u32,
    pub embers: u32,
    /// Waves sent so far.
    pub wave: usize,
    pub waves: usize,
    coming: VecDeque<Spawn>,
    until_next: u16,
    pub sun: u32,
    pub cursor: (usize, usize),
    pub fast: bool,
    pub steps: u64,
    pub score: u32,
    pub outcome: Option<Outcome>,
    /// The last wave whose bonus was paid.
    paid_wave: usize,
    next_id: u32,
    seed: u64,
}

impl Battle {
    pub fn new(level: usize) -> Self {
        let level = level.min(LEVELS.len() - 1);
        let spec = &LEVELS[level];
        let field = Field::parse(&spec.field).expect("every level's road leads to its temple");
        let mut b = Self {
            level,
            field,
            units: vec![],
            foes: vec![],
            shots: vec![],
            sparks: vec![],
            darics: spec.darics,
            embers: EMBERS,
            wave: 0,
            waves: spec.waves,
            coming: VecDeque::new(),
            until_next: 0,
            sun: 0,
            cursor: (0, 0),
            fast: false,
            steps: 0,
            score: 0,
            outcome: None,
            paid_wave: 0,
            next_id: 1,
            seed: 0x2545_F491_4F6C_DD1D ^ level as u64,
        };
        b.cursor = b
            .spots()
            .get(b.spots().len() / 2)
            .copied()
            .unwrap_or((0, 0));
        b
    }
    fn random(&mut self) -> u32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed = x;
        (x >> 32) as u32
    }
    /// Every tile a unit can stand on, in reading order.
    pub fn spots(&self) -> Vec<(usize, usize)> {
        (0..ROWS)
            .flat_map(|y| (0..COLS).map(move |x| (x, y)))
            .filter(|&(x, y)| self.field.ground[y][x].buildable())
            .collect()
    }
    pub fn unit_at(&self, (col, row): (usize, usize)) -> Option<usize> {
        self.units.iter().position(|u| u.col == col && u.row == row)
    }
    /// The wheel: the next (or previous) tile a unit can stand on.
    pub fn move_cursor(&mut self, by: i32) {
        let spots = self.spots();
        if spots.is_empty() {
            return;
        }
        let here = spots.iter().position(|&s| s == self.cursor).unwrap_or(0) as i32;
        let n = spots.len() as i32;
        self.cursor = spots[(here + by).rem_euclid(n) as usize];
    }
    /// Previous / Next: the nearest standing tile a row up or down.
    pub fn move_row(&mut self, down: bool) {
        let (cx, cy) = (self.cursor.0 as i32, self.cursor.1 as i32);
        let mut best: Option<((usize, usize), i32)> = None;
        for (x, y) in self.spots() {
            let dy = y as i32 - cy;
            if (down && dy <= 0) || (!down && dy >= 0) {
                continue;
            }
            let cost = dy.abs() * 100 + (x as i32 - cx).abs();
            if best.is_none_or(|(_, c)| cost < c) {
                best = Some(((x, y), cost));
            }
        }
        if let Some((spot, _)) = best {
            self.cursor = spot;
        }
    }
    pub fn can_build(&self, kind: UnitKind) -> bool {
        self.field.ground[self.cursor.1][self.cursor.0].buildable()
            && self.unit_at(self.cursor).is_none()
            && self.darics >= kind.cost()
    }
    pub fn build(&mut self, kind: UnitKind) -> bool {
        if !self.can_build(kind) {
            return false;
        }
        self.darics -= kind.cost();
        self.units.push(Unit {
            kind,
            rank: 0,
            col: self.cursor.0,
            row: self.cursor.1,
            wait: 0,
            facing_left: self.cursor.0 > COLS / 2,
            striking: 0,
            spent: kind.cost(),
        });
        let (x, y) = self.units[self.units.len() - 1].centre();
        self.spark(SparkKind::Smoke, x, y + 4.);
        true
    }
    pub fn upgrade(&mut self, i: usize) -> bool {
        let Some(u) = self.units.get_mut(i) else {
            return false;
        };
        match u.kind.upgrade(u.rank) {
            Some(price) if self.darics >= price => {
                self.darics -= price;
                u.rank += 1;
                u.spent += price;
                let (x, y) = u.centre();
                self.spark(SparkKind::Sun, x, y);
                true
            }
            _ => false,
        }
    }
    pub fn sell(&mut self, i: usize) {
        if i < self.units.len() {
            let u = self.units.remove(i);
            self.darics += u.refund();
            let (x, y) = u.centre();
            self.spark(SparkKind::Smoke, x, y + 4.);
            self.spark(SparkKind::Coin(u.refund()), x, y - 6.);
        }
    }
    /// A wave is on the road or still marching out.
    pub fn fighting(&self) -> bool {
        !self.coming.is_empty() || !self.foes.is_empty()
    }
    /// Send the next wave; false while one is on the road or none are left.
    pub fn send_wave(&mut self) -> bool {
        if self.fighting() || self.wave >= self.waves || self.outcome.is_some() {
            return false;
        }
        self.coming = levels::wave(self.level, self.wave).into();
        self.until_next = 0;
        self.wave += 1;
        true
    }
    pub fn sun_ready(&self) -> bool {
        self.sun >= SUN_FULL
    }
    /// The rays of Mithras: a burst of sunlight on the cursor that burns and halts every Greek in
    /// reach.
    pub fn call_sun(&mut self) -> bool {
        if !self.sun_ready() || self.outcome.is_some() {
            return false;
        }
        self.sun = 0;
        let (cx, cy) = (
            self.cursor.0 as f32 * TILE as f32 + 8.,
            self.cursor.1 as f32 * TILE as f32 + 8.,
        );
        let damage = 70. + 30. * self.level as f32 + 6. * self.wave as f32;
        for f in &mut self.foes {
            if (f.x - cx).powi(2) + (f.y - cy).powi(2) <= SUN_RADIUS * SUN_RADIUS {
                f.health -= damage;
                f.stunned = 60;
                f.hurt = 6;
            }
        }
        self.spark(SparkKind::Sun, cx, cy);
        self.reap();
        true
    }
    fn spark(&mut self, kind: SparkKind, x: f32, y: f32) {
        if self.sparks.len() < 96 {
            self.sparks.push(Spark { kind, x, y, age: 0 });
        }
    }
    fn spawn(&mut self, kind: FoeKind) {
        let (health, speed, armour, _, _) = kind.base();
        let scale = 1. + 0.12 * self.wave.saturating_sub(1) as f32 + 0.18 * self.level as f32;
        let (x, y, left) = self.field.point(0.);
        let jitter = (self.random() % 7) as f32 * 0.01;
        self.foes.push(Foe {
            id: self.next_id,
            kind,
            health: health * scale,
            full: health * scale,
            speed: speed * (0.97 + jitter),
            armour,
            along: 0.,
            x,
            y,
            facing_left: left,
            burning: 0,
            burn: 0.,
            stunned: 0,
            hurt: 0,
        });
        self.next_id += 1;
    }
    /// One step of the battle (twice when fast).
    pub fn step(&mut self) {
        for _ in 0..if self.fast { 2 } else { 1 } {
            if self.outcome.is_none() {
                self.step_once();
            }
        }
    }
    fn step_once(&mut self) {
        self.steps += 1;
        // Greeks march out.
        if let Some(next) = self.coming.front().copied() {
            if self.until_next == 0 {
                self.until_next = next.wait;
            }
            self.until_next -= 1;
            if self.until_next == 0 {
                self.coming.pop_front();
                self.spawn(next.kind);
            }
        }
        self.march();
        self.fight();
        self.fly();
        self.reap();
        for s in &mut self.sparks {
            s.age += 1;
        }
        self.sparks.retain(|s| s.age < s.life());
        if self.embers == 0 {
            self.outcome = Some(Outcome::Lost);
        } else if !self.fighting() && self.wave > 0 {
            if self.wave >= self.waves {
                self.score += self.embers * 150 + self.darics;
                self.outcome = Some(Outcome::Won);
            } else if self.paid_wave != self.wave {
                self.wave_cleared();
            }
        }
    }
    fn wave_cleared(&mut self) {
        let bonus = 12 + 3 * self.wave as u32;
        self.darics += bonus;
        self.score += 100 * self.wave as u32;
        self.sun = (self.sun + 34).min(SUN_FULL);
        self.paid_wave = self.wave;
        let (x, y) = (
            self.field.temple.0 as f32 * TILE as f32 + 16.,
            self.field.temple.1 as f32 * TILE as f32 + 4.,
        );
        self.spark(SparkKind::Coin(bonus), x, y);
    }
    fn march(&mut self) {
        let end = self.field.length;
        let mut reached = 0;
        for f in &mut self.foes {
            if f.burning > 0 {
                f.burning -= 1;
                if f.burning % 10 == 0 {
                    f.health -= f.burn;
                    f.hurt = 3;
                }
            }
            f.hurt = f.hurt.saturating_sub(1);
            if f.stunned > 0 {
                f.stunned -= 1;
                continue;
            }
            f.along += f.speed;
            let (x, y, left) = self.field.point(f.along);
            (f.x, f.y, f.facing_left) = (x, y, left);
            if f.along >= end {
                reached += f.kind.base().4;
                f.health = f32::NAN;
            }
        }
        if reached > 0 {
            self.embers = self.embers.saturating_sub(reached);
            let (x, y) = (
                self.field.temple.0 as f32 * TILE as f32 + 16.,
                self.field.temple.1 as f32 * TILE as f32 + 8.,
            );
            self.spark(SparkKind::Ember, x, y);
        }
        self.foes.retain(|f| !f.health.is_nan());
    }
    /// The Greek in reach furthest along the road.
    fn target(&self, x: f32, y: f32, range: f32) -> Option<usize> {
        let mut best: Option<usize> = None;
        for (i, f) in self.foes.iter().enumerate() {
            let near = (f.x - x).powi(2) + (f.y - y).powi(2) <= range * range;
            if near && best.is_none_or(|b| f.along > self.foes[b].along) {
                best = Some(i);
            }
        }
        best
    }
    fn fight(&mut self) {
        for i in 0..self.units.len() {
            let (kind, rank, (x, y)) = {
                let u = &mut self.units[i];
                u.striking = u.striking.saturating_sub(1);
                if u.wait > 0 {
                    u.wait -= 1;
                    continue;
                }
                (u.kind, u.rank, u.centre())
            };
            let stats = kind.stats(rank);
            let Some(t) = self.target(x, y, stats.range) else {
                continue;
            };
            let (tx, ty, id) = (self.foes[t].x, self.foes[t].y, self.foes[t].id);
            {
                let u = &mut self.units[i];
                u.wait = stats.cooldown;
                u.striking = 6;
                u.facing_left = tx < x;
            }
            match kind {
                UnitKind::Archer => self.shots.push(Shot {
                    kind: ShotKind::Arrow,
                    x,
                    y: y - 3.,
                    target: id,
                    damage: stats.damage,
                    rank,
                    aim: (tx, ty),
                }),
                UnitKind::Magus => self.shots.push(Shot {
                    kind: ShotKind::Fire,
                    x: x + if tx < x { -5. } else { 5. },
                    y: y - 2.,
                    target: id,
                    damage: stats.damage,
                    rank,
                    aim: (tx, ty),
                }),
                UnitKind::Immortal => {
                    hit(&mut self.foes[t], stats.damage, false);
                    self.spark(SparkKind::Hit, tx, ty - 2.);
                }
                UnitKind::Chariot => {
                    let r2 = stats.range * stats.range;
                    for f in &mut self.foes {
                        if (f.x - x).powi(2) + (f.y - y).powi(2) <= r2 {
                            hit(f, stats.damage, false);
                        }
                    }
                    self.spark(SparkKind::Slash, x, y);
                }
            }
        }
    }
    fn fly(&mut self) {
        let mut landed = vec![];
        for (i, s) in self.shots.iter_mut().enumerate() {
            if let Some(f) = self.foes.iter().find(|f| f.id == s.target) {
                s.aim = (f.x, f.y - 3.);
            }
            let speed = match s.kind {
                ShotKind::Arrow => 4.5,
                ShotKind::Fire => 3.,
            };
            let (dx, dy) = (s.aim.0 - s.x, s.aim.1 - s.y);
            let d = (dx * dx + dy * dy).sqrt();
            if d <= speed {
                landed.push(i);
            } else {
                s.x += dx / d * speed;
                s.y += dy / d * speed;
            }
        }
        for &i in landed.iter().rev() {
            let s = self.shots.remove(i);
            match s.kind {
                ShotKind::Arrow => {
                    if let Some(f) = self.foes.iter_mut().find(|f| f.id == s.target) {
                        hit(f, s.damage, false);
                        self.spark(SparkKind::Hit, s.aim.0, s.aim.1);
                    }
                }
                ShotKind::Fire => {
                    let splash = 15. + 2. * f32::from(s.rank);
                    for f in &mut self.foes {
                        let d2 = (f.x - s.aim.0).powi(2) + (f.y - s.aim.1).powi(2);
                        if d2 <= splash * splash {
                            hit(
                                f,
                                if f.id == s.target {
                                    s.damage
                                } else {
                                    s.damage / 2.
                                },
                                true,
                            );
                            f.burning = 60;
                            f.burn = 1. + f32::from(s.rank);
                        }
                    }
                    self.spark(SparkKind::Flame, s.aim.0, s.aim.1);
                }
            }
        }
    }
    /// Take the fallen off the road and pay for them.
    fn reap(&mut self) {
        let fallen: Vec<(FoeKind, f32, f32)> = self
            .foes
            .iter()
            .filter(|f| f.health <= 0.)
            .map(|f| (f.kind, f.x, f.y))
            .collect();
        self.foes.retain(|f| f.health > 0.);
        for (kind, x, y) in fallen {
            let bounty = kind.base().3;
            self.darics += bounty;
            self.score += bounty * 10;
            self.sun = (self.sun + 1).min(SUN_FULL);
            self.spark(SparkKind::Smoke, x, y);
            self.spark(SparkKind::Coin(bounty), x, y - 8.);
        }
    }
    /// One to three: the fire nearly whole earns three.
    pub fn stars(&self) -> u8 {
        match self.embers {
            e if e >= EMBERS - 2 => 3,
            e if e >= EMBERS / 2 => 2,
            _ => 1,
        }
    }
}

fn hit(f: &mut Foe, damage: f32, fire: bool) {
    let taken = if fire {
        damage
    } else {
        (damage - f.armour).max(damage * 0.25).max(1.)
    };
    f.health -= taken;
    f.hurt = 4;
}
