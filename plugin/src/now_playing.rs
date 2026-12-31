// SPDX-License-Identifier: GPL-3.0-or-later
//! The song and artist under a station's name. The game asks for the two texts of the radio in a
//! car, in the player's ears or in an object, and for one on our station it gets ours. It would
//! name the music that it plays there itself.

use crate::hook::Original;
use crate::{podcast_calls, radios};
use larp_ma_radio::podcasts;
use larp_ma_radio::signatures::{ARTIST_QUERY, SONG_QUERY};
use larp_ma_radio::song::{Song, SongLabels};
use std::ffi::{CString, c_void};
use std::ops::Range;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use vicehook::{Entity, sys};
use windows_sys::Win32::Foundation::HMODULE;

const FIRST_LABEL: u32 = 0x4d41_5331;
const NO_LABEL: u32 = 0;

type Query = unsafe extern "system" fn(*const [u64; 2]) -> u32;

/// The labels of the texts, and the radios they belong to.
struct Shown {
    radios: Vec<[u64; 2]>,
    title: u32,
    artist: u32,
}

static SHOWN: Mutex<Shown> =
    Mutex::new(Shown { radios: Vec::new(), title: NO_LABEL, artist: NO_LABEL });
/// The keys of our stations.
static OURS: OnceLock<Range<u32>> = OnceLock::new();
static GAME_SONG: Original = Original::new();
static GAME_ARTIST: Original = Original::new();

pub struct NowPlaying {
    labels: SongLabels,
    current: Option<(Song, u32, u32)>,
}

impl NowPlaying {
    /// Puts our answers in front of the game's own, if the game's code is as expected. `ours` are
    /// the keys of our stations.
    pub fn attach(module: HMODULE, ours: Range<u32>) -> Option<Self> {
        // SAFETY: both of ours take and give what `Query` says, as the game's do.
        let hooked = unsafe {
            crate::hook::attach(
                module,
                [
                    (&GAME_SONG, SONG_QUERY, answer_song as *const c_void),
                    (&GAME_ARTIST, ARTIST_QUERY, answer_artist as *const c_void),
                ],
            )
        };
        if !hooked {
            return None;
        }
        OURS.set(ours).ok()?;
        Some(Self { labels: SongLabels::new(FIRST_LABEL), current: None })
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
        let artist = if song.artist.is_empty() { NO_LABEL } else { artist };
        let set =
            set_text(title, &song.title) && (artist == NO_LABEL || set_text(artist, &song.artist));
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

unsafe extern "system" fn answer_song(radio: *const [u64; 2]) -> u32 {
    // SAFETY: the arguments are the game's own.
    unsafe { answer(radio, |shown| shown.title, &GAME_SONG) }
}

unsafe extern "system" fn answer_artist(radio: *const [u64; 2]) -> u32 {
    // SAFETY: the arguments are the game's own.
    unsafe { answer(radio, |shown| shown.artist, &GAME_ARTIST) }
}

fn is_on_ours(radio: &[u64; 2]) -> bool {
    // SAFETY: a plain query of ViceHook.
    let base = unsafe { sys::getGameBase() as u64 };
    match radios::station_of(base, radio) {
        podcasts::STATION => podcast_calls::is_ours_on(),
        key => OURS.get().is_some_and(|ours| ours.contains(&key)),
    }
}

/// # Safety
/// `radio` must be what the game passed to the query that `original` holds.
unsafe fn answer(radio: *const [u64; 2], ours: impl Fn(&Shown) -> u32, original: &Original) -> u32 {
    // SAFETY: a radio that is not null points at a handle, which the game's own code reads too.
    if let Some(radio) = unsafe { radio.as_ref() } {
        let shown = shown();
        if shown.radios.contains(radio) {
            return ours(&shown);
        }
        drop(shown);
        if is_on_ours(radio) {
            return NO_LABEL;
        }
    }
    let Some(original) = original.get() else { return 0 };
    // SAFETY: ViceHook set it to call the game's code as it was, with the game's own argument.
    unsafe { std::mem::transmute::<*mut c_void, Query>(original)(radio) }
}
