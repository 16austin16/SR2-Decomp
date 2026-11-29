//! Round 13 port module t7: class methods and game helpers, each pinned to its whole original body.
//! The shared judge (sr2-judge) is the acceptance test.
#![allow(unused_imports)]
#![allow(dead_code)]
use std::sync::atomic::{AtomicU32, Ordering};
use crate::portlib::*;
use crate::{detour, log};
const CAP: u32 = 1 << 24;
#[inline(always)] fn bump(c: &AtomicU32) { if c.load(Ordering::Relaxed) < CAP { c.fetch_add(1, Ordering::Relaxed); } }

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

const STRCMP: usize = 0x00C9_9030; // cdecl (a, b); clobbers ECX / EDX
const HASH: usize = 0x00BD_CB30; // EAX = 0, ECX = text, [stack] = &slot

// 0x4B83D0 city_instance_type_is_7_or_8_eax: EAX = object; 1 when [eax + 0x20] is 7 or 8
// @port 0x004b83d0 0x004b83e6 city_instance_type_is_7_or_8_eax
unsafe fn i_4b83d0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = rd(o(r.eax, 0x20)) as i32;
        r.eax = (t >= 7 && t <= 8) as u32;
    }
}

// 0x4C74E0 sky_entry_by_index: EAX = index -> entry pointer (0x84-byte records) or 0
// @port 0x004c74e0 0x004c74fb sky_entry_by_index
unsafe fn i_4c74e0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let i = r.eax as i32;
        if i < 0 || i >= rd(0x0252_6D30) as i32 {
            r.eax = 0;
            return;
        }
        r.eax = r.eax.wrapping_mul(0x84).wrapping_add(0x0263_AF58);
    }
}

// 0x4AA9F0 chunk_pool_index: ESI = entry pointer -> index in the 3-entry table at 0x2771894 or -1
// @port 0x004aa9f0 0x004aaa19 chunk_pool_index
unsafe fn i_4aa9f0(r: &mut Pushad, _a: *const u32) {
    {
        let mut eax = 0u32;
        let mut ecx = 0u32;
        let mut edx = 0x0277_1894u32;
        loop {
            if edx == r.esi {
                break;
            }
            ecx = ecx.wrapping_add(0x58);
            eax = eax.wrapping_add(1);
            edx = edx.wrapping_add(0x58);
            if (ecx as i32) >= 0x108 {
                eax = u32::MAX;
                break;
            }
        }
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
    }
}

// 0x4A6430 spawn_group_kind_find_by_name_edi: EDI = name; index in the 6-name table at 0xE99798 or -1
// @port 0x004a6430 0x004a6459 spawn_group_kind_find_by_name_edi
unsafe fn i_4a6430(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        let mut i = 0u32;
        s.esi = 0;
        loop {
            let e = rd((i as usize) * 4 + 0x00E9_9798);
            s.eax = e;
            cv(&mut s, STRCMP, &[r.edi, e], &below);
            if s.eax == 0 {
                s.eax = i;
                break;
            }
            i += 1;
            s.esi = i;
            if (i as i32) >= 6 {
                s.eax = u32::MAX;
                break;
            }
        }
        s.out(r);
    }
}

// 0x4A6E80 spawn_info_row_find_by_name_stack: [esp+4] = name; row in the 0x674-byte table at 0xF60D90
// @port 0x004a6e80 0x004a6ece spawn_info_row_find_by_name_stack
unsafe fn i_4a6e80(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = arg(a, 0);
        let below = bw(a, &[r.edi, r.esi, r.ebx]);
        let mut s = St::of(r);
        s.ebx = name;
        s.esi = 0;
        // jbe: unsigned count <= 0
        if rd(0x0252_6C78) == 0 {
            s.eax = 0;
            s.ebx = r.ebx;
            s.out(r);
            return;
        }
        let mut i = 0u32;
        let mut p = 0x00F6_0D90u32;
        loop {
            s.edi = p;
            s.esi = i;
            let e = rd(p as usize);
            s.eax = e;
            cv(&mut s, STRCMP, &[name, e], &below);
            if s.eax == 0 {
                s.eax = i.wrapping_mul(0x674).wrapping_add(0x00F6_0D90);
                break;
            }
            i += 1;
            p = p.wrapping_add(0x674);
            s.esi = i;
            if i >= rd(0x0252_6C78) {
                s.eax = 0;
                break;
            }
        }
        s.ebx = r.ebx;
        s.edi = r.edi;
        s.out(r);
    }
}

// 0x4B0E00 fraud_xtbl_row_find_index_by_name_stack: [esp+4] = name; index in the 0x50-byte rows or -1
// @port 0x004b0e00 0x004b0e44 fraud_xtbl_row_find_index_by_name_stack
unsafe fn i_4b0e00(r: &mut Pushad, a: *const u32) {
    unsafe {
        neighborhood_scan(r, a, false)
    }
}

// 0x4B0E50 neighborhood_find_by_name: [esp+4] = name; row pointer or 0
// @port 0x004b0e50 0x004b0e9d neighborhood_find_by_name
unsafe fn i_4b0e50(r: &mut Pushad, a: *const u32) {
    unsafe {
        neighborhood_scan(r, a, true)
    }
}

unsafe fn neighborhood_scan(r: &mut Pushad, a: *const u32, ptr: bool) {
    unsafe {
        let name = arg(a, 0);
        let below = bw(a, &[r.edi, r.esi, r.ebx]);
        let mut s = St::of(r);
        s.ebx = name;
        s.esi = 0;
        let miss = if ptr { 0 } else { u32::MAX };
        if (rd(0x0252_6C98) as i32) <= 0 {
            s.eax = miss;
            s.ebx = r.ebx;
            s.out(r);
            return;
        }
        let mut i = 0u32;
        let mut off = 0u32;
        s.edi = 0;
        loop {
            let base = rd(0x0252_6C9C);
            s.eax = base;
            let row = off.wrapping_add(base);
            s.ecx = row;
            cv(&mut s, STRCMP, &[name, row], &below);
            if s.eax == 0 {
                if ptr {
                    s.eax = i.wrapping_mul(5).wrapping_shl(4).wrapping_add(rd(0x0252_6C9C));
                } else {
                    s.eax = i;
                }
                break;
            }
            i += 1;
            off = off.wrapping_add(0x50);
            s.esi = i;
            s.edi = off;
            if (i as i32) >= rd(0x0252_6C98) as i32 {
                s.eax = miss;
                break;
            }
        }
        s.ebx = r.ebx;
        s.edi = r.edi;
        s.out(r);
    }
}

// 0x4A4770 world_table_2526c58_find_by_name_ecx_stack: ECX = name, [esp+4] = retry flag (BL)
// @port 0x004a4770 0x004a47a9 world_table_2526c58_find_by_name_ecx_stack
unsafe fn i_4a4770(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ecx0 = r.ecx;
        if ecx0 == 0 {
            r.eax = 0;
            return;
        }
        let slot = &raw mut r.eax;
        let ptr = slot as u32;
        std::ptr::write_volatile(slot, ecx0);
        let below = bw(a, &[r.ebx, r.ecx]);
        let mut s = St::of(r);
        s.ebx = lo(r.ebx, arg(a, 0));
        let mut ecx = ecx0;
        loop {
            s.eax = 0;
            s.ecx = ecx;
            cv(&mut s, HASH, &[ptr], &below);
            s.ecx = s.eax;
            s.call(0x004A_47B0, &below);
            if s.eax != 0 || (s.ebx & 0xFF) == 0 {
                break;
            }
            s.ebx &= !0xFF;
            ecx = 0x00DD_A7FC;
        }
        let eax = s.eax;
        let edx = s.edx;
        r.eax = eax;
        r.edx = edx;
        // ECX and EBX come back through `pop`
        r.ecx = ecx0;
    }
}

// 0xB99160 vint_input_state_init
// @port 0x00b99160 0x00b99261 vint_input_state_init
unsafe fn i_b99160(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut eax = rd(0x0252_A230);
        for k in 0..6usize {
            wd(0x0252_A218 + 4 * k, 0);
        }
        let mut ecx = 0x031B_B100u32;
        let mut edx = r.edx;
        loop {
            if eax == 0 {
                wd(ecx as usize, ecx);
                wd(o(ecx, 4), ecx);
                eax = ecx;
            } else {
                edx = rd(o(eax, 4));
                wd(o(ecx, 4), edx);
                wd(ecx as usize, eax);
                edx = rd(o(eax, 4));
                wd(edx as usize, ecx);
                wd(o(eax, 4), ecx);
            }
            for (link, back) in [(0x4Cu32, 0x50u32), (0x98, 0x9C), (0xE4, 0xE8)] {
                if eax == 0 {
                    eax = o(ecx, link) as u32;
                    wd(eax as usize, eax);
                    wd(o(ecx, back), eax);
                } else {
                    edx = rd(o(eax, 4));
                    wd(o(ecx, back), edx);
                    edx = o(ecx, link) as u32;
                    wd(edx as usize, eax);
                    let edi = rd(o(eax, 4));
                    wd(edi as usize, edx);
                    wd(o(eax, 4), edx);
                }
            }
            ecx = ecx.wrapping_add(0x130);
            if (ecx as i32) >= 0x031B_C400 {
                break;
            }
        }
        wd(0x0252_A230, eax);
        eax = 0x022E_F3C0;
        loop {
            wd(o(eax, 0u32.wrapping_sub(8)), 0);
            wd(eax as usize, 0);
            wd(o(eax, 0u32.wrapping_sub(4)), 0);
            eax = eax.wrapping_add(0xC);
            if (eax as i32) >= 0x022E_F558 {
                break;
            }
        }
        wd(0x0252_A238, 0);
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
    }
}

// 0xBA02F0 vint_sound_table_init
// @port 0x00ba02f0 0x00ba03d9 vint_sound_table_init
unsafe fn i_ba02f0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut ecx = 0u32;
        wd(0x0252_A298, 0);
        wd(0x0252_A29C, 0);
        let mut eax = 0x031B_E700u32;
        let mut edx = r.edx;
        loop {
            if ecx == 0 {
                wd(o(eax, 0x10), eax);
                wd(o(eax, 0x14), eax);
                ecx = eax;
            } else {
                edx = rd(o(ecx, 0x14));
                wd(o(eax, 0x14), edx);
                wd(o(eax, 0x10), ecx);
                edx = rd(o(ecx, 0x14));
                wd(o(edx, 0x10), eax);
                wd(o(ecx, 0x14), eax);
            }
            for (link, nx, pv) in [(0x18u32, 0x28u32, 0x2Cu32), (0x30, 0x40, 0x44), (0x48, 0x58, 0x5C), (0x60, 0x70, 0x74)] {
                if ecx == 0 {
                    ecx = o(eax, link) as u32;
                    wd(o(eax, nx), ecx);
                    wd(o(eax, pv), ecx);
                } else {
                    edx = rd(o(ecx, 0x14));
                    wd(o(eax, pv), edx);
                    wd(o(eax, nx), ecx);
                    let edi = rd(o(ecx, 0x14));
                    edx = o(eax, link) as u32;
                    wd(o(edi, 0x10), edx);
                    wd(o(ecx, 0x14), edx);
                }
            }
            eax = eax.wrapping_add(0x78);
            if (eax as i32) >= 0x031B_EBB0 {
                break;
            }
        }
        wd(0x0252_A29C, ecx);
        ww(0x0252_A2A0, 0);
        r.eax = lo(eax, 1);
        r.ecx = ecx;
        r.edx = edx;
    }
}

// 0xB946E0 vint_datagroup_subscribe_by_hash: EDI = hash, [esp+4] = group, [esp+8] = value, [esp+0xc] = flags
// @port 0x00b946e0 0x00b947c1 vint_datagroup_subscribe_by_hash
unsafe fn i_b946e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebx = arg(a, 0);
        let a1 = arg(a, 1);
        let ebp = arg(a, 2);
        if ebx == 0 || r.edi == 0 || ebp == 0 {
            return;
        }
        let mut s = St::of(r);
        s.esi = 0;
        s.ebx = ebx;
        s.ebp = ebp;
        let below = bw(a, &[r.esi, r.ebp, r.ebx]);
        s.edx = r.edi;
        cv(&mut s, 0x00BA_0980, &[], &below);
        let obj = s.eax;
        wd(a as usize, obj);
        if obj == 0 {
            s.ebx = r.ebx;
            s.ebp = r.ebp;
            s.esi = r.esi;
            s.out(r);
            return;
        }
        let below = bw(a, &[r.esi, r.ebp, r.ebx]);
        s.edx = ebx;
        cv(&mut s, 0x00B9_3D30, &[], &below);
        let mut eax = s.eax;
        if eax != 0 {
            s.ecx = a1;
            s.edx = r.edi;
            cv(&mut s, 0x00B9_3DD0, &[eax, a1, ebp], &below);
            s.ebx = r.ebx;
            s.ebp = r.ebp;
            s.esi = r.esi;
            s.out(r);
            return;
        }
        eax = rd(0x0252_A20C);
        s.eax = eax;
        if eax != 0 {
            let mut edx = rd(o(eax, 0x14));
            s.edx = edx;
            if edx == eax {
                wd(0x0252_A20C, 0);
            } else {
                let ecx = rd(o(eax, 0x18));
                s.ecx = ecx;
                wd(0x0252_A20C, edx);
                if ecx != 0 {
                    wd(o(ecx, 0x14), edx);
                }
                let ecx = rd(o(eax, 0x14));
                s.ecx = ecx;
                if ecx != 0 {
                    edx = rd(o(eax, 0x18));
                    s.edx = edx;
                    wd(o(ecx, 0x18), edx);
                }
            }
            s.ecx = a1;
            wd(o(eax, 0x10), a1);
            let head = rd(0x0252_A210);
            s.ecx = head;
            wd(o(eax, 0x18), 0);
            wd(o(eax, 0x14), 0);
            wd(o(eax, 0xC), r.edi);
            wd(eax as usize, ebx);
            wd(o(eax, 4), 0);
            wd(o(eax, 8), ebp);
            if head == 0 {
                wd(o(eax, 0x14), eax);
                wd(o(eax, 0x18), eax);
                wd(0x0252_A210, eax);
                let ob = rd(a as usize);
                wd(o(ob, 0x1C), rd(o(ob, 0x1C)).wrapping_add(1));
                s.eax = ob;
            } else {
                let edx = rd(o(head, 0x18));
                s.edx = edx;
                wd(o(eax, 0x18), edx);
                wd(o(eax, 0x14), head);
                let edx = rd(o(head, 0x18));
                s.edx = edx;
                wd(o(edx, 0x14), eax);
                wd(o(head, 0x18), eax);
                let ob = rd(a as usize);
                s.eax = ob;
                wd(o(ob, 0x1C), rd(o(ob, 0x1C)).wrapping_add(1));
            }
        }
        s.ebx = r.ebx;
        s.ebp = r.ebp;
        s.esi = r.esi;
        s.out(r);
    }
}

// 0xB93DD0 vint_datagroup_subscribe: EDX = value, [esp+4] = group, [esp+8] = object, [esp+0xc] = argument
// @port 0x00b93dd0 0x00b93ed8 vint_datagroup_subscribe ret 12
unsafe fn i_b93dd0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebp = arg(a, 0);
        let ebx = arg(a, 1);
        let a2 = arg(a, 2);
        if (ebx as i32) < 3 || (ebx as i32) > 5 {
            return;
        }
        let mut s = St::of(r);
        s.ebx = ebx;
        s.ebp = ebp;
        let mut esi = rd(0x0252_A20C);
        s.esi = esi;
        let below = bw(a, &[r.esi, r.ebp, r.ebx]);
        cv(&mut s, 0x00BA_0980, &[], &below);
        s.ecx = s.eax;
        s.eax = 0;
        wd(a as usize + 4, s.ecx);
        let fin = |s: &mut St, r: &mut Pushad| {
            s.ebx = r.ebx;
            s.ebp = r.ebp;
            s.esi = r.esi;
            s.edi = r.edi;
            s.out(r);
        };
        if s.ecx == 0 || esi == 0 {
            fin(&mut s, r);
            return;
        }
        let mut edi = rd(o(esi, 0x14));
        if edi == esi {
            wd(0x0252_A20C, 0);
        } else {
            let c = rd(o(esi, 0x18));
            s.ecx = c;
            wd(0x0252_A20C, edi);
            if c != 0 {
                wd(o(c, 0x14), edi);
            }
            let c = rd(o(esi, 0x14));
            s.ecx = c;
            if c != 0 {
                edi = rd(o(esi, 0x18));
                wd(o(c, 0x18), edi);
            }
        }
        wd(o(esi, 0xC), s.edx);
        s.edx = a2;
        wd(o(esi, 0x18), 0);
        wd(o(esi, 0x14), 0);
        let c = rd(o(ebp, 0x14));
        s.ecx = c;
        wd(esi as usize, c);
        wd(o(esi, 4), 0);
        wd(o(esi, 8), a2);
        wd(o(esi, 0x10), ebx);
        let head = rd(o(ebp, 0x18));
        s.ecx = head;
        if head == 0 {
            wd(o(esi, 0x14), esi);
            wd(o(esi, 0x18), esi);
            wd(o(ebp, 0x18), esi);
        } else {
            s.eax = rd(o(head, 0x18));
            wd(o(esi, 0x18), s.eax);
            s.ecx = rd(o(ebp, 0x18));
            wd(o(esi, 0x14), s.ecx);
            s.edx = rd(o(ebp, 0x18));
            s.eax = rd(o(s.edx, 0x18));
            wd(o(s.eax, 0x14), esi);
            s.ecx = rd(o(ebp, 0x18));
            wd(o(s.ecx, 0x18), esi);
        }
        s.eax = rd(a as usize + 4);
        wd(o(s.eax, 0x1C), rd(o(s.eax, 0x1C)).wrapping_add(1));
        if ebx != 4 {
            fin(&mut s, r);
            return;
        }
        s.edx = rd(o(esi, 0xC));
        s.edi = r.edi;
        let below4 = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        s.esi = esi;
        cv(&mut s, 0x00BA_0980, &[], &below4);
        let obj = s.eax;
        edi = obj;
        s.edi = edi;
        if edi != 0 {
            let first = rd(o(ebp, 0xC));
            esi = first;
            s.esi = esi;
            if esi != 0 {
                loop {
                    if rb(o(esi, 0x229)) == 0 {
                        s.edx = rd(edi as usize);
                        s.eax = a2;
                        s.edx = rd(o(s.edx, 4));
                        s.ecx = edi;
                        let f = s.edx;
                        let (w, n) = mkw(&[a2, 4, esi, 0x22C], &below4);
                        s.calli(f, &w[..n]);
                    }
                    esi = rd(o(esi, 4));
                    s.esi = esi;
                    if esi == rd(o(ebp, 0xC)) || esi == 0 {
                        break;
                    }
                }
            }
        }
        fin(&mut s, r);
    }
}

// 0xB914F0 vint_lua_init
// @port 0x00b914f0 0x00b91598 vint_lua_init
unsafe fn i_b914f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let edi0 = rd(0x0252_A250);
        if edi0 == 0 {
            return;
        }
        let ecx0 = r.ecx;
        let below = bw(a, &[r.edi, r.esi, r.ecx]);
        let mut s = St::of(r);
        s.edi = edi0;
        if rd(0x0252_A664) < 4 {
            s.eax = edi0;
            cv(&mut s, 0x00CD_E400, &[0], &below);
        } else {
            s.eax = 0;
        }
        wd(0x0252_A1B8, s.eax);
        cv(&mut s, 0x00B9_0E90, &[], &below);
        cv(&mut s, 0x00B8_DAD0, &[], &below);
        s.eax = 0x007F_35A0;
        s.ecx = rd(0x0252_A1B8);
        let c = s.ecx;
        cv(&mut s, 0x007F_35A0, &[c], &below);
        s.ecx = rd(0x0252_A1B8);
        s.esi = s.ecx;
        let obj = s.ecx;
        cv(&mut s, 0x00CD_DF30, &[0x00E4_CEA8], &below);
        if (s.eax & 0xFF) != 0 {
            s.eax = edi0;
            cv(&mut s, 0x00CD_E110, &[obj], &below);
        }
        let esi = rd(0x0252_A1B8);
        s.esi = esi;
        s.edi = esi;
        if esi != 0 {
            s.eax = 0x00DC_6FA8;
            cv(&mut s, 0x00CD_A000, &[], &below);
            s.eax = 0x00DC_6FC0;
            cv(&mut s, 0x00CD_A000, &[], &below);
            s.eax = 0x00DC_701C;
            cv(&mut s, 0x00CD_A000, &[], &below);
        }
        cv(&mut s, 0x00B9_1A90, &[], &below);
        s.edi = r.edi;
        s.esi = r.esi;
        s.out(r);
        r.ecx = ecx0;
    }
}

// 0xB6D670 xtbl_read_child_feedback_event_index_ecx: EAX = xml node, ECX = child name, [esp+4] = out index
// @port 0x00b6d670 0x00b6d6d9 xtbl_read_child_feedback_event_index_ecx
unsafe fn i_b6d670(r: &mut Pushad, a: *const u32) {
    unsafe {
        let out = arg(a, 0);
        let a1 = arg(a, 1);
        let a2 = arg(a, 2);
        let a3 = rb(a as usize + 12);
        let ecx_in = r.ecx;
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        let mut s = St::of(r);
        s.ebx = lo(r.ebx, a3 as u32);
        s.ebp = out;
        s.edi = ecx_in;
        if a3 == 0 {
            wd(out as usize, u32::MAX);
        }
        'done: {
            if s.eax == 0 {
                break 'done;
            }
            if ecx_in != 0 {
                cv(&mut s, 0x00BF_BEE0, &[], &below);
                if s.eax == 0 {
                    break 'done;
                }
            }
            let ecx = rd(o(s.eax, 0xC));
            s.ecx = ecx;
            if ecx == 0 {
                break 'done;
            }
            let mut slot = ecx;
            let slot_ptr = &raw mut slot as u32;
            s.eax = slot_ptr;
            s.edx = 0;
            let below_b = bw(a, &[ecx, r.edi, r.esi, r.ebp, r.ebx]);
            cv(&mut s, 0x00BD_CA30, &[ecx], &below_b);
            cv(&mut s, 0x004C_46B0, &[], &below_b);
            wd(out as usize, s.eax);
        }
        if a3 == 0 && (rd(out as usize) as i32) < 0 {
            s.eax = a1;
            s.esi = rd(o(a1, 0x38));
            s.ecx = a2;
            cv(&mut s, 0x00B6_D320, &[], &below);
            wd(out as usize, s.eax);
        }
        s.ebx = r.ebx;
        s.ebp = r.ebp;
        s.edi = r.edi;
        s.esi = r.esi;
        s.out(r);
    }
}

// 0xB945E0 vint_datagroup_deliver: [esp+4] = group; sends every queued entry to its listeners, then releases it
// @port 0x00b945e0 0x00b946be vint_datagroup_deliver ret 4
unsafe fn i_b945e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebp = arg(a, 0);
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        let mut s = St::of(r);
        s.ebp = ebp;
        let mut edi = rd(o(ebp, 0x10));
        loop {
            s.edi = edi;
            if edi == 0 {
                break;
            }
            let eax = rd(o(edi, 4));
            let mut esi = rd(o(ebp, 0x18));
            let ebx = if eax != rd(o(ebp, 0x10)) { eax } else { 0 };
            s.eax = eax;
            s.ebx = ebx;
            s.esi = esi;
            while esi != 0 {
                s.esi = esi;
                if rd(o(esi, 0x10)) == 5 {
                    let edx = rd(o(esi, 0xC));
                    s.edx = edx;
                    if edx != 0 {
                        let head = rd(((edx & 0x3F) as usize) * 4 + 0x022F_2670);
                        s.eax = head;
                        let mut ecx = head;
                        s.ecx = ecx;
                        while ecx != 0 {
                            if rd(o(ecx, 0x18)) == edx {
                                s.eax = rd(ecx as usize);
                                s.edx = rd(o(esi, 8));
                                s.eax = rd(o(s.eax, 4));
                                s.ecx = ecx;
                                let f = s.eax;
                                let a0 = s.edx;
                                let (w, n) = mkw(&[a0, 5, edi, 0x22C], &below);
                                s.calli(f, &w[..n]);
                                break;
                            }
                            ecx = rd(o(ecx, 8));
                            s.ecx = ecx;
                            if ecx == head {
                                break;
                            }
                        }
                    }
                }
                esi = rd(o(esi, 0x14));
                s.esi = esi;
                if esi == rd(o(ebp, 0x18)) {
                    break;
                }
            }
            if rd(o(ebp, 0x10)) == edi {
                let eax = rd(o(edi, 4));
                s.eax = eax;
                if eax == edi {
                    s.eax = 0;
                    wd(o(edi, 4), 0);
                    wd(edi as usize, 0);
                    wd(o(ebp, 0x10), 0);
                    wd(o(edi, 0x21C), 0);
                    cv(&mut s, 0x00B9_4980, &[edi], &below);
                    edi = ebx;
                    continue;
                }
                wd(o(ebp, 0x10), eax);
            }
            let ecx = rd(edi as usize);
            s.ecx = ecx;
            s.edx = rd(o(edi, 4));
            wd(o(ecx, 4), s.edx);
            s.eax = rd(o(edi, 4));
            s.ecx = rd(edi as usize);
            wd(s.eax as usize, s.ecx);
            s.eax = 0;
            wd(o(edi, 4), 0);
            wd(edi as usize, 0);
            wd(o(edi, 0x21C), 0);
            cv(&mut s, 0x00B9_4980, &[edi], &below);
            edi = ebx;
        }
        s.ebx = r.ebx;
        s.ebp = r.ebp;
        s.edi = r.edi;
        s.esi = r.esi;
        s.out(r);
    }
}

const POOL_BASE: usize = 0x0214_9C64; // handle pool: 16-byte slots at `(handle & 0xFFF) << 4`
const LOOKUP: usize = 0x0096_0D60;

// 0x698FF0 level_is_sr2_city_and_not_loading
// @port 0x00698ff0 0x0069902d level_is_sr2_city_and_not_loading
unsafe fn i_698ff0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[]);
        let mut s = St::of(r);
        cv(&mut s, STRCMP, &[0x00E9_9740, 0x00DF_FB60], &below);
        if s.eax != 0 || rb(0x0252_7BA0) != 0 {
            s.eax = 0;
            s.out(r);
            return;
        }
        if rb(0x0252_72CF) != s.eax as u8 {
            s.eax = 1;
            s.out(r);
            return;
        }
        s.ecx = 0x00E0_06E0;
        cv(&mut s, 0x006A_6E50, &[], &below);
        s.eax = if (s.eax & 0xFF) != 0 { 0 } else { 1 };
        s.out(r);
    }
}

// 0x84F2B0 vehicle_record_field_c_by_word_index_stack: AX = record index, [esp+4] = word index
// @port 0x0084f2b0 0x0084f2e2 vehicle_record_field_c_by_word_index_stack
unsafe fn i_84f2b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let idx = r.eax & 0xFFFF;
        r.eax = idx;
        if idx == 0xFFFF || idx >= 0x866 {
            r.eax = 0;
            return;
        }
        let c = rd(idx as usize * 4 + 0x00F7_AAE8);
        r.ecx = c;
        if c == 0 {
            r.eax = 0;
            return;
        }
        let w = std::ptr::read_volatile(a as *const u16) as u32;
        r.eax = w;
        let c = rd(o(c, 0x4C));
        r.ecx = c;
        r.eax = rd(o(w.wrapping_mul(5).wrapping_shl(4).wrapping_add(c), 0xC));
    }
}

// 0x91A040 door_apply_locked_state_by_flag8_edi: EAX = door
// @port 0x0091a040 0x0091a061 door_apply_locked_state_by_flag8_edi
unsafe fn i_91a040(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.edi]);
        let mut s = St::of(r);
        s.edi = r.eax;
        let arg = if (rb(o(r.eax, 4)) & 8) != 0 { 2 } else { 1 };
        cv(&mut s, 0x0091_9FC0, &[arg], &below);
        s.edi = r.edi;
        s.out(r);
    }
}

unsafe fn effect_stop(r: &mut Pushad, a: *const u32) {
    unsafe {
        let esi = r.esi;
        let below = bw(a, &[r.edi]);
        let mut s = St::of(r);
        s.eax = rd(o(esi, 0x38));
        if s.eax == 0 {
            s.out(r);
            return;
        }
        s.ecx = (s.eax & 0xFFF).wrapping_shl(4);
        let e = rd(o(s.ecx, POOL_BASE as u32));
        s.edi = e;
        if e != 0 && rd(o(e, 0x44)) == s.eax && rd(o(e, 0x4C)) == 6 {
            cv(&mut s, 0x0050_AB60, &[1, esi], &below);
        }
        wd(o(esi, 0x38), 0);
        s.edi = r.edi;
        s.out(r);
    }
}

// 0x91A070 door_effect_stop_esi
// @port 0x0091a070 0x0091a0ac door_effect_stop_esi
unsafe fn i_91a070(r: &mut Pushad, a: *const u32) {
    unsafe { effect_stop(r, a) }
}

// 0x91A800 mover_effect_stop_esi
// @port 0x0091a800 0x0091a83c mover_effect_stop_esi
unsafe fn i_91a800(r: &mut Pushad, a: *const u32) {
    unsafe { effect_stop(r, a) }
}

// 0x91BA90 list_2143fa0_pop_head_eax: unlink the head of the circular list at 0x2143fa0
// @port 0x0091ba90 0x0091badc list_2143fa0_pop_head_eax
unsafe fn i_91ba90(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let head = rd(0x0214_3FA0);
        r.edx = 0;
        if head == 0 {
            r.eax = 0;
            return;
        }
        r.eax = head;
        let mut ecx = rd(head as usize);
        wd(0x0252_95C0, rd(0x0252_95C0).wrapping_add(1));
        if ecx == head {
            wd(0x0214_3FA0, 0);
            wd(o(head, 4), 0);
            wd(head as usize, 0);
            r.ecx = ecx;
            return;
        }
        wd(0x0214_3FA0, ecx);
        ecx = rd(o(head, 4));
        if ecx != 0 {
            let esi = rd(head as usize);
            wd(ecx as usize, esi);
        }
        ecx = rd(head as usize);
        if ecx != 0 {
            let esi = rd(o(head, 4));
            wd(o(ecx, 4), esi);
        }
        wd(o(head, 4), 0);
        wd(head as usize, 0);
        r.ecx = ecx;
    }
}

// 0x91BB20 list_2143fa0_pop_set_owner_esi
// @port 0x0091bb20 0x0091bb41 list_2143fa0_pop_set_owner_esi
unsafe fn i_91bb20(r: &mut Pushad, a: *const u32) {
    unsafe {
        let esi = r.esi;
        if esi == 0 {
            r.eax = 0;
            return;
        }
        let below = bw(a, &[]);
        let mut s = St::of(r);
        cv(&mut s, 0x0091_BA90, &[], &below);
        if s.eax != 0 {
            wd(o(s.eax, 8), esi);
        }
        wd(s.eax as usize, 0);
        wd(o(s.eax, 4), 0);
        s.out(r);
    }
}

// 0x933A00 item_effect_stop_if_host_eax
// @port 0x00933a00 0x00933a21 item_effect_stop_if_host_eax
unsafe fn i_933a00(r: &mut Pushad, a: *const u32) {
    unsafe {
        let obj = r.eax;
        if obj == 0 {
            return;
        }
        let al = rb(0x0252_8B48);
        r.eax = lo(obj, al as u32);
        if al != 1 {
            return;
        }
        let cl = rb(0x0252_8B49);
        r.ecx = lo(r.ecx, cl as u32);
        if cl != 0 {
            return;
        }
        let below = bw(a, &[r.edi]);
        let mut s = St::of(r);
        s.edi = obj;
        cv(&mut s, 0x0088_1EE0, &[], &below);
        s.edi = r.edi;
        s.out(r);
    }
}

// 0x941370 spawn_group_list_all_field28_set_ecx: ECX = list {+4 count, +8 records of 0x1c}
// @port 0x00941370 0x0094139a spawn_group_list_all_field28_set_ecx
unsafe fn i_941370(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let list = r.ecx;
        let n = rd(o(list, 4));
        r.edx = n;
        let mut eax = 0u32;
        if n == 0 {
            r.eax = 0;
            return;
        }
        let mut p = rd(o(list, 8));
        loop {
            let e = rd(p as usize);
            if rd(o(e, 0x28)) == u32::MAX {
                r.eax = lo(eax, 1);
                break;
            }
            eax = eax.wrapping_add(1);
            p = p.wrapping_add(0x1C);
            if eax >= n {
                r.eax = lo(eax, 0);
                break;
            }
        }
        r.ecx = p;
    }
}

// 0x94A670 parking_spot_list_2c0f894_find_first_vf0_edi: calls the function at [edi] on each list entry
// @port 0x0094a670 0x0094a69d parking_spot_list_2c0f894_find_first_vf0_edi
unsafe fn i_94a670(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        s.eax = rd(0x02C0_F894);
        if s.eax == 0 {
            s.out(r);
            return;
        }
        loop {
            if s.eax == 0 {
                break;
            }
            let ent = s.eax;
            s.ecx = rd(o(ent, 0x78));
            let nxt = if s.ecx != rd(0x02C0_F894) { s.ecx } else { 0 };
            s.esi = nxt;
            s.eax = rd(r.edi as usize);
            let f = s.eax;
            let (w, n) = mkw(&[ent], &below);
            s.calli(f, &w[..n]);
            if (s.eax & 0xFF) == 0 {
                break;
            }
            s.eax = nxt;
        }
        s.esi = r.esi;
        s.out(r);
    }
}

// 0x94BE80 world_list_215e07c_call_vf5_all: calls vtable slot 5 on every list entry
// @port 0x0094be80 0x0094beac world_list_215e07c_call_vf5_all
unsafe fn i_94be80(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        s.ecx = rd(0x0215_E07C);
        while s.ecx != 0 {
            let this = s.ecx;
            let nx = rd(o(this, 0xB8));
            let nxt = if nx != rd(0x0215_E07C) { nx } else { 0 };
            s.esi = nxt;
            s.eax = rd(this as usize);
            s.edx = rd(o(s.eax, 0x14));
            let f = s.edx;
            let (w, n) = mkw(&[], &below);
            s.calli(f, &w[..n]);
            s.ecx = nxt;
        }
        s.esi = r.esi;
        s.out(r);
    }
}

// 0xA9D510 damage_counter_subtract_clamp_eax_edx: EAX = counter {+4 max, +8 value}, EDX = amount
// @port 0x00a9d510 0x00a9d52a damage_counter_subtract_clamp_eax_edx
unsafe fn i_a9d510(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let c = r.eax;
        let mut ecx = rd(o(c, 8));
        if (r.edx as i32) < (ecx as i32) {
            ecx = r.edx;
        }
        wd(o(c, 8), rd(o(c, 8)).wrapping_sub(ecx));
        let edx = rd(o(c, 8));
        ecx = rd(o(c, 4));
        if (edx as i32) > (ecx as i32) {
            wd(o(c, 8), ecx);
        }
        r.ecx = ecx;
        r.edx = edx;
    }
}

// 0xAA6150 vehicle_call_afdbf0_for_non_air_classes: EAX = vehicle, [esp+4] = argument
// @port 0x00aa6150 0x00aa6186 vehicle_call_afdbf0_for_non_air_classes
unsafe fn i_aa6150(r: &mut Pushad, a: *const u32) {
    unsafe {
        let v = r.eax;
        if rb(o(v, 0x84D8)) != 1 {
            return;
        }
        if v != 0 {
            let ci = rd(o(v, 0x84E4));
            let c = rd(o(ci, 0x9C));
            r.ecx = c;
            if c == 3 || c == 4 {
                return;
            }
        }
        let a0 = arg(a, 0);
        let e2 = rd(o(v, 0x53C));
        let below = bw(a, &[]);
        let mut s = St::of(r);
        s.ecx = a0;
        s.edx = e2;
        cv(&mut s, 0x00AF_DBF0, &[e2, a0, r.edx], &below);
        s.out(r);
    }
}

// 0xAA7420 vehicle_driver_get: ECX = vehicle; tail jmp to the handle lookup
// @port 0x00aa7420 0x00aa7447 vehicle_driver_get
unsafe fn i_aa7420(r: &mut Pushad, a: *const u32) {
    unsafe {
        let v = r.ecx;
        if v == 0 {
            r.eax = 0;
            return;
        }
        if rb(o(v, 0x84D8)) == 1 {
            let n = rd(o(v, 0x6CE8));
            r.eax = n;
            if n == 0 || (n as i32) <= 0 {
                r.eax = 0;
                return;
            }
        }
        let h = rd(o(v, 0x8ABC));
        let mut s = St::of(r);
        s.eax = h;
        s.call(LOOKUP, &tail4(a));
        out_acd(&s, r);
    }
}

// 0xAA68B0 vehicle_speed_scaled_int_by_handle_eax
// @port 0x00aa68b0 0x00aa68e0 vehicle_speed_scaled_int_by_handle_eax
unsafe fn i_aa68b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let h = r.eax;
        let ecx0 = r.ecx;
        if h == 0 {
            return;
        }
        let v = rd(o((h & 0xFFF).wrapping_shl(4), POOL_BASE as u32));
        if v == 0 || rd(o(v, 0x44)) != h || rd(o(v, 0x4C)) != 5 {
            r.eax = 0;
            return;
        }
        let below = bw(a, &[ecx0]);
        let mut s = St::of(r);
        s.ecx = v;
        s.call(0x00AA_6820, &below);
        s.out(r);
        r.ecx = ecx0;
    }
}

// 0xAA76F0 vehicle_seat_index_of_occupant_stack: [esp+4] = vehicle, [esp+8] = object; seat index or -1
// @port 0x00aa76f0 0x00aa777f vehicle_seat_index_of_occupant_stack
unsafe fn i_aa76f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let veh = arg(a, 0);
        let obj = arg(a, 1);
        if veh == 0 || obj == 0 {
            r.eax = u32::MAX;
            return;
        }
        let kind = rb(o(veh, 0x84D8));
        let cnt = if kind == 1 { rd(o(veh, 0x6CE8)) } else { 8 };
        let below = bw(a, &[r.esi, r.ebx, r.edi, r.ebp]);
        let mut s = St::of(r);
        s.ebp = veh;
        s.edi = cnt;
        s.edx = 0;
        if cnt == 0 {
            s.eax = u32::MAX;
            s.ebx = r.ebx;
            s.edi = r.edi;
            s.ebp = r.ebp;
            s.out(r);
            return;
        }
        s.ebx = lo(r.ebx, kind as u32);
        let mut p = o(veh, 0x8ABC) as u32;
        s.esi = p;
        loop {
            let lim: u32;
            let mut skip = false;
            if kind == 1 {
                lim = rd(o(veh, 0x6CE8));
                if lim == 0 {
                    skip = true;
                }
            } else {
                lim = 8;
            }
            if !skip && !((s.edx as i32) >= (lim as i32)) {
                s.eax = rd(p as usize);
                cv(&mut s, LOOKUP, &[], &below);
                if s.eax != 0 {
                    s.eax = rd(o(s.eax, 0x44));
                    s.ecx = obj;
                    if s.eax == rd(o(obj, 0x44)) {
                        s.eax = s.edx;
                        break;
                    }
                }
            }
            s.edx = s.edx.wrapping_add(1);
            p = p.wrapping_add(0x24);
            s.esi = p;
            if s.edx >= cnt {
                s.eax = u32::MAX;
                break;
            }
        }
        s.ebx = r.ebx;
        s.edi = r.edi;
        s.ebp = r.ebp;
        s.out(r);
    }
}

// 0xAA80C0 vehicle_seat_door_open_flags_edx_esi_edi: EDX = vehicle, ESI / EDI = byte outputs
// @port 0x00aa80c0 0x00aa8102 vehicle_seat_door_open_flags_edx_esi_edi
unsafe fn i_aa80c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let veh = r.edx;
        let kind = rb(o(veh, 0x84D8));
        wb(r.esi as usize, 0);
        wb(r.edi as usize, 0);
        if kind != 1 {
            return;
        }
        let below = bw(a, &[]);
        let mut s = St::of(r);
        cv(&mut s, 0x00AA_77C0, &[], &below);
        s.out(r);
        if s.eax == u32::MAX {
            return;
        }
        let idx = s.eax.wrapping_add(s.eax.wrapping_mul(8)).wrapping_shl(5);
        r.eax = idx;
        let flags = rd(o(idx.wrapping_add(s.edx), 0x67C));
        r.edx = flags;
        if (flags & 0x40_0000) != 0 {
            return;
        }
        wb(r.esi as usize, 1);
        if (flags & 4) == 0 {
            return;
        }
        if (flags & 0x20_0000) != 0 {
            return;
        }
        wb(r.edi as usize, 1);
    }
}

// 0xAB1740 vehicle_phys_53c_by_handle_ecx
// @port 0x00ab1740 0x00ab1772 vehicle_phys_53c_by_handle_ecx
unsafe fn i_ab1740(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let h = r.ecx;
        let mut v = 0u32;
        if h != 0 {
            v = rd(o((h & 0xFFF).wrapping_shl(4), POOL_BASE as u32));
            r.eax = v;
            if v != 0 && rd(o(v, 0x44)) != h {
                v = 0;
            }
        }
        r.eax = v;
        if rb(o(v, 0x84D8)) != 1 {
            r.eax = 0;
            return;
        }
        r.eax = rd(o(v, 0x53C));
    }
}

// 0xAB50C0 vehicle_info_field_2c0_is_8_eax
// @port 0x00ab50c0 0x00ab50dc vehicle_info_field_2c0_is_8_eax
unsafe fn i_ab50c0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        if r.eax == 0 {
            return;
        }
        let info = rd(o(r.eax, 0x84E4));
        let cl = (rd(o(info, 0x2C0)) == 8) as u32;
        r.ecx = cl;
        r.eax = lo(info, cl);
    }
}

// 0xAB5220 vehicle_is_heli_fighter: EAX = vehicle; class 3 and the 16 bytes at +0x80 equal the string at 0xDE8B78
// @port 0x00ab5220 0x00ab5271 vehicle_is_heli_fighter
unsafe fn i_ab5220(r: &mut Pushad, _a: *const u32) {
    unsafe {
        if r.eax == 0 {
            return;
        }
        let info = rd(o(r.eax, 0x84E4));
        let cl = (rd(o(info, 0x9C)) == 3) as u32;
        r.ecx = lo(r.ecx, cl);
        if cl == 0 {
            r.eax = lo(info, 0);
            return;
        }
        let src: usize = if info == 0 { 0 } else { o(info, 0x80) };
        let mut i = 0usize;
        let mut ecx = 0x10u32;
        let mut eq = true;
        while ecx != 0 {
            let x = rb(src + i);
            let y = rb(0x00DE_8B78 + i);
            i += 1;
            ecx -= 1;
            if x != y {
                eq = false;
                break;
            }
        }
        r.ecx = ecx;
        r.eax = eq as u32;
    }
}

// 0xAB5280 vehicle_info_index_class_is_3_eax
// @port 0x00ab5280 0x00ab52a4 vehicle_info_index_class_is_3_eax
unsafe fn i_ab5280(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let i = r.eax as i32;
        if i < 0 || i >= rd(0x0252_A0D8) as i32 {
            r.eax = lo(r.eax, 0);
            return;
        }
        let e = r.eax.wrapping_mul(0x7D0);
        let cl = (rd(o(e, 0x02FA_D294)) == 3) as u32;
        r.ecx = cl;
        r.eax = lo(e, cl);
    }
}

// 0xAB5390 vehicle_class_2_or_3_no_contact_by_handle_ecx: ECX = handle; tail jmp into 0xAB5340
// @port 0x00ab5390 0x00ab53bb vehicle_class_2_or_3_no_contact_by_handle_ecx
unsafe fn i_ab5390(r: &mut Pushad, a: *const u32) {
    unsafe {
        let h = r.ecx;
        if h == 0 {
            r.eax = lo(r.eax, 0);
            return;
        }
        let v = rd(o((h & 0xFFF).wrapping_shl(4), POOL_BASE as u32));
        r.eax = v;
        if v == 0 {
            r.eax = lo(v, 0);
            return;
        }
        if rd(o(v, 0x44)) != h || rd(o(v, 0x4C)) != 5 {
            r.eax = lo(v, 0);
            return;
        }
        let mut s = St::of(r);
        s.call(0x00AB_5340, &tail4(a));
        out_acd(&s, r);
    }
}

// 0xAB6D40 vehicle_flag_8f48_bit1_clear_esi: ESI = vehicle
// @port 0x00ab6d40 0x00ab6d68 vehicle_flag_8f48_bit1_clear_esi
unsafe fn i_ab6d40(r: &mut Pushad, a: *const u32) {
    unsafe {
        let esi = r.esi;
        if esi == 0 {
            return;
        }
        let f = rd(o(esi, 0x8F48));
        r.eax = f;
        if (f & 2) == 0 {
            return;
        }
        let f = f & !2;
        wd(o(esi, 0x8F48), f);
        let below = bw(a, &[r.ecx]);
        let ecx0 = r.ecx;
        let mut s = St::of(r);
        s.eax = esi;
        cv(&mut s, 0x0048_3500, &[], &below);
        s.ecx = esi;
        cv(&mut s, 0x00B0_3F80, &[], &below);
        s.out(r);
        r.ecx = ecx0;
    }
}

// 0xAB6E00 vehicle_flag_8f48_bit1_eax
// @port 0x00ab6e00 0x00ab6e13 vehicle_flag_8f48_bit1_eax
unsafe fn i_ab6e00(r: &mut Pushad, _a: *const u32) {
    unsafe {
        if r.eax == 0 {
            return;
        }
        r.eax = (rd(o(r.eax, 0x8F48)) >> 1) & 1;
    }
}

// 0xAA64E0 vehicle_handle_class_float_ecx: returns a float on ST0
// @port 0x00aa64e0 0x00aa653c vehicle_handle_class_float_ecx f
unsafe fn i_aa64e0(r: &mut Pushad, _a: *const u32) -> f32 {
    unsafe {
        let h = r.ecx;
        if h == 0 {
            return 0.0;
        }
        let v = rd(o((h & 0xFFF).wrapping_shl(4), POOL_BASE as u32));
        r.eax = v;
        if v == 0 || rd(o(v, 0x44)) != h || rd(o(v, 0x4C)) != 5 || rb(o(v, 0x84D8)) != 1 {
            return 0.0;
        }
        let ci = rd(o(v, 0x84E4));
        let mut c = rd(o(ci, 0x9C)).wrapping_sub(3);
        r.ecx = c;
        if c == 0 {
            return 0.0;
        }
        c = c.wrapping_sub(1);
        r.ecx = c;
        if c == 0 {
            let p = rd(o(v, 0x550));
            r.eax = p;
            return f32::from_bits(rd(o(p, 0x6C)));
        }
        let e = rd(o(v, 0x53C));
        r.edx = e;
        f32::from_bits(rd(o(e, 0x12C)))
    }
}

// 0xADD870 vehicle_class_1_field_53c_4f8_negative_eax: EAX = vehicle; 1 when a class-1 vehicle's physics +0x4f8 float is negative
// @port 0x00add870 0x00add8b8 vehicle_class_1_field_53c_4f8_negative_eax
unsafe fn i_add870(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let v = r.eax;
        if v == 0 {
            r.eax = 0;
            return;
        }
        let info = rd(o(v, 0x84E4));
        let c = rd(o(info, 0x9C));
        r.ecx = c;
        if c != 1 || rb(o(v, 0x84D8)) != 1 {
            r.eax = lo(v, 0);
            return;
        }
        let p = rd(o(v, 0x53C));
        r.eax = p;
        if rd(o(p, 0x4F4)) == 0 {
            r.eax = 0;
            return;
        }
        // fldz; fcomp [p + 0x4f8]; test ah, 0x41 / jne: taken when 0 <= mem or unordered
        let m = f32::from_bits(rd(o(p, 0x4F8))) as f64;
        r.eax = (0.0f64 > m) as u32;
    }
}

// 0xB03F80 vehicle_class_data_flag_bit1_set_bit0_clear_ecx: ECX = vehicle; classes 2 / 3 keep a flag byte at +0x2d4 / +0x508
// @port 0x00b03f80 0x00b03fc1 vehicle_class_data_flag_bit1_set_bit0_clear_ecx
unsafe fn i_b03f80(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let v = r.ecx;
        if v == 0 {
            return;
        }
        let info = rd(o(v, 0x84E4));
        let c = rd(o(info, 0x9C));
        r.eax = c;
        let p = if c == 2 {
            o(v, 0x2D4)
        } else if c == 3 {
            o(v, 0x508)
        } else {
            return;
        };
        r.eax = p as u32;
        let cl = (rb(p) & 0xFE) | 2;
        r.ecx = lo(r.ecx, cl as u32);
        wb(p, cl);
    }
}

// 0xB168F0 vehicle_interactions_find_slot_by_value_ecx_edx: ECX = vehicle, EDX = value; slot index (of 8, stride 0xa8) or -1
// @port 0x00b168f0 0x00b1690e vehicle_interactions_find_slot_by_value_ecx_edx
unsafe fn i_b168f0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut eax = 0u32;
        let mut ecx = r.ecx.wrapping_add(0x34C);
        loop {
            if rd(ecx as usize) == r.edx {
                break;
            }
            eax += 1;
            ecx = ecx.wrapping_add(0xA8);
            if (eax as i32) >= 8 {
                eax = u32::MAX;
                break;
            }
        }
        r.eax = eax;
        r.ecx = ecx;
    }
}

// 0xB71730 weapon_class_index_from_name: EDI = name; index in the 23-name table at 0xDD0160 or -1
// @port 0x00b71730 0x00b71759 weapon_class_index_from_name
unsafe fn i_b71730(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        let mut i = 0u32;
        loop {
            s.esi = i;
            let e = rd(i as usize * 4 + 0x00DD_0160);
            s.eax = e;
            cv(&mut s, STRCMP, &[e, r.edi], &below);
            if s.eax == 0 {
                s.eax = i;
                break;
            }
            i += 1;
            s.esi = i;
            if i >= 0x17 {
                s.eax = u32::MAX;
                break;
            }
        }
        s.out(r);
    }
}

// 0xB698B0 weapon_name_table_find_stdcall: [esp+4] = name; 0x14-byte records at [0x22d7b54], count at 0x22d7b50
// @port 0x00b698b0 0x00b698fc weapon_name_table_find_stdcall
unsafe fn i_b698b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = arg(a, 0);
        let below = bw(a, &[r.edi, r.esi, r.ebx]);
        let mut s = St::of(r);
        s.ebx = name;
        s.esi = 0;
        if (rd(0x022D_7B50) as i32) <= 0 {
            s.eax = 0;
            s.ebx = r.ebx;
            s.out(r);
            return;
        }
        let mut i = 0u32;
        let mut off = 0u32;
        loop {
            s.edi = off;
            s.esi = i;
            let base = rd(0x022D_7B54);
            s.eax = base;
            let e = rd(o(off, base));
            s.ecx = e;
            cv(&mut s, STRCMP, &[e, name], &below);
            if s.eax == 0 {
                s.eax = rd(0x022D_7B54);
                s.edx = i.wrapping_add(i.wrapping_mul(4));
                s.eax = s.eax.wrapping_add(s.edx.wrapping_mul(4));
                break;
            }
            i += 1;
            off = off.wrapping_add(0x14);
            s.esi = i;
            if (i as i32) >= rd(0x022D_7B50) as i32 {
                s.eax = 0;
                break;
            }
        }
        s.ebx = r.ebx;
        s.edi = r.edi;
        s.out(r);
    }
}

// 0xB8ABD0 vint_document_unlink: EAX = document; moves it from the list at 0x252a1ac to the list at 0x252a1a8
// @port 0x00b8abd0 0x00b8ac32 vint_document_unlink
unsafe fn i_b8abd0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let d = r.eax;
        let head1 = 0x0252_A1AC;
        let head2 = 0x0252_A1A8;
        if rd(head1) == d {
            let next = rd(d as usize);
            if next == d {
                wd(head1, 0);
            } else {
                wd(head1, next);
                unlink_neighbours(d);
            }
        } else {
            unlink_neighbours(d);
        }
        let ecx = rd(head2);
        wd(o(d, 4), 0);
        wd(d as usize, 0);
        if ecx == 0 {
            wd(d as usize, d);
            wd(o(d, 4), d);
            wd(head2, d);
        } else {
            let esi = rd(o(ecx, 4));
            wd(o(d, 4), esi);
            wd(d as usize, ecx);
            let esi = rd(o(ecx, 4));
            wd(esi as usize, d);
            wd(o(ecx, 4), d);
        }
        wd(o(d, 0x4C), 0);
        r.ecx = ecx;
        r.edx = 0;
    }
}

#[inline(always)]
unsafe fn unlink_neighbours(d: u32) {
    unsafe {
        let ecx = rd(o(d, 4));
        let edx = rd(d as usize);
        wd(ecx as usize, edx);
        let edx = rd(o(d, 4));
        let ecx = rd(d as usize);
        wd(o(ecx, 4), edx);
    }
}

// 0xB8B7B0 vint_render_documents_unsorted: draws every document of the list at 0x252a1ac
// @port 0x00b8b7b0 0x00b8b7d6 vint_render_documents_unsorted
unsafe fn i_b8b7b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        let mut esi = rd(0x0252_A1AC);
        s.esi = esi;
        if esi != 0 {
            loop {
                cv(&mut s, 0x00B8_ACF0, &[esi], &below);
                esi = rd(esi as usize);
                s.esi = esi;
                if esi == rd(0x0252_A1AC) || esi == 0 {
                    break;
                }
            }
        }
        s.esi = r.esi;
        s.out(r);
    }
}

// 0xB80020 tod_objects_unregister_all_gameplay_exit
// @port 0x00b80020 0x00b80067 tod_objects_unregister_all_gameplay_exit
unsafe fn i_b80020(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.edi, r.esi]);
        let mut s = St::of(r);
        let mut edi = rd(0x0319_F60C);
        s.edi = edi;
        if edi != 0 {
            loop {
                s.eax = rd(o(edi, 0x18));
                cv(&mut s, 0x00A8_B8F0, &[], &below);
                s.edx = 5;
                cv(&mut s, 0x004D_9620, &[edi, 0xFFFF], &below);
                edi = rd(o(edi, 0x34));
                s.edi = edi;
                if edi == rd(0x0319_F60C) || edi == 0 {
                    break;
                }
            }
        }
        s.esi = 0x0319_F600;
        cv(&mut s, 0x00B8_18E0, &[], &below);
        s.edi = r.edi;
        s.esi = r.esi;
        s.out(r);
    }
}

// 0xAC5FB0 vehicle_dirt_update
// @port 0x00ac5fb0 0x00ac5fe2 vehicle_dirt_update
unsafe fn i_ac5fb0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        cv(&mut s, 0x00AC_5EF0, &[], &below);
        s.eax = rd(0x02FA_A89C);
        let mut esi = s.eax;
        s.esi = esi;
        if esi != 0 {
            loop {
                if rb(o(esi, 0x6C)) != 0 {
                    cv(&mut s, 0x00AC_6010, &[esi], &below);
                    s.eax = rd(0x02FA_A89C);
                }
                esi = rd(o(esi, 0x7C));
                s.esi = esi;
                if esi == s.eax || esi == 0 {
                    break;
                }
            }
        }
        s.esi = r.esi;
        s.out(r);
    }
}

// 0xAE3E80 vehicle_info_extents_get_eax_ecx: EAX = info index, [esp+4] = out vec3 (min), ECX = out vec3 (max)
// @port 0x00ae3e80 0x00ae3ed7 vehicle_info_extents_get_eax_ecx
unsafe fn i_ae3e80(r: &mut Pushad, a: *const u32) {
    unsafe {
        let rec = r.eax.wrapping_mul(0x7D0).wrapping_add(0x02FA_D1FC);
        let out1 = arg(a, 0);
        let esi = if rb(o(rec, 0x78)) == 1 { rec } else { 0 };
        let p = rd(o(rd(o(rd(esi as usize), 0x3C)), 0x30));
        wd(out1 as usize, rd(p as usize));
        wd(o(out1, 4), rd(o(p, 4)));
        wd(o(out1, 8), rd(o(p, 8)));
        let p = rd(o(rd(o(rd(esi as usize), 0x3C)), 0x30));
        let q = o(p, 0xC) as u32;
        let ecx = r.ecx;
        wd(ecx as usize, rd(q as usize));
        let edx = rd(o(q, 4));
        wd(o(ecx, 4), edx);
        wd(o(ecx, 8), rd(o(q, 8)));
        r.eax = rd(o(q, 8));
        r.edx = edx;
    }
}

// 0xB07DF0 vehicle_interaction_rider_value_by_kind_eax
// @port 0x00b07df0 0x00b07e25 vehicle_interaction_rider_value_by_kind_eax
unsafe fn i_b07df0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[]);
        let mut s = St::of(r);
        cv(&mut s, 0x00B0_7A30, &[], &below);
        if s.eax == 0 {
            s.eax = u32::MAX;
            s.out(r);
            return;
        }
        let e = s.eax;
        let k = rd(o(e, 4));
        s.ecx = k;
        if k == 1 {
            s.eax = rd(o(e, 0x60));
        } else if k == 2 {
            let c = rd(o(e, 0x84));
            s.ecx = c;
            s.eax = if c == u32::MAX { rd(o(e, 0x28)) } else { c };
        } else if k == 3 {
            s.eax = rd(o(e, 0x28));
        } else {
            s.eax = u32::MAX;
        }
        s.out(r);
    }
}

// 0x613F50 vehicle_class_name_parse_stricmp: EDI = name; index in a 6-entry local table of names or -1
// @port 0x00613f50 0x00613faf vehicle_class_name_parse_stricmp
unsafe fn i_613f50(r: &mut Pushad, a: *const u32) {
    unsafe {
        const T: [u32; 6] = [0x00DF_5658, 0x00DF_5660, 0x00DF_5668, 0x00DF_5670, 0x00DE_F968, 0x00DF_5678];
        let below = bw(a, &[r.esi, T[0], T[1], T[2], T[3], T[4], T[5]]);
        let mut s = St::of(r);
        let mut i = 0u32;
        loop {
            s.esi = i;
            let e = T[i as usize];
            s.eax = e;
            cv(&mut s, STRCMP, &[e, r.edi], &below);
            if s.eax == 0 {
                s.eax = i;
                break;
            }
            i += 1;
            s.esi = i;
            if (i as i32) >= 6 {
                s.eax = u32::MAX;
                break;
            }
        }
        s.out(r);
    }
}

// 0x73B790 vint_document_close_current_2527e88: closes the current document, then tail jmp to the unlink
// @port 0x0073b790 0x0073b7de vint_document_close_current_2527e88
unsafe fn i_73b790(r: &mut Pushad, a: *const u32) {
    unsafe {
        let h = rd(0x0252_7E88);
        r.eax = h;
        r.ecx = h & 0xFFFF;
        if h == 0 {
            return;
        }
        if (h & 0xFFFF) >= 0xC {
            return;
        }
        let esi = (h & 0xFFFF).wrapping_mul(0x57C).wrapping_add(0x0319_F6B0);
        if rd(o(esi, 0x4C)) != h {
            return;
        }
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        s.esi = esi;
        cv(&mut s, 0x00B9_1400, &[esi], &below);
        s.eax = rd(0x0252_A1EC);
        if s.eax != 0 {
            let f = s.eax;
            let (w, n) = mkw(&[esi], &below);
            s.calli(f, &w[..n]);
        }
        cv(&mut s, 0x00B8_A9F0, &[], &below);
        s.eax = esi;
        s.esi = r.esi;
        s.call(0x00B8_ABD0, &tail4(a));
        s.out(r);
    }
}

// 0x4C2D30 vehicle_deferred_calls_flush: runs the queued calls (0x38-byte entries at 0x261fff0) once
// @port 0x004c2d30 0x004c2db5 vehicle_deferred_calls_flush
unsafe fn i_4c2d30(r: &mut Pushad, a: *const u32) {
    unsafe {
        if rd(0x0252_6D08) != 0 {
            return;
        }
        let below = bw(a, &[r.edi, r.esi, r.ecx]);
        let mut s = St::of(r);
        s.edi = 0;
        if (rd(0x0252_6D18) as i32) > 0 {
            let mut esi = 0x0262_2040u32;
            let mut i = 0u32;
            loop {
                s.edi = i;
                s.esi = esi;
                let h = rd(o(esi, 0u32.wrapping_sub(0x24)));
                s.ecx = h;
                if h != 0 {
                    let v = rd(o((h & 0xFFF).wrapping_shl(4), POOL_BASE as u32));
                    s.eax = v;
                    if v != 0 && rd(o(v, 0x44)) == h && rd(o(v, 0x4C)) == 5 {
                        let a6 = rd(o(esi, 0xC));
                        let a5 = esi.wrapping_sub(0xC);
                        let a4 = rd(o(esi, 0u32.wrapping_sub(0x10)));
                        let a3 = rd(o(esi, 0u32.wrapping_sub(0x14)));
                        let a2 = esi.wrapping_sub(0x20);
                        s.edx = rd(o(esi, 0u32.wrapping_sub(0x28)));
                        s.ecx = esi;
                        cv(&mut s, 0x00AA_A540, &[v, h, a2, a3, a4, a5, a6], &below);
                    }
                }
                i += 1;
                esi = esi.wrapping_add(0x38);
                s.edi = i;
                s.esi = esi;
                if (i as i32) >= rd(0x0252_6D18) as i32 {
                    break;
                }
            }
        }
        wd(0x0252_6D18, 0);
        s.edi = r.edi;
        s.esi = r.esi;
        s.out(r);
        r.ecx = below[2];
    }
}

// 0x4B11F0 districts_ownership_refresh
// @port 0x004b11f0 0x004b12ae districts_ownership_refresh
unsafe fn i_4b11f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let al = rb(0x0140_E72F);
        let ecx0 = r.ecx;
        let mut s = St::of(r);
        s.eax = lo(r.eax, al as u32);
        if rb(0x00E9_96E7) == al {
            r.eax = s.eax;
            return;
        }
        wb(0x00E9_96E7, al);
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx, r.ecx]);
        let cnt = rd(0x0252_6C90);
        s.eax = cnt;
        s.edx = 0;
        if (cnt as i32) > 0 {
            let mut esi = rd(0x0252_6C94).wrapping_add(0x58);
            let ebp = rd(0x0252_8C14);
            let mut edi = 0x027A_BD0Cu32;
            s.ebp = ebp;
            s.ebx = cnt;
            loop {
                s.esi = esi;
                s.edi = edi;
                let cl: u32 = if rd(o(esi, 0u32.wrapping_sub(0xC))) == 0 && (rb(esi as usize) & 1) == 0 { 1 } else { 0 };
                s.ecx = lo(s.ecx, cl);
                let go: bool;
                if ebp != 0 {
                    cv(&mut s, 0x0080_FCF0, &[ebp], &below);
                    if (s.eax & 0xFF) != 0 {
                        go = cl != 0;
                    } else if rd(o(edi, 0u32.wrapping_sub(4))) != 0 {
                        go = false;
                    } else {
                        go = (rb(edi as usize) & 4) == 0;
                    }
                } else {
                    go = cl != 0;
                }
                if go {
                    let e = rd(o(esi, 0x48)).wrapping_add(s.edx);
                    s.eax = e;
                    s.edx = if (e as i32) < 0 { u32::MAX } else { 0 };
                    if s.edx == 0 {
                        s.edx = if e > 0x7735_9400 { 0x7735_9400 } else { e };
                    } else if e < 0x88CA_6C00 {
                        s.edx = 0x88CA_6C00;
                    } else {
                        s.edx = e;
                    }
                }
                edi = edi.wrapping_add(0xC);
                esi = esi.wrapping_add(0xA8);
                s.ebx = s.ebx.wrapping_sub(1);
                if s.ebx == 0 {
                    break;
                }
            }
        }
        let e = s.edx;
        cv(&mut s, 0x0054_8D70, &[e], &below);
        s.ebx = r.ebx;
        s.ebp = r.ebp;
        s.edi = r.edi;
        s.esi = r.esi;
        s.out(r);
        r.ecx = ecx0;
    }
}

// 0x4AA930 chunk_pool_pick: [esp+4] = size; the pool entry (0x58-byte) to use, or 0
// @port 0x004aa930 0x004aa9f0 chunk_pool_pick
unsafe fn i_4aa930(r: &mut Pushad, a: *const u32) {
    unsafe {
        let al = rb(0x0252_8B48);
        r.eax = lo(r.eax, al as u32);
        if al == 1 {
            let cl = rb(0x0252_8B49);
            r.ecx = lo(r.ecx, cl as u32);
            if cl == 0 {
                r.eax = rd(0x00FA_23AC);
                return;
            }
        }
        let mut ecx = rd(0x00F6_FBC4);
        let mut edx = ecx;
        let mut eax = 0u32;
        if (ecx as i32) > 0 {
            loop {
                let esi = rd(eax.wrapping_mul(4).wrapping_add(0x00F6_FBD8) as usize);
                if (rb(o(esi, 0x1C)) & 3) != 0 {
                    edx = edx.wrapping_sub(1);
                }
                eax = eax.wrapping_add(1);
                if (eax as i32) >= (ecx as i32) {
                    break;
                }
            }
        }
        r.ecx = ecx;
        r.edx = edx;
        r.eax = eax;
        if (edx as i32) >= 3 {
            r.eax = 0;
            return;
        }
        let e = rd(0x00F7_894C);
        r.eax = e;
        if e != 0 && (rd(o(e, 8)) as i32) <= 1 && rd(o(e, 0xB4)) == 0 {
            let a0 = arg(a, 0);
            r.edx = a0;
            if a0 > rd(0x0277_18D0) {
                r.eax = 0x0277_307C;
                return;
            }
        }
        let below = bw(a, &[r.edi, r.esi]);
        let mut s = St::of(r);
        let mut esi = 0x0277_1894u32;
        let mut edi = 0u32;
        loop {
            s.esi = esi;
            s.edi = edi;
            s.eax = rd(esi as usize);
            s.edx = rd(o(s.eax, 0xC));
            s.ecx = esi;
            let f = s.edx;
            s.calli(f, &below);
            ecx = rd(o(esi, 0x3C)).wrapping_sub(s.eax);
            s.ecx = ecx;
            if ecx == 0 {
                s.eax = edi.wrapping_mul(0x58).wrapping_add(0x0277_1894);
                s.edi = r.edi;
                s.esi = r.esi;
                s.out(r);
                return;
            }
            esi = esi.wrapping_add(0x58);
            edi = edi.wrapping_add(1);
            if (esi as i32) >= 0x0277_199C {
                break;
            }
        }
        s.edx = rd(0x0277_1944);
        s.eax = rd(o(s.edx, 0xC));
        s.ecx = 0x0277_1944;
        let f = s.eax;
        s.calli(f, &below);
        s.eax = 0;
        s.edi = r.edi;
        s.esi = r.esi;
        s.out(r);
    }
}

// 0xA17600 nav_chunk_list_add_stack: [esp+4] = value; appends a 12-byte entry (max 1000) to the table at 0x21fc220
// @port 0x00a17600 0x00a17630 nav_chunk_list_add_stack
unsafe fn i_a17600(r: &mut Pushad, a: *const u32) {
    unsafe {
        let n = rd(0x021F_F100);
        r.ecx = n;
        if (n as i32) >= 0x3E8 {
            return;
        }
        let e = n.wrapping_mul(3).wrapping_mul(4).wrapping_add(0x021F_C220);
        r.eax = e;
        wd(0x021F_F100, n.wrapping_add(1));
        let v = arg(a, 0);
        wd(e as usize, v);
        r.ecx = 0;
        wd(o(e, 4), 0);
        wd(o(e, 8), 0);
    }
}

// 0xA18340 game_init_table_2e400d8_links: 512 entries of 0x34 bytes get their link pointers
// @port 0x00a18340 0x00a18378 game_init_table_2e400d8_links
unsafe fn i_a18340(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut eax = 0x02E4_00D8u32;
        let mut ecx = 0u32;
        let mut edx = 0u32;
        for _ in 0..0x200 {
            edx = ecx.wrapping_add(0x02E4_68D0);
            wd(o(eax, 0u32.wrapping_sub(8)), edx);
            edx = ecx.wrapping_add(0x02E4_98D0);
            wd(o(eax, 0u32.wrapping_sub(4)), edx);
            wd(eax as usize, edx);
            wd(o(eax, 4), 2);
            eax = eax.wrapping_add(0x34);
            ecx = ecx.wrapping_add(0x18);
        }
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
    }
}

// 0x94EAB0 spawn_list_215e090_process_all: calls 0x94e820 (EDI = entry, ESI = next) for every entry
// @port 0x0094eab0 0x0094eae1 spawn_list_215e090_process_all
unsafe fn i_94eab0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.edi, r.esi, r.ecx]);
        let mut s = St::of(r);
        let mut edi = rd(0x0215_E090);
        s.edi = edi;
        while edi != 0 {
            let eax = rd(edi as usize);
            let nxt = if eax != rd(0x0215_E090) { eax } else { 0 };
            s.eax = eax;
            s.esi = nxt;
            s.edi = edi;
            cv(&mut s, 0x0094_E820, &[], &below);
            edi = nxt;
            s.edi = edi;
        }
        s.edi = r.edi;
        s.esi = r.esi;
        s.out(r);
        r.ecx = below[2];
    }
}

// 0x957460 game_init_notoriety_spawn_throwables
// @port 0x00957460 0x0095754f game_init_notoriety_spawn_throwables
unsafe fn i_957460(r: &mut Pushad, a: *const u32) {
    unsafe {
        const V: [u32; 17] = [
            0x00EB_5378, 0x00EB_5630, 0x00EB_63C8, 0x00EB_6688, 0x00EB_6948, 0x00EB_6C00, 0x00EB_6EB8, 0x00EB_7170, 0x00EB_76E0, 0x00EB_5BA0,
            0x00EB_5E58, 0x00EB_6110, 0x027A_5A18, 0x027A_5CC8, 0x027A_5368, 0x029D_BFE8, 0x0279_AB50,
        ];
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        cv(&mut s, 0x0092_49D0, &[], &below);
        for (i, v) in V.iter().enumerate() {
            wd(0x0215_E578 + 4 * i, *v);
        }
        let mut esi = 0x0215_E578u32;
        loop {
            s.esi = esi;
            s.ecx = rd(esi as usize);
            s.eax = rd(s.ecx as usize);
            s.edx = rd(o(s.eax, 0x1C));
            let f = s.edx;
            s.calli(f, &below);
            esi = esi.wrapping_add(4);
            if (esi as i32) >= 0x0215_E5BC {
                break;
            }
        }
        s.esi = esi;
        cv(&mut s, 0x00B7_16E0, &[0x00DD_78C0], &below);
        wd(0x0252_95DC, s.eax);
        cv(&mut s, 0x00B7_16E0, &[0x00DE_A9D8], &below);
        wd(0x0252_95D8, s.eax);
        s.esi = r.esi;
        s.out(r);
    }
}

// 0x9F9E50 general_mover_create_eax_stack: EAX = parent (or 0), [esp+4] = ecx for the init call, [esp+8], [esp+0xc]
// @port 0x009f9e50 0x009f9e95 general_mover_create_eax_stack
unsafe fn i_9f9e50(r: &mut Pushad, a: *const u32) {
    unsafe {
        let a0 = arg(a, 0);
        let a1 = arg(a, 1);
        let a2 = arg(a, 2);
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        let mut s = St::of(r);
        s.ebx = a2;
        s.ebp = a1;
        s.edi = r.eax;
        if r.eax == 0 {
            s.ecx = rd(o(a1, 0x18));
            s.eax = (a2 & 0xFFFF).wrapping_mul(9);
            s.edi = rd(o(s.ecx, 0u32.wrapping_add(s.eax.wrapping_mul(4)).wrapping_add(0x20)));
        }
        cv(&mut s, 0x009F_7700, &[], &below);
        s.esi = s.eax;
        if s.esi == 0 {
            s.edi = r.edi;
            s.esi = r.esi;
            s.ebp = r.ebp;
            s.ebx = r.ebx;
            s.out(r);
            return;
        }
        s.ecx = a0;
        let (esi, edi) = (s.esi, s.edi);
        cv(&mut s, 0x009F_9EA0, &[esi, edi, a1, a2, 0], &below);
        s.eax = esi;
        s.edi = r.edi;
        s.esi = r.esi;
        s.ebp = r.ebp;
        s.ebx = r.ebx;
        s.out(r);
    }
}

// 0x9C3F90 human_weapon_max_reserve_eax_ecx_stack: EAX = human, ECX = value; tail jmp to 0x9c3f50 with ECX in the first stack slot
// @port 0x009c3f90 0x009c3faa human_weapon_max_reserve_eax_ecx_stack
unsafe fn i_9c3f90(r: &mut Pushad, a: *const u32) {
    unsafe {
        if arg(a, 0) == 0 || r.eax == 0 {
            r.eax = 0;
            return;
        }
        r.eax = rd(o(r.eax, 8));
        wd(a as usize, r.ecx);
        let mut s = St::of(r);
        s.call(0x009C_3F50, &tail4(a));
        out_acd(&s, r);
    }
}

// 0x9C3EA0 weapon_reserve_ammo: ESI = human, EDI = weapon, [esp+4] = flag
// @port 0x009c3ea0 0x009c3f0b weapon_reserve_ammo
unsafe fn i_9c3ea0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebx = arg(a, 0);
        if r.esi == 0 || r.edi == 0 {
            r.eax = 0;
            return;
        }
        r.eax = 1;
        if rd(o(r.esi, 0x4C)) != 1 || rb(o(r.esi, 0x3CC)) != 1 {
            r.eax = 0x7FFF_FFFF;
            return;
        }
        let below = bw(a, &[r.ebx]);
        let mut s = St::of(r);
        s.ebx = ebx;
        s.eax = r.edi;
        cv(&mut s, 0x00B7_2CE0, &[ebx], &below);
        if (s.eax & 0xFF) != 0 {
            s.eax = 0x7FFF_FFFF;
            s.ebx = r.ebx;
            s.out(r);
            return;
        }
        s.ecx = r.esi;
        cv(&mut s, 0x0092_6600, &[], &below);
        if (s.eax & 0xFF) != 0 {
            let info = rd(o(r.edi, 8));
            s.eax = info;
            if rd(o(info, 0x34)) != 0x16 {
                s.ecx = rd(o(r.esi, 0x11DC));
                s.eax = r.edi;
                cv(&mut s, 0x00B6_8F20, &[ebx], &below);
                s.ebx = r.ebx;
                s.out(r);
                return;
            }
        }
        s.eax = if (ebx & 0xFF) == 0 { rd(o(r.edi, 0x14)) } else { rd(o(r.edi, 0x1C)) };
        s.ebx = r.ebx;
        s.out(r);
    }
}

// 0x9C3D40 weapon_add_reserve_ammo: EAX = amount, ECX = flag byte, [esp+4] = human, [esp+8] = weapon, [esp+0xc]
// @port 0x009c3d40 0x009c3ddf weapon_add_reserve_ammo
unsafe fn i_9c3d40(r: &mut Pushad, a: *const u32) {
    unsafe {
        let human = arg(a, 0);
        r.edx = human;
        let weapon = arg(a, 1);
        if (r.eax as i32) <= 0 {
            r.eax = 0;
            return;
        }
        if human != 0 && rd(o(human, 0x4C)) == 1 && rb(o(human, 0x3CC)) == 1 {
            let info = rd(o(weapon, 8));
            if rd(o(info, 0x34)) != 0x16 {
                let a2 = arg(a, 2);
                let below = bw(a, &[r.edi, r.esi]);
                let mut s = St::of(r);
                let n = rd(o(human, 0x11DC));
                s.ecx = weapon;
                cv(&mut s, 0x00B6_9150, &[n, r.ecx, a2], &below);
                s.edi = r.edi;
                s.out(r);
                return;
            }
        }
        let cl = r.ecx & 0xFF;
        let mut edx = rd(o(weapon, 8));
        edx = if cl != 0 { rd(o(edx, 0xD8)) } else { rd(o(edx, 0xD4)) };
        r.edx = edx;
        if edx == 0 {
            r.eax = 0;
            return;
        }
        let slot = if cl != 0 { o(weapon, 0x1C) } else { o(weapon, 0x14) };
        let c1 = rb(0x0252_8B48);
        let mut ecx = if c1 == 1 && rb(0x0252_8B49) == 0 { rd(o(edx, 0x10)) } else { rd(o(edx, 0xC)) };
        let cur = rd(slot);
        ecx = ecx.wrapping_sub(cur);
        let mut eax = r.eax;
        if !((ecx as i32) >= (eax as i32)) {
            eax = ecx;
        }
        let new = cur.wrapping_add(eax);
        wd(slot, new);
        r.eax = eax;
        r.ecx = ecx;
        r.edx = new;
    }
}

// 0xB97910 vint_document_object_find: EDX = name hash, ESI = owner; walks the bucket at 0x22ef2b8 + (hash & 0x3f) * 4
// @port 0x00b97910 0x00b97943 vint_document_object_find
unsafe fn i_b97910(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let edx = r.edx;
        if edx == 0 {
            r.eax = 0;
            return;
        }
        let head = rd(((edx & 0x3F) as usize) * 4 + 0x022E_F2B8);
        r.ecx = head;
        let mut eax = head;
        if eax == 0 {
            r.eax = 0;
            return;
        }
        loop {
            if rd(o(eax, 0x28)) == edx && (rd(o(eax, 0x30)) == r.esi || r.esi == 0) {
                r.eax = eax;
                return;
            }
            eax = rd(o(eax, 0xC));
            if eax == head || eax == 0 {
                r.eax = 0;
                return;
            }
        }
    }
}

// 0xB97970 vint_object_find_by_hash: EDX = name hash, ESI = owner; walks the bucket at 0x22ef1b8 + (hash & 0x3f) * 4
// @port 0x00b97970 0x00b979a9 vint_object_find_by_hash
unsafe fn i_b97970(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let edx = r.edx;
        if edx == 0 || r.esi == 0 {
            r.eax = 0;
            return;
        }
        let head = rd(((edx & 0x3F) as usize) * 4 + 0x022E_F1B8);
        r.ecx = head;
        let mut eax = head;
        if eax == 0 {
            r.eax = 0;
            return;
        }
        loop {
            if rd(o(eax, 0x30)) == r.esi && rd(o(eax, 0x2C)) == edx {
                r.eax = eax;
                return;
            }
            eax = rd(o(eax, 4));
            if eax == head || eax == 0 {
                r.eax = 0;
                return;
            }
        }
    }
}

// 0xB95290 vint_dataitems_notify_all: calls 0xb952f0 (ESI = item) on every item of the list at 0x252a1f4
// @port 0x00b95290 0x00b952b6 vint_dataitems_notify_all
unsafe fn i_b95290(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        let mut esi = rd(0x0252_A1F4);
        s.esi = esi;
        if esi != 0 {
            loop {
                cv(&mut s, 0x00B9_52F0, &[], &below);
                esi = rd(o(esi, 0xC));
                s.esi = esi;
                if esi == rd(0x0252_A1F4) || esi == 0 {
                    break;
                }
            }
        }
        s.esi = r.esi;
        s.out(r);
    }
}

// 0xB982E0 vint_property_set_hash_names: ESI = {+0 records (0x24 bytes), +4 count}; stores the hash of each record's name
// @port 0x00b982e0 0x00b98314 vint_property_set_hash_names
unsafe fn i_b982e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        if rd(r.esi as usize) == 0 {
            return;
        }
        let n = rd(o(r.esi, 4));
        if n == 0 {
            return;
        }
        let below = bw(a, &[r.edi, r.ebx]);
        let mut s = St::of(r);
        let mut ebx = 0u32;
        let mut edi = 0u32;
        loop {
            s.ebx = ebx;
            s.edi = edi;
            s.eax = rd(r.esi as usize);
            s.ecx = rd(o(edi, s.eax));
            cv(&mut s, 0x00BD_C9B0, &[], &below);
            s.ecx = rd(r.esi as usize);
            wd(o(edi.wrapping_add(s.ecx), 0x18), s.eax);
            s.edx = rd(r.esi as usize);
            wd(o(edi.wrapping_add(s.edx), 0x1C), ebx);
            ebx = ebx.wrapping_add(1);
            edi = edi.wrapping_add(0x24);
            if ebx >= rd(o(r.esi, 4)) {
                break;
            }
        }
        s.ebx = r.ebx;
        s.edi = r.edi;
        s.out(r);
    }
}

// 0xB978A0 vint_object_find_property: ECX = name, ESI = object; the property record through the type table, or 0
// @port 0x00b978a0 0x00b978df vint_object_find_property
unsafe fn i_b978a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        if r.ecx == 0 {
            r.eax = 0;
            return;
        }
        let below = bw(a, &[r.edi]);
        let mut s = St::of(r);
        cv(&mut s, 0x00BD_C9B0, &[], &below);
        s.edi = s.eax;
        let hash = s.eax;
        s.eax = rd(r.esi as usize);
        s.edx = rd(o(s.eax, 0x1C));
        s.ecx = r.esi;
        let f = s.edx;
        s.calli(f, &below);
        let idx = s.eax;
        if idx >= rd(0x0252_A270) {
            s.eax = 0;
        } else {
            let e = idx.wrapping_shl(4).wrapping_add(0x022F_2370);
            s.eax = e;
            if e == 0 {
                s.eax = 0;
            } else {
                s.eax = rd(o(e, 8));
                if s.eax != 0 {
                    cv(&mut s, 0x00B9_8000, &[hash], &below);
                } else {
                    s.eax = 0;
                }
            }
        }
        s.edi = r.edi;
        s.out(r);
    }
}

// 0xB97810 vint_object_set_property_by_name: ECX = name, ESI = object, [esp+4] / [esp+8] = value arguments
// @port 0x00b97810 0x00b9785c vint_object_set_property_by_name ret 8
unsafe fn i_b97810(r: &mut Pushad, a: *const u32) {
    unsafe {
        if r.ecx == 0 {
            r.eax = lo(r.eax, 0);
            return;
        }
        let below = bw(a, &[r.edi]);
        let mut s = St::of(r);
        cv(&mut s, 0x00BD_C9B0, &[], &below);
        let hash = s.eax;
        s.edi = hash;
        s.eax = rd(r.esi as usize);
        s.edx = rd(o(s.eax, 0x1C));
        s.ecx = r.esi;
        let f = s.edx;
        s.calli(f, &below);
        let idx = s.eax;
        if idx >= rd(0x0252_A270) {
            s.eax = lo(idx, 0);
            s.edi = r.edi;
            s.out(r);
            return;
        }
        let e = idx.wrapping_shl(4).wrapping_add(0x022F_2370);
        s.eax = e;
        if e == 0 {
            s.eax = lo(e, 0);
            s.edi = r.edi;
            s.out(r);
            return;
        }
        let ent = rd(o(e, 8));
        s.eax = ent;
        if ent == 0 {
            s.eax = lo(ent, 0);
            s.edi = r.edi;
            s.out(r);
            return;
        }
        let a0 = arg(a, 0);
        let a1 = arg(a, 1);
        s.ecx = a0;
        s.eax = hash;
        cv(&mut s, 0x00B9_8150, &[ent, r.esi, a1], &below);
        s.edi = r.edi;
        s.out(r);
    }
}

// 0xB92670 vint_decode_wide_string: EAX = packed source (0x80 header), EDX = destination, [esp+4] = capacity in wide chars
// @port 0x00b92670 0x00b926ce vint_decode_wide_string
unsafe fn i_b92670(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut eax = r.eax;
        let mut edx = r.edx;
        if eax == 0 || edx == 0 || rb(eax as usize) != 0x80 {
            r.eax = lo(eax, 0);
            return;
        }
        let mut ecx = arg(a, 0);
        eax = eax.wrapping_add(1);
        let esi = edx.wrapping_add(ecx.wrapping_mul(2)).wrapping_sub(2);
        ecx = lo(ecx, rb(eax as usize) as u32);
        if (ecx & 0xFF) != 8 {
            loop {
                if edx >= esi {
                    break;
                }
                if (ecx & 2) != 0 {
                    wb(edx as usize, 0);
                } else {
                    ecx = lo(ecx, rb(o(eax, 1)) as u32);
                    wb(edx as usize, ecx as u8);
                }
                if (rb(eax as usize) & 4) != 0 {
                    wb(o(edx, 1), 0);
                } else {
                    ecx = lo(ecx, rb(o(eax, 2)) as u32);
                    wb(o(edx, 1), ecx as u8);
                }
                ecx = lo(ecx, rb(o(eax, 3)) as u32);
                eax = eax.wrapping_add(3);
                edx = edx.wrapping_add(2);
                if (ecx & 0xFF) == 8 {
                    break;
                }
            }
        }
        wb(edx as usize, 0);
        wb(o(edx, 1), 0);
        r.eax = lo(eax, 1);
        r.ecx = ecx;
        r.edx = edx;
    }
}

// 0xB8AD80 vint_document_alloc: EAX = flag; takes a free document from the list at 0x252a1a8 and links it into 0x252a1ac
// @port 0x00b8ad80 0x00b8ae0b vint_document_alloc
unsafe fn i_b8ad80(r: &mut Pushad, a: *const u32) {
    unsafe {
        if r.eax == 0 {
            r.eax = 0;
            return;
        }
        let esi = rd(0x0252_A1A8);
        if esi == 0 {
            r.eax = 0;
            return;
        }
        let below = bw(a, &[r.edi, r.esi, r.ecx]);
        let mut s = St::of(r);
        let edi = o(esi, 4) as u32;
        s.esi = esi;
        s.edi = edi;
        s.ecx = rd(esi as usize);
        if s.ecx == esi {
            wd(0x0252_A1A8, 0);
        } else {
            s.edx = rd(esi as usize);
            wd(0x0252_A1A8, s.ecx);
            s.ecx = rd(edi as usize);
            wd(s.ecx as usize, s.edx);
            s.ecx = rd(esi as usize);
            s.edx = rd(edi as usize);
            wd(o(s.ecx, 4), s.edx);
        }
        s.ecx = esi;
        wd(edi as usize, 0);
        wd(esi as usize, 0);
        cv(&mut s, 0x00B8_B580, &[], &below);
        if (s.eax & 0xFF) == 0 {
            s.eax = esi;
            cv(&mut s, 0x00B8_A980, &[], &below);
            s.eax = 0;
        } else {
            s.eax = rd(0x0252_A1AC);
            if s.eax == 0 {
                wd(esi as usize, esi);
                wd(edi as usize, esi);
                wd(0x0252_A1AC, esi);
            } else {
                let head = s.eax;
                s.ecx = rd(o(head, 4));
                wd(esi as usize, head);
                wd(edi as usize, s.ecx);
                s.edx = rd(o(head, 4));
                wd(s.edx as usize, esi);
                wd(o(head, 4), esi);
            }
            s.eax = esi;
        }
        s.edi = r.edi;
        s.esi = r.esi;
        s.out(r);
        r.ecx = below[2];
    }
}

#[inline(always)]
unsafe fn ww(p: usize, v: u16) {
    unsafe { std::ptr::write_volatile(p as *mut u16, v) }
}

// 0xA7C910 world_grid_entries_pack_edx: EDX = output pairs; copies two fields of each 0x20-byte entry at [0x2223dec]
// @port 0x00a7c910 0x00a7c953 world_grid_entries_pack_edx
unsafe fn i_a7c910(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let n = rd(0x0222_5A24);
        r.eax = n;
        if (n as i32) <= 0 {
            return;
        }
        let mut ecx = rd(0x0222_3DEC).wrapping_add(0x18);
        let mut edx = r.edx.wrapping_add(4);
        for _ in 0..n {
            let v = rd(o(ecx, 0u32.wrapping_sub(0x14)));
            wd(o(edx, 0u32.wrapping_sub(4)), v);
            let w = if rb(ecx as usize) == 0 { rd(o(ecx, 4)) } else { rd(o(ecx, 0u32.wrapping_sub(8))) };
            wd(edx as usize, w);
            ecx = ecx.wrapping_add(0x20);
            edx = edx.wrapping_add(8);
        }
        r.ecx = ecx;
        r.edx = edx;
    }
}

// 0xA8FA90 tree_instance_node_alloc_vtable_e448a4: allocates 0x60 bytes through the allocator at 0x2791848
// @port 0x00a8fa90 0x00a8fab1 tree_instance_node_alloc_vtable_e448a4
unsafe fn i_a8fa90(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[]);
        let mut s = St::of(r);
        s.eax = rd(0x0279_1848);
        s.edx = rd(o(s.eax, 0x1C));
        s.ecx = 0x0279_1848;
        let f = s.edx;
        let (w, n) = mkw(&[0x60, 0], &below);
        s.calli(f, &w[..n]);
        if s.eax == 0 {
            s.out(r);
            return;
        }
        wd(s.eax as usize, 0x00E4_48A4);
        s.out(r);
    }
}

// 0xB959A0 vint_element_register_type
// @port 0x00b959a0 0x00b95a58 vint_element_register_type
unsafe fn i_b959a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.esi]);
        let below2 = bw(a, &[]);
        let mut s = St::of(r);
        let esi = 0x031B_B0F0u32;
        s.esi = esi;
        wd(0x031B_B0F8, u32::MAX);
        wd(0x031B_B0F0, 0x00EB_DD50);
        wd(0x031B_B0F4, 0xF);
        cv(&mut s, 0x00B9_82E0, &[], &below);
        let n = rd(0x0252_A270);
        s.ecx = n;
        let idx: u32;
        if n >= 0x20 {
            idx = u32::MAX;
            s.eax = idx;
        } else {
            let e = n.wrapping_shl(4);
            s.eax = e;
            s.edx = n;
            s.ecx = n.wrapping_add(1);
            wd(o(e, 0x022F_2370), 0x00E4_D130);
            wd(o(e, 0x022F_2374), u32::MAX);
            wd(o(e, 0x022F_2378), esi);
            wd(0x0252_A270, s.ecx);
            s.eax = n;
            idx = n;
        }
        let p = rd(0x00EB_DF6C);
        s.esi = p;
        wd(0x00E8_6E8C, idx);
        s.edx = rd(p as usize);
        if s.edx < u32::MAX && rd(0x00EB_DF70) != 0 {
            cv(&mut s, 0x00B9_D7E0, &[0x00E4_D0C4, 0x00EB_DF70], &below);
        }
        s.edx = rd(p as usize);
        s.esi = r.esi;
        if s.edx < u32::MAX && rd(0x00EB_DF78) != 0 {
            cv(&mut s, 0x00B9_D7E0, &[0x00E4_D124, 0x00EB_DF78], &below2);
        }
        s.eax = lo(s.eax, 1);
        s.out(r);
    }
}

// 0xB9C450 vint_element_group_register_type
// @port 0x00b9c450 0x00b9c4e7 vint_element_group_register_type
unsafe fn i_b9c450(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        s.eax = rd(0x00EB_DF6C);
        s.ecx = rd(s.eax as usize);
        wd(0x031B_E6E0, s.ecx);
        wd(0x031B_E6D8, 0x00EB_DF80);
        wd(0x031B_E6DC, 4);
        s.esi = 0x031B_E6D8;
        cv(&mut s, 0x00B9_82E0, &[], &below);
        let n = rd(0x0252_A270);
        s.ecx = n;
        s.edx = rd(0x00EB_DF6C);
        let esi = rd(s.edx as usize);
        s.esi = esi;
        if n >= 0x20 {
            s.edx = u32::MAX;
        } else {
            let e = n.wrapping_shl(4);
            s.eax = e;
            s.edx = n;
            s.ecx = n.wrapping_add(1);
            wd(o(e, 0x022F_2370), 0x00E3_99BC);
            wd(o(e, 0x022F_2374), esi);
            wd(o(e, 0x022F_2378), 0x031B_E6D8);
            wd(0x0252_A270, s.ecx);
        }
        wd(0x00E8_6E7C, s.edx);
        cv(&mut s, 0x00B9_CA60, &[], &below);
        s.eax = rd(0x00E8_6E7C);
        s.esi = r.esi;
        if s.eax < rd(0x0252_A270) {
            s.eax = s.eax.wrapping_shl(4);
            wd(o(s.eax, 0x022F_237C), 0x00EB_E014);
        }
        s.eax = lo(s.eax, 1);
        s.out(r);
    }
}

// 0xB9E930 vint_tween_resolve_target: EDI = tween; re-resolves the target object and property
// @port 0x00b9e930 0x00b9e9ec vint_tween_resolve_target
unsafe fn i_b9e930(r: &mut Pushad, a: *const u32) {
    unsafe {
        let edi = r.edi;
        let below = bw(a, &[r.esi, r.ebx]);
        let below1 = bw(a, &[r.ebx]);
        let mut s = St::of(r);
        s.eax = rd(o(edi, 0x84));
        s.ebx = 0;
        if s.eax != 0 {
            s.ecx = rd(o(edi, 0x88));
            if s.ecx != rd(o(s.eax, 0x28)) {
                wd(o(edi, 0x84), 0);
                wd(o(edi, 0x94), 0);
            }
        }
        if rd(o(edi, 0x84)) == 0 {
            s.edx = rd(o(edi, 0x88));
            if s.edx != 0 {
                s.esi = rd(o(edi, 0x30));
                cv(&mut s, 0x00B9_7910, &[], &below);
                wd(o(edi, 0x84), s.eax);
                wd(o(edi, 0x94), 0);
            }
            if rd(o(edi, 0x84)) == 0 {
                s.edx = rd(o(edi, 0x8C));
                if s.edx != 0 {
                    s.esi = rd(o(edi, 0x30));
                    cv(&mut s, 0x00B9_7970, &[], &below);
                    wd(o(edi, 0x84), s.eax);
                    if s.eax != 0 {
                        s.edx = rd(o(s.eax, 0x28));
                        wd(o(edi, 0x88), s.edx);
                        wd(o(edi, 0x94), 0);
                    }
                }
            }
        }
        s.ecx = rd(o(edi, 0x84));
        s.esi = r.esi;
        if s.ecx != 0 && rd(o(edi, 0x94)) == 0 {
            s.eax = rd(o(edi, 0x90));
            if s.eax != 0 {
                let p = s.eax;
                cv(&mut s, 0x00B9_78E0, &[p], &below1);
                wd(o(edi, 0x94), s.eax);
            }
        }
        s.eax = rd(o(edi, 0x84));
        s.ebx = r.ebx;
        if s.eax != 0 {
            s.ecx = rd(o(s.eax, 0x2C));
            wd(o(edi, 0x8C), s.ecx);
        }
        s.out(r);
    }
}

// 0xB32DD0 vehicle_ai_migration_write_order_fields: EAX = write cursor (u16), EDX = order record, EDI = buffer
// @port 0x00b32dd0 0x00b32eac vehicle_ai_migration_write_order_fields
unsafe fn i_b32dd0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let cur = r.eax as usize;
        let rec = r.edx;
        let buf = r.edi;
        let mut ecx = rd(o(rec, 4));
        if (ecx as i32) < 0 {
            ecx = 0x6B49_D200;
        } else {
            let now = rd(0x00E8_43AC);
            if (ecx as i32) <= (now as i32) {
                let d = now.wrapping_sub(ecx);
                if (d as i32) <= 0x35A4_E900 {
                    ecx = d.wrapping_neg();
                } else {
                    ecx = ecx.wrapping_sub(now).wrapping_add(0x6B49_D200);
                }
            } else {
                ecx = ecx.wrapping_sub(now);
                if (ecx as i32) > 0x35A4_E900 {
                    ecx = ecx.wrapping_add(0x94B6_2E00);
                }
            }
        }
        let c = rw(cur) as u32;
        wd(o(buf, c), ecx);
        ww(cur, rw(cur).wrapping_add(4));
        let c = rw(cur) as u32;
        let bl = rb(o(rec, 0x10));
        wb(o(buf, c), bl);
        ww(cur, rw(cur).wrapping_add(1));
        let c = rw(cur) as u32;
        let bl2 = rb(o(rec, 0xC));
        wb(o(buf, c), bl2);
        ww(cur, rw(cur).wrapping_add(1));
        let ecx2 = rd(o(rec, 8));
        let bx = rw(cur) as u32;
        if ecx2 == 0 {
            ww(o(buf, bx), 0xFFFF);
            ww(cur, rw(cur).wrapping_add(2));
            r.ecx = 0;
            r.edx = bx;
            return;
        }
        let esi0 = rd(o((ecx2 & 0xFFF).wrapping_shl(4), POOL_BASE as u32));
        let mut c16: u32;
        if esi0 == 0 || rd(o(esi0, 0x44)) != ecx2 {
            c16 = 0xFFFF;
        } else {
            let esi1 = rd(o(esi0, 0xB0));
            c16 = 0xFFFF;
            if esi1 != 0 {
                c16 = rw(o(esi1, 2)) as u32;
            }
        }
        let mut si = c16 & 0xFFFF;
        if (c16 & 0xFFFF) == 0xFFFF {
            si = rw(o(rec, 8)) as u32;
        }
        ww(o(buf, bx), si as u16);
        ww(cur, rw(cur).wrapping_add(2));
        r.ecx = bx;
        r.edx = rec;
    }
}

// 0xB8A6F0 vint_aspect_change_reload
// @port 0x00b8a6f0 0x00b8a758 vint_aspect_change_reload
unsafe fn i_b8a6f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ecx0 = r.ecx;
        let below = bw(a, &[ecx0]);
        let mut s = St::of(r);
        wb(0x0252_A17D, 0);
        cv(&mut s, 0x0077_A820, &[1], &below);
        s.eax = rd(0x00E9_6B7C);
        if (s.eax as i32) > -1 && rd(s.eax.wrapping_mul(4).wrapping_add(0x0144_E760) as usize) == 2 {
            cv(&mut s, 0x0077_9D20, &[], &below);
        }
        let h = rd(0x0252_8370);
        s.ecx = h;
        if h != 0 && (h & 0xFFFF) < 0xC {
            let e = (h & 0xFFFF).wrapping_mul(0x57C).wrapping_add(0x0319_F6B0);
            s.eax = e;
            if rd(o(e, 0x4C)) == h && rd(0x0252_836C) == 0 {
                cv(&mut s, 0x0077_9D20, &[], &below);
            }
        }
        cv(&mut s, 0x0079_17C0, &[], &below);
        cv(&mut s, 0x0079_AEA0, &[], &below);
        s.out(r);
        r.ecx = ecx0;
    }
}

// 0xB99550 vint_input_do_frame
// @port 0x00b99550 0x00b99617 vint_input_do_frame
unsafe fn i_b99550(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx, r.ecx]);
        let ecx0 = r.ecx;
        let mut s = St::of(r);
        s.eax = 0;
        s.ebx = 1;
        let mut ebp = rd(0x0252_A234);
        s.ebp = ebp;
        for k in 0..8usize {
            wd(0x022E_F550 + 4 * k, 0);
        }
        ww(0x022E_F570, 0);
        wb(0x0252_A17E, 1);
        let mut esi = ebp;
        s.esi = esi;
        if ebp != 0 {
            loop {
                s.esi = esi;
                if rb(o(esi, 0x28)) != 1 {
                    let mut k = rd(o(esi, 0x24));
                    s.eax = k;
                    let mut call = 0u32;
                    if k == 0 {
                        call = 0x00B9_9A60;
                    } else {
                        k = k.wrapping_sub(1);
                        s.eax = k;
                        if k == 0 {
                            call = 0x00B9_96C0;
                        }
                    }
                    if call != 0 {
                        cv(&mut s, call as usize, &[esi], &below);
                        ebp = rd(0x0252_A234);
                        s.ebp = ebp;
                    }
                }
                esi = rd(esi as usize);
                s.esi = esi;
                if esi == ebp || esi == 0 {
                    break;
                }
            }
        }
        let mut edi = ebp;
        s.edi = edi;
        if ebp != 0 {
            loop {
                cv(&mut s, 0x00B9_9DB0, &[], &below);
                edi = rd(edi as usize);
                s.edi = edi;
                if edi == ebp || edi == 0 {
                    break;
                }
            }
        }
        edi = ebp;
        loop {
            s.edi = edi;
            if edi == 0 {
                break;
            }
            let e = rd(edi as usize);
            s.eax = e;
            let nxt = if e != ebp { e } else { 0 };
            s.esi = nxt;
            if rb(o(edi, 0x28)) == 1 {
                cv(&mut s, 0x00B9_9620, &[], &below);
                ebp = rd(0x0252_A234);
                s.ebp = ebp;
            }
            edi = nxt;
        }
        wb(0x0252_A17E, 0);
        s.edi = r.edi;
        s.esi = r.esi;
        s.ebp = r.ebp;
        s.ebx = r.ebx;
        s.out(r);
        r.ecx = ecx0;
    }
}

// The shared body of the two document-section parsers (0xB8CA90 / 0xB8CB90).
// `first` is the section name, `vcall` selects the 0xB8CA90 shape.
unsafe fn doc_section(r: &mut Pushad, a: *const u32, first: u32, off: u32, vcall: bool) {
    unsafe {
        let a0 = arg(a, 0);
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        let mut s = St::of(r);
        s.ebp = a0;
        let obj = r.eax;
        let fin = |s: &mut St, r: &mut Pushad| {
            s.ebx = r.ebx;
            s.ebp = r.ebp;
            s.edi = r.edi;
            s.esi = r.esi;
            s.out(r);
        };
        if obj == 0 {
            return;
        }
        s.edi = first;
        cv(&mut s, 0x00BF_BEE0, &[], &below);
        if s.eax == 0 {
            fin(&mut s, r);
            return;
        }
        s.edi = 0x00E3_9A74;
        cv(&mut s, 0x00BF_BEE0, &[], &below);
        s.ebx = s.eax;
        if s.ebx == 0 {
            fin(&mut s, r);
            return;
        }
        'outer: loop {
            // b8cac6 / b8cbc6
            if s.ebx != 0 {
                let mut esi = rd(o(s.ebx, 8));
                s.esi = esi;
                if esi != 0 {
                    loop {
                        s.esi = esi;
                        let e = rd(esi as usize);
                        s.eax = e;
                        cv(&mut s, STRCMP, &[e, 0x00DD_6B68], &below);
                        if s.eax == 0 {
                            esi = rd(o(esi, 0xC));
                            s.esi = esi;
                            if esi != 0 {
                                s.edi = 0x00DD_AD34;
                                s.eax = s.ebx;
                                cv(&mut s, 0x00BF_BEE0, &[], &below);
                                if s.eax != 0 {
                                    s.eax = rd(o(s.eax, 0xC));
                                    if s.eax != 0 {
                                        s.ecx = rd(o(a0, off));
                                        let c = s.ecx;
                                        cv(&mut s, 0x00B9_7EA0, &[c, esi], &below);
                                        if vcall {
                                            s.esi = s.eax;
                                            if s.esi != 0 {
                                                let p = rd(0x00EB_DF6C);
                                                s.eax = p;
                                                s.ecx = rd(p as usize);
                                                s.edx = rd(s.esi as usize);
                                                s.edx = rd(o(s.edx, 0x18));
                                                let arg0 = s.ecx;
                                                s.ecx = s.esi;
                                                let f = s.edx;
                                                let (w, n) = mkw(&[arg0], &below);
                                                s.calli(f, &w[..n]);
                                                s.ecx = s.esi;
                                                if (s.eax & 0xFF) == 1 {
                                                    let b = s.ebx;
                                                    cv(&mut s, 0x00B9_8F00, &[b], &below);
                                                } else {
                                                    s.eax = rd(s.esi as usize);
                                                    s.edx = rd(o(s.eax, 8));
                                                    let f = s.edx;
                                                    s.calli(f, &below);
                                                }
                                            }
                                        } else if s.eax != 0 {
                                            let b = s.ebx;
                                            s.ecx = s.eax;
                                            cv(&mut s, 0x00B9_8F00, &[b], &below);
                                        }
                                    }
                                }
                            }
                            break;
                        }
                        esi = rd(o(esi, 4));
                        s.esi = esi;
                        if esi == 0 {
                            break;
                        }
                    }
                }
            }
            // b8cc28 / b8cb57
            s.esi = s.ebx;
            if s.ebx == 0 {
                break 'outer;
            }
            loop {
                let esi = rd(o(s.esi, 4));
                s.esi = esi;
                if esi == 0 {
                    break 'outer;
                }
                let e = rd(esi as usize);
                if vcall {
                    s.eax = e;
                } else {
                    s.edx = e;
                }
                cv(&mut s, STRCMP, &[e, 0x00E3_9A74], &below);
                if s.eax == 0 {
                    s.ebx = esi;
                    continue 'outer;
                }
            }
        }
        fin(&mut s, r);
    }
}

// 0xB8CA90 vint_document_parse_elements_section_v2: EAX = xml node, [esp+4] = document
// @port 0x00b8ca90 0x00b8cb89 vint_document_parse_elements_section_v2 ret 4
unsafe fn i_b8ca90(r: &mut Pushad, a: *const u32) {
    unsafe { doc_section(r, a, 0x00E4_C7E4, 0x458, true) }
}

// 0xB8CB90 vint_document_parse_animations_section_v2: EAX = xml node, [esp+4] = document
// @port 0x00b8cb90 0x00b8cc59 vint_document_parse_animations_section_v2 ret 4
unsafe fn i_b8cb90(r: &mut Pushad, a: *const u32) {
    unsafe { doc_section(r, a, 0x00E4_C7F0, 0x454, false) }
}

// 0xB99380 vint_input_subscribe: ESI = target, EDI = parent entry, [esp+4] = value; takes an entry from the list at 0x252a230
// @port 0x00b99380 0x00b99436 vint_input_subscribe
unsafe fn i_b99380(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebx0 = r.ebx;
        if r.esi == 0 {
            r.eax = 0;
            return;
        }
        let ecx = rd(0x0252_A230);
        r.ecx = ecx;
        if ecx == 0 {
            r.eax = 0;
            return;
        }
        let nx = rd(ecx as usize);
        if nx == ecx {
            wd(0x0252_A230, 0);
        } else {
            let edx = rd(ecx as usize);
            wd(0x0252_A230, nx);
            let p = rd(o(ecx, 4));
            wd(p as usize, edx);
            let n2 = rd(ecx as usize);
            let edx = rd(o(ecx, 4));
            wd(o(n2, 4), edx);
        }
        let d = ecx.wrapping_sub(0x031B_B100) as i32 as i64;
        let prod = d.wrapping_mul(0x6BCA_1AF3i64);
        let mut edx = ((prod >> 32) as i32) >> 5;
        let mut eax = ((edx as u32) >> 31).wrapping_add(edx as u32);
        edx = (rw(0x00E8_6E88) as u32).wrapping_shl(16) as i32;
        eax |= edx as u32;
        wd(o(ecx, 0x20), eax);
        let a0 = arg(a, 0);
        wd(o(ecx, 4), 0);
        wd(ecx as usize, 0);
        wd(o(ecx, 0x18), a0);
        wd(o(ecx, 0x1C), r.esi);
        let k = rd(o(ecx, 8));
        let mut eax_call = k;
        if k == 0 || k == 8 {
            wd(o(ecx, 8), 8);
            if r.edi != 0 {
                let v = rd(o(r.edi, 0x18));
                eax_call = v;
                wd(o(r.edi, 0x1C), rd(o(r.edi, 0x1C)).wrapping_add(1));
                wd(o(ecx, 0xC), v);
            } else {
                wd(o(ecx, 0xC), 0);
            }
        }
        ww(0x00E8_6E88, rw(0x00E8_6E88).wrapping_add(1));
        wb(o(ecx, 0x28), 0);
        wd(o(ecx, 0x24), u32::MAX);
        let below = bw(a, &[ebx0]);
        let mut s = St::of(r);
        s.ebx = 0;
        s.ecx = ecx;
        s.edx = 1;
        s.eax = eax_call;
        cv(&mut s, 0x00B9_92D0, &[], &below);
        s.eax = s.ecx;
        s.ebx = ebx0;
        s.out(r);
    }
}

/// `words` with `x` pushed on top (the 16-word window the next callee sees).
#[inline(always)]
fn pre(x: u32, below: &[u32; 16]) -> [u32; 16] {
    let mut w = [0u32; 16];
    w[0] = x;
    w[1..].copy_from_slice(&below[..15]);
    w
}

/// `fld dword [bits]; fstp dword` as the x87 leaves it (a signalling NaN comes out quiet).
#[inline(always)]
fn f32_copy(bits: u32) -> u32 {
    qn(bits)
}

/// `fld dword; fmul qword; fstp dword`.
#[inline(always)]
unsafe fn mul_by_double(bits: u32, dbl: usize) -> u32 {
    unsafe {
        let c = f64::from_bits(rd(dbl) as u64 | (rd(dbl + 4) as u64) << 32);
        let x = f32::from_bits(qn(bits)) as f64;
        ((x * c) as f32).to_bits()
    }
}

// 0xAE47A0 vehicle_camera_seat_index_by_name_edi: EDI = name; index in two 8-entry name tables or -1
// @port 0x00ae47a0 0x00ae47de vehicle_camera_seat_index_by_name_edi
unsafe fn i_ae47a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        let mut i = 0u32;
        loop {
            s.esi = i;
            let e = rd(i as usize * 4 + 0x00E8_76F0);
            s.eax = e;
            cv(&mut s, STRCMP, &[r.edi, e], &below);
            if s.eax == 0 {
                s.eax = i;
                break;
            }
            let c = rd(i as usize * 4 + 0x00E8_76D0);
            s.ecx = c;
            cv(&mut s, STRCMP, &[r.edi, c], &below);
            if s.eax == 0 {
                s.eax = i;
                break;
            }
            i += 1;
            s.esi = i;
            if i >= 8 {
                s.eax = u32::MAX;
                break;
            }
        }
        s.out(r);
    }
}

// 0xAE75A0 xtbl_vehicle_engine_params_find_and_parse_edi: EDI = xml node
// @port 0x00ae75a0 0x00ae760c xtbl_vehicle_engine_params_find_and_parse_edi
unsafe fn i_ae75a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.esi]);
        let mut s = St::of(r);
        let mut esi = 0u32;
        if r.edi != 0 {
            esi = rd(o(r.edi, 8));
            if esi != 0 {
                loop {
                    s.esi = esi;
                    let e = rd(esi as usize);
                    s.eax = e;
                    cv(&mut s, STRCMP, &[e, 0x00E4_71AC], &below);
                    if s.eax == 0 {
                        break;
                    }
                    esi = rd(o(esi, 4));
                    if esi == 0 {
                        break;
                    }
                }
            }
        }
        s.esi = esi;
        cv(&mut s, 0x00AE_7610, &[0x0312_DED4, esi, 1], &below);
        if (s.eax & 0xFF) == 0 {
            s.esi = r.esi;
            s.out(r);
            return;
        }
        s.ecx = 0x00E4_71BC;
        s.esi = 0x0312_DF18;
        cv(&mut s, 0x00B7_4EF0, &[r.edi], &below);
        let v = mul_by_double(rd(0x0312_DF18), 0x00E5_CA98);
        s.eax = lo(s.eax, 1);
        s.esi = r.esi;
        wd(0x0312_DF18, v);
        s.out(r);
    }
}

// 0xAEB470 vehicle_info_parse_water_physics: EAX = vehicle info, ECX = xml node, [esp+4] = defaults, [esp+8] = use-defaults flag byte
// @port 0x00aeb470 0x00aeb4d7 vehicle_info_parse_water_physics
unsafe fn i_aeb470(r: &mut Pushad, a: *const u32) {
    unsafe {
        let below = bw(a, &[r.edi, r.esi]);
        let mut s = St::of(r);
        let flag = (rb(a as usize + 4)) != 0;
        let dst = o(r.eax, 0x5AC);
        s.esi = dst as u32;
        let v = if flag {
            0x3F80_0000
        } else {
            let d = arg(a, 0);
            s.eax = d;
            qn(rd(o(d, 0x5AC)))
        };
        wd(dst, v);
        if r.ecx != 0 {
            let mut edi = rd(o(r.ecx, 8));
            if edi != 0 {
                loop {
                    s.edi = edi;
                    let e = rd(edi as usize);
                    s.ecx = e;
                    cv(&mut s, STRCMP, &[e, 0x00E4_78F0], &below);
                    if s.eax == 0 {
                        s.ecx = 0x00E3_91C8;
                        cv(&mut s, 0x00B7_4F60, &[edi], &below);
                        break;
                    }
                    edi = rd(o(edi, 4));
                    if edi == 0 {
                        break;
                    }
                }
            }
        }
        s.edi = r.edi;
        s.esi = r.esi;
        s.eax = lo(s.eax, 1);
        s.out(r);
    }
}

// 0xAEB3A0 vehicle_info_parse_spin_damping: [esp+4] = vehicle info, ECX = defaults, EDX = xml node, [esp+8] = use-defaults flag byte
// @port 0x00aeb3a0 0x00aeb46b vehicle_info_parse_spin_damping
unsafe fn i_aeb3a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let obj = arg(a, 0);
        let flag = rb(a as usize + 4) != 0;
        let below = bw(a, &[r.edi, r.esi, r.ebp, r.ebx]);
        let mut s = St::of(r);
        s.eax = obj;
        let p0 = o(obj, 0x58C);
        let p1 = o(obj, 0x590);
        let p2 = o(obj, 0x594);
        s.esi = p0 as u32;
        s.ebp = p1 as u32;
        let (v0, v1, v2) = if flag {
            (rd(0x0312_DEAC), rd(0x0312_DEB0), rd(0x0312_DEB4))
        } else {
            (rd(o(r.ecx, 0x58C)), rd(o(r.ecx, 0x590)), rd(o(r.ecx, 0x594)))
        };
        wd(p0, f32_copy(v0));
        wd(p1, f32_copy(v1));
        wd(p2, f32_copy(v2));
        s.ebx = p2 as u32;
        if r.edx != 0 {
            let mut edi = rd(o(r.edx, 8));
            if edi != 0 {
                loop {
                    s.edi = edi;
                    let e = rd(edi as usize);
                    s.eax = e;
                    cv(&mut s, STRCMP, &[e, 0x00E3_9000], &below);
                    if s.eax == 0 {
                        s.ecx = 0x00E4_70BC;
                        s.esi = p0 as u32;
                        cv(&mut s, 0x00B7_4F60, &[edi], &below);
                        let b1 = pre(edi, &below);
                        let b2 = pre(edi, &b1);
                        s.ecx = 0x00E4_70D0;
                        s.esi = p1 as u32;
                        let (w, n) = (b2, 16usize);
                        s.call(0x00B7_4F60, &w[..n]);
                        let b3 = pre(edi, &b2);
                        s.ecx = 0x00E4_70E8;
                        s.esi = p2 as u32;
                        s.call(0x00B7_4F60, &b3[..16]);
                        if (s.eax & 0xFF) == 1 {
                            let m = mul_by_double(rd(p2), 0x00E5_C2A8);
                            wd(p2, m);
                        }
                        break;
                    }
                    edi = rd(o(edi, 4));
                    if edi == 0 {
                        break;
                    }
                }
            }
        }
        s.edi = r.edi;
        s.esi = r.esi;
        s.ebp = r.ebp;
        s.ebx = r.ebx;
        s.eax = lo(s.eax, 1);
        s.out(r);
    }
}

// 0xB079B0 vehicle_seat_record_ptrs_get_eax_ecx: [esp+4] = vehicle, ECX = seat index, [esp+8..0x14] = out pointers
// @port 0x00b079b0 0x00b07a24 vehicle_seat_record_ptrs_get_eax_ecx
unsafe fn i_b079b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let veh = arg(a, 0);
        let o1 = arg(a, 1);
        let o2 = arg(a, 2);
        let o3 = arg(a, 3);
        let o4 = arg(a, 4);
        r.eax = veh;
        if veh == 0 || r.ecx >= 8 {
            return;
        }
        let below = bw(a, &[r.esi, r.ebp, r.ebx]);
        let mut s = St::of(r);
        if r.edi != 0 {
            wd(r.edi as usize, veh);
        }
        if r.edx != 0 {
            s.ecx = r.ecx.wrapping_mul(0xA8);
            s.eax = s.ecx.wrapping_add(veh).wrapping_add(0x34C);
            wd(r.edx as usize, s.eax);
        }
        if o1 != 0 {
            s.ecx = rd(r.edx as usize).wrapping_add(0x48);
            wd(o1 as usize, s.ecx);
        }
        if o2 != 0 {
            s.eax = rd(r.edx as usize).wrapping_add(0x84);
            wd(o2 as usize, s.eax);
        }
        if o3 != 0 {
            s.ecx = rd(r.edi as usize);
            s.ecx = rd(s.ecx as usize);
            s.ebx = o2;
            s.ebp = o3;
            s.esi = o1;
            cv(&mut s, 0x00AE_28F0, &[], &below);
            wd(o3 as usize, s.eax);
        }
        if o4 != 0 {
            s.edx = rd(r.edx as usize);
            s.eax = rd(s.edx as usize);
            s.ebx = o2;
            s.ebp = o3;
            s.esi = o4;
            cv(&mut s, LOOKUP, &[], &below);
            wd(o4 as usize, s.eax);
        }
        s.ebx = r.ebx;
        s.ebp = r.ebp;
        s.esi = r.esi;
        s.out(r);
    }
}

const B_4B83D0: [u8; 22] = [0x8B, 0x40, 0x20, 0x83, 0xF8, 0x07, 0x7C, 0x0B, 0x83, 0xF8, 0x08, 0x7F, 0x06, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3, 0x33, 0xC0, 0xC3];
static C_4B83D0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_4b83d0(r: &mut Pushad, a: *const u32) { bump(&C_4B83D0); unsafe { i_4b83d0(r, a) } }
thunk!(t_4b83d0, e_4b83d0, "ret");
const B_4C74E0: [u8; 27] = [0x85, 0xC0, 0x7C, 0x14, 0x3B, 0x05, 0x30, 0x6D, 0x52, 0x02, 0x7D, 0x0C, 0x69, 0xC0, 0x84, 0x00, 0x00, 0x00, 0x05, 0x58, 0xAF, 0x63, 0x02, 0xC3, 0x33, 0xC0, 0xC3];
static C_4C74E0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_4c74e0(r: &mut Pushad, a: *const u32) { bump(&C_4C74E0); unsafe { i_4c74e0(r, a) } }
thunk!(t_4c74e0, e_4c74e0, "ret");
const B_4AA9F0: [u8; 41] = [0x33, 0xC0, 0xBA, 0x94, 0x18, 0x77, 0x02, 0x33, 0xC9, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x3B, 0xD6, 0x74, 0x14, 0x83, 0xC1, 0x58, 0x83, 0xC0, 0x01, 0x83, 0xC2, 0x58, 0x81, 0xF9, 0x08, 0x01, 0x00, 0x00, 0x7C, 0xEB, 0x83, 0xC8, 0xFF, 0xC3];
static C_4AA9F0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_4aa9f0(r: &mut Pushad, a: *const u32) { bump(&C_4AA9F0); unsafe { i_4aa9f0(r, a) } }
thunk!(t_4aa9f0, e_4aa9f0, "ret");
const B_4A6430: [u8; 41] = [0x56, 0x33, 0xF6, 0x8B, 0x04, 0xB5, 0x98, 0x97, 0xE9, 0x00, 0x50, 0x57, 0xE8, 0xEF, 0x2B, 0x7F, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x0D, 0x83, 0xC6, 0x01, 0x83, 0xFE, 0x06, 0x7C, 0xE3, 0x83, 0xC8, 0xFF, 0x5E, 0xC3, 0x8B, 0xC6, 0x5E, 0xC3];
static C_4A6430: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_4a6430(r: &mut Pushad, a: *const u32) { bump(&C_4A6430); unsafe { i_4a6430(r, a) } }
thunk!(t_4a6430, e_4a6430, "ret");
const B_4A6E80: [u8; 78] = [0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x33, 0xF6, 0x39, 0x35, 0x78, 0x6C, 0x52, 0x02, 0x57, 0x76, 0x26, 0xBF, 0x90, 0x0D, 0xF6, 0x00, 0x8B, 0x07, 0x50, 0x53, 0xE8, 0x91, 0x21, 0x7F, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x17, 0x83, 0xC6, 0x01, 0x81, 0xC7, 0x74, 0x06, 0x00, 0x00, 0x3B, 0x35, 0x78, 0x6C, 0x52, 0x02, 0x72, 0xDF, 0x5F, 0x5E, 0x33, 0xC0, 0x5B, 0xC3, 0x8B, 0xC6, 0x69, 0xC0, 0x74, 0x06, 0x00, 0x00, 0x5F, 0x5E, 0x05, 0x90, 0x0D, 0xF6, 0x00, 0x5B, 0xC3];
static C_4A6E80: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_4a6e80(r: &mut Pushad, a: *const u32) { bump(&C_4A6E80); unsafe { i_4a6e80(r, a) } }
thunk!(t_4a6e80, e_4a6e80, "ret");
const B_4B0E00: [u8; 68] = [0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x33, 0xF6, 0x39, 0x35, 0x98, 0x6C, 0x52, 0x02, 0x57, 0x7E, 0x26, 0x33, 0xFF, 0xA1, 0x9C, 0x6C, 0x52, 0x02, 0x8D, 0x0C, 0x07, 0x51, 0x53, 0xE8, 0x0E, 0x82, 0x7E, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x15, 0x83, 0xC6, 0x01, 0x83, 0xC7, 0x50, 0x3B, 0x35, 0x98, 0x6C, 0x52, 0x02, 0x7C, 0xDC, 0x5F, 0x5E, 0x83, 0xC8, 0xFF, 0x5B, 0xC3, 0x5F, 0x8B, 0xC6, 0x5E, 0x5B, 0xC3];
static C_4B0E00: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_4b0e00(r: &mut Pushad, a: *const u32) { bump(&C_4B0E00); unsafe { i_4b0e00(r, a) } }
thunk!(t_4b0e00, e_4b0e00, "ret");
const B_4B0E50: [u8; 77] = [0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x33, 0xF6, 0x39, 0x35, 0x98, 0x6C, 0x52, 0x02, 0x57, 0x7E, 0x26, 0x33, 0xFF, 0xA1, 0x9C, 0x6C, 0x52, 0x02, 0x8D, 0x0C, 0x07, 0x51, 0x53, 0xE8, 0xBE, 0x81, 0x7E, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x14, 0x83, 0xC6, 0x01, 0x83, 0xC7, 0x50, 0x3B, 0x35, 0x98, 0x6C, 0x52, 0x02, 0x7C, 0xDC, 0x5F, 0x5E, 0x33, 0xC0, 0x5B, 0xC3, 0x8D, 0x04, 0xB6, 0x5F, 0xC1, 0xE0, 0x04, 0x03, 0x05, 0x9C, 0x6C, 0x52, 0x02, 0x5E, 0x5B, 0xC3];
static C_4B0E50: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_4b0e50(r: &mut Pushad, a: *const u32) { bump(&C_4B0E50); unsafe { i_4b0e50(r, a) } }
thunk!(t_4b0e50, e_4b0e50, "ret");
const B_4A4770: [u8; 57] = [0x51, 0x85, 0xC9, 0x53, 0x8A, 0x5C, 0x24, 0x0C, 0x74, 0x2A, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00, 0x8D, 0x44, 0x24, 0x04, 0x50, 0x33, 0xC0, 0xE8, 0xA4, 0x83, 0x73, 0x00, 0x8B, 0xC8, 0xE8, 0x1D, 0x00, 0x00, 0x00, 0x85, 0xC0, 0x75, 0x0F, 0x84, 0xDB, 0x74, 0x0B, 0x32, 0xDB, 0xB9, 0xFC, 0xA7, 0xDD, 0x00, 0xEB, 0xDC, 0x33, 0xC0, 0x5B, 0x59, 0xC3];
static C_4A4770: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_4a4770(r: &mut Pushad, a: *const u32) { bump(&C_4A4770); unsafe { i_4a4770(r, a) } }
thunk!(t_4a4770, e_4a4770, "ret");
const B_B99160: [u8; 257] = [0xA1, 0x30, 0xA2, 0x52, 0x02, 0x56, 0x33, 0xF6, 0x89, 0x35, 0x18, 0xA2, 0x52, 0x02, 0x89, 0x35, 0x1C, 0xA2, 0x52, 0x02, 0x89, 0x35, 0x20, 0xA2, 0x52, 0x02, 0x89, 0x35, 0x24, 0xA2, 0x52, 0x02, 0x89, 0x35, 0x28, 0xA2, 0x52, 0x02, 0x89, 0x35, 0x2C, 0xA2, 0x52, 0x02, 0xB9, 0x00, 0xB1, 0x1B, 0x03, 0x57, 0x3B, 0xC6, 0x75, 0x09, 0x89, 0x09, 0x89, 0x49, 0x04, 0x8B, 0xC1, 0xEB, 0x10, 0x8B, 0x50, 0x04, 0x89, 0x51, 0x04, 0x89, 0x01, 0x8B, 0x50, 0x04, 0x89, 0x0A, 0x89, 0x48, 0x04, 0x3B, 0xC6, 0x75, 0x0A, 0x8D, 0x41, 0x4C, 0x89, 0x00, 0x89, 0x41, 0x50, 0xEB, 0x13, 0x8B, 0x50, 0x04, 0x89, 0x51, 0x50, 0x8D, 0x51, 0x4C, 0x89, 0x02, 0x8B, 0x78, 0x04, 0x89, 0x17, 0x89, 0x50, 0x04, 0x3B, 0xC6, 0x75, 0x10, 0x8D, 0x81, 0x98, 0x00, 0x00, 0x00, 0x89, 0x00, 0x89, 0x81, 0x9C, 0x00, 0x00, 0x00, 0xEB, 0x19, 0x8B, 0x50, 0x04, 0x89, 0x91, 0x9C, 0x00, 0x00, 0x00, 0x8D, 0x91, 0x98, 0x00, 0x00, 0x00, 0x89, 0x02, 0x8B, 0x78, 0x04, 0x89, 0x17, 0x89, 0x50, 0x04, 0x3B, 0xC6, 0x75, 0x10, 0x8D, 0x81, 0xE4, 0x00, 0x00, 0x00, 0x89, 0x00, 0x89, 0x81, 0xE8, 0x00, 0x00, 0x00, 0xEB, 0x19, 0x8B, 0x50, 0x04, 0x89, 0x91, 0xE8, 0x00, 0x00, 0x00, 0x8D, 0x91, 0xE4, 0x00, 0x00, 0x00, 0x89, 0x02, 0x8B, 0x78, 0x04, 0x89, 0x17, 0x89, 0x50, 0x04, 0x81, 0xC1, 0x30, 0x01, 0x00, 0x00, 0x81, 0xF9, 0x00, 0xC4, 0x1B, 0x03, 0x0F, 0x8C, 0x56, 0xFF, 0xFF, 0xFF, 0xA3, 0x30, 0xA2, 0x52, 0x02, 0xB8, 0xC0, 0xF3, 0x2E, 0x02, 0x5F, 0x89, 0x70, 0xF8, 0x89, 0x30, 0x89, 0x70, 0xFC, 0x83, 0xC0, 0x0C, 0x3D, 0x58, 0xF5, 0x2E, 0x02, 0x7C, 0xEE, 0x89, 0x35, 0x38, 0xA2, 0x52, 0x02, 0x5E, 0xC3];
static C_B99160: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b99160(r: &mut Pushad, a: *const u32) { bump(&C_B99160); unsafe { i_b99160(r, a) } }
thunk!(t_b99160, e_b99160, "ret");
const B_BA02F0: [u8; 233] = [0x33, 0xC9, 0xC7, 0x05, 0x98, 0xA2, 0x52, 0x02, 0x00, 0x00, 0x00, 0x00, 0x89, 0x0D, 0x9C, 0xA2, 0x52, 0x02, 0xB8, 0x00, 0xE7, 0x1B, 0x03, 0x57, 0x85, 0xC9, 0x75, 0x0A, 0x89, 0x40, 0x10, 0x89, 0x40, 0x14, 0x8B, 0xC8, 0xEB, 0x12, 0x8B, 0x51, 0x14, 0x89, 0x50, 0x14, 0x89, 0x48, 0x10, 0x8B, 0x51, 0x14, 0x89, 0x42, 0x10, 0x89, 0x41, 0x14, 0x85, 0xC9, 0x75, 0x0B, 0x8D, 0x48, 0x18, 0x89, 0x48, 0x28, 0x89, 0x48, 0x2C, 0xEB, 0x15, 0x8B, 0x51, 0x14, 0x89, 0x50, 0x2C, 0x89, 0x48, 0x28, 0x8B, 0x79, 0x14, 0x8D, 0x50, 0x18, 0x89, 0x57, 0x10, 0x89, 0x51, 0x14, 0x85, 0xC9, 0x75, 0x0B, 0x8D, 0x48, 0x30, 0x89, 0x48, 0x40, 0x89, 0x48, 0x44, 0xEB, 0x15, 0x8B, 0x51, 0x14, 0x89, 0x50, 0x44, 0x89, 0x48, 0x40, 0x8B, 0x79, 0x14, 0x8D, 0x50, 0x30, 0x89, 0x57, 0x10, 0x89, 0x51, 0x14, 0x85, 0xC9, 0x75, 0x0B, 0x8D, 0x48, 0x48, 0x89, 0x48, 0x58, 0x89, 0x48, 0x5C, 0xEB, 0x15, 0x8B, 0x51, 0x14, 0x89, 0x50, 0x5C, 0x89, 0x48, 0x58, 0x8B, 0x79, 0x14, 0x8D, 0x50, 0x48, 0x89, 0x57, 0x10, 0x89, 0x51, 0x14, 0x85, 0xC9, 0x75, 0x0B, 0x8D, 0x48, 0x60, 0x89, 0x48, 0x70, 0x89, 0x48, 0x74, 0xEB, 0x15, 0x8B, 0x51, 0x14, 0x89, 0x50, 0x74, 0x89, 0x48, 0x70, 0x8B, 0x79, 0x14, 0x8D, 0x50, 0x60, 0x89, 0x57, 0x10, 0x89, 0x51, 0x14, 0x83, 0xC0, 0x78, 0x3D, 0xB0, 0xEB, 0x1B, 0x03, 0x0F, 0x8C, 0x42, 0xFF, 0xFF, 0xFF, 0x89, 0x0D, 0x9C, 0xA2, 0x52, 0x02, 0x66, 0xC7, 0x05, 0xA0, 0xA2, 0x52, 0x02, 0x00, 0x00, 0xB0, 0x01, 0x5F, 0xC3];
static C_BA02F0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ba02f0(r: &mut Pushad, a: *const u32) { bump(&C_BA02F0); unsafe { i_ba02f0(r, a) } }
thunk!(t_ba02f0, e_ba02f0, "ret");
const B_B946E0: [u8; 225] = [0x53, 0x8B, 0x5C, 0x24, 0x08, 0x55, 0x8B, 0x6C, 0x24, 0x14, 0x56, 0x33, 0xF6, 0x3B, 0xDE, 0x0F, 0x84, 0xC8, 0x00, 0x00, 0x00, 0x3B, 0xFE, 0x0F, 0x84, 0xC0, 0x00, 0x00, 0x00, 0x3B, 0xEE, 0x0F, 0x84, 0xB8, 0x00, 0x00, 0x00, 0x8B, 0xD7, 0xE8, 0x74, 0xC2, 0x00, 0x00, 0x3B, 0xC6, 0x89, 0x44, 0x24, 0x10, 0x0F, 0x84, 0xA5, 0x00, 0x00, 0x00, 0x8B, 0xD3, 0xE8, 0x11, 0xF6, 0xFF, 0xFF, 0x3B, 0xC6, 0x74, 0x12, 0x8B, 0x4C, 0x24, 0x14, 0x55, 0x51, 0x50, 0x8B, 0xD7, 0xE8, 0x9F, 0xF6, 0xFF, 0xFF, 0x5E, 0x5D, 0x5B, 0xC3, 0xA1, 0x0C, 0xA2, 0x52, 0x02, 0x3B, 0xC6, 0x74, 0x7F, 0x8B, 0x50, 0x14, 0x3B, 0xD0, 0x75, 0x08, 0x89, 0x35, 0x0C, 0xA2, 0x52, 0x02, 0xEB, 0x1D, 0x8B, 0x48, 0x18, 0x3B, 0xCE, 0x89, 0x15, 0x0C, 0xA2, 0x52, 0x02, 0x74, 0x03, 0x89, 0x51, 0x14, 0x8B, 0x48, 0x14, 0x3B, 0xCE, 0x74, 0x06, 0x8B, 0x50, 0x18, 0x89, 0x51, 0x18, 0x8B, 0x4C, 0x24, 0x14, 0x89, 0x48, 0x10, 0x8B, 0x0D, 0x10, 0xA2, 0x52, 0x02, 0x3B, 0xCE, 0x89, 0x70, 0x18, 0x89, 0x70, 0x14, 0x89, 0x78, 0x0C, 0x89, 0x18, 0x89, 0x70, 0x04, 0x89, 0x68, 0x08, 0x75, 0x17, 0x5E, 0x89, 0x40, 0x14, 0x89, 0x40, 0x18, 0xA3, 0x10, 0xA2, 0x52, 0x02, 0x8B, 0x44, 0x24, 0x0C, 0x83, 0x40, 0x1C, 0x01, 0x5D, 0x5B, 0xC3, 0x8B, 0x51, 0x18, 0x89, 0x50, 0x18, 0x89, 0x48, 0x14, 0x8B, 0x51, 0x18, 0x89, 0x42, 0x14, 0x89, 0x41, 0x18, 0x8B, 0x44, 0x24, 0x10, 0x83, 0x40, 0x1C, 0x01, 0x5E, 0x5D, 0x5B, 0xC3];
static C_B946E0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b946e0(r: &mut Pushad, a: *const u32) { bump(&C_B946E0); unsafe { i_b946e0(r, a) } }
thunk!(t_b946e0, e_b946e0, "ret");
const B_B93DD0: [u8; 264] = [0x53, 0x8B, 0x5C, 0x24, 0x0C, 0x83, 0xFB, 0x03, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x0F, 0x8C, 0xF0, 0x00, 0x00, 0x00, 0x83, 0xFB, 0x05, 0x0F, 0x8F, 0xE7, 0x00, 0x00, 0x00, 0x56, 0x8B, 0x35, 0x0C, 0xA2, 0x52, 0x02, 0xE8, 0x88, 0xCB, 0x00, 0x00, 0x8B, 0xC8, 0x33, 0xC0, 0x3B, 0xC8, 0x89, 0x4C, 0x24, 0x14, 0x0F, 0x84, 0xCA, 0x00, 0x00, 0x00, 0x3B, 0xF0, 0x0F, 0x84, 0xC2, 0x00, 0x00, 0x00, 0x57, 0x8B, 0x7E, 0x14, 0x3B, 0xFE, 0x75, 0x07, 0xA3, 0x0C, 0xA2, 0x52, 0x02, 0xEB, 0x1D, 0x8B, 0x4E, 0x18, 0x3B, 0xC8, 0x89, 0x3D, 0x0C, 0xA2, 0x52, 0x02, 0x74, 0x03, 0x89, 0x79, 0x14, 0x8B, 0x4E, 0x14, 0x3B, 0xC8, 0x74, 0x06, 0x8B, 0x7E, 0x18, 0x89, 0x79, 0x18, 0x89, 0x56, 0x0C, 0x8B, 0x54, 0x24, 0x1C, 0x89, 0x46, 0x18, 0x89, 0x46, 0x14, 0x8B, 0x4D, 0x14, 0x89, 0x0E, 0x89, 0x46, 0x04, 0x89, 0x56, 0x08, 0x89, 0x5E, 0x10, 0x8B, 0x4D, 0x18, 0x3B, 0xC8, 0x75, 0x0B, 0x89, 0x76, 0x14, 0x89, 0x76, 0x18, 0x89, 0x75, 0x18, 0xEB, 0x1B, 0x8B, 0x41, 0x18, 0x89, 0x46, 0x18, 0x8B, 0x4D, 0x18, 0x89, 0x4E, 0x14, 0x8B, 0x55, 0x18, 0x8B, 0x42, 0x18, 0x89, 0x70, 0x14, 0x8B, 0x4D, 0x18, 0x89, 0x71, 0x18, 0x8B, 0x44, 0x24, 0x18, 0x83, 0x40, 0x1C, 0x01, 0x83, 0xFB, 0x04, 0x75, 0x40, 0x8B, 0x56, 0x0C, 0xE8, 0xE7, 0xCA, 0x00, 0x00, 0x8B, 0xF8, 0x85, 0xFF, 0x74, 0x32, 0x8B, 0x75, 0x0C, 0x85, 0xF6, 0x74, 0x2B, 0x80, 0xBE, 0x29, 0x02, 0x00, 0x00, 0x00, 0x75, 0x16, 0x8B, 0x17, 0x8B, 0x44, 0x24, 0x1C, 0x8B, 0x52, 0x04, 0x68, 0x2C, 0x02, 0x00, 0x00, 0x56, 0x6A, 0x04, 0x50, 0x8B, 0xCF, 0xFF, 0xD2, 0x8B, 0x76, 0x04, 0x3B, 0x75, 0x0C, 0x74, 0x04, 0x85, 0xF6, 0x75, 0xD5, 0x5F, 0x5E, 0x5D, 0x5B, 0xC2, 0x0C, 0x00];
static C_B93DD0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b93dd0(r: &mut Pushad, a: *const u32) { bump(&C_B93DD0); unsafe { i_b93dd0(r, a) } }
thunk!(t_b93dd0, e_b93dd0, "ret 12");
const B_B914F0: [u8; 168] = [0x51, 0x56, 0x57, 0x8B, 0x3D, 0x50, 0xA2, 0x52, 0x02, 0x85, 0xFF, 0x0F, 0x84, 0x93, 0x00, 0x00, 0x00, 0x83, 0x3D, 0x64, 0xA6, 0x52, 0x02, 0x04, 0x73, 0x0E, 0x6A, 0x00, 0x8B, 0xC7, 0xE8, 0xED, 0xCE, 0x14, 0x00, 0x83, 0xC4, 0x04, 0xEB, 0x02, 0x33, 0xC0, 0xA3, 0xB8, 0xA1, 0x52, 0x02, 0xE8, 0x6C, 0xF9, 0xFF, 0xFF, 0xE8, 0xA7, 0xC5, 0xFF, 0xFF, 0xB8, 0xA0, 0x35, 0x7F, 0x00, 0x85, 0xC0, 0x74, 0x0F, 0x8B, 0x0D, 0xB8, 0xA1, 0x52, 0x02, 0x51, 0xE8, 0x62, 0x20, 0xC6, 0xFF, 0x83, 0xC4, 0x04, 0x8B, 0x0D, 0xB8, 0xA1, 0x52, 0x02, 0x68, 0xA8, 0xCE, 0xE4, 0x00, 0x8B, 0xF1, 0xE8, 0xDD, 0xC9, 0x14, 0x00, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x74, 0x0B, 0x56, 0x8B, 0xC7, 0xE8, 0xAE, 0xCB, 0x14, 0x00, 0x83, 0xC4, 0x04, 0x8B, 0x35, 0xB8, 0xA1, 0x52, 0x02, 0x85, 0xF6, 0x8B, 0xFE, 0x74, 0x1E, 0xB8, 0xA8, 0x6F, 0xDC, 0x00, 0xE8, 0x85, 0x8A, 0x14, 0x00, 0xB8, 0xC0, 0x6F, 0xDC, 0x00, 0xE8, 0x7B, 0x8A, 0x14, 0x00, 0xB8, 0x1C, 0x70, 0xDC, 0x00, 0xE8, 0x71, 0x8A, 0x14, 0x00, 0xE8, 0xFC, 0x04, 0x00, 0x00, 0x5F, 0x5E, 0x59, 0xC3];
static C_B914F0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b914f0(r: &mut Pushad, a: *const u32) { bump(&C_B914F0); unsafe { i_b914f0(r, a) } }
thunk!(t_b914f0, e_b914f0, "ret");
const B_B6D670: [u8; 105] = [0x53, 0x8A, 0x5C, 0x24, 0x14, 0x84, 0xDB, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x56, 0x57, 0x8B, 0xF9, 0x75, 0x07, 0xC7, 0x45, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x85, 0xC0, 0x74, 0x2A, 0x85, 0xFF, 0x74, 0x09, 0xE8, 0x4A, 0xE8, 0x08, 0x00, 0x85, 0xC0, 0x74, 0x1D, 0x8B, 0x48, 0x0C, 0x85, 0xC9, 0x74, 0x16, 0x51, 0x8B, 0xC4, 0x51, 0x33, 0xD2, 0xE8, 0x84, 0xF3, 0x06, 0x00, 0xE8, 0xFF, 0x6F, 0x95, 0xFF, 0x83, 0xC4, 0x04, 0x89, 0x45, 0x00, 0x84, 0xDB, 0x75, 0x19, 0x83, 0x7D, 0x00, 0x00, 0x7D, 0x13, 0x8B, 0x44, 0x24, 0x18, 0x8B, 0x70, 0x38, 0x8B, 0x4C, 0x24, 0x1C, 0xE8, 0x4F, 0xFC, 0xFF, 0xFF, 0x89, 0x45, 0x00, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3];
static C_B6D670: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b6d670(r: &mut Pushad, a: *const u32) { bump(&C_B6D670); unsafe { i_b6d670(r, a) } }
thunk!(t_b6d670, e_b6d670, "ret");
const B_B945E0: [u8; 222] = [0x53, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x56, 0x57, 0x8B, 0x7D, 0x10, 0xEB, 0x03, 0x8D, 0x49, 0x00, 0x85, 0xFF, 0x0F, 0x84, 0xBE, 0x00, 0x00, 0x00, 0x8B, 0x47, 0x04, 0x8B, 0x75, 0x18, 0x8B, 0xD8, 0x2B, 0x5D, 0x10, 0xF7, 0xDB, 0x1B, 0xDB, 0x23, 0xD8, 0x85, 0xF6, 0x74, 0x54, 0x8D, 0x49, 0x00, 0x83, 0x7E, 0x10, 0x05, 0x75, 0x3F, 0x8B, 0x56, 0x0C, 0x85, 0xD2, 0x74, 0x38, 0x8B, 0xC2, 0x83, 0xE0, 0x3F, 0x8B, 0x04, 0x85, 0x70, 0x26, 0x2F, 0x02, 0x8B, 0xC8, 0x85, 0xC9, 0x74, 0x26, 0x90, 0x39, 0x51, 0x18, 0x74, 0x0D, 0x8B, 0x49, 0x08, 0x3B, 0xC8, 0x74, 0x19, 0x85, 0xC9, 0x75, 0xF0, 0xEB, 0x13, 0x8B, 0x01, 0x8B, 0x56, 0x08, 0x8B, 0x40, 0x04, 0x68, 0x2C, 0x02, 0x00, 0x00, 0x57, 0x6A, 0x05, 0x52, 0xFF, 0xD0, 0x8B, 0x76, 0x14, 0x3B, 0x75, 0x18, 0x74, 0x04, 0x85, 0xF6, 0x75, 0xAF, 0x39, 0x7D, 0x10, 0x75, 0x27, 0x8B, 0x47, 0x04, 0x3B, 0xC7, 0x75, 0x1D, 0x33, 0xC0, 0x89, 0x47, 0x04, 0x89, 0x07, 0x89, 0x45, 0x10, 0x57, 0x89, 0x87, 0x1C, 0x02, 0x00, 0x00, 0xE8, 0xFD, 0x02, 0x00, 0x00, 0x8B, 0xFB, 0xE9, 0x66, 0xFF, 0xFF, 0xFF, 0x89, 0x45, 0x10, 0x8B, 0x0F, 0x8B, 0x57, 0x04, 0x89, 0x51, 0x04, 0x8B, 0x47, 0x04, 0x8B, 0x0F, 0x89, 0x08, 0x33, 0xC0, 0x57, 0x89, 0x47, 0x04, 0x89, 0x07, 0x89, 0x87, 0x1C, 0x02, 0x00, 0x00, 0xE8, 0xD1, 0x02, 0x00, 0x00, 0x8B, 0xFB, 0xE9, 0x3A, 0xFF, 0xFF, 0xFF, 0x5F, 0x5E, 0x5D, 0x5B, 0xC2, 0x04, 0x00, 0xCC];
static C_B945E0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b945e0(r: &mut Pushad, a: *const u32) { bump(&C_B945E0); unsafe { i_b945e0(r, a) } }
thunk!(t_b945e0, e_b945e0, "ret 4");
const B_698FF0: [u8; 61] = [0x68, 0x60, 0xFB, 0xDF, 0x00, 0x68, 0x40, 0x97, 0xE9, 0x00, 0xE8, 0x31, 0x00, 0x60, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x75, 0x24, 0x38, 0x05, 0xA0, 0x7B, 0x52, 0x02, 0x75, 0x1C, 0x38, 0x05, 0xCF, 0x72, 0x52, 0x02, 0x75, 0x0E, 0xB9, 0xE0, 0x06, 0xE0, 0x00, 0xE8, 0x30, 0xDE, 0x00, 0x00, 0x84, 0xC0, 0x75, 0x06, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3, 0x33, 0xC0, 0xC3];
static C_698FF0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_698ff0(r: &mut Pushad, a: *const u32) { bump(&C_698FF0); unsafe { i_698ff0(r, a) } }
thunk!(t_698ff0, e_698ff0, "ret");
const B_84F2B0: [u8; 50] = [0x0F, 0xB7, 0xC0, 0x3D, 0xFF, 0xFF, 0x00, 0x00, 0x74, 0x12, 0x3D, 0x66, 0x08, 0x00, 0x00, 0x73, 0x0B, 0x8B, 0x0C, 0x85, 0xE8, 0xAA, 0xF7, 0x00, 0x85, 0xC9, 0x75, 0x03, 0x33, 0xC0, 0xC3, 0x0F, 0xB7, 0x44, 0x24, 0x04, 0x8B, 0x49, 0x4C, 0x8D, 0x04, 0x80, 0xC1, 0xE0, 0x04, 0x8B, 0x44, 0x08, 0x0C, 0xC3];
static C_84F2B0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_84f2b0(r: &mut Pushad, a: *const u32) { bump(&C_84F2B0); unsafe { i_84f2b0(r, a) } }
thunk!(t_84f2b0, e_84f2b0, "ret");
const B_91A040: [u8; 33] = [0x57, 0x8B, 0xF8, 0xF6, 0x47, 0x04, 0x08, 0x74, 0x0C, 0x6A, 0x02, 0xE8, 0x70, 0xFF, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x5F, 0xC3, 0x6A, 0x01, 0xE8, 0x64, 0xFF, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x5F, 0xC3];
static C_91A040: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_91a040(r: &mut Pushad, a: *const u32) { bump(&C_91A040); unsafe { i_91a040(r, a) } }
thunk!(t_91a040, e_91a040, "ret");
const B_91A070: [u8; 60] = [0x8B, 0x46, 0x38, 0x85, 0xC0, 0x57, 0x74, 0x32, 0x8B, 0xC8, 0x81, 0xE1, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE1, 0x04, 0x8B, 0xB9, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xFF, 0x74, 0x16, 0x39, 0x47, 0x44, 0x75, 0x11, 0x83, 0x7F, 0x4C, 0x06, 0x75, 0x0B, 0x56, 0x6A, 0x01, 0xE8, 0xC0, 0x0A, 0xBF, 0xFF, 0x83, 0xC4, 0x08, 0xC7, 0x46, 0x38, 0x00, 0x00, 0x00, 0x00, 0x5F, 0xC3];
static C_91A070: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_91a070(r: &mut Pushad, a: *const u32) { bump(&C_91A070); unsafe { i_91a070(r, a) } }
thunk!(t_91a070, e_91a070, "ret");
const B_91A800: [u8; 60] = [0x8B, 0x46, 0x38, 0x85, 0xC0, 0x74, 0x34, 0x8B, 0xC8, 0x81, 0xE1, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE1, 0x04, 0x57, 0x8B, 0xB9, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xFF, 0x74, 0x16, 0x39, 0x47, 0x44, 0x75, 0x11, 0x83, 0x7F, 0x4C, 0x06, 0x75, 0x0B, 0x56, 0x6A, 0x01, 0xE8, 0x30, 0x03, 0xBF, 0xFF, 0x83, 0xC4, 0x08, 0xC7, 0x46, 0x38, 0x00, 0x00, 0x00, 0x00, 0x5F, 0xC3];
static C_91A800: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_91a800(r: &mut Pushad, a: *const u32) { bump(&C_91A800); unsafe { i_91a800(r, a) } }
thunk!(t_91a800, e_91a800, "ret");
const B_91BA90: [u8; 76] = [0xA1, 0xA0, 0x3F, 0x14, 0x02, 0x33, 0xD2, 0x3B, 0xC2, 0x75, 0x03, 0x33, 0xC0, 0xC3, 0x8B, 0x08, 0x83, 0x05, 0xC0, 0x95, 0x52, 0x02, 0x01, 0x3B, 0xC8, 0x75, 0x0C, 0x89, 0x15, 0xA0, 0x3F, 0x14, 0x02, 0x89, 0x50, 0x04, 0x89, 0x10, 0xC3, 0x89, 0x0D, 0xA0, 0x3F, 0x14, 0x02, 0x8B, 0x48, 0x04, 0x3B, 0xCA, 0x56, 0x74, 0x04, 0x8B, 0x30, 0x89, 0x31, 0x8B, 0x08, 0x3B, 0xCA, 0x74, 0x06, 0x8B, 0x70, 0x04, 0x89, 0x71, 0x04, 0x5E, 0x89, 0x50, 0x04, 0x89, 0x10, 0xC3];
static C_91BA90: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_91ba90(r: &mut Pushad, a: *const u32) { bump(&C_91BA90); unsafe { i_91ba90(r, a) } }
thunk!(t_91ba90, e_91ba90, "ret");
const B_91BB20: [u8; 33] = [0x85, 0xF6, 0x75, 0x03, 0x33, 0xC0, 0xC3, 0xE8, 0x64, 0xFF, 0xFF, 0xFF, 0x85, 0xC0, 0x74, 0x03, 0x89, 0x70, 0x08, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x40, 0x04, 0x00, 0x00, 0x00, 0x00, 0xC3];
static C_91BB20: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_91bb20(r: &mut Pushad, a: *const u32) { bump(&C_91BB20); unsafe { i_91bb20(r, a) } }
thunk!(t_91bb20, e_91bb20, "ret");
const B_933A00: [u8; 33] = [0x57, 0x8B, 0xF8, 0x85, 0xFF, 0x74, 0x18, 0xA0, 0x48, 0x8B, 0x52, 0x02, 0x3C, 0x01, 0x75, 0x0F, 0x8A, 0x0D, 0x49, 0x8B, 0x52, 0x02, 0x84, 0xC9, 0x75, 0x05, 0xE8, 0xC1, 0xE4, 0xF4, 0xFF, 0x5F, 0xC3];
static C_933A00: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_933a00(r: &mut Pushad, a: *const u32) { bump(&C_933A00); unsafe { i_933a00(r, a) } }
thunk!(t_933a00, e_933a00, "ret");
const B_941370: [u8; 42] = [0x8B, 0x51, 0x04, 0x33, 0xC0, 0x85, 0xD2, 0x57, 0x76, 0x18, 0x8B, 0x49, 0x08, 0x8D, 0x49, 0x00, 0x8B, 0x39, 0x83, 0x7F, 0x28, 0xFF, 0x74, 0x0E, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x1C, 0x3B, 0xC2, 0x72, 0xEE, 0x32, 0xC0, 0x5F, 0xC3, 0xB0, 0x01, 0x5F, 0xC3];
static C_941370: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_941370(r: &mut Pushad, a: *const u32) { bump(&C_941370); unsafe { i_941370(r, a) } }
thunk!(t_941370, e_941370, "ret");
const B_94A670: [u8; 45] = [0xA1, 0x94, 0xF8, 0xC0, 0x02, 0x56, 0x85, 0xC0, 0x74, 0x21, 0x8B, 0x48, 0x78, 0x8B, 0xF1, 0x2B, 0x35, 0x94, 0xF8, 0xC0, 0x02, 0x50, 0x8B, 0x07, 0xF7, 0xDE, 0x1B, 0xF6, 0x23, 0xF1, 0xFF, 0xD0, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x74, 0x04, 0x8B, 0xC6, 0xEB, 0xDB, 0x5E, 0xC3];
static C_94A670: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_94a670(r: &mut Pushad, a: *const u32) { bump(&C_94A670); unsafe { i_94a670(r, a) } }
thunk!(t_94a670, e_94a670, "ret");
const B_94BE80: [u8; 44] = [0x8B, 0x0D, 0x7C, 0xE0, 0x15, 0x02, 0x56, 0x85, 0xC9, 0x74, 0x1F, 0x8B, 0x81, 0xB8, 0x00, 0x00, 0x00, 0x8B, 0xF0, 0x2B, 0x35, 0x7C, 0xE0, 0x15, 0x02, 0xF7, 0xDE, 0x1B, 0xF6, 0x23, 0xF0, 0x8B, 0x01, 0x8B, 0x50, 0x14, 0xFF, 0xD2, 0x8B, 0xCE, 0xEB, 0xDD, 0x5E, 0xC3];
static C_94BE80: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_94be80(r: &mut Pushad, a: *const u32) { bump(&C_94BE80); unsafe { i_94be80(r, a) } }
thunk!(t_94be80, e_94be80, "ret");
const B_A9D510: [u8; 26] = [0x8B, 0x48, 0x08, 0x3B, 0xD1, 0x7D, 0x02, 0x8B, 0xCA, 0x29, 0x48, 0x08, 0x8B, 0x50, 0x08, 0x8B, 0x48, 0x04, 0x3B, 0xD1, 0x7E, 0x03, 0x89, 0x48, 0x08, 0xC3];
static C_A9D510: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_a9d510(r: &mut Pushad, a: *const u32) { bump(&C_A9D510); unsafe { i_a9d510(r, a) } }
thunk!(t_a9d510, e_a9d510, "ret");
const B_AA6150: [u8; 54] = [0x80, 0xB8, 0xD8, 0x84, 0x00, 0x00, 0x01, 0x75, 0x2C, 0x85, 0xC0, 0x74, 0x16, 0x8B, 0x88, 0xE4, 0x84, 0x00, 0x00, 0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00, 0x83, 0xF9, 0x03, 0x74, 0x17, 0x83, 0xF9, 0x04, 0x74, 0x12, 0x8B, 0x4C, 0x24, 0x04, 0x52, 0x8B, 0x90, 0x3C, 0x05, 0x00, 0x00, 0x51, 0x52, 0xE8, 0x6B, 0x7A, 0x05, 0x00, 0xC3];
static C_AA6150: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_aa6150(r: &mut Pushad, a: *const u32) { bump(&C_AA6150); unsafe { i_aa6150(r, a) } }
thunk!(t_aa6150, e_aa6150, "ret");
const B_AA7420: [u8; 39] = [0x85, 0xC9, 0x75, 0x03, 0x33, 0xC0, 0xC3, 0x80, 0xB9, 0xD8, 0x84, 0x00, 0x00, 0x01, 0x75, 0x0C, 0x8B, 0x81, 0xE8, 0x6C, 0x00, 0x00, 0x85, 0xC0, 0x74, 0xEA, 0x7E, 0xE8, 0x8B, 0x81, 0xBC, 0x8A, 0x00, 0x00, 0xE9, 0x19, 0x99, 0xEB, 0xFF];
static C_AA7420: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_aa7420(r: &mut Pushad, a: *const u32) { bump(&C_AA7420); unsafe { i_aa7420(r, a) } }
thunk!(t_aa7420, e_aa7420, "ret");
const B_AA68B0: [u8; 48] = [0x51, 0x85, 0xC0, 0x74, 0x27, 0x8B, 0xC8, 0x81, 0xE1, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE1, 0x04, 0x8B, 0x89, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC9, 0x74, 0x12, 0x39, 0x41, 0x44, 0x75, 0x0D, 0x83, 0x79, 0x4C, 0x05, 0x75, 0x07, 0xE8, 0x46, 0xFF, 0xFF, 0xFF, 0x59, 0xC3, 0x33, 0xC0, 0x59, 0xC3];
static C_AA68B0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_aa68b0(r: &mut Pushad, a: *const u32) { bump(&C_AA68B0); unsafe { i_aa68b0(r, a) } }
thunk!(t_aa68b0, e_aa68b0, "ret");
const B_AA76F0: [u8; 143] = [0x55, 0x8B, 0x6C, 0x24, 0x08, 0x85, 0xED, 0x0F, 0x84, 0x7D, 0x00, 0x00, 0x00, 0x83, 0x7C, 0x24, 0x0C, 0x00, 0x74, 0x76, 0x80, 0xBD, 0xD8, 0x84, 0x00, 0x00, 0x01, 0x57, 0xBF, 0x08, 0x00, 0x00, 0x00, 0x75, 0x06, 0x8B, 0xBD, 0xE8, 0x6C, 0x00, 0x00, 0x53, 0x33, 0xD2, 0x85, 0xFF, 0x56, 0x76, 0x4A, 0x8A, 0x9D, 0xD8, 0x84, 0x00, 0x00, 0x8D, 0xB5, 0xBC, 0x8A, 0x00, 0x00, 0x8D, 0x49, 0x00, 0x80, 0xFB, 0x01, 0x74, 0x07, 0xB8, 0x08, 0x00, 0x00, 0x00, 0xEB, 0x0A, 0x8B, 0x85, 0xE8, 0x6C, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x1B, 0x3B, 0xD0, 0x7D, 0x17, 0x8B, 0x06, 0xE8, 0x0F, 0x96, 0xEB, 0xFF, 0x85, 0xC0, 0x74, 0x0C, 0x8B, 0x40, 0x44, 0x8B, 0x4C, 0x24, 0x18, 0x3B, 0x41, 0x44, 0x74, 0x12, 0x83, 0xC2, 0x01, 0x83, 0xC6, 0x24, 0x3B, 0xD7, 0x72, 0xC5, 0x5E, 0x5B, 0x5F, 0x83, 0xC8, 0xFF, 0x5D, 0xC3, 0x5E, 0x5B, 0x5F, 0x8B, 0xC2, 0x5D, 0xC3, 0x83, 0xC8, 0xFF, 0x5D, 0xC3];
static C_AA76F0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_aa76f0(r: &mut Pushad, a: *const u32) { bump(&C_AA76F0); unsafe { i_aa76f0(r, a) } }
thunk!(t_aa76f0, e_aa76f0, "ret");
const B_AA80C0: [u8; 66] = [0x80, 0xBA, 0xD8, 0x84, 0x00, 0x00, 0x01, 0xC6, 0x06, 0x00, 0xC6, 0x07, 0x00, 0x75, 0x32, 0xE8, 0xEC, 0xF6, 0xFF, 0xFF, 0x83, 0xF8, 0xFF, 0x74, 0x28, 0x8D, 0x04, 0xC0, 0xC1, 0xE0, 0x05, 0x8B, 0x94, 0x10, 0x7C, 0x06, 0x00, 0x00, 0xF7, 0xC2, 0x00, 0x00, 0x40, 0x00, 0x75, 0x13, 0xF6, 0xC2, 0x04, 0xC6, 0x06, 0x01, 0x74, 0x0B, 0xF7, 0xC2, 0x00, 0x00, 0x20, 0x00, 0x75, 0x03, 0xC6, 0x07, 0x01, 0xC3];
static C_AA80C0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_aa80c0(r: &mut Pushad, a: *const u32) { bump(&C_AA80C0); unsafe { i_aa80c0(r, a) } }
thunk!(t_aa80c0, e_aa80c0, "ret");
const B_AB1740: [u8; 50] = [0x85, 0xC9, 0x74, 0x19, 0x8B, 0xC1, 0x25, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE0, 0x04, 0x8B, 0x80, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x05, 0x39, 0x48, 0x44, 0x74, 0x02, 0x33, 0xC0, 0x80, 0xB8, 0xD8, 0x84, 0x00, 0x00, 0x01, 0x74, 0x03, 0x33, 0xC0, 0xC3, 0x8B, 0x80, 0x3C, 0x05, 0x00, 0x00, 0xC3];
static C_AB1740: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ab1740(r: &mut Pushad, a: *const u32) { bump(&C_AB1740); unsafe { i_ab1740(r, a) } }
thunk!(t_ab1740, e_ab1740, "ret");
const B_AB50C0: [u8; 28] = [0x85, 0xC0, 0x75, 0x03, 0x32, 0xC0, 0xC3, 0x8B, 0x80, 0xE4, 0x84, 0x00, 0x00, 0x33, 0xC9, 0x83, 0xB8, 0xC0, 0x02, 0x00, 0x00, 0x08, 0x0F, 0x94, 0xC1, 0x8A, 0xC1, 0xC3];
static C_AB50C0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ab50c0(r: &mut Pushad, a: *const u32) { bump(&C_AB50C0); unsafe { i_ab50c0(r, a) } }
thunk!(t_ab50c0, e_ab50c0, "ret");
const B_AB5220: [u8; 81] = [0x85, 0xC0, 0x74, 0x14, 0x8B, 0x80, 0xE4, 0x84, 0x00, 0x00, 0x83, 0xB8, 0x9C, 0x00, 0x00, 0x00, 0x03, 0x0F, 0x94, 0xC1, 0x84, 0xC9, 0x75, 0x03, 0x32, 0xC0, 0xC3, 0x85, 0xC0, 0x56, 0x57, 0x74, 0x1A, 0x8D, 0xB0, 0x80, 0x00, 0x00, 0x00, 0x33, 0xC0, 0xBF, 0x78, 0x8B, 0xDE, 0x00, 0xB9, 0x10, 0x00, 0x00, 0x00, 0xF3, 0xA6, 0x5F, 0x0F, 0x94, 0xC0, 0x5E, 0xC3, 0x33, 0xF6, 0x33, 0xC0, 0xBF, 0x78, 0x8B, 0xDE, 0x00, 0xB9, 0x10, 0x00, 0x00, 0x00, 0xF3, 0xA6, 0x5F, 0x0F, 0x94, 0xC0, 0x5E, 0xC3];
static C_AB5220: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ab5220(r: &mut Pushad, a: *const u32) { bump(&C_AB5220); unsafe { i_ab5220(r, a) } }
thunk!(t_ab5220, e_ab5220, "ret");
const B_AB5280: [u8; 36] = [0x85, 0xC0, 0x7C, 0x1D, 0x3B, 0x05, 0xD8, 0xA0, 0x52, 0x02, 0x7D, 0x15, 0x69, 0xC0, 0xD0, 0x07, 0x00, 0x00, 0x33, 0xC9, 0x83, 0xB8, 0x94, 0xD2, 0xFA, 0x02, 0x03, 0x0F, 0x94, 0xC1, 0x8A, 0xC1, 0xC3, 0x32, 0xC0, 0xC3];
static C_AB5280: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ab5280(r: &mut Pushad, a: *const u32) { bump(&C_AB5280); unsafe { i_ab5280(r, a) } }
thunk!(t_ab5280, e_ab5280, "ret");
const B_AB5390: [u8; 43] = [0x85, 0xC9, 0x74, 0x1F, 0x8B, 0xC1, 0x25, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE0, 0x04, 0x8B, 0x80, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x0B, 0x39, 0x48, 0x44, 0x75, 0x06, 0x83, 0x78, 0x4C, 0x05, 0x74, 0x03, 0x32, 0xC0, 0xC3, 0xE9, 0x85, 0xFF, 0xFF, 0xFF];
static C_AB5390: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ab5390(r: &mut Pushad, a: *const u32) { bump(&C_AB5390); unsafe { i_ab5390(r, a) } }
thunk!(t_ab5390, e_ab5390, "ret");
const B_AB6D40: [u8; 40] = [0x51, 0x85, 0xF6, 0x74, 0x21, 0x8B, 0x86, 0x48, 0x8F, 0x00, 0x00, 0xA8, 0x02, 0x74, 0x17, 0x83, 0xE0, 0xFD, 0x89, 0x86, 0x48, 0x8F, 0x00, 0x00, 0x8B, 0xC6, 0xE8, 0xA1, 0xC7, 0x9C, 0xFF, 0x8B, 0xCE, 0xE8, 0x1A, 0xD2, 0x04, 0x00, 0x59, 0xC3];
static C_AB6D40: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ab6d40(r: &mut Pushad, a: *const u32) { bump(&C_AB6D40); unsafe { i_ab6d40(r, a) } }
thunk!(t_ab6d40, e_ab6d40, "ret");
const B_AB6E00: [u8; 19] = [0x85, 0xC0, 0x75, 0x03, 0x32, 0xC0, 0xC3, 0x8B, 0x80, 0x48, 0x8F, 0x00, 0x00, 0xD1, 0xE8, 0x83, 0xE0, 0x01, 0xC3];
static C_AB6E00: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ab6e00(r: &mut Pushad, a: *const u32) { bump(&C_AB6E00); unsafe { i_ab6e00(r, a) } }
thunk!(t_ab6e00, e_ab6e00, "ret");
const B_AA64E0: [u8; 92] = [0x85, 0xC9, 0x74, 0x55, 0x8B, 0xC1, 0x25, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE0, 0x04, 0x8B, 0x80, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x41, 0x39, 0x48, 0x44, 0x75, 0x3C, 0x83, 0x78, 0x4C, 0x05, 0x75, 0x36, 0x80, 0xB8, 0xD8, 0x84, 0x00, 0x00, 0x01, 0x75, 0x2D, 0x8B, 0x88, 0xE4, 0x84, 0x00, 0x00, 0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00, 0x83, 0xE9, 0x03, 0x74, 0x1C, 0x83, 0xE9, 0x01, 0x74, 0x0D, 0x8B, 0x90, 0x3C, 0x05, 0x00, 0x00, 0xD9, 0x82, 0x2C, 0x01, 0x00, 0x00, 0xC3, 0x8B, 0x80, 0x50, 0x05, 0x00, 0x00, 0xD9, 0x40, 0x6C, 0xC3, 0xD9, 0xEE, 0xC3];
static C_AA64E0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_aa64e0(r: &mut Pushad, a: *const u32) -> f32 { bump(&C_AA64E0); unsafe { i_aa64e0(r, a) } }
thunk!(t_aa64e0, e_aa64e0, "ret");
const B_ADD870: [u8; 72] = [0x85, 0xC0, 0x74, 0x11, 0x8B, 0x88, 0xE4, 0x84, 0x00, 0x00, 0x8B, 0x89, 0x9C, 0x00, 0x00, 0x00, 0x83, 0xF9, 0x01, 0x74, 0x03, 0x32, 0xC0, 0xC3, 0x80, 0xB8, 0xD8, 0x84, 0x00, 0x00, 0x01, 0x75, 0xF4, 0x8B, 0x80, 0x3C, 0x05, 0x00, 0x00, 0x83, 0xB8, 0xF4, 0x04, 0x00, 0x00, 0x00, 0x74, 0x15, 0xD9, 0xEE, 0xD8, 0x98, 0xF8, 0x04, 0x00, 0x00, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x06, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3, 0x33, 0xC0, 0xC3];
static C_ADD870: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_add870(r: &mut Pushad, a: *const u32) { bump(&C_ADD870); unsafe { i_add870(r, a) } }
thunk!(t_add870, e_add870, "ret");
const B_B03F80: [u8; 65] = [0x85, 0xC9, 0x74, 0x3C, 0x8B, 0x81, 0xE4, 0x84, 0x00, 0x00, 0x8B, 0x80, 0x9C, 0x00, 0x00, 0x00, 0x83, 0xF8, 0x02, 0x74, 0x0A, 0x83, 0xF8, 0x03, 0x75, 0x26, 0x83, 0xF8, 0x02, 0x75, 0x08, 0x8D, 0x81, 0xD4, 0x02, 0x00, 0x00, 0xEB, 0x0B, 0x83, 0xF8, 0x03, 0x75, 0x14, 0x8D, 0x81, 0x08, 0x05, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x0A, 0x8A, 0x08, 0x80, 0xE1, 0xFE, 0x80, 0xC9, 0x02, 0x88, 0x08, 0xC3];
static C_B03F80: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b03f80(r: &mut Pushad, a: *const u32) { bump(&C_B03F80); unsafe { i_b03f80(r, a) } }
thunk!(t_b03f80, e_b03f80, "ret");
const B_B168F0: [u8; 30] = [0x33, 0xC0, 0x81, 0xC1, 0x4C, 0x03, 0x00, 0x00, 0x39, 0x11, 0x74, 0x11, 0x83, 0xC0, 0x01, 0x81, 0xC1, 0xA8, 0x00, 0x00, 0x00, 0x83, 0xF8, 0x08, 0x7C, 0xEE, 0x83, 0xC8, 0xFF, 0xC3];
static C_B168F0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b168f0(r: &mut Pushad, a: *const u32) { bump(&C_B168F0); unsafe { i_b168f0(r, a) } }
thunk!(t_b168f0, e_b168f0, "ret");
const B_B71730: [u8; 41] = [0x56, 0x33, 0xF6, 0x8B, 0x04, 0xB5, 0x60, 0x01, 0xDD, 0x00, 0x57, 0x50, 0xE8, 0xEF, 0x78, 0x12, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x0D, 0x83, 0xC6, 0x01, 0x83, 0xFE, 0x17, 0x72, 0xE3, 0x83, 0xC8, 0xFF, 0x5E, 0xC3, 0x8B, 0xC6, 0x5E, 0xC3];
static C_B71730: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b71730(r: &mut Pushad, a: *const u32) { bump(&C_B71730); unsafe { i_b71730(r, a) } }
thunk!(t_b71730, e_b71730, "ret");
const B_B698B0: [u8; 76] = [0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x33, 0xF6, 0x39, 0x35, 0x50, 0x7B, 0x2D, 0x02, 0x57, 0x7E, 0x26, 0x33, 0xFF, 0xA1, 0x54, 0x7B, 0x2D, 0x02, 0x8B, 0x0C, 0x07, 0x53, 0x51, 0xE8, 0x5E, 0xF7, 0x12, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x14, 0x83, 0xC6, 0x01, 0x83, 0xC7, 0x14, 0x3B, 0x35, 0x50, 0x7B, 0x2D, 0x02, 0x7C, 0xDC, 0x5F, 0x5E, 0x33, 0xC0, 0x5B, 0xC3, 0xA1, 0x54, 0x7B, 0x2D, 0x02, 0x5F, 0x8D, 0x14, 0xB6, 0x5E, 0x8D, 0x04, 0x90, 0x5B, 0xC3];
static C_B698B0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b698b0(r: &mut Pushad, a: *const u32) { bump(&C_B698B0); unsafe { i_b698b0(r, a) } }
thunk!(t_b698b0, e_b698b0, "ret");
const B_B8ABD0: [u8; 98] = [0x39, 0x05, 0xAC, 0xA1, 0x52, 0x02, 0x75, 0x16, 0x8B, 0x08, 0x3B, 0xC8, 0x75, 0x0A, 0x33, 0xD2, 0x89, 0x15, 0xAC, 0xA1, 0x52, 0x02, 0xEB, 0x17, 0x89, 0x0D, 0xAC, 0xA1, 0x52, 0x02, 0x8B, 0x48, 0x04, 0x8B, 0x10, 0x89, 0x11, 0x8B, 0x50, 0x04, 0x8B, 0x08, 0x89, 0x51, 0x04, 0x33, 0xD2, 0x8B, 0x0D, 0xA8, 0xA1, 0x52, 0x02, 0x3B, 0xCA, 0x89, 0x50, 0x04, 0x89, 0x10, 0x75, 0x0E, 0x89, 0x00, 0x89, 0x40, 0x04, 0xA3, 0xA8, 0xA1, 0x52, 0x02, 0x89, 0x50, 0x4C, 0xC3, 0x56, 0x8B, 0x71, 0x04, 0x89, 0x70, 0x04, 0x89, 0x08, 0x8B, 0x71, 0x04, 0x89, 0x06, 0x89, 0x41, 0x04, 0x5E, 0x89, 0x50, 0x4C, 0xC3];
static C_B8ABD0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b8abd0(r: &mut Pushad, a: *const u32) { bump(&C_B8ABD0); unsafe { i_b8abd0(r, a) } }
thunk!(t_b8abd0, e_b8abd0, "ret");
const B_B8B7B0: [u8; 38] = [0x56, 0x8B, 0x35, 0xAC, 0xA1, 0x52, 0x02, 0x85, 0xF6, 0x74, 0x19, 0xEB, 0x03, 0x8D, 0x49, 0x00, 0x56, 0xE8, 0x2A, 0xF5, 0xFF, 0xFF, 0x8B, 0x36, 0x3B, 0x35, 0xAC, 0xA1, 0x52, 0x02, 0x74, 0x04, 0x85, 0xF6, 0x75, 0xEC, 0x5E, 0xC3];
static C_B8B7B0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b8b7b0(r: &mut Pushad, a: *const u32) { bump(&C_B8B7B0); unsafe { i_b8b7b0(r, a) } }
thunk!(t_b8b7b0, e_b8b7b0, "ret");
const B_B80020: [u8; 71] = [0x56, 0x57, 0x8B, 0x3D, 0x0C, 0xF6, 0x19, 0x03, 0x85, 0xFF, 0x74, 0x2E, 0x8D, 0x64, 0x24, 0x00, 0x8B, 0x47, 0x18, 0xE8, 0xB8, 0xB8, 0xF0, 0xFF, 0x68, 0xFF, 0xFF, 0x00, 0x00, 0x57, 0xBA, 0x05, 0x00, 0x00, 0x00, 0xE8, 0xD8, 0x95, 0x95, 0xFF, 0x8B, 0x7F, 0x34, 0x83, 0xC4, 0x08, 0x3B, 0x3D, 0x0C, 0xF6, 0x19, 0x03, 0x74, 0x04, 0x85, 0xFF, 0x75, 0xD6, 0xBE, 0x00, 0xF6, 0x19, 0x03, 0xE8, 0x7C, 0x18, 0x00, 0x00, 0x5F, 0x5E, 0xC3];
static C_B80020: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b80020(r: &mut Pushad, a: *const u32) { bump(&C_B80020); unsafe { i_b80020(r, a) } }
thunk!(t_b80020, e_b80020, "ret");
const B_AC5FB0: [u8; 50] = [0x56, 0xE8, 0x3A, 0xFF, 0xFF, 0xFF, 0xA1, 0x9C, 0xA8, 0xFA, 0x02, 0x85, 0xC0, 0x8B, 0xF0, 0x74, 0x1F, 0x80, 0x7E, 0x6C, 0x00, 0x74, 0x0E, 0x56, 0xE8, 0x43, 0x00, 0x00, 0x00, 0xA1, 0x9C, 0xA8, 0xFA, 0x02, 0x83, 0xC4, 0x04, 0x8B, 0x76, 0x7C, 0x3B, 0xF0, 0x74, 0x04, 0x85, 0xF6, 0x75, 0xE1, 0x5E, 0xC3];
static C_AC5FB0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ac5fb0(r: &mut Pushad, a: *const u32) { bump(&C_AC5FB0); unsafe { i_ac5fb0(r, a) } }
thunk!(t_ac5fb0, e_ac5fb0, "ret");
const B_AE3E80: [u8; 87] = [0x69, 0xC0, 0xD0, 0x07, 0x00, 0x00, 0x05, 0xFC, 0xD1, 0xFA, 0x02, 0x8B, 0x54, 0x24, 0x04, 0x56, 0x8B, 0xF0, 0x8A, 0x46, 0x78, 0x2C, 0x01, 0xF6, 0xD8, 0x57, 0x1B, 0xC0, 0xF7, 0xD0, 0x23, 0xF0, 0x8B, 0x06, 0x8B, 0x40, 0x3C, 0x8B, 0x40, 0x30, 0x8B, 0x38, 0x89, 0x3A, 0x8B, 0x78, 0x04, 0x89, 0x7A, 0x04, 0x8B, 0x40, 0x08, 0x89, 0x42, 0x08, 0x8B, 0x16, 0x8B, 0x42, 0x3C, 0x8B, 0x40, 0x30, 0x8B, 0x50, 0x0C, 0x83, 0xC0, 0x0C, 0x89, 0x11, 0x8B, 0x50, 0x04, 0x89, 0x51, 0x04, 0x8B, 0x40, 0x08, 0x5F, 0x89, 0x41, 0x08, 0x5E, 0xC3];
static C_AE3E80: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ae3e80(r: &mut Pushad, a: *const u32) { bump(&C_AE3E80); unsafe { i_ae3e80(r, a) } }
thunk!(t_ae3e80, e_ae3e80, "ret");
const B_B07DF0: [u8; 53] = [0xE8, 0x3B, 0xFC, 0xFF, 0xFF, 0x85, 0xC0, 0x74, 0x28, 0x8B, 0x48, 0x04, 0x83, 0xF9, 0x01, 0x75, 0x04, 0x8B, 0x40, 0x60, 0xC3, 0x83, 0xF9, 0x02, 0x75, 0x12, 0x8B, 0x88, 0x84, 0x00, 0x00, 0x00, 0x83, 0xF9, 0xFF, 0x75, 0x04, 0x8B, 0x40, 0x28, 0xC3, 0x8B, 0xC1, 0xC3, 0x83, 0xF9, 0x03, 0x74, 0xF4, 0x83, 0xC8, 0xFF, 0xC3];
static C_B07DF0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b07df0(r: &mut Pushad, a: *const u32) { bump(&C_B07DF0); unsafe { i_b07df0(r, a) } }
thunk!(t_b07df0, e_b07df0, "ret");
const B_613F50: [u8; 95] = [0x83, 0xEC, 0x18, 0x56, 0xC7, 0x44, 0x24, 0x04, 0x58, 0x56, 0xDF, 0x00, 0xC7, 0x44, 0x24, 0x08, 0x60, 0x56, 0xDF, 0x00, 0xC7, 0x44, 0x24, 0x0C, 0x68, 0x56, 0xDF, 0x00, 0xC7, 0x44, 0x24, 0x10, 0x70, 0x56, 0xDF, 0x00, 0xC7, 0x44, 0x24, 0x14, 0x68, 0xF9, 0xDE, 0x00, 0xC7, 0x44, 0x24, 0x18, 0x78, 0x56, 0xDF, 0x00, 0x33, 0xF6, 0x8B, 0x44, 0xB4, 0x04, 0x57, 0x50, 0xE8, 0x9F, 0x50, 0x68, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x10, 0x83, 0xC6, 0x01, 0x83, 0xFE, 0x06, 0x7C, 0xE6, 0x83, 0xC8, 0xFF, 0x5E, 0x83, 0xC4, 0x18, 0xC3, 0x8B, 0xC6, 0x5E, 0x83, 0xC4, 0x18, 0xC3];
static C_613F50: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_613f50(r: &mut Pushad, a: *const u32) { bump(&C_613F50); unsafe { i_613f50(r, a) } }
thunk!(t_613f50, e_613f50, "ret");
const B_73B790: [u8; 78] = [0xA1, 0x88, 0x7E, 0x52, 0x02, 0x85, 0xC0, 0x56, 0x0F, 0xB7, 0xC8, 0x74, 0x3F, 0x66, 0x83, 0xF9, 0x0C, 0x73, 0x39, 0x0F, 0xB7, 0xF1, 0x69, 0xF6, 0x7C, 0x05, 0x00, 0x00, 0x81, 0xC6, 0xB0, 0xF6, 0x19, 0x03, 0x39, 0x46, 0x4C, 0x75, 0x25, 0x56, 0xE8, 0x43, 0x5C, 0x45, 0x00, 0xA1, 0xEC, 0xA1, 0x52, 0x02, 0x83, 0xC4, 0x04, 0x85, 0xC0, 0x74, 0x06, 0x56, 0xFF, 0xD0, 0x83, 0xC4, 0x04, 0xE8, 0x1C, 0xF2, 0x44, 0x00, 0x8B, 0xC6, 0x5E, 0xE9, 0xF4, 0xF3, 0x44, 0x00, 0x5E, 0xC3];
static C_73B790: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_73b790(r: &mut Pushad, a: *const u32) { bump(&C_73B790); unsafe { i_73b790(r, a) } }
thunk!(t_73b790, e_73b790, "ret");
const B_4C2D30: [u8; 133] = [0x51, 0x83, 0x3D, 0x08, 0x6D, 0x52, 0x02, 0x00, 0x56, 0x57, 0x75, 0x75, 0x33, 0xFF, 0x39, 0x3D, 0x18, 0x6D, 0x52, 0x02, 0x7E, 0x61, 0xBE, 0x40, 0x20, 0x62, 0x02, 0xEB, 0x03, 0x8D, 0x49, 0x00, 0x8B, 0x4E, 0xDC, 0x85, 0xC9, 0x74, 0x42, 0x8B, 0xC1, 0x25, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE0, 0x04, 0x8B, 0x80, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x2E, 0x39, 0x48, 0x44, 0x75, 0x29, 0x83, 0x78, 0x4C, 0x05, 0x75, 0x23, 0x8B, 0x56, 0x0C, 0x52, 0x8D, 0x56, 0xF4, 0x52, 0x8B, 0x56, 0xF0, 0x52, 0x8B, 0x56, 0xEC, 0x52, 0x8D, 0x56, 0xE0, 0x52, 0x8B, 0x56, 0xD8, 0x51, 0x50, 0x8B, 0xCE, 0xE8, 0xAA, 0x77, 0x5E, 0x00, 0x83, 0xC4, 0x1C, 0x83, 0xC7, 0x01, 0x83, 0xC6, 0x38, 0x3B, 0x3D, 0x18, 0x6D, 0x52, 0x02, 0x7C, 0xA9, 0xC7, 0x05, 0x18, 0x6D, 0x52, 0x02, 0x00, 0x00, 0x00, 0x00, 0x5F, 0x5E, 0x59, 0xC3];
static C_4C2D30: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_4c2d30(r: &mut Pushad, a: *const u32) { bump(&C_4C2D30); unsafe { i_4c2d30(r, a) } }
thunk!(t_4c2d30, e_4c2d30, "ret");
const B_4B11F0: [u8; 190] = [0x51, 0xA0, 0x2F, 0xE7, 0x40, 0x01, 0x38, 0x05, 0xE7, 0x96, 0xE9, 0x00, 0x53, 0x55, 0x56, 0x57, 0x0F, 0x84, 0xA2, 0x00, 0x00, 0x00, 0xA2, 0xE7, 0x96, 0xE9, 0x00, 0xA1, 0x90, 0x6C, 0x52, 0x02, 0x33, 0xD2, 0x85, 0xC0, 0x0F, 0x8E, 0x85, 0x00, 0x00, 0x00, 0x8B, 0x35, 0x94, 0x6C, 0x52, 0x02, 0x8B, 0x2D, 0x14, 0x8C, 0x52, 0x02, 0xBF, 0x0C, 0xBD, 0x7A, 0x02, 0x83, 0xC6, 0x58, 0x8B, 0xD8, 0x83, 0x7E, 0xF4, 0x00, 0x75, 0x09, 0xF6, 0x06, 0x01, 0x75, 0x04, 0xB1, 0x01, 0xEB, 0x02, 0x32, 0xC9, 0x85, 0xED, 0x74, 0x17, 0x55, 0xE8, 0xA5, 0xEA, 0x35, 0x00, 0x84, 0xC0, 0x75, 0x0D, 0x83, 0x7F, 0xFC, 0x00, 0x75, 0x3C, 0xF6, 0x07, 0x04, 0x74, 0x06, 0xEB, 0x35, 0x84, 0xC9, 0x74, 0x31, 0x8B, 0x46, 0x48, 0x03, 0xC2, 0x99, 0x85, 0xD2, 0x7C, 0x10, 0x7F, 0x07, 0x3D, 0x00, 0x94, 0x35, 0x77, 0x76, 0x07, 0xBA, 0x00, 0x94, 0x35, 0x77, 0xEB, 0x17, 0x83, 0xFA, 0xFF, 0x7F, 0x10, 0x7C, 0x07, 0x3D, 0x00, 0x6C, 0xCA, 0x88, 0x73, 0x07, 0xBA, 0x00, 0x6C, 0xCA, 0x88, 0xEB, 0x02, 0x8B, 0xD0, 0x83, 0xC7, 0x0C, 0x81, 0xC6, 0xA8, 0x00, 0x00, 0x00, 0x83, 0xEB, 0x01, 0x75, 0x91, 0x52, 0xE8, 0xCB, 0x7A, 0x09, 0x00, 0x83, 0xC4, 0x04, 0x5F, 0x5E, 0x5D, 0x5B, 0x59, 0xC3];
static C_4B11F0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_4b11f0(r: &mut Pushad, a: *const u32) { bump(&C_4B11F0); unsafe { i_4b11f0(r, a) } }
thunk!(t_4b11f0, e_4b11f0, "ret");
const B_4AA930: [u8; 192] = [0xA0, 0x48, 0x8B, 0x52, 0x02, 0x3C, 0x01, 0x75, 0x10, 0x8A, 0x0D, 0x49, 0x8B, 0x52, 0x02, 0x84, 0xC9, 0x75, 0x06, 0xA1, 0xAC, 0x23, 0xFA, 0x00, 0xC3, 0x8B, 0x0D, 0xC4, 0xFB, 0xF6, 0x00, 0x33, 0xC0, 0x85, 0xC9, 0x56, 0x8B, 0xD1, 0x7E, 0x1F, 0xEB, 0x06, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x34, 0x85, 0xD8, 0xFB, 0xF6, 0x00, 0xF6, 0x46, 0x1C, 0x03, 0x74, 0x03, 0x83, 0xEA, 0x01, 0x83, 0xC0, 0x01, 0x3B, 0xC1, 0x7C, 0xE9, 0x83, 0xFA, 0x03, 0x57, 0x7D, 0x61, 0xA1, 0x4C, 0x89, 0xF7, 0x00, 0x85, 0xC0, 0x74, 0x23, 0x83, 0x78, 0x08, 0x01, 0x7F, 0x1D, 0x83, 0xB8, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x75, 0x14, 0x8B, 0x54, 0x24, 0x0C, 0x3B, 0x15, 0xD0, 0x18, 0x77, 0x02, 0x76, 0x08, 0x5F, 0xB8, 0x7C, 0x30, 0x77, 0x02, 0x5E, 0xC3, 0x33, 0xFF, 0xBE, 0x94, 0x18, 0x77, 0x02, 0x8B, 0x06, 0x8B, 0x50, 0x0C, 0x8B, 0xCE, 0xFF, 0xD2, 0x8B, 0x4E, 0x3C, 0x2B, 0xC8, 0x74, 0x23, 0x83, 0xC6, 0x58, 0x83, 0xC7, 0x01, 0x81, 0xFE, 0x9C, 0x19, 0x77, 0x02, 0x7C, 0xE2, 0x8B, 0x15, 0x44, 0x19, 0x77, 0x02, 0x8B, 0x42, 0x0C, 0xB9, 0x44, 0x19, 0x77, 0x02, 0xFF, 0xD0, 0x5F, 0x33, 0xC0, 0x5E, 0xC3, 0x8B, 0xC7, 0x6B, 0xC0, 0x58, 0x5F, 0x05, 0x94, 0x18, 0x77, 0x02, 0x5E, 0xC3];
static C_4AA930: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_4aa930(r: &mut Pushad, a: *const u32) { bump(&C_4AA930); unsafe { i_4aa930(r, a) } }
thunk!(t_4aa930, e_4aa930, "ret");
const B_A17600: [u8; 48] = [0x8B, 0x0D, 0x00, 0xF1, 0x1F, 0x02, 0x81, 0xF9, 0xE8, 0x03, 0x00, 0x00, 0x7D, 0x21, 0x8D, 0x04, 0x49, 0x83, 0xC1, 0x01, 0x8D, 0x04, 0x85, 0x20, 0xC2, 0x1F, 0x02, 0x89, 0x0D, 0x00, 0xF1, 0x1F, 0x02, 0x8B, 0x4C, 0x24, 0x04, 0x89, 0x08, 0x33, 0xC9, 0x89, 0x48, 0x04, 0x89, 0x48, 0x08, 0xC3];
static C_A17600: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_a17600(r: &mut Pushad, a: *const u32) { bump(&C_A17600); unsafe { i_a17600(r, a) } }
thunk!(t_a17600, e_a17600, "ret");
const B_A18340: [u8; 56] = [0x56, 0xB8, 0xD8, 0x00, 0xE4, 0x02, 0x33, 0xC9, 0xBE, 0x00, 0x02, 0x00, 0x00, 0x8D, 0x49, 0x00, 0x8D, 0x91, 0xD0, 0x68, 0xE4, 0x02, 0x89, 0x50, 0xF8, 0x8D, 0x91, 0xD0, 0x98, 0xE4, 0x02, 0x89, 0x50, 0xFC, 0x89, 0x10, 0xC7, 0x40, 0x04, 0x02, 0x00, 0x00, 0x00, 0x83, 0xC0, 0x34, 0x83, 0xC1, 0x18, 0x83, 0xEE, 0x01, 0x75, 0xDA, 0x5E, 0xC3];
static C_A18340: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_a18340(r: &mut Pushad, a: *const u32) { bump(&C_A18340); unsafe { i_a18340(r, a) } }
thunk!(t_a18340, e_a18340, "ret");
const B_94EAB0: [u8; 49] = [0x51, 0x56, 0x57, 0x8B, 0x3D, 0x90, 0xE0, 0x15, 0x02, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x85, 0xFF, 0x74, 0x19, 0x8B, 0x07, 0x8B, 0xF0, 0x2B, 0x35, 0x90, 0xE0, 0x15, 0x02, 0xF7, 0xDE, 0x1B, 0xF6, 0x23, 0xF0, 0xE8, 0x47, 0xFD, 0xFF, 0xFF, 0x8B, 0xFE, 0xEB, 0xE3, 0x5F, 0x5E, 0x59, 0xC3];
static C_94EAB0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_94eab0(r: &mut Pushad, a: *const u32) { bump(&C_94EAB0); unsafe { i_94eab0(r, a) } }
thunk!(t_94eab0, e_94eab0, "ret");
const B_9F9E50: [u8; 69] = [0x53, 0x8B, 0x5C, 0x24, 0x10, 0x55, 0x8B, 0x6C, 0x24, 0x10, 0x56, 0x57, 0x8B, 0xF8, 0x85, 0xFF, 0x75, 0x0D, 0x8B, 0x4D, 0x18, 0x0F, 0xB7, 0xC3, 0x8D, 0x04, 0xC0, 0x8B, 0x7C, 0x81, 0x20, 0xE8, 0x8C, 0xD8, 0xFF, 0xFF, 0x8B, 0xF0, 0x85, 0xF6, 0x75, 0x05, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3, 0x8B, 0x4C, 0x24, 0x14, 0x6A, 0x00, 0x53, 0x55, 0x57, 0x56, 0xE8, 0x12, 0x00, 0x00, 0x00, 0x5F, 0x8B, 0xC6, 0x5E, 0x5D, 0x5B, 0xC3];
static C_9F9E50: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_9f9e50(r: &mut Pushad, a: *const u32) { bump(&C_9F9E50); unsafe { i_9f9e50(r, a) } }
thunk!(t_9f9e50, e_9f9e50, "ret");
const B_9C3F90: [u8; 26] = [0x83, 0x7C, 0x24, 0x04, 0x00, 0x74, 0x10, 0x85, 0xC0, 0x74, 0x0C, 0x8B, 0x40, 0x08, 0x89, 0x4C, 0x24, 0x04, 0xE9, 0xA9, 0xFF, 0xFF, 0xFF, 0x33, 0xC0, 0xC3];
static C_9C3F90: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_9c3f90(r: &mut Pushad, a: *const u32) { bump(&C_9C3F90); unsafe { i_9c3f90(r, a) } }
thunk!(t_9c3f90, e_9c3f90, "ret");
const B_9C3EA0: [u8; 107] = [0x85, 0xF6, 0x53, 0x8B, 0x5C, 0x24, 0x08, 0x74, 0x5E, 0x85, 0xFF, 0x74, 0x5A, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x39, 0x46, 0x4C, 0x75, 0x49, 0x38, 0x86, 0xCC, 0x03, 0x00, 0x00, 0x75, 0x41, 0x53, 0x8B, 0xC7, 0xE8, 0x19, 0xEE, 0x1A, 0x00, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x75, 0x32, 0x8B, 0xCE, 0xE8, 0x2B, 0x27, 0xF6, 0xFF, 0x84, 0xC0, 0x74, 0x19, 0x8B, 0x47, 0x08, 0x83, 0x78, 0x34, 0x16, 0x74, 0x10, 0x8B, 0x8E, 0xDC, 0x11, 0x00, 0x00, 0x53, 0x8B, 0xC7, 0xE8, 0x30, 0x50, 0x1A, 0x00, 0x5B, 0xC3, 0x84, 0xDB, 0x75, 0x05, 0x8B, 0x47, 0x14, 0x5B, 0xC3, 0x8B, 0x47, 0x1C, 0x5B, 0xC3, 0xB8, 0xFF, 0xFF, 0xFF, 0x7F, 0x5B, 0xC3, 0x33, 0xC0, 0x5B, 0xC3];
static C_9C3EA0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_9c3ea0(r: &mut Pushad, a: *const u32) { bump(&C_9C3EA0); unsafe { i_9c3ea0(r, a) } }
thunk!(t_9c3ea0, e_9c3ea0, "ret");
const B_9C3D40: [u8; 159] = [0x85, 0xC0, 0x8B, 0x54, 0x24, 0x04, 0x56, 0x8B, 0x74, 0x24, 0x0C, 0x7D, 0x04, 0x33, 0xC0, 0x5E, 0xC3, 0x74, 0xFA, 0x85, 0xD2, 0x57, 0x74, 0x2F, 0x83, 0x7A, 0x4C, 0x01, 0x75, 0x29, 0x80, 0xBA, 0xCC, 0x03, 0x00, 0x00, 0x01, 0x75, 0x20, 0x8B, 0x7E, 0x08, 0x83, 0x7F, 0x34, 0x16, 0x74, 0x17, 0x8B, 0x7C, 0x24, 0x14, 0x57, 0x51, 0x8B, 0x8A, 0xDC, 0x11, 0x00, 0x00, 0x51, 0x8B, 0xCE, 0xE8, 0xCC, 0x53, 0x1A, 0x00, 0x5F, 0x5E, 0xC3, 0x84, 0xC9, 0x8B, 0x56, 0x08, 0x75, 0x08, 0x8B, 0x92, 0xD4, 0x00, 0x00, 0x00, 0xEB, 0x06, 0x8B, 0x92, 0xD8, 0x00, 0x00, 0x00, 0x85, 0xD2, 0x75, 0x05, 0x5F, 0x33, 0xC0, 0x5E, 0xC3, 0x84, 0xC9, 0x75, 0x05, 0x83, 0xC6, 0x14, 0xEB, 0x03, 0x83, 0xC6, 0x1C, 0x8A, 0x0D, 0x48, 0x8B, 0x52, 0x02, 0x80, 0xF9, 0x01, 0x75, 0x0F, 0x8A, 0x0D, 0x49, 0x8B, 0x52, 0x02, 0x84, 0xC9, 0x75, 0x05, 0x8B, 0x4A, 0x10, 0xEB, 0x03, 0x8B, 0x4A, 0x0C, 0x8B, 0x16, 0x2B, 0xCA, 0x3B, 0xC8, 0x7D, 0x02, 0x8B, 0xC1, 0x03, 0xD0, 0x5F, 0x89, 0x16, 0x5E, 0xC3];
static C_9C3D40: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_9c3d40(r: &mut Pushad, a: *const u32) { bump(&C_9C3D40); unsafe { i_9c3d40(r, a) } }
thunk!(t_9c3d40, e_9c3d40, "ret");
const B_B97910: [u8; 51] = [0x85, 0xD2, 0x74, 0x2C, 0x8B, 0xC2, 0x83, 0xE0, 0x3F, 0x8B, 0x0C, 0x85, 0xB8, 0xF2, 0x2E, 0x02, 0x8B, 0xC1, 0x85, 0xC0, 0x74, 0x1C, 0x39, 0x50, 0x28, 0x75, 0x09, 0x39, 0x70, 0x30, 0x74, 0x12, 0x85, 0xF6, 0x74, 0x0E, 0x8B, 0x40, 0x0C, 0x3B, 0xC1, 0x74, 0x05, 0x85, 0xC0, 0x75, 0xE7, 0xC3, 0x33, 0xC0, 0xC3];
static C_B97910: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b97910(r: &mut Pushad, a: *const u32) { bump(&C_B97910); unsafe { i_b97910(r, a) } }
thunk!(t_b97910, e_b97910, "ret");
const B_B97970: [u8; 57] = [0x85, 0xD2, 0x74, 0x32, 0x85, 0xF6, 0x74, 0x2E, 0x8B, 0xC2, 0x83, 0xE0, 0x3F, 0x8B, 0x0C, 0x85, 0xB8, 0xF1, 0x2E, 0x02, 0x8B, 0xC1, 0x85, 0xC0, 0x74, 0x1E, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00, 0x39, 0x70, 0x30, 0x75, 0x05, 0x39, 0x50, 0x2C, 0x74, 0x0E, 0x8B, 0x40, 0x04, 0x3B, 0xC1, 0x74, 0x05, 0x85, 0xC0, 0x75, 0xEB, 0xC3, 0x33, 0xC0, 0xC3];
static C_B97970: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b97970(r: &mut Pushad, a: *const u32) { bump(&C_B97970); unsafe { i_b97970(r, a) } }
thunk!(t_b97970, e_b97970, "ret");
const B_B95290: [u8; 38] = [0x56, 0x8B, 0x35, 0xF4, 0xA1, 0x52, 0x02, 0x85, 0xF6, 0x74, 0x19, 0xEB, 0x03, 0x8D, 0x49, 0x00, 0xE8, 0x4B, 0x00, 0x00, 0x00, 0x8B, 0x76, 0x0C, 0x3B, 0x35, 0xF4, 0xA1, 0x52, 0x02, 0x74, 0x04, 0x85, 0xF6, 0x75, 0xEC, 0x5E, 0xC3];
static C_B95290: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b95290(r: &mut Pushad, a: *const u32) { bump(&C_B95290); unsafe { i_b95290(r, a) } }
thunk!(t_b95290, e_b95290, "ret");
const B_B982E0: [u8; 52] = [0x83, 0x3E, 0x00, 0x74, 0x2E, 0x53, 0x33, 0xDB, 0x39, 0x5E, 0x04, 0x76, 0x25, 0x57, 0x33, 0xFF, 0x8B, 0x06, 0x8B, 0x0C, 0x07, 0xE8, 0xB6, 0x46, 0x04, 0x00, 0x8B, 0x0E, 0x89, 0x44, 0x0F, 0x18, 0x8B, 0x16, 0x89, 0x5C, 0x17, 0x1C, 0x83, 0xC3, 0x01, 0x83, 0xC7, 0x24, 0x3B, 0x5E, 0x04, 0x72, 0xDF, 0x5F, 0x5B, 0xC3];
static C_B982E0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b982e0(r: &mut Pushad, a: *const u32) { bump(&C_B982E0); unsafe { i_b982e0(r, a) } }
thunk!(t_b982e0, e_b982e0, "ret");
const B_B978A0: [u8; 63] = [0x85, 0xC9, 0x75, 0x03, 0x33, 0xC0, 0xC3, 0x57, 0xE8, 0x03, 0x51, 0x04, 0x00, 0x8B, 0xF8, 0x8B, 0x06, 0x8B, 0x50, 0x1C, 0x8B, 0xCE, 0xFF, 0xD2, 0x3B, 0x05, 0x70, 0xA2, 0x52, 0x02, 0x73, 0x1B, 0xC1, 0xE0, 0x04, 0x05, 0x70, 0x23, 0x2F, 0x02, 0x85, 0xC0, 0x74, 0x0F, 0x8B, 0x40, 0x08, 0x85, 0xC0, 0x74, 0x08, 0x57, 0xE8, 0x27, 0x07, 0x00, 0x00, 0x5F, 0xC3, 0x33, 0xC0, 0x5F, 0xC3];
static C_B978A0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b978a0(r: &mut Pushad, a: *const u32) { bump(&C_B978A0); unsafe { i_b978a0(r, a) } }
thunk!(t_b978a0, e_b978a0, "ret");
const B_B97810: [u8; 76] = [0x85, 0xC9, 0x57, 0x74, 0x41, 0xE8, 0x96, 0x51, 0x04, 0x00, 0x8B, 0xF8, 0x8B, 0x06, 0x8B, 0x50, 0x1C, 0x8B, 0xCE, 0xFF, 0xD2, 0x3B, 0x05, 0x70, 0xA2, 0x52, 0x02, 0x73, 0x29, 0xC1, 0xE0, 0x04, 0x05, 0x70, 0x23, 0x2F, 0x02, 0x85, 0xC0, 0x74, 0x1D, 0x8B, 0x40, 0x08, 0x85, 0xC0, 0x74, 0x16, 0x8B, 0x4C, 0x24, 0x0C, 0x51, 0x8B, 0x4C, 0x24, 0x0C, 0x56, 0x50, 0x8B, 0xC7, 0xE8, 0xFE, 0x08, 0x00, 0x00, 0x5F, 0xC2, 0x08, 0x00, 0x32, 0xC0, 0x5F, 0xC2, 0x08, 0x00];
static C_B97810: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b97810(r: &mut Pushad, a: *const u32) { bump(&C_B97810); unsafe { i_b97810(r, a) } }
thunk!(t_b97810, e_b97810, "ret 8");
const B_B92670: [u8; 94] = [0x85, 0xC0, 0x74, 0x57, 0x85, 0xD2, 0x74, 0x53, 0x80, 0x38, 0x80, 0x75, 0x4E, 0x8B, 0x4C, 0x24, 0x04, 0x83, 0xC0, 0x01, 0x56, 0x8D, 0x74, 0x4A, 0xFE, 0x8A, 0x08, 0x80, 0xF9, 0x08, 0x74, 0x32, 0x3B, 0xD6, 0x73, 0x2E, 0xF6, 0xC1, 0x02, 0x74, 0x05, 0xC6, 0x02, 0x00, 0xEB, 0x05, 0x8A, 0x48, 0x01, 0x88, 0x0A, 0xF6, 0x00, 0x04, 0x74, 0x06, 0xC6, 0x42, 0x01, 0x00, 0xEB, 0x06, 0x8A, 0x48, 0x02, 0x88, 0x4A, 0x01, 0x8A, 0x48, 0x03, 0x83, 0xC0, 0x03, 0x83, 0xC2, 0x02, 0x80, 0xF9, 0x08, 0x75, 0xCE, 0x66, 0xC7, 0x02, 0x00, 0x00, 0xB0, 0x01, 0x5E, 0xC3, 0x32, 0xC0, 0xC3];
static C_B92670: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b92670(r: &mut Pushad, a: *const u32) { bump(&C_B92670); unsafe { i_b92670(r, a) } }
thunk!(t_b92670, e_b92670, "ret");
const B_B8AD80: [u8; 139] = [0x51, 0x85, 0xC0, 0x56, 0x57, 0x74, 0x50, 0x8B, 0x35, 0xA8, 0xA1, 0x52, 0x02, 0x85, 0xF6, 0x74, 0x46, 0x8B, 0x0E, 0x3B, 0xCE, 0x8D, 0x7E, 0x04, 0x75, 0x0C, 0xC7, 0x05, 0xA8, 0xA1, 0x52, 0x02, 0x00, 0x00, 0x00, 0x00, 0xEB, 0x13, 0x8B, 0x16, 0x89, 0x0D, 0xA8, 0xA1, 0x52, 0x02, 0x8B, 0x0F, 0x89, 0x11, 0x8B, 0x0E, 0x8B, 0x17, 0x89, 0x51, 0x04, 0x8B, 0xCE, 0xC7, 0x07, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x06, 0x00, 0x00, 0x00, 0x00, 0xE8, 0xB4, 0x07, 0x00, 0x00, 0x84, 0xC0, 0x75, 0x0D, 0x8B, 0xC6, 0xE8, 0xA9, 0xFB, 0xFF, 0xFF, 0x33, 0xC0, 0x5F, 0x5E, 0x59, 0xC3, 0xA1, 0xAC, 0xA1, 0x52, 0x02, 0x85, 0xC0, 0x75, 0x10, 0x89, 0x36, 0x89, 0x37, 0x89, 0x35, 0xAC, 0xA1, 0x52, 0x02, 0x8B, 0xC6, 0x5F, 0x5E, 0x59, 0xC3, 0x8B, 0x48, 0x04, 0x89, 0x06, 0x89, 0x0F, 0x8B, 0x50, 0x04, 0x89, 0x32, 0x89, 0x70, 0x04, 0x5F, 0x8B, 0xC6, 0x5E, 0x59, 0xC3];
static C_B8AD80: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b8ad80(r: &mut Pushad, a: *const u32) { bump(&C_B8AD80); unsafe { i_b8ad80(r, a) } }
thunk!(t_b8ad80, e_b8ad80, "ret");
const B_A7C910: [u8; 67] = [0xA1, 0x24, 0x5A, 0x22, 0x02, 0x85, 0xC0, 0x7E, 0x39, 0x8B, 0x0D, 0xEC, 0x3D, 0x22, 0x02, 0x56, 0x83, 0xC2, 0x04, 0x57, 0x83, 0xC1, 0x18, 0x8B, 0xF0, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x79, 0xEC, 0x89, 0x7A, 0xFC, 0x80, 0x39, 0x00, 0x74, 0x05, 0x8B, 0x79, 0xF8, 0xEB, 0x03, 0x8B, 0x79, 0x04, 0x89, 0x3A, 0x83, 0xC1, 0x20, 0x83, 0xC2, 0x08, 0x83, 0xEE, 0x01, 0x75, 0xE0, 0x5F, 0x5E, 0xC3];
static C_A7C910: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_a7c910(r: &mut Pushad, a: *const u32) { bump(&C_A7C910); unsafe { i_a7c910(r, a) } }
thunk!(t_a7c910, e_a7c910, "ret");
const B_A8FA90: [u8; 33] = [0xA1, 0x48, 0x18, 0x79, 0x02, 0x8B, 0x50, 0x1C, 0x6A, 0x00, 0x6A, 0x60, 0xB9, 0x48, 0x18, 0x79, 0x02, 0xFF, 0xD2, 0x85, 0xC0, 0x74, 0x07, 0xC7, 0x00, 0xA4, 0x48, 0xE4, 0x00, 0xC3, 0x33, 0xC0, 0xC3];
static C_A8FA90: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_a8fa90(r: &mut Pushad, a: *const u32) { bump(&C_A8FA90); unsafe { i_a8fa90(r, a) } }
thunk!(t_a8fa90, e_a8fa90, "ret");
const B_B959A0: [u8; 184] = [0x56, 0xBE, 0xF0, 0xB0, 0x1B, 0x03, 0xC7, 0x05, 0xF8, 0xB0, 0x1B, 0x03, 0xFF, 0xFF, 0xFF, 0xFF, 0xC7, 0x05, 0xF0, 0xB0, 0x1B, 0x03, 0x50, 0xDD, 0xEB, 0x00, 0xC7, 0x05, 0xF4, 0xB0, 0x1B, 0x03, 0x0F, 0x00, 0x00, 0x00, 0xE8, 0x17, 0x29, 0x00, 0x00, 0x8B, 0x0D, 0x70, 0xA2, 0x52, 0x02, 0x83, 0xF9, 0x20, 0x73, 0x2E, 0x8B, 0xC1, 0xC1, 0xE0, 0x04, 0x8B, 0xD1, 0x83, 0xC1, 0x01, 0xC7, 0x80, 0x70, 0x23, 0x2F, 0x02, 0x30, 0xD1, 0xE4, 0x00, 0xC7, 0x80, 0x74, 0x23, 0x2F, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0x89, 0xB0, 0x78, 0x23, 0x2F, 0x02, 0x89, 0x0D, 0x70, 0xA2, 0x52, 0x02, 0x8B, 0xC2, 0xEB, 0x03, 0x83, 0xC8, 0xFF, 0x8B, 0x35, 0x6C, 0xDF, 0xEB, 0x00, 0xA3, 0x8C, 0x6E, 0xE8, 0x00, 0x8B, 0x16, 0x83, 0xFA, 0xFF, 0x73, 0x1B, 0x83, 0x3D, 0x70, 0xDF, 0xEB, 0x00, 0x00, 0x74, 0x12, 0x68, 0x70, 0xDF, 0xEB, 0x00, 0x68, 0xC4, 0xD0, 0xE4, 0x00, 0xE8, 0xB1, 0x7D, 0x00, 0x00, 0x83, 0xC4, 0x08, 0x8B, 0x16, 0x83, 0xFA, 0xFF, 0x5E, 0x73, 0x1B, 0x83, 0x3D, 0x78, 0xDF, 0xEB, 0x00, 0x00, 0x74, 0x12, 0x68, 0x78, 0xDF, 0xEB, 0x00, 0x68, 0x24, 0xD1, 0xE4, 0x00, 0xE8, 0x8E, 0x7D, 0x00, 0x00, 0x83, 0xC4, 0x08, 0xB0, 0x01, 0xC3];
static C_B959A0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b959a0(r: &mut Pushad, a: *const u32) { bump(&C_B959A0); unsafe { i_b959a0(r, a) } }
thunk!(t_b959a0, e_b959a0, "ret");
const B_B9C450: [u8; 151] = [0xA1, 0x6C, 0xDF, 0xEB, 0x00, 0x8B, 0x08, 0x56, 0xBE, 0xD8, 0xE6, 0x1B, 0x03, 0x89, 0x0D, 0xE0, 0xE6, 0x1B, 0x03, 0xC7, 0x05, 0xD8, 0xE6, 0x1B, 0x03, 0x80, 0xDF, 0xEB, 0x00, 0xC7, 0x05, 0xDC, 0xE6, 0x1B, 0x03, 0x04, 0x00, 0x00, 0x00, 0xE8, 0x64, 0xBE, 0xFF, 0xFF, 0x8B, 0x0D, 0x70, 0xA2, 0x52, 0x02, 0x83, 0xF9, 0x20, 0x8B, 0x15, 0x6C, 0xDF, 0xEB, 0x00, 0x8B, 0x32, 0x73, 0x2C, 0x8B, 0xC1, 0xC1, 0xE0, 0x04, 0x8B, 0xD1, 0x83, 0xC1, 0x01, 0xC7, 0x80, 0x70, 0x23, 0x2F, 0x02, 0xBC, 0x99, 0xE3, 0x00, 0x89, 0xB0, 0x74, 0x23, 0x2F, 0x02, 0xC7, 0x80, 0x78, 0x23, 0x2F, 0x02, 0xD8, 0xE6, 0x1B, 0x03, 0x89, 0x0D, 0x70, 0xA2, 0x52, 0x02, 0xEB, 0x03, 0x83, 0xCA, 0xFF, 0x89, 0x15, 0x7C, 0x6E, 0xE8, 0x00, 0xE8, 0x97, 0x05, 0x00, 0x00, 0xA1, 0x7C, 0x6E, 0xE8, 0x00, 0x3B, 0x05, 0x70, 0xA2, 0x52, 0x02, 0x5E, 0x73, 0x0D, 0xC1, 0xE0, 0x04, 0xC7, 0x80, 0x7C, 0x23, 0x2F, 0x02, 0x14, 0xE0, 0xEB, 0x00, 0xB0, 0x01, 0xC3];
static C_B9C450: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b9c450(r: &mut Pushad, a: *const u32) { bump(&C_B9C450); unsafe { i_b9c450(r, a) } }
thunk!(t_b9c450, e_b9c450, "ret");
const B_B9E930: [u8; 188] = [0x8B, 0x87, 0x84, 0x00, 0x00, 0x00, 0x53, 0x33, 0xDB, 0x3B, 0xC3, 0x74, 0x17, 0x8B, 0x8F, 0x88, 0x00, 0x00, 0x00, 0x3B, 0x48, 0x28, 0x74, 0x0C, 0x89, 0x9F, 0x84, 0x00, 0x00, 0x00, 0x89, 0x9F, 0x94, 0x00, 0x00, 0x00, 0x39, 0x9F, 0x84, 0x00, 0x00, 0x00, 0x56, 0x75, 0x51, 0x8B, 0x97, 0x88, 0x00, 0x00, 0x00, 0x3B, 0xD3, 0x74, 0x14, 0x8B, 0x77, 0x30, 0xE8, 0xA1, 0x8F, 0xFF, 0xFF, 0x89, 0x87, 0x84, 0x00, 0x00, 0x00, 0x89, 0x9F, 0x94, 0x00, 0x00, 0x00, 0x39, 0x9F, 0x84, 0x00, 0x00, 0x00, 0x75, 0x2B, 0x8B, 0x97, 0x8C, 0x00, 0x00, 0x00, 0x3B, 0xD3, 0x74, 0x21, 0x8B, 0x77, 0x30, 0xE8, 0xDB, 0x8F, 0xFF, 0xFF, 0x3B, 0xC3, 0x89, 0x87, 0x84, 0x00, 0x00, 0x00, 0x74, 0x0F, 0x8B, 0x50, 0x28, 0x89, 0x97, 0x88, 0x00, 0x00, 0x00, 0x89, 0x9F, 0x94, 0x00, 0x00, 0x00, 0x8B, 0x8F, 0x84, 0x00, 0x00, 0x00, 0x3B, 0xCB, 0x5E, 0x74, 0x1E, 0x39, 0x9F, 0x94, 0x00, 0x00, 0x00, 0x75, 0x16, 0x8B, 0x87, 0x90, 0x00, 0x00, 0x00, 0x3B, 0xC3, 0x74, 0x0C, 0x50, 0xE8, 0x0F, 0x8F, 0xFF, 0xFF, 0x89, 0x87, 0x94, 0x00, 0x00, 0x00, 0x8B, 0x87, 0x84, 0x00, 0x00, 0x00, 0x3B, 0xC3, 0x5B, 0x74, 0x09, 0x8B, 0x48, 0x2C, 0x89, 0x8F, 0x8C, 0x00, 0x00, 0x00, 0xC3];
static C_B9E930: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b9e930(r: &mut Pushad, a: *const u32) { bump(&C_B9E930); unsafe { i_b9e930(r, a) } }
thunk!(t_b9e930, e_b9e930, "ret");
const B_B32DD0: [u8; 220] = [0x8B, 0x4A, 0x04, 0x85, 0xC9, 0x53, 0x56, 0x7D, 0x07, 0xB9, 0x00, 0xD2, 0x49, 0x6B, 0xEB, 0x36, 0x8B, 0x1D, 0xAC, 0x43, 0xE8, 0x00, 0x3B, 0xCB, 0x7E, 0x12, 0x2B, 0xCB, 0x81, 0xF9, 0x00, 0xE9, 0xA4, 0x35, 0x7E, 0x22, 0x81, 0xC1, 0x00, 0x2E, 0xB6, 0x94, 0xEB, 0x1A, 0x8B, 0xF3, 0x2B, 0xF1, 0x81, 0xFE, 0x00, 0xE9, 0xA4, 0x35, 0x7E, 0x0A, 0x2B, 0xCB, 0x81, 0xC1, 0x00, 0xD2, 0x49, 0x6B, 0xEB, 0x04, 0xF7, 0xDE, 0x8B, 0xCE, 0x0F, 0xB7, 0x30, 0x89, 0x0C, 0x3E, 0x66, 0x83, 0x00, 0x04, 0x0F, 0xB7, 0x08, 0x0F, 0xB6, 0x5A, 0x10, 0x0F, 0xB7, 0xC9, 0x88, 0x1C, 0x39, 0x66, 0x83, 0x00, 0x01, 0x0F, 0xB7, 0x08, 0x0F, 0xB6, 0x5A, 0x0C, 0x0F, 0xB7, 0xC9, 0x88, 0x1C, 0x39, 0x66, 0x83, 0x00, 0x01, 0x8B, 0x4A, 0x08, 0x85, 0xC9, 0x0F, 0xB7, 0x18, 0x75, 0x10, 0x0F, 0xB7, 0xD3, 0x5E, 0x66, 0xC7, 0x04, 0x3A, 0xFF, 0xFF, 0x66, 0x83, 0x00, 0x02, 0x5B, 0xC3, 0x8B, 0xF1, 0x81, 0xE6, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE6, 0x04, 0x8B, 0xB6, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xF6, 0x74, 0x05, 0x39, 0x4E, 0x44, 0x74, 0x07, 0xB9, 0xFF, 0xFF, 0x00, 0x00, 0xEB, 0x13, 0x8B, 0xB6, 0xB0, 0x00, 0x00, 0x00, 0x85, 0xF6, 0xB9, 0xFF, 0xFF, 0x00, 0x00, 0x74, 0x04, 0x0F, 0xB7, 0x4E, 0x02, 0x66, 0x81, 0xF9, 0xFF, 0xFF, 0x0F, 0xB7, 0xF1, 0x75, 0x04, 0x0F, 0xB7, 0x72, 0x08, 0x0F, 0xB7, 0xCB, 0x66, 0x89, 0x34, 0x39, 0x66, 0x83, 0x00, 0x02, 0x5E, 0x5B, 0xC3];
static C_B32DD0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b32dd0(r: &mut Pushad, a: *const u32) { bump(&C_B32DD0); unsafe { i_b32dd0(r, a) } }
thunk!(t_b32dd0, e_b32dd0, "ret");
const B_B8A6F0: [u8; 104] = [0x51, 0x6A, 0x01, 0xC6, 0x05, 0x7D, 0xA1, 0x52, 0x02, 0x00, 0xE8, 0x21, 0x01, 0xBF, 0xFF, 0xA1, 0x7C, 0x6B, 0xE9, 0x00, 0x83, 0xC4, 0x04, 0x83, 0xF8, 0xFF, 0x7E, 0x0F, 0x83, 0x3C, 0x85, 0x60, 0xE7, 0x44, 0x01, 0x02, 0x75, 0x05, 0xE8, 0x05, 0xF6, 0xBE, 0xFF, 0x8B, 0x0D, 0x70, 0x83, 0x52, 0x02, 0x85, 0xC9, 0x74, 0x27, 0x66, 0x83, 0xF9, 0x0C, 0x73, 0x21, 0x0F, 0xB7, 0xC1, 0x69, 0xC0, 0x7C, 0x05, 0x00, 0x00, 0x05, 0xB0, 0xF6, 0x19, 0x03, 0x39, 0x48, 0x4C, 0x75, 0x0E, 0x83, 0x3D, 0x6C, 0x83, 0x52, 0x02, 0x00, 0x75, 0x05, 0xE8, 0xD4, 0xF5, 0xBE, 0xFF, 0xE8, 0x6F, 0x70, 0xC0, 0xFF, 0xE8, 0x4A, 0x07, 0xC1, 0xFF, 0x59, 0xC3];
static C_B8A6F0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b8a6f0(r: &mut Pushad, a: *const u32) { bump(&C_B8A6F0); unsafe { i_b8a6f0(r, a) } }
thunk!(t_b8a6f0, e_b8a6f0, "ret");
const B_B99550: [u8; 199] = [0x51, 0x33, 0xC0, 0x53, 0x55, 0x8B, 0x2D, 0x34, 0xA2, 0x52, 0x02, 0x85, 0xED, 0x56, 0xBB, 0x01, 0x00, 0x00, 0x00, 0x57, 0xA3, 0x50, 0xF5, 0x2E, 0x02, 0xA3, 0x54, 0xF5, 0x2E, 0x02, 0xA3, 0x58, 0xF5, 0x2E, 0x02, 0xA3, 0x5C, 0xF5, 0x2E, 0x02, 0xA3, 0x60, 0xF5, 0x2E, 0x02, 0xA3, 0x64, 0xF5, 0x2E, 0x02, 0xA3, 0x68, 0xF5, 0x2E, 0x02, 0xA3, 0x6C, 0xF5, 0x2E, 0x02, 0x66, 0xA3, 0x70, 0xF5, 0x2E, 0x02, 0x88, 0x1D, 0x7E, 0xA1, 0x52, 0x02, 0x8B, 0xF5, 0x74, 0x33, 0x8D, 0x64, 0x24, 0x00, 0x38, 0x5E, 0x28, 0x74, 0x20, 0x8B, 0x46, 0x24, 0x83, 0xE8, 0x00, 0x74, 0x0C, 0x2B, 0xC3, 0x75, 0x14, 0x56, 0xE8, 0x09, 0x01, 0x00, 0x00, 0xEB, 0x06, 0x56, 0xE8, 0xA1, 0x04, 0x00, 0x00, 0x8B, 0x2D, 0x34, 0xA2, 0x52, 0x02, 0x8B, 0x36, 0x3B, 0xF5, 0x74, 0x04, 0x85, 0xF6, 0x75, 0xD1, 0x85, 0xED, 0x8B, 0xFD, 0x74, 0x0F, 0xE8, 0xD6, 0x07, 0x00, 0x00, 0x8B, 0x3F, 0x3B, 0xFD, 0x74, 0x04, 0x85, 0xFF, 0x75, 0xF1, 0x8B, 0xFD, 0x85, 0xFF, 0x74, 0x20, 0x8B, 0x07, 0x8B, 0xF0, 0x2B, 0xF5, 0xF7, 0xDE, 0x1B, 0xF6, 0x23, 0xF0, 0x38, 0x5F, 0x28, 0x75, 0x0B, 0xE8, 0x20, 0x00, 0x00, 0x00, 0x8B, 0x2D, 0x34, 0xA2, 0x52, 0x02, 0x8B, 0xFE, 0xEB, 0xDC, 0x5F, 0x5E, 0x5D, 0xC6, 0x05, 0x7E, 0xA1, 0x52, 0x02, 0x00, 0x5B, 0x59, 0xC3];
static C_B99550: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b99550(r: &mut Pushad, a: *const u32) { bump(&C_B99550); unsafe { i_b99550(r, a) } }
thunk!(t_b99550, e_b99550, "ret");
const B_B8CA90: [u8; 249] = [0x85, 0xC0, 0x53, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x56, 0x57, 0x0F, 0x84, 0xE2, 0x00, 0x00, 0x00, 0xBF, 0xE4, 0xC7, 0xE4, 0x00, 0xE8, 0x36, 0xF4, 0x06, 0x00, 0x85, 0xC0, 0x0F, 0x84, 0xD0, 0x00, 0x00, 0x00, 0xBF, 0x74, 0x9A, 0xE3, 0x00, 0xE8, 0x24, 0xF4, 0x06, 0x00, 0x8B, 0xD8, 0x85, 0xDB, 0x0F, 0x84, 0xBC, 0x00, 0x00, 0x00, 0x85, 0xDB, 0x0F, 0x84, 0x89, 0x00, 0x00, 0x00, 0x8B, 0x73, 0x08, 0x85, 0xF6, 0x0F, 0x84, 0x7E, 0x00, 0x00, 0x00, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x06, 0x68, 0x68, 0x6B, 0xDD, 0x00, 0x50, 0xE8, 0x43, 0xC5, 0x10, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x09, 0x8B, 0x76, 0x04, 0x85, 0xF6, 0x75, 0xE5, 0xEB, 0x5A, 0x8B, 0x76, 0x0C, 0x85, 0xF6, 0x74, 0x53, 0xBF, 0x34, 0xAD, 0xDD, 0x00, 0x8B, 0xC3, 0xE8, 0xD0, 0xF3, 0x06, 0x00, 0x85, 0xC0, 0x74, 0x43, 0x8B, 0x40, 0x0C, 0x85, 0xC0, 0x74, 0x3C, 0x8B, 0x8D, 0x58, 0x04, 0x00, 0x00, 0x56, 0x51, 0xE8, 0x78, 0xB3, 0x00, 0x00, 0x8B, 0xF0, 0x83, 0xC4, 0x08, 0x85, 0xF6, 0x74, 0x26, 0xA1, 0x6C, 0xDF, 0xEB, 0x00, 0x8B, 0x08, 0x8B, 0x16, 0x8B, 0x52, 0x18, 0x51, 0x8B, 0xCE, 0xFF, 0xD2, 0x3C, 0x01, 0x8B, 0xCE, 0x75, 0x08, 0x53, 0xE8, 0xB2, 0xC3, 0x00, 0x00, 0xEB, 0x07, 0x8B, 0x06, 0x8B, 0x50, 0x08, 0xFF, 0xD2, 0x85, 0xDB, 0x8B, 0xF3, 0x74, 0x25, 0x8D, 0x49, 0x00, 0x8B, 0x76, 0x04, 0x85, 0xF6, 0x74, 0x1B, 0x8B, 0x06, 0x68, 0x74, 0x9A, 0xE3, 0x00, 0x50, 0xE8, 0xBC, 0xC4, 0x10, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x75, 0xE5, 0x8B, 0xDE, 0xE9, 0x44, 0xFF, 0xFF, 0xFF, 0x5F, 0x5E, 0x5D, 0x5B, 0xC2, 0x04, 0x00];
static C_B8CA90: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b8ca90(r: &mut Pushad, a: *const u32) { bump(&C_B8CA90); unsafe { i_b8ca90(r, a) } }
thunk!(t_b8ca90, e_b8ca90, "ret 4");
const B_B8CB90: [u8; 201] = [0x85, 0xC0, 0x53, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x56, 0x57, 0x0F, 0x84, 0xB2, 0x00, 0x00, 0x00, 0xBF, 0xF0, 0xC7, 0xE4, 0x00, 0xE8, 0x36, 0xF3, 0x06, 0x00, 0x85, 0xC0, 0x0F, 0x84, 0xA0, 0x00, 0x00, 0x00, 0xBF, 0x74, 0x9A, 0xE3, 0x00, 0xE8, 0x24, 0xF3, 0x06, 0x00, 0x8B, 0xD8, 0x85, 0xDB, 0x0F, 0x84, 0x8C, 0x00, 0x00, 0x00, 0x85, 0xDB, 0x74, 0x5E, 0x8B, 0x73, 0x08, 0x85, 0xF6, 0x74, 0x57, 0x8B, 0x06, 0x68, 0x68, 0x6B, 0xDD, 0x00, 0x50, 0xE8, 0x52, 0xC4, 0x10, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x09, 0x8B, 0x76, 0x04, 0x85, 0xF6, 0x75, 0xE5, 0xEB, 0x3A, 0x8B, 0x76, 0x0C, 0x85, 0xF6, 0x74, 0x33, 0xBF, 0x34, 0xAD, 0xDD, 0x00, 0x8B, 0xC3, 0xE8, 0xDF, 0xF2, 0x06, 0x00, 0x85, 0xC0, 0x74, 0x23, 0x8B, 0x40, 0x0C, 0x85, 0xC0, 0x74, 0x1C, 0x8B, 0x8D, 0x54, 0x04, 0x00, 0x00, 0x56, 0x51, 0xE8, 0x87, 0xB2, 0x00, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x08, 0x53, 0x8B, 0xC8, 0xE8, 0xD8, 0xC2, 0x00, 0x00, 0x85, 0xDB, 0x8B, 0xF3, 0x74, 0x24, 0x8B, 0xFF, 0x8B, 0x76, 0x04, 0x85, 0xF6, 0x74, 0x1B, 0x8B, 0x16, 0x68, 0x74, 0x9A, 0xE3, 0x00, 0x52, 0xE8, 0xEC, 0xC3, 0x10, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x75, 0xE5, 0x8B, 0xDE, 0xE9, 0x74, 0xFF, 0xFF, 0xFF, 0x5F, 0x5E, 0x5D, 0x5B, 0xC2, 0x04, 0x00];
static C_B8CB90: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b8cb90(r: &mut Pushad, a: *const u32) { bump(&C_B8CB90); unsafe { i_b8cb90(r, a) } }
thunk!(t_b8cb90, e_b8cb90, "ret 4");
const B_B99380: [u8; 182] = [0x53, 0x33, 0xDB, 0x3B, 0xF3, 0x75, 0x04, 0x33, 0xC0, 0x5B, 0xC3, 0x8B, 0x0D, 0x30, 0xA2, 0x52, 0x02, 0x3B, 0xCB, 0x0F, 0x84, 0x99, 0x00, 0x00, 0x00, 0x8B, 0x01, 0x3B, 0xC1, 0x75, 0x08, 0x89, 0x1D, 0x30, 0xA2, 0x52, 0x02, 0xEB, 0x14, 0x8B, 0x11, 0xA3, 0x30, 0xA2, 0x52, 0x02, 0x8B, 0x41, 0x04, 0x89, 0x10, 0x8B, 0x01, 0x8B, 0x51, 0x04, 0x89, 0x50, 0x04, 0x8B, 0xD1, 0x81, 0xEA, 0x00, 0xB1, 0x1B, 0x03, 0xB8, 0xF3, 0x1A, 0xCA, 0x6B, 0xF7, 0xEA, 0xC1, 0xFA, 0x05, 0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x0F, 0xB7, 0x15, 0x88, 0x6E, 0xE8, 0x00, 0xC1, 0xE2, 0x10, 0x0B, 0xC2, 0x89, 0x41, 0x20, 0x8B, 0x44, 0x24, 0x08, 0x89, 0x59, 0x04, 0x89, 0x19, 0x89, 0x41, 0x18, 0x89, 0x71, 0x1C, 0x8B, 0x41, 0x08, 0x3B, 0xC3, 0xBA, 0x01, 0x00, 0x00, 0x00, 0x74, 0x05, 0x83, 0xF8, 0x08, 0x75, 0x19, 0x3B, 0xFB, 0xC7, 0x41, 0x08, 0x08, 0x00, 0x00, 0x00, 0x74, 0x0B, 0x8B, 0x47, 0x18, 0x01, 0x57, 0x1C, 0x89, 0x41, 0x0C, 0xEB, 0x03, 0x89, 0x59, 0x0C, 0x66, 0x01, 0x15, 0x88, 0x6E, 0xE8, 0x00, 0x88, 0x59, 0x28, 0xC7, 0x41, 0x24, 0xFF, 0xFF, 0xFF, 0xFF, 0xE8, 0x9E, 0xFE, 0xFF, 0xFF, 0x8B, 0xC1, 0x5B, 0xC3];
static C_B99380: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b99380(r: &mut Pushad, a: *const u32) { bump(&C_B99380); unsafe { i_b99380(r, a) } }
thunk!(t_b99380, e_b99380, "ret");
const B_AE47A0: [u8; 62] = [0x56, 0x33, 0xF6, 0x8B, 0x04, 0xB5, 0xF0, 0x76, 0xE8, 0x00, 0x50, 0x57, 0xE8, 0x7F, 0x48, 0x1B, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x22, 0x8B, 0x0C, 0xB5, 0xD0, 0x76, 0xE8, 0x00, 0x51, 0x57, 0xE8, 0x6A, 0x48, 0x1B, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x0D, 0x83, 0xC6, 0x01, 0x83, 0xFE, 0x08, 0x72, 0xCE, 0x83, 0xC8, 0xFF, 0x5E, 0xC3, 0x8B, 0xC6, 0x5E, 0xC3];
static C_AE47A0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ae47a0(r: &mut Pushad, a: *const u32) { bump(&C_AE47A0); unsafe { i_ae47a0(r, a) } }
thunk!(t_ae47a0, e_ae47a0, "ret");
const B_AE75A0: [u8; 108] = [0x85, 0xFF, 0x56, 0x74, 0x26, 0x8B, 0x77, 0x08, 0x85, 0xF6, 0x74, 0x1F, 0x8D, 0x64, 0x24, 0x00, 0x8B, 0x06, 0x68, 0xAC, 0x71, 0xE4, 0x00, 0x50, 0xE8, 0x73, 0x1A, 0x1B, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x09, 0x8B, 0x76, 0x04, 0x85, 0xF6, 0x75, 0xE5, 0x33, 0xF6, 0x6A, 0x01, 0x56, 0x68, 0xD4, 0xDE, 0x12, 0x03, 0xE8, 0x36, 0x00, 0x00, 0x00, 0x83, 0xC4, 0x0C, 0x84, 0xC0, 0x75, 0x02, 0x5E, 0xC3, 0x57, 0xB9, 0xBC, 0x71, 0xE4, 0x00, 0xBE, 0x18, 0xDF, 0x12, 0x03, 0xE8, 0xFD, 0xD8, 0x08, 0x00, 0xD9, 0x05, 0x18, 0xDF, 0x12, 0x03, 0xDC, 0x0D, 0x98, 0xCA, 0xE5, 0x00, 0x83, 0xC4, 0x04, 0xB0, 0x01, 0x5E, 0xD9, 0x1D, 0x18, 0xDF, 0x12, 0x03, 0xC3];
static C_AE75A0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_ae75a0(r: &mut Pushad, a: *const u32) { bump(&C_AE75A0); unsafe { i_ae75a0(r, a) } }
thunk!(t_ae75a0, e_ae75a0, "ret");
const B_AEB470: [u8; 103] = [0x80, 0x7C, 0x24, 0x08, 0x00, 0x56, 0x57, 0x8D, 0xB0, 0xAC, 0x05, 0x00, 0x00, 0x74, 0x04, 0xD9, 0xE8, 0xEB, 0x0A, 0x8B, 0x44, 0x24, 0x0C, 0xD9, 0x80, 0xAC, 0x05, 0x00, 0x00, 0x85, 0xC9, 0xD9, 0x1E, 0x74, 0x3F, 0x8B, 0x79, 0x08, 0x85, 0xFF, 0x74, 0x38, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x0F, 0x68, 0xF0, 0x78, 0xE4, 0x00, 0x51, 0xE8, 0x83, 0xDB, 0x1A, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x0C, 0x8B, 0x7F, 0x04, 0x85, 0xFF, 0x75, 0xE5, 0x5F, 0xB0, 0x01, 0x5E, 0xC3, 0x85, 0xFF, 0x74, 0x0E, 0x57, 0xB9, 0xC8, 0x91, 0xE3, 0x00, 0xE8, 0x91, 0x9A, 0x08, 0x00, 0x83, 0xC4, 0x04, 0x5F, 0xB0, 0x01, 0x5E, 0xC3];
static C_AEB470: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_aeb470(r: &mut Pushad, a: *const u32) { bump(&C_AEB470); unsafe { i_aeb470(r, a) } }
thunk!(t_aeb470, e_aeb470, "ret");
const B_AEB3A0: [u8; 203] = [0x80, 0x7C, 0x24, 0x08, 0x00, 0x8B, 0x44, 0x24, 0x04, 0x53, 0x55, 0x56, 0x57, 0x8D, 0xB0, 0x8C, 0x05, 0x00, 0x00, 0x74, 0x1F, 0xD9, 0x05, 0xAC, 0xDE, 0x12, 0x03, 0x8D, 0xA8, 0x90, 0x05, 0x00, 0x00, 0xD9, 0x1E, 0xD9, 0x05, 0xB0, 0xDE, 0x12, 0x03, 0xD9, 0x5D, 0x00, 0xD9, 0x05, 0xB4, 0xDE, 0x12, 0x03, 0xEB, 0x1D, 0xD9, 0x81, 0x8C, 0x05, 0x00, 0x00, 0x8D, 0xA8, 0x90, 0x05, 0x00, 0x00, 0xD9, 0x1E, 0xD9, 0x81, 0x90, 0x05, 0x00, 0x00, 0xD9, 0x5D, 0x00, 0xD9, 0x81, 0x94, 0x05, 0x00, 0x00, 0x85, 0xD2, 0xD9, 0x98, 0x94, 0x05, 0x00, 0x00, 0x8D, 0x98, 0x94, 0x05, 0x00, 0x00, 0x74, 0x63, 0x8B, 0x7A, 0x08, 0x85, 0xFF, 0x74, 0x5C, 0x8B, 0x07, 0x68, 0x00, 0x90, 0xE3, 0x00, 0x50, 0xE8, 0x1B, 0xDC, 0x1A, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x0E, 0x8B, 0x7F, 0x04, 0x85, 0xFF, 0x75, 0xE5, 0x5F, 0x5E, 0x5D, 0xB0, 0x01, 0x5B, 0xC3, 0x85, 0xFF, 0x74, 0x36, 0x57, 0xB9, 0xBC, 0x70, 0xE4, 0x00, 0xE8, 0x27, 0x9B, 0x08, 0x00, 0x57, 0xB9, 0xD0, 0x70, 0xE4, 0x00, 0x8B, 0xF5, 0xE8, 0x1A, 0x9B, 0x08, 0x00, 0x57, 0xB9, 0xE8, 0x70, 0xE4, 0x00, 0x8B, 0xF3, 0xE8, 0x0D, 0x9B, 0x08, 0x00, 0x83, 0xC4, 0x0C, 0x3C, 0x01, 0x75, 0x0A, 0xD9, 0x03, 0xDC, 0x0D, 0xA8, 0xC2, 0xE5, 0x00, 0xD9, 0x1B, 0x5F, 0x5E, 0x5D, 0xB0, 0x01, 0x5B, 0xC3];
static C_AEB3A0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_aeb3a0(r: &mut Pushad, a: *const u32) { bump(&C_AEB3A0); unsafe { i_aeb3a0(r, a) } }
thunk!(t_aeb3a0, e_aeb3a0, "ret");
const B_B079B0: [u8; 116] = [0x8B, 0x44, 0x24, 0x04, 0x85, 0xC0, 0x53, 0x8B, 0x5C, 0x24, 0x10, 0x55, 0x8B, 0x6C, 0x24, 0x18, 0x56, 0x8B, 0x74, 0x24, 0x14, 0x74, 0x59, 0x83, 0xF9, 0x08, 0x73, 0x54, 0x85, 0xFF, 0x74, 0x02, 0x89, 0x07, 0x85, 0xD2, 0x74, 0x0F, 0x69, 0xC9, 0xA8, 0x00, 0x00, 0x00, 0x8D, 0x84, 0x01, 0x4C, 0x03, 0x00, 0x00, 0x89, 0x02, 0x85, 0xF6, 0x74, 0x07, 0x8B, 0x0A, 0x83, 0xC1, 0x48, 0x89, 0x0E, 0x85, 0xDB, 0x74, 0x09, 0x8B, 0x02, 0x05, 0x84, 0x00, 0x00, 0x00, 0x89, 0x03, 0x85, 0xED, 0x74, 0x0C, 0x8B, 0x0F, 0x8B, 0x09, 0xE8, 0xE6, 0xAE, 0xFD, 0xFF, 0x89, 0x45, 0x00, 0x8B, 0x74, 0x24, 0x20, 0x85, 0xF6, 0x74, 0x0B, 0x8B, 0x12, 0x8B, 0x02, 0xE8, 0x42, 0x93, 0xE5, 0xFF, 0x89, 0x06, 0x5E, 0x5D, 0x5B, 0xC3];
static C_B079B0: AtomicU32 = AtomicU32::new(0);
extern "C" fn e_b079b0(r: &mut Pushad, a: *const u32) { bump(&C_B079B0); unsafe { i_b079b0(r, a) } }
thunk!(t_b079b0, e_b079b0, "ret");
struct Port { name: &'static str, addr: usize, body: &'static [u8], thunk: extern "C" fn(), cnt: &'static AtomicU32 }
static PORTS: &[Port] = &[
    Port { name: "city_instance_type_is_7_or_8_eax", addr: 0x004b83d0, body: &B_4B83D0, thunk: t_4b83d0, cnt: &C_4B83D0 },
    Port { name: "sky_entry_by_index", addr: 0x004c74e0, body: &B_4C74E0, thunk: t_4c74e0, cnt: &C_4C74E0 },
    Port { name: "chunk_pool_index", addr: 0x004aa9f0, body: &B_4AA9F0, thunk: t_4aa9f0, cnt: &C_4AA9F0 },
    Port { name: "spawn_group_kind_find_by_name_edi", addr: 0x004a6430, body: &B_4A6430, thunk: t_4a6430, cnt: &C_4A6430 },
    Port { name: "spawn_info_row_find_by_name_stack", addr: 0x004a6e80, body: &B_4A6E80, thunk: t_4a6e80, cnt: &C_4A6E80 },
    Port { name: "fraud_xtbl_row_find_index_by_name_stack", addr: 0x004b0e00, body: &B_4B0E00, thunk: t_4b0e00, cnt: &C_4B0E00 },
    Port { name: "neighborhood_find_by_name", addr: 0x004b0e50, body: &B_4B0E50, thunk: t_4b0e50, cnt: &C_4B0E50 },
    Port { name: "world_table_2526c58_find_by_name_ecx_stack", addr: 0x004a4770, body: &B_4A4770, thunk: t_4a4770, cnt: &C_4A4770 },
    Port { name: "vint_input_state_init", addr: 0x00b99160, body: &B_B99160, thunk: t_b99160, cnt: &C_B99160 },
    Port { name: "vint_sound_table_init", addr: 0x00ba02f0, body: &B_BA02F0, thunk: t_ba02f0, cnt: &C_BA02F0 },
    Port { name: "vint_datagroup_subscribe_by_hash", addr: 0x00b946e0, body: &B_B946E0, thunk: t_b946e0, cnt: &C_B946E0 },
    Port { name: "vint_datagroup_subscribe", addr: 0x00b93dd0, body: &B_B93DD0, thunk: t_b93dd0, cnt: &C_B93DD0 },
    Port { name: "vint_lua_init", addr: 0x00b914f0, body: &B_B914F0, thunk: t_b914f0, cnt: &C_B914F0 },
    Port { name: "xtbl_read_child_feedback_event_index_ecx", addr: 0x00b6d670, body: &B_B6D670, thunk: t_b6d670, cnt: &C_B6D670 },
    Port { name: "vint_datagroup_deliver", addr: 0x00b945e0, body: &B_B945E0, thunk: t_b945e0, cnt: &C_B945E0 },
    Port { name: "level_is_sr2_city_and_not_loading", addr: 0x00698ff0, body: &B_698FF0, thunk: t_698ff0, cnt: &C_698FF0 },
    Port { name: "vehicle_record_field_c_by_word_index_stack", addr: 0x0084f2b0, body: &B_84F2B0, thunk: t_84f2b0, cnt: &C_84F2B0 },
    Port { name: "door_apply_locked_state_by_flag8_edi", addr: 0x0091a040, body: &B_91A040, thunk: t_91a040, cnt: &C_91A040 },
    Port { name: "door_effect_stop_esi", addr: 0x0091a070, body: &B_91A070, thunk: t_91a070, cnt: &C_91A070 },
    Port { name: "mover_effect_stop_esi", addr: 0x0091a800, body: &B_91A800, thunk: t_91a800, cnt: &C_91A800 },
    Port { name: "list_2143fa0_pop_head_eax", addr: 0x0091ba90, body: &B_91BA90, thunk: t_91ba90, cnt: &C_91BA90 },
    Port { name: "list_2143fa0_pop_set_owner_esi", addr: 0x0091bb20, body: &B_91BB20, thunk: t_91bb20, cnt: &C_91BB20 },
    Port { name: "item_effect_stop_if_host_eax", addr: 0x00933a00, body: &B_933A00, thunk: t_933a00, cnt: &C_933A00 },
    Port { name: "spawn_group_list_all_field28_set_ecx", addr: 0x00941370, body: &B_941370, thunk: t_941370, cnt: &C_941370 },
    Port { name: "parking_spot_list_2c0f894_find_first_vf0_edi", addr: 0x0094a670, body: &B_94A670, thunk: t_94a670, cnt: &C_94A670 },
    Port { name: "world_list_215e07c_call_vf5_all", addr: 0x0094be80, body: &B_94BE80, thunk: t_94be80, cnt: &C_94BE80 },
    Port { name: "damage_counter_subtract_clamp_eax_edx", addr: 0x00a9d510, body: &B_A9D510, thunk: t_a9d510, cnt: &C_A9D510 },
    Port { name: "vehicle_call_afdbf0_for_non_air_classes", addr: 0x00aa6150, body: &B_AA6150, thunk: t_aa6150, cnt: &C_AA6150 },
    Port { name: "vehicle_driver_get", addr: 0x00aa7420, body: &B_AA7420, thunk: t_aa7420, cnt: &C_AA7420 },
    Port { name: "vehicle_speed_scaled_int_by_handle_eax", addr: 0x00aa68b0, body: &B_AA68B0, thunk: t_aa68b0, cnt: &C_AA68B0 },
    Port { name: "vehicle_seat_index_of_occupant_stack", addr: 0x00aa76f0, body: &B_AA76F0, thunk: t_aa76f0, cnt: &C_AA76F0 },
    Port { name: "vehicle_seat_door_open_flags_edx_esi_edi", addr: 0x00aa80c0, body: &B_AA80C0, thunk: t_aa80c0, cnt: &C_AA80C0 },
    Port { name: "vehicle_phys_53c_by_handle_ecx", addr: 0x00ab1740, body: &B_AB1740, thunk: t_ab1740, cnt: &C_AB1740 },
    Port { name: "vehicle_info_field_2c0_is_8_eax", addr: 0x00ab50c0, body: &B_AB50C0, thunk: t_ab50c0, cnt: &C_AB50C0 },
    Port { name: "vehicle_is_heli_fighter", addr: 0x00ab5220, body: &B_AB5220, thunk: t_ab5220, cnt: &C_AB5220 },
    Port { name: "vehicle_info_index_class_is_3_eax", addr: 0x00ab5280, body: &B_AB5280, thunk: t_ab5280, cnt: &C_AB5280 },
    Port { name: "vehicle_class_2_or_3_no_contact_by_handle_ecx", addr: 0x00ab5390, body: &B_AB5390, thunk: t_ab5390, cnt: &C_AB5390 },
    Port { name: "vehicle_flag_8f48_bit1_clear_esi", addr: 0x00ab6d40, body: &B_AB6D40, thunk: t_ab6d40, cnt: &C_AB6D40 },
    Port { name: "vehicle_flag_8f48_bit1_eax", addr: 0x00ab6e00, body: &B_AB6E00, thunk: t_ab6e00, cnt: &C_AB6E00 },
    Port { name: "vehicle_handle_class_float_ecx", addr: 0x00aa64e0, body: &B_AA64E0, thunk: t_aa64e0, cnt: &C_AA64E0 },
    Port { name: "vehicle_class_1_field_53c_4f8_negative_eax", addr: 0x00add870, body: &B_ADD870, thunk: t_add870, cnt: &C_ADD870 },
    Port { name: "vehicle_class_data_flag_bit1_set_bit0_clear_ecx", addr: 0x00b03f80, body: &B_B03F80, thunk: t_b03f80, cnt: &C_B03F80 },
    Port { name: "vehicle_interactions_find_slot_by_value_ecx_edx", addr: 0x00b168f0, body: &B_B168F0, thunk: t_b168f0, cnt: &C_B168F0 },
    Port { name: "weapon_class_index_from_name", addr: 0x00b71730, body: &B_B71730, thunk: t_b71730, cnt: &C_B71730 },
    Port { name: "weapon_name_table_find_stdcall", addr: 0x00b698b0, body: &B_B698B0, thunk: t_b698b0, cnt: &C_B698B0 },
    Port { name: "vint_document_unlink", addr: 0x00b8abd0, body: &B_B8ABD0, thunk: t_b8abd0, cnt: &C_B8ABD0 },
    Port { name: "vint_render_documents_unsorted", addr: 0x00b8b7b0, body: &B_B8B7B0, thunk: t_b8b7b0, cnt: &C_B8B7B0 },
    Port { name: "tod_objects_unregister_all_gameplay_exit", addr: 0x00b80020, body: &B_B80020, thunk: t_b80020, cnt: &C_B80020 },
    Port { name: "vehicle_dirt_update", addr: 0x00ac5fb0, body: &B_AC5FB0, thunk: t_ac5fb0, cnt: &C_AC5FB0 },
    Port { name: "vehicle_info_extents_get_eax_ecx", addr: 0x00ae3e80, body: &B_AE3E80, thunk: t_ae3e80, cnt: &C_AE3E80 },
    Port { name: "vehicle_interaction_rider_value_by_kind_eax", addr: 0x00b07df0, body: &B_B07DF0, thunk: t_b07df0, cnt: &C_B07DF0 },
    Port { name: "vehicle_class_name_parse_stricmp", addr: 0x00613f50, body: &B_613F50, thunk: t_613f50, cnt: &C_613F50 },
    Port { name: "vint_document_close_current_2527e88", addr: 0x0073b790, body: &B_73B790, thunk: t_73b790, cnt: &C_73B790 },
    Port { name: "vehicle_deferred_calls_flush", addr: 0x004c2d30, body: &B_4C2D30, thunk: t_4c2d30, cnt: &C_4C2D30 },
    Port { name: "districts_ownership_refresh", addr: 0x004b11f0, body: &B_4B11F0, thunk: t_4b11f0, cnt: &C_4B11F0 },
    Port { name: "chunk_pool_pick", addr: 0x004aa930, body: &B_4AA930, thunk: t_4aa930, cnt: &C_4AA930 },
    Port { name: "nav_chunk_list_add_stack", addr: 0x00a17600, body: &B_A17600, thunk: t_a17600, cnt: &C_A17600 },
    Port { name: "game_init_table_2e400d8_links", addr: 0x00a18340, body: &B_A18340, thunk: t_a18340, cnt: &C_A18340 },
    Port { name: "spawn_list_215e090_process_all", addr: 0x0094eab0, body: &B_94EAB0, thunk: t_94eab0, cnt: &C_94EAB0 },
    Port { name: "general_mover_create_eax_stack", addr: 0x009f9e50, body: &B_9F9E50, thunk: t_9f9e50, cnt: &C_9F9E50 },
    Port { name: "human_weapon_max_reserve_eax_ecx_stack", addr: 0x009c3f90, body: &B_9C3F90, thunk: t_9c3f90, cnt: &C_9C3F90 },
    Port { name: "weapon_reserve_ammo", addr: 0x009c3ea0, body: &B_9C3EA0, thunk: t_9c3ea0, cnt: &C_9C3EA0 },
    Port { name: "weapon_add_reserve_ammo", addr: 0x009c3d40, body: &B_9C3D40, thunk: t_9c3d40, cnt: &C_9C3D40 },
    Port { name: "vint_document_object_find", addr: 0x00b97910, body: &B_B97910, thunk: t_b97910, cnt: &C_B97910 },
    Port { name: "vint_object_find_by_hash", addr: 0x00b97970, body: &B_B97970, thunk: t_b97970, cnt: &C_B97970 },
    Port { name: "vint_dataitems_notify_all", addr: 0x00b95290, body: &B_B95290, thunk: t_b95290, cnt: &C_B95290 },
    Port { name: "vint_property_set_hash_names", addr: 0x00b982e0, body: &B_B982E0, thunk: t_b982e0, cnt: &C_B982E0 },
    Port { name: "vint_object_find_property", addr: 0x00b978a0, body: &B_B978A0, thunk: t_b978a0, cnt: &C_B978A0 },
    Port { name: "vint_object_set_property_by_name", addr: 0x00b97810, body: &B_B97810, thunk: t_b97810, cnt: &C_B97810 },
    Port { name: "vint_decode_wide_string", addr: 0x00b92670, body: &B_B92670, thunk: t_b92670, cnt: &C_B92670 },
    Port { name: "vint_document_alloc", addr: 0x00b8ad80, body: &B_B8AD80, thunk: t_b8ad80, cnt: &C_B8AD80 },
    Port { name: "world_grid_entries_pack_edx", addr: 0x00a7c910, body: &B_A7C910, thunk: t_a7c910, cnt: &C_A7C910 },
    Port { name: "tree_instance_node_alloc_vtable_e448a4", addr: 0x00a8fa90, body: &B_A8FA90, thunk: t_a8fa90, cnt: &C_A8FA90 },
    Port { name: "vint_element_register_type", addr: 0x00b959a0, body: &B_B959A0, thunk: t_b959a0, cnt: &C_B959A0 },
    Port { name: "vint_element_group_register_type", addr: 0x00b9c450, body: &B_B9C450, thunk: t_b9c450, cnt: &C_B9C450 },
    Port { name: "vint_tween_resolve_target", addr: 0x00b9e930, body: &B_B9E930, thunk: t_b9e930, cnt: &C_B9E930 },
    Port { name: "vehicle_ai_migration_write_order_fields", addr: 0x00b32dd0, body: &B_B32DD0, thunk: t_b32dd0, cnt: &C_B32DD0 },
    Port { name: "vint_aspect_change_reload", addr: 0x00b8a6f0, body: &B_B8A6F0, thunk: t_b8a6f0, cnt: &C_B8A6F0 },
    Port { name: "vint_input_do_frame", addr: 0x00b99550, body: &B_B99550, thunk: t_b99550, cnt: &C_B99550 },
    Port { name: "vint_document_parse_elements_section_v2", addr: 0x00b8ca90, body: &B_B8CA90, thunk: t_b8ca90, cnt: &C_B8CA90 },
    Port { name: "vint_document_parse_animations_section_v2", addr: 0x00b8cb90, body: &B_B8CB90, thunk: t_b8cb90, cnt: &C_B8CB90 },
    Port { name: "vint_input_subscribe", addr: 0x00b99380, body: &B_B99380, thunk: t_b99380, cnt: &C_B99380 },
    Port { name: "vehicle_camera_seat_index_by_name_edi", addr: 0x00ae47a0, body: &B_AE47A0, thunk: t_ae47a0, cnt: &C_AE47A0 },
    Port { name: "xtbl_vehicle_engine_params_find_and_parse_edi", addr: 0x00ae75a0, body: &B_AE75A0, thunk: t_ae75a0, cnt: &C_AE75A0 },
    Port { name: "vehicle_info_parse_water_physics", addr: 0x00aeb470, body: &B_AEB470, thunk: t_aeb470, cnt: &C_AEB470 },
    Port { name: "vehicle_info_parse_spin_damping", addr: 0x00aeb3a0, body: &B_AEB3A0, thunk: t_aeb3a0, cnt: &C_AEB3A0 },
    Port { name: "vehicle_seat_record_ptrs_get_eax_ecx", addr: 0x00b079b0, body: &B_B079B0, thunk: t_b079b0, cnt: &C_B079B0 },
];
pub fn install() {
    let mut ok = 0;
    for p in PORTS.iter() {
        if replace_pinned(p.name, p.addr, p.body, p.thunk as usize) {
            ok += 1;
        }
    }
    log(&format!("port_t7: replaced {ok}/{} with Rust", PORTS.len()));
}

pub fn summary() -> String {
    let parts: Vec<String> = PORTS
        .iter()
        .filter_map(|p| {
            let n = p.cnt.load(Ordering::Relaxed);
            (n > 0).then(|| format!("{} {n}", p.name))
        })
        .collect();
    if parts.is_empty() {
        return String::new();
    }
    format!("port_t7: {}", parts.join(", "))
}
