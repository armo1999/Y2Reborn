//! The Snake game's clock: steps the game while its screen is shown, pauses it when the listener
//! leaves, keeps the screen on while it runs and keeps the best score in `state/snake-best`.
use crate::*;
use std::cell::Cell;

thread_local! {
    static LOADED: Cell<bool> = const { Cell::new(false) };
}

impl Runtime {
    fn snake_best_path(&self) -> std::path::PathBuf {
        self.root.join("state/snake-best")
    }
    pub(crate) fn snake_tick(&mut self) {
        if !LOADED.get() {
            LOADED.set(true);
            if let Some(best) = std::fs::read_to_string(self.snake_best_path())
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
            {
                self.ui.snake.best = best;
            }
        }
        let game = &mut self.ui.snake;
        if self.model.screen != Screen::Snake || self.model.screen_off {
            game.pause();
        } else if game.tick(Instant::now()) {
            self.dirty.mark_render();
        }
        if game.playing() {
            self.last_activity = Instant::now();
        }
        if game.best_changed {
            game.best_changed = false;
            let best = game.best;
            let path = self.snake_best_path();
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, format!("{best}\n"));
        }
    }
    /// The loop wakes often enough for the game's steps while it runs.
    pub(crate) fn snake_running(&self) -> bool {
        self.model.screen == Screen::Snake && !self.model.screen_off && self.ui.snake.playing()
    }
}
