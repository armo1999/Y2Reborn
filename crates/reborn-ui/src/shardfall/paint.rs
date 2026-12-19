//! Shardfall's picture: a 240 x 160 pixel field painted in software, then doubled to the 480 x 320
//! picture the screen shows under the bar. The shards are cut once from polygons: an outline, a
//! flat table in the middle and facets lit from the top left.
use super::board::{Board, Phase, Power, CELL, CLEAR_STEPS, KINDS, SIZE};

pub const W: usize = 240;
pub const H: usize = 160;
pub const OUT_W: usize = W * 2;
pub const OUT_H: usize = H * 2;
/// The board's top-left corner in the field.
pub const BOARD_X: i32 = 8;
pub const BOARD_Y: i32 = 8;
/// The side panel's left edge.
pub const PANEL_X: i32 = 162;
/// A shard's sprite edge.
const GEM: usize = 16;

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
pub fn mix(a: u32, b: u32, t: i32) -> u32 {
    let ((ar, ag, ab), (br, bg, bb)) = (rgb(a), rgb(b));
    pack(
        br + (ar - br) * t / 256,
        bg + (ag - bg) * t / 256,
        bb + (ab - bb) * t / 256,
    )
}
fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x27D4_EB2D) ^ (y as u32).wrapping_mul(0x1656_67B1) ^ seed;
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h
}
/// A hue on the colour wheel, 0..360, bright.
fn hue(h: f32) -> u32 {
    let h = h.rem_euclid(360.) / 60.;
    let x = 1. - (h % 2. - 1.).abs();
    let (r, g, b) = match h as i32 {
        0 => (1., x, 0.),
        1 => (x, 1., 0.),
        2 => (0., 1., x),
        3 => (0., x, 1.),
        4 => (x, 0., 1.),
        _ => (1., 0., x),
    };
    let f = |v: f32| (70. + v * 185.) as i32;
    pack(f(r), f(g), f(b))
}
const BAYER: [i32; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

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
    fn shade_rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32, t: i32) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.blend(xx, yy, c, t);
            }
        }
    }
    /// A sprite with its top-left at (x, y); `white` of 256 washes it out, `radius` (from its
    /// middle) cuts it down while it shatters.
    fn sprite(&mut self, s: &Sprite, x: i32, y: i32, white: i32, radius: Option<f32>) {
        let mid = (s.w as f32 - 1.) / 2.;
        for sy in 0..s.h {
            for sx in 0..s.w {
                let Some(c) = s.px[sy * s.w + sx] else {
                    continue;
                };
                if let Some(r) = radius {
                    let (dx, dy) = (sx as f32 - mid, sy as f32 - mid);
                    if dx * dx + dy * dy > r * r {
                        continue;
                    }
                }
                let c = if white > 0 {
                    mix(0xFFFFFF, c, white)
                } else {
                    c
                };
                self.set(x + sx as i32, y + sy as i32, c);
            }
        }
    }
    /// A glow around a point, added.
    fn glow(&mut self, cx: f32, cy: f32, r: f32, c: u32, strength: i32) {
        let r2 = r * r;
        for y in (cy - r) as i32..=(cy + r) as i32 {
            for x in (cx - r) as i32..=(cx + r) as i32 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let d = dx * dx + dy * dy;
                if d < r2 {
                    self.add(x, y, c, (strength as f32 * (1. - d / r2)) as i32);
                }
            }
        }
    }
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

// ------------------------------------------------------------------------------------- shards

pub struct Sprite {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Option<u32>>,
}

/// Each kind's colours: outline, deep, middle, light, the table.
pub const COLOURS: [[u32; 5]; KINDS as usize] = [
    // Ruby
    [0x3A0812, 0x8C1428, 0xD42A3C, 0xFF6A6A, 0xFFB0A8],
    // Amber
    [0x3C1804, 0xA44A0C, 0xEE8A1C, 0xFFBC5A, 0xFFE2A8],
    // Citrine
    [0x383008, 0x9C8410, 0xE8CC20, 0xFFF06A, 0xFFFAC8],
    // Emerald
    [0x06301A, 0x127A3A, 0x22BC5C, 0x6EEE8E, 0xC4FFD0],
    // Sapphire
    [0x081638, 0x1A3E9E, 0x2E74E8, 0x78B4FF, 0xC8E4FF],
    // Amethyst
    [0x260A3A, 0x64209A, 0xA048E0, 0xD090FF, 0xF0D8FF],
    // Moonstone
    [0x262C38, 0x6A7488, 0xB4BED0, 0xE6EEF8, 0xFFFFFF],
];
/// What each kind is called, for the help line.
pub const NAMES: [&str; KINDS as usize] = [
    "ruby",
    "amber",
    "citrine",
    "emerald",
    "sapphire",
    "amethyst",
    "moonstone",
];

/// Each kind's outline, as points on a 16 x 16 square (its middle at 7.5, 7.5).
fn outline(kind: u8) -> Vec<(f32, f32)> {
    let ring = |n: usize, rx: f32, ry: f32, turn: f32| -> Vec<(f32, f32)> {
        (0..n)
            .map(|i| {
                let a = turn + i as f32 / n as f32 * std::f32::consts::TAU;
                (7.5 + a.cos() * rx, 7.5 + a.sin() * ry)
            })
            .collect()
    };
    match kind {
        // A cushion cut: a square with its corners taken off.
        0 => vec![
            (3.5, 0.5),
            (11.5, 0.5),
            (14.5, 3.5),
            (14.5, 11.5),
            (11.5, 14.5),
            (3.5, 14.5),
            (0.5, 11.5),
            (0.5, 3.5),
        ],
        // A hexagon on its side.
        1 => ring(6, 7.6, 7.2, 0.),
        // A diamond on its point.
        2 => vec![(7.5, -0.2), (15.2, 7.5), (7.5, 15.2), (-0.2, 7.5)],
        // An emerald cut: tall, its corners cut.
        3 => vec![
            (4.5, 0.5),
            (10.5, 0.5),
            (13.5, 3.5),
            (13.5, 11.5),
            (10.5, 14.5),
            (4.5, 14.5),
            (1.5, 11.5),
            (1.5, 3.5),
        ],
        // A round brilliant.
        4 => ring(14, 7.6, 7.6, 0.1),
        // A trillion: a triangle, point up.
        5 => vec![(7.5, 0.0), (15.3, 14.0), (-0.3, 14.0)],
        // A shield, point down.
        _ => vec![
            (1.0, 1.5),
            (14.0, 1.5),
            (14.0, 8.0),
            (7.5, 15.2),
            (1.0, 8.0),
        ],
    }
}

fn inside(poly: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut odd = false;
    let n = poly.len();
    for i in 0..n {
        let (x1, y1) = poly[i];
        let (x2, y2) = poly[(i + 1) % n];
        if (y1 > y) != (y2 > y) && x < x1 + (y - y1) * (x2 - x1) / (y2 - y1) {
            odd = !odd;
        }
    }
    odd
}

/// Cut one shard: `colours` as `COLOURS`; `rainbow` paints a Prism's facets in turning hues.
fn cut(kind: u8, colours: [u32; 5], rainbow: Option<f32>) -> Sprite {
    let poly = outline(kind);
    let (cx, cy) = poly.iter().fold((0., 0.), |(a, b), (x, y)| (a + x, b + y));
    let (cx, cy) = (cx / poly.len() as f32, cy / poly.len() as f32);
    let table: Vec<(f32, f32)> = poly
        .iter()
        .map(|(x, y)| (cx + (x - cx) * 0.48, cy + (y - cy) * 0.48))
        .collect();
    let mut px = vec![None; GEM * GEM];
    let is_in = |x: i32, y: i32| {
        (0..GEM as i32).contains(&x)
            && (0..GEM as i32).contains(&y)
            && inside(&poly, x as f32 + 0.5, y as f32 + 0.5)
    };
    let [edge, deep, mid, light, top] = colours;
    for y in 0..GEM as i32 {
        for x in 0..GEM as i32 {
            if !is_in(x, y) {
                continue;
            }
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let border =
                !is_in(x - 1, y) || !is_in(x + 1, y) || !is_in(x, y - 1) || !is_in(x, y + 1);
            let c = if border {
                edge
            } else if inside(&table, fx, fy) {
                // The table: light at its top left, a little deeper below.
                let t = ((fx - cx) + (fy - cy)) / 8.;
                match rainbow {
                    Some(turn) => mix(0xFFFFFF, hue(turn + (fx + fy) * 12.), 150),
                    None if t < -0.3 => top,
                    None => light,
                }
            } else {
                // A facet: lit by how its direction from the middle faces the top left.
                let (dx, dy) = (fx - cx, fy - cy);
                let len = (dx * dx + dy * dy).sqrt().max(0.01);
                let lit = -(dx / len) * 0.62 - (dy / len) * 0.78;
                match rainbow {
                    Some(turn) => {
                        let a = dy.atan2(dx).to_degrees();
                        let c = hue(turn + a);
                        if lit > 0.3 {
                            mix(0xFFFFFF, c, 90)
                        } else if lit < -0.4 {
                            mix(0x202040, c, 80)
                        } else {
                            c
                        }
                    }
                    None if lit > 0.45 => light,
                    None if lit > -0.2 => mid,
                    None => deep,
                }
            };
            px[y as usize * GEM + x as usize] = Some(c);
        }
    }
    // A glint on the upper left facet.
    for (gx, gy) in [(4, 3), (5, 3), (4, 4)] {
        let i = gy * GEM + gx;
        if px[i].is_some() && is_in(gx as i32 - 1, gy as i32) {
            px[i] = Some(0xFFFFFF);
        }
    }
    Sprite { w: GEM, h: GEM, px }
}

/// Every shard cut once, and a Prism's turning frames.
pub struct Art {
    pub shards: Vec<Sprite>,
    pub prisms: Vec<Sprite>,
}
impl Default for Art {
    fn default() -> Self {
        Self {
            shards: (0..KINDS)
                .map(|k| cut(k, COLOURS[usize::from(k)], None))
                .collect(),
            prisms: (0..12)
                .map(|i| cut(4, [0x20183A, 0, 0, 0, 0], Some(i as f32 * 30.)))
                .collect(),
        }
    }
}

// ------------------------------------------------------------------------------------- scenes

/// A level's cavern: a dark gradient top to bottom and its crystal's tint.
const CAVERNS: [[u32; 4]; 6] = [
    [0x0A0A24, 0x141C48, 0x22306E, 0x5A8CFF],
    [0x160A26, 0x2A1446, 0x44206A, 0xC07CFF],
    [0x06181C, 0x0C2C34, 0x16464E, 0x5CE8D0],
    [0x200A0E, 0x3A1218, 0x5A1C22, 0xFF8A6A],
    [0x0A1A0C, 0x143018, 0x204A24, 0x9CEC6A],
    [0x1C140A, 0x342612, 0x4E3A1C, 0xFFD06A],
];

fn cavern(level: u32, frame: u32, out: &mut Pixels) {
    let pal = CAVERNS[(level.saturating_sub(1) as usize) % CAVERNS.len()];
    for y in 0..H as i32 {
        let f = y * 2 * 16 / H as i32;
        for x in 0..W as i32 {
            let (i, rest) = ((f / 16) as usize, f % 16);
            let c = if rest > BAYER[((y & 3) * 4 + (x & 3)) as usize] {
                pal[(i + 1).min(2)]
            } else {
                pal[i.min(2)]
            };
            out.set(x, y, c);
        }
    }
    // Crystals growing from the floor and hanging from the roof, dim.
    for k in 0..14 {
        let x0 = (hash(k, level as i32, 7) % W as u32) as i32;
        let h = 10 + (hash(k, 3, level) % 26) as i32;
        let floor = k % 2 == 0;
        for d in 0..h {
            let half = (h - d) / 4 + 1;
            let y = if floor { H as i32 - 1 - d } else { d };
            for dx in -half..=half {
                let t = if dx < 0 { 70 } else { 40 };
                out.blend(x0 + dx, y, pal[3], t);
            }
        }
    }
    // Motes drifting up, twinkling.
    for k in 0..18 {
        let x = (hash(k, 11, level) % W as u32) as i32;
        let speed = 1 + (hash(k, 5, 1) % 3) as i32;
        let y = (H as i32
            - ((frame as i32 / 2 * speed + (hash(k, 9, 2) % 400) as i32) % (H as i32 + 20)))
            + 10;
        let tw = (frame as i32 + k * 7) % 24;
        let t = if tw < 12 { tw * 16 } else { (24 - tw) * 16 };
        out.add(x, y, pal[3], t.min(200));
    }
}

/// Painted extras: the cursor, the picked shard and its aim, a hint.
pub struct Extras {
    pub cursor: bool,
}

fn bracket(out: &mut Pixels, x: i32, y: i32, size: i32, c: u32) {
    let l = 5;
    for i in 0..l {
        for (px, py) in [
            (x + i, y),
            (x, y + i),
            (x + size - 1 - i, y),
            (x + size - 1, y + i),
            (x + i, y + size - 1),
            (x, y + size - 1 - i),
            (x + size - 1 - i, y + size - 1),
            (x + size - 1, y + size - 1 - i),
        ] {
            out.set(px, py, c);
        }
    }
}

/// An arrow head from the middle of cell `a` toward cell `b`, between the two.
fn arrow(out: &mut Pixels, a: (usize, usize), b: (usize, usize), c: u32) {
    let (ax, ay) = (
        BOARD_X + a.1 as i32 * CELL + CELL / 2,
        BOARD_Y + a.0 as i32 * CELL + CELL / 2,
    );
    let (dx, dy) = (b.1 as i32 - a.1 as i32, b.0 as i32 - a.0 as i32);
    let (tx, ty) = (ax + dx * CELL / 2, ay + dy * CELL / 2);
    for i in 0..4 {
        for j in -i..=i {
            let (px, py) = if dx != 0 {
                (tx + dx * (3 - i), ty + j)
            } else {
                (tx + j, ty + dy * (3 - i))
            };
            out.set(px, py, if i == 3 || j.abs() == i { 0x101010 } else { c });
        }
    }
}

pub fn paint_board(b: &Board, art: &Art, frame: u32, extras: &Extras, out: &mut Pixels) {
    cavern(b.level, frame, out);
    // The board's well and frame.
    let (bx, by, side) = (BOARD_X, BOARD_Y, SIZE as i32 * CELL);
    out.shade_rect(bx - 4, by - 4, side + 8, side + 8, 0x000000, 120);
    out.rect(bx - 3, by - 3, side + 6, 1, 0x8A96B8);
    out.rect(bx - 3, by - 3, 1, side + 6, 0x8A96B8);
    out.rect(bx - 3, by + side + 2, side + 6, 1, 0x2A2E44);
    out.rect(bx + side + 2, by - 3, 1, side + 6, 0x2A2E44);
    for r in 0..SIZE as i32 {
        for c in 0..SIZE as i32 {
            let light = (r + c) % 2 == 0;
            out.shade_rect(
                bx + c * CELL,
                by + r * CELL,
                CELL,
                CELL,
                if light { 0x3A4466 } else { 0x1A2038 },
                170,
            );
        }
    }
    // The side panel's plates (the screen writes on them).
    let pal = CAVERNS[(b.level.saturating_sub(1) as usize) % CAVERNS.len()];
    for (y, h) in [(8, 44), (58, 44), (108, 44)] {
        out.shade_rect(PANEL_X, y, 72, h, 0x05060E, 170);
        out.rect(PANEL_X, y, 72, 1, mix(pal[3], 0x000000, 120));
        out.rect(PANEL_X, y + h - 1, 72, 1, 0x101220);
    }
    // The level's progress or the time left, as a bar on the middle plate.
    let (fill, colour) = match b.mode {
        super::board::Mode::Journey => (
            b.progress as f32 / super::board::goal(b.level) as f32,
            pal[3],
        ),
        super::board::Mode::Rush => {
            let left =
                b.time_left as f32 / (super::board::RUSH_SECONDS * super::board::RATE) as f32;
            let colour = if b.seconds_left() <= 10 && (frame / 4).is_multiple_of(2) {
                0xFF5A4A
            } else {
                0x6AE0FF
            };
            (left, colour)
        }
    };
    out.rect(PANEL_X + 6, 92, 60, 5, 0x0A0C18);
    let w = (60. * fill.clamp(0., 1.)) as i32;
    out.rect(PANEL_X + 6, 92, w, 5, colour);
    out.rect(PANEL_X + 6, 92, w, 1, mix(0xFFFFFF, colour, 120));

    // The hint glows under its two shards.
    if let Some((h1, h2)) = b.hint {
        let t = 60 + ((frame % 16) as i32 - 8).abs() * 14;
        for (r, c) in [h1, h2] {
            out.shade_rect(
                bx + c as i32 * CELL,
                by + r as i32 * CELL,
                CELL,
                CELL,
                0xFFF2A0,
                t,
            );
        }
    }
    // The shards: falling ones are clipped at the board's top.
    let pulse = (frame % 20) as i32;
    for r in 0..SIZE {
        for c in 0..SIZE {
            let Some(s) = b.cells[r][c] else { continue };
            let (ox, oy) = b.offset(r, c);
            let mut x = bx + c as i32 * CELL + 1 + ox;
            let mut y = by + r as i32 * CELL + 1 + oy;
            if y + GEM as i32 <= by {
                continue;
            }
            if b.picked == Some((r, c)) {
                // Picked: it hovers a little.
                y -= if (frame / 4).is_multiple_of(2) { 1 } else { 2 };
                x += 0;
            }
            let (white, radius) = match b.phase {
                Phase::Clear { step } if b.doomed[r][c] => {
                    let step = i32::from(step);
                    let white = (step * 70).min(230);
                    let left = i32::from(CLEAR_STEPS) - step;
                    (white, (step > 3).then_some(left as f32 * 1.6))
                }
                _ => (0, None),
            };
            let cx = x as f32 + 8.;
            let cy = y as f32 + 8.;
            match s.power {
                Power::Prism => {
                    let turn = (frame as usize / 2) % art.prisms.len();
                    out.glow(cx, cy, 11., 0x6060A0, 120);
                    clip_sprite(out, &art.prisms[turn], x, y, white, radius, by);
                }
                Power::Flare => {
                    let t = 90 + (pulse - 10).abs() * 10;
                    out.glow(cx, cy, 12., COLOURS[usize::from(s.kind)][3], t);
                    clip_sprite(
                        out,
                        &art.shards[usize::from(s.kind)],
                        x,
                        y,
                        white,
                        radius,
                        by,
                    );
                    // A spark at its heart.
                    let spark = if (frame / 3).is_multiple_of(2) {
                        0xFFFFFF
                    } else {
                        0xFFF2A0
                    };
                    for (dx, dy) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
                        if y + 7 + dy >= by {
                            out.set(x + 7 + dx, y + 7 + dy, spark);
                        }
                    }
                }
                Power::None => clip_sprite(
                    out,
                    &art.shards[usize::from(s.kind)],
                    x,
                    y,
                    white,
                    radius,
                    by,
                ),
            }
        }
    }
    // Sparks.
    for s in &b.sparks {
        let c = if s.kind >= KINDS {
            hue((frame * 20 + u32::from(s.life) * 30) as f32)
        } else {
            COLOURS[usize::from(s.kind)][3]
        };
        let (x, y) = (bx + s.x as i32, by + s.y as i32);
        out.set(x, y, 0xFFFFFF);
        out.add(x + 1, y, c, 200);
        out.add(x - 1, y, c, 200);
        out.add(x, y + 1, c, 200);
        out.add(x, y - 1, c, 200);
    }
    // The cursor, the picked shard's aim.
    if extras.cursor && !b.over {
        let (r, c) = b.cursor;
        let bright = if pulse < 10 { 0xFFFFFF } else { 0xFFE07A };
        match b.picked {
            Some(p) => {
                let (pr, pc) = p;
                bracket(
                    out,
                    bx + pc as i32 * CELL - 1,
                    by + pr as i32 * CELL - 1,
                    CELL + 2,
                    0xFFE07A,
                );
                if let Some(t) = super::board::neighbour(p, b.aim) {
                    let aim = if pulse < 10 { 0x7AE8FF } else { 0xFFFFFF };
                    out.shade_rect(
                        bx + t.1 as i32 * CELL,
                        by + t.0 as i32 * CELL,
                        CELL,
                        CELL,
                        0x7AE8FF,
                        50,
                    );
                    bracket(
                        out,
                        bx + t.1 as i32 * CELL,
                        by + t.0 as i32 * CELL,
                        CELL,
                        aim,
                    );
                    arrow(out, p, t, 0xFFE07A);
                }
            }
            None => bracket(
                out,
                bx + c as i32 * CELL - 1,
                by + r as i32 * CELL - 1,
                CELL + 2,
                bright,
            ),
        }
    }
    if b.over {
        out.shade_rect(bx, by, side, side, 0x000000, 110);
    }
}

fn clip_sprite(
    out: &mut Pixels,
    s: &Sprite,
    x: i32,
    y: i32,
    white: i32,
    radius: Option<f32>,
    top: i32,
) {
    if y >= top {
        out.sprite(s, x, y, white, radius);
        return;
    }
    // Partly above the board: only the rows inside it.
    let skip = (top - y) as usize;
    let cut = Sprite {
        w: s.w,
        h: s.h - skip.min(s.h),
        px: s.px[skip.min(s.h) * s.w..].to_vec(),
    };
    out.sprite(&cut, x, top, white, radius);
}

/// The title: a cavern with shards drifting down past a large cluster of crystals.
pub fn paint_title(art: &Art, frame: u32, out: &mut Pixels) {
    cavern(2, frame, out);
    // Shards falling slowly behind.
    for k in 0..12u32 {
        let kind = (hash(k as i32, 1, 3) % u32::from(KINDS)) as usize;
        let x = (hash(k as i32, 2, 5) % (W as u32 - 16)) as i32;
        let speed = 1 + (k % 3) as i32;
        let y = ((frame as i32 * speed / 2 + (hash(k as i32, 4, 9) % 300) as i32)
            % (H as i32 + 32))
            - 24;
        if x > 120 {
            continue;
        }
        let s = &art.shards[kind];
        for sy in 0..s.h {
            for sx in 0..s.w {
                if let Some(c) = s.px[sy * s.w + sx] {
                    out.blend(x + sx as i32, y + sy as i32, c, 110);
                }
            }
        }
    }
    // The cluster: one of each kind in a ring around a Prism, glowing.
    let (cx, cy) = (44, 80);
    out.glow(cx as f32 + 8., cy as f32 + 8., 46., 0x403070, 120);
    for k in 0..KINDS {
        let a = f32::from(k) / f32::from(KINDS) * std::f32::consts::TAU + frame as f32 * 0.02;
        let x = cx + (a.cos() * 30.) as i32;
        let y = cy + (a.sin() * 26.) as i32;
        out.glow(
            x as f32 + 8.,
            y as f32 + 8.,
            10.,
            COLOURS[usize::from(k)][3],
            70,
        );
        out.sprite(&art.shards[usize::from(k)], x, y, 0, None);
    }
    let turn = (frame as usize / 2) % art.prisms.len();
    out.sprite(&art.prisms[turn], cx, cy, 0, None);
}
