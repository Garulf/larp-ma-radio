// SPDX-License-Identifier: GPL-3.0-or-later
//! Decoded audio waiting to be played, which hides the gaps between network packets.

use crate::decode::Frame;
use std::collections::VecDeque;

const FIRST_START_SECONDS: f32 = 1.2;
const MOST_START_SECONDS: f32 = 4.0;
const MOST_SECONDS: f32 = 8.0;

pub struct AudioBuffer {
    frames: VecDeque<Frame>,
    rate: u32,
    start_seconds: f32,
    playing: bool,
    /// How many frames ever left, played or not.
    passed: usize,
}

impl Default for AudioBuffer {
    fn default() -> Self {
        Self {
            frames: VecDeque::new(),
            rate: 44100,
            start_seconds: FIRST_START_SECONDS,
            playing: false,
            passed: 0,
        }
    }
}

impl AudioBuffer {
    /// How much sound has gone by since the first that came in.
    pub fn passed_seconds(&self) -> f32 {
        self.passed as f32 / self.rate as f32
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn push(&mut self, rate: u32, frames: &[Frame]) {
        if rate != self.rate {
            self.passed += self.frames.len();
            self.passed = (self.passed as u64 * u64::from(rate) / u64::from(self.rate)) as usize;
            self.rate = rate;
            self.frames.clear();
            self.playing = false;
        }
        self.frames.extend(frames);
        let excess = self.frames.len().saturating_sub(self.frames_in(MOST_SECONDS));
        self.frames.drain(..excess);
        self.passed += excess;
    }

    /// The next frame, or none while the buffer fills up.
    pub fn next_frame(&mut self) -> Option<Frame> {
        if !self.playing {
            if self.frames.len() < self.frames_in(self.start_seconds) {
                return None;
            }
            self.playing = true;
        }
        let frame = self.frames.pop_front();
        self.passed += usize::from(frame.is_some());
        if frame.is_none() {
            self.playing = false;
            self.start_seconds = (self.start_seconds * 2.0).min(MOST_START_SECONDS);
        }
        frame
    }

    fn frames_in(&self, seconds: f32) -> usize {
        (seconds * self.rate as f32).round() as usize
    }
}

#[cfg(test)]
mod tests;
