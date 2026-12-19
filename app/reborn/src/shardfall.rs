//! Shardfall's clock: steps the board while its screen is shown, hands the painted field to the
//! screen as its picture, plays the game's sounds as the wheel's clicks play (wired output, no
//! music playing), and keeps the best scores in `state/shardfall.json`. Away from the game nothing
//! runs.
use crate::*;
use std::cell::Cell;

thread_local! {
    static LOADED: Cell<bool> = const { Cell::new(false) };
    static SHOWN: Cell<bool> = const { Cell::new(false) };
}

impl Runtime {
    fn shardfall_path(&self) -> std::path::PathBuf {
        self.root.join("state/shardfall.json")
    }
    pub(crate) fn shardfall_tick(&mut self) {
        let shown = self.model.screen == Screen::Shardfall && !self.model.screen_off;
        let was = SHOWN.replace(shown);
        if !shown {
            if was {
                self.ui.shardfall.pause();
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
            if let Ok(text) = std::fs::read_to_string(self.shardfall_path()) {
                self.ui.shardfall.records = reborn_ui::shardfall::Records::parse(&text);
            }
            // Each game is dealt from the clock.
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.subsec_nanos() ^ d.as_secs() as u32);
            self.ui.shardfall.seed = now.max(1);
        }
        let game = &mut self.ui.shardfall;
        if !was {
            // Arriving: the picture is painted at once.
            game.paint();
        }
        game.tick(Instant::now());
        let sound = game.sound_out.take();
        if game.picture_changed {
            game.picture_changed = false;
            if let Some(renderer) = self.graphics.as_mut() {
                let (w, h) = (
                    reborn_ui::shardfall::paint::OUT_W as u32,
                    reborn_ui::shardfall::paint::OUT_H as u32,
                );
                if renderer.video(&game.picture, w, h).is_err() {
                    self.log.add("shardfall_picture_failures", 1.);
                }
            }
            self.dirty.mark_render();
        }
        if game.busy() {
            self.last_activity = Instant::now();
        }
        if game.records_changed {
            game.records_changed = false;
            let json = game.records.to_json();
            let path = self.shardfall_path();
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, json);
        }
        if let Some(id) = sound {
            let playing = matches!(
                self.model.playback,
                PlaybackState::Playing | PlaybackState::Buffering
            );
            // Music playing has the output to itself.
            if !playing {
                self.game_sound(id);
            }
        }
    }
    /// How soon the loop should wake for the game: often while shards move, slowly otherwise.
    pub(crate) fn shardfall_wait(&self) -> Option<Duration> {
        if self.model.screen != Screen::Shardfall || self.model.screen_off {
            return None;
        }
        Some(Duration::from_millis(if self.ui.shardfall.running() {
            16
        } else {
            125
        }))
    }
}
