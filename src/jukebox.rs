// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes Music Assistant play on the game's speaker what the player tunes to. A worker carries out
//! the newest wish, since the server can take many seconds and does one thing after the other.

use crate::clock::{self, Program};
use crate::music_assistant::{Queue, Server};
use crate::reception::Reception;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(30);
/// A jump is often followed by another, and the game makes one of its own after starting an episode.
const JUMPS_SETTLE: Duration = Duration::from_millis(300);
/// The server says that it has started a song a while before the sound comes.
const SOUND_TAKES: Duration = Duration::from_secs(10);
/// How often to look whether the speaker has a new connection.
const LOOK_AGAIN: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
pub enum Media {
    Playlist(String),
    Radio(String),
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
            is_clean: false,
            ours: None,
            turn: None,
            started: None,
            is_held: false,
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
    /// What the last game left playing was stopped.
    is_clean: bool,
    /// What we made it play. Anything else was put on by the player and is theirs to stop.
    ours: Option<Ours>,
    /// That of the episode last put on.
    turn: Option<u32>,
    /// When something was last started, and how many streams there had been.
    started: Option<(Instant, u32)>,
    /// The player has paused the broadcast. After a while the server says that it is over.
    is_held: bool,
}

enum Ours {
    Station {
        uri: String,
        program: Program,
    },
    /// An episode or a radio station.
    Single(String),
}

impl Ours {
    fn is_in(&self, queue: &Queue) -> bool {
        match self {
            Self::Station { program, .. } => {
                program.has(&queue.song_ids) && program.length() == queue.length
            }
            Self::Single(uri) => queue.holds.as_ref() == Some(uri),
        }
    }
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
            while !self.shared.wait_for_change(&wish, LOOK_AGAIN)
                && self.reception.link() == link
                && !self.has_broken_off(wish.as_ref())
            {}
        }
    }

    fn report(&self, wish: &Option<Wish>, outcome: Result<Outcome, String>) {
        let mut state = self.shared.state();
        if state.wish == *wish {
            state.outcome = Some(outcome);
        }
    }

    fn carry_out(&mut self, wish: Option<&Wish>) -> Result<Outcome, String> {
        self.clean_up()?;
        let Some(Wish { media, ahead }) = wish else {
            return self.fall_silent().map(|()| Outcome::Going);
        };
        let queue = self.look()?;
        let is_theirs = queue.is_playing && !self.holds_ours(&queue);
        if *ahead && is_theirs {
            return Ok(Outcome::Refrained);
        }
        match media {
            Media::Playlist(uri) => self.join(queue, uri),
            Media::Radio(uri) => self.tune_in(queue, uri),
            Media::Episode(order) => self.play_episode(queue, order),
        }
    }

    fn holds_ours(&self, queue: &Queue) -> bool {
        self.ours.as_ref().is_some_and(|ours| ours.is_in(queue))
    }

    /// Tunes in to a station where it is by now.
    fn join(&mut self, queue: Queue, station: &str) -> Result<Outcome, String> {
        if let Some(Ours::Station { uri, program }) = &self.ours
            && uri == station
            && self.holds_ours(&queue)
        {
            if queue.is_playing {
                return Ok(Outcome::Going);
            }
            if let Some(before) = self.sound_is_coming() {
                return Ok(Outcome::After(before));
            }
            if let Some(place) = program.at(clock::now()) {
                return self.start(&queue, place);
            }
        }
        let songs = self.server.songs(station)?;
        let program = Program::new(station, &songs, clock::now());
        let program = program.ok_or("the playlist has no songs that can be played")?;
        self.server.fill(&queue.id, program.entries())?;
        self.server.repeat(&queue.id)?;
        // A station without it is still a station.
        let _ = self.server.crossfade(&queue.id);
        let place = program.at(clock::now()).unwrap_or_default();
        self.ours = Some(Ours::Station { uri: station.to_owned(), program });
        self.reception.set_song(None);
        self.start(&queue, place)
    }

    /// Tunes in to a broadcast. After a pause it is started anew, since it has moved on.
    fn tune_in(&mut self, queue: Queue, station: &str) -> Result<Outcome, String> {
        if queue.holds.as_deref() == Some(station) {
            // For a moment after our own pause the server still says that it plays.
            let was_paused = self.started.is_none() && self.holds_ours(&queue);
            if queue.is_playing && !was_paused {
                return Ok(Outcome::Going);
            }
            if let Some(before) = self.sound_is_coming() {
                return Ok(Outcome::After(before));
            }
        }
        self.reception.set_song(None);
        let before = self.reception.streams();
        // It may start even if the answer gets lost.
        self.ours = Some(Ours::Single(station.to_owned()));
        self.server.play(&queue.id, station)?;
        self.has_started(before);
        Ok(Outcome::After(before))
    }

    /// Whether the broadcast that is wished for has ended by itself. One that was started only a
    /// moment ago is given some time, so that one that always fails is not started all the time.
    fn has_broken_off(&mut self, wish: Option<&Wish>) -> bool {
        let Some(Wish { media: Media::Radio(station), .. }) = wish else { return false };
        let is_new = self.started.is_some_and(|(at, _)| at.elapsed() < SOUND_TAKES);
        if is_new || self.reception.is_streaming() {
            self.is_held = false;
            return false;
        }
        let Ok(queue) = self.look() else { return false };
        self.is_held |= !queue.is_playing && !queue.is_over;
        queue.is_over && !self.is_held && queue.holds.as_ref() == Some(station)
    }

    fn start(&mut self, queue: &Queue, place: (usize, u32)) -> Result<Outcome, String> {
        let before = self.reception.streams();
        self.server.start(&queue.id, place.0, place.1)?;
        self.has_started(before);
        Ok(Outcome::After(before))
    }

    fn has_started(&mut self, streams_before: u32) {
        self.started = Some((Instant::now(), streams_before));
        self.is_held = false;
    }

    /// The number of streams before the one that was asked for, while it has not come.
    fn sound_is_coming(&self) -> Option<u32> {
        let (at, before) = self.started?;
        let is_coming = at.elapsed() < SOUND_TAKES && self.reception.streams() == before;
        is_coming.then_some(before)
    }

    /// Goes on with the episode that the queue holds.
    fn go_on(&mut self, queue: Queue) -> Result<Outcome, String> {
        if queue.is_playing {
            return Ok(Outcome::Going);
        }
        let before = self.reception.streams();
        self.server.go_on(&queue.id)?;
        self.has_started(before);
        self.ours = queue.holds.map(Ours::Single);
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
            self.server.play(&queue.id, &order.uri)?;
        }
        self.ours = Some(Ours::Single(order.uri.clone()));
        let before = self.reception.streams();
        self.server.seek(&queue.id, from)?;
        self.has_started(before);
        self.turn = Some(order.turn);
        Ok(Outcome::After(before))
    }

    /// The speaker is there only while the game runs, but the server plays on when it is gone.
    fn clean_up(&mut self) -> Result<(), String> {
        if self.is_clean || self.reception.speaker().is_none() {
            return Ok(());
        }
        let queue = self.look()?;
        if queue.is_playing {
            self.server.pause(&queue.id)?;
        }
        self.is_clean = true;
        Ok(())
    }

    /// Nobody listens any more. A pause does nothing to what was started a moment ago and is not
    /// heard yet, so that is waited for.
    fn fall_silent(&mut self) -> Result<(), String> {
        loop {
            self.pause_ours()?;
            let may_come = self.started.is_some_and(|(at, _)| at.elapsed() < SOUND_TAKES);
            if !may_come || self.shared.wait_for_change(&None, LOOK_AGAIN) {
                return Ok(());
            }
        }
    }

    fn pause_ours(&mut self) -> Result<(), String> {
        if self.ours.is_none() || self.reception.speaker().is_none() {
            return Ok(());
        }
        let queue = self.look()?;
        if queue.is_playing && self.holds_ours(&queue) {
            self.server.pause(&queue.id)?;
            self.started = None;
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
