use super::*;
use crate::gym_data::parse_history;
use reborn_core::Track;

fn model() -> AppModel {
    AppModel {
        screen: Screen::Gym,
        ..Default::default()
    }
}

fn push() -> Template {
    gym_data::parse_templates("[Push]\nBench x3\nDip x2\n").remove(0)
}

fn history() -> History {
    parse_history(
        "date,time,workout,exercise,set,weight_kg,reps\n\
         2026-12-11,17:00,Push,Bench,1,40,10\n\
         2026-12-11,17:00,Push,Bench,2,45,7\n",
    )
}

/// A Ui on Gym with Push and its history, and a fixed clock (2026-12-18 17:38 UTC).
fn gym_ui() -> Ui {
    let mut ui = Ui {
        clock_fixed: Some(1_797_615_480),
        ..Default::default()
    };
    ui.gym.set_files(vec![push()], history());
    ui
}

fn press(ui: &mut Ui, m: &mut AppModel, action: Action) -> Effect {
    let tracks: [Track; 0] = [];
    ui.action(m, &tracks, action)
}

#[test]
fn a_workout_starts_from_last_sessions_sets() {
    let w = start(&push(), &history(), "d".into(), "t".into());
    let bench: Vec<_> = w.exercises[0].sets.iter().map(|s| s.set).collect();
    // Set 3 had nothing last time: it starts like the last set logged.
    assert_eq!(
        bench.iter().map(|s| (s.weight, s.reps)).collect::<Vec<_>>(),
        [(4000, 10), (4500, 7), (4500, 7)]
    );
    assert_eq!(w.exercises[1].sets.len(), 2);
    assert_eq!(w.exercises[1].sets[0].set, SetLog::default());
    assert_eq!(
        w.rows(),
        [
            Row::Set(0, 0),
            Row::Set(0, 1),
            Row::Set(0, 2),
            Row::AddSet(0),
            Row::Set(1, 0),
            Row::Set(1, 1),
            Row::AddSet(1),
            Row::Finish,
            Row::Discard
        ]
    );
}

#[test]
fn select_edits_kg_then_reps_then_ticks_and_finish_logs_the_ticked_sets() {
    let mut ui = gym_ui();
    let mut m = model();
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(ui.gym.view, View::Workout);
    let w = ui.gym.workout.as_ref().unwrap();
    assert_eq!((w.date.as_str(), w.time.as_str()), ("2026-12-18", "17:38"));
    // kg: two detents up, then 0.5 down with Previous.
    press(&mut ui, &mut m, Action::Select);
    press(&mut ui, &mut m, Action::WheelClockwise(2));
    press(&mut ui, &mut m, Action::PreviousTrack);
    press(&mut ui, &mut m, Action::Select);
    // Reps: one fewer.
    press(&mut ui, &mut m, Action::WheelCounterClockwise(1));
    press(&mut ui, &mut m, Action::Select);
    let set = ui.gym.workout.as_ref().unwrap().exercises[0].sets[0];
    assert!(set.done);
    assert_eq!((set.set.weight, set.set.reps), (4450, 9));
    assert_eq!(ui.gym.focus, 1, "on to the next set");
    assert!(matches!(ui.gym.outbox.last(), Some(Save::Draft(Some(_)))));
    // Back while editing puts the set back as it was.
    press(&mut ui, &mut m, Action::Select);
    press(&mut ui, &mut m, Action::WheelClockwise(4));
    press(&mut ui, &mut m, Action::Back);
    let set = ui.gym.workout.as_ref().unwrap().exercises[0].sets[1];
    assert_eq!(
        (set.set.weight, set.done, ui.gym.editing),
        (4500, false, None)
    );
    // To Finish (8 rows down) and finish.
    press(&mut ui, &mut m, Action::WheelClockwise(20));
    press(&mut ui, &mut m, Action::WheelCounterClockwise(1));
    assert_eq!(ui.gym.focus, 7);
    ui.gym.outbox.clear();
    press(&mut ui, &mut m, Action::Select);
    assert!(ui.gym.workout.is_none());
    assert_eq!(ui.gym.view, View::Templates);
    let Some(Save::Finish { rows, .. }) = ui.gym.outbox.first() else {
        panic!("{:?}", ui.gym.outbox);
    };
    assert_eq!(rows, "2026-12-18,17:38,Push,Bench,1,44.5,98.11,9,kg\n");
    assert_eq!(
        ui.gym.history.last_sets("Bench"),
        [SetLog {
            weight: 4450,
            reps: 9,
            unit: Unit::Kg
        }]
    );
}

#[test]
fn a_ticked_set_fills_in_the_next_when_last_time_had_none() {
    let mut ui = gym_ui();
    let mut m = model();
    press(&mut ui, &mut m, Action::Select);
    // Dip's first set (row 4): 0 kg, 8 reps.
    press(&mut ui, &mut m, Action::WheelClockwise(4));
    press(&mut ui, &mut m, Action::Select);
    press(&mut ui, &mut m, Action::Select);
    press(&mut ui, &mut m, Action::WheelClockwise(8));
    press(&mut ui, &mut m, Action::Select);
    let dip = &ui.gym.workout.as_ref().unwrap().exercises[1];
    assert_eq!(dip.sets[1].set.reps, 8);
    assert!(!dip.sets[1].done);
}

#[test]
fn back_leaves_the_workout_open_and_music_buttons_pass_through() {
    let mut ui = gym_ui();
    let mut m = model();
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(ui.gym_action(&m, Action::NextTrack), None);
    assert_eq!(ui.gym_action(&m, Action::PlayPause), None);
    assert_eq!(ui.gym_action(&m, Action::Back), None);
    assert!(ui.gym.workout.is_some());
}

#[test]
fn finish_with_nothing_ticked_keeps_the_workout_and_discard_asks_twice() {
    let mut ui = gym_ui();
    let mut m = model();
    press(&mut ui, &mut m, Action::Select);
    let rows = ui.gym.workout.as_ref().unwrap().rows().len();
    ui.gym.focus = rows - 2;
    press(&mut ui, &mut m, Action::Select);
    assert!(ui.gym.workout.is_some());
    ui.gym.focus = rows - 1;
    press(&mut ui, &mut m, Action::Select);
    assert!(ui.gym.armed && ui.gym.workout.is_some());
    press(&mut ui, &mut m, Action::Select);
    assert!(ui.gym.workout.is_none());
    assert!(matches!(ui.gym.outbox.last(), Some(Save::Draft(None))));
}

#[test]
fn add_set_and_hold_to_remove_a_set() {
    let mut ui = gym_ui();
    let mut m = model();
    press(&mut ui, &mut m, Action::Select);
    ui.gym.focus = 3; // Bench's Add Set
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(ui.gym.workout.as_ref().unwrap().exercises[0].sets.len(), 4);
    ui.gym.focus = 0;
    press(&mut ui, &mut m, Action::ContextMenu);
    let bench = &ui.gym.workout.as_ref().unwrap().exercises[0];
    assert_eq!(bench.sets.len(), 3);
    assert_eq!(bench.sets[0].set.weight, 4500);
}

#[test]
fn drafts_round_trip() {
    let mut w = start(&push(), &history(), "2026-12-18".into(), "17:38".into());
    w.name = "Push, heavy".into();
    w.exercises[0].sets[0].done = true;
    w.exercises[1].sets.clear();
    let back = Workout::from_draft(&w.draft(), &history()).unwrap();
    assert_eq!(back.name, w.name);
    assert_eq!(back.exercises.len(), 2);
    assert_eq!(back.exercises[0].previous, w.exercises[0].previous);
    assert!(back.exercises[0].sets[0].done);
    assert_eq!(
        back.exercises[0]
            .sets
            .iter()
            .map(|s| s.set)
            .collect::<Vec<_>>(),
        w.exercises[0]
            .sets
            .iter()
            .map(|s| s.set)
            .collect::<Vec<_>>()
    );
    assert!(back.exercises[1].sets.is_empty());
}

#[test]
fn workouts_are_made_and_changed_on_the_player() {
    let mut ui = Ui::default();
    let mut m = model();
    press(&mut ui, &mut m, Action::Select); // New Workout
    let k = ui.keyboard.as_ref().unwrap();
    assert_eq!(k.purpose, keyboard::Purpose::GymWorkout(None));
    assert!(ui.gym.typed(&k.purpose.clone(), "Legs".into()).is_ok());
    ui.keyboard = None;
    assert_eq!((ui.gym.view, ui.gym.focus), (View::Edit(0), 1));
    press(&mut ui, &mut m, Action::Select); // Add Exercise: the bank's groups
    assert_eq!(ui.gym.view, View::Group(0));
    // The last row types a name.
    ui.gym.focus = ui.gym.row_count() - 1;
    press(&mut ui, &mut m, Action::Select);
    let purpose = ui.keyboard.take().unwrap().purpose;
    assert_eq!(purpose, keyboard::Purpose::GymExercise(0, None));
    ui.gym.typed(&purpose, "Squat".into()).unwrap();
    assert_eq!(
        (ui.gym.view, ui.gym.focus),
        (View::Edit(0), 2),
        "on Add Exercise"
    );
    ui.gym.view = View::Group(0);
    ui.gym.typed(&purpose, "Leg Press".into()).unwrap();
    assert_eq!((ui.gym.view, ui.gym.focus), (View::Edit(0), 3));
    assert_eq!(ui.gym.typed(&purpose, String::new()), Err("Type a name"));
    // Leg Press: in lbs, up above Squat, then four sets.
    ui.gym.focus = 2;
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(ui.gym.view, View::Exercise(0, 1));
    ui.gym.focus = 2;
    press(&mut ui, &mut m, Action::Select); // Unit: kg to lbs
    assert!(ui.keyboard.is_none());
    ui.gym.focus = 3;
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(ui.gym.view, View::Exercise(0, 0));
    ui.gym.focus = 1;
    press(&mut ui, &mut m, Action::Select);
    press(&mut ui, &mut m, Action::WheelClockwise(1));
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(
        ui.gym.templates[0].exercises,
        [
            Exercise {
                name: "Leg Press".into(),
                sets: 4,
                unit: Unit::Lbs
            },
            Exercise {
                name: "Squat".into(),
                sets: 3,
                unit: Unit::Kg
            }
        ]
    );
    let Some(Save::Templates(text)) = ui.gym.outbox.last() else {
        panic!();
    };
    assert!(
        text.ends_with("[Legs]\nLeg Press x4 lbs\nSquat x3\n"),
        "{text}"
    );
    // Back twice to the list; a held Select edits, and Delete asks twice.
    press(&mut ui, &mut m, Action::Back);
    press(&mut ui, &mut m, Action::Back);
    assert_eq!(ui.gym.view, View::Templates);
    press(&mut ui, &mut m, Action::ContextMenu);
    assert_eq!(ui.gym.view, View::Edit(0));
    ui.gym.focus = ui.gym.row_count() - 1;
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(ui.gym.templates.len(), 1);
    press(&mut ui, &mut m, Action::Select);
    assert!(ui.gym.templates.is_empty());
    assert_eq!(ui.gym.view, View::Templates);
}

#[test]
fn every_page_draws() {
    let mut ui = gym_ui();
    let m = model();
    for view in [
        View::Templates,
        View::Edit(0),
        View::Exercise(0, 1),
        View::Group(0),
        View::Pick(0, 0),
    ] {
        ui.gym.view = view;
        for focus in 0..ui.gym.row_count() {
            ui.gym.focus = focus;
            assert!(!ui.draw(&m, &[], false).is_empty());
        }
    }
    ui.gym
        .resume(start(&push(), &history(), "d".into(), "t".into()));
    for focus in 0..ui.gym.row_count() {
        ui.gym.focus = focus;
        ui.gym.editing = (focus == 1).then(|| {
            (
                Field::Reps,
                ui.gym.workout.as_ref().unwrap().exercises[0].sets[1],
            )
        });
        assert!(!ui.draw(&m, &[], false).is_empty());
    }
}

#[test]
fn an_exercise_in_lbs_steps_in_pounds_and_logs_both_units() {
    let mut ui = gym_ui();
    let mut m = model();
    let mut t = gym_data::parse_templates("[Push]\nBench x1 lbs\n").remove(0);
    t.name = "Push".into();
    ui.gym.set_files(vec![t], history());
    press(&mut ui, &mut m, Action::Select);
    let w = ui.gym.workout.as_ref().unwrap();
    // Last time 40 kg × 10, logged in kg: it starts at 88 lb (rounded to a half).
    assert_eq!(
        w.exercises[0].sets[0].set,
        SetLog {
            weight: 8800,
            reps: 10,
            unit: Unit::Lbs
        }
    );
    press(&mut ui, &mut m, Action::Select);
    press(&mut ui, &mut m, Action::WheelClockwise(1)); // +5 lb
    press(&mut ui, &mut m, Action::NextTrack); // +1 lb
    press(&mut ui, &mut m, Action::Select);
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(
        ui.gym.workout.as_ref().unwrap().exercises[0].sets[0]
            .set
            .weight,
        9400
    );
    ui.gym.focus = 2; // Finish
    ui.gym.outbox.clear();
    press(&mut ui, &mut m, Action::Select);
    let Some(Save::Finish { rows, .. }) = ui.gym.outbox.first() else {
        panic!("{:?}", ui.gym.outbox);
    };
    assert_eq!(rows, "2026-12-18,17:38,Push,Bench,1,42.64,94,10,lbs\n");
}

#[test]
fn a_held_select_types_the_weight_or_reps() {
    let mut ui = gym_ui();
    let mut m = model();
    press(&mut ui, &mut m, Action::Select); // start
    press(&mut ui, &mut m, Action::Select); // edit kg of set 1
    press(&mut ui, &mut m, Action::ContextMenu);
    let k = ui.keyboard.as_ref().unwrap();
    assert_eq!(k.purpose, keyboard::Purpose::GymWeight);
    assert_eq!((k.text.as_str(), k.layer), ("40", keyboard::Layer::Digits));
    let purpose = k.purpose.clone();
    assert_eq!(
        ui.gym.typed(&purpose, "abc".into()),
        Err("Type a number, like 42.5")
    );
    assert_eq!(ui.gym.typed(&purpose, String::new()), Err("Type a number"));
    assert_eq!(ui.gym.typed(&purpose, "102,5".into()), Ok(()));
    ui.keyboard = None;
    let set = ui.gym.workout.as_ref().unwrap().exercises[0].sets[0];
    assert_eq!(
        (set.set.weight, set.touched, set.done),
        (10250, true, false)
    );
    // Reps next: Select moves to reps, hold types.
    press(&mut ui, &mut m, Action::Select);
    press(&mut ui, &mut m, Action::ContextMenu);
    let purpose = ui.keyboard.take().unwrap().purpose;
    assert_eq!(purpose, keyboard::Purpose::GymReps);
    assert_eq!(
        ui.gym.typed(&purpose, "12.5".into()),
        Err("Type a whole number")
    );
    assert_eq!(ui.gym.typed(&purpose, "12".into()), Ok(()));
    assert_eq!(
        ui.gym.workout.as_ref().unwrap().exercises[0].sets[0]
            .set
            .reps,
        12
    );
    assert!(matches!(ui.gym.outbox.last(), Some(Save::Draft(Some(_)))));
}

#[test]
fn exercises_are_picked_from_the_bank_by_group() {
    let mut ui = gym_ui();
    let mut m = model();
    // Push already has Bench and Dip; the log has a Cable Curl that the bank lacks.
    let log = format!(
        "{}\n2026-12-01,10:00,Arms,Zottman Curl,1,10,8\n",
        gym_data::CSV_HEADER
    );
    let mut history = History::default();
    history.add_rows(&log);
    ui.gym.set_files(vec![push()], history);
    press(&mut ui, &mut m, Action::ContextMenu); // edit Push
    ui.gym.focus = 3; // Add Exercise
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(ui.gym.view, View::Group(0));
    let groups = ui.gym.pick_groups(0);
    assert_eq!(
        groups.iter().map(|g| g.1).collect::<Vec<_>>(),
        [
            "Chest",
            "Back",
            "Shoulders",
            "Arms",
            "Legs",
            "Core",
            "Your Exercises"
        ]
    );
    assert_eq!(ui.gym.row_count(), 8, "the groups and Type a name");
    // Chest: pick the second exercise; it leaves the list.
    press(&mut ui, &mut m, Action::Select);
    assert_eq!(ui.gym.view, View::Pick(0, 0));
    let before = ui.gym.pick_items(0, 0);
    ui.gym.focus = 1;
    press(&mut ui, &mut m, Action::Select);
    let added = &ui.gym.templates[0].exercises[2];
    assert_eq!(added.name, before[1]);
    assert_eq!((added.sets, added.unit), (3, Unit::Kg));
    assert_eq!(ui.gym.view, View::Pick(0, 0), "stays to pick more");
    assert!(!ui.gym.pick_items(0, 0).contains(&added.name));
    assert!(matches!(ui.gym.outbox.last(), Some(Save::Templates(t)) if t.contains(&added.name)));
    // Back to the groups, on Chest, then your own exercises.
    press(&mut ui, &mut m, Action::Back);
    assert_eq!((ui.gym.view, ui.gym.focus), (View::Group(0), 0));
    assert_eq!(ui.gym.pick_items(0, 6), ["Zottman Curl"]);
    // Back again to the workout, on Add Exercise.
    press(&mut ui, &mut m, Action::Back);
    assert_eq!((ui.gym.view, ui.gym.focus), (View::Edit(0), 4));
}

#[test]
fn bank_names_are_unique_and_short_enough_to_fit() {
    let mut seen = std::collections::HashSet::new();
    for (_, list) in gym_data::BANK {
        for name in list {
            assert!(seen.insert(name.to_lowercase()), "{name} twice");
            assert!(
                crate::text::width(crate::text::Face::R17, name) < 400.,
                "{name}"
            );
        }
    }
}
