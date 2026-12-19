//! Gym: workout templates on Home, a workout's sets logged with the wheel, and last session's
//! weights and reps beside each set. No timers and no pictures, so it stays light.
//!
//! Workouts: Select starts one, a held Select edits it. Each exercise is in kg or lbs, as its
//! machine is marked. In a workout, Select on a set edits its weight, then its reps (the wheel
//! changes them by 2.5 kg or 5 lb, Previous / Next by 0.5 kg or 1 lb), then ticks it. Finish
//! adds the ticked sets to `Gym/workouts.csv`, with the weight in both units. While a weight or
//! reps is being changed, a held Select types it on the keyboard instead (any number). Back leaves the workout open for later; music keeps
//! its buttons. The runtime reads and writes the files (`outbox`, `set_files`).
use crate::gym_data::{
    self, weight_text, Exercise, History, SetLog, Template, Unit, DEFAULT_SETS, MAX_SETS,
};
use crate::{keyboard, Ui};
use reborn_core::{Action, AppModel, Effect, Screen};

const WEIGHT_MIN: i32 = -50_000;
const WEIGHT_MAX: i32 = 100_000;
const REPS_MAX: u16 = 999;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkSet {
    pub set: SetLog,
    pub done: bool,
    /// Changed by hand: a ticked set above no longer fills it in.
    pub touched: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkExercise {
    pub name: String,
    pub sets: Vec<WorkSet>,
    /// Last session's sets, shown in the Previous column.
    pub previous: Vec<SetLog>,
    /// What its weights are entered in (the template's choice for this exercise).
    pub unit: Unit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workout {
    pub name: String,
    /// When it started: YYYY-MM-DD and HH:MM, the player's time zone.
    pub date: String,
    pub time: String,
    pub exercises: Vec<WorkExercise>,
}

/// What the runtime should write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Save {
    /// The whole templates file.
    Templates(String),
    /// Rows to add to the log; on failure the workout goes back (`resume`).
    Finish { rows: String, workout: Workout },
    /// The open workout, kept in the player's state in case it restarts; `None` clears it.
    Draft(Option<String>),
}

/// The page shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Templates,
    Edit(usize),
    Exercise(usize, usize),
    /// Add Exercise: the muscle groups of the bank, for workout n.
    Group(usize),
    /// The exercises of group g (see `Gym::pick_groups`) to add to workout n.
    Pick(usize, usize),
    Workout,
}

/// The value being changed on a set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Weight,
    Reps,
}

/// A row that takes the focus in a workout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Set(usize, usize),
    AddSet(usize),
    Finish,
    Discard,
}

#[derive(Debug, Default)]
pub struct Gym {
    pub templates: Vec<Template>,
    pub history: History,
    pub workout: Option<Workout>,
    pub view: View,
    pub focus: usize,
    /// The set field being changed, and the set as it was (Back puts it back).
    pub editing: Option<(Field, WorkSet)>,
    /// Sets in Exercise: the wheel changes the count.
    pub adjusting: bool,
    /// A delete or discard row was pressed once; a second press does it.
    pub armed: bool,
    pub outbox: Vec<Save>,
    /// The first window row drawn, kept between frames so the list scrolls only when it must.
    pub scroll: std::cell::Cell<f32>,
}

impl Workout {
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = vec![];
        for (e, ex) in self.exercises.iter().enumerate() {
            rows.extend((0..ex.sets.len()).map(|s| Row::Set(e, s)));
            rows.push(Row::AddSet(e));
        }
        rows.extend([Row::Finish, Row::Discard]);
        rows
    }
    fn ticked(&self) -> usize {
        self.exercises
            .iter()
            .flat_map(|e| &e.sets)
            .filter(|s| s.done)
            .count()
    }
    /// The log's rows for the ticked sets, numbered within each exercise.
    pub fn log_rows(&self) -> String {
        let mut sets = vec![];
        for ex in &self.exercises {
            let ticked = ex.sets.iter().filter(|s| s.done);
            for (n, s) in ticked.enumerate() {
                sets.push((ex.name.as_str(), n + 1, s.set));
            }
        }
        gym_data::log_rows(&self.date, &self.time, &self.name, &sets)
    }
    /// The workout as a small CSV in the player's state: a first line with its name, date and
    /// time, then one line per set (exercise number, name, unit, weight, reps, ticked).
    pub fn draft(&self) -> String {
        use gym_data::{csv_field, weight_text};
        let mut out = format!("{},{},{}\n", csv_field(&self.name), self.date, self.time);
        for (e, ex) in self.exercises.iter().enumerate() {
            if ex.sets.is_empty() {
                out.push_str(&format!(
                    "{e},{},{},,,0\n",
                    csv_field(&ex.name),
                    ex.unit.label()
                ));
            }
            for s in &ex.sets {
                out.push_str(&format!(
                    "{e},{},{},{},{},{}\n",
                    csv_field(&ex.name),
                    ex.unit.label(),
                    weight_text(s.set.weight),
                    s.set.reps,
                    u8::from(s.done)
                ));
            }
        }
        out
    }
    /// A draft read back; last session's sets come from `history`.
    pub fn from_draft(text: &str, history: &History) -> Option<Self> {
        let mut lines = text.lines();
        let head = gym_data::split_csv(lines.next()?);
        let [name, date, time] = head.as_slice() else {
            return None;
        };
        let mut workout = Workout {
            name: name.clone(),
            date: date.clone(),
            time: time.clone(),
            exercises: vec![],
        };
        let mut index = None;
        for line in lines {
            let f = gym_data::split_csv(line);
            let [e, name, unit, weight, reps, done] = f.as_slice() else {
                continue;
            };
            let unit = Unit::parse(unit).unwrap_or_default();
            if index != Some(e.clone()) {
                index = Some(e.clone());
                workout.exercises.push(WorkExercise {
                    name: name.clone(),
                    sets: vec![],
                    previous: history.last_sets(name).to_vec(),
                    unit,
                });
            }
            let (Some(weight), Ok(reps)) = (gym_data::parse_weight(weight), reps.parse()) else {
                continue;
            };
            if let Some(ex) = workout.exercises.last_mut() {
                ex.sets.push(WorkSet {
                    set: SetLog { weight, reps, unit },
                    done: done == "1",
                    touched: true,
                });
            }
        }
        Some(workout)
    }
}

/// A new workout from a template: each set starts at last session's weight and reps (in the
/// exercise's unit, rounded to a half if last time was in the other).
pub fn start(template: &Template, history: &History, date: String, time: String) -> Workout {
    let exercises = template
        .exercises
        .iter()
        .map(|e| {
            let previous = history.last_sets(&e.name).to_vec();
            let count = usize::from(e.sets).max(1);
            let sets = (0..count)
                .map(|i| WorkSet {
                    set: previous.get(i).or(previous.last()).map_or(
                        SetLog {
                            unit: e.unit,
                            ..SetLog::default()
                        },
                        |s| s.start_in(e.unit),
                    ),
                    done: false,
                    touched: false,
                })
                .collect();
            WorkExercise {
                name: e.name.clone(),
                sets,
                previous,
                unit: e.unit,
            }
        })
        .collect();
    Workout {
        name: template.name.clone(),
        date,
        time,
        exercises,
    }
}

impl Gym {
    /// The runtime read the files (on each visit, so changes made over USB show).
    pub fn set_files(&mut self, templates: Vec<Template>, history: History) {
        self.templates = templates;
        self.history = history;
        if let View::Edit(t) | View::Exercise(t, _) | View::Group(t) | View::Pick(t, _) = self.view
        {
            if t >= self.templates.len() {
                self.view = View::Templates;
                self.focus = 0;
            }
        }
        if self.view == View::Templates {
            self.focus = self.focus.min(self.templates.len());
        }
    }
    /// An open workout from before a restart, or one that could not be saved.
    pub fn resume(&mut self, workout: Workout) {
        self.workout = Some(workout);
        self.view = View::Workout;
        self.focus = 0;
        self.editing = None;
        self.scroll.set(0.);
    }
    /// Rows of the page shown (for focus bounds).
    pub fn row_count(&self) -> usize {
        match self.view {
            View::Templates => self.templates.len() + 1,
            // Name, the exercises, Add Exercise, Delete Workout.
            View::Edit(t) => self.templates.get(t).map_or(0, |t| t.exercises.len()) + 3,
            // Name, Sets, Unit, Move Up, Move Down, Remove.
            View::Exercise(..) => 6,
            // The groups with something to add, then Type a name.
            View::Group(t) => self.pick_groups(t).len() + 1,
            View::Pick(t, g) => self.pick_items(t, g).len(),
            View::Workout => self.workout.as_ref().map_or(0, |w| w.rows().len()),
        }
    }
    /// The bank's exercises of group `g` that workout `t` does not have yet; the last group
    /// (`BANK.len()`) is the player's own: exercises in the log or other workouts that the bank
    /// lacks.
    pub fn pick_items(&self, t: usize, g: usize) -> Vec<String> {
        let Some(template) = self.templates.get(t) else {
            return vec![];
        };
        let has = |name: &str| {
            template
                .exercises
                .iter()
                .any(|e| e.name.eq_ignore_ascii_case(name))
        };
        let banked = |name: &str| {
            gym_data::BANK
                .iter()
                .any(|(_, list)| list.iter().any(|b| b.eq_ignore_ascii_case(name)))
        };
        if let Some((_, list)) = gym_data::BANK.get(g) {
            return list
                .iter()
                .filter(|n| !has(n))
                .map(|n| (*n).to_owned())
                .collect();
        }
        let mut own: Vec<String> = self
            .history
            .exercise_names()
            .chain(
                self.templates
                    .iter()
                    .flat_map(|t| t.exercises.iter().map(|e| e.name.as_str())),
            )
            .filter(|n| !has(n) && !banked(n))
            .map(str::to_owned)
            .collect();
        own.sort_by_key(|n| n.to_lowercase());
        own.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        own
    }
    /// The groups with something to add: (group index, name, how many).
    pub fn pick_groups(&self, t: usize) -> Vec<(usize, &'static str, usize)> {
        (0..=gym_data::BANK.len())
            .filter_map(|g| {
                let name = gym_data::BANK
                    .get(g)
                    .map_or(gym_data::OWN_GROUP, |(n, _)| n);
                let count = self.pick_items(t, g).len();
                (count > 0).then_some((g, name, count))
            })
            .collect()
    }
    fn go(&mut self, view: View, focus: usize) {
        self.view = view;
        self.focus = focus;
        self.armed = false;
        self.adjusting = false;
        self.editing = None;
        self.scroll.set(0.);
    }
    fn save_templates(&mut self) {
        self.outbox
            .push(Save::Templates(gym_data::format_templates(&self.templates)));
    }
    fn save_draft(&mut self) {
        let draft = self.workout.as_ref().map(Workout::draft);
        self.outbox.retain(|s| !matches!(s, Save::Draft(_)));
        self.outbox.push(Save::Draft(draft));
    }
    fn move_focus(&mut self, by: i32) {
        let last = self.row_count().saturating_sub(1) as i32;
        let focus = (self.focus as i32 + by).clamp(0, last) as usize;
        if focus != self.focus {
            self.armed = false;
        }
        self.focus = focus;
    }
    /// A keyboard of Gym's closed with Done.
    pub(crate) fn typed(
        &mut self,
        purpose: &keyboard::Purpose,
        text: String,
    ) -> Result<(), &'static str> {
        use keyboard::Purpose;
        if text.is_empty() {
            return Err(match purpose {
                Purpose::GymWeight | Purpose::GymReps => "Type a number",
                _ => "Type a name",
            });
        }
        match *purpose {
            Purpose::GymWorkout(None) => {
                self.templates.push(Template {
                    name: text,
                    exercises: vec![],
                });
                let t = self.templates.len() - 1;
                // On Add Exercise, ready for the first.
                self.go(View::Edit(t), 1);
            }
            Purpose::GymWorkout(Some(t)) => {
                if let Some(template) = self.templates.get_mut(t) {
                    template.name = text;
                }
            }
            Purpose::GymWeight | Purpose::GymReps => {
                let Some(Row::Set(e, n)) = self
                    .workout
                    .as_ref()
                    .and_then(|w| w.rows().get(self.focus).copied())
                else {
                    return Ok(());
                };
                let Some(set) = self
                    .workout
                    .as_mut()
                    .and_then(|w| w.exercises.get_mut(e)?.sets.get_mut(n))
                else {
                    return Ok(());
                };
                if *purpose == Purpose::GymWeight {
                    let weight = gym_data::parse_weight(&text)
                        .filter(|w| (WEIGHT_MIN..=WEIGHT_MAX).contains(w))
                        .ok_or("Type a number, like 42.5")?;
                    set.set.weight = weight;
                } else {
                    let reps: u16 = text
                        .parse()
                        .ok()
                        .filter(|r| *r <= REPS_MAX)
                        .ok_or("Type a whole number")?;
                    set.set.reps = reps;
                }
                set.touched = true;
                self.armed = false;
                self.save_draft();
                return Ok(());
            }
            Purpose::GymExercise(t, e) => {
                let Some(template) = self.templates.get_mut(t) else {
                    return Ok(());
                };
                match e.and_then(|e| template.exercises.get_mut(e)) {
                    Some(exercise) => exercise.name = text,
                    None => {
                        // A new exercise takes the unit of the one above it.
                        let unit = template.exercises.last().map_or(Unit::Kg, |e| e.unit);
                        template.exercises.push(Exercise {
                            name: text,
                            sets: DEFAULT_SETS,
                            unit,
                        });
                        // Back on the workout's page, on Add Exercise.
                        let focus = template.exercises.len() + 1;
                        self.go(View::Edit(t), focus);
                    }
                }
            }
            _ => return Ok(()),
        }
        self.save_templates();
        Ok(())
    }
}

impl Ui {
    pub(crate) fn gym_action(&mut self, model: &AppModel, action: Action) -> Option<Effect> {
        if model.screen != Screen::Gym
            || model.screen_off
            || model.navigation.modal.is_some()
            || self.keyboard.is_some()
            || self.alert.is_some()
        {
            return None;
        }
        if self.gym.workout.is_some() && !matches!(self.gym.view, View::Workout) {
            self.gym.go(View::Workout, 0);
        }
        let wheel = match action {
            Action::WheelClockwise(n) => i32::from(n.max(1)),
            Action::WheelCounterClockwise(n) => -i32::from(n.max(1)),
            _ => 0,
        };
        match self.gym.view {
            View::Workout => self.workout_action(model, action, wheel),
            _ => self.plan_action(model, action, wheel),
        }
    }

    fn workout_action(&mut self, model: &AppModel, action: Action, wheel: i32) -> Option<Effect> {
        let gym = &mut self.gym;
        let rows = gym.workout.as_ref()?.rows();
        let row = rows.get(gym.focus).copied();
        if let (Some((field, _)), Some(Row::Set(e, s))) = (gym.editing, row) {
            let ex = &mut gym.workout.as_mut()?.exercises[e];
            let (step, fine_step) = ex.unit.steps();
            let fine = match action {
                Action::NextTrack | Action::NavigateRight => fine_step,
                Action::PreviousTrack | Action::NavigateLeft => -fine_step,
                _ => 0,
            };
            let set = &mut ex.sets[s];
            if wheel != 0 || fine != 0 {
                match field {
                    Field::Weight => {
                        let step = if fine != 0 { fine } else { wheel * step };
                        set.set.weight = (set.set.weight + step).clamp(WEIGHT_MIN, WEIGHT_MAX);
                    }
                    Field::Reps => {
                        let reps = i32::from(set.set.reps) + wheel + fine.signum();
                        set.set.reps = reps.clamp(0, i32::from(REPS_MAX)) as u16;
                    }
                }
                set.touched = true;
                return Some(Effect::None);
            }
            match action {
                Action::Select if field == Field::Weight => {
                    gym.editing = Some((Field::Reps, *set));
                }
                Action::Select => {
                    set.done = true;
                    let done = set.set;
                    gym.editing = None;
                    // The next set, not yet changed and with nothing from last time, follows.
                    let ex = &mut gym.workout.as_mut()?.exercises[e];
                    if let Some(next) = ex.sets.get_mut(s + 1) {
                        if !next.done && !next.touched && ex.previous.get(s + 1).is_none() {
                            next.set = done;
                        }
                    }
                    gym.focus += 1;
                    gym.save_draft();
                }
                Action::Back => {
                    if let Some((_, before)) = gym.editing.take() {
                        *set = before;
                    }
                }
                Action::Home => return None,
                // Hold Select: type the number on the keyboard (digits first).
                Action::ContextMenu => {
                    let (purpose, text) = match field {
                        Field::Weight => {
                            (keyboard::Purpose::GymWeight, weight_text(set.set.weight))
                        }
                        Field::Reps => (keyboard::Purpose::GymReps, set.set.reps.to_string()),
                    };
                    let mut k = keyboard::Keyboard::new(purpose, text);
                    k.layer = keyboard::Layer::Digits;
                    self.keyboard = Some(k);
                }
                _ => {}
            }
            return Some(Effect::None);
        }
        if wheel != 0 {
            gym.move_focus(wheel);
            return Some(Effect::None);
        }
        match (action, row?) {
            (Action::Select, Row::Set(e, s)) => {
                let set = gym.workout.as_ref()?.exercises[e].sets[s];
                gym.editing = Some((Field::Weight, set));
            }
            (Action::ContextMenu, Row::Set(e, s)) => {
                gym.workout.as_mut()?.exercises[e].sets.remove(s);
                gym.armed = false;
                gym.save_draft();
                self.flash("Set removed");
            }
            (Action::Select, Row::AddSet(e)) => {
                let ex = &mut gym.workout.as_mut()?.exercises[e];
                let n = ex.sets.len();
                let set = ex
                    .sets
                    .last()
                    .map(|s| s.set)
                    .or_else(|| {
                        let previous = ex.previous.get(n).or(ex.previous.last());
                        previous.map(|s| s.start_in(ex.unit))
                    })
                    .unwrap_or(SetLog {
                        unit: ex.unit,
                        ..SetLog::default()
                    });
                ex.sets.push(WorkSet {
                    set,
                    done: false,
                    touched: false,
                });
                gym.save_draft();
            }
            (Action::Select, Row::Finish) => {
                let workout = gym.workout.as_ref()?;
                if workout.ticked() == 0 {
                    self.flash("Tick a set first: Select a set three times");
                    return Some(Effect::None);
                }
                let rows = workout.log_rows();
                gym.history.add_rows(&rows);
                let workout = gym.workout.take()?;
                gym.outbox.push(Save::Finish { rows, workout });
                gym.save_draft();
                let focus = gym.templates.len();
                gym.go(View::Templates, 0);
                gym.focus = gym.focus.min(focus);
                self.flash("Workout saved");
            }
            (Action::Select, Row::Discard) if !gym.armed => gym.armed = true,
            (Action::Select, Row::Discard) => {
                gym.workout = None;
                gym.save_draft();
                gym.go(View::Templates, 0);
                self.flash("Workout discarded");
            }
            (Action::Back | Action::Home, _) => {
                gym.armed = false;
                return None;
            }
            _ => return None,
        }
        let _ = model;
        Some(Effect::None)
    }

    /// Templates, a template's page and an exercise's page.
    fn plan_action(&mut self, model: &AppModel, action: Action, wheel: i32) -> Option<Effect> {
        use keyboard::{Keyboard, Purpose};
        let gym = &mut self.gym;
        if gym.adjusting {
            if let View::Exercise(t, e) = gym.view {
                let exercise = gym.templates.get_mut(t)?.exercises.get_mut(e)?;
                if wheel != 0 {
                    let sets = (i32::from(exercise.sets) + wheel).clamp(1, i32::from(MAX_SETS));
                    exercise.sets = sets as u8;
                    return Some(Effect::None);
                }
                if matches!(action, Action::Select | Action::Back) {
                    gym.adjusting = false;
                    gym.save_templates();
                    return Some(Effect::None);
                }
            }
        }
        if wheel != 0 {
            gym.move_focus(wheel);
            return Some(Effect::None);
        }
        let focus = gym.focus;
        match (gym.view, action) {
            (View::Templates, Action::Select) if focus < gym.templates.len() => {
                if gym.templates[focus].exercises.is_empty() {
                    gym.go(View::Edit(focus), 1);
                    self.flash("Add an exercise first");
                    return Some(Effect::None);
                }
                let (date, time) = local_now(self, model);
                let workout = start(&self.gym.templates[focus], &self.gym.history, date, time);
                self.gym.resume(workout);
                self.gym.save_draft();
            }
            (View::Templates, Action::Select) => {
                self.keyboard = Some(Keyboard::new(Purpose::GymWorkout(None), ""));
            }
            (View::Templates, Action::ContextMenu) if focus < gym.templates.len() => {
                gym.go(View::Edit(focus), 0);
            }
            (View::Templates, Action::Back | Action::Home) => return None,
            (View::Edit(t), Action::Select) => {
                let template = gym.templates.get(t)?;
                let count = template.exercises.len();
                match focus {
                    0 => {
                        let name = template.name.clone();
                        self.keyboard = Some(Keyboard::new(Purpose::GymWorkout(Some(t)), name));
                    }
                    f if f <= count => gym.go(View::Exercise(t, f - 1), 0),
                    f if f == count + 1 => gym.go(View::Group(t), 0),
                    _ if !gym.armed => gym.armed = true,
                    _ => {
                        gym.templates.remove(t);
                        gym.save_templates();
                        gym.go(View::Templates, t);
                        gym.focus = gym.focus.min(gym.templates.len());
                        self.flash("Workout deleted");
                    }
                }
            }
            (View::Edit(t), Action::Back) => gym.go(View::Templates, t),
            (View::Group(t), Action::Select) => {
                let groups = gym.pick_groups(t);
                match groups.get(focus) {
                    Some(&(g, ..)) => gym.go(View::Pick(t, g), 0),
                    None => {
                        self.keyboard = Some(Keyboard::new(Purpose::GymExercise(t, None), ""));
                    }
                }
            }
            (View::Group(t), Action::Back) => {
                let add = gym.templates.get(t).map_or(0, |t| t.exercises.len()) + 1;
                gym.go(View::Edit(t), add);
            }
            (View::Pick(t, g), Action::Select) => {
                let name = gym.pick_items(t, g).get(focus)?.clone();
                let template = gym.templates.get_mut(t)?;
                // A new exercise takes the unit of the one above it.
                let unit = template.exercises.last().map_or(Unit::Kg, |e| e.unit);
                template.exercises.push(Exercise {
                    name: name.clone(),
                    sets: DEFAULT_SETS,
                    unit,
                });
                gym.save_templates();
                if gym.pick_items(t, g).is_empty() {
                    let row = gym.pick_groups(t).len();
                    gym.go(View::Group(t), row.saturating_sub(1));
                } else {
                    gym.focus = focus.min(gym.row_count() - 1);
                }
                self.flash(format!("Added {name}"));
            }
            (View::Pick(t, g), Action::Back) => {
                let row = gym.pick_groups(t).iter().position(|&(i, ..)| i == g);
                gym.go(View::Group(t), row.unwrap_or(0));
            }
            (View::Exercise(t, e), Action::Select) => {
                let exercises = &mut gym.templates.get_mut(t)?.exercises;
                let name = exercises.get(e)?.name.clone();
                match focus {
                    0 => {
                        self.keyboard = Some(Keyboard::new(Purpose::GymExercise(t, Some(e)), name));
                    }
                    1 => gym.adjusting = true,
                    2 => {
                        let exercise = exercises.get_mut(e)?;
                        exercise.unit = exercise.unit.other();
                        gym.save_templates();
                    }
                    3 if e > 0 => {
                        exercises.swap(e, e - 1);
                        gym.view = View::Exercise(t, e - 1);
                        gym.save_templates();
                    }
                    4 if e + 1 < exercises.len() => {
                        exercises.swap(e, e + 1);
                        gym.view = View::Exercise(t, e + 1);
                        gym.save_templates();
                    }
                    5 if !gym.armed => gym.armed = true,
                    5 => {
                        exercises.remove(e);
                        gym.save_templates();
                        gym.go(View::Edit(t), e + 1);
                        gym.focus = gym.focus.min(gym.row_count() - 1);
                    }
                    _ => {}
                }
            }
            (View::Exercise(t, e), Action::Back) => gym.go(View::Edit(t), e + 1),
            (_, Action::Home) => {
                gym.go(View::Templates, 0);
                return None;
            }
            _ => return None,
        }
        Some(Effect::None)
    }
}

/// Today's date and the time now in the player's zone: "2026-12-18", "17:38".
fn local_now(ui: &Ui, model: &AppModel) -> (String, String) {
    let t = crate::time_zone::rule(model).local(crate::time_zone::now(ui));
    (
        format!("{:04}-{:02}-{:02}", t.year, t.month, t.day),
        format!("{:02}:{:02}", t.hour, t.minute),
    )
}

#[cfg(test)]
#[path = "gym_tests.rs"]
mod tests;
