// SPDX-License-Identifier: GPL-3.0-or-later
//! The song and artist under a station's name. The game asks for the two texts of the radio in a
//! car, in the player's ears or in an object, and for one on our station it gets ours.

use larp_ma_radio::signatures::{ARTIST_QUERY, QUERY_START, SONG_QUERY};
use larp_ma_radio::song::{Song, SongLabels};
use std::ffi::{CString, c_void};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use vicehook::{Entity, sys};
use windows_sys::Win32::Foundation::HMODULE;

const FIRST_LABEL: u32 = 0x4d41_5331;

type Query = unsafe extern "system" fn(*const [u64; 2]) -> u32;

/// The labels of the texts, and the radios they belong to. An artist of 0 is none.
struct Shown {
    radios: Vec<[u64; 2]>,
    title: u32,
    artist: u32,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown { radios: Vec::new(), title: 0, artist: 0 });
static GAME_SONG: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static GAME_ARTIST: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

pub struct NowPlaying {
    labels: SongLabels,
    current: Option<(Song, u32, u32)>,
}

impl NowPlaying {
    /// Puts our answers in front of the game's own, if the game's code is as expected.
    pub fn attach(module: HMODULE) -> Option<Self> {
        let hooked = hook(module, SONG_QUERY, answer_song, &GAME_SONG)
            && hook(module, ARTIST_QUERY, answer_artist, &GAME_ARTIST);
        hooked.then(|| Self { labels: SongLabels::new(FIRST_LABEL), current: None })
    }

    /// Shows a song for these radios, and the game's own texts for all others.
    pub fn show(&mut self, radios: Vec<Entity>, song: Song) {
        let Some((title, artist)) = self.labels_of(song) else { return self.show_nothing() };
        let radios = radios.iter().map(|radio| [radio.a, radio.b]).collect();
        *shown() = Shown { radios, title, artist };
    }

    pub fn show_nothing(&mut self) {
        shown().radios.clear();
    }

    fn labels_of(&mut self, song: Song) -> Option<(u32, u32)> {
        if let Some((current, title, artist)) = &self.current
            && *current == song
        {
            return Some((*title, *artist));
        }
        let (title, artist) = self.labels.take_pair();
        let artist = if song.artist.is_empty() { 0 } else { artist };
        let set = set_text(title, &song.title) && (artist == 0 || set_text(artist, &song.artist));
        self.current = set.then_some((song, title, artist));
        set.then_some((title, artist))
    }
}

fn shown() -> MutexGuard<'static, Shown> {
    SHOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Gives one of our labels its text.
pub fn set_text(label: u32, text: &str) -> bool {
    let Ok(text) = CString::new(text) else { return false };
    // SAFETY: ViceHook copies the text, which ends in a zero.
    unsafe { sys::textLabelSet(label, text.as_ptr()) != 0 }
}

fn hook(module: HMODULE, place: u64, answer: Query, original: &'static AtomicPtr<c_void>) -> bool {
    // SAFETY: ViceHook only hooks code that starts as expected, which takes what `Query` says, and
    // `original` lives as long as the hook.
    unsafe {
        sys::hookInstall(
            module.cast(),
            sys::getGameBase().byte_add(place as usize),
            answer as *mut c_void,
            original.as_ptr(),
            QUERY_START.as_ptr().cast(),
            QUERY_START.len() as i32,
        ) != 0
    }
}

unsafe extern "system" fn answer_song(radio: *const [u64; 2]) -> u32 {
    // SAFETY: the arguments are the game's own.
    unsafe { answer(radio, |shown| shown.title, &GAME_SONG) }
}

unsafe extern "system" fn answer_artist(radio: *const [u64; 2]) -> u32 {
    // SAFETY: the arguments are the game's own.
    unsafe { answer(radio, |shown| shown.artist, &GAME_ARTIST) }
}

/// # Safety
/// `radio` must be what the game passed to the query that `original` holds.
unsafe fn answer(
    radio: *const [u64; 2],
    ours: impl Fn(&Shown) -> u32,
    original: &AtomicPtr<c_void>,
) -> u32 {
    // SAFETY: a radio that is not null points at a handle, which the game's own code reads too.
    if let Some(radio) = unsafe { radio.as_ref() } {
        let shown = shown();
        let label = if shown.radios.contains(radio) { ours(&shown) } else { 0 };
        if label != 0 {
            return label;
        }
    }
    let original = original.load(Ordering::Acquire);
    if original.is_null() {
        return 0;
    }
    // SAFETY: ViceHook set it to call the game's code as it was, with the game's own argument.
    unsafe { std::mem::transmute::<*mut c_void, Query>(original)(radio) }
}
