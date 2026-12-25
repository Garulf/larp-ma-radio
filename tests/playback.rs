// SPDX-License-Identifier: GPL-3.0-or-later
//! The whole path from the radio in the game to sound, against a small server that does what Music
//! Assistant does with the game's speaker.

use larp_ma_radio::director::Target;
use larp_ma_radio::jukebox::Jukebox;
use larp_ma_radio::mix::Mixer;
use larp_ma_radio::music_assistant::Server as Api;
use larp_ma_radio::player::{Player, SceneBoard, SharedDeck};
use larp_ma_radio::podcasts::{Episode, Show};
use larp_ma_radio::reception::{Place, Reception};
use larp_ma_radio::scene::{CarRadio, Scene};
use larp_ma_radio::song::Song;
use larp_ma_radio::station::Station;
use larp_ma_radio::tape::Tape;
use serde_json::{Value, json};
use std::f32::consts::TAU;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(8);
/// Well below the test tone in the cabin and beside the car, well above silence.
const AUDIBLE: f32 = 0.015;
const RATE: u32 = 48000;

/// The stations of most tests, by their place.
const RADIO: usize = 0;
const VOID: usize = 1;
const BASS: usize = 2;
const PODCASTS: usize = 3;

const FIRST: u32 = 1;
const SECOND: u32 = 2;

/// Plays a tone on the speaker for whatever is in the queue.
#[derive(Clone)]
struct Server {
    reception: Reception,
    queue: Arc<Mutex<Queue>>,
    asked: Arc<Mutex<Vec<String>>>,
}

#[derive(Default)]
struct Queue {
    holds: Option<String>,
    seconds: f32,
    since: Option<Instant>,
}

impl Server {
    fn start() -> (Self, Api) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let server =
            Self { reception: Reception::default(), queue: Arc::default(), asked: Arc::default() };
        server.reception.connected("key".to_owned());
        let answering = server.clone();
        thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                answering.answer(connection);
            }
        });
        (server, Api::new(address, "token").unwrap())
    }

    fn answer(&self, mut connection: TcpStream) {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            connection.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap();
        let length = head.split("Content-Length: ").nth(1).unwrap().lines().next().unwrap();
        let mut question = vec![0; length.parse().unwrap()];
        connection.read_exact(&mut question).unwrap();
        let question: Value = serde_json::from_slice(&question).unwrap();
        let (status, answer) = match self.carry_out(&question) {
            Some(answer) => (200, answer),
            None => (404, json!({"details": "No such thing."})),
        };
        write!(connection, "HTTP/1.0 {status} X\r\n\r\n{answer}").unwrap();
    }

    fn carry_out(&self, question: &Value) -> Option<Value> {
        let (command, args) = (question["command"].as_str().unwrap(), &question["args"]);
        let mut queue = self.queue.lock().unwrap();
        let note = |text: String| self.asked.lock().unwrap().push(text);
        match command {
            "players/all" => {
                return Some(json!([{"player_id": "pl1", "protocols": [{"protocol_id": "key"}]}]));
            }
            "player_queues/get" => {
                let state = if queue.since.is_some() { "playing" } else { "paused" };
                let source = queue.holds.as_ref().map(|uri| json!({"uri": uri}));
                return Some(json!({"state": state, "sources": Vec::from_iter(source)}));
            }
            "music/item_by_uri" => return Some(json!({"resume_position_ms": 60_000})),
            "player_queues/play_media" => {
                let uri = args["media"].as_str().unwrap();
                note(format!("play {uri}"));
                if uri == "missing" {
                    return None;
                }
                queue.holds = Some(uri.to_owned());
                queue.seconds = 0.0;
                self.play(&mut queue);
            }
            "player_queues/seek" => {
                note(format!("seek {}", args["position"]));
                queue.seconds = args["position"].as_f64().unwrap() as f32;
                self.play(&mut queue);
            }
            "player_queues/play" => {
                note("go on".to_owned());
                self.play(&mut queue);
            }
            "player_queues/pause" => {
                note("pause".to_owned());
                self.reception.stream_ended();
                queue.seconds += queue.since.take().unwrap().elapsed().as_secs_f32();
            }
            // As for a dynamic playlist.
            "player_queues/repeat" if queue.holds.as_deref() == Some("void") => return None,
            "player_queues/repeat" => {}
            other => panic!("unexpected question: {other}"),
        }
        Some(Value::Null)
    }

    /// Starts a stream of half a minute.
    fn play(&self, queue: &mut Queue) {
        let now = Instant::now();
        queue.since = Some(now);
        self.reception.stream_ended();
        self.reception.stream_started();
        let tone = |n| [0.2 * (n as f32 * 440.0 * TAU / RATE as f32).sin(); 2];
        self.reception.push(now, RATE, &Vec::from_iter((0..RATE * 30).map(tone)));
        self.reception.set_song(Song::new(queue.holds.as_deref().unwrap(), "Test"));
        self.reception.set_place(Place { at: now, seconds: queue.seconds, speed: 1.0 });
    }

    /// The player puts something on in Music Assistant itself.
    fn put_on(&self, uri: &str) {
        let mut queue = self.queue.lock().unwrap();
        *queue = Queue { holds: Some(uri.to_owned()), ..Queue::default() };
        self.play(&mut queue);
    }

    /// What was asked for since the last time.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }

    fn is_playing(&self) -> bool {
        self.queue.lock().unwrap().since.is_some()
    }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < PATIENCE, "waited too long for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

struct Car {
    server: Server,
    player: Player,
    tape: Arc<Tape>,
    scenes: SceneBoard,
    deck: SharedDeck,
    scene: Scene,
    mixer: Mixer,
    log: Receiver<String>,
}

impl Car {
    fn on(station: usize) -> Self {
        let (server, api) = Server::start();
        let (scenes, deck) = (SceneBoard::default(), SharedDeck::default());
        let (say, log) = channel();
        let reception = server.reception.clone();
        let tape = Arc::new(Tape::new(vec![show()]));
        let stations = vec![
            Station::speaker(),
            Station::playlist("Void", "void"),
            Station::playlist("Bass", "bass"),
            Station::podcasts(Arc::clone(&tape)),
            Station::playlist("Missing", "missing"),
        ];
        let jukebox = Jukebox::start(api, reception.clone(), say);
        let name = "GTA VI".to_owned();
        let player =
            Player::new(stations, name, jukebox, reception, scenes.clone(), Arc::clone(&deck));
        let mixer = Mixer::new(RATE);
        let mut car =
            Self { server, player, tape, scenes, deck, scene: Scene::default(), mixer, log };
        car.scene.seated = true;
        car.tune(station);
        car
    }

    fn tune(&mut self, station: usize) {
        let radio = CarRadio { station: Some(station), powered: true, position: [0.0; 3] };
        self.scene.car = Some(radio);
        self.scene.tuned = Some(station);
    }

    /// The radio is on one of the game's own stations.
    fn tune_away(&mut self) {
        self.scene.car = None;
        self.scene.tuned = None;
    }

    fn get_out(&mut self, metres: f32) {
        self.scene.seated = false;
        self.scene.tuned = None;
        self.scene.player = [metres, 0.0, 0.0];
    }

    fn step(&mut self, volume: Option<f32>) -> Target {
        self.scenes.post(Instant::now(), self.scene);
        self.player.step(Instant::now(), volume);
        self.deck.lock().unwrap().target
    }

    /// The loudest sample of the next hundredth of a second.
    fn hear(&mut self, volume: Option<f32>) -> f32 {
        let target = self.step(volume);
        let mut out = [[0.0; 2]; 480];
        let mut audio = self.server.reception.audio();
        self.mixer.render(Instant::now(), &mut audio, target, &mut out);
        out.iter().flatten().fold(0.0, |peak, sample| peak.max(sample.abs()))
    }

    fn wait_until_heard(&mut self) {
        wait_for("music", || self.hear(Some(1.0)) > AUDIBLE);
    }

    fn wait_until_silent(&mut self, volume: Option<f32>) {
        wait_for("silence", || self.hear(volume) == 0.0);
    }

    fn drive_for(&mut self, ms: u64) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            self.hear(Some(1.0));
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// The two lines under the station's name.
    fn lines(&self) -> Option<(String, String)> {
        let song = self.deck.lock().unwrap().song.clone();
        song.map(|(_, song)| (song.title, song.artist))
    }

    fn wait_for_lines(&mut self, title: &str, artist: &str) {
        let expected = Some((title.to_owned(), artist.to_owned()));
        wait_for(title, || {
            self.hear(Some(1.0));
            self.lines() == expected
        });
    }
}

fn show() -> Show {
    let episode = |track_list| Episode {
        track_list,
        title: format!("Episode {track_list}"),
        uri: format!("pod{track_list}"),
        length: 600.0,
        resume: 0.0,
    };
    let episodes = vec![episode(FIRST), episode(SECOND)];
    Show { key: 9, name: "Show".to_owned(), cover: None, episodes }
}

#[test]
fn a_playlist_starts_when_the_radio_is_on_it() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    assert_eq!(car.server.asked(), ["play void"]);
    car.wait_for_lines("void", "Test");
    car.tune(BASS);
    car.wait_for_lines("Tuning in", "");
    car.wait_until_heard();
    assert_eq!(car.server.asked(), ["play bass"]);
}

#[test]
fn a_playlist_that_was_left_goes_on_where_it_was() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    car.tune_away();
    car.wait_until_silent(Some(1.0));
    assert!(car.server.is_playing(), "it is only stopped after a while");
    wait_for("the pause", || {
        car.step(Some(1.0));
        !car.server.is_playing()
    });
    car.tune(VOID);
    car.wait_until_heard();
    assert_eq!(car.server.asked(), ["play void", "pause", "go on"]);
}

#[test]
fn the_speakers_own_station_plays_what_music_assistant_plays() {
    let mut car = Car::on(RADIO);
    car.wait_for_lines("Nothing is playing", "Play something on GTA VI");
    car.server.put_on("album");
    car.wait_until_heard();
    car.wait_for_lines("album", "Test");
    car.tune_away();
    car.drive_for(5600);
    assert!(car.server.is_playing(), "what the player put on is theirs to stop");
    assert!(car.server.asked().is_empty());
}

#[test]
fn the_speakers_own_station_goes_on_with_what_was_on_last() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    car.tune(RADIO);
    car.wait_until_heard();
    assert_eq!(car.server.asked(), ["play void"]);
}

#[test]
fn a_station_near_the_selection_is_ready_when_it_is_reached() {
    let mut car = Car::on(VOID);
    car.tune_away();
    car.scene.nearby[0] = Some(BASS);
    car.drive_for(100);
    car.scene.nearby[0] = Some(VOID);
    wait_for("the playlist", || {
        assert_eq!(car.hear(Some(1.0)), 0.0);
        car.server.is_playing()
    });
    car.drive_for(100);
    car.tune(VOID);
    let start = Instant::now();
    car.wait_until_heard();
    assert!(start.elapsed() < Duration::from_millis(250), "{:?}", start.elapsed());
    assert_eq!(car.server.asked(), ["play void"], "neither passed by nor started twice");
}

#[test]
fn passing_a_station_does_not_stop_the_players_own_music() {
    let mut car = Car::on(VOID);
    car.tune_away();
    car.server.put_on("album");
    car.scene.nearby[0] = Some(VOID);
    car.drive_for(800);
    assert!(car.server.asked().is_empty());
    car.tune(VOID);
    car.wait_for_lines("Tuning in", "");
    car.wait_for_lines("void", "Test");
    assert_eq!(car.server.asked(), ["play void"]);
}

#[test]
fn what_can_not_be_played_says_why_and_is_logged_once() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    car.tune(4);
    let problem = "Music Assistant: No such thing.";
    car.wait_for_lines("Can't be played", problem);
    car.wait_until_silent(Some(1.0));
    car.drive_for(1500);
    assert_eq!(car.server.asked(), ["play void", "play missing", "pause", "play missing"]);
    assert_eq!(car.log.try_iter().collect::<Vec<_>>(), [format!("{problem}; trying again")]);
    car.tune(VOID);
    car.wait_until_heard();
}

#[test]
fn a_speaker_that_connects_late_plays_by_itself() {
    let mut car = Car::on(VOID);
    car.server.reception.disconnected();
    car.wait_for_lines("Can't be played", "the speaker is not connected");
    car.server.reception.connected("key".to_owned());
    car.wait_until_heard();

    car.server.queue.lock().unwrap().since = None;
    car.server.reception.disconnected();
    car.wait_until_silent(Some(1.0));
    car.server.reception.connected("key".to_owned());
    car.wait_until_heard();
    assert_eq!(car.server.asked(), ["play void", "go on"]);
}

#[test]
fn music_carries_on_outside_and_stops_out_of_earshot() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    car.get_out(3.0);
    for _ in 0..50 {
        assert!(car.hear(Some(1.0)) > AUDIBLE, "still playing beside the car");
        thread::sleep(Duration::from_millis(10));
    }
    car.get_out(50.0);
    car.wait_until_silent(Some(1.0));
    wait_for("the station to be let go", || {
        car.step(Some(1.0));
        !car.server.is_playing()
    });
    car.get_out(3.0);
    car.wait_until_heard();
}

#[test]
fn pausing_the_game_or_turning_the_volume_down_is_silent() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    car.wait_until_silent(None);
    car.wait_until_heard();
    car.wait_until_silent(Some(0.0));
    car.wait_until_heard();
    car.server.reception.set_muted(true);
    car.wait_until_silent(Some(1.0));
}

#[test]
fn a_game_that_stops_reporting_goes_silent() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    let start = Instant::now();
    car.scenes.post(start, car.scene);
    let target_after = |car: &mut Car, ms| {
        car.player.step(start + Duration::from_millis(ms), Some(1.0));
        car.deck.lock().unwrap().target.left
    };
    assert_eq!(target_after(&mut car, 2400), 1.0);
    assert_eq!(target_after(&mut car, 2600), 0.0);
    car.get_out(3.0);
    car.scenes.post(start + Duration::from_millis(3000), car.scene);
    assert!(target_after(&mut car, 3300) > 0.0);
    assert_eq!(target_after(&mut car, 3500), 0.0);
}

#[test]
fn speech_turns_the_music_down() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    let normal = car.step(Some(0.8)).left;
    car.scene.speech = true;
    let under_speech = car.step(Some(0.8)).left;
    assert!(normal == 0.8 && under_speech < 0.5 * normal);
}

#[test]
fn an_episode_plays_from_its_place_and_jumps_when_told() {
    let mut car = Car::on(PODCASTS);
    car.tape.play(FIRST, Instant::now());
    car.wait_until_heard();
    wait_for("the position to move on", || {
        car.hear(Some(1.0));
        car.tape.position() > 60.2
    });
    assert_eq!(car.server.asked(), ["play pod1", "seek 60"]);

    car.tape.go_to(300.0, Instant::now() + Duration::from_secs(5));
    assert_eq!(car.tape.position(), 300.0);
    wait_for("the sound after the jump", || {
        car.hear(Some(1.0)) > AUDIBLE && car.tape.position() > 300.0
    });
    assert_eq!(car.server.asked(), ["seek 300"]);

    car.tape.play(SECOND, Instant::now());
    assert_eq!(car.tape.position(), 0.0);
    wait_for("the next episode", || car.hear(Some(1.0)) > AUDIBLE && car.tape.position() > 60.0);
    assert_eq!(car.server.asked(), ["play pod2", "seek 60"]);
}

#[test]
fn an_episode_goes_on_where_it_was_after_a_playlist() {
    let mut car = Car::on(PODCASTS);
    car.tape.play(FIRST, Instant::now());
    car.wait_until_heard();
    car.tape.go_to(300.0, Instant::now() + Duration::from_secs(5));
    wait_for("some of it", || {
        car.hear(Some(1.0));
        car.tape.position() > 301.0
    });
    car.tune(VOID);
    car.wait_for_lines("void", "Test");
    let left_off = car.tape.position();
    assert!((301.0..303.0).contains(&left_off), "{left_off}");
    car.server.asked();
    car.tune(PODCASTS);
    car.wait_for_lines("pod1", "Test");
    assert_eq!(car.server.asked(), ["play pod1", "seek 301"]);
}
