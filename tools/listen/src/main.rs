// SPDX-License-Identifier: GPL-3.0-or-later
//! `listen <settings> <token file> <key file> [step]...` is a speaker of Music Assistant that nobody
//! hears. Each step is what the radio is tuned to, and it says when sound comes and how loud:
//! `off`, the start of a playlist's name, `episode` for the newest of the first podcast,
//! `to=<seconds>` for a jump in it, or `stay=<seconds>` to keep listening and tell the loudness of
//! every second.

use larp_ma_radio::config;
use larp_ma_radio::jukebox::Jukebox;
use larp_ma_radio::mix::Mixer;
use larp_ma_radio::music_assistant::Server;
use larp_ma_radio::player::{Player, SceneBoard, SharedDeck};
use larp_ma_radio::reception::Reception;
use larp_ma_radio::scene::{CarRadio, Scene};
use larp_ma_radio::speaker::Speaker;
use larp_ma_radio::station::{Station, playlist_stations};
use larp_ma_radio::tape::Tape;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const RATE: u32 = 48000;
const BLOCK: usize = 480;
const FULL: f32 = i16::MAX as f32;
const NAME: &str = "GTA VI";
const AUDIBLE: f32 = 0.002;
const MOST_WAIT: Duration = Duration::from_secs(40);
const LISTENING: Duration = Duration::from_secs(4);

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [settings, token, key_file, steps @ ..] = &arguments[..] else {
        panic!("usage: listen <settings> <token file> <key file> [step]...");
    };
    let settings = std::fs::read_to_string(settings).expect("the settings");
    let settings = config::parse(&settings);
    let address = settings.server.expect("the server's address");
    let token = std::fs::read_to_string(token).expect("the token file");
    let server = Server::new(address.clone(), &token).expect("the token");
    let reception = Reception::default();
    let (say, messages) = channel();
    let speaker = Speaker { server: address, name: NAME.to_owned(), key_file: key_file.into() };
    std::thread::spawn({
        let (reception, say) = (reception.clone(), say.clone());
        move || speaker.run(reception, say)
    });
    let tape = Arc::new(Tape::new(server.podcasts().expect("the podcasts")));
    let mut stations = playlist_stations(&server, &settings.playlists).expect("the playlists");
    let names: Vec<String> = stations.iter().map(|station| station.name.clone()).collect();
    println!("stations {names:?}, podcasts {}", tape.shows().len());
    let podcasts = stations.len();
    stations.push(Station::podcasts(Arc::clone(&tape)));
    let (scenes, deck) = (SceneBoard::default(), SharedDeck::default());
    let jukebox = Jukebox::start(server, reception.clone(), say);
    let board = Arc::clone(&deck);
    let mut player =
        Player::new(stations, NAME.to_owned(), jukebox, reception.clone(), scenes.clone(), board);
    let mut mixer = Mixer::new(RATE);
    let mut heard = Instant::now();
    let mut tuned = None;

    for step in steps {
        let stay = step.strip_prefix("stay=").map(|text| text.parse().expect("seconds"));
        let listening = stay.map_or(LISTENING, Duration::from_secs);
        let station = match step.as_str() {
            _ if stay.is_some() => tuned,
            "off" => None,
            "episode" => {
                let episode = tape.shows()[0].episodes[0].track_list;
                tape.play(episode, Instant::now()).then_some(podcasts)
            }
            jump if jump.starts_with("to=") => {
                let seconds = jump[3..].parse().expect("a number of seconds");
                tape.go_to(seconds, Instant::now() + Duration::from_secs(5));
                Some(podcasts)
            }
            name => Some(names.iter().position(|known| known.starts_with(name)).expect("a name")),
        };
        tuned = station;
        println!("--- {step}");
        let start = Instant::now();
        let mut first = None;
        let (mut energy, mut count) = (0.0, 0);
        let mut lines = None;
        while first.map_or(start.elapsed() < MOST_WAIT, |at: Instant| at.elapsed() < listening) {
            let car = CarRadio { station, powered: true, position: [0.0; 3] };
            let scene = Scene { seated: true, tuned: station, car: Some(car), ..Scene::default() };
            scenes.post(Instant::now(), scene);
            player.step(Instant::now(), false);
            let (level, loudness, song) = {
                let deck = deck.lock().unwrap();
                (deck.on_air.map_or(0.0, |_| deck.level), deck.loudness, deck.song.clone())
            };
            let mut samples = [0; 2 * BLOCK];
            mixer.fill(heard, &mut reception.audio(), level, loudness, &mut samples);
            let out = samples.as_chunks::<2>().0.iter().map(|[left, _]| f32::from(*left) / FULL);
            let is_on = song.as_ref().is_some_and(|(_, song)| song.title != "Tuning in");
            if station.is_some()
                && is_on
                && start.elapsed() > Duration::from_millis(500)
                && out.clone().any(|sample| sample.abs() > AUDIBLE)
            {
                first = first.or_else(|| {
                    println!("{:6.2} s: sound", start.elapsed().as_secs_f32());
                    Some(Instant::now())
                });
            }
            if first.is_some() {
                energy += out.map(|sample| sample * sample).sum::<f32>();
                count += BLOCK;
            }
            if stay.is_some() && count >= RATE as usize {
                println!(
                    "{:6.2} s: {:.1} dB",
                    start.elapsed().as_secs_f32(),
                    decibels(energy, count)
                );
                (energy, count) = (0.0, 0);
            }
            if song != lines {
                let shown =
                    song.as_ref().map(|(_, song)| format!("{} / {}", song.title, song.artist));
                println!("{:6.2} s: {}", start.elapsed().as_secs_f32(), shown.unwrap_or_default());
                lines = song;
            }
            messages.try_iter().for_each(|text| println!("       {text}"));
            if station.is_none() && start.elapsed() > Duration::from_secs(7) {
                break;
            }
            heard += Duration::from_secs(1) * BLOCK as u32 / RATE;
            std::thread::sleep(heard.saturating_duration_since(Instant::now()));
        }
        let level = decibels(energy, count);
        println!("       level {level:.1} dB, episode at {:.1} s", tape.position());
    }
}

fn decibels(energy: f32, count: usize) -> f32 {
    10.0 * (energy / count.max(1) as f32 + 1e-12).log10()
}
