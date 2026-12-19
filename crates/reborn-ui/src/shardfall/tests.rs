use super::board::*;
use super::*;

/// A board settled and still, its cells set from rows of kind digits ('P' a Prism, 'F' a Flare
/// of kind 0).
fn board(rows: [&str; SIZE]) -> Board {
    let mut b = Board::new(Mode::Journey, 7);
    for (r, row) in rows.iter().enumerate() {
        for (c, ch) in row.chars().enumerate() {
            b.cells[r][c] = Some(match ch {
                'P' => Shard {
                    power: Power::Prism,
                    ..Shard::new(0)
                },
                'F' => Shard {
                    power: Power::Flare,
                    ..Shard::new(0)
                },
                d => Shard::new(d.to_digit(10).unwrap_or(0) as u8),
            });
        }
    }
    b.phase = Phase::Still;
    b
}

/// Rows with no line, for the parts a test does not set.
const PLAIN: [&str; SIZE] = [
    "12341234", "34123412", "56565656", "12341234", "34123412", "65656565", "12341234", "34123412",
];

fn run(b: &mut Board) {
    for _ in 0..600 {
        b.step();
        if b.phase == Phase::Still && b.sparks.is_empty() && b.popups.is_empty() {
            return;
        }
    }
}

#[test]
fn a_fresh_deal_has_no_line_and_a_trade() {
    for seed in 1..40 {
        let b = Board::new(Mode::Journey, seed);
        assert!(find_lines(&b.cells).is_empty(), "seed {seed}");
        assert!(find_move(&b.cells).is_some(), "seed {seed}");
    }
}

#[test]
fn the_plain_rows_have_no_line() {
    let b = board(PLAIN);
    assert!(find_lines(&b.cells).is_empty());
}

#[test]
fn a_trade_that_lines_up_three_shatters_them_and_scores() {
    let mut rows = PLAIN;
    rows[0] = "00134123";
    rows[1] = "34023412";
    let mut b = board(rows);
    // (1,2) holds a 0: traded up with (0,2) the top row reads 0 0 0.
    b.cursor = (1, 2);
    assert!(b.pick());
    b.aim_at(3);
    assert!(b.trade());
    run(&mut b);
    assert!(b.score > 0);
    assert!(b.shattered >= 3);
    assert!(find_lines(&b.cells).is_empty());
    assert!(
        b.cells.iter().flatten().all(Option::is_some),
        "the board is full again"
    );
}

#[test]
fn a_trade_that_lines_up_nothing_goes_back() {
    let mut b = board(PLAIN);
    let before = b.cells;
    b.cursor = (0, 0);
    assert!(b.pick());
    b.aim_at(0);
    assert!(b.trade());
    run(&mut b);
    assert_eq!(b.score, 0);
    for (now, was) in b.cells.iter().flatten().zip(before.iter().flatten()) {
        assert_eq!(now.map(|s| s.kind), was.map(|s| s.kind));
    }
}

#[test]
fn four_in_a_line_leave_a_flare_where_the_shard_was_traded_in() {
    let mut rows = PLAIN;
    rows[0] = "00104123";
    rows[1] = "34023412";
    // Top row after trading (1,2) up: 0 0 0 0 at columns 0..4? Column 3 must be 0 too.
    rows[0] = "00104123";
    let mut b = board(rows);
    b.cells[0][3] = Some(Shard::new(0));
    b.cursor = (1, 2);
    b.pick();
    b.aim_at(3);
    b.trade();
    // Through the trade and the shattering, before anything falls far.
    for _ in 0..40 {
        b.step();
        if b.phase == Phase::Fall {
            break;
        }
    }
    let flares = b
        .cells
        .iter()
        .flatten()
        .flatten()
        .filter(|s| s.power == Power::Flare)
        .count();
    assert_eq!(flares, 1);
}

#[test]
fn a_prism_traded_shatters_every_shard_of_that_kind() {
    let mut rows = PLAIN;
    rows[7] = "P4123412";
    let mut b = board(rows);
    let ones = b
        .cells
        .iter()
        .flatten()
        .flatten()
        .filter(|s| s.kind == 4 && s.power == Power::None)
        .count() as u32;
    b.cursor = (7, 0);
    b.pick();
    b.aim_at(0);
    b.trade();
    run(&mut b);
    // Every 4 and the Prism shattered.
    assert!(b.shattered > ones);
}

#[test]
fn a_rush_ends_when_its_time_runs_out() {
    let mut b = Board::new(Mode::Rush, 3);
    for _ in 0..(RUSH_SECONDS * RATE + 200) {
        b.step();
    }
    assert!(b.over);
    assert_eq!(b.seconds_left(), 0);
}

#[test]
fn the_wheel_walks_the_cursor_and_wraps() {
    let mut b = board(PLAIN);
    b.cursor = (0, 0);
    b.move_cursor(-1);
    assert_eq!(b.cursor, (7, 7));
    b.move_cursor(2);
    assert_eq!(b.cursor, (0, 1));
    b.move_row(false);
    assert_eq!(b.cursor, (7, 1));
}

#[test]
fn a_corner_shard_aims_only_at_neighbours_on_the_board() {
    let mut b = board(PLAIN);
    b.cursor = (0, 0);
    b.pick();
    for _ in 0..8 {
        b.turn_aim(1);
        assert!(neighbour((0, 0), b.aim).is_some());
    }
}

#[test]
fn records_keep_the_five_best_in_order() {
    let mut r = Records::default();
    for p in [50, 400, 10, 300, 200, 100, 600] {
        r.record(
            Mode::Rush,
            Score {
                points: p,
                level: 1,
            },
        );
    }
    let kept: Vec<u32> = r.rush.iter().map(|s| s.points).collect();
    assert_eq!(kept, vec![600, 400, 300, 200, 100]);
    assert_eq!(
        r.record(
            Mode::Rush,
            Score {
                points: 5,
                level: 1
            }
        ),
        None
    );
    let back = Records::parse(&r.to_json());
    assert_eq!(back, r);
    assert!(Records::parse("").sound, "sound is on until turned off");
}

#[test]
fn the_screen_picks_trades_pauses_and_leaves_a_journey_to_continue() {
    let mut g = Shardfall {
        seed: 9,
        ..Default::default()
    };
    // Title: Journey is the first row.
    assert!(g.act(Action::Select));
    assert!(g.board.is_some());
    for _ in 0..200 {
        if let Some(b) = &mut g.board {
            b.step();
        }
    }
    assert!(g.board.as_ref().is_some_and(Board::still));
    // A hint, then Back pauses and Leave goes to the title.
    g.act(Action::PlayPause);
    assert!(g.board.as_ref().is_some_and(|b| b.hint.is_some()));
    if let Some(b) = &mut g.board {
        b.score = 120;
    }
    g.act(Action::Back);
    assert_eq!(g.menu, Menu::Pause(0));
    for _ in 0..4 {
        g.act(Action::WheelClockwise(1));
    }
    g.act(Action::Select);
    assert!(g.board.is_none());
    assert!(g.kept.is_some());
    assert!(g.title_rows()[0].1.starts_with("Continue"));
    g.paint();
    assert_eq!(g.picture.len(), paint::OUT_W * paint::OUT_H * 4);
}
