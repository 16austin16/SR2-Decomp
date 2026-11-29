//! Round 10, list p6: small class methods (mp3_playlist, character, gsi_*, compressors, multi_session,
//! deltacomp_state_data_impl and multiplayer registration vtable methods).
//!
//! Every address is pinned to its whole original body by `replace_pinned`. Each thunk saves XMM0-7
//! and `pushad`s; the Rust body edits the saved registers (`Pushad`), `popad` restores them. Callees
//! stay original and are called by address with the exact registers (EBX / EBP included) through
//! `St::call`. The judge (crates/sr2-judge) is the acceptance test.

#![allow(unused_imports)]
#![allow(dead_code)]
#![allow(unused_unsafe)]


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


// --- local helpers -------------------------------------------------------------------------------

#[inline(always)]
unsafe fn ld(p: u32) -> u32 {
    unsafe { rd(p as usize) }
}
#[inline(always)]
unsafe fn st(p: u32, v: u32) {
    unsafe { wd(p as usize, v) }
}
#[inline(always)]
unsafe fn ldb(p: u32) -> u32 {
    unsafe { rb(p as usize) as u32 }
}
#[inline(always)]
unsafe fn stb(p: u32, v: u32) {
    unsafe { wb(p as usize, v as u8) }
}
#[inline(always)]
unsafe fn ldw(p: u32) -> u32 {
    unsafe { *(p as usize as *const u16) as u32 }
}
#[inline(always)]
unsafe fn stw(p: u32, v: u32) {
    unsafe { *(p as usize as *mut u16) = v as u16 }
}
/// `add word ptr [p], v` (16-bit wrap).
#[inline(always)]
unsafe fn addw(p: u32, v: u16) {
    unsafe {
        let q = p as usize as *mut u16;
        *q = (*q).wrapping_add(v);
    }
}
/// `mov al, v`.
#[inline(always)]
fn set_al(e: u32, v: u32) -> u32 {
    (e & !0xFF) | (v & 0xFF)
}
/// A float copied through the x87 stack (`fld dword` / `fstp dword`): a signalling NaN comes out quiet.
#[inline(always)]
fn fcopy(bits: u32) -> u32 {
    if (bits & 0x7F80_0000) == 0x7F80_0000 && (bits & 0x007F_FFFF) != 0 { bits | 0x0040_0000 } else { bits }
}
/// Call a virtual method: EAX = vtable, EDX = method, ECX = this.
#[inline(always)]
unsafe fn vcall(s: &mut St, this: u32, slot: u32, args: &[u32]) -> u32 {
    unsafe {
        s.ecx = this;
        s.eax = ld(this);
        s.edx = ld(s.eax.wrapping_add(slot));
        let f = s.edx as usize;
        s.call(f, args)
    }
}

macro_rules! vc {
    ($s:ident, $obj:expr, $slot:expr, $args:expr) => {{
        let o = $obj;
        vcall(&mut $s, o, $slot, $args)
    }};
}

// --- 0x006AACF0 mp3_playlist::vf0 -----------------------------------------------------------------

unsafe fn e_6aacf0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let sv = r.edi;
        s.edi = this;
        'out: {
            if ldb(this + 0x1C) != 1 {
                s.eax = set_al(s.eax, 0);
                break 'out;
            }
            let a0 = arg(a, 0);
            s.eax = a0;
            if (a0 as i32) > (ld(this + 0x14) as i32) {
                s.eax = set_al(s.eax, 0);
                break 'out;
            }
            s.ecx = arg(a, 1);
            let e = s.call(0x006A_A820, &im(r, a, &[a0, sv]));
            if e == 0xFFFF_FFFF {
                s.eax = set_al(s.eax, 0);
                break 'out;
            }
            if ldb(this + 0xC) == 1 {
                vc!(s, this, 0x18, &im(r, a, &[sv]));
            }
            let mut e = if rd(0x00EA_AF8C) == 0 { rd(0x00EA_AF90) } else { 0 };
            s.eax = e;
            if e == this {
                s.call(0x006A_B4C0, &im(r, a, &[sv]));
                e = s.eax;
            }
            s.eax = set_al(e, 1);
        }
        s.put(r);
    }
}

// --- 0x006AAD50 mp3_playlist::vf1 -----------------------------------------------------------------

unsafe fn e_6aad50(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let sv = r.esi;
        s.esi = this;
        'out: {
            if ldb(this + 0x1C) != 1 {
                break 'out;
            }
            let a0 = arg(a, 0);
            s.ecx = a0;
            if (a0 as i32) >= (ld(this + 0x14) as i32) || (a0 as i32) <= -1 {
                break 'out;
            }
            s.call(0x006A_A9B0, &im(r, a, &[sv]));
            let e = if rd(0x00EA_AF8C) == 0 { rd(0x00EA_AF90) } else { 0 };
            s.eax = e;
            if e == this {
                s.call(0x006A_B4C0, &im(r, a, &[sv]));
            }
        }
        s.put(r);
    }
}

// --- 0x006AAE10 mp3_playlist::refresh -------------------------------------------------------------

unsafe fn e_6aae10(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        if ldb(this + 0x1C) == 1 {
            let sv = r.esi;
            s.esi = this;
            s.call(0x006A_A5E0, &im(r, a, &[sv]));
        }
        s.put(r);
    }
}

// --- 0x006AAE20 mp3_playlist::set_sort_key --------------------------------------------------------

unsafe fn e_6aae20(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        'out: {
            if ldb(this + 0x1C) != 1 {
                break 'out;
            }
            let (a0, a1) = (arg(a, 0), arg(a, 1));
            s.eax = a0;
            s.edx = a1;
            if ld(this + 4) == a0 && ld(this + 8) == a1 {
                break 'out;
            }
            let auto = ldb(this + 0xC) == 1;
            st(this + 4, a0);
            st(this + 8, a1);
            if auto {
                vc!(s, this, 0x18, &im(r, a, &[]));
            }
        }
        s.put(r);
    }
}

// --- 0x006AAEA0 mp3_playlist::sort ----------------------------------------------------------------

unsafe fn e_6aaea0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        'out: {
            if ldb(this + 0x1C) != 1 {
                break 'out;
            }
            let n = ld(this + 0x14);
            s.edx = n;
            if (n as i32) < 2 {
                break 'out;
            }
            st(0x00E9_6868, ld(this + 4));
            let k2 = ld(this + 8);
            s.eax = k2;
            let idx = ld(this + 0x10);
            s.ecx = idx;
            let lim = rd(0x027D_5A18);
            st(0x00E9_686C, k2);
            if (idx as i32) >= (lim as i32) {
                break 'out;
            }
            let base = idx.wrapping_mul(4).wrapping_add(0x027D_5248);
            s.eax = base;
            if base == 0 {
                break 'out;
            }
            s.call(0x00C9_6490, &im(r, a, &[base, n, 4, 0x006A_AAF0]));
        }
        s.put(r);
    }
}

// --- 0x006AAEF0 mp3_playlist::set_auto_sort -------------------------------------------------------

unsafe fn e_6aaef0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        'out: {
            if ldb(this + 0x1C) != 1 {
                break 'out;
            }
            let v = arg(a, 0) & 0xFF;
            s.eax = set_al(s.eax, v);
            stb(this + 0xC, v);
            if v == 1 {
                vc!(s, this, 0x18, &im(r, a, &[]));
            }
        }
        s.put(r);
    }
}

// --- 0x006AAF10 mp3_playlist::move_up -------------------------------------------------------------

unsafe fn e_6aaf10(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        'out: {
            if ldb(this + 0x1C) != 1 || ld(this + 0x10) == 0xFFFF_FFFF {
                break 'out;
            }
            let a0 = arg(a, 0);
            s.eax = a0;
            if (a0 as i32) <= 0 || (a0 as i32) >= (ld(this + 0x14) as i32) {
                break 'out;
            }
            let c = ld(this + 0x10).wrapping_add(a0);
            s.ecx = c;
            s.eax = c.wrapping_sub(1);
            s.call(0x006A_A5A0, &im(r, a, &[]));
        }
        s.put(r);
    }
}

// --- 0x006E86E0 character::vf0 ---------------------------------------------------------------------

unsafe fn e_6e86e0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx;
        st(t + 4, 0);
        stb(t + 8, 0);
        stb(t + 0x49, 0);
        st(t + 0x4C, 0);
        st(t + 0x50, 0);
        st(t + 0x58, 0);
        st(t + 0x60, 0xFFFF_FFFF);
        r.eax = 0;
    }
}

// --- 0x006E8700 / 0x006E88A0 / 0x006E8B10 vf1: call 0x6E85D0, then clear a byte through EDX -------

unsafe fn vf1_85d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        s.edx = r.ecx;
        s.call(0x006E_85D0, &im(r, a, &[]));
        stb(s.edx.wrapping_add(0x49), 0);
        s.put(r);
    }
}
unsafe fn e_6e8700(r: &mut Pushad, a: *const u32) {
    unsafe { vf1_85d0(r, a) }
}
unsafe fn e_6e88a0(r: &mut Pushad, a: *const u32) {
    unsafe { vf1_85d0(r, a) }
}
unsafe fn e_6e8b10(r: &mut Pushad, a: *const u32) {
    unsafe { vf1_85d0(r, a) }
}

// --- 0x006E8880 distant_human_character::vf0 -------------------------------------------------------

unsafe fn e_6e8880(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx;
        stb(t + 8, 0);
        stb(t + 0x49, 0);
        st(t + 0x4C, 0);
        st(t + 0x50, 0);
        st(t + 0x58, 0);
        st(t + 0x60, 0xFFFF_FFFF);
        st(t + 4, 2);
        r.eax = 0;
    }
}

// --- 0x006E8AC0 human_character::vf0 ---------------------------------------------------------------

unsafe fn e_6e8ac0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx;
        stb(t + 8, 0);
        stb(t + 0x49, 0);
        st(t + 0x4C, 0);
        st(t + 0x50, 0);
        st(t + 0x58, 0);
        st(t + 0x60, 0xFFFF_FFFF);
        st(t + 4, 1);
        st(t + 0x64, 0x00DC_5797);
        st(t + 0x68, 0);
        st(t + 0x70, 0xFFFF_FFFF);
        st(t + 0x74, 0xFFFF_FFFF);
        st(t + 0xFC, 0);
        st(t + 0x180, 0);
        st(t + 0x204, 0);
        st(t + 0x288, 0);
        r.eax = 0;
        r.edx = 0xFFFF_FFFF;
    }
}

// --- 0x0074F0C0 horizontal_text_widget::vf5 ----------------------------------------------------------

unsafe fn e_74f0c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let i = arg(a, 0);
        r.eax = ld(r.ecx.wrapping_add(i.wrapping_mul(4)).wrapping_add(0x10));
    }
}

// --- 0x007685A0 thin_control_text::vf1 ---------------------------------------------------------------

unsafe fn e_7685a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        if rb(a as usize) == 1 {
            let this = r.ecx;
            vc!(s, this, 0xC, &im(r, a, &[]));
        }
        s.put(r);
    }
}

// --- 0x00784180 cell_spawn_group::register_member_human ---------------------------------------------

unsafe fn e_784180(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let (sesi, sedi) = (r.esi, r.edi);
        s.esi = this;
        let z = ld(this + 0x200) == 0;
        stb(this + 0x204, 0);
        if !z {
            let obj = arg(a, 0);
            s.edi = obj;
            s.eax = ld(this);
            s.edx = ld(s.eax);
            let f = s.edx as usize;
            s.call(f, &im(r, a, &[obj, sedi, sesi]));
            let v = ld(obj + 0x44);
            s.eax = v;
            st(this + 0x60, v);
            st(this + 0x200, 2);
        }
        s.put(r);
    }
}

// --- 0x007845A0 cell_spawn_group::get_type_id --------------------------------------------------------

unsafe fn e_7845a0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        r.eax = ld(r.ecx + 0x238);
    }
}

// --- 0x007845B0 cell_spawn_group::get_template_override ----------------------------------------------

unsafe fn e_7845b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        'out: {
            if ld(this + 0x230) != 0xB {
                s.eax = 0;
                break 'out;
            }
            let e = vc!(s, this, 0x18, &im(r, a, &[0]));
            if e == 0 {
                s.eax = 0;
                break 'out;
            }
            s.eax = ld(e + 8);
            let e = s.call(0x0078_7E40, &im(r, a, &[]));
            if e == 0 {
                s.eax = 0;
                break 'out;
            }
            let p = ld(e + 0x2C);
            s.eax = ld(p + 0xC);
        }
        s.put(r);
    }
}

// --- 0x007845E0 cell_spawn_group::is_eligible_to_spawn -----------------------------------------------

unsafe fn e_7845e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        if ldb(this + 0x204) == 0 {
            s.eax = 0;
        } else {
            let e = vc!(s, this, 0x38, &im(r, a, &[]));
            s.eax = if (e as i32) > 0 { 1 } else { 0 };
        }
        s.put(r);
    }
}

// --- 0x0078CA30 gsi_x_of_y_indicator::vf3 ------------------------------------------------------------

unsafe fn e_78ca30(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx;
        st(t + 0x28, 0);
        st(t + 0x24, 0);
        st(t + 0x20, 0);
        stb(t + 0x2C, 0);
        stb(t + 0xC, 0);
        stb(t + 0xD, 0);
        let g = rd(0x033D_6308);
        st(t + 8, g);
        st(t + 0x10, 0);
        st(t + 0x14, 0xFFFF_FFFF);
        stb(t + 0x1C, 0);
        st(t + 0x18, 3);
        r.eax = 0;
        r.edx = g;
    }
}

// --- 0x0078CA70 gsi_x_of_y_indicator::vf0 ------------------------------------------------------------

unsafe fn e_78ca70(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let pos = arg(a, 1);
        let buf = arg(a, 0);
        let bl = ldb(this + 0x2C);
        let mut dx = ldw(pos);
        stb(dx.wrapping_add(buf), bl);
        addw(pos, 1);
        dx = ldw(pos);
        let v = ld(this + 0x24);
        st(dx.wrapping_add(buf), v);
        addw(pos, 4);
        dx = ldw(pos);
        let c = ld(this + 0x28);
        st(dx.wrapping_add(buf), c);
        addw(pos, 4);
        r.eax = pos;
        r.ecx = c;
        r.edx = dx;
    }
}

// --- 0x0078CAB0 gsi_x_of_y_indicator::vf1 ------------------------------------------------------------

unsafe fn e_78cab0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let pos = arg(a, 1);
        let buf = arg(a, 0);
        let mut dx = ld(pos);
        let ne = (ldb(buf.wrapping_add(dx)) != 0) as u32;
        dx = set_al(dx, ne);
        stb(this + 0x2C, dx);
        st(pos, ld(pos).wrapping_add(1));
        dx = ld(ld(pos).wrapping_add(buf));
        st(this + 0x20, dx);
        st(pos, ld(pos).wrapping_add(4));
        dx = ld(ld(pos).wrapping_add(buf));
        st(this + 0x28, dx);
        st(pos, ld(pos).wrapping_add(4));
        r.eax = pos;
        r.edx = dx;
    }
}

// --- 0x0078CFD0 gsi_timer::vf3 -----------------------------------------------------------------------

unsafe fn e_78cfd0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx;
        stb(t + 0x20, 0);
        st(t + 0x24, 0);
        st(t + 0x28, 0);
        stb(t + 0x2C, 0);
        stb(t + 0xC, 0);
        stb(t + 0xD, 0);
        let g = rd(0x033D_6308);
        st(t + 8, g);
        st(t + 0x10, 0);
        st(t + 0x14, 0xFFFF_FFFF);
        stb(t + 0x1C, 0);
        st(t + 0x18, 3);
        stb(t + 0x2D, 0);
        r.eax = 0;
        r.edx = g;
    }
}

// --- 0x007FCD40 byte_data_noncompressor::vf3 ---------------------------------------------------------

unsafe fn e_7fcd40(r: &mut Pushad, _a: *const u32) {
    unsafe {
        r.eax = ld(r.ecx + 4).wrapping_mul(8);
    }
}

// --- 0x007FE0A0 float_compressor::vf3 ----------------------------------------------------------------

unsafe fn e_7fe0a0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        r.eax = ld(r.ecx + 4);
    }
}

// --- 0x007FE690 vector3_uncompressed::vf3 ------------------------------------------------------------

unsafe fn e_7fe690(r: &mut Pushad, _a: *const u32) {
    r.eax = 0x60;
}

// --- 0x0080C5C0 multi_session_info_base::vf1 ---------------------------------------------------------

unsafe fn e_80c5c0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx;
        st(t + 0x30, 0);
        stb(t + 0x34, 0);
        st(t + 0x38, 0);
        st(t + 0x3C, 1);
        stb(t + 0x41, 0);
        stb(t + 0x42, 0);
        stb(t + 0x43, 0);
        stb(t + 0x44, 0);
        stb(t + 0x46, 0);
        stb(t + 0x47, 0);
        stb(t + 0x48, 0);
        stb(t + 0x49, 0);
        r.eax = 0;
    }
}


/// `vcall` for an embedded object whose address was computed (`lea ecx, [edi + n]`).
#[inline(always)]
unsafe fn vcall_at(s: &mut St, obj: u32, slot: u32, args: &[u32]) -> u32 {
    unsafe { vcall(s, obj, slot, args) }
}


// --- 0x0078D1C0 gsi_timer::vf0 ----------------------------------------------------------------------

unsafe fn e_78d1c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let (sesi, sedi) = (r.esi, r.edi);
        let buf = arg(a, 0);
        let pos = arg(a, 1);
        let m = if ldb(this + 0x2C) != 0 { 0xFF } else { 0 };
        let mut eax = set_al(r.eax, m);
        eax &= 2;
        let ne = (ldb(this + 0x20) != 0) as u32;
        let dl = ne;
        let al = (eax & 0xFF) | dl;
        let edi = ldw(pos);
        stb(edi.wrapping_add(buf), al);
        addw(pos, 1);
        let off = ldw(pos);
        let v = ld(this + 0x24);
        st(off.wrapping_add(buf), v);
        addw(pos, 4);
        let off2 = ldw(pos);
        s.eax = off;
        s.ecx = off2;
        s.edx = pos;
        s.esi = buf;
        s.edi = edi;
        s.call(0x007F_CA90, &im(r, a, &[sedi, sesi]));
        let c = s.ecx & 0xFFFF;
        st(c.wrapping_add(buf), s.eax);
        addw(pos, 4);
        r.eax = s.eax;
        r.ecx = c;
        r.edx = s.edx;
        r.ebp = s.ebp;
    }
}

// --- 0x0078D210 gsi_timer::vf1 ----------------------------------------------------------------------

unsafe fn e_78d210(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let buf = arg(a, 0);
        let pos = arg(a, 1);
        let p = ld(pos);
        let b = ldb(buf.wrapping_add(p));
        st(pos, p.wrapping_add(1));
        stb(this + 0x20, b & 1);
        stb(this + 0x2C, (b >> 1) & 1);
        let e1 = ld(pos);
        let v1 = ld(buf.wrapping_add(e1));
        st(this + 0x24, v1);
        st(pos, ld(pos).wrapping_add(4));
        let c = ld(pos);
        let v2 = ld(c.wrapping_add(buf));
        let c = c.wrapping_add(4);
        st(pos, c);
        let g = rd(0x0252_A3C8);
        if ldb(this + 0x2C) != 0 {
            st(this + 0x28, g);
            r.eax = g;
            r.ecx = c;
            r.edx = e1;
            return;
        }
        let q = rd(0x0252_8C14);
        let base = if q != 0 { ld(q + 8) } else { rd(0x0212_B160) };
        let d = v2.wrapping_sub(base);
        st(this + 0x24, ld(this + 0x24).wrapping_add(d));
        st(this + 0x28, g);
        r.eax = base;
        r.ecx = c;
        r.edx = g;
    }
}

// --- 0x0078D530 gsi_information_indicator::vf0 -----------------------------------------------------

unsafe fn e_78d530(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (sebx, sesi, sedi, sebp) = (r.ebx, r.esi, r.edi, r.ebp);
        let g = rd(0x033D_6308);
        let ok = ld(this + 0x20) != g && ldb(this + 0x28) == 0;
        let mut eax = set_al(ld(this + 0x20), ok as u32);
        let buf = arg(a, 0);
        let pos = arg(a, 1);
        let mut edx = ldw(pos);
        stb(edx.wrapping_add(buf), eax);
        addw(pos, 1);
        edx = ldw(pos);
        if eax & 0xFF != 0 {
            let c = ld(this + 0x20);
            eax = edx & 0xFFFF;
            st(eax.wrapping_add(buf), c);
            addw(pos, 4);
            r.eax = eax;
            r.ecx = c;
            r.edx = edx;
            return;
        }
        let src = this + 0x28;
        let mut n = 0u32;
        while ldb(src.wrapping_add(n)) != 0 {
            n = n.wrapping_add(1);
        }
        let len = n & 0xFFFF;
        let mut s = St::of(r);
        s.ebp = src;
        s.edi = len;
        s.eax = len;
        s.ecx = (edx & 0xFFFF).wrapping_add(buf);
        s.edx = edx;
        s.ebx = buf;
        s.esi = pos;
        let dst = s.ecx;
        s.call(0x00CA_0850, &im(r, a, &[dst, src, len, sedi, sebp, sesi, sebx]));
        addw(pos, s.edi as u16);
        let w = ldw(pos);
        stb(w.wrapping_add(buf), 0);
        addw(pos, 1);
        r.eax = w;
        r.ecx = s.ecx;
        r.edx = w;
    }
}

// --- 0x007FDC40 byte_data_noncompressor::vf2 --------------------------------------------------------

unsafe fn e_7fdc40(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let a0 = arg(a, 0);
        if a0 == 0 {
            r.eax = set_al(a0, 0);
            return;
        }
        let a1 = arg(a, 1);
        if a1 == 0 {
            r.eax = set_al(a0, 1);
            return;
        }
        let n = ld(this + 4);
        if n == 0 {
            r.eax = set_al(a0, 0);
            r.edx = 0;
            return;
        }
        let mut i = 0u32;
        let mut cl: u32;
        loop {
            let p = a0.wrapping_add(i);
            cl = ldb(p);
            if cl != ldb(a1.wrapping_add(i)) {
                r.eax = set_al(p, 1);
                r.ecx = (r.ecx & !0xFF) | cl;
                r.edx = i;
                return;
            }
            i += 1;
            if i >= n {
                break;
            }
        }
        r.eax = set_al(a0.wrapping_add(i), 0);
        r.ecx = (r.ecx & !0xFF) | cl;
        r.edx = i;
    }
}

// --- 0x007FDDB0 bit_data_noncompressor::vf2 ---------------------------------------------------------

unsafe fn e_7fddb0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let a0 = arg(a, 0);
        r.edx = a0;
        if a0 == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let a1 = arg(a, 1);
        if a1 == 0 {
            r.eax = set_al(r.eax, 1);
            return;
        }
        let n = ld(this + 8);
        let mut cnt = 0u32;
        if n != 0 {
            let mut e = a0;
            let diff = a1.wrapping_sub(a0);
            loop {
                if ldb(e) != ldb(e.wrapping_add(diff)) {
                    r.eax = set_al(e, 1);
                    r.ecx = cnt;
                    return;
                }
                cnt += 1;
                e = e.wrapping_add(1);
                if cnt >= n {
                    break;
                }
            }
        }
        let c = ld(this + 0xC);
        let mask = (1u32 << (c & 31)).wrapping_sub(1);
        let b1 = ldb(n.wrapping_add(a0)) & mask & 0xFF;
        let b2 = ldb(n.wrapping_add(a1)) & mask & 0xFF;
        r.ecx = (c & !0xFF) | b1;
        r.edx = (a0 & !0xFF) | b2;
        r.eax = set_al(mask, (b1 != b2) as u32);
    }
}



// --- 0x007FE830 orientation_heading_compressor::vf3 (tail jump) -------------------------------------

unsafe fn e_7fe830(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        s.ecx = r.ecx.wrapping_add(4);
        s.eax = ld(s.ecx);
        st(a as u32, 0);
        s.edx = ld(s.eax + 0xC);
        let f = s.edx as usize;
        s.call(f, &im(r, a, &[]));
        s.put_all(r);
    }
}

// --- 0x00810E30 pc_multi_session_info::vf1 ----------------------------------------------------------

unsafe fn e_810e30(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let (sebx, sesi) = (r.ebx, r.esi);
        let dst = this + 0x59;
        st(this + 0x30, 0);
        stb(this + 0x34, 0);
        st(this + 0x38, 0);
        st(this + 0x3C, 1);
        stb(this + 0x41, 0);
        stb(this + 0x42, 0);
        stb(this + 0x43, 0);
        stb(this + 0x44, 0);
        stb(this + 0x46, 0);
        stb(this + 0x47, 0);
        stb(this + 0x48, 0);
        stb(this + 0x49, 0);
        s.ebx = 0;
        s.esi = dst;
        s.call(0x00CA_0BC0, &im(r, a, &[dst, 0, 0x29, sesi, sebx]));
        stb(dst, 0);
        s.put(r);
    }
}

// --- 0x00810E70 pc_multi_session_info::vf2 ----------------------------------------------------------

unsafe fn e_810e70(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let src0 = arg(a, 0);
        let mut s = St::of(r);
        let (sebx, sebp, sesi, sedi) = (r.ebx, r.ebp, r.esi, r.edi);
        s.ebp = src0;
        s.ebx = this;
        s.call(0x0080_C5F0, &im(r, a, &[src0, sedi, sesi, sebp, sebx]));
        let (d, sr) = (s.ebx, s.ebp);
        let eax0 = ld(sr + 0x4C);
        st(d + 0x4C, eax0);
        st(d + 0x50, ld(sr + 0x50));
        let edx0 = ld(sr + 0x54);
        st(d + 0x54, edx0);
        st(d + 0x59, 0);
        std::ptr::copy(((sr + 0x59) as usize) as *const u8, ((d + 0x59) as usize) as *mut u8, 41);
        let al = ldb(sr + 0x58);
        stb(d + 0x58, al);
        let cl = ldb(sr + 0x82);
        stb(d + 0x82, cl);
        let dl = ldb(sr + 0x86);
        stb(d + 0x86, dl);
        let ax = ldw(sr + 0x84);
        stw(d + 0x84, ax);
        r.eax = (set_al(eax0, al) & !0xFFFF) | ax;
        r.ecx = cl;
        r.edx = set_al(edx0, dl);
    }
}

// --- 0x00810EE0 pc_multi_session_info::vf3 ----------------------------------------------------------

unsafe fn e_810ee0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut e = arg(a, 0).wrapping_add(0x59);
        let mut c = r.ecx.wrapping_add(0x59);
        let mut d = 0x29u32;
        let res: u32;
        'done: {
            loop {
                if ld(c) != ld(e) {
                    break;
                }
                d = d.wrapping_sub(4);
                e = e.wrapping_add(4);
                c = c.wrapping_add(4);
                if d >= 4 {
                    continue;
                }
                if d == 0 {
                    res = 0;
                    break 'done;
                }
                break;
            }
            for blk in 0..4 {
                let diff = (ldb(c) as i32) - (ldb(e) as i32);
                if diff != 0 {
                    res = if diff > 0 { 1 } else { 0xFFFF_FFFF };
                    break 'done;
                }
                if blk == 3 {
                    res = 0;
                    break 'done;
                }
                d = d.wrapping_sub(1);
                e = e.wrapping_add(1);
                c = c.wrapping_add(1);
                if d == 0 {
                    res = 0;
                    break 'done;
                }
            }
            res = 0;
        }
        r.eax = res;
        r.ecx = c;
        r.edx = d;
    }
}

// --- 0x00810F70 pc_multi_session_info::vf4 ----------------------------------------------------------

unsafe fn e_810f70(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let buf = arg(a, 0);
        let pos = arg(a, 1);
        let (sebx, sesi, sedi) = (r.ebx, r.esi, r.edi);
        let mut s = St::of(r);
        let mut o = ldw(pos);
        st(o.wrapping_add(buf), ld(this + 4));
        st(o.wrapping_add(buf).wrapping_add(4), ld(this + 8));
        addw(pos, 8);
        o = ldw(pos);
        let e12 = ld(this + 0xC);
        let e16 = ld(this + 0x10);
        st(o.wrapping_add(buf), e12);
        st(o.wrapping_add(buf).wrapping_add(4), e16);
        addw(pos, 8);
        o = ldw(pos);
        let e40 = ld(this + 0x28);
        st(o.wrapping_add(buf), e40);
        addw(pos, 4);
        let vt = ld(this);
        s.esi = vt;
        s.ebx = e16;
        s.edi = e40;
        s.eax = ld(vt + 0x28);
        s.edx = buf;
        let f = s.eax as usize;
        s.call(f, &im(r, a, &[buf, pos, sedi, sesi, sebx]));
        s.put(r);
    }
}

// --- 0x00810FD0 pc_multi_session_info::vf5 ----------------------------------------------------------

unsafe fn e_810fd0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (sesi, sedi) = (r.esi, r.edi);
        let a0 = arg(a, 0);
        let a1 = arg(a, 1);
        let mut s = St::of(r);
        s.edx = a1;
        s.esi = a0;
        s.edi = this;
        s.eax = this + 4;
        s.call(0x0081_7810, &im(r, a, &[sedi, sesi]));
        s.eax = ld(this);
        let (p1, p0) = (s.edx, s.esi);
        s.edx = ld(s.eax + 0x2C);
        s.ecx = this;
        let f = s.edx as usize;
        s.call(f, &im(r, a, &[p0, p1, sedi, sesi]));
        s.put(r);
    }
}

// --- 0x008110D0 pc_multi_session_info::vf7 ----------------------------------------------------------

unsafe fn e_8110d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let buf = arg(a, 0);
        let pos = arg(a, 1);
        let p0 = ld(pos);
        let w = ldw(p0.wrapping_add(buf));
        st(pos, p0.wrapping_add(2));
        stb(this + 0x41, w & 1);
        stb(this + 0x42, (w >> 1) & 1);
        stb(this + 0x43, (w >> 2) & 1);
        stb(this + 0x46, (w >> 3) & 1);
        stb(this + 0x44, (w >> 4) & 1);
        stb(this + 0x47, (w >> 5) & 1);
        stb(this + 0x49, (w >> 6) & 1);
        stb(this + 0x45, (w >> 8) & 1);
        stb(this + 0x40, (w >> 7) & 1);
        let p = ld(pos);
        let dl = ldb(p.wrapping_add(buf));
        let p = p.wrapping_add(1);
        st(pos, p);
        let bl = ldb(p.wrapping_add(buf));
        let p = p.wrapping_add(1);
        st(pos, p);
        stb(this + 0x34, (dl != 0) as u32);
        st(this + 0x38, bl);
        let p = ld(pos);
        let sx = (ldb(p.wrapping_add(buf)) as u8 as i8) as i32 as u32;
        st(this + 0x3C, sx);
        st(pos, ld(pos).wrapping_add(1));
        r.eax = p;
        r.edx = sx;
    }
}



// --- 0x008112D0 pc_multi_session_info::vf11 ---------------------------------------------------------

unsafe fn e_8112d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let buf = arg(a, 0);
        let pos = arg(a, 1);
        let mut p = ld(pos);
        let b0 = ldb(p.wrapping_add(buf));
        stb(this + 0x2C, b0);
        p = p.wrapping_add(1);
        st(pos, p);
        let b1 = ldb(ld(pos).wrapping_add(buf));
        stb(this + 0x58, b1);
        p = ld(pos).wrapping_add(1);
        st(pos, p);
        for i in 0..12u32 {
            let b = ldb(p.wrapping_add(buf));
            stb(this + 0x4C + i, b);
            st(pos, ld(pos).wrapping_add(1));
            p = ld(pos);
        }
        let mut cl = 0u32;
        for i in 0..0x29u32 {
            cl = ldb(p.wrapping_add(buf));
            stb(this + 0x59 + i, cl);
            st(pos, ld(pos).wrapping_add(1));
            p = ld(pos);
        }
        r.eax = pos;
        r.ecx = cl;
        r.edx = 0x29;
    }
}

/// The condition bits and sticky flags (IE, DE) of `fld a; fld b; fcom` style compares of two f32 values:
/// returns (C3/C2/C0 bits of the status word, IE | DE). `a` is ST0 (compared against `b`).
fn cmp_sw(a: u32, b: u32) -> (u32, u32) {
    let (fa, fb) = (f32::from_bits(a), f32::from_bits(b));
    let mut fl = 0;
    for v in [a, b] {
        if v & 0x7F80_0000 == 0 && v & 0x007F_FFFF != 0 {
            fl |= 2; // denormal operand
        }
    }
    if fa.is_nan() || fb.is_nan() {
        return (0x4500, fl | 1);
    }
    let cc = if fa < fb {
        0x0100
    } else if fa == fb {
        0x4000
    } else {
        0
    };
    (cc, fl)
}

// --- 0x00769130 thin_control_group::vf1 ------------------------------------------------------------

unsafe fn e_769130(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let sedi = r.edi;
        s.edi = this;
        if ldb(s.edi + 0x60) != 0 {
            if ldb(s.edi + 0x14) != 0 {
                stb(s.edi + 0x14, 0);
                st(s.edi + 0x70, 0x00E1_B3D0);
            } else {
                stb(s.edi + 0x14, 1);
                st(s.edi + 0x70, 0x00E1_B3CC);
            }
        }
        if rb(a as usize) == 1 {
            vc!(s, s.edi, 0xC, &im(r, a, &[sedi]));
        }
        vc!(s, s.edi + 0x24, 4, &im(r, a, &[0, sedi]));
        vc!(s, s.edi + 0x4C, 4, &im(r, a, &[0, sedi]));
        if ldb(s.edi + 0x14) != 0 {
            let sesi = r.esi;
            s.esi = ld(s.edi + 0x80);
            if s.esi != 0 {
                loop {
                    vc!(s, s.esi, 4, &im(r, a, &[1, sesi, sedi]));
                    s.esi = ld(s.esi + 0x18);
                    if s.esi == ld(s.edi + 0x80) || s.esi == 0 {
                        break;
                    }
                }
            }
        }
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebp = s.ebp;
    }
}

// --- 0x00768DF0 thin_control_toggle_button::vf1 ----------------------------------------------------

unsafe fn e_768df0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let sesi = r.esi;
        s.esi = this;
        if rb(a as usize) == 1 {
            vc!(s, s.esi, 0xC, &im(r, a, &[sesi, this]));
        }
        let eax = rd(0x0234_F468);
        let mut v1 = (eax as i32) as f64;
        s.edx &= !0xFF;
        stb(s.esi + 0x14, 0);
        stb(s.esi + 0x2C, 0);
        let cl = rb(0x0234_F471);
        if (eax as i32) < 0 {
            v1 += rf(0x00E5_BFD8) as f64;
        }
        let eax2 = rd(0x0234_F464);
        let v1f = v1 as f32;
        // fstp dword [esp + 0xc]: overwrites the caller's first argument slot
        wf(a as usize, v1f);
        let mut v2 = (eax2 as i32) as f64;
        if (eax2 as i32) < 0 {
            v2 += rf(0x00E5_BFD8) as f64;
        }
        let v2f = v2 as f32;
        // fstp dword [esp + 4]: overwrites the saved ECX, which `pop ecx` reloads
        s.eax = eax2;
        s.ecx = v2f.to_bits();
        // sticky status flags: PE from the two roundings, IE / DE from the compares
        let mut sticky: u32 = 0;
        if v1f as f64 != v1 || v2f as f64 != v2 {
            sticky |= 0x20;
        }
        let (b1, b2) = (v1f.to_bits(), v2f.to_bits());
        let mut sw;
        'out: {
            let (cc, fl) = cmp_sw(rd(s.esi as usize + 0xC), b1);
            sticky |= fl;
            sw = 0x3800 | cc;
            if cc == 0x0100 {
                break 'out;
            }
            let (cc, fl) = cmp_sw(rd(s.esi as usize + 4), b1);
            sticky |= fl;
            sw = cc;
            if cc == 0 {
                break 'out;
            }
            let (cc, fl) = cmp_sw(rd(s.esi as usize + 0x10), b2);
            sticky |= fl;
            sw = 0x3800 | cc;
            if cc == 0x0100 {
                break 'out;
            }
            let (cc, fl) = cmp_sw(rd(s.esi as usize + 8), b2);
            sticky |= fl;
            sw = cc;
            if cc == 0 {
                break 'out;
            }
            stb(s.esi + 0x2C, 1);
            if cl == 0 {
                break 'out;
            }
            stb(s.esi + 0x14, 1);
            let p = ld(s.esi + 0x24);
            let z = (ldb(p) == 0) as u32;
            stb(p, z);
        }
        r.eax = (eax2 & 0xFFFF_0000) | (sw | sticky);
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebp = s.ebp;
    }
}

// --- 0x007FE360 vector3_compressor::vf3 -------------------------------------------------------------

unsafe fn e_7fe360(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let (sebx, sesi, sedi) = (r.ebx, r.esi, r.edi);
        s.esi = this;
        s.edi = this + 0x44;
        vc!(s, s.esi + 0x24, 0xC, &im(r, a, &[0, sedi, sesi, sebx]));
        s.ebx = s.eax;
        vc!(s, s.edi, 0xC, &im(r, a, &[0, sedi, sesi, sebx]));
        s.edi = s.ebx.wrapping_add(s.eax);
        vc!(s, s.esi + 4, 0xC, &im(r, a, &[0, sedi, sesi, sebx]));
        r.eax = s.eax.wrapping_add(s.edi);
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebp = s.ebp;
    }
}

// --- 0x007FE570 vector2_compressor::vf3 -------------------------------------------------------------

unsafe fn e_7fe570(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let (sesi, sedi) = (r.esi, r.edi);
        s.esi = this + 0x24;
        vc!(s, this + 4, 0xC, &im(r, a, &[0, sedi, sesi]));
        s.edi = s.eax;
        vc!(s, s.esi, 0xC, &im(r, a, &[0, sedi, sesi]));
        r.eax = s.eax.wrapping_add(s.edi);
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebp = s.ebp;
    }
}

// --- 0x00811180 pc_multi_session_info::vf8 ----------------------------------------------------------

unsafe fn e_811180(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (sebx, sesi, sedi) = (r.ebx, r.esi, r.edi);
        let a0 = arg(a, 0);
        let a1 = arg(a, 1);
        let mut s = St::of(r);
        s.ebx = a0;
        s.edi = a1;
        s.esi = this;
        vc!(s, this, 0x10, &im(r, a, &[a0, a1, sedi, sesi, sebx]));
        // the original keeps ECX = ESI for the second call (the vcall helper sets ECX = this)
        let (b, d, e) = (s.ebx, s.edi, s.esi);
        vc!(s, e, 0x18, &im(r, a, &[b, d, sedi, sesi, sebx]));
        let w = ldw(s.edi);
        s.eax = w;
        let cl = ldb(s.esi + 0x30);
        s.ecx = set_al(s.ecx, cl);
        stb(w.wrapping_add(s.ebx), cl);
        addw(s.edi, 1);
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebp = s.ebp;
    }
}

/// First virtual call of vf8 / vf9: `eax = [esi]; edx = [eax + slot]; push edi; push ebx; call edx`
/// (ECX stays as it was).
#[inline(always)]

// --- 0x008111C0 pc_multi_session_info::vf9 ----------------------------------------------------------

unsafe fn e_8111c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let (sebx, sesi, sedi) = (r.ebx, r.esi, r.edi);
        let a0 = arg(a, 0);
        let a1 = arg(a, 1);
        let mut s = St::of(r);
        s.ebx = a0;
        s.edi = a1;
        s.esi = this;
        vc!(s, this, 0x14, &im(r, a, &[a0, a1, sedi, sesi, sebx]));
        let (b, d, e) = (s.ebx, s.edi, s.esi);
        vc!(s, e, 0x1C, &im(r, a, &[b, d, sedi, sesi, sebx]));
        let p = ld(s.edi);
        let bl = ldb(p.wrapping_add(s.ebx));
        st(s.edi, p.wrapping_add(1));
        st(s.esi + 0x30, bl);
        r.eax = bl;
        r.ecx = s.ecx;
        r.edx = s.edx;
        r.ebp = s.ebp;
    }
}

// --- generated small families (deltacomp_state_data_impl<> accessors, constant stubs, vf16 tail jumps) ---
unsafe fn e_85a7d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(0xec);
    }
}
unsafe fn e_85a830(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(0xec);
    }
}
unsafe fn e_85a8a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(0xec);
    }
}
unsafe fn e_869f60(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(0x108);
    }
}
unsafe fn e_869fc0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(0x108);
    }
}
unsafe fn e_86a030(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(0x108);
    }
}
unsafe fn e_845dd0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let x = arg(a, 0);
        let d = x.wrapping_mul(15);
        r.edx = d;
        r.eax = r.ecx.wrapping_add(d.wrapping_mul(4)).wrapping_add(0x44);
    }
}
unsafe fn e_845e30(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let x = arg(a, 0);
        let d = x.wrapping_mul(15);
        r.edx = d;
        r.eax = r.ecx.wrapping_add(d.wrapping_mul(4)).wrapping_add(0x44);
    }
}
unsafe fn e_845ea0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let x = arg(a, 0);
        let d = x.wrapping_mul(15);
        r.edx = d;
        r.eax = r.ecx.wrapping_add(d.wrapping_mul(4)).wrapping_add(0x44);
    }
}
unsafe fn e_84f310(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let x = arg(a, 0);
        let d = x.wrapping_mul(15);
        r.edx = d;
        r.eax = r.ecx.wrapping_add(d.wrapping_mul(4)).wrapping_add(0x44);
    }
}
unsafe fn e_84f370(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let x = arg(a, 0);
        let d = x.wrapping_mul(15);
        r.edx = d;
        r.eax = r.ecx.wrapping_add(d.wrapping_mul(4)).wrapping_add(0x44);
    }
}
unsafe fn e_84f3e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let x = arg(a, 0);
        let d = x.wrapping_mul(15);
        r.edx = d;
        r.eax = r.ecx.wrapping_add(d.wrapping_mul(4)).wrapping_add(0x44);
    }
}
unsafe fn e_85a7e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = arg(a, 0).wrapping_mul(0xE8).wrapping_add(r.ecx).wrapping_add(0xF0);
    }
}
unsafe fn e_85a840(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = arg(a, 0).wrapping_mul(0xE8).wrapping_add(r.ecx).wrapping_add(0xF0);
    }
}
unsafe fn e_85a8b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = arg(a, 0).wrapping_mul(0xE8).wrapping_add(r.ecx).wrapping_add(0xF0);
    }
}
unsafe fn e_85e830(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = (arg(a, 0) << 6).wrapping_add(r.ecx).wrapping_add(0x48);
    }
}
unsafe fn e_85e880(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = (arg(a, 0) << 6).wrapping_add(r.ecx).wrapping_add(0x48);
    }
}
unsafe fn e_85e8e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = (arg(a, 0) << 6).wrapping_add(r.ecx).wrapping_add(0x48);
    }
}
unsafe fn e_869f70(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = (arg(a, 0) << 8).wrapping_add(r.ecx).wrapping_add(0x110);
    }
}
unsafe fn e_869fd0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = (arg(a, 0) << 8).wrapping_add(r.ecx).wrapping_add(0x110);
    }
}
unsafe fn e_86a040(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = (arg(a, 0) << 8).wrapping_add(r.ecx).wrapping_add(0x110);
    }
}
unsafe fn e_86d6e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = arg(a, 0).wrapping_mul(0x34).wrapping_add(r.ecx).wrapping_add(0x3C);
    }
}
unsafe fn e_86d730(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = arg(a, 0).wrapping_mul(0x34).wrapping_add(r.ecx).wrapping_add(0x3C);
    }
}
unsafe fn e_86d790(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = arg(a, 0).wrapping_mul(0x34).wrapping_add(r.ecx).wrapping_add(0x3C);
    }
}
unsafe fn e_870720(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = arg(a, 0).wrapping_mul(0x34).wrapping_add(r.ecx).wrapping_add(0x3C);
    }
}
unsafe fn e_870770(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = arg(a, 0).wrapping_mul(0x34).wrapping_add(r.ecx).wrapping_add(0x3C);
    }
}
unsafe fn e_8707d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = arg(a, 0).wrapping_mul(0x34).wrapping_add(r.ecx).wrapping_add(0x3C);
    }
}
unsafe fn e_845df0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x80);
    }
}
unsafe fn e_845e50(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x224);
    }
}
unsafe fn e_845ec0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x314);
    }
}
unsafe fn e_84f330(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x80);
    }
}
unsafe fn e_84f390(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x224);
    }
}
unsafe fn e_84f400(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x314);
    }
}
unsafe fn e_85a800(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x1d8);
    }
}
unsafe fn e_85a860(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x830);
    }
}
unsafe fn e_85a8d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0xbd0);
    }
}
unsafe fn e_85e840(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x88);
    }
}
unsafe fn e_85e890(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x248);
    }
}
unsafe fn e_85e8f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x348);
    }
}
unsafe fn e_869f90(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x210);
    }
}
unsafe fn e_869ff0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x910);
    }
}
unsafe fn e_86a060(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0xd10);
    }
}
unsafe fn e_86d6f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x70);
    }
}
unsafe fn e_86d740(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x1dc);
    }
}
unsafe fn e_86d7a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x2ac);
    }
}
unsafe fn e_870730(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x70);
    }
}
unsafe fn e_870780(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x1dc);
    }
}
unsafe fn e_8707e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = r.ecx.wrapping_add(arg(a, 0).wrapping_mul(2)).wrapping_add(0x2ac);
    }
}
unsafe fn e_8124b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0x2;
    }
}
unsafe fn e_8124c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0x2;
    }
}
unsafe fn e_8124e0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0x2;
    }
}
unsafe fn e_8124f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0x2;
    }
}
unsafe fn e_858690(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0x30;
    }
}
unsafe fn e_858f40(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0xf8;
    }
}
unsafe fn e_859780(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0x140;
    }
}
unsafe fn e_861b90(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0x28;
    }
}
unsafe fn e_861e50(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0x30;
    }
}
unsafe fn e_861f40(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0x70;
    }
}
unsafe fn e_879510(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0x28;
    }
}
unsafe fn e_812210(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = 0xffffffff;
    }
}
unsafe fn e_811a80(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        r.eax = ld(r.ecx + 0x1040);
    }
}
unsafe fn e_845500(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let al = rb(0x0252_8B49) as u32;
        let mut s = St::of(r);
        s.eax = set_al(s.eax, al);
        let t = if al != 0 { 0x846d20 } else if rd(0x00E8_C438) == 8 { 0x846180 } else { 0x846750 };
        s.call(t, &im(r, a, &[]));
        s.put_all(r);
    }
}
unsafe fn e_84df70(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let al = rb(0x0252_8B49) as u32;
        let mut s = St::of(r);
        s.eax = set_al(s.eax, al);
        let t = if al != 0 { 0x850260 } else if rd(0x00E8_C438) == 8 { 0x84f6c0 } else { 0x84fc90 };
        s.call(t, &im(r, a, &[]));
        s.put_all(r);
    }
}
unsafe fn e_857a20(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let al = rb(0x0252_8B49) as u32;
        let mut s = St::of(r);
        s.eax = set_al(s.eax, al);
        let t = if al != 0 { 0x85bc00 } else if rd(0x00E8_C438) == 8 { 0x85b060 } else { 0x85b630 };
        s.call(t, &im(r, a, &[]));
        s.put_all(r);
    }
}
unsafe fn e_85e240(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let al = rb(0x0252_8B49) as u32;
        let mut s = St::of(r);
        s.eax = set_al(s.eax, al);
        let t = if al != 0 { 0x85f920 } else if rd(0x00E8_C438) == 8 { 0x85ed80 } else { 0x85f350 };
        s.call(t, &im(r, a, &[]));
        s.put_all(r);
    }
}
unsafe fn e_869a40(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let al = rb(0x0252_8B49) as u32;
        let mut s = St::of(r);
        s.eax = set_al(s.eax, al);
        let t = if al != 0 { 0x86af30 } else if rd(0x00E8_C438) == 8 { 0x86a330 } else { 0x86a930 };
        s.call(t, &im(r, a, &[]));
        s.put_all(r);
    }
}
unsafe fn e_86d4c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let al = rb(0x0252_8B49) as u32;
        let mut s = St::of(r);
        s.eax = set_al(s.eax, al);
        let t = if al != 0 { 0x86e5b0 } else if rd(0x00E8_C438) == 8 { 0x86da60 } else { 0x86e030 };
        s.call(t, &im(r, a, &[]));
        s.put_all(r);
    }
}
unsafe fn e_870510(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let al = rb(0x0252_8B49) as u32;
        let mut s = St::of(r);
        s.eax = set_al(s.eax, al);
        let t = if al != 0 { 0x8715f0 } else if rd(0x00E8_C438) == 8 { 0x870aa0 } else { 0x871070 };
        s.call(t, &im(r, a, &[]));
        s.put_all(r);
    }
}
unsafe fn e_878770(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let al = rb(0x0252_8B49) as u32;
        let mut s = St::of(r);
        s.eax = set_al(s.eax, al);
        let t = if al != 0 { 0x87bff0 } else if rd(0x00E8_C438) == 8 { 0x87b450 } else { 0x87ba20 };
        s.call(t, &im(r, a, &[]));
        s.put_all(r);
    }
}
unsafe fn e_872690(r: &mut Pushad, a: *const u32) {
    unsafe {
        let _ = a;
        let mut s = St::of(r);
        s.call(0x008729D0, &im(r, a, &[]));
        s.put_all(r);
    }
}

// --- pc_multi_session helpers -----------------------------------------------------------------------

/// `St` -> the saved registers (EAX / ECX / EDX / EBP only; EBX / ESI / EDI are restored by the original).
#[inline(always)]
fn out4(s: &St, r: &mut Pushad) {
    r.eax = s.eax;
    r.ecx = s.ecx;
    r.edx = s.edx;
    r.ebp = s.ebp;
}

// --- 0x008116D0 pc_multi_session::vf2 ---------------------------------------------------------------

unsafe fn e_8116d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let sesi = r.esi;
        s.esi = this;
        let dst = this + 0xCB8;
        s.eax = dst;
        s.call(0x00CA_0BC0, &im(r, a, &[dst, 0, 0x1E0, sesi]));
        st(s.esi + 0xE98, 0);
        st(s.esi + 0xE9C, 0);
        st(s.esi + 0xEA0, 0);
        let obj = ld(s.esi + 0x10);
        s.eax = obj;
        'ok: {
            'bad: {
                if ldb(obj + 0x47) != 0 && rb(0x0252_7E8F) == 0 {
                    break 'ok;
                }
                if ldb(obj + 0x46) == 0 {
                    break 'ok;
                }
                let cl = rb(0x0252_8B48) as u32;
                s.ecx = set_al(s.ecx, cl);
                if cl == 1 {
                    let dl = rb(0x0252_8B49) as u32;
                    s.edx = set_al(s.edx, dl);
                    if dl == cl {
                        break 'ok;
                    }
                }
                s.edx = 2;
                s.call(0x008C_D1B0, &im(r, a, &[sesi]));
                s.ecx = s.eax;
                if s.ecx == 0 {
                    s.eax = s.edx;
                    break 'bad;
                }
                s.eax = s.esi + 0xF85;
                let arg1 = s.ecx;
                let e = s.call(0x008C_E6C0, &im(r, a, &[arg1, sesi]));
                if e & 0xFF != 0 {
                    break 'ok;
                }
                st(s.esi + 0x103C, 0);
                s.eax = 2;
                break 'bad;
            }
            out4(&s, r);
            return;
        }
        st(s.esi + 0x103C, 1);
        s.eax = 0;
        out4(&s, r);
    }
}

// --- 0x00811770 pc_multi_session::vf3 ---------------------------------------------------------------

unsafe fn e_811770(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let (sesi, sedi) = (r.esi, r.edi);
        s.edi = this;
        s.ecx = rd(0x0252_933C);
        s.esi = s.ecx;
        if s.ecx != 0 {
            loop {
                if ld(s.esi + 0xC) == 4 {
                    if s.edi == ld(s.esi + 0x18) {
                        if ld(s.esi + 0x14) == 1 {
                            s.eax = ld(s.esi + 0x24);
                            s.call(0x008E_2280, &im(r, a, &[sedi, sesi]));
                            s.ecx = rd(0x0252_933C);
                        }
                        st(s.esi + 0x18, 0);
                        st(s.esi + 0x14, 0);
                    }
                    break;
                }
                s.esi = ld(s.esi + 4);
                if s.esi == s.ecx || s.esi == 0 {
                    break;
                }
            }
        }
        s.eax = ld(s.edi + 0xC);
        if ldb(s.eax + 0x46) == 0 {
            s.eax = 0;
            out4(&s, r);
            return;
        }
        if ldb(s.eax + 0x47) != 0 && rb(0x0252_7E8F) == 0 {
            s.eax = 0;
            out4(&s, r);
            return;
        }
        s.eax = s.ecx;
        s.esi = 2;
        if s.ecx != 0 {
            loop {
                if ld(s.eax + 0xC) == s.esi {
                    let node = s.eax;
                    let e = s.call(0x008C_E750, &im(r, a, &[node, sedi, sesi]));
                    if e & 0xFF != 0 {
                        st(s.edi + 0x103C, 4);
                        s.eax = 1;
                        out4(&s, r);
                        return;
                    }
                    break;
                }
                s.eax = ld(s.eax + 4);
                if s.eax == s.ecx || s.eax == 0 {
                    break;
                }
            }
        }
        s.eax = s.esi;
        out4(&s, r);
    }
}

// --- 0x00811820 pc_multi_session::vf4 ---------------------------------------------------------------

unsafe fn e_811820(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let (sesi, sedi) = (r.esi, r.edi);
        s.edi = this;
        let head = rd(0x0252_933C);
        s.eax = head;
        s.esi = head;
        'call: {
            if head == 0 {
                break 'call;
            }
            s.ecx = 4;
            loop {
                if ld(s.esi + 0xC) == s.ecx {
                    if s.edi != ld(s.esi + 0x18) {
                        break 'call;
                    }
                    let o = ld(s.edi + 0xC);
                    s.eax = o;
                    if ldb(o + 0x45) != 0 {
                        break 'call;
                    }
                    let cl = rb(0x0252_8B48) as u32;
                    s.ecx = set_al(s.ecx, cl);
                    if cl == 1 {
                        let dl = rb(0x0252_8B49) as u32;
                        s.edx = set_al(s.edx, dl);
                        if dl == cl {
                            break 'call;
                        }
                    }
                    if ld(s.esi + 0x14) == 1 {
                        s.eax = ld(s.esi + 0x24);
                        s.call(0x008E_2280, &im(r, a, &[sedi, sesi]));
                    }
                    st(s.esi + 0x18, 0);
                    st(s.esi + 0x14, 0);
                    break 'call;
                }
                s.esi = ld(s.esi + 4);
                if s.esi == head {
                    break 'call;
                }
                if s.esi == 0 {
                    break 'call;
                }
            }
        }
        let o = s.edi;
        vc!(s, o, 0x50, &im(r, a, &[sedi, sesi]));
        s.eax = 0;
        out4(&s, r);
    }
}

// --- 0x008118A0 pc_multi_session::vf5 ---------------------------------------------------------------

unsafe fn e_8118a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        vc!(s, this, 0x50, &im(r, a, &[]));
        s.eax = 0;
        out4(&s, r);
    }
}

// --- 0x008118B0 pc_multi_session::vf6 ---------------------------------------------------------------

unsafe fn e_8118b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let (sesi, sedi) = (r.esi, r.edi);
        s.edi = this;
        let head = rd(0x0252_933C);
        s.eax = head;
        s.esi = head;
        if head != 0 {
            s.ecx = 4;
            loop {
                if ld(s.esi + 0xC) == s.ecx {
                    if s.edi == ld(s.esi + 0x18) {
                        if ld(s.esi + 0x14) == 1 {
                            s.eax = ld(s.esi + 0x24);
                            s.call(0x008E_2280, &im(r, a, &[sedi, sesi]));
                        }
                        st(s.esi + 0x18, 0);
                        st(s.esi + 0x14, 0);
                    }
                    break;
                }
                s.esi = ld(s.esi + 4);
                if s.esi == head || s.esi == 0 {
                    break;
                }
            }
        }
        let o = ld(s.edi + 0xC);
        s.eax = o;
        if ldb(o + 0x47) == 0 && ldb(o + 0x46) != 0 {
            s.edx = 2;
            s.call(0x008C_D1B0, &im(r, a, &[sedi, sesi]));
            if s.eax == 0 {
                s.eax = s.edx;
                out4(&s, r);
                return;
            }
            s.edi = s.eax;
            s.call(0x008C_E660, &im(r, a, &[sedi, sesi]));
        }
        s.eax = 0;
        out4(&s, r);
    }
}

// --- 0x00811CA0 pc_multi_session::vf16 --------------------------------------------------------------

unsafe fn e_811ca0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let sesi = r.esi;
        s.esi = this;
        let v = ld(this + 0xEF8);
        s.eax = v;
        s.call(0x00C2_354A, &im(r, a, &[v, sesi]));
        let o = arg(a, 0);
        s.ecx = o;
        st(o, s.eax);
        s.eax = 0;
        stw(o + 4, 0x1068);
        if ldb(this + 0x3F8) != 0 {
            stb(o + 6, 0xFF);
        } else {
            let dl = ldb(this + 0xEFC);
            s.edx = set_al(s.edx, dl);
            stb(o + 6, dl);
        }
        out4(&s, r);
    }
}

// --- 0x00811CE0 pc_multi_session::vf15 --------------------------------------------------------------

unsafe fn e_811ce0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let this = r.ecx;
        let o = ld(this + 0x404);
        let dl = ldb(o + 0x2E);
        stb(this + 0xEFC, dl);
        r.eax = o;
        r.edx = set_al(r.edx, dl);
    }
}

// --- 0x00811E60 pc_multi_session::vf18 --------------------------------------------------------------

unsafe fn e_811e60(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let mut s = St::of(r);
        let (sesi, sedi) = (r.esi, r.edi);
        s.esi = this;
        let mut go = rb(0x0252_7E8F) != 0;
        if !go {
            let o = ld(this + 0xC);
            s.eax = o;
            if ldb(o + 0x47) == 0 && rd(0x0252_9334) == 4 {
                go = true;
            }
        }
        if go {
            let a0 = arg(a, 0);
            s.edi = a0;
            s.call(0x008C_DB60, &im(r, a, &[a0, sedi, sesi]));
            s.ecx = ld(s.esi + 0xC);
            s.edx = ld(s.esi + 0x30);
            if s.edx == ld(s.ecx + 0x38) {
                let o = s.esi;
                vc!(s, o, 0x50, &im(r, a, &[sedi, sesi]));
            }
            s.ecx = ld(s.esi + 0x400);
            s.eax = s.edi;
            s.call(0x0081_1CF0, &im(r, a, &[sedi, sesi]));
        }
        s.eax = 0;
        out4(&s, r);
    }
}

// --- 0x0084E2C0 mover_data_compressor::vf2 ----------------------------------------------------------

unsafe fn e_84e2c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let a0 = arg(a, 0);
        let a1 = arg(a, 1);
        if a0 == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        if a1 == 0 {
            r.eax = set_al(r.eax, 1);
            return;
        }
        let mut s = St::of(r);
        let (sebx, sebp, sedi, sesi) = (r.ebx, r.ebp, r.edi, r.esi);
        s.ebx = a0;
        s.ebp = this;
        s.edi = a1;
        s.eax = ld(ld(this + 4) + 8);
        s.ecx = this + 4;
        s.edx = a1 + 0x34;
        s.esi = a0 + 0x34;
        let f = s.eax as usize;
        s.call(f, &im(r, a, &[a0 + 0x34, a1 + 0x34, sesi, sedi, sebp, sebx]));
        let flag = ldb(s.esi) & 8;
        stb(a as u32, s.eax);
        if flag != 0 {
            s.edx = ld(s.ebp + 0xC);
            s.eax = ld(s.edx + 8);
            s.ecx = s.ebp + 0xC;
            let e = s.edi.wrapping_add(0x38);
            let b = s.ebx.wrapping_add(0x38);
            s.edi = e;
            s.ebx = b;
            let f = s.eax as usize;
            s.call(f, &im(r, a, &[b, e, sedi, sebp, sebx]));
            stb(a as u32, ldb(a as u32) | (s.eax & 0xFF));
        }
        r.eax = set_al(s.eax, ldb(a as u32));
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}

// --- 0x00858620 killed_data_compressor::vf2 ---------------------------------------------------------

unsafe fn e_858620(r: &mut Pushad, a: *const u32) {
    unsafe {
        let a0 = arg(a, 0);
        if a0 == 0 {
            r.eax = set_al(r.eax, 0);
            r.edx = a0;
            return;
        }
        let a1 = arg(a, 1);
        let mut s = St::of(r);
        s.edx = a0;
        let sesi = r.esi;
        s.esi = a1;
        'fail: {
            if a1 == 0 {
                break 'fail;
            }
            let diff = ldb(a0).wrapping_sub(ldb(a1));
            s.eax = diff;
            let c = if diff == 0 { 0 } else if (diff as i32) > 0 { 1 } else { 0xFFFF_FFFF };
            s.ecx = c;
            if c != 0 {
                break 'fail;
            }
            s.eax = ld(a0 + 4);
            if s.eax != ld(a1 + 4) {
                break 'fail;
            }
            s.ecx = ld(a0 + 8);
            if s.ecx != ld(a1 + 8) {
                break 'fail;
            }
            s.eax = ld(a0 + 0xC);
            let sebx = r.ebx;
            s.call(0x00B7_3B70, &im(r, a, &[sebx, sesi]));
            s.ebx = set_al(s.ebx, s.eax);
            let bl = s.ebx & 0xFF;
            s.eax = ld(s.esi + 0xC);
            s.call(0x00B7_3B70, &im(r, a, &[sebx, sesi]));
            if bl != (s.eax & 0xFF) {
                break 'fail;
            }
            s.eax = set_al(s.eax, 0);
            out4(&s, r);
            return;
        }
        s.eax = set_al(s.eax, 1);
        out4(&s, r);
    }
}

// --- 0x00858980 npc_fast_data_compressor::vf2 -------------------------------------------------------

unsafe fn e_858980(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = arg(a, 0);
        r.ecx = p;
        if p == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let q = arg(a, 1);
        r.eax = q;
        if q == 0 {
            r.eax = set_al(q, 1);
            return;
        }
        let mut edx = r.edx;
        edx = set_al(edx, ldb(p + 4));
        let mut bl: u32;
        'b: {
            if ldb(p + 4) != ldb(q + 4) {
                bl = 1;
                break 'b;
            }
            edx = set_al(edx, ldb(p + 5));
            if ldb(p + 5) != ldb(q + 5) {
                bl = 1;
                break 'b;
            }
            edx = ldw(p + 6);
            if ldw(p + 6) != ldw(q + 6) {
                bl = 1;
                break 'b;
            }
            if edx != 0xFFFF {
                edx = set_al(edx, ldb(p + 8));
                if ldb(p + 8) != ldb(q + 8) {
                    bl = 1;
                    break 'b;
                }
            }
            bl = 0;
        }
        let dl: u32;
        edx = set_al(edx, ldb(p + 9));
        if ldb(p + 9) != ldb(q + 9) {
            dl = 1;
        } else {
            edx = set_al(edx, ldb(p + 0xA));
            if ldb(p + 0xA) != ldb(q + 0xA) {
                dl = 1;
            } else {
                dl = 0;
            }
        }
        edx = set_al(edx, dl);
        let c = ld(p);
        r.ecx = c;
        r.edx = edx;
        bl &= 0xFF;
        r.eax = if c == ld(q) && bl == 0 && dl == 0 { 0 } else { 1 };
    }
}

// --- 0x00858A00 npc_fast_data_compressor::vf3 -------------------------------------------------------

unsafe fn e_858a00(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = arg(a, 0);
        r.ecx = p;
        r.eax = if ldw(p + 6) == 0xFFFF { 0x41 } else { 0x59 };
    }
}

// --- 0x008611A0 player_data_compressor::vf3 ---------------------------------------------------------

unsafe fn e_8611a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = arg(a, 0);
        r.ecx = p;
        r.eax = if ldw(p + 0x1C) == 0xFFFF { 0xEA } else { 0xF2 };
    }
}

// --- 0x008795C0 vehicle_hit_points_compressor::vf2 --------------------------------------------------

unsafe fn e_8795c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = arg(a, 0);
        r.ecx = p;
        if p == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let q = arg(a, 1);
        if q == 0 {
            r.eax = 1;
            return;
        }
        let v = ld(p + 0x60);
        r.ecx = v;
        r.eax = set_al(q, (v != ld(q + 0x60)) as u32);
    }
}

// --- 0x008795F0 vehicle_hit_points_compressor::vf3 --------------------------------------------------

unsafe fn e_8795f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = arg(a, 0);
        r.ecx = p;
        if p == 0 {
            r.eax = 0;
            return;
        }
        r.eax = if ld(p + 0x60) == 0 { 0x48 } else { 0x20 };
    }
}

// --- 0x008794C0 vehicle_killed_data_compressor::vf2 -------------------------------------------------

unsafe fn e_8794c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let a0 = arg(a, 0);
        if a0 == 0 {
            r.eax = set_al(a0, 0);
            return;
        }
        let a1 = arg(a, 1);
        if a1 == 0 {
            r.eax = set_al(a0, 0);
            return;
        }
        let mut s = St::of(r);
        let (sebx, sesi) = (r.ebx, r.esi);
        s.esi = a1;
        s.eax = a0;
        s.ecx = ld(a0);
        'fail: {
            if s.ecx != ld(a1) {
                break 'fail;
            }
            s.edx = ld(a0 + 4);
            if s.edx != ld(a1 + 4) {
                break 'fail;
            }
            s.eax = ld(a0 + 8);
            s.call(0x00B7_3B70, &im(r, a, &[sebx, sesi]));
            let bl = s.eax & 0xFF;
            s.ebx = set_al(s.ebx, bl);
            s.eax = ld(s.esi + 8);
            s.call(0x00B7_3B70, &im(r, a, &[sebx, sesi]));
            if bl != (s.eax & 0xFF) {
                break 'fail;
            }
            s.eax = set_al(s.eax, 0);
            out4(&s, r);
            return;
        }
        s.eax = set_al(s.eax, 1);
        out4(&s, r);
    }
}

// --- 0x00879850 component_compressor::vf2 -----------------------------------------------------------

unsafe fn e_879850(r: &mut Pushad, a: *const u32) {
    unsafe {
        let a0 = arg(a, 0);
        if a0 == 0 {
            r.eax = set_al(0, 0);
            return;
        }
        let a1 = arg(a, 1);
        let mut edx = r.edx;
        if a1 == 0 {
            r.eax = set_al(a0, 1);
            return;
        }
        let n = ldb(a0 + 0x5C);
        edx = set_al(edx, n);
        if n != ldb(a1 + 0x5C) {
            r.eax = set_al(a0, 1);
            r.edx = edx;
            return;
        }
        let mut cnt = 0u32;
        let mut e = a0;
        let diff = a1.wrapping_sub(a0);
        if n != 0 {
            loop {
                let b = ldb(e);
                edx = set_al(edx, b);
                if b != ldb(e.wrapping_add(diff)) {
                    r.eax = set_al(e, 1);
                    r.ecx = cnt;
                    r.edx = edx;
                    return;
                }
                cnt += 1;
                e = e.wrapping_add(1);
                if cnt >= n {
                    break;
                }
            }
        }
        r.eax = set_al(e, 0);
        r.ecx = cnt;
        r.edx = edx;
    }
}


// --- 0x00859210 lookat_compressor::vf3 --------------------------------------------------------------

unsafe fn e_859210(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let p = arg(a, 0);
        if ldw(p) != 0xFFFF {
            r.eax = 0x12;
            return;
        }
        let mut s = St::of(r);
        s.eax = p;
        s.edx = ld(this + 4);
        s.eax = ld(s.edx + 0xC);
        s.ecx = this + 4;
        let f = s.eax as usize;
        s.call(f, &im(r, a, &[0]));
        s.eax = s.eax.wrapping_add(2);
        out4(&s, r);
    }
}

// --- 0x008372E0 multi_human_state::vf0 --------------------------------------------------------------

unsafe fn e_8372e0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let t = r.ecx;
        stb(t + 5, ldb(t + 5) & 0xC0);
        st(t + 8, 0);
        st(t + 0x10, 0);
        stb(t + 4, 0);
        stw(t + 6, 0xFFFF);
        st(t + 0x14, 0);
        stb(t + 0x18, 0);
        st(t + 0x1C, 0);
        stb(t + 0x20, 0);
        stw(t + 0x22, 0xFFFF);
        stb(t + 0x24, 0xFF);
        stb(t + 0x25, 0xFF);
        stb(t + 0x26, 0);
        stb(t + 0x27, 1);
        stb(t + 0x28, 0);
        stb(t + 0x29, 0);
        stb(t + 0x2A, 0xFF);
        stw(t + 0x2C, 0xFFFF);
        stw(t + 0x2E, 0xFFFF);
        stw(t + 0x30, 0xFFFF);
        stw(t + 0x32, 0xFFFF);
        st(t + 0x34, 0xFFFF_FFFF);
        stw(t + 0x38, 0xFFFF);
        stw(t + 0x3A, 0xFFFF);
        st(t + 0x3C, 0xFFFF_FFFF);
        st(t + 0x40, 0xFFFF_FFFF);
        stb(t + 0x44, 0xFF);
        r.eax = 0xFFFF_FFFF;
        r.edx = 0;
    }
}

// --- 0x00837350 multi_player_state::vf0 -------------------------------------------------------------

unsafe fn e_837350(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        s.call(0x0083_72E0, &im(r, a, &[]));
        let t = s.ecx;
        let one = 0x3F80_0000u32;
        st(t + 0x4C, one);
        for off in [0x50u32, 0x54, 0x58, 0x60, 0x64, 0x68] {
            st(t + off, 0);
        }
        st(t + 0x5C, one);
        st(t + 0x6C, one);
        for off in [0x70u32, 0x74, 0x78, 0x7C, 0x80, 0x84] {
            st(t + off, 0);
        }
        let al = (ldb(t + 0x48) & 0xE8) | 8;
        stb(t + 0x48, al);
        st(t + 0x88, 0);
        s.eax = set_al(s.eax, al);
        out4(&s, r);
    }
}

// --- 0x00840990 effect_functor (set_tutorial_triggers)::vf0 -----------------------------------------

unsafe fn e_840990(r: &mut Pushad, a: *const u32) {
    unsafe {
        let a0 = arg(a, 0);
        let mut s = St::of(r);
        let (sesi, sedi) = (r.esi, r.edi);
        let edi = if a0 != 0 { a0.wrapping_sub(0xB4) } else { 0 };
        s.edi = edi;
        s.eax = a0;
        s.ecx = 0x00E2_9550;
        s.call(0x0050_DB60, &im(r, a, &[sedi]));
        if edi != 0 && s.eax != 0xFFFF_FFFF {
            s.esi = s.eax;
            s.ecx = edi;
            s.call(0x00A6_B910, &im(r, a, &[3, sesi, sedi]));
        }
        s.eax = set_al(s.eax, 1);
        out4(&s, r);
    }
}

// --- 0x00859340 npc_orientation_heading_compressor::vf2 ---------------------------------------------

unsafe fn e_859340(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let a0 = arg(a, 0);
        if a0 == 0 || ldb(a0 + 4) != 0 {
            r.eax = set_al(a0, 0);
            return;
        }
        let a1 = arg(a, 1);
        r.edx = a1;
        if a1 == 0 {
            r.eax = set_al(a0, 1);
            return;
        }
        let mut s = St::of(r);
        let sesi = r.esi;
        s.esi = ld(this + 4);
        s.edx = a1 + 0x14;
        s.ecx = this + 4;
        s.eax = ld(s.esi + 8);
        let f = s.eax as usize;
        s.call(f, &im(r, a, &[a0 + 0x14, a1 + 0x14, sesi]));
        out4(&s, r);
    }
}

// --- 0x00859570 npc_orientation_quaternion_compressor::vf2 ------------------------------------------

unsafe fn e_859570(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let a0 = arg(a, 0);
        r.edx = a0;
        if a0 == 0 || ldb(a0 + 4) == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let a1 = arg(a, 1);
        let mut s = St::of(r);
        let sesi = r.esi;
        s.edx = a0;
        s.eax = a1;
        s.esi = ld(this + 4);
        s.ecx = this + 4;
        let second = if a1 == 0 { 0 } else { a1 + 0x14 };
        if a1 != 0 {
            s.eax = a1 + 0x14;
        }
        s.eax = ld(s.esi + 8);
        s.edx = a0 + 0x14;
        let f = s.eax as usize;
        s.call(f, &im(r, a, &[a0 + 0x14, second, sesi]));
        out4(&s, r);
    }
}

// --- 0x008595C0 / 0x00859B60 / 0x007FE830 style tail jumps: ecx += 4, [esp + 4] = 0, jmp [[ecx] + 0xC]

unsafe fn tail_slot3(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        s.ecx = r.ecx.wrapping_add(4);
        s.eax = ld(s.ecx);
        st(a as u32, 0);
        s.edx = ld(s.eax + 0xC);
        let f = s.edx as usize;
        s.call(f, &im(r, a, &[]));
        s.put_all(r);
    }
}
unsafe fn e_8595c0(r: &mut Pushad, a: *const u32) {
    unsafe { tail_slot3(r, a) }
}
unsafe fn e_859b60(r: &mut Pushad, a: *const u32) {
    unsafe { tail_slot3(r, a) }
}

// --- 0x00859AF0 blocking_animation_compressor_partial::vf2 ------------------------------------------

unsafe fn e_859af0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let a0 = arg(a, 0);
        if a0 == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let a1 = arg(a, 1);
        r.edx = a1;
        if a1 == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let w = ldw(a0);
        let ne = (w as u16 != ldw(a1) as u16) as u32;
        let sx = (w as u16 as i16) as i32 as u32;
        let mut eax = sx;
        let mut ecx = this;
        let mut ok = true;
        if sx != 0xFFFF_FFFF {
            eax = sx.wrapping_mul(3);
            let v = ld(eax.wrapping_mul(4).wrapping_add(0x00E9_0E48));
            ecx = (v >> 0x19) & 1;
            if ecx != 0 {
                ok = false;
            }
        }
        if ok && ne != 0 {
            ok = false;
        }
        if !ok {
            r.eax = set_al(eax, 0);
            r.ecx = ecx;
            r.edx = a1;
            return;
        }
        let mut s = St::of(r);
        let (sesi, sedi, sebx) = (r.esi, r.edi, r.ebx);
        s.esi = a0;
        s.edi = this;
        s.ebx = set_al(s.ebx, ne);
        s.eax = ld(this + 4);
        s.edx = ld(s.eax + 8);
        s.ecx = this + 4;
        let f = s.edx as usize;
        s.esi = a0 + 4;
        s.call(f, &im(r, a, &[a0 + 4, a1 + 4, sebx, sedi, sesi]));
        out4(&s, r);
    }
}

// --- 0x00859C90 blocking_animation_compressor_full::vf2 ---------------------------------------------

unsafe fn e_859c90(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = arg(a, 0);
        r.ecx = p;
        if p == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let q = arg(a, 1);
        let edx;
        if q == 0 {
            edx = (r.edx & !0xFFFF) | 0xFFFF;
        } else {
            edx = (ld(q + 4) & !0xFFFF) | (ld(q) & 0xFFFF);
        }
        let cx = ldw(p);
        let sx = (cx as u16 as i16) as i32 as u32;
        let mut eax = sx;
        r.ecx = cx;
        r.edx = edx;
        if sx != 0xFFFF_FFFF {
            let v = ld(sx.wrapping_mul(3).wrapping_mul(4).wrapping_add(0x00E9_0E48));
            eax = (v >> 0x19) & 1;
            if eax != 0 {
                r.eax = 0;
                return;
            }
        }
        let _ = eax;
        r.eax = if (cx & 0xFFFF) == (edx & 0xFFFF) { 0 } else { 1 };
    }
}

// --- 0x00861DD0 stick_compressor::vf2 ---------------------------------------------------------------

unsafe fn e_861dd0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = arg(a, 0);
        r.edx = p;
        if p == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let q = arg(a, 1);
        r.ecx = q;
        if q == 0 {
            r.eax = set_al(r.eax, 1);
            return;
        }
        let eq = |x: u32, y: u32| -> bool { f32::from_bits(x) == f32::from_bits(y) };
        if !eq(ld(q + 0xD4), ld(p + 0xD4)) {
            r.eax = 1;
            return;
        }
        if !eq(ld(q + 0xD8), ld(p + 0xD8)) {
            r.eax = 1;
            return;
        }
        let mut s = St::of(r);
        let c = fcopy(rd(0x00DD_1C88));
        let v1 = fcopy(ld(q + 0xDC));
        let v0 = fcopy(ld(p + 0xDC));
        // `fnstsw ax` after the second fucompp: C3 (equal), TOP = 0; DE when an operand is denormal
        let mut sw = 0x4000u32;
        for v in [ld(q + 0xD4), ld(p + 0xD4), ld(q + 0xD8), ld(p + 0xD8)] {
            if v & 0x7F80_0000 == 0 && v & 0x007F_FFFF != 0 {
                sw |= 2;
            }
        }
        s.eax = (r.eax & 0xFFFF_0000) | sw;
        let e = s.call(0x00BF_0E00, &im(r, a, &[v0, v1, c]));
        s.eax = if e & 0xFF != 0 { 0 } else { 1 };
        out4(&s, r);
    }
}

// --- 0x00861EF0 supported_by_car_compressor::vf2 ----------------------------------------------------

unsafe fn e_861ef0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = arg(a, 0);
        r.edx = p;
        if p == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let q = arg(a, 1);
        if q == 0 {
            r.eax = (ldw(p + 0x40) != 0xFFFF) as u32;
            return;
        }
        let cx = ldw(p + 0x40);
        let ecx = (r.ecx & !0xFFFF) | cx;
        if cx != ldw(q + 0x40) {
            r.eax = set_al(q, 1);
            r.ecx = ecx;
            return;
        }
        let mut s = St::of(r);
        let c = fcopy(rd(0x00DD_09FC));
        s.eax = q;
        s.ecx = q + 0x44;
        s.edx = p + 0x44;
        let e = s.call(0x00BE_0FD0, &im(r, a, &[c]));
        s.eax = set_al(e, if e & 0xFF != 0 { 0 } else { 1 });
        out4(&s, r);
    }
}

// --- a register-threading call for callees that return on the x87 stack -----------------------------

/// `St::call` for a callee that leaves its result in ST0: the result is popped as a qword (the
/// x87 stack is balanced again afterwards) and returned; every register the callee left is in `st`.
#[inline(never)]
unsafe fn call_st0(st: &mut St, f: usize, args: &[u32]) -> f64 {
    let mut a8 = [0u32; 16];
    a8[..args.len()].copy_from_slice(args);
    let mut out = 0f64;
    let block: [u32; 4] = [f as u32, a8.as_ptr() as u32, st as *mut St as u32, &mut out as *mut f64 as u32];
    unsafe {
        std::arch::asm!(
            "push ebx", "push esi", "push edi", "push ebp",
            "push dword ptr [eax + 12]",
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
            "mov edi, [edi + 8]",
            "fstp qword ptr [edi]",
            "mov edi, fs:[0x14]",
            "mov edi, [edi + 4]",
            "mov [edi], eax", "mov [edi + 4], ecx", "mov [edi + 8], edx", "mov [edi + 12], ebx",
            "mov [edi + 16], esi", "mov [edi + 24], ebp",
            "pop dword ptr [edi + 20]",
            "mov esp, fs:[0x14]",
            "pop dword ptr fs:[0x14]",
            "add esp, 8",
            "pop ebp", "pop edi", "pop esi", "pop ebx",
            inout("eax") block.as_ptr() => _, lateout("ecx") _, lateout("edx") _,
            clobber_abi("C"),
        );
    }
    out
}

// --- 0x0078CF20 gsi_meter::vf1 ----------------------------------------------------------------------

unsafe fn e_78cf20(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let buf = arg(a, 0);
        let pos = arg(a, 1);
        let (sebx, sesi, sedi) = (r.ebx, r.esi, r.edi);
        let mut s = St::of(r);
        let p = ld(pos);
        let bl = ldb(buf.wrapping_add(p));
        let q = p.wrapping_add(1);
        st(pos, q);
        st(this + 0x3C, (ldb(q.wrapping_add(buf)) as u8 as i8) as i32 as u32);
        st(pos, ld(pos).wrapping_add(1));
        let q = ld(pos);
        stw(this + 0x28, ldw(q.wrapping_add(buf)));
        st(pos, ld(pos).wrapping_add(2));
        let q = ld(pos);
        stb(this + 0x45, (ldb(q.wrapping_add(buf)) != 0) as u32);
        st(pos, ld(pos).wrapping_add(1));
        let q = ld(pos);
        stb(this + 0x44, (ldb(q.wrapping_add(buf)) != 0) as u32);
        st(pos, ld(pos).wrapping_add(1));
        if ldb(this + 0x44) != 0 {
            let q = ld(pos);
            st(this + 0x34, ld(q.wrapping_add(buf)));
            st(pos, ld(pos).wrapping_add(4));
            let q = ld(pos);
            st(this + 0x38, ld(q.wrapping_add(buf)));
            st(pos, ld(pos).wrapping_add(4));
            stb(this + 0x44, 0);
        }
        // fld1; fstp qword; then three float -> double copies
        let f34 = f32::from_bits(fcopy(ld(this + 0x34))) as f64;
        let f38 = f32::from_bits(fcopy(ld(this + 0x38))) as f64;
        let d = |v: f64| -> [u32; 2] {
            let b = v.to_bits();
            [b as u32, (b >> 32) as u32]
        };
        let (x34, x38, one) = (d(f34), d(f38), d(1.0));
        let args = [x34[0], x34[1], x38[0], x38[1], x34[0], x34[1], one[0], one[1]];
        s.eax = pos;
        s.ecx = 8;
        s.edx = bl;
        s.ebx = set_al(sebx, bl);
        s.esi = this;
        s.edi = p;
        let res = call_st0(&mut s, 0x007F_F240, &im_wide(r, a, &args, &[sedi, sesi, sebx]));
        wf(this as usize + 0x20, res as f32);
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}

/// Stack for a callee with `args` pushed over the body's own pushes (`saved`, most recent first).
#[inline(always)]
unsafe fn im_wide(r: &Pushad, a: *const u32, args: &[u32], saved: &[u32]) -> [u32; 16] {
    unsafe {
        let mut v = [0u32; 16];
        let mut n = 0;
        for &x in args.iter().chain(saved.iter()) {
            if n < 16 {
                v[n] = x;
                n += 1;
            }
        }
        if n < 16 {
            v[n] = rd(r.esp as usize);
            n += 1;
        }
        let mut k = 0;
        while n < 16 {
            v[n] = rd(a as usize + 4 * k);
            n += 1;
            k += 1;
        }
        v
    }
}

// --- 0x00858760 hit_points_compressor::vf2 ----------------------------------------------------------

unsafe fn e_858760(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = arg(a, 0);
        r.ecx = p;
        if p == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let q = arg(a, 1);
        if q == 0 {
            r.eax = 1;
            return;
        }
        // fld [ecx]; fld [eax]; fucompp; fnstsw ax: only AH survives (the low byte is replaced)
        let (x, y) = (f32::from_bits(ld(q)), f32::from_bits(ld(p)));
        let ah: u32 = if x.is_nan() || y.is_nan() {
            0x45
        } else if x < y {
            0x01
        } else if x == y {
            0x40
        } else {
            0
        };
        let eq = ah == 0x40;
        r.eax = (q & 0xFFFF_0000) | (ah << 8) | (if eq { 0 } else { 1 });
    }
}

// --- 0x00858790 hit_points_compressor::vf3 ----------------------------------------------------------

unsafe fn e_858790(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let p = arg(a, 0);
        if p == 0 {
            r.eax = 0;
            return;
        }
        let mut s = St::of(r);
        let sesi = r.esi;
        if f32::from_bits(ld(p)) == 0.0 {
            s.esi = p + 4;
            vc!(s, this + 4, 0xC, &im(r, a, &[p + 4, sesi]));
            s.edx = s.eax.wrapping_add(0x20);
        } else {
            s.edx = 0x20;
        }
        s.eax = s.edx;
        out4(&s, r);
    }
}

// --- 0x00861460 player_ragdolling_compressor::vf2 ---------------------------------------------------

unsafe fn e_861460(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let a0 = arg(a, 0);
        if a0 == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let a1 = arg(a, 1);
        r.edx = a1;
        if a1 == 0 {
            r.eax = set_al(r.eax, 1);
            return;
        }
        let mut s = St::of(r);
        let (sesi, sebx) = (r.esi, r.ebx);
        s.esi = a0;
        s.edx = a1;
        let b0 = ldb(a0 + 4);
        s.eax = set_al(s.eax, b0);
        let mut bl = (b0 != ldb(a1 + 4)) as u32;
        s.ebx = set_al(s.ebx, bl);
        'l4de: {
            'l4b5: {
                if ld(a0 + 0xF8) == 0 {
                    if bl == 0 {
                        let arg0 = fcopy(ld(this + 0x64));
                        s.ecx = a1 + 0x34;
                        s.edx = a0 + 0x34;
                        s.call(0x007F_F350, &im(r, a, &[arg0, sebx, sesi]));
                        if s.eax & 0xFF != 0 {
                            bl = 0;
                            break 'l4de;
                        }
                    }
                    bl = 1;
                    s.ebx = set_al(s.ebx, bl);
                    break 'l4b5;
                }
                if bl == 0 {
                    break 'l4de;
                }
            }
            s.ecx = ld(a0 + 0xE8);
            s.call(0x009D_7DD0, &im(r, a, &[sebx, sesi]));
            if s.eax == 0 {
                break 'l4de;
            }
            let v = s.eax;
            s.call(0x0098_5630, &im(r, a, &[v, sebx, sesi]));
            if s.eax & 0xFF == 0 {
                break 'l4de;
            }
            let c = ldb(a0 + 4);
            s.eax = set_al(s.eax, c);
            if c == 1 || c == 2 {
                break 'l4de;
            }
            bl = 0;
        }
        s.eax = set_al(s.eax, bl);
        out4(&s, r);
    }
}




// --- 0x0085E640 sticky_data_compressor::vf2 ---------------------------------------------------------

unsafe fn e_85e640(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut eax = arg(a, 0);
        if eax == 0 {
            r.eax = 0;
            return;
        }
        let c = arg(a, 1);
        r.ecx = c;
        if c == 0 {
            r.eax = set_al(eax, (ldb(eax + 0x28) == 1) as u32);
            return;
        }
        let dl = ldb(eax + 0x28);
        r.edx = set_al(r.edx, dl);
        if dl != ldb(c + 0x28) {
            r.eax = set_al(eax, 1);
            return;
        }
        eax = ld(eax + 0x2C);
        r.eax = set_al(eax, (eax != ld(c + 0x2C)) as u32);
    }
}

// --- 0x007FDFF0 float_compressor::vf2 ----------------------------------------------------------------

unsafe fn e_7fdff0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let a0 = arg(a, 0);
        if a0 == 0 {
            r.eax = set_al(a0, 0);
            return;
        }
        let a1 = arg(a, 1);
        let v32 = fcopy(ld(a0));
        let b32 = if a1 != 0 { fcopy(ld(a1)) } else { 0 };
        let dl = ldb(this + 0x1C);
        r.edx = set_al(r.edx, dl);
        // `pop ecx` reloads the slot that `fstp [esp + 4]` overwrote with V
        r.ecx = v32;
        let v = f32::from_bits(v32) as f64;
        let b = f32::from_bits(b32) as f64;
        let w32 = ((v - b) as f32).to_bits();
        let w32 = if f32::from_bits(w32).is_nan() { fcopy_nan(v32, b32, w32) } else { w32 };
        let x32 = if dl == 0 { v32 } else { w32 };
        // the caller's first argument slot ends up holding X (and later |W|)
        st(a as u32, x32);
        let x = f32::from_bits(x32) as f64;
        let min = f32::from_bits(ld(this + 0xC)) as f64;
        let max = f32::from_bits(ld(this + 0x10)) as f64;
        let lim = f32::from_bits(ld(this + 8)) as f64;
        // fcomp st(1): ST0 = min against X; TOP = 6 afterwards
        let mut ah: u32;
        if min > x {
            r.eax = (a0 & 0xFFFF_0000) | (0x30 << 8);
            return;
        }
        // fcompp: ST0 = max against X; TOP = 7 afterwards
        if max < x {
            r.eax = (a0 & 0xFFFF_0000) | (0x39 << 8);
            return;
        }
        ah = if max.is_nan() || x.is_nan() {
            0x45
        } else if max == x {
            0x40
        } else {
            0
        };
        ah |= 0x38;
        if dl == 0 && a1 == 0 {
            r.eax = (a0 & 0xFFFF_0000) | (ah << 8) | 1;
            return;
        }
        // fabs on W, then fcompp: ST0 = lim against |W|; TOP = 0
        let wabs = (f32::from_bits(w32) as f64).abs();
        st(a as u32, (f32::from_bits(w32).abs()).to_bits());
        let ah3: u32 = if lim.is_nan() || wabs.is_nan() {
            0x45
        } else if lim < wabs {
            0x01
        } else if lim == wabs {
            0x40
        } else {
            0
        };
        let res = if ah3 & 1 != 0 { 1 } else { 0 };
        r.eax = (a0 & 0xFFFF_0000) | (ah3 << 8) | res;
    }
}

/// x87 NaN propagation for `V - b` (when SSE would pick a different operand): the NaN with the larger
/// significand wins, quieted; a single NaN operand is returned quieted.
fn fcopy_nan(v32: u32, b32: u32, _w: u32) -> u32 {
    let (vn, bn) = (f32::from_bits(v32).is_nan(), f32::from_bits(b32).is_nan());
    if vn && bn {
        let (mv, mb) = (v32 & 0x007F_FFFF | 0x0040_0000, b32 & 0x007F_FFFF | 0x0040_0000);
        if mb > mv { b32 | 0x0040_0000 } else { v32 | 0x0040_0000 }
    } else if vn {
        v32 | 0x0040_0000
    } else if bn {
        b32 | 0x0040_0000
    } else {
        // inf - inf: the default NaN ("real indefinite")
        0xFFC0_0000
    }
}




// --- 0x007FECE0 orientation_quaternion_compressor::vf2 -----------------------------------------------

/// AH of `fldz; fcomp dword [m]; fnstsw ax` with the x87 stack empty again (TOP = 0).
fn ah_zero_vs(m: u32) -> u32 {
    let f = f32::from_bits(m);
    if f.is_nan() {
        0x45
    } else if 0.0f32 < f {
        0x01
    } else if 0.0f32 == f {
        0x40
    } else {
        0
    }
}

unsafe fn e_7fece0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let a0 = arg(a, 0);
        if a0 == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let a1 = arg(a, 1);
        let m = ld(this + 0x70);
        let mut edi = a1;
        if ldb(this + 0x74) == 1 {
            if a1 == 0 {
                r.eax = set_al(r.eax, 0);
                return;
            }
        } else if a1 == 0 {
            let ah = ah_zero_vs(m);
            if ah & 0x41 == 0 {
                r.eax = (r.eax & 0xFFFF_0000) | (ah << 8) | 1;
                return;
            }
            edi = 0x00EC_5CB8;
        }
        let mut s = St::of(r);
        let (sebx, sesi, sedi) = (r.ebx, r.esi, r.edi);
        let ecx0 = r.ecx;
        s.ebx = a0;
        s.esi = this;
        s.edi = edi;
        s.eax = edi;
        s.ecx = a0;
        let f1 = fcopy(ld(this + 0x6C));
        let e = s.call(0x007F_F550, &im(r, a, &[f1, ecx0, sedi, sesi, sebx]));
        let byte_f = ((e & 0xFF) == 0) as u32;
        s.ecx = set_al(s.ecx, 1);
        let ah = ah_zero_vs(m);
        let pbit = ah & 0x41;
        if !(pbit == 0 || pbit == 0x41) {
            let f2 = fcopy(m);
            s.eax = edi;
            s.ecx = a0;
            let e2 = s.call(0x007F_F550, &im(r, a, &[f2, ecx0, sedi, sesi, sebx]));
            s.ecx = set_al(s.ecx, ((e2 & 0xFF) == 1) as u32);
        }
        s.eax = (byte_f != 0 && (s.ecx & 0xFF) != 0) as u32;
        out4(&s, r);
    }
}

// --- framed thunks: functions whose original keeps locals on the stack --------------------------------
//
// The original does `sub esp, FRAME` and hands out pointers into that block (and may leave them in ECX /
// EDX). `thunk_f!` reserves the same block below the return address before `pushad`, so the locals sit
// at exactly the original's addresses: the handler finds them at `r.esp` (= entry ESP - FRAME).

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

// --- 0x006FDFA0 contact_collector::vf1 (frame 0x18) ----------------------------------------------------

unsafe fn e_6fdfa0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let p = arg(a, 0);
        let lb = r.esp;
        let vals = [
            fcopy(ld(p)),
            fcopy(ld(p + 4)),
            fcopy(ld(p + 8)),
            fcopy(ld(p + 0x10)),
            fcopy(ld(p + 0x14)),
            fcopy(ld(p + 0x18)),
        ];
        for (i, v) in vals.iter().enumerate() {
            st(lb + 4 * i as u32, *v);
        }
        let f = fcopy(ld(p + 0x1C));
        let mut s = St::of(r);
        s.eax = this;
        s.ecx = lb;
        s.edx = lb + 0xC;
        s.call(0x006F_E010, &imf(a, &[lb, f, vals[0], vals[1], vals[2], vals[3], vals[4], vals[5]]));
        out4(&s, r);
    }
}

// --- 0x007FE610 vector3_uncompressed::vf2 (frame 0x18) -------------------------------------------------

unsafe fn e_7fe610(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let p = arg(a, 0);
        if p == 0 {
            r.eax = 0;
            return;
        }
        let q = arg(a, 1);
        let lb = r.esp;
        let b = if q != 0 { [ld(q), ld(q + 4), ld(q + 8)] } else { [0u32; 3] };
        let av = [fcopy(ld(p)), fcopy(ld(p + 4)), fcopy(ld(p + 8))];
        for i in 0..3u32 {
            st(lb + 4 * i, b[i as usize]);
            st(lb + 0xC + 4 * i, av[i as usize]);
        }
        let f = fcopy(ld(this + 4));
        let mut s = St::of(r);
        s.eax = if q != 0 { ld(q + 8) } else { 0 };
        s.ecx = lb;
        s.edx = lb + 0xC;
        let e = s.call(0x007F_F350, &imf(a, &[f, b[0], b[1], b[2], av[0], av[1], av[2]]));
        s.eax = ((e & 0xFF) == 0) as u32;
        out4(&s, r);
    }
}

// --- 0x007FE7C0 orientation_heading_compressor::vf2 (frame 0x48) ---------------------------------------

unsafe fn e_7fe7c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let a0 = arg(a, 0);
        if a0 == 0 {
            r.eax = 0;
            return;
        }
        let a1 = arg(a, 1);
        r.edx = a1;
        if a1 == 0 {
            r.eax = set_al(a0, 1);
            return;
        }
        let lb = r.esp;
        let mut s = St::of(r);
        let sesi = r.esi;
        s.esi = this;
        s.eax = a0;
        s.ecx = lb;
        s.edx = a1;
        s.call(0x00C0_57D0, &imf(a, &[sesi]));
        s.ecx = lb + 0x24;
        s.eax = s.edx;
        s.call(0x00C0_57D0, &imf(a, &[sesi]));
        let f = fcopy(ld(this + 0x24));
        s.ecx = lb + 0x18;
        s.edx = lb + 0x3C;
        let e = s.call(0x007F_F350, &imf(a, &[f, sesi]));
        s.eax = ((e & 0xFF) == 0) as u32;
        out4(&s, r);
    }
}

// --- 0x00861AE0 camera_compressor::vf2 (frame 0x48) ----------------------------------------------------

unsafe fn e_861ae0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let a0 = arg(a, 0);
        if a0 == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let a1 = arg(a, 1);
        r.edx = a1;
        if a1 == 0 {
            r.eax = set_al(r.eax, 1);
            return;
        }
        let lb = r.esp;
        let mut s = St::of(r);
        let sesi = r.esi;
        s.esi = a0;
        s.eax = a0 + 0xC4;
        s.ecx = lb + 0x24;
        s.call(0x00C0_57D0, &imf(a, &[sesi]));
        s.eax = s.edx + 0xC4;
        s.ecx = lb;
        s.call(0x00C0_57D0, &imf(a, &[sesi]));
        let f = fcopy(rd(0x00DD_0584));
        s.ecx = s.edx + 0xB8;
        s.edx = s.esi + 0xB8;
        let e = s.call(0x007F_F350, &imf(a, &[f, sesi]));
        if e & 0xFF == 0 {
            s.eax = 1;
            out4(&s, r);
            return;
        }
        let g = |i: u32| f32::from_bits(ld(lb + 4 * i)) as f64;
        let p1 = g(9 + 7) * g(7);
        let p2 = g(6) * g(9 + 6);
        let p3 = g(8) * g(9 + 8);
        let dot = ((p1 + p2) + p3) as f32;
        st(a as u32, dot.to_bits());
        let c = f64::from_bits(((rd(0x00E5_C3FC) as u64) << 32) | rd(0x00E5_C3F8) as u64);
        // fcomp qword: ST0 = dot against c; the original returns 1 when dot < c
        s.eax = if (dot as f64) < c { 1 } else { 0 };
        out4(&s, r);
    }
}

// --- 0x00859150 lookat_compressor::vf2 (frame 0x14) ------------------------------------------------------

unsafe fn e_859150(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let a0 = arg(a, 0);
        if a0 == 0 {
            r.eax = set_al(r.eax, 0);
            return;
        }
        let q = arg(a, 1);
        let lb = r.esp;
        let mut loc = [0u32; 5];
        let mut eax = q;
        if q != 0 {
            loc = [ld(q), ld(q + 4), ld(q + 8), ld(q + 0xC), ld(q + 0x10)];
            eax = loc[4];
            for i in 0..5u32 {
                st(lb + 4 * i, loc[i as usize]);
            }
        } else {
            // word 0xFFFF, floats 0.0, byte 0: the rest of the block keeps whatever it held
            stw(lb, 0xFFFF);
            st(lb + 4, 0);
            st(lb + 8, 0);
            st(lb + 0xC, 0);
            stb(lb + 0x10, 0);
            loc[0] = ld(lb);
            loc[4] = ld(lb + 0x10);
        }
        let dl = loc[4] & 0xFF;
        let ne1 = (ldb(a0 + 0x10) != dl) as u32;
        let edx = ldw(a0);
        stb(a as u32, ne1);
        let mut s = St::of(r);
        let (sebx, sesi) = (r.ebx, r.esi);
        s.edx = edx;
        let mut bl = 0u32;
        let mut al = 0u32;
        s.eax = set_al(eax, 0);
        if (edx & 0xFFFF) == 0xFFFF {
            s.eax = ld(ld(this + 4) + 8);
            s.ecx = this + 4;
            s.edx = lb + 4;
            s.esi = a0 + 4;
            s.ebx = set_al(sebx, 0);
            let f = s.eax as usize;
            let e = s.call(f, &imf(a, &[a0 + 4, lb + 4, sebx, sesi, ld(lb), ld(lb + 4), ld(lb + 8), ld(lb + 0xC), ld(lb + 0x10)]));
            al = e & 0xFF;
        } else {
            bl = ((edx & 0xFFFF) != (loc[0] & 0xFFFF)) as u32;
        }
        let res = (ldb(a as u32) != 0 || bl != 0 || al != 0) as u32;
        s.eax = res;
        out4(&s, r);
    }
}


// --- 0x00731690 MyCharacterListener::vf4_at8 (frame 0x10: the original aligns ESP to 8 and keeps 8 bytes) --

unsafe fn e_731690(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let e = (a as u32).wrapping_sub(4);
        let ebp = e.wrapping_sub(4);
        let s0 = (ebp & !7).wrapping_sub(8);
        let a0 = arg(a, 0);
        let a1 = arg(a, 1);
        let a2 = arg(a, 2);
        let (sesi, sedi) = (r.esi, r.edi);
        let mut s = St::of(r);
        s.ebp = ebp;
        s.edi = a1;
        s.esi = this;
        s.ecx = ld(a1 + 0x40);
        s.eax = s0;
        s.call(0x0070_31C0, &imf(a, &[1, sedi, sesi, ld(s0), ld(s0 + 4)]));
        s.eax = ld(s.eax);
        s.ecx = a0;
        s.edx = ld(s.esi + 0x18);
        s.esi = a2;
        let (v, i) = (s.eax, s.edi);
        let d = s.edx;
        s.call(0x0073_0280, &imf(a, &[d, a0, v, i, sedi, sesi]));
        r.eax = s.eax;
        r.ecx = s.ecx;
        r.edx = s.edx;
    }
}

// --- 0x006FDD30 MyAction::vf7 (frame 0xC: a 3-float local copied from this + 0x20) -----------------------

unsafe fn e_6fdd30(r: &mut Pushad, a: *const u32) {
    unsafe {
        let this = r.ecx;
        let lb = r.esp;
        st(lb, fcopy(ld(this + 0x20)));
        st(lb + 4, fcopy(ld(this + 0x24)));
        st(lb + 8, fcopy(ld(this + 0x28)));
        let idx = rd(0x031B_F2BC);
        let sesi = r.esi;
        let mut s = St::of(r);
        s.eax = idx;
        let imp = rd(0x00DB_807C) as usize;
        s.call(imp, &imf(a, &[idx, sesi, ld(lb), ld(lb + 4), ld(lb + 8)]));
        s.ecx = s.eax;
        s.call(0x00D2_B850, &imf(a, &[0x30, 0x29, sesi, ld(lb), ld(lb + 4), ld(lb + 8)]));
        let obj = s.eax;
        s.ecx = ld(ld(arg(a, 0)));
        stw(obj + 4, 0x30);
        s.esi = lb;
        s.call(0x006F_DC20, &imf(a, &[obj, sesi, ld(lb), ld(lb + 4), ld(lb + 8)]));
        out4(&s, r);
    }
}

// --- generated wrappers, bodies and table ---

static CNT: [AtomicU32; 151] = [const { AtomicU32::new(0) }; 151];

const B_6AACF0: [u8; 86] = [0x57, 0x8B, 0xF9, 0x80, 0x7F, 0x1C, 0x01, 0x75, 0x47, 0x8B, 0x44, 0x24, 0x08, 0x3B, 0x47, 0x14, 0x7F, 0x3E, 0x8B, 0x4C, 0x24, 0x0C, 0x50, 0xE8, 0x14, 0xFB, 0xFF, 0xFF, 0x83, 0xF8, 0xFF, 0x74, 0x2F, 0x80, 0x7F, 0x0C, 0x01, 0x75, 0x09, 0x8B, 0x07, 0x8B, 0x50, 0x18, 0x8B, 0xCF, 0xFF, 0xD2, 0xA1, 0x8C, 0xAF, 0xEA, 0x00, 0xF7, 0xD8, 0x1B, 0xC0, 0xF7, 0xD0, 0x23, 0x05, 0x90, 0xAF, 0xEA, 0x00, 0x3B, 0xC7, 0x75, 0x05, 0xE8, 0x86, 0x07, 0x00, 0x00, 0xB0, 0x01, 0x5F, 0xC2, 0x08, 0x00, 0x32, 0xC0, 0x5F, 0xC2, 0x08, 0x00];
extern "C" fn w_6aacf0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[0]);
    unsafe { e_6aacf0(r, a) }
}
thunk!(t_6aacf0, w_6aacf0, "ret 8");
const B_6AAD50: [u8; 58] = [0x56, 0x8B, 0xF1, 0x80, 0x7E, 0x1C, 0x01, 0x75, 0x2D, 0x8B, 0x4C, 0x24, 0x08, 0x3B, 0x4E, 0x14, 0x7D, 0x24, 0x83, 0xF9, 0xFF, 0x7E, 0x1F, 0xE8, 0x44, 0xFC, 0xFF, 0xFF, 0xA1, 0x8C, 0xAF, 0xEA, 0x00, 0xF7, 0xD8, 0x1B, 0xC0, 0xF7, 0xD0, 0x23, 0x05, 0x90, 0xAF, 0xEA, 0x00, 0x3B, 0xC6, 0x75, 0x05, 0xE8, 0x3A, 0x07, 0x00, 0x00, 0x5E, 0xC2, 0x04, 0x00];
extern "C" fn w_6aad50(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[1]);
    unsafe { e_6aad50(r, a) }
}
thunk!(t_6aad50, w_6aad50, "ret 4");
const B_6AAE10: [u8; 16] = [0x80, 0x79, 0x1C, 0x01, 0x75, 0x09, 0x56, 0x8B, 0xF1, 0xE8, 0xC2, 0xF7, 0xFF, 0xFF, 0x5E, 0xC3];
extern "C" fn w_6aae10(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[2]);
    unsafe { e_6aae10(r, a) }
}
thunk!(t_6aae10, w_6aae10, "ret");
const B_6AAE20: [u8; 46] = [0x80, 0x79, 0x1C, 0x01, 0x75, 0x25, 0x8B, 0x44, 0x24, 0x04, 0x39, 0x41, 0x04, 0x8B, 0x54, 0x24, 0x08, 0x75, 0x05, 0x39, 0x51, 0x08, 0x74, 0x13, 0x80, 0x79, 0x0C, 0x01, 0x89, 0x41, 0x04, 0x89, 0x51, 0x08, 0x75, 0x07, 0x8B, 0x01, 0x8B, 0x50, 0x18, 0xFF, 0xD2, 0xC2, 0x08, 0x00];
extern "C" fn w_6aae20(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[3]);
    unsafe { e_6aae20(r, a) }
}
thunk!(t_6aae20, w_6aae20, "ret 8");
const B_6AAEA0: [u8; 70] = [0x80, 0x79, 0x1C, 0x01, 0x75, 0x3F, 0x8B, 0x51, 0x14, 0x83, 0xFA, 0x02, 0x7C, 0x37, 0x8B, 0x41, 0x04, 0xA3, 0x68, 0x68, 0xE9, 0x00, 0x8B, 0x41, 0x08, 0x8B, 0x49, 0x10, 0x3B, 0x0D, 0x18, 0x5A, 0x7D, 0x02, 0xA3, 0x6C, 0x68, 0xE9, 0x00, 0x7D, 0x1C, 0x8D, 0x04, 0x8D, 0x48, 0x52, 0x7D, 0x02, 0x85, 0xC0, 0x74, 0x11, 0x68, 0xF0, 0xAA, 0x6A, 0x00, 0x6A, 0x04, 0x52, 0x50, 0xE8, 0xAE, 0xB5, 0x5E, 0x00, 0x83, 0xC4, 0x10, 0xC3];
extern "C" fn w_6aaea0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[4]);
    unsafe { e_6aaea0(r, a) }
}
thunk!(t_6aaea0, w_6aaea0, "ret");
const B_6AAEF0: [u8; 27] = [0x80, 0x79, 0x1C, 0x01, 0x75, 0x12, 0x8A, 0x44, 0x24, 0x04, 0x3C, 0x01, 0x88, 0x41, 0x0C, 0x75, 0x07, 0x8B, 0x01, 0x8B, 0x50, 0x18, 0xFF, 0xD2, 0xC2, 0x04, 0x00];
extern "C" fn w_6aaef0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[5]);
    unsafe { e_6aaef0(r, a) }
}
thunk!(t_6aaef0, w_6aaef0, "ret 4");
const B_6AAF10: [u8; 41] = [0x80, 0x79, 0x1C, 0x01, 0x75, 0x20, 0x83, 0x79, 0x10, 0xFF, 0x74, 0x1A, 0x8B, 0x44, 0x24, 0x04, 0x85, 0xC0, 0x7E, 0x12, 0x3B, 0x41, 0x14, 0x7D, 0x0D, 0x8B, 0x49, 0x10, 0x03, 0xC8, 0x8D, 0x41, 0xFF, 0xE8, 0x6A, 0xF6, 0xFF, 0xFF, 0xC2, 0x04, 0x00];
extern "C" fn w_6aaf10(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[6]);
    unsafe { e_6aaf10(r, a) }
}
thunk!(t_6aaf10, w_6aaf10, "ret 4");
const B_6E86E0: [u8; 28] = [0x33, 0xC0, 0x89, 0x41, 0x04, 0x88, 0x41, 0x08, 0x88, 0x41, 0x49, 0x89, 0x41, 0x4C, 0x89, 0x41, 0x50, 0x89, 0x41, 0x58, 0xC7, 0x41, 0x60, 0xFF, 0xFF, 0xFF, 0xFF, 0xC3];
extern "C" fn w_6e86e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[7]);
    unsafe { e_6e86e0(r, a) }
}
thunk!(t_6e86e0, w_6e86e0, "ret");
const B_6E8700: [u8; 12] = [0x8B, 0xD1, 0xE8, 0xC9, 0xFE, 0xFF, 0xFF, 0xC6, 0x42, 0x49, 0x00, 0xC3];
extern "C" fn w_6e8700(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[8]);
    unsafe { e_6e8700(r, a) }
}
thunk!(t_6e8700, w_6e8700, "ret");
const B_6E8880: [u8; 32] = [0x33, 0xC0, 0x88, 0x41, 0x08, 0x88, 0x41, 0x49, 0x89, 0x41, 0x4C, 0x89, 0x41, 0x50, 0x89, 0x41, 0x58, 0xC7, 0x41, 0x60, 0xFF, 0xFF, 0xFF, 0xFF, 0xC7, 0x41, 0x04, 0x02, 0x00, 0x00, 0x00, 0xC3];
extern "C" fn w_6e8880(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[9]);
    unsafe { e_6e8880(r, a) }
}
thunk!(t_6e8880, w_6e8880, "ret");
const B_6E88A0: [u8; 12] = [0x8B, 0xD1, 0xE8, 0x29, 0xFD, 0xFF, 0xFF, 0xC6, 0x42, 0x49, 0x00, 0xC3];
extern "C" fn w_6e88a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[10]);
    unsafe { e_6e88a0(r, a) }
}
thunk!(t_6e88a0, w_6e88a0, "ret");
const B_6E8AC0: [u8; 71] = [0x33, 0xC0, 0x83, 0xCA, 0xFF, 0x88, 0x41, 0x08, 0x88, 0x41, 0x49, 0x89, 0x41, 0x4C, 0x89, 0x41, 0x50, 0x89, 0x41, 0x58, 0x89, 0x51, 0x60, 0xC7, 0x41, 0x04, 0x01, 0x00, 0x00, 0x00, 0xC7, 0x41, 0x64, 0x97, 0x57, 0xDC, 0x00, 0x89, 0x41, 0x68, 0x89, 0x51, 0x70, 0x89, 0x51, 0x74, 0x89, 0x81, 0xFC, 0x00, 0x00, 0x00, 0x89, 0x81, 0x80, 0x01, 0x00, 0x00, 0x89, 0x81, 0x04, 0x02, 0x00, 0x00, 0x89, 0x81, 0x88, 0x02, 0x00, 0x00, 0xC3];
extern "C" fn w_6e8ac0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[11]);
    unsafe { e_6e8ac0(r, a) }
}
thunk!(t_6e8ac0, w_6e8ac0, "ret");
const B_6E8B10: [u8; 12] = [0x8B, 0xD1, 0xE8, 0xB9, 0xFA, 0xFF, 0xFF, 0xC6, 0x42, 0x49, 0x00, 0xC3];
extern "C" fn w_6e8b10(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[12]);
    unsafe { e_6e8b10(r, a) }
}
thunk!(t_6e8b10, w_6e8b10, "ret");
const B_74F0C0: [u8; 11] = [0x8B, 0x44, 0x24, 0x04, 0x8B, 0x44, 0x81, 0x10, 0xC2, 0x04, 0x00];
extern "C" fn w_74f0c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[13]);
    unsafe { e_74f0c0(r, a) }
}
thunk!(t_74f0c0, w_74f0c0, "ret 4");
const B_7685A0: [u8; 17] = [0x80, 0x7C, 0x24, 0x04, 0x01, 0x75, 0x07, 0x8B, 0x01, 0x8B, 0x50, 0x0C, 0xFF, 0xD2, 0xC2, 0x04, 0x00];
extern "C" fn w_7685a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[14]);
    unsafe { e_7685a0(r, a) }
}
thunk!(t_7685a0, w_7685a0, "ret 4");
const B_784180: [u8; 52] = [0x56, 0x8B, 0xF1, 0x83, 0xBE, 0x00, 0x02, 0x00, 0x00, 0x00, 0xC6, 0x86, 0x04, 0x02, 0x00, 0x00, 0x00, 0x74, 0x1D, 0x8B, 0x06, 0x8B, 0x10, 0x57, 0x8B, 0x7C, 0x24, 0x0C, 0x57, 0xFF, 0xD2, 0x8B, 0x47, 0x44, 0x89, 0x46, 0x60, 0xC7, 0x86, 0x00, 0x02, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x5F, 0x5E, 0xC2, 0x04, 0x00];
extern "C" fn w_784180(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[15]);
    unsafe { e_784180(r, a) }
}
thunk!(t_784180, w_784180, "ret 4");
const B_7845A0: [u8; 7] = [0x8B, 0x81, 0x38, 0x02, 0x00, 0x00, 0xC3];
extern "C" fn w_7845a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[16]);
    unsafe { e_7845a0(r, a) }
}
thunk!(t_7845a0, w_7845a0, "ret");
const B_7845B0: [u8; 44] = [0x83, 0xB9, 0x30, 0x02, 0x00, 0x00, 0x0B, 0x74, 0x03, 0x33, 0xC0, 0xC3, 0x8B, 0x01, 0x8B, 0x50, 0x18, 0x6A, 0x00, 0xFF, 0xD2, 0x85, 0xC0, 0x74, 0xF0, 0x8B, 0x40, 0x08, 0xE8, 0x6F, 0x38, 0x00, 0x00, 0x85, 0xC0, 0x74, 0xE4, 0x8B, 0x40, 0x2C, 0x8B, 0x40, 0x0C, 0xC3];
extern "C" fn w_7845b0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[17]);
    unsafe { e_7845b0(r, a) }
}
thunk!(t_7845b0, w_7845b0, "ret");
const B_7845E0: [u8; 29] = [0x80, 0xB9, 0x04, 0x02, 0x00, 0x00, 0x00, 0x74, 0x11, 0x8B, 0x01, 0x8B, 0x50, 0x38, 0xFF, 0xD2, 0x85, 0xC0, 0x7E, 0x06, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3, 0x33, 0xC0, 0xC3];
extern "C" fn w_7845e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[18]);
    unsafe { e_7845e0(r, a) }
}
thunk!(t_7845e0, w_7845e0, "ret");
const B_78CA30: [u8; 50] = [0x33, 0xC0, 0x89, 0x41, 0x28, 0x89, 0x41, 0x24, 0x89, 0x41, 0x20, 0x88, 0x41, 0x2C, 0x88, 0x41, 0x0C, 0x88, 0x41, 0x0D, 0x8B, 0x15, 0x08, 0x63, 0x3D, 0x03, 0x89, 0x51, 0x08, 0x89, 0x41, 0x10, 0xC7, 0x41, 0x14, 0xFF, 0xFF, 0xFF, 0xFF, 0x88, 0x41, 0x1C, 0xC7, 0x41, 0x18, 0x03, 0x00, 0x00, 0x00, 0xC3];
extern "C" fn w_78ca30(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[19]);
    unsafe { e_78ca30(r, a) }
}
thunk!(t_78ca30, w_78ca30, "ret");
const B_78CA70: [u8; 62] = [0x8B, 0x44, 0x24, 0x08, 0x0F, 0xB7, 0x10, 0x53, 0x8A, 0x59, 0x2C, 0x56, 0x8B, 0x74, 0x24, 0x0C, 0x88, 0x1C, 0x32, 0x66, 0x83, 0x00, 0x01, 0x0F, 0xB7, 0x10, 0x57, 0x8B, 0x79, 0x24, 0x0F, 0xB7, 0xD2, 0x89, 0x3C, 0x32, 0x66, 0x83, 0x00, 0x04, 0x0F, 0xB7, 0x10, 0x8B, 0x49, 0x28, 0x0F, 0xB7, 0xD2, 0x5F, 0x89, 0x0C, 0x32, 0x66, 0x83, 0x00, 0x04, 0x5E, 0x5B, 0xC2, 0x08, 0x00];
extern "C" fn w_78ca70(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[20]);
    unsafe { e_78ca70(r, a) }
}
thunk!(t_78ca70, w_78ca70, "ret 8");
const B_78CAB0: [u8; 50] = [0x8B, 0x44, 0x24, 0x08, 0x8B, 0x10, 0x56, 0x8B, 0x74, 0x24, 0x08, 0x80, 0x3C, 0x16, 0x00, 0x0F, 0x95, 0xC2, 0x88, 0x51, 0x2C, 0x83, 0x00, 0x01, 0x8B, 0x10, 0x8B, 0x14, 0x32, 0x89, 0x51, 0x20, 0x83, 0x00, 0x04, 0x8B, 0x10, 0x8B, 0x14, 0x32, 0x89, 0x51, 0x28, 0x83, 0x00, 0x04, 0x5E, 0xC2, 0x08, 0x00];
extern "C" fn w_78cab0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[21]);
    unsafe { e_78cab0(r, a) }
}
thunk!(t_78cab0, w_78cab0, "ret 8");
const B_78CFD0: [u8; 53] = [0x33, 0xC0, 0x88, 0x41, 0x20, 0x89, 0x41, 0x24, 0x89, 0x41, 0x28, 0x88, 0x41, 0x2C, 0x88, 0x41, 0x0C, 0x88, 0x41, 0x0D, 0x8B, 0x15, 0x08, 0x63, 0x3D, 0x03, 0x89, 0x51, 0x08, 0x89, 0x41, 0x10, 0xC7, 0x41, 0x14, 0xFF, 0xFF, 0xFF, 0xFF, 0x88, 0x41, 0x1C, 0xC7, 0x41, 0x18, 0x03, 0x00, 0x00, 0x00, 0x88, 0x41, 0x2D, 0xC3];
extern "C" fn w_78cfd0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[22]);
    unsafe { e_78cfd0(r, a) }
}
thunk!(t_78cfd0, w_78cfd0, "ret");
const B_7FCD40: [u8; 12] = [0x8B, 0x41, 0x04, 0x03, 0xC0, 0x03, 0xC0, 0x03, 0xC0, 0xC2, 0x04, 0x00];
extern "C" fn w_7fcd40(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[23]);
    unsafe { e_7fcd40(r, a) }
}
thunk!(t_7fcd40, w_7fcd40, "ret 4");
const B_7FE0A0: [u8; 6] = [0x8B, 0x41, 0x04, 0xC2, 0x04, 0x00];
extern "C" fn w_7fe0a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[24]);
    unsafe { e_7fe0a0(r, a) }
}
thunk!(t_7fe0a0, w_7fe0a0, "ret 4");
const B_7FE690: [u8; 8] = [0xB8, 0x60, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_7fe690(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[25]);
    unsafe { e_7fe690(r, a) }
}
thunk!(t_7fe690, w_7fe690, "ret 4");
const B_80C5C0: [u8; 43] = [0x33, 0xC0, 0x89, 0x41, 0x30, 0x88, 0x41, 0x34, 0x89, 0x41, 0x38, 0xC7, 0x41, 0x3C, 0x01, 0x00, 0x00, 0x00, 0x88, 0x41, 0x41, 0x88, 0x41, 0x42, 0x88, 0x41, 0x43, 0x88, 0x41, 0x44, 0x88, 0x41, 0x46, 0x88, 0x41, 0x47, 0x88, 0x41, 0x48, 0x88, 0x41, 0x49, 0xC3];
extern "C" fn w_80c5c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[26]);
    unsafe { e_80c5c0(r, a) }
}
thunk!(t_80c5c0, w_80c5c0, "ret");
const B_769130: [u8; 127] = [0x57, 0x8B, 0xF9, 0x80, 0x7F, 0x60, 0x00, 0x74, 0x1E, 0x80, 0x7F, 0x14, 0x00, 0x74, 0x0D, 0xC6, 0x47, 0x14, 0x00, 0xC7, 0x47, 0x70, 0xD0, 0xB3, 0xE1, 0x00, 0xEB, 0x0B, 0xC6, 0x47, 0x14, 0x01, 0xC7, 0x47, 0x70, 0xCC, 0xB3, 0xE1, 0x00, 0x80, 0x7C, 0x24, 0x08, 0x01, 0x75, 0x07, 0x8B, 0x07, 0x8B, 0x50, 0x0C, 0xFF, 0xD2, 0x8B, 0x47, 0x24, 0x8B, 0x50, 0x04, 0x8D, 0x4F, 0x24, 0x6A, 0x00, 0xFF, 0xD2, 0x8B, 0x47, 0x4C, 0x8B, 0x50, 0x04, 0x8D, 0x4F, 0x4C, 0x6A, 0x00, 0xFF, 0xD2, 0x80, 0x7F, 0x14, 0x00, 0x74, 0x26, 0x56, 0x8B, 0xB7, 0x80, 0x00, 0x00, 0x00, 0x85, 0xF6, 0x74, 0x1A, 0x8B, 0x06, 0x8B, 0x50, 0x04, 0x6A, 0x01, 0x8B, 0xCE, 0xFF, 0xD2, 0x8B, 0x76, 0x18, 0x3B, 0xB7, 0x80, 0x00, 0x00, 0x00, 0x74, 0x04, 0x85, 0xF6, 0x75, 0xE6, 0x5E, 0x5F, 0xC2, 0x04, 0x00];
extern "C" fn w_769130(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[27]);
    unsafe { e_769130(r, a) }
}
thunk!(t_769130, w_769130, "ret 4");
const B_768DF0: [u8; 172] = [0x51, 0x80, 0x7C, 0x24, 0x08, 0x01, 0x56, 0x8B, 0xF1, 0x75, 0x07, 0x8B, 0x06, 0x8B, 0x50, 0x0C, 0xFF, 0xD2, 0xA1, 0x68, 0xF4, 0x34, 0x02, 0xDB, 0x05, 0x68, 0xF4, 0x34, 0x02, 0x32, 0xD2, 0x85, 0xC0, 0x88, 0x56, 0x14, 0x88, 0x56, 0x2C, 0x8A, 0x0D, 0x71, 0xF4, 0x34, 0x02, 0x7D, 0x06, 0xD8, 0x05, 0xD8, 0xBF, 0xE5, 0x00, 0xA1, 0x64, 0xF4, 0x34, 0x02, 0xD9, 0x5C, 0x24, 0x0C, 0x85, 0xC0, 0xDB, 0x05, 0x64, 0xF4, 0x34, 0x02, 0x7D, 0x06, 0xD8, 0x05, 0xD8, 0xBF, 0xE5, 0x00, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x0C, 0xD9, 0x46, 0x0C, 0xD8, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7B, 0x43, 0xD9, 0x46, 0x04, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x74, 0x39, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x46, 0x10, 0xD8, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7B, 0x27, 0xD9, 0x46, 0x08, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x74, 0x1D, 0x3A, 0xCA, 0xC6, 0x46, 0x2C, 0x01, 0x74, 0x15, 0xC6, 0x46, 0x14, 0x01, 0x8B, 0x76, 0x24, 0x38, 0x16, 0x0F, 0x94, 0xC1, 0x88, 0x0E, 0x5E, 0x59, 0xC2, 0x04, 0x00, 0xDD, 0xD8, 0x5E, 0x59, 0xC2, 0x04, 0x00];
extern "C" fn w_768df0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[28]);
    unsafe { e_768df0(r, a) }
}
thunk!(t_768df0, w_768df0, "ret 4");
const B_78D1C0: [u8; 78] = [0x8A, 0x41, 0x2C, 0xF6, 0xD8, 0x1A, 0xC0, 0x56, 0x8B, 0x74, 0x24, 0x08, 0x57, 0x83, 0xE0, 0x02, 0x80, 0x79, 0x20, 0x00, 0x0F, 0x95, 0xC2, 0x0A, 0xC2, 0x8B, 0x54, 0x24, 0x10, 0x0F, 0xB7, 0x3A, 0x88, 0x04, 0x37, 0x66, 0x83, 0x02, 0x01, 0x0F, 0xB7, 0x02, 0x8B, 0x49, 0x24, 0x0F, 0xB7, 0xC0, 0x89, 0x0C, 0x30, 0x66, 0x83, 0x02, 0x04, 0x0F, 0xB7, 0x0A, 0xE8, 0x91, 0xF8, 0x06, 0x00, 0x0F, 0xB7, 0xC9, 0x89, 0x04, 0x31, 0x66, 0x83, 0x02, 0x04, 0x5F, 0x5E, 0xC2, 0x08, 0x00];
extern "C" fn w_78d1c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[29]);
    unsafe { e_78d1c0(r, a) }
}
thunk!(t_78d1c0, w_78d1c0, "ret 8");
const B_78D210: [u8; 134] = [0x8B, 0x44, 0x24, 0x08, 0x56, 0x8B, 0xF1, 0x8B, 0x08, 0x83, 0xC1, 0x01, 0x57, 0x8B, 0x7C, 0x24, 0x0C, 0x8A, 0x54, 0x39, 0xFF, 0x89, 0x08, 0x8A, 0xCA, 0x80, 0xE1, 0x01, 0x88, 0x4E, 0x20, 0xD0, 0xEA, 0x80, 0xE2, 0x01, 0x88, 0x56, 0x2C, 0x8B, 0x10, 0x8B, 0x0C, 0x17, 0x89, 0x4E, 0x24, 0x83, 0x00, 0x04, 0x8B, 0x08, 0x8B, 0x3C, 0x39, 0x83, 0xC1, 0x04, 0x89, 0x08, 0x80, 0x7E, 0x2C, 0x00, 0x75, 0x37, 0xA1, 0x14, 0x8C, 0x52, 0x02, 0x85, 0xC0, 0x74, 0x16, 0x8B, 0x40, 0x08, 0x8B, 0x15, 0xC8, 0xA3, 0x52, 0x02, 0x2B, 0xF8, 0x01, 0x7E, 0x24, 0x5F, 0x89, 0x56, 0x28, 0x5E, 0xC2, 0x08, 0x00, 0xA1, 0x60, 0xB1, 0x12, 0x02, 0x8B, 0x15, 0xC8, 0xA3, 0x52, 0x02, 0x2B, 0xF8, 0x01, 0x7E, 0x24, 0x5F, 0x89, 0x56, 0x28, 0x5E, 0xC2, 0x08, 0x00, 0xA1, 0xC8, 0xA3, 0x52, 0x02, 0x5F, 0x89, 0x46, 0x28, 0x5E, 0xC2, 0x08, 0x00];
extern "C" fn w_78d210(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[30]);
    unsafe { e_78d210(r, a) }
}
thunk!(t_78d210, w_78d210, "ret 8");
const B_78D530: [u8; 137] = [0x8B, 0x41, 0x20, 0x3B, 0x05, 0x08, 0x63, 0x3D, 0x03, 0x74, 0x0A, 0x80, 0x79, 0x28, 0x00, 0x75, 0x04, 0xB0, 0x01, 0xEB, 0x02, 0x32, 0xC0, 0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x8B, 0x74, 0x24, 0x10, 0x0F, 0xB7, 0x16, 0x88, 0x04, 0x1A, 0x66, 0x83, 0x06, 0x01, 0x84, 0xC0, 0x0F, 0xB7, 0x16, 0x74, 0x12, 0x8B, 0x49, 0x20, 0x0F, 0xB7, 0xC2, 0x89, 0x0C, 0x18, 0x66, 0x83, 0x06, 0x04, 0x5E, 0x5B, 0xC2, 0x08, 0x00, 0x55, 0x8D, 0x69, 0x28, 0x8B, 0xC5, 0x57, 0x8D, 0x78, 0x01, 0x8B, 0xFF, 0x8A, 0x08, 0x83, 0xC0, 0x01, 0x84, 0xC9, 0x75, 0xF7, 0x2B, 0xC7, 0x0F, 0xB7, 0xF8, 0x0F, 0xB7, 0xC7, 0x0F, 0xB7, 0xCA, 0x50, 0x03, 0xCB, 0x55, 0x51, 0xE8, 0xB2, 0x32, 0x51, 0x00, 0x66, 0x01, 0x3E, 0x0F, 0xB7, 0x06, 0x83, 0xC4, 0x0C, 0x0F, 0xB7, 0xD0, 0x5F, 0xC6, 0x04, 0x1A, 0x00, 0x66, 0x83, 0x06, 0x01, 0x5D, 0x5E, 0x5B, 0xC2, 0x08, 0x00];
extern "C" fn w_78d530(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[31]);
    unsafe { e_78d530(r, a) }
}
thunk!(t_78d530, w_78d530, "ret 8");
const B_7FDC40: [u8; 71] = [0x8B, 0x44, 0x24, 0x04, 0x85, 0xC0, 0x75, 0x05, 0x32, 0xC0, 0xC2, 0x08, 0x00, 0x57, 0x8B, 0x7C, 0x24, 0x0C, 0x85, 0xFF, 0x75, 0x06, 0xB0, 0x01, 0x5F, 0xC2, 0x08, 0x00, 0x56, 0x8B, 0x71, 0x04, 0x33, 0xD2, 0x85, 0xF6, 0x76, 0x13, 0x2B, 0xF8, 0x8A, 0x08, 0x3A, 0x0C, 0x07, 0x75, 0x11, 0x83, 0xC2, 0x01, 0x83, 0xC0, 0x01, 0x3B, 0xD6, 0x72, 0xEF, 0x5E, 0x32, 0xC0, 0x5F, 0xC2, 0x08, 0x00, 0x5E, 0xB0, 0x01, 0x5F, 0xC2, 0x08, 0x00];
extern "C" fn w_7fdc40(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[32]);
    unsafe { e_7fdc40(r, a) }
}
thunk!(t_7fdc40, w_7fdc40, "ret 8");
const B_7FDDB0: [u8; 113] = [0x8B, 0x54, 0x24, 0x04, 0x85, 0xD2, 0x57, 0x8B, 0xF9, 0x75, 0x06, 0x32, 0xC0, 0x5F, 0xC2, 0x08, 0x00, 0x55, 0x8B, 0x6C, 0x24, 0x10, 0x85, 0xED, 0x75, 0x07, 0x5D, 0xB0, 0x01, 0x5F, 0xC2, 0x08, 0x00, 0x53, 0x56, 0x8B, 0x77, 0x08, 0x33, 0xC9, 0x85, 0xF6, 0x76, 0x19, 0x8B, 0xC2, 0x2B, 0xEA, 0x8A, 0x18, 0x3A, 0x1C, 0x28, 0x75, 0x31, 0x83, 0xC1, 0x01, 0x83, 0xC0, 0x01, 0x3B, 0xCE, 0x72, 0xEF, 0x8B, 0x6C, 0x24, 0x18, 0x8B, 0x4F, 0x0C, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xD3, 0xE0, 0x8A, 0x0C, 0x16, 0x8A, 0x14, 0x2E, 0x5E, 0x83, 0xE8, 0x01, 0x22, 0xC8, 0x22, 0xD0, 0x5B, 0x3A, 0xCA, 0x5D, 0x0F, 0x95, 0xC0, 0x5F, 0xC2, 0x08, 0x00, 0x5E, 0x5B, 0x5D, 0xB0, 0x01, 0x5F, 0xC2, 0x08, 0x00];
extern "C" fn w_7fddb0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[33]);
    unsafe { e_7fddb0(r, a) }
}
thunk!(t_7fddb0, w_7fddb0, "ret 8");
const B_7FE830: [u8; 18] = [0x83, 0xC1, 0x04, 0x8B, 0x01, 0xC7, 0x44, 0x24, 0x04, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x50, 0x0C, 0xFF, 0xE2];
extern "C" fn w_7fe830(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[34]);
    unsafe { e_7fe830(r, a) }
}
thunk!(t_7fe830, w_7fe830, "ret 4");
const B_810E30: [u8; 64] = [0x53, 0x33, 0xDB, 0x56, 0x6A, 0x29, 0x8D, 0x71, 0x59, 0x53, 0x56, 0x89, 0x59, 0x30, 0x88, 0x59, 0x34, 0x89, 0x59, 0x38, 0xC7, 0x41, 0x3C, 0x01, 0x00, 0x00, 0x00, 0x88, 0x59, 0x41, 0x88, 0x59, 0x42, 0x88, 0x59, 0x43, 0x88, 0x59, 0x44, 0x88, 0x59, 0x46, 0x88, 0x59, 0x47, 0x88, 0x59, 0x48, 0x88, 0x59, 0x49, 0xE8, 0x58, 0xFD, 0x48, 0x00, 0x83, 0xC4, 0x0C, 0x88, 0x1E, 0x5E, 0x5B, 0xC3];
extern "C" fn w_810e30(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[35]);
    unsafe { e_810e30(r, a) }
}
thunk!(t_810e30, w_810e30, "ret");
const B_810E70: [u8; 106] = [0x53, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x56, 0x57, 0x55, 0x8B, 0xD9, 0xE8, 0x70, 0xB7, 0xFF, 0xFF, 0x8B, 0x45, 0x4C, 0x89, 0x43, 0x4C, 0x8B, 0x4D, 0x50, 0x89, 0x4B, 0x50, 0x8B, 0x55, 0x54, 0x89, 0x53, 0x54, 0xC7, 0x43, 0x59, 0x00, 0x00, 0x00, 0x00, 0x8D, 0x7B, 0x59, 0x8D, 0x75, 0x59, 0xB9, 0x0A, 0x00, 0x00, 0x00, 0xF3, 0xA5, 0xA4, 0x8A, 0x45, 0x58, 0x88, 0x43, 0x58, 0x8A, 0x8D, 0x82, 0x00, 0x00, 0x00, 0x88, 0x8B, 0x82, 0x00, 0x00, 0x00, 0x8A, 0x95, 0x86, 0x00, 0x00, 0x00, 0x5F, 0x88, 0x93, 0x86, 0x00, 0x00, 0x00, 0x66, 0x8B, 0x85, 0x84, 0x00, 0x00, 0x00, 0x5E, 0x5D, 0x66, 0x89, 0x83, 0x84, 0x00, 0x00, 0x00, 0x5B, 0xC2, 0x04, 0x00];
extern "C" fn w_810e70(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[36]);
    unsafe { e_810e70(r, a) }
}
thunk!(t_810e70, w_810e70, "ret 4");
const B_810EE0: [u8; 144] = [0x8B, 0x44, 0x24, 0x04, 0x56, 0x83, 0xC0, 0x59, 0xBA, 0x29, 0x00, 0x00, 0x00, 0x83, 0xC1, 0x59, 0x57, 0x8B, 0x31, 0x3B, 0x30, 0x75, 0x12, 0x83, 0xEA, 0x04, 0x83, 0xC0, 0x04, 0x83, 0xC1, 0x04, 0x83, 0xFA, 0x04, 0x73, 0xEC, 0x85, 0xD2, 0x74, 0x60, 0x0F, 0xB6, 0x31, 0x0F, 0xB6, 0x38, 0x2B, 0xF7, 0x75, 0x45, 0x83, 0xEA, 0x01, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x01, 0x85, 0xD2, 0x74, 0x49, 0x0F, 0xB6, 0x31, 0x0F, 0xB6, 0x38, 0x2B, 0xF7, 0x75, 0x2E, 0x83, 0xEA, 0x01, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x01, 0x85, 0xD2, 0x74, 0x32, 0x0F, 0xB6, 0x31, 0x0F, 0xB6, 0x38, 0x2B, 0xF7, 0x75, 0x17, 0x83, 0xEA, 0x01, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x01, 0x85, 0xD2, 0x74, 0x1B, 0x0F, 0xB6, 0x31, 0x0F, 0xB6, 0x00, 0x2B, 0xF0, 0x74, 0x11, 0x85, 0xF6, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x7F, 0x0A, 0x5F, 0x83, 0xC8, 0xFF, 0x5E, 0xC2, 0x04, 0x00, 0x33, 0xC0, 0x5F, 0x5E, 0xC2, 0x04, 0x00];
extern "C" fn w_810ee0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[37]);
    unsafe { e_810ee0(r, a) }
}
thunk!(t_810ee0, w_810ee0, "ret 4");
const B_810F70: [u8; 85] = [0x8B, 0x44, 0x24, 0x08, 0x8B, 0x54, 0x24, 0x04, 0x53, 0x8B, 0x59, 0x08, 0x56, 0x0F, 0xB7, 0x30, 0x57, 0x8B, 0x79, 0x04, 0x89, 0x3C, 0x16, 0x89, 0x5C, 0x16, 0x04, 0x66, 0x83, 0x00, 0x08, 0x0F, 0xB7, 0x30, 0x8B, 0x79, 0x0C, 0x8B, 0x59, 0x10, 0x0F, 0xB7, 0xF6, 0x89, 0x3C, 0x16, 0x89, 0x5C, 0x16, 0x04, 0x66, 0x83, 0x00, 0x08, 0x0F, 0xB7, 0x30, 0x8B, 0x79, 0x28, 0x0F, 0xB7, 0xF6, 0x89, 0x3C, 0x16, 0x66, 0x83, 0x00, 0x04, 0x8B, 0x31, 0x50, 0x8B, 0x46, 0x28, 0x52, 0xFF, 0xD0, 0x5F, 0x5E, 0x5B, 0xC2, 0x08, 0x00];
extern "C" fn w_810f70(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[38]);
    unsafe { e_810f70(r, a) }
}
thunk!(t_810f70, w_810f70, "ret 8");
const B_810FD0: [u8; 36] = [0x8B, 0x54, 0x24, 0x08, 0x56, 0x8B, 0x74, 0x24, 0x08, 0x57, 0x8B, 0xF9, 0x8D, 0x47, 0x04, 0xE8, 0x2C, 0x68, 0x00, 0x00, 0x8B, 0x07, 0x52, 0x8B, 0x50, 0x2C, 0x56, 0x8B, 0xCF, 0xFF, 0xD2, 0x5F, 0x5E, 0xC2, 0x08, 0x00];
extern "C" fn w_810fd0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[39]);
    unsafe { e_810fd0(r, a) }
}
thunk!(t_810fd0, w_810fd0, "ret 8");
const B_8110D0: [u8; 164] = [0x53, 0x56, 0x8B, 0x74, 0x24, 0x10, 0x8B, 0x16, 0x83, 0xC2, 0x02, 0x57, 0x8B, 0x7C, 0x24, 0x10, 0x0F, 0xB7, 0x44, 0x3A, 0xFE, 0x89, 0x16, 0x8A, 0xD0, 0x80, 0xE2, 0x01, 0x88, 0x51, 0x41, 0x8A, 0xD0, 0xD0, 0xEA, 0x80, 0xE2, 0x01, 0x88, 0x51, 0x42, 0x8A, 0xD0, 0xC0, 0xEA, 0x02, 0x80, 0xE2, 0x01, 0x88, 0x51, 0x43, 0x8A, 0xD0, 0xC0, 0xEA, 0x03, 0x80, 0xE2, 0x01, 0x88, 0x51, 0x46, 0x8A, 0xD0, 0xC0, 0xEA, 0x04, 0x80, 0xE2, 0x01, 0x88, 0x51, 0x44, 0x8A, 0xD0, 0xC0, 0xEA, 0x05, 0x80, 0xE2, 0x01, 0x88, 0x51, 0x47, 0x8A, 0xD0, 0xC0, 0xEA, 0x06, 0x80, 0xE2, 0x01, 0x88, 0x51, 0x49, 0x8A, 0xD0, 0xC0, 0xEA, 0x07, 0x8A, 0xC4, 0x24, 0x01, 0x88, 0x41, 0x45, 0x80, 0xE2, 0x01, 0x88, 0x51, 0x40, 0x8B, 0x06, 0x8A, 0x14, 0x38, 0x83, 0xC0, 0x01, 0x89, 0x06, 0x8A, 0x1C, 0x38, 0x83, 0xC0, 0x01, 0x89, 0x06, 0x84, 0xD2, 0x0F, 0xB6, 0xD3, 0x0F, 0x95, 0xC0, 0x88, 0x41, 0x34, 0x89, 0x51, 0x38, 0x8B, 0x06, 0x0F, 0xBE, 0x14, 0x38, 0x5F, 0x89, 0x51, 0x3C, 0x83, 0x06, 0x01, 0x5E, 0x5B, 0xC2, 0x08, 0x00];
extern "C" fn w_8110d0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[40]);
    unsafe { e_8110d0(r, a) }
}
thunk!(t_8110d0, w_8110d0, "ret 8");
const B_8112D0: [u8; 156] = [0x8B, 0x44, 0x24, 0x08, 0x55, 0x8B, 0xE9, 0x8B, 0x08, 0x56, 0x8B, 0x74, 0x24, 0x0C, 0x8A, 0x14, 0x0E, 0x88, 0x55, 0x2C, 0x83, 0x00, 0x01, 0x8B, 0x08, 0x8A, 0x0C, 0x31, 0x88, 0x4D, 0x58, 0x83, 0x00, 0x01, 0x57, 0x8B, 0x38, 0x8D, 0x55, 0x4D, 0xB9, 0x02, 0x00, 0x00, 0x00, 0x53, 0x8B, 0xFF, 0x0F, 0xB6, 0x1C, 0x37, 0x88, 0x5A, 0xFF, 0x83, 0x00, 0x01, 0x8B, 0x38, 0x0F, 0xB6, 0x1C, 0x37, 0x88, 0x1A, 0x83, 0x00, 0x01, 0x8B, 0x38, 0x0F, 0xB6, 0x1C, 0x37, 0x88, 0x5A, 0x01, 0x83, 0x00, 0x01, 0x8B, 0x38, 0x0F, 0xB6, 0x1C, 0x37, 0x88, 0x5A, 0x02, 0x83, 0x00, 0x01, 0x8B, 0x38, 0x0F, 0xB6, 0x1C, 0x37, 0x88, 0x5A, 0x03, 0x83, 0x00, 0x01, 0x8B, 0x38, 0x0F, 0xB6, 0x1C, 0x37, 0x88, 0x5A, 0x04, 0x83, 0x00, 0x01, 0x8B, 0x38, 0x83, 0xC2, 0x06, 0x83, 0xE9, 0x01, 0x75, 0xB1, 0x33, 0xD2, 0x5B, 0x8A, 0x0C, 0x37, 0x88, 0x4C, 0x2A, 0x59, 0x83, 0x00, 0x01, 0x8B, 0x38, 0x83, 0xC2, 0x01, 0x83, 0xFA, 0x29, 0x72, 0xEC, 0x5F, 0x5E, 0x5D, 0xC2, 0x08, 0x00];
extern "C" fn w_8112d0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[41]);
    unsafe { e_8112d0(r, a) }
}
thunk!(t_8112d0, w_8112d0, "ret 8");
const B_85A7D0: [u8; 7] = [0x8D, 0x81, 0xEC, 0x00, 0x00, 0x00, 0xC3];
extern "C" fn w_85a7d0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[42]);
    unsafe { e_85a7d0(r, a) }
}
thunk!(t_85a7d0, w_85a7d0, "ret");
const B_85A830: [u8; 7] = [0x8D, 0x81, 0xEC, 0x00, 0x00, 0x00, 0xC3];
extern "C" fn w_85a830(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[43]);
    unsafe { e_85a830(r, a) }
}
thunk!(t_85a830, w_85a830, "ret");
const B_85A8A0: [u8; 7] = [0x8D, 0x81, 0xEC, 0x00, 0x00, 0x00, 0xC3];
extern "C" fn w_85a8a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[44]);
    unsafe { e_85a8a0(r, a) }
}
thunk!(t_85a8a0, w_85a8a0, "ret");
const B_869F60: [u8; 7] = [0x8D, 0x81, 0x08, 0x01, 0x00, 0x00, 0xC3];
extern "C" fn w_869f60(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[45]);
    unsafe { e_869f60(r, a) }
}
thunk!(t_869f60, w_869f60, "ret");
const B_869FC0: [u8; 7] = [0x8D, 0x81, 0x08, 0x01, 0x00, 0x00, 0xC3];
extern "C" fn w_869fc0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[46]);
    unsafe { e_869fc0(r, a) }
}
thunk!(t_869fc0, w_869fc0, "ret");
const B_86A030: [u8; 7] = [0x8D, 0x81, 0x08, 0x01, 0x00, 0x00, 0xC3];
extern "C" fn w_86a030(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[47]);
    unsafe { e_86a030(r, a) }
}
thunk!(t_86a030, w_86a030, "ret");
const B_845DD0: [u8; 18] = [0x8B, 0x44, 0x24, 0x04, 0x8B, 0xD0, 0xC1, 0xE2, 0x04, 0x2B, 0xD0, 0x8D, 0x44, 0x91, 0x44, 0xC2, 0x04, 0x00];
extern "C" fn w_845dd0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[48]);
    unsafe { e_845dd0(r, a) }
}
thunk!(t_845dd0, w_845dd0, "ret 4");
const B_845E30: [u8; 18] = [0x8B, 0x44, 0x24, 0x04, 0x8B, 0xD0, 0xC1, 0xE2, 0x04, 0x2B, 0xD0, 0x8D, 0x44, 0x91, 0x44, 0xC2, 0x04, 0x00];
extern "C" fn w_845e30(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[49]);
    unsafe { e_845e30(r, a) }
}
thunk!(t_845e30, w_845e30, "ret 4");
const B_845EA0: [u8; 18] = [0x8B, 0x44, 0x24, 0x04, 0x8B, 0xD0, 0xC1, 0xE2, 0x04, 0x2B, 0xD0, 0x8D, 0x44, 0x91, 0x44, 0xC2, 0x04, 0x00];
extern "C" fn w_845ea0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[50]);
    unsafe { e_845ea0(r, a) }
}
thunk!(t_845ea0, w_845ea0, "ret 4");
const B_84F310: [u8; 18] = [0x8B, 0x44, 0x24, 0x04, 0x8B, 0xD0, 0xC1, 0xE2, 0x04, 0x2B, 0xD0, 0x8D, 0x44, 0x91, 0x44, 0xC2, 0x04, 0x00];
extern "C" fn w_84f310(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[51]);
    unsafe { e_84f310(r, a) }
}
thunk!(t_84f310, w_84f310, "ret 4");
const B_84F370: [u8; 18] = [0x8B, 0x44, 0x24, 0x04, 0x8B, 0xD0, 0xC1, 0xE2, 0x04, 0x2B, 0xD0, 0x8D, 0x44, 0x91, 0x44, 0xC2, 0x04, 0x00];
extern "C" fn w_84f370(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[52]);
    unsafe { e_84f370(r, a) }
}
thunk!(t_84f370, w_84f370, "ret 4");
const B_84F3E0: [u8; 18] = [0x8B, 0x44, 0x24, 0x04, 0x8B, 0xD0, 0xC1, 0xE2, 0x04, 0x2B, 0xD0, 0x8D, 0x44, 0x91, 0x44, 0xC2, 0x04, 0x00];
extern "C" fn w_84f3e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[53]);
    unsafe { e_84f3e0(r, a) }
}
thunk!(t_84f3e0, w_84f3e0, "ret 4");
const B_85A7E0: [u8; 20] = [0x8B, 0x44, 0x24, 0x04, 0x69, 0xC0, 0xE8, 0x00, 0x00, 0x00, 0x8D, 0x84, 0x08, 0xF0, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_85a7e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[54]);
    unsafe { e_85a7e0(r, a) }
}
thunk!(t_85a7e0, w_85a7e0, "ret 4");
const B_85A840: [u8; 20] = [0x8B, 0x44, 0x24, 0x04, 0x69, 0xC0, 0xE8, 0x00, 0x00, 0x00, 0x8D, 0x84, 0x08, 0xF0, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_85a840(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[55]);
    unsafe { e_85a840(r, a) }
}
thunk!(t_85a840, w_85a840, "ret 4");
const B_85A8B0: [u8; 20] = [0x8B, 0x44, 0x24, 0x04, 0x69, 0xC0, 0xE8, 0x00, 0x00, 0x00, 0x8D, 0x84, 0x08, 0xF0, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_85a8b0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[56]);
    unsafe { e_85a8b0(r, a) }
}
thunk!(t_85a8b0, w_85a8b0, "ret 4");
const B_85E830: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0xC1, 0xE0, 0x06, 0x8D, 0x44, 0x08, 0x48, 0xC2, 0x04, 0x00];
extern "C" fn w_85e830(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[57]);
    unsafe { e_85e830(r, a) }
}
thunk!(t_85e830, w_85e830, "ret 4");
const B_85E880: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0xC1, 0xE0, 0x06, 0x8D, 0x44, 0x08, 0x48, 0xC2, 0x04, 0x00];
extern "C" fn w_85e880(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[58]);
    unsafe { e_85e880(r, a) }
}
thunk!(t_85e880, w_85e880, "ret 4");
const B_85E8E0: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0xC1, 0xE0, 0x06, 0x8D, 0x44, 0x08, 0x48, 0xC2, 0x04, 0x00];
extern "C" fn w_85e8e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[59]);
    unsafe { e_85e8e0(r, a) }
}
thunk!(t_85e8e0, w_85e8e0, "ret 4");
const B_869F70: [u8; 17] = [0x8B, 0x44, 0x24, 0x04, 0xC1, 0xE0, 0x08, 0x8D, 0x84, 0x08, 0x10, 0x01, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_869f70(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[60]);
    unsafe { e_869f70(r, a) }
}
thunk!(t_869f70, w_869f70, "ret 4");
const B_869FD0: [u8; 17] = [0x8B, 0x44, 0x24, 0x04, 0xC1, 0xE0, 0x08, 0x8D, 0x84, 0x08, 0x10, 0x01, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_869fd0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[61]);
    unsafe { e_869fd0(r, a) }
}
thunk!(t_869fd0, w_869fd0, "ret 4");
const B_86A040: [u8; 17] = [0x8B, 0x44, 0x24, 0x04, 0xC1, 0xE0, 0x08, 0x8D, 0x84, 0x08, 0x10, 0x01, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_86a040(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[62]);
    unsafe { e_86a040(r, a) }
}
thunk!(t_86a040, w_86a040, "ret 4");
const B_86D6E0: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x6B, 0xC0, 0x34, 0x8D, 0x44, 0x08, 0x3C, 0xC2, 0x04, 0x00];
extern "C" fn w_86d6e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[63]);
    unsafe { e_86d6e0(r, a) }
}
thunk!(t_86d6e0, w_86d6e0, "ret 4");
const B_86D730: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x6B, 0xC0, 0x34, 0x8D, 0x44, 0x08, 0x3C, 0xC2, 0x04, 0x00];
extern "C" fn w_86d730(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[64]);
    unsafe { e_86d730(r, a) }
}
thunk!(t_86d730, w_86d730, "ret 4");
const B_86D790: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x6B, 0xC0, 0x34, 0x8D, 0x44, 0x08, 0x3C, 0xC2, 0x04, 0x00];
extern "C" fn w_86d790(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[65]);
    unsafe { e_86d790(r, a) }
}
thunk!(t_86d790, w_86d790, "ret 4");
const B_870720: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x6B, 0xC0, 0x34, 0x8D, 0x44, 0x08, 0x3C, 0xC2, 0x04, 0x00];
extern "C" fn w_870720(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[66]);
    unsafe { e_870720(r, a) }
}
thunk!(t_870720, w_870720, "ret 4");
const B_870770: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x6B, 0xC0, 0x34, 0x8D, 0x44, 0x08, 0x3C, 0xC2, 0x04, 0x00];
extern "C" fn w_870770(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[67]);
    unsafe { e_870770(r, a) }
}
thunk!(t_870770, w_870770, "ret 4");
const B_8707D0: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x6B, 0xC0, 0x34, 0x8D, 0x44, 0x08, 0x3C, 0xC2, 0x04, 0x00];
extern "C" fn w_8707d0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[68]);
    unsafe { e_8707d0(r, a) }
}
thunk!(t_8707d0, w_8707d0, "ret 4");
const B_845DF0: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x80, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_845df0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[69]);
    unsafe { e_845df0(r, a) }
}
thunk!(t_845df0, w_845df0, "ret 4");
const B_845E50: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x24, 0x02, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_845e50(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[70]);
    unsafe { e_845e50(r, a) }
}
thunk!(t_845e50, w_845e50, "ret 4");
const B_845EC0: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x14, 0x03, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_845ec0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[71]);
    unsafe { e_845ec0(r, a) }
}
thunk!(t_845ec0, w_845ec0, "ret 4");
const B_84F330: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x80, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_84f330(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[72]);
    unsafe { e_84f330(r, a) }
}
thunk!(t_84f330, w_84f330, "ret 4");
const B_84F390: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x24, 0x02, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_84f390(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[73]);
    unsafe { e_84f390(r, a) }
}
thunk!(t_84f390, w_84f390, "ret 4");
const B_84F400: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x14, 0x03, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_84f400(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[74]);
    unsafe { e_84f400(r, a) }
}
thunk!(t_84f400, w_84f400, "ret 4");
const B_85A800: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0xD8, 0x01, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_85a800(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[75]);
    unsafe { e_85a800(r, a) }
}
thunk!(t_85a800, w_85a800, "ret 4");
const B_85A860: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x30, 0x08, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_85a860(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[76]);
    unsafe { e_85a860(r, a) }
}
thunk!(t_85a860, w_85a860, "ret 4");
const B_85A8D0: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0xD0, 0x0B, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_85a8d0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[77]);
    unsafe { e_85a8d0(r, a) }
}
thunk!(t_85a8d0, w_85a8d0, "ret 4");
const B_85E840: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x88, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_85e840(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[78]);
    unsafe { e_85e840(r, a) }
}
thunk!(t_85e840, w_85e840, "ret 4");
const B_85E890: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x48, 0x02, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_85e890(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[79]);
    unsafe { e_85e890(r, a) }
}
thunk!(t_85e890, w_85e890, "ret 4");
const B_85E8F0: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x48, 0x03, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_85e8f0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[80]);
    unsafe { e_85e8f0(r, a) }
}
thunk!(t_85e8f0, w_85e8f0, "ret 4");
const B_869F90: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x10, 0x02, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_869f90(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[81]);
    unsafe { e_869f90(r, a) }
}
thunk!(t_869f90, w_869f90, "ret 4");
const B_869FF0: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x10, 0x09, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_869ff0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[82]);
    unsafe { e_869ff0(r, a) }
}
thunk!(t_869ff0, w_869ff0, "ret 4");
const B_86A060: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0x10, 0x0D, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_86a060(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[83]);
    unsafe { e_86a060(r, a) }
}
thunk!(t_86a060, w_86a060, "ret 4");
const B_86D6F0: [u8; 11] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x44, 0x41, 0x70, 0xC2, 0x04, 0x00];
extern "C" fn w_86d6f0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[84]);
    unsafe { e_86d6f0(r, a) }
}
thunk!(t_86d6f0, w_86d6f0, "ret 4");
const B_86D740: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0xDC, 0x01, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_86d740(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[85]);
    unsafe { e_86d740(r, a) }
}
thunk!(t_86d740, w_86d740, "ret 4");
const B_86D7A0: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0xAC, 0x02, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_86d7a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[86]);
    unsafe { e_86d7a0(r, a) }
}
thunk!(t_86d7a0, w_86d7a0, "ret 4");
const B_870730: [u8; 11] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x44, 0x41, 0x70, 0xC2, 0x04, 0x00];
extern "C" fn w_870730(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[87]);
    unsafe { e_870730(r, a) }
}
thunk!(t_870730, w_870730, "ret 4");
const B_870780: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0xDC, 0x01, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_870780(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[88]);
    unsafe { e_870780(r, a) }
}
thunk!(t_870780, w_870780, "ret 4");
const B_8707E0: [u8; 14] = [0x8B, 0x44, 0x24, 0x04, 0x8D, 0x84, 0x41, 0xAC, 0x02, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_8707e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[89]);
    unsafe { e_8707e0(r, a) }
}
thunk!(t_8707e0, w_8707e0, "ret 4");
const B_8124B0: [u8; 8] = [0xB8, 0x02, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_8124b0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[90]);
    unsafe { e_8124b0(r, a) }
}
thunk!(t_8124b0, w_8124b0, "ret 4");
const B_8124C0: [u8; 8] = [0xB8, 0x02, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_8124c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[91]);
    unsafe { e_8124c0(r, a) }
}
thunk!(t_8124c0, w_8124c0, "ret 4");
const B_8124E0: [u8; 8] = [0xB8, 0x02, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_8124e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[92]);
    unsafe { e_8124e0(r, a) }
}
thunk!(t_8124e0, w_8124e0, "ret 4");
const B_8124F0: [u8; 8] = [0xB8, 0x02, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_8124f0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[93]);
    unsafe { e_8124f0(r, a) }
}
thunk!(t_8124f0, w_8124f0, "ret 4");
const B_858690: [u8; 8] = [0xB8, 0x30, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_858690(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[94]);
    unsafe { e_858690(r, a) }
}
thunk!(t_858690, w_858690, "ret 4");
const B_858F40: [u8; 8] = [0xB8, 0xF8, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_858f40(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[95]);
    unsafe { e_858f40(r, a) }
}
thunk!(t_858f40, w_858f40, "ret 4");
const B_859780: [u8; 8] = [0xB8, 0x40, 0x01, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_859780(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[96]);
    unsafe { e_859780(r, a) }
}
thunk!(t_859780, w_859780, "ret 4");
const B_861B90: [u8; 8] = [0xB8, 0x28, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_861b90(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[97]);
    unsafe { e_861b90(r, a) }
}
thunk!(t_861b90, w_861b90, "ret 4");
const B_861E50: [u8; 8] = [0xB8, 0x30, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_861e50(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[98]);
    unsafe { e_861e50(r, a) }
}
thunk!(t_861e50, w_861e50, "ret 4");
const B_861F40: [u8; 8] = [0xB8, 0x70, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_861f40(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[99]);
    unsafe { e_861f40(r, a) }
}
thunk!(t_861f40, w_861f40, "ret 4");
const B_879510: [u8; 8] = [0xB8, 0x28, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_879510(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[100]);
    unsafe { e_879510(r, a) }
}
thunk!(t_879510, w_879510, "ret 4");
const B_812210: [u8; 6] = [0x83, 0xC8, 0xFF, 0xC2, 0x04, 0x00];
extern "C" fn w_812210(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[101]);
    unsafe { e_812210(r, a) }
}
thunk!(t_812210, w_812210, "ret 4");
const B_811A80: [u8; 7] = [0x8B, 0x81, 0x40, 0x10, 0x00, 0x00, 0xC3];
extern "C" fn w_811a80(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[102]);
    unsafe { e_811a80(r, a) }
}
thunk!(t_811a80, w_811a80, "ret");
const B_845500: [u8; 33] = [0xA0, 0x49, 0x8B, 0x52, 0x02, 0x84, 0xC0, 0x74, 0x05, 0xE9, 0x12, 0x18, 0x00, 0x00, 0x83, 0x3D, 0x38, 0xC4, 0xE8, 0x00, 0x08, 0x75, 0x05, 0xE9, 0x64, 0x0C, 0x00, 0x00, 0xE9, 0x2F, 0x12, 0x00, 0x00];
extern "C" fn w_845500(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[103]);
    unsafe { e_845500(r, a) }
}
thunk!(t_845500, w_845500, "ret");
const B_84DF70: [u8; 33] = [0xA0, 0x49, 0x8B, 0x52, 0x02, 0x84, 0xC0, 0x74, 0x05, 0xE9, 0xE2, 0x22, 0x00, 0x00, 0x83, 0x3D, 0x38, 0xC4, 0xE8, 0x00, 0x08, 0x75, 0x05, 0xE9, 0x34, 0x17, 0x00, 0x00, 0xE9, 0xFF, 0x1C, 0x00, 0x00];
extern "C" fn w_84df70(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[104]);
    unsafe { e_84df70(r, a) }
}
thunk!(t_84df70, w_84df70, "ret");
const B_857A20: [u8; 33] = [0xA0, 0x49, 0x8B, 0x52, 0x02, 0x84, 0xC0, 0x74, 0x05, 0xE9, 0xD2, 0x41, 0x00, 0x00, 0x83, 0x3D, 0x38, 0xC4, 0xE8, 0x00, 0x08, 0x75, 0x05, 0xE9, 0x24, 0x36, 0x00, 0x00, 0xE9, 0xEF, 0x3B, 0x00, 0x00];
extern "C" fn w_857a20(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[105]);
    unsafe { e_857a20(r, a) }
}
thunk!(t_857a20, w_857a20, "ret");
const B_85E240: [u8; 33] = [0xA0, 0x49, 0x8B, 0x52, 0x02, 0x84, 0xC0, 0x74, 0x05, 0xE9, 0xD2, 0x16, 0x00, 0x00, 0x83, 0x3D, 0x38, 0xC4, 0xE8, 0x00, 0x08, 0x75, 0x05, 0xE9, 0x24, 0x0B, 0x00, 0x00, 0xE9, 0xEF, 0x10, 0x00, 0x00];
extern "C" fn w_85e240(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[106]);
    unsafe { e_85e240(r, a) }
}
thunk!(t_85e240, w_85e240, "ret");
const B_869A40: [u8; 33] = [0xA0, 0x49, 0x8B, 0x52, 0x02, 0x84, 0xC0, 0x74, 0x05, 0xE9, 0xE2, 0x14, 0x00, 0x00, 0x83, 0x3D, 0x38, 0xC4, 0xE8, 0x00, 0x08, 0x75, 0x05, 0xE9, 0xD4, 0x08, 0x00, 0x00, 0xE9, 0xCF, 0x0E, 0x00, 0x00];
extern "C" fn w_869a40(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[107]);
    unsafe { e_869a40(r, a) }
}
thunk!(t_869a40, w_869a40, "ret");
const B_86D4C0: [u8; 33] = [0xA0, 0x49, 0x8B, 0x52, 0x02, 0x84, 0xC0, 0x74, 0x05, 0xE9, 0xE2, 0x10, 0x00, 0x00, 0x83, 0x3D, 0x38, 0xC4, 0xE8, 0x00, 0x08, 0x75, 0x05, 0xE9, 0x84, 0x05, 0x00, 0x00, 0xE9, 0x4F, 0x0B, 0x00, 0x00];
extern "C" fn w_86d4c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[108]);
    unsafe { e_86d4c0(r, a) }
}
thunk!(t_86d4c0, w_86d4c0, "ret");
const B_870510: [u8; 33] = [0xA0, 0x49, 0x8B, 0x52, 0x02, 0x84, 0xC0, 0x74, 0x05, 0xE9, 0xD2, 0x10, 0x00, 0x00, 0x83, 0x3D, 0x38, 0xC4, 0xE8, 0x00, 0x08, 0x75, 0x05, 0xE9, 0x74, 0x05, 0x00, 0x00, 0xE9, 0x3F, 0x0B, 0x00, 0x00];
extern "C" fn w_870510(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[109]);
    unsafe { e_870510(r, a) }
}
thunk!(t_870510, w_870510, "ret");
const B_878770: [u8; 33] = [0xA0, 0x49, 0x8B, 0x52, 0x02, 0x84, 0xC0, 0x74, 0x05, 0xE9, 0x72, 0x38, 0x00, 0x00, 0x83, 0x3D, 0x38, 0xC4, 0xE8, 0x00, 0x08, 0x75, 0x05, 0xE9, 0xC4, 0x2C, 0x00, 0x00, 0xE9, 0x8F, 0x32, 0x00, 0x00];
extern "C" fn w_878770(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[110]);
    unsafe { e_878770(r, a) }
}
thunk!(t_878770, w_878770, "ret");
const B_872690: [u8; 5] = [0xE9, 0x3B, 0x03, 0x00, 0x00];
extern "C" fn w_872690(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[111]);
    unsafe { e_872690(r, a) }
}
thunk!(t_872690, w_872690, "ret");
const B_8116D0: [u8; 157] = [0x56, 0x8B, 0xF1, 0x68, 0xE0, 0x01, 0x00, 0x00, 0x8D, 0x86, 0xB8, 0x0C, 0x00, 0x00, 0x6A, 0x00, 0x50, 0xE8, 0xDA, 0xF4, 0x48, 0x00, 0x33, 0xC0, 0x89, 0x86, 0x98, 0x0E, 0x00, 0x00, 0x89, 0x86, 0x9C, 0x0E, 0x00, 0x00, 0x89, 0x86, 0xA0, 0x0E, 0x00, 0x00, 0x8B, 0x46, 0x10, 0x83, 0xC4, 0x0C, 0x80, 0x78, 0x47, 0x00, 0x74, 0x09, 0x80, 0x3D, 0x8F, 0x7E, 0x52, 0x02, 0x00, 0x74, 0x50, 0x80, 0x78, 0x46, 0x00, 0x74, 0x4A, 0x8A, 0x0D, 0x48, 0x8B, 0x52, 0x02, 0x80, 0xF9, 0x01, 0x75, 0x0A, 0x8A, 0x15, 0x49, 0x8B, 0x52, 0x02, 0x3A, 0xD1, 0x74, 0x35, 0xBA, 0x02, 0x00, 0x00, 0x00, 0xE8, 0x7C, 0xBA, 0x0B, 0x00, 0x8B, 0xC8, 0x85, 0xC9, 0x75, 0x04, 0x8B, 0xC2, 0x5E, 0xC3, 0x8D, 0x86, 0x85, 0x0F, 0x00, 0x00, 0x51, 0xE8, 0x76, 0xCF, 0x0B, 0x00, 0x84, 0xC0, 0x75, 0x11, 0xC7, 0x86, 0x3C, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xB8, 0x02, 0x00, 0x00, 0x00, 0x5E, 0xC3, 0xC7, 0x86, 0x3C, 0x10, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x33, 0xC0, 0x5E, 0xC3];
extern "C" fn w_8116d0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[112]);
    unsafe { e_8116d0(r, a) }
}
thunk!(t_8116d0, w_8116d0, "ret");
const B_811770: [u8; 166] = [0x56, 0x57, 0x8B, 0xF9, 0x8B, 0x0D, 0x3C, 0x93, 0x52, 0x02, 0x85, 0xC9, 0x8B, 0xF1, 0x74, 0x3A, 0x83, 0x7E, 0x0C, 0x04, 0x74, 0x0D, 0x8B, 0x76, 0x04, 0x3B, 0xF1, 0x74, 0x2D, 0x85, 0xF6, 0x75, 0xEF, 0xEB, 0x27, 0x3B, 0x7E, 0x18, 0x75, 0x22, 0x83, 0x7E, 0x14, 0x01, 0x75, 0x0E, 0x8B, 0x46, 0x24, 0xE8, 0xDA, 0x0A, 0x0D, 0x00, 0x8B, 0x0D, 0x3C, 0x93, 0x52, 0x02, 0xC7, 0x46, 0x18, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x46, 0x14, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x47, 0x0C, 0x80, 0x78, 0x46, 0x00, 0x74, 0x4E, 0x80, 0x78, 0x47, 0x00, 0x74, 0x09, 0x80, 0x3D, 0x8F, 0x7E, 0x52, 0x02, 0x00, 0x74, 0x3F, 0x85, 0xC9, 0x8B, 0xC1, 0xBE, 0x02, 0x00, 0x00, 0x00, 0x74, 0x13, 0x8D, 0x49, 0x00, 0x39, 0x70, 0x0C, 0x74, 0x10, 0x8B, 0x40, 0x04, 0x3B, 0xC1, 0x74, 0x04, 0x85, 0xC0, 0x75, 0xF0, 0x5F, 0x8B, 0xC6, 0x5E, 0xC3, 0x50, 0xE8, 0x55, 0xCF, 0x0B, 0x00, 0x84, 0xC0, 0x74, 0xF1, 0xC7, 0x87, 0x3C, 0x10, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x5F, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0xC3, 0x5F, 0x33, 0xC0, 0x5E, 0xC3];
extern "C" fn w_811770(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[113]);
    unsafe { e_811770(r, a) }
}
thunk!(t_811770, w_811770, "ret");
const B_811820: [u8; 127] = [0xA1, 0x3C, 0x93, 0x52, 0x02, 0x85, 0xC0, 0x56, 0x57, 0x8B, 0xF9, 0x8B, 0xF0, 0x74, 0x62, 0xB9, 0x04, 0x00, 0x00, 0x00, 0x39, 0x4E, 0x0C, 0x74, 0x19, 0x8B, 0x76, 0x04, 0x3B, 0xF0, 0x74, 0x51, 0x85, 0xF6, 0x75, 0xF0, 0x8B, 0x07, 0x8B, 0x50, 0x50, 0x8B, 0xCF, 0xFF, 0xD2, 0x5F, 0x33, 0xC0, 0x5E, 0xC3, 0x3B, 0x7E, 0x18, 0x75, 0x3A, 0x8B, 0x47, 0x0C, 0x80, 0x78, 0x45, 0x00, 0x75, 0x31, 0x8A, 0x0D, 0x48, 0x8B, 0x52, 0x02, 0x80, 0xF9, 0x01, 0x75, 0x0A, 0x8A, 0x15, 0x49, 0x8B, 0x52, 0x02, 0x3A, 0xD1, 0x74, 0x1C, 0x83, 0x7E, 0x14, 0x01, 0x75, 0x08, 0x8B, 0x46, 0x24, 0xE8, 0xFD, 0x09, 0x0D, 0x00, 0xC7, 0x46, 0x18, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x46, 0x14, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x07, 0x8B, 0x50, 0x50, 0x8B, 0xCF, 0xFF, 0xD2, 0x5F, 0x33, 0xC0, 0x5E, 0xC3];
extern "C" fn w_811820(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[114]);
    unsafe { e_811820(r, a) }
}
thunk!(t_811820, w_811820, "ret");
const B_8118A0: [u8; 10] = [0x8B, 0x01, 0x8B, 0x50, 0x50, 0xFF, 0xD2, 0x33, 0xC0, 0xC3];
extern "C" fn w_8118a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[115]);
    unsafe { e_8118a0(r, a) }
}
thunk!(t_8118a0, w_8118a0, "ret");
const B_8118B0: [u8; 117] = [0xA1, 0x3C, 0x93, 0x52, 0x02, 0x85, 0xC0, 0x56, 0x57, 0x8B, 0xF9, 0x8B, 0xF0, 0x74, 0x38, 0xB9, 0x04, 0x00, 0x00, 0x00, 0x39, 0x4E, 0x0C, 0x74, 0x0D, 0x8B, 0x76, 0x04, 0x3B, 0xF0, 0x74, 0x27, 0x85, 0xF6, 0x75, 0xF0, 0xEB, 0x21, 0x3B, 0x7E, 0x18, 0x75, 0x1C, 0x83, 0x7E, 0x14, 0x01, 0x75, 0x08, 0x8B, 0x46, 0x24, 0xE8, 0x97, 0x09, 0x0D, 0x00, 0xC7, 0x46, 0x18, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x46, 0x14, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x47, 0x0C, 0x80, 0x78, 0x47, 0x00, 0x75, 0x20, 0x80, 0x78, 0x46, 0x00, 0x74, 0x1A, 0xBA, 0x02, 0x00, 0x00, 0x00, 0xE8, 0xA0, 0xB8, 0x0B, 0x00, 0x85, 0xC0, 0x75, 0x05, 0x5F, 0x8B, 0xC2, 0x5E, 0xC3, 0x8B, 0xF8, 0xE8, 0x40, 0xCD, 0x0B, 0x00, 0x5F, 0x33, 0xC0, 0x5E, 0xC3];
extern "C" fn w_8118b0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[116]);
    unsafe { e_8118b0(r, a) }
}
thunk!(t_8118b0, w_8118b0, "ret");
const B_811CE0: [u8; 16] = [0x8B, 0x81, 0x04, 0x04, 0x00, 0x00, 0x8A, 0x50, 0x2E, 0x88, 0x91, 0xFC, 0x0E, 0x00, 0x00, 0xC3];
extern "C" fn w_811ce0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[117]);
    unsafe { e_811ce0(r, a) }
}
thunk!(t_811ce0, w_811ce0, "ret");
const B_811E60: [u8; 84] = [0x80, 0x3D, 0x8F, 0x7E, 0x52, 0x02, 0x00, 0x56, 0x8B, 0xF1, 0x75, 0x12, 0x8B, 0x46, 0x0C, 0x80, 0x78, 0x47, 0x00, 0x75, 0x39, 0x83, 0x3D, 0x34, 0x93, 0x52, 0x02, 0x04, 0x75, 0x30, 0x57, 0x8B, 0x7C, 0x24, 0x0C, 0x57, 0xE8, 0xD7, 0xBC, 0x0B, 0x00, 0x8B, 0x4E, 0x0C, 0x8B, 0x56, 0x30, 0x83, 0xC4, 0x04, 0x3B, 0x51, 0x38, 0x75, 0x09, 0x8B, 0x06, 0x8B, 0x50, 0x50, 0x8B, 0xCE, 0xFF, 0xD2, 0x8B, 0x8E, 0x00, 0x04, 0x00, 0x00, 0x8B, 0xC7, 0xE8, 0x43, 0xFE, 0xFF, 0xFF, 0x5F, 0x33, 0xC0, 0x5E, 0xC2, 0x04, 0x00];
extern "C" fn w_811e60(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[118]);
    unsafe { e_811e60(r, a) }
}
thunk!(t_811e60, w_811e60, "ret 4");
const B_858620: [u8; 104] = [0x8B, 0x54, 0x24, 0x04, 0x85, 0xD2, 0x75, 0x05, 0x32, 0xC0, 0xC2, 0x08, 0x00, 0x56, 0x8B, 0x74, 0x24, 0x0C, 0x85, 0xF6, 0x74, 0x4C, 0x0F, 0xB6, 0x02, 0x0F, 0xB6, 0x0E, 0x2B, 0xC1, 0x74, 0x0E, 0x85, 0xC0, 0xB9, 0x01, 0x00, 0x00, 0x00, 0x7F, 0x07, 0x83, 0xC9, 0xFF, 0xEB, 0x02, 0x33, 0xC9, 0x85, 0xC9, 0x75, 0x2E, 0x8B, 0x42, 0x04, 0x3B, 0x46, 0x04, 0x75, 0x26, 0x8B, 0x4A, 0x08, 0x3B, 0x4E, 0x08, 0x75, 0x1E, 0x8B, 0x42, 0x0C, 0x53, 0xE8, 0x03, 0xB5, 0x31, 0x00, 0x8A, 0xD8, 0x8B, 0x46, 0x0C, 0xE8, 0xF9, 0xB4, 0x31, 0x00, 0x3A, 0xD8, 0x5B, 0x75, 0x06, 0x32, 0xC0, 0x5E, 0xC2, 0x08, 0x00, 0xB0, 0x01, 0x5E, 0xC2, 0x08, 0x00];
extern "C" fn w_858620(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[119]);
    unsafe { e_858620(r, a) }
}
thunk!(t_858620, w_858620, "ret 8");
const B_858980: [u8; 125] = [0x8B, 0x4C, 0x24, 0x04, 0x85, 0xC9, 0x75, 0x05, 0x32, 0xC0, 0xC2, 0x08, 0x00, 0x8B, 0x44, 0x24, 0x08, 0x85, 0xC0, 0x75, 0x05, 0xB0, 0x01, 0xC2, 0x08, 0x00, 0x8A, 0x51, 0x04, 0x3A, 0x50, 0x04, 0x53, 0x75, 0x25, 0x8A, 0x51, 0x05, 0x3A, 0x50, 0x05, 0x75, 0x1D, 0x0F, 0xB7, 0x51, 0x06, 0x66, 0x3B, 0x50, 0x06, 0x75, 0x13, 0x66, 0x81, 0xFA, 0xFF, 0xFF, 0x74, 0x08, 0x8A, 0x51, 0x08, 0x3A, 0x50, 0x08, 0x75, 0x04, 0x32, 0xDB, 0xEB, 0x02, 0xB3, 0x01, 0x8A, 0x51, 0x09, 0x3A, 0x50, 0x09, 0x75, 0x0C, 0x8A, 0x51, 0x0A, 0x3A, 0x50, 0x0A, 0x75, 0x04, 0x32, 0xD2, 0xEB, 0x02, 0xB2, 0x01, 0x8B, 0x09, 0x3B, 0x08, 0x75, 0x0E, 0x84, 0xDB, 0x75, 0x0A, 0x84, 0xD2, 0x75, 0x06, 0x33, 0xC0, 0x5B, 0xC2, 0x08, 0x00, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5B, 0xC2, 0x08, 0x00];
extern "C" fn w_858980(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[120]);
    unsafe { e_858980(r, a) }
}
thunk!(t_858980, w_858980, "ret 8");
const B_858A00: [u8; 25] = [0x8B, 0x4C, 0x24, 0x04, 0x66, 0x81, 0x79, 0x06, 0xFF, 0xFF, 0xB8, 0x41, 0x00, 0x00, 0x00, 0x74, 0x05, 0xB8, 0x59, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_858a00(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[121]);
    unsafe { e_858a00(r, a) }
}
thunk!(t_858a00, w_858a00, "ret 4");
const B_8611A0: [u8; 25] = [0x8B, 0x4C, 0x24, 0x04, 0x66, 0x81, 0x79, 0x1C, 0xFF, 0xFF, 0xB8, 0xEA, 0x00, 0x00, 0x00, 0x74, 0x05, 0xB8, 0xF2, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_8611a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[122]);
    unsafe { e_8611a0(r, a) }
}
thunk!(t_8611a0, w_8611a0, "ret 4");
const B_8795C0: [u8; 38] = [0x8B, 0x4C, 0x24, 0x04, 0x85, 0xC9, 0x75, 0x05, 0x32, 0xC0, 0xC2, 0x08, 0x00, 0x8B, 0x44, 0x24, 0x08, 0x85, 0xC0, 0x75, 0x05, 0xB0, 0x01, 0xC2, 0x08, 0x00, 0x8B, 0x49, 0x60, 0x3B, 0x48, 0x60, 0x0F, 0x95, 0xC0, 0xC2, 0x08, 0x00];
extern "C" fn w_8795c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[123]);
    unsafe { e_8795c0(r, a) }
}
thunk!(t_8795c0, w_8795c0, "ret 8");
const B_8795F0: [u8; 32] = [0x8B, 0x4C, 0x24, 0x04, 0x85, 0xC9, 0x75, 0x05, 0x33, 0xC0, 0xC2, 0x04, 0x00, 0x83, 0x79, 0x60, 0x00, 0xB8, 0x20, 0x00, 0x00, 0x00, 0x75, 0x05, 0xB8, 0x48, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00];
extern "C" fn w_8795f0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[124]);
    unsafe { e_8795f0(r, a) }
}
thunk!(t_8795f0, w_8795f0, "ret 4");
const B_8794C0: [u8; 72] = [0x8B, 0x44, 0x24, 0x04, 0x85, 0xC0, 0x75, 0x05, 0x32, 0xC0, 0xC2, 0x08, 0x00, 0x56, 0x8B, 0x74, 0x24, 0x0C, 0x85, 0xF6, 0x75, 0x06, 0x32, 0xC0, 0x5E, 0xC2, 0x08, 0x00, 0x8B, 0x08, 0x3B, 0x0E, 0x75, 0x20, 0x8B, 0x50, 0x04, 0x3B, 0x56, 0x04, 0x75, 0x18, 0x8B, 0x40, 0x08, 0x53, 0xE8, 0x7D, 0xA6, 0x2F, 0x00, 0x8A, 0xD8, 0x8B, 0x46, 0x08, 0xE8, 0x73, 0xA6, 0x2F, 0x00, 0x3A, 0xD8, 0x5B, 0x74, 0xD4, 0xB0, 0x01, 0x5E, 0xC2, 0x08, 0x00];
extern "C" fn w_8794c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[125]);
    unsafe { e_8794c0(r, a) }
}
thunk!(t_8794c0, w_8794c0, "ret 8");
const B_879850: [u8; 79] = [0x8B, 0x44, 0x24, 0x04, 0x85, 0xC0, 0x75, 0x05, 0x32, 0xC0, 0xC2, 0x08, 0x00, 0x57, 0x8B, 0x7C, 0x24, 0x0C, 0x85, 0xFF, 0x74, 0x08, 0x8A, 0x50, 0x5C, 0x3A, 0x57, 0x5C, 0x74, 0x06, 0xB0, 0x01, 0x5F, 0xC2, 0x08, 0x00, 0x56, 0x0F, 0xB6, 0xF2, 0x33, 0xC9, 0x85, 0xF6, 0x76, 0x13, 0x2B, 0xF8, 0x8A, 0x10, 0x3A, 0x14, 0x07, 0x75, 0x11, 0x83, 0xC1, 0x01, 0x83, 0xC0, 0x01, 0x3B, 0xCE, 0x72, 0xEF, 0x5E, 0x32, 0xC0, 0x5F, 0xC2, 0x08, 0x00, 0x5E, 0xB0, 0x01, 0x5F, 0xC2, 0x08, 0x00];
extern "C" fn w_879850(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[126]);
    unsafe { e_879850(r, a) }
}
thunk!(t_879850, w_879850, "ret 8");
const B_85E640: [u8; 48] = [0x8B, 0x44, 0x24, 0x04, 0x85, 0xC0, 0x74, 0x23, 0x8B, 0x4C, 0x24, 0x08, 0x85, 0xC9, 0x75, 0x0B, 0x80, 0x78, 0x28, 0x01, 0x75, 0x15, 0xB0, 0x01, 0xC2, 0x08, 0x00, 0x8A, 0x50, 0x28, 0x3A, 0x51, 0x28, 0x75, 0xF3, 0x8B, 0x40, 0x2C, 0x3B, 0x41, 0x2C, 0x75, 0xEB, 0x32, 0xC0, 0xC2, 0x08, 0x00];
extern "C" fn w_85e640(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[127]);
    unsafe { e_85e640(r, a) }
}
thunk!(t_85e640, w_85e640, "ret 8");
const B_859210: [u8; 38] = [0x8B, 0x44, 0x24, 0x04, 0x66, 0x81, 0x38, 0xFF, 0xFF, 0x74, 0x08, 0xB8, 0x12, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00, 0x8B, 0x51, 0x04, 0x8B, 0x42, 0x0C, 0x83, 0xC1, 0x04, 0x6A, 0x00, 0xFF, 0xD0, 0x83, 0xC0, 0x02, 0xC2, 0x04, 0x00];
extern "C" fn w_859210(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[128]);
    unsafe { e_859210(r, a) }
}
thunk!(t_859210, w_859210, "ret 4");
const B_8372E0: [u8; 101] = [0x80, 0x61, 0x05, 0xC0, 0xD9, 0xEE, 0x83, 0xC8, 0xFF, 0xD9, 0x51, 0x08, 0x33, 0xD2, 0xD9, 0x59, 0x10, 0x88, 0x51, 0x04, 0x66, 0x89, 0x41, 0x06, 0x89, 0x51, 0x14, 0x88, 0x51, 0x18, 0x89, 0x51, 0x1C, 0x88, 0x51, 0x20, 0x66, 0xC7, 0x41, 0x22, 0xFF, 0xFF, 0x88, 0x41, 0x24, 0x88, 0x41, 0x25, 0x88, 0x51, 0x26, 0xC6, 0x41, 0x27, 0x01, 0x88, 0x51, 0x28, 0x88, 0x51, 0x29, 0x88, 0x41, 0x2A, 0x66, 0x89, 0x41, 0x2C, 0x66, 0x89, 0x41, 0x2E, 0x66, 0x89, 0x41, 0x30, 0x66, 0x89, 0x41, 0x32, 0x89, 0x41, 0x34, 0x66, 0x89, 0x41, 0x38, 0x66, 0x89, 0x41, 0x3A, 0x89, 0x41, 0x3C, 0x89, 0x41, 0x40, 0x88, 0x41, 0x44, 0xC3];
extern "C" fn w_8372e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[129]);
    unsafe { e_8372e0(r, a) }
}
thunk!(t_8372e0, w_8372e0, "ret");
const B_837350: [u8; 83] = [0xE8, 0x8B, 0xFF, 0xFF, 0xFF, 0xD9, 0xE8, 0xD9, 0x51, 0x4C, 0xD9, 0xEE, 0xD9, 0x51, 0x50, 0xD9, 0x51, 0x54, 0xD9, 0x51, 0x58, 0xD9, 0x51, 0x60, 0xD9, 0x51, 0x64, 0xD9, 0x51, 0x68, 0xD9, 0xC9, 0xD9, 0x51, 0x5C, 0xD9, 0x59, 0x6C, 0xD9, 0x51, 0x70, 0xD9, 0x51, 0x74, 0xD9, 0x51, 0x78, 0x8A, 0x41, 0x48, 0xD9, 0x51, 0x7C, 0x24, 0xE8, 0xD9, 0x91, 0x80, 0x00, 0x00, 0x00, 0x0C, 0x08, 0xD9, 0x99, 0x84, 0x00, 0x00, 0x00, 0x88, 0x41, 0x48, 0xC7, 0x81, 0x88, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC3];
extern "C" fn w_837350(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[130]);
    unsafe { e_837350(r, a) }
}
thunk!(t_837350, w_837350, "ret");
const B_840990: [u8; 57] = [0x8B, 0x44, 0x24, 0x04, 0x85, 0xC0, 0x57, 0x74, 0x08, 0x8D, 0xB8, 0x4C, 0xFF, 0xFF, 0xFF, 0xEB, 0x02, 0x33, 0xFF, 0xB9, 0x50, 0x95, 0xE2, 0x00, 0xE8, 0xB3, 0xD1, 0xCC, 0xFF, 0x85, 0xFF, 0x74, 0x12, 0x83, 0xF8, 0xFF, 0x74, 0x0D, 0x56, 0x6A, 0x03, 0x8B, 0xF0, 0x8B, 0xCF, 0xE8, 0x4E, 0xAF, 0x22, 0x00, 0x5E, 0xB0, 0x01, 0x5F, 0xC2, 0x04, 0x00];
extern "C" fn w_840990(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[131]);
    unsafe { e_840990(r, a) }
}
thunk!(t_840990, w_840990, "ret 4");
const B_859340: [u8; 56] = [0x8B, 0x44, 0x24, 0x04, 0x85, 0xC0, 0x75, 0x05, 0x32, 0xC0, 0xC2, 0x08, 0x00, 0x80, 0x78, 0x04, 0x00, 0x75, 0xF5, 0x8B, 0x54, 0x24, 0x08, 0x85, 0xD2, 0x75, 0x05, 0xB0, 0x01, 0xC2, 0x08, 0x00, 0x56, 0x8B, 0x71, 0x04, 0x83, 0xC2, 0x14, 0x83, 0xC1, 0x04, 0x83, 0xC0, 0x14, 0x52, 0x50, 0x8B, 0x46, 0x08, 0xFF, 0xD0, 0x5E, 0xC2, 0x08, 0x00];
extern "C" fn w_859340(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[132]);
    unsafe { e_859340(r, a) }
}
thunk!(t_859340, w_859340, "ret 8");
const B_8595C0: [u8; 18] = [0x83, 0xC1, 0x04, 0x8B, 0x01, 0xC7, 0x44, 0x24, 0x04, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x50, 0x0C, 0xFF, 0xE2];
extern "C" fn w_8595c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[133]);
    unsafe { e_8595c0(r, a) }
}
thunk!(t_8595c0, w_8595c0, "ret 4");
const B_859B60: [u8; 18] = [0x83, 0xC1, 0x04, 0x8B, 0x01, 0xC7, 0x44, 0x24, 0x04, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x50, 0x0C, 0xFF, 0xE2];
extern "C" fn w_859b60(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[134]);
    unsafe { e_859b60(r, a) }
}
thunk!(t_859b60, w_859b60, "ret 4");
const B_859C90: [u8; 108] = [0x8B, 0x4C, 0x24, 0x04, 0x83, 0xEC, 0x0C, 0x85, 0xC9, 0x75, 0x08, 0x32, 0xC0, 0x83, 0xC4, 0x0C, 0xC2, 0x08, 0x00, 0x8B, 0x44, 0x24, 0x14, 0x85, 0xC0, 0x75, 0x06, 0x66, 0x83, 0xCA, 0xFF, 0xEB, 0x17, 0x8B, 0x10, 0x89, 0x14, 0x24, 0x8B, 0x50, 0x04, 0x8B, 0x40, 0x08, 0x89, 0x54, 0x24, 0x04, 0x66, 0x8B, 0x14, 0x24, 0x89, 0x44, 0x24, 0x08, 0x0F, 0xB7, 0x09, 0x0F, 0xBF, 0xC1, 0x83, 0xF8, 0xFF, 0x74, 0x11, 0x8D, 0x04, 0x40, 0x8B, 0x04, 0x85, 0x48, 0x0E, 0xE9, 0x00, 0xC1, 0xE8, 0x19, 0x24, 0x01, 0x75, 0x10, 0x66, 0x3B, 0xCA, 0x74, 0x0B, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x83, 0xC4, 0x0C, 0xC2, 0x08, 0x00, 0x33, 0xC0, 0x83, 0xC4, 0x0C, 0xC2, 0x08, 0x00];
extern "C" fn w_859c90(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[135]);
    unsafe { e_859c90(r, a) }
}
thunk!(t_859c90, w_859c90, "ret 8");
const B_861DD0: [u8; 125] = [0x8B, 0x54, 0x24, 0x04, 0x85, 0xD2, 0x75, 0x05, 0x32, 0xC0, 0xC2, 0x08, 0x00, 0x8B, 0x4C, 0x24, 0x08, 0x85, 0xC9, 0x75, 0x05, 0xB0, 0x01, 0xC2, 0x08, 0x00, 0xD9, 0x82, 0xD4, 0x00, 0x00, 0x00, 0xD9, 0x81, 0xD4, 0x00, 0x00, 0x00, 0xDA, 0xE9, 0xDF, 0xE0, 0xF6, 0xC4, 0x44, 0x7A, 0x46, 0xD9, 0x82, 0xD8, 0x00, 0x00, 0x00, 0xD9, 0x81, 0xD8, 0x00, 0x00, 0x00, 0xDA, 0xE9, 0xDF, 0xE0, 0xF6, 0xC4, 0x44, 0x7A, 0x31, 0xD9, 0x05, 0x88, 0x1C, 0xDD, 0x00, 0x83, 0xEC, 0x0C, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x81, 0xDC, 0x00, 0x00, 0x00, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x82, 0xDC, 0x00, 0x00, 0x00, 0xD9, 0x1C, 0x24, 0xE8, 0xC7, 0xEF, 0x38, 0x00, 0x83, 0xC4, 0x0C, 0x84, 0xC0, 0x74, 0x05, 0x33, 0xC0, 0xC2, 0x08, 0x00, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC2, 0x08, 0x00];
extern "C" fn w_861dd0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[136]);
    unsafe { e_861dd0(r, a) }
}
thunk!(t_861dd0, w_861dd0, "ret 8");
const B_861EF0: [u8; 76] = [0x8B, 0x54, 0x24, 0x04, 0x85, 0xD2, 0x75, 0x05, 0x32, 0xC0, 0xC2, 0x08, 0x00, 0x8B, 0x44, 0x24, 0x08, 0x85, 0xC0, 0x75, 0x0C, 0x66, 0x81, 0x7A, 0x40, 0xFF, 0xFF, 0x0F, 0x95, 0xC0, 0xC2, 0x08, 0x00, 0x66, 0x8B, 0x4A, 0x40, 0x66, 0x3B, 0x48, 0x40, 0x75, 0x1C, 0xD9, 0x05, 0xFC, 0x09, 0xDD, 0x00, 0x51, 0x8D, 0x48, 0x44, 0xD9, 0x1C, 0x24, 0x83, 0xC2, 0x44, 0xE8, 0xA0, 0xF0, 0x37, 0x00, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x75, 0xC1, 0xB0, 0x01, 0xC2, 0x08, 0x00];
extern "C" fn w_861ef0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[137]);
    unsafe { e_861ef0(r, a) }
}
thunk!(t_861ef0, w_861ef0, "ret 8");
const B_78CF20: [u8; 172] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xC0, 0x8B, 0x45, 0x0C, 0x83, 0xEC, 0x34, 0x53, 0x56, 0x8B, 0xF1, 0x8B, 0x4D, 0x08, 0x57, 0x8B, 0x38, 0x8A, 0x1C, 0x0F, 0x8D, 0x57, 0x01, 0x89, 0x10, 0x0F, 0xBE, 0x14, 0x0A, 0x89, 0x56, 0x3C, 0x83, 0x00, 0x01, 0x8B, 0x10, 0x66, 0x8B, 0x14, 0x0A, 0x66, 0x89, 0x56, 0x28, 0x83, 0x00, 0x02, 0x8B, 0x10, 0x80, 0x3C, 0x0A, 0x00, 0x0F, 0x95, 0xC2, 0x88, 0x56, 0x45, 0x83, 0x00, 0x01, 0x8B, 0x10, 0x80, 0x3C, 0x0A, 0x00, 0x0F, 0x95, 0xC2, 0x88, 0x56, 0x44, 0x83, 0x00, 0x01, 0x80, 0x7E, 0x44, 0x00, 0x8B, 0x10, 0x74, 0x18, 0x8B, 0x14, 0x0A, 0x89, 0x56, 0x34, 0x83, 0x00, 0x04, 0x8B, 0x10, 0x8B, 0x0C, 0x0A, 0x89, 0x4E, 0x38, 0x83, 0x00, 0x04, 0xC6, 0x46, 0x44, 0x00, 0xD9, 0xE8, 0x83, 0xEC, 0x20, 0xDD, 0x5C, 0x24, 0x18, 0x0F, 0xB6, 0xD3, 0xD9, 0x46, 0x34, 0xB9, 0x08, 0x00, 0x00, 0x00, 0xDD, 0x5C, 0x24, 0x10, 0xD9, 0x46, 0x38, 0xDD, 0x5C, 0x24, 0x08, 0xD9, 0x46, 0x34, 0xDD, 0x1C, 0x24, 0xE8, 0x83, 0x22, 0x07, 0x00, 0xD9, 0x5E, 0x20, 0x83, 0xC4, 0x20, 0x5F, 0x5E, 0x5B, 0x8B, 0xE5, 0x5D, 0xC2, 0x08, 0x00];
extern "C" fn w_78cf20(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[138]);
    unsafe { e_78cf20(r, a) }
}
thunk!(t_78cf20, w_78cf20, "ret 8");
const B_858760: [u8; 39] = [0x8B, 0x4C, 0x24, 0x04, 0x85, 0xC9, 0x74, 0x1A, 0x8B, 0x44, 0x24, 0x08, 0x85, 0xC0, 0x75, 0x05, 0xB0, 0x01, 0xC2, 0x08, 0x00, 0xD9, 0x01, 0xD9, 0x00, 0xDA, 0xE9, 0xDF, 0xE0, 0xF6, 0xC4, 0x44, 0x7A, 0xEE, 0x32, 0xC0, 0xC2, 0x08, 0x00];
extern "C" fn w_858760(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[139]);
    unsafe { e_858760(r, a) }
}
thunk!(t_858760, w_858760, "ret 8");
const B_858790: [u8; 57] = [0x56, 0x8B, 0x74, 0x24, 0x08, 0x85, 0xF6, 0x75, 0x06, 0x33, 0xC0, 0x5E, 0xC2, 0x04, 0x00, 0xD9, 0xEE, 0xBA, 0x20, 0x00, 0x00, 0x00, 0xD8, 0x1E, 0xDF, 0xE0, 0xF6, 0xC4, 0x44, 0x7A, 0x14, 0x8B, 0x41, 0x04, 0x8B, 0x50, 0x0C, 0x83, 0xC1, 0x04, 0x83, 0xC6, 0x04, 0x56, 0xFF, 0xD2, 0x8B, 0xD0, 0x83, 0xC2, 0x20, 0x8B, 0xC2, 0x5E, 0xC2, 0x04, 0x00];
extern "C" fn w_858790(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[140]);
    unsafe { e_858790(r, a) }
}
thunk!(t_858790, w_858790, "ret 4");
const B_861460: [u8; 133] = [0x56, 0x8B, 0x74, 0x24, 0x08, 0x85, 0xF6, 0x75, 0x06, 0x32, 0xC0, 0x5E, 0xC2, 0x08, 0x00, 0x8B, 0x54, 0x24, 0x0C, 0x85, 0xD2, 0x75, 0x06, 0xB0, 0x01, 0x5E, 0xC2, 0x08, 0x00, 0x8A, 0x46, 0x04, 0x3A, 0x42, 0x04, 0x53, 0x0F, 0x95, 0xC3, 0x83, 0xBE, 0xF8, 0x00, 0x00, 0x00, 0x00, 0x75, 0x21, 0x84, 0xDB, 0x75, 0x19, 0xD9, 0x41, 0x64, 0x51, 0x8D, 0x4A, 0x34, 0xD9, 0x1C, 0x24, 0x8D, 0x56, 0x34, 0xE8, 0xAA, 0xDE, 0xF9, 0xFF, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x75, 0x2F, 0xB3, 0x01, 0xEB, 0x04, 0x84, 0xDB, 0x74, 0x29, 0x8B, 0x8E, 0xE8, 0x00, 0x00, 0x00, 0xE8, 0x10, 0x69, 0x17, 0x00, 0x85, 0xC0, 0x74, 0x1A, 0x50, 0xE8, 0x66, 0x41, 0x12, 0x00, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x74, 0x0D, 0x8A, 0x46, 0x04, 0x3C, 0x01, 0x74, 0x06, 0x3C, 0x02, 0x74, 0x02, 0x32, 0xDB, 0x8A, 0xC3, 0x5B, 0x5E, 0xC2, 0x08, 0x00];
extern "C" fn w_861460(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[141]);
    unsafe { e_861460(r, a) }
}
thunk!(t_861460, w_861460, "ret 8");
const B_6FDFA0: [u8; 77] = [0x83, 0xEC, 0x18, 0x8B, 0x54, 0x24, 0x1C, 0xD9, 0x02, 0x51, 0xD9, 0x5C, 0x24, 0x04, 0x8B, 0xC1, 0xD9, 0x42, 0x04, 0x8D, 0x4C, 0x24, 0x04, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x42, 0x08, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x42, 0x10, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x42, 0x14, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x42, 0x18, 0xD9, 0x5C, 0x24, 0x18, 0xD9, 0x42, 0x1C, 0x8D, 0x54, 0x24, 0x10, 0xD9, 0x1C, 0x24, 0x51, 0xE8, 0x29, 0x00, 0x00, 0x00, 0x83, 0xC4, 0x18, 0xC2, 0x04, 0x00];
extern "C" fn w_6fdfa0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[142]);
    unsafe { e_6fdfa0(r, a) }
}
thunk_f!(t_6fdfa0, w_6fdfa0, "ret 4", 0x18);
const B_7FE610: [u8; 117] = [0x8B, 0x44, 0x24, 0x04, 0x83, 0xEC, 0x18, 0x85, 0xC0, 0x75, 0x08, 0x32, 0xC0, 0x83, 0xC4, 0x18, 0xC2, 0x08, 0x00, 0xD9, 0x00, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x40, 0x04, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x40, 0x08, 0x8B, 0x44, 0x24, 0x20, 0x85, 0xC0, 0xD9, 0x5C, 0x24, 0x14, 0x74, 0x15, 0x8B, 0x10, 0x89, 0x14, 0x24, 0x8B, 0x50, 0x04, 0x8B, 0x40, 0x08, 0x89, 0x54, 0x24, 0x04, 0x89, 0x44, 0x24, 0x08, 0xEB, 0x0D, 0xD9, 0xEE, 0xD9, 0x14, 0x24, 0xD9, 0x54, 0x24, 0x04, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x41, 0x04, 0x51, 0x8D, 0x4C, 0x24, 0x04, 0xD9, 0x1C, 0x24, 0x8D, 0x54, 0x24, 0x10, 0xE8, 0xDB, 0x0C, 0x00, 0x00, 0x83, 0xC4, 0x04, 0xF6, 0xD8, 0x1B, 0xC0, 0x83, 0xC0, 0x01, 0x83, 0xC4, 0x18, 0xC2, 0x08, 0x00];
extern "C" fn w_7fe610(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[143]);
    unsafe { e_7fe610(r, a) }
}
thunk_f!(t_7fe610, w_7fe610, "ret 8", 0x18);
const B_7FDFF0: [u8; 166] = [0x51, 0x8B, 0x44, 0x24, 0x08, 0x85, 0xC0, 0x75, 0x06, 0x32, 0xC0, 0x59, 0xC2, 0x08, 0x00, 0xD9, 0x00, 0x56, 0x8B, 0x74, 0x24, 0x10, 0xD9, 0x5C, 0x24, 0x04, 0x85, 0xF6, 0xD9, 0xEE, 0xD9, 0x5C, 0x24, 0x0C, 0x74, 0x06, 0xD9, 0x06, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x04, 0x8A, 0x51, 0x1C, 0x84, 0xD2, 0xD9, 0xC0, 0xD8, 0x64, 0x24, 0x0C, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x0C, 0xD9, 0x54, 0x24, 0x0C, 0x75, 0x08, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x0C, 0xEB, 0x02, 0xDD, 0xD9, 0xD9, 0x44, 0x24, 0x0C, 0xD9, 0x41, 0x0C, 0xD8, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x74, 0x3A, 0xD9, 0x41, 0x10, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7B, 0x30, 0x84, 0xD2, 0x75, 0x0D, 0x85, 0xF6, 0x75, 0x09, 0xDD, 0xD8, 0xB0, 0x01, 0x5E, 0x59, 0xC2, 0x08, 0x00, 0xD9, 0xE1, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x0C, 0xD9, 0x41, 0x08, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x01, 0x74, 0x0B, 0xB0, 0x01, 0x5E, 0x59, 0xC2, 0x08, 0x00, 0xDD, 0xD8, 0xDD, 0xD8, 0x32, 0xC0, 0x5E, 0x59, 0xC2, 0x08, 0x00];
extern "C" fn w_7fdff0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[144]);
    unsafe { e_7fdff0(r, a) }
}
thunk!(t_7fdff0, w_7fdff0, "ret 8");
const B_859150: [u8; 186] = [0x83, 0xEC, 0x14, 0x56, 0x8B, 0x74, 0x24, 0x1C, 0x85, 0xF6, 0x75, 0x09, 0x32, 0xC0, 0x5E, 0x83, 0xC4, 0x14, 0xC2, 0x08, 0x00, 0x8B, 0x44, 0x24, 0x20, 0x85, 0xC0, 0x74, 0x24, 0x8B, 0x10, 0x89, 0x54, 0x24, 0x04, 0x8B, 0x50, 0x04, 0x89, 0x54, 0x24, 0x08, 0x8B, 0x50, 0x08, 0x89, 0x54, 0x24, 0x0C, 0x8B, 0x50, 0x0C, 0x8B, 0x40, 0x10, 0x89, 0x54, 0x24, 0x10, 0x89, 0x44, 0x24, 0x14, 0xEB, 0x1A, 0xD9, 0xEE, 0x66, 0xC7, 0x44, 0x24, 0x04, 0xFF, 0xFF, 0xD9, 0x54, 0x24, 0x08, 0xC6, 0x44, 0x24, 0x14, 0x00, 0xD9, 0x54, 0x24, 0x0C, 0xD9, 0x5C, 0x24, 0x10, 0x8A, 0x54, 0x24, 0x14, 0x38, 0x56, 0x10, 0x0F, 0xB7, 0x16, 0x0F, 0x95, 0x44, 0x24, 0x1C, 0x53, 0x32, 0xDB, 0x32, 0xC0, 0x66, 0x81, 0xFA, 0xFF, 0xFF, 0x74, 0x0A, 0x66, 0x3B, 0x54, 0x24, 0x08, 0x0F, 0x95, 0xC3, 0xEB, 0x14, 0x8B, 0x41, 0x04, 0x8B, 0x40, 0x08, 0x83, 0xC1, 0x04, 0x8D, 0x54, 0x24, 0x0C, 0x52, 0x83, 0xC6, 0x04, 0x56, 0xFF, 0xD0, 0x80, 0x7C, 0x24, 0x20, 0x00, 0x75, 0x12, 0x84, 0xDB, 0x75, 0x0E, 0x84, 0xC0, 0x75, 0x0A, 0x5B, 0x33, 0xC0, 0x5E, 0x83, 0xC4, 0x14, 0xC2, 0x08, 0x00, 0x5B, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0x83, 0xC4, 0x14, 0xC2, 0x08, 0x00];
extern "C" fn w_859150(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[145]);
    unsafe { e_859150(r, a) }
}
thunk_f!(t_859150, w_859150, "ret 8", 0x14);
const B_7FE7C0: [u8; 97] = [0x8B, 0x44, 0x24, 0x04, 0x83, 0xEC, 0x48, 0x85, 0xC0, 0x56, 0x8B, 0xF1, 0x75, 0x09, 0x32, 0xC0, 0x5E, 0x83, 0xC4, 0x48, 0xC2, 0x08, 0x00, 0x8B, 0x54, 0x24, 0x54, 0x85, 0xD2, 0x75, 0x09, 0xB0, 0x01, 0x5E, 0x83, 0xC4, 0x48, 0xC2, 0x08, 0x00, 0x8D, 0x4C, 0x24, 0x04, 0xE8, 0xDF, 0x6F, 0x40, 0x00, 0x8D, 0x4C, 0x24, 0x28, 0x8B, 0xC2, 0xE8, 0xD4, 0x6F, 0x40, 0x00, 0xD9, 0x46, 0x24, 0x51, 0x8D, 0x4C, 0x24, 0x20, 0xD9, 0x1C, 0x24, 0x8D, 0x54, 0x24, 0x44, 0xE8, 0x40, 0x0B, 0x00, 0x00, 0x83, 0xC4, 0x04, 0xF6, 0xD8, 0x5E, 0x1B, 0xC0, 0x83, 0xC0, 0x01, 0x83, 0xC4, 0x48, 0xC2, 0x08, 0x00];
extern "C" fn w_7fe7c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[146]);
    unsafe { e_7fe7c0(r, a) }
}
thunk_f!(t_7fe7c0, w_7fe7c0, "ret 8", 0x48);
const B_861AE0: [u8; 172] = [0x83, 0xEC, 0x48, 0x56, 0x8B, 0x74, 0x24, 0x50, 0x85, 0xF6, 0x75, 0x09, 0x32, 0xC0, 0x5E, 0x83, 0xC4, 0x48, 0xC2, 0x08, 0x00, 0x8B, 0x54, 0x24, 0x54, 0x85, 0xD2, 0x75, 0x09, 0xB0, 0x01, 0x5E, 0x83, 0xC4, 0x48, 0xC2, 0x08, 0x00, 0x8D, 0x86, 0xC4, 0x00, 0x00, 0x00, 0x8D, 0x4C, 0x24, 0x28, 0xE8, 0xBB, 0x3C, 0x3A, 0x00, 0x8D, 0x82, 0xC4, 0x00, 0x00, 0x00, 0x8D, 0x4C, 0x24, 0x04, 0xE8, 0xAC, 0x3C, 0x3A, 0x00, 0xD9, 0x05, 0x84, 0x05, 0xDD, 0x00, 0x51, 0x8D, 0x8A, 0xB8, 0x00, 0x00, 0x00, 0xD9, 0x1C, 0x24, 0x8D, 0x96, 0xB8, 0x00, 0x00, 0x00, 0xE8, 0x11, 0xD8, 0xF9, 0xFF, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x74, 0x3A, 0xD9, 0x44, 0x24, 0x44, 0xD8, 0x4C, 0x24, 0x20, 0xD9, 0x44, 0x24, 0x1C, 0xD8, 0x4C, 0x24, 0x40, 0xDE, 0xC1, 0xD9, 0x44, 0x24, 0x24, 0xD8, 0x4C, 0x24, 0x48, 0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x50, 0xD9, 0x44, 0x24, 0x50, 0xDC, 0x1D, 0xF8, 0xC3, 0xE5, 0x00, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7B, 0x09, 0x33, 0xC0, 0x5E, 0x83, 0xC4, 0x48, 0xC2, 0x08, 0x00, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0x83, 0xC4, 0x48, 0xC2, 0x08, 0x00];
extern "C" fn w_861ae0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[147]);
    unsafe { e_861ae0(r, a) }
}
thunk_f!(t_861ae0, w_861ae0, "ret 8", 0x48);
const B_7FECE0: [u8; 175] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x51, 0x53, 0x8B, 0x5D, 0x08, 0x85, 0xDB, 0x56, 0x57, 0x8B, 0xF1, 0x74, 0x0D, 0x80, 0x7E, 0x74, 0x01, 0x8B, 0x7D, 0x0C, 0x75, 0x0F, 0x85, 0xFF, 0x75, 0x2B, 0x32, 0xC0, 0x5F, 0x5E, 0x5B, 0x8B, 0xE5, 0x5D, 0xC2, 0x08, 0x00, 0x85, 0xFF, 0x75, 0x1C, 0xD9, 0xEE, 0xD8, 0x5E, 0x70, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x0B, 0xB0, 0x01, 0x5F, 0x5E, 0x5B, 0x8B, 0xE5, 0x5D, 0xC2, 0x08, 0x00, 0xBF, 0xB8, 0x5C, 0xEC, 0x00, 0xD9, 0x46, 0x6C, 0x51, 0x8B, 0xC7, 0xD9, 0x1C, 0x24, 0x8B, 0xCB, 0xE8, 0x15, 0x08, 0x00, 0x00, 0xD9, 0xEE, 0xD8, 0x5E, 0x70, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x0F, 0x94, 0x44, 0x24, 0x0F, 0xB1, 0x01, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x7A, 0x18, 0xD9, 0x46, 0x70, 0x51, 0x8B, 0xC7, 0xD9, 0x1C, 0x24, 0x8B, 0xCB, 0xE8, 0xED, 0x07, 0x00, 0x00, 0x83, 0xC4, 0x04, 0x3C, 0x01, 0x0F, 0x94, 0xC1, 0x80, 0x7C, 0x24, 0x0F, 0x00, 0x74, 0x12, 0x84, 0xC9, 0x74, 0x0E, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5F, 0x5E, 0x5B, 0x8B, 0xE5, 0x5D, 0xC2, 0x08, 0x00, 0x5F, 0x5E, 0x33, 0xC0, 0x5B, 0x8B, 0xE5, 0x5D, 0xC2, 0x08, 0x00];
extern "C" fn w_7fece0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[148]);
    unsafe { e_7fece0(r, a) }
}
thunk!(t_7fece0, w_7fece0, "ret 8");
const B_731690: [u8; 61] = [0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x83, 0xEC, 0x08, 0x56, 0x57, 0x8B, 0x7D, 0x0C, 0x8B, 0xF1, 0x8B, 0x4F, 0x40, 0x6A, 0x01, 0x8D, 0x44, 0x24, 0x0C, 0xE8, 0x12, 0x1B, 0xFD, 0xFF, 0x8B, 0x00, 0x8B, 0x4D, 0x08, 0x8B, 0x56, 0x18, 0x8B, 0x75, 0x10, 0x57, 0x50, 0x51, 0x52, 0xE8, 0xBE, 0xEB, 0xFF, 0xFF, 0x83, 0xC4, 0x10, 0x5F, 0x5E, 0x8B, 0xE5, 0x5D, 0xC2, 0x0C, 0x00];
extern "C" fn w_731690(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[149]);
    unsafe { e_731690(r, a) }
}
thunk_f!(t_731690, w_731690, "ret 12", 0x10);
const B_6FDD30: [u8; 78] = [0x83, 0xEC, 0x0C, 0xD9, 0x41, 0x20, 0xA1, 0xBC, 0xF2, 0x1B, 0x03, 0xD9, 0x1C, 0x24, 0x56, 0xD9, 0x41, 0x24, 0x50, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x41, 0x28, 0xD9, 0x5C, 0x24, 0x10, 0xFF, 0x15, 0x7C, 0x80, 0xDB, 0x00, 0x6A, 0x29, 0x6A, 0x30, 0x8B, 0xC8, 0xE8, 0xF1, 0xDA, 0x62, 0x00, 0x8B, 0x4C, 0x24, 0x14, 0x66, 0xC7, 0x40, 0x04, 0x30, 0x00, 0x8B, 0x09, 0x8B, 0x09, 0x50, 0x8D, 0x74, 0x24, 0x08, 0xE8, 0xA9, 0xFE, 0xFF, 0xFF, 0x5E, 0x83, 0xC4, 0x0C, 0xC2, 0x08, 0x00];
extern "C" fn w_6fdd30(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[150]);
    unsafe { e_6fdd30(r, a) }
}
thunk_f!(t_6fdd30, w_6fdd30, "ret 8", 0xc);

static PORTS: [Port; 151] = [
    Port { name: "mp3_playlist::vf0", addr: 0x006AACF0, body: &B_6AACF0, thunk: t_6aacf0, cnt: &CNT[0] },
    Port { name: "mp3_playlist::vf1", addr: 0x006AAD50, body: &B_6AAD50, thunk: t_6aad50, cnt: &CNT[1] },
    Port { name: "mp3_playlist::refresh", addr: 0x006AAE10, body: &B_6AAE10, thunk: t_6aae10, cnt: &CNT[2] },
    Port { name: "mp3_playlist::set_sort_key", addr: 0x006AAE20, body: &B_6AAE20, thunk: t_6aae20, cnt: &CNT[3] },
    Port { name: "mp3_playlist::sort", addr: 0x006AAEA0, body: &B_6AAEA0, thunk: t_6aaea0, cnt: &CNT[4] },
    Port { name: "mp3_playlist::set_auto_sort", addr: 0x006AAEF0, body: &B_6AAEF0, thunk: t_6aaef0, cnt: &CNT[5] },
    Port { name: "mp3_playlist::move_up", addr: 0x006AAF10, body: &B_6AAF10, thunk: t_6aaf10, cnt: &CNT[6] },
    Port { name: "character::vf0", addr: 0x006E86E0, body: &B_6E86E0, thunk: t_6e86e0, cnt: &CNT[7] },
    Port { name: "character::vf1", addr: 0x006E8700, body: &B_6E8700, thunk: t_6e8700, cnt: &CNT[8] },
    Port { name: "distant_human_character::vf0", addr: 0x006E8880, body: &B_6E8880, thunk: t_6e8880, cnt: &CNT[9] },
    Port { name: "distant_human_character::vf1", addr: 0x006E88A0, body: &B_6E88A0, thunk: t_6e88a0, cnt: &CNT[10] },
    Port { name: "human_character::vf0", addr: 0x006E8AC0, body: &B_6E8AC0, thunk: t_6e8ac0, cnt: &CNT[11] },
    Port { name: "human_character::vf1", addr: 0x006E8B10, body: &B_6E8B10, thunk: t_6e8b10, cnt: &CNT[12] },
    Port { name: "horizontal_text_widget::vf5", addr: 0x0074F0C0, body: &B_74F0C0, thunk: t_74f0c0, cnt: &CNT[13] },
    Port { name: "thin_control_text::vf1", addr: 0x007685A0, body: &B_7685A0, thunk: t_7685a0, cnt: &CNT[14] },
    Port { name: "cell_spawn_group::register_member_human", addr: 0x00784180, body: &B_784180, thunk: t_784180, cnt: &CNT[15] },
    Port { name: "cell_spawn_group::get_type_id", addr: 0x007845A0, body: &B_7845A0, thunk: t_7845a0, cnt: &CNT[16] },
    Port { name: "cell_spawn_group::get_template_override", addr: 0x007845B0, body: &B_7845B0, thunk: t_7845b0, cnt: &CNT[17] },
    Port { name: "cell_spawn_group::is_eligible_to_spawn", addr: 0x007845E0, body: &B_7845E0, thunk: t_7845e0, cnt: &CNT[18] },
    Port { name: "gsi_x_of_y_indicator::vf3", addr: 0x0078CA30, body: &B_78CA30, thunk: t_78ca30, cnt: &CNT[19] },
    Port { name: "gsi_x_of_y_indicator::vf0", addr: 0x0078CA70, body: &B_78CA70, thunk: t_78ca70, cnt: &CNT[20] },
    Port { name: "gsi_x_of_y_indicator::vf1", addr: 0x0078CAB0, body: &B_78CAB0, thunk: t_78cab0, cnt: &CNT[21] },
    Port { name: "gsi_timer::vf3", addr: 0x0078CFD0, body: &B_78CFD0, thunk: t_78cfd0, cnt: &CNT[22] },
    Port { name: "byte_data_noncompressor::vf3", addr: 0x007FCD40, body: &B_7FCD40, thunk: t_7fcd40, cnt: &CNT[23] },
    Port { name: "float_compressor::vf3", addr: 0x007FE0A0, body: &B_7FE0A0, thunk: t_7fe0a0, cnt: &CNT[24] },
    Port { name: "vector3_uncompressed::vf3", addr: 0x007FE690, body: &B_7FE690, thunk: t_7fe690, cnt: &CNT[25] },
    Port { name: "multi_session_info_base::vf1", addr: 0x0080C5C0, body: &B_80C5C0, thunk: t_80c5c0, cnt: &CNT[26] },
    Port { name: "thin_control_group::vf1", addr: 0x00769130, body: &B_769130, thunk: t_769130, cnt: &CNT[27] },
    Port { name: "thin_control_toggle_button::vf1", addr: 0x00768DF0, body: &B_768DF0, thunk: t_768df0, cnt: &CNT[28] },
    Port { name: "gsi_timer::vf0", addr: 0x0078D1C0, body: &B_78D1C0, thunk: t_78d1c0, cnt: &CNT[29] },
    Port { name: "gsi_timer::vf1", addr: 0x0078D210, body: &B_78D210, thunk: t_78d210, cnt: &CNT[30] },
    Port { name: "gsi_information_indicator::vf0", addr: 0x0078D530, body: &B_78D530, thunk: t_78d530, cnt: &CNT[31] },
    Port { name: "byte_data_noncompressor::vf2", addr: 0x007FDC40, body: &B_7FDC40, thunk: t_7fdc40, cnt: &CNT[32] },
    Port { name: "bit_data_noncompressor::vf2", addr: 0x007FDDB0, body: &B_7FDDB0, thunk: t_7fddb0, cnt: &CNT[33] },
    Port { name: "orientation_heading_compressor::vf3", addr: 0x007FE830, body: &B_7FE830, thunk: t_7fe830, cnt: &CNT[34] },
    Port { name: "pc_multi_session_info::vf1", addr: 0x00810E30, body: &B_810E30, thunk: t_810e30, cnt: &CNT[35] },
    Port { name: "pc_multi_session_info::vf2", addr: 0x00810E70, body: &B_810E70, thunk: t_810e70, cnt: &CNT[36] },
    Port { name: "pc_multi_session_info::vf3", addr: 0x00810EE0, body: &B_810EE0, thunk: t_810ee0, cnt: &CNT[37] },
    Port { name: "pc_multi_session_info::vf4", addr: 0x00810F70, body: &B_810F70, thunk: t_810f70, cnt: &CNT[38] },
    Port { name: "pc_multi_session_info::vf5", addr: 0x00810FD0, body: &B_810FD0, thunk: t_810fd0, cnt: &CNT[39] },
    Port { name: "pc_multi_session_info::vf7", addr: 0x008110D0, body: &B_8110D0, thunk: t_8110d0, cnt: &CNT[40] },
    Port { name: "pc_multi_session_info::vf11", addr: 0x008112D0, body: &B_8112D0, thunk: t_8112d0, cnt: &CNT[41] },
    Port { name: "deltacomp_state_data_impl<>::vf2@85a7d0", addr: 0x0085A7D0, body: &B_85A7D0, thunk: t_85a7d0, cnt: &CNT[42] },
    Port { name: "deltacomp_state_data_impl<>::vf2@85a830", addr: 0x0085A830, body: &B_85A830, thunk: t_85a830, cnt: &CNT[43] },
    Port { name: "deltacomp_state_data_impl<>::vf2@85a8a0", addr: 0x0085A8A0, body: &B_85A8A0, thunk: t_85a8a0, cnt: &CNT[44] },
    Port { name: "deltacomp_state_data_impl<>::vf2@869f60", addr: 0x00869F60, body: &B_869F60, thunk: t_869f60, cnt: &CNT[45] },
    Port { name: "deltacomp_state_data_impl<>::vf2@869fc0", addr: 0x00869FC0, body: &B_869FC0, thunk: t_869fc0, cnt: &CNT[46] },
    Port { name: "deltacomp_state_data_impl<>::vf2@86a030", addr: 0x0086A030, body: &B_86A030, thunk: t_86a030, cnt: &CNT[47] },
    Port { name: "deltacomp_state_data_impl<>::vf3@845dd0", addr: 0x00845DD0, body: &B_845DD0, thunk: t_845dd0, cnt: &CNT[48] },
    Port { name: "deltacomp_state_data_impl<>::vf3@845e30", addr: 0x00845E30, body: &B_845E30, thunk: t_845e30, cnt: &CNT[49] },
    Port { name: "deltacomp_state_data_impl<>::vf3@845ea0", addr: 0x00845EA0, body: &B_845EA0, thunk: t_845ea0, cnt: &CNT[50] },
    Port { name: "deltacomp_state_data_impl<>::vf3@84f310", addr: 0x0084F310, body: &B_84F310, thunk: t_84f310, cnt: &CNT[51] },
    Port { name: "deltacomp_state_data_impl<>::vf3@84f370", addr: 0x0084F370, body: &B_84F370, thunk: t_84f370, cnt: &CNT[52] },
    Port { name: "deltacomp_state_data_impl<>::vf3@84f3e0", addr: 0x0084F3E0, body: &B_84F3E0, thunk: t_84f3e0, cnt: &CNT[53] },
    Port { name: "deltacomp_state_data_impl<>::vf3@85a7e0", addr: 0x0085A7E0, body: &B_85A7E0, thunk: t_85a7e0, cnt: &CNT[54] },
    Port { name: "deltacomp_state_data_impl<>::vf3@85a840", addr: 0x0085A840, body: &B_85A840, thunk: t_85a840, cnt: &CNT[55] },
    Port { name: "deltacomp_state_data_impl<>::vf3@85a8b0", addr: 0x0085A8B0, body: &B_85A8B0, thunk: t_85a8b0, cnt: &CNT[56] },
    Port { name: "deltacomp_state_data_impl<>::vf3@85e830", addr: 0x0085E830, body: &B_85E830, thunk: t_85e830, cnt: &CNT[57] },
    Port { name: "deltacomp_state_data_impl<>::vf3@85e880", addr: 0x0085E880, body: &B_85E880, thunk: t_85e880, cnt: &CNT[58] },
    Port { name: "deltacomp_state_data_impl<>::vf3@85e8e0", addr: 0x0085E8E0, body: &B_85E8E0, thunk: t_85e8e0, cnt: &CNT[59] },
    Port { name: "deltacomp_state_data_impl<>::vf3@869f70", addr: 0x00869F70, body: &B_869F70, thunk: t_869f70, cnt: &CNT[60] },
    Port { name: "deltacomp_state_data_impl<>::vf3@869fd0", addr: 0x00869FD0, body: &B_869FD0, thunk: t_869fd0, cnt: &CNT[61] },
    Port { name: "deltacomp_state_data_impl<>::vf3@86a040", addr: 0x0086A040, body: &B_86A040, thunk: t_86a040, cnt: &CNT[62] },
    Port { name: "deltacomp_state_data_impl<>::vf3@86d6e0", addr: 0x0086D6E0, body: &B_86D6E0, thunk: t_86d6e0, cnt: &CNT[63] },
    Port { name: "deltacomp_state_data_impl<>::vf3@86d730", addr: 0x0086D730, body: &B_86D730, thunk: t_86d730, cnt: &CNT[64] },
    Port { name: "deltacomp_state_data_impl<>::vf3@86d790", addr: 0x0086D790, body: &B_86D790, thunk: t_86d790, cnt: &CNT[65] },
    Port { name: "deltacomp_state_data_impl<>::vf3@870720", addr: 0x00870720, body: &B_870720, thunk: t_870720, cnt: &CNT[66] },
    Port { name: "deltacomp_state_data_impl<>::vf3@870770", addr: 0x00870770, body: &B_870770, thunk: t_870770, cnt: &CNT[67] },
    Port { name: "deltacomp_state_data_impl<>::vf3@8707d0", addr: 0x008707D0, body: &B_8707D0, thunk: t_8707d0, cnt: &CNT[68] },
    Port { name: "deltacomp_state_data_impl<>::vf4@845df0", addr: 0x00845DF0, body: &B_845DF0, thunk: t_845df0, cnt: &CNT[69] },
    Port { name: "deltacomp_state_data_impl<>::vf4@845e50", addr: 0x00845E50, body: &B_845E50, thunk: t_845e50, cnt: &CNT[70] },
    Port { name: "deltacomp_state_data_impl<>::vf4@845ec0", addr: 0x00845EC0, body: &B_845EC0, thunk: t_845ec0, cnt: &CNT[71] },
    Port { name: "deltacomp_state_data_impl<>::vf4@84f330", addr: 0x0084F330, body: &B_84F330, thunk: t_84f330, cnt: &CNT[72] },
    Port { name: "deltacomp_state_data_impl<>::vf4@84f390", addr: 0x0084F390, body: &B_84F390, thunk: t_84f390, cnt: &CNT[73] },
    Port { name: "deltacomp_state_data_impl<>::vf4@84f400", addr: 0x0084F400, body: &B_84F400, thunk: t_84f400, cnt: &CNT[74] },
    Port { name: "deltacomp_state_data_impl<>::vf4@85a800", addr: 0x0085A800, body: &B_85A800, thunk: t_85a800, cnt: &CNT[75] },
    Port { name: "deltacomp_state_data_impl<>::vf4@85a860", addr: 0x0085A860, body: &B_85A860, thunk: t_85a860, cnt: &CNT[76] },
    Port { name: "deltacomp_state_data_impl<>::vf4@85a8d0", addr: 0x0085A8D0, body: &B_85A8D0, thunk: t_85a8d0, cnt: &CNT[77] },
    Port { name: "deltacomp_state_data_impl<>::vf4@85e840", addr: 0x0085E840, body: &B_85E840, thunk: t_85e840, cnt: &CNT[78] },
    Port { name: "deltacomp_state_data_impl<>::vf4@85e890", addr: 0x0085E890, body: &B_85E890, thunk: t_85e890, cnt: &CNT[79] },
    Port { name: "deltacomp_state_data_impl<>::vf4@85e8f0", addr: 0x0085E8F0, body: &B_85E8F0, thunk: t_85e8f0, cnt: &CNT[80] },
    Port { name: "deltacomp_state_data_impl<>::vf4@869f90", addr: 0x00869F90, body: &B_869F90, thunk: t_869f90, cnt: &CNT[81] },
    Port { name: "deltacomp_state_data_impl<>::vf4@869ff0", addr: 0x00869FF0, body: &B_869FF0, thunk: t_869ff0, cnt: &CNT[82] },
    Port { name: "deltacomp_state_data_impl<>::vf4@86a060", addr: 0x0086A060, body: &B_86A060, thunk: t_86a060, cnt: &CNT[83] },
    Port { name: "deltacomp_state_data_impl<>::vf4@86d6f0", addr: 0x0086D6F0, body: &B_86D6F0, thunk: t_86d6f0, cnt: &CNT[84] },
    Port { name: "deltacomp_state_data_impl<>::vf4@86d740", addr: 0x0086D740, body: &B_86D740, thunk: t_86d740, cnt: &CNT[85] },
    Port { name: "deltacomp_state_data_impl<>::vf4@86d7a0", addr: 0x0086D7A0, body: &B_86D7A0, thunk: t_86d7a0, cnt: &CNT[86] },
    Port { name: "deltacomp_state_data_impl<>::vf4@870730", addr: 0x00870730, body: &B_870730, thunk: t_870730, cnt: &CNT[87] },
    Port { name: "deltacomp_state_data_impl<>::vf4@870780", addr: 0x00870780, body: &B_870780, thunk: t_870780, cnt: &CNT[88] },
    Port { name: "deltacomp_state_data_impl<>::vf4@8707e0", addr: 0x008707E0, body: &B_8707E0, thunk: t_8707e0, cnt: &CNT[89] },
    Port { name: "const_stub@8124b0", addr: 0x008124B0, body: &B_8124B0, thunk: t_8124b0, cnt: &CNT[90] },
    Port { name: "const_stub@8124c0", addr: 0x008124C0, body: &B_8124C0, thunk: t_8124c0, cnt: &CNT[91] },
    Port { name: "const_stub@8124e0", addr: 0x008124E0, body: &B_8124E0, thunk: t_8124e0, cnt: &CNT[92] },
    Port { name: "const_stub@8124f0", addr: 0x008124F0, body: &B_8124F0, thunk: t_8124f0, cnt: &CNT[93] },
    Port { name: "const_stub@858690", addr: 0x00858690, body: &B_858690, thunk: t_858690, cnt: &CNT[94] },
    Port { name: "const_stub@858f40", addr: 0x00858F40, body: &B_858F40, thunk: t_858f40, cnt: &CNT[95] },
    Port { name: "const_stub@859780", addr: 0x00859780, body: &B_859780, thunk: t_859780, cnt: &CNT[96] },
    Port { name: "const_stub@861b90", addr: 0x00861B90, body: &B_861B90, thunk: t_861b90, cnt: &CNT[97] },
    Port { name: "const_stub@861e50", addr: 0x00861E50, body: &B_861E50, thunk: t_861e50, cnt: &CNT[98] },
    Port { name: "const_stub@861f40", addr: 0x00861F40, body: &B_861F40, thunk: t_861f40, cnt: &CNT[99] },
    Port { name: "const_stub@879510", addr: 0x00879510, body: &B_879510, thunk: t_879510, cnt: &CNT[100] },
    Port { name: "const_stub@812210", addr: 0x00812210, body: &B_812210, thunk: t_812210, cnt: &CNT[101] },
    Port { name: "pc_multi_session::vf11", addr: 0x00811A80, body: &B_811A80, thunk: t_811a80, cnt: &CNT[102] },
    Port { name: "vf16@845500", addr: 0x00845500, body: &B_845500, thunk: t_845500, cnt: &CNT[103] },
    Port { name: "vf16@84df70", addr: 0x0084DF70, body: &B_84DF70, thunk: t_84df70, cnt: &CNT[104] },
    Port { name: "vf16@857a20", addr: 0x00857A20, body: &B_857A20, thunk: t_857a20, cnt: &CNT[105] },
    Port { name: "vf16@85e240", addr: 0x0085E240, body: &B_85E240, thunk: t_85e240, cnt: &CNT[106] },
    Port { name: "vf16@869a40", addr: 0x00869A40, body: &B_869A40, thunk: t_869a40, cnt: &CNT[107] },
    Port { name: "vf16@86d4c0", addr: 0x0086D4C0, body: &B_86D4C0, thunk: t_86d4c0, cnt: &CNT[108] },
    Port { name: "vf16@870510", addr: 0x00870510, body: &B_870510, thunk: t_870510, cnt: &CNT[109] },
    Port { name: "vf16@878770", addr: 0x00878770, body: &B_878770, thunk: t_878770, cnt: &CNT[110] },
    Port { name: "trigger_multi_registration::vf16", addr: 0x00872690, body: &B_872690, thunk: t_872690, cnt: &CNT[111] },
    Port { name: "pc_multi_session::vf2", addr: 0x008116D0, body: &B_8116D0, thunk: t_8116d0, cnt: &CNT[112] },
    Port { name: "pc_multi_session::vf3", addr: 0x00811770, body: &B_811770, thunk: t_811770, cnt: &CNT[113] },
    Port { name: "pc_multi_session::vf4", addr: 0x00811820, body: &B_811820, thunk: t_811820, cnt: &CNT[114] },
    Port { name: "pc_multi_session::vf5", addr: 0x008118A0, body: &B_8118A0, thunk: t_8118a0, cnt: &CNT[115] },
    Port { name: "pc_multi_session::vf6", addr: 0x008118B0, body: &B_8118B0, thunk: t_8118b0, cnt: &CNT[116] },
    Port { name: "pc_multi_session::vf15", addr: 0x00811CE0, body: &B_811CE0, thunk: t_811ce0, cnt: &CNT[117] },
    Port { name: "pc_multi_session::vf18", addr: 0x00811E60, body: &B_811E60, thunk: t_811e60, cnt: &CNT[118] },
    Port { name: "killed_data_compressor::vf2", addr: 0x00858620, body: &B_858620, thunk: t_858620, cnt: &CNT[119] },
    Port { name: "npc_fast_data_compressor::vf2", addr: 0x00858980, body: &B_858980, thunk: t_858980, cnt: &CNT[120] },
    Port { name: "npc_fast_data_compressor::vf3", addr: 0x00858A00, body: &B_858A00, thunk: t_858a00, cnt: &CNT[121] },
    Port { name: "player_data_compressor::vf3", addr: 0x008611A0, body: &B_8611A0, thunk: t_8611a0, cnt: &CNT[122] },
    Port { name: "vehicle_hit_points_compressor::vf2", addr: 0x008795C0, body: &B_8795C0, thunk: t_8795c0, cnt: &CNT[123] },
    Port { name: "vehicle_hit_points_compressor::vf3", addr: 0x008795F0, body: &B_8795F0, thunk: t_8795f0, cnt: &CNT[124] },
    Port { name: "vehicle_killed_data_compressor::vf2", addr: 0x008794C0, body: &B_8794C0, thunk: t_8794c0, cnt: &CNT[125] },
    Port { name: "component_compressor::vf2", addr: 0x00879850, body: &B_879850, thunk: t_879850, cnt: &CNT[126] },
    Port { name: "sticky_data_compressor::vf2", addr: 0x0085E640, body: &B_85E640, thunk: t_85e640, cnt: &CNT[127] },
    Port { name: "lookat_compressor::vf3", addr: 0x00859210, body: &B_859210, thunk: t_859210, cnt: &CNT[128] },
    Port { name: "multi_human_state::vf0", addr: 0x008372E0, body: &B_8372E0, thunk: t_8372e0, cnt: &CNT[129] },
    Port { name: "multi_player_state::vf0", addr: 0x00837350, body: &B_837350, thunk: t_837350, cnt: &CNT[130] },
    Port { name: "effect_functor::vf0", addr: 0x00840990, body: &B_840990, thunk: t_840990, cnt: &CNT[131] },
    Port { name: "npc_orientation_heading_compressor::vf2", addr: 0x00859340, body: &B_859340, thunk: t_859340, cnt: &CNT[132] },
    Port { name: "npc_orientation_quaternion_compressor::vf3", addr: 0x008595C0, body: &B_8595C0, thunk: t_8595c0, cnt: &CNT[133] },
    Port { name: "blocking_animation_compressor_partial::vf3", addr: 0x00859B60, body: &B_859B60, thunk: t_859b60, cnt: &CNT[134] },
    Port { name: "blocking_animation_compressor_full::vf2", addr: 0x00859C90, body: &B_859C90, thunk: t_859c90, cnt: &CNT[135] },
    Port { name: "stick_compressor::vf2", addr: 0x00861DD0, body: &B_861DD0, thunk: t_861dd0, cnt: &CNT[136] },
    Port { name: "supported_by_car_compressor::vf2", addr: 0x00861EF0, body: &B_861EF0, thunk: t_861ef0, cnt: &CNT[137] },
    Port { name: "gsi_meter::vf1", addr: 0x0078CF20, body: &B_78CF20, thunk: t_78cf20, cnt: &CNT[138] },
    Port { name: "hit_points_compressor::vf2", addr: 0x00858760, body: &B_858760, thunk: t_858760, cnt: &CNT[139] },
    Port { name: "hit_points_compressor::vf3", addr: 0x00858790, body: &B_858790, thunk: t_858790, cnt: &CNT[140] },
    Port { name: "player_ragdolling_compressor::vf2", addr: 0x00861460, body: &B_861460, thunk: t_861460, cnt: &CNT[141] },
    Port { name: "contact_collector::vf1", addr: 0x006FDFA0, body: &B_6FDFA0, thunk: t_6fdfa0, cnt: &CNT[142] },
    Port { name: "vector3_uncompressed::vf2", addr: 0x007FE610, body: &B_7FE610, thunk: t_7fe610, cnt: &CNT[143] },
    Port { name: "float_compressor::vf2", addr: 0x007FDFF0, body: &B_7FDFF0, thunk: t_7fdff0, cnt: &CNT[144] },
    Port { name: "lookat_compressor::vf2", addr: 0x00859150, body: &B_859150, thunk: t_859150, cnt: &CNT[145] },
    Port { name: "orientation_heading_compressor::vf2", addr: 0x007FE7C0, body: &B_7FE7C0, thunk: t_7fe7c0, cnt: &CNT[146] },
    Port { name: "camera_compressor::vf2", addr: 0x00861AE0, body: &B_861AE0, thunk: t_861ae0, cnt: &CNT[147] },
    Port { name: "orientation_quaternion_compressor::vf2", addr: 0x007FECE0, body: &B_7FECE0, thunk: t_7fece0, cnt: &CNT[148] },
    Port { name: "MyCharacterListener::vf4_at8", addr: 0x00731690, body: &B_731690, thunk: t_731690, cnt: &CNT[149] },
    Port { name: "MyAction::vf7", addr: 0x006FDD30, body: &B_6FDD30, thunk: t_6fdd30, cnt: &CNT[150] },
];

/// Install this module's replacements (called from hooks::install_all).
pub fn install() {
    let mut ok = 0;
    for p in PORTS.iter() {
        if replace_pinned(p.name, p.addr, p.body, p.thunk as usize) {
            ok += 1;
        }
    }
    log(&format!("port_p6: replaced {ok}/{} with Rust", PORTS.len()));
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
    format!("port_p6: {}", parts.join(", "))
}
