// SPDX-License-Identifier: GPL-3.0-or-later
//! The podcast episode that is on and how far it is. The game asks and tells it on its own thread,
//! and the player that follows the sound does so on another.

use crate::jukebox::Order;
use crate::podcasts::{Episode, Show};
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
    /// The episode that is on, by its track list, and what to play of it.
    on: Option<(u32, Order)>,
    chosen_at: Option<Instant>,
    /// The track lists of the episodes after it.
    next: VecDeque<u32>,
    turn: u32,
    left_off: HashMap<u32, f32>,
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
        self.state().on = None;
    }

    /// The track list of the episode that is on.
    pub fn on(&self) -> Option<u32> {
        self.state().on.as_ref().map(|(on, _)| *on)
    }

    /// Goes to a position of the episode that is on. The game's own notes only count if neither
    /// this session nor the server knows better.
    pub fn go_to(&self, seconds: f32, now: Instant) {
        let mut state = self.state();
        let Some(episode) = self.episode_on(&state) else { return };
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
        let Some(episode) = self.episode_on(&state) else { return };
        let to = position(&state, episode) + seconds;
        jump(&mut state, episode, to);
    }

    /// The length of the episode that is on, in seconds.
    pub fn length(&self) -> f32 {
        self.on().and_then(|on| self.episode(on)).map_or(0.0, |episode| episode.length)
    }

    pub fn position(&self) -> f32 {
        let state = self.state();
        self.episode_on(&state).map_or(0.0, |episode| position(&state, episode))
    }

    /// Notes where the player hears the episode. It goes on from there if it is stopped. At its end
    /// the next one starts. What is heard of an earlier turn does not count.
    pub fn heard(&self, turn: u32, position: f32, now: Instant) {
        let mut state = self.state();
        let Some(episode) = self.episode_on(&state) else { return };
        if state.turn != turn {
            return;
        }
        state.left_off.insert(episode.track_list, within(episode, position));
        if episode.length > 0.0
            && position >= episode.length - OVER
            && let Some(next) = state.next.pop_front().and_then(|next| self.episode(next))
        {
            start(&mut state, next, now);
        }
    }

    pub fn order(&self) -> Option<Order> {
        self.state().on.as_ref().map(|(_, order)| order.clone())
    }

    /// The player is back after something else was on, so the episode goes on where it was left.
    pub fn rejoin(&self) {
        let mut state = self.state();
        let Some(episode) = self.episode_on(&state) else { return };
        let left_off = state.left_off.get(&episode.track_list).copied();
        if let Some((_, order)) = &mut state.on {
            order.from = left_off.or(order.from);
        }
    }

    fn episode_on(&self, state: &State) -> Option<&Episode> {
        state.on.as_ref().and_then(|(on, _)| self.episode(*on))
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
    state.chosen_at = Some(now);
    let over = |from: f32| from > episode.length - NEARLY_OVER && episode.length > 0.0;
    if let Some(from) = state.left_off.get_mut(&episode.track_list).filter(|from| over(**from)) {
        *from = 0.0;
    }
    put_on(state, episode);
}

fn jump(state: &mut State, episode: &Episode, to: f32) {
    let last = if episode.length > 0.0 { episode.length - LEFT_BY_JUMPS } else { f32::MAX };
    state.left_off.insert(episode.track_list, to.min(last).max(0.0));
    put_on(state, episode);
}

fn put_on(state: &mut State, episode: &Episode) {
    state.turn += 1;
    let from = state.left_off.get(&episode.track_list).copied();
    let order = Order { turn: state.turn, uri: episode.uri.clone(), from };
    state.on = Some((episode.track_list, order));
}

fn position(state: &State, episode: &Episode) -> f32 {
    let left_off = state.left_off.get(&episode.track_list).copied();
    within(episode, left_off.unwrap_or(episode.resume))
}

fn within(episode: &Episode, seconds: f32) -> f32 {
    let end = if episode.length > 0.0 { episode.length } else { f32::MAX };
    seconds.max(0.0).min(end)
}

#[cfg(test)]
mod tests;
