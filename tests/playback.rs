// SPDX-License-Identifier: GPL-3.0-or-later
//! The whole path from the radio in the game to sound, against a small server that does what Music
//! Assistant does with the game's speaker.

use larp_ma_radio::jukebox::Jukebox;
use larp_ma_radio::mix::{Loudness, Mixer};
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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(8);
/// Well below the test tone, well above silence.
const AUDIBLE: i16 = 1000;
const RATE: u32 = 48000;
/// In seconds. So long that no test comes upon the end of one.
const SONG_LENGTH: f32 = 1e6;

/// The stations of most tests, by their place.
const VOID: usize = 0;
const BASS: usize = 1;
const PODCASTS: usize = 2;
const MISSING: usize = 3;
const LIVE: usize = 4;

const FIRST: u32 = 1;
const SECOND: u32 = 2;

/// Plays a tone on the speaker for whatever is in the queue.
#[derive(Clone)]
struct Server {
    reception: Reception,
    queue: Arc<Mutex<Queue>>,
    asked: Arc<Mutex<Vec<String>>>,
    /// Songs start only a while after the server said so.
    is_late: Arc<AtomicBool>,
    was_looked_at: Arc<AtomicBool>,
    /// The next thing that is put on starts, but the answer says otherwise.
    loses_answer: Arc<AtomicBool>,
}

#[derive(Default)]
struct Queue {
    /// An episode, an album or a song.
    holds: Option<String>,
    /// How many songs it was filled with.
    length: usize,
    seconds: f32,
    since: Option<Instant>,
    /// Nothing is left to play, as opposed to a pause.
    is_over: bool,
    paused: Option<Instant>,
}

/// Later than the radio lets go of a station that it has left.
const LATE: Duration = Duration::from_millis(5600);
/// How long the server still says "playing" after a pause.
const STALE: Duration = Duration::from_millis(300);

impl Server {
    fn start() -> (Self, Api) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let server = Self {
            reception: Reception::default(),
            queue: Arc::default(),
            asked: Arc::default(),
            is_late: Arc::default(),
            was_looked_at: Arc::default(),
            loses_answer: Arc::default(),
        };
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
                self.was_looked_at.store(true, Ordering::Relaxed);
                let state = match (queue.since, queue.is_over) {
                    (Some(_), _) => "playing",
                    (None, true) => "idle",
                    _ if queue.paused.is_some_and(|at| at.elapsed() < STALE) => "playing",
                    (None, false) => "paused",
                };
                let song =
                    json!({"uri": queue.holds, "provider_mappings": [{"item_id": queue.holds}]});
                let item = json!({"media_item": song});
                return Some(json!({"state": state, "current_item": item, "items": queue.length}));
            }
            "music/playlists/playlist_tracks" => {
                let playlist = args["item_id"].as_str().unwrap();
                note(format!("songs of {playlist}"));
                let song = |_| json!({"duration": SONG_LENGTH, "provider_mappings": [{"item_id": playlist}]});
                return (playlist != "missing").then(|| Vec::from_iter((0..3).map(song)).into());
            }
            "player_queues/clear" => {
                *queue = Queue::default();
                self.reception.stream_ended();
            }
            "player_queues/play_media" if args["option"] == "add" => {
                let songs = args["media"].as_array().unwrap();
                queue.length = songs.len();
                let song = &songs[0]["provider_mappings"][0]["item_id"];
                queue.holds = Some(song.as_str().unwrap().to_owned());
            }
            "player_queues/play_index" => {
                assert!((args["index"].as_u64().unwrap() as usize) < queue.length);
                note(format!("join {}", queue.holds.as_ref().unwrap()));
                queue.seconds = args["seek_position"].as_f64().unwrap() as f32;
                if self.is_late.load(Ordering::Relaxed) {
                    let server = self.clone();
                    thread::spawn(move || {
                        thread::sleep(LATE);
                        server.play(&mut server.queue.lock().unwrap());
                    });
                } else {
                    self.play(&mut queue);
                }
            }
            "music/item_by_uri" => return Some(json!({"resume_position_ms": 60_000})),
            "player_queues/play_media" => {
                let uri = args["media"].as_str().unwrap();
                note(format!("play {uri}"));
                *queue = Queue { holds: Some(uri.to_owned()), length: 1, ..Queue::default() };
                self.play(&mut queue);
                if self.loses_answer.swap(false, Ordering::Relaxed) {
                    return None;
                }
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
                queue.paused = Some(Instant::now());
                self.reception.stream_ended();
                queue.seconds += queue.since.take().unwrap().elapsed().as_secs_f32();
            }
            "player_queues/repeat" | "player_queues/crossfade" => {}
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
        *queue = Queue { holds: Some(uri.to_owned()), length: 1, ..Queue::default() };
        self.play(&mut queue);
    }

    /// What is on ends, and nothing follows.
    fn break_off(&self) {
        let mut queue = self.queue.lock().unwrap();
        (queue.since, queue.is_over) = (None, true);
        self.reception.stream_ended();
    }

    /// What was asked for since the last time.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }

    /// The second it was last started at.
    fn place(&self) -> f32 {
        self.queue.lock().unwrap().seconds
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
    paused: bool,
    log: Receiver<String>,
}

impl Car {
    fn on(station: usize) -> Self {
        let (server, api) = Server::start();
        let car = Self::with(server, api, station);
        wait_for("the first look", || car.server.was_looked_at.load(Ordering::Relaxed));
        car
    }

    fn with(server: Server, api: Api, station: usize) -> Self {
        let (scenes, deck) = (SceneBoard::default(), SharedDeck::default());
        let (say, log) = channel();
        let reception = server.reception.clone();
        let tape = Arc::new(Tape::new(vec![show()]));
        let stations = vec![
            Station::playlist("Void", "library://playlist/void"),
            Station::playlist("Bass", "library://playlist/bass"),
            Station::podcasts(Arc::clone(&tape)),
            Station::playlist("Missing", "library://playlist/missing"),
            Station::radio("Live", "library://radio/live"),
        ];
        let jukebox = Jukebox::start(api, reception.clone(), say);
        let name = "GTA VI".to_owned();
        let player =
            Player::new(stations, name, jukebox, reception, scenes.clone(), Arc::clone(&deck));
        let mixer = Mixer::new(RATE);
        let mut car = Self {
            server,
            player,
            tape,
            scenes,
            deck,
            scene: Scene::default(),
            mixer,
            paused: false,
            log,
        };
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

    fn step(&mut self) -> Option<usize> {
        self.scenes.post(Instant::now(), self.scene);
        self.player.step(Instant::now(), self.paused);
        self.deck.lock().unwrap().on_air
    }

    /// The loudest sample of the next hundredth of a second.
    fn hear(&mut self) -> i16 {
        if self.step().is_none() {
            return 0;
        }
        let (level, loudness) = {
            let deck = self.deck.lock().unwrap();
            (deck.level, deck.loudness)
        };
        let mut out = [0i16; 960];
        self.mixer.fill(
            Instant::now(),
            &mut self.server.reception.audio(),
            level,
            loudness,
            &mut out,
        );
        out.iter().map(|sample| sample.saturating_abs()).max().unwrap()
    }

    fn wait_until_heard(&mut self) {
        wait_for("music", || self.hear() > AUDIBLE);
    }

    fn wait_until_silent(&mut self) {
        wait_for("silence", || self.hear() == 0);
    }

    fn drive_for(&mut self, ms: u64) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            self.hear();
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
            self.hear();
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
    assert_eq!(car.server.asked(), ["songs of void", "join void"]);
    car.wait_for_lines("void", "Test");
    car.tune(BASS);
    car.wait_for_lines("Tuning in", "");
    car.wait_until_heard();
    assert_eq!(car.server.asked(), ["songs of bass", "join bass"]);
}

#[test]
fn a_station_that_was_left_has_moved_on_when_the_player_is_back() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    let (start, place) = (Instant::now(), car.server.place());
    assert!(place > 0.0, "in the middle of a song");
    car.tune_away();
    car.wait_until_silent();
    assert!(car.server.is_playing(), "it is only stopped after a while");
    wait_for("the pause", || {
        car.step();
        !car.server.is_playing()
    });
    car.tune(VOID);
    car.wait_until_heard();
    assert_eq!(car.server.asked(), ["songs of void", "join void", "pause", "join void"]);
    let moved = car.server.place() - place;
    assert!((moved - start.elapsed().as_secs_f32()).abs() < 1.5, "{moved} s");
}

#[test]
fn a_station_that_was_left_before_its_sound_came_is_paused_too() {
    let mut car = Car::on(VOID);
    car.server.is_late.store(true, Ordering::Relaxed);
    wait_for("the station to be asked for", || {
        car.step();
        car.server.asked.lock().unwrap().len() == 2
    });
    car.tune_away();
    wait_for("the sound", || {
        car.step();
        car.server.is_playing()
    });
    wait_for("the pause", || {
        car.step();
        !car.server.is_playing()
    });
}

#[test]
fn what_the_player_puts_on_is_heard_and_is_theirs_to_stop() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    car.server.queue.lock().unwrap().since = None;
    car.server.reception.stream_ended();
    car.wait_for_lines("Nothing is playing", "Play something on GTA VI");
    car.server.put_on("album");
    car.wait_until_heard();
    car.wait_for_lines("album", "Test");
    car.tune_away();
    car.drive_for(5600);
    assert!(car.server.is_playing());
    assert_eq!(car.server.asked(), ["songs of void", "join void"]);
}

#[test]
fn a_station_near_the_selection_is_ready_when_it_is_reached() {
    let mut car = Car::on(VOID);
    car.tune_away();
    car.scene.nearby[0] = Some(BASS);
    car.drive_for(100);
    car.scene.nearby[0] = Some(VOID);
    wait_for("the playlist", || {
        assert_eq!(car.hear(), 0);
        car.server.is_playing()
    });
    car.drive_for(100);
    car.tune(VOID);
    let start = Instant::now();
    car.wait_until_heard();
    assert!(start.elapsed() < Duration::from_millis(250), "{:?}", start.elapsed());
    assert_eq!(
        car.server.asked(),
        ["songs of void", "join void"],
        "neither passed by nor started twice"
    );
}

#[test]
fn what_the_last_game_left_playing_is_stopped() {
    let (server, api) = Server::start();
    server.put_on("leftover");
    let mut car = Car::with(server, api, VOID);
    car.tune_away();
    wait_for("the pause", || !car.server.is_playing());
    car.scene.nearby[0] = Some(VOID);
    wait_for("the station ahead", || {
        car.step();
        car.server.is_playing()
    });
    assert_eq!(car.server.asked(), ["pause", "songs of void", "join void"]);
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
    assert_eq!(car.server.asked(), ["songs of void", "join void"]);
}

#[test]
fn what_can_not_be_played_says_why_and_is_logged_once() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    car.tune(MISSING);
    let problem = "Music Assistant: No such thing.";
    car.wait_for_lines("Can't be played", problem);
    car.wait_until_silent();
    car.drive_for(1500);
    assert_eq!(
        car.server.asked(),
        ["songs of void", "join void", "songs of missing", "pause", "songs of missing"]
    );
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
    car.wait_until_silent();
    car.server.reception.connected("key".to_owned());
    car.wait_until_heard();
    assert_eq!(car.server.asked(), ["songs of void", "join void", "join void"]);
}

#[test]
fn a_server_that_restarts_and_forgets_the_queue_gets_it_again() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    car.server.reception.disconnected();
    *car.server.queue.lock().unwrap() = Queue::default();
    car.wait_until_silent();
    car.server.reception.connected("key".to_owned());
    car.wait_until_heard();
    let asked = ["songs of void", "join void", "songs of void", "join void"];
    assert_eq!(car.server.asked(), asked);
}

#[test]
fn music_carries_on_outside_and_stops_out_of_earshot() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    car.get_out(3.0);
    for _ in 0..50 {
        assert!(car.hear() > AUDIBLE, "still playing beside the car");
        thread::sleep(Duration::from_millis(10));
    }
    car.get_out(50.0);
    car.wait_until_silent();
    wait_for("the station to be let go", || {
        car.step();
        !car.server.is_playing()
    });
    car.get_out(3.0);
    car.wait_until_heard();
}

#[test]
fn pausing_the_game_or_muting_the_speaker_is_silent() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    car.paused = true;
    car.wait_until_silent();
    car.paused = false;
    car.wait_until_heard();
    car.server.reception.set_muted(true);
    car.wait_until_silent();
}

#[test]
fn a_game_that_stops_reporting_goes_silent() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    let start = Instant::now();
    car.scenes.post(start, car.scene);
    let on_air_after = |car: &mut Car, ms| {
        car.player.step(start + Duration::from_millis(ms), false);
        car.deck.lock().unwrap().on_air
    };
    assert_eq!(on_air_after(&mut car, 2400), Some(VOID));
    assert_eq!(on_air_after(&mut car, 2600), None);
    car.get_out(3.0);
    car.scenes.post(start + Duration::from_millis(3000), car.scene);
    assert_eq!(on_air_after(&mut car, 3300), Some(VOID));
    assert_eq!(on_air_after(&mut car, 3500), None);
}

#[test]
fn an_episode_plays_from_its_place_and_jumps_when_told() {
    let mut car = Car::on(PODCASTS);
    car.tape.play(FIRST, Instant::now());
    car.wait_until_heard();
    wait_for("the position to move on", || {
        car.hear();
        car.tape.position() > 60.2
    });
    assert_eq!(car.server.asked(), ["play pod1", "seek 60"]);

    car.tape.go_to(300.0, Instant::now() + Duration::from_secs(5));
    assert_eq!(car.tape.position(), 300.0);
    wait_for("the sound after the jump", || car.hear() > AUDIBLE && car.tape.position() > 300.0);
    assert_eq!(car.server.asked(), ["seek 300"]);

    car.tape.play(SECOND, Instant::now());
    assert_eq!(car.tape.position(), 0.0);
    wait_for("the next episode", || car.hear() > AUDIBLE && car.tape.position() > 60.0);
    assert_eq!(car.server.asked(), ["play pod2", "seek 60"]);
}

#[test]
fn an_episode_goes_on_where_it_was_after_a_playlist() {
    let mut car = Car::on(PODCASTS);
    car.tape.play(FIRST, Instant::now());
    car.wait_until_heard();
    car.tape.go_to(300.0, Instant::now() + Duration::from_secs(5));
    wait_for("some of it", || {
        car.hear();
        car.tape.position() > 301.0
    });
    assert_eq!(car.deck.lock().unwrap().loudness, Loudness::PODCAST);
    car.tune(VOID);
    car.wait_for_lines("void", "Test");
    assert_eq!(car.deck.lock().unwrap().loudness, Loudness::MUSIC);
    let left_off = car.tape.position();
    assert!((301.0..303.0).contains(&left_off), "{left_off}");
    car.server.asked();
    car.tune(PODCASTS);
    car.wait_for_lines("pod1", "Test");
    assert_eq!(car.server.asked(), ["play pod1", "seek 301"]);
}

const PLAY_LIVE: &str = "play library://radio/live";

#[test]
fn a_radio_station_is_joined_live_every_time() {
    let mut car = Car::on(LIVE);
    car.wait_until_heard();
    car.wait_for_lines("library://radio/live", "Test");
    assert_eq!(car.deck.lock().unwrap().loudness, Loudness::BROADCAST);
    car.tune_away();
    wait_for("the pause", || {
        car.step();
        !car.server.is_playing()
    });
    car.tune(LIVE);
    car.wait_until_heard();
    assert_eq!(car.server.asked(), [PLAY_LIVE, "pause", PLAY_LIVE]);
}

#[test]
fn a_radio_station_takes_turns_with_playlists_and_podcasts() {
    let mut car = Car::on(LIVE);
    car.wait_until_heard();
    car.tune(VOID);
    car.wait_for_lines("void", "Test");
    car.tune(LIVE);
    car.wait_for_lines("library://radio/live", "Test");
    car.tape.play(FIRST, Instant::now());
    car.tune(PODCASTS);
    car.wait_for_lines("pod1", "Test");
    car.tune(LIVE);
    car.wait_for_lines("library://radio/live", "Test");
    let asked =
        [PLAY_LIVE, "songs of void", "join void", PLAY_LIVE, "play pod1", "seek 60", PLAY_LIVE];
    assert_eq!(car.server.asked(), asked);
}

#[test]
fn a_radio_station_without_a_song_shows_only_its_name() {
    let mut car = Car::on(LIVE);
    car.wait_until_heard();
    car.server.reception.set_song(None);
    car.hear();
    assert_eq!(car.lines(), None);
}

#[test]
fn a_broadcast_that_breaks_off_comes_back_but_is_not_hammered() {
    let mut car = Car::on(LIVE);
    car.wait_until_heard();
    car.server.break_off();
    car.drive_for(3000);
    assert_eq!(car.server.asked(), [PLAY_LIVE], "it has only just been started");
    let start = Instant::now();
    while car.hear() <= AUDIBLE {
        assert!(start.elapsed() < Duration::from_secs(12), "it never came back");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(car.server.asked(), [PLAY_LIVE]);
}

#[test]
fn a_broadcast_that_the_player_pauses_stays_paused() {
    let mut car = Car::on(LIVE);
    car.wait_until_heard();
    car.server.queue.lock().unwrap().since = None;
    car.server.reception.stream_ended();
    car.drive_for(11000);
    // The server lets go of what has been paused for half a minute.
    car.server.queue.lock().unwrap().is_over = true;
    car.drive_for(1500);
    assert_eq!(car.server.asked(), [PLAY_LIVE]);
    car.wait_for_lines("Nothing is playing", "Play something on GTA VI");
}

#[test]
fn a_broadcast_whose_answer_was_lost_is_still_ours_to_stop() {
    let mut car = Car::on(VOID);
    car.wait_until_heard();
    car.server.loses_answer.store(true, Ordering::Relaxed);
    car.tune(LIVE);
    car.wait_for_lines("library://radio/live", "Test");
    car.tune_away();
    wait_for("the pause", || {
        car.step();
        !car.server.is_playing()
    });
}

#[test]
fn coming_back_just_as_a_broadcast_is_paused_starts_it_anew() {
    let mut car = Car::on(LIVE);
    car.wait_until_heard();
    car.tune_away();
    wait_for("the pause", || {
        car.step();
        !car.server.is_playing()
    });
    car.tune(LIVE);
    car.step();
    car.wait_until_heard();
    assert_eq!(car.server.asked(), [PLAY_LIVE, "pause", PLAY_LIVE]);
}
