// SPDX-License-Identifier: GPL-3.0-or-later
use crate::live_game::{LiveGame, Settings};
use larp_ma_radio::config::{self, StationConfig};
use larp_ma_radio::output;
use larp_ma_radio::player::{Player, SceneBoard, SharedDeck};
use larp_ma_radio::registry::{NewStation, Outcome, Registry};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleFileNameW,
    GetModuleHandleExW,
};

const STATION_LIST: &str = "larp-ma-radio.txt";
const FIRST_KEY: u32 = 0x4d41_5231;
const LOOK_INTERVAL_MS: u32 = 50;
const LOOKS_PER_TABLE_CHECK: u32 = 5;
const PLAYER_INTERVAL: Duration = Duration::from_millis(50);

vicehook::plugin!(run);

fn log(text: &str) {
    vicehook::log(&format!("[larp-ma-radio] {text}"));
}

fn run() {
    let stations = match read_station_list() {
        Ok(stations) if !stations.is_empty() => stations,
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
    let messages = start_playback(stations, scenes.clone(), game.settings());
    let mut watcher = TableWatcher::default();
    for look in 0u32.. {
        messages.try_iter().for_each(|message| log(&message));
        if look % LOOKS_PER_TABLE_CHECK == 0
            && let Err(refusal) = watcher.check(&mut game, &keys)
        {
            return log(&format!("stopped: {refusal}"));
        }
        if watcher.ready() {
            let station_of = |key| keys.iter().position(|station| station.key == key);
            if let Some(scene) = game.look(station_of) {
                scenes.post(Instant::now(), scene);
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
}

impl TableWatcher {
    fn check(&mut self, game: &mut LiveGame, stations: &[NewStation]) -> Result<(), String> {
        let result = {
            let _lock = game.lock_radio();
            self.registry.ensure(game, stations)
        };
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

/// Starts the threads that stream, mix and play. What they have to say comes back as messages,
/// because only the script may write to the log.
fn start_playback(
    stations: Vec<StationConfig>,
    scenes: SceneBoard,
    settings: Settings,
) -> Receiver<String> {
    let (log, messages) = channel();
    let deck = SharedDeck::default();
    let player = Player::new(stations, scenes, SharedDeck::clone(&deck), Sender::clone(&log));
    std::thread::spawn(move || follow_game(player, settings));
    std::thread::spawn(move || output::run(deck, log));
    messages
}

fn follow_game(mut player: Player, settings: Settings) {
    loop {
        player.step(Instant::now(), settings.radio_volume());
        std::thread::sleep(PLAYER_INTERVAL);
    }
}

fn read_station_list() -> Result<Vec<StationConfig>, String> {
    let path = module_path().ok_or("the mod's folder is unknown")?.with_file_name(STATION_LIST);
    let text = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let list = config::parse(&String::from_utf8_lossy(&text));
    list.problems.iter().for_each(|problem| log(&format!("{STATION_LIST} {problem}")));
    Ok(list.stations)
}

/// Where this module is. It also stays loaded from here on, because its threads would crash the game
/// if ViceHook's reload key unloaded it.
fn module_path() -> Option<PathBuf> {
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
    known.then(|| OsString::from_wide(&path[..length]).into())
}
