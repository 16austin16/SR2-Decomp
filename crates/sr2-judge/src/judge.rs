//! The judge proper: run the original bytes and the port on the same random worlds and compare
//! everything either one leaves behind.

use dinput8::registry::RegEntry;

use crate::analysis::{self, Analyzer, FnInfo, REG_NAMES};
use crate::exec::{self, RunResult};
use crate::image::{self, Image, PAGE};
use crate::stubs::{self, splitmix};
use crate::repair;
use crate::sys;
use crate::world::{self, ARENA_BASE, ARENA_SIZE};

/// Accumulated microseconds per phase (SR2J_PROF=1 prints them).
pub static PROF: [std::sync::atomic::AtomicU64; 8] = [const { std::sync::atomic::AtomicU64::new(0) }; 8];
fn prof(i: usize, t: &mut std::time::Instant) {
    let n = std::time::Instant::now();
    PROF[i].fetch_add((n - *t).as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
    *t = n;
}

pub struct Opts {
    pub cases: u32,
    pub seed: u64,
    pub verbose: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Pass,
    Fail,
    Inconclusive,
    Error,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::Inconclusive => "INCONCLUSIVE",
            Status::Error => "ERROR",
        }
    }
}

pub struct Verdict {
    pub status: Status,
    pub cases: u32,
    pub ok: u32,
    pub both_fault: u32,
    pub diffs: Vec<String>,
    pub note: String,
    /// What differed in the failing case: regs, esp, x87, xmm, stack, calls, memory, fault.
    pub kinds: Vec<&'static str>,
    /// (blocks reached in clean cases, blocks in the body).
    pub covered: (u32, u32),
    /// Cases whose world was repaired after both runs crashed.
    pub repaired: u32,
    /// Crashing worlds a rescue search turned into clean ones.
    pub rescued: u32,
}

fn kinds_of(diffs: &[String]) -> Vec<&'static str> {
    let mut k: Vec<&'static str> = Vec::new();
    for d in diffs.iter().skip(1) {
        let kind = if d.starts_with("xmm") {
            "xmm"
        } else if d.starts_with("esp") {
            "esp"
        } else if d.starts_with("x87") || d.starts_with("ST0") {
            "x87"
        } else if d.starts_with("stack arg") {
            "stack"
        } else if d.starts_with("callee call") {
            "calls"
        } else if d.starts_with("arena") || d.starts_with("image") || d.starts_with("lua state") {
            "memory"
        } else if d.starts_with("the original faulted") || d.starts_with("the port faulted") {
            "fault"
        } else {
            "regs"
        };
        if !k.contains(&kind) {
            k.push(kind);
        }
    }
    k
}

pub struct Env {
    pub img: Image,
    pub an: Analyzer,
}

impl Env {
    pub fn new() -> Env {
        sys::alloc_fixed(ARENA_BASE, ARENA_SIZE, false);
        sys::alloc_fixed(exec::STACK_BASE, exec::STACK_SIZE, false);
        sys::alloc_fixed(stubs::STUB_BASE, stubs::MAX_STUBS * stubs::STUB_SLOT, true);
        sys::alloc_fixed(stubs::VT_BASE, stubs::VT_SIZE, false);
        sys::alloc_fixed(world::LUA_BASE, world::LUA_SIZE, false);
        // Guard space around the world regions: an overrun (a loop over a random count) faults there.
        sys::reserve_guard(ARENA_BASE + ARENA_SIZE, 0x0100_0000);
        sys::reserve_guard(ARENA_BASE - 0x1_0000, 0x1_0000);
        sys::reserve_guard(exec::STACK_BASE + exec::STACK_SIZE, 0x0010_0000);
        sys::reserve_guard(world::LUA_BASE + 0x1_0000, 0x0010_0000);
        sys::reserve_guard(stubs::VT_BASE + 0x1_0000, 0x0010_0000);
        exec::install_faults();
        world::init_arena();
        Env { img: Image::map(), an: Analyzer::new() }
    }
}

/// The world for a case; script bindings (luafn_*) get a well-formed lua_State as their argument.
fn lua_world(seed: u64, info: &FnInfo, e: &RegEntry) -> world::World {
    let mut w = world::make(seed, info);
    if e.name.starts_with("luafn_") {
        world::fill_lua(seed);
        w.stack[0] = world::LUA_BASE as u32;
        w.lua = true;
    }
    w
}

fn lua_bytes() -> &'static [u8] {
    unsafe { std::slice::from_raw_parts(world::LUA_BASE as *const u8, world::LUA_SIZE) }
}

/// The bytes of arena page `i` as they are now (it must be filled).
fn arena_page(i: usize) -> &'static [u8] {
    unsafe { std::slice::from_raw_parts((ARENA_BASE + i * world::PAGE) as *const u8, world::PAGE) }
}

/// Arena page `i` as `seed` makes it.
fn pristine_arena_page(seed: u64, i: usize) -> Vec<u8> {
    let mut v = vec![0u32; world::PAGE / 4];
    world::gen_page(seed, i, &mut v);
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn fault_name(f: (u32, u32)) -> String {
    match f.0 {
        sys::HANG => "hang (over the time limit)".to_string(),
        sys::STUB_FLOOD => "over 4096 callee calls".to_string(),
        sys::PANIC => format!("panic: {}", sys::PANIC_MSG.lock().map(|m| m.clone()).unwrap_or_default()),
        0xC000_0005 => format!("access violation at {:#x} (data {:#x})", f.1, sys::FAULT_DATA.load(std::sync::atomic::Ordering::SeqCst)),
        c => format!("exception {c:#x} at {:#x}", f.1),
    }
}

/// The page's bytes as a case starts: pristine plus the case's globals.
fn baseline(img: &Image, page: usize, globals: &[(usize, Vec<u8>)]) -> Vec<u8> {
    let o = page - image::BASE;
    let n = PAGE.min(image::SIZE - o);
    let mut v = img.pristine[o..o + n].to_vec();
    for (a, b) in globals {
        for (k, x) in b.iter().enumerate() {
            let at = a + k;
            if at >= page && at < page + n {
                v[at - page] = *x;
            }
        }
    }
    v
}

fn describe_call(c: &stubs::CallRec, info: &FnInfo) -> String {
    let t = info.callees.get(c.id as usize).map(|c| c.target).unwrap_or(0);
    let regs: Vec<String> = (0..8).filter(|&i| i != analysis::ESP).map(|i| format!("{}={:#x}", REG_NAMES[i], c.regs[i])).collect();
    format!("call {t:#x} depth {} {} stack {:x?}", c.depth, regs.join(" "), &c.stack[..4])
}

/// Two values passed to a callee agree when they are equal, or when both point into the run's own stack:
/// each is then the address of a local or an argument slot of its function, and Rust code cannot
/// reproduce the original's frame layout.
fn same_arg(x: u32, y: u32) -> bool {
    // The run's stack, its own argument slots included (both serve as scratch; what a callee writes there is
    // compared separately as the stack above the return address).
    let local = |v: u32| (exec::STACK_BASE as u32..(exec::ESP_IN + 4 + 4 * exec::STACK_ARGS) as u32).contains(&v);
    // Two NaNs passed by value: x87 and SSE keep different payloads and no game code depends on them.
    let nan = |v: u32| v & 0x7F80_0000 == 0x7F80_0000 && v & 0x007F_FFFF != 0;
    x == y || (local(x) && local(y)) || (nan(x) && nan(y))
}

/// Everything compared for one case; empty when the two runs agree.
fn compare(a: &RunResult, b: &RunResult, info: &FnInfo) -> Vec<String> {
    let mut d: Vec<String> = Vec::new();
    for i in 0..8 {
        if i == analysis::ESP {
            continue;
        }
        if (i == analysis::ECX || i == analysis::EDX) && a.poison.contains(&a.regs[i]) {
            continue; // the original left a value a callee clobbered there; nobody can depend on it
        }
        if a.regs[i] != b.regs[i] {
            d.push(format!("{}: original {:#010x}, port {:#010x}", REG_NAMES[i], a.regs[i], b.regs[i]));
        }
    }
    // A run that ended in a tail jump: its ESP is whatever the unknown callee would pop.
    let exit = exec::after_call as *const () as usize as u32;
    let tail = a.calls.last().is_some_and(|c| c.ret == exit);
    if a.esp != b.esp && !tail {
        d.push(format!("esp after return: original {:#x}, port {:#x}", a.esp, b.esp));
    }
    if a.x87_depth != b.x87_depth {
        d.push(format!("x87 depth: original {}, port {}", a.x87_depth, b.x87_depth));
    } else if a.x87_depth > 0 && a.st0 != b.st0 {
        d.push(format!("ST0: original {:02x?}, port {:02x?}", a.st0, b.st0));
    }
    for i in 0..8 {
        if a.xmm[i] != b.xmm[i] {
            d.push(format!("xmm{i}: original {:08x?}, port {:08x?}", a.xmm[i], b.xmm[i]));
        }
    }
    for k in 0..exec::STACK_ARGS {
        if a.stack_above[k] != b.stack_above[k] {
            d.push(format!("stack arg {k}: original {:#x}, port {:#x}", a.stack_above[k], b.stack_above[k]));
        }
    }
    // The ordered callee calls.
    let n = a.calls.len().min(b.calls.len());
    let mut shown = 0;
    for i in 0..n {
        let (x, y) = (&a.calls[i], &b.calls[i]);
        let callee = info.callees.get(x.id as usize);
        let mut why = Vec::new();
        if x.id != y.id {
            why.push("different callee".to_string());
        } else if let Some(c) = callee {
            for r in 0..8 {
                if r != analysis::ESP && c.live_in & (1 << r) != 0 && !same_arg(x.regs[r], y.regs[r]) {
                    why.push(format!("{} {:#x} vs {:#x}", REG_NAMES[r], x.regs[r], y.regs[r]));
                }
            }
            if x.depth != y.depth {
                why.push(format!("x87 depth {} vs {}", x.depth, y.depth));
            }
            // An indirect call compares the dwords its own site pops (the original's site), not the largest site's.
            let n = if c.indirect && x.ret == exit {
                // A tail jump: the callee takes the caller's own arguments (and returns to the caller). Compare
                // what it sees above its return address: the function's own argument words (at least 4 for a
                // cdecl function, whose count the judge cannot know).
                (info.own_ret_n as usize / 4).max(4)
            } else if c.indirect && x.pop != u16::MAX {
                x.pop as usize / 4
            } else {
                c.nargs
            };
            for k in 0..n.min(stubs::NSTACK) {
                if !same_arg(x.stack[k], y.stack[k]) {
                    why.push(format!("stack arg {k} {:#x} vs {:#x}", x.stack[k], y.stack[k]));
                }
            }
        }
        if !why.is_empty() && shown < 3 {
            shown += 1;
            d.push(format!(
                "callee call #{i}: {}\n      original: {}\n      port:     {}",
                why.join(", "),
                describe_call(x, info),
                describe_call(y, info)
            ));
        }
    }
    if a.calls.len() != b.calls.len() {
        let extra = if a.calls.len() > b.calls.len() { ("original", &a.calls[n]) } else { ("port", &b.calls[n]) };
        d.push(format!(
            "callee call count: original {}, port {}; first extra call is the {}'s: {}",
            a.calls.len(),
            b.calls.len(),
            extra.0,
            describe_call(extra.1, info)
        ));
    }
    d
}

fn diff_bytes(label: &str, base: usize, a: &[u8], b: &[u8], out: &mut Vec<String>) {
    let mut shown = 0;
    let mut i = 0;
    while i < a.len() && shown < 4 {
        if a[i] != b[i] {
            let s = i & !3;
            let e = (s + 4).min(a.len());
            out.push(format!("{label} {:#x}: original {:02x?}, port {:02x?}", base + s, &a[s..e], &b[s..e]));
            shown += 1;
            i = s + 4;
        } else {
            i += 1;
        }
    }
}

pub(crate) enum CaseResult {
    BothFault,
    Same,
    Differ(Vec<String>),
}

/// One case, both sides. A difference on a world where the original touched the judge's own memory (a computed
/// address outside the world that happens to be mapped) is not a verdict: it counts as a crash on both sides.
pub(crate) fn run_case(env: &mut Env, e: &RegEntry, info: &FnInfo, seed: u64, verbose: bool, w: &world::World) -> CaseResult {
    let r = run_case_raw(env, e, info, seed, verbose, w);
    if matches!(r, CaseResult::Differ(_)) && repair::touches_host(env, e, info, seed, w) {
        if verbose {
            println!("    seed {seed:#x}: the original read the judge's own memory; not counted");
        }
        return CaseResult::BothFault;
    }
    r
}

fn run_case_raw(env: &mut Env, e: &RegEntry, info: &FnInfo, seed: u64, verbose: bool, w: &world::World) -> CaseResult {
    if verbose {
        // Printed before the runs, so a case that kills the judge can be found.
        println!("    seed {seed:#x} starts");
    }
    let mut t = std::time::Instant::now();
    if w.lua {
        world::fill_lua(seed);
    }
    world::fill_arena(seed);
    prof(0, &mut t);
    stubs::reset_vtables(&info.indirect_sites);
    prof(1, &mut t);
    for (a, b) in &w.globals {
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), *a as *mut u8, b.len()) };
    }
    image::reset_watch();
    prof(2, &mut t);
    sys::ORIGINAL.store(true, std::sync::atomic::Ordering::SeqCst);
    let a = exec::run(e.addr, w, seed);
    sys::ORIGINAL.store(false, std::sync::atomic::Ordering::SeqCst);
    prof(3, &mut t);
    let dirty_a = image::dirty_pages();
    prof(2, &mut t);
    let saved_a: Vec<(usize, Vec<u8>)> = dirty_a
        .iter()
        .map(|&p| (p, unsafe { std::slice::from_raw_parts(p as *const u8, PAGE.min(image::BASE + image::SIZE - p)) }.to_vec()))
        .collect();
    let arena_a: Vec<(usize, Vec<u8>)> = world::touched_pages().into_iter().map(|i| (i, arena_page(i).to_vec())).collect();
    let lua_a: Vec<u8> = if w.lua { lua_bytes().to_vec() } else { Vec::new() };
    if w.lua {
        world::fill_lua(seed);
    }
    // Put the world back.
    world::fill_arena(seed);
    stubs::reset_vtables(&info.indirect_sites);
    for &p in &dirty_a {
        env.img.restore_page(p);
    }
    for (ad, b) in &w.globals {
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), *ad as *mut u8, b.len()) };
    }
    image::reset_watch();
    prof(1, &mut t);
    stubs::set_orig_pops(&a.calls);
    unsafe { stubs::PORT_RUN = true };
    let b = exec::run(e.thunk, w, seed);
    unsafe { stubs::PORT_RUN = false };
    prof(3, &mut t);
    let dirty_b = image::dirty_pages();
    prof(2, &mut t);

    let result = (|| {
        if verbose {
            println!(
                "    seed {seed:#x}: original {} / port {}, {} / {} callee calls",
                a.fault.map(fault_name).unwrap_or_else(|| "ok".into()),
                b.fault.map(fault_name).unwrap_or_else(|| "ok".into()),
                a.calls.len(),
                b.calls.len()
            );
        }
        if let Some(f) = b.fault {
            if f.0 == sys::PANIC {
                // The original cannot panic; and a panic leaves the process in a state where the next one aborts.
                return CaseResult::Differ(vec![format!("the port faulted ({}) but the original {}", fault_name(f), a.fault.map(|_| "faulted too").unwrap_or("ran to the end"))]);
            }
        }
        // One side over the time limit: on worlds with absurd loop counts which side gets there first is a
        // race of wall-clock speed, not a difference in what the code does. Not counted, like a crash on both.
        let hang = |f: Option<(u32, u32)>| f.is_some_and(|f| f.0 == sys::HANG);
        if hang(a.fault) || hang(b.fault) {
            return CaseResult::BothFault;
        }
        match (a.fault, b.fault) {
            (Some(_), Some(_)) => return CaseResult::BothFault,
            (Some(f), None) => {
                return CaseResult::Differ(vec![format!("the original faulted ({}) but the port ran to the end", fault_name(f))]);
            }
            (None, Some(f)) => {
                return CaseResult::Differ(vec![format!("the port faulted ({}) but the original ran to the end", fault_name(f))]);
            }
            _ => {}
        }
        let mut d = compare(&a, &b, info);
        if w.lua && lua_a.as_slice() != lua_bytes() {
            diff_bytes("lua state", world::LUA_BASE, &lua_a, lua_bytes(), &mut d);
        }
        let touched_b = world::touched_pages();
        let mut ipages: Vec<usize> = arena_a.iter().map(|(i, _)| *i).chain(touched_b.iter().copied()).collect();
        ipages.sort_unstable();
        ipages.dedup();
        for i in ipages {
            let pa = arena_a.iter().find(|(k, _)| *k == i).map(|(_, v)| v.clone()).unwrap_or_else(|| pristine_arena_page(seed, i));
            let mut pb = if touched_b.contains(&i) { arena_page(i).to_vec() } else { pristine_arena_page(seed, i) };
            // The fake TLS block: the port's own Rust thread-locals live there too (same TLS slot as the game's),
            // so only the words the original changed are compared.
            if ARENA_BASE + i * world::PAGE == exec::TLS_BLOCK {
                let p0 = pristine_arena_page(seed, i);
                for k in (0..pb.len()).step_by(4) {
                    if pa[k..k + 4] == p0[k..k + 4] {
                        pb[k..k + 4].copy_from_slice(&pa[k..k + 4]);
                    }
                }
            }
            if pa != pb {
                diff_bytes("arena", ARENA_BASE + i * world::PAGE, &pa, &pb, &mut d);
            }
        }
        let mut pages: Vec<usize> = dirty_a.iter().chain(dirty_b.iter()).copied().collect();
        pages.sort_unstable();
        pages.dedup();
        let mut shown = 0;
        for p in pages {
            if shown >= 4 {
                break;
            }
            let base = baseline(&env.img, p, &w.globals);
            let ca = saved_a.iter().find(|(q, _)| *q == p).map(|(_, v)| v.as_slice()).unwrap_or(&base);
            let cb: &[u8] = if dirty_b.contains(&p) {
                unsafe { std::slice::from_raw_parts(p as *const u8, base.len()) }
            } else {
                &base
            };
            if ca != cb {
                let before = d.len();
                diff_bytes("image", p, ca, cb, &mut d);
                shown += d.len() - before;
            }
        }
        if d.is_empty() { CaseResult::Same } else { CaseResult::Differ(d) }
    })();

    // Leave the image clean for the next case.
    for &p in &dirty_b {
        env.img.restore_page(p);
    }
    for (ad, b) in &w.globals {
        let page = *ad & !(PAGE - 1);
        let _ = b;
        env.img.restore_page(page);
        let last = (*ad + b.len() - 1) & !(PAGE - 1);
        if last != page {
            env.img.restore_page(last);
        }
    }
    image::reset_watch();
    prof(4, &mut t);
    result
}

/// Coverage comes from a third, traced run of the original on the same world, only for cases that matched: the trap
/// flag's exception frames land on the test stack and would change what the compared runs see in uninitialised locals.
pub(crate) fn cover_pass(env: &mut Env, e: &RegEntry, info: &FnInfo, seed: u64, w: &world::World, c: &mut [bool]) -> Vec<bool> {
    unsafe { sys::HIT = [false; 4096] };
    sys::TRACE.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = run_world(env, e, info, seed, w);
    sys::TRACE.store(false, std::sync::atomic::Ordering::SeqCst);
    let hits: Vec<bool> = unsafe { sys::HIT[..info.blocks.len().min(4096)].to_vec() };
    for (k, h) in hits.iter().enumerate() {
        if *h && k < c.len() {
            c[k] = true;
        }
    }
    hits
}

/// Run only the original bytes on `seed`'s world (arena from `arena`), then put memory back.
fn run_original(env: &mut Env, e: &RegEntry, info: &FnInfo, seed: u64) -> RunResult {
    let w = lua_world(seed, info, e);
    run_world(env, e, info, seed, &w)
}

/// Run only the original bytes on world `w`, then put memory back.
pub(crate) fn run_world(env: &mut Env, e: &RegEntry, info: &FnInfo, seed: u64, w: &world::World) -> RunResult {
    if w.lua {
        world::fill_lua(seed);
    }
    world::fill_arena(seed);
    stubs::reset_vtables(&info.indirect_sites);
    for (a, b) in &w.globals {
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), *a as *mut u8, b.len()) };
    }
    image::reset_watch();
    sys::ORIGINAL.store(true, std::sync::atomic::Ordering::SeqCst);
    let r = exec::run(e.addr, w, seed);
    sys::ORIGINAL.store(false, std::sync::atomic::Ordering::SeqCst);
    for p in image::dirty_pages() {
        env.img.restore_page(p);
    }
    for (ad, b) in &w.globals {
        env.img.restore_page(*ad & !(PAGE - 1));
        env.img.restore_page((*ad + b.len() - 1) & !(PAGE - 1));
    }
    image::reset_watch();
    r
}

/// Seeds the calibration runs use (the first judging cases).
const CAL_SEEDS: u32 = 32;

#[derive(Clone, Copy)]
enum Knob {
    /// An indirect call site (index into `indirect_sites`).
    Site(usize),
    /// A direct callee whose `ret N` is a guess (callee id).
    Ret(usize),
}

/// Pop counts the analysis can only guess (indirect call sites, import thunks): try each candidate on the
/// original alone and keep the one with which it most often returns with a balanced stack. A wrong pop count
/// makes the original misalign its own stack and fault, which used to show up as "the original faulted but the
/// port ran to the end". Ties keep the analysis's value. Returns a note, empty when nothing changed.
fn calibrate(env: &mut Env, e: &RegEntry, info: &mut FnInfo, o: &Opts) -> String {
    let mut knobs: Vec<Knob> = (0..info.indirect_sites.len()).map(Knob::Site).collect();
    knobs.extend(info.callees.iter().enumerate().filter(|(_, c)| c.ret_uncertain).map(|(i, _)| Knob::Ret(i)));
    if knobs.is_empty() || std::env::var("SR2J_NOCAL").is_ok() {
        return String::new();
    }
    let t0 = std::time::Instant::now();
    let all_seeds: Vec<u64> =
        (0..CAL_SEEDS).map(|case| splitmix(o.seed ^ (e.addr as u64).wrapping_mul(0x9E37_79B9) ^ ((case as u64) << 40))).collect();
    let want = (exec::ESP_IN + 4) as u32 + info.own_ret_n;
    // Worlds where the original hangs (each costs the full time limit) or dies before any callee call say
    // nothing about pop counts: leave them out.
    let mut seeds = Vec::new();
    for &s in &all_seeds {
        let r = run_original(env, e, info, s);
        let hang = r.fault.is_some_and(|f| f.0 == sys::HANG || f.0 == sys::STUB_FLOOD);
        if !hang && (r.fault.is_none() || !r.calls.is_empty()) {
            seeds.push(s);
        }
    }
    let n_seeds = seeds.len() as u32;
    if n_seeds == 0 {
        return String::new();
    }
    let score = |env: &mut Env, info: &FnInfo| -> u32 {
        let mut n = 0;
        for &s in seeds.iter() {
            let r = run_original(env, e, info, s);
            if r.fault.is_none() && r.esp == want {
                n += 1;
            }
        }
        n
    };
    let get = |info: &FnInfo, k: Knob| -> u16 {
        match k {
            Knob::Site(i) => info.indirect_sites[i].1,
            Knob::Ret(i) => info.callees[i].ret_n as u16,
        }
    };
    let set = |info: &mut FnInfo, k: Knob, v: u16| match k {
        Knob::Site(i) => info.indirect_sites[i].1 = v,
        Knob::Ret(i) => {
            info.callees[i].ret_n = v as u32;
            stubs::set_ret(i, v);
        }
    };
    let before: Vec<u16> = knobs.iter().map(|&k| get(info, k)).collect();
    let mut best = score(env, info);
    let start = best;
    'passes: for _ in 0..2 {
        for &k in &knobs {
            if best == n_seeds || t0.elapsed().as_secs() >= 20 {
                break 'passes;
            }
            let cur = get(info, k);
            let mut keep = cur;
            // Never more than was pushed for the call: a larger pop can leave ESP pointing at unmapped memory,
            // where Windows cannot even report the fault and kills the judge.
            let bound = match k {
                Knob::Site(i) => info.site_push_bound[i],
                Knob::Ret(i) => info.callees[i].push_bound,
            }
            .min(0x40);
            for v in (0..=bound).step_by(4) {
                if v == cur || t0.elapsed().as_secs() >= 20 {
                    continue;
                }
                set(info, k, v);
                if std::env::var("SR2J_CALDBG").is_ok() {
                    println!("cal try {} = {v}", match k { Knob::Site(i) => format!("site {i}"), Knob::Ret(i) => format!("ret {i}") });
                }
                let sc = score(env, info);
                if sc > best {
                    best = sc;
                    keep = v;
                }
            }
            set(info, k, keep);
        }
    }
    let mut changed = Vec::new();
    for (j, &k) in knobs.iter().enumerate() {
        let now = get(info, k);
        if now != before[j] {
            let what = match k {
                Knob::Site(i) => format!("call site ret {:#x}", info.indirect_sites[i].0),
                Knob::Ret(i) => format!("callee {:#x}", info.callees[i].target),
            };
            changed.push(format!("{what}: pops {} -> {}", before[j], now));
            if let Knob::Ret(i) = k {
                let c = &mut info.callees[i];
                c.nargs = c.nargs.max(now as usize / 4);
            }
        }
    }
    if changed.is_empty() {
        return String::new();
    }
    // The shared indirect stubs compare as many stack dwords as the largest pop.
    let most = info.indirect_sites.iter().map(|s| s.1 as usize / 4).max().unwrap_or(0);
    for c in info.callees.iter_mut().filter(|c| c.indirect) {
        c.nargs = most;
    }
    format!("calibrated pop counts ({start} -> {best} of {n_seeds} balanced original runs): {}", changed.join(", "))
}

pub fn judge(env: &mut Env, e: &RegEntry, o: &Opts) -> Verdict {
    let mut v = Verdict { status: Status::Error, cases: 0, ok: 0, both_fault: 0, diffs: Vec::new(), note: String::new(), kinds: Vec::new(), covered: (0, 0), repaired: 0, rescued: 0 };
    let len = e.body.len();
    if len < 5 || !image::in_image(e.addr) || !image::in_image(e.addr + len - 1) {
        v.note = "bad address or body".into();
        return v;
    }
    if env.img.orig(e.addr, len) != e.body.as_slice() {
        // A patch an earlier port left behind would show up here: start again from the file first.
        env.img.reload();
    }
    if env.img.orig(e.addr, len) != e.body.as_slice() {
        v.note = "the pinned body differs from the exe's bytes".into();
        return v;
    }
    // The pinned body must hold the whole function: no instruction reachable from the entry may run on past its end.
    if let Some(at) = runs_off_end(e.addr, &e.body) {
        v.note = format!("the pinned body ({len} bytes) ends inside the function: the instruction at {at:#x} runs on past {:#x}", e.addr + len);
        return v;
    }
    let mut info = env.an.analyze(&env.img, e.addr, &e.body);
    exec::USE_TLS.store(reads_tls(e.addr, &e.body), std::sync::atomic::Ordering::Relaxed);
    if o.verbose {
        for c in &info.callees {
            println!("    callee {:#x} ret_n {} nargs {} indirect {} import {} jmp {}", c.target, c.ret_n, c.nargs, c.indirect, c.import, c.via_jmp);
        }
    }
    // The callee patches must not touch each other or the body.
    let mut targets: Vec<usize> = info.callees.iter().filter(|c| !c.indirect).map(|c| c.target).collect();
    targets.sort_unstable();
    for w in targets.windows(2) {
        if w[1] < w[0] + 5 {
            v.note = format!("callees {:#x} and {:#x} are closer than 5 bytes", w[0], w[1]);
            return v;
        }
    }
    if targets.iter().any(|&t| t + 5 > e.addr && t < e.addr + len) {
        v.note = "a callee entry overlaps the function's own body".into();
        return v;
    }
    let saved: Vec<(usize, [u8; 5])> =
        targets.iter().map(|&t| (t, env.img.orig(t, 5).try_into().unwrap())).collect();
    if let Err(m) = stubs::install(&mut env.img, &info.callees) {
        v.note = m;
        return v;
    }
    // Containment: only the function's own pages and the stubbed callee entries stay executable, so a jump
    // through a data table into real, unstubbed game code faults (on both sides) instead of running it.
    let mut exec_pages: Vec<usize> = (e.addr & !(PAGE - 1)..e.addr + len).step_by(PAGE).collect();
    for &t in &targets {
        exec_pages.push(t & !(PAGE - 1));
        exec_pages.push((t + 4) & !(PAGE - 1));
    }
    exec_pages.push(analysis::CHKSTK & !(PAGE - 1));
    exec_pages.sort_unstable();
    exec_pages.dedup();
    sys::protect_text(&exec_pages, false);
    v.status = Status::Pass;
    let mut notes = Vec::new();
    if info.indirect_calls > 0 {
        notes.push(format!("{} indirect call site(s), stubbed through the vtable page", info.indirect_calls));
    }
    let cal = calibrate(env, e, &mut info, o);
    if !cal.is_empty() {
        notes.push(cal);
    }
    // Run at least `o.cases` cases; while fewer than MIN_CLEAN of them ran without faulting, keep going (up to
    // ten times as many cases, 30 seconds), so pointer-chasing functions still get enough real comparisons.
    let mut covered = vec![false; info.blocks.len().min(4096)];
    unsafe {
        sys::LEADERS = info.blocks.clone();
        sys::TRACE_LO = e.addr as u32;
        sys::TRACE_HI = (e.addr + len) as u32;
    }
    let no_trace = std::env::var("SR2J_NOTRACE").is_ok();
    let no_repair = std::env::var("SR2J_NOREPAIR").is_ok();
    let mut pool: Vec<(u64, world::World)> = Vec::new();
    let mut paths: std::collections::HashSet<Vec<bool>> = std::collections::HashSet::new();
    let mut rescues = 0u32;
    const MIN_CLEAN: u32 = 40;
    const INC_CLEAN: u32 = 20;
    let t0 = std::time::Instant::now();
    let max_cases = o.cases.saturating_mul(10);
    for case in 0..max_cases {
        if case >= o.cases && (v.ok >= MIN_CLEAN || t0.elapsed().as_secs() >= 30) {
            break;
        }
        let seed = splitmix(o.seed ^ (e.addr as u64).wrapping_mul(0x9E37_79B9) ^ ((case as u64) << 40));
        v.cases += 1;
        // Coverage: the first 400 cases trace the original; blocks count once a clean case reached them.
        let want_cov = case < 400 && !info.blocks.is_empty() && !no_trace;
        let mut w = lua_world(seed, &info, e);
        let mut res = run_case(env, e, &info, seed, o.verbose, &w);
        // Both crashed: repair the world (valid pointers where the original's crash came from) and run it again.
        if matches!(res, CaseResult::BothFault) && !no_repair && repair::repair(env, e, &info, seed, &mut w) > 0 {
            v.repaired += 1;
            res = run_case(env, e, &info, seed, o.verbose, &w);
        }
        // Still crashing on both sides and too few clean cases: search for a world that gets through.
        if matches!(res, CaseResult::BothFault) && !no_repair && v.ok < MIN_CLEAN && rescues < 24 && t0.elapsed().as_secs() < 20 {
            rescues += 1;
            if let Some(r) = repair::rescue(env, e, &info, seed, &mut w, 48) {
                v.rescued += 1;
                res = r;
            }
        }
        // The steering pool keeps clean worlds that took a path no kept world took (their deeper comparisons
        // are the hints that reach further), plus the first few.
        if matches!(res, CaseResult::Same) {
            let path = if want_cov { cover_pass(env, e, &info, seed, &w, &mut covered) } else { Vec::new() };
            if pool.len() < 8 || (pool.len() < 64 && paths.insert(path)) {
                pool.push((seed, w.clone()));
            }
        }
        match res {
            CaseResult::BothFault => v.both_fault += 1,
            CaseResult::Same => v.ok += 1,
            CaseResult::Differ(d) => {
                v.status = Status::Fail;
                v.diffs = std::iter::once(format!("case {case}, seed {seed:#x} (rerun with --seed {} --cases {})", o.seed, case + 1))
                    .chain(d)
                    .collect();
                v.kinds = kinds_of(&v.diffs);
                break;
            }
        }
    }
    // Steering: clean worlds mutated one read location at a time towards the blocks no clean case reached.
    // Too few clean cases: clean worlds from steering count too (each is a mutated clean world, fully compared).
    let need = INC_CLEAN.saturating_sub(v.ok);
    let mut steered_clean = 0;
    if v.status == Status::Pass && !no_trace && !pool.is_empty() && (covered.iter().any(|c| !*c) || need > 0) && std::env::var("SR2J_NOSTEER").is_err() {
        let st = repair::steer(env, e, &info, &mut pool, &mut covered, need);
        steered_clean = st.clean;
        if let Some((seed, d)) = st.fail {
            v.status = Status::Fail;
            v.diffs = std::iter::once(format!("a steered world of seed {seed:#x} (a mutated clean case)")).chain(d).collect();
            v.kinds = kinds_of(&v.diffs);
        }
        if st.tries > 0 {
            notes.push(format!("steering: {} tries, {} reached new blocks", st.tries, st.gained));
        }
    }
    sys::protect_text(&exec_pages, true);
    stubs::remove(&mut env.img, &saved);
    image::reset_watch();
    if v.status == Status::Pass && v.ok < INC_CLEAN && v.ok + steered_clean >= INC_CLEAN {
        notes.push(format!("{} clean cases plus {steered_clean} clean steered worlds", v.ok));
    } else if v.status == Status::Pass && v.ok < INC_CLEAN {
        v.status = Status::Inconclusive;
        notes.push(format!(
            "only {} of {} cases ran without faulting ({:.0}% fault rate, both sides; {INC_CLEAN} needed)",
            v.ok,
            v.cases,
            100.0 * v.both_fault as f64 / v.cases.max(1) as f64
        ));
    }
    if v.repaired > 0 {
        notes.push(format!("{} crashing worlds repaired", v.repaired));
    }
    if v.rescued > 0 {
        notes.push(format!("{} crashing worlds rescued by search", v.rescued));
    }
    let nb = covered.len();
    let nc = covered.iter().filter(|x| **x).count();
    v.covered = (nc as u32, nb as u32);
    // A pass that compared less than half of a branching function is not a pass.
    if v.status == Status::Pass && nb >= 4 && nc * 2 < nb {
        v.status = Status::Inconclusive;
        notes.push(format!("low coverage: clean cases reached only {nc} of {nb} blocks"));
    } else if nb > 0 {
        notes.push(format!("covered {nc} of {nb} blocks in clean cases"));
    }
    if nb > 0 {
        if o.verbose {
            let missed: Vec<String> = info.blocks.iter().zip(&covered).filter(|(_, c)| !**c).map(|(b, _)| format!("{b:#x}")).collect();
            println!("    blocks not reached in a clean case: {}", missed.join(" "));
        }
    }
    v.note = notes.join("; ");
    if std::env::var("SR2J_PROF").is_ok() {
        let p: Vec<u64> = PROF.iter().map(|x| x.load(std::sync::atomic::Ordering::Relaxed) / 1000).collect();
        println!("prof ms: world {} arena-copies {} write-watch {} runs {} compare+restore {}", p[0], p[1], p[2], p[3], p[4]);
    }
    v
}

/// The first instruction reachable from the entry (following branches inside the body) that runs on past the end of
/// the body: it falls through the end, or is cut off by it.
fn runs_off_end(addr: usize, body: &[u8]) -> Option<usize> {
    use iced_x86::{Decoder, DecoderOptions, FlowControl as F, Instruction, OpKind};
    let end = addr + body.len();
    let mut seen = std::collections::BTreeSet::new();
    let mut work = vec![addr];
    while let Some(mut ip) = work.pop() {
        loop {
            if ip < addr || ip >= end || !seen.insert(ip) {
                break;
            }
            let mut d = Decoder::with_ip(32, &body[ip - addr..], ip as u64, DecoderOptions::NONE);
            let mut ins = Instruction::default();
            d.decode_out(&mut ins);
            if ins.is_invalid() || ins.next_ip() as usize > end {
                return Some(ip);
            }
            let next = ins.next_ip() as usize;
            let br = |ins: &Instruction| (ins.op0_kind() == OpKind::NearBranch32).then(|| ins.near_branch_target() as usize);
            match ins.flow_control() {
                F::Return | F::IndirectBranch | F::Interrupt | F::Exception => break,
                F::UnconditionalBranch => {
                    if let Some(t) = br(&ins) {
                        work.push(t);
                    }
                    break;
                }
                F::ConditionalBranch => {
                    if let Some(t) = br(&ins) {
                        work.push(t);
                    }
                }
                _ => {}
            }
            if ins.mnemonic() == iced_x86::Mnemonic::Int3 || ins.mnemonic() == iced_x86::Mnemonic::Ud2 {
                break;
            }
            if next == end {
                // A call as the last instruction is a call to a function that does not return.
                if ins.flow_control() == F::Call {
                    break;
                }
                return Some(ip);
            }
            ip = next;
        }
    }
    None
}

/// Whether the body reads the thread's TLS array (`mov reg, fs:[0x2C]`).
fn reads_tls(addr: usize, body: &[u8]) -> bool {
    use iced_x86::{Decoder, DecoderOptions, Register};
    let mut d = Decoder::with_ip(32, body, addr as u64, DecoderOptions::NONE);
    d.iter().any(|i| i.memory_segment() == Register::FS && i.memory_base() == Register::None && i.memory_displacement32() == 0x2C)
}
