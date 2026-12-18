//! Gym's files: the workout templates (`Gym/templates.txt`, written on the player or over USB),
//! the log of finished workouts (`Gym/workouts.csv`, one row per set, for a spreadsheet) and the
//! last session of each exercise read back from that log. Weights are kept in hundredths of a
//! kilogram so 1.25 kg plates add up exactly.
use std::collections::HashMap;

/// The log's first line.
pub const CSV_HEADER: &str = "date,time,workout,exercise,set,weight_kg,reps";
/// Sets a new exercise starts with, and the most an exercise can have.
pub const DEFAULT_SETS: u8 = 3;
pub const MAX_SETS: u8 = 12;

/// What a new templates file says, so it can be written by hand too.
pub const TEMPLATES_HELP: &str = "\
# Gym workouts. Edit here or on the player (Home > Gym).
# A line in [brackets] starts a workout; each line under it is an exercise.
# End an exercise with x and a number for its sets (x3 when left out), e.g.
#   [Push]
#   Incline Bench Press x3
#   Chest Dip x4
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exercise {
    pub name: String,
    pub sets: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    pub name: String,
    pub exercises: Vec<Exercise>,
}

/// One set as logged: weight in hundredths of a kilogram, and reps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SetLog {
    pub weight: i32,
    pub reps: u16,
}

/// What the log says about earlier workouts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    /// Per exercise (lower case): the sets of its latest session.
    last: HashMap<String, (String, Vec<SetLog>)>,
    /// Per workout (lower case): the date it was last done.
    done: HashMap<String, String>,
}

impl History {
    /// The sets of the exercise's latest session, in order.
    pub fn last_sets(&self, exercise: &str) -> &[SetLog] {
        self.last
            .get(&exercise.trim().to_lowercase())
            .map_or(&[], |(_, sets)| sets.as_slice())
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
        self.done
            .insert(workout.trim().to_lowercase(), date.to_owned());
    }
    /// Take in the rows of `log_rows` (as written by `log_rows`).
    pub fn add_rows(&mut self, csv: &str) {
        for line in csv.lines() {
            let fields = split_csv(line);
            let [date, time, workout, exercise, _set, weight, reps, ..] = fields.as_slice() else {
                continue;
            };
            let (Some(weight), Ok(reps)) = (parse_weight(weight), reps.trim().parse::<u16>())
            else {
                continue;
            };
            let session = format!("{date} {time} {workout}");
            self.add(&session, date, workout, exercise, SetLog { weight, reps });
        }
    }
}

/// The log read back: the header and any line that is not a set are passed over.
pub fn parse_history(csv: &str) -> History {
    let mut history = History::default();
    history.add_rows(csv);
    history
}

/// "40", "42.5", "41.25" or "-30" kg.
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

/// "Name x3" or "Name" (three sets).
fn parse_exercise(line: &str) -> Exercise {
    let line = line.trim();
    if let Some((name, count)) = line.rsplit_once(|c: char| c.is_whitespace()) {
        let count = count.strip_prefix(['x', 'X', '×']).unwrap_or("");
        if let Ok(sets) = count.parse::<u8>() {
            if !name.trim().is_empty() {
                return Exercise {
                    name: name.trim().to_owned(),
                    sets: sets.clamp(1, MAX_SETS),
                };
            }
        }
    }
    Exercise {
        name: line.to_owned(),
        sets: DEFAULT_SETS,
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
            out.push_str(&format!("{} x{}\n", e.name, e.sets));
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

/// The log's rows for a finished workout's ticked sets.
pub fn log_rows(date: &str, time: &str, workout: &str, sets: &[(&str, usize, SetLog)]) -> String {
    sets.iter()
        .map(|(exercise, n, set)| {
            format!(
                "{date},{time},{},{},{n},{},{}\n",
                csv_field(workout),
                csv_field(exercise),
                weight_text(set.weight),
                set.reps
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn templates_read_and_write() {
        let text = "# mine\n[Push]\nIncline Bench Press (Barbell) x4\nChest Dip\n\n[Legs]\nSquat X5\nLeg Press 45° x 2\n";
        let t = parse_templates(text);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].name, "Push");
        assert_eq!(
            t[0].exercises,
            [
                Exercise {
                    name: "Incline Bench Press (Barbell)".into(),
                    sets: 4
                },
                Exercise {
                    name: "Chest Dip".into(),
                    sets: 3
                }
            ]
        );
        assert_eq!(t[1].exercises[0].sets, 5);
        // "x 2" is not a count: the whole line is the name.
        assert_eq!(t[1].exercises[1].name, "Leg Press 45° x 2");
        assert_eq!(parse_templates(&format_templates(&t)), t);
        // Exercises with no workout above them still count.
        assert_eq!(parse_templates("Curl x2")[0].name, "Workout");
    }

    #[test]
    fn csv_fields_quote_commas_and_quotes() {
        let row = log_rows(
            "2026-12-18",
            "17:38",
            "Push, heavy",
            &[(
                "Dip \"assisted\"",
                1,
                SetLog {
                    weight: -3000,
                    reps: 8,
                },
            )],
        );
        assert_eq!(
            row,
            "2026-12-18,17:38,\"Push, heavy\",\"Dip \"\"assisted\"\"\",1,-30,8\n"
        );
        assert_eq!(
            split_csv(row.trim_end()),
            [
                "2026-12-18",
                "17:38",
                "Push, heavy",
                "Dip \"assisted\"",
                "1",
                "-30",
                "8"
            ]
        );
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
        assert_eq!(
            h.last_sets("bench"),
            [SetLog {
                weight: 4500,
                reps: 7
            }]
        );
        assert_eq!(h.last_sets("Dip").len(), 1);
        assert!(h.last_sets("Squat").is_empty());
        assert_eq!(h.last_done("push"), Some("2026-12-11"));
        assert_eq!(h.last_done("Upper"), Some("2026-12-15"));
    }
}
