//! Proxy `dinput8.dll` that loads into the original `SR2_pc.exe`.
//!
//! Forwards `DirectInput8Create` to the system DLL. The game's first call to it
//! happens after SteamStub has decrypted `.text`, so that is where detours go in
//! (patching in `DllMain` would be overwritten by the decryption).

#![cfg(all(windows, target_arch = "x86"))]

use std::ffi::c_void;
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HINSTANCE, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress, LoadLibraryA};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryA;
use windows_sys::Win32::System::SystemServices::{DLL_PROCESS_ATTACH, DLL_PROCESS_DETACH};

#[cfg(feature = "caller-survey")]
mod caller_targets;
#[cfg(feature = "caller-survey")]
mod callers;
mod actions;
mod controls;
mod controls_layout;
mod crash;
mod detour;
mod display;
mod frame;
mod intro;
mod gfx_cmd;
mod hddio;
mod hooks;
mod input;
mod lua_bindings;
mod mempool;
mod menu;
mod overlay;
mod missionlog;
mod port_bindings2;
mod port_humans2;
mod port_render;
mod port_sim_leaves;
mod port_weapons_audio;
mod port_human_states;
mod port_ai;
mod port_render_func;
mod port_effects;
mod port_nav;
mod port_net;
mod port_leaves;
mod port_leaves_fp;
mod port_registrars;
mod port_big;
mod port_bindings3;
mod port_tables;
mod port_frame2;
mod port_vint2;
mod port_bindings4;
mod port_activities;
mod port_activities2;
mod port_cutscene;
mod port_camanim;
mod port_weather;
mod port_bindings5;
mod port_physics;
mod port_render2;
mod port_shops;
mod port_hot57a;
mod port_hot57b;
mod port_render3;
mod port_frame3;
mod port_weather2;
mod port_cutscene2;
mod port_tod_lights;
mod port_cutscene_load;
mod port_hot60;
mod port_nav2;
mod port_render4;
mod port_frame4;
mod port_small_a;
mod port_small_b;
mod port_small_c;
mod port_small_vint;
mod port_small_data;
mod port_small_game;
mod port_h1;
mod port_h2;
mod port_h3;
mod port_h4;
mod port_s1;
mod port_s2;
mod port_s3;
mod port_s4;
mod port_h5;
mod port_h6;
mod port_h7;
mod port_h8;
mod port_s5;
mod port_s6;
mod port_s7;
mod port_s8;
mod port_p1;
mod port_p2;
mod port_p3;
mod port_p4;
mod port_p5;
mod port_p6;
mod port_p7;
mod port_p8;
mod port_q1;
mod port_q2;
mod port_q3;
mod port_q4;
mod port_q5;
mod port_q6;
mod port_q7;
mod port_q8;
mod port_r1;
mod port_r2;
mod port_r3;
mod port_r4;
mod port_r5;
mod port_r6;
mod port_t1;
mod port_t2;
mod port_t3;
mod port_t4;
mod port_t5;
mod port_t6;
mod port_t7;
mod port_u1;
mod port_u2;
mod port_u3;
mod port_u4;
mod port_u5;
mod port_u6;
mod port_u7;
mod port_u8;
mod port_u9;
mod port_u10;
mod port_u11;
mod port_u12;
mod twins;
mod shops_data;
mod shops_menu;
mod twins_table;
mod port_sim_humans;
mod port_states;
mod port_vehicles;
mod portlib;
pub mod registry;
mod render;
mod rsched;
mod streamman;
mod teleport;
mod texguard;
mod vint_lua;
#[allow(dead_code)] // enabled by hand when surveying a class family
mod survey;

/// Image base the original exe was linked at (no ASLR expected; verified at attach).
const SR2_IMAGE_BASE: usize = 0x0040_0000;

pub fn log(msg: &str) {
    if registry::active() {
        return;
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open("sr2-hook.log") {
        let _ = writeln!(f, "{msg}");
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllMain(_module: HINSTANCE, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == DLL_PROCESS_DETACH {
        // The game is closing: write the mission log's open section.
        missionlog::flush("game exit");
    }
    if reason == DLL_PROCESS_ATTACH {
        let base = unsafe { GetModuleHandleA(std::ptr::null()) } as usize;
        log(&format!("sr2-hook attached, exe base {base:#x}"));
        if base != SR2_IMAGE_BASE {
            log("warning: exe is not at its preferred base; hooks will be disabled");
        } else {
            display::early();
            // Starts once the loader lock is released, racing SteamStub's decryption.
            std::thread::spawn(hooks::install_early);
        }
    }
    1
}

type DirectInput8CreateFn =
    unsafe extern "system" fn(HINSTANCE, u32, *const c_void, *mut *mut c_void, *mut c_void) -> i32;

fn real_dinput8() -> Option<DirectInput8CreateFn> {
    static REAL: OnceLock<Option<usize>> = OnceLock::new();
    let addr = *REAL.get_or_init(|| unsafe {
        let mut buf = [0u8; 260];
        let n = GetSystemDirectoryA(buf.as_mut_ptr(), buf.len() as u32) as usize;
        if n == 0 || n + 14 > buf.len() {
            return None;
        }
        buf[n..n + 13].copy_from_slice(b"\\dinput8.dll\0");
        let module: HMODULE = LoadLibraryA(buf.as_ptr());
        if module.is_null() {
            return None;
        }
        GetProcAddress(module, c"DirectInput8Create".as_ptr().cast()).map(|f| f as usize)
    });
    addr.map(|a| unsafe { std::mem::transmute::<usize, DirectInput8CreateFn>(a) })
}

#[unsafe(no_mangle)]
unsafe extern "system" fn DirectInput8Create(
    hinst: HINSTANCE,
    version: u32,
    riid: *const c_void,
    out: *mut *mut c_void,
    outer: *mut c_void,
) -> i32 {
    const E_FAIL: i32 = 0x8000_4005_u32 as i32;
    if unsafe { GetModuleHandleA(std::ptr::null()) } as usize == SR2_IMAGE_BASE {
        hooks::install_all();
    }
    match real_dinput8() {
        Some(f) => unsafe { f(hinst, version, riid, out, outer) },
        None => {
            log("failed to load system dinput8.dll");
            E_FAIL
        }
    }
}
