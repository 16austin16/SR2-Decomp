//! Port module p7: small class methods (vtable methods of the compressors, mp_bh activities, gamespy
//! modules, notoriety spawn groups, script_* objects), round 10.
//!
//! Every address is pinned to its whole original body by `replace_pinned`. Each port is Rust: the
//! thunk (pushad, XMM0-7 saved) hands the saved register block and the stack arguments to a Rust
//! function that edits the saved registers; `popad` restores them. Callees are called by address
//! with the registers the original sets up (`St` threads the register file through a call).
//! Checks: the sr2-judge (all registers, memory, callee calls).

#![allow(unused_imports, dead_code)]

use std::sync::atomic::{AtomicU32, Ordering};

use crate::portlib::*;
use crate::{detour, log};

#[inline(always)]
fn cnt(c: &AtomicU32) {
    if c.load(Ordering::Relaxed) < (1 << 24) {
        c.fetch_add(1, Ordering::Relaxed);
    }
}

#[inline(always)]
unsafe fn arg(a: *const u32, i: usize) -> u32 {
    unsafe { *a.add(i) }
}

/// The address of the original's stack slot `k` dwords below its return address.
fn slot(a: *const u32, k: usize) -> usize {
    (a as usize).wrapping_sub(4 + 4 * k)
}

/// `fld dword [bits]` (the value stays on the x87 stack as the function's result).
#[inline(always)]
unsafe fn push_st0(bits: u32) {
    unsafe {
        std::arch::asm!("fld dword ptr [{p}]", p = in(reg) &bits as *const u32, options(nostack));
    }
}

/// The seven general registers as a straight-line asm function would hold them. `call` runs a game
/// function with exactly these registers (EBX / EBP and the callee's own stack arguments included)
/// and leaves in the struct what the callee left, so a port threads the original's register flow:
/// the original passes the caller's EBX / EBP to its callees, reads the ECX / EDX a callee leaves,
/// and sees a callee's changes to registers it never saved. ESP is restored from a TEB scratch slot
/// (`fs:[0x14]`, saved and restored around the call), so the callee may pop its own arguments or
/// not. The callee sees `args` (at most 8) and zero padding above them.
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

    /// Call a game function by address (the offline test may redirect it); returns its EAX.
    #[inline(always)]
    unsafe fn call(&mut self, f: usize, args: &[u32]) -> u32 {
        unsafe { call_regs_st(f, self, args) };
        self.eax
    }

    /// Call through a function pointer read from game memory.
    #[inline(always)]
    unsafe fn calli(&mut self, f: u32, args: &[u32]) -> u32 {
        unsafe { call_regs_st(f as usize, self, args) };
        self.eax
    }
}

#[inline(never)]
unsafe fn call_regs_st(f: usize, st: &mut St, args: &[u32]) {
    let mut a8 = [0u32; 8];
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
            "mov ecx, 8",
            "2:",
            "push dword ptr [esi + ecx*4 - 4]",
            "dec ecx",
            "jnz 2b",
            "mov ebx, [ebx + 8]",
            "mov eax, [ebx]", "mov ecx, [ebx + 4]", "mov edx, [ebx + 8]",
            "mov esi, [ebx + 16]", "mov edi, [ebx + 20]", "mov ebp, [ebx + 24]", "mov ebx, [ebx + 12]",
            "call dword ptr [esp + 32]",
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


/// Frame variant of `thunk!`: `$fr` bytes below the return address are reserved for locals the
/// original passes by address.
#[allow(unused_macros)]
macro_rules! thunk_fr {
    ($name:ident, $f:ident, $ret:literal, $fr:literal) => {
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
                "lea ecx, [esp + 164 + {fr}]",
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
                fr = const $fr,
            )
        }
    };
}

/// One port: counter, Rust body (`r` = the saved registers, `a` = the stack arguments), thunk.
macro_rules! port {
    ($e:ident, $t:ident, $c:ident, $ret:literal, |$r:ident, $a:ident| $body:block) => {
        static $c: AtomicU32 = AtomicU32::new(0);
        extern "C" fn $e($r: &mut Pushad, $a: *const u32) {
            #[allow(unused_unsafe, unused_assignments)]
            unsafe {
                cnt(&$c);
                let _ = ($a, &$r);
                $body
            }
        }
        thunk!($t, $e, $ret);
    };
    ($e:ident, $t:ident, $c:ident, $ret:literal, fr $fr:literal, |$r:ident, $a:ident| $body:block) => {
        static $c: AtomicU32 = AtomicU32::new(0);
        extern "C" fn $e($r: &mut Pushad, $a: *const u32) {
            #[allow(unused_unsafe, unused_assignments)]
            unsafe {
                cnt(&$c);
                let _ = ($a, &$r);
                $body
            }
        }
        thunk_fr!($t, $e, $ret, $fr);
    };
}

struct Port {
    name: &'static str,
    addr: usize,
    body: &'static [u8],
    thunk: extern "C" fn(),
    cnt: &'static AtomicU32,
}

/// Write back the registers a `St` holds (EAX / ECX / EDX; the callee-saved ones are restored by
/// the original's own pops).
#[inline(always)]
fn out3(r: &mut Pushad, s: &St) {
    r.eax = s.eax;
    r.ecx = s.ecx;
    r.edx = s.edx;
}

const GAME_NOW: usize = 0x00E8_43AC;

/// `game_now + add`, minus the clock rollover above 0x6B49D200 (signed compare).
#[inline(always)]
unsafe fn stamp_val(add: u32) -> u32 {
    unsafe {
        let mut v = rd(GAME_NOW).wrapping_add(add);
        if (v as i32) > 0x6B49_D200 {
            v = v.wrapping_add(0x94B6_2E00);
        }
        v
    }
}

/// `push esi; push edi; edi = X; esi = Y; call helper; pop; ret` (ESI / EDI in).
unsafe fn two_const(r: &mut Pushad, f: usize, edi: u32, esi: u32) {
    unsafe {
        let mut s = St::of(r);
        s.esi = esi;
        s.edi = edi;
        s.call(f, &[]);
        out3(r, &s);
    }
}

/// What a callee sees above its own arguments in the original: `own` arguments, then the values the
/// original function had pushed (nearest first), the return address, the caller's arguments. The
/// judge compares that many stack dwords at an indirect call, whatever the callee takes.
unsafe fn tail8(a: *const u32, own: &[u32], pushed: &[u32]) -> [u32; 8] {
    unsafe {
        let mut v = [0u32; 8];
        let mut n = 0;
        for &x in own.iter().chain(pushed.iter()) {
            if n < 8 {
                v[n] = x;
                n += 1;
            }
        }
        if n < 8 {
            v[n] = rd(a as usize - 4);
            n += 1;
        }
        let mut i = 0;
        while n < 8 {
            v[n] = rd(a as usize + 4 * i);
            n += 1;
            i += 1;
        }
        v
    }
}

/// The caller's first eight stack slots, for a tail jump (the callee sees the caller's arguments).
#[inline(always)]
unsafe fn fwd(a: *const u32) -> [u32; 8] {
    unsafe { [rd(a as usize), rd(a as usize + 4), rd(a as usize + 8), rd(a as usize + 12), rd(a as usize + 16), rd(a as usize + 20), rd(a as usize + 24), rd(a as usize + 28)] }
}


/// `v` with its low byte replaced (a byte store, so rustc keeps the upper bytes).
#[inline(never)]
fn setb(v: u32, b: u8) -> u32 {
    let mut x = std::hint::black_box(v);
    unsafe { std::ptr::write_volatile(&mut x as *mut u32 as *mut u8, b) };
    x
}

/// `v` with its low word replaced.
#[inline(never)]
fn setw(v: u32, w: u16) -> u32 {
    let mut x = std::hint::black_box(v);
    unsafe { std::ptr::write_volatile(&mut x as *mut u32 as *mut u16, w) };
    x
}

#[inline(always)]
unsafe fn rw(p: usize) -> u16 {
    unsafe { (p as *const u16).read_unaligned() }
}

#[inline(always)]
unsafe fn ww(p: usize, v: u16) {
    unsafe { (p as *mut u16).write_unaligned(v) }
}

/// `St` plus an x87 slot (offset 28) a `call_out` leaves the callee's ST0 in.
#[repr(C)]
struct StX {
    st: St,
    x: [u32; 2],
}

/// Call a game function that returns on ST0; the result is popped here (read as f64).
#[inline(never)]
unsafe fn callf(s: &mut St, f: usize, args: &[u32]) -> f64 {
    let mut sx = StX { st: *s, x: [0; 2] };
    let mut a8 = [0u32; 8];
    a8[..args.len()].copy_from_slice(args);
    let block: [u32; 3] = [f as u32, a8.as_ptr() as u32, &mut sx as *mut StX as u32];
    unsafe {
        std::arch::asm!(
            "push ebx", "push esi", "push edi", "push ebp",
            "push dword ptr [eax + 8]",
            "push dword ptr fs:[0x14]",
            "mov ebx, eax",
            "mov fs:[0x14], esp",
            "push dword ptr [ebx]",
            "mov esi, [ebx + 4]",
            "mov ecx, 8",
            "2:",
            "push dword ptr [esi + ecx*4 - 4]",
            "dec ecx",
            "jnz 2b",
            "mov ebx, [ebx + 8]",
            "mov eax, [ebx]", "mov ecx, [ebx + 4]", "mov edx, [ebx + 8]",
            "mov esi, [ebx + 16]", "mov edi, [ebx + 20]", "mov ebp, [ebx + 24]", "mov ebx, [ebx + 12]",
            "call dword ptr [esp + 32]",
            "push edi",
            "mov edi, fs:[0x14]",
            "mov edi, [edi + 4]",
            "fstp qword ptr [edi + 28]",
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
    *s = sx.st;
    f64::from_bits(sx.x[0] as u64 | ((sx.x[1] as u64) << 32))
}

/// A volatile dword read (a read whose fault matters even when the value is unused on a path).
#[inline(always)]
unsafe fn rdv(p: usize) -> u32 {
    unsafe { std::ptr::read_volatile(p as *const u32) }
}
// =================================================================================================
// Round 11 ports (q6)
// =================================================================================================

// 0x4B2630 cash_add_clamp_ecx(add): [ecx] = clamp([ecx] + add, 0x88CA6C00 .. 0x77359400) (signed); EDX = sign
port!(e_4b2630, t_4b2630, C_4B2630, "ret 4", |r, a| {
    let sum = rd(r.ecx as usize).wrapping_add(arg(a, 0));
    r.eax = sum;
    if (sum as i32) >= 0 {
        r.edx = 0;
        if sum > 0x7735_9400 {
            wd(r.ecx as usize, 0x7735_9400);
            return;
        }
    } else {
        r.edx = u32::MAX;
        if sum < 0x88CA_6C00 {
            wd(r.ecx as usize, 0x88CA_6C00);
            return;
        }
    }
    wd(r.ecx as usize, sum);
});

// 0x6019E0 object_kind_34_is_4_or_5_or_null_eax
port!(e_6019e0, t_6019e0, C_6019E0, "ret", |r, a| {
    if r.eax == 0 {
        r.eax = 1;
        return;
    }
    let v = rd(r.eax as usize + 0x34).wrapping_sub(4);
    r.eax = setb(v, (v <= 1) as u8);
});

// 0x621390 object_kind_18_in_1_to_5_eax
port!(e_621390, t_621390, C_621390, "ret", |r, a| {
    let v = rd(r.eax as usize + 0x18);
    r.eax = (1..=5).contains(&v) as u32;
});

// 0xB72F10 object_kind_34_is_0b_eax
port!(e_b72f10, t_b72f10, C_B72F10, "ret", |r, a| {
    r.eax = (r.eax != 0 && rd(r.eax as usize + 0x34) == 0xB) as u32;
});

// 0x804F50 object_field_b0_word2_or_ffff_eax
port!(e_804f50, t_804f50, C_804F50, "ret", |r, a| {
    if r.eax == 0 {
        r.eax = 0xFFFF;
        return;
    }
    let p = rd(r.eax as usize + 0xB0);
    if p == 0 {
        r.eax = 0xFFFF;
        return;
    }
    let w = *((p as usize + 2) as *const u16) as u32;
    r.eax = setw(p, w as u16);
});

// 0xAAB2D0 object_flag80_bit4_or_not_bit5_nonnull
port!(e_aab2d0, t_aab2d0, C_AAB2D0, "ret", |r, a| {
    let v = rd(r.eax as usize + 0x80);
    r.ecx = v >> 4;
    r.eax = if (v >> 4) & 1 != 0 || (v >> 5) & 1 == 0 { 1 } else { 0 };
});

// 0x935B50 object_handle_resolve_type_0c(ecx = handle)
port!(e_935b50, t_935b50, C_935B50, "ret", |r, a| {
    let h = r.ecx;
    r.eax = 0;
    if h == 0 {
        return;
    }
    let o = rd(((h & 0xFFF) << 4) as usize + 0x0214_9C64);
    r.eax = o;
    if o == 0 || rd(o as usize + 0x44) != h || rd(o as usize + 0x4C) != 0xC {
        r.eax = 0;
    }
});

// 0x8C0E80 mp_snatch_any_slot_assigned_ecx: any of the first min(count, 4) slots at +0x3C8 != -1
port!(e_8c0e80, t_8c0e80, C_8C0E80, "ret", |r, a| {
    let n = rd(r.ecx as usize + 0x2C);
    let mut p = r.ecx.wrapping_add(0x3C8);
    let mut i = 0u32;
    r.edx = n;
    let mut found = false;
    while (i as i32) < (n as i32) {
        if rd(p as usize) != u32::MAX {
            found = true;
            break;
        }
        i = i.wrapping_add(1);
        p = p.wrapping_add(4);
        if (i as i32) >= 4 {
            break;
        }
    }
    r.ecx = p;
    r.eax = setb(i, found as u8);
});

// 0x8B8BA0 mp_race_entry_find_by_id_edi: 20-byte entries at [ecx + 0x2C], count [ecx + 0x34]; key in EDI
port!(e_8b8ba0, t_8b8ba0, C_8B8BA0, "ret", |r, a| {
    let n = rd(r.ecx as usize + 0x34);
    r.edx = n;
    r.eax = 0;
    if (n as i32) <= 0 {
        return;
    }
    let base = rd(r.ecx as usize + 0x2C);
    let mut p = base;
    let mut i = 0u32;
    r.ecx = p;
    loop {
        if rd(p as usize) == r.edi {
            r.ecx = p;
            r.eax = base.wrapping_add(i.wrapping_mul(20));
            return;
        }
        i = i.wrapping_add(1);
        p = p.wrapping_add(0x14);
        r.ecx = p;
        if (i as i32) >= (n as i32) {
            break;
        }
    }
    r.eax = 0;
});

// 0x80FCF0 session_hosting_flag(obj): 0 when the session flags say so, else byte [obj + 0x3F8]
port!(e_80fcf0, t_80fcf0, C_80FCF0, "ret 4", |r, a| {
    if rb(0x0252_8B56) != 0 && rb(0x0252_8B2B) == 0 {
        r.eax = setb(r.eax, 0);
        return;
    }
    let p = arg(a, 0);
    r.eax = setb(p, rb(p as usize + 0x3F8));
});

// 0x804F00 net_remote_handle_lookup_ax: find(table, ax, 0); [result] or 0
port!(e_804f00, t_804f00, C_804F00, "ret", |r, a| {
    let mut s = St::of(r);
    s.esi = rd(0x0212_E258);
    s.eax &= 0xFFFF;
    let ax = s.eax;
    s.call(0x0080_8E30, &[ax, 0]);
    if s.eax != 0 {
        s.eax = rd(s.eax as usize);
    }
    out3(r, &s);
});

// 0x82B9A0 net_recv_set_team(pkt): eax = [0x21703D4]; helper(eax, (char)pkt[0]); ecx = the pushed value
port!(e_82b9a0, t_82b9a0, C_82B9A0, "ret", |r, a| {
    let c = rb(arg(a, 0) as usize) as i8 as i32 as u32;
    let mut s = St::of(r);
    s.ecx = c;
    s.eax = rd(0x0217_03D4);
    s.call(0x0087_F890, &[c]);
    s.ecx = c;
    out3(r, &s);
});

// 0x831500 (pkt, arg): kind = (char)pkt[0]; local = 1; if kind < 2 and handler[kind] != 0 call it
port!(e_831500, t_831500, C_831500, "ret", fr 4, |r, a| {
    let pkt = arg(a, 0);
    let loc = slot(a, 1);
    wd(loc, 0);
    let kind = rb(pkt as usize) as i8 as i32;
    wd(loc, 1);
    let mut s = St::of(r);
    s.ecx = pkt;
    s.eax = kind as u32;
    if kind >= 2 {
        s.ecx = rd(loc);
        out3(r, &s);
        return;
    }
    let h = rd(((kind as u32) << 2).wrapping_add(0x0212_FBB0) as usize);
    s.eax = h;
    if h != 0 {
        let a1 = arg(a, 1);
        s.edx = loc as u32;
        let fr = tail8(a, &[pkt, loc as u32, a1], &[rd(loc)]);
        s.calli(h, &fr);
    }
    s.ecx = rd(loc);
    out3(r, &s);
});

// 0x810C20 net_recv_ext_data(pkt, msg): ecx = msg->[4]->[0x1AC]; if set, [arg1] = 0 and helper(&arg1) with EDI = pkt
port!(e_810c20, t_810c20, C_810C20, "ret", |r, a| {
    let m = arg(a, 1);
    let mut s = St::of(r);
    s.eax = m;
    s.ecx = rd(rd(m as usize + 4) as usize + 0x1AC);
    if s.ecx == 0 {
        out3(r, &s);
        return;
    }
    s.edi = arg(a, 0);
    s.edx = a as usize as u32 + 4;
    wd(a as usize + 4, 0);
    s.call(0x0080_E4D0, &[s.edx]);
    out3(r, &s);
});

// 0x816CC0 net_recv_upd_conn(pkt, msg)
port!(e_816cc0, t_816cc0, C_816CC0, "ret", |r, a| {
    let m = arg(a, 1);
    let mut eax = rd(m as usize + 4);
    r.eax = eax;
    if eax == 0 {
        return;
    }
    eax = rd(eax as usize + 0x1AC);
    let pkt = arg(a, 0);
    let mut s = St::of(r);
    s.eax = eax;
    s.edx = setb(s.edx, rb(pkt as usize));
    wd(a as usize + 4, 1);
    s.call(0x0080_FE80, &[]);
    if s.eax != 0 {
        s.ecx = s.eax;
        s.esi = a as usize as u32 + 4;
        s.call(0x0081_5840, &[pkt]);
    }
    out3(r, &s);
});

// --- packet dispatchers: kind = (char)pkt[0]; if kind < LIMIT, tail-jump to TABLE[kind] with pkt + 1 ------
unsafe fn dispatch(r: &mut Pushad, a: *const u32, limit: i32, table: usize) {
    unsafe {
        let pkt = arg(a, 0);
        let kind = rb(pkt as usize) as i8 as i32;
        r.eax = kind as u32;
        r.ecx = pkt;
        if kind >= limit {
            return;
        }
        let h = rd((kind as u32).wrapping_shl(2).wrapping_add(table as u32) as usize);
        r.eax = h;
        r.ecx = pkt.wrapping_add(1);
        wd(a as usize, r.ecx);
        let mut s = St::of(r);
        s.calli(h, &fwd(a));
        out3(r, &s);
    }
}
port!(e_8ca2a0, t_8ca2a0, C_8CA2A0, "ret", |r, a| { dispatch(r, a, 0x19, 0x00E8_A718); });
port!(e_8ca2c0, t_8ca2c0, C_8CA2C0, "ret", |r, a| { dispatch(r, a, 0x51, 0x00E8_A7A8); });
port!(e_8ca2e0, t_8ca2e0, C_8CA2E0, "ret", |r, a| { dispatch(r, a, 0x51, 0x00E8_A7A8); });
port!(e_8ca300, t_8ca300, C_8CA300, "ret", |r, a| { dispatch(r, a, 0x20, 0x00E8_A8F8); });
port!(e_8ca320, t_8ca320, C_8CA320, "ret", |r, a| { dispatch(r, a, 0x2B, 0x00E8_A978); });
port!(e_8ca340, t_8ca340, C_8CA340, "ret", |r, a| { dispatch(r, a, 0x5C, 0x00E8_AA28); });

// 0x6A90E0 misc_packet_mission_meta_game: helper(1); pop ecx
port!(e_6a90e0, t_6a90e0, C_6A90E0, "ret", |r, a| {
    let mut s = St::of(r);
    s.call(0x006A_8FF0, &[1]);
    s.ecx = 1;
    out3(r, &s);
});

// 0x6A3C60 hud_pkt_sub_09(pkt): bdcb30(&a[0]) -> edx; a[0] = [eax]; obj = 69e1c0(&a[0]); toggles bit 0 of [obj + 8]
port!(e_6a3c60, t_6a3c60, C_6A3C60, "ret", |r, a| {
    let pkt = arg(a, 0);
    let ap = a as usize as u32;
    let mut s = St::of(r);
    s.esi = pkt;
    s.eax = rd(pkt as usize);
    s.ecx = 0x00DC_5797;
    s.call(0x00BD_CB30, &[ap]);
    s.edx = rd(s.eax as usize);
    s.ebx = setb(s.ebx, rb(pkt as usize + 4));
    s.ecx = ap;
    wd(a as usize, s.edx);
    s.call(0x0069_E1C0, &[]);
    let bl = s.ebx as u8;
    let o = s.eax as usize + 8;
    if bl == 0 {
        wb(o, rb(o) | 1);
    } else {
        wb(o, rb(o) & 0xFE);
    }
    s.ecx = setb(s.ecx, (bl == 0) as u8);
    let c = s.ecx;
    s.ecx = s.eax;
    s.call(0x006A_1360, &[c]);
    out3(r, &s);
});

// 0x566A60 act_packet_sub_13(pkt): id = bdca30(&a[0], [pkt]); find the 0xA8-byte entry whose +0x40 == id; 565b30(entry, pkt[4] == 1)
port!(e_566a60, t_566a60, C_566A60, "ret", |r, a| {
    let pkt = arg(a, 0);
    let mut s = St::of(r);
    s.esi = pkt;
    s.edx = rd(pkt as usize);
    s.eax = a as usize as u32;
    s.call(0x00BD_CA30, &[0x00DC_5797]);
    s.ebx = setb(s.ebx, rb(pkt as usize + 4));
    let n = rd(0x0252_6C90);
    s.eax = rd(s.eax as usize);
    s.ecx = 0;
    if (n as i32) <= 0 {
        s.esi = n;
        out3(r, &s);
        return;
    }
    let tab = rd(0x0252_6C94);
    let mut edx = tab.wrapping_add(0x40);
    loop {
        if rd(edx as usize) == s.eax {
            if s.ecx == u32::MAX {
                break;
            }
            s.eax = setb(s.eax, (s.ebx as u8 == 1) as u8);
            let ev = s.eax;
            s.ecx = s.ecx.wrapping_mul(0xA8).wrapping_add(tab);
            s.edx = edx;
            s.esi = n;
            s.edi = tab;
            s.call(0x0056_5B30, &[ev]);
            break;
        }
        s.ecx = s.ecx.wrapping_add(1);
        edx = edx.wrapping_add(0xA8);
        if (s.ecx as i32) >= (n as i32) {
            s.edx = edx;
            break;
        }
    }
    out3(r, &s);
});

// 0x545530 misc_packet_saints_hq_upgrade(pkt)
port!(e_545530, t_545530, C_545530, "ret", fr 4, |r, a| {
    let pkt = arg(a, 0);
    let loc = slot(a, 1);
    let ap = a as usize as u32;
    wd(loc, r.ecx);
    let mut s = St::of(r);
    s.esi = pkt;
    s.eax = rd(pkt as usize);
    s.ecx = 0x00DC_5797;
    s.call(0x00BD_CB30, &[ap]);
    s.edx = rd(s.eax as usize);
    let al = rb(pkt as usize + 5);
    s.eax = setb(s.eax, al);
    s.ebx = setb(s.ebx, rb(pkt as usize + 4));
    s.ecx = loc as u32;
    wd(loc, s.edx);
    wb(a as usize, al);
    s.call(0x0054_9300, &[]);
    s.edi = s.eax;
    s.ecx = rb(pkt as usize + 6) as u32;
    let c6 = s.ecx;
    s.call(0x0054_5870, &[c6]);
    s.edx = rb(a as usize) as u32;
    s.eax = rd(s.edi as usize + 0x190);
    s.ecx = ((s.ebx as u8) as u32).wrapping_mul(0x70).wrapping_add(rd(s.eax as usize));
    let (cv, dv) = (s.ecx, s.edx);
    s.ecx = s.edi;
    s.call(0x0054_55A0, &[cv, dv, c6, r.edi, r.esi, r.ebx, rd(loc), rd(slot(a, 0))]);
    s.ecx = rd(loc);
    out3(r, &s);
});

// 0x805A00 net_recv_rop_take_own(pkt)
port!(e_805a00, t_805a00, C_805A00, "ret", fr 4, |r, a| {
    let pkt = arg(a, 0);
    let loc = slot(a, 1);
    let mut s = St::of(r);
    s.esi = rd(0x0212_E258);
    s.edi = pkt;
    wd(loc, 0);
    s.eax = rd(pkt as usize) & 0xFFFF;
    wd(loc, 2);
    let w = s.eax;
    s.call(0x0080_8E30, &[w, 0]);
    if s.eax != 0 {
        s.eax = rd(s.eax as usize);
        if s.eax != 0 {
            let p = s.edi;
            s.ecx = loc as u32;
            s.edi = s.eax;
            s.call(0x0080_4710, &[p]);
        }
    }
    s.ecx = rd(loc);
    out3(r, &s);
});

// 0x944490 net_recv_osd_char_strm_req(pkt)
port!(e_944490, t_944490, C_944490, "ret", |r, a| {
    let pkt = arg(a, 0);
    let ap = a as usize as u32;
    let mut s = St::of(r);
    s.esi = pkt;
    s.eax = rd(pkt as usize);
    s.ecx = 0x00DC_5797;
    s.call(0x00BD_CB30, &[ap]);
    s.ecx = s.eax;
    s.call(0x004A_47B0, &[]);
    s.edi = s.eax;
    if s.edi != 0 {
        s.esi = rb(pkt as usize + 4) as i8 as i32 as u32;
        s.ecx = s.edi;
        let e = s.esi;
        s.call(0x0094_4120, &[e, u32::MAX, 1]);
        s.call(0x0094_3170, &[e, e, u32::MAX, 1]);
    }
    out3(r, &s);
});

// 0x695CC0 misc_packet_sub_06
port!(e_695cc0, t_695cc0, C_695CC0, "ret", |r, a| {
    let o = rd(0x0252_8C14);
    r.edx = o;
    if o == 0 {
        return;
    }
    let go = (rb(0x0252_8B56) != 0 && rb(0x0252_8B2B) == 0) || rb(o as usize + 0x3F8) == 0;
    if !go {
        return;
    }
    let mut s = St::of(r);
    s.call(0x0083_19F0, &[]);
    s.eax = rd(s.edx as usize + 0x408);
    if s.eax != 0 {
        wb(s.eax as usize + 0x1B8, 0);
    }
    wb(0x0252_7BE7, 1);
    out3(r, &s);
});

// 0x6A8E80 act_packet_sub_03(pkt)
port!(e_6a8e80, t_6a8e80, C_6A8E80, "ret", |r, a| {
    let pkt = arg(a, 0);
    let kind = rb(pkt as usize) as i8 as i32;
    let flag = (rb(pkt as usize + 1) != 0) as u8;
    r.ecx = setb(r.ecx, flag);
    wb(a as usize, flag);
    let nv = rd(a as usize);
    let mut s = St::of(r);
    if kind == 0 {
        s.eax = nv;
        s.ecx = 0x033D_630C;
        s.call(0x006A_0080, &[nv]);
        s.ecx = nv;
        out3(r, &s);
        return;
    }
    r.eax = (kind - 1) as u32;
    if kind != 1 {
        return;
    }
    s.eax = 0;
    s.edx = nv;
    s.ecx = rd(0x0252_7C80);
    s.call(0x006A_0080, &[nv]);
    out3(r, &s);
});

// 0x805670 net_recv_rop_destroy(pkt): slot = 808100() or the static slot; fill it from the packet; 804550(slot) or 836c90(...)
port!(e_805670, t_805670, C_805670, "ret", |r, a| {
    let mut s = St::of(r);
    s.call(0x0080_8100, &[]);
    let ok = s.eax != 0;
    s.edx = setb(s.edx, 1);
    if !ok {
        s.edx = setb(s.edx, 0);
        s.eax = 0x0212_BE40;
    }
    let pkt = arg(a, 0);
    s.ecx = pkt;
    s.ebx = rd(pkt as usize);
    let slot_p = s.eax as usize;
    wd(slot_p, rb(pkt as usize + 4) as i8 as i32 as u32);
    s.esi = setw(rb(pkt as usize + 4) as i8 as i32 as u32, rw(pkt as usize + 5));
    ww(slot_p + 4, s.esi as u16);
    let mut src = pkt as usize + 7;
    let mut dst = slot_p + 6;
    for _ in 0..0x80 {
        wd(dst, (src as *const u32).read_unaligned());
        src += 4;
        dst += 4;
    }
    s.esi = src as u32;
    s.edi = dst as u32;
    s.ecx = 0;
    let saved = [r.edi, r.esi, r.ebx];
    if !ok {
        let e = s.eax;
        let fr = tail8(a, &[e], &saved);
        s.call(0x0080_4550, &fr);
    } else {
        let e = s.eax;
        s.esi = 0xA;
        s.eax = s.ebx;
        let fr = tail8(a, &[e, 0x0080_4550, 0x0080_44B0, 0xEA60], &saved);
        s.call(0x0083_6C90, &fr);
    }
    out3(r, &s);
});

// 0x805C00 net_recv_rop_new_owner(pkt, msg)
port!(e_805c00, t_805c00, C_805C00, "ret", |r, a| {
    let msg = arg(a, 1);
    if rd(msg as usize + 4) == 0 {
        return;
    }
    let mut s = St::of(r);
    s.esi = msg;
    s.call(0x0080_85C0, &[]);
    let ok = s.eax != 0;
    s.ecx = setb(s.ecx, ok as u8);
    if !ok {
        s.eax = 0x0212_B51C;
    }
    let o = s.eax as usize;
    s.edx = rd(msg as usize + 4);
    s.edx = setb(s.edx, rb(s.edx as usize + 0x1B0));
    wb(o + 2, s.edx as u8);
    let pkt = arg(a, 0);
    s.edx = rd(pkt as usize);
    s.edx = setw(s.edx, rw(pkt as usize));
    ww(o, s.edx as u16);
    let saved = [r.esi];
    if ok {
        let e = s.eax;
        s.esi = 0x13;
        s.eax = 0;
        let fr = tail8(a, &[e, 0x0080_48C0, 0x0080_4930, 0x3E8], &saved);
        s.call(0x0083_6C90, &fr);
    } else {
        let e = s.eax;
        let fr = tail8(a, &[e], &saved);
        s.call(0x0080_48C0, &fr);
    }
    out3(r, &s);
});

// 0x807AA0 net_remote_handle_map_remove_eax(eax = handle): unlink the entry and release it
port!(e_807aa0, t_807aa0, C_807AA0, "ret", |r, a| {
    let mut s = St::of(r);
    let tbl = rd(0x0212_E258);
    s.esi = tbl;
    let h = s.eax;
    let fr = tail8(a, &[h, 0], &[r.esi]);
    s.call(0x0080_8E30, &fr);
    if s.eax == 0 {
        out3(r, &s);
        return;
    }
    let o = s.eax;
    s.ecx = rd(o as usize + 0x10);
    s.edx = rd(tbl as usize + 0x5C);
    let slot_p = s.edx.wrapping_add(s.ecx.wrapping_mul(4));
    let eq = o == rd(slot_p as usize);
    s.ecx = slot_p;
    if eq {
        s.edx = rd(o as usize + 4);
        s.eax = tbl.wrapping_add(0x20);
        wd(slot_p as usize, s.edx);
    } else {
        s.ecx = rd(o as usize + 8);
        if s.ecx != 0 {
            s.edx = rd(o as usize + 4);
            wd(s.ecx as usize + 4, s.edx);
        }
        s.ecx = rd(o as usize + 4);
        if s.ecx != 0 {
            s.edx = rd(o as usize + 8);
            wd(s.ecx as usize + 8, s.edx);
        }
        s.eax = tbl.wrapping_add(0x20);
    }
    let fr = tail8(a, &[o], &[r.esi]);
    s.call(0x0080_8F60, &fr);
    out3(r, &s);
});

// 0x80FDF0 net_player_find_by_guid_eax(eax = obj): walk the ring at [obj + 0x400] for the entry whose guid matches
port!(e_80fdf0, t_80fdf0, C_80FDF0, "ret", |r, a| {
    let mut s = St::of(r);
    s.ebx = rd(r.eax as usize + 0x400);
    s.esi = s.ebx;
    if s.esi == 0 {
        r.eax = 0;
        return;
    }
    s.ebp = rd(0x0213_6A90);
    loop {
        s.edi = s.esi.wrapping_add(0x14C);
        s.ecx = 0x0213_6A6C;
        s.edx = s.edi;
        let fr = tail8(a, &[], &[r.edi, r.esi, r.ebp, r.ebx]);
        s.call(0x0081_76E0, &fr);
        if s.eax as u8 != 0 && rd(s.edi as usize + 0x24) == s.ebp {
            s.eax = s.esi;
            break;
        }
        s.esi = rd(s.esi as usize + 0x22CC);
        if s.esi == s.ebx || s.esi == 0 {
            s.eax = 0;
            break;
        }
    }
    out3(r, &s);
});

// 0x8163F0 net_recv_join_deny(pkt, msg)
port!(e_8163f0, t_8163f0, C_8163F0, "ret", |r, a| {
    let msg = arg(a, 1);
    r.eax = msg;
    let skip = !(rb(0x0252_8B56) != 0 && rb(0x0252_8B2B) == 0);
    if skip {
        r.ecx = rd(msg as usize + 4);
        r.edx = rd(r.ecx as usize + 0x1AC);
        if rb(r.edx as usize + 0x3F8) != 0 {
            return;
        }
    }
    let o = rd(rd(msg as usize + 4) as usize + 0x1AC);
    r.eax = o;
    let pkt = arg(a, 0);
    r.ecx = pkt;
    let v = rb(pkt as usize + 4) as i8 as i32 as u32;
    r.edx = v;
    if rd(o as usize + 0x24) == 1 {
        let mut t = rd(0x00E8_43B4);
        wd(o as usize + 0x7F0, t);
        if (t as i32) > 0x6B49_D200 {
            t = t.wrapping_add(0x94B6_2E00);
            wd(o as usize + 0x7F0, t);
        }
        r.ecx = t;
    }
    let mut s = St::of(r);
    let fr = tail8(a, &[v], &[]);
    s.call(0x0083_1640, &fr);
    s.ecx = v;
    out3(r, &s);
});

// 0x5AF230 act_packet_sub_3c(pkt)
port!(e_5af230, t_5af230, C_5AF230, "ret", fr 20, |r, a| {
    let pkt = arg(a, 0);
    let mut s = St::of(r);
    s.esi = pkt;
    s.edx = rd(pkt as usize);
    s.eax = a as usize as u32;
    let saved = [r.edi, r.esi, r.ebx];
    let fr = tail8(a, &[0x00DC_5797], &saved);
    s.call(0x00BD_CA30, &fr);
    s.edi = rd(s.eax as usize);
    s.ebx = setb(s.ebx, rb(pkt as usize + 4));
    let g = rd(0x027B_3C60);
    s.eax = g;
    if g == 0 || rd(g as usize + 0x3C) != 1 {
        out3(r, &s);
        return;
    }
    let obj = rd(g as usize + 0x90);
    s.eax = obj;
    s.edx = rd(obj as usize);
    s.ecx = obj;
    let f = rd(s.edx as usize + 4);
    s.eax = f;
    let fr = tail8(a, &[], &saved);
    s.calli(f, &fr);
    if s.eax != 0xB {
        out3(r, &s);
        return;
    }
    s.ecx = setb(s.ecx, (s.ebx as u8 != 0) as u8);
    let b = slot(a, 5);
    wd(b + 4, s.ecx);
    wd(b, s.edi);
    s.eax = b as u32;
    let fr = tail8(a, &[s.edi, s.ecx], &saved);
    s.call(0x0059_93B0, &fr);
    out3(r, &s);
});

// 0x6F57A0 havok_collision_filter_updates_flush: release and clear the queued entries of the table at 0x1699550
port!(e_6f57a0, t_6f57a0, C_6F57A0, "ret", |r, a| {
    let mut s = St::of(r);
    let n = rd(0x0252_7DA8);
    s.edi = 0;
    s.esi = 0;
    if n != 0 {
        loop {
            let e = rd(s.esi as usize * 4 + 0x0169_9550);
            s.eax = e;
            if e != s.edi {
                let g = rd(0x0252_7D94);
                s.eax = 0;
                wd(s.esi as usize * 4 + 0x0169_9550, s.edi);
                let fr = tail8(a, &[g, e, 1], &[r.edi, r.esi, r.ecx]);
                s.call(0x00D5_CC40, &fr);
            }
            s.esi = s.esi.wrapping_add(1);
            if s.esi >= rd(0x0252_7DA8) {
                break;
            }
        }
    }
    wd(0x0252_7DA8, s.edi);
    s.ecx = r.ecx;
    out3(r, &s);
});

// 0x6F5A80 havok_entity_set_game_properties(a0, a1, a2): ESI = entity, EAX = first property
port!(e_6f5a80, t_6f5a80, C_6F5A80, "ret", |r, a| {
    let mut s = St::of(r);
    s.ebx = arg(a, 2);
    let saved = [r.edi, r.ebx];
    let sgn = |v: u32| -> u32 { if (v as i32) < 0 { u32::MAX } else { 0 } };
    if s.eax != 0 {
        s.edx = sgn(s.eax);
        s.edi = 1;
        let v = s.eax;
        let d = s.edx;
        s.eax = s.esi;
        let fr = tail8(a, &[v, d], &saved);
        s.call(0x00D5_6A40, &fr);
    }
    for (code, v) in [(2u32, arg(a, 0)), (5, arg(a, 1) & 0xFF)] {
        s.edx = sgn(v);
        s.edi = code;
        let d = s.edx;
        s.eax = s.esi;
        let fr = tail8(a, &[v, d], &saved);
        s.call(0x00D5_6A40, &fr);
    }
    if s.ebx != u32::MAX {
        let v = s.ebx;
        s.edx = sgn(v);
        s.edi = 0xC;
        let d = s.edx;
        s.eax = s.esi;
        let fr = tail8(a, &[v, d], &saved);
        s.call(0x00D5_6A40, &fr);
    }
    out3(r, &s);
});

// 0x6FDC00 physics_body_get_mass(eax = body index)
port!(e_6fdc00, t_6fdc00, C_6FDC00, "ret", |r, a| {
    let mut s = St::of(r);
    let o = rd(r.eax.wrapping_mul(3).wrapping_mul(8) as usize + 0x028F_25C0);
    s.eax = o;
    s.ecx = o.wrapping_add(0xD0);
    let fr = tail8(a, &[], &[r.ecx]);
    s.call(0x00D6_1400, &fr);
    s.ecx = r.ecx;
    out3(r, &s);
});

// 0x7152A0 ragdoll_release_for_object_esi
port!(e_7152a0, t_7152a0, C_7152A0, "ret", |r, a| {
    let mut s = St::of(r);
    s.ecx = r.esi;
    let fr = tail8(a, &[], &[r.edi]);
    s.call(0x0071_0DB0, &fr);
    if s.eax == 0 {
        s.eax = setb(s.eax, 1);
        wb(r.esi as usize + 0x595, 0);
        out3(r, &s);
        return;
    }
    s.edi = s.eax;
    wd(s.eax as usize + 0xF70, 0);
    s.call(0x0071_10F0, &fr);
    s.eax = 1;
    wd(0x0252_7E08, rd(0x0252_7E08).wrapping_sub(1));
    wb(r.esi as usize + 0x595, 0);
    out3(r, &s);
});

// 0x5E7F70 act_packet_rebroadcast(pkt): remember the packet's three words unless its kind is 6
port!(e_5e7f70, t_5e7f70, C_5E7F70, "ret", |r, a| {
    let p = arg(a, 0) as usize;
    r.eax = p as u32;
    r.ecx = rd(p);
    if r.ecx == 6 {
        wb(0x0252_773D, 1);
        return;
    }
    wd(0x0252_7730, r.ecx);
    r.ecx = rd(p + 4);
    wd(0x0252_7734, r.ecx);
    r.edx = rd(p + 8);
    wb(0x0252_771F, 1);
    wd(0x0252_7738, r.edx);
});

// 0x6963A0 act_packet_sub_0e: esi = [0x27B3C94]; helper()
port!(e_6963a0, t_6963a0, C_6963A0, "ret", |r, a| {
    let mut s = St::of(r);
    s.esi = rd(0x027B_3C94);
    let fr = tail8(a, &[], &[r.esi]);
    s.call(0x0069_63B0, &fr);
    out3(r, &s);
});

// 0x69AA80 net_recv_block_load(pkt): helper(pkt[0] != 0)
port!(e_69aa80, t_69aa80, C_69AA80, "ret", |r, a| {
    let p = arg(a, 0);
    let mut s = St::of(r);
    s.eax = p;
    s.ecx = setb(s.ecx, (rb(p as usize) != 0) as u8);
    let c = s.ecx;
    let fr = tail8(a, &[c], &[]);
    s.call(0x008C_BE10, &fr);
    s.ecx = c;
    out3(r, &s);
});

// 0x70B010 physics_pair_tables_clear
port!(e_70b010, t_70b010, C_70B010, "ret", |r, a| {
    let mut s = St::of(r);
    let fr = tail8(a, &[], &[r.esi]);
    s.call(0x0070_9BD0, &fr);
    let mut p = 0x0174_3D88usize;
    let mut d = 0usize;
    for _ in 0..0x78 {
        wd(d + 0x0176_5230, 0);
        wd(d + 0x0176_5234, 0);
        wd(d + 0x0176_4D80, 0);
        wd(d + 0x0176_4D84, 0);
        wd(p - 8, 0);
        wd(p - 4, 0);
        wd(p, 0);
        wd(p + 4, 0);
        wd(p + 8, 0);
        d += 8;
        p += 0x14;
    }
    let mut e = 0usize;
    for _ in 0..0xF {
        wd(e + 0x0176_51B8, 0);
        wd(e + 0x0176_51BC, 0);
        wd(e + 0x0176_5140, 0);
        wd(e + 0x0176_5144, 0);
        e += 8;
    }
    r.eax = e as u32;
    r.ecx = 0;
    r.edx = 0;
});

// 0x81EB60 net_join_stage_set(ecx = stage)
port!(e_81eb60, t_81eb60, C_81EB60, "ret", |r, a| {
    let mut s = St::of(r);
    let stage = r.ecx;
    s.edx = rd(0x0252_8C34);
    if s.edx == 0 {
        s.eax = rd(0x0252_8C14);
        if s.eax == 0 {
            wb(0x0252_8C2D, 0);
        } else {
            s.eax = rd(s.eax as usize + 0xC);
            wb(0x0252_8C2D, (rb(s.eax as usize + 0x47) != 0) as u8);
        }
    }
    if stage == 0xB && rb(0x0252_8C2D) != 0 {
        end_81eb60(r, &s, stage);
        return;
    }
    if (s.edx as i32) >= (stage as i32) {
        end_81eb60(r, &s, stage);
        return;
    }
    let z = rd(0x0252_8C30) == 0;
    wd(0x0252_8C34, stage);
    wb(0x00E8_8586, 0);
    if !z {
        s.ecx = rb(0x0252_8C2E) as u32;
        let c = s.ecx;
        let fr = tail8(a, &[c], &[stage]);
        s.call(0x0081_EC70, &fr);
    }
    end_81eb60(r, &s, stage);
});
fn end_81eb60(r: &mut Pushad, s: &St, stage: u32) {
    r.eax = s.eax;
    r.edx = s.edx;
    r.ecx = stage;
}

// 0x88D230 net_recv_req_score_change(pkt, msg)
port!(e_88d230, t_88d230, C_88D230, "ret", |r, a| {
    let pkt = arg(a, 0);
    let msg = arg(a, 1);
    let mut s = St::of(r);
    s.ecx = msg;
    s.edi = rdv(pkt as usize);
    s.eax = rd(msg as usize + 4);
    if s.eax == 0 {
        out3(r, &s);
        return;
    }
    if rd(s.eax as usize + 0x1A8) == 0xFFFF {
        out3(r, &s);
        return;
    }
    s.eax = setw(s.eax, rw(s.eax as usize + 0x1A8));
    let fr = tail8(a, &[], &[r.esi, r.edi]);
    s.call(0x007F_8020, &fr);
    s.esi = s.eax;
    if s.esi == 0 {
        out3(r, &s);
        return;
    }
    let e = s.edi;
    let fr = tail8(a, &[e], &[s.esi, r.edi]);
    s.call(0x0088_C970, &fr);
    if rb(0x0252_9260) != 0 {
        s.ecx = rb(s.esi as usize + 0xFA8) as i8 as i32 as u32;
        let fr = tail8(a, &[e], &[s.esi, r.edi]);
        s.call(0x0088_CBB0, &fr);
    }
    out3(r, &s);
});

// 0x66D640 act_packet_sub_31(pkt): set the timer / count fields of the object at [0x27B3C60] + 0x90
port!(e_66d640, t_66d640, C_66D640, "ret", |r, a| {
    let mut s = St::of(r);
    let n = rdv(arg(a, 0) as usize);
    let g = rd(0x027B_3C60);
    s.eax = g;
    if g == 0 || rd(g as usize + 0x3C) != 1 {
        out3(r, &s);
        return;
    }
    s.eax = rd(g as usize + 0x90);
    if s.eax == 0 {
        out3(r, &s);
        return;
    }
    let o = s.eax as usize;
    s.ecx = if (n as i32) > 0 { n } else { 0 };
    wd(o + 0x1BC, s.ecx);
    if (n as i32) <= 0 {
        wd(o + 0x1B4, u32::MAX);
        out3(r, &s);
        return;
    }
    let f = o + 0x1B4;
    let neg = (rd(f) as i32) < 0;
    s.edi = f as u32;
    let mut set = neg;
    if !neg {
        s.eax = f as u32;
        s.esi = n;
        let fr = tail8(a, &[], &[r.edi, r.esi]);
        s.call(0x00BD_D260, &fr);
        set = (s.eax as i32) > (n as i32);
    }
    if set {
        s.edx = rd(0x00E8_43AC);
        s.eax = s.edx.wrapping_add(n);
        wd(f, s.eax);
        if (s.eax as i32) > 0x6B49_D200 {
            s.eax = s.eax.wrapping_add(0x94B6_2E00);
            wd(f, s.eax);
        }
    }
    out3(r, &s);
});

// 0x677CE0 act_packet_sub_22(pkt): when the local player slot reports kind 2, helper(pkt[0] != 0)
port!(e_677ce0, t_677ce0, C_677CE0, "ret", |r, a| {
    let pkt = arg(a, 0);
    let flag = (rb(pkt as usize) != 0) as u8;
    r.eax = pkt;
    r.ecx = setb(r.ecx, flag);
    wb(a as usize, flag);
    if rd(0x0140_8E88) == 0 {
        return;
    }
    let mut s = St::of(r);
    let g = rd(0x027B_3C60);
    s.eax = g;
    if g == 0 || rd(g as usize + 0x3C) != 1 {
        out3(r, &s);
        return;
    }
    s.ecx = rd(g as usize + 0x90);
    s.edx = rd(s.ecx as usize);
    let f = rd(s.edx as usize + 4);
    s.eax = f;
    let fr = tail8(a, &[], &[]);
    s.calli(f, &fr);
    if s.eax != 2 {
        out3(r, &s);
        return;
    }
    s.ecx = rd(a as usize);
    let c = s.ecx;
    let fr = tail8(a, &[c], &[r.edi, r.esi]);
    s.call(0x009D_7BD0, &fr);
    s.esi = rd(0x0140_8E88);
    s.edi = s.eax;
    let fr = tail8(a, &[c], &[r.edi, r.esi]);
    s.call(0x0067_7490, &fr);
    out3(r, &s);
});

// 0x6456C0 act_packet_sub_57(pkt, msg)
port!(e_6456c0, t_6456c0, C_6456C0, "ret", |r, a| {
    let mut s = St::of(r);
    let g = rd(0x0252_7888);
    s.eax = g;
    if g == 0 {
        out3(r, &s);
        return;
    }
    s.ecx = rd(g as usize + 8);
    s.eax = rd(s.ecx as usize);
    s.edx = rd(s.eax as usize + 8);
    let f = s.edx;
    let fr = tail8(a, &[], &[]);
    s.calli(f, &fr);
    if s.eax != 0x19 {
        out3(r, &s);
        return;
    }
    s.edi = rd(0x0252_7888);
    if s.edi == 0 {
        out3(r, &s);
        return;
    }
    let d = s.edi as usize;
    if rd(d + 0x14) == 2 {
        s.ecx = s.edi;
        wb(d + 0xE0, 1);
        let fr = tail8(a, &[], &[r.edi]);
        s.call(0x0064_3610, &fr);
    }
    s.eax = arg(a, 1);
    s.ecx = rd(s.eax as usize + 4);
    s.edx = rd(s.ecx as usize + 0x223C);
    s.esi = s.edi.wrapping_add(0x30);
    let e = s.edx;
    let fr = tail8(a, &[e, 0], &[r.esi, r.edi]);
    s.call(0x0054_2FC0, &fr);
    wd(d + 0x14, 4);
    wd(d + 0xD0, u32::MAX);
    out3(r, &s);
});

// 0x926A10 object_set_registered_flag(flag): EDI = object, bit 5 of [obj + 0x80]
port!(e_926a10, t_926a10, C_926A10, "ret", |r, a| {
    let mut s = St::of(r);
    let o = r.edi as usize;
    s.eax = rd(o + 0x80);
    s.ebx = arg(a, 0);
    s.eax = (s.eax >> 5) & 1;
    let bl = s.ebx as u8 as u32;
    s.esi = bl;
    if s.eax == s.esi {
        out3(r, &s);
        return;
    }
    let mut doit = true;
    if (s.ebx as u8) != 0 && rb(0x0252_7D14) != 0 {
        s.ecx = rd(0x0252_7D10);
        if rb(s.ecx as usize + 0xAFF) == 0 {
            s.eax = r.edi;
            let fr = tail8(a, &[], &[r.esi, r.ebx]);
            s.call(0x006C_6F50, &fr);
            if s.eax as u8 == 0 {
                doit = false;
            }
        }
    }
    if !doit {
        out3(r, &s);
        return;
    }
    s.esi = (bl << 5) ^ rd(o + 0x80);
    s.esi &= 0x20;
    wd(o + 0x80, rd(o + 0x80) ^ s.esi);
    s.edx = rd(o + 0x80) >> 4;
    if s.edx & 1 != 0 {
        out3(r, &s);
        return;
    }
    s.eax = rd(o);
    s.edx = rd(s.eax as usize + 0x1C);
    s.ecx = r.edi;
    let f = s.edx;
    let b = s.ebx;
    let fr = tail8(a, &[b, 1], &[r.esi, r.ebx]);
    s.calli(f, &fr);
    out3(r, &s);
});

// 0x6B5890 act_packet_sub_10(pkt): id = (short)pkt[0]; when 0 <= id < min(0x18E, count) and bit 1 of the entry's flags is set, 6B4C80(id, &value)
port!(e_6b5890, t_6b5890, C_6B5890, "ret", |r, a| {
    let mut s = St::of(r);
    s.edi = arg(a, 0);
    s.eax = rw(s.edi as usize) as u32;
    s.esi = (s.eax as u16) as i16 as i32 as u32;
    let id = s.esi;
    if id > 0x18D || (id as i32) <= -1 || (id as i32) >= (rd(0x0252_7CE8) as i32) {
        out3(r, &s);
        return;
    }
    s.eax = id.wrapping_mul(17).wrapping_mul(4).wrapping_add(0x0145_2BE0);
    if rb(s.eax as usize + 0xC) & 2 == 0 {
        out3(r, &s);
        return;
    }
    let pkt = s.edi;
    let ap = a as usize as u32;
    let saved = [r.edi, r.esi];
    s.eax = id;
    let fr = tail8(a, &[], &saved);
    s.call(0x006B_08C0, &fr);
    let first = s.eax as u8 != 0;
    s.eax = id;
    if first {
        s.ecx = rd(pkt as usize + 2);
        s.edx = ap;
        wd(a as usize, s.ecx);
        let fr = tail8(a, &[ap], &saved);
        s.call(0x006B_4C80, &fr);
        out3(r, &s);
        return;
    }
    s.call(0x006B_0940, &fr);
    if s.eax as u8 == 0 {
        out3(r, &s);
        return;
    }
    s.eax = rd(pkt as usize + 2);
    s.ecx = ap;
    wd(a as usize, s.eax);
    s.eax = id;
    let fr = tail8(a, &[ap], &saved);
    s.call(0x006B_4C80, &fr);
    out3(r, &s);
});

// 0x804AF0 multi_registration_find_child_accepting(reg, a1, a2): index of the first child whose vf2(a1, a2) is true, or -1
port!(e_804af0, t_804af0, C_804AF0, "ret 0xC", |r, a| {
    let mut s = St::of(r);
    let reg = arg(a, 0);
    let (a1, a2) = (arg(a, 1), arg(a, 2));
    s.ebx = reg;
    s.ebp = a2;
    s.esi = 0;
    let n = rd(reg as usize + 0x10);
    if n != 0 {
        s.edi = reg.wrapping_add(0x14);
        loop {
            s.ecx = rd(s.edi as usize);
            s.eax = rd(s.ecx as usize);
            s.edx = a1;
            let f = rd(s.eax as usize + 8);
            s.eax = f;
            let fr = tail8(a, &[a1, a2], &[r.edi, r.esi, r.ebp, r.ebx]);
            s.calli(f, &fr);
            if s.eax as u8 != 0 {
                s.eax = s.esi;
                out3(r, &s);
                return;
            }
            s.esi = s.esi.wrapping_add(1);
            s.edi = s.edi.wrapping_add(4);
            if s.esi >= rd(reg as usize + 0x10) {
                break;
            }
        }
    }
    s.eax = u32::MAX;
    out3(r, &s);
});

// 0x89B690 net_recv_game_cond(pkt): 89B360(&local, pkt[0], 0x2A4D120), then tail jump to 842B10
port!(e_89b690, t_89b690, C_89B690, "ret", fr 4, |r, a| {
    let loc = slot(a, 1);
    wd(loc, r.ecx);
    let mut s = St::of(r);
    s.edx = arg(a, 0);
    s.eax = loc as u32;
    wd(loc, 0);
    let fr = tail8(a, &[0x02A4_D120, loc as u32], &[r.ecx]);
    s.call(0x0089_B360, &fr);
    s.call(0x0084_2B10, &fwd(a));
    out3(r, &s);
});

// 0x56DFA0 act_packet_sub_25: tail jump to 0x56C770
port!(e_56dfa0, t_56dfa0, C_56DFA0, "ret", |r, a| {
    let mut s = St::of(r);
    s.call(0x0056_C770, &fwd(a));
    out3(r, &s);
});
// ==== generated: bodies and table ====
const B_4B2630: [u8; 57] = [0x8B, 0x01, 0x03, 0x44, 0x24, 0x04, 0x99, 0x85, 0xD2, 0x7C, 0x12, 0x7F, 0x07, 0x3D, 0x00, 0x94, 0x35, 0x77, 0x76, 0x09, 0xC7, 0x01, 0x00, 0x94, 0x35, 0x77, 0xC2, 0x04, 0x00, 0x83, 0xFA, 0xFF, 0x7F, 0x12, 0x7C, 0x07, 0x3D, 0x00, 0x6C, 0xCA, 0x88, 0x73, 0x09, 0xC7, 0x01, 0x00, 0x6C, 0xCA, 0x88, 0xC2, 0x04, 0x00, 0x89, 0x01, 0xC2, 0x04, 0x00];
const B_6019E0: [u8; 20] = [0x85, 0xC0, 0x75, 0x03, 0xB0, 0x01, 0xC3, 0x8B, 0x40, 0x34, 0x83, 0xC0, 0xFC, 0x83, 0xF8, 0x01, 0x0F, 0x96, 0xC0, 0xC3];
const B_621390: [u8; 37] = [0x8B, 0x40, 0x18, 0x83, 0xF8, 0x04, 0x74, 0x17, 0x83, 0xF8, 0x05, 0x74, 0x12, 0x83, 0xF8, 0x01, 0x74, 0x0D, 0x83, 0xF8, 0x02, 0x74, 0x08, 0x83, 0xF8, 0x03, 0x74, 0x03, 0x33, 0xC0, 0xC3, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3];
const B_B72F10: [u8; 19] = [0x85, 0xC0, 0x74, 0x0C, 0x83, 0x78, 0x34, 0x0B, 0x75, 0x06, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3, 0x33, 0xC0, 0xC3];
const B_804F50: [u8; 24] = [0x85, 0xC0, 0x75, 0x05, 0x66, 0x0D, 0xFF, 0xFF, 0xC3, 0x8B, 0x80, 0xB0, 0x00, 0x00, 0x00, 0x85, 0xC0, 0x74, 0xF1, 0x66, 0x8B, 0x40, 0x02, 0xC3];
const B_AAB2D0: [u8; 32] = [0x8B, 0x80, 0x80, 0x00, 0x00, 0x00, 0x8B, 0xC8, 0xC1, 0xE9, 0x04, 0xF6, 0xC1, 0x01, 0x75, 0x0A, 0xC1, 0xE8, 0x05, 0xA8, 0x01, 0x74, 0x03, 0x33, 0xC0, 0xC3, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC3];
const B_935B50: [u8; 38] = [0x85, 0xC9, 0x74, 0x1F, 0x8B, 0xC1, 0x25, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE0, 0x04, 0x8B, 0x80, 0x64, 0x9C, 0x14, 0x02, 0x85, 0xC0, 0x74, 0x0B, 0x39, 0x48, 0x44, 0x75, 0x06, 0x83, 0x78, 0x4C, 0x0C, 0x74, 0x02, 0x33, 0xC0, 0xC3];
const B_8C0E80: [u8; 42] = [0x8B, 0x51, 0x2C, 0x33, 0xC0, 0x81, 0xC1, 0xC8, 0x03, 0x00, 0x00, 0xEB, 0x03, 0x8D, 0x49, 0x00, 0x3B, 0xC2, 0x7D, 0x10, 0x83, 0x39, 0xFF, 0x75, 0x0E, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x04, 0x83, 0xF8, 0x04, 0x7C, 0xEC, 0x32, 0xC0, 0xC3, 0xB0, 0x01, 0xC3];
const B_8B8BA0: [u8; 42] = [0x8B, 0x51, 0x34, 0x33, 0xC0, 0x85, 0xD2, 0x56, 0x7E, 0x14, 0x8B, 0x71, 0x2C, 0x8B, 0xCE, 0x90, 0x39, 0x39, 0x74, 0x0E, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x14, 0x3B, 0xC2, 0x7C, 0xF2, 0x33, 0xC0, 0x5E, 0xC3, 0x8D, 0x04, 0x80, 0x8D, 0x04, 0x86, 0x5E, 0xC3];
const B_80FCF0: [u8; 36] = [0x80, 0x3D, 0x56, 0x8B, 0x52, 0x02, 0x00, 0x74, 0x0E, 0x80, 0x3D, 0x2B, 0x8B, 0x52, 0x02, 0x00, 0x75, 0x05, 0x32, 0xC0, 0xC2, 0x04, 0x00, 0x8B, 0x44, 0x24, 0x04, 0x8A, 0x80, 0xF8, 0x03, 0x00, 0x00, 0xC2, 0x04, 0x00];
const B_804F00: [u8; 27] = [0x56, 0x8B, 0x35, 0x58, 0xE2, 0x12, 0x02, 0x0F, 0xB7, 0xC0, 0x6A, 0x00, 0x50, 0xE8, 0x1E, 0x3F, 0x00, 0x00, 0x85, 0xC0, 0x5E, 0x75, 0x01, 0xC3, 0x8B, 0x00, 0xC3];
const B_82B9A0: [u8; 20] = [0x8B, 0x44, 0x24, 0x04, 0x0F, 0xBE, 0x08, 0xA1, 0xD4, 0x03, 0x17, 0x02, 0x51, 0xE8, 0xDE, 0x3E, 0x05, 0x00, 0x59, 0xC3];
const B_831500: [u8; 56] = [0x51, 0x8B, 0x4C, 0x24, 0x08, 0xC7, 0x04, 0x24, 0x00, 0x00, 0x00, 0x00, 0x0F, 0xBE, 0x01, 0x83, 0xF8, 0x02, 0xC7, 0x04, 0x24, 0x01, 0x00, 0x00, 0x00, 0x7D, 0x1B, 0x8B, 0x04, 0x85, 0xB0, 0xFB, 0x12, 0x02, 0x85, 0xC0, 0x74, 0x10, 0x8B, 0x54, 0x24, 0x0C, 0x52, 0x8D, 0x54, 0x24, 0x04, 0x52, 0x51, 0xFF, 0xD0, 0x83, 0xC4, 0x0C, 0x59, 0xC3];
const B_810C20: [u8; 42] = [0x8B, 0x44, 0x24, 0x08, 0x8B, 0x48, 0x04, 0x8B, 0x89, 0xAC, 0x01, 0x00, 0x00, 0x85, 0xC9, 0x74, 0x18, 0x57, 0x8B, 0x7C, 0x24, 0x08, 0x8D, 0x54, 0x24, 0x0C, 0x52, 0xC7, 0x44, 0x24, 0x10, 0x00, 0x00, 0x00, 0x00, 0xE8, 0x88, 0xD8, 0xFF, 0xFF, 0x5F, 0xC3];
const B_816CC0: [u8; 58] = [0x8B, 0x44, 0x24, 0x08, 0x8B, 0x40, 0x04, 0x85, 0xC0, 0x74, 0x2E, 0x8B, 0x80, 0xAC, 0x01, 0x00, 0x00, 0x56, 0x8B, 0x74, 0x24, 0x08, 0x8A, 0x16, 0xC7, 0x44, 0x24, 0x0C, 0x01, 0x00, 0x00, 0x00, 0xE8, 0x9B, 0x91, 0xFF, 0xFF, 0x85, 0xC0, 0x74, 0x0F, 0x56, 0x8B, 0xC8, 0x8D, 0x74, 0x24, 0x10, 0xE8, 0x4B, 0xEB, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x5E, 0xC3];
const B_8CA2A0: [u8; 29] = [0x8B, 0x4C, 0x24, 0x04, 0x0F, 0xBE, 0x01, 0x83, 0xF8, 0x19, 0x7D, 0x10, 0x8B, 0x04, 0x85, 0x18, 0xA7, 0xE8, 0x00, 0x83, 0xC1, 0x01, 0x89, 0x4C, 0x24, 0x04, 0xFF, 0xE0, 0xC3];
const B_8CA2C0: [u8; 29] = [0x8B, 0x4C, 0x24, 0x04, 0x0F, 0xBE, 0x01, 0x83, 0xF8, 0x51, 0x7D, 0x10, 0x8B, 0x04, 0x85, 0xA8, 0xA7, 0xE8, 0x00, 0x83, 0xC1, 0x01, 0x89, 0x4C, 0x24, 0x04, 0xFF, 0xE0, 0xC3];
const B_8CA2E0: [u8; 29] = [0x8B, 0x4C, 0x24, 0x04, 0x0F, 0xBE, 0x01, 0x83, 0xF8, 0x51, 0x7D, 0x10, 0x8B, 0x04, 0x85, 0xA8, 0xA7, 0xE8, 0x00, 0x83, 0xC1, 0x01, 0x89, 0x4C, 0x24, 0x04, 0xFF, 0xE0, 0xC3];
const B_8CA300: [u8; 29] = [0x8B, 0x4C, 0x24, 0x04, 0x0F, 0xBE, 0x01, 0x83, 0xF8, 0x20, 0x7D, 0x10, 0x8B, 0x04, 0x85, 0xF8, 0xA8, 0xE8, 0x00, 0x83, 0xC1, 0x01, 0x89, 0x4C, 0x24, 0x04, 0xFF, 0xE0, 0xC3];
const B_8CA320: [u8; 29] = [0x8B, 0x4C, 0x24, 0x04, 0x0F, 0xBE, 0x01, 0x83, 0xF8, 0x2B, 0x7D, 0x10, 0x8B, 0x04, 0x85, 0x78, 0xA9, 0xE8, 0x00, 0x83, 0xC1, 0x01, 0x89, 0x4C, 0x24, 0x04, 0xFF, 0xE0, 0xC3];
const B_8CA340: [u8; 29] = [0x8B, 0x4C, 0x24, 0x04, 0x0F, 0xBE, 0x01, 0x83, 0xF8, 0x5C, 0x7D, 0x10, 0x8B, 0x04, 0x85, 0x28, 0xAA, 0xE8, 0x00, 0x83, 0xC1, 0x01, 0x89, 0x4C, 0x24, 0x04, 0xFF, 0xE0, 0xC3];
const B_6A90E0: [u8; 9] = [0x6A, 0x01, 0xE8, 0x09, 0xFF, 0xFF, 0xFF, 0x59, 0xC3];
const B_6A3C60: [u8; 91] = [0x53, 0x56, 0x8B, 0x74, 0x24, 0x0C, 0x8B, 0x06, 0x8D, 0x4C, 0x24, 0x0C, 0x51, 0xB9, 0x97, 0x57, 0xDC, 0x00, 0xE8, 0xB9, 0x8E, 0x53, 0x00, 0x8B, 0x10, 0x8A, 0x5E, 0x04, 0x8D, 0x4C, 0x24, 0x0C, 0x89, 0x54, 0x24, 0x0C, 0xE8, 0x37, 0xA5, 0xFF, 0xFF, 0x84, 0xDB, 0x74, 0x17, 0x80, 0x60, 0x08, 0xFE, 0x84, 0xDB, 0x0F, 0x94, 0xC1, 0x51, 0x8B, 0xC8, 0xE8, 0xC2, 0xD6, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x5E, 0x5B, 0xC3, 0x80, 0x48, 0x08, 0x01, 0x84, 0xDB, 0x0F, 0x94, 0xC1, 0x51, 0x8B, 0xC8, 0xE8, 0xAB, 0xD6, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x5E, 0x5B, 0xC3];
const B_566A60: [u8; 99] = [0x53, 0x56, 0x8B, 0x74, 0x24, 0x0C, 0x8B, 0x16, 0x68, 0x97, 0x57, 0xDC, 0x00, 0x8D, 0x44, 0x24, 0x10, 0xE8, 0xBA, 0x5F, 0x67, 0x00, 0x8A, 0x5E, 0x04, 0x8B, 0x35, 0x90, 0x6C, 0x52, 0x02, 0x8B, 0x00, 0x33, 0xC9, 0x85, 0xF6, 0x7E, 0x39, 0x57, 0x8B, 0x3D, 0x94, 0x6C, 0x52, 0x02, 0x8D, 0x57, 0x40, 0x39, 0x02, 0x74, 0x11, 0x83, 0xC1, 0x01, 0x81, 0xC2, 0xA8, 0x00, 0x00, 0x00, 0x3B, 0xCE, 0x7C, 0xEF, 0x5F, 0x5E, 0x5B, 0xC3, 0x83, 0xF9, 0xFF, 0x74, 0x14, 0x80, 0xFB, 0x01, 0x0F, 0x94, 0xC0, 0x69, 0xC9, 0xA8, 0x00, 0x00, 0x00, 0x50, 0x03, 0xCF, 0xE8, 0x71, 0xF0, 0xFF, 0xFF, 0x5F, 0x5E, 0x5B, 0xC3];
const B_545530: [u8; 98] = [0x51, 0x53, 0x56, 0x8B, 0x74, 0x24, 0x10, 0x8B, 0x06, 0x57, 0x8D, 0x4C, 0x24, 0x14, 0x51, 0xB9, 0x97, 0x57, 0xDC, 0x00, 0xE8, 0xE7, 0x75, 0x69, 0x00, 0x8B, 0x10, 0x8A, 0x46, 0x05, 0x8A, 0x5E, 0x04, 0x8D, 0x4C, 0x24, 0x0C, 0x89, 0x54, 0x24, 0x0C, 0x88, 0x44, 0x24, 0x14, 0xE8, 0x9E, 0x3D, 0x00, 0x00, 0x0F, 0xB6, 0x4E, 0x06, 0x8B, 0xF8, 0x51, 0xE8, 0x02, 0x03, 0x00, 0x00, 0x0F, 0xB6, 0x54, 0x24, 0x18, 0x8B, 0x87, 0x90, 0x01, 0x00, 0x00, 0x0F, 0xB6, 0xCB, 0x6B, 0xC9, 0x70, 0x03, 0x08, 0x52, 0x51, 0x8B, 0xCF, 0xE8, 0x16, 0x00, 0x00, 0x00, 0x83, 0xC4, 0x0C, 0x5F, 0x5E, 0x5B, 0x59, 0xC3];
const B_805A00: [u8; 72] = [0x51, 0x56, 0x8B, 0x35, 0x58, 0xE2, 0x12, 0x02, 0x57, 0x8B, 0x7C, 0x24, 0x10, 0xC7, 0x44, 0x24, 0x08, 0x00, 0x00, 0x00, 0x00, 0x0F, 0xB7, 0x07, 0x0F, 0xB7, 0xC0, 0x6A, 0x00, 0x50, 0xC7, 0x44, 0x24, 0x10, 0x02, 0x00, 0x00, 0x00, 0xE8, 0x05, 0x34, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x15, 0x8B, 0x00, 0x85, 0xC0, 0x74, 0x0F, 0x57, 0x8D, 0x4C, 0x24, 0x0C, 0x8B, 0xF8, 0xE8, 0xCF, 0xEC, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x5F, 0x5E, 0x59, 0xC3];
const B_944490: [u8; 64] = [0x56, 0x8B, 0x74, 0x24, 0x08, 0x8B, 0x06, 0x57, 0x8D, 0x4C, 0x24, 0x0C, 0x51, 0xB9, 0x97, 0x57, 0xDC, 0x00, 0xE8, 0x89, 0x86, 0x29, 0x00, 0x8B, 0xC8, 0xE8, 0x02, 0x03, 0xB6, 0xFF, 0x8B, 0xF8, 0x85, 0xFF, 0x74, 0x19, 0x0F, 0xBE, 0x76, 0x04, 0x6A, 0x01, 0x6A, 0xFF, 0x56, 0x8B, 0xCF, 0xE8, 0x5C, 0xFC, 0xFF, 0xFF, 0x56, 0xE8, 0xA6, 0xEC, 0xFF, 0xFF, 0x83, 0xC4, 0x10, 0x5F, 0x5E, 0xC3];
const B_695CC0: [u8; 67] = [0x8B, 0x15, 0x14, 0x8C, 0x52, 0x02, 0x85, 0xD2, 0x74, 0x38, 0x80, 0x3D, 0x56, 0x8B, 0x52, 0x02, 0x00, 0x74, 0x09, 0x80, 0x3D, 0x2B, 0x8B, 0x52, 0x02, 0x00, 0x74, 0x09, 0x80, 0xBA, 0xF8, 0x03, 0x00, 0x00, 0x00, 0x75, 0x1D, 0xE8, 0x06, 0xBD, 0x19, 0x00, 0x8B, 0x82, 0x08, 0x04, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x07, 0xC6, 0x80, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC6, 0x05, 0xE7, 0x7B, 0x52, 0x02, 0x01, 0xC3];
const B_6A8E80: [u8; 65] = [0x8B, 0x44, 0x24, 0x04, 0x80, 0x78, 0x01, 0x00, 0x0F, 0xBE, 0x00, 0x0F, 0x95, 0xC1, 0x83, 0xE8, 0x00, 0x88, 0x4C, 0x24, 0x04, 0x74, 0x19, 0x83, 0xE8, 0x01, 0x75, 0x24, 0x8B, 0x54, 0x24, 0x04, 0x8B, 0x0D, 0x80, 0x7C, 0x52, 0x02, 0x52, 0xE8, 0xD4, 0x71, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0xC3, 0x8B, 0x44, 0x24, 0x04, 0x50, 0xB9, 0x0C, 0x63, 0x3D, 0x03, 0xE8, 0xC1, 0x71, 0xFF, 0xFF, 0x59, 0xC3];
const B_805670: [u8; 106] = [0xE8, 0x8B, 0x2A, 0x00, 0x00, 0x85, 0xC0, 0xB2, 0x01, 0x75, 0x07, 0x32, 0xD2, 0xB8, 0x40, 0xBE, 0x12, 0x02, 0x84, 0xD2, 0x8B, 0x4C, 0x24, 0x04, 0x53, 0x8B, 0x19, 0x56, 0x0F, 0xBE, 0x71, 0x04, 0x89, 0x30, 0x66, 0x8B, 0x71, 0x05, 0x66, 0x89, 0x70, 0x04, 0x57, 0x8D, 0x71, 0x07, 0x8D, 0x78, 0x06, 0xB9, 0x80, 0x00, 0x00, 0x00, 0xF3, 0xA5, 0x75, 0x0D, 0x50, 0xE8, 0xA0, 0xEE, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x5F, 0x5E, 0x5B, 0xC3, 0x68, 0x60, 0xEA, 0x00, 0x00, 0x68, 0xB0, 0x44, 0x80, 0x00, 0x68, 0x50, 0x45, 0x80, 0x00, 0x50, 0xBE, 0x0A, 0x00, 0x00, 0x00, 0x8B, 0xC3, 0xE8, 0xBD, 0x15, 0x03, 0x00, 0x83, 0xC4, 0x10, 0x5F, 0x5E, 0x5B, 0xC3];
const B_805C00: [u8; 99] = [0x56, 0x8B, 0x74, 0x24, 0x0C, 0x83, 0x7E, 0x04, 0x00, 0x74, 0x56, 0xE8, 0xB0, 0x29, 0x00, 0x00, 0x85, 0xC0, 0xB1, 0x01, 0x75, 0x07, 0x32, 0xC9, 0xB8, 0x1C, 0xB5, 0x12, 0x02, 0x84, 0xC9, 0x8B, 0x56, 0x04, 0x8A, 0x92, 0xB0, 0x01, 0x00, 0x00, 0x88, 0x50, 0x02, 0x8B, 0x54, 0x24, 0x08, 0x66, 0x8B, 0x12, 0x66, 0x89, 0x10, 0x75, 0x0B, 0x50, 0xE8, 0x83, 0xEC, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x5E, 0xC3, 0x68, 0xE8, 0x03, 0x00, 0x00, 0x68, 0x30, 0x49, 0x80, 0x00, 0x68, 0xC0, 0x48, 0x80, 0x00, 0x50, 0xBE, 0x13, 0x00, 0x00, 0x00, 0x33, 0xC0, 0xE8, 0x32, 0x10, 0x03, 0x00, 0x83, 0xC4, 0x10, 0x5E, 0xC3];
const B_807AA0: [u8; 86] = [0x56, 0x8B, 0x35, 0x58, 0xE2, 0x12, 0x02, 0x6A, 0x00, 0x50, 0xE8, 0x81, 0x13, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x41, 0x8B, 0x48, 0x10, 0x8B, 0x56, 0x5C, 0x3B, 0x04, 0x8A, 0x8D, 0x0C, 0x8A, 0x75, 0x10, 0x8B, 0x50, 0x04, 0x50, 0x8D, 0x46, 0x20, 0x89, 0x11, 0xE8, 0x91, 0x14, 0x00, 0x00, 0x5E, 0xC3, 0x8B, 0x48, 0x08, 0x85, 0xC9, 0x74, 0x06, 0x8B, 0x50, 0x04, 0x89, 0x51, 0x04, 0x8B, 0x48, 0x04, 0x85, 0xC9, 0x74, 0x06, 0x8B, 0x50, 0x08, 0x89, 0x51, 0x08, 0x50, 0x8D, 0x46, 0x20, 0xE8, 0x6C, 0x14, 0x00, 0x00, 0x5E, 0xC3];
const B_80FDF0: [u8; 87] = [0x53, 0x8B, 0x98, 0x00, 0x04, 0x00, 0x00, 0x55, 0x56, 0x8B, 0xF3, 0x85, 0xF6, 0x57, 0x74, 0x39, 0x8B, 0x2D, 0x90, 0x6A, 0x13, 0x02, 0xEB, 0x08, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x90, 0x8D, 0xBE, 0x4C, 0x01, 0x00, 0x00, 0xB9, 0x6C, 0x6A, 0x13, 0x02, 0x8B, 0xD7, 0xE8, 0xBE, 0x78, 0x00, 0x00, 0x84, 0xC0, 0x74, 0x05, 0x39, 0x6F, 0x24, 0x74, 0x15, 0x8B, 0xB6, 0xCC, 0x22, 0x00, 0x00, 0x3B, 0xF3, 0x74, 0x04, 0x85, 0xF6, 0x75, 0xD7, 0x5F, 0x5E, 0x5D, 0x33, 0xC0, 0x5B, 0xC3, 0x5F, 0x8B, 0xC6, 0x5E, 0x5D, 0x5B, 0xC3];
const B_8163F0: [u8; 103] = [0x80, 0x3D, 0x56, 0x8B, 0x52, 0x02, 0x00, 0x8B, 0x44, 0x24, 0x08, 0x74, 0x09, 0x80, 0x3D, 0x2B, 0x8B, 0x52, 0x02, 0x00, 0x74, 0x12, 0x8B, 0x48, 0x04, 0x8B, 0x91, 0xAC, 0x01, 0x00, 0x00, 0x80, 0xBA, 0xF8, 0x03, 0x00, 0x00, 0x00, 0x75, 0x3E, 0x8B, 0x40, 0x04, 0x8B, 0x80, 0xAC, 0x01, 0x00, 0x00, 0x83, 0x78, 0x24, 0x01, 0x8B, 0x4C, 0x24, 0x04, 0x0F, 0xBE, 0x51, 0x04, 0x75, 0x20, 0x8B, 0x0D, 0xB4, 0x43, 0xE8, 0x00, 0x81, 0xF9, 0x00, 0xD2, 0x49, 0x6B, 0x89, 0x88, 0xF0, 0x07, 0x00, 0x00, 0x7E, 0x0C, 0x81, 0xC1, 0x00, 0x2E, 0xB6, 0x94, 0x89, 0x88, 0xF0, 0x07, 0x00, 0x00, 0x52, 0xE8, 0xEB, 0xB1, 0x01, 0x00, 0x59, 0xC3];
const B_5AF230: [u8; 86] = [0x53, 0x56, 0x8B, 0x74, 0x24, 0x0C, 0x8B, 0x16, 0x57, 0x68, 0x97, 0x57, 0xDC, 0x00, 0x8D, 0x44, 0x24, 0x14, 0xE8, 0xE9, 0xD7, 0x62, 0x00, 0x8B, 0x38, 0xA1, 0x60, 0x3C, 0x7B, 0x02, 0x85, 0xC0, 0x8A, 0x5E, 0x04, 0x74, 0x2D, 0x83, 0x78, 0x3C, 0x01, 0x75, 0x27, 0x8B, 0x80, 0x90, 0x00, 0x00, 0x00, 0x8B, 0x10, 0x8B, 0xC8, 0x8B, 0x42, 0x04, 0xFF, 0xD0, 0x83, 0xF8, 0x0B, 0x75, 0x13, 0x84, 0xDB, 0x0F, 0x95, 0xC1, 0x51, 0x51, 0x8B, 0xC4, 0x89, 0x38, 0xE8, 0x31, 0xA1, 0xFE, 0xFF, 0x83, 0xC4, 0x08, 0x5F, 0x5E, 0x5B, 0xC3];
const B_6F57A0: [u8; 71] = [0x51, 0x56, 0x57, 0x33, 0xFF, 0x33, 0xF6, 0x39, 0x3D, 0xA8, 0x7D, 0x52, 0x02, 0x76, 0x2E, 0x90, 0x8B, 0x04, 0xB5, 0x50, 0x95, 0x69, 0x01, 0x3B, 0xC7, 0x74, 0x17, 0x6A, 0x01, 0x50, 0xA1, 0x94, 0x7D, 0x52, 0x02, 0x50, 0x33, 0xC0, 0x89, 0x3C, 0xB5, 0x50, 0x95, 0x69, 0x01, 0xE8, 0x6E, 0x74, 0x66, 0x00, 0x83, 0xC6, 0x01, 0x3B, 0x35, 0xA8, 0x7D, 0x52, 0x02, 0x72, 0xD3, 0x89, 0x3D, 0xA8, 0x7D, 0x52, 0x02, 0x5F, 0x5E, 0x59, 0xC3];
const B_6F5A80: [u8; 89] = [0x85, 0xC0, 0x53, 0x8B, 0x5C, 0x24, 0x10, 0x57, 0x74, 0x0F, 0x99, 0x52, 0x50, 0xBF, 0x01, 0x00, 0x00, 0x00, 0x8B, 0xC6, 0xE8, 0xA7, 0x0F, 0x66, 0x00, 0x8B, 0x44, 0x24, 0x0C, 0x99, 0x52, 0x50, 0xBF, 0x02, 0x00, 0x00, 0x00, 0x8B, 0xC6, 0xE8, 0x94, 0x0F, 0x66, 0x00, 0x0F, 0xB6, 0x44, 0x24, 0x10, 0x99, 0x52, 0x50, 0xBF, 0x05, 0x00, 0x00, 0x00, 0x8B, 0xC6, 0xE8, 0x80, 0x0F, 0x66, 0x00, 0x83, 0xFB, 0xFF, 0x74, 0x11, 0x8B, 0xC3, 0x99, 0x52, 0x50, 0xBF, 0x0C, 0x00, 0x00, 0x00, 0x8B, 0xC6, 0xE8, 0x6A, 0x0F, 0x66, 0x00, 0x5F, 0x5B, 0xC3];
const B_6FDC00: [u8; 24] = [0x51, 0x8D, 0x04, 0x40, 0x8B, 0x04, 0xC5, 0xC0, 0x25, 0x8F, 0x02, 0x8D, 0x88, 0xD0, 0x00, 0x00, 0x00, 0xE8, 0xEA, 0x37, 0x66, 0x00, 0x59, 0xC3];
const B_7152A0: [u8; 60] = [0x57, 0x8B, 0xCE, 0xE8, 0x08, 0xBB, 0xFF, 0xFF, 0x85, 0xC0, 0x75, 0x0B, 0xB0, 0x01, 0xC6, 0x86, 0x95, 0x05, 0x00, 0x00, 0x00, 0x5F, 0xC3, 0x8B, 0xF8, 0xC7, 0x80, 0x70, 0x0F, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xE8, 0x28, 0xBE, 0xFF, 0xFF, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x29, 0x05, 0x08, 0x7E, 0x52, 0x02, 0xC6, 0x86, 0x95, 0x05, 0x00, 0x00, 0x00, 0x5F, 0xC3];
const B_5E7F70: [u8; 51] = [0x8B, 0x44, 0x24, 0x04, 0x8B, 0x08, 0x83, 0xF9, 0x06, 0x74, 0x20, 0x89, 0x0D, 0x30, 0x77, 0x52, 0x02, 0x8B, 0x48, 0x04, 0x89, 0x0D, 0x34, 0x77, 0x52, 0x02, 0x8B, 0x50, 0x08, 0xC6, 0x05, 0x1F, 0x77, 0x52, 0x02, 0x01, 0x89, 0x15, 0x38, 0x77, 0x52, 0x02, 0xC3, 0xC6, 0x05, 0x3D, 0x77, 0x52, 0x02, 0x01, 0xC3];
const B_6963A0: [u8; 14] = [0x56, 0x8B, 0x35, 0x94, 0x3C, 0x7B, 0x02, 0xE8, 0x04, 0x00, 0x00, 0x00, 0x5E, 0xC3];
const B_69AA80: [u8; 18] = [0x8B, 0x44, 0x24, 0x04, 0x80, 0x38, 0x00, 0x0F, 0x95, 0xC1, 0x51, 0xE8, 0x80, 0x13, 0x23, 0x00, 0x59, 0xC3];
const B_70B010: [u8; 113] = [0x56, 0xE8, 0xBA, 0xEB, 0xFF, 0xFF, 0x33, 0xC9, 0xB8, 0x88, 0x3D, 0x74, 0x01, 0x33, 0xD2, 0x8D, 0x71, 0x78, 0x89, 0x8A, 0x30, 0x52, 0x76, 0x01, 0x89, 0x8A, 0x34, 0x52, 0x76, 0x01, 0x89, 0x8A, 0x80, 0x4D, 0x76, 0x01, 0x89, 0x8A, 0x84, 0x4D, 0x76, 0x01, 0x89, 0x48, 0xF8, 0x89, 0x48, 0xFC, 0x89, 0x08, 0x89, 0x48, 0x04, 0x89, 0x48, 0x08, 0x83, 0xC2, 0x08, 0x83, 0xC0, 0x14, 0x83, 0xEE, 0x01, 0x75, 0xCF, 0x8D, 0x56, 0x0F, 0x33, 0xC0, 0x5E, 0x8D, 0xA4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x89, 0x88, 0xB8, 0x51, 0x76, 0x01, 0x89, 0x88, 0xBC, 0x51, 0x76, 0x01, 0x89, 0x88, 0x40, 0x51, 0x76, 0x01, 0x89, 0x88, 0x44, 0x51, 0x76, 0x01, 0x83, 0xC0, 0x08, 0x83, 0xEA, 0x01, 0x75, 0xE0, 0xC3];
const B_81EB60: [u8; 100] = [0x51, 0x8B, 0x15, 0x34, 0x8C, 0x52, 0x02, 0x85, 0xD2, 0x75, 0x1F, 0xA1, 0x14, 0x8C, 0x52, 0x02, 0x85, 0xC0, 0x74, 0x0F, 0x8B, 0x40, 0x0C, 0x38, 0x50, 0x47, 0xC6, 0x05, 0x2D, 0x8C, 0x52, 0x02, 0x01, 0x75, 0x07, 0xC6, 0x05, 0x2D, 0x8C, 0x52, 0x02, 0x00, 0x83, 0xF9, 0x0B, 0x75, 0x09, 0x80, 0x3D, 0x2D, 0x8C, 0x52, 0x02, 0x00, 0x75, 0x2A, 0x3B, 0xD1, 0x7D, 0x26, 0x83, 0x3D, 0x30, 0x8C, 0x52, 0x02, 0x00, 0x89, 0x0D, 0x34, 0x8C, 0x52, 0x02, 0xC6, 0x05, 0x86, 0x85, 0xE8, 0x00, 0x00, 0x74, 0x10, 0x0F, 0xB6, 0x0D, 0x2E, 0x8C, 0x52, 0x02, 0x51, 0xE8, 0xB1, 0x00, 0x00, 0x00, 0x83, 0xC4, 0x04, 0x59, 0xC3];
const B_88D230: [u8; 86] = [0x8B, 0x44, 0x24, 0x04, 0x8B, 0x4C, 0x24, 0x08, 0x57, 0x8B, 0x38, 0x8B, 0x41, 0x04, 0x85, 0xC0, 0x74, 0x42, 0x81, 0xB8, 0xA8, 0x01, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00, 0x74, 0x36, 0x66, 0x8B, 0x80, 0xA8, 0x01, 0x00, 0x00, 0x56, 0xE8, 0xC5, 0xAD, 0xF6, 0xFF, 0x8B, 0xF0, 0x85, 0xF6, 0x74, 0x22, 0x57, 0xE8, 0x09, 0xF7, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x80, 0x3D, 0x60, 0x92, 0x52, 0x02, 0x00, 0x74, 0x10, 0x0F, 0xBE, 0x8E, 0xA8, 0x0F, 0x00, 0x00, 0x57, 0xE8, 0x30, 0xF9, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x5E, 0x5F, 0xC3];
const B_66D640: [u8; 121] = [0x8B, 0x44, 0x24, 0x04, 0x56, 0x8B, 0x30, 0xA1, 0x60, 0x3C, 0x7B, 0x02, 0x85, 0xC0, 0x74, 0x67, 0x83, 0x78, 0x3C, 0x01, 0x75, 0x61, 0x8B, 0x80, 0x90, 0x00, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x57, 0x33, 0xC9, 0x85, 0xF6, 0x0F, 0x9E, 0xC1, 0x83, 0xE9, 0x01, 0x23, 0xCE, 0x85, 0xF6, 0x89, 0x88, 0xBC, 0x01, 0x00, 0x00, 0x7F, 0x0C, 0xC7, 0x80, 0xB4, 0x01, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x5E, 0xC3, 0x83, 0xB8, 0xB4, 0x01, 0x00, 0x00, 0x00, 0x57, 0x8D, 0xB8, 0xB4, 0x01, 0x00, 0x00, 0x7C, 0x0B, 0x8B, 0xC7, 0xE8, 0xC7, 0xFB, 0x56, 0x00, 0x3B, 0xC6, 0x7E, 0x19, 0x8B, 0x15, 0xAC, 0x43, 0xE8, 0x00, 0x8D, 0x04, 0x32, 0x3D, 0x00, 0xD2, 0x49, 0x6B, 0x89, 0x07, 0x7E, 0x07, 0x05, 0x00, 0x2E, 0xB6, 0x94, 0x89, 0x07, 0x5F, 0x5E, 0xC3];
const B_677CE0: [u8; 84] = [0x8B, 0x44, 0x24, 0x04, 0x80, 0x38, 0x00, 0x0F, 0x95, 0xC1, 0x83, 0x3D, 0x88, 0x8E, 0x40, 0x01, 0x00, 0x88, 0x4C, 0x24, 0x04, 0x74, 0x3C, 0xA1, 0x60, 0x3C, 0x7B, 0x02, 0x85, 0xC0, 0x74, 0x33, 0x83, 0x78, 0x3C, 0x01, 0x75, 0x2D, 0x8B, 0x88, 0x90, 0x00, 0x00, 0x00, 0x8B, 0x11, 0x8B, 0x42, 0x04, 0xFF, 0xD0, 0x83, 0xF8, 0x02, 0x75, 0x1B, 0x8B, 0x4C, 0x24, 0x04, 0x56, 0x57, 0x51, 0xE8, 0xAC, 0xFE, 0x35, 0x00, 0x8B, 0x35, 0x88, 0x8E, 0x40, 0x01, 0x8B, 0xF8, 0xE8, 0x5F, 0xF7, 0xFF, 0xFF, 0x5F, 0x5E, 0xC3];
const B_6456C0: [u8; 100] = [0xA1, 0x88, 0x78, 0x52, 0x02, 0x85, 0xC0, 0x74, 0x5A, 0x8B, 0x48, 0x08, 0x8B, 0x01, 0x8B, 0x50, 0x08, 0xFF, 0xD2, 0x83, 0xF8, 0x19, 0x75, 0x4B, 0x57, 0x8B, 0x3D, 0x88, 0x78, 0x52, 0x02, 0x85, 0xFF, 0x74, 0x3F, 0x83, 0x7F, 0x14, 0x02, 0x75, 0x0E, 0x8B, 0xCF, 0xC6, 0x87, 0xE0, 0x00, 0x00, 0x00, 0x01, 0xE8, 0x19, 0xDF, 0xFF, 0xFF, 0x8B, 0x44, 0x24, 0x0C, 0x8B, 0x48, 0x04, 0x8B, 0x91, 0x3C, 0x22, 0x00, 0x00, 0x56, 0x6A, 0x00, 0x52, 0x8D, 0x77, 0x30, 0xE8, 0xB0, 0xD8, 0xEF, 0xFF, 0xC7, 0x47, 0x14, 0x04, 0x00, 0x00, 0x00, 0xC7, 0x87, 0xD0, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x5E, 0x5F, 0xC3];
const B_926A10: [u8; 111] = [0x8B, 0x87, 0x80, 0x00, 0x00, 0x00, 0x53, 0x8B, 0x5C, 0x24, 0x08, 0x56, 0xC1, 0xE8, 0x05, 0x0F, 0xB6, 0xF3, 0x83, 0xE0, 0x01, 0x3B, 0xC6, 0x74, 0x53, 0x84, 0xDB, 0x74, 0x23, 0x80, 0x3D, 0x14, 0x7D, 0x52, 0x02, 0x00, 0x74, 0x1A, 0x8B, 0x0D, 0x10, 0x7D, 0x52, 0x02, 0x80, 0xB9, 0xFF, 0x0A, 0x00, 0x00, 0x00, 0x75, 0x0B, 0x8B, 0xC7, 0xE8, 0x04, 0x05, 0xDA, 0xFF, 0x84, 0xC0, 0x74, 0x2C, 0xC1, 0xE6, 0x05, 0x33, 0xB7, 0x80, 0x00, 0x00, 0x00, 0x83, 0xE6, 0x20, 0x31, 0xB7, 0x80, 0x00, 0x00, 0x00, 0x8B, 0x97, 0x80, 0x00, 0x00, 0x00, 0xC1, 0xEA, 0x04, 0xF6, 0xC2, 0x01, 0x75, 0x0C, 0x8B, 0x07, 0x8B, 0x50, 0x1C, 0x6A, 0x01, 0x53, 0x8B, 0xCF, 0xFF, 0xD2, 0x5E, 0x5B, 0xC3];
const B_6B5890: [u8; 127] = [0x56, 0x57, 0x8B, 0x7C, 0x24, 0x0C, 0x0F, 0xB7, 0x07, 0x0F, 0xBF, 0xF0, 0x81, 0xFE, 0x8D, 0x01, 0x00, 0x00, 0x77, 0x68, 0x83, 0xFE, 0xFF, 0x7E, 0x63, 0x3B, 0x35, 0xE8, 0x7C, 0x52, 0x02, 0x7D, 0x5B, 0x8B, 0xC6, 0xC1, 0xE0, 0x04, 0x03, 0xC6, 0x8D, 0x04, 0x85, 0xE0, 0x2B, 0x45, 0x01, 0x85, 0xC0, 0x74, 0x49, 0xF6, 0x40, 0x0C, 0x02, 0x74, 0x43, 0x8B, 0xC6, 0xE8, 0xF0, 0xAF, 0xFF, 0xFF, 0x84, 0xC0, 0x8B, 0xC6, 0x74, 0x17, 0x8B, 0x4F, 0x02, 0x8D, 0x54, 0x24, 0x0C, 0x52, 0x89, 0x4C, 0x24, 0x10, 0xE8, 0x99, 0xF3, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x5F, 0x5E, 0xC3, 0xE8, 0x4E, 0xB0, 0xFF, 0xFF, 0x84, 0xC0, 0x74, 0x16, 0x8B, 0x47, 0x02, 0x8D, 0x4C, 0x24, 0x0C, 0x89, 0x44, 0x24, 0x0C, 0x51, 0x8B, 0xC6, 0xE8, 0x77, 0xF3, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0x5F, 0x5E, 0xC3];
const B_804AF0: [u8; 71] = [0x53, 0x8B, 0x5C, 0x24, 0x08, 0x55, 0x8B, 0x6C, 0x24, 0x14, 0x56, 0x33, 0xF6, 0x39, 0x73, 0x10, 0x57, 0x76, 0x21, 0x8D, 0x7B, 0x14, 0x8B, 0x0F, 0x8B, 0x01, 0x8B, 0x54, 0x24, 0x18, 0x8B, 0x40, 0x08, 0x55, 0x52, 0xFF, 0xD0, 0x84, 0xC0, 0x75, 0x15, 0x83, 0xC6, 0x01, 0x83, 0xC7, 0x04, 0x3B, 0x73, 0x10, 0x72, 0xE2, 0x5F, 0x5E, 0x5D, 0x83, 0xC8, 0xFF, 0x5B, 0xC2, 0x0C, 0x00, 0x5F, 0x8B, 0xC6, 0x5E, 0x5D, 0x5B, 0xC2, 0x0C, 0x00];
const B_89B690: [u8; 35] = [0x51, 0x8B, 0x54, 0x24, 0x08, 0x8D, 0x04, 0x24, 0x50, 0x68, 0x20, 0xD1, 0xA4, 0x02, 0xC7, 0x44, 0x24, 0x08, 0x00, 0x00, 0x00, 0x00, 0xE8, 0xB5, 0xFC, 0xFF, 0xFF, 0x83, 0xC4, 0x04, 0xE9, 0x5D, 0x74, 0xFA, 0xFF];
const B_56DFA0: [u8; 5] = [0xE9, 0xCB, 0xE7, 0xFF, 0xFF];
static PORTS: &[Port] = &[
    Port { name: "cash_add_clamp_ecx", addr: 0x004B2630, body: &B_4B2630, thunk: t_4b2630, cnt: &C_4B2630 },
    Port { name: "object_kind_34_is_4_or_5_or_null_eax", addr: 0x006019E0, body: &B_6019E0, thunk: t_6019e0, cnt: &C_6019E0 },
    Port { name: "object_kind_18_in_1_to_5_eax", addr: 0x00621390, body: &B_621390, thunk: t_621390, cnt: &C_621390 },
    Port { name: "object_kind_34_is_0b_eax", addr: 0x00B72F10, body: &B_B72F10, thunk: t_b72f10, cnt: &C_B72F10 },
    Port { name: "object_field_b0_word2_or_ffff_eax", addr: 0x00804F50, body: &B_804F50, thunk: t_804f50, cnt: &C_804F50 },
    Port { name: "object_flag80_bit4_or_not_bit5_nonnull", addr: 0x00AAB2D0, body: &B_AAB2D0, thunk: t_aab2d0, cnt: &C_AAB2D0 },
    Port { name: "object_handle_resolve_type_0c", addr: 0x00935B50, body: &B_935B50, thunk: t_935b50, cnt: &C_935B50 },
    Port { name: "mp_snatch_any_slot_assigned_ecx", addr: 0x008C0E80, body: &B_8C0E80, thunk: t_8c0e80, cnt: &C_8C0E80 },
    Port { name: "mp_race_entry_find_by_id_edi", addr: 0x008B8BA0, body: &B_8B8BA0, thunk: t_8b8ba0, cnt: &C_8B8BA0 },
    Port { name: "session_hosting_flag", addr: 0x0080FCF0, body: &B_80FCF0, thunk: t_80fcf0, cnt: &C_80FCF0 },
    Port { name: "net_remote_handle_lookup_ax", addr: 0x00804F00, body: &B_804F00, thunk: t_804f00, cnt: &C_804F00 },
    Port { name: "net_recv_set_team", addr: 0x0082B9A0, body: &B_82B9A0, thunk: t_82b9a0, cnt: &C_82B9A0 },
    Port { name: "act_packet_sub_x_831500", addr: 0x00831500, body: &B_831500, thunk: t_831500, cnt: &C_831500 },
    Port { name: "net_recv_ext_data", addr: 0x00810C20, body: &B_810C20, thunk: t_810c20, cnt: &C_810C20 },
    Port { name: "net_recv_upd_conn", addr: 0x00816CC0, body: &B_816CC0, thunk: t_816cc0, cnt: &C_816CC0 },
    Port { name: "net_recv_hud_pkt", addr: 0x008CA2A0, body: &B_8CA2A0, thunk: t_8ca2a0, cnt: &C_8CA2A0 },
    Port { name: "net_recv_human_pkt", addr: 0x008CA2C0, body: &B_8CA2C0, thunk: t_8ca2c0, cnt: &C_8CA2C0 },
    Port { name: "net_recv_human_pkt_in_ord", addr: 0x008CA2E0, body: &B_8CA2E0, thunk: t_8ca2e0, cnt: &C_8CA2E0 },
    Port { name: "net_recv_veh_pkt", addr: 0x008CA300, body: &B_8CA300, thunk: t_8ca300, cnt: &C_8CA300 },
    Port { name: "net_recv_scrpt_pkt", addr: 0x008CA320, body: &B_8CA320, thunk: t_8ca320, cnt: &C_8CA320 },
    Port { name: "net_recv_act_packet", addr: 0x008CA340, body: &B_8CA340, thunk: t_8ca340, cnt: &C_8CA340 },
    Port { name: "misc_packet_mission_meta_game", addr: 0x006A90E0, body: &B_6A90E0, thunk: t_6a90e0, cnt: &C_6A90E0 },
    Port { name: "hud_pkt_sub_09", addr: 0x006A3C60, body: &B_6A3C60, thunk: t_6a3c60, cnt: &C_6A3C60 },
    Port { name: "act_packet_sub_13", addr: 0x00566A60, body: &B_566A60, thunk: t_566a60, cnt: &C_566A60 },
    Port { name: "misc_packet_saints_hq_upgrade", addr: 0x00545530, body: &B_545530, thunk: t_545530, cnt: &C_545530 },
    Port { name: "net_recv_rop_take_own", addr: 0x00805A00, body: &B_805A00, thunk: t_805a00, cnt: &C_805A00 },
    Port { name: "net_recv_osd_char_strm_req", addr: 0x00944490, body: &B_944490, thunk: t_944490, cnt: &C_944490 },
    Port { name: "misc_packet_sub_06", addr: 0x00695CC0, body: &B_695CC0, thunk: t_695cc0, cnt: &C_695CC0 },
    Port { name: "act_packet_sub_03", addr: 0x006A8E80, body: &B_6A8E80, thunk: t_6a8e80, cnt: &C_6A8E80 },
    Port { name: "net_recv_rop_destroy", addr: 0x00805670, body: &B_805670, thunk: t_805670, cnt: &C_805670 },
    Port { name: "net_recv_rop_new_owner", addr: 0x00805C00, body: &B_805C00, thunk: t_805c00, cnt: &C_805C00 },
    Port { name: "net_remote_handle_map_remove_eax", addr: 0x00807AA0, body: &B_807AA0, thunk: t_807aa0, cnt: &C_807AA0 },
    Port { name: "net_player_find_by_guid_eax", addr: 0x0080FDF0, body: &B_80FDF0, thunk: t_80fdf0, cnt: &C_80FDF0 },
    Port { name: "net_recv_join_deny", addr: 0x008163F0, body: &B_8163F0, thunk: t_8163f0, cnt: &C_8163F0 },
    Port { name: "act_packet_sub_3c", addr: 0x005AF230, body: &B_5AF230, thunk: t_5af230, cnt: &C_5AF230 },
    Port { name: "havok_collision_filter_updates_flush", addr: 0x006F57A0, body: &B_6F57A0, thunk: t_6f57a0, cnt: &C_6F57A0 },
    Port { name: "havok_entity_set_game_properties", addr: 0x006F5A80, body: &B_6F5A80, thunk: t_6f5a80, cnt: &C_6F5A80 },
    Port { name: "physics_body_get_mass", addr: 0x006FDC00, body: &B_6FDC00, thunk: t_6fdc00, cnt: &C_6FDC00 },
    Port { name: "ragdoll_release_for_object_esi", addr: 0x007152A0, body: &B_7152A0, thunk: t_7152a0, cnt: &C_7152A0 },
    Port { name: "act_packet_rebroadcast", addr: 0x005E7F70, body: &B_5E7F70, thunk: t_5e7f70, cnt: &C_5E7F70 },
    Port { name: "act_packet_sub_0e", addr: 0x006963A0, body: &B_6963A0, thunk: t_6963a0, cnt: &C_6963A0 },
    Port { name: "net_recv_block_load", addr: 0x0069AA80, body: &B_69AA80, thunk: t_69aa80, cnt: &C_69AA80 },
    Port { name: "physics_pair_tables_clear", addr: 0x0070B010, body: &B_70B010, thunk: t_70b010, cnt: &C_70B010 },
    Port { name: "net_join_stage_set", addr: 0x0081EB60, body: &B_81EB60, thunk: t_81eb60, cnt: &C_81EB60 },
    Port { name: "net_recv_req_score_change", addr: 0x0088D230, body: &B_88D230, thunk: t_88d230, cnt: &C_88D230 },
    Port { name: "act_packet_sub_31", addr: 0x0066D640, body: &B_66D640, thunk: t_66d640, cnt: &C_66D640 },
    Port { name: "act_packet_sub_22", addr: 0x00677CE0, body: &B_677CE0, thunk: t_677ce0, cnt: &C_677CE0 },
    Port { name: "act_packet_sub_57", addr: 0x006456C0, body: &B_6456C0, thunk: t_6456c0, cnt: &C_6456C0 },
    Port { name: "object_set_registered_flag", addr: 0x00926A10, body: &B_926A10, thunk: t_926a10, cnt: &C_926A10 },
    Port { name: "act_packet_sub_10", addr: 0x006B5890, body: &B_6B5890, thunk: t_6b5890, cnt: &C_6B5890 },
    Port { name: "multi_registration_find_child_accepting", addr: 0x00804AF0, body: &B_804AF0, thunk: t_804af0, cnt: &C_804AF0 },
    Port { name: "net_recv_game_cond", addr: 0x0089B690, body: &B_89B690, thunk: t_89b690, cnt: &C_89B690 },
    Port { name: "act_packet_sub_25", addr: 0x0056DFA0, body: &B_56DFA0, thunk: t_56dfa0, cnt: &C_56DFA0 },
];

/// Install this module's replacements (called from hooks::install_all).
pub fn install() {
    let mut ok = 0;
    for p in PORTS.iter() {
        if replace_pinned(p.name, p.addr, p.body, p.thunk as usize) {
            ok += 1;
        }
    }
    log(&format!("port_q6: replaced {ok}/{} with Rust", PORTS.len()));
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
    format!("port_q6: {}", parts.join(", "))
}
