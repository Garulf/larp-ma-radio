// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes which code touches a place in memory, through the processor's debug registers.

use crate::log;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use vicehook::sys;
use windows_sys::Win32::Foundation::{CloseHandle, EXCEPTION_SINGLE_STEP};
use windows_sys::Win32::System::Diagnostics::Debug::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Threading::*;

const SECONDS: u32 = 6;
const CALLERS: usize = 14;
const EIGHT_BYTES: u64 = 0b10 << 18;
const ON_WRITE: u64 = 0b01 << 16;
const ON_ACCESS: u64 = 0b11 << 16;
const CONTINUE_EXECUTION: i32 = -1;
const CONTINUE_SEARCH: i32 = 0;

struct Touch {
    times: u32,
    callers: [u64; CALLERS],
    registers: [u64; 8],
    value: u64,
}

#[repr(align(16))]
struct Aligned(CONTEXT);

static TOUCHES: Mutex<BTreeMap<u64, Touch>> = Mutex::new(BTreeMap::new());
static HANDLING: AtomicBool = AtomicBool::new(false);
static WATCHED: AtomicU64 = AtomicU64::new(0);

unsafe extern "system" fn touched(info: *mut EXCEPTION_POINTERS) -> i32 {
    // SAFETY: Windows hands over valid pointers, and the watched place was read before.
    unsafe {
        let record = &*(*info).ExceptionRecord;
        let context = &mut *(*info).ContextRecord;
        let watched = WATCHED.load(Ordering::Acquire);
        // Wine leaves Dr6 empty here. Nothing else steps through the game, so every step is ours.
        if record.ExceptionCode != EXCEPTION_SINGLE_STEP {
            return CONTINUE_SEARCH;
        }
        context.Dr6 = 0;
        if watched == 0 {
            context.Dr7 = 0;
            return CONTINUE_EXECUTION;
        }
        if let Ok(mut touches) = TOUCHES.try_lock() {
            let value = std::ptr::read_unaligned(watched as *const u64);
            let c = &*context;
            let touch = touches.entry(c.Rip).or_insert_with(|| {
                let mut callers = [0u64; CALLERS];
                RtlCaptureStackBackTrace(
                    0,
                    CALLERS as u32,
                    callers.as_mut_ptr().cast(),
                    std::ptr::null_mut(),
                );
                let registers = [c.Rax, c.Rbx, c.Rcx, c.Rdx, c.Rsi, c.Rdi, c.R8, c.R9];
                Touch { times: 0, callers, registers, value }
            });
            touch.times += 1;
        }
        CONTINUE_EXECUTION
    }
}

/// `request` is an address and `w` for writes only or `rw` for reads too.
pub fn watch(request: &str) {
    let Some((place, kind)) = request.split_once(' ') else { return log("watch what?") };
    let Ok(place) = u64::from_str_radix(place, 16) else { return log("not an address") };
    let kind = if kind == "w" { ON_WRITE } else { ON_ACCESS };
    if !HANDLING.swap(true, Ordering::AcqRel) {
        // SAFETY: the handler stays, since this module is never unloaded once it has run.
        unsafe { AddVectoredExceptionHandler(1, Some(touched)) };
        crate::radios::own_module();
    }
    TOUCHES.lock().unwrap().clear();
    WATCHED.store(place, Ordering::Release);
    let threads = set_on_all_threads(place, 1 | kind | EIGHT_BYTES);
    log(&format!("watching {place:#x} on {threads} threads"));
    vicehook::wait(SECONDS * 1000);
    set_on_all_threads(0, 0);
    WATCHED.store(0, Ordering::Release);
    // SAFETY: a plain query of ViceHook.
    let base = unsafe { sys::getGameBase() } as u64;
    let touches = TOUCHES.lock().unwrap();
    for (place, touch) in touches.iter() {
        let Touch { times, callers, registers, value } = touch;
        let callers = callers.map(|caller| format!("{:x}", caller.wrapping_sub(base))).join(" ");
        let registers = registers.map(|register| format!("{register:x}")).join(" ");
        log(&format!(
            "touched by {:x} x{times}, value {value:x}, registers {registers}, from {callers}",
            place.wrapping_sub(base)
        ));
    }
    log(&format!("watched: {} places in the code", touches.len()));
}

fn set_on_all_threads(place: u64, control: u64) -> u32 {
    let mut set = 0;
    // SAFETY: every handle is checked and closed, and each thread is resumed after its debug
    // registers, which nothing else uses, are set.
    unsafe {
        let (process, own) = (GetCurrentProcessId(), GetCurrentThreadId());
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        let mut entry =
            THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(list, &mut entry);
        while more != 0 {
            if entry.th32OwnerProcessID == process && entry.th32ThreadID != own {
                let access = THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME;
                let thread = OpenThread(access, 0, entry.th32ThreadID);
                if !thread.is_null() {
                    let mut context = Aligned(std::mem::zeroed());
                    context.0.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
                    SuspendThread(thread);
                    if GetThreadContext(thread, &mut context.0) != 0 {
                        context.0.Dr0 = place;
                        context.0.Dr6 = 0;
                        context.0.Dr7 = control;
                        set += SetThreadContext(thread, &context.0).cast_unsigned();
                    }
                    ResumeThread(thread);
                    CloseHandle(thread);
                }
            }
            more = Thread32Next(list, &mut entry);
        }
        CloseHandle(list);
    }
    set
}
