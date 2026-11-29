//! Round 11 port module r6: small AI order handlers, class methods and game helpers, each pinned to its whole
//! original body. The shared judge (sr2-judge) is the acceptance test.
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


const POOL: usize = 0x0214_9C64; // handle pool: 16-byte slots, `& 0xFFF << 4`
const LOOKUP: usize = 0x0096_0D60; // EAX = handle -> EAX = object of kind 1 (else 0); clobbers ECX

// 0xAA7460 vehicle_seat_occupant_by_slot_ecx_edx: ECX = vehicle, EDX = seat index; tail jmp to the lookup
unsafe fn i_aa7460(r: &mut Pushad, a: *const u32) {
    unsafe {
        if r.ecx == 0 {
            r.eax = 0;
            return;
        }
        let lim: u32 = if rb(o(r.ecx, 0x84D8)) == 1 {
            let v = rd(o(r.ecx, 0x6CE8));
            if v == 0 {
                r.eax = 0;
                return;
            }
            v
        } else {
            8
        };
        if (r.edx as i32) >= (lim as i32) {
            r.eax = 0;
            return;
        }
        let idx = r.edx.wrapping_add(r.edx.wrapping_mul(8));
        let eax = rd(r.ecx.wrapping_add(idx.wrapping_mul(4)).wrapping_add(0x8AB0) as usize);
        let mut s = St::of(r);
        s.eax = eax;
        s.call(LOOKUP, &tail4(a));
        out_acd(&s, r);
    }
}
port!(IDX_AA7460, t_aa7460, e_aa7460, i_aa7460, "ret");

// 0xAAE4F0 vehicle_info_field_3c_by_handle_ecx
unsafe fn i_aae4f0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let h = r.ecx;
        if h == 0 {
            r.eax = 0;
            return;
        }
        let e = rd(POOL + (((h & 0xFFF) << 4) as usize));
        r.eax = e;
        if e == 0 {
            return;
        }
        if rd(o(e, 0x44)) != h || rd(o(e, 0x4C)) != 5 {
            r.eax = 0;
            return;
        }
        let p = rd(o(e, 0x84E4)).wrapping_add(4);
        if rb(o(p, 0x78)) != 1 {
            r.eax = 0;
            return;
        }
        let c = rd(p as usize);
        r.ecx = c;
        r.eax = rd(o(c, 0x3C));
    }
}
port!(IDX_AAE4F0, t_aae4f0, e_aae4f0, i_aae4f0, "ret");

// 0xAB4AF0 vehicle_deadline_8ffc_set_now_plus_300_ecx
unsafe fn i_ab4af0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut eax = rd(0x00E8_43AC).wrapping_add(0x12C);
        let big = (eax as i32) > 0x6B49_D200u32 as i32;
        wd(o(r.ecx, 0x8FFC), eax);
        if big {
            eax = eax.wrapping_add(0x94B6_2E00);
            wd(o(r.ecx, 0x8FFC), eax);
        }
        r.eax = eax;
    }
}
port!(IDX_AB4AF0, t_ab4af0, e_ab4af0, i_ab4af0, "ret");

// 0xAB7200 vehicle_flag_953a_bit1_by_handle_ecx
unsafe fn i_ab7200(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let h = r.ecx;
        if h == 0 {
            r.eax = lo(r.eax, 0);
            return;
        }
        let e = rd(POOL + (((h & 0xFFF) << 4) as usize));
        if e == 0 {
            r.eax = 0;
            return;
        }
        if rd(o(e, 0x44)) != h || rd(o(e, 0x4C)) != 5 {
            r.eax = lo(e, 0);
            return;
        }
        let b = (rb(o(e, 0x953A)) >> 1) & 1;
        r.eax = lo(e, b as u32);
    }
}
port!(IDX_AB7200, t_ab7200, e_ab7200, i_ab7200, "ret");

// 0xB03EB0 vehicle_class_data_ptr_edx
unsafe fn i_b03eb0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        if r.edx == 0 {
            r.eax = 0;
            return;
        }
        let e = rd(o(r.edx, 0x84E4));
        let c = rd(o(e, 0x9C));
        r.eax = e;
        r.ecx = c;
        if c != 2 && c != 3 {
            r.eax = 0;
            return;
        }
        r.eax = 0;
        if c == 2 {
            r.eax = r.edx.wrapping_add(0x2D4);
            return;
        }
        if c == 3 {
            r.eax = r.edx.wrapping_add(0x508);
        }
    }
}
port!(IDX_B03EB0, t_b03eb0, e_b03eb0, i_b03eb0, "ret");

// 0xB07BA0 vehicle_interaction_rider_kind1_sub5_eax: ESI = handle for the callee 0xB07A30
unsafe fn i_b07ba0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[]);
        cv(&mut s, 0x00B0_7A30, &[], &below);
        if s.eax == 0 {
            s.eax = lo(s.eax, 0);
            out_acd(&s, r);
            return;
        }
        let e = s.eax;
        if rd(o(e, 4)) != 1 {
            s.eax = lo(e, 0);
        } else {
            s.eax = lo(e, (rd(o(e, 8)) == 5) as u32);
        }
        out_acd(&s, r);
    }
}
port!(IDX_B07BA0, t_b07ba0, e_b07ba0, i_b07ba0, "ret");

// 0xB0B370 human_vehicle_interaction_rider_busy_ecx
unsafe fn i_b0b370(r: &mut Pushad, a: *const u32) {
    unsafe {
        let esi = rd(o(r.ecx, 0x44));
        let this = r.ecx;
        if esi == 0 {
            r.eax = lo(r.eax, 0);
            return;
        }
        let e = rd(POOL + (((esi & 0xFFF) << 4) as usize));
        r.eax = e;
        if e == 0 {
            r.eax = 0;
            return;
        }
        if rd(o(e, 0x44)) != esi || rd(o(e, 0x4C)) != 1 {
            r.eax = lo(e, 0);
            return;
        }
        let e = rd(o(e, 0x10E0));
        r.eax = e;
        if e == 0 || rd(o(this, 0xD74)) == 0 {
            r.eax = lo(e, 0);
            return;
        }
        let c = rd(e as usize);
        r.ecx = c;
        if c == 0 {
            r.eax = lo(e, 0);
            return;
        }
        let d = (c & 0xFFF) << 4;
        r.edx = d;
        let e2 = rd(POOL + d as usize);
        r.eax = e2;
        if e2 == 0 {
            r.eax = 0;
            return;
        }
        if rd(o(e2, 0x44)) != c || rd(o(e2, 0x4C)) != 5 || rb(o(e2, 0x84D8)) != 1 {
            r.eax = lo(e2, 0);
            return;
        }
        let mut s = St::of(r);
        s.esi = esi;
        let below = bw(a, &[r.esi]);
        cv(&mut s, 0x00B0_7A30, &[], &below);
        if s.eax != 0 {
            let v = rd(o(s.eax, 8));
            s.eax = v;
            if v == 5 || v == 0 || v == 1 || v == 4 {
                s.eax = lo(v, 0);
                out_acd(&s, r);
                return;
            }
        }
        s.eax = lo(s.eax, 1);
        out_acd(&s, r);
    }
}
port!(IDX_B0B370, t_b0b370, e_b0b370, i_b0b370, "ret");

// 0xBDD520 game_time_word_elapsed_ticks: EAX = pointer to a 16-bit stamp
unsafe fn i_bdd520(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let ecx = rw(r.eax as usize) as u32;
        r.ecx = ecx;
        if (ecx as u16 as i16) < 0 {
            r.eax = (r.eax & 0xFFFF_0000) | 0x7E90;
            return;
        }
        let edx = rd(0x00E8_43B0);
        r.edx = edx;
        let le = (ecx as u16 as i16) <= (edx as u16 as i16);
        let eax;
        if !le {
            let v = ecx.wrapping_sub(edx) & 0xFFFF;
            if (v as u16 as i16) <= 0x3F48 {
                eax = v;
            } else {
                eax = (edx.wrapping_sub(ecx).wrapping_add(0x7E90) as i32).wrapping_neg() as u32;
            }
        } else {
            let v = edx.wrapping_sub(ecx) & 0xFFFF;
            if (v as u16 as i16) <= 0x3F48 {
                eax = (v as i32).wrapping_neg() as u32;
            } else {
                eax = ecx.wrapping_sub(edx).wrapping_add(0x7E90);
            }
        }
        r.eax = eax;
    }
}
port!(IDX_BDD520, t_bdd520, e_bdd520, i_bdd520, "ret");

// 0xBDD5F0 time_stamp_set_delta_b4_wrapped_ecx_eax: EAX = delta, ECX = dest
unsafe fn i_bdd5f0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let edx = rd(0x00E8_43B4);
        r.edx = edx;
        let neg = (r.eax as i32) < 0;
        let mut eax = r.eax.wrapping_add(edx);
        if !neg {
            let le = (eax as i32) <= 0x6B49_D200u32 as i32;
            wd(r.ecx as usize, eax);
            if !le {
                eax = eax.wrapping_add(0x94B6_2E00);
                wd(r.ecx as usize, eax);
            }
        } else {
            wd(r.ecx as usize, eax);
            if (eax as i32) < 0 {
                eax = eax.wrapping_add(0x6B49_D200);
                wd(r.ecx as usize, eax);
            }
        }
        r.eax = eax;
    }
}
port!(IDX_BDD5F0, t_bdd5f0, e_bdd5f0, i_bdd5f0, "ret");

// 0xC239A0 byte_buffer_write_u16_be_eax_ecx: EAX = buffer (data at +8, position at +0x14), ECX = value
unsafe fn i_c239a0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let b = r.eax;
        let cl = r.ecx;
        let pos = rd(o(b, 0x14));
        let base = rd(o(b, 8));
        wb(base.wrapping_add(pos) as usize, (cl >> 8) as u8);
        let mut edx = rd(o(b, 0x14));
        let base = rd(o(b, 8));
        edx = edx.wrapping_add(1);
        wd(o(b, 0x14), edx);
        wb(edx.wrapping_add(base) as usize, cl as u8);
        let ecx = rd(o(b, 0x14)).wrapping_add(1);
        wd(o(b, 0x14), ecx);
        r.edx = edx;
        r.ecx = ecx;
    }
}
port!(IDX_C239A0, t_c239a0, e_c239a0, i_c239a0, "ret");

// 0xC14AB0 guid_compare_16_eax_ecx: 1 when the 16 bytes at EAX and ECX are equal, else 0
unsafe fn i_c14ab0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut eax = r.eax;
        let mut ecx = r.ecx;
        let mut edx = 0x10u32;
        let mut equal = false;
        loop {
            let esi = rd(ecx as usize);
            if esi != rd(eax as usize) {
                break;
            }
            edx = edx.wrapping_sub(4);
            eax = eax.wrapping_add(4);
            ecx = ecx.wrapping_add(4);
            if edx >= 4 {
                continue;
            }
            if edx == 0 {
                equal = true;
            }
            break;
        }
        if !equal {
            for k in 0..4 {
                let esi = rb(ecx as usize) as u32;
                let edi = rb(eax as usize) as u32;
                let d = esi.wrapping_sub(edi);
                if k < 3 {
                    if d != 0 {
                        break;
                    }
                    edx = edx.wrapping_sub(1);
                    eax = eax.wrapping_add(1);
                    ecx = ecx.wrapping_add(1);
                    if edx == 0 {
                        equal = true;
                        break;
                    }
                } else if d == 0 {
                    equal = true;
                }
            }
        }
        let res = if equal { 1 } else { 0 };
        r.eax = res;
        r.ecx = res;
        r.edx = edx;
    }
}
port!(IDX_C14AB0, t_c14ab0, e_c14ab0, i_c14ab0, "ret");

// 0xB81CC0 util_wcscpy_safe_eax_ecx_stack: EAX = src, ECX = dst, [esp+4] = capacity in chars; ret 4
unsafe fn i_b81cc0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut esi = r.eax;
        let mut edi = arg(a, 0);
        let mut ecx = r.ecx;
        if edi == 0 {
            r.eax = 0x8007_0057;
            return;
        }
        loop {
            let edx = rw(esi as usize) as u32;
            r.edx = edx;
            if edx as u16 == 0 {
                if edi == 0 {
                    ecx = ecx.wrapping_sub(2);
                    r.eax = 0x8007_007A;
                } else {
                    r.eax = 0;
                }
                std::ptr::write_volatile(ecx as usize as *mut u16, 0);
                r.ecx = ecx;
                return;
            }
            std::ptr::write_volatile(ecx as usize as *mut u16, edx as u16);
            ecx = ecx.wrapping_add(2);
            esi = esi.wrapping_add(2);
            edi = edi.wrapping_sub(1);
            if edi == 0 {
                break;
            }
        }
        ecx = ecx.wrapping_sub(2);
        std::ptr::write_volatile(ecx as usize as *mut u16, edi as u16);
        r.ecx = ecx;
        r.eax = 0x8007_007A;
    }
}
port!(IDX_B81CC0, t_b81cc0, e_b81cc0, i_b81cc0, "ret 4");

// 0xB81D50 util_wstrlen_bounded_256_edx_esi: EDX = string, ESI = out count pointer (or 0)
unsafe fn i_b81d50(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut ecx = 0x100u32;
        let mut eax = 0u32;
        let mut edx = r.edx;
        let mut bad = false;
        loop {
            if rw(edx as usize) == 0 {
                if ecx == 0 {
                    bad = true;
                }
                break;
            }
            edx = edx.wrapping_add(2);
            ecx = ecx.wrapping_sub(1);
            if ecx == 0 {
                bad = true;
                break;
            }
        }
        if bad {
            eax = 0x8007_0057;
        }
        if r.esi != 0 {
            if (eax as i32) < 0 {
                wd(r.esi as usize, 0);
            } else {
                edx = 0x100u32.wrapping_sub(ecx);
                wd(r.esi as usize, edx);
            }
        }
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(IDX_B81D50, t_b81d50, e_b81d50, i_b81d50, "ret");

// 0xBF2D10 util_wstricmp_eax_ecx: case-insensitive compare of two wide strings (CRT lower-case 0xC9CD7D)
unsafe fn i_bf2d10(r: &mut Pushad, a: *const u32) {
    unsafe {
        const LOWER: usize = 0x00C9_CD7D;
        let mut s = St::of(r);
        let mut esi = r.ecx;
        let mut edi = r.eax;
        // saved on the stack, top first: edi, esi, ebx, then the return address
        let below = bw(a, &[r.edi, r.esi, r.ebx]);
        let w = rw(esi as usize) as u32;
        s.eax = w;
        cv(&mut s, LOWER, &[w], &below);
        let c = rw(edi as usize) as u32;
        s.ecx = c;
        let mut ebx = s.eax;
        cv(&mut s, LOWER, &[c, w], &below);
        let mut eq = ebx == s.eax;
        while eq {
            if rw(esi as usize) == 0 {
                s.eax = 0;
                out_acd(&s, r);
                return;
            }
            let edx = rw(esi as usize + 2) as u32;
            esi = esi.wrapping_add(2);
            s.edx = edx;
            edi = edi.wrapping_add(2);
            cv(&mut s, LOWER, &[edx], &below);
            ebx = s.eax;
            let e2 = rw(edi as usize) as u32;
            s.eax = e2;
            cv(&mut s, LOWER, &[e2, edx], &below);
            eq = ebx == s.eax;
        }
        let c1 = rw(esi as usize) as u32;
        s.ecx = c1;
        cv(&mut s, LOWER, &[c1], &below);
        let d = rw(edi as usize) as u32;
        s.edx = d;
        let es = s.eax;
        cv(&mut s, LOWER, &[d, c1], &below);
        s.eax = es.wrapping_sub(s.eax);
        out_acd(&s, r);
    }
}
port!(IDX_BF2D10, t_bf2d10, e_bf2d10, i_bf2d10, "ret");

// 0xAB6E20 vehicle_has_occupant_1178_or_player_edx: EDX = vehicle, byte [esp+4] = also test the player
unsafe fn i_ab6e20(r: &mut Pushad, a: *const u32) {
    unsafe {
        if r.edx == 0 {
            r.eax = lo(r.eax, 0);
            return;
        }
        if rd(o(r.edx, 0x84EC)) != 0 {
            r.eax = lo(r.eax, 1);
            return;
        }
        let mut s = St::of(r);
        // pushed: ebx, ebp, esi, edi (top first: edi, esi, ebp, ebx)
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        s.ebx = 1;
        let mut ebp = 8u32;
        if rb(o(s.edx, 0x84D8)) == 1 {
            ebp = rd(o(s.edx, 0x6CE8));
        }
        s.ebp = ebp;
        s.esi = 0;
        if (ebp as i32) <= 0 {
            s.eax = lo(s.eax, 0);
            out_acd(&s, r);
            return;
        }
        s.edi = o(s.edx, 0x8AB0) as u32;
        let flag = rb(a as usize);
        loop {
            for off in [0xCu32, 0, 4] {
                // limit: 8, or the seat count of a type-1 vehicle (0 skips the slot)
                let lim;
                if rb(o(s.edx, 0x84D8)) == 1 {
                    let v = rd(o(s.edx, 0x6CE8));
                    s.eax = v;
                    if v == 0 {
                        continue;
                    }
                    lim = v;
                } else {
                    s.eax = 8;
                    lim = 8;
                }
                if (s.esi as i32) >= (lim as i32) {
                    continue;
                }
                s.eax = rd(o(s.edi, off));
                cv(&mut s, LOOKUP, &[], &below);
                if s.eax == 0 {
                    continue;
                }
                if rb(o(s.eax, 0x3CC)) == 2 && rd(o(s.eax, 0x1178)) != 0 {
                    s.eax = lo(s.eax, s.ebx);
                    out_acd(&s, r);
                    return;
                }
                if flag != 0 {
                    cv(&mut s, 0x0096_3540, &[], &below);
                    if (s.eax & 0xFF) != 0 {
                        s.eax = lo(s.eax, s.ebx);
                        out_acd(&s, r);
                        return;
                    }
                }
            }
            s.esi = s.esi.wrapping_add(s.ebx);
            s.edi = s.edi.wrapping_add(0x24);
            if (s.esi as i32) >= (s.ebp as i32) {
                break;
            }
        }
        s.eax = lo(s.eax, 0);
        out_acd(&s, r);
    }
}
port!(IDX_AB6E20, t_ab6e20, e_ab6e20, i_ab6e20, "ret");

// 0xBDCB90 crc32_lower_ucs2_ecx: ECX = wide string (low bytes only), [esp+4] = out pointer, [esp+8] = max
// characters; returns the out pointer; ret 8
unsafe fn i_bdcb90(r: &mut Pushad, a: *const u32) {
    unsafe {
        const LOWER: usize = 0x00C9_CD7D;
        let out = arg(a, 0);
        let max = arg(a, 1);
        let mut esi = 0u32;
        if r.ecx != 0 {
            let mut s = St::of(r);
            // pushed: ebp, esi, ebx, edi (top first: edi, ebx, esi, ebp)
            let below = bw(a, &[r.edi, r.ebx, r.esi, r.ebp]);
            let mut al = rb(r.ecx as usize);
            let mut edi = r.ecx.wrapping_add(2);
            let mut ebx = 1u32;
            if al != 0 {
                loop {
                    if ebx > max {
                        break;
                    }
                    s.eax = al as u32;
                    cv(&mut s, LOWER, &[al as u32], &below);
                    let idx = (s.eax ^ esi) & 0xFF;
                    esi >>= 8;
                    esi ^= rd(0x00E8_43B8 + (idx as usize) * 4);
                    al = rb(edi as usize);
                    s.eax = lo(s.eax, al as u32);
                    edi = edi.wrapping_add(2);
                    ebx = ebx.wrapping_add(1);
                    if al == 0 {
                        break;
                    }
                }
            }
            r.ecx = s.ecx;
            r.edx = s.edx;
        }
        wd(out as usize, esi);
        r.eax = out;
    }
}
port!(IDX_BDCB90, t_bdcb90, e_bdcb90, i_bdcb90, "ret 8");

// 0xBF82F0 text_stream_skip_space_and_comments_eax: EAX = stream (cursor at +4, line count at +0x8C)
unsafe fn i_bf82f0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut st = r.eax;
        let mut s = St::of(r);
        let mut ecx = rd(o(st, 4));
        s.ecx = ecx;
        if rb(ecx as usize) == 0 {
            r.ecx = ecx;
            return;
        }
        let mut edx;
        // 0 = loop top, 1 = after the cursor reload (L378)
        loop {
            edx = rd(o(st, 4));
            let cl = rb(edx as usize);
            ecx = (ecx & !0xFF) | cl as u32;
            let c = cl as i8;
            let mut to_nl = false; // goto L366
            let mut skip = false; // goto L378
            if c > 0x20 {
                // L31c
                if cl == 0x0D || cl == 0x0A {
                    to_nl = true;
                } else if cl != 0x2F {
                    break;
                } else if rb(edx as usize + 1) == cl {
                    // line comment
                    loop {
                        ecx = rd(o(st, 4));
                        let dl = rb(ecx as usize);
                        edx = (edx & !0xFF) | dl as u32;
                        if dl == 0x0D || dl == 0x0A {
                            break;
                        }
                        ecx = ecx.wrapping_add(1);
                        edx = ecx;
                        wd(o(st, 4), ecx);
                        if rb(edx as usize) == 0 {
                            break;
                        }
                    }
                    skip = true;
                } else if rb(edx as usize + 1) != 0x2A {
                    break;
                } else {
                    edx = edx.wrapping_add(2);
                    wd(o(st, 4), edx);
                    s.eax = st;
                    s.ecx = ecx;
                    s.edx = edx;
                    s.call(0x00BF_8230, &[]);
                    edx = s.edx;
                    st = s.eax;
                    skip = true;
                }
            } else if cl == 0x0D {
                to_nl = true;
            } else if cl == 0x0A {
                // L31c with cl == 0x0A
                to_nl = true;
            } else {
                edx = edx.wrapping_add(1);
                wd(o(st, 4), edx);
                skip = true;
            }
            if to_nl && !skip {
                edx = edx.wrapping_add(1);
                wd(o(st, 4), edx);
                if cl == 0x0A {
                    wd(o(st, 0x8C), rd(o(st, 0x8C)).wrapping_add(1));
                }
            }
            // L378
            ecx = rd(o(st, 4));
            if rb(ecx as usize) == 0 {
                break;
            }
            s.ecx = ecx;
        }
        r.eax = st;
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(IDX_BF82F0, t_bf82f0, e_bf82f0, i_bf82f0, "ret");

// 0xBF9080 text_stream_read_delimited_ecx: EDI = stream, [esp+4] = dest buffer, [esp+8] = delimiter; ret 8
unsafe fn i_bf9080(r: &mut Pushad, a: *const u32) {
    unsafe {
        let dest = arg(a, 0);
        let bl = arg(a, 1) as u8;
        let mut s = St::of(r);
        // pushed: ebx, ebp, esi (top first: esi, ebp, ebx)
        let below = bw(a, &[r.esi, r.ebp, r.ebx]);
        s.eax = s.edi;
        cv(&mut s, 0x00BF_82F0, &[], &below);
        let edi = s.edi;
        wd(o(edi, 4), rd(o(edi, 4)).wrapping_add(1));
        let ecx = rd(o(edi, 4));
        s.ecx = ecx;
        let mut esi = 0u32;
        if rb(ecx as usize) != 0 {
            loop {
                let al = rb(ecx.wrapping_add(esi) as usize);
                s.eax = lo(s.eax, al as u32);
                if al == 0x0D || al == 0x0A || al == bl {
                    break;
                }
                esi = esi.wrapping_add(1);
                s.eax = ecx;
                if rb(esi.wrapping_add(ecx) as usize) == 0 {
                    break;
                }
            }
        }
        s.esi = esi;
        let top = [dest, ecx, esi];
        cv(&mut s, 0x00C9_90F0, &top, &below);
        wb(esi.wrapping_add(dest) as usize, 0);
        let ecx2 = esi.wrapping_add(1);
        wd(o(s.edi, 4), rd(o(s.edi, 4)).wrapping_add(ecx2));
        r.eax = esi;
        r.ecx = ecx2;
        r.edx = s.edx;
    }
}
port!(IDX_BF9080, t_bf9080, e_bf9080, i_bf9080, "ret 8");

// 0xBE12F0 console_char_class_table_init
unsafe fn i_be12f0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        const T: usize = 0x0234_23A0;
        for al in 0..0x100usize {
            wd(T + al * 4, 2);
        }
        for al in 0x30..=0x39usize {
            wd(T + al * 4, 4);
        }
        for al in 0x41..=0x5Ausize {
            wd(T + al * 4, 0);
        }
        for al in 0x61..=0x7Ausize {
            wd(T + al * 4, 0);
        }
        wd(0x0234_2458, 4);
        wd(0x0234_2454, 4);
        wd(0x0234_244C, 4);
        wd(0x0234_251C, 0);
        wd(0x0234_2430, 0);
        wd(0x0234_249C, 0);
        wd(0x0234_2424, 0);
        wd(0x0234_242C, 0);
        wd(0x0234_2428, 1);
        wd(T, 3);
        wd(0x0234_2488, 0);
        wd(0x0234_2448, 0);
        wd(0x0234_2510, 0);
        wb(0x0213_C3B6, 0);
        r.eax = 0x7B;
        r.ecx = 0;
        r.edx = 4;
    }
}
port!(IDX_BE12F0, t_be12f0, e_be12f0, i_be12f0, "ret");

// 0xBFEF40 net_stream_write_vec3_esi_edi: ESI = stream, EDI = vec3; 1 when all three floats were written
unsafe fn i_bfef40(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[]);
        for k in 0..3u32 {
            let bits = qn(rd(o(s.edi, 4 * k)));
            s.eax = s.esi;
            cv(&mut s, 0x00BF_EE70, &[bits], &below);
            if (s.eax & 0xFF) == 0 {
                s.eax = 0;
                out_acd(&s, r);
                return;
            }
        }
        s.eax = 1;
        out_acd(&s, r);
    }
}
port!(IDX_BFEF40, t_bfef40, e_bfef40, i_bfef40, "ret");

// 0xBDCC70 rng_mt19937_refill_eax: EAX = generator state (624 words at +0, index at +0x9C0, seed word at +0x9BC)
unsafe fn i_bdcc70(r: &mut Pushad, a: *const u32) {
    unsafe {
        const TBL: usize = 0x00ED_FFA4;
        let mut s = St::of(r);
        let mut st = r.eax;
        let mut ecx = rd(o(st, 0x9C0));
        let mut edx;
        if (ecx as i32) >= 0x270 {
            if ecx == 0x271 {
                s.eax = st;
                s.ecx = 0x1571;
                let below = bw(a, &[]);
                cv(&mut s, 0x00BD_CC20, &[], &below);
                st = s.eax;
            }
            ecx = 0;
            loop {
                let w = st.wrapping_add(ecx.wrapping_mul(4));
                edx = rd(o(w, 4)) ^ rd(w as usize);
                ecx = ecx.wrapping_add(1);
                edx &= 0x7FFF_FFFF;
                let w = st.wrapping_add(ecx.wrapping_mul(4));
                edx ^= rd(o(w, 0xFFFF_FFFC));
                let esi = edx & 1;
                edx >>= 1;
                edx ^= rd(TBL + esi as usize * 4);
                edx ^= rd(o(w, 0x630));
                wd(o(w, 0xFFFF_FFFC), edx);
                if (ecx as i32) >= 0xE3 {
                    break;
                }
            }
            if (ecx as i32) < 0x26F {
                loop {
                    let w = st.wrapping_add(ecx.wrapping_mul(4));
                    edx = rd(o(w, 4)) ^ rd(w as usize);
                    ecx = ecx.wrapping_add(1);
                    edx &= 0x7FFF_FFFF;
                    let w = st.wrapping_add(ecx.wrapping_mul(4));
                    edx ^= rd(o(w, 0xFFFF_FFFC));
                    let esi = edx & 1;
                    edx >>= 1;
                    edx ^= rd(TBL + esi as usize * 4);
                    edx ^= rd(o(w, 0xFFFF_FC70)); // - 0x390
                    wd(o(w, 0xFFFF_FFFC), edx);
                    if (ecx as i32) >= 0x26F {
                        break;
                    }
                }
            }
            ecx = rd(o(st, 0x9BC));
            ecx ^= rd(st as usize);
            ecx &= 0x7FFF_FFFF;
            ecx ^= rd(o(st, 0x9BC));
            edx = ecx & 1;
            edx = rd(TBL + edx as usize * 4);
            edx ^= rd(o(st, 0x630));
            ecx >>= 1;
            edx ^= ecx;
            wd(o(st, 0x9BC), edx);
            wd(o(st, 0x9C0), 0);
        }
        edx = rd(o(st, 0x9C0));
        ecx = rd(st.wrapping_add(edx.wrapping_mul(4)) as usize);
        edx = edx.wrapping_add(1);
        wd(o(st, 0x9C0), edx);
        let mut eax = ecx >> 11;
        ecx ^= eax;
        edx = ecx & 0xFF3A_58AD;
        edx <<= 7;
        ecx ^= edx;
        eax = ecx & 0xFFFF_DF8C;
        eax <<= 15;
        ecx ^= eax;
        eax = ecx >> 18;
        eax ^= ecx;
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(IDX_BDCC70, t_bdcc70, e_bdcc70, i_bdcc70, "ret");

/// The `fcompi` select of the min / max helpers: `l1` loaded first, `l2` second (ST0); `jbe` is taken
/// when l2 <= l1 or unordered. The stored temporaries are the quieted floats.
#[inline(always)]
fn pick(l1: u32, l2: u32, taken_is_l2: bool) -> u32 {
    let (l1, l2) = (qn(l1), qn(l2));
    let taken = le_or_nan(l2, l1);
    if taken == taken_is_l2 { l2 } else { l1 }
}

// 0xBF50A0 aabb_extend_by_point_ecx_edx: ECX = box (min xyz, max xyz), EDX = point
unsafe fn i_bf50a0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let (b, p) = (r.ecx, r.edx);
        let mut last = 0u32;
        for k in 0..3u32 {
            let x = rd(o(b, 4 * k));
            let y = rd(o(p, 4 * k));
            last = pick(x, y, true);
            wd(o(b, 4 * k), last);
        }
        for k in 0..3u32 {
            let x = rd(o(b, 0xC + 4 * k));
            let y = rd(o(p, 4 * k));
            last = pick(y, x, false);
            wd(o(b, 0xC + 4 * k), last);
        }
        set_xmm(r, 0, last);
    }
}
port!(IDX_BF50A0, t_bf50a0, e_bf50a0, i_bf50a0, "ret");

// 0xBF53F0 aabb_extend_by_point_ecx_esi: min corner at ECX takes the minimum with ESI, max corner at EDX the
// maximum with EDI
unsafe fn i_bf53f0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut last = 0u32;
        for k in 0..3u32 {
            let x = rd(o(r.ecx, 4 * k));
            let y = rd(o(r.esi, 4 * k));
            last = pick(x, y, true);
            wd(o(r.ecx, 4 * k), last);
        }
        for k in 0..3u32 {
            let x = rd(o(r.edx, 4 * k));
            let y = rd(o(r.edi, 4 * k));
            last = pick(y, x, false);
            wd(o(r.edx, 4 * k), last);
        }
        set_xmm(r, 0, last);
    }
}
port!(IDX_BF53F0, t_bf53f0, e_bf53f0, i_bf53f0, "ret");

// 0xC1A740 vec4_min_in_place_ecx_edx: ECX = vec4 (min with the vec4 at EDX), in place
unsafe fn i_c1a740(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut last = 0u32;
        for k in 0..4u32 {
            let x = rd(o(r.ecx, 4 * k));
            let y = rd(o(r.edx, 4 * k));
            last = if k < 2 { pick(x, y, true) } else { pick(y, x, false) };
            wd(o(r.ecx, 4 * k), last);
        }
        set_xmm(r, 0, last);
    }
}
port!(IDX_C1A740, t_c1a740, e_c1a740, i_c1a740, "ret");

// 0xBF6180 aabb_corner_select_esi_ecx_edx: ESI = corner index 0..7 (bit 0 = x, 1 = y, 2 = z picks the
// box at EDX instead of ECX in a fixed pattern), [esp+4] = dest vec3
unsafe fn i_bf6180(r: &mut Pushad, a: *const u32) {
    unsafe {
        let dest = arg(a, 0);
        r.eax = dest;
        if r.esi > 7 {
            return;
        }
        // (x from edx?, y from edx?, z from edx?) per case
        const SEL: [(bool, bool, bool); 8] = [
            (false, false, true),
            (false, true, true),
            (true, true, true),
            (true, false, true),
            (false, false, false),
            (false, true, false),
            (true, true, false),
            (true, false, false),
        ];
        let (xe, ye, ze) = SEL[r.esi as usize];
        let (c, d) = (r.ecx, r.edx);
        let x = qn(rd(o(if xe { d } else { c }, 0)));
        let z = rd(o(if ze { d } else { c }, 8));
        let y = rd(o(if ye { d } else { c }, 4));
        wd(dest as usize, x);
        wd(o(dest, 8), z);
        wd(o(dest, 4), y);
        set_xmm(r, 0, y);
        set_xmm(r, 1, z);
    }
}
port!(IDX_BF6180, t_bf6180, e_bf6180, i_bf6180, "ret");

// ---- x87 helpers -------------------------------------------------------------------------------------------

/// x87 binary-op NaN rules (dest `d`, source `s`): one NaN gives that NaN quieted, two give the one with the
/// larger significand.
#[inline(always)]
fn xnan(d: f64, s: f64) -> Option<f64> {
    let q = |x: f64| f64::from_bits(x.to_bits() | 0x0008_0000_0000_0000);
    let m = 0x000F_FFFF_FFFF_FFFFu64;
    match (d.is_nan(), s.is_nan()) {
        (false, false) => None,
        (true, false) => Some(q(d)),
        (false, true) => Some(q(s)),
        (true, true) => Some(q(if (s.to_bits() & m) > (d.to_bits() & m) { s } else { d })),
    }
}

#[inline(always)]
fn is_snan(v: u32) -> bool {
    (v & 0x7F80_0000) == 0x7F80_0000 && (v & 0x007F_FFFF) != 0 && (v & 0x0040_0000) == 0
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

// 0xAB8250 unlockable_progress_223f1ec_add_clamped_stack: [0x223F1EC] = clamp(that + [esp+4], 0, 1); the
// argument slot receives the sum; AX = the x87 status word of the last compare
unsafe fn i_ab8250(r: &mut Pushad, a: *const u32) {
    unsafe {
        let g = rd(0x0223_F1EC);
        let x = rd(a as usize);
        let mut fl = 0u32; // sticky IE / DE / UE / PE bits
        for v in [g, x] {
            if is_snan(v) {
                fl |= 1;
            }
            if is_denorm(v) {
                fl |= 2;
            }
        }
        let (gd, xd) = (f32::from_bits(g) as f64, f32::from_bits(x) as f64);
        let sum = match xnan(gd, xd) {
            Some(n) => n,
            None => {
                let s = gd + xd;
                if s.is_finite() {
                    let bb = s - gd;
                    let err = (gd - (s - bb)) + (xd - bb);
                    if err != 0.0 {
                        fl |= 0x20;
                    }
                }
                s
            }
        };
        let v = sum as f32;
        let vb = v.to_bits();
        if !sum.is_nan() {
            if (v as f64) != sum {
                fl |= 0x20;
                if v.is_infinite() {
                    fl |= 0x08;
                } else if v == 0.0 || v.abs() < f32::MIN_POSITIVE {
                    fl |= 0x10;
                }
            }
        }
        wd(a as usize, vb);
        let vf = f32::from_bits(vb) as f64;
        if is_denorm(vb) {
            fl |= 2;
        }
        // fldz; fld v; fcom st(1)
        let cc1 = fcom_cc(vf, 0.0);
        if vf.is_nan() {
            fl |= 1;
        }
        let mut sw = 0x3000 | cc1 | fl;
        let out;
        if (cc1 & 0x4100) != 0 {
            out = 0u32;
        } else {
            // fstp st(1); fld1; fcom st(1)
            let cc2 = fcom_cc(1.0, vf);
            sw = 0x3000 | cc2 | fl;
            out = if (cc2 & 0x4100) != 0 { 0x3F80_0000 } else { vb };
        }
        wd(0x0223_F1EC, out);
        r.eax = (r.eax & 0xFFFF_0000) | sw;
    }
}
port!(IDX_AB8250, t_ab8250, e_ab8250, i_ab8250, "ret");

// 0xCEBCA0 rig_blend_weight_244_set_clamped_ecx_stack: ECX = index (>= 0), [esp+4] = weight clamped to 0..1 and
// stored at the indexed record + 0x244
unsafe fn i_cebca0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ecx = r.ecx;
        if (ecx as i32) < 0 {
            return;
        }
        let hi = ((ecx as i32 as i64) * (0xAC76_9185u32 as i32 as i64) >> 32) as i32;
        let edx = (hi.wrapping_add(ecx as i32)) >> 7;
        let q = (edx as u32).wrapping_add((edx as u32) >> 31);
        let eax = q.wrapping_mul(0xBE);
        let ecx2 = ecx
            .wrapping_sub(eax)
            .wrapping_mul(0x5E8)
            .wrapping_add(0x0340_D240);
        r.edx = edx as u32;
        r.eax = eax;
        r.ecx = ecx2;
        if ecx2 == 0 {
            return;
        }
        let x = rd(a as usize);
        let mut fl = 0u32;
        if is_snan(x) {
            fl |= 1;
        }
        if is_denorm(x) {
            fl |= 2;
        }
        let v = f32::from_bits(x) as f64;
        let cc1 = fcom_cc(v, 0.0);
        if v.is_nan() {
            fl |= 1;
        }
        let mut sw = 0x3000 | cc1 | fl;
        if (cc1 & 0x4100) != 0 {
            wd(a as usize, 0);
            wd(o(ecx2, 0x244), 0);
        } else {
            let cc2 = fcom_cc(1.0, v);
            sw = 0x3000 | cc2 | fl;
            if (cc2 & 0x4100) != 0 {
                wd(a as usize, 0x3F80_0000);
                wd(o(ecx2, 0x244), 0x3F80_0000);
            } else {
                wd(o(ecx2, 0x244), x);
            }
        }
        r.eax = (eax & 0xFFFF_0000) | sw;
    }
}
port!(IDX_CEBCA0, t_cebca0, e_cebca0, i_cebca0, "ret");

// 0xAA8110 vehicle_effective_speed_by_class_eax: EAX = vehicle; returns the speed on ST0
extern "C" fn e_aa8110(r: &mut Pushad, a: *const u32) -> f32 {
    unsafe {
        count(IDX_AA8110);
        let veh = r.eax;
        if veh != 0 {
            let ci = rd(o(veh, 0x84E4));
            if rd(o(ci, 0x9C)) == 3 {
                return 0.0;
            }
        }
        // `cmp byte [eax + 0x84D8], 1` faults on a null vehicle
        if rb(o(veh, 0x84D8)) != 1 {
            return 0.0;
        }
        let edx = rd(o(veh, 0x84E4));
        r.edx = edx;
        let c = rd(o(edx, 0x9C));
        // `pop ecx` takes back the local slot: 0.0f or the result stored in it
        if c > 5 {
            r.ecx = 0;
            return 0.0;
        }
        match c {
            3 => {
                r.ecx = 0;
                0.0
            }
            4 => {
                let p = rd(o(veh, 0x550));
                r.eax = p;
                let b = qn(rd(o(p, 0x90)));
                r.ecx = b;
                f32::from_bits(b)
            }
            _ => {
                let mut s = St::of(r);
                s.ecx = rd(o(veh, 0x53C));
                let below = bw(a, &[r.ecx]);
                let (w, n) = mkw(&[], &below);
                let v = s.callf(0x00AF_E390, &w[..n]);
                r.eax = s.eax;
                r.edx = s.edx;
                let v = v as f32;
                r.ecx = v.to_bits();
                v
            }
        }
    }
}
thunk!(t_aa8110, e_aa8110, "ret");

#[inline(always)]
fn xmul(d: f64, s: f64) -> f64 {
    xnan(d, s).unwrap_or(d * s)
}
#[inline(always)]
fn xadd(d: f64, s: f64) -> f64 {
    xnan(d, s).unwrap_or(d + s)
}
/// `fld dword` as the x87 holds it (a signalling NaN comes out quiet).
#[inline(always)]
fn fl32(bits: u32) -> f64 {
    f32::from_bits(qn(bits)) as f64
}

/// Direct call returning on ST0 with the original's stack words.
#[inline(always)]
unsafe fn cvf(s: &mut St, f: usize, top: &[u32], below: &[u32]) -> f64 {
    unsafe {
        let (w, n) = mkw(top, below);
        s.callf(f, &w[..n])
    }
}

// 0xAE9DF0 vehicle_info_parse_braking: EAX = xml node, [esp+4] = dest object, [esp+8] = defaults object,
// [esp+0xC] = use-global-defaults flag
unsafe fn i_ae9df0(r: &mut Pushad, a: *const u32) {
    unsafe {
        const NAME0: u32 = 0x00E4_6F1C;
        let dest = arg(a, 0);
        let dflt = arg(a, 1);
        let bl = arg(a, 2) as u8;
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, r.ebp, r.ebx]);
        s.ebx = lo(s.ebx, bl as u32);
        s.ebp = dest;
        let mut found = 0u32;
        if r.eax != 0 {
            let mut edi = rd(o(r.eax, 8));
            if edi != 0 {
                loop {
                    let e = rd(edi as usize);
                    s.eax = e;
                    s.edi = edi;
                    cv(&mut s, 0x00C9_9030, &[e, NAME0], &below);
                    if s.eax == 0 {
                        found = edi;
                        break;
                    }
                    edi = rd(o(edi, 4));
                    if edi == 0 {
                        break;
                    }
                }
            }
        }
        if found == 0 {
            if bl != 0 {
                let v0 = qn(rd(0x0312_DDE0));
                wd(o(dest, 0x3C8), v0);
                s.eax = lo(s.eax, 1);
                let v1 = qn(rd(0x0312_DDE4));
                wd(o(dest, 0x3CC), v1);
                let v2 = qn(rd(0x0312_DE9C));
                wd(o(dest, 0x3D0), v2);
            } else {
                s.eax = dflt;
                let v0 = qn(rd(o(dflt, 0x3C8)));
                wd(o(dest, 0x3C8), v0);
                let v1 = qn(rd(o(dflt, 0x3CC)));
                wd(o(dest, 0x3CC), v1);
                let v2 = qn(rd(o(dflt, 0x3D0)));
                s.eax = lo(dflt, 1);
                wd(o(dest, 0x3D0), v2);
            }
            out_acd(&s, r);
            return;
        }
        // found: three child parsers (0xB74F60: ECX = name, ESI = destination, [esp] = node)
        let below2 = bw(a, &[r.esi, r.edi, r.ebp, r.ebx]);
        s.edi = found;
        for (it, (k, name, gl)) in [(0x3C8u32, 0x00E4_6F24u32, 0x0312_DDE0usize), (0x3CC, 0x00E4_6F38, 0x0312_DDE4), (0x3D0, 0x00E4_6F4C, 0x0312_DE9C)].into_iter().enumerate() {
            s.esi = o(dest, k) as u32;
            let v = if bl != 0 { rd(gl) } else { rd(o(dflt, k)) };
            wd(s.esi as usize, qn(v));
            if bl == 0 && it == 1 {
                s.edx = dflt;
            }
            if bl == 0 && it == 2 {
                s.eax = dflt;
            }
            s.ecx = name;
            cv(&mut s, 0x00B7_4F60, &[found], &below2);
        }
        s.eax = lo(s.eax, 1);
        out_acd(&s, r);
    }
}
port!(IDX_AE9DF0, t_ae9df0, e_ae9df0, i_ae9df0, "ret");

// 0xBDE410 vec3_normalize_xz_in_place_esi: ESI = vec3; (x, 0, z) / |(x, z)|, or (1, 0, 0) when the length is tiny
unsafe fn i_bde410(r: &mut Pushad, a: *const u32) {
    unsafe {
        let v = r.esi;
        let zb = qn(rd(o(v, 8)));
        let xb = qn(rd(o(v, 0)));
        let (z, x) = (f32::from_bits(zb) as f64, f32::from_bits(xb) as f64);
        let x2 = xmul(x, x);
        let z2 = xmul(z, z);
        let q = xadd(z2, x2) as f32;
        let mut s = St::of(r);
        let below = bw(a, &[]);
        let lres = cvf(&mut s, 0x0040_EA20, &[q.to_bits()], &below);
        let lf = lres as f32;
        let lbits = lf.to_bits();
        let l = fl32(lbits);
        let l2 = match xnan(l, 0.0) {
            Some(n) => n as f32,
            None => (l - 0.0) as f32,
        };
        let l2d = fl32(l2.to_bits());
        const EPS: f64 = 1.0000000116860974e-07;
        let le = |a: f64, b: f64| !(a > b); // a <= b or unordered
        let go = if le(EPS, l2d) {
            true
        } else {
            le(EPS, -l2d)
        };
        if go {
            wd(o(v, 4), 0);
            let inv = match xnan(l2d, 1.0) {
                Some(n) => n,
                None => 1.0 / l2d,
            };
            let invf = inv as f32;
            let invd = fl32(invf.to_bits());
            let xs = xmul(x, invd) as f32;
            wd(v as usize, xs.to_bits());
            let zs = xmul(invd, z) as f32;
            wd(o(v, 8), zs.to_bits());
            set_xmm(r, 0, lbits);
        } else {
            wd(v as usize, 0x3F80_0000);
            wd(o(v, 4), 0);
            wd(o(v, 8), 0);
            set_xmm(r, 0, 0x3F80_0000);
        }
        out_acd(&s, r);
    }
}
port!(IDX_BDE410, t_bde410, e_bde410, i_bde410, "ret");

// 0xBE5340 mat33_rotation_y_esi_stack: ESI = 3x3 matrix, [esp+4] = angle (the slot receives sin); ret 4
unsafe fn i_be5340(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ang = qn(rd(a as usize));
        let mut s = St::of(r);
        let below = bw(a, &[0, 0]);
        let c = cvf(&mut s, 0x0040_B820, &[ang], &below) as f32;
        let ang2 = qn(rd(a as usize));
        let sn = cvf(&mut s, 0x0042_8CD0, &[ang2], &below) as f32;
        wd(a as usize, sn.to_bits());
        let m = r.esi;
        let cb = qn(c.to_bits());
        wd(m as usize, cb);
        wd(o(m, 4), 0);
        let sb = qn(sn.to_bits());
        wd(o(m, 0xC), 0);
        wd(o(m, 8), sb);
        wd(o(m, 0x14), 0);
        wd(o(m, 0x1C), 0);
        let ns = f32::from_bits(sb);
        wd(o(m, 0x18), (-ns).to_bits());
        wd(o(m, 0x10), 0x3F80_0000);
        wd(o(m, 0x20), c.to_bits());
        set_xmm(r, 0, c.to_bits());
        set_xmm(r, 1, 0x3F80_0000);
        out_acd(&s, r);
    }
}
port!(IDX_BE5340, t_be5340, e_be5340, i_be5340, "ret 4");

// 0xBF8E40 text_stream_read_float_esi: EAX = stream (cursor at +4); parses [-]int[.frac] and returns it on ST0
extern "C" fn e_bf8e40(r: &mut Pushad, a: *const u32) -> f64 {
    unsafe {
        count(IDX_BF8E40);
        let stream = r.eax;
        let mut s = St::of(r);
        s.esi = stream;
        let below = bw(a, &[r.esi]);
        s.eax = stream;
        cv(&mut s, 0x00BF_82F0, &[], &below);
        let mut eax = rd(o(s.esi, 4));
        let mut sign = false;
        if rb(eax as usize) == b'-' {
            eax = eax.wrapping_add(1);
            sign = true;
            wd(o(s.esi, 4), eax);
        }
        let mut ecx = rd(o(s.esi, 4));
        let mut edx;
        if rb(ecx as usize) != b'.' {
            // integer part through 0xBF8D70
            let mut neg = false;
            s.eax = s.esi;
            cv(&mut s, 0x00BF_82F0, &[], &below);
            eax = rd(o(s.esi, 4));
            if rb(eax as usize) == b'-' {
                eax = eax.wrapping_add(1);
                neg = true;
                wd(o(s.esi, 4), eax);
            }
            s.eax = eax;
            cv(&mut s, 0x00BF_8D70, &[], &below);
            eax = s.eax;
            if neg {
                eax = (eax as i32).wrapping_neg() as u32;
            }
            ecx = rd(o(s.esi, 4));
            edx = eax;
            if rb(ecx as usize) != b'.' {
                if sign {
                    eax = (eax as i32).wrapping_neg() as u32;
                }
                r.eax = eax;
                r.ecx = ecx;
                r.edx = edx;
                return (eax as i32) as f64;
            }
        } else {
            edx = 0;
        }
        // fraction
        let scale0 = rd(0x00DD_1C88);
        let mut frac = 0u32;
        let mut scale = scale0;
        eax = ecx.wrapping_add(1);
        wd(o(s.esi, 4), eax);
        if (rb(eax as usize) as i8) >= 0x30 {
            let k = f64::from_bits((rd(0x00DD_50E8) as u64) | ((rd(0x00DD_50EC) as u64) << 32));
            loop {
                let cl = rb(eax as usize);
                ecx = lo(ecx, cl as u32);
                if (cl as i8) > 0x39 {
                    break;
                }
                let d = ((cl as i8 as i32) - 0x30) as f64;
                eax = eax.wrapping_add(1);
                ecx = eax;
                wd(o(s.esi, 4), eax);
                let sc = fl32(scale);
                let ds = xmul(d, sc);
                let f = fl32(frac);
                let sum = xadd(ds, f);
                frac = (sum as f32).to_bits();
                scale = (xmul(sc, k) as f32).to_bits();
                if (rb(ecx as usize) as i8) < 0x30 {
                    break;
                }
            }
        }
        let mut xmm0 = scale0;
        if sign {
            let c = f32::from_bits(rd(0x00E5_BFB0));
            let v = c - f32::from_bits(frac);
            xmm0 = v.to_bits();
            edx = (edx as i32).wrapping_neg() as u32;
            frac = xmm0;
        }
        let sum = xadd(edx as i32 as f64, fl32(frac));
        let res = sum as f32;
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
        set_xmm(r, 0, xmm0);
        res as f64
    }
}
thunk!(t_bf8e40, e_bf8e40, "ret");

const IDX_AA7460: usize = 0;
const IDX_AAE4F0: usize = 1;
const IDX_AB4AF0: usize = 2;
const IDX_AB7200: usize = 3;
const IDX_B03EB0: usize = 4;
const IDX_B07BA0: usize = 5;
const IDX_B0B370: usize = 6;
const IDX_BDD520: usize = 7;
const IDX_BDD5F0: usize = 8;
const IDX_C239A0: usize = 9;
const IDX_C14AB0: usize = 10;
const IDX_B81CC0: usize = 11;
const IDX_B81D50: usize = 12;
const IDX_BF2D10: usize = 13;
const IDX_AB6E20: usize = 14;
const IDX_BDCB90: usize = 15;
const IDX_BF82F0: usize = 16;
const IDX_BF9080: usize = 17;
const IDX_BE12F0: usize = 18;
const IDX_BFEF40: usize = 19;
const IDX_BDCC70: usize = 20;
const IDX_BF50A0: usize = 21;
const IDX_BF53F0: usize = 22;
const IDX_C1A740: usize = 23;
const IDX_BF6180: usize = 24;
const IDX_AB8250: usize = 25;
const IDX_CEBCA0: usize = 26;
const IDX_AA8110: usize = 27;
const IDX_AE9DF0: usize = 28;
const IDX_BDE410: usize = 29;
const IDX_BE5340: usize = 30;
const IDX_BF8E40: usize = 31;
const B_AA7460: [u8; 52] = [
    0x85, 0xC9, 0x75, 0x03, 0x33, 0xC0, 0xC3, 0x80, 0xB9, 0xD8, 0x84, 0x00, 0x00, 0x01, 0x74, 0x07,
    0xB8, 0x08, 0x00, 0x00, 0x00, 0xEB, 0x0A, 0x8B, 0x81, 0xE8, 0x6C, 0x00, 0x00, 0x85, 0xC0, 0x74,
    0xE3, 0x3B, 0xD0, 0x7D, 0xDF, 0x8D, 0x04, 0xD2, 0x8B, 0x84, 0x81, 0xB0, 0x8A, 0x00, 0x00, 0xE9,
    0xCC, 0x98, 0xEB, 0xFF,
];
const B_AAE4F0: [u8; 59] = [
    0x85, 0xC9, 0x74, 0x1F, 0x8B, 0xC1, 0x25, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE0, 0x04, 0x8B, 0x80,
    0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x0B, 0x39, 0x48, 0x44, 0x75, 0x06, 0x83, 0x78, 0x4C,
    0x05, 0x74, 0x03, 0x33, 0xC0, 0xC3, 0x8B, 0x80, 0xE4, 0x84, 0x00, 0x00, 0x83, 0xC0, 0x04, 0x80,
    0x78, 0x78, 0x01, 0x75, 0xEE, 0x8B, 0x08, 0x8B, 0x41, 0x3C, 0xC3,
];
const B_AB4AF0: [u8; 35] = [
    0xA1, 0xAC, 0x43, 0xE8, 0x00, 0x05, 0x2C, 0x01, 0x00, 0x00, 0x3D, 0x00, 0xD2, 0x49, 0x6B, 0x89,
    0x81, 0xFC, 0x8F, 0x00, 0x00, 0x7E, 0x0B, 0x05, 0x00, 0x2E, 0xB6, 0x94, 0x89, 0x81, 0xFC, 0x8F,
    0x00, 0x00, 0xC3,
];
const B_AB7200: [u8; 49] = [
    0x85, 0xC9, 0x74, 0x1F, 0x8B, 0xC1, 0x25, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE0, 0x04, 0x8B, 0x80,
    0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x0B, 0x39, 0x48, 0x44, 0x75, 0x06, 0x83, 0x78, 0x4C,
    0x05, 0x74, 0x03, 0x32, 0xC0, 0xC3, 0x8A, 0x80, 0x3A, 0x95, 0x00, 0x00, 0xD0, 0xE8, 0x24, 0x01,
    0xC3,
];
const B_B03EB0: [u8; 55] = [
    0x85, 0xD2, 0x74, 0x16, 0x8B, 0x82, 0xE4, 0x84, 0x00, 0x00, 0x8B, 0x88, 0x9C, 0x00, 0x00, 0x00,
    0x83, 0xF9, 0x02, 0x74, 0x08, 0x83, 0xF9, 0x03, 0x74, 0x03, 0x33, 0xC0, 0xC3, 0x33, 0xC0, 0x83,
    0xF9, 0x02, 0x75, 0x07, 0x8D, 0x82, 0xD4, 0x02, 0x00, 0x00, 0xC3, 0x83, 0xF9, 0x03, 0x75, 0x06,
    0x8D, 0x82, 0x08, 0x05, 0x00, 0x00, 0xC3,
];
const B_B07BA0: [u8; 26] = [
    0xE8, 0x8B, 0xFE, 0xFF, 0xFF, 0x85, 0xC0, 0x75, 0x03, 0x32, 0xC0, 0xC3, 0x83, 0x78, 0x04, 0x01,
    0x75, 0xF7, 0x83, 0x78, 0x08, 0x05, 0x0F, 0x94, 0xC0, 0xC3,
];
const B_B0B370: [u8; 148] = [
    0x56, 0x8B, 0x71, 0x44, 0x85, 0xF6, 0x0F, 0x84, 0x84, 0x00, 0x00, 0x00, 0x8B, 0xC6, 0x25, 0xFF,
    0x0F, 0x00, 0x00, 0xC1, 0xE0, 0x04, 0x8B, 0x80, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x70,
    0x39, 0x70, 0x44, 0x75, 0x6B, 0x83, 0x78, 0x4C, 0x01, 0x75, 0x65, 0x8B, 0x80, 0xE0, 0x10, 0x00,
    0x00, 0x85, 0xC0, 0x74, 0x5B, 0x83, 0xB9, 0x74, 0x0D, 0x00, 0x00, 0x00, 0x74, 0x52, 0x8B, 0x08,
    0x85, 0xC9, 0x74, 0x4C, 0x8B, 0xD1, 0x81, 0xE2, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE2, 0x04, 0x8B,
    0x82, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x37, 0x39, 0x48, 0x44, 0x75, 0x32, 0x83, 0x78,
    0x4C, 0x05, 0x75, 0x2C, 0x80, 0xB8, 0xD8, 0x84, 0x00, 0x00, 0x01, 0x75, 0x23, 0xE8, 0x4E, 0xC6,
    0xFF, 0xFF, 0x85, 0xC0, 0x74, 0x16, 0x8B, 0x40, 0x08, 0x83, 0xF8, 0x05, 0x74, 0x12, 0x85, 0xC0,
    0x74, 0x0E, 0x83, 0xF8, 0x01, 0x74, 0x09, 0x83, 0xF8, 0x04, 0x74, 0x04, 0xB0, 0x01, 0x5E, 0xC3,
    0x32, 0xC0, 0x5E, 0xC3,
];
const B_BDD520: [u8; 72] = [
    0x0F, 0xB7, 0x08, 0x66, 0x85, 0xC9, 0x7D, 0x05, 0x66, 0xB8, 0x90, 0x7E, 0xC3, 0x8B, 0x15, 0xB0,
    0x43, 0xE8, 0x00, 0x66, 0x3B, 0xCA, 0x7E, 0x19, 0x8B, 0xC1, 0x2B, 0xC2, 0x0F, 0xB7, 0xC0, 0x66,
    0x3D, 0x48, 0x3F, 0x7E, 0x0B, 0x8B, 0xC2, 0x2B, 0xC1, 0x05, 0x90, 0x7E, 0x00, 0x00, 0xF7, 0xD8,
    0xC3, 0x8B, 0xC2, 0x2B, 0xC1, 0x0F, 0xB7, 0xC0, 0x66, 0x3D, 0x48, 0x3F, 0x7E, 0xF0, 0x8B, 0xC1,
    0x2B, 0xC2, 0x05, 0x90, 0x7E, 0x00, 0x00, 0xC3,
];
const B_BDD5F0: [u8; 43] = [
    0x85, 0xC0, 0x8B, 0x15, 0xB4, 0x43, 0xE8, 0x00, 0x7C, 0x13, 0x03, 0xC2, 0x3D, 0x00, 0xD2, 0x49,
    0x6B, 0x89, 0x01, 0x7E, 0x15, 0x05, 0x00, 0x2E, 0xB6, 0x94, 0x89, 0x01, 0xC3, 0x03, 0xC2, 0x89,
    0x01, 0x79, 0x07, 0x05, 0x00, 0xD2, 0x49, 0x6B, 0x89, 0x01, 0xC3,
];
const B_C239A0: [u8; 39] = [
    0x56, 0x8B, 0x70, 0x08, 0x8B, 0xD1, 0x57, 0x8B, 0x78, 0x14, 0xC1, 0xEA, 0x08, 0x88, 0x14, 0x3E,
    0x8B, 0x50, 0x14, 0x8B, 0x70, 0x08, 0x42, 0x89, 0x50, 0x14, 0x88, 0x0C, 0x32, 0x8B, 0x48, 0x14,
    0x41, 0x5F, 0x89, 0x48, 0x14, 0x5E, 0xC3,
];
const B_C14AB0: [u8; 148] = [
    0x56, 0xBA, 0x10, 0x00, 0x00, 0x00, 0x57, 0x8B, 0x31, 0x3B, 0x30, 0x75, 0x12, 0x83, 0xEA, 0x04,
    0x83, 0xC0, 0x04, 0x83, 0xC1, 0x04, 0x83, 0xFA, 0x04, 0x73, 0xEC, 0x85, 0xD2, 0x74, 0x67, 0x0F,
    0xB6, 0x31, 0x0F, 0xB6, 0x38, 0x2B, 0xF7, 0x75, 0x45, 0x83, 0xEA, 0x01, 0x83, 0xC0, 0x01, 0x83,
    0xC1, 0x01, 0x85, 0xD2, 0x74, 0x50, 0x0F, 0xB6, 0x31, 0x0F, 0xB6, 0x38, 0x2B, 0xF7, 0x75, 0x2E,
    0x83, 0xEA, 0x01, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x01, 0x85, 0xD2, 0x74, 0x39, 0x0F, 0xB6, 0x31,
    0x0F, 0xB6, 0x38, 0x2B, 0xF7, 0x75, 0x17, 0x83, 0xEA, 0x01, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x01,
    0x85, 0xD2, 0x74, 0x22, 0x0F, 0xB6, 0x31, 0x0F, 0xB6, 0x00, 0x2B, 0xF0, 0x74, 0x18, 0x85, 0xF6,
    0xB8, 0x01, 0x00, 0x00, 0x00, 0x7F, 0x11, 0x83, 0xC8, 0xFF, 0x33, 0xC9, 0x85, 0xC0, 0x0F, 0x94,
    0xC1, 0x5F, 0x5E, 0x8B, 0xC1, 0xC3, 0x33, 0xC0, 0x33, 0xC9, 0x85, 0xC0, 0x0F, 0x94, 0xC1, 0x5F,
    0x5E, 0x8B, 0xC1, 0xC3,
];
const B_B81CC0: [u8; 84] = [
    0x56, 0x57, 0x8B, 0x7C, 0x24, 0x0C, 0x8B, 0xF0, 0x33, 0xC0, 0x85, 0xFF, 0x75, 0x0A, 0x5F, 0xB8,
    0x57, 0x00, 0x07, 0x80, 0x5E, 0xC2, 0x04, 0x00, 0x0F, 0xB7, 0x16, 0x66, 0x85, 0xD2, 0x74, 0x1E,
    0x66, 0x89, 0x11, 0x83, 0xC1, 0x02, 0x83, 0xC6, 0x02, 0x83, 0xEF, 0x01, 0x75, 0xEA, 0x83, 0xE9,
    0x02, 0x66, 0x89, 0x39, 0x5F, 0xB8, 0x7A, 0x00, 0x07, 0x80, 0x5E, 0xC2, 0x04, 0x00, 0x85, 0xFF,
    0x75, 0x08, 0x83, 0xE9, 0x02, 0xB8, 0x7A, 0x00, 0x07, 0x80, 0x5F, 0x66, 0xC7, 0x01, 0x00, 0x00,
    0x5E, 0xC2, 0x04, 0x00,
];
const B_B81D50: [u8; 56] = [
    0xB9, 0x00, 0x01, 0x00, 0x00, 0x33, 0xC0, 0x66, 0x39, 0x02, 0x74, 0x0A, 0x83, 0xC2, 0x02, 0x83,
    0xE9, 0x01, 0x75, 0xF3, 0xEB, 0x04, 0x85, 0xC9, 0x75, 0x05, 0xB8, 0x57, 0x00, 0x07, 0x80, 0x85,
    0xF6, 0x74, 0x14, 0x85, 0xC0, 0x7C, 0x0A, 0xBA, 0x00, 0x01, 0x00, 0x00, 0x2B, 0xD1, 0x89, 0x16,
    0xC3, 0xC7, 0x06, 0x00, 0x00, 0x00, 0x00, 0xC3,
];
const B_BF2D10: [u8; 111] = [
    0x53, 0x56, 0x57, 0x8B, 0xF1, 0x8B, 0xF8, 0x0F, 0xB7, 0x06, 0x50, 0xE8, 0x5D, 0xA0, 0x0A, 0x00,
    0x0F, 0xB7, 0x0F, 0x51, 0x8B, 0xD8, 0xE8, 0x52, 0xA0, 0x0A, 0x00, 0x83, 0xC4, 0x08, 0x3B, 0xD8,
    0x75, 0x28, 0x66, 0x83, 0x3E, 0x00, 0x74, 0x41, 0x0F, 0xB7, 0x56, 0x02, 0x83, 0xC6, 0x02, 0x52,
    0x83, 0xC7, 0x02, 0xE8, 0x35, 0xA0, 0x0A, 0x00, 0x8B, 0xD8, 0x0F, 0xB7, 0x07, 0x50, 0xE8, 0x2A,
    0xA0, 0x0A, 0x00, 0x83, 0xC4, 0x08, 0x3B, 0xD8, 0x74, 0xD8, 0x0F, 0xB7, 0x0E, 0x51, 0xE8, 0x1A,
    0xA0, 0x0A, 0x00, 0x0F, 0xB7, 0x17, 0x52, 0x8B, 0xF0, 0xE8, 0x0F, 0xA0, 0x0A, 0x00, 0x83, 0xC4,
    0x08, 0x2B, 0xF0, 0x5F, 0x8B, 0xC6, 0x5E, 0x5B, 0xC3, 0x5F, 0x5E, 0x33, 0xC0, 0x5B, 0xC3,
];
const B_AB6E20: [u8; 323] = [
    0x85, 0xD2, 0x75, 0x03, 0x32, 0xC0, 0xC3, 0x83, 0xBA, 0xEC, 0x84, 0x00, 0x00, 0x00, 0x74, 0x03,
    0xB0, 0x01, 0xC3, 0x53, 0xBB, 0x01, 0x00, 0x00, 0x00, 0x38, 0x9A, 0xD8, 0x84, 0x00, 0x00, 0x55,
    0x8D, 0x6B, 0x07, 0x75, 0x06, 0x8B, 0xAA, 0xE8, 0x6C, 0x00, 0x00, 0x56, 0x33, 0xF6, 0x85, 0xED,
    0x57, 0x0F, 0x8E, 0xFE, 0x00, 0x00, 0x00, 0x8D, 0xBA, 0xB0, 0x8A, 0x00, 0x00, 0x8D, 0x49, 0x00,
    0x38, 0x9A, 0xD8, 0x84, 0x00, 0x00, 0x74, 0x07, 0xB8, 0x08, 0x00, 0x00, 0x00, 0xEB, 0x0A, 0x8B,
    0x82, 0xE8, 0x6C, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x3A, 0x3B, 0xF0, 0x7D, 0x36, 0x8B, 0x47, 0x0C,
    0xE8, 0xDB, 0x9E, 0xEA, 0xFF, 0x85, 0xC0, 0x74, 0x2A, 0x80, 0xB8, 0xCC, 0x03, 0x00, 0x00, 0x02,
    0x75, 0x0D, 0x83, 0xB8, 0x78, 0x11, 0x00, 0x00, 0x00, 0x0F, 0x85, 0xBD, 0x00, 0x00, 0x00, 0x80,
    0x7C, 0x24, 0x14, 0x00, 0x74, 0x0D, 0xE8, 0x95, 0xC6, 0xEA, 0xFF, 0x84, 0xC0, 0x0F, 0x85, 0xA9,
    0x00, 0x00, 0x00, 0x38, 0x9A, 0xD8, 0x84, 0x00, 0x00, 0x74, 0x07, 0xB8, 0x08, 0x00, 0x00, 0x00,
    0xEB, 0x0A, 0x8B, 0x82, 0xE8, 0x6C, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x31, 0x3B, 0xF0, 0x7D, 0x2D,
    0x8B, 0x07, 0xE8, 0x89, 0x9E, 0xEA, 0xFF, 0x85, 0xC0, 0x74, 0x22, 0x80, 0xB8, 0xCC, 0x03, 0x00,
    0x00, 0x02, 0x75, 0x09, 0x83, 0xB8, 0x78, 0x11, 0x00, 0x00, 0x00, 0x75, 0x6F, 0x80, 0x7C, 0x24,
    0x14, 0x00, 0x74, 0x09, 0xE8, 0x47, 0xC6, 0xEA, 0xFF, 0x84, 0xC0, 0x75, 0x5F, 0x38, 0x9A, 0xD8,
    0x84, 0x00, 0x00, 0x74, 0x07, 0xB8, 0x08, 0x00, 0x00, 0x00, 0xEB, 0x0A, 0x8B, 0x82, 0xE8, 0x6C,
    0x00, 0x00, 0x85, 0xC0, 0x74, 0x32, 0x3B, 0xF0, 0x7D, 0x2E, 0x8B, 0x47, 0x04, 0xE8, 0x3E, 0x9E,
    0xEA, 0xFF, 0x85, 0xC0, 0x74, 0x22, 0x80, 0xB8, 0xCC, 0x03, 0x00, 0x00, 0x02, 0x75, 0x09, 0x83,
    0xB8, 0x78, 0x11, 0x00, 0x00, 0x00, 0x75, 0x24, 0x80, 0x7C, 0x24, 0x14, 0x00, 0x74, 0x09, 0xE8,
    0xFC, 0xC5, 0xEA, 0xFF, 0x84, 0xC0, 0x75, 0x14, 0x03, 0xF3, 0x83, 0xC7, 0x24, 0x3B, 0xF5, 0x0F,
    0x8C, 0x0B, 0xFF, 0xFF, 0xFF, 0x5F, 0x5E, 0x5D, 0x32, 0xC0, 0x5B, 0xC3, 0x5F, 0x5E, 0x5D, 0x8A,
    0xC3, 0x5B, 0xC3,
];
const B_BDCB90: [u8; 91] = [
    0x55, 0x8B, 0x6C, 0x24, 0x08, 0x56, 0x33, 0xF6, 0x85, 0xC9, 0x74, 0x45, 0x8A, 0x01, 0x84, 0xC0,
    0x53, 0x57, 0x8D, 0x79, 0x02, 0x8D, 0x5E, 0x01, 0x74, 0x35, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00,
    0x3B, 0x5C, 0x24, 0x18, 0x77, 0x29, 0x0F, 0xB6, 0xC0, 0x50, 0xE8, 0xBE, 0x01, 0x0C, 0x00, 0x33,
    0xC6, 0x25, 0xFF, 0x00, 0x00, 0x00, 0xC1, 0xEE, 0x08, 0x33, 0x34, 0x85, 0xB8, 0x43, 0xE8, 0x00,
    0x8A, 0x07, 0x83, 0xC4, 0x04, 0x83, 0xC7, 0x02, 0x83, 0xC3, 0x01, 0x84, 0xC0, 0x75, 0xD1, 0x5F,
    0x5B, 0x89, 0x75, 0x00, 0x5E, 0x8B, 0xC5, 0x5D, 0xC2, 0x08, 0x00,
];
const B_BF82F0: [u8; 145] = [
    0x8B, 0x48, 0x04, 0x80, 0x39, 0x00, 0x0F, 0x84, 0x84, 0x00, 0x00, 0x00, 0x8D, 0x64, 0x24, 0x00,
    0x8B, 0x50, 0x04, 0x8A, 0x0A, 0x80, 0xF9, 0x20, 0x7F, 0x12, 0x80, 0xF9, 0x0D, 0x74, 0x57, 0x80,
    0xF9, 0x0A, 0x74, 0x08, 0x83, 0xC2, 0x01, 0x89, 0x50, 0x04, 0xEB, 0x5C, 0x80, 0xF9, 0x0D, 0x74,
    0x45, 0x80, 0xF9, 0x0A, 0x74, 0x40, 0x80, 0xF9, 0x2F, 0x75, 0x55, 0x38, 0x4A, 0x01, 0x75, 0x1E,
    0x8B, 0x48, 0x04, 0x8A, 0x11, 0x80, 0xFA, 0x0D, 0x74, 0x3E, 0x80, 0xFA, 0x0A, 0x74, 0x39, 0x83,
    0xC1, 0x01, 0x8B, 0xD1, 0x89, 0x48, 0x04, 0x80, 0x3A, 0x00, 0x75, 0xE4, 0xEB, 0x2A, 0x80, 0xF9,
    0x2F, 0x75, 0x2D, 0x80, 0x7A, 0x01, 0x2A, 0x75, 0x27, 0x83, 0xC2, 0x02, 0x89, 0x50, 0x04, 0xE8,
    0xCC, 0xFE, 0xFF, 0xFF, 0xEB, 0x12, 0x83, 0xC2, 0x01, 0x80, 0xF9, 0x0A, 0x89, 0x50, 0x04, 0x75,
    0x07, 0x83, 0x80, 0x8C, 0x00, 0x00, 0x00, 0x01, 0x8B, 0x48, 0x04, 0x80, 0x39, 0x00, 0x75, 0x80,
    0xC3,
];
const B_BF9080: [u8; 87] = [
    0x53, 0x8A, 0x5C, 0x24, 0x0C, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x56, 0x8B, 0xC7, 0xE8, 0x5E, 0xF2,
    0xFF, 0xFF, 0x83, 0x47, 0x04, 0x01, 0x8B, 0x4F, 0x04, 0x33, 0xF6, 0x80, 0x39, 0x00, 0x74, 0x1A,
    0x8A, 0x04, 0x31, 0x3C, 0x0D, 0x74, 0x13, 0x3C, 0x0A, 0x74, 0x0F, 0x3A, 0xC3, 0x74, 0x0B, 0x83,
    0xC6, 0x01, 0x8B, 0xC1, 0x80, 0x3C, 0x06, 0x00, 0x75, 0xE6, 0x56, 0x51, 0x55, 0xE8, 0x2E, 0x00,
    0x0A, 0x00, 0x83, 0xC4, 0x0C, 0xC6, 0x04, 0x2E, 0x00, 0x8D, 0x4E, 0x01, 0x01, 0x4F, 0x04, 0x8B,
    0xC6, 0x5E, 0x5D, 0x5B, 0xC2, 0x08, 0x00,
];
const B_BE12F0: [u8; 208] = [
    0x33, 0xC9, 0x33, 0xC0, 0xBA, 0x02, 0x00, 0x00, 0x00, 0x56, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00,
    0x0F, 0xB6, 0xF0, 0x83, 0xC0, 0x01, 0x3D, 0x00, 0x01, 0x00, 0x00, 0x89, 0x14, 0xB5, 0xA0, 0x23,
    0x34, 0x02, 0x7C, 0xEC, 0xB8, 0x30, 0x00, 0x00, 0x00, 0xBA, 0x04, 0x00, 0x00, 0x00, 0x8B, 0xFF,
    0x0F, 0xB6, 0xF0, 0x83, 0xC0, 0x01, 0x83, 0xF8, 0x39, 0x89, 0x14, 0xB5, 0xA0, 0x23, 0x34, 0x02,
    0x7E, 0xEE, 0xB8, 0x41, 0x00, 0x00, 0x00, 0x0F, 0xB6, 0xF0, 0x83, 0xC0, 0x01, 0x83, 0xF8, 0x5A,
    0x89, 0x0C, 0xB5, 0xA0, 0x23, 0x34, 0x02, 0x7E, 0xEE, 0xB8, 0x61, 0x00, 0x00, 0x00, 0x8B, 0xFF,
    0x0F, 0xB6, 0xF0, 0x83, 0xC0, 0x01, 0x83, 0xF8, 0x7A, 0x89, 0x0C, 0xB5, 0xA0, 0x23, 0x34, 0x02,
    0x7E, 0xEE, 0x89, 0x15, 0x58, 0x24, 0x34, 0x02, 0x89, 0x15, 0x54, 0x24, 0x34, 0x02, 0x89, 0x15,
    0x4C, 0x24, 0x34, 0x02, 0x89, 0x0D, 0x1C, 0x25, 0x34, 0x02, 0x89, 0x0D, 0x30, 0x24, 0x34, 0x02,
    0x89, 0x0D, 0x9C, 0x24, 0x34, 0x02, 0x89, 0x0D, 0x24, 0x24, 0x34, 0x02, 0x89, 0x0D, 0x2C, 0x24,
    0x34, 0x02, 0xC7, 0x05, 0x28, 0x24, 0x34, 0x02, 0x01, 0x00, 0x00, 0x00, 0xC7, 0x05, 0xA0, 0x23,
    0x34, 0x02, 0x03, 0x00, 0x00, 0x00, 0x89, 0x0D, 0x88, 0x24, 0x34, 0x02, 0x89, 0x0D, 0x48, 0x24,
    0x34, 0x02, 0x89, 0x0D, 0x10, 0x25, 0x34, 0x02, 0x88, 0x0D, 0xB6, 0xC3, 0x13, 0x02, 0x5E, 0xC3,
];
const B_BFEF40: [u8; 71] = [
    0xD9, 0x07, 0x51, 0x8B, 0xC6, 0xD9, 0x1C, 0x24, 0xE8, 0x23, 0xFF, 0xFF, 0xFF, 0x83, 0xC4, 0x04,
    0x84, 0xC0, 0x74, 0x30, 0xD9, 0x47, 0x04, 0x51, 0x8B, 0xC6, 0xD9, 0x1C, 0x24, 0xE8, 0x0E, 0xFF,
    0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x74, 0x1B, 0xD9, 0x47, 0x08, 0x51, 0x8B, 0xC6, 0xD9,
    0x1C, 0x24, 0xE8, 0xF9, 0xFE, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x74, 0x06, 0xB8, 0x01,
    0x00, 0x00, 0x00, 0xC3, 0x33, 0xC0, 0xC3,
];
const B_BDCC70: [u8; 282] = [
    0x8B, 0x88, 0xC0, 0x09, 0x00, 0x00, 0x81, 0xF9, 0x70, 0x02, 0x00, 0x00, 0x0F, 0x8C, 0xCE, 0x00,
    0x00, 0x00, 0x81, 0xF9, 0x71, 0x02, 0x00, 0x00, 0x75, 0x0A, 0xB9, 0x71, 0x15, 0x00, 0x00, 0xE8,
    0x8C, 0xFF, 0xFF, 0xFF, 0x33, 0xC9, 0x56, 0xEB, 0x07, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00,
    0x8B, 0x54, 0x88, 0x04, 0x33, 0x14, 0x88, 0x83, 0xC1, 0x01, 0x81, 0xE2, 0xFF, 0xFF, 0xFF, 0x7F,
    0x33, 0x54, 0x88, 0xFC, 0x8B, 0xF2, 0xD1, 0xEA, 0x83, 0xE6, 0x01, 0x33, 0x14, 0xB5, 0xA4, 0xFF,
    0xED, 0x00, 0x33, 0x94, 0x88, 0x30, 0x06, 0x00, 0x00, 0x81, 0xF9, 0xE3, 0x00, 0x00, 0x00, 0x89,
    0x54, 0x88, 0xFC, 0x7C, 0xCB, 0x81, 0xF9, 0x6F, 0x02, 0x00, 0x00, 0x7D, 0x38, 0x8D, 0x49, 0x00,
    0x8B, 0x54, 0x88, 0x04, 0x33, 0x14, 0x88, 0x83, 0xC1, 0x01, 0x81, 0xE2, 0xFF, 0xFF, 0xFF, 0x7F,
    0x33, 0x54, 0x88, 0xFC, 0x8B, 0xF2, 0xD1, 0xEA, 0x83, 0xE6, 0x01, 0x33, 0x14, 0xB5, 0xA4, 0xFF,
    0xED, 0x00, 0x33, 0x94, 0x88, 0x70, 0xFC, 0xFF, 0xFF, 0x81, 0xF9, 0x6F, 0x02, 0x00, 0x00, 0x89,
    0x54, 0x88, 0xFC, 0x7C, 0xCB, 0x8B, 0x88, 0xBC, 0x09, 0x00, 0x00, 0x33, 0x08, 0x5E, 0x81, 0xE1,
    0xFF, 0xFF, 0xFF, 0x7F, 0x33, 0x88, 0xBC, 0x09, 0x00, 0x00, 0x8B, 0xD1, 0x83, 0xE2, 0x01, 0x8B,
    0x14, 0x95, 0xA4, 0xFF, 0xED, 0x00, 0x33, 0x90, 0x30, 0x06, 0x00, 0x00, 0xD1, 0xE9, 0x33, 0xD1,
    0x89, 0x90, 0xBC, 0x09, 0x00, 0x00, 0xC7, 0x80, 0xC0, 0x09, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x8B, 0x90, 0xC0, 0x09, 0x00, 0x00, 0x8B, 0x0C, 0x90, 0x83, 0xC2, 0x01, 0x89, 0x90, 0xC0, 0x09,
    0x00, 0x00, 0x8B, 0xC1, 0xC1, 0xE8, 0x0B, 0x33, 0xC8, 0x8B, 0xD1, 0x81, 0xE2, 0xAD, 0x58, 0x3A,
    0xFF, 0xC1, 0xE2, 0x07, 0x33, 0xCA, 0x8B, 0xC1, 0x25, 0x8C, 0xDF, 0xFF, 0xFF, 0xC1, 0xE0, 0x0F,
    0x33, 0xC8, 0x8B, 0xC1, 0xC1, 0xE8, 0x12, 0x33, 0xC1, 0xC3,
];
const B_BF50A0: [u8; 274] = [
    0x83, 0xEC, 0x08, 0xD9, 0x01, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x02, 0xD9, 0x1C, 0x24, 0xD9, 0x44,
    0x24, 0x04, 0xD9, 0x04, 0x24, 0xDF, 0xF1, 0xDD, 0xD8, 0x76, 0x08, 0xF3, 0x0F, 0x10, 0x44, 0x24,
    0x04, 0xEB, 0x05, 0xF3, 0x0F, 0x10, 0x04, 0x24, 0xD9, 0x41, 0x04, 0xF3, 0x0F, 0x11, 0x01, 0xD9,
    0x5C, 0x24, 0x04, 0xD9, 0x42, 0x04, 0xD9, 0x1C, 0x24, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x04, 0x24,
    0xDF, 0xF1, 0xDD, 0xD8, 0x76, 0x08, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xEB, 0x05, 0xF3, 0x0F,
    0x10, 0x04, 0x24, 0xD9, 0x41, 0x08, 0xF3, 0x0F, 0x11, 0x41, 0x04, 0xD9, 0x5C, 0x24, 0x04, 0xD9,
    0x42, 0x08, 0xD9, 0x1C, 0x24, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x04, 0x24, 0xDF, 0xF1, 0xDD, 0xD8,
    0x76, 0x08, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xEB, 0x05, 0xF3, 0x0F, 0x10, 0x04, 0x24, 0xD9,
    0x41, 0x0C, 0xF3, 0x0F, 0x11, 0x41, 0x08, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x02, 0xD9, 0x1C, 0x24,
    0xD9, 0x04, 0x24, 0xD9, 0x44, 0x24, 0x04, 0xDF, 0xF1, 0xDD, 0xD8, 0x76, 0x08, 0xF3, 0x0F, 0x10,
    0x44, 0x24, 0x04, 0xEB, 0x05, 0xF3, 0x0F, 0x10, 0x04, 0x24, 0xD9, 0x41, 0x10, 0xF3, 0x0F, 0x11,
    0x41, 0x0C, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x42, 0x04, 0xD9, 0x1C, 0x24, 0xD9, 0x04, 0x24, 0xD9,
    0x44, 0x24, 0x04, 0xDF, 0xF1, 0xDD, 0xD8, 0x76, 0x08, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xEB,
    0x05, 0xF3, 0x0F, 0x10, 0x04, 0x24, 0xD9, 0x41, 0x14, 0xF3, 0x0F, 0x11, 0x41, 0x10, 0xD9, 0x5C,
    0x24, 0x04, 0xD9, 0x42, 0x08, 0xD9, 0x1C, 0x24, 0xD9, 0x04, 0x24, 0xD9, 0x44, 0x24, 0x04, 0xDF,
    0xF1, 0xDD, 0xD8, 0x76, 0x0F, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xF3, 0x0F, 0x11, 0x41, 0x14,
    0x83, 0xC4, 0x08, 0xC3, 0xF3, 0x0F, 0x10, 0x04, 0x24, 0xF3, 0x0F, 0x11, 0x41, 0x14, 0x83, 0xC4,
    0x08, 0xC3,
];
const B_BF53F0: [u8; 272] = [
    0x83, 0xEC, 0x08, 0xD9, 0x01, 0xD9, 0x1C, 0x24, 0xD9, 0x06, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x04,
    0x24, 0xD9, 0x44, 0x24, 0x04, 0xDF, 0xF1, 0xDD, 0xD8, 0x76, 0x07, 0xF3, 0x0F, 0x10, 0x04, 0x24,
    0xEB, 0x06, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xD9, 0x41, 0x04, 0xF3, 0x0F, 0x11, 0x01, 0xD9,
    0x5C, 0x24, 0x04, 0xD9, 0x46, 0x04, 0xD9, 0x1C, 0x24, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x04, 0x24,
    0xDF, 0xF1, 0xDD, 0xD8, 0x76, 0x08, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xEB, 0x05, 0xF3, 0x0F,
    0x10, 0x04, 0x24, 0xD9, 0x41, 0x08, 0xF3, 0x0F, 0x11, 0x41, 0x04, 0xD9, 0x5C, 0x24, 0x04, 0xD9,
    0x46, 0x08, 0xD9, 0x1C, 0x24, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x04, 0x24, 0xDF, 0xF1, 0xDD, 0xD8,
    0x76, 0x08, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xEB, 0x05, 0xF3, 0x0F, 0x10, 0x04, 0x24, 0xF3,
    0x0F, 0x11, 0x41, 0x08, 0xD9, 0x02, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x07, 0xD9, 0x1C, 0x24, 0xD9,
    0x04, 0x24, 0xD9, 0x44, 0x24, 0x04, 0xDF, 0xF1, 0xDD, 0xD8, 0x76, 0x08, 0xF3, 0x0F, 0x10, 0x44,
    0x24, 0x04, 0xEB, 0x05, 0xF3, 0x0F, 0x10, 0x04, 0x24, 0xD9, 0x42, 0x04, 0xF3, 0x0F, 0x11, 0x02,
    0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x47, 0x04, 0xD9, 0x1C, 0x24, 0xD9, 0x04, 0x24, 0xD9, 0x44, 0x24,
    0x04, 0xDF, 0xF1, 0xDD, 0xD8, 0x76, 0x08, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xEB, 0x05, 0xF3,
    0x0F, 0x10, 0x04, 0x24, 0xD9, 0x42, 0x08, 0xF3, 0x0F, 0x11, 0x42, 0x04, 0xD9, 0x5C, 0x24, 0x04,
    0xD9, 0x47, 0x08, 0xD9, 0x1C, 0x24, 0xD9, 0x04, 0x24, 0xD9, 0x44, 0x24, 0x04, 0xDF, 0xF1, 0xDD,
    0xD8, 0x76, 0x0F, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xF3, 0x0F, 0x11, 0x42, 0x08, 0x83, 0xC4,
    0x08, 0xC3, 0xF3, 0x0F, 0x10, 0x04, 0x24, 0xF3, 0x0F, 0x11, 0x42, 0x08, 0x83, 0xC4, 0x08, 0xC3,
];
const B_C1A740: [u8; 187] = [
    0x83, 0xEC, 0x08, 0xD9, 0x01, 0xD9, 0x1C, 0x24, 0xD9, 0x02, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x04,
    0x24, 0xD9, 0x44, 0x24, 0x04, 0xDF, 0xF1, 0xDD, 0xD8, 0x76, 0x07, 0xF3, 0x0F, 0x10, 0x04, 0x24,
    0xEB, 0x06, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xD9, 0x41, 0x04, 0xF3, 0x0F, 0x11, 0x01, 0xD9,
    0x5C, 0x24, 0x04, 0xD9, 0x42, 0x04, 0xD9, 0x1C, 0x24, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x04, 0x24,
    0xDF, 0xF1, 0xDD, 0xD8, 0x76, 0x08, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xEB, 0x05, 0xF3, 0x0F,
    0x10, 0x04, 0x24, 0xD9, 0x41, 0x08, 0xF3, 0x0F, 0x11, 0x41, 0x04, 0xD9, 0x5C, 0x24, 0x04, 0xD9,
    0x42, 0x08, 0xD9, 0x1C, 0x24, 0xD9, 0x04, 0x24, 0xD9, 0x44, 0x24, 0x04, 0xDF, 0xF1, 0xDD, 0xD8,
    0x76, 0x08, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04, 0xEB, 0x05, 0xF3, 0x0F, 0x10, 0x04, 0x24, 0xD9,
    0x41, 0x0C, 0xF3, 0x0F, 0x11, 0x41, 0x08, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x42, 0x0C, 0xD9, 0x1C,
    0x24, 0xD9, 0x04, 0x24, 0xD9, 0x44, 0x24, 0x04, 0xDF, 0xF1, 0xDD, 0xD8, 0x76, 0x0F, 0xF3, 0x0F,
    0x10, 0x44, 0x24, 0x04, 0xF3, 0x0F, 0x11, 0x41, 0x0C, 0x83, 0xC4, 0x08, 0xC3, 0xF3, 0x0F, 0x10,
    0x04, 0x24, 0xF3, 0x0F, 0x11, 0x41, 0x0C, 0x83, 0xC4, 0x08, 0xC3,
];
const B_BF6180: [u8; 220] = [
    0x83, 0xFE, 0x07, 0x8B, 0x44, 0x24, 0x04, 0x0F, 0x87, 0xCE, 0x00, 0x00, 0x00, 0xFF, 0x24, 0xB5,
    0x5C, 0x62, 0xBF, 0x00, 0xD9, 0x01, 0xF3, 0x0F, 0x10, 0x4A, 0x08, 0xF3, 0x0F, 0x10, 0x41, 0x04,
    0xD9, 0x18, 0xF3, 0x0F, 0x11, 0x48, 0x08, 0xF3, 0x0F, 0x11, 0x40, 0x04, 0xC3, 0xD9, 0x01, 0xF3,
    0x0F, 0x10, 0x42, 0x04, 0xF3, 0x0F, 0x10, 0x4A, 0x08, 0xD9, 0x18, 0xF3, 0x0F, 0x11, 0x48, 0x08,
    0xF3, 0x0F, 0x11, 0x40, 0x04, 0xC3, 0xD9, 0x02, 0xF3, 0x0F, 0x10, 0x42, 0x04, 0xF3, 0x0F, 0x10,
    0x4A, 0x08, 0xD9, 0x18, 0xF3, 0x0F, 0x11, 0x48, 0x08, 0xF3, 0x0F, 0x11, 0x40, 0x04, 0xC3, 0xD9,
    0x02, 0xF3, 0x0F, 0x10, 0x4A, 0x08, 0xF3, 0x0F, 0x10, 0x41, 0x04, 0xD9, 0x18, 0xF3, 0x0F, 0x11,
    0x48, 0x08, 0xF3, 0x0F, 0x11, 0x40, 0x04, 0xC3, 0xD9, 0x01, 0xF3, 0x0F, 0x10, 0x49, 0x08, 0xF3,
    0x0F, 0x10, 0x41, 0x04, 0xD9, 0x18, 0xF3, 0x0F, 0x11, 0x48, 0x08, 0xF3, 0x0F, 0x11, 0x40, 0x04,
    0xC3, 0xD9, 0x01, 0xF3, 0x0F, 0x10, 0x42, 0x04, 0xF3, 0x0F, 0x10, 0x49, 0x08, 0xD9, 0x18, 0xF3,
    0x0F, 0x11, 0x48, 0x08, 0xF3, 0x0F, 0x11, 0x40, 0x04, 0xC3, 0xD9, 0x02, 0xF3, 0x0F, 0x10, 0x42,
    0x04, 0xF3, 0x0F, 0x10, 0x49, 0x08, 0xD9, 0x18, 0xF3, 0x0F, 0x11, 0x48, 0x08, 0xF3, 0x0F, 0x11,
    0x40, 0x04, 0xC3, 0xD9, 0x02, 0xF3, 0x0F, 0x10, 0x49, 0x08, 0xF3, 0x0F, 0x10, 0x41, 0x04, 0xD9,
    0x18, 0xF3, 0x0F, 0x11, 0x48, 0x08, 0xF3, 0x0F, 0x11, 0x40, 0x04, 0xC3,
];
const B_AB8250: [u8; 60] = [
    0xD9, 0x05, 0xEC, 0xF1, 0x23, 0x02, 0xD8, 0x44, 0x24, 0x04, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0xEE,
    0xD9, 0x44, 0x24, 0x04, 0xD8, 0xD1, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x0D, 0xDD, 0xD9, 0xD9,
    0xE8, 0xD8, 0xD1, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x09, 0xDD, 0xD8, 0xD9, 0x1D, 0xEC, 0xF1,
    0x23, 0x02, 0xC3, 0xDD, 0xD9, 0xD9, 0x1D, 0xEC, 0xF1, 0x23, 0x02, 0xC3,
];
const B_CEBCA0: [u8; 105] = [
    0x85, 0xC9, 0x7C, 0x64, 0xB8, 0x85, 0x91, 0x76, 0xAC, 0xF7, 0xE9, 0x03, 0xD1, 0xC1, 0xFA, 0x07,
    0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x69, 0xC0, 0xBE, 0x00, 0x00, 0x00, 0x2B, 0xC8, 0x69,
    0xC9, 0xE8, 0x05, 0x00, 0x00, 0x81, 0xC1, 0x40, 0xD2, 0x40, 0x03, 0x74, 0x3B, 0xD9, 0xEE, 0xD9,
    0x44, 0x24, 0x04, 0xD8, 0xD1, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x1C, 0xDD, 0xD9, 0xD9, 0xE8,
    0xD8, 0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x41, 0x75, 0x0F, 0xDD, 0xD8, 0xD9, 0x44, 0x24,
    0x04, 0xD9, 0x99, 0x44, 0x02, 0x00, 0x00, 0xC3, 0xDD, 0xD8, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44,
    0x24, 0x04, 0xD9, 0x99, 0x44, 0x02, 0x00, 0x00, 0xC3,
];
const B_AA8110: [u8; 121] = [
    0x51, 0x85, 0xC0, 0x74, 0x18, 0x8B, 0x88, 0xE4, 0x84, 0x00, 0x00, 0x83, 0xB9, 0x9C, 0x00, 0x00,
    0x00, 0x03, 0x0F, 0x94, 0xC1, 0x84, 0xC9, 0x74, 0x04, 0xD9, 0xEE, 0x59, 0xC3, 0x80, 0xB8, 0xD8,
    0x84, 0x00, 0x00, 0x01, 0xD9, 0xEE, 0x75, 0x4F, 0x85, 0xC0, 0xD9, 0x14, 0x24, 0x74, 0x43, 0x8B,
    0x90, 0xE4, 0x84, 0x00, 0x00, 0x8B, 0x8A, 0x9C, 0x00, 0x00, 0x00, 0x83, 0xF9, 0x05, 0x77, 0x32,
    0xFF, 0x24, 0x8D, 0x8C, 0x81, 0xAA, 0x00, 0x8B, 0x88, 0x3C, 0x05, 0x00, 0x00, 0xDD, 0xD8, 0xE8,
    0x2C, 0x62, 0x05, 0x00, 0xD9, 0x1C, 0x24, 0xD9, 0x04, 0x24, 0x59, 0xC3, 0x8B, 0x80, 0x50, 0x05,
    0x00, 0x00, 0xDD, 0xD8, 0xD9, 0x80, 0x90, 0x00, 0x00, 0x00, 0xD9, 0x1C, 0x24, 0xD9, 0x04, 0x24,
    0x59, 0xC3, 0xDD, 0xD8, 0xD9, 0x04, 0x24, 0x59, 0xC3,
];
const B_AE9DF0: [u8; 287] = [
    0x85, 0xC0, 0x53, 0x8A, 0x5C, 0x24, 0x10, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x57, 0x74, 0x28, 0x8B,
    0x78, 0x08, 0x85, 0xFF, 0x74, 0x21, 0x8B, 0x07, 0x68, 0x1C, 0x6F, 0xE4, 0x00, 0x50, 0xE8, 0x1D,
    0xF2, 0x1A, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x09, 0x8B, 0x7F, 0x04, 0x85, 0xFF, 0x75,
    0xE5, 0xEB, 0x04, 0x85, 0xFF, 0x75, 0x5C, 0x84, 0xDB, 0x74, 0x2A, 0xD9, 0x05, 0xE0, 0xDD, 0x12,
    0x03, 0x5F, 0xD9, 0x9D, 0xC8, 0x03, 0x00, 0x00, 0xB0, 0x01, 0xD9, 0x05, 0xE4, 0xDD, 0x12, 0x03,
    0xD9, 0x9D, 0xCC, 0x03, 0x00, 0x00, 0xD9, 0x05, 0x9C, 0xDE, 0x12, 0x03, 0xD9, 0x9D, 0xD0, 0x03,
    0x00, 0x00, 0x5D, 0x5B, 0xC3, 0x8B, 0x44, 0x24, 0x14, 0xD9, 0x80, 0xC8, 0x03, 0x00, 0x00, 0x5F,
    0xD9, 0x9D, 0xC8, 0x03, 0x00, 0x00, 0xD9, 0x80, 0xCC, 0x03, 0x00, 0x00, 0xD9, 0x9D, 0xCC, 0x03,
    0x00, 0x00, 0xD9, 0x80, 0xD0, 0x03, 0x00, 0x00, 0xB0, 0x01, 0xD9, 0x9D, 0xD0, 0x03, 0x00, 0x00,
    0x5D, 0x5B, 0xC3, 0x84, 0xDB, 0x56, 0x8D, 0xB5, 0xC8, 0x03, 0x00, 0x00, 0x74, 0x08, 0xD9, 0x05,
    0xE0, 0xDD, 0x12, 0x03, 0xEB, 0x0A, 0x8B, 0x4C, 0x24, 0x18, 0xD9, 0x81, 0xC8, 0x03, 0x00, 0x00,
    0x57, 0xD9, 0x1E, 0xB9, 0x24, 0x6F, 0xE4, 0x00, 0xE8, 0xB3, 0xB0, 0x08, 0x00, 0x83, 0xC4, 0x04,
    0x84, 0xDB, 0x8D, 0xB5, 0xCC, 0x03, 0x00, 0x00, 0x74, 0x08, 0xD9, 0x05, 0xE4, 0xDD, 0x12, 0x03,
    0xEB, 0x0A, 0x8B, 0x54, 0x24, 0x18, 0xD9, 0x82, 0xCC, 0x03, 0x00, 0x00, 0x57, 0xD9, 0x1E, 0xB9,
    0x38, 0x6F, 0xE4, 0x00, 0xE8, 0x87, 0xB0, 0x08, 0x00, 0x83, 0xC4, 0x04, 0x84, 0xDB, 0x8D, 0xB5,
    0xD0, 0x03, 0x00, 0x00, 0x74, 0x08, 0xD9, 0x05, 0x9C, 0xDE, 0x12, 0x03, 0xEB, 0x0A, 0x8B, 0x44,
    0x24, 0x18, 0xD9, 0x80, 0xD0, 0x03, 0x00, 0x00, 0x57, 0xD9, 0x1E, 0xB9, 0x4C, 0x6F, 0xE4, 0x00,
    0xE8, 0x5B, 0xB0, 0x08, 0x00, 0x83, 0xC4, 0x04, 0x5E, 0x5F, 0x5D, 0xB0, 0x01, 0x5B, 0xC3,
];
const B_BDE410: [u8; 182] = [
    0x83, 0xEC, 0x14, 0xD9, 0x46, 0x08, 0x51, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x0C, 0xD9,
    0x06, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x44, 0x24, 0x08, 0xDC, 0xC8, 0xD9, 0xC1, 0xDE, 0xCA, 0xDE,
    0xC1, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x44, 0x24, 0x10, 0xD9, 0x1C, 0x24, 0xE8, 0xDF, 0x05, 0x83,
    0xFF, 0xD9, 0x5C, 0x24, 0x10, 0x83, 0xC4, 0x04, 0xD9, 0x44, 0x24, 0x0C, 0xDD, 0x05, 0xA0, 0xBF,
    0xE5, 0x00, 0xD8, 0xE9, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x44, 0x24, 0x10, 0xDD, 0x05, 0xB8, 0xBF,
    0xE5, 0x00, 0xDB, 0xF1, 0x76, 0x2B, 0xD9, 0xC9, 0xD9, 0xE0, 0xD9, 0xC9, 0xDF, 0xF1, 0xDD, 0xD8,
    0x76, 0x23, 0xF3, 0x0F, 0x10, 0x05, 0x8C, 0x51, 0xDD, 0x00, 0xDD, 0xD8, 0xF3, 0x0F, 0x11, 0x06,
    0x0F, 0x57, 0xC0, 0xF3, 0x0F, 0x11, 0x46, 0x04, 0xF3, 0x0F, 0x11, 0x46, 0x08, 0x83, 0xC4, 0x14,
    0xC3, 0xDD, 0xD9, 0xDD, 0xD8, 0xD9, 0xE8, 0x0F, 0x57, 0xC0, 0xDE, 0xF1, 0xF3, 0x0F, 0x11, 0x46,
    0x04, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x0C, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x44, 0x24, 0x04, 0xD9,
    0x44, 0x24, 0x10, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9, 0xC9, 0xD9, 0x1E, 0xD8, 0x4C, 0x24, 0x08, 0xD9,
    0x5E, 0x08, 0x83, 0xC4, 0x14, 0xC3,
];
const B_BE5340: [u8; 107] = [
    0x83, 0xEC, 0x08, 0xD9, 0x44, 0x24, 0x0C, 0x51, 0xD9, 0x1C, 0x24, 0xE8, 0xD0, 0x64, 0x82, 0xFF,
    0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x44, 0x24, 0x10, 0xD9, 0x1C, 0x24, 0xE8, 0x70, 0x39, 0x84, 0xFF,
    0x0F, 0x57, 0xC0, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x44, 0x24, 0x08, 0xF3, 0x0F, 0x10, 0x0D, 0x8C,
    0x51, 0xDD, 0x00, 0xD9, 0x1E, 0xF3, 0x0F, 0x11, 0x46, 0x04, 0xD9, 0x44, 0x24, 0x10, 0xF3, 0x0F,
    0x11, 0x46, 0x0C, 0xD9, 0x56, 0x08, 0xF3, 0x0F, 0x11, 0x46, 0x14, 0xD9, 0xE0, 0xF3, 0x0F, 0x11,
    0x46, 0x1C, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x08, 0xD9, 0x5E, 0x18, 0xF3, 0x0F, 0x11, 0x4E, 0x10,
    0xF3, 0x0F, 0x11, 0x46, 0x20, 0x83, 0xC4, 0x0C, 0xC2, 0x04, 0x00,
];
const B_BF8E40: [u8; 287] = [
    0x83, 0xEC, 0x14, 0x56, 0x8B, 0xF0, 0xE8, 0xA5, 0xF4, 0xFF, 0xFF, 0x8B, 0x46, 0x04, 0x80, 0x38,
    0x2D, 0xC6, 0x44, 0x24, 0x07, 0x00, 0x75, 0x0B, 0x83, 0xC0, 0x01, 0xC6, 0x44, 0x24, 0x07, 0x01,
    0x89, 0x46, 0x04, 0x8B, 0x4E, 0x04, 0x80, 0x39, 0x2E, 0x0F, 0x85, 0xA2, 0x00, 0x00, 0x00, 0x33,
    0xD2, 0x89, 0x54, 0x24, 0x08, 0x0F, 0x57, 0xC0, 0x8D, 0x41, 0x01, 0x89, 0x46, 0x04, 0x80, 0x38,
    0x30, 0xF3, 0x0F, 0x11, 0x44, 0x24, 0x0C, 0xF3, 0x0F, 0x10, 0x05, 0x88, 0x1C, 0xDD, 0x00, 0xF3,
    0x0F, 0x11, 0x44, 0x24, 0x10, 0x7C, 0x44, 0xDD, 0x05, 0xE8, 0x50, 0xDD, 0x00, 0x8A, 0x08, 0x80,
    0xF9, 0x39, 0x7F, 0x35, 0x0F, 0xBE, 0xC9, 0x83, 0xE9, 0x30, 0x89, 0x4C, 0x24, 0x14, 0x83, 0xC0,
    0x01, 0x8B, 0xC8, 0xDB, 0x44, 0x24, 0x14, 0x89, 0x46, 0x04, 0x80, 0x39, 0x30, 0xD9, 0x44, 0x24,
    0x10, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9, 0x44, 0x24, 0x0C, 0xDE, 0xC2, 0xD9, 0xC9, 0xD9, 0x5C, 0x24,
    0x0C, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x10, 0x7D, 0xC4, 0xDD, 0xD8, 0x80, 0x7C, 0x24, 0x07, 0x00,
    0x74, 0x1A, 0xF3, 0x0F, 0x10, 0x05, 0xB0, 0xBF, 0xE5, 0x00, 0xF3, 0x0F, 0x5C, 0x44, 0x24, 0x0C,
    0xF7, 0xDA, 0x89, 0x54, 0x24, 0x08, 0xF3, 0x0F, 0x11, 0x44, 0x24, 0x0C, 0xDB, 0x44, 0x24, 0x08,
    0x5E, 0xD8, 0x44, 0x24, 0x08, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x44, 0x24, 0x10, 0x83, 0xC4, 0x14,
    0xC3, 0x53, 0x8B, 0xC6, 0x32, 0xDB, 0xE8, 0xD5, 0xF3, 0xFF, 0xFF, 0x8B, 0x46, 0x04, 0x80, 0x38,
    0x2D, 0x75, 0x08, 0x83, 0xC0, 0x01, 0xB3, 0x01, 0x89, 0x46, 0x04, 0xE8, 0x40, 0xFE, 0xFF, 0xFF,
    0x84, 0xDB, 0x5B, 0x74, 0x02, 0xF7, 0xD8, 0x8B, 0x4E, 0x04, 0x80, 0x39, 0x2E, 0x8B, 0xD0, 0x89,
    0x54, 0x24, 0x08, 0x0F, 0x84, 0x2C, 0xFF, 0xFF, 0xFF, 0x80, 0x7C, 0x24, 0x07, 0x00, 0x74, 0x06,
    0xF7, 0xD8, 0x89, 0x44, 0x24, 0x08, 0xDB, 0x44, 0x24, 0x08, 0x5E, 0x83, 0xC4, 0x14, 0xC3,
];
static CNT: [AtomicU32; 32] = [const { AtomicU32::new(0) }; 32];
const COUNT: usize = 32;

static PORTS: [Port; 32] = [
    Port { name: "vehicle_seat_occupant_by_slot_ecx_edx", addr: 0x00AA7460, body: &B_AA7460, thunk: t_aa7460 },
    Port { name: "vehicle_info_field_3c_by_handle_ecx", addr: 0x00AAE4F0, body: &B_AAE4F0, thunk: t_aae4f0 },
    Port { name: "vehicle_deadline_8ffc_set_now_plus_300_ecx", addr: 0x00AB4AF0, body: &B_AB4AF0, thunk: t_ab4af0 },
    Port { name: "vehicle_flag_953a_bit1_by_handle_ecx", addr: 0x00AB7200, body: &B_AB7200, thunk: t_ab7200 },
    Port { name: "vehicle_class_data_ptr_edx", addr: 0x00B03EB0, body: &B_B03EB0, thunk: t_b03eb0 },
    Port { name: "vehicle_interaction_rider_kind1_sub5_eax", addr: 0x00B07BA0, body: &B_B07BA0, thunk: t_b07ba0 },
    Port { name: "human_vehicle_interaction_rider_busy_ecx", addr: 0x00B0B370, body: &B_B0B370, thunk: t_b0b370 },
    Port { name: "game_time_word_elapsed_ticks", addr: 0x00BDD520, body: &B_BDD520, thunk: t_bdd520 },
    Port { name: "time_stamp_set_delta_b4_wrapped_ecx_eax", addr: 0x00BDD5F0, body: &B_BDD5F0, thunk: t_bdd5f0 },
    Port { name: "byte_buffer_write_u16_be_eax_ecx", addr: 0x00C239A0, body: &B_C239A0, thunk: t_c239a0 },
    Port { name: "guid_compare_16_eax_ecx", addr: 0x00C14AB0, body: &B_C14AB0, thunk: t_c14ab0 },
    Port { name: "util_wcscpy_safe_eax_ecx_stack", addr: 0x00B81CC0, body: &B_B81CC0, thunk: t_b81cc0 },
    Port { name: "util_wstrlen_bounded_256_edx_esi", addr: 0x00B81D50, body: &B_B81D50, thunk: t_b81d50 },
    Port { name: "util_wstricmp_eax_ecx", addr: 0x00BF2D10, body: &B_BF2D10, thunk: t_bf2d10 },
    Port { name: "vehicle_has_occupant_1178_or_player_edx", addr: 0x00AB6E20, body: &B_AB6E20, thunk: t_ab6e20 },
    Port { name: "crc32_lower_ucs2_ecx", addr: 0x00BDCB90, body: &B_BDCB90, thunk: t_bdcb90 },
    Port { name: "text_stream_skip_space_and_comments_eax", addr: 0x00BF82F0, body: &B_BF82F0, thunk: t_bf82f0 },
    Port { name: "text_stream_read_delimited_ecx", addr: 0x00BF9080, body: &B_BF9080, thunk: t_bf9080 },
    Port { name: "console_char_class_table_init", addr: 0x00BE12F0, body: &B_BE12F0, thunk: t_be12f0 },
    Port { name: "net_stream_write_vec3_esi_edi", addr: 0x00BFEF40, body: &B_BFEF40, thunk: t_bfef40 },
    Port { name: "rng_mt19937_refill_eax", addr: 0x00BDCC70, body: &B_BDCC70, thunk: t_bdcc70 },
    Port { name: "aabb_extend_by_point_ecx_edx", addr: 0x00BF50A0, body: &B_BF50A0, thunk: t_bf50a0 },
    Port { name: "aabb_extend_by_point_ecx_esi", addr: 0x00BF53F0, body: &B_BF53F0, thunk: t_bf53f0 },
    Port { name: "vec4_min_in_place_ecx_edx", addr: 0x00C1A740, body: &B_C1A740, thunk: t_c1a740 },
    Port { name: "aabb_corner_select_esi_ecx_edx", addr: 0x00BF6180, body: &B_BF6180, thunk: t_bf6180 },
    Port { name: "unlockable_progress_223f1ec_add_clamped_stack", addr: 0x00AB8250, body: &B_AB8250, thunk: t_ab8250 },
    Port { name: "rig_blend_weight_244_set_clamped_ecx_stack", addr: 0x00CEBCA0, body: &B_CEBCA0, thunk: t_cebca0 },
    Port { name: "vehicle_effective_speed_by_class_eax", addr: 0x00AA8110, body: &B_AA8110, thunk: t_aa8110 },
    Port { name: "vehicle_info_parse_braking", addr: 0x00AE9DF0, body: &B_AE9DF0, thunk: t_ae9df0 },
    Port { name: "vec3_normalize_xz_in_place_esi", addr: 0x00BDE410, body: &B_BDE410, thunk: t_bde410 },
    Port { name: "mat33_rotation_y_esi_stack", addr: 0x00BE5340, body: &B_BE5340, thunk: t_be5340 },
    Port { name: "text_stream_read_float_esi", addr: 0x00BF8E40, body: &B_BF8E40, thunk: t_bf8e40 },
];

/// Install this module's replacements (called from hooks::install_all).
pub fn install() {
    let mut ok = 0;
    for p in PORTS.iter() {
        if replace_pinned(p.name, p.addr, p.body, p.thunk as usize) {
            ok += 1;
        }
    }
    log(&format!("port_r6: replaced {ok}/{COUNT} with Rust"));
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
    format!("port_r6: {}", parts.join(", "))
}
