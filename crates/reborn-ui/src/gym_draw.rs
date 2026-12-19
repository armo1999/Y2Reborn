//! Gym's pages, drawn to cost the Y2 as little as possible: flat greyscale rectangles and text,
//! no pictures, no colour and no motion (the focus jumps, nothing slides or fades, so a press
//! draws one frame and the loop goes back to sleep). The workout page follows the familiar
//! table: Set, Previous, kg, Reps and a tick.
use crate::{
    canvas::{Canvas, Icon},
    components,
    gym::{Field, Row, View, Workout},
    gym_data::{weight_text, SetLog, Unit},
    text::{self, Face},
    theme::{color, HEIGHT, WIDTH},
    Ui,
};

const TOP: f32 = 40.;
const ROW_H: f32 = 48.;
/// The workout table's columns: left edges and widths.
const SET_X: f32 = 18.;
const SET_W: f32 = 34.;
const PREV_CX: f32 = 128.;
const PREV_W: f32 = 140.;
const KG_X: f32 = 206.;
const KG_W: f32 = 84.;
const REPS_X: f32 = 298.;
const REPS_W: f32 = 76.;
const TICK_X: f32 = 384.;
const TICK_W: f32 = 62.;
/// The greys: boxes, the focus row, a ticked set's box; white and the text greys do the rest.
const BOX: u32 = color::RING_TRACK;
const FOCUS: u32 = 0x2E3035FF;
const TICKED: u32 = 0x6A6D74FF;

/// The focused row: a plain grey bar, with no glide.
fn focus_bar(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
    c.rrect(x, y, w, h, 10., FOCUS);
}

pub(crate) fn draw(c: &mut Canvas, ui: &Ui) {
    let gym = &ui.gym;
    let view = if gym.workout.is_some() {
        View::Workout
    } else {
        gym.view
    };
    let title = match view {
        View::Templates => "Gym".to_owned(),
        View::Edit(t) => gym
            .templates
            .get(t)
            .map_or_else(|| "Gym".into(), |t| t.name.clone()),
        View::Exercise(t, e) => gym
            .templates
            .get(t)
            .and_then(|t| t.exercises.get(e))
            .map_or_else(|| "Gym".into(), |e| e.name.clone()),
        View::Group(_) => "Add Exercise".to_owned(),
        View::Pick(t, g) => gym
            .pick_groups(t)
            .iter()
            .find(|&&(i, ..)| i == g)
            .map_or_else(|| "Add Exercise".into(), |&(_, name, _)| name.to_owned()),
        View::Workout => gym
            .workout
            .as_ref()
            .map_or_else(|| "Gym".into(), |w| w.name.clone()),
    };
    match view {
        View::Workout => {
            if let Some(w) = &gym.workout {
                workout(c, ui, w);
            }
        }
        _ => plan(c, ui, view),
    }
    // Rows that scrolled up go under the status bar.
    c.rect(0., 0., WIDTH, TOP, color::BG);
    // A plain title in place of the status bar: no coloured icons, no clock ticking over.
    c.icon(Icon::Back, 22., 18., 22., color::TEXT);
    let typing = view == View::Workout && gym.editing.is_some();
    let room = if typing { WIDTH - 230. } else { WIDTH - 60. };
    c.text_mid(44., 18., room, &title, Face::S15, color::TEXT);
    if typing {
        c.text_mid_right(
            WIDTH - 16.,
            18.,
            "Hold Select: type",
            Face::R13,
            color::MUTED,
        );
    }
    // Nothing on these pages moves.
    c.moving.clear();
}

/// A plain list row: label on the left, detail on the right.
struct Line {
    label: String,
    detail: String,
    tint: u32,
}

fn line(label: impl Into<String>, detail: impl Into<String>, tint: u32) -> Line {
    Line {
        label: label.into(),
        detail: detail.into(),
        tint,
    }
}

/// "18 Dec" from "2026-12-18".
fn short_date(date: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = date.split('-').skip(1);
    let month = parts.next().and_then(|m| m.parse::<usize>().ok());
    let day = parts.next().and_then(|d| d.parse::<u32>().ok());
    match (month, day) {
        (Some(m @ 1..=12), Some(d)) => format!("{d} {}", MONTHS[m - 1]),
        _ => date.to_owned(),
    }
}

fn sets_text(n: u8) -> String {
    if n == 1 {
        "1 set".into()
    } else {
        format!("{n} sets")
    }
}

fn plan(c: &mut Canvas, ui: &Ui, view: View) {
    let gym = &ui.gym;
    let mut hint = "";
    let lines: Vec<Line> = match view {
        View::Templates => {
            let mut lines: Vec<Line> = gym
                .templates
                .iter()
                .map(|t| {
                    let when = gym
                        .history
                        .last_done(&t.name)
                        .map_or_else(|| "Not done yet".into(), short_date);
                    let count = t.exercises.len();
                    let what = if count == 1 {
                        "1 exercise".to_owned()
                    } else {
                        format!("{count} exercises")
                    };
                    line(t.name.clone(), format!("{what} · {when}"), color::TEXT)
                })
                .collect();
            lines.push(line("+ New Workout", "", color::TEXT));
            hint = if gym.templates.is_empty() {
                "Or write them in Gym/templates.txt over USB"
            } else {
                "Select starts · Hold Select edits"
            };
            lines
        }
        View::Edit(t) => {
            let Some(template) = gym.templates.get(t) else {
                return;
            };
            let mut lines = vec![line("Name", template.name.clone(), color::TEXT)];
            lines.extend(template.exercises.iter().map(|e| {
                let detail = format!("{} · {}", sets_text(e.sets), e.unit.label());
                line(e.name.clone(), detail, color::TEXT)
            }));
            lines.push(line("+ Add Exercise", "", color::TEXT));
            lines.push(if gym.armed {
                line("Press again to delete", "", color::MUTED)
            } else {
                line("Delete Workout", "", color::MUTED)
            });
            lines
        }
        View::Exercise(t, e) => {
            let Some(exercise) = gym.templates.get(t).and_then(|t| t.exercises.get(e)) else {
                return;
            };
            let sets = if gym.adjusting {
                format!("‹ {} ›", sets_text(exercise.sets))
            } else {
                sets_text(exercise.sets)
            };
            if gym.adjusting {
                hint = "Turn the wheel, then press Select";
            }
            vec![
                line("Name", exercise.name.clone(), color::TEXT),
                line("Sets", sets, color::TEXT),
                line("Unit", exercise.unit.label(), color::TEXT),
                line("Move Up", "", if e > 0 { color::TEXT } else { color::DIM }),
                line(
                    "Move Down",
                    "",
                    if e + 1 < gym.templates[t].exercises.len() {
                        color::TEXT
                    } else {
                        color::DIM
                    },
                ),
                if gym.armed {
                    line("Press again to remove", "", color::MUTED)
                } else {
                    line("Remove Exercise", "", color::MUTED)
                },
            ]
        }
        View::Group(t) => {
            let mut lines: Vec<Line> = gym
                .pick_groups(t)
                .into_iter()
                .map(|(_, name, count)| line(name, count.to_string(), color::TEXT))
                .collect();
            lines.push(line("Type a name…", "", color::MUTED));
            lines
        }
        View::Pick(t, g) => gym
            .pick_items(t, g)
            .into_iter()
            .map(|name| line(name, "", color::TEXT))
            .collect(),
        View::Workout => return,
    };
    let bottom = if hint.is_empty() {
        HEIGHT
    } else {
        HEIGHT - 24.
    };
    let visible = (((bottom - TOP) / ROW_H).floor() as usize).max(1);
    let focus = gym.focus.min(lines.len().saturating_sub(1));
    let first = focus
        .saturating_sub(visible - 1)
        .min(lines.len().saturating_sub(visible));
    for (i, row) in lines.iter().enumerate().skip(first).take(visible) {
        let y = TOP + 2. + (i - first) as f32 * ROW_H;
        let mid = y + ROW_H / 2.;
        let selected = i == focus;
        if selected {
            focus_bar(c, 10., y + 2., WIDTH - 26., ROW_H - 4.);
        } else if i > first && i - 1 != focus {
            c.rect(28., y, WIDTH - 52., 1., color::RULE);
        }
        let face = if selected { Face::S17 } else { Face::R17 };
        let detail_w = if row.detail.is_empty() {
            0.
        } else {
            text::width(Face::R13, &row.detail).min(200.) + 16.
        };
        c.text_mid(28., mid, WIDTH - 56. - detail_w, &row.label, face, row.tint);
        if !row.detail.is_empty() {
            let detail = text::fit(Face::R13, &row.detail, 200.);
            let tint = if selected && gym.adjusting {
                color::TEXT
            } else {
                color::MUTED
            };
            c.text_mid_right(WIDTH - 30., mid, &detail, Face::R13, tint);
        }
    }
    components::scroll_rail(
        c,
        TOP + 4.,
        bottom - TOP - 8.,
        first,
        lines.len(),
        visible,
        color::TEXT,
    );
    if !hint.is_empty() {
        c.text_center(WIDTH / 2., HEIGHT - 10., hint, Face::R13, color::DIM);
    }
}

/// One drawn line of the workout page.
#[derive(Clone, Copy)]
enum Part {
    Heading(usize),
    Columns(usize),
    Focus(Row),
}

/// Heights of the workout page's lines.
fn part_height(part: Part) -> f32 {
    match part {
        Part::Heading(_) => 34.,
        Part::Columns(_) => 20.,
        Part::Focus(Row::Set(..)) => 38.,
        Part::Focus(Row::AddSet(_)) => 40.,
        Part::Focus(Row::Finish | Row::Discard) => 46.,
    }
}

fn parts(w: &Workout) -> Vec<Part> {
    let mut parts = vec![];
    for (e, ex) in w.exercises.iter().enumerate() {
        parts.push(Part::Heading(e));
        if !ex.sets.is_empty() {
            parts.push(Part::Columns(e));
        }
        parts.extend((0..ex.sets.len()).map(|s| Part::Focus(Row::Set(e, s))));
        parts.push(Part::Focus(Row::AddSet(e)));
    }
    parts.push(Part::Focus(Row::Finish));
    parts.push(Part::Focus(Row::Discard));
    parts
}

/// Last time's set in the exercise's unit ("45 kg × 7"), rounded to a half if it was logged in
/// the other.
fn prev_text(set: Option<&SetLog>, unit: Unit) -> String {
    set.map_or_else(
        || "—".into(),
        |s| {
            let s = s.start_in(unit);
            format!("{} {} × {}", weight_text(s.weight), unit.short(), s.reps)
        },
    )
}

fn workout(c: &mut Canvas, ui: &Ui, w: &Workout) {
    let gym = &ui.gym;
    let parts = parts(w);
    // Lay out: each part's top, and the focused row's span (with its exercise's name above
    // the first set, so the name scrolls in with it).
    let focus_row = w.rows().get(gym.focus).copied();
    let mut y = 6.;
    let mut tops = Vec::with_capacity(parts.len());
    let mut span = (0., 0.);
    let mut heading_top = 0.;
    for part in &parts {
        tops.push(y);
        match part {
            Part::Heading(_) => heading_top = y,
            Part::Focus(row) if Some(*row) == focus_row => {
                let top = match row {
                    Row::Set(_, 0) | Row::AddSet(_) if y - heading_top < 60. => heading_top,
                    _ => y,
                };
                span = (top, y + part_height(*part));
            }
            _ => {}
        }
        y += part_height(*part);
    }
    let total = y + 6.;
    let room = HEIGHT - TOP;
    let mut offset = gym.scroll.get();
    if span.0 - 6. < offset {
        offset = span.0 - 6.;
    }
    if span.1 + 6. > offset + room {
        offset = span.1 + 6. - room;
    }
    offset = offset.clamp(0., (total - room).max(0.));
    gym.scroll.set(offset);
    for (part, top) in parts.iter().zip(&tops) {
        let y = TOP + top - offset;
        let h = part_height(*part);
        if y + h < TOP || y > HEIGHT {
            continue;
        }
        match *part {
            Part::Heading(e) => {
                let name = &w.exercises[e].name;
                c.text_mid(
                    SET_X,
                    y + h / 2. + 2.,
                    WIDTH - 40.,
                    name,
                    Face::S17,
                    color::TEXT,
                );
            }
            Part::Columns(e) => {
                let cy = y + h / 2.;
                let col = |c: &mut Canvas, cx: f32, label: &str| {
                    c.text_mid_center(cx, cy, label, Face::R13, color::MUTED);
                };
                col(c, SET_X + SET_W / 2., "Set");
                col(c, PREV_CX, "Previous");
                col(c, KG_X + KG_W / 2., w.exercises[e].unit.label());
                col(c, REPS_X + REPS_W / 2., "Reps");
                c.icon(Icon::Check, TICK_X + TICK_W / 2., cy, 14., color::MUTED);
            }
            Part::Focus(row) => {
                let selected = Some(row) == focus_row;
                focus_part(c, ui, w, row, y, h, selected);
            }
        }
    }
    let rows = w.rows().len();
    let shown = ((room / 40.) as usize).max(1);
    let position = (offset / (total - room).max(1.) * rows.saturating_sub(shown) as f32) as usize;
    components::scroll_rail(c, TOP + 4., room - 8., position, rows, shown, color::TEXT);
}

fn focus_part(c: &mut Canvas, ui: &Ui, w: &Workout, row: Row, y: f32, h: f32, selected: bool) {
    let gym = &ui.gym;
    let cy = y + h / 2.;
    match row {
        Row::Set(e, s) => {
            let ex = &w.exercises[e];
            let set = ex.sets[s];
            if selected {
                focus_bar(c, 8., y + 1., WIDTH - 24., h - 2.);
            }
            let bh = h - 10.;
            let by = cy - bh / 2.;
            c.rrect(SET_X, by, SET_W, bh, 7., BOX);
            c.text_mid_center(
                SET_X + SET_W / 2.,
                cy,
                &(s + 1).to_string(),
                Face::S15,
                color::TEXT,
            );
            let prev = text::fit(Face::R15, &prev_text(ex.previous.get(s), ex.unit), PREV_W);
            let prev_tint = if ex.previous.get(s).is_some() {
                color::MUTED
            } else {
                color::DIM
            };
            c.text_mid_center(PREV_CX, cy, &prev, Face::R15, prev_tint);
            let editing = gym.editing.filter(|_| selected).map(|(f, _)| f);
            let value = if set.done || set.touched {
                color::TEXT
            } else {
                color::DIM
            };
            let cell = |c: &mut Canvas, x: f32, w: f32, label: &str, field: Field| {
                if editing == Some(field) {
                    c.rrect(x, by, w, bh, 7., color::TEXT);
                    c.text_mid_center(x + w / 2., cy, label, Face::S17, color::INK);
                } else {
                    c.rrect(x, by, w, bh, 7., BOX);
                    c.text_mid_center(x + w / 2., cy, label, Face::S17, value);
                }
            };
            cell(c, KG_X, KG_W, &weight_text(set.set.weight), Field::Weight);
            cell(c, REPS_X, REPS_W, &set.set.reps.to_string(), Field::Reps);
            let (fill, tick) = if set.done {
                (TICKED, color::TEXT)
            } else {
                (BOX, color::DIM)
            };
            c.rrect(TICK_X, by, TICK_W, bh, 7., fill);
            c.icon(Icon::Check, TICK_X + TICK_W / 2., cy, 18., tick);
        }
        Row::AddSet(_) => {
            let (x, bw, bh) = (SET_X, TICK_X + TICK_W - SET_X, 28.);
            if selected {
                focus_bar(c, 8., y + 3., WIDTH - 24., h - 6.);
            } else {
                c.rrect(x, cy - bh / 2., bw, bh, 8., BOX);
            }
            c.text_mid_center(WIDTH / 2. - 8., cy, "+ Add Set", Face::R15, color::TEXT);
        }
        Row::Finish => {
            let (x, bw, bh) = (SET_X, TICK_X + TICK_W - SET_X, 36.);
            let ink = if selected {
                c.rrect(x, cy - bh / 2., bw, bh, 10., color::TEXT);
                color::INK
            } else {
                c.rrect_outline(x, cy - bh / 2., bw, bh, 10., 2., color::DIM);
                color::TEXT
            };
            let ticked = w
                .exercises
                .iter()
                .flat_map(|e| &e.sets)
                .filter(|s| s.done)
                .count();
            let label = match ticked {
                1 => "Finish · 1 set".to_owned(),
                n => format!("Finish · {n} sets"),
            };
            c.text_mid_center(WIDTH / 2. - 8., cy, &label, Face::S17, ink);
        }
        Row::Discard => {
            if selected {
                focus_bar(c, 8., y + 4., WIDTH - 24., h - 8.);
            }
            let (label, tint) = if gym.armed && selected {
                ("Press again to discard", color::TEXT)
            } else {
                ("Discard Workout", color::MUTED)
            };
            c.text_mid_center(WIDTH / 2. - 8., cy, label, Face::R15, tint);
        }
    }
}
