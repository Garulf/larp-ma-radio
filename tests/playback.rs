// SPDX-License-Identifier: GPL-3.0-or-later
//! The whole path from a station on the network to sound, against a small server that answers the
//! way Web Broadcast does.

use larp_ma_radio::config::parse;
use larp_ma_radio::director::Target;
use larp_ma_radio::mix::Mixer;
use larp_ma_radio::music_assistant::{Jukebox, Playlist, Server as MusicAssistant};
use larp_ma_radio::player::{Player, SceneBoard, SharedDeck};
use larp_ma_radio::podcasts::{Episode, Show};
use larp_ma_radio::scene::{CarRadio, Scene};
use larp_ma_radio::station::Station;
use larp_ma_radio::station_stream::StationStream;
use larp_ma_radio::tape::Tape;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const TONE: &[u8] = include_bytes!("data/tone-440.mp3");
const TITLE_INTERVAL: usize = 1024;
const PATIENCE: Duration = Duration::from_secs(8);
/// Well below the test tone in the cabin (0.06) and beside the car (0.03), well above silence.
const AUDIBLE: f32 = 0.015;

/// Repeats a tone to every listener, at the speed it plays.
struct Server {
    address: SocketAddr,
    requests: Receiver<String>,
    stop: Arc<Mutex<Vec<TcpStream>>>,
}

impl Server {
    fn start() -> Self {
        Self::on(TcpListener::bind("127.0.0.1:0").unwrap())
    }

    fn on(listener: TcpListener) -> Self {
        let address = listener.local_addr().unwrap();
        let (report, requests) = channel();
        let connections: Arc<Mutex<Vec<TcpStream>>> = Arc::default();
        let stop = Arc::clone(&connections);
        thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                connections.lock().unwrap().push(connection.try_clone().unwrap());
                let report = report.clone();
                thread::spawn(move || serve(connection, &report));
            }
        });
        Self { address, requests, stop }
    }

    fn station(&self, name: &str) -> Station {
        let line = format!("{name} = http://{}/web_broadcast/{name}.mp3", self.address);
        parse(&line).stations.remove(0).into()
    }

    fn hang_up(&self) {
        for connection in self.stop.lock().unwrap().drain(..) {
            let _ = connection.shutdown(std::net::Shutdown::Both);
        }
    }

    fn listeners(&self) -> usize {
        let mut connections = self.stop.lock().unwrap();
        connections.retain(|connection| {
            connection.set_nonblocking(true).unwrap();
            let open = !matches!(connection.peek(&mut [0]), Ok(0) | Err(_))
                || connection
                    .peek(&mut [0])
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock);
            connection.set_nonblocking(false).unwrap();
            open
        });
        connections.len()
    }
}

fn serve(mut connection: TcpStream, report: &Sender<String>) {
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        if connection.read_exact(&mut byte).is_err() {
            return;
        }
        request.push(byte[0]);
    }
    let request = String::from_utf8(request).unwrap();
    if request.starts_with("POST") {
        return answer(connection, &request, report);
    }
    report.send(request).unwrap();
    let head = format!(
        "HTTP/1.0 200 OK\r\nContent-Type: audio/mpeg\r\nicy-metaint: {TITLE_INTERVAL}\r\n\r\n"
    );
    if connection.write_all(head.as_bytes()).is_err() {
        return;
    }
    let mut title = b"\x02StreamTitle='Test - Tone';".to_vec();
    title.resize(33, 0);
    let audio = TONE.iter().copied().cycle();
    let mut audio = audio.peekable();
    for block in 0.. {
        let mut bytes: Vec<u8> = audio.by_ref().take(TITLE_INTERVAL).collect();
        if block == 0 {
            bytes.extend(&title)
        } else {
            bytes.push(0)
        }
        if connection.write_all(&bytes).is_err() {
            return;
        }
        // Two seconds at once, then real time: 128 kbit/s is 16 bytes per millisecond.
        if block > 32 {
            thread::sleep(Duration::from_millis(64));
        }
    }
}

/// Music Assistant's side: it has one Web Broadcast station and does what it is asked.
fn answer(mut connection: TcpStream, head: &str, report: &Sender<String>) {
    let length = head.split("Content-Length: ").nth(1).unwrap().lines().next().unwrap();
    let mut question = vec![0; length.parse().unwrap()];
    connection.read_exact(&mut question).unwrap();
    let question = String::from_utf8(question).unwrap();
    let players = r#"[{"player_id": "pl1", "provider": "web_broadcast",
        "protocols": [{"protocol_id": "web_broadcast_podcasts"}]}]"#;
    let answer = if question.contains("players/all") { players } else { "null" };
    report.send(question).unwrap();
    let _ = write!(connection, "HTTP/1.0 200 OK\r\n\r\n{answer}");
    let _ = connection.shutdown(std::net::Shutdown::Both);
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < PATIENCE, "waited too long for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for_line(log: &Receiver<String>, expected: &str) {
    let mut seen = Vec::new();
    while !seen.iter().any(|line: &String| line.contains(expected)) {
        match log.recv_timeout(PATIENCE) {
            Ok(line) => seen.push(line),
            Err(_) => panic!("no {expected:?} in {seen:?}"),
        }
    }
}

#[test]
fn a_station_is_asked_for_titles_and_plays() {
    let server = Server::start();
    let (log, lines) = channel();
    let stream = StationStream::start(server.station("jazz"), log);
    let request = server.requests.recv_timeout(PATIENCE).unwrap();
    assert!(request.starts_with("GET /web_broadcast/jazz.mp3 HTTP/1.0\r\n"), "{request}");
    assert!(request.contains("\r\nIcy-MetaData: 1\r\n"), "{request}");
    wait_for_line(&lines, "jazz: now playing Test - Tone");
    wait_for("audio", || stream.buffer().lock().unwrap().next_frame().is_some());
}

#[test]
fn a_lost_connection_comes_back_by_itself() {
    let server = Server::start();
    let (log, lines) = channel();
    let stream = StationStream::start(server.station("jazz"), log);
    wait_for_line(&lines, "connected");
    server.hang_up();
    wait_for_line(&lines, "trying again");
    wait_for_line(&lines, "connected");
    wait_for("audio", || stream.buffer().lock().unwrap().next_frame().is_some());
}

#[test]
fn a_server_that_starts_late_is_found() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let station = parse(&format!("jazz = http://{address}/jazz.mp3")).stations.remove(0);
    let (log, lines) = channel();
    let _stream = StationStream::start(station.into(), log);
    wait_for_line(&lines, "trying again");
    let _server = Server::on(TcpListener::bind(address).unwrap());
    wait_for_line(&lines, "connected");
}

#[test]
fn a_problem_is_logged_once_however_often_it_repeats() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let station = parse(&format!("jazz = http://{address}/jazz.mp3")).stations.remove(0);
    let (log, lines) = channel();
    let _stream = StationStream::start(station.into(), log);
    thread::sleep(Duration::from_millis(3500));
    assert_eq!(lines.try_iter().count(), 1);
}

struct Car {
    player: Player,
    scenes: SceneBoard,
    deck: SharedDeck,
    scene: Scene,
    mixer: Mixer,
    log: Receiver<String>,
}

impl Car {
    fn new(stations: Vec<Station>) -> Self {
        let (scenes, deck) = (SceneBoard::default(), SharedDeck::default());
        let (say, log) = channel();
        let player = Player::new(stations, scenes.clone(), Arc::clone(&deck), say);
        let car = CarRadio { station: Some(0), powered: true, position: [0.0; 3] };
        let scene = Scene { seated: true, tuned: Some(0), car: Some(car), ..Scene::default() };
        Self { player, scenes, deck, scene, mixer: Mixer::new(48000), log }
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
        self.step(volume);
        let deck = self.deck.lock().unwrap();
        let mut out = [[0.0; 2]; 480];
        let mut audio = deck.audio.as_ref().map(|audio| audio.lock().unwrap());
        self.mixer.render(audio.as_deref_mut(), deck.target, &mut out);
        out.iter().flatten().fold(0.0, |peak, sample| peak.max(sample.abs()))
    }

    fn wait_until_heard(&mut self) {
        wait_for("music", || self.hear(Some(1.0)) > AUDIBLE);
    }

    fn wait_until_silent(&mut self, volume: Option<f32>) {
        wait_for("silence", || self.hear(volume) == 0.0);
    }
}

#[test]
fn the_song_is_known_while_its_station_is_on() {
    let server = Server::start();
    let mut car = Car::new(vec![server.station("jazz")]);
    let song = |car: &mut Car| {
        car.step(Some(1.0));
        car.deck.lock().unwrap().song.clone()
    };
    wait_for("the song", || song(&mut car).is_some());
    let (station, playing) = song(&mut car).unwrap();
    assert_eq!((station, &*playing.title, &*playing.artist), (0, "Tone", "Test"));
    server.hang_up();
    wait_for("no song", || song(&mut car).is_none());
}

#[test]
fn music_carries_on_outside_and_stops_out_of_earshot() {
    let server = Server::start();
    let mut car = Car::new(vec![server.station("jazz")]);
    car.wait_until_heard();
    car.get_out(3.0);
    for _ in 0..50 {
        assert!(car.hear(Some(1.0)) > AUDIBLE, "still playing beside the car");
    }
    car.get_out(50.0);
    car.wait_until_silent(Some(1.0));
    assert_eq!(server.requests.try_iter().count(), 1, "one connection all along");
    wait_for("the station to be let go", || {
        car.step(Some(1.0));
        server.listeners() == 0
    });
    car.get_out(3.0);
    car.wait_until_heard();
}

#[test]
fn pausing_the_game_or_turning_the_volume_down_is_silent() {
    let server = Server::start();
    let mut car = Car::new(vec![server.station("jazz")]);
    car.wait_until_heard();
    car.wait_until_silent(None);
    car.wait_until_heard();
    car.wait_until_silent(Some(0.0));
}

#[test]
fn a_game_that_stops_reporting_goes_silent() {
    let server = Server::start();
    let mut car = Car::new(vec![server.station("jazz")]);
    let start = Instant::now();
    car.scenes.post(start, car.scene);
    car.player.step(start, Some(1.0));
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
fn speech_and_cutscenes_turn_the_music_down() {
    let server = Server::start();
    let mut car = Car::new(vec![server.station("jazz")]);
    car.wait_until_heard();
    let normal = car.step(Some(0.8)).left;
    car.scene.speech = true;
    let under_speech = car.step(Some(0.8)).left;
    car.scene.cinematic = true;
    let under_cinematic = car.step(Some(0.8)).left;
    assert!(normal == 0.8 && under_speech < 0.5 * normal && under_cinematic < under_speech);
}

#[test]
fn a_station_near_the_selection_is_ready_when_it_is_reached() {
    let server = Server::start();
    let mut car = Car::new(vec![server.station("jazz"), server.station("rock")]);
    car.scene.nearby[0] = Some(1);
    car.wait_until_heard();
    let request = |name: &str| {
        let requests: Vec<String> = server.requests.try_iter().collect();
        requests.iter().filter(|request| request.contains(name)).count()
    };
    wait_for("both stations", || {
        car.step(Some(1.0));
        server.listeners() == 2
    });
    thread::sleep(Duration::from_millis(500));
    assert_eq!(request("rock"), 1);

    car.scene.tuned = Some(1);
    car.scene.car.as_mut().unwrap().station = Some(1);
    car.scene.nearby[0] = Some(0);
    let start = Instant::now();
    car.wait_until_heard();
    assert!(start.elapsed() < Duration::from_millis(250), "{:?}", start.elapsed());
    assert_eq!(request("rock"), 0, "it was connected already");

    car.scene.nearby[0] = None;
    wait_for("the first station to be let go", || {
        car.step(Some(1.0));
        server.listeners() == 1
    });
}

#[test]
fn playlists_that_share_a_station_do_not_push_each_other_off() {
    let nowhere = || "http://127.0.0.1:1/gta.mp3".parse().unwrap();
    let api = MusicAssistant::new(nowhere(), "token").unwrap();
    let jukebox = Arc::new(Jukebox::new(api.clone(), nowhere()));
    let other_jukebox = Arc::new(Jukebox::new(api, nowhere()));
    let playlist = |name: &str, jukebox| {
        let uri = format!("library://playlist/{name}");
        Station::from_playlist(Playlist { name: name.to_owned(), uri, cover: None }, None, jukebox)
    };
    let stations = vec![
        playlist("one", &jukebox),
        playlist("two", &jukebox),
        playlist("three", &other_jukebox),
    ];
    let mut car = Car::new(stations);
    car.scene.nearby[..2].copy_from_slice(&[Some(1), Some(2)]);
    let mut started = Vec::new();
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1500) {
        car.step(Some(1.0));
        started
            .extend(car.log.try_iter().filter_map(|line| Some(line.split_once(':')?.0.to_owned())));
        thread::sleep(Duration::from_millis(10));
    }
    started.sort();
    assert_eq!(started, ["one", "three"]);
}

#[test]
fn an_episode_plays_from_its_place_and_jumps_when_told() {
    const FIRST: u32 = 1;
    const SECOND: u32 = 2;
    let episode = |track_list, resume| Episode {
        track_list,
        title: format!("Episode {track_list}"),
        uri: format!("pod://{track_list}"),
        length: 600.0,
        resume,
    };
    let episodes = vec![episode(FIRST, 0.0), episode(SECOND, 0.0)];
    let show = Show { key: 9, name: "Show".to_owned(), cover: None, episodes };
    let tape = Arc::new(Tape::new(vec![show]));
    let server = Server::start();
    let address = format!("http://{}", server.address).parse().unwrap();
    let broadcast = format!("http://{}/web_broadcast/podcasts.mp3", server.address);
    let api = MusicAssistant::new(address, "token").unwrap();
    let jukebox = Jukebox::new(api, broadcast.parse().unwrap());
    let mut car = Car::new(vec![Station::podcasts(jukebox, Arc::clone(&tape))]);
    let asked = || -> Vec<String> {
        let requests = server.requests.try_iter();
        requests.filter(|asked| asked.contains("play_media") || asked.contains("seek")).collect()
    };

    tape.play(FIRST, Instant::now());
    car.wait_until_heard();
    wait_for("the position to move on", || {
        car.hear(Some(1.0));
        tape.position() > 0.2
    });
    let started = asked();
    assert!(started[0].contains(r#""media":"pod://1""#), "{started:?}");
    assert!(started[1].contains(r#""position":1"#), "{started:?}");

    tape.go_to(300.0, Instant::now() + Duration::from_secs(5));
    assert_eq!(tape.position(), 300.0);
    wait_for("the sound after the jump", || {
        car.hear(Some(1.0)) > AUDIBLE && tape.position() > 300.0
    });
    let jumped = asked();
    assert!(jumped.len() == 1 && jumped[0].contains(r#""position":300"#), "{jumped:?}");

    tape.play(SECOND, Instant::now());
    assert_eq!(tape.position(), 0.0);
    wait_for("the next episode", || car.hear(Some(1.0)) > AUDIBLE && tape.position() > 0.0);
    assert!(asked()[0].contains(r#""media":"pod://2""#));
}
