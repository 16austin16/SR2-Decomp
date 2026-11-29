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

    (0x8C55B0, "mp_bh_activity_trafficking_host_instance::vf6 (p7): FAIL (calls) on the coordinator re-judge, 2026-11-28"),
    (0x96D880, "human_action_flag_bit2 (p8): FAIL (regs) on the coordinator re-judge, 2026-11-28"),

    (0x5C7A10, "fuzz_crime_purse_snatch::enter_state3 (q2): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0x5C80A0, "fuzz_crime_slow_driver::update (q2): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0x5C8260, "fuzz_crime_dui::enter_state3 (q2): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0x5CB0E0, "fuzz_crime_hit_and_run::enter_state3 (q2): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0x5D2D80, "fuzz_crime_street_racing::update (q2): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0x6AFDA0, "allocator<>::init_6 (q2): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0x850940, "allocator<>::init_33 (q3): FAIL (fault) on the coordinator re-judge, 2026-11-28"),
    (0xA67D40, "allocator<>::init_75 (q4): FAIL (regs) on the coordinator re-judge, 2026-11-28"),
    (0xA95E80, "allocator<>::init_78 (q4): FAIL (regs) on the coordinator re-judge, 2026-11-28"),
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
    (0x550D60, "garages_load_table: FAILs the judge (regs, xmm, calls); the garage marker and garage screen were missing in game (bisected 2026-11-29)"),
    (0x554E20, "garage_exit_tutorial: FAILs the judge (regs, calls); in the garage set bisected 2026-11-29"),
    (0x5D4780, "fuzz_crime_roid_dealer::init: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x53BE30, "game_mode_activity_time_step: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x53D7C0, "activity_info::load_from_table: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x6716F0, "escort_level_instance::load_from_table: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x5C6E30, "fuzz_crime_public_indecency::vf4: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x64C410, "fraud_level_instance::load_from_table: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x538FB0, "xtbl_load_activity_anims: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x53BCA0, "game_mode_activity_frame: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x53C4D0, "activity_current_type: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x5DA6C0, "fight_club_activity_info::vf17: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x65F100, "trafficking_level_instance::load_from_table: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x5762E0, "heli_level_instance::load_xtbl: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x6CB890, "act_show_vehicle: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x5E6DF0, "activity_hud_markers_apply: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x77B680, "pause_info_activities_populate: FAILs the judge; with the activity FAILs installed the Mayhem activity and other activities were missing (bisected 2026-11-29)"),
    (0x406810, "vec3_mul_mat33_to: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x413630, "xtbl_load_fight_club_styles: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4375B0, "ai_order_set_action: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4525E0, "ai_scheduled_tasks_expire: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x438710, "human_from_handle_active: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x452820, "ai_scheduled_tasks_tick: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x42FA40, "ai_order_k0e_net_read: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47A4A0, "audio_play_music_cue: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47F880, "audio_voice_prepare: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x479D40, "music_parse_record: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47CDB0, "audio_voice_slot_alloc: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47F4B0, "audio_voice_start: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x454530, "ai_order_k13_net_read: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x499480, "fn_00499480: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49AB10, "camera_human_context_classify: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49EEC0, "camera_mode_set_base_default: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4A0BC0, "camera_shake_from_world_point: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4A7090, "spawn_info_groups_parse_record: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4969B0, "fn_004969b0: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x462CD0, "ai_order_k20_on_event: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49F320, "camera_script_build_track: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5510, "city_instance_submit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B68D0, "city_instance_batch_begin: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4C8B80, "tod_light_sets_parse: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47A770, "voice_parse_record: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47FBA0, "audio_voice_start_2d_channel: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x481D20, "audio_cue_table_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4CB240, "allocator<>::init_default_pool: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4CF840, "weather_rain_effects_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D4480, "ambient_override_approach: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4DDA50, "weather_tod_segments_select: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E0470, "tod_ambient_colors_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E2D80, "tod_sun_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E6100, "speedwind_load_ini: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x524060, "render_global_constants_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x433720, "xtbl_load_ai_personalities: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x52FFD0, "render_list4_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x530520, "mesh_material_flags_or: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4639C0, "xtbl_load_audio_constants: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x479B60, "audio_play_foley_cue: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47C740, "audio_voice_slot_fade_out: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x489CC0, "vehicle_siren_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x496BE0, "fn_00496be0: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x499B50, "camera_follow_compute_desired_position: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49D7A0, "fn_0049d7a0: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4A1A50, "angle_wrap_in_place: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4AAC40, "chunk_effects_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B4E80, "tod_zone_fade_start_f32: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5A20, "city_instance_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B6A20, "city_chunk_tree_cull_frustum: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x499190, "fn_00499190: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49A8C0, "camera_ctx_pred_falling: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49AAB0, "camera_context_for_handle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4A0B60, "camera_shake_start_preset: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47F080, "audio_pause_all: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B0040, "xtbl_load_neighborhoods: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47F800, "audio_voice_play_prepared: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4802D0, "audio_voice_set_3d_position: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x499940, "camera_params_set_polar: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49A950, "camera_ctx_pred_fine_aim_crouch: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49AE60, "fn_0049ae60: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4A7530, "spawn_info_categories_parse_record: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4AC000, "vhashtable<>::find: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x498D40, "fn_00498d40: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49AA80, "camera_ctx_pred_freefall: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4A33F0, "camera_smooth_blend_begin: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5110, "tod_zone_fade_step_vec3: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5FF0, "city_view_chunk_instances_cull: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x492DF0, "camera_cut: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x493EE0, "camera_mode_set_base: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x497220, "camera_follow_vehicle_chase_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49A670, "camera_follow_commit_context: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E0CA0, "tod_misc_params_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E3230, "sky_weather_params_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47B0B0, "audio_play_voice_line: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x47F170, "audio_resume_all: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x48FA70, "radio_parse_slot: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4932F0, "camera_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x497A20, "fn_00497a20: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x49A6E0, "camera_follow_set_target_context: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4A01B0, "camera_shake_apply: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B74D0, "city_submit_chunk_extras: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4C5180, "glare_occlusion_query_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D1D50, "vehicle_attached_effects_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D7160, "sky_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4DB580, "weather_parse_record: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E2380, "tod_lighting_colors_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4FB160, "player_controls_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x505480, "effect_object_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4CA750, "light_modifiers_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4CB6F0, "allocator<>::init_default_pool_2: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D9F20, "world_lighting_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E19E0, "tod_light_block_b_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4F4E60, "memcmp_regs: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x501850, "nav_tri_bounds_xz: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x603570, "game_mode_diversion_reset: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6047F0, "diversions_on_vehicle_destroyed: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B7650, "view_distance_sq_scaled: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x606E80, "xtbl_load_driveby_diversion: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x60A410, "xtbl_load_exploration_diversion: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B4EF0, "tod_zone_fade_step_f32: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5C40, "city_cull_chunk_instances: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B6B60, "city_chunk_tree_cull_frustum_dual: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5050, "tod_zone_fade_start_vec3: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B5CE0, "city_cull_chunk_instances_split: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4B6CC0, "city_chunk_tree_cull_view_bounds: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6271E0, "allocator<>::overhead_bytes_5: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x62C970, "taxi_diversion_instance::on_object_damaged: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4C2BF0, "explosions_flush_queue: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x530030, "render_list6_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x530AA0, "xtbl_load_player_image_data: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D63E0, "sun_world_position: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E11E0, "tod_fog_distances_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E3A10, "sky_param_weather_blend_b: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x52FE80, "render_list_vis_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x50F880, "effect_instance_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x52A710, "render_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x52FDA0, "render_list0_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x540BC0, "allocator<>::overhead_bytes_3: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x541F10, "xtbl_load_chunk_swap_sequences: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x557430, "allocator<>::overhead_bytes_4: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x54E2D0, "gameplay_constants_parse_grab_offsets: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x557590, "allocator<>::init_default_pool_4: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x565B30, "pushback_phone_call_hud_text: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x57BB70, "vehicle_kill_objective::load_from_table: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4CB5C0, "allocator<>::overhead_bytes_2: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x604680, "diversions_on_game_event_20: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x604970, "diversions_on_game_event_18: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x52FE10, "render_list0b_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4CB110, "allocator<>::overhead_bytes: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4CD230, "xtbl_load_rain: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D7E20, "sky_render_params_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x57B630, "convoy_kill_objective::vf17: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x687B40, "cheats_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E2860, "tod_lighting_scalars_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6046E0, "diversions_on_game_event_22: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x62C790, "taxi_diversion_instance::on_game_event_15: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x52FEF0, "render_list_small_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x530270, "frustum_test_aabb: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x669CE0, "vandalism_instance::load_from_table: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4DE770, "weather_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E0D70, "tod_fog_color_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E3880, "sky_param_weather_blend_a: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4CD640, "rain_shelter_raycast_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4D2840, "time_of_day_parse_record: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x505350, "effect_objects_lights_collect: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4DF0C0, "weather_ambients_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x4E2AA0, "tod_lighting_ambient_scalars_weather_blend: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6272F0, "allocator<>::init_default_pool_5: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x5250E0, "game_render_func: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x523FF0, "game_time_of_day_fraction: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x52FF60, "render_list3_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x530450, "view_bounds_visible: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x5300A0, "render_list7_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x5735A0, "guardian_angel_state_step: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x5DF120, "fight_club_fighter_group_clear: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x57D9C0, "vehicle_protect_objective::load_from_table: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6046B0, "diversions_on_game_event_21: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x606A30, "driveby_diversion_type_info::on_human_killed: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6465D0, "death_tag_diversion_type_info::init: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x582AB0, "boat_kill_objective::vf17: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6C24E0, "cutscene_shot_place_characters: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6C8130, "cutscene_shot_start: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x69A440, "rich_presence_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x68E560, "gameplay_exit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x56BD60, "septic_decals_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x604740, "diversions_on_object_damaged: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x68DE50, "gameplay_enter: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x5DDA00, "fight_club_is_fighter_handle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x57D430, "human_enemy_objective::vf17: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x5877C0, "choplifter_objective::load_from_table: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x604840, "diversions_on_object_killed: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x699C90, "time_scale_restore_check: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x604630, "diversions_on_game_event_15: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6FA330, "physics_raycast: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x70A190, "physics_collision_pair_callback_dispatch: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x61E9C0, "xtbl_load_survival_diversion: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6891D0, "xtbl_load_fullscreen_video: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6AFD80, "allocator<>::overhead_bytes_6: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6F5740, "havok_collision_filter_update_defer: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6E6070, "transform_table_get_entry: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6FCC20, "physics_body_point_velocity: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7031C0, "hkp_world_object_get_property: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x793A40, "hud_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7BDEE0, "customization_logos_load_table: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6A5BB0, "mission_fail_flow_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6BDC80, "cutscene_player_create: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6C6EE0, "cutscene_object_is_cutscene_vehicle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6D76D0, "cutscene_shotfn_spawning_remove_all: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6FA820, "physics_linear_cast: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6FDA20, "havok_rigid_handle_free: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x73B520, "loading_exit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7FC930, "net_clock_advance: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7A53E0, "allocator<>::overhead_bytes_9: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6942D0, "gamesave_s04_districts_load_coop: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x738410, "xtbl_load_interface_effects: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x800D20, "allocator<>::overhead_bytes_10: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x704A90, "physics_shape_collect_mesh: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x805CD0, "net_object_capture_snapshot: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8067D0, "net_object_send_new_owner: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x808520, "allocator<>::init_default_pool_14: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x70C290, "constraint_slot_release: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x710DB0, "ragdoll_find_for_object: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x719FF0, "transform_compose_to_esi: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x73CCF0, "frontend_render: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6ADB10, "persona_events_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6B0230, "allocator<>::overhead_bytes_7: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x713830, "ragdoll_limb_collision_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x71B910, "havok_triggers_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6AFEB0, "allocator<>::init_default_pool_6: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6D7AA0, "cutscene_shotfn_bink_play: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6FC890, "physics_body_set_position: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x73DB40, "frontend_exit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7BA8A0, "xtbl_load_customization_categories: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6D16C0, "cutscene_parse_characters: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x6EF510, "anim_state_find_by_name: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7BE4B0, "xtbl_load_customization_outfits: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x816740, "net_send_join_failed: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x82CAC0, "allocator<>::init_default_pool_17: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x73B430, "loading_enter: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7EC890, "luafn_peg_unload: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7EE0D0, "luafn_get_is_host: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7F4D60, "lstr_find_by_crc: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x804320, "net_object_register_from_create: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x842FC0, "allocator<>::overhead_bytes_25: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x846360, "allocator<>::overhead_bytes_26: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8083F0, "allocator<>::overhead_bytes_14: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x850440, "allocator<>::overhead_bytes_32: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x851BE0, "npc_multi_registration::on_register: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85B960, "allocator<>::init_default_pool_38: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7A5650, "xtbl_load_minimap_stairs: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7B1340, "xtbl_load_store_weapons: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7BD250, "xtbl_load_customization_stores: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86AC80, "allocator<>::init_default_pool_45: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86B620, "allocator<>::overhead_bytes_47: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86E210, "allocator<>::overhead_bytes_49: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7EC820, "luafn_peg_load: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7ED1A0, "luafn_audio_fade_out: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x82C9B0, "allocator<>::overhead_bytes_17: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x87C6C0, "allocator<>::overhead_bytes_59: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x82DAF0, "allocator<>::overhead_bytes_21: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8372B0, "allocator<>::init_default_pool_22: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8888D0, "xtbl_load__parked_vehicles: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x846A80, "allocator<>::init_default_pool_27: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x88DA80, "allocator<>::overhead_bytes_68: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8512C0, "allocator<>::overhead_bytes_35: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x801130, "allocator<>::overhead_bytes_11: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85B810, "allocator<>::overhead_bytes_38: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7DA630, "xtbl_load_player_regional_presets: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x806910, "net_object_give_ownership: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7D3D30, "xtbl_load_player_creation_hair_color: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7EECC0, "luafn_is_signed_in: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86A510, "allocator<>::overhead_bytes_44: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86E860, "allocator<>::init_default_pool_50: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8045F0, "net_registered_objects_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x808840, "allocator<>::overhead_bytes_15: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x870DD0, "allocator<>::init_default_pool_52: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x872B60, "allocator<>::overhead_bytes_55: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x801270, "allocator<>::init_default_pool_11: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8165F0, "net_send_join_success: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x87B780, "allocator<>::init_default_pool_56: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x82CE30, "allocator<>::overhead_bytes_18: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x87CCC0, "allocator<>::init_default_pool_60: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7042B0, "physics_box_to_mesh_lists: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x807F30, "allocator<>::overhead_bytes_13: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x88AC30, "allocator<>::overhead_bytes_66: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x71C0C0, "allocator<>::overhead_bytes_8: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x73D900, "frontend_enter: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7502A0, "luafn_Completion_is_coop: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x83D320, "allocator<>::overhead_bytes_24: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x847050, "allocator<>::init_default_pool_28: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x82D6F0, "allocator<>::overhead_bytes_20: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x84F9F0, "allocator<>::init_default_pool_30: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x808CE0, "allocator<>::overhead_bytes_16: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85BDE0, "allocator<>::overhead_bytes_39: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8430D0, "allocator<>::init_default_pool_25: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85EF60, "allocator<>::overhead_bytes_41: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86A680, "allocator<>::init_default_pool_44: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86B110, "allocator<>::overhead_bytes_46: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8464B0, "allocator<>::init_default_pool_26: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x850590, "allocator<>::init_default_pool_32: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x850E20, "allocator<>::overhead_bytes_34: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8524B0, "npc_multi_registration::destroy_from_data: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85B240, "allocator<>::overhead_bytes_37: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x92DEF0, "allocator<>::overhead_bytes_70: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x804140, "net_object_unregister: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85FB00, "allocator<>::overhead_bytes_43: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8713A0, "allocator<>::init_default_pool_53: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x750F50, "xtbl_load_credits: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86E360, "allocator<>::init_default_pool_49: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x87BD50, "allocator<>::init_default_pool_57: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x87C7F0, "allocator<>::init_default_pool_59: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x889F40, "allocator<>::overhead_bytes_63: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8A1040, "allocator<>::overhead_bytes_69: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x88A820, "allocator<>::overhead_bytes_65: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x98FF80, "allocator<>::overhead_bytes_74: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9976E0, "human_state5_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x99E490, "human_state3_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9DF4C0, "world_focus_point_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8168A0, "net_send_join_complete: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F5420, "shops_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7B02E0, "scheduled_world_events_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7BCC60, "xtbl_load_customization_default_items: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7F7910, "net_frame_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA024C0, "occluder_encloses_shape_points: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA04180, "nav_tri_closest_point_xz: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9305F0, "object_items_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x935820, "object_props_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA1F3D0, "spline_param_at_distance_checked: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA27FC0, "luafn_ambient_gang_spawn_enable: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x808E10, "allocator<>::init_default_pool_16: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x945820, "allocator<>::overhead_bytes_73: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x92E000, "allocator<>::init_default_pool_70: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x815930, "net_send_join_req: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x82D400, "allocator<>::init_default_pool_19: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x99A2D0, "human_state7_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9A9890, "humans_movement_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9D7DD0, "handle_to_player_human: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9EE620, "normal_pack_ubyte4: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F41D0, "shop_triggers_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x82D2D0, "allocator<>::overhead_bytes_19: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x846F00, "allocator<>::overhead_bytes_28: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x84F8A0, "allocator<>::overhead_bytes_30: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x850A70, "allocator<>::init_default_pool_33: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x852520, "npc_multi_registration::on_net_tick: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85ADC0, "allocator<>::init_default_pool_36: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x808060, "allocator<>::init_default_pool_13: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85F680, "allocator<>::init_default_pool_42: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x84FFC0, "allocator<>::init_default_pool_31: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86E9D0, "allocator<>::overhead_bytes_51: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x871250, "allocator<>::overhead_bytes_53: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7C8970, "luafn_pcu_is_underwear_category: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x92E340, "allocator<>::overhead_bytes_71: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x933610, "object_item::activate: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85AC90, "allocator<>::overhead_bytes_36: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85C2D0, "allocator<>::overhead_bytes_40: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7ECA10, "luafn_get_language: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x7ECCD0, "luafn_audio_get_audio_id: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85F530, "allocator<>::overhead_bytes_42: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2E280, "luafn_fade_in: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA310F0, "luafn_hud_bar_off: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA33250, "luafn_clear_animation_state: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x87BC00, "allocator<>::overhead_bytes_57: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x87CFE0, "allocator<>::overhead_bytes_61: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA372B0, "luafn_character_is_player: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x88A510, "allocator<>::init_default_pool_64: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3C3D0, "luafn_character_kill: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3CC00, "luafn_character_ragdoll: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3DC40, "luafn_on_door_opened: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x816460, "net_send_join_new_session: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3F930, "luafn_party_dismiss_all: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA41240, "luafn_player_warp_to_shore_disable: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA03C30, "nav_segment_intersect_xz: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86B280, "allocator<>::init_default_pool_46: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA0F3D0, "nav_tri_edge_side_xz: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA11750, "nav_cells_heuristic: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x800E60, "allocator<>::init_default_pool_10: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x801550, "allocator<>::overhead_bytes_12: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86DD90, "allocator<>::init_default_pool_48: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x82D800, "allocator<>::init_default_pool_20: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x83C290, "allocator<>::overhead_bytes_23: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9947F0, "human_state_machine_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9A7080, "humans_update_neighborhoods: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA44F50, "luafn_set_perfect_aim: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x843720, "item_multi_registration::create_from_data: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x87C320, "allocator<>::init_default_pool_58: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8473E0, "allocator<>::overhead_bytes_29: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x88A400, "allocator<>::overhead_bytes_64: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x88D770, "allocator<>::init_default_pool_67: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9D06A0, "human_from_handle_kind2: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9E5DB0, "pcu_worn_apply_part_visibility: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA46020, "luafn_spawning_vehicles: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F3D00, "shop_stop_audio_if_player_far: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F6FC0, "shop_ambient_audio_stop: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4A0E0, "luafn_vehicle_exists: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4CB90, "luafn_vehicle_set_use_lockon_system: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4D190, "luafn_vehicle_set_sirens: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x84FE70, "allocator<>::overhead_bytes_31: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x850F30, "allocator<>::init_default_pool_34: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F3DB0, "shop_release_if_no_human_near: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9FE6B0, "vhashtable<>::find_4: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85B390, "allocator<>::init_default_pool_37: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8053B0, "net_object_deactivate_send: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85FC50, "allocator<>::init_default_pool_43: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86AB10, "allocator<>::overhead_bytes_45: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86DC40, "allocator<>::overhead_bytes_48: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA33800, "luafn_ingame_effect_remove_vehicle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x871770, "allocator<>::overhead_bytes_54: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x808950, "allocator<>::init_default_pool_15: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA398F0, "luafn_mission_end_failure: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x87C1D0, "allocator<>::overhead_bytes_58: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3C4D0, "luafn_npc_leash_to_nav: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x882700, "allocator<>::overhead_bytes_62: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3EF10, "luafn_on_weapon_fired: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA412C0, "luafn_effect_play: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x88A930, "allocator<>::init_default_pool_65: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA43C90, "luafn_set_cant_flee_flag: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x88D660, "allocator<>::overhead_bytes_67: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x945480, "allocator<>::init_default_pool_72: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA45790, "luafn_set_unjackable_flag: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA66340, "cellphone_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA47E70, "luafn_trigger_type_enable: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA778D0, "vhashtable<>::remove_7: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x99CFF0, "human_state2_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9A9B60, "humans_character_step: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x945360, "allocator<>::overhead_bytes_72: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4C1F0, "luafn_vehicle_pathfind_check_done: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4CCB0, "luafn_vehicle_set_untowable: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4E450, "luafn_waypoint_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA02C10, "nav_cell_locate: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA0DF80, "nav_detour_create: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA10080, "nav_open_list_pop: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA14230, "nav_cells_reachable: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA89FC0, "road_query_cb_random_lane: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2D6A0, "luafn_group_destroy: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2EB20, "luafn_follower_make_independent: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xABC830, "allocator<>::overhead_bytes_80: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA31500, "luafn_hud_timer_set: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA31DE0, "luafn_character_allow_ragdoll: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA34650, "luafn_inv_weapon_add_temporary: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA35880, "luafn_character_exists: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA361F0, "luafn_get_char_vehicle_type: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA39990, "luafn_mission_end_success: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3B8B0, "luafn_notoriety_get_decimal: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x82CF60, "allocator<>::init_default_pool_18: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3D300, "luafn_npc_unholster_best_weapon: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x8371A0, "allocator<>::overhead_bytes_22: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x846930, "allocator<>::overhead_bytes_27: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x850920, "allocator<>::overhead_bytes_33: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA44A90, "luafn_set_ignore_ai_flag: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA45270, "luafn_set_seatbelt_flag: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA45880, "luafn_set_unrecruitable_flag: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA47540, "luafn_teleport_vehicle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4AAE0, "luafn_vehicle_never_flatten_tires: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4CD70, "luafn_vehicle_set_radio_controls_locked: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4E5B0, "luafn_waypoint_remove: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA58EE0, "restricted_zones_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85BF30, "allocator<>::init_default_pool_39: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x85F0B0, "allocator<>::init_default_pool_41: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x86E730, "allocator<>::overhead_bytes_50: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x870C80, "allocator<>::overhead_bytes_52: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA67D20, "allocator<>::overhead_bytes_75: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA6E2A0, "allocator<>::overhead_bytes_76: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x87B630, "allocator<>::overhead_bytes_56: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x87CB90, "allocator<>::overhead_bytes_60: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x88A050, "allocator<>::init_default_pool_63: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F2BF0, "store_chains_parse: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F4480, "shop_current_event_tick: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA0FDA0, "nav_tri_point_inside_xz: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA12AE0, "nav_visited_clear: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA16650, "nav_poly_link_match: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA1EDA0, "spline_closest_point_tangent: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2AE00, "luafn_character_hide: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA1F130, "spline_param_at_distance: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2CD20, "luafn_crouch_stop: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA29740, "luafn_audio_play_persona_line: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2E180, "luafn_door_close: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA303A0, "luafn_get_current_hit_points: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2CD80, "luafn_crouch_is_crouching: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA32430, "luafn_character_set_damage_multiplier: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAE6560, "vehicle_info_parse_physics: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAEFAD0, "allocator<>::overhead_bytes_85: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB07A30, "vehicle_interaction_rider_find: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA37990, "luafn_mesh_mover_hide: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x91CF50, "xtbl_load_items_inventory: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x922280, "notoriety_spawn_parse_level_info: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3C7D0, "luafn_character_prevent_explosion_fling: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3DB40, "luafn_on_detection: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3E2A0, "luafn_on_mover_destroyed: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3F5F0, "luafn_party_allow_vehicle_combat: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA41C00, "luafn_radio_post_event: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA43840, "luafn_set_always_sees_player_flag: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x938C30, "traffic_record_activate: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA48570, "luafn_tutorial_start: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA490E0, "luafn_vehicle_disable_chase: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4A750, "luafn_vehicle_ignore_repulsors: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4CA70, "luafn_vehicle_set_always_flee: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4DB00, "luafn_vehicle_suppress_flipping: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xACA8A0, "allocator<>::overhead_bytes_81: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9556A0, "searchlights_lights_collect: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xADD560, "allocator<>::overhead_bytes_84: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB15330, "xtbl_load_vehicle_interaction_point_sets: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB27530, "vehicle_ai_clear_speed_override: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB391B0, "allocator<>::overhead_bytes_86: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9B7A40, "xtbl_load_human_transition: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F3C00, "shop_human_enter: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F6E80, "shop_ambient_audio_start: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA89CC0, "road_query_cb_nearest_lane_b: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA8A8A0, "road_lane_walk_forward: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA90B10, "plane_eval_xyz_ptrs: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA95E60, "allocator<>::overhead_bytes_78: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA04470, "nav_tri_height_at: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA0AED0, "nav_detour_release_hull: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xABC400, "allocator<>::overhead_bytes_79: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xACB2D0, "allocator<>::overhead_bytes_83: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA1F430, "spline_curvature: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2B310, "luafn_character_show: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2D5D0, "luafn_damage_indicator_off: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2E390, "luafn_fade_out: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA308C0, "luafn_get_max_hit_points: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA31B10, "luafn_character_evacuate_from_all_vehicles: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA37AC0, "luafn_mesh_mover_reset: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3B750, "luafn_notoriety_force_no_spawn: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3C440, "luafn_npc_leash_remove: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB6B4A0, "vehicle_weapon_mount_find: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB71C80, "weapon_instance_free: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA41280, "luafn_player_warp_to_shore_enable: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA43BA0, "luafn_set_attack_player_flag: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA45040, "luafn_set_player_can_enter_exit_vehicles: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x98E710, "human_party_leader: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9989E0, "human_state6_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9A7210, "humans_post_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB81A50, "allocator<>::overhead_bytes_89: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F3F00, "shop_find_nearest_for_human: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA00180, "object_mover::vf9: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA0E0C0, "nav_detour_destroy: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA10260, "nav_open_list_sift_up: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA19460, "nav_route_total_length: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA460F0, "luafn_spawning_pedestrians: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA46860, "luafn_effect_stop: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA47310, "luafn_teleport: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA48820, "luafn_vehicle_max_speed: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4A550, "luafn_vehicle_set_explosion_damage_multiplier: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4A940, "luafn_vehicle_lights_on: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2C700, "luafn_npc_combat_enable: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4CC20, "luafn_vehicle_set_use_short_cuts: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2D7A0, "luafn_group_hide: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2DFF0, "luafn_door_open: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4DDB0, "luafn_wander_start: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA31610, "luafn_hud_timer_stop: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA31E90, "luafn_character_is_ready: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA34890, "luafn_inv_weapon_remove_temporary: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA35910, "luafn_character_is_in_vehicle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3A360, "luafn_mission_help_clear: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3B950, "luafn_notoriety_reset: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3BFC0, "luafn_npc_weapon_spread: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3C670, "luafn_character_prevent_flinching: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3E700, "luafn_on_respawn: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3F260, "luafn_on_vehicle_exit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA40CB0, "luafn_player_controls_disable: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA8A130, "road_query_cb_ray_hit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAA68E0, "vehicle_get_velocity: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8E940, "luafn_vint_dataitem_add_subscription: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8F9C0, "luafn_vint_get_time_index: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x91E040, "chunk_object_attach_world_transform: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xABC510, "allocator<>::init_default_pool_79: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x92E450, "allocator<>::init_default_pool_71: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA31050, "luafn_hud_bar_set_range: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA35370, "luafn_inv_item_remove_all: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB28700, "vehicle_ai_pathfind_navmesh: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA43EC0, "luafn_set_current_hit_points: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA39360, "luafn_minimap_icon_remove_navpoint: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3BB10, "luafn_notoriety_set: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3C880, "luafn_vehicle_prevent_explosion_fling: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3D520, "luafn_on_damage: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3F6B0, "luafn_party_allow_max_followers: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA43930, "luafn_set_animation_state: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA44590, "luafn_vehicle_allow_flat_swerve: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA454D0, "luafn_set_team: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA46720, "luafn_action_nodes_restrict_spawning: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA47000, "luafn_objective_text_clear: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA491A0, "luafn_vehicle_disable_flee: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4A7E0, "luafn_vehicle_infinite_mass: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4CB00, "luafn_vehicle_set_dont_scare_peds: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x948D30, "parked_vehicles_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4DBC0, "luafn_vehicle_suppress_npc_exit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAEDBD0, "vehicle_anim_modifiers_parse: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA6C350, "triggers_do_frame: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB97620, "vint_object_set_name: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB9B6F0, "vint_font_acquire_by_name: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x999980, "human_state4_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9A7DF0, "human_update_core: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9D6D60, "human_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBA03F0, "vint_sound_acquire_by_name: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0x9F4150, "shops_update_proximity: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA05250, "nav_cell_to_node_ref: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA103B0, "nav_tri_edge_midpoint: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA1ED20, "spline_closest_point: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA489F0, "luafn_vehicle_chase: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4ABA0, "luafn_vehicle_flee: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4C950, "luafn_vehicle_set_bulletproof_glass: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4CE00, "luafn_vehicle_set_script_hard_goto: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4D860, "luafn_vehicle_speed_override: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA67E60, "allocator<>::init_default_pool_75: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA6E6D0, "allocator<>::overhead_bytes_77: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA8A4F0, "road_query_random_lane_setup: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2A960, "luafn_character_has_specific_human_shield: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA2CC30, "luafn_crouch_start: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA30E00, "luafn_hud_bar_set_value: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA34B20, "luafn_inv_item_equip: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBA6E80, "vint_object_factory_imp<>::free_11: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA370B0, "luafn_mission_set_checkpoint: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBDB460, "normal_ubyte4_add: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3C140, "luafn_npc_go_idle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3C720, "luafn_character_prevent_kneecapping: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3D9C0, "luafn_on_searchlight_track: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3E230, "luafn_on_district_changed: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3E820, "luafn_on_take_damage: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3EC40, "luafn_on_trigger_exit: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA3FE70, "luafn_party_use_melee_weapons_only: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA40CF0, "luafn_player_controls_enable: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xC03DC0, "spline_eval_second_derivative: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA89E80, "road_query_cb_collect: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA8A980, "road_lane_walk_back: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD174E0, "gfx_reset_sampler_states: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB6AD40, "weapon_target_lock_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB7DE10, "allocator<>::overhead_bytes_88: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8CDF0, "vint_stream_read_u8: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8ECA0, "luafn_vint_dataitem_get: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA44CE0, "luafn_set_max_hit_points: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB93790, "vint_value_free: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4C9E0, "luafn_vehicle_set_crazy: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4CE90, "luafn_vehicle_set_allow_ram_ped: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA4D900, "luafn_vehicle_speed_cancel: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8E150, "luafn_vint_datagroup_add_subscription: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8F260, "luafn_vint_document_unload: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB908C0, "luafn_vint_insert_values_in_string: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA6E3B0, "allocator<>::init_default_pool_76: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB926D0, "vint_insert_values_expand: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB93620, "vint_value_assign: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA83400, "anim_list_load: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA89B00, "road_query_cb_nearest_lane: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB979B0, "vint_object_set_document_rec: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBA4480, "vint_object_factory_imp<>::alloc_6: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xACAA00, "allocator<>::init_default_pool_81: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAD32A0, "vhashtable<>::find_8: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBA9C10, "Clear1nTracksFilter@?A0xd7aebf48@@::dtor: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAE0FD0, "vehicles_lights_collect: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBBC4E0, "quicksort_pairs_u32_by_key: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB27D90, "vehicle_ai_pathfind_nodes: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB65CA0, "allocator<>::overhead_bytes_87: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB69020, "weapon_total_ammo: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBDE500, "mat33_mul_vec3_in_place: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBFD510, "bsp_point_in_volume: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8B990, "vint_document_clip_pop: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xC044D0, "spline_arc_length: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB93590, "vint_value_set_int: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBD5C30, "lower_bound_key64_rec16: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBE9830, "aabb_contains_point: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xC03910, "spline_eval_position: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAA73C0, "handle_to_object_type5: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAC42A0, "externalized_vehicle_components_parse_record: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xACADE0, "allocator<>::overhead_bytes_82: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAD31E0, "vhashtable<>::insert_8: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB27830, "vehicle_ai_pathfind_to: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB2EE60, "vehicle_ai_goal_install: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xCF4A40, "gfx_shader_find_constant: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD1A6D0, "gfx_set_fade_mode_flag: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8F0E0, "luafn_vint_document_find: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB92DD0, "vint_font_release_field: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB93490, "vint_value_set_handle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB93A10, "vint_value_init: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB9BE50, "vint_bitmap_record_by_handle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB9E2B0, "vint_ease_in_sin: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBE61B0, "mat44_mul_sse: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBF63B0, "aabb_point_dist_sq_sse: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xCE4A40, "rig_bone_matrices_transpose_to_palette: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xCF6840, "morph_target_apply: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD1A4D0, "gfx_reset_instance_fade: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD74710, "luafn_rand_float: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD74B40, "luafn_include: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xC0A290, "packfile_compute_entry_sectors: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA77940, "vhashtable<>::clear_buckets_7: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB693E0, "ammo_store_clear: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA93FF0, "zone_watchers_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xA8A250, "road_query_cb_segment_distance: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAB2AA0, "vehicle_pre_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xAAB6B0, "vehicle_any_wheel_in_contact: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xC5D160, "quicksort_u64_pairs: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xCDE110, "script_run_includes: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xACAEF0, "allocator<>::init_default_pool_82: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB08530, "vehicle_interactions_update: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB274F0, "vehicle_ai_set_speed_override: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD18E50, "gfx_cmd_set_const5_vec3_cached: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB93420, "vint_value_get_font_record: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB94140, "vint_datagroup_create: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB95220, "vint_dataitem_find_by_handle: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB71AC0, "weapon_instance_alloc: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB9BD20, "vint_bitmap_acquire_by_name: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB69260, "weapon_reload_from_store: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB8E690, "luafn_vint_object_clone: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB90250, "luafn_vint_subscribe_to_input_event: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB92D60, "vint_bitmap_release_field: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB93BC0, "vint_datagroup_destroy: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB933E0, "vint_value_get_bitmap_record: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB93800, "vint_value_set_name: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBA0850, "vint_callback_release: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB951E0, "vint_dataitem_find_by_name: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB96340, "vint_element_get_world_scale: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB94FE0, "vint_dataitem_get_or_create: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB957B0, "vint_state_combine: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBE0250, "segment_point_distance_sq: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBF4C30, "aabb_transform_by_mat33_extents: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBE0400, "segment_closest_t_dist_sq: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBF60D0, "vec3_sign_octant: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xB9D500, "vint_object_factory_imp<>::free_2: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xCF64A0, "morph_target_apply_positions: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD09B20, "gfx_hud_virtual_width: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD1A400, "gfx_set_screen_size_constants: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBDE060, "vec3_normalize_in_place_ret_len: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xBDEA80, "vec3_dist_sq_xz_regs: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xC03AF0, "spline_eval_tangent: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD19C60, "gfx_shader_find_by_hash: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD22A00, "gfx_eye_facing_test: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD098B0, "world_mesh_record_set_lod_list: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD17E20, "gfx_sampler_state_push: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD1A070, "gfx_set_global_constants_c8: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
    (0xD74560, "luafn_thread_check_done: FAILs the current judge (all-ports run 2026-11-28); excluded 2026-11-29 until re-ported"),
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
