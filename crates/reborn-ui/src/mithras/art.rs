//! Tears of Mithras' pixel art: every sprite as rows of palette letters, read once into colours.
//! Units and Greeks face right; the painter mirrors them.

/// The palette: one letter a colour, `.` clear.
pub fn colour(c: char) -> Option<u32> {
    Some(match c {
        'k' => 0x160E1C,
        'K' => 0x33263C,
        'w' => 0xF4ECD8,
        'W' => 0xC4B49A,
        'l' => 0xFFFFFF,
        's' => 0xE6A676,
        'S' => 0xAA6A48,
        'h' => 0x3A2418,
        'H' => 0x5E3C26,
        'p' => 0x6A2C8E,
        'P' => 0x9A5AC8,
        'q' => 0x3E1858,
        'y' => 0xF2C440,
        'Y' => 0xB07C20,
        'r' => 0xCC3A34,
        'R' => 0x7C1E24,
        'b' => 0xD49444,
        'B' => 0x8C5A24,
        'n' => 0xF6DA9A,
        'g' => 0xC0C8D0,
        'G' => 0x6A7280,
        'o' => 0x8E5C30,
        'O' => 0x56341E,
        'u' => 0x3A5CC0,
        'U' => 0x7CA4EC,
        'v' => 0x223478,
        't' => 0x2C9488,
        'T' => 0x18564E,
        'f' => 0xF88A20,
        'F' => 0xFFF2A0,
        'x' => 0xE04818,
        'e' => 0x5EA03C,
        'E' => 0x386A28,
        'c' => 0xE2D4B4,
        'C' => 0xA6967A,
        'd' => 0x64544A,
        'D' => 0x3E342E,
        'm' => 0x94522E,
        'M' => 0x5E301C,
        'a' => 0xD8C090,
        _ => return None,
    })
}

pub struct Sprite {
    pub w: usize,
    pub h: usize,
    /// Row by row; None is clear.
    pub px: Vec<Option<u32>>,
}

impl Sprite {
    pub fn parse(rows: &[&str]) -> Self {
        let w = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0);
        let mut px = Vec::with_capacity(w * rows.len());
        for r in rows {
            let mut n = 0;
            for c in r.chars() {
                px.push(colour(c));
                n += 1;
            }
            px.extend(std::iter::repeat_n(None, w - n));
        }
        Self {
            w,
            h: rows.len(),
            px,
        }
    }
    /// The same picture with some colours changed (`from` letters to `to` letters).
    pub fn recolour(&self, from: &str, to: &str) -> Self {
        let pairs: Vec<(u32, u32)> = from
            .chars()
            .zip(to.chars())
            .filter_map(|(a, b)| Some((colour(a)?, colour(b)?)))
            .collect();
        Self {
            w: self.w,
            h: self.h,
            px: self
                .px
                .iter()
                .map(|p| p.map(|c| pairs.iter().find(|(a, _)| *a == c).map_or(c, |(_, b)| *b)))
                .collect(),
        }
    }
}

// ------------------------------------------------------------------------------- Persian units

pub const ARCHER: [&str; 16] = [
    "................",
    "......kkkk......",
    ".....kPPPPk.....",
    "....kPPpppqk..k.",
    "...kkyyyyyyk.kYk",
    "....khsssSk..k.Yk",
    "....khskssk..kw.Yk",
    "....khhshhk..kw.Yk",
    "...kkkhhhkkkkkw.Yk",
    "..kOkpPPPpsssw..Yk",
    "..kOkpPyPpkk.kw.Yk",
    "..kOkpPyPpk..kw.Yk",
    "...kkpPyPpk..k.Yk.",
    "....kpPyPpk..kYk..",
    "....kqyyyqk...k...",
    ".....kk.kk........",
];

pub const ARCHER_DRAW: [&str; 16] = [
    "................",
    "......kkkk......",
    ".....kPPPPk.....",
    "....kPPpppqk...k",
    "...kkyyyyyyk..kY",
    "....khsssSk..k.Y",
    "....khskssk.k..Y",
    "....khhshhkkw..Y",
    "...kkkhhhkksssoY",
    "..kOkpPPPpk.kw.Y",
    "..kOkpPyPpk...kY",
    "..kOkpPyPpk....Y",
    "...kkpPyPpk...kY",
    "....kpPyPpk..kY.",
    "....kqyyyqk..k..",
    ".....kk.kk......",
];

pub const IMMORTAL: [&str; 16] = [
    "............kgk.",
    "............kgk.",
    ".....kkkkk..kGk.",
    "....kwwwwWk..o..",
    "....kyyyyyk..o..",
    "....khsssSk..o..",
    "....khskssk..o..",
    "....khhhhhk..o..",
    "..kkkkhhhkkkkso.",
    ".kooOkuyyyuksok.",
    ".kOooktyuytk.o..",
    ".kooOkuyyyuk.o..",
    ".kOookTyuyTk.o..",
    ".kkkkkuyyyuk.o..",
    "....kuuyyyuukyy.",
    ".....kk..kk..yy.",
];

pub const IMMORTAL_STRIKE: [&str; 16] = [
    "................",
    "................",
    ".....kkkkk......",
    "....kwwwwWk.....",
    "....kyyyyyk.....",
    "....khsssSk.....",
    "....khskssk.....",
    "....khhhhhk.....",
    "..kkkkhhhkkkk...",
    ".kooOkuyyyusssooooogk",
    ".kOooktyuytkkkkkkkGk.",
    ".kooOkuyyyuk.........",
    ".kOookTyuyTk.........",
    ".kkkkkuyyyuk.........",
    "....kuuyyyuuk........",
    ".....kk..kk..........",
];

pub const CHARIOT: [&str; 16] = [
    "................",
    "..kkk...........",
    ".kPPPk..........",
    ".kyyyk......kk..",
    ".kssSk.....kmmk.",
    ".khhhk....kmMmmk",
    "kkpPpkk..kmmkkkk",
    "kypPPpyk.kmmk...",
    "koooooookmmmk...",
    "kyoyoyoykmmmmmk.",
    "kooooooookmmmmmk",
    ".kkkkkkk.kMmmmMk",
    "kOOOk...kMk.kMk.",
    "kOyOkggg.kMk.kMk",
    "gkOkgg....k...k.",
    ".kkk............",
];

pub const MAGUS: [&str; 16] = [
    "......kk........",
    ".....kwwk.......",
    ".....kwwk.......",
    "....kwwwWk......",
    "....kyyyyk......",
    "....ksksSk...kk.",
    "....kssssk..kfFk",
    "....kwwwwk..kFfk",
    "...kkwwwwkk..kk.",
    "..kwwwwwwWWkkYyk",
    "..kwWwwwwWsskyk.",
    "..kwWwyywWk.kk..",
    "..kwWwyywWWk....",
    "..kwWwyywWWk....",
    "..kkwWwwwWkk....",
    "...kkkkkkkk.....",
];

/// The magus' bowl of fire, flickering: drawn over the bowl.
pub const FLAME: [[&str; 4]; 2] = [
    ["..f.", ".fFk", "kfFf", ".kk."],
    [".f..", "kFf.", "fFfk", ".kk."],
];

// ---------------------------------------------------------------------------------------- Greeks

/// Each Greek's two strides: the body, then its legs for the second stride.
pub const PELTAST: [&str; 14] = [
    "......kkk.......",
    ".....krrrk......",
    ".....krRrrk.....",
    "....kSssk.k.....",
    "....khssk.......",
    ".....kSk..kg....",
    "...kkrrrkkko....",
    "..kbBkrrrsko....",
    "..kbBkRrrkko....",
    "..kbBkkrrk.o....",
    "...kkkWwwk.o....",
    ".....kSkSk......",
    ".....kSkkSk.....",
    "....kk...kk.....",
];
pub const PELTAST_STRIDE: [&str; 2] = [".....kSSk.......", ".....kkkk......."];

pub const HOPLITE: [&str; 14] = [
    "....krrrrk......",
    "...krrRRrrk.....",
    ".....kbbbk..kg..",
    "....kbnbbBk.kg..",
    "....kbkSsBk..o..",
    "....kbbBsBk..o..",
    "..kkkkbBkkk..o..",
    ".kbnbbkwwWkkso..",
    "kbnbbbBkwWk.ko..",
    "kbbyybBkwWk..o..",
    "kbbbbbBkwWk..o..",
    ".kBbbBkbkbk..o..",
    "..kkkk.bk.bk....",
    ".......kk.kk....",
];
pub const HOPLITE_STRIDE: [&str; 2] = ["......kbkbk.....", "......kk.kk....."];

pub const RIDER: [&str; 14] = [
    "....kkkk........",
    "...kaaaak.......",
    "....kssk........",
    "....kSsk..kg....",
    "...kuuUkkko.....",
    "...kuUUsso......",
    "..kkkuuuko......",
    ".kkwkkuukkkk....",
    "kmMkmmmmmmmmkk..",
    "kMk.kmmmmmmmmmk.",
    ".k..kmmmmmmmkMmk",
    "....kMk...kMk.kk",
    "....kMk...kMk...",
    "....kk....kk....",
];
pub const RIDER_STRIDE: [&str; 2] = ["...kMk.....kMk..", "..kk.......kk..."];

pub const PHALANX: [&str; 14] = [
    "..g...g...g...g.",
    "..o.k.o.k.o.k.o.",
    "..okrkokrkokrko.",
    "..kbbkkbbkkbbk..",
    ".kbnBkbnBkbnBk..",
    "kbnbbbbnbbbnbbk.",
    "kbbybbbbybbbbybk",
    "kbyyybbyyybbyyyk",
    "kbbybbbbybbbbybk",
    "kBbbbBbbbbBbbbBk",
    ".kBBkkBBkkBBkBk.",
    "..kbk.kbk.kbk...",
    "..kbk.kbk.kbk...",
    "..kk..kk..kk....",
];
pub const PHALANX_STRIDE: [&str; 2] = ["..kbkkbk.kbkbk..", "..kk.kk..kk.kk.."];

pub const SPARTAN: [&str; 14] = [
    "..krrrrrrrk.....",
    "...kkbbbkk...kg.",
    "....kbnbBk...kg.",
    "....kbkSsBk...o.",
    "....kbbhhBk...o.",
    "..kkkRbBhkkk..o.",
    ".kbbbbkrrRRkkso.",
    "kbnbbbBkrrRRkko.",
    "kbbbybBkrrRRk.o.",
    "kbbyBybkrrRRk.o.",
    "kbybbbykrrRRk.o.",
    ".kBbbBkbkbRRk.o.",
    "..kkkk.bk.bkk...",
    ".......kk.kk....",
];
pub const SPARTAN_STRIDE: [&str; 2] = ["......kbkbk.....", "......kk.kk....."];

// ------------------------------------------------------------------------------------- scenery

pub const CYPRESS: [&str; 16] = [
    ".......k........",
    "......kEk.......",
    "......kek.......",
    ".....kEeEk......",
    ".....keEek......",
    ".....kEeEek.....",
    "....kEeeEek.....",
    "....keEeeEk.....",
    "....kEeEeEk.....",
    "....keEeEek.....",
    "....kEeEeEk.....",
    ".....kEeEk......",
    ".....kEEEk......",
    "......kOk.......",
    "......kOk.......",
    ".....kkkkk......",
];

pub const OLIVE: [&str; 16] = [
    "................",
    "................",
    "................",
    "....kkk.kkk.....",
    "...kCeCkeCek....",
    "..kCeCeCeCeCk...",
    "..keCeCeEeCek...",
    ".kCeEeCeCeEeCk..",
    ".keCeCeEeCeCek..",
    "..kEeCeCeEeEk...",
    "...kkEkOkEkk....",
    ".....kkOkk......",
    "......kOk.......",
    "......kOk.......",
    ".....kOOOk......",
    "................",
];

pub const COLUMN: [&str; 16] = [
    "................",
    "................",
    "....kkkkkk......",
    "...kccccccK.....",
    "...kkcCcCkk.....",
    "....kcCcCk......",
    "....kcCcCk......",
    "....kcCcCk......",
    "....kcCcCk..kk..",
    "....kcCcCk.kcCk.",
    "....kcCcCk.kCdk.",
    "....kcCcCkkcCdk.",
    "...kccccccK.kk..",
    "..kCCCCCCCCk....",
    "...kkkkkkkk.....",
    "................",
];

/// The fire temple, two tiles square: stairs, four columns, a stepped crown and the altar's fire.
pub const TEMPLE: [&str; 32] = [
    "................................",
    "................................",
    "................................",
    "................................",
    "................................",
    "...........kkkkkkkkkk...........",
    "..........kyYyYyYyYyYk..........",
    ".........kkkkkkkkkkkkkk.........",
    "........kccccccccccccccK........",
    ".......kccCcccCccCcccCccK.......",
    "......kkkkkkkkkkkkkkkkkkkk......",
    ".....kccccccccccccccccccccK.....",
    "....kkdddddddddddddddddddddk....",
    "....kcWkkcWkkcWkkcWkkcWkkcWk....",
    "....kcCkkcCkkcCkkcCkkcCkkcCk....",
    "....kcCkdcCkdcCkdcCkdcCkdcCk....",
    "....kcCkdcCkdcCkdcCkdcCkdcCk....",
    "....kcCkdcCkdcCkdcCkdcCkdcCk....",
    "....kcCkdcCkdcCkdcCkdcCkdcCk....",
    "....kcCkdcCkdcCkdcCkdcCkdcCk....",
    "....kcCkdcCkdcCkdcCkdcCkdcCk....",
    "....kcCkdcCkdcCkdcCkdcCkdcCk....",
    "...kkkkkkkkkkkkkkkkkkkkkkkkkk...",
    "...kccccccccccccccccccccccccK...",
    "..kkCCCCCCCCCCCCCCCCCCCCCCCCKk..",
    "..kcccccccccccccccccccccccccccK.",
    ".kkCCCCCCCCCCCCCCCCCCCCCCCCCCCKk",
    ".kcccccccccccccccccccccccccccccK",
    "kkCCCCCCCCCCCCCCCCCCCCCCCCCCCCCK",
    "kdddddddddddddddddddddddddddddddk",
    ".kkkkkkkkkkkkkkkkkkkkkkkkkkkkkk.",
    "................................",
];

/// The temple's fire in three flickers, 8 wide, set on its crown.
pub const TEMPLE_FIRE: [[&str; 9]; 3] = [
    [
        "...f....", "...ff...", "..fFf...", "..fFFf..", ".fFlFf..", ".fFFFfx.", "xfFlFfx.",
        ".xfFfx..", "..xxx...",
    ],
    [
        "....f...", "...ff...", "...fFf..", "..fFFf..", "..fFlFf.", ".xfFFFf.", ".xfFlFfx",
        "..xfFfx.", "...xxx..",
    ],
    [
        "........", "..f.f...", "..fFf...", ".fFFff..", ".fFlFf..", "xfFFFfx.", "xfFlFfx.",
        ".xfFfx..", "..xxx...",
    ],
];

pub const COIN: [&str; 7] = [
    ".kkkk.", "kyyyYk", "kyFyYk", "kyyyYk", "kyyYYk", "kYYYYk", ".kkkk.",
];

/// Digits 3 wide and 5 high, for the darics that fly up.
pub const DIGITS: [[&str; 5]; 10] = [
    ["###", "#.#", "#.#", "#.#", "###"],
    [".#.", "##.", ".#.", ".#.", "###"],
    ["###", "..#", "###", "#..", "###"],
    ["###", "..#", ".##", "..#", "###"],
    ["#.#", "#.#", "###", "..#", "..#"],
    ["###", "#..", "###", "..#", "###"],
    ["###", "#..", "###", "#.#", "###"],
    ["###", "..#", ".#.", ".#.", ".#."],
    ["###", "#.#", "###", "#.#", "###"],
    ["###", "#.#", "###", "..#", "###"],
];
