// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes Music Assistant play on the game's speaker what the player tunes to. A worker carries out
//! the newest wish, since the server can take many seconds and does one thing after the other.

use crate::music_assistant::{Queue, Server};
use crate::reception::Reception;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(30);
/// A jump is often followed by another, and the game makes one of its own after starting an episode.
const JUMPS_SETTLE: Duration = Duration::from_millis(300);
/// How often to look whether the speaker has a new connection.
const LOOK_AGAIN: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
pub enum Media {
    /// Whatever the speaker plays, or played last.
    Anything,
    Playlist(String),
    Episode(Order),
}

/// An episode from some place on.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    /// Goes up with every episode that is started and every jump within one.
    pub turn: u32,
    pub uri: String,
    /// In seconds, or none for where the server has it.
    pub from: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Wish {
    pub media: Media,
    /// The player has not tuned to it, but may be about to.
    pub ahead: bool,
}

/// How far a wish is.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Starting,
    On,
    /// It is on, but there is nothing left to play.
    Silent,
    Failed(String),
}

#[derive(Clone)]
pub struct Jukebox {
    shared: Arc<Shared>,
    reception: Reception,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    wish: Option<Wish>,
    /// How the newest wish went, once it is known.
    outcome: Option<Result<Outcome, String>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Outcome {
    /// The speaker plays it already.
    Going,
    /// The next stream after this many is it.
    After(u32),
    /// The player's own music was left alone.
    Refrained,
}

impl Jukebox {
    pub fn start(server: Server, reception: Reception, log: Sender<String>) -> Self {
        let shared = Arc::<Shared>::default();
        let worker = Worker {
            server,
            reception: reception.clone(),
            shared: Arc::clone(&shared),
            log,
            queue: None,
            ours: None,
            turn: None,
        };
        std::thread::spawn(move || worker.run());
        Self { shared, reception }
    }

    /// Says what should play, or that nobody listens.
    pub fn wish(&self, wish: Option<Wish>) {
        let mut state = self.shared.state();
        if state.wish != wish {
            *state = State { wish, outcome: None };
            self.shared.changed.notify_all();
        }
    }

    pub fn status(&self, media: &Media) -> Status {
        let state = self.shared.state();
        if state.wish.as_ref().is_none_or(|wish| wish.media != *media) {
            return Status::Starting;
        }
        match &state.outcome {
            Some(Err(problem)) => Status::Failed(problem.clone()),
            Some(Ok(Outcome::After(before))) if self.reception.streams() == *before => {
                Status::Starting
            }
            Some(Ok(Outcome::Going | Outcome::After(_))) => match self.reception.is_streaming() {
                true => Status::On,
                false => Status::Silent,
            },
            Some(Ok(Outcome::Refrained)) | None => Status::Starting,
        }
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until the wish is another one, at most this long. Says whether it is.
    fn wait_for_change(&self, wish: &Option<Wish>, most: Duration) -> bool {
        let deadline = Instant::now() + most;
        let mut state = self.state();
        while state.wish == *wish {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else { return false };
            let waited = self.changed.wait_timeout(state, left);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

struct Worker {
    server: Server,
    reception: Reception,
    shared: Arc<Shared>,
    log: Sender<String>,
    /// The speaker and the queue that Music Assistant has for it.
    queue: Option<(String, String)>,
    /// What we made it play. Anything else was put on by the player and is theirs to stop.
    ours: Option<String>,
    /// That of the episode last put on.
    turn: Option<u32>,
}

impl Worker {
    fn run(mut self) {
        let mut retry = FIRST_RETRY;
        let mut last_problem = None;
        loop {
            let (wish, link) = (self.shared.state().wish.clone(), self.reception.link());
            let is_jump = matches!(&wish, Some(Wish { media: Media::Episode(_), .. }));
            if is_jump && self.shared.wait_for_change(&wish, JUMPS_SETTLE) {
                continue;
            }
            let result = self.carry_out(wish.as_ref());
            if let Err(problem) = &result {
                if last_problem.as_ref() != Some(problem) {
                    let _ = self.log.send(format!("{problem}; trying again"));
                    last_problem = Some(problem.clone());
                }
                let _ = self.pause_ours();
            }
            let failed = result.is_err();
            self.report(&wish, result);
            if failed {
                let changed = self.shared.wait_for_change(&wish, retry);
                retry = if changed { FIRST_RETRY } else { (retry * 2).min(LAST_RETRY) };
                continue;
            }
            (retry, last_problem) = (FIRST_RETRY, None);
            while !self.shared.wait_for_change(&wish, LOOK_AGAIN) && self.reception.link() == link {
            }
        }
    }

    fn report(&self, wish: &Option<Wish>, outcome: Result<Outcome, String>) {
        let mut state = self.shared.state();
        if state.wish == *wish {
            state.outcome = Some(outcome);
        }
    }

    fn carry_out(&mut self, wish: Option<&Wish>) -> Result<Outcome, String> {
        let Some(Wish { media, ahead }) = wish else {
            return self.pause_ours().map(|()| Outcome::Going);
        };
        let queue = self.look()?;
        let is_theirs = queue.is_playing && queue.holds != self.ours;
        if *ahead && is_theirs {
            return Ok(Outcome::Refrained);
        }
        match media {
            Media::Anything => self.go_on(queue),
            Media::Playlist(uri) if queue.holds.as_ref() == Some(uri) => self.go_on(queue),
            Media::Playlist(uri) => {
                let before = self.reception.streams();
                self.server.play(&queue.id, uri, true)?;
                self.ours = Some(uri.clone());
                // Refused for a playlist that never ends anyway.
                let _ = self.server.repeat(&queue.id);
                Ok(Outcome::After(before))
            }
            Media::Episode(order) => self.play_episode(queue, order),
        }
    }

    /// Goes on with what the queue holds.
    fn go_on(&mut self, queue: Queue) -> Result<Outcome, String> {
        if queue.is_playing || queue.holds.is_none() {
            return Ok(Outcome::Going);
        }
        let before = self.reception.streams();
        self.server.go_on(&queue.id)?;
        self.ours = queue.holds;
        Ok(Outcome::After(before))
    }

    fn play_episode(&mut self, queue: Queue, order: &Order) -> Result<Outcome, String> {
        let is_in = queue.holds.as_ref() == Some(&order.uri);
        if is_in && self.turn == Some(order.turn) {
            return self.go_on(queue);
        }
        let from = match order.from {
            Some(from) => from,
            None => self.server.resume_position(&order.uri)?,
        };
        // Until all is done, what is on is not known.
        self.turn = None;
        if !is_in {
            self.server.play(&queue.id, &order.uri, false)?;
            self.ours = Some(order.uri.clone());
        }
        let before = self.reception.streams();
        self.server.seek(&queue.id, from)?;
        self.ours = Some(order.uri.clone());
        self.turn = Some(order.turn);
        Ok(Outcome::After(before))
    }

    fn pause_ours(&mut self) -> Result<(), String> {
        if self.ours.is_none() || self.reception.speaker().is_none() {
            return Ok(());
        }
        let queue = self.look()?;
        if queue.is_playing && queue.holds == self.ours {
            self.server.pause(&queue.id)?;
        }
        Ok(())
    }

    /// What the speaker's queue holds now.
    fn look(&mut self) -> Result<Queue, String> {
        let speaker = self.reception.speaker().ok_or("the speaker is not connected")?;
        let id = match &self.queue {
            Some((known, id)) if *known == speaker => id.clone(),
            _ => {
                let id = self.server.queue_of(&speaker)?;
                self.queue = Some((speaker, id.clone()));
                id
            }
        };
        self.server.queue(id)
    }
}
