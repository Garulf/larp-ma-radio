// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs the commands in the file that `LARP_PROOF_COMMANDS` names, one a line, and empties it:
//! `car`, `leave`, `enter`, `where`.
#![cfg(windows)]

use vicehook::natives::{ENTITY, PATHFIND, PED, PLAYER, TASK, VEHICLE};
use vicehook::{Entity, Vector3, spawn_vehicle, wait};

const DRIVER_SEAT: i32 = -1;
const WALK_IN: i32 = 1;
const TASK_LIMIT_MS: i32 = 20_000;
const RUN_SPEED: f32 = 2.0;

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
                    log(&format!("at {x:.0} {y:.0} {z:.0}, seated {seated}"));
                }
                other => log(&format!("unknown command {other}")),
            }
        }
        wait(200);
    }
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
        log("no road nearby");
        return None;
    }
    spawn_vehicle("banshee", node, heading)
}
