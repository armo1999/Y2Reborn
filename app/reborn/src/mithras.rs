//! Tears of Mithras' clock: steps the battle while its screen is shown, hands the painted field to
//! the screen as its picture, keeps the screen on while a wave marches, and keeps the battles won
//! and best scores in `state/mithras.json`. Away from the game nothing runs.
use crate::*;
use std::cell::Cell;

thread_local! {
    static LOADED: Cell<bool> = const { Cell::new(false) };
    static SHOWN: Cell<bool> = const { Cell::new(false) };
}

impl Runtime {
    fn mithras_path(&self) -> std::path::PathBuf {
        self.root.join("state/mithras.json")
    }
    pub(crate) fn mithras_tick(&mut self) {
        let shown = self.model.screen == Screen::Mithras && !self.model.screen_off;
        let was = SHOWN.replace(shown);
        if !shown {
            if was {
                self.ui.mithras.pause();
                // The picture's memory goes back unless a film holds it.
                if self.ui.video.width == 0 {
                    if let Some(renderer) = self.graphics.as_mut() {
                        renderer.forget_video();
                    }
                }
            }
            return;
        }
        if !LOADED.replace(true) {
            if let Ok(text) = std::fs::read_to_string(self.mithras_path()) {
                let progress = reborn_ui::mithras::Progress::parse(&text);
                self.ui.mithras.focus = progress.opened;
                self.ui.mithras.progress = progress;
            }
        }
        let game = &mut self.ui.mithras;
        if !was {
            // Arriving: the picture is painted at once.
            game.paint();
        }
        game.tick(Instant::now());
        if game.picture_changed {
            game.picture_changed = false;
            if let Some(renderer) = self.graphics.as_mut() {
                let (w, h) = (
                    reborn_ui::mithras::paint::OUT_W as u32,
                    reborn_ui::mithras::paint::OUT_H as u32,
                );
                if renderer.video(&game.picture, w, h).is_err() {
                    self.log.add("mithras_picture_failures", 1.);
                }
            }
            self.dirty.mark_render();
        }
        if game.busy() {
            self.last_activity = Instant::now();
        }
        if game.progress_changed {
            game.progress_changed = false;
            let json = game.progress.to_json();
            let path = self.mithras_path();
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, json);
        }
    }
    /// How soon the loop should wake for the game: often during a wave, slowly between them.
    pub(crate) fn mithras_wait(&self) -> Option<Duration> {
        if self.model.screen != Screen::Mithras || self.model.screen_off {
            return None;
        }
        Some(Duration::from_millis(if self.ui.mithras.running() {
            16
        } else {
            125
        }))
    }
}
