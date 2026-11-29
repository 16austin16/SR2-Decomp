//! Round 13 port module t6: small AI order handlers, class methods and game helpers, each pinned to its whole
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




// 0x740070 ui_overlay_flags_all_clear
unsafe fn i_740070(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let set = rb(0x0252_7F27) != 0 || rb(0x0252_7F48) != 0 || rb(0x0252_7F7E) != 0 || rb(0x0252_7F7F) != 0;
        r.eax = lo(r.eax, if set { 0 } else { 1 });
    }
}
port!(IDX_740070, t_740070, e_740070, i_740070, "ret");

// 0x960de0 team_name_from_index_eax
unsafe fn i_960de0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        if r.eax == 0xFFFF_FFFF {
            r.eax = 0x00DD_8308;
        } else {
            r.eax = rd(r.eax.wrapping_mul(4).wrapping_add(0x00DD_0BD0) as usize);
        }
    }
}
port!(IDX_960DE0, t_960de0, e_960de0, i_960de0, "ret");

#[inline(always)]
fn idiv_s(num: u32, d: u32) -> (u32, u32) {
    let n = num as i32 as i64;
    let d = d as i32 as i64;
    ((n / d) as u32, (n % d) as u32)
}

// 0x7c7d70 ci_browser_row_prev_esi
unsafe fn i_7c7d70(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let p = rd(o(r.esi, 0x10));
        r.eax = p;
        if (rd(o(p, 0x2C)) as i32) <= 1 {
            r.eax = lo(p, 0);
            return;
        }
        let c = rd(o(p, 0x2C));
        let cur = rd(o(r.esi, 0x18));
        let (q, rem) = idiv_s(cur.wrapping_add(c).wrapping_sub(1), c);
        r.ecx = c;
        r.eax = lo(q, 1);
        wd(o(r.esi, 0x18), rem);
        r.edx = rem;
    }
}
port!(IDX_7C7D70, t_7c7d70, e_7c7d70, i_7c7d70, "ret");

// 0x7c7d90 ci_browser_wear_item_by_name
unsafe fn i_7c7d90(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let p = rd(o(r.ecx, 0x10));
        let n = rd(o(p, 0x2C));
        if (n as i32) <= 1 {
            r.eax = lo(p, 0);
            return;
        }
        let cur = rd(o(r.ecx, 0x18));
        let (q, rem) = idiv_s(cur.wrapping_add(1), n);
        r.eax = lo(q, 1);
        wd(o(r.ecx, 0x18), rem);
        r.edx = rem;
    }
}
port!(IDX_7C7D90, t_7c7d90, e_7c7d90, i_7c7d90, "ret");

// 0x6976a0 game_state_table_144e760_value_eax
unsafe fn i_6976a0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let e = rd(0x00E9_6B7C);
        if (e as i32) > -1 {
            r.eax = rd(e.wrapping_mul(4).wrapping_add(0x0144_E760) as usize);
        } else {
            r.eax = 0;
        }
    }
}
port!(IDX_6976A0, t_6976a0, e_6976a0, i_6976a0, "ret");

// 0xbdd6a0 timestamp_expired: EAX = pointer to the stamp
unsafe fn i_bdd6a0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let v = rd(r.eax as usize);
        if (v as i32) < 0 {
            r.eax = lo(v, 0);
            return;
        }
        let now = rd(0x00E8_43B4);
        r.ecx = now;
        if (v as i32) > (now as i32) {
            let d = v.wrapping_sub(now);
            r.eax = lo(d, ((d as i32) >= 0x35A4_E900) as u32);
        } else {
            let d = now.wrapping_sub(v);
            r.ecx = d;
            r.eax = lo(v, ((d as i32) < 0x35A4_E900) as u32);
        }
    }
}
port!(IDX_BDD6A0, t_bdd6a0, e_bdd6a0, i_bdd6a0, "ret");

// 0x6e6310 smesh_cache_find: EDX = key
unsafe fn i_6e6310(r: &mut Pushad, _a: *const u32) {
    unsafe {
        for (k, head_addr) in [0x0151_259Cusize, 0x0147_A514].into_iter().enumerate() {
            let head = rd(head_addr);
            r.ecx = head;
            let mut n = head;
            if n != 0 {
                loop {
                    if r.edx == rd(o(n, 0x110)) {
                        r.eax = n;
                        return;
                    }
                    n = rd(n as usize);
                    if n == head || n == 0 {
                        break;
                    }
                }
            }
            r.eax = n;
            if k == 1 {
                r.eax = 0;
            }
        }
    }
}
port!(IDX_6E6310, t_6e6310, e_6e6310, i_6e6310, "ret");

// 0x4f18c0 copy_0x60_byte_records_eax_edx_stack: EAX = dest, EDX = source, [esp+4] = source end
unsafe fn i_4f18c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let end = arg(a, 0);
        if r.edx == end {
            return;
        }
        let (mut dst, mut src) = (r.eax, r.edx);
        loop {
            if dst != 0 {
                r.ecx = 0;
                for i in 0..0x18u32 {
                    wd(o(dst, i * 4), rd(o(src, i * 4)));
                }
            }
            src = src.wrapping_add(0x60);
            dst = dst.wrapping_add(0x60);
            if src == end {
                break;
            }
        }
        r.eax = dst;
        r.edx = src;
    }
}
port!(IDX_4F18C0, t_4f18c0, e_4f18c0, i_4f18c0, "ret");

// 0x500860 input_actions_48_46_taken_in_state2
unsafe fn i_500860(r: &mut Pushad, a: *const u32) {
    unsafe {
        let st = rd(0x00E9_6B7C);
        let mut s = St::of(r);
        let below = bw(a, &[]);
        if (st as i32) > -1 && rd(st.wrapping_mul(4).wrapping_add(0x0144_E760) as usize) == 2 {
            s.eax = 0x48;
            cv(&mut s, 0x004F_FAF0, &[], &below);
            if (s.eax & 0xFF) == 0 {
                s.eax = 0x46;
                cv(&mut s, 0x004F_FAF0, &[], &below);
                if (s.eax & 0xFF) == 0 {
                    s.eax = 0;
                    out_acd(&s, r);
                    return;
                }
            }
            s.eax = 1;
            out_acd(&s, r);
            return;
        }
        s.eax = 0x48;
        s.call(0x004F_FAF0, &tail4(a));
        out_acd(&s, r);
    }
}
port!(IDX_500860, t_500860, e_500860, i_500860, "ret");

// 0x79abe0 hud_slots_29e46f0_update_all
unsafe fn i_79abe0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[r.esi]);
        for f in [0x0079_9990usize, 0x0079_A000] {
            let mut p = 0x029E_46F0u32;
            loop {
                s.esi = p;
                cv(&mut s, f, &[p], &below);
                p = p.wrapping_add(0x120);
                if (p as i32) >= 0x029E_4DB0 {
                    break;
                }
            }
        }
        s.out(r);
    }
}
port!(IDX_79ABE0, t_79abe0, e_79abe0, i_79abe0, "ret");

// 0x4d0c70 float_array_find_index_edi: EAX = {data*, _, count}, EDI = pointer to the float to find
unsafe fn i_4d0c70(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let count = rd(o(r.eax, 8));
        r.edx = count;
        r.ecx = 0;
        if (count as i32) > 0 {
            let mut p = rd(r.eax as usize);
            let mut i = 0u32;
            loop {
                let x = f32::from_bits(rd(p as usize));
                let y = f32::from_bits(rd(r.edi as usize));
                if x == y {
                    r.eax = i;
                    r.ecx = i;
                    return;
                }
                i = i.wrapping_add(1);
                p = p.wrapping_add(4);
                r.ecx = i;
                if (i as i32) >= (count as i32) {
                    break;
                }
            }
        }
        r.eax = 0xFFFF_FFFF;
    }
}
port!(IDX_4D0C70, t_4d0c70, e_4d0c70, i_4d0c70, "ret");

// 0xa814d0 chunk_extras_nodes_before_read_began_cb: [esp+4] = chunk request
unsafe fn i_a814d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebx = arg(a, 0);
        let mut s = St::of(r);
        let eax = rd(0x02FA_4018);
        let edx = rd(o(eax, 0x34));
        s.eax = eax;
        s.edx = edx;
        let edi = rd(o(ebx, 0x14)).wrapping_add(0x488);
        s.ebx = ebx;
        s.edi = edi;
        s.ecx = 0x02FA_4018;
        let below = bw(a, &[r.edi, r.esi, r.ebx]);
        let (w, n) = mkw(&[0], &below);
        s.calli(edx, &w[..n]);
        let e = rd(0x02FA_405C);
        let esi = rd(0x02FA_4054).wrapping_sub(e);
        s.eax = e;
        s.esi = esi;
        s.ecx = 0x02FA_4018;
        cv(&mut s, 0x00BF_CA60, &[esi, 0], &below);
        wd(o(edi, 0x218), s.eax);
        if s.eax != 0 {
            wd(o(edi, 0x224), esi);
            wd(o(ebx, 8), s.eax);
            wd(o(ebx, 0xC), esi);
        }
        s.eax = lo(s.eax, 1);
        out_acd(&s, r);
    }
}
port!(IDX_A814D0, t_a814d0, e_a814d0, i_a814d0, "ret");

/// 0xa7da30 / 0xa7db30: walks the list at `[batch + off]`, hands each node's request to 0xa73650 and moves the node
/// onto the free list at 0x252a020.
unsafe fn batch_free(r: &mut Pushad, a: *const u32, off: u32) {
    unsafe {
        let obj = arg(a, 0);
        let a1 = arg(a, 1);
        let mut esi = rd(o(obj, off));
        if esi == 0 {
            return;
        }
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx, r.ecx]);
        while esi != 0 {
            let e4 = rd(o(esi, 4));
            let d14 = rd(o(esi, 0x14));
            s.edx = d14;
            let head = rd(o(obj, off));
            let edi = if e4 != head { e4 } else { 0 };
            let item = rd(o(esi, 0x10));
            if item == 0 {
                let p = rd(0x0252_9E24);
                let e = rd(p as usize);
                wd(0x0252_9E28, e);
            }
            let ebx_v = rd(item as usize);
            if d14 != ebx_v {
                let p = rd(0x0252_9E24);
                let e = rd(p as usize);
                wd(0x0252_9E28, e);
            }
            let i3c = rd(o(item, 0x3C));
            s.eax = a1;
            s.ecx = i3c;
            s.ebx = ebx_v;
            s.ebp = 0;
            s.esi = esi;
            s.edi = edi;
            cv(&mut s, 0x00A7_3650, &[i3c, item, d14, a1], &below);
            s.ecx = obj;
            s.ebx = 0;
            let mut skip_unlink = false;
            if rd(o(obj, off)) == esi {
                let e2 = rd(o(esi, 4));
                s.eax = e2;
                if e2 == esi {
                    wd(o(esi, 4), 0);
                    wd(esi as usize, 0);
                    wd(o(obj, off), 0);
                    skip_unlink = true;
                } else {
                    wd(o(obj, off), e2);
                }
            }
            if !skip_unlink {
                let p = rd(esi as usize);
                s.eax = p;
                if p != 0 {
                    let e = rd(o(esi, 4));
                    s.edx = e;
                    wd(o(p, 4), e);
                }
                let q = rd(o(esi, 4));
                s.eax = q;
                if q != 0 {
                    let e = rd(esi as usize);
                    s.edx = e;
                    wd(q as usize, e);
                }
                wd(o(esi, 4), 0);
                wd(esi as usize, 0);
            }
            let h = rd(0x0252_A020);
            s.eax = h;
            wd(o(esi, 0x10), 0);
            wd(o(esi, 0x14), 0);
            if h == 0 {
                let c = rd(0x0252_A024).wrapping_add(1);
                wd(0x0252_A024, c);
                wd(o(esi, 4), esi);
                wd(esi as usize, esi);
                wd(0x0252_A020, esi);
            } else {
                let e = rd(h as usize);
                s.edx = e;
                let c = rd(0x0252_A024).wrapping_add(1);
                wd(0x0252_A024, c);
                wd(esi as usize, e);
                wd(o(esi, 4), h);
                let e2 = rd(h as usize);
                s.edx = e2;
                wd(o(e2, 4), esi);
                wd(h as usize, esi);
            }
            esi = edi;
        }
        r.eax = s.eax;
        r.edx = s.edx;
    }
}

// 0xa7da30 streamman_batch_free_pending: [esp+4] = batch, [esp+8] = argument for 0xa73650
unsafe fn i_a7da30(r: &mut Pushad, a: *const u32) {
    unsafe { batch_free(r, a, 0xC) }
}
port!(IDX_A7DA30, t_a7da30, e_a7da30, i_a7da30, "ret");

// 0xa7db30 streamman_batch_free_finished
unsafe fn i_a7db30(r: &mut Pushad, a: *const u32) {
    unsafe { batch_free(r, a, 0x10) }
}
port!(IDX_A7DB30, t_a7db30, e_a7db30, i_a7db30, "ret");

// 0xa7d400 streamman_init
unsafe fn i_a7d400(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[]);
        cv(&mut s, 0x00A8_8A40, &[], &below);
        let eax = rd(0x0277_1278);
        let edx = rd(o(eax, 0x1C));
        wd(0x02F9_B890, 0xA);
        wd(0x02F9_B8A0, 0x00A7_CF30);
        s.eax = eax;
        s.edx = edx;
        s.ecx = 0x0277_1278;
        let (w, n) = mkw(&[0x78, 0], &below);
        s.calli(edx, &w[..n]);
        wd(0x02F9_B894, s.eax);
        s.ecx = 0x02F9_B88C;
        cv(&mut s, 0x00A7_2E20, &[], &below);
        wd(0x0252_9FF0, 0);
        out_acd(&s, r);
    }
}
port!(IDX_A7D400, t_a7d400, e_a7d400, i_a7d400, "ret");


// 0x78c8e0 hud_timer_list_add_edx: EDX = timer record
unsafe fn i_78c8e0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let count = rd(0x0252_8490);
        r.ecx = count;
        let mut i = 0u32;
        if count != 0 {
            loop {
                if rd(0x01F8_AC8Cusize.wrapping_add(i as usize * 4)) == r.edx {
                    r.eax = i;
                    return;
                }
                i = i.wrapping_add(1);
                if i >= count {
                    break;
                }
            }
        }
        r.eax = i;
        if rd(o(r.edx, 0x14)) == 0 {
            let v = rd(0x0252_8494).wrapping_add(1);
            wd(0x0252_8494, v);
        }
        if rd(0x029E_3EF0) != 1 {
            wd(0x029E_3EF0, 4);
        }
        wd(0x01F8_AC8Cusize.wrapping_add((count as usize).wrapping_mul(4)), r.edx);
        let c = count.wrapping_add(1);
        r.ecx = c;
        wd(0x0252_8490, c);
    }
}
port!(IDX_78C8E0, t_78c8e0, e_78c8e0, i_78c8e0, "ret");

// 0x79d620 hud_msg_slot_find_value_20
unsafe fn i_79d620(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[r.ecx]);
        cv(&mut s, 0x0079_CD40, &[], &below);
        if s.eax != 0 {
            s.eax = rd(o(s.eax, 0x20));
        }
        r.eax = s.eax;
        r.edx = s.edx;
    }
}
port!(IDX_79D620, t_79d620, e_79d620, i_79d620, "ret");

// 0x7ec280 interface_screen_state_set_guarded_stack: [esp+4] = new state
unsafe fn i_7ec280(r: &mut Pushad, a: *const u32) {
    unsafe {
        if rb(0x0252_8ADF) == 1 {
            return;
        }
        let cur = rd(0x00E8_CF7C);
        r.eax = cur;
        if cur == 0xD || cur == 0xB {
            return;
        }
        let v = arg(a, 0);
        r.eax = v;
        wd(0x00E8_CF7C, v);
    }
}
port!(IDX_7EC280, t_7ec280, e_7ec280, i_7ec280, "ret");

// 0x830990 coop_wait_text_request: EAX = flags, CL = byte, [esp+4], [esp+8] = values
unsafe fn i_830990(r: &mut Pushad, a: *const u32) {
    unsafe {
        if rb(0x00EB_2231) != 0 {
            return;
        }
        let z = rb(0x0252_7B9F) == 0;
        let edx = arg(a, 0);
        r.edx = edx;
        wb(0x00EB_2230, 1);
        wb(0x00EB_22D0, r.ecx as u8);
        wb(0x00EB_22D1, 0xFF);
        wd(0x00EB_22D4, edx);
        wd(0x00EB_22D8, 2);
        wd(0x00EB_22C8, r.eax);
        if !z {
            r.eax &= 0xFFFF_EBFF;
            wd(0x00EB_22C8, r.eax);
        }
        r.eax = arg(a, 1);
        wd(0x00EB_22CC, r.eax);
    }
}
port!(IDX_830990, t_830990, e_830990, i_830990, "ret");

// 0x919f70 streamman_chunk_index_containing_addr_edi: EDI = address; AX = chunk index or 0xFFFF
unsafe fn i_919f70(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let n = rd(0x00F6_FBD4);
        let mut i = 0u32;
        if (n as i32) > 0 {
            loop {
                let eax = rd(0x00F7_0B98usize.wrapping_add(i as usize * 4));
                let edx = rd(o(eax, 0x118));
                r.eax = eax;
                r.edx = edx;
                if r.edi >= edx {
                    let c = rd(o(eax, 0x114));
                    let ecx = edx.wrapping_add(c.wrapping_mul(7).wrapping_mul(4));
                    r.ecx = ecx;
                    if r.edi < ecx {
                        let w = rw(o(eax, 8));
                        r.eax = eax;
                        std::ptr::write_volatile(&mut r.eax as *mut u32 as *mut u16, w);
                        return;
                    }
                }
                i = i.wrapping_add(1);
                if (i as i32) >= (n as i32) {
                    break;
                }
            }
        }
        std::ptr::write_volatile(&mut r.eax as *mut u32 as *mut u16, 0xFFFF);
    }
}
port!(IDX_919F70, t_919f70, e_919f70, i_919f70, "ret");

// 0x9f7af0 streamman_chunk_entry_find_by_name_edi_stack: EDI = chunk, [esp+4] = name
unsafe fn i_9f7af0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = arg(a, 0);
        let mut s = St::of(r);
        let cnt = rd(o(r.edi, 0x114));
        if (cnt as i32) > 0 {
            let mut ebp = 0u32;
            let mut off = 0u32;
            loop {
                let base = rd(o(r.edi, 0x118));
                let esi = base.wrapping_add(off);
                let w = rd(o(base, 0).wrapping_add(off as usize));
                s.ebp = ebp;
                s.ebx = off;
                s.esi = esi;
                s.eax = w;
                s.ecx = name;
                let below = bw(a, &[r.esi, r.ebp, r.ebx]);
                cv(&mut s, 0x00C9_9030, &[name, w], &below);
                if s.eax == 0 {
                    s.eax = esi;
                    out_acd(&s, r);
                    return;
                }
                ebp = ebp.wrapping_add(1);
                off = off.wrapping_add(0x1C);
                if (ebp as i32) >= (rd(o(r.edi, 0x114)) as i32) {
                    break;
                }
            }
        }
        s.eax = 0;
        out_acd(&s, r);
    }
}
port!(IDX_9F7AF0, t_9f7af0, e_9f7af0, i_9f7af0, "ret");

// 0x7ed8c0 wstr_map_chars_inplace_eax: EAX = wide string, each char mapped through 0x7ed840
unsafe fn i_7ed8c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let mut p = r.eax;
        if rw(p as usize) == 0 {
            return;
        }
        let below = bw(a, &[r.esi]);
        loop {
            let w = rw(p as usize) as u32;
            s.esi = p;
            s.eax = w;
            cv(&mut s, 0x007E_D840, &[w], &below);
            std::ptr::write_volatile(p as usize as *mut u16, s.eax as u16);
            p = p.wrapping_add(2);
            if rw(p as usize) == 0 {
                break;
            }
        }
        out_acd(&s, r);
    }
}
port!(IDX_7ED8C0, t_7ed8c0, e_7ed8c0, i_7ed8c0, "ret");

unsafe fn ref_list_add(r: &mut Pushad, a: *const u32, kind: u32, from: u32) {
    unsafe {
        if r.esi == 0 || r.edi == 0 {
            r.eax = lo(r.eax, 0);
            return;
        }
        let mut s = St::of(r);
        let below = bw(a, &[]);
        cv(&mut s, 0x00A9_3B40, &[], &below);
        let n = s.eax;
        if n == 0 {
            s.eax = lo(n, 0);
            out_acd(&s, r);
            return;
        }
        wd(o(n, 8), kind);
        let c = rd(o(r.edi, from));
        s.ecx = c;
        wd(o(n, 0xC), c);
        let head = rd(o(r.esi, 8));
        s.ecx = head;
        if head == 0 {
            wd(n as usize, n);
            wd(o(n, 4), n);
            wd(o(r.esi, 8), n);
            s.eax = lo(n, 1);
            out_acd(&s, r);
            return;
        }
        let e = rd(o(head, 4));
        s.edx = e;
        wd(o(n, 4), e);
        let h2 = rd(o(r.esi, 8));
        s.ecx = h2;
        wd(n as usize, h2);
        let h3 = rd(o(r.esi, 8));
        s.edx = h3;
        let t = rd(o(h3, 4));
        s.ecx = t;
        wd(t as usize, n);
        let h4 = rd(o(r.esi, 8));
        s.edx = h4;
        wd(o(h4, 4), n);
        s.eax = lo(n, 1);
        out_acd(&s, r);
    }
}

// 0xa942b0 ref_list_add_type0_handle_esi_edi
unsafe fn i_a942b0(r: &mut Pushad, a: *const u32) {
    unsafe { ref_list_add(r, a, 0, 0x44) }
}
port!(IDX_A942B0, t_a942b0, e_a942b0, i_a942b0, "ret");

// 0xa94350 ref_list_add_type4_field_c_esi_edi
unsafe fn i_a94350(r: &mut Pushad, a: *const u32) {
    unsafe { ref_list_add(r, a, 4, 0xC) }
}
port!(IDX_A94350, t_a94350, e_a94350, i_a94350, "ret");

// 0xa798c0 resource_registry_register: three stack arguments handed on to 0xa77540
unsafe fn i_a798c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (a0, a1, a2) = (arg(a, 0), arg(a, 1), arg(a, 2));
        let mut s = St::of(r);
        s.edx = a2;
        s.eax = a1;
        s.ecx = a0;
        let below = bw(a, &[r.ecx, r.eax]);
        cv(&mut s, 0x00A7_7540, &[a0, a1, a2], &below);
        out_acd(&s, r);
    }
}
port!(IDX_A798C0, t_a798c0, e_a798c0, i_a798c0, "ret");

// 0xb874e0 ui_bitmap_sheets_resolve_material_ids
unsafe fn i_b874e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let n = rd(0x0252_A1A0);
        if n == 0 {
            return;
        }
        let mut s = St::of(r);
        let mut edi = 0x022E_B9B4u32;
        let mut i = 0u32;
        loop {
            let esi = rd(o(edi, 0).wrapping_sub(4));
            s.esi = esi;
            s.edi = edi;
            s.ebx = i;
            let below = bw(a, &[r.edi, r.esi, r.ebx]);
            cv(&mut s, 0x00C0_7160, &[0x00EC_5CC8, esi], &below);
            let mut eax = s.eax & 0xFFFF;
            if eax == 0xFFFF {
                s.eax = eax;
                cv(&mut s, 0x00C0_7160, &[0x00EC_5D38, esi], &below);
                eax = s.eax & 0xFFFF;
            }
            let mut v = eax as u16 as i16 as i32 as u32;
            if v == 0xFFFF_FFFF {
                v = rd(0x00E8_314C);
            }
            s.eax = v;
            wd(edi as usize, v);
            i = i.wrapping_add(1);
            edi = edi.wrapping_add(0xC);
            if i >= rd(0x0252_A1A0) {
                break;
            }
        }
        out_acd(&s, r);
    }
}
port!(IDX_B874E0, t_b874e0, e_b874e0, i_b874e0, "ret");

// 0xb8b7e0 vint_document_find_entry_by_name_stdcall: [esp+4] = document, [esp+8] = name, [esp+0xc] = index pointer
unsafe fn i_b8b7e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let doc = arg(a, 0);
        let name = arg(a, 1);
        let idxp = arg(a, 2);
        let mut s = St::of(r);
        let mut esi = 0u32;
        if idxp != 0 {
            let v = rd(idxp as usize);
            s.eax = v;
            if (v as i32) < 0x10 && (v as i32) >= 0 {
                esi = v;
            }
        }
        let mut found = false;
        if (esi as i32) < (rd(o(doc, 0x450)) as i32) {
            let mut edi = (esi << 6).wrapping_add(doc).wrapping_add(0x50);
            loop {
                s.eax = name;
                if name == 0 {
                    found = true;
                    break;
                }
                s.esi = esi;
                s.edi = edi;
                s.ebx = doc;
                s.ebp = idxp;
                let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
                cv(&mut s, 0x00C9_9030, &[name, edi], &below);
                if s.eax == 0 {
                    found = true;
                    break;
                }
                esi = esi.wrapping_add(1);
                edi = edi.wrapping_add(0x40);
                if (esi as i32) >= (rd(o(doc, 0x450)) as i32) {
                    break;
                }
            }
        }
        if !found {
            s.eax = 0;
            out_acd(&s, r);
            return;
        }
        if idxp != 0 {
            wd(idxp as usize, esi);
        }
        s.eax = (esi << 6).wrapping_add(doc).wrapping_add(0x70);
        out_acd(&s, r);
    }
}
port!(IDX_B8B7E0, t_b8b7e0, e_b8b7e0, i_b8b7e0, "ret 0xC");

// 0xbdd130 time_stamp_add_wrapped_esi: ESI = stamp, [esp+4] = delta (ret 4)
unsafe fn i_bdd130(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut eax = rd(r.esi as usize);
        let edx = rd(0x00E8_43AC);
        r.edx = edx;
        if (eax as i32) < 0 {
            eax = 0x6B49_D200;
        } else if (eax as i32) > (edx as i32) {
            eax = eax.wrapping_sub(edx);
            if (eax as i32) > 0x35A4_E900 {
                eax = eax.wrapping_add(0x94B6_2E00);
            }
        } else {
            let mut ecx = edx.wrapping_sub(eax);
            if (ecx as i32) > 0x35A4_E900 {
                eax = eax.wrapping_sub(edx).wrapping_add(0x6B49_D200);
            } else {
                ecx = ecx.wrapping_neg();
                eax = ecx;
            }
            r.ecx = ecx;
        }
        let ecx = arg(a, 0);
        r.ecx = ecx;
        eax = eax.wrapping_add(ecx);
        if (eax as i32) < 0 {
            eax = eax.wrapping_add(edx);
            wd(r.esi as usize, eax);
            if (eax as i32) >= 0 {
                r.eax = eax;
                return;
            }
            eax = eax.wrapping_add(0x6B49_D200);
            wd(r.esi as usize, eax);
            r.eax = eax;
            return;
        }
        eax = eax.wrapping_add(edx);
        wd(r.esi as usize, eax);
        if (eax as i32) > 0x6B49_D200 {
            eax = eax.wrapping_add(0x94B6_2E00);
            wd(r.esi as usize, eax);
        }
        r.eax = eax;
    }
}
port!(IDX_BDD130, t_bdd130, e_bdd130, i_bdd130, "ret 4");

// 0xc15eb0 queue_entry_234f238_add_edx_xmm0: EDX = id, XMM0 = value
unsafe fn i_c15eb0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let n = rd(0x0252_A5CC);
        r.eax = n;
        if (n as i32) >= 6 || (r.edx as i32) < -1 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        let x0 = std::ptr::read_volatile((r as *mut Pushad as *const u8).sub(128) as *const u32);
        r.ecx = n;
        wd(0x0234_F23Cusize.wrapping_add((n as usize).wrapping_mul(8)), r.edx);
        wd(0x0234_F238usize.wrapping_add((n as usize).wrapping_mul(8)), x0);
        wd(0x0252_A5CC, n.wrapping_add(1));
        r.eax = n.wrapping_add(0x8000_0001);
    }
}
port!(IDX_C15EB0, t_c15eb0, e_c15eb0, i_c15eb0, "ret");

// 0xa7d930 streamman_read_node_alloc: pops the first node of the list at 0x252a020
unsafe fn i_a7d930(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let eax = rd(0x0252_A020);
        let mut edx = rd(o(eax, 4));
        r.eax = eax;
        r.edx = edx;
        if edx == eax {
            wd(0x0252_A020, 0);
        } else {
            let mut ecx = rd(eax as usize);
            r.ecx = ecx;
            wd(0x0252_A020, edx);
            if ecx != 0 {
                wd(o(ecx, 4), edx);
            }
            ecx = rd(o(eax, 4));
            r.ecx = ecx;
            if ecx != 0 {
                edx = rd(eax as usize);
                r.edx = edx;
                wd(ecx as usize, edx);
            }
        }
        let c = rd(0x0252_A024).wrapping_sub(1);
        wd(0x0252_A024, c);
        wd(eax as usize, 0);
        wd(o(eax, 4), 0);
        wd(o(eax, 0x10), 0);
        wd(o(eax, 0x14), 0);
        wd(o(eax, 0x30), 0);
    }
}
port!(IDX_A7D930, t_a7d930, e_a7d930, i_a7d930, "ret");

// 0xa7dc30 streamman_batch_free_nodes: [esp+4] = batch; moves its node list onto the free list at 0x252a020
unsafe fn i_a7dc30(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebx = arg(a, 0);
        let mut eax = rd(o(ebx, 0xC));
        let mut edi = rd(0x0252_A020);
        let (mut ecx, mut edx) = (r.ecx, r.edx);
        while eax != 0 {
            edx = rd(o(eax, 4));
            let esi = rd(o(ebx, 0xC));
            ecx = if edx != esi { edx } else { 0 };
            let mut skip = false;
            if esi == eax {
                if edx == eax {
                    wd(o(eax, 4), 0);
                    wd(eax as usize, 0);
                    wd(o(ebx, 0xC), 0);
                    skip = true;
                } else {
                    wd(o(ebx, 0xC), edx);
                }
            }
            if !skip {
                edx = rd(eax as usize);
                if edx != 0 {
                    let e = rd(o(eax, 4));
                    wd(o(edx, 4), e);
                }
                edx = rd(o(eax, 4));
                if edx != 0 {
                    let e = rd(eax as usize);
                    wd(edx as usize, e);
                }
                wd(o(eax, 4), 0);
                wd(eax as usize, 0);
            }
            wd(o(eax, 0x10), 0);
            wd(o(eax, 0x14), 0);
            if edi == 0 {
                let c = rd(0x0252_A024).wrapping_add(1);
                wd(0x0252_A024, c);
                wd(o(eax, 4), eax);
                wd(eax as usize, eax);
                edi = eax;
            } else {
                edx = rd(edi as usize);
                let c = rd(0x0252_A024).wrapping_add(1);
                wd(0x0252_A024, c);
                wd(eax as usize, edx);
                wd(o(eax, 4), edi);
                edx = rd(edi as usize);
                wd(o(edx, 4), eax);
                wd(edi as usize, eax);
            }
            eax = ecx;
        }
        wd(0x0252_A020, edi);
        r.eax = 0;
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(IDX_A7DC30, t_a7dc30, e_a7dc30, i_a7dc30, "ret");

#[inline(always)]
unsafe fn c_strlen(p: u32) -> u32 {
    unsafe {
        let mut n = 0u32;
        while rb(o(p, n)) != 0 {
            n = n.wrapping_add(1);
        }
        n
    }
}

// 0xbf2860 util_strlower_copy_bounded_eax_stack: EAX = source, [esp+4] = dest, [esp+8] = capacity
unsafe fn i_bf2860(r: &mut Pushad, a: *const u32) {
    unsafe {
        let src = r.eax;
        let dest = arg(a, 0);
        let cap = arg(a, 1);
        let len = c_strlen(src);
        let n = if cap.wrapping_sub(1) < len { cap.wrapping_sub(1) } else { len };
        r.ecx = lo(r.ecx, 0);
        r.edx = src.wrapping_add(1);
        r.eax = len;
        if n == 0 {
            wb(o(dest, n), 0);
            r.edx = dest;
            return;
        }
        let mut s = St::of(r);
        s.edx = src.wrapping_add(1);
        s.ecx = lo(r.ecx, 0);
        s.ebx = n;
        let mut esi = dest;
        let mut ebp = n;
        let edi = src.wrapping_sub(dest);
        loop {
            let ch = rb(o(edi, 0).wrapping_add(esi as usize)) as i8 as i32 as u32;
            s.eax = ch;
            s.esi = esi;
            s.edi = edi;
            s.ebp = ebp;
            s.ebx = n;
            let below = bw(a, &[ebp, esi, edi, r.ebx]);
            cv(&mut s, 0x00C9_CD7D, &[ch], &below);
            wb(esi as usize, s.eax as u8);
            esi = esi.wrapping_add(1);
            ebp = ebp.wrapping_sub(1);
            if ebp == 0 {
                break;
            }
        }
        s.ecx = dest;
        wb(o(dest, n), 0);
        out_acd(&s, r);
    }
}
port!(IDX_BF2860, t_bf2860, e_bf2860, i_bf2860, "ret");

// 0xbf2820 str_toupper_inplace: [esp+4] = string
unsafe fn i_bf2820(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = arg(a, 0);
        let len = c_strlen(p);
        let mut s = St::of(r);
        s.eax = len;
        s.ecx = lo(r.ecx, 0);
        s.edx = p.wrapping_add(1);
        r.eax = len;
        r.ecx = s.ecx;
        r.edx = s.edx;
        if (len as i32) <= 0 {
            return;
        }
        let mut i = 0u32;
        loop {
            let ch = rb(o(p, i)) as i8 as i32 as u32;
            s.eax = ch;
            s.ebx = p;
            s.esi = i;
            s.edi = len;
            let below = bw(a, &[r.edi, r.esi, r.ebx]);
            cv(&mut s, 0x00C9_AE0C, &[ch], &below);
            wb(o(p, i), s.eax as u8);
            i = i.wrapping_add(1);
            if (i as i32) >= (len as i32) {
                break;
            }
        }
        out_acd(&s, r);
    }
}
port!(IDX_BF2820, t_bf2820, e_bf2820, i_bf2820, "ret");

// 0xc06e90 wstring_pool_intern: EAX = pool, [esp+4] = wide string
unsafe fn i_c06e90(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = arg(a, 0);
        let pool = r.eax;
        let mut s = St::of(r);
        let mut edi = rd(o(pool, 0x38));
        let mut ebx = 0u32;
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        if (rd(o(pool, 0x54)) as i32) > 0 {
            loop {
                s.eax = name;
                s.ecx = edi;
                s.esi = pool;
                s.edi = edi;
                s.ebx = ebx;
                s.ebp = name;
                cv(&mut s, 0x00BF_2D10, &[], &below);
                let found = s.eax == 0;
                s.eax = edi;
                if found {
                    out_acd(&s, r);
                    return;
                }
                let mut n = 0u32;
                while rw(o(edi, n * 2)) != 0 {
                    n += 1;
                }
                s.edx = edi.wrapping_add(2);
                s.ecx &= 0xFFFF_0000;
                s.eax = n;
                ebx = ebx.wrapping_add(1);
                edi = edi.wrapping_add(n.wrapping_mul(2)).wrapping_add(2);
                if (ebx as i32) >= (rd(o(pool, 0x54)) as i32) {
                    break;
                }
            }
        }
        s.esi = pool;
        s.edi = edi;
        s.ebx = ebx;
        s.ebp = name;
        cv(&mut s, 0x00C0_6E10, &[name], &below);
        out_acd(&s, r);
    }
}
port!(IDX_C06E90, t_c06e90, e_c06e90, i_c06e90, "ret 4");


/// `and x, 0x8000000f` then the signed fix-up the compiler emits for `x % 16`.
#[inline(always)]
fn mod16(x: u32) -> u32 {
    let mut e = x & 0x8000_000F;
    if (e as i32) < 0 {
        e = e.wrapping_sub(1);
        e |= 0xFFFF_FFF0;
        e = e.wrapping_add(1);
    }
    e
}

// 0x4ae640 chunk_section_13: EAX = offset, EDX = loader
unsafe fn i_4ae640(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let esi = rd(r.edx as usize);
        let ecx = esi.wrapping_add(r.eax);
        wd(o(r.edx, 0x1B0), ecx);
        let eax = r.eax.wrapping_add(rd(o(ecx, 8)));
        let ecx = mod16(eax);
        let edi = if ecx == 0 { 0 } else { 0x10u32.wrapping_sub(ecx) };
        wd(o(r.edx, 0x1B4), esi.wrapping_add(edi).wrapping_add(eax));
        r.eax = eax;
        r.ecx = ecx;
    }
}
port!(IDX_4AE640, t_4ae640, e_4ae640, i_4ae640, "ret");

// 0x4aef00 chunk_section_23_object_runtime_data: EAX = offset, ESI = loader
unsafe fn i_4aef00(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let m = mod16(r.eax);
        let ecx0 = if m == 0 { 0 } else { 0x10u32.wrapping_sub(m) };
        let eax = rd(o(r.esi, 0x48)).wrapping_mul(8);
        let edi = r.eax.wrapping_add(ecx0);
        let mut edx = eax & 0xF;
        let ecx;
        if edx == 0 {
            edx = rd(r.esi as usize).wrapping_add(edi);
            ecx = eax;
        } else {
            let c = 0x10u32.wrapping_sub(edx);
            edx = rd(r.esi as usize).wrapping_add(edi);
            ecx = c.wrapping_add(eax);
        }
        wd(o(r.esi, 0x58), edx);
        wd(o(r.esi, 0x54), ecx);
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(IDX_4AEF00, t_4aef00, e_4aef00, i_4aef00, "ret");

// 0x4aeb10 chunk_section_1e_cell_quadtrees: EAX = loader, ECX = offset
unsafe fn i_4aeb10(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let esi = rd(r.eax as usize);
        let edx = rd(esi.wrapping_add(r.ecx) as usize);
        let mut ecx = r.ecx.wrapping_add(4);
        wd(o(r.eax, 0x204), edx);
        r.edx = edx;
        r.ecx = ecx;
        if (edx as i32) <= 0 {
            wd(o(r.eax, 0x208), 0);
            return;
        }
        wd(o(r.eax, 0x208), esi.wrapping_add(ecx));
        ecx = ecx.wrapping_add(edx << 4);
        let mut ebx = 0u32;
        let mut edi = 0u32;
        loop {
            let mut edx2 = rd(o(r.eax, 0x208));
            let ebp = rd(r.eax as usize);
            let e = rd(edx2.wrapping_add(ebx).wrapping_add(8) as usize);
            edx2 = edx2.wrapping_add(ebx);
            wd(o(edx2, 0xC), ebp.wrapping_add(ecx));
            edi = edi.wrapping_add(1);
            let d = e.wrapping_add(e.wrapping_mul(4));
            ebx = ebx.wrapping_add(0x10);
            ecx = ecx.wrapping_add(d.wrapping_mul(4));
            r.edx = d;
            r.ecx = ecx;
            if (edi as i32) >= (rd(o(r.eax, 0x204)) as i32) {
                break;
            }
        }
    }
}
port!(IDX_4AEB10, t_4aeb10, e_4aeb10, i_4aeb10, "ret");

// 0x4ae590 chunk_section_11_tree_instances: ECX = loader, EAX = offset
unsafe fn i_4ae590(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut edx = rd(r.ecx as usize);
        let esi = rd(edx.wrapping_add(r.eax) as usize);
        let mut eax = r.eax.wrapping_add(4);
        wd(o(r.ecx, 0x188), esi);
        r.edx = edx;
        if (esi as i32) <= 0 {
            wd(o(r.ecx, 0x18C), 0);
        } else {
            wd(o(r.ecx, 0x18C), edx.wrapping_add(eax));
            eax = eax.wrapping_add(esi.wrapping_mul(0x54));
            let edi = rd(edx.wrapping_add(eax) as usize);
            eax = eax.wrapping_add(4);
            let ebp = edx.wrapping_add(eax);
            eax = eax.wrapping_add(edi);
            let mut ebx = 0u32;
            let mut i = 0u32;
            loop {
                edx = rd(o(r.ecx, 0x18C));
                let e = rd(edx.wrapping_add(ebx) as usize);
                edx = edx.wrapping_add(ebx);
                if e == 0xFFFF_FFFF {
                    wd(edx as usize, 0);
                } else {
                    wd(edx as usize, e.wrapping_add(ebp));
                }
                i = i.wrapping_add(1);
                ebx = ebx.wrapping_add(0x54);
                if (i as i32) >= (rd(o(r.ecx, 0x188)) as i32) {
                    break;
                }
            }
            r.edx = edx;
        }
        r.eax = eax;
        if (rd(o(r.ecx, 4)) as i32) >= 0x78 {
            let d = rd(r.ecx as usize).wrapping_add(eax);
            wd(o(r.ecx, 0x190), d);
            r.edx = d;
        }
    }
}
port!(IDX_4AE590, t_4ae590, e_4ae590, i_4ae590, "ret");

// 0x4ae460 chunk_section_0e_water_volume_geometry: EDI = loader, EDX = offset, ECX = allocator
unsafe fn i_4ae460(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let mut esi = rd(r.edi as usize).wrapping_add(r.edx).wrapping_add(4);
        let mut eax = rd(esi as usize);
        esi = esi.wrapping_add(4);
        wd(o(r.edi, 0x164), eax);
        s.eax = eax;
        if (eax as i32) <= 0 {
            wd(o(r.edi, 0x164), 0);
            wd(o(r.edi, 0x168), 0);
        } else if (rd(o(r.edi, 4)) as i32) < 0x78 {
            let edx = rd(rd(r.ecx as usize).wrapping_add(0x1C) as usize);
            s.edx = edx;
            s.esi = esi;
            let below = bw(a, &[r.esi]);
            let (w, n) = mkw(&[eax.wrapping_mul(4), 4], &below);
            s.calli(edx, &w[..n]);
            eax = s.eax;
            wd(o(r.edi, 0x168), eax);
        } else {
            wd(o(r.edi, 0x168), esi);
            esi = esi.wrapping_add(eax.wrapping_mul(4));
        }
        let mut edx = 0u32;
        s.edx = 0;
        if (rd(o(r.edi, 0x164)) as i32) > 0 {
            loop {
                let c = esi & 3;
                let add = if c == 0 { 0 } else { 4u32.wrapping_sub(c) };
                esi = esi.wrapping_add(add);
                eax = esi;
                let mut ecx = rd(eax as usize);
                esi = esi.wrapping_add(0x10);
                ecx <<= 4;
                wd(o(eax, 8), esi);
                esi = esi.wrapping_add(ecx);
                ecx = rd(o(eax, 4));
                wd(o(eax, 0xC), esi);
                ecx = ecx.wrapping_add(ecx.wrapping_mul(2));
                esi = esi.wrapping_add(ecx.wrapping_mul(2));
                ecx = rd(o(r.edi, 0x168));
                s.ecx = ecx;
                wd(ecx.wrapping_add(edx.wrapping_mul(4)) as usize, eax);
                edx = edx.wrapping_add(1);
                s.edx = edx;
                if (edx as i32) >= (rd(o(r.edi, 0x164)) as i32) {
                    break;
                }
            }
        }
        s.eax = eax;
        out_acd(&s, r);
    }
}
port!(IDX_4AE460, t_4ae460, e_4ae460, i_4ae460, "ret");

// 0x7a1b10 hud_msg_list_1f91030_release_by_id_edi: EDI = list index (< 8), [esp+4] = id
unsafe fn i_7a1b10(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebx = arg(a, 0);
        if (r.edi as i32) >= 8 {
            return;
        }
        if ebx == 0 {
            return;
        }
        let idx4 = (r.edi as usize).wrapping_mul(4);
        let sa = 0x01F9_1030usize.wrapping_add(idx4);
        let sb = 0x01F9_1010usize.wrapping_add(idx4);
        let esi = rd(sa);
        let mut eax = esi;
        let (mut ecx, mut edx) = (r.ecx, r.edx);
        loop {
            if eax == 0 {
                r.eax = 0;
                r.ecx = ecx;
                r.edx = edx;
                return;
            }
            edx = rd(o(eax, 4));
            ecx = if edx != esi { edx } else { 0 };
            if ebx == rd(o(eax, 8)) {
                break;
            }
            eax = ecx;
        }
        let mut skip_unlink = false;
        if esi == eax {
            ecx = edx;
            if ecx == eax {
                wd(o(eax, 4), 0);
                wd(eax as usize, 0);
                wd(sa, 0);
                skip_unlink = true;
            } else {
                wd(sa, ecx);
            }
        }
        if !skip_unlink {
            ecx = rd(eax as usize);
            if ecx != 0 {
                edx = rd(o(eax, 4));
                wd(o(ecx, 4), edx);
            }
            ecx = rd(o(eax, 4));
            if ecx != 0 {
                edx = rd(eax as usize);
                wd(ecx as usize, edx);
            }
            wd(o(eax, 4), 0);
            wd(eax as usize, 0);
        }
        ecx = rd(sb);
        if ecx == 0 {
            wd(o(eax, 4), eax);
            wd(eax as usize, eax);
            wd(sb, eax);
        } else {
            ecx = rd(ecx as usize);
            wd(eax as usize, ecx);
            edx = rd(sb);
            wd(o(eax, 4), edx);
            ecx = rd(sb);
            edx = rd(ecx as usize);
            wd(o(edx, 4), eax);
            ecx = rd(sb);
            wd(ecx as usize, eax);
        }
        ecx = 0xFFFF_FFFF;
        wd(o(eax, 8), ebx);
        wd(o(eax, 0xC), ecx);
        wd(o(eax, 0x10), 0);
        wd(o(eax, 0x20), ecx);
        wd(o(eax, 0x1C), 0);
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(IDX_7A1B10, t_7a1b10, e_7a1b10, i_7a1b10, "ret");

// 0x6052e0 hud_cash_message_slot_update_ecx_stack: ECX = new count, [esp+4] = handle slot, [esp+8] = count slot
unsafe fn i_6052e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let hs = arg(a, 0);
        let cs = arg(a, 1);
        if rb(0x0252_7890) != 0 {
            return;
        }
        let mut edi = r.ecx;
        if (edi as i32) > 9 {
            edi = 9;
        }
        let mut s = St::of(r);
        s.ebx = hs;
        s.ebp = cs;
        s.edi = edi;
        let below = bw(a, &[r.esi, r.edi, r.ebp, r.ebx]);
        let mut esi = rd(hs as usize);
        s.esi = esi;
        if esi == 0xFFFF_FFFF {
            if (edi as i32) > 0 {
                cv(&mut s, 0x0079_ACC0, &[r.eax, edi], &below);
                esi = s.eax;
                s.esi = esi;
                wd(hs as usize, esi);
                cv(&mut s, 0x0079_A810, &[], &below);
                if s.eax != 0 {
                    wb(o(s.eax, 0x78), 1);
                    wd(cs as usize, edi);
                    out_acd(&s, r);
                    return;
                }
            }
        } else if edi == 0 {
            cv(&mut s, 0x0079_A810, &[], &below);
            if s.eax != 0 {
                wb(o(s.eax, 4), 0);
                s.eax = rd(o(s.eax, 0xA4));
                cv(&mut s, 0x0079_AC20, &[], &below);
            }
            wd(hs as usize, 0xFFFF_FFFF);
            wd(cs as usize, edi);
            out_acd(&s, r);
            return;
        } else if edi != rd(cs as usize) {
            cv(&mut s, 0x0079_A810, &[], &below);
            if s.eax != 0 {
                s.edx = edi;
                s.ecx = s.eax;
                cv(&mut s, 0x0079_A510, &[], &below);
            }
        }
        wd(cs as usize, edi);
        out_acd(&s, r);
    }
}
port!(IDX_6052E0, t_6052e0, e_6052e0, i_6052e0, "ret");

// 0x7e8db0 options_control_disabled_text
unsafe fn i_7e8db0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        if rb(0x00E9_7D5B) != 0 {
            let b = rb(0x00E9_7D5A) as u32;
            s.eax = b;
            s.esi = 0x00EA_FC78;
            let below = bw(a, &[r.esi]);
            cv(&mut s, 0x007E_B320, &[b], &below);
            out_acd(&s, r);
            return;
        }
        let below = bw(a, &[r.edi, r.esi]);
        s.eax = 0x00EA_FC78;
        cv(&mut s, 0x007E_8CE0, &[], &below);
        s.edi = 0x00E2_3214;
        s.esi = 0x00E2_3228;
        cv(&mut s, 0x007F_4AD0, &[], &below);
        let ecx = rd(0x00EA_FFE8);
        s.ecx = ecx;
        if (ecx as i32) < 0x48 {
            let edx = rd(0x00EA_C118);
            s.edx = edx;
            wd(0x00EA_FC88usize.wrapping_add((ecx as usize).wrapping_mul(4)), s.eax);
            let e2 = rd(0x00EA_FFE8);
            s.eax = e2;
            wd(0x00EA_FDA8usize.wrapping_add((e2 as usize).wrapping_mul(4)), 0xFFFF_FFFF);
            let c2 = rd(0x00EA_FFE8);
            s.ecx = c2;
            wd(0x00EA_FEC8usize.wrapping_add((c2 as usize).wrapping_mul(4)), edx);
            let n = rd(0x00EA_FFE8).wrapping_add(1);
            wd(0x00EA_FFE8, n);
        }
        out_acd(&s, r);
    }
}
port!(IDX_7E8DB0, t_7e8db0, e_7e8db0, i_7e8db0, "ret");

// 0xa79030 streaming_reset_for_gameplay_exit
unsafe fn i_a79030(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, r.esi]);
        s.eax = 0;
        s.ecx = 0x02F9_B2D0;
        wd(0x0252_9E4C, 0);
        wd(0x0252_9E58, 0);
        wd(0x00EB_80F8, 0xFFFF_0000);
        s.esi = r.esi;
        s.edi = r.edi;
        cv(&mut s, 0x00A7_2E20, &[], &below);
        cv(&mut s, 0x00A7_79D0, &[], &below);
        let mut edi = 0x02F9_B2E8u32;
        let mut esi = 6u32;
        loop {
            s.edi = edi;
            s.esi = esi;
            if (rb(o(edi, 0xD0)) & 4) == 0 {
                cv(&mut s, 0x00A7_6A30, &[], &below);
            }
            edi = edi.wrapping_add(0xD4);
            esi = esi.wrapping_sub(1);
            if esi == 0 {
                break;
            }
        }
        out_acd(&s, r);
    }
}
port!(IDX_A79030, t_a79030, e_a79030, i_a79030, "ret");

// 0x9df160 component_streaming_wait: EAX = component
unsafe fn i_9df160(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, r.esi, r.ecx]);
        let ecx = rd(o(r.eax, 0xD4));
        s.ecx = ecx;
        let edx = rd(o(ecx, 8));
        s.edx = edx;
        let esi = rd(o(edx, 0x68));
        s.esi = esi;
        s.eax = esi;
        cv(&mut s, 0x00A7_93D0, &[], &below);
        cv(&mut s, 0x00A7_9080, &[], &below);
        s.edx = esi;
        cv(&mut s, 0x00A7_96D0, &[], &below);
        while (s.eax & 0xFF) != 1 {
            let edi = rd(0x00DB_80B8);
            s.edi = edi;
            cv(&mut s, 0x00A7_D6D0, &[], &below);
            s.calli(edi, &{
                let (w, _) = mkw(&[0xA], &below);
                w
            });
            cv(&mut s, 0x00A7_9080, &[], &below);
            s.edx = esi;
            cv(&mut s, 0x00A7_96D0, &[], &below);
        }
        r.eax = s.eax;
        r.edx = s.edx;
    }
}
port!(IDX_9DF160, t_9df160, e_9df160, i_9df160, "ret");

// 0x79d700 hud_slot_handle_resolve_or_clear_eax_stack: EAX = owner, ESI = lookup arg, [esp+4] = handle slot
unsafe fn i_79d700(r: &mut Pushad, a: *const u32) {
    unsafe {
        let hp = arg(a, 0);
        let mut s = St::of(r);
        let below = bw(a, &[r.edi, r.ebx]);
        s.ebx = hp;
        s.edi = r.eax;
        let eax = rd(hp as usize);
        s.eax = eax;
        if eax != 0 {
            let ecx = eax & 0x1FFF;
            s.ecx = ecx;
            if (ecx as i32) < 0x3C {
                let edx = (ecx << 4).wrapping_sub(ecx);
                s.edx = edx;
                let slot = (edx as usize).wrapping_mul(4);
                let cmp = rd(slot.wrapping_add(0x029E_6C48));
                let ecx2 = (slot.wrapping_add(0x029E_6C28)) as u32;
                s.ecx = ecx2;
                if cmp == eax {
                    if rd(o(ecx2, 0x34)) != 3 {
                        s.eax = r.eax;
                        s.ecx = r.esi;
                        let (w, _) = mkw(&[ecx2], &below);
                        s.call(0x0079_CDC0, &w);
                        out_acd(&s, r);
                        return;
                    }
                    s.eax = 4;
                    cv(&mut s, 0x0079_D1B0, &[], &below);
                }
            }
        }
        s.eax = r.esi;
        cv(&mut s, 0x0079_CD40, &[], &below);
        if s.eax == 0 {
            wd(hp as usize, 0);
        } else {
            let v = rd(o(s.eax, 0x20));
            s.eax = v;
            wd(hp as usize, v);
        }
        out_acd(&s, r);
    }
}
port!(IDX_79D700, t_79d700, e_79d700, i_79d700, "ret");

// 0xa73240 hdd_attach_wait_event: EAX = object, [esp+4] = destination object
unsafe fn i_a73240(r: &mut Pushad, a: *const u32) {
    unsafe {
        let dst = arg(a, 0);
        let mut s = St::of(r);
        let esi = r.eax.wrapping_add(8);
        s.esi = esi;
        let below = bw(a, &[r.esi]);
        s.calli(rd(0x00DB_80CC), &mkw(&[esi], &below).0);
        let obj = rd(0x00EB_80C0);
        s.eax = obj;
        let edx = rd(o(obj, 8));
        s.edx = edx;
        s.ecx = 0x00EB_80C0;
        let (w, n) = mkw(&[], &below);
        s.calli(edx, &w[..n]);
        let mut eax = s.eax;
        let mut ok = false;
        if eax != 0 {
            eax = eax.wrapping_add(8);
            ok = eax != 0;
        }
        if !ok {
            let ecx = rd(0x0252_9E24);
            s.ecx = ecx;
            let e = rd(ecx as usize);
            s.edx = e;
            wd(0x0252_9E28, e);
        }
        s.ecx = dst;
        wd(o(dst, 0x34), eax);
        s.eax = eax;
        s.calli(rd(0x00DB_80D0), &mkw(&[esi], &below).0);
        out_acd(&s, r);
    }
}
port!(IDX_A73240, t_a73240, e_a73240, i_a73240, "ret 4");

// 0xa738b0 async_io_wait: [esp+4], [esp+8], [esp+0xc]
unsafe fn i_a738b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (a0, a1, a2) = (arg(a, 0), arg(a, 1), arg(a, 2));
        let mut s = St::of(r);
        let ebx = rd(0x0252_9E24);
        s.ebx = ebx;
        s.edi = a1;
        s.eax = a1;
        s.ecx = 0;
        if a1 == 0 {
            let e = rd(ebx as usize);
            s.eax = e;
            wd(0x0252_9E28, e);
        }
        let ecx = rd(a1 as usize);
        s.eax = a2;
        s.ecx = ecx;
        s.edx = 0;
        s.esi = 0;
        if a2 != ecx {
            let c = rd(ebx as usize);
            s.ecx = c;
            wd(0x0252_9E28, c);
        }
        s.edx = a0;
        let below = bw(a, &[r.edi, r.esi, r.ebx]);
        cv(&mut s, 0x00A7_3850, &[a0], &below);
        out_acd(&s, r);
    }
}
port!(IDX_A738B0, t_a738b0, e_a738b0, i_a738b0, "ret 0xC");

/// `and x, 0x8000000f` / `0x80000003` then the signed fix-up for `x % 16` / `x % 4`.
#[inline(always)]
fn modn(x: u32, mask: u32, fix: u32) -> u32 {
    let mut e = x & mask;
    if (e as i32) < 0 {
        e = e.wrapping_sub(1);
        e |= fix;
        e = e.wrapping_add(1);
    }
    e
}

// 0x4ae990 chunk_section_18_slates: EAX = loader, ECX = offset
unsafe fn i_4ae990(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut edx = rd(r.eax as usize);
        let mut ecx = r.ecx;
        let mut esi = rd(edx.wrapping_add(ecx) as usize);
        ecx = ecx.wrapping_add(4);
        wd(o(r.eax, 0x1B8), esi);
        esi = edx.wrapping_add(ecx);
        wd(o(r.eax, 0x1BC), esi);
        esi = rd(o(r.eax, 0x1B8));
        let ebx = esi.wrapping_mul(0x34).wrapping_add(edx).wrapping_add(ecx).wrapping_add(4);
        if (esi as i32) > 0 {
            let mut edi = 0u32;
            let mut off = 0u32;
            loop {
                ecx = rd(o(r.eax, 0x1BC));
                edx = rd(ecx.wrapping_add(off) as usize);
                ecx = ecx.wrapping_add(off);
                if edx == 0xFFFF_FFFF {
                    wd(ecx as usize, 0);
                } else {
                    edx = edx.wrapping_add(ebx);
                    wd(ecx as usize, edx);
                }
                edi = edi.wrapping_add(1);
                off = off.wrapping_add(0x34);
                if (edi as i32) >= (rd(o(r.eax, 0x1B8)) as i32) {
                    break;
                }
            }
        }
        let call = if rb(0x0252_7D14) == 0 || rb(0x0252_7CF7) == 0 { rb(0x0252_7D15) != 0 } else { true };
        r.ecx = ecx;
        r.edx = edx;
        if !call {
            return;
        }
        let mut s = St::of(r);
        s.ecx = ecx;
        s.edx = edx;
        let below = bw(a, &[]);
        cv(&mut s, 0x006C_7E90, &[r.eax], &below);
        s.ecx = r.eax;
        out_acd(&s, r);
    }
}
port!(IDX_4AE990, t_4ae990, e_4ae990, i_4ae990, "ret");

// 0x4aea20 chunk_section_1a_volumes: ESI = loader, ECX = offset
unsafe fn i_4aea20(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut edx = rd(r.esi as usize);
        let mut eax = rd(edx.wrapping_add(r.ecx) as usize);
        let ebx0 = eax;
        let mut ecx = r.ecx.wrapping_add(4);
        wd(o(r.esi, 0x1C0), eax);
        r.edx = edx;
        r.ecx = ecx;
        if ebx0 == 0 {
            wd(o(r.esi, 0x1C4), eax);
            r.eax = eax;
            return;
        }
        eax = edx.wrapping_add(ecx);
        wd(o(r.esi, 0x1C4), eax);
        eax = ebx0.wrapping_mul(0x84).wrapping_add(edx).wrapping_add(ecx);
        if (ebx0 as i32) > 0 {
            let mut edi = 0u32;
            let mut ebx = 0u32;
            loop {
                edx = eax & 3;
                ecx = if edx == 0 { 0 } else { 4u32.wrapping_sub(edx) };
                eax = eax.wrapping_add(ecx);
                ecx = eax;
                edx = rd(ecx as usize);
                eax = eax.wrapping_add(0x10);
                edx <<= 4;
                wd(o(ecx, 8), eax);
                eax = eax.wrapping_add(edx);
                edx = rd(o(ecx, 4));
                wd(o(ecx, 0xC), eax);
                edx = edx.wrapping_add(edx.wrapping_mul(2));
                eax = eax.wrapping_add(edx.wrapping_mul(2));
                edx = rd(o(r.esi, 0x1C4));
                wd(edx.wrapping_add(ebx).wrapping_add(0x1C) as usize, ecx);
                edi = edi.wrapping_add(1);
                ebx = ebx.wrapping_add(0x84);
                if (edi as i32) >= (rd(o(r.esi, 0x1C0)) as i32) {
                    break;
                }
            }
        }
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
    }
}
port!(IDX_4AEA20, t_4aea20, e_4aea20, i_4aea20, "ret");

// 0x4ae380 chunk_section_0d_collision_shapes: ESI = loader, ECX = offset
unsafe fn i_4ae380(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut edx = rd(r.esi as usize);
        let mut eax = rd(edx.wrapping_add(r.ecx) as usize);
        let mut ecx = r.ecx.wrapping_add(4);
        wd(o(r.esi, 0x158), eax);
        if (eax as i32) > 0 {
            edx = edx.wrapping_add(ecx);
            wd(o(r.esi, 0x15C), edx);
            edx = eax.wrapping_add(eax.wrapping_mul(4));
            ecx = ecx.wrapping_add(edx.wrapping_mul(8));
            let mut edi = 0u32;
            let mut ebx = 0u32;
            loop {
                eax = rd(o(r.esi, 0x15C));
                edx = rd(r.esi as usize);
                edx = edx.wrapping_add(ecx);
                eax = eax.wrapping_add(ebx);
                wd(o(eax, 4), edx);
                edx = rd(eax as usize);
                edx = edx.wrapping_add(edx.wrapping_mul(2));
                ecx = ecx.wrapping_add(edx.wrapping_mul(4));
                edx = rd(r.esi as usize);
                edx = edx.wrapping_add(ecx);
                wd(o(eax, 0xC), edx);
                eax = rd(o(eax, 8));
                edi = edi.wrapping_add(1);
                eax = eax.wrapping_add(eax.wrapping_mul(2));
                ebx = ebx.wrapping_add(0x28);
                let more = (edi as i32) < (rd(o(r.esi, 0x158)) as i32);
                ecx = ecx.wrapping_add(eax.wrapping_mul(4));
                if !more {
                    break;
                }
            }
        }
        edx = modn(ecx, 0x8000_000F, 0xFFFF_FFF0);
        eax = if edx == 0 { 0 } else { 0x10u32.wrapping_sub(edx) };
        edx = rd(r.esi as usize);
        ecx = ecx.wrapping_add(eax);
        eax = rd(edx.wrapping_add(ecx) as usize);
        ecx = ecx.wrapping_add(4);
        if (eax as i32) <= 0 {
            wd(o(r.esi, 0x160), 0xFFFF_FFFF);
            r.eax = eax;
            r.ecx = ecx;
            r.edx = edx;
            return;
        }
        let edi = modn(ecx, 0x8000_000F, 0xFFFF_FFF0);
        eax = if edi == 0 { 0 } else { 0x10u32.wrapping_sub(edi) };
        eax = eax.wrapping_add(edx);
        edx = rd(o(r.esi, 0x158));
        eax = eax.wrapping_add(ecx);
        let w = rw(o(r.esi, 8)) as u32;
        ecx = rd(o(r.esi, 0x15C));
        let mut s = St::of(r);
        s.eax = eax;
        s.ecx = ecx;
        s.edx = edx;
        s.edi = edi;
        let below = bw(a, &[r.edi]);
        cv(&mut s, 0x006F_9590, &[eax, ecx, edx, w], &below);
        wd(o(r.esi, 0x160), s.eax);
        out_acd(&s, r);
    }
}
port!(IDX_4AE380, t_4ae380, e_4ae380, i_4ae380, "ret");

const IDX_740070: usize = 0;
const IDX_960DE0: usize = 1;
const IDX_7C7D70: usize = 2;
const IDX_7C7D90: usize = 3;
const IDX_6976A0: usize = 4;
const IDX_BDD6A0: usize = 5;
const IDX_6E6310: usize = 6;
const IDX_4F18C0: usize = 7;
const IDX_500860: usize = 8;
const IDX_79ABE0: usize = 9;
const IDX_4D0C70: usize = 10;
const IDX_A814D0: usize = 11;
const IDX_A7DA30: usize = 12;
const IDX_A7DB30: usize = 13;
const IDX_A7D400: usize = 14;
const IDX_78C8E0: usize = 15;
const IDX_79D620: usize = 16;
const IDX_7EC280: usize = 17;
const IDX_830990: usize = 18;
const IDX_919F70: usize = 19;
const IDX_9F7AF0: usize = 20;
const IDX_7ED8C0: usize = 21;
const IDX_A942B0: usize = 22;
const IDX_A94350: usize = 23;
const IDX_A798C0: usize = 24;
const IDX_B874E0: usize = 25;
const IDX_B8B7E0: usize = 26;
const IDX_BDD130: usize = 27;
const IDX_C15EB0: usize = 28;
const IDX_A7D930: usize = 29;
const IDX_A7DC30: usize = 30;
const IDX_BF2860: usize = 31;
const IDX_BF2820: usize = 32;
const IDX_C06E90: usize = 33;
const IDX_4AE640: usize = 34;
const IDX_4AEF00: usize = 35;
const IDX_4AEB10: usize = 36;
const IDX_4AE590: usize = 37;
const IDX_4AE460: usize = 38;
const IDX_7A1B10: usize = 39;
const IDX_6052E0: usize = 40;
const IDX_7E8DB0: usize = 41;
const IDX_A79030: usize = 42;
const IDX_9DF160: usize = 43;
const IDX_79D700: usize = 44;
const IDX_A73240: usize = 45;
const IDX_A738B0: usize = 46;
const IDX_4AE990: usize = 47;
const IDX_4AEA20: usize = 48;
const IDX_4AE380: usize = 49;
const B_740070: [u8; 42] = [
    0x80, 0x3D, 0x27, 0x7F, 0x52, 0x02, 0x00, 0x75, 0x1E, 0x80, 0x3D, 0x48, 0x7F, 0x52, 0x02, 0x00,
    0x75, 0x15, 0x80, 0x3D, 0x7E, 0x7F, 0x52, 0x02, 0x00, 0x75, 0x0C, 0x80, 0x3D, 0x7F, 0x7F, 0x52,
    0x02, 0x00, 0x75, 0x03, 0xB0, 0x01, 0xC3, 0x32, 0xC0, 0xC3,
];
const B_960DE0: [u8; 19] = [
    0x83, 0xF8, 0xFF, 0x75, 0x06, 0xB8, 0x08, 0x83, 0xDD, 0x00, 0xC3, 0x8B, 0x04, 0x85, 0xD0, 0x0B,
    0xDD, 0x00, 0xC3,
];
const B_7C7D70: [u8; 31] = [
    0x8B, 0x46, 0x10, 0x83, 0x78, 0x2C, 0x01, 0x7E, 0x13, 0x8B, 0x48, 0x2C, 0x8B, 0x46, 0x18, 0x8D,
    0x44, 0x08, 0xFF, 0x99, 0xF7, 0xF9, 0xB0, 0x01, 0x89, 0x56, 0x18, 0xC3, 0x32, 0xC0, 0xC3,
];
const B_7C7D90: [u8; 32] = [
    0x8B, 0x41, 0x10, 0x56, 0x8B, 0x70, 0x2C, 0x83, 0xFE, 0x01, 0x7E, 0x10, 0x8B, 0x41, 0x18, 0x83,
    0xC0, 0x01, 0x99, 0xF7, 0xFE, 0xB0, 0x01, 0x5E, 0x89, 0x51, 0x18, 0xC3, 0x32, 0xC0, 0x5E, 0xC3,
];
const B_6976A0: [u8; 21] = [
    0xA1, 0x7C, 0x6B, 0xE9, 0x00, 0x83, 0xF8, 0xFF, 0x7E, 0x08, 0x8B, 0x04, 0x85, 0x60, 0xE7, 0x44,
    0x01, 0xC3, 0x33, 0xC0, 0xC3,
];
const B_BDD6A0: [u8; 42] = [
    0x8B, 0x00, 0x85, 0xC0, 0x7D, 0x03, 0x32, 0xC0, 0xC3, 0x8B, 0x0D, 0xB4, 0x43, 0xE8, 0x00, 0x3B,
    0xC1, 0x7E, 0x0B, 0x2B, 0xC1, 0x3D, 0x00, 0xE9, 0xA4, 0x35, 0x0F, 0x9D, 0xC0, 0xC3, 0x2B, 0xC8,
    0x81, 0xF9, 0x00, 0xE9, 0xA4, 0x35, 0x0F, 0x9C, 0xC0, 0xC3,
];
const B_6E6310: [u8; 69] = [
    0x8B, 0x0D, 0x9C, 0x25, 0x51, 0x01, 0x8B, 0xC1, 0x85, 0xC0, 0x74, 0x16, 0x8D, 0x64, 0x24, 0x00,
    0x3B, 0x90, 0x10, 0x01, 0x00, 0x00, 0x74, 0x2C, 0x8B, 0x00, 0x3B, 0xC1, 0x74, 0x04, 0x85, 0xC0,
    0x75, 0xEE, 0x8B, 0x0D, 0x14, 0xA5, 0x47, 0x01, 0x8B, 0xC1, 0x85, 0xC0, 0x74, 0x14, 0x8B, 0xFF,
    0x3B, 0x90, 0x10, 0x01, 0x00, 0x00, 0x74, 0x0C, 0x8B, 0x00, 0x3B, 0xC1, 0x74, 0x04, 0x85, 0xC0,
    0x75, 0xEE, 0x33, 0xC0, 0xC3,
];
const B_4F18C0: [u8; 45] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x3B, 0xD3, 0x74, 0x22, 0x56, 0x57, 0xEB, 0x03, 0x8D, 0x49, 0x00,
    0x85, 0xC0, 0x74, 0x0B, 0xB9, 0x18, 0x00, 0x00, 0x00, 0x8B, 0xF2, 0x8B, 0xF8, 0xF3, 0xA5, 0x83,
    0xC2, 0x60, 0x83, 0xC0, 0x60, 0x3B, 0xD3, 0x75, 0xE7, 0x5F, 0x5E, 0x5B, 0xC3,
];
const B_500860: [u8; 67] = [
    0xA1, 0x7C, 0x6B, 0xE9, 0x00, 0x83, 0xF8, 0xFF, 0x7E, 0x2F, 0x83, 0x3C, 0x85, 0x60, 0xE7, 0x44,
    0x01, 0x02, 0x75, 0x25, 0xB8, 0x48, 0x00, 0x00, 0x00, 0xE8, 0x72, 0xF2, 0xFF, 0xFF, 0x84, 0xC0,
    0x75, 0x11, 0xB8, 0x46, 0x00, 0x00, 0x00, 0xE8, 0x64, 0xF2, 0xFF, 0xFF, 0x84, 0xC0, 0x75, 0x03,
    0x33, 0xC0, 0xC3, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3, 0xB8, 0x48, 0x00, 0x00, 0x00, 0xE9, 0x4D,
    0xF2, 0xFF, 0xFF,
];
const B_79ABE0: [u8; 54] = [
    0x56, 0xBE, 0xF0, 0x46, 0x9E, 0x02, 0x56, 0xE8, 0xA4, 0xED, 0xFF, 0xFF, 0x81, 0xC6, 0x20, 0x01,
    0x00, 0x00, 0x81, 0xFE, 0xB0, 0x4D, 0x9E, 0x02, 0x7C, 0xEC, 0xBE, 0xF0, 0x46, 0x9E, 0x02, 0x90,
    0x56, 0xE8, 0xFA, 0xF3, 0xFF, 0xFF, 0x81, 0xC6, 0x20, 0x01, 0x00, 0x00, 0x81, 0xFE, 0xB0, 0x4D,
    0x9E, 0x02, 0x7C, 0xEC, 0x5E, 0xC3,
];
const B_4D0C70: [u8; 48] = [
    0x8B, 0x50, 0x08, 0x33, 0xC9, 0x85, 0xD2, 0x56, 0x7E, 0x1D, 0x8B, 0x30, 0x8D, 0x64, 0x24, 0x00,
    0xD9, 0x06, 0xD9, 0x07, 0xDA, 0xE9, 0xDF, 0xE0, 0xF6, 0xC4, 0x44, 0x7B, 0x0F, 0x83, 0xC1, 0x01,
    0x83, 0xC6, 0x04, 0x3B, 0xCA, 0x7C, 0xE9, 0x83, 0xC8, 0xFF, 0x5E, 0xC3, 0x8B, 0xC1, 0x5E, 0xC3,
];
const B_A814D0: [u8; 87] = [
    0xA1, 0x18, 0x40, 0xFA, 0x02, 0x8B, 0x50, 0x34, 0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x57, 0x8B,
    0x7B, 0x14, 0x6A, 0x00, 0xB9, 0x18, 0x40, 0xFA, 0x02, 0x81, 0xC7, 0x88, 0x04, 0x00, 0x00, 0xFF,
    0xD2, 0xA1, 0x5C, 0x40, 0xFA, 0x02, 0x8B, 0x35, 0x54, 0x40, 0xFA, 0x02, 0x2B, 0xF0, 0x6A, 0x00,
    0x56, 0xB9, 0x18, 0x40, 0xFA, 0x02, 0xE8, 0x55, 0xB5, 0x17, 0x00, 0x85, 0xC0, 0x89, 0x87, 0x18,
    0x02, 0x00, 0x00, 0x74, 0x0C, 0x89, 0xB7, 0x24, 0x02, 0x00, 0x00, 0x89, 0x43, 0x08, 0x89, 0x73,
    0x0C, 0x5F, 0x5E, 0xB0, 0x01, 0x5B, 0xC3,
];
const B_A7DA30: [u8; 241] = [
    0x51, 0x8B, 0x4C, 0x24, 0x08, 0x53, 0x55, 0x56, 0x8B, 0x71, 0x0C, 0x57, 0x33, 0xDB, 0x8B, 0xFF,
    0x3B, 0xF3, 0x0F, 0x84, 0xD3, 0x00, 0x00, 0x00, 0x8B, 0x46, 0x04, 0x8B, 0x56, 0x14, 0x8B, 0xF8,
    0x2B, 0x79, 0x0C, 0x8B, 0x4E, 0x10, 0xF7, 0xDF, 0x1B, 0xFF, 0x23, 0xF8, 0x8B, 0xC1, 0x0B, 0xC3,
    0x75, 0x0C, 0xA1, 0x24, 0x9E, 0x52, 0x02, 0x8B, 0x00, 0xA3, 0x28, 0x9E, 0x52, 0x02, 0x8B, 0x19,
    0x8B, 0xC2, 0x33, 0xED, 0x3B, 0xC3, 0x75, 0x06, 0x33, 0xC0, 0x3B, 0xC5, 0x74, 0x0C, 0xA1, 0x24,
    0x9E, 0x52, 0x02, 0x8B, 0x00, 0xA3, 0x28, 0x9E, 0x52, 0x02, 0x8B, 0x44, 0x24, 0x1C, 0x50, 0x52,
    0x51, 0x8B, 0x49, 0x3C, 0x51, 0xE8, 0xB6, 0x5B, 0xFF, 0xFF, 0x8B, 0x4C, 0x24, 0x18, 0x39, 0x71,
    0x0C, 0x75, 0x16, 0x8B, 0x46, 0x04, 0x3B, 0xC6, 0x75, 0x0C, 0x33, 0xDB, 0x89, 0x5E, 0x04, 0x89,
    0x1E, 0x89, 0x59, 0x0C, 0xEB, 0x21, 0x89, 0x41, 0x0C, 0x8B, 0x06, 0x33, 0xDB, 0x3B, 0xC3, 0x74,
    0x06, 0x8B, 0x56, 0x04, 0x89, 0x50, 0x04, 0x8B, 0x46, 0x04, 0x3B, 0xC3, 0x74, 0x04, 0x8B, 0x16,
    0x89, 0x10, 0x89, 0x5E, 0x04, 0x89, 0x1E, 0xA1, 0x20, 0xA0, 0x52, 0x02, 0x3B, 0xC3, 0x89, 0x5E,
    0x10, 0x89, 0x5E, 0x14, 0x75, 0x19, 0x83, 0x05, 0x24, 0xA0, 0x52, 0x02, 0x01, 0x89, 0x76, 0x04,
    0x89, 0x36, 0x89, 0x35, 0x20, 0xA0, 0x52, 0x02, 0x8B, 0xF7, 0xE9, 0x41, 0xFF, 0xFF, 0xFF, 0x8B,
    0x10, 0x83, 0x05, 0x24, 0xA0, 0x52, 0x02, 0x01, 0x89, 0x16, 0x89, 0x46, 0x04, 0x8B, 0x10, 0x89,
    0x72, 0x04, 0x89, 0x30, 0x8B, 0xF7, 0xE9, 0x25, 0xFF, 0xFF, 0xFF, 0x5F, 0x5E, 0x5D, 0x5B, 0x59,
    0xC3,
];
const B_A7DB30: [u8; 241] = [
    0x51, 0x8B, 0x4C, 0x24, 0x08, 0x53, 0x55, 0x56, 0x8B, 0x71, 0x10, 0x57, 0x33, 0xDB, 0x8B, 0xFF,
    0x3B, 0xF3, 0x0F, 0x84, 0xD3, 0x00, 0x00, 0x00, 0x8B, 0x46, 0x04, 0x8B, 0x56, 0x14, 0x8B, 0xF8,
    0x2B, 0x79, 0x10, 0x8B, 0x4E, 0x10, 0xF7, 0xDF, 0x1B, 0xFF, 0x23, 0xF8, 0x8B, 0xC1, 0x0B, 0xC3,
    0x75, 0x0C, 0xA1, 0x24, 0x9E, 0x52, 0x02, 0x8B, 0x00, 0xA3, 0x28, 0x9E, 0x52, 0x02, 0x8B, 0x19,
    0x8B, 0xC2, 0x33, 0xED, 0x3B, 0xC3, 0x75, 0x06, 0x33, 0xC0, 0x3B, 0xC5, 0x74, 0x0C, 0xA1, 0x24,
    0x9E, 0x52, 0x02, 0x8B, 0x00, 0xA3, 0x28, 0x9E, 0x52, 0x02, 0x8B, 0x44, 0x24, 0x1C, 0x50, 0x52,
    0x51, 0x8B, 0x49, 0x3C, 0x51, 0xE8, 0xB6, 0x5A, 0xFF, 0xFF, 0x8B, 0x4C, 0x24, 0x18, 0x39, 0x71,
    0x10, 0x75, 0x16, 0x8B, 0x46, 0x04, 0x3B, 0xC6, 0x75, 0x0C, 0x33, 0xDB, 0x89, 0x5E, 0x04, 0x89,
    0x1E, 0x89, 0x59, 0x10, 0xEB, 0x21, 0x89, 0x41, 0x10, 0x8B, 0x06, 0x33, 0xDB, 0x3B, 0xC3, 0x74,
    0x06, 0x8B, 0x56, 0x04, 0x89, 0x50, 0x04, 0x8B, 0x46, 0x04, 0x3B, 0xC3, 0x74, 0x04, 0x8B, 0x16,
    0x89, 0x10, 0x89, 0x5E, 0x04, 0x89, 0x1E, 0xA1, 0x20, 0xA0, 0x52, 0x02, 0x3B, 0xC3, 0x89, 0x5E,
    0x10, 0x89, 0x5E, 0x14, 0x75, 0x19, 0x83, 0x05, 0x24, 0xA0, 0x52, 0x02, 0x01, 0x89, 0x76, 0x04,
    0x89, 0x36, 0x89, 0x35, 0x20, 0xA0, 0x52, 0x02, 0x8B, 0xF7, 0xE9, 0x41, 0xFF, 0xFF, 0xFF, 0x8B,
    0x10, 0x83, 0x05, 0x24, 0xA0, 0x52, 0x02, 0x01, 0x89, 0x16, 0x89, 0x46, 0x04, 0x8B, 0x10, 0x89,
    0x72, 0x04, 0x89, 0x30, 0x8B, 0xF7, 0xE9, 0x25, 0xFF, 0xFF, 0xFF, 0x5F, 0x5E, 0x5D, 0x5B, 0x59,
    0xC3,
];
const B_A7D400: [u8; 70] = [
    0xE8, 0x3B, 0xB6, 0x00, 0x00, 0xA1, 0x78, 0x12, 0x77, 0x02, 0x8B, 0x50, 0x1C, 0x6A, 0x00, 0x6A,
    0x78, 0xB9, 0x78, 0x12, 0x77, 0x02, 0xC7, 0x05, 0x90, 0xB8, 0xF9, 0x02, 0x0A, 0x00, 0x00, 0x00,
    0xC7, 0x05, 0xA0, 0xB8, 0xF9, 0x02, 0x30, 0xCF, 0xA7, 0x00, 0xFF, 0xD2, 0xB9, 0x8C, 0xB8, 0xF9,
    0x02, 0xA3, 0x94, 0xB8, 0xF9, 0x02, 0xE8, 0xE5, 0x59, 0xFF, 0xFF, 0xC7, 0x05, 0xF0, 0x9F, 0x52,
    0x02, 0x00, 0x00, 0x00, 0x00, 0xC3,
];
const B_78C8E0: [u8; 81] = [
    0x8B, 0x0D, 0x90, 0x84, 0x52, 0x02, 0x33, 0xC0, 0x85, 0xC9, 0x76, 0x14, 0x8D, 0x64, 0x24, 0x00,
    0x39, 0x14, 0x85, 0x8C, 0xAC, 0xF8, 0x01, 0x74, 0x37, 0x83, 0xC0, 0x01, 0x3B, 0xC1, 0x72, 0xF0,
    0x83, 0x7A, 0x14, 0x00, 0x75, 0x07, 0x83, 0x05, 0x94, 0x84, 0x52, 0x02, 0x01, 0x83, 0x3D, 0xF0,
    0x3E, 0x9E, 0x02, 0x01, 0x74, 0x0A, 0xC7, 0x05, 0xF0, 0x3E, 0x9E, 0x02, 0x04, 0x00, 0x00, 0x00,
    0x89, 0x14, 0x8D, 0x8C, 0xAC, 0xF8, 0x01, 0x83, 0xC1, 0x01, 0x89, 0x0D, 0x90, 0x84, 0x52, 0x02,
    0xC3,
];
const B_79D620: [u8; 19] = [
    0x51, 0xE8, 0x1A, 0xF7, 0xFF, 0xFF, 0x85, 0xC0, 0x74, 0x05, 0x8B, 0x40, 0x20, 0x59, 0xC3, 0x33,
    0xC0, 0x59, 0xC3,
];
const B_7EC280: [u8; 34] = [
    0x80, 0x3D, 0xDF, 0x8A, 0x52, 0x02, 0x01, 0x74, 0x18, 0xA1, 0x7C, 0xCF, 0xE8, 0x00, 0x83, 0xF8,
    0x0D, 0x74, 0x0E, 0x83, 0xF8, 0x0B, 0x74, 0x09, 0x8B, 0x44, 0x24, 0x04, 0xA3, 0x7C, 0xCF, 0xE8,
    0x00, 0xC3,
];
const B_830990: [u8; 83] = [
    0x80, 0x3D, 0x31, 0x22, 0xEB, 0x00, 0x00, 0x75, 0x49, 0x80, 0x3D, 0x9F, 0x7B, 0x52, 0x02, 0x00,
    0x8B, 0x54, 0x24, 0x04, 0xC6, 0x05, 0x30, 0x22, 0xEB, 0x00, 0x01, 0x88, 0x0D, 0xD0, 0x22, 0xEB,
    0x00, 0xC6, 0x05, 0xD1, 0x22, 0xEB, 0x00, 0xFF, 0x89, 0x15, 0xD4, 0x22, 0xEB, 0x00, 0xC7, 0x05,
    0xD8, 0x22, 0xEB, 0x00, 0x02, 0x00, 0x00, 0x00, 0xA3, 0xC8, 0x22, 0xEB, 0x00, 0x74, 0x0A, 0x25,
    0xFF, 0xEB, 0xFF, 0xFF, 0xA3, 0xC8, 0x22, 0xEB, 0x00, 0x8B, 0x44, 0x24, 0x08, 0xA3, 0xCC, 0x22,
    0xEB, 0x00, 0xC3,
];
const B_919F70: [u8; 78] = [
    0x53, 0x8B, 0x1D, 0xD4, 0xFB, 0xF6, 0x00, 0x55, 0x56, 0x33, 0xF6, 0x85, 0xDB, 0x7E, 0x2F, 0x90,
    0x8B, 0x04, 0xB5, 0x98, 0x0B, 0xF7, 0x00, 0x8B, 0x90, 0x18, 0x01, 0x00, 0x00, 0x3B, 0xFA, 0x72,
    0x16, 0x8B, 0x88, 0x14, 0x01, 0x00, 0x00, 0x8D, 0x2C, 0xCD, 0x00, 0x00, 0x00, 0x00, 0x2B, 0xE9,
    0x8D, 0x0C, 0xAA, 0x3B, 0xF9, 0x72, 0x0F, 0x83, 0xC6, 0x01, 0x3B, 0xF3, 0x7C, 0xD2, 0x5E, 0x5D,
    0x66, 0x0D, 0xFF, 0xFF, 0x5B, 0xC3, 0x66, 0x8B, 0x40, 0x08, 0x5E, 0x5D, 0x5B, 0xC3,
];
const B_9F7AF0: [u8; 71] = [
    0x53, 0x55, 0x33, 0xED, 0x39, 0xAF, 0x14, 0x01, 0x00, 0x00, 0x56, 0x7E, 0x2E, 0x33, 0xDB, 0x90,
    0x8B, 0xB7, 0x18, 0x01, 0x00, 0x00, 0x8B, 0x04, 0x1E, 0x8B, 0x4C, 0x24, 0x10, 0x03, 0xF3, 0x50,
    0x51, 0xE8, 0x1A, 0x15, 0x2A, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x14, 0x83, 0xC5, 0x01,
    0x83, 0xC3, 0x1C, 0x3B, 0xAF, 0x14, 0x01, 0x00, 0x00, 0x7C, 0xD5, 0x5E, 0x5D, 0x33, 0xC0, 0x5B,
    0xC3, 0x8B, 0xC6, 0x5E, 0x5D, 0x5B, 0xC3,
];
const B_7ED8C0: [u8; 42] = [
    0x56, 0x8B, 0xF0, 0x66, 0x83, 0x3E, 0x00, 0x74, 0x1F, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00,
    0x0F, 0xB7, 0x06, 0x50, 0xE8, 0x67, 0xFF, 0xFF, 0xFF, 0x66, 0x89, 0x06, 0x83, 0xC6, 0x02, 0x83,
    0xC4, 0x04, 0x66, 0x83, 0x3E, 0x00, 0x75, 0xE8, 0x5E, 0xC3,
];
const B_A942B0: [u8; 79] = [
    0x85, 0xF6, 0x74, 0x48, 0x85, 0xFF, 0x74, 0x44, 0xE8, 0x83, 0xF8, 0xFF, 0xFF, 0x85, 0xC0, 0x74,
    0x3B, 0xC7, 0x40, 0x08, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x4F, 0x44, 0x89, 0x48, 0x0C, 0x8B, 0x4E,
    0x08, 0x85, 0xC9, 0x75, 0x0B, 0x89, 0x00, 0x89, 0x40, 0x04, 0x89, 0x46, 0x08, 0xB0, 0x01, 0xC3,
    0x8B, 0x51, 0x04, 0x89, 0x50, 0x04, 0x8B, 0x4E, 0x08, 0x89, 0x08, 0x8B, 0x56, 0x08, 0x8B, 0x4A,
    0x04, 0x89, 0x01, 0x8B, 0x56, 0x08, 0x89, 0x42, 0x04, 0xB0, 0x01, 0xC3, 0x32, 0xC0, 0xC3,
];
const B_A94350: [u8; 79] = [
    0x85, 0xF6, 0x74, 0x48, 0x85, 0xFF, 0x74, 0x44, 0xE8, 0xE3, 0xF7, 0xFF, 0xFF, 0x85, 0xC0, 0x74,
    0x3B, 0xC7, 0x40, 0x08, 0x04, 0x00, 0x00, 0x00, 0x8B, 0x4F, 0x0C, 0x89, 0x48, 0x0C, 0x8B, 0x4E,
    0x08, 0x85, 0xC9, 0x75, 0x0B, 0x89, 0x00, 0x89, 0x40, 0x04, 0x89, 0x46, 0x08, 0xB0, 0x01, 0xC3,
    0x8B, 0x51, 0x04, 0x89, 0x50, 0x04, 0x8B, 0x4E, 0x08, 0x89, 0x08, 0x8B, 0x56, 0x08, 0x8B, 0x4A,
    0x04, 0x89, 0x01, 0x8B, 0x56, 0x08, 0x89, 0x42, 0x04, 0xB0, 0x01, 0xC3, 0x32, 0xC0, 0xC3,
];
const B_A798C0: [u8; 26] = [
    0x8B, 0x54, 0x24, 0x0C, 0x50, 0x8B, 0x44, 0x24, 0x0C, 0x51, 0x8B, 0x4C, 0x24, 0x0C, 0x52, 0x50,
    0x51, 0xE8, 0x6A, 0xDC, 0xFF, 0xFF, 0x83, 0xC4, 0x14, 0xC3,
];
const B_B874E0: [u8; 88] = [
    0x53, 0x33, 0xDB, 0x39, 0x1D, 0xA0, 0xA1, 0x52, 0x02, 0x76, 0x4B, 0x56, 0x57, 0xBF, 0xB4, 0xB9,
    0x2E, 0x02, 0x8B, 0x77, 0xFC, 0x56, 0x68, 0xC8, 0x5C, 0xEC, 0x00, 0xE8, 0x60, 0xFC, 0x07, 0x00,
    0x0F, 0xB7, 0xC0, 0x66, 0x3D, 0xFF, 0xFF, 0x75, 0x0E, 0x56, 0x68, 0x38, 0x5D, 0xEC, 0x00, 0xE8,
    0x4C, 0xFC, 0x07, 0x00, 0x0F, 0xB7, 0xC0, 0x0F, 0xBF, 0xC0, 0x83, 0xF8, 0xFF, 0x75, 0x05, 0xA1,
    0x4C, 0x31, 0xE8, 0x00, 0x89, 0x07, 0x83, 0xC3, 0x01, 0x83, 0xC7, 0x0C, 0x3B, 0x1D, 0xA0, 0xA1,
    0x52, 0x02, 0x72, 0xBE, 0x5F, 0x5E, 0x5B, 0xC3,
];
const B_B8B7E0: [u8; 115] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x55, 0x8B, 0x6C, 0x24, 0x14, 0x56, 0x33, 0xF6, 0x85, 0xED, 0x57,
    0x74, 0x0E, 0x8B, 0x45, 0x00, 0x83, 0xF8, 0x10, 0x7D, 0x06, 0x85, 0xC0, 0x7C, 0x02, 0x8B, 0xF0,
    0x3B, 0xB3, 0x50, 0x04, 0x00, 0x00, 0x7D, 0x2D, 0x8B, 0xC6, 0xC1, 0xE0, 0x06, 0x8D, 0x7C, 0x18,
    0x50, 0x8B, 0x44, 0x24, 0x18, 0x85, 0xC0, 0x74, 0x25, 0x57, 0x50, 0xE8, 0x10, 0xD8, 0x10, 0x00,
    0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x17, 0x83, 0xC6, 0x01, 0x83, 0xC7, 0x40, 0x3B, 0xB3, 0x50,
    0x04, 0x00, 0x00, 0x7C, 0xDC, 0x5F, 0x5E, 0x5D, 0x33, 0xC0, 0x5B, 0xC2, 0x0C, 0x00, 0x85, 0xED,
    0x74, 0x03, 0x89, 0x75, 0x00, 0xC1, 0xE6, 0x06, 0x5F, 0x8D, 0x44, 0x1E, 0x70, 0x5E, 0x5D, 0x5B,
    0xC2, 0x0C, 0x00,
];
const B_BDD130: [u8; 109] = [
    0x8B, 0x06, 0x85, 0xC0, 0x8B, 0x15, 0xAC, 0x43, 0xE8, 0x00, 0x7D, 0x07, 0xB8, 0x00, 0xD2, 0x49,
    0x6B, 0xEB, 0x2D, 0x3B, 0xC2, 0x7E, 0x10, 0x2B, 0xC2, 0x3D, 0x00, 0xE9, 0xA4, 0x35, 0x7E, 0x20,
    0x05, 0x00, 0x2E, 0xB6, 0x94, 0xEB, 0x19, 0x8B, 0xCA, 0x2B, 0xC8, 0x81, 0xF9, 0x00, 0xE9, 0xA4,
    0x35, 0x7E, 0x09, 0x2B, 0xC2, 0x05, 0x00, 0xD2, 0x49, 0x6B, 0xEB, 0x04, 0xF7, 0xD9, 0x8B, 0xC1,
    0x8B, 0x4C, 0x24, 0x04, 0x03, 0xC1, 0x78, 0x15, 0x03, 0xC2, 0x3D, 0x00, 0xD2, 0x49, 0x6B, 0x89,
    0x06, 0x7E, 0x17, 0x05, 0x00, 0x2E, 0xB6, 0x94, 0x89, 0x06, 0xC2, 0x04, 0x00, 0x03, 0xC2, 0x89,
    0x06, 0x79, 0x07, 0x05, 0x00, 0xD2, 0x49, 0x6B, 0x89, 0x06, 0xC2, 0x04, 0x00,
];
const B_C15EB0: [u8; 52] = [
    0xA1, 0xCC, 0xA5, 0x52, 0x02, 0x83, 0xF8, 0x06, 0x7D, 0x26, 0x83, 0xFA, 0xFF, 0x7C, 0x21, 0x8B,
    0xC8, 0x89, 0x14, 0xC5, 0x3C, 0xF2, 0x34, 0x02, 0xF3, 0x0F, 0x11, 0x04, 0xC5, 0x38, 0xF2, 0x34,
    0x02, 0x83, 0xC0, 0x01, 0xA3, 0xCC, 0xA5, 0x52, 0x02, 0x8D, 0x81, 0x01, 0x00, 0x00, 0x80, 0xC3,
    0x83, 0xC8, 0xFF, 0xC3,
];
const B_A7D930: [u8; 72] = [
    0xA1, 0x20, 0xA0, 0x52, 0x02, 0x8B, 0x50, 0x04, 0x56, 0x33, 0xF6, 0x3B, 0xD0, 0x75, 0x08, 0x89,
    0x35, 0x20, 0xA0, 0x52, 0x02, 0xEB, 0x1A, 0x8B, 0x08, 0x3B, 0xCE, 0x89, 0x15, 0x20, 0xA0, 0x52,
    0x02, 0x74, 0x03, 0x89, 0x51, 0x04, 0x8B, 0x48, 0x04, 0x3B, 0xCE, 0x74, 0x04, 0x8B, 0x10, 0x89,
    0x11, 0x83, 0x2D, 0x24, 0xA0, 0x52, 0x02, 0x01, 0x89, 0x30, 0x89, 0x70, 0x04, 0x89, 0x70, 0x10,
    0x89, 0x70, 0x14, 0x89, 0x70, 0x30, 0x5E, 0xC3,
];
const B_A7DC30: [u8; 152] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x8B, 0x43, 0x0C, 0x55, 0x56, 0x57, 0x8B, 0x3D, 0x20, 0xA0, 0x52,
    0x02, 0x33, 0xED, 0x3B, 0xC5, 0x74, 0x76, 0x8B, 0x50, 0x04, 0x8B, 0x73, 0x0C, 0x8B, 0xCA, 0x2B,
    0xCE, 0xF7, 0xD9, 0x1B, 0xC9, 0x23, 0xCA, 0x3B, 0xF0, 0x75, 0x11, 0x3B, 0xD0, 0x75, 0x0A, 0x89,
    0x68, 0x04, 0x89, 0x28, 0x89, 0x6B, 0x0C, 0xEB, 0x1F, 0x89, 0x53, 0x0C, 0x8B, 0x10, 0x3B, 0xD5,
    0x74, 0x06, 0x8B, 0x70, 0x04, 0x89, 0x72, 0x04, 0x8B, 0x50, 0x04, 0x3B, 0xD5, 0x74, 0x04, 0x8B,
    0x30, 0x89, 0x32, 0x89, 0x68, 0x04, 0x89, 0x28, 0x3B, 0xFD, 0x89, 0x68, 0x10, 0x89, 0x68, 0x14,
    0x75, 0x12, 0x83, 0x05, 0x24, 0xA0, 0x52, 0x02, 0x01, 0x89, 0x40, 0x04, 0x89, 0x00, 0x8B, 0xF8,
    0x8B, 0xC1, 0xEB, 0x9F, 0x8B, 0x17, 0x83, 0x05, 0x24, 0xA0, 0x52, 0x02, 0x01, 0x89, 0x10, 0x89,
    0x78, 0x04, 0x8B, 0x17, 0x89, 0x42, 0x04, 0x89, 0x07, 0x8B, 0xC1, 0xEB, 0x86, 0x89, 0x3D, 0x20,
    0xA0, 0x52, 0x02, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3,
];
const B_BF2860: [u8; 111] = [
    0x53, 0x57, 0x8B, 0xF8, 0x8D, 0x50, 0x01, 0x8A, 0x08, 0x83, 0xC0, 0x01, 0x84, 0xC9, 0x75, 0xF7,
    0x8B, 0x5C, 0x24, 0x10, 0x2B, 0xC2, 0x83, 0xC3, 0xFF, 0x3B, 0xD8, 0x72, 0x12, 0x8B, 0xC7, 0x8D,
    0x50, 0x01, 0x8A, 0x08, 0x83, 0xC0, 0x01, 0x84, 0xC9, 0x75, 0xF7, 0x2B, 0xC2, 0x8B, 0xD8, 0x85,
    0xDB, 0x76, 0x31, 0x55, 0x56, 0x8B, 0x74, 0x24, 0x14, 0x2B, 0xFE, 0x8B, 0xEB, 0x8D, 0x49, 0x00,
    0x0F, 0xBE, 0x04, 0x37, 0x50, 0xE8, 0xD3, 0xA4, 0x0A, 0x00, 0x88, 0x06, 0x83, 0xC4, 0x04, 0x83,
    0xC6, 0x01, 0x83, 0xED, 0x01, 0x75, 0xE9, 0x8B, 0x4C, 0x24, 0x14, 0x5E, 0x5D, 0x5F, 0xC6, 0x04,
    0x0B, 0x00, 0x5B, 0xC3, 0x8B, 0x54, 0x24, 0x0C, 0x5F, 0xC6, 0x04, 0x13, 0x00, 0x5B, 0xC3,
];
const B_BF2820: [u8; 62] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x8B, 0xC3, 0x57, 0x8D, 0x50, 0x01, 0x8D, 0x64, 0x24, 0x00,
    0x8A, 0x08, 0x83, 0xC0, 0x01, 0x84, 0xC9, 0x75, 0xF7, 0x2B, 0xC2, 0x8B, 0xF8, 0x33, 0xF6, 0x85,
    0xFF, 0x7E, 0x17, 0x0F, 0xBE, 0x04, 0x1E, 0x50, 0xE8, 0xBF, 0x85, 0x0A, 0x00, 0x88, 0x04, 0x1E,
    0x83, 0xC6, 0x01, 0x83, 0xC4, 0x04, 0x3B, 0xF7, 0x7C, 0xE9, 0x5F, 0x5E, 0x5B, 0xC3,
];
const B_C06E90: [u8; 78] = [
    0x53, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x56, 0x8B, 0xF0, 0x33, 0xDB, 0x39, 0x5E, 0x54, 0x57, 0x8B,
    0x7E, 0x38, 0x7E, 0x2D, 0x8B, 0xC5, 0x8B, 0xCF, 0xE8, 0x63, 0xBE, 0xFE, 0xFF, 0x85, 0xC0, 0x8B,
    0xC7, 0x74, 0x24, 0x8D, 0x50, 0x02, 0x66, 0x8B, 0x08, 0x83, 0xC0, 0x02, 0x66, 0x85, 0xC9, 0x75,
    0xF5, 0x2B, 0xC2, 0xD1, 0xF8, 0x83, 0xC3, 0x01, 0x3B, 0x5E, 0x54, 0x8D, 0x7C, 0x47, 0x02, 0x7C,
    0xD3, 0x55, 0xE8, 0x39, 0xFF, 0xFF, 0xFF, 0x5F, 0x5E, 0x5D, 0x5B, 0xC2, 0x04, 0x00,
];
const B_4AE640: [u8; 68] = [
    0x56, 0x8B, 0x32, 0x8D, 0x0C, 0x06, 0x89, 0x8A, 0xB0, 0x01, 0x00, 0x00, 0x03, 0x41, 0x08, 0x57,
    0x8B, 0xC8, 0x81, 0xE1, 0x0F, 0x00, 0x00, 0x80, 0x79, 0x05, 0x49, 0x83, 0xC9, 0xF0, 0x41, 0x75,
    0x0F, 0x33, 0xFF, 0x03, 0xF7, 0x03, 0xF0, 0x5F, 0x89, 0xB2, 0xB4, 0x01, 0x00, 0x00, 0x5E, 0xC3,
    0xBF, 0x10, 0x00, 0x00, 0x00, 0x2B, 0xF9, 0x03, 0xF7, 0x03, 0xF0, 0x5F, 0x89, 0xB2, 0xB4, 0x01,
    0x00, 0x00, 0x5E, 0xC3,
];
const B_4AEF00: [u8; 83] = [
    0x57, 0x8B, 0xF8, 0x25, 0x0F, 0x00, 0x00, 0x80, 0x79, 0x05, 0x48, 0x83, 0xC8, 0xF0, 0x40, 0x75,
    0x04, 0x33, 0xC9, 0xEB, 0x07, 0xB9, 0x10, 0x00, 0x00, 0x00, 0x2B, 0xC8, 0x8B, 0x46, 0x48, 0x03,
    0xC0, 0x03, 0xC0, 0x03, 0xC0, 0x8B, 0xD0, 0x03, 0xF9, 0x83, 0xE2, 0x0F, 0x75, 0x10, 0x8B, 0x16,
    0x03, 0xD7, 0x33, 0xC9, 0x8B, 0xC8, 0x89, 0x56, 0x58, 0x89, 0x4E, 0x54, 0x5F, 0xC3, 0xB9, 0x10,
    0x00, 0x00, 0x00, 0x2B, 0xCA, 0x8B, 0x16, 0x03, 0xD7, 0x03, 0xC8, 0x89, 0x56, 0x58, 0x89, 0x4E,
    0x54, 0x5F, 0xC3,
];
const B_4AEB10: [u8; 101] = [
    0x53, 0x56, 0x8B, 0x30, 0x8B, 0x14, 0x0E, 0x33, 0xDB, 0x83, 0xC1, 0x04, 0x3B, 0xD3, 0x89, 0x90,
    0x04, 0x02, 0x00, 0x00, 0x7E, 0x46, 0x03, 0xF1, 0x89, 0xB0, 0x08, 0x02, 0x00, 0x00, 0x8B, 0xF2,
    0xC1, 0xE6, 0x04, 0x57, 0x03, 0xCE, 0x33, 0xFF, 0x3B, 0xD3, 0x7E, 0x2C, 0x55, 0x8D, 0x49, 0x00,
    0x8B, 0x90, 0x08, 0x02, 0x00, 0x00, 0x8B, 0x28, 0x8B, 0x74, 0x1A, 0x08, 0x03, 0xD3, 0x03, 0xE9,
    0x89, 0x6A, 0x0C, 0x83, 0xC7, 0x01, 0x8D, 0x14, 0xB6, 0x83, 0xC3, 0x10, 0x3B, 0xB8, 0x04, 0x02,
    0x00, 0x00, 0x8D, 0x0C, 0x91, 0x7C, 0xD9, 0x5D, 0x5F, 0x5E, 0x5B, 0xC3, 0x5E, 0x89, 0x98, 0x08,
    0x02, 0x00, 0x00, 0x5B, 0xC3,
];
const B_4AE590: [u8; 135] = [
    0x8B, 0x11, 0x53, 0x55, 0x56, 0x8B, 0x34, 0x02, 0x33, 0xDB, 0x83, 0xC0, 0x04, 0x3B, 0xF3, 0x57,
    0x89, 0xB1, 0x88, 0x01, 0x00, 0x00, 0x7E, 0x54, 0x8D, 0x3C, 0x02, 0x89, 0xB9, 0x8C, 0x01, 0x00,
    0x00, 0x8B, 0xFE, 0x6B, 0xFF, 0x54, 0x03, 0xC7, 0x8B, 0x3C, 0x02, 0x83, 0xC0, 0x04, 0x8D, 0x2C,
    0x02, 0x03, 0xC7, 0x33, 0xFF, 0x3B, 0xF3, 0x7E, 0x39, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00,
    0x8B, 0x91, 0x8C, 0x01, 0x00, 0x00, 0x8B, 0x34, 0x1A, 0x03, 0xD3, 0x83, 0xFE, 0xFF, 0x75, 0x08,
    0xC7, 0x02, 0x00, 0x00, 0x00, 0x00, 0xEB, 0x04, 0x03, 0xF5, 0x89, 0x32, 0x83, 0xC7, 0x01, 0x83,
    0xC3, 0x54, 0x3B, 0xB9, 0x88, 0x01, 0x00, 0x00, 0x7C, 0xD6, 0xEB, 0x06, 0x89, 0x99, 0x8C, 0x01,
    0x00, 0x00, 0x83, 0x79, 0x04, 0x78, 0x5F, 0x5E, 0x5D, 0x5B, 0x7C, 0x0A, 0x8B, 0x11, 0x03, 0xD0,
    0x89, 0x91, 0x90, 0x01, 0x00, 0x00, 0xC3,
];
const B_4AE460: [u8; 165] = [
    0x8B, 0x07, 0x56, 0x8D, 0x74, 0x10, 0x04, 0x8B, 0x06, 0x83, 0xC6, 0x04, 0x85, 0xC0, 0x89, 0x87,
    0x64, 0x01, 0x00, 0x00, 0x7E, 0x27, 0x83, 0x7F, 0x04, 0x78, 0x7D, 0x16, 0x8B, 0x11, 0x8B, 0x52,
    0x1C, 0x03, 0xC0, 0x6A, 0x04, 0x03, 0xC0, 0x50, 0xFF, 0xD2, 0x89, 0x87, 0x68, 0x01, 0x00, 0x00,
    0xEB, 0x1F, 0x89, 0xB7, 0x68, 0x01, 0x00, 0x00, 0x8D, 0x34, 0x86, 0xEB, 0x14, 0xC7, 0x87, 0x64,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x87, 0x68, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x33, 0xD2, 0x39, 0x97, 0x64, 0x01, 0x00, 0x00, 0x7E, 0x48, 0xEB, 0x03, 0x8D, 0x49, 0x00,
    0x8B, 0xCE, 0x83, 0xE1, 0x03, 0x75, 0x04, 0x33, 0xC0, 0xEB, 0x07, 0xB8, 0x04, 0x00, 0x00, 0x00,
    0x2B, 0xC1, 0x03, 0xF0, 0x8B, 0xC6, 0x8B, 0x08, 0x83, 0xC6, 0x10, 0xC1, 0xE1, 0x04, 0x89, 0x70,
    0x08, 0x03, 0xF1, 0x8B, 0x48, 0x04, 0x89, 0x70, 0x0C, 0x8D, 0x0C, 0x49, 0x8D, 0x34, 0x4E, 0x8B,
    0x8F, 0x68, 0x01, 0x00, 0x00, 0x89, 0x04, 0x91, 0x83, 0xC2, 0x01, 0x3B, 0x97, 0x64, 0x01, 0x00,
    0x00, 0x7C, 0xBD, 0x5E, 0xC3,
];
const B_7A1B10: [u8; 206] = [
    0x83, 0xFF, 0x08, 0x53, 0x8B, 0x5C, 0x24, 0x08, 0x0F, 0x8D, 0xBE, 0x00, 0x00, 0x00, 0x55, 0x33,
    0xED, 0x3B, 0xDD, 0x0F, 0x84, 0xB2, 0x00, 0x00, 0x00, 0x56, 0x8B, 0x34, 0xBD, 0x30, 0x10, 0xF9,
    0x01, 0x8B, 0xC6, 0x3B, 0xC5, 0x0F, 0x84, 0x9F, 0x00, 0x00, 0x00, 0x8B, 0x50, 0x04, 0x8B, 0xCA,
    0x2B, 0xCE, 0xF7, 0xD9, 0x1B, 0xC9, 0x23, 0xCA, 0x3B, 0x58, 0x08, 0x74, 0x04, 0x8B, 0xC1, 0xEB,
    0xE2, 0x3B, 0xF0, 0x75, 0x1B, 0x8B, 0xCA, 0x3B, 0xC8, 0x75, 0x0E, 0x89, 0x68, 0x04, 0x89, 0x28,
    0x89, 0x2C, 0xBD, 0x30, 0x10, 0xF9, 0x01, 0xEB, 0x23, 0x89, 0x0C, 0xBD, 0x30, 0x10, 0xF9, 0x01,
    0x8B, 0x08, 0x3B, 0xCD, 0x74, 0x06, 0x8B, 0x50, 0x04, 0x89, 0x51, 0x04, 0x8B, 0x48, 0x04, 0x3B,
    0xCD, 0x74, 0x04, 0x8B, 0x10, 0x89, 0x11, 0x89, 0x68, 0x04, 0x89, 0x28, 0x8B, 0x0C, 0xBD, 0x10,
    0x10, 0xF9, 0x01, 0x3B, 0xCD, 0x75, 0x0E, 0x89, 0x40, 0x04, 0x89, 0x00, 0x89, 0x04, 0xBD, 0x10,
    0x10, 0xF9, 0x01, 0xEB, 0x23, 0x8B, 0x09, 0x89, 0x08, 0x8B, 0x14, 0xBD, 0x10, 0x10, 0xF9, 0x01,
    0x89, 0x50, 0x04, 0x8B, 0x0C, 0xBD, 0x10, 0x10, 0xF9, 0x01, 0x8B, 0x11, 0x89, 0x42, 0x04, 0x8B,
    0x0C, 0xBD, 0x10, 0x10, 0xF9, 0x01, 0x89, 0x01, 0x83, 0xC9, 0xFF, 0x89, 0x58, 0x08, 0x89, 0x48,
    0x0C, 0x89, 0x68, 0x10, 0x89, 0x48, 0x20, 0x89, 0x68, 0x1C, 0x5E, 0x5D, 0x5B, 0xC3,
];
const B_6052E0: [u8; 152] = [
    0x80, 0x3D, 0x90, 0x78, 0x52, 0x02, 0x00, 0x53, 0x8B, 0x5C, 0x24, 0x08, 0x55, 0x8B, 0x6C, 0x24,
    0x10, 0x57, 0x8B, 0xF9, 0x75, 0x7E, 0x83, 0xFF, 0x09, 0x7E, 0x05, 0xBF, 0x09, 0x00, 0x00, 0x00,
    0x56, 0x8B, 0x33, 0x83, 0xFE, 0xFF, 0x75, 0x27, 0x85, 0xFF, 0x7E, 0x64, 0x57, 0x50, 0xE8, 0xAD,
    0x59, 0x19, 0x00, 0x83, 0xC4, 0x08, 0x8B, 0xF0, 0x89, 0x03, 0xE8, 0xF1, 0x54, 0x19, 0x00, 0x85,
    0xC0, 0x74, 0x4D, 0x5E, 0xC6, 0x40, 0x78, 0x01, 0x89, 0x7D, 0x00, 0x5F, 0x5D, 0x5B, 0xC3, 0x85,
    0xFF, 0x75, 0x26, 0xE8, 0xD8, 0x54, 0x19, 0x00, 0x85, 0xC0, 0x74, 0x0F, 0xC6, 0x40, 0x04, 0x00,
    0x8B, 0x80, 0xA4, 0x00, 0x00, 0x00, 0xE8, 0xD5, 0x58, 0x19, 0x00, 0x5E, 0xC7, 0x03, 0xFF, 0xFF,
    0xFF, 0xFF, 0x89, 0x7D, 0x00, 0x5F, 0x5D, 0x5B, 0xC3, 0x3B, 0x7D, 0x00, 0x74, 0x12, 0xE8, 0xAD,
    0x54, 0x19, 0x00, 0x85, 0xC0, 0x74, 0x09, 0x8B, 0xD7, 0x8B, 0xC8, 0xE8, 0xA0, 0x51, 0x19, 0x00,
    0x89, 0x7D, 0x00, 0x5E, 0x5F, 0x5D, 0x5B, 0xC3,
];
const B_7E8DB0: [u8; 119] = [
    0x80, 0x3D, 0x5B, 0x7D, 0xE9, 0x00, 0x00, 0x56, 0x75, 0x59, 0x57, 0xB8, 0x78, 0xFC, 0xEA, 0x00,
    0xE8, 0x1B, 0xFF, 0xFF, 0xFF, 0xBF, 0x14, 0x32, 0xE2, 0x00, 0xBE, 0x28, 0x32, 0xE2, 0x00, 0xE8,
    0xFC, 0xBC, 0x00, 0x00, 0x8B, 0x0D, 0xE8, 0xFF, 0xEA, 0x00, 0x83, 0xF9, 0x48, 0x5F, 0x7D, 0x45,
    0x8B, 0x15, 0x18, 0xC1, 0xEA, 0x00, 0x89, 0x04, 0x8D, 0x88, 0xFC, 0xEA, 0x00, 0xA1, 0xE8, 0xFF,
    0xEA, 0x00, 0xC7, 0x04, 0x85, 0xA8, 0xFD, 0xEA, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x8B, 0x0D, 0xE8,
    0xFF, 0xEA, 0x00, 0x89, 0x14, 0x8D, 0xC8, 0xFE, 0xEA, 0x00, 0x83, 0x05, 0xE8, 0xFF, 0xEA, 0x00,
    0x01, 0x5E, 0xC3, 0x0F, 0xB6, 0x05, 0x5A, 0x7D, 0xE9, 0x00, 0x50, 0xBE, 0x78, 0xFC, 0xEA, 0x00,
    0xE8, 0xFB, 0x24, 0x00, 0x00, 0x5E, 0xC3,
];
const B_A79030: [u8; 77] = [
    0x56, 0x33, 0xC0, 0x57, 0xB9, 0xD0, 0xB2, 0xF9, 0x02, 0xA3, 0x4C, 0x9E, 0x52, 0x02, 0xA3, 0x58,
    0x9E, 0x52, 0x02, 0xC7, 0x05, 0xF8, 0x80, 0xEB, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xE8, 0xCE, 0x9D,
    0xFF, 0xFF, 0xE8, 0x79, 0xE9, 0xFF, 0xFF, 0xBF, 0xE8, 0xB2, 0xF9, 0x02, 0xBE, 0x06, 0x00, 0x00,
    0x00, 0xF6, 0x87, 0xD0, 0x00, 0x00, 0x00, 0x04, 0x75, 0x05, 0xE8, 0xC1, 0xD9, 0xFF, 0xFF, 0x81,
    0xC7, 0xD4, 0x00, 0x00, 0x00, 0x83, 0xEE, 0x01, 0x75, 0xE7, 0x5F, 0x5E, 0xC3,
];
const B_9DF160: [u8; 77] = [
    0x51, 0x8B, 0x88, 0xD4, 0x00, 0x00, 0x00, 0x8B, 0x51, 0x08, 0x56, 0x8B, 0x72, 0x68, 0x57, 0x8B,
    0xC6, 0xE8, 0x5A, 0xA2, 0x09, 0x00, 0xE8, 0x05, 0x9F, 0x09, 0x00, 0x8B, 0xD6, 0xE8, 0x4E, 0xA5,
    0x09, 0x00, 0x3C, 0x01, 0x74, 0x23, 0x8B, 0x3D, 0xB8, 0x80, 0xDB, 0x00, 0x8D, 0x64, 0x24, 0x00,
    0xE8, 0x3B, 0xE5, 0x09, 0x00, 0x6A, 0x0A, 0xFF, 0xD7, 0xE8, 0xE2, 0x9E, 0x09, 0x00, 0x8B, 0xD6,
    0xE8, 0x2B, 0xA5, 0x09, 0x00, 0x3C, 0x01, 0x75, 0xE7, 0x5F, 0x5E, 0x59, 0xC3,
];
const B_79D700: [u8; 105] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x57, 0x8B, 0xF8, 0x8B, 0x03, 0x85, 0xC0, 0x74, 0x34, 0x8B, 0xC8,
    0x81, 0xE1, 0xFF, 0x1F, 0x00, 0x00, 0x83, 0xF9, 0x3C, 0x7D, 0x27, 0x8B, 0xD1, 0xC1, 0xE2, 0x04,
    0x2B, 0xD1, 0x39, 0x04, 0x95, 0x48, 0x6C, 0x9E, 0x02, 0x8D, 0x0C, 0x95, 0x28, 0x6C, 0x9E, 0x02,
    0x75, 0x10, 0x83, 0x79, 0x34, 0x03, 0x75, 0x1D, 0xB8, 0x04, 0x00, 0x00, 0x00, 0xE8, 0x6E, 0xFA,
    0xFF, 0xFF, 0x8B, 0xC6, 0xE8, 0xF7, 0xF5, 0xFF, 0xFF, 0x85, 0xC0, 0x74, 0x15, 0x8B, 0x40, 0x20,
    0x89, 0x03, 0x5F, 0x5B, 0xC3, 0x51, 0x8B, 0xC7, 0x8B, 0xCE, 0xE8, 0x61, 0xF6, 0xFF, 0xFF, 0x5F,
    0x5B, 0xC3, 0x33, 0xC0, 0x5F, 0x89, 0x03, 0x5B, 0xC3,
];
const B_A73240: [u8; 69] = [
    0x56, 0x8B, 0xF0, 0x83, 0xC6, 0x08, 0x56, 0xFF, 0x15, 0xCC, 0x80, 0xDB, 0x00, 0xA1, 0xC0, 0x80,
    0xEB, 0x00, 0x8B, 0x50, 0x08, 0xB9, 0xC0, 0x80, 0xEB, 0x00, 0xFF, 0xD2, 0x85, 0xC0, 0x74, 0x05,
    0x83, 0xC0, 0x08, 0x75, 0x0E, 0x8B, 0x0D, 0x24, 0x9E, 0x52, 0x02, 0x8B, 0x11, 0x89, 0x15, 0x28,
    0x9E, 0x52, 0x02, 0x8B, 0x4C, 0x24, 0x08, 0x56, 0x89, 0x41, 0x34, 0xFF, 0x15, 0xD0, 0x80, 0xDB,
    0x00, 0x5E, 0xC2, 0x04, 0x00,
];
const B_A738B0: [u8; 70] = [
    0x53, 0x8B, 0x1D, 0x24, 0x9E, 0x52, 0x02, 0x56, 0x57, 0x8B, 0x7C, 0x24, 0x14, 0x8B, 0xC7, 0x33,
    0xC9, 0x0B, 0xC1, 0x75, 0x07, 0x8B, 0x03, 0xA3, 0x28, 0x9E, 0x52, 0x02, 0x8B, 0x44, 0x24, 0x18,
    0x8B, 0x0F, 0x33, 0xD2, 0x33, 0xF6, 0x3B, 0xC1, 0x75, 0x04, 0x3B, 0xD6, 0x74, 0x08, 0x8B, 0x0B,
    0x89, 0x0D, 0x28, 0x9E, 0x52, 0x02, 0x8B, 0x54, 0x24, 0x10, 0x52, 0xE8, 0x60, 0xFF, 0xFF, 0xFF,
    0x5F, 0x5E, 0x5B, 0xC2, 0x0C, 0x00,
];
const B_4AE990: [u8; 131] = [
    0x8B, 0x10, 0x53, 0x56, 0x8B, 0x34, 0x0A, 0x83, 0xC1, 0x04, 0x89, 0xB0, 0xB8, 0x01, 0x00, 0x00,
    0x8D, 0x34, 0x0A, 0x57, 0x89, 0xB0, 0xBC, 0x01, 0x00, 0x00, 0x8B, 0xB0, 0xB8, 0x01, 0x00, 0x00,
    0x8B, 0xFE, 0x6B, 0xFF, 0x34, 0x03, 0xFA, 0x8D, 0x5C, 0x0F, 0x04, 0x33, 0xFF, 0x85, 0xF6, 0x7E,
    0x2C, 0x33, 0xF6, 0x8B, 0x88, 0xBC, 0x01, 0x00, 0x00, 0x8B, 0x14, 0x31, 0x03, 0xCE, 0x83, 0xFA,
    0xFF, 0x75, 0x08, 0xC7, 0x01, 0x00, 0x00, 0x00, 0x00, 0xEB, 0x04, 0x03, 0xD3, 0x89, 0x11, 0x83,
    0xC7, 0x01, 0x83, 0xC6, 0x34, 0x3B, 0xB8, 0xB8, 0x01, 0x00, 0x00, 0x7C, 0xD6, 0x80, 0x3D, 0x14,
    0x7D, 0x52, 0x02, 0x00, 0x5F, 0x5E, 0x5B, 0x74, 0x09, 0x80, 0x3D, 0xF7, 0x7C, 0x52, 0x02, 0x00,
    0x75, 0x09, 0x80, 0x3D, 0x15, 0x7D, 0x52, 0x02, 0x00, 0x74, 0x07, 0x50, 0xE8, 0x7F, 0x94, 0x21,
    0x00, 0x59, 0xC3,
];
const B_4AEA20: [u8; 141] = [
    0x8B, 0x16, 0x8B, 0x04, 0x0A, 0x53, 0x8B, 0xD8, 0x83, 0xC1, 0x04, 0x85, 0xDB, 0x89, 0x86, 0xC0,
    0x01, 0x00, 0x00, 0x75, 0x08, 0x89, 0x86, 0xC4, 0x01, 0x00, 0x00, 0x5B, 0xC3, 0x8D, 0x04, 0x0A,
    0x89, 0x86, 0xC4, 0x01, 0x00, 0x00, 0x8B, 0xC3, 0x69, 0xC0, 0x84, 0x00, 0x00, 0x00, 0x03, 0xC2,
    0x57, 0x03, 0xC1, 0x33, 0xFF, 0x85, 0xDB, 0x7E, 0x51, 0x33, 0xDB, 0xEB, 0x03, 0x8D, 0x49, 0x00,
    0x8B, 0xD0, 0x83, 0xE2, 0x03, 0x75, 0x04, 0x33, 0xC9, 0xEB, 0x07, 0xB9, 0x04, 0x00, 0x00, 0x00,
    0x2B, 0xCA, 0x03, 0xC1, 0x8B, 0xC8, 0x8B, 0x11, 0x83, 0xC0, 0x10, 0xC1, 0xE2, 0x04, 0x89, 0x41,
    0x08, 0x03, 0xC2, 0x8B, 0x51, 0x04, 0x89, 0x41, 0x0C, 0x8D, 0x14, 0x52, 0x8D, 0x04, 0x50, 0x8B,
    0x96, 0xC4, 0x01, 0x00, 0x00, 0x89, 0x4C, 0x1A, 0x1C, 0x83, 0xC7, 0x01, 0x81, 0xC3, 0x84, 0x00,
    0x00, 0x00, 0x3B, 0xBE, 0xC0, 0x01, 0x00, 0x00, 0x7C, 0xB6, 0x5F, 0x5B, 0xC3,
];
const B_4AE380: [u8; 224] = [
    0x8B, 0x16, 0x8B, 0x04, 0x0A, 0x83, 0xC1, 0x04, 0x85, 0xC0, 0x57, 0x89, 0x86, 0x58, 0x01, 0x00,
    0x00, 0x7E, 0x53, 0x03, 0xD1, 0x89, 0x96, 0x5C, 0x01, 0x00, 0x00, 0x8D, 0x14, 0x80, 0x33, 0xFF,
    0x85, 0xC0, 0x8D, 0x0C, 0xD1, 0x7E, 0x3F, 0x53, 0x33, 0xDB, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00,
    0x8B, 0x86, 0x5C, 0x01, 0x00, 0x00, 0x8B, 0x16, 0x03, 0xD1, 0x03, 0xC3, 0x89, 0x50, 0x04, 0x8B,
    0x10, 0x8D, 0x14, 0x52, 0x8D, 0x0C, 0x91, 0x8B, 0x16, 0x03, 0xD1, 0x89, 0x50, 0x0C, 0x8B, 0x40,
    0x08, 0x83, 0xC7, 0x01, 0x8D, 0x04, 0x40, 0x83, 0xC3, 0x28, 0x3B, 0xBE, 0x58, 0x01, 0x00, 0x00,
    0x8D, 0x0C, 0x81, 0x7C, 0xCB, 0x5B, 0x8B, 0xD1, 0x81, 0xE2, 0x0F, 0x00, 0x00, 0x80, 0x79, 0x05,
    0x4A, 0x83, 0xCA, 0xF0, 0x42, 0x75, 0x04, 0x33, 0xC0, 0xEB, 0x07, 0xB8, 0x10, 0x00, 0x00, 0x00,
    0x2B, 0xC2, 0x8B, 0x16, 0x03, 0xC8, 0x8B, 0x04, 0x0A, 0x83, 0xC1, 0x04, 0x85, 0xC0, 0x7E, 0x44,
    0x8B, 0xF9, 0x81, 0xE7, 0x0F, 0x00, 0x00, 0x80, 0x79, 0x05, 0x4F, 0x83, 0xCF, 0xF0, 0x47, 0x75,
    0x04, 0x33, 0xC0, 0xEB, 0x07, 0xB8, 0x10, 0x00, 0x00, 0x00, 0x2B, 0xC7, 0x03, 0xC2, 0x8B, 0x96,
    0x58, 0x01, 0x00, 0x00, 0x03, 0xC1, 0x0F, 0xB7, 0x4E, 0x08, 0x51, 0x8B, 0x8E, 0x5C, 0x01, 0x00,
    0x00, 0x52, 0x51, 0x50, 0xE8, 0x47, 0xB1, 0x24, 0x00, 0x83, 0xC4, 0x10, 0x89, 0x86, 0x60, 0x01,
    0x00, 0x00, 0x5F, 0xC3, 0xC7, 0x86, 0x60, 0x01, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x5F, 0xC3,
];
static CNT: [AtomicU32; 50] = [const { AtomicU32::new(0) }; 50];
const COUNT: usize = 50;

static PORTS: [Port; 50] = [
    Port { name: "ui_overlay_flags_all_clear", addr: 0x0074_0070u32 as usize, body: &B_740070, thunk: t_740070 },
    Port { name: "team_name_from_index_eax", addr: 0x0096_0DE0u32 as usize, body: &B_960DE0, thunk: t_960de0 },
    Port { name: "ci_browser_row_prev_esi", addr: 0x007C_7D70u32 as usize, body: &B_7C7D70, thunk: t_7c7d70 },
    Port { name: "ci_browser_wear_item_by_name", addr: 0x007C_7D90u32 as usize, body: &B_7C7D90, thunk: t_7c7d90 },
    Port { name: "game_state_table_144e760_value_eax", addr: 0x0069_76A0u32 as usize, body: &B_6976A0, thunk: t_6976a0 },
    Port { name: "timestamp_expired", addr: 0x00BD_D6A0u32 as usize, body: &B_BDD6A0, thunk: t_bdd6a0 },
    Port { name: "smesh_cache_find", addr: 0x006E_6310u32 as usize, body: &B_6E6310, thunk: t_6e6310 },
    Port { name: "copy_0x60_byte_records_eax_edx_stack", addr: 0x004F_18C0u32 as usize, body: &B_4F18C0, thunk: t_4f18c0 },
    Port { name: "input_actions_48_46_taken_in_state2", addr: 0x0050_0860u32 as usize, body: &B_500860, thunk: t_500860 },
    Port { name: "hud_slots_29e46f0_update_all", addr: 0x0079_ABE0u32 as usize, body: &B_79ABE0, thunk: t_79abe0 },
    Port { name: "float_array_find_index_edi", addr: 0x004D_0C70u32 as usize, body: &B_4D0C70, thunk: t_4d0c70 },
    Port { name: "chunk_extras_nodes_before_read_began_cb", addr: 0x00A8_14D0u32 as usize, body: &B_A814D0, thunk: t_a814d0 },
    Port { name: "streamman_batch_free_pending", addr: 0x00A7_DA30u32 as usize, body: &B_A7DA30, thunk: t_a7da30 },
    Port { name: "streamman_batch_free_finished", addr: 0x00A7_DB30u32 as usize, body: &B_A7DB30, thunk: t_a7db30 },
    Port { name: "streamman_init", addr: 0x00A7_D400u32 as usize, body: &B_A7D400, thunk: t_a7d400 },
    Port { name: "hud_timer_list_add_edx", addr: 0x0078_C8E0u32 as usize, body: &B_78C8E0, thunk: t_78c8e0 },
    Port { name: "hud_msg_slot_find_value_20", addr: 0x0079_D620u32 as usize, body: &B_79D620, thunk: t_79d620 },
    Port { name: "interface_screen_state_set_guarded_stack", addr: 0x007E_C280u32 as usize, body: &B_7EC280, thunk: t_7ec280 },
    Port { name: "coop_wait_text_request", addr: 0x0083_0990u32 as usize, body: &B_830990, thunk: t_830990 },
    Port { name: "streamman_chunk_index_containing_addr_edi", addr: 0x0091_9F70u32 as usize, body: &B_919F70, thunk: t_919f70 },
    Port { name: "streamman_chunk_entry_find_by_name_edi_stack", addr: 0x009F_7AF0u32 as usize, body: &B_9F7AF0, thunk: t_9f7af0 },
    Port { name: "wstr_map_chars_inplace_eax", addr: 0x007E_D8C0u32 as usize, body: &B_7ED8C0, thunk: t_7ed8c0 },
    Port { name: "ref_list_add_type0_handle_esi_edi", addr: 0x00A9_42B0u32 as usize, body: &B_A942B0, thunk: t_a942b0 },
    Port { name: "ref_list_add_type4_field_c_esi_edi", addr: 0x00A9_4350u32 as usize, body: &B_A94350, thunk: t_a94350 },
    Port { name: "resource_registry_register", addr: 0x00A7_98C0u32 as usize, body: &B_A798C0, thunk: t_a798c0 },
    Port { name: "ui_bitmap_sheets_resolve_material_ids", addr: 0x00B8_74E0u32 as usize, body: &B_B874E0, thunk: t_b874e0 },
    Port { name: "vint_document_find_entry_by_name_stdcall", addr: 0x00B8_B7E0u32 as usize, body: &B_B8B7E0, thunk: t_b8b7e0 },
    Port { name: "time_stamp_add_wrapped_esi", addr: 0x00BD_D130u32 as usize, body: &B_BDD130, thunk: t_bdd130 },
    Port { name: "queue_entry_234f238_add_edx_xmm0", addr: 0x00C1_5EB0u32 as usize, body: &B_C15EB0, thunk: t_c15eb0 },
    Port { name: "streamman_read_node_alloc", addr: 0x00A7_D930u32 as usize, body: &B_A7D930, thunk: t_a7d930 },
    Port { name: "streamman_batch_free_nodes", addr: 0x00A7_DC30u32 as usize, body: &B_A7DC30, thunk: t_a7dc30 },
    Port { name: "util_strlower_copy_bounded_eax_stack", addr: 0x00BF_2860u32 as usize, body: &B_BF2860, thunk: t_bf2860 },
    Port { name: "str_toupper_inplace", addr: 0x00BF_2820u32 as usize, body: &B_BF2820, thunk: t_bf2820 },
    Port { name: "wstring_pool_intern", addr: 0x00C0_6E90u32 as usize, body: &B_C06E90, thunk: t_c06e90 },
    Port { name: "chunk_section_13", addr: 0x004A_E640u32 as usize, body: &B_4AE640, thunk: t_4ae640 },
    Port { name: "chunk_section_23_object_runtime_data", addr: 0x004A_EF00u32 as usize, body: &B_4AEF00, thunk: t_4aef00 },
    Port { name: "chunk_section_1e_cell_quadtrees", addr: 0x004A_EB10u32 as usize, body: &B_4AEB10, thunk: t_4aeb10 },
    Port { name: "chunk_section_11_tree_instances", addr: 0x004A_E590u32 as usize, body: &B_4AE590, thunk: t_4ae590 },
    Port { name: "chunk_section_0e_water_volume_geometry", addr: 0x004A_E460u32 as usize, body: &B_4AE460, thunk: t_4ae460 },
    Port { name: "hud_msg_list_1f91030_release_by_id_edi", addr: 0x007A_1B10u32 as usize, body: &B_7A1B10, thunk: t_7a1b10 },
    Port { name: "hud_cash_message_slot_update_ecx_stack", addr: 0x0060_52E0u32 as usize, body: &B_6052E0, thunk: t_6052e0 },
    Port { name: "options_control_disabled_text", addr: 0x007E_8DB0u32 as usize, body: &B_7E8DB0, thunk: t_7e8db0 },
    Port { name: "streaming_reset_for_gameplay_exit", addr: 0x00A7_9030u32 as usize, body: &B_A79030, thunk: t_a79030 },
    Port { name: "component_streaming_wait", addr: 0x009D_F160u32 as usize, body: &B_9DF160, thunk: t_9df160 },
    Port { name: "hud_slot_handle_resolve_or_clear_eax_stack", addr: 0x0079_D700u32 as usize, body: &B_79D700, thunk: t_79d700 },
    Port { name: "hdd_attach_wait_event", addr: 0x00A7_3240u32 as usize, body: &B_A73240, thunk: t_a73240 },
    Port { name: "async_io_wait", addr: 0x00A7_38B0u32 as usize, body: &B_A738B0, thunk: t_a738b0 },
    Port { name: "chunk_section_18_slates", addr: 0x004A_E990u32 as usize, body: &B_4AE990, thunk: t_4ae990 },
    Port { name: "chunk_section_1a_volumes", addr: 0x004A_EA20u32 as usize, body: &B_4AEA20, thunk: t_4aea20 },
    Port { name: "chunk_section_0d_collision_shapes", addr: 0x004A_E380u32 as usize, body: &B_4AE380, thunk: t_4ae380 },
];

/// Install this module's replacements (called from hooks::install_all).
pub fn install() {
    let mut ok = 0;
    for p in PORTS.iter() {
        if replace_pinned(p.name, p.addr, p.body, p.thunk as usize) {
            ok += 1;
        }
    }
    log(&format!("port_t6: replaced {ok}/{COUNT} with Rust"));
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
    format!("port_t6: {}", parts.join(", "))
}
