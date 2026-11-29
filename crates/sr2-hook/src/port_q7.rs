//! Round 11, list q7: small functions pinned to their whole original bodies.
//! Thunk + St helpers as in port_s5; the judge is the acceptance test.
#![allow(unused_imports)]
#![allow(dead_code)]

use std::sync::atomic::{AtomicU32, Ordering};

use crate::portlib::*;
use crate::{detour, log};

// Volatile accessors shadow portlib's plain ones: the originals fault on bad pointers and the
// optimiser must not elide, merge or reorder these accesses.
#[inline(always)]
unsafe fn rd(p: usize) -> u32 {
    unsafe { std::ptr::read_volatile(p as *const u32) }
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

const LUA_TONUMBER: usize = 0x00CD_C250; // EAX = index, ECX = L -> ST0
const FTOL2: usize = 0x00DA_0176; // ST0 -> EAX (pops)

/// `call f1; call f2` with the registers of `st` (f1 leaves its result on ST0, f2 takes it);
/// the registers f2 leaves go back into `st`.
#[inline(never)]
unsafe fn call_pair(f1: usize, f2: usize, st: &mut St) {
    let block: [u32; 3] = [f1 as u32, f2 as u32, st as *mut St as u32];
    unsafe {
        std::arch::asm!(
            "push ebx", "push esi", "push edi", "push ebp",
            "push dword ptr [eax + 8]",
            "push dword ptr fs:[0x14]",
            "mov ebx, eax",
            "mov fs:[0x14], esp",
            "push dword ptr [ebx + 4]",
            "push dword ptr [ebx]",
            "mov ebx, [ebx + 8]",
            "mov eax, [ebx]", "mov ecx, [ebx + 4]", "mov edx, [ebx + 8]",
            "mov esi, [ebx + 16]", "mov edi, [ebx + 20]", "mov ebp, [ebx + 24]", "mov ebx, [ebx + 12]",
            "call dword ptr [esp]",
            "call dword ptr [esp + 4]",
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

/// The inline `lua_tonumber(L, -min(count, max))` + `_ftol2` of a binding's one integer argument:
/// ECX = L, EAX = the (negative) index, as the original loads them.
#[inline(always)]
unsafe fn lua_int_arg(s: &mut St, l: u32, max: i32) -> u32 {
    unsafe {
        let n = (rd(l as usize + 8).wrapping_sub(rd(l as usize + 0xC)) as i32) >> 4;
        let n = if n >= max { max } else { n };
        s.ecx = l;
        s.eax = (n as u32).wrapping_neg();
        call_pair(LUA_TONUMBER, FTOL2, s);
        s.eax
    }
}

/// `mov ecx,[L+8]; mov [ecx],1; mov [ecx+8],v; add [L+8],0x10`: pushes a boolean-typed value; returns the old top.
#[inline(always)]
unsafe fn push_flag(l: u32, v: u32) -> u32 {
    unsafe {
        let top = rd(l as usize + 8);
        wd(top as usize, 1);
        wd(top as usize + 8, v);
        wd(l as usize + 8, top.wrapping_add(0x10));
        top
    }
}

/// A binding that is just `call f; xor eax, eax; ret`.
#[inline(always)]
unsafe fn call_then_zero(r: &mut Pushad, a: *const u32, f: usize) {
    unsafe {
        let mut s = St::of(r);
        s.call(f, &im(r, a, &[]));
        s.eax = 0;
        s.put_all(r);
    }
}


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

/// `fld dword` / `fstp dword` round trip: a signalling NaN comes out quiet.
#[inline(always)]
fn qf(b: u32) -> u32 {
    if (b & 0x7F80_0000) == 0x7F80_0000 && (b & 0x007F_FFFF) != 0 { b | 0x0040_0000 } else { b }
}

unsafe fn e_545ce0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = r.ecx as usize;
        let d = rd(p).wrapping_sub(arg(a, 0));
        let hi = ((d as i32) >> 31) as u32;
        if hi == 0 && d > 0x7735_9400 {
            wd(p, 0x7735_9400);
        } else if hi == 0xFFFF_FFFF && d < 0x88CA_6C00 {
            wd(p, 0x88CA_6C00);
        } else {
            wd(p, d);
        }
        r.eax = d;
        r.edx = hi;
    }
}

unsafe fn e_6e1260(r: &mut Pushad, _a: *const u32) {
    unsafe {
        r.eax = if r.eax > 0xFF { 0 } else { rd(0x0284_1680 + r.eax as usize * 24) };
    }
}

unsafe fn e_6e1280(r: &mut Pushad, _a: *const u32) {
    unsafe {
        r.eax = if r.eax > 0xFF { 0 } else { rd(0x0284_2E80 + r.eax as usize * 20) };
    }
}

unsafe fn e_7d69e0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        r.eax = (rd(0x0252_89C0) != 0 || (rd(0x0252_89C8) as i32) > 0) as u32;
    }
}

unsafe fn read_u32(r: &mut Pushad, a: *const u32) {
    unsafe {
        let obj = r.eax as usize;
        let src = rd(obj + 0x14) as usize;
        let v = rd(src);
        let dst = arg(a, 0);
        r.ecx = dst;
        r.edx = v;
        wd(dst as usize, v);
        wd(obj + 0x14, rd(obj + 0x14).wrapping_add(4));
    }
}
unsafe fn e_bd5570(r: &mut Pushad, a: *const u32) { unsafe { read_u32(r, a) } }
unsafe fn e_bd55b0(r: &mut Pushad, a: *const u32) { unsafe { read_u32(r, a) } }
unsafe fn e_bd55d0(r: &mut Pushad, a: *const u32) { unsafe { read_u32(r, a) } }
unsafe fn e_bd55f0(r: &mut Pushad, a: *const u32) { unsafe { read_u32(r, a) } }
unsafe fn e_bd5610(r: &mut Pushad, a: *const u32) { unsafe { read_u32(r, a) } }
unsafe fn e_bd5630(r: &mut Pushad, a: *const u32) { unsafe { read_u32(r, a) } }

unsafe fn e_bd5650(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let obj = r.eax as usize;
        let src = rd(obj + 0x14) as usize;
        let dst = r.edx as usize;
        wd(dst, rd(src));
        wd(dst + 4, rd(src + 4));
        wd(dst + 8, rd(src + 8));
        let last = rd(src + 0xC);
        wd(dst + 0xC, last);
        r.ecx = last;
        wd(obj + 0x14, rd(obj + 0x14).wrapping_add(0x10));
    }
}

unsafe fn e_d22f60(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let p = s.call(0x00D2_2790, &im(r, a, &[])) as usize;
        let v0 = qf(rd(p + 0x1710));
        let ecx = arg(a, 0);
        let edx = arg(a, 1);
        wd(ecx as usize, v0);
        let v1 = qf(rd(p + 0x1714));
        wd(edx as usize, v1);
        s.ecx = ecx;
        s.edx = edx;
        s.put_all(r);
    }
}

unsafe fn e_9ee5c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let p = r.eax as usize;
        let z = qf(rd(p + 8));
        let y = qf(rd(p + 4));
        let x = qf(rd(p));
        let mut s = St::of(r);
        s.eax = arg(a, 0);
        s.call(0x009E_E620, &im(r, a, &[arg(a, 0), x, y, z, 0]));
        s.put_all(r);
    }
}

unsafe fn e_7c1a70(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let i = r.eax as i32;
        if i < 0 || i >= rd(0x0252_88D8) as i32 {
            r.eax = 0;
        } else {
            let c = (r.eax << 4).wrapping_sub(r.eax);
            r.ecx = c;
            r.eax = c.wrapping_mul(8).wrapping_add(0x029E_8CD0);
        }
    }
}

unsafe fn e_7c5890(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let p = r.eax;
        if p < 0x029E_8CD0 {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        let cnt = rd(0x0252_88D8);
        let d = (cnt << 4).wrapping_sub(cnt);
        r.edx = d;
        r.ecx = d.wrapping_mul(8).wrapping_add(0x029E_8CD0);
        if p >= r.ecx {
            r.eax = 0xFFFF_FFFF;
            return;
        }
        let c = p.wrapping_sub(0x029E_8CD0);
        let prod = (0x8888_8889u32 as i32 as i64) * (c as i32 as i64);
        let hi = ((prod >> 32) as u32).wrapping_add(c);
        let sar = ((hi as i32) >> 6) as u32;
        r.ecx = c;
        r.edx = sar;
        r.eax = sar.wrapping_add(sar >> 31);
    }
}

/// Finish for bodies that restore EBX / ESI / EDI / EBP themselves: only EAX / ECX / EDX leave.
#[inline(always)]
fn fin(r: &mut Pushad, s: &St) {
    r.eax = s.eax;
    r.ecx = s.ecx;
    r.edx = s.edx;
}

unsafe fn e_7d5510(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = arg(a, 0);
        let mut s = St::of(r);
        let cnt = rd(0x0252_89E0);
        if cnt == 0 {
            r.eax = 0;
            return;
        }
        let mut i: u32 = 0;
        loop {
            let base = rd(0x0252_89DC);
            let ecx = rd((base as usize).wrapping_add(i as usize * 12));
            s.ebx = name;
            s.esi = i;
            s.edi = i.wrapping_mul(12);
            s.ebp = 0;
            s.ecx = ecx;
            let v = s.call(0x00C9_9030, &im(r, a, &[ecx, name]));
            if v == 0 {
                let base = rd(0x0252_89DC);
                s.edx = i.wrapping_mul(3);
                s.eax = base.wrapping_add(i.wrapping_mul(3).wrapping_mul(4));
                break;
            }
            i = i.wrapping_add(1);
            if i >= rd(0x0252_89E0) {
                s.eax = 0;
                break;
            }
        }
        fin(r, &s);
    }
}

unsafe fn e_7ba5c0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let name = arg(a, 0);
        let mut s = St::of(r);
        if (rd(0x0252_88C4) as i32) <= 0 {
            r.eax = 0;
            return;
        }
        let mut i: u32 = 0;
        loop {
            let base = rd(0x0252_88C0);
            let ecx = rd((base as usize).wrapping_add(i as usize * 0x58));
            s.ebx = name;
            s.esi = i;
            s.edi = i.wrapping_mul(0x58);
            s.ecx = ecx;
            let v = s.call(0x00C9_9030, &im(r, a, &[ecx, name]));
            if v == 0 {
                s.eax = i.wrapping_mul(0x58).wrapping_add(rd(0x0252_88C0));
                break;
            }
            i = i.wrapping_add(1);
            if i as i32 >= rd(0x0252_88C4) as i32 {
                s.eax = 0;
                break;
            }
        }
        fin(r, &s);
    }
}

unsafe fn e_7aeb60(r: &mut Pushad, a: *const u32) {
    unsafe {
        let key = arg(a, 0);
        let groups = rd(0x01F9_1BF4) as i32;
        let mut p = rd(0x01F9_9BF8).wrapping_add(8) as usize;
        let mut b = 0i32;
        let (mut ecx, mut edx) = (r.ecx, r.edx);
        let mut found = 0u32;
        while b < groups {
            edx = rd(p);
            let mut eax = rd(p - 4);
            ecx = 0;
            if (edx as i32) > 0 {
                let want = rd(key as usize);
                loop {
                    if rd(eax as usize + 0x24) == want {
                        found = eax;
                        break;
                    }
                    ecx = ecx.wrapping_add(1);
                    eax = eax.wrapping_add(0x2C);
                    if (ecx as i32) >= (edx as i32) {
                        break;
                    }
                }
                if found != 0 {
                    break;
                }
            }
            b += 1;
            p += 12;
        }
        r.eax = found;
        r.ecx = ecx;
        r.edx = edx;
    }
}

unsafe fn e_7ecb80(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let mut s = St::of(r);
        let esi0 = r.esi;
        let top = rd(l as usize + 8);
        let base = rd(l as usize + 0xC);
        s.ecx = l;
        s.edx = top;
        s.esi = base;
        let mut n = (top.wrapping_sub(base) as i32) >> 4;
        if n >= 1 {
            n = 1;
        }
        let idx = n.wrapping_neg();
        let ptr;
        if idx > 0 {
            let p = ((idx as u32) << 4).wrapping_add(base).wrapping_sub(0x10);
            ptr = if p < top { p } else { 0 };
        } else {
            s.eax = idx as u32;
            s.call(0x00CD_BE80, &im(r, a, &[]));
            ptr = s.eax;
        }
        let truthy = if ptr == 0 {
            false
        } else {
            let t = rd(ptr as usize);
            if t == 0 {
                false
            } else if t == 1 {
                rd(ptr as usize + 8) != 0
            } else {
                true
            }
        };
        let g = rd(0x0217_03D4) as usize;
        let cl = ((((truthy as u32) << 5) as u8) ^ rb(g + 0x1163)) & 0x20;
        wb(g + 0x1163, rb(g + 0x1163) ^ cl);
        s.ecx = cl as u32;
        s.eax = 0;
        s.put_all(r);
        r.esi = esi0;
    }
}

unsafe fn e_7ed7b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let esi0 = r.esi;
        let mut s = St::of(r);
        let g = rd(0x0217_03D4);
        s.esi = g;
        let mut val = 0u32;
        'o: {
            if g == 0 {
                break 'o;
            }
            let e = rd(g as usize + 0x44);
            if e == 0 {
                break 'o;
            }
            let c = rd(0x00EB_CE9C);
            s.eax = e;
            s.ecx = c;
            if c != 0 && e == rd(c as usize + 0x44) {
                let m = rd(0x00EB_CEA0);
                s.eax = m;
                if m != 7 && m != 8 {
                    break 'o;
                }
            }
            s.eax = g;
            let v = s.call(0x009B_92E0, &im(r, a, &[]));
            if (v & 0xFF) != 0 {
                break 'o;
            }
            s.ecx = rd(g as usize + 0xD74);
            let v = s.call(0x00AE_28F0, &im(r, a, &[]));
            if v == 0 {
                break 'o;
            }
            val = 1;
        }
        let top = rd(l as usize + 8);
        wd(top as usize + 8, val);
        wd(top as usize, 1);
        wd(l as usize + 8, rd(l as usize + 8).wrapping_add(0x10));
        s.ecx = top;
        s.eax = 1;
        s.put_all(r);
        r.esi = esi0;
    }
}

#[inline(always)]
fn fb(x: f64) -> u32 {
    (x as f32).to_bits()
}
#[inline(always)]
fn ff(b: u32) -> f64 {
    f32::from_bits(b) as f64
}
/// x87 NaN rule: with two NaN operands the larger significand wins (SSE would take the first).
#[inline(always)]
fn nsel(a: f64, b: f64) -> Option<f64> {
    if a.is_nan() && b.is_nan() {
        let m = 0x000F_FFFF_FFFF_FFFFu64;
        let (sa, sb) = (a.to_bits() & m, b.to_bits() & m);
        let w = if sa > sb {
            a
        } else if sb > sa {
            b
        } else if a.is_sign_negative() {
            b
        } else {
            a
        };
        Some(f64::from_bits(w.to_bits() | 0x0008_0000_0000_0000))
    } else {
        None
    }
}
#[inline(always)]
fn xa(a: f64, b: f64) -> f64 {
    nsel(a, b).unwrap_or(a + b)
}
#[inline(always)]
fn xs(a: f64, b: f64) -> f64 {
    nsel(a, b).unwrap_or(a - b)
}
#[inline(always)]
fn xm(a: f64, b: f64) -> f64 {
    nsel(a, b).unwrap_or(a * b)
}
unsafe fn rdbl(p: usize) -> f64 {
    unsafe { f64::from_bits(rd(p) as u64 | ((rd(p + 4) as u64) << 32)) }
}

unsafe fn e_d755f0(r: &mut Pushad, _a: *const u32) {
    unsafe {
        if rd(0x022F_D8E0) == 0xB5 {
            r.eax &= !0xFF;
        } else if rb(0x0252_A2A3) != 0 && rb(0x0252_A2EC) != 0 {
            r.eax = 1;
        } else {
            r.eax = 0;
        }
    }
}

unsafe fn e_52e480(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let f = rd(0x00DB_80A4) as usize;
        let v = s.call(f, &im(r, a, &[0x0252_73EC]));
        if v > 0x800 {
            wd(0x0252_73EC, 0x800);
        } else {
            let c = arg(a, 0);
            s.ecx = c;
            wd((0x0140_6C2Cu32.wrapping_add(v.wrapping_mul(4))) as usize, c);
        }
        s.put_all(r);
    }
}

unsafe fn e_4c9900(r: &mut Pushad, a: *const u32) {
    unsafe {
        let edi = rd(0x0252_89D0) as usize;
        let mut dl = 0u8;
        if edi == 0 {
            r.edx &= !0xFF;
            return;
        }
        let mut eax = rd(edi + 4);
        let mut cl;
        if (rd(edi + 8) as i32) > 0 {
            let want = arg(a, 0);
            let mut esi = 0i32;
            loop {
                let c = (rd(eax as usize) == want) as u8;
                cl = c;
                if dl != 0 || c != 0 {
                    dl = 1;
                }
                wb(eax as usize + 0x14, c);
                esi += 1;
                eax = eax.wrapping_add(0x50);
                if esi >= rd(edi + 8) as i32 {
                    break;
                }
            }
            r.ecx = (r.ecx & !0xFF) | cl as u32;
            if dl != 0 {
                r.eax = eax;
                r.edx = (r.edx & !0xFF) | dl as u32;
                return;
            }
        }
        if (rd(edi + 8) as i32) > 0 {
            eax = rd(edi + 4);
            wb(eax as usize + 0x14, 1);
        }
        r.eax = eax;
        r.edx = (r.edx & !0xFF) | dl as u32;
    }
}

unsafe fn e_4c99d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let mut s = St::of(r);
        let (esi0, edi0) = (r.esi, r.edi);
        let mut esi = (r.eax.wrapping_sub(0x0265_2198) as i32) >> 4;
        let mut edi;
        if (arg(a, 0) as u8) == 1 {
            edi = rd(r.eax as usize + 0xC);
            let al = rb(0x0265_299C);
            s.eax = (r.eax & !0xFF) | al as u32;
            if al != 1 {
                let edx = rd(0x0265_2998);
                let f = rd(edx as usize + 4);
                s.edx = edx;
                s.eax = f;
                s.ecx = 0x0265_2998;
                s.esi = esi as u32;
                s.edi = edi;
                let v = s.call(f as usize, &im(r, a, &[edi0, esi0]));
                if (v & 0xFF) != 0 {
                    if edi == 0xFFFF_FFFF {
                        edi = rd(0x0265_29E0);
                    }
                    wd(0x0265_29DC, edi);
                    wd(0x0265_29E0, edi);
                }
            }
        }
        if esi >= 0 {
            let cnt = rd(0x0252_6D44) as i32;
            s.eax = cnt as u32;
            if esi < cnt {
                let n = cnt.wrapping_sub(1);
                s.eax = n as u32;
                wd(0x0252_6D44, n as u32);
                if esi < n {
                    let mut p = ((esi as u32) << 4).wrapping_add(0x0265_2198);
                    loop {
                        s.esi = esi as u32;
                        s.edi = p;
                        s.call(0x00C9_6060, &im(r, a, &[p, p, 0x10, edi0, esi0]));
                        esi += 1;
                        p = p.wrapping_add(0x10);
                        if esi >= rd(0x0252_6D44) as i32 {
                            break;
                        }
                    }
                }
            }
        }
        fin(r, &s);
        r.esi = esi0;
        r.edi = edi0;
    }
}

unsafe fn e_6bbc20(r: &mut Pushad, a: *const u32) {
    unsafe {
        if r.eax == 0 {
            r.eax &= !0xFF;
            return;
        }
        let edi0 = r.edi;
        let mut s = St::of(r);
        s.edi = 0x00E0_C400;
        let v = s.call(0x00BF_BEE0, &im(r, a, &[edi0]));
        let e = if v == 0 { 0 } else { rd(v as usize + 0xC) };
        s.eax = e;
        s.edi = e;
        let res = s.call(0x00B7_1730, &im(r, a, &[edi0]));
        let c = arg(a, 0);
        wd(c as usize + 8, res);
        s.ecx = c;
        s.eax = (res & !0xFF) | 1;
        s.put_all(r);
        r.edi = edi0;
    }
}

unsafe fn e_6bb970(r: &mut Pushad, a: *const u32) {
    unsafe {
        if r.eax == 0 {
            r.eax &= !0xFF;
            return;
        }
        let ecx0 = r.ecx;
        let local = r.esp as usize;
        wd(local, ecx0);
        let esi0 = r.esi;
        let mut s = St::of(r);
        s.ecx = 0x00DE_D12C;
        s.esi = local as u32;
        let top = [r.eax, esi0, ecx0];
        s.call(0x00B7_47D0, &imf(a, &top));
        let v = rd(local) as i32 as f64;
        let d = rdbl(0x00E5_C190);
        let o = arg(a, 0);
        wd(o as usize + 8, fb(v / d));
        s.eax = (o & !0xFF) | 1;
        s.ecx = ecx0;
        s.put_all(r);
        r.esi = esi0;
    }
}

unsafe fn e_6bb9b0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebx = arg(a, 0);
        let (ebx0, esi0, edi0) = (r.ebx, r.esi, r.edi);
        if r.eax == 0 {
            r.eax &= !0xFF;
            return;
        }
        let input = r.eax;
        let mut s = St::of(r);
        s.ebx = ebx;
        s.esi = input;
        s.edi = 0x00DD_7EF8;
        let v = s.call(0x00BF_BEE0, &im(r, a, &[edi0, esi0, ebx0]));
        let e = if v == 0 { 0 } else { rd(v as usize + 0xC) };
        s.eax = e;
        s.edi = e;
        let k = s.call(0x009D_F2C0, &im(r, a, &[esi0, ebx0]));
        wd(ebx as usize + 8, k);
        if k == 0xFFFF_FFFF {
            s.eax = k & !0xFF;
            fin(r, &s);
            return;
        }
        s.ecx = 0x00DE_D12C;
        s.esi = a as u32;
        s.edi = edi0;
        s.eax = k;
        let w = s.call(0x00B7_47D0, &im(r, a, &[input, esi0, ebx0]));
        let v = rd(a as usize) as i32 as f64;
        let d = rdbl(0x00E5_C190);
        wd(ebx as usize + 0xC, fb(v / d));
        s.eax = (w & !0xFF) | 1;
        fin(r, &s);
    }
}

unsafe fn e_4b4590(r: &mut Pushad, _a: *const u32) {
    unsafe {
        let (a0, b0, c0) = (ff(rd(0x0261_2B00)), ff(rd(0x0261_2B04)), ff(rd(0x0261_2B08)));
        let t = ff(fb((a0 - b0) * c0 + b0));
        let d = ff(rd(0x0261_2B10));
        let ub = fb((t - 1.0) * d + 1.0);
        let u = ff(ub);
        r.ecx = ub;
        let k = ff(rd(0x00DD_32C0));
        r.eax = if u > k || rb(0x0261_2B0C) == 0 { 1 } else { 0 };
    }
}

unsafe fn e_4b4da0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let edx = arg(a, 0);
        r.edx = edx;
        let slot = a as usize;
        let blend = |p: u32, k0: usize, k1: usize, k2: usize, km: usize| {
            let (x, y, z) = (ff(rd(k0)), ff(rd(k1)), ff(rd(k2)));
            let tb = fb(xa(xm(xs(x, y), z), y));
            wd(slot, tb);
            let t = ff(rd(slot));
            let m = ff(rd(km));
            let e = ff(rd(p as usize));
            let v = xm(xs(t, e), m);
            let e2 = ff(rd(p as usize));
            wd(p as usize, fb(xa(v, e2)));
        };
        blend(edx, 0x0261_2A50, 0x0261_2A54, 0x0261_2A58, 0x0261_2A60);
        blend(r.ecx, 0x0261_2A68, 0x0261_2A6C, 0x0261_2A70, 0x0261_2A78);
        blend(r.eax, 0x0261_2A80, 0x0261_2A84, 0x0261_2A88, 0x0261_2A90);
    }
}

unsafe fn e_4b51f0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let c = arg(a, 0) as usize;
        let edx = r.edx as usize;
        let eax = r.eax as usize;
        r.ecx = c as u32;
        let slot = a as usize;
        let cf = |i: usize| ff(rd(c + 4 * i));
        let d0 = ff(fb(xs(cf(0), cf(3))));
        let d1 = ff(fb(xs(cf(1), cf(4))));
        let d2 = ff(fb(xs(cf(2), cf(5))));
        let l = ff(qf(rd(c + 0x18)));
        wd(slot, qf(rd(c + 0x18)));
        let p0 = ff(fb(xm(d0, l)));
        let p1 = ff(fb(xm(d1, l)));
        let p2 = ff(fb(xm(l, d2)));
        let q0 = ff(fb(xa(cf(3), p0)));
        let q1 = ff(fb(xa(cf(4), p1)));
        let q2 = ff(fb(xa(cf(5), p2)));
        let r0 = ff(fb(xs(q0, ff(rd(edx)))));
        let r1 = ff(fb(xs(q1, ff(rd(edx + 4)))));
        let r2 = ff(fb(xs(q2, ff(rd(edx + 8)))));
        let mb = qf(rd(c + 0x20));
        wd(slot, mb);
        let m = ff(mb);
        let s0 = ff(fb(xm(r0, m)));
        let s1 = ff(fb(xm(r1, m)));
        let s2 = ff(fb(xm(m, r2)));
        wd(eax, fb(xa(ff(rd(edx)), s0)));
        wd(eax + 4, fb(xa(ff(rd(edx + 4)), s1)));
        wd(eax + 8, fb(xa(s2, ff(rd(edx + 8)))));
    }
}

unsafe fn e_6bba10(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebx = arg(a, 0);
        let (ebx0, esi0, edi0) = (r.ebx, r.esi, r.edi);
        if r.eax == 0 {
            r.eax &= !0xFF;
            return;
        }
        let input = r.eax;
        let mut s = St::of(r);
        s.ebx = ebx;
        s.esi = input;
        s.edi = 0x00DF_110C;
        let v = s.call(0x00BF_BEE0, &im(r, a, &[edi0, esi0, ebx0]));
        let e = if v == 0 { 0 } else { rd(v as usize + 0xC) };
        s.eax = e;
        s.edi = e;
        let k = s.call(0x0055_F5E0, &im(r, a, &[esi0, ebx0]));
        wd(ebx as usize + 8, k);
        if k == 0xFFFF_FFFF {
            s.eax = k & !0xFF;
            fin(r, &s);
            return;
        }
        s.ecx = 0x00DE_D12C;
        s.esi = a as u32;
        s.edi = edi0;
        s.eax = k;
        let w = s.call(0x00B7_47D0, &im(r, a, &[input, esi0, ebx0]));
        let v = rd(a as usize) as i32 as f64;
        let d = rdbl(0x00E5_C190);
        wd(ebx as usize + 0xC, fb(v / d));
        s.eax = (w & !0xFF) | 1;
        fin(r, &s);
    }
}

unsafe fn e_6bbad0(r: &mut Pushad, a: *const u32) {
    unsafe {
        if r.eax == 0 {
            r.eax &= !0xFF;
            return;
        }
        let ecx0 = r.ecx;
        let local = r.esp as usize;
        wd(local, ecx0);
        let edi0 = r.edi;
        let mut s = St::of(r);
        s.edi = 0x00DC_5804;
        let v = s.call(0x00BF_BEE0, &imf(a, &[edi0, ecx0]));
        s.edi = edi0;
        s.ecx = if v == 0 { 0 } else { rd(v as usize + 0xC) };
        s.eax = 0;
        s.call(0x00BD_CB30, &imf(a, &[local as u32, ecx0]));
        let ecx = rd(local);
        let o = arg(a, 0);
        wd(o as usize + 8, ecx);
        s.ecx = ecx;
        s.edx = o;
        s.eax = local as u32;
        let k = s.call(0x007A_EB60, &imf(a, &[local as u32, rd(local)]));
        s.eax = (k & !0xFF) | (k != 0) as u32;
        s.ecx = rd(local);
        s.put_all(r);
    }
}

unsafe fn e_6bb4d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebx = arg(a, 0);
        let (ebx0, esi0, edi0) = (r.ebx, r.esi, r.edi);
        if r.eax == 0 {
            r.eax &= !0xFF;
            return;
        }
        let input = r.eax;
        let mut s = St::of(r);
        s.ebx = ebx;
        s.esi = input;
        s.edi = 0x00E0_C3B0;
        let v = s.call(0x00BF_BEE0, &im(r, a, &[edi0, esi0, ebx0]));
        s.edi = edi0;
        s.ecx = if v == 0 { 0 } else { rd(v as usize + 0xC) };
        s.eax = 0;
        let p = s.call(0x00BD_CB30, &im(r, a, &[a as u32, esi0, ebx0]));
        let ecx = rd(p as usize);
        wd(ebx as usize + 8, ecx);
        s.ecx = 0x00DD_DE7C;
        s.esi = ebx.wrapping_add(0xC);
        let w = s.call(0x00B7_47D0, &im(r, a, &[input, esi0, ebx0]));
        s.eax = (w & !0xFF) | 1;
        fin(r, &s);
    }
}

unsafe fn e_52d600(r: &mut Pushad, a: *const u32) {
    unsafe {
        let ebp = arg(a, 0);
        let ebx = arg(a, 1);
        let arg2 = arg(a, 2);
        let (ebx0, ebp0, esi0, edi0) = (r.ebx, r.ebp, r.esi, r.edi);
        let top = [edi0, esi0, ebp0, ebx0];
        let mut s = St::of(r);
        s.ebx = ebx;
        s.ebp = ebp;
        s.esi = ebp;
        s.edi = ebx;
        let v = s.call(0x0052_40F0, &im(r, a, &top));
        if (v & 0xFF) != 0 {
            s.eax = ebp;
            s.ecx = ebx;
            s.call(0x0052_D660, &im(r, a, &top));
        }
        s.edi = arg2;
        s.esi = ebx;
        let v = s.call(0x0052_40F0, &im(r, a, &top));
        if (v & 0xFF) != 0 {
            s.eax = ebx;
            s.ecx = arg2;
            s.call(0x0052_D660, &im(r, a, &top));
        }
        s.esi = ebp;
        s.edi = ebx;
        let v = s.call(0x0052_40F0, &im(r, a, &top));
        s.esi = esi0;
        s.edi = edi0;
        s.ebx = ebx;
        s.ebp = ebp;
        if (v & 0xFF) != 0 {
            s.ebp = ebp0;
            s.ebx = ebx0;
            s.eax = ebp;
            s.ecx = ebx;
            s.call(0x0052_D660, &im(r, a, &[]));
            s.put_all(r);
        } else {
            s.ebp = ebp0;
            s.ebx = ebx0;
            s.put_all(r);
        }
    }
}

/// Lua stack value truthiness as the originals test it: type 0 is false, type 1 (boolean) uses +8.
#[inline(always)]
unsafe fn lua_truthy(p: u32) -> bool {
    unsafe {
        if p == 0 {
            return false;
        }
        let t = rd(p as usize);
        if t == 0 {
            false
        } else if t == 1 {
            rd(p as usize + 8) != 0
        } else {
            true
        }
    }
}

unsafe fn e_a3b9a0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let (ebx0, ebp0, esi0, edi0) = (r.ebx, r.ebp, r.esi, r.edi);
        let top3 = [edi0, esi0, ebp0, ebx0];
        let base = rd(l as usize + 0xC);
        let top = rd(l as usize + 8);
        let n = (top.wrapping_sub(base) as i32) >> 4;
        let mut s = St::of(r);
        s.ebx = base;
        s.edi = top;
        s.ebp = l;
        let val: u8;
        if n < 1 {
            s.eax = if n < 1 { n as u32 } else { 1 };
            val = 1;
        } else {
            s.esi = 0xFFFF_FFFF;
            s.eax = 0xFFFF_FFFF;
            s.ecx = l;
            let p = s.call(0x00CD_BE80, &im(r, a, &top3));
            if p != 0 && rd(p as usize) == 0 {
                val = 1;
            } else {
                s.eax = 0xFFFF_FFFF;
                s.ecx = l;
                let p = s.call(0x00CD_BE80, &im(r, a, &top3));
                if p != 0 {
                    s.ecx = rd(p as usize);
                }
                val = lua_truthy(p) as u8;
            }
        }
        let g = rd(0x0252_9DFC);
        s.edx = g;
        wb(0x00E8_7BE3, val);
        if g != 0 {
            let e = g & 0x1FFF;
            if (e as i32) < 0x3C {
                let c = (e << 4).wrapping_sub(e);
                let idx = c.wrapping_mul(4);
                let m = rd(idx.wrapping_add(0x029E_6C48) as usize);
                s.ecx = idx.wrapping_add(0x029E_6C28);
                if m == g {
                    s.eax = 4;
                    s.call(0x0079_D1B0, &im(r, a, &top3));
                } else {
                    s.ecx = idx.wrapping_add(0x029E_6C28);
                }
            }
        }
        s.eax = 0;
        fin(r, &s);
    }
}

unsafe fn e_a300d0(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let mut s = St::of(r);
        s.ebp = r.esp.wrapping_sub(4);
        s.edi = l;
        let mut n = (rd(l as usize + 8).wrapping_sub(rd(l as usize + 0xC)) as i32) >> 4;
        if n >= 2 {
            n = 2;
        }
        s.esi = n as u32;
        s.eax = (n as u32).wrapping_neg();
        s.ecx = l;
        let ebx = s.call(0x00CD_CA80, &im(r, a, &[]));
        s.ebx = ebx;
        s.eax = 1u32.wrapping_sub(n as u32);
        s.ecx = l;
        call_pair(LUA_TONUMBER, FTOL2, &mut s);
        s.esi = s.eax;
        s.eax = ebx;
        let p = s.call(0x00A5_2CD0, &im(r, a, &[]));
        let mut ok = false;
        if p != 0 {
            s.ecx = rd(p as usize + 0x44);
            s.edx = s.esi;
            let q = s.call(0x00AA_73C0, &im(r, a, &[]));
            s.ebx = q;
            if q != 0 {
                s.esi = rd(q as usize + 0x44);
                let w = s.call(0x00B0_7A30, &im(r, a, &[]));
                if !(w != 0 && rd(w as usize + 4) == 1) {
                    let w = s.call(0x00B0_7A30, &im(r, a, &[]));
                    if !(w != 0 && rd(w as usize + 4) == 2) {
                        ok = true;
                    }
                }
            }
        }
        if ok {
            s.edx = s.ebx;
            let v = s.call(0x00A6_1C60, &im(r, a, &[]));
            if v != 0 {
                s.esi = l;
                s.call(0x00CD_CAF0, &im(r, a, &[v]));
                s.eax = 1;
                fin(r, &s);
                return;
            }
            let t = rd(l as usize + 8);
            wd(t as usize, 0);
            wd(l as usize + 8, rd(l as usize + 8).wrapping_add(0x10));
            s.eax = 1;
            fin(r, &s);
            return;
        }
        s.ecx = rd(l as usize + 8);
        wd(s.ecx as usize, 0);
        wd(l as usize + 8, rd(l as usize + 8).wrapping_add(0x10));
        s.eax = 1;
        fin(r, &s);
    }
}

unsafe fn e_a2d900(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let (ebx0, esi0, edi0, ecx0) = (r.ebx, r.esi, r.edi, r.ecx);
        let top4 = [edi0, esi0, ebx0, ecx0];
        let mut s = St::of(r);
        s.esi = l;
        let mut n = (rd(l as usize + 8).wrapping_sub(rd(l as usize + 0xC)) as i32) >> 4;
        if n >= 2 {
            n = 2;
        }
        s.edi = n as u32;
        s.eax = (n as u32).wrapping_neg();
        s.ecx = l;
        let ebx = s.call(0x00CD_CA80, &im(r, a, &top4));
        s.ebx = ebx;
        let m = 1i32.wrapping_sub(n);
        s.eax = m as u32;
        let ptr: u32;
        let mut done = false;
        let mut p = 0u32;
        if m > 0 {
            let q = ((m as u32) << 4).wrapping_add(rd(l as usize + 0xC)).wrapping_sub(0x10);
            s.ecx = rd(l as usize + 0xC);
            if q < rd(l as usize + 8) {
                p = q;
            } else {
                done = true;
            }
        } else {
            s.ecx = l;
            p = s.call(0x00CD_BE80, &im(r, a, &top4));
        }
        if done {
            ptr = 0;
        } else {
            ptr = p;
        }
        let truthy = lua_truthy(ptr);
        let dl = truthy as u8;
        s.eax = truthy as u32;
        s.edx = (s.edx & !0xFF) | dl as u32;
        wb(a as usize, dl);
        if ebx != 0 {
            s.eax = ebx;
            let w = s.call(0x00A2_75F0, &im(r, a, &top4));
            let mut obj: u32;
            if (w as i32) > 0 {
                obj = s.call(0x00A2_7660, &im(r, a, &[w, edi0, esi0, ebx0, ecx0]));
            } else {
                s.eax = ebx;
                let q = s.call(0x00A6_18A0, &im(r, a, &top4));
                if q == 0 {
                    s.eax = 0;
                    s.ecx = ecx0;
                    fin(r, &s);
                    return;
                }
                let vt = rd(q as usize);
                let f = rd(vt as usize + 0x34);
                s.edx = vt;
                s.ecx = q;
                s.eax = f;
                obj = s.call(f as usize, &im(r, a, &top4));
            }
            s.esi = obj;
            s.eax = obj;
            if obj != 0 && rb(0x0140_BB83) == 0 {
                let c = rd(a as usize);
                s.ecx = c;
                s.call(0x009D_3080, &im(r, a, &[obj, c, edi0, esi0, ebx0, ecx0]));
                s.call(0x009D_31D0, &im(r, a, &[obj, 0, edi0, esi0, ebx0, ecx0]));
            }
            obj = 0;
            let _ = obj;
        }
        s.eax = 0;
        s.ecx = ecx0;
        fin(r, &s);
    }
}

unsafe fn e_a3be80(r: &mut Pushad, a: *const u32) {
    unsafe {
        let l = arg(a, 0);
        let (ebx0, esi0, edi0, ecx0) = (r.ebx, r.esi, r.edi, r.ecx);
        let top4 = [edi0, esi0, ebx0, ecx0];
        let mut s = St::of(r);
        s.esi = l;
        let mut n = (rd(l as usize + 8).wrapping_sub(rd(l as usize + 0xC)) as i32) >> 4;
        if n >= 2 {
            n = 2;
        }
        s.edi = n as u32;
        s.eax = (n as u32).wrapping_neg();
        s.ecx = l;
        let ebx = s.call(0x00CD_CA80, &im(r, a, &top4));
        s.ebx = ebx;
        let m = 1i32.wrapping_sub(n);
        s.eax = m as u32;
        let ptr: u32;
        let mut done = false;
        let mut p = 0u32;
        if m > 0 {
            let q = ((m as u32) << 4).wrapping_add(rd(l as usize + 0xC)).wrapping_sub(0x10);
            s.ecx = rd(l as usize + 0xC);
            if q < rd(l as usize + 8) {
                p = q;
            } else {
                done = true;
            }
        } else {
            s.ecx = l;
            p = s.call(0x00CD_BE80, &im(r, a, &top4));
        }
        if done {
            ptr = 0;
        } else {
            ptr = p;
        }
        let truthy = lua_truthy(ptr);
        let dl = truthy as u8;
        s.eax = truthy as u32;
        s.edx = (s.edx & !0xFF) | dl as u32;
        wb(a as usize, dl);
        if ebx != 0 {
            s.eax = ebx;
            let w = s.call(0x00A2_75F0, &im(r, a, &top4));
            let mut obj: u32;
            if (w as i32) > 0 {
                obj = s.call(0x00A2_7660, &im(r, a, &[w, edi0, esi0, ebx0, ecx0]));
            } else {
                s.eax = ebx;
                let q = s.call(0x00A6_18A0, &im(r, a, &top4));
                if q == 0 {
                    s.eax = 0;
                    s.ecx = ecx0;
                    fin(r, &s);
                    return;
                }
                let vt = rd(q as usize);
                let f = rd(vt as usize + 0x34);
                s.edx = vt;
                s.ecx = q;
                s.eax = f;
                obj = s.call(f as usize, &im(r, a, &top4));
            }
            s.esi = obj;
            s.eax = obj;
            if obj != 0 {
                let e = obj.wrapping_add(0xF8);
                s.esi = e;
                s.eax = obj;
                s.call(0x0044_24A0, &im(r, a, &[e, 1, edi0, esi0, ebx0, ecx0]));
                let c = rd(a as usize);
                s.ecx = c;
                s.call(0x0044_25E0, &im(r, a, &[e, c, edi0, esi0, ebx0, ecx0]));
            }
            obj = 0;
            let _ = obj;
        }
        s.eax = 0;
        s.ecx = ecx0;
        fin(r, &s);
    }
}

const B_545CE0: [u8; 57] = [
    0x8B, 0x01, 0x2B, 0x44, 0x24, 0x04, 0x99, 0x85, 0xD2, 0x7C, 0x12, 0x7F, 0x07, 0x3D, 0x00, 0x94,
    0x35, 0x77, 0x76, 0x09, 0xC7, 0x01, 0x00, 0x94, 0x35, 0x77, 0xC2, 0x04, 0x00, 0x83, 0xFA, 0xFF,
    0x7F, 0x12, 0x7C, 0x07, 0x3D, 0x00, 0x6C, 0xCA, 0x88, 0x73, 0x09, 0xC7, 0x01, 0x00, 0x6C, 0xCA,
    0x88, 0xC2, 0x04, 0x00, 0x89, 0x01, 0xC2, 0x04, 0x00,
];
const B_6E1260: [u8; 21] = [
    0x3D, 0xFF, 0x00, 0x00, 0x00, 0x77, 0x0B, 0x8D, 0x04, 0x40, 0x8B, 0x04, 0xC5, 0x80, 0x16, 0x84,
    0x02, 0xC3, 0x33, 0xC0, 0xC3,
];
const B_6E1280: [u8; 21] = [
    0x3D, 0xFF, 0x00, 0x00, 0x00, 0x77, 0x0B, 0x8D, 0x04, 0x80, 0x8B, 0x04, 0x85, 0x80, 0x2E, 0x84,
    0x02, 0xC3, 0x33, 0xC0, 0xC3,
];
const B_7D69E0: [u8; 27] = [
    0x83, 0x3D, 0xC0, 0x89, 0x52, 0x02, 0x00, 0x75, 0x0C, 0x83, 0x3D, 0xC8, 0x89, 0x52, 0x02, 0x00,
    0x7F, 0x03, 0x33, 0xC0, 0xC3, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3,
];
const B_BD5570: [u8; 18] = [
    0x8B, 0x48, 0x14, 0x8B, 0x11, 0x8B, 0x4C, 0x24, 0x04, 0x89, 0x11, 0x83, 0x40, 0x14, 0x04, 0xC2,
    0x04, 0x00,
];
const B_BD55B0: [u8; 18] = [
    0x8B, 0x48, 0x14, 0x8B, 0x11, 0x8B, 0x4C, 0x24, 0x04, 0x89, 0x11, 0x83, 0x40, 0x14, 0x04, 0xC2,
    0x04, 0x00,
];
const B_BD55D0: [u8; 18] = [
    0x8B, 0x48, 0x14, 0x8B, 0x11, 0x8B, 0x4C, 0x24, 0x04, 0x89, 0x11, 0x83, 0x40, 0x14, 0x04, 0xC2,
    0x04, 0x00,
];
const B_BD55F0: [u8; 18] = [
    0x8B, 0x48, 0x14, 0x8B, 0x11, 0x8B, 0x4C, 0x24, 0x04, 0x89, 0x11, 0x83, 0x40, 0x14, 0x04, 0xC2,
    0x04, 0x00,
];
const B_BD5610: [u8; 18] = [
    0x8B, 0x48, 0x14, 0x8B, 0x11, 0x8B, 0x4C, 0x24, 0x04, 0x89, 0x11, 0x83, 0x40, 0x14, 0x04, 0xC2,
    0x04, 0x00,
];
const B_BD5630: [u8; 18] = [
    0x8B, 0x48, 0x14, 0x8B, 0x11, 0x8B, 0x4C, 0x24, 0x04, 0x89, 0x11, 0x83, 0x40, 0x14, 0x04, 0xC2,
    0x04, 0x00,
];
const B_BD5650: [u8; 32] = [
    0x8B, 0x48, 0x14, 0x56, 0x8B, 0x31, 0x89, 0x32, 0x8B, 0x71, 0x04, 0x89, 0x72, 0x04, 0x8B, 0x71,
    0x08, 0x89, 0x72, 0x08, 0x8B, 0x49, 0x0C, 0x89, 0x4A, 0x0C, 0x83, 0x40, 0x14, 0x10, 0x5E, 0xC3,
];
const B_D22F60: [u8; 30] = [
    0xE8, 0x2B, 0xF8, 0xFF, 0xFF, 0xD9, 0x80, 0x10, 0x17, 0x00, 0x00, 0x8B, 0x4C, 0x24, 0x04, 0x8B,
    0x54, 0x24, 0x08, 0xD9, 0x19, 0xD9, 0x80, 0x14, 0x17, 0x00, 0x00, 0xD9, 0x1A, 0xC3,
];
const B_9EE5C0: [u8; 41] = [
    0xD9, 0xEE, 0x83, 0xEC, 0x10, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x40, 0x08, 0xD9, 0x5C, 0x24, 0x08,
    0xD9, 0x40, 0x04, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x00, 0x8B, 0x44, 0x24, 0x14, 0xD9, 0x1C, 0x24,
    0x50, 0xE8, 0x3A, 0x00, 0x00, 0x00, 0xC2, 0x04, 0x00,
];
const B_7C1A70: [u8; 30] = [
    0x85, 0xC0, 0x7C, 0x17, 0x3B, 0x05, 0xD8, 0x88, 0x52, 0x02, 0x7D, 0x0F, 0x8B, 0xC8, 0xC1, 0xE1,
    0x04, 0x2B, 0xC8, 0x8D, 0x04, 0xCD, 0xD0, 0x8C, 0x9E, 0x02, 0xC3, 0x33, 0xC0, 0xC3,
];
const B_7C5890: [u8; 62] = [
    0x3D, 0xD0, 0x8C, 0x9E, 0x02, 0x72, 0x33, 0x8B, 0x0D, 0xD8, 0x88, 0x52, 0x02, 0x8B, 0xD1, 0xC1,
    0xE2, 0x04, 0x2B, 0xD1, 0x8D, 0x0C, 0xD5, 0xD0, 0x8C, 0x9E, 0x02, 0x3B, 0xC1, 0x73, 0x1B, 0x2D,
    0xD0, 0x8C, 0x9E, 0x02, 0x8B, 0xC8, 0xB8, 0x89, 0x88, 0x88, 0x88, 0xF7, 0xE9, 0x03, 0xD1, 0xC1,
    0xFA, 0x06, 0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0xC3, 0x83, 0xC8, 0xFF, 0xC3,
];
const B_7D5510: [u8; 87] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x55, 0x56, 0x33, 0xF6, 0x33, 0xED, 0x39, 0x35, 0xE0, 0x89, 0x52,
    0x02, 0x76, 0x3E, 0x57, 0x33, 0xFF, 0xA1, 0xDC, 0x89, 0x52, 0x02, 0x8B, 0x0C, 0x07, 0x53, 0x51,
    0xE8, 0xFB, 0x3A, 0x4C, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x15, 0x83, 0xC6, 0x01, 0x83,
    0xC7, 0x0C, 0x3B, 0x35, 0xE0, 0x89, 0x52, 0x02, 0x72, 0xDC, 0x5F, 0x5E, 0x8B, 0xC5, 0x5D, 0x5B,
    0xC3, 0xA1, 0xDC, 0x89, 0x52, 0x02, 0x5F, 0x8D, 0x14, 0x76, 0x5E, 0x5D, 0x8D, 0x04, 0x90, 0x5B,
    0xC3, 0x5E, 0x8B, 0xC5, 0x5D, 0x5B, 0xC3,
];
const B_7BA5C0: [u8; 76] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x33, 0xF6, 0x39, 0x35, 0xC4, 0x88, 0x52, 0x02, 0x57, 0x7E,
    0x26, 0x33, 0xFF, 0xA1, 0xC0, 0x88, 0x52, 0x02, 0x8B, 0x0C, 0x07, 0x53, 0x51, 0xE8, 0x4E, 0xEA,
    0x4D, 0x00, 0x83, 0xC4, 0x08, 0x85, 0xC0, 0x74, 0x14, 0x83, 0xC6, 0x01, 0x83, 0xC7, 0x58, 0x3B,
    0x35, 0xC4, 0x88, 0x52, 0x02, 0x7C, 0xDC, 0x5F, 0x5E, 0x33, 0xC0, 0x5B, 0xC3, 0x8B, 0xC6, 0x6B,
    0xC0, 0x58, 0x03, 0x05, 0xC0, 0x88, 0x52, 0x02, 0x5F, 0x5E, 0x5B, 0xC3,
];
const B_7AEB60: [u8; 80] = [
    0xA1, 0xF8, 0x9B, 0xF9, 0x01, 0x53, 0x55, 0x8B, 0x2D, 0xF4, 0x1B, 0xF9, 0x01, 0x56, 0x33, 0xDB,
    0x85, 0xED, 0x57, 0x7E, 0x34, 0x8D, 0x70, 0x08, 0x8B, 0x16, 0x8B, 0x46, 0xFC, 0x33, 0xC9, 0x85,
    0xD2, 0x7E, 0x1C, 0x8B, 0x7C, 0x24, 0x14, 0x8B, 0x3F, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00,
    0x39, 0x78, 0x24, 0x74, 0x16, 0x83, 0xC1, 0x01, 0x83, 0xC0, 0x2C, 0x3B, 0xCA, 0x7C, 0xF1, 0x83,
    0xC3, 0x01, 0x83, 0xC6, 0x0C, 0x3B, 0xDD, 0x7C, 0xCF, 0x33, 0xC0, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3,
];
const B_7ECB80: [u8; 112] = [
    0x8B, 0x4C, 0x24, 0x04, 0x8B, 0x51, 0x08, 0x56, 0x8B, 0x71, 0x0C, 0x8B, 0xC2, 0x2B, 0xC6, 0xC1,
    0xF8, 0x04, 0x83, 0xF8, 0x01, 0x7C, 0x05, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xF7, 0xD8, 0x85, 0xC0,
    0x7E, 0x2D, 0xC1, 0xE0, 0x04, 0x8D, 0x44, 0x30, 0xF0, 0x3B, 0xC2, 0x72, 0x27, 0x33, 0xC9, 0xA1,
    0xD4, 0x03, 0x17, 0x02, 0x85, 0xC9, 0x0F, 0x95, 0xC1, 0xC0, 0xE1, 0x05, 0x32, 0x88, 0x63, 0x11,
    0x00, 0x00, 0x5E, 0x80, 0xE1, 0x20, 0x30, 0x88, 0x63, 0x11, 0x00, 0x00, 0x33, 0xC0, 0xC3, 0xE8,
    0xAC, 0xF2, 0x4E, 0x00, 0x85, 0xC0, 0x74, 0xD5, 0x8B, 0x08, 0x85, 0xC9, 0x74, 0xCF, 0x83, 0xF9,
    0x01, 0x75, 0x06, 0x83, 0x78, 0x08, 0x00, 0x74, 0xC4, 0xB9, 0x01, 0x00, 0x00, 0x00, 0xEB, 0xBF,
];
const B_7ED7B0: [u8; 141] = [
    0x56, 0x8B, 0x35, 0xD4, 0x03, 0x17, 0x02, 0x85, 0xF6, 0x74, 0x63, 0x8B, 0x46, 0x44, 0x85, 0xC0,
    0x74, 0x5C, 0x8B, 0x0D, 0x9C, 0xCE, 0xEB, 0x00, 0x85, 0xC9, 0x74, 0x14, 0x3B, 0x41, 0x44, 0x75,
    0x0F, 0xA1, 0xA0, 0xCE, 0xEB, 0x00, 0x83, 0xF8, 0x07, 0x74, 0x05, 0x83, 0xF8, 0x08, 0x75, 0x3E,
    0x8B, 0xC6, 0xE8, 0xF9, 0xBA, 0x1C, 0x00, 0x84, 0xC0, 0x75, 0x33, 0x8B, 0x8E, 0x74, 0x0D, 0x00,
    0x00, 0xE8, 0xFA, 0x50, 0x2F, 0x00, 0x85, 0xC0, 0x0F, 0x95, 0xC0, 0x84, 0xC0, 0x74, 0x1F, 0x8B,
    0x44, 0x24, 0x08, 0x8B, 0x48, 0x08, 0xC7, 0x41, 0x08, 0x01, 0x00, 0x00, 0x00, 0xC7, 0x01, 0x01,
    0x00, 0x00, 0x00, 0x83, 0x40, 0x08, 0x10, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0xC3, 0x8B, 0x44,
    0x24, 0x08, 0x8B, 0x48, 0x08, 0xC7, 0x41, 0x08, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x01, 0x01, 0x00,
    0x00, 0x00, 0x83, 0x40, 0x08, 0x10, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5E, 0xC3,
];
const B_D755F0: [u8; 42] = [
    0x81, 0x3D, 0xE0, 0xD8, 0x2F, 0x02, 0xB5, 0x00, 0x00, 0x00, 0x75, 0x03, 0x32, 0xC0, 0xC3, 0x80,
    0x3D, 0xA3, 0xA2, 0x52, 0x02, 0x00, 0x74, 0x0F, 0x80, 0x3D, 0xEC, 0xA2, 0x52, 0x02, 0x00, 0x74,
    0x06, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3, 0x33, 0xC0, 0xC3,
];
const B_52E480: [u8; 41] = [
    0x68, 0xEC, 0x73, 0x52, 0x02, 0xFF, 0x15, 0xA4, 0x80, 0xDB, 0x00, 0x3D, 0x00, 0x08, 0x00, 0x00,
    0x77, 0x0C, 0x8B, 0x4C, 0x24, 0x04, 0x89, 0x0C, 0x85, 0x2C, 0x6C, 0x40, 0x01, 0xC3, 0xC7, 0x05,
    0xEC, 0x73, 0x52, 0x02, 0x00, 0x08, 0x00, 0x00, 0xC3,
];
const B_4C9900: [u8; 82] = [
    0x57, 0x8B, 0x3D, 0xD0, 0x89, 0x52, 0x02, 0x32, 0xD2, 0x85, 0xFF, 0x74, 0x43, 0x8B, 0x47, 0x04,
    0x56, 0x33, 0xF6, 0x39, 0x77, 0x08, 0x7E, 0x2A, 0x53, 0x8B, 0x5C, 0x24, 0x10, 0x8D, 0x49, 0x00,
    0x39, 0x18, 0x0F, 0x94, 0xC1, 0x84, 0xD2, 0x75, 0x04, 0x84, 0xC9, 0x74, 0x02, 0xB2, 0x01, 0x88,
    0x48, 0x14, 0x83, 0xC6, 0x01, 0x83, 0xC0, 0x50, 0x3B, 0x77, 0x08, 0x7C, 0xE3, 0x84, 0xD2, 0x5B,
    0x75, 0x0D, 0x83, 0x7F, 0x08, 0x00, 0x7E, 0x07, 0x8B, 0x47, 0x04, 0xC6, 0x40, 0x14, 0x01, 0x5E,
    0x5F, 0xC3,
];
const B_4C99D0: [u8; 141] = [
    0x56, 0x8B, 0xF0, 0x81, 0xEE, 0x98, 0x21, 0x65, 0x02, 0xC1, 0xFE, 0x04, 0x80, 0x7C, 0x24, 0x08,
    0x01, 0x57, 0x75, 0x37, 0x8B, 0x78, 0x0C, 0xA0, 0x9C, 0x29, 0x65, 0x02, 0x3C, 0x01, 0x74, 0x2B,
    0x8B, 0x15, 0x98, 0x29, 0x65, 0x02, 0x8B, 0x42, 0x04, 0xB9, 0x98, 0x29, 0x65, 0x02, 0xFF, 0xD0,
    0x84, 0xC0, 0x74, 0x17, 0x83, 0xFF, 0xFF, 0x75, 0x06, 0x8B, 0x3D, 0xE0, 0x29, 0x65, 0x02, 0x89,
    0x3D, 0xDC, 0x29, 0x65, 0x02, 0x89, 0x3D, 0xE0, 0x29, 0x65, 0x02, 0x85, 0xF6, 0x7C, 0x3B, 0xA1,
    0x44, 0x6D, 0x52, 0x02, 0x3B, 0xF0, 0x7D, 0x32, 0x83, 0xE8, 0x01, 0x3B, 0xF0, 0xA3, 0x44, 0x6D,
    0x52, 0x02, 0x7D, 0x26, 0x8B, 0xFE, 0xC1, 0xE7, 0x04, 0x81, 0xC7, 0x98, 0x21, 0x65, 0x02, 0x90,
    0x6A, 0x10, 0x57, 0x57, 0xE8, 0x17, 0xC6, 0x7C, 0x00, 0x83, 0xC6, 0x01, 0x83, 0xC4, 0x0C, 0x83,
    0xC7, 0x10, 0x3B, 0x35, 0x44, 0x6D, 0x52, 0x02, 0x7C, 0xE6, 0x5F, 0x5E, 0xC3,
];
const B_6BBC20: [u8; 67] = [
    0x85, 0xC0, 0x75, 0x05, 0x32, 0xC0, 0xC2, 0x04, 0x00, 0x57, 0xBF, 0x00, 0xC4, 0xE0, 0x00, 0xE8,
    0xAC, 0x02, 0x54, 0x00, 0x85, 0xC0, 0x75, 0x14, 0x8B, 0xF8, 0xE8, 0xF1, 0x5A, 0x4B, 0x00, 0x8B,
    0x4C, 0x24, 0x08, 0x89, 0x41, 0x08, 0xB0, 0x01, 0x5F, 0xC2, 0x04, 0x00, 0x8B, 0x40, 0x0C, 0x8B,
    0xF8, 0xE8, 0xDA, 0x5A, 0x4B, 0x00, 0x8B, 0x4C, 0x24, 0x08, 0x89, 0x41, 0x08, 0xB0, 0x01, 0x5F,
    0xC2, 0x04, 0x00,
];
const B_6BB970: [u8; 54] = [
    0x51, 0x85, 0xC0, 0x75, 0x06, 0x32, 0xC0, 0x59, 0xC2, 0x04, 0x00, 0x56, 0x50, 0xB9, 0x2C, 0xD1,
    0xDE, 0x00, 0x8D, 0x74, 0x24, 0x08, 0xE8, 0x45, 0x8E, 0x4B, 0x00, 0xDB, 0x44, 0x24, 0x08, 0x8B,
    0x44, 0x24, 0x10, 0x83, 0xC4, 0x04, 0xDC, 0x35, 0x90, 0xC1, 0xE5, 0x00, 0x5E, 0xD9, 0x58, 0x08,
    0xB0, 0x01, 0x59, 0xC2, 0x04, 0x00,
];
const B_6BB9B0: [u8; 91] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x8B, 0xF0, 0x85, 0xF6, 0x75, 0x07, 0x5E, 0x32, 0xC0, 0x5B,
    0xC2, 0x04, 0x00, 0x57, 0xBF, 0xF8, 0x7E, 0xDD, 0x00, 0xE8, 0x12, 0x05, 0x54, 0x00, 0x85, 0xC0,
    0x74, 0x03, 0x8B, 0x40, 0x0C, 0x8B, 0xF8, 0xE8, 0xE4, 0x38, 0x32, 0x00, 0x83, 0xF8, 0xFF, 0x89,
    0x43, 0x08, 0x5F, 0x74, 0xD7, 0x56, 0xB9, 0x2C, 0xD1, 0xDE, 0x00, 0x8D, 0x74, 0x24, 0x10, 0xE8,
    0xDC, 0x8D, 0x4B, 0x00, 0xDB, 0x44, 0x24, 0x10, 0x83, 0xC4, 0x04, 0x5E, 0xDC, 0x35, 0x90, 0xC1,
    0xE5, 0x00, 0xB0, 0x01, 0xD9, 0x5B, 0x0C, 0x5B, 0xC2, 0x04, 0x00,
];
const B_4B4590: [u8; 86] = [
    0x51, 0xD9, 0x05, 0x00, 0x2B, 0x61, 0x02, 0xD9, 0x05, 0x04, 0x2B, 0x61, 0x02, 0xD9, 0xC0, 0xDE,
    0xEA, 0xD9, 0x05, 0x08, 0x2B, 0x61, 0x02, 0xDE, 0xCA, 0xDE, 0xC1, 0xD9, 0x1C, 0x24, 0xD9, 0x04,
    0x24, 0xD9, 0xE8, 0xDC, 0xE9, 0xD9, 0x05, 0x10, 0x2B, 0x61, 0x02, 0xDE, 0xCA, 0xDE, 0xC1, 0xD9,
    0x1C, 0x24, 0xD9, 0x04, 0x24, 0xD8, 0x1D, 0xC0, 0x32, 0xDD, 0x00, 0xDF, 0xE0, 0xF6, 0xC4, 0x41,
    0x74, 0x0D, 0x80, 0x3D, 0x0C, 0x2B, 0x61, 0x02, 0x00, 0x74, 0x04, 0x33, 0xC0, 0x59, 0xC3, 0xB8,
    0x01, 0x00, 0x00, 0x00, 0x59, 0xC3,
];
const B_4B4DA0: [u8; 143] = [
    0xD9, 0x05, 0x50, 0x2A, 0x61, 0x02, 0x8B, 0x54, 0x24, 0x04, 0xD9, 0x05, 0x54, 0x2A, 0x61, 0x02,
    0xD9, 0xC0, 0xDE, 0xEA, 0xD9, 0x05, 0x58, 0x2A, 0x61, 0x02, 0xDE, 0xCA, 0xDE, 0xC1, 0xD9, 0x5C,
    0x24, 0x04, 0xD9, 0x44, 0x24, 0x04, 0xD8, 0x22, 0xD8, 0x0D, 0x60, 0x2A, 0x61, 0x02, 0xD8, 0x02,
    0xD9, 0x1A, 0xD9, 0x05, 0x68, 0x2A, 0x61, 0x02, 0xD9, 0x05, 0x6C, 0x2A, 0x61, 0x02, 0xD9, 0xC0,
    0xDE, 0xEA, 0xD9, 0x05, 0x70, 0x2A, 0x61, 0x02, 0xDE, 0xCA, 0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x04,
    0xD9, 0x44, 0x24, 0x04, 0xD8, 0x21, 0xD8, 0x0D, 0x78, 0x2A, 0x61, 0x02, 0xD8, 0x01, 0xD9, 0x19,
    0xD9, 0x05, 0x80, 0x2A, 0x61, 0x02, 0xD9, 0x05, 0x84, 0x2A, 0x61, 0x02, 0xD9, 0xC0, 0xDE, 0xEA,
    0xD9, 0x05, 0x88, 0x2A, 0x61, 0x02, 0xDE, 0xCA, 0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44,
    0x24, 0x04, 0xD8, 0x20, 0xD8, 0x0D, 0x90, 0x2A, 0x61, 0x02, 0xD8, 0x00, 0xD9, 0x18, 0xC3,
];
const B_4B51F0: [u8; 215] = [
    0x83, 0xEC, 0x18, 0x8B, 0x4C, 0x24, 0x1C, 0xD9, 0x01, 0xD8, 0x61, 0x0C, 0xD9, 0x1C, 0x24, 0xD9,
    0x41, 0x04, 0xD8, 0x61, 0x10, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x41, 0x08, 0xD8, 0x61, 0x14, 0xD9,
    0x5C, 0x24, 0x08, 0xD9, 0x41, 0x18, 0xD9, 0x5C, 0x24, 0x1C, 0xD9, 0x04, 0x24, 0xD9, 0x44, 0x24,
    0x1C, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x04, 0xD8,
    0xC9, 0xD9, 0x5C, 0x24, 0x10, 0xD8, 0x4C, 0x24, 0x08, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x41, 0x0C,
    0xD8, 0x44, 0x24, 0x0C, 0xD9, 0x1C, 0x24, 0xD9, 0x41, 0x10, 0xD8, 0x44, 0x24, 0x10, 0xD9, 0x5C,
    0x24, 0x04, 0xD9, 0x41, 0x14, 0xD8, 0x44, 0x24, 0x14, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x04, 0x24,
    0xD8, 0x22, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x04, 0xD8, 0x62, 0x04, 0xD9, 0x5C, 0x24,
    0x10, 0xD9, 0x44, 0x24, 0x08, 0xD8, 0x62, 0x08, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x41, 0x20, 0xD9,
    0x5C, 0x24, 0x1C, 0xD9, 0x44, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x1C, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9,
    0xC9, 0xD9, 0x1C, 0x24, 0xD9, 0x44, 0x24, 0x10, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x04, 0xD8, 0x4C,
    0x24, 0x14, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x02, 0xD8, 0x04, 0x24, 0xD9, 0x18, 0xD9, 0x42, 0x04,
    0xD8, 0x44, 0x24, 0x04, 0xD9, 0x58, 0x04, 0xD9, 0x44, 0x24, 0x08, 0xD8, 0x42, 0x08, 0xD9, 0x58,
    0x08, 0x83, 0xC4, 0x18, 0xC2, 0x04, 0x00,
];
const B_6BBA10: [u8; 91] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x8B, 0xF0, 0x85, 0xF6, 0x75, 0x07, 0x5E, 0x32, 0xC0, 0x5B,
    0xC2, 0x04, 0x00, 0x57, 0xBF, 0x0C, 0x11, 0xDF, 0x00, 0xE8, 0xB2, 0x04, 0x54, 0x00, 0x85, 0xC0,
    0x74, 0x03, 0x8B, 0x40, 0x0C, 0x8B, 0xF8, 0xE8, 0xA4, 0x3B, 0xEA, 0xFF, 0x83, 0xF8, 0xFF, 0x89,
    0x43, 0x08, 0x5F, 0x74, 0xD7, 0x56, 0xB9, 0x2C, 0xD1, 0xDE, 0x00, 0x8D, 0x74, 0x24, 0x10, 0xE8,
    0x7C, 0x8D, 0x4B, 0x00, 0xDB, 0x44, 0x24, 0x10, 0x83, 0xC4, 0x04, 0x5E, 0xDC, 0x35, 0x90, 0xC1,
    0xE5, 0x00, 0xB0, 0x01, 0xD9, 0x5B, 0x0C, 0x5B, 0xC2, 0x04, 0x00,
];
const B_6BBAD0: [u8; 76] = [
    0x51, 0x85, 0xC0, 0x75, 0x06, 0x32, 0xC0, 0x59, 0xC2, 0x04, 0x00, 0x57, 0xBF, 0x04, 0x58, 0xDC,
    0x00, 0xE8, 0xFA, 0x03, 0x54, 0x00, 0x85, 0xC0, 0x5F, 0x75, 0x04, 0x33, 0xC9, 0xEB, 0x03, 0x8B,
    0x48, 0x0C, 0x8D, 0x04, 0x24, 0x50, 0x33, 0xC0, 0xE8, 0x33, 0x10, 0x52, 0x00, 0x8B, 0x0C, 0x24,
    0x8B, 0x54, 0x24, 0x08, 0x8D, 0x04, 0x24, 0x50, 0x89, 0x4A, 0x08, 0xE8, 0x50, 0x30, 0x0F, 0x00,
    0x83, 0xC4, 0x04, 0x85, 0xC0, 0x0F, 0x95, 0xC0, 0x59, 0xC2, 0x04, 0x00,
];
const B_6BB4D0: [u8; 83] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0x8B, 0xF0, 0x85, 0xF6, 0x75, 0x07, 0x5E, 0x32, 0xC0, 0x5B,
    0xC2, 0x04, 0x00, 0x57, 0xBF, 0xB0, 0xC3, 0xE0, 0x00, 0xE8, 0xF2, 0x09, 0x54, 0x00, 0x85, 0xC0,
    0x5F, 0x75, 0x04, 0x33, 0xC9, 0xEB, 0x03, 0x8B, 0x48, 0x0C, 0x8D, 0x44, 0x24, 0x0C, 0x50, 0x33,
    0xC0, 0xE8, 0x2A, 0x16, 0x52, 0x00, 0x8B, 0x08, 0x89, 0x4B, 0x08, 0x56, 0x8D, 0x73, 0x0C, 0xB9,
    0x7C, 0xDE, 0xDD, 0x00, 0xE8, 0xB7, 0x92, 0x4B, 0x00, 0x83, 0xC4, 0x04, 0x5E, 0xB0, 0x01, 0x5B,
    0xC2, 0x04, 0x00,
];
const B_52D600: [u8; 87] = [
    0x53, 0x8B, 0x5C, 0x24, 0x0C, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x56, 0x57, 0x8B, 0xF5, 0x8B, 0xFB,
    0xE8, 0xDB, 0x6A, 0xFF, 0xFF, 0x84, 0xC0, 0x74, 0x09, 0x8B, 0xC5, 0x8B, 0xCB, 0xE8, 0x3E, 0x00,
    0x00, 0x00, 0x8B, 0x7C, 0x24, 0x1C, 0x8B, 0xF3, 0xE8, 0xC3, 0x6A, 0xFF, 0xFF, 0x84, 0xC0, 0x74,
    0x09, 0x8B, 0xC3, 0x8B, 0xCF, 0xE8, 0x26, 0x00, 0x00, 0x00, 0x8B, 0xF5, 0x8B, 0xFB, 0xE8, 0xAD,
    0x6A, 0xFF, 0xFF, 0x84, 0xC0, 0x5F, 0x5E, 0x74, 0x0B, 0x8B, 0xC5, 0x5D, 0x8B, 0xCB, 0x5B, 0xE9,
    0x0C, 0x00, 0x00, 0x00, 0x5D, 0x5B, 0xC3,
];
const B_A3B9A0: [u8; 207] = [
    0x53, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x8B, 0x5D, 0x0C, 0x56, 0x57, 0x8B, 0x7D, 0x08, 0x8B, 0xC7,
    0x2B, 0xC3, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x01, 0x7C, 0x07, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xEB,
    0x04, 0x85, 0xC0, 0x7E, 0x7E, 0x8B, 0xF0, 0xF7, 0xDE, 0x85, 0xF6, 0x8B, 0xC6, 0x7E, 0x64, 0xC1,
    0xE0, 0x04, 0x8D, 0x44, 0x18, 0xF0, 0x3B, 0xC7, 0x72, 0x60, 0x85, 0xF6, 0x7E, 0x69, 0xC1, 0xE6,
    0x04, 0x8D, 0x44, 0x1E, 0xF0, 0x3B, 0xC7, 0x72, 0x67, 0x33, 0xC0, 0x85, 0xC0, 0x0F, 0x95, 0xC0,
    0x8B, 0x15, 0xFC, 0x9D, 0x52, 0x02, 0x85, 0xD2, 0xA2, 0xE3, 0x7B, 0xE8, 0x00, 0x74, 0x2D, 0x8B,
    0xC2, 0x25, 0xFF, 0x1F, 0x00, 0x00, 0x83, 0xF8, 0x3C, 0x7D, 0x21, 0x8B, 0xC8, 0xC1, 0xE1, 0x04,
    0x2B, 0xC8, 0x39, 0x14, 0x8D, 0x48, 0x6C, 0x9E, 0x02, 0x8D, 0x0C, 0x8D, 0x28, 0x6C, 0x9E, 0x02,
    0x75, 0x0A, 0xB8, 0x04, 0x00, 0x00, 0x00, 0xE8, 0x84, 0x17, 0xD6, 0xFF, 0x5F, 0x5E, 0x5D, 0x33,
    0xC0, 0x5B, 0xC3, 0x8B, 0xCD, 0xE8, 0x46, 0x04, 0x2A, 0x00, 0x85, 0xC0, 0x74, 0x9C, 0x83, 0x38,
    0x00, 0x75, 0x97, 0xB0, 0x01, 0xEB, 0xA9, 0x8B, 0xC6, 0x8B, 0xCD, 0xE8, 0x30, 0x04, 0x2A, 0x00,
    0x85, 0xC0, 0x74, 0x95, 0x8B, 0x08, 0x85, 0xC9, 0x74, 0x8F, 0x83, 0xF9, 0x01, 0x75, 0x06, 0x83,
    0x78, 0x08, 0x00, 0x74, 0x84, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xE9, 0x7C, 0xFF, 0xFF, 0xFF,
];
const B_A300D0: [u8; 212] = [
    0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x51, 0x53, 0x56, 0x57, 0x8B, 0x7D, 0x08, 0x8B, 0x47, 0x08,
    0x2B, 0x47, 0x0C, 0xC1, 0xF8, 0x04, 0x83, 0xF8, 0x02, 0x8B, 0xF0, 0x7C, 0x05, 0xBE, 0x02, 0x00,
    0x00, 0x00, 0x8B, 0xC6, 0xF7, 0xD8, 0x8B, 0xCF, 0xE8, 0x83, 0xC9, 0x2A, 0x00, 0x8B, 0xD8, 0xB8,
    0x01, 0x00, 0x00, 0x00, 0x2B, 0xC6, 0x8B, 0xCF, 0xE8, 0x43, 0xC1, 0x2A, 0x00, 0xE8, 0x64, 0x00,
    0x37, 0x00, 0x8B, 0xF0, 0x8B, 0xC3, 0xE8, 0xB5, 0x2B, 0x02, 0x00, 0x85, 0xC0, 0x74, 0x6C, 0x8B,
    0x48, 0x44, 0x8B, 0xD6, 0xE8, 0x97, 0x72, 0x07, 0x00, 0x8B, 0xD8, 0x85, 0xDB, 0x74, 0x5C, 0x8B,
    0x73, 0x44, 0xE8, 0xF9, 0x78, 0x0D, 0x00, 0x85, 0xC0, 0x74, 0x06, 0x83, 0x78, 0x04, 0x01, 0x74,
    0x4A, 0xE8, 0xEA, 0x78, 0x0D, 0x00, 0x85, 0xC0, 0x74, 0x06, 0x83, 0x78, 0x04, 0x02, 0x74, 0x3B,
    0x8B, 0xD3, 0xE8, 0x09, 0x1B, 0x03, 0x00, 0x85, 0xC0, 0x74, 0x17, 0x50, 0x8B, 0xF7, 0xE8, 0x8D,
    0xC9, 0x2A, 0x00, 0x83, 0xC4, 0x04, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5F, 0x5E, 0x5B, 0x8B, 0xE5,
    0x5D, 0xC3, 0x8B, 0x47, 0x08, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00, 0x83, 0x47, 0x08, 0x10, 0xB8,
    0x01, 0x00, 0x00, 0x00, 0x5F, 0x5E, 0x5B, 0x8B, 0xE5, 0x5D, 0xC3, 0x8B, 0x4F, 0x08, 0xC7, 0x01,
    0x00, 0x00, 0x00, 0x00, 0x83, 0x47, 0x08, 0x10, 0x5F, 0x5E, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5B,
    0x8B, 0xE5, 0x5D, 0xC3,
];
const B_A2D900: [u8; 201] = [
    0x51, 0x53, 0x56, 0x8B, 0x74, 0x24, 0x10, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0x57, 0xC1, 0xF8,
    0x04, 0x83, 0xF8, 0x02, 0x8B, 0xF8, 0x7C, 0x05, 0xBF, 0x02, 0x00, 0x00, 0x00, 0x8B, 0xC7, 0xF7,
    0xD8, 0x8B, 0xCE, 0xE8, 0x58, 0xF1, 0x2A, 0x00, 0x8B, 0xD8, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x2B,
    0xC7, 0x85, 0xC0, 0x7E, 0x34, 0x8B, 0x4E, 0x0C, 0xC1, 0xE0, 0x04, 0x8D, 0x44, 0x08, 0xF0, 0x3B,
    0x46, 0x08, 0x72, 0x2C, 0x33, 0xC0, 0x85, 0xC0, 0x0F, 0x95, 0xC2, 0x85, 0xDB, 0x88, 0x54, 0x24,
    0x14, 0x74, 0x6F, 0x8B, 0xC3, 0xE8, 0x96, 0x9C, 0xFF, 0xFF, 0x85, 0xC0, 0x7E, 0x2E, 0x50, 0xE8,
    0xFC, 0x9C, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0xEB, 0x37, 0x8B, 0xCE, 0xE8, 0x10, 0xE5, 0x2A, 0x00,
    0x85, 0xC0, 0x74, 0xD0, 0x8B, 0x08, 0x85, 0xC9, 0x74, 0xCA, 0x83, 0xF9, 0x01, 0x75, 0x06, 0x83,
    0x78, 0x08, 0x00, 0x74, 0xBF, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xEB, 0xBA, 0x8B, 0xC3, 0xE8, 0x0D,
    0x3F, 0x03, 0x00, 0x85, 0xC0, 0x74, 0x2B, 0x8B, 0x10, 0x8B, 0xC8, 0x8B, 0x42, 0x34, 0xFF, 0xD0,
    0x8B, 0xF0, 0x85, 0xF6, 0x74, 0x1C, 0x80, 0x3D, 0x83, 0xBB, 0x40, 0x01, 0x00, 0x75, 0x13, 0x8B,
    0x4C, 0x24, 0x14, 0x51, 0x56, 0xE8, 0xC6, 0x56, 0xFA, 0xFF, 0x6A, 0x00, 0x56, 0xE8, 0x0E, 0x58,
    0xFA, 0xFF, 0x5F, 0x5E, 0x33, 0xC0, 0x5B, 0x59, 0xC3,
];
const B_A3BE80: [u8; 196] = [
    0x51, 0x53, 0x56, 0x8B, 0x74, 0x24, 0x10, 0x8B, 0x46, 0x08, 0x2B, 0x46, 0x0C, 0x57, 0xC1, 0xF8,
    0x04, 0x83, 0xF8, 0x02, 0x8B, 0xF8, 0x7C, 0x05, 0xBF, 0x02, 0x00, 0x00, 0x00, 0x8B, 0xC7, 0xF7,
    0xD8, 0x8B, 0xCE, 0xE8, 0xD8, 0x0B, 0x2A, 0x00, 0x8B, 0xD8, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x2B,
    0xC7, 0x85, 0xC0, 0x7E, 0x34, 0x8B, 0x4E, 0x0C, 0xC1, 0xE0, 0x04, 0x8D, 0x44, 0x08, 0xF0, 0x3B,
    0x46, 0x08, 0x72, 0x2C, 0x33, 0xC0, 0x85, 0xC0, 0x0F, 0x95, 0xC2, 0x85, 0xDB, 0x88, 0x54, 0x24,
    0x14, 0x74, 0x6A, 0x8B, 0xC3, 0xE8, 0x16, 0xB7, 0xFE, 0xFF, 0x85, 0xC0, 0x7E, 0x2E, 0x50, 0xE8,
    0x7C, 0xB7, 0xFE, 0xFF, 0x83, 0xC4, 0x04, 0xEB, 0x37, 0x8B, 0xCE, 0xE8, 0x90, 0xFF, 0x29, 0x00,
    0x85, 0xC0, 0x74, 0xD0, 0x8B, 0x08, 0x85, 0xC9, 0x74, 0xCA, 0x83, 0xF9, 0x01, 0x75, 0x06, 0x83,
    0x78, 0x08, 0x00, 0x74, 0xBF, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xEB, 0xBA, 0x8B, 0xC3, 0xE8, 0x8D,
    0x59, 0x02, 0x00, 0x85, 0xC0, 0x74, 0x26, 0x8B, 0x10, 0x8B, 0xC8, 0x8B, 0x42, 0x34, 0xFF, 0xD0,
    0x85, 0xC0, 0x74, 0x19, 0x8D, 0xB0, 0xF8, 0x00, 0x00, 0x00, 0x6A, 0x01, 0x56, 0xE8, 0x6E, 0x65,
    0xA0, 0xFF, 0x8B, 0x4C, 0x24, 0x14, 0x51, 0x56, 0xE8, 0xA3, 0x66, 0xA0, 0xFF, 0x5F, 0x5E, 0x33,
    0xC0, 0x5B, 0x59, 0xC3,
];
static CNT: [AtomicU32; 38] = [const { AtomicU32::new(0) }; 38];
extern "C" fn w_545ce0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[0]);
    unsafe { e_545ce0(r, a) }
}
thunk!(t_545ce0, w_545ce0, "ret 4");
extern "C" fn w_6e1260(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[1]);
    unsafe { e_6e1260(r, a) }
}
thunk!(t_6e1260, w_6e1260, "ret");
extern "C" fn w_6e1280(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[2]);
    unsafe { e_6e1280(r, a) }
}
thunk!(t_6e1280, w_6e1280, "ret");
extern "C" fn w_7d69e0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[3]);
    unsafe { e_7d69e0(r, a) }
}
thunk!(t_7d69e0, w_7d69e0, "ret");
extern "C" fn w_bd5570(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[4]);
    unsafe { e_bd5570(r, a) }
}
thunk!(t_bd5570, w_bd5570, "ret 4");
extern "C" fn w_bd55b0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[5]);
    unsafe { e_bd55b0(r, a) }
}
thunk!(t_bd55b0, w_bd55b0, "ret 4");
extern "C" fn w_bd55d0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[6]);
    unsafe { e_bd55d0(r, a) }
}
thunk!(t_bd55d0, w_bd55d0, "ret 4");
extern "C" fn w_bd55f0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[7]);
    unsafe { e_bd55f0(r, a) }
}
thunk!(t_bd55f0, w_bd55f0, "ret 4");
extern "C" fn w_bd5610(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[8]);
    unsafe { e_bd5610(r, a) }
}
thunk!(t_bd5610, w_bd5610, "ret 4");
extern "C" fn w_bd5630(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[9]);
    unsafe { e_bd5630(r, a) }
}
thunk!(t_bd5630, w_bd5630, "ret 4");
extern "C" fn w_bd5650(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[10]);
    unsafe { e_bd5650(r, a) }
}
thunk!(t_bd5650, w_bd5650, "ret");
extern "C" fn w_d22f60(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[11]);
    unsafe { e_d22f60(r, a) }
}
thunk!(t_d22f60, w_d22f60, "ret");
extern "C" fn w_9ee5c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[12]);
    unsafe { e_9ee5c0(r, a) }
}
thunk!(t_9ee5c0, w_9ee5c0, "ret 4");
extern "C" fn w_7c1a70(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[13]);
    unsafe { e_7c1a70(r, a) }
}
thunk!(t_7c1a70, w_7c1a70, "ret");
extern "C" fn w_7c5890(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[14]);
    unsafe { e_7c5890(r, a) }
}
thunk!(t_7c5890, w_7c5890, "ret");
extern "C" fn w_7d5510(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[15]);
    unsafe { e_7d5510(r, a) }
}
thunk!(t_7d5510, w_7d5510, "ret");
extern "C" fn w_7ba5c0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[16]);
    unsafe { e_7ba5c0(r, a) }
}
thunk!(t_7ba5c0, w_7ba5c0, "ret");
extern "C" fn w_7aeb60(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[17]);
    unsafe { e_7aeb60(r, a) }
}
thunk!(t_7aeb60, w_7aeb60, "ret");
extern "C" fn w_7ecb80(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[18]);
    unsafe { e_7ecb80(r, a) }
}
thunk!(t_7ecb80, w_7ecb80, "ret");
extern "C" fn w_7ed7b0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[19]);
    unsafe { e_7ed7b0(r, a) }
}
thunk!(t_7ed7b0, w_7ed7b0, "ret");
extern "C" fn w_d755f0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[20]);
    unsafe { e_d755f0(r, a) }
}
thunk!(t_d755f0, w_d755f0, "ret");
extern "C" fn w_52e480(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[21]);
    unsafe { e_52e480(r, a) }
}
thunk!(t_52e480, w_52e480, "ret");
extern "C" fn w_4c9900(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[22]);
    unsafe { e_4c9900(r, a) }
}
thunk!(t_4c9900, w_4c9900, "ret");
extern "C" fn w_4c99d0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[23]);
    unsafe { e_4c99d0(r, a) }
}
thunk!(t_4c99d0, w_4c99d0, "ret");
extern "C" fn w_6bbc20(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[24]);
    unsafe { e_6bbc20(r, a) }
}
thunk!(t_6bbc20, w_6bbc20, "ret 4");
extern "C" fn w_6bb970(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[25]);
    unsafe { e_6bb970(r, a) }
}
thunk_f!(t_6bb970, w_6bb970, "ret 4", 4);
extern "C" fn w_6bb9b0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[26]);
    unsafe { e_6bb9b0(r, a) }
}
thunk!(t_6bb9b0, w_6bb9b0, "ret 4");
extern "C" fn w_4b4590(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[27]);
    unsafe { e_4b4590(r, a) }
}
thunk!(t_4b4590, w_4b4590, "ret");
extern "C" fn w_4b4da0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[28]);
    unsafe { e_4b4da0(r, a) }
}
thunk!(t_4b4da0, w_4b4da0, "ret");
extern "C" fn w_4b51f0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[29]);
    unsafe { e_4b51f0(r, a) }
}
thunk!(t_4b51f0, w_4b51f0, "ret 4");
extern "C" fn w_6bba10(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[30]);
    unsafe { e_6bba10(r, a) }
}
thunk!(t_6bba10, w_6bba10, "ret 4");
extern "C" fn w_6bbad0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[31]);
    unsafe { e_6bbad0(r, a) }
}
thunk_f!(t_6bbad0, w_6bbad0, "ret 4", 4);
extern "C" fn w_6bb4d0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[32]);
    unsafe { e_6bb4d0(r, a) }
}
thunk!(t_6bb4d0, w_6bb4d0, "ret 4");
extern "C" fn w_52d600(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[33]);
    unsafe { e_52d600(r, a) }
}
thunk!(t_52d600, w_52d600, "ret");
extern "C" fn w_a3b9a0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[34]);
    unsafe { e_a3b9a0(r, a) }
}
thunk!(t_a3b9a0, w_a3b9a0, "ret");
extern "C" fn w_a300d0(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[35]);
    unsafe { e_a300d0(r, a) }
}
thunk!(t_a300d0, w_a300d0, "ret");
extern "C" fn w_a2d900(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[36]);
    unsafe { e_a2d900(r, a) }
}
thunk!(t_a2d900, w_a2d900, "ret");
extern "C" fn w_a3be80(r: &mut Pushad, a: *const u32) {
    count_at(&CNT[37]);
    unsafe { e_a3be80(r, a) }
}
thunk!(t_a3be80, w_a3be80, "ret");
static PORTS: [Port; 38] = [
    Port { name: "cash_subtract_clamp_ecx", addr: 0x545ce0, body: &B_545CE0, thunk: t_545ce0, cnt: &CNT[0] },
    Port { name: "render_table_2841680_get_dword", addr: 0x6e1260, body: &B_6E1260, thunk: t_6e1260, cnt: &CNT[1] },
    Port { name: "render_table_2842e80_get_dword", addr: 0x6e1280, body: &B_6E1280, thunk: t_6e1280, cnt: &CNT[2] },
    Port { name: "pcr_pending_flags_nonzero", addr: 0x7d69e0, body: &B_7D69E0, thunk: t_7d69e0, cnt: &CNT[3] },
    Port { name: "gfx_cmd_read_u32_a", addr: 0xbd5570, body: &B_BD5570, thunk: t_bd5570, cnt: &CNT[4] },
    Port { name: "gfx_cmd_read_u32_g", addr: 0xbd55b0, body: &B_BD55B0, thunk: t_bd55b0, cnt: &CNT[5] },
    Port { name: "gfx_cmd_read_u32_f", addr: 0xbd55d0, body: &B_BD55D0, thunk: t_bd55d0, cnt: &CNT[6] },
    Port { name: "gfx_cmd_read_u32_e", addr: 0xbd55f0, body: &B_BD55F0, thunk: t_bd55f0, cnt: &CNT[7] },
    Port { name: "gfx_cmd_read_u32_d", addr: 0xbd5610, body: &B_BD5610, thunk: t_bd5610, cnt: &CNT[8] },
    Port { name: "gfx_cmd_read_u32_b", addr: 0xbd5630, body: &B_BD5630, thunk: t_bd5630, cnt: &CNT[9] },
    Port { name: "gfx_cmd_read_vec4", addr: 0xbd5650, body: &B_BD5650, thunk: t_bd5650, cnt: &CNT[10] },
    Port { name: "gfx_state_get_pair_1710_1714", addr: 0xd22f60, body: &B_D22F60, thunk: t_d22f60, cnt: &CNT[11] },
    Port { name: "normal_pack_ubyte4_from_vec3_eax", addr: 0x9ee5c0, body: &B_9EE5C0, thunk: t_9ee5c0, cnt: &CNT[12] },
    Port { name: "pcu_item_from_index_eax", addr: 0x7c1a70, body: &B_7C1A70, thunk: t_7c1a70, cnt: &CNT[13] },
    Port { name: "pcu_item_index_from_ptr", addr: 0x7c5890, body: &B_7C5890, thunk: t_7c5890, cnt: &CNT[14] },
    Port { name: "pcr_morph_find_by_name", addr: 0x7d5510, body: &B_7D5510, thunk: t_7d5510, cnt: &CNT[15] },
    Port { name: "customization_icon_find_by_name", addr: 0x7ba5c0, body: &B_7BA5C0, thunk: t_7ba5c0, cnt: &CNT[16] },
    Port { name: "music_store_find_track_by_hash", addr: 0x7aeb60, body: &B_7AEB60, thunk: t_7aeb60, cnt: &CNT[17] },
    Port { name: "luafn_lock_controller", addr: 0x7ecb80, body: &B_7ECB80, thunk: t_7ecb80, cnt: &CNT[18] },
    Port { name: "luafn_is_local_player_in_vehicle", addr: 0x7ed7b0, body: &B_7ED7B0, thunk: t_7ed7b0, cnt: &CNT[19] },
    Port { name: "gfx_fade_pass_active", addr: 0xd755f0, body: &B_D755F0, thunk: t_d755f0, cnt: &CNT[20] },
    Port { name: "world_mesh_list_push", addr: 0x52e480, body: &B_52E480, thunk: t_52e480, cnt: &CNT[21] },
    Port { name: "custom_start_lightset_select", addr: 0x4c9900, body: &B_4C9900, thunk: t_4c9900, cnt: &CNT[22] },
    Port { name: "lightset_remove", addr: 0x4c99d0, body: &B_4C99D0, thunk: t_4c99d0, cnt: &CNT[23] },
    Port { name: "unlockable_parse_weapon_class", addr: 0x6bbc20, body: &B_6BBC20, thunk: t_6bbc20, cnt: &CNT[24] },
    Port { name: "unlockable_parse_amount", addr: 0x6bb970, body: &B_6BB970, thunk: t_6bb970, cnt: &CNT[25] },
    Port { name: "unlockable_parse_source_amount", addr: 0x6bb9b0, body: &B_6BB9B0, thunk: t_6bb9b0, cnt: &CNT[26] },
    Port { name: "tod_occlusion_allowed_snapshot", addr: 0x4b4590, body: &B_4B4590, thunk: t_4b4590, cnt: &CNT[27] },
    Port { name: "tod_zone_ambient_scalars_blend", addr: 0x4b4da0, body: &B_4B4DA0, thunk: t_4b4da0, cnt: &CNT[28] },
    Port { name: "tod_zone_vec3_blend", addr: 0x4b51f0, body: &B_4B51F0, thunk: t_4b51f0, cnt: &CNT[29] },
    Port { name: "unlockable_parse_score_amount", addr: 0x6bba10, body: &B_6BBA10, thunk: t_6bba10, cnt: &CNT[30] },
    Port { name: "unlockable_parse_music_track", addr: 0x6bbad0, body: &B_6BBAD0, thunk: t_6bbad0, cnt: &CNT[31] },
    Port { name: "unlockable_parse_crib", addr: 0x6bb4d0, body: &B_6BB4D0, thunk: t_6bb4d0, cnt: &CNT[32] },
    Port { name: "render_items_median3_sort", addr: 0x52d600, body: &B_52D600, thunk: t_52d600, cnt: &CNT[33] },
    Port { name: "luafn_notoriety_restricted_zones_enable", addr: 0xa3b9a0, body: &B_A3B9A0, thunk: t_a3b9a0, cnt: &CNT[34] },
    Port { name: "luafn_get_char_in_vehicle", addr: 0xa300d0, body: &B_A300D0, thunk: t_a300d0, cnt: &CNT[35] },
    Port { name: "luafn_npc_detection_enable", addr: 0xa2d900, body: &B_A2D900, thunk: t_a2d900, cnt: &CNT[36] },
    Port { name: "luafn_npc_weapon_pickup_override", addr: 0xa3be80, body: &B_A3BE80, thunk: t_a3be80, cnt: &CNT[37] },
];

pub fn install() {
    let mut ok = 0;
    for p in PORTS.iter() {
        if replace_pinned(p.name, p.addr, p.body, p.thunk as usize) {
            ok += 1;
        }
    }
    log(&format!("port_q7: replaced {ok}/{} with Rust", PORTS.len()));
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
    format!("port_q7: {}", parts.join(", "))
}
