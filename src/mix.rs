// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns what Music Assistant sends into the samples that the game expects from its own stations.
//! The game's sound engine does the rest: where they come from, what is in between and how loud.

use crate::buffer::{AudioBuffer, Frame};
use std::time::{Duration, Instant};

/// How fast the level follows, so that changes do not click.
const FADE_SECONDS: f32 = 0.02;
const LOUDNESS_SECONDS: f32 = 4.0;
/// After this long without a sound, whatever comes next is judged anew.
const FORGOTTEN: Duration = Duration::from_secs(1);
const SILENT_POWER: f32 = 0.0001;
const INAUDIBLE: f32 = 0.0001;
const PEAK: f32 = 0.94;
/// How long it takes to let go after a loud moment.
const RELEASE_SECONDS: f32 = 0.1;
/// Frames the game takes at a time.
const BLOCK: usize = 256;

/// How loud a kind of station is made.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    goal: f32,
    least_gain: f32,
    most_gain: f32,
}

impl Loudness {
    /// About what the game's own stations have.
    pub const MUSIC: Self = Self { goal: 0.17, least_gain: 0.55, most_gain: 1.45 };
    /// As loud as music, but some radio stations arrive very quiet.
    pub const BROADCAST: Self = Self { most_gain: 3.0, ..Self::MUSIC };
    /// The game plays its podcast station 2 dB below ours, and some podcasts arrive very quiet.
    pub const PODCAST: Self = Self { goal: 0.214, least_gain: 0.55, most_gain: 3.0 };

    fn gain_for(self, power: f32) -> f32 {
        (self.goal / power.sqrt()).clamp(self.least_gain, self.most_gain)
    }
}

impl Default for Loudness {
    fn default() -> Self {
        Self::MUSIC
    }
}

pub struct Mixer {
    seconds_per_frame: f32,
    resampler: Resampler,
    gain: f32,
    meter: Meter,
    limiter: Limiter,
}

impl Mixer {
    pub fn new(rate: u32) -> Self {
        Self {
            seconds_per_frame: 1.0 / rate as f32,
            resampler: Resampler::default(),
            gain: 0.0,
            meter: Meter::default(),
            limiter: Limiter::new(1.0 / rate as f32),
        }
    }

    /// Fills `out`, left and right in turns, which is heard from `now` on.
    pub fn fill(
        &mut self,
        now: Instant,
        audio: &mut AudioBuffer,
        level: f32,
        loudness: Loudness,
        out: &mut [i16],
    ) {
        let mut frames = [[0.0; 2]; BLOCK];
        for samples in out.chunks_mut(2 * BLOCK) {
            let frames = &mut frames[..samples.len().div_ceil(2)];
            self.render(now, audio, level, loudness, frames);
            for (sample, sound) in samples.iter_mut().zip(frames.iter().flatten()) {
                *sample = (sound * f32::from(i16::MAX)) as i16;
            }
        }
    }

    fn render(
        &mut self,
        now: Instant,
        audio: &mut AudioBuffer,
        level: f32,
        loudness: Loudness,
        out: &mut [Frame],
    ) {
        let step = audio.follow(now) * self.seconds_per_frame;
        out.fill_with(|| self.resampler.next(audio, step));
        self.meter.hear(now, out, self.seconds_per_frame);
        let goal = level * self.meter.power().map_or(1.0, |power| loudness.gain_for(power));
        let fade = 1.0 - (-self.seconds_per_frame / FADE_SECONDS).exp();
        for frame in &mut *out {
            self.gain += (goal - self.gain) * fade;
            if goal == 0.0 && self.gain < INAUDIBLE {
                self.gain = 0.0;
            }
            *frame = frame.map(|sample| sample * self.gain);
        }
        self.limiter.hold_down(out);
    }
}

/// Judges over a few seconds how loud something is, leaving out its pauses.
#[derive(Default)]
struct Meter {
    power: f32,
    seconds: f32,
    last_sound: Option<Instant>,
}

impl Meter {
    fn power(&self) -> Option<f32> {
        (self.seconds > 0.0).then_some(self.power)
    }

    fn hear(&mut self, now: Instant, block: &[Frame], seconds_per_frame: f32) {
        let energy: f32 = block.iter().flatten().map(|sample| sample * sample).sum();
        let power = energy / (2 * block.len().max(1)) as f32;
        if power <= SILENT_POWER {
            return;
        }
        let last = self.last_sound.replace(now);
        if last.is_none_or(|last| now.saturating_duration_since(last) > FORGOTTEN) {
            self.seconds = 0.0;
        }
        let seconds = block.len() as f32 * seconds_per_frame;
        self.seconds = (self.seconds + seconds).min(LOUDNESS_SECONDS);
        self.power += (power - self.power) * (seconds / self.seconds);
    }
}

/// Turns loud moments down at once and lets go slowly, which is not heard as a jump.
struct Limiter {
    gain: f32,
    release: f32,
}

impl Limiter {
    fn new(seconds_per_frame: f32) -> Self {
        Self { gain: 1.0, release: 1.0 - (-seconds_per_frame / RELEASE_SECONDS).exp() }
    }

    fn hold_down(&mut self, block: &mut [Frame]) {
        for frame in block {
            let peak = frame[0].abs().max(frame[1].abs());
            self.gain += (1.0 - self.gain) * self.release;
            self.gain = self.gain.min(PEAK / peak.max(PEAK));
            *frame = frame.map(|sample| sample * self.gain);
        }
    }
}

/// Reads the station at the device's rate, along a smooth curve through the four nearest frames.
#[derive(Default)]
struct Resampler {
    history: [Frame; 4],
    position: f32,
}

impl Resampler {
    fn next(&mut self, audio: &mut AudioBuffer, seconds_per_frame: f32) -> Frame {
        self.position += audio.rate() as f32 * seconds_per_frame;
        while self.position >= 1.0 {
            self.position -= 1.0;
            self.history.rotate_left(1);
            self.history[3] = audio.next_frame().unwrap_or_default();
        }
        let t = self.position;
        std::array::from_fn(|side| {
            let [a, b, c, d] = self.history.map(|frame| frame[side]);
            let slope = 0.5 * (c - a);
            let bend = a - 2.5 * b + 2.0 * c - 0.5 * d;
            let twist = 0.5 * (d - a) + 1.5 * (b - c);
            ((twist * t + bend) * t + slope) * t + b
        })
    }
}

#[cfg(test)]
mod tests;
