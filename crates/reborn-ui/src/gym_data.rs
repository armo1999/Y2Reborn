//! Gym's files: the workout templates (`Gym/templates.txt`, written on the player or over USB),
//! the log of finished workouts (`Gym/workouts.csv`, one row per set, for a spreadsheet) and the
//! last session of each exercise read back from that log. Each exercise has its own unit (kg or
//! lbs, as the machine is marked). Weights are kept in hundredths of the unit they were entered
//! in, so 1.25 kg and 2.5 lb plates add up exactly; the log has both, for a sheet in either.
use std::collections::HashMap;

/// The log's first line.
pub const CSV_HEADER: &str = "date,time,workout,exercise,set,weight_kg,weight_lbs,reps,unit";
/// Sets a new exercise starts with, and the most an exercise can have.
pub const DEFAULT_SETS: u8 = 3;
pub const MAX_SETS: u8 = 12;
/// Kilograms in a pound.
const KG_PER_LB: f64 = 0.453_592_37;

/// What a new templates file says, so it can be written by hand too.
pub const TEMPLATES_HELP: &str = "\
# Gym workouts. Edit here or on the player (Home > Gym).
# A line in [brackets] starts a workout; each line under it is an exercise.
# End an exercise with x and a number for its sets (x3 when left out), and
# lbs for a machine marked in pounds (kg when left out), e.g.
#   [Push]
#   Incline Bench Press x3
#   Chest Press Machine x4 lbs
";

/// Ready-made exercises to pick from, by muscle group: (group, exercises). Names follow the
/// usual gym-app wording, with the equipment in brackets where it matters.
pub const BANK: [(&str, &[&str]); 6] = [
    (
        "Chest",
        &[
            "Bench Press (Barbell)",
            "Incline Bench Press (Barbell)",
            "Decline Bench Press (Barbell)",
            "Close-Grip Bench Press (Barbell)",
            "Bench Press (Dumbbell)",
            "Incline Bench Press (Dumbbell)",
            "Decline Bench Press (Dumbbell)",
            "Chest Fly (Dumbbell)",
            "Incline Chest Fly (Dumbbell)",
            "Chest Press (Machine)",
            "Incline Chest Press (Machine)",
            "Chest Fly (Machine)",
            "Pec Deck (Machine)",
            "Chest Fly (Cable)",
            "Low Cable Fly",
            "High Cable Fly",
            "Chest Press (Cable)",
            "Smith Machine Bench Press",
            "Push-Up",
            "Chest Dip",
            "Chest Dip (Assisted)",
        ],
    ),
    (
        "Back",
        &[
            "Deadlift (Barbell)",
            "Sumo Deadlift (Barbell)",
            "Rack Pull (Barbell)",
            "Bent Over Row (Barbell)",
            "Pendlay Row (Barbell)",
            "T-Bar Row",
            "One-Arm Row (Dumbbell)",
            "Chest Supported Row (Dumbbell)",
            "Seated Row (Machine)",
            "Chest Supported Row (Machine)",
            "Seated Cable Row",
            "One-Arm Cable Row",
            "Lat Pulldown (Cable)",
            "Close-Grip Lat Pulldown (Cable)",
            "Lat Pulldown (Machine)",
            "Straight Arm Pulldown (Cable)",
            "Pullover (Dumbbell)",
            "Pull-Up",
            "Pull-Up (Assisted)",
            "Chin-Up",
            "Back Extension",
            "Back Extension (Machine)",
            "Face Pull (Cable)",
        ],
    ),
    (
        "Shoulders",
        &[
            "Overhead Press (Barbell)",
            "Push Press (Barbell)",
            "Shoulder Press (Dumbbell)",
            "Arnold Press (Dumbbell)",
            "Shoulder Press (Machine)",
            "Shoulder Press (Smith Machine)",
            "Lateral Raise (Dumbbell)",
            "Lateral Raise (Cable)",
            "Lateral Raise (Machine)",
            "Front Raise (Dumbbell)",
            "Front Raise (Cable)",
            "Front Raise (Barbell)",
            "Rear Delt Fly (Dumbbell)",
            "Rear Delt Fly (Machine)",
            "Rear Delt Fly (Cable)",
            "Upright Row (Barbell)",
            "Upright Row (Cable)",
            "Shrug (Barbell)",
            "Shrug (Dumbbell)",
            "Shrug (Machine)",
        ],
    ),
    (
        "Arms",
        &[
            "Bicep Curl (Barbell)",
            "EZ Bar Curl (Barbell)",
            "Bicep Curl (Dumbbell)",
            "Hammer Curl (Dumbbell)",
            "Incline Curl (Dumbbell)",
            "Concentration Curl (Dumbbell)",
            "Preacher Curl (Barbell)",
            "Preacher Curl (Dumbbell)",
            "Preacher Curl (Machine)",
            "Bicep Curl (Cable)",
            "Hammer Curl (Cable)",
            "Bicep Curl (Machine)",
            "Triceps Pushdown (Cable)",
            "Rope Pushdown (Cable)",
            "Overhead Triceps Extension (Cable)",
            "Overhead Triceps Extension (Dumbbell)",
            "Skull Crusher (Barbell)",
            "Skull Crusher (Dumbbell)",
            "Triceps Kickback (Dumbbell)",
            "Triceps Extension (Machine)",
            "Triceps Dip",
            "Triceps Dip (Assisted)",
            "Triceps Dip (Machine)",
            "Wrist Curl (Barbell)",
            "Wrist Curl (Dumbbell)",
        ],
    ),
    (
        "Legs",
        &[
            "Squat (Barbell)",
            "Front Squat (Barbell)",
            "Squat (Smith Machine)",
            "Goblet Squat (Dumbbell)",
            "Hack Squat (Machine)",
            "Leg Press (Machine)",
            "Single Leg Press (Machine)",
            "Leg Extension (Machine)",
            "Seated Leg Curl (Machine)",
            "Lying Leg Curl (Machine)",
            "Standing Leg Curl (Machine)",
            "Romanian Deadlift (Barbell)",
            "Romanian Deadlift (Dumbbell)",
            "Stiff Leg Deadlift (Barbell)",
            "Good Morning (Barbell)",
            "Lunge (Barbell)",
            "Lunge (Dumbbell)",
            "Walking Lunge (Dumbbell)",
            "Reverse Lunge (Dumbbell)",
            "Bulgarian Split Squat (Dumbbell)",
            "Step-Up (Dumbbell)",
            "Hip Thrust (Barbell)",
            "Hip Thrust (Machine)",
            "Glute Bridge (Barbell)",
            "Glute Kickback (Cable)",
            "Glute Kickback (Machine)",
            "Hip Abduction (Machine)",
            "Hip Adduction (Machine)",
            "Standing Calf Raise (Machine)",
            "Standing Calf Raise (Barbell)",
            "Standing Calf Raise (Dumbbell)",
            "Seated Calf Raise (Machine)",
            "Calf Press (Machine)",
        ],
    ),
    (
        "Core",
        &[
            "Crunch",
            "Crunch (Machine)",
            "Cable Crunch",
            "Sit-Up",
            "Decline Sit-Up",
            "Hanging Leg Raise",
            "Hanging Knee Raise",
            "Captain's Chair Leg Raise",
            "Plank",
            "Side Plank",
            "Russian Twist",
            "Wood Chop (Cable)",
            "Pallof Press (Cable)",
            "Ab Wheel",
            "Torso Rotation (Machine)",
        ],
    ),
];
/// The extra group after the bank: exercises already in a workout or in the log.
pub const OWN_GROUP: &str = "Your Exercises";

/// The unit an exercise's weights are entered and shown in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Unit {
    #[default]
    Kg,
    Lbs,
}

impl Unit {
    pub fn label(self) -> &'static str {
        match self {
            Unit::Kg => "kg",
            Unit::Lbs => "lbs",
        }
    }
    /// After a number: "40 kg", "90 lb".
    pub fn short(self) -> &'static str {
        match self {
            Unit::Kg => "kg",
            Unit::Lbs => "lb",
        }
    }
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "kg" | "kgs" => Some(Unit::Kg),
            "lb" | "lbs" => Some(Unit::Lbs),
            _ => None,
        }
    }
    pub fn other(self) -> Self {
        match self {
            Unit::Kg => Unit::Lbs,
            Unit::Lbs => Unit::Kg,
        }
    }
    /// The wheel's step and Previous / Next's finer one, in hundredths.
    pub fn steps(self) -> (i32, i32) {
        match self {
            Unit::Kg => (250, 50),
            Unit::Lbs => (500, 100),
        }
    }
}

/// `weight` (hundredths of `from`) in hundredths of `to`.
pub fn convert(weight: i32, from: Unit, to: Unit) -> i32 {
    match (from, to) {
        (Unit::Kg, Unit::Lbs) => (f64::from(weight) / KG_PER_LB).round() as i32,
        (Unit::Lbs, Unit::Kg) => (f64::from(weight) * KG_PER_LB).round() as i32,
        _ => weight,
    }
}

/// A weight from another unit rounded to the nearest half of `to` (a starting value).
pub fn convert_rounded(weight: i32, from: Unit, to: Unit) -> i32 {
    if from == to {
        return weight;
    }
    (f64::from(convert(weight, from, to)) / 50.).round() as i32 * 50
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exercise {
    pub name: String,
    pub sets: u8,
    pub unit: Unit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    pub name: String,
    pub exercises: Vec<Exercise>,
}

/// One set as logged: weight in hundredths of `unit`, and reps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SetLog {
    pub weight: i32,
    pub reps: u16,
    pub unit: Unit,
}

impl SetLog {
    /// The weight in hundredths of `to`.
    pub fn weight_in(&self, to: Unit) -> i32 {
        convert(self.weight, self.unit, to)
    }
    /// The set as a starting value in `to`.
    pub fn start_in(&self, to: Unit) -> Self {
        Self {
            weight: convert_rounded(self.weight, self.unit, to),
            reps: self.reps,
            unit: to,
        }
    }
}

/// What the log says about earlier workouts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    /// Per exercise (lower case): the sets of its latest session.
    last: HashMap<String, (String, Vec<SetLog>)>,
    /// Per workout (lower case): the date it was last done.
    done: HashMap<String, String>,
    /// Each exercise as last spelled in the log, by lower case.
    names: HashMap<String, String>,
}

impl History {
    /// The sets of the exercise's latest session, in order.
    pub fn last_sets(&self, exercise: &str) -> &[SetLog] {
        self.last
            .get(&exercise.trim().to_lowercase())
            .map_or(&[], |(_, sets)| sets.as_slice())
    }
    /// The exercises in the log, as spelled there.
    pub fn exercise_names(&self) -> impl Iterator<Item = &str> {
        self.names.values().map(String::as_str)
    }
    /// The date (YYYY-MM-DD) the workout was last done.
    pub fn last_done(&self, workout: &str) -> Option<&str> {
        self.done
            .get(&workout.trim().to_lowercase())
            .map(String::as_str)
    }
    /// Take in one logged set; rows come oldest first, a new session replaces the old.
    fn add(&mut self, session: &str, date: &str, workout: &str, exercise: &str, set: SetLog) {
        let entry = self
            .last
            .entry(exercise.trim().to_lowercase())
            .or_insert_with(|| (session.to_owned(), vec![]));
        if entry.0 != session {
            *entry = (session.to_owned(), vec![]);
        }
        entry.1.push(set);
        self.names
            .insert(exercise.trim().to_lowercase(), exercise.trim().to_owned());
        self.done
            .insert(workout.trim().to_lowercase(), date.to_owned());
    }
    /// Take in rows as `log_rows` writes them: each set in the unit it was entered in. A row with
    /// one weight column and no unit reads as kg.
    pub fn add_rows(&mut self, csv: &str) {
        for line in csv.lines() {
            let fields = split_csv(line);
            let (date, time, workout, exercise, weight, reps, unit) = match fields.as_slice() {
                [d, t, w, e, _set, kg, lbs, reps, unit, ..] => {
                    let unit = Unit::parse(unit).unwrap_or_default();
                    let weight = if unit == Unit::Lbs { lbs } else { kg };
                    (d, t, w, e, weight, reps, unit)
                }
                [d, t, w, e, _set, kg, reps] => (d, t, w, e, kg, reps, Unit::Kg),
                _ => continue,
            };
            let (Some(weight), Ok(reps)) = (parse_weight(weight), reps.trim().parse::<u16>())
            else {
                continue;
            };
            let session = format!("{date} {time} {workout}");
            let set = SetLog { weight, reps, unit };
            self.add(&session, date, workout, exercise, set);
        }
    }
}

/// The log read back: the header and any line that is not a set are passed over.
pub fn parse_history(csv: &str) -> History {
    let mut history = History::default();
    history.add_rows(csv);
    history
}

/// "40", "42.5", "41.25" or "-30".
pub fn weight_text(weight: i32) -> String {
    let sign = if weight < 0 { "-" } else { "" };
    let (whole, part) = (weight.unsigned_abs() / 100, weight.unsigned_abs() % 100);
    match part {
        0 => format!("{sign}{whole}"),
        p if p % 10 == 0 => format!("{sign}{whole}.{}", p / 10),
        p => format!("{sign}{whole}.{p:02}"),
    }
}

/// A weight as typed in the log ("42.5", "-30", "40,5"), in hundredths.
pub fn parse_weight(text: &str) -> Option<i32> {
    let text = text.trim().replace(',', ".");
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.as_str()),
    };
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty() && part.is_empty() {
        return None;
    }
    let whole: i32 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let part: String = part.chars().chain("00".chars()).take(2).collect();
    let value = whole
        .checked_mul(100)?
        .checked_add(part.parse::<i32>().ok()?)?;
    Some(if negative { -value } else { value })
}

/// "Name x3 lbs", "Name x3", "Name lbs" or "Name" (three sets, kg).
fn parse_exercise(line: &str) -> Exercise {
    let mut name = line.trim();
    let mut unit = Unit::Kg;
    let mut sets = DEFAULT_SETS;
    if let Some((rest, last)) = name.rsplit_once(char::is_whitespace) {
        if let Some(u) = Unit::parse(last).filter(|_| !rest.trim().is_empty()) {
            unit = u;
            name = rest.trim_end();
        }
    }
    if let Some((rest, last)) = name.rsplit_once(char::is_whitespace) {
        let count = last.strip_prefix(['x', 'X', '×']).unwrap_or("");
        if let Ok(n) = count.parse::<u8>() {
            if !rest.trim().is_empty() {
                sets = n.clamp(1, MAX_SETS);
                name = rest.trim_end();
            }
        }
    }
    Exercise {
        name: name.to_owned(),
        sets,
        unit,
    }
}

/// The templates file read: comments (#) and blank lines are passed over; exercises before the
/// first [workout] go to one called "Workout".
pub fn parse_templates(text: &str) -> Vec<Template> {
    let mut out: Vec<Template> = vec![];
    for line in text.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push(Template {
                name: name.trim().to_owned(),
                exercises: vec![],
            });
            continue;
        }
        if out.is_empty() {
            out.push(Template {
                name: "Workout".into(),
                exercises: vec![],
            });
        }
        if let Some(last) = out.last_mut() {
            last.exercises.push(parse_exercise(line));
        }
    }
    out
}

pub fn format_templates(templates: &[Template]) -> String {
    let mut out = String::from(TEMPLATES_HELP);
    for t in templates {
        out.push_str(&format!("\n[{}]\n", t.name));
        for e in &t.exercises {
            let unit = if e.unit == Unit::Lbs { " lbs" } else { "" };
            out.push_str(&format!("{} x{}{unit}\n", e.name, e.sets));
        }
    }
    out
}

/// A CSV field, quoted when it holds a comma, quote or line break.
pub fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// One CSV line's fields (quoted fields may hold commas and doubled quotes).
pub fn split_csv(line: &str) -> Vec<String> {
    let mut fields = vec![];
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.trim_end_matches(['\r', '\n']).chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            ('"', true) => quoted = false,
            ('"', false) if field.is_empty() => quoted = true,
            (',', false) => fields.push(std::mem::take(&mut field)),
            (c, _) => field.push(c),
        }
    }
    fields.push(field);
    fields
}

/// The log's rows for a finished workout's ticked sets: the weight in kg and in lbs (the unit
/// entered as it was, the other converted to two decimals), the reps and the unit entered.
pub fn log_rows(date: &str, time: &str, workout: &str, sets: &[(&str, usize, SetLog)]) -> String {
    sets.iter()
        .map(|(exercise, n, set)| {
            format!(
                "{date},{time},{},{},{n},{},{},{},{}\n",
                csv_field(workout),
                csv_field(exercise),
                weight_text(set.weight_in(Unit::Kg)),
                weight_text(set.weight_in(Unit::Lbs)),
                set.reps,
                set.unit.label()
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(weight: i32, reps: u16, unit: Unit) -> SetLog {
        SetLog { weight, reps, unit }
    }

    #[test]
    fn weights_round_trip() {
        for (w, t) in [
            (4000, "40"),
            (4250, "42.5"),
            (4125, "41.25"),
            (-3000, "-30"),
            (50, "0.5"),
            (-250, "-2.5"),
        ] {
            assert_eq!(weight_text(w), t);
            assert_eq!(parse_weight(t), Some(w));
        }
        assert_eq!(parse_weight("40,5"), Some(4050));
        assert_eq!(parse_weight(""), None);
        assert_eq!(parse_weight("kg"), None);
    }

    #[test]
    fn kg_and_lbs_convert() {
        assert_eq!(convert(10_000, Unit::Kg, Unit::Lbs), 22_046);
        assert_eq!(convert(22_500, Unit::Lbs, Unit::Kg), 10_206);
        assert_eq!(convert_rounded(4500, Unit::Kg, Unit::Lbs), 9900);
        assert_eq!(convert_rounded(4500, Unit::Kg, Unit::Kg), 4500);
        assert_eq!(
            set(4500, 7, Unit::Kg).start_in(Unit::Lbs),
            set(9900, 7, Unit::Lbs)
        );
        assert_eq!(Unit::parse("LBS"), Some(Unit::Lbs));
    }

    #[test]
    fn templates_read_and_write() {
        let text = "# mine\n[Push]\nIncline Bench Press (Barbell) x4\nChest Dip\n\n[Legs]\n\
                    Squat X5\nLeg Press 45° x 2\nHack Squat x3 lbs\nCalf Raise LB\n";
        let t = parse_templates(text);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].name, "Push");
        assert_eq!(
            t[0].exercises,
            [
                Exercise {
                    name: "Incline Bench Press (Barbell)".into(),
                    sets: 4,
                    unit: Unit::Kg
                },
                Exercise {
                    name: "Chest Dip".into(),
                    sets: 3,
                    unit: Unit::Kg
                }
            ]
        );
        assert_eq!(t[1].exercises[0].sets, 5);
        // "x 2" is not a count: the whole line is the name.
        assert_eq!(t[1].exercises[1].name, "Leg Press 45° x 2");
        assert_eq!(
            t[1].exercises[2],
            Exercise {
                name: "Hack Squat".into(),
                sets: 3,
                unit: Unit::Lbs
            }
        );
        assert_eq!(
            (t[1].exercises[3].name.as_str(), t[1].exercises[3].unit),
            ("Calf Raise", Unit::Lbs)
        );
        assert_eq!(parse_templates(&format_templates(&t)), t);
        // Exercises with no workout above them still count; a lone word is a name.
        assert_eq!(parse_templates("Curl x2")[0].name, "Workout");
        assert_eq!(parse_templates("lbs")[0].exercises[0].name, "lbs");
    }

    #[test]
    fn csv_rows_have_both_units_and_quote_commas() {
        let row = log_rows(
            "2026-12-18",
            "17:38",
            "Push, heavy",
            &[
                ("Dip \"assisted\"", 1, set(-3000, 8, Unit::Kg)),
                ("Chest Press", 1, set(9000, 10, Unit::Lbs)),
            ],
        );
        assert_eq!(
            row,
            "2026-12-18,17:38,\"Push, heavy\",\"Dip \"\"assisted\"\"\",1,-30,-66.14,8,kg\n\
             2026-12-18,17:38,\"Push, heavy\",Chest Press,1,40.82,90,10,lbs\n"
        );
        assert_eq!(
            split_csv(row.lines().next().unwrap()),
            [
                "2026-12-18",
                "17:38",
                "Push, heavy",
                "Dip \"assisted\"",
                "1",
                "-30",
                "-66.14",
                "8",
                "kg"
            ]
        );
        // Read back exactly as entered.
        let h = parse_history(&row);
        assert_eq!(h.last_sets("chest press"), [set(9000, 10, Unit::Lbs)]);
        assert_eq!(h.last_sets("dip \"assisted\""), [set(-3000, 8, Unit::Kg)]);
    }

    #[test]
    fn history_keeps_each_exercises_latest_session() {
        let csv = format!(
            "{CSV_HEADER}\n\
             2026-12-11,17:00,Push,Bench,1,40,10\n\
             2026-12-11,17:00,Push,Bench,2,40,9\n\
             2026-12-11,17:00,Push,Dip,1,-30,8\n\
             2026-12-15,18:00,Upper,Bench,1,45,7\n\
             garbage line\n"
        );
        let h = parse_history(&csv);
        assert_eq!(h.last_sets("bench"), [set(4500, 7, Unit::Kg)]);
        assert_eq!(h.last_sets("Dip").len(), 1);
        assert!(h.last_sets("Squat").is_empty());
        assert_eq!(h.last_done("push"), Some("2026-12-11"));
        assert_eq!(h.last_done("Upper"), Some("2026-12-15"));
    }
}
