// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns a station's audio into what a radio in the game sounds like, at the sound device's rate.
//!
//! The levels and the muffling are matched to recordings of the game's own stations.

use crate::buffer::AudioBuffer;
use crate::decode::Frame;
use crate::director::Target;
use crate::scene::Sound;
use std::f32::consts::TAU;

const CABIN_LEVEL: f32 = 0.36;
const PARKED_LEVEL: f32 = 0.4;
const PARKED_CUTOFF_HZ: f32 = 2300.0;
const PORTABLE_LEVEL: f32 = 0.45;
const PORTABLE_CUTOFF_HZ: f32 = 14000.0;
const PORTABLE_BASS_HZ: f32 = 75.0;
const FADE_SECONDS: f32 = 0.17;
const LOUDNESS: f32 = 0.126;
const LOUDNESS_SECONDS: f32 = 4.0;
const LOUDNESS_RANGE: [f32; 2] = [0.55, 1.45];
const SILENT_POWER: f32 = 0.0001;
const INAUDIBLE: f32 = 0.0001;
const PEAK: f32 = 0.94;

pub struct Mixer {
    seconds_per_frame: f32,
    resampler: Resampler,
    gain: Frame,
    cabin: f32,
    muffled: [f32; 2],
    portable: f32,
    bass: [f32; 2],
    power: f32,
}

impl Mixer {
    pub fn new(device_rate: u32) -> Self {
        Self {
            seconds_per_frame: 1.0 / device_rate as f32,
            resampler: Resampler::default(),
            gain: [0.0; 2],
            cabin: 0.0,
            muffled: [0.0; 2],
            portable: 0.0,
            bass: [0.0; 2],
            power: 0.0,
        }
    }

    /// Fills `out`. A silent target still uses up the station's audio, so it stays live.
    pub fn render(&mut self, audio: Option<&mut AudioBuffer>, target: Target, out: &mut [Frame]) {
        match audio {
            Some(audio) => {
                out.fill_with(|| self.resampler.next(audio, self.seconds_per_frame));
            }
            None => out.fill([0.0; 2]),
        }
        let loudness = self.follow_loudness(out);
        let (level, cutoff) = match target.sound {
            Sound::Clear => (CABIN_LEVEL, PARKED_CUTOFF_HZ),
            Sound::Muffled => (PARKED_LEVEL, PARKED_CUTOFF_HZ),
            Sound::Open => (PORTABLE_LEVEL, PORTABLE_CUTOFF_HZ),
        };
        let goal = [target.left * level, target.right * level];
        let cabin_goal = f32::from(u8::from(target.sound == Sound::Clear));
        let portable_goal = f32::from(u8::from(target.sound == Sound::Open));
        let fade = self.blend_per_frame(FADE_SECONDS);
        let muffle = self.blend_at(cutoff);
        let thin = self.blend_at(PORTABLE_BASS_HZ);

        for frame in &mut *out {
            self.cabin += (cabin_goal - self.cabin) * fade;
            self.muffled[0] += ((frame[0] + frame[1]) * 0.5 - self.muffled[0]) * muffle;
            self.muffled[1] += (self.muffled[0] - self.muffled[1]) * muffle;
            let mut thinned = self.muffled[1];
            for bass in &mut self.bass {
                *bass += (thinned - *bass) * thin;
                thinned -= *bass;
            }
            self.portable += (portable_goal - self.portable) * fade;
            let muffled = self.muffled[1] + (thinned - self.muffled[1]) * self.portable;
            for side in 0..2 {
                self.gain[side] += (goal[side] - self.gain[side]) * fade;
                if goal[side] == 0.0 && self.gain[side] < INAUDIBLE {
                    self.gain[side] = 0.0;
                }
                let sound = muffled + (frame[side] - muffled) * self.cabin;
                frame[side] = sound * self.gain[side] * loudness;
            }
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

    fn blend_at(&self, cutoff_hz: f32) -> f32 {
        self.blend_per_frame(1.0 / (TAU * cutoff_hz))
    }

    fn blend_per_frame(&self, seconds: f32) -> f32 {
        1.0 - (-self.seconds_per_frame / seconds).exp()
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
