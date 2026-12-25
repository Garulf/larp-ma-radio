// SPDX-License-Identifier: GPL-3.0-or-later
//! The shows on the wheel's On demand page, build 1.0.2.1. A script of the game's lists its own
//! shows each time the page is opened. Ours are added to that list, made of the same objects from
//! the same memory, because the script's garbage collector moves and frees them all.

/// Places in the script's module, which is loaded somewhere else each time.
pub mod types {
    pub const SHOW: u64 = 0x31_a9b0;
    pub const EPISODE: u64 = 0x3b_5aa0;
    pub const EPISODES: u64 = 0x31_7408;
    /// What the question whether a show can be seen is about.
    pub const QUESTION: u64 = 0x38_2d48;
    pub const TILE: u64 = 0x37_0120;
    pub const TILES: u64 = 0x30_d860;
    pub const ROW: u64 = 0x39_47e8;
    pub const PAGE: u64 = 0x38_cd30;
}

const HEADER: usize = 8;
const LIST_ITEMS: u64 = 0x08;
const LIST_COUNT: u64 = 0x10;
const ARRAY_LENGTH: u64 = 0x08;
const ARRAY_ELEMENTS: u64 = 0x28;
const ROW_TILES: u64 = 0x08;
const TILE_DELEGATE: u64 = 0x08;
const DELEGATE_SIZE: usize = 0x38;
const DELEGATE_TARGET: usize = 0x28;
const MOST_ROWS: u32 = 64;
/// Ours come after the game's shows.
const FIRST_PLACE: u32 = 1000;

pub trait ScriptMemory {
    fn read(&self, address: u64, out: &mut [u8]) -> bool;
    fn write(&mut self, address: u64, bytes: &[u8]) -> bool;
    /// Whether so many bytes fit before the collector would have to clean up.
    fn has_room(&mut self, bytes: usize) -> bool;
    /// A new object, all zeroes but for its type.
    fn object(&mut self, kind: u64) -> Option<u64>;
    fn array(&mut self, of: u64, length: u32) -> Option<u64>;
    /// Writes an object's address into another that may be older.
    fn link(&mut self, place: u64, object: u64) -> bool;
}

/// A show as the page needs it. Names and titles are text labels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub key: u32,
    pub name: u32,
    pub picture: u64,
    /// Track list and title.
    pub episodes: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    NotThePage,
    UnexpectedCount(u32),
    NoTemplate,
    NoRoom,
    NoMemory,
    WriteFailed,
}

/// Adds the entries to a page that already lists `count` shows of the game's own.
pub fn append(
    memory: &mut dyn ScriptMemory,
    module: u64,
    page: u64,
    count: u32,
    entries: &[Entry],
) -> Result<(), Refusal> {
    let items = word(memory, page + LIST_ITEMS).ok_or(Refusal::NotThePage)?;
    if word(memory, page) != Some(module + types::PAGE) {
        return Err(Refusal::NotThePage);
    }
    let listed = word(memory, page + LIST_COUNT).ok_or(Refusal::NotThePage)? as u32;
    let room = word(memory, items + ARRAY_LENGTH).ok_or(Refusal::NotThePage)? as u32;
    if listed != count || count == 0 || room < count || room > MOST_ROWS {
        return Err(Refusal::UnexpectedCount(listed));
    }
    let delegate = template(memory, items).ok_or(Refusal::NoTemplate)?;
    if !memory.has_room(size_of_all(entries, count)) {
        return Err(Refusal::NoRoom);
    }
    let mut maker = Maker { memory, module, delegate };
    let rows: Vec<u64> = (FIRST_PLACE..)
        .zip(entries)
        .map(|(place, entry)| maker.row(entry, place))
        .collect::<Result<_, _>>()?;
    let longer = count + rows.len() as u32;
    let items =
        if longer > room { maker.move_to_longer(page, items, count, longer)? } else { items };
    for (at, row) in (u64::from(count)..).zip(rows) {
        let linked = maker.memory.link(items + ARRAY_ELEMENTS + 8 * at, row);
        linked.then_some(()).ok_or(Refusal::WriteFailed)?;
    }
    maker.write(page + LIST_COUNT, &longer.to_le_bytes())
}

/// The question whether the game's first show can be seen, to copy for ours.
fn template(memory: &dyn ScriptMemory, items: u64) -> Option<[u8; DELEGATE_SIZE]> {
    let row = word(memory, items + ARRAY_ELEMENTS)?;
    let tiles = word(memory, word(memory, row + ROW_TILES)? + LIST_ITEMS)?;
    let tile = word(memory, tiles + ARRAY_ELEMENTS)?;
    let mut delegate = [0; DELEGATE_SIZE];
    memory.read(word(memory, tile + TILE_DELEGATE)?, &mut delegate).then_some(delegate)
}

/// More than enough for everything `append` makes, and as much again as other scripts may use up
/// meanwhile. If the collector ran before all is in the list, it would free what is not.
fn size_of_all(entries: &[Entry], count: u32) -> usize {
    const PER_SHOW: usize = 0x200;
    const PER_EPISODE: usize = 0x30;
    let rows = count as usize + entries.len();
    let episodes: usize = entries.iter().map(|entry| entry.episodes.len()).sum();
    const FOR_OTHERS: usize = 0x1_0000;
    FOR_OTHERS + 0x100 + rows * 8 + entries.len() * PER_SHOW + episodes * PER_EPISODE
}

/// Whether so many bytes fit into one of the free blocks from which the game's scripts get their
/// memory. `thread` is what the game keeps for the thread that runs them.
pub fn has_free_block(read: impl Fn(u64) -> Option<u64>, thread: u64, bytes: usize) -> bool {
    const SCRIPTS: u64 = 0x1470;
    const MAKES_ALL_ELSEWHERE: u64 = 0x3a18;
    const YOUNG: u64 = 0x40;
    const LIMIT: u64 = 0x10;
    const FIRST_BLOCK: u64 = 0xb0;
    const FREE: u64 = 0x10;
    const END: u64 = 0x18;
    const MOST_BLOCKS: usize = 64;
    let search = || {
        let scripts = read(thread + SCRIPTS)?;
        if read(scripts + MAKES_ALL_ELSEWHERE)? & 0xff != 0 {
            return None;
        }
        let limit = read(scripts + YOUNG + LIMIT)?;
        let mut block = read(scripts + YOUNG + FIRST_BLOCK)?;
        for _ in 0..MOST_BLOCKS {
            let (free, end) = (read(block + FREE)?, read(block + END)?);
            if free < limit && end.saturating_sub(free) >= bytes as u64 {
                return Some(());
            }
            block = read(block)?;
        }
        None
    };
    search().is_some()
}

/// What a script method keeps right before the arguments of its call to the game.
pub const KEPT: usize = 8;

/// The script knows which show is on by looking up the current track in a list of the game's
/// episodes, which is written into the method that makes it. The method asks of each episode
/// whether it is missing before it copies the episode from its own arguments. If it is looking for
/// `on`, that takes the place of the episode `asked` about, so that the script finds it.
pub fn put_into_lookup(kept: &mut [u64; KEPT], asked: u32, on: u32) -> bool {
    const LOOKED_FOR: usize = 0;
    const EPISODE: usize = 3;
    const TRACK: usize = 6;
    if kept[LOOKED_FOR] as u32 != on || kept[EPISODE] as u32 != asked {
        return false;
    }
    kept[EPISODE] = on.into();
    kept[TRACK] = on.into();
    true
}

struct Maker<'a> {
    memory: &'a mut dyn ScriptMemory,
    module: u64,
    delegate: [u8; DELEGATE_SIZE],
}

impl Maker<'_> {
    fn row(&mut self, entry: &Entry, place: u32) -> Result<u64, Refusal> {
        let show = self.show(entry, place)?;
        let question = self.object(types::QUESTION, &[show])?;
        let mut delegate = self.delegate;
        delegate[DELEGATE_TARGET..][..8].copy_from_slice(&question.to_le_bytes());
        let (kind, parts) = delegate.split_at(HEADER);
        let kind = u64::from_le_bytes(kind.try_into().expect("8 bytes"));
        let delegate = self.memory.object(kind).ok_or(Refusal::NoMemory)?;
        self.write(delegate + HEADER as u64, parts)?;
        let tile = self.object(types::TILE, &[delegate, 0, show])?;
        let tiles = self.list(types::TILES, types::TILE, &[tile])?;
        self.object(types::ROW, &[tiles, 0])
    }

    fn show(&mut self, entry: &Entry, place: u32) -> Result<u64, Refusal> {
        let mut episodes = Vec::with_capacity(entry.episodes.len());
        for (track_list, title) in &entry.episodes {
            const HAS_TITLE: u32 = 1;
            let fields = [pair(entry.key, *track_list), pair(*title, HAS_TITLE), 0];
            episodes.push(self.object(types::EPISODE, &fields)?);
        }
        let episodes = self.list(types::EPISODES, types::EPISODE, &episodes)?;
        let fields = [pair(entry.key, entry.name), entry.picture, episodes, u64::from(place), 0];
        self.object(types::SHOW, &fields)
    }

    fn list(&mut self, kind: u64, of: u64, objects: &[u64]) -> Result<u64, Refusal> {
        let count = objects.len() as u32;
        let items = self.array(of, objects)?;
        self.object(kind, &[items, pair(count, count)])
    }

    fn array(&mut self, of: u64, objects: &[u64]) -> Result<u64, Refusal> {
        let array = self.memory.array(self.module + of, objects.len() as u32);
        let array = array.ok_or(Refusal::NoMemory)?;
        self.write(array + ARRAY_ELEMENTS, &bytes(objects))?;
        Ok(array)
    }

    fn object(&mut self, kind: u64, fields: &[u64]) -> Result<u64, Refusal> {
        let object = self.memory.object(self.module + kind).ok_or(Refusal::NoMemory)?;
        self.write(object + HEADER as u64, &bytes(fields))?;
        Ok(object)
    }

    fn move_to_longer(
        &mut self,
        page: u64,
        items: u64,
        count: u32,
        length: u32,
    ) -> Result<u64, Refusal> {
        let mut rows = vec![0; count as usize * 8];
        if !self.memory.read(items + ARRAY_ELEMENTS, &mut rows) {
            return Err(Refusal::NotThePage);
        }
        let array = self.memory.array(self.module + types::ROW, length);
        let array = array.ok_or(Refusal::NoMemory)?;
        self.write(array + ARRAY_ELEMENTS, &rows)?;
        let linked = self.memory.link(page + LIST_ITEMS, array);
        linked.then_some(array).ok_or(Refusal::WriteFailed)
    }

    fn write(&mut self, address: u64, bytes: &[u8]) -> Result<(), Refusal> {
        self.memory.write(address, bytes).then_some(()).ok_or(Refusal::WriteFailed)
    }
}

fn word(memory: &dyn ScriptMemory, address: u64) -> Option<u64> {
    let mut bytes = [0; 8];
    memory.read(address, &mut bytes).then(|| u64::from_le_bytes(bytes))
}

fn pair(low: u32, high: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

fn bytes(words: &[u64]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests;
