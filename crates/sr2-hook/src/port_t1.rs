//! Round 13 port module t1: small functions, each pinned to its whole original body. The shared judge is the acceptance test.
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
    idx: usize,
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

#[inline(always)]
fn out_all(s: &St, r: &mut Pushad) {
    r.eax = s.eax;
    r.ecx = s.ecx;
    r.edx = s.edx;
    r.ebx = s.ebx;
    r.esi = s.esi;
    r.edi = s.edi;
    r.ebp = s.ebp;
}

/// Framed thunk: `sub esp, FRAME` before `pushad`, so the original's locals sit at its own addresses (the
/// handler finds them at `r.esp`).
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

/// Like `port!` but with a framed thunk.
macro_rules! portf {
    ($idx:expr, $t:ident, $e:ident, $inner:ident, $ret:literal, $frame:literal) => {
        extern "C" fn $e(r: &mut Pushad, a: *const u32) {
            count($idx);
            unsafe { $inner(r, a) }
        }
        thunk_f!($t, $e, $ret, $frame);
    };
}

// 0x428E40 ai_groups_lists_init
unsafe fn i_428e40(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut ecx: u32 = 0;
        wd(0x00EE_186C, 0);
        wd(0x00EE_1868, 0);
        let mut eax: u32 = 0x00EE_1870;
        let mut edx: u32 = 13;
        loop {
            if ecx == 0 {
                wd(eax as usize, eax);
                wd(o(eax, 4), eax);
                ecx = eax;
            } else {
                let esi = rd(o(ecx, 4));
                wd(o(eax, 4), esi);
                wd(eax as usize, ecx);
                let esi = rd(o(ecx, 4));
                wd(esi as usize, eax);
                wd(o(ecx, 4), eax);
            }
            eax = eax.wrapping_add(0x1C);
            edx -= 1;
            if edx == 0 {
                break;
            }
        }
        wd(0x00EE_186C, ecx);
        r.eax = eax;
        r.ecx = ecx;
        r.edx = 0;
    }
}
port!(IDX_428E40, t_428e40, e_428e40, i_428e40, "ret");

// 0x433190 ai_order_record_init_eax_edx
unsafe fn i_433190(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let p = r.eax;
        wd(o(p, 4), 0);
        wd(p as usize, 0xFFFF_FFFF);
        wd(o(p, 8), rd(0x0252_A6D0));
        wd(o(p, 0xC), rd(0x0252_A6D4));
        wd(o(p, 0x10), rd(0x0252_A6D8));
        wd(o(p, 0x14), 0xFFFF_FFFF);
        wd(o(p, 0x18), 0xFFFF_FFFF);
        std::ptr::write_volatile(o(p, 0x20) as *mut u16, 0);
        let cl = (rb(o(p, 0x22)) & 0xFE) | 2;
        r.ecx = cl as u32;
        wb(o(p, 0x22), cl);
        r.edx = 0xFFFF_FFFF;
    }
}
port!(IDX_433190, t_433190, e_433190, i_433190, "ret");

// 0x452570 ai_scheduled_task_move_to_list_eax
unsafe fn i_452570(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let eax = r.eax;
        let mut ecx;
        let edx: u32;
        let mut skip = false;
        if rd(0x00EE_2C00) == eax {
            ecx = rd(eax as usize);
            if ecx == eax {
                wd(0x00EE_2C00, 0);
                skip = true;
            } else {
                wd(0x00EE_2C00, ecx);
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
        ecx = rd(0x00EE_2C04);
        wd(o(eax, 4), 0);
        wd(eax as usize, 0);
        if ecx == 0 {
            wd(eax as usize, eax);
            wd(o(eax, 4), eax);
            wd(0x00EE_2C04, eax);
            edx = 0;
        } else {
            edx = rd(o(ecx, 4));
            wd(o(eax, 4), edx);
            wd(eax as usize, ecx);
            let e2 = rd(o(ecx, 4));
            wd(e2 as usize, eax);
            wd(o(ecx, 4), eax);
        }
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(IDX_452570, t_452570, e_452570, i_452570, "ret");

// 0x45DA00 ai_vehicle_records_lists_init
unsafe fn i_45da00(r: &mut Pushad, _a: *const u32) {
    unsafe {
        wd(0x0253_F060, 0x0253_F088);
        wd(0x0253_F0B4, 0x0253_F088);
        wd(0x0253_F088, 0x0253_F0B0);
        wd(0x0253_F0DC, 0x0253_F0B0);
        wd(0x0253_F0B0, 0x0253_F0D8);
        wd(0x0253_F104, 0x0253_F0D8);
        wd(0x0253_F0D8, 0x0253_F100);
        wd(0x0253_F12C, 0x0253_F100);
        wd(0x00EE_331C, 0x0253_F060);
        wd(0x0253_F08C, 0x0253_F060);
        wd(0x0253_F100, 0x0253_F128);
        wd(0x0253_F154, 0x0253_F128);
        wd(0x0253_F178, 0x0253_F060);
        wd(0x00EE_3318, 0);
        wd(0x0253_F128, 0x0253_F150);
        wd(0x0253_F17C, 0x0253_F150);
        wd(0x0253_F150, 0x0253_F178);
        wd(0x0253_F064, 0x0253_F178);
        r.eax = 0x0253_F178;
        r.ecx = 0x0253_F150;
    }
}
port!(IDX_45DA00, t_45da00, e_45da00, i_45da00, "ret");

// 0x466010 audio_voice_set_volume_or_invalidate_edx_stack
unsafe fn i_466010(r: &mut Pushad, a: *const u32) {
    unsafe {
        let v = qn(arg(a, 0));
        let mut s = St::of(r);
        s.ecx = r.edx;
        cv(&mut s, 0x0048_0070, &[v], &bw(a, &[]));
        if (s.eax & 0xFF) == 0 {
            wd(s.edx as usize, 0xFF);
        }
        out_all(&s, r);
    }
}
port!(IDX_466010, t_466010, e_466010, i_466010, "ret");

// 0x4660F0 audio_voice_play_prepared_or_invalidate_esi_stack
unsafe fn i_4660f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let v = qn(arg(a, 0));
        let mut s = St::of(r);
        s.ecx = r.esi;
        cv(&mut s, 0x0048_0220, &[v], &bw(a, &[]));
        if (s.eax & 0xFF) == 0 {
            wd(s.esi as usize, 0xFF);
        }
        out_all(&s, r);
    }
}
port!(IDX_4660F0, t_4660f0, e_4660f0, i_4660f0, "ret");

/// Shared head of the voice-handle helpers: ECX = pointer to a handle (slot byte + generation).
/// Returns the slot offset (EAX) when the handle is live; EAX / ECX are set as on every exit path.
#[inline(always)]
unsafe fn voice_head(r: &mut Pushad) -> Option<u32> {
    unsafe {
        let al = rb(r.ecx as usize);
        r.eax = lo(r.eax, al as u32);
        if al == 0xFF {
            return None;
        }
        r.ecx = rd(r.ecx as usize) >> 8;
        if r.ecx == 0 {
            return None;
        }
        r.eax = (al as u32).wrapping_mul(0x19C);
        let e = r.eax as usize;
        if r.ecx != rd(e.wrapping_add(0x00EE_B9AC)) {
            return None;
        }
        if rd(e.wrapping_add(0x00EE_B8F8)) == 0xFFFF_FFFF {
            return None;
        }
        Some(r.eax)
    }
}

// 0x47FD90 audio_voice_handle_flags_to_2000_ecx
unsafe fn i_47fd90(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let Some(e) = voice_head(r) else { return };
        let e = e as usize;
        if rb(e.wrapping_add(0x00EE_BA8E)) & 0x40 != 0 {
            return;
        }
        if rb(e.wrapping_add(0x00EE_BA8C)) & 1 != 0 {
            return;
        }
        let cx = rw(e.wrapping_add(0x00EE_BA90));
        let cx = (cx & 0xBFFF) | 0x2000;
        r.ecx = (r.ecx & 0xFFFF_0000) | cx as u32;
        std::ptr::write_volatile(e.wrapping_add(0x00EE_BA90) as *mut u16, cx);
    }
}
port!(IDX_47FD90, t_47fd90, e_47fd90, i_47fd90, "ret");

// 0x47FDF0 audio_voice_handle_flags_to_4000_ecx
unsafe fn i_47fdf0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let Some(e) = voice_head(r) else { return };
        let e = e as usize;
        if (rd(0x0252_6B44) as i32) > 0 {
            return;
        }
        if rb(e.wrapping_add(0x00EE_BA8E)) & 0x40 == 0 {
            return;
        }
        let cx = rw(e.wrapping_add(0x00EE_BA90));
        let cx = (cx & 0xDFFF) | 0x4000;
        r.ecx = (r.ecx & 0xFFFF_0000) | cx as u32;
        std::ptr::write_volatile(e.wrapping_add(0x00EE_BA90) as *mut u16, cx);
    }
}
port!(IDX_47FDF0, t_47fdf0, e_47fdf0, i_47fdf0, "ret");

// 0x47FEB0 audio_voice_stop
unsafe fn i_47feb0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let Some(e) = voice_head(r) else { return };
        let e = e as usize;
        if rb(e.wrapping_add(0x00EE_BA8E)) & 0x80 != 0 {
            return;
        }
        let ecx = rw(e.wrapping_add(0x00EE_BA90)) as u32;
        r.ecx = ecx;
        let edx = (ecx >> 1) | ecx;
        r.edx = edx;
        if edx & 0x800 != 0 {
            return;
        }
        r.ecx = ecx | 0x400;
        let p = e.wrapping_add(0x00EE_BA8C) as *mut u16;
        std::ptr::write_volatile(p, std::ptr::read_volatile(p) & 0xFF7F);
        std::ptr::write_volatile(e.wrapping_add(0x00EE_BA90) as *mut u16, (ecx | 0x400) as u16);
    }
}
port!(IDX_47FEB0, t_47feb0, e_47feb0, i_47feb0, "ret");

// 0x47FF10 audio_voice_slot_mark_fade_esi
unsafe fn i_47ff10(r: &mut Pushad, _a: *const u32) {
    unsafe {
        if r.esi == 0 {
            return;
        }
        let mut edx: u32 = 0;
        let mut eax: u32 = 0;
        let mut ecx;
        loop {
            ecx = rd((eax as usize).wrapping_add(0x00EE_B9B8));
            if ecx != 0 && r.esi == ecx {
                break;
            }
            eax = eax.wrapping_add(0x19C);
            edx = edx.wrapping_add(1);
            if eax >= 0xCE00 {
                r.eax = eax;
                r.ecx = ecx;
                r.edx = edx;
                return;
            }
        }
        let edx = edx.wrapping_mul(0x19C).wrapping_add(0x00EE_B8F8);
        r.edx = edx;
        r.eax = eax;
        r.ecx = ecx;
        if edx == 0 {
            return;
        }
        if rb(o(edx, 0x196)) & 0x80 != 0 {
            return;
        }
        let eax = rw(o(edx, 0x198)) as u32;
        let ecx = (eax >> 1) | eax;
        r.eax = eax;
        r.ecx = ecx;
        if ecx & 0x800 != 0 {
            return;
        }
        let eax = eax | 0x400;
        r.eax = eax;
        let p = o(edx, 0x194) as *mut u16;
        std::ptr::write_volatile(p, std::ptr::read_volatile(p) & 0xFF7F);
        std::ptr::write_volatile(o(edx, 0x198) as *mut u16, eax as u16);
    }
}
port!(IDX_47FF10, t_47ff10, e_47ff10, i_47ff10, "ret");

// 0x6B0650 name_table_14519c0_set_value_by_name (EDI = name, stack: value)
unsafe fn i_6b0650(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (es, eb) = (r.esi, r.ebx);
        let val = arg(a, 0);
        let mut s = St::of(r);
        s.ebx = val;
        cv(&mut s, 0x006B_03B0, &[r.edi], &bw(a, &[eb]));
        if (s.eax as i32) >= 0 {
            s.eax <<= 4;
            wd(o(s.eax, 0x0145_19CC), s.ebx);
            out_all(&s, r);
            r.ebx = eb;
            return;
        }
        s.esi = rd(0x0252_7CDC);
        s.esi = (s.esi << 4).wrapping_add(0x0145_19C0);
        let (p, q) = (s.esi, s.edi);
        cv(&mut s, 0x00C9_90F0, &[p, q, 0xB], &bw(a, &[es, eb]));
        s.eax = rd(0x0252_7CDC);
        s.ecx = s.eax;
        wb(o(s.esi, 0xA), 0);
        s.ecx <<= 4;
        s.eax = s.eax.wrapping_add(1);
        wd(o(s.ecx, 0x0145_19CC), s.ebx);
        wd(0x0252_7CDC, s.eax);
        out_all(&s, r);
        r.esi = es;
        r.ebx = eb;
    }
}
port!(IDX_6B0650, t_6b0650, e_6b0650, i_6b0650, "ret");

const HASH_LOWER: usize = 0x00BD_CB30; // ECX = string, EAX = 0, stack: out pointer
const CRC32: usize = 0x00BD_CA30; // EAX = out pointer, EDX = 0, stack: string

// 0x465AB0 audio_find_id_by_name (ECX = name, stack: kind 0 / 1 / 2); a local at the entry ESP - 4
unsafe fn i_465ab0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let slot = r.esp as usize;
        wd(slot, r.ecx);
        let mut s = St::of(r);
        s.eax = 0;
        cv(&mut s, HASH_LOWER, &[slot as u32], &bw(a, &[r.ecx]));
        let mode = arg(a, 0);
        s.ecx = mode;
        s.edx = s.eax;
        let below = bw(a, &[rd(slot)]);
        let f = match mode {
            0 => 0x0047_9A50,
            1 => 0x0047_AFB0,
            2 => 0x0047_A2B0,
            _ => {
                let ecx = r.ecx;
                out_all(&s, r);
                r.ecx = ecx;
                r.eax = 0xFFFF;
                return;
            }
        };
        s.ecx = 0;
        cv(&mut s, f, &[], &below);
        let ecx = r.ecx;
        out_all(&s, r);
        r.ecx = ecx;
        r.eax = s.eax & 0xFFFF;
    }
}
portf!(IDX_465AB0, t_465ab0, e_465ab0, i_465ab0, "ret", 4);

// 0x46F0F0 audio_ear_ring_init
unsafe fn i_46f0f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let slot = r.esp as usize;
        wd(slot, r.ecx);
        let mut s = St::of(r);
        s.eax = 0;
        s.ecx = 0x00DD_8200;
        cv(&mut s, HASH_LOWER, &[slot as u32], &bw(a, &[r.ecx]));
        s.edx = s.eax;
        cv(&mut s, 0x0047_9A50, &[], &bw(a, &[rd(slot)]));
        wd(0x00EE_3550, 0);
        std::ptr::write_volatile(0x00E9_9C40 as *mut u16, s.eax as u16);
        let ecx = r.ecx;
        out_all(&s, r);
        r.ecx = ecx;
    }
}
portf!(IDX_46F0F0, t_46f0f0, e_46f0f0, i_46f0f0, "ret", 4);

// 0x488390 foley_engine_modifier_find_by_name (ECX = name)
unsafe fn i_488390(r: &mut Pushad, a: *const u32) {
    unsafe {
        let base = r.esp as usize; // entry ESP - 8: saved ESI, then the ECX slot
        wd(base, r.esi);
        wd(base + 4, r.ecx);
        let slot = base + 4;
        let mut s = St::of(r);
        s.eax = 0;
        cv(&mut s, HASH_LOWER, &[slot as u32], &bw(a, &[r.esi, r.ecx]));
        let cx = rw(0x0252_6B68) as u32;
        let (ecx, esi) = (r.ecx, r.esi);
        if cx == 0 {
            out_all(&s, r);
            r.ecx = ecx;
            r.esi = esi;
            r.eax = 0;
            return;
        }
        let edx = rd(slot);
        let mut eax: u32 = 0;
        loop {
            let e = rd(0x00F5_3058 + (eax & 0xFFFF) as usize * 4);
            if rd(e as usize) == edx {
                break;
            }
            eax = eax.wrapping_add(1);
            if (eax & 0xFFFF) >= cx {
                eax &= !0xFFFF;
                break;
            }
        }
        out_all(&s, r);
        r.ecx = ecx;
        r.esi = esi;
        r.edx = edx;
        r.eax = eax;
    }
}
portf!(IDX_488390, t_488390, e_488390, i_488390, "ret", 8);

// 0x491580 foley_collision_find_index_by_name_eax (EAX = name)
unsafe fn i_491580(r: &mut Pushad, a: *const u32) {
    unsafe {
        let base = r.esp as usize; // entry ESP - 16: the name argument, EDI, ESI, the ECX slot
        wd(base + 12, r.ecx);
        wd(base + 8, r.esi);
        wd(base + 4, r.edi);
        wd(base, r.eax);
        let slot = base + 12;
        let mut s = St::of(r);
        s.edx = 0;
        let name = r.eax;
        s.eax = slot as u32;
        cv(&mut s, CRC32, &[name], &bw(a, &[r.edi, r.esi, r.ecx]));
        let di = rw(0x0252_6BCC) as u32;
        let (ecx, esi, edi) = (r.ecx, r.esi, r.edi);
        if di == 0 {
            out_all(&s, r);
            r.ecx = ecx;
            r.esi = esi;
            r.edi = edi;
            r.eax = 0xFFFF;
            return;
        }
        let edx = rd(slot);
        let tab = rd(0x00F5_3898);
        let mut eax: u32 = 0;
        loop {
            let c = (eax & 0xFFFF).wrapping_mul(5);
            if edx == rd(o(tab, c.wrapping_mul(4))) {
                break;
            }
            eax = eax.wrapping_add(1);
            if (eax & 0xFFFF) >= di {
                eax |= 0xFFFF;
                break;
            }
        }
        out_all(&s, r);
        r.ecx = ecx;
        r.esi = esi;
        r.edi = edi;
        r.edx = edx;
        r.eax = eax;
    }
}
portf!(IDX_491580, t_491580, e_491580, i_491580, "ret", 16);

// 0x48B190 list_2526b84_contains_esi_edx
unsafe fn i_48b190(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let head = rd(0x0252_6B84);
        r.ecx = head;
        let mut eax = head;
        if head != 0 {
            loop {
                let edi = rw(o(eax, 0xC)) as u32;
                if edi == r.esi && rd(o(eax, 0x10)) == r.edx {
                    r.eax = lo(eax, 1);
                    return;
                }
                eax = rd(o(eax, 4));
                if eax == head || eax == 0 {
                    break;
                }
            }
        }
        r.eax = lo(eax, 0);
    }
}
port!(IDX_48B190, t_48b190, e_48b190, i_48b190, "ret");

// 0x49D3B0 camera_follow_snap_to_object (EAX = object)
unsafe fn i_49d3b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let obj = r.eax;
        wd(0x025F_5BB0, rd(o(obj, 0x44)));
        wd(0x025F_5BB4, rd(o(obj, 0x14)));
        wd(0x025F_5BB8, rd(o(obj, 0x18)));
        wd(0x025F_5BBC, rd(o(obj, 0x1C)));
        for i in 0..9usize {
            wd(0x025F_5BC0 + 4 * i, rd(o(obj, 0x20) + 4 * i));
        }
        let mut s = St::of(r);
        s.eax = rd(o(obj, 0x44));
        s.ecx = 0;
        s.edx = 2;
        s.esi = o(obj, 0x44) as u32;
        s.edi = 0x025F_5BE4;
        cv(&mut s, 0x0049_A6E0, &[0x19, 0x3F80_0000], &bw(a, &[r.edi, r.esi]));
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebx = s.ebx;
        r.ebp = s.ebp;
    }
}
port!(IDX_49D3B0, t_49d3b0, e_49d3b0, i_49d3b0, "ret");

// 0x4A1560 camera_free_mode_enter
unsafe fn i_4a1560(_r: &mut Pushad, _a: *const u32) {
    unsafe {
        wd(0x025F_5BA8, qn(rd(0x00E9_97DC)));
    }
}
port!(IDX_4A1560, t_4a1560, e_4a1560, i_4a1560, "ret");

/// Shared body of the two "distant entries clear" loops: stride 0x5C, first entry at +`first`.
#[inline(always)]
unsafe fn distant_clear(r: &mut Pushad, first: usize) {
    unsafe {
        let n = rd(0x0252_6C70);
        r.edx = 0;
        r.ecx = 0;
        if n == 0 {
            r.ecx = n;
            return;
        }
        let mut eax = rd(0x0252_6C74).wrapping_add(first as u32);
        for _ in 0..n {
            wd(eax as usize, 0);
            wd(o(eax, 0).wrapping_sub(4), 0);
            wd(o(eax, 4), 0);
            eax = eax.wrapping_add(0x5C);
        }
        r.eax = eax;
    }
}

// 0x4A7A50 distant_vehicles_entries_clear_fields
unsafe fn i_4a7a50(r: &mut Pushad, _a: *const u32) {
    unsafe { distant_clear(r, 0x48) }
}
port!(IDX_4A7A50, t_4a7a50, e_4a7a50, i_4a7a50, "ret");

// 0x4A7C60 distant_peds_entries_clear_fields
unsafe fn i_4a7c60(r: &mut Pushad, _a: *const u32) {
    unsafe { distant_clear(r, 0x54) }
}
port!(IDX_4A7C60, t_4a7c60, e_4a7c60, i_4a7c60, "ret");

// 0x53C570 activity_find_by_key_edx (EDX = pointer to the key)
unsafe fn i_53c570(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let ecx = rd(0x0140_8E8C);
        r.ecx = ecx;
        r.eax = 0;
        if ecx == 0 {
            return;
        }
        let edx = rd(r.edx as usize);
        r.edx = edx;
        let mut eax: u32 = 0;
        loop {
            let esi = rd(0x0140_90B0 + (eax as usize) * 4);
            if rd(o(esi, 0x12C)) == edx {
                r.eax = esi;
                return;
            }
            eax = eax.wrapping_add(1);
            if eax >= ecx {
                r.eax = 0;
                return;
            }
        }
    }
}
port!(IDX_53C570, t_53c570, e_53c570, i_53c570, "ret");

/// The two class constructors that differ only in the final vtable (ESI = this).
#[inline(always)]
unsafe fn info_ctor(r: &mut Pushad, a: *const u32, vt: u32) {
    unsafe {
        let this = r.esi;
        wd(this as usize, 0x00DE_86AC);
        let eax = rd(0x033D_630C);
        wd(o(this, 0x12C), eax);
        let mut s = St::of(r);
        s.eax = eax;
        s.ecx = this.wrapping_add(0x160);
        let p = s.ecx;
        cv(&mut s, 0x0040_2450, &[p, 4, 0xC, 0x0040_4A70], &bw(a, &[]));
        let edx = rd(0x033D_6308);
        wd(o(s.esi, 0x190), edx);
        wd(s.esi as usize, vt);
        s.edx = edx;
        s.eax = s.esi;
        out_all(&s, r);
    }
}

// 0x5778A0 heli_info::ctor
unsafe fn i_5778a0(r: &mut Pushad, a: *const u32) {
    unsafe { info_ctor(r, a, 0x00DE_945C) }
}
port!(IDX_5778A0, t_5778a0, e_5778a0, i_5778a0, "ret");

// 0x5B6BB0 sewage_info::ctor
unsafe fn i_5b6bb0(r: &mut Pushad, a: *const u32) {
    unsafe { info_ctor(r, a, 0x00DE_D4DC) }
}
port!(IDX_5B6BB0, t_5b6bb0, e_5b6bb0, i_5b6bb0, "ret");

// 0x5843B0 gang_fight_objective::vf5
unsafe fn i_5843b0(r: &mut Pushad, _a: *const u32) {
    r.eax = lo(r.eax, 0);
}
port!(IDX_5843B0, t_5843b0, e_5843b0, i_5843b0, "ret 4");

// 0x5E6CD0 demo_derby_unlock_console_commands_run (EAX = out struct, ESI = handle, ECX = value, stack: word)
unsafe fn i_5e6cd0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let esi = r.esi;
        let edi = r.ecx;
        if esi == 0 {
            return;
        }
        let slot = (((esi & 0xFFF) << 4) as usize) + 0x0214_9C64;
        let mut edx = rd(slot);
        r.ecx = slot as u32;
        r.edx = edx;
        if edx == 0 || rd(o(edx, 0x44)) != esi || rd(o(edx, 0x4C)) != 5 {
            return;
        }
        let a0 = arg(a, 0);
        let eax = r.eax;
        wd(eax as usize, 0);
        wd(o(eax, 4), 0);
        wd(o(eax, 8), edi);
        wd(o(eax, 0x14), esi);
        wd(o(eax, 0x18), a0);
        edx = rd(slot);
        let mut ecx: u32 = 0;
        if edx != 0 && rd(o(edx, 0x44)) == esi {
            ecx = ((rd(o(edx, 0x4C)) != 5) as u32).wrapping_sub(1) & edx;
        }
        ecx = rd(o(ecx, 0x8C28));
        wd(o(eax, 0x10), ecx);
        let mut e = rd(o(eax, 0x1C));
        let sh = (edi & 7) << 5;
        e = (e & 0xFFFF_FF1F) | sh | 0x1F;
        wd(o(eax, 0x1C), e);
        let mut e2 = rd(o(eax, 0x20));
        e2 = (e2 & 0xFFFF_FF1F) | sh | 0x1F;
        wd(o(eax, 0x20), e2);
        r.ecx = sh;
        r.edx = e2;
    }
}
port!(IDX_5E6CD0, t_5e6cd0, e_5e6cd0, i_5e6cd0, "ret 4");


#[inline(always)]
fn ad3(a: u32, b: u32, c: u32) -> usize {
    a.wrapping_add(b).wrapping_add(c) as usize
}

// 0x4810E0 audio_create_in_memory_wavebank (EAX = bank object)
unsafe fn i_4810e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (eb, es, ed) = (r.ebx, r.esi, r.edi);
        let below = bw(a, &[ed, es, eb]);
        let obj = r.eax;
        let mut s = St::of(r);
        let ecx0 = rd(0x00EF_8704);
        let idx = rd(0x0252_6B50);
        let off = idx << 5;
        let v160 = rd(o(obj, 0x160));
        wd(ad3(off, 0x10, ecx0) as usize, v160);
        let vt = rd(0x0277_3360);
        let f = rd(o(vt, 0x1C));
        s.eax = f;
        s.ecx = 0x0277_3360;
        s.edx = vt;
        s.ebx = idx;
        s.esi = off;
        s.edi = obj;
        cv(&mut s, f as usize, &[v160, 0x800], &below);
        let alloc = s.eax;
        s.ecx = rd(0x00EF_8704);
        wd(ad3(s.esi, 0x14, s.ecx) as usize, alloc);
        'ok: {
            if alloc == 0 {
                break 'ok;
            }
            let ed = s.edi;
            s.eax = rd(ad3(s.esi, 0x10, s.ecx) as usize);
            cv(&mut s, 0x00BF_E170, &[alloc, ed], &below);
            s.eax = rd(0x00EF_8704);
            s.ecx = rd(0x0252_6B48);
            s.edx = rd(s.ecx as usize);
            let ptr = ad3(s.esi, 0x18, s.eax) as u32;
            s.edi = rd(ad3(s.esi, 0x10, s.eax) as usize);
            let v14 = rd(ad3(s.esi, 0x14, s.eax) as usize);
            s.eax = v14;
            let this = s.ecx;
            s.ecx = rd(o(s.edx, 0x28));
            let size = s.edi;
            let f = s.ecx;
            cv(&mut s, f as usize, &[this, v14, size, 0, 0, ptr], &below);
            if (s.eax as i32) < 0 {
                break 'ok;
            }
            s.eax = s.ebx;
            cv(&mut s, 0x0048_1080, &[], &below);
            s.eax = lo(s.eax, 1);
            out_all(&s, r);
            r.ebx = eb;
            r.esi = es;
            r.edi = ed;
            return;
        }
        s.eax = lo(s.eax, 0);
        out_all(&s, r);
        r.ebx = eb;
        r.esi = es;
        r.edi = ed;
    }
}
port!(IDX_4810E0, t_4810e0, e_4810e0, i_4810e0, "ret");

// 0x481220 audio_create_soundbank (EAX = bank object)
unsafe fn i_481220(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (es, ed) = (r.esi, r.edi);
        let below = bw(a, &[ed, es]);
        let obj = r.eax;
        let mut s = St::of(r);
        let ecx0 = rd(0x00EF_8704);
        let idx = rd(0x0252_6B50);
        let off = idx << 5;
        let v160 = rd(o(obj, 0x160));
        wd(ad3(off, 4, ecx0) as usize, v160);
        let vt = rd(0x0277_33B8);
        let f = rd(o(vt, 0x1C));
        s.eax = f;
        s.ecx = 0x0277_33B8;
        s.edx = vt;
        s.esi = off;
        s.edi = obj;
        cv(&mut s, f as usize, &[v160, 4], &below);
        let alloc = s.eax;
        s.ecx = rd(0x00EF_8704);
        wd(ad3(s.esi, 8, s.ecx) as usize, alloc);
        'ok: {
            if alloc == 0 {
                break 'ok;
            }
            let ed2 = s.edi;
            s.eax = rd(ad3(s.esi, 4, s.ecx) as usize);
            cv(&mut s, 0x00BF_E170, &[alloc, ed2], &below);
            s.eax = rd(0x00EF_8704);
            s.ecx = rd(0x0252_6B48);
            s.edx = rd(s.ecx as usize);
            let ptr = ad3(s.esi, 0xC, s.eax) as u32;
            s.edi = rd(ad3(s.esi, 4, s.eax) as usize);
            let v8 = rd(ad3(s.esi, 8, s.eax) as usize);
            s.eax = v8;
            let this = s.ecx;
            s.ecx = rd(o(s.edx, 0x24));
            let size = s.edi;
            let f = s.ecx;
            cv(&mut s, f as usize, &[this, v8, size, 0, 0, ptr], &below);
            if (s.eax as i32) < 0 {
                break 'ok;
            }
            s.eax = lo(s.eax, 1);
            out_all(&s, r);
            r.esi = es;
            r.edi = ed;
            return;
        }
        s.eax = lo(s.eax, 0);
        out_all(&s, r);
        r.esi = es;
        r.edi = ed;
    }
}
port!(IDX_481220, t_481220, e_481220, i_481220, "ret");

/// One iteration group of the objective `start` loops: the registers are in `s`.
/// `hud_off` = offset of the hud id in the entry, `extra` = (EDI + 0x14 virtual call with arg 0) before the last call.
#[inline(always)]
unsafe fn obj_iter(s: &mut St, below: &[u32; 16], hud_off: u32, mode: u32, extra: bool) {
    unsafe {
        s.esi = rd(o(s.edi, hud_off));
        cv(s, 0x007A_2130, &[], below);
        s.ecx = rd(s.edi as usize);
        s.eax = rd(s.ecx as usize);
        s.edx = rd(o(s.eax, 0x34));
        let f = s.edx;
        cv(s, f as usize, &[3, 0], below);
        s.eax = rd(o(s.eax, 0x44));
        let e = s.eax;
        cv(s, 0x0092_D4B0, &[mode, e, 3, 0], below);
        if extra {
            s.ecx = rd(o(s.edi, 0x14));
            s.edx = rd(s.ecx as usize);
            s.eax = rd(o(s.edx, 0x20));
            let f = s.eax;
            cv(s, f as usize, &[0], below);
            s.ecx = rd(s.edi as usize);
            s.edx = rd(s.ecx as usize);
            s.eax = rd(o(s.edx, 0x20));
            let f = s.eax;
            cv(s, f as usize, &[0], below);
        }
    }
}

// 0x57D490 human_enemy_objective::start (ECX = this)
unsafe fn i_57d490(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        let (eb, ebp, es, ed) = (r.ebx, r.ebp, r.esi, r.edi);
        let this = r.ecx;
        let n = rd(o(this, 0x28));
        wb(o(this, 4), 1);
        wb(o(this, 0x98), 0);
        if n == 0 {
            return;
        }
        let mut s = St::of(r);
        s.ebp = this;
        s.ebx = 0;
        s.edi = o(this, 0x2C) as u32;
        loop {
            s.esi = rd(o(s.edi, 0x28));
            cv(&mut s, 0x007A_2130, &[], &below);
            s.ecx = rd(s.edi as usize);
            s.eax = rd(s.ecx as usize);
            s.edx = rd(o(s.eax, 0x34));
            let f = s.edx;
            cv(&mut s, f as usize, &[3, 0], &below);
            s.eax = rd(o(s.eax, 0x44));
            let e = s.eax;
            cv(&mut s, 0x0092_D4B0, &[1, e, 3, 0], &below);
            s.ebx = s.ebx.wrapping_add(1);
            s.edi = s.edi.wrapping_add(4);
            if s.ebx >= rd(o(s.ebp, 0x28)) {
                break;
            }
        }
        out_all(&s, r);
        r.ebx = eb;
        r.ebp = ebp;
        r.esi = es;
        r.edi = ed;
    }
}
port!(IDX_57D490, t_57d490, e_57d490, i_57d490, "ret");

// 0x57B030 convoy_kill_objective::start (ECX = this)
unsafe fn i_57b030(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        let (eb, ebp, es, ed) = (r.ebx, r.ebp, r.esi, r.edi);
        let this = r.ecx;
        let n = rd(o(this, 0x24));
        wb(o(this, 4), 1);
        wb(o(this, 0xE8), 0);
        if n == 0 {
            return;
        }
        let mut s = St::of(r);
        s.ebp = this;
        s.ebx = 0;
        s.edi = o(this, 0x50) as u32;
        loop {
            obj_iter(&mut s, &below, 0x44, 2, true);
            s.ebx = s.ebx.wrapping_add(1);
            s.edi = s.edi.wrapping_add(4);
            if s.ebx >= rd(o(s.ebp, 0x24)) {
                break;
            }
        }
        out_all(&s, r);
        r.ebx = eb;
        r.ebp = ebp;
        r.esi = es;
        r.edi = ed;
    }
}
port!(IDX_57B030, t_57b030, e_57b030, i_57b030, "ret");

// 0x582500 boat_kill_objective::start (ECX = this)
unsafe fn i_582500(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        let (eb, ebp, es, ed) = (r.ebx, r.ebp, r.esi, r.edi);
        let this = r.ecx;
        let n = rd(o(this, 0x24));
        wb(o(this, 4), 1);
        wb(o(this, 0xEC), 0);
        if n == 0 {
            wd(o(this, 0x24), 0);
            return;
        }
        let mut s = St::of(r);
        s.ebx = this;
        s.ebp = 0;
        s.edi = o(this, 0x50) as u32;
        loop {
            obj_iter(&mut s, &below, 0x44, 2, true);
            s.ebp = s.ebp.wrapping_add(1);
            s.edi = s.edi.wrapping_add(4);
            if s.ebp >= rd(o(s.ebx, 0x24)) {
                break;
            }
        }
        wd(o(s.ebx, 0x24), 0);
        out_all(&s, r);
        r.ebx = eb;
        r.ebp = ebp;
        r.esi = es;
        r.edi = ed;
    }
}
port!(IDX_582500, t_582500, e_582500, i_582500, "ret");

// 0x619BF0 stunt_drifting_diversion_type::update (ECX = this)
unsafe fn i_619bf0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let es = r.esi;
        let below = bw(a, &[es]);
        let this = r.ecx;
        let mut s = St::of(r);
        s.esi = this;
        if rb(o(this, 0x18)) != 0 {
            cv(&mut s, 0x0061_9D70, &[this], &below);
            out_all(&s, r);
            r.esi = es;
            return;
        }
        cv(&mut s, 0x0061_9C20, &[], &below);
        if (s.eax & 0xFF) != 0 {
            wd(o(s.esi, 0x28), 0);
            wb(o(s.esi, 0x18), 1);
        }
        out_all(&s, r);
        r.esi = es;
    }
}
port!(IDX_619BF0, t_619bf0, e_619bf0, i_619bf0, "ret");

// 0x62B420 diversion_taxi_robber_text (EAX = object)
unsafe fn i_62b420(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (es, ed) = (r.esi, r.edi);
        let below = bw(a, &[ed, es]);
        let obj = r.eax;
        let ecx = rd(o(obj, 0x94));
        let b = (ecx < rd(0x0140_BC74)) as u32;
        let cl = lo(ecx, b);
        let edx = rd(o(obj, 0x98));
        let below2 = edx < rd(0x0140_BC78);
        let (edi, esi) = if below2 {
            if b != 0 { (0x00DF_86D8, 0x00DF_87A8) } else { (0x00DF_87D8, 0x00DF_8888) }
        } else if b != 0 {
            (0x00DF_88A8, 0x00DF_8958)
        } else {
            r.ecx = cl;
            r.edx = edx;
            r.eax = 0;
            return;
        };
        let mut s = St::of(r);
        s.ecx = cl;
        s.edx = edx;
        s.edi = edi;
        s.esi = esi;
        cv(&mut s, 0x007F_49E0, &[], &below);
        out_all(&s, r);
        r.esi = es;
        r.edi = ed;
    }
}
port!(IDX_62B420, t_62b420, e_62b420, i_62b420, "ret");

// 0x687FB0 human_ai_set_hostile_force_flags_eax (EAX = human)
unsafe fn i_687fb0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let es = r.esi;
        let below = bw(a, &[es]);
        let human = r.eax;
        let flag = rd(0x027A_6A40) & 0x200 != 0;
        let mut s = St::of(r);
        s.esi = human;
        if !flag || human == 0 {
            return;
        }
        cv(&mut s, 0x0080_6720, &[], &below);
        if (s.eax & 0xFF) == 0 {
            out_all(&s, r);
            r.esi = es;
            return;
        }
        s.esi = s.esi.wrapping_add(0xF8);
        for (f, v) in [
            (0x0044_0060usize, 1u32),
            (0x0044_01A0, 1),
            (0x0044_02E0, 1),
            (0x0044_06A0, 0),
            (0x0044_0920, 1),
            (0x0044_0A60, 1),
        ] {
            let p = s.esi;
            cv(&mut s, f, &[p, v], &below);
        }
        out_all(&s, r);
        r.esi = es;
    }
}
port!(IDX_687FB0, t_687fb0, e_687fb0, i_687fb0, "ret");

// 0x638D60 whoring_diversion_type_info::set_enabled (ECX = this, stack: enabled byte)
unsafe fn i_638d60(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (es, eb, ed, ebp) = (r.esi, r.ebx, r.edi, r.ebp);
        let below = bw(a, &[es, eb, ed, ebp]);
        let this = r.ecx;
        let en = arg(a, 0) as u8;
        let mut s = St::of(r);
        s.edi = this;
        s.ebp = 0;
        let n = rd(o(this, 0x1A4));
        if n != 0 {
            s.ebx = o(this, 0x24) as u32;
            loop {
                let ecx = rd(s.ebx as usize);
                s.ecx = ecx;
                'next: {
                    if ecx == 0 {
                        break 'next;
                    }
                    let eax = rd((((ecx & 0xFFF) << 4) as usize) + 0x0214_9C64);
                    s.eax = eax;
                    if eax == 0 || rd(o(eax, 0x44)) != ecx || rd(o(eax, 0x4C)) != 7 {
                        break 'next;
                    }
                    if en != 0 {
                        s.esi = eax;
                        cv(&mut s, 0x00A6_BCE0, &[], &below);
                    } else {
                        cv(&mut s, 0x00A6_BD60, &[], &below);
                    }
                }
                s.ebp = s.ebp.wrapping_add(1);
                s.ebx = s.ebx.wrapping_add(4);
                if s.ebp >= rd(o(s.edi, 0x1A4)) {
                    break;
                }
            }
        }
        let al = en as u32;
        s.eax = lo(s.eax, al);
        s.ecx = lo(s.ecx, (al == 0) as u32);
        wb(o(s.edi, 0x20), al as u8);
        wb(o(s.edi, 0x21), (al == 0) as u8);
        out_all(&s, r);
        r.esi = es;
        r.ebx = eb;
        r.edi = ed;
        r.ebp = ebp;
    }
}
port!(IDX_638D60, t_638d60, e_638d60, i_638d60, "ret 4");

// 0x6B03B0 name_table_14519c0_find_index (stack: name)
unsafe fn i_6b03b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (es, eb, ed) = (r.esi, r.ebx, r.edi);
        let below = bw(a, &[ed, es, eb]);
        let name = arg(a, 0);
        let n = rd(0x0252_7CDC) as i32;
        if n <= 0 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        let mut s = St::of(r);
        s.ebx = name;
        let mut edi: u32 = 0;
        let mut esi: u32 = 0x0145_19C0;
        loop {
            let mut eax = esi;
            let edx = eax.wrapping_add(1);
            let mut cl;
            loop {
                cl = rb(eax as usize);
                eax = eax.wrapping_add(1);
                if cl == 0 {
                    break;
                }
            }
            let len = eax.wrapping_sub(edx);
            s.eax = len;
            s.ecx = lo(s.ecx, cl as u32);
            s.edx = edx;
            s.esi = esi;
            s.edi = edi;
            cv(&mut s, 0x00C9_86C0, &[esi, name, len], &below);
            if s.eax == 0 {
                s.eax = s.edi;
                break;
            }
            edi = s.edi.wrapping_add(1);
            esi = s.esi.wrapping_add(0x10);
            if (edi as i32) >= (rd(0x0252_7CDC) as i32) {
                s.eax = 0xFFFF_FFFF;
                break;
            }
        }
        out_all(&s, r);
        r.esi = es;
        r.ebx = eb;
        r.edi = ed;
    }
}
port!(IDX_6B03B0, t_6b03b0, e_6b03b0, i_6b03b0, "ret");

// 0x6E9340 anim_motion_def_ptr_from_index_eax
unsafe fn i_6e9340(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let eax = r.eax as i32;
        if eax < 0 || eax >= rd(0x0252_7D6C) as i32 {
            r.eax = 0;
            return;
        }
        r.eax = (eax as u32).wrapping_mul(0x54).wrapping_add(0x015B_8800);
    }
}
port!(IDX_6E9340, t_6e9340, e_6e9340, i_6e9340, "ret");

// 0x6EF4D0 anim_set_record_find_by_name_eax
unsafe fn i_6ef4d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = r.eax;
        if name == 0 {
            return;
        }
        let mut s = St::of(r);
        cv(&mut s, 0x00C0_7160, &[0x028F_0578, name], &bw(a, &[]));
        let ax = s.eax as u16 as i16;
        let mut eax = 0u32;
        if ax >= 0 && ax < rw(0x0252_7D74) as i16 {
            eax = (ax as i32 as u32).wrapping_mul(5).wrapping_mul(4).wrapping_add(0x0168_B090);
        }
        s.eax = eax;
        out_all(&s, r);
    }
}
port!(IDX_6EF4D0, t_6ef4d0, e_6ef4d0, i_6ef4d0, "ret");

// 0x8C4C80 mp_bh_activity_trafficking_info::vf4 (ECX = this, stack: index)
unsafe fn i_8c4c80(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (es, ed) = (r.esi, r.edi);
        let this = r.ecx;
        let a0 = arg(a, 0);
        let mut s = St::of(r);
        s.esi = this;
        s.eax = a0;
        cv(&mut s, 0x008C_4CC0, &[this, a0], &bw(a, &[es]));
        if s.eax == 0xFFFF_FFFF {
            s.eax = 0;
            out_all(&s, r);
            r.esi = es;
            return;
        }
        let eax = s.eax.wrapping_mul(0x34).wrapping_add(rd(o(s.esi, 0x150)));
        if eax == 0 {
            s.eax = 0;
            out_all(&s, r);
            r.esi = es;
            return;
        }
        s.eax = eax;
        s.edi = 0x00E3_0E80;
        s.esi = 0x00E3_0ED0;
        cv(&mut s, 0x007F_49E0, &[], &bw(a, &[ed, es]));
        out_all(&s, r);
        r.esi = es;
        r.edi = ed;
    }
}
port!(IDX_8C4C80, t_8c4c80, e_8c4c80, i_8c4c80, "ret 4");

// 0x918480 action_node_group_index_by_name_hash (ECX = name)
unsafe fn i_918480(r: &mut Pushad, a: *const u32) {
    unsafe {
        let base = r.esp as usize; // entry ESP - 8: saved ESI, then the ECX slot
        wd(base, r.esi);
        wd(base + 4, r.ecx);
        let slot = base + 4;
        let mut s = St::of(r);
        s.eax = 0;
        cv(&mut s, HASH_LOWER, &[slot as u32], &bw(a, &[r.esi, r.ecx]));
        let (ecx, esi) = (r.ecx, r.esi);
        let edx = rd(0x0252_95B8);
        let mut eax: u32 = 0;
        if (edx as i32) <= 0 {
            eax = 0xFFFF_FFFF;
        } else {
            let hash = rd(slot);
            let mut c: u32 = 0x02AC_DA44;
            loop {
                if rd(c as usize) == hash {
                    break;
                }
                eax = eax.wrapping_add(1);
                c = c.wrapping_add(0x60);
                if (eax as i32) >= (edx as i32) {
                    eax = 0xFFFF_FFFF;
                    break;
                }
            }
        }
        out_all(&s, r);
        r.ecx = ecx;
        r.esi = esi;
        r.edx = edx;
        r.eax = eax;
    }
}
portf!(IDX_918480, t_918480, e_918480, i_918480, "ret", 8);

// 0x960A50 human::vf9 (ECX = this)
unsafe fn i_960a50(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let c = r.ecx;
        wd(o(c, 0x110C), 0);
        wd(o(c, 0x1110), 0);
        wd(o(c, 0xC0), 0);
        wd(o(c, 0xC4), 0);
        wd(o(c, 0xC8), 0);
        wd(o(c, 0xCC), 0);
        wd(o(c, 0xD0), 0);
        r.eax = 0;
    }
}
port!(IDX_960A50, t_960a50, e_960a50, i_960a50, "ret");

// 0x960DA0 team_from_name (EDI = name)
unsafe fn i_960da0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let es = r.esi;
        let below = bw(a, &[es]);
        let mut s = St::of(r);
        s.esi = 0;
        loop {
            let e = rd(0x00DD_0BD0 + (s.esi as usize) * 4);
            s.eax = e;
            let ed = s.edi;
            cv(&mut s, 0x00C9_9030, &[e, ed], &below);
            if s.eax == 0 {
                break;
            }
            let c = rd(0x00DD_0BF0 + (s.esi as usize) * 4);
            s.ecx = c;
            let ed = s.edi;
            cv(&mut s, 0x00C9_9030, &[c, ed], &below);
            if s.eax == 0 {
                break;
            }
            s.esi = s.esi.wrapping_add(1);
            if (s.esi as i32) >= 8 {
                s.eax = 0xFFFF_FFFF;
                out_all(&s, r);
                r.esi = es;
                return;
            }
        }
        s.eax = s.esi;
        out_all(&s, r);
        r.esi = es;
    }
}
port!(IDX_960DA0, t_960da0, e_960da0, i_960da0, "ret");

// 0x8B1C10 mp_bh_activity_mayhem_host_instance::vf3 (ECX = this)
unsafe fn i_8b1c10(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let c = r.ecx;
        if (rd(o(c, 0x7C)) as i32) <= 0 || rb(o(c, 0x84)) == 0xFF {
            r.eax = 0;
        } else {
            r.eax = 1;
        }
    }
}
port!(IDX_8B1C10, t_8b1c10, e_8b1c10, i_8b1c10, "ret");

// 0x93D2B0 spawn_budget_class
unsafe fn i_93d2b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut ecx = r.ecx;
        if rb(0x0252_8B48) == 1 {
            let cl = rb(0x0252_8B49);
            ecx = lo(ecx, cl as u32);
            if cl == 0 {
                r.ecx = ecx;
                r.eax = 0xC;
                return;
            }
        }
        let below = bw(a, &[]);
        let mut s = St::of(r);
        s.ecx = ecx;
        let p = rd(0x027B_3C60);
        s.eax = p;
        if p != 0 && rd(o(p, 0x3C)) == 1 {
            s.ecx = rd(o(p, 0x90));
            s.edx = rd(s.ecx as usize);
            s.eax = rd(o(s.edx, 4));
            let f = s.eax;
            cv(&mut s, f as usize, &[], &below);
            if s.eax == 0xD {
                s.eax = 0;
                out_all(&s, r);
                return;
            }
        }
        cv(&mut s, 0x009D_7BD0, &[], &below);
        if s.eax == 0 {
            s.eax = 0xC;
            out_all(&s, r);
            return;
        }
        let bits = qn(rd(0x00E5_C6A0));
        cv(&mut s, 0x0093_E8D0, &[bits, 0xC], &below);
        out_all(&s, r);
    }
}
port!(IDX_93D2B0, t_93d2b0, e_93d2b0, i_93d2b0, "ret");

// 0x940690 spawn_node_list_increment_all
unsafe fn i_940690(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut eax = rd(0x02BE_0A0C);
        if eax == 0 {
            r.eax = 0;
            return;
        }
        r.ecx = 1;
        loop {
            wd(o(eax, 4), rd(o(eax, 4)).wrapping_add(1));
            eax = rd(o(eax, 0x60));
            if eax == rd(0x02BE_0A0C) || eax == 0 {
                break;
            }
        }
        r.eax = eax;
    }
}
port!(IDX_940690, t_940690, e_940690, i_940690, "ret");

// 0x9545E0 searchlight::get_local_bbox (ECX = this, stack: two args)
unsafe fn i_9545e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (a0, a1) = (arg(a, 0), arg(a, 1));
        let mut s = St::of(r);
        s.eax = a1;
        s.edx = a0;
        let this = r.ecx;
        cv(&mut s, 0x0095_2CC0, &[this, a0, a1, 0], &bw(a, &[]));
        out_all(&s, r);
    }
}
port!(IDX_9545E0, t_9545e0, e_9545e0, i_9545e0, "ret 8");

// 0x89D290 group_unload_functor::vf0 (ECX = this, stack: item)
unsafe fn i_89d290(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (eb, ed, es) = (r.ebx, r.edi, r.esi);
        let a0 = arg(a, 0);
        let mut s = St::of(r);
        s.ebx = a0;
        let edi = rd(o(a0, 0x10));
        s.edi = edi;
        if edi != 0 && rb(o(a0, 0x14)) == 0 {
            s.esi = rd(o(r.ecx, 4));
            cv(&mut s, 0x00A2_5540, &[], &bw(a, &[es, ed, eb]));
            let ok = (s.eax & 0xFF) != 0;
            s.esi = es;
            if ok {
                let p = s.ebx;
                cv(&mut s, 0x00A5_79E0, &[p, 1, 1], &bw(a, &[ed, eb]));
            }
        }
        s.eax = lo(s.eax, 1);
        out_all(&s, r);
        r.ebx = eb;
        r.edi = ed;
        r.esi = es;
    }
}
port!(IDX_89D290, t_89d290, e_89d290, i_89d290, "ret 4");

// 0x955160 searchlight::vf9 (ECX = this)
unsafe fn i_955160(r: &mut Pushad, a: *const u32) {
    unsafe {
        let es = r.esi;
        let below = bw(a, &[es]);
        let this = r.ecx;
        let mut s = St::of(r);
        s.esi = this;
        let v44 = rd(o(this, 0x44));
        let vc0 = rd(o(this, 0xC0));
        s.eax = vc0;
        s.ecx = v44;
        s.edx = 4;
        cv(&mut s, 0x004D_9620, &[v44, vc0], &below);
        s.ecx = rd(o(s.esi, 0xBC));
        wd(o(s.esi, 0x80), rd(o(s.esi, 0x80)) | 2);
        s.edx = rd(s.ecx as usize);
        s.eax = rd(o(s.edx, 0x20));
        let f = s.eax;
        cv(&mut s, f as usize, &[0], &below);
        let cl = rb(0x0252_8B48);
        s.ecx = lo(s.ecx, cl as u32);
        'exit: {
            if cl == 1 {
                s.ecx = rd(o(s.esi, 0x44));
                cv(&mut s, 0x0080_66C0, &[], &below);
                if (s.eax & 0xFF) == 0 && rb(o(s.esi, 0x80)) & 0x80 != 0 {
                    break 'exit;
                }
            }
            s.eax = rd(o(s.esi, 0x80));
            if s.eax & 1 != 0 {
                break 'exit;
            }
            s.eax |= 3;
            wd(o(s.esi, 0x80), s.eax);
            s.eax = rd(0x0252_95EC);
            if s.eax == 0 {
                wd(o(s.esi, 0xC), s.esi);
                wd(o(s.esi, 0x10), s.esi);
                wd(0x0252_95EC, s.esi);
                break 'exit;
            }
            s.edx = rd(o(s.eax, 0x10));
            wd(o(s.esi, 0x10), s.edx);
            wd(o(s.esi, 0xC), s.eax);
            s.ecx = rd(o(s.eax, 0x10));
            wd(o(s.ecx, 0xC), s.esi);
            wd(o(s.eax, 0x10), s.esi);
        }
        out_all(&s, r);
        r.esi = es;
    }
}
port!(IDX_955160, t_955160, e_955160, i_955160, "ret");

/// The rig slot index -> slot pointer arithmetic (`imul` by the 190-division magic number): returns the
/// registers it leaves: (ECX = slot pointer, EAX = quotient * 190, EDX = the shifted high word).
#[inline(always)]
fn slot_calc(idx: u32) -> (u32, u32, u32) {
    let p = (0xAC76_9185u32 as i32 as i64) * (idx as i32 as i64);
    let hi = (p >> 32) as i32;
    let edx = hi.wrapping_add(idx as i32) >> 7;
    let q = ((edx as u32) >> 31).wrapping_add(edx as u32);
    let eax = q.wrapping_mul(0xBE);
    let ecx = idx.wrapping_sub(eax).wrapping_mul(0x5E8).wrapping_add(0x0340_D240);
    (ecx, eax, edx as u32)
}

// 0xCEB570 rig_bone_palette_build_by_index_ecx_stack
unsafe fn i_ceb570(r: &mut Pushad, a: *const u32) {
    unsafe {
        if (r.ecx as i32) < 0 {
            return;
        }
        let (ecx, eax, edx) = slot_calc(r.ecx);
        r.ecx = ecx;
        r.eax = eax;
        r.edx = edx;
        if ecx == 0 {
            return;
        }
        let a0 = arg(a, 0);
        let mut s = St::of(r);
        s.edx = a0;
        cv(&mut s, 0x00CE_4A40, &[a0], &bw(a, &[]));
        out_all(&s, r);
    }
}
port!(IDX_CEB570, t_ceb570, e_ceb570, i_ceb570, "ret");

// 0xCEB7D0 rig_handle_find_tag_by_name
unsafe fn i_ceb7d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        if (r.ecx as i32) < 0 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        let (ecx, eax, edx) = slot_calc(r.ecx);
        r.ecx = ecx;
        r.eax = eax;
        r.edx = edx;
        if ecx == 0 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        let a0 = arg(a, 0);
        let mut s = St::of(r);
        s.edx = a0;
        cv(&mut s, 0x00CE_0E60, &[ecx, a0], &bw(a, &[]));
        out_all(&s, r);
    }
}
port!(IDX_CEB7D0, t_ceb7d0, e_ceb7d0, i_ceb7d0, "ret");

// 0xCEBB10 rig_slot_byte_251_and_ptr_c_ecx_esi
unsafe fn i_cebb10(r: &mut Pushad, _a: *const u32) {
    unsafe {
        if (r.ecx as i32) < 0 {
            r.eax = 0;
            return;
        }
        let (ecx, eax, edx) = slot_calc(r.ecx);
        r.ecx = ecx;
        r.eax = eax;
        r.edx = edx;
        if ecx == 0 {
            r.eax = 0;
            return;
        }
        let al = rb(o(ecx, 0x251));
        r.eax = lo(eax, al as u32);
        if al == 0 {
            wd(r.esi as usize, 0);
            r.eax = 0;
            return;
        }
        let c = rd(o(ecx, 0xC));
        r.ecx = c;
        wd(r.esi as usize, c);
        r.eax = al as u32;
    }
}
port!(IDX_CEBB10, t_cebb10, e_cebb10, i_cebb10, "ret");

// 0xCED530 rig_track_value_by_handle_ecx
unsafe fn i_ced530(r: &mut Pushad, a: *const u32) {
    unsafe {
        if (r.ecx as i32) < 0 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        let (ecx, eax, edx) = slot_calc(r.ecx);
        r.ecx = ecx;
        r.eax = eax;
        r.edx = edx;
        if ecx == 0 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        let ed = r.edi;
        let a0 = arg(a, 0);
        let mut s = St::of(r);
        s.eax = a0;
        s.edi = ecx;
        cv(&mut s, 0x00CE_71B0, &[], &bw(a, &[ed]));
        let p = s.eax;
        out_all(&s, r);
        r.edi = ed;
        if p == 0 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        r.eax = rd(o(p, 4));
    }
}
port!(IDX_CED530, t_ced530, e_ced530, i_ced530, "ret");

// 0xCED630 rig_handle_track_find: ends in a tail jump
unsafe fn i_ced630(r: &mut Pushad, a: *const u32) {
    unsafe {
        if (r.ecx as i32) < 0 {
            r.eax = lo(r.eax, 0);
            return;
        }
        let (ecx, eax, edx) = slot_calc(r.ecx);
        r.ecx = ecx;
        r.eax = eax;
        r.edx = edx;
        if ecx == 0 {
            r.eax = lo(eax, 0);
            return;
        }
        let ed = r.edi;
        let a0 = arg(a, 0);
        let mut s = St::of(r);
        s.eax = a0;
        s.edi = ecx;
        cv(&mut s, 0x00CE_71F0, &[], &bw(a, &[ed]));
        let p = s.eax;
        s.edi = ed;
        if p == 0 {
            s.eax = lo(s.eax, 0);
            out_all(&s, r);
            return;
        }
        s.eax = rd(o(p, 4));
        s.call(0x00CE_4D20, &tail4(a));
        out_all(&s, r);
    }
}
port!(IDX_CED630, t_ced630, e_ced630, i_ced630, "ret");

// 0xCEDAE0 rig_pose_evaluate_blended_by_index_ecx_stack
unsafe fn i_cedae0(r: &mut Pushad, a: *const u32) {
    unsafe {
        if (r.ecx as i32) < 0 {
            return;
        }
        let (ecx, eax, edx) = slot_calc(r.ecx);
        r.ecx = ecx;
        r.eax = eax;
        r.edx = edx;
        if ecx == 0 {
            return;
        }
        let (a0, a1, a2) = (arg(a, 0), arg(a, 1), arg(a, 2));
        let mut s = St::of(r);
        s.eax = a1;
        s.edx = a0;
        cv(&mut s, 0x00CE_9E10, &[a0, a1, a2], &bw(a, &[]));
        out_all(&s, r);
    }
}
port!(IDX_CEDAE0, t_cedae0, e_cedae0, i_cedae0, "ret");

// 0xCEDB70 rig_tracks_update_cached_by_index_ecx_stack
unsafe fn i_cedb70(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (ecx0, ed) = (r.ecx, r.edi);
        if (r.ecx as i32) < 0 {
            return;
        }
        let (ecx, eax, edx) = slot_calc(r.ecx);
        r.eax = eax;
        r.edx = edx;
        if ecx == 0 {
            return;
        }
        let f = qn(arg(a, 0));
        let mut s = St::of(r);
        s.ecx = ecx;
        s.edi = ecx;
        cv(&mut s, 0x00CE_9830, &[f, 1], &bw(a, &[ed, ecx0]));
        out_all(&s, r);
        r.ecx = ecx0;
        r.edi = ed;
    }
}
port!(IDX_CEDB70, t_cedb70, e_cedb70, i_cedb70, "ret");

// 0xCEB1B0 anim_job_slot_alloc
unsafe fn i_ceb1b0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut edx = rd(0x0252_A634);
        let ecx = edx.wrapping_mul(7).wrapping_mul(4).wrapping_add(0x0236_FA00);
        for k in 0..6usize {
            wd(o(ecx, 4 * k as u32), 0);
        }
        edx = edx.wrapping_add(1);
        wd(o(ecx, 0x18), 0);
        let eax = edx.wrapping_mul(7).wrapping_mul(4).wrapping_add(0x0236_F9E4);
        wd(0x0252_A634, edx);
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(IDX_CEB1B0, t_ceb1b0, e_ceb1b0, i_ceb1b0, "ret");

// 0xCEB4A0 anim_slot_loaded (EAX = index)
unsafe fn i_ceb4a0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let eax = r.eax;
        if (eax as i32) < 0 || (eax as i32) >= rd(0x024E_1864) as i32 {
            r.eax = lo(eax, 0);
            return;
        }
        let e = (eax << 5).wrapping_add(0x024F_2F00);
        if e == 0 {
            r.eax = lo(e, 0);
            return;
        }
        r.eax = lo(e, (rd(o(e, 0x1C)) != 0) as u32);
    }
}
port!(IDX_CEB4A0, t_ceb4a0, e_ceb4a0, i_ceb4a0, "ret");

// 0xCE2D70 anim_trigger_find_by_name (stack: name)
unsafe fn i_ce2d70(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (es, eb, ed) = (r.esi, r.ebx, r.edi);
        let below = bw(a, &[ed, es, eb]);
        let name = arg(a, 0);
        if (rd(0x024E_C968) as i32) <= 0 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        let mut s = St::of(r);
        s.ebx = name;
        s.esi = 0;
        s.edi = 0x0251_EB00;
        loop {
            let p = s.edi;
            cv(&mut s, 0x00C9_9030, &[p, name], &below);
            if s.eax == 0 {
                s.eax = s.esi;
                break;
            }
            s.esi = s.esi.wrapping_add(1);
            s.edi = s.edi.wrapping_add(0x20);
            if (s.esi as i32) >= (rd(0x024E_C968) as i32) {
                s.eax = 0xFFFF_FFFF;
                break;
            }
        }
        out_all(&s, r);
        r.esi = es;
        r.ebx = eb;
        r.edi = ed;
    }
}
port!(IDX_CE2D70, t_ce2d70, e_ce2d70, i_ce2d70, "ret");

// 0xBF0640 frame_timer_state_reset
unsafe fn i_bf0640(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let v = rd(0x00E5_C01C);
        wd(0x00E8_4380, v);
        wd(0x00E8_437C, v);
        wd(0x00E8_4388, rd(0x00DD_3448));
        wd(0x00E8_438C, rd(0x00DD_518C));
        wd(0x00E8_4390, rd(0x00E5_C018));
        wd(0x00E8_4394, rd(0x00E4_4850));
        wd(0x0252_A3C0, 0);
        wd(0x0252_A3C8, 0);
        wd(0x0252_A3D4, 0);
        wd(0x0252_A3D8, 0);
        for k in 0..16usize {
            wd(0x0234_5B88 + 4 * k, 0);
        }
        wd(0x0252_A3D0, 0);
        r.eax = 0;
        set_xmm(r, 0, 0);
    }
}
port!(IDX_BF0640, t_bf0640, e_bf0640, i_bf0640, "ret");

// 0xC06D10 string_pool::reset (ECX = this)
unsafe fn i_c06d10(r: &mut Pushad, a: *const u32) {
    unsafe {
        let es = r.esi;
        let below = bw(a, &[es]);
        let this = r.ecx;
        let mut s = St::of(r);
        s.esi = this;
        let al = rb(o(this, 4));
        s.eax = lo(s.eax, al as u32);
        'fail: {
            if al == 1 {
                break 'fail;
            }
            s.edx = rd(this as usize);
            s.eax = rd(o(s.edx, 4));
            let f = s.eax;
            cv(&mut s, f as usize, &[], &below);
            if (s.eax & 0xFF) == 0 {
                break 'fail;
            }
            s.edx = rd(s.esi as usize);
            s.eax = rd(o(s.edx, 0x34));
            s.ecx = s.esi;
            let f = s.eax;
            cv(&mut s, f as usize, &[0], &below);
            if (s.eax & 0xFF) == 0 {
                break 'fail;
            }
            s.edx = rd(s.esi as usize);
            s.eax = rd(o(s.esi, 0x3C));
            s.edx = rd(o(s.edx, 0x58));
            s.ecx = s.esi;
            let (f, v) = (s.edx, s.eax);
            cv(&mut s, f as usize, &[v], &below);
            if (s.eax & 0xFF) == 0 {
                break 'fail;
            }
            wd(o(s.esi, 0x54), 0);
            wd(o(s.esi, 0x58), 0);
            s.eax = lo(s.eax, 1);
            out_all(&s, r);
            r.esi = es;
            return;
        }
        s.eax = lo(s.eax, 0);
        out_all(&s, r);
        r.esi = es;
    }
}
port!(IDX_C06D10, t_c06d10, e_c06d10, i_c06d10, "ret");

const IMPORT_DEL_CS: usize = 0x00DB_80EC;

/// The CRT delete tail with the flag byte in AL (reg 0) or CL (reg 1) and every call seeing `below`.
unsafe fn free_tail_b(s: &mut St, ptr: u32, reg: u8, below: &[u32; 16]) {
    unsafe {
        let flag = rb(NO_FREE_FLAG);
        if reg == 0 {
            s.eax = lo(s.eax, flag as u32);
        } else {
            s.ecx = lo(s.ecx, flag as u32);
        }
        if flag == 1 {
            return;
        }
        cv(s, rd(IMP_ENTER) as usize, &[LOCK_ARG], below);
        s.eax = ptr;
        cv(s, FREE, &[], below);
        cv(s, rd(IMP_LEAVE) as usize, &[LOCK_ARG], below);
    }
}

// 0x84B4E0 mover_multi_registration::scalar_deleting_dtor / 0xB9BA30 vint_resource_bitmap::scalar_deleting_dtor
#[inline(always)]
unsafe fn sdd(r: &mut Pushad, a: *const u32, vt: u32) {
    unsafe {
        let es = r.esi;
        let below = bw(a, &[es]);
        let del = arg(a, 0) & 1 != 0;
        let this = r.ecx;
        let mut s = St::of(r);
        s.esi = this;
        wd(this as usize, vt);
        if del {
            free_tail_b(&mut s, this, 0, &below);
        }
        s.eax = s.esi;
        out_all(&s, r);
        r.esi = es;
    }
}
unsafe fn i_84b4e0(r: &mut Pushad, a: *const u32) {
    unsafe { sdd(r, a, 0x00E2_7E7C) }
}
port!(IDX_84B4E0, t_84b4e0, e_84b4e0, i_84b4e0, "ret 4");
unsafe fn i_b9ba30(r: &mut Pushad, a: *const u32) {
    unsafe { sdd(r, a, 0x00E4_D234) }
}
port!(IDX_B9BA30, t_b9ba30, e_b9ba30, i_b9ba30, "ret 4");

// 0x51D210 compacting_mempool::vf16 (ECX = this, stack: delete flag)
unsafe fn i_51d210(r: &mut Pushad, a: *const u32) {
    unsafe {
        let es = r.esi;
        let below = bw(a, &[es]);
        let del = arg(a, 0) & 1 != 0;
        let this = r.ecx;
        let mut s = St::of(r);
        s.esi = this;
        s.eax = o(this, 0x60) as u32;
        let v = s.eax;
        cv(&mut s, rd(IMPORT_DEL_CS) as usize, &[v], &below);
        s.ecx = s.esi;
        cv(&mut s, 0x00C0_0C40, &[], &below);
        if del && s.esi != 0 {
            let p = s.esi;
            free_tail_b(&mut s, p, 1, &below);
        }
        s.eax = s.esi;
        out_all(&s, r);
        r.esi = es;
    }
}
port!(IDX_51D210, t_51d210, e_51d210, i_51d210, "ret 4");

// 0x9B3680 ai_target_handle_is_human_and_mode_1_to_3_or_5_edx (EDX = object)
unsafe fn i_9b3680(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let h = rd(o(r.edx, 0xEA8));
        r.eax = h;
        if h == 0 {
            r.eax = lo(h, 0);
            return;
        }
        let c = rd((((h & 0xFFF) << 4) as usize) + 0x0214_9C64);
        r.ecx = c;
        if c == 0 || rd(o(c, 0x44)) != h || rd(o(c, 0x4C)) != 1 {
            r.eax = lo(h, 0);
            return;
        }
        let m = rd(o(r.edx, 0xEAC));
        if (m as i32) > 0 && ((m as i32) <= 3 || m == 5) {
            r.eax = lo(m, 1);
        } else {
            r.eax = lo(m, 0);
        }
    }
}
port!(IDX_9B3680, t_9b3680, e_9b3680, i_9b3680, "ret");

// 0x9B3710 ai_human_class_18_occupant_ea8_ea_zero_eax (EAX = human)
unsafe fn i_9b3710(r: &mut Pushad, a: *const u32) {
    unsafe {
        let h = r.eax;
        if h == 0 || rb(o(h, 0x149)) != 0x18 {
            r.eax = lo(h, 0);
            return;
        }
        let mut s = St::of(r);
        s.eax = rd(o(h, 0x154));
        cv(&mut s, 0x0096_0D60, &[], &bw(a, &[]));
        let e = s.eax;
        let ok = e != 0 && rd(o(e, 0xEA8)) != 0 && rd(o(e, 0xEAC)) == 0;
        s.eax = lo(e, ok as u32);
        out_all(&s, r);
    }
}
port!(IDX_9B3710, t_9b3710, e_9b3710, i_9b3710, "ret");

// 0x62E9C0 tow_truck_diversion_instance::dtor (ESI = this)
unsafe fn i_62e9c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let slot = r.esp as usize;
        wd(slot, r.ecx);
        let this = r.esi;
        wd(this as usize, 0x00DF_9164);
        wd(o(this, 0xCC), 0xFFFF_FFFF);
        wd(o(this, 0xDC), 0xFFFF_FFFF);
        wd(o(this, 0xD8), 0);
        wd(o(this, 0xD4), 0);
        let mut s = St::of(r);
        s.eax = 0;
        s.ecx = 0x00DF_01D0;
        cv(&mut s, HASH_LOWER, &[slot as u32], &bw(a, &[r.ecx]));
        s.edx = s.eax;
        cv(&mut s, 0x0047_9A50, &[], &bw(a, &[rd(slot)]));
        let ax = s.eax & 0xFFFF;
        std::ptr::write_volatile(o(s.esi, 0xE0) as *mut u16, ax as u16);
        s.eax = s.esi;
        let ecx = r.ecx;
        out_all(&s, r);
        r.ecx = ecx;
    }
}
portf!(IDX_62E9C0, t_62e9c0, e_62e9c0, i_62e9c0, "ret", 4);

// 0x48F2F0 radio_group_resolve_music_track_esi_edi (ESI = group, EDI = source or null)
unsafe fn i_48f2f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let slot = r.esp as usize;
        wd(slot, r.ecx);
        let mut s = St::of(r);
        s.eax = rd(0x0277_12BC);
        s.ecx = 0x0277_1278;
        cv(&mut s, 0x00C0_0DB0, &[0xC, 4], &bw(a, &[r.ecx]));
        let ecx0 = rd(0x0277_12BC);
        wd(o(s.esi, 8), s.eax);
        s.ecx = if s.edi == 0 { 0 } else { rd(o(s.edi, 0xC)) };
        let _ = ecx0;
        s.eax = 0;
        s.edx = slot as u32;
        cv(&mut s, HASH_LOWER, &[slot as u32], &bw(a, &[rd(slot)]));
        s.edx = s.eax;
        cv(&mut s, 0x0047_A2B0, &[], &bw(a, &[rd(slot)]));
        s.ecx = rd(o(s.esi, 8));
        s.eax &= 0xFFFF;
        std::ptr::write_volatile(s.ecx as usize as *mut u16, s.eax as u16);
        let ecx = r.ecx;
        out_all(&s, r);
        r.ecx = ecx;
    }
}
portf!(IDX_48F2F0, t_48f2f0, e_48f2f0, i_48f2f0, "ret", 4);

// 0x435270 ai_human_list_prune
unsafe fn i_435270(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (es, eb, ed, ebp) = (r.esi, r.ebx, r.edi, r.ebp);
        if (rd(0x00EE_2018) as i32) <= 0 {
            return;
        }
        let below = bw(a, &[es, eb, ed, ebp]);
        let mut s = St::of(r);
        s.edi = 0;
        s.ebp = 0x00EE_1FE8;
        loop {
            let mut keep = false;
            'chk: {
                s.eax = rd(s.ebp as usize);
                if s.eax == 0 {
                    break 'chk;
                }
                s.ecx = (s.eax & 0xFFF) << 4;
                s.esi = rd((s.ecx as usize) + 0x0214_9C64);
                if s.esi == 0 || rd(o(s.esi, 0x44)) != s.eax || rd(o(s.esi, 0x4C)) != 1 {
                    break 'chk;
                }
                s.ebx = rd(o(s.esi, 0x80));
                if s.ebx & 0xB != 0 {
                    break 'chk;
                }
                let p = s.esi;
                cv(&mut s, 0x0098_5630, &[p], &below);
                if (s.eax & 0xFF) != 0 {
                    break 'chk;
                }
                s.ebx >>= 4;
                if s.ebx & 1 != 0 {
                    break 'chk;
                }
                if rd(o(s.esi, 0xC8)) & 0x0040_0000 == 0 {
                    break 'chk;
                }
                s.eax = s.esi;
                cv(&mut s, 0x0043_A620, &[], &below);
                if s.eax == 0 {
                    break 'chk;
                }
                s.ecx = rd(o(s.eax, 0x44));
                if s.ecx == 0 {
                    break 'chk;
                }
                s.edx = (s.ecx & 0xFFF) << 4;
                s.eax = rd((s.edx as usize) + 0x0214_9C64);
                if s.eax == 0 || rd(o(s.eax, 0x44)) != s.ecx || rd(o(s.eax, 0x4C)) != 1 {
                    break 'chk;
                }
                if rb(o(s.eax, 0x3CC)) == 1 {
                    keep = true;
                }
            }
            if !keep {
                s.eax = rd(0x00EE_2018).wrapping_sub(s.edi).wrapping_sub(1);
                if (s.eax as i32) > 0 {
                    s.eax = s.eax.wrapping_add(s.eax).wrapping_add(s.eax).wrapping_add(s.eax);
                    s.ecx = s.ebp.wrapping_add(4);
                    let (p, q, n) = (s.ebp, s.ecx, s.eax);
                    cv(&mut s, 0x00C9_6060, &[p, q, n], &below);
                }
                wd(0x00EE_2018, rd(0x00EE_2018).wrapping_sub(1));
                s.edi = s.edi.wrapping_sub(1);
                s.ebp = s.ebp.wrapping_sub(4);
            }
            s.edi = s.edi.wrapping_add(1);
            s.ebp = s.ebp.wrapping_add(4);
            if (s.edi as i32) >= (rd(0x00EE_2018) as i32) {
                break;
            }
        }
        out_all(&s, r);
        r.esi = es;
        r.ebx = eb;
        r.edi = ed;
        r.ebp = ebp;
    }
}
port!(IDX_435270, t_435270, e_435270, i_435270, "ret");

// 0xCE64A0 rig_pose_buffer_page_alloc (EAX = rig slot)
unsafe fn i_ce64a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (es, ed) = (r.esi, r.edi);
        let mut s = St::of(r);
        s.esi = r.eax;
        let b1 = bw(a, &[es]);
        let b2 = bw(a, &[ed, es]);
        'done: {
            if rd(o(s.esi, 0xC)) == 0 {
                s.ecx = 0x0340_D1E8;
                cv(&mut s, 0x00C1_CC00, &[0x300, 0], &b1);
                if (s.eax & 0xFF) == 0 {
                    break 'done;
                }
                s.ecx = 0x0340_D1E8;
                cv(&mut s, 0x00C1_CC50, &[0x300, 0], &b2);
                s.ecx = rd(0x0237_98A0);
                wd(o(s.ecx, 0xC), s.eax);
                wd(o(s.esi, 0xC), s.eax);
                s.eax = rd(s.ecx as usize);
                wd(o(s.ecx, 8), s.esi);
                wd(o(s.ecx, 0x10), 2);
                if s.eax == s.ecx {
                    s.eax = o(s.ecx, 4) as u32;
                    wd(0x0237_98A0, 0);
                } else {
                    s.edx = rd(o(s.ecx, 4));
                    wd(0x0237_98A0, s.eax);
                    s.eax = o(s.ecx, 4) as u32;
                    if s.edx != 0 {
                        s.edi = rd(s.ecx as usize);
                        wd(s.edx as usize, s.edi);
                    }
                    s.edx = rd(s.ecx as usize);
                    if s.edx != 0 {
                        s.edi = rd(s.eax as usize);
                        wd(o(s.edx, 4), s.edi);
                    }
                }
                s.edx = rd(0x0237_0A68);
                wd(s.eax as usize, 0);
                wd(s.ecx as usize, 0);
                if s.edx == 0 {
                    wd(s.ecx as usize, s.ecx);
                    wd(s.eax as usize, s.ecx);
                    wd(0x0237_0A68, s.ecx);
                    wd(o(s.esi, 0x14), s.ecx);
                } else {
                    s.edi = rd(o(s.edx, 4));
                    wd(s.eax as usize, s.edi);
                    wd(s.ecx as usize, s.edx);
                    s.eax = rd(o(s.edx, 4));
                    wd(s.eax as usize, s.ecx);
                    wd(o(s.edx, 4), s.ecx);
                    wd(o(s.esi, 0x14), s.ecx);
                }
                s.edi = ed;
            } else {
                s.ecx = rd(o(s.esi, 0x14));
                wd(o(s.ecx, 0x10), 2);
            }
            wb(o(s.esi, 0x251), 0);
            s.esi = rd(o(s.esi, 0xC));
            if s.esi == 0 {
                break 'done;
            }
            let p = s.esi;
            cv(&mut s, 0x00CA_0BC0, &[p, 0, 0x300], &b1);
        }
        out_all(&s, r);
        r.esi = es;
        r.edi = ed;
    }
}
port!(IDX_CE64A0, t_ce64a0, e_ce64a0, i_ce64a0, "ret");

// 0x5DA500 fight_club_activity_info::vf13
unsafe fn i_5da500(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        cv(&mut s, 0x005D_8FA0, &[], &bw(a, &[]));
        out_all(&s, r);
    }
}
port!(IDX_5DA500, t_5da500, e_5da500, i_5da500, "ret 4");

// 0x5D3230 fuzz_crime_insurance_fraud::any_participant_near_player (ECX = this, stack: float)
unsafe fn i_5d3230(r: &mut Pushad, a: *const u32) {
    unsafe {
        let v = f32::from_bits(qn(arg(a, 0))) as f64;
        let k = f64::from_bits(rd(0x00E5_C408) as u64 | (rd(0x00E5_C40C) as u64) << 32);
        let res = (v * k) as f32;
        let bits = qn(res.to_bits());
        wd(a as usize, res.to_bits());
        let mut s = St::of(r);
        cv(&mut s, 0x005C_3A60, &[bits], &bw(a, &[]));
        out_all(&s, r);
    }
}
port!(IDX_5D3230, t_5d3230, e_5d3230, i_5d3230, "ret 4");

// 0x4371D0 ai_order_update_cutscene_k17_check (EAX = human)
unsafe fn i_4371d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (es, eb, ed) = (r.esi, r.ebx, r.edi);
        let below = bw(a, &[ed, es, eb]);
        let mut s = St::of(r);
        s.esi = r.eax;
        s.edi = r.eax;
        cv(&mut s, 0x006C_6E80, &[], &below);
        let mut one = false;
        'ret0: {
            'l1: {
                if (s.eax & 0xFF) == 0 || rb(0x0252_7D14) == 0 {
                    break 'l1;
                }
                s.eax = rd(0x0252_7D10);
                if rb(o(s.eax, 0xAFF)) == 0 {
                    break 'ret0;
                }
            }
            'l2: {
                if rb(o(s.esi, 0x595)) == 0 {
                    break 'l2;
                }
                let p = s.esi;
                cv(&mut s, 0x0098_5630, &[p], &below);
                if (s.eax & 0xFF) != 0 {
                    break 'l2;
                }
                if rb(o(s.esi, 0x149)) != 0x22 {
                    break 'ret0;
                }
            }
            let p = s.esi;
            cv(&mut s, 0x0096_F3A0, &[p], &below);
            if s.eax == 0x41A {
                break 'ret0;
            }
            let al = rb(o(s.esi, 0x591));
            s.eax = lo(s.eax, al as u32);
            if al == 5 || al == 4 || al == 6 {
                break 'ret0;
            }
            if rb(o(s.esi, 0xB70)) & 2 != 0 {
                break 'ret0;
            }
            s.ecx = rd(o(s.esi, 0x5E0));
            if rd(o(s.ecx, 0x164)) == 0x14C {
                break 'ret0;
            }
            s.ebx = lo(s.ebx, 0);
            'l3: {
                if rb(o(s.esi, 0x149)) != 0 || rb(o(s.esi, 0x148)) != 0x11 {
                    break 'l3;
                }
                s.edx = rd(o(s.esi, 0x2F8));
                cv(&mut s, 0x0091_49A0, &[], &below);
                s.ecx = s.eax;
                cv(&mut s, 0x0091_5990, &[], &below);
                if (s.eax & 0xFF) == 0 {
                    break 'l3;
                }
                s.edx = rd(o(s.ecx, 0x30));
                s.eax = rd(o(s.edx, 4));
                if rb(o(s.eax, 0x1D)) & 1 == 0 {
                    break 'l3;
                }
                s.ebx = lo(s.ebx, 1);
            }
            if rb(o(s.esi, 0x3CC)) == 2 {
                let p = s.esi;
                cv(&mut s, 0x009B_7880, &[p], &below);
                if (s.eax & 0xFF) != 0 && (s.ebx & 0xFF) == 0 && rb(o(s.esi, 0x149)) != 0x17 {
                    cv(&mut s, 0x0045_9750, &[], &below);
                    if (s.eax & 0xFF) != 0 {
                        break 'ret0;
                    }
                }
            }
            one = true;
        }
        s.eax = lo(s.eax, one as u32);
        out_all(&s, r);
        r.esi = es;
        r.ebx = eb;
        r.edi = ed;
    }
}
port!(IDX_4371D0, t_4371d0, e_4371d0, i_4371d0, "ret");

// 0x5B3EC0 sewage_info::vf14
unsafe fn i_5b3ec0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (es, eb, ed) = (r.esi, r.ebx, r.edi);
        let below = bw(a, &[ed, es, eb]);
        let mut s = St::of(r);
        s.ebx = 0;
        if (rd(0x0140_A484) as i32) <= 0 {
            wd(0x0140_A484, 0);
            r.ebx = eb;
            return;
        }
        s.ecx = rd(0x0279_C238);
        s.edi = rd(0x0279_C230);
        loop {
            'next: {
                s.edx = rd(0x0252_75C8 + (s.ebx as usize) * 4);
                if s.edx == 0 {
                    break 'next;
                }
                s.esi = 0;
                if (s.ecx as i32) <= 0 {
                    break 'next;
                }
                s.eax = o(s.edi, 8) as u32;
                loop {
                    if rd(s.eax as usize) == s.edx {
                        break;
                    }
                    s.esi = s.esi.wrapping_add(1);
                    s.eax = s.eax.wrapping_add(0x104);
                    if (s.esi as i32) >= (s.ecx as i32) {
                        break 'next;
                    }
                }
                if s.esi == 0xFFFF_FFFF {
                    break 'next;
                }
                s.eax = s.esi.wrapping_mul(0x104);
                s.ecx = rd(o(s.eax, 8).wrapping_add(s.edi as usize));
                'skip: {
                    if s.ecx == 0 {
                        break 'skip;
                    }
                    s.eax = s.ecx & 0xFFFF;
                    if s.eax >= 0x80 {
                        break 'skip;
                    }
                    s.eax = s.eax.wrapping_mul(0x22C).wrapping_add(0x031A_96F0);
                    if rd(o(s.eax, 0x224)) != s.ecx {
                        break 'skip;
                    }
                    let p = s.eax;
                    cv(&mut s, 0x00B9_4980, &[p], &below);
                }
                s.eax = s.esi;
                cv(&mut s, 0x005E_6A80, &[], &below);
                s.ecx = rd(0x0279_C238);
                s.edi = rd(0x0279_C230);
            }
            s.ebx = s.ebx.wrapping_add(1);
            if (s.ebx as i32) >= (rd(0x0140_A484) as i32) {
                break;
            }
        }
        wd(0x0140_A484, 0);
        out_all(&s, r);
        r.esi = es;
        r.ebx = eb;
        r.edi = ed;
    }
}
port!(IDX_5B3EC0, t_5b3ec0, e_5b3ec0, i_5b3ec0, "ret");

// 0x617090 stunt_back_seat_driver_diversion_type::on_game_event_5 (stack: this-like object, ..., handle)
unsafe fn i_617090(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ed = r.edi;
        let a3 = arg(a, 3);
        if a3 == 0 {
            r.eax = a3;
            return;
        }
        let ecx = rd(0x0217_03D4);
        r.eax = a3;
        r.ecx = ecx;
        if a3 != rd(o(ecx, 0xD74)) {
            return;
        }
        let below = bw(a, &[ed]);
        let obj = arg(a, 0);
        let mut s = St::of(r);
        s.eax = (rb(o(obj, 0x111C)) as i8 as i32) as u32;
        s.edi = obj;
        'pop: {
            if s.eax > 4 || rd(o(obj, 0x4C)) != 1 || rb(o(obj, 0x3CC)) != 2 {
                break 'pop;
            }
            s.edx = obj;
            cv(&mut s, 0x0098_E8A0, &[], &below);
            if (s.eax & 0xFF) != 0 {
                break 'pop;
            }
            s.edx = rd(o(obj, 0x44));
            s.ecx = rd(0x0252_78C8);
            let es = s.esi;
            s.esi = 0x0140_B9A4;
            cv(&mut s, 0x005E_3680, &[], &bw(a, &[es, ed]));
            let ok = (s.eax & 0xFF) != 0;
            s.esi = es;
            if ok {
                break 'pop;
            }
            if s.ecx == 5 {
                cv(&mut s, 0x00C9_6060, &[0x0140_B9A4, 0x0140_B9A8, 0x10], &below);
                s.edx = rd(o(obj, 0x44));
                s.ecx = rd(0x0252_78C8);
                wd((s.ecx as usize).wrapping_mul(4).wrapping_add(0x0140_B9A0), s.edx);
                out_all(&s, r);
                r.edi = ed;
                return;
            }
            s.edx = rd(o(obj, 0x44));
            s.ecx = s.ecx.wrapping_add(1);
            wd(0x0252_78C8, s.ecx);
            wd((s.ecx as usize).wrapping_mul(4).wrapping_add(0x0140_B9A0), s.edx);
        }
        out_all(&s, r);
        r.edi = ed;
    }
}
port!(IDX_617090, t_617090, e_617090, i_617090, "ret 0x18");

const IDX_428E40: usize = 0;
const IDX_433190: usize = 1;
const IDX_452570: usize = 2;
const IDX_45DA00: usize = 3;
const IDX_466010: usize = 4;
const IDX_4660F0: usize = 5;
const IDX_47FD90: usize = 6;
const IDX_47FDF0: usize = 7;
const IDX_47FEB0: usize = 8;
const IDX_47FF10: usize = 9;
const IDX_465AB0: usize = 10;
const IDX_46F0F0: usize = 11;
const IDX_488390: usize = 12;
const IDX_491580: usize = 13;
const IDX_48B190: usize = 14;
const IDX_49D3B0: usize = 15;
const IDX_4A1560: usize = 16;
const IDX_4A7A50: usize = 17;
const IDX_4A7C60: usize = 18;
const IDX_4810E0: usize = 19;
const IDX_481220: usize = 20;
const IDX_53C570: usize = 21;
const IDX_5778A0: usize = 22;
const IDX_5B6BB0: usize = 23;
const IDX_5843B0: usize = 24;
const IDX_5E6CD0: usize = 25;
const IDX_57D490: usize = 26;
const IDX_57B030: usize = 27;
const IDX_582500: usize = 28;
const IDX_619BF0: usize = 29;
const IDX_62B420: usize = 30;
const IDX_687FB0: usize = 31;
const IDX_638D60: usize = 32;
const IDX_6B03B0: usize = 33;
const IDX_6E9340: usize = 34;
const IDX_6EF4D0: usize = 35;
const IDX_8C4C80: usize = 36;
const IDX_918480: usize = 37;
const IDX_960A50: usize = 38;
const IDX_960DA0: usize = 39;
const IDX_8B1C10: usize = 40;
const IDX_93D2B0: usize = 41;
const IDX_940690: usize = 42;
const IDX_9545E0: usize = 43;
const IDX_89D290: usize = 44;
const IDX_955160: usize = 45;
const IDX_CEB570: usize = 46;
const IDX_CEB7D0: usize = 47;
const IDX_CEBB10: usize = 48;
const IDX_CED530: usize = 49;
const IDX_CED630: usize = 50;
const IDX_CEDAE0: usize = 51;
const IDX_CEDB70: usize = 52;
const IDX_CEB1B0: usize = 53;
const IDX_CEB4A0: usize = 54;
const IDX_CE2D70: usize = 55;
const IDX_BF0640: usize = 56;
const IDX_C06D10: usize = 57;
const IDX_84B4E0: usize = 58;
const IDX_B9BA30: usize = 59;
const IDX_51D210: usize = 60;
const IDX_9B3680: usize = 61;
const IDX_9B3710: usize = 62;
const IDX_62E9C0: usize = 63;
const IDX_48F2F0: usize = 64;
const IDX_435270: usize = 65;
const IDX_CE64A0: usize = 66;
const IDX_5DA500: usize = 67;
const IDX_5D3230: usize = 68;
const IDX_4371D0: usize = 69;
const IDX_5B3EC0: usize = 70;
const IDX_617090: usize = 71;
const IDX_6B0650: usize = 72;
const B_428E40: [u8; 68] = [
    0x33, 0xC9, 0x89, 0x0D, 0x6C, 0x18, 0xEE, 0x00, 0x89, 0x0D, 0x68, 0x18, 0xEE, 0x00, 0xB8, 0x70,
    0x18, 0xEE, 0x00, 0x8D, 0x51, 0x0D, 0x56, 0x85, 0xC9, 0x75, 0x09, 0x89, 0x00, 0x89, 0x40, 0x04,
    0x8B, 0xC8, 0xEB, 0x10, 0x8B, 0x71, 0x04, 0x89, 0x70, 0x04, 0x89, 0x08, 0x8B, 0x71, 0x04, 0x89,
    0x06, 0x89, 0x41, 0x04, 0x83, 0xC0, 0x1C, 0x83, 0xEA, 0x01, 0x75, 0xDB, 0x89, 0x0D, 0x6C, 0x18,
    0xEE, 0x00, 0x5E, 0xC3,
];
const B_433190: [u8; 62] = [
    0x33, 0xC9, 0x89, 0x48, 0x04, 0x83, 0xCA, 0xFF, 0x56, 0x89, 0x10, 0x8B, 0x35, 0xD0, 0xA6, 0x52,
    0x02, 0x89, 0x70, 0x08, 0x8B, 0x35, 0xD4, 0xA6, 0x52, 0x02, 0x89, 0x70, 0x0C, 0x8B, 0x35, 0xD8,
    0xA6, 0x52, 0x02, 0x89, 0x70, 0x10, 0x89, 0x50, 0x14, 0x89, 0x50, 0x18, 0x66, 0x89, 0x48, 0x20,
    0x8A, 0x48, 0x22, 0x80, 0xE1, 0xFE, 0x80, 0xC9, 0x02, 0x88, 0x48, 0x22, 0x5E, 0xC3,
];
const B_452570: [u8; 100] = [
    0x39, 0x05, 0x00, 0x2C, 0xEE, 0x00, 0x75, 0x16, 0x8B, 0x08, 0x3B, 0xC8, 0x75, 0x0A, 0x33, 0xD2,
    0x89, 0x15, 0x00, 0x2C, 0xEE, 0x00, 0xEB, 0x21, 0x89, 0x0D, 0x00, 0x2C, 0xEE, 0x00, 0x8B, 0x48,
    0x04, 0x33, 0xD2, 0x3B, 0xCA, 0x56, 0x74, 0x04, 0x8B, 0x30, 0x89, 0x31, 0x8B, 0x08, 0x3B, 0xCA,
    0x74, 0x06, 0x8B, 0x70, 0x04, 0x89, 0x71, 0x04, 0x5E, 0x8B, 0x0D, 0x04, 0x2C, 0xEE, 0x00, 0x3B,
    0xCA, 0x89, 0x50, 0x04, 0x89, 0x10, 0x75, 0x0B, 0x89, 0x00, 0x89, 0x40, 0x04, 0xA3, 0x04, 0x2C,
    0xEE, 0x00, 0xC3, 0x8B, 0x51, 0x04, 0x89, 0x50, 0x04, 0x89, 0x08, 0x8B, 0x51, 0x04, 0x89, 0x02,
    0x89, 0x41, 0x04, 0xC3,
];
const B_45DA00: [u8; 148] = [
    0xB9, 0x88, 0xF0, 0x53, 0x02, 0x89, 0x0D, 0x60, 0xF0, 0x53, 0x02, 0x89, 0x0D, 0xB4, 0xF0, 0x53,
    0x02, 0xB9, 0xB0, 0xF0, 0x53, 0x02, 0x89, 0x0D, 0x88, 0xF0, 0x53, 0x02, 0x89, 0x0D, 0xDC, 0xF0,
    0x53, 0x02, 0xB9, 0xD8, 0xF0, 0x53, 0x02, 0x89, 0x0D, 0xB0, 0xF0, 0x53, 0x02, 0x89, 0x0D, 0x04,
    0xF1, 0x53, 0x02, 0xB9, 0x00, 0xF1, 0x53, 0x02, 0xB8, 0x60, 0xF0, 0x53, 0x02, 0x89, 0x0D, 0xD8,
    0xF0, 0x53, 0x02, 0x89, 0x0D, 0x2C, 0xF1, 0x53, 0x02, 0xB9, 0x28, 0xF1, 0x53, 0x02, 0xA3, 0x1C,
    0x33, 0xEE, 0x00, 0xA3, 0x8C, 0xF0, 0x53, 0x02, 0x89, 0x0D, 0x00, 0xF1, 0x53, 0x02, 0x89, 0x0D,
    0x54, 0xF1, 0x53, 0x02, 0xB9, 0x50, 0xF1, 0x53, 0x02, 0xA3, 0x78, 0xF1, 0x53, 0x02, 0xB8, 0x78,
    0xF1, 0x53, 0x02, 0xC7, 0x05, 0x18, 0x33, 0xEE, 0x00, 0x00, 0x00, 0x00, 0x00, 0x89, 0x0D, 0x28,
    0xF1, 0x53, 0x02, 0x89, 0x0D, 0x7C, 0xF1, 0x53, 0x02, 0xA3, 0x50, 0xF1, 0x53, 0x02, 0xA3, 0x64,
    0xF0, 0x53, 0x02, 0xC3,
];
const B_466010: [u8; 29] = [
    0xD9, 0x44, 0x24, 0x04, 0x51, 0x8B, 0xCA, 0xD9, 0x1C, 0x24, 0xE8, 0x51, 0xA0, 0x01, 0x00, 0x83,
    0xC4, 0x04, 0x84, 0xC0, 0x75, 0x06, 0xC7, 0x02, 0xFF, 0x00, 0x00, 0x00, 0xC3,
];
const B_4660F0: [u8; 29] = [
    0xD9, 0x44, 0x24, 0x04, 0x51, 0x8B, 0xCE, 0xD9, 0x1C, 0x24, 0xE8, 0x21, 0xA1, 0x01, 0x00, 0x83,
    0xC4, 0x04, 0x84, 0xC0, 0x75, 0x06, 0xC7, 0x06, 0xFF, 0x00, 0x00, 0x00, 0xC3,
];
const B_47FD90: [u8; 82] = [
    0x8A, 0x01, 0x3C, 0xFF, 0x74, 0x4B, 0x8B, 0x09, 0xC1, 0xE9, 0x08, 0x74, 0x44, 0x0F, 0xB6, 0xC0,
    0x69, 0xC0, 0x9C, 0x01, 0x00, 0x00, 0x3B, 0x88, 0xAC, 0xB9, 0xEE, 0x00, 0x75, 0x33, 0x83, 0xB8,
    0xF8, 0xB8, 0xEE, 0x00, 0xFF, 0x74, 0x2A, 0xF6, 0x80, 0x8E, 0xBA, 0xEE, 0x00, 0x40, 0x75, 0x21,
    0xF6, 0x80, 0x8C, 0xBA, 0xEE, 0x00, 0x01, 0x75, 0x18, 0x66, 0x8B, 0x88, 0x90, 0xBA, 0xEE, 0x00,
    0x66, 0x81, 0xE1, 0xFF, 0xBF, 0x66, 0x81, 0xC9, 0x00, 0x20, 0x66, 0x89, 0x88, 0x90, 0xBA, 0xEE,
    0x00, 0xC3,
];
const B_47FDF0: [u8; 82] = [
    0x8A, 0x01, 0x3C, 0xFF, 0x74, 0x4B, 0x8B, 0x09, 0xC1, 0xE9, 0x08, 0x74, 0x44, 0x0F, 0xB6, 0xC0,
    0x69, 0xC0, 0x9C, 0x01, 0x00, 0x00, 0x3B, 0x88, 0xAC, 0xB9, 0xEE, 0x00, 0x75, 0x33, 0x83, 0xB8,
    0xF8, 0xB8, 0xEE, 0x00, 0xFF, 0x74, 0x2A, 0x83, 0x3D, 0x44, 0x6B, 0x52, 0x02, 0x00, 0x7F, 0x21,
    0xF6, 0x80, 0x8E, 0xBA, 0xEE, 0x00, 0x40, 0x74, 0x18, 0x66, 0x8B, 0x88, 0x90, 0xBA, 0xEE, 0x00,
    0x66, 0x81, 0xE1, 0xFF, 0xDF, 0x66, 0x81, 0xC9, 0x00, 0x40, 0x66, 0x89, 0x88, 0x90, 0xBA, 0xEE,
    0x00, 0xC3,
];
const B_47FEB0: [u8; 92] = [
    0x8A, 0x01, 0x3C, 0xFF, 0x74, 0x55, 0x8B, 0x09, 0xC1, 0xE9, 0x08, 0x74, 0x4E, 0x0F, 0xB6, 0xC0,
    0x69, 0xC0, 0x9C, 0x01, 0x00, 0x00, 0x3B, 0x88, 0xAC, 0xB9, 0xEE, 0x00, 0x75, 0x3D, 0x83, 0xB8,
    0xF8, 0xB8, 0xEE, 0x00, 0xFF, 0x74, 0x34, 0xF6, 0x80, 0x8E, 0xBA, 0xEE, 0x00, 0x80, 0x75, 0x2B,
    0x0F, 0xB7, 0x88, 0x90, 0xBA, 0xEE, 0x00, 0x8B, 0xD1, 0xD1, 0xEA, 0x0B, 0xD1, 0xF7, 0xC2, 0x00,
    0x08, 0x00, 0x00, 0x75, 0x16, 0x81, 0xC9, 0x00, 0x04, 0x00, 0x00, 0x66, 0x81, 0xA0, 0x8C, 0xBA,
    0xEE, 0x00, 0x7F, 0xFF, 0x66, 0x89, 0x88, 0x90, 0xBA, 0xEE, 0x00, 0xC3,
];
const B_47FF10: [u8; 112] = [
    0x85, 0xF6, 0x74, 0x6B, 0x33, 0xD2, 0x33, 0xC0, 0xEB, 0x06, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00,
    0x8B, 0x88, 0xB8, 0xB9, 0xEE, 0x00, 0x85, 0xC9, 0x74, 0x04, 0x3B, 0xF1, 0x74, 0x10, 0x05, 0x9C,
    0x01, 0x00, 0x00, 0x83, 0xC2, 0x01, 0x3D, 0x00, 0xCE, 0x00, 0x00, 0x72, 0xE3, 0xC3, 0x69, 0xD2,
    0x9C, 0x01, 0x00, 0x00, 0x81, 0xC2, 0xF8, 0xB8, 0xEE, 0x00, 0x74, 0x33, 0xF6, 0x82, 0x96, 0x01,
    0x00, 0x00, 0x80, 0x75, 0x2A, 0x0F, 0xB7, 0x82, 0x98, 0x01, 0x00, 0x00, 0x8B, 0xC8, 0xD1, 0xE9,
    0x0B, 0xC8, 0xF7, 0xC1, 0x00, 0x08, 0x00, 0x00, 0x75, 0x15, 0x0D, 0x00, 0x04, 0x00, 0x00, 0x66,
    0x81, 0xA2, 0x94, 0x01, 0x00, 0x00, 0x7F, 0xFF, 0x66, 0x89, 0x82, 0x98, 0x01, 0x00, 0x00, 0xC3,
];
const B_465AB0: [u8; 70] = [
    0x51, 0x8D, 0x04, 0x24, 0x50, 0x33, 0xC0, 0xE8, 0x74, 0x70, 0x77, 0x00, 0x8B, 0x4C, 0x24, 0x08,
    0x83, 0xE9, 0x00, 0x8B, 0xD0, 0x74, 0x25, 0x83, 0xE9, 0x01, 0x74, 0x16, 0x83, 0xE9, 0x01, 0x74,
    0x07, 0xB8, 0xFF, 0xFF, 0x00, 0x00, 0x59, 0xC3, 0xE8, 0xD3, 0x47, 0x01, 0x00, 0x0F, 0xB7, 0xC0,
    0x59, 0xC3, 0xE8, 0xC9, 0x54, 0x01, 0x00, 0x0F, 0xB7, 0xC0, 0x59, 0xC3, 0xE8, 0x5F, 0x3F, 0x01,
    0x00, 0x0F, 0xB7, 0xC0, 0x59, 0xC3,
];
const B_46F0F0: [u8; 40] = [
    0x51, 0x8D, 0x04, 0x24, 0x50, 0x33, 0xC0, 0xB9, 0x00, 0x82, 0xDD, 0x00, 0xE8, 0x2F, 0xDA, 0x76,
    0x00, 0x8B, 0xD0, 0xE8, 0x48, 0xA9, 0x00, 0x00, 0xD9, 0xEE, 0xD9, 0x1D, 0x50, 0x35, 0xEE, 0x00,
    0x66, 0xA3, 0x40, 0x9C, 0xE9, 0x00, 0x59, 0xC3,
];
const B_488390: [u8; 60] = [
    0x51, 0x56, 0x8D, 0x44, 0x24, 0x04, 0x50, 0x33, 0xC0, 0xE8, 0x92, 0x47, 0x75, 0x00, 0x66, 0x8B,
    0x0D, 0x68, 0x6B, 0x52, 0x02, 0x33, 0xC0, 0x66, 0x85, 0xC9, 0x76, 0x1A, 0x8B, 0x54, 0x24, 0x04,
    0x0F, 0xB7, 0xF0, 0x8B, 0x34, 0xB5, 0x58, 0x30, 0xF5, 0x00, 0x39, 0x16, 0x74, 0x0B, 0x83, 0xC0,
    0x01, 0x66, 0x3B, 0xC1, 0x72, 0xEA, 0x66, 0x33, 0xC0, 0x5E, 0x59, 0xC3,
];
const B_491580: [u8; 66] = [
    0x51, 0x56, 0x57, 0x50, 0x33, 0xD2, 0x8D, 0x44, 0x24, 0x0C, 0xE8, 0xA1, 0xB4, 0x74, 0x00, 0x66,
    0x8B, 0x3D, 0xCC, 0x6B, 0x52, 0x02, 0x33, 0xC0, 0x66, 0x85, 0xFF, 0x76, 0x1D, 0x8B, 0x54, 0x24,
    0x08, 0x8B, 0x35, 0x98, 0x38, 0xF5, 0x00, 0x0F, 0xB7, 0xC8, 0x8D, 0x0C, 0x89, 0x3B, 0x14, 0x8E,
    0x74, 0x0C, 0x83, 0xC0, 0x01, 0x66, 0x3B, 0xC7, 0x72, 0xED, 0x66, 0x0D, 0xFF, 0xFF, 0x5F, 0x5E,
    0x59, 0xC3,
];
const B_48B190: [u8; 48] = [
    0x8B, 0x0D, 0x84, 0x6B, 0x52, 0x02, 0x85, 0xC9, 0x57, 0x8B, 0xC1, 0x74, 0x1B, 0x8D, 0x49, 0x00,
    0x0F, 0xB7, 0x78, 0x0C, 0x3B, 0xFE, 0x75, 0x05, 0x39, 0x50, 0x10, 0x74, 0x0F, 0x8B, 0x40, 0x04,
    0x3B, 0xC1, 0x74, 0x04, 0x85, 0xC0, 0x75, 0xE8, 0x32, 0xC0, 0x5F, 0xC3, 0xB0, 0x01, 0x5F, 0xC3,
];
const B_49D3B0: [u8; 77] = [
    0x8B, 0x48, 0x44, 0xD9, 0xE8, 0x89, 0x0D, 0xB0, 0x5B, 0x5F, 0x02, 0x8B, 0x50, 0x14, 0x89, 0x15,
    0xB4, 0x5B, 0x5F, 0x02, 0x8B, 0x48, 0x18, 0x56, 0x89, 0x0D, 0xB8, 0x5B, 0x5F, 0x02, 0x8B, 0x50,
    0x1C, 0x57, 0x89, 0x15, 0xBC, 0x5B, 0x5F, 0x02, 0x8D, 0x70, 0x20, 0xB9, 0x09, 0x00, 0x00, 0x00,
    0xBF, 0xC0, 0x5B, 0x5F, 0x02, 0xF3, 0xA5, 0x8B, 0x40, 0x44, 0x51, 0xBA, 0x02, 0x00, 0x00, 0x00,
    0xD9, 0x1C, 0x24, 0x6A, 0x19, 0xE8, 0xE6, 0xD2, 0xFF, 0xFF, 0x5F, 0x5E, 0xC3,
];
const B_4A1560: [u8; 13] = [
    0xD9, 0x05, 0xDC, 0x97, 0xE9, 0x00, 0xD9, 0x1D, 0xA8, 0x5B, 0x5F, 0x02, 0xC3,
];
const B_4A7A50: [u8; 41] = [
    0x8B, 0x0D, 0x70, 0x6C, 0x52, 0x02, 0x33, 0xD2, 0x3B, 0xCA, 0x76, 0x1C, 0xA1, 0x74, 0x6C, 0x52,
    0x02, 0xD9, 0xEE, 0x83, 0xC0, 0x48, 0xD9, 0x10, 0x89, 0x50, 0xFC, 0xD9, 0x50, 0x04, 0x83, 0xC0,
    0x5C, 0x83, 0xE9, 0x01, 0x75, 0xF0, 0xDD, 0xD8, 0xC3,
];
const B_4A7C60: [u8; 41] = [
    0x8B, 0x0D, 0x70, 0x6C, 0x52, 0x02, 0x33, 0xD2, 0x3B, 0xCA, 0x76, 0x1C, 0xA1, 0x74, 0x6C, 0x52,
    0x02, 0xD9, 0xEE, 0x83, 0xC0, 0x54, 0xD9, 0x10, 0x89, 0x50, 0xFC, 0xD9, 0x50, 0x04, 0x83, 0xC0,
    0x5C, 0x83, 0xE9, 0x01, 0x75, 0xF0, 0xDD, 0xD8, 0xC3,
];
const B_4810E0: [u8; 143] = [
    0x8B, 0x0D, 0x04, 0x87, 0xEF, 0x00, 0x53, 0x56, 0x8B, 0x35, 0x50, 0x6B, 0x52, 0x02, 0x57, 0x8B,
    0xF8, 0x8B, 0x87, 0x60, 0x01, 0x00, 0x00, 0x8B, 0xDE, 0xC1, 0xE6, 0x05, 0x89, 0x44, 0x0E, 0x10,
    0x8B, 0x15, 0x60, 0x33, 0x77, 0x02, 0x68, 0x00, 0x08, 0x00, 0x00, 0x50, 0x8B, 0x42, 0x1C, 0xB9,
    0x60, 0x33, 0x77, 0x02, 0xFF, 0xD0, 0x85, 0xC0, 0x8B, 0x0D, 0x04, 0x87, 0xEF, 0x00, 0x89, 0x44,
    0x0E, 0x14, 0x74, 0x45, 0x57, 0x50, 0x8B, 0x44, 0x0E, 0x10, 0xE8, 0x41, 0xD0, 0x77, 0x00, 0xA1,
    0x04, 0x87, 0xEF, 0x00, 0x8B, 0x0D, 0x48, 0x6B, 0x52, 0x02, 0x8B, 0x11, 0x83, 0xC4, 0x08, 0x8D,
    0x7C, 0x06, 0x18, 0x57, 0x8B, 0x7C, 0x06, 0x10, 0x8B, 0x44, 0x06, 0x14, 0x6A, 0x00, 0x6A, 0x00,
    0x57, 0x50, 0x51, 0x8B, 0x4A, 0x28, 0xFF, 0xD1, 0x85, 0xC0, 0x7C, 0x0D, 0x8B, 0xC3, 0xE8, 0x1D,
    0xFF, 0xFF, 0xFF, 0xB0, 0x01, 0x5F, 0x5E, 0x5B, 0xC3, 0x5F, 0x5E, 0x32, 0xC0, 0x5B, 0xC3,
];
const B_481220: [u8; 128] = [
    0x8B, 0x0D, 0x04, 0x87, 0xEF, 0x00, 0x56, 0x8B, 0x35, 0x50, 0x6B, 0x52, 0x02, 0x57, 0x8B, 0xF8,
    0x8B, 0x87, 0x60, 0x01, 0x00, 0x00, 0xC1, 0xE6, 0x05, 0x89, 0x44, 0x0E, 0x04, 0x8B, 0x15, 0xB8,
    0x33, 0x77, 0x02, 0x6A, 0x04, 0x50, 0x8B, 0x42, 0x1C, 0xB9, 0xB8, 0x33, 0x77, 0x02, 0xFF, 0xD0,
    0x85, 0xC0, 0x8B, 0x0D, 0x04, 0x87, 0xEF, 0x00, 0x89, 0x44, 0x0E, 0x08, 0x74, 0x3D, 0x57, 0x50,
    0x8B, 0x44, 0x0E, 0x04, 0xE8, 0x07, 0xCF, 0x77, 0x00, 0xA1, 0x04, 0x87, 0xEF, 0x00, 0x8B, 0x0D,
    0x48, 0x6B, 0x52, 0x02, 0x8B, 0x11, 0x83, 0xC4, 0x08, 0x8D, 0x7C, 0x06, 0x0C, 0x57, 0x8B, 0x7C,
    0x06, 0x04, 0x8B, 0x44, 0x06, 0x08, 0x6A, 0x00, 0x6A, 0x00, 0x57, 0x50, 0x51, 0x8B, 0x4A, 0x24,
    0xFF, 0xD1, 0x85, 0xC0, 0x7C, 0x05, 0x5F, 0xB0, 0x01, 0x5E, 0xC3, 0x5F, 0x32, 0xC0, 0x5E, 0xC3,
];
const B_53C570: [u8; 46] = [
    0x8B, 0x0D, 0x8C, 0x8E, 0x40, 0x01, 0x33, 0xC0, 0x85, 0xC9, 0x56, 0x76, 0x19, 0x8B, 0x12, 0x90,
    0x8B, 0x34, 0x85, 0xB0, 0x90, 0x40, 0x01, 0x39, 0x96, 0x2C, 0x01, 0x00, 0x00, 0x74, 0x0B, 0x83,
    0xC0, 0x01, 0x3B, 0xC1, 0x72, 0xEA, 0x33, 0xC0, 0x5E, 0xC3, 0x8B, 0xC6, 0x5E, 0xC3,
];
const B_5778A0: [u8; 59] = [
    0x68, 0x70, 0x4A, 0x40, 0x00, 0x6A, 0x0C, 0xC7, 0x06, 0xAC, 0x86, 0xDE, 0x00, 0xA1, 0x0C, 0x63,
    0x3D, 0x03, 0x6A, 0x04, 0x8D, 0x8E, 0x60, 0x01, 0x00, 0x00, 0x51, 0x89, 0x86, 0x2C, 0x01, 0x00,
    0x00, 0xE8, 0x8A, 0xAB, 0xE8, 0xFF, 0x8B, 0x15, 0x08, 0x63, 0x3D, 0x03, 0x89, 0x96, 0x90, 0x01,
    0x00, 0x00, 0xC7, 0x06, 0x5C, 0x94, 0xDE, 0x00, 0x8B, 0xC6, 0xC3,
];
const B_5B6BB0: [u8; 59] = [
    0x68, 0x70, 0x4A, 0x40, 0x00, 0x6A, 0x0C, 0xC7, 0x06, 0xAC, 0x86, 0xDE, 0x00, 0xA1, 0x0C, 0x63,
    0x3D, 0x03, 0x6A, 0x04, 0x8D, 0x8E, 0x60, 0x01, 0x00, 0x00, 0x51, 0x89, 0x86, 0x2C, 0x01, 0x00,
    0x00, 0xE8, 0x7A, 0xB8, 0xE4, 0xFF, 0x8B, 0x15, 0x08, 0x63, 0x3D, 0x03, 0x89, 0x96, 0x90, 0x01,
    0x00, 0x00, 0xC7, 0x06, 0xDC, 0xD4, 0xDE, 0x00, 0x8B, 0xC6, 0xC3,
];
const B_5843B0: [u8; 5] = [
    0x32, 0xC0, 0xC2, 0x04, 0x00,
];
const B_5E6CD0: [u8; 159] = [
    0x85, 0xF6, 0x57, 0x8B, 0xF9, 0x0F, 0x84, 0x90, 0x00, 0x00, 0x00, 0x8B, 0xCE, 0x81, 0xE1, 0xFF,
    0x0F, 0x00, 0x00, 0xC1, 0xE1, 0x04, 0x8B, 0x91, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xD2, 0x8D, 0x89,
    0x64, 0x9C, 0x14, 0x02, 0x74, 0x75, 0x39, 0x72, 0x44, 0x75, 0x70, 0x83, 0x7A, 0x4C, 0x05, 0x75,
    0x6A, 0x8B, 0x54, 0x24, 0x08, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x40, 0x04, 0x00, 0x00,
    0x00, 0x00, 0x89, 0x78, 0x08, 0x89, 0x70, 0x14, 0x89, 0x50, 0x18, 0x8B, 0x11, 0x85, 0xD2, 0x74,
    0x05, 0x39, 0x72, 0x44, 0x74, 0x04, 0x33, 0xC9, 0xEB, 0x0E, 0x33, 0xC9, 0x83, 0x7A, 0x4C, 0x05,
    0x0F, 0x95, 0xC1, 0x83, 0xE9, 0x01, 0x23, 0xCA, 0x8B, 0x89, 0x28, 0x8C, 0x00, 0x00, 0x89, 0x48,
    0x10, 0x8B, 0x50, 0x1C, 0x83, 0xE7, 0x07, 0x81, 0xE2, 0x1F, 0xFF, 0xFF, 0xFF, 0x8B, 0xCF, 0xC1,
    0xE1, 0x05, 0x0B, 0xD1, 0x83, 0xCA, 0x1F, 0x89, 0x50, 0x1C, 0x8B, 0x50, 0x20, 0x81, 0xE2, 0x1F,
    0xFF, 0xFF, 0xFF, 0x0B, 0xD1, 0x83, 0xCA, 0x1F, 0x89, 0x50, 0x20, 0x5F, 0xC2, 0x04, 0x00,
];
const B_57D490: [u8; 83] = [
    0x53, 0x55, 0x8B, 0xE9, 0x33, 0xDB, 0x39, 0x5D, 0x28, 0xC6, 0x45, 0x04, 0x01, 0xC6, 0x85, 0x98,
    0x00, 0x00, 0x00, 0x00, 0x76, 0x3A, 0x56, 0x57, 0x8D, 0x7D, 0x2C, 0xEB, 0x03, 0x8D, 0x49, 0x00,
    0x8B, 0x77, 0x28, 0xE8, 0x78, 0x4C, 0x22, 0x00, 0x8B, 0x0F, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0x6A,
    0x00, 0x6A, 0x03, 0xFF, 0xD2, 0x8B, 0x40, 0x44, 0x50, 0x6A, 0x01, 0xE8, 0xE0, 0xFF, 0x3A, 0x00,
    0x83, 0xC3, 0x01, 0x83, 0xC4, 0x10, 0x83, 0xC7, 0x04, 0x3B, 0x5D, 0x28, 0x72, 0xD2, 0x5F, 0x5E,
    0x5D, 0x5B, 0xC3,
];
const B_57B030: [u8; 106] = [
    0x53, 0x55, 0x8B, 0xE9, 0x33, 0xDB, 0x39, 0x5D, 0x24, 0xC6, 0x45, 0x04, 0x01, 0xC6, 0x85, 0xE8,
    0x00, 0x00, 0x00, 0x00, 0x76, 0x51, 0x56, 0x57, 0x8D, 0x7D, 0x50, 0xEB, 0x03, 0x8D, 0x49, 0x00,
    0x8B, 0x77, 0x44, 0xE8, 0xD8, 0x70, 0x22, 0x00, 0x8B, 0x0F, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0x6A,
    0x00, 0x6A, 0x03, 0xFF, 0xD2, 0x8B, 0x40, 0x44, 0x50, 0x6A, 0x02, 0xE8, 0x40, 0x24, 0x3B, 0x00,
    0x8B, 0x4F, 0x14, 0x8B, 0x11, 0x8B, 0x42, 0x20, 0x83, 0xC4, 0x10, 0x6A, 0x00, 0xFF, 0xD0, 0x8B,
    0x0F, 0x8B, 0x11, 0x8B, 0x42, 0x20, 0x6A, 0x00, 0xFF, 0xD0, 0x83, 0xC3, 0x01, 0x83, 0xC7, 0x04,
    0x3B, 0x5D, 0x24, 0x72, 0xBB, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3,
];
const B_582500: [u8; 119] = [
    0x53, 0x8B, 0xD9, 0x55, 0x33, 0xED, 0x39, 0x6B, 0x24, 0xC6, 0x43, 0x04, 0x01, 0xC6, 0x83, 0xEC,
    0x00, 0x00, 0x00, 0x00, 0x76, 0x5B, 0x56, 0x57, 0x8D, 0x7B, 0x50, 0xEB, 0x03, 0x8D, 0x49, 0x00,
    0x8B, 0x77, 0x44, 0xE8, 0x08, 0xFC, 0x21, 0x00, 0x8B, 0x0F, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0x6A,
    0x00, 0x6A, 0x03, 0xFF, 0xD2, 0x8B, 0x40, 0x44, 0x50, 0x6A, 0x02, 0xE8, 0x70, 0xAF, 0x3A, 0x00,
    0x8B, 0x4F, 0x14, 0x8B, 0x11, 0x8B, 0x42, 0x20, 0x83, 0xC4, 0x10, 0x6A, 0x00, 0xFF, 0xD0, 0x8B,
    0x0F, 0x8B, 0x11, 0x8B, 0x42, 0x20, 0x6A, 0x00, 0xFF, 0xD0, 0x83, 0xC5, 0x01, 0x83, 0xC7, 0x04,
    0x3B, 0x6B, 0x24, 0x72, 0xBB, 0x5F, 0x5E, 0x5D, 0xC7, 0x43, 0x24, 0x00, 0x00, 0x00, 0x00, 0x5B,
    0xC3, 0x89, 0x6B, 0x24, 0x5D, 0x5B, 0xC3,
];
const B_619BF0: [u8; 39] = [
    0x56, 0x8B, 0xF1, 0x80, 0x7E, 0x18, 0x00, 0x74, 0x08, 0x56, 0xE8, 0x71, 0x01, 0x00, 0x00, 0x5E,
    0xC3, 0xE8, 0x1A, 0x00, 0x00, 0x00, 0x84, 0xC0, 0x74, 0x0B, 0xC7, 0x46, 0x28, 0x00, 0x00, 0x00,
    0x00, 0xC6, 0x46, 0x18, 0x01, 0x5E, 0xC3,
];
const B_62B420: [u8; 98] = [
    0x8B, 0x88, 0x94, 0x00, 0x00, 0x00, 0x3B, 0x0D, 0x74, 0xBC, 0x40, 0x01, 0x8B, 0x90, 0x98, 0x00,
    0x00, 0x00, 0x56, 0x0F, 0x92, 0xC1, 0x3B, 0x15, 0x78, 0xBC, 0x40, 0x01, 0x57, 0x73, 0x28, 0x84,
    0xC9, 0x74, 0x12, 0xBF, 0xD8, 0x86, 0xDF, 0x00, 0xBE, 0xA8, 0x87, 0xDF, 0x00, 0xE8, 0x8E, 0x95,
    0x1C, 0x00, 0x5F, 0x5E, 0xC3, 0xBF, 0xD8, 0x87, 0xDF, 0x00, 0xBE, 0x88, 0x88, 0xDF, 0x00, 0xE8,
    0x7C, 0x95, 0x1C, 0x00, 0x5F, 0x5E, 0xC3, 0x84, 0xC9, 0x74, 0x12, 0xBF, 0xA8, 0x88, 0xDF, 0x00,
    0xBE, 0x58, 0x89, 0xDF, 0x00, 0xE8, 0x66, 0x95, 0x1C, 0x00, 0x5F, 0x5E, 0xC3, 0x5F, 0x33, 0xC0,
    0x5E, 0xC3,
];
const B_687FB0: [u8; 84] = [
    0xF7, 0x05, 0x40, 0x6A, 0x7A, 0x02, 0x00, 0x02, 0x00, 0x00, 0x56, 0x8B, 0xF0, 0x74, 0x43, 0x85,
    0xF6, 0x74, 0x3F, 0xE8, 0x58, 0xE7, 0x17, 0x00, 0x84, 0xC0, 0x74, 0x36, 0x6A, 0x01, 0x81, 0xC6,
    0xF8, 0x00, 0x00, 0x00, 0x56, 0xE8, 0x86, 0x80, 0xDB, 0xFF, 0x6A, 0x01, 0x56, 0xE8, 0xBE, 0x81,
    0xDB, 0xFF, 0x6A, 0x01, 0x56, 0xE8, 0xF6, 0x82, 0xDB, 0xFF, 0x6A, 0x00, 0x56, 0xE8, 0xAE, 0x86,
    0xDB, 0xFF, 0x6A, 0x01, 0x56, 0xE8, 0x26, 0x89, 0xDB, 0xFF, 0x6A, 0x01, 0x56, 0xE8, 0x5E, 0x8A,
    0xDB, 0xFF, 0x5E, 0xC3,
];
const B_638D60: [u8; 113] = [
    0x55, 0x57, 0x8B, 0xF9, 0x33, 0xED, 0x39, 0xAF, 0xA4, 0x01, 0x00, 0x00, 0x76, 0x4F, 0x53, 0x56,
    0x8D, 0x5F, 0x24, 0x8B, 0x0B, 0x85, 0xC9, 0x74, 0x34, 0x8B, 0xC1, 0x25, 0xFF, 0x0F, 0x00, 0x00,
    0xC1, 0xE0, 0x04, 0x8B, 0x80, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x20, 0x39, 0x48, 0x44,
    0x75, 0x1B, 0x83, 0x78, 0x4C, 0x07, 0x75, 0x15, 0x80, 0x7C, 0x24, 0x14, 0x00, 0x74, 0x09, 0x8B,
    0xF0, 0xE8, 0x3A, 0x2F, 0x43, 0x00, 0xEB, 0x05, 0xE8, 0xB3, 0x2F, 0x43, 0x00, 0x83, 0xC5, 0x01,
    0x83, 0xC3, 0x04, 0x3B, 0xAF, 0xA4, 0x01, 0x00, 0x00, 0x72, 0xB8, 0x5E, 0x5B, 0x8A, 0x44, 0x24,
    0x0C, 0x84, 0xC0, 0x0F, 0x94, 0xC1, 0x88, 0x47, 0x20, 0x88, 0x4F, 0x21, 0x5F, 0x5D, 0xC2, 0x04,
    0x00,
];
const B_6B03B0: [u8; 85] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x57, 0x33, 0xFF, 0x39, 0x3D, 0xDC, 0x7C, 0x52, 0x02, 0x7E,
    0x37, 0xBE, 0xC0, 0x19, 0x45, 0x01, 0x8B, 0xC6, 0x8D, 0x50, 0x01, 0xEB, 0x03, 0x8D, 0x49, 0x00,
    0x8A, 0x08, 0x83, 0xC0, 0x01, 0x84, 0xC9, 0x75, 0xF7, 0x2B, 0xC2, 0x50, 0x53, 0x56, 0xE8, 0xDD,
    0x82, 0x5E, 0x00, 0x83, 0xC4, 0x0C, 0x85, 0xC0, 0x74, 0x15, 0x83, 0xC7, 0x01, 0x83, 0xC6, 0x10,
    0x3B, 0x3D, 0xDC, 0x7C, 0x52, 0x02, 0x7C, 0xCE, 0x5F, 0x5E, 0x83, 0xC8, 0xFF, 0x5B, 0xC3, 0x8B,
    0xC7, 0x5F, 0x5E, 0x5B, 0xC3,
];
const B_6E9340: [u8; 24] = [
    0x85, 0xC0, 0x7C, 0x11, 0x3B, 0x05, 0x6C, 0x7D, 0x52, 0x02, 0x7D, 0x09, 0x6B, 0xC0, 0x54, 0x05,
    0x00, 0x88, 0x5B, 0x01, 0xC3, 0x33, 0xC0, 0xC3,
];
const B_6EF4D0: [u8; 49] = [
    0x85, 0xC0, 0x74, 0x2A, 0x50, 0x68, 0x78, 0x05, 0x8F, 0x02, 0xE8, 0x81, 0x7C, 0x51, 0x00, 0x0F,
    0xB7, 0xC0, 0x66, 0x85, 0xC0, 0x7C, 0x17, 0x66, 0x3B, 0x05, 0x74, 0x7D, 0x52, 0x02, 0x7D, 0x0E,
    0x0F, 0xBF, 0xC0, 0x8D, 0x04, 0x80, 0x8D, 0x04, 0x85, 0x90, 0xB0, 0x68, 0x01, 0xC3, 0x33, 0xC0,
    0xC3,
];
const B_8C4C80: [u8; 57] = [
    0x8B, 0x44, 0x24, 0x04, 0x56, 0x8B, 0xF1, 0x50, 0x56, 0xE8, 0x32, 0x00, 0x00, 0x00, 0x83, 0xF8,
    0xFF, 0x74, 0x20, 0x6B, 0xC0, 0x34, 0x03, 0x86, 0x50, 0x01, 0x00, 0x00, 0x74, 0x15, 0x57, 0xBF,
    0x80, 0x0E, 0xE3, 0x00, 0xBE, 0xD0, 0x0E, 0xE3, 0x00, 0xE8, 0x32, 0xFD, 0xF2, 0xFF, 0x5F, 0x5E,
    0xC2, 0x04, 0x00, 0x33, 0xC0, 0x5E, 0xC2, 0x04, 0x00,
];
const B_918480: [u8; 55] = [
    0x51, 0x56, 0x8D, 0x44, 0x24, 0x04, 0x50, 0x33, 0xC0, 0xE8, 0xA2, 0x46, 0x2C, 0x00, 0x8B, 0x15,
    0xB8, 0x95, 0x52, 0x02, 0x33, 0xC0, 0x85, 0xD2, 0x7E, 0x17, 0x8B, 0x74, 0x24, 0x04, 0xB9, 0x44,
    0xDA, 0xAC, 0x02, 0x39, 0x31, 0x74, 0x0D, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x60, 0x3B, 0xC2, 0x7C,
    0xF2, 0x83, 0xC8, 0xFF, 0x5E, 0x59, 0xC3,
];
const B_960A50: [u8; 45] = [
    0x33, 0xC0, 0x89, 0x81, 0x0C, 0x11, 0x00, 0x00, 0x89, 0x81, 0x10, 0x11, 0x00, 0x00, 0x89, 0x81,
    0xC0, 0x00, 0x00, 0x00, 0x89, 0x81, 0xC4, 0x00, 0x00, 0x00, 0x89, 0x81, 0xC8, 0x00, 0x00, 0x00,
    0x89, 0x81, 0xCC, 0x00, 0x00, 0x00, 0x89, 0x81, 0xD0, 0x00, 0x00, 0x00, 0xC3,
];
const B_960DA0: [u8; 62] = [
    0x56, 0x33, 0xF6, 0x8B, 0x04, 0xB5, 0xD0, 0x0B, 0xDD, 0x00, 0x57, 0x50, 0xE8, 0x7F, 0x82, 0x33,
    0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x22, 0x8B, 0x0C, 0xB5, 0xF0, 0x0B, 0xDD, 0x00, 0x57,
    0x51, 0xE8, 0x6A, 0x82, 0x33, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x0D, 0x83, 0xC6, 0x01,
    0x83, 0xFE, 0x08, 0x7C, 0xCE, 0x83, 0xC8, 0xFF, 0x5E, 0xC3, 0x8B, 0xC6, 0x5E, 0xC3,
];
const B_8B1C10: [u8; 24] = [
    0x83, 0x79, 0x7C, 0x00, 0x7E, 0x0F, 0x80, 0xB9, 0x84, 0x00, 0x00, 0x00, 0xFF, 0x74, 0x06, 0xB8,
    0x01, 0x00, 0x00, 0x00, 0xC3, 0x33, 0xC0, 0xC3,
];
const B_93D2B0: [u8; 91] = [
    0xA0, 0x48, 0x8B, 0x52, 0x02, 0x3C, 0x01, 0x75, 0x10, 0x8A, 0x0D, 0x49, 0x8B, 0x52, 0x02, 0x84,
    0xC9, 0x75, 0x06, 0xB8, 0x0C, 0x00, 0x00, 0x00, 0xC3, 0xA1, 0x60, 0x3C, 0x7B, 0x02, 0x85, 0xC0,
    0x74, 0x1B, 0x83, 0x78, 0x3C, 0x01, 0x75, 0x15, 0x8B, 0x88, 0x90, 0x00, 0x00, 0x00, 0x8B, 0x11,
    0x8B, 0x42, 0x04, 0xFF, 0xD0, 0x83, 0xF8, 0x0D, 0x75, 0x03, 0x33, 0xC0, 0xC3, 0xE8, 0xDE, 0xA8,
    0x09, 0x00, 0x85, 0xC0, 0x74, 0xCD, 0xD9, 0x05, 0xA0, 0xC6, 0xE5, 0x00, 0x6A, 0x0C, 0x51, 0xD9,
    0x1C, 0x24, 0xE8, 0xC9, 0x15, 0x00, 0x00, 0x83, 0xC4, 0x08, 0xC3,
];
const B_940690: [u8; 35] = [
    0xA1, 0x0C, 0x0A, 0xBE, 0x02, 0x85, 0xC0, 0x74, 0x19, 0xB9, 0x01, 0x00, 0x00, 0x00, 0x8B, 0xFF,
    0x01, 0x48, 0x04, 0x8B, 0x40, 0x60, 0x3B, 0x05, 0x0C, 0x0A, 0xBE, 0x02, 0x74, 0x04, 0x85, 0xC0,
    0x75, 0xEE, 0xC3,
];
const B_9545E0: [u8; 21] = [
    0x8B, 0x44, 0x24, 0x08, 0x8B, 0x54, 0x24, 0x04, 0x6A, 0x00, 0x50, 0x52, 0x51, 0xE8, 0xCE, 0xE6,
    0xFF, 0xFF, 0xC2, 0x08, 0x00,
];
const B_89D290: [u8; 50] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x57, 0x8B, 0x7B, 0x10, 0x85, 0xFF, 0x74, 0x1E, 0x80, 0x7B, 0x14,
    0x00, 0x75, 0x18, 0x56, 0x8B, 0x71, 0x04, 0xE8, 0x94, 0x82, 0x18, 0x00, 0x84, 0xC0, 0x5E, 0x74,
    0x0A, 0x6A, 0x01, 0x6A, 0x01, 0x53, 0xE8, 0x25, 0xA7, 0x1B, 0x00, 0x5F, 0xB0, 0x01, 0x5B, 0xC2,
    0x04, 0x00,
];
const B_955160: [u8; 143] = [
    0x56, 0x8B, 0xF1, 0x8B, 0x86, 0xC0, 0x00, 0x00, 0x00, 0x8B, 0x4E, 0x44, 0x50, 0x51, 0xBA, 0x04,
    0x00, 0x00, 0x00, 0xE8, 0xA8, 0x44, 0xB8, 0xFF, 0x8B, 0x8E, 0xBC, 0x00, 0x00, 0x00, 0x83, 0x8E,
    0x80, 0x00, 0x00, 0x00, 0x02, 0x8B, 0x11, 0x8B, 0x42, 0x20, 0x83, 0xC4, 0x08, 0x6A, 0x00, 0xFF,
    0xD0, 0x8A, 0x0D, 0x48, 0x8B, 0x52, 0x02, 0x80, 0xF9, 0x01, 0x75, 0x15, 0x8B, 0x4E, 0x44, 0xE8,
    0x1C, 0x15, 0xEB, 0xFF, 0x84, 0xC0, 0x75, 0x09, 0xF6, 0x86, 0x80, 0x00, 0x00, 0x00, 0x80, 0x75,
    0x3C, 0x8B, 0x86, 0x80, 0x00, 0x00, 0x00, 0xA8, 0x01, 0x75, 0x32, 0x83, 0xC8, 0x03, 0x89, 0x86,
    0x80, 0x00, 0x00, 0x00, 0xA1, 0xEC, 0x95, 0x52, 0x02, 0x85, 0xC0, 0x75, 0x0E, 0x89, 0x76, 0x0C,
    0x89, 0x76, 0x10, 0x89, 0x35, 0xEC, 0x95, 0x52, 0x02, 0x5E, 0xC3, 0x8B, 0x50, 0x10, 0x89, 0x56,
    0x10, 0x89, 0x46, 0x0C, 0x8B, 0x48, 0x10, 0x89, 0x71, 0x0C, 0x89, 0x70, 0x10, 0x5E, 0xC3,
];
const B_CEB570: [u8; 56] = [
    0x85, 0xC9, 0x7C, 0x33, 0xB8, 0x85, 0x91, 0x76, 0xAC, 0xF7, 0xE9, 0x03, 0xD1, 0xC1, 0xFA, 0x07,
    0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x69, 0xC0, 0xBE, 0x00, 0x00, 0x00, 0x2B, 0xC8, 0x69,
    0xC9, 0xE8, 0x05, 0x00, 0x00, 0x81, 0xC1, 0x40, 0xD2, 0x40, 0x03, 0x74, 0x0A, 0x8B, 0x54, 0x24,
    0x04, 0x52, 0xE8, 0x99, 0x94, 0xFF, 0xFF, 0xC3,
];
const B_CEB7D0: [u8; 61] = [
    0x85, 0xC9, 0x7C, 0x29, 0xB8, 0x85, 0x91, 0x76, 0xAC, 0xF7, 0xE9, 0x03, 0xD1, 0xC1, 0xFA, 0x07,
    0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x69, 0xC0, 0xBE, 0x00, 0x00, 0x00, 0x2B, 0xC8, 0x69,
    0xC9, 0xE8, 0x05, 0x00, 0x00, 0x81, 0xC1, 0x40, 0xD2, 0x40, 0x03, 0x75, 0x04, 0x83, 0xC8, 0xFF,
    0xC3, 0x8B, 0x54, 0x24, 0x04, 0x52, 0x51, 0xE8, 0x54, 0x56, 0xFF, 0xFF, 0xC3,
];
const B_CEBB10: [u8; 73] = [
    0x85, 0xC9, 0x7C, 0x39, 0xB8, 0x85, 0x91, 0x76, 0xAC, 0xF7, 0xE9, 0x03, 0xD1, 0xC1, 0xFA, 0x07,
    0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x69, 0xC0, 0xBE, 0x00, 0x00, 0x00, 0x2B, 0xC8, 0x69,
    0xC9, 0xE8, 0x05, 0x00, 0x00, 0x81, 0xC1, 0x40, 0xD2, 0x40, 0x03, 0x74, 0x10, 0x8A, 0x81, 0x51,
    0x02, 0x00, 0x00, 0x84, 0xC0, 0x75, 0x09, 0xC7, 0x06, 0x00, 0x00, 0x00, 0x00, 0x33, 0xC0, 0xC3,
    0x8B, 0x49, 0x0C, 0x89, 0x0E, 0x0F, 0xB6, 0xC0, 0xC3,
];
const B_CED530: [u8; 70] = [
    0x85, 0xC9, 0x7C, 0x29, 0xB8, 0x85, 0x91, 0x76, 0xAC, 0xF7, 0xE9, 0x03, 0xD1, 0xC1, 0xFA, 0x07,
    0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x69, 0xC0, 0xBE, 0x00, 0x00, 0x00, 0x2B, 0xC8, 0x69,
    0xC9, 0xE8, 0x05, 0x00, 0x00, 0x81, 0xC1, 0x40, 0xD2, 0x40, 0x03, 0x75, 0x04, 0x83, 0xC8, 0xFF,
    0xC3, 0x8B, 0x44, 0x24, 0x04, 0x57, 0x8B, 0xF9, 0xE8, 0x43, 0x9C, 0xFF, 0xFF, 0x85, 0xC0, 0x5F,
    0x74, 0xEB, 0x8B, 0x40, 0x04, 0xC3,
];
const B_CED630: [u8; 73] = [
    0x85, 0xC9, 0x7C, 0x29, 0xB8, 0x85, 0x91, 0x76, 0xAC, 0xF7, 0xE9, 0x03, 0xD1, 0xC1, 0xFA, 0x07,
    0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x69, 0xC0, 0xBE, 0x00, 0x00, 0x00, 0x2B, 0xC8, 0x69,
    0xC9, 0xE8, 0x05, 0x00, 0x00, 0x81, 0xC1, 0x40, 0xD2, 0x40, 0x03, 0x75, 0x03, 0x32, 0xC0, 0xC3,
    0x8B, 0x44, 0x24, 0x04, 0x57, 0x8B, 0xF9, 0xE8, 0x84, 0x9B, 0xFF, 0xFF, 0x85, 0xC0, 0x5F, 0x74,
    0xEC, 0x8B, 0x40, 0x04, 0xE9, 0xA7, 0x76, 0xFF, 0xFF,
];
const B_CEDAE0: [u8; 66] = [
    0x85, 0xC9, 0x7C, 0x3D, 0xB8, 0x85, 0x91, 0x76, 0xAC, 0xF7, 0xE9, 0x03, 0xD1, 0xC1, 0xFA, 0x07,
    0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x69, 0xC0, 0xBE, 0x00, 0x00, 0x00, 0x2B, 0xC8, 0x69,
    0xC9, 0xE8, 0x05, 0x00, 0x00, 0x81, 0xC1, 0x40, 0xD2, 0x40, 0x03, 0x74, 0x14, 0x8B, 0x54, 0x24,
    0x0C, 0x8B, 0x44, 0x24, 0x08, 0x52, 0x8B, 0x54, 0x24, 0x08, 0x50, 0x52, 0xE8, 0xEF, 0xC2, 0xFF,
    0xFF, 0xC3,
];
const B_CEDB70: [u8; 67] = [
    0x51, 0x85, 0xC9, 0x57, 0x7C, 0x3A, 0xB8, 0x85, 0x91, 0x76, 0xAC, 0xF7, 0xE9, 0x03, 0xD1, 0xC1,
    0xFA, 0x07, 0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x69, 0xC0, 0xBE, 0x00, 0x00, 0x00, 0x2B,
    0xC8, 0x69, 0xC9, 0xE8, 0x05, 0x00, 0x00, 0x81, 0xC1, 0x40, 0xD2, 0x40, 0x03, 0x74, 0x11, 0xD9,
    0x44, 0x24, 0x0C, 0x6A, 0x01, 0x51, 0x8B, 0xF9, 0xD9, 0x1C, 0x24, 0xE8, 0x80, 0xBC, 0xFF, 0xFF,
    0x5F, 0x59, 0xC3,
];
const B_CEB1B0: [u8; 70] = [
    0x8B, 0x15, 0x34, 0xA6, 0x52, 0x02, 0x33, 0xC0, 0x8D, 0x0C, 0xD5, 0x00, 0x00, 0x00, 0x00, 0x2B,
    0xCA, 0x8D, 0x0C, 0x8D, 0x00, 0xFA, 0x36, 0x02, 0x89, 0x01, 0x89, 0x41, 0x04, 0x89, 0x41, 0x08,
    0x89, 0x41, 0x0C, 0x89, 0x41, 0x10, 0x89, 0x41, 0x14, 0x83, 0xC2, 0x01, 0x89, 0x41, 0x18, 0x8D,
    0x04, 0xD5, 0x00, 0x00, 0x00, 0x00, 0x2B, 0xC2, 0x89, 0x15, 0x34, 0xA6, 0x52, 0x02, 0x8D, 0x04,
    0x85, 0xE4, 0xF9, 0x36, 0x02, 0xC3,
];
const B_CEB4A0: [u8; 35] = [
    0x85, 0xC0, 0x7C, 0x1C, 0x3B, 0x05, 0x64, 0x18, 0x4E, 0x02, 0x7D, 0x14, 0xC1, 0xE0, 0x05, 0x05,
    0x00, 0x2F, 0x4F, 0x02, 0x85, 0xC0, 0x74, 0x08, 0x83, 0x78, 0x1C, 0x00, 0x0F, 0x95, 0xC0, 0xC3,
    0x32, 0xC0, 0xC3,
];
const B_CE2D70: [u8; 63] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x33, 0xF6, 0x39, 0x35, 0x68, 0xC9, 0x4E, 0x02, 0x57, 0x7E,
    0x21, 0xBF, 0x00, 0xEB, 0x51, 0x02, 0x53, 0x57, 0xE8, 0xA3, 0x62, 0xFB, 0xFF, 0x83, 0xC4, 0x08,
    0x85, 0xC0, 0x74, 0x15, 0x83, 0xC6, 0x01, 0x83, 0xC7, 0x20, 0x3B, 0x35, 0x68, 0xC9, 0x4E, 0x02,
    0x7C, 0xE4, 0x5F, 0x5E, 0x83, 0xC8, 0xFF, 0x5B, 0xC3, 0x5F, 0x8B, 0xC6, 0x5E, 0x5B, 0xC3,
];
const B_BF0640: [u8; 202] = [
    0xF3, 0x0F, 0x10, 0x05, 0x1C, 0xC0, 0xE5, 0x00, 0x33, 0xC0, 0xF3, 0x0F, 0x11, 0x05, 0x80, 0x43,
    0xE8, 0x00, 0xF3, 0x0F, 0x11, 0x05, 0x7C, 0x43, 0xE8, 0x00, 0xF3, 0x0F, 0x10, 0x05, 0x48, 0x34,
    0xDD, 0x00, 0xF3, 0x0F, 0x11, 0x05, 0x88, 0x43, 0xE8, 0x00, 0xF3, 0x0F, 0x10, 0x05, 0x8C, 0x51,
    0xDD, 0x00, 0xF3, 0x0F, 0x11, 0x05, 0x8C, 0x43, 0xE8, 0x00, 0xF3, 0x0F, 0x10, 0x05, 0x18, 0xC0,
    0xE5, 0x00, 0xF3, 0x0F, 0x11, 0x05, 0x90, 0x43, 0xE8, 0x00, 0xF3, 0x0F, 0x10, 0x05, 0x50, 0x48,
    0xE4, 0x00, 0xF3, 0x0F, 0x11, 0x05, 0x94, 0x43, 0xE8, 0x00, 0x0F, 0x57, 0xC0, 0xA3, 0xC0, 0xA3,
    0x52, 0x02, 0xA3, 0xC8, 0xA3, 0x52, 0x02, 0xA3, 0xD4, 0xA3, 0x52, 0x02, 0xF3, 0x0F, 0x11, 0x05,
    0xD8, 0xA3, 0x52, 0x02, 0xA3, 0x88, 0x5B, 0x34, 0x02, 0xA3, 0x8C, 0x5B, 0x34, 0x02, 0xA3, 0x90,
    0x5B, 0x34, 0x02, 0xA3, 0x94, 0x5B, 0x34, 0x02, 0xA3, 0x98, 0x5B, 0x34, 0x02, 0xA3, 0x9C, 0x5B,
    0x34, 0x02, 0xA3, 0xA0, 0x5B, 0x34, 0x02, 0xA3, 0xA4, 0x5B, 0x34, 0x02, 0xA3, 0xA8, 0x5B, 0x34,
    0x02, 0xA3, 0xAC, 0x5B, 0x34, 0x02, 0xA3, 0xB0, 0x5B, 0x34, 0x02, 0xA3, 0xB4, 0x5B, 0x34, 0x02,
    0xA3, 0xB8, 0x5B, 0x34, 0x02, 0xA3, 0xBC, 0x5B, 0x34, 0x02, 0xA3, 0xC0, 0x5B, 0x34, 0x02, 0xA3,
    0xC4, 0x5B, 0x34, 0x02, 0xA3, 0xD0, 0xA3, 0x52, 0x02, 0xC3,
];
const B_C06D10: [u8; 75] = [
    0x56, 0x8B, 0xF1, 0x8A, 0x46, 0x04, 0x3C, 0x01, 0x74, 0x0B, 0x8B, 0x16, 0x8B, 0x42, 0x04, 0xFF,
    0xD0, 0x84, 0xC0, 0x75, 0x04, 0x32, 0xC0, 0x5E, 0xC3, 0x8B, 0x16, 0x8B, 0x42, 0x34, 0x6A, 0x00,
    0x8B, 0xCE, 0xFF, 0xD0, 0x84, 0xC0, 0x74, 0xED, 0x8B, 0x16, 0x8B, 0x46, 0x3C, 0x8B, 0x52, 0x58,
    0x50, 0x8B, 0xCE, 0xFF, 0xD2, 0x84, 0xC0, 0x74, 0xDC, 0xC7, 0x46, 0x54, 0x00, 0x00, 0x00, 0x00,
    0xC7, 0x46, 0x58, 0x00, 0x00, 0x00, 0x00, 0xB0, 0x01, 0x5E, 0xC3,
];
const B_84B4E0: [u8; 60] = [
    0xF6, 0x44, 0x24, 0x04, 0x01, 0x56, 0x8B, 0xF1, 0xC7, 0x06, 0x7C, 0x7E, 0xE2, 0x00, 0x74, 0x26,
    0xA0, 0xF7, 0x7B, 0x52, 0x02, 0x3C, 0x01, 0x74, 0x1D, 0x68, 0xE4, 0xAD, 0x47, 0x03, 0xFF, 0x15,
    0xCC, 0x80, 0xDB, 0x00, 0x8B, 0xC6, 0xE8, 0x65, 0x33, 0x49, 0x00, 0x68, 0xE4, 0xAD, 0x47, 0x03,
    0xFF, 0x15, 0xD0, 0x80, 0xDB, 0x00, 0x8B, 0xC6, 0x5E, 0xC2, 0x04, 0x00,
];
const B_B9BA30: [u8; 60] = [
    0xF6, 0x44, 0x24, 0x04, 0x01, 0x56, 0x8B, 0xF1, 0xC7, 0x06, 0x34, 0xD2, 0xE4, 0x00, 0x74, 0x26,
    0xA0, 0xF7, 0x7B, 0x52, 0x02, 0x3C, 0x01, 0x74, 0x1D, 0x68, 0xE4, 0xAD, 0x47, 0x03, 0xFF, 0x15,
    0xCC, 0x80, 0xDB, 0x00, 0x8B, 0xC6, 0xE8, 0x15, 0x2E, 0x14, 0x00, 0x68, 0xE4, 0xAD, 0x47, 0x03,
    0xFF, 0x15, 0xD0, 0x80, 0xDB, 0x00, 0x8B, 0xC6, 0x5E, 0xC2, 0x04, 0x00,
];
const B_51D210: [u8; 77] = [
    0x56, 0x8B, 0xF1, 0x8D, 0x46, 0x60, 0x50, 0xFF, 0x15, 0xEC, 0x80, 0xDB, 0x00, 0x8B, 0xCE, 0xE8,
    0x1C, 0x3A, 0x6E, 0x00, 0xF6, 0x44, 0x24, 0x08, 0x01, 0x74, 0x2C, 0x85, 0xF6, 0x74, 0x28, 0x8A,
    0x0D, 0xF7, 0x7B, 0x52, 0x02, 0x80, 0xF9, 0x01, 0x74, 0x1D, 0x68, 0xE4, 0xAD, 0x47, 0x03, 0xFF,
    0x15, 0xCC, 0x80, 0xDB, 0x00, 0x8B, 0xC6, 0xE8, 0x24, 0x16, 0x7C, 0x00, 0x68, 0xE4, 0xAD, 0x47,
    0x03, 0xFF, 0x15, 0xD0, 0x80, 0xDB, 0x00, 0x8B, 0xC6, 0x5E, 0xC2, 0x04, 0x00,
];
const B_9B3680: [u8; 68] = [
    0x8B, 0x82, 0xA8, 0x0E, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x37, 0x8B, 0xC8, 0x81, 0xE1, 0xFF, 0x0F,
    0x00, 0x00, 0xC1, 0xE1, 0x04, 0x8B, 0x89, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC9, 0x74, 0x22, 0x39,
    0x41, 0x44, 0x75, 0x1D, 0x83, 0x79, 0x4C, 0x01, 0x75, 0x17, 0x8B, 0x82, 0xAC, 0x0E, 0x00, 0x00,
    0x85, 0xC0, 0x7E, 0x0D, 0x83, 0xF8, 0x03, 0x7E, 0x05, 0x83, 0xF8, 0x05, 0x75, 0x03, 0xB0, 0x01,
    0xC3, 0x32, 0xC0, 0xC3,
];
const B_9B3710: [u8; 52] = [
    0x85, 0xC0, 0x74, 0x2D, 0x80, 0xB8, 0x49, 0x01, 0x00, 0x00, 0x18, 0x75, 0x24, 0x8B, 0x80, 0x54,
    0x01, 0x00, 0x00, 0xE8, 0x38, 0xD6, 0xFA, 0xFF, 0x85, 0xC0, 0x74, 0x15, 0x83, 0xB8, 0xA8, 0x0E,
    0x00, 0x00, 0x00, 0x74, 0x0C, 0x83, 0xB8, 0xAC, 0x0E, 0x00, 0x00, 0x00, 0x75, 0x03, 0xB0, 0x01,
    0xC3, 0x32, 0xC0, 0xC3,
];
const B_62E9C0: [u8; 73] = [
    0x51, 0x83, 0xC8, 0xFF, 0xC7, 0x06, 0x64, 0x91, 0xDF, 0x00, 0x89, 0x86, 0xCC, 0x00, 0x00, 0x00,
    0x89, 0x86, 0xDC, 0x00, 0x00, 0x00, 0x33, 0xC0, 0x89, 0x86, 0xD8, 0x00, 0x00, 0x00, 0x89, 0x86,
    0xD4, 0x00, 0x00, 0x00, 0x8D, 0x04, 0x24, 0x50, 0x33, 0xC0, 0xB9, 0xD0, 0x01, 0xDF, 0x00, 0xE8,
    0x3C, 0xE1, 0x5A, 0x00, 0x8B, 0xD0, 0xE8, 0x55, 0xB0, 0xE4, 0xFF, 0x0F, 0xB7, 0xC0, 0x66, 0x89,
    0x86, 0xE0, 0x00, 0x00, 0x00, 0x8B, 0xC6, 0x59, 0xC3,
];
const B_48F2F0: [u8; 69] = [
    0x51, 0xA1, 0xBC, 0x12, 0x77, 0x02, 0x6A, 0x04, 0x6A, 0x0C, 0xB9, 0x78, 0x12, 0x77, 0x02, 0xE8,
    0xAC, 0x1A, 0x77, 0x00, 0x85, 0xFF, 0x8B, 0x0D, 0xBC, 0x12, 0x77, 0x02, 0x89, 0x46, 0x08, 0x75,
    0x04, 0x33, 0xC9, 0xEB, 0x03, 0x8B, 0x4F, 0x0C, 0x8D, 0x14, 0x24, 0x52, 0x33, 0xC0, 0xE8, 0x0D,
    0xD8, 0x74, 0x00, 0x8B, 0xD0, 0xE8, 0x86, 0xAF, 0xFE, 0xFF, 0x8B, 0x4E, 0x08, 0x0F, 0xB7, 0xC0,
    0x66, 0x89, 0x01, 0x59, 0xC3,
];
const B_435270: [u8; 246] = [
    0x55, 0x57, 0x33, 0xFF, 0x39, 0x3D, 0x18, 0x20, 0xEE, 0x00, 0xBD, 0xE8, 0x1F, 0xEE, 0x00, 0x0F,
    0x8E, 0xDE, 0x00, 0x00, 0x00, 0x53, 0x56, 0xEB, 0x07, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00,
    0x8B, 0x45, 0x00, 0x85, 0xC0, 0x0F, 0x84, 0x87, 0x00, 0x00, 0x00, 0x8B, 0xC8, 0x81, 0xE1, 0xFF,
    0x0F, 0x00, 0x00, 0xC1, 0xE1, 0x04, 0x8B, 0xB1, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xF6, 0x74, 0x72,
    0x39, 0x46, 0x44, 0x75, 0x6D, 0x83, 0x7E, 0x4C, 0x01, 0x75, 0x67, 0x8B, 0x9E, 0x80, 0x00, 0x00,
    0x00, 0xF6, 0xC3, 0x0B, 0x75, 0x5C, 0x56, 0xE8, 0x64, 0x03, 0x55, 0x00, 0x83, 0xC4, 0x04, 0x84,
    0xC0, 0x75, 0x4F, 0xC1, 0xEB, 0x04, 0xF6, 0xC3, 0x01, 0x75, 0x47, 0xF7, 0x86, 0xC8, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x40, 0x00, 0x74, 0x3B, 0x8B, 0xC6, 0xE8, 0x32, 0x53, 0x00, 0x00, 0x85, 0xC0,
    0x74, 0x30, 0x8B, 0x48, 0x44, 0x85, 0xC9, 0x74, 0x29, 0x8B, 0xD1, 0x81, 0xE2, 0xFF, 0x0F, 0x00,
    0x00, 0xC1, 0xE2, 0x04, 0x8B, 0x82, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x14, 0x39, 0x48,
    0x44, 0x75, 0x0F, 0x83, 0x78, 0x4C, 0x01, 0x75, 0x09, 0x80, 0xB8, 0xCC, 0x03, 0x00, 0x00, 0x01,
    0x74, 0x2D, 0xA1, 0x18, 0x20, 0xEE, 0x00, 0x2B, 0xC7, 0x83, 0xE8, 0x01, 0x85, 0xC0, 0x7E, 0x12,
    0x03, 0xC0, 0x03, 0xC0, 0x50, 0x8D, 0x4D, 0x04, 0x51, 0x55, 0xE8, 0x21, 0x0D, 0x86, 0x00, 0x83,
    0xC4, 0x0C, 0x83, 0x2D, 0x18, 0x20, 0xEE, 0x00, 0x01, 0x83, 0xEF, 0x01, 0x83, 0xED, 0x04, 0x83,
    0xC7, 0x01, 0x83, 0xC5, 0x04, 0x3B, 0x3D, 0x18, 0x20, 0xEE, 0x00, 0x0F, 0x8C, 0x2F, 0xFF, 0xFF,
    0xFF, 0x5E, 0x5B, 0x5F, 0x5D, 0xC3,
];
const B_CE64A0: [u8; 230] = [
    0x56, 0x8B, 0xF0, 0x83, 0x7E, 0x0C, 0x00, 0x0F, 0x85, 0xAF, 0x00, 0x00, 0x00, 0x6A, 0x00, 0x68,
    0x00, 0x03, 0x00, 0x00, 0xB9, 0xE8, 0xD1, 0x40, 0x03, 0xE8, 0x42, 0x67, 0xF3, 0xFF, 0x84, 0xC0,
    0x0F, 0x84, 0xBE, 0x00, 0x00, 0x00, 0x57, 0x6A, 0x00, 0x68, 0x00, 0x03, 0x00, 0x00, 0xB9, 0xE8,
    0xD1, 0x40, 0x03, 0xE8, 0x78, 0x67, 0xF3, 0xFF, 0x8B, 0x0D, 0xA0, 0x98, 0x37, 0x02, 0x89, 0x41,
    0x0C, 0x89, 0x46, 0x0C, 0x8B, 0x01, 0x3B, 0xC1, 0x89, 0x71, 0x08, 0xC7, 0x41, 0x10, 0x02, 0x00,
    0x00, 0x00, 0x75, 0x0F, 0x8D, 0x41, 0x04, 0xC7, 0x05, 0xA0, 0x98, 0x37, 0x02, 0x00, 0x00, 0x00,
    0x00, 0xEB, 0x1E, 0x8B, 0x51, 0x04, 0x85, 0xD2, 0xA3, 0xA0, 0x98, 0x37, 0x02, 0x8D, 0x41, 0x04,
    0x74, 0x04, 0x8B, 0x39, 0x89, 0x3A, 0x8B, 0x11, 0x85, 0xD2, 0x74, 0x05, 0x8B, 0x38, 0x89, 0x7A,
    0x04, 0x8B, 0x15, 0x68, 0x0A, 0x37, 0x02, 0x85, 0xD2, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC7,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x75, 0x10, 0x89, 0x09, 0x89, 0x08, 0x89, 0x0D, 0x68, 0x0A, 0x37,
    0x02, 0x89, 0x4E, 0x14, 0x5F, 0xEB, 0x1F, 0x8B, 0x7A, 0x04, 0x89, 0x38, 0x89, 0x11, 0x8B, 0x42,
    0x04, 0x89, 0x08, 0x89, 0x4A, 0x04, 0x89, 0x4E, 0x14, 0x5F, 0xEB, 0x0A, 0x8B, 0x4E, 0x14, 0xC7,
    0x41, 0x10, 0x02, 0x00, 0x00, 0x00, 0xC6, 0x86, 0x51, 0x02, 0x00, 0x00, 0x00, 0x8B, 0x76, 0x0C,
    0x85, 0xF6, 0x74, 0x10, 0x68, 0x00, 0x03, 0x00, 0x00, 0x6A, 0x00, 0x56, 0xE8, 0x3F, 0xA6, 0xFB,
    0xFF, 0x83, 0xC4, 0x0C, 0x5E, 0xC3,
];
const B_5DA500: [u8; 8] = [
    0xE8, 0x9B, 0xEA, 0xFF, 0xFF, 0xC2, 0x04, 0x00,
];
const B_5D3230: [u8; 30] = [
    0xD9, 0x44, 0x24, 0x04, 0x51, 0xDC, 0x0D, 0x08, 0xC4, 0xE5, 0x00, 0xD9, 0x5C, 0x24, 0x08, 0xD9,
    0x44, 0x24, 0x08, 0xD9, 0x1C, 0x24, 0xE8, 0x15, 0x08, 0xFF, 0xFF, 0xC2, 0x04, 0x00,
];
const B_4371D0: [u8; 266] = [
    0x53, 0x56, 0x8B, 0xF0, 0x57, 0x8B, 0xFE, 0xE8, 0xA4, 0xFC, 0x28, 0x00, 0x84, 0xC0, 0x74, 0x1B,
    0x80, 0x3D, 0x14, 0x7D, 0x52, 0x02, 0x00, 0x74, 0x12, 0xA1, 0x10, 0x7D, 0x52, 0x02, 0x80, 0xB8,
    0xFF, 0x0A, 0x00, 0x00, 0x00, 0x0F, 0x84, 0xD9, 0x00, 0x00, 0x00, 0x80, 0xBE, 0x95, 0x05, 0x00,
    0x00, 0x00, 0x74, 0x1A, 0x56, 0xE8, 0x26, 0xE4, 0x54, 0x00, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x75,
    0x0D, 0x80, 0xBE, 0x49, 0x01, 0x00, 0x00, 0x22, 0x0F, 0x85, 0xB6, 0x00, 0x00, 0x00, 0x56, 0xE8,
    0x7C, 0x81, 0x53, 0x00, 0x83, 0xC4, 0x04, 0x3D, 0x1A, 0x04, 0x00, 0x00, 0x0F, 0x84, 0xA2, 0x00,
    0x00, 0x00, 0x8A, 0x86, 0x91, 0x05, 0x00, 0x00, 0x3C, 0x05, 0x0F, 0x84, 0x94, 0x00, 0x00, 0x00,
    0x3C, 0x04, 0x0F, 0x84, 0x8C, 0x00, 0x00, 0x00, 0x3C, 0x06, 0x0F, 0x84, 0x84, 0x00, 0x00, 0x00,
    0xF6, 0x86, 0x70, 0x0B, 0x00, 0x00, 0x02, 0x75, 0x7B, 0x8B, 0x8E, 0xE0, 0x05, 0x00, 0x00, 0x81,
    0xB9, 0x64, 0x01, 0x00, 0x00, 0x4C, 0x01, 0x00, 0x00, 0x74, 0x69, 0x32, 0xDB, 0x38, 0x9E, 0x49,
    0x01, 0x00, 0x00, 0x75, 0x2D, 0x80, 0xBE, 0x48, 0x01, 0x00, 0x00, 0x11, 0x75, 0x24, 0x8B, 0x96,
    0xF8, 0x02, 0x00, 0x00, 0xE8, 0x17, 0xD7, 0x4D, 0x00, 0x8B, 0xC8, 0xE8, 0x00, 0xE7, 0x4D, 0x00,
    0x84, 0xC0, 0x74, 0x0E, 0x8B, 0x51, 0x30, 0x8B, 0x42, 0x04, 0xF6, 0x40, 0x1D, 0x01, 0x74, 0x02,
    0xB3, 0x01, 0x80, 0xBE, 0xCC, 0x03, 0x00, 0x00, 0x02, 0x75, 0x23, 0x56, 0xE8, 0xCF, 0x05, 0x58,
    0x00, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x74, 0x16, 0x84, 0xDB, 0x75, 0x12, 0x80, 0xBE, 0x49, 0x01,
    0x00, 0x00, 0x17, 0x74, 0x09, 0xE8, 0x86, 0x24, 0x02, 0x00, 0x84, 0xC0, 0x75, 0x06, 0xB0, 0x01,
    0x5F, 0x5E, 0x5B, 0xC3, 0x5F, 0x5E, 0x32, 0xC0, 0x5B, 0xC3,
];
const B_5B3EC0: [u8; 178] = [
    0x53, 0x33, 0xDB, 0x39, 0x1D, 0x84, 0xA4, 0x40, 0x01, 0x0F, 0x8E, 0x9B, 0x00, 0x00, 0x00, 0x8B,
    0x0D, 0x38, 0xC2, 0x79, 0x02, 0x56, 0x57, 0x8B, 0x3D, 0x30, 0xC2, 0x79, 0x02, 0x8D, 0x49, 0x00,
    0x8B, 0x14, 0x9D, 0xC8, 0x75, 0x52, 0x02, 0x85, 0xD2, 0x74, 0x66, 0x33, 0xF6, 0x85, 0xC9, 0x7E,
    0x60, 0x8D, 0x47, 0x08, 0x39, 0x10, 0x74, 0x0E, 0x83, 0xC6, 0x01, 0x05, 0x04, 0x01, 0x00, 0x00,
    0x3B, 0xF1, 0x7C, 0xF0, 0xEB, 0x4B, 0x83, 0xFE, 0xFF, 0x74, 0x46, 0x8B, 0xC6, 0x69, 0xC0, 0x04,
    0x01, 0x00, 0x00, 0x8B, 0x4C, 0x38, 0x08, 0x85, 0xC9, 0x74, 0x23, 0x0F, 0xB7, 0xC1, 0x3D, 0x80,
    0x00, 0x00, 0x00, 0x73, 0x19, 0x69, 0xC0, 0x2C, 0x02, 0x00, 0x00, 0x05, 0xF0, 0x96, 0x1A, 0x03,
    0x39, 0x88, 0x24, 0x02, 0x00, 0x00, 0x75, 0x06, 0x50, 0xE8, 0x42, 0x0A, 0x5E, 0x00, 0x8B, 0xC6,
    0xE8, 0x3B, 0x2B, 0x03, 0x00, 0x8B, 0x0D, 0x38, 0xC2, 0x79, 0x02, 0x8B, 0x3D, 0x30, 0xC2, 0x79,
    0x02, 0x83, 0xC3, 0x01, 0x3B, 0x1D, 0x84, 0xA4, 0x40, 0x01, 0x7C, 0x84, 0x5F, 0x5E, 0xC7, 0x05,
    0x84, 0xA4, 0x40, 0x01, 0x00, 0x00, 0x00, 0x00, 0x5B, 0xC3, 0x89, 0x1D, 0x84, 0xA4, 0x40, 0x01,
    0x5B, 0xC3,
];
const B_617090: [u8; 166] = [
    0x8B, 0x44, 0x24, 0x10, 0x85, 0xC0, 0x0F, 0x84, 0x97, 0x00, 0x00, 0x00, 0x8B, 0x0D, 0xD4, 0x03,
    0x17, 0x02, 0x3B, 0x81, 0x74, 0x0D, 0x00, 0x00, 0x0F, 0x85, 0x85, 0x00, 0x00, 0x00, 0x57, 0x8B,
    0x7C, 0x24, 0x08, 0x0F, 0xBE, 0x87, 0x1C, 0x11, 0x00, 0x00, 0x83, 0xF8, 0x04, 0x77, 0x73, 0x83,
    0x7F, 0x4C, 0x01, 0x75, 0x6D, 0x80, 0xBF, 0xCC, 0x03, 0x00, 0x00, 0x02, 0x75, 0x64, 0x8B, 0xD7,
    0xE8, 0xCB, 0x77, 0x37, 0x00, 0x84, 0xC0, 0x75, 0x59, 0x8B, 0x57, 0x44, 0x8B, 0x0D, 0xC8, 0x78,
    0x52, 0x02, 0x56, 0xBE, 0xA4, 0xB9, 0x40, 0x01, 0xE8, 0x93, 0xC5, 0xFC, 0xFF, 0x84, 0xC0, 0x5E,
    0x75, 0x40, 0x83, 0xF9, 0x05, 0x75, 0x28, 0x6A, 0x10, 0x68, 0xA8, 0xB9, 0x40, 0x01, 0x68, 0xA4,
    0xB9, 0x40, 0x01, 0xE8, 0x58, 0xEF, 0x67, 0x00, 0x8B, 0x57, 0x44, 0x8B, 0x0D, 0xC8, 0x78, 0x52,
    0x02, 0x83, 0xC4, 0x0C, 0x89, 0x14, 0x8D, 0xA0, 0xB9, 0x40, 0x01, 0x5F, 0xC2, 0x18, 0x00, 0x8B,
    0x57, 0x44, 0x83, 0xC1, 0x01, 0x89, 0x0D, 0xC8, 0x78, 0x52, 0x02, 0x89, 0x14, 0x8D, 0xA0, 0xB9,
    0x40, 0x01, 0x5F, 0xC2, 0x18, 0x00,
];
const B_6B0650: [u8; 88] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x57, 0xE8, 0x55, 0xFD, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x85, 0xC0,
    0x7D, 0x3B, 0x56, 0x8B, 0x35, 0xDC, 0x7C, 0x52, 0x02, 0x6A, 0x0B, 0xC1, 0xE6, 0x04, 0x81, 0xC6,
    0xC0, 0x19, 0x45, 0x01, 0x57, 0x56, 0xE8, 0x75, 0x8A, 0x5E, 0x00, 0xA1, 0xDC, 0x7C, 0x52, 0x02,
    0x83, 0xC4, 0x0C, 0x8B, 0xC8, 0xC6, 0x46, 0x0A, 0x00, 0xC1, 0xE1, 0x04, 0x83, 0xC0, 0x01, 0x5E,
    0x89, 0x99, 0xCC, 0x19, 0x45, 0x01, 0xA3, 0xDC, 0x7C, 0x52, 0x02, 0x5B, 0xC3, 0xC1, 0xE0, 0x04,
    0x89, 0x98, 0xCC, 0x19, 0x45, 0x01, 0x5B, 0xC3,
];
static CNT: [AtomicU32; 73] = [const { AtomicU32::new(0) }; 73];
static PORTS: &[Port] = &[
    Port { idx: 0, name: "ai_groups_lists_init", addr: 0x00428E40, body: &B_428E40, thunk: t_428e40 },
    Port { idx: 1, name: "ai_order_record_init_eax_edx", addr: 0x00433190, body: &B_433190, thunk: t_433190 },
    Port { idx: 2, name: "ai_scheduled_task_move_to_list_eax", addr: 0x00452570, body: &B_452570, thunk: t_452570 },
    Port { idx: 3, name: "ai_vehicle_records_lists_init", addr: 0x0045DA00, body: &B_45DA00, thunk: t_45da00 },
    Port { idx: 4, name: "audio_voice_set_volume_or_invalidate_edx_stack", addr: 0x00466010, body: &B_466010, thunk: t_466010 },
    Port { idx: 5, name: "audio_voice_play_prepared_or_invalidate_esi_stack", addr: 0x004660F0, body: &B_4660F0, thunk: t_4660f0 },
    Port { idx: 6, name: "audio_voice_handle_flags_to_2000_ecx", addr: 0x0047FD90, body: &B_47FD90, thunk: t_47fd90 },
    Port { idx: 7, name: "audio_voice_handle_flags_to_4000_ecx", addr: 0x0047FDF0, body: &B_47FDF0, thunk: t_47fdf0 },
    Port { idx: 8, name: "audio_voice_stop", addr: 0x0047FEB0, body: &B_47FEB0, thunk: t_47feb0 },
    Port { idx: 9, name: "audio_voice_slot_mark_fade_esi", addr: 0x0047FF10, body: &B_47FF10, thunk: t_47ff10 },
    Port { idx: 10, name: "audio_find_id_by_name", addr: 0x00465AB0, body: &B_465AB0, thunk: t_465ab0 },
    Port { idx: 11, name: "audio_ear_ring_init", addr: 0x0046F0F0, body: &B_46F0F0, thunk: t_46f0f0 },
    Port { idx: 12, name: "foley_engine_modifier_find_by_name", addr: 0x00488390, body: &B_488390, thunk: t_488390 },
    Port { idx: 13, name: "foley_collision_find_index_by_name_eax", addr: 0x00491580, body: &B_491580, thunk: t_491580 },
    Port { idx: 14, name: "list_2526b84_contains_esi_edx", addr: 0x0048B190, body: &B_48B190, thunk: t_48b190 },
    Port { idx: 15, name: "camera_follow_snap_to_object", addr: 0x0049D3B0, body: &B_49D3B0, thunk: t_49d3b0 },
    Port { idx: 16, name: "camera_free_mode_enter", addr: 0x004A1560, body: &B_4A1560, thunk: t_4a1560 },
    Port { idx: 17, name: "distant_vehicles_entries_clear_fields", addr: 0x004A7A50, body: &B_4A7A50, thunk: t_4a7a50 },
    Port { idx: 18, name: "distant_peds_entries_clear_fields", addr: 0x004A7C60, body: &B_4A7C60, thunk: t_4a7c60 },
    Port { idx: 21, name: "activity_find_by_key_edx", addr: 0x0053C570, body: &B_53C570, thunk: t_53c570 },
    Port { idx: 22, name: "heli_info::ctor", addr: 0x005778A0, body: &B_5778A0, thunk: t_5778a0 },
    Port { idx: 23, name: "sewage_info::ctor", addr: 0x005B6BB0, body: &B_5B6BB0, thunk: t_5b6bb0 },
    Port { idx: 24, name: "gang_fight_objective::vf5", addr: 0x005843B0, body: &B_5843B0, thunk: t_5843b0 },
    Port { idx: 25, name: "demo_derby_unlock_console_commands_run", addr: 0x005E6CD0, body: &B_5E6CD0, thunk: t_5e6cd0 },
    Port { idx: 26, name: "human_enemy_objective::start", addr: 0x0057D490, body: &B_57D490, thunk: t_57d490 },
    Port { idx: 29, name: "stunt_drifting_diversion_type::update", addr: 0x00619BF0, body: &B_619BF0, thunk: t_619bf0 },
    Port { idx: 30, name: "diversion_taxi_robber_text", addr: 0x0062B420, body: &B_62B420, thunk: t_62b420 },
    Port { idx: 31, name: "human_ai_set_hostile_force_flags_eax", addr: 0x00687FB0, body: &B_687FB0, thunk: t_687fb0 },
    Port { idx: 32, name: "whoring_diversion_type_info::set_enabled", addr: 0x00638D60, body: &B_638D60, thunk: t_638d60 },
    Port { idx: 33, name: "name_table_14519c0_find_index", addr: 0x006B03B0, body: &B_6B03B0, thunk: t_6b03b0 },
    Port { idx: 34, name: "anim_motion_def_ptr_from_index_eax", addr: 0x006E9340, body: &B_6E9340, thunk: t_6e9340 },
    Port { idx: 35, name: "anim_set_record_find_by_name_eax", addr: 0x006EF4D0, body: &B_6EF4D0, thunk: t_6ef4d0 },
    Port { idx: 36, name: "mp_bh_activity_trafficking_info::vf4", addr: 0x008C4C80, body: &B_8C4C80, thunk: t_8c4c80 },
    Port { idx: 37, name: "action_node_group_index_by_name_hash", addr: 0x00918480, body: &B_918480, thunk: t_918480 },
    Port { idx: 38, name: "human::vf9", addr: 0x00960A50, body: &B_960A50, thunk: t_960a50 },
    Port { idx: 39, name: "team_from_name", addr: 0x00960DA0, body: &B_960DA0, thunk: t_960da0 },
    Port { idx: 40, name: "mp_bh_activity_mayhem_host_instance::vf3", addr: 0x008B1C10, body: &B_8B1C10, thunk: t_8b1c10 },
    Port { idx: 41, name: "spawn_budget_class", addr: 0x0093D2B0, body: &B_93D2B0, thunk: t_93d2b0 },
    Port { idx: 42, name: "spawn_node_list_increment_all", addr: 0x00940690, body: &B_940690, thunk: t_940690 },
    Port { idx: 43, name: "searchlight::get_local_bbox", addr: 0x009545E0, body: &B_9545E0, thunk: t_9545e0 },
    Port { idx: 44, name: "group_unload_functor::vf0", addr: 0x0089D290, body: &B_89D290, thunk: t_89d290 },
    Port { idx: 46, name: "rig_bone_palette_build_by_index_ecx_stack", addr: 0x00CEB570, body: &B_CEB570, thunk: t_ceb570 },
    Port { idx: 47, name: "rig_handle_find_tag_by_name", addr: 0x00CEB7D0, body: &B_CEB7D0, thunk: t_ceb7d0 },
    Port { idx: 48, name: "rig_slot_byte_251_and_ptr_c_ecx_esi", addr: 0x00CEBB10, body: &B_CEBB10, thunk: t_cebb10 },
    Port { idx: 49, name: "rig_track_value_by_handle_ecx", addr: 0x00CED530, body: &B_CED530, thunk: t_ced530 },
    Port { idx: 50, name: "rig_handle_track_find", addr: 0x00CED630, body: &B_CED630, thunk: t_ced630 },
    Port { idx: 51, name: "rig_pose_evaluate_blended_by_index_ecx_stack", addr: 0x00CEDAE0, body: &B_CEDAE0, thunk: t_cedae0 },
    Port { idx: 52, name: "rig_tracks_update_cached_by_index_ecx_stack", addr: 0x00CEDB70, body: &B_CEDB70, thunk: t_cedb70 },
    Port { idx: 53, name: "anim_job_slot_alloc", addr: 0x00CEB1B0, body: &B_CEB1B0, thunk: t_ceb1b0 },
    Port { idx: 54, name: "anim_slot_loaded", addr: 0x00CEB4A0, body: &B_CEB4A0, thunk: t_ceb4a0 },
    Port { idx: 55, name: "anim_trigger_find_by_name", addr: 0x00CE2D70, body: &B_CE2D70, thunk: t_ce2d70 },
    Port { idx: 56, name: "frame_timer_state_reset", addr: 0x00BF0640, body: &B_BF0640, thunk: t_bf0640 },
    Port { idx: 57, name: "string_pool::reset", addr: 0x00C06D10, body: &B_C06D10, thunk: t_c06d10 },
    Port { idx: 58, name: "mover_multi_registration::scalar_deleting_dtor", addr: 0x0084B4E0, body: &B_84B4E0, thunk: t_84b4e0 },
    Port { idx: 59, name: "vint_resource_bitmap::scalar_deleting_dtor", addr: 0x00B9BA30, body: &B_B9BA30, thunk: t_b9ba30 },
    Port { idx: 60, name: "compacting_mempool::vf16", addr: 0x0051D210, body: &B_51D210, thunk: t_51d210 },
    Port { idx: 61, name: "ai_target_handle_is_human_and_mode_1_to_3_or_5_edx", addr: 0x009B3680, body: &B_9B3680, thunk: t_9b3680 },
    Port { idx: 62, name: "ai_human_class_18_occupant_ea8_ea_zero_eax", addr: 0x009B3710, body: &B_9B3710, thunk: t_9b3710 },
    Port { idx: 63, name: "tow_truck_diversion_instance::dtor", addr: 0x0062E9C0, body: &B_62E9C0, thunk: t_62e9c0 },
    Port { idx: 64, name: "radio_group_resolve_music_track_esi_edi", addr: 0x0048F2F0, body: &B_48F2F0, thunk: t_48f2f0 },
    Port { idx: 65, name: "ai_human_list_prune", addr: 0x00435270, body: &B_435270, thunk: t_435270 },
    Port { idx: 66, name: "rig_pose_buffer_page_alloc", addr: 0x00CE64A0, body: &B_CE64A0, thunk: t_ce64a0 },
    Port { idx: 67, name: "fight_club_activity_info::vf13", addr: 0x005DA500, body: &B_5DA500, thunk: t_5da500 },
    Port { idx: 68, name: "fuzz_crime_insurance_fraud::any_participant_near_player", addr: 0x005D3230, body: &B_5D3230, thunk: t_5d3230 },
    Port { idx: 69, name: "ai_order_update_cutscene_k17_check", addr: 0x004371D0, body: &B_4371D0, thunk: t_4371d0 },
    Port { idx: 70, name: "sewage_info::vf14", addr: 0x005B3EC0, body: &B_5B3EC0, thunk: t_5b3ec0 },
    Port { idx: 71, name: "stunt_back_seat_driver_diversion_type::on_game_event_5", addr: 0x00617090, body: &B_617090, thunk: t_617090 },
    Port { idx: 72, name: "name_table_14519c0_set_value_by_name", addr: 0x006B0650, body: &B_6B0650, thunk: t_6b0650 },
];

/// Install this module's replacements (called from hooks::install_all).
pub fn install() {
    let mut ok = 0;
    for p in PORTS.iter() {
        if replace_pinned(p.name, p.addr, p.body, p.thunk as usize) {
            ok += 1;
        }
    }
    log(&format!("port_t1: replaced {ok}/{} with Rust", PORTS.len()));
}

/// Per-function call counts for the periodic log.
pub fn summary() -> String {
    let parts: Vec<String> = PORTS
        .iter()
        .filter_map(|p| {
            let n = CNT[p.idx].load(Ordering::Relaxed);
            (n > 0).then(|| format!("{} {n}", p.name))
        })
        .collect();
    if parts.is_empty() {
        return String::new();
    }
    format!("port_t1: {}", parts.join(", "))
}
