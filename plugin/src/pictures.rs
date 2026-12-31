// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures of our own among those of the game's interface. The game asks by a picture's key whether
//! it is loaded, how large it is and then for the picture itself. For a key of ours it gets one made
//! from our pixels. All its own pictures stay as they are.

use crate::hook::Original;
use crate::live_game::read_memory;
use larp_ma_radio::artwork::{DESCRIPTION, SIDE};
use larp_ma_radio::signatures::{
    CREATE_TEXTURE, PICTURE_FROM_TEXTURE, PICTURE_LOADED, PICTURE_SIZE, PIXEL_MEMORY, STORE_PICTURE,
};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use vicehook::sys;
use windows_sys::Win32::Foundation::HMODULE;

/// The game's keys are spread evenly over 64 bits, so that none is likely to be near this.
const FIRST_KEY: u64 = 0x4d41_5250_4943_0001;

/// Where the source keeps what makes its pictures.
const PICTURE_MAKER: usize = 0x18;
/// Where a request says what the picture is for.
const PURPOSE: usize = 0x10;
/// Where a part of the interface keeps the key of the picture it waits for.
const AWAITED: usize = 0x08;

type StorePicture =
    unsafe extern "system" fn(*const u8, *const u8, u64, *const [f32; 4]) -> *mut c_void;
type PictureLoaded = unsafe extern "system" fn(*const u8) -> u32;
type PictureSize = unsafe extern "system" fn(*mut [f32; 2], u64);
type PictureFromTexture = unsafe extern "system" fn(
    maker: u64,
    texture: u64,
    fallback: u32,
    purpose: u32,
    flags: u32,
    key: u64,
    area: *const [f32; 4],
) -> *mut c_void;
type PixelMemory = unsafe extern "system" fn(size: u64, kind: u8) -> *mut u8;
type CreateTexture = unsafe extern "system" fn(
    owner: u64,
    description: *const [u8; 14],
    cpu: u8,
    mapping: u32,
    content: *const Content,
    bind: u32,
    gpu: u8,
    clear: *const [u8; 16],
    packed: u64,
    existing: u64,
) -> u64;

/// Where the pixels of a new texture are.
#[repr(C)]
#[derive(Default)]
struct Content {
    unused: [u64; 2],
    pixels: u64,
    size: u64,
    rest: [u64; 2],
}

enum Picture {
    Pixels(Vec<u8>),
    /// The game's object, which stays for as long as the game runs. 0 if it could not be made.
    Texture(u64),
}

static READY: AtomicBool = AtomicBool::new(false);
static PICTURES: Mutex<Vec<Picture>> = Mutex::new(Vec::new());
static STORE: Original = Original::new();
static LOADED: Original = Original::new();
static SIZE: Original = Original::new();

/// Lets the game find our pictures, if its code is as expected.
pub fn attach(module: HMODULE) -> bool {
    let base = base();
    let called = [PICTURE_FROM_TEXTURE, PIXEL_MEMORY, CREATE_TEXTURE];
    let ready = called.iter().all(|function| function.is_there(read_memory, base))
        // SAFETY: each of ours takes and gives what the type of the game's function says.
        && unsafe {
            crate::hook::attach(
                module,
                [
                    (&STORE, STORE_PICTURE, store_picture as *const c_void),
                    (&SIZE, PICTURE_SIZE, picture_size as *const c_void),
                    (&LOADED, PICTURE_LOADED, picture_loaded as *const c_void),
                ],
            )
        };
    READY.store(ready, Ordering::Release);
    ready
}

/// Adds a picture as `artwork::prepare` makes it, and gives its key.
pub fn add(pixels: Vec<u8>) -> u64 {
    let mut pictures = PICTURES.lock().unwrap_or_else(PoisonError::into_inner);
    pictures.push(Picture::Pixels(pixels));
    FIRST_KEY + (pictures.len() - 1) as u64
}

fn base() -> u64 {
    // SAFETY: a plain query of ViceHook.
    unsafe { sys::getGameBase() as u64 }
}

unsafe extern "system" fn store_picture(
    source: *const u8,
    request: *const u8,
    key: u64,
    area: *const [f32; 4],
) -> *mut c_void {
    if let Some(texture) = texture_of(key) {
        // SAFETY: the game calls this with its own source and request, from which its code reads
        // the same places. `attach` checked the function.
        return unsafe {
            let make: PictureFromTexture = std::mem::transmute(base() + PICTURE_FROM_TEXTURE.place);
            let maker = source.add(PICTURE_MAKER).cast::<u64>().read();
            let purpose = request.add(PURPOSE).cast::<u32>().read();
            let area = area.read_unaligned();
            // Without a key the game does not try to stream it.
            make(maker, texture, 0, purpose, 0x3f_ffff, 0, &area)
        };
    }
    let Some(original) = STORE.get() else { return std::ptr::null_mut() };
    // SAFETY: this is the game's function as it was, with the game's own arguments.
    unsafe {
        std::mem::transmute::<*mut c_void, StorePicture>(original)(source, request, key, area)
    }
}

unsafe extern "system" fn picture_loaded(waiting: *const u8) -> u32 {
    // SAFETY: the game's own code reads the key from the same place.
    let key = unsafe { waiting.add(AWAITED).cast::<u64>().read() };
    if texture_of(key).is_some() {
        return 1;
    }
    let Some(original) = LOADED.get() else { return 0 };
    // SAFETY: this is the game's function as it was, with the game's own argument.
    unsafe { std::mem::transmute::<*mut c_void, PictureLoaded>(original)(waiting) }
}

unsafe extern "system" fn picture_size(size: *mut [f32; 2], key: u64) {
    if texture_of(key).is_some() {
        // SAFETY: the game passes the place for its answer.
        return unsafe { size.write_unaligned([SIDE as f32; 2]) };
    }
    if let Some(original) = SIZE.get() {
        // SAFETY: this is the game's function as it was, with the game's own arguments.
        unsafe { std::mem::transmute::<*mut c_void, PictureSize>(original)(size, key) }
    }
}

/// The texture for a key of ours, which is made when it is first asked for.
fn texture_of(key: u64) -> Option<u64> {
    let index = usize::try_from(key.checked_sub(FIRST_KEY)?).ok()?;
    if !READY.load(Ordering::Acquire) {
        return None;
    }
    let mut pictures = PICTURES.lock().unwrap_or_else(PoisonError::into_inner);
    let picture = pictures.get_mut(index)?;
    if let Picture::Pixels(pixels) = picture {
        *picture = Picture::Texture(make_texture(pixels));
    }
    match picture {
        Picture::Texture(texture) if *texture != 0 => Some(*texture),
        _ => None,
    }
}

fn make_texture(pixels: &[u8]) -> u64 {
    const GRAPHICS: u8 = 3;
    const FIXED: u32 = 2;
    const READ_BY_SHADERS: u32 = 8;
    // SAFETY: `attach` checked both functions, which the game calls in this way for the pictures it
    // downloads. The memory has room for the pixels and is never given back.
    unsafe {
        let pixel_memory: PixelMemory = std::mem::transmute(base() + PIXEL_MEMORY.place);
        let create: CreateTexture = std::mem::transmute(base() + CREATE_TEXTURE.place);
        let memory = pixel_memory(pixels.len() as u64, GRAPHICS);
        if memory.is_null() {
            return 0;
        }
        memory.copy_from_nonoverlapping(pixels.as_ptr(), pixels.len());
        let content =
            Content { pixels: memory as u64, size: pixels.len() as u64, ..Content::default() };
        create(0, &DESCRIPTION, 1, FIXED, &content, READ_BY_SHADERS, 0, &[0; 16], 0, 0)
    }
}
