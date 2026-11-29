//! Round 10, list p4: small functions (script bindings, objective / fuzz-crime / activity class methods).
//!
//! Every address is pinned to its whole original body by `replace_pinned`. Each thunk saves XMM0-7
//! and `pushad`s; the Rust body edits the saved registers (`Pushad`), `popad` restores them. Callees
//! stay original and are called by address with the exact registers (EBX / EBP included) through
//! `St::call`. The judge (crates/sr2-judge) is the acceptance test; no per-function shadow checks.

#![allow(unused_imports)]
#![allow(dead_code)]

use std::sync::atomic::{AtomicU32, Ordering};

use crate::portlib::*;
use crate::{detour, log};

const CAP: u32 = 1 << 24;

#[inline(always)]
fn count_at(c: &AtomicU32) {
    if c.load(Ordering::Relaxed) < CAP {
        c.fetch_add(1, Ordering::Relaxed);
    }
}

/// The general registers as a straight-line asm function would hold them.
#[derive(Clone, Copy)]
pub(crate) struct St {
    pub eax: u32,
    pub ecx: u32,
    pub edx: u32,
    pub ebx: u32,
    pub esi: u32,
    pub edi: u32,
    pub ebp: u32,
}

impl St {
    #[inline(always)]
    fn of(r: &Pushad) -> St {
        St { eax: r.eax, ecx: r.ecx, edx: r.edx, ebx: r.ebx, esi: r.esi, edi: r.edi, ebp: r.ebp }
    }

    /// Write back EAX / ECX / EDX / EBP (EBX / ESI / EDI are saved and restored by most bodies;
    /// use `put_all` when the original leaves them as the callee did).
    #[inline(always)]
    fn put(&self, r: &mut Pushad) {
        r.eax = self.eax;
        r.ecx = self.ecx;
        r.edx = self.edx;
        r.ebp = self.ebp;
    }

    #[inline(always)]
    fn put_all(&self, r: &mut Pushad) {
        r.eax = self.eax;
        r.ecx = self.ecx;
        r.edx = self.edx;
        r.ebx = self.ebx;
        r.esi = self.esi;
        r.edi = self.edi;
        r.ebp = self.ebp;
    }

    /// Call a game function by address with exactly these registers; returns its EAX and leaves
    /// in `self` what the callee left.
    #[inline(always)]
    unsafe fn call(&mut self, f: usize, args: &[u32]) -> u32 {
        unsafe { call_regs_st(f, self, args) };
        self.eax
    }
}

#[inline(never)]
unsafe fn call_regs_st(f: usize, st: &mut St, args: &[u32]) {
    let mut a8 = [0u32; 16];
    a8[..args.len()].copy_from_slice(args);
    let block: [u32; 3] = [f as u32, a8.as_ptr() as u32, st as *mut St as u32];
    unsafe {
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

/// The `pushad` block, lowest address first.
#[repr(C)]
#[derive(Clone, Copy)]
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

struct Port {
    name: &'static str,
    addr: usize,
    body: &'static [u8],
    thunk: extern "C" fn(),
    cnt: &'static AtomicU32,
}

// --- helpers ---------------------------------------------------------------------------------------

/// The caller's first eight stack slots, for a tail jump (the callee sees the caller's arguments).
#[inline(always)]
unsafe fn fwd(a: *const u32) -> [u32; 8] {
    unsafe { [rd(a as usize), rd(a as usize + 4), rd(a as usize + 8), rd(a as usize + 12), rd(a as usize + 16), rd(a as usize + 20), rd(a as usize + 24), rd(a as usize + 28)] }
}

/// The stack as a callee sees it: `top` (arguments, then bytes the body pushed, most recent first),
/// then the return address of the original, then the caller's own arguments.
#[inline(always)]
unsafe fn im(r: &Pushad, a: *const u32, top: &[u32]) -> [u32; 16] {
    unsafe {
        let mut o = [0u32; 16];
        let mut n = 0;
        for &v in top.iter().take(16) {
            o[n] = v;
            n += 1;
        }
        if n < 16 {
            o[n] = rd(r.esp as usize);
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
unsafe fn arg(a: *const u32, i: usize) -> u32 {
    unsafe { rd(a as usize + 4 * i) }
}


/// What a dword load and store make of a 32-bit pattern: a signalling NaN comes out quiet.
#[inline(always)]
fn x87_quiet(v: u32) -> u32 {
    if v & 0x7F80_0000 == 0x7F80_0000 && v & 0x007F_FFFF != 0 { v | 0x0040_0000 } else { v }
}

#[repr(C)]
struct AllBlk {
    f: u32,
    r: St,
    args: u32,
    nargs: u32,
    esp: u32,
    st0: [u32; 2],
    want_st0: u32,
}

impl St {
    /// Like call, for a callee that returns on the x87 stack: ST0 is popped as an f64.
    #[inline(always)]
    unsafe fn call_st0(&mut self, f: usize, args: &[u32]) -> f64 {
        unsafe { call_all(f, self, args, true) }
    }

    /// Like call, leaving the callee's ST0 on the x87 stack for the next call to consume.
    #[inline(always)]
    unsafe fn call_keep(&mut self, f: usize, args: &[u32]) -> u32 {
        unsafe { call_all(f, self, args, false) };
        self.eax
    }
}

unsafe fn call_all(f: usize, r: &mut St, args: &[u32], want_st0: bool) -> f64 {
    let mut b = AllBlk { f: f as u32, r: *r, args: args.as_ptr() as u32, nargs: args.len() as u32, esp: 0, st0: [0; 2], want_st0: want_st0 as u32 };
    unsafe {
        std::arch::asm!(
            "push ebp", "push ebx", "push esi", "push edi",
            "push dword ptr fs:[0x14]",
            "mov fs:[0x14], eax",
            "mov [eax + 40], esp",
            "mov ecx, [eax + 36]",
            "mov esi, [eax + 32]",
            "2:",
            "test ecx, ecx",
            "jz 3f",
            "push dword ptr [esi + ecx*4 - 4]",
            "dec ecx",
            "jmp 2b",
            "3:",
            "call 4f",
            "push eax",
            "mov eax, fs:[0x14]",
            "pop dword ptr [eax + 4]",
            "mov [eax + 8], ecx", "mov [eax + 12], edx", "mov [eax + 16], ebx",
            "mov [eax + 20], esi", "mov [eax + 24], edi", "mov [eax + 28], ebp",
            "cmp dword ptr [eax + 52], 0",
            "je 5f",
            "fstp qword ptr [eax + 44]",
            "5:",
            "mov esp, [eax + 40]",
            "pop dword ptr fs:[0x14]",
            "pop edi", "pop esi", "pop ebx", "pop ebp",
            "jmp 6f",
            "4:",
            "push dword ptr [eax]",
            "mov ecx, [eax + 8]", "mov edx, [eax + 12]", "mov ebx, [eax + 16]",
            "mov esi, [eax + 20]", "mov edi, [eax + 24]", "mov ebp, [eax + 28]",
            "mov eax, [eax + 4]",
            "ret",
            "6:",
            inout("eax") &mut b as *mut AllBlk => _,
            lateout("ecx") _,
            lateout("edx") _,
            clobber_abi("C"),
        );
    }
    *r = b.r;
    f64::from_bits(b.st0[0] as u64 | (b.st0[1] as u64) << 32)
}

/// A callee's stack: its own arguments, then what the original had pushed below them (a virtual
/// callee's argument count is unknown to the judge, which compares the first slots).
#[inline(always)]
fn sl(args: &[u32], tail: &[u32]) -> [u32; 16] {
    let mut o = [0u32; 16];
    let mut n = 0;
    for &v in args.iter().chain(tail.iter()) {
        if n < 16 {
            o[n] = v;
            n += 1;
        }
    }
    o
}


// --- tiny field accessors / resets -------------------------------------------------------------------

unsafe fn e_574e70(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let w = *((r.ecx as usize + 0x18) as *const u16) as u32;
        r.eax = (r.eax & 0xFFFF_0000) | w;
    }
}

unsafe fn e_574ea0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let v = arg(a, 0);
        r.eax = if (v as i32) >= (rd(r.ecx as usize + 8) as i32) && rb(r.ecx as usize + 0x1A) == 0 { 1 } else { 0 };
    }
}

unsafe fn e_574ec0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        s.eax = 0x00EC_30F8;
        s.esi = this;
        let v = s.call_st0(0x00BD_CE30, &[]) as f32;
        let cmp = rf(this as usize + 0x0C);
        // fcompp ST0 = [esi+0xc] against ST1 = v; "ja" (C0 = C3 = 0, ordered)
        let res = if (cmp as f64) > (v as f64) { 1 } else { 0 };
        let esi0 = r.esi;
        s.put_all(r);
        r.eax = res;
        r.esi = esi0;
        // the saved ECX slot was overwritten by `fstp dword [esp + 4]`
        r.ecx = v.to_bits();
    }
}

unsafe fn e_574fc0(r: &mut Pushad, _a: *const u32) {
    unsafe { wb(r.ecx as usize + 0x1A, 0) }
}

unsafe fn e_578060(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx as usize;
        r.eax &= 0xFFFF_FF00;
        wb(t + 0x1A, 1);
        wb(t + 0x1C, 0);
        wb(t + 0x1B, 0);
    }
}

/// The objective `reset` shape: +0x1A = 1, +0x1C / +0x1B / +4 = 0, then the listed bytes = 0
/// (`xor al, al` first, so only the low byte of EAX changes).
unsafe fn obj_reset(r: &mut Pushad, extra: &[usize]) {
    unsafe {
        let t = r.ecx as usize;
        r.eax &= 0xFFFF_FF00;
        wb(t + 0x1A, 1);
        wb(t + 0x1C, 0);
        wb(t + 0x1B, 0);
        wb(t + 4, 0);
        for &o in extra {
            wb(t + o, 0);
        }
    }
}

unsafe fn e_574fe0(r: &mut Pushad, _a: *const u32) {
    unsafe { obj_reset(r, &[0xE8, 0xA8]) }
}
unsafe fn e_575020(r: &mut Pushad, _a: *const u32) {
    unsafe { obj_reset(r, &[0xFC]) }
}
unsafe fn e_575040(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx as usize;
        r.eax = 0;
        wb(t + 0x1A, 1);
        wb(t + 0x1C, 0);
        wb(t + 0x1B, 0);
        wb(t + 4, 0);
        wb(t + 0x5E, 0);
        wb(t + 0x5C, 0);
        wd(t + 0x60, 0);
    }
}
unsafe fn e_575060(r: &mut Pushad, _a: *const u32) {
    unsafe { obj_reset(r, &[0x98]) }
}
unsafe fn e_5750b0(r: &mut Pushad, _a: *const u32) {
    unsafe { obj_reset(r, &[0xEC]) }
}
unsafe fn e_5750f0(r: &mut Pushad, _a: *const u32) {
    unsafe { obj_reset(r, &[0x100]) }
}
unsafe fn e_575130(r: &mut Pushad, _a: *const u32) {
    unsafe { obj_reset(r, &[0x109]) }
}
unsafe fn e_575170(r: &mut Pushad, _a: *const u32) {
    unsafe { obj_reset(r, &[0x175]) }
}
unsafe fn e_5751b0(r: &mut Pushad, _a: *const u32) {
    unsafe { obj_reset(r, &[0x1F4]) }
}
unsafe fn e_5751f0(r: &mut Pushad, _a: *const u32) {
    unsafe { obj_reset(r, &[0x5F9]) }
}
unsafe fn e_575230(r: &mut Pushad, _a: *const u32) {
    unsafe { obj_reset(r, &[0x2B1]) }
}

unsafe fn e_567110(r: &mut Pushad, _a: *const u32) {
    unsafe { r.eax = rd(r.ecx as usize + 0x234) }
}

unsafe fn e_567730(r: &mut Pushad, _a: *const u32) {
    unsafe { r.eax = (r.eax & 0xFFFF_FF00) | rb(r.ecx as usize + 0x230) as u32 }
}

unsafe fn e_56c4b0(r: &mut Pushad, _a: *const u32) {
    unsafe { r.eax = rd(r.ecx as usize + 8) }
}

unsafe fn e_5bc260(r: &mut Pushad, _a: *const u32) {
    unsafe { r.eax = rd(r.ecx as usize + 0x9C) }
}

unsafe fn e_5bc270(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let o = rd(r.ecx as usize + 0x20);
        let v = rd(o as usize + 0x80) >> 3;
        r.eax = !v & 1;
    }
}

unsafe fn e_5bc290(r: &mut Pushad, _a: *const u32) {
    unsafe { r.eax = rd(r.ecx as usize + 0x20).wrapping_add(0xD4) }
}

unsafe fn e_5b3eb0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        s.call(0x005B_35B0, &fwd(a));
        s.put_all(r);
    }
}

unsafe fn e_5cff70(r: &mut Pushad, a: *const u32) {
    unsafe {
        wb(0x0252_9623, 0);
        let mut s = St::of(r);
        s.call(0x005C_5680, &fwd(a));
        s.put_all(r);
    }
}

unsafe fn e_5d1ed0(r: &mut Pushad, a: *const u32) {
    unsafe {
        wb(0x0252_9623, 0);
        let mut s = St::of(r);
        s.call(0x005C_5680, &fwd(a));
        s.put_all(r);
    }
}

unsafe fn e_5bcad0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let o = rd(r.ecx as usize + 0x48);
        if o == 0 {
            return;
        }
        let vt = rd(o as usize);
        let f = rd(vt as usize + 0x14);
        let mut s = St::of(r);
        s.ecx = o;
        s.eax = f;
        s.call(f as usize, &fwd(a));
        s.put_all(r);
    }
}

// --- batch 2 ---------------------------------------------------------------------------------------------

unsafe fn e_4a4a10(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx as usize;
        let o = arg(a, 0);
        r.eax = o;
        let edx = rd(this + 8);
        r.edx = edx;
        if edx != rd(o as usize + 8) {
            r.eax = 0;
            return;
        }
        let ecx = rd(this + 0x0C);
        r.ecx = ecx;
        r.eax = if ecx == rd(o as usize + 0x0C) { 1 } else { 0 };
    }
}

unsafe fn e_4bcfe0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let o = rd(r.ecx as usize + 0xBC);
        r.eax = rd(o as usize + 4);
    }
}

/// scalar deleting destructor shape: vtable, +0x3C = 0, base destructor, CRT delete on bit 0.
unsafe fn e_5223a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let flag = arg(a, 0);
        let esi0 = r.esi;
        wd(this as usize, 0x00DE_1B94);
        wd(this as usize + 0x3C, 0);
        let mut s = St::of(r);
        s.esi = this;
        s.call(0x00C0_0C40, &[]);
        if flag & 1 != 0 {
            let f = rb(0x0252_7BF7);
            s.eax = (s.eax & !0xFF) | f as u32;
            if f != 1 {
                let imp = rd(0x00DB_80CC);
                s.call(imp as usize, &[0x0347_ADE4]);
                s.eax = this;
                s.call(0x00CD_E870, &[]);
                let imp = rd(0x00DB_80D0);
                s.call(imp as usize, &[0x0347_ADE4]);
            }
        }
        s.eax = this;
        s.put_all(r);
        r.esi = esi0;
    }
}

unsafe fn e_522400(r: &mut Pushad, _a: *const u32) {
    r.eax &= 0xFFFF_FF00;
}

unsafe fn e_532370(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx as usize;
        let g = rd(0x00E9_88AC);
        wd(t + 8, x87_quiet(rd(0x00E8_725C)));
        wd(0x00E9_88AC, g.wrapping_add(1));
        wd(t + 4, g);
        wd(t + 0x0C, 0);
        r.eax = g.wrapping_add(1);
        r.edx = g;
    }
}

unsafe fn e_5323c0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx as usize;
        let g = rd(0x00E9_88AC);
        wd(t + 8, x87_quiet(rd(0x00E8_725C)));
        wd(t + 0x10, 0);
        wd(t + 4, g);
        for o in [0x14usize, 0x18, 0x1C, 0x20, 0x24, 0x28] {
            wd(t + o, 0);
        }
        wd(0x00E9_88AC, g.wrapping_add(1));
        wb(t + 0x2C, 1);
        wd(t + 0x0C, 2);
        r.eax = g.wrapping_add(1);
        r.edx = g;
    }
}

unsafe fn e_532560(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx as usize;
        let g = rd(0x00E9_88AC);
        wd(t + 8, x87_quiet(rd(0x00E8_725C)));
        wd(t + 4, g);
        wd(t + 0x10, 0);
        wd(t + 0x14, 0);
        wd(0x00E9_88AC, g.wrapping_add(1));
        wd(t + 0x18, 0);
        wd(t + 0x0C, 1);
        wd(t + 0x1C, 2);
        r.eax = g.wrapping_add(1);
        r.edx = g;
    }
}

unsafe fn e_53f680(r: &mut Pushad, a: *const u32) {
    unsafe {
        let o = rd(r.ecx as usize + 8);
        r.ecx = o;
        if o == 0 {
            r.eax = rd((0u32.wrapping_sub(0x68)).wrapping_add(0x0279_66C0) as usize);
            return;
        }
        let vt = rd(o as usize);
        let f = rd(vt as usize + 4);
        let mut s = St::of(r);
        s.eax = vt;
        s.edx = f;
        s.call(f as usize, &im(r, a, &[]));
        s.eax = rd(s.eax.wrapping_mul(0x68).wrapping_add(0x0279_66C0) as usize);
        s.put_all(r);
    }
}

unsafe fn e_53f610(r: &mut Pushad, a: *const u32) {
    unsafe {
        let o = rd(r.ecx as usize + 0x10);
        r.ecx = o;
        if o == 0 {
            return;
        }
        let vt = rd(o as usize);
        let f = rd(vt as usize + 0x50);
        let mut s = St::of(r);
        s.eax = f;
        s.call(f as usize, &fwd(a));
        s.put_all(r);
    }
}

unsafe fn e_54b470(r: &mut Pushad, a: *const u32) {
    unsafe {
        if rd(0x0140_C7E4) != 0 || rd(0x0140_928C) != 0 {
            r.eax &= !0xFF;
            return;
        }
        let edx = arg(a, 0);
        let mut s = St::of(r);
        s.edx = edx;
        s.eax = rd(edx as usize + 0x1178);
        if s.eax != 0 && rd(s.eax as usize + 0xB8) != 0 {
            s.eax &= !0xFF;
            s.put_all(r);
            return;
        }
        s.call(0x0098_E710, &[]);
        if s.eax != s.edx {
            s.eax &= !0xFF;
            s.put_all(r);
            return;
        }
        s.call(0x0098_55F0, &[]);
        if s.eax & 0xFF != 0 {
            s.eax &= !0xFF;
            s.put_all(r);
            return;
        }
        s.eax = s.edx;
        s.call(0x0096_2F50, &[]);
        if s.eax & 0xFF != 0 {
            s.eax &= !0xFF;
            s.put_all(r);
            return;
        }
        s.eax = (s.eax & !0xFF) | 1;
        s.put_all(r);
    }
}

/// The handle lookup shared by customers_*_instance vf1 / vf2: returns (eax, edx, esi).
unsafe fn cust_handle(this: u32, eax0: u32) -> (u32, u32, u32) {
    unsafe {
        let mut edx = rd(this as usize + 4);
        let mut eax = eax0;
        let mut esi = 0;
        if edx != 0 {
            eax = rd(0x0214_9C64 + ((edx & 0xFFF) << 4) as usize);
            if eax != 0 && rd(eax as usize + 0x44) == edx && rd(eax as usize + 0x4C) == 1 {
                let ne = (rb(eax as usize + 0x3CC) != 2) as u32;
                edx = ne.wrapping_sub(1) & eax;
                esi = edx;
            }
        }
        (eax, edx, esi)
    }
}

unsafe fn e_54b4c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (ebx0, esi0) = (r.ebx, r.esi);
        let mut s = St::of(r);
        let (_eax, _edx, esi) = cust_handle(this, r.eax);
        let eax = rd(this as usize + 8);
        let ecx = rd(rd(eax as usize + 4) as usize + 0x10);
        let edx = rd(ecx as usize);
        let f = rd(edx as usize + 0x34);
        s.ecx = ecx;
        s.edx = edx;
        s.eax = f;
        s.esi = esi;
        s.call(f as usize, &im(r, a, &[esi0, ebx0]));
        s.ebx = s.eax;
        if esi != 0 {
            let edi0 = s.edi;
            let ed = esi.wrapping_add(0xF8);
            s.edi = ed;
            s.call(0x0044_0F60, &[ed, 1]);
            s.call(0x0044_16E0, &[ed, 1]);
            s.eax = esi;
            s.call(0x009A_3830, &[]);
            s.call(0x0044_7CD0, &[esi, 0, 0]);
            s.call(0x0044_16E0, &[ed, 0]);
            s.edi = edi0;
        }
        if s.ebx != 0 {
            s.ebx = s.ebx.wrapping_add(0xF8);
            let b = s.ebx;
            s.call(0x0044_0F60, &[b, 1]);
        }
        s.put_all(r);
        r.ebx = ebx0;
        r.esi = esi0;
    }
}

unsafe fn e_54b560(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (esi0, edi0) = (r.esi, r.edi);
        let mut s = St::of(r);
        let (_eax, _edx, mut esi) = cust_handle(this, r.eax);
        let eax = rd(this as usize + 8);
        let ecx = rd(rd(eax as usize + 4) as usize + 0x10);
        let edx = rd(ecx as usize);
        let f = rd(edx as usize + 0x34);
        s.ecx = ecx;
        s.edx = edx;
        s.eax = f;
        s.esi = esi;
        s.call(f as usize, &im(r, a, &[edi0, esi0]));
        s.edi = s.eax;
        if esi != 0 {
            esi = esi.wrapping_add(0xF8);
            s.esi = esi;
            s.call(0x0044_0F60, &[esi, 0]);
        }
        if s.edi != 0 {
            s.edi = s.edi.wrapping_add(0xF8);
            let d = s.edi;
            s.call(0x0044_0F60, &[d, 0]);
        }
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_54b5e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let esi0 = r.esi;
        let this_arg = arg(a, 0);
        let mut s = St::of(r);
        s.esi = this_arg;
        s.call(0x0054_B470, &[this_arg]);
        if s.eax & 0xFF == 0 {
            s.eax &= !0xFF;
            s.put_all(r);
            r.esi = esi0;
            return;
        }
        s.eax = rd(this_arg as usize + 0x10E4);
        if s.eax == 0 {
            s.eax &= !0xFF;
            s.put_all(r);
            r.esi = esi0;
            return;
        }
        let esi = s.eax.wrapping_add(8);
        s.esi = esi;
        wd(a as usize, 0x1A0);
        s.eax = a as u32;
        s.ecx = esi;
        s.call(0x006A_BAA0, &[a as u32]);
        let idx = (s.eax as u16 as i16) as i32 as u32;
        s.eax = idx;
        if idx == 0xFFFF_FFFF {
            s.eax &= !0xFF;
            s.put_all(r);
            r.esi = esi0;
            return;
        }
        s.ecx = rd(esi as usize);
        let w = *((s.ecx.wrapping_add(idx.wrapping_mul(4))) as usize as *const u16) as u32;
        s.eax = w;
        if w == 0xFFFF {
            s.eax &= !0xFF;
        } else {
            s.eax = (s.eax & !0xFF) | 1;
        }
        s.put_all(r);
        r.esi = esi0;
    }
}

unsafe fn cust_tail_54b4c0(r: &mut Pushad) {
    unsafe {
        let this = r.ecx;
        let esi0 = r.esi;
        let mut s = St::of(r);
        s.esi = this;
        s.call(0x0054_B4C0, &[]);
        wd(s.esi as usize + 0x0C, 0);
        s.put_all(r);
        r.esi = esi0;
    }
}

unsafe fn e_54b630(r: &mut Pushad, _a: *const u32) {
    unsafe { cust_tail_54b4c0(r) }
}

unsafe fn e_54b9c0(r: &mut Pushad, _a: *const u32) {
    unsafe { cust_tail_54b4c0(r) }
}

// --- batch 3 ---------------------------------------------------------------------------------------------

/// heli_level_instance event forwarders: when `+0x8C < +0x88` (signed) and `+0x90 != 0`, tail-jump through
/// vtable slot `slot` of the element `+0x150 + idx * 4`; else `ret 0x10` with EAX = the index.
unsafe fn heli_fwd(r: &mut Pushad, a: *const u32, slot: usize) {
    unsafe {
        let t = r.ecx as usize;
        let idx = rd(t + 0x8C);
        r.eax = idx;
        if (idx as i32) >= (rd(t + 0x88) as i32) || rb(t + 0x90) == 0 {
            return;
        }
        r.edx = idx;
        let o = rd(t + idx as usize * 4 + 0x150);
        let vt = rd(o as usize);
        let f = rd(vt as usize + slot);
        let mut s = St::of(r);
        s.edx = idx;
        s.ecx = o;
        s.eax = f;
        s.call(f as usize, &fwd(a));
        s.put_all(r);
    }
}

unsafe fn e_576ea0(r: &mut Pushad, a: *const u32) {
    unsafe { heli_fwd(r, a, 0x28) }
}
unsafe fn e_576ed0(r: &mut Pushad, a: *const u32) {
    unsafe { heli_fwd(r, a, 0x2C) }
}
unsafe fn e_5772f0(r: &mut Pushad, a: *const u32) {
    unsafe { heli_fwd(r, a, 0x34) }
}

unsafe fn e_56d840(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let this = r.ecx;
        let esi0 = r.esi;
        let mut s = St::of(r);
        s.esi = this;
        s.call(0x0056_DA40, &[this]);
        s.edx = this;
        s.call(0x0056_D980, &[]);
        s.call(0x0056_DD00, &[]);
        s.call(0x0056_D300, &[this]);
        s.put_all(r);
        r.esi = esi0;
    }
}

unsafe fn e_5b40a0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let this = r.ecx;
        let esi0 = r.esi;
        let mut s = St::of(r);
        s.esi = this;
        s.call(0x005B_3A90, &[]);
        s.call(0x005B_3F80, &[this]);
        s.put_all(r);
        r.esi = esi0;
    }
}

unsafe fn e_455530(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let this = r.eax;
        if rd(this as usize + 0xC8) & 0x000C_0000 != 0 {
            r.eax = 0;
            return;
        }
        let mut s = St::of(r);
        s.call(0x009C_4370, &[]);
        s.eax = if s.eax & 0xFF != 0 { 1 } else { 0 };
        s.put_all(r);
    }
}

unsafe fn e_4554c0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let esi = r.esi;
        let ecx0 = r.ecx;
        let mut s = St::of(r);
        s.eax = esi.wrapping_add(0x10C4);
        s.call(0x0055_A930, &[esi.wrapping_add(0x10C4), 0, 1, 0]);
        s.call(0x0043_75B0, &[esi, 0x14, 0x98]);
        s.eax = (s.eax & !0xFF) | 1;
        s.put_all(r);
        r.ecx = ecx0;
    }
}

unsafe fn e_43fa90(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let this = r.eax;
        wd(this as usize + 0x32C, 0xFFFF_FFFF);
        let mut s = St::of(r);
        s.call(0x0096_CB70, &[this, 0xFFFF_FFFF, 1, 1, 0]);
        s.put_all(r);
    }
}

unsafe fn e_6255a0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let al = rb(0x027A_3F5C);
        let ecx = rd(0x027A_3F54);
        wb(0x027A_3F5D, al);
        let ecx_a = rd(0x027A_3F50);
        let edx = (al as u32).wrapping_mul(5);
        wb(0x027A_3F5C, 0);
        let eax = rd(edx.wrapping_mul(4).wrapping_add(0x027A_3F50) as usize);
        let mut s = St::of(r);
        s.eax = eax;
        s.ecx = ecx_a;
        s.edx = edx;
        s.call(0x00CA_0850, &[ecx_a, eax, ecx]);
        let e1 = rd(0x027A_3F68);
        let e2 = rd(0x027A_3F6C);
        let f = x87_quiet(rd(0x027A_3F70));
        let c = rd(0x027A_3F74);
        wd(0x027A_3F98, f);
        wd(0x027A_3F90, e1);
        let d = rd(0x027A_3F78);
        wd(0x027A_3F94, e2);
        let e = rd(0x027A_3F7C);
        wd(0x027A_3F9C, c);
        wd(0x027A_3FA0, d);
        wd(0x027A_3FA4, e);
        s.eax = e;
        s.ecx = c;
        s.edx = d;
        s.put_all(r);
    }
}

unsafe fn e_4a2980(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ecx0 = r.ecx;
        let eax = rd(0x0252_6C54);
        wd(0x025F_5B10, eax);
        r.eax = eax;
        if rd(0x025F_5B0C) == 0 && rd(0x025F_5AE8) != eax {
            let f = x87_quiet(rd(0x00DD_1C50));
            wd(0x025F_5BE8, rd(0x025F_5BE8) & 0xFFFF_FFFD);
            wd(0x025F_5AE8, eax);
            let mut s = St::of(r);
            s.call(0x004A_33F0, &[f]);
            let e = rd(0x025F_5AE8);
            let fp = rd(e.wrapping_mul(5).wrapping_mul(4).wrapping_add(0x00DD_5250) as usize);
            s.eax = fp;
            if fp != 0 {
                s.call(fp as usize, &im(r, a, &[ecx0]));
            }
            s.put_all(r);
        }
        r.ecx = ecx0;
    }
}

unsafe fn e_4a33a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (ebx0, ebp0, esi0) = (r.ebx, r.ebp, r.esi);
        let (a0, a1, a2, a3) = (arg(a, 0), arg(a, 1), arg(a, 2), x87_quiet(arg(a, 3)));
        r.edx = a0;
        let mode = rd(0x00F5_3AE0);
        if mode > 1 {
            return;
        }
        let mut s = St::of(r);
        s.edx = a0;
        s.ebx = a2;
        s.ebp = a1;
        s.esi = 0;
        if mode == 0 {
            s.call(0x004A_2EA0, &[r.eax, a1, a2, r.edi, a3]);
        } else {
            s.call(0x004A_3140, &[a0, a1, a2, r.edi, a3]);
        }
        s.put_all(r);
        r.ebx = ebx0;
        r.ebp = ebp0;
        r.esi = esi0;
    }
}

unsafe fn e_4a3540(r: &mut Pushad, a_ptr: *const u32) {
    unsafe {
        let (edi0, esi0) = (r.edi, r.esi);
        if (rd(0x00F5_3AE4) as i32) <= 0 {
            return;
        }
        let mut s = St::of(r);
        let mut edi: u32 = 0;
        let mut esi: u32 = 0x00F5_3AE8;
        loop {
            let a = rd(edi.wrapping_mul(8).wrapping_add(0x00F5_3AEC) as usize);
            let f = rd(esi as usize);
            s.eax = a;
            s.ecx = f;
            s.esi = esi;
            s.edi = edi;
            s.call(f as usize, &im(r, a_ptr, &[a, esi0, edi0]));
            esi = s.esi;
            edi = s.edi;
            let al = s.eax & 0xFF;
            let mut cnt = rd(0x00F5_3AE4);
            s.eax = cnt;
            if al != 0 {
                let edx = rd(cnt.wrapping_mul(8).wrapping_add(0x00F5_3AE0) as usize);
                s.edx = edx;
                cnt = cnt.wrapping_sub(1);
                wd(esi as usize, edx);
                let c = rd(cnt.wrapping_mul(8).wrapping_add(0x00F5_3AEC) as usize);
                s.ecx = c;
                wd(esi as usize + 4, c);
                edi = edi.wrapping_sub(1);
                wd(0x00F5_3AE4, cnt);
                esi = esi.wrapping_sub(8);
                s.eax = cnt;
            }
            edi = edi.wrapping_add(1);
            esi = esi.wrapping_add(8);
            if !((edi as i32) < (s.eax as i32)) {
                break;
            }
        }
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
    }
}

// --- batch 4: Lua script bindings (EAX = 1 / 0 result count) -------------------------------------------------

/// Number of values on the Lua stack, `(top - base) >> 4` (arithmetic shift).
#[inline(always)]
unsafe fn lua_n(l: u32) -> i32 {
    unsafe { (rd(l as usize + 8).wrapping_sub(rd(l as usize + 0x0C)) as i32) >> 4 }
}

/// A Lua number value: type tag 3 at `+0`, an f64 at `+8`.
#[inline(always)]
unsafe fn put_num(p: u32, v: f64) {
    unsafe {
        wd(p as usize, 3);
        std::ptr::write_unaligned((p as usize + 8) as *mut f64, v);
    }
}

/// luafn_sqrt / luafn_cos / luafn_acos: `cdc250(EAX = -min(n,1), ECX = L)` gives the number on ST0,
/// stored as f32, passed to the math routine `f`; its ST0 result is stored as the double.
unsafe fn lua_unary(r: &mut Pushad, a: *const u32, f: usize) {
    unsafe {
        let l = arg(a, 0);
        let (esi0, edi0, ebp0) = (r.esi, r.edi, r.ebp);
        let n = lua_n(l);
        let n = if n >= 1 { 1 } else { n };
        let mut s = St::of(r);
        s.esi = l;
        s.eax = 0i32.wrapping_sub(n) as u32;
        s.ecx = l;
        let v = s.call_st0(0x00CD_C250, &[]) as f32;
        let edi = rd(l as usize + 8);
        s.edi = edi;
        wd(edi as usize, 3);
        let res = s.call_st0(f, &[v.to_bits()]);
        std::ptr::write_unaligned((edi as usize + 8) as *mut f64, res);
        wd(l as usize + 8, rd(l as usize + 8).wrapping_add(0x10));
        s.eax = 1;
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
        r.ebp = ebp0;
    }
}

unsafe fn e_d74600(r: &mut Pushad, a: *const u32) {
    unsafe { lua_unary(r, a, 0x0040_EA20) }
}
unsafe fn e_d74830(r: &mut Pushad, a: *const u32) {
    unsafe { lua_unary(r, a, 0x0040_B820) }
}
unsafe fn e_d74a80(r: &mut Pushad, a: *const u32) {
    unsafe { lua_unary(r, a, 0x0042_EF30) }
}

unsafe fn e_d74ae0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let (esi0, ebp0) = (r.esi, r.ebp);
        let n = lua_n(l);
        let n = if n >= 1 { 1 } else { n };
        let mut s = St::of(r);
        s.esi = l;
        s.eax = 0i32.wrapping_sub(n) as u32;
        s.ecx = l;
        let v = s.call_st0(0x00CD_C250, &[]) as f32;
        let p = rd(l as usize + 8);
        s.eax = p;
        let m = f32::from_bits(v.to_bits() & 0x7FFF_FFFF);
        put_num(p, m as f64);
        wd(l as usize + 8, rd(l as usize + 8).wrapping_add(0x10));
        s.eax = 1;
        s.put_all(r);
        r.esi = esi0;
        r.ebp = ebp0;
    }
}

unsafe fn e_d74a10(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let (esi0, ebp0) = (r.esi, r.ebp);
        let n = lua_n(l);
        let n = if n >= 1 { 1 } else { n };
        let mut s = St::of(r);
        s.esi = l;
        s.eax = 0i32.wrapping_sub(n) as u32;
        s.ecx = l;
        let v = s.call_st0(0x00CD_C250, &[]) as f32;
        s.call_keep(0x0049_12D0, &[v.to_bits()]);
        let i = s.call(0x00DA_0140, &[]);
        let p = rd(l as usize + 8);
        s.eax = p;
        put_num(p, (i as i32) as f64);
        wd(l as usize + 8, rd(l as usize + 8).wrapping_add(0x10));
        s.eax = 1;
        s.put_all(r);
        r.esi = esi0;
        r.ebp = ebp0;
    }
}

unsafe fn e_d74990(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let (ebx0, esi0, edi0, ebp0) = (r.ebx, r.esi, r.edi, r.ebp);
        let n = lua_n(l);
        let n = if n >= 2 { 2 } else { n };
        let mut s = St::of(r);
        s.esi = l;
        s.edi = n as u32;
        s.eax = 0i32.wrapping_sub(n) as u32;
        s.ecx = l;
        s.call_keep(0x00CD_C250, &[]);
        s.call(0x00DA_0176, &[]);
        s.ebx = s.eax;
        s.eax = 1i32.wrapping_sub(n) as u32;
        s.ecx = l;
        s.call_keep(0x00CD_C250, &[]);
        s.call(0x00DA_0176, &[]);
        s.edi = s.eax;
        let mut q = s.ebx;
        let rem: u32;
        std::arch::asm!(
            "cdq",
            "idiv ecx",
            in("ecx") s.edi,
            inout("eax") q,
            lateout("edx") rem,
            options(nomem, nostack),
        );
        let _ = q;
        s.edx = rem;
        let p = rd(l as usize + 8);
        s.ecx = p;
        wd(p as usize, 3);
        std::ptr::write_unaligned((p as usize + 8) as *mut f64, (rem as i32) as f64);
        wd(l as usize + 8, rd(l as usize + 8).wrapping_add(0x10));
        s.eax = 1;
        s.put_all(r);
        r.ebx = ebx0;
        r.esi = esi0;
        r.edi = edi0;
        r.ebp = ebp0;
    }
}

unsafe fn e_d74ba0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let (esi0, edi0) = (r.esi, r.edi);
        let n = lua_n(l);
        let n = if n >= 2 { 2 } else { n };
        let mut s = St::of(r);
        s.esi = n as u32;
        s.edi = l;
        s.eax = 0i32.wrapping_sub(n) as u32;
        s.ecx = l;
        s.call(0x00CD_CA80, &[]);
        s.eax = 1i32.wrapping_sub(n) as u32;
        s.ecx = l;
        s.call(0x00CD_CA80, &[]);
        s.eax = 0;
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_d74be0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let (ecx0, esi0) = (r.ecx, r.esi);
        let mut s = St::of(r);
        s.esi = l;
        s.call(0x00CD_AAC0, &[0]);
        s.put_all(r);
        r.ecx = ecx0;
        r.esi = esi0;
    }
}

unsafe fn e_b90e40(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        if rb(0x0212_AB48) == 0 {
            s.call(0x0075_DF40, &[]);
        }
        s.eax = 0;
        s.put_all(r);
    }
}

unsafe fn e_b90e60(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        if rb(0x0212_AC08) == 0 {
            s.call(0x0075_DC90, &[]);
        }
        s.eax = 0;
        s.put_all(r);
    }
}

unsafe fn e_b90da0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let (ebx0, esi0, edi0, ebp0) = (r.ebx, r.esi, r.edi, r.ebp);
        let n = lua_n(l);
        let n = if n >= 1 { 1 } else { n };
        let mut s = St::of(r);
        let tl = [edi0, esi0, ebx0, r.ecx];
        s.esi = l;
        s.eax = 0i32.wrapping_sub(n) as u32;
        s.ecx = l;
        s.call_keep(0x00CD_C250, &sl(&[], &tl));
        s.call(0x00DA_0176, &[]);
        s.ebx = s.eax;
        let obj = rd(0x0252_A250);
        let vt = rd(obj as usize);
        let f = rd(vt as usize + 0x30);
        s.ecx = obj;
        s.eax = vt;
        s.edx = f;
        s.call(f as usize, &sl(&[], &tl));
        let x = s.eax;
        let obj = rd(0x0252_A250);
        let vt = rd(obj as usize);
        let f = rd(vt as usize + 0x1C);
        s.ecx = obj;
        s.eax = vt;
        s.edx = f;
        s.call(f as usize, &sl(&[0x2000, 0], &tl));
        s.edi = s.eax;
        let b = s.ebx;
        s.call(0x00C1_1A90, &[b]);
        s.ecx = s.eax;
        s.eax = s.edi;
        s.call(0x00B9_25F0, &[0x2000]);
        let e = s.edi;
        s.call(0x00CD_CAF0, &[e]);
        let obj = rd(0x0252_A250);
        let vt = rd(obj as usize);
        let f = rd(vt as usize + 0x34);
        s.ecx = obj;
        s.edx = x;
        s.eax = f;
        s.call(f as usize, &sl(&[x], &tl));
        s.eax = 1;
        s.put_all(r);
        r.ebx = ebx0;
        r.esi = esi0;
        r.edi = edi0;
        r.ebp = ebp0;
    }
}

// --- batch 5 ---------------------------------------------------------------------------------------------

unsafe fn e_597d90(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        if rd(this as usize + 0xB8) == 1 {
            let mut s = St::of(r);
            s.eax = arg(a, 0);
            s.call(0x0059_62E0, &[this]);
            s.put_all(r);
            return;
        }
    }
}

unsafe fn e_5980c0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let g = rd(0x0252_7B14);
        r.eax = g;
        if g == 0 {
            return;
        }
        let mut s = St::of(r);
        s.eax = rd(g as usize + 0x1B4);
        s.call(0x0054_35E0, &[]);
        s.put_all(r);
    }
}

unsafe fn e_58d150(r: &mut Pushad, a: *const u32) {
    unsafe {
        let esi0 = r.esi;
        let esi = arg(a, 0);
        r.esi = esi;
        if esi != 0 {
            let v = rd(esi as usize + 0xC0) >> 10;
            r.eax = (v & !0xFF) | (v & 1);
            if v & 1 == 0 {
                let mut s = St::of(r);
                s.call(0x0058_E480, &[]);
                s.put_all(r);
            }
        }
        r.esi = esi0;
    }
}

unsafe fn e_583dd0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let v = arg(a, 0);
        let t = r.ecx as usize;
        r.eax = v & !0xFF;
        if (v as i32) >= (rd(t + 8) as i32) && rb(t + 0x1A) == 0 && rb(t + 0xBC) != 0 {
            r.eax |= 1;
        }
    }
}

unsafe fn e_582da0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let v = arg(a, 0);
        let t = r.ecx as usize;
        r.eax = if (v as i32) >= (rd(t + 8) as i32) && rb(t + 0x1A) == 0 && rb(t + 0xA8) != 0 { 1 } else { 0 };
    }
}

unsafe fn e_58d170(r: &mut Pushad, a: *const u32) {
    unsafe {
        let edi0 = r.edi;
        let edi = arg(a, 0);
        r.edi = edi;
        if edi != 0 {
            let v = rd(edi as usize + 0x8F48);
            r.eax = v;
            if v & 0x200 == 0 {
                let v = v | 0x200;
                wd(edi as usize + 0x8F48, v);
                let mut s = St::of(r);
                s.eax = arg(a, 1);
                s.call(0x0058_E3C0, &[]);
                s.put_all(r);
            }
        }
        r.edi = edi0;
    }
}

unsafe fn e_55f5e0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let esi0 = r.esi;
        let edi = r.edi;
        let mut s = St::of(r);
        let mut i: u32 = 0;
        loop {
            s.esi = i;
            s.eax = rd(i as usize * 4 + 0x00E9_8658);
            let p = s.eax;
            s.call(0x00C9_9030, &[edi, p]);
            if s.eax == 0 {
                s.eax = i;
                break;
            }
            s.ecx = rd(i as usize * 4 + 0x00E9_8668);
            let q = s.ecx;
            s.call(0x00C9_9030, &[edi, q]);
            if s.eax == 0 {
                s.eax = i;
                break;
            }
            i += 1;
            if (i as i32) >= 4 {
                s.eax = 0xFFFF_FFFF;
                break;
            }
        }
        s.put_all(r);
        r.esi = esi0;
    }
}

unsafe fn e_cecb80(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ecx = r.ecx;
        if (ecx as i32) < 0 {
            r.eax &= !0xFF;
            return;
        }
        let prod = (ecx as i32 as i64) * (0xAC76_9185u32 as i32 as i64);
        let hi = ((prod >> 32) as i32).wrapping_add(ecx as i32);
        let edx = hi >> 7;
        let mut eax = ((edx as u32) >> 31).wrapping_add(edx as u32);
        eax = eax.wrapping_mul(0xBE);
        let mut c = ecx.wrapping_sub(eax);
        c = c.wrapping_mul(0x5E8);
        c = c.wrapping_add(0x0340_D240);
        r.edx = edx as u32;
        r.ecx = c;
        if c == 0 {
            r.eax = eax & !0xFF;
            return;
        }
        let mut s = St::of(r);
        s.eax = arg(a, 1);
        s.ecx = arg(a, 0);
        s.call(0x00CE_6A70, &[c]);
        s.put_all(r);
    }
}

/// gang_fight_objective::vf3 / vf4 (identical): two calls of 0xA79120(5, 0) with EDI = a table entry.
unsafe fn gang_fight_pair(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (esi0, edi0) = (r.esi, r.edi);
        let mut s = St::of(r);
        s.esi = this;
        s.eax = rd(this as usize + 0xEC).wrapping_mul(0x7D0);
        s.edi = rd(s.eax as usize + 0x02FA_D1F8);
        s.ecx = 0;
        s.call(0x00A7_9120, &im(r, a, &[5, 0, edi0, esi0]));
        s.edx = rd(this as usize + 0xE8).wrapping_mul(0x7D0);
        s.edi = rd(s.edx as usize + 0x02FA_D1F8);
        s.ecx = 0;
        s.call(0x00A7_9120, &im(r, a, &[5, 0, 5, 0, edi0, esi0]));
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_5851b0(r: &mut Pushad, a: *const u32) {
    unsafe { gang_fight_pair(r, a) }
}
unsafe fn e_585200(r: &mut Pushad, a: *const u32) {
    unsafe { gang_fight_pair(r, a) }
}

unsafe fn e_5c4aa0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ecx = arg(a, 1);
        r.ecx = ecx;
        if ecx == 0 {
            return;
        }
        let eax = arg(a, 0);
        r.eax = eax;
        if eax == 0 {
            return;
        }
        r.edx = 1;
        if rd(eax as usize + 0x4C) == 1 && rb(eax as usize + 0x3CC) == 1 {
            let c = rd(ecx as usize + 0x44);
            r.ecx = c;
            wd(eax as usize + 0xAF0, c);
            return;
        }
        if rd(ecx as usize + 0x4C) == 1 && rb(ecx as usize + 0x3CC) == 1 {
            let d = rd(eax as usize + 0x44);
            r.edx = d;
            wd(ecx as usize + 0xAF0, d);
        }
    }
}

unsafe fn e_5c4af0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (esi0, edi0) = (r.esi, r.edi);
        let this = r.ecx;
        let esi = arg(a, 0);
        let mut local: u32 = 0;
        let mut s = St::of(r);
        s.esi = esi;
        s.edi = this;
        let lp = &mut local as *mut u32 as u32;
        s.eax = lp;
        s.call(0x005C_3600, &im(r, a, &[esi, lp, edi0, esi0]));
        if s.eax & 0xFF != 0 && rb(esi as usize + 0x3CC) == 2 {
            let e2 = rd(esi as usize + 0x1178);
            s.esi = e2;
            if e2 != 0 {
                s.call(0x005C_5550, &im(r, a, &[edi0, esi0]));
                s.ecx = std::ptr::read_volatile(&local);
                wb((s.ecx as usize).wrapping_add(this as usize).wrapping_add(0x78), 0);
            }
        }
        s.ecx = std::ptr::read_volatile(&local);
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_58d950(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let (esi0, edi0) = (r.esi, r.edi);
        let mut s = St::of(r);
        s.call(0x0053_E2A0, &[]);
        s.edi = rd(0x0217_03D4);
        s.call(0x009D_7BD0, &[]);
        s.esi = s.eax;
        s.edi = rd(s.edi as usize + 0x44);
        s.call(0x0098_CEB0, &[1]);
        if s.esi != 0 {
            s.edi = rd(s.esi as usize + 0x44);
            s.call(0x0098_CEB0, &[1]);
        }
        wd(0x00E8_88F0, x87_quiet(rd(0x00E8_7998)));
        wb(0x0252_9623, 0);
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_5c5c80(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (esi0, edi0) = (r.esi, r.edi);
        let esi = this;
        r.esi = esi;
        let fin = |r: &mut Pushad| {
            r.esi = esi0;
            r.edi = edi0;
        };
        if rb(esi as usize + 0x108) != 0 {
            fin(r);
            return;
        }
        let eax = arg(a, 1);
        r.eax = eax;
        if eax == 0 {
            fin(r);
            return;
        }
        let edi = arg(a, 0);
        r.edi = edi;
        if edi == 0 || rd(eax as usize + 0x4C) != 1 || rb(eax as usize + 0x3CC) != 1 {
            fin(r);
            return;
        }
        let ecx = rd(esi as usize + 0xF8);
        let vt = rd(ecx as usize);
        let f = rd(vt as usize + 0x34);
        let mut s = St::of(r);
        s.ecx = ecx;
        s.eax = vt;
        s.edx = f;
        s.call(f as usize, &im(r, a, &[edi0, esi0]));
        if edi == s.eax {
            wb(esi as usize + 0x108, 1);
        }
        s.put_all(r);
        fin(r);
    }
}

unsafe fn e_578010(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (esi0, edi0, ecx0) = (r.esi, r.edi, r.ecx);
        let mut s = St::of(r);
        s.esi = this;
        'body: {
            if rb(this as usize + 0x1B) != 0 {
                break 'body;
            }
            let g = rd(0x0140_8E88);
            s.eax = g;
            s.edi = g;
            if g == 0 {
                break 'body;
            }
            s.eax = 4;
            if rd(0x027D_B244) != 4 || rd(0x027D_B924) != 4 {
                break 'body;
            }
            let vt = rd(this as usize);
            let f = rd(vt as usize);
            s.eax = vt;
            s.edx = f;
            s.call(f as usize, &im(r, a, &[edi0, esi0, ecx0]));
            if s.eax != 0xFFFF_FFFF {
                let e = s.eax;
                s.call(0x0057_5860, &[g, e, 1]);
            }
            wb(this as usize + 0x1B, 1);
        }
        s.eax &= !0xFF;
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
        r.ecx = ecx0;
    }
}

unsafe fn e_6ef620(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (ebx0, ebp0, esi0, edi0) = (r.ebx, r.ebp, r.esi, r.edi);
        let ebx = arg(a, 1);
        let ebp = arg(a, 0);
        let mut s = St::of(r);
        s.ebx = ebx;
        s.ebp = ebp;
        let mut i: u32 = 0;
        let mut edi = ebp.wrapping_add(4);
        s.eax = r.eax;
        let res;
        loop {
            s.esi = i;
            s.edi = edi;
            let ecx = rd(edi as usize);
            s.ecx = ecx;
            if !(ecx == 0 || ebx == 0 || ebx == 0xFFFF_FFFF) {
                s.eax = rd(ebp as usize + 0x0C);
                let ea = s.eax;
                s.call(0x006E_A0A0, &[ebx, arg(a, 2), edi0, esi0, ebp0, ebx0]);
                let _ = ea;
                if s.eax != 0xFFFF {
                    res = s.eax;
                    break;
                }
            }
            i += 1;
            edi = edi.wrapping_add(4);
            if (i as i32) >= 2 {
                s.eax = 0xFFFF;
                res = 0xFFFF;
                break;
            }
        }
        let _ = res;
        s.put_all(r);
        r.ebx = ebx0;
        r.ebp = ebp0;
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_6ef9c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (ebp0, esi0, edi0) = (r.ebp, r.esi, r.edi);
        let ebp = arg(a, 0);
        let mut s = St::of(r);
        s.ebp = ebp;
        let mut i: u32 = 0;
        let mut esi = ebp.wrapping_add(0xCC);
        let found;
        loop {
            s.edi = i;
            s.esi = esi;
            if rb(esi as usize + 0x18) & 1 != 0 && rd(esi as usize) != 0xFFFF {
                let eax = rd(esi as usize + 4);
                s.eax = eax;
                s.ecx = rd(ebp as usize);
                s.call(0x00CE_CBC0, &[arg(a, 1), eax]);
                if s.eax & 0xFF != 0 {
                    found = true;
                    break;
                }
            }
            i += 1;
            esi = esi.wrapping_add(0x34);
            if (i as i32) >= 3 {
                found = false;
                break;
            }
        }
        s.eax = if found { (s.eax & !0xFF) | 1 } else { s.eax & !0xFF };
        s.put_all(r);
        r.ebp = ebp0;
        r.esi = esi0;
        r.edi = edi0;
    }
}

// --- batch 6 ---------------------------------------------------------------------------------------------

unsafe fn e_5d13a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let ecx0 = r.ecx;
        let (ebx0, esi0, edi0) = (r.ebx, r.esi, r.edi);
        let mut local: u32 = ecx0;
        let lp = &mut local as *mut u32 as u32;
        let mut s = St::of(r);
        s.ebx = this;
        let mut esi = this.wrapping_add(0xF8);
        let mut edi: u32 = 8;
        loop {
            s.esi = esi;
            s.edi = edi;
            let o = rd(esi as usize);
            if o != 0 {
                s.ecx = o;
                s.eax = rd(o as usize);
                s.edx = rd(s.eax as usize + 0x34);
                let f = s.edx;
                s.call(f as usize, &im(r, a, &[edi0, esi0, ebx0, std::ptr::read_volatile(&local)]));
                if s.eax != 0 {
                    std::ptr::write_volatile(&mut local, 0xFFFF_FFFF);
                    let obj = s.eax;
                    s.ecx = obj;
                    s.call(0x0096_95F0, &im(r, a, &[lp, edi0, esi0, ebx0, 0xFFFF_FFFF]));
                }
            }
            esi = esi.wrapping_add(4);
            edi = edi.wrapping_sub(1);
            if edi == 0 {
                break;
            }
        }
        s.esi = esi;
        s.edi = edi;
        s.edx = arg(a, 0);
        s.ecx = this;
        s.call(0x005C_5680, &im(r, a, &[arg(a, 0), edi0, esi0, ebx0, std::ptr::read_volatile(&local)]));
        s.put_all(r);
        r.ebx = ebx0;
        r.esi = esi0;
        r.edi = edi0;
        r.ecx = std::ptr::read_volatile(&local);
    }
}

unsafe fn e_5d1340(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (ebp0, ebx0, esi0, edi0) = (r.ebp, r.ebx, r.esi, r.edi);
        if rb(this as usize + 0x118) != 0 {
            return;
        }
        let ebx = arg(a, 0);
        let mut s = St::of(r);
        s.ebp = this;
        s.ebx = ebx;
        let mut esi = this.wrapping_add(0xF8);
        let mut edi: u32 = 8;
        loop {
            s.esi = esi;
            s.edi = edi;
            let o = rd(esi as usize);
            if o != 0 {
                s.ecx = o;
                s.eax = rd(o as usize);
                s.edx = rd(s.eax as usize + 0x2C);
                let f = s.edx;
                s.call(f as usize, &im(r, a, &[edi0, esi0, ebx0, ebp0]));
                if s.eax & 0xFF != 0 {
                    s.ecx = rd(esi as usize);
                    s.eax = rd(s.ecx as usize);
                    s.edx = rd(s.eax as usize + 0x34);
                    let f = s.edx;
                    s.call(f as usize, &im(r, a, &[edi0, esi0, ebx0, ebp0]));
                    if s.eax == ebx {
                        wb(this as usize + 0x118, 1);
                    }
                }
            }
            esi = esi.wrapping_add(4);
            edi = edi.wrapping_sub(1);
            if edi == 0 {
                break;
            }
        }
        s.put_all(r);
        r.ebp = ebp0;
        r.ebx = ebx0;
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_43a5c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.eax;
        let (esi0, ebx0, ecx0) = (r.esi, r.ebx, r.ecx);
        r.esi = this;
        if rb(this as usize + 0x102) & 2 != 0 {
            r.eax = rd(this as usize + 0x10CC);
            r.esi = esi0;
            return;
        }
        let mut s = St::of(r);
        s.esi = this;
        s.eax = this;
        s.call(0x0043_A190, &im(r, a, &[arg(a, 0), 0, ebx0, esi0, ecx0]));
        s.ebx = (s.ebx & !0xFF) | (s.eax & 0xFF);
        s.eax = this;
        s.call(0x0042_EE10, &im(r, a, &[ebx0, esi0, ecx0]));
        let cl = if s.eax & 0xFF == 0 { 1u32 } else { 0 };
        s.ecx = (s.ecx & !0xFF) | cl;
        let v = (ecx0 & !0xFF) | cl;
        s.eax = v;
        s.esi = this.wrapping_add(0x10C4);
        s.ecx &= !0xFF;
        s.edx = (s.edx & !0xFF) | (s.ebx & 0xFF);
        s.call(0x0055_B2C0, &im(r, a, &[v, v, ebx0, esi0, v]));
        s.put_all(r);
        r.ebx = ebx0;
        r.esi = esi0;
        r.ecx = v;
    }
}

unsafe fn e_58e330(r: &mut Pushad, a: *const u32) {
    unsafe {
        let esi0 = r.esi;
        let ecx = arg(a, 0);
        r.ecx = ecx;
        if ecx == 0 {
            return;
        }
        let eax = rd(ecx as usize + 0x130);
        r.eax = eax;
        if eax == 0 {
            return;
        }
        let edx = rd(eax as usize + 0x6C);
        r.edx = edx;
        if edx == 0 || rd(edx as usize + 0x94) == 0 {
            return;
        }
        let eax = rd(eax as usize);
        r.eax = eax;
        if eax == 0 {
            return;
        }
        let edx = rd(ecx as usize + 0x44);
        r.edx = edx;
        if edx == rd(0x0252_7560) {
            return;
        }
        let (a1, a2, a3) = (arg(a, 1), arg(a, 2), arg(a, 3));
        wd(0x0252_7560, edx);
        let vt = rd(ecx as usize);
        let f = rd(vt as usize + 0x3C);
        let mut s = St::of(r);
        s.esi = a1;
        s.edx = vt;
        s.eax = f;
        s.call(f as usize, &im(r, a, &[eax.wrapping_add(0xA), 1, a1, a2, a3, 0, 0, esi0]));
        s.put_all(r);
        r.esi = esi0;
    }
}

unsafe fn e_597c80(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (ebx0, esi0, edi0) = (r.ebx, r.esi, r.edi);
        r.ebx = this;
        if rd(this as usize + 0xB8) != 2 {
            r.ebx = ebx0;
            return;
        }
        let esi = arg(a, 1);
        r.esi = esi;
        let mut s = St::of(r);
        let mut ok = esi == rd(0x0217_03D4);
        if !ok {
            s.ebx = this;
            s.esi = esi;
            s.call(0x009D_7BD0, &im(r, a, &[esi0, ebx0]));
            ok = esi == s.eax;
        }
        if ok {
            let eax = arg(a, 0);
            s.eax = eax;
            let c = rd(eax as usize + 0x14);
            wd(this as usize + 0x5C4, c);
            let d = rd(eax as usize + 0x18);
            wd(this as usize + 0x5C8, d);
            let c = rd(eax as usize + 0x1C);
            let edx = rd(this as usize + 0x9FC);
            wd(this as usize + 0x5CC, c);
            for i in 0..9usize {
                wd(this as usize + 0x5D0 + i * 4, rd(eax as usize + 0x20 + i * 4));
            }
            wb(edx as usize + 0x18, 1);
            s.ecx = 0;
            s.edx = edx;
        }
        s.put_all(r);
        r.ebx = ebx0;
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_58c490(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx as usize;
        let esi = rd(this + 0x16C);
        if esi != 0 {
            let idx = rd(0x00EC_3ABC);
            let eax = rd(idx as usize * 4 + 0x00EC_3AC0);
            let idx2 = idx.wrapping_add(1);
            wd(0x00EC_3ABC, if (idx2 as i32) < 0x800 { idx2 } else { 0 });
            let rem = eax % esi;
            wd(this + 0x170, rem);
            r.eax = eax;
            r.edx = rem;
        }
        if rb(this + 0x174) == 0 {
            r.eax = 0;
            return;
        }
        let v = arg(a, 0);
        r.eax = if (v as i32) >= (rd(this + 8) as i32) && rb(this + 0x1A) == 0 { 1 } else { 0 };
    }
}

unsafe fn e_580380(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (ebx0, esi0, edi0) = (r.ebx, r.esi, r.edi);
        let edx = rd(0x0140_8E88);
        let t = this as usize;
        wb(t + 0x1A, 1);
        wb(t + 0x1C, 0);
        wb(t + 0x1B, 0);
        wb(t + 4, 0);
        wb(t + 0x128, 0);
        wb(t + 0x129, 0);
        wd(t + 0x12C, 0);
        let ebx = if edx == 0 { 0 } else { rd(edx as usize + 0x10) };
        let eax = rd(t + 0x3C8).wrapping_mul(0xD8);
        let ecx = rd((eax as usize).wrapping_add(t).wrapping_add(0x20C)).wrapping_sub(1);
        let mut s = St::of(r);
        s.edx = edx;
        s.ebx = ebx;
        s.eax = eax;
        s.ecx = ecx;
        s.edi = 0x00DE_9DD0;
        s.esi = 0x00DE_9DEC;
        s.call(0x007F_49E0, &im(r, a, &[ecx, edi0, esi0, ebx0]));
        s.edx = s.eax;
        s.call(0x0057_7350, &im(r, a, &[ebx, ecx, edi0, esi0, ebx0]));
        s.put_all(r);
        r.ebx = ebx0;
        r.esi = esi0;
        r.edi = edi0;
    }
}

// --- batch 7 ---------------------------------------------------------------------------------------------

unsafe fn e_598050(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let esi0 = r.esi;
        let mut s = St::of(r);
        s.esi = this;
        s.call(0x0068_1370, &im(r, a, &[esi0]));
        s.ecx = s.esi;
        s.esi = esi0;
        s.call(0x0053_F7F0, &fwd(a));
        s.put_all(r);
    }
}

unsafe fn e_5c6e30(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (ebp0, esi0, edi0) = (r.ebp, r.esi, r.edi);
        if rb(this as usize + 0x148) != 0 {
            return;
        }
        let eax = arg(a, 1);
        r.eax = eax;
        if eax == 0 || rd(eax as usize + 0x4C) != 1 {
            return;
        }
        let ecx = rd(this as usize + 0xF8);
        let vt = rd(ecx as usize);
        let f = rd(vt as usize + 0x34);
        let mut s = St::of(r);
        s.ebp = this;
        s.ecx = ecx;
        s.eax = vt;
        s.edx = f;
        s.call(f as usize, &im(r, a, &[edi0, esi0, ebp0]));
        s.edi = arg(a, 0);
        s.esi = s.eax;
        s.call(0x009B_8C50, &im(r, a, &[edi0, esi0, ebp0]));
        let mut set = s.eax & 0xFF != 0;
        if !set {
            s.ecx = rd(this as usize + 0xFC);
            s.eax = rd(s.ecx as usize);
            s.edx = rd(s.eax as usize + 0x34);
            let f = s.edx;
            s.call(f as usize, &im(r, a, &[edi0, esi0, ebp0]));
            s.esi = s.eax;
            s.call(0x009B_8C50, &im(r, a, &[edi0, esi0, ebp0]));
            set = s.eax & 0xFF != 0;
        }
        if set {
            wb(this as usize + 0x148, 1);
        }
        s.put_all(r);
        r.ebp = ebp0;
        r.esi = esi0;
        r.edi = edi0;
    }
}

/// Handle -> object lookup of the 4096-slot table (stride 16): the object when the handle matches, else 0.
#[inline(always)]
unsafe fn handle_obj(h: u32) -> u32 {
    unsafe {
        if h == 0 {
            return 0;
        }
        let o = rd(0x0214_9C64 + ((h & 0xFFF) << 4) as usize);
        if o != 0 && rd(o as usize + 0x44) == h { o } else { 0 }
    }
}

unsafe fn e_5d5ff0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let esi0 = r.esi;
        let esi = arg(a, 1);
        let this = r.ecx;
        let h = rd(esi as usize + 0x44);
        let mut eax = handle_obj(h);
        if eax != 0 {
            if rd(eax as usize + 0x4C) == 1 {
                let ne = (rb(eax as usize + 0x3CC) != 2) as u32;
                eax &= ne.wrapping_sub(1);
            } else {
                eax = 0;
            }
        }
        let edx = arg(a, 0);
        r.edx = edx;
        r.eax = eax;
        if edx == 0 || eax == 0 {
            return;
        }
        let eax = rd(eax as usize + 0x1178);
        r.eax = eax;
        if eax != rd(this as usize + 0xF8) {
            return;
        }
        let mut s = St::of(r);
        s.esi = esi;
        let v = s.call_st0(0x0098_E2A0, &im(r, a, &[0, 0, 0, esi0])) as f32;
        let d = s.edx;
        s.ecx = esi;
        s.call(0x0098_D3C0, &im(r, a, &[d, v.to_bits(), 0, 0, 0, esi0]));
        s.put_all(r);
        r.esi = esi0;
    }
}

unsafe fn e_577130(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (esi0, edi0) = (r.esi, r.edi);
        let h = rd(this as usize + 0x144);
        let mut eax = handle_obj(h);
        if eax != 0 {
            let ne = (rd(eax as usize + 0x4C) != 5) as u32;
            eax &= ne.wrapping_sub(1);
        }
        let ecx = rd(eax as usize + 0x84EC);
        let vt = rd(ecx as usize);
        let f = rd(vt as usize + 0x34);
        let mut s = St::of(r);
        s.esi = this;
        s.ecx = ecx;
        s.edx = vt;
        s.eax = f;
        s.call(f as usize, &im(r, a, &[1, edi0, esi0]));
        s.edi = s.eax;
        s.call(0x0092_6A10, &im(r, a, &[1, edi0, esi0]));
        s.call(0x0057_6F30, &im(r, a, &[this, edi0, esi0]));
        s.call(0x0057_71A0, &im(r, a, &[this, edi0, esi0]));
        wb(this as usize + 0x90, 1);
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_58ff40(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (ebx0, ebp0, esi0, edi0) = (r.ebx, r.ebp, r.esi, r.edi);
        let mut s = St::of(r);
        s.ebx = 0;
        s.edi = this;
        s.esi = rd(this as usize + 0x64);
        s.call(0x0050_DDB0, &im(r, a, &[0, 3, 0, edi0, esi0, ebp0, ebx0]));
        s.ebp = 0;
        wd(this as usize + 0x64, 0);
        let mut ebx: u32 = 0;
        let mut ebp: u32 = 0;
        if (rd(this as usize + 0x1C) as i32) > 0 {
            loop {
                s.ebx = ebx;
                s.ebp = ebp;
                if (ebp as i32) < (rd(this as usize + 0x1C) as i32) && (ebp as i32) >= 0 {
                    s.eax = rd(this as usize + 0x18);
                    s.esi = rd((s.eax.wrapping_add(ebx).wrapping_add(4)) as usize);
                    if s.esi != 0 {
                        s.call(0x0050_DDB0, &im(r, a, &[1, 3, 0, edi0, esi0, ebp0, ebx0]));
                    }
                    s.ecx = rd(this as usize + 0x18);
                    s.esi = rd(s.ecx.wrapping_add(ebx).wrapping_add(8) as usize);
                    if s.esi != 0 {
                        s.call(0x007A_2130, &im(r, a, &[edi0, esi0, ebp0, ebx0]));
                        s.edx = rd(this as usize + 0x18);
                        wd(s.edx.wrapping_add(ebx).wrapping_add(8) as usize, 0);
                    }
                }
                ebp = ebp.wrapping_add(1);
                ebx = ebx.wrapping_add(0x2C);
                s.ebx = ebx;
                s.ebp = ebp;
                if !((ebp as i32) < (rd(this as usize + 0x1C) as i32)) {
                    break;
                }
            }
        }
        s.put_all(r);
        r.ebx = ebx0;
        r.ebp = ebp0;
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_6678c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let (esi0, edi0) = (r.esi, r.edi);
        let g = rd(0x0252_8C14);
        r.eax = g;
        if g == 0 {
            return;
        }
        if rb(0x0252_8B56) != 0 && rb(0x0252_8B2B) == 0 {
            return;
        }
        if rb(g as usize + 0x3F8) == 0 || rb(0x0252_7AF1) != 0 {
            return;
        }
        let mut buf = [0u32; 11];
        let src = rd(0x00EA_D20C) as usize;
        for i in 0..10 {
            buf[i] = rd(src + i * 4);
        }
        let bp = buf.as_mut_ptr() as u32;
        let mut s = St::of(r);
        s.ecx = 0;
        s.eax = bp;
        s.edi = 0x00DF_CF88;
        s.esi = 0x00DF_CFD8;
        buf[9] = 3;
        let top = |first: &[u32]| {
            let mut v = [0u32; 16];
            let mut n = 0;
            for &x in first.iter().chain([edi0, esi0].iter()).chain(buf.iter()) {
                if n < 16 {
                    v[n] = x;
                    n += 1;
                }
            }
            v
        };
        let st1 = top(&[bp]);
        s.call(0x007F_49E0, &st1);
        let res = s.eax;
        let st2 = top(&[res, bp]);
        s.call(0x0079_C150, &st2);
        wb(0x0252_7AF1, 1);
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
        let _ = a;
    }
}

unsafe fn e_574f70(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (esi0, edi0) = (r.esi, r.edi);
        let eax = rd(this as usize + 0x10);
        r.eax = eax;
        if eax == 0 {
            return;
        }
        let mut buf = [0u32; 10];
        let src = rd(0x00EA_D20C) as usize;
        for i in 0..10 {
            buf[i] = rd(src + i * 4);
        }
        buf[9] = 3;
        let bp = buf.as_mut_ptr() as u32;
        let mut s = St::of(r);
        s.ecx = bp;
        let mut v = [0u32; 16];
        v[0] = eax;
        v[1] = bp;
        v[2] = edi0;
        v[3] = esi0;
        s.call(0x0079_C150, &v);
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
        let _ = a;
    }
}

// --- batch 8 ---------------------------------------------------------------------------------------------

/// convoy_kill_objective::vf17 / boat_kill_objective::vf17: a loop over the +0x24 entries at +0x50.
unsafe fn obj_loop_50(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (ebx0, ebp0, esi0, edi0) = (r.ebx, r.ebp, r.esi, r.edi);
        let mut s = St::of(r);
        s.ebp = this;
        s.ebx = 0;
        if rd(this as usize + 0x24) != 0 {
            let mut ebx: u32 = 0;
            let mut edi = this.wrapping_add(0x50);
            loop {
                s.ebx = ebx;
                s.edi = edi;
                s.esi = rd(edi as usize + 0x44);
                s.call(0x007A_2130, &im(r, a, &[edi0, esi0, ebx0, ebp0]));
                s.ecx = rd(edi as usize);
                s.eax = rd(s.ecx as usize);
                s.edx = rd(s.eax as usize + 0x34);
                let f = s.edx;
                s.call(f as usize, &im(r, a, &[3, 0, edi0, esi0, ebx0, ebp0]));
                s.eax = rd(s.eax as usize + 0x44);
                let e = s.eax;
                s.call(0x0092_D4B0, &im(r, a, &[2, e, 3, 0, edi0, esi0, ebx0, ebp0]));
                s.ecx = rd(edi as usize + 0x14);
                s.edx = rd(s.ecx as usize);
                s.eax = rd(s.edx as usize + 0x20);
                let f = s.eax;
                s.call(f as usize, &im(r, a, &[0, edi0, esi0, ebx0, ebp0]));
                s.ecx = rd(edi as usize);
                s.edx = rd(s.ecx as usize);
                s.eax = rd(s.edx as usize + 0x20);
                let f = s.eax;
                s.call(f as usize, &im(r, a, &[0, edi0, esi0, ebx0, ebp0]));
                ebx = ebx.wrapping_add(1);
                edi = edi.wrapping_add(4);
                s.ebx = ebx;
                s.edi = edi;
                if !(ebx < rd(this as usize + 0x24)) {
                    break;
                }
            }
        }
        s.put_all(r);
        r.ebx = ebx0;
        r.ebp = ebp0;
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_57b630(r: &mut Pushad, a: *const u32) {
    unsafe { obj_loop_50(r, a) }
}
unsafe fn e_582ab0(r: &mut Pushad, a: *const u32) {
    unsafe { obj_loop_50(r, a) }
}

unsafe fn e_57d430(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (ebx0, ebp0, esi0, edi0) = (r.ebx, r.ebp, r.esi, r.edi);
        if rb(this as usize + 0x98) == 0 {
            return;
        }
        let mut s = St::of(r);
        s.ebp = this;
        s.ebx = 0;
        if rd(this as usize + 0x28) != 0 {
            let mut ebx: u32 = 0;
            let mut edi = this.wrapping_add(0x2C);
            loop {
                s.ebx = ebx;
                s.edi = edi;
                s.esi = rd(edi as usize + 0x28);
                s.call(0x007A_2130, &im(r, a, &[edi0, esi0, ebx0, ebp0]));
                s.ecx = rd(edi as usize);
                s.eax = rd(s.ecx as usize);
                s.edx = rd(s.eax as usize + 0x34);
                let f = s.edx;
                s.call(f as usize, &im(r, a, &[3, 0, edi0, esi0, ebx0, ebp0]));
                s.eax = rd(s.eax as usize + 0x44);
                let e = s.eax;
                s.call(0x0092_D4B0, &im(r, a, &[1, e, 3, 0, edi0, esi0, ebx0, ebp0]));
                ebx = ebx.wrapping_add(1);
                edi = edi.wrapping_add(4);
                s.ebx = ebx;
                s.edi = edi;
                if !(ebx < rd(this as usize + 0x28)) {
                    break;
                }
            }
        }
        s.put_all(r);
        r.ebx = ebx0;
        r.ebp = ebp0;
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_5ce220(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let esi0 = r.esi;
        let v = rd(this as usize + 0xEC) as i32;
        let go;
        if v < 0 {
            go = true;
        } else {
            r.eax = v as u32;
            let ecx = rd(0x00E8_43AC) as i32;
            r.ecx = ecx as u32;
            if v > ecx {
                let d = v.wrapping_sub(ecx);
                r.eax = d as u32;
                go = !(d < 0x35A4_E900);
            } else {
                let d = ecx.wrapping_sub(v);
                r.ecx = d as u32;
                go = !(d >= 0x35A4_E900);
            }
        }
        if !go {
            return;
        }
        let mut s = St::of(r);
        s.esi = this;
        s.call(0x0076_6320, &im(r, a, &[1, 3, esi0]));
        let ecx = rd(0x0217_03D4).wrapping_add(0x14);
        s.ecx = ecx;
        let e108 = this.wrapping_add(0x108);
        s.eax = e108;
        wb(0x0252_804C, 0);
        s.call(0x0076_5E40, &im(r, a, &[ecx, e108, 1, 0, 0, 0, 1, 3, esi0]));
        let mut eax = rd(0x00E8_43AC).wrapping_add(0xBB8);
        wd(this as usize + 0xEC, eax);
        if (eax as i32) > 0x6B49_D200 {
            eax = eax.wrapping_add(0x94B6_2E00);
            wd(this as usize + 0xEC, eax);
        }
        s.eax = eax;
        s.put_all(r);
        r.esi = esi0;
    }
}

// --- batch 9 ---------------------------------------------------------------------------------------------

unsafe fn e_5d0330(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (esi0, edi0) = (r.esi, r.edi);
        let t = this as usize;
        let fin = |r: &mut Pushad| {
            r.esi = esi0;
            r.edi = edi0;
        };
        if rd(t + 0xFC) == 0 {
            return;
        }
        let mut s = St::of(r);
        s.edi = this;
        s.ecx = rd(t + 0xFC);
        s.eax = rd(s.ecx as usize);
        s.edx = rd(s.eax as usize + 0x34);
        let f = s.edx;
        s.call(f as usize, &im(r, a, &[edi0]));
        if s.eax == 0 {
            s.put_all(r);
            fin(r);
            return;
        }
        let p = this.wrapping_add(0xEC);
        s.esi = p;
        let go = if (rd(t + 0xEC) as i32) < 0 {
            true
        } else {
            s.eax = p;
            s.call(0x00BD_D230, &im(r, a, &[esi0, edi0]));
            s.eax & 0xFF != 0
        };
        if go {
            s.call(0x0076_6320, &im(r, a, &[1, 3, esi0, edi0]));
            s.ecx = rd(t + 0xFC);
            s.eax = rd(s.ecx as usize);
            s.edx = rd(s.eax as usize + 0x34);
            let f = s.edx;
            s.call(f as usize, &im(r, a, &[esi0, edi0]));
            s.eax = rd(s.eax as usize + 0x44);
            let e = s.eax;
            s.call(0x0076_7830, &im(r, a, &[e, 1, 3, esi0, edi0]));
            let mut eax = rd(0x00E8_43AC).wrapping_add(0xBB8);
            wd(p as usize, eax);
            if (eax as i32) > 0x6B49_D200 {
                eax = eax.wrapping_add(0x94B6_2E00);
                wd(p as usize, eax);
            }
            s.eax = eax;
        }
        s.put_all(r);
        fin(r);
    }
}

unsafe fn e_5c7cc0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (esi0, edi0, ecx0) = (r.esi, r.edi, r.ecx);
        let t = this as usize;
        let mut local: u32 = ecx0;
        let lp = &mut local as *mut u32 as u32;
        let mut s = St::of(r);
        s.edi = this;
        'body: {
            if rd(t + 0x104) == 0 {
                break 'body;
            }
            s.ecx = rd(t + 0x104);
            s.eax = rd(s.ecx as usize);
            s.edx = rd(s.eax as usize + 0x2C);
            let f = s.edx;
            s.call(f as usize, &im(r, a, &[edi0, ecx0]));
            if s.eax & 0xFF == 0 {
                break 'body;
            }
            s.ecx = rd(t + 0x104);
            s.eax = rd(s.ecx as usize);
            s.edx = rd(s.eax as usize + 0x34);
            let f = s.edx;
            s.call(f as usize, &im(r, a, &[esi0, edi0, ecx0]));
            let esi = s.eax;
            s.esi = esi;
            if esi != 0 {
                std::ptr::write_volatile(&mut local, 1);
                s.eax = lp;
                s.call(0x0096_8A70, &im(r, a, &[esi, lp, esi0, edi0, 1]));
                s.ecx = lp;
                std::ptr::write_volatile(&mut local, 0x1F);
                s.call(0x0096_8BB0, &im(r, a, &[esi, lp, esi0, edi0, 0x1F]));
                s.edx = lp;
                std::ptr::write_volatile(&mut local, 0x55);
                s.call(0x0096_90E0, &im(r, a, &[esi, lp, esi0, edi0, 0x55]));
            }
            s.esi = esi0;
        }
        s.eax = arg(a, 0);
        s.ecx = this;
        let l = std::ptr::read_volatile(&local);
        s.call(0x005C_5680, &im(r, a, &[s.eax, edi0, l]));
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
        r.ecx = std::ptr::read_volatile(&local);
    }
}

/// luafn_min / luafn_max: both arguments through cdc250, ECX = the address of the chosen f32 (A at
/// [esp+8], B at [esp+0xC] in the original).
unsafe fn lua_minmax(r: &mut Pushad, a: *const u32, is_max: bool) {
    unsafe {
        let l = arg(a, 0);
        let (esi0, edi0, ebp0) = (r.esi, r.edi, r.ebp);
        let n = lua_n(l);
        let n = if n >= 2 { 2 } else { n };
        let mut s = St::of(r);
        s.esi = l;
        s.edi = n as u32;
        s.eax = 0i32.wrapping_sub(n) as u32;
        s.ecx = l;
        let va = s.call_st0(0x00CD_C250, &[]) as f32;
        s.eax = 1i32.wrapping_sub(n) as u32;
        s.ecx = l;
        let vb = s.call_st0(0x00CD_C250, &[]) as f32;
        let loc = [va, vb];
        // where the original keeps A / B: `and esp, -8; sub esp, 8` below its frame pointer
        let base = ((r.esp.wrapping_sub(4)) & !7).wrapping_sub(8);
        // fcompp: ST0 = B against ST1 = A
        let pick_a = if is_max { (vb as f64) < (va as f64) } else { (vb as f64) > (va as f64) };
        s.ecx = if pick_a { base } else { base + 4 };
        let chosen = if pick_a { loc[0] } else { loc[1] };
        let p = rd(l as usize + 8);
        wd(p as usize, 3);
        std::ptr::write_unaligned((p as usize + 8) as *mut f64, chosen as f64);
        wd(l as usize + 8, rd(l as usize + 8).wrapping_add(0x10));
        s.eax = 1;
        s.put_all(r);
        r.esi = esi0;
        r.edi = edi0;
        r.ebp = ebp0;
    }
}

unsafe fn e_d74890(r: &mut Pushad, a: *const u32) {
    unsafe { lua_minmax(r, a, false) }
}
unsafe fn e_d74910(r: &mut Pushad, a: *const u32) {
    unsafe { lua_minmax(r, a, true) }
}


static CNT: [AtomicU32; 97] = [const { AtomicU32::new(0) }; 97];

extern "C" fn w_574e70(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[0]);
    unsafe { e_574e70(r, a) }
}
thunk!(t_574e70, w_574e70, "ret");
extern "C" fn w_574ea0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[1]);
    unsafe { e_574ea0(r, a) }
}
thunk!(t_574ea0, w_574ea0, "ret 4");
extern "C" fn w_574ec0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[2]);
    unsafe { e_574ec0(r, a) }
}
thunk!(t_574ec0, w_574ec0, "ret");
extern "C" fn w_574fc0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[3]);
    unsafe { e_574fc0(r, a) }
}
thunk!(t_574fc0, w_574fc0, "ret");
extern "C" fn w_578060(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[4]);
    unsafe { e_578060(r, a) }
}
thunk!(t_578060, w_578060, "ret");
extern "C" fn w_574fe0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[5]);
    unsafe { e_574fe0(r, a) }
}
thunk!(t_574fe0, w_574fe0, "ret");
extern "C" fn w_575020(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[6]);
    unsafe { e_575020(r, a) }
}
thunk!(t_575020, w_575020, "ret");
extern "C" fn w_575040(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[7]);
    unsafe { e_575040(r, a) }
}
thunk!(t_575040, w_575040, "ret");
extern "C" fn w_575060(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[8]);
    unsafe { e_575060(r, a) }
}
thunk!(t_575060, w_575060, "ret");
extern "C" fn w_5750b0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[9]);
    unsafe { e_5750b0(r, a) }
}
thunk!(t_5750b0, w_5750b0, "ret");
extern "C" fn w_5750f0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[10]);
    unsafe { e_5750f0(r, a) }
}
thunk!(t_5750f0, w_5750f0, "ret");
extern "C" fn w_575130(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[11]);
    unsafe { e_575130(r, a) }
}
thunk!(t_575130, w_575130, "ret");
extern "C" fn w_575170(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[12]);
    unsafe { e_575170(r, a) }
}
thunk!(t_575170, w_575170, "ret");
extern "C" fn w_5751b0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[13]);
    unsafe { e_5751b0(r, a) }
}
thunk!(t_5751b0, w_5751b0, "ret");
extern "C" fn w_5751f0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[14]);
    unsafe { e_5751f0(r, a) }
}
thunk!(t_5751f0, w_5751f0, "ret");
extern "C" fn w_575230(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[15]);
    unsafe { e_575230(r, a) }
}
thunk!(t_575230, w_575230, "ret");
extern "C" fn w_567110(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[16]);
    unsafe { e_567110(r, a) }
}
thunk!(t_567110, w_567110, "ret");
extern "C" fn w_567730(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[17]);
    unsafe { e_567730(r, a) }
}
thunk!(t_567730, w_567730, "ret");
extern "C" fn w_56c4b0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[18]);
    unsafe { e_56c4b0(r, a) }
}
thunk!(t_56c4b0, w_56c4b0, "ret 4");
extern "C" fn w_5bc260(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[19]);
    unsafe { e_5bc260(r, a) }
}
thunk!(t_5bc260, w_5bc260, "ret");
extern "C" fn w_5bc270(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[20]);
    unsafe { e_5bc270(r, a) }
}
thunk!(t_5bc270, w_5bc270, "ret");
extern "C" fn w_5bc290(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[21]);
    unsafe { e_5bc290(r, a) }
}
thunk!(t_5bc290, w_5bc290, "ret");
extern "C" fn w_5b3eb0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[22]);
    unsafe { e_5b3eb0(r, a) }
}
thunk!(t_5b3eb0, w_5b3eb0, "ret");
extern "C" fn w_5cff70(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[23]);
    unsafe { e_5cff70(r, a) }
}
thunk!(t_5cff70, w_5cff70, "ret 4");
extern "C" fn w_5d1ed0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[24]);
    unsafe { e_5d1ed0(r, a) }
}
thunk!(t_5d1ed0, w_5d1ed0, "ret 4");
extern "C" fn w_5bcad0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[25]);
    unsafe { e_5bcad0(r, a) }
}
thunk!(t_5bcad0, w_5bcad0, "ret 16");
extern "C" fn w_4a4a10(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[26]);
    unsafe { e_4a4a10(r, a) }
}
thunk!(t_4a4a10, w_4a4a10, "ret 4");
extern "C" fn w_4bcfe0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[27]);
    unsafe { e_4bcfe0(r, a) }
}
thunk!(t_4bcfe0, w_4bcfe0, "ret");
extern "C" fn w_5223a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[28]);
    unsafe { e_5223a0(r, a) }
}
thunk!(t_5223a0, w_5223a0, "ret 4");
extern "C" fn w_522400(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[29]);
    unsafe { e_522400(r, a) }
}
thunk!(t_522400, w_522400, "ret 8");
extern "C" fn w_532370(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[30]);
    unsafe { e_532370(r, a) }
}
thunk!(t_532370, w_532370, "ret");
extern "C" fn w_5323c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[31]);
    unsafe { e_5323c0(r, a) }
}
thunk!(t_5323c0, w_5323c0, "ret");
extern "C" fn w_532560(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[32]);
    unsafe { e_532560(r, a) }
}
thunk!(t_532560, w_532560, "ret");
extern "C" fn w_53f680(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[33]);
    unsafe { e_53f680(r, a) }
}
thunk!(t_53f680, w_53f680, "ret");
extern "C" fn w_53f610(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[34]);
    unsafe { e_53f610(r, a) }
}
thunk!(t_53f610, w_53f610, "ret 12");
extern "C" fn w_54b470(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[35]);
    unsafe { e_54b470(r, a) }
}
thunk!(t_54b470, w_54b470, "ret 4");
extern "C" fn w_54b4c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[36]);
    unsafe { e_54b4c0(r, a) }
}
thunk!(t_54b4c0, w_54b4c0, "ret");
extern "C" fn w_54b5e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[37]);
    unsafe { e_54b5e0(r, a) }
}
thunk!(t_54b5e0, w_54b5e0, "ret 4");
extern "C" fn w_54b630(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[38]);
    unsafe { e_54b630(r, a) }
}
thunk!(t_54b630, w_54b630, "ret");
extern "C" fn w_54b9c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[39]);
    unsafe { e_54b9c0(r, a) }
}
thunk!(t_54b9c0, w_54b9c0, "ret");
extern "C" fn w_576ea0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[40]);
    unsafe { e_576ea0(r, a) }
}
thunk!(t_576ea0, w_576ea0, "ret 16");
extern "C" fn w_576ed0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[41]);
    unsafe { e_576ed0(r, a) }
}
thunk!(t_576ed0, w_576ed0, "ret 16");
extern "C" fn w_5772f0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[42]);
    unsafe { e_5772f0(r, a) }
}
thunk!(t_5772f0, w_5772f0, "ret 16");
extern "C" fn w_56d840(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[43]);
    unsafe { e_56d840(r, a) }
}
thunk!(t_56d840, w_56d840, "ret");
extern "C" fn w_5b40a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[44]);
    unsafe { e_5b40a0(r, a) }
}
thunk!(t_5b40a0, w_5b40a0, "ret");
extern "C" fn w_455530(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[45]);
    unsafe { e_455530(r, a) }
}
thunk!(t_455530, w_455530, "ret");
extern "C" fn w_4554c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[46]);
    unsafe { e_4554c0(r, a) }
}
thunk!(t_4554c0, w_4554c0, "ret");
extern "C" fn w_43fa90(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[47]);
    unsafe { e_43fa90(r, a) }
}
thunk!(t_43fa90, w_43fa90, "ret");
extern "C" fn w_6255a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[48]);
    unsafe { e_6255a0(r, a) }
}
thunk!(t_6255a0, w_6255a0, "ret");
extern "C" fn w_4a2980(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[49]);
    unsafe { e_4a2980(r, a) }
}
thunk!(t_4a2980, w_4a2980, "ret");
extern "C" fn w_4a33a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[50]);
    unsafe { e_4a33a0(r, a) }
}
thunk!(t_4a33a0, w_4a33a0, "ret");
extern "C" fn w_4a3540(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[51]);
    unsafe { e_4a3540(r, a) }
}
thunk!(t_4a3540, w_4a3540, "ret");
extern "C" fn w_b90da0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[52]);
    unsafe { e_b90da0(r, a) }
}
thunk!(t_b90da0, w_b90da0, "ret");
extern "C" fn w_b90e40(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[53]);
    unsafe { e_b90e40(r, a) }
}
thunk!(t_b90e40, w_b90e40, "ret");
extern "C" fn w_b90e60(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[54]);
    unsafe { e_b90e60(r, a) }
}
thunk!(t_b90e60, w_b90e60, "ret");
extern "C" fn w_d74600(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[55]);
    unsafe { e_d74600(r, a) }
}
thunk!(t_d74600, w_d74600, "ret");
extern "C" fn w_d74830(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[56]);
    unsafe { e_d74830(r, a) }
}
thunk!(t_d74830, w_d74830, "ret");
extern "C" fn w_d74990(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[57]);
    unsafe { e_d74990(r, a) }
}
thunk!(t_d74990, w_d74990, "ret");
extern "C" fn w_d74a10(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[58]);
    unsafe { e_d74a10(r, a) }
}
thunk!(t_d74a10, w_d74a10, "ret");
extern "C" fn w_d74a80(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[59]);
    unsafe { e_d74a80(r, a) }
}
thunk!(t_d74a80, w_d74a80, "ret");
extern "C" fn w_d74ae0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[60]);
    unsafe { e_d74ae0(r, a) }
}
thunk!(t_d74ae0, w_d74ae0, "ret");
extern "C" fn w_d74ba0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[61]);
    unsafe { e_d74ba0(r, a) }
}
thunk!(t_d74ba0, w_d74ba0, "ret");
extern "C" fn w_d74be0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[62]);
    unsafe { e_d74be0(r, a) }
}
thunk!(t_d74be0, w_d74be0, "ret");
extern "C" fn w_597d90(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[63]);
    unsafe { e_597d90(r, a) }
}
thunk!(t_597d90, w_597d90, "ret 16");
extern "C" fn w_5980c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[64]);
    unsafe { e_5980c0(r, a) }
}
thunk!(t_5980c0, w_5980c0, "ret 4");
extern "C" fn w_58d150(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[65]);
    unsafe { e_58d150(r, a) }
}
thunk!(t_58d150, w_58d150, "ret 16");
extern "C" fn w_583dd0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[66]);
    unsafe { e_583dd0(r, a) }
}
thunk!(t_583dd0, w_583dd0, "ret 4");
extern "C" fn w_582da0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[67]);
    unsafe { e_582da0(r, a) }
}
thunk!(t_582da0, w_582da0, "ret 4");
extern "C" fn w_58d170(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[68]);
    unsafe { e_58d170(r, a) }
}
thunk!(t_58d170, w_58d170, "ret 16");
extern "C" fn w_55f5e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[69]);
    unsafe { e_55f5e0(r, a) }
}
thunk!(t_55f5e0, w_55f5e0, "ret");
extern "C" fn w_cecb80(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[70]);
    unsafe { e_cecb80(r, a) }
}
thunk!(t_cecb80, w_cecb80, "ret");
extern "C" fn w_5c4aa0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[71]);
    unsafe { e_5c4aa0(r, a) }
}
thunk!(t_5c4aa0, w_5c4aa0, "ret 24");
extern "C" fn w_5c4af0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[72]);
    unsafe { e_5c4af0(r, a) }
}
thunk!(t_5c4af0, w_5c4af0, "ret 16");
extern "C" fn w_58d950(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[73]);
    unsafe { e_58d950(r, a) }
}
thunk!(t_58d950, w_58d950, "ret");
extern "C" fn w_5c5c80(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[74]);
    unsafe { e_5c5c80(r, a) }
}
thunk!(t_5c5c80, w_5c5c80, "ret 24");
extern "C" fn w_578010(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[75]);
    unsafe { e_578010(r, a) }
}
thunk!(t_578010, w_578010, "ret");
extern "C" fn w_6ef620(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[76]);
    unsafe { e_6ef620(r, a) }
}
thunk!(t_6ef620, w_6ef620, "ret");
extern "C" fn w_6ef9c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[77]);
    unsafe { e_6ef9c0(r, a) }
}
thunk!(t_6ef9c0, w_6ef9c0, "ret");
extern "C" fn w_5d1340(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[78]);
    unsafe { e_5d1340(r, a) }
}
thunk!(t_5d1340, w_5d1340, "ret 24");
extern "C" fn w_43a5c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[79]);
    unsafe { e_43a5c0(r, a) }
}
thunk!(t_43a5c0, w_43a5c0, "ret");
extern "C" fn w_58e330(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[80]);
    unsafe { e_58e330(r, a) }
}
thunk!(t_58e330, w_58e330, "ret 16");
extern "C" fn w_597c80(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[81]);
    unsafe { e_597c80(r, a) }
}
thunk!(t_597c80, w_597c80, "ret 20");
extern "C" fn w_58c490(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[82]);
    unsafe { e_58c490(r, a) }
}
thunk!(t_58c490, w_58c490, "ret 4");
extern "C" fn w_580380(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[83]);
    unsafe { e_580380(r, a) }
}
thunk!(t_580380, w_580380, "ret");
extern "C" fn w_598050(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[84]);
    unsafe { e_598050(r, a) }
}
thunk!(t_598050, w_598050, "ret");
extern "C" fn w_5c6e30(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[85]);
    unsafe { e_5c6e30(r, a) }
}
thunk!(t_5c6e30, w_5c6e30, "ret 20");
extern "C" fn w_5d5ff0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[86]);
    unsafe { e_5d5ff0(r, a) }
}
thunk!(t_5d5ff0, w_5d5ff0, "ret 24");
extern "C" fn w_58ff40(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[87]);
    unsafe { e_58ff40(r, a) }
}
thunk!(t_58ff40, w_58ff40, "ret");
extern "C" fn w_6678c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[88]);
    unsafe { e_6678c0(r, a) }
}
thunk!(t_6678c0, w_6678c0, "ret");
extern "C" fn w_574f70(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[89]);
    unsafe { e_574f70(r, a) }
}
thunk!(t_574f70, w_574f70, "ret");
extern "C" fn w_57b630(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[90]);
    unsafe { e_57b630(r, a) }
}
thunk!(t_57b630, w_57b630, "ret");
extern "C" fn w_582ab0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[91]);
    unsafe { e_582ab0(r, a) }
}
thunk!(t_582ab0, w_582ab0, "ret");
extern "C" fn w_57d430(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[92]);
    unsafe { e_57d430(r, a) }
}
thunk!(t_57d430, w_57d430, "ret");
extern "C" fn w_5ce220(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[93]);
    unsafe { e_5ce220(r, a) }
}
thunk!(t_5ce220, w_5ce220, "ret");
extern "C" fn w_5d0330(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[94]);
    unsafe { e_5d0330(r, a) }
}
thunk!(t_5d0330, w_5d0330, "ret");
extern "C" fn w_d74890(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[95]);
    unsafe { e_d74890(r, a) }
}
thunk!(t_d74890, w_d74890, "ret");
extern "C" fn w_d74910(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[96]);
    unsafe { e_d74910(r, a) }
}
thunk!(t_d74910, w_d74910, "ret");
const B_574E70: [u8; 5] = [0x66, 0x8B, 0x41, 0x18, 0xC3];
const B_574EA0: [u8; 28] = [0x8B, 0x44, 0x24, 0x04, 0x3B, 0x41, 0x08, 0x7C, 0x0E, 0x80, 0x79, 0x1A, 0x00, 0x75, 0x08, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00, 0x33, 0xC0, 0xC2, 0x04, 0x00];
const B_574EC0: [u8; 46] = [0x51, 0x56, 0xB8, 0xF8, 0x30, 0xEC, 0x00, 0x8B, 0xF1, 0xE8, 0x62, 0x7F, 0x66, 0x00, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x46, 0x0C, 0x5E, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x07, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x59, 0xC3, 0x33, 0xC0, 0x59, 0xC3];
const B_574FC0: [u8; 5] = [0xC6, 0x41, 0x1A, 0x00, 0xC3];
const B_578060: [u8; 13] = [0x32, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0xC3];
const B_574FE0: [u8; 28] = [0x32, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x81, 0xE8, 0x00, 0x00, 0x00, 0x88, 0x81, 0xA8, 0x00, 0x00, 0x00, 0xC3];
const B_575020: [u8; 22] = [0x32, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x81, 0xFC, 0x00, 0x00, 0x00, 0xC3];
const B_575040: [u8; 25] = [0x33, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x41, 0x5E, 0x88, 0x41, 0x5C, 0x89, 0x41, 0x60, 0xC3];
const B_575060: [u8; 22] = [0x32, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x81, 0x98, 0x00, 0x00, 0x00, 0xC3];
const B_5750B0: [u8; 22] = [0x32, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x81, 0xEC, 0x00, 0x00, 0x00, 0xC3];
const B_5750F0: [u8; 22] = [0x32, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x81, 0x00, 0x01, 0x00, 0x00, 0xC3];
const B_575130: [u8; 22] = [0x32, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x81, 0x09, 0x01, 0x00, 0x00, 0xC3];
const B_575170: [u8; 22] = [0x32, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x81, 0x75, 0x01, 0x00, 0x00, 0xC3];
const B_5751B0: [u8; 22] = [0x32, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x81, 0xF4, 0x01, 0x00, 0x00, 0xC3];
const B_5751F0: [u8; 22] = [0x32, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x81, 0xF9, 0x05, 0x00, 0x00, 0xC3];
const B_575230: [u8; 22] = [0x32, 0xC0, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x81, 0xB1, 0x02, 0x00, 0x00, 0xC3];
const B_567110: [u8; 7] = [0x8B, 0x81, 0x34, 0x02, 0x00, 0x00, 0xC3];
const B_567730: [u8; 7] = [0x8A, 0x81, 0x30, 0x02, 0x00, 0x00, 0xC3];
const B_56C4B0: [u8; 6] = [0x8B, 0x41, 0x08, 0xC2, 0x04, 0x00];
const B_5BC260: [u8; 7] = [0x8B, 0x81, 0x9C, 0x00, 0x00, 0x00, 0xC3];
const B_5BC270: [u8; 18] = [0x8B, 0x41, 0x20, 0x8B, 0x80, 0x80, 0x00, 0x00, 0x00, 0xC1, 0xE8, 0x03, 0xF7, 0xD0, 0x83, 0xE0, 0x01, 0xC3];
const B_5BC290: [u8; 9] = [0x8B, 0x41, 0x20, 0x05, 0xD4, 0x00, 0x00, 0x00, 0xC3];
const B_5B3EB0: [u8; 5] = [0xE9, 0xFB, 0xF6, 0xFF, 0xFF];
const B_5CFF70: [u8; 12] = [0xC6, 0x05, 0x23, 0x96, 0x52, 0x02, 0x00, 0xE9, 0x04, 0x57, 0xFF, 0xFF];
const B_5D1ED0: [u8; 12] = [0xC6, 0x05, 0x23, 0x96, 0x52, 0x02, 0x00, 0xE9, 0xA4, 0x37, 0xFF, 0xFF];
const B_5BCAD0: [u8; 19] = [0x83, 0x79, 0x48, 0x00, 0x74, 0x0A, 0x8B, 0x49, 0x48, 0x8B, 0x01, 0x8B, 0x40, 0x14, 0xFF, 0xE0, 0xC2, 0x10, 0x00];
const B_4A4A10: [u8; 33] = [0x8B, 0x51, 0x08, 0x8B, 0x44, 0x24, 0x04, 0x3B, 0x50, 0x08, 0x75, 0x10, 0x8B, 0x49, 0x0C, 0x3B, 0x48, 0x0C, 0x75, 0x08, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00, 0x33, 0xC0, 0xC2, 0x04, 0x00];
const B_4BCFE0: [u8; 10] = [0x8B, 0x81, 0xBC, 0x00, 0x00, 0x00, 0x8B, 0x40, 0x04, 0xC3];
const B_5223A0: [u8; 72] = [0x56, 0x8B, 0xF1, 0xC7, 0x06, 0x94, 0x1B, 0xDE, 0x00, 0xC7, 0x46, 0x3C, 0x00, 0x00, 0x00, 0x00, 0xE8, 0x8B, 0xE8, 0x6D, 0x00, 0xF6, 0x44, 0x24, 0x08, 0x01, 0x74, 0x26, 0xA0, 0xF7, 0x7B, 0x52, 0x02, 0x3C, 0x01, 0x74, 0x1D, 0x68, 0xE4, 0xAD, 0x47, 0x03, 0xFF, 0x15, 0xCC, 0x80, 0xDB, 0x00, 0x8B, 0xC6, 0xE8, 0x99, 0xC4, 0x7B, 0x00, 0x68, 0xE4, 0xAD, 0x47, 0x03, 0xFF, 0x15, 0xD0, 0x80, 0xDB, 0x00, 0x8B, 0xC6, 0x5E, 0xC2, 0x04, 0x00];
const B_522400: [u8; 5] = [0x32, 0xC0, 0xC2, 0x08, 0x00];
const B_532370: [u8; 35] = [0xA1, 0xAC, 0x88, 0xE9, 0x00, 0xD9, 0x05, 0x5C, 0x72, 0xE8, 0x00, 0x8B, 0xD0, 0xD9, 0x59, 0x08, 0x83, 0xC0, 0x01, 0xA3, 0xAC, 0x88, 0xE9, 0x00, 0x89, 0x51, 0x04, 0xC7, 0x41, 0x0C, 0x00, 0x00, 0x00, 0x00, 0xC3];
const B_5323C0: [u8; 66] = [0xA1, 0xAC, 0x88, 0xE9, 0x00, 0xD9, 0x05, 0x5C, 0x72, 0xE8, 0x00, 0xD9, 0x59, 0x08, 0xC7, 0x41, 0x10, 0x00, 0x00, 0x00, 0x00, 0xD9, 0xEE, 0x8B, 0xD0, 0x89, 0x51, 0x04, 0xD9, 0x51, 0x14, 0xD9, 0x51, 0x18, 0x83, 0xC0, 0x01, 0xD9, 0x51, 0x1C, 0xA3, 0xAC, 0x88, 0xE9, 0x00, 0xD9, 0x51, 0x20, 0xD9, 0x51, 0x24, 0xD9, 0x59, 0x28, 0xC6, 0x41, 0x2C, 0x01, 0xC7, 0x41, 0x0C, 0x02, 0x00, 0x00, 0x00, 0xC3];
const B_532560: [u8; 53] = [0xA1, 0xAC, 0x88, 0xE9, 0x00, 0xD9, 0x05, 0x5C, 0x72, 0xE8, 0x00, 0xD9, 0x59, 0x08, 0x8B, 0xD0, 0xD9, 0xEE, 0x89, 0x51, 0x04, 0xD9, 0x51, 0x10, 0x83, 0xC0, 0x01, 0xD9, 0x51, 0x14, 0xA3, 0xAC, 0x88, 0xE9, 0x00, 0xD9, 0x59, 0x18, 0xC7, 0x41, 0x0C, 0x01, 0x00, 0x00, 0x00, 0xC7, 0x41, 0x1C, 0x02, 0x00, 0x00, 0x00, 0xC3];
const B_53F680: [u8; 37] = [0x8B, 0x49, 0x08, 0x85, 0xC9, 0x75, 0x0D, 0x83, 0xC8, 0xFF, 0x6B, 0xC0, 0x68, 0x8B, 0x80, 0xC0, 0x66, 0x79, 0x02, 0xC3, 0x8B, 0x01, 0x8B, 0x50, 0x04, 0xFF, 0xD2, 0x6B, 0xC0, 0x68, 0x8B, 0x80, 0xC0, 0x66, 0x79, 0x02, 0xC3];
const B_53F610: [u8; 17] = [0x8B, 0x49, 0x10, 0x85, 0xC9, 0x74, 0x07, 0x8B, 0x01, 0x8B, 0x40, 0x50, 0xFF, 0xE0, 0xC2, 0x0C, 0x00];
const B_54B470: [u8; 80] = [0x83, 0x3D, 0xE4, 0xC7, 0x40, 0x01, 0x00, 0x75, 0x42, 0x83, 0x3D, 0x8C, 0x92, 0x40, 0x01, 0x00, 0x75, 0x39, 0x8B, 0x54, 0x24, 0x04, 0x8B, 0x82, 0x78, 0x11, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x09, 0x83, 0xB8, 0xB8, 0x00, 0x00, 0x00, 0x00, 0x75, 0x22, 0xE8, 0x72, 0x32, 0x44, 0x00, 0x3B, 0xC2, 0x75, 0x19, 0xE8, 0x49, 0xA1, 0x43, 0x00, 0x84, 0xC0, 0x75, 0x10, 0x8B, 0xC2, 0xE8, 0x9E, 0x7A, 0x41, 0x00, 0x84, 0xC0, 0x75, 0x05, 0xB0, 0x01, 0xC2, 0x04, 0x00, 0x32, 0xC0, 0xC2, 0x04, 0x00];
const B_54B4C0: [u8; 158] = [0x8B, 0x51, 0x04, 0x85, 0xD2, 0x53, 0x56, 0x74, 0x1F, 0x8B, 0xC2, 0x25, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE0, 0x04, 0x8B, 0x80, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x0B, 0x39, 0x50, 0x44, 0x75, 0x06, 0x83, 0x78, 0x4C, 0x01, 0x74, 0x04, 0x33, 0xF6, 0xEB, 0x13, 0x33, 0xD2, 0x80, 0xB8, 0xCC, 0x03, 0x00, 0x00, 0x02, 0x0F, 0x95, 0xC2, 0x83, 0xEA, 0x01, 0x23, 0xD0, 0x8B, 0xF2, 0x8B, 0x41, 0x08, 0x8B, 0x48, 0x04, 0x8B, 0x49, 0x10, 0x8B, 0x11, 0x8B, 0x42, 0x34, 0xFF, 0xD0, 0x85, 0xF6, 0x8B, 0xD8, 0x74, 0x34, 0x57, 0x6A, 0x01, 0x8D, 0xBE, 0xF8, 0x00, 0x00, 0x00, 0x57, 0xE8, 0x3C, 0x5A, 0xEF, 0xFF, 0x6A, 0x01, 0x57, 0xE8, 0xB4, 0x61, 0xEF, 0xFF, 0x8B, 0xC6, 0xE8, 0xFD, 0x82, 0x45, 0x00, 0x6A, 0x00, 0x6A, 0x00, 0x56, 0xE8, 0x93, 0xC7, 0xEF, 0xFF, 0x83, 0xC4, 0x0C, 0x6A, 0x00, 0x57, 0xE8, 0x98, 0x61, 0xEF, 0xFF, 0x5F, 0x85, 0xDB, 0x74, 0x0E, 0x6A, 0x01, 0x81, 0xC3, 0xF8, 0x00, 0x00, 0x00, 0x53, 0xE8, 0x05, 0x5A, 0xEF, 0xFF, 0x5E, 0x5B, 0xC3];
const B_54B5E0: [u8; 80] = [0x56, 0x8B, 0x74, 0x24, 0x08, 0x56, 0xE8, 0x85, 0xFE, 0xFF, 0xFF, 0x84, 0xC0, 0x74, 0x3B, 0x8B, 0x86, 0xE4, 0x10, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x31, 0x8D, 0x70, 0x08, 0x8D, 0x44, 0x24, 0x08, 0x50, 0x8B, 0xCE, 0xC7, 0x44, 0x24, 0x0C, 0xA0, 0x01, 0x00, 0x00, 0xE8, 0x90, 0x04, 0x16, 0x00, 0x0F, 0xBF, 0xC0, 0x83, 0xF8, 0xFF, 0x74, 0x12, 0x8B, 0x0E, 0x0F, 0xB7, 0x04, 0x81, 0x66, 0x3D, 0xFF, 0xFF, 0x74, 0x06, 0xB0, 0x01, 0x5E, 0xC2, 0x04, 0x00, 0x32, 0xC0, 0x5E, 0xC2, 0x04, 0x00];
const B_54B630: [u8; 17] = [0x56, 0x8B, 0xF1, 0xE8, 0x88, 0xFE, 0xFF, 0xFF, 0xC7, 0x46, 0x0C, 0x00, 0x00, 0x00, 0x00, 0x5E, 0xC3];
const B_54B9C0: [u8; 17] = [0x56, 0x8B, 0xF1, 0xE8, 0xF8, 0xFA, 0xFF, 0xFF, 0xC7, 0x46, 0x0C, 0x00, 0x00, 0x00, 0x00, 0x5E, 0xC3];
const B_576EA0: [u8; 42] = [0x8B, 0x81, 0x8C, 0x00, 0x00, 0x00, 0x3B, 0x81, 0x88, 0x00, 0x00, 0x00, 0x7D, 0x19, 0x80, 0xB9, 0x90, 0x00, 0x00, 0x00, 0x00, 0x74, 0x10, 0x8B, 0xD0, 0x8B, 0x8C, 0x91, 0x50, 0x01, 0x00, 0x00, 0x8B, 0x01, 0x8B, 0x40, 0x28, 0xFF, 0xE0, 0xC2, 0x10, 0x00];
const B_576ED0: [u8; 42] = [0x8B, 0x81, 0x8C, 0x00, 0x00, 0x00, 0x3B, 0x81, 0x88, 0x00, 0x00, 0x00, 0x7D, 0x19, 0x80, 0xB9, 0x90, 0x00, 0x00, 0x00, 0x00, 0x74, 0x10, 0x8B, 0xD0, 0x8B, 0x8C, 0x91, 0x50, 0x01, 0x00, 0x00, 0x8B, 0x01, 0x8B, 0x40, 0x2C, 0xFF, 0xE0, 0xC2, 0x10, 0x00];
const B_5772F0: [u8; 42] = [0x8B, 0x81, 0x8C, 0x00, 0x00, 0x00, 0x3B, 0x81, 0x88, 0x00, 0x00, 0x00, 0x7D, 0x19, 0x80, 0xB9, 0x90, 0x00, 0x00, 0x00, 0x00, 0x74, 0x10, 0x8B, 0xD0, 0x8B, 0x8C, 0x91, 0x50, 0x01, 0x00, 0x00, 0x8B, 0x01, 0x8B, 0x40, 0x34, 0xFF, 0xE0, 0xC2, 0x10, 0x00];
const B_56D840: [u8; 29] = [0x56, 0x8B, 0xF1, 0x56, 0xE8, 0xF7, 0x01, 0x00, 0x00, 0x8B, 0xD6, 0xE8, 0x30, 0x01, 0x00, 0x00, 0xE8, 0xAB, 0x04, 0x00, 0x00, 0x56, 0xE8, 0xA5, 0xFA, 0xFF, 0xFF, 0x5E, 0xC3];
const B_5B40A0: [u8; 16] = [0x56, 0x8B, 0xF1, 0xE8, 0xE8, 0xF9, 0xFF, 0xFF, 0x56, 0xE8, 0xD2, 0xFE, 0xFF, 0xFF, 0x5E, 0xC3];
const B_455530: [u8; 30] = [0xF7, 0x80, 0xC8, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x00, 0x75, 0x0F, 0xE8, 0x2F, 0xEE, 0x56, 0x00, 0x84, 0xC0, 0x74, 0x06, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3, 0x33, 0xC0, 0xC3];
const B_4554C0: [u8; 39] = [0x51, 0x6A, 0x00, 0x6A, 0x01, 0x6A, 0x00, 0x8D, 0x86, 0xC4, 0x10, 0x00, 0x00, 0x50, 0xE8, 0x5D, 0x54, 0x10, 0x00, 0x68, 0x98, 0x00, 0x00, 0x00, 0x6A, 0x14, 0x56, 0xE8, 0xD0, 0x20, 0xFE, 0xFF, 0x83, 0xC4, 0x0C, 0xB0, 0x01, 0x59, 0xC3];
const B_43FA90: [u8; 28] = [0x6A, 0x00, 0x6A, 0x01, 0x6A, 0x01, 0x6A, 0xFF, 0x50, 0xC7, 0x80, 0x2C, 0x03, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xE8, 0xC8, 0xD0, 0x52, 0x00, 0x83, 0xC4, 0x14, 0xC3];
const B_6255A0: [u8; 122] = [0xA0, 0x5C, 0x3F, 0x7A, 0x02, 0x8B, 0x0D, 0x54, 0x3F, 0x7A, 0x02, 0xA2, 0x5D, 0x3F, 0x7A, 0x02, 0x0F, 0xB6, 0xC0, 0x51, 0x8B, 0x0D, 0x50, 0x3F, 0x7A, 0x02, 0x8D, 0x14, 0x80, 0xC6, 0x05, 0x5C, 0x3F, 0x7A, 0x02, 0x00, 0x8B, 0x04, 0x95, 0x50, 0x3F, 0x7A, 0x02, 0x50, 0x51, 0xE8, 0x7E, 0xB2, 0x67, 0x00, 0x8B, 0x15, 0x68, 0x3F, 0x7A, 0x02, 0xA1, 0x6C, 0x3F, 0x7A, 0x02, 0xD9, 0x05, 0x70, 0x3F, 0x7A, 0x02, 0x8B, 0x0D, 0x74, 0x3F, 0x7A, 0x02, 0xD9, 0x1D, 0x98, 0x3F, 0x7A, 0x02, 0x89, 0x15, 0x90, 0x3F, 0x7A, 0x02, 0x8B, 0x15, 0x78, 0x3F, 0x7A, 0x02, 0xA3, 0x94, 0x3F, 0x7A, 0x02, 0xA1, 0x7C, 0x3F, 0x7A, 0x02, 0x83, 0xC4, 0x0C, 0x89, 0x0D, 0x9C, 0x3F, 0x7A, 0x02, 0x89, 0x15, 0xA0, 0x3F, 0x7A, 0x02, 0xA3, 0xA4, 0x3F, 0x7A, 0x02, 0xC3];
const B_4A2980: [u8; 81] = [0x51, 0x83, 0x3D, 0x0C, 0x5B, 0x5F, 0x02, 0x00, 0xA1, 0x54, 0x6C, 0x52, 0x02, 0xA3, 0x10, 0x5B, 0x5F, 0x02, 0x75, 0x3B, 0x39, 0x05, 0xE8, 0x5A, 0x5F, 0x02, 0x74, 0x33, 0xD9, 0x05, 0x50, 0x1C, 0xDD, 0x00, 0x83, 0x25, 0xE8, 0x5B, 0x5F, 0x02, 0xFD, 0x51, 0xD9, 0x1C, 0x24, 0xA3, 0xE8, 0x5A, 0x5F, 0x02, 0xE8, 0x39, 0x0A, 0x00, 0x00, 0xA1, 0xE8, 0x5A, 0x5F, 0x02, 0x8D, 0x04, 0x80, 0x8B, 0x04, 0x85, 0x50, 0x52, 0xDD, 0x00, 0x83, 0xC4, 0x04, 0x85, 0xC0, 0x74, 0x02, 0xFF, 0xD0, 0x59, 0xC3];
const B_4A33A0: [u8; 79] = [0x8B, 0x54, 0x24, 0x04, 0x53, 0x8B, 0x5C, 0x24, 0x10, 0x55, 0x8B, 0x6C, 0x24, 0x10, 0x56, 0x8B, 0x35, 0xE0, 0x3A, 0xF5, 0x00, 0x83, 0xEE, 0x00, 0x74, 0x1D, 0x83, 0xEE, 0x01, 0x75, 0x2C, 0xD9, 0x44, 0x24, 0x1C, 0x51, 0xD9, 0x1C, 0x24, 0x57, 0x53, 0x55, 0x52, 0xE8, 0x70, 0xFD, 0xFF, 0xFF, 0x83, 0xC4, 0x14, 0x5E, 0x5D, 0x5B, 0xC3, 0xD9, 0x44, 0x24, 0x1C, 0x51, 0xD9, 0x1C, 0x24, 0x57, 0x53, 0x55, 0x50, 0xE8, 0xB8, 0xFA, 0xFF, 0xFF, 0x83, 0xC4, 0x14, 0x5E, 0x5D, 0x5B, 0xC3];
const B_4A3540: [u8; 87] = [0x57, 0x33, 0xFF, 0x39, 0x3D, 0xE4, 0x3A, 0xF5, 0x00, 0x7E, 0x4A, 0x56, 0xBE, 0xE8, 0x3A, 0xF5, 0x00, 0x8B, 0x04, 0xFD, 0xEC, 0x3A, 0xF5, 0x00, 0x8B, 0x0E, 0x50, 0xFF, 0xD1, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0xA1, 0xE4, 0x3A, 0xF5, 0x00, 0x74, 0x21, 0x8B, 0x14, 0xC5, 0xE0, 0x3A, 0xF5, 0x00, 0x83, 0xE8, 0x01, 0x89, 0x16, 0x8B, 0x0C, 0xC5, 0xEC, 0x3A, 0xF5, 0x00, 0x89, 0x4E, 0x04, 0x83, 0xEF, 0x01, 0xA3, 0xE4, 0x3A, 0xF5, 0x00, 0x83, 0xEE, 0x08, 0x83, 0xC7, 0x01, 0x83, 0xC6, 0x08, 0x3B, 0xF8, 0x7C, 0xBD, 0x5E, 0x5F, 0xC3];
const B_B90DA0: [u8; 152] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x51, 0x53, 0x56, 0x8B, 0x75, 0x08, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0x57, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x01, 0x7C, 0x05, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xF7, 0xD8, 0x8B, 0xCE, 0xE8, 0x87, 0xB4, 0x14, 0x00, 0xE8, 0xA8, 0xF3, 0x20, 0x00, 0x8B, 0x0D, 0x50, 0xA2, 0x52, 0x02, 0x8B, 0xD8, 0x8B, 0x01, 0x8B, 0x50, 0x30, 0xFF, 0xD2, 0x8B, 0x0D, 0x50, 0xA2, 0x52, 0x02, 0x89, 0x44, 0x24, 0x0C, 0x8B, 0x01, 0x8B, 0x50, 0x1C, 0x6A, 0x00, 0x68, 0x00, 0x20, 0x00, 0x00, 0xFF, 0xD2, 0x53, 0x8B, 0xF8, 0xE8, 0x93, 0x0C, 0x08, 0x00, 0x83, 0xC4, 0x04, 0x8B, 0xC8, 0x68, 0x00, 0x20, 0x00, 0x00, 0x8B, 0xC7, 0xE8, 0xE2, 0x17, 0x00, 0x00, 0x83, 0xC4, 0x04, 0x57, 0xE8, 0xD9, 0xBC, 0x14, 0x00, 0x8B, 0x0D, 0x50, 0xA2, 0x52, 0x02, 0x8B, 0x01, 0x8B, 0x54, 0x24, 0x10, 0x8B, 0x40, 0x34, 0x83, 0xC4, 0x04, 0x52, 0xFF, 0xD0, 0x5F, 0x5E, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5B, 0x8B, 0xE5, 0x5D, 0xC3];
const B_B90E40: [u8; 17] = [0x80, 0x3D, 0x48, 0xAB, 0x12, 0x02, 0x00, 0x75, 0x05, 0xE8, 0xF2, 0xD0, 0xBC, 0xFF, 0x33, 0xC0, 0xC3];
const B_B90E60: [u8; 17] = [0x80, 0x3D, 0x08, 0xAC, 0x12, 0x02, 0x00, 0x75, 0x05, 0xE8, 0x22, 0xCE, 0xBC, 0xFF, 0x33, 0xC0, 0xC3];
const B_D74600: [u8; 89] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x83, 0xEC, 0x08, 0x56, 0x8B, 0x75, 0x08, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0x57, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x01, 0x7C, 0x05, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xF7, 0xD8, 0x8B, 0xCE, 0xE8, 0x26, 0x7C, 0xF6, 0xFF, 0xD9, 0x5C, 0x24, 0x0C, 0x8B, 0x7E, 0x08, 0xD9, 0x44, 0x24, 0x0C, 0x51, 0xD9, 0x1C, 0x24, 0xC7, 0x07, 0x03, 0x00, 0x00, 0x00, 0xE8, 0xDC, 0xA3, 0x69, 0xFF, 0xDD, 0x5F, 0x08, 0x83, 0xC4, 0x04, 0x83, 0x46, 0x08, 0x10, 0x5F, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0x8B, 0xE5, 0x5D, 0xC3];
const B_D74830: [u8; 89] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x83, 0xEC, 0x08, 0x56, 0x8B, 0x75, 0x08, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0x57, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x01, 0x7C, 0x05, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xF7, 0xD8, 0x8B, 0xCE, 0xE8, 0xF6, 0x79, 0xF6, 0xFF, 0xD9, 0x5C, 0x24, 0x0C, 0x8B, 0x7E, 0x08, 0xD9, 0x44, 0x24, 0x0C, 0x51, 0xD9, 0x1C, 0x24, 0xC7, 0x07, 0x03, 0x00, 0x00, 0x00, 0xE8, 0xAC, 0x6F, 0x69, 0xFF, 0xDD, 0x5F, 0x08, 0x83, 0xC4, 0x04, 0x83, 0x46, 0x08, 0x10, 0x5F, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0x8B, 0xE5, 0x5D, 0xC3];
const B_D74990: [u8; 114] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x51, 0x53, 0x56, 0x8B, 0x75, 0x08, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0x57, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x02, 0x8B, 0xF8, 0x7C, 0x05, 0xBF, 0x02, 0x00, 0x00, 0x00, 0x8B, 0xC7, 0xF7, 0xD8, 0x8B, 0xCE, 0xE8, 0x93, 0x78, 0xF6, 0xFF, 0xE8, 0xB4, 0xB7, 0x02, 0x00, 0x8B, 0xD8, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x2B, 0xC7, 0x8B, 0xCE, 0xE8, 0x7E, 0x78, 0xF6, 0xFF, 0xE8, 0x9F, 0xB7, 0x02, 0x00, 0x8B, 0xF8, 0x8B, 0xC3, 0x99, 0xF7, 0xFF, 0x8B, 0x4E, 0x08, 0x5F, 0xC7, 0x01, 0x03, 0x00, 0x00, 0x00, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x89, 0x54, 0x24, 0x08, 0xDB, 0x44, 0x24, 0x08, 0xDD, 0x59, 0x08, 0x83, 0x46, 0x08, 0x10, 0x5E, 0x5B, 0x8B, 0xE5, 0x5D, 0xC3];
const B_D74A10: [u8; 98] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x51, 0x56, 0x8B, 0x75, 0x08, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x01, 0x7C, 0x05, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xF7, 0xD8, 0x8B, 0xCE, 0xE8, 0x19, 0x78, 0xF6, 0xFF, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x04, 0x51, 0xD9, 0x1C, 0x24, 0xE8, 0x88, 0xC8, 0x71, 0xFF, 0x83, 0xC4, 0x04, 0xE8, 0xF0, 0xB6, 0x02, 0x00, 0x89, 0x44, 0x24, 0x04, 0x8B, 0x46, 0x08, 0xDB, 0x44, 0x24, 0x04, 0xC7, 0x00, 0x03, 0x00, 0x00, 0x00, 0xDD, 0x58, 0x08, 0x83, 0x46, 0x08, 0x10, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0x8B, 0xE5, 0x5D, 0xC3];
const B_D74A80: [u8; 89] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x83, 0xEC, 0x08, 0x56, 0x8B, 0x75, 0x08, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0x57, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x01, 0x7C, 0x05, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xF7, 0xD8, 0x8B, 0xCE, 0xE8, 0xA6, 0x77, 0xF6, 0xFF, 0xD9, 0x5C, 0x24, 0x0C, 0x8B, 0x7E, 0x08, 0xD9, 0x44, 0x24, 0x0C, 0x51, 0xD9, 0x1C, 0x24, 0xC7, 0x07, 0x03, 0x00, 0x00, 0x00, 0xE8, 0x6C, 0xA4, 0x6B, 0xFF, 0xDD, 0x5F, 0x08, 0x83, 0xC4, 0x04, 0x83, 0x46, 0x08, 0x10, 0x5F, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0x8B, 0xE5, 0x5D, 0xC3];
const B_D74AE0: [u8; 83] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x51, 0x56, 0x8B, 0x75, 0x08, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x01, 0x7C, 0x05, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xF7, 0xD8, 0x8B, 0xCE, 0xE8, 0x49, 0x77, 0xF6, 0xFF, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x04, 0x8B, 0x46, 0x08, 0xD9, 0xE1, 0xC7, 0x00, 0x03, 0x00, 0x00, 0x00, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x04, 0xDD, 0x58, 0x08, 0x83, 0x46, 0x08, 0x10, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0x8B, 0xE5, 0x5D, 0xC3];
const B_D74BA0: [u8; 57] = [0x56, 0x57, 0x8B, 0x7C, 0x24, 0x0C, 0x8B, 0x47, 0x08, 0x2B, 0x47, 0x0C, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x02, 0x8B, 0xF0, 0x7C, 0x05, 0xBE, 0x02, 0x00, 0x00, 0x00, 0x8B, 0xC6, 0xF7, 0xD8, 0x8B, 0xCF, 0xE8, 0xBA, 0x7E, 0xF6, 0xFF, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x2B, 0xC6, 0x8B, 0xCF, 0xE8, 0xAC, 0x7E, 0xF6, 0xFF, 0x5F, 0x33, 0xC0, 0x5E, 0xC3];
const B_D74BE0: [u8; 19] = [0x51, 0x56, 0x8B, 0x74, 0x24, 0x0C, 0x6A, 0x00, 0xE8, 0xD3, 0x5E, 0xF6, 0xFF, 0x83, 0xC4, 0x04, 0x5E, 0x59, 0xC3];
const B_597D90: [u8; 22] = [0x83, 0xB9, 0xB8, 0x00, 0x00, 0x00, 0x01, 0x75, 0x0A, 0x8B, 0x44, 0x24, 0x04, 0x51, 0xE8, 0x3D, 0xE5, 0xFF, 0xFF, 0xC2, 0x10, 0x00];
const B_5980C0: [u8; 23] = [0xA1, 0x14, 0x7B, 0x52, 0x02, 0x85, 0xC0, 0x74, 0x0B, 0x8B, 0x80, 0xB4, 0x01, 0x00, 0x00, 0xE8, 0x0C, 0xB5, 0xFA, 0xFF, 0xC2, 0x04, 0x00];
const B_58D150: [u8; 31] = [0x56, 0x8B, 0x74, 0x24, 0x08, 0x85, 0xF6, 0x74, 0x12, 0x8B, 0x86, 0xC0, 0x00, 0x00, 0x00, 0xC1, 0xE8, 0x0A, 0x24, 0x01, 0x75, 0x05, 0xE8, 0x15, 0x13, 0x00, 0x00, 0x5E, 0xC2, 0x10, 0x00];
const B_583DD0: [u8; 34] = [0x8B, 0x44, 0x24, 0x04, 0x3B, 0x41, 0x08, 0x7C, 0x14, 0x80, 0x79, 0x1A, 0x00, 0x75, 0x0E, 0x80, 0xB9, 0xBC, 0x00, 0x00, 0x00, 0x00, 0x74, 0x05, 0xB0, 0x01, 0xC2, 0x04, 0x00, 0x32, 0xC0, 0xC2, 0x04, 0x00];
const B_582DA0: [u8; 37] = [0x8B, 0x44, 0x24, 0x04, 0x3B, 0x41, 0x08, 0x7C, 0x17, 0x80, 0x79, 0x1A, 0x00, 0x75, 0x11, 0x80, 0xB9, 0xA8, 0x00, 0x00, 0x00, 0x00, 0x74, 0x08, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00, 0x33, 0xC0, 0xC2, 0x04, 0x00];
const B_58D170: [u8; 46] = [0x57, 0x8B, 0x7C, 0x24, 0x08, 0x85, 0xFF, 0x74, 0x21, 0x8B, 0x87, 0x48, 0x8F, 0x00, 0x00, 0xA9, 0x00, 0x02, 0x00, 0x00, 0x75, 0x14, 0x0D, 0x00, 0x02, 0x00, 0x00, 0x89, 0x87, 0x48, 0x8F, 0x00, 0x00, 0x8B, 0x44, 0x24, 0x0C, 0xE8, 0x26, 0x12, 0x00, 0x00, 0x5F, 0xC2, 0x10, 0x00];
const B_55F5E0: [u8; 62] = [0x56, 0x33, 0xF6, 0x8B, 0x04, 0xB5, 0x58, 0x86, 0xE9, 0x00, 0x50, 0x57, 0xE8, 0x3F, 0x9A, 0x73, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x22, 0x8B, 0x0C, 0xB5, 0x68, 0x86, 0xE9, 0x00, 0x51, 0x57, 0xE8, 0x2A, 0x9A, 0x73, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x0D, 0x83, 0xC6, 0x01, 0x83, 0xFE, 0x04, 0x7C, 0xCE, 0x83, 0xC8, 0xFF, 0x5E, 0xC3, 0x8B, 0xC6, 0x5E, 0xC3];
const B_CECB80: [u8; 63] = [0x85, 0xC9, 0x7C, 0x29, 0xB8, 0x85, 0x91, 0x76, 0xAC, 0xF7, 0xE9, 0x03, 0xD1, 0xC1, 0xFA, 0x07, 0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x69, 0xC0, 0xBE, 0x00, 0x00, 0x00, 0x2B, 0xC8, 0x69, 0xC9, 0xE8, 0x05, 0x00, 0x00, 0x81, 0xC1, 0x40, 0xD2, 0x40, 0x03, 0x75, 0x03, 0x32, 0xC0, 0xC3, 0x8B, 0x44, 0x24, 0x08, 0x51, 0x8B, 0x4C, 0x24, 0x08, 0xE8, 0xB2, 0x9E, 0xFF, 0xFF, 0xC3];
const B_5C4AA0: [u8; 71] = [0x8B, 0x4C, 0x24, 0x08, 0x85, 0xC9, 0x74, 0x3C, 0x8B, 0x44, 0x24, 0x04, 0x85, 0xC0, 0x74, 0x34, 0xBA, 0x01, 0x00, 0x00, 0x00, 0x39, 0x50, 0x4C, 0x75, 0x14, 0x38, 0x90, 0xCC, 0x03, 0x00, 0x00, 0x75, 0x0C, 0x8B, 0x49, 0x44, 0x89, 0x88, 0xF0, 0x0A, 0x00, 0x00, 0xC2, 0x18, 0x00, 0x39, 0x51, 0x4C, 0x75, 0x11, 0x38, 0x91, 0xCC, 0x03, 0x00, 0x00, 0x75, 0x09, 0x8B, 0x50, 0x44, 0x89, 0x91, 0xF0, 0x0A, 0x00, 0x00, 0xC2, 0x18, 0x00];
const B_5C4AF0: [u8; 71] = [0x51, 0x56, 0x8B, 0x74, 0x24, 0x0C, 0x57, 0x8D, 0x44, 0x24, 0x08, 0x50, 0x56, 0x8B, 0xF9, 0xC7, 0x44, 0x24, 0x10, 0x00, 0x00, 0x00, 0x00, 0xE8, 0xF4, 0xEA, 0xFF, 0xFF, 0x84, 0xC0, 0x74, 0x21, 0x80, 0xBE, 0xCC, 0x03, 0x00, 0x00, 0x02, 0x75, 0x18, 0x8B, 0xB6, 0x78, 0x11, 0x00, 0x00, 0x85, 0xF6, 0x74, 0x0E, 0xE8, 0x28, 0x0A, 0x00, 0x00, 0x8B, 0x4C, 0x24, 0x08, 0xC6, 0x44, 0x39, 0x78, 0x00, 0x5F, 0x5E, 0x59, 0xC2, 0x10, 0x00];
const B_58D950: [u8; 72] = [0x56, 0x57, 0xE8, 0x49, 0x09, 0xFB, 0xFF, 0x8B, 0x3D, 0xD4, 0x03, 0x17, 0x02, 0xE8, 0x6E, 0xA2, 0x44, 0x00, 0x8B, 0x7F, 0x44, 0x6A, 0x01, 0x8B, 0xF0, 0xE8, 0x42, 0xF5, 0x3F, 0x00, 0x83, 0xC4, 0x04, 0x85, 0xF6, 0x74, 0x0D, 0x8B, 0x7E, 0x44, 0x6A, 0x01, 0xE8, 0x31, 0xF5, 0x3F, 0x00, 0x83, 0xC4, 0x04, 0xD9, 0x05, 0x98, 0x79, 0xE8, 0x00, 0x5F, 0xD9, 0x1D, 0xF0, 0x88, 0xE8, 0x00, 0xC6, 0x05, 0x23, 0x96, 0x52, 0x02, 0x00, 0x5E, 0xC3];
const B_5C5C80: [u8; 73] = [0x56, 0x8B, 0xF1, 0x80, 0xBE, 0x08, 0x01, 0x00, 0x00, 0x00, 0x75, 0x39, 0x8B, 0x44, 0x24, 0x0C, 0x85, 0xC0, 0x74, 0x31, 0x57, 0x8B, 0x7C, 0x24, 0x0C, 0x85, 0xFF, 0x74, 0x27, 0x83, 0x78, 0x4C, 0x01, 0x75, 0x21, 0x80, 0xB8, 0xCC, 0x03, 0x00, 0x00, 0x01, 0x75, 0x18, 0x8B, 0x8E, 0xF8, 0x00, 0x00, 0x00, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0xFF, 0xD2, 0x3B, 0xF8, 0x75, 0x07, 0xC6, 0x86, 0x08, 0x01, 0x00, 0x00, 0x01, 0x5F, 0x5E, 0xC2, 0x18, 0x00];
const B_578010: [u8; 73] = [0x51, 0x56, 0x8B, 0xF1, 0x80, 0x7E, 0x1B, 0x00, 0x57, 0x75, 0x38, 0xA1, 0x88, 0x8E, 0x40, 0x01, 0x85, 0xC0, 0x8B, 0xF8, 0x74, 0x2D, 0xB8, 0x04, 0x00, 0x00, 0x00, 0x39, 0x05, 0x44, 0xB2, 0x7D, 0x02, 0x75, 0x20, 0x39, 0x05, 0x24, 0xB9, 0x7D, 0x02, 0x75, 0x18, 0x8B, 0x06, 0x8B, 0x10, 0xFF, 0xD2, 0x83, 0xF8, 0xFF, 0x74, 0x09, 0x6A, 0x01, 0x50, 0x57, 0xE8, 0x11, 0xD8, 0xFF, 0xFF, 0xC6, 0x46, 0x1B, 0x01, 0x5F, 0x32, 0xC0, 0x5E, 0x59, 0xC3];
const B_6EF620: [u8; 77] = [0x53, 0x8B, 0x5C, 0x24, 0x0C, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x56, 0x57, 0x33, 0xF6, 0x8D, 0x7D, 0x04, 0x8B, 0x0F, 0x85, 0xC9, 0x74, 0x21, 0x85, 0xDB, 0x74, 0x1D, 0x83, 0xFB, 0xFF, 0x74, 0x18, 0x8B, 0x44, 0x24, 0x1C, 0x50, 0x8B, 0x45, 0x0C, 0x53, 0xE8, 0x52, 0xAA, 0xFF, 0xFF, 0x83, 0xC4, 0x08, 0x3D, 0xFF, 0xFF, 0x00, 0x00, 0x75, 0x10, 0x83, 0xC6, 0x01, 0x83, 0xC7, 0x04, 0x83, 0xFE, 0x02, 0x7C, 0xCE, 0xB8, 0xFF, 0xFF, 0x00, 0x00, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3];
const B_6EF9C0: [u8; 77] = [0x55, 0x8B, 0x6C, 0x24, 0x08, 0x56, 0x57, 0x33, 0xFF, 0x8D, 0xB5, 0xCC, 0x00, 0x00, 0x00, 0x90, 0xF6, 0x46, 0x18, 0x01, 0x74, 0x20, 0x81, 0x3E, 0xFF, 0xFF, 0x00, 0x00, 0x74, 0x18, 0x8B, 0x46, 0x04, 0x8B, 0x4C, 0x24, 0x14, 0x50, 0x51, 0x8B, 0x4D, 0x00, 0xE8, 0xD1, 0xD1, 0x5F, 0x00, 0x83, 0xC4, 0x08, 0x84, 0xC0, 0x75, 0x11, 0x83, 0xC7, 0x01, 0x83, 0xC6, 0x34, 0x83, 0xFF, 0x03, 0x7C, 0xCF, 0x5F, 0x5E, 0x32, 0xC0, 0x5D, 0xC3, 0x5F, 0x5E, 0xB0, 0x01, 0x5D, 0xC3];
const B_5D1340: [u8; 85] = [0x55, 0x8B, 0xE9, 0x80, 0xBD, 0x18, 0x01, 0x00, 0x00, 0x00, 0x75, 0x45, 0x53, 0x8B, 0x5C, 0x24, 0x0C, 0x56, 0x57, 0x8D, 0xB5, 0xF8, 0x00, 0x00, 0x00, 0xBF, 0x08, 0x00, 0x00, 0x00, 0x8B, 0xFF, 0x83, 0x3E, 0x00, 0x74, 0x21, 0x8B, 0x0E, 0x8B, 0x01, 0x8B, 0x50, 0x2C, 0xFF, 0xD2, 0x84, 0xC0, 0x74, 0x14, 0x8B, 0x0E, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0xFF, 0xD2, 0x3B, 0xC3, 0x75, 0x07, 0xC6, 0x85, 0x18, 0x01, 0x00, 0x00, 0x01, 0x83, 0xC6, 0x04, 0x83, 0xEF, 0x01, 0x75, 0xD2, 0x5F, 0x5E, 0x5B, 0x5D, 0xC2, 0x18, 0x00];
const B_43A5C0: [u8; 83] = [0x51, 0x56, 0x8B, 0xF0, 0xF6, 0x86, 0x02, 0x01, 0x00, 0x00, 0x02, 0x74, 0x09, 0x8B, 0x86, 0xCC, 0x10, 0x00, 0x00, 0x5E, 0x59, 0xC3, 0x8B, 0x44, 0x24, 0x0C, 0x53, 0x6A, 0x00, 0x50, 0x8B, 0xC6, 0xE8, 0xAB, 0xFB, 0xFF, 0xFF, 0x8A, 0xD8, 0x83, 0xC4, 0x08, 0x8B, 0xC6, 0xE8, 0x1F, 0x48, 0xFF, 0xFF, 0x84, 0xC0, 0x0F, 0x94, 0xC1, 0x88, 0x4C, 0x24, 0x08, 0x8B, 0x44, 0x24, 0x08, 0x50, 0x50, 0x81, 0xC6, 0xC4, 0x10, 0x00, 0x00, 0x32, 0xC9, 0x8A, 0xD3, 0xE8, 0xB1, 0x0C, 0x12, 0x00, 0x5B, 0x5E, 0x59, 0xC3];
const B_58E330: [u8; 94] = [0x8B, 0x4C, 0x24, 0x04, 0x85, 0xC9, 0x74, 0x53, 0x8B, 0x81, 0x30, 0x01, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x49, 0x8B, 0x50, 0x6C, 0x85, 0xD2, 0x74, 0x42, 0x83, 0xBA, 0x94, 0x00, 0x00, 0x00, 0x00, 0x74, 0x39, 0x8B, 0x00, 0x85, 0xC0, 0x76, 0x33, 0x8B, 0x51, 0x44, 0x3B, 0x15, 0x60, 0x75, 0x52, 0x02, 0x74, 0x28, 0x56, 0x8B, 0x74, 0x24, 0x14, 0x6A, 0x00, 0x6A, 0x00, 0x56, 0x8B, 0x74, 0x24, 0x1C, 0x56, 0x8B, 0x74, 0x24, 0x1C, 0x56, 0x83, 0xC0, 0x0A, 0x89, 0x15, 0x60, 0x75, 0x52, 0x02, 0x8B, 0x11, 0x6A, 0x01, 0x50, 0x8B, 0x42, 0x3C, 0xFF, 0xD0, 0x5E, 0xC2, 0x10, 0x00];
const B_597C80: [u8; 98] = [0x53, 0x8B, 0xD9, 0x83, 0xBB, 0xB8, 0x00, 0x00, 0x00, 0x02, 0x75, 0x52, 0x56, 0x8B, 0x74, 0x24, 0x10, 0x3B, 0x35, 0xD4, 0x03, 0x17, 0x02, 0x74, 0x09, 0xE8, 0x32, 0xFF, 0x43, 0x00, 0x3B, 0xF0, 0x75, 0x3B, 0x8B, 0x44, 0x24, 0x0C, 0x8B, 0x48, 0x14, 0x89, 0x8B, 0xC4, 0x05, 0x00, 0x00, 0x8B, 0x50, 0x18, 0x89, 0x93, 0xC8, 0x05, 0x00, 0x00, 0x8B, 0x48, 0x1C, 0x8B, 0x93, 0xFC, 0x09, 0x00, 0x00, 0x57, 0x89, 0x8B, 0xCC, 0x05, 0x00, 0x00, 0x8D, 0x70, 0x20, 0x8D, 0xBB, 0xD0, 0x05, 0x00, 0x00, 0xB9, 0x09, 0x00, 0x00, 0x00, 0xF3, 0xA5, 0xC6, 0x42, 0x18, 0x01, 0x5F, 0x5E, 0x5B, 0xC2, 0x14, 0x00];
const B_58C490: [u8; 99] = [0x56, 0x8B, 0xB1, 0x6C, 0x01, 0x00, 0x00, 0x85, 0xF6, 0x76, 0x32, 0x8B, 0x15, 0xBC, 0x3A, 0xEC, 0x00, 0x8B, 0x04, 0x95, 0xC0, 0x3A, 0xEC, 0x00, 0x83, 0xC2, 0x01, 0x81, 0xFA, 0x00, 0x08, 0x00, 0x00, 0x89, 0x15, 0xBC, 0x3A, 0xEC, 0x00, 0x7C, 0x0A, 0xC7, 0x05, 0xBC, 0x3A, 0xEC, 0x00, 0x00, 0x00, 0x00, 0x00, 0x33, 0xD2, 0xF7, 0xF6, 0x89, 0x91, 0x70, 0x01, 0x00, 0x00, 0x80, 0xB9, 0x74, 0x01, 0x00, 0x00, 0x00, 0x5E, 0x74, 0x17, 0x8B, 0x44, 0x24, 0x04, 0x3B, 0x41, 0x08, 0x7C, 0x0E, 0x80, 0x79, 0x1A, 0x00, 0x75, 0x08, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00, 0x33, 0xC0, 0xC2, 0x04, 0x00];
const B_580380: [u8; 103] = [0x8B, 0x15, 0x88, 0x8E, 0x40, 0x01, 0x33, 0xC0, 0x3B, 0xD0, 0x53, 0x56, 0x57, 0xC6, 0x41, 0x1A, 0x01, 0x88, 0x41, 0x1C, 0x88, 0x41, 0x1B, 0x88, 0x41, 0x04, 0x88, 0x81, 0x28, 0x01, 0x00, 0x00, 0x88, 0x81, 0x29, 0x01, 0x00, 0x00, 0x89, 0x81, 0x2C, 0x01, 0x00, 0x00, 0x75, 0x04, 0x33, 0xDB, 0xEB, 0x03, 0x8B, 0x5A, 0x10, 0x8B, 0x81, 0xC8, 0x03, 0x00, 0x00, 0x69, 0xC0, 0xD8, 0x00, 0x00, 0x00, 0x8B, 0x8C, 0x08, 0x0C, 0x02, 0x00, 0x00, 0x83, 0xE9, 0x01, 0x51, 0xBF, 0xD0, 0x9D, 0xDE, 0x00, 0xBE, 0xEC, 0x9D, 0xDE, 0x00, 0xE8, 0x05, 0x46, 0x27, 0x00, 0x53, 0x8B, 0xD0, 0xE8, 0x6D, 0x6F, 0xFF, 0xFF, 0x5F, 0x5E, 0x5B, 0xC3];
const B_598050: [u8; 16] = [0x56, 0x8B, 0xF1, 0xE8, 0x18, 0x93, 0x0E, 0x00, 0x8B, 0xCE, 0x5E, 0xE9, 0x90, 0x77, 0xFA, 0xFF];
const B_5C6E30: [u8; 93] = [0x55, 0x8B, 0xE9, 0x80, 0xBD, 0x48, 0x01, 0x00, 0x00, 0x00, 0x75, 0x4D, 0x8B, 0x44, 0x24, 0x0C, 0x85, 0xC0, 0x74, 0x45, 0x83, 0x78, 0x4C, 0x01, 0x75, 0x3F, 0x8B, 0x8D, 0xF8, 0x00, 0x00, 0x00, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0x56, 0x57, 0xFF, 0xD2, 0x8B, 0x7C, 0x24, 0x10, 0x8B, 0xF0, 0xE8, 0xEC, 0x1D, 0x3F, 0x00, 0x84, 0xC0, 0x75, 0x18, 0x8B, 0x8D, 0xFC, 0x00, 0x00, 0x00, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0xFF, 0xD2, 0x8B, 0xF0, 0xE8, 0xD4, 0x1D, 0x3F, 0x00, 0x84, 0xC0, 0x74, 0x07, 0xC6, 0x85, 0x48, 0x01, 0x00, 0x00, 0x01, 0x5F, 0x5E, 0x5D, 0xC2, 0x14, 0x00];
const B_5D5FF0: [u8; 120] = [0x56, 0x8B, 0x74, 0x24, 0x0C, 0x8B, 0x56, 0x44, 0x85, 0xD2, 0x74, 0x1F, 0x8B, 0xC2, 0x25, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE0, 0x04, 0x8B, 0x80, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x0B, 0x39, 0x50, 0x44, 0x75, 0x06, 0x83, 0x78, 0x4C, 0x01, 0x74, 0x04, 0x33, 0xC0, 0xEB, 0x11, 0x33, 0xD2, 0x80, 0xB8, 0xCC, 0x03, 0x00, 0x00, 0x02, 0x0F, 0x95, 0xC2, 0x83, 0xEA, 0x01, 0x23, 0xC2, 0x8B, 0x54, 0x24, 0x08, 0x85, 0xD2, 0x74, 0x2C, 0x85, 0xC0, 0x74, 0x28, 0x8B, 0x80, 0x78, 0x11, 0x00, 0x00, 0x3B, 0x81, 0xF8, 0x00, 0x00, 0x00, 0x75, 0x1A, 0x6A, 0x00, 0x6A, 0x00, 0x6A, 0x00, 0xE8, 0x4B, 0x82, 0x3B, 0x00, 0x51, 0xD9, 0x1C, 0x24, 0x52, 0x8B, 0xCE, 0xE8, 0x5F, 0x73, 0x3B, 0x00, 0x83, 0xC4, 0x14, 0x5E, 0xC2, 0x18, 0x00];
const B_58FF40: [u8; 110] = [0x53, 0x55, 0x56, 0x57, 0x33, 0xDB, 0x53, 0x8B, 0xF9, 0x8B, 0x77, 0x64, 0x6A, 0x03, 0x53, 0xE8, 0x5C, 0xDE, 0xF7, 0xFF, 0x83, 0xC4, 0x0C, 0x33, 0xED, 0x39, 0x5F, 0x1C, 0x89, 0x5F, 0x64, 0x7E, 0x48, 0x3B, 0x6F, 0x1C, 0x7D, 0x38, 0x85, 0xED, 0x7C, 0x34, 0x8B, 0x47, 0x18, 0x8B, 0x74, 0x18, 0x04, 0x85, 0xF6, 0x74, 0x0E, 0x6A, 0x00, 0x6A, 0x03, 0x6A, 0x01, 0xE8, 0x30, 0xDE, 0xF7, 0xFF, 0x83, 0xC4, 0x0C, 0x8B, 0x4F, 0x18, 0x8B, 0x74, 0x19, 0x08, 0x85, 0xF6, 0x74, 0x10, 0xE8, 0x9D, 0x21, 0x21, 0x00, 0x8B, 0x57, 0x18, 0xC7, 0x44, 0x1A, 0x08, 0x00, 0x00, 0x00, 0x00, 0x83, 0xC5, 0x01, 0x83, 0xC3, 0x2C, 0x3B, 0x6F, 0x1C, 0x7C, 0xBD, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3];
const B_6678C0: [u8; 117] = [0xA1, 0x14, 0x8C, 0x52, 0x02, 0x83, 0xEC, 0x2C, 0x85, 0xC0, 0x56, 0x57, 0x74, 0x61, 0x80, 0x3D, 0x56, 0x8B, 0x52, 0x02, 0x00, 0x74, 0x09, 0x80, 0x3D, 0x2B, 0x8B, 0x52, 0x02, 0x00, 0x74, 0x4F, 0x80, 0xB8, 0xF8, 0x03, 0x00, 0x00, 0x00, 0x74, 0x46, 0x80, 0x3D, 0xF1, 0x7A, 0x52, 0x02, 0x00, 0x75, 0x3D, 0x8B, 0x35, 0x0C, 0xD2, 0xEA, 0x00, 0xB9, 0x0A, 0x00, 0x00, 0x00, 0x8D, 0x7C, 0x24, 0x08, 0xF3, 0xA5, 0x8D, 0x44, 0x24, 0x08, 0x50, 0xBF, 0x88, 0xCF, 0xDF, 0x00, 0xBE, 0xD8, 0xCF, 0xDF, 0x00, 0xC7, 0x44, 0x24, 0x30, 0x03, 0x00, 0x00, 0x00, 0xE8, 0xC1, 0xD0, 0x18, 0x00, 0x50, 0xE8, 0x2B, 0x48, 0x13, 0x00, 0x83, 0xC4, 0x08, 0xC6, 0x05, 0xF1, 0x7A, 0x52, 0x02, 0x01, 0x5F, 0x5E, 0x83, 0xC4, 0x2C, 0xC3];
const B_574F70: [u8; 63] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x8B, 0x41, 0x10, 0x83, 0xEC, 0x28, 0x85, 0xC0, 0x56, 0x57, 0x74, 0x27, 0x8B, 0x35, 0x0C, 0xD2, 0xEA, 0x00, 0xB9, 0x0A, 0x00, 0x00, 0x00, 0x8D, 0x7C, 0x24, 0x08, 0xF3, 0xA5, 0x8D, 0x4C, 0x24, 0x08, 0x51, 0x50, 0xC7, 0x44, 0x24, 0x34, 0x03, 0x00, 0x00, 0x00, 0xE8, 0xAA, 0x71, 0x22, 0x00, 0x83, 0xC4, 0x08, 0x5F, 0x5E, 0x8B, 0xE5, 0x5D, 0xC3];
const B_57B630: [u8; 90] = [0x53, 0x55, 0x8B, 0xE9, 0x33, 0xDB, 0x39, 0x5D, 0x24, 0x76, 0x4C, 0x56, 0x57, 0x8D, 0x7D, 0x50, 0x8B, 0x77, 0x44, 0xE8, 0xE8, 0x6A, 0x22, 0x00, 0x8B, 0x0F, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0x6A, 0x00, 0x6A, 0x03, 0xFF, 0xD2, 0x8B, 0x40, 0x44, 0x50, 0x6A, 0x02, 0xE8, 0x50, 0x1E, 0x3B, 0x00, 0x8B, 0x4F, 0x14, 0x8B, 0x11, 0x8B, 0x42, 0x20, 0x83, 0xC4, 0x10, 0x6A, 0x00, 0xFF, 0xD0, 0x8B, 0x0F, 0x8B, 0x11, 0x8B, 0x42, 0x20, 0x6A, 0x00, 0xFF, 0xD0, 0x83, 0xC3, 0x01, 0x83, 0xC7, 0x04, 0x3B, 0x5D, 0x24, 0x72, 0xBB, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3];
const B_582AB0: [u8; 90] = [0x53, 0x55, 0x8B, 0xE9, 0x33, 0xDB, 0x39, 0x5D, 0x24, 0x76, 0x4C, 0x56, 0x57, 0x8D, 0x7D, 0x50, 0x8B, 0x77, 0x44, 0xE8, 0x68, 0xF6, 0x21, 0x00, 0x8B, 0x0F, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0x6A, 0x00, 0x6A, 0x03, 0xFF, 0xD2, 0x8B, 0x40, 0x44, 0x50, 0x6A, 0x02, 0xE8, 0xD0, 0xA9, 0x3A, 0x00, 0x8B, 0x4F, 0x14, 0x8B, 0x11, 0x8B, 0x42, 0x20, 0x83, 0xC4, 0x10, 0x6A, 0x00, 0xFF, 0xD0, 0x8B, 0x0F, 0x8B, 0x11, 0x8B, 0x42, 0x20, 0x6A, 0x00, 0xFF, 0xD0, 0x83, 0xC3, 0x01, 0x83, 0xC7, 0x04, 0x3B, 0x5D, 0x24, 0x72, 0xBB, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3];
const B_57D430: [u8; 83] = [0x55, 0x8B, 0xE9, 0x80, 0xBD, 0x98, 0x00, 0x00, 0x00, 0x00, 0x74, 0x45, 0x53, 0x33, 0xDB, 0x39, 0x5D, 0x28, 0x76, 0x3C, 0x56, 0x57, 0x8D, 0x7D, 0x2C, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x77, 0x28, 0xE8, 0xD8, 0x4C, 0x22, 0x00, 0x8B, 0x0F, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0x6A, 0x00, 0x6A, 0x03, 0xFF, 0xD2, 0x8B, 0x40, 0x44, 0x50, 0x6A, 0x01, 0xE8, 0x40, 0x00, 0x3B, 0x00, 0x83, 0xC3, 0x01, 0x83, 0xC4, 0x10, 0x83, 0xC7, 0x04, 0x3B, 0x5D, 0x28, 0x72, 0xD2, 0x5F, 0x5E, 0x5B, 0x5D, 0xC3];
const B_5CE220: [u8; 138] = [0x56, 0x8B, 0xF1, 0x83, 0xBE, 0xEC, 0x00, 0x00, 0x00, 0x00, 0x7C, 0x29, 0x8B, 0x86, 0xEC, 0x00, 0x00, 0x00, 0x85, 0xC0, 0x7C, 0x72, 0x8B, 0x0D, 0xAC, 0x43, 0xE8, 0x00, 0x3B, 0xC1, 0x7E, 0x0B, 0x2B, 0xC1, 0x3D, 0x00, 0xE9, 0xA4, 0x35, 0x7C, 0x5F, 0xEB, 0x0A, 0x2B, 0xC8, 0x81, 0xF9, 0x00, 0xE9, 0xA4, 0x35, 0x7D, 0x53, 0x6A, 0x03, 0x6A, 0x01, 0xE8, 0xC2, 0x80, 0x19, 0x00, 0x8B, 0x0D, 0xD4, 0x03, 0x17, 0x02, 0x6A, 0x00, 0x6A, 0x00, 0x6A, 0x00, 0x6A, 0x01, 0x8D, 0x86, 0x08, 0x01, 0x00, 0x00, 0x50, 0x83, 0xC1, 0x14, 0x51, 0xC6, 0x05, 0x4C, 0x80, 0x52, 0x02, 0x00, 0xE8, 0xBD, 0x7B, 0x19, 0x00, 0xA1, 0xAC, 0x43, 0xE8, 0x00, 0x05, 0xB8, 0x0B, 0x00, 0x00, 0x83, 0xC4, 0x20, 0x3D, 0x00, 0xD2, 0x49, 0x6B, 0x89, 0x86, 0xEC, 0x00, 0x00, 0x00, 0x7E, 0x0B, 0x05, 0x00, 0x2E, 0xB6, 0x94, 0x89, 0x86, 0xEC, 0x00, 0x00, 0x00, 0x5E, 0xC3];
const B_5D0330: [u8; 126] = [0x57, 0x8B, 0xF9, 0x83, 0xBF, 0xFC, 0x00, 0x00, 0x00, 0x00, 0x74, 0x70, 0x8B, 0x8F, 0xFC, 0x00, 0x00, 0x00, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0xFF, 0xD2, 0x85, 0xC0, 0x74, 0x5F, 0x83, 0xBF, 0xEC, 0x00, 0x00, 0x00, 0x00, 0x56, 0x8D, 0xB7, 0xEC, 0x00, 0x00, 0x00, 0x7C, 0x0B, 0x8B, 0xC6, 0xE8, 0xCC, 0xCE, 0x60, 0x00, 0x84, 0xC0, 0x74, 0x43, 0x6A, 0x03, 0x6A, 0x01, 0xE8, 0xAF, 0x5F, 0x19, 0x00, 0x8B, 0x8F, 0xFC, 0x00, 0x00, 0x00, 0x8B, 0x01, 0x8B, 0x50, 0x34, 0x83, 0xC4, 0x08, 0xFF, 0xD2, 0x8B, 0x40, 0x44, 0x6A, 0x03, 0x6A, 0x01, 0x50, 0xE8, 0xA2, 0x74, 0x19, 0x00, 0xA1, 0xAC, 0x43, 0xE8, 0x00, 0x05, 0xB8, 0x0B, 0x00, 0x00, 0x83, 0xC4, 0x0C, 0x3D, 0x00, 0xD2, 0x49, 0x6B, 0x89, 0x06, 0x7E, 0x07, 0x05, 0x00, 0x2E, 0xB6, 0x94, 0x89, 0x06, 0x5E, 0x5F, 0xC3];
const B_D74890: [u8; 122] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x83, 0xEC, 0x08, 0x56, 0x8B, 0x75, 0x08, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0x57, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x02, 0x8B, 0xF8, 0x7C, 0x05, 0xBF, 0x02, 0x00, 0x00, 0x00, 0x8B, 0xC7, 0xF7, 0xD8, 0x8B, 0xCE, 0xE8, 0x92, 0x79, 0xF6, 0xFF, 0xD9, 0x5C, 0x24, 0x08, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x2B, 0xC7, 0x8B, 0xCE, 0xE8, 0x80, 0x79, 0xF6, 0xFF, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x08, 0x8D, 0x4C, 0x24, 0x08, 0xD9, 0x44, 0x24, 0x0C, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x74, 0x04, 0x8D, 0x4C, 0x24, 0x0C, 0x8B, 0x46, 0x08, 0xD9, 0x01, 0xDD, 0x58, 0x08, 0xC7, 0x00, 0x03, 0x00, 0x00, 0x00, 0x83, 0x46, 0x08, 0x10, 0x5F, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0x8B, 0xE5, 0x5D, 0xC3];
const B_D74910: [u8; 122] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x83, 0xEC, 0x08, 0x56, 0x8B, 0x75, 0x08, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0x57, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x02, 0x8B, 0xF8, 0x7C, 0x05, 0xBF, 0x02, 0x00, 0x00, 0x00, 0x8B, 0xC7, 0xF7, 0xD8, 0x8B, 0xCE, 0xE8, 0x12, 0x79, 0xF6, 0xFF, 0xD9, 0x5C, 0x24, 0x08, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x2B, 0xC7, 0x8B, 0xCE, 0xE8, 0x00, 0x79, 0xF6, 0xFF, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x08, 0x8D, 0x4C, 0x24, 0x08, 0xD9, 0x44, 0x24, 0x0C, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7B, 0x04, 0x8D, 0x4C, 0x24, 0x0C, 0x8B, 0x46, 0x08, 0xD9, 0x01, 0xDD, 0x58, 0x08, 0xC7, 0x00, 0x03, 0x00, 0x00, 0x00, 0x83, 0x46, 0x08, 0x10, 0x5F, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0x8B, 0xE5, 0x5D, 0xC3];

static PORTS: [Port; 97] = [
    Port { name: "heli_objective::vf1", addr: 0x00574E70, body: &B_574E70, thunk: t_574e70, cnt: &CNT[0] },
    Port { name: "heli_objective::vf5", addr: 0x00574EA0, body: &B_574EA0, thunk: t_574ea0, cnt: &CNT[1] },
    Port { name: "heli_objective::vf6", addr: 0x00574EC0, body: &B_574EC0, thunk: t_574ec0, cnt: &CNT[2] },
    Port { name: "heli_objective::clear_flag_1a", addr: 0x00574FC0, body: &B_574FC0, thunk: t_574fc0, cnt: &CNT[3] },
    Port { name: "heli_objective::reset", addr: 0x00578060, body: &B_578060, thunk: t_578060, cnt: &CNT[4] },
    Port { name: "convoy_kill_objective::reset", addr: 0x00574FE0, body: &B_574FE0, thunk: t_574fe0, cnt: &CNT[5] },
    Port { name: "vehicle_kill_objective::reset", addr: 0x00575020, body: &B_575020, thunk: t_575020, cnt: &CNT[6] },
    Port { name: "satellite_objective::reset", addr: 0x00575040, body: &B_575040, thunk: t_575040, cnt: &CNT[7] },
    Port { name: "human_enemy_objective::reset", addr: 0x00575060, body: &B_575060, thunk: t_575060, cnt: &CNT[8] },
    Port { name: "boat_kill_objective::reset", addr: 0x005750B0, body: &B_5750B0, thunk: t_5750b0, cnt: &CNT[9] },
    Port { name: "aircraft_kill_objective::reset", addr: 0x005750F0, body: &B_5750F0, thunk: t_5750f0, cnt: &CNT[10] },
    Port { name: "gang_fight_objective::reset", addr: 0x00575130, body: &B_575130, thunk: t_575130, cnt: &CNT[11] },
    Port { name: "scripted_gang_fight_objective::reset", addr: 0x00575170, body: &B_575170, thunk: t_575170, cnt: &CNT[12] },
    Port { name: "large_convoy_objective::reset", addr: 0x005751B0, body: &B_5751B0, thunk: t_5751b0, cnt: &CNT[13] },
    Port { name: "choplifter_objective::reset", addr: 0x005751F0, body: &B_5751F0, thunk: t_5751f0, cnt: &CNT[14] },
    Port { name: "liberator_objective::reset", addr: 0x00575230, body: &B_575230, thunk: t_575230, cnt: &CNT[15] },
    Port { name: "skirmish_spawn_group::get_type_id", addr: 0x00567110, body: &B_567110, thunk: t_567110, cnt: &CNT[16] },
    Port { name: "skirmish_spawn_group::is_eligible_to_spawn", addr: 0x00567730, body: &B_567730, thunk: t_567730, cnt: &CNT[17] },
    Port { name: "activity_info::vf22", addr: 0x0056C4B0, body: &B_56C4B0, thunk: t_56c4b0, cnt: &CNT[18] },
    Port { name: "fuzz_crime::get_state", addr: 0x005BC260, body: &B_5BC260, thunk: t_5bc260, cnt: &CNT[19] },
    Port { name: "fuzz_crime::vf16", addr: 0x005BC270, body: &B_5BC270, thunk: t_5bc270, cnt: &CNT[20] },
    Port { name: "fuzz_crime::get_target_position_ptr", addr: 0x005BC290, body: &B_5BC290, thunk: t_5bc290, cnt: &CNT[21] },
    Port { name: "sewage_info::vf12", addr: 0x005B3EB0, body: &B_5B3EB0, thunk: t_5b3eb0, cnt: &CNT[22] },
    Port { name: "fuzz_crime_environmentalist::vf10", addr: 0x005CFF70, body: &B_5CFF70, thunk: t_5cff70, cnt: &CNT[23] },
    Port { name: "fuzz_crime_ecoterrorist::vf10", addr: 0x005D1ED0, body: &B_5D1ED0, thunk: t_5d1ed0, cnt: &CNT[24] },
    Port { name: "fuzz_level_instance::on_vehicle_destroyed", addr: 0x005BCAD0, body: &B_5BCAD0, thunk: t_5bcad0, cnt: &CNT[25] },
    Port { name: "character_post_load_data::vf0", addr: 0x004A4A10, body: &B_4A4A10, thunk: t_4a4a10, cnt: &CNT[26] },
    Port { name: "brass::vf1", addr: 0x004BCFE0, body: &B_4BCFE0, thunk: t_4bcfe0, cnt: &CNT[27] },
    Port { name: "async_mempool::vf16", addr: 0x005223A0, body: &B_5223A0, thunk: t_5223a0, cnt: &CNT[28] },
    Port { name: "async_mempool::vf21", addr: 0x00522400, body: &B_522400, thunk: t_522400, cnt: &CNT[29] },
    Port { name: "reflection_data_base::vf0", addr: 0x00532370, body: &B_532370, thunk: t_532370, cnt: &CNT[30] },
    Port { name: "reflection_data_vehicle::vf0", addr: 0x005323C0, body: &B_5323C0, thunk: t_5323c0, cnt: &CNT[31] },
    Port { name: "reflection_data_water::vf0", addr: 0x00532560, body: &B_532560, thunk: t_532560, cnt: &CNT[32] },
    Port { name: "activity_instance::get_type_record", addr: 0x0053F680, body: &B_53F680, thunk: t_53f680, cnt: &CNT[33] },
    Port { name: "activity_instance::on_game_event_26", addr: 0x0053F610, body: &B_53F610, thunk: t_53f610, cnt: &CNT[34] },
    Port { name: "customers_scripting_instance::vf0", addr: 0x0054B470, body: &B_54B470, thunk: t_54b470, cnt: &CNT[35] },
    Port { name: "customers_scripting_instance::vf1", addr: 0x0054B4C0, body: &B_54B4C0, thunk: t_54b4c0, cnt: &CNT[36] },
    Port { name: "customers_purchase_instance::vf0", addr: 0x0054B5E0, body: &B_54B5E0, thunk: t_54b5e0, cnt: &CNT[37] },
    Port { name: "customers_purchase_instance::vf1", addr: 0x0054B630, body: &B_54B630, thunk: t_54b630, cnt: &CNT[38] },
    Port { name: "customers_holdup_instance::vf1", addr: 0x0054B9C0, body: &B_54B9C0, thunk: t_54b9c0, cnt: &CNT[39] },
    Port { name: "heli_level_instance::on_human_killed", addr: 0x00576EA0, body: &B_576EA0, thunk: t_576ea0, cnt: &CNT[40] },
    Port { name: "heli_level_instance::on_vehicle_destroyed", addr: 0x00576ED0, body: &B_576ED0, thunk: t_576ed0, cnt: &CNT[41] },
    Port { name: "heli_level_instance::on_game_event_19", addr: 0x005772F0, body: &B_5772F0, thunk: t_5772f0, cnt: &CNT[42] },
    Port { name: "guardian_angel_info::vf16", addr: 0x0056D840, body: &B_56D840, thunk: t_56d840, cnt: &CNT[43] },
    Port { name: "sewage_info::vf16", addr: 0x005B40A0, body: &B_5B40A0, thunk: t_5b40a0, cnt: &CNT[44] },
    Port { name: "ai_order_k14_can_use_firearm", addr: 0x00455530, body: &B_455530, thunk: t_455530, cnt: &CNT[45] },
    Port { name: "ai_order_k14_equip_and_set_action", addr: 0x004554C0, body: &B_4554C0, thunk: t_4554c0, cnt: &CNT[46] },
    Port { name: "ai_human_clear_idle_anim_override", addr: 0x0043FA90, body: &B_43FA90, thunk: t_43fa90, cnt: &CNT[47] },
    Port { name: "tagging_paint_buffer_swap", addr: 0x006255A0, body: &B_6255A0, thunk: t_6255a0, cnt: &CNT[48] },
    Port { name: "camera_script_shot_end", addr: 0x004A2980, body: &B_4A2980, thunk: t_4a2980, cnt: &CNT[49] },
    Port { name: "camera_smooth_blend_update", addr: 0x004A33A0, body: &B_4A33A0, thunk: t_4a33a0, cnt: &CNT[50] },
    Port { name: "camera_pending_callbacks_update", addr: 0x004A3540, body: &B_4A3540, thunk: t_4a3540, cnt: &CNT[51] },
    Port { name: "luafn_pc_get_action_pad_pure_text", addr: 0x00B90DA0, body: &B_B90DA0, thunk: t_b90da0, cnt: &CNT[52] },
    Port { name: "luafn_show_login_window_pc", addr: 0x00B90E40, body: &B_B90E40, thunk: t_b90e40, cnt: &CNT[53] },
    Port { name: "luafn_show_password_window_pc", addr: 0x00B90E60, body: &B_B90E60, thunk: t_b90e60, cnt: &CNT[54] },
    Port { name: "luafn_sqrt", addr: 0x00D74600, body: &B_D74600, thunk: t_d74600, cnt: &CNT[55] },
    Port { name: "luafn_cos", addr: 0x00D74830, body: &B_D74830, thunk: t_d74830, cnt: &CNT[56] },
    Port { name: "luafn_mod", addr: 0x00D74990, body: &B_D74990, thunk: t_d74990, cnt: &CNT[57] },
    Port { name: "luafn_ceil", addr: 0x00D74A10, body: &B_D74A10, thunk: t_d74a10, cnt: &CNT[58] },
    Port { name: "luafn_acos", addr: 0x00D74A80, body: &B_D74A80, thunk: t_d74a80, cnt: &CNT[59] },
    Port { name: "luafn_abs", addr: 0x00D74AE0, body: &B_D74AE0, thunk: t_d74ae0, cnt: &CNT[60] },
    Port { name: "luafn_debug_print", addr: 0x00D74BA0, body: &B_D74BA0, thunk: t_d74ba0, cnt: &CNT[61] },
    Port { name: "luafn_thread_yield", addr: 0x00D74BE0, body: &B_D74BE0, thunk: t_d74be0, cnt: &CNT[62] },
    Port { name: "piracy_level_instance::on_human_killed", addr: 0x00597D90, body: &B_597D90, thunk: t_597d90, cnt: &CNT[63] },
    Port { name: "racing_activity_level_instance::on_time_step", addr: 0x005980C0, body: &B_5980C0, thunk: t_5980c0, cnt: &CNT[64] },
    Port { name: "human_torch_info::vf19", addr: 0x0058D150, body: &B_58D150, thunk: t_58d150, cnt: &CNT[65] },
    Port { name: "aircraft_kill_objective::vf5", addr: 0x00583DD0, body: &B_583DD0, thunk: t_583dd0, cnt: &CNT[66] },
    Port { name: "boat_kill_objective::vf5", addr: 0x00582DA0, body: &B_582DA0, thunk: t_582da0, cnt: &CNT[67] },
    Port { name: "human_torch_info::vf21", addr: 0x0058D170, body: &B_58D170, thunk: t_58d170, cnt: &CNT[68] },
    Port { name: "notoriety_team_from_name", addr: 0x0055F5E0, body: &B_55F5E0, thunk: t_55f5e0, cnt: &CNT[69] },
    Port { name: "anim_track_is_playing", addr: 0x00CECB80, body: &B_CECB80, thunk: t_cecb80, cnt: &CNT[70] },
    Port { name: "fuzz_crime::vf2", addr: 0x005C4AA0, body: &B_5C4AA0, thunk: t_5c4aa0, cnt: &CNT[71] },
    Port { name: "fuzz_crime::vf3", addr: 0x005C4AF0, body: &B_5C4AF0, thunk: t_5c4af0, cnt: &CNT[72] },
    Port { name: "human_torch_instance::stop", addr: 0x0058D950, body: &B_58D950, thunk: t_58d950, cnt: &CNT[73] },
    Port { name: "fuzz_crime_j_walking::vf2", addr: 0x005C5C80, body: &B_5C5C80, thunk: t_5c5c80, cnt: &CNT[74] },
    Port { name: "heli_objective::update", addr: 0x00578010, body: &B_578010, thunk: t_578010, cnt: &CNT[75] },
    Port { name: "anim_track_lookup_two_sets", addr: 0x006EF620, body: &B_6EF620, thunk: t_6ef620, cnt: &CNT[76] },
    Port { name: "human_has_playing_layer_track", addr: 0x006EF9C0, body: &B_6EF9C0, thunk: t_6ef9c0, cnt: &CNT[77] },
    Port { name: "fuzz_crime_strike::vf2", addr: 0x005D1340, body: &B_5D1340, thunk: t_5d1340, cnt: &CNT[78] },
    Port { name: "human_ai_choose_weapon", addr: 0x0043A5C0, body: &B_43A5C0, thunk: t_43a5c0, cnt: &CNT[79] },
    Port { name: "human_torch_level_instance::on_object_damaged", addr: 0x0058E330, body: &B_58E330, thunk: t_58e330, cnt: &CNT[80] },
    Port { name: "piracy_level_instance::on_game_event_15", addr: 0x00597C80, body: &B_597C80, thunk: t_597c80, cnt: &CNT[81] },
    Port { name: "scripted_gang_fight_objective::vf5", addr: 0x0058C490, body: &B_58C490, thunk: t_58c490, cnt: &CNT[82] },
    Port { name: "vehicle_protect_objective::reset", addr: 0x00580380, body: &B_580380, thunk: t_580380, cnt: &CNT[83] },
    Port { name: "racing_activity_level_instance::vf2", addr: 0x00598050, body: &B_598050, thunk: t_598050, cnt: &CNT[84] },
    Port { name: "fuzz_crime_public_indecency::vf4", addr: 0x005C6E30, body: &B_5C6E30, thunk: t_5c6e30, cnt: &CNT[85] },
    Port { name: "fuzz_crime_human_torch::vf2", addr: 0x005D5FF0, body: &B_5D5FF0, thunk: t_5d5ff0, cnt: &CNT[86] },
    Port { name: "human_torch_race::vf3", addr: 0x0058FF40, body: &B_58FF40, thunk: t_58ff40, cnt: &CNT[87] },
    Port { name: "act_traffic_invalid_vehicle_text", addr: 0x006678C0, body: &B_6678C0, thunk: t_6678c0, cnt: &CNT[88] },
    Port { name: "heli_objective::vf15", addr: 0x00574F70, body: &B_574F70, thunk: t_574f70, cnt: &CNT[89] },
    Port { name: "convoy_kill_objective::vf17", addr: 0x0057B630, body: &B_57B630, thunk: t_57b630, cnt: &CNT[90] },
    Port { name: "boat_kill_objective::vf17", addr: 0x00582AB0, body: &B_582AB0, thunk: t_582ab0, cnt: &CNT[91] },
    Port { name: "human_enemy_objective::vf17", addr: 0x0057D430, body: &B_57D430, thunk: t_57d430, cnt: &CNT[92] },
    Port { name: "fuzz_crime_riot::vf21", addr: 0x005CE220, body: &B_5CE220, thunk: t_5ce220, cnt: &CNT[93] },
    Port { name: "fuzz_crime_car_bomb::vf21", addr: 0x005D0330, body: &B_5D0330, thunk: t_5d0330, cnt: &CNT[94] },
    Port { name: "luafn_min", addr: 0x00D74890, body: &B_D74890, thunk: t_d74890, cnt: &CNT[95] },
    Port { name: "luafn_max", addr: 0x00D74910, body: &B_D74910, thunk: t_d74910, cnt: &CNT[96] },
];

pub fn install() {
    let mut ok = 0;
    for p in PORTS.iter() {
        if crate::port_bindings5::lifted::LIFTED.iter().any(|l| l.1 == p.addr) {
            continue;
        }
        if replace_pinned(p.name, p.addr, p.body, p.thunk as usize) {
            ok += 1;
        }
    }
    log(&format!("port_p4: replaced {ok}/{} with Rust", PORTS.len()));
}

/// Per-function call counts for the periodic log.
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
    format!("port_p4: {}", parts.join(", "))
}
