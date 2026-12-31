// SPDX-License-Identifier: GPL-3.0-or-later
use crate::live_game::{LiveGame, Settings};
use crate::now_playing::NowPlaying;
use crate::podcast_calls::CarrierKeeper;
use crate::{carrier, pictures, podcast_calls, podcast_list, wheel_look, wheel_slots};
use larp_ma_radio::artwork::{self, Picture};
use larp_ma_radio::config::{self, Config, KEY_FILE, TOKEN_FILE};
use larp_ma_radio::jukebox::Jukebox;
use larp_ma_radio::music_assistant::Server;
use larp_ma_radio::player::{Player, SceneBoard, SharedDeck};
use larp_ma_radio::podcasts;
use larp_ma_radio::reception::Reception;
use larp_ma_radio::registry::{self, NewStation, Outcome, Registry};
use larp_ma_radio::speaker::Speaker;
use larp_ma_radio::station::{Station, left_out, playlist_stations};
use larp_ma_radio::tape::Tape;
use larp_ma_radio::tiles::{Tile, Wheel};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleFileNameW,
    GetModuleHandleExW,
};

const CONFIG: &str = "larp-ma-radio.txt";
const FIRST_KEY: u32 = 0x4d41_5231;
const LOOK_INTERVAL_MS: u32 = 50;
const LOOKS_PER_TABLE_CHECK: u32 = 5;
const PLAYER_INTERVAL: Duration = Duration::from_millis(50);
/// The names and pictures must be in place before the game loads its own.
const PATIENCE_FOR_SERVER: Duration = Duration::from_secs(8);

vicehook::plugin!(run);

pub fn log(text: &str) {
    vicehook::log(&format!("[larp-ma-radio] {text}"));
}

fn run() {
    let Some((module, folder)) = own_module() else {
        return log("the mod's folder is unknown; nothing was changed");
    };
    let (server, speaker, playlists) = match find_server(&folder) {
        Ok(found) => found,
        Err(problem) => return log(&format!("{problem}; nothing was changed")),
    };
    let mut game = match LiveGame::attach() {
        Ok(game) => game,
        Err(reason) => return log(&format!("{reason}; nothing was changed")),
    };
    let (reception, deck, (say, messages)) =
        (Reception::default(), SharedDeck::default(), channel());
    let name = speaker.name.clone();
    std::thread::spawn({
        let (reception, say) = (reception.clone(), Sender::clone(&say));
        move || speaker.run(reception, say)
    });
    let (mut stations, mut shows) = read_lineup(&server, playlists);
    log(&format!("game code matches; adding {} station(s)", stations.len()));

    let scenes = SceneBoard::default();
    let keys: Vec<NewStation> =
        (FIRST_KEY..).take(stations.len()).map(|key| NewStation { key }).collect();
    let station_art =
        stations.iter_mut().map(|s| Picture { name: s.name.clone(), cover: s.cover.take() });
    let show_art =
        shows.iter_mut().flatten().map(|s| Picture { name: s.name.clone(), cover: s.cover.take() });
    let inputs = station_art.chain(show_art).collect();
    let mut prepared = artwork::lineup(&folder, inputs, || vicehook::wait(0)).into_iter();
    let mut tiles = wheel_look::prepare(&stations, &keys, &mut prepared);
    let tape = shows.map(|shows| Arc::new(Tape::new(shows)));
    let entries =
        tape.as_ref().map(|tape| wheel_look::prepare_podcasts(tape.shows(), &mut prepared));
    if !pictures::attach(module) {
        log("the stations have no pictures: the game's code differs");
        tiles.clear();
    }
    if !wheel_slots::attach(module) {
        log("the wheel shows wrong pictures if there are many stations: the game's code differs");
    }
    stations.extend(tape.clone().map(Station::podcasts));
    let jukebox = Jukebox::start(server, reception.clone(), Sender::clone(&say));
    if !carrier::attach(module, SharedDeck::clone(&deck), reception.clone()) {
        return log("the game's sound code differs; no stations were added");
    }
    let board = SharedDeck::clone(&deck);
    let player = Player::new(stations, name, jukebox, reception, scenes.clone(), board);
    let settings = game.settings();
    std::thread::spawn(move || follow_game(player, settings));
    let mut now_playing = NowPlaying::attach(module, FIRST_KEY..FIRST_KEY + keys.len() as u32);
    if now_playing.is_none() {
        log("song titles can't be shown: the game's code differs");
    }
    if let Some((tape, entries)) = tape.clone().zip(entries) {
        log(&format!("adding {} podcast(s)", entries.len()));
        let ready =
            podcast_calls::attach(module, tape) && podcast_list::attach(module, entries, say);
        if !ready {
            log("podcasts can't be shown: the game's code differs");
        }
    }
    let mut watcher = TableWatcher { tiles, ..TableWatcher::default() };
    let mut podcasts_carrier = CarrierKeeper::default();
    for look in 0u32.. {
        messages.try_iter().for_each(|message| log(&message));
        if look % LOOKS_PER_TABLE_CHECK == 0
            && let Err(refusal) = watcher.check(&mut game, &keys)
        {
            return log(&format!("stopped: {refusal}"));
        }
        if watcher.ready() {
            let episode_is_on = tape.as_ref().is_some_and(|tape| tape.on().is_some());
            if episode_is_on {
                podcasts_carrier.keep_on(Instant::now());
            }
            let station_of = |key| match key {
                podcasts::STATION => episode_is_on.then_some(keys.len()),
                _ => keys.iter().position(|station| station.key == key),
            };
            if let Some(scene) = game.look(station_of, keys.len()) {
                scenes.post(Instant::now(), scene);
                let playing = deck.lock().unwrap().song.clone();
                if let Some(now_playing) = &mut now_playing {
                    match playing {
                        Some((station, song)) => now_playing.show(game.listening_to(station), song),
                        None => now_playing.show_nothing(),
                    }
                }
            }
        }
        vicehook::wait(LOOK_INTERVAL_MS);
    }
}

/// Keeps our stations in the game's table, which loading a save rebuilds.
#[derive(Default)]
struct TableWatcher {
    registry: Registry,
    podcasts: Option<u64>,
    last_outcome: Option<Outcome>,
    wheel: Wheel,
    /// What to put on the wheel's list, until the game refuses it.
    tiles: Vec<Tile>,
}

impl TableWatcher {
    fn check(&mut self, game: &mut LiveGame, stations: &[NewStation]) -> Result<(), String> {
        let (result, shown) = {
            let _lock = game.lock_radio();
            (self.registry.ensure(game, stations), self.wheel.ensure(game, &self.tiles))
        };
        match shown {
            Ok(true) => log(&format!("{} picture(s) on the wheel", self.tiles.len())),
            Ok(false) => {}
            Err(refusal) => {
                log(&format!("no pictures on the wheel: {refusal:?}"));
                self.tiles.clear();
            }
        }
        let outcome = result.map_err(|refusal| format!("{refusal:?}"))?;
        self.podcasts = registry::find_again(game, podcasts::STATION, self.podcasts);
        carrier::stations_are(self.registry.stations(), self.podcasts);
        if self.last_outcome != Some(outcome) {
            log(&format!("{outcome:?}, {} stations unlocked", game.unlocked_count()));
            self.last_outcome = Some(outcome);
        }
        Ok(())
    }

    fn ready(&self) -> bool {
        self.last_outcome.is_some_and(|outcome| outcome != Outcome::NotReady)
    }
}

fn follow_game(mut player: Player, settings: Settings) {
    loop {
        player.step(Instant::now(), settings.is_paused());
        std::thread::sleep(PLAYER_INTERVAL);
    }
}

/// Music Assistant, the speaker the game is to be and the chosen playlists, as the player's files
/// say.
fn find_server(folder: &Path) -> Result<(Server, Speaker, Vec<String>), String> {
    let Config { server, speaker, playlists, problems } =
        config::parse(&read_text(folder, CONFIG)?);
    problems.iter().for_each(|problem| log(&format!("{CONFIG} {problem}")));
    let address = server.ok_or_else(|| format!("{CONFIG} needs @server"))?;
    let server = Server::new(address.clone(), &read_text(folder, TOKEN_FILE)?)?;
    let key_file = folder.join(KEY_FILE);
    Ok((server, Speaker { server: address, name: speaker, key_file }, playlists))
}

fn read_text(folder: &Path, file: &str) -> Result<String, String> {
    let text = std::fs::read(folder.join(file)).map_err(|error| format!("{file}: {error}"))?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// The stations of the wheel, and the podcasts. Asks for both at once, and waits so long that the
/// game still starts in good time.
fn read_lineup(
    server: &Server,
    chosen: Vec<String>,
) -> (Vec<Station>, Option<Vec<podcasts::Show>>) {
    let deadline = Instant::now() + PATIENCE_FOR_SERVER;
    let playlists = in_background(server.clone(), {
        let chosen = chosen.clone();
        move |server| playlist_stations(server, &chosen)
    });
    let podcasts = in_background(server.clone(), Server::podcasts);
    let stations = wait_for("playlists", playlists, deadline);
    for uri in stations.iter().flat_map(|stations| left_out(&chosen, stations)) {
        log(&format!(
            "{uri} is no station: Music Assistant does not have it, or there are too many"
        ));
    }
    let shows = wait_for("podcasts", podcasts, deadline).filter(|shows| !shows.is_empty());
    (stations.unwrap_or_default(), shows)
}

type Answer<T> = Result<T, String>;

fn in_background<T: Send + 'static>(
    server: Server,
    ask: impl FnOnce(&Server) -> Answer<T> + Send + 'static,
) -> Receiver<Answer<T>> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || sender.send(ask(&server)));
    receiver
}

fn wait_for<T>(what: &str, answer: Receiver<Answer<T>>, deadline: Instant) -> Option<T> {
    let problem = loop {
        match answer.try_recv() {
            Ok(Ok(result)) => return Some(result),
            Ok(Err(problem)) => break problem,
            Err(_) if Instant::now() < deadline => vicehook::wait(LOOK_INTERVAL_MS),
            Err(_) => break "Music Assistant takes too long to answer".to_owned(),
        }
    };
    log(&format!("no {what}: {problem}"));
    None
}

/// This module and the folder it is in. It also stays loaded from here on, because its threads would
/// crash the game if ViceHook's reload key unloaded it.
fn own_module() -> Option<(HMODULE, PathBuf)> {
    let mut module = std::ptr::null_mut();
    let mut path = [0; 1024];
    // SAFETY: the address is inside this module, and the buffer's length is passed with it.
    let length = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
            CONFIG.as_ptr().cast(),
            &mut module,
        );
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize
    };
    let known = !module.is_null() && (1..path.len()).contains(&length);
    let file = known.then(|| PathBuf::from(OsString::from_wide(&path[..length])))?;
    Some((module, file.parent()?.to_owned()))
}
