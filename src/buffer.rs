// SPDX-License-Identifier: GPL-3.0-or-later
//! Decoded audio waiting to be played, each piece at the time the server gave it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Left and right, from -1 to 1.
pub type Frame = [f32; 2];

/// Seconds the sound may be off its time before it jumps there.
const OUT_OF_STEP: f32 = 0.2;
/// A smaller lag is made up for by playing faster, by this much for each second of it.
const CATCH_UP: f32 = 0.02;
/// Beyond this the pitch would be heard to change.
const MOST_CATCH_UP: f32 = 0.002;
/// What is this late is dropped even if nobody takes it.
const FORGOTTEN: f32 = 1.0;

pub struct AudioBuffer {
    frames: VecDeque<Frame>,
    rate: u32,
    /// When the last of the frames is over.
    end: Option<Instant>,
    playing: bool,
}

impl Default for AudioBuffer {
    fn default() -> Self {
        Self { frames: VecDeque::new(), rate: 48000, end: None, playing: false }
    }
}

impl AudioBuffer {
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Adds frames, the first of which is to be heard at `due`.
    pub fn push(&mut self, now: Instant, due: Instant, rate: u32, frames: &[Frame]) {
        if rate != self.rate {
            self.clear();
            self.rate = rate;
        }
        self.frames.extend(frames);
        self.end = Some(due + self.length_of(frames.len()));
        if self.lag(now).is_some_and(|lag| lag > FORGOTTEN) {
            self.catch_up(now);
        }
    }

    pub fn clear(&mut self) {
        self.frames.clear();
        self.playing = false;
    }

    /// When the next frame is to be heard.
    pub fn due(&self) -> Option<Instant> {
        let end = self.end.filter(|_| !self.frames.is_empty())?;
        end.checked_sub(self.length_of(self.frames.len()))
    }

    /// Lines the sound up with the time, before a block of it is taken. Gives the speed to play at.
    pub fn follow(&mut self, now: Instant) -> f32 {
        let Some(lag) = self.lag(now) else {
            self.playing = false;
            return 1.0;
        };
        if self.playing && lag.abs() <= OUT_OF_STEP {
            return 1.0 + (lag * CATCH_UP).clamp(-MOST_CATCH_UP, MOST_CATCH_UP);
        }
        self.catch_up(now);
        self.playing = lag >= 0.0 && !self.frames.is_empty();
        1.0
    }

    /// The next frame, or none while there is nothing to be heard yet.
    pub fn next_frame(&mut self) -> Option<Frame> {
        if self.playing { self.frames.pop_front() } else { None }
    }

    /// Drops what should have been heard already.
    fn catch_up(&mut self, now: Instant) {
        let late = self.lag(now).unwrap_or(0.0).max(0.0) * self.rate as f32;
        self.frames.drain(..self.frames.len().min(late.round() as usize));
    }

    /// Seconds by which the next frame is late, or early if below zero.
    fn lag(&self, now: Instant) -> Option<f32> {
        let due = self.due()?;
        let early = due.saturating_duration_since(now).as_secs_f32();
        Some(now.saturating_duration_since(due).as_secs_f32() - early)
    }

    fn length_of(&self, frames: usize) -> Duration {
        Duration::from_secs_f64(frames as f64 / f64::from(self.rate))
    }
}

#[cfg(test)]
mod tests;
