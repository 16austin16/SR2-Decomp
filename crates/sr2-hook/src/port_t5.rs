//! Round 13 port module t5: class methods and game helpers (streaming, render, progression, scripts), each
//! pinned to its whole original body. The shared judge (sr2-judge) is the acceptance test.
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

const NO_FREE_FLAG: usize = 0x0252_7BF7; // byte: 1 = the CRT free is skipped
const IMP_ENTER: usize = 0x00DB_80CC; // import slot: lock
const IMP_LEAVE: usize = 0x00DB_80D0; // import slot: unlock
const LOCK_ARG: u32 = 0x0347_ADE4;
const FREE: usize = 0x00CD_E870; // EAX = pointer; clobbers ECX / EDX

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

    /// Call a game function taking its argument on ST0 (popped by the callee, `_ftol2`-style).
    #[inline(always)]
    unsafe fn callf_pop(&mut self, f: usize, arg: f64, args: &[u32]) -> u32 {
        let b = arg.to_bits();
        self.st0 = [b as u32, (b >> 32) as u32];
        unsafe { call_regs_st(f, self, args, 3) };
        self.eax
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
        if fl == 3 {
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
                "pop dword ptr [edi + 20]",
                "mov esp, fs:[0x14]",
                "pop dword ptr fs:[0x14]",
                "add esp, 4",
                "pop ebp", "pop edi", "pop esi", "pop ebx",
                inout("eax") block.as_ptr() => _, lateout("ecx") _, lateout("edx") _,
                clobber_abi("C"),
            );
        } else if fl == 2 {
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

/// The CRT `delete` tail with the registers the original has at each call: AL / CL = the flag byte
/// (`reg` = 0 for EAX, 1 for ECX), then the lock, `free(ptr in EAX)`, the unlock.
unsafe fn free_tail(s: &mut St, ptr: u32, reg: u8) {
    unsafe {
        let flag = rb(NO_FREE_FLAG);
        if reg == 0 {
            s.eax = (s.eax & !0xFF) | flag as u32;
        } else {
            s.ecx = (s.ecx & !0xFF) | flag as u32;
        }
        if flag == 1 {
            return;
        }
        s.calli(rd(IMP_ENTER), &[LOCK_ARG]);
        s.eax = ptr;
        s.call(FREE, &[]);
        s.calli(rd(IMP_LEAVE), &[LOCK_ARG]);
    }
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


#[inline(always)]
fn o(p: u32, k: u32) -> usize {
    p.wrapping_add(k) as usize
}

#[inline(always)]
fn qn(bits: u32) -> u32 {
    // `fld dword` quiets a signalling NaN
    if (bits & 0x7F80_0000) == 0x7F80_0000 && (bits & 0x007F_FFFF) != 0 {
        bits | 0x0040_0000
    } else {
        bits
    }
}

#[inline(always)]
fn out_acd(s: &St, r: &mut Pushad) {
    r.eax = s.eax;
    r.ecx = s.ecx;
    r.edx = s.edx;
}

/// Set XMM `i` as `movss xmm, mem` leaves it (the saved copy the thunk restores).
#[inline(always)]
unsafe fn set_xmm(r: &mut Pushad, i: usize, lane0: u32) {
    unsafe {
        let p = (r as *mut Pushad as *mut u8).sub(128 - 16 * i) as *mut u32;
        std::ptr::write_volatile(p, lane0);
        std::ptr::write_volatile(p.add(1), 0);
        std::ptr::write_volatile(p.add(2), 0);
        std::ptr::write_volatile(p.add(3), 0);
    }
}

/// The `fcompi` select used by the min / max helpers: loaded `l1` then `l2`; `fcompi st(1)` compares
/// ST0 (= l2) against l1 and `jbe` is taken when l2 <= l1 or unordered.
#[inline(always)]
fn le_or_nan(l2: u32, l1: u32) -> bool {
    let (a, b) = (f32::from_bits(qn(l2)), f32::from_bits(qn(l1)));
    !(a > b)
}

/// The words above a callee's arguments: saved registers, the return address and the real stack.
unsafe fn bw(a: *const u32, saved: &[u32]) -> [u32; 16] {
    unsafe {
        let mut w = [0u32; 16];
        let mut n = 0;
        for &x in saved {
            w[n] = x;
            n += 1;
        }
        w[n] = rd(a as usize - 4);
        n += 1;
        let mut j = 0;
        while n < 16 {
            w[n] = rd(a as usize + 4 * j);
            n += 1;
            j += 1;
        }
        w
    }
}

#[inline(always)]
fn mkw(top: &[u32], below: &[u32]) -> ([u32; 16], usize) {
    let mut w = [0u32; 16];
    let mut n = 0;
    for &x in top.iter().chain(below.iter()) {
        if n < 16 {
            w[n] = x;
            n += 1;
        }
    }
    (w, n)
}

/// Direct call whose callee sees the original's stack words above its arguments.
#[inline(always)]
unsafe fn cv(s: &mut St, f: usize, top: &[u32], below: &[u32]) {
    unsafe {
        let (w, n) = mkw(top, below);
        s.call(f, &w[..n]);
    }
}

/// The caller's first four stack words (what a tail-jumped callee sees).
#[inline(always)]
unsafe fn tail4(a: *const u32) -> [u32; 4] {
    unsafe { [arg(a, 0), arg(a, 1), arg(a, 2), arg(a, 3)] }
}


#[allow(unused_macros)]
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


/// `im` for a framed thunk: the return address sits just below the arguments.
#[inline(always)]
unsafe fn imf(a: *const u32, top: &[u32]) -> [u32; 16] {
    unsafe {
        let mut o = [0u32; 16];
        let mut n = 0;
        for &v in top.iter().take(16) {
            o[n] = v;
            n += 1;
        }
        if n < 16 {
            o[n] = rd(a as usize - 4);
            n += 1;
        }
        let mut k = 0;
        while n < 16 {
            o[n] = rd(a as usize + 4 * k);
            n += 1;
            k += 1;
        }
        o
    }
}



#[inline(always)]
fn is_denorm(v: u32) -> bool {
    (v & 0x7F80_0000) == 0 && (v & 0x007F_FFFF) != 0
}

/// Status word condition bits of `fcom`: ST0 = `a` against `b` (C3 C2 C0 = 0x4500 unordered).
#[inline(always)]
fn fcom_cc(a: f64, b: f64) -> u32 {
    if a.is_nan() || b.is_nan() {
        0x4500
    } else if a < b {
        0x0100
    } else if a == b {
        0x4000
    } else {
        0
    }
}

macro_rules! portf {
    ($idx:expr, $t:ident, $e:ident, $inner:ident, $ret:literal, $fr:literal) => {
        extern "C" fn $e(r: &mut Pushad, a: *const u32) {
            count($idx);
            unsafe { $inner(r, a) }
        }
        thunk_f!($t, $e, $ret, $fr);
    };
}

#[inline(always)]
fn set_b(v: u32, b: u32) -> u32 {
    (v & !0xFF) | (b & 0xFF)
}

// 0x545500 crib_entry_find_by_field_64_eax_edi: EAX = crib manager, EDI = key
unsafe fn i_545500(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut edx = rd(o(r.eax, 0x190));
        let ecx = rd(o(edx, 4));
        r.ecx = ecx;
        let mut eax = 0u32;
        if (ecx as i32) <= 0 {
            r.eax = 0;
            r.edx = edx;
            return;
        }
        let esi = rd(edx as usize);
        edx = esi.wrapping_add(0x64);
        loop {
            if rd(edx as usize) == r.edi {
                r.eax = eax.wrapping_mul(0x70).wrapping_add(esi);
                r.edx = edx;
                return;
            }
            eax = eax.wrapping_add(1);
            edx = edx.wrapping_add(0x70);
            if (eax as i32) >= (ecx as i32) {
                break;
            }
        }
        r.eax = 0;
        r.edx = edx;
    }
}
port!(IDX_545500, t_545500, e_545500, i_545500, "ret");

// 0x683BC0 object_watch_node_move_to_list_eax
unsafe fn i_683bc0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        const H: usize = 0x0140_C85C;
        const G: usize = 0x0140_C8A4;
        let eax = r.eax;
        let mut ecx;
        let mut skip = false;
        if rd(H) == eax {
            ecx = rd(eax as usize);
            if ecx == eax {
                wd(H, 0);
                skip = true;
            } else {
                wd(H, ecx);
            }
        }
        if !skip {
            ecx = rd(o(eax, 4));
            if ecx != 0 {
                let esi = rd(eax as usize);
                wd(ecx as usize, esi);
            }
            ecx = rd(eax as usize);
            if ecx != 0 {
                let esi = rd(o(eax, 4));
                wd(o(ecx, 4), esi);
            }
        }
        ecx = rd(G);
        wd(o(eax, 4), 0);
        wd(eax as usize, 0);
        r.edx = 0;
        if ecx == 0 {
            wd(eax as usize, eax);
            wd(o(eax, 4), eax);
            wd(G, eax);
            r.ecx = ecx;
            return;
        }
        let mut e = rd(o(ecx, 4));
        wd(o(eax, 4), e);
        wd(eax as usize, ecx);
        e = rd(o(ecx, 4));
        wd(e as usize, eax);
        wd(o(ecx, 4), eax);
        r.ecx = ecx;
        r.edx = e;
    }
}
port!(IDX_683BC0, t_683bc0, e_683bc0, i_683bc0, "ret");

// 0x683D20 object_watch_list_find_by_id_dx
unsafe fn i_683d20(r: &mut Pushad, _a: *const u32) {
    unsafe {
        if (r.edx & 0xFFFF) == 0 {
            r.eax = 0;
            return;
        }
        let ecx = rd(0x0140_C85C);
        r.ecx = ecx;
        let mut eax = ecx;
        if ecx == 0 {
            r.eax = 0;
            return;
        }
        loop {
            if (rw(o(eax, 0x10)) as u32) == (r.edx & 0xFFFF) {
                r.eax = eax;
                return;
            }
            eax = rd(eax as usize);
            if eax == ecx || eax == 0 {
                r.eax = 0;
                return;
            }
        }
    }
}
port!(IDX_683D20, t_683d20, e_683d20, i_683d20, "ret");

// 0x7C58D0 pcu_item_index_from_ptr_eax
unsafe fn i_7c58d0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let eax = r.eax;
        if eax == 0 || eax < 0x02A0_A7F0 {
            r.eax = (eax & !0xFFFF) | 0xFFFF;
            return;
        }
        let n = rd(0x0252_88FC);
        let ecx = n.wrapping_add(n.wrapping_mul(2)).wrapping_sub(3);
        let edx = ecx.wrapping_mul(8).wrapping_add(0x02A0_A7F0);
        if eax > edx {
            r.ecx = ecx;
            r.edx = edx;
            r.eax = (eax & !0xFFFF) | 0xFFFF;
            return;
        }
        let d = eax.wrapping_sub(0x02A0_A7F0);
        r.ecx = d;
        let prod = (d as i32 as i64) * (0x2AAA_AAABi64);
        let hi = ((prod >> 32) as i32) >> 2;
        r.edx = hi as u32;
        r.eax = ((hi as u32) >> 31).wrapping_add(hi as u32);
    }
}
port!(IDX_7C58D0, t_7c58d0, e_7c58d0, i_7c58d0, "ret");

// 0x9887B0 inventory_find_slot_with_item_eax_esi
unsafe fn i_9887b0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let edx = rd(o(r.eax, 0xCF4));
        let mut eax = edx;
        let mut ecx = 0u32;
        r.edx = edx;
        if eax == 0 {
            r.eax = 0;
            r.ecx = 0;
            return;
        }
        loop {
            let edi = ecx;
            ecx = ecx.wrapping_add(1);
            if (edi as i32) >= 4 {
                break;
            }
            if rd(o(eax, 8)) == r.esi {
                r.eax = eax;
                r.ecx = ecx;
                return;
            }
            eax = rd(eax as usize);
            if eax == edx || eax == 0 {
                break;
            }
        }
        r.eax = 0;
        r.ecx = ecx;
    }
}
port!(IDX_9887B0, t_9887b0, e_9887b0, i_9887b0, "ret");

// 0x9E35D0 player_vehicle_reset_2529771_set_timer_e9a6b0
unsafe fn i_9e35d0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let old = rd(0x00E9_A6B0);
        wb(0x0252_9771, 0);
        wd(0x0252_978C, 0);
        r.eax = 0;
        if (old as i32) < 0 {
            return;
        }
        let mut eax = rd(0x00E8_43AC).wrapping_add(0x3E8);
        wd(0x00E9_A6B0, eax);
        if (eax as i32) > 0x6B49_D200 {
            eax = eax.wrapping_sub(0x6B49_D200);
            wd(0x00E9_A6B0, eax);
        }
        r.eax = eax;
    }
}
port!(IDX_9E35D0, t_9e35d0, e_9e35d0, i_9e35d0, "ret");

// 0x9E9AA0 pcu_slot_range_contains_esi_edx
unsafe fn i_9e9aa0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        if r.edx == 0 {
            r.eax = set_b(r.eax, 0);
            return;
        }
        let al = rb(o(r.edx, 0x16));
        let cl = (al != 0xFF) as u32;
        r.ecx = set_b(r.ecx, cl);
        if cl == 0 {
            r.eax = set_b(r.eax, 0);
            return;
        }
        let e = al as i8 as i32;
        r.eax = e as u32;
        if (r.esi as i32) < e {
            r.eax = 0;
            return;
        }
        let ecx = rb(o(r.edx, 0x17)) as i8 as i32;
        r.ecx = ecx as u32;
        r.eax = if (r.esi as i32) > ecx { 0 } else { 1 };
    }
}
port!(IDX_9E9AA0, t_9e9aa0, e_9e9aa0, i_9e9aa0, "ret");

// 0x9F2B90 store_chain_find_by_key_ecx
unsafe fn i_9f2b90(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let edx = rd(0x021F_2A9C);
        r.edx = edx;
        r.eax = 0;
        if (edx as i32) <= 0 {
            return;
        }
        let edi = rd(0x021F_2AA0);
        let esi = rd(r.ecx as usize);
        let mut ecx = edi;
        let mut eax = 0u32;
        loop {
            if esi == rd(ecx as usize) {
                let e = eax.wrapping_add(eax.wrapping_mul(4));
                r.ecx = ecx;
                r.edx = e;
                r.eax = edi.wrapping_add(e.wrapping_mul(8));
                return;
            }
            eax = eax.wrapping_add(1);
            ecx = ecx.wrapping_add(0x28);
            if (eax as i32) >= (edx as i32) {
                break;
            }
        }
        r.ecx = ecx;
        r.eax = 0;
    }
}
port!(IDX_9F2B90, t_9f2b90, e_9f2b90, i_9f2b90, "ret");

// 0x970C30 cash_times_100_clamp_store: ECX = value, EAX = destination
unsafe fn i_970c30(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let ecx = r.ecx;
        if (ecx as i32) > 0x0131_2D00 {
            wd(r.eax as usize, 0x7735_9400);
            return;
        }
        if (ecx as i32) < 0xFECE_D300u32 as i32 {
            wd(r.eax as usize, 0x88CA_6C00);
            return;
        }
        let e = ecx.wrapping_mul(0x64);
        r.ecx = e;
        if (e as i32) > 0x7735_9400 {
            wd(r.eax as usize, 0x7735_9400);
            return;
        }
        if (e as i32) >= 0x88CA_6C00u32 as i32 {
            wd(r.eax as usize, e);
        } else {
            wd(r.eax as usize, 0x88CA_6C00);
        }
    }
}
port!(IDX_970C30, t_970c30, e_970c30, i_970c30, "ret");

// 0xA7A340 streaming_chunk_entry_find_by_id_esi
unsafe fn i_a7a340(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let edx = rd(0x0222_5A24);
        let mut ecx = rd(0x0222_3DEC);
        r.edx = edx;
        let mut eax = 0u32;
        if (edx as i32) <= 0 {
            r.eax = 0;
            r.ecx = ecx;
            return;
        }
        loop {
            if (rw(ecx as usize) as u32) == r.esi {
                let e = rd(o(ecx, 0x10));
                let c = rd(o(ecx, 0xC));
                r.ecx = c;
                r.eax = c.wrapping_add(e.wrapping_add(e.wrapping_mul(2)).wrapping_mul(4));
                return;
            }
            eax = eax.wrapping_add(1);
            ecx = ecx.wrapping_add(0x20);
            if (eax as i32) >= (edx as i32) {
                break;
            }
        }
        r.eax = 0;
        r.ecx = ecx;
    }
}
port!(IDX_A7A340, t_a7a340, e_a7a340, i_a7a340, "ret");

// 0xBD5670 gfx_ring_read_24: EAX = ring, EDX = destination
unsafe fn i_bd5670(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut ecx = rd(o(r.eax, 0x14));
        let edx = r.edx;
        for k in 0..5u32 {
            let v = rd(o(ecx, 4 * k));
            wd(o(edx, 4 * k), v);
        }
        ecx = rd(o(ecx, 0x14));
        wd(o(edx, 0x14), ecx);
        let p = o(r.eax, 0x14);
        wd(p, rd(p).wrapping_add(0x18));
        r.ecx = ecx;
    }
}
port!(IDX_BD5670, t_bd5670, e_bd5670, i_bd5670, "ret");

// 0xBD56A0 gfx_cmd_read_u32_c: EAX = ring, stack = destination
unsafe fn i_bd56a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ecx = rd(o(r.eax, 0x14));
        let edx = rd(ecx as usize);
        let dst = arg(a, 0);
        wd(dst as usize, edx);
        let p = o(r.eax, 0x14);
        wd(p, rd(p).wrapping_add(4));
        r.ecx = dst;
        r.edx = edx;
    }
}
port!(IDX_BD56A0, t_bd56a0, e_bd56a0, i_bd56a0, "ret 4");

// 0xC15CF0 font_lookup: EAX = glyph id / index
unsafe fn i_c15cf0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut eax = r.eax;
        if (eax as i32) < -1 {
            eax = eax.wrapping_add(0x7FFF_FFFF);
            if (eax as i32) <= -1 || (eax as i32) >= (rd(0x0252_A5CC) as i32) {
                eax = 0xFFFF_FFFF;
            } else {
                eax = rd(eax.wrapping_mul(8).wrapping_add(0x0234_F23C) as usize);
                if (eax as i32) < -1 {
                    r.eax = 0;
                    return;
                }
            }
        }
        if (eax as i32) >= (rd(0x0252_A5C0) as i32) {
            r.eax = 0;
            return;
        }
        if (eax as i32) >= 0 {
            r.eax = rd(eax.wrapping_mul(4).wrapping_add(0x0234_F268) as usize);
        } else {
            r.eax = rd(0x0252_A5C8);
        }
    }
}
port!(IDX_C15CF0, t_c15cf0, e_c15cf0, i_c15cf0, "ret");

// 0xD0A050 gfx_clip_rect_to_viewport: stack = (&x, &y, &w, &h)
unsafe fn i_d0a050(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (_, blk) = tls_slot0();
        let vp = if rb(o(blk, 0x5C)) == 0 && rd(o(blk, 0x60)) == 0x00EC_26A0 { 0x00EC_2610 } else { rd(o(blk, 0x60)) };
        let ecx = rd(o(vp, 8));
        let mut esi = rd(o(vp, 0x18));
        let edx = rd(o(vp, 0x10));
        let mut edi = rd(o(vp, 0x1C));
        let (p0, p1, p2, p3) = (arg(a, 0), arg(a, 1), arg(a, 2), arg(a, 3));
        let eax = rd(p0 as usize);
        esi = esi.wrapping_add(ecx);
        edi = edi.wrapping_add(edx);
        r.ecx = ecx;
        r.edx = edx;
        if (eax as i32) > (esi as i32) {
            r.eax = 0;
            return;
        }
        let ebp = rd(p2 as usize).wrapping_add(eax);
        if (ebp as i32) < 0 {
            r.eax = 0;
            return;
        }
        let eax = rd(p1 as usize);
        if (eax as i32) > (edi as i32) {
            r.eax = 0;
            return;
        }
        let ebp = rd(p3 as usize).wrapping_add(eax);
        if (ebp as i32) < 0 {
            r.eax = 0;
            return;
        }
        let eax = rd(p0 as usize).wrapping_add(ecx);
        wd(p0 as usize, eax);
        wd(p1 as usize, rd(p1 as usize).wrapping_add(edx));
        let eax = rd(p0 as usize);
        if (eax as i32) < (ecx as i32) {
            wd(p2 as usize, rd(p2 as usize).wrapping_add(eax.wrapping_sub(ecx)));
            wd(p0 as usize, ecx);
        }
        let eax = rd(p1 as usize);
        if (eax as i32) < (edx as i32) {
            wd(p3 as usize, rd(p3 as usize).wrapping_add(eax.wrapping_sub(edx)));
            wd(p1 as usize, edx);
        }
        let mut edx = rd(p2 as usize);
        let eax = rd(p0 as usize);
        let ecx = rd(p1 as usize).wrapping_add(rd(p3 as usize));
        let eax = eax.wrapping_add(edx);
        if (eax as i32) > (esi as i32) {
            edx = edx.wrapping_sub(eax).wrapping_add(esi).wrapping_add(1);
            wd(p2 as usize, edx);
        }
        if (ecx as i32) > (edi as i32) {
            let e = edi.wrapping_sub(ecx).wrapping_add(1);
            wd(p3 as usize, rd(p3 as usize).wrapping_add(e));
        }
        r.eax = 1;
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(IDX_D0A050, t_d0a050, e_d0a050, i_d0a050, "ret");

// 0xD58FF0 physics_body_wake: ESI = body
unsafe fn i_d58ff0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let edi = rd(o(r.esi, 0xB8));
        let mut final_ecx = r.ecx;
        if edi != 0 {
            let al = (rb(o(edi, 0x26)) >> 2) & 3;
            final_ecx = (r.ecx & 0x00FF_FFFF) | ((al as u32) << 24);
            r.eax = set_b(r.eax, al as u32);
            if al != 0 {
                r.ecx = final_ecx;
                return;
            }
        }
        r.ecx = 0;
        if rb(o(r.esi, 0xD8)) == 7 {
            r.ecx = final_ecx;
            return;
        }
        let eax = rd(o(r.esi, 8));
        r.eax = eax;
        if eax == 0 {
            r.ecx = final_ecx;
            return;
        }
        wb(o(r.esi, 0xDA), 0);
        wb(o(r.esi, 0xDB), 0);
        wb(o(r.esi, 0xDC), 0);
        wb(o(r.esi, 0xDD), 0);
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, final_ecx]);
        s.eax = eax;
        s.ecx = 0;
        s.edi = edi;
        cv(&mut s, 0x00D8_6FF0, &[], &below);
        let eax = rd(o(r.esi, 8));
        let ecx = rb(o(eax, 0x2C6)) as u32;
        let edi2 = rb(o(eax, 0x2C7)) as u32;
        let ecx5 = rb(o(eax, 0x2C5)) as u32;
        s.eax = o(r.esi, 0xD0) as u32;
        s.ecx = ecx5;
        s.edi = edi2;
        let below2 = bw(a, &[r.edi, final_ecx]);
        cv(&mut s, 0x00BA_FA60, &[ecx], &below2);
        r.eax = s.eax;
        r.ecx = final_ecx;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.ebp = s.ebp;
    }
}
port!(IDX_D58FF0, t_d58ff0, e_d58ff0, i_d58ff0, "ret");

// 0xD1DEB0 gfx_2d_bind_material: stack = material
unsafe fn i_d1deb0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (_, blk) = tls_slot0();
        let vp = if rb(o(blk, 0x5C)) == 0 && rd(o(blk, 0x60)) == 0x00EC_26A0 { 0x00EC_2610 } else { rd(o(blk, 0x60)) };
        let edi = rd(o(vp, 0x38));
        let mut s = St::of(r);
        let below = bw(a, &[edi, r.esi]);
        s.eax = vp;
        s.esi = 0;
        s.edi = edi;
        cv(&mut s, 0x004D_0D70, &[], &below);
        let ecx = arg(a, 0);
        let mut eax = rd(o(ecx, 4)) & 0xF00;
        eax = if eax != 0 { 0xFFFF_FFFF } else { 0 };
        eax &= 2;
        if (edi as i32) < 0 {
            eax = eax.wrapping_add(1);
        }
        let mut esi = eax.wrapping_mul(8).wrapping_sub(eax);
        let ecx = rd(esi.wrapping_mul(4).wrapping_add(0x00E8_4AFC) as usize);
        esi = esi.wrapping_mul(4).wrapping_add(0x00E8_4AE8);
        s.ecx = ecx;
        if ecx != rd(0x0252_A30C) {
            let edx = rd(0x033D_62F8);
            wd(edx as usize, 5);
            wd(o(edx, 4), ecx);
            wd(0x033D_62F8, rd(0x033D_62F8).wrapping_add(8));
            wd(0x0252_A30C, ecx);
            s.edx = edx;
        }
        s.eax = eax;
        s.esi = esi;
        cv(&mut s, 0x00D1_9070, &[], &below);
        let esi = s.esi;
        let v = rd(o(esi, 0x18));
        wd(0x022F_6430, v);
        r.eax = v;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.ebp = s.ebp;
    }
}
port!(IDX_D1DEB0, t_d1deb0, e_d1deb0, i_d1deb0, "ret");

// 0xA53060 human_script_callback_set: EAX = slot index pointer, ECX = callback array, stack = name
unsafe fn i_a53060(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebx = arg(a, 0);
        let esi = r.eax;
        let edi = r.ecx;
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        s.esi = esi;
        s.edi = edi;
        s.ebx = ebx;
        cv(&mut s, 0x009E_0220, &[esi], &below);
        let ebp = s.eax;
        s.ebp = ebp;
        let eax = rd(0x0252_8C14);
        s.eax = eax;
        if eax != 0 {
            let skip = rb(0x0252_8B56) != 0 && rb(0x0252_8B2B) == 0;
            if !skip && rb(o(eax, 0x3F8)) != 0 {
                let e = rd(esi as usize);
                let v = rd(edi.wrapping_add(e.wrapping_mul(4)) as usize);
                s.eax = v;
                if v != 0xFFFF_FFFF {
                    cv(&mut s, 0x00A2_6420, &[], &below);
                }
            }
        }
        let ecx = rd(esi as usize);
        s.ecx = ecx;
        wd(edi.wrapping_add(ecx.wrapping_mul(4)) as usize, 0xFFFF_FFFF);
        if ebx != 0 && rb(ebx as usize) != 0 {
            cv(&mut s, 0x00A2_6480, &[ebx, ebp], &below);
            let edx = rd(esi as usize);
            s.edx = edx;
            wd(edi.wrapping_add(edx.wrapping_mul(4)) as usize, s.eax);
        }
        let es = rd(esi as usize);
        let ne = rd(edi.wrapping_add(es.wrapping_mul(4)) as usize) != 0xFFFF_FFFF;
        s.eax = set_b(s.eax, ne as u32);
        let edi2 = edi.wrapping_add(0x58);
        s.ecx = 0;
        s.esi = es;
        s.edi = edi2;
        let ea = s.eax;
        cv(&mut s, 0x00A5_5160, &[edi2, es, ea], &below);
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
port!(IDX_A53060, t_a53060, e_a53060, i_a53060, "ret 4");

// 0xA533A0 mover_script_callback_set: EAX = slot index pointer, ECX = callback array, stack = name
// (a table of seven dwords lives in the frame; framed thunk)
unsafe fn i_a533a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let base = r.esp as usize;
        let ebx = arg(a, 0);
        let t = base + 0x14;
        for (i, v) in [0xBu32, 0x11, 9, 0x1B, 0x12, 3, 3].iter().enumerate() {
            wd(t + 4 * i, *v);
        }
        wd(base + 0xC, r.ebx);
        wd(base + 8, r.ebp);
        wd(base + 4, r.esi);
        wd(base, r.edi);
        let edi = r.eax;
        let esi = r.ecx;
        let idx4 = rd(edi as usize).wrapping_mul(4);
        let ecx = rd(0x0252_8C14);
        let ebp = rd(t.wrapping_add(idx4 as usize));
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        s.ebx = ebx;
        s.ebp = ebp;
        s.esi = esi;
        s.edi = edi;
        s.eax = idx4;
        s.ecx = ecx;
        if ecx != 0 {
            let skip = rb(0x0252_8B56) != 0 && rb(0x0252_8B2B) == 0;
            if !skip && rb(o(ecx, 0x3F8)) != 0 {
                let v = rd(idx4.wrapping_add(esi) as usize);
                s.eax = v;
                if v != 0xFFFF_FFFF {
                    cv(&mut s, 0x00A2_6420, &[], &below);
                }
            }
        }
        let e = rd(edi as usize);
        s.eax = e;
        wd(esi.wrapping_add(e.wrapping_mul(4)) as usize, 0xFFFF_FFFF);
        if ebx != 0 && rb(ebx as usize) != 0 {
            cv(&mut s, 0x00A2_6480, &[ebx, ebp], &below);
            let c = rd(edi as usize);
            s.ecx = c;
            wd(esi.wrapping_add(c.wrapping_mul(4)) as usize, s.eax);
        }
        let ed = rd(edi as usize);
        let ne = rd(esi.wrapping_add(ed.wrapping_mul(4)) as usize) != 0xFFFF_FFFF;
        s.ecx = 2;
        let edx = set_b(s.edx, ne as u32);
        s.edx = edx;
        let esi2 = esi.wrapping_add(0x1C);
        s.esi = esi2;
        s.edi = ed;
        cv(&mut s, 0x00A5_5160, &[esi2, ed, edx], &below);
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
portf!(IDX_A533A0, t_a533a0, e_a533a0, i_a533a0, "ret 4", 48);

const PCU_TBL: [u8; 44] = [
    0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 1,
    0, 0,
];

/// pcu_remove_clothing_impl (`strict` false) / pcu_remove_clothing_not_undergarments_impl (`strict` true):
/// stack = player.
unsafe fn pcu_remove(r: &mut Pushad, a: *const u32, strict: bool) {
    unsafe {
        let ebx = arg(a, 0);
        let flag = rd(0x0217_03D4) == ebx;
        if ebx == 0 {
            return;
        }
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, r.esi, r.ebx]);
        s.ebx = ebx;
        let player_blk = rd(o(ebx, 0x13B0));
        let idx = rd(o(player_blk, 0x10));
        let mut ecx = if strict { r.ecx } else { idx };
        let mut edx = r.edx;
        let mut eax = player_blk;
        let count = rd(idx.wrapping_mul(4).wrapping_add(0x01FA_C828) as usize);
        let mut esi = 0u32;
        if (count as i32) > 0 {
            let mut edi = idx.wrapping_mul(0x1720).wrapping_add(0x01FA_C868);
            if strict {
                ecx = idx;
            }
            loop {
                let rec = rd(edi as usize);
                edx = rec;
                let cl = rb(o(rec, 0x15));
                if strict {
                    ecx = (rec & !0xFF) | cl as u32;
                }
                eax = cl as i8 as i32 as u32;
                let remove = if eax <= 0x2B {
                    let t = PCU_TBL[eax as usize];
                    edx = t as u32;
                    t != 0
                } else if (eax as i32) < 0x2C {
                    // (negative) falls to the 0x31 test
                    true
                } else if (eax as i32) <= 0x30 {
                    false
                } else {
                    !((eax as i32) >= 0x31 && (eax as i32) <= 0x48)
                };
                let remove = if strict && remove && (cl == 0x10 || cl == 0x11) { false } else { remove };
                if remove {
                    eax = rd(o(ebx, 0x13B0));
                    s.eax = eax;
                    s.ecx = ecx;
                    s.edx = edx;
                    s.esi = esi;
                    s.edi = edi;
                    cv(&mut s, 0x007C_2000, &[eax, esi, 1], &below);
                    ecx = idx;
                    esi = esi.wrapping_sub(1);
                    edi = edi.wrapping_sub(0x50);
                } else if strict {
                    // 0x7c0477: ECX reloaded from the local
                }
                if strict {
                    ecx = idx;
                }
                esi = esi.wrapping_add(1);
                edi = edi.wrapping_add(0x50);
                if (esi as i32) >= (rd(ecx.wrapping_mul(4).wrapping_add(0x01FA_C828) as usize) as i32) {
                    break;
                }
            }
            s.eax = eax;
            s.ecx = ecx;
            s.edx = edx;
            s.esi = esi;
            s.edi = edi;
        } else {
            s.eax = eax;
            s.ecx = ecx;
            s.edx = edx;
        }
        let blk = rd(o(ebx, 0x13B0));
        s.eax = blk;
        cv(&mut s, 0x007B_EE40, &[], &below);
        let blk2 = rd(o(ebx, 0x13B0));
        if strict {
            s.edx = blk2;
        } else {
            s.ecx = blk2;
        }
        cv(&mut s, 0x007B_F550, &[blk2, 0], &below);
        if flag {
            cv(&mut s, 0x009E_8DC0, &[1], &below);
        }
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebp = s.ebp;
    }
}
unsafe fn i_7c0500(r: &mut Pushad, a: *const u32) {
    unsafe { pcu_remove(r, a, false) }
}
port!(IDX_7C0500, t_7c0500, e_7c0500, i_7c0500, "ret");
unsafe fn i_7c03e0(r: &mut Pushad, a: *const u32) {
    unsafe { pcu_remove(r, a, true) }
}
port!(IDX_7C03E0, t_7c03e0, e_7c03e0, i_7c03e0, "ret");

/// Indirect call (function pointer) with the same stack words.
#[inline(always)]
unsafe fn cv_i(s: &mut St, f: u32, top: &[u32], below: &[u32]) {
    unsafe {
        let (w, n) = mkw(top, below);
        s.calli(f, &w[..n]);
    }
}

// 0x4C60B0 glares_release_occlusion_queries
unsafe fn i_4c60b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[r.esi]);
        let mut esi = 0x00F8_49A8u32;
        loop {
            let eax = rd(esi as usize);
            s.eax = eax;
            if eax != 0 {
                s.esi = esi;
                cv(&mut s, 0x00D1_9360, &[eax], &below);
                wd(esi as usize, 0);
            }
            esi = esi.wrapping_add(4);
            if (esi as i32) >= 0x00F8_5498 {
                break;
            }
        }
        s.out(r);
    }
}
port!(IDX_4C60B0, t_4c60b0, e_4c60b0, i_4c60b0, "ret");

// 0x4C7510 glares_init_reset
unsafe fn i_4c7510(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[r.esi]);
        let mut ecx = 0x0264_858Cu32;
        let mut eax = 0x0262_46EAu32;
        loop {
            wb(eax as usize, 0xFF);
            wb(eax as usize + 1, 0xFF);
            wd(ecx as usize, 0);
            eax = eax.wrapping_add(0x84);
            ecx = ecx.wrapping_add(0x38);
            if (eax as i32) >= 0x0263_AFDA {
                break;
            }
        }
        s.eax = eax;
        s.ecx = ecx;
        let mut esi = 0x00F8_49A8u32;
        loop {
            let e = rd(esi as usize);
            s.eax = e;
            s.esi = esi;
            if e != 0 {
                cv(&mut s, 0x00D1_9360, &[e], &below);
            }
            s.esi = esi;
            cv(&mut s, 0x00D1_9470, &[esi], &below);
            esi = esi.wrapping_add(4);
            if (esi as i32) >= 0x00F8_5498 {
                break;
            }
        }
        s.out(r);
    }
}
port!(IDX_4C7510, t_4c7510, e_4c7510, i_4c7510, "ret");

// 0x4B64F0 city_cull_chunks_split_job: stack = (?, ptr, count)
unsafe fn i_4b64f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut edi = arg(a, 2);
        if (edi as i32) <= 0 {
            return;
        }
        let mut esi = arg(a, 1);
        let mut s = St::of(r);
        let below = bw(a, &[]);
        loop {
            s.esi = esi;
            s.edi = edi;
            cv(&mut s, 0x004B_5CE0, &[esi], &below);
            esi = esi.wrapping_add(0x10);
            edi = edi.wrapping_sub(1);
            if edi == 0 {
                break;
            }
        }
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebx = s.ebx;
    }
}
port!(IDX_4B64F0, t_4b64f0, e_4b64f0, i_4b64f0, "ret");

// 0x4B6550 city_instances_job_a: stack = (?, ptr, count); EDI = pointer for the callee
unsafe fn i_4b6550(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut esi = arg(a, 2);
        if (esi as i32) <= 0 {
            return;
        }
        let mut edi = arg(a, 1);
        let mut s = St::of(r);
        let below = bw(a, &[]);
        loop {
            s.esi = esi;
            s.edi = edi;
            cv(&mut s, 0x004B_6160, &[], &below);
            edi = edi.wrapping_add(0x24);
            esi = esi.wrapping_sub(1);
            if esi == 0 {
                break;
            }
        }
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebx = s.ebx;
    }
}
port!(IDX_4B6550, t_4b6550, e_4b6550, i_4b6550, "ret");

// 0x5285C0 render_shadow_list_add_ecx_stack
unsafe fn i_5285c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let n = rd(0x0252_73DC);
        let i3 = n.wrapping_add(n.wrapping_mul(2));
        wd(i3.wrapping_mul(4).wrapping_add(0x00FA_23DC) as usize, r.ecx);
        let n2 = rd(0x0252_73DC);
        let edx = n2.wrapping_add(n2.wrapping_mul(2));
        let eax = arg(a, 0);
        wd(edx.wrapping_mul(4).wrapping_add(0x00FA_23E0) as usize, eax);
        wd(0x0252_73DC, rd(0x0252_73DC).wrapping_add(1));
        r.eax = eax;
        r.edx = edx;
    }
}
port!(IDX_5285C0, t_5285c0, e_5285c0, i_5285c0, "ret");

// 0xA6BCB0 trigger_release_handle_17c_esi
unsafe fn i_a6bcb0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let eax = rd(o(r.esi, 0x17C));
        r.eax = eax;
        if eax == 0 {
            return;
        }
        let edi = rd(o(r.esi, 0x180));
        if edi != 0xFFFF_FFFF {
            let mut s = St::of(r);
            let below = bw(a, &[r.edi]);
            s.edi = edi;
            cv(&mut s, 0x007A_1B10, &[eax], &below);
            wd(o(r.esi, 0x17C), 0);
            r.eax = s.eax;
            r.ecx = s.ecx;
            r.edx = s.edx;
            r.ebx = s.ebx;
            r.ebp = s.ebp;
            return;
        }
        wd(o(r.esi, 0x17C), 0);
    }
}
port!(IDX_A6BCB0, t_a6bcb0, e_a6bcb0, i_a6bcb0, "ret");

// 0xD078E0 render_mesh_slot_ready_eax
unsafe fn i_d078e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let v = rd(r.eax as usize);
        if v == 0 || v > 0x80 {
            r.eax = set_b(v, 1);
            return;
        }
        let esi = v.wrapping_mul(0x4C).wrapping_add(0x0324_F7C4);
        r.eax = v.wrapping_mul(0x4C);
        if esi == 0 {
            r.eax = set_b(r.eax, 1);
            return;
        }
        let mut s = St::of(r);
        let below = bw(a, &[r.esi]);
        s.eax = r.eax;
        s.esi = esi;
        cv_i(&mut s, rd(0x00DB_8080), &[], &below);
        let ecx = rd(0x0252_A3F0);
        s.ecx = ecx;
        if ecx == s.eax || ecx == 0 {
            if rd(o(esi, 0x38)) != 0 || rd(o(esi, 0x34)) != 0 {
                s.eax = 0;
            } else {
                s.eax = 1;
            }
        } else {
            s.eax = (rd(o(esi, 0x3C)) == 0) as u32;
        }
        s.out(r);
    }
}
port!(IDX_D078E0, t_d078e0, e_d078e0, i_d078e0, "ret");

// 0xA6CF10 trigger_armed_remove: EDI = kind, stack = key
unsafe fn i_a6cf10(r: &mut Pushad, a: *const u32) {
    unsafe {
        let edx = rd(0x0252_9E08);
        let ebx = arg(a, 0);
        let mut esi = edx;
        let mut eax = r.eax;
        let mut ecx = r.ecx;
        let mut s = St::of(r);
        let below = bw(a, &[r.ebx, r.ebp, r.esi]);
        let done = |s: &mut St, r: &mut Pushad, eax: u32, ecx: u32, edx: u32| {
            s.eax = eax;
            s.ecx = ecx;
            s.edx = edx;
            r.eax = eax;
            r.ecx = ecx;
            r.edx = edx;
        };
        loop {
            if esi == 0 {
                done(&mut s, r, eax, ecx, edx);
                return;
            }
            ecx = rd(o(esi, 8));
            eax = if ecx != edx { ecx } else { 0 };
            if rd(esi as usize) == r.edi && (ebx == 0 || rd(o(esi, 4)) == ebx) {
                break;
            }
            esi = eax;
        }
        if edx == esi {
            eax = ecx;
            if eax == esi {
                wd(0x0252_9E08, 0);
                wd(o(esi, 0xC), 0);
                wd(o(esi, 8), 0);
                s.eax = eax;
                s.ecx = ecx;
                s.edx = edx;
                s.esi = esi;
                s.ebx = ebx;
                s.ebp = 0;
                cv(&mut s, 0x00A6_E100, &[], &below);
                r.eax = s.eax;
                r.ecx = s.ecx;
                r.edx = s.edx;
                r.edi = s.edi;
                return;
            }
            wd(0x0252_9E08, eax);
        }
        let mut edx = edx;
        eax = rd(o(esi, 0xC));
        if eax != 0 {
            wd(o(eax, 8), ecx);
        }
        eax = rd(o(esi, 8));
        if eax != 0 {
            edx = rd(o(esi, 0xC));
            wd(o(eax, 0xC), edx);
        }
        wd(o(esi, 0xC), 0);
        wd(o(esi, 8), 0);
        s.eax = eax;
        s.ecx = ecx;
        s.edx = edx;
        s.esi = esi;
        s.ebx = ebx;
        s.ebp = 0;
        cv(&mut s, 0x00A6_E100, &[], &below);
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.edi = s.edi;
    }
}
port!(IDX_A6CF10, t_a6cf10, e_a6cf10, i_a6cf10, "ret");

// 0x782E10 player_restore_saved_weapon_slot
unsafe fn i_782e10(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ecx = rd(0x0217_03D4);
        let al = rb(o(ecx, 0x1162));
        let esi = o(ecx, 0x1162) as u32;
        r.ecx = ecx;
        if (al & 3) == 0 {
            r.eax = set_b(r.eax, (al & 0xFB) as u32);
            wb(esi as usize, al & 0xFB);
            return;
        }
        let eax = rd(0x00E8_DD90);
        r.eax = eax;
        if eax != 0 {
            let c = ecx.wrapping_add(0x10C4);
            let mut s = St::of(r);
            let below = bw(a, &[r.esi]);
            s.eax = eax;
            s.ecx = c;
            s.esi = esi;
            cv(&mut s, 0x0055_A930, &[c, eax, 1, 0], &below);
            wb(esi as usize, rb(esi as usize) & 0xFC);
            wd(0x00E8_DD90, 0xFFFF_FFFF);
            r.eax = s.eax;
            r.ecx = s.ecx;
            r.edx = s.edx;
            r.ebx = s.ebx;
            r.edi = s.edi;
            r.ebp = s.ebp;
            return;
        }
        wb(esi as usize, rb(esi as usize) & 0xFC);
        wd(0x00E8_DD90, 0xFFFF_FFFF);
    }
}
port!(IDX_782E10, t_782e10, e_782e10, i_782e10, "ret");

// 0x524550 render_views_test_bounds: stack = (ecx, eax) arguments of the per-view test
unsafe fn i_524550(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebx = rd(0x0252_7398);
        let mut s = St::of(r);
        let below = bw(a, &[r.ebx, r.esi, r.edi]);
        let mut esi = 0u32;
        let mut edi = 0x0277_41E0u32;
        if (ebx as i32) > 0 {
            loop {
                s.eax = arg(a, 1);
                s.ecx = arg(a, 0);
                s.edx = edi;
                s.esi = esi;
                s.edi = edi;
                s.ebx = ebx;
                cv(&mut s, 0x00A0_23F0, &[arg(a, 1)], &below);
                if s.eax != 0 {
                    r.eax = set_b(s.eax, 1);
                    r.ecx = s.ecx;
                    r.edx = s.edx;
                    return;
                }
                esi = esi.wrapping_add(1);
                edi = edi.wrapping_add(0x220);
                if (esi as i32) >= (ebx as i32) {
                    break;
                }
            }
            r.eax = set_b(s.eax, 0);
            r.ecx = s.ecx;
            r.edx = s.edx;
            return;
        }
        r.eax = set_b(r.eax, 0);
    }
}
port!(IDX_524550, t_524550, e_524550, i_524550, "ret");

// 0x536310 shadow_bounds_list_add: EAX = point B, EDX = point A, EDI = list owner
unsafe fn i_536310(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ecx = rd(o(r.edi, 0x300));
        let mut s = St::of(r);
        let below = bw(a, &[r.esi]);
        s.esi = r.eax;
        if ecx == 0x20 {
            s.ecx = o(r.edi, 0x2E8) as u32;
            cv(&mut s, 0x00BF_52D0, &[], &below);
            s.ecx = o(r.edi, 0x304) as u32;
            cv(&mut s, 0x00BF_52D0, &[], &below);
            r.eax = s.eax;
            r.ecx = s.ecx;
            r.edx = s.edx;
            r.ebx = s.ebx;
            r.edi = s.edi;
            r.ebp = s.ebp;
            return;
        }
        let esi = r.eax;
        let edx0 = r.edx;
        let e3 = ecx.wrapping_add(ecx.wrapping_mul(2));
        wd(o(r.edi, 0x300), ecx.wrapping_add(1));
        let mut c = rd(edx0 as usize);
        wd(r.edi.wrapping_add(e3.wrapping_mul(8)) as usize, c);
        c = rd(o(edx0, 4));
        let eax = r.edi.wrapping_add(e3.wrapping_mul(8));
        wd(o(eax, 4), c);
        let edx = rd(o(edx0, 8));
        wd(o(eax, 8), edx);
        c = rd(esi as usize);
        let edx = o(eax, 0xC) as u32;
        wd(edx as usize, c);
        c = rd(o(esi, 4));
        wd(o(edx, 4), c);
        c = rd(o(esi, 8));
        wd(o(edx, 8), c);
        s.eax = eax;
        s.edx = eax;
        s.esi = edx;
        s.ecx = o(r.edi, 0x304) as u32;
        cv(&mut s, 0x00BF_52D0, &[], &below);
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.edi = s.edi;
        r.ebp = s.ebp;
    }
}
port!(IDX_536310, t_536310, e_536310, i_536310, "ret");

/// `mov ecx, fs:[0x2C]; mov eax, [ecx]`: (the TLS array, slot 0).
#[inline(always)]
unsafe fn tls_slot0() -> (u32, u32) {
    unsafe {
        let t: u32;
        std::arch::asm!("mov {}, dword ptr fs:[0x2C]", out(reg) t, options(nostack, readonly));
        (t, rd(t as usize))
    }
}

/// The render-thread test the graphics wrappers make on the thread block.
#[inline(always)]
unsafe fn on_render_thread(blk: u32) -> bool {
    unsafe {
        let b = rb(o(blk, 0x5C));
        let v = rd(o(blk, 0x60));
        (b == 0 && v == 0x00EC_26A0) || v == 0x00EC_2610
    }
}

// 0xCF90E0 gfx_queue_call_79edf0
unsafe fn i_cf90e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[]);
        s.eax = 0x0079_EDF0;
        if rb(0x00E8_49DB) == 0 {
            let (t, blk) = tls_slot0();
            s.ecx = t;
            s.eax = blk;
            if on_render_thread(blk) {
                cv(&mut s, 0x00CF_8EA0, &[0x2A, 0x0079_EDF0, 0x0349_0080], &below);
                s.out(r);
                return;
            }
        }
        cv(&mut s, 0x0079_EDF0, &[0x0349_0080], &below);
        s.ecx = 0x0349_0080;
        s.out(r);
    }
}
port!(IDX_CF90E0, t_cf90e0, e_cf90e0, i_cf90e0, "ret");

// 0xD14770 gfx_apply_gamma
unsafe fn i_d14770(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (_, blk) = tls_slot0();
        r.eax = blk;
        let esi = if rb(o(blk, 0x5C)) == 0 && rd(o(blk, 0x60)) == 0x00EC_26A0 { 0x00EC_2610 } else { rd(o(blk, 0x60)) };
        if rb(o(esi, 0x5C)) == 1 {
            let f0 = qn(rd(o(esi, 0x60)));
            let f2 = qn(rd(o(esi, 0x68)));
            let f1 = qn(rd(o(esi, 0x64)));
            let mut s = St::of(r);
            let below = bw(a, &[r.esi]);
            s.eax = blk;
            s.esi = esi;
            cv(&mut s, 0x00D1_D840, &[f1, f2, f0], &below);
            wd(0x00E8_4A28, qn(rd(o(esi, 0x60))));
            wd(0x0252_A320, qn(rd(o(esi, 0x64))));
            wd(0x00E8_4A2C, qn(rd(o(esi, 0x68))));
            wb(o(esi, 0x5C), 0);
            r.eax = s.eax;
            r.ecx = s.ecx;
            r.edx = s.edx;
            r.ebx = s.ebx;
            r.edi = s.edi;
            r.ebp = s.ebp;
            return;
        }
        wb(o(esi, 0x5C), 0);
    }
}
port!(IDX_D14770, t_d14770, e_d14770, i_d14770, "ret");

// 0xD14CB0 render_thread_init_pools
unsafe fn i_d14cb0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[]);
        cv_i(&mut s, rd(0x00DB_8080), &[], &below);
        let cur = rd(0x0252_A3EC);
        let mut yes = cur == s.eax;
        if !yes {
            cv(&mut s, 0x00BF_40A0, &[], &below);
            if s.eax != 0 {
                s.eax = rd(o(s.eax, 0x2C));
                s.ecx = rd(o(s.eax, 0x18));
                if s.ecx == rd(0x0252_A3EC) {
                    yes = true;
                }
            }
        }
        let (t, blk) = tls_slot0();
        s.edx = t;
        s.ecx = blk;
        if yes {
            s.eax = 1;
            wb(o(blk, 0x5C), 1);
        } else {
            s.eax = 0;
            wb(o(blk, 0x5C), 0);
        }
        s.out(r);
    }
}
port!(IDX_D14CB0, t_d14cb0, e_d14cb0, i_d14cb0, "ret");

// 0xD1E590 gfx_2d_c_flush
unsafe fn i_d1e590(r: &mut Pushad, a: *const u32) {
    unsafe {
        let eax = rd(0x00E8_63C0);
        r.eax = eax;
        if (eax as i32) >= 0 {
            let edx = rd(0x022F_6430);
            let mut s = St::of(r);
            let below = bw(a, &[r.esi, r.edi]);
            s.eax = eax;
            s.edx = edx;
            s.ecx = eax.wrapping_sub(2);
            s.esi = 0;
            s.edi = 5;
            cv(&mut s, 0x00D2_17F0, &[0x022F_D438], &below);
            for p in [0x2304D8Cu32, 0x2304D6C, 0x2304D90, 0x2304D70, 0x2304D94, 0x2304D74, 0x2304D98, 0x2304D78] {
                wd(p as usize, 0);
            }
            wd(0x00E8_63C0, 0xFFFF_FFFF);
            r.eax = s.eax;
            r.ecx = s.ecx;
            r.edx = s.edx;
            r.ebx = s.ebx;
            r.ebp = s.ebp;
            return;
        }
        wd(0x00E8_63C0, 0xFFFF_FFFF);
    }
}
port!(IDX_D1E590, t_d1e590, e_d1e590, i_d1e590, "ret");


/// x87 status word bits after `fld dword v; fcomp qword c` (TOP = 7 while compared): the condition codes
/// plus the sticky IE (any NaN) and DE (denormal float operand) flags.
#[inline(always)]
fn fcomp_sw(vbits: u32, c: f64) -> (u32, bool) {
    let v = f32::from_bits(qn(vbits)) as f64;
    let mut sw = 0u32;
    let cc = fcom_cc(v, c);
    sw |= cc;
    if v.is_nan() || c.is_nan() {
        sw |= 1;
    }
    if is_denorm(vbits) {
        sw |= 2;
    }
    // `test ah, 0x41; jnp`: taken (return) when exactly one of C0 / C3 is set
    let ret = ((cc & 0x0100) != 0) != ((cc & 0x4000) != 0);
    (sw, ret)
}

// 0x9FA9E0 level_objects_render_collect: EDI = argument object
unsafe fn i_9fa9e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let vbits = rd(o(r.edi, 4));
        let c = f64::from_bits((rd(0x00E5_C290) as u64) | (rd(0x00E5_C294) as u64) << 32);
        let (sw, ret) = fcomp_sw(vbits, c);
        r.eax = (r.eax & 0xFFFF_0000) | sw;
        if ret {
            return;
        }
        let mut s = St::of(r);
        let below = bw(a, &[r.esi]);
        let mut esi = 0u32;
        if (rd(0x0252_9808) as i32) <= 0 {
            return;
        }
        loop {
            let ecx = rd(esi.wrapping_mul(4).wrapping_add(0x021F_2BB0) as usize);
            let eax = rd(ecx as usize);
            let edx = rd(o(eax, 0x28));
            s.ecx = ecx;
            s.eax = eax;
            s.edx = edx;
            s.esi = esi;
            cv_i(&mut s, edx, &[r.edi], &below);
            esi = esi.wrapping_add(1);
            if (esi as i32) >= (rd(0x0252_9808) as i32) {
                break;
            }
        }
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.ebp = s.ebp;
    }
}
port!(IDX_9FA9E0, t_9fa9e0, e_9fa9e0, i_9fa9e0, "ret");

// 0x549C90 crib_purchase_triggers_set: stack = (byte)
unsafe fn i_549c90(r: &mut Pushad, a: *const u32) {
    unsafe {
        let bl = arg(a, 0) & 0xFF;
        let ebx = set_b(r.ebx, bl);
        let n = rd(0x0252_74B8);
        wb(0x0252_74D0, bl as u8);
        if n == 0 {
            return;
        }
        let mut s = St::of(r);
        let below = bw(a, &[r.ebx, r.ebp, r.esi, r.edi]);
        s.ebx = ebx;
        s.ebp = 0;
        let mut ebp = 0u32;
        let mut edi = 0u32;
        loop {
            let base = rd(0x0252_74C0);
            s.eax = base;
            if (rb(edi.wrapping_add(base).wrapping_add(0x198) as usize) & 2) != 0 {
                let e = rd(edi.wrapping_add(base).wrapping_add(0x110) as usize);
                s.eax = e;
                if e != 0 {
                    s.ebp = ebp;
                    s.edi = edi;
                    if bl != 0 {
                        s.esi = e;
                        cv(&mut s, 0x00A6_BCE0, &[], &below);
                    } else {
                        cv(&mut s, 0x00A6_BD60, &[], &below);
                    }
                }
            }
            ebp = ebp.wrapping_add(1);
            edi = edi.wrapping_add(0x19C);
            if ebp >= rd(0x0252_74B8) {
                break;
            }
        }
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}
port!(IDX_549C90, t_549c90, e_549c90, i_549c90, "ret");

// ---- the bdcb30 (name hash) family: a local dword at ENTRY_ESP - 4, saved ESI below it ----

/// The two slots `push ecx; push esi` leave below the return address (framed thunk, frame 8).
#[inline(always)]
unsafe fn hash_frame(r: &Pushad) -> usize {
    unsafe {
        let local = (r.esp as usize).wrapping_add(4);
        wd(local, r.ecx);
        wd(local - 4, r.esi);
        local
    }
}

/// `lea eax,[esp+4]; push eax; xor eax,eax; call bdcb30` with ECX = the name.
#[inline(always)]
unsafe fn hash_name(s: &mut St, a: *const u32, r: &Pushad, local: usize) {
    unsafe {
        let below = bw(a, &[r.esi, rd(local)]);
        s.eax = 0;
        cv(s, 0x00BD_CB30, &[local as u32], &below);
    }
}

/// random_obj_set_name_handle_*: ECX = name, stack = handle; `off` is the handle field.
unsafe fn name_handle(r: &mut Pushad, a: *const u32, off: u32) {
    unsafe {
        let local = hash_frame(r);
        let mut s = St::of(r);
        hash_name(&mut s, a, r, local);
        let below = bw(a, &[r.esi, rd(local)]);
        s.ecx = local as u32;
        s.esi = r.esi;
        cv(&mut s, 0x0069_E1C0, &[], &below);
        let esi = s.eax;
        s.esi = esi;
        if esi != 0 {
            let k = rd(o(esi, 0x3C));
            s.eax = k;
            if k == 0 || k == 3 {
                let h = rd(o(esi, off));
                s.eax = h;
                if h != 0xFFFF_FFFF {
                    let below = bw(a, &[r.esi, rd(local)]);
                    cv(&mut s, 0x00A2_6420, &[], &below);
                }
                let ecx = arg(a, 0);
                wd(o(esi, off), ecx);
            }
        }
        r.eax = s.eax;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.edi = s.edi;
        r.ebp = s.ebp;
        r.ecx = rd(local);
    }
}
unsafe fn i_6a69f0(r: &mut Pushad, a: *const u32) {
    unsafe { name_handle(r, a, 0xA4) }
}
unsafe fn i_6a6a40(r: &mut Pushad, a: *const u32) {
    unsafe { name_handle(r, a, 0xA8) }
}
unsafe fn i_6a6a90(r: &mut Pushad, a: *const u32) {
    unsafe { name_handle(r, a, 0xAC) }
}
unsafe fn i_6a6ae0(r: &mut Pushad, a: *const u32) {
    unsafe { name_handle(r, a, 0xB0) }
}
portf!(IDX_6A69F0, t_6a69f0, e_6a69f0, i_6a69f0, "ret", 8);
portf!(IDX_6A6A40, t_6a6a40, e_6a6a40, i_6a6a40, "ret", 8);
portf!(IDX_6A6A90, t_6a6a90, e_6a6a90, i_6a6a90, "ret", 8);
portf!(IDX_6A6AE0, t_6a6ae0, e_6a6ae0, i_6a6ae0, "ret", 8);

// 0x6BCD20 unlockable_key_find_or_invalid_eax_edi: ECX = name, EDI = destination
unsafe fn i_6bcd20(r: &mut Pushad, a: *const u32) {
    unsafe {
        let local = hash_frame(r);
        let mut s = St::of(r);
        hash_name(&mut s, a, r, local);
        let n = rd(0x0145_A29C);
        let mut eax = 0u32;
        s.edx = n;
        let esi = rd(local);
        let mut ecx = 0x027D_D018u32;
        let mut found = false;
        if n != 0 {
            loop {
                if rd(ecx as usize) == esi {
                    found = true;
                    break;
                }
                eax = eax.wrapping_add(1);
                ecx = ecx.wrapping_add(0xD0);
                if eax >= n {
                    break;
                }
            }
        }
        let dst = r.edi;
        if found {
            let edx = rd(ecx as usize);
            wd(dst as usize, edx);
            s.edx = edx;
        } else {
            let c = rd(0x033D_630C);
            wd(dst as usize, c);
        }
        r.eax = dst;
        r.edx = s.edx;
        r.ecx = rd(local);
        r.ebx = s.ebx;
        r.ebp = s.ebp;
    }
}
portf!(IDX_6BCD20, t_6bcd20, e_6bcd20, i_6bcd20, "ret", 8);

// 0x7DAC90 pcr_region_index_by_name_eax: ECX = name
unsafe fn i_7dac90(r: &mut Pushad, a: *const u32) {
    unsafe {
        let local = (r.esp as usize).wrapping_add(4);
        wd(local, r.ecx);
        if rb(0x0252_8A07) == 0 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        wd(local - 4, r.esi);
        let mut s = St::of(r);
        let below = bw(a, &[r.esi, rd(local)]);
        s.eax = 0;
        cv(&mut s, 0x00BD_CB30, &[local as u32], &below);
        let edx0 = rd(0x0252_8A10);
        let ecx = rd(edx0 as usize);
        let mut edx = edx0;
        let mut eax = 0u32;
        let mut res = 0xFFFF_FFFFu32;
        if ecx != 0 {
            edx = rd(o(edx0, 4));
            let esi = rd(local);
            loop {
                if rd(edx as usize) == esi {
                    res = eax;
                    break;
                }
                eax = eax.wrapping_add(1);
                edx = edx.wrapping_add(0x10);
                if eax >= ecx {
                    break;
                }
            }
        }
        r.eax = res;
        r.ecx = rd(local);
        r.edx = edx;
        r.ebx = s.ebx;
        r.ebp = s.ebp;
        r.edi = s.edi;
    }
}
portf!(IDX_7DAC90, t_7dac90, e_7dac90, i_7dac90, "ret", 8);

// 0x9DF230 player_hit_points_set_to_field_1120: a float local at ENTRY_ESP - 4 passed by address
unsafe fn i_9df230(r: &mut Pushad, a: *const u32) {
    unsafe {
        let local = r.esp as usize;
        wd(local, r.ecx);
        let ecx = rd(0x0217_03D4);
        let v = rd(o(ecx, 0x1120)) as i32;
        wd(local, (v as f32).to_bits());
        let mut s = St::of(r);
        let below = bw(a, &[rd(local)]);
        s.eax = local as u32;
        s.ecx = ecx;
        cv(&mut s, 0x0096_9C90, &[local as u32], &below);
        r.eax = s.eax;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.esi = s.esi;
        r.edi = s.edi;
        r.ebp = s.ebp;
        r.ecx = rd(local);
    }
}
portf!(IDX_9DF230, t_9df230, e_9df230, i_9df230, "ret", 4);

// 0x4B6830 city_batch_begin: stack = job pointer
unsafe fn i_4b6830(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[]);
        if rd(0x0252_6CC8) == 0 {
            let mut eax = rd(0x00EC_5BB8);
            let edx = rd(o(eax, 8));
            s.eax = eax;
            s.ecx = 0x00EC_5BB8;
            s.edx = edx;
            cv_i(&mut s, edx, &[], &below);
            eax = s.eax;
            if eax != 0 {
                eax = eax.wrapping_add(8);
            }
            wd(o(eax, 0xAC), 0);
            wd(o(eax, 0x28), 0);
            wd(0x0252_6CC8, eax);
        }
        let alloc = rd(0x0277_4148);
        let f = rd(o(alloc, 0x1C));
        s.eax = alloc;
        s.ecx = 0x0277_4148;
        s.edx = f;
        cv_i(&mut s, f, &[0x50, 0], &below);
        wd(0x00F8_3B04, s.eax);
        let e = arg(a, 0);
        wd(0x00F8_3B00, 0);
        wd(0x00F8_3AFC, e);
        s.eax = e;
        s.out(r);
    }
}
port!(IDX_4B6830, t_4b6830, e_4b6830, i_4b6830, "ret");

// 0x4ADF20 chunk_section_04_render_items: ESI = chunk, stack = offset (the slot doubles as a local)
unsafe fn i_4adf20(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut eax = arg(a, 0);
        r.eax = eax;
        if (rb(o(r.esi, 0x1C)) & 1) != 0 {
            r.ecx = 0;
            if rb(0x0252_73BF) == 0 {
                wd(o(r.esi, 0x5C), 0);
                wd(o(r.esi, 0x64), 0);
                return;
            }
        }
        let edi = rd(r.esi as usize);
        let mut ecx = rd(edi.wrapping_add(eax) as usize);
        wd(o(r.esi, 0x5C), ecx);
        ecx = ecx.wrapping_mul(0xC8);
        eax = eax.wrapping_add(4);
        let edx = edi.wrapping_add(eax);
        eax = eax.wrapping_add(ecx);
        wd(o(r.esi, 0x60), edx);
        wd(a as usize, eax);
        let mut s = St::of(r);
        let below = bw(a, &[r.edi]);
        s.eax = eax;
        s.ecx = a as u32;
        s.edx = edx;
        s.edi = edi;
        cv(&mut s, 0x004A_C260, &[], &below);
        wd(o(r.esi, 0x64), s.eax);
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.ebp = s.ebp;
    }
}
port!(IDX_4ADF20, t_4adf20, e_4adf20, i_4adf20, "ret");

// 0x4AE320 chunk_section_0c_path_tree: EDI = chunk, stack = offset (the slot doubles as a local)
unsafe fn i_4ae320(r: &mut Pushad, a: *const u32) {
    unsafe {
        let off = arg(a, 0);
        let eax = rd(r.edi as usize);
        let edx = rd(eax.wrapping_add(off) as usize);
        let ecx = off.wrapping_add(4);
        if (edx as i32) <= 0 {
            wd(o(r.edi, 0x154), 0);
            r.eax = eax;
            r.ecx = ecx;
            r.edx = edx;
            return;
        }
        let esi = eax.wrapping_add(ecx);
        let slot = ecx.wrapping_add(0xC);
        wd(a as usize, slot);
        wd(o(esi, 4), 0);
        let slot = rd(a as usize);
        let edx = eax.wrapping_add(slot);
        wd(o(esi, 8), edx);
        wd(a as usize, rd(a as usize).wrapping_add(0x20));
        let edx = rd(o(esi, 8));
        let mut s = St::of(r);
        let below = bw(a, &[r.esi, a as u32]);
        s.eax = eax;
        s.ecx = esi;
        s.edx = edx;
        s.esi = esi;
        cv(&mut s, 0x00BF_6A40, &[edx, eax, a as u32], &below);
        wd(o(r.edi, 0x154), esi);
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.ebp = s.ebp;
    }
}
port!(IDX_4AE320, t_4ae320, e_4ae320, i_4ae320, "ret");

// 0x4A35E0 chunk_section_02: ECX = section data, ESI = chunk (local at ENTRY_ESP - 4)
unsafe fn i_4a35e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let local = (r.esp as usize).wrapping_add(12);
        wd(local, r.ecx);
        wd(local - 4, r.ebp);
        wd(local - 8, r.edi);
        let mut eax = rd(r.ecx as usize);
        let mut ecx = r.ecx.wrapping_add(4);
        wd(o(r.esi, 0x134), eax);
        if (eax as i32) > 0 {
            eax = eax.wrapping_add(eax.wrapping_mul(4));
            wd(o(r.esi, 0x138), ecx);
            ecx = ecx.wrapping_add(eax.wrapping_mul(8));
        } else {
            wd(o(r.esi, 0x138), 0);
        }
        wd(local, 0);
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, r.ebp, rd(local)]);
        s.eax = local as u32;
        s.ecx = ecx;
        s.ebp = 0;
        cv(&mut s, 0x007F_63B0, &[], &below);
        let mut edx = s.edx;
        let mut eax = s.eax;
        if (rd(o(r.esi, 0x134)) as i32) > 0 {
            let ebx = rd(local);
            let mut edi = 0u32;
            edx = 0;
            loop {
                eax = rd(o(r.esi, 0x138));
                let c = rd(eax.wrapping_add(edx).wrapping_add(4) as usize);
                eax = eax.wrapping_add(edx);
                if c == 0xFFFF_FFFF {
                    wd(o(eax, 4), 0);
                } else {
                    wd(o(eax, 4), c.wrapping_add(ebx));
                }
                edi = edi.wrapping_add(1);
                edx = edx.wrapping_add(0x28);
                if (edi as i32) >= (rd(o(r.esi, 0x134)) as i32) {
                    break;
                }
            }
        }
        r.eax = eax;
        r.edx = edx;
        r.ecx = rd(local);
        r.ebx = s.ebx;
    }
}
portf!(IDX_4A35E0, t_4a35e0, e_4a35e0, i_4a35e0, "ret", 16);

// 0x4CF7B0 rain_effects_load
unsafe fn i_4cf7b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ecx = rd(0x0252_A6D4);
        let eax = rd(0x0252_A6D0);
        let edx = rd(0x0252_A6D8);
        wd(0x0265_41C4, ecx);
        wd(0x0265_41D0, ecx);
        wb(0x0252_6D7A, 0);
        wb(0x0252_6D7B, 0);
        wd(0x0265_41C0, eax);
        wd(0x0265_41C8, edx);
        wd(0x0265_41CC, eax);
        wd(0x0265_41D4, edx);
        let mut s = St::of(r);
        let below = bw(a, &[r.ebx]);
        s.eax = eax;
        s.ecx = 0x00DD_CD78;
        s.edx = edx;
        s.ebx = 0;
        cv(&mut s, 0x0050_DB60, &[], &below);
        wd(0x00F9_9908, s.eax);
        s.ecx = 0x00DD_CD84;
        cv(&mut s, 0x0050_DB60, &[], &below);
        wd(0x00F9_98FC, 0);
        wd(0x00F9_9900, 0);
        wd(0x00F9_9904, s.eax);
        wb(0x0252_6D67, 1);
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.edi = s.edi;
        r.ebp = s.ebp;
    }
}
port!(IDX_4CF7B0, t_4cf7b0, e_4cf7b0, i_4cf7b0, "ret");

// 0x686510 cheat_find_unlocked: EDI = name; EAX = index or -1
unsafe fn i_686510(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[r.esi]);
        let mut esi = 0u32;
        if (rd(0x0140_E5A8) as i32) <= 0 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        loop {
            let e = rd(rd(esi.wrapping_mul(4).wrapping_add(0x0140_E2A8) as usize).wrapping_add(0x10) as usize);
            s.eax = e;
            s.esi = esi;
            cv(&mut s, 0x00C9_9030, &[e, r.edi], &below);
            if s.eax == 0 {
                s.eax = esi;
                break;
            }
            esi = esi.wrapping_add(1);
            if (esi as i32) >= (rd(0x0140_E5A8) as i32) {
                s.eax = 0xFFFF_FFFF;
                break;
            }
        }
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.ebp = s.ebp;
    }
}
port!(IDX_686510, t_686510, e_686510, i_686510, "ret");

// 0x7BB930 customization_group_find_by_name_hash: ECX = name
unsafe fn i_7bb930(r: &mut Pushad, a: *const u32) {
    unsafe {
        let local = (r.esp as usize).wrapping_add(12);
        wd(local, r.ecx);
        wd(local - 4, r.ebx);
        wd(local - 8, r.esi);
        wd(local - 12, r.edi);
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, r.esi, r.ebx, rd(local)]);
        s.eax = 0;
        cv(&mut s, 0x00BD_CB30, &[local as u32], &below);
        let mut esi = rd(0x0252_88D0);
        let mut edi = 0u32;
        let mut res = 0u32;
        if (rd(0x0252_88D4) as i32) > 0 {
            let ebx = rd(local);
            loop {
                s.ecx = rd(esi as usize);
                s.eax = 0;
                s.ebx = ebx;
                s.esi = esi;
                s.edi = edi;
                cv(&mut s, 0x00BD_CB30, &[local as u32], &below);
                if rd(s.eax as usize) == ebx {
                    res = esi;
                    break;
                }
                edi = edi.wrapping_add(1);
                esi = esi.wrapping_add(0x14);
                if (edi as i32) >= (rd(0x0252_88D4) as i32) {
                    break;
                }
            }
        }
        r.eax = res;
        r.ecx = rd(local);
        r.edx = s.edx;
    }
}
portf!(IDX_7BB930, t_7bb930, e_7bb930, i_7bb930, "ret", 16);

// 0x6B5810 stats_corrupt_check
unsafe fn i_6b5810(r: &mut Pushad, a: *const u32) {
    unsafe {
        if rb(0x0252_7CCF) == 0 {
            return;
        }
        let al = rb(0x0252_7D14);
        let cl = rb(0x0252_7CF7);
        r.eax = set_b(r.eax, al as u32);
        if al != 0 && cl != 0 {
            return;
        }
        if rb(0x0252_7D15) != 0 {
            return;
        }
        if al != 0 && cl == 0 {
            return;
        }
        let mut s = St::of(r);
        s.edi = 0x00E0_99C0;
        s.esi = 0x00E0_9A8C;
        let b1 = bw(a, &[0, r.edi, r.esi, r.ecx]);
        cv(&mut s, 0x007F_49E0, &[], &b1);
        let e1 = s.eax;
        s.edi = 0x00E0_9AA0;
        s.esi = 0x00E0_9AD8;
        let b2 = bw(a, &[e1, 0, r.edi, r.esi, r.ecx]);
        cv(&mut s, 0x007F_49E0, &[], &b2);
        let e2 = s.eax;
        s.ecx = 0;
        let b3 = bw(a, &[r.edi, r.esi, r.ecx]);
        cv(&mut s, 0x0075_3EF0, &[e2, e1, 0], &b3);
        wb(0x0252_7CCF, 0);
        r.eax = s.eax;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.ebp = s.ebp;
    }
}
port!(IDX_6B5810, t_6b5810, e_6b5810, i_6b5810, "ret");

// 0x7C0610 pcu_can_create_outfit_impl: EAX = player
unsafe fn i_7c0610(r: &mut Pushad, _a: *const u32) {
    unsafe {
        const TBL: [u8; 44] = [
            0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0,
            0, 0, 1, 0, 0,
        ];
        if r.eax == 0 {
            r.eax = set_b(r.eax, 0);
            return;
        }
        let mut eax = rd(o(r.eax, 0x13B0));
        eax = rd(o(eax, 0x10));
        let esi = rd(eax.wrapping_mul(4).wrapping_add(0x01FA_C828) as usize);
        let mut ecx = 0u32;
        if (esi as i32) > 0 {
            let mut edx = eax.wrapping_mul(0x1720).wrapping_add(0x01FA_C868);
            loop {
                eax = rb(o(rd(edx as usize), 0x15)) as i8 as i32 as u32;
                let cont = if eax <= 0x2B {
                    TBL[eax as usize] == 0
                } else if (eax as i32) < 0x2C {
                    false
                } else if (eax as i32) <= 0x30 {
                    true
                } else {
                    (eax as i32) >= 0x31 && (eax as i32) <= 0x48
                };
                if !cont {
                    r.eax = set_b(eax, 0);
                    r.ecx = ecx;
                    r.edx = edx;
                    return;
                }
                ecx = ecx.wrapping_add(1);
                edx = edx.wrapping_add(0x50);
                if (ecx as i32) >= (esi as i32) {
                    r.edx = edx;
                    break;
                }
            }
        }
        r.eax = set_b(eax, 1);
        r.ecx = ecx;
    }
}
port!(IDX_7C0610, t_7c0610, e_7c0610, i_7c0610, "ret");

#[inline(always)]
unsafe fn rd_f64(p: usize) -> f64 {
    unsafe { f64::from_bits((rd(p) as u64) | (rd(p + 4) as u64) << 32) }
}

/// The 4:3 / 16:9 test the gfx scaled-size helpers make: [0x22FDC1C] / [0x22FDC20] > the double at 0xE5C080.
#[inline(always)]
unsafe fn wide_screen() -> bool {
    unsafe {
        let num = rd(0x022F_DC1C) as i32 as f64;
        let den = rd(0x022F_DC20) as i32 as f64;
        let ratio = num / den;
        ratio > rd_f64(0x00E5_C080)
    }
}

/// `value * scale` stored as a float, then rounded half away from zero through the ftol helper (it takes ST0).
#[inline(always)]
unsafe fn scaled_round(base: u32, scale_addr: usize) -> (f64, u32) {
    unsafe {
        let prod = (base as i32 as f64) * (f32::from_bits(qn(rd(scale_addr))) as f64);
        let v = (prod as f32) as f64;
        let neg = v < 0.0 || v.is_nan();
        let h = rd_f64(0x00E5_BF70);
        (if neg { v - h } else { v + h }, (prod as f32).to_bits())
    }
}

// 0xD099B0 gfx_height_mirror_scaled_252a328_to_int / 0xD09AA0 gfx_width_mirror_scaled_252a324_to_int
unsafe fn mirror_scaled(r: &mut Pushad, a: *const u32, wide_extra: u32, base: u32, scale_addr: usize) {
    unsafe {
        let eax = if wide_screen() { base.wrapping_add(wide_extra) } else { base };
        let esi = eax.wrapping_sub(1);
        let (arg, vbits) = scaled_round(eax, scale_addr);
        let mut s = St::of(r);
        let below = bw(a, &[r.esi, r.ecx]);
        let (w, n) = mkw(&[], &below);
        s.eax = eax;
        s.esi = esi;
        s.callf_pop(0x00DA_0140, arg, &w[..n]);
        let ecx = s.eax;
        r.eax = esi.wrapping_sub(ecx);
        r.ecx = vbits;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.edi = s.edi;
        r.ebp = s.ebp;
    }
}
unsafe fn i_d099b0(r: &mut Pushad, a: *const u32) {
    unsafe { mirror_scaled(r, a, 0xF0, 0x1E0, 0x0252_A328) }
}
port!(IDX_D099B0, t_d099b0, e_d099b0, i_d099b0, "ret");
unsafe fn i_d09aa0(r: &mut Pushad, a: *const u32) {
    unsafe { mirror_scaled(r, a, 0x280, 0x280, 0x0252_A324) }
}
port!(IDX_D09AA0, t_d09aa0, e_d09aa0, i_d09aa0, "ret");

// 0xD09A30 gfx_height_scaled_252a328_to_int: tail jump to the ftol helper
unsafe fn i_d09a30(r: &mut Pushad, a: *const u32) {
    unsafe {
        let eax = if wide_screen() { 0x1E0u32.wrapping_add(0xF0) } else { 0x1E0 };
        let (arg, _) = scaled_round(eax, 0x0252_A328);
        let mut s = St::of(r);
        s.callf_pop(0x00DA_0140, arg, &tail4(a));
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.edi = s.edi;
        r.ebp = s.ebp;
    }
}
port!(IDX_D09A30, t_d09a30, e_d09a30, i_d09a30, "ret");

// 0xA28640 luafn_audio_is_playing: stack = lua_State
unsafe fn i_a28640(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let mut s = St::of(r);
        let below = bw(a, &[r.esi, r.ecx]);
        let mut n = ((rd(o(l, 8)).wrapping_sub(rd(o(l, 0xC)))) as i32) >> 4;
        if n >= 1 {
            n = 1;
        }
        s.eax = (n as u32).wrapping_neg();
        s.ecx = l;
        s.esi = l;
        let (w, k) = mkw(&[], &below);
        s.call(0x00CD_C250, &w[..k]);
        s.call(0x00DA_0176, &w[..k]);
        let al = s.eax & 0xFF;
        let hit;
        if al == 0xFF {
            s.ecx = set_b(s.ecx, 0);
            hit = 0;
        } else {
            let hi = s.eax >> 8;
            s.ecx = hi;
            if hi == 0 {
                s.ecx = set_b(hi, 0);
                hit = 0;
            } else {
                let e = al.wrapping_mul(0x19C);
                if hi != rd(e.wrapping_add(0x00EE_B9AC) as usize) {
                    s.ecx = set_b(hi, 0);
                    hit = 0;
                } else {
                    let h = (rd(e.wrapping_add(0x00EE_B8F8) as usize) != 0xFFFF_FFFF) as u32;
                    s.ecx = set_b(hi, h);
                    hit = h;
                }
            }
        }
        let top = rd(o(l, 8));
        wd(top as usize, 1);
        wd(o(top, 8), hit);
        wd(o(l, 8), rd(o(l, 8)).wrapping_add(0x10));
        r.eax = 1;
        r.ecx = s.ecx;
        r.edx = hit;
        r.ebx = s.ebx;
        r.edi = s.edi;
        r.ebp = s.ebp;
    }
}
port!(IDX_A28640, t_a28640, e_a28640, i_a28640, "ret");

// 0x4AA840 chunk_ready_notify: EAX = chunk
unsafe fn i_4aa840(r: &mut Pushad, a: *const u32) {
    unsafe {
        let esi = r.eax;
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, r.esi, r.ecx]);
        s.esi = esi;
        for f in [0x004A_8850usize, 0x004A_9090, 0x0062_6690, 0x00A0_DE20, 0x00A5_8E40, 0x009F_D8B0] {
            cv(&mut s, f, &[esi], &below);
        }
        cv(&mut s, 0x0055_4B90, &[], &below);
        cv(&mut s, 0x009F_51C0, &[esi], &below);
        cv(&mut s, 0x0091_3FE0, &[], &below);
        cv(&mut s, 0x0094_8DB0, &[], &below);
        let mut al = rb(o(esi, 0x1C));
        s.eax = set_b(s.eax, al as u32);
        if (al & 1) == 0 {
            al |= 4;
            s.eax = set_b(s.eax, al as u32);
            s.edi = esi;
            wb(o(esi, 0x1C), al);
            cv(&mut s, 0x004A_93F0, &[], &below);
        }
        let e = rd(0x00E9_6C00).wrapping_mul(0x6C).wrapping_add(0x00E9_6C10);
        let f = rd(o(e, 0x58));
        let edi = rw(o(esi, 8)) as u32;
        s.eax = f;
        s.edi = edi;
        if f != 0 {
            cv_i(&mut s, f, &[edi], &below);
        }
        cv(&mut s, 0x0060_46E0, &[], &below);
        r.eax = s.eax;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.ebp = s.ebp;
    }
}
port!(IDX_4AA840, t_4aa840, e_4aa840, i_4aa840, "ret");

// 0xD19FA0 gfx_unbind_special_texture: EAX = kind (1..4), EDX = slot (< 0x14)
unsafe fn i_d19fa0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let n = r.eax.wrapping_sub(1);
        let edx = r.edx;
        wd(edx.wrapping_mul(4).wrapping_add(0x00E8_4AA8) as usize, 0xFFFF_FFFF);
        r.eax = n;
        if n > 3 || edx >= 0x14 {
            return;
        }
        let mut eax = edx << 6;
        if rd(eax.wrapping_add(0x022F_52F4) as usize) != 1 {
            let ecx = rd(0x033D_62F8);
            wd(eax.wrapping_add(0x022F_52F4) as usize, 1);
            wd(ecx as usize, 0x13);
            wd(o(ecx, 4), edx);
            wd(o(ecx, 8), 1);
            wd(o(ecx, 0xC), 1);
            wd(0x033D_62F8, rd(0x033D_62F8).wrapping_add(0x10));
            r.ecx = ecx;
        }
        if rd(eax.wrapping_add(0x022F_52F8) as usize) != 1 {
            wd(eax.wrapping_add(0x022F_52F8) as usize, 1);
            eax = rd(0x033D_62F8);
            wd(eax as usize, 0x13);
            wd(o(eax, 4), edx);
            wd(o(eax, 8), 2);
            wd(o(eax, 0xC), 1);
            wd(0x033D_62F8, rd(0x033D_62F8).wrapping_add(0x10));
        }
        r.eax = eax;
    }
}
port!(IDX_D19FA0, t_d19fa0, e_d19fa0, i_d19fa0, "ret");

// 0xD199B0 peg_texture_release: stack = texture object
unsafe fn i_d199b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let obj = arg(a, 0);
        let mut esi = rd(o(obj, 4));
        let eax = rd(o(esi, 0x2C));
        esi = esi.wrapping_add(0x28);
        r.eax = eax;
        if eax != 0 {
            let mut s = St::of(r);
            let below = bw(a, &[r.esi, r.ecx]);
            s.eax = eax;
            s.esi = esi;
            cv(&mut s, 0x00D1_FDD0, &[eax], &below);
            r.eax = s.eax;
            r.edx = s.edx;
            r.ebx = s.ebx;
            r.edi = s.edi;
            r.ebp = s.ebp;
        }
        wd(o(esi, 4), 0);
    }
}
port!(IDX_D199B0, t_d199b0, e_d199b0, i_d199b0, "ret");

const IDX_545500: usize = 0;
const B_545500: [u8; 46] = [0x8B, 0x90, 0x90, 0x01, 0x00, 0x00, 0x8B, 0x4A, 0x04, 0x33, 0xC0, 0x85, 0xC9, 0x56, 0x7E, 0x13, 0x8B, 0x32, 0x8D, 0x56, 0x64, 0x39, 0x3A, 0x74, 0x0E, 0x83, 0xC0, 0x01, 0x83, 0xC2, 0x70, 0x3B, 0xC1, 0x7C, 0xF2, 0x33, 0xC0, 0x5E, 0xC3, 0x6B, 0xC0, 0x70, 0x03, 0xC6, 0x5E, 0xC3];
const IDX_683BC0: usize = 1;
const B_683BC0: [u8; 100] = [0x39, 0x05, 0x5C, 0xC8, 0x40, 0x01, 0x75, 0x16, 0x8B, 0x08, 0x3B, 0xC8, 0x75, 0x0A, 0x33, 0xD2, 0x89, 0x15, 0x5C, 0xC8, 0x40, 0x01, 0xEB, 0x21, 0x89, 0x0D, 0x5C, 0xC8, 0x40, 0x01, 0x8B, 0x48, 0x04, 0x33, 0xD2, 0x3B, 0xCA, 0x56, 0x74, 0x04, 0x8B, 0x30, 0x89, 0x31, 0x8B, 0x08, 0x3B, 0xCA, 0x74, 0x06, 0x8B, 0x70, 0x04, 0x89, 0x71, 0x04, 0x5E, 0x8B, 0x0D, 0xA4, 0xC8, 0x40, 0x01, 0x3B, 0xCA, 0x89, 0x50, 0x04, 0x89, 0x10, 0x75, 0x0B, 0x89, 0x00, 0x89, 0x40, 0x04, 0xA3, 0xA4, 0xC8, 0x40, 0x01, 0xC3, 0x8B, 0x51, 0x04, 0x89, 0x50, 0x04, 0x89, 0x08, 0x8B, 0x51, 0x04, 0x89, 0x02, 0x89, 0x41, 0x04, 0xC3];
const IDX_683D20: usize = 2;
const B_683D20: [u8; 36] = [0x66, 0x85, 0xD2, 0x74, 0x1C, 0x8B, 0x0D, 0x5C, 0xC8, 0x40, 0x01, 0x85, 0xC9, 0x8B, 0xC1, 0x74, 0x10, 0x66, 0x39, 0x50, 0x10, 0x74, 0x0C, 0x8B, 0x00, 0x3B, 0xC1, 0x74, 0x04, 0x85, 0xC0, 0x75, 0xF0, 0x33, 0xC0, 0xC3];
const IDX_7C58D0: usize = 3;
const B_7C58D0: [u8; 62] = [0x85, 0xC0, 0x74, 0x35, 0x3D, 0xF0, 0xA7, 0xA0, 0x02, 0x72, 0x2E, 0x8B, 0x0D, 0xFC, 0x88, 0x52, 0x02, 0x8D, 0x4C, 0x49, 0xFD, 0x8D, 0x14, 0xCD, 0xF0, 0xA7, 0xA0, 0x02, 0x3B, 0xC2, 0x77, 0x19, 0x2D, 0xF0, 0xA7, 0xA0, 0x02, 0x8B, 0xC8, 0xB8, 0xAB, 0xAA, 0xAA, 0x2A, 0xF7, 0xE9, 0xC1, 0xFA, 0x02, 0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0xC3, 0x66, 0x0D, 0xFF, 0xFF, 0xC3];
const IDX_9887B0: usize = 4;
const B_9887B0: [u8; 45] = [0x8B, 0x90, 0xF4, 0x0C, 0x00, 0x00, 0x8B, 0xC2, 0x33, 0xC9, 0x85, 0xC0, 0x57, 0x74, 0x1A, 0x90, 0x8B, 0xF9, 0x83, 0xC1, 0x01, 0x83, 0xFF, 0x04, 0x7D, 0x0F, 0x39, 0x70, 0x08, 0x74, 0x0C, 0x8B, 0x00, 0x3B, 0xC2, 0x74, 0x04, 0x85, 0xC0, 0x75, 0xE7, 0x33, 0xC0, 0x5F, 0xC3];
const IDX_9E35D0: usize = 5;
const B_9E35D0: [u8; 53] = [0x33, 0xC0, 0x39, 0x05, 0xB0, 0xA6, 0xE9, 0x00, 0xA2, 0x71, 0x97, 0x52, 0x02, 0xA3, 0x8C, 0x97, 0x52, 0x02, 0x7C, 0x20, 0xA1, 0xAC, 0x43, 0xE8, 0x00, 0x05, 0xE8, 0x03, 0x00, 0x00, 0x3D, 0x00, 0xD2, 0x49, 0x6B, 0xA3, 0xB0, 0xA6, 0xE9, 0x00, 0x7E, 0x0A, 0x2D, 0x00, 0xD2, 0x49, 0x6B, 0xA3, 0xB0, 0xA6, 0xE9, 0x00, 0xC3];
const IDX_9E9AA0: usize = 6;
const B_9E9AA0: [u8; 43] = [0x85, 0xD2, 0x74, 0x0C, 0x8A, 0x42, 0x16, 0x3C, 0xFF, 0x0F, 0x95, 0xC1, 0x84, 0xC9, 0x75, 0x03, 0x32, 0xC0, 0xC3, 0x0F, 0xBE, 0xC0, 0x3B, 0xF0, 0x7C, 0x0E, 0x0F, 0xBE, 0x4A, 0x17, 0x3B, 0xF1, 0x7F, 0x06, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3, 0x33, 0xC0, 0xC3];
const IDX_9F2B90: usize = 7;
const B_9F2B90: [u8; 52] = [0x8B, 0x15, 0x9C, 0x2A, 0x1F, 0x02, 0x56, 0x33, 0xC0, 0x85, 0xD2, 0x57, 0x7E, 0x18, 0x8B, 0x3D, 0xA0, 0x2A, 0x1F, 0x02, 0x8B, 0x31, 0x8B, 0xCF, 0x3B, 0x31, 0x74, 0x0F, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x28, 0x3B, 0xC2, 0x7C, 0xF2, 0x5F, 0x33, 0xC0, 0x5E, 0xC3, 0x8D, 0x14, 0x80, 0x8D, 0x04, 0xD7, 0x5F, 0x5E, 0xC3];
const IDX_970C30: usize = 8;
const B_970C30: [u8; 52] = [0x81, 0xF9, 0x00, 0x2D, 0x31, 0x01, 0x7F, 0x13, 0x81, 0xF9, 0x00, 0xD3, 0xCE, 0xFE, 0x7C, 0x1A, 0x6B, 0xC9, 0x64, 0x81, 0xF9, 0x00, 0x94, 0x35, 0x77, 0x7E, 0x07, 0xC7, 0x00, 0x00, 0x94, 0x35, 0x77, 0xC3, 0x81, 0xF9, 0x00, 0x6C, 0xCA, 0x88, 0x7D, 0x07, 0xC7, 0x00, 0x00, 0x6C, 0xCA, 0x88, 0xC3, 0x89, 0x08, 0xC3];
const IDX_A7A340: usize = 9;
const B_A7A340: [u8; 54] = [0x8B, 0x15, 0x24, 0x5A, 0x22, 0x02, 0x8B, 0x0D, 0xEC, 0x3D, 0x22, 0x02, 0x33, 0xC0, 0x85, 0xD2, 0x57, 0x7E, 0x11, 0x0F, 0xB7, 0x39, 0x3B, 0xFE, 0x74, 0x0E, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x20, 0x3B, 0xC2, 0x7C, 0xEF, 0x33, 0xC0, 0x5F, 0xC3, 0x8B, 0x41, 0x10, 0x8B, 0x49, 0x0C, 0x8D, 0x04, 0x40, 0x8D, 0x04, 0x81, 0x5F, 0xC3];
const IDX_BD5670: usize = 10;
const B_BD5670: [u8; 44] = [0x8B, 0x48, 0x14, 0x56, 0x8B, 0x31, 0x89, 0x32, 0x8B, 0x71, 0x04, 0x89, 0x72, 0x04, 0x8B, 0x71, 0x08, 0x89, 0x72, 0x08, 0x8B, 0x71, 0x0C, 0x89, 0x72, 0x0C, 0x8B, 0x71, 0x10, 0x89, 0x72, 0x10, 0x8B, 0x49, 0x14, 0x89, 0x4A, 0x14, 0x83, 0x40, 0x14, 0x18, 0x5E, 0xC3];
const IDX_BD56A0: usize = 11;
const B_BD56A0: [u8; 18] = [0x8B, 0x48, 0x14, 0x8B, 0x11, 0x8B, 0x4C, 0x24, 0x04, 0x89, 0x11, 0x83, 0x40, 0x14, 0x04, 0xC2, 0x04, 0x00];
const IDX_C15CF0: usize = 12;
const B_C15CF0: [u8; 69] = [0x83, 0xF8, 0xFF, 0x7D, 0x1E, 0x05, 0xFF, 0xFF, 0xFF, 0x7F, 0x83, 0xF8, 0xFF, 0x7E, 0x26, 0x3B, 0x05, 0xCC, 0xA5, 0x52, 0x02, 0x7D, 0x1E, 0x8B, 0x04, 0xC5, 0x3C, 0xF2, 0x34, 0x02, 0x83, 0xF8, 0xFF, 0x7C, 0x1F, 0x3B, 0x05, 0xC0, 0xA5, 0x52, 0x02, 0x7D, 0x17, 0x85, 0xC0, 0x7D, 0x0B, 0xA1, 0xC8, 0xA5, 0x52, 0x02, 0xC3, 0x83, 0xC8, 0xFF, 0xEB, 0xE9, 0x8B, 0x04, 0x85, 0x68, 0xF2, 0x34, 0x02, 0xC3, 0x33, 0xC0, 0xC3];
const IDX_4C60B0: usize = 13;
const B_4C60B0: [u8; 37] = [0x56, 0xBE, 0xA8, 0x49, 0xF8, 0x00, 0x8B, 0x06, 0x85, 0xC0, 0x74, 0x0C, 0x50, 0xE8, 0x9E, 0x32, 0x85, 0x00, 0xC7, 0x06, 0x00, 0x00, 0x00, 0x00, 0x83, 0xC6, 0x04, 0x81, 0xFE, 0x98, 0x54, 0xF8, 0x00, 0x7C, 0xE3, 0x5E, 0xC3];
const IDX_4C7510: usize = 14;
const B_4C7510: [u8; 82] = [0x56, 0xB9, 0x8C, 0x85, 0x64, 0x02, 0xB8, 0xEA, 0x46, 0x62, 0x02, 0xEB, 0x03, 0x8D, 0x49, 0x00, 0x66, 0xC7, 0x00, 0xFF, 0xFF, 0xC7, 0x01, 0x00, 0x00, 0x00, 0x00, 0x05, 0x84, 0x00, 0x00, 0x00, 0x83, 0xC1, 0x38, 0x3D, 0xDA, 0xAF, 0x63, 0x02, 0x7C, 0xE6, 0xBE, 0xA8, 0x49, 0xF8, 0x00, 0x90, 0x8B, 0x06, 0x85, 0xC0, 0x74, 0x06, 0x50, 0xE8, 0x14, 0x1E, 0x85, 0x00, 0x56, 0xE8, 0x1E, 0x1F, 0x85, 0x00, 0x83, 0xC6, 0x04, 0x83, 0xC4, 0x04, 0x81, 0xFE, 0x98, 0x54, 0xF8, 0x00, 0x7C, 0xE0, 0x5E, 0xC3];
const IDX_4B64F0: usize = 15;
const B_4B64F0: [u8; 41] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x56, 0x57, 0x8B, 0x7D, 0x10, 0x85, 0xFF, 0x7E, 0x14, 0x8B, 0x75, 0x0C, 0x56, 0xE8, 0xD8, 0xF7, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x83, 0xC6, 0x10, 0x83, 0xEF, 0x01, 0x75, 0xEF, 0x5F, 0x5E, 0x8B, 0xE5, 0x5D, 0xC3];
const IDX_4B6550: usize = 16;
const B_4B6550: [u8; 37] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x56, 0x8B, 0x75, 0x10, 0x85, 0xF6, 0x57, 0x7E, 0x10, 0x8B, 0x7D, 0x0C, 0xE8, 0xF9, 0xFB, 0xFF, 0xFF, 0x83, 0xC7, 0x24, 0x83, 0xEE, 0x01, 0x75, 0xF3, 0x5F, 0x5E, 0x8B, 0xE5, 0x5D, 0xC3];
const IDX_5285C0: usize = 17;
const B_5285C0: [u8; 42] = [0xA1, 0xDC, 0x73, 0x52, 0x02, 0x8D, 0x04, 0x40, 0x89, 0x0C, 0x85, 0xDC, 0x23, 0xFA, 0x00, 0xA1, 0xDC, 0x73, 0x52, 0x02, 0x8D, 0x14, 0x40, 0x8B, 0x44, 0x24, 0x04, 0x89, 0x04, 0x95, 0xE0, 0x23, 0xFA, 0x00, 0x83, 0x05, 0xDC, 0x73, 0x52, 0x02, 0x01, 0xC3];
const IDX_A6BCB0: usize = 18;
const B_A6BCB0: [u8; 43] = [0x8B, 0x86, 0x7C, 0x01, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x20, 0x57, 0x8B, 0xBE, 0x80, 0x01, 0x00, 0x00, 0x83, 0xFF, 0xFF, 0x74, 0x09, 0x50, 0xE8, 0x44, 0x5E, 0xD3, 0xFF, 0x83, 0xC4, 0x04, 0xC7, 0x86, 0x7C, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x5F, 0xC3];
const IDX_D078E0: usize = 19;
const B_D078E0: [u8; 84] = [0x8B, 0x00, 0x85, 0xC0, 0x56, 0x74, 0x49, 0x3D, 0x80, 0x00, 0x00, 0x00, 0x77, 0x42, 0x6B, 0xC0, 0x4C, 0x8D, 0xB0, 0xC4, 0xF7, 0x24, 0x03, 0x85, 0xF6, 0x74, 0x35, 0xFF, 0x15, 0x80, 0x80, 0xDB, 0x00, 0x8B, 0x0D, 0xF0, 0xA3, 0x52, 0x02, 0x3B, 0xC8, 0x74, 0x04, 0x85, 0xC9, 0x75, 0x17, 0x83, 0x7E, 0x38, 0x00, 0x75, 0x0D, 0x83, 0x7E, 0x34, 0x00, 0x75, 0x07, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0xC3, 0x33, 0xC0, 0x5E, 0xC3, 0x33, 0xC0, 0x39, 0x46, 0x3C, 0x5E, 0x0F, 0x94, 0xC0, 0xC3, 0xB0, 0x01, 0x5E, 0xC3];
const IDX_A6CF10: usize = 20;
const B_A6CF10: [u8; 125] = [0x8B, 0x15, 0x08, 0x9E, 0x52, 0x02, 0x53, 0x8B, 0x5C, 0x24, 0x08, 0x55, 0x56, 0x8B, 0xF2, 0x33, 0xED, 0x3B, 0xF5, 0x74, 0x64, 0x8B, 0x4E, 0x08, 0x8B, 0xC1, 0x2B, 0xC2, 0xF7, 0xD8, 0x1B, 0xC0, 0x23, 0xC1, 0x39, 0x3E, 0x75, 0x09, 0x3B, 0xDD, 0x74, 0x09, 0x39, 0x5E, 0x04, 0x74, 0x04, 0x8B, 0xF0, 0xEB, 0xDE, 0x3B, 0xD6, 0x75, 0x20, 0x8B, 0xC1, 0x3B, 0xC6, 0x75, 0x15, 0x89, 0x2D, 0x08, 0x9E, 0x52, 0x02, 0x89, 0x6E, 0x0C, 0x89, 0x6E, 0x08, 0xE8, 0xA2, 0x11, 0x00, 0x00, 0x5E, 0x5D, 0x5B, 0xC3, 0xA3, 0x08, 0x9E, 0x52, 0x02, 0x8B, 0x46, 0x0C, 0x3B, 0xC5, 0x74, 0x03, 0x89, 0x48, 0x08, 0x8B, 0x46, 0x08, 0x3B, 0xC5, 0x74, 0x06, 0x8B, 0x56, 0x0C, 0x89, 0x50, 0x0C, 0x89, 0x6E, 0x0C, 0x89, 0x6E, 0x08, 0xE8, 0x77, 0x11, 0x00, 0x00, 0x5E, 0x5D, 0x5B, 0xC3];
const IDX_782E10: usize = 21;
const B_782E10: [u8; 70] = [0x8B, 0x0D, 0xD4, 0x03, 0x17, 0x02, 0x8A, 0x81, 0x62, 0x11, 0x00, 0x00, 0xA8, 0x03, 0x56, 0x8D, 0xB1, 0x62, 0x11, 0x00, 0x00, 0x75, 0x06, 0x24, 0xFB, 0x88, 0x06, 0x5E, 0xC3, 0xA1, 0x90, 0xDD, 0xE8, 0x00, 0x85, 0xC0, 0x74, 0x11, 0x6A, 0x00, 0x6A, 0x01, 0x50, 0x81, 0xC1, 0xC4, 0x10, 0x00, 0x00, 0x51, 0xE8, 0xE9, 0x7A, 0xDD, 0xFF, 0x80, 0x26, 0xFC, 0xC7, 0x05, 0x90, 0xDD, 0xE8, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x5E, 0xC3];
const IDX_524550: usize = 22;
const B_524550: [u8; 84] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x51, 0x53, 0x8B, 0x1D, 0x98, 0x73, 0x52, 0x02, 0x56, 0x33, 0xF6, 0x85, 0xDB, 0x57, 0x7E, 0x2C, 0xBF, 0xE0, 0x41, 0x77, 0x02, 0xEB, 0x03, 0x8D, 0x49, 0x00, 0x8B, 0x45, 0x0C, 0x8B, 0x4D, 0x08, 0x50, 0x8B, 0xD7, 0xE8, 0x72, 0xDE, 0x4D, 0x00, 0x83, 0xC4, 0x04, 0x85, 0xC0, 0x75, 0x16, 0x83, 0xC6, 0x01, 0x81, 0xC7, 0x20, 0x02, 0x00, 0x00, 0x3B, 0xF3, 0x7C, 0xDE, 0x32, 0xC0, 0x5F, 0x5E, 0x5B, 0x8B, 0xE5, 0x5D, 0xC3, 0x5F, 0x5E, 0xB0, 0x01, 0x5B, 0x8B, 0xE5, 0x5D, 0xC3];
const IDX_536310: usize = 23;
const B_536310: [u8; 106] = [0x8B, 0x8F, 0x00, 0x03, 0x00, 0x00, 0x83, 0xF9, 0x20, 0x56, 0x8B, 0xF0, 0x75, 0x18, 0x8D, 0x8F, 0xE8, 0x02, 0x00, 0x00, 0xE8, 0xA7, 0xEF, 0x6B, 0x00, 0x8D, 0x8F, 0x04, 0x03, 0x00, 0x00, 0xE8, 0x9C, 0xEF, 0x6B, 0x00, 0x5E, 0xC3, 0x8D, 0x04, 0x49, 0x83, 0xC1, 0x01, 0x89, 0x8F, 0x00, 0x03, 0x00, 0x00, 0x8B, 0x0A, 0x89, 0x0C, 0xC7, 0x8B, 0x4A, 0x04, 0x8D, 0x04, 0xC7, 0x89, 0x48, 0x04, 0x8B, 0x52, 0x08, 0x89, 0x50, 0x08, 0x8B, 0x0E, 0x8D, 0x50, 0x0C, 0x89, 0x0A, 0x8B, 0x4E, 0x04, 0x89, 0x4A, 0x04, 0x8B, 0x4E, 0x08, 0x89, 0x4A, 0x08, 0x8B, 0xF2, 0x8B, 0xD0, 0x8D, 0x8F, 0x04, 0x03, 0x00, 0x00, 0xE8, 0x58, 0xEF, 0x6B, 0x00, 0x5E, 0xC3];
const IDX_CF90E0: usize = 24;
const B_CF90E0: [u8; 84] = [0xB8, 0xF0, 0xED, 0x79, 0x00, 0x85, 0xC0, 0x74, 0x4A, 0x80, 0x3D, 0xDB, 0x49, 0xE8, 0x00, 0x00, 0x75, 0x36, 0x64, 0x8B, 0x0D, 0x2C, 0x00, 0x00, 0x00, 0x8B, 0x01, 0x80, 0x78, 0x5C, 0x00, 0x75, 0x09, 0x81, 0x78, 0x60, 0xA0, 0x26, 0xEC, 0x00, 0x74, 0x09, 0x81, 0x78, 0x60, 0x10, 0x26, 0xEC, 0x00, 0x75, 0x15, 0x68, 0x80, 0x00, 0x49, 0x03, 0x68, 0xF0, 0xED, 0x79, 0x00, 0x6A, 0x2A, 0xE8, 0x7C, 0xFD, 0xFF, 0xFF, 0x83, 0xC4, 0x0C, 0xC3, 0x68, 0x80, 0x00, 0x49, 0x03, 0xE8, 0xBE, 0x5C, 0xAA, 0xFF, 0x59, 0xC3];
const IDX_D14770: usize = 25;
const B_D14770: [u8; 102] = [0x64, 0xA1, 0x2C, 0x00, 0x00, 0x00, 0x8B, 0x00, 0x80, 0x78, 0x5C, 0x00, 0x56, 0x75, 0x0E, 0x81, 0x78, 0x60, 0xA0, 0x26, 0xEC, 0x00, 0xBE, 0x10, 0x26, 0xEC, 0x00, 0x74, 0x03, 0x8B, 0x70, 0x60, 0x80, 0x7E, 0x5C, 0x01, 0x75, 0x3A, 0xD9, 0x46, 0x60, 0x83, 0xEC, 0x0C, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x46, 0x68, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x46, 0x64, 0xD9, 0x1C, 0x24, 0xE8, 0x8E, 0x90, 0x00, 0x00, 0xD9, 0x46, 0x60, 0x83, 0xC4, 0x0C, 0xD9, 0x1D, 0x28, 0x4A, 0xE8, 0x00, 0xD9, 0x46, 0x64, 0xD9, 0x1D, 0x20, 0xA3, 0x52, 0x02, 0xD9, 0x46, 0x68, 0xD9, 0x1D, 0x2C, 0x4A, 0xE8, 0x00, 0xC6, 0x46, 0x5C, 0x00, 0x5E, 0xC3];
const IDX_D14CB0: usize = 26;
const B_D14CB0: [u8; 70] = [0xFF, 0x15, 0x80, 0x80, 0xDB, 0x00, 0x39, 0x05, 0xEC, 0xA3, 0x52, 0x02, 0x74, 0x26, 0xE8, 0xDD, 0xF3, 0xED, 0xFF, 0x85, 0xC0, 0x74, 0x0E, 0x8B, 0x40, 0x2C, 0x8B, 0x48, 0x18, 0x3B, 0x0D, 0xEC, 0xA3, 0x52, 0x02, 0x74, 0x0F, 0x64, 0x8B, 0x15, 0x2C, 0x00, 0x00, 0x00, 0x8B, 0x0A, 0x33, 0xC0, 0x88, 0x41, 0x5C, 0xC3, 0x64, 0x8B, 0x15, 0x2C, 0x00, 0x00, 0x00, 0x8B, 0x0A, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x88, 0x41, 0x5C, 0xC3];
const IDX_D1E590: usize = 27;
const B_D1E590: [u8; 99] = [0xA1, 0xC0, 0x63, 0xE8, 0x00, 0x56, 0x33, 0xF6, 0x3B, 0xC6, 0x7C, 0x4B, 0x8B, 0x15, 0x30, 0x64, 0x2F, 0x02, 0x57, 0x68, 0x38, 0xD4, 0x2F, 0x02, 0x8D, 0x48, 0xFE, 0x8D, 0x7E, 0x05, 0xE8, 0x3D, 0x32, 0x00, 0x00, 0x83, 0xC4, 0x04, 0x89, 0x35, 0x8C, 0x4D, 0x30, 0x02, 0x89, 0x35, 0x6C, 0x4D, 0x30, 0x02, 0x89, 0x35, 0x90, 0x4D, 0x30, 0x02, 0x89, 0x35, 0x70, 0x4D, 0x30, 0x02, 0x89, 0x35, 0x94, 0x4D, 0x30, 0x02, 0x89, 0x35, 0x74, 0x4D, 0x30, 0x02, 0x89, 0x35, 0x98, 0x4D, 0x30, 0x02, 0x89, 0x35, 0x78, 0x4D, 0x30, 0x02, 0x5F, 0xC7, 0x05, 0xC0, 0x63, 0xE8, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x5E, 0xC3];
const IDX_9FA9E0: usize = 28;
const B_9FA9E0: [u8; 60] = [0xD9, 0x47, 0x04, 0xDC, 0x1D, 0x90, 0xC2, 0xE5, 0x00, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x7B, 0x2B, 0x56, 0x33, 0xF6, 0x39, 0x35, 0x08, 0x98, 0x52, 0x02, 0x7E, 0x1F, 0xEB, 0x03, 0x8D, 0x49, 0x00, 0x8B, 0x0C, 0xB5, 0xB0, 0x2B, 0x1F, 0x02, 0x8B, 0x01, 0x8B, 0x50, 0x28, 0x57, 0xFF, 0xD2, 0x83, 0xC6, 0x01, 0x3B, 0x35, 0x08, 0x98, 0x52, 0x02, 0x7C, 0xE6, 0x5E, 0xC3];
const IDX_549C90: usize = 29;
const B_549C90: [u8; 92] = [0x53, 0x8A, 0x5C, 0x24, 0x08, 0x55, 0x33, 0xED, 0x39, 0x2D, 0xB8, 0x74, 0x52, 0x02, 0x56, 0x57, 0x88, 0x1D, 0xD0, 0x74, 0x52, 0x02, 0x76, 0x3F, 0x33, 0xFF, 0xA1, 0xC0, 0x74, 0x52, 0x02, 0xF6, 0x84, 0x07, 0x98, 0x01, 0x00, 0x00, 0x02, 0x74, 0x1D, 0x8B, 0x84, 0x07, 0x10, 0x01, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x12, 0x84, 0xDB, 0x74, 0x09, 0x8B, 0xF0, 0xE8, 0x11, 0x20, 0x52, 0x00, 0xEB, 0x05, 0xE8, 0x8A, 0x20, 0x52, 0x00, 0x83, 0xC5, 0x01, 0x81, 0xC7, 0x9C, 0x01, 0x00, 0x00, 0x3B, 0x2D, 0xB8, 0x74, 0x52, 0x02, 0x72, 0xC3, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3];
const IDX_6A69F0: usize = 30;
const B_6A69F0: [u8; 70] = [0x51, 0x56, 0x8D, 0x44, 0x24, 0x04, 0x50, 0x33, 0xC0, 0xE8, 0x32, 0x61, 0x53, 0x00, 0x8D, 0x4C, 0x24, 0x04, 0xE8, 0xB9, 0x77, 0xFF, 0xFF, 0x8B, 0xF0, 0x85, 0xF6, 0x74, 0x26, 0x8B, 0x46, 0x3C, 0x85, 0xC0, 0x74, 0x05, 0x83, 0xF8, 0x03, 0x75, 0x1A, 0x8B, 0x86, 0xA4, 0x00, 0x00, 0x00, 0x83, 0xF8, 0xFF, 0x74, 0x05, 0xE8, 0xF7, 0xF9, 0x37, 0x00, 0x8B, 0x4C, 0x24, 0x0C, 0x89, 0x8E, 0xA4, 0x00, 0x00, 0x00, 0x5E, 0x59, 0xC3];
const IDX_6A6A40: usize = 31;
const B_6A6A40: [u8; 70] = [0x51, 0x56, 0x8D, 0x44, 0x24, 0x04, 0x50, 0x33, 0xC0, 0xE8, 0xE2, 0x60, 0x53, 0x00, 0x8D, 0x4C, 0x24, 0x04, 0xE8, 0x69, 0x77, 0xFF, 0xFF, 0x8B, 0xF0, 0x85, 0xF6, 0x74, 0x26, 0x8B, 0x46, 0x3C, 0x85, 0xC0, 0x74, 0x05, 0x83, 0xF8, 0x03, 0x75, 0x1A, 0x8B, 0x86, 0xA8, 0x00, 0x00, 0x00, 0x83, 0xF8, 0xFF, 0x74, 0x05, 0xE8, 0xA7, 0xF9, 0x37, 0x00, 0x8B, 0x4C, 0x24, 0x0C, 0x89, 0x8E, 0xA8, 0x00, 0x00, 0x00, 0x5E, 0x59, 0xC3];
const IDX_6A6A90: usize = 32;
const B_6A6A90: [u8; 70] = [0x51, 0x56, 0x8D, 0x44, 0x24, 0x04, 0x50, 0x33, 0xC0, 0xE8, 0x92, 0x60, 0x53, 0x00, 0x8D, 0x4C, 0x24, 0x04, 0xE8, 0x19, 0x77, 0xFF, 0xFF, 0x8B, 0xF0, 0x85, 0xF6, 0x74, 0x26, 0x8B, 0x46, 0x3C, 0x85, 0xC0, 0x74, 0x05, 0x83, 0xF8, 0x03, 0x75, 0x1A, 0x8B, 0x86, 0xAC, 0x00, 0x00, 0x00, 0x83, 0xF8, 0xFF, 0x74, 0x05, 0xE8, 0x57, 0xF9, 0x37, 0x00, 0x8B, 0x4C, 0x24, 0x0C, 0x89, 0x8E, 0xAC, 0x00, 0x00, 0x00, 0x5E, 0x59, 0xC3];
const IDX_6A6AE0: usize = 33;
const B_6A6AE0: [u8; 70] = [0x51, 0x56, 0x8D, 0x44, 0x24, 0x04, 0x50, 0x33, 0xC0, 0xE8, 0x42, 0x60, 0x53, 0x00, 0x8D, 0x4C, 0x24, 0x04, 0xE8, 0xC9, 0x76, 0xFF, 0xFF, 0x8B, 0xF0, 0x85, 0xF6, 0x74, 0x26, 0x8B, 0x46, 0x3C, 0x85, 0xC0, 0x74, 0x05, 0x83, 0xF8, 0x03, 0x75, 0x1A, 0x8B, 0x86, 0xB0, 0x00, 0x00, 0x00, 0x83, 0xF8, 0xFF, 0x74, 0x05, 0xE8, 0x07, 0xF9, 0x37, 0x00, 0x8B, 0x4C, 0x24, 0x0C, 0x89, 0x8E, 0xB0, 0x00, 0x00, 0x00, 0x5E, 0x59, 0xC3];
const IDX_6BCD20: usize = 34;
const B_6BCD20: [u8; 74] = [0x51, 0x56, 0x8D, 0x44, 0x24, 0x04, 0x50, 0x33, 0xC0, 0xE8, 0x02, 0xFE, 0x51, 0x00, 0x8B, 0x15, 0x9C, 0xA2, 0x45, 0x01, 0x33, 0xC0, 0x85, 0xD2, 0x76, 0x1A, 0x8B, 0x74, 0x24, 0x04, 0xB9, 0x18, 0xD0, 0x7D, 0x02, 0x39, 0x31, 0x74, 0x1A, 0x83, 0xC0, 0x01, 0x81, 0xC1, 0xD0, 0x00, 0x00, 0x00, 0x3B, 0xC2, 0x72, 0xEF, 0x8B, 0x0D, 0x0C, 0x63, 0x3D, 0x03, 0x89, 0x0F, 0x8B, 0xC7, 0x5E, 0x59, 0xC3, 0x8B, 0x11, 0x89, 0x17, 0x8B, 0xC7, 0x5E, 0x59, 0xC3];
const IDX_7DAC90: usize = 35;
const B_7DAC90: [u8; 69] = [0x51, 0x80, 0x3D, 0x07, 0x8A, 0x52, 0x02, 0x00, 0x75, 0x05, 0x83, 0xC8, 0xFF, 0x59, 0xC3, 0x56, 0x8D, 0x44, 0x24, 0x04, 0x50, 0x33, 0xC0, 0xE8, 0x84, 0x1E, 0x40, 0x00, 0x8B, 0x15, 0x10, 0x8A, 0x52, 0x02, 0x8B, 0x0A, 0x33, 0xC0, 0x85, 0xC9, 0x76, 0x15, 0x8B, 0x52, 0x04, 0x8B, 0x74, 0x24, 0x04, 0x39, 0x32, 0x74, 0x0D, 0x83, 0xC0, 0x01, 0x83, 0xC2, 0x10, 0x3B, 0xC1, 0x72, 0xF2, 0x83, 0xC8, 0xFF, 0x5E, 0x59, 0xC3];
const IDX_9DF230: usize = 36;
const B_9DF230: [u8; 28] = [0x51, 0x8B, 0x0D, 0xD4, 0x03, 0x17, 0x02, 0xDB, 0x81, 0x20, 0x11, 0x00, 0x00, 0x8D, 0x04, 0x24, 0x50, 0xD9, 0x5C, 0x24, 0x04, 0xE8, 0x46, 0xAA, 0xF8, 0xFF, 0x59, 0xC3];
const IDX_4B6830: usize = 37;
const B_4B6830: [u8; 117] = [0x83, 0x3D, 0xC8, 0x6C, 0x52, 0x02, 0x00, 0x75, 0x2C, 0xA1, 0xB8, 0x5B, 0xEC, 0x00, 0x8B, 0x50, 0x08, 0xB9, 0xB8, 0x5B, 0xEC, 0x00, 0xFF, 0xD2, 0x85, 0xC0, 0x74, 0x03, 0x83, 0xC0, 0x08, 0xC7, 0x80, 0xAC, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x40, 0x28, 0x00, 0x00, 0x00, 0x00, 0xA3, 0xC8, 0x6C, 0x52, 0x02, 0x33, 0xC9, 0xB8, 0x05, 0x00, 0x00, 0x00, 0xBA, 0x10, 0x00, 0x00, 0x00, 0xF7, 0xE2, 0x0F, 0x90, 0xC1, 0x6A, 0x00, 0xF7, 0xD9, 0x0B, 0xC8, 0xA1, 0x48, 0x41, 0x77, 0x02, 0x8B, 0x50, 0x1C, 0x51, 0xB9, 0x48, 0x41, 0x77, 0x02, 0xFF, 0xD2, 0xA3, 0x04, 0x3B, 0xF8, 0x00, 0x8B, 0x44, 0x24, 0x04, 0xC7, 0x05, 0x00, 0x3B, 0xF8, 0x00, 0x00, 0x00, 0x00, 0x00, 0xA3, 0xFC, 0x3A, 0xF8, 0x00, 0xC3];
const IDX_4ADF20: usize = 38;
const B_4ADF20: [u8; 71] = [0xF6, 0x46, 0x1C, 0x01, 0x8B, 0x44, 0x24, 0x04, 0x74, 0x11, 0x33, 0xC9, 0x38, 0x0D, 0xBF, 0x73, 0x52, 0x02, 0x75, 0x07, 0x89, 0x4E, 0x5C, 0x89, 0x4E, 0x64, 0xC3, 0x57, 0x8B, 0x3E, 0x8B, 0x0C, 0x07, 0x89, 0x4E, 0x5C, 0x69, 0xC9, 0xC8, 0x00, 0x00, 0x00, 0x83, 0xC0, 0x04, 0x8D, 0x14, 0x07, 0x03, 0xC1, 0x8D, 0x4C, 0x24, 0x08, 0x89, 0x56, 0x60, 0x89, 0x44, 0x24, 0x08, 0xE8, 0xFE, 0xE2, 0xFF, 0xFF, 0x89, 0x46, 0x64, 0x5F, 0xC3];
const IDX_4AE320: usize = 39;
const B_4AE320: [u8; 85] = [0x8B, 0x4C, 0x24, 0x04, 0x8B, 0x07, 0x8B, 0x14, 0x08, 0x83, 0xC1, 0x04, 0x85, 0xD2, 0x7E, 0x3A, 0x56, 0x8D, 0x34, 0x08, 0x83, 0xC1, 0x0C, 0x89, 0x4C, 0x24, 0x08, 0xC7, 0x46, 0x04, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x4C, 0x24, 0x08, 0x8D, 0x14, 0x08, 0x8D, 0x4C, 0x24, 0x08, 0x51, 0x89, 0x56, 0x08, 0x83, 0x44, 0x24, 0x0C, 0x20, 0x8B, 0x56, 0x08, 0x50, 0x52, 0x8B, 0xCE, 0xE8, 0xDE, 0x86, 0x74, 0x00, 0x89, 0xB7, 0x54, 0x01, 0x00, 0x00, 0x5E, 0xC3, 0xC7, 0x87, 0x54, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC3];
const IDX_4A35E0: usize = 40;
const B_4A35E0: [u8; 126] = [0x51, 0x8B, 0x01, 0x55, 0x33, 0xED, 0x83, 0xC1, 0x04, 0x3B, 0xC5, 0x57, 0x89, 0x86, 0x34, 0x01, 0x00, 0x00, 0x7E, 0x0E, 0x8D, 0x04, 0x80, 0x89, 0x8E, 0x38, 0x01, 0x00, 0x00, 0x8D, 0x0C, 0xC1, 0xEB, 0x06, 0x89, 0xAE, 0x38, 0x01, 0x00, 0x00, 0x8D, 0x44, 0x24, 0x08, 0x89, 0x6C, 0x24, 0x08, 0xE8, 0x9B, 0x2D, 0x35, 0x00, 0x33, 0xFF, 0x39, 0xAE, 0x34, 0x01, 0x00, 0x00, 0x7E, 0x3B, 0x53, 0x8B, 0x5C, 0x24, 0x0C, 0x33, 0xD2, 0xEB, 0x08, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x90, 0x8B, 0x86, 0x38, 0x01, 0x00, 0x00, 0x8B, 0x4C, 0x10, 0x04, 0x03, 0xC2, 0x83, 0xF9, 0xFF, 0x75, 0x05, 0x89, 0x68, 0x04, 0xEB, 0x05, 0x03, 0xCB, 0x89, 0x48, 0x04, 0x83, 0xC7, 0x01, 0x83, 0xC2, 0x28, 0x3B, 0xBE, 0x34, 0x01, 0x00, 0x00, 0x7C, 0xD7, 0x5B, 0x5F, 0x5D, 0x59, 0xC3];
const IDX_4CF7B0: usize = 41;
const B_4CF7B0: [u8; 117] = [0x8B, 0x0D, 0xD4, 0xA6, 0x52, 0x02, 0xA1, 0xD0, 0xA6, 0x52, 0x02, 0x8B, 0x15, 0xD8, 0xA6, 0x52, 0x02, 0x53, 0x33, 0xDB, 0x89, 0x0D, 0xC4, 0x41, 0x65, 0x02, 0x89, 0x0D, 0xD0, 0x41, 0x65, 0x02, 0xB9, 0x78, 0xCD, 0xDD, 0x00, 0x88, 0x1D, 0x7A, 0x6D, 0x52, 0x02, 0x88, 0x1D, 0x7B, 0x6D, 0x52, 0x02, 0xA3, 0xC0, 0x41, 0x65, 0x02, 0x89, 0x15, 0xC8, 0x41, 0x65, 0x02, 0xA3, 0xCC, 0x41, 0x65, 0x02, 0x89, 0x15, 0xD4, 0x41, 0x65, 0x02, 0xE8, 0x64, 0xE3, 0x03, 0x00, 0xB9, 0x84, 0xCD, 0xDD, 0x00, 0xA3, 0x08, 0x99, 0xF9, 0x00, 0xE8, 0x55, 0xE3, 0x03, 0x00, 0x89, 0x1D, 0xFC, 0x98, 0xF9, 0x00, 0x89, 0x1D, 0x00, 0x99, 0xF9, 0x00, 0xA3, 0x04, 0x99, 0xF9, 0x00, 0xC6, 0x05, 0x67, 0x6D, 0x52, 0x02, 0x01, 0x5B, 0xC3];
const IDX_686510: usize = 42;
const B_686510: [u8; 60] = [0x56, 0x33, 0xF6, 0x39, 0x35, 0xA8, 0xE5, 0x40, 0x01, 0x7E, 0x28, 0xEB, 0x03, 0x8D, 0x49, 0x00, 0x8B, 0x04, 0xB5, 0xA8, 0xE2, 0x40, 0x01, 0x8B, 0x40, 0x10, 0x57, 0x50, 0xE8, 0xFF, 0x2A, 0x61, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x10, 0x83, 0xC6, 0x01, 0x3B, 0x35, 0xA8, 0xE5, 0x40, 0x01, 0x7C, 0xDD, 0x83, 0xC8, 0xFF, 0x5E, 0xC3, 0x8B, 0xC6, 0x5E, 0xC3];
const IDX_7BB930: usize = 43;
const B_7BB930: [u8; 82] = [0x51, 0x53, 0x56, 0x57, 0x8D, 0x44, 0x24, 0x0C, 0x50, 0x33, 0xC0, 0xE8, 0xF0, 0x11, 0x42, 0x00, 0x8B, 0x35, 0xD0, 0x88, 0x52, 0x02, 0x33, 0xFF, 0x39, 0x3D, 0xD4, 0x88, 0x52, 0x02, 0x7E, 0x24, 0x8B, 0x5C, 0x24, 0x0C, 0x8D, 0x4C, 0x24, 0x0C, 0x51, 0x8B, 0x0E, 0x33, 0xC0, 0xE8, 0xCE, 0x11, 0x42, 0x00, 0x39, 0x18, 0x74, 0x15, 0x83, 0xC7, 0x01, 0x83, 0xC6, 0x14, 0x3B, 0x3D, 0xD4, 0x88, 0x52, 0x02, 0x7C, 0xE0, 0x5F, 0x5E, 0x33, 0xC0, 0x5B, 0x59, 0xC3, 0x5F, 0x8B, 0xC6, 0x5E, 0x5B, 0x59, 0xC3];
const IDX_6B5810: usize = 44;
const B_6B5810: [u8; 103] = [0x51, 0x80, 0x3D, 0xCF, 0x7C, 0x52, 0x02, 0x00, 0x56, 0x57, 0x74, 0x57, 0xA0, 0x14, 0x7D, 0x52, 0x02, 0x84, 0xC0, 0x8A, 0x0D, 0xF7, 0x7C, 0x52, 0x02, 0x74, 0x04, 0x84, 0xC9, 0x75, 0x44, 0x80, 0x3D, 0x15, 0x7D, 0x52, 0x02, 0x00, 0x75, 0x3B, 0x84, 0xC0, 0x74, 0x04, 0x84, 0xC9, 0x74, 0x33, 0x6A, 0x00, 0xBF, 0xC0, 0x99, 0xE0, 0x00, 0xBE, 0x8C, 0x9A, 0xE0, 0x00, 0xE8, 0x8F, 0xF1, 0x13, 0x00, 0x50, 0xBF, 0xA0, 0x9A, 0xE0, 0x00, 0xBE, 0xD8, 0x9A, 0xE0, 0x00, 0xE8, 0x7F, 0xF1, 0x13, 0x00, 0x50, 0x33, 0xC9, 0xE8, 0x87, 0xE6, 0x09, 0x00, 0x83, 0xC4, 0x0C, 0xC6, 0x05, 0xCF, 0x7C, 0x52, 0x02, 0x00, 0x5F, 0x5E, 0x59, 0xC3];
const IDX_7C0610: usize = 45;
const B_7C0610: [u8; 113] = [0x85, 0xC0, 0x75, 0x03, 0x32, 0xC0, 0xC3, 0x8B, 0x80, 0xB0, 0x13, 0x00, 0x00, 0x8B, 0x40, 0x10, 0x56, 0x8B, 0x34, 0x85, 0x28, 0xC8, 0xFA, 0x01, 0x33, 0xC9, 0x85, 0xF6, 0x57, 0x7E, 0x48, 0x69, 0xC0, 0x20, 0x17, 0x00, 0x00, 0x05, 0x68, 0xC8, 0xFA, 0x01, 0x8B, 0xD0, 0x8D, 0x64, 0x24, 0x00, 0x8B, 0x02, 0x0F, 0xBE, 0x40, 0x15, 0x83, 0xF8, 0x2B, 0x77, 0x0E, 0x0F, 0xB6, 0xB8, 0x8C, 0x06, 0x7C, 0x00, 0xFF, 0x24, 0xBD, 0x84, 0x06, 0x7C, 0x00, 0x83, 0xF8, 0x2C, 0x7C, 0x05, 0x83, 0xF8, 0x30, 0x7E, 0x0A, 0x83, 0xF8, 0x31, 0x7C, 0x14, 0x83, 0xF8, 0x48, 0x7F, 0x0F, 0x83, 0xC1, 0x01, 0x83, 0xC2, 0x50, 0x3B, 0xCE, 0x7C, 0xC9, 0x5F, 0xB0, 0x01, 0x5E, 0xC3, 0x5F, 0x32, 0xC0, 0x5E, 0xC3];
const IDX_D099B0: usize = 46;
const B_D099B0: [u8; 125] = [0x51, 0xDB, 0x05, 0x1C, 0xDC, 0x2F, 0x02, 0xDA, 0x35, 0x20, 0xDC, 0x2F, 0x02, 0xDC, 0x1D, 0x80, 0xC0, 0xE5, 0x00, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x04, 0xB0, 0x01, 0xEB, 0x02, 0x32, 0xC0, 0xF6, 0xD8, 0x56, 0x1B, 0xC0, 0x25, 0xF0, 0x00, 0x00, 0x00, 0x05, 0xE0, 0x01, 0x00, 0x00, 0x89, 0x44, 0x24, 0x04, 0xDB, 0x44, 0x24, 0x04, 0x8D, 0x70, 0xFF, 0xD8, 0x0D, 0x28, 0xA3, 0x52, 0x02, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0xEE, 0xD9, 0x44, 0x24, 0x04, 0xD8, 0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x01, 0x75, 0x14, 0xDC, 0x05, 0x70, 0xBF, 0xE5, 0x00, 0xE8, 0x30, 0x67, 0x09, 0x00, 0x8B, 0xC8, 0x8B, 0xC6, 0x2B, 0xC1, 0x5E, 0x59, 0xC3, 0xDC, 0x25, 0x70, 0xBF, 0xE5, 0x00, 0xE8, 0x1C, 0x67, 0x09, 0x00, 0x8B, 0xC8, 0x8B, 0xC6, 0x2B, 0xC1, 0x5E, 0x59, 0xC3];
const IDX_D09AA0: usize = 47;
const B_D09AA0: [u8; 125] = [0x51, 0xDB, 0x05, 0x1C, 0xDC, 0x2F, 0x02, 0xDA, 0x35, 0x20, 0xDC, 0x2F, 0x02, 0xDC, 0x1D, 0x80, 0xC0, 0xE5, 0x00, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x04, 0xB0, 0x01, 0xEB, 0x02, 0x32, 0xC0, 0xF6, 0xD8, 0x56, 0x1B, 0xC0, 0x25, 0x80, 0x02, 0x00, 0x00, 0x05, 0x80, 0x02, 0x00, 0x00, 0x89, 0x44, 0x24, 0x04, 0xDB, 0x44, 0x24, 0x04, 0x8D, 0x70, 0xFF, 0xD8, 0x0D, 0x24, 0xA3, 0x52, 0x02, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0xEE, 0xD9, 0x44, 0x24, 0x04, 0xD8, 0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x01, 0x75, 0x14, 0xDC, 0x05, 0x70, 0xBF, 0xE5, 0x00, 0xE8, 0x40, 0x66, 0x09, 0x00, 0x8B, 0xC8, 0x8B, 0xC6, 0x2B, 0xC1, 0x5E, 0x59, 0xC3, 0xDC, 0x25, 0x70, 0xBF, 0xE5, 0x00, 0xE8, 0x2C, 0x66, 0x09, 0x00, 0x8B, 0xC8, 0x8B, 0xC6, 0x2B, 0xC1, 0x5E, 0x59, 0xC3];
const IDX_D09A30: usize = 48;
const B_D09A30: [u8; 105] = [0x51, 0xDB, 0x05, 0x1C, 0xDC, 0x2F, 0x02, 0xDA, 0x35, 0x20, 0xDC, 0x2F, 0x02, 0xDC, 0x1D, 0x80, 0xC0, 0xE5, 0x00, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x04, 0xB0, 0x01, 0xEB, 0x02, 0x32, 0xC0, 0xF6, 0xD8, 0x1B, 0xC0, 0x25, 0xF0, 0x00, 0x00, 0x00, 0x05, 0xE0, 0x01, 0x00, 0x00, 0x89, 0x04, 0x24, 0xDB, 0x04, 0x24, 0xD8, 0x0D, 0x28, 0xA3, 0x52, 0x02, 0xD9, 0x1C, 0x24, 0xD9, 0xEE, 0xD9, 0x04, 0x24, 0xD8, 0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x01, 0x75, 0x0E, 0xDC, 0x05, 0x70, 0xBF, 0xE5, 0x00, 0x83, 0xC4, 0x04, 0xE9, 0xB5, 0x66, 0x09, 0x00, 0xDC, 0x25, 0x70, 0xBF, 0xE5, 0x00, 0x83, 0xC4, 0x04, 0xE9, 0xA7, 0x66, 0x09, 0x00];
const IDX_A28640: usize = 49;
const B_A28640: [u8; 119] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x51, 0x56, 0x8B, 0x75, 0x08, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x01, 0x7C, 0x05, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xF7, 0xD8, 0x8B, 0xCE, 0xE8, 0xE9, 0x3B, 0x2B, 0x00, 0xE8, 0x0A, 0x7B, 0x37, 0x00, 0x3C, 0xFF, 0x74, 0x07, 0x8B, 0xC8, 0xC1, 0xE9, 0x08, 0x75, 0x04, 0x32, 0xC9, 0xEB, 0x1B, 0x0F, 0xB6, 0xC0, 0x69, 0xC0, 0x9C, 0x01, 0x00, 0x00, 0x3B, 0x88, 0xAC, 0xB9, 0xEE, 0x00, 0x75, 0xEB, 0x83, 0xB8, 0xF8, 0xB8, 0xEE, 0x00, 0xFF, 0x0F, 0x95, 0xC1, 0x8B, 0x46, 0x08, 0x33, 0xD2, 0x84, 0xC9, 0x0F, 0x95, 0xC2, 0xC7, 0x00, 0x01, 0x00, 0x00, 0x00, 0x89, 0x50, 0x08, 0x83, 0x46, 0x08, 0x10, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0x8B, 0xE5, 0x5D, 0xC3];
const IDX_4AA840: usize = 50;
const B_4AA840: [u8; 141] = [0x51, 0x56, 0x8B, 0xF0, 0x57, 0x56, 0xE8, 0x05, 0xE0, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x56, 0xE8, 0x3C, 0xE8, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x56, 0xE8, 0x33, 0xBE, 0x17, 0x00, 0x83, 0xC4, 0x04, 0x56, 0xE8, 0xBA, 0x35, 0x56, 0x00, 0x83, 0xC4, 0x04, 0x56, 0xE8, 0xD1, 0xE5, 0x5A, 0x00, 0x83, 0xC4, 0x04, 0x56, 0xE8, 0x38, 0x30, 0x55, 0x00, 0x83, 0xC4, 0x04, 0xE8, 0x10, 0xA3, 0x0A, 0x00, 0x56, 0xE8, 0x3A, 0xA9, 0x54, 0x00, 0x83, 0xC4, 0x04, 0xE8, 0x52, 0x97, 0x46, 0x00, 0xE8, 0x1D, 0xE5, 0x49, 0x00, 0x8A, 0x46, 0x1C, 0xA8, 0x01, 0x75, 0x0C, 0x0C, 0x04, 0x8B, 0xFE, 0x88, 0x46, 0x1C, 0xE8, 0x4A, 0xEB, 0xFF, 0xFF, 0xA1, 0x00, 0x6C, 0xE9, 0x00, 0x0F, 0xB7, 0x7E, 0x08, 0x6B, 0xC0, 0x6C, 0x05, 0x10, 0x6C, 0xE9, 0x00, 0x8B, 0x40, 0x58, 0x85, 0xC0, 0x74, 0x06, 0x57, 0xFF, 0xD0, 0x83, 0xC4, 0x04, 0xE8, 0x17, 0x9E, 0x15, 0x00, 0x5F, 0x5E, 0x59, 0xC3];
const IDX_D19FA0: usize = 51;
const B_D19FA0: [u8; 124] = [0x83, 0xC0, 0xFF, 0x83, 0xF8, 0x03, 0xC7, 0x04, 0x95, 0xA8, 0x4A, 0xE8, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x77, 0x68, 0x83, 0xFA, 0x14, 0x73, 0x63, 0x8B, 0xC2, 0x56, 0xC1, 0xE0, 0x06, 0xBE, 0x01, 0x00, 0x00, 0x00, 0x39, 0xB0, 0xF4, 0x52, 0x2F, 0x02, 0x74, 0x22, 0x8B, 0x0D, 0xF8, 0x62, 0x3D, 0x03, 0x89, 0xB0, 0xF4, 0x52, 0x2F, 0x02, 0xC7, 0x01, 0x13, 0x00, 0x00, 0x00, 0x89, 0x51, 0x04, 0x89, 0x71, 0x08, 0x89, 0x71, 0x0C, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x10, 0x39, 0xB0, 0xF8, 0x52, 0x2F, 0x02, 0x74, 0x25, 0x89, 0xB0, 0xF8, 0x52, 0x2F, 0x02, 0xA1, 0xF8, 0x62, 0x3D, 0x03, 0xC7, 0x00, 0x13, 0x00, 0x00, 0x00, 0x89, 0x50, 0x04, 0xC7, 0x40, 0x08, 0x02, 0x00, 0x00, 0x00, 0x89, 0x70, 0x0C, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x10, 0x5E, 0xC3];
const IDX_D199B0: usize = 52;
const B_D199B0: [u8; 38] = [0x51, 0x8B, 0x44, 0x24, 0x08, 0x56, 0x8B, 0x70, 0x04, 0x8B, 0x46, 0x2C, 0x83, 0xC6, 0x28, 0x85, 0xC0, 0x74, 0x09, 0x50, 0xE8, 0x07, 0x64, 0x00, 0x00, 0x83, 0xC4, 0x04, 0xC7, 0x46, 0x04, 0x00, 0x00, 0x00, 0x00, 0x5E, 0x59, 0xC3];
const IDX_D0A050: usize = 53;
const B_D0A050: [u8; 218] = [0x64, 0xA1, 0x2C, 0x00, 0x00, 0x00, 0x8B, 0x00, 0x80, 0x78, 0x5C, 0x00, 0x53, 0x8B, 0x5C, 0x24, 0x08, 0x55, 0x56, 0x57, 0x75, 0x10, 0x81, 0x78, 0x60, 0xA0, 0x26, 0xEC, 0x00, 0x75, 0x07, 0xB8, 0x10, 0x26, 0xEC, 0x00, 0xEB, 0x03, 0x8B, 0x40, 0x60, 0x8B, 0x48, 0x08, 0x8B, 0x70, 0x18, 0x8B, 0x50, 0x10, 0x8B, 0x78, 0x1C, 0x8B, 0x03, 0x03, 0xF1, 0x03, 0xFA, 0x3B, 0xC6, 0x0F, 0x8F, 0x90, 0x00, 0x00, 0x00, 0x8B, 0x6C, 0x24, 0x1C, 0x8B, 0x6D, 0x00, 0x03, 0xE8, 0x0F, 0x88, 0x81, 0x00, 0x00, 0x00, 0x8B, 0x44, 0x24, 0x18, 0x8B, 0x00, 0x3B, 0xC7, 0x7F, 0x77, 0x8B, 0x6C, 0x24, 0x20, 0x8B, 0x6D, 0x00, 0x03, 0xE8, 0x78, 0x6C, 0x8B, 0x03, 0x8B, 0x6C, 0x24, 0x18, 0x03, 0xC1, 0x89, 0x03, 0x01, 0x55, 0x00, 0x8B, 0x03, 0x3B, 0xC1, 0x7D, 0x0F, 0x8B, 0x6C, 0x24, 0x1C, 0x2B, 0xC1, 0x01, 0x45, 0x00, 0x8B, 0x6C, 0x24, 0x18, 0x89, 0x0B, 0x8B, 0x45, 0x00, 0x3B, 0xC2, 0x7D, 0x0B, 0x8B, 0x4C, 0x24, 0x20, 0x2B, 0xC2, 0x01, 0x01, 0x89, 0x55, 0x00, 0x8B, 0x4C, 0x24, 0x1C, 0x8B, 0x11, 0x8B, 0x03, 0x8B, 0x4D, 0x00, 0x8B, 0x5C, 0x24, 0x20, 0x03, 0x0B, 0x03, 0xC2, 0x3B, 0xC6, 0x7E, 0x0C, 0x2B, 0xD0, 0x8B, 0x44, 0x24, 0x1C, 0x8D, 0x54, 0x32, 0x01, 0x89, 0x10, 0x3B, 0xCF, 0x7E, 0x07, 0x2B, 0xF9, 0x83, 0xC7, 0x01, 0x01, 0x3B, 0x5F, 0x5E, 0x5D, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5B, 0xC3, 0x5F, 0x5E, 0x5D, 0x33, 0xC0, 0x5B, 0xC3];
const IDX_D58FF0: usize = 54;
const B_D58FF0: [u8; 102] = [0x51, 0x57, 0x8B, 0xBE, 0xB8, 0x00, 0x00, 0x00, 0x33, 0xC9, 0x3B, 0xF9, 0x74, 0x0E, 0x8A, 0x47, 0x26, 0xC0, 0xE8, 0x02, 0x24, 0x03, 0x88, 0x44, 0x24, 0x07, 0x75, 0x47, 0x80, 0xBE, 0xD8, 0x00, 0x00, 0x00, 0x07, 0x74, 0x3E, 0x8B, 0x46, 0x08, 0x3B, 0xC1, 0x74, 0x37, 0x66, 0x89, 0x8E, 0xDA, 0x00, 0x00, 0x00, 0x66, 0x89, 0x8E, 0xDC, 0x00, 0x00, 0x00, 0xE8, 0xC1, 0xDF, 0x02, 0x00, 0x8B, 0x46, 0x08, 0x0F, 0xB6, 0x88, 0xC6, 0x02, 0x00, 0x00, 0x0F, 0xB6, 0xB8, 0xC7, 0x02, 0x00, 0x00, 0x51, 0x0F, 0xB6, 0x88, 0xC5, 0x02, 0x00, 0x00, 0x8D, 0x86, 0xD0, 0x00, 0x00, 0x00, 0xE8, 0x0D, 0x6A, 0xE5, 0xFF, 0x5F, 0x59, 0xC3];
const IDX_D1DEB0: usize = 55;
const B_D1DEB0: [u8; 146] = [0x64, 0xA1, 0x2C, 0x00, 0x00, 0x00, 0x8B, 0x00, 0x80, 0x78, 0x5C, 0x00, 0x75, 0x10, 0x81, 0x78, 0x60, 0xA0, 0x26, 0xEC, 0x00, 0x75, 0x07, 0xB8, 0x10, 0x26, 0xEC, 0x00, 0xEB, 0x03, 0x8B, 0x40, 0x60, 0x56, 0x57, 0x8B, 0x78, 0x38, 0x33, 0xF6, 0xE8, 0x93, 0x2E, 0x7B, 0xFF, 0x8B, 0x4C, 0x24, 0x0C, 0x8B, 0x41, 0x04, 0x25, 0x00, 0x0F, 0x00, 0x00, 0xF7, 0xD8, 0x1B, 0xC0, 0x83, 0xE0, 0x02, 0x85, 0xFF, 0x7D, 0x03, 0x83, 0xC0, 0x01, 0x8D, 0x34, 0xC5, 0x00, 0x00, 0x00, 0x00, 0x2B, 0xF0, 0x8B, 0x0C, 0xB5, 0xFC, 0x4A, 0xE8, 0x00, 0x3B, 0x0D, 0x0C, 0xA3, 0x52, 0x02, 0x8D, 0x34, 0xB5, 0xE8, 0x4A, 0xE8, 0x00, 0x74, 0x1C, 0x8B, 0x15, 0xF8, 0x62, 0x3D, 0x03, 0xC7, 0x02, 0x05, 0x00, 0x00, 0x00, 0x89, 0x4A, 0x04, 0x83, 0x05, 0xF8, 0x62, 0x3D, 0x03, 0x08, 0x89, 0x0D, 0x0C, 0xA3, 0x52, 0x02, 0xE8, 0x39, 0xB1, 0xFF, 0xFF, 0x8B, 0x46, 0x18, 0x5F, 0xA3, 0x30, 0x64, 0x2F, 0x02, 0x5E, 0xC3];
const IDX_A53060: usize = 56;
const B_A53060: [u8; 139] = [0x53, 0x8B, 0x5C, 0x24, 0x08, 0x55, 0x56, 0x57, 0x8B, 0xF0, 0x56, 0x8B, 0xF9, 0xE8, 0xAE, 0xD1, 0xF8, 0xFF, 0x8B, 0xE8, 0xA1, 0x14, 0x8C, 0x52, 0x02, 0x83, 0xC4, 0x04, 0x85, 0xC0, 0x74, 0x2A, 0x80, 0x3D, 0x56, 0x8B, 0x52, 0x02, 0x00, 0x74, 0x09, 0x80, 0x3D, 0x2B, 0x8B, 0x52, 0x02, 0x00, 0x74, 0x18, 0x80, 0xB8, 0xF8, 0x03, 0x00, 0x00, 0x00, 0x74, 0x0F, 0x8B, 0x06, 0x8B, 0x04, 0x87, 0x83, 0xF8, 0xFF, 0x74, 0x05, 0xE8, 0x76, 0x33, 0xFD, 0xFF, 0x85, 0xDB, 0x8B, 0x0E, 0xC7, 0x04, 0x8F, 0xFF, 0xFF, 0xFF, 0xFF, 0x74, 0x14, 0x80, 0x3B, 0x00, 0x74, 0x0F, 0x55, 0x53, 0xE8, 0xBD, 0x33, 0xFD, 0xFF, 0x8B, 0x16, 0x83, 0xC4, 0x08, 0x89, 0x04, 0x97, 0x8B, 0x36, 0x83, 0x3C, 0xB7, 0xFF, 0x0F, 0x95, 0xC0, 0x83, 0xC7, 0x58, 0x33, 0xC9, 0x50, 0x56, 0x57, 0xE8, 0x7F, 0x20, 0x00, 0x00, 0x83, 0xC4, 0x0C, 0x5F, 0x5E, 0x5D, 0x5B, 0xC2, 0x04, 0x00];
const IDX_A533A0: usize = 57;
const B_A533A0: [u8; 199] = [0x83, 0xEC, 0x20, 0x53, 0x8B, 0x5C, 0x24, 0x28, 0x55, 0x56, 0x57, 0x8B, 0xF8, 0xB8, 0x03, 0x00, 0x00, 0x00, 0x89, 0x44, 0x24, 0x28, 0x89, 0x44, 0x24, 0x2C, 0x8B, 0x07, 0x03, 0xC0, 0x8B, 0xF1, 0x8B, 0x0D, 0x14, 0x8C, 0x52, 0x02, 0x03, 0xC0, 0x85, 0xC9, 0xC7, 0x44, 0x24, 0x14, 0x0B, 0x00, 0x00, 0x00, 0xC7, 0x44, 0x24, 0x18, 0x11, 0x00, 0x00, 0x00, 0xC7, 0x44, 0x24, 0x1C, 0x09, 0x00, 0x00, 0x00, 0xC7, 0x44, 0x24, 0x20, 0x1B, 0x00, 0x00, 0x00, 0xC7, 0x44, 0x24, 0x24, 0x12, 0x00, 0x00, 0x00, 0x8B, 0x6C, 0x04, 0x14, 0x74, 0x28, 0x80, 0x3D, 0x56, 0x8B, 0x52, 0x02, 0x00, 0x74, 0x09, 0x80, 0x3D, 0x2B, 0x8B, 0x52, 0x02, 0x00, 0x74, 0x16, 0x80, 0xB9, 0xF8, 0x03, 0x00, 0x00, 0x00, 0x74, 0x0D, 0x8B, 0x04, 0x30, 0x83, 0xF8, 0xFF, 0x74, 0x05, 0xE8, 0x00, 0x30, 0xFD, 0xFF, 0x85, 0xDB, 0x8B, 0x07, 0xC7, 0x04, 0x86, 0xFF, 0xFF, 0xFF, 0xFF, 0x74, 0x14, 0x80, 0x3B, 0x00, 0x74, 0x0F, 0x55, 0x53, 0xE8, 0x47, 0x30, 0xFD, 0xFF, 0x8B, 0x0F, 0x83, 0xC4, 0x08, 0x89, 0x04, 0x8E, 0x8B, 0x3F, 0x83, 0x3C, 0xBE, 0xFF, 0xB9, 0x02, 0x00, 0x00, 0x00, 0x0F, 0x95, 0xC2, 0x83, 0xC6, 0x1C, 0x52, 0x57, 0x56, 0xE8, 0x06, 0x1D, 0x00, 0x00, 0x83, 0xC4, 0x0C, 0x5F, 0x5E, 0x5D, 0x5B, 0x83, 0xC4, 0x20, 0xC2, 0x04, 0x00];
const IDX_7C0500: usize = 58;
const B_7C0500: [u8; 220] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x83, 0xEC, 0x0C, 0x53, 0x8B, 0x5D, 0x08, 0x39, 0x1D, 0xD4, 0x03, 0x17, 0x02, 0x56, 0x0F, 0x94, 0x44, 0x24, 0x0F, 0x85, 0xDB, 0x57, 0x0F, 0x84, 0xB3, 0x00, 0x00, 0x00, 0x8B, 0x83, 0xB0, 0x13, 0x00, 0x00, 0x8B, 0x48, 0x10, 0x33, 0xF6, 0x39, 0x34, 0x8D, 0x28, 0xC8, 0xFA, 0x01, 0x89, 0x4C, 0x24, 0x14, 0x7E, 0x6E, 0x8B, 0xF9, 0x69, 0xFF, 0x20, 0x17, 0x00, 0x00, 0x81, 0xC7, 0x68, 0xC8, 0xFA, 0x01, 0xEB, 0x06, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x17, 0x0F, 0xBE, 0x42, 0x15, 0x83, 0xF8, 0x2B, 0x77, 0x0E, 0x0F, 0xB6, 0x90, 0xE4, 0x05, 0x7C, 0x00, 0xFF, 0x24, 0x95, 0xDC, 0x05, 0x7C, 0x00, 0x83, 0xF8, 0x2C, 0x7C, 0x05, 0x83, 0xF8, 0x30, 0x7E, 0x26, 0x83, 0xF8, 0x31, 0x7C, 0x05, 0x83, 0xF8, 0x48, 0x7E, 0x1C, 0x8B, 0x83, 0xB0, 0x13, 0x00, 0x00, 0x6A, 0x01, 0x56, 0x50, 0xE8, 0x74, 0x1A, 0x00, 0x00, 0x8B, 0x4C, 0x24, 0x20, 0x83, 0xC4, 0x0C, 0x83, 0xEE, 0x01, 0x83, 0xEF, 0x50, 0x83, 0xC6, 0x01, 0x83, 0xC7, 0x50, 0x3B, 0x34, 0x8D, 0x28, 0xC8, 0xFA, 0x01, 0x7C, 0xA8, 0x8B, 0x83, 0xB0, 0x13, 0x00, 0x00, 0xE8, 0x8D, 0xE8, 0xFF, 0xFF, 0x8B, 0x8B, 0xB0, 0x13, 0x00, 0x00, 0x6A, 0x00, 0x51, 0xE8, 0x8F, 0xEF, 0xFF, 0xFF, 0x83, 0xC4, 0x08, 0x80, 0x7C, 0x24, 0x13, 0x00, 0x74, 0x0A, 0x6A, 0x01, 0xE8, 0xEE, 0x87, 0x22, 0x00, 0x83, 0xC4, 0x04, 0x5F, 0x5E, 0x5B, 0x8B, 0xE5, 0x5D, 0xC3];
const IDX_7C03E0: usize = 59;
const B_7C03E0: [u8; 222] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x83, 0xEC, 0x0C, 0x53, 0x8B, 0x5D, 0x08, 0x39, 0x1D, 0xD4, 0x03, 0x17, 0x02, 0x56, 0x0F, 0x94, 0x44, 0x24, 0x0F, 0x85, 0xDB, 0x57, 0x0F, 0x84, 0xB5, 0x00, 0x00, 0x00, 0x8B, 0x83, 0xB0, 0x13, 0x00, 0x00, 0x8B, 0x78, 0x10, 0x33, 0xF6, 0x39, 0x34, 0xBD, 0x28, 0xC8, 0xFA, 0x01, 0x89, 0x7C, 0x24, 0x14, 0x7E, 0x70, 0x69, 0xFF, 0x20, 0x17, 0x00, 0x00, 0x81, 0xC7, 0x68, 0xC8, 0xFA, 0x01, 0x8B, 0x0F, 0x8A, 0x49, 0x15, 0x0F, 0xBE, 0xC1, 0x83, 0xF8, 0x2B, 0x77, 0x0E, 0x0F, 0xB6, 0x90, 0xC8, 0x04, 0x7C, 0x00, 0xFF, 0x24, 0x95, 0xC0, 0x04, 0x7C, 0x00, 0x83, 0xF8, 0x2C, 0x7C, 0x05, 0x83, 0xF8, 0x30, 0x7E, 0x2C, 0x83, 0xF8, 0x31, 0x7C, 0x05, 0x83, 0xF8, 0x48, 0x7E, 0x22, 0x80, 0xF9, 0x10, 0x74, 0x1D, 0x80, 0xF9, 0x11, 0x74, 0x18, 0x8B, 0x83, 0xB0, 0x13, 0x00, 0x00, 0x6A, 0x01, 0x56, 0x50, 0xE8, 0x92, 0x1B, 0x00, 0x00, 0x83, 0xC4, 0x0C, 0x83, 0xEE, 0x01, 0x83, 0xEF, 0x50, 0x8B, 0x4C, 0x24, 0x14, 0x83, 0xC6, 0x01, 0x83, 0xC7, 0x50, 0x3B, 0x34, 0x8D, 0x28, 0xC8, 0xFA, 0x01, 0x7C, 0x9C, 0x8B, 0x83, 0xB0, 0x13, 0x00, 0x00, 0xE8, 0xAB, 0xE9, 0xFF, 0xFF, 0x8B, 0x93, 0xB0, 0x13, 0x00, 0x00, 0x6A, 0x00, 0x52, 0xE8, 0xAD, 0xF0, 0xFF, 0xFF, 0x83, 0xC4, 0x08, 0x80, 0x7C, 0x24, 0x13, 0x00, 0x74, 0x0A, 0x6A, 0x01, 0xE8, 0x0C, 0x89, 0x22, 0x00, 0x83, 0xC4, 0x04, 0x5F, 0x5E, 0x5B, 0x8B, 0xE5, 0x5D, 0xC3];
const COUNT: usize = 60;
static CNT: [AtomicU32; 60] = [const { AtomicU32::new(0) }; 60];

static PORTS: [Port; 60] = [
    Port { name: "crib_entry_find_by_field_64_eax_edi", addr: 0x00545500, body: &B_545500, thunk: t_545500 },
    Port { name: "object_watch_node_move_to_list_eax", addr: 0x00683BC0, body: &B_683BC0, thunk: t_683bc0 },
    Port { name: "object_watch_list_find_by_id_dx", addr: 0x00683D20, body: &B_683D20, thunk: t_683d20 },
    Port { name: "pcu_item_index_from_ptr_eax", addr: 0x007C58D0, body: &B_7C58D0, thunk: t_7c58d0 },
    Port { name: "inventory_find_slot_with_item_eax_esi", addr: 0x009887B0, body: &B_9887B0, thunk: t_9887b0 },
    Port { name: "player_vehicle_reset_2529771_set_timer_e9a6b0", addr: 0x009E35D0, body: &B_9E35D0, thunk: t_9e35d0 },
    Port { name: "pcu_slot_range_contains_esi_edx", addr: 0x009E9AA0, body: &B_9E9AA0, thunk: t_9e9aa0 },
    Port { name: "store_chain_find_by_key_ecx", addr: 0x009F2B90, body: &B_9F2B90, thunk: t_9f2b90 },
    Port { name: "cash_times_100_clamp_store", addr: 0x00970C30, body: &B_970C30, thunk: t_970c30 },
    Port { name: "streaming_chunk_entry_find_by_id_esi", addr: 0x00A7A340, body: &B_A7A340, thunk: t_a7a340 },
    Port { name: "gfx_ring_read_24", addr: 0x00BD5670, body: &B_BD5670, thunk: t_bd5670 },
    Port { name: "gfx_cmd_read_u32_c", addr: 0x00BD56A0, body: &B_BD56A0, thunk: t_bd56a0 },
    Port { name: "font_lookup", addr: 0x00C15CF0, body: &B_C15CF0, thunk: t_c15cf0 },
    Port { name: "glares_release_occlusion_queries", addr: 0x004C60B0, body: &B_4C60B0, thunk: t_4c60b0 },
    Port { name: "glares_init_reset", addr: 0x004C7510, body: &B_4C7510, thunk: t_4c7510 },
    Port { name: "city_cull_chunks_split_job", addr: 0x004B64F0, body: &B_4B64F0, thunk: t_4b64f0 },
    Port { name: "city_instances_job_a", addr: 0x004B6550, body: &B_4B6550, thunk: t_4b6550 },
    Port { name: "render_shadow_list_add_ecx_stack", addr: 0x005285C0, body: &B_5285C0, thunk: t_5285c0 },
    Port { name: "trigger_release_handle_17c_esi", addr: 0x00A6BCB0, body: &B_A6BCB0, thunk: t_a6bcb0 },
    Port { name: "render_mesh_slot_ready_eax", addr: 0x00D078E0, body: &B_D078E0, thunk: t_d078e0 },
    Port { name: "trigger_armed_remove", addr: 0x00A6CF10, body: &B_A6CF10, thunk: t_a6cf10 },
    Port { name: "player_restore_saved_weapon_slot", addr: 0x00782E10, body: &B_782E10, thunk: t_782e10 },
    Port { name: "render_views_test_bounds", addr: 0x00524550, body: &B_524550, thunk: t_524550 },
    Port { name: "shadow_bounds_list_add", addr: 0x00536310, body: &B_536310, thunk: t_536310 },
    Port { name: "gfx_queue_call_79edf0", addr: 0x00CF90E0, body: &B_CF90E0, thunk: t_cf90e0 },
    Port { name: "gfx_apply_gamma", addr: 0x00D14770, body: &B_D14770, thunk: t_d14770 },
    Port { name: "render_thread_init_pools", addr: 0x00D14CB0, body: &B_D14CB0, thunk: t_d14cb0 },
    Port { name: "gfx_2d_c_flush", addr: 0x00D1E590, body: &B_D1E590, thunk: t_d1e590 },
    Port { name: "level_objects_render_collect", addr: 0x009FA9E0, body: &B_9FA9E0, thunk: t_9fa9e0 },
    Port { name: "crib_purchase_triggers_set", addr: 0x00549C90, body: &B_549C90, thunk: t_549c90 },
    Port { name: "random_obj_set_name_handle_a4", addr: 0x006A69F0, body: &B_6A69F0, thunk: t_6a69f0 },
    Port { name: "random_obj_set_name_handle_a8", addr: 0x006A6A40, body: &B_6A6A40, thunk: t_6a6a40 },
    Port { name: "random_obj_set_name_handle_ac", addr: 0x006A6A90, body: &B_6A6A90, thunk: t_6a6a90 },
    Port { name: "random_obj_set_name_handle_b0", addr: 0x006A6AE0, body: &B_6A6AE0, thunk: t_6a6ae0 },
    Port { name: "unlockable_key_find_or_invalid_eax_edi", addr: 0x006BCD20, body: &B_6BCD20, thunk: t_6bcd20 },
    Port { name: "pcr_region_index_by_name_eax", addr: 0x007DAC90, body: &B_7DAC90, thunk: t_7dac90 },
    Port { name: "player_hit_points_set_to_field_1120", addr: 0x009DF230, body: &B_9DF230, thunk: t_9df230 },
    Port { name: "city_batch_begin", addr: 0x004B6830, body: &B_4B6830, thunk: t_4b6830 },
    Port { name: "chunk_section_04_render_items", addr: 0x004ADF20, body: &B_4ADF20, thunk: t_4adf20 },
    Port { name: "chunk_section_0c_path_tree", addr: 0x004AE320, body: &B_4AE320, thunk: t_4ae320 },
    Port { name: "chunk_section_02", addr: 0x004A35E0, body: &B_4A35E0, thunk: t_4a35e0 },
    Port { name: "rain_effects_load", addr: 0x004CF7B0, body: &B_4CF7B0, thunk: t_4cf7b0 },
    Port { name: "cheat_find_unlocked", addr: 0x00686510, body: &B_686510, thunk: t_686510 },
    Port { name: "customization_group_find_by_name_hash", addr: 0x007BB930, body: &B_7BB930, thunk: t_7bb930 },
    Port { name: "stats_corrupt_check", addr: 0x006B5810, body: &B_6B5810, thunk: t_6b5810 },
    Port { name: "pcu_can_create_outfit_impl", addr: 0x007C0610, body: &B_7C0610, thunk: t_7c0610 },
    Port { name: "gfx_height_mirror_scaled_252a328_to_int", addr: 0x00D099B0, body: &B_D099B0, thunk: t_d099b0 },
    Port { name: "gfx_width_mirror_scaled_252a324_to_int", addr: 0x00D09AA0, body: &B_D09AA0, thunk: t_d09aa0 },
    Port { name: "gfx_height_scaled_252a328_to_int", addr: 0x00D09A30, body: &B_D09A30, thunk: t_d09a30 },
    Port { name: "luafn_audio_is_playing", addr: 0x00A28640, body: &B_A28640, thunk: t_a28640 },
    Port { name: "chunk_ready_notify", addr: 0x004AA840, body: &B_4AA840, thunk: t_4aa840 },
    Port { name: "gfx_unbind_special_texture", addr: 0x00D19FA0, body: &B_D19FA0, thunk: t_d19fa0 },
    Port { name: "peg_texture_release", addr: 0x00D199B0, body: &B_D199B0, thunk: t_d199b0 },
    Port { name: "gfx_clip_rect_to_viewport", addr: 0x00D0A050, body: &B_D0A050, thunk: t_d0a050 },
    Port { name: "physics_body_wake", addr: 0x00D58FF0, body: &B_D58FF0, thunk: t_d58ff0 },
    Port { name: "gfx_2d_bind_material", addr: 0x00D1DEB0, body: &B_D1DEB0, thunk: t_d1deb0 },
    Port { name: "human_script_callback_set", addr: 0x00A53060, body: &B_A53060, thunk: t_a53060 },
    Port { name: "mover_script_callback_set", addr: 0x00A533A0, body: &B_A533A0, thunk: t_a533a0 },
    Port { name: "pcu_remove_clothing_impl", addr: 0x007C0500, body: &B_7C0500, thunk: t_7c0500 },
    Port { name: "pcu_remove_clothing_not_undergarments_impl", addr: 0x007C03E0, body: &B_7C03E0, thunk: t_7c03e0 },
];

/// Install this module's replacements (called from hooks::install_all).
pub fn install() {
    let mut ok = 0;
    for p in PORTS.iter() {
        if replace_pinned(p.name, p.addr, p.body, p.thunk as usize) {
            ok += 1;
        }
    }
    log(&format!("port_t5: replaced {ok}/{COUNT} with Rust"));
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
    format!("port_t5: {}", parts.join(", "))
}
