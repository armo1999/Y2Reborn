//! Gym's files. The templates and the log of workouts sit in `Gym/` on Internal Storage, so they
//! can be edited and copied over USB; they are read again on each visit to Gym (only when they
//! changed). The open workout is kept in `state/gym-draft.csv` so a restart does not lose it.
use crate::*;
use reborn_ui::gym::{Save, Workout};
use reborn_ui::gym_data;
use std::cell::{Cell, RefCell};
use std::time::SystemTime;

thread_local! {
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    static DRAFT_READ: Cell<bool> = const { Cell::new(false) };
    /// The Gym frame last presented (`frame_hash`), while it is still on the panel.
    static PRESENTED: Cell<Option<u64>> = const { Cell::new(None) };
    /// When the templates file and the log were last read.
    static READ_AT: RefCell<(Option<SystemTime>, Option<SystemTime>)> =
        const { RefCell::new((None, None)) };
}

/// A frame's fingerprint: every quad's place, size, colour and texture.
pub(crate) fn frame_hash(draw: &[reborn_graphics::Quad]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for q in draw {
        [q.x, q.y, q.w, q.h].map(f32::to_bits).hash(&mut h);
        (q.color, q.tex, q.src, q.warp.is_some()).hash(&mut h);
    }
    h.finish()
}
pub(crate) fn presented_frame() -> Option<u64> {
    PRESENTED.get()
}
pub(crate) fn set_presented_frame(hash: Option<u64>) {
    PRESENTED.set(hash);
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Write `text` to `path` through a temporary file, so a cut-off write leaves the old file.
fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Add rows to the log, with the header first in a new file.
fn append_log(path: &Path, rows: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let new = std::fs::metadata(path).map_or(true, |m| m.len() == 0);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if new {
        writeln!(file, "{}", gym_data::CSV_HEADER)?;
    }
    file.write_all(rows.as_bytes())?;
    file.sync_all()
}

impl Runtime {
    fn gym_dir(&self) -> PathBuf {
        self.model.settings.music_directory.join("Gym")
    }
    fn gym_draft_path(&self) -> PathBuf {
        self.root.join("state/gym-draft.csv")
    }
    /// Read the files on arriving at Gym, and write what Gym asked for.
    pub(crate) fn gym_tick(&mut self) {
        let shown = self.model.screen == Screen::Gym && !self.model.screen_off;
        if !shown {
            // A dark or other screen: the next Gym frame is always sent.
            PRESENTED.set(None);
        }
        if shown && !SHOWN.get() {
            self.gym_read();
        }
        SHOWN.set(shown);
        if self.ui.gym.outbox.is_empty() {
            return;
        }
        for save in std::mem::take(&mut self.ui.gym.outbox) {
            self.gym_write(save);
        }
        self.dirty.mark_render();
    }
    fn gym_read(&mut self) {
        let dir = self.gym_dir();
        let (templates_path, log_path) = (dir.join("templates.txt"), dir.join("workouts.csv"));
        let (templates_at, log_at) = (modified(&templates_path), modified(&log_path));
        let read_at = READ_AT.with_borrow(|r| *r);
        let first = !DRAFT_READ.get();
        if first || templates_at != read_at.0 || log_at != read_at.1 {
            let storage = std::fs::metadata(&self.model.settings.music_directory).is_ok();
            if templates_at.is_none() && storage {
                // A file to show the format, for writing workouts over USB.
                let _ = write_whole(&templates_path, gym_data::TEMPLATES_HELP);
            }
            let templates = std::fs::read_to_string(&templates_path)
                .map(|t| gym_data::parse_templates(&t))
                .unwrap_or_default();
            let history = std::fs::read_to_string(&log_path)
                .map(|t| gym_data::parse_history(&t))
                .unwrap_or_default();
            self.ui.gym.set_files(templates, history);
            READ_AT.with_borrow_mut(|r| *r = (modified(&templates_path), log_at));
        }
        if first {
            DRAFT_READ.set(true);
            if self.ui.gym.workout.is_none() {
                if let Some(workout) = std::fs::read_to_string(self.gym_draft_path())
                    .ok()
                    .and_then(|t| Workout::from_draft(&t, &self.ui.gym.history))
                {
                    self.ui.gym.resume(workout);
                }
            }
        }
        self.dirty.mark_render();
    }
    fn gym_write(&mut self, save: Save) {
        let dir = self.gym_dir();
        match save {
            Save::Templates(text) => {
                let path = dir.join("templates.txt");
                match write_whole(&path, &text) {
                    Ok(()) => READ_AT.with_borrow_mut(|r| r.0 = modified(&path)),
                    Err(error) => {
                        eprintln!("gym: writing {}: {error}", path.display());
                        self.ui.flash("Couldn't save the workouts");
                    }
                }
            }
            Save::Finish { rows, workout } => {
                let path = dir.join("workouts.csv");
                match append_log(&path, &rows) {
                    Ok(()) => {
                        READ_AT.with_borrow_mut(|r| r.1 = modified(&path));
                        let _ = std::fs::remove_file(self.gym_draft_path());
                    }
                    Err(error) => {
                        eprintln!("gym: writing {}: {error}", path.display());
                        // Keep the workout: nothing is lost, Finish can be tried again.
                        self.ui.gym.resume(workout);
                        self.ui.flash("Couldn't save the workout. Try Finish again");
                    }
                }
            }
            Save::Draft(Some(text)) => {
                let path = self.gym_draft_path();
                if let Err(error) = write_whole(&path, &text) {
                    eprintln!("gym: writing {}: {error}", path.display());
                }
            }
            Save::Draft(None) => {
                // A finished workout's draft goes once the log has it (above).
                if self.ui.gym.workout.is_none() {
                    let _ = std::fs::remove_file(self.gym_draft_path());
                }
            }
        }
    }
}
