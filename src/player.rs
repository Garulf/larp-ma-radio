// SPDX-License-Identifier: GPL-3.0-or-later
//! Follows the game and keeps the right station playing. Nothing here runs on a game thread.

use crate::config::StationConfig;
use crate::director::{Director, Target};
use crate::scene::Scene;
use crate::song::Song;
use crate::station_stream::{SharedBuffer, StationStream};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How old the last look at the game may be before the music stops. The cabin and headphones get
/// longer, since a slow frame should not interrupt them.
const STALE_AROUND: Duration = Duration::from_millis(400);
const STALE_IN_THE_EARS: Duration = Duration::from_millis(2500);
const UNDER_SPEECH: f32 = 0.48;
const UNDER_CINEMATIC: f32 = 0.35;

/// The latest look at the game, handed over by the script.
#[derive(Clone, Default)]
pub struct SceneBoard(Arc<Mutex<Option<(Instant, Scene)>>>);

impl SceneBoard {
    pub fn post(&self, now: Instant, scene: Scene) {
        *self.0.lock().unwrap() = Some((now, scene));
    }

    fn fresh(&self, now: Instant) -> Option<Scene> {
        let (seen, scene) = (*self.0.lock().unwrap())?;
        let close = scene.seated || scene.headphones.is_some();
        let limit = if close { STALE_IN_THE_EARS } else { STALE_AROUND };
        (now.saturating_duration_since(seen) <= limit).then_some(scene)
    }
}

/// What the sound output should be playing right now.
#[derive(Default)]
pub struct Deck {
    pub audio: Option<SharedBuffer>,
    pub target: Target,
    /// The station that is on and its song.
    pub song: Option<(usize, Song)>,
}

pub type SharedDeck = Arc<Mutex<Deck>>;

pub struct Player {
    stations: Vec<StationConfig>,
    log: Sender<String>,
    scenes: SceneBoard,
    deck: SharedDeck,
    director: Director,
    playing: Option<(usize, StationStream)>,
}

impl Player {
    pub fn new(
        stations: Vec<StationConfig>,
        scenes: SceneBoard,
        deck: SharedDeck,
        log: Sender<String>,
    ) -> Self {
        Self { stations, log, scenes, deck, director: Director::default(), playing: None }
    }

    /// `volume` is the game's radio volume, or none while the game is paused.
    pub fn step(&mut self, now: Instant, volume: Option<f32>) {
        let scene = self.scenes.fresh(now).filter(|_| volume.is_some());
        let heard = scene.and_then(|scene| scene.audible());
        let (station, target) = self.director.step(now, heard);
        if self.playing.as_ref().map(|(playing, _)| *playing) != station {
            self.playing = station.and_then(|index| {
                let config = self.stations.get(index)?.clone();
                Some((index, StationStream::start(config, self.log.clone())))
            });
        }
        let level = volume.unwrap_or(0.0) * scene.map_or(1.0, |scene| ducking(&scene));
        let song = self.playing.as_ref().and_then(|(index, stream)| Some((*index, stream.song()?)));
        *self.deck.lock().unwrap() = Deck {
            song,
            audio: self.playing.as_ref().map(|(_, stream)| stream.buffer()),
            target: Target {
                left: target.left * level,
                right: target.right * level,
                sound: target.sound,
            },
        };
    }
}

fn ducking(scene: &Scene) -> f32 {
    match scene {
        Scene { cinematic: true, .. } => UNDER_CINEMATIC,
        Scene { speech: true, .. } => UNDER_SPEECH,
        _ => 1.0,
    }
}
