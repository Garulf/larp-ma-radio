// SPDX-License-Identifier: GPL-3.0-or-later
//! What comes in through the speaker that the game is for Music Assistant.

use crate::buffer::{AudioBuffer, Frame};
use crate::song::Song;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

#[derive(Clone, Default)]
pub struct Reception(Arc<Shared>);

#[derive(Default)]
struct Shared {
    audio: Mutex<AudioBuffer>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The speaker's id while it is connected.
    speaker: Option<String>,
    /// Goes up with every connection made and lost.
    link: u32,
    /// Goes up with every piece of sound that starts.
    streams: u32,
    streaming: bool,
    song: Option<Song>,
    place: Option<Place>,
    volume: Volume,
}

/// Where in the song or episode the sound was at some time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub at: Instant,
    pub seconds: f32,
    /// 1 while it plays, 0 while it does not.
    pub speed: f32,
}

/// How far Music Assistant has turned the speaker up.
struct Volume {
    percent: u8,
    muted: bool,
}

impl Default for Volume {
    fn default() -> Self {
        Self { percent: 100, muted: false }
    }
}

impl Reception {
    pub fn audio(&self) -> MutexGuard<'_, AudioBuffer> {
        lock(&self.0.audio)
    }

    pub fn connected(&self, speaker: String) {
        let mut state = self.state();
        state.speaker = Some(speaker);
        state.link = state.link.wrapping_add(1);
    }

    pub fn disconnected(&self) {
        self.stream_ended();
        let mut state = self.state();
        state.speaker = None;
        state.song = None;
        state.link = state.link.wrapping_add(1);
    }

    pub fn speaker(&self) -> Option<String> {
        self.state().speaker.clone()
    }

    /// Tells one connection from the next, even if the speaker was only gone for a moment.
    pub fn link(&self) -> u32 {
        self.state().link
    }

    pub fn stream_started(&self) {
        let mut state = self.state();
        state.streams = state.streams.wrapping_add(1);
        state.streaming = true;
        state.place = None;
    }

    pub fn stream_ended(&self) {
        self.audio().clear();
        let mut state = self.state();
        state.streaming = false;
        state.place = None;
    }

    pub fn push(&self, due: Instant, rate: u32, frames: &[Frame]) {
        self.audio().push(Instant::now(), due, rate, frames);
    }

    pub fn streams(&self) -> u32 {
        self.state().streams
    }

    pub fn is_streaming(&self) -> bool {
        self.state().streaming
    }

    pub fn set_song(&self, song: Option<Song>) {
        self.state().song = song;
    }

    pub fn song(&self) -> Option<Song> {
        self.state().song.clone()
    }

    pub fn set_place(&self, place: Place) {
        self.state().place = Some(place);
    }

    /// How many seconds into the song or episode the sound is, once the server said so for this
    /// stream.
    pub fn position(&self, now: Instant) -> Option<f32> {
        let state = self.state();
        let place = state.place.filter(|_| state.streaming)?;
        let since = now.saturating_duration_since(place.at).as_secs_f32();
        let until = place.at.saturating_duration_since(now).as_secs_f32();
        Some((place.seconds + (since - until) * place.speed).max(0.0))
    }

    pub fn set_volume(&self, percent: u8) {
        self.state().volume.percent = percent.min(100);
    }

    pub fn set_muted(&self, muted: bool) {
        self.state().volume.muted = muted;
    }

    /// The gain for Music Assistant's volume, which stands for how loud it seems.
    pub fn level(&self) -> f32 {
        let Volume { percent, muted } = self.state().volume;
        if muted { 0.0 } else { (f32::from(percent) / 100.0).powf(1.5) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.0.state)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
