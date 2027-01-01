// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::collections::BTreeSet;

const MODULE: u64 = 0x10_3280_0000;

fn shown(window: &Window) -> Vec<usize> {
    (0..SLOTS).map(|slot| window.station(slot)).collect()
}

/// The station that is so many tiles beside the selected one.
fn beside(tiles: &[usize], selected: usize, steps: i64) -> usize {
    let slot = tiles.iter().position(|station| *station == selected).unwrap() as i64;
    tiles[(slot + steps).rem_euclid(SLOTS as i64) as usize]
}

#[test]
fn a_wheel_with_room_for_all_is_left_alone() {
    assert_eq!(Window::around(3, 30), None);
    assert!(Window::around(3, 31).is_some());
}

#[test]
fn the_neighbours_of_every_station_are_beside_it_when_the_wheel_opens() {
    for stations in [31, 32, 40, 54, 61, 90] {
        for selected in 0..stations {
            let tiles = shown(&Window::around(selected, stations).unwrap());
            assert_eq!(BTreeSet::from_iter(&tiles).len(), SLOTS);
            for steps in -15..15 {
                let expected = (selected as i64 + steps).rem_euclid(stations as i64) as usize;
                assert_eq!(beside(&tiles, selected, steps), expected);
            }
        }
    }
}

#[test]
fn turning_the_wheel_leads_past_every_station_in_order() {
    for (stations, step) in [(31, 1), (32, -1), (40, 1), (40, -1), (54, 1), (54, -1)] {
        let mut window = Window::around(7, stations).unwrap();
        let mut tiles = shown(&window);
        let (mut slot, mut selected) = (window_slot(&tiles, 7), 7);
        for _ in 0..3 * stations {
            slot = (slot as i64 + step).rem_euclid(SLOTS as i64) as usize;
            let expected = (selected as i64 + step).rem_euclid(stations as i64) as usize;
            assert_eq!(tiles[slot], expected);
            selected = expected;
            let changes = window.turn_to(selected);
            assert!(changes.len() <= 1);
            tiles = repainted(&tiles, &changes);
            assert_eq!(tiles, shown(&window));
        }
    }
}

#[test]
fn a_jump_changes_all_tiles_at_once() {
    let mut window = Window::around(0, 40).unwrap();
    let tiles = shown(&window);
    let changes = window.turn_to(20);
    assert_eq!(repainted(&tiles, &changes), shown(&window));
    assert_eq!(window.turn_to(20), []);
}

fn window_slot(tiles: &[usize], station: usize) -> usize {
    tiles.iter().position(|shown| *shown == station).unwrap()
}

fn repainted(tiles: &[usize], changes: &[Change]) -> Vec<usize> {
    let change = |station: &usize| changes.iter().find(|change| change.from == *station);
    tiles.iter().map(|station| change(station).map_or(*station, |change| change.to)).collect()
}

const FIRST: u32 = 500;

/// A wheel with 40 stations whose radio is on the given one, about to be listed.
fn counted(now: Instant, tuned: u32) -> Wheel {
    let mut wheel = Wheel::new();
    wheel.radio_is_on(tuned);
    wheel.counted(now, (FIRST..).take(40).collect());
    wheel
}

#[test]
fn a_script_that_lists_the_stations_gets_those_around_the_selected_one() {
    let now = Instant::now();
    let mut wheel = counted(now, FIRST + 33);
    let keys: BTreeSet<u32> = (0..SLOTS)
        .map(|slot| {
            let key = wheel.key(now, slot).unwrap();
            assert_eq!(wheel.key(now, slot), Some(key));
            key
        })
        .collect();
    let expected = (18..48).map(|index| FIRST + index % 40).collect();
    assert_eq!(keys, expected);
    assert_eq!(wheel.key(now, SLOTS - 1), None);
    assert_eq!(wheel.turn_to(FIRST + 34), [(FIRST + 18, FIRST + 8)]);
    assert_eq!(wheel.turn_to(FIRST + 34), []);
}

#[test]
fn a_radio_that_is_off_starts_the_wheel_at_the_first_station() {
    let now = Instant::now();
    assert_eq!(counted(now, 0).key(now, 0), Some(FIRST));
}

#[test]
fn a_script_that_wants_one_station_gets_the_real_one() {
    let now = Instant::now();
    assert_eq!(counted(now, FIRST).key(now, 5), None);
    assert_eq!(counted(now, FIRST).key(now + LISTING, 0), None);
    let mut wheel = counted(now, FIRST);
    assert!(wheel.key(now, 0).is_some());
    assert_eq!(wheel.key(now, 7), None);
    assert_eq!(wheel.key(now, 1), None);
}

#[test]
fn stations_that_are_not_on_the_wheel_change_no_tile() {
    let now = Instant::now();
    assert_eq!(Wheel::new().turn_to(FIRST), []);
    let mut wheel = counted(now, FIRST);
    assert!(wheel.key(now, 0).is_some());
    assert_eq!(wheel.turn_to(FIRST + 99), []);
}

fn look(key: u32, picture: u64) -> Look {
    let mut look = [0; 16];
    look[..4].copy_from_slice(&key.to_le_bytes());
    look[4..8].copy_from_slice(&key.to_le_bytes());
    look[8..].copy_from_slice(&picture.to_le_bytes());
    look
}

fn own(module: u64, look: Look) -> Vec<u8> {
    let key: [u8; 4] = look[..4].try_into().unwrap();
    [&(module + OWN).to_le_bytes()[..], &key, &[0; 4], &look, &[0; 8]].concat()
}

fn on_page(module: u64, look: Look) -> Vec<u8> {
    [&(module + SHOWN).to_le_bytes()[..], &look, &0x1_2e12_2af8_u64.to_le_bytes()].concat()
}

const START: u64 = 0x1_2e00_0000;

fn words(words: &[u64]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// What points to a tile's object on the page and to its state.
fn holder(shown: u64, state: u64) -> Vec<u8> {
    words(&[MODULE + HOLDER, 0x1_2ec6_9130, shown, state])
}

fn repaint(memory: &[u8], changes: &[(Look, Look)]) -> Repaint {
    let mut repaint = Repaint::default();
    repaint.look_through(START, memory, changes);
    repaint
}

fn apply(mut memory: Vec<u8>, writes: &[Write]) -> Vec<u8> {
    for write in writes {
        let place = (write.place - START) as usize;
        memory[place..place + write.bytes.len()].copy_from_slice(&write.bytes);
    }
    memory
}

#[test]
fn both_objects_of_a_tile_get_the_new_look() {
    let (a, b, c) = (look(1, 10), look(2, 20), look(3, 30));
    let scene = |first, second| {
        [vec![0; 24], own(MODULE, first), on_page(MODULE, second), own(MODULE, second)].concat()
    };
    let memory = scene(a, b);
    let writes = repaint(&memory, &[(a, b), (b, c)]).writes;
    assert_eq!(apply(memory, &writes), scene(b, c));
}

#[test]
fn the_states_of_changed_tiles_get_the_new_picture() {
    let (a, b, c) = (look(1, 10), look(2, 10), look(3, 30));
    let size = on_page(MODULE, a).len() as u64;
    let (state, other_state, no_state) = (0x1_2ed8_9a70, 0x1_2ed8_9a90, 0x1_2ed8_9ab0);
    let mut repaint = Repaint::default();
    let holders = [holder(START, state), holder(START + size, other_state)].concat();
    repaint.look_through(START + 0x10_0000, &holders, &[(a, c)]);
    let tiles = [on_page(MODULE, a), on_page(MODULE, b)].concat();
    repaint.look_through(START, &tiles, &[(a, c)]);
    repaint.look_through(START + 0x20_0000, &holder(START, no_state), &[(a, c)]);

    let read = |place| {
        let kind = if place == no_state { SHOWN } else { STATE };
        Some((MODULE + kind).to_le_bytes())
    };
    let picture = Write { place: state + 0x10, bytes: 30u64.to_le_bytes().to_vec() };
    assert_eq!(repaint.pictures(read), [picture]);
    assert_eq!(repaint.pictures(|_| None), []);
}

#[test]
fn anything_else_with_the_same_station_is_left_alone() {
    let (a, b) = (look(1, 10), look(2, 20));
    let other_picture = own(MODULE, look(1, 11));
    let other_type = on_page(MODULE + 8, a);
    let no_type = [vec![0; 16], a.to_vec()].concat();
    let cut_off = own(MODULE, a)[..24].to_vec();
    let memory = [a.to_vec(), other_picture, other_type, no_type, cut_off].concat();
    assert_eq!(repaint(&memory, &[(a, b)]).writes, []);
}

impl Repaint {
    fn original(&mut self, start: u64, memory: &[u8], changes: &[(Look, Look)]) {
        for (index, word) in memory.as_chunks::<WORD>().0.iter().enumerate() {
            let place = index * WORD;
            if is_type(*word, HOLDER) {
                let pointer = |at| word_at(memory, place + at).map(u64::from_le_bytes);
                self.holders.extend(pointer(SHOWN_OF_HOLDER).zip(pointer(STATE_OF_HOLDER)));
                continue;
            }
            let Some((from, to)) = changes.iter().find(|(from, _)| from[..WORD] == word[..]) else {
                continue;
            };
            if memory.get(place..place + from.len()) != Some(from) {
                continue;
            }
            let has_type = |before: usize, offset| {
                let object = place.checked_sub(before).and_then(|object| word_at(memory, object));
                object.is_some_and(|word| is_type(word, offset))
            };
            if has_type(WORD, SHOWN) {
                let picture = word_at(to, PICTURE_OF_LOOK).expect("a look has a picture");
                self.shown.push((start + (place - WORD) as u64, picture));
                self.writes.push(Write { place: start + place as u64, bytes: to.to_vec() });
            } else if has_type(WORD + KEY, OWN) {
                let bytes = [&to[..4], &[0; 4], to].concat();
                self.writes.push(Write { place: start + (place - KEY) as u64, bytes });
            }
        }
    }
}

#[test]
fn filtering_blocks_preserves_every_write_in_order() {
    let (a, b, c) = (look(1, 10), look(2, 20), look(3, 30));
    let mut changes = vec![(a, b), (a, c), (b, c)];
    let mut seed = 42u64;
    let mut random = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed >> 32
    };
    let mut parts = Vec::new();
    for offset in 0..32 {
        let mut part = vec![0; offset * WORD];
        part.extend(own(MODULE, a));
        part.extend(on_page(MODULE, b));
        part.extend(holder(START + (offset * WORD + 32) as u64, START + 0x400));
        part.extend(words(&[MODULE + OWN, MODULE + SHOWN]));
        part.extend(a);
        part.extend(words(&[MODULE + SHOWN, MODULE + HOLDER]));
        part.extend([0; 8]);
        for cut in 0..=64 {
            parts.push(part[..part.len() - cut].to_vec());
        }
    }
    for _ in 0..100 {
        let mut part = Vec::new();
        for _ in 0..128 {
            match random() % 16 {
                0 => part.extend(own(MODULE, a)),
                1 => part.extend(on_page(MODULE, b)),
                2 => part.extend(holder(START, START + 16)),
                3 => part.extend(words(&[OWN, SHOWN, HOLDER])),
                4 => part.extend(a),
                _ => part.extend(random().to_le_bytes()),
            }
        }
        part.truncate(part.len() - (random() % 40) as usize);
        parts.push(part);
    }
    for _ in 0..2 {
        for memory in &parts {
            let mut expected = Repaint::default();
            expected.original(START, memory, &changes);
            let got = repaint(memory, &changes);
            assert_eq!(got.writes, expected.writes);
            assert_eq!(got.holders, expected.holders);
            assert_eq!(got.shown, expected.shown);
            let read = |_| Some((MODULE + STATE).to_le_bytes());
            assert_eq!(got.pictures(read), expected.pictures(read));
        }
        changes.clear();
    }
}
