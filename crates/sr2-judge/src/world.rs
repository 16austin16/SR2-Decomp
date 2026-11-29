//! Random worlds: a seeded arena of pointers, integers and floats, random registers, stack arguments,
//! XMM registers and the globals the function reads.

use crate::analysis::FnInfo;
use crate::exec::STACK_ARGS;
use crate::stubs::{self, splitmix};

pub const ARENA_BASE: usize = 0x3000_0000;
pub const ARENA_SIZE: usize = 0x20_0000;

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = splitmix(self.0);
        self.0
    }
    pub fn u32(&mut self) -> u32 {
        (self.next() >> 16) as u32
    }
    pub fn below(&mut self, n: u32) -> u32 {
        (self.u32() as u64 * n as u64 >> 32) as u32
    }
}

const SPECIAL_F32: [f32; 12] = [0.0, -0.0, 1.0, -1.0, 0.5, 100.0, -100.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e-30, 3.0e9];

#[derive(Clone)]
pub struct World {
    pub regs: [u32; 8],
    pub stack: [u32; STACK_ARGS],
    pub xmm: [[u32; 4]; 8],
    /// (address, bytes) written into the image before the case.
    pub globals: Vec<(usize, Vec<u8>)>,
    /// A script binding: stack argument 0 is the well-formed lua_State at LUA_BASE.
    pub lua: bool,
    /// Repairs: dwords written into the arena / Lua region before each run.
    pub overlay: Vec<(usize, u32)>,
    /// Repairs: (stub call sequence number, EAX it returns).
    pub ret_ov: Vec<(u32, u32)>,
    /// Callee side effects: (stub call sequence number, address, dword the callee writes there before returning).
    pub stub_wr: Vec<(u32, u32, u32)>,
    /// Repairs: callees (stub ids) whose every call returns a valid object pointer.
    pub ptr_ids: Vec<u32>,
    /// Callee out-parameters: (stub call sequence number, stack argument k, dword the callee writes through it).
    pub stub_out: Vec<(u32, u8, u32)>,
}

// ---- a Lua 5.1 state for the script bindings (luafn_*) ------------------------------------------------
// lua_State: +0x08 top, +0x0C base, +0x10 l_G, +0x14 ci, +0x1C stack_last, +0x20 stack, +0x24 end_ci,
// +0x28 base_ci, +0x2C stacksize, +0x30 size_ci. TValue: 8-byte value, then the type tag at +8 (16 bytes).
pub const LUA_BASE: usize = 0x3C00_0000;
pub const LUA_SIZE: usize = 0x2000;
const LUA_CI: usize = LUA_BASE + 0x100;
const LUA_STACK: usize = LUA_BASE + 0x400;
const LUA_SLOTS: usize = (LUA_SIZE - 0x400) / 16;

/// Fill the Lua region for `seed`: a thread whose current call has 0 to 5 arguments of the common types.
pub fn fill_lua(seed: u64) {
    let mut r = Rng(seed ^ 0x10A_57A7E);
    let w = |a: usize, v: u32| unsafe { *(a as *mut u32) = v };
    unsafe { std::ptr::write_bytes(LUA_BASE as *mut u8, 0, LUA_SIZE) };
    // Slot 0 is the called function; the arguments follow.
    let func = LUA_STACK;
    let base = func + 16;
    let nargs = r.below(6) as usize;
    let top = base + nargs * 16;
    for k in 0..LUA_SLOTS {
        let at = LUA_STACK + k * 16;
        let (tt, lo, hi) = if k == 0 {
            (6u32, arena_ptr(&mut r), 0) // a function
        } else if at < top {
            match r.below(8) {
                0 => (0, 0, 0),                                // nil
                1 => (1, r.below(2), 0),                       // boolean
                2 => (2, arena_ptr(&mut r), 0),                // light userdata (a handle or pointer)
                3 | 4 => {
                    // number (double)
                    let d = match r.below(4) {
                        0 => r.below(8) as f64,
                        1 => -(r.below(100) as f64),
                        2 => (r.below(20000) as f64 - 10000.0) / 16.0,
                        _ => r.u32() as f64,
                    };
                    let b = d.to_bits();
                    (3, b as u32, (b >> 32) as u32)
                }
                5 => (4, arena_ptr(&mut r), 0), // string (a TString in the arena)
                6 => (5, arena_ptr(&mut r), 0), // table
                _ => (7, arena_ptr(&mut r), 0), // userdata
            }
        } else {
            (0, 0, 0)
        };
        w(at, lo);
        w(at + 4, hi);
        w(at + 8, tt);
    }
    // CallInfo: base, func, top, savedpc, nresults, tailcalls.
    w(LUA_CI, base as u32);
    w(LUA_CI + 4, func as u32);
    w(LUA_CI + 8, (top + 20 * 16) as u32);
    w(LUA_CI + 12, 0);
    w(LUA_CI + 16, 0xFFFF_FFFF);
    w(LUA_CI + 20, 0);
    // lua_State.
    w(LUA_BASE, 0);
    w(LUA_BASE + 4, 8); // tt = LUA_TTHREAD
    w(LUA_BASE + 8, top as u32);
    w(LUA_BASE + 0xC, base as u32);
    w(LUA_BASE + 0x10, arena_ptr(&mut r));
    w(LUA_BASE + 0x14, LUA_CI as u32);
    w(LUA_BASE + 0x1C, (LUA_STACK + (LUA_SLOTS - 6) * 16) as u32);
    w(LUA_BASE + 0x20, LUA_STACK as u32);
    w(LUA_BASE + 0x24, (LUA_CI + 8 * 24) as u32);
    w(LUA_BASE + 0x28, LUA_CI as u32);
    w(LUA_BASE + 0x2C, LUA_SLOTS as u32);
    w(LUA_BASE + 0x30, 8);
}

fn arena_ptr(r: &mut Rng) -> u32 {
    // Half of the pointers land in the first 64 KB, which keeps chains of dereferences short.
    let span = if r.below(2) == 0 { 0x1_0000 } else { PTR_SPAN as u32 };
    let p = ARENA_BASE as u32 + (r.below(span / 4)) * 4;
    // A third are object-aligned (64 bytes), where fill_arena often puts a vtable pointer.
    if r.below(3) == 0 { p & !0x3F } else { p }
}

/// Half of the worlds are pointer-rich: most values are valid arena pointers, so functions that chase
/// pointers get past their first dereference. The other half keep the plain mix, with its nulls, small
/// integers and unmapped values, so the null paths are tested too.
pub fn rich(seed: u64) -> bool {
    seed & 0x100 != 0
}

/// One value of the pointer-rich mix.
pub fn value_rich(r: &mut Rng) -> u32 {
    match r.below(16) {
        0..=8 => arena_ptr(r),
        9 | 10 => stubs::VT_BASE as u32 + r.below(0x400) * 4,
        11 => 0,
        12 => r.below(33),
        13 => {
            let m = r.below(2000) as f32 - 1000.0;
            (m * (r.below(1000) as f32 / 128.0 + 0.01)).to_bits()
        }
        14 => SPECIAL_F32[r.below(SPECIAL_F32.len() as u32) as usize].to_bits(),
        _ => r.below(0x1_0000),
    }
}

/// One value of the mix the arena is made of.
pub fn value(r: &mut Rng) -> u32 {
    match r.below(16) {
        0..=3 => arena_ptr(r),
        4 => arena_ptr(r) + 1 + r.below(3),
        5 | 6 => r.below(33),
        7 => (-(r.below(16) as i32) - 1) as u32,
        8 => {
            let m = r.below(2000) as f32 - 1000.0;
            (m * (r.below(1000) as f32 / 128.0 + 0.01)).to_bits()
        }
        9 => SPECIAL_F32[r.below(SPECIAL_F32.len() as u32) as usize].to_bits(),
        10 | 11 => 0,
        // An object's vtable pointer (twice as likely as one kind alone: methods are called often).
        12 => stubs::VT_BASE as u32 + r.below(0x400) * 4,
        13 => r.below(0x1_0000),
        // An object's vtable pointer: every slot of the page leads to the indirect-call stub.
        14 => stubs::VT_BASE as u32 + r.below(0x400) * 4,
        // Top bit set: never a mapped address, so it cannot alias the judge's own memory.
        _ => r.u32() | 0x8000_0000,
    }
}

fn reg_value(r: &mut Rng, rich: bool) -> u32 {
    if rich {
        if r.below(100) < 75 { arena_ptr(r) } else { value_rich(r) }
    } else if r.below(100) < 55 {
        arena_ptr(r)
    } else {
        value(r)
    }
}

pub const PAGE: usize = 0x1000;
pub const ARENA_PAGES: usize = ARENA_SIZE / PAGE;
/// Random pointers land in the arena's first PTR_SPAN bytes: the rest is headroom, so a buffer a callee hands back
/// near the top still has room for the elements a function writes into it.
pub const PTR_SPAN: usize = ARENA_SIZE - 0x8_0000;

// The arena is filled lazily: every page starts inaccessible, and the first access to it (from the code under
// test, a stub or the judge) fills it from (seed, page) and makes it read / write. A function touches a handful of
// pages, so this costs microseconds instead of the 10 ms a full 2 MB fill took per case. The contents depend only on
// the seed and the page, so the original and the port see the same world.
static mut ARENA_SEED: u64 = 0;
static mut TOUCHED: [bool; ARENA_PAGES] = [false; ARENA_PAGES];
static mut TOUCHED_LIST: [u16; ARENA_PAGES] = [0; ARENA_PAGES];
static mut TOUCHED_N: usize = 0;

fn protect(addr: usize, len: usize, rw: bool) {
    use windows_sys::Win32::System::Memory::{PAGE_NOACCESS, PAGE_READWRITE, VirtualProtect};
    let mut old = 0u32;
    unsafe { VirtualProtect(addr as *const _, len, if rw { PAGE_READWRITE } else { PAGE_NOACCESS }, &mut old) };
}

/// Page `idx` of `seed`'s arena.
pub fn gen_page(seed: u64, idx: usize, out: &mut [u32]) {
    let mut r = Rng(seed ^ 0xA5A5_5A5A_1234_5678 ^ splitmix(idx as u64 + 0x51ED));
    let rich = rich(seed);
    for v in out.iter_mut() {
        *v = if rich { value_rich(&mut r) } else { value(&mut r) };
    }
    // Objects: half of the 64-byte boundaries start with a vtable pointer.
    for i in (0..out.len()).step_by(16) {
        if r.below(2) == 0 {
            out[i] = stubs::VT_BASE as u32 + r.below(0x400) * 4;
        }
    }
}

/// Make every page of the arena inaccessible (call once after allocating it).
pub fn init_arena() {
    protect(ARENA_BASE, ARENA_SIZE, false);
}

/// Start `seed`'s world: every page touched since the last call goes back to unfilled.
pub fn fill_arena(seed: u64) {
    unsafe {
        for k in 0..TOUCHED_N {
            let i = TOUCHED_LIST[k] as usize;
            TOUCHED[i] = false;
            protect(ARENA_BASE + i * PAGE, PAGE, false);
        }
        TOUCHED_N = 0;
        ARENA_SEED = seed;
    }
    if std::env::var("SR2J_EAGER").is_ok() {
        for i in 0..ARENA_PAGES {
            arena_fault(ARENA_BASE + i * PAGE);
        }
    }
}

/// From the fault handler: an access to an unfilled arena page fills it. True when handled.
pub fn arena_fault(addr: usize) -> bool {
    if !(ARENA_BASE..ARENA_BASE + ARENA_SIZE).contains(&addr) {
        return false;
    }
    let i = (addr - ARENA_BASE) / PAGE;
    unsafe {
        if TOUCHED[i] {
            return false;
        }
        TOUCHED[i] = true;
        TOUCHED_LIST[TOUCHED_N] = i as u16;
        TOUCHED_N += 1;
        let at = ARENA_BASE + i * PAGE;
        protect(at, PAGE, true);
        gen_page(ARENA_SEED, i, std::slice::from_raw_parts_mut(at as *mut u32, PAGE / 4));
    }
    true
}

/// The pages filled since the last `fill_arena`.
pub fn touched_pages() -> Vec<usize> {
    unsafe { TOUCHED_LIST[..TOUCHED_N].iter().map(|&i| i as usize).collect() }
}

pub fn make(seed: u64, info: &FnInfo) -> World {
    let mut r = Rng(seed);
    let rich = rich(seed);
    let mut regs = [0u32; 8];
    for (i, v) in regs.iter_mut().enumerate() {
        if i == crate::analysis::ESP {
            continue;
        }
        *v = reg_value(&mut r, rich);
    }
    let mut stack = [0u32; STACK_ARGS];
    for v in stack.iter_mut() {
        *v = reg_value(&mut r, rich);
    }
    // Stale words of the kinds a real caller's frame holds above the arguments (saved registers, return addresses,
    // tool fill patterns, marker words): code that copies or scans the caller's frame must cope with them. From a
    // separate generator, so the rest of the world stays as it was. SR2J_ZEROSTACK=1 turns this off.
    if std::env::var_os("SR2J_ZEROSTACK").is_none() {
        let mut q = Rng(seed ^ 0x0057_A1E5_7ACC);
        for v in stack.iter_mut().skip(1) {
            if q.below(8) == 0 {
                *v = match q.below(6) {
                    0 => 0x5352_324D,
                    1 => 0xCDCD_CDCD,
                    2 => 0x0040_1000 + q.below(0x009A_F000),
                    3 => crate::exec::after_call as *const () as usize as u32,
                    4 => stubs::STUB_BASE as u32 + q.below(64) * stubs::STUB_SLOT as u32,
                    _ => (crate::exec::ESP_IN as u32 - 0x8000 + q.below(0x8000)) & !3,
                };
            }
        }
    }
    let mut xmm = [[0u32; 4]; 8];
    for x in xmm.iter_mut() {
        for l in x.iter_mut() {
            *l = match r.below(8) {
                0 => 0,
                1 => SPECIAL_F32[r.below(SPECIAL_F32.len() as u32) as usize].to_bits(),
                _ => ((r.below(20001) as f32 - 10000.0) / 8.0).to_bits(),
            };
        }
    }
    let mut globals = Vec::new();
    for &(addr, size) in &info.globals {
        let mut bytes = Vec::new();
        let n = size.div_ceil(4).max(1);
        for _ in 0..n {
            bytes.extend(reg_value(&mut r, rich).to_le_bytes());
        }
        bytes.truncate(size.max(1));
        globals.push((addr, bytes));
    }
    unsafe {
        stubs::ARENA_LO = ARENA_BASE as u32;
        stubs::ARENA_LEN = ARENA_SIZE as u32;
    }
    World { regs, stack, xmm, globals, lua: false, overlay: Vec::new(), ret_ov: Vec::new(), stub_wr: Vec::new(), ptr_ids: Vec::new(), stub_out: Vec::new() }
}
