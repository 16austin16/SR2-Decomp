//! Skip the THQ and Volition logo movies at startup.
//!
//! Both logos open through `cutscene_bink_open_movie` (0x6889C0), which calls the `BinkOpen` import
//! (IAT cell 0xDB83F8). When `BinkOpen` returns 0 the game prints "bink_open_movie" and moves on
//! exactly as if the file were missing: the THQ path (0x73BCB0) jumps to the movie cleanup, and the
//! Volition path (0x73BE60) calls the cleanup and sets the startup state to 2. So the wrapper fails
//! the open for the two logo files only; every other movie (cutscenes, tutorials) opens normally.
//!
//! On by default. `intro_logos = play` in sr2-hook.ini turns it off.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

use crate::log;

const BINK_OPEN_IAT: usize = 0x00DB_83F8;
static REAL_BINK_OPEN: AtomicUsize = AtomicUsize::new(0);

type BinkOpenFn = unsafe extern "system" fn(*const u8, u32) -> usize;
type BinkHookFn = unsafe extern "system" fn(*const u8, u32) -> usize;

fn skip_enabled() -> bool {
    let text = std::fs::read_to_string("sr2-hook.ini").unwrap_or_default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if let Some((k, v)) = line.split_once('=') {
            if k.trim().eq_ignore_ascii_case("intro_logos") {
                return !v.trim().eq_ignore_ascii_case("play");
            }
        }
    }
    true
}

unsafe fn is_logo(name: *const u8) -> bool {
    if name.is_null() {
        return false;
    }
    let s = unsafe { std::ffi::CStr::from_ptr(name.cast()) }.to_bytes().to_ascii_lowercase();
    s.ends_with(b"logo_thq_hd.bik") || s.ends_with(b"logo_volition_hd.bik")
}

unsafe extern "system" fn bink_open_hook(name: *const u8, flags: u32) -> usize {
    if unsafe { is_logo(name) } {
        log("intro: skipped a logo movie");
        return 0;
    }
    let real: BinkOpenFn = unsafe { std::mem::transmute(REAL_BINK_OPEN.load(Ordering::Relaxed)) };
    unsafe { real(name, flags) }
}

/// Redirect the `BinkOpen` import. Called once from hooks::install_all.
pub fn install() {
    if !skip_enabled() {
        log("intro: logo movies play (intro_logos = play)");
        return;
    }
    unsafe {
        let cell = BINK_OPEN_IAT as *mut usize;
        let real = cell.read_volatile();
        if real == 0 || real == bink_open_hook as BinkHookFn as usize {
            log("intro: BinkOpen import not resolved; logos not skipped");
            return;
        }
        REAL_BINK_OPEN.store(real, Ordering::Relaxed);
        let mut old = 0u32;
        if VirtualProtect(cell as *const c_void, 4, PAGE_READWRITE, &mut old) == 0 {
            log("intro: VirtualProtect failed; logos not skipped");
            return;
        }
        cell.write_volatile(bink_open_hook as BinkHookFn as usize);
        VirtualProtect(cell as *const c_void, 4, old, &mut old);
    }
    log("intro: logo movies will be skipped (intro_logos = play in sr2-hook.ini to keep them)");
}
