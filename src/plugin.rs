// SPDX-License-Identifier: GPL-3.0-or-later
use crate::live_game::LiveGame;
use crate::registry::{NewStation, Outcome, Registry};

const FIRST_KEY: u32 = 0x4d41_5230;
const CHECK_INTERVAL_MS: u32 = 250;

vicehook::plugin!(run);

fn log(text: &str) {
    vicehook::log(&format!("[larp-ma-radio] {text}"));
}

fn run() {
    let mut game = match LiveGame::attach() {
        Ok(game) => game,
        Err(reason) => return log(&format!("{reason}; nothing was changed")),
    };
    let stations = proof_stations();
    log(&format!("game code matches; adding {} silent station(s)", stations.len()));

    let mut registry = Registry::default();
    let mut last_outcome = None;
    let mut last_tuned = None;
    loop {
        let result = {
            let _lock = game.lock_radio();
            registry.ensure(&mut game, &stations)
        };
        match result {
            Ok(outcome) if last_outcome != Some(outcome) => {
                log(&format!("{outcome:?}, {} stations unlocked", game.unlocked_count()));
                last_outcome = Some(outcome);
            }
            Ok(_) => {}
            Err(refusal) => return log(&format!("stopped: {refusal:?}")),
        }
        if last_outcome != Some(Outcome::NotReady) {
            let tuned = game.tuned_station();
            if last_tuned != Some(tuned) {
                log(&format!("tuned to index {} name {:08x}", tuned.0, tuned.1));
                last_tuned = Some(tuned);
            }
        }
        vicehook::wait(CHECK_INTERVAL_MS);
    }
}

fn proof_stations() -> Vec<NewStation> {
    let count = std::env::var("LARP_MA_RADIO_PROOF").ok().and_then(|v| v.trim().parse().ok());
    (1..=count.unwrap_or(1u32).clamp(1, 4)).map(|n| NewStation { key: FIRST_KEY + n }).collect()
}
