// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::collections::BTreeMap;

const MODULE: u64 = 0x10_3280_0000;
const DELEGATE: u64 = 0x6fff_fa8d_3dc0;
const FIRST_OBJECT: u64 = 0x1000;

/// Objects in the order they were made. An array holds its element type where the game has it.
#[derive(Default)]
struct FakeMemory {
    objects: BTreeMap<u64, Vec<u8>>,
    linked: Vec<u64>,
    cramped: bool,
}

impl FakeMemory {
    fn add(&mut self, size: usize) -> u64 {
        let end = self.objects.last_key_value();
        let at = end.map_or(FIRST_OBJECT, |(at, bytes)| at + bytes.len() as u64);
        self.objects.insert(at, vec![0; size]);
        at
    }

    fn words(&self, address: u64, count: usize) -> Vec<u64> {
        let mut bytes = vec![0; count * 8];
        assert!(self.read(address, &mut bytes), "{address:x} is not {count} words");
        bytes.as_chunks().0.iter().map(|word| u64::from_le_bytes(*word)).collect()
    }

    fn list(&self, list: u64) -> Vec<u64> {
        let [_, items, count] = self.words(list, 3)[..] else { unreachable!() };
        self.words(items + 0x28, count as u32 as usize)
    }

    /// The page as the game's script makes it, with room for eight rows.
    fn page(&mut self, shows: usize) -> u64 {
        let mut maker = Maker { memory: self, module: MODULE, delegate: [0; DELEGATE_SIZE] };
        maker.delegate[..8].copy_from_slice(&DELEGATE.to_le_bytes());
        maker.delegate[0x18..0x20].copy_from_slice(&0x12_9726u64.to_le_bytes());
        let entry = Entry { key: 1, name: 1, picture: 1, episodes: vec![(5, 6)] };
        let mut rows: Vec<u64> = (0..shows).map(|_| maker.row(&entry, 0).unwrap()).collect();
        rows.resize(8, 0);
        let items = maker.array(types::ROW, &rows).unwrap();
        let count = shows as u32;
        maker.object(types::PAGE, &[items, pair(count, 7)]).unwrap()
    }
}

impl ScriptMemory for FakeMemory {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        let Some((start, bytes)) = self.objects.range(..=address).next_back() else { return false };
        let from = (address - start) as usize;
        let found = bytes.get(from..from + out.len());
        found.map(|bytes| out.copy_from_slice(bytes)).is_some()
    }

    fn write(&mut self, address: u64, new: &[u8]) -> bool {
        let Some((start, bytes)) = self.objects.range_mut(..=address).next_back() else {
            return false;
        };
        let from = (address - start) as usize;
        let place = bytes.get_mut(from..from + new.len());
        place.map(|bytes| bytes.copy_from_slice(new)).is_some()
    }

    fn has_room(&mut self, _: usize) -> bool {
        !self.cramped
    }

    fn object(&mut self, kind: u64) -> Option<u64> {
        let size = match kind.wrapping_sub(MODULE) {
            types::SHOW => 0x30,
            types::EPISODE | types::EPISODES | types::TILE | types::TILES | types::PAGE => 0x20,
            types::ROW => 0x18,
            types::QUESTION => 0x10,
            _ if kind == DELEGATE => DELEGATE_SIZE,
            other => panic!("no such type: {other:x}"),
        };
        let object = self.add(size);
        self.write(object, &kind.to_le_bytes()).then_some(object)
    }

    fn array(&mut self, of: u64, length: u32) -> Option<u64> {
        let array = self.add(0x28 + length as usize * 8);
        self.write(array + 0x08, &bytes(&[pair(length, length)]));
        self.write(array + 0x20, &of.to_le_bytes()).then_some(array)
    }

    fn link(&mut self, place: u64, object: u64) -> bool {
        self.linked.push(place);
        self.write(place, &object.to_le_bytes())
    }
}

fn entry(key: u32) -> Entry {
    Entry {
        key,
        name: key + 1,
        picture: 0x1234_5678_9abc_def0,
        episodes: vec![(key + 2, key + 3), (key + 4, key + 5)],
    }
}

#[test]
fn a_show_is_made_the_way_the_game_makes_its_own() {
    let mut memory = FakeMemory::default();
    let page = memory.page(5);
    append(&mut memory, MODULE, page, 5, &[entry(0x100)]).unwrap();

    let rows = memory.list(page);
    assert_eq!(rows.len(), 6);
    let [kind, tiles, zero] = memory.words(rows[5], 3)[..] else { unreachable!() };
    assert_eq!((kind, zero), (MODULE + types::ROW, 0));
    assert_eq!(memory.words(tiles, 1), [MODULE + types::TILES]);
    let [tile] = memory.list(tiles)[..] else { panic!("one tile") };
    let [kind, delegate, zero, show] = memory.words(tile, 4)[..] else { unreachable!() };
    assert_eq!((kind, zero), (MODULE + types::TILE, 0));

    let delegate = memory.words(delegate, 7);
    assert_eq!((delegate[0], delegate[3]), (DELEGATE, 0x12_9726));
    assert_eq!(memory.words(delegate[5], 2), [MODULE + types::QUESTION, show]);

    let [kind, names, picture, episodes, place, handlers] = memory.words(show, 6)[..] else {
        unreachable!()
    };
    assert_eq!((kind, names), (MODULE + types::SHOW, 0x101_0000_0100));
    assert_eq!((picture, place, handlers), (0x1234_5678_9abc_def0, 1000, 0));
    assert_eq!(memory.words(episodes, 1), [MODULE + types::EPISODES]);
    let episodes: Vec<_> =
        memory.list(episodes).iter().map(|episode| memory.words(*episode, 4)).collect();
    let episode = |track_list: u64, title: u64| {
        vec![MODULE + types::EPISODE, track_list << 32 | 0x100, 1 << 32 | title, 0]
    };
    assert_eq!(episodes, [episode(0x102, 0x103), episode(0x104, 0x105)]);
}

#[test]
fn the_games_rows_stay_in_front_and_links_are_announced() {
    let mut memory = FakeMemory::default();
    let page = memory.page(5);
    let before = memory.list(page);
    let items = memory.words(page, 2)[1];
    append(&mut memory, MODULE, page, 5, &[entry(0x100), entry(0x200)]).unwrap();
    assert_eq!(memory.list(page)[..5], before);
    assert_eq!(memory.linked, [items + 0x28 + 5 * 8, items + 0x28 + 6 * 8]);
}

#[test]
fn more_shows_than_fit_get_a_longer_array() {
    let mut memory = FakeMemory::default();
    let page = memory.page(5);
    let before = memory.list(page);
    let entries: Vec<Entry> = (1..=5).map(|n| entry(n * 0x100)).collect();
    append(&mut memory, MODULE, page, 5, &entries).unwrap();
    let rows = memory.list(page);
    assert_eq!((rows.len(), &rows[..5]), (10, &before[..]));
    let items = memory.words(page, 2)[1];
    assert_eq!(memory.words(items + 0x20, 1), [MODULE + types::ROW]);
    assert!(memory.linked.contains(&(page + 0x08)));
}

#[test]
fn anything_unexpected_leaves_the_page_alone() {
    let mut memory = FakeMemory::default();
    let page = memory.page(5);
    let before = memory.objects.clone();
    let shows = [entry(0x100)];
    let refusal = |memory: &mut FakeMemory, module, count| {
        append(memory, module, page, count, &shows).unwrap_err()
    };
    assert_eq!(refusal(&mut memory, MODULE, 4), Refusal::UnexpectedCount(5));
    assert_eq!(refusal(&mut memory, MODULE + 0x1000, 5), Refusal::NotThePage);
    memory.cramped = true;
    assert_eq!(refusal(&mut memory, MODULE, 5), Refusal::NoRoom);
    assert_eq!(memory.objects, before);
}

#[test]
fn free_memory_is_found_in_whichever_block_has_enough() {
    let thread = 0x1000;
    let scripts = 0x10_0000;
    let (small, large) = (0x20_0000, 0x20_1000);
    let mut words = std::collections::HashMap::from([
        (thread + 0x1470, scripts),
        (scripts + 0x3a18, 0),
        (scripts + 0x50, 0x90_0000),
        (scripts + 0xf0, small),
        (small, large),
        (small + 0x10, 0x80_0000),
        (small + 0x18, 0x80_0100),
        (large, 0),
        (large + 0x10, 0x81_0000),
        (large + 0x18, 0x81_4000),
    ]);
    let fits = |words: &std::collections::HashMap<u64, u64>, bytes| {
        has_free_block(|address| words.get(&address).copied(), thread, bytes)
    };
    assert!(fits(&words, 0x100));
    assert!(fits(&words, 0x4000));
    assert!(!fits(&words, 0x4001));
    words.insert(scripts + 0x3a18, 1);
    assert!(!fits(&words, 0x100), "new objects go somewhere else");
    assert!(!has_free_block(|_| None, thread, 1));
}

const FIRST: u32 = 0x6478_a208;
const OURS: u32 = 0x6866_3b1a;

/// As the script's method keeps them: what is looked for, a flag, the list, and then the episode,
/// its title, a flag, its track and a flag.
fn kept(looked_for: u32) -> [u64; KEPT] {
    [looked_for.into(), 1, 0x1_b2d4_acf8, FIRST.into(), 0x3848_5e07, 1, 0xe7ee_afb7, 1]
}

#[test]
fn the_script_finds_our_episode_when_it_looks_for_it() {
    let mut slots = kept(OURS);
    assert!(put_into_lookup(&mut slots, FIRST, OURS));
    assert_eq!(slots, [OURS.into(), 1, 0x1_b2d4_acf8, OURS.into(), 0x3848_5e07, 1, OURS.into(), 1]);
}

#[test]
fn other_uses_of_the_episode_list_stay_as_they_are() {
    let mut other_track = kept(0x97ad_8b4c);
    assert!(!put_into_lookup(&mut other_track, FIRST, OURS));
    assert_eq!(other_track, kept(0x97ad_8b4c));
    let mut other_method = kept(OURS);
    assert!(!put_into_lookup(&mut other_method, 0x4ab6_8b88, OURS));
    assert_eq!(other_method, kept(OURS));
}
