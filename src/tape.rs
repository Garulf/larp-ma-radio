// SPDX-License-Identifier: GPL-3.0-or-later
//! The podcast episode that is on and how far it is. The game asks and tells it on its own thread,
//! and the stream that plays the episode does so on another.

use crate::podcasts::{Episode, Show};
use crate::station_stream::SharedBuffer;
use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The game goes to where its own notes have an episode right after starting it.
const GAME_RESUMES_WITHIN: Duration = Duration::from_secs(1);
/// An episode left this close to its end starts over.
const NEARLY_OVER: f32 = 10.0;
/// The next episode starts this long before the end, as the length is not exact.
const OVER: f32 = 1.0;
/// A jump leaves this much, so that the episode still ends by itself.
const LEFT_BY_JUMPS: f32 = 3.0;

pub struct Tape {
    shows: Vec<Show>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Its track list.
    on: Option<u32>,
    chosen_at: Option<Instant>,
    /// The track lists of the episodes after it.
    next: VecDeque<u32>,
    /// Goes up with every episode that is started and every jump within one.
    turn: u32,
    /// Where the sound in the buffer began, once there is some for this turn.
    playing: Option<(f32, SharedBuffer)>,
    left_off: HashMap<u32, f32>,
}

/// What the stream should play.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub turn: u32,
    pub title: String,
    pub uri: String,
    /// In seconds, or none for where the server has it.
    pub from: Option<f32>,
}

impl Tape {
    pub fn new(shows: Vec<Show>) -> Self {
        Self { shows, state: Mutex::default() }
    }

    pub fn shows(&self) -> &[Show] {
        &self.shows
    }

    pub fn has(&self, track_list: u32) -> bool {
        self.episode(track_list).is_some()
    }

    /// Starts an episode, or goes on with it. Says whether it is one of these.
    pub fn play(&self, track_list: u32, now: Instant) -> bool {
        let Some(episode) = self.episode(track_list) else { return false };
        let mut state = self.state();
        state.next.clear();
        start(&mut state, episode, now);
        true
    }

    /// Puts an episode after those that are to be played. Says whether it is one of these.
    pub fn then(&self, track_list: u32) -> bool {
        let known = self.has(track_list);
        if known {
            self.state().next.push_back(track_list);
        }
        known
    }

    /// Something else is played instead.
    pub fn eject(&self) {
        let mut state = self.state();
        state.turn += 1;
        state.on = None;
        state.playing = None;
    }

    /// The track list of the episode that is on.
    pub fn on(&self) -> Option<u32> {
        self.state().on
    }

    /// Goes to a position of the episode that is on. The game's own notes only count if neither
    /// this session nor the server knows better.
    pub fn go_to(&self, seconds: f32, now: Instant) {
        let mut state = self.state();
        let Some(episode) = state.on.and_then(|on| self.episode(on)) else { return };
        let by_the_game = state.chosen_at.is_some_and(|chosen| now - chosen < GAME_RESUMES_WITHIN);
        let known = state.left_off.contains_key(&episode.track_list) || episode.resume > 0.0;
        if by_the_game && known {
            return;
        }
        jump(&mut state, episode, seconds);
    }

    /// Goes on or back within the episode that is on.
    pub fn skip(&self, seconds: f32) {
        let mut state = self.state();
        let Some(episode) = state.on.and_then(|on| self.episode(on)) else { return };
        let to = position(&state, episode) + seconds;
        jump(&mut state, episode, to);
    }

    /// The length of the episode that is on, in seconds.
    pub fn length(&self) -> f32 {
        self.on().and_then(|on| self.episode(on)).map_or(0.0, |episode| episode.length)
    }

    pub fn position(&self) -> f32 {
        let state = self.state();
        let episode = state.on.and_then(|on| self.episode(on));
        episode.map_or(0.0, |episode| position(&state, episode))
    }

    /// Notes that the player hears the episode now. It goes on from here if it is stopped, though
    /// the server plays on for a while. At its end the next one starts.
    pub fn heard(&self, now: Instant) {
        let mut state = self.state();
        let Some(episode) = state.on.and_then(|on| self.episode(on)) else { return };
        if state.playing.is_none() {
            return;
        }
        let position = position(&state, episode);
        state.left_off.insert(episode.track_list, position);
        if episode.length > 0.0
            && position >= episode.length - OVER
            && let Some(next) = state.next.pop_front().and_then(|next| self.episode(next))
        {
            start(&mut state, next, now);
        }
    }

    pub fn order(&self) -> Option<Order> {
        let state = self.state();
        let episode = self.episode(state.on?)?;
        Some(Order {
            turn: state.turn,
            title: episode.title.clone(),
            uri: episode.uri.clone(),
            from: state.left_off.get(&episode.track_list).copied(),
        })
    }

    pub fn is_current(&self, turn: u32) -> bool {
        self.state().turn == turn
    }

    /// The sound that goes into the buffer from now on begins at `from`.
    pub fn started(&self, turn: u32, from: f32, buffer: SharedBuffer) {
        let mut state = self.state();
        if state.turn == turn {
            state.playing = Some((from, buffer));
        }
    }

    pub fn stopped(&self, turn: u32) {
        let mut state = self.state();
        if state.turn == turn {
            state.playing = None;
        }
    }

    fn episode(&self, track_list: u32) -> Option<&Episode> {
        let mut episodes = self.shows.iter().flat_map(|show| &show.episodes);
        episodes.find(|episode| episode.track_list == track_list)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn start(state: &mut State, episode: &Episode, now: Instant) {
    state.turn += 1;
    state.on = Some(episode.track_list);
    state.chosen_at = Some(now);
    state.playing = None;
    let over = |from: f32| from > episode.length - NEARLY_OVER && episode.length > 0.0;
    if let Some(from) = state.left_off.get_mut(&episode.track_list).filter(|from| over(**from)) {
        *from = 0.0;
    }
}

fn jump(state: &mut State, episode: &Episode, to: f32) {
    let last = if episode.length > 0.0 { episode.length - LEFT_BY_JUMPS } else { f32::MAX };
    state.turn += 1;
    state.playing = None;
    state.left_off.insert(episode.track_list, to.min(last).max(0.0));
}

fn position(state: &State, episode: &Episode) -> f32 {
    let left_off = state.left_off.get(&episode.track_list).copied();
    let position = match &state.playing {
        Some((from, buffer)) => {
            from + buffer.lock().unwrap_or_else(PoisonError::into_inner).passed_seconds()
        }
        None => left_off.unwrap_or(episode.resume),
    };
    within(episode, position)
}

fn within(episode: &Episode, seconds: f32) -> f32 {
    let end = if episode.length > 0.0 { episode.length } else { f32::MAX };
    seconds.max(0.0).min(end)
}

#[cfg(test)]
mod tests;
