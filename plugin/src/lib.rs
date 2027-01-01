// SPDX-License-Identifier: GPL-3.0-or-later
#[cfg(windows)]
mod carrier;
#[cfg(windows)]
mod hook;
#[cfg(any(windows, test))]
mod install;
#[cfg(windows)]
mod live_game;
#[cfg(windows)]
mod now_playing;
#[cfg(windows)]
mod pictures;
#[cfg(windows)]
mod plugin;
#[cfg(windows)]
mod podcast_calls;
#[cfg(windows)]
mod podcast_list;
#[cfg(windows)]
mod radios;
#[cfg(windows)]
mod script_call;
#[cfg(windows)]
mod wheel_look;
#[cfg(windows)]
mod wheel_slots;
