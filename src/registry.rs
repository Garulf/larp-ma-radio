// SPDX-License-Identifier: GPL-3.0-or-later
//! The game's radio station table, build 1.0.2.1. The layout and the way a station is added come
//! from LARP-SpotifyRadio (Alex Guale Muñoz) and PengVIn-SpotifyRadio (totallynotdot).

pub const STOCK_COUNT: usize = 141;
pub const CAPACITY: usize = 256;
pub const NO_STATION: u32 = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewStation {
    pub key: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Added,
    AlreadyPresent,
    NotReady,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Unreadable(&'static str),
    UnexpectedTotal(u32),
    UnexpectedStation(&'static str),
    NoTemplate,
    NoCarrier,
    EngineFailed(&'static str),
    WriteFailed { restored: bool },
}

/// What the game knows of a station. After its track lists come other lists, so its size varies.
pub type Descriptor = [u8; 0xa0];

pub trait Game {
    fn read(&self, address: u64, out: &mut [u8]) -> bool;
    fn write(&mut self, address: u64, bytes: &[u8]) -> bool;
    /// Memory of the game's own, so that the game may free it.
    fn allocate(&mut self, size: usize) -> Option<u64>;
    fn manager(&self) -> Option<u64>;
    fn tuned_index(&mut self) -> Option<u32>;
    /// Allocates, constructs and initializes a station from a descriptor that is never freed.
    fn build_station(&mut self, descriptor: Descriptor) -> Option<u64>;
}

const TABLE: u64 = 0x40;
const TOTAL: u64 = 0x840;
const UNLOCKED: u64 = 0x964;
const STATION_DESCRIPTOR: u64 = 0x360;
const DESCRIPTOR_TYPE: u8 = 0x10;
const CATEGORY_MASK: u32 = 0x3c;
const WKTT_KEY: u32 = 0x8aa1_5692;
const WKTT_ORDER: u32 = 22000;
/// A station without any track list.
const TEMPLATE_KEY: u32 = 0xc774_fde1;
/// A station with a single list of nothing but music, which goes on for two hours. The game plays
/// it on our stations too, where its sound is replaced.
const CARRIER_KEY: u32 = 0x2d31_ab60;
const LEVEL: usize = 0x10;
const LIST_COUNT: usize = 0x3c;
const LISTS: usize = 0x40;
const LIST_SIZE: usize = 12;
const ORDER_STEP: u32 = 1000;
const MIN_UNLOCKED: usize = 22;
/// The game may keep pointers to stations it dropped, so they are never freed. This bounds them.
const MAX_BUILDS: usize = 64;

#[derive(Default)]
pub struct Registry {
    stations: Vec<u64>,
    builds: usize,
}

#[derive(PartialEq)]
struct Snapshot {
    manager: u64,
    total: u32,
    unlocked: u32,
    slots: Vec<u64>,
}

struct Survey {
    template: Descriptor,
    carrier: [u8; LIST_SIZE],
    highest_order: u32,
}

impl Registry {
    /// Puts the wanted stations after the unlocked ones unless they are already there. Call it with
    /// the game's radio lock held.
    pub fn ensure(
        &mut self,
        game: &mut dyn Game,
        wanted: &[NewStation],
    ) -> Result<Outcome, Refusal> {
        let Some(before) = snapshot(game)? else {
            return Ok(Outcome::NotReady);
        };
        if self.stations.len() == wanted.len() && self.is_present(&before) {
            return Ok(Outcome::AlreadyPresent);
        }
        if before.total as usize != STOCK_COUNT {
            return Err(Refusal::UnexpectedTotal(before.total));
        }
        let tuned = game.tuned_index().ok_or(Refusal::Unreadable("tuned index"))?;
        if tuned != NO_STATION && tuned >= before.unlocked {
            return Ok(Outcome::NotReady);
        }
        let survey = survey(game, &before)?;
        let stations = self.build(game, &survey, wanted)?;
        if snapshot(game)?.as_ref() != Some(&before) {
            return Err(Refusal::UnexpectedStation("table changed while building"));
        }
        publish(game, &before, &stations)?;
        self.stations = stations;
        Ok(Outcome::Added)
    }

    /// Where our stations are, in the wanted order.
    pub fn stations(&self) -> &[u64] {
        &self.stations
    }

    fn is_present(&self, table: &Snapshot) -> bool {
        let unlocked = &table.slots[..table.unlocked as usize];
        table.total as usize == STOCK_COUNT + self.stations.len()
            && self
                .stations
                .iter()
                .all(|ours| unlocked.iter().filter(|slot| *slot == ours).count() == 1)
    }

    fn build(
        &mut self,
        game: &mut dyn Game,
        survey: &Survey,
        wanted: &[NewStation],
    ) -> Result<Vec<u64>, Refusal> {
        if self.builds == MAX_BUILDS || STOCK_COUNT + wanted.len() > CAPACITY {
            return Err(Refusal::EngineFailed("too many stations"));
        }
        self.builds += 1;
        let mut order = survey.highest_order;
        let mut stations = Vec::with_capacity(wanted.len());
        for station in wanted {
            order = order.checked_add(ORDER_STEP).ok_or(Refusal::UnexpectedStation("order"))?;
            let built = game
                .build_station(broadcast(survey, station.key, order))
                .ok_or(Refusal::EngineFailed("station not built"))?;
            stations.push(built);
        }
        Ok(stations)
    }
}

fn broadcast(survey: &Survey, key: u32, order: u32) -> Descriptor {
    let mut descriptor = survey.template;
    let flags = u32_at(&descriptor, 1) & !CATEGORY_MASK;
    descriptor[1..5].copy_from_slice(&flags.to_le_bytes());
    descriptor[8..12].copy_from_slice(&key.to_le_bytes());
    descriptor[12..16].copy_from_slice(&order.to_le_bytes());
    descriptor[LEVEL..LEVEL + 4].fill(0);
    descriptor[LIST_COUNT..LISTS].copy_from_slice(&1u32.to_le_bytes());
    descriptor.copy_within(LISTS..size_of::<Descriptor>() - LIST_SIZE, LISTS + LIST_SIZE);
    descriptor[LISTS..LISTS + LIST_SIZE].copy_from_slice(&survey.carrier);
    descriptor
}

/// The station with this key, also one of the game's.
pub fn find(game: &dyn Game, key: u32) -> Option<u64> {
    find_again(game, key, None)
}

/// A station key is unique. Check both table membership and the key again after a reload.
pub fn find_again(game: &dyn Game, key: u32, previous: Option<u64>) -> Option<u64> {
    let table = snapshot(game).ok()??;
    let has_key = |station: &u64| {
        read_descriptor(game, *station).is_some_and(|descriptor| u32_at(&descriptor, 8) == key)
    };
    if let Some(station) = previous.filter(|s| table.slots.contains(s) && has_key(s)) {
        return Some(station);
    }
    table.slots.into_iter().find(has_key)
}

fn snapshot(game: &dyn Game) -> Result<Option<Snapshot>, Refusal> {
    let Some(manager) = game.manager() else {
        return Ok(None);
    };
    let total = read_u32(game, manager + TOTAL).ok_or(Refusal::Unreadable("total"))?;
    let unlocked = read_u32(game, manager + UNLOCKED).ok_or(Refusal::Unreadable("unlocked"))?;
    if total == 0 || (unlocked as usize) < MIN_UNLOCKED {
        return Ok(None);
    }
    if total as usize > CAPACITY || unlocked > total {
        return Err(Refusal::UnexpectedTotal(total));
    }
    let mut bytes = vec![0; total as usize * 8];
    if !game.read(manager + TABLE, &mut bytes) {
        return Err(Refusal::Unreadable("table"));
    }
    let slots = bytes.as_chunks().0.iter().map(|slot| u64::from_le_bytes(*slot)).collect();
    Ok(Some(Snapshot { manager, total, unlocked, slots }))
}

fn survey(game: &dyn Game, table: &Snapshot) -> Result<Survey, Refusal> {
    let mut template = None;
    let mut carrier = None;
    let mut wktt = 0;
    let mut broadcasts = 0;
    let mut highest_order = 0;
    for (slot, station) in table.slots.iter().enumerate() {
        let descriptor = read_descriptor(game, *station).ok_or(Refusal::Unreadable("station"))?;
        if descriptor[0] != DESCRIPTOR_TYPE {
            return Err(Refusal::UnexpectedStation("descriptor type"));
        }
        let key = u32_at(&descriptor, 8);
        let order = u32_at(&descriptor, 12);
        if slot < table.unlocked as usize {
            wktt += usize::from(key == WKTT_KEY && order == WKTT_ORDER);
            broadcasts += usize::from(u32_at(&descriptor, 1) & CATEGORY_MASK == 0);
            highest_order = highest_order.max(order);
        }
        match (key, u32_at(&descriptor, LIST_COUNT)) {
            (TEMPLATE_KEY, 0) => template = Some(descriptor),
            (CARRIER_KEY, 1) => {
                carrier = descriptor[LISTS..LISTS + LIST_SIZE].first_chunk().copied();
            }
            _ => {}
        }
    }
    if wktt != 1 {
        return Err(Refusal::UnexpectedStation("WKTT"));
    }
    if broadcasts < MIN_UNLOCKED {
        return Err(Refusal::UnexpectedStation("broadcast count"));
    }
    let template = template.ok_or(Refusal::NoTemplate)?;
    let carrier = carrier.ok_or(Refusal::NoCarrier)?;
    Ok(Survey { template, carrier, highest_order })
}

fn publish(game: &mut dyn Game, before: &Snapshot, stations: &[u64]) -> Result<(), Refusal> {
    let added = stations.len() as u32;
    let table = before.manager + TABLE;
    let mut original = vec![0; (STOCK_COUNT + stations.len()) * 8];
    if !game.read(table, &mut original) {
        return Err(Refusal::Unreadable("table"));
    }
    let mut slots = before.slots.clone();
    let at = before.unlocked as usize;
    slots.splice(at..at, stations.iter().copied());
    let published: Vec<u8> = slots.iter().flat_map(|slot| slot.to_le_bytes()).collect();

    let total = before.manager + TOTAL;
    let unlocked = before.manager + UNLOCKED;
    if game.write(table, &published)
        && game.write(total, &(before.total + added).to_le_bytes())
        && game.write(unlocked, &(before.unlocked + added).to_le_bytes())
    {
        return Ok(());
    }
    let restored = [
        game.write(unlocked, &before.unlocked.to_le_bytes()),
        game.write(total, &before.total.to_le_bytes()),
        game.write(table, &original),
    ];
    Err(Refusal::WriteFailed { restored: restored.iter().all(|ok| *ok) })
}

fn read_descriptor(game: &dyn Game, station: u64) -> Option<Descriptor> {
    let mut address = [0; 8];
    let mut descriptor = [0; size_of::<Descriptor>()];
    (station != 0
        && game.read(station + STATION_DESCRIPTOR, &mut address)
        && game.read(u64::from_le_bytes(address), &mut descriptor))
    .then_some(descriptor)
}

fn read_u32(game: &dyn Game, address: u64) -> Option<u32> {
    let mut bytes = [0; 4];
    game.read(address, &mut bytes).then(|| u32::from_le_bytes(bytes))
}

fn u32_at(descriptor: &Descriptor, at: usize) -> u32 {
    u32::from_le_bytes(descriptor[at..at + 4].try_into().expect("4 bytes"))
}

#[cfg(test)]
mod tests;
