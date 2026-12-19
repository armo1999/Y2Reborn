//! The wheel click (#67, #77): a few milliseconds of tick on the wired output while no music plays,
//! in the paused stream or a sink kept (or opened) for it: the click plays over silence, and the
//! stream stops again. Shardfall's sounds play the same way, in the click's place (`tone`).
use crate::volume::{decode, encode};
use reborn_core::PcmFormat;
use std::{f64::consts::PI, time::Duration};

/// The click's peak at full volume, as a share of full scale; it follows the volume.
const LEVEL: f64 = 0.3;
/// How long the click sounds.
const LENGTH_MS: u32 = 4;
/// The tick's pitch and how fast it dies away.
const PITCH_HZ: f64 = 3000.0;
const DECAY_S: f64 = 0.0008;
/// A paused stream that clicked plays silence this long after the last click, then pauses again.
pub(super) const LINGER: Duration = Duration::from_secs(1);
/// A sink opened (or kept) for clicks stays open this long after the last one (#77).
pub(super) const CLICK_KEEP: Duration = Duration::from_secs(10);

/// The click's samples at `rate`, from -1 to 1.
fn click(rate: u32) -> Vec<f64> {
    let frames = (rate * LENGTH_MS / 1000) as usize;
    (0..frames)
        .map(|i| {
            let t = i as f64 / f64::from(rate);
            (-t / DECAY_S).exp() * (2.0 * PI * PITCH_HZ * t).sin()
        })
        .collect()
}

/// A bell: a sine with two quieter overtones, dying away over `decay` seconds.
fn bell(t: f64, hz: f64, decay: f64) -> f64 {
    let w = 2.0 * PI * hz * t;
    (-t / decay).exp() * (w.sin() + 0.45 * (2.0 * w).sin() + 0.2 * (3.01 * w).sin()) / 1.65
}

/// Notes one after another, `gap` seconds apart, each a bell ringing on under the next.
fn notes(rate: u32, hz: &[f64], gap: f64, decay: f64) -> Vec<f64> {
    let length = gap * hz.len() as f64 + decay * 3.0;
    let frames = (f64::from(rate) * length) as usize;
    (0..frames)
        .map(|i| {
            let t = i as f64 / f64::from(rate);
            hz.iter()
                .enumerate()
                .map(|(n, &f)| {
                    let start = n as f64 * gap;
                    if t >= start {
                        bell(t - start, f, decay)
                    } else {
                        0.0
                    }
                })
                .sum::<f64>()
                * 0.6
        })
        .collect()
}

/// A game's sound by its number (Shardfall's `Sound::id`), from -1 to 1; 0 or an unknown number
/// is the wheel's click. Every one is made here, none is copied from anywhere.
pub(super) fn tone(rate: u32, sound: u8) -> Vec<f64> {
    let r = f64::from(rate);
    let span = |seconds: f64| (0..(r * seconds) as usize).map(move |i| i as f64 / r);
    match sound {
        // Pick: a short high blip.
        1 => span(0.04)
            .map(|t| (-t / 0.012).exp() * (2.0 * PI * 1320.0 * t).sin() * 0.7)
            .collect(),
        // Trade: a quick rising sweep.
        2 => span(0.08)
            .map(|t| {
                // 520 Hz rising by 4500 Hz a second.
                let phase = 2.0 * PI * (520.0 * t + 2250.0 * t * t);
                let env = (t / 0.004).min(1.0) * (1.0 - t / 0.08);
                env * phase.sin() * 0.6
            })
            .collect(),
        // Refused: two low, soft square notes falling.
        3 => span(0.16)
            .map(|t| {
                let hz = if t < 0.075 { 233.0 } else { 196.0 };
                let w = 2.0 * PI * hz * t;
                let env = (1.0 - (t % 0.075) / 0.09).max(0.0);
                env * (w.sin() + (3.0 * w).sin() / 3.0 + (5.0 * w).sin() / 5.0) * 0.5
            })
            .collect(),
        // Flare: a thump with a hiss of sparks.
        4 => {
            let mut seed = 0x1234_5678_u32;
            let mut low = 0.0;
            span(0.24)
                .map(|t| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    let noise = f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0;
                    low += (noise - low) * 0.35;
                    let thump = (2.0 * PI * (110.0 * t - 120.0 * t * t)).sin() * (-t / 0.06).exp();
                    thump * 0.55 + low * (-t / 0.08).exp() * 0.6
                })
                .collect()
        }
        // Prism: a run of bright notes upward.
        5 => notes(rate, &[784.0, 988.0, 1175.0, 1568.0, 1976.0], 0.05, 0.09),
        // A level reached: a major arpeggio.
        6 => notes(rate, &[523.25, 659.25, 783.99, 1046.5], 0.09, 0.12),
        // The game over: three notes falling.
        7 => notes(rate, &[392.0, 329.63, 261.63], 0.15, 0.14),
        // A shattering: a bell, higher with each step of a cascade.
        10..=17 => {
            const SCALE: [f64; 8] = [
                659.25, 739.99, 880.0, 987.77, 1108.73, 1318.51, 1479.98, 1760.0,
            ];
            let hz = SCALE[usize::from(sound - 10)];
            span(0.3).map(|t| bell(t, hz, 0.08) * 0.8).collect()
        }
        _ => click(rate),
    }
}

fn full_scale(format: PcmFormat) -> f64 {
    match format {
        PcmFormat::S16LE => f64::from(i16::MAX),
        PcmFormat::S24LE => 8_388_607.0,
        PcmFormat::S32LE => f64::from(i32::MAX),
    }
}

/// The click sounding in the output, as far as the sink took it.
#[derive(Default)]
pub(super) struct Click {
    wave: Vec<f64>,
    rate: u32,
    sound: u8,
    at: Option<usize>,
}

impl Click {
    /// Start the click, or a game's `sound` in its place (0 the click).
    pub(super) fn start(&mut self, rate: u32, sound: u8) {
        if rate != self.rate || sound != self.sound || self.wave.is_empty() {
            self.wave = tone(rate, sound);
            self.rate = rate;
            self.sound = sound;
        }
        self.at = Some(0);
    }
    pub(super) fn stop(&mut self) {
        self.at = None;
    }
    /// Add the rest of the click to `pcm` (stereo frames) at the volume's `gain`. Like the gain's
    /// render, speculative: `advance` follows with the frames the sink took.
    pub(super) fn mix(&self, pcm: &mut [u8], format: PcmFormat, gain: f64) {
        let Some(at) = self.at else { return };
        let peak = LEVEL * gain * full_scale(format);
        let width = format.bytes_per_sample();
        let frames = pcm.chunks_exact_mut(format.bytes_per_frame());
        let mut sample = Vec::with_capacity(width);
        for (frame, value) in frames.zip(&self.wave[at..]) {
            for slot in frame.chunks_exact_mut(width) {
                sample.clear();
                encode(decode(slot, format) + value * peak, format, &mut sample);
                slot.copy_from_slice(&sample);
            }
        }
    }
    pub(super) fn advance(&mut self, frames: usize) {
        self.at = self
            .at
            .map(|at| at + frames)
            .filter(|at| *at < self.wave.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo16(values: &[i16]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|v| [*v, *v])
            .flat_map(i16::to_le_bytes)
            .collect()
    }

    #[test]
    fn a_click_rides_on_the_music_across_writes_and_follows_the_volume() {
        let mut click = Click::default();
        click.start(44_100, 0);
        let length = click.wave.len();
        assert_eq!(length, 176);
        let music = stereo16(&[1000; 200]);
        let mut first = music.clone();
        click.mix(&mut first, PcmFormat::S16LE, 1.0);
        assert_ne!(first, music, "the click sounds over the music");
        assert_eq!(first[..4], music[..4], "it starts at zero");
        click.advance(100);
        let mut second = music.clone();
        click.mix(&mut second, PcmFormat::S16LE, 0.0);
        assert_eq!(second, music, "no volume, no click");
        let mut quiet = music.clone();
        click.mix(&mut quiet, PcmFormat::S16LE, 0.5);
        assert_ne!(quiet, music);
        assert_eq!(
            quiet[76 * 4..],
            music[76 * 4..],
            "the rest after its end is untouched"
        );
        click.advance(100);
        assert_eq!(click.at, None, "the click is over");
    }

    #[test]
    fn every_game_sound_is_short_quiet_enough_and_not_the_click() {
        let plain = tone(48_000, 0);
        for id in [1, 2, 3, 4, 5, 6, 7, 10, 13, 17] {
            let wave = tone(48_000, id);
            assert_ne!(wave, plain, "sound {id}");
            assert!(
                wave.len() < 48_000 * 9 / 10,
                "sound {id} ends before the click's linger"
            );
            let peak = wave.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
            assert!(peak > 0.05 && peak <= 1.0, "sound {id} peaks at {peak}");
        }
        assert_eq!(tone(48_000, 99), plain, "an unknown sound is the click");
    }
}
