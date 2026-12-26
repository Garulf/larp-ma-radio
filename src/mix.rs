// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns what Music Assistant sends into the samples that the game expects from its own stations.
//! The game's sound engine does the rest: where they come from, what is in between and how loud.

use crate::buffer::{AudioBuffer, Frame};
use std::time::Instant;

/// How fast the level follows, so that changes do not click.
const FADE_SECONDS: f32 = 0.02;
/// About what the game's own stations have.
const LOUDNESS: f32 = 0.17;
const LOUDNESS_SECONDS: f32 = 4.0;
const LOUDNESS_RANGE: [f32; 2] = [0.55, 1.45];
const SILENT_POWER: f32 = 0.0001;
const INAUDIBLE: f32 = 0.0001;
const PEAK: f32 = 0.94;
/// Frames the game takes at a time.
const BLOCK: usize = 256;

pub struct Mixer {
    seconds_per_frame: f32,
    resampler: Resampler,
    gain: f32,
    power: f32,
}

impl Mixer {
    pub fn new(rate: u32) -> Self {
        Self {
            seconds_per_frame: 1.0 / rate as f32,
            resampler: Resampler::default(),
            gain: 0.0,
            power: 0.0,
        }
    }

    /// Fills `out`, left and right in turns, which is heard from `now` on.
    pub fn fill(&mut self, now: Instant, audio: &mut AudioBuffer, level: f32, out: &mut [i16]) {
        let mut frames = [[0.0; 2]; BLOCK];
        for samples in out.chunks_mut(2 * BLOCK) {
            let frames = &mut frames[..samples.len().div_ceil(2)];
            self.render(now, audio, level, frames);
            for (sample, sound) in samples.iter_mut().zip(frames.iter().flatten()) {
                *sample = (sound * f32::from(i16::MAX)) as i16;
            }
        }
    }

    fn render(&mut self, now: Instant, audio: &mut AudioBuffer, level: f32, out: &mut [Frame]) {
        let step = audio.follow(now) * self.seconds_per_frame;
        out.fill_with(|| self.resampler.next(audio, step));
        let goal = level * self.follow_loudness(out);
        let fade = 1.0 - (-self.seconds_per_frame / FADE_SECONDS).exp();
        for frame in &mut *out {
            self.gain += (goal - self.gain) * fade;
            if goal == 0.0 && self.gain < INAUDIBLE {
                self.gain = 0.0;
            }
            *frame = frame.map(|sample| sample * self.gain);
        }
        limit(out);
    }

    /// The gain that brings the station near the usual loudness, judged over a few seconds.
    fn follow_loudness(&mut self, block: &[Frame]) -> f32 {
        let energy: f32 = block.iter().flatten().map(|sample| sample * sample).sum();
        let power = energy / (2 * block.len().max(1)) as f32;
        if power > SILENT_POWER {
            if self.power == 0.0 {
                self.power = power;
            }
            let seconds = block.len() as f32 * self.seconds_per_frame;
            self.power += (power - self.power) * (1.0 - (-seconds / LOUDNESS_SECONDS).exp());
        }
        if self.power == 0.0 {
            return 1.0;
        }
        (LOUDNESS / self.power.sqrt()).clamp(LOUDNESS_RANGE[0], LOUDNESS_RANGE[1])
    }
}

fn limit(block: &mut [Frame]) {
    let peak = block.iter().flatten().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    if peak > PEAK {
        for sample in block.iter_mut().flatten() {
            *sample *= PEAK / peak;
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
