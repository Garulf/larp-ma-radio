// SPDX-License-Identifier: GPL-3.0-or-later
use crate::live_game::{LiveGame, Settings};
use crate::now_playing::NowPlaying;
use crate::{podcast_calls, podcast_list, wheel_look};
use larp_ma_radio::artwork;
use larp_ma_radio::config::{self, MAX_STATIONS, StationList, TOKEN_FILE};
use larp_ma_radio::music_assistant::Server;
use larp_ma_radio::output;
use larp_ma_radio::player::{Player, SceneBoard, SharedDeck};
use larp_ma_radio::podcasts;
use larp_ma_radio::registry::{NewStation, Outcome, Registry};
use larp_ma_radio::station::{Station, playlist_stations, podcast_station};
use larp_ma_radio::tiles::{Tile, Wheel};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleFileNameW,
    GetModuleHandleExW,
};

const STATION_LIST: &str = "larp-ma-radio.txt";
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
    let Lineup { mut stations, podcasts } = match read_lineup(&folder) {
        Ok(lineup) if !lineup.stations.is_empty() || lineup.podcasts.is_some() => lineup,
        Ok(_) => return log(&format!("{STATION_LIST} has no usable station; nothing was changed")),
        Err(problem) => return log(&format!("{problem}; nothing was changed")),
    };
    let mut game = match LiveGame::attach() {
        Ok(game) => game,
        Err(reason) => return log(&format!("{reason}; nothing was changed")),
    };
    log(&format!("game code matches; adding {} station(s)", stations.len()));

    let scenes = SceneBoard::default();
    let keys: Vec<NewStation> =
        (FIRST_KEY..).take(stations.len()).map(|key| NewStation { key }).collect();
    let tiles = wheel_look::prepare(&folder, &stations, &keys);
    let tape = podcasts.as_ref().and_then(Station::tape).cloned();
    let entries = tape.as_ref().map(|tape| wheel_look::prepare_podcasts(&folder, tape.shows()));
    stations.extend(podcasts);
    let deck = SharedDeck::default();
    let (say, messages) = channel();
    start_playback(
        stations,
        scenes.clone(),
        SharedDeck::clone(&deck),
        game.settings(),
        Sender::clone(&say),
    );
    let mut now_playing = NowPlaying::attach(module);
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
                podcast_calls::end_the_games_episode();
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

/// Starts the threads that stream, mix and play. What they have to say goes to `log`, because only
/// the script may write to the log itself.
fn start_playback(
    stations: Vec<Station>,
    scenes: SceneBoard,
    deck: SharedDeck,
    settings: Settings,
    log: Sender<String>,
) {
    let player = Player::new(stations, scenes, SharedDeck::clone(&deck), Sender::clone(&log));
    std::thread::spawn(move || follow_game(player, settings));
    std::thread::spawn(move || output::run(deck, log));
}

fn follow_game(mut player: Player, settings: Settings) {
    loop {
        player.step(Instant::now(), settings.radio_volume());
        std::thread::sleep(PLAYER_INTERVAL);
    }
}

struct Lineup {
    /// Those in the player's list, and then the playlists.
    stations: Vec<Station>,
    /// What plays them, which is not on the wheel.
    podcasts: Option<Station>,
}

fn read_lineup(folder: &Path) -> Result<Lineup, String> {
    let mut list = read_station_list(folder)?;
    let mut stations: Vec<Station> = list.stations.drain(..).map(Into::into).collect();
    let mut podcasts = None;
    match find_server(folder, &mut list) {
        Ok(Some(server)) => {
            let covers = artwork::SLOTS.len().saturating_sub(stations.len());
            let answers = ask(server, list, covers);
            stations.extend(answers.playlists.into_iter().flatten());
            podcasts = answers.podcasts;
        }
        Ok(None) => {}
        Err(problem) => log(&format!("no playlists or podcasts: {problem}")),
    }
    if stations.len() > MAX_STATIONS {
        log(&format!("only the first {MAX_STATIONS} stations and playlists are used"));
        stations.truncate(MAX_STATIONS);
    }
    Ok(Lineup { stations, podcasts })
}

/// Music Assistant, if the list says to use it.
fn find_server(folder: &Path, list: &mut StationList) -> Result<Option<Server>, String> {
    let wanted = !list.playlists.is_empty() || list.podcasts.is_some();
    let address = match (list.server.take(), wanted) {
        (Some(address), true) => address,
        (None, false) => return Ok(None),
        _ => return Err(format!("{STATION_LIST} needs @server and also @playlists or @podcasts")),
    };
    let token = std::fs::read_to_string(folder.join(TOKEN_FILE))
        .map_err(|error| format!("{TOKEN_FILE}: {error}"))?;
    Ok(Some(Server::new(address, &token)?))
}

struct Answers {
    playlists: Option<Vec<Station>>,
    podcasts: Option<Station>,
}

/// Asks for both at once, and waits so long that the game still starts in good time.
fn ask(server: Server, list: StationList, covers: usize) -> Answers {
    let deadline = Instant::now() + PATIENCE_FOR_SERVER;
    let StationList { playlists, podcasts, .. } = list;
    let podcasts = podcasts.map(|broadcast| {
        let server = server.clone();
        in_background(move || podcast_station(server, broadcast))
    });
    let playlists = (!playlists.is_empty())
        .then(|| in_background(move || playlist_stations(&server, &playlists, covers)));
    Answers {
        playlists: playlists.and_then(|answer| wait_for("playlists", answer, deadline)),
        podcasts: podcasts.and_then(|answer| wait_for("podcasts", answer, deadline)),
    }
}

type Answer<T> = Result<T, String>;

fn in_background<T: Send + 'static>(
    work: impl FnOnce() -> Answer<T> + Send + 'static,
) -> Receiver<Answer<T>> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || sender.send(work()));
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

fn read_station_list(folder: &Path) -> Result<StationList, String> {
    let path = folder.join(STATION_LIST);
    let text = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let list = config::parse(&String::from_utf8_lossy(&text));
    list.problems.iter().for_each(|problem| log(&format!("{STATION_LIST} {problem}")));
    Ok(list)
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
            STATION_LIST.as_ptr().cast(),
            &mut module,
        );
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize
    };
    let known = !module.is_null() && (1..path.len()).contains(&length);
    let file = known.then(|| PathBuf::from(OsString::from_wide(&path[..length])))?;
    Some((module, file.parent()?.to_owned()))
}
