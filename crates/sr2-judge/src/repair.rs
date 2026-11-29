//! Repairing a world the original crashes in. Random worlds are full of garbage pointers, so most functions die at
//! their first or second dereference and most of their code is never compared. When the original faults, a traced
//! run tells us which instruction faulted, with which registers, and every instruction before it; from that we find
//! where the bad pointer came from (a memory word, a stack argument, an input register or a callee's return value)
//! and put a valid pointer there, then try again. The repaired world is then used for both the original and the port,
//! so the comparison stays exact; only the inputs changed.

use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, Mnemonic, OpKind, Register};

use dinput8::registry::RegEntry;

use crate::analysis::FnInfo;
use crate::exec;
use crate::image;
use crate::judge::{run_world, Env};
use crate::stubs::{self, splitmix};
use crate::sys;
use crate::world::{self, World, ARENA_BASE, ARENA_SIZE};

/// Repairs tried per case.
pub const MAX_REPAIRS: usize = 64;

/// The exe's writable data (.data and .tls). Steering and repairs never touch code or read-only data: only the
/// original reads those from the image (a port keeps its own copies of constants and jump tables).
fn writable_global(a: usize) -> bool {
    (0x00E8_0000..0x034A_8000).contains(&a) && (0x00E8_0000..0x034A_8000).contains(&(a + 3))
}

fn reg_idx(r: Register) -> Option<usize> {
    Some(match r {
        Register::EAX => 0,
        Register::ECX => 1,
        Register::EDX => 2,
        Register::EBX => 3,
        Register::ESP => 4,
        Register::EBP => 5,
        Register::ESI => 6,
        Register::EDI => 7,
        _ => return None,
    })
}

/// Memory the judge maps: a pointer into it does not fault.
fn valid(v: u32) -> bool {
    let v = v as usize;
    (ARENA_BASE..ARENA_BASE + ARENA_SIZE).contains(&v)
        || (world::LUA_BASE..world::LUA_BASE + world::LUA_SIZE).contains(&v)
        || (stubs::VT_BASE..stubs::VT_BASE + stubs::VT_SIZE).contains(&v)
        || (exec::STACK_BASE..exec::STACK_BASE + exec::STACK_SIZE).contains(&v)
        || (image::BASE..image::BASE + image::SIZE).contains(&v)
}

fn decode(env: &Env, at: u32) -> Option<Instruction> {
    let a = at as usize;
    if !image::in_image(a) || !image::in_image(a + 15) {
        return None;
    }
    let bytes = env.img.orig(a, 16);
    let mut d = Decoder::with_ip(32, bytes, a as u64, DecoderOptions::NONE);
    let i = d.decode();
    if i.is_invalid() { None } else { Some(i) }
}

/// The effective address of `ins`'s memory operand with registers `r` (eax..edi order).
fn ea(ins: &Instruction, r: &[u32; 8]) -> Option<u32> {
    if matches!(ins.memory_segment(), Register::FS | Register::GS) {
        return None;
    }
    let mut a = ins.memory_displacement32();
    if ins.memory_base() != Register::None {
        a = a.wrapping_add(r[reg_idx(ins.memory_base())?]);
    }
    if ins.memory_index() != Register::None {
        a = a.wrapping_add(r[reg_idx(ins.memory_index())?].wrapping_mul(ins.memory_index_scale()));
    }
    Some(a)
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Source {
    Mem(u32),
    Ret(u32),
    Reg(usize),
}

fn is_stub_entry(eip: u32) -> bool {
    let a = eip as usize;
    a >= stubs::STUB_BASE && a < stubs::STUB_BASE + stubs::MAX_STUBS * stubs::STUB_SLOT && (a - stubs::STUB_BASE) % stubs::STUB_SLOT == 0
}

/// Where register `reg`'s value at log entry `from` came from, walking the trace back.
fn source_of(env: &Env, log: &[[u32; 9]], from: usize, mut reg: usize) -> Option<Source> {
    let mut j = from;
    while j > 0 {
        j -= 1;
        let Some(ins) = decode(env, log[j][0]) else { continue };
        let fc = ins.flow_control();
        if reg == 0 && matches!(fc, FlowControl::Call | FlowControl::IndirectCall) {
            // EAX from a callee: the stub call this one led to.
            // The stub this call led to: the first stub entry after it (a direct call goes through the patched
            // callee entry first, an import or indirect call straight to its stub).
            let k = log[j + 1..from.min(log.len())].iter().position(|e| is_stub_entry(e[0]))? + j + 1;
            let seq = log[..=k].iter().filter(|e| is_stub_entry(e[0])).count();
            return Some(Source::Ret(seq as u32 - 1));
        }
        if ins.op_count() == 0 || ins.op0_kind() != OpKind::Register || reg_idx(ins.op0_register()) != Some(reg) {
            continue;
        }
        match ins.mnemonic() {
            Mnemonic::Cmp | Mnemonic::Test | Mnemonic::Push => continue,
            Mnemonic::Mov if ins.op1_kind() == OpKind::Memory => {
                let regs: [u32; 8] = log[j][1..9].try_into().ok()?;
                return ea(&ins, &regs).map(Source::Mem);
            }
            Mnemonic::Mov if ins.op1_kind() == OpKind::Register => {
                reg = reg_idx(ins.op1_register())?;
            }
            _ => return None, // computed (lea, arithmetic, pop): no single source to repair
        }
    }
    if reg == 4 { None } else { Some(Source::Reg(reg)) }
}

/// One repair: returns the source fixed, or None when the fault cannot be traced back.
fn repair_once(env: &Env, info: &FnInfo, w: &mut World, lo: u32, hi: u32, salt: u64) -> Option<Source> {
    let log: &[[u32; 9]] = unsafe { let p = &*(&raw const sys::STEP_LOG); &p[..sys::STEP_N] };
    let fault_eip = sys::FAULT_ADDR.load(std::sync::atomic::Ordering::SeqCst);
    let fregs = unsafe { sys::FAULT_REGS };
    let ptr = {
        let h = splitmix(salt);
        let pages = (world::PTR_SPAN / world::PAGE) as u64;
        (ARENA_BASE as u64 + (1 + h % (pages - 2)) * world::PAGE as u64 + ((h >> 24) & 0x3F) * 64) as u32
    };
    let ind = unsafe { stubs::IND_STUB };
    let (src, value) = if fault_eip >= lo && fault_eip < hi {
        // A data fault inside the function: the bad base (or index) register of its memory operand.
        let ins = decode(env, fault_eip)?;
        let mut bad = None;
        for r in [ins.memory_base(), ins.memory_index()] {
            if let Some(k) = reg_idx(r) {
                if !valid(fregs[k]) {
                    bad = Some(k);
                    break;
                }
            }
        }
        let k = bad?;
        let last = log.len().checked_sub(1)?;
        (source_of(env, log, last, k)?, ptr)
    } else {
        // Execution left the function for unmapped code: a call or jmp through a garbage pointer. Its target
        // becomes the indirect stub.
        if ind == 0 {
            return None;
        }
        let j = log.iter().rposition(|e| e[0] >= lo && e[0] < hi)?;
        let ins = decode(env, log[j][0])?;
        if !matches!(ins.flow_control(), FlowControl::IndirectCall | FlowControl::IndirectBranch) {
            return None;
        }
        let src = if ins.op0_kind() == OpKind::Memory {
            let regs: [u32; 8] = log[j][1..9].try_into().ok()?;
            Source::Mem(ea(&ins, &regs)?)
        } else {
            source_of(env, log, j, reg_idx(ins.op0_register())?)?
        };
        (src, ind)
    };
    let _ = info;
    match src {
        Source::Mem(a) => {
            let au = a as usize;
            let args = exec::ESP_IN + 4;
            if (args..args + 4 * exec::STACK_ARGS).contains(&au) && au % 4 == 0 {
                w.stack[(au - args) / 4] = value;
            } else if writable_global(au) {
                w.globals.retain(|(g, _)| *g != au);
                w.globals.push((au, value.to_le_bytes().to_vec()));
            } else if (ARENA_BASE..ARENA_BASE + ARENA_SIZE - 3).contains(&au)
                || (world::LUA_BASE..world::LUA_BASE + world::LUA_SIZE - 3).contains(&au)
            {
                w.overlay.retain(|(g, _)| *g != au);
                w.overlay.push((au, value));
            } else if (exec::STACK_BASE..exec::ESP_IN).contains(&au) {
                // A local the function passed by address to a callee (an out-parameter) and never set: the last
                // callee that got its address writes the value through that argument.
                let log2: &[[u32; 9]] = unsafe { let p = &*(&raw const sys::STEP_LOG); &p[..sys::STEP_N] };
                let calls = log2.iter().filter(|e| is_stub_entry(e[0])).count();
                let rec = unsafe { &*(&raw const stubs::LOG) };
                let hit = (0..calls.min(stubs::LOG_CAP)).rev().find_map(|q| {
                    rec[q].stack.iter().position(|&x| x == a).map(|k| (q as u32, k as u8))
                });
                let (q, k) = hit?;
                w.stub_out.retain(|(s, j, _)| !(*s == q && *j == k));
                w.stub_out.push((q, k, value));
            } else {
                return None; // unmapped memory
            }
        }
        Source::Ret(seq) => {
            w.ret_ov.retain(|(s, _)| *s != seq);
            w.ret_ov.push((seq, value));
            // A callee that returned a bad pointer once is made to return valid ones on every call (a loop that
            // calls it 128 times needs no 128 repairs).
            if value != ind {
                let id = unsafe { (*(&raw const stubs::LOG))[(seq as usize).min(stubs::LOG_CAP - 1)].id };
                if !w.ptr_ids.contains(&id) && w.ptr_ids.len() < 16 {
                    w.ptr_ids.push(id);
                }
            }
        }
        Source::Reg(k) => w.regs[k] = value,
    }
    Some(src)
}

/// Repair `w` until the original runs through or the fault cannot be traced. Returns the number of repairs.
pub fn repair(env: &mut Env, e: &RegEntry, info: &FnInfo, seed: u64, w: &mut World) -> usize {
    let lo = e.addr as u32;
    let hi = (e.addr + e.body.len()) as u32;
    let mut done = 0;
    let mut last: Option<Source> = None;
    for k in 0..MAX_REPAIRS {
        sys::FULL_LOG.store(true, std::sync::atomic::Ordering::SeqCst);
        sys::TRACE.store(true, std::sync::atomic::Ordering::SeqCst);
        unsafe { sys::STEP_N = 0 };
        let r = run_world(env, e, info, seed, w);
        sys::TRACE.store(false, std::sync::atomic::Ordering::SeqCst);
        sys::FULL_LOG.store(false, std::sync::atomic::Ordering::SeqCst);
        let Some(f) = r.fault else { break };
        if f.0 != 0xC000_0005 {
            break;
        }
        let got = repair_once(env, info, w, lo, hi, seed ^ (k as u64 + 1) * 0x9E37);
        if std::env::var("SR2J_REPDBG").is_ok() {
            println!("      repair {k}: fault {:#x} at {:#x} steps {} -> {got:?}", f.0, sys::FAULT_ADDR.load(std::sync::atomic::Ordering::SeqCst), unsafe { sys::STEP_N });
        }
        let Some(src) = got else { break };
        if last == Some(src) {
            break; // the same repair again: no progress
        }
        last = Some(src);
        done += 1;
    }
    done
}

// ---- steering towards unreached blocks --------------------------------------------------------------------------

/// What a steered world changes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Loc {
    Mem(u32),
    Stack(usize),
    Reg(usize),
    Ret(u32),
    /// The `.0`th callee writes the dword at `.1` before returning.
    Wr(u32, u32),
}

/// Everything the original read on `w`: the memory operands of the instructions it ran in the body, every callee
/// result, the input registers and the first stack arguments.
fn read_locations(env: &mut Env, e: &RegEntry, info: &FnInfo, seed: u64, w: &World) -> (Vec<Loc>, Vec<(Loc, u32)>) {
    let lo = e.addr as u32;
    let hi = (e.addr + e.body.len()) as u32;
    sys::FULL_LOG.store(true, std::sync::atomic::Ordering::SeqCst);
    sys::TRACE.store(true, std::sync::atomic::Ordering::SeqCst);
    unsafe { sys::STEP_N = 0 };
    let _ = run_world(env, e, info, seed, w);
    sys::TRACE.store(false, std::sync::atomic::Ordering::SeqCst);
    sys::FULL_LOG.store(false, std::sync::atomic::Ordering::SeqCst);
    let log: Vec<[u32; 9]> = unsafe {
        let p = &*(&raw const sys::STEP_LOG);
        p[..sys::STEP_N].to_vec()
    };
    let mut out: Vec<Loc> = Vec::new();
    let mut hints: Vec<(Loc, u32)> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let args = exec::ESP_IN + 4;
    let mut calls = 0u32;
    let to_loc = |a: u32| -> Option<Loc> {
        let au = a as usize;
        if (args..args + 4 * exec::STACK_ARGS).contains(&au) {
            Some(Loc::Stack((au - args) / 4))
        } else if (ARENA_BASE..ARENA_BASE + ARENA_SIZE).contains(&au)
            || (world::LUA_BASE..world::LUA_BASE + world::LUA_SIZE).contains(&au)
            || writable_global(au)
        {
            Some(Loc::Mem(a))
        } else {
            None
        }
    };
    for (si, step) in log.iter().enumerate() {
        if is_stub_entry(step[0]) {
            out.push(Loc::Ret(calls));
            calls += 1;
            continue;
        }
        if step[0] < lo || step[0] >= hi {
            continue;
        }
        let Some(ins) = decode(env, step[0]) else { continue };
        let regs: [u32; 8] = step[1..9].try_into().unwrap();
        if matches!(ins.mnemonic(), Mnemonic::Cmp | Mnemonic::Test) && ins.op_count() == 2 {
            let n0 = hints.len();
            compare_hints(env, &log, si, &ins, &regs, &to_loc, &mut hints);
            // The same value written by the last callee: the function may have set the word itself before the
            // call (a count reset, then filled by the callee).
            if calls > 0 {
                let extra: Vec<(Loc, u32)> = hints[n0..]
                    .iter()
                    .filter_map(|&(l, v)| if let Loc::Mem(a) = l { Some((Loc::Wr(calls - 1, a), v)) } else { None })
                    .collect();
                hints.extend(extra);
            }
        }
        for k in 0..ins.op_count() {
            if ins.op_kind(k) != OpKind::Memory {
                continue;
            }
            let Some(a) = ea(&ins, &regs) else { continue };
            let a = a & !3;
            let au = a as usize;
            if !seen.insert(a) {
                continue;
            }
            if (args..args + 4 * exec::STACK_ARGS).contains(&au) {
                out.push(Loc::Stack((au - args) / 4));
            } else if (ARENA_BASE..ARENA_BASE + ARENA_SIZE).contains(&au)
                || (world::LUA_BASE..world::LUA_BASE + world::LUA_SIZE).contains(&au)
                || writable_global(au)
            {
                out.push(Loc::Mem(a));
            }
        }
    }
    for k in [0usize, 1, 2, 3, 5, 6, 7] {
        out.push(Loc::Reg(k));
    }
    for k in 0..6 {
        out.push(Loc::Stack(k));
    }
    hints.dedup();
    hints.truncate(512);
    (out, hints)
}

/// One side of a comparison: where its value came from (if a single location) and its value (if known).
fn operand(env: &Env, log: &[[u32; 9]], si: usize, ins: &Instruction, k: u32, regs: &[u32; 8], to_loc: &dyn Fn(u32) -> Option<Loc>) -> (Option<Loc>, Option<u32>, u32, u32) {
    match ins.op_kind(k) {
        OpKind::Register => {
            let r = ins.op_register(k);
            let full = r.full_register32();
            let Some(idx) = reg_idx(full) else { return (None, None, 0, 0) };
            let (mask, shift) = match r.size() {
                4 => (u32::MAX, 0),
                2 => (0xFFFF, 0),
                1 if r >= Register::AH && r <= Register::BH => (0xFF, 8),
                1 => (0xFF, 0),
                _ => return (None, None, 0, 0),
            };
            let v = (regs[idx] >> shift) & mask;
            let loc = match source_of(env, log, si, idx) {
                Some(Source::Mem(a)) => to_loc(a & !3),
                Some(Source::Ret(q)) => Some(Loc::Ret(q)),
                Some(Source::Reg(x)) => Some(Loc::Reg(x)),
                None => None,
            };
            // Only whole-register sources can be set from the value directly.
            (if shift == 0 { loc } else { None }, Some(v), mask, 0)
        }
        OpKind::Memory => {
            let Some(a) = ea(ins, regs) else { return (None, None, 0, 0) };
            let sz = ins.memory_size().size();
            if (a & 3) as usize + sz.min(4) > 4 {
                return (None, None, 0, 0);
            }
            let mask = match sz {
                1 => 0xFF,
                2 => 0xFFFF,
                _ => u32::MAX,
            };
            (to_loc(a & !3), None, mask, (a & 3) * 8)
        }
        OpKind::Immediate8 | OpKind::Immediate8to32 | OpKind::Immediate16 | OpKind::Immediate32 | OpKind::Immediate8to16 => {
            (None, Some(ins.immediate(k) as u32), u32::MAX, 0)
        }
        _ => (None, None, 0, 0),
    }
}

/// Values that would flip a comparison the original ran: each side set to the other's value (and the constant, and
/// the constant +- 1, for compares against an immediate).
fn compare_hints(env: &Env, log: &[[u32; 9]], si: usize, ins: &Instruction, regs: &[u32; 8], to_loc: &dyn Fn(u32) -> Option<Loc>, out: &mut Vec<(Loc, u32)>) {
    let (la, va, ma, sa) = operand(env, log, si, ins, 0, regs, to_loc);
    let (lb, vb, mb, sb) = operand(env, log, si, ins, 1, regs, to_loc);
    let m = ma & mb;
    let test = ins.mnemonic() == Mnemonic::Test;
    let imm = !matches!(ins.op1_kind(), OpKind::Register | OpKind::Memory);
    for (l, other, sh, imm) in [(la, vb, sa, imm), (lb, va, sb, false)] {
        let Some(l) = l else { continue };
        let mut put = |v: u32| out.push((l, (v & m) << sh));
        if test {
            put(0);
            if let Some(o) = other {
                put(o);
            }
            continue;
        }
        let Some(o) = other else { continue };
        put(o);
        // Either side of the boundary too: `jl` / `jg` / `jb` / `ja` branches need a value past it.
        let _ = imm;
        put(o.wrapping_add(1));
        put(o.wrapping_sub(1));
    }
}

fn mutate(w: &mut World, loc: Loc, v: u32) {
    match loc {
        Loc::Mem(a) => {
            let au = a as usize;
            if writable_global(au) {
                w.globals.retain(|(g, _)| *g != au);
                w.globals.push((au, v.to_le_bytes().to_vec()));
            } else if image::in_image(au) {
                // code or read-only data: not an input
            } else {
                w.overlay.retain(|(g, _)| *g != au);
                w.overlay.push((au, v));
            }
        }
        Loc::Stack(k) => w.stack[k] = v,
        Loc::Reg(k) => w.regs[k] = v,
        Loc::Ret(s) => {
            w.ret_ov.retain(|(x, _)| *x != s);
            w.ret_ov.push((s, v));
        }
        Loc::Wr(s, a) => {
            w.stub_wr.retain(|(x, y, _)| !(*x == s && *y == a));
            w.stub_wr.push((s, a, v));
        }
    }
}

/// Result of steering: tries made, worlds that reached new blocks, and the first difference found, if any.
pub struct Steer {
    pub tries: u32,
    pub gained: u32,
    /// Steered worlds that ran clean on both sides (each one a full comparison).
    pub clean: u32,
    pub fail: Option<(u64, Vec<String>)>,
}

/// Mutate clean worlds one read location at a time, keeping every world that reaches a block no clean case reached
/// yet. Every steered world is a full comparison of the original and the port.
pub fn steer(env: &mut Env, e: &RegEntry, info: &FnInfo, pool: &mut Vec<(u64, World)>, covered: &mut [bool], need: u32) -> Steer {
    let mut s = Steer { tries: 0, gained: 0, clean: 0, fail: None };
    if pool.is_empty() {
        return s;
    }
    let t0 = std::time::Instant::now();
    let mut locs: Vec<Option<(Vec<Loc>, Vec<(Loc, u32)>)>> = vec![None; pool.len()];
    let mut rescued_tries = 0u32;
    let mut r = splitmix(e.addr as u64 ^ 0x57EE_2000);
    let mut next = || {
        r = splitmix(r);
        r
    };
    let dbg = std::env::var("SR2J_STEERDBG").is_ok();
    let veh_dbg = dbg && std::env::var("SR2J_VEHDBG").is_ok();
    // Tries since a try last reached a new block: steering stops once 1000 in a row gained nothing (it used to run
    // all 4000 tries on functions whose last blocks it cannot reach; most of the judge's time went there).
    let mut stale = 0u32;
    while (covered.iter().any(|c| !*c) || s.clean < need)
        && s.tries < 4000
        && (stale < 1000 || s.clean < need)
        && t0.elapsed().as_secs() < 12
    {
        stale += 1;
        // Two worlds drawn; the one whose run made more comparisons (it got further) is mutated.
        let mut i = (next() % pool.len() as u64) as usize;
        {
            let j = (next() % pool.len() as u64) as usize;
            for k in [i, j] {
                if locs[k].is_none() {
                    let (sd, w) = (pool[k].0, pool[k].1.clone());
                    locs[k] = Some(read_locations(env, e, info, sd, &w));
                }
            }
            if locs[j].as_ref().unwrap().1.len() > locs[i].as_ref().unwrap().1.len() {
                i = j;
            }
        }
        let (seed, base) = (pool[i].0, pool[i].1.clone());
        let (l, hints) = locs[i].as_ref().unwrap();
        if l.is_empty() {
            continue;
        }
        let h = next();
        // Half the tries flip a comparison the original made on this world; the rest set a random read location.
        let (loc, v) = if !hints.is_empty() && h & 1 == 0 {
            hints[((h >> 1) % hints.len() as u64) as usize]
        } else {
            let loc = l[(next() % l.len() as u64) as usize];
            let ptr = (ARENA_BASE as u64 + (1 + h % ((world::PTR_SPAN / world::PAGE) as u64 - 2)) * world::PAGE as u64 + ((h >> 24) & 0x3F) * 64) as u32;
            let v = match next() % 12 {
                0 => 0,
                1 => 1,
                2 => 2,
                3 => 0xFFFF_FFFF,
                4 => 3 + (h % 60) as u32,
                5 | 6 => 1u32 << (h % 32),
                7 | 8 => ptr,
                9 => 0x3F80_0000,
                10 => (h >> 8) as u32 & 0xFFFF,
                _ => stubs::VT_BASE as u32 + ((h >> 4) % 0x400) as u32 * 4,
            };
            (loc, v)
        };
        let mut w2 = base;
        mutate(&mut w2, loc, v);
        // A quarter of the tries flip a second comparison too: some branches need two conditions at once.
        if hints.len() > 1 && next() % 4 == 0 {
            let (l2, v2) = hints[(next() % hints.len() as u64) as usize];
            if l2 != loc {
                mutate(&mut w2, l2, v2);
            }
        }
        s.tries += 1;
        if dbg {
            println!("    steer try {} seed {seed:#x}: {loc:?} = {v:#x}", s.tries);
        }
        sys::VEH_DBG.store(veh_dbg, std::sync::atomic::Ordering::Relaxed);
        let mut res = crate::judge::run_case(env, e, info, seed, dbg, &w2);
        // The new path crashed: repair it (valid pointers where the crash came from) and compare again.
        if matches!(res, crate::judge::CaseResult::BothFault) {
            if dbg {
                println!("      repair");
            }
            if repair(env, e, info, seed, &mut w2) > 0 {
                if dbg {
                    println!("      repaired: overlay {:x?} ret {:x?} regs {:x?} stack {:x?}", w2.overlay, w2.ret_ov, w2.regs, &w2.stack[..6]);
                }
                res = crate::judge::run_case(env, e, info, seed, dbg, &w2);
            }
            // Still crashing: a short search from this world (the comparisons its own run made), for paths
            // that need one more condition set before they run through.
            if matches!(res, crate::judge::CaseResult::BothFault) && rescued_tries < 64 {
                rescued_tries += 1;
                if let Some(r2) = rescue(env, e, info, seed, &mut w2, 8) {
                    res = r2;
                }
            }
        }
        if dbg {
            println!("      cover");
        }
        match res {
            crate::judge::CaseResult::Differ(d) => {
                s.fail = Some((seed, d));
                return s;
            }
            crate::judge::CaseResult::Same => {
                s.clean += 1;
                let before = covered.iter().filter(|c| **c).count();
                crate::judge::cover_pass(env, e, info, seed, &w2, covered);
                let gain = covered.iter().filter(|c| **c).count() > before;
                if gain {
                    s.gained += 1;
                    stale = 0;
                }
                // Keep worlds that reached new blocks, and (while clean cases are short) every clean one.
                if (gain || s.clean <= need) && pool.len() < 256 {
                    pool.push((seed, w2));
                    locs.push(None);
                }
            }
            crate::judge::CaseResult::BothFault => {}
        }
    }
    s
}

// ---- rescuing worlds that always crash ---------------------------------------------------------------------------

/// How far the original got on `w`: the distinct instructions of the body it ran before it ended or faulted.
fn progress(env: &mut Env, e: &RegEntry, info: &FnInfo, seed: u64, w: &World) -> usize {
    let lo = e.addr as u32;
    let hi = (e.addr + e.body.len()) as u32;
    sys::FULL_LOG.store(true, std::sync::atomic::Ordering::SeqCst);
    sys::TRACE.store(true, std::sync::atomic::Ordering::SeqCst);
    unsafe { sys::STEP_N = 0 };
    let _ = run_world(env, e, info, seed, w);
    sys::TRACE.store(false, std::sync::atomic::Ordering::SeqCst);
    sys::FULL_LOG.store(false, std::sync::atomic::Ordering::SeqCst);
    let log: &[[u32; 9]] = unsafe { let p = &*(&raw const sys::STEP_LOG); &p[..sys::STEP_N] };
    log.iter().filter(|s| s[0] >= lo && s[0] < hi).map(|s| s[0]).collect::<std::collections::BTreeSet<_>>().len()
}

/// A world on which both sides crash even after repair: flip the comparisons the original made on it (and repair
/// again), climbing towards worlds that get further through the body, until one runs without a crash. Returns that
/// world's comparison (it is left in `w`), or None.
pub fn rescue(env: &mut Env, e: &RegEntry, info: &FnInfo, seed: u64, w: &mut World, tries: u32) -> Option<crate::judge::CaseResult> {
    let mut cur = w.clone();
    let mut best = progress(env, e, info, seed, &cur);
    let mut r = splitmix(seed ^ 0x2E5C_0E00);
    let (mut locs, mut hints) = read_locations(env, e, info, seed, &cur);
    for _ in 0..tries {
        r = splitmix(r);
        let (loc, v) = if !hints.is_empty() && r % 4 != 0 {
            hints[((r >> 2) % hints.len() as u64) as usize]
        } else if !locs.is_empty() {
            let loc = locs[((r >> 2) % locs.len() as u64) as usize];
            let h = splitmix(r);
            let v = match h % 4 {
                0 => 0,
                1 => 1,
                2 => (ARENA_BASE as u64 + (1 + (h >> 8) % ((world::PTR_SPAN / world::PAGE) as u64 - 2)) * world::PAGE as u64) as u32,
                _ => (h >> 40) as u32 & 0xFF,
            };
            (loc, v)
        } else {
            return None;
        };
        let mut cand = cur.clone();
        mutate(&mut cand, loc, v);
        repair(env, e, info, seed, &mut cand);
        match crate::judge::run_case(env, e, info, seed, false, &cand) {
            crate::judge::CaseResult::BothFault => {}
            res => {
                *w = cand;
                return Some(res);
            }
        }
        let p = progress(env, e, info, seed, &cand);
        if p > best {
            best = p;
            cur = cand;
            (locs, hints) = read_locations(env, e, info, seed, &cur);
        }
    }
    None
}

// ---- worlds that read the judge's own memory ---------------------------------------------------------------------

/// Whether the original, on world `w`, read or wrote memory outside the world (a computed address that lands in the
/// judge's own heap, stacks or modules). What it finds there changes between the two runs, so a difference on such
/// a world says nothing about the port.
pub fn touches_host(env: &mut Env, e: &RegEntry, info: &FnInfo, seed: u64, w: &World) -> bool {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, MEM_COMMIT, VirtualQuery};
    sys::FULL_LOG.store(true, std::sync::atomic::Ordering::SeqCst);
    sys::TRACE.store(true, std::sync::atomic::Ordering::SeqCst);
    unsafe { sys::STEP_N = 0 };
    let _ = run_world(env, e, info, seed, w);
    sys::TRACE.store(false, std::sync::atomic::Ordering::SeqCst);
    sys::FULL_LOG.store(false, std::sync::atomic::Ordering::SeqCst);
    let log: Vec<[u32; 9]> = unsafe {
        let p = &*(&raw const sys::STEP_LOG);
        p[..sys::STEP_N].to_vec()
    };
    let tls = exec::fake_tls_range();
    for step in &log {
        if !image::in_image(step[0] as usize) {
            continue;
        }
        let Some(ins) = decode(env, step[0]) else { continue };
        let regs: [u32; 8] = step[1..9].try_into().unwrap();
        for k in 0..ins.op_count() {
            if ins.op_kind(k) != OpKind::Memory || matches!(ins.mnemonic(), Mnemonic::Lea | Mnemonic::Nop) {
                continue;
            }
            let Some(a) = ea(&ins, &regs) else { continue };
            let au = a as usize;
            if valid(a) || tls.contains(&au) {
                continue;
            }
            // Outside the world: harmless if nothing is mapped there (the access faulted, the same on both sides).
            let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            let n = unsafe { VirtualQuery(au as *const _, &mut m, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
            if n != 0 && m.State == MEM_COMMIT && m.Protect & 0x101 == 0 && m.Protect & 0xFE != 0 {
                return true;
            }
        }
    }
    false
}
