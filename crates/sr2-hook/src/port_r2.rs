//! Round 12 port module r2: name lookups, small getters, list helpers, each pinned to its whole original body.
//! The shared judge (sr2-judge) is the acceptance test.
#![allow(unused_imports)]
#![allow(dead_code)]


use std::sync::atomic::{AtomicU32, Ordering};

use crate::portlib::*;
use crate::{detour, log};

const CAP: u32 = 1 << 24;

#[inline(always)]
fn count(i: usize) {
    let c = &CNT[i];
    if c.load(Ordering::Relaxed) < CAP {
        c.fetch_add(1, Ordering::Relaxed);
    }
}


/// The general registers as a straight-line asm function would hold them (see port_small_c.rs).
/// `call` runs a game function with exactly these registers and leaves in the struct what the
/// callee left; `st0` receives the x87 result of `callf`.
#[derive(Clone, Copy)]
#[repr(C)]
struct St {
    eax: u32,
    ecx: u32,
    edx: u32,
    ebx: u32,
    esi: u32,
    edi: u32,
    ebp: u32,
    st0: [u32; 2],
}

impl St {
    #[inline(always)]
    fn of(r: &Pushad) -> St {
        St { eax: r.eax, ecx: r.ecx, edx: r.edx, ebx: r.ebx, esi: r.esi, edi: r.edi, ebp: r.ebp, st0: [0; 2] }
    }

    /// Call a game function by address; returns its EAX.
    #[inline(always)]
    unsafe fn call(&mut self, f: usize, args: &[u32]) -> u32 {
        unsafe { call_regs_st(f, self, args, 0) };
        self.eax
    }

    /// Call through a function pointer read from game memory.
    #[inline(always)]
    unsafe fn calli(&mut self, f: u32, args: &[u32]) -> u32 {
        unsafe { call_regs_st(f as usize, self, args, 0) };
        self.eax
    }

    /// Call a game function that returns on ST0 (the result lands in `st0`).
    #[inline(always)]
    unsafe fn callf(&mut self, f: usize, args: &[u32]) -> f64 {
        unsafe { call_regs_st(f, self, args, 1) };
        f64::from_bits(self.st0[0] as u64 | (self.st0[1] as u64) << 32)
    }

    /// Call a game function taking its argument on ST0 and returning on ST0.
    #[inline(always)]
    unsafe fn callf_in(&mut self, f: usize, arg: f64, args: &[u32]) -> f64 {
        let b = arg.to_bits();
        self.st0 = [b as u32, (b >> 32) as u32];
        unsafe { call_regs_st(f, self, args, 2) };
        f64::from_bits(self.st0[0] as u64 | (self.st0[1] as u64) << 32)
    }

    /// Hand the register file back to the caller of the thunk (EAX, ECX, EDX and the pass-through
    /// EBX / EDI / EBP; ESI stays with the caller).
    #[inline(always)]
    fn out(&self, r: &mut Pushad) {
        r.eax = self.eax;
        r.ecx = self.ecx;
        r.edx = self.edx;
        r.ebx = self.ebx;
        r.edi = self.edi;
        r.ebp = self.ebp;
    }
}

#[inline(never)]
unsafe fn call_regs_st(f: usize, st: &mut St, args: &[u32], fl: u8) {
    let mut a8 = [0u32; 16];
    a8[..args.len()].copy_from_slice(args);
    let block: [u32; 3] = [f as u32, a8.as_ptr() as u32, st as *mut St as u32];
    unsafe {
        if fl == 2 {
            // the callee takes its argument in ST0 (the value in `st0`) and returns on ST0
            std::arch::asm!(
                "push ebx", "push esi", "push edi", "push ebp",
                "push dword ptr [eax + 8]",
                "push dword ptr fs:[0x14]",
                "mov ebx, eax",
                "mov fs:[0x14], esp",
                "push dword ptr [ebx]",
                "mov esi, [ebx + 4]",
                "mov ecx, 16",
                "2:",
                "push dword ptr [esi + ecx*4 - 4]",
                "dec ecx",
                "jnz 2b",
                "mov ebx, [ebx + 8]",
                "fld qword ptr [ebx + 28]",
                "mov eax, [ebx]", "mov ecx, [ebx + 4]", "mov edx, [ebx + 8]",
                "mov esi, [ebx + 16]", "mov edi, [ebx + 20]", "mov ebp, [ebx + 24]", "mov ebx, [ebx + 12]",
                "call dword ptr [esp + 64]",
                "push edi",
                "mov edi, fs:[0x14]",
                "mov edi, [edi + 4]",
                "mov [edi], eax", "mov [edi + 4], ecx", "mov [edi + 8], edx", "mov [edi + 12], ebx",
                "mov [edi + 16], esi", "mov [edi + 24], ebp",
                "fstp qword ptr [edi + 28]",
                "pop dword ptr [edi + 20]",
                "mov esp, fs:[0x14]",
                "pop dword ptr fs:[0x14]",
                "add esp, 4",
                "pop ebp", "pop edi", "pop esi", "pop ebx",
                inout("eax") block.as_ptr() => _, lateout("ecx") _, lateout("edx") _,
                clobber_abi("C"),
            );
        } else if fl == 1 {
            std::arch::asm!(
                "push ebx", "push esi", "push edi", "push ebp",
                "push dword ptr [eax + 8]",
                "push dword ptr fs:[0x14]",
                "mov ebx, eax",
                "mov fs:[0x14], esp",
                "push dword ptr [ebx]",
                "mov esi, [ebx + 4]",
                "mov ecx, 16",
                "2:",
                "push dword ptr [esi + ecx*4 - 4]",
                "dec ecx",
                "jnz 2b",
                "mov ebx, [ebx + 8]",
                "mov eax, [ebx]", "mov ecx, [ebx + 4]", "mov edx, [ebx + 8]",
                "mov esi, [ebx + 16]", "mov edi, [ebx + 20]", "mov ebp, [ebx + 24]", "mov ebx, [ebx + 12]",
                "call dword ptr [esp + 64]",
                "push edi",
                "mov edi, fs:[0x14]",
                "mov edi, [edi + 4]",
                "mov [edi], eax", "mov [edi + 4], ecx", "mov [edi + 8], edx", "mov [edi + 12], ebx",
                "mov [edi + 16], esi", "mov [edi + 24], ebp",
                "fstp qword ptr [edi + 28]",
                "pop dword ptr [edi + 20]",
                "mov esp, fs:[0x14]",
                "pop dword ptr fs:[0x14]",
                "add esp, 4",
                "pop ebp", "pop edi", "pop esi", "pop ebx",
                inout("eax") block.as_ptr() => _, lateout("ecx") _, lateout("edx") _,
                clobber_abi("C"),
            );
        } else {
            std::arch::asm!(
                "push ebx", "push esi", "push edi", "push ebp",
                "push dword ptr [eax + 8]",
                "push dword ptr fs:[0x14]",
                "mov ebx, eax",
                "mov fs:[0x14], esp",
                "push dword ptr [ebx]",
                "mov esi, [ebx + 4]",
                "mov ecx, 16",
                "2:",
                "push dword ptr [esi + ecx*4 - 4]",
                "dec ecx",
                "jnz 2b",
                "mov ebx, [ebx + 8]",
                "mov eax, [ebx]", "mov ecx, [ebx + 4]", "mov edx, [ebx + 8]",
                "mov esi, [ebx + 16]", "mov edi, [ebx + 20]", "mov ebp, [ebx + 24]", "mov ebx, [ebx + 12]",
                "call dword ptr [esp + 64]",
                "push edi",
                "mov edi, fs:[0x14]",
                "mov edi, [edi + 4]",
                "mov [edi], eax", "mov [edi + 4], ecx", "mov [edi + 8], edx", "mov [edi + 12], ebx",
                "mov [edi + 16], esi", "mov [edi + 24], ebp",
                "pop dword ptr [edi + 20]",
                "mov esp, fs:[0x14]",
                "pop dword ptr fs:[0x14]",
                "add esp, 4",
                "pop ebp", "pop edi", "pop esi", "pop ebx",
                inout("eax") block.as_ptr() => _, lateout("ecx") _, lateout("edx") _,
                clobber_abi("C"),
            );
        }
    }
}

/// The `pushad` block, lowest address first.
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // not every register is read
struct Pushad {
    edi: u32,
    esi: u32,
    ebp: u32,
    esp: u32,
    ebx: u32,
    edx: u32,
    ecx: u32,
    eax: u32,
}

/// `pushad`, XMM0-7 saved, `f(&mut block, &stack args)`, XMM0-7 restored, `popad`, `ret N`.
macro_rules! thunk {
    ($name:ident, $f:ident, $ret:literal) => {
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
                "lea eax, [esp + 128]",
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
                $ret,
                f = sym $f,
            )
        }
    };
}

#[inline(always)]
fn lo(v: u32, b: u32) -> u32 {
    (v & !0xFF) | (b & 0xFF)
}

// Volatile accessors shadow portlib's plain ones: the originals fault on bad pointers.
#[inline(always)]
unsafe fn rd(p: usize) -> u32 {
    unsafe { std::ptr::read_volatile(p as *const u32) }
}
#[inline(always)]
unsafe fn rw(p: usize) -> u16 {
    unsafe { std::ptr::read_volatile(p as *const u16) }
}
#[inline(always)]
unsafe fn rb(p: usize) -> u8 {
    unsafe { std::ptr::read_volatile(p as *const u8) }
}
#[inline(always)]
unsafe fn wd(p: usize, v: u32) {
    unsafe { std::ptr::write_volatile(p as *mut u32, v) }
}
#[inline(always)]
unsafe fn wb(p: usize, v: u8) {
    unsafe { std::ptr::write_volatile(p as *mut u8, v) }
}
#[inline(always)]
unsafe fn arg(a: *const u32, i: usize) -> u32 {
    unsafe { rd(a as usize + 4 * i) }
}

struct Port {
    name: &'static str,
    addr: usize,
    body: &'static [u8],
    thunk: extern "C" fn(),
}

/// Wraps an inner `unsafe fn(&mut Pushad, *const u32)` (named i_<addr>) in a counted extern "C" fn and a thunk.
macro_rules! port {
    ($idx:expr, $t:ident, $e:ident, $inner:ident, $ret:literal) => {
        extern "C" fn $e(r: &mut Pushad, a: *const u32) {
            count($idx);
            unsafe { $inner(r, a) }
        }
        thunk!($t, $e, $ret);
    };
}


/// Like `thunk!`, with `sub esp, FRAME` before the `pushad`: the Rust body sees `r.esp` at the
/// original's ESP after its own `sub esp, FRAME` and may use the locals there.
macro_rules! thunk_f {
    ($name:ident, $f:ident, $ret:literal, $frame:literal) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            std::arch::naked_asm!(
                "sub esp, {fr}",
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
                "lea eax, [esp + 128]",
                "lea ecx, [esp + {ao}]",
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
                "add esp, {fr}",
                $ret,
                f = sym $f,
                fr = const $frame,
                ao = const 164 + $frame,
            )
        }
    };
}

/// `port!` with a frame (see `thunk_f!`).
macro_rules! portf {
    ($idx:expr, $t:ident, $e:ident, $inner:ident, $ret:literal, $frame:literal) => {
        extern "C" fn $e(r: &mut Pushad, a: *const u32) {
            count($idx);
            unsafe { $inner(r, a) }
        }
        thunk_f!($t, $e, $ret, $frame);
    };
}

const AI_IS_FIREARM: usize = 0x00B7_2800; // EAX = weapon info -> AL

/// The stack a callee sees in the original: what the function pushed for calls (`p`, most recent last),
/// then its saved registers, the return address and the caller's arguments (`base`).
struct Stk {
    base: [u32; 24],
    p: [u32; 16],
    np: usize,
}

impl Stk {
    /// `saved`: the registers the original pushed on entry, nearest first.
    unsafe fn new(a: *const u32, saved: &[u32]) -> Stk {
        unsafe {
            let mut base = [0u32; 24];
            let mut i = 0;
            for &x in saved {
                base[i] = x;
                i += 1;
            }
            base[i] = rd(a as usize - 4);
            i += 1;
            let mut k = 0;
            while i < 16 {
                base[i] = rd(a as usize + 4 * k);
                i += 1;
                k += 1;
            }
            Stk { base, p: [0; 16], np: 0 }
        }
    }

    fn push(&mut self, x: u32) {
        self.p[self.np] = x;
        self.np += 1;
    }

    fn pop(&mut self, k: usize) {
        self.np -= k;
    }

    fn words(&self) -> [u32; 16] {
        let mut o = [0u32; 16];
        let mut n = 0;
        for i in (0..self.np).rev() {
            if n < 16 {
                o[n] = self.p[i];
                n += 1;
            }
        }
        let mut j = 0;
        while n < 16 {
            o[n] = self.base[j];
            n += 1;
            j += 1;
        }
        o
    }

    /// `push args (last first); call f`; `pop` = the caller cleans up right after.
    unsafe fn call(&mut self, s: &mut St, f: usize, args: &[u32], pop: bool) {
        unsafe {
            for &x in args.iter().rev() {
                self.push(x);
            }
            let w = self.words();
            s.call(f, &w);
            if pop {
                self.pop(args.len());
            }
        }
    }
}

/// `push ebp; mov ebp, esp; and esp, -16; sub esp, FRAME`, then as `thunk_f!`: the Rust body sees `r.esp`
/// at the original's ESP after its prologue and `r.ebp` at its frame pointer; the arguments start at `ebp + 8`.
macro_rules! thunk_a16 {
    ($name:ident, $f:ident, $ret:literal, $frame:literal) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            std::arch::naked_asm!(
                "push ebp",
                "mov ebp, esp",
                "and esp, -16",
                "sub esp, {fr}",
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
                "lea eax, [esp + 128]",
                "lea ecx, [ebp + 8]",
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
                "mov esp, ebp",
                "pop ebp",
                $ret,
                f = sym $f,
                fr = const $frame,
            )
        }
    };
}

macro_rules! porta {
    ($idx:expr, $t:ident, $e:ident, $inner:ident, $ret:literal, $frame:literal) => {
        extern "C" fn $e(r: &mut Pushad, a: *const u32) {
            count($idx);
            unsafe { $inner(r, a) }
        }
        thunk_a16!($t, $e, $ret, $frame);
    };
}

/// The XMM register `i` as the thunk will restore it (it saved XMM0-7 just below the register block).
#[inline(always)]
unsafe fn xmm_slot(r: &mut Pushad, i: usize) -> *mut u32 {
    unsafe { (r as *mut Pushad as *mut u8).sub(128 - 16 * i) as *mut u32 }
}

/// A movaps operand must be 16-byte aligned: #GP otherwise (reproduced as a faulting store).
#[inline(always)]
unsafe fn chk16(a: usize) {
    unsafe {
        if a & 15 != 0 {
            std::ptr::write_volatile(0xFFFF_FFFFusize as *mut u8, 0);
        }
    }
}

const STRICMP: usize = 0x00C9_9030; // cdecl (a, b)
const HASH_CRC: usize = 0x00BD_CB30; // EAX = seed, ECX = string, stack: out ptr (ret 4)
const HASH_NAME: usize = 0x00BD_CA30; // EAX = out ptr, EDX = seed, stack: string (ret 4)
const COOKIE: usize = 0x00E8_0B50;
const COOKIE_CHECK: usize = 0x00C9_604F; // ECX = cookie ^ esp

/// `mov ecx, [slot]; xor ecx, esp; call __security_check_cookie`.
unsafe fn cookie_check(s: &mut St, ck: u32, esp: u32) {
    unsafe {
        s.ecx = ck ^ esp;
        s.call(COOKIE_CHECK, &[]);
    }
}

/// fld dword / fstp dword round trip (a signalling NaN comes back quiet).
#[inline(always)]
fn q32(v: u32) -> u32 {
    if v & 0x7F80_0000 == 0x7F80_0000 && v & 0x007F_FFFF != 0 { v | 0x0040_0000 } else { v }
}

// 0x5E6B20 math_vec3_equal_ecx_edx: ECX / EDX = vectors; AL = all three components compare equal.
unsafe fn i_5e6b20(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let (a, b) = (r.ecx as usize, r.edx as usize);
        let mut ah = 0u32;
        let mut al = 1u32;
        for k in 0..3 {
            // fld [edx+4k]; fld [ecx+4k]; fucompp: ST0 = [ecx], ST1 = [edx]
            let st1 = f32::from_bits(rd(b + 4 * k)) as f64;
            let st0 = f32::from_bits(rd(a + 4 * k)) as f64;
            ah = if st0.is_nan() || st1.is_nan() {
                0x45
            } else if st0 == st1 {
                0x40
            } else if st0 < st1 {
                0x01
            } else {
                0
            };
            if ah & 0x44 != 0x40 {
                al = 0;
                break;
            }
        }
        r.eax = (r.eax & 0xFFFF_0000) | (ah << 8) | al;
    }
}
port!(0, t_5e6b20, e_5e6b20, i_5e6b20, "ret");

// 0x5FEAC0 pushback_hood_entry_find_by_handle_ecx_esi: ECX = key ptr, ESI = table owner
unsafe fn i_5feac0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let esi = r.esi;
        let count = rd(esi as usize + 0x133C);
        r.edx = count;
        if count == 0 {
            r.eax = 0;
            return;
        }
        let key = rd(r.ecx as usize);
        let mut ecx = esi.wrapping_add(0x1288);
        let mut i = 0u32;
        loop {
            let ebx = rd(ecx as usize);
            if rd(ebx as usize) == key {
                let e = i.wrapping_mul(9);
                r.edx = e;
                r.eax = esi.wrapping_add(e.wrapping_mul(4)).wrapping_add(0x1288);
                r.ecx = ecx;
                return;
            }
            i = i.wrapping_add(1);
            ecx = ecx.wrapping_add(0x24);
            if i >= count {
                break;
            }
        }
        r.eax = 0;
        r.ecx = ecx;
    }
}
port!(1, t_5feac0, e_5feac0, i_5feac0, "ret");

// 0x62CB50 taxi_rival_score_max_update_edi_esi: EDI = slot, ESI = score
unsafe fn i_62cb50(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let g = rd(0x0252_7888);
        s.eax = g;
        if g == 0 {
            r.eax = 0;
            return;
        }
        s.ecx = rd(g as usize + 8);
        s.eax = rd(s.ecx as usize);
        s.edx = rd(s.eax as usize + 8);
        let mut k = Stk::new(a, &[]);
        let f = s.edx;
        k.call(&mut s, f as usize, &[], false);
        if s.eax == 0x10 {
            s.eax = rd(0x0252_7888);
            if rd(s.eax as usize + 0x10) == 4 {
                let p = s.eax as usize + r.edi as usize * 4 + 0x8C;
                if rd(p) < r.esi {
                    wd(p, r.esi);
                }
            }
        }
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
port!(2, t_62cb50, e_62cb50, i_62cb50, "ret");

// 0x6A6E50 mission_record_flag8_bit1_by_name_stack: ECX = name, one local (frame 4)
unsafe fn i_6a6e50(r: &mut Pushad, a: *const u32) {
    unsafe {
        let base = r.esp as usize;
        wd(base, r.ecx);
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.ecx]);
        s.eax = 0;
        k.call(&mut s, HASH_CRC, &[base as u32], true);
        s.ecx = base as u32;
        k.call(&mut s, 0x0069_E1C0, &[], false);
        if s.eax == 0 {
            s.eax = 0;
        } else {
            let b = (rb(s.eax as usize + 8) >> 1) & 1;
            s.eax = (s.eax & !0xFF) | b as u32;
        }
        r.eax = s.eax;
        r.ecx = rd(base);
        r.edx = s.edx;
    }
}
portf!(3, t_6a6e50, e_6a6e50, i_6a6e50, "ret", 4);

// 0x6A7C90 mission_kind_index_by_name_edi: EDI = name; 7 entries; 1 when not found
unsafe fn i_6a7c90(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = r.edi;
        if name == 0 {
            r.eax = 1;
            return;
        }
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi, r.ebx]);
        s.ebx = 1;
        let mut i = 0u32;
        loop {
            s.esi = i;
            let e = rd(0x00DD_3004 + 4 * i as usize);
            s.eax = e;
            k.call(&mut s, STRICMP, &[name, e], true);
            if s.eax == 0 {
                r.eax = i;
                break;
            }
            i += 1;
            if i >= 7 {
                r.eax = 1;
                break;
            }
        }
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
port!(4, t_6a7c90, e_6a7c90, i_6a7c90, "ret");

// 0x6B2BE0 stats_name_to_id_edi: EDI = name; table of (name, id) pairs ending in a null name
unsafe fn i_6b2be0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = r.edi;
        if name == 0 {
            r.eax = 0;
            return;
        }
        if rd(0x00E9_5C00) == 0 {
            r.eax = 0;
            return;
        }
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi]);
        let mut i = 0u32;
        s.eax = 0x00E9_5C00;
        loop {
            s.esi = i;
            s.eax = rd(s.eax as usize);
            let e = s.eax;
            k.call(&mut s, STRICMP, &[name, e], true);
            if s.eax == 0 {
                s.eax = rd(0x00E9_5C04 + 8 * i as usize);
                break;
            }
            i += 1;
            let p = 0x00E9_5C00 + 8 * i as usize;
            let nz = rd(p) != 0;
            s.eax = p as u32;
            if !nz {
                s.eax = 0;
                break;
            }
        }
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
port!(5, t_6b2be0, e_6b2be0, i_6b2be0, "ret");

// 0x6BC860 unlockable_find_by_name_eax: ECX = name; one local (frame 4)
unsafe fn i_6bc860(r: &mut Pushad, a: *const u32) {
    unsafe {
        let base = r.esp as usize;
        wd(base, r.ecx);
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi, r.ecx]);
        s.eax = 0;
        k.call(&mut s, HASH_CRC, &[base as u32], true);
        let count = rd(0x0145_A29C);
        s.edx = count;
        let mut ecx = 0u32;
        let mut res = 0u32;
        if count != 0 {
            let h = rd(base);
            let mut p = 0x027D_D018u32;
            loop {
                if rd(p as usize) == h {
                    res = p;
                    break;
                }
                ecx = ecx.wrapping_add(1);
                p = p.wrapping_add(0xD0);
                if ecx >= count {
                    break;
                }
            }
        }
        r.eax = res;
        r.ecx = rd(base);
        r.edx = s.edx;
    }
}
portf!(6, t_6bc860, e_6bc860, i_6bc860, "ret", 4);

// 0x6BCE50 / 0x6BCE90 unlockable_field_b0 / b4_by_key_ecx: ECX = key ptr
unsafe fn unlock_field(r: &mut Pushad, off: usize) {
    unsafe {
        let count = rd(0x0145_A29C);
        r.edx = count;
        if count == 0 {
            r.eax = 0;
            return;
        }
        let key = rd(r.ecx as usize);
        let mut ecx = 0x027D_D018u32;
        let mut i = 0u32;
        loop {
            if rd(ecx as usize) == key {
                r.eax = rd(ecx as usize + off);
                r.ecx = ecx;
                return;
            }
            i = i.wrapping_add(1);
            ecx = ecx.wrapping_add(0xD0);
            if i >= count {
                break;
            }
        }
        r.eax = 0;
        r.ecx = ecx;
    }
}
unsafe fn i_6bce50(r: &mut Pushad, _a: *const u32) {
    unsafe { unlock_field(r, 0xB0) }
}
port!(7, t_6bce50, e_6bce50, i_6bce50, "ret");
unsafe fn i_6bce90(r: &mut Pushad, _a: *const u32) {
    unsafe { unlock_field(r, 0xB4) }
}
port!(8, t_6bce90, e_6bce90, i_6bce90, "ret");

// 0x6C70D0 cutscene_start_nav_set_ecx_edx: EDX / ECX = vec3 pointers
unsafe fn i_6c70d0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let g = rd(0x0252_7D10);
        r.eax = g;
        if g == 0 {
            return;
        }
        let o = g as usize;
        let (e, c) = (r.edx as usize, r.ecx as usize);
        let v = rd(e);
        wd(o + 0x10C, v);
        let v = rd(e + 4);
        wd(o + 0x110, v);
        let v = rd(e + 8);
        wd(o + 0x114, v);
        let v = rd(c);
        wd(o + 0x118, v);
        let v = rd(c + 4);
        wd(o + 0x11C, v);
        r.edx = v;
        let v = rd(c + 8);
        wd(o + 0x120, v);
        r.ecx = v;
    }
}
port!(9, t_6c70d0, e_6c70d0, i_6c70d0, "ret");

// 0x6CCFA0 cutscene_action_index_by_name_stack(name): 0x3f entries of 16 bytes, 0 when not found
unsafe fn i_6ccfa0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = arg(a, 0);
        if name == 0 {
            r.eax = 0;
            return;
        }
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.edi, r.esi, r.ebx]);
        s.ebx = name;
        let mut i = 0u32;
        let mut p = 0x00DD_2B28u32;
        loop {
            s.esi = i;
            s.edi = p;
            let e = rd(p as usize);
            s.eax = e;
            k.call(&mut s, STRICMP, &[e, name], true);
            if s.eax == 0 {
                r.eax = i;
                break;
            }
            i += 1;
            p = p.wrapping_add(0x10);
            if i >= 0x3F {
                r.eax = 0;
                break;
            }
        }
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
port!(10, t_6ccfa0, e_6ccfa0, i_6ccfa0, "ret");

// 0x6CEFB0 cs_camera_list_find_by_name_esi(name): ESI = list ({ptr, _, count}); entries of 16 bytes
unsafe fn i_6cefb0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = arg(a, 0);
        let esi = r.esi as usize;
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.edi, r.ebp, r.ebx]);
        s.ebp = name;
        let mut i = 0i32;
        let mut off = 0u32;
        if (rd(esi + 8) as i32) > 0 {
            s.edi = 0;
            loop {
                s.ebx = off;
                s.edi = i as u32;
                let p = rd(esi).wrapping_add(off);
                s.eax = rd(p as usize);
                let e = s.eax;
                k.call(&mut s, STRICMP, &[name, e], true);
                if s.eax == 0 {
                    r.eax = ((i as u32) << 4).wrapping_add(rd(esi));
                    r.ecx = s.ecx;
                    r.edx = s.edx;
                    return;
                }
                i += 1;
                off = off.wrapping_add(0x10);
                if i >= rd(esi + 8) as i32 {
                    break;
                }
            }
            r.ecx = s.ecx;
            r.edx = s.edx;
        }
        r.eax = 0;
    }
}
port!(11, t_6cefb0, e_6cefb0, i_6cefb0, "ret");

// 0x6E9F40 anim_group_index_by_name_edi: EDI = name; 0x2b entries; -1 when not found
unsafe fn i_6e9f40(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = r.edi;
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi]);
        let mut i = 0u32;
        loop {
            s.esi = i;
            let e = rd(0x00E8_EDD0 + 4 * i as usize);
            s.eax = e;
            k.call(&mut s, STRICMP, &[e, name], true);
            if s.eax == 0 {
                r.eax = i;
                break;
            }
            i += 1;
            if i >= 0x2B {
                r.eax = 0xFFFF_FFFF;
                break;
            }
        }
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
port!(12, t_6e9f40, e_6e9f40, i_6e9f40, "ret");

// 0x705420 physics_body_ptr_by_index_eax: EAX = index (< 0x1388), entries of 40 bytes
unsafe fn i_705420(r: &mut Pushad, _a: *const u32) {
    unsafe {
        if r.eax >= 0x1388 {
            r.eax = 0;
            return;
        }
        let p = r.eax.wrapping_mul(40).wrapping_add(0x0290_FAA0);
        r.eax = rd(p as usize);
    }
}
port!(13, t_705420, e_705420, i_705420, "ret");

// 0x7064C0 vec4_list_push_eax_edx: EAX = list {ptr, cap, count}, EDX = vec4; returns the index or -1
unsafe fn i_7064c0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let l = r.eax as usize;
        let n = rd(l + 8);
        let ecx = n.wrapping_add(1);
        if (ecx as i32) > (rd(l + 4) as i32) {
            r.eax = 0xFFFF_FFFF;
            r.ecx = ecx;
            return;
        }
        wd(l + 8, ecx);
        let d = (n << 4).wrapping_add(rd(l)) as usize;
        let e = r.edx as usize;
        let v = rd(e);
        wd(d, v);
        let v = rd(e + 4);
        wd(d + 4, v);
        let v = rd(e + 8);
        wd(d + 8, v);
        let v = rd(e + 0xC);
        wd(d + 0xC, v);
        r.eax = n;
        r.ecx = d as u32;
        r.edx = v;
    }
}
port!(14, t_7064c0, e_7064c0, i_7064c0, "ret");

// 0x729D70 hk_vec4_mul_in_place_ecx_stack(other): ECX = this; this *= other, lane by lane
unsafe fn i_729d70(r: &mut Pushad, a: *const u32) {
    unsafe {
        use std::arch::x86::*;
        let this = r.ecx as usize;
        let o = arg(a, 0) as usize;
        chk16(this);
        let x0 = _mm_load_ps(this as *const f32);
        chk16(o);
        let x1 = _mm_load_ps(o as *const f32);
        let p = _mm_mul_ps(x0, x1);
        std::ptr::write_volatile(this as *mut __m128, p);
        _mm_storeu_ps(xmm_slot(r, 0) as *mut f32, p);
        _mm_storeu_ps(xmm_slot(r, 1) as *mut f32, x1);
        r.eax = this as u32;
        r.ecx = o as u32;
    }
}
porta!(15, t_729d70, e_729d70, i_729d70, "ret 4", 0);

// 0x735DD0 obj_phys_pos_get_ecx_stack(out): ECX = obj; out = xyz at [[obj+8]+0x10]
unsafe fn i_735dd0(r: &mut Pushad, a: *const u32) {
    unsafe {
        use std::arch::x86::*;
        let base = r.esp as usize;
        let ck = rd(COOKIE) ^ base as u32;
        wd(base + 0x1C, ck);
        let mut s = St::of(r);
        let edx = rd(r.ecx as usize + 8);
        let src = edx as usize + 0x10;
        chk16(src);
        let x0 = _mm_load_ps(src as *const f32);
        let out = arg(a, 0) as usize;
        std::ptr::write_volatile(base as *mut __m128, x0);
        _mm_storeu_ps(xmm_slot(r, 0) as *mut f32, x0);
        for k in 0..3 {
            let v = q32(rd(base + 4 * k));
            wd(out + 4 * k, v);
        }
        s.eax = out as u32;
        s.edx = edx;
        cookie_check(&mut s, rd(base + 0x1C), base as u32);
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
porta!(16, t_735dd0, e_735dd0, i_735dd0, "ret 4", 0x20);

// 0x735E70 obj_phys_pos_set_ecx_stack(src): ECX = obj; [[obj+8]+0x10] = (x, y, z, 0)
unsafe fn i_735e70(r: &mut Pushad, a: *const u32) {
    unsafe {
        use std::arch::x86::*;
        let base = r.esp as usize;
        let ck = rd(COOKIE) ^ base as u32;
        wd(base + 0x1C, ck);
        let mut s = St::of(r);
        let src = arg(a, 0) as usize;
        let v = q32(rd(src));
        wd(base, v);
        let v = q32(rd(src + 4));
        wd(base + 4, v);
        let v = q32(rd(src + 8));
        let eax = rd(r.ecx as usize + 8);
        wd(base + 8, v);
        wd(base + 0xC, 0);
        let x0 = _mm_load_ps(base as *const f32);
        let d = (eax as usize).wrapping_add(0x10);
        if d & 15 != 0 {
            // movaps with a misaligned operand: #GP, reproduced as a store that faults
            std::ptr::write_volatile(0xFFFF_FFFFusize as *mut u8, 0);
        }
        std::ptr::write_volatile(d as *mut __m128, x0);
        _mm_storeu_ps(xmm_slot(r, 0) as *mut f32, x0);
        s.eax = eax;
        cookie_check(&mut s, rd(base + 0x1C), base as u32);
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
porta!(17, t_735e70, e_735e70, i_735e70, "ret 4", 0x20);

// 0x782E60 player_saved_weapon_clear_and_flags
unsafe fn i_782e60(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let g = rd(0x0217_03D4);
        wd(0x00E8_DD90, 0xFFFF_FFFF);
        r.eax = g;
        if g != 0 {
            let p = g as usize + 0x1162;
            wb(p, rb(p) & 0xF8);
        }
    }
}
port!(18, t_782e60, e_782e60, i_782e60, "ret");

// 0x786FB0 contact_index_by_name_eax: EAX = name; one local (frame 4); -1 when not found
unsafe fn i_786fb0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let base = r.esp as usize;
        let name = r.eax;
        wd(base, r.ecx);
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi, r.ecx]);
        s.edx = 0;
        s.eax = base as u32;
        k.call(&mut s, HASH_NAME, &[name], true);
        let count = rd(0x0252_8400) as i32;
        s.edx = count as u32;
        let e = s.eax;
        let mut res = 0u32;
        if count <= 0 {
            res = 0xFFFF_FFFF;
        } else {
            let h = rd(e as usize);
            let mut p = 0x029D_C25Cu32;
            loop {
                if rd(p as usize) == h {
                    break;
                }
                res = res.wrapping_add(1);
                p = p.wrapping_add(0x3AC);
                if res as i32 >= count {
                    res = 0xFFFF_FFFF;
                    break;
                }
            }
        }
        r.eax = res;
        r.ecx = rd(base);
        r.edx = s.edx;
    }
}
portf!(19, t_786fb0, e_786fb0, i_786fb0, "ret", 4);

// 0x788410 cellphone_contact_find_by_name_eax: EAX = name; one local (frame 4); 0 when not found
unsafe fn i_788410(r: &mut Pushad, a: *const u32) {
    unsafe {
        let base = r.esp as usize;
        let name = r.eax;
        wd(base, r.ecx);
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi, r.ecx]);
        s.edx = 0;
        s.eax = base as u32;
        k.call(&mut s, HASH_NAME, &[name], true);
        let count = rd(0x0252_8410) as i32;
        s.edx = count as u32;
        let mut res = 0u32;
        if count > 0 {
            let h = rd(s.eax as usize);
            let mut i = 0i32;
            let mut p = 0x029D_F064u32;
            loop {
                if rd(p as usize) == h {
                    res = 0x029D_F058u32.wrapping_add((i as u32).wrapping_mul(0x2C));
                    break;
                }
                i += 1;
                p = p.wrapping_add(0x2C);
                if i >= count {
                    break;
                }
            }
        }
        r.eax = res;
        r.ecx = rd(base);
        r.edx = s.edx;
    }
}
portf!(20, t_788410, e_788410, i_788410, "ret", 4);

// 0x7A4330 hud_flags_140c8a3_set_from_1f8b0cc: byte [0x140c8a3] = value chosen by [0x1f8b0cc]
unsafe fn i_7a4330(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut ecx = rd(0x01F8_B0CC);
        let mut v = 0x40u8;
        if ecx <= 0x86 {
            ecx = rb(0x007A_43EC + ecx as usize) as u32;
            // the jump table at 0x7a43bc, each case `or al, K; or al, 0x40`
            v = match ecx {
                0 => 0xFB,
                1 => 0x42,
                2 => 0x41,
                3 => 0x44,
                4 => 0x48,
                5 => 0x50,
                6 => 0x60,
                7 => 0xC0,
                8 => 0x41,
                9 => 0x40,
                10 => 0x4B,
                _ => 0x40,
            };
        }
        wb(0x0140_C8A3, v);
        r.eax = (r.eax & !0xFF) | v as u32;
        r.ecx = ecx;
    }
}
port!(21, t_7a4330, e_7a4330, i_7a4330, "ret");

// 0x7A4B30 minimap_icon_index_by_name_edi: EDI = name; 0x81 entries; -1 when not found
unsafe fn i_7a4b30(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = r.edi;
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi]);
        let mut i = 0u32;
        loop {
            s.esi = i;
            let e = rd(0x00DD_1718 + 4 * i as usize);
            s.eax = e;
            k.call(&mut s, STRICMP, &[name, e], true);
            if s.eax == 0 {
                r.eax = i;
                break;
            }
            i += 1;
            if i >= 0x81 {
                r.eax = 0xFFFF_FFFF;
                break;
            }
        }
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
port!(22, t_7a4b30, e_7a4b30, i_7a4b30, "ret");

// 0x7AD970 / 0x7AD9B0 food_store_flag_a / b_get_by_name_edi: EDI = name; 4 entries; AL = flag byte
unsafe fn food_get(r: &mut Pushad, a: *const u32, names: usize, flags: usize) {
    unsafe {
        let name = r.edi;
        if name == 0 {
            r.eax &= !0xFF;
            return;
        }
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi]);
        let mut i = 0u32;
        loop {
            s.esi = i;
            let e = rd(names + 4 * i as usize);
            s.eax = e;
            k.call(&mut s, STRICMP, &[e, name], true);
            if s.eax == 0 {
                r.eax = rb(flags + i as usize) as u32;
                break;
            }
            i += 1;
            if i >= 4 {
                r.eax = s.eax & !0xFF;
                break;
            }
        }
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
unsafe fn i_7ad970(r: &mut Pushad, a: *const u32) {
    unsafe { food_get(r, a, 0x00DD_1490, 0x01F9_1B54) }
}
port!(23, t_7ad970, e_7ad970, i_7ad970, "ret");
unsafe fn i_7ad9b0(r: &mut Pushad, a: *const u32) {
    unsafe { food_get(r, a, 0x00DD_14A0, 0x01F9_1B58) }
}
port!(24, t_7ad9b0, e_7ad9b0, i_7ad9b0, "ret");

// 0x7ADA20 food_store_flag_b_set_by_name_edi: EDI = name; sets the flag byte of the matching entry
unsafe fn i_7ada20(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = r.edi;
        if name == 0 {
            return;
        }
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi]);
        let mut i = 0u32;
        loop {
            s.esi = i;
            let e = rd(0x00DD_14A0 + 4 * i as usize);
            s.eax = e;
            k.call(&mut s, STRICMP, &[e, name], true);
            if s.eax == 0 {
                wb(0x01F9_1B58 + i as usize, 1);
                break;
            }
            i += 1;
            if i >= 4 {
                break;
            }
        }
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
port!(25, t_7ada20, e_7ada20, i_7ada20, "ret");

// 0x7BA860 customization_item_find_by_name_eax: EAX = name; one local (frame 4); -1 when not found
unsafe fn i_7ba860(r: &mut Pushad, a: *const u32) {
    unsafe {
        let base = r.esp as usize;
        let name = r.eax;
        wd(base, r.ecx);
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi, r.ecx]);
        s.edx = 0;
        s.eax = base as u32;
        k.call(&mut s, HASH_NAME, &[name], true);
        let count = rd(0x0252_88BC) as i32;
        s.edx = count as u32;
        let mut res = 0u32;
        if count <= 0 {
            res = 0xFFFF_FFFF;
        } else {
            let h = rd(s.eax as usize);
            let tbl = rd(0x0252_88B8);
            loop {
                if rd(tbl as usize + 8 * res as usize) == h {
                    break;
                }
                res = res.wrapping_add(1);
                if res as i32 >= count {
                    res = 0xFFFF_FFFF;
                    break;
                }
            }
        }
        r.eax = res;
        r.ecx = rd(base);
        r.edx = s.edx;
    }
}
portf!(26, t_7ba860, e_7ba860, i_7ba860, "ret", 4);

// 0x7D0E60 pcr_anim_index_by_name_edi: EDI = name; 5 entries; -1 when not found
unsafe fn i_7d0e60(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = r.edi;
        if name == 0 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi, r.ebx]);
        s.ebx = 0xFFFF_FFFF;
        let mut i = 0u32;
        loop {
            s.esi = i;
            let e = rd(0x00E8_D29C + 4 * i as usize);
            s.eax = e;
            k.call(&mut s, STRICMP, &[e, name], true);
            if s.eax == 0 {
                r.eax = i;
                break;
            }
            i += 1;
            if i >= 5 {
                r.eax = 0xFFFF_FFFF;
                break;
            }
        }
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
port!(27, t_7d0e60, e_7d0e60, i_7d0e60, "ret");


// 0x7A0E40 hud_msg_node_alloc_to_active_edx: EDX = list index (0..8), stack: sort key (0 = push at the head)
unsafe fn i_7a0e40(r: &mut Pushad, a: *const u32) {
    unsafe {
        let key = arg(a, 0);
        let idx = r.edx;
        if idx == 0xFFFF_FFFF || (idx as i32) >= 8 {
            r.eax = 0;
            return;
        }
        let s10 = 0x01F9_1010 + 4 * idx as usize;
        let s30 = 0x01F9_1030 + 4 * idx as usize;
        let eax = rd(s10);
        if eax == 0 {
            r.eax = 0;
            return;
        }
        let n = eax as usize;
        let mut ecx = rd(n + 4);
        if ecx == eax {
            wd(n + 4, 0);
            wd(n, 0);
            wd(s10, 0);
        } else {
            wd(s10, ecx);
            ecx = rd(n);
            if ecx != 0 {
                let esi = rd(n + 4);
                wd(ecx as usize + 4, esi);
            }
            ecx = rd(n + 4);
            if ecx != 0 {
                let esi = rd(n);
                wd(ecx as usize, esi);
            }
            wd(n + 4, 0);
            wd(n, 0);
        }
        r.eax = eax;
        if key == 0 {
            ecx = rd(s30);
            if ecx == 0 {
                wd(n + 4, eax);
                wd(n, eax);
                wd(s30, eax);
                r.ecx = 0;
                return;
            }
            ecx = rd(ecx as usize);
            wd(ecx as usize + 4, eax);
            ecx = rd(s30);
            ecx = rd(ecx as usize);
            wd(n, ecx);
            ecx = rd(s30);
            wd(ecx as usize, eax);
            ecx = rd(s30);
            wd(n + 4, ecx);
            wd(s30, eax);
            r.ecx = ecx;
            return;
        }
        let esi = rd(s30);
        if esi == 0 {
            wd(n + 4, eax);
            wd(n, eax);
            wd(s30, eax);
            r.ecx = ecx;
            return;
        }
        let edi = rd(esi as usize);
        ecx = edi;
        if ecx != 0 {
            loop {
                if (rd(ecx as usize + 0x1C) as i32) <= (key as i32) {
                    // 0x7a0f44: insert before this node
                    let mut edx = rd(ecx as usize + 4);
                    wd(n + 4, edx);
                    wd(n, ecx);
                    edx = rd(ecx as usize + 4);
                    wd(edx as usize, eax);
                    wd(ecx as usize + 4, eax);
                    r.ecx = ecx;
                    r.edx = edx;
                    return;
                }
                if ecx == esi {
                    break;
                }
                ecx = rd(ecx as usize);
                if ecx == 0 {
                    break;
                }
            }
        }
        // 0x7a0f1f: append at the tail
        wd(n, edi);
        ecx = rd(s30);
        wd(n + 4, ecx);
        ecx = rd(s30);
        ecx = rd(ecx as usize);
        wd(ecx as usize + 4, eax);
        let edx = rd(s30);
        wd(edx as usize, eax);
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(28, t_7a0e40, e_7a0e40, i_7a0e40, "ret");

// 0x7A1BE0 hud_msg_list_1f91030_release_by_field_20_esi: ESI = list index, stack: field-20 value to release
unsafe fn i_7a1be0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let key = arg(a, 0);
        let esi = r.esi;
        if (esi as i32) >= 8 {
            return;
        }
        let s30 = 0x01F9_1030 + 4 * esi as usize;
        let s10 = 0x01F9_1010 + 4 * esi as usize;
        let mut eax = rd(s30);
        let mut ecx = r.ecx;
        let mut edx = r.edx;
        loop {
            if eax == 0 {
                break;
            }
            let n = eax as usize;
            edx = rd(n + 4);
            let edi = rd(s30);
            ecx = if edx != edi { edx } else { 0 };
            if key == rd(n + 0x20) {
                let mut skip = false;
                if edi == eax {
                    if edx == eax {
                        wd(n + 4, 0);
                        wd(n, 0);
                        wd(s30, 0);
                        skip = true;
                    } else {
                        wd(s30, edx);
                    }
                }
                if !skip {
                    edx = rd(n);
                    if edx != 0 {
                        let e = rd(n + 4);
                        wd(edx as usize + 4, e);
                    }
                    edx = rd(n + 4);
                    if edx != 0 {
                        let e = rd(n);
                        wd(edx as usize, e);
                    }
                    wd(n + 4, 0);
                    wd(n, 0);
                }
                edx = rd(s10);
                if edx == 0 {
                    wd(n + 4, eax);
                    wd(n, eax);
                    wd(s10, eax);
                } else {
                    edx = rd(edx as usize);
                    wd(n, edx);
                    edx = rd(s10);
                    wd(n + 4, edx);
                    edx = rd(s10);
                    edx = rd(edx as usize);
                    wd(edx as usize + 4, eax);
                    edx = rd(s10);
                    wd(edx as usize, eax);
                }
                edx = 0xFFFF_FFFF;
                wd(n + 0xC, edx);
                wd(n + 0x10, 0);
                wd(n + 0x20, edx);
                wd(n + 0x1C, 0);
            }
            eax = ecx;
        }
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(29, t_7a1be0, e_7a1be0, i_7a1be0, "ret");

const IMP_ENTER: usize = 0x00DB_80CC; // import slot: lock
const IMP_LEAVE: usize = 0x00DB_80D0; // import slot: unlock

// 0x7A5170 pool_objective_icon_hookups_alloc: takes the first free node of the pool list, moves it to the tail
unsafe fn i_7a5170(r: &mut Pushad, a: *const u32) {
    unsafe {
        const LOCK: u32 = 0x029E_7AD8;
        if rb(0x029E_7AC8) != 0 && rd(0x029E_7ABC) == 0 {
            r.eax = 0;
            return;
        }
        let mut s = St::of(r);
        let mut k = Stk::new(a, &[r.esi]);
        k.call(&mut s, rd(IMP_ENTER) as usize, &[LOCK], true);
        let esi = rd(0x029E_7AB8);
        s.esi = esi;
        if esi == 0 {
            k.call(&mut s, rd(IMP_LEAVE) as usize, &[LOCK], true);
            r.eax = 0;
            r.ecx = s.ecx;
            r.edx = s.edx;
            return;
        }
        let n = esi as usize;
        let mut ecx = rd(n + 0x18);
        let eax = esi.wrapping_add(0x18);
        let e = eax as usize;
        if ecx == esi {
            wd(e, 0);
            wd(n + 0x1C, 0);
            wd(0x029E_7AB8, 0);
        } else {
            wd(0x029E_7AB8, ecx);
            ecx = rd(n + 0x1C);
            if ecx != 0 {
                let edx = rd(e);
                wd(ecx as usize + 0x18, edx);
                s.edx = edx;
            }
            ecx = rd(e);
            if ecx != 0 {
                let edx = rd(n + 0x1C);
                wd(ecx as usize + 0x1C, edx);
                s.edx = edx;
            }
            wd(e, 0);
            wd(n + 0x1C, 0);
        }
        ecx = rd(0x029E_7AB4);
        if ecx == 0 {
            wd(e, esi);
            wd(n + 0x1C, esi);
        } else {
            ecx = rd(ecx as usize + 0x1C);
            wd(ecx as usize + 0x18, esi);
            let mut edx = rd(0x029E_7AB4);
            ecx = rd(edx as usize + 0x1C);
            wd(n + 0x1C, ecx);
            edx = rd(0x029E_7AB4);
            wd(edx as usize + 0x1C, esi);
            ecx = rd(0x029E_7AB4);
            wd(e, ecx);
            s.edx = edx;
        }
        s.eax = eax;
        s.ecx = ecx;
        wd(0x029E_7AB4, esi);
        k.call(&mut s, rd(IMP_LEAVE) as usize, &[LOCK], true);
        r.eax = esi;
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
port!(30, t_7a5170, e_7a5170, i_7a5170, "ret");

const B_5E6B20: [u8; 49] = [
    0xD9, 0x02, 0xD9, 0x01, 0xDA, 0xE9, 0xDF, 0xE0, 0xF6, 0xC4, 0x44, 0x7A, 0x21, 0xD9, 0x42, 0x04,
    0xD9, 0x41, 0x04, 0xDA, 0xE9, 0xDF, 0xE0, 0xF6, 0xC4, 0x44, 0x7A, 0x12, 0xD9, 0x42, 0x08, 0xD9,
    0x41, 0x08, 0xDA, 0xE9, 0xDF, 0xE0, 0xF6, 0xC4, 0x44, 0x7A, 0x03, 0xB0, 0x01, 0xC3, 0x32, 0xC0,
    0xC3,
];
const B_5FEAC0: [u8; 56] = [
    0x8B, 0x96, 0x3C, 0x13, 0x00, 0x00, 0x53, 0x33, 0xC0, 0x85, 0xD2, 0x57, 0x76, 0x18, 0x8B, 0x39,
    0x8D, 0x8E, 0x88, 0x12, 0x00, 0x00, 0x8B, 0x19, 0x39, 0x3B, 0x74, 0x0F, 0x83, 0xC0, 0x01, 0x83,
    0xC1, 0x24, 0x3B, 0xC2, 0x72, 0xF0, 0x5F, 0x33, 0xC0, 0x5B, 0xC3, 0x8D, 0x14, 0xC0, 0x5F, 0x8D,
    0x84, 0x96, 0x88, 0x12, 0x00, 0x00, 0x5B, 0xC3,
];
const B_6097C0: [u8; 4] = [
    0x8B, 0x40, 0x18, 0xC3,
];
const B_62CB50: [u8; 52] = [
    0xA1, 0x88, 0x78, 0x52, 0x02, 0x85, 0xC0, 0x74, 0x2A, 0x8B, 0x48, 0x08, 0x8B, 0x01, 0x8B, 0x50,
    0x08, 0xFF, 0xD2, 0x83, 0xF8, 0x10, 0x75, 0x1B, 0xA1, 0x88, 0x78, 0x52, 0x02, 0x83, 0x78, 0x10,
    0x04, 0x75, 0x10, 0x39, 0xB4, 0xB8, 0x8C, 0x00, 0x00, 0x00, 0x73, 0x07, 0x89, 0xB4, 0xB8, 0x8C,
    0x00, 0x00, 0x00, 0xC3,
];
const B_6A6E50: [u8; 37] = [
    0x51, 0x8D, 0x04, 0x24, 0x50, 0x33, 0xC0, 0xE8, 0xD4, 0x5C, 0x53, 0x00, 0x8D, 0x0C, 0x24, 0xE8,
    0x5C, 0x73, 0xFF, 0xFF, 0x85, 0xC0, 0x75, 0x04, 0x32, 0xC0, 0x59, 0xC3, 0x8A, 0x40, 0x08, 0xD0,
    0xE8, 0x24, 0x01, 0x59, 0xC3,
];
const B_6A7C90: [u8; 58] = [
    0x85, 0xFF, 0x53, 0xBB, 0x01, 0x00, 0x00, 0x00, 0x74, 0x2C, 0x56, 0x33, 0xF6, 0x8D, 0x49, 0x00,
    0x8B, 0x04, 0xB5, 0x04, 0x30, 0xDD, 0x00, 0x50, 0x57, 0xE8, 0x82, 0x13, 0x5F, 0x00, 0x83, 0xC4,
    0x08, 0x85, 0xC0, 0x74, 0x0C, 0x03, 0xF3, 0x83, 0xFE, 0x07, 0x7C, 0xE4, 0x5E, 0x8B, 0xC3, 0x5B,
    0xC3, 0x8B, 0xC6, 0x5E, 0x5B, 0xC3, 0x8B, 0xC3, 0x5B, 0xC3,
];
const B_6B2BE0: [u8; 72] = [
    0x85, 0xFF, 0x75, 0x03, 0x33, 0xC0, 0xC3, 0x56, 0x33, 0xF6, 0x39, 0x35, 0x00, 0x5C, 0xE9, 0x00,
    0x74, 0x29, 0xB8, 0x00, 0x5C, 0xE9, 0x00, 0x8B, 0x00, 0x50, 0x57, 0xE8, 0x30, 0x64, 0x5E, 0x00,
    0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x18, 0x83, 0xC6, 0x01, 0x83, 0x3C, 0xF5, 0x00, 0x5C, 0xE9,
    0x00, 0x00, 0x8D, 0x04, 0xF5, 0x00, 0x5C, 0xE9, 0x00, 0x75, 0xDC, 0x33, 0xC0, 0x5E, 0xC3, 0x8B,
    0x04, 0xF5, 0x04, 0x5C, 0xE9, 0x00, 0x5E, 0xC3,
];
const B_6BC860: [u8; 56] = [
    0x51, 0x56, 0x8D, 0x44, 0x24, 0x04, 0x50, 0x33, 0xC0, 0xE8, 0xC2, 0x02, 0x52, 0x00, 0x8B, 0x15,
    0x9C, 0xA2, 0x45, 0x01, 0x33, 0xC9, 0x85, 0xD2, 0x76, 0x19, 0x8B, 0x74, 0x24, 0x04, 0xB8, 0x18,
    0xD0, 0x7D, 0x02, 0x39, 0x30, 0x74, 0x0E, 0x83, 0xC1, 0x01, 0x05, 0xD0, 0x00, 0x00, 0x00, 0x3B,
    0xCA, 0x72, 0xF0, 0x33, 0xC0, 0x5E, 0x59, 0xC3,
];
const B_6BCE50: [u8; 49] = [
    0x8B, 0x15, 0x9C, 0xA2, 0x45, 0x01, 0x33, 0xC0, 0x85, 0xD2, 0x56, 0x76, 0x18, 0x8B, 0x31, 0xB9,
    0x18, 0xD0, 0x7D, 0x02, 0x39, 0x31, 0x74, 0x11, 0x83, 0xC0, 0x01, 0x81, 0xC1, 0xD0, 0x00, 0x00,
    0x00, 0x3B, 0xC2, 0x72, 0xEF, 0x33, 0xC0, 0x5E, 0xC3, 0x8B, 0x81, 0xB0, 0x00, 0x00, 0x00, 0x5E,
    0xC3,
];
const B_6BCE90: [u8; 49] = [
    0x8B, 0x15, 0x9C, 0xA2, 0x45, 0x01, 0x33, 0xC0, 0x85, 0xD2, 0x56, 0x76, 0x18, 0x8B, 0x31, 0xB9,
    0x18, 0xD0, 0x7D, 0x02, 0x39, 0x31, 0x74, 0x11, 0x83, 0xC0, 0x01, 0x81, 0xC1, 0xD0, 0x00, 0x00,
    0x00, 0x3B, 0xC2, 0x72, 0xEF, 0x33, 0xC0, 0x5E, 0xC3, 0x8B, 0x81, 0xB4, 0x00, 0x00, 0x00, 0x5E,
    0xC3,
];
const B_6C70D0: [u8; 64] = [
    0xA1, 0x10, 0x7D, 0x52, 0x02, 0x85, 0xC0, 0x74, 0x36, 0x56, 0x8B, 0x32, 0x89, 0xB0, 0x0C, 0x01,
    0x00, 0x00, 0x8B, 0x72, 0x04, 0x89, 0xB0, 0x10, 0x01, 0x00, 0x00, 0x8B, 0x52, 0x08, 0x89, 0x90,
    0x14, 0x01, 0x00, 0x00, 0x8B, 0x11, 0x89, 0x90, 0x18, 0x01, 0x00, 0x00, 0x8B, 0x51, 0x04, 0x89,
    0x90, 0x1C, 0x01, 0x00, 0x00, 0x8B, 0x49, 0x08, 0x89, 0x88, 0x20, 0x01, 0x00, 0x00, 0x5E, 0xC3,
];
const B_6CCFA0: [u8; 61] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x85, 0xDB, 0x75, 0x04, 0x33, 0xC0, 0x5B, 0xC3, 0x56, 0x57, 0x33,
    0xF6, 0xBF, 0x28, 0x2B, 0xDD, 0x00, 0x8B, 0x07, 0x53, 0x50, 0xE8, 0x71, 0xC0, 0x5C, 0x00, 0x83,
    0xC4, 0x08, 0x85, 0xC0, 0x74, 0x11, 0x83, 0xC6, 0x01, 0x83, 0xC7, 0x10, 0x83, 0xFE, 0x3F, 0x72,
    0xE5, 0x5F, 0x5E, 0x33, 0xC0, 0x5B, 0xC3, 0x5F, 0x8B, 0xC6, 0x5E, 0x5B, 0xC3,
];
const B_6CEFB0: [u8; 64] = [
    0x53, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x57, 0x33, 0xFF, 0x39, 0x7E, 0x08, 0x7E, 0x21, 0x33, 0xDB,
    0x8B, 0x06, 0x03, 0xC3, 0x8B, 0x00, 0x50, 0x55, 0xE8, 0x63, 0xA0, 0x5C, 0x00, 0x83, 0xC4, 0x08,
    0x85, 0xC0, 0x74, 0x11, 0x83, 0xC7, 0x01, 0x83, 0xC3, 0x10, 0x3B, 0x7E, 0x08, 0x7C, 0xE1, 0x5F,
    0x5D, 0x33, 0xC0, 0x5B, 0xC3, 0x8B, 0xC7, 0x5F, 0xC1, 0xE0, 0x04, 0x03, 0x06, 0x5D, 0x5B, 0xC3,
];
const B_6E9F40: [u8; 41] = [
    0x56, 0x33, 0xF6, 0x8B, 0x04, 0xB5, 0xD0, 0xED, 0xE8, 0x00, 0x57, 0x50, 0xE8, 0xDF, 0xF0, 0x5A,
    0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x0D, 0x83, 0xC6, 0x01, 0x83, 0xFE, 0x2B, 0x7C, 0xE3,
    0x83, 0xC8, 0xFF, 0x5E, 0xC3, 0x8B, 0xC6, 0x5E, 0xC3,
];
const B_705420: [u8; 21] = [
    0x3D, 0x88, 0x13, 0x00, 0x00, 0x72, 0x03, 0x33, 0xC0, 0xC3, 0x8D, 0x04, 0x80, 0x8B, 0x04, 0xC5,
    0xA0, 0xFA, 0x90, 0x02, 0xC3,
];
const B_7064C0: [u8; 53] = [
    0x56, 0x8B, 0xF0, 0x8B, 0x46, 0x08, 0x8D, 0x48, 0x01, 0x3B, 0x4E, 0x04, 0x7E, 0x05, 0x83, 0xC8,
    0xFF, 0x5E, 0xC3, 0x89, 0x4E, 0x08, 0x8B, 0xC8, 0xC1, 0xE1, 0x04, 0x03, 0x0E, 0x8B, 0x32, 0x89,
    0x31, 0x8B, 0x72, 0x04, 0x89, 0x71, 0x04, 0x8B, 0x72, 0x08, 0x89, 0x71, 0x08, 0x8B, 0x52, 0x0C,
    0x89, 0x51, 0x0C, 0x5E, 0xC3,
];
const B_729D70: [u8; 29] = [
    0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF0, 0x8B, 0xC1, 0x8B, 0x4D, 0x08, 0x0F, 0x28, 0x00, 0x0F, 0x28,
    0x09, 0x0F, 0x59, 0xC1, 0x0F, 0x29, 0x00, 0x8B, 0xE5, 0x5D, 0xC2, 0x04, 0x00,
];
const B_735DD0: [u8; 70] = [
    0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF0, 0x83, 0xEC, 0x20, 0xA1, 0x50, 0x0B, 0xE8, 0x00, 0x33, 0xC4,
    0x89, 0x44, 0x24, 0x1C, 0x8B, 0x51, 0x08, 0x0F, 0x28, 0x42, 0x10, 0x8B, 0x45, 0x08, 0x8B, 0x4C,
    0x24, 0x1C, 0x0F, 0x29, 0x04, 0x24, 0xD9, 0x04, 0x24, 0xD9, 0x18, 0x33, 0xCC, 0xD9, 0x44, 0x24,
    0x04, 0xD9, 0x58, 0x04, 0xD9, 0x44, 0x24, 0x08, 0xD9, 0x58, 0x08, 0xE8, 0x3F, 0x02, 0x56, 0x00,
    0x8B, 0xE5, 0x5D, 0xC2, 0x04, 0x00,
];
const B_735E70: [u8; 76] = [
    0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF0, 0x83, 0xEC, 0x20, 0xA1, 0x50, 0x0B, 0xE8, 0x00, 0x33, 0xC4,
    0x89, 0x44, 0x24, 0x1C, 0x8B, 0x45, 0x08, 0xD9, 0x00, 0xD9, 0x1C, 0x24, 0xD9, 0x40, 0x04, 0xD9,
    0x5C, 0x24, 0x04, 0xD9, 0x40, 0x08, 0x8B, 0x41, 0x08, 0x8B, 0x4C, 0x24, 0x1C, 0xD9, 0x5C, 0x24,
    0x08, 0xD9, 0xEE, 0x33, 0xCC, 0xD9, 0x5C, 0x24, 0x0C, 0x0F, 0x28, 0x04, 0x24, 0x0F, 0x29, 0x40,
    0x10, 0xE8, 0x99, 0x01, 0x56, 0x00, 0x8B, 0xE5, 0x5D, 0xC2, 0x04, 0x00,
];
const B_782E60: [u8; 27] = [
    0xA1, 0xD4, 0x03, 0x17, 0x02, 0x85, 0xC0, 0xC7, 0x05, 0x90, 0xDD, 0xE8, 0x00, 0xFF, 0xFF, 0xFF,
    0xFF, 0x74, 0x07, 0x80, 0xA0, 0x62, 0x11, 0x00, 0x00, 0xF8, 0xC3,
];
const B_786FB0: [u8; 58] = [
    0x51, 0x56, 0x50, 0x33, 0xD2, 0x8D, 0x44, 0x24, 0x08, 0xE8, 0x72, 0x5A, 0x45, 0x00, 0x8B, 0x15,
    0x00, 0x84, 0x52, 0x02, 0x8B, 0xC8, 0x33, 0xC0, 0x85, 0xD2, 0x7E, 0x18, 0x8B, 0x31, 0xB9, 0x5C,
    0xC2, 0x9D, 0x02, 0x39, 0x31, 0x74, 0x10, 0x83, 0xC0, 0x01, 0x81, 0xC1, 0xAC, 0x03, 0x00, 0x00,
    0x3B, 0xC2, 0x7C, 0xEF, 0x83, 0xC8, 0xFF, 0x5E, 0x59, 0xC3,
];
const B_788410: [u8; 66] = [
    0x51, 0x56, 0x50, 0x33, 0xD2, 0x8D, 0x44, 0x24, 0x08, 0xE8, 0x12, 0x46, 0x45, 0x00, 0x8B, 0x15,
    0x10, 0x84, 0x52, 0x02, 0x33, 0xC9, 0x85, 0xD2, 0x7E, 0x15, 0x8B, 0x30, 0xB8, 0x64, 0xF0, 0x9D,
    0x02, 0x39, 0x30, 0x74, 0x0F, 0x83, 0xC1, 0x01, 0x83, 0xC0, 0x2C, 0x3B, 0xCA, 0x7C, 0xF2, 0x33,
    0xC0, 0x5E, 0x59, 0xC3, 0x6B, 0xC9, 0x2C, 0x81, 0xC1, 0x58, 0xF0, 0x9D, 0x02, 0x8B, 0xC1, 0x5E,
    0x59, 0xC3,
];
const B_7A4330: [u8; 323] = [
    0x8B, 0x0D, 0xCC, 0xB0, 0xF8, 0x01, 0x32, 0xC0, 0x81, 0xF9, 0x86, 0x00, 0x00, 0x00, 0x77, 0x74,
    0x0F, 0xB6, 0x89, 0xEC, 0x43, 0x7A, 0x00, 0xFF, 0x24, 0x8D, 0xBC, 0x43, 0x7A, 0x00, 0x0C, 0xFB,
    0x0C, 0x40, 0xA2, 0xA3, 0xC8, 0x40, 0x01, 0xC3, 0x0C, 0x02, 0x0C, 0x40, 0xA2, 0xA3, 0xC8, 0x40,
    0x01, 0xC3, 0x0C, 0x01, 0x0C, 0x40, 0xA2, 0xA3, 0xC8, 0x40, 0x01, 0xC3, 0x0C, 0x04, 0x0C, 0x40,
    0xA2, 0xA3, 0xC8, 0x40, 0x01, 0xC3, 0x0C, 0x08, 0x0C, 0x40, 0xA2, 0xA3, 0xC8, 0x40, 0x01, 0xC3,
    0x0C, 0x10, 0x0C, 0x40, 0xA2, 0xA3, 0xC8, 0x40, 0x01, 0xC3, 0x0C, 0x20, 0x0C, 0x40, 0xA2, 0xA3,
    0xC8, 0x40, 0x01, 0xC3, 0x0C, 0x80, 0x0C, 0x40, 0xA2, 0xA3, 0xC8, 0x40, 0x01, 0xC3, 0x0C, 0x41,
    0x0C, 0x40, 0xA2, 0xA3, 0xC8, 0x40, 0x01, 0xC3, 0x0C, 0x40, 0x0C, 0x40, 0xA2, 0xA3, 0xC8, 0x40,
    0x01, 0xC3, 0x0C, 0x0B, 0x0C, 0x40, 0xA2, 0xA3, 0xC8, 0x40, 0x01, 0xC3, 0x4E, 0x43, 0x7A, 0x00,
    0x58, 0x43, 0x7A, 0x00, 0x62, 0x43, 0x7A, 0x00, 0x6C, 0x43, 0x7A, 0x00, 0x76, 0x43, 0x7A, 0x00,
    0x80, 0x43, 0x7A, 0x00, 0x8A, 0x43, 0x7A, 0x00, 0x94, 0x43, 0x7A, 0x00, 0x9E, 0x43, 0x7A, 0x00,
    0xA8, 0x43, 0x7A, 0x00, 0xB2, 0x43, 0x7A, 0x00, 0xB4, 0x43, 0x7A, 0x00, 0x00, 0x01, 0x02, 0x03,
    0x04, 0x05, 0x06, 0x07, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B,
    0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B,
    0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B,
    0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B,
    0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B,
    0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B,
    0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B,
    0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x0B, 0x08, 0x08, 0x08,
    0x09, 0x08, 0x0A,
];
const B_7A4B30: [u8; 44] = [
    0x56, 0x33, 0xF6, 0x8B, 0x04, 0xB5, 0x18, 0x17, 0xDD, 0x00, 0x50, 0x57, 0xE8, 0xEF, 0x44, 0x4F,
    0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x10, 0x83, 0xC6, 0x01, 0x81, 0xFE, 0x81, 0x00, 0x00,
    0x00, 0x72, 0xE0, 0x83, 0xC8, 0xFF, 0x5E, 0xC3, 0x8B, 0xC6, 0x5E, 0xC3,
];
const B_7AD970: [u8; 57] = [
    0x85, 0xFF, 0x75, 0x03, 0x32, 0xC0, 0xC3, 0x56, 0x33, 0xF6, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00,
    0x8B, 0x04, 0xB5, 0x90, 0x14, 0xDD, 0x00, 0x57, 0x50, 0xE8, 0xA2, 0xB6, 0x4E, 0x00, 0x83, 0xC4,
    0x08, 0x85, 0xC0, 0x74, 0x0C, 0x83, 0xC6, 0x01, 0x83, 0xFE, 0x04, 0x72, 0xE3, 0x32, 0xC0, 0x5E,
    0xC3, 0x8A, 0x86, 0x54, 0x1B, 0xF9, 0x01, 0x5E, 0xC3,
];
const B_7AD9B0: [u8; 57] = [
    0x85, 0xFF, 0x75, 0x03, 0x32, 0xC0, 0xC3, 0x56, 0x33, 0xF6, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00,
    0x8B, 0x04, 0xB5, 0xA0, 0x14, 0xDD, 0x00, 0x57, 0x50, 0xE8, 0x62, 0xB6, 0x4E, 0x00, 0x83, 0xC4,
    0x08, 0x85, 0xC0, 0x74, 0x0C, 0x83, 0xC6, 0x01, 0x83, 0xFE, 0x04, 0x72, 0xE3, 0x32, 0xC0, 0x5E,
    0xC3, 0x8A, 0x86, 0x58, 0x1B, 0xF9, 0x01, 0x5E, 0xC3,
];
const B_7ADA20: [u8; 47] = [
    0x85, 0xFF, 0x74, 0x2A, 0x56, 0x33, 0xF6, 0x8B, 0x04, 0xB5, 0xA0, 0x14, 0xDD, 0x00, 0x57, 0x50,
    0xE8, 0xFB, 0xB5, 0x4E, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x0A, 0x83, 0xC6, 0x01, 0x83,
    0xFE, 0x04, 0x72, 0xE3, 0x5E, 0xC3, 0xC6, 0x86, 0x58, 0x1B, 0xF9, 0x01, 0x01, 0x5E, 0xC3,
];
const B_7BA860: [u8; 54] = [
    0x51, 0x56, 0x50, 0x33, 0xD2, 0x8D, 0x44, 0x24, 0x08, 0xE8, 0xC2, 0x21, 0x42, 0x00, 0x8B, 0x15,
    0xBC, 0x88, 0x52, 0x02, 0x8B, 0xC8, 0x33, 0xC0, 0x85, 0xD2, 0x7E, 0x14, 0x8B, 0x09, 0x8B, 0x35,
    0xB8, 0x88, 0x52, 0x02, 0x39, 0x0C, 0xC6, 0x74, 0x0A, 0x83, 0xC0, 0x01, 0x3B, 0xC2, 0x7C, 0xF4,
    0x83, 0xC8, 0xFF, 0x5E, 0x59, 0xC3,
];
const B_7D0E60: [u8; 57] = [
    0x85, 0xFF, 0x75, 0x04, 0x83, 0xC8, 0xFF, 0xC3, 0x53, 0x56, 0x83, 0xCB, 0xFF, 0x33, 0xF6, 0x90,
    0x8B, 0x04, 0xB5, 0x9C, 0xD2, 0xE8, 0x00, 0x57, 0x50, 0xE8, 0xB2, 0x81, 0x4C, 0x00, 0x83, 0xC4,
    0x08, 0x85, 0xC0, 0x74, 0x0D, 0x83, 0xC6, 0x01, 0x83, 0xFE, 0x05, 0x72, 0xE3, 0x5E, 0x8B, 0xC3,
    0x5B, 0xC3, 0x8B, 0xDE, 0x5E, 0x8B, 0xC3, 0x5B, 0xC3,
];
const B_7A0E40: [u8; 296] = [
    0x83, 0xFA, 0xFF, 0x55, 0x8B, 0x6C, 0x24, 0x08, 0x74, 0x10, 0x83, 0xFA, 0x08, 0x7D, 0x0B, 0x8B,
    0x04, 0x95, 0x10, 0x10, 0xF9, 0x01, 0x85, 0xC0, 0x75, 0x04, 0x33, 0xC0, 0x5D, 0xC3, 0x8B, 0x48,
    0x04, 0x3B, 0xC8, 0x56, 0x75, 0x1A, 0xC7, 0x40, 0x04, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x00, 0x00,
    0x00, 0x00, 0x00, 0xC7, 0x04, 0x95, 0x10, 0x10, 0xF9, 0x01, 0x00, 0x00, 0x00, 0x00, 0xEB, 0x2B,
    0x89, 0x0C, 0x95, 0x10, 0x10, 0xF9, 0x01, 0x8B, 0x08, 0x85, 0xC9, 0x74, 0x06, 0x8B, 0x70, 0x04,
    0x89, 0x71, 0x04, 0x8B, 0x48, 0x04, 0x85, 0xC9, 0x74, 0x04, 0x8B, 0x30, 0x89, 0x31, 0xC7, 0x40,
    0x04, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00, 0x85, 0xED, 0x75, 0x47, 0x8B,
    0x0C, 0x95, 0x30, 0x10, 0xF9, 0x01, 0x85, 0xC9, 0x75, 0x0F, 0x5E, 0x89, 0x40, 0x04, 0x89, 0x00,
    0x89, 0x04, 0x95, 0x30, 0x10, 0xF9, 0x01, 0x5D, 0xC3, 0x8B, 0x09, 0x89, 0x41, 0x04, 0x8B, 0x0C,
    0x95, 0x30, 0x10, 0xF9, 0x01, 0x8B, 0x09, 0x89, 0x08, 0x8B, 0x0C, 0x95, 0x30, 0x10, 0xF9, 0x01,
    0x89, 0x01, 0x8B, 0x0C, 0x95, 0x30, 0x10, 0xF9, 0x01, 0x5E, 0x89, 0x48, 0x04, 0x89, 0x04, 0x95,
    0x30, 0x10, 0xF9, 0x01, 0x5D, 0xC3, 0x8B, 0x34, 0x95, 0x30, 0x10, 0xF9, 0x01, 0x85, 0xF6, 0x57,
    0x74, 0x56, 0x8B, 0x3E, 0x8B, 0xCF, 0x85, 0xC9, 0x74, 0x15, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00,
    0x39, 0x69, 0x1C, 0x7E, 0x2F, 0x3B, 0xCE, 0x74, 0x06, 0x8B, 0x09, 0x85, 0xC9, 0x75, 0xF1, 0x89,
    0x38, 0x8B, 0x0C, 0x95, 0x30, 0x10, 0xF9, 0x01, 0x89, 0x48, 0x04, 0x8B, 0x0C, 0x95, 0x30, 0x10,
    0xF9, 0x01, 0x8B, 0x09, 0x5F, 0x89, 0x41, 0x04, 0x8B, 0x14, 0x95, 0x30, 0x10, 0xF9, 0x01, 0x5E,
    0x89, 0x02, 0x5D, 0xC3, 0x8B, 0x51, 0x04, 0x89, 0x50, 0x04, 0x89, 0x08, 0x8B, 0x51, 0x04, 0x5F,
    0x5E, 0x89, 0x02, 0x89, 0x41, 0x04, 0x5D, 0xC3, 0x5F, 0x5E, 0x89, 0x40, 0x04, 0x89, 0x00, 0x89,
    0x04, 0x95, 0x30, 0x10, 0xF9, 0x01, 0x5D, 0xC3,
];
const B_7A1BE0: [u8; 212] = [
    0x83, 0xFE, 0x08, 0x55, 0x8B, 0x6C, 0x24, 0x08, 0x0F, 0x8D, 0xC4, 0x00, 0x00, 0x00, 0x8B, 0x04,
    0xB5, 0x30, 0x10, 0xF9, 0x01, 0x53, 0x33, 0xDB, 0x57, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00,
    0x3B, 0xC3, 0x0F, 0x84, 0xA8, 0x00, 0x00, 0x00, 0x8B, 0x50, 0x04, 0x8B, 0x3C, 0xB5, 0x30, 0x10,
    0xF9, 0x01, 0x8B, 0xCA, 0x2B, 0xCF, 0xF7, 0xD9, 0x1B, 0xC9, 0x23, 0xCA, 0x3B, 0x68, 0x20, 0x0F,
    0x85, 0x84, 0x00, 0x00, 0x00, 0x3B, 0xF8, 0x75, 0x19, 0x3B, 0xD0, 0x75, 0x0E, 0x89, 0x58, 0x04,
    0x89, 0x18, 0x89, 0x1C, 0xB5, 0x30, 0x10, 0xF9, 0x01, 0xEB, 0x23, 0x89, 0x14, 0xB5, 0x30, 0x10,
    0xF9, 0x01, 0x8B, 0x10, 0x3B, 0xD3, 0x74, 0x06, 0x8B, 0x78, 0x04, 0x89, 0x7A, 0x04, 0x8B, 0x50,
    0x04, 0x3B, 0xD3, 0x74, 0x04, 0x8B, 0x38, 0x89, 0x3A, 0x89, 0x58, 0x04, 0x89, 0x18, 0x8B, 0x14,
    0xB5, 0x10, 0x10, 0xF9, 0x01, 0x3B, 0xD3, 0x75, 0x0E, 0x89, 0x40, 0x04, 0x89, 0x00, 0x89, 0x04,
    0xB5, 0x10, 0x10, 0xF9, 0x01, 0xEB, 0x23, 0x8B, 0x12, 0x89, 0x10, 0x8B, 0x14, 0xB5, 0x10, 0x10,
    0xF9, 0x01, 0x89, 0x50, 0x04, 0x8B, 0x14, 0xB5, 0x10, 0x10, 0xF9, 0x01, 0x8B, 0x12, 0x89, 0x42,
    0x04, 0x8B, 0x14, 0xB5, 0x10, 0x10, 0xF9, 0x01, 0x89, 0x02, 0x83, 0xCA, 0xFF, 0x89, 0x50, 0x0C,
    0x89, 0x58, 0x10, 0x89, 0x50, 0x20, 0x89, 0x58, 0x1C, 0x8B, 0xC1, 0xE9, 0x50, 0xFF, 0xFF, 0xFF,
    0x5F, 0x5B, 0x5D, 0xC3,
];
const B_7A5170: [u8; 209] = [
    0x80, 0x3D, 0xC8, 0x7A, 0x9E, 0x02, 0x00, 0x74, 0x0C, 0x83, 0x3D, 0xBC, 0x7A, 0x9E, 0x02, 0x00,
    0x75, 0x03, 0x33, 0xC0, 0xC3, 0x56, 0x68, 0xD8, 0x7A, 0x9E, 0x02, 0xFF, 0x15, 0xCC, 0x80, 0xDB,
    0x00, 0x8B, 0x35, 0xB8, 0x7A, 0x9E, 0x02, 0x85, 0xF6, 0x75, 0x0F, 0x68, 0xD8, 0x7A, 0x9E, 0x02,
    0xFF, 0x15, 0xD0, 0x80, 0xDB, 0x00, 0x33, 0xC0, 0x5E, 0xC3, 0x8B, 0x4E, 0x18, 0x3B, 0xCE, 0x8D,
    0x46, 0x18, 0x75, 0x19, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x46, 0x1C, 0x00, 0x00, 0x00,
    0x00, 0xC7, 0x05, 0xB8, 0x7A, 0x9E, 0x02, 0x00, 0x00, 0x00, 0x00, 0xEB, 0x2B, 0x89, 0x0D, 0xB8,
    0x7A, 0x9E, 0x02, 0x8B, 0x4E, 0x1C, 0x85, 0xC9, 0x74, 0x05, 0x8B, 0x10, 0x89, 0x51, 0x18, 0x8B,
    0x08, 0x85, 0xC9, 0x74, 0x06, 0x8B, 0x56, 0x1C, 0x89, 0x51, 0x1C, 0xC7, 0x00, 0x00, 0x00, 0x00,
    0x00, 0xC7, 0x46, 0x1C, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x0D, 0xB4, 0x7A, 0x9E, 0x02, 0x85, 0xC9,
    0x75, 0x07, 0x89, 0x30, 0x89, 0x76, 0x1C, 0xEB, 0x23, 0x8B, 0x49, 0x1C, 0x89, 0x71, 0x18, 0x8B,
    0x15, 0xB4, 0x7A, 0x9E, 0x02, 0x8B, 0x4A, 0x1C, 0x89, 0x4E, 0x1C, 0x8B, 0x15, 0xB4, 0x7A, 0x9E,
    0x02, 0x89, 0x72, 0x1C, 0x8B, 0x0D, 0xB4, 0x7A, 0x9E, 0x02, 0x89, 0x08, 0x68, 0xD8, 0x7A, 0x9E,
    0x02, 0x89, 0x35, 0xB4, 0x7A, 0x9E, 0x02, 0xFF, 0x15, 0xD0, 0x80, 0xDB, 0x00, 0x8B, 0xC6, 0x5E,
    0xC3,
];

static CNT: [AtomicU32; 31] = [const { AtomicU32::new(0) }; 31];
const COUNT: usize = 31;

static PORTS: [Port; 31] = [
    Port { name: "math_vec3_equal_ecx_edx:", addr: 0x005e6b20, body: &B_5E6B20, thunk: t_5e6b20 },
    Port { name: "pushback_hood_entry_find_by_handle_ecx_esi:", addr: 0x005feac0, body: &B_5FEAC0, thunk: t_5feac0 },
    Port { name: "taxi_rival_score_max_update_edi_esi:", addr: 0x0062cb50, body: &B_62CB50, thunk: t_62cb50 },
    Port { name: "mission_record_flag8_bit1_by_name_stack:", addr: 0x006a6e50, body: &B_6A6E50, thunk: t_6a6e50 },
    Port { name: "mission_kind_index_by_name_edi:", addr: 0x006a7c90, body: &B_6A7C90, thunk: t_6a7c90 },
    Port { name: "stats_name_to_id_edi:", addr: 0x006b2be0, body: &B_6B2BE0, thunk: t_6b2be0 },
    Port { name: "unlockable_find_by_name_eax:", addr: 0x006bc860, body: &B_6BC860, thunk: t_6bc860 },
    Port { name: "unlockable_field_b0_by_key_ecx", addr: 0x006bce50, body: &B_6BCE50, thunk: t_6bce50 },
    Port { name: "unlockable_field_b4_by_key_ecx", addr: 0x006bce90, body: &B_6BCE90, thunk: t_6bce90 },
    Port { name: "cutscene_start_nav_set_ecx_edx:", addr: 0x006c70d0, body: &B_6C70D0, thunk: t_6c70d0 },
    Port { name: "cutscene_action_index_by_name_stack", addr: 0x006ccfa0, body: &B_6CCFA0, thunk: t_6ccfa0 },
    Port { name: "cs_camera_list_find_by_name_esi", addr: 0x006cefb0, body: &B_6CEFB0, thunk: t_6cefb0 },
    Port { name: "anim_group_index_by_name_edi:", addr: 0x006e9f40, body: &B_6E9F40, thunk: t_6e9f40 },
    Port { name: "physics_body_ptr_by_index_eax:", addr: 0x00705420, body: &B_705420, thunk: t_705420 },
    Port { name: "vec4_list_push_eax_edx:", addr: 0x007064c0, body: &B_7064C0, thunk: t_7064c0 },
    Port { name: "hk_vec4_mul_in_place_ecx_stack", addr: 0x00729d70, body: &B_729D70, thunk: t_729d70 },
    Port { name: "obj_phys_pos_get_ecx_stack", addr: 0x00735dd0, body: &B_735DD0, thunk: t_735dd0 },
    Port { name: "obj_phys_pos_set_ecx_stack", addr: 0x00735e70, body: &B_735E70, thunk: t_735e70 },
    Port { name: "player_saved_weapon_clear_and_flags", addr: 0x00782e60, body: &B_782E60, thunk: t_782e60 },
    Port { name: "contact_index_by_name_eax:", addr: 0x00786fb0, body: &B_786FB0, thunk: t_786fb0 },
    Port { name: "cellphone_contact_find_by_name_eax:", addr: 0x00788410, body: &B_788410, thunk: t_788410 },
    Port { name: "hud_flags_140c8a3_set_from_1f8b0cc:", addr: 0x007a4330, body: &B_7A4330, thunk: t_7a4330 },
    Port { name: "minimap_icon_index_by_name_edi:", addr: 0x007a4b30, body: &B_7A4B30, thunk: t_7a4b30 },
    Port { name: "food_store_flag_a_get_by_name_edi", addr: 0x007ad970, body: &B_7AD970, thunk: t_7ad970 },
    Port { name: "food_store_flag_b_get_by_name_edi", addr: 0x007ad9b0, body: &B_7AD9B0, thunk: t_7ad9b0 },
    Port { name: "food_store_flag_b_set_by_name_edi:", addr: 0x007ada20, body: &B_7ADA20, thunk: t_7ada20 },
    Port { name: "customization_item_find_by_name_eax:", addr: 0x007ba860, body: &B_7BA860, thunk: t_7ba860 },
    Port { name: "pcr_anim_index_by_name_edi:", addr: 0x007d0e60, body: &B_7D0E60, thunk: t_7d0e60 },
    Port { name: "hud_msg_node_alloc_to_active_edx:", addr: 0x007a0e40, body: &B_7A0E40, thunk: t_7a0e40 },
    Port { name: "hud_msg_list_1f91030_release_by_field_20_esi:", addr: 0x007a1be0, body: &B_7A1BE0, thunk: t_7a1be0 },
    Port { name: "pool_objective_icon_hookups_alloc:", addr: 0x007a5170, body: &B_7A5170, thunk: t_7a5170 },
];

/// Install this module's replacements (called from hooks::install_all).
pub fn install() {
    let mut ok = 0;
    for p in PORTS.iter() {
        if replace_pinned(p.name, p.addr, p.body, p.thunk as usize) {
            ok += 1;
        }
    }
    log(&format!("port_r2: replaced {ok}/{COUNT} with Rust"));
}

/// Per-function call counts for the periodic log.
pub fn summary() -> String {
    let parts: Vec<String> = PORTS
        .iter()
        .zip(CNT.iter())
        .filter_map(|(p, c)| {
            let n = c.load(Ordering::Relaxed);
            (n > 0).then(|| format!("{} {n}", p.name))
        })
        .collect();
    if parts.is_empty() {
        return String::new();
    }
    format!("port_r2: {}", parts.join(", "))
}
