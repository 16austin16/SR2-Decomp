//! Render-side leaves ported to Rust (doc 42, "Port candidates"): the PS / VS constant writers
//! that go straight into the D3D command ring, the sampler-state reset / push, the shader
//! lookups, the HUD virtual width, the time-of-day constant and the three light collectors of
//! `game_render_func` step 3.
//!
//! Ring records are written as the originals write them: dwords at the write pointer
//! `0x33D62F8`, which then advances by the record size, with no bounds check, no deferral and no
//! publish.
//!
//! The ports hold no Rust state apart from AtomicU32 counters and the addresses of the relocated
//! originals (stored once at install), so they are safe on the game and the render thread alike.

#![allow(dead_code, unused_imports)]

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::portlib::*;
use crate::{detour, log};

const RING_WRITE: usize = 0x033D_62F8;
const SAMPLER_CACHE: usize = 0x022F_52F0; // [sampler * 16 + type]
const GFX_CMD_SET_SAMPLER_STATE: usize = 0x00D2_1890; // ESI = sampler, EDX = type, ECX = value

const NAMES: [&str; 15] = [
    "gfx_texture_cache_reset",
    "gfx_set_screen_size_constants",
    "gfx_reset_instance_fade",
    "gfx_set_fade_mode_flag",
    "gfx_set_global_constants_c8",
    "gfx_sampler_state_push",
    "gfx_reset_sampler_states",
    "gfx_shader_find_by_hash",
    "gfx_shader_find_constant",
    "gfx_hud_virtual_width",
    "game_time_of_day_fraction",
    "render_global_constants_update",
    "vehicles_lights_collect",
    "effect_objects_lights_collect",
    "searchlights_lights_collect",
];
const TEX_RESET: usize = 0;
const SCREEN_SIZE: usize = 1;
const RESET_FADE: usize = 2;
const FADE_MODE: usize = 3;
const GLOBAL_C8: usize = 4;
const SAMPLER_PUSH: usize = 5;
const RESET_SAMPLERS: usize = 6;
const FIND_BY_HASH: usize = 7;
const FIND_CONSTANT: usize = 8;
const HUD_WIDTH: usize = 9;
const TIME_OF_DAY: usize = 10;
const GLOBALS_UPDATE: usize = 11;
const VEHICLE_LIGHTS: usize = 12;
const EFFECT_LIGHTS: usize = 13;
const SEARCHLIGHT_LIGHTS: usize = 14;

static COUNTS: [AtomicU32; 15] = [const { AtomicU32::new(0) }; 15];
/// Shadow-check mismatches (only the pure functions are shadowed).
static MISMATCHES: [AtomicU32; 15] = [const { AtomicU32::new(0) }; 15];
/// Relocated copies of the pure originals, for the shadow checks (0 = not available).
static ORIGINAL: [AtomicUsize; 15] = [const { AtomicUsize::new(0) }; 15];
/// game_time_of_day_fraction calls answered by the original because the x87 was not at 53 bits.
static TOD_FALLBACKS: AtomicU32 = AtomicU32::new(0);

/// Shadow-check this many calls of each pure function.
const SHADOW_CALLS: u32 = 5000;

fn bump(i: usize) -> u32 {
    COUNTS[i].fetch_add(1, Ordering::Relaxed)
}

/// The relocated original to shadow call `n` against, or 0 once past the shadow window.
fn shadow_original(i: usize, n: u32) -> usize {
    if n < SHADOW_CALLS { ORIGINAL[i].load(Ordering::Relaxed) } else { 0 }
}

/// Record one shadow comparison. True when it mismatched: the caller then returns the original's
/// result.
fn shadow_mismatch(i: usize, n: u32, same: bool, what: impl FnOnce() -> String) -> bool {
    if !same {
        let m = MISMATCHES[i].fetch_add(1, Ordering::Relaxed) + 1;
        if m <= 10 {
            log(&format!("port_render: {} mismatch (call {n}): {}", NAMES[i], what()));
        }
    }
    if n + 1 == SHADOW_CALLS {
        log(&format!(
            "port_render: {}: {SHADOW_CALLS} calls shadowed, {} mismatched",
            NAMES[i],
            MISMATCHES[i].load(Ordering::Relaxed)
        ));
    }
    !same
}

/// The graphics context these functions use: `*(*(fs:[0x2C]) + 0x58)`.
unsafe fn ctx() -> usize {
    let tls: u32;
    unsafe {
        std::arch::asm!("mov {}, dword ptr fs:[0x2C]", out(reg) tls, options(nostack, readonly, preserves_flags));
        rd(rd(tls as usize) as usize + 0x58) as usize
    }
}

/// An f32 moved through the x87 (`fld dword` then `fstp dword`): bit-exact, except that a
/// signalling NaN comes out quiet.
fn x87_pass(bits: u32) -> u32 {
    if bits & 0x7F80_0000 == 0x7F80_0000 && bits & 0x003F_FFFF != 0 && bits & 0x0040_0000 == 0 {
        bits | 0x0040_0000
    } else {
        bits
    }
}

/// The x87 precision-control field: 0 = 24-bit, 2 = 53-bit, 3 = 64-bit.
fn fpu_precision() -> u16 {
    let mut cw: u16 = 0;
    unsafe {
        std::arch::asm!("fnstcw word ptr [{p}]", p = in(reg) &mut cw as *mut u16, options(nostack, preserves_flags));
    }
    (cw >> 8) & 3
}

/// Call a cdecl `f(f32)` that returns on the x87 stack, stored to f32 as the callers store it.
unsafe fn call_f32_arg(f: usize, a: f32) -> f32 {
    let mut out = 0f32;
    unsafe {
        std::arch::asm!(
            "push edi",
            "push {a}",
            "call {f}",
            "add esp, 4",
            "pop edi",
            "fstp dword ptr [edi]",
            a = in(reg) a.to_bits(),
            f = in(reg) f,
            in("edi") &mut out as *mut f32,
            clobber_abi("C"),
        );
    }
    out
}

/// One ring record of dwords at the write pointer, which then advances by the record size.
unsafe fn ring_put(words: &[u32]) {
    unsafe {
        let w = rd(RING_WRITE) as usize;
        for (k, &v) in words.iter().enumerate() {
            wd(w + k * 4, v);
        }
        wd(RING_WRITE, rd(RING_WRITE).wrapping_add(words.len() as u32 * 4));
    }
}

// --- gfx_texture_cache_reset (0x5211F0) -------------------------------------------------------

/// The per-stage bitmap-handle cache (0xE84AA8, 16 dwords) to -1. The original writes only EAX
/// (= -1), so the thunk keeps ECX / EDX (one caller tests DL right after the call).
extern "C" fn texture_cache_reset() -> u32 {
    bump(TEX_RESET);
    unsafe {
        for k in 0..16 {
            wd(0x00E8_4AA8 + k * 4, 0xFFFF_FFFF);
        }
    }
    0xFFFF_FFFF
}

keep_ecx_edx!(texture_cache_reset_thunk, texture_cache_reset);

// --- gfx_set_screen_size_constants (0xD1A400) -------------------------------------------------

/// cdecl (f32 w, f32 h): ctx+0x670.. = {w, h, 1/w, 1/h}, then the PS and VS c9 records copied
/// back from ctx. Each reciprocal is rounded once to f32 whatever the x87 precision (a division
/// double-rounds innocuously at 53 and 64 bits), so the f32 division matches.
extern "C" fn screen_size_constants(w: u32, h: u32) {
    bump(SCREEN_SIZE);
    unsafe {
        let c = ctx();
        let (w, h) = (x87_pass(w), x87_pass(h));
        wd(c + 0x670, w);
        wd(c + 0x674, h);
        wf(c + 0x678, 1.0f32 / f32::from_bits(w));
        wf(c + 0x67C, 1.0f32 / f32::from_bits(h));
        for kind in [6u32, 7] {
            ring_put(&[kind, 9, 1, rd(c + 0x670), rd(c + 0x674), rd(c + 0x678), rd(c + 0x67C)]);
        }
    }
}

// --- gfx_reset_instance_fade (0xD1A4D0) / gfx_set_fade_mode_flag (0xD1A6D0) ------------------

/// The PS c4 record both write: {7, 4, 1, x, ctx+0x6EC, 0.0, ctx+0x6E0}.
unsafe fn fade_record(c: usize, x: f32) {
    unsafe {
        ring_put(&[7, 4, 1, x.to_bits(), x87_pass(rd(c + 0x6EC)), 0, x87_pass(rd(c + 0x6E0))]);
    }
}

/// cdecl (u8 reset): reset -> mode byte 1 and both fades 1.0; then always the c4 record, with
/// x = 0.0 while the mode byte is set, else 1.0.
extern "C" fn reset_instance_fade(reset: u32) {
    bump(RESET_FADE);
    unsafe {
        let c = ctx();
        if reset as u8 != 0 {
            wb(c + 0x6E8, 1);
            wf(c + 0x6E0, 1.0);
            wf(c + 0x6EC, 1.0);
        }
        fade_record(c, if rb(c + 0x6E8) != 0 { 0.0 } else { 1.0 });
    }
}

/// CL = flag: stored in the mode byte; only when it changed, the c4 record with x = flag ? 0 : 1.
extern "C" fn fade_mode_flag(flag: u32) {
    bump(FADE_MODE);
    unsafe {
        let c = ctx();
        let flag = flag as u8;
        let changed = rb(c + 0x6E8) != flag;
        wb(c + 0x6E8, flag);
        if changed {
            fade_record(c, if flag != 0 { 0.0 } else { 1.0 });
        }
    }
}

#[unsafe(naked)]
extern "C" fn fade_mode_flag_thunk_old() {
    std::arch::naked_asm!("push ecx", "call {f}", "add esp, 4", "ret", f = sym fade_mode_flag)
}

// --- gfx_set_global_constants_c8 (0xD1A070) ---------------------------------------------------

/// ECX = &f32[4]: ctx+0x6A0.. = the four floats, then the PS and VS c8 records copied back from
/// ctx.
extern "C" fn global_constants_c8(v: u32) {
    bump(GLOBAL_C8);
    unsafe {
        let c = ctx();
        for k in 0..4 {
            wd(c + 0x6A0 + k * 4, x87_pass(rd(v as usize + k * 4)));
        }
        for kind in [6u32, 7] {
            ring_put(&[kind, 8, 1, rd(c + 0x6A0), rd(c + 0x6A4), rd(c + 0x6A8), rd(c + 0x6AC)]);
        }
    }
}

#[unsafe(naked)]
extern "C" fn global_constants_c8_thunk_old() {
    std::arch::naked_asm!("push ecx", "call {f}", "add esp, 4", "ret", f = sym global_constants_c8)
}

// --- gfx_sampler_state_push (0xD17E20) --------------------------------------------------------

/// EAX = sampler, EDX = type, cdecl (value). A full 64-entry stack (ctx+0x304) drops the push
/// AND the set. Otherwise entry ctx + 4 + count * 12 = {sampler, type, cached value}, count += 1,
/// then gfx_cmd_set_sampler_state (ESI = sampler, EDX = type, ECX = value). EDX survives every
/// path of the original and three callers read it afterwards: the thunk keeps it.
extern "C" fn sampler_state_push(sampler: u32, ty: u32, value: u32) {
    bump(SAMPLER_PUSH);
    unsafe {
        let c = ctx();
        let count = rd(c + 0x304);
        if count >= 0x40 {
            return;
        }
        let entry = c.wrapping_add(count as usize * 12 + 4);
        wd(c + 0x304, count.wrapping_add(1));
        let idx = (sampler << 4).wrapping_add(ty);
        wd(entry, sampler);
        wd(entry + 4, ty);
        wd(entry + 8, rd((SAMPLER_CACHE as u32).wrapping_add(idx.wrapping_mul(4)) as usize));
        call_regs(GFX_CMD_SET_SAMPLER_STATE, idx, value, ty, sampler, entry as u32, &[]);
    }
}

#[unsafe(naked)]
extern "C" fn sampler_state_push_thunk_old() {
    std::arch::naked_asm!(
        "push ecx",
        "push edx",
        "push dword ptr [esp + 12]",
        "push edx",
        "push eax",
        "call {f}",
        "add esp, 12",
        "pop edx",
        "pop ecx",
        "ret",
        f = sym sampler_state_push,
    )
}

// --- gfx_reset_sampler_states (0xD174E0) ------------------------------------------------------

/// A cached SetSamplerState written straight into the ring: {0x13, sampler, type, value}.
unsafe fn sampler_set(s: u32, ty: u32, v: u32) {
    unsafe {
        let c = SAMPLER_CACHE + (s * 16 + ty) as usize * 4;
        if rd(c) != v {
            wd(c, v);
            ring_put(&[0x13, s, ty, v]);
        }
    }
}

/// Samplers 0..14: ADDRESSU/V/W (1, 2, 3) = WRAP; with the anisotropy `[0xE84A30]` (read once)
/// > 0 (signed): MIP (7) = POINT, MAG (5) = LINEAR, MIN (6) = ANISOTROPIC, MAXANISOTROPY (0xA) =
/// aniso unless 0xBAADF00D (dead: that is negative); else 7 = 1, 5 = 2, 6 = 2. Sampler 15:
/// 7 = 0, 5 = 1, 6 = 1, then 1, 2, 3 = CLAMP.
extern "C" fn reset_sampler_states() {
    bump(RESET_SAMPLERS);
    unsafe {
        let aniso = rd(0x00E8_4A30);
        for s in 0..15 {
            sampler_set(s, 1, 1);
            sampler_set(s, 2, 1);
            sampler_set(s, 3, 1);
            if (aniso as i32) > 0 {
                sampler_set(s, 7, 1);
                sampler_set(s, 5, 2);
                sampler_set(s, 6, 3);
                if aniso != 0xBAAD_F00D {
                    sampler_set(s, 0xA, aniso);
                }
            } else {
                sampler_set(s, 7, 1);
                sampler_set(s, 5, 2);
                sampler_set(s, 6, 2);
            }
        }
        sampler_set(15, 7, 0);
        sampler_set(15, 5, 1);
        sampler_set(15, 6, 1);
        sampler_set(15, 1, 3);
        sampler_set(15, 2, 3);
        sampler_set(15, 3, 3);
    }
}

// --- gfx_shader_find_by_hash (0xD19C60) -------------------------------------------------------

/// EDX = hash -> EAX: linear probing over the 512 slots {hash, shader} at 0x2301CF8; an empty
/// slot (shader -1) ends the search with the default `[0x2302CF8]`. EDX is preserved.
fn find_by_hash(hash: u32) -> u32 {
    unsafe {
        let mut i = hash & 0x1FF;
        loop {
            let slot = 0x0230_1CF8 + i as usize * 8;
            if rd(slot + 4) == 0xFFFF_FFFF {
                return rd(0x0230_2CF8);
            }
            if rd(slot) == hash {
                return rd(slot + 4);
            }
            i = (i + 1) & 0x1FF;
        }
    }
}

extern "C" fn find_by_hash_checked(hash: u32) -> u32 {
    let n = bump(FIND_BY_HASH);
    let ours = find_by_hash(hash);
    let orig = shadow_original(FIND_BY_HASH, n);
    if orig != 0 {
        let theirs = unsafe { call_regs(orig, 0, 0, hash, 0, 0, &[]) };
        if shadow_mismatch(FIND_BY_HASH, n, theirs == ours, || {
            format!("hash {hash:#x}: original {theirs:#x}, Rust {ours:#x}")
        }) {
            return theirs;
        }
    }
    ours
}

#[unsafe(naked)]
extern "C" fn find_by_hash_thunk_old() {
    std::arch::naked_asm!(
        "push ecx",
        "push edx",
        "push edx",
        "call {f}",
        "add esp, 4",
        "pop edx",
        "pop ecx",
        "ret",
        f = sym find_by_hash_checked,
    )
}

// --- gfx_shader_find_constant (0xCF4A40) ------------------------------------------------------

/// The s16 index of the first of `n` {hash, s16} entries at `p` whose hash matches.
unsafe fn find_in(p: u32, n: i32, hash: u32) -> Option<u32> {
    unsafe {
        for i in 0..n {
            let e = p.wrapping_add(i as u32 * 8) as usize;
            if rd(e) == hash {
                return Some(std::ptr::read_unaligned((e + 4) as *const i16) as i32 as u32);
            }
        }
    }
    None
}

/// EAX = shader record, cdecl (hash) -> EAX: the first table (s16 count at +0xC, entries at
/// [+0x20]), then the second (+0xE, [+0x24]); -1 when neither holds it.
fn find_constant(rec: u32, hash: u32) -> u32 {
    unsafe {
        let r = rec as usize;
        let n1 = std::ptr::read_unaligned((r + 0xC) as *const i16) as i32;
        if n1 > 0 {
            if let Some(v) = find_in(rd(r + 0x20), n1, hash) {
                return v;
            }
        }
        let n2 = std::ptr::read_unaligned((r + 0xE) as *const i16) as i32;
        if n2 > 0 {
            if let Some(v) = find_in(rd(r + 0x24), n2, hash) {
                return v;
            }
        }
    }
    0xFFFF_FFFF
}

extern "C" fn find_constant_checked(rec: u32, hash: u32) -> u32 {
    let n = bump(FIND_CONSTANT);
    let ours = find_constant(rec, hash);
    let orig = shadow_original(FIND_CONSTANT, n);
    if orig != 0 {
        let theirs = unsafe { call_regs(orig, rec, 0, 0, 0, 0, &[hash]) };
        if shadow_mismatch(FIND_CONSTANT, n, theirs == ours, || {
            format!("record {rec:#x} hash {hash:#x}: original {theirs:#x}, Rust {ours:#x}")
        }) {
            return theirs;
        }
    }
    ours
}

/// EAX = record, [esp + 4] = hash. ECX / EDX are written on every path of the original.
#[unsafe(naked)]
extern "C" fn find_constant_thunk_old() {
    std::arch::naked_asm!(
        "push dword ptr [esp + 4]",
        "push eax",
        "call {f}",
        "add esp, 8",
        "ret",
        f = sym find_constant_checked,
    )
}

// --- gfx_hud_virtual_width (0xD09B20) ---------------------------------------------------------

/// The double at 0xE5C080: 1.45 rounded to f32, then widened.
const HUD_WIDE_RATIO: f64 = f64::from_bits(0x3FF7_3333_4000_0000);
/// `_ftol2_sse`'s "SSE2 present" flag.
const FTOL_SSE2: usize = 0x034A_536C;

/// `_ftol2_sse` (0xDA0140) on ST0 = q, low 32 bits: with SSE2, cvttsd2si (0x80000000 for NaN or
/// out of range); without, the x87 truncation to 64 bits (0 for NaN or beyond 2^63).
unsafe fn ftol2_sse(q: f64) -> u32 {
    if unsafe { rd(FTOL_SSE2) } != 0 {
        if q.is_nan() || q >= 2_147_483_648.0 || q <= -2_147_483_649.0 { 0x8000_0000 } else { q as i32 as u32 }
    } else if q.abs() < 9_223_372_036_854_775_808.0 {
        q as i64 as u32
    } else {
        0
    }
}

/// -> EAX: base = 1280 when w / h (back buffer 0x22FDC1C / 0x22FDC20) > 1.45f (an f64 compare;
/// NaN gives 640), else 640; p = f32(base * [0x252A324]); p + 0.5, or p - 0.5 when p < 0 or
/// NaN; truncated by _ftol2_sse. At 24-bit x87 precision the quotient and the rounding step are
/// rounded to f32 as the x87 would; the product rounds once to f32 at any precision.
fn hud_virtual_width() -> u32 {
    unsafe {
        let pc = fpu_precision();
        let mut ratio = rd(0x022F_DC1C) as i32 as f64 / rd(0x022F_DC20) as i32 as f64;
        if pc == 0 {
            ratio = ratio as f32 as f64;
        }
        let base = if ratio > HUD_WIDE_RATIO { 1280.0f64 } else { 640.0 };
        let p = (base * rf(0x0252_A324) as f64) as f32 as f64;
        let mut q = if p < 0.0 || p.is_nan() { p - 0.5 } else { p + 0.5 };
        if pc == 0 {
            q = q as f32 as f64;
        }
        ftol2_sse(q)
    }
}

extern "C" fn hud_virtual_width_checked() -> u32 {
    let n = bump(HUD_WIDTH);
    let ours = hud_virtual_width();
    let orig = shadow_original(HUD_WIDTH, n);
    if orig != 0 {
        let theirs = unsafe { call_regs(orig, 0, 0, 0, 0, 0, &[]) };
        if shadow_mismatch(HUD_WIDTH, n, theirs == ours, || {
            format!("original {}, Rust {} (x87 precision {})", theirs as i32, ours as i32, fpu_precision())
        }) {
            return theirs;
        }
    }
    ours
}

// The SSE2 path of the original leaves ECX and EDX untouched: keep both.
keep_ecx_edx!(hud_virtual_width_thunk, hud_virtual_width_checked);

// --- game_time_of_day_fraction (0x523FF0) -----------------------------------------------------

// The doubles at 0xE5C780 / 0xE5C778 / 0xE5C770: 1/24, 1/1440 and 1/86400 rounded to f32, widened.
const TOD_PER_HOUR: f64 = f64::from_bits(0x3FA5_553F_0000_0000);
const TOD_PER_MINUTE: f64 = f64::from_bits(0x3F46_C16B_2000_0000);
const TOD_PER_SECOND: f64 = f64::from_bits(0x3EE8_45C8_2000_0000);

/// -> ST0. While `[0x2528B48]` == 1, `[0x2528B49]` == 0 and `[0x2527B77]` == 0: the f32
/// 0xE8AF6C[`[0x2A4D138]`]. Otherwise f32(h * c_h + m * c_m + s * c_s) over the clock bytes
/// 0x140E72C / D / E, left to right. That is exact in f64 only at 53-bit x87 precision: at
/// another precision this returns None when `exact_only`.
fn time_of_day(exact_only: bool) -> Option<f32> {
    unsafe {
        if rb(0x0252_8B48) == 1 && rb(0x0252_8B49) == 0 && rb(0x0252_7B77) == 0 {
            return Some(rf((0x00E8_AF6Cu32).wrapping_add(rd(0x02A4_D138).wrapping_mul(4)) as usize));
        }
        if exact_only && fpu_precision() != 2 {
            return None;
        }
        let h = rb(0x0140_E72C) as f64;
        let m = rb(0x0140_E72D) as f64;
        let s = rb(0x0140_E72E) as f64;
        Some((h * TOD_PER_HOUR + m * TOD_PER_MINUTE + s * TOD_PER_SECOND) as f32)
    }
}

extern "C" fn time_of_day_checked() -> f32 {
    let n = bump(TIME_OF_DAY);
    let copy = ORIGINAL[TIME_OF_DAY].load(Ordering::Relaxed);
    let ours = match time_of_day(copy != 0) {
        Some(v) => v,
        None => {
            TOD_FALLBACKS.fetch_add(1, Ordering::Relaxed);
            return unsafe { call_f32(copy) };
        }
    };
    let orig = shadow_original(TIME_OF_DAY, n);
    if orig != 0 {
        let theirs = unsafe { call_f32(orig) };
        if shadow_mismatch(TIME_OF_DAY, n, theirs.to_bits() == ours.to_bits(), || {
            format!("original {theirs}, Rust {ours}")
        }) {
            return theirs;
        }
    }
    ours
}

// The original leaves ECX alone on one path and EDX is never meaningful: keep both anyway.
keep_ecx_edx!(time_of_day_thunk, time_of_day_checked);

// --- render_global_constants_update (0x524060) ------------------------------------------------

/// Game thread. 0x25273C4.. = {render_shader_time_seconds(), game_time_of_day_fraction(),
/// 0x4D9230(that fraction) (an x87 curve, kept original), `[0xE9852C]` when `[0x2527520]` == 1
/// else 1.0}, then gfx_set_global_constants_c8(ECX = 0x25273C4). The original's push / pop ECX
/// pair hands ECX back unchanged: the thunk keeps it.
extern "C" fn render_global_constants_update() {
    bump(GLOBALS_UPDATE);
    unsafe {
        wf(0x0252_73C4, call_f32(0x0052_3FA0)); // render_shader_time_seconds
        wf(0x0252_73C8, call_f32(0x0052_3FF0)); // game_time_of_day_fraction
        wf(0x0252_73CC, call_f32_arg(0x004D_9230, rf(0x0252_73C8)));
        if rd(0x0252_7520) == 1 {
            wd(0x0252_73D0, x87_pass(rd(0x00E9_852C)));
        } else {
            wf(0x0252_73D0, 1.0);
        }
        call_regs(0x00D1_A070, 0, 0x0252_73C4, 0, 0, 0, &[]); // gfx_set_global_constants_c8
    }
}

keep_ecx_edx!(render_global_constants_update_thunk_old, render_global_constants_update);

// --- the three light collectors of game_render_func step 3 ------------------------------------

/// vehicles_lights_collect (0xAE0FD0): 0xAD89A0(EAX = v) over the vehicle lists 0x22A84E0 and
/// 0x22A84D4 (link +0x84DC), each stop test against the live head.
extern "C" fn vehicles_lights_collect() {
    bump(VEHICLE_LIGHTS);
    unsafe {
        for head in [0x022A_84E0usize, 0x022A_84D4] {
            walk_b(head, 0x84DC, |v| {
                call_regs(0x00AD_89A0, v, 0, 0, v, 0, &[]);
            });
        }
    }
}

/// effect_objects_lights_collect (0x505350): 0x508750(cdecl o) over the list at 0xF9F684 (link
/// +0xB4), the head read once.
extern "C" fn effect_objects_lights_collect() {
    bump(EFFECT_LIGHTS);
    unsafe {
        let head = rd(0x00F9_F684);
        walk_b_fixed(0x00F9_F684, 0xB4, |o| {
            call_regs(0x0050_8750, 0, 0, 0, o, head, &[o]);
        });
    }
}

/// searchlights_lights_collect (0x9556A0): 0x954D50(EAX = o) over the list at 0x215E0C0 (link
/// +0xB4), the head read once.
extern "C" fn searchlights_lights_collect() {
    bump(SEARCHLIGHT_LIGHTS);
    unsafe {
        let head = rd(0x0215_E0C0);
        walk_b_fixed(0x0215_E0C0, 0xB4, |o| {
            call_regs(0x0095_4D50, o, 0, 0, o, head, &[]);
        });
    }
}

keep_ecx_edx!(vehicles_lights_collect_thunk_old, vehicles_lights_collect);
keep_ecx_edx!(effect_objects_lights_collect_thunk_old, effect_objects_lights_collect);
keep_ecx_edx!(searchlights_lights_collect_thunk_old, searchlights_lights_collect);

// --- register-exact ports (judge v3) ------------------------------------------------------------
//
// These run behind a `pushad` thunk that also keeps XMM0-7, and play the original's register effects on
// the block (`RP`): every path leaves ECX / EDX / EAX as the original does, and callees get the live
// registers through `rcx` (the callee's results come back into the block).

/// What a thunk hands to its handler: XMM0-7, then the `pushad` block (lowest address first).
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct RP {
    xmm: [[u32; 4]; 8],
    edi: u32,
    esi: u32,
    ebp: u32,
    esp: u32,
    ebx: u32,
    edx: u32,
    ecx: u32,
    eax: u32,
}

macro_rules! rthunk {
    ($name:ident, $f:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            std::arch::naked_asm!(
                "pushad",
                "sub esp, 128",
                "movups xmmword ptr [esp], xmm0",
                "movups xmmword ptr [esp + 16], xmm1",
                "movups xmmword ptr [esp + 32], xmm2",
                "movups xmmword ptr [esp + 48], xmm3",
                "movups xmmword ptr [esp + 64], xmm4",
                "movups xmmword ptr [esp + 80], xmm5",
                "movups xmmword ptr [esp + 96], xmm6",
                "movups xmmword ptr [esp + 112], xmm7",
                "mov eax, esp",
                "lea ecx, [esp + 164]",
                "push ecx",
                "push eax",
                "call {f}",
                "add esp, 8",
                "movups xmm0, xmmword ptr [esp]",
                "movups xmm1, xmmword ptr [esp + 16]",
                "movups xmm2, xmmword ptr [esp + 32]",
                "movups xmm3, xmmword ptr [esp + 48]",
                "movups xmm4, xmmword ptr [esp + 64]",
                "movups xmm5, xmmword ptr [esp + 80]",
                "movups xmm6, xmmword ptr [esp + 96]",
                "movups xmm7, xmmword ptr [esp + 112]",
                "add esp, 128",
                "popad",
                "ret",
                f = sym $f,
            )
        }
    };
}

/// Stack words handed to a callee: its own arguments, then the original's frame above them.
const RFW: usize = 12;

/// `own` (top first), the original's return address, then the caller's own stack arguments.
unsafe fn rfr(a: *const u32, own: &[u32]) -> [u32; RFW] {
    let mut w = [0u32; RFW];
    let mut n = 0;
    for &v in own {
        w[n] = v;
        n += 1;
    }
    w[n] = unsafe { *a.sub(1) };
    n += 1;
    let mut i = 0;
    while n < RFW {
        w[n] = unsafe { *a.add(i) };
        n += 1;
        i += 1;
    }
    w
}

/// Call `f` with every register and XMM0-7 of `c` and the words `w`; the callee pops none of them. What the
/// callee leaves goes back into `c`.
unsafe fn rcx(f: usize, c: &mut RP, w: &[u32; RFW]) {
    let blk: [u32; 3] = [f as u32, w.as_ptr() as u32, c as *mut RP as u32];
    unsafe {
        std::arch::asm!(
            "push ebx", "push esi", "push edi", "push ebp",
            "mov ebx, eax",
            "push dword ptr [ebx + 8]",
            "push dword ptr [ebx]",
            "mov esi, [ebx + 4]",
            "mov ecx, 12",
            "2:",
            "push dword ptr [esi + ecx*4 - 4]",
            "dec ecx",
            "jnz 2b",
            "mov eax, [ebx + 8]",
            "movups xmm0, [eax]", "movups xmm1, [eax + 16]", "movups xmm2, [eax + 32]", "movups xmm3, [eax + 48]",
            "movups xmm4, [eax + 64]", "movups xmm5, [eax + 80]", "movups xmm6, [eax + 96]", "movups xmm7, [eax + 112]",
            "mov edi, [eax + 128]", "mov esi, [eax + 132]", "mov ebp, [eax + 136]", "mov ebx, [eax + 144]",
            "mov edx, [eax + 148]", "mov ecx, [eax + 152]", "mov eax, [eax + 156]",
            "call dword ptr [esp + 48]",
            "add esp, 48",
            "push eax",
            "mov eax, [esp + 8]",
            "movups [eax], xmm0", "movups [eax + 16], xmm1", "movups [eax + 32], xmm2", "movups [eax + 48], xmm3",
            "movups [eax + 64], xmm4", "movups [eax + 80], xmm5", "movups [eax + 96], xmm6", "movups [eax + 112], xmm7",
            "mov [eax + 128], edi", "mov [eax + 132], esi", "mov [eax + 136], ebp", "mov [eax + 144], ebx",
            "mov [eax + 148], edx", "mov [eax + 152], ecx",
            "pop ecx",
            "mov [eax + 156], ecx",
            "add esp, 8",
            "pop ebp", "pop edi", "pop esi", "pop ebx",
            inout("eax") blk.as_ptr() => _,
            out("ecx") _, out("edx") _,
            clobber_abi("C"),
        );
    }
}

/// `fs:[0x2C]`.
fn tls_ptr() -> u32 {
    let tls: u32;
    unsafe {
        std::arch::asm!("mov {}, dword ptr fs:[0x2C]", out(reg) tls, options(nostack, readonly, preserves_flags));
    }
    tls
}

/// `mov eax, fs:[0x2C]; mov ecx, [eax]; mov eax, [ecx + 0x58]` on the block: EAX = the graphics context.
unsafe fn load_ctx_eax_ecx(r: &mut RP) -> usize {
    unsafe {
        r.eax = tls_ptr();
        r.ecx = rd(r.eax as usize);
        r.eax = rd(r.ecx as usize + 0x58);
        r.eax as usize
    }
}

rthunk!(sampler_state_push_thunk, sampler_state_push_r);
unsafe extern "C" fn sampler_state_push_r(r: &mut RP, a: *const u32) {
    bump(SAMPLER_PUSH);
    unsafe {
        let (esi0, edi0) = (r.esi, r.edi);
        r.esi = r.eax;
        let c = load_ctx_eax_ecx(r);
        if rd(c + 0x304) >= 0x40 {
            r.esi = esi0;
            return;
        }
        r.ecx = rd(c + 0x304);
        r.edi = (c as u32).wrapping_add(r.ecx.wrapping_mul(12)).wrapping_add(4);
        r.ecx = r.ecx.wrapping_add(1);
        wd(c + 0x304, r.ecx);
        r.eax = (r.esi << 4).wrapping_add(r.edx);
        wd(r.edi as usize, r.esi);
        wd(r.edi as usize + 4, r.edx);
        r.ecx = rd((SAMPLER_CACHE as u32).wrapping_add(r.eax.wrapping_mul(4)) as usize);
        wd(r.edi as usize + 8, r.ecx);
        r.ecx = *a;
        rcx(GFX_CMD_SET_SAMPLER_STATE, r, &rfr(a, &[edi0, esi0]));
        r.edi = edi0;
        r.esi = esi0;
    }
}

rthunk!(find_by_hash_thunk, find_by_hash_r);
unsafe extern "C" fn find_by_hash_r(r: &mut RP, _a: *const u32) {
    bump(FIND_BY_HASH);
    unsafe {
        let hash = r.edx;
        let mut i = hash & 0x1FF;
        loop {
            let slot = 0x0230_1CF8 + i as usize * 8;
            r.eax = i;
            r.ecx = slot as u32;
            if rd(slot + 4) == 0xFFFF_FFFF {
                r.eax = rd(0x0230_2CF8);
                return;
            }
            if rd(slot) == hash {
                r.eax = rd(slot + 4);
                return;
            }
            i = (i + 1) & 0x1FF;
        }
    }
}

unsafe fn rd16s(p: usize) -> u32 {
    unsafe { std::ptr::read_unaligned(p as *const i16) as i32 as u32 }
}

rthunk!(find_constant_thunk, find_constant_r);
unsafe extern "C" fn find_constant_r(r: &mut RP, a: *const u32) {
    bump(FIND_CONSTANT);
    unsafe {
        let (ebx0, esi0, edi0) = (r.ebx, r.esi, r.edi);
        r.ebx = *a;
        r.esi = r.eax;
        r.ecx = rd16s(r.esi as usize + 0xC);
        r.eax = 0;
        if (r.ecx as i32) > 0 {
            r.edi = rd(r.esi as usize + 0x20);
            r.edx = r.edi;
            loop {
                if r.ebx == rd(r.edx as usize) {
                    r.eax = rd16s(r.edi as usize + r.eax as usize * 8 + 4);
                    r.ebx = ebx0;
                    r.esi = esi0;
                    r.edi = edi0;
                    return;
                }
                r.eax = r.eax.wrapping_add(1);
                r.edx = r.edx.wrapping_add(8);
                if (r.eax as i32) >= (r.ecx as i32) {
                    break;
                }
            }
        }
        r.edx = rd16s(r.esi as usize + 0xE);
        r.eax = 0;
        if (r.edx as i32) > 0 {
            r.esi = rd(r.esi as usize + 0x24);
            r.ecx = r.esi;
            loop {
                if r.ebx == rd(r.ecx as usize) {
                    r.eax = rd16s(r.esi as usize + r.eax as usize * 8 + 4);
                    r.ebx = ebx0;
                    r.esi = esi0;
                    r.edi = edi0;
                    return;
                }
                r.eax = r.eax.wrapping_add(1);
                r.ecx = r.ecx.wrapping_add(8);
                if (r.eax as i32) >= (r.edx as i32) {
                    break;
                }
            }
        }
        r.eax = 0xFFFF_FFFF;
        r.ebx = ebx0;
        r.esi = esi0;
        r.edi = edi0;
    }
}

/// The ring record both ps / vs constant writers emit at the write pointer.
unsafe fn ring_rec(kind: u32, reg: u32, words: [u32; 4]) {
    unsafe {
        let p = rd(RING_WRITE) as usize;
        wd(p, kind);
        wd(p + 4, reg);
        wd(p + 8, 1);
        for (k, w) in words.iter().enumerate() {
            wd(p + 0xC + k * 4, *w);
        }
        wd(RING_WRITE, (p as u32).wrapping_add(0x1C));
    }
}

rthunk!(global_constants_c8_thunk, global_constants_c8_r);
unsafe extern "C" fn global_constants_c8_r(r: &mut RP, _a: *const u32) {
    bump(GLOBAL_C8);
    unsafe {
        let v = r.ecx as usize;
        let c = rd(rd(tls_ptr() as usize) as usize + 0x58) as usize;
        for k in 0..4 {
            wd(c + 0x6A0 + k * 4, x87_pass(rd(v + k * 4)));
        }
        let w = [rd(c + 0x6A0), rd(c + 0x6A4), rd(c + 0x6A8), rd(c + 0x6AC)];
        let p = rd(RING_WRITE);
        ring_rec(6, 8, w);
        ring_rec(7, 8, w);
        r.ecx = p.wrapping_add(0x1C);
        r.edx = w[2];
        r.eax = w[3];
    }
}

rthunk!(screen_size_constants_thunk, screen_size_constants_r);
unsafe extern "C" fn screen_size_constants_r(r: &mut RP, a: *const u32) {
    bump(SCREEN_SIZE);
    unsafe {
        let c = ctx();
        let (w, h) = (x87_pass(*a), x87_pass(*a.add(1)));
        wd(c + 0x670, w);
        wd(c + 0x674, h);
        wf(c + 0x678, 1.0f32 / f32::from_bits(w));
        wf(c + 0x67C, 1.0f32 / f32::from_bits(h));
        let words = [rd(c + 0x670), rd(c + 0x674), rd(c + 0x678), rd(c + 0x67C)];
        let p = rd(RING_WRITE);
        ring_rec(6, 9, words);
        ring_rec(7, 9, words);
        r.ecx = p.wrapping_add(0x1C);
        r.edx = words[2];
        r.eax = words[3];
    }
}

rthunk!(reset_instance_fade_thunk, reset_instance_fade_r);
unsafe extern "C" fn reset_instance_fade_r(r: &mut RP, a: *const u32) {
    bump(RESET_FADE);
    unsafe {
        let c = ctx();
        if (*a as u8) != 0 {
            wb(c + 0x6E8, 1);
            wf(c + 0x6E0, 1.0);
            wf(c + 0x6EC, 1.0);
        }
        let x = if rb(c + 0x6E8) != 0 { 0.0f32 } else { 1.0 };
        let p = rd(RING_WRITE);
        ring_put(&[7, 4, 1, x.to_bits(), x87_pass(rd(c + 0x6EC)), 0, x87_pass(rd(c + 0x6E0))]);
        r.eax = p;
        r.ecx = x87_pass(rd(c + 0x6E0));
        r.edx = 0;
    }
}

rthunk!(fade_mode_flag_thunk, fade_mode_flag_r);
unsafe extern "C" fn fade_mode_flag_r(r: &mut RP, _a: *const u32) {
    bump(FADE_MODE);
    unsafe {
        let root = rd(tls_ptr() as usize);
        let c = rd(root as usize + 0x58) as usize;
        let flag = r.ecx as u8;
        let changed = rb(c + 0x6E8) != flag;
        wb(c + 0x6E8, flag);
        r.eax = c as u32;
        r.edx = (root & !0xFF) | changed as u32;
        if changed {
            let x = if flag != 0 { 0.0f32 } else { 1.0 };
            let p = rd(RING_WRITE);
            ring_put(&[7, 4, 1, x.to_bits(), x87_pass(rd(c + 0x6EC)), 0, x87_pass(rd(c + 0x6E0))]);
            r.eax = p;
            r.ecx = 0;
            r.edx = x87_pass(rd(c + 0x6E0));
        }
    }
}

/// The ring record of a cached sampler state (see `sampler_set`) with the pointer it was written at, or None
/// when the cache already held the value.
unsafe fn sampler_set_p(s: u32, ty: u32, v: u32) -> Option<u32> {
    unsafe {
        let c = SAMPLER_CACHE + (s * 16 + ty) as usize * 4;
        if rd(c) != v {
            wd(c, v);
            let p = rd(RING_WRITE);
            ring_put(&[0x13, s, ty, v]);
            return Some(p);
        }
        None
    }
}

rthunk!(reset_sampler_states_thunk, reset_sampler_states_r);
unsafe extern "C" fn reset_sampler_states_r(r: &mut RP, _a: *const u32) {
    bump(RESET_SAMPLERS);
    unsafe {
        let aniso = rd(0x00E8_4A30);
        for s in 0..15 {
            sampler_set_p(s, 1, 1);
            sampler_set_p(s, 2, 1);
            sampler_set_p(s, 3, 1);
            if (aniso as i32) > 0 {
                sampler_set_p(s, 7, 1);
                sampler_set_p(s, 5, 2);
                sampler_set_p(s, 6, 3);
                if aniso != 0xBAAD_F00D {
                    sampler_set_p(s, 0xA, aniso);
                }
            } else {
                sampler_set_p(s, 7, 1);
                sampler_set_p(s, 5, 2);
                sampler_set_p(s, 6, 2);
            }
        }
        // after the loop EAX = the cache pointer, then the last record written by the sampler-15 sets
        let mut last = 0x022F_56B8u32;
        for (ty, v) in [(7u32, 0u32), (5, 1), (6, 1), (1, 3), (2, 3), (3, 3)] {
            if let Some(p) = sampler_set_p(15, ty, v) {
                last = p;
            }
        }
        r.eax = last;
        r.ecx = 0xF;
        r.edx = 0x10;
    }
}

/// `rcx` for a callee that returns on ST0 (popped as a qword).
unsafe fn rcx_st0(f: usize, c: &mut RP, w: &[u32; RFW]) -> f64 {
    let mut out = 0f64;
    let blk: [u32; 4] = [f as u32, w.as_ptr() as u32, c as *mut RP as u32, &mut out as *mut f64 as u32];
    unsafe {
        std::arch::asm!(
            "push ebx", "push esi", "push edi", "push ebp",
            "mov ebx, eax",
            "push dword ptr [ebx + 12]",
            "push dword ptr [ebx + 8]",
            "push dword ptr [ebx]",
            "mov esi, [ebx + 4]",
            "mov ecx, 12",
            "2:",
            "push dword ptr [esi + ecx*4 - 4]",
            "dec ecx",
            "jnz 2b",
            "mov eax, [ebx + 8]",
            "movups xmm0, [eax]", "movups xmm1, [eax + 16]", "movups xmm2, [eax + 32]", "movups xmm3, [eax + 48]",
            "movups xmm4, [eax + 64]", "movups xmm5, [eax + 80]", "movups xmm6, [eax + 96]", "movups xmm7, [eax + 112]",
            "mov edi, [eax + 128]", "mov esi, [eax + 132]", "mov ebp, [eax + 136]", "mov ebx, [eax + 144]",
            "mov edx, [eax + 148]", "mov ecx, [eax + 152]", "mov eax, [eax + 156]",
            "call dword ptr [esp + 48]",
            "add esp, 48",
            "push eax",
            "mov eax, [esp + 12]",
            "fstp qword ptr [eax]",
            "mov eax, [esp + 8]",
            "movups [eax], xmm0", "movups [eax + 16], xmm1", "movups [eax + 32], xmm2", "movups [eax + 48], xmm3",
            "movups [eax + 64], xmm4", "movups [eax + 80], xmm5", "movups [eax + 96], xmm6", "movups [eax + 112], xmm7",
            "mov [eax + 128], edi", "mov [eax + 132], esi", "mov [eax + 136], ebp", "mov [eax + 144], ebx",
            "mov [eax + 148], edx", "mov [eax + 152], ecx",
            "pop ecx",
            "mov [eax + 156], ecx",
            "add esp, 12",
            "pop ebp", "pop edi", "pop esi", "pop ebx",
            inout("eax") blk.as_ptr() => _,
            out("ecx") _, out("edx") _,
            clobber_abi("C"),
        );
    }
    out
}

rthunk!(render_global_constants_update_thunk, render_global_constants_update_r);
unsafe extern "C" fn render_global_constants_update_r(r: &mut RP, a: *const u32) {
    bump(GLOBALS_UPDATE);
    unsafe {
        let ecx0 = r.ecx;
        let t = rcx_st0(0x0052_3FA0, r, &rfr(a, &[ecx0]));
        wf(0x0252_73C4, t as f32);
        let t = rcx_st0(0x0052_3FF0, r, &rfr(a, &[ecx0]));
        wf(0x0252_73C8, t as f32);
        let arg = x87_pass(rd(0x0252_73C8));
        let t = rcx_st0(0x004D_9230, r, &rfr(a, &[arg, ecx0]));
        wf(0x0252_73CC, t as f32);
        if rd(0x0252_7520) == 1 {
            wd(0x0252_73D0, x87_pass(rd(0x00E9_852C)));
        } else {
            wf(0x0252_73D0, 1.0);
        }
        r.ecx = 0x0252_73C4;
        rcx(0x00D1_A070, r, &rfr(a, &[ecx0]));
        r.ecx = ecx0;
    }
}

rthunk!(vehicles_lights_collect_thunk, vehicles_lights_collect_r);
unsafe extern "C" fn vehicles_lights_collect_r(r: &mut RP, a: *const u32) {
    bump(VEHICLE_LIGHTS);
    unsafe {
        let esi0 = r.esi;
        for head in [0x022A_84E0usize, 0x022A_84D4] {
            r.esi = rd(head);
            if r.esi == 0 {
                continue;
            }
            loop {
                r.eax = r.esi;
                rcx(0x00AD_89A0, r, &rfr(a, &[esi0]));
                r.esi = rd(r.esi as usize + 0x84DC);
                if r.esi == rd(head) || r.esi == 0 {
                    break;
                }
            }
        }
        r.esi = esi0;
    }
}

rthunk!(effect_objects_lights_collect_thunk, effect_objects_lights_collect_r);
unsafe extern "C" fn effect_objects_lights_collect_r(r: &mut RP, a: *const u32) {
    bump(EFFECT_LIGHTS);
    unsafe {
        let (esi0, edi0) = (r.esi, r.edi);
        r.edi = rd(0x00F9_F684);
        r.esi = r.edi;
        if r.esi != 0 {
            loop {
                let o = r.esi;
                rcx(0x0050_8750, r, &rfr(a, &[o, edi0, esi0]));
                r.esi = rd(r.esi as usize + 0xB4);
                if r.esi == r.edi || r.esi == 0 {
                    break;
                }
            }
        }
        r.edi = edi0;
        r.esi = esi0;
    }
}

rthunk!(searchlights_lights_collect_thunk, searchlights_lights_collect_r);
unsafe extern "C" fn searchlights_lights_collect_r(r: &mut RP, a: *const u32) {
    bump(SEARCHLIGHT_LIGHTS);
    unsafe {
        let (esi0, edi0) = (r.esi, r.edi);
        r.edi = rd(0x0215_E0C0);
        r.esi = r.edi;
        if r.edi != 0 {
            loop {
                r.eax = r.esi;
                rcx(0x0095_4D50, r, &rfr(a, &[edi0, esi0]));
                r.esi = rd(r.esi as usize + 0xB4);
                if r.esi == r.edi || r.esi == 0 {
                    break;
                }
            }
        }
        r.edi = edi0;
        r.esi = esi0;
    }
}

// --- install ----------------------------------------------------------------------------------

/// Install this module's replacements (called from hooks::install_all).
pub fn install() {
    // Relocated copies of the pure originals first (relocate checks the same pinned bytes).
    unsafe {
        if let Ok(c) = detour::relocate(0x00D1_9C60, &FIND_BY_HASH_BODY, &[]) {
            ORIGINAL[FIND_BY_HASH].store(c, Ordering::Relaxed);
        }
        if let Ok(c) = detour::relocate(0x00CF_4A40, &FIND_CONSTANT_BODY, &[]) {
            ORIGINAL[FIND_CONSTANT].store(c, Ordering::Relaxed);
        }
        if let Ok(c) = detour::relocate(0x00D0_9B20, &HUD_WIDTH_BODY, &[]) {
            // The two tail jmps to _ftol2_sse, re-aimed from the copy.
            for o in [0x56usize, 0x64] {
                debug_assert_eq!(HUD_WIDTH_BODY[o], 0xE9);
                let rel = (0x00DA_0140i32).wrapping_sub((c + o) as i32 + 5);
                std::ptr::copy_nonoverlapping(rel.to_le_bytes().as_ptr(), (c + o + 1) as *mut u8, 4);
            }
            ORIGINAL[HUD_WIDTH].store(c, Ordering::Relaxed);
        }
        if let Ok(c) = detour::relocate(0x0052_3FF0, &TIME_OF_DAY_BODY, &[]) {
            ORIGINAL[TIME_OF_DAY].store(c, Ordering::Relaxed);
        }
    }
    let ports: [(usize, usize, &[u8], usize); 15] = [
        (TEX_RESET, 0x0052_11F0, &TEXTURE_CACHE_RESET_BODY, texture_cache_reset_thunk as extern "C" fn() as usize),
        (SCREEN_SIZE, 0x00D1_A400, &SCREEN_SIZE_BODY, screen_size_constants_thunk as extern "C" fn() as usize),
        (RESET_FADE, 0x00D1_A4D0, &RESET_FADE_BODY, reset_instance_fade_thunk as extern "C" fn() as usize),
        (FADE_MODE, 0x00D1_A6D0, &FADE_MODE_BODY, fade_mode_flag_thunk as extern "C" fn() as usize),
        (GLOBAL_C8, 0x00D1_A070, &GLOBAL_C8_BODY, global_constants_c8_thunk as extern "C" fn() as usize),
        (SAMPLER_PUSH, 0x00D1_7E20, &SAMPLER_PUSH_BODY, sampler_state_push_thunk as extern "C" fn() as usize),
        (RESET_SAMPLERS, 0x00D1_74E0, &RESET_SAMPLERS_BODY, reset_sampler_states_thunk as extern "C" fn() as usize),
        (FIND_BY_HASH, 0x00D1_9C60, &FIND_BY_HASH_BODY, find_by_hash_thunk as extern "C" fn() as usize),
        (FIND_CONSTANT, 0x00CF_4A40, &FIND_CONSTANT_BODY, find_constant_thunk as extern "C" fn() as usize),
        (HUD_WIDTH, 0x00D0_9B20, &HUD_WIDTH_BODY, hud_virtual_width_thunk as extern "C" fn() as usize),
        (TIME_OF_DAY, 0x0052_3FF0, &TIME_OF_DAY_BODY, time_of_day_thunk as extern "C" fn() as usize),
        (
            GLOBALS_UPDATE,
            0x0052_4060,
            &GLOBALS_UPDATE_BODY,
            render_global_constants_update_thunk as extern "C" fn() as usize,
        ),
        (VEHICLE_LIGHTS, 0x00AE_0FD0, &VEHICLE_LIGHTS_BODY, vehicles_lights_collect_thunk as extern "C" fn() as usize),
        (EFFECT_LIGHTS, 0x0050_5350, &EFFECT_LIGHTS_BODY, effect_objects_lights_collect_thunk as extern "C" fn() as usize),
        (
            SEARCHLIGHT_LIGHTS,
            0x0095_56A0,
            &SEARCHLIGHT_LIGHTS_BODY,
            searchlights_lights_collect_thunk as extern "C" fn() as usize,
        ),
    ];
    let mut n = 0;
    for (i, addr, body, thunk) in ports {
        if replace_pinned(&format!("port_render: {}", NAMES[i]), addr, body, thunk) {
            n += 1;
        }
    }
    log(&format!("port_render: replaced {n}/{} with Rust", ports.len()));
}

/// One line for the periodic log.
pub fn summary() -> String {
    let mut parts: Vec<String> = (0..NAMES.len())
        .filter_map(|i| {
            let c = COUNTS[i].load(Ordering::Relaxed);
            if c == 0 {
                return None;
            }
            Some(if ORIGINAL[i].load(Ordering::Relaxed) != 0 {
                format!("{} {c} ({} mismatched)", NAMES[i], MISMATCHES[i].load(Ordering::Relaxed))
            } else {
                format!("{} {c}", NAMES[i])
            })
        })
        .collect();
    let fb = TOD_FALLBACKS.load(Ordering::Relaxed);
    if fb != 0 {
        parts.push(format!("time-of-day x87 fallbacks {fb}"));
    }
    if parts.is_empty() { String::new() } else { format!("port_render: {}", parts.join(", ")) }
}

// --- original bodies (pinned) -----------------------------------------------------------------

const TEXTURE_CACHE_RESET_BODY: [u8; 84] = [
    0x83, 0xC8, 0xFF, 0xA3, 0xA8, 0x4A, 0xE8, 0x00, 0xA3, 0xAC, 0x4A, 0xE8, 0x00, 0xA3, 0xB0, 0x4A,
    0xE8, 0x00, 0xA3, 0xB4, 0x4A, 0xE8, 0x00, 0xA3, 0xB8, 0x4A, 0xE8, 0x00, 0xA3, 0xBC, 0x4A, 0xE8,
    0x00, 0xA3, 0xC0, 0x4A, 0xE8, 0x00, 0xA3, 0xC4, 0x4A, 0xE8, 0x00, 0xA3, 0xC8, 0x4A, 0xE8, 0x00,
    0xA3, 0xCC, 0x4A, 0xE8, 0x00, 0xA3, 0xD0, 0x4A, 0xE8, 0x00, 0xA3, 0xD4, 0x4A, 0xE8, 0x00, 0xA3,
    0xD8, 0x4A, 0xE8, 0x00, 0xA3, 0xDC, 0x4A, 0xE8, 0x00, 0xA3, 0xE0, 0x4A, 0xE8, 0x00, 0xA3, 0xE4,
    0x4A, 0xE8, 0x00, 0xC3,
];
const SCREEN_SIZE_BODY: [u8; 193] = [
    0x64, 0xA1, 0x2C, 0x00, 0x00, 0x00, 0xD9, 0x44, 0x24, 0x04, 0x8B, 0x08, 0x8B, 0x41, 0x58, 0xD9,
    0x90, 0x70, 0x06, 0x00, 0x00, 0x57, 0xD9, 0x44, 0x24, 0x0C, 0xBA, 0x01, 0x00, 0x00, 0x00, 0xD9,
    0x90, 0x74, 0x06, 0x00, 0x00, 0xD9, 0xE8, 0xD9, 0xC0, 0xDE, 0xF3, 0xD9, 0xCA, 0xD9, 0x98, 0x78,
    0x06, 0x00, 0x00, 0xDE, 0xF9, 0xD9, 0x98, 0x7C, 0x06, 0x00, 0x00, 0x8B, 0x0D, 0xF8, 0x62, 0x3D,
    0x03, 0xC7, 0x01, 0x06, 0x00, 0x00, 0x00, 0xC7, 0x41, 0x04, 0x09, 0x00, 0x00, 0x00, 0x89, 0x51,
    0x08, 0x8B, 0xB8, 0x70, 0x06, 0x00, 0x00, 0x89, 0x79, 0x0C, 0x8B, 0xB8, 0x74, 0x06, 0x00, 0x00,
    0x89, 0x79, 0x10, 0x8B, 0xB8, 0x78, 0x06, 0x00, 0x00, 0x89, 0x79, 0x14, 0x8B, 0xB8, 0x7C, 0x06,
    0x00, 0x00, 0x89, 0x79, 0x18, 0x8B, 0x0D, 0xF8, 0x62, 0x3D, 0x03, 0x83, 0xC1, 0x1C, 0x89, 0x0D,
    0xF8, 0x62, 0x3D, 0x03, 0xC7, 0x01, 0x07, 0x00, 0x00, 0x00, 0xC7, 0x41, 0x04, 0x09, 0x00, 0x00,
    0x00, 0x89, 0x51, 0x08, 0x8B, 0x90, 0x70, 0x06, 0x00, 0x00, 0x89, 0x51, 0x0C, 0x8B, 0x90, 0x74,
    0x06, 0x00, 0x00, 0x89, 0x51, 0x10, 0x8B, 0x90, 0x78, 0x06, 0x00, 0x00, 0x89, 0x51, 0x14, 0x8B,
    0x80, 0x7C, 0x06, 0x00, 0x00, 0x89, 0x41, 0x18, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x1C, 0x5F,
    0xC3,
];
const RESET_FADE_BODY: [u8; 158] = [
    0x64, 0x8B, 0x0D, 0x2C, 0x00, 0x00, 0x00, 0xD9, 0xE8, 0x83, 0xEC, 0x10, 0x80, 0x7C, 0x24, 0x14,
    0x00, 0xBA, 0x01, 0x00, 0x00, 0x00, 0x74, 0x17, 0x8B, 0x01, 0x8B, 0x40, 0x58, 0x88, 0x90, 0xE8,
    0x06, 0x00, 0x00, 0xD9, 0x90, 0xE0, 0x06, 0x00, 0x00, 0xD9, 0x90, 0xEC, 0x06, 0x00, 0x00, 0x8B,
    0x09, 0xD9, 0xEE, 0x8B, 0x41, 0x58, 0x80, 0xB8, 0xE8, 0x06, 0x00, 0x00, 0x00, 0x74, 0x07, 0xDD,
    0xD9, 0xD9, 0x14, 0x24, 0xEB, 0x05, 0xD9, 0xC9, 0xD9, 0x1C, 0x24, 0xD9, 0x80, 0xEC, 0x06, 0x00,
    0x00, 0xD9, 0x5C, 0x24, 0x04, 0x8B, 0x4C, 0x24, 0x04, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x80, 0xE0,
    0x06, 0x00, 0x00, 0xA1, 0xF8, 0x62, 0x3D, 0x03, 0x89, 0x50, 0x08, 0xD9, 0x5C, 0x24, 0x0C, 0x8B,
    0x14, 0x24, 0xC7, 0x00, 0x07, 0x00, 0x00, 0x00, 0xC7, 0x40, 0x04, 0x04, 0x00, 0x00, 0x00, 0x89,
    0x50, 0x0C, 0x8B, 0x54, 0x24, 0x08, 0x89, 0x48, 0x10, 0x8B, 0x4C, 0x24, 0x0C, 0x89, 0x50, 0x14,
    0x89, 0x48, 0x18, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x1C, 0x83, 0xC4, 0x10, 0xC3,
];
const FADE_MODE_BODY: [u8; 136] = [
    0x64, 0xA1, 0x2C, 0x00, 0x00, 0x00, 0x8B, 0x10, 0x8B, 0x42, 0x58, 0x83, 0xEC, 0x10, 0x38, 0x88,
    0xE8, 0x06, 0x00, 0x00, 0x88, 0x88, 0xE8, 0x06, 0x00, 0x00, 0x0F, 0x95, 0xC2, 0x84, 0xD2, 0x74,
    0x63, 0x84, 0xC9, 0xD9, 0xEE, 0x74, 0x05, 0xD9, 0x14, 0x24, 0xEB, 0x05, 0xD9, 0xE8, 0xD9, 0x1C,
    0x24, 0xD9, 0x80, 0xEC, 0x06, 0x00, 0x00, 0x8B, 0x0C, 0x24, 0xD9, 0x5C, 0x24, 0x04, 0x8B, 0x54,
    0x24, 0x04, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x80, 0xE0, 0x06, 0x00, 0x00, 0xA1, 0xF8, 0x62, 0x3D,
    0x03, 0xC7, 0x00, 0x07, 0x00, 0x00, 0x00, 0xD9, 0x5C, 0x24, 0x0C, 0xC7, 0x40, 0x04, 0x04, 0x00,
    0x00, 0x00, 0xC7, 0x40, 0x08, 0x01, 0x00, 0x00, 0x00, 0x89, 0x48, 0x0C, 0x8B, 0x4C, 0x24, 0x08,
    0x89, 0x50, 0x10, 0x8B, 0x54, 0x24, 0x0C, 0x89, 0x48, 0x14, 0x89, 0x50, 0x18, 0x83, 0x05, 0xF8,
    0x62, 0x3D, 0x03, 0x1C, 0x83, 0xC4, 0x10, 0xC3,
];
const GLOBAL_C8_BODY: [u8; 186] = [
    0xD9, 0x01, 0x64, 0xA1, 0x2C, 0x00, 0x00, 0x00, 0x8B, 0x10, 0x8B, 0x42, 0x58, 0xD9, 0x98, 0xA0,
    0x06, 0x00, 0x00, 0x57, 0xD9, 0x41, 0x04, 0xBA, 0x01, 0x00, 0x00, 0x00, 0xD9, 0x98, 0xA4, 0x06,
    0x00, 0x00, 0xD9, 0x41, 0x08, 0xD9, 0x98, 0xA8, 0x06, 0x00, 0x00, 0xD9, 0x41, 0x0C, 0xD9, 0x98,
    0xAC, 0x06, 0x00, 0x00, 0x8B, 0x0D, 0xF8, 0x62, 0x3D, 0x03, 0xC7, 0x01, 0x06, 0x00, 0x00, 0x00,
    0xC7, 0x41, 0x04, 0x08, 0x00, 0x00, 0x00, 0x89, 0x51, 0x08, 0x8B, 0xB8, 0xA0, 0x06, 0x00, 0x00,
    0x89, 0x79, 0x0C, 0x8B, 0xB8, 0xA4, 0x06, 0x00, 0x00, 0x89, 0x79, 0x10, 0x8B, 0xB8, 0xA8, 0x06,
    0x00, 0x00, 0x89, 0x79, 0x14, 0x8B, 0xB8, 0xAC, 0x06, 0x00, 0x00, 0x89, 0x79, 0x18, 0x8B, 0x0D,
    0xF8, 0x62, 0x3D, 0x03, 0x83, 0xC1, 0x1C, 0x89, 0x0D, 0xF8, 0x62, 0x3D, 0x03, 0xC7, 0x01, 0x07,
    0x00, 0x00, 0x00, 0xC7, 0x41, 0x04, 0x08, 0x00, 0x00, 0x00, 0x89, 0x51, 0x08, 0x8B, 0x90, 0xA0,
    0x06, 0x00, 0x00, 0x89, 0x51, 0x0C, 0x8B, 0x90, 0xA4, 0x06, 0x00, 0x00, 0x89, 0x51, 0x10, 0x8B,
    0x90, 0xA8, 0x06, 0x00, 0x00, 0x89, 0x51, 0x14, 0x8B, 0x80, 0xAC, 0x06, 0x00, 0x00, 0x89, 0x41,
    0x18, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x1C, 0x5F, 0xC3,
];
const SAMPLER_PUSH_BODY: [u8; 80] = [
    0x56, 0x8B, 0xF0, 0x64, 0xA1, 0x2C, 0x00, 0x00, 0x00, 0x8B, 0x08, 0x8B, 0x41, 0x58, 0x83, 0xB8,
    0x04, 0x03, 0x00, 0x00, 0x40, 0x73, 0x37, 0x8B, 0x88, 0x04, 0x03, 0x00, 0x00, 0x57, 0x8D, 0x3C,
    0x49, 0x8D, 0x7C, 0xB8, 0x04, 0x83, 0xC1, 0x01, 0x89, 0x88, 0x04, 0x03, 0x00, 0x00, 0x8B, 0xC6,
    0xC1, 0xE0, 0x04, 0x03, 0xC2, 0x89, 0x37, 0x89, 0x57, 0x04, 0x8B, 0x0C, 0x85, 0xF0, 0x52, 0x2F,
    0x02, 0x89, 0x4F, 0x08, 0x8B, 0x4C, 0x24, 0x0C, 0xE8, 0x23, 0x9A, 0x00, 0x00, 0x5F, 0x5E, 0xC3,
];
const RESET_SAMPLERS_BODY: [u8; 735] = [
    0x53, 0x8B, 0x1D, 0x30, 0x4A, 0xE8, 0x00, 0x55, 0x56, 0x33, 0xC9, 0x57, 0xB8, 0xF8, 0x52, 0x2F,
    0x02, 0x8D, 0x71, 0x01, 0x8D, 0x79, 0x02, 0x8D, 0x69, 0x03, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00,
    0x83, 0xF9, 0x14, 0x73, 0x6A, 0x39, 0x70, 0xFC, 0x74, 0x1F, 0x8B, 0x15, 0xF8, 0x62, 0x3D, 0x03,
    0x89, 0x70, 0xFC, 0xC7, 0x02, 0x13, 0x00, 0x00, 0x00, 0x89, 0x4A, 0x04, 0x89, 0x72, 0x08, 0x89,
    0x72, 0x0C, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x10, 0x39, 0x30, 0x74, 0x1E, 0x8B, 0x15, 0xF8,
    0x62, 0x3D, 0x03, 0x89, 0x30, 0xC7, 0x02, 0x13, 0x00, 0x00, 0x00, 0x89, 0x4A, 0x04, 0x89, 0x7A,
    0x08, 0x89, 0x72, 0x0C, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x10, 0x39, 0x70, 0x04, 0x74, 0x1F,
    0x8B, 0x15, 0xF8, 0x62, 0x3D, 0x03, 0x89, 0x70, 0x04, 0xC7, 0x02, 0x13, 0x00, 0x00, 0x00, 0x89,
    0x4A, 0x04, 0x89, 0x6A, 0x08, 0x89, 0x72, 0x0C, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x10, 0x85,
    0xDB, 0x0F, 0x8E, 0xAB, 0x00, 0x00, 0x00, 0x83, 0xF9, 0x14, 0x0F, 0x83, 0x1F, 0x01, 0x00, 0x00,
    0x39, 0x70, 0x14, 0x74, 0x23, 0x8B, 0x15, 0xF8, 0x62, 0x3D, 0x03, 0x89, 0x70, 0x14, 0xC7, 0x02,
    0x13, 0x00, 0x00, 0x00, 0x89, 0x4A, 0x04, 0xC7, 0x42, 0x08, 0x07, 0x00, 0x00, 0x00, 0x89, 0x72,
    0x0C, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x10, 0x39, 0x78, 0x0C, 0x74, 0x23, 0x8B, 0x15, 0xF8,
    0x62, 0x3D, 0x03, 0x89, 0x78, 0x0C, 0xC7, 0x02, 0x13, 0x00, 0x00, 0x00, 0x89, 0x4A, 0x04, 0xC7,
    0x42, 0x08, 0x05, 0x00, 0x00, 0x00, 0x89, 0x7A, 0x0C, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x10,
    0x39, 0x68, 0x10, 0x74, 0x23, 0x8B, 0x15, 0xF8, 0x62, 0x3D, 0x03, 0x89, 0x68, 0x10, 0xC7, 0x02,
    0x13, 0x00, 0x00, 0x00, 0x89, 0x4A, 0x04, 0xC7, 0x42, 0x08, 0x06, 0x00, 0x00, 0x00, 0x89, 0x6A,
    0x0C, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x10, 0x39, 0x58, 0x20, 0x0F, 0x84, 0x9E, 0x00, 0x00,
    0x00, 0x81, 0xFB, 0x0D, 0xF0, 0xAD, 0xBA, 0x0F, 0x84, 0x92, 0x00, 0x00, 0x00, 0x8B, 0x15, 0xF8,
    0x62, 0x3D, 0x03, 0x89, 0x58, 0x20, 0xC7, 0x42, 0x08, 0x0A, 0x00, 0x00, 0x00, 0x89, 0x5A, 0x0C,
    0xEB, 0x6D, 0x83, 0xF9, 0x14, 0x73, 0x78, 0x39, 0x70, 0x14, 0x74, 0x23, 0x8B, 0x15, 0xF8, 0x62,
    0x3D, 0x03, 0x89, 0x70, 0x14, 0xC7, 0x02, 0x13, 0x00, 0x00, 0x00, 0x89, 0x4A, 0x04, 0xC7, 0x42,
    0x08, 0x07, 0x00, 0x00, 0x00, 0x89, 0x72, 0x0C, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x10, 0x39,
    0x78, 0x0C, 0x74, 0x23, 0x8B, 0x15, 0xF8, 0x62, 0x3D, 0x03, 0x89, 0x78, 0x0C, 0xC7, 0x02, 0x13,
    0x00, 0x00, 0x00, 0x89, 0x4A, 0x04, 0xC7, 0x42, 0x08, 0x05, 0x00, 0x00, 0x00, 0x89, 0x7A, 0x0C,
    0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x10, 0x39, 0x78, 0x10, 0x74, 0x23, 0x8B, 0x15, 0xF8, 0x62,
    0x3D, 0x03, 0x89, 0x78, 0x10, 0xC7, 0x42, 0x08, 0x06, 0x00, 0x00, 0x00, 0x89, 0x7A, 0x0C, 0xC7,
    0x02, 0x13, 0x00, 0x00, 0x00, 0x89, 0x4A, 0x04, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x10, 0x03,
    0xCE, 0x83, 0xC0, 0x40, 0x83, 0xF9, 0x0F, 0x0F, 0x82, 0x53, 0xFE, 0xFF, 0xFF, 0x33, 0xD2, 0x39,
    0x15, 0xCC, 0x56, 0x2F, 0x02, 0x8D, 0x4A, 0x0F, 0x74, 0x2B, 0xA1, 0xF8, 0x62, 0x3D, 0x03, 0x89,
    0x15, 0xCC, 0x56, 0x2F, 0x02, 0x89, 0x50, 0x0C, 0xBA, 0x10, 0x00, 0x00, 0x00, 0xC7, 0x00, 0x13,
    0x00, 0x00, 0x00, 0x89, 0x48, 0x04, 0xC7, 0x40, 0x08, 0x07, 0x00, 0x00, 0x00, 0x01, 0x15, 0xF8,
    0x62, 0x3D, 0x03, 0xEB, 0x05, 0xBA, 0x10, 0x00, 0x00, 0x00, 0x39, 0x35, 0xC4, 0x56, 0x2F, 0x02,
    0x74, 0x24, 0xA1, 0xF8, 0x62, 0x3D, 0x03, 0x89, 0x35, 0xC4, 0x56, 0x2F, 0x02, 0xC7, 0x00, 0x13,
    0x00, 0x00, 0x00, 0x89, 0x48, 0x04, 0xC7, 0x40, 0x08, 0x05, 0x00, 0x00, 0x00, 0x89, 0x70, 0x0C,
    0x01, 0x15, 0xF8, 0x62, 0x3D, 0x03, 0x39, 0x35, 0xC8, 0x56, 0x2F, 0x02, 0x74, 0x24, 0xA1, 0xF8,
    0x62, 0x3D, 0x03, 0x89, 0x35, 0xC8, 0x56, 0x2F, 0x02, 0xC7, 0x00, 0x13, 0x00, 0x00, 0x00, 0x89,
    0x48, 0x04, 0xC7, 0x40, 0x08, 0x06, 0x00, 0x00, 0x00, 0x89, 0x70, 0x0C, 0x01, 0x15, 0xF8, 0x62,
    0x3D, 0x03, 0x39, 0x2D, 0xB4, 0x56, 0x2F, 0x02, 0x74, 0x20, 0xA1, 0xF8, 0x62, 0x3D, 0x03, 0x89,
    0x2D, 0xB4, 0x56, 0x2F, 0x02, 0xC7, 0x00, 0x13, 0x00, 0x00, 0x00, 0x89, 0x48, 0x04, 0x89, 0x70,
    0x08, 0x89, 0x68, 0x0C, 0x01, 0x15, 0xF8, 0x62, 0x3D, 0x03, 0x39, 0x2D, 0xB8, 0x56, 0x2F, 0x02,
    0x74, 0x20, 0xA1, 0xF8, 0x62, 0x3D, 0x03, 0x89, 0x2D, 0xB8, 0x56, 0x2F, 0x02, 0xC7, 0x00, 0x13,
    0x00, 0x00, 0x00, 0x89, 0x48, 0x04, 0x89, 0x78, 0x08, 0x89, 0x68, 0x0C, 0x01, 0x15, 0xF8, 0x62,
    0x3D, 0x03, 0x39, 0x2D, 0xBC, 0x56, 0x2F, 0x02, 0x74, 0x20, 0xA1, 0xF8, 0x62, 0x3D, 0x03, 0x89,
    0x2D, 0xBC, 0x56, 0x2F, 0x02, 0xC7, 0x00, 0x13, 0x00, 0x00, 0x00, 0x89, 0x48, 0x04, 0x89, 0x68,
    0x08, 0x89, 0x68, 0x0C, 0x01, 0x15, 0xF8, 0x62, 0x3D, 0x03, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3,
];
const FIND_BY_HASH_BODY: [u8; 63] = [
    0x8B, 0xC2, 0x25, 0xFF, 0x01, 0x00, 0x00, 0x83, 0x3C, 0xC5, 0xFC, 0x1C, 0x30, 0x02, 0xFF, 0x8D,
    0x0C, 0xC5, 0xF8, 0x1C, 0x30, 0x02, 0x74, 0x1D, 0x39, 0x11, 0x74, 0x1F, 0x83, 0xC0, 0x01, 0x25,
    0xFF, 0x01, 0x00, 0x00, 0x83, 0x3C, 0xC5, 0xFC, 0x1C, 0x30, 0x02, 0xFF, 0x8D, 0x0C, 0xC5, 0xF8,
    0x1C, 0x30, 0x02, 0x75, 0xE3, 0xA1, 0xF8, 0x2C, 0x30, 0x02, 0xC3, 0x8B, 0x41, 0x04, 0xC3,
];
const FIND_CONSTANT_BODY: [u8; 92] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x8B, 0xF0, 0x0F, 0xBF, 0x4E, 0x0C, 0x33, 0xC0, 0x85, 0xC9,
    0x57, 0x7E, 0x13, 0x8B, 0x7E, 0x20, 0x8B, 0xD7, 0x3B, 0x1A, 0x74, 0x2E, 0x83, 0xC0, 0x01, 0x83,
    0xC2, 0x08, 0x3B, 0xC1, 0x7C, 0xF2, 0x0F, 0xBF, 0x56, 0x0E, 0x33, 0xC0, 0x85, 0xD2, 0x7E, 0x13,
    0x8B, 0x76, 0x24, 0x8B, 0xCE, 0x3B, 0x19, 0x74, 0x1A, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x08, 0x3B,
    0xC2, 0x7C, 0xF2, 0x5F, 0x5E, 0x83, 0xC8, 0xFF, 0x5B, 0xC3, 0x0F, 0xBF, 0x44, 0xC7, 0x04, 0x5F,
    0x5E, 0x5B, 0xC3, 0x0F, 0xBF, 0x44, 0xC6, 0x04, 0x5F, 0x5E, 0x5B, 0xC3,
];
const HUD_WIDTH_BODY: [u8; 105] = [
    0x51, 0xDB, 0x05, 0x1C, 0xDC, 0x2F, 0x02, 0xDA, 0x35, 0x20, 0xDC, 0x2F, 0x02, 0xDC, 0x1D, 0x80,
    0xC0, 0xE5, 0x00, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x04, 0xB0, 0x01, 0xEB, 0x02, 0x32, 0xC0,
    0xF6, 0xD8, 0x1B, 0xC0, 0x25, 0x80, 0x02, 0x00, 0x00, 0x05, 0x80, 0x02, 0x00, 0x00, 0x89, 0x04,
    0x24, 0xDB, 0x04, 0x24, 0xD8, 0x0D, 0x24, 0xA3, 0x52, 0x02, 0xD9, 0x1C, 0x24, 0xD9, 0xEE, 0xD9,
    0x04, 0x24, 0xD8, 0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x01, 0x75, 0x0E, 0xDC, 0x05, 0x70,
    0xBF, 0xE5, 0x00, 0x83, 0xC4, 0x04, 0xE9, 0xC5, 0x65, 0x09, 0x00, 0xDC, 0x25, 0x70, 0xBF, 0xE5,
    0x00, 0x83, 0xC4, 0x04, 0xE9, 0xB7, 0x65, 0x09, 0x00,
];
const TIME_OF_DAY_BODY: [u8; 112] = [
    0x51, 0xA0, 0x48, 0x8B, 0x52, 0x02, 0x3C, 0x01, 0x75, 0x21, 0x8A, 0x0D, 0x49, 0x8B, 0x52, 0x02,
    0x84, 0xC9, 0x75, 0x17, 0x38, 0x0D, 0x77, 0x7B, 0x52, 0x02, 0x75, 0x0F, 0x8B, 0x15, 0x38, 0xD1,
    0xA4, 0x02, 0xD9, 0x04, 0x95, 0x6C, 0xAF, 0xE8, 0x00, 0x59, 0xC3, 0x0F, 0xB6, 0x05, 0x2C, 0xE7,
    0x40, 0x01, 0x0F, 0xB6, 0x0D, 0x2D, 0xE7, 0x40, 0x01, 0x0F, 0xB6, 0x15, 0x2E, 0xE7, 0x40, 0x01,
    0x89, 0x04, 0x24, 0xDB, 0x04, 0x24, 0x89, 0x0C, 0x24, 0xDC, 0x0D, 0x80, 0xC7, 0xE5, 0x00, 0xDB,
    0x04, 0x24, 0x89, 0x14, 0x24, 0xDC, 0x0D, 0x78, 0xC7, 0xE5, 0x00, 0xDE, 0xC1, 0xDB, 0x04, 0x24,
    0xDC, 0x0D, 0x70, 0xC7, 0xE5, 0x00, 0xDE, 0xC1, 0xD9, 0x1C, 0x24, 0xD9, 0x04, 0x24, 0x59, 0xC3,
];
const GLOBALS_UPDATE_BODY: [u8; 100] = [
    0x51, 0xE8, 0x3A, 0xFF, 0xFF, 0xFF, 0xD9, 0x1D, 0xC4, 0x73, 0x52, 0x02, 0xE8, 0x7F, 0xFF, 0xFF,
    0xFF, 0xD9, 0x1D, 0xC8, 0x73, 0x52, 0x02, 0xD9, 0x05, 0xC8, 0x73, 0x52, 0x02, 0x51, 0xD9, 0x1C,
    0x24, 0xE8, 0xAA, 0x51, 0xFB, 0xFF, 0x83, 0xC4, 0x04, 0xD9, 0x1D, 0xCC, 0x73, 0x52, 0x02, 0x83,
    0x3D, 0x20, 0x75, 0x52, 0x02, 0x01, 0x75, 0x18, 0xD9, 0x05, 0x2C, 0x85, 0xE9, 0x00, 0xB9, 0xC4,
    0x73, 0x52, 0x02, 0xD9, 0x1D, 0xD0, 0x73, 0x52, 0x02, 0xE8, 0xC2, 0x5F, 0x7F, 0x00, 0x59, 0xC3,
    0xD9, 0xE8, 0xB9, 0xC4, 0x73, 0x52, 0x02, 0xD9, 0x1D, 0xD0, 0x73, 0x52, 0x02, 0xE8, 0xAE, 0x5F,
    0x7F, 0x00, 0x59, 0xC3,
];
const VEHICLE_LIGHTS_BODY: [u8; 78] = [
    0x56, 0x8B, 0x35, 0xE0, 0x84, 0x2A, 0x02, 0x85, 0xF6, 0x74, 0x1E, 0xEB, 0x03, 0x8D, 0x49, 0x00,
    0x8B, 0xC6, 0xE8, 0xB9, 0x79, 0xFF, 0xFF, 0x8B, 0xB6, 0xDC, 0x84, 0x00, 0x00, 0x3B, 0x35, 0xE0,
    0x84, 0x2A, 0x02, 0x74, 0x04, 0x85, 0xF6, 0x75, 0xE7, 0x8B, 0x35, 0xD4, 0x84, 0x2A, 0x02, 0x85,
    0xF6, 0x74, 0x19, 0x8B, 0xC6, 0xE8, 0x96, 0x79, 0xFF, 0xFF, 0x8B, 0xB6, 0xDC, 0x84, 0x00, 0x00,
    0x3B, 0x35, 0xD4, 0x84, 0x2A, 0x02, 0x74, 0x04, 0x85, 0xF6, 0x75, 0xE7, 0x5E, 0xC3,
];
const EFFECT_LIGHTS_BODY: [u8; 42] = [
    0x56, 0x57, 0x8B, 0x3D, 0x84, 0xF6, 0xF9, 0x00, 0x8B, 0xF7, 0x85, 0xF6, 0x74, 0x19, 0x8B, 0xFF,
    0x56, 0xE8, 0xEA, 0x33, 0x00, 0x00, 0x8B, 0xB6, 0xB4, 0x00, 0x00, 0x00, 0x83, 0xC4, 0x04, 0x3B,
    0xF7, 0x74, 0x04, 0x85, 0xF6, 0x75, 0xE9, 0x5F, 0x5E, 0xC3,
];
const SEARCHLIGHT_LIGHTS_BODY: [u8; 40] = [
    0x56, 0x57, 0x8B, 0x3D, 0xC0, 0xE0, 0x15, 0x02, 0x85, 0xFF, 0x8B, 0xF7, 0x74, 0x17, 0x8B, 0xFF,
    0x8B, 0xC6, 0xE8, 0x99, 0xF6, 0xFF, 0xFF, 0x8B, 0xB6, 0xB4, 0x00, 0x00, 0x00, 0x3B, 0xF7, 0x74,
    0x04, 0x85, 0xF6, 0x75, 0xEB, 0x5F, 0x5E, 0xC3,
];
