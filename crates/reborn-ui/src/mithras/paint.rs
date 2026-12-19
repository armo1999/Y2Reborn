//! Tears of Mithras' picture: a 240 x 160 pixel field painted in software, then doubled to the
//! 480 x 320 picture the screen shows under the bar.
use super::art::{self, Sprite};
use super::game::{Battle, FoeKind, Ground, ShotKind, SparkKind, UnitKind, SUN_RADIUS, TILE};
use super::levels::{Look, COLS, LEVELS, ROWS};

pub const W: usize = 240;
pub const H: usize = 160;
/// The doubled picture.
pub const OUT_W: usize = W * 2;
pub const OUT_H: usize = H * 2;

// ------------------------------------------------------------------------------------- colour

fn rgb(c: u32) -> (i32, i32, i32) {
    (
        (c >> 16 & 0xFF) as i32,
        (c >> 8 & 0xFF) as i32,
        (c & 0xFF) as i32,
    )
}
fn pack(r: i32, g: i32, b: i32) -> u32 {
    (r.clamp(0, 255) as u32) << 16 | (g.clamp(0, 255) as u32) << 8 | b.clamp(0, 255) as u32
}
/// `a` over `b` by `t` of 256.
fn mix(a: u32, b: u32, t: i32) -> u32 {
    let ((ar, ag, ab), (br, bg, bb)) = (rgb(a), rgb(b));
    pack(
        br + (ar - br) * t / 256,
        bg + (ag - bg) * t / 256,
        bb + (ab - bb) * t / 256,
    )
}
fn shade(c: u32, by: i32) -> u32 {
    let (r, g, b) = rgb(c);
    pack(r + by, g + by, b + by)
}
fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x27D4_EB2D) ^ (y as u32).wrapping_mul(0x1656_67B1) ^ seed;
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h
}

// ------------------------------------------------------------------------------------- canvas

pub struct Pixels {
    pub px: Vec<u32>,
}
impl Default for Pixels {
    fn default() -> Self {
        Self { px: vec![0; W * H] }
    }
}
impl Pixels {
    #[inline]
    pub fn set(&mut self, x: i32, y: i32, c: u32) {
        if (0..W as i32).contains(&x) && (0..H as i32).contains(&y) {
            self.px[y as usize * W + x as usize] = c;
        }
    }
    #[inline]
    pub fn get(&self, x: i32, y: i32) -> u32 {
        if (0..W as i32).contains(&x) && (0..H as i32).contains(&y) {
            self.px[y as usize * W + x as usize]
        } else {
            0
        }
    }
    pub fn blend(&mut self, x: i32, y: i32, c: u32, t: i32) {
        let under = self.get(x, y);
        self.set(x, y, mix(c, under, t));
    }
    fn add(&mut self, x: i32, y: i32, c: u32, t: i32) {
        let ((r, g, b), (ur, ug, ub)) = (rgb(c), rgb(self.get(x, y)));
        self.set(
            x,
            y,
            pack(ur + r * t / 256, ug + g * t / 256, ub + b * t / 256),
        );
    }
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.set(xx, yy, c);
            }
        }
    }
    /// A sprite with its top-left at (x, y), mirrored about its own middle when `flip`.
    pub fn sprite(&mut self, s: &Sprite, x: i32, y: i32, flip: bool, tint: Option<(u32, i32)>) {
        for sy in 0..s.h {
            for sx in 0..s.w {
                let Some(c) = s.px[sy * s.w + sx] else {
                    continue;
                };
                let dx = if flip { s.w - 1 - sx } else { sx };
                let c = tint.map_or(c, |(t, a)| mix(t, c, a));
                self.set(x + dx as i32, y + sy as i32, c);
            }
        }
    }
    /// A sprite seen through: `t` of 256.
    fn ghost(&mut self, s: &Sprite, x: i32, y: i32, t: i32) {
        for sy in 0..s.h {
            for sx in 0..s.w {
                if let Some(c) = s.px[sy * s.w + sx] {
                    self.blend(x + sx as i32, y + sy as i32, c, t);
                }
            }
        }
    }
    /// A soft oval shadow on the ground.
    fn shadow(&mut self, cx: i32, cy: i32, rx: i32) {
        for dy in -2..=2 {
            for dx in -rx..=rx {
                let e = dx * dx * 4 / (rx * rx).max(1) + dy * dy;
                if e <= 4 {
                    self.blend(cx + dx, cy + dy, 0x101808, 90);
                }
            }
        }
    }
    fn disc(&mut self, cx: f32, cy: f32, r: f32, c: u32, t: i32) {
        let ri = r.ceil() as i32 + 1;
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                let d = ((dx * dx + dy * dy) as f32).sqrt();
                if d <= r {
                    self.blend(cx as i32 + dx, cy as i32 + dy, c, t);
                }
            }
        }
    }
    fn ring(&mut self, cx: f32, cy: f32, r: f32, c: u32, t: i32, dotted: Option<u32>) {
        let n = (r * 6.).max(12.) as u32;
        for i in 0..n {
            if let Some(phase) = dotted {
                if (i + phase) % 4 >= 2 {
                    continue;
                }
            }
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            self.blend(
                (cx + a.cos() * r).round() as i32,
                (cy + a.sin() * r).round() as i32,
                c,
                t,
            );
        }
    }
    fn number(&mut self, digits: &[Sprite; 10], n: u32, x: i32, y: i32) {
        let text = format!("+{n}");
        let mut at = x - (text.len() as i32 * 4) / 2;
        for ch in text.chars() {
            if ch == '+' {
                for (dx, dy) in [(1, 1), (0, 2), (1, 2), (2, 2), (1, 3)] {
                    self.set(at + dx, y + dy, 0xFFF2A0);
                }
            } else if let Some(d) = ch.to_digit(10) {
                // A dark rim, then the digit.
                let s = &digits[d as usize];
                for sy in 0..s.h {
                    for sx in 0..s.w {
                        if s.px[sy * s.w + sx].is_some() {
                            for (ox, oy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                                let (px, py) = (at + sx as i32 + ox, y + sy as i32 + oy);
                                if self.get(px, py) != 0xFFF2A0 {
                                    self.set(px, py, 0x3A2010);
                                }
                            }
                        }
                    }
                }
                self.sprite(s, at, y, false, None);
            }
            at += 4;
        }
    }
    /// The picture doubled into RGBA, as the screen takes it.
    pub fn doubled(&self, out: &mut Vec<u8>) {
        out.resize(OUT_W * OUT_H * 4, 255);
        for y in 0..H {
            let row = &self.px[y * W..(y + 1) * W];
            let top = y * 2 * OUT_W * 4;
            for (x, &c) in row.iter().enumerate() {
                let (r, g, b) = ((c >> 16) as u8, (c >> 8) as u8, c as u8);
                let at = top + x * 8;
                out[at..at + 8].copy_from_slice(&[r, g, b, 255, r, g, b, 255]);
            }
            let (first, second) = out[top..top + OUT_W * 8].split_at_mut(OUT_W * 4);
            second.copy_from_slice(first);
        }
    }
}

// ------------------------------------------------------------------------------------- art

pub struct Art {
    units: [[Sprite; 3]; 4],
    strikes: [[Sprite; 3]; 4],
    flame: [Sprite; 2],
    foes: [(Sprite, Sprite); 5],
    cypress: Sprite,
    olive: Sprite,
    column: Sprite,
    temple: Sprite,
    fire: [Sprite; 3],
    coin: Sprite,
    digits: [Sprite; 10],
}

fn ranks(rows: &[&str], one: (&str, &str), two: (&str, &str)) -> [Sprite; 3] {
    let base = Sprite::parse(rows);
    [
        base.recolour("", ""),
        base.recolour(one.0, one.1),
        base.recolour(two.0, two.1),
    ]
}
fn foe(body: &[&str], stride: &[&str; 2]) -> (Sprite, Sprite) {
    let mut second: Vec<&str> = body.to_vec();
    let n = second.len();
    second[n - 2] = stride[0];
    second[n - 1] = stride[1];
    (Sprite::parse(body), Sprite::parse(&second))
}

impl Default for Art {
    fn default() -> Self {
        let archer = (("pPq", "uUv"), ("pPqy", "RryF"));
        let immortal = (("ut", "pP"), ("utTy", "RyrF"));
        let chariot = (("pPoO", "uUbB"), ("pPoOy", "RryYF"));
        let magus = (("Wy", "PY"), ("WyY", "ryr"));
        Self {
            units: [
                ranks(&art::ARCHER, archer.0, archer.1),
                ranks(&art::IMMORTAL, immortal.0, immortal.1),
                ranks(&art::CHARIOT, chariot.0, chariot.1),
                ranks(&art::MAGUS, magus.0, magus.1),
            ],
            strikes: [
                ranks(&art::ARCHER_DRAW, archer.0, archer.1),
                ranks(&art::IMMORTAL_STRIKE, immortal.0, immortal.1),
                ranks(&art::CHARIOT, chariot.0, chariot.1),
                ranks(&art::MAGUS, magus.0, magus.1),
            ],
            flame: art::FLAME.map(|f| Sprite::parse(&f)),
            foes: [
                foe(&art::PELTAST, &art::PELTAST_STRIDE),
                foe(&art::HOPLITE, &art::HOPLITE_STRIDE),
                foe(&art::RIDER, &art::RIDER_STRIDE),
                foe(&art::PHALANX, &art::PHALANX_STRIDE),
                foe(&art::SPARTAN, &art::SPARTAN_STRIDE),
            ],
            cypress: Sprite::parse(&art::CYPRESS),
            olive: Sprite::parse(&art::OLIVE),
            column: Sprite::parse(&art::COLUMN),
            temple: Sprite::parse(&art::TEMPLE),
            fire: art::TEMPLE_FIRE.map(|f| Sprite::parse(&f)),
            coin: Sprite::parse(&art::COIN),
            digits: art::DIGITS.map(|d| {
                let rows: Vec<String> = d.iter().map(|r| r.replace('#', "F")).collect();
                let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
                Sprite::parse(&rows)
            }),
        }
    }
}

fn unit_index(k: UnitKind) -> usize {
    match k {
        UnitKind::Archer => 0,
        UnitKind::Immortal => 1,
        UnitKind::Chariot => 2,
        UnitKind::Magus => 3,
    }
}
fn foe_index(k: FoeKind) -> usize {
    match k {
        FoeKind::Peltast => 0,
        FoeKind::Hoplite => 1,
        FoeKind::Rider => 2,
        FoeKind::Phalanx => 3,
        FoeKind::Spartan => 4,
    }
}

// ------------------------------------------------------------------------------------- ground

struct Palette {
    grass: [u32; 4],
    flower: [u32; 2],
    sand: [u32; 2],
    road: [u32; 4],
}
fn palette(look: Look) -> Palette {
    let road = [0xB48C5A, 0x9A764A, 0xCCA474, 0x6E5638];
    let sand = [0xE6CE90, 0xD2B676];
    match look {
        Look::Meadow => Palette {
            grass: [0x5CA03C, 0x4C8C32, 0x70B44C, 0x3A7426],
            flower: [0xF4ECD8, 0xF2C440],
            sand,
            road,
        },
        Look::Coast => Palette {
            grass: [0x78A846, 0x68963E, 0x8CB856, 0x4E7A30],
            flower: [0xF4ECD8, 0xE06890],
            sand,
            road,
        },
        Look::Pass => Palette {
            grass: [0x8C9A50, 0x7C8A46, 0xA0AC5E, 0x5E6C36],
            flower: [0xE6CE90, 0xC0A070],
            sand: [0xD8C08A, 0xC4A872],
            road: [0xA88E66, 0x8E7656, 0xBEA47A, 0x645240],
        },
        Look::Isles => Palette {
            grass: [0x64A84A, 0x54943E, 0x78BC5A, 0x3E7A30],
            flower: [0xF4ECD8, 0xF2C440],
            sand,
            road,
        },
        Look::Plain => Palette {
            grass: [0xA4A44C, 0x949240, 0xBAB65C, 0x6E7030],
            flower: [0xF2C440, 0xCC3A34],
            sand,
            road,
        },
    }
}

fn ground_at(b: &Battle, x: i32, y: i32) -> Ground {
    if (0..COLS as i32).contains(&x) && (0..ROWS as i32).contains(&y) {
        b.field.ground[y as usize][x as usize]
    } else {
        Ground::Grass
    }
}

/// The field without anything that moves: painted once a battle.
pub fn paint_ground(b: &Battle, art: &Art, out: &mut Pixels) {
    let look = LEVELS[b.level].look;
    let pal = palette(look);
    let seed = b.level as u32 * 7919;
    for ty in 0..ROWS as i32 {
        for tx in 0..COLS as i32 {
            let g = ground_at(b, tx, ty);
            let (x0, y0) = (tx * TILE, ty * TILE);
            for py in 0..TILE {
                for px in 0..TILE {
                    let (x, y) = (x0 + px, y0 + py);
                    let n = hash(x, y, seed);
                    let c = match g {
                        Ground::Sand => {
                            if n.is_multiple_of(9) {
                                pal.sand[1]
                            } else {
                                pal.sand[0]
                            }
                        }
                        Ground::Water => 0,
                        Ground::Cliff => cliff(x, y, seed),
                        _ => grass(&pal, x, y, seed),
                    };
                    out.set(x, y, c);
                }
            }
            if !matches!(g, Ground::Sand | Ground::Cliff | Ground::Water) {
                tufts(&pal, x0, y0, seed, out);
            }
            match g {
                Ground::Road => road(b, &pal, tx, ty, seed, out),
                Ground::Bridge => bridge(b, tx, ty, out),
                Ground::Grass
                | Ground::Cypress
                | Ground::Olive
                | Ground::Column
                | Ground::Temple
                    if n_tuft(tx, ty, seed) =>
                {
                    flowers(&pal, x0, y0, seed, out)
                }
                _ => {}
            }
        }
    }
    // Sand and grass meet the water with a lip of wet sand; cliffs cast a shadow below.
    for ty in 0..ROWS as i32 {
        for tx in 0..COLS as i32 {
            let g = ground_at(b, tx, ty);
            if g == Ground::Cliff
                && !matches!(ground_at(b, tx, ty + 1), Ground::Cliff)
                && ty + 1 < ROWS as i32
            {
                for px in 0..TILE {
                    for d in 0..3 {
                        out.blend(tx * TILE + px, (ty + 1) * TILE + d, 0x201810, 120 - d * 35);
                    }
                }
            }
        }
    }
    for ty in 0..ROWS as i32 {
        for tx in 0..COLS as i32 {
            let (x, y) = (tx * TILE, ty * TILE);
            match ground_at(b, tx, ty) {
                Ground::Cypress => {
                    out.shadow(x + 8, y + 15, 5);
                    out.sprite(&art.cypress, x, y, hash(tx, ty, 3).is_multiple_of(2), None);
                }
                Ground::Olive => {
                    out.shadow(x + 7, y + 14, 6);
                    out.sprite(&art.olive, x, y, hash(tx, ty, 5).is_multiple_of(2), None);
                }
                Ground::Column => {
                    out.shadow(x + 8, y + 14, 6);
                    out.sprite(&art.column, x, y, false, None);
                }
                _ => {}
            }
        }
    }
    let (tx, ty) = b.field.temple;
    let (x, y) = (tx as i32 * TILE, ty as i32 * TILE);
    for d in 0..4 {
        out.rect(
            x + 1 + d,
            y + 31 - d,
            31 - 2 * d,
            1,
            mix(0x101808, out.get(x + 16, y + 31), 80),
        );
    }
    out.sprite(&art.temple, x, y, false, None);
}

fn n_tuft(tx: i32, ty: i32, seed: u32) -> bool {
    hash(tx, ty, seed ^ 0xF00D).is_multiple_of(3)
}
fn grass(pal: &Palette, x: i32, y: i32, seed: u32) -> u32 {
    // Broad soft patches, dithered at their edges, and now and then a darker speck.
    let field = |cx: i32, cy: i32| hash(cx, cy, seed) % 100;
    let (fx, fy) = (x as f32 / 12., y as f32 / 10.);
    let (ix, iy) = (fx.floor() as i32, fy.floor() as i32);
    let (tx, ty) = (fx - ix as f32, fy - iy as f32);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * (t * t * (3. - 2. * t));
    let v = lerp(
        lerp(field(ix, iy) as f32, field(ix + 1, iy) as f32, tx),
        lerp(field(ix, iy + 1) as f32, field(ix + 1, iy + 1) as f32, tx),
        ty,
    );
    let bayer = [
        0., 50., 12., 62., 75., 25., 87., 37., 18., 68., 6., 56., 93., 43., 81., 31.,
    ][((y & 3) * 4 + (x & 3)) as usize];
    let n = hash(x, y, seed ^ 0x9E37) % 61;
    if n == 0 {
        return pal.grass[3];
    }
    if v > 62. + bayer * 0.12 {
        pal.grass[2]
    } else if v < 34. - bayer * 0.12 {
        pal.grass[1]
    } else {
        pal.grass[0]
    }
}
/// Little tufts of grass: two dark blades and a lit one.
fn tufts(pal: &Palette, x0: i32, y0: i32, seed: u32, out: &mut Pixels) {
    for i in 0..3 {
        let h = hash(x0 - i, y0 + i * 3, seed ^ 0x7F7);
        if h.is_multiple_of(3) {
            continue;
        }
        let (tx, ty) = (x0 + 1 + (h % 13) as i32, y0 + 2 + (h / 13 % 12) as i32);
        out.set(tx, ty, pal.grass[3]);
        out.set(tx + 2, ty, pal.grass[3]);
        out.set(tx + 1, ty - 1, pal.grass[2]);
        out.set(tx + 1, ty, pal.grass[1]);
    }
}
fn flowers(pal: &Palette, x0: i32, y0: i32, seed: u32, out: &mut Pixels) {
    for i in 0..3 {
        let h = hash(x0 + i, y0 - i, seed ^ 0xABC);
        let (fx, fy) = (x0 + 2 + (h % 12) as i32, y0 + 2 + (h / 12 % 12) as i32);
        let c = pal.flower[(h >> 8) as usize % 2];
        out.set(fx, fy, c);
        out.set(fx + 1, fy + 1, shade(c, -60));
    }
}
fn cliff(x: i32, y: i32, seed: u32) -> u32 {
    // Boulders of mixed sizes in staggered courses, lit from the top left.
    let course = y.div_euclid(6);
    let shift = (hash(course, 0, seed) % 9) as i32;
    let w = 7 + (hash(course, 1, seed) % 4) as i32;
    let cell = (x + shift).div_euclid(w);
    let (lx, ly) = ((x + shift).rem_euclid(w), y.rem_euclid(6));
    let tone = hash(cell, course, seed ^ 1) % 4;
    let base = [0x8E7E6C, 0x9A8A76, 0x84725E, 0xA49482][tone as usize];
    // Round the corners of each stone into the dark between them.
    let corner = (lx == 0 || lx == w - 1) && (ly == 0 || ly == 5);
    if corner || ly == 5 && lx % 3 == 0 {
        0x4E4238
    } else if ly == 0 || lx == 0 {
        shade(base, 28)
    } else if lx == w - 1 || ly == 4 {
        shade(base, -24)
    } else if hash(x, y, seed).is_multiple_of(13) {
        shade(base, -12)
    } else {
        base
    }
}
fn road(b: &Battle, pal: &Palette, tx: i32, ty: i32, seed: u32, out: &mut Pixels) {
    let open = |dx: i32, dy: i32| {
        let g = ground_at(b, tx + dx, ty + dy);
        g.road()
            || g == Ground::Temple
            || !(0..COLS as i32).contains(&(tx + dx))
            || !(0..ROWS as i32).contains(&(ty + dy))
    };
    let (l, r, u, d) = (open(-1, 0), open(1, 0), open(0, -1), open(0, 1));
    for py in 0..TILE {
        for px in 0..TILE {
            let (x, y) = (tx * TILE + px, ty * TILE + py);
            // The road's edge wobbles: one pixel in or out along its length.
            let wob = |v: i32| (hash(v, tx * 31 + ty, seed) % 2) as i32;
            let edge = (!l && px < 2 + wob(y))
                || (!r && px > 13 - wob(y))
                || (!u && py < 2 + wob(x))
                || (!d && py > 13 - wob(x));
            if edge {
                continue;
            }
            let rim = (!l && px == 2 + wob(y))
                || (!r && px == 13 - wob(y))
                || (!u && py == 2 + wob(x))
                || (!d && py == 13 - wob(x));
            let n = hash(x, y, seed ^ 0x77);
            let c = if rim || n.is_multiple_of(23) {
                pal.road[3]
            } else if n.is_multiple_of(7) {
                pal.road[1]
            } else if n.is_multiple_of(11) {
                pal.road[2]
            } else {
                pal.road[0]
            };
            out.set(x, y, c);
        }
    }
    // Wheel ruts along the road's way.
    let horizontal = l || r;
    let vertical = u || d;
    for i in 0..TILE {
        if horizontal && !(vertical && !(l && r)) {
            for ry in [6, 10] {
                if !hash(tx * TILE + i, ry, seed).is_multiple_of(4) {
                    out.set(tx * TILE + i, ty * TILE + ry, pal.road[1]);
                }
            }
        }
        if vertical && !(horizontal && !(u && d)) {
            for rx in [6, 10] {
                if !hash(rx, ty * TILE + i, seed).is_multiple_of(4) {
                    out.set(tx * TILE + rx, ty * TILE + i, pal.road[1]);
                }
            }
        }
    }
}
fn bridge(b: &Battle, tx: i32, ty: i32, out: &mut Pixels) {
    let across = ground_at(b, tx - 1, ty).road() || ground_at(b, tx + 1, ty).road();
    for py in 0..TILE {
        for px in 0..TILE {
            let (along, side) = if across { (px, py) } else { (py, px) };
            let c = if !(2..=13).contains(&side) {
                continue;
            } else if side == 2 || side == 13 {
                0x3E2414
            } else if along % 4 == 0 {
                0x56341E
            } else if side == 3 || side == 12 {
                0x6E4426
            } else if (along + side) % 7 == 0 {
                0x7E5030
            } else {
                0x9A6838
            };
            out.set(tx * TILE + px, ty * TILE + py, c);
        }
    }
}

/// The water, moving: painted each frame where the ground left it clear.
fn water(b: &Battle, frame: u32, out: &mut Pixels) {
    for ty in 0..ROWS as i32 {
        for tx in 0..COLS as i32 {
            let g = ground_at(b, tx, ty);
            if g != Ground::Water && g != Ground::Bridge {
                continue;
            }
            for py in 0..TILE {
                for px in 0..TILE {
                    let (x, y) = (tx * TILE + px, ty * TILE + py);
                    if g == Ground::Bridge {
                        let across =
                            ground_at(b, tx - 1, ty).road() || ground_at(b, tx + 1, ty).road();
                        let side = if across { py } else { px };
                        if (2..=13).contains(&side) {
                            continue;
                        }
                    }
                    let land = |dx: i32, dy: i32| {
                        let n = ground_at(b, tx + dx, ty + dy);
                        !matches!(n, Ground::Water | Ground::Bridge)
                            && (0..COLS as i32).contains(&(tx + dx))
                            && (0..ROWS as i32).contains(&(ty + dy))
                    };
                    let shore = (land(-1, 0) && px < 2)
                        || (land(1, 0) && px > 13)
                        || (land(0, -1) && py < 2)
                        || (land(0, 1) && py > 13);
                    let wave = ((x as f32 * 0.35 + y as f32 * 0.9 + frame as f32 * 0.5).sin()
                        + (x as f32 * 0.13 - frame as f32 * 0.21).sin())
                        * 0.5;
                    let deep = (y / 3 + x / 7) % 5 == 0;
                    let mut c = if deep { 0x2460A4 } else { 0x2C70B4 };
                    if wave > 0.72 && !hash(x, y / 2, 9).is_multiple_of(3) {
                        c = 0x7CB8EC;
                    } else if wave > 0.5 {
                        c = 0x3C86C8;
                    }
                    if shore {
                        c = if (x + y + (frame / 3) as i32) % 3 == 0 {
                            0xF4ECD8
                        } else {
                            0xA8D8F4
                        };
                    }
                    out.set(x, y, c);
                }
            }
        }
    }
}

// ------------------------------------------------------------------------------------- scene

/// What the painter shows over the field besides the battle itself.
pub struct Extras {
    /// The cursor's square (hidden on the title and end cards).
    pub cursor: bool,
    /// A unit about to be placed, its reach and whether it can be paid for.
    pub ghost: Option<(UnitKind, bool)>,
    /// The reach of the unit under the cursor.
    pub reach: Option<f32>,
    /// The sun's reach about to be called.
    pub sun_aim: bool,
}

pub fn paint_battle(
    b: &Battle,
    art: &Art,
    ground: &Pixels,
    frame: u32,
    extras: &Extras,
    out: &mut Pixels,
) {
    out.px.copy_from_slice(&ground.px);
    water(b, frame, out);
    let (tx, ty) = b.field.temple;
    let fire = &art.fire[(frame as usize / 2) % 3];
    let dim = b.embers < super::game::EMBERS / 3;
    out.sprite(
        fire,
        tx as i32 * TILE + 12,
        ty as i32 * TILE - 3,
        false,
        dim.then_some((0x7C1E24, 110)),
    );
    // The temple's glow.
    let glow = 60 + (frame % 6) as i32 * 4;
    out.disc(
        tx as f32 * TILE as f32 + 16.,
        ty as f32 * TILE as f32 + 3.,
        7.,
        0xF88A20,
        glow / 3,
    );

    // Everyone stands in order down the screen.
    enum Who<'a> {
        Unit(&'a super::game::Unit),
        Foe(&'a super::game::Foe),
    }
    let mut people: Vec<(f32, Who)> = b
        .units
        .iter()
        .map(|u| (u.centre().1 + 6., Who::Unit(u)))
        .chain(b.foes.iter().map(|f| (f.y + 5., Who::Foe(f))))
        .collect();
    people.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, who) in &people {
        match who {
            Who::Unit(u) => paint_unit(u, art, frame, out),
            Who::Foe(f) => paint_foe(f, art, frame, b.steps, out),
        }
    }
    for s in &b.shots {
        match s.kind {
            ShotKind::Arrow => {
                let (dx, dy) = (s.aim.0 - s.x, s.aim.1 - s.y);
                let d = (dx * dx + dy * dy).sqrt().max(0.01);
                let (ux, uy) = (dx / d, dy / d);
                for i in 0..6 {
                    let c = if i < 2 {
                        0xF4ECD8
                    } else if i < 5 {
                        0x8E5C30
                    } else {
                        0xC0C8D0
                    };
                    out.set(
                        (s.x - ux * (5 - i) as f32) as i32,
                        (s.y - uy * (5 - i) as f32) as i32,
                        c,
                    );
                }
            }
            ShotKind::Fire => {
                out.disc(s.x, s.y, 3.5, 0xF88A20, 120);
                out.disc(s.x, s.y, 2.2, 0xFFF2A0, 220);
                let trail = (frame % 3) as f32;
                out.disc(s.x - 2. + trail, s.y + 2., 1.2, 0xE04818, 180);
            }
        }
    }
    for s in &b.sparks {
        paint_spark(s, art, out);
    }
    let (cx, cy) = (b.cursor.0 as i32 * TILE, b.cursor.1 as i32 * TILE);
    let (mx, my) = (cx as f32 + 8., cy as f32 + 8.);
    if let Some((kind, ok)) = extras.ghost {
        let s = &art.units[unit_index(kind)][0];
        out.ring(
            mx,
            my,
            kind.stats(0).range,
            if ok { 0xFFF2A0 } else { 0xFF7864 },
            200,
            Some(frame),
        );
        out.ghost(s, cx, cy, if ok { 170 } else { 90 });
    }
    if let Some(r) = extras.reach {
        out.ring(mx, my, r, 0xFFF2A0, 190, Some(frame));
    }
    if extras.sun_aim {
        out.disc(mx, my, SUN_RADIUS, 0xFFE070, 50);
        out.ring(mx, my, SUN_RADIUS, 0xFFF2A0, 230, Some(frame));
    }
    if extras.cursor {
        cursor(out, cx, cy, frame);
    }
}

fn paint_unit(u: &super::game::Unit, art: &Art, frame: u32, out: &mut Pixels) {
    let (x, y) = (u.col as i32 * TILE, u.row as i32 * TILE);
    let i = unit_index(u.kind);
    let rank = usize::from(u.rank.min(2));
    out.shadow(x + 8, y + 15, 6);
    let s = if u.striking > 2 && u.kind != UnitKind::Chariot {
        &art.strikes[i][rank]
    } else {
        &art.units[i][rank]
    };
    let flip = u.facing_left;
    // A sprite wider than its tile reaches forward: mirrored, it reaches back over the left.
    let x = if flip { x - (s.w as i32 - 16) } else { x };
    let bob = if u.kind == UnitKind::Chariot && u.striking > 0 {
        (u.striking % 2) as i32
    } else {
        0
    };
    out.sprite(s, x, y + bob - (u.rank as i32 >> 1), flip, None);
    if u.kind == UnitKind::Magus {
        let f = &art.flame[(frame as usize / 2) % 2];
        let fx = if flip {
            x + s.w as i32 - 16 + 1
        } else {
            x + 12
        };
        out.sprite(f, fx, y + 5, flip, None);
    }
    // Rank: gold chevrons at the feet.
    for r in 0..u.rank as i32 {
        let (px, py) = (u.col as i32 * TILE + 1 + r * 4, u.row as i32 * TILE + 13);
        for (dx, dy) in [(0, 0), (1, 1), (2, 0)] {
            out.set(px + dx, py + dy, 0xF2C440);
            out.set(px + dx, py + dy + 1, 0x7C4A10);
        }
    }
}

fn paint_foe(f: &super::game::Foe, art: &Art, frame: u32, steps: u64, out: &mut Pixels) {
    let (body, stride) = &art.foes[foe_index(f.kind)];
    let walking = f.stunned == 0;
    let s = if walking && (steps / 8 + u64::from(f.id)) % 2 == 1 {
        stride
    } else {
        body
    };
    let (x, y) = (f.x.round() as i32 - 8, f.y.round() as i32 - 10);
    out.shadow(
        x + 8,
        y + 13,
        if f.kind == FoeKind::Phalanx { 8 } else { 5 },
    );
    let tint = (f.hurt > 0)
        .then_some((0xFFFFFF, 170))
        .or((f.burning > 0).then_some((0xE04818, 60)));
    out.sprite(s, x, y, f.facing_left, tint);
    if f.burning > 0 {
        for i in 0..3 {
            let h = hash(f.id as i32 + i, frame as i32, 4);
            out.set(
                x + 4 + (h % 8) as i32,
                y + 2 + (h / 8 % 9) as i32,
                if h.is_multiple_of(2) {
                    0xF88A20
                } else {
                    0xFFF2A0
                },
            );
        }
    }
    if f.stunned > 0 {
        for i in 0..3 {
            let a = (frame as f32 * 0.4) + i as f32 * 2.1;
            out.set(
                x + 8 + (a.cos() * 6.) as i32,
                y - 1 + (a.sin() * 2.) as i32,
                0xFFF2A0,
            );
        }
    }
    if f.health < f.full {
        let w = if f.kind == FoeKind::Phalanx || f.kind == FoeKind::Spartan {
            14
        } else {
            10
        };
        let bx = x + 8 - w / 2;
        let by = y - 3;
        out.rect(bx - 1, by - 1, w + 2, 4, 0x160E1C);
        let left = ((f.health / f.full).clamp(0., 1.) * w as f32).ceil() as i32;
        let c = match left * 3 / w {
            0 => 0xCC3A34,
            1 => 0xF2C440,
            _ => 0x5EC048,
        };
        out.rect(bx, by, left, 2, c);
        out.rect(bx, by, left, 1, shade(c, 50));
    }
}

fn paint_spark(s: &super::game::Spark, art: &Art, out: &mut Pixels) {
    let t = i32::from(s.age);
    let life = i32::from(s.life());
    let fade = 256 - t * 256 / life;
    match s.kind {
        SparkKind::Hit => {
            let r = 1 + t / 3;
            for (dx, dy) in [
                (0, -1),
                (0, 1),
                (-1, 0),
                (1, 0),
                (-1, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
            ] {
                out.blend(s.x as i32 + dx * r, s.y as i32 + dy * r, 0xFFF2A0, fade);
            }
            out.blend(s.x as i32, s.y as i32, 0xFFFFFF, fade);
        }
        SparkKind::Slash => {
            out.ring(s.x, s.y, 10. + t as f32 * 1.6, 0xE8F0F8, fade, None);
            out.ring(s.x, s.y, 9. + t as f32 * 1.6, 0x9AA4B0, fade / 2, None);
        }
        SparkKind::Flame => {
            let r = 3. + t as f32 * 1.1;
            out.disc(s.x, s.y, r, 0xE04818, fade / 2);
            out.disc(s.x, s.y, r * 0.6, 0xF88A20, fade * 2 / 3);
            out.disc(s.x, s.y, r * 0.3, 0xFFF2A0, fade);
        }
        SparkKind::Smoke => {
            let r = 2. + t as f32 * 0.4;
            out.disc(s.x - 2., s.y - t as f32 * 0.5, r, 0xD8D0C4, fade / 2);
            out.disc(
                s.x + 2.,
                s.y - 1. - t as f32 * 0.6,
                r * 0.8,
                0xF4ECD8,
                fade / 2,
            );
        }
        SparkKind::Coin(n) => {
            let y = s.y as i32 - t / 2;
            out.sprite(&art.coin, s.x as i32 - 10, y - 1, false, None);
            out.number(&art.digits, n, s.x as i32 + 3, y);
        }
        SparkKind::Ember => {
            for i in 0..5 {
                let h = hash(i, 0, 77);
                let x = s.x + (h % 20) as f32 - 10. + (t as f32 * 0.3 + i as f32).sin() * 2.;
                let y = s.y - t as f32 * (0.6 + (h % 5) as f32 * 0.1);
                out.blend(
                    x as i32,
                    y as i32,
                    if i % 2 == 0 { 0xCC3A34 } else { 0x5E5050 },
                    fade,
                );
                out.blend(x as i32 + 1, y as i32, 0x5E5050, fade / 2);
            }
        }
        SparkKind::Sun => {
            // A pillar of light falls, then a ring of it runs out over the ground.
            let k = (t * 256 / life).min(256);
            let width = (7 - t / 6).max(1);
            if t < life * 2 / 3 {
                for y in 0..(s.y as i32) {
                    for dx in -width..=width {
                        let edge = 256 - dx.abs() * 256 / (width + 1);
                        out.add(s.x as i32 + dx, y, 0xFFE8A0, edge * fade / 256);
                    }
                }
            }
            out.disc(s.x, s.y, 4. + 10. * (1. - k as f32 / 256.), 0xFFF8D0, fade);
            out.ring(s.x, s.y, SUN_RADIUS * k as f32 / 256., 0xFFF2A0, fade, None);
            out.ring(
                s.x,
                s.y,
                SUN_RADIUS * k as f32 / 256. - 1.,
                0xF88A20,
                fade / 2,
                None,
            );
        }
    }
}

fn cursor(out: &mut Pixels, x: i32, y: i32, frame: u32) {
    let p = if (frame / 4).is_multiple_of(2) { 0 } else { 1 };
    let (l, t, r, b) = (x - p, y - p, x + 15 + p, y + 15 + p);
    for (cx, cy, sx, sy) in [(l, t, 1, 1), (r, t, -1, 1), (l, b, 1, -1), (r, b, -1, -1)] {
        for i in 0..5 {
            for (px, py) in [(cx + sx * i, cy), (cx, cy + sy * i)] {
                out.set(px + sx, py + sy, 0x160E1C);
                out.set(px, py, 0xFFF2A0);
            }
        }
    }
}

// ------------------------------------------------------------------------------------- title

/// The title: Persepolis at sunrise, the fire on its altar.
pub fn paint_title(art: &Art, frame: u32, out: &mut Pixels) {
    let sky = [
        0x2A1848, 0x4A2060, 0x7A2C68, 0xB84460, 0xE8704A, 0xF8A850, 0xFCD078,
    ];
    let horizon = 104;
    for y in 0..H as i32 {
        for x in 0..W as i32 {
            let c = if y < horizon {
                let f = y * (sky.len() as i32 - 1) * 16 / horizon;
                let (i, rest) = ((f / 16) as usize, f % 16);
                // Ordered dither between bands, as a handheld would.
                let bayer = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5]
                    [((y & 3) * 4 + (x & 3)) as usize];
                if rest > bayer {
                    sky[(i + 1).min(sky.len() - 1)]
                } else {
                    sky[i]
                }
            } else {
                let d = y - horizon;
                if d < 3 {
                    0x6A3A40
                } else if hash(x, y, 1).is_multiple_of(9) {
                    0x4A2A30
                } else {
                    0x3A2230
                }
            };
            out.set(x, y, c);
        }
    }
    // The sun rising behind the hall, rays turning slowly.
    let (sx, sy) = (66., 98.);
    for i in 0..16 {
        let a = i as f32 / 16. * std::f32::consts::TAU + frame as f32 * 0.01;
        for r in 24..80 {
            let (x, y) = (sx + a.cos() * r as f32, sy + a.sin() * r as f32 * 0.8);
            if y < horizon as f32 {
                out.add(x as i32, y as i32, 0x603018, 120 - r);
            }
        }
    }
    out.disc(sx, sy, 22., 0xFCD078, 256);
    out.disc(sx, sy, 18., 0xFFF2C0, 256);
    // Mountains far off.
    for x in 0..W as i32 {
        let h = 14. + (x as f32 * 0.045).sin() * 7. + (x as f32 * 0.11 + 1.).sin() * 4.;
        for y in (horizon - h as i32)..horizon {
            out.blend(x, y, 0x4A2448, 200);
        }
    }
    // The hall's columns in silhouette, bull capitals on top.
    let dark = 0x1E1026;
    for (i, cx) in [12, 120, 146, 172, 198, 224].iter().enumerate() {
        let top = 38 + (i as i32 % 2) * 6;
        out.rect(cx - 3, top, 7, horizon - top, dark);
        out.rect(cx - 7, top - 6, 15, 6, dark);
        out.rect(cx - 9, top - 9, 5, 4, dark);
        out.rect(cx + 5, top - 9, 5, 4, dark);
        out.rect(cx - 5, horizon - 4, 11, 4, dark);
        for y in (top..horizon - 4).step_by(4) {
            out.set(cx - 1, y, 0x3A2040);
        }
    }
    out.rect(0, horizon, W as i32, 6, 0x24142C);
    for x in (0..W as i32).step_by(6) {
        out.rect(x, horizon + 6, 4, 2, 0x24142C);
    }
    // The altar and its fire.
    out.rect(54, 124, 24, 6, 0x5E4A3E);
    out.rect(58, 118, 16, 6, 0x7E6A5A);
    out.rect(56, 116, 20, 2, 0x9E8A76);
    let fire = &art.fire[(frame as usize / 2) % 3];
    for dy in 0..fire.h as i32 {
        for dx in 0..fire.w as i32 {
            if let Some(c) = fire.px[dy as usize * fire.w + dx as usize] {
                out.rect(58 + dx * 2, 98 + dy * 2, 2, 2, c);
            }
        }
    }
}
