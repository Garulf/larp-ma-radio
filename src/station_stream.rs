// SPDX-License-Identifier: GPL-3.0-or-later
//! Keeps one station's audio coming in, on its own thread, until dropped.

use crate::buffer::AudioBuffer;
use crate::decode::Mp3Stream;
use crate::http;
use crate::icy::TitleReader;
use crate::song::Song;
use crate::station::Station;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(15);

pub type SharedBuffer = Arc<Mutex<AudioBuffer>>;

type SharedSong = Arc<Mutex<Option<Song>>>;

pub struct StationStream {
    buffer: SharedBuffer,
    song: SharedSong,
    stop: Arc<AtomicBool>,
    worker: Thread,
}

impl StationStream {
    pub fn start(station: Station, log: Sender<String>) -> Self {
        let buffer = SharedBuffer::default();
        let stop = Arc::new(AtomicBool::new(false));
        let song = SharedSong::default();
        let listener = Listener {
            station,
            log,
            buffer: Arc::clone(&buffer),
            song: Arc::clone(&song),
            stop: Arc::clone(&stop),
        };
        let worker = thread::spawn(move || listener.run()).thread().clone();
        Self { buffer, song, stop, worker }
    }

    pub fn buffer(&self) -> SharedBuffer {
        Arc::clone(&self.buffer)
    }

    /// The song playing now, if the station says.
    pub fn song(&self) -> Option<Song> {
        self.song.lock().unwrap().clone()
    }
}

impl Drop for StationStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.worker.unpark();
    }
}

struct Listener {
    station: Station,
    log: Sender<String>,
    buffer: SharedBuffer,
    song: SharedSong,
    stop: Arc<AtomicBool>,
}

impl Listener {
    fn run(self) {
        let mut retry = FIRST_RETRY;
        let mut last_problem = None;
        while !self.stopped() {
            let mut heard = false;
            let problem = self.listen(&mut heard);
            *self.song.lock().unwrap() = None;
            if heard {
                retry = FIRST_RETRY;
                last_problem = None;
            }
            if self.stopped() {
                return;
            }
            if last_problem.as_ref() != Some(&problem) {
                self.say(&format!("{problem}; trying again"));
                last_problem = Some(problem);
            }
            self.pause(retry);
            retry = (retry * 2).min(LAST_RETRY);
        }
    }

    /// Plays until told to stop or something goes wrong, and says what did.
    fn listen(&self, heard: &mut bool) -> String {
        let prepared = self.station.prepare(|| !self.stopped());
        let stream = match prepared.and_then(|()| http::open(&self.station.url)) {
            Ok(stream) => stream,
            Err(problem) => return problem,
        };
        let mut audio = TitleReader::new(stream.body, stream.title_interval);
        let mut decoder = Mp3Stream::default();
        let mut bytes = [0; 4096];
        while !self.stopped() {
            match audio.read(&mut bytes) {
                Ok(0) => return "the server closed the connection".to_owned(),
                Ok(count) => decoder.feed(&bytes[..count], |rate, frames| {
                    if !*heard {
                        *heard = true;
                        self.say("connected");
                    }
                    self.buffer.lock().unwrap().push(rate, frames);
                }),
                Err(error) => return error.to_string(),
            }
            if let Some(title) = audio.take_title() {
                self.say(&format!("now playing {title}"));
                *self.song.lock().unwrap() = Song::from_stream(&title, &self.station.name);
            }
        }
        String::new()
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn pause(&self, length: Duration) {
        let end = Instant::now() + length;
        while !self.stopped() {
            let Some(left) = end.checked_duration_since(Instant::now()) else { return };
            thread::park_timeout(left);
        }
    }

    fn say(&self, text: &str) {
        let _ = self.log.send(format!("{}: {text}", self.station.name));
    }
}
