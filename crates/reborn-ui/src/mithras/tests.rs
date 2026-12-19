use super::game::*;
use super::levels::*;
use super::*;

#[test]
fn every_road_leads_from_the_edge_to_its_temple() {
    for (i, level) in LEVELS.iter().enumerate() {
        let field = Field::parse(&level.field).unwrap_or_else(|| panic!("level {i}'s road"));
        assert!(
            field.length > 200.,
            "{} is too short: {}",
            level.name,
            field.length
        );
        let spots = Battle::new(i).spots().len();
        assert!(spots >= 30, "{} has room for {spots} units", level.name);
        for n in 0..level.waves {
            assert!(!wave(i, n).is_empty());
        }
        let last = wave(i, level.waves - 1);
        assert!(last.iter().any(|s| s.kind == FoeKind::Spartan));
    }
}

fn run(b: &mut Battle, limit: u32) {
    for _ in 0..limit {
        if b.outcome.is_some() {
            return;
        }
        if !b.fighting() {
            b.send_wave();
        }
        b.step();
    }
}

#[test]
fn an_empty_field_loses_the_fire() {
    let mut b = Battle::new(0);
    run(&mut b, 200_000);
    assert_eq!(b.outcome, Some(Outcome::Lost));
    assert_eq!(b.embers, 0);
}

/// A plain player: spends darics between waves on the free tile nearest the road's middle,
/// mixing units, and trains what is there once the field fills.
fn play(level: usize) -> Battle {
    let mut b = Battle::new(level);
    let road: Vec<(f32, f32)> = (0..40)
        .map(|i| {
            let (x, y, _) = b.field.point(b.field.length * i as f32 / 40.);
            (x, y)
        })
        .collect();
    let near_road = |b: &Battle, (c, r): (usize, usize)| {
        let (x, y) = (c as f32 * 16. + 8., r as f32 * 16. + 8.);
        road.iter()
            .filter(|(rx, ry)| (rx - x).powi(2) + (ry - y).powi(2) < 40. * 40.)
            .count()
            + usize::from(b.unit_at((c, r)).is_none())
    };
    let mut turn = 0;
    for _ in 0..400_000 {
        if b.outcome.is_some() {
            break;
        }
        if !b.fighting() {
            loop {
                let kind = [
                    UnitKind::Archer,
                    UnitKind::Immortal,
                    UnitKind::Archer,
                    UnitKind::Magus,
                    UnitKind::Chariot,
                ][turn % 5];
                let mut spots = b.spots();
                spots.retain(|&s| b.unit_at(s).is_none());
                spots.sort_by_key(|&s| std::cmp::Reverse(near_road(&b, s)));
                if let Some(&spot) = spots.first().filter(|_| b.darics >= kind.cost()) {
                    b.cursor = spot;
                    b.build(kind);
                    turn += 1;
                } else if let Some(i) = (0..b.units.len()).find(|&i| {
                    b.units[i]
                        .kind
                        .upgrade(b.units[i].rank)
                        .is_some_and(|p| p <= b.darics)
                        && b.darics > 120
                }) {
                    b.upgrade(i);
                } else {
                    break;
                }
            }
            b.send_wave();
        }
        if b.sun_ready() {
            if let Some(f) = b.foes.iter().max_by(|a, z| a.along.total_cmp(&z.along)) {
                b.cursor = ((f.x / 16.) as usize, (f.y / 16.) as usize);
                b.call_sun();
            }
        }
        b.step();
    }
    b
}

#[test]
fn a_plain_player_can_win_every_battle() {
    for (level, spec) in LEVELS.iter().enumerate() {
        let b = play(level);
        assert_eq!(
            b.outcome,
            Some(Outcome::Won),
            "{} lost at wave {}",
            spec.name,
            b.wave
        );
    }
}

#[test]
fn building_upgrading_and_selling_trade_darics() {
    let mut b = Battle::new(0);
    b.cursor = b.spots()[0];
    let start = b.darics;
    assert!(b.build(UnitKind::Archer));
    assert_eq!(b.darics, start - 40);
    assert!(!b.build(UnitKind::Archer), "one unit a tile");
    b.darics = 500;
    assert!(b.upgrade(0) && b.upgrade(0) && !b.upgrade(0));
    assert_eq!(b.units[0].rank, 2);
    let spent = b.units[0].spent;
    b.sell(0);
    assert_eq!(b.darics, 500 - (spent - 40) + spent * 3 / 5);
    assert!(b.units.is_empty());
}

#[test]
fn the_cursor_walks_only_where_units_can_stand() {
    let mut b = Battle::new(2);
    for _ in 0..200 {
        b.move_cursor(1);
        let (c, r) = b.cursor;
        assert!(b.field.ground[r][c].buildable());
    }
    let before = b.cursor;
    b.move_row(true);
    assert!(b.cursor.1 > before.1 || before.1 == ROWS - 1 || b.cursor == before);
}

#[test]
fn the_sun_fills_with_waves_and_scorches_the_cursor() {
    let mut b = Battle::new(0);
    assert!(!b.call_sun());
    b.sun = SUN_FULL;
    b.send_wave();
    for _ in 0..400 {
        b.step();
    }
    let f = &b.foes[0];
    b.cursor = ((f.x / 16.) as usize, (f.y / 16.) as usize);
    let before: f32 = b.foes.iter().map(|f| f.health).sum();
    assert!(b.call_sun());
    let after: f32 = b.foes.iter().map(|f| f.health.max(0.)).sum();
    assert!(after < before);
    assert!(b.sun < 10, "kills add a little: {}", b.sun);
}

#[test]
fn progress_opens_the_next_battle_and_survives_a_round_trip() {
    let mut p = Progress::parse("not json");
    assert!(p.open(0) && !p.open(1));
    p.record(0, 4200, 3);
    p.record(0, 100, 1);
    assert!(p.open(1) && !p.open(2));
    assert_eq!((p.best[0], p.stars[0]), (4200, 3));
    assert_eq!(Progress::parse(&p.to_json()), p);
}

#[test]
fn controls_place_send_and_pause() {
    let mut g = Mithras::default();
    assert!(g.act(Action::Select), "the first battle opens");
    assert!(g.battle.is_some());
    g.act(Action::Select);
    assert_eq!(g.menu, Menu::Build(0));
    g.act(Action::Select);
    assert_eq!(g.menu, Menu::None);
    assert_eq!(g.battle.as_ref().map(|b| b.units.len()), Some(1));
    g.act(Action::Select);
    assert_eq!(g.menu, Menu::Unit(0));
    g.act(Action::Back);
    g.act(Action::PlayPause);
    assert!(g.running());
    g.act(Action::Back);
    assert_eq!(g.menu, Menu::Pause(0));
    assert!(!g.running(), "a menu holds the battle");
    g.act(Action::Back);
    assert!(g.running());
    g.pause();
    assert!(!g.running());
    let now = Instant::now();
    g.tick(now);
    assert!(g.picture_changed);
    assert_eq!(g.picture.len(), paint::OUT_W * paint::OUT_H * 4);
}

#[test]
fn a_locked_battle_does_not_start() {
    let mut g = Mithras {
        focus: 3,
        ..Default::default()
    };
    g.act(Action::Select);
    assert!(g.battle.is_none());
}

/// `MITHRAS_DUMP=dir cargo test -p reborn-ui dump_pictures -- --ignored` writes the pictures as
/// PPM files, to look at the art.
#[test]
#[ignore]
fn dump_pictures() {
    let dir = std::env::var("MITHRAS_DUMP").unwrap_or_else(|_| "/tmp/mithras".into());
    std::fs::create_dir_all(&dir).unwrap();
    let save = |name: &str, g: &Mithras| {
        let mut ppm = format!("P6 {} {} 255\n", paint::OUT_W, paint::OUT_H).into_bytes();
        for px in g.picture.chunks(4) {
            ppm.extend_from_slice(&px[..3]);
        }
        std::fs::write(format!("{dir}/{name}.ppm"), ppm).unwrap();
    };
    let mut g = Mithras::default();
    g.paint();
    save("title", &g);
    for level in 0..LEVELS.len() {
        let mut b = play(level);
        // Replay to the middle of the fourth wave with the same units.
        let units = std::mem::take(&mut b.units);
        let mut fresh = Battle::new(level);
        fresh.units = units
            .into_iter()
            .map(|mut u| {
                u.rank = u.rank.min(2);
                u
            })
            .collect();
        for _ in 0..3 {
            fresh.send_wave();
            while fresh.fighting() && fresh.outcome.is_none() {
                fresh.step();
            }
        }
        fresh.send_wave();
        for _ in 0..420 {
            fresh.step();
        }
        fresh.cursor = fresh.units.first().map_or(fresh.cursor, |u| (u.col, u.row));
        g.battle = Some(fresh);
        g.ground_for = None;
        g.frame = 7;
        g.paint();
        save(&format!("level{level}"), &g);
    }
}

#[test]
fn games_on_home_holds_snake_and_tears_of_mithras() {
    let s = reborn_core::Settings::default();
    let home: Vec<String> = crate::pages::home_rows(&s, (false, false))
        .into_iter()
        .map(|r| r.key)
        .collect();
    assert!(home.iter().any(|k| k == "games"));
    assert!(!home.iter().any(|k| k == "snake" || k == "mithras"));
    let mut ui = Ui::default();
    let mut m = AppModel {
        screen: Screen::Games,
        ..Default::default()
    };
    let rows: Vec<String> = crate::pages::page(&ui, &m, &[])
        .rows
        .into_iter()
        .map(|r| r.label)
        .collect();
    assert_eq!(rows, ["Snake", "Tears of Mithras", "Shardfall"]);
    m.navigation.focus = 1;
    ui.action(&mut m, &[], Action::Select);
    assert_eq!(m.screen, Screen::Mithras);
    // On the battle list Back leaves the game; in a battle it opens the menu.
    ui.action(&mut m, &[], Action::Select);
    assert!(ui.mithras.battle.is_some());
    ui.action(&mut m, &[], Action::Back);
    assert_eq!(
        (m.screen, ui.mithras.menu),
        (Screen::Mithras, Menu::Pause(0))
    );
}
