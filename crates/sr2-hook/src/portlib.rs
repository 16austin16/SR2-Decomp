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

    (0x5BCAD0, "fuzz_level_instance::on_vehicle_destroyed (p4): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x53F610, "activity_instance::on_game_event_26 (p4): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x576EA0, "heli_level_instance::on_human_killed (p4): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x576ED0, "heli_level_instance::on_vehicle_destroyed (p4): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x5772F0, "heli_level_instance::on_game_event_19 (p4): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x7FE830, "orientation_heading_compressor::vf3 (p6): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8595C0, "npc_orientation_quaternion_compressor::vf3 (p6): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x859B60, "blocking_animation_compressor_partial::vf3 (p6): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8CE420, "gamespy_atlas_module::vf5 (p7): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8D1070, "gamespy_presence_module::vf5 (p7): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8D18E0, "gamespy_sake_module::vf5 (p7): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8D18F0, "gamespy_sake_module::vf4 (p7): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0xA6C0F0, "script_trigger::vf9_atb4 (p7): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x6B0340, "allocator<>::init_default_pool_7 (q2): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x71C1D0, "allocator<>::init_default_pool_8 (q2): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x88DB90, "allocator<>::init_default_pool_68 (q4): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0xA6E7E0, "allocator<>::init_default_pool_77 (q4): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0xB7DF20, "allocator<>::init_default_pool_88 (q4): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0xD185F0, "gr_index_buffer::Unlock (q5): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0xD18610, "gr_index_buffer::Lock (q5): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0xD186D0, "gr_index_buffer::AddRef (q5): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0xD18710, "gr_vertex_buffer::Unlock (q5): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0xD18730, "gr_vertex_buffer::Lock (q5): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0xD187F0, "gr_vertex_buffer::AddRef (q5): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8CA2A0, "net_recv_hud_pkt (q6): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8CA2C0, "net_recv_human_pkt (q6): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8CA2E0, "net_recv_human_pkt_in_ord (q6): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8CA300, "net_recv_veh_pkt (q6): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8CA320, "net_recv_scrpt_pkt (q6): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x8CA340, "net_recv_act_packet (q6): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
    (0x6F4550, "vehicle_physics_body_wake_and_call_vf10 (q8): ends in a tail jmp; the judge does not check the arguments it hands on (0x6F4550 crashed a mission), 2026-11-28"),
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
