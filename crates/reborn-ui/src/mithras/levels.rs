//! Tears of Mithras' five battles: each field as text, one character a tile, and its waves.
//!
//! `.` grass and `:` sand take a unit; `#` road and `=` bridge carry the Greeks from `S` to the
//! temple `A` (two tiles square); `~` water, `^` cliff, `T` cypress, `o` olive bush and `I` a fallen
//! column are scenery.
use super::game::FoeKind;

pub const COLS: usize = 15;
pub const ROWS: usize = 10;

/// What a field looks like: grass and trees, a coast, a mountain pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Meadow,
    Coast,
    Pass,
    Isles,
    Plain,
}

pub struct Level {
    pub name: &'static str,
    /// One line under the name on the battle list.
    pub line: &'static str,
    pub look: Look,
    pub field: [&'static str; ROWS],
    pub waves: usize,
    pub darics: u32,
}

pub const LEVELS: [Level; 5] = [
    Level {
        name: "Sardis Road",
        line: "Raiders on the royal road",
        look: Look::Meadow,
        field: [
            "..T....T.....T.",
            "S#####.......o.",
            ".....#..T......",
            ".T...#..######.",
            ".....#..#....#.",
            "..o..####....#.",
            "..........T..#.",
            ".T...........#.",
            "..AA##########.",
            "..AA.....T...o.",
        ],
        waves: 8,
        darics: 120,
    },
    Level {
        name: "Marathon",
        line: "The plain beside the bay",
        look: Look::Coast,
        field: [
            "..T..o....T..T.",
            "S######.....o..",
            "......#..T.....",
            ".o....#....I...",
            "......#######..",
            "..T.........#..",
            ".AA##########..",
            ".AA:::::::::o::",
            "::~~~~~~~~~~~~~",
            "~~~~~~~~~~~~~~~",
        ],
        waves: 10,
        darics: 140,
    },
    Level {
        name: "Thermopylae",
        line: "The hot gates by the sea",
        look: Look::Pass,
        field: [
            "^^^^^^^^^^^^^^^",
            "^^^..^^^^..^^^^",
            "S###########...",
            "..o........#..I",
            "...#########...",
            "...#.....T.....",
            "...###########.",
            "::::::::::::.AA",
            "~~~~~~~~~~~~:AA",
            "~~~~~~~~~~~~~~~",
        ],
        waves: 10,
        darics: 160,
    },
    Level {
        name: "Salamis",
        line: "Bridges over the strait",
        look: Look::Isles,
        field: [
            "~~~~~~::..~~~~~",
            "S##===##......~",
            "~:..~~:#.T..:~~",
            "~:.o.~:#.....~~",
            "~~:..~:#####::~",
            "~~~~~~~~~~~=~~~",
            "~::.....:..#..~",
            "~:..AA=#####.:~",
            "~:o.AA~~~~~..:~",
            "~~~~~~~~~~~~~~~",
        ],
        waves: 12,
        darics: 180,
    },
    Level {
        name: "Plataea",
        line: "The last stand of the year",
        look: Look::Plain,
        field: [
            "S###########...",
            "..o..T.....#.T.",
            "...........#...",
            "..##########...",
            "..#....o......T",
            "..#.T....I.....",
            "..############.",
            ".T...........#.",
            "..o.......AA.#.",
            "..........AA##.",
        ],
        waves: 12,
        darics: 200,
    },
];

/// One Greek to send: who, and how many ticks after the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spawn {
    pub kind: FoeKind,
    pub wait: u16,
}

/// Wave `n` (from 0) of battle `level`: more and stronger Greeks each wave, champions at the end.
pub fn wave(level: usize, n: usize) -> Vec<Spawn> {
    let last = n + 1 == LEVELS[level].waves;
    let mut out = vec![];
    let mut push = |kind: FoeKind, count: usize, wait: u16| {
        for i in 0..count {
            out.push(Spawn {
                kind,
                wait: if i == 0 { 50 } else { wait },
            });
        }
    };
    let grow = n + level;
    push(FoeKind::Peltast, 5 + grow / 2, 20);
    if n >= 1 {
        push(FoeKind::Hoplite, 1 + grow / 2, 26);
    }
    if n >= 3 || level >= 2 {
        push(FoeKind::Rider, grow / 3 + usize::from(n >= 3), 16);
    }
    if n >= 2 && n % 3 == 2 || n >= 6 {
        push(FoeKind::Phalanx, 1 + grow / 5, 46);
    }
    if last {
        push(FoeKind::Hoplite, 2 + level, 22);
        push(FoeKind::Spartan, 1 + level / 2, 60);
    } else if level >= 3 && n >= 5 && n % 4 == 1 {
        push(FoeKind::Spartan, 1, 60);
    }
    out
}
