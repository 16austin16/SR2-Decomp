//! Shared helpers for the ported game functions: raw memory access, calling the game's
//! functions with their LTCG register conventions, the two circular-list walk shapes, and the
//! naked thunks that keep ECX / EDX around a Rust body (callers of LTCG leaf functions may keep
//! live values there).
//!
//! Conventions used throughout the ports:
//! - `call_regs(f, eax, ecx, edx, esi, edi, &[stack args...])` calls a game function with those
//!   registers set and the arguments pushed cdecl (last pushed first). For a stdcall callee that
//!   pops its own arguments, pass them the same way; `call_regs` restores ESP itself.
//! - Functions that return on the x87 stack: `call_f32`.
//! - The game runs the x87 at 53-bit precision, so f64 arithmetic reproduces it; every `fstp
//!   dword` round trip in the original is an `as f32` here.
//! - A port is pinned to the original's whole body with `detour::replace(addr, &BODY, thunk)`, so
//!   a different build leaves the game untouched.

#![allow(dead_code, unused_macros, unused_imports)]

pub(crate) use crate::gfx_cmd::call_regs;

pub(crate) unsafe fn rd(p: usize) -> u32 {
    unsafe { *(p as *const u32) }
}

pub(crate) unsafe fn rb(p: usize) -> u8 {
    unsafe { *(p as *const u8) }
}

pub(crate) unsafe fn rf(p: usize) -> f32 {
    unsafe { *(p as *const f32) }
}

pub(crate) unsafe fn wd(p: usize, v: u32) {
    unsafe { *(p as *mut u32) = v }
}

pub(crate) unsafe fn wb(p: usize, v: u8) {
    unsafe { *(p as *mut u8) = v }
}

pub(crate) unsafe fn wf(p: usize, v: f32) {
    unsafe { *(p as *mut f32) = v }
}

/// A volatile byte read, for flags another thread writes.
pub(crate) unsafe fn vb(p: usize) -> u8 {
    unsafe { std::ptr::read_volatile(p as *const u8) }
}

pub(crate) unsafe fn copy_dwords(dst: usize, src: usize, n: usize) {
    unsafe { std::ptr::copy(src as *const u32, dst as *mut u32, n) }
}

/// Virtual method `slot` of `obj`.
pub(crate) unsafe fn vslot(obj: u32, slot: usize) -> usize {
    unsafe { rd(rd(obj as usize) as usize + slot * 4) as usize }
}

/// A function pointer from an import slot.
pub(crate) unsafe fn import(slot: usize) -> usize {
    unsafe { rd(slot) as usize }
}

/// Call a game function that takes nothing and returns nothing (or whose result is unused).
pub(crate) unsafe fn call(f: usize) {
    unsafe { call_regs(f, 0, 0, 0, 0, 0, &[]) };
}

pub(crate) unsafe fn calls(fs: &[usize]) {
    for &f in fs {
        unsafe { call(f) };
    }
}

/// Call a function with one cdecl f32 argument.
pub(crate) unsafe fn call_f(f: usize, v: f32) {
    unsafe { call_regs(f, 0, 0, 0, 0, 0, &[v.to_bits()]) };
}

/// Call a function that returns on the x87 stack, rounded to f32 as the callers store it.
pub(crate) unsafe fn call_f32(f: usize) -> f32 {
    let mut out = 0f32;
    unsafe {
        std::arch::asm!(
            "push edi",
            "call {f}",
            "pop edi",
            "fstp dword ptr [edi]",
            f = in(reg) f,
            in("edi") &mut out as *mut f32,
            clobber_abi("C"),
        );
    }
    out
}

/// Call a function that returns on the x87 stack, read back as f64 (no rounding).
pub(crate) unsafe fn call_f64(f: usize) -> f64 {
    let mut out = 0f64;
    unsafe {
        std::arch::asm!(
            "push edi",
            "call {f}",
            "pop edi",
            "fstp qword ptr [edi]",
            f = in(reg) f,
            in("edi") &mut out as *mut f64,
            clobber_abi("C"),
        );
    }
    out
}

/// Shape A over a circular list: `next = link != head ? link : 0`, read before the body, so the
/// body may free the node.
pub(crate) unsafe fn walk_a(head: usize, link: usize, mut body: impl FnMut(u32)) {
    unsafe {
        let mut n = rd(head);
        while n != 0 {
            let l = rd(n as usize + link);
            let next = if l != rd(head) { l } else { 0 };
            body(n);
            n = next;
        }
    }
}

/// Shape B: next read after the body, stopping at the live head. The body must not free the node.
pub(crate) unsafe fn walk_b(head: usize, link: usize, mut body: impl FnMut(u32)) {
    unsafe {
        let mut n = rd(head);
        while n != 0 {
            body(n);
            n = rd(n as usize + link);
            if n == rd(head) {
                break;
            }
        }
    }
}

/// Shape B, but stopping at the head as it was on entry (not the live head).
pub(crate) unsafe fn walk_b_fixed(head: usize, link: usize, mut body: impl FnMut(u32)) {
    unsafe {
        let h = rd(head);
        let mut n = h;
        while n != 0 {
            body(n);
            n = rd(n as usize + link);
            if n == h {
                break;
            }
        }
    }
}

/// The game-time "due" test used all over the frame loop: timestamps are ms wrapping at
/// 1,800,000,000, and a gap of 900,000,000 or more counts as wrapped. True when `t` (>= 0) has
/// been reached by `now`.
pub(crate) fn time_due(t: i32, now: i32) -> bool {
    t >= 0 && if t > now { t.wrapping_sub(now) >= 0x35A4_E900 } else { now.wrapping_sub(t) < 0x35A4_E900 }
}

/// `now + ms`, wrapped the way the game stores timestamps.
pub(crate) fn time_add(now: i32, ms: i32) -> i32 {
    let v = now.wrapping_add(ms);
    if v > 0x6B49_D200 { v - 0x6B49_D200 } else { v }
}

/// A thunk that keeps ECX / EDX around a Rust `extern "C" fn()` with no arguments. EAX carries
/// the Rust function's return value out (for `-> u32` bodies).
macro_rules! keep_ecx_edx {
    ($name:ident, $f:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            std::arch::naked_asm!("push ecx", "push edx", "call {f}", "pop edx", "pop ecx", "ret", f = sym $f)
        }
    };
}
pub(crate) use keep_ecx_edx;

/// A thunk that keeps ECX / EDX around a Rust `extern "C" fn(u32)` taking one cdecl argument.
macro_rules! keep_ecx_edx_arg1 {
    ($name:ident, $f:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            std::arch::naked_asm!(
                "push ecx",
                "push edx",
                "push dword ptr [esp + 12]",
                "call {f}",
                "add esp, 4",
                "pop edx",
                "pop ecx",
                "ret",
                f = sym $f,
            )
        }
    };
}
pub(crate) use keep_ecx_edx_arg1;

/// A thunk for a Rust `extern "C" fn(u32, u32)` taking two cdecl arguments, keeping ECX / EDX.
macro_rules! keep_ecx_edx_arg2 {
    ($name:ident, $f:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            std::arch::naked_asm!(
                "push ecx",
                "push edx",
                "push dword ptr [esp + 16]",
                "push dword ptr [esp + 16]",
                "call {f}",
                "add esp, 8",
                "pop edx",
                "pop ecx",
                "ret",
                f = sym $f,
            )
        }
    };
}
pub(crate) use keep_ecx_edx_arg2;

/// Install a port pinned to its whole original body, logging the outcome.
/// Every address replace_pinned installed, for `installed_list()`.
pub(crate) static INSTALLED: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// One log line listing every address replace_pinned installed (so docs/functions.csv can be
/// marked from what really runs).
pub(crate) fn installed_list() -> String {
    let v = INSTALLED.lock().map(|v| v.clone()).unwrap_or_default();
    let parts: Vec<String> = v.iter().map(|a| format!("{a:x}")).collect();
    format!("installed ({}): {}", parts.len(), parts.join(" "))
}

// ---- Port-entry trace (for crash reports) ---------------------------------------------------
//
// Every port installed through replace_pinned is entered through a small stub that records
// (port id, thread id) in a 256-entry ring buffer and then jumps to the port's thunk. The stub
// restores every register and the flags, so the thunk sees exactly what it saw before. On a crash
// crash.rs prints the most recent entries made by the crashing thread, newest first.

pub(crate) const TRACE_LEN: usize = 256;
pub(crate) static TRACE_IDX: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// (port id + 1, thread id); 0 = empty.
pub(crate) static mut TRACE_RING: [[u32; 2]; TRACE_LEN] = [[0; 2]; TRACE_LEN];
/// Port id -> (name, original address).
pub(crate) static TRACE_NAMES: std::sync::Mutex<Vec<(String, usize)>> = std::sync::Mutex::new(Vec::new());
static TRACE_ARENA: std::sync::Mutex<(usize, usize)> = std::sync::Mutex::new((0, 0));

/// Build the recording stub for port `id` that ends in `jmp thunk`; returns its address, or the
/// thunk itself if no memory could be had.
fn trace_stub(id: u32, thunk: usize) -> usize {
    const SLOT: usize = 64;
    let Ok(mut a) = TRACE_ARENA.lock() else { return thunk };
    if a.0 == 0 || a.1 + SLOT > 0x10000 {
        let p = unsafe {
            windows_sys::Win32::System::Memory::VirtualAlloc(
                std::ptr::null(),
                0x10000,
                windows_sys::Win32::System::Memory::MEM_COMMIT | windows_sys::Win32::System::Memory::MEM_RESERVE,
                windows_sys::Win32::System::Memory::PAGE_EXECUTE_READWRITE,
            )
        } as usize;
        if p == 0 {
            return thunk;
        }
        *a = (p, 0);
    }
    let at = a.0 + a.1;
    a.1 += SLOT;
    let idx = &TRACE_IDX as *const _ as u32;
    let ring = std::ptr::addr_of!(TRACE_RING) as u32;
    let mut c: Vec<u8> = Vec::with_capacity(SLOT);
    c.extend([0x9C, 0x50, 0x51]); // pushfd; push eax; push ecx
    c.extend([0xB8, 1, 0, 0, 0]); // mov eax, 1
    c.extend([0xF0, 0x0F, 0xC1, 0x05]); // lock xadd [idx], eax
    c.extend(idx.to_le_bytes());
    c.extend([0x25]); // and eax, TRACE_LEN-1
    c.extend(((TRACE_LEN - 1) as u32).to_le_bytes());
    c.extend([0xB9]); // mov ecx, id+1
    c.extend((id + 1).to_le_bytes());
    c.extend([0x89, 0x0C, 0xC5]); // mov [ring + eax*8], ecx
    c.extend(ring.to_le_bytes());
    c.extend([0x64, 0x8B, 0x0D, 0x24, 0, 0, 0]); // mov ecx, fs:[0x24] (thread id)
    c.extend([0x89, 0x0C, 0xC5]); // mov [ring + 4 + eax*8], ecx
    c.extend((ring + 4).to_le_bytes());
    c.extend([0x59, 0x58, 0x9D]); // pop ecx; pop eax; popfd
    let jmp_at = at + c.len();
    c.push(0xE9); // jmp thunk
    c.extend((thunk.wrapping_sub(jmp_at + 5) as u32).to_le_bytes());
    debug_assert!(c.len() <= SLOT);
    unsafe { std::ptr::copy_nonoverlapping(c.as_ptr(), at as *mut u8, c.len()) };
    at
}

/// Every installed port: original address -> (name, pinned original body, thunk). twins.rs uses it
/// to point identical copies of a ported function at the same thunk.
pub(crate) static PINNED: std::sync::Mutex<std::collections::BTreeMap<usize, (String, Vec<u8>, usize)>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Ports that broke the game in a play test and stay off until fixed (see docs/skipped_ports.md).
pub(crate) const EXCLUDED: &[(usize, &str)] = &[
    (0xBF65F0, "aabb_point_dist_sq_x87: crashed loading a save (jumped to a float), 2026-11-26"),
    (0xBB8A10, "hkvector4_equal_store: crashed in the Havok contact solver, 2026-11-26"),
    (0x72A100, "hkvector4_less_store: crashed in the Havok contact solver, 2026-11-26"),
    (0x5B3E20, "sewage_info::load_from_table: crashed loading activities, 2026-11-28"),


    (0x5C7A10, "fuzz_crime_purse_snatch::enter_state3 (q2): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0x5C80A0, "fuzz_crime_slow_driver::update (q2): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0x5C8260, "fuzz_crime_dui::enter_state3 (q2): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0x5D2D80, "fuzz_crime_street_racing::update (q2): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0x6AFDA0, "allocator<>::init_6 (q2): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0x850940, "allocator<>::init_33 (q3): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0xA67D40, "allocator<>::init_75 (q4): FAIL (regs) on the coordinator re-judge, 2026-11-28"),
    (0xADD580, "allocator<>::init_84 (q4): FAIL (regs) on the coordinator re-judge, 2026-11-28"),

    (0x7FE830, "orientation_heading_compressor::vf3 (p6): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8595C0, "npc_orientation_quaternion_compressor::vf3 (p6): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0x859B60, "blocking_animation_compressor_partial::vf3 (p6): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8CE420, "gamespy_atlas_module::vf5 (p7): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8D1070, "gamespy_presence_module::vf5 (p7): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8D18E0, "gamespy_sake_module::vf5 (p7): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8D18F0, "gamespy_sake_module::vf4 (p7): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0xA6C0F0, "script_trigger::vf9_atb4 (p7): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0x88DB90, "allocator<>::init_default_pool_68 (q4): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0xA6E7E0, "allocator<>::init_default_pool_77 (q4): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0xB7DF20, "allocator<>::init_default_pool_88 (q4): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0x6F4550, "vehicle_physics_body_wake_and_call_vf10 (q8): ends in a tail jmp and FAILs the judge's tail-call argument check (0x6F4550 crashed a mission), 2026-11-28"),
    (0x554E20, "garage_exit_tutorial: FAILs the judge (regs, calls); in the garage set bisected 2026-11-29"),
    (0x5D4780, "fuzz_crime_roid_dealer::init: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x53BE30, "game_mode_activity_time_step: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x5C6E30, "fuzz_crime_public_indecency::vf4: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x64C410, "fraud_level_instance::load_from_table: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x53BCA0, "game_mode_activity_frame: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x53C4D0, "activity_current_type: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x6CB890, "act_show_vehicle: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x5E6DF0, "activity_hud_markers_apply: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x4375B0, "ai_order_set_action: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4525E0, "ai_scheduled_tasks_expire: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x452820, "ai_scheduled_tasks_tick: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x42FA40, "ai_order_k0e_net_read: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47A4A0, "audio_play_music_cue: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47F880, "audio_voice_prepare: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47CDB0, "audio_voice_slot_alloc: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47F4B0, "audio_voice_start: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x454530, "ai_order_k13_net_read: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x499480, "fn_00499480: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4A0BC0, "camera_shake_from_world_point: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4969B0, "fn_004969b0: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x462CD0, "ai_order_k20_on_event: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49F320, "camera_script_build_track: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5510, "city_instance_submit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B68D0, "city_instance_batch_begin: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47FBA0, "audio_voice_start_2d_channel: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x481D20, "audio_cue_table_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4CF840, "weather_rain_effects_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D4480, "ambient_override_approach: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4DDA50, "weather_tod_segments_select: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E0470, "tod_ambient_colors_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E2D80, "tod_sun_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x479B60, "audio_play_foley_cue: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47C740, "audio_voice_slot_fade_out: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x489CC0, "vehicle_siren_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x496BE0, "fn_00496be0: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x499B50, "camera_follow_compute_desired_position: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49D7A0, "fn_0049d7a0: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4AAC40, "chunk_effects_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5A20, "city_instance_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B6A20, "city_chunk_tree_cull_frustum: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x499190, "fn_00499190: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4802D0, "audio_voice_set_3d_position: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49AE60, "fn_0049ae60: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x498D40, "fn_00498d40: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5110, "tod_zone_fade_step_vec3: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5FF0, "city_view_chunk_instances_cull: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x492DF0, "camera_cut: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x497220, "camera_follow_vehicle_chase_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E0CA0, "tod_misc_params_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E3230, "sky_weather_params_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47B0B0, "audio_play_voice_line: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4932F0, "camera_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x497A20, "fn_00497a20: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4A01B0, "camera_shake_apply: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B74D0, "city_submit_chunk_extras: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4C5180, "glare_occlusion_query_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D1D50, "vehicle_attached_effects_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D7160, "sky_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E2380, "tod_lighting_colors_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4FB160, "player_controls_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x505480, "effect_object_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4CA750, "light_modifiers_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D9F20, "world_lighting_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E19E0, "tod_light_block_b_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B4EF0, "tod_zone_fade_step_f32: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5C40, "city_cull_chunk_instances: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B6B60, "city_chunk_tree_cull_frustum_dual: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5CE0, "city_cull_chunk_instances_split: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B6CC0, "city_chunk_tree_cull_view_bounds: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E11E0, "tod_fog_distances_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E3A10, "sky_param_weather_blend_b: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x50F880, "effect_instance_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x52A710, "render_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x565B30, "pushback_phone_call_hud_text: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D7E20, "sky_render_params_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x687B40, "cheats_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E2860, "tod_lighting_scalars_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x530270, "frustum_test_aabb: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4DE770, "weather_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E0D70, "tod_fog_color_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E3880, "sky_param_weather_blend_a: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4CD640, "rain_shelter_raycast_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4DF0C0, "weather_ambients_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E2AA0, "tod_lighting_ambient_scalars_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x5250E0, "game_render_func: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x523FF0, "game_time_of_day_fraction: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x530450, "view_bounds_visible: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x5735A0, "guardian_angel_state_step: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x606A30, "driveby_diversion_type_info::on_human_killed: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6C24E0, "cutscene_shot_place_characters: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6C8130, "cutscene_shot_start: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x69A440, "rich_presence_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x68E560, "gameplay_exit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x56BD60, "septic_decals_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x68DE50, "gameplay_enter: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x5DDA00, "fight_club_is_fighter_handle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6FA330, "physics_raycast: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6FCC20, "physics_body_point_velocity: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x793A40, "hud_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6A5BB0, "mission_fail_flow_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6D76D0, "cutscene_shotfn_spawning_remove_all: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6FA820, "physics_linear_cast: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x73B520, "loading_exit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7FC930, "net_clock_advance: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x704A90, "physics_shape_collect_mesh: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8067D0, "net_object_send_new_owner: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x710DB0, "ragdoll_find_for_object: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x73CCF0, "frontend_render: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6ADB10, "persona_events_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x713830, "ragdoll_limb_collision_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x71B910, "havok_triggers_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6D7AA0, "cutscene_shotfn_bink_play: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6FC890, "physics_body_set_position: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x73DB40, "frontend_exit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x73B430, "loading_enter: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7F4D60, "lstr_find_by_crc: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x804320, "net_object_register_from_create: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x851BE0, "npc_multi_registration::on_register: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x806910, "net_object_give_ownership: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8045F0, "net_registered_objects_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7042B0, "physics_box_to_mesh_lists: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x73D900, "frontend_enter: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8524B0, "npc_multi_registration::destroy_from_data: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x804140, "net_object_unregister: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9976E0, "human_state5_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x99E490, "human_state3_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9DF4C0, "world_focus_point_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F5420, "shops_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7B02E0, "scheduled_world_events_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7BCC60, "xtbl_load_customization_default_items: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7F7910, "net_frame_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA04180, "nav_tri_closest_point_xz: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9305F0, "object_items_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x935820, "object_props_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA1F3D0, "spline_param_at_distance_checked: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x815930, "net_send_join_req: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x99A2D0, "human_state7_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9A9890, "humans_movement_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9EE620, "normal_pack_ubyte4: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F41D0, "shop_triggers_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x852520, "npc_multi_registration::on_net_tick: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x933610, "object_item::activate: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA03C30, "nav_segment_intersect_xz: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA0F3D0, "nav_tri_edge_side_xz: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA11750, "nav_cells_heuristic: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9947F0, "human_state_machine_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9A7080, "humans_update_neighborhoods: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9E5DB0, "pcu_worn_apply_part_visibility: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA46020, "luafn_spawning_vehicles: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F3D00, "shop_stop_audio_if_player_far: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F3DB0, "shop_release_if_no_human_near: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8053B0, "net_object_deactivate_send: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA43C90, "luafn_set_cant_flee_flag: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA66340, "cellphone_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA778D0, "vhashtable<>::remove_7: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x99CFF0, "human_state2_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9A9B60, "humans_character_step: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4E450, "luafn_waypoint_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA0DF80, "nav_detour_create: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA10080, "nav_open_list_pop: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA14230, "nav_cells_reachable: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA89FC0, "road_query_cb_random_lane: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA34650, "luafn_inv_weapon_add_temporary: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA361F0, "luafn_get_char_vehicle_type: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA39990, "luafn_mission_end_success: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA47540, "luafn_teleport_vehicle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA58EE0, "restricted_zones_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F4480, "shop_current_event_tick: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA0FDA0, "nav_tri_point_inside_xz: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA12AE0, "nav_visited_clear: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA16650, "nav_poly_link_match: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA1EDA0, "spline_closest_point_tangent: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA1F130, "spline_param_at_distance: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB07A30, "vehicle_interaction_rider_find: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3DB40, "luafn_on_detection: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB27530, "vehicle_ai_clear_speed_override: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F3C00, "shop_human_enter: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA89CC0, "road_query_cb_nearest_lane_b: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA8A8A0, "road_lane_walk_forward: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA04470, "nav_tri_height_at: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA0AED0, "nav_detour_release_hull: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA1F430, "spline_curvature: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA43BA0, "luafn_set_attack_player_flag: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9989E0, "human_state6_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9A7210, "humans_post_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F3F00, "shop_find_nearest_for_human: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA0E0C0, "nav_detour_destroy: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA10260, "nav_open_list_sift_up: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA19460, "nav_route_total_length: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA460F0, "luafn_spawning_pedestrians: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA48820, "luafn_vehicle_max_speed: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4DDB0, "luafn_wander_start: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3A360, "luafn_mission_help_clear: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3C670, "luafn_character_prevent_flinching: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA8A130, "road_query_cb_ray_hit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8E940, "luafn_vint_dataitem_add_subscription: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x91E040, "chunk_object_attach_world_transform: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB28700, "vehicle_ai_pathfind_navmesh: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA43EC0, "luafn_set_current_hit_points: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA6C350, "triggers_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB97620, "vint_object_set_name: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB9B6F0, "vint_font_acquire_by_name: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x999980, "human_state4_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9A7DF0, "human_update_core: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9D6D60, "human_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBA03F0, "vint_sound_acquire_by_name: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA103B0, "nav_tri_edge_midpoint: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA1ED20, "spline_closest_point: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA489F0, "luafn_vehicle_chase: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA8A4F0, "road_query_random_lane_setup: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBA6E80, "vint_object_factory_imp<>::free_11: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBDB460, "normal_ubyte4_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xC03DC0, "spline_eval_second_derivative: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA89E80, "road_query_cb_collect: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA8A980, "road_lane_walk_back: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB6AD40, "weapon_target_lock_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8CDF0, "vint_stream_read_u8: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8ECA0, "luafn_vint_dataitem_get: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA44CE0, "luafn_set_max_hit_points: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB93790, "vint_value_free: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8E150, "luafn_vint_datagroup_add_subscription: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB908C0, "luafn_vint_insert_values_in_string: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB926D0, "vint_insert_values_expand: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB93620, "vint_value_assign: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA89B00, "road_query_cb_nearest_lane: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB979B0, "vint_object_set_document_rec: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBA4480, "vint_object_factory_imp<>::alloc_6: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBA9C10, "Clear1nTracksFilter@?A0xd7aebf48@@::dtor: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB27D90, "vehicle_ai_pathfind_nodes: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8B990, "vint_document_clip_pop: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xC044D0, "spline_arc_length: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xC03910, "spline_eval_position: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB27830, "vehicle_ai_pathfind_to: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB2EE60, "vehicle_ai_goal_install: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB9E2B0, "vint_ease_in_sin: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBF63B0, "aabb_point_dist_sq_sse: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD74710, "luafn_rand_float: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD74B40, "luafn_include: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA77940, "vhashtable<>::clear_buckets_7: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB693E0, "ammo_store_clear: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA93FF0, "zone_watchers_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA8A250, "road_query_cb_segment_distance: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAB2AA0, "vehicle_pre_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAAB6B0, "vehicle_any_wheel_in_contact: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB08530, "vehicle_interactions_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB274F0, "vehicle_ai_set_speed_override: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB94140, "vint_datagroup_create: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB9BD20, "vint_bitmap_acquire_by_name: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB92D60, "vint_bitmap_release_field: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB93BC0, "vint_datagroup_destroy: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBA0850, "vint_callback_release: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB96340, "vint_element_get_world_scale: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB94FE0, "vint_dataitem_get_or_create: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB957B0, "vint_state_combine: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB9D500, "vint_object_factory_imp<>::free_2: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xCF64A0, "morph_target_apply_positions: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD09B20, "gfx_hud_virtual_width: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xC03AF0, "spline_eval_tangent: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4025E0, "ai_order_k01_net_write: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x410BC0, "ai_order_k06_net_read: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x4113F0, "ai_order_k06_exit: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x41B5D0, "ai_order_k0a_net_write: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x41EF40, "ai_order_k0b_net_read: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x424B00, "ai_order_k22_net_read: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x42D1D0, "ai_order_k0d_exit: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x430AA0, "ai_order_k0f_net_write: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x431C00, "ai_order_k10_net_write: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x431D40, "ai_order_k10_net_read: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x432870, "ai_order_k11_net_read: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x4469E0, "ai_order_k00_net_write: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x4471D0, "ai_order_k00_net_read: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x456020, "ai_order_k14_net_read: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x461290, "ai_order_k1e_net_write: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x463380, "ai_order_k21_net_read: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x530AA0, "xtbl_load_player_image_data: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x541F10, "xtbl_load_chunk_swap_sequences: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x550D60, "garages_load_table: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x60A410, "xtbl_load_exploration_diversion: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x6465D0, "death_tag_diversion_type_info::init: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x66F1C0, "button_mashing_complication::activate: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x6891D0, "xtbl_load_fullscreen_video: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x6AA570, "mp3_playlist_slots_reset: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x6FD7D0, "physics_body_get_handle: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x70F660, "havok_game_filter::vf3_at8: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x738410, "xtbl_load_interface_effects: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x76B190, "audio_player_widget::get_width: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x78D530, "gsi_information_indicator::vf0: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x7BD250, "xtbl_load_customization_stores: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x7BDEE0, "customization_logos_load_table: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x7FB150, "net_recv_acks: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x7FE1F0, "vector3_compressor::decompress: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x810F70, "pc_multi_session_info::vf4: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x811000, "pc_multi_session_info::vf6: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x846080, "pool_item_state_data_free_esi: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x8584A0, "killed_data_compressor::compress: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x859840, "npc_spline_pathfind_compressed::decompress: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x861E60, "supported_by_car_compressor::compress: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x879360, "vehicle_killed_data_compressor::compress: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x879B40, "hitch_pos_compressor::compress: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x879BE0, "hitch_pos_compressor::decompress: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x879E30, "steering_acceleration_compressor::decompress: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x887060, "parked_vehicles_parse_abandon_despawn_info: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x9B7A40, "xtbl_load_human_transition: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x9C3D40, "weapon_add_reserve_ammo: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x9FE9A0, "vhashtable<>::insert_5: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA040F0, "nav_cell_project_point: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA25610, "script_unique_name_generate_ecx_edx: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA2B470, "luafn_character_slots_reserve_for_team: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA303A0, "luafn_get_current_hit_points: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA35880, "luafn_character_exists: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA35910, "luafn_character_is_in_vehicle: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA3F5F0, "luafn_party_allow_vehicle_combat: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA3F6B0, "luafn_party_allow_max_followers: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA3FE70, "luafn_party_use_melee_weapons_only: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA41240, "luafn_player_warp_to_shore_disable: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA41280, "luafn_player_warp_to_shore_enable: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA44590, "luafn_vehicle_allow_flat_swerve: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA454D0, "luafn_set_team: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA4A550, "luafn_vehicle_set_explosion_damage_multiplier: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA4AAE0, "luafn_vehicle_never_flatten_tires: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA4C950, "luafn_vehicle_set_bulletproof_glass: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA4CA70, "luafn_vehicle_set_always_flee: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA4CB00, "luafn_vehicle_set_dont_scare_peds: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA4CB90, "luafn_vehicle_set_use_lockon_system: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA4CC20, "luafn_vehicle_set_use_short_cuts: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA4CCB0, "luafn_vehicle_set_untowable: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA4CD70, "luafn_vehicle_set_radio_controls_locked: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA4CE00, "luafn_vehicle_set_script_hard_goto: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA4DB00, "luafn_vehicle_suppress_flipping: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA88D10, "road_claim_alloc: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xA8D970, "road_network_bind_chunk_entries: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xAC42A0, "externalized_vehicle_components_parse_record: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xACAA00, "allocator<>::init_default_pool_81: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xB90500, "luafn_vint_unsubscribe_to_input_event: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xB9EA50, "vint_tween_compare: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xBA4720, "vint_element_point_register_type: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xBA5F60, "vint_object_factory_imp<>::alloc_9: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xBDE980, "vec3_distance: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xBDEAB0, "vec3_dist_xz_regs: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xCEE7E0, "hkpVehicleDefaultEngine::vf3: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0xCF7760, "world_mesh_record_set_instance_data: FAILs the judge after the 2026-11-29 changes (stale stack words / merged cleanup / hang rules)"),
    (0x4AC000, "vhashtable<>::find: the lifted port writing results into its stack argument slot crashed chunk loading (2026-11-29); reverted, still FAILs the judge"),
    (0x6942D0, "gamesave_s04: the lifted port writing results into its stack argument slot crashed chunk loading (2026-11-29); reverted, still FAILs the judge"),
    (0x9FE6B0, "vhashtable<>::find_4: the lifted port writing results into its stack argument slot crashed chunk loading (2026-11-29); reverted, still FAILs the judge"),
    (0xAD32A0, "vhashtable<>::find_8: the lifted port writing results into its stack argument slot crashed chunk loading (2026-11-29); reverted, still FAILs the judge"),
];

pub(crate) fn replace_pinned(name: &str, addr: usize, body: &[u8], thunk: usize) -> bool {
    if crate::registry::active() {
        // The offline judge's registry mode: record the port, patch nothing (see registry.rs).
        crate::registry::record(name, addr, body, thunk);
        if let Ok(mut m) = PINNED.lock() {
            m.entry(addr).or_insert_with(|| (name.to_string(), body.to_vec(), thunk));
        }
        return true;
    }
    if EXCLUDED.iter().any(|&(x, _)| x == addr) {
        return false;
    }
    if crate::hooks::function_skipped(name, addr) {
        return false;
    }
    let id = match TRACE_NAMES.lock() {
        Ok(mut v) => {
            v.push((name.to_string(), addr));
            (v.len() - 1) as u32
        }
        Err(_) => u32::MAX,
    };
    let target = if id == u32::MAX { thunk } else { trace_stub(id, thunk) };
    match unsafe { crate::detour::replace(addr, body, target) } {
        Ok(()) => {
            if let Ok(mut v) = INSTALLED.lock() {
                v.push(addr);
            }
            if let Ok(mut m) = PINNED.lock() {
                m.insert(addr, (name.to_string(), body.to_vec(), thunk));
            }
            true
        }
        Err(e) => {
            crate::log(&format!("{name}: replacing @ {addr:#x} failed: {e:?}"));
            false
        }
    }
}
