// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs the commands in the file that `LARP_PROOF_COMMANDS` names, one a line, and empties it:
//! `car` puts the player in a new one, `seat` back in it at once, `keep` leaves its engine running,
//! `leave` and `enter` walk, `away <metres>` stands behind it, `safe` makes the player unhurt by
//! traffic, `where` logs the place and station, `tiles` lists the wheel's names and pictures,
//! `radios <metres>` lists everything near that has a radio, `spawn <model>` puts an object before
//! the player, `request <key>` and `own <key>` ask for a station on the nearest radio and on the
//! player's own, `off <metres>` stands so far from the last `spawn`, and `listen` and `asked` show whose radio the game's scripts look at.
//! `stations` lists the station table, `pace` shows whether the game is slowed down,
//! `peek <address> <bytes>` shows memory, where an address may start with `manager+`, and
//! `find <"text" or hex digits>` searches it,
//! and `seek <from> <to>` before those only that part of it. `texts` notes the game texts asked for in the next
//! seconds and by which code, and `reload` loads the plugins again.
//! `alloc` makes room for new data, `poke <address> <hex groups of 8>` writes it and
//! `label <hash> <text>` gives a label its text. `watch <address> <w or rw>` notes which code
//! touches it in the next seconds and `calls <place>` lists the calls to a function.
//! `natives` writes down what the interpreted scripts ask of the game in the next seconds.
//! `changed <model> <address> <values>` writes a field of a menu's data and tells the menu, once for
//! each value, a frame apart, and `part <address>` only tells it, of an object among that data.
//! `append <address>` adds an entry to the page of podcasts each time it is shown.
//! `times` shows how long each plugin takes per frame, on average and lately at most.
//! `decoders` lists the sound decoders in use and `tone <address>` puts a tone into one of them.
//! `around <what> <methods>` looks for something in the script's memory before and after them.
#![cfg(windows)]

use vicehook::natives::{AUDIO, ENTITY, MISC, PATHFIND, PED, PLAYER, TASK, VEHICLE};
use vicehook::{Entity, Vector3, spawn_vehicle, sys, wait};

const DRIVER_SEAT: i32 = -1;
const WALK_IN: i32 = 1;
const TASK_LIMIT_MS: i32 = 20_000;
const RUN_SPEED: f32 = 2.0;

const RADIO_MANAGER_POINTER: u64 = 0xab5_cdf8;
const TILE_LIST: u64 = 0x08;
const TILE_COUNT: u64 = 0x10;
const STATIONS: u64 = 0x40;
const STATION_TOTAL: u64 = 0x840;
const UNLOCKED: u64 = 0x964;
const STATION_DESCRIPTOR: u64 = 0x360;

mod calls;
mod decoders;
mod memory;
mod menus;
mod natives;
mod radios;
mod shows;
mod texts;
mod watch;

vicehook::plugin!(run);

fn log(text: &str) {
    vicehook::log(&format!("[proof-driver] {text}"));
}

fn run() {
    let Some(path) = std::env::var_os("LARP_PROOF_COMMANDS") else { return };
    log("ready");
    let mut car = Entity::default();
    loop {
        let commands = std::fs::read_to_string(&path).unwrap_or_default();
        if !commands.trim().is_empty() {
            let _ = std::fs::write(&path, "");
        }
        for command in commands.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let player = PLAYER::PLAYER_PED_ID();
            match command {
                "car" => match spawn_on_road(player) {
                    Some(spawned) => {
                        car = spawned;
                        PED::SET_PED_INTO_VEHICLE(player, car, DRIVER_SEAT);
                        VEHICLE::SET_VEHICLE_ENGINE_ON(car, true, true, false);
                        log("in a car");
                    }
                    None => log("no car: the game refused it"),
                },
                "keep" => VEHICLE::SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED(car, true),
                "seat" => PED::SET_PED_INTO_VEHICLE(player, car, DRIVER_SEAT),
                "safe" => ENTITY::SET_ENTITY_INVINCIBLE(player, true),
                "leave" => TASK::TASK_LEAVE_VEHICLE(player, car, 0, Entity::default(), 0, 0),
                "enter" => TASK::TASK_ENTER_VEHICLE(
                    player,
                    car,
                    TASK_LIMIT_MS,
                    DRIVER_SEAT,
                    RUN_SPEED,
                    WALK_IN,
                ),
                "where" => {
                    let at = ENTITY::GET_ENTITY_COORDS(player, true);
                    let (x, y, z) = (at.x, at.y, at.z);
                    let seated = PED::IS_PED_SITTING_IN_ANY_VEHICLE(player);
                    let station = AUDIO::GET_PLAYER_RADIO_STATION_INDEX();
                    log(&format!("at {x:.0} {y:.0} {z:.0}, seated {seated}, station {station}"));
                }
                "tiles" => log_tiles().unwrap_or_else(|| log("the tile list is unreadable")),
                "stations" => log_stations().unwrap_or_else(|| log("the stations are unreadable")),
                "pace" => log_pace(),
                "natives" => natives::list(""),
                change if change.starts_with("changed ") => {
                    let done = menus::change(change[8..].trim()).is_some();
                    log(&format!("menu changed: {done}"));
                }
                of if of.starts_with("natives ") => natives::list(of[8..].trim()),
                part if part.starts_with("part ") => {
                    let done = menus::change_part(part[5..].trim()).is_some();
                    log(&format!("part changed: {done}"));
                }
                "times" => log_times(),
                "decoders" => decoders::list(),
                tone if tone.starts_with("tone ") => decoders::tone(tone[5..].trim()),
                "texts" => texts::note(),
                // SAFETY: a plain request to ViceHook, which reloads once the scripts have paused.
                "reload" => unsafe { sys::requestPluginReload() },
                watch if watch.starts_with("watch ") => watch::watch(watch[6..].trim()),
                calls if calls.starts_with("calls ") => calls::list(calls[6..].trim()),
                around if around.starts_with("around ") => calls::seek_around(around[7..].trim()),
                append if append.starts_with("append ") => shows::set_extra(append[7..].trim()),
                "alloc" => log(&format!("allocated {:#x}", memory::allocate())),
                poke if poke.starts_with("poke ") => {
                    let done = memory::poke(poke[5..].trim()).is_some();
                    log(&format!("poked: {done}"));
                }
                label if label.starts_with("label ") => {
                    let done = texts::set(label[6..].trim()).is_some();
                    log(&format!("label set: {done}"));
                }
                find if find.starts_with("find ") => memory::find(find[5..].trim(), 0..usize::MAX),
                seek if seek.starts_with("seek ") => {
                    let mut parts = seek[5..].splitn(3, ' ');
                    let mut bound = || usize::from_str_radix(parts.next()?, 16).ok();
                    match (bound(), bound(), parts.next()) {
                        (Some(from), Some(to), Some(what)) => memory::find(what, from..to),
                        _ => log("seek what?"),
                    }
                }
                peek if peek.starts_with("peek ") => {
                    peek_at(peek[5..].trim()).unwrap_or_else(|| log("unreadable"));
                }
                "listen" => radios::listen(),
                "asked" => radios::log_asked(),
                near if near.starts_with("radios ") => {
                    radios::log_radios(near[7..].trim().parse().unwrap_or(40.0));
                }
                key if key.starts_with("request ") => radios::request(key[8..].trim(), false),
                key if key.starts_with("own ") => radios::request(key[4..].trim(), true),
                model if model.starts_with("spawn ") => radios::spawn(model[6..].trim()),
                ahead if ahead.starts_with("ahead ") => {
                    radios::set_ahead(ahead[6..].trim().parse().unwrap_or(2.0));
                }
                off if off.starts_with("off ") => {
                    radios::stand_off(off[4..].trim().parse().unwrap_or(2.0));
                }
                away if away.starts_with("away ") => {
                    let metres: f32 = away[5..].trim().parse().unwrap_or(5.0);
                    let behind = Vector3::new(0.0, -metres, 0.5);
                    let place = ENTITY::GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS(car, behind);
                    ENTITY::SET_ENTITY_COORDS(player, place, false, false, false, false, 0.0);
                    log(&format!("{metres} m behind the car"));
                }
                other => log(&format!("unknown command {other}")),
            }
        }
        wait(200);
    }
}

fn read<const N: usize>(address: u64) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    // SAFETY: ViceHook checks the source range, and `bytes` holds N bytes.
    let ok = unsafe { sys::memRead(address as *const _, bytes.as_mut_ptr().cast(), N) };
    (ok != 0).then_some(bytes)
}

/// Shows whether the game is slowed down, as it is while a wheel is open.
fn log_pace() {
    let (timer, clock) = (MISC::GET_GAME_TIMER(), std::time::Instant::now());
    wait(500);
    let passed = MISC::GET_GAME_TIMER() - timer;
    log(&format!("game time {passed} ms in {} ms", clock.elapsed().as_millis()));
}

fn manager() -> Option<u64> {
    // SAFETY: a plain query of ViceHook.
    let base = unsafe { sys::getGameBase() } as u64;
    Some(u64::from_le_bytes(read(base + RADIO_MANAGER_POINTER)?)).filter(|manager| *manager != 0)
}

fn log_stations() -> Option<()> {
    let manager = manager()?;
    let total = u32::from_le_bytes(read(manager + STATION_TOTAL)?);
    let unlocked = u32::from_le_bytes(read(manager + UNLOCKED)?);
    log(&format!("manager {manager:#x}: {total} stations, {unlocked} unlocked"));
    for index in 0..u64::from(total) {
        let station = u64::from_le_bytes(read(manager + STATIONS + 8 * index)?);
        let descriptor = u64::from_le_bytes(read(station + STATION_DESCRIPTOR)?);
        let bytes: [u8; 80] = read(descriptor)?;
        log(&format!("station {index} {station:#x} descriptor {descriptor:#x}: {}", hex(&bytes)));
    }
    Some(())
}

fn peek_at(request: &str) -> Option<()> {
    let (place, length) = request.split_once(' ')?;
    let number = |text: &str| u64::from_str_radix(text.trim_start_matches("0x"), 16).ok();
    let address = match place.strip_prefix("manager+") {
        Some(offset) => manager()? + number(offset)?,
        None => number(place)?,
    };
    for at in (0..number(length.trim())?).step_by(32) {
        log(&format!("{:#x}: {}", address + at, hex(&read::<32>(address + at)?)));
    }
    Some(())
}

fn log_times() {
    // SAFETY: plain queries of ViceHook, and the maximum goes into a local.
    let times = (0..unsafe { sys::getPluginCount() }).map(|index| unsafe {
        let mut most = 0.0;
        let average = sys::getPluginTime(index, &mut most);
        format!("plugin {index}: {average:.2} ms, at most {most:.2} ms")
    });
    log(&times.collect::<Vec<_>>().join("; "));
}

/// The bytes in groups of four, each group as the number the game would read there.
fn hex(bytes: &[u8]) -> String {
    let words = bytes.as_chunks().0.iter().map(|word| format!("{:08x}", u32::from_le_bytes(*word)));
    words.collect::<Vec<_>>().join(" ")
}

fn log_tiles() -> Option<()> {
    // SAFETY: a plain query of ViceHook.
    let base = unsafe { sys::getGameBase() } as u64;
    let manager = u64::from_le_bytes(read(base + RADIO_MANAGER_POINTER)?);
    let list = u64::from_le_bytes(read(manager + TILE_LIST)?);
    let [count, room]: [u16; 2] = read::<4>(manager + TILE_COUNT)?
        .as_chunks::<2>()
        .0
        .try_into()
        .map(|pair: [[u8; 2]; 2]| pair.map(u16::from_le_bytes))
        .ok()?;
    let unlocked = u32::from_le_bytes(read(manager + UNLOCKED)?);
    let shown: Vec<u32> = (0..u64::from(unlocked.min(256)))
        .filter_map(|slot| {
            let station = u64::from_le_bytes(read(manager + STATIONS + slot * 8)?);
            let descriptor = u64::from_le_bytes(read(station + STATION_DESCRIPTOR)?);
            Some(u32::from_le_bytes(read(descriptor + 8)?))
        })
        .collect();
    log(&format!("tiles: {count} of {room} at {list:#x}, {unlocked} unlocked"));
    for tile in 0..u64::from(count) {
        let entry: [u8; 24] = read(list + tile * 24)?;
        let word = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap_or_default());
        let picture = u64::from(word(12)) << 32 | u64::from(word(8));
        let place = shown.iter().position(|key| *key == word(0));
        log(&format!(
            "tile {tile}: {:08x} label {:08x} {picture:016x} {:08x} wheel {place:?} {:?}",
            word(0),
            word(4),
            word(16),
            label(word(4)),
        ));
    }
    log(&format!("on the wheel: {shown:08x?}"));
    Some(())
}

fn label(key: u32) -> String {
    let mut text = [0u8; 128];
    // SAFETY: the buffer's length is passed with it.
    let length = unsafe { sys::textLabelGet(key, text.as_mut_ptr().cast(), text.len() as i32) };
    String::from_utf8_lossy(&text[..(length.max(0) as usize).min(text.len())]).into_owned()
}

fn spawn_on_road(player: Entity) -> Option<Entity> {
    let mut node = Vector3::default();
    let mut heading = 0f32;
    let found = PATHFIND::GET_CLOSEST_VEHICLE_NODE_WITH_HEADING(
        ENTITY::GET_ENTITY_COORDS(player, true),
        &raw mut node as u64,
        &raw mut heading as u64,
        1,
        3.0,
        false,
    );
    if !found {
        log("no road nearby, so it goes ahead of the player");
        let ahead = Vector3::new(0.0, 6.0, 0.5);
        node = ENTITY::GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS(player, ahead);
        heading = ENTITY::GET_ENTITY_HEADING(player);
    }
    spawn_vehicle("banshee", node, heading)
}
