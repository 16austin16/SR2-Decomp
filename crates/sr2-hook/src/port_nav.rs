//! Port module: five small nav / vehicle-AI leaves of doc 47 ("Port candidates"), checked
//! against the disassembly. Register-only readers, each behind a `pushad` thunk (all registers
//! come back as the caller left them except EAX, the result). For the first `SHADOW_CALLS` calls
//! of each port a relocated copy of the original runs on the same registers and its EAX is
//! compared with the Rust version's; on a mismatch the original's is kept.
//!
//! Also: nav_cell_scratch_record, vehicle_nav_query_mask, road_lane_by_index / _index / _filter_bit19_clear, nav_route_total_length (ST0 + EAX shadow).
//!
//! Also (callees called by address through `call_regs`): nav_cell_has_link_flag2 (exact leftover EAX),
//! nav_cell_walkable, nav_cell_to_node_ref (-> 0xA02C10), vehicle_ai_set_speed_override /
//! vehicle_ai_clear_speed_override (-> 0xB2B8A0, shadowed up to the call) and nav_route_clear
//! (-> 0xA18500, no shadow: the list free writes too much to snapshot).

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::portlib::*;
use crate::{detour, log};

const SHADOW_CALLS: u32 = 3000;
/// Chunk record table (0x866 entries).
const CHUNKS: usize = 0x00F7_AAE8;

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // esp is never read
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

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Regs {
    eax: u32,
    ecx: u32,
    edx: u32,
    ebx: u32,
    esi: u32,
    edi: u32,
    ebp: u32,
}

impl Regs {
    fn of(p: &Pushad) -> Regs {
        Regs { eax: p.eax, ecx: p.ecx, edx: p.edx, ebx: p.ebx, esi: p.esi, edi: p.edi, ebp: p.ebp }
    }
    fn get(&self, i: usize) -> u32 {
        [self.eax, self.ecx, self.edx, self.ebx, self.esi, self.edi, self.ebp][i]
    }
}

const REG_NAMES: [&str; 7] = ["eax", "ecx", "edx", "ebx", "esi", "edi", "ebp"];
const EAX: u8 = 1;
const ECX: u8 = 2;
const EDX: u8 = 4;
/// EBX / ESI / EDI / EBP: callee-saved in every original here.
const SAVED: u8 = 8 | 16 | 32 | 64;

#[repr(C)]
struct Block {
    f: u32,
    r: Regs,
    arg: u32,
    esp: u32,
    st0: f64,
    want_st0: u32,
}

/// Call `f` with all seven registers from `r`, then capture all seven back into `r`.
unsafe fn call_full(f: usize, r: &mut Regs, arg: u32, want_st0: bool) -> f64 {
    let mut b = Block { f: f as u32, r: *r, arg, esp: 0, st0: 0.0, want_st0: want_st0 as u32 };
    unsafe {
        std::arch::asm!(
            "push ebp", "push ebx", "push esi", "push edi",
            "mov [eax + 36], esp",
            "push eax",
            "push eax",
            "push dword ptr [eax]",
            "push dword ptr [eax + 32]",
            "mov ecx, [eax + 8]", "mov edx, [eax + 12]", "mov ebx, [eax + 16]",
            "mov esi, [eax + 20]", "mov edi, [eax + 24]", "mov ebp, [eax + 28]",
            "mov eax, [eax + 4]",
            "call dword ptr [esp + 4]",
            "push ebx",
            "mov ebx, [esp + 12]",
            "mov [ebx + 4], eax", "mov [ebx + 8], ecx", "mov [ebx + 12], edx",
            "mov [ebx + 20], esi", "mov [ebx + 24], edi", "mov [ebx + 28], ebp",
            "pop dword ptr [ebx + 16]",
            "cmp dword ptr [ebx + 48], 0",
            "je 2f",
            "fstp qword ptr [ebx + 40]",
            "2:",
            "mov esp, [ebx + 36]",
            "pop edi", "pop esi", "pop ebx", "pop ebp",
            inout("eax") &mut b as *mut Block => _,
            lateout("ecx") _,
            lateout("edx") _,
            clobber_abi("C"),
        );
    }
    *r = b.r;
    b.st0
}

macro_rules! regs_thunk {
    ($name:ident, $f:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            std::arch::naked_asm!(
                "sub esp, 128",
                "movups [esp], xmm0", "movups [esp + 16], xmm1", "movups [esp + 32], xmm2", "movups [esp + 48], xmm3",
                "movups [esp + 64], xmm4", "movups [esp + 80], xmm5", "movups [esp + 96], xmm6", "movups [esp + 112], xmm7",
                "pushad",
                "mov eax, esp",
                "lea ecx, [esp + 164]",
                "push ecx",
                "push eax",
                "call {f}",
                "add esp, 8",
                "popad",
                "movups xmm0, [esp]", "movups xmm1, [esp + 16]", "movups xmm2, [esp + 32]", "movups xmm3, [esp + 48]",
                "movups xmm4, [esp + 64]", "movups xmm5, [esp + 80]", "movups xmm6, [esp + 96]", "movups xmm7, [esp + 112]",
                "add esp, 128",
                "ret",
                f = sym $f,
            )
        }
    };
}

struct Port {
    name: &'static str,
    addr: usize,
    /// Registers the original leaves unchanged on every path (checked in the shadow).
    preserved: u8,
    calls: AtomicU32,
    mismatches: AtomicU32,
    original: AtomicUsize,
}

const fn port(name: &'static str, addr: usize, preserved: u8) -> Port {
    Port { name, addr, preserved, calls: AtomicU32::new(0), mismatches: AtomicU32::new(0), original: AtomicUsize::new(0) }
}

const NODE_REF_TO_CELL: usize = 0;
const CELL_CHUNK_RECORD: usize = 1;
const LINK_FLAGS_TO_MASK: usize = 2;
const ROUTE_CURRENT_ENTRY: usize = 3;
const ORDER_IN_0_1_3: usize = 4;
const SCRATCH_RECORD: usize = 5;
const QUERY_MASK: usize = 6;
const LANE_BY_INDEX: usize = 7;
const LANE_INDEX: usize = 8;
const LANE_FILTER: usize = 9;
const ROUTE_TOTAL_LENGTH: usize = 10;
const HAS_LINK_FLAG2: usize = 11;
const CELL_WALKABLE: usize = 12;
const CELL_TO_NODE_REF: usize = 13;
const SET_SPEED_OVERRIDE: usize = 14;
const CLEAR_SPEED_OVERRIDE: usize = 15;
const ROUTE_CLEAR: usize = 16;
const PAIR_MARK: usize = 17;
const PATH_RECYCLE: usize = 18;
const ROAD_RECYCLE: usize = 19;
const PATH_FREE_ALL: usize = 20;
const RECORD_FREE: usize = 21;
const LIST_FREE: usize = 22;
const CLAIM_ALLOC: usize = 23;
const CLAIM_FREE: usize = 24;
const CLAIM_ADD: usize = 25;
const CLAIM_REMOVE: usize = 26;
const ROUTE_PUSH: usize = 27;
const DETOUR_CREATE: usize = 28;
const DETOUR_DESTROY: usize = 29;
const RECORD_ALLOC: usize = 30;
const OBSTACLE_ALLOC: usize = 31;
const OBSTACLE_RELEASE: usize = 32;
const CHUNK_CELL_INDEX: usize = 33;
const CELL_LOCATE: usize = 34;
const SPLINE_EVAL_POS: usize = 35;
const SPLINE_EVAL_TANGENT: usize = 36;
const SPLINE_EVAL_2ND: usize = 37;
const HULL_RELEASE: usize = 38;
const ROAD_ROUTE_LEN: usize = 39;
const TRI_EDGE_SIDE: usize = 40;
const RECORD_VALID: usize = 41;
const PATH_REQ_INIT: usize = 42;
const LANES_ADD: usize = 43;
const BIND_CHUNK: usize = 44;
const HULL_BY_HANDLE: usize = 45;
const LINK_CLOSEST: usize = 46;
const SEGMENT_INTERSECT: usize = 47;
const QUERY_TREE_CB: usize = 48;
const QUERY_FILTER: usize = 49;
const QUERY_FIRST_HIT: usize = 50;
const ROAD_PROBE: usize = 51;
const FREE_PATH_LISTS: usize = 52;
const ROUTE_REFILL: usize = 53;
const PATH_MARK_ENDS: usize = 54;
const GOAL_INSTALL: usize = 55;
const COUNT: usize = R4_COUNT;
// @@R4_IDS_BEGIN
const SPLINE_ARC_LEN: usize = 56;
const SPLINE_PARAM_DIST: usize = 57;
const SPLINE_PARAM_CHECKED: usize = 58;
const SPLINE_CLOSEST: usize = 59;
const SPLINE_CLOSEST_TAN: usize = 60;
const SPLINE_CURVATURE: usize = 61;
const TRI_POINT_INSIDE: usize = 62;
const TRI_HEIGHT: usize = 63;
const TRI_CLOSEST: usize = 64;
const CELL_PROJECT: usize = 65;
const LANE_WALK_FWD: usize = 66;
const LANE_WALK_BACK: usize = 67;
const ROAD_QUERY: usize = 68;
const CB_NEAREST: usize = 69;
const CB_NEAREST_B: usize = 70;
const CB_COLLECT: usize = 71;
const CB_RANDOM: usize = 72;
const CB_RAY: usize = 73;
const CB_SEGDIST: usize = 74;
const R4_COUNT: usize = 75;
const R4_NO_SHADOW: [usize; 4] = [LANE_WALK_FWD, LANE_WALK_BACK, ROAD_QUERY, CB_RANDOM];
// @@R4_IDS_END

const ROAD_PATH_RECYCLE_ADDR: usize = 0x00B1_CCD0;
const NAV_ROUTE_CLEAR_ADDR: usize = 0x00A1_F730;
const NAV_ROUTE_PUSH_ADDR: usize = 0x00A1_F770;
const NAV_PATH_SETUP_ADDR: usize = 0x00A1_21B0;
const NAV_PATH_FINISH_ADDR: usize = 0x00A1_1520;
const NAV_GOAL_HOOK_ADDR: usize = 0x0068_3FB0;
const NAV_GOAL_COMMIT_ADDR: usize = 0x00B2_C220;
/// Ports without a shadow copy (their callees rewrite rings / pools that cannot be snapshotted).
const NO_SHADOW: [usize; 8] = [ROUTE_CLEAR, HULL_RELEASE, HULL_BY_HANDLE, ROAD_PROBE, FREE_PATH_LISTS, ROUTE_REFILL, PATH_MARK_ENDS, GOAL_INSTALL];

const NAV_CELL_HAS_LINK_FLAG2: usize = 0x00A0_5460;
const NAV_CELL_LOCATE: usize = 0x00A0_2C10;
const NAV_ROUTE_LIST_FREE: usize = 0x00A1_8500;
const AI_SET_FORCE_FLAG: usize = 0x00B2_B8A0;
const MEMMOVE: usize = 0x00C9_6060;
const NAV_PATH_RECYCLE: usize = 0x00A1_5B20;
const NAV_ROUTE_RECORD_FREE: usize = 0x00A1_8460;

static PORTS: [Port; COUNT] = [
    port("nav_node_ref_to_cell", 0x00A0_51D0, SAVED),
    port("nav_cell_chunk_record", 0x00A0_5370, ECX | EDX | SAVED),
    port("nav_link_flags_to_mask", 0x00A0_4A10, EDX | SAVED),
    port("nav_route_current_entry", 0x00A1_F610, ECX | SAVED),
    port("vehicle_ai_order_in_0_1_3", 0x00B2_DC20, ECX | EDX | SAVED),
    port("nav_cell_scratch_record", 0x00A0_2A90, EDX | SAVED),
    port("vehicle_nav_query_mask", 0x00B2_6530, ECX | EDX | SAVED),
    port("road_lane_by_index", 0x00A8_ABE0, SAVED),
    port("road_lane_index", 0x00A8_ABA0, ECX | SAVED),
    port("road_lane_filter_bit19_clear", 0x00A8_AB80, ECX | EDX | SAVED),
    port("nav_route_total_length", 0x00A1_9460, ECX | EDX | SAVED),
    port("nav_cell_has_link_flag2", 0x00A0_5460, SAVED),
    port("nav_cell_walkable", 0x00A0_49F0, SAVED),
    port("nav_cell_to_node_ref", 0x00A0_5250, SAVED),
    port("vehicle_ai_set_speed_override", 0x00B2_74F0, ECX | EDX | SAVED),
    port("vehicle_ai_clear_speed_override", 0x00B2_7530, ECX | EDX | SAVED),
    port("nav_route_clear", 0x00A1_F730, 0),
    port("nav_cell_pair_mark", 0x00A0_2EA0, ECX | EDX | SAVED),
    port("nav_path_node_recycle", 0x00A1_5B20, EAX | SAVED),
    port("road_path_node_recycle", 0x00B1_CCD0, EAX | SAVED),
    port("nav_path_free_all", 0x00A1_5B00, SAVED),
    port("nav_route_record_free", 0x00A1_8460, ECX | SAVED),
    port("nav_route_list_free", 0x00A1_8500, SAVED),
    port("road_claim_alloc", 0x00A8_8D10, SAVED),
    port("road_claim_free", 0x00A8_8DB0, SAVED),
    port("road_lane_claim_add", 0x00A8_B6F0, ECX | SAVED),
    port("road_lane_claim_remove", 0x00A8_B7B0, SAVED),
    port("nav_route_push", 0x00A1_F770, SAVED),
    port("nav_detour_create", 0x00A0_DF80, SAVED),
    port("nav_detour_destroy", 0x00A0_E0C0, SAVED),
    port("nav_route_record_alloc", 0x00A1_7F90, SAVED),
    port("vehicle_ai_obstacle_record_alloc", 0x00B2_DB90, SAVED),
    port("vehicle_ai_obstacle_chain_release", 0x00B2_DC40, EAX | SAVED),
    port("nav_chunk_cell_index", 0x00A0_52D0, SAVED),
    port("nav_cell_locate", 0x00A0_2C10, ECX | SAVED),
    port("spline_eval_position", 0x00C0_3910, SAVED),
    port("spline_eval_tangent", 0x00C0_3AF0, SAVED),
    port("spline_eval_second_derivative", 0x00C0_3DC0, SAVED),
    port("nav_detour_release_hull", 0x00A0_AED0, SAVED),
    port("road_route_total_length", 0x00B1_EA90, SAVED),
    port("nav_tri_edge_side_xz", 0x00A0_F3D0, SAVED),
    port("nav_route_record_valid", 0x00A1_7F60, SAVED),
    port("nav_path_request_init", 0x00A1_3100, ECX | SAVED),
    port("road_lanes_add_neighbours", 0x00B1_E570, SAVED),
    port("road_network_bind_chunk_entries", 0x00A8_D970, SAVED),
    port("nav_detour_release_hull_by_handle", 0x00A0_E1D0, SAVED),
    port("nav_link_closest_point", 0x00A0_2CA0, ECX | SAVED),
    port("nav_segment_intersect_xz", 0x00A0_3C30, ECX | EDX | SAVED),
    port("road_query_tree_cb", 0x00A8_9A20, SAVED),
    port("road_query_filter", 0x00A8_9A50, SAVED),
    port("road_query_cb_first_hit", 0x00A8_9AB0, SAVED),
    port("road_network_probe", 0x00A8_A5D0, SAVED),
    port("vehicle_free_path_lists", 0x00B2_6130, SAVED),
    port("nav_route_refill_from_list", 0x00A1_8570, SAVED),
    port("nav_path_mark_ends", 0x00A1_3660, ECX | SAVED),
    port("vehicle_ai_goal_install", 0x00B2_EE60, ECX | SAVED),
// @@R4_PORTS_BEGIN
    port("spline_arc_length", 0x00C0_44D0, SAVED),
    port("spline_param_at_distance", 0x00A1_F130, SAVED),
    port("spline_param_at_distance_checked", 0x00A1_F3D0, SAVED),
    port("spline_closest_point", 0x00A1_ED20, SAVED),
    port("spline_closest_point_tangent", 0x00A1_EDA0, SAVED),
    port("spline_curvature", 0x00A1_F430, SAVED),
    port("nav_tri_point_inside_xz", 0x00A0_FDA0, SAVED),
    port("nav_tri_height_at", 0x00A0_4470, SAVED),
    port("nav_tri_closest_point_xz", 0x00A0_4180, SAVED),
    port("nav_cell_project_point", 0x00A0_40F0, SAVED),
    port("road_lane_walk_forward", 0x00A8_A8A0, SAVED),
    port("road_lane_walk_back", 0x00A8_A980, SAVED),
    port("road_network_query", 0x00A8_A3F0, SAVED),
    port("road_query_cb_nearest_lane", 0x00A8_9B00, SAVED),
    port("road_query_cb_nearest_lane_b", 0x00A8_9CC0, SAVED),
    port("road_query_cb_collect", 0x00A8_9E80, SAVED),
    port("road_query_cb_random_lane", 0x00A8_9FC0, SAVED),
    port("road_query_cb_ray_hit", 0x00A8_A130, SAVED),
    port("road_query_cb_segment_distance", 0x00A8_A250, SAVED),
// @@R4_PORTS_END
];

fn shadowing(id: usize) -> Option<(u32, usize)> {
    let p = &PORTS[id];
    let n = p.calls.fetch_add(1, Ordering::Relaxed);
    let orig = p.original.load(Ordering::Relaxed);
    if n == SHADOW_CALLS && orig != 0 {
        log(&format!("port_nav: {}: {SHADOW_CALLS} calls shadowed, {} mismatched", p.name, p.mismatches.load(Ordering::Relaxed)));
    }
    // after a disagreement the port keeps being checked (and the original's result keeps winning)
    (orig != 0 && (n < SHADOW_CALLS || p.mismatches.load(Ordering::Relaxed) > 0)).then_some((n, orig))
}

fn mismatch(id: usize, n: u32, what: String) {
    let m = PORTS[id].mismatches.fetch_add(1, Ordering::Relaxed) + 1;
    if m <= 10 {
        log(&format!("port_nav: {} mismatch (call {n}): {what}", PORTS[id].name));
    }
}

static PRESERVE_LOGS: AtomicU32 = AtomicU32::new(0);

fn check_preserved(id: usize, inp: &Regs, out: &Regs) {
    for i in 0..7 {
        if PORTS[id].preserved & (1 << i) != 0 && inp.get(i) != out.get(i) && PRESERVE_LOGS.fetch_add(1, Ordering::Relaxed) < 10 {
            log(&format!(
                "port_nav: {}: the original changed {} ({:#x} -> {:#x})",
                PORTS[id].name,
                REG_NAMES[i],
                inp.get(i),
                out.get(i)
            ));
        }
    }
}

fn run_original(id: usize, orig: usize, p: &Pushad) -> Regs {
    let inp = Regs::of(p);
    let mut r = inp;
    unsafe { call_full(orig, &mut r, 0, false) };
    check_preserved(id, &inp, &r);
    r
}

/// The original copy's EAX wins on a mismatch.
fn checked_eax(id: usize, p: &Pushad, ours: u32) -> u32 {
    let Some((n, orig)) = shadowing(id) else { return ours };
    let r = run_original(id, orig, p);
    if r.eax != ours {
        mismatch(id, n, format!("in {:x?}: original {:#x}, Rust {ours:#x}", Regs::of(p), r.eax));
        return r.eax;
    }
    ours
}

// --- 0xA051D0 nav_node_ref_to_cell (EAX = ref -> EAX = cell* or 0) ---------------------------------

/// ref = chunk << 20 | kind << 19 | index. -1, chunk >= 0x866 (unsigned), a null record, record
/// flags (+0x1C) & 3 and a signed count (+0x6C kind 0 / +0x7C kind 1) <= 0 give 0; otherwise
/// `[rec + 0x240 / 0x248] -> [+0x14] + index * 0x30`. The index is not bounds-checked.
///
/// Returns (EAX, ECX, EDX): EDX = kind and ECX = the chunk, then the record, then the object, as far as it got.
unsafe fn node_ref_to_cell(r: u32, ecx_in: u32, edx_in: u32) -> (u32, u32, u32) {
    unsafe {
        if r == 0xFFFF_FFFF {
            return (0, ecx_in, edx_in);
        }
        let kind = (r >> 0x13) & 1;
        let chunk = r >> 0x14;
        let idx = r & 0x7FFFF;
        if chunk == 0xFFFF || chunk >= 0x866 {
            return (0, chunk, kind);
        }
        let rec = rd(CHUNKS + chunk as usize * 4) as usize;
        if rec == 0 || rb(rec + 0x1C) & 3 != 0 {
            return (0, rec as u32, kind);
        }
        let count = rd(rec + if kind != 0 { 0x7C } else { 0x6C }) as i32;
        if count <= 0 {
            return (0, rec as u32, kind);
        }
        let obj = rd(rec + if kind != 0 { 0x248 } else { 0x240 }) as usize;
        (rd(obj + 0x14).wrapping_add(idx.wrapping_mul(3) << 4), obj as u32, kind)
    }
}

extern "C" fn node_ref_to_cell_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let (eax, ecx, edx) = unsafe { node_ref_to_cell(p.eax, p.ecx, p.edx) };
    r.eax = checked_eax(NODE_REF_TO_CELL, &p, eax);
    r.ecx = ecx;
    r.edx = edx;
}
regs_thunk!(node_ref_to_cell_thunk, node_ref_to_cell_entry);

// --- 0xA05370 nav_cell_chunk_record (EAX = cell* -> EAX = chunk record or 0) -----------------------

/// `c = u16[cell + 0x2C]`; 0xFFFF or >= 0x866 (unsigned) gives 0, else the table entry.
unsafe fn cell_chunk_record(cell: u32) -> u32 {
    unsafe {
        let c = (rd(cell as usize + 0x2C) & 0xFFFF) as usize;
        if c == 0xFFFF || c >= 0x866 { 0 } else { rd(CHUNKS + c * 4) }
    }
}

extern "C" fn cell_chunk_record_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    r.eax = checked_eax(CELL_CHUNK_RECORD, &p, unsafe { cell_chunk_record(p.eax) });
}
regs_thunk!(cell_chunk_record_thunk, cell_chunk_record_entry);

// --- 0xA04A10 nav_link_flags_to_mask (EDX = &flag bytes -> EAX = mask) -----------------------------

/// b0 & 8 -> 2, b0 & 0x10 -> |1, b1 & 1 -> |4.
unsafe fn link_flags_to_mask(p: u32) -> u32 {
    unsafe {
        let b0 = rb(p as usize);
        let b1 = rb(p as usize + 1);
        let mut m = 0;
        if b0 & 8 != 0 {
            m = 2;
        }
        if b0 & 0x10 != 0 {
            m |= 1;
        }
        if b1 & 1 != 0 {
            m |= 4;
        }
        m
    }
}

extern "C" fn link_flags_to_mask_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    r.eax = checked_eax(LINK_FLAGS_TO_MASK, &p, unsafe { link_flags_to_mask(p.edx) });
    // `mov cl, [edx]`
    r.ecx = (p.ecx & !0xFF) | unsafe { rb(p.edx as usize) } as u32;
}
regs_thunk!(link_flags_to_mask_thunk, link_flags_to_mask_entry);

// --- 0xA1F610 nav_route_current_entry (ECX = route -> EAX) -----------------------------------------

/// Count byte (+0x3C) 0 or index byte (+0x24) >= count (unsigned): 0, else `route + index * 12`.
unsafe fn route_current_entry(route: u32) -> u32 {
    unsafe {
        let n = rb(route as usize + 0x3C);
        if n == 0 {
            return 0;
        }
        let i = rb(route as usize + 0x24);
        if i >= n { 0 } else { route.wrapping_add(i as u32 * 12) }
    }
}

extern "C" fn route_current_entry_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    r.eax = checked_eax(ROUTE_CURRENT_ENTRY, &p, unsafe { route_current_entry(p.ecx) });
    // `mov dl, [ecx + 0x3c]`
    r.edx = (p.edx & !0xFF) | unsafe { rb(p.ecx as usize + 0x3C) } as u32;
}
regs_thunk!(route_current_entry_thunk, route_current_entry_entry);

// --- 0xB2DC20 vehicle_ai_order_in_0_1_3 (EAX = vehicle -> AL) --------------------------------------

/// `o = [vehicle + 0x8554]` (signed): AL = 1 for 0, 1 or 3 (negative gives 0). The rest of EAX is
/// the order value itself (the original loads it into EAX and only sets AL).
unsafe fn order_in_0_1_3(v: u32) -> u32 {
    unsafe {
        let o = rd(v as usize + 0x8554);
        let hit = (o as i32) >= 0 && ((o as i32) <= 1 || o == 3);
        (o & !0xFF) | hit as u32
    }
}

extern "C" fn order_in_0_1_3_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    r.eax = checked_eax(ORDER_IN_0_1_3, &p, unsafe { order_in_0_1_3(p.eax) });
}
regs_thunk!(order_in_0_1_3_thunk, order_in_0_1_3_entry);

// --- 0xA02A90 nav_cell_scratch_record (EAX = cell* -> EAX = record or 0) ---------------------------

/// `[cell + 0x20]` must equal the generation word 0x2E160BC (else 0); the record is
/// `0x2E160C4 + u16[cell + 0x1E] * 24`.
unsafe fn cell_scratch_record(cell: u32) -> u32 {
    unsafe {
        let c = cell as usize;
        if rd(c + 0x20) != rd(0x02E1_60BC) {
            return 0;
        }
        let i = rb(c + 0x1E) as u32 | (rb(c + 0x1F) as u32) << 8;
        0x02E1_60C4u32.wrapping_add(i * 24)
    }
}

extern "C" fn cell_scratch_record_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    r.eax = checked_eax(SCRATCH_RECORD, &p, unsafe { cell_scratch_record(p.eax) });
    // `mov ecx, [eax + 0x20]` runs on both paths
    r.ecx = unsafe { rd(p.eax as usize + 0x20) };
}
regs_thunk!(cell_scratch_record_thunk, cell_scratch_record_entry);

// --- 0xB26530 vehicle_nav_query_mask (EAX = vehicle or 0 -> EAX = mask) ----------------------------

/// Null vehicle: t = -1, else `t = [[v + 0x84E4] + 0x9C]` (no null check). t == 2 -> 0x200000,
/// t == 4 -> 0x40000, anything else 0x400.
unsafe fn query_mask(v: u32) -> u32 {
    unsafe {
        let t = if v == 0 { 0xFFFF_FFFF } else { rd(rd(v as usize + 0x84E4) as usize + 0x9C) };
        match t {
            2 => 0x20_0000,
            4 => 0x4_0000,
            _ => 0x400,
        }
    }
}

extern "C" fn query_mask_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    r.eax = checked_eax(QUERY_MASK, &p, unsafe { query_mask(p.eax) });
}
regs_thunk!(query_mask_thunk, query_mask_entry);

// --- 0xA8ABE0 road_lane_by_index (EAX = index -> EAX = lane* or 0) ---------------------------------

/// Signed index < 0 or >= `[net]` gives 0 (net = [0x2225B64], not null-checked); else
/// `[net + 4] + index * 0x3C`.
///
/// Returns (EAX, ECX, EDX) as the original leaves them: ECX = the network once it was loaded, EDX = index * 15
/// when the index was in range.
unsafe fn lane_by_index(i: u32, ecx_in: u32, edx_in: u32) -> (u32, u32, u32) {
    unsafe {
        if (i as i32) < 0 {
            return (0, ecx_in, edx_in);
        }
        let net = rd(0x0222_5B64) as usize;
        if (i as i32) >= rd(net) as i32 {
            return (0, net as u32, edx_in);
        }
        (rd(net + 4).wrapping_add(i.wrapping_mul(0x3C)), net as u32, i.wrapping_mul(15))
    }
}

extern "C" fn lane_by_index_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let (eax, ecx, edx) = unsafe { lane_by_index(p.eax, p.ecx, p.edx) };
    r.eax = checked_eax(LANE_BY_INDEX, &p, eax);
    r.ecx = ecx;
    r.edx = edx;
}
regs_thunk!(lane_by_index_thunk, lane_by_index_entry);

// --- 0xA8ABA0 road_lane_index (EAX = lane* -> EAX = index or -1) -----------------------------------

/// Null lane, `[lane + 0x10]` bit 19 set, or no network (0x2225B64 == 0): -1. Else the signed
/// division of `lane - [net + 4]` by 0x3C as `hi32(d * 0x88888889) + d`, sar 5, plus the sign bit.
///
/// Returns (EAX, EDX): EDX = the quotient before the sign add (ECX is saved and restored).
unsafe fn lane_index(lane: u32, edx_in: u32) -> (u32, u32) {
    unsafe {
        if lane == 0 || (rd(lane as usize + 0x10) >> 0x13) & 1 != 0 {
            return (0xFFFF_FFFF, edx_in);
        }
        let net = rd(0x0222_5B64) as usize;
        if net == 0 {
            return (0xFFFF_FFFF, edx_in);
        }
        let d = lane.wrapping_sub(rd(net + 4)) as i32;
        let hi = ((0x8888_8889u32 as i32 as i64 * d as i64) >> 32) as i32;
        let e = hi.wrapping_add(d) >> 5;
        (((e as u32) >> 31).wrapping_add(e as u32), e as u32)
    }
}

extern "C" fn lane_index_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let (eax, edx) = unsafe { lane_index(p.eax, p.edx) };
    r.eax = checked_eax(LANE_INDEX, &p, eax);
    r.edx = edx;
}
regs_thunk!(lane_index_thunk, lane_index_entry);

// --- 0xA8AB80 road_lane_filter_bit19_clear (EAX = lane* -> EAX unchanged or 0) ---------------------

/// Null gives 0; bit 19 of `[rec + 0x10]` set gives 0; otherwise EAX is kept.
unsafe fn lane_filter(rec: u32) -> u32 {
    unsafe {
        if rec == 0 || (rd(rec as usize + 0x10) >> 0x13) & 1 != 0 { 0 } else { rec }
    }
}

extern "C" fn lane_filter_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    r.eax = checked_eax(LANE_FILTER, &p, unsafe { lane_filter(p.eax) });
}
regs_thunk!(lane_filter_thunk, lane_filter_entry);

// --- 0xA19460 nav_route_total_length (ECX = head -> ST0, EAX = last link read) ---------------------

/// `sum = 0; p = head; loop { sum = f32(sum + f32 [p + 0x14]); next = [p + 0x1C]; stop when next ==
/// head or next == 0 }`. The sum goes through `fstp dword` every step (f64 add, then `as f32`);
/// the loads are `fld dword`, so a signalling NaN is quieted. Returns the sum and the final EAX.
unsafe fn route_total_length(head: u32) -> (f32, u32) {
    unsafe {
        let mut sum = 0.0f32;
        if head == 0 {
            return (sum, 0);
        }
        let mut p = head;
        loop {
            let bits = rd(p as usize + 0x14);
            let quiet = if bits & 0x7F80_0000 == 0x7F80_0000 && bits & 0x7F_FFFF != 0 { 0x40_0000 } else { 0 };
            let x = f32::from_bits(bits | quiet);
            let next = rd(p as usize + 0x1C);
            sum = (x as f64 + sum as f64) as f32;
            if next == head || next == 0 {
                return (sum, next);
            }
            p = next;
        }
    }
}

extern "C" fn route_total_length_entry(r: &mut Pushad, _: *const u32) -> f32 {
    let p = *r;
    let (mut ours, eax) = unsafe { route_total_length(p.ecx) };
    r.eax = eax;
    // `push ecx` ... `pop ecx` pops the stack slot the sum was stored in
    r.ecx = ours.to_bits();
    let Some((n, orig)) = shadowing(ROUTE_TOTAL_LENGTH) else { return ours };
    let inp = Regs::of(&p);
    let mut out = inp;
    let theirs = unsafe { call_full(orig, &mut out, 0, true) } as f32;
    check_preserved(ROUTE_TOTAL_LENGTH, &inp, &out);
    if theirs.to_bits() != ours.to_bits() || out.eax != eax {
        mismatch(ROUTE_TOTAL_LENGTH, n, format!("in {inp:x?}: original {:#x} eax {:#x}, Rust {:#x} eax {eax:#x}", theirs.to_bits(), out.eax, ours.to_bits()));
        r.eax = out.eax;
        ours = theirs;
    }
    r.ecx = ours.to_bits();
    ours
}
regs_thunk!(route_total_length_thunk, route_total_length_entry);

// --- 0xA05460 nav_cell_has_link_flag2 (EAX = cell* -> AL, upper EAX = loop leftover) ----------------

/// `n = u8[cell + 0x1C]` link refs at `[cell + 0x18]`. Ref 0, chunk 0xFFFF / >= 0x866 (unsigned) or a
/// null record skip; else `link = (((ref & 0xFFFF) - 1) << 5) + [rec + 0x150]` (a zero sum skips) and
/// `u8[link + 0x18] & 2` gives 1. Upper EAX: 0 / the ref / lo - 1 / the link sum from the last step.
unsafe fn cell_has_link_flag2(cell: u32, ecx_in: u32) -> (u32, u32, u32) {
    unsafe {
        let n = rb(cell as usize + 0x1C) as u32;
        // EDX = 0 from the start; ECX is the last value the loop put there
        let mut ecx = ecx_in;
        if n == 0 {
            return (cell & !0xFF, ecx, 0);
        }
        let mut p = rd(cell as usize + 0x18) as usize;
        let mut eax = cell;
        for i in 0..n {
            let r = rd(p);
            p += 4;
            eax = r;
            if r == 0 {
                continue;
            }
            let hi = r >> 16;
            ecx = hi;
            eax = (r & 0xFFFF).wrapping_sub(1);
            if hi == 0xFFFF || hi >= 0x866 {
                continue;
            }
            let rec = rd(CHUNKS + hi as usize * 4);
            ecx = rec;
            if rec == 0 {
                continue;
            }
            eax = eax.wrapping_shl(5).wrapping_add(rd(rec as usize + 0x150));
            if eax == 0 {
                continue;
            }
            if rb(eax as usize + 0x18) & 2 != 0 {
                return ((eax & !0xFF) | 1, ecx, i);
            }
        }
        (eax & !0xFF, ecx, n)
    }
}

extern "C" fn has_link_flag2_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let (eax, ecx, edx) = unsafe { cell_has_link_flag2(p.eax, p.ecx) };
    r.eax = checked_eax(HAS_LINK_FLAG2, &p, eax);
    r.ecx = ecx;
    r.edx = edx;
}
regs_thunk!(has_link_flag2_thunk, has_link_flag2_entry);

// --- 0xA049F0 nav_cell_walkable (EAX = cell* -> AL, upper EAX as the callee left it) ----------------

/// Byte +0x1D: bit 0x10 -> 0; bit 2 clear -> 1; else the result of nav_cell_has_link_flag2 (our
/// Rust version, which reproduces its EAX). Only AL is set; the rest of EAX is the input's or the callee's.
unsafe fn cell_walkable(cell: u32, ecx_in: u32, edx_in: u32) -> (u32, u32, u32) {
    unsafe {
        let f = rb(cell as usize + 0x1D);
        let ecx = (ecx_in & !0xFF) | f as u32;
        if f & 0x10 != 0 {
            return (cell & !0xFF, ecx, edx_in);
        }
        if f & 2 != 0 {
            let mut r = Regs { eax: cell, ecx, edx: edx_in, ebx: 0, esi: 0, edi: 0, ebp: 0 };
            call_full(NAV_CELL_HAS_LINK_FLAG2, &mut r, 0, false);
            let e = r.eax;
            return (if e & 0xFF == 0 { e } else { (e & !0xFF) | 1 }, r.ecx, r.edx);
        }
        ((cell & !0xFF) | 1, ecx, edx_in)
    }
}

extern "C" fn cell_walkable_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let (eax, ecx, edx) = unsafe { cell_walkable(p.eax, p.ecx, p.edx) };
    r.eax = checked_eax(CELL_WALKABLE, &p, eax);
    r.ecx = ecx;
    r.edx = edx;
}
regs_thunk!(cell_walkable_thunk, cell_walkable_entry);

// --- 0xA05250 nav_cell_to_node_ref (EAX = cell* -> EAX = ref or -1) ---------------------------------

/// Null cell or `u16[cell + 0x2C] == 0xFFFF`: -1. Else nav_cell_locate (0xA02C10) with EAX = cell,
/// ECX = &kind, EDX = &chunk, EDI = &idx and stack (&chunk, &kind), locals preset to 0xFFF / 1 / 0x7FFFF;
/// AL == 0 gives -1, else `chunk << 20 | (kind & 1) << 19 | idx & 0x7FFFF`.
unsafe fn cell_to_node_ref(cell: u32, p: &Pushad, g: &mut Regs) -> u32 {
    unsafe {
        *g = Regs::of(p);
        if cell == 0 || (rd(cell as usize + 0x2C) & 0xFFFF) == 0xFFFF {
            return 0xFFFF_FFFF;
        }
        let mut t = [0xFFFu32, 1, 0x7FFFF]; // chunk, kind, idx
        let b = t.as_mut_ptr();
        let (pc, pk, pi) = (b as u32, b.add(1) as u32, b.add(2) as u32);
        // The callee's ECX / EDX outputs stay in the registers on the failure path; the success
        // path ends with ECX = (kind & 1) << 19 and EDX = chunk << 20.
        *g = Regs { eax: cell, ecx: pk, edx: pc, ebx: p.ebx, esi: p.esi, edi: pi, ebp: p.ebp };
        call_full4(NAV_CELL_LOCATE, g, [pc, pk, 0, 0]);
        if g.eax & 0xFF == 0 {
            return 0xFFFF_FFFF;
        }
        let chunk = std::ptr::read_volatile(b);
        let kind = std::ptr::read_volatile(b.add(1));
        let idx = std::ptr::read_volatile(b.add(2));
        g.ecx = (kind & 1) << 0x13;
        g.edx = chunk << 0x14;
        (chunk << 0x14) | ((kind & 1) << 0x13) | (idx & 0x7FFFF)
    }
}

extern "C" fn cell_to_node_ref_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let mut g = Regs::of(&p);
    r.eax = checked_eax(CELL_TO_NODE_REF, &p, unsafe { cell_to_node_ref(p.eax, &p, &mut g) });
    r.ecx = g.ecx;
    r.edx = g.edx;
}
regs_thunk!(cell_to_node_ref_thunk, cell_to_node_ref_entry);

// --- 0xB274F0 / 0xB27530 vehicle_ai_set / clear_speed_override (EAX = ai block) -----------------------

const F32_1000: u32 = 0x447A_0000;

/// The part before the call: speed < 1000.0 is kept, anything else (>= 1000, NaN) becomes 1000.0;
/// `[ai + 0x88] = speed` and bit 4 of byte `[ai + 0x16]` = CL bit 0.
unsafe fn speed_override_set(ai: u32, cl: u32, arg: u32) {
    unsafe {
        let s = if f32::from_bits(arg) < 1000.0 { arg } else { F32_1000 };
        wd(ai as usize + 0x88, s);
        let b = rb(ai as usize + 0x16);
        wb(ai as usize + 0x16, b ^ ((((cl as u8) << 4) ^ b) & 0x10));
    }
}

unsafe fn speed_override_clear(ai: u32) {
    unsafe {
        wd(ai as usize + 0x88, 0);
        wb(ai as usize + 0x16, rb(ai as usize + 0x16) & 0xEF);
    }
}

/// Run the shadow copy (the original cut before its call), put the memory back, run `ours`; on a
/// mismatch the original's two stores are kept. The caller makes the real call afterwards.
unsafe fn shadow_ai_stores(id: usize, p: &Pushad, arg: u32, ours: impl FnOnce()) {
    unsafe {
        let Some((n, orig)) = shadowing(id) else {
            ours();
            return;
        };
        let a = p.eax as usize;
        let (o88, o16) = (rd(a + 0x88), rb(a + 0x16));
        let inp = Regs::of(p);
        let mut out = inp;
        call_full(orig, &mut out, arg, false);
        check_preserved(id, &inp, &out);
        let (s88, s16) = (rd(a + 0x88), rb(a + 0x16));
        wd(a + 0x88, o88);
        wb(a + 0x16, o16);
        ours();
        let (r88, r16) = (rd(a + 0x88), rb(a + 0x16));
        if (r88, r16) != (s88, s16) {
            mismatch(id, n, format!("in {inp:x?} arg {arg:#x}: original {s88:#x}/{s16:#x}, Rust {r88:#x}/{r16:#x}"));
            wd(a + 0x88, s88);
            wb(a + 0x16, s16);
        }
    }
}

extern "C" fn set_speed_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    unsafe {
        let arg = *args;
        shadow_ai_stores(SET_SPEED_OVERRIDE, &p, arg, || speed_override_set(p.eax, p.ecx, arg));
        r.eax = call_regs(AI_SET_FORCE_FLAG, 0, 0, 0, 0, p.eax, &[1]);
    }
}
regs_thunk!(set_speed_thunk, set_speed_entry);

extern "C" fn clear_speed_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    unsafe {
        shadow_ai_stores(CLEAR_SPEED_OVERRIDE, &p, 0, || speed_override_clear(p.eax));
        r.eax = call_regs(AI_SET_FORCE_FLAG, 0, 0, 0, 0, p.eax, &[0]);
    }
}
regs_thunk!(clear_speed_thunk, clear_speed_entry);

// --- 0xA1F730 nav_route_clear (ESI = route or 0) ----------------------------------------------------

/// For each of the `u8[route + 0x3C]` entries (count re-read every step, signed compare) with bit 2 of
/// `[entry + 4]` set, nav_route_list_free(EAX = &entry) (entry = route + 4 + 12 * i); then the bytes
/// +0x3C, +0x24, +0x30 = 0. EAX leaves as the last count read (unchanged if there was none).
/// No shadow: the list free writes too much to snapshot.
extern "C" fn route_clear_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    PORTS[ROUTE_CLEAR].calls.fetch_add(1, Ordering::Relaxed);
    let route = p.esi as usize;
    if route == 0 {
        return;
    }
    unsafe {
        let mut eax = p.eax;
        if rb(route + 0x3C) != 0 {
            let mut i = 0u32;
            let mut e = route + 4;
            loop {
                if rb(e + 4) & 4 != 0 {
                    call_regs(NAV_ROUTE_LIST_FREE, e as u32, 0, 0, p.esi, i, &[]);
                }
                let n = rb(route + 0x3C) as u32;
                eax = n;
                i += 1;
                e += 12;
                if (i as i32) >= n as i32 {
                    break;
                }
            }
        }
        wb(route + 0x3C, 0);
        wb(route + 0x24, 0);
        wb(route + 0x30, 0);
        r.eax = eax;
    }
}
regs_thunk!(route_clear_thunk, route_clear_entry);


// --- shared shadow helpers for the memory writers ------------------------------------------------------

#[repr(C)]
struct Block4 {
    f: u32,
    r: Regs,
    esp: u32,
    args: [u32; 4],
}

/// Call `f` (a plain-`ret` function) with all seven registers from `r` and up to four stack
/// arguments, then capture all seven back into `r`. Returns the four stack slots as the callee left them.
unsafe fn call_full4(f: usize, r: &mut Regs, args: [u32; 4]) -> [u32; 4] {
    let mut b = Block4 { f: f as u32, r: *r, esp: 0, args };
    unsafe {
        std::arch::asm!(
            "push ebp", "push ebx", "push esi", "push edi",
            "mov [eax + 32], esp",
            "push eax",
            "push dword ptr [eax]",
            "push dword ptr [eax + 48]", "push dword ptr [eax + 44]", "push dword ptr [eax + 40]", "push dword ptr [eax + 36]",
            "mov ecx, [eax + 8]", "mov edx, [eax + 12]", "mov ebx, [eax + 16]",
            "mov esi, [eax + 20]", "mov edi, [eax + 24]", "mov ebp, [eax + 28]",
            "mov eax, [eax + 4]",
            "call dword ptr [esp + 16]",
            "push ebx",
            "mov ebx, [esp + 24]",
            "mov [ebx + 4], eax", "mov [ebx + 8], ecx", "mov [ebx + 12], edx",
            "mov [ebx + 20], esi", "mov [ebx + 24], edi", "mov [ebx + 28], ebp",
            "mov ecx, [esp + 4]", "mov [ebx + 36], ecx",
            "mov ecx, [esp + 8]", "mov [ebx + 40], ecx",
            "mov ecx, [esp + 12]", "mov [ebx + 44], ecx",
            "mov ecx, [esp + 16]", "mov [ebx + 48], ecx",
            "pop dword ptr [ebx + 16]",
            "mov esp, [ebx + 32]",
            "pop edi", "pop esi", "pop ebx", "pop ebp",
            inout("eax") &mut b as *mut Block4 => _,
            lateout("ecx") _,
            lateout("edx") _,
            clobber_abi("C"),
        );
    }
    *r = b.r;
    b.args
}

/// Like [`call_full4`] for a callee that pops its first stack argument (`ret 4`).
/// Call `f` (a `ret 4` function) with all seven registers from `r` and up to four stack
/// arguments, then capture all seven back into `r`. Returns the four stack slots as the callee left them.
unsafe fn call_full4_ret4(f: usize, r: &mut Regs, args: [u32; 4]) -> [u32; 4] {
    let mut b = Block4 { f: f as u32, r: *r, esp: 0, args };
    unsafe {
        std::arch::asm!(
            "push ebp", "push ebx", "push esi", "push edi",
            "mov [eax + 32], esp",
            "push eax",
            "push dword ptr [eax]",
            "push dword ptr [eax + 48]", "push dword ptr [eax + 44]", "push dword ptr [eax + 40]", "push dword ptr [eax + 36]",
            "mov ecx, [eax + 8]", "mov edx, [eax + 12]", "mov ebx, [eax + 16]",
            "mov esi, [eax + 20]", "mov edi, [eax + 24]", "mov ebp, [eax + 28]",
            "mov eax, [eax + 4]",
            "call dword ptr [esp + 16]",
            "sub esp, 4",
            "push ebx",
            "mov ebx, [esp + 24]",
            "mov [ebx + 4], eax", "mov [ebx + 8], ecx", "mov [ebx + 12], edx",
            "mov [ebx + 20], esi", "mov [ebx + 24], edi", "mov [ebx + 28], ebp",
            "mov ecx, [esp + 4]", "mov [ebx + 36], ecx",
            "mov ecx, [esp + 8]", "mov [ebx + 40], ecx",
            "mov ecx, [esp + 12]", "mov [ebx + 44], ecx",
            "mov ecx, [esp + 16]", "mov [ebx + 48], ecx",
            "pop dword ptr [ebx + 16]",
            "mov esp, [ebx + 32]",
            "pop edi", "pop esi", "pop ebx", "pop ebp",
            inout("eax") &mut b as *mut Block4 => _,
            lateout("ecx") _,
            lateout("edx") _,
            clobber_abi("C"),
        );
    }
    *r = b.r;
    b.args
}

unsafe fn snap(regions: &[(usize, usize)]) -> Vec<Vec<u8>> {
    regions.iter().map(|&(a, n)| unsafe { std::slice::from_raw_parts(a as *const u8, n) }.to_vec()).collect()
}

unsafe fn restore(regions: &[(usize, usize)], s: &[Vec<u8>]) {
    for (&(a, _), b) in regions.iter().zip(s) {
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), a as *mut u8, b.len()) };
    }
}

/// Shadow for a memory writer. While the port is still being checked: snapshot `regions` (every
/// byte the original can write, computed from the pre-state; `None` = cannot be bounded, then
/// `ours` just runs), run the relocated original, save what it wrote, restore, run `ours`, compare
/// the memory, the first `nargs` stack-argument dwords at `argp` (the originals scribble on them;
/// the copy the original saw is compared with the real slots `ours` left) and EAX when `cmp_eax`.
/// On a mismatch the original's writes are put back and its EAX is returned. Returns EAX as `ours`
/// / the original produced it.
unsafe fn shadow_run_m(
    id: usize,
    p: &Pushad,
    argp: *mut u32,
    nargs: usize,
    eax_mask: u32,
    regions: impl FnOnce() -> Option<Vec<(usize, usize)>>,
    ours: impl FnOnce() -> u32,
) -> u32 {
    unsafe {
        let Some((n, orig)) = shadowing(id) else { return ours() };
        let Some(reg) = regions() else { return ours() };
        let mut args = [0u32; 4];
        for (i, a) in args.iter_mut().enumerate().take(nargs) {
            *a = *argp.add(i);
        }
        let pre = snap(&reg);
        let inp = Regs::of(p);
        let mut o = inp;
        let oargs = if RET4.contains(&id) {
            call_full4_ret4(orig, &mut o, args)
        } else if id == PATH_REQ_INIT {
            call_full4_ret12(orig, &mut o, args)
        } else {
            call_full4(orig, &mut o, args)
        };
        check_preserved(id, &inp, &o);
        let after_orig = snap(&reg);
        restore(&reg, &pre);
        let e = ours();
        let after_ours = snap(&reg);
        let args_ok = (0..nargs).all(|i| *argp.add(i) == oargs[i]);
        if after_ours != after_orig || !args_ok || ((e ^ o.eax) & eax_mask != 0) {
            let diff = after_ours.iter().zip(&after_orig).position(|(a, b)| a != b);
            mismatch(id, n, format!("in {inp:x?} args {args:x?}: eax original {:#x}, Rust {e:#x}; first differing region {diff:?}, args ok {args_ok}", o.eax));
            restore(&reg, &after_orig);
            for (i, &a) in oargs.iter().enumerate().take(nargs) {
                *argp.add(i) = a;
            }
            return o.eax;
        }
        // a partial EAX compare: the caller gets the original's whole EAX while it is being shadowed
        if eax_mask != 0 && eax_mask != u32::MAX { o.eax } else { e }
    }
}

/// [`shadow_run_m`] comparing all of EAX (`cmp_eax`) or none of it.
unsafe fn shadow_run(
    id: usize,
    p: &Pushad,
    argp: *mut u32,
    nargs: usize,
    cmp_eax: bool,
    regions: impl FnOnce() -> Option<Vec<(usize, usize)>>,
    ours: impl FnOnce() -> u32,
) -> u32 {
    unsafe { shadow_run_m(id, p, argp, nargs, if cmp_eax { u32::MAX } else { 0 }, regions, ours) }
}

/// Ports whose original pops its stack arguments (`ret 4`).
const RET4: [usize; 3] = [SPLINE_EVAL_POS, SPLINE_EVAL_TANGENT, SPLINE_EVAL_2ND];

const ROUTE_POOL: usize = 0x02E4_00D0;
const ROUTE_POOL_SIZE: usize = 0x6800;
const ROUTE_FREE_HEAD: usize = 0x0220_3AB8;
const PATH_RING: usize = 0x021F_C19C;
const ROAD_RING: usize = 0x022A_9C7C;

// --- 0xA02EA0 nav_cell_pair_mark (ECX = cell A, EDX = cell B; AL = B's flag byte, | 0x20 when set) -----

/// B's flag byte (+0x1D) with bit 0x20 already set, or A's with it set: nothing. Else B = B | 0x20 and
/// A |= 0x20. Returns EAX (only AL is touched: B's byte, with 0x20 added when the marks were written).
unsafe fn pair_mark(a: u32, b: u32, eax: u32) -> u32 {
    unsafe {
        let al = rb(b as usize + 0x1D);
        if al & 0x20 != 0 || rb(a as usize + 0x1D) & 0x20 != 0 {
            return (eax & !0xFF) | al as u32;
        }
        wb(b as usize + 0x1D, al | 0x20);
        wb(a as usize + 0x1D, rb(a as usize + 0x1D) | 0x20);
        (eax & !0xFF) | (al | 0x20) as u32
    }
}

extern "C" fn pair_mark_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    r.eax = unsafe {
        shadow_run(
            PAIR_MARK,
            &p,
            std::ptr::null_mut(),
            0,
            true,
            || Some(vec![(p.ecx as usize + 0x1D, 1), (p.edx as usize + 0x1D, 1)]),
            || pair_mark(p.ecx, p.edx, p.eax),
        )
    };
}
regs_thunk!(pair_mark_thunk, pair_mark_entry);

// --- 0xA15B20 nav_path_node_recycle / 0xB1CCD0 road_path_node_recycle (EAX = node, EDX = &owner head slot) --

/// Unlink `node` (links +0 next, +4 prev) from the owner ring (head slot `slot`), then put it before the
/// head of the global ring `ring` (the head stays). A single-node owner ring zeroes the node and the slot
/// and skips the generic unlink. Same code, different ring: 0x21FC19C (path) / 0x22A9C7C (road).
/// Returns ECX / EDX as the original leaves them (the new head, or 0; the last link value it loaded).
unsafe fn ring_recycle(node: u32, slot: u32, ring: usize) -> (u32, u32) {
    unsafe {
        let (n, s) = (node as usize, slot as usize);
        let mut generic = true;
        let mut edx = slot;
        if rd(s) == node {
            let c = rd(n);
            if c == node {
                wd(n, 0);
                wd(n + 4, 0);
                wd(s, 0);
                generic = false;
            } else {
                wd(s, c);
            }
        }
        if generic {
            let prev = rd(n + 4) as usize;
            if prev != 0 {
                edx = rd(n);
                wd(prev, rd(n));
            }
            let next = rd(n) as usize;
            if next != 0 {
                edx = rd(n + 4);
                wd(next + 4, rd(n + 4));
            }
            wd(n, 0);
            wd(n + 4, 0);
        }
        let h = rd(ring) as usize;
        if h == 0 {
            wd(n, node);
            wd(n + 4, node);
            wd(ring, node);
            return (0, edx);
        }
        wd(n + 4, rd(h + 4));
        wd(n, h as u32);
        let t = rd(h + 4) as usize;
        wd(t, node);
        wd(h + 4, node);
        (h as u32, t as u32)
    }
}

fn recycle_regions(node: u32, slot: u32, ring: usize) -> Option<Vec<(usize, usize)>> {
    unsafe {
        let n = node as usize;
        let mut v = vec![(n, 8), (slot as usize, 4), (ring, 4)];
        let (prev, next, h) = (rd(n + 4) as usize, rd(n) as usize, rd(ring) as usize);
        if prev != 0 {
            v.push((prev, 4));
        }
        if next != 0 {
            v.push((next + 4, 4));
        }
        if h != 0 {
            v.push((h + 4, 4));
            let t = rd(h + 4) as usize;
            if t != 0 {
                v.push((t, 4));
            }
        }
        Some(v)
    }
}

extern "C" fn path_recycle_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    unsafe {
        let ce = std::cell::Cell::new((p.ecx, p.edx));
        shadow_run(PATH_RECYCLE, &p, std::ptr::null_mut(), 0, false, || recycle_regions(p.eax, p.edx, PATH_RING), || {
            ce.set(ring_recycle(p.eax, p.edx, PATH_RING));
            0
        });
        (r.ecx, r.edx) = ce.get();
    };
}
regs_thunk!(path_recycle_thunk, path_recycle_entry);

extern "C" fn road_recycle_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    unsafe {
        let ce = std::cell::Cell::new((p.ecx, p.edx));
        shadow_run(ROAD_RECYCLE, &p, std::ptr::null_mut(), 0, false, || recycle_regions(p.eax, p.edx, ROAD_RING), || {
            ce.set(ring_recycle(p.eax, p.edx, ROAD_RING));
            0
        });
        (r.ecx, r.edx) = ce.get();
    };
}
regs_thunk!(road_recycle_thunk, road_recycle_entry);

// --- 0xA15B00 nav_path_free_all (EDI = &head slot; EAX leaves 0) ------------------------------------------

/// `node = [slot]`; while non-null: `next = [node]` unless it equals the head slot's current value (the
/// `sub / neg / sbb / and` idiom, read BEFORE the recycle); nav_path_node_recycle(EAX = node, EDX = slot);
/// node = next. The loop exits with EAX = 0.
unsafe fn path_free_all(slot: u32) {
    unsafe {
        let mut node = rd(slot as usize);
        while node != 0 {
            let c = rd(node as usize);
            let next = if c != rd(slot as usize) { c } else { 0 };
            call_regs(NAV_PATH_RECYCLE, node, 0, slot, next, slot, &[]);
            node = next;
        }
    }
}

extern "C" fn path_free_all_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let slot = p.edi;
    unsafe {
        shadow_run(
            PATH_FREE_ALL,
            &p,
            std::ptr::null_mut(),
            0,
            false,
            || {
                // every node of the owner ring (links +0 / +4), the slot, the global ring head and its tail
                let head = rd(slot as usize);
                let mut v = vec![(slot as usize, 4), (PATH_RING, 4)];
                let mut n = head;
                let mut steps = 0;
                while n != 0 {
                    v.push((n as usize, 8));
                    n = rd(n as usize);
                    steps += 1;
                    if n == head {
                        break;
                    }
                    if steps > 4096 {
                        return None;
                    }
                }
                let h = rd(PATH_RING) as usize;
                if h != 0 {
                    v.push((h + 4, 4));
                    let t = rd(h + 4) as usize;
                    if t != 0 {
                        v.push((t, 4));
                    }
                }
                Some(v)
            },
            || {
                path_free_all(slot);
                0
            },
        )
    };
    r.eax = 0;
}
regs_thunk!(path_free_all_thunk, path_free_all_entry);

// --- 0xA18460 nav_route_record_free (ECX = record, EDI = &owner slot) --------------------------------------

/// Pool record test: `rec - 0x2E400D0` not negative, < 0x6800, a multiple of 0x34, byte +0x30 bit 0x20 set.
unsafe fn route_rec_valid(rec: u32) -> bool {
    unsafe {
        let d = rec.wrapping_sub(ROUTE_POOL as u32);
        (d as i32) >= 0 && (d as usize) < ROUTE_POOL_SIZE && d % 0x34 == 0 && rb(rec as usize + 0x30) & 0x20 != 0
    }
}

/// Not valid: nothing. Valid: if `[slot] == rec` the slot takes the next link (a single-node ring zeroes
/// the links and the slot and skips the generic unlink); generic unlink through links +0x1C next / +0x20
/// prev; clear flag 0x20; insert before the head of the free ring 0x2203AB8 (an empty ring takes it).
unsafe fn route_record_free(rec: u32, slot: u32) {
    unsafe {
        if !route_rec_valid(rec) {
            return;
        }
        let (r, s) = (rec as usize, slot as usize);
        let mut generic = true;
        if rd(s) == rec {
            let nx = rd(r + 0x1C);
            if nx == rec {
                wd(r + 0x1C, 0);
                wd(r + 0x20, 0);
                wd(s, 0);
                generic = false;
            } else {
                wd(s, nx);
            }
        }
        if generic {
            let prev = rd(r + 0x20) as usize;
            if prev != 0 {
                wd(prev + 0x1C, rd(r + 0x1C));
            }
            let next = rd(r + 0x1C) as usize;
            if next != 0 {
                wd(next + 0x20, rd(r + 0x20));
            }
            wd(r + 0x1C, 0);
            wd(r + 0x20, 0);
        }
        let h = rd(ROUTE_FREE_HEAD) as usize;
        if h == 0 {
            wb(r + 0x30, rb(r + 0x30) & 0xDF);
            wd(r + 0x1C, rec);
            wd(r + 0x20, rec);
            wd(ROUTE_FREE_HEAD, rec);
            return;
        }
        wd(r + 0x20, rd(h + 0x20));
        wd(r + 0x1C, h as u32);
        let t = rd(h + 0x20) as usize;
        wd(t + 0x1C, rec);
        wd(h + 0x20, rec);
        wb(r + 0x30, rb(r + 0x30) & 0xDF);
    }
}

/// The whole record pool, the free-ring head and the slot cover every write of record_free / list_free
/// (all the ring neighbours are pool records).
fn route_pool_regions(slot: u32) -> Option<Vec<(usize, usize)>> {
    let mut v = vec![(ROUTE_POOL, ROUTE_POOL_SIZE), (ROUTE_FREE_HEAD, 4)];
    if slot != 0 {
        v.push((slot as usize, 4));
    }
    Some(v)
}

extern "C" fn record_free_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    unsafe {
        shadow_run(RECORD_FREE, &p, std::ptr::null_mut(), 0, false, || route_pool_regions(p.edi), || {
            route_record_free(p.ecx, p.edi);
            0
        })
    };
}
regs_thunk!(record_free_thunk, record_free_entry);

// --- 0xA18500 nav_route_list_free (EAX = &slot holding a record ptr) ----------------------------------------

/// slot 0 or `[slot] == 0`: nothing. A first record that fails the pool test clears the slot. Otherwise
/// every record of the ring is freed: `next = [rec + 0x1C]` unless it equals the slot's CURRENT value (the
/// sbb idiom, read before the free), nav_route_record_free(ECX = rec, EDI = slot) through the original
/// address (EAX = next on entry, as in the original), rec = next. Later records are validated by the callee.
///
/// Returns (ECX, EDX) as the original leaves them: ECX is 0 after a full walk (the record that failed a test
/// otherwise), EDX the last `quotient * 0x34` (the divisibility test) or the callee's leftover.
unsafe fn route_list_free(slot: u32, ecx_in: u32, edx_in: u32, ebx: u32, ebp: u32) -> (u32, u32) {
    unsafe {
        if slot == 0 {
            return (ecx_in, edx_in);
        }
        let mut rec = rd(slot as usize);
        if rec == 0 {
            return (0, edx_in);
        }
        let d = rec.wrapping_sub(ROUTE_POOL as u32);
        if (d as i32) < 0 || d as usize >= ROUTE_POOL_SIZE {
            wd(slot as usize, 0);
            return (rec, edx_in);
        }
        let mut edx = ((((d as u64) * 0x4EC4_EC4F) >> 32) as u32 >> 4).wrapping_mul(0x34);
        if d.wrapping_sub(edx) != 0 || rb(rec as usize + 0x30) & 0x20 == 0 {
            wd(slot as usize, 0);
            return (rec, edx);
        }
        while rec != 0 {
            let nx = rd(rec as usize + 0x1C);
            let esi = if nx != rd(slot as usize) { nx } else { 0 };
            let mut r = Regs { eax: nx, ecx: rec, edx, ebx, esi, edi: slot, ebp };
            call_full(NAV_ROUTE_RECORD_FREE, &mut r, 0, false);
            edx = r.edx;
            rec = esi;
        }
        (0, edx)
    }
}

extern "C" fn list_free_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let ce = std::cell::Cell::new((p.ecx, p.edx));
    unsafe {
        shadow_run(LIST_FREE, &p, std::ptr::null_mut(), 0, false, || route_pool_regions(p.eax), || {
            ce.set(route_list_free(p.eax, p.ecx, p.edx, p.ebx, p.ebp));
            0
        })
    };
    (r.ecx, r.edx) = ce.get();
}
regs_thunk!(list_free_thunk, list_free_entry);


// --- road lane claims (12-byte entries {u16 next, u16 prev, u32 owner, u32}, 107 of them) --------------------

const CLAIMS: usize = 0x0223_E410;
const CLAIM_POOL_BYTES: usize = 107 * 12;
/// u16 head of the free claim ring.
const CLAIM_FREE_HEAD: usize = 0x00E8_7B4C;
const ROAD_NET: usize = 0x0222_5B64;
const CLAIM_ALLOC_ADDR: usize = 0x00A8_8D10;
const CLAIM_FREE_ADDR: usize = 0x00A8_8DB0;

unsafe fn rw(p: usize) -> u16 {
    unsafe { std::ptr::read_unaligned(p as *const u16) }
}

unsafe fn ww(p: usize, v: u16) {
    unsafe { std::ptr::write_unaligned(p as *mut u16, v) }
}

/// The compiler's `(claim - pool) / 12`: `hi32(d * 0x2AAAAAAB)`, sar 1, plus the sign bit (low 16 bits used).
fn claim_index(claim: u32) -> u16 {
    claim_index_full(claim).0 as u16
}

/// The same division with the whole 32-bit quotient and EDX as the original leaves it (before the sign add).
fn claim_index_full(claim: u32) -> (u32, u32) {
    let d = claim.wrapping_sub(CLAIMS as u32) as i32;
    let hi = ((d as i64 * 0x2AAA_AAAB) >> 32) as i32;
    let q = (hi >> 1) as u32;
    (q.wrapping_add(q >> 31), q)
}

/// Pop the head of the free claim ring (u16 head 0xE87B4C, 0xFFFF = empty, then 0). A single-entry ring
/// leaves the head 0xFFFF; otherwise the head takes the next index and the entry is unlinked
/// (prev.next = next, next.prev = prev). The claim comes back with both links 0xFFFF.
///
/// Returns (EAX, ECX, EDX) as the original leaves them: the claim in EAX and ECX, EDX the last link word it loaded.
unsafe fn claim_alloc(ecx_in: u32, edx_in: u32) -> (u32, u32, u32) {
    unsafe {
        let si = rw(CLAIM_FREE_HEAD);
        if si == 0xFFFF {
            return (0, ecx_in, edx_in);
        }
        let ecx = (CLAIMS + si as usize * 12) as u32;
        let ax = claim_index(ecx);
        let c = ecx as usize;
        if si == ax {
            let nx = rw(c);
            if nx == ax {
                ww(CLAIM_FREE_HEAD, 0xFFFF);
                ww(c + 2, 0xFFFF);
                ww(c, 0xFFFF);
                return (ecx, ecx, nx as u32);
            }
            ww(CLAIM_FREE_HEAD, nx);
        }
        let prev = rw(c + 2) as usize;
        let next = rw(c);
        ww(CLAIMS + prev * 12, next);
        let next2 = rw(c) as usize;
        let prev2 = rw(c + 2);
        ww(CLAIMS + next2 * 12 + 2, prev2);
        ww(c + 2, 0xFFFF);
        ww(c, 0xFFFF);
        (ecx, ecx, prev2 as u32)
    }
}

/// The claim pool, the free head and the lane head word cover every write of the four claim functions.
fn claim_regions(lane_head: u32) -> Option<Vec<(usize, usize)>> {
    let mut v = vec![(CLAIMS, CLAIM_POOL_BYTES), (CLAIM_FREE_HEAD, 2)];
    if lane_head != 0 {
        v.push((lane_head as usize, 2));
    }
    Some(v)
}

extern "C" fn claim_alloc_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let ce = std::cell::Cell::new((p.ecx, p.edx));
    r.eax = unsafe {
        shadow_run(CLAIM_ALLOC, &p, std::ptr::null_mut(), 0, true, || claim_regions(0), || {
            let (eax, ecx, edx) = claim_alloc(p.ecx, p.edx);
            ce.set((ecx, edx));
            eax
        })
    };
    (r.ecx, r.edx) = ce.get();
}
regs_thunk!(claim_alloc_thunk, claim_alloc_entry);

/// EAX = the lane's u16 head word (lane + 0x2A), ECX = claim. Marks claim+4 = -1, unlinks the claim from
/// the lane ring (the head word takes the next index, or 0xFFFF for a single entry) and appends it to the
/// free ring before its head (an empty free ring takes it as head with both links to itself).
///
/// Returns (EAX, ECX, EDX) as the original leaves them: EAX = the claim index, ECX / EDX the scaled ring
/// indices it loaded last.
unsafe fn claim_free(head: u32, claim: u32) -> (u32, u32, u32) {
    unsafe {
        let h = head as usize;
        let c = claim as usize;
        let (eax, _) = claim_index_full(claim);
        let ax = eax as u16;
        wd(c + 4, 0xFFFF_FFFF);
        let mut generic = true;
        let mut edx = 0u32;
        if rw(h) == ax {
            let dx = rw(c);
            edx = dx as u32;
            if dx == ax {
                ww(c, 0xFFFF);
                ww(c + 2, 0xFFFF);
                ww(h, 0xFFFF);
                generic = false;
            } else {
                ww(h, dx);
            }
        }
        if generic {
            let prev = rw(c + 2) as usize;
            let next = rw(c) as usize;
            ww(CLAIMS + prev * 12, next as u16);
            let next2 = rw(c) as usize;
            let prev2 = rw(c + 2);
            ww(CLAIMS + next2 * 12 + 2, prev2);
            edx = (next2 * 3) as u32;
            ww(c, 0xFFFF);
            ww(c + 2, 0xFFFF);
        }
        let si = rw(CLAIM_FREE_HEAD);
        if si == 0xFFFF {
            ww(c, ax);
            ww(c + 2, ax);
            ww(CLAIM_FREE_HEAD, ax);
            return (eax, claim, edx);
        }
        let e = CLAIMS + si as usize * 12;
        let di = rw(e + 2);
        ww(c + 2, di);
        ww(c, si);
        let tail = rw(e + 2) as usize;
        ww(CLAIMS + tail * 12, ax);
        ww(e + 2, ax);
        (eax, (tail * 3) as u32, (si as u32) * 3)
    }
}

extern "C" fn claim_free_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let ce = std::cell::Cell::new((p.eax, p.ecx, p.edx));
    unsafe {
        shadow_run(CLAIM_FREE, &p, std::ptr::null_mut(), 0, false, || claim_regions(p.eax), || {
            ce.set(claim_free(p.eax, p.ecx));
            0
        })
    };
    (r.eax, r.ecx, r.edx) = ce.get();
}
regs_thunk!(claim_free_thunk, claim_free_entry);

/// ESI = lane (0 or a lane whose `[lane + 0x10]` bit 19 is set: nothing), stack arg = owner. Allocates a
/// claim (0xA88D10, ESI kept); owner at +4, 0 at +8; an empty lane ring (u16 `[lane + 0x2A]` = 0xFFFF)
/// takes the claim as its only member (both links to itself); otherwise the claim goes in before the
/// ring head (claim.prev = head.prev, claim.next = head, old tail.next = head.prev = claim).
///
/// Returns (EAX, EDX) as the original leaves them (ECX is saved and restored, ESI untouched): EAX the
/// bit-19 word (or the claim index), EDX the scaled tail index / the last callee leftover.
unsafe fn claim_add(p: &Pushad, owner: u32) -> (u32, u32) {
    unsafe {
        let lane = p.esi;
        if lane == 0 {
            return (p.eax, p.edx);
        }
        let x = rd(lane as usize + 0x10) >> 0x13;
        if x & 1 != 0 {
            return (x & !0xFF, p.edx);
        }
        let mut g = Regs { eax: (x & !0xFF) | 1, ecx: p.ecx, edx: p.edx, ebx: p.ebx, esi: lane, edi: p.edi, ebp: p.ebp };
        call_full4(CLAIM_ALLOC_ADDR, &mut g, [0; 4]);
        let claim = g.eax;
        if claim == 0 {
            return (0, g.edx);
        }
        let c = claim as usize;
        let lh = lane as usize + 0x2A;
        wd(c + 4, owner);
        wd(c + 8, 0);
        let head = rw(lh);
        let (idx_full, q0) = claim_index_full(claim);
        let idx = idx_full as u16;
        if head != 0xFFFF {
            let dx = rw(CLAIMS + head as usize * 12 + 2);
            ww(c + 2, dx);
            ww(c, rw(lh));
            let oldtail = rw(CLAIMS + rw(lh) as usize * 12 + 2) as usize;
            ww(CLAIMS + oldtail * 12, idx);
            ww(CLAIMS + rw(lh) as usize * 12 + 2, idx);
            (idx_full, (oldtail * 3) as u32)
        } else {
            ww(c, idx);
            ww(c + 2, idx);
            ww(lh, idx);
            (idx_full, q0)
        }
    }
}

extern "C" fn claim_add_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    let ce = std::cell::Cell::new((p.eax, p.edx));
    unsafe {
        let owner = *args;
        shadow_run(
            CLAIM_ADD,
            &p,
            args as *mut u32,
            1,
            false,
            || claim_regions(if p.esi != 0 { p.esi + 0x2A } else { 0 }),
            || {
                ce.set(claim_add(&p, owner));
                0
            },
        )
    };
    (r.eax, r.edx) = ce.get();
}
regs_thunk!(claim_add_thunk, claim_add_entry);

/// EAX = lane, EDI = owner. Nothing without a lane, with bit 19 of `[lane + 0x10]` set, or without a road
/// network (`[0x2225B64] == 0`). Walks the lane's claim ring from the u16 head `[lane + 0x2A]` (stops when
/// the next index equals the head index) for `claim+4 == owner` and tail-calls road_claim_free(EAX = head
/// word address, ECX = claim) (0xA88DB0, ESI kept).
///
/// Returns (EAX, ECX, EDX) as the original leaves them (ECX is saved and restored unless the tail call runs).
unsafe fn claim_remove(p: &Pushad) -> (u32, u32, u32) {
    unsafe {
        let (lane, owner) = (p.eax, p.edi);
        if lane == 0 {
            return (0, p.ecx, p.edx);
        }
        if (rd(lane as usize + 0x10) >> 0x13) & 1 != 0 || rd(ROAD_NET) == 0 {
            return (lane, p.ecx, p.edx);
        }
        let head = lane + 0x2A;
        let si = rw(head as usize);
        let mut edx = p.edx;
        let mut ecx = if si == 0xFFFF { 0 } else { (CLAIMS + si as usize * 12) as u32 };
        while ecx != 0 {
            let dx = rw(ecx as usize);
            edx = if dx == si { 0 } else { (CLAIMS + dx as usize * 12) as u32 };
            if rd(ecx as usize + 4) == owner {
                let mut g = Regs { eax: head, ecx, edx, ebx: p.ebx, esi: p.esi, edi: owner, ebp: p.ebp };
                call_full4(CLAIM_FREE_ADDR, &mut g, [0; 4]);
                return (g.eax, g.ecx, g.edx);
            }
            ecx = edx;
        }
        (head, p.ecx, edx)
    }
}

extern "C" fn claim_remove_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let ce = std::cell::Cell::new((p.eax, p.ecx, p.edx));
    unsafe {
        shadow_run(CLAIM_REMOVE, &p, std::ptr::null_mut(), 0, false, || claim_regions(if p.eax != 0 { p.eax + 0x2A } else { 0 }), || {
            ce.set(claim_remove(&p));
            0
        })
    };
    (r.eax, r.ecx, r.edx) = ce.get();
}
regs_thunk!(claim_remove_thunk, claim_remove_entry);

// --- 0xA1F770 nav_route_push (ESI = route; stack: record*, bool, bool) --------------------------------------

/// A float loaded and stored back by x87 (`fld dword / fstp dword`): a signalling NaN comes out quiet.
fn f32_through_x87(bits: u32) -> u32 {
    if bits & 0x7F80_0000 == 0x7F80_0000 && bits & 0x7F_FFFF != 0 { bits | 0x40_0000 } else { bits }
}

/// Route entries are 12 bytes at `route + 12 * i`: {f32 cost, record*, flags byte (+8)}; count byte +0x3C.
/// Record 0: nothing. Count < 3: an entry already holding the record means nothing changes, else the
/// count grows and the new entry is the next slot. Count >= 3 (unsigned): the first entry's list is freed
/// when its flag 4 is set (list_free on `route + 4`), entries 1..2 move down by memmove(route, route + 12,
/// 24), bytes +0x30 and +0x24 are decremented and the new entry is the third (route + 0x18). Flags byte:
/// (arg3 & 1) << 2 | (arg2 & 1) << 1 | old & 0xE0, then bit 5 = (record byte +0x30 << 2) & 0x20 when
/// `arg3 & 0xFF` is non-zero, else cleared. [entry + 4] = record. Cost f32: record `[+0x10]` bit 19 set
/// gives 1000.0 (0xE98030); clear: lane type = byte `[+0x28] >> 4`, >= 3 gives 10.0 (0xDD0550), else the
/// f32 table 0x223E3E8[type]. The cost also lands in the (dead) first stack-argument slot.
///
/// Returns (EAX, ECX, EDX) as the original leaves them (EBX / EBP / EDI are saved and restored). At the two
/// callee calls the registers are the ones the original has there (EBX = input with BL = the second argument,
/// EBP = the record, ECX / EDX as computed).
unsafe fn route_push(p: &Pushad, args: *mut u32) -> (u32, u32, u32) {
    unsafe {
        let route = p.esi;
        let rec = *args;
        let a2 = *args.add(1) as u8;
        let a3 = *args.add(2) as u8;
        if rec == 0 {
            return (p.eax, p.ecx, p.edx);
        }
        let rt = route as usize;
        let cnt = rb(rt + 0x3C);
        let ebx = (p.ebx & !0xFF) | a2 as u32;
        let mut edx = (p.edx & !0xFF) | cnt as u32;
        let mut eax = p.eax;
        let mut ecx;
        let e;
        if cnt < 3 {
            let n = cnt as usize;
            ecx = route + 4;
            for i in 0..n {
                if rd(ecx as usize) == rec {
                    return (i as u32, ecx, edx);
                }
                ecx += 12;
            }
            edx = (edx & !0xFF) | (cnt.wrapping_add(1)) as u32;
            wb(rt + 0x3C, cnt + 1);
            e = rt + 12 * n;
            ecx = e as u32;
        } else {
            if rb(rt + 8) & 4 != 0 {
                let mut g = Regs { eax: route + 4, ecx: p.ecx, edx, ebx, esi: route, edi: p.edi, ebp: rec };
                call_full4(NAV_ROUTE_LIST_FREE, &mut g, [0; 4]);
                (eax, edx) = (g.eax, g.edx);
            }
            let mut g = Regs { eax, ecx: route + 12, edx, ebx, esi: route, edi: p.edi, ebp: rec };
            call_full4(MEMMOVE, &mut g, [route, route + 12, 0x18, 0]);
            edx = g.edx;
            wb(rt + 0x30, rb(rt + 0x30).wrapping_add(0xFF));
            wb(rt + 0x24, rb(rt + 0x24).wrapping_add(0xFF));
            e = rt + 0x18;
            ecx = route + 0x18;
        }
        edx = (edx & !0xFF) | a3 as u32;
        let old = rb(e + 8);
        let mut f = (((a3 & 1) << 1 | (a2 & 1)) << 1) | (old & 0xE0);
        if a3 != 0 {
            let d = rb(rec as usize + 0x30).wrapping_shl(2);
            f = ((d ^ f) & 0x20) ^ f;
            edx = (edx & !0xFF) | f as u32;
        } else {
            f &= 0xDF;
        }
        wb(e + 8, f);
        wd(e + 4, rec);
        let x = rd(rec as usize + 0x10) >> 0x13;
        eax = (x & !0xFF) | ((x as u8 ^ 1) & 1) as u32;
        let bits = if x & 1 != 0 {
            rd(0x00E9_8030)
        } else {
            let t = rb(rec as usize + 0x28) >> 4;
            eax = (eax & !0xFF) | t as u32;
            if t >= 3 {
                rd(0x00DD_0550)
            } else {
                edx = t as u32;
                rd(0x0223_E3E8 + t as usize * 4)
            }
        };
        let q = f32_through_x87(bits);
        *args = q;
        wd(e, q);
        (eax, ecx, edx)
    }
}

extern "C" fn route_push_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    let ce = std::cell::Cell::new((p.eax, p.ecx, p.edx));
    unsafe {
        shadow_run(
            ROUTE_PUSH,
            &p,
            args as *mut u32,
            3,
            false,
            || {
                let mut v = vec![(p.esi as usize, 0x40)];
                if rb(p.esi as usize + 0x3C) >= 3 && rb(p.esi as usize + 8) & 4 != 0 {
                    v.push((ROUTE_POOL, ROUTE_POOL_SIZE));
                    v.push((ROUTE_FREE_HEAD, 4));
                }
                Some(v)
            },
            || {
                ce.set(route_push(&p, args as *mut u32));
                0
            },
        )
    };
    (r.eax, r.ecx, r.edx) = ce.get();
}
regs_thunk!(route_push_thunk, route_push_entry);

// --- nav detours: 40-byte entries at 0x2DEE0B8, rings 0x21F2C04 (free) / 0x21F2C08 (active) ------------------

const DET_TABLE: usize = 0x02DE_E0B8;
const DET_GEN: usize = 0x021F_2C00;
const DET_FREE: usize = 0x021F_2C04;
const DET_ACTIVE: usize = 0x021F_2C08;
const DET_RELEASE_HULL: usize = 0x00A0_AED0;

/// EAX = owner handle, EDX = kind, stack = u16 extra. Kind 0: object table 0x2149C64 (record
/// `[((h & 0xFFF) << 4) + base]`, non-null, `[rec + 0x44] == h`); kind 1: `0x2AE50E0 + (h & 0xFFFF) * 0x134`
/// with `[+8] == h`; kind 2: `0x2674DE0 + (h & 0x1FF) * 0x208` with `[+0x10] == h`; a zero handle or any other
/// kind gives -1. Then the head of the free ring (-1 when empty) becomes the entry: +0x10 = kind, +0xC =
/// owner, u16 +0x14 = extra, handle = index | old generation << 12 (index = (entry - table) / 40, the
/// generation counter 0x21F2C00 advances by one, & 0x7FFFF), +0x18 = 0; it leaves the free ring (head
/// moves on, 0 when it was the only one) and goes in at the FRONT of the active ring (head = entry,
/// entry.next = old head, old tail.next = old head.prev = entry; an empty ring links the entry to itself).
///
/// Returns (EAX, ECX, EDX) as the original leaves them: ECX is the kind chain's leftover (`kind - 2`, 0, the
/// record pointer) on a failure and the new entry on success; EDX is the kind, or the old active head on success.
unsafe fn detour_create(owner: u32, kind: u32, extra: u16) -> (u32, u32, u32) {
    unsafe {
        let mut ecx = 0u32;
        let ok = match kind {
            0 => {
                owner != 0 && {
                    let rec = rd(0x0214_9C64 + ((owner & 0xFFF) << 4) as usize);
                    ecx = rec;
                    rec != 0 && rd(rec as usize + 0x44) == owner
                }
            }
            1 => {
                owner != 0 && {
                    ecx = 0x02AE_50E0 + (owner & 0xFFFF) * 0x134;
                    rd(ecx as usize + 8) == owner
                }
            }
            2 => {
                owner != 0 && {
                    ecx = 0x0267_4DE0 + (owner & 0x1FF) * 0x208;
                    rd(ecx as usize + 0x10) == owner
                }
            }
            _ => {
                ecx = kind.wrapping_sub(2);
                false
            }
        };
        if !ok {
            return (0xFFFF_FFFF, ecx, kind);
        }
        let e = rd(DET_FREE) as usize;
        if e == 0 {
            return (0xFFFF_FFFF, 0, kind);
        }
        wd(e + 0x10, kind);
        wd(e + 0xC, owner);
        ww(e + 0x14, extra);
        let d = (e as u32).wrapping_sub(DET_TABLE as u32) as i32;
        let hi = ((d as i64 * 0x6666_6667) >> 32) as i32;
        let q = (hi >> 4) as u32;
        let idx = q.wrapping_add(q >> 31);
        let gen_old = rd(DET_GEN);
        wd(DET_GEN, gen_old.wrapping_add(1) & 0x7FFFF);
        let next = rd(e);
        let handle = idx | (gen_old << 12);
        wd(e + 0x18, 0);
        wd(e + 8, handle);
        if next == e as u32 {
            wd(DET_FREE, 0);
        } else {
            let prev = rd(e + 4) as usize;
            wd(DET_FREE, next);
            if prev != 0 {
                wd(prev, rd(e));
            }
            let nx = rd(e) as usize;
            if nx != 0 {
                wd(nx + 4, rd(e + 4));
            }
        }
        let head = rd(DET_ACTIVE) as usize;
        wd(e + 4, 0);
        wd(e, 0);
        if head == 0 {
            wd(e + 4, e as u32);
            wd(e, e as u32);
            wd(DET_ACTIVE, e as u32);
            return (rd(e + 8), e as u32, 0);
        }
        let tail = rd(head + 4) as usize;
        wd(tail, e as u32);
        wd(e + 4, rd(head + 4));
        wd(head + 4, e as u32);
        wd(e, head as u32);
        wd(DET_ACTIVE, e as u32);
        (rd(e + 8), e as u32, head as u32)
    }
}

/// Entries touched by a detour create / destroy: the entry, its ring neighbours, both ring heads and the
/// tails, plus the three globals.
fn detour_regions(e: usize, linked: bool) -> Vec<(usize, usize)> {
    unsafe {
        let mut v = vec![(DET_GEN, 12)];
        let mut add = |p: usize| {
            if p != 0 {
                v.push((p, 40));
            }
        };
        add(e);
        if e != 0 && linked {
            add(rd(e + 4) as usize);
            add(rd(e) as usize);
        }
        for ring in [DET_FREE, DET_ACTIVE] {
            let h = rd(ring) as usize;
            add(h);
            if h != 0 {
                add(rd(h + 4) as usize);
            }
        }
        v
    }
}

extern "C" fn detour_create_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    unsafe {
        let extra = *args as u16;
        let ce = std::cell::Cell::new((p.ecx, p.edx));
        r.eax = shadow_run(
            DETOUR_CREATE,
            &p,
            args as *mut u32,
            1,
            true,
            || Some(detour_regions(rd(DET_FREE) as usize, true)),
            || {
                let (eax, ecx, edx) = detour_create(p.eax, p.edx, extra);
                ce.set((ecx, edx));
                eax
            },
        );
        (r.ecx, r.edx) = ce.get();
    }
}
regs_thunk!(detour_create_thunk, detour_create_entry);

/// ECX = handle. -1, or an entry whose +8 is not the handle (generation / index check), or one already
/// holding -1: nothing. Else +8 = -1 and, when the hull pointer +0x18 is non-null, nav_detour_release_hull
/// (0xA0AED0; EDI = entry, which also needs EAX = index, ECX = handle, EDX = -1 as set up here) runs;
/// then the entry leaves the active ring (head = next, or 0 for a lone entry which skips the unlink) and
/// goes in before the head of the free ring (an empty one takes it as head, linked to itself).
unsafe fn detour_destroy(h: u32, esi: u32, call_release: bool) {
    unsafe {
        if h == 0xFFFF_FFFF {
            return;
        }
        let idx = h & 0xFFF;
        let e = DET_TABLE + idx as usize * 40;
        if rd(e + 8) != h || rd(e + 8) == 0xFFFF_FFFF {
            return;
        }
        let hull = rd(e + 0x18);
        wd(e + 8, 0xFFFF_FFFF);
        if hull != 0 && call_release {
            call_regs(DET_RELEASE_HULL, idx, h, 0xFFFF_FFFF, esi, e as u32, &[]);
        }
        let mut unlink = true;
        if rd(DET_ACTIVE) == e as u32 {
            let nx = rd(e);
            if nx == e as u32 {
                wd(DET_ACTIVE, 0);
                unlink = false;
            } else {
                wd(DET_ACTIVE, nx);
            }
        }
        if unlink {
            let prev = rd(e + 4) as usize;
            if prev != 0 {
                wd(prev, rd(e));
            }
            let nx = rd(e) as usize;
            if nx != 0 {
                wd(nx + 4, rd(e + 4));
            }
        }
        let f = rd(DET_FREE) as usize;
        wd(e + 4, 0);
        wd(e, 0);
        if f == 0 {
            wd(e, e as u32);
            wd(e + 4, e as u32);
            wd(DET_FREE, e as u32);
            return;
        }
        wd(e + 4, rd(f + 4));
        wd(e, f as u32);
        let t = rd(f + 4) as usize;
        wd(t, e as u32);
        wd(f + 4, e as u32);
    }
}

/// The relocated original with a real `call 0xA0AED0` (used when the shadow disagrees).
static DESTROY_REAL: AtomicUsize = AtomicUsize::new(0);

/// The hull release is unbounded (it reaches into the Havok / hull rings), so the shadow runs the original
/// copy with that call replaced by nops against `ours` with the call left out (they must write the same
/// bytes), puts the memory back, and then runs `ours` for real. A disagreement runs the whole original.
extern "C" fn detour_destroy_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    unsafe {
        if let Some((n, orig)) = shadowing(DETOUR_DESTROY) {
            let h = p.ecx;
            let e = if h != 0xFFFF_FFFF { DET_TABLE + (h & 0xFFF) as usize * 40 } else { 0 };
            let reg = detour_regions(e, e != 0 && rd(e + 8) == h);
            let pre = snap(&reg);
            let inp = Regs::of(&p);
            let mut o = inp;
            call_full4(orig, &mut o, [0; 4]);
            check_preserved(DETOUR_DESTROY, &inp, &o);
            let after_orig = snap(&reg);
            restore(&reg, &pre);
            detour_destroy(h, p.esi, false);
            let after_ours = snap(&reg);
            restore(&reg, &pre);
            if after_ours != after_orig {
                let diff = after_ours.iter().zip(&after_orig).position(|(a, b)| a != b);
                mismatch(DETOUR_DESTROY, n, format!("in {inp:x?}: first differing region {diff:?}"));
                let real = DESTROY_REAL.load(Ordering::Relaxed);
                if real != 0 {
                    let mut o2 = inp;
                    call_full4(real, &mut o2, [0; 4]);
                    return;
                }
            }
        }
        detour_destroy(p.ecx, p.esi, true);
    }
}
regs_thunk!(detour_destroy_thunk, detour_destroy_entry);


// --- 0xA17F90 nav_route_record_alloc (no args -> EAX = record or 0) -------------------------------------------

/// Pops the head of the free ring 0x2203AB8 (0 = empty: EAX 0). The record gets +0x24 / +0x28 / +0x2C = -1
/// and flag byte +0x30 = 0x20 (cleared, then 0x20 set); a single-node ring leaves the head 0, otherwise the
/// head takes the next link and the record is unlinked (+0x1C next, +0x20 prev); its links end 0.
unsafe fn route_record_alloc() -> u32 {
    unsafe {
        let e = rd(ROUTE_FREE_HEAD);
        if e == 0 {
            return 0;
        }
        let r = e as usize;
        wd(r + 0x28, 0xFFFF_FFFF);
        wd(r + 0x24, 0xFFFF_FFFF);
        wd(r + 0x2C, 0xFFFF_FFFF);
        wb(r + 0x30, 0);
        let nx = rd(r + 0x1C);
        if nx == e {
            wb(r + 0x30, rb(r + 0x30) | 0x20);
            wd(ROUTE_FREE_HEAD, 0);
            wd(r + 0x20, 0);
            wd(r + 0x1C, 0);
            return e;
        }
        wd(ROUTE_FREE_HEAD, nx);
        let prev = rd(r + 0x20) as usize;
        if prev != 0 {
            wd(prev + 0x1C, rd(r + 0x1C));
        }
        let next = rd(r + 0x1C) as usize;
        if next != 0 {
            wd(next + 0x20, rd(r + 0x20));
        }
        wb(r + 0x30, rb(r + 0x30) | 0x20);
        wd(r + 0x20, 0);
        wd(r + 0x1C, 0);
        e
    }
}

extern "C" fn record_alloc_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    // a record: ECX = &record.next, EDX = the next link it held (`mov edx, [ecx]`)
    let head = unsafe { rd(ROUTE_FREE_HEAD) };
    let nx = if head != 0 { unsafe { rd(head as usize + 0x1C) } } else { 0 };
    r.eax = unsafe { shadow_run(RECORD_ALLOC, &p, std::ptr::null_mut(), 0, true, || route_pool_regions(0), || route_record_alloc()) };
    if head != 0 {
        r.ecx = head.wrapping_add(0x1C);
        r.edx = nx;
    }
}
regs_thunk!(record_alloc_thunk, record_alloc_entry);

// --- 0xB2DB90 vehicle_ai_obstacle_record_alloc (EDI = vehicle -> EAX = record or 0) --------------------------

const OBSTACLE_RING: usize = 0x022B_1458;

/// Pops the head of the obstacle record pool ring (global 0x22B1458, links +0x14 next / +0x18 prev; empty =
/// EAX 0) and appends it at the END of the vehicle's chain (`[vehicle + 0x856C]` = head): a single-record
/// ring empties the global, otherwise the global takes the next and the record is unlinked; the record's
/// links are cleared, an empty chain makes it the head linked to itself, otherwise
/// record.prev = tail, record.next = head, tail.next = head.prev = record.
///
/// Returns (EAX, ECX, EDX) as the original leaves them: the record's link addresses, or the chain's tail / head.
unsafe fn obstacle_record_alloc(vehicle: u32, ecx_in: u32, edx_in: u32) -> (u32, u32, u32) {
    unsafe {
        let e = rd(OBSTACLE_RING);
        if e == 0 {
            return (0, ecx_in, edx_in);
        }
        let r = e as usize;
        let next = rd(r + 0x14);
        if next == e {
            wd(OBSTACLE_RING, 0);
        } else {
            let prev = rd(r + 0x18) as usize;
            wd(OBSTACLE_RING, next);
            if prev != 0 {
                wd(prev + 0x14, rd(r + 0x14));
            }
            let nx = rd(r + 0x14) as usize;
            if nx != 0 {
                wd(nx + 0x18, rd(r + 0x18));
            }
        }
        wd(r + 0x18, 0);
        wd(r + 0x14, 0);
        let hp = vehicle as usize + 0x856C;
        let head = rd(hp) as usize;
        if head == 0 {
            wd(r + 0x14, e);
            wd(r + 0x18, e);
            wd(hp, e);
            return (e, e + 0x18, e + 0x14);
        }
        let tail = rd(head + 0x18);
        wd(r + 0x18, tail);
        wd(r + 0x14, rd(hp));
        let h2 = rd(hp) as usize;
        let t2 = rd(h2 + 0x18) as usize;
        wd(t2 + 0x14, e);
        let h3 = rd(hp) as usize;
        wd(h3 + 0x18, e);
        (e, t2 as u32, h3 as u32)
    }
}

/// Obstacle records are 0x1C bytes; every record the alloc / release can touch, as whole records.
fn obstacle_regions(extra_head: usize) -> Vec<(usize, usize)> {
    unsafe {
        let mut v = vec![(OBSTACLE_RING, 4)];
        let mut add = |p: usize| {
            if p != 0 {
                v.push((p, 0x1C));
            }
        };
        let h = rd(OBSTACLE_RING) as usize;
        add(h);
        if h != 0 {
            add(rd(h + 0x14) as usize);
            add(rd(h + 0x18) as usize);
        }
        if extra_head != 0 {
            let ch = rd(extra_head) as usize;
            add(ch);
            if ch != 0 {
                add(rd(ch + 0x18) as usize);
                add(rd(ch + 0x14) as usize);
            }
        }
        v
    }
}

extern "C" fn obstacle_alloc_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let ce = std::cell::Cell::new((p.ecx, p.edx));
    r.eax = unsafe {
        shadow_run(
            OBSTACLE_ALLOC,
            &p,
            std::ptr::null_mut(),
            0,
            true,
            || {
                let mut v = obstacle_regions(p.edi as usize + 0x856C);
                v.push((p.edi as usize + 0x856C, 4));
                Some(v)
            },
            || {
                let (eax, ecx, edx) = obstacle_record_alloc(p.edi, p.ecx, p.edx);
                ce.set((ecx, edx));
                eax
            },
        )
    };
    (r.ecx, r.edx) = ce.get();
}
regs_thunk!(obstacle_alloc_thunk, obstacle_alloc_entry);

// --- 0xB2DC40 vehicle_ai_obstacle_chain_release (EAX = block, chain head at [block + 0x18]) --------------------

/// Hands the block's obstacle chain back to the pool ring: an empty ring simply becomes the chain (global =
/// head, block slot 0). Otherwise (non-empty chain) the whole chain is spliced in before the ring head:
/// ring tail.next = chain head, chain tail.next = ring head, chain head.prev = ring tail, ring head.prev =
/// chain tail. The block's slot ends 0.
///
/// Returns (ECX, EDX) as the original leaves them: the ring head (or the chain head for an empty ring) and the
/// chain head / 0.
unsafe fn obstacle_chain_release(block: u32, edx_in: u32) -> (u32, u32) {
    unsafe {
        let b = block as usize;
        let ring = rd(OBSTACLE_RING);
        if ring == 0 {
            let ch = rd(b + 0x18);
            wd(OBSTACLE_RING, ch);
            wd(b + 0x18, 0);
            return (ch, edx_in);
        }
        let ch = rd(b + 0x18) as usize;
        let mut edx = 0u32;
        if ch != 0 {
            let rc = ring as usize;
            let rtail = rd(rc + 0x18) as usize;
            wd(rtail + 0x14, ch as u32);
            let ch2 = rd(b + 0x18) as usize;
            let ctail = rd(ch2 + 0x18) as usize;
            wd(ctail + 0x14, ring);
            let ch3 = rd(b + 0x18) as usize;
            let rtail2 = rd(rc + 0x18);
            let ctail2 = rd(ch3 + 0x18);
            wd(ch3 + 0x18, rtail2);
            wd(rc + 0x18, ctail2);
            edx = ch3 as u32;
        }
        wd(b + 0x18, 0);
        (ring, edx)
    }
}

extern "C" fn obstacle_release_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let ce = std::cell::Cell::new((p.ecx, p.edx));
    unsafe {
        shadow_run(
            OBSTACLE_RELEASE,
            &p,
            std::ptr::null_mut(),
            0,
            false,
            || {
                let mut v = obstacle_regions(p.eax as usize + 0x18);
                v.push((p.eax as usize + 0x18, 4));
                Some(v)
            },
            || {
                ce.set(obstacle_chain_release(p.eax, p.edx));
                0
            },
        )
    };
    (r.ecx, r.edx) = ce.get();
}
regs_thunk!(obstacle_release_thunk, obstacle_release_entry);

// --- 0xA052D0 nav_chunk_cell_index (EAX = cell, stack: chunk record, &out -> EAX 0 / 1 / 2) ------------------

const NAV_CHUNK_CELL_INDEX: usize = 0x00A0_52D0;

/// `u16[cell + 0x2C] != u16[rec + 8]` gives 0. Else the two cell arrays in turn (`[rec + 0x240]`, then
/// `[rec + 0x248]`, skipped when null): `q = (cell - [arr + 0x14]) / 48` (hi32(d * 0x2AAAAAAB) sar 3 plus the
/// sign bit); a q that is negative (signed) or >= u16[arr + 0x10] (signed compare) rejects. The first array
/// that accepts stores q at `*out` and returns 1, the second returns 2, none returns 0.
///
/// Returns (EAX, ECX, EDX) as the original leaves them: the first array leaves ECX = the byte distance (or its
/// u16 count) and EDX = the signed quotient; the second ECX = the array and EDX = its u16 count.
unsafe fn chunk_cell_index(cell: u32, rec: u32, out: u32, ecx_in: u32, edx_in: u32) -> (u32, u32, u32) {
    unsafe {
        let r = rec as usize;
        if rd(cell as usize + 0x2C) as u16 != rd(r + 8) as u16 {
            return (0, ecx_in, edx_in);
        }
        let (mut ecx, mut edx) = (ecx_in, edx_in);
        for (slot, ret) in [(0x240usize, 1u32), (0x248, 2)] {
            let arr = rd(r + slot) as usize;
            if arr == 0 {
                ecx = 0;
                continue;
            }
            let d = cell.wrapping_sub(rd(arr + 0x14)) as i32;
            let hi = ((d as i64 * 0x2AAA_AAAB) >> 32) as i32;
            let q0 = (hi >> 3) as u32;
            let q = q0.wrapping_add(q0 >> 31) as i32;
            edx = q0;
            let cnt = rd(arr + 0x10) & 0xFFFF;
            if ret == 1 {
                ecx = d as u32;
            } else {
                ecx = arr as u32;
            }
            if q < 0 {
                continue;
            }
            if ret == 1 {
                ecx = cnt;
            } else {
                edx = cnt;
            }
            if q >= cnt as i32 {
                continue;
            }
            wd(out as usize, q as u32);
            return (ret, ecx, edx);
        }
        (0, ecx, edx)
    }
}

extern "C" fn chunk_cell_index_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    unsafe {
        let (rec, out) = (*args, *args.add(1));
        let ce = std::cell::Cell::new((p.ecx, p.edx));
        r.eax = shadow_run(
            CHUNK_CELL_INDEX,
            &p,
            args as *mut u32,
            2,
            true,
            || Some(vec![(out as usize, 4)]),
            || {
                let (eax, ecx, edx) = chunk_cell_index(p.eax, rec, out, p.ecx, p.edx);
                ce.set((ecx, edx));
                eax
            },
        );
        (r.ecx, r.edx) = ce.get();
    }
}
regs_thunk!(chunk_cell_index_thunk, chunk_cell_index_entry);

// --- 0xA02C10 nav_cell_locate (EAX = cell, EDI = &idx, stack: &chunk, &kind -> AL) -----------------------------

/// `c = u16[cell + 0x2C]`; 0xFFFF, >= 0x866 (unsigned) or a null record give AL 0. Else
/// nav_chunk_cell_index(EAX = cell, rec, &tmp): 0 gives AL 0, 1 stores chunk = u16[rec + 8], kind 0, idx = tmp
/// (EAX = 1), 2 the same with kind 1 (EAX = tmp with AL 1). Returns EAX as the original leaves it (the
/// upper bits are the cell's, or the callee's leftovers).
unsafe fn cell_locate(cell: u32, idx_p: u32, chunk_p: u32, kind_p: u32) -> u32 {
    unsafe {
        let c = rd(cell as usize + 0x2C) & 0xFFFF;
        if c == 0xFFFF || c >= 0x866 {
            return cell & !0xFF;
        }
        let rec = rd(CHUNKS + c as usize * 4);
        if rec == 0 {
            return cell & !0xFF;
        }
        let mut tmp = 0u32;
        let tp = &mut tmp as *mut u32;
        let r = call_regs(NAV_CHUNK_CELL_INDEX, cell, 0, 0, 0, 0, &[rec, tp as u32]);
        let t = std::ptr::read_volatile(tp);
        match r {
            0 => 0,
            1 => {
                wd(chunk_p as usize, rd(rec as usize + 8) & 0xFFFF);
                wd(kind_p as usize, 0);
                wd(idx_p as usize, t);
                1
            }
            2 => {
                wd(chunk_p as usize, rd(rec as usize + 8) & 0xFFFF);
                wd(kind_p as usize, 1);
                wd(idx_p as usize, t);
                (t & !0xFF) | 1
            }
            _ => r.wrapping_sub(2) & !0xFF,
        }
    }
}

extern "C" fn cell_locate_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    unsafe {
        let (chunk_p, kind_p) = (*args, *args.add(1));
        r.eax = shadow_run(
            CELL_LOCATE,
            &p,
            args as *mut u32,
            2,
            true,
            || Some(vec![(chunk_p as usize, 4), (kind_p as usize, 4), (p.edi as usize, 4)]),
            || cell_locate(p.eax, p.edi, chunk_p, kind_p),
        );
    }
}
regs_thunk!(cell_locate_thunk, cell_locate_entry);


// --- 0xC03910 spline_eval_position (EAX = spline, ESI = &out vec3, stack f32 t, `ret 4`) -----------------------

/// Like `regs_thunk!` but the original pops its one stack argument (`ret 4`).
macro_rules! regs_thunk_ret4 {
    ($name:ident, $f:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            std::arch::naked_asm!(
                "sub esp, 128",
                "movups [esp], xmm0", "movups [esp + 16], xmm1", "movups [esp + 32], xmm2", "movups [esp + 48], xmm3",
                "movups [esp + 64], xmm4", "movups [esp + 80], xmm5", "movups [esp + 96], xmm6", "movups [esp + 112], xmm7",
                "pushad",
                "mov eax, esp",
                "lea ecx, [esp + 164]",
                "push ecx",
                "push eax",
                "call {f}",
                "add esp, 8",
                "popad",
                "movups xmm0, [esp]", "movups xmm1, [esp + 16]", "movups xmm2, [esp + 32]", "movups xmm3, [esp + 48]",
                "movups xmm4, [esp + 64]", "movups xmm5, [esp + 80]", "movups xmm6, [esp + 96]", "movups xmm7, [esp + 112]",
                "add esp, 128",
                "ret 4",
                f = sym $f,
            )
        }
    };
}

const SPLINE_DEFAULT: usize = 0x0252_A6D0;
const SPLINE_C1: usize = 0x00E5_BFF8;
const SPLINE_C2: usize = 0x00E5_BF40;

unsafe fn rd_f64(p: usize) -> f64 {
    unsafe { f64::from_bits(rd(p) as u64 | (rd(p + 4) as u64) << 32) }
}

/// `cvttss2si`: truncation, NaN and out-of-range values give 0x80000000.
fn cvtt(t: f32) -> i32 {
    if t.is_nan() || t >= 2147483648.0 || t < -2147483648.0 { i32::MIN } else { t as i32 }
}

unsafe fn copy_vec3(dst: usize, src: usize) {
    unsafe {
        for k in 0..3 {
            wd(dst + 4 * k, rd(src + 4 * k));
        }
    }
}

/// Spline = {points vec3*, tangent-A vec3* (+4), tangent-B vec3* (+8), int count (+0xC)}. Count < 2 (signed)
/// copies the default vec3 at 0x252A6D0. Otherwise i = cvttss2si(t): negative (including NaN / huge) copies
/// point 0, i >= count - 1 (signed) copies the last point. Interior: u = f32(t - i), F2 = f32(u*u),
/// F3 = f32(F2*u), H0 = f32((F2 - u)*3 - F3 + 1), N = f32((u + F3 - 2*F2)*3), P = f32(3*(F2 - F3)); per axis
/// (pts = point i / i+1, tb = tangent-B[i], ta = tangent-A[i+1]):
///   y: Q1 = f32(pi*H0), Q2 = f32(Q1 + pj*F3), Q3 = f32(tb*N + Q2), out = f32(ta*P + Q3)
///   z: the same chain; x: X1 = f32(H0*pi), X2 = f32(F3*pj + X1), X3 = f32(N*tb + X2), out = f32(ta*P + X3).
/// Every intermediate that the original stores to the stack rounds to f32, the rest stays f64 (53-bit
/// precision). The dead stack-argument slot ends up holding X3.
unsafe fn spline_eval_position(spline: u32, out: u32, args: *mut u32) {
    unsafe {
        let (s, o) = (spline as usize, out as usize);
        let count = rd(s + 0xC) as i32;
        if count < 2 {
            copy_vec3(o, SPLINE_DEFAULT);
            return;
        }
        let t = rf(args as usize);
        let i = cvtt(t);
        let pts = rd(s) as usize;
        if i < 0 {
            copy_vec3(o, pts);
            return;
        }
        if i >= count - 1 {
            copy_vec3(o, pts.wrapping_add((count as usize).wrapping_mul(12)).wrapping_sub(12));
            return;
        }
        let (c1, c2) = (rd_f64(SPLINE_C1), rd_f64(SPLINE_C2));
        let iu = i as usize;
        let pi = pts + iu * 12;
        let pj = pts + (iu + 1) * 12;
        let tb = rd(s + 8) as usize + iu * 12;
        let ta = rd(s + 4) as usize + (iu + 1) * 12;
        let u = ((t as f64) - (i as f64)) as f32;
        let ud = u as f64;
        let f2 = (ud * ud) as f32;
        let f2d = f2 as f64;
        let f3 = (f2d * ud) as f32;
        let f3d = f3 as f64;
        let h0d = ((f2d - ud) * c1 - f3d + c2) as f32 as f64;
        let nd = ((ud + (f3d - f2d - f2d)) * c1) as f32 as f64;
        let pd = (c1 * (f2d - f3d)) as f32 as f64;
        // y
        let q1 = (rf(pi + 4) as f64 * h0d) as f32;
        let q2 = (q1 as f64 + rf(pj + 4) as f64 * f3d) as f32;
        let q3 = (rf(tb + 4) as f64 * nd + q2 as f64) as f32;
        let y = (rf(ta + 4) as f64 * pd + q3 as f64) as f32;
        // z
        let z1 = (rf(pi + 8) as f64 * h0d) as f32;
        let z2 = (z1 as f64 + rf(pj + 8) as f64 * f3d) as f32;
        let z3 = (z2 as f64 + rf(tb + 8) as f64 * nd) as f32;
        let z = (z3 as f64 + rf(ta + 8) as f64 * pd) as f32;
        // x
        let x1 = (h0d * rf(pi) as f64) as f32;
        let x2 = (rf(pj) as f64 * f3d + x1 as f64) as f32;
        let x3 = (nd * rf(tb) as f64 + x2 as f64) as f32;
        let x = (rf(ta) as f64 * pd + x3 as f64) as f32;
        wf(o + 4, y);
        wf(o + 8, z);
        *args = x3.to_bits();
        wf(o, x);
    }
}

extern "C" fn spline_eval_position_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    unsafe {
        shadow_run(
            SPLINE_EVAL_POS,
            &p,
            args as *mut u32,
            1,
            false,
            || Some(vec![(p.esi as usize, 12)]),
            || {
                spline_eval_position(p.eax, p.esi, args as *mut u32);
                0
            },
        )
    };
}
regs_thunk_ret4!(spline_eval_position_thunk, spline_eval_position_entry);

// Round 3 (ports 36..55): all finished and checked offline against the original in an emulator (about 30000
// random cases, 0 differences; only a signalling-NaN quieting case differs in the emulator). Nothing is in
// progress. Not done: spline_param_at_distance*, lane walks, road_network_query, nav_tri_* with callees.

// --- 0xC03AF0 spline_eval_tangent (EAX = spline, ECX = &out vec3, stack f32 t, `ret 4`) --------------------

const SPLINE_K6: usize = 0x00E5_C058; // 6.0
const SPLINE_KM3: usize = 0x00E5_C858; // -3.0
const SPLINE_K9: usize = 0x00E5_C208; // 9.0
const SPLINE_KM12: usize = 0x00E5_C528; // -12.0
const SPLINE_KM9: usize = 0x00E5_C850; // -9.0
const SPLINE_K2: usize = 0x00E5_BFE8; // 2.0
const SPLINE_KM6: usize = 0x00E5_C500; // -6.0
const SPLINE_K18: usize = 0x00E5_C2F8; // 18.0
const SPLINE_K12: usize = 0x00E5_C530; // 12.0
const SPLINE_KM18: usize = 0x00E5_C848; // -18.0

/// Bezier tangent of the spline (control points: point i, tangent-B[i], tangent-A[i+1], point i+1; the
/// constants are read from the exe, 3.0 = SPLINE_C1). Count < 2 (signed): the default vec3. Then on
/// `comiss 0, t` / `jb` (taken for 0 < t and NaN): t <= 0 gives `f32(C1 * f32(tb[0] - p[0]))` per axis.
/// Otherwise the arg slot is overwritten with count - 1 and `t < count - 1` (x87 fcomi, jb: also NaN)
/// goes interior; the rest gives `f32(C1 * f32(p[last] - ta[last]))`. Interior: i = cvttss2si(t),
/// u = f32(t - i), F2 = f32(u*u), V1 = f32(K4*F2 + K3*u - C1) (K3 = 6, K4 = -3), V2 = f32(F2*9 + u*-12 + C1),
/// V3 = f32(K3*u + F2*-9), V4 = f32(F2 + (F2 + F2)); per axis I = f32(p[i]*V1), B = f32(tb[i]*V2),
/// P = f32(p[i+1]*V4), T = f32(ta[i+1]*V3), out = f32(f32(f32(I + P) + B) + T). Every `fstp dword` rounds
/// to f32, the rest stays f64 (53-bit precision). The dead stack-argument slot ends up holding V3's bits
/// (interior) or count - 1 (t >= count - 1); it is untouched for the first two cases.
unsafe fn spline_eval_tangent(spline: u32, out: u32, args: *mut u32) {
    unsafe {
        let (s, o) = (spline as usize, out as usize);
        let count = rd(s + 0xC) as i32;
        if count < 2 {
            copy_vec3(o, SPLINE_DEFAULT);
            return;
        }
        let t = rf(args as usize);
        let c1 = rd_f64(SPLINE_C1);
        if !(0.0 < t || t.is_nan()) {
            let (pts, tb) = (rd(s) as usize, rd(s + 8) as usize);
            for k in 0..3 {
                let d = (rf(tb + 4 * k) as f64 - rf(pts + 4 * k) as f64) as f32;
                wf(o + 4 * k, (d as f64 * c1) as f32);
            }
            return;
        }
        let cm1 = count.wrapping_sub(1);
        *args = cm1 as u32;
        if !(t.is_nan() || (t as f64) < cm1 as f64) {
            let (pts, ta) = (rd(s) as usize, rd(s + 4) as usize);
            let off = (count as usize).wrapping_mul(12).wrapping_sub(12);
            for k in 0..3 {
                let d = (rf(pts.wrapping_add(off) + 4 * k) as f64 - rf(ta.wrapping_add(off) + 4 * k) as f64) as f32;
                wf(o + 4 * k, (d as f64 * c1) as f32);
            }
            return;
        }
        let i = cvtt(t);
        let (k3, k4, k5, k6, k7) = (rd_f64(SPLINE_K6), rd_f64(SPLINE_KM3), rd_f64(SPLINE_K9), rd_f64(SPLINE_KM12), rd_f64(SPLINE_KM9));
        let u = ((t as f64) - (i as f64)) as f32;
        let ud = u as f64;
        let f2 = (ud * ud) as f32;
        let f2d = f2 as f64;
        let k3u = k3 * ud;
        let v1 = ((k4 * f2d + k3u) - c1) as f32 as f64;
        let v2 = ((f2d * k5 + ud * k6) + c1) as f32 as f64;
        let v3 = (k3u + f2d * k7) as f32;
        let v3d = v3 as f64;
        let v4 = (f2d + (f2d + f2d)) as f32 as f64;
        let (pts, ta0, tb0) = (rd(s) as usize, rd(s + 4) as usize, rd(s + 8) as usize);
        let iu = i as usize;
        let pi = pts.wrapping_add(iu.wrapping_mul(12));
        let pj = pts.wrapping_add(iu.wrapping_add(1).wrapping_mul(12));
        let ta = ta0.wrapping_add(iu.wrapping_add(1).wrapping_mul(12));
        let tb = tb0.wrapping_add(iu.wrapping_mul(12));
        let mut res = [0f32; 3];
        for (k, r) in res.iter_mut().enumerate() {
            let ii = (rf(pi + 4 * k) as f64 * v1) as f32;
            let bb = (rf(tb + 4 * k) as f64 * v2) as f32;
            let pp = (rf(pj + 4 * k) as f64 * v4) as f32;
            let tt = (rf(ta + 4 * k) as f64 * v3d) as f32;
            let q = (ii as f64 + pp as f64) as f32;
            let rr = (q as f64 + bb as f64) as f32;
            *r = (rr as f64 + tt as f64) as f32;
        }
        for (k, r) in res.iter().enumerate() {
            wf(o + 4 * k, *r);
        }
        *args = v3.to_bits();
    }
}

extern "C" fn spline_eval_tangent_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    unsafe {
        shadow_run(
            SPLINE_EVAL_TANGENT,
            &p,
            args as *mut u32,
            1,
            false,
            || Some(vec![(p.ecx as usize, 12)]),
            || {
                spline_eval_tangent(p.eax, p.ecx, args as *mut u32);
                0
            },
        )
    };
}
regs_thunk_ret4!(spline_eval_tangent_thunk, spline_eval_tangent_entry);

// --- 0xC03DC0 spline_eval_second_derivative (ECX = spline, EDX = &out vec3, stack f32 t, `ret 4`) -----------

/// Second derivative of the same Bezier. Count < 2 gives the default vec3. `comiss 0, t` / `jbe` is taken for
/// t >= 0 and NaN, so only t < 0 takes the first path: `6 * f32(ta[1] + f32(p[0] - f32(2 * tb[0])))` per
/// axis (f32 rounding after each step; K2 = 2, K6 = 6). Then the arg slot is overwritten with count - 1 and
/// `t < count - 1` (or NaN) goes interior; else `6 * f32(p[last] + f32(tb[count-2] - f32(2 * ta[last])))`.
/// Interior: i = cvttss2si(t), u = f32(t - i), W1 = f32(-6u + 6), W2 = f32(18u - 12), W3 = f32(-18u + 6),
/// W4 = f32(6u); per axis I = f32(p[i]*W1), B = f32(tb[i]*W2), T = f32(ta[i+1]*W3), P = f32(p[i+1]*W4),
/// out = f32(f32(f32(I + B) + T) + P). The dead stack-argument slot ends up holding W4's bits (interior),
/// count - 1 (t >= count - 1) or the untouched t (t < 0).
unsafe fn spline_eval_second_derivative(spline: u32, out: u32, args: *mut u32) {
    unsafe {
        let (s, o) = (spline as usize, out as usize);
        let count = rd(s + 0xC) as i32;
        if count < 2 {
            copy_vec3(o, SPLINE_DEFAULT);
            return;
        }
        let t = rf(args as usize);
        let (k2, k6) = (rd_f64(SPLINE_K2), rd_f64(SPLINE_K6));
        if t < 0.0 {
            let (pts, tb, ta1) = (rd(s) as usize, rd(s + 8) as usize, (rd(s + 4) as usize).wrapping_add(12));
            for k in 0..3 {
                let w = (rf(tb + 4 * k) as f64 * k2) as f32;
                let d = (rf(pts + 4 * k) as f64 - w as f64) as f32;
                let e = (rf(ta1 + 4 * k) as f64 + d as f64) as f32;
                wf(o + 4 * k, (e as f64 * k6) as f32);
            }
            return;
        }
        let cm1 = count.wrapping_sub(1);
        *args = cm1 as u32;
        if !(t.is_nan() || (t as f64) < cm1 as f64) {
            let (pts, ta, tb) = (rd(s) as usize, rd(s + 4) as usize, rd(s + 8) as usize);
            let off = (count as usize).wrapping_mul(12);
            let a_last = ta.wrapping_add(off).wrapping_sub(12);
            let b2 = tb.wrapping_add(off).wrapping_sub(24);
            let p_last = pts.wrapping_add(off).wrapping_sub(12);
            for k in 0..3 {
                let w = (rf(a_last + 4 * k) as f64 * k2) as f32;
                let d = (rf(b2 + 4 * k) as f64 - w as f64) as f32;
                let e = (rf(p_last + 4 * k) as f64 + d as f64) as f32;
                wf(o + 4 * k, (e as f64 * k6) as f32);
            }
            return;
        }
        let i = cvtt(t);
        let (kq, kb, kc, kd) = (rd_f64(SPLINE_KM6), rd_f64(SPLINE_K18), rd_f64(SPLINE_K12), rd_f64(SPLINE_KM18));
        let u = ((t as f64) - (i as f64)) as f32;
        let ud = u as f64;
        let w1 = (kq * ud + k6) as f32 as f64;
        let w2 = (ud * kb - kc) as f32 as f64;
        let w3 = (ud * kd + k6) as f32 as f64;
        let w4 = (k6 * ud) as f32;
        let w4d = w4 as f64;
        let (pts, ta0, tb0) = (rd(s) as usize, rd(s + 4) as usize, rd(s + 8) as usize);
        let iu = i as usize;
        let pi = pts.wrapping_add(iu.wrapping_mul(12));
        let pj = pts.wrapping_add(iu.wrapping_add(1).wrapping_mul(12));
        let ta = ta0.wrapping_add(iu.wrapping_add(1).wrapping_mul(12));
        let tb = tb0.wrapping_add(iu.wrapping_mul(12));
        let mut res = [0f32; 3];
        for (k, r) in res.iter_mut().enumerate() {
            let pp = (rf(pj + 4 * k) as f64 * w4d) as f32;
            let tt = (rf(ta + 4 * k) as f64 * w3) as f32;
            let bb = (rf(tb + 4 * k) as f64 * w2) as f32;
            let ii = (rf(pi + 4 * k) as f64 * w1) as f32;
            let q = (ii as f64 + bb as f64) as f32;
            let rr = (q as f64 + tt as f64) as f32;
            *r = (rr as f64 + pp as f64) as f32;
        }
        for (k, r) in res.iter().enumerate() {
            wf(o + 4 * k, *r);
        }
        *args = w4.to_bits();
    }
}

extern "C" fn spline_eval_2nd_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    unsafe {
        shadow_run(
            SPLINE_EVAL_2ND,
            &p,
            args as *mut u32,
            1,
            false,
            || Some(vec![(p.edx as usize, 12)]),
            || {
                spline_eval_second_derivative(p.ecx, p.edx, args as *mut u32);
                0
            },
        )
    };
}
regs_thunk_ret4!(spline_eval_2nd_thunk, spline_eval_2nd_entry);

// --- 0xA0AED0 nav_detour_release_hull (EDI = hull object; EAX = the original's leftover) -------------------------

const HULL_LIST: usize = 0x021F_B8C0; // list walked while the hull's ring node has flag bit 0
const HULL_FREE_RING: usize = 0x021F_C194;
const HULL_RING_FLAG: usize = 0x021F_C190; // ring head used with the flag set
const HULL_RING_PLAIN: usize = 0x021F_C198; // ring head used with the flag clear
const NAV_HULL_RELEASE: usize = 0x00A0_AED0;
const NAV_LIST_UNLINK: usize = 0x00A0_7DB0;
const NAV_HULL_FREE_REFS: usize = 0x00A0_7E20;

/// `node = [hull + 0x18]` (a ring node; 0 = nothing to do, EAX 0). Flag byte `[node + 8] & 1` set: for every
/// entry E of the circular list at [0x21FB8C0] (stops when the next link is the head or 0) with a sub-list
/// `[E + 0x2C]`, the first element whose `[+8]` equals `[hull + 8]` goes to 0xA07DB0 (EAX = element,
/// ECX = sub-list head, EDX = ESI = E, EDI = hull) and the sub-list scan stops; then the node leaves the ring
/// whose head slot is 0x21FC190. Flag clear: if `[node + 0x54]` is non-null 0xA07E20 runs (ESI = that, stack
/// arg 0) and the node is re-read; the head slot is 0x21FC198. A head slot equal to the node either clears a
/// single-node ring (`[node] == node`: [node] = 0, [[hull+0x18]+4] = 0, head = 0, straight to the free-ring
/// step) or moves to `[node]`. Then generic unlink (prev [+4], next [+0]), both links cleared, and the node
/// goes into the free ring 0x21FC194 (empty: self-linked and it becomes the head; else inserted before the
/// head), `[hull + 0x18] = 0`. Every field is re-read from memory exactly where the original re-reads it.
/// EAX leaves 0 (no node), the node (empty free ring) or the old free-ring head. ECX / EDX are passed through
/// to 0xA07E20 as the caller left them (nothing touches them before that call). No shadow: the ring writes are
/// unbounded; checked offline against the original in an emulator instead.
unsafe fn detour_release_hull(hull: u32, ecx_in: u32, edx_in: u32) -> u32 {
    unsafe {
        let h = hull as usize;
        let mut eax = rd(h + 0x18) as usize;
        if eax == 0 {
            return 0;
        }
        let single_clear;
        if rb(eax + 8) & 1 != 0 {
            let ebx = rd(HULL_LIST) as usize;
            if ebx != 0 {
                let mut esi = ebx;
                loop {
                    let ecx = rd(esi + 0x2C) as usize;
                    let mut e = ecx;
                    if e != 0 {
                        let edx = rd(h + 8);
                        loop {
                            if rd(e + 8) == edx {
                                call_regs(NAV_LIST_UNLINK, e as u32, ecx as u32, esi as u32, esi as u32, hull, &[]);
                                break;
                            }
                            e = rd(e) as usize;
                            if e == ecx || e == 0 {
                                break;
                            }
                        }
                    }
                    let next = rd(esi) as usize;
                    if next == ebx {
                        break;
                    }
                    esi = next;
                    if esi == 0 {
                        break;
                    }
                }
            }
            eax = rd(h + 0x18) as usize;
            if rd(HULL_RING_FLAG) as usize != eax {
                single_clear = false;
            } else if rd(eax) as usize == eax {
                wd(eax, 0);
                eax = rd(h + 0x18) as usize;
                wd(eax + 4, 0);
                wd(HULL_RING_FLAG, 0);
                single_clear = true;
            } else {
                wd(HULL_RING_FLAG, rd(eax));
                single_clear = false;
            }
        } else {
            let esi = rd(eax + 0x54);
            if esi != 0 {
                call_regs(NAV_HULL_FREE_REFS, eax as u32, ecx_in, edx_in, esi, hull, &[0]);
                eax = rd(h + 0x18) as usize;
            }
            if rd(HULL_RING_PLAIN) as usize != eax {
                single_clear = false;
            } else if rd(eax) as usize == eax {
                wd(eax, 0);
                let edx = rd(h + 0x18) as usize;
                wd(HULL_RING_PLAIN, 0);
                wd(edx + 4, 0);
                single_clear = true;
            } else {
                wd(HULL_RING_PLAIN, rd(eax));
                single_clear = false;
            }
        }
        if !single_clear {
            let prev = rd(eax + 4) as usize;
            if prev != 0 {
                wd(prev, rd(eax));
            }
            eax = rd(h + 0x18) as usize;
            if rd(eax) != 0 {
                let next = rd(eax) as usize;
                wd(next + 4, rd(eax + 4));
            }
            eax = rd(h + 0x18) as usize;
            wd(eax, 0);
            let ecx = rd(h + 0x18) as usize;
            wd(ecx + 4, 0);
        }
        eax = rd(HULL_FREE_RING) as usize;
        if eax == 0 {
            let n = rd(h + 0x18) as usize;
            wd(n, n as u32);
            let n = rd(h + 0x18) as usize;
            wd(n + 4, n as u32);
            wd(HULL_FREE_RING, rd(h + 0x18));
            wd(h + 0x18, 0);
            return n as u32;
        }
        let ecx = rd(h + 0x18) as usize;
        wd(ecx + 4, rd(eax + 4));
        let ecx = rd(h + 0x18) as usize;
        wd(ecx, eax as u32);
        let edx = rd(eax + 4) as usize;
        let ecx = rd(h + 0x18);
        wd(edx, ecx);
        let edx = rd(h + 0x18);
        wd(eax + 4, edx);
        wd(h + 0x18, 0);
        eax as u32
    }
}

extern "C" fn hull_release_entry(r: &mut Pushad, _: *const u32) {
    PORTS[HULL_RELEASE].calls.fetch_add(1, Ordering::Relaxed);
    r.eax = unsafe { detour_release_hull(r.edi, r.ecx, r.edx) };
}
regs_thunk!(hull_release_thunk, hull_release_entry);

// --- 0xB1EA90 road_route_total_length (ESI = ring head, stack u8 flag -> ST0, EAX = last link read) ---------

const ROAD_LEN_SCALE: usize = 0x00E5_BF70;

/// `sum` starts at 0.0f. Head 0: sum 0, EAX 0. Otherwise walks the ring from the head (EAX = ESI, link
/// [+0], stop when it equals the head or is 0): `ctl = [[p + 0xC] + 0x10]`, `rec = [p + 0xC]`; ctl bit 29
/// set skips the step; else x = f32 [rec + 0x14] (the load quiets a signalling NaN), when the flag byte == 1
/// and ctl bit 4 is set x = f32(x * [0xE5BF70]); `sum = f32(x + sum)`. Returns the sum in ST0 and
/// EAX = the final link (the head or 0).
/// Also returns the last record pointer and control word (ECX / EDX).
unsafe fn road_route_total_length(head: u32, flag: u8, ecx_in: u32, edx_in: u32) -> (f32, u32, u32, u32) {
    unsafe {
        let mut sum = 0.0f32;
        if head == 0 {
            return (sum, 0, ecx_in, edx_in);
        }
        let scale = rd_f64(ROAD_LEN_SCALE);
        let mut p = head;
        loop {
            let rec = rd(p as usize + 0xC) as usize;
            let ctl = rd(rec + 0x10);
            if ctl & 0x2000_0000 == 0 {
                let mut x = f32::from_bits(quiet32(rd(rec + 0x14)));
                if flag == 1 && ctl & 0x10 != 0 {
                    x = (x as f64 * scale) as f32;
                }
                sum = (x as f64 + sum as f64) as f32;
            }
            p = rd(p as usize);
            if p == head || p == 0 {
                return (sum, p, rec as u32, ctl);
            }
        }
    }
}

/// `fld dword` quiets a signalling NaN (bit 22 set) and keeps everything else.
fn quiet32(bits: u32) -> u32 {
    if bits & 0x7F80_0000 == 0x7F80_0000 && bits & 0x7F_FFFF != 0 { bits | 0x40_0000 } else { bits }
}

extern "C" fn road_route_len_entry(r: &mut Pushad, args: *const u32) -> f32 {
    let p = *r;
    let arg0 = unsafe { *args };
    let flag = arg0 as u8;
    let (mut ours, eax, ecx, edx) = unsafe { road_route_total_length(p.esi, flag, p.ecx, p.edx) };
    r.eax = eax;
    r.ecx = ecx;
    r.edx = edx;
    let Some((n, orig)) = shadowing(ROAD_ROUTE_LEN) else { return ours };
    let inp = Regs::of(&p);
    let mut out = inp;
    let theirs = unsafe { call_full(orig, &mut out, arg0, true) } as f32;
    check_preserved(ROAD_ROUTE_LEN, &inp, &out);
    if theirs.to_bits() != ours.to_bits() || out.eax != eax {
        mismatch(ROAD_ROUTE_LEN, n, format!("in {inp:x?} flag {flag}: original {:#x} eax {:#x}, Rust {:#x} eax {eax:#x}", theirs.to_bits(), out.eax, ours.to_bits()));
        r.eax = out.eax;
        ours = theirs;
    }
    ours
}
regs_thunk!(road_route_len_thunk, road_route_len_entry);

// --- 0xA0F3D0 nav_tri_edge_side_xz (ESI = tri (3 vertex ptrs), EAX = edge, EDI = point (x, z) -> EAX 0 / 1 / 2) ---

const TRI_EPS: usize = 0x00E5_C1A0; // 1e-4
const TRI_NEG_EPS: usize = 0x00E5_C430; // -1e-4

/// a = tri[edge], b = tri[(edge + 1) % 3] (signed idiv remainder); when a > b (unsigned pointers) they
/// swap and the swapped flag is set. d = b - a on z (`dz`) and a - b on x (`dx`), p = point - a
/// (`px = pt.x - a.x`, `pz = pt.z - a.z`), each stored as f32; `cross = f32(pz*dx + px*dz)`. Then
/// (`fcom` against +-1e-4, f64 constants): not swapped gives 2 for cross > eps, 1 for cross < -eps;
/// swapped gives 1 for cross > eps, 2 for cross < -eps; anything else (including NaN) 0.
unsafe fn tri_edge_side(tri: u32, edge: u32, pt: u32) -> u32 {
    unsafe {
        let t = tri as usize;
        let mut a = rd(t.wrapping_add((edge as usize).wrapping_mul(4))) as usize;
        let rem = (edge as i32).wrapping_add(1) % 3;
        let mut b = rd(t.wrapping_add((rem as u32 as usize).wrapping_mul(4))) as usize;
        let mut swapped = false;
        if a > b {
            std::mem::swap(&mut a, &mut b);
            swapped = true;
        }
        let dz = (rf(b + 8) as f64 - rf(a + 8) as f64) as f32;
        let dx = (rf(a) as f64 - rf(b) as f64) as f32;
        let px = (rf(pt as usize) as f64 - rf(a) as f64) as f32;
        let pz = (rf(pt as usize + 4) as f64 - rf(a + 8) as f64) as f32;
        let cross = ((pz as f64 * dx as f64) + (px as f64 * dz as f64)) as f32 as f64;
        let (eps, neg_eps) = (rd_f64(TRI_EPS), rd_f64(TRI_NEG_EPS));
        if cross > eps {
            if swapped { 1 } else { 2 }
        } else if cross < neg_eps {
            if swapped { 2 } else { 1 }
        } else {
            0
        }
    }
}

extern "C" fn tri_edge_side_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    r.eax = checked_eax(TRI_EDGE_SIDE, &p, unsafe { tri_edge_side(p.esi, p.eax, p.edi) });
}
regs_thunk!(tri_edge_side_thunk, tri_edge_side_entry);

// --- 0xA17F60 nav_route_record_valid (ECX = pointer -> AL: inside the route pool on a 0x34 boundary) --------

/// `off = ecx - 0x2E400D0`; negative (signed) or >= 0x6800 gives AL = 0. Else AL = `off % 0x34 == 0` via
/// the reciprocal multiply (`hi32(off * 0x4EC4EC4F) >> 4`, times 0x34, subtracted). Registers as the
/// original leaves them: EAX = the low half of the product with AL replaced (valid range) or the caller's
/// EAX with AL cleared; ECX = off (invalid) or the remainder; EDX = the quotient times 0x34 (valid range).
fn route_record_valid(ecx: u32, eax: u32, edx: u32) -> (u32, u32, u32) {
    let off = ecx.wrapping_sub(0x02E4_00D0);
    if (off as i32) < 0 || off >= 0x6800 {
        return (eax & !0xFF, off, edx);
    }
    let prod = off as u64 * 0x4EC4_EC4F;
    let q = ((prod >> 32) as u32) >> 4;
    let m = q.wrapping_mul(0x34);
    let rem = off.wrapping_sub(m);
    ((prod as u32 & !0xFF) | (rem == 0) as u32, rem, m)
}

extern "C" fn record_valid_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let (eax, ecx, edx) = route_record_valid(p.ecx, p.eax, p.edx);
    let eax = checked_eax(RECORD_VALID, &p, eax);
    r.eax = eax;
    r.ecx = ecx;
    r.edx = edx;
}
regs_thunk!(record_valid_thunk, record_valid_entry);

// --- 0xA13100 nav_path_request_init (ECX = request, EDX = &{u16 flags, u8 extra}, ESI = start vec3, EDI = goal vec3;
//     stack count, waypoints, f32 radius; `ret 0xC`; EAX = request) ----------------------------------------------

/// Stores: [+0] count, [+4] waypoint ptr, [+8] u16 flags and [+0xA] extra byte from EDX's struct; start
/// position (+0xC..) copied from ESI when flags bit 15 is set, else three 0.0 bit patterns; [+0x24] =
/// radius (`fld`/`fst` dword: a signalling NaN comes out quieted); goal (+0x18..) copied from EDI when
/// the radius is strictly greater than 0 (an x87 `fcomp` against 0.0 with `test ah, 0x41`, so <= 0 and NaN
/// take the zero branch), else three zeros. The leading clears of +8 / +9 / +0xA are overwritten, but done
/// in the original order.
/// Returns EDX as the original leaves it (its low byte = the extra byte, then the last vec3 word it loaded).
unsafe fn path_request_init(req: u32, flags: u32, start: u32, goal: u32, args: *const u32) -> u32 {
    unsafe {
        let c = req as usize;
        wb(c + 8, 0);
        wb(c + 9, 0);
        wb(c + 0xA, 0);
        wd(c, *args);
        wd(c + 4, *args.add(1));
        let f = flags as usize;
        let (lo, hi, ex) = (rb(f), rb(f + 1), rb(f + 2));
        wb(c + 8, lo);
        wb(c + 9, hi);
        wb(c + 0xA, ex);
        let mut edx = (flags & !0xFF) | ex as u32;
        if rb(c + 9) & 0x80 != 0 {
            copy_vec3(c + 0xC, start as usize);
            edx = rd(start as usize + 4);
        } else {
            for k in 0..3 {
                wd(c + 0xC + 4 * k, 0);
            }
        }
        let radius_bits = quiet32(*args.add(2));
        wd(c + 0x24, radius_bits);
        if f32::from_bits(radius_bits) > 0.0 {
            copy_vec3(c + 0x18, goal as usize);
            edx = rd(goal as usize + 8);
        } else {
            for k in 0..3 {
                wd(c + 0x18 + 4 * k, 0);
            }
        }
        edx
    }
}

/// Like [`regs_thunk_ret4`] for `ret 0xC`.
macro_rules! regs_thunk_ret12 {
    ($name:ident, $f:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            std::arch::naked_asm!(
                "sub esp, 128",
                "movups [esp], xmm0", "movups [esp + 16], xmm1", "movups [esp + 32], xmm2", "movups [esp + 48], xmm3",
                "movups [esp + 64], xmm4", "movups [esp + 80], xmm5", "movups [esp + 96], xmm6", "movups [esp + 112], xmm7",
                "pushad",
                "mov eax, esp",
                "lea ecx, [esp + 164]",
                "push ecx",
                "push eax",
                "call {f}",
                "add esp, 8",
                "popad",
                "movups xmm0, [esp]", "movups xmm1, [esp + 16]", "movups xmm2, [esp + 32]", "movups xmm3, [esp + 48]",
                "movups xmm4, [esp + 64]", "movups xmm5, [esp + 80]", "movups xmm6, [esp + 96]", "movups xmm7, [esp + 112]",
                "add esp, 128",
                "ret 12",
                f = sym $f,
            )
        }
    };
}

/// Like [`call_full4`] for a callee that pops 12 bytes of stack arguments (`ret 0xC`).
unsafe fn call_full4_ret12(f: usize, r: &mut Regs, args: [u32; 4]) -> [u32; 4] {
    let mut b = Block4 { f: f as u32, r: *r, esp: 0, args };
    unsafe {
        std::arch::asm!(
            "push ebp", "push ebx", "push esi", "push edi",
            "mov [eax + 32], esp",
            "push eax",
            "push dword ptr [eax]",
            "push dword ptr [eax + 48]", "push dword ptr [eax + 44]", "push dword ptr [eax + 40]", "push dword ptr [eax + 36]",
            "mov ecx, [eax + 8]", "mov edx, [eax + 12]", "mov ebx, [eax + 16]",
            "mov esi, [eax + 20]", "mov edi, [eax + 24]", "mov ebp, [eax + 28]",
            "mov eax, [eax + 4]",
            "call dword ptr [esp + 16]",
            "sub esp, 12",
            "push ebx",
            "mov ebx, [esp + 24]",
            "mov [ebx + 4], eax", "mov [ebx + 8], ecx", "mov [ebx + 12], edx",
            "mov [ebx + 20], esi", "mov [ebx + 24], edi", "mov [ebx + 28], ebp",
            "mov ecx, [esp + 4]", "mov [ebx + 36], ecx",
            "mov ecx, [esp + 8]", "mov [ebx + 40], ecx",
            "mov ecx, [esp + 12]", "mov [ebx + 44], ecx",
            "mov ecx, [esp + 16]", "mov [ebx + 48], ecx",
            "pop dword ptr [ebx + 16]",
            "mov esp, [ebx + 32]",
            "pop edi", "pop esi", "pop ebx", "pop ebp",
            inout("eax") &mut b as *mut Block4 => _,
            lateout("ecx") _,
            lateout("edx") _,
            clobber_abi("C"),
        );
    }
    *r = b.r;
    b.args
}

extern "C" fn path_request_init_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    let edx = std::cell::Cell::new(p.edx);
    r.eax = unsafe {
        shadow_run(
            PATH_REQ_INIT,
            &p,
            args as *mut u32,
            3,
            true,
            || Some(vec![(p.ecx as usize, 0x28)]),
            || {
                edx.set(path_request_init(p.ecx, p.edx, p.esi, p.edi, args));
                p.ecx
            },
        )
    };
    r.edx = edx.get();
}
regs_thunk_ret12!(path_request_init_thunk, path_request_init_entry);

// --- 0xB1E570 road_lanes_add_neighbours (EAX = &count, ESI = lane ptr array, stack cap (int), u8 flag; AL = count >= cap) ---


/// The lane record of index `cx` (u16): `[[net] + 4] + cx * 0x3C` (the original multiplies by 15 and uses a
/// `*4` addressing mode). Returns the 32-bit wrapped address.
unsafe fn lane_rec(cx: u16) -> usize {
    unsafe { (rd(rd(ROAD_NET) as usize + 4) as usize).wrapping_add((cx as usize * 15).wrapping_mul(4)) }
}

/// The dedupe-and-append step: `edi` entries are scanned (signed `edi <= 0` scans nothing); a hit leaves
/// the array alone; otherwise `arr[edi] = rec` and `[count] = edi + 1`.
unsafe fn lane_append(cnt: usize, arr: usize, edi: i32, rec: usize) {
    unsafe {
        let mut k = 0i32;
        while k < edi {
            if rd(arr.wrapping_add((k as u32 as usize).wrapping_mul(4))) as usize == rec {
                return;
            }
            k += 1;
        }
        wd(arr.wrapping_add((edi as u32 as usize).wrapping_mul(4)), rec as u32);
        wd(cnt, (edi as u32).wrapping_add(1));
    }
}

/// Pass 1, for ebx = 0 .. count (count re-read): leave when count >= cap; append the lane in u16 [lane + 0x36]
/// (0xFFFF = none, null address = none, already present = skip), then, when lane byte [+0x10] bit 0 is clear
/// and count < cap, the one in u16 [lane + 0x38]. Flag byte 0 stops there. Else pass 2 over the entries
/// that existed when pass 1 ended (n = count): those with [+0x10] bit 0 set append their [+0x38] lane while
/// count < cap; pass 3 over the entries from n to the growing count appends their [+0x36] lanes. AL leaves
/// as `count >= cap` (signed) and the rest of EAX is the pointer's.
unsafe fn lanes_add_neighbours(cnt: u32, arr: u32, cap: i32, flag: u8) -> u32 {
    unsafe {
        let (cnt_p, arr_p) = (cnt as usize, arr as usize);
        let item = |i: i32| rd(arr_p.wrapping_add((i as u32 as usize).wrapping_mul(4))) as usize;
        let count = || rd(cnt_p) as i32;
        let mut ebx = 0i32;
        if count() > 0 {
            loop {
                let edi = count();
                if edi >= cap {
                    break;
                }
                let e = item(ebx);
                let cx = rw(e + 0x36);
                if cx != 0xFFFF {
                    let rec = lane_rec(cx);
                    if rec != 0 {
                        lane_append(cnt_p, arr_p, edi, rec);
                    }
                }
                let e = item(ebx);
                if rb(e + 0x10) & 1 == 0 {
                    let cx = rw(e + 0x38);
                    if cx != 0xFFFF {
                        let rec = lane_rec(cx);
                        if rec != 0 {
                            let edi = count();
                            if edi < cap {
                                lane_append(cnt_p, arr_p, edi, rec);
                            }
                        }
                    }
                }
                ebx += 1;
                if ebx >= count() {
                    break;
                }
            }
        }
        if flag != 0 {
            let n = count();
            let mut ebp = 0i32;
            if n > 0 {
                loop {
                    let edi = count();
                    if edi >= cap {
                        break;
                    }
                    let e = item(ebp);
                    if rb(e + 0x10) & 1 != 0 {
                        let cx = rw(e + 0x38);
                        if cx != 0xFFFF {
                            let rec = lane_rec(cx);
                            if rec != 0 {
                                lane_append(cnt_p, arr_p, edi, rec);
                            }
                        }
                    }
                    ebp += 1;
                    if ebp >= n {
                        break;
                    }
                }
            }
            ebp = n;
            if n < count() {
                loop {
                    let edi = count();
                    if edi >= cap {
                        break;
                    }
                    let e = item(ebp);
                    let cx = rw(e + 0x36);
                    if cx != 0xFFFF {
                        let rec = lane_rec(cx);
                        if rec != 0 {
                            lane_append(cnt_p, arr_p, edi, rec);
                        }
                    }
                    ebp += 1;
                    if ebp >= count() {
                        break;
                    }
                }
            }
        }
        (cnt & !0xFF) | (count() >= cap) as u32
    }
}

extern "C" fn lanes_add_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    unsafe {
        let (cap, flag) = (*args as i32, *args.add(1) as u8);
        r.eax = shadow_run(
            LANES_ADD,
            &p,
            args as *mut u32,
            2,
            true,
            || {
                let count = rd(p.eax as usize) as i32;
                let room = (cap as i64 - count.max(0) as i64).clamp(0, 0x4000) as usize;
                // entries from max(count, 0) up to cap can be written (the count itself is the other region)
                if cap as i64 - count.max(0) as i64 > 0x4000 {
                    return None;
                }
                Some(vec![(p.eax as usize, 4), (p.esi as usize + 4 * count.max(0) as usize, 4 * room)])
            },
            || lanes_add_neighbours(p.eax, p.esi, cap, flag),
        );
        // `mov ecx, cap` / `xor edx, edx; cmp [count], ecx; setge dl`
        r.ecx = cap as u32;
        r.edx = (rd(p.eax as usize) as i32 >= cap) as u32;
    }
}
regs_thunk!(lanes_add_thunk, lanes_add_entry);

// --- 0xA8D970 road_network_bind_chunk_entries (stack table, table count, owner; plain `ret`) ----------------

/// Table = `arg0` (20-byte records: key [+4], handle [+8], two values [+0xC], [+0x10]), `n = arg1` (signed);
/// owner = `arg2` with entry count [+0x144] (signed) and entries pointer [+0x148] (40-byte entries, key [+0]).
/// Nothing happens when the entries pointer is 0, n <= 0 or the count <= 0. Else for each entry j the scan
/// resumes at the last matched table index (`edx`, starting 0; skipped when edx >= n): the first record at
/// or after it whose key equals the entry's key; on a hit, a record with handle -1 gets
/// word [rec] = u16 [owner + 8] and handle = j; then entry[+4] = rec[+0xC], entry[+8] = rec[+0x10] and the
/// resume index becomes the hit. EAX leaves as the entries pointer (nothing done) or the final count.
///
/// Returns (EAX, ECX, EDX) as the original leaves them: ECX the entry count at first, then the end of the table
/// after a failed scan or the second value of the last hit; EDX the resume index.
unsafe fn bind_chunk_entries(table: u32, n: i32, owner: u32) -> (u32, u32, u32) {
    unsafe {
        let o = owner as usize;
        let entries = rd(o + 0x148);
        let m = rd(o + 0x144) as i32;
        if entries == 0 || n <= 0 || m <= 0 {
            return (entries, m as u32, 0);
        }
        let mut ecx = m as u32;
        let tb = table as usize;
        let rec_at = |i: i32| tb.wrapping_add((i as u32 as usize).wrapping_mul(20));
        let mut edx = 0i32;
        let mut edi = entries as usize;
        let mut j = 0i32;
        loop {
            let mut eax = edx;
            if edx < n {
                let key = rd(edi);
                let mut found = false;
                loop {
                    if rd(rec_at(eax) + 4) == key {
                        found = true;
                        break;
                    }
                    eax += 1;
                    if eax >= n {
                        break;
                    }
                }
                if !found {
                    ecx = rec_at(n).wrapping_add(4) as u32;
                }
                if found && eax < n {
                    let rec = rec_at(eax);
                    if rd(rec + 4) == key {
                        if rd(rec + 8) == 0xFFFF_FFFF {
                            let w = rw(o + 8);
                            wb(rec, w as u8);
                            wb(rec + 1, (w >> 8) as u8);
                            wd(rec + 8, j as u32);
                        }
                        wd(edi + 4, rd(rec + 0xC));
                        wd(edi + 8, rd(rec + 0x10));
                        ecx = rd(rec + 0x10);
                        edx = eax;
                    }
                }
            }
            j += 1;
            edi = edi.wrapping_add(0x28);
            if j >= m {
                return (j as u32, ecx, edx as u32);
            }
        }
    }
}

extern "C" fn bind_chunk_entries_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    unsafe {
        let (table, n, owner) = (*args, *args.add(1) as i32, *args.add(2));
        let ce = std::cell::Cell::new((p.ecx, p.edx));
        r.eax = shadow_run(
            BIND_CHUNK,
            &p,
            args as *mut u32,
            3,
            true,
            || {
                let (entries, m) = (rd(owner as usize + 0x148) as usize, rd(owner as usize + 0x144) as i32);
                if entries == 0 || n <= 0 || m <= 0 {
                    return Some(vec![]);
                }
                if m > 0x2000 || n > 0x2000 {
                    return None;
                }
                Some(vec![(entries, 0x28 * m as usize), (table as usize, 20 * n as usize)])
            },
            || {
                let (eax, ecx, edx) = bind_chunk_entries(table, n, owner);
                ce.set((ecx, edx));
                eax
            },
        );
        (r.ecx, r.edx) = ce.get();
    }
}
regs_thunk!(bind_chunk_entries_thunk, bind_chunk_entries_entry);

// --- 0xA0E1D0 nav_detour_release_hull_by_handle (ECX = handle or -1) -------------------------------------------

/// `-1` does nothing. Else slot = handle & 0xFFF in the 40-byte table at 0x2DEE0B8 (handle at [+8]); a
/// matching handle runs nav_detour_release_hull (EDI = the slot, called by address); EAX leaves as the
/// call's result, `handle & 0xFFF` (no match) or unchanged (-1). No shadow: the call changes the rings.
extern "C" fn hull_by_handle_entry(r: &mut Pushad, _: *const u32) {
    PORTS[HULL_BY_HANDLE].calls.fetch_add(1, Ordering::Relaxed);
    let h = r.ecx;
    if h == 0xFFFF_FFFF {
        return;
    }
    unsafe {
        let idx = (h & 0xFFF) as usize;
        let slot = 0x02DE_E0B8 + idx * 40;
        r.eax = h & 0xFFF;
        if rd(slot + 8) == h {
            r.eax = call_regs(NAV_HULL_RELEASE, h & 0xFFF, r.ecx, r.edx, r.esi, slot as u32, &[]);
        }
    }
}
regs_thunk!(hull_by_handle_thunk, hull_by_handle_entry);

// --- 0xA02CA0 nav_link_closest_point (ECX = link, EAX = point P, ESI = point Q -> AL) ----------------------------

const LINK_ZERO: usize = 0x00E5_BFA0; // 0.0

/// `checked_eax` that only compares the bits in `mask` (the rest of EAX is x87 status junk from `fnstsw ax`).
/// While shadowing, the original's whole EAX is what the caller gets.
fn checked_eax_masked(id: usize, p: &Pushad, ours: u32, mask: u32) -> u32 {
    let Some((n, orig)) = shadowing(id) else { return ours };
    let r = run_original(id, orig, p);
    if (r.eax ^ ours) & mask != 0 {
        mismatch(id, n, format!("in {:x?}: original {:#x}, Rust {ours:#x} (mask {mask:#x})", Regs::of(p), r.eax));
    }
    r.eax
}

/// Link record: endpoints A = [+0 .. +8], B = [+0xC .. +0x14] (f32 vec3), flags byte [+0x18]. Bit 1 clear
/// gives AL = 0 (the rest of EAX untouched). Else `d = B - A` (each f32), P' = f32(P - A), Q' = f32(Q - A).
/// Bit 0 set: `dot1 = f32(P'.x*d.z + P'.y*d.y + P'.z*(-d.x))` must not be negative (NaN passes) and
/// `dot2 = f32(Q'.z*(-d.x) + (Q'.x*d.z + Q'.y*d.y))` must be negative or NaN for AL = 1. Bit 0 clear:
/// `dotQ` (the same expression over Q') times `dotP` (over P') must be < 0.0 for EAX = 1 (NaN gives 0).
/// Only AL is meaningful (the original leaves the x87 status word in AH on most paths).
/// AH after `fnstsw ax` following an x87 compare of `a` (ST0) with `b`, with `depth` values on the x87 stack
/// before any pop of that compare: C3 / C2 / C0 from the order (unordered sets all three), TOP = 8 - depth.
/// x87 `fadd`: with two NaN operands the one with the larger significand wins (SSE keeps the first).
fn x87_add(a: f64, b: f64) -> f64 {
    if a.is_nan() && b.is_nan() {
        const M: u64 = 0x000F_FFFF_FFFF_FFFF;
        return if (b.to_bits() & M) > (a.to_bits() & M) { b } else { a };
    }
    a + b
}

fn fsw_ah(depth: u32, a: f64, b: f64) -> u32 {
    let cc = if a.is_nan() || b.is_nan() {
        0x45
    } else if a > b {
        0
    } else if a < b {
        1
    } else {
        0x40
    };
    cc | ((8 - depth) & 7) << 3
}

unsafe fn link_closest_point(link: u32, p: u32, q: u32, eax_in: u32) -> u32 {
    unsafe {
        let l = link as usize;
        let flags = rb(l + 0x18);
        let low = eax_in & !0xFF;
        if flags & 2 == 0 {
            return low;
        }
        let (ax, ay, az) = (rf(l) as f64, rf(l + 4) as f64, rf(l + 8) as f64);
        let dx = (rf(l + 0xC) as f64 - ax) as f32;
        let dy = (rf(l + 0x10) as f64 - ay) as f32;
        let dz = (rf(l + 0x14) as f64 - az) as f32;
        let ndx = -dx;
        let (dyd, dzd, ndxd) = (dy as f64, dz as f64, ndx as f64);
        let sub = |v: u32, k: usize, a: f64| (rf(v as usize + 4 * k) as f64 - a) as f32 as f64;
        if flags & 1 != 0 {
            let (px, py, pz) = (sub(p, 0, ax), sub(p, 1, ay), sub(p, 2, az));
            let dot1 = ((px * dzd + py * dyd) + pz * ndxd) as f32;
            if dot1 < 0.0 {
                // `fnstsw ax` with five values on the x87 stack (TOP = 3) and `0.0 > dot1`
                return (eax_in & 0xFFFF_0000) | fsw_ah(5, 0.0, dot1 as f64) << 8;
            }
            let (qx, qy, qz) = (sub(q, 0, ax), sub(q, 1, ay), sub(q, 2, az));
            let dot2 = ((dyd * qy + dzd * qx) + ndxd * qz) as f32;
            // the last `fnstsw ax` follows an fcomp with the x87 stack empty again
            let ah = fsw_ah(0, 0.0, dot2 as f64);
            (eax_in & 0xFFFF_0000) | ah << 8 | (dot2 < 0.0 || dot2.is_nan()) as u32
        } else {
            let (px, py, pz) = (sub(p, 0, ax), sub(p, 1, ay), sub(p, 2, az));
            let (qx, qy, qz) = (sub(q, 0, ax), sub(q, 1, ay), sub(q, 2, az));
            let dot_q = ((qx * dzd + qy * dyd) + qz * ndxd) as f32;
            let dot_p = ((dyd * py + dzd * px) + ndxd * pz) as f32;
            let prod = dot_q as f64 * dot_p as f64;
            (prod < rd_f64(LINK_ZERO)) as u32
        }
    }
}

extern "C" fn link_closest_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    r.eax = checked_eax_masked(LINK_CLOSEST, &p, unsafe { link_closest_point(p.ecx, p.eax, p.esi, p.eax) }, 0xFF);
    // `mov dl, [ecx + 0x18]`
    r.edx = (p.edx & !0xFF) | unsafe { rb(p.ecx as usize + 0x18) } as u32;
}
regs_thunk!(link_closest_thunk, link_closest_entry);

// --- 0xA03C30 nav_segment_intersect_xz (ESI = A, ECX = B, EDX = C, EDI = D (vec3, x and z used), stack out (x, z);
//     AL = 1 and out written when segment A-B crosses C-D) -------------------------------------------------------

/// With `s0 = A.x - B.x`, `s1 = D.x - C.x`, `s2 = D.z - C.z` (53-bit, no f32 rounding), `det = f32(s2*s0 -
/// (A.z - B.z)*s1)`; det == 0 (ordered) gives AL = 0. `r = f32(f32(s1*(B.z - C.z) - s2*(B.x - C.x)) / det)`,
/// `q = f32(f32((B.z - C.z)*s0 - (B.x - C.x)*(A.z - B.z)) / det)`; r or q below 0 or above 1 gives AL = 0
/// (NaN passes both tests). Else out.x = f32(B.x + f32(f32(s0)*r)), out.z = f32(f32(r*f32(A.z - B.z)) + B.z),
/// EAX = (bits of out.x & ~0xFF) | 1. On failure only AL = 0 is defined (AH holds the x87 status word).
unsafe fn segment_intersect_xz(a: u32, b: u32, c: u32, d: u32, out: u32, eax_in: u32) -> u32 {
    unsafe {
        let (a, b, c, d) = (a as usize, b as usize, c as usize, d as usize);
        // failures leave AL = 0 and the x87 status word's high byte (TOP and the compare bits) in AH
        let fail = |ah: u32| (eax_in & 0xFFFF_0000) | ah << 8;
        let f = |p: usize, k: usize| rf(p + 4 * k) as f64;
        let (ax, az, bx, bz, cx, cz, dx, dz) = (f(a, 0), f(a, 1), f(b, 0), f(b, 1), f(c, 0), f(c, 1), f(d, 0), f(d, 1));
        let s0 = ax - bx;
        let s1 = dx - cx;
        let s2 = dz - cz;
        let m1 = s2 * s0;
        let s3 = az - bz;
        let m2 = s3 * s1;
        let det = (m1 - m2) as f32;
        if det == 0.0 {
            return fail(fsw_ah(5, det as f64, 0.0));
        }
        let detd = det as f64;
        let t0 = bx - cx;
        let t1 = bz - cz;
        let n1 = (s1 * t1 - s2 * t0) as f32;
        let r = (n1 as f64 / detd) as f32;
        if r < 0.0 {
            return fail(fsw_ah(5, r as f64, 0.0));
        }
        if 1.0 < r {
            return fail(fsw_ah(5, 1.0, r as f64));
        }
        let v = az - bz;
        let m1b = (t1 * s0 - t0 * v) as f32;
        let q = (m1b as f64 / detd) as f32;
        if q < 0.0 {
            return fail(fsw_ah(4, q as f64, 0.0));
        }
        if 1.0 < q {
            return fail(fsw_ah(2, 1.0, q as f64));
        }
        let s0f = s0 as f32;
        let vf = v as f32;
        let w1 = (s0f as f64 * r as f64) as f32;
        let w2 = (r as f64 * vf as f64) as f32;
        let ox = x87_add(bx, w1 as f64) as f32;
        let oz = x87_add(w2 as f64, bz) as f32;
        wf(out as usize, ox);
        wf(out as usize + 4, oz);
        (ox.to_bits() & !0xFF) | 1
    }
}

extern "C" fn segment_intersect_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    unsafe {
        let out = *args;
        r.eax = shadow_run_m(
            SEGMENT_INTERSECT,
            &p,
            args as *mut u32,
            1,
            0xFF,
            || Some(vec![(out as usize, 8)]),
            || segment_intersect_xz(p.esi, p.ecx, p.edx, p.edi, out, p.eax),
        );
        // success leaves the stored z in ECX (`mov ecx, [esp + 8]`); failure keeps ECX
        if r.eax & 0xFF == 1 {
            r.ecx = rd(out as usize + 4);
        }
    }
}
regs_thunk!(segment_intersect_thunk, segment_intersect_entry);

// --- road query callbacks and the probe (globals of the current query: 0x2FA8CC0..0x2FA8D2C) --------------------

const RQ_MASK_BITS: usize = 0x02FA_8CC0; // u32: records with any of these ctl bits are skipped
const RQ_WANT_BITS: usize = 0x02FA_8CC4; // u32: wanted ctl bits (all of them in mode 1, any of them in mode 0)
const RQ_MAX: usize = 0x02FA_8CC8; // i32: capacity of the result buffer
const RQ_MODE: usize = 0x02FA_8CCC; // u8: 1 = all wanted bits, 0 = any
const RQ_KIND: usize = 0x02FA_8CD0; // u32: required (ctl >> 26) & 3, or -1 for any
const RQ_EXTRA: usize = 0x02FA_8CD4; // u32 (an object for the 0xA8D010 test), 0 = none
const RQ_BUF: usize = 0x02FA_8D24; // u32*: result buffer
const RQ_COUNT: usize = 0x02FA_8D28; // i32: results stored
const RQ_TREE_ADD: usize = 0x0063_2C60;
const RQ_EXTRA_TEST: usize = 0x00A8_D010;
const RQ_FILTER: usize = 0x00A8_9A50;
const RQ_TREE_QUERY: usize = 0x00BF_73B0;
const RQ_TREE_CB: usize = 0x00A8_9A20;
const RQ_FIRST_HIT_CB: usize = 0x00A8_9AB0;

// --- 0xA89A20 road_query_tree_cb (stack: a, b, c vec3 pointers; AL = 1) ----------------------------------

/// `s = [a]`; 0x632C60(EAX = [s], ECX = s + 0x1C, EDX = ESI = s, stack b) then 0x632C60(EAX = [s], ECX = s + 0x22,
/// stack c) (EDX is the first call's leftover = b); AL = 1 on top of the second call's EAX.
///
/// Both calls see the registers the original has and the stack above their argument (the saved ESI, then the
/// first argument); returns (EAX, ECX, EDX) as the second call leaves them.
unsafe fn query_tree_cb(p: &Pushad, a: u32, b: u32, c: u32) -> (u32, u32, u32) {
    unsafe {
        let s = rd(a as usize);
        let mut g = Regs { eax: rd(s as usize), ecx: s + 0x1C, edx: b, ebx: p.ebx, esi: s, edi: p.edi, ebp: p.ebp };
        call_full4(RQ_TREE_ADD, &mut g, [b, p.esi, 0, 0]);
        let mut g2 = Regs { eax: rd(s as usize), ecx: s + 0x22, edx: g.edx, ebx: p.ebx, esi: s, edi: p.edi, ebp: p.ebp };
        call_full4(RQ_TREE_ADD, &mut g2, [c, b, 0, 0]);
        ((g2.eax & !0xFF) | 1, g2.ecx, g2.edx)
    }
}

extern "C" fn query_tree_cb_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    let ce = std::cell::Cell::new((p.ecx, p.edx));
    unsafe {
        let (a, b, c) = (*args, *args.add(1), *args.add(2));
        r.eax = shadow_run(
            QUERY_TREE_CB,
            &p,
            args as *mut u32,
            3,
            true,
            || Some(vec![(b as usize, 12), (c as usize, 12)]),
            || {
                let (eax, ecx, edx) = query_tree_cb(&p, a, b, c);
                ce.set((ecx, edx));
                eax
            },
        );
    }
    (r.ecx, r.edx) = ce.get();
}
regs_thunk!(query_tree_cb_thunk, query_tree_cb_entry);

// --- 0xA89A50 road_query_filter (EDX = lane record; AL = 1 filtered out, 0 accepted) ------------------------------

/// `ctl = [rec + 0x10]`. Mode byte 1: ctl must contain all the wanted bits ([0x2FA8CC4]); mode 0: any of them.
/// Failing that gives AL = 1. Then ctl & [0x2FA8CC0] != 0 gives 1; the kind [0x2FA8CD0] (unless -1) must equal
/// `(ctl >> 26) & 3` (EAX holds that value from then on) else 1; with [0x2FA8CD4] non-null 0xA8D010
/// (ECX = it, stack = record) must return 0 for 1, else the result is 0. `mov al, 1` / `xor al, al`
/// keep the rest of EAX as it stands (ctl, the shifted kind, or 0xA8D010's EAX).
///
/// Returns (EAX, ECX, EDX): ECX is the wanted bits (mode 1), then the kind, then the extra-test pointer, as far
/// as the walk got; EDX stays the record unless the extra test ran (its leftover).
unsafe fn query_filter(p: &Pushad) -> (u32, u32, u32) {
    unsafe {
        let rec = p.edx;
        let mut eax = rd(rec as usize + 0x10);
        let want = rd(RQ_WANT_BITS);
        let mode = rb(RQ_MODE) != 0;
        let mut ecx = p.ecx;
        if mode {
            ecx = want;
        }
        let hit = if mode { eax & want == want } else { want & eax != 0 };
        if !hit {
            return ((eax & !0xFF) | 1, ecx, p.edx);
        }
        if rd(RQ_MASK_BITS) & eax != 0 {
            return ((eax & !0xFF) | 1, ecx, p.edx);
        }
        let kind = rd(RQ_KIND);
        ecx = kind;
        if kind != 0xFFFF_FFFF {
            eax = (eax >> 26) & 3;
            if eax != kind {
                return ((eax & !0xFF) | 1, ecx, p.edx);
            }
        }
        let extra = rd(RQ_EXTRA);
        ecx = extra;
        if extra == 0 {
            return (eax & !0xFF, ecx, p.edx);
        }
        let mut g = Regs { eax, ecx: extra, edx: rec, ebx: p.ebx, esi: p.esi, edi: p.edi, ebp: p.ebp };
        call_full4(RQ_EXTRA_TEST, &mut g, [rec, 0, 0, 0]);
        let e = g.eax;
        (if e & 0xFF == 0 { (e & !0xFF) | 1 } else { e & !0xFF }, g.ecx, g.edx)
    }
}

extern "C" fn query_filter_entry(r: &mut Pushad, _: *const u32) {
    let p = *r;
    let (eax, ecx, edx) = unsafe { query_filter(&p) };
    r.eax = checked_eax(QUERY_FILTER, &p, eax);
    r.ecx = ecx;
    r.edx = edx;
}
regs_thunk!(query_filter_thunk, query_filter_entry);

// --- 0xA89AB0 road_query_cb_first_hit (stack: node**; AL = continue) -------------------------------------------

/// `rec = [a]`; the filter (0xA89A50, EDX = rec) saying 1 gives AL = 1 (EAX = the filter's with AL = 1).
/// Else `buf[count] = rec`, count += 1, AL = (count < max, signed) with the rest of EAX = the new count.
///
/// Returns (EAX, ECX, EDX) as the original leaves them: the filter's leftovers, or ECX = the continue flag and
/// EDX = the buffer.
unsafe fn query_first_hit(p: &Pushad, a: u32) -> (u32, u32, u32) {
    unsafe {
        let rec = rd(a as usize);
        let mut g = Regs { eax: a, ecx: p.ecx, edx: rec, ebx: p.ebx, esi: rec, edi: p.edi, ebp: p.ebp };
        call_full4(RQ_FILTER, &mut g, [0; 4]);
        if g.eax & 0xFF != 0 {
            return ((g.eax & !0xFF) | 1, g.ecx, g.edx);
        }
        let count = rd(RQ_COUNT);
        let buf = rd(RQ_BUF);
        wd(buf as usize + (count as usize).wrapping_mul(4), rec);
        let n = rd(RQ_COUNT).wrapping_add(1);
        let lt = (n as i32) < (rd(RQ_MAX) as i32);
        wd(RQ_COUNT, n);
        ((n & !0xFF) | lt as u32, lt as u32, buf)
    }
}

extern "C" fn query_first_hit_entry(r: &mut Pushad, args: *const u32) {
    let p = *r;
    let ce = std::cell::Cell::new((p.ecx, p.edx));
    unsafe {
        let a = *args;
        r.eax = shadow_run(
            QUERY_FIRST_HIT,
            &p,
            args as *mut u32,
            1,
            true,
            || {
                let (count, buf) = (rd(RQ_COUNT), rd(RQ_BUF));
                if buf == 0 {
                    return None;
                }
                Some(vec![(RQ_COUNT, 4), (buf as usize + (count as usize).wrapping_mul(4), 4)])
            },
            || {
                let (eax, ecx, edx) = query_first_hit(&p, a);
                ce.set((ecx, edx));
                eax
            },
        );
    }
    (r.ecx, r.edx) = ce.get();
}
regs_thunk!(query_first_hit_entry_thunk, query_first_hit_entry);

// --- 0xA8A5D0 road_network_probe (EDX = result buffer, ESI = &count out; stack: a, b, wanted bits) ----------------

/// No network ([0x2225B64] == 0) or no tree ([net + 0x84] == 0): `[ESI] = 0`, EAX = net. Else the query globals
/// are set (buffer = EDX, count = 0, wanted bits = arg2, extra = 0, max = 0x20, mask = 0x100, mode = 1,
/// kind = -1) and the tree query 0xBF73B0 runs with (EAX = tree, ECX = a, EDX = [tree + 8]; stack [tree + 8], a,
/// b, [tree], tree_cb 0xA89A20, first_hit_cb 0xA89AB0; it pops 0x18); `[ESI] = count`, EAX = count.
/// No shadow: the callbacks write the buffer and whatever the tree query touches.
///
/// Returns (EAX, ECX, EDX): ECX = 0 on the early exit, else the tree query's leftovers.
unsafe fn road_network_probe(p: &Pushad, args: *const u32) -> (u32, u32, u32) {
    unsafe {
        let (buf, out) = (p.edx, p.esi);
        let net = rd(ROAD_NET);
        if net == 0 || rd(net as usize + 0x84) == 0 {
            wd(out as usize, 0);
            return (net, 0, p.edx);
        }
        wd(RQ_BUF, buf);
        wd(RQ_COUNT, 0);
        wd(RQ_WANT_BITS, *args.add(2));
        wd(RQ_EXTRA, 0);
        wd(RQ_MAX, 0x20);
        wd(RQ_MASK_BITS, 0x100);
        wb(RQ_MODE, 1);
        wd(RQ_KIND, 0xFFFF_FFFF);
        let tree = rd(net as usize + 0x84);
        let root = rd(tree as usize);
        let t8 = rd(tree as usize + 8);
        let g = Regs { eax: tree, ecx: *args, edx: t8, ebx: p.ebx, esi: out, edi: p.edi, ebp: p.ebp };
        let (g, _, _) = call_orig_n::<0x18>(
            RQ_TREE_QUERY,
            &g,
            &[t8, *args, *args.add(1), root, RQ_TREE_CB as u32, RQ_FIRST_HIT_CB as u32, 0, 0],
            false,
        );
        let c = rd(RQ_COUNT);
        wd(out as usize, c);
        (c, g.ecx, g.edx)
    }
}

extern "C" fn road_network_probe_entry(r: &mut Pushad, args: *const u32) {
    PORTS[ROAD_PROBE].calls.fetch_add(1, Ordering::Relaxed);
    let p = *r;
    (r.eax, r.ecx, r.edx) = unsafe { road_network_probe(&p, args) };
}
regs_thunk!(road_probe_thunk, road_network_probe_entry);

// --- 0xB26130 vehicle_free_path_lists (stack: vehicle) ---------------------------------------------------------

/// Walks the ring whose head slot is `vehicle + 0x458`: for each node (`next = [node]`, 0 when it equals the
/// head slot's current value, read before the recycle) road_path_node_recycle (0xB1CCD0: EAX = node, ECX = the
/// raw next, EDX = EDI = the slot, ESI = next). Then tail-jumps to nav_route_list_free (0xA18500) with
/// EAX = `vehicle + 0x45C`, ESI / EDI as the caller had them. No shadow: the recycles rewrite rings.
extern "C" fn vehicle_free_path_lists_entry(r: &mut Pushad, args: *const u32) {
    PORTS[FREE_PATH_LISTS].calls.fetch_add(1, Ordering::Relaxed);
    let p = *r;
    unsafe {
        let veh = *args;
        let slot = veh + 0x458;
        let mut eax = rd(slot as usize);
        let (mut ecx, mut edx) = (p.ecx, p.edx);
        while eax != 0 {
            ecx = rd(eax as usize);
            let esi = if ecx != rd(slot as usize) { ecx } else { 0 };
            edx = slot;
            call_regs(ROAD_PATH_RECYCLE_ADDR, eax, ecx, edx, esi, slot, &[]);
            eax = esi;
        }
        r.eax = call_regs(NAV_ROUTE_LIST_FREE, veh + 0x45C, ecx, edx, p.esi, p.edi, &[]);
    }
}
regs_thunk!(free_path_lists_thunk, vehicle_free_path_lists_entry);

// --- 0xA18570 nav_route_refill_from_list (EAX = route, EDI = &list head slot) -----------------------------------

/// Empty list (`[EDI] == 0`): nothing. Else nav_route_clear (0xA1F730, ESI = route), then up to 3 times: the
/// head node of the circular list (links +0x1C next, +0x20 prev; a single node empties the slot) is unlinked
/// and made a one-node ring, and handed to nav_route_push (0xA1F770: ESI = route, stack node, 0, 1).
/// EAX leaves 0 when the list ran dry, else the last push's.
extern "C" fn route_refill_entry(r: &mut Pushad, _: *const u32) {
    PORTS[ROUTE_REFILL].calls.fetch_add(1, Ordering::Relaxed);
    let p = *r;
    unsafe {
        let (route, slot) = (p.eax, p.edi);
        if rd(slot as usize) == 0 {
            return;
        }
        // every callee gets the registers the original had at that point (EBP = 0, EBX the loop counter) and
        // leaves ECX / EDX behind for the next step
        let mut g = Regs { eax: route, ecx: p.ecx, edx: p.edx, ebx: p.ebx, esi: route, edi: slot, ebp: 0 };
        call_full4(NAV_ROUTE_CLEAR_ADDR, &mut g, [0; 4]);
        let (mut ecx, mut edx) = (g.ecx, g.edx);
        let mut eax;
        let mut n = 0;
        loop {
            eax = rd(slot as usize);
            if eax == 0 {
                break;
            }
            let e = eax as usize;
            ecx = rd(e + 0x1C);
            if ecx == eax {
                wd(e + 0x1C, 0);
                wd(e + 0x20, 0);
                wd(slot as usize, 0);
            } else {
                wd(slot as usize, ecx);
                ecx = rd(e + 0x20);
                if ecx != 0 {
                    edx = rd(e + 0x1C);
                    wd(ecx as usize + 0x1C, edx);
                }
                ecx = rd(e + 0x1C);
                if ecx != 0 {
                    edx = rd(e + 0x20);
                    wd(ecx as usize + 0x20, edx);
                }
                wd(e + 0x1C, 0);
                wd(e + 0x20, 0);
            }
            wd(e + 0x1C, eax);
            wd(e + 0x20, eax);
            let mut g = Regs { eax, ecx, edx, ebx: n, esi: route, edi: slot, ebp: 0 };
            call_full4(NAV_ROUTE_PUSH_ADDR, &mut g, [eax, 0, 1, 0]);
            (eax, ecx, edx) = (g.eax, g.ecx, g.edx);
            n += 1;
            if n >= 3 {
                break;
            }
        }
        r.eax = eax;
        r.ecx = ecx;
        r.edx = edx;
    }
}
regs_thunk!(route_refill_thunk, route_refill_entry);

// --- 0xA13660 nav_path_mark_ends (ESI = &path head, EDI = request) -------------------------------------------------

/// 0xA121B0(EAX = ESI, stack EDI) runs first. With a head node: byte `[[head + 4] + 0x37]` |= 1, then the same
/// node again |= 2; when `request[+9] & 0x10` and the head is still non-null 0xA11520(EAX = request + 8, stack
/// ESI, 0, 0) runs. EAX leaves as the original's last value (0 / the marked node / the callee's).
extern "C" fn path_mark_ends_entry(r: &mut Pushad, _: *const u32) {
    PORTS[PATH_MARK_ENDS].calls.fetch_add(1, Ordering::Relaxed);
    let p = *r;
    unsafe {
        let (head_slot, req) = (p.esi, p.edi);
        // ECX is saved on entry and popped on exit; EDX / EAX are what the callees leave
        let mut g = Regs { eax: head_slot, ecx: p.ecx, edx: p.edx, ebx: p.ebx, esi: head_slot, edi: req, ebp: p.ebp };
        call_full4(NAV_PATH_SETUP_ADDR, &mut g, [req, p.ecx, 0, 0]);
        r.ecx = p.ecx;
        r.edx = g.edx;
        if rd(head_slot as usize) == 0 {
            r.eax = 0;
            return;
        }
        let n = rd(rd(head_slot as usize) as usize + 4) as usize;
        wb(n + 0x37, rb(n + 0x37) | 1);
        let h = rd(head_slot as usize);
        let n2 = if h != 0 { rd(h as usize + 4) as usize } else { 0 };
        wb(n2 + 0x37, rb(n2 + 0x37) | 2);
        let mut eax = n2 as u32;
        if rb(req as usize + 9) & 0x10 != 0 && rd(head_slot as usize) != 0 {
            let mut g2 = Regs { eax: req + 8, ecx: g.ecx, edx: g.edx, ebx: p.ebx, esi: head_slot, edi: req, ebp: p.ebp };
            call_full4(NAV_PATH_FINISH_ADDR, &mut g2, [head_slot, 0, 0, 0]);
            eax = g2.eax;
            r.edx = g2.edx;
        }
        r.eax = eax;
    }
}
regs_thunk!(path_mark_ends_thunk, path_mark_ends_entry);

// --- 0xB2EE60 vehicle_ai_goal_install (EAX = 13-dword block or 0; stack: object, value, u16) -------------------------

/// If `u16 [obj + 0x5C]` is non-zero 0x683FB0 runs (EDX = that value, ESI = EAX). Then `[obj + 0x24] = value`,
/// a non-null block is copied (13 dwords) to `obj + 0x28`, `u16 [obj + 0x5C] = arg2`, and 0xB2C220 runs
/// (stack obj, 0; it pops 8) with ESI / EDI as left by the copy. AL = 1 on top of its EAX.
extern "C" fn goal_install_entry(r: &mut Pushad, args: *const u32) {
    PORTS[GOAL_INSTALL].calls.fetch_add(1, Ordering::Relaxed);
    let p = *r;
    unsafe {
        let (obj, val, half) = (*args, *args.add(1), *args.add(2));
        let src = p.eax;
        let o = obj as usize;
        let old = rb(o + 0x5C) as u32 | (rb(o + 0x5D) as u32) << 8;
        if old != 0 {
            call_regs(NAV_GOAL_HOOK_ADDR, src, p.ecx, old, src, p.edi, &[]);
        }
        wd(o + 0x24, val);
        let (mut esi, mut edi, mut ecx) = (src, p.edi, p.ecx);
        if src != 0 {
            edi = obj + 0x28;
            ecx = 0xD;
            while ecx != 0 {
                wd(edi as usize, rd(esi as usize));
                esi += 4;
                edi += 4;
                ecx -= 1;
            }
        }
        ecx = (ecx & 0xFFFF_0000) | (half & 0xFFFF);
        wb(o + 0x5C, half as u8);
        wb(o + 0x5D, (half >> 8) as u8);
        let e = call_regs(NAV_GOAL_COMMIT_ADDR, val, ecx, old, esi, edi, &[obj, 0]);
        r.eax = (e & !0xFF) | 1;
    }
}
regs_thunk!(goal_install_thunk, goal_install_entry);

// --- install ---------------------------------------------------------------------------------------

/// `(port, offset of an E8 / E9 rel32 in its body, port whose relocated original that branch must reach, the
/// branch's original absolute target)`:
/// the shadow copy of a caller then runs the callee's ORIGINAL code instead of our port. The callee's
/// port must come earlier in the install list.
const CHAINS: [(usize, usize, usize, usize); 6] = [
    (CELL_LOCATE, 0x31, CHUNK_CELL_INDEX, 0xA0_52D0),
    (PATH_FREE_ALL, 0x15, PATH_RECYCLE, 0xA1_5B20),
    (LIST_FREE, 0x51, RECORD_FREE, 0xA1_8460),
    (CLAIM_ADD, 0x19, CLAIM_ALLOC, 0xA8_8D10),
    (CLAIM_REMOVE, 0x6A, CLAIM_FREE, 0xA8_8DB0),
    (ROUTE_PUSH, 0x58, LIST_FREE, 0xA1_8500),
];

pub fn install() {
    let list: Vec<(usize, &[u8], &[usize], extern "C" fn())> = vec![
        (NODE_REF_TO_CELL, &NODE_REF_TO_CELL_BODY, &[], node_ref_to_cell_thunk),
        (CELL_CHUNK_RECORD, &CELL_CHUNK_RECORD_BODY, &[], cell_chunk_record_thunk),
        (LINK_FLAGS_TO_MASK, &LINK_FLAGS_TO_MASK_BODY, &[], link_flags_to_mask_thunk),
        (ROUTE_CURRENT_ENTRY, &ROUTE_CURRENT_ENTRY_BODY, &[], route_current_entry_thunk),
        (ORDER_IN_0_1_3, &ORDER_IN_0_1_3_BODY, &[], order_in_0_1_3_thunk),
        (SCRATCH_RECORD, &SCRATCH_RECORD_BODY, &[], cell_scratch_record_thunk),
        (QUERY_MASK, &QUERY_MASK_BODY, &[], query_mask_thunk),
        (LANE_BY_INDEX, &LANE_BY_INDEX_BODY, &[], lane_by_index_thunk),
        (LANE_INDEX, &LANE_INDEX_BODY, &[], lane_index_thunk),
        (LANE_FILTER, &LANE_FILTER_BODY, &[], lane_filter_thunk),
        (ROUTE_TOTAL_LENGTH, &ROUTE_TOTAL_LENGTH_BODY, &[], route_total_length_thunk),
        (HAS_LINK_FLAG2, &HAS_LINK_FLAG2_BODY, &[], has_link_flag2_thunk),
        (CELL_WALKABLE, &CELL_WALKABLE_BODY, &[0x10], cell_walkable_thunk),
        (CELL_TO_NODE_REF, &CELL_TO_NODE_REF_BODY, &[0x3C], cell_to_node_ref_thunk),
        (SET_SPEED_OVERRIDE, &SET_SPEED_BODY, &[0x37], set_speed_thunk),
        (CLEAR_SPEED_OVERRIDE, &CLEAR_SPEED_BODY, &[0x11], clear_speed_thunk),
        (ROUTE_CLEAR, &ROUTE_CLEAR_BODY, &[0x19], route_clear_thunk),
        (PAIR_MARK, &PAIR_MARK_BODY, &[], pair_mark_thunk),
        (PATH_RECYCLE, &PATH_RECYCLE_BODY, &[], path_recycle_thunk),
        (ROAD_RECYCLE, &ROAD_RECYCLE_BODY, &[], road_recycle_thunk),
        (RECORD_FREE, &RECORD_FREE_BODY, &[], record_free_thunk),
        (PATH_FREE_ALL, &PATH_FREE_ALL_BODY, &[0x15], path_free_all_thunk),
        (LIST_FREE, &LIST_FREE_BODY, &[0x51], list_free_thunk),
        (CLAIM_ALLOC, &CLAIM_ALLOC_BODY, &[], claim_alloc_thunk),
        (CLAIM_FREE, &CLAIM_FREE_BODY, &[], claim_free_thunk),
        (CLAIM_ADD, &CLAIM_ADD_BODY, &[0x19], claim_add_thunk),
        (CLAIM_REMOVE, &CLAIM_REMOVE_BODY, &[], claim_remove_thunk),
        (ROUTE_PUSH, &ROUTE_PUSH_BODY, &[0x58, 0x64], route_push_thunk),
        (DETOUR_CREATE, &DETOUR_CREATE_BODY, &[], detour_create_thunk),
        (DETOUR_DESTROY, &DETOUR_DESTROY_BODY, &[0x34], detour_destroy_thunk),
        (RECORD_ALLOC, &RECORD_ALLOC_BODY, &[], record_alloc_thunk),
        (OBSTACLE_ALLOC, &OBSTACLE_ALLOC_BODY, &[], obstacle_alloc_thunk),
        (OBSTACLE_RELEASE, &OBSTACLE_RELEASE_BODY, &[], obstacle_release_thunk),
        (CHUNK_CELL_INDEX, &CHUNK_CELL_INDEX_BODY, &[], chunk_cell_index_thunk),
        (CELL_LOCATE, &CELL_LOCATE_BODY, &[0x31], cell_locate_thunk),
        (SPLINE_EVAL_POS, &SPLINE_EVAL_POS_BODY, &[], spline_eval_position_thunk),
        (SPLINE_EVAL_TANGENT, &SPLINE_EVAL_TANGENT_BODY, &[], spline_eval_tangent_thunk),
        (SPLINE_EVAL_2ND, &SPLINE_EVAL_2ND_BODY, &[], spline_eval_2nd_thunk),
        (HULL_RELEASE, &HULL_RELEASE_BODY, &HULL_RELEASE_BODY_CALLS, hull_release_thunk),
        (ROAD_ROUTE_LEN, &ROAD_ROUTE_LEN_BODY, &[], road_route_len_thunk),
        (TRI_EDGE_SIDE, &TRI_EDGE_SIDE_BODY, &[], tri_edge_side_thunk),
        (RECORD_VALID, &RECORD_VALID_BODY, &[], record_valid_thunk),
        (PATH_REQ_INIT, &PATH_REQ_INIT_BODY, &[], path_request_init_thunk),
        (LANES_ADD, &LANES_ADD_BODY, &[], lanes_add_thunk),
        (BIND_CHUNK, &BIND_CHUNK_BODY, &[], bind_chunk_entries_thunk),
        (HULL_BY_HANDLE, &HULL_BY_HANDLE_BODY, &HULL_BY_HANDLE_BODY_CALLS, hull_by_handle_thunk),
        (LINK_CLOSEST, &LINK_CLOSEST_BODY, &[], link_closest_thunk),
        (SEGMENT_INTERSECT, &SEGMENT_INTERSECT_BODY, &[], segment_intersect_thunk),
        (QUERY_TREE_CB, &QUERY_TREE_CB_BODY, &QUERY_TREE_CB_BODY_CALLS, query_tree_cb_thunk),
        (QUERY_FILTER, &QUERY_FILTER_BODY, &QUERY_FILTER_BODY_CALLS, query_filter_thunk),
        (QUERY_FIRST_HIT, &QUERY_FIRST_HIT_BODY, &QUERY_FIRST_HIT_BODY_CALLS, query_first_hit_entry_thunk),
        (ROAD_PROBE, &ROAD_PROBE_BODY, &ROAD_PROBE_BODY_CALLS, road_probe_thunk),
        (FREE_PATH_LISTS, &FREE_PATH_LISTS_BODY, &FREE_PATH_LISTS_BODY_CALLS, free_path_lists_thunk),
        (ROUTE_REFILL, &ROUTE_REFILL_BODY, &ROUTE_REFILL_BODY_CALLS, route_refill_thunk),
        (PATH_MARK_ENDS, &PATH_MARK_ENDS_BODY, &PATH_MARK_ENDS_BODY_CALLS, path_mark_ends_thunk),
        (GOAL_INSTALL, &GOAL_INSTALL_BODY, &GOAL_INSTALL_BODY_CALLS, goal_install_thunk),
// @@R4_LIST_BEGIN
        (SPLINE_ARC_LEN, &SPLINE_ARC_LEN_BODY, &SPLINE_ARC_LEN_BODY_CALLS, spline_arc_length_thunk),
        (SPLINE_PARAM_DIST, &SPLINE_PARAM_DIST_BODY, &SPLINE_PARAM_DIST_BODY_CALLS, spline_param_at_distance_thunk),
        (SPLINE_PARAM_CHECKED, &SPLINE_PARAM_CHECKED_BODY, &SPLINE_PARAM_CHECKED_BODY_CALLS, spline_param_at_distance_checked_thunk),
        (SPLINE_CLOSEST, &SPLINE_CLOSEST_BODY, &SPLINE_CLOSEST_BODY_CALLS, spline_closest_point_thunk),
        (SPLINE_CLOSEST_TAN, &SPLINE_CLOSEST_TAN_BODY, &SPLINE_CLOSEST_TAN_BODY_CALLS, spline_closest_point_tangent_thunk),
        (SPLINE_CURVATURE, &SPLINE_CURVATURE_BODY, &SPLINE_CURVATURE_BODY_CALLS, spline_curvature_thunk),
        (TRI_POINT_INSIDE, &TRI_POINT_INSIDE_BODY, &TRI_POINT_INSIDE_BODY_CALLS, nav_tri_point_inside_thunk),
        (TRI_HEIGHT, &TRI_HEIGHT_BODY, &TRI_HEIGHT_BODY_CALLS, nav_tri_height_at_thunk),
        (TRI_CLOSEST, &TRI_CLOSEST_BODY, &TRI_CLOSEST_BODY_CALLS, nav_tri_closest_point_thunk),
        (CELL_PROJECT, &CELL_PROJECT_BODY, &CELL_PROJECT_BODY_CALLS, nav_cell_project_point_thunk),
        (LANE_WALK_FWD, &LANE_WALK_FWD_BODY, &LANE_WALK_FWD_BODY_CALLS, road_lane_walk_forward_thunk),
        (LANE_WALK_BACK, &LANE_WALK_BACK_BODY, &LANE_WALK_BACK_BODY_CALLS, road_lane_walk_back_thunk),
        (ROAD_QUERY, &ROAD_QUERY_BODY, &ROAD_QUERY_BODY_CALLS, road_network_query_thunk),
        (CB_NEAREST, &CB_NEAREST_BODY, &CB_NEAREST_BODY_CALLS, cb_nearest_a_thunk),
        (CB_NEAREST_B, &CB_NEAREST_B_BODY, &CB_NEAREST_B_BODY_CALLS, cb_nearest_b_thunk),
        (CB_COLLECT, &CB_COLLECT_BODY, &CB_COLLECT_BODY_CALLS, cb_collect_thunk),
        (CB_RANDOM, &CB_RANDOM_BODY, &CB_RANDOM_BODY_CALLS, cb_random_thunk),
        (CB_RAY, &CB_RAY_BODY, &CB_RAY_BODY_CALLS, cb_ray_thunk),
        (CB_SEGDIST, &CB_SEGDIST_BODY, &CB_SEGDIST_BODY_CALLS, cb_segdist_thunk),
// @@R4_LIST_END
    ];
    let mut ok = 0;
    for (id, body, call_offsets, thunk) in list {
        let port = &PORTS[id];
        match unsafe { detour::relocate(port.addr, body, call_offsets) } {
            // nav_route_clear has no shadow. The two speed-override shadows stop before their call:
            // `add esp, 4` (undoing the push) replaces `call 0xB2B8A0`.
            Ok(_) if NO_SHADOW.contains(&id) || R4_NO_SHADOW.contains(&id) => {}
            Ok(copy) => {
                if id == SET_SPEED_OVERRIDE || id == CLEAR_SPEED_OVERRIDE {
                    let o = if id == SET_SPEED_OVERRIDE { 0x37 } else { 0x11 };
                    unsafe { std::ptr::copy_nonoverlapping([0x83u8, 0xC4, 0x04, 0x90, 0x90].as_ptr(), (copy + o) as *mut u8, 5) };
                }
                for &(_, off, callee, target) in CHAINS.iter().filter(|c| c.0 == id) {
                    let mut dest = PORTS[callee].original.load(Ordering::Relaxed);
                    if dest == 0 {
                        dest = target;
                    }
                    let rel = (dest as u32).wrapping_sub((copy + off + 5) as u32);
                    unsafe { std::ptr::copy_nonoverlapping(rel.to_le_bytes().as_ptr(), (copy + off + 1) as *mut u8, 4) };
                }
                if id == DETOUR_DESTROY {
                    // keep a plain copy for a disagreement; the shadow copy gets the hull release call nopped
                    DESTROY_REAL.store(unsafe { detour::relocate(port.addr, body, call_offsets) }.unwrap_or(0), Ordering::Relaxed);
                    unsafe { std::ptr::copy_nonoverlapping([0x90u8; 5].as_ptr(), (copy + 0x34) as *mut u8, 5) };
                }
                port.original.store(copy, Ordering::Relaxed)
            }
            Err(e) => log(&format!("port_nav: {}: no shadow copy: {e:?}", port.name)),
        }
        if replace_pinned(port.name, port.addr, body, thunk as usize) {
            ok += 1;
        }
    }
    log(&format!("port_nav: replaced {ok}/{COUNT} with Rust"));
}

/// One line for the periodic log.
pub fn summary() -> String {
    let parts: Vec<String> = PORTS
        .iter()
        .filter_map(|p| {
            let c = p.calls.load(Ordering::Relaxed);
            (c > 0).then(|| format!("{} {c} ({})", p.name, p.mismatches.load(Ordering::Relaxed)))
        })
        .collect();
    if parts.is_empty() { String::new() } else { format!("port_nav: {}", parts.join(", ")) }
}

// @@R4_CODE_BEGIN

// ==== ROUND 4 (hand-written ports of the functions skipped in round 3) ==================================
//
// Shared pieces: calling a callee that returns on ST0 / in XMM0, the thunks that hand an f32 result back in
// ST0 / XMM0 (and pop the stack arguments of a `ret N` original), and a general shadow: the relocated
// original runs on the same registers and stack arguments, its EAX / ST0 / XMM0 (and the memory regions
// it can write) are compared with the Rust version's, and the original's result wins on a mismatch.

/// A 16-bit load (zero-extended).
unsafe fn rw16(p: usize) -> u32 {
    unsafe { *(p as *const u16) as u32 }
}

/// Call a game function that returns on the x87 stack; the value comes back unrounded.
unsafe fn call_st0(f: usize, eax: u32, ecx: u32, edx: u32, esi: u32, edi: u32, args: &[u32]) -> f64 {
    let mut out = 0f64;
    let block: [u32; 9] = [f as u32, ecx, edx, esi, edi, args.as_ptr() as u32, args.len() as u32, eax, &mut out as *mut f64 as u32];
    unsafe {
        std::arch::asm!(
            "push ebx", "push esi", "push edi", "push ebp",
            "mov ebp, esp",
            "mov ebx, eax",
            "mov ecx, [ebx + 24]",
            "mov esi, [ebx + 20]",
            "2:",
            "test ecx, ecx",
            "jz 3f",
            "push dword ptr [esi + ecx*4 - 4]",
            "dec ecx",
            "jmp 2b",
            "3:",
            "mov ecx, [ebx + 4]", "mov edx, [ebx + 8]", "mov esi, [ebx + 12]", "mov edi, [ebx + 16]",
            "mov eax, [ebx + 28]",
            "call dword ptr [ebx]",
            "mov ecx, [ebx + 32]",
            "fstp qword ptr [ecx]",
            "mov esp, ebp",
            "pop ebp", "pop edi", "pop esi", "pop ebx",
            inout("eax") block.as_ptr() => _, lateout("ecx") _, lateout("edx") _,
            clobber_abi("C"),
        );
    }
    out
}

/// Call a game function that returns an f32 in XMM0 (the low 32 bits come back).
unsafe fn call_xmm0(f: usize, eax: u32, ecx: u32, edx: u32, esi: u32, edi: u32, args: &[u32]) -> u32 {
    let mut out = 0u32;
    let block: [u32; 9] = [f as u32, ecx, edx, esi, edi, args.as_ptr() as u32, args.len() as u32, eax, &mut out as *mut u32 as u32];
    unsafe {
        std::arch::asm!(
            "push ebx", "push esi", "push edi", "push ebp",
            "mov ebp, esp",
            "mov ebx, eax",
            "mov ecx, [ebx + 24]",
            "mov esi, [ebx + 20]",
            "2:",
            "test ecx, ecx",
            "jz 3f",
            "push dword ptr [esi + ecx*4 - 4]",
            "dec ecx",
            "jmp 2b",
            "3:",
            "mov ecx, [ebx + 4]", "mov edx, [ebx + 8]", "mov esi, [ebx + 12]", "mov edi, [ebx + 16]",
            "mov eax, [ebx + 28]",
            "call dword ptr [ebx]",
            "mov ecx, [ebx + 32]",
            "movss dword ptr [ecx], xmm0",
            "mov esp, ebp",
            "pop ebp", "pop edi", "pop esi", "pop ebx",
            inout("eax") block.as_ptr() => _, lateout("ecx") _, lateout("edx") _,
            clobber_abi("C"),
        );
    }
    out
}

/// A thunk around `extern "C" fn entry(&mut Pushad, *const u32) -> u32`. `eax`: the entry set `r.eax`;
/// `st0`: the returned bits are an f32 handed back on the x87 stack; `xmm0`: handed back in XMM0.
/// The optional number is the original's `ret N` (bytes).
macro_rules! thunk4 {
    ($name:ident, $f:ident, eax) => { thunk4!(@ $name, $f, "nop", "ret"); };
    ($name:ident, $f:ident, eax, $n:literal) => { thunk4!(@ $name, $f, "nop", concat!("ret ", $n)); };
    ($name:ident, $f:ident, st0) => { thunk4!(@ $name, $f, "push eax\n fld dword ptr [esp]\n add esp, 4", "ret"); };
    ($name:ident, $f:ident, st0, $n:literal) => { thunk4!(@ $name, $f, "push eax\n fld dword ptr [esp]\n add esp, 4", concat!("ret ", $n)); };
    ($name:ident, $f:ident, xmm0) => { thunk4!(@ $name, $f, "movd xmm0, eax
 movups [esp + 32], xmm0", "ret"); };
    ($name:ident, $f:ident, xmm0, $n:literal) => { thunk4!(@ $name, $f, "movd xmm0, eax
 movups [esp + 32], xmm0", concat!("ret ", $n)); };
    (@ $name:ident, $f:ident, $conv:expr, $ret:expr) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            std::arch::naked_asm!(
                "sub esp, 128",
                "movups [esp], xmm0", "movups [esp + 16], xmm1", "movups [esp + 32], xmm2", "movups [esp + 48], xmm3",
                "movups [esp + 64], xmm4", "movups [esp + 80], xmm5", "movups [esp + 96], xmm6", "movups [esp + 112], xmm7",
                "pushad",
                "mov eax, esp",
                "lea ecx, [esp + 164]",
                "push ecx",
                "push eax",
                "call {f}",
                "add esp, 8",
                $conv,
                "popad",
                "movups xmm0, [esp]", "movups xmm1, [esp + 16]", "movups xmm2, [esp + 32]", "movups xmm3, [esp + 48]",
                "movups xmm4, [esp + 64]", "movups xmm5, [esp + 80]", "movups xmm6, [esp + 96]", "movups xmm7, [esp + 112]",
                "add esp, 128",
                $ret,
                f = sym $f,
            )
        }
    };
}

#[repr(C)]
struct OBlk {
    f: u32,
    r: Regs,
    esp: u32,
    want_st0: u32,
    st0: [u32; 2],
    xmm0: u32,
    pad: u32,
    args: [u32; 8],
}

/// Call `f` (a `ret POP`-bytes callee, POP = 0 for cdecl) with all seven registers from `r` and eight stack
/// argument slots; returns the registers after the call, ST0 (if `want_st0`) and XMM0.
unsafe fn call_orig_n<const POP: usize>(f: usize, r: &Regs, args: &[u32; 8], want_st0: bool) -> (Regs, f64, u32) {
    let mut b = OBlk { f: f as u32, r: *r, esp: 0, want_st0: want_st0 as u32, st0: [0; 2], xmm0: 0, pad: 0, args: *args };
    unsafe {
        std::arch::asm!(
            "push ebp", "push ebx", "push esi", "push edi",
            "push eax",
            "push dword ptr [eax]",
            "mov [eax + 32], esp",
            "push dword ptr [eax + 84]", "push dword ptr [eax + 80]", "push dword ptr [eax + 76]", "push dword ptr [eax + 72]",
            "push dword ptr [eax + 68]", "push dword ptr [eax + 64]", "push dword ptr [eax + 60]", "push dword ptr [eax + 56]",
            "mov ecx, [eax + 8]", "mov edx, [eax + 12]", "mov ebx, [eax + 16]",
            "mov esi, [eax + 20]", "mov edi, [eax + 24]", "mov ebp, [eax + 28]",
            "mov eax, [eax + 4]",
            "call dword ptr [esp + 32]",
            "sub esp, {pop}",
            "push ebx",
            "mov ebx, [esp + 40]",
            "mov [ebx + 4], eax", "mov [ebx + 8], ecx", "mov [ebx + 12], edx",
            "mov [ebx + 20], esi", "mov [ebx + 24], edi", "mov [ebx + 28], ebp",
            "movss dword ptr [ebx + 48], xmm0",
            "pop dword ptr [ebx + 16]",
            "cmp dword ptr [ebx + 36], 0",
            "je 2f",
            "fstp qword ptr [ebx + 40]",
            "2:",
            "mov esp, [ebx + 32]",
            "add esp, 8",
            "pop edi", "pop esi", "pop ebx", "pop ebp",
            pop = const POP,
            inout("eax") &mut b as *mut OBlk => _,
            lateout("ecx") _,
            lateout("edx") _,
            clobber_abi("C"),
        );
    }
    (b.r, f64::from_bits(b.st0[0] as u64 | (b.st0[1] as u64) << 32), b.xmm0)
}

unsafe fn call_orig(f: usize, r: &Regs, args: &[u32; 8], pop: usize, want_st0: bool) -> (Regs, f64, u32) {
    unsafe {
        match pop {
            0 => call_orig_n::<0>(f, r, args, want_st0),
            4 => call_orig_n::<4>(f, r, args, want_st0),
            8 => call_orig_n::<8>(f, r, args, want_st0),
            12 => call_orig_n::<12>(f, r, args, want_st0),
            16 => call_orig_n::<16>(f, r, args, want_st0),
            20 => call_orig_n::<20>(f, r, args, want_st0),
            24 => call_orig_n::<24>(f, r, args, want_st0),
            _ => call_orig_n::<28>(f, r, args, want_st0),
        }
    }
}

/// What a port hands back.
#[derive(Clone, Copy, PartialEq)]
enum Rk {
    /// nothing
    None,
    /// EAX (compared under the mask)
    Eax,
    /// an f32 on ST0
    St0,
    /// an f32 in XMM0
    Xmm0,
}

/// The general shadow. `args` points at the first stack argument (`nargs` dwords are passed to the original),
/// `pop` is the byte count the original pops itself.
/// `ours` returns the result bits (EAX, or the f32 bits for ST0 / XMM0) and may write the `regions`
/// (computed from the pre-state; `None` = cannot be bounded, then `ours` just runs). Returns the same bits;
/// for `Rk::Eax` the caller also puts them into EAX.
unsafe fn shadow_gen(
    id: usize,
    p: &Pushad,
    args: *const u32,
    nargs: usize,
    pop: usize,
    kind: Rk,
    eax_mask: u32,
    regions: impl FnOnce() -> Option<Vec<(usize, usize)>>,
    ours: impl FnOnce() -> u32,
) -> u32 {
    unsafe {
        let Some((n, orig)) = shadowing(id) else { return ours() };
        let Some(reg) = regions() else { return ours() };
        let mut a = [0u32; 8];
        for (i, x) in a.iter_mut().enumerate().take(nargs) {
            *x = *args.add(i);
        }
        let pre = snap(&reg);
        let inp = Regs::of(p);
        let (o, st0, xmm0) = call_orig(orig, &inp, &a, pop, kind == Rk::St0);
        check_preserved(id, &inp, &o);
        let after_orig = snap(&reg);
        restore(&reg, &pre);
        let e = ours();
        let after_ours = snap(&reg);
        let theirs = match kind {
            Rk::Eax => o.eax,
            Rk::St0 => (st0 as f32).to_bits(),
            Rk::Xmm0 => xmm0,
            Rk::None => 0,
        };
        let same = match kind {
            Rk::Eax => (e ^ theirs) & eax_mask == 0,
            Rk::St0 | Rk::Xmm0 => e == theirs || (is_nan32(e) && is_nan32(theirs)),
            Rk::None => true,
        };
        if after_ours != after_orig || !same {
            let diff = after_ours.iter().zip(&after_orig).position(|(x, y)| x != y);
            mismatch(id, n, format!("in {inp:x?} args {a:x?}: original {theirs:#x}, Rust {e:#x}; first differing region {diff:?}"));
            restore(&reg, &after_orig);
            return theirs;
        }
        e
    }
}

fn is_nan32(b: u32) -> bool {
    b & 0x7F80_0000 == 0x7F80_0000 && b & 0x7F_FFFF != 0
}

// --- road query callbacks (cdecl, stack `hit*` = address of a lane pointer; AL = 1 keeps iterating) -----------
//   0xA89B00 nearest_lane, 0xA89CC0 nearest_lane_b, 0xA89E80 collect, 0xA89FC0 random_lane,
//   0xA8A130 ray_hit, 0xA8A250 segment_distance
// All six: lane = *hit; the shared filter 0xA89A50 (EDX = lane, AL != 0 rejects) first; then the lane's
// point list (byte +0x2F points) is fetched one point at a time with 0x7631C0 (EAX = out vec3, EDX = lane,
// stack index) into a stack buffer and the consecutive segments are tested. The originals alloca the buffer
// (12 bytes per point) and keep a /GS cookie; here it is a stack array of the 255-point maximum. (A lane
// with 0 points makes the original's first fetch write over its own frame; the port writes its array.)

const RQ_BOX_NEAR: usize = 0x02FA_8D00; // f32: inner distance
const RQ_BOX_FAR: usize = 0x02FA_8D04; // f32: outer distance
const RQ_RAY_THRESH: usize = 0x02FA_8D08;
const RQ_PICK_COUNT: usize = 0x02FA_8D0C;
const RQ_PICK_STAGE: usize = 0x02FA_8D10;
const RQ_PICK_LO: usize = 0x02FA_8D14;
const RQ_PICK_HI: usize = 0x02FA_8D18;
const RQ_DIR: usize = 0x02FA_8CF0; // vec3
const RQ_CENTRE2: usize = 0x02FA_8CE4;
const ROAD_FILTER_ADDR: usize = 0x00A8_9A50;
const ROAD_LANE_POINT_ADDR: usize = 0x0076_31C0;
const ROAD_EXTRA_TEST_ADDR: usize = 0x00A8_D010; // ECX = extra, stack lane -> AL
const SEG_DIST_A_ADDR: usize = 0x00BE_0400; // EAX = b, EDX = a, ESI = &out, stack &p -> ST0
const SEG_DIST_B_ADDR: usize = 0x00BE_0790; // ECX = a, EAX = b, ESI = &out, stack &p -> ST0
const SEG_DIST_C_ADDR: usize = 0x00BE_0250; // EAX = b, EDX = a, ESI = &out, stack &p -> ST0
const SEG_SEG_ADDR: usize = 0x00BE_DC20;
const RNG_FLOAT_ADDR: usize = 0x00BD_CE30; // EAX = generator -> ST0
const RNG_STATE: usize = 0x00EC_30F8;
const U32_FLOAT_ADJUST: usize = 0x00E5_BFD8; // f32 4294967296.0

type PointBuf = std::mem::MaybeUninit<[u32; 255 * 3]>;

unsafe fn rq_rejected(lane: u32) -> bool {
    unsafe { call_regs(ROAD_FILTER_ADDR, 0, 0, lane, 0, 0, &[]) & 0xFF != 0 }
}

unsafe fn rq_fetch(buf: *mut u32, i: usize, lane: u32, idx: u32) {
    unsafe { call_regs(ROAD_LANE_POINT_ADDR, buf.add(3 * i) as u32, 0, lane, 0, 0, &[idx]) };
}

/// Append the lane to the hit buffer (0x2FA8D24, count 0x2FA8D28).
unsafe fn rq_record(lane: u32) {
    unsafe {
        let cnt = rd(RQ_COUNT);
        wd(rd(RQ_BUF) as usize + 4 * cnt as usize, lane);
        wd(RQ_COUNT, cnt.wrapping_add(1));
    }
}

/// `count < max` (signed), the callbacks' result.
unsafe fn rq_more() -> u8 {
    unsafe { ((rd(RQ_COUNT) as i32) < (rd(RQ_MAX_COUNT) as i32)) as u8 }
}

/// The kind / extra tests the two nearest-lane callbacks repeat after the filter; false rejects.
unsafe fn rq_kind_extra_ok(lane: u32) -> bool {
    unsafe {
        let kind = rd(RQ_KIND);
        if kind != 0xFFFF_FFFF && (rd(lane as usize + 0x10) >> 0x1A) & 3 != kind {
            return false;
        }
        let extra = rd(RQ_EXTRA);
        !(extra != 0 && call_regs(ROAD_EXTRA_TEST_ADDR, 0, extra, 0, 0, 0, &[lane]) & 0xFF == 0)
    }
}

/// The nearest-lane pair differ in the segment-distance helper and in how the vertical window is scanned.
/// d1c = f32 [0x2FA8D1C]; "lazy" (not d1c > 0): only point 0 is fetched up front and each further point is
/// fetched as its segment comes up. Otherwise all points are fetched, then (variant A) the buffer is scanned for
/// a point with `(y - centre.y) < d1c` or (variant B) each point is fetched again and tested with
/// `d1c > (y - centre.y)`; no point in the window ends the callback (1). Segments i = 0..n-2 then give
/// `radius_sq > distance(helper)` -> record. Result: 1 when nothing was recorded, else `count < max`.
unsafe fn road_query_cb_nearest(hit: u32, variant_b: bool) -> u8 {
    unsafe {
        let lane = rd(hit as usize);
        if rq_rejected(lane) || !rq_kind_extra_ok(lane) {
            return 1;
        }
        let n = rb(lane as usize + 0x2F) as usize;
        let mut mem = PointBuf::uninit();
        let buf = mem.as_mut_ptr() as *mut u32;
        let d1c = f32::from_bits(quiet32(rd(RQ_FLOAT_1C))) as f64;
        let lazy = !(d1c > 0.0);
        if lazy {
            rq_fetch(buf, 0, lane, 0);
        } else {
            for i in 0..n {
                rq_fetch(buf, i, lane, i as u32);
            }
            if n == 0 {
                return 1;
            }
            let cy = rf(RQ_CENTRE + 4) as f64;
            let mut found = false;
            for i in 0..n {
                if variant_b {
                    rq_fetch(buf, i, lane, i as u32);
                    found = d1c > (f32::from_bits(*buf.add(3 * i + 1)) as f64 - cy);
                } else {
                    found = (f32::from_bits(*buf.add(3 * i + 1)) as f64 - cy) < d1c;
                }
                if found {
                    break;
                }
            }
            if !found {
                return 1;
            }
        }
        let segs = n as i32 - 1;
        let mut tmp = [0u32; 3];
        let centre = RQ_CENTRE as u32;
        for i in 0..segs.max(0) as usize {
            if lazy {
                rq_fetch(buf, i + 1, lane, i as u32 + 1);
            }
            let (cur, prev) = (buf.add(3 * (i + 1)) as u32, buf.add(3 * i) as u32);
            let res = if variant_b {
                call_st0(SEG_DIST_B_ADDR, cur, prev, 0, tmp.as_mut_ptr() as u32, 0, &[centre])
            } else {
                call_st0(SEG_DIST_A_ADDR, cur, 0, prev, tmp.as_mut_ptr() as u32, 0, &[centre])
            };
            if rf(RQ_RADIUS_SQ) as f64 > res {
                rq_record(lane);
                return rq_more();
            }
        }
        1
    }
}

/// `0xA89E80` road_query_cb_collect: filter, then every segment is tested against the query segment
/// (centre -> centre2) with 0xBEDC20 (closest points, EAX = centre2, ECX = centre, EDI = &A, five stack
/// pointers); `f32(f32(f32(dx*dx) + dy*dy) + dz*dz)` of B - A (each difference rounded to f32) below
/// `radius_sq` records the lane. Result `count < max`.
unsafe fn road_query_cb_collect(hit: u32) -> u8 {
    unsafe {
        let lane = rd(hit as usize);
        if rq_rejected(lane) {
            return 1;
        }
        let n = rb(lane as usize + 0x2F) as usize;
        let mut mem = PointBuf::uninit();
        let buf = mem.as_mut_ptr() as *mut u32;
        rq_fetch(buf, 0, lane, 0);
        let segs = n as i32 - 1;
        let mut w = [0u32; 8]; // [0] [1] scalars, [2..5] B, [5..8] A (the original's frame order)
        let wp = w.as_mut_ptr();
        for i in 0..segs.max(0) as usize {
            rq_fetch(buf, i + 1, lane, i as u32 + 1);
            let (cur, prev) = (buf.add(3 * (i + 1)) as u32, buf.add(3 * i) as u32);
            call_regs(SEG_SEG_ADDR, RQ_CENTRE2 as u32, RQ_CENTRE as u32, 0, 0, wp.add(5) as u32, &[wp.add(1) as u32, wp as u32, wp.add(2) as u32, prev, cur]);
            let f = |k: usize| f32::from_bits(w[k]) as f64;
            let dx = (f(2) - f(5)) as f32;
            let mut s = (dx as f64 * dx as f64) as f32;
            let dy = (f(3) - f(6)) as f32;
            s = (dy as f64 * dy as f64 + s as f64) as f32;
            let dz = (f(4) - f(7)) as f32;
            s = (dz as f64 * dz as f64 + s as f64) as f32;
            if rf(RQ_RADIUS_SQ) as f64 > s as f64 {
                rq_record(lane);
                break;
            }
        }
        rq_more()
    }
}

/// `0xA8A130` road_query_cb_ray_hit: filter; lo2 = f32(near*near), hi2 = f32(far*far) (53-bit product);
/// for each segment the helper 0xBE0400 (EAX = point i+1, EDX = point i, ESI = scratch, stack &centre) gives
/// d (rounded to f32); `hi2 > d` and `lo2 < d` records the lane and stops. Result `count < max`.
unsafe fn road_query_cb_ray_hit(hit: u32) -> u8 {
    unsafe {
        let lane = rd(hit as usize);
        if rq_rejected(lane) {
            return 1;
        }
        let (near, far) = (rf(RQ_BOX_NEAR) as f64, rf(RQ_BOX_FAR) as f64);
        let (lo2, hi2) = ((near * near) as f32, (far * far) as f32);
        let n = rb(lane as usize + 0x2F) as u32;
        let mut mem = PointBuf::uninit();
        let buf = mem.as_mut_ptr() as *mut u32;
        rq_fetch(buf, 0, lane, 0);
        let m = if n == 0 { 0 } else { n - 1 }; // n == 0: the original would run ~4 billion segments
        let mut tmp = [0u32; 3];
        let mut i = 0u32;
        // `je` after the subtract: m == 0 skips the loop; m is compared unsigned
        if m != 0 {
            loop {
                rq_fetch(buf, i as usize + 1, lane, i + 1);
                let (cur, prev) = (buf.add(3 * (i as usize + 1)) as u32, buf.add(3 * i as usize) as u32);
                let d = call_st0(SEG_DIST_A_ADDR, cur, 0, prev, tmp.as_mut_ptr() as u32, 0, &[RQ_CENTRE as u32]) as f32;
                if hi2 > d && lo2 < d {
                    rq_record(lane);
                    break;
                }
                i += 1;
                if i >= m {
                    break;
                }
            }
        }
        rq_more()
    }
}

/// `0xA8A250` road_query_cb_segment_distance: like ray_hit with helper 0xBE0250 (it also returns the closest
/// point in `out`), and a record needs `hi2 > d`, `lo2 < d` and then
/// `f32(dot / sqrtf(d)) > [0x2FA8D08]` with `dot = f32(dir.x*ex + dir.y*ey + dir.z*ez)` (products at 53 bits,
/// summed y, x, z) and e = f32(out - centre) per axis.
unsafe fn road_query_cb_segment_distance(hit: u32) -> u8 {
    unsafe {
        let lane = rd(hit as usize);
        if rq_rejected(lane) {
            return 1;
        }
        let (near, far) = (rf(RQ_BOX_NEAR) as f64, rf(RQ_BOX_FAR) as f64);
        let (lo2, hi2) = ((near * near) as f32, (far * far) as f32);
        let n = rb(lane as usize + 0x2F) as u32;
        let mut mem = PointBuf::uninit();
        let buf = mem.as_mut_ptr() as *mut u32;
        rq_fetch(buf, 0, lane, 0);
        let m = if n == 0 { 0 } else { n - 1 }; // n == 0: the original would run ~4 billion segments
        let mut out = [0u32; 3];
        let mut i = 0u32;
        if m != 0 {
            loop {
                rq_fetch(buf, i as usize + 1, lane, i + 1);
                let (cur, prev) = (buf.add(3 * (i as usize + 1)) as u32, buf.add(3 * i as usize) as u32);
                let d = call_st0(SEG_DIST_C_ADDR, cur, 0, prev, out.as_mut_ptr() as u32, 0, &[RQ_CENTRE as u32]) as f32;
                if hi2 > d && lo2 < d {
                    let e = |k: usize| (f32::from_bits(out[k]) as f64 - rf(RQ_CENTRE + 4 * k) as f64) as f32;
                    let (ex, ey, ez) = (e(0), e(1), e(2));
                    let dot = ((rf(RQ_DIR + 4) as f64 * ey as f64 + rf(RQ_DIR) as f64 * ex as f64) + rf(RQ_DIR + 8) as f64 * ez as f64) as f32;
                    let sq = call_st0(SQRTF_ADDR, 0, 0, 0, 0, 0, &[d.to_bits()]);
                    let v = (dot as f64 / sq) as f32;
                    if rf(RQ_RAY_THRESH) < v {
                        rq_record(lane);
                        break;
                    }
                }
                i += 1;
                if i >= m {
                    break;
                }
            }
        }
        rq_more()
    }
}

/// `0xA89FC0` road_query_cb_random_lane: reservoir pick of one lane (always returns 1). Rejected by the
/// filter, a word at +0x36 other than 0xFFFF, a stage 0x2FA8D10 that is set and differs from the high
/// nibble of byte +0x28, a length f32 [+0x14] below 0x2FA8D14 or above 0x2FA8D18. For the remaining lanes
/// the segments are tested against `radius_sq > helper(0xBE0400)`; the first hit bumps the candidate
/// counter 0x2FA8D0C and either fills slot 0 of the hit buffer (when the hit count is 0, which is then set
/// to 1) or, with r = the game's random float (0xBDCE30 on 0xEC30F8), replaces slot 0 when
/// `1.0 / counter > r` (the counter converted as unsigned).
unsafe fn road_query_cb_random_lane(hit: u32) -> u8 {
    unsafe {
        let lane = rd(hit as usize);
        let l = lane as usize;
        if rq_rejected(lane) || rw16(l + 0x36) != 0xFFFF {
            return 1;
        }
        let stage = rd(RQ_PICK_STAGE);
        if stage != 0 && stage != (rb(l + 0x28) as u32) >> 4 {
            return 1;
        }
        let len = rf(l + 0x14) as f64;
        if rf(RQ_PICK_LO) as f64 > len {
            return 1;
        }
        if (rf(RQ_PICK_HI) as f64) < len {
            return 1;
        }
        let n = rb(l + 0x2F) as u32;
        let mut mem = PointBuf::uninit();
        let buf = mem.as_mut_ptr() as *mut u32;
        rq_fetch(buf, 0, lane, 0);
        let m = if n == 0 { 0 } else { n - 1 }; // n == 0: the original would run ~4 billion segments
        if m == 0 {
            return 1;
        }
        let mut tmp = [0u32; 3];
        let mut i = 0u32;
        loop {
            rq_fetch(buf, i as usize + 1, lane, i + 1);
            let (cur, prev) = (buf.add(3 * (i as usize + 1)) as u32, buf.add(3 * i as usize) as u32);
            let res = call_st0(SEG_DIST_A_ADDR, cur, 0, prev, tmp.as_mut_ptr() as u32, 0, &[RQ_CENTRE as u32]);
            if rf(RQ_RADIUS_SQ) as f64 > res {
                wd(RQ_PICK_COUNT, rd(RQ_PICK_COUNT).wrapping_add(1));
                if rd(RQ_COUNT) == 0 {
                    wd(rd(RQ_BUF) as usize, lane);
                    wd(RQ_COUNT, 1);
                } else {
                    let r = call_st0(RNG_FLOAT_ADDR, RNG_STATE as u32, 0, 0, 0, 0, &[]);
                    let c = rd(RQ_PICK_COUNT) as i32;
                    let mut nf = c as f64;
                    if c < 0 {
                        nf += rf(U32_FLOAT_ADJUST) as f64;
                    }
                    if 1.0 / nf > r {
                        wd(rd(RQ_BUF) as usize, lane);
                    }
                }
                return 1;
            }
            i += 1;
            if i >= m {
                return 1;
            }
        }
    }
}

/// Entry for the callbacks: AL = the result, the stack argument is the hit pointer.
macro_rules! cb_entry {
    ($entry:ident, $thunk:ident, $id:ident, $body:expr, $shadow:expr) => {
        extern "C" fn $entry(r: &mut Pushad, args: *const u32) -> u32 {
            let p = *r;
            unsafe {
                let hit = *args;
                let run = || $body(hit) as u32;
                let al = if $shadow {
                    shadow_gen($id, &p, args, 1, 0, Rk::Eax, 0xFF, || {
                        let cnt = rd(RQ_COUNT) as usize;
                        Some(vec![(RQ_COUNT, 4), (rd(RQ_BUF) as usize + 4 * cnt, 4)])
                    }, run)
                } else {
                    PORTS[$id].calls.fetch_add(1, Ordering::Relaxed);
                    run()
                };
                r.eax = (p.eax & !0xFF) | (al & 0xFF);
                r.eax
            }
        }
        thunk4!($thunk, $entry, eax);
    };
}

unsafe fn cb_nearest_a(hit: u32) -> u8 {
    unsafe { road_query_cb_nearest(hit, false) }
}
unsafe fn cb_nearest_b(hit: u32) -> u8 {
    unsafe { road_query_cb_nearest(hit, true) }
}

cb_entry!(cb_nearest_a_entry, cb_nearest_a_thunk, CB_NEAREST, cb_nearest_a, true);
cb_entry!(cb_nearest_b_entry, cb_nearest_b_thunk, CB_NEAREST_B, cb_nearest_b, true);
cb_entry!(cb_collect_entry, cb_collect_thunk, CB_COLLECT, road_query_cb_collect, true);
cb_entry!(cb_random_entry, cb_random_thunk, CB_RANDOM, road_query_cb_random_lane, false);
cb_entry!(cb_ray_entry, cb_ray_thunk, CB_RAY, road_query_cb_ray_hit, true);
cb_entry!(cb_segdist_entry, cb_segdist_thunk, CB_SEGDIST, road_query_cb_segment_distance, true);

// --- road lanes: 0xA8A8A0 / 0xA8A980 lane walks, 0xA8A3F0 road_network_query -----------------------------------

const RQ_MASK: usize = 0x02FA_8CC0; // dword: bits the lane must not have
const RQ_WANT: usize = 0x02FA_8CC4; // dword: bits the lane must have
const RQ_MAX_COUNT: usize = 0x02FA_8CC8;
const RQ_CENTRE: usize = 0x02FA_8CD8; // vec3
const RQ_RADIUS_SQ: usize = 0x02FA_8CFC;
const RQ_FLOAT_1C: usize = 0x02FA_8D1C;
const RQ_COLLECT: usize = 0x02FA_8D20; // byte
const ROAD_CB_COLLECT: usize = 0x00A8_9E80;
const ROAD_CB_NEAREST: usize = 0x00A8_9B00;
const ROAD_CB_TREE: usize = 0x00A8_9A20;
const ROAD_TREE_WALK: usize = 0x00BF_77B0; // stdcall (tree root, &centre, radius, tree head, tree cb, leaf cb)
const ROAD_TREE_WALK_B: usize = 0x00BF_78B0; // stdcall (tree root, &centre, radius, tree head)
const RQ_FLOAT_ON: usize = 0x00E5_D0A8; // f32 4.2

/// `0xA8A8A0` road_lane_walk_forward (stack lane*, flag dword, f32 distance; cdecl, no result). Self-recursive
/// flood fill from a lane over its successor (flag byte != 0: byte +0x2C links at word +0x30 into the table
/// [net+0x24]) or predecessor (byte +0x2D, word +0x32, table [net+0x2C]) lists, for lanes at most `distance`
/// further. Distance < 0 (ordered): nothing. A lane with bit 0x10000000 of the flags dword +0x10 is skipped;
/// otherwise the bit is set, and when the hit count (0x2FA8D28) has reached the maximum (0x2FA8CC8, signed)
/// the walk stops there; else the query callback gets the address of the lane slot: road_query_cb_collect when
/// the byte at 0x2FA8D20 is set, road_query_cb_nearest_lane otherwise. Then the remaining distance
/// `f32(distance - f32 [lane+0x14])` is walked into every linked lane (lane = [net+4] + word * 60, the link
/// word re-read per step, the net pointer reloaded per step), the flag dword passed on unchanged.
unsafe fn road_lane_walk_forward(lane: u32, flag: u32, dist: f32) {
    unsafe {
        if dist < 0.0 {
            return;
        }
        let l = lane as usize;
        if rd(l + 0x10) & 0x1000_0000 != 0 {
            return;
        }
        wd(l + 0x10, rd(l + 0x10) | 0x1000_0000);
        let cnt = rd(RQ_COUNT);
        if (cnt as i32) >= (rd(RQ_MAX_COUNT) as i32) {
            return;
        }
        let slot = [lane];
        let sp = slot.as_ptr() as u32;
        if rb(RQ_COLLECT) != 0 {
            call_regs(ROAD_CB_COLLECT, cnt, sp, 0, lane, 0, &[sp]);
        } else {
            call_regs(ROAD_CB_NEAREST, cnt, 0, sp, lane, 0, &[sp]);
        }
        let net = rd(ROAD_NET) as usize;
        let (n, base) = if flag as u8 != 0 {
            (rb(l + 0x2C) as i32, rd(net + 0x24) as usize + 2 * rw16(l + 0x30) as usize)
        } else {
            (rb(l + 0x2D) as i32, rd(net + 0x2C) as usize + 2 * rw16(l + 0x32) as usize)
        };
        let rem = (dist as f64 - rf(l + 0x14) as f64) as f32;
        for i in 0..n.max(0) as usize {
            let idx = rw16(base + 2 * i) as usize;
            let net = rd(ROAD_NET) as usize;
            road_lane_walk_forward((rd(net + 4) as usize + idx * 60) as u32, flag, rem);
        }
    }
}

extern "C" fn road_lane_walk_forward_entry(_: &mut Pushad, args: *const u32) -> u32 {
    PORTS[LANE_WALK_FWD].calls.fetch_add(1, Ordering::Relaxed);
    unsafe { road_lane_walk_forward(*args, *args.add(1), f32::from_bits(*args.add(2))) };
    0
}
thunk4!(road_lane_walk_forward_thunk, road_lane_walk_forward_entry, eax);

/// `0xA8A980` road_lane_walk_back (the mirror: stack lane*, flag dword, f32 distance; cdecl): undoes the mark.
/// Distance < 0 (ordered), or a lane whose bit 0x10000000 is already clear: nothing. Otherwise the bit is
/// cleared and the walk goes on through the same link lists exactly as the forward walk does, with no
/// callbacks and no count check.
unsafe fn road_lane_walk_back(lane: u32, flag: u32, dist: f32) {
    unsafe {
        if dist < 0.0 {
            return;
        }
        let l = lane as usize;
        let flags = rd(l + 0x10);
        if flags & 0x1000_0000 == 0 {
            return;
        }
        wd(l + 0x10, flags & !0x1000_0000);
        let net = rd(ROAD_NET) as usize;
        let (n, base) = if flag as u8 != 0 {
            (rb(l + 0x2C) as i32, rd(net + 0x24) as usize + 2 * rw16(l + 0x30) as usize)
        } else {
            (rb(l + 0x2D) as i32, rd(net + 0x2C) as usize + 2 * rw16(l + 0x32) as usize)
        };
        let rem = (dist as f64 - rf(l + 0x14) as f64) as f32;
        for i in 0..n.max(0) as usize {
            let idx = rw16(base + 2 * i) as usize;
            let net = rd(ROAD_NET) as usize;
            road_lane_walk_back((rd(net + 4) as usize + idx * 60) as u32, flag, rem);
        }
    }
}

extern "C" fn road_lane_walk_back_entry(_: &mut Pushad, args: *const u32) -> u32 {
    PORTS[LANE_WALK_BACK].calls.fetch_add(1, Ordering::Relaxed);
    unsafe { road_lane_walk_back(*args, *args.add(1), f32::from_bits(*args.add(2))) };
    0
}
thunk4!(road_lane_walk_back_thunk, road_lane_walk_back_entry, eax);

/// `0xA8A3F0` road_network_query (ESI = query block; no result register). Block: +0 centre vec3*, +0x10 f32
/// radius, +0x14 want bits, +0x18 mask bits, +0x1C mode byte, +0x1E / +0x1F flag bytes, +0x20 max count,
/// +0x28 result out, +0x2C buffer, +0x34 kind, +0x38 extra. No road net or no tree ([net+0x84]): the result
/// is 0. Otherwise the query globals (0x2FA8CC0..D28) are loaded from the block (hit count 0, radius squared
/// at 53 bits rounded to f32, centre copied dword by dword, 0x2FA8D1C = [0xE5D0A8] when +0x1E is set else
/// -1.0, each through the x87), the tree walk runs (0xBF78B0 with 4 arguments when +0x1F is set, else 0xBF77B0
/// with the tree callback 0xA89A20 and the nearest-lane callback 0xA89B00) and the hit count is stored in +0x28.
///
/// Sets ECX / EDX / EAX in `r` as the original leaves them: ECX = the network on the early exit, EDX = 0; after
/// the tree walk ECX = the hit count and EAX / EDX the walk's leftovers.
unsafe fn road_network_query(rg: &mut Pushad) {
    unsafe {
        let q = rg.esi;
        let qp = q as usize;
        let net = rd(ROAD_NET) as usize;
        if net == 0 || rd(net + 0x84) == 0 {
            wd(qp + 0x28, 0);
            rg.ecx = net as u32;
            rg.edx = 0;
            return;
        }
        wd(RQ_COUNT, 0);
        wd(RQ_MAX_COUNT, rd(qp + 0x20));
        wd(RQ_BUF, rd(qp + 0x2C));
        wd(RQ_MASK, rd(qp + 0x18));
        wd(RQ_WANT, rd(qp + 0x14));
        let r = rf(qp + 0x10) as f64;
        wf(RQ_RADIUS_SQ, (r * r) as f32);
        let c = rd(qp) as usize;
        wd(RQ_CENTRE, rd(c));
        wd(RQ_CENTRE + 4, rd(c + 4));
        wd(RQ_CENTRE + 8, rd(c + 8));
        wb(RQ_MODE, rb(qp + 0x1C));
        wd(RQ_KIND, rd(qp + 0x34));
        wd(RQ_EXTRA, rd(qp + 0x38));
        let k = if rb(qp + 0x1E) != 0 { rd(RQ_FLOAT_ON) } else { rd(SPLINE_MINUS_ONE) };
        wd(RQ_FLOAT_1C, quiet32(k));
        let tree = rd(net + 0x84);
        let (head, root) = (rd(tree as usize), rd(tree as usize + 8));
        let rad = quiet32(rd(qp + 0x10));
        let g = Regs { eax: root, ecx: head, edx: c as u32, ebx: rg.ebx, esi: q, edi: rg.edi, ebp: rg.ebp };
        let g = if rb(qp + 0x1F) != 0 {
            call_orig_n::<0x10>(ROAD_TREE_WALK_B, &g, &[root, c as u32, rad, head, 0, 0, 0, 0], false).0
        } else {
            call_orig_n::<0x18>(
                ROAD_TREE_WALK,
                &g,
                &[root, c as u32, rad, head, ROAD_CB_TREE as u32, ROAD_CB_NEAREST as u32, 0, 0],
                false,
            )
            .0
        };
        rg.eax = g.eax;
        rg.edx = g.edx;
        rg.ecx = rd(RQ_COUNT);
        wd(qp + 0x28, rd(RQ_COUNT));
    }
}

extern "C" fn road_network_query_entry(r: &mut Pushad, _: *const u32) -> u32 {
    PORTS[ROAD_QUERY].calls.fetch_add(1, Ordering::Relaxed);
    unsafe { road_network_query(r) };
    0
}
thunk4!(road_network_query_thunk, road_network_query_entry, eax);

// --- splines that return a float: 0xC044D0 arc length, 0xA1F130 parameter at distance, 0xA1F3D0 (checked), ------
// --- 0xA1ED20 / 0xA1EDA0 closest point (+ tangent), 0xA1F430 curvature ------------------------------------------

const SPLINE_EVAL_POS_ADDR: usize = 0x00C0_3910; // EAX = spline, ESI = &out vec3, stack f32 t, `ret 4`
const SPLINE_EVAL_TAN_ADDR: usize = 0x00C0_3AF0; // EAX = spline, ECX = &out vec3, stack f32 t, `ret 4`
const SPLINE_EVAL_2ND_ADDR: usize = 0x00C0_3DC0; // ECX = spline, EDX = &out vec3, stack f32 t, `ret 4`
const SPLINE_CLOSEST_PARAM_ADDR: usize = 0x00C0_4110; // stack (spline, point), `ret 8`, XMM0 = t
const SPLINE_ARC_LEN_ADDR: usize = 0x00C0_44D0;
const SPLINE_PARAM_AT_DIST_ADDR: usize = 0x00A1_F130;
const SQRTF_ADDR: usize = 0x0040_EA20; // cdecl (f32) -> ST0
const SPLINE_MINUS_ONE: usize = 0x00E8_7998; // f32 -1.0
const SPLINE_DIST_STEP: usize = 0x00DD_09FC; // f32 0.005
const SPLINE_DIST_EPS: usize = 0x00DD_50E8; // f64 (0.1f widened)
const SPLINE_HALF: usize = 0x00E5_BF70; // f64 0.5

/// `0xC044D0` (stack: spline, int n, f32 t0, f32 t1; `ret 0x10`; XMM0 = length): the length of the polyline of
/// `n` pieces through spline_eval_position over [t0, t1]. step = f32((t1 - t0) / n) (x87, 53 bits). The first
/// position is evaluated before `n` is looked at; `n <= 0` (signed) then returns 0.0. Each piece: the next
/// parameter is `t1` when `t1 <= cur + step` (or unordered), else `cur + step`, rounded to f32; the segment
/// length is the game's sqrtf of f32(f32(dy*dy + dx*dx) + dz*dz) (each difference rounds to f32), and the
/// running sum rounds to f32 after every add (`sqrt + sum`).
unsafe fn spline_arc_length(spline: u32, n: i32, t0: f32, t1: f32) -> f32 {
    unsafe {
        let step = ((t1 as f64 - t0 as f64) / n as f64) as f32;
        let mut prev = [0u32; 3];
        call_regs(SPLINE_EVAL_POS_ADDR, spline, 0, 0, prev.as_mut_ptr() as u32, 0, &[t0.to_bits()]);
        if n <= 0 {
            return 0.0;
        }
        let mut sum = 0.0f32;
        let mut cur_t = t0;
        for _ in 0..n {
            let tn = cur_t as f64 + step as f64;
            let next = (if t1 as f64 > tn { tn } else { t1 as f64 }) as f32;
            let mut cur = [0u32; 3];
            call_regs(SPLINE_EVAL_POS_ADDR, spline, 0, 0, cur.as_mut_ptr() as u32, 0, &[next.to_bits()]);
            let dx = (f32::from_bits(cur[0]) as f64 - f32::from_bits(prev[0]) as f64) as f32;
            let dy = (f32::from_bits(cur[1]) as f64 - f32::from_bits(prev[1]) as f64) as f32;
            let dz = (f32::from_bits(cur[2]) as f64 - f32::from_bits(prev[2]) as f64) as f32;
            let s = ((dy as f64 * dy as f64 + dx as f64 * dx as f64) + dz as f64 * dz as f64) as f32;
            let len = call_st0(SQRTF_ADDR, 0, 0, 0, 0, 0, &[s.to_bits()]);
            sum = (len + sum as f64) as f32;
            prev = cur;
            cur_t = next;
        }
        sum
    }
}

extern "C" fn spline_arc_length_entry(r: &mut Pushad, args: *const u32) -> u32 {
    let p = *r;
    unsafe {
        let a = |i: usize| *args.add(i);
        shadow_gen(SPLINE_ARC_LEN, &p, args, 4, 16, Rk::Xmm0, 0, || Some(vec![]), || {
            spline_arc_length(a(0), a(1) as i32, f32::from_bits(a(2)), f32::from_bits(a(3))).to_bits()
        })
    }
}
thunk4!(spline_arc_length_thunk, spline_arc_length_entry, xmm0, 16);

/// Bits of the horizontal-plane tangent length helper shared by the distance search: `sqrtf(f32((y*y + x*x) + z*z))`
/// for a vec3 (x87 products and sums at 53 bits, the sum rounded to f32 before the sqrt).
unsafe fn tangent_len3(v: &[u32; 3]) -> f64 {
    unsafe {
        let (x, y, z) = (f32::from_bits(v[0]) as f64, f32::from_bits(v[1]) as f64, f32::from_bits(v[2]) as f64);
        let s = (z * z + (y * y + x * x)) as f32;
        call_st0(SQRTF_ADDR, 0, 0, 0, 0, 0, &[s.to_bits()])
    }
}

/// `0xA1F130` spline_param_at_distance (ECX = pointer to the cached f32 length or 0, EDI = spline, stack f32
/// distance, f32 step; ST0 = parameter, plain `ret`). M = f32(count - 1) (signed). distance <= 0: 0.0 (NaN
/// goes on). L = f32 [ecx] (quieted), or arc_length(spline, 5, 0.0, M) when ECX is 0. L <= distance: M.
/// Otherwise ratio = min(distance / L, 1.0) (NaN gives 1.0), and the start guess is
/// `t = f32(distance / |tangent(f32(ratio * M))|)` (the length through the game's sqrtf), kept below M
/// (`M > t` else M) and `0 < t` else 0.0. Up to five rounds with the bracket lo = 0.0, hi = M:
/// `a = arc_length(spline, 5, 0.0, t)`, `e = f32(distance - a)`; `|e| < 0.1f` (strict, f64 compare) returns t;
/// `a <= distance` (or unordered) sets lo = t, else hi = t; when `step > w` and `-w < step` with
/// `w = f32(lo - hi)` the result is `f32((lo + hi) * 0.5)`; otherwise a Newton step
/// `t = f32(e / |tangent(t)| + t)` clamped to `hi > t` else hi, then `lo < t` else lo.
unsafe fn spline_param_at_distance(spline: u32, cached: u32, dist: f32, step: f32) -> f32 {
    unsafe {
        let m = (rd(spline as usize + 0xC) as i32).wrapping_sub(1) as f32;
        if !(dist > 0.0 || dist.is_nan()) {
            return 0.0;
        }
        let l = if cached != 0 {
            f32::from_bits(quiet32(rd(cached as usize)))
        } else {
            f32::from_bits(quiet32(call_xmm0(SPLINE_ARC_LEN_ADDR, 0, 0, 0, 0, 0, &[spline, 5, 0.0f32.to_bits(), m.to_bits()])))
        };
        if l <= dist {
            return m;
        }
        let mut lo = 0.0f32;
        let mut hi = m;
        let r = dist as f64 / l as f64;
        let ratio = (if 1.0 > r { r } else { 1.0 }) as f32;
        let tg = (ratio as f64 * m as f64) as f32;
        let mut tan = [0u32; 3];
        call_regs(SPLINE_EVAL_TAN_ADDR, spline, tan.as_mut_ptr() as u32, 0, 0, 0, &[tg.to_bits()]);
        let mut t = (dist as f64 / tangent_len3(&tan)) as f32;
        if !(m > t) {
            t = m;
        }
        if !(0.0 < t) {
            t = 0.0;
        }
        let eps = rd_f64(SPLINE_DIST_EPS);
        let mut i = 0;
        loop {
            let a = f32::from_bits(quiet32(call_xmm0(SPLINE_ARC_LEN_ADDR, 0, 0, 0, 0, 0, &[spline, 5, 0.0f32.to_bits(), t.to_bits()])));
            let e = (dist as f64 - a as f64) as f32;
            if (e.abs() as f64) < eps {
                return t;
            }
            if !(a > dist) {
                lo = t;
            } else {
                hi = t;
            }
            let w = (lo as f64 - hi as f64) as f32;
            if step > w && -w < step {
                return ((lo as f64 + hi as f64) * rd_f64(SPLINE_HALF)) as f32;
            }
            call_regs(SPLINE_EVAL_TAN_ADDR, spline, tan.as_mut_ptr() as u32, 0, 0, 0, &[t.to_bits()]);
            let nt = ((e as f64 / tangent_len3(&tan)) + t as f64) as f32;
            t = if hi > nt { nt } else { hi };
            if !(lo < t) {
                t = lo;
            }
            i += 1;
            if i >= 5 {
                return t;
            }
        }
    }
}

extern "C" fn spline_param_at_distance_entry(r: &mut Pushad, args: *const u32) -> u32 {
    let p = *r;
    unsafe {
        let a = |i: usize| *args.add(i);
        shadow_gen(SPLINE_PARAM_DIST, &p, args, 2, 0, Rk::St0, 0, || Some(vec![]), || {
            spline_param_at_distance(p.edi, p.ecx, f32::from_bits(a(0)), f32::from_bits(a(1))).to_bits()
        })
    }
}
thunk4!(spline_param_at_distance_thunk, spline_param_at_distance_entry, st0);

/// `0xA1F3D0` spline_param_at_distance_checked (EAX = object, ESI = &out vec3 for the position, stack f32
/// distance; ST0 = t, plain `ret`). Object 0: -1.0. Otherwise the object is the spline: ECX = object + 0x14
/// (its cached length) when bit 19 of the flags dword at +0x10 is clear, else 0; t is
/// `spline_param_at_distance(object, ecx, distance, 0.005f)` rounded to f32, and spline_eval_position(object,
/// ESI, t) fills the position. ESI is passed through untouched.
unsafe fn spline_param_at_distance_checked(obj: u32, esi: u32, dist: f32) -> f32 {
    unsafe {
        if obj == 0 {
            return rf(SPLINE_MINUS_ONE);
        }
        let ecx = if (rd(obj as usize + 0x10) >> 0x13) & 1 == 0 { obj + 0x14 } else { 0 };
        let t = call_st0(SPLINE_PARAM_AT_DIST_ADDR, 0, ecx, 0, 0, obj, &[quiet32(dist.to_bits()), quiet32(rd(SPLINE_DIST_STEP))]) as f32;
        call_regs(SPLINE_EVAL_POS_ADDR, obj, 0, 0, esi, 0, &[t.to_bits()]);
        t
    }
}

extern "C" fn spline_param_at_distance_checked_entry(r: &mut Pushad, args: *const u32) -> u32 {
    let p = *r;
    unsafe {
        shadow_gen(
            SPLINE_PARAM_CHECKED,
            &p,
            args,
            1,
            0,
            Rk::St0,
            0,
            || Some(vec![(p.esi as usize, 12)]),
            || spline_param_at_distance_checked(p.eax, p.esi, f32::from_bits(*args)).to_bits(),
        )
    }
}
thunk4!(spline_param_at_distance_checked_thunk, spline_param_at_distance_checked_entry, st0);

/// `0xA1ED20` spline_closest_point (EDI = spline, EAX = &point, ESI = &out vec3; ST0 = t, plain `ret`) and
/// `0xA1EDA0` spline_closest_point_tangent (the same plus a stack argument &out tangent). Spline 0: -1.0.
/// Otherwise t = the f32 XMM0 result of spline_closest_param(spline, point) (`ret 8`), quieted by the x87
/// round trip; spline_eval_position(spline, ESI, t) fills the position and the tangent variant also calls
/// spline_eval_tangent(spline, ECX = out, t). Returns (ST0 bits, the ECX the original leaves: the stack slot
/// that held t, popped into ECX; the entry value on the null path).
unsafe fn spline_closest_point(spline: u32, point: u32, esi: u32, tan_out: Option<u32>, ecx: u32) -> (u32, u32) {
    unsafe {
        if spline == 0 {
            return (rd(SPLINE_MINUS_ONE), ecx);
        }
        let t = quiet32(call_xmm0(SPLINE_CLOSEST_PARAM_ADDR, 0, 0, 0, 0, 0, &[spline, point]));
        call_regs(SPLINE_EVAL_POS_ADDR, spline, 0, 0, esi, 0, &[t]);
        if let Some(out) = tan_out {
            call_regs(SPLINE_EVAL_TAN_ADDR, spline, out, 0, 0, 0, &[t]);
        }
        (t, t)
    }
}

extern "C" fn spline_closest_point_entry(r: &mut Pushad, _: *const u32) -> u32 {
    let p = *r;
    let (bits, ecx) = unsafe {
        let mut ecx = p.ecx;
        let b = shadow_gen(
            SPLINE_CLOSEST,
            &p,
            std::ptr::null(),
            0,
            0,
            Rk::St0,
            0,
            || Some(vec![(p.esi as usize, 12)]),
            || {
                let (b, e) = spline_closest_point(p.edi, p.eax, p.esi, None, p.ecx);
                ecx = e;
                b
            },
        );
        (b, ecx)
    };
    r.ecx = ecx;
    bits
}
thunk4!(spline_closest_point_thunk, spline_closest_point_entry, st0);

extern "C" fn spline_closest_point_tangent_entry(r: &mut Pushad, args: *const u32) -> u32 {
    let p = *r;
    let out = unsafe { *args };
    let (bits, ecx) = unsafe {
        let mut ecx = p.ecx;
        let b = shadow_gen(
            SPLINE_CLOSEST_TAN,
            &p,
            args,
            1,
            0,
            Rk::St0,
            0,
            || Some(vec![(p.esi as usize, 12), (out as usize, 12)]),
            || {
                let (b, e) = spline_closest_point(p.edi, p.eax, p.esi, Some(out), p.ecx);
                ecx = e;
                b
            },
        );
        (b, ecx)
    };
    r.ecx = ecx;
    bits
}
thunk4!(spline_closest_point_tangent_thunk, spline_closest_point_tangent_entry, st0);

/// `0xA1F430` spline_curvature (ESI = spline, stack f32 t; ST0, plain `ret`). Spline 0: -1.0. Otherwise the
/// first derivative T = spline_eval_tangent(spline, t) and the second A = spline_eval_second_derivative(spline, t)
/// are taken, the y components are replaced by 0.0 (the original multiplies by a literal zero, so a NaN or
/// infinity there still gives NaN): `tl = sqrtf(f32((Tx*Tx + 0) + Tz*Tz))`, the cross product
/// `c = (Az*0 - Tz*0, Tz*Ax - Az*Tx, Tx*0 - Ax*0)` rounded to f32 per component, and the result is
/// `f32(sqrtf(f32((cx*cx + cy*cy) + cz*cz)) / (tl*tl*tl))`, the cube rounded stepwise at 53 bits.
unsafe fn spline_curvature(spline: u32, t: f32) -> f32 {
    unsafe {
        if spline == 0 {
            return rf(SPLINE_MINUS_ONE);
        }
        let mut tv = [0u32; 3];
        let mut av = [0u32; 3];
        call_regs(SPLINE_EVAL_TAN_ADDR, spline, tv.as_mut_ptr() as u32, 0, 0, 0, &[t.to_bits()]);
        call_regs(SPLINE_EVAL_2ND_ADDR, 0, spline, av.as_mut_ptr() as u32, 0, 0, &[t.to_bits()]);
        let (tx, tz) = (f32::from_bits(tv[0]) as f64, f32::from_bits(tv[2]) as f64);
        let (ax, az) = (f32::from_bits(av[0]) as f64, f32::from_bits(av[2]) as f64);
        let h = ((tx * tx + 0.0) + tz * tz) as f32;
        let tl = call_st0(SQRTF_ADDR, 0, 0, 0, 0, 0, &[h.to_bits()]) as f32;
        let cx = ((az * 0.0) - (tz * 0.0)) as f32;
        let cy = ((tz * ax) - (az * tx)) as f32;
        let cz = ((tx * 0.0) - (ax * 0.0)) as f32;
        let s = ((cx as f64 * cx as f64 + cy as f64 * cy as f64) + cz as f64 * cz as f64) as f32;
        let cl = call_st0(SQRTF_ADDR, 0, 0, 0, 0, 0, &[s.to_bits()]);
        let tl = tl as f64;
        (cl / (tl * tl * tl)) as f32
    }
}

extern "C" fn spline_curvature_entry(r: &mut Pushad, args: *const u32) -> u32 {
    let p = *r;
    unsafe {
        shadow_gen(SPLINE_CURVATURE, &p, args, 1, 0, Rk::St0, 0, || Some(vec![]), || {
            spline_curvature(p.esi, f32::from_bits(*args)).to_bits()
        })
    }
}
thunk4!(spline_curvature_thunk, spline_curvature_entry, st0);

// --- navmesh triangles: 0xA0FDA0 point inside, 0xA04470 height, 0xA04180 closest point, 0xA040F0 project ----------

const TRI_BOUNDS_ADDR: usize = 0x0050_1850; // ECX = &min (x, z), EDX = &max (x, z), stack tri; cdecl
const TRI_EDGE_SIDE_ADDR: usize = 0x00A0_F3D0; // ESI = tri, EAX = edge, EDI = &point xz -> EAX 0 / 1 / 2
const TRI_POINT_INSIDE_ADDR: usize = 0x00A0_FDA0; // ECX = tri, EAX = &point xz -> AL
const TRI_HEIGHT_ADDR: usize = 0x00A0_4470; // ECX = tri, stack &vec3
const TRI_CLOSEST_ADDR: usize = 0x00A0_4180; // EAX = &point xz, stack (&out xz, tri)
const TRI_CENTROID_ADDR: usize = 0x00A0_FE30; // EDX = tri, ESI = &out vec3
const SEGMENT_CLOSEST_XZ_ADDR: usize = 0x00BE_6C50; // ECX = &a (x, z), EDX = &b, EDI = &p, ESI = &out (x, z)
const VEC2_NORMALIZE_ADDR: usize = 0x00BE_63E0; // ESI = &v (x, z), normalizes in place, ST0 = length
const PLANE_NORMAL_ADDR: usize = 0x00BD_ECB0; // EAX = v2, ECX = v1, ESI = &out, stack v0
const VEC3_NORMALIZE_ADDR: usize = 0x00BD_DFF0; // ESI = &v, normalizes in place
const TRI_DEFAULT_XZ: usize = 0x0252_A6DC; // two dwords: the result for a null triangle
const TRI_DEFAULT_VEC3: usize = 0x0252_A6D0;
const TRI_PLANE_K: usize = 0x00E5_C180; // f64 -1.0
const TRI_NUDGE_STEP: usize = 0x00E5_C4F0; // f64 0.01f
const TRI_CENTROID_EPS: usize = 0x00DD_32C0; // f32 (0.0 in this build)

/// `0xA0FDA0` nav_tri_point_inside_xz (ECX = tri, EAX = &point (x, z) -> AL). The bounding box comes from
/// 0x501850; the point is outside (0) when `min.x > x`, `min.z > z`, `max.x < x` or `max.z < z` (ordered
/// compares: NaN passes), then every edge e = 0..2 must give nav_tri_edge_side_xz(tri, e, point) == 2.
unsafe fn nav_tri_point_inside_xz(tri: u32, pt: u32) -> u8 {
    unsafe {
        let mut b = [0u32; 4];
        let bp = b.as_mut_ptr() as u32;
        call_regs(TRI_BOUNDS_ADDR, 0, bp, bp + 8, 0, 0, &[tri]);
        let px = rf(pt as usize);
        let (minx, minz, maxx, maxz) = (f32::from_bits(b[0]), f32::from_bits(b[1]), f32::from_bits(b[2]), f32::from_bits(b[3]));
        if minx > px {
            return 0;
        }
        let pz = rf(pt as usize + 4);
        if minz > pz || maxx < px || maxz < pz {
            return 0;
        }
        for e in 0..3 {
            if call_regs(TRI_EDGE_SIDE_ADDR, e, 0, 0, tri, pt, &[]) != 2 {
                return 0;
            }
        }
        1
    }
}

extern "C" fn nav_tri_point_inside_entry(r: &mut Pushad, _: *const u32) -> u32 {
    let p = *r;
    unsafe {
        // the bounds callee writes only locals; nothing in memory for the shadow to compare
        let al = shadow_gen(TRI_POINT_INSIDE, &p, std::ptr::null(), 0, 0, Rk::Eax, 0xFF, || Some(vec![]), || {
            nav_tri_point_inside_xz(p.ecx, p.eax) as u32
        });
        r.eax = (p.eax & !0xFF) | (al & 0xFF);
        r.eax
    }
}
thunk4!(nav_tri_point_inside_thunk, nav_tri_point_inside_entry, eax);

/// `0xA04470` nav_tri_height_at (ECX = tri (3 vertex pointers), stack &vec3 point; x, z read, y written; cdecl).
/// n = normalize(plane_normal(v0, v1, v2)) through the two game helpers, `d = f32(ny*v0y + nx*v0x + nz*v0z)`
/// (summed in that order at 53 bits; the original leaves d in the argument slot, written back through `arg`),
/// `t = f32(d * -1.0)`, and `point.y = f32(-((nz*pz + nx*px + t) / ny))`.
unsafe fn nav_tri_height_at(tri: u32, pt: u32, arg: *mut u32, p: &Pushad, g: &mut Regs) {
    unsafe {
        let (v0, v1, v2) = (rd(tri as usize), rd(tri as usize + 4), rd(tri as usize + 8));
        let mut n = [0u32; 3];
        let np = n.as_mut_ptr() as u32;
        // The original's registers at the two calls (EBX = point, EDI = v0); the callees' outputs
        // (EAX / ECX / EDX) are what it returns with.
        *g = Regs { eax: v2, ecx: v1, edx: p.edx, ebx: pt, esi: np, edi: v0, ebp: p.ebp };
        call_full(PLANE_NORMAL_ADDR, g, v0, false);
        g.esi = np;
        call_full(VEC3_NORMALIZE_ADDR, g, 0, false);
        let (nx, ny, nz) = (f32::from_bits(n[0]) as f64, f32::from_bits(n[1]) as f64, f32::from_bits(n[2]) as f64);
        let (ax, ay, az) = (rf(v0 as usize) as f64, rf(v0 as usize + 4) as f64, rf(v0 as usize + 8) as f64);
        let p3 = (ny * ay + nx * ax) + az * nz;
        let d = p3 as f32;
        *arg = d.to_bits();
        let t = (d as f64 * rd_f64(TRI_PLANE_K)) as f32;
        let (px, pz) = (rf(pt as usize) as f64, rf(pt as usize + 8) as f64);
        let s1 = nz * pz + nx * px;
        let s2 = s1 + t as f64;
        wf(pt as usize + 4, (-(s2 / ny)) as f32);
    }
}

extern "C" fn nav_tri_height_at_entry(r: &mut Pushad, args: *const u32) -> u32 {
    let p = *r;
    unsafe {
        let pt = *args;
        let mut g = Regs::of(&p);
        let res = shadow_gen(TRI_HEIGHT, &p, args, 1, 0, Rk::None, 0, || Some(vec![(pt as usize + 4, 4)]), || {
            nav_tri_height_at(p.ecx, pt, args as *mut u32, &p, &mut g);
            0
        });
        r.eax = g.eax;
        r.ecx = g.ecx;
        r.edx = g.edx;
        res
    }
}
thunk4!(nav_tri_height_at_thunk, nav_tri_height_at_entry, eax);

/// A coordinate copied through the x87 (`fld dword` / `fstp dword`): a signalling NaN comes out quiet.
fn xq(bits: u32) -> u32 {
    quiet32(bits)
}

/// `0xA04180` nav_tri_closest_point_xz (EAX = &point (x, z), stack (&out xz, tri vertex pointers); cdecl, no
/// value). A null tri gives the two dwords at 0x252A6DC. Otherwise every edge e = 0..2 whose
/// nav_tri_edge_side_xz is exactly 1 (point outside that edge) projects the point on the edge with 0xBE6C50;
/// the nearest such projection (squared distance `f32(dz*dz + dx*dx)`, replaced when `best > d2`, or while
/// `best < 0`, which is its initial -1.0) is kept. No outside edge: the point itself. If the nearest
/// projection is inside the triangle (0xA0FDA0) it is the result. Otherwise it is nudged toward the centroid:
/// u = f32(centroid - best) per axis; `f32(uz*uz + ux*ux) <= [0xDD32C0]` (or NaN) returns the centroid,
/// else u is normalized (0xBE63E0, ST0 = its length) and best + u * s is tried for s = 0.01, 0.02, ... (each
/// step `f32(s + 0.01)`) until it is inside the triangle (result) or `length < s` (the centroid).
unsafe fn nav_tri_closest_point_xz(inp: u32, out: u32, tri: u32) {
    unsafe {
        if tri == 0 {
            wd(out as usize, rd(TRI_DEFAULT_XZ));
            wd(out as usize + 4, rd(TRI_DEFAULT_XZ + 4));
            return;
        }
        let (ix, iz) = (rf(inp as usize), rf(inp as usize + 4));
        let mut best_d = f32::from_bits(rd(SPLINE_MINUS_ONE));
        let mut best_idx: i32 = -1;
        let mut best = [0u32; 2];
        for i in 0..3u32 {
            if call_regs(TRI_EDGE_SIDE_ADDR, i, 0, 0, tri, inp, &[]) != 1 {
                continue;
            }
            let a = rd(tri as usize + 4 * i as usize) as usize;
            let b = rd(tri as usize + 4 * ((i as usize + 1) % 3)) as usize;
            let p0 = [xq(rd(a)), xq(rd(a + 8))];
            let p1 = [xq(rd(b)), xq(rd(b + 8))];
            let mut seg = [0u32; 2];
            call_regs(SEGMENT_CLOSEST_XZ_ADDR, 0, p0.as_ptr() as u32, p1.as_ptr() as u32, seg.as_mut_ptr() as u32, inp, &[]);
            let dx = (f32::from_bits(seg[0]) as f64 - ix as f64) as f32;
            let dz = (f32::from_bits(seg[1]) as f64 - iz as f64) as f32;
            let d2 = (dz as f64 * dz as f64 + dx as f64 * dx as f64) as f32;
            if best_d > d2 || 0.0 > best_d {
                best_d = d2;
                best_idx = i as i32;
                best = seg;
            }
        }
        if best_idx < 0 {
            wd(out as usize + 4, rd(inp as usize + 4));
            wd(out as usize, rd(inp as usize));
            return;
        }
        if call_regs(TRI_POINT_INSIDE_ADDR, best.as_ptr() as u32, tri, 0, 0, 0, &[]) & 0xFF != 0 {
            wd(out as usize, best[0]);
            wd(out as usize + 4, best[1]);
            return;
        }
        let mut cen = [0u32; 3];
        call_regs(TRI_CENTROID_ADDR, 0, 0, tri, cen.as_mut_ptr() as u32, 0, &[]);
        let cpair = [xq(cen[0]), xq(cen[2])];
        let (bx, bz) = (f32::from_bits(best[0]), f32::from_bits(best[1]));
        let mut u = [
            ((f32::from_bits(cpair[0]) as f64 - bx as f64) as f32).to_bits(),
            ((f32::from_bits(cpair[1]) as f64 - bz as f64) as f32).to_bits(),
        ];
        let d2 = ((f32::from_bits(u[1]) as f64) * (f32::from_bits(u[1]) as f64) + (f32::from_bits(u[0]) as f64) * (f32::from_bits(u[0]) as f64)) as f32;
        if !(d2 as f64 > f32::from_bits(rd(TRI_CENTROID_EPS)) as f64) {
            wd(out as usize, cpair[0]);
            wd(out as usize + 4, cpair[1]);
            return;
        }
        let len = call_st0(VEC2_NORMALIZE_ADDR, 0, 0, 0, u.as_mut_ptr() as u32, 0, &[]) as f32;
        let mut s = 0.0f32;
        loop {
            s = (s as f64 + rd_f64(TRI_NUDGE_STEP)) as f32;
            if len < s {
                wd(out as usize, cpair[0]);
                wd(out as usize + 4, cpair[1]);
                return;
            }
            let (ux, uz) = (f32::from_bits(u[0]) as f64, f32::from_bits(u[1]) as f64);
            let sx = (ux * s as f64) as f32;
            let sz = (s as f64 * uz) as f32;
            let nx = (sx as f64 + bx as f64) as f32;
            let nz = (sz as f64 + bz as f64) as f32;
            let p = [nx.to_bits(), nz.to_bits()];
            if call_regs(TRI_POINT_INSIDE_ADDR, p.as_ptr() as u32, tri, 0, 0, 0, &[]) & 0xFF != 0 {
                wd(out as usize, p[0]);
                wd(out as usize + 4, p[1]);
                return;
            }
        }
    }
}

extern "C" fn nav_tri_closest_point_entry(r: &mut Pushad, args: *const u32) -> u32 {
    let p = *r;
    unsafe {
        let (out, tri) = (*args, *args.add(1));
        shadow_gen(TRI_CLOSEST, &p, args, 2, 0, Rk::None, 0, || Some(vec![(out as usize, 8)]), || {
            nav_tri_closest_point_xz(p.eax, out, tri);
            0
        })
    }
}
thunk4!(nav_tri_closest_point_thunk, nav_tri_closest_point_entry, eax);

/// `0xA040F0` nav_cell_project_point (EAX = &in vec3, EDI = cell (tri vertex pointers), ESI = &out vec3 ->
/// EAX = ESI). A null cell gives the default vec3 at 0x252A6D0 (each dword copied through the x87). Otherwise
/// the (x, z) of the input go through nav_tri_closest_point_xz and the vec3 (x', 0.0, z') through
/// nav_tri_height_at (which fills y); the output is that vec3, each component copied through the x87.
unsafe fn nav_cell_project_point(inp: u32, cell: u32, out: u32) {
    unsafe {
        if cell == 0 {
            for k in 0..3 {
                wd(out as usize + 4 * k, xq(rd(TRI_DEFAULT_VEC3 + 4 * k)));
            }
            return;
        }
        let xz_in = [xq(rd(inp as usize)), xq(rd(inp as usize + 8))];
        let mut xz_out = [0u32; 2];
        call_regs(TRI_CLOSEST_ADDR, xz_in.as_ptr() as u32, 0, 0, 0, 0, &[xz_out.as_mut_ptr() as u32, cell]);
        let mut v = [xq(xz_out[0]), 0.0f32.to_bits(), xq(xz_out[1])];
        call_regs(TRI_HEIGHT_ADDR, 0, cell, 0, 0, 0, &[v.as_mut_ptr() as u32]);
        wd(out as usize, xq(v[0]));
        wd(out as usize + 4, xq(v[1]));
        wd(out as usize + 8, xq(v[2]));
    }
}

extern "C" fn nav_cell_project_point_entry(r: &mut Pushad, _: *const u32) -> u32 {
    let p = *r;
    unsafe {
        let e = shadow_gen(CELL_PROJECT, &p, std::ptr::null(), 0, 0, Rk::Eax, 0, || Some(vec![(p.esi as usize, 12)]), || {
            nav_cell_project_point(p.eax, p.edi, p.esi);
            p.esi
        });
        r.eax = p.esi;
        e
    }
}
thunk4!(nav_cell_project_point_thunk, nav_cell_project_point_entry, eax);
// @@R4_CODE_END

// --- original bodies (tools/body_bytes.py; nav_link_flags_to_mask cut at its ret) -------------------

const NODE_REF_TO_CELL_BODY: [u8; 118] = [
    0x83, 0xF8, 0xFF, 0x74, 0x6E, 0x8B, 0xD0, 0x8B, 0xC8, 0xC1, 0xEA, 0x13, 0xC1, 0xE9, 0x14, 0x83,
    0xE2, 0x01, 0x25, 0xFF, 0xFF, 0x07, 0x00, 0x81, 0xF9, 0xFF, 0xFF, 0x00, 0x00, 0x74, 0x54, 0x81,
    0xF9, 0x66, 0x08, 0x00, 0x00, 0x73, 0x4C, 0x8B, 0x0C, 0x8D, 0xE8, 0xAA, 0xF7, 0x00, 0x85, 0xC9,
    0x74, 0x41, 0xF6, 0x41, 0x1C, 0x03, 0x75, 0x3B, 0x85, 0xD2, 0x53, 0x74, 0x06, 0x83, 0x79, 0x7C,
    0x00, 0xEB, 0x04, 0x83, 0x79, 0x6C, 0x00, 0x0F, 0x9F, 0xC3, 0x84, 0xDB, 0x5B, 0x74, 0x24, 0x85,
    0xD2, 0x74, 0x10, 0x8B, 0x89, 0x48, 0x02, 0x00, 0x00, 0x8D, 0x04, 0x40, 0xC1, 0xE0, 0x04, 0x03,
    0x41, 0x14, 0xC3, 0x8B, 0x89, 0x40, 0x02, 0x00, 0x00, 0x8D, 0x04, 0x40, 0xC1, 0xE0, 0x04, 0x03,
    0x41, 0x14, 0xC3, 0x33, 0xC0, 0xC3,
];
const CELL_CHUNK_RECORD_BODY: [u8; 29] = [
    0x0F, 0xB7, 0x40, 0x2C, 0x3D, 0xFF, 0xFF, 0x00, 0x00, 0x75, 0x03, 0x33, 0xC0, 0xC3, 0x3D, 0x66,
    0x08, 0x00, 0x00, 0x73, 0xF6, 0x8B, 0x04, 0x85, 0xE8, 0xAA, 0xF7, 0x00, 0xC3,
];
const LINK_FLAGS_TO_MASK_BODY: [u8; 32] = [
    0x8A, 0x0A, 0x33, 0xC0, 0xF6, 0xC1, 0x08, 0x74, 0x05, 0xB8, 0x02, 0x00, 0x00, 0x00, 0xF6, 0xC1,
    0x10, 0x74, 0x03, 0x83, 0xC8, 0x01, 0xF6, 0x42, 0x01, 0x01, 0x74, 0x03, 0x83, 0xC8, 0x04, 0xC3,
];
const ROUTE_CURRENT_ENTRY_BODY: [u8; 27] = [
    0x8A, 0x51, 0x3C, 0x84, 0xD2, 0x75, 0x03, 0x33, 0xC0, 0xC3, 0x8A, 0x41, 0x24, 0x3A, 0xC2, 0x73,
    0xF6, 0x0F, 0xB6, 0xC0, 0x8D, 0x04, 0x40, 0x8D, 0x04, 0x81, 0xC3,
];
const ORDER_IN_0_1_3_BODY: [u8; 26] = [
    0x8B, 0x80, 0x54, 0x85, 0x00, 0x00, 0x85, 0xC0, 0x7C, 0x0D, 0x83, 0xF8, 0x01, 0x7E, 0x05, 0x83,
    0xF8, 0x03, 0x75, 0x03, 0xB0, 0x01, 0xC3, 0x32, 0xC0, 0xC3,
];
const SCRATCH_RECORD_BODY: [u8; 29] = [
    0x8B, 0x48, 0x20, 0x3B, 0x0D, 0xBC, 0x60, 0xE1, 0x02, 0x75, 0x0F, 0x0F, 0xB7, 0x40, 0x1E, 0x8D,
    0x04, 0x40, 0x8D, 0x04, 0xC5, 0xC4, 0x60, 0xE1, 0x02, 0xC3, 0x33, 0xC0, 0xC3,
];
const QUERY_MASK_BODY: [u8; 49] = [
    0x85, 0xC0, 0x75, 0x05, 0x83, 0xC8, 0xFF, 0xEB, 0x0C, 0x8B, 0x80, 0xE4, 0x84, 0x00, 0x00, 0x8B,
    0x80, 0x9C, 0x00, 0x00, 0x00, 0x83, 0xE8, 0x02, 0x74, 0x11, 0x83, 0xE8, 0x02, 0x74, 0x06, 0xB8,
    0x00, 0x04, 0x00, 0x00, 0xC3, 0xB8, 0x00, 0x00, 0x04, 0x00, 0xC3, 0xB8, 0x00, 0x00, 0x20, 0x00,
    0xC3,
];
const LANE_BY_INDEX_BODY: [u8; 31] = [
    0x85, 0xC0, 0x7C, 0x18, 0x8B, 0x0D, 0x64, 0x5B, 0x22, 0x02, 0x3B, 0x01, 0x7D, 0x0E, 0x8B, 0xD0,
    0xC1, 0xE2, 0x04, 0x2B, 0xD0, 0x8B, 0x41, 0x04, 0x8D, 0x04, 0x90, 0xC3, 0x33, 0xC0, 0xC3,
];
const LANE_INDEX_BODY: [u8; 59] = [
    0x51, 0x85, 0xC0, 0x75, 0x05, 0x83, 0xC8, 0xFF, 0x59, 0xC3, 0x8B, 0x48, 0x10, 0xC1, 0xE9, 0x13,
    0xF6, 0xD1, 0x80, 0xE1, 0x01, 0x74, 0xEE, 0x8B, 0x0D, 0x64, 0x5B, 0x22, 0x02, 0x85, 0xC9, 0x74,
    0xE4, 0x2B, 0x41, 0x04, 0x8B, 0xC8, 0xB8, 0x89, 0x88, 0x88, 0x88, 0xF7, 0xE9, 0x03, 0xD1, 0xC1,
    0xFA, 0x05, 0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x59, 0xC3,
];
const LANE_FILTER_BODY: [u8; 22] = [
    0x51, 0x85, 0xC0, 0x74, 0x0D, 0x8B, 0x48, 0x10, 0xC1, 0xE9, 0x13, 0xF6, 0xD1, 0x80, 0xE1, 0x01,
    0x75, 0x02, 0x33, 0xC0, 0x59, 0xC3,
];
const ROUTE_TOTAL_LENGTH_BODY: [u8; 41] = [
    0x51, 0x85, 0xC9, 0xD9, 0xEE, 0xD9, 0x1C, 0x24, 0x8B, 0xC1, 0x74, 0x18, 0x8D, 0x64, 0x24, 0x00,
    0xD9, 0x40, 0x14, 0x8B, 0x40, 0x1C, 0x3B, 0xC1, 0xD8, 0x04, 0x24, 0xD9, 0x1C, 0x24, 0x74, 0x04,
    0x85, 0xC0, 0x75, 0xEC, 0xD9, 0x04, 0x24, 0x59, 0xC3,
];
const HAS_LINK_FLAG2_BODY: [u8; 97] = [
    0x56, 0x57, 0x0F, 0xB6, 0x78, 0x1C, 0x33, 0xD2, 0x85, 0xFF, 0x7E, 0x4B, 0x8B, 0x70, 0x18, 0x90,
    0x8B, 0x06, 0x85, 0xC0, 0x74, 0x37, 0x8B, 0xC8, 0x0F, 0xB7, 0xC0, 0xC1, 0xE9, 0x10, 0x83, 0xE8,
    0x01, 0x81, 0xF9, 0xFF, 0xFF, 0x00, 0x00, 0x74, 0x24, 0x81, 0xF9, 0x66, 0x08, 0x00, 0x00, 0x73,
    0x1C, 0x8B, 0x0C, 0x8D, 0xE8, 0xAA, 0xF7, 0x00, 0x85, 0xC9, 0x74, 0x11, 0xC1, 0xE0, 0x05, 0x03,
    0x81, 0x50, 0x01, 0x00, 0x00, 0x74, 0x06, 0xF6, 0x40, 0x18, 0x02, 0x75, 0x0F, 0x83, 0xC2, 0x01,
    0x83, 0xC6, 0x04, 0x3B, 0xD7, 0x7C, 0xB9, 0x5F, 0x32, 0xC0, 0x5E, 0xC3, 0x5F, 0xB0, 0x01, 0x5E,
    0xC3,
];
const CELL_WALKABLE_BODY: [u8; 28] = [
    0x8A, 0x48, 0x1D, 0xF6, 0xC1, 0x10, 0x74, 0x03, 0x32, 0xC0, 0xC3, 0xF6, 0xC1, 0x02, 0x74, 0x09,
    0xE8, 0x5B, 0x0A, 0x00, 0x00, 0x84, 0xC0, 0x74, 0xEF, 0xB0, 0x01, 0xC3,
];
const CELL_TO_NODE_REF_BODY: [u8; 106] = [
    0x83, 0xEC, 0x0C, 0x85, 0xC0, 0x75, 0x07, 0x83, 0xC8, 0xFF, 0x83, 0xC4, 0x0C, 0xC3, 0x66, 0x81,
    0x78, 0x2C, 0xFF, 0xFF, 0xC7, 0x04, 0x24, 0xFF, 0x0F, 0x00, 0x00, 0xC7, 0x44, 0x24, 0x04, 0x01,
    0x00, 0x00, 0x00, 0xC7, 0x44, 0x24, 0x08, 0xFF, 0xFF, 0x07, 0x00, 0x74, 0xDA, 0x57, 0x8D, 0x4C,
    0x24, 0x08, 0x51, 0x8D, 0x54, 0x24, 0x08, 0x52, 0x8D, 0x7C, 0x24, 0x14, 0xE8, 0x7F, 0xD9, 0xFF,
    0xFF, 0x83, 0xC4, 0x08, 0x84, 0xC0, 0x5F, 0x74, 0xBE, 0x8B, 0x4C, 0x24, 0x04, 0x8B, 0x44, 0x24,
    0x08, 0x8B, 0x14, 0x24, 0x83, 0xE1, 0x01, 0xC1, 0xE1, 0x13, 0x25, 0xFF, 0xFF, 0x07, 0x00, 0xC1,
    0xE2, 0x14, 0x0B, 0xC1, 0x0B, 0xC2, 0x83, 0xC4, 0x0C, 0xC3,
];
const SET_SPEED_BODY: [u8; 63] = [
    0x51, 0xD9, 0x44, 0x24, 0x08, 0x57, 0xDC, 0x1D, 0xD8, 0xC0, 0xE5, 0x00, 0x8B, 0xF8, 0xDF, 0xE0,
    0xF6, 0xC4, 0x05, 0x7B, 0x0A, 0xD9, 0x05, 0x30, 0x80, 0xE9, 0x00, 0xD9, 0x5C, 0x24, 0x0C, 0xD9,
    0x44, 0x24, 0x0C, 0xC0, 0xE1, 0x04, 0x32, 0x4F, 0x16, 0xD9, 0x9F, 0x88, 0x00, 0x00, 0x00, 0x6A,
    0x01, 0x80, 0xE1, 0x10, 0x30, 0x4F, 0x16, 0xE8, 0x74, 0x43, 0x00, 0x00, 0x5F, 0x59, 0xC3,
];
const CLEAR_SPEED_BODY: [u8; 24] = [
    0xD9, 0xEE, 0x57, 0x8B, 0xF8, 0xD9, 0x9F, 0x88, 0x00, 0x00, 0x00, 0x80, 0x67, 0x16, 0xEF, 0x6A,
    0x00, 0xE8, 0x5A, 0x43, 0x00, 0x00, 0x5F, 0xC3,
];
const ROUTE_CLEAR_BODY: [u8; 59] = [
    0x85, 0xF6, 0x74, 0x36, 0x57, 0x33, 0xFF, 0x80, 0x7E, 0x3C, 0x00, 0x76, 0x20, 0x55, 0x8D, 0x6E,
    0x04, 0xF6, 0x45, 0x04, 0x04, 0x74, 0x07, 0x8B, 0xC5, 0xE8, 0xB2, 0x8D, 0xFF, 0xFF, 0x0F, 0xB6,
    0x46, 0x3C, 0x83, 0xC7, 0x01, 0x83, 0xC5, 0x0C, 0x3B, 0xF8, 0x7C, 0xE5, 0x5D, 0xC6, 0x46, 0x3C,
    0x00, 0xC6, 0x46, 0x24, 0x00, 0xC6, 0x46, 0x30, 0x00, 0x5F, 0xC3,
];

const PAIR_MARK_BODY: [u8; 23] = [
    0x8A, 0x42, 0x1D, 0xA8, 0x20, 0x75, 0x0F, 0xF6, 0x41, 0x1D, 0x20, 0x75, 0x09, 0x0C, 0x20, 0x88,
    0x42, 0x1D, 0x80, 0x49, 0x1D, 0x20, 0xC3,
];
const PATH_RECYCLE_BODY: [u8; 107] = [
    0x39, 0x02, 0x75, 0x1D, 0x8B, 0x08, 0x3B, 0xC8, 0x75, 0x15, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00,
    0xC7, 0x40, 0x04, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x02, 0x00, 0x00, 0x00, 0x00, 0xEB, 0x26, 0x89,
    0x0A, 0x8B, 0x48, 0x04, 0x85, 0xC9, 0x74, 0x04, 0x8B, 0x10, 0x89, 0x11, 0x8B, 0x08, 0x85, 0xC9,
    0x74, 0x06, 0x8B, 0x50, 0x04, 0x89, 0x51, 0x04, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x40,
    0x04, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x0D, 0x9C, 0xC1, 0x1F, 0x02, 0x85, 0xC9, 0x75, 0x0B, 0x89,
    0x00, 0x89, 0x40, 0x04, 0xA3, 0x9C, 0xC1, 0x1F, 0x02, 0xC3, 0x8B, 0x51, 0x04, 0x89, 0x50, 0x04,
    0x89, 0x08, 0x8B, 0x51, 0x04, 0x89, 0x02, 0x89, 0x41, 0x04, 0xC3,
];
const ROAD_RECYCLE_BODY: [u8; 107] = [
    0x39, 0x02, 0x75, 0x1D, 0x8B, 0x08, 0x3B, 0xC8, 0x75, 0x15, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00,
    0xC7, 0x40, 0x04, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x02, 0x00, 0x00, 0x00, 0x00, 0xEB, 0x26, 0x89,
    0x0A, 0x8B, 0x48, 0x04, 0x85, 0xC9, 0x74, 0x04, 0x8B, 0x10, 0x89, 0x11, 0x8B, 0x08, 0x85, 0xC9,
    0x74, 0x06, 0x8B, 0x50, 0x04, 0x89, 0x51, 0x04, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x40,
    0x04, 0x00, 0x00, 0x00, 0x00, 0x8B, 0x0D, 0x7C, 0x9C, 0x2A, 0x02, 0x85, 0xC9, 0x75, 0x0B, 0x89,
    0x00, 0x89, 0x40, 0x04, 0xA3, 0x7C, 0x9C, 0x2A, 0x02, 0xC3, 0x8B, 0x51, 0x04, 0x89, 0x50, 0x04,
    0x89, 0x08, 0x8B, 0x51, 0x04, 0x89, 0x02, 0x89, 0x41, 0x04, 0xC3,
];
const PATH_FREE_ALL_BODY: [u8; 32] = [
    0x8B, 0x07, 0x56, 0x85, 0xC0, 0x74, 0x17, 0x8B, 0x08, 0x8B, 0xF1, 0x2B, 0x37, 0x8B, 0xD7, 0xF7,
    0xDE, 0x1B, 0xF6, 0x23, 0xF1, 0xE8, 0x06, 0x00, 0x00, 0x00, 0x8B, 0xC6, 0xEB, 0xE5, 0x5E, 0xC3,
];
const RECORD_FREE_BODY: [u8; 160] = [
    0x56, 0x8B, 0xF1, 0x81, 0xEE, 0xD0, 0x00, 0xE4, 0x02, 0x0F, 0x88, 0x8F, 0x00, 0x00, 0x00, 0x81,
    0xFE, 0x00, 0x68, 0x00, 0x00, 0x0F, 0x83, 0x83, 0x00, 0x00, 0x00, 0xB8, 0x4F, 0xEC, 0xC4, 0x4E,
    0xF7, 0xE6, 0xC1, 0xEA, 0x04, 0x6B, 0xD2, 0x34, 0x2B, 0xF2, 0x75, 0x72, 0xF6, 0x41, 0x30, 0x20,
    0x74, 0x6C, 0x39, 0x0F, 0x75, 0x15, 0x8B, 0x41, 0x1C, 0x3B, 0xC1, 0x75, 0x0C, 0x33, 0xD2, 0x89,
    0x51, 0x1C, 0x89, 0x51, 0x20, 0x89, 0x17, 0xEB, 0x24, 0x89, 0x07, 0x8B, 0x41, 0x20, 0x33, 0xD2,
    0x3B, 0xC2, 0x74, 0x06, 0x8B, 0x71, 0x1C, 0x89, 0x70, 0x1C, 0x8B, 0x41, 0x1C, 0x3B, 0xC2, 0x74,
    0x06, 0x8B, 0x71, 0x20, 0x89, 0x70, 0x20, 0x89, 0x51, 0x1C, 0x89, 0x51, 0x20, 0xA1, 0xB8, 0x3A,
    0x20, 0x02, 0x3B, 0xC2, 0x75, 0x12, 0x80, 0x61, 0x30, 0xDF, 0x89, 0x49, 0x1C, 0x89, 0x49, 0x20,
    0x89, 0x0D, 0xB8, 0x3A, 0x20, 0x02, 0x5E, 0xC3, 0x8B, 0x50, 0x20, 0x89, 0x51, 0x20, 0x89, 0x41,
    0x1C, 0x8B, 0x50, 0x20, 0x89, 0x4A, 0x1C, 0x89, 0x48, 0x20, 0x80, 0x61, 0x30, 0xDF, 0x5E, 0xC3,
];
const LIST_FREE_BODY: [u8; 90] = [
    0x57, 0x8B, 0xF8, 0x85, 0xFF, 0x74, 0x37, 0x8B, 0x0F, 0x85, 0xC9, 0x74, 0x31, 0x56, 0x8B, 0xF1,
    0x81, 0xEE, 0xD0, 0x00, 0xE4, 0x02, 0x78, 0x1F, 0x81, 0xFE, 0x00, 0x68, 0x00, 0x00, 0x73, 0x17,
    0xB8, 0x4F, 0xEC, 0xC4, 0x4E, 0xF7, 0xE6, 0xC1, 0xEA, 0x04, 0x6B, 0xD2, 0x34, 0x2B, 0xF2, 0x75,
    0x06, 0xF6, 0x41, 0x30, 0x20, 0x75, 0x09, 0xC7, 0x07, 0x00, 0x00, 0x00, 0x00, 0x5E, 0x5F, 0xC3,
    0x85, 0xC9, 0x74, 0xF9, 0x8B, 0x41, 0x1C, 0x8B, 0xF0, 0x2B, 0x37, 0xF7, 0xDE, 0x1B, 0xF6, 0x23,
    0xF0, 0xE8, 0x0A, 0xFF, 0xFF, 0xFF, 0x8B, 0xCE, 0xEB, 0xE6,
];

const CLAIM_ALLOC_BODY: [u8; 155] = [
    0x56, 0x66, 0x8B, 0x35, 0x4C, 0x7B, 0xE8, 0x00, 0x66, 0x81, 0xFE, 0xFF, 0xFF, 0x75, 0x04, 0x33,
    0xC0, 0x5E, 0xC3, 0x0F, 0xB7, 0xC6, 0x8D, 0x0C, 0x40, 0x8D, 0x0C, 0x8D, 0x10, 0xE4, 0x23, 0x02,
    0x85, 0xC9, 0x74, 0x73, 0x8B, 0xD1, 0x81, 0xEA, 0x10, 0xE4, 0x23, 0x02, 0xB8, 0xAB, 0xAA, 0xAA,
    0x2A, 0xF7, 0xEA, 0xD1, 0xFA, 0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x66, 0x3B, 0xF0, 0x75,
    0x27, 0x0F, 0xB7, 0x11, 0x66, 0x3B, 0xD0, 0x75, 0x18, 0x66, 0xC7, 0x05, 0x4C, 0x7B, 0xE8, 0x00,
    0xFF, 0xFF, 0x66, 0xC7, 0x41, 0x02, 0xFF, 0xFF, 0x66, 0xC7, 0x01, 0xFF, 0xFF, 0x8B, 0xC1, 0x5E,
    0xC3, 0x66, 0x89, 0x15, 0x4C, 0x7B, 0xE8, 0x00, 0x0F, 0xB7, 0x41, 0x02, 0x0F, 0xB7, 0x11, 0x8D,
    0x04, 0x40, 0x66, 0x89, 0x14, 0x85, 0x10, 0xE4, 0x23, 0x02, 0x0F, 0xB7, 0x01, 0x0F, 0xB7, 0x51,
    0x02, 0x8D, 0x04, 0x40, 0x66, 0x89, 0x14, 0x85, 0x12, 0xE4, 0x23, 0x02, 0x66, 0xC7, 0x41, 0x02,
    0xFF, 0xFF, 0x66, 0xC7, 0x01, 0xFF, 0xFF, 0x8B, 0xC1, 0x5E, 0xC3,
];
const CLAIM_FREE_BODY: [u8; 196] = [
    0x56, 0x8B, 0xF0, 0x8B, 0xD1, 0x81, 0xEA, 0x10, 0xE4, 0x23, 0x02, 0xB8, 0xAB, 0xAA, 0xAA, 0x2A,
    0xF7, 0xEA, 0xD1, 0xFA, 0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0xC7, 0x41, 0x04, 0xFF, 0xFF,
    0xFF, 0xFF, 0x66, 0x39, 0x06, 0x75, 0x1D, 0x0F, 0xB7, 0x11, 0x66, 0x3B, 0xD0, 0x75, 0x12, 0x66,
    0xC7, 0x01, 0xFF, 0xFF, 0x66, 0xC7, 0x41, 0x02, 0xFF, 0xFF, 0x66, 0xC7, 0x06, 0xFF, 0xFF, 0xEB,
    0x32, 0x66, 0x89, 0x16, 0x0F, 0xB7, 0x51, 0x02, 0x0F, 0xB7, 0x31, 0x8D, 0x14, 0x52, 0x66, 0x89,
    0x34, 0x95, 0x10, 0xE4, 0x23, 0x02, 0x0F, 0xB7, 0x11, 0x0F, 0xB7, 0x71, 0x02, 0x8D, 0x14, 0x52,
    0x66, 0x89, 0x34, 0x95, 0x12, 0xE4, 0x23, 0x02, 0x66, 0xC7, 0x01, 0xFF, 0xFF, 0x66, 0xC7, 0x41,
    0x02, 0xFF, 0xFF, 0x66, 0x8B, 0x35, 0x4C, 0x7B, 0xE8, 0x00, 0x66, 0x81, 0xFE, 0xFF, 0xFF, 0x75,
    0x0F, 0x66, 0x89, 0x01, 0x66, 0x89, 0x41, 0x02, 0x66, 0xA3, 0x4C, 0x7B, 0xE8, 0x00, 0x5E, 0xC3,
    0x0F, 0xB7, 0xD6, 0x8D, 0x14, 0x52, 0x57, 0x66, 0x8B, 0x3C, 0x95, 0x12, 0xE4, 0x23, 0x02, 0x66,
    0x89, 0x79, 0x02, 0x66, 0x89, 0x31, 0x0F, 0xB7, 0x0C, 0x95, 0x12, 0xE4, 0x23, 0x02, 0x8D, 0x0C,
    0x49, 0x5F, 0x66, 0x89, 0x04, 0x8D, 0x10, 0xE4, 0x23, 0x02, 0x66, 0x89, 0x04, 0x95, 0x12, 0xE4,
    0x23, 0x02, 0x5E, 0xC3,
];
const CLAIM_ADD_BODY: [u8; 191] = [
    0x51, 0x85, 0xF6, 0x0F, 0x84, 0xB4, 0x00, 0x00, 0x00, 0x8B, 0x46, 0x10, 0xC1, 0xE8, 0x13, 0xF6,
    0xD0, 0x24, 0x01, 0x0F, 0x84, 0xA4, 0x00, 0x00, 0x00, 0xE8, 0x02, 0xD6, 0xFF, 0xFF, 0x8B, 0xC8,
    0x85, 0xC9, 0x0F, 0x84, 0x95, 0x00, 0x00, 0x00, 0x8B, 0x54, 0x24, 0x08, 0x89, 0x51, 0x04, 0xC7,
    0x41, 0x08, 0x00, 0x00, 0x00, 0x00, 0x0F, 0xB7, 0x46, 0x2A, 0x66, 0x3D, 0xFF, 0xFF, 0x75, 0x25,
    0x8B, 0xD1, 0x81, 0xEA, 0x10, 0xE4, 0x23, 0x02, 0xB8, 0xAB, 0xAA, 0xAA, 0x2A, 0xF7, 0xEA, 0xD1,
    0xFA, 0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x66, 0x89, 0x01, 0x66, 0x89, 0x41, 0x02, 0x66,
    0x89, 0x46, 0x2A, 0x59, 0xC3, 0x0F, 0xB7, 0xC0, 0x8D, 0x04, 0x40, 0x66, 0x8B, 0x14, 0x85, 0x12,
    0xE4, 0x23, 0x02, 0x66, 0x89, 0x51, 0x02, 0x66, 0x8B, 0x46, 0x2A, 0x66, 0x89, 0x01, 0x81, 0xE9,
    0x10, 0xE4, 0x23, 0x02, 0xB8, 0xAB, 0xAA, 0xAA, 0x2A, 0xF7, 0xE9, 0x0F, 0xB7, 0x4E, 0x2A, 0xD1,
    0xFA, 0x8D, 0x0C, 0x49, 0x0F, 0xB7, 0x0C, 0x8D, 0x12, 0xE4, 0x23, 0x02, 0x8B, 0xC2, 0xC1, 0xE8,
    0x1F, 0x03, 0xC2, 0x8D, 0x14, 0x49, 0x66, 0x89, 0x04, 0x95, 0x10, 0xE4, 0x23, 0x02, 0x0F, 0xB7,
    0x4E, 0x2A, 0x8D, 0x0C, 0x49, 0x66, 0x89, 0x04, 0x8D, 0x12, 0xE4, 0x23, 0x02, 0x59, 0xC3,
];
const CLAIM_REMOVE_BODY: [u8; 114] = [
    0x51, 0x85, 0xC0, 0x74, 0x6B, 0x8B, 0x48, 0x10, 0xC1, 0xE9, 0x13, 0xF6, 0xD1, 0x80, 0xE1, 0x01,
    0x74, 0x5E, 0x83, 0x3D, 0x64, 0x5B, 0x22, 0x02, 0x00, 0x74, 0x55, 0x83, 0xC0, 0x2A, 0x56, 0x0F,
    0xB7, 0x30, 0x66, 0x81, 0xFE, 0xFF, 0xFF, 0x75, 0x04, 0x33, 0xC9, 0xEB, 0x13, 0x0F, 0xB7, 0xCE,
    0x8D, 0x0C, 0x49, 0x8D, 0x0C, 0x8D, 0x10, 0xE4, 0x23, 0x02, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00,
    0x85, 0xC9, 0x74, 0x2B, 0x0F, 0xB7, 0x11, 0x66, 0x3B, 0xD6, 0x75, 0x04, 0x33, 0xD2, 0xEB, 0x0D,
    0x0F, 0xB7, 0xD2, 0x8D, 0x14, 0x52, 0x8D, 0x14, 0x95, 0x10, 0xE4, 0x23, 0x02, 0x39, 0x79, 0x04,
    0x74, 0x04, 0x8B, 0xCA, 0xEB, 0xDA, 0x5E, 0x83, 0xC4, 0x04, 0xE9, 0x91, 0xD5, 0xFF, 0xFF, 0x5E,
    0x59, 0xC3,
];
const ROUTE_PUSH_BODY: [u8; 264] = [
    0x53, 0x8A, 0x5C, 0x24, 0x0C, 0x55, 0x8B, 0x6C, 0x24, 0x0C, 0x85, 0xED, 0x0F, 0x84, 0xF3, 0x00,
    0x00, 0x00, 0x8A, 0x56, 0x3C, 0x80, 0xFA, 0x03, 0x57, 0x73, 0x34, 0x0F, 0xB6, 0xFA, 0x33, 0xC0,
    0x85, 0xFF, 0x7E, 0x1D, 0x8D, 0x4E, 0x04, 0x3B, 0x29, 0x0F, 0x84, 0xD5, 0x00, 0x00, 0x00, 0x0F,
    0xB6, 0x5E, 0x3C, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x0C, 0x3B, 0xC3, 0x7C, 0xEA, 0x8A, 0x5C, 0x24,
    0x14, 0x8D, 0x04, 0x7F, 0x80, 0xC2, 0x01, 0x8D, 0x0C, 0x86, 0x88, 0x56, 0x3C, 0xEB, 0x28, 0xF6,
    0x46, 0x08, 0x04, 0x74, 0x08, 0x8D, 0x46, 0x04, 0xE8, 0x33, 0x8D, 0xFF, 0xFF, 0x6A, 0x18, 0x8D,
    0x4E, 0x0C, 0x51, 0x56, 0xE8, 0x87, 0x68, 0x27, 0x00, 0xB0, 0xFF, 0x00, 0x46, 0x30, 0x83, 0xC4,
    0x0C, 0x00, 0x46, 0x24, 0x8D, 0x4E, 0x18, 0x8A, 0x54, 0x24, 0x18, 0x8A, 0xC2, 0x24, 0x01, 0x02,
    0xC0, 0x80, 0xE3, 0x01, 0x0A, 0xC3, 0x8A, 0x59, 0x08, 0x02, 0xC0, 0x80, 0xE3, 0xE0, 0x0A, 0xC3,
    0x84, 0xD2, 0x88, 0x41, 0x08, 0x74, 0x13, 0x8A, 0x55, 0x30, 0x02, 0xD2, 0x02, 0xD2, 0x32, 0xD0,
    0x80, 0xE2, 0x20, 0x32, 0xD0, 0x88, 0x51, 0x08, 0xEB, 0x05, 0x24, 0xDF, 0x88, 0x41, 0x08, 0x89,
    0x69, 0x04, 0x8B, 0x45, 0x10, 0xC1, 0xE8, 0x13, 0xF6, 0xD0, 0x24, 0x01, 0x75, 0x14, 0xD9, 0x05,
    0x30, 0x80, 0xE9, 0x00, 0x5F, 0xD9, 0x5C, 0x24, 0x0C, 0x5D, 0xD9, 0x44, 0x24, 0x08, 0x5B, 0xD9,
    0x19, 0xC3, 0x8A, 0x45, 0x28, 0xC0, 0xE8, 0x04, 0x3C, 0x03, 0x72, 0x14, 0xD9, 0x05, 0x50, 0x05,
    0xDD, 0x00, 0x5F, 0xD9, 0x5C, 0x24, 0x0C, 0x5D, 0xD9, 0x44, 0x24, 0x08, 0x5B, 0xD9, 0x19, 0xC3,
    0x0F, 0xB6, 0xD0, 0xD9, 0x04, 0x95, 0xE8, 0xE3, 0x23, 0x02, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x44,
    0x24, 0x10, 0xD9, 0x19, 0x5F, 0x5D, 0x5B, 0xC3,
];
const DETOUR_CREATE_BODY: [u8; 319] = [
    0x57, 0x8B, 0xCA, 0x33, 0xFF, 0x2B, 0xCF, 0x74, 0x56, 0x83, 0xE9, 0x01, 0x74, 0x2F, 0x83, 0xE9,
    0x01, 0x75, 0x6A, 0x3B, 0xC7, 0x74, 0x21, 0x8B, 0xC8, 0x81, 0xE1, 0xFF, 0x01, 0x00, 0x00, 0x81,
    0xF9, 0xFF, 0x01, 0x00, 0x00, 0x77, 0x11, 0x69, 0xC9, 0x08, 0x02, 0x00, 0x00, 0x81, 0xC1, 0xE0,
    0x4D, 0x67, 0x02, 0x39, 0x41, 0x10, 0x74, 0x4A, 0x83, 0xC8, 0xFF, 0x5F, 0xC3, 0x3B, 0xC7, 0x74,
    0x19, 0x8B, 0xC8, 0x81, 0xE1, 0xFF, 0xFF, 0x00, 0x00, 0x69, 0xC9, 0x34, 0x01, 0x00, 0x00, 0x81,
    0xC1, 0xE0, 0x50, 0xAE, 0x02, 0x39, 0x41, 0x08, 0x74, 0x28, 0x83, 0xC8, 0xFF, 0x5F, 0xC3, 0x3B,
    0xC7, 0x74, 0x1A, 0x8B, 0xC8, 0x81, 0xE1, 0xFF, 0x0F, 0x00, 0x00, 0xC1, 0xE1, 0x04, 0x8B, 0x89,
    0x64, 0x9C, 0x14, 0x02, 0x3B, 0xCF, 0x74, 0x05, 0x39, 0x41, 0x44, 0x74, 0x05, 0x83, 0xC8, 0xFF,
    0x5F, 0xC3, 0x8B, 0x0D, 0x04, 0x2C, 0x1F, 0x02, 0x3B, 0xCF, 0x74, 0xF1, 0x89, 0x51, 0x10, 0x66,
    0x8B, 0x54, 0x24, 0x08, 0x89, 0x41, 0x0C, 0x66, 0x89, 0x51, 0x14, 0x8B, 0xD1, 0x81, 0xEA, 0xB8,
    0xE0, 0xDE, 0x02, 0xB8, 0x67, 0x66, 0x66, 0x66, 0xF7, 0xEA, 0xC1, 0xFA, 0x04, 0x8B, 0xC2, 0xC1,
    0xE8, 0x1F, 0x03, 0xD0, 0xA1, 0x00, 0x2C, 0x1F, 0x02, 0x53, 0x8B, 0xD8, 0x83, 0xC0, 0x01, 0x25,
    0xFF, 0xFF, 0x07, 0x00, 0xC1, 0xE3, 0x0C, 0xA3, 0x00, 0x2C, 0x1F, 0x02, 0x8B, 0x01, 0x56, 0x0B,
    0xD3, 0x3B, 0xC1, 0x8D, 0x71, 0x08, 0x89, 0x79, 0x18, 0x89, 0x16, 0x75, 0x0B, 0x8D, 0x41, 0x04,
    0x89, 0x3D, 0x04, 0x2C, 0x1F, 0x02, 0xEB, 0x1E, 0x8B, 0x51, 0x04, 0x3B, 0xD7, 0xA3, 0x04, 0x2C,
    0x1F, 0x02, 0x8D, 0x41, 0x04, 0x74, 0x04, 0x8B, 0x19, 0x89, 0x1A, 0x8B, 0x11, 0x3B, 0xD7, 0x74,
    0x05, 0x8B, 0x18, 0x89, 0x5A, 0x04, 0x8B, 0x15, 0x08, 0x2C, 0x1F, 0x02, 0x3B, 0xD7, 0x89, 0x38,
    0x89, 0x39, 0x75, 0x10, 0x89, 0x08, 0x8B, 0x06, 0x5E, 0x5B, 0x89, 0x09, 0x89, 0x0D, 0x08, 0x2C,
    0x1F, 0x02, 0x5F, 0xC3, 0x8B, 0x7A, 0x04, 0x89, 0x0F, 0x8B, 0x7A, 0x04, 0x89, 0x38, 0x89, 0x4A,
    0x04, 0x8B, 0x06, 0x5E, 0x5B, 0x89, 0x11, 0x89, 0x0D, 0x08, 0x2C, 0x1F, 0x02, 0x5F, 0xC3,
];
const DETOUR_DESTROY_BODY: [u8; 164] = [
    0x83, 0xCA, 0xFF, 0x3B, 0xCA, 0x57, 0x0F, 0x84, 0x96, 0x00, 0x00, 0x00, 0x8B, 0xC1, 0x25, 0xFF,
    0x0F, 0x00, 0x00, 0x8D, 0x3C, 0x80, 0x39, 0x0C, 0xFD, 0xC0, 0xE0, 0xDE, 0x02, 0x8D, 0x3C, 0xFD,
    0xB8, 0xE0, 0xDE, 0x02, 0x75, 0x7C, 0x39, 0x57, 0x08, 0x74, 0x77, 0x83, 0x7F, 0x18, 0x00, 0x89,
    0x57, 0x08, 0x74, 0x05, 0xE8, 0xD7, 0xCD, 0xFF, 0xFF, 0x39, 0x3D, 0x08, 0x2C, 0x1F, 0x02, 0x75,
    0x17, 0x8B, 0x07, 0x3B, 0xC7, 0x75, 0x0C, 0xC7, 0x05, 0x08, 0x2C, 0x1F, 0x02, 0x00, 0x00, 0x00,
    0x00, 0xEB, 0x1C, 0xA3, 0x08, 0x2C, 0x1F, 0x02, 0x8B, 0x47, 0x04, 0x85, 0xC0, 0x74, 0x04, 0x8B,
    0x0F, 0x89, 0x08, 0x8B, 0x07, 0x85, 0xC0, 0x74, 0x06, 0x8B, 0x57, 0x04, 0x89, 0x50, 0x04, 0xA1,
    0x04, 0x2C, 0x1F, 0x02, 0x85, 0xC0, 0xC7, 0x47, 0x04, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x07, 0x00,
    0x00, 0x00, 0x00, 0x75, 0x0D, 0x89, 0x3F, 0x89, 0x7F, 0x04, 0x89, 0x3D, 0x04, 0x2C, 0x1F, 0x02,
    0x5F, 0xC3, 0x8B, 0x48, 0x04, 0x89, 0x4F, 0x04, 0x89, 0x07, 0x8B, 0x50, 0x04, 0x89, 0x3A, 0x89,
    0x78, 0x04, 0x5F, 0xC3,
];

const RECORD_ALLOC_BODY: [u8; 116] = [
    0xA1, 0xB8, 0x3A, 0x20, 0x02, 0x85, 0xC0, 0x75, 0x01, 0xC3, 0x83, 0xC9, 0xFF, 0x56, 0x89, 0x48,
    0x28, 0x89, 0x48, 0x24, 0x89, 0x48, 0x2C, 0x8D, 0x70, 0x30, 0x8D, 0x48, 0x1C, 0xC6, 0x06, 0x00,
    0x8B, 0x11, 0x3B, 0xD0, 0x75, 0x1C, 0x80, 0x0E, 0x20, 0xC7, 0x05, 0xB8, 0x3A, 0x20, 0x02, 0x00,
    0x00, 0x00, 0x00, 0xC7, 0x40, 0x20, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x01, 0x00, 0x00, 0x00, 0x00,
    0x5E, 0xC3, 0x89, 0x15, 0xB8, 0x3A, 0x20, 0x02, 0x8B, 0x50, 0x20, 0x85, 0xD2, 0x57, 0x74, 0x05,
    0x8B, 0x39, 0x89, 0x7A, 0x1C, 0x8B, 0x11, 0x85, 0xD2, 0x74, 0x06, 0x8B, 0x78, 0x20, 0x89, 0x7A,
    0x20, 0x80, 0x0E, 0x20, 0x5F, 0xC7, 0x40, 0x20, 0x00, 0x00, 0x00, 0x00, 0xC7, 0x01, 0x00, 0x00,
    0x00, 0x00, 0x5E, 0xC3,
];
const OBSTACLE_ALLOC_BODY: [u8; 143] = [
    0xA1, 0x58, 0x14, 0x2B, 0x02, 0x85, 0xC0, 0x0F, 0x84, 0x81, 0x00, 0x00, 0x00, 0x8B, 0x48, 0x14,
    0x3B, 0xC8, 0x8D, 0x50, 0x14, 0x56, 0x75, 0x0F, 0x8D, 0x48, 0x18, 0xC7, 0x05, 0x58, 0x14, 0x2B,
    0x02, 0x00, 0x00, 0x00, 0x00, 0xEB, 0x22, 0x8B, 0x70, 0x18, 0x85, 0xF6, 0x89, 0x0D, 0x58, 0x14,
    0x2B, 0x02, 0x8D, 0x48, 0x18, 0x53, 0x74, 0x05, 0x8B, 0x1A, 0x89, 0x5E, 0x14, 0x8B, 0x32, 0x85,
    0xF6, 0x74, 0x05, 0x8B, 0x19, 0x89, 0x5E, 0x18, 0x5B, 0xC7, 0x01, 0x00, 0x00, 0x00, 0x00, 0xC7,
    0x02, 0x00, 0x00, 0x00, 0x00, 0x8B, 0xB7, 0x6C, 0x85, 0x00, 0x00, 0x85, 0xF6, 0x75, 0x0C, 0x89,
    0x02, 0x89, 0x01, 0x89, 0x87, 0x6C, 0x85, 0x00, 0x00, 0x5E, 0xC3, 0x8B, 0x76, 0x18, 0x89, 0x31,
    0x8B, 0x8F, 0x6C, 0x85, 0x00, 0x00, 0x89, 0x0A, 0x8B, 0x97, 0x6C, 0x85, 0x00, 0x00, 0x8B, 0x4A,
    0x18, 0x89, 0x41, 0x14, 0x8B, 0x97, 0x6C, 0x85, 0x00, 0x00, 0x89, 0x42, 0x18, 0x5E, 0xC3,
];
const OBSTACLE_RELEASE_BODY: [u8; 76] = [
    0x8B, 0x0D, 0x58, 0x14, 0x2B, 0x02, 0x85, 0xC9, 0x75, 0x11, 0x8B, 0x48, 0x18, 0x89, 0x0D, 0x58,
    0x14, 0x2B, 0x02, 0xC7, 0x40, 0x18, 0x00, 0x00, 0x00, 0x00, 0xC3, 0x8B, 0x50, 0x18, 0x85, 0xD2,
    0x74, 0x22, 0x53, 0x56, 0x8B, 0x71, 0x18, 0x89, 0x56, 0x14, 0x8B, 0x50, 0x18, 0x8B, 0x52, 0x18,
    0x89, 0x4A, 0x14, 0x8B, 0x50, 0x18, 0x8B, 0x59, 0x18, 0x8B, 0x72, 0x18, 0x89, 0x5A, 0x18, 0x89,
    0x71, 0x18, 0x5E, 0x5B, 0xC7, 0x40, 0x18, 0x00, 0x00, 0x00, 0x00, 0xC3,
];
const CHUNK_CELL_INDEX_BODY: [u8; 145] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x55, 0x8B, 0x6C, 0x24, 0x10, 0x56, 0x8B, 0xF0, 0x66, 0x8B, 0x46,
    0x2C, 0x66, 0x3B, 0x43, 0x08, 0x74, 0x06, 0x5E, 0x5D, 0x33, 0xC0, 0x5B, 0xC3, 0x57, 0x8B, 0xBB,
    0x40, 0x02, 0x00, 0x00, 0x85, 0xFF, 0x74, 0x2D, 0x8B, 0xCE, 0x2B, 0x4F, 0x14, 0xB8, 0xAB, 0xAA,
    0xAA, 0x2A, 0xF7, 0xE9, 0xC1, 0xFA, 0x03, 0x8B, 0xC2, 0xC1, 0xE8, 0x1F, 0x03, 0xC2, 0x78, 0x15,
    0x0F, 0xB7, 0x4F, 0x10, 0x3B, 0xC1, 0x7D, 0x0D, 0x5F, 0x5E, 0x89, 0x45, 0x00, 0x5D, 0xB8, 0x01,
    0x00, 0x00, 0x00, 0x5B, 0xC3, 0x8B, 0x8B, 0x48, 0x02, 0x00, 0x00, 0x85, 0xC9, 0x74, 0x2B, 0x2B,
    0x71, 0x14, 0xB8, 0xAB, 0xAA, 0xAA, 0x2A, 0xF7, 0xEE, 0xC1, 0xFA, 0x03, 0x8B, 0xC2, 0xC1, 0xE8,
    0x1F, 0x03, 0xC2, 0x78, 0x15, 0x0F, 0xB7, 0x51, 0x10, 0x3B, 0xC2, 0x7D, 0x0D, 0x5F, 0x5E, 0x89,
    0x45, 0x00, 0x5D, 0xB8, 0x02, 0x00, 0x00, 0x00, 0x5B, 0xC3, 0x5F, 0x5E, 0x5D, 0x33, 0xC0, 0x5B,
    0xC3,
];
const CELL_LOCATE_BODY: [u8; 131] = [
    0x51, 0x0F, 0xB7, 0x48, 0x2C, 0x81, 0xF9, 0xFF, 0xFF, 0x00, 0x00, 0x53, 0x8B, 0x5C, 0x24, 0x10,
    0x55, 0x8B, 0x6C, 0x24, 0x10, 0x56, 0x74, 0x64, 0x81, 0xF9, 0x66, 0x08, 0x00, 0x00, 0x73, 0x5C,
    0x8B, 0x34, 0x8D, 0xE8, 0xAA, 0xF7, 0x00, 0x85, 0xF6, 0x74, 0x51, 0x8D, 0x4C, 0x24, 0x0C, 0x51,
    0x56, 0xE8, 0x8A, 0x26, 0x00, 0x00, 0x83, 0xC4, 0x08, 0x83, 0xE8, 0x00, 0x74, 0x3E, 0x83, 0xE8,
    0x01, 0x74, 0x1F, 0x83, 0xE8, 0x01, 0x75, 0x34, 0x0F, 0xB7, 0x56, 0x08, 0x8B, 0x44, 0x24, 0x0C,
    0x5E, 0x89, 0x55, 0x00, 0x5D, 0xC7, 0x03, 0x01, 0x00, 0x00, 0x00, 0x89, 0x07, 0xB0, 0x01, 0x5B,
    0x59, 0xC3, 0x0F, 0xB7, 0x4E, 0x08, 0x8B, 0x54, 0x24, 0x0C, 0x5E, 0x89, 0x4D, 0x00, 0x5D, 0xC7,
    0x03, 0x00, 0x00, 0x00, 0x00, 0x89, 0x17, 0xB0, 0x01, 0x5B, 0x59, 0xC3, 0x5E, 0x5D, 0x32, 0xC0,
    0x5B, 0x59, 0xC3,
];
const SPLINE_EVAL_POS_BODY: [u8; 468] = [
    0x83, 0xEC, 0x08, 0x57, 0x8B, 0xF8, 0x8B, 0x47, 0x0C, 0x83, 0xF8, 0x02, 0x7D, 0x20, 0xA1, 0xD0,
    0xA6, 0x52, 0x02, 0x89, 0x06, 0x8B, 0x0D, 0xD4, 0xA6, 0x52, 0x02, 0x89, 0x4E, 0x04, 0x8B, 0x15,
    0xD8, 0xA6, 0x52, 0x02, 0x89, 0x56, 0x08, 0x5F, 0x83, 0xC4, 0x08, 0xC2, 0x04, 0x00, 0xF3, 0x0F,
    0x2C, 0x54, 0x24, 0x10, 0x85, 0xD2, 0x89, 0x54, 0x24, 0x04, 0x7D, 0x19, 0x8B, 0x3F, 0x8B, 0x07,
    0x89, 0x06, 0x8B, 0x4F, 0x04, 0x89, 0x4E, 0x04, 0x8B, 0x57, 0x08, 0x89, 0x56, 0x08, 0x5F, 0x83,
    0xC4, 0x08, 0xC2, 0x04, 0x00, 0x8D, 0x48, 0xFF, 0x3B, 0xD1, 0x7C, 0x22, 0x8D, 0x14, 0x40, 0x8B,
    0x07, 0x8B, 0x4C, 0x90, 0xF4, 0x8D, 0x44, 0x90, 0xF4, 0x89, 0x0E, 0x8B, 0x50, 0x04, 0x89, 0x56,
    0x04, 0x8B, 0x40, 0x08, 0x89, 0x46, 0x08, 0x5F, 0x83, 0xC4, 0x08, 0xC2, 0x04, 0x00, 0xD9, 0x44,
    0x24, 0x10, 0x8B, 0x0F, 0xDA, 0x64, 0x24, 0x04, 0x8D, 0x04, 0x52, 0x03, 0xC0, 0x03, 0xC0, 0x8D,
    0x54, 0x52, 0x03, 0x03, 0xD2, 0x03, 0xD2, 0x53, 0xD9, 0x5C, 0x24, 0x14, 0x8B, 0x5F, 0x08, 0xD9,
    0x44, 0x24, 0x14, 0x8B, 0x7F, 0x04, 0xD9, 0xC0, 0x03, 0xD8, 0xDC, 0xC8, 0x03, 0xFA, 0xD9, 0x5C,
    0x24, 0x14, 0xD9, 0x44, 0x24, 0x14, 0xD9, 0xC0, 0xD8, 0xCA, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0xC0,
    0xD8, 0xE2, 0xDD, 0x05, 0xF8, 0xBF, 0xE5, 0x00, 0xDC, 0xC9, 0xD9, 0x44, 0x24, 0x14, 0xD9, 0xC0,
    0xDE, 0xEB, 0xD9, 0xCA, 0xDC, 0x05, 0x40, 0xBF, 0xE5, 0x00, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0xC1,
    0xD8, 0xE3, 0xD8, 0xE3, 0xDE, 0xC4, 0xDC, 0xCB, 0xD9, 0xCB, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0xC0,
    0xDE, 0xEA, 0xD9, 0xC9, 0xDE, 0xCA, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x08, 0x04,
    0xD9, 0x44, 0x24, 0x14, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x44,
    0x24, 0x14, 0xD9, 0x44, 0x0A, 0x04, 0xD8, 0xCB, 0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x43,
    0x04, 0xD9, 0x44, 0x24, 0x08, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9, 0xC9, 0xD8, 0x44, 0x24, 0x14, 0xD9,
    0x5C, 0x24, 0x14, 0xD9, 0x47, 0x04, 0xD9, 0x44, 0x24, 0x0C, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9, 0xC9,
    0xD8, 0x44, 0x24, 0x14, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x08, 0x08, 0xD8, 0xCB, 0xD9, 0x5C,
    0x24, 0x14, 0xD9, 0x44, 0x24, 0x14, 0xD9, 0x44, 0x0A, 0x08, 0xD8, 0xCD, 0xDE, 0xC1, 0xD9, 0x5C,
    0x24, 0x14, 0xD9, 0x44, 0x24, 0x14, 0xD9, 0x43, 0x08, 0xD8, 0xCB, 0xF3, 0x0F, 0x10, 0x44, 0x24,
    0x0C, 0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x44, 0x24, 0x14, 0xD9, 0x47, 0x08, 0xD8, 0xCA,
    0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x04, 0x08, 0xDE, 0xCB, 0xD9, 0xCA, 0xD9, 0x5C, 0x24,
    0x14, 0xD9, 0x44, 0x24, 0x14, 0xD9, 0x04, 0x0A, 0xDE, 0xCC, 0xDE, 0xC3, 0xD9, 0xCA, 0xD9, 0x5C,
    0x24, 0x14, 0xD9, 0x44, 0x24, 0x14, 0xD9, 0x03, 0x5B, 0xDE, 0xCB, 0xDE, 0xC2, 0xD9, 0xC9, 0xD9,
    0x5C, 0x24, 0x10, 0xD9, 0x07, 0xF3, 0x0F, 0x11, 0x46, 0x04, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x04,
    0xDE, 0xC9, 0xF3, 0x0F, 0x11, 0x46, 0x08, 0x5F, 0xD8, 0x44, 0x24, 0x0C, 0xD9, 0x1E, 0x83, 0xC4,
    0x08, 0xC2, 0x04, 0x00,
];
const SPLINE_EVAL_TANGENT_BODY: [u8; 705] = [
    0x83, 0xEC, 0x48, 0x56, 0x8B, 0xF0, 0x8B, 0x46, 0x0C, 0x83, 0xF8, 0x02, 0x7D, 0x1F, 0xA1, 0xD0,
    0xA6, 0x52, 0x02, 0x89, 0x01, 0x8B, 0x15, 0xD4, 0xA6, 0x52, 0x02, 0x89, 0x51, 0x04, 0xA1, 0xD8,
    0xA6, 0x52, 0x02, 0x89, 0x41, 0x08, 0x5E, 0x83, 0xC4, 0x48, 0xC2, 0x04, 0x00, 0x0F, 0x57, 0xC9,
    0xF3, 0x0F, 0x10, 0x44, 0x24, 0x50, 0x0F, 0x2F, 0xC8, 0x72, 0x60, 0x8B, 0x06, 0x8B, 0x76, 0x08,
    0xD9, 0x06, 0xD8, 0x20, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x46, 0x04, 0xD8, 0x60, 0x04, 0xD9, 0x5C,
    0x24, 0x14, 0xD9, 0x46, 0x08, 0x5E, 0xD8, 0x60, 0x08, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x44, 0x24,
    0x0C, 0xDD, 0x05, 0xF8, 0xBF, 0xE5, 0x00, 0xDC, 0xC9, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x18, 0x8B,
    0x54, 0x24, 0x18, 0xD9, 0x44, 0x24, 0x10, 0x89, 0x11, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x1C, 0x8B,
    0x44, 0x24, 0x1C, 0x89, 0x41, 0x04, 0xD8, 0x4C, 0x24, 0x14, 0xD9, 0x5C, 0x24, 0x20, 0x8B, 0x54,
    0x24, 0x20, 0x89, 0x51, 0x08, 0x83, 0xC4, 0x48, 0xC2, 0x04, 0x00, 0xD9, 0x44, 0x24, 0x50, 0x83,
    0xC0, 0xFF, 0x89, 0x44, 0x24, 0x50, 0xDB, 0x44, 0x24, 0x50, 0xD9, 0xC9, 0xDB, 0xF1, 0xDD, 0xD9,
    0x72, 0x76, 0x8B, 0x46, 0x0C, 0xDD, 0xD8, 0x8B, 0x56, 0x04, 0x8B, 0x36, 0x8D, 0x04, 0x40, 0x03,
    0xC0, 0x03, 0xC0, 0xD9, 0x44, 0x30, 0xF4, 0x8D, 0x54, 0x02, 0xF4, 0xD8, 0x22, 0x8D, 0x44, 0x30,
    0xF4, 0x5E, 0xD9, 0x5C, 0x24, 0x18, 0xD9, 0x40, 0x04, 0xD8, 0x62, 0x04, 0xD9, 0x5C, 0x24, 0x1C,
    0xD9, 0x40, 0x08, 0xD8, 0x62, 0x08, 0xD9, 0x5C, 0x24, 0x20, 0xD9, 0x44, 0x24, 0x18, 0xDD, 0x05,
    0xF8, 0xBF, 0xE5, 0x00, 0xDC, 0xC9, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x0C, 0x8B, 0x44, 0x24, 0x0C,
    0xD9, 0x44, 0x24, 0x1C, 0x89, 0x01, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x10, 0x8B, 0x54, 0x24, 0x10,
    0x89, 0x51, 0x04, 0xD8, 0x4C, 0x24, 0x20, 0xD9, 0x5C, 0x24, 0x14, 0x8B, 0x44, 0x24, 0x14, 0x89,
    0x41, 0x08, 0x83, 0xC4, 0x48, 0xC2, 0x04, 0x00, 0x57, 0xF3, 0x0F, 0x2C, 0xF8, 0x89, 0x7C, 0x24,
    0x54, 0xDA, 0x64, 0x24, 0x54, 0x8B, 0x56, 0x04, 0x8D, 0x44, 0x7F, 0x03, 0x03, 0xC0, 0x03, 0xC0,
    0x03, 0xD0, 0xD9, 0x5C, 0x24, 0x54, 0xD9, 0x44, 0x24, 0x54, 0xD9, 0xC0, 0xDC, 0xC8, 0xD9, 0x5C,
    0x24, 0x54, 0xDD, 0x05, 0x58, 0xC0, 0xE5, 0x00, 0xD8, 0xC9, 0xD9, 0x44, 0x24, 0x54, 0xDD, 0x05,
    0x58, 0xC8, 0xE5, 0x00, 0xD8, 0xC9, 0xD8, 0xC2, 0xDD, 0x05, 0xF8, 0xBF, 0xE5, 0x00, 0xDC, 0xE9,
    0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0xC1, 0xDC, 0x0D, 0x08, 0xC2, 0xE5, 0x00, 0xD9, 0xCC,
    0xDC, 0x0D, 0x28, 0xC5, 0xE5, 0x00, 0xDE, 0xC4, 0xDE, 0xC3, 0xD9, 0xCA, 0xD9, 0x5C, 0x24, 0x08,
    0xD9, 0xC1, 0xDC, 0x0D, 0x50, 0xC8, 0xE5, 0x00, 0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x54, 0xD9, 0xC0,
    0xDC, 0xC0, 0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x02, 0xD9, 0x44, 0x24, 0x54, 0xD9, 0xC0,
    0xDE, 0xCA, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x44, 0xD9, 0x42, 0x04, 0xD8, 0xC9, 0xD9, 0x5C, 0x24,
    0x48, 0xD8, 0x4A, 0x08, 0x8D, 0x14, 0x7F, 0x8B, 0x7E, 0x08, 0x8B, 0x36, 0xD9, 0x5C, 0x24, 0x4C,
    0x03, 0xD2, 0x03, 0xD2, 0xD9, 0x04, 0x17, 0x03, 0xFA, 0xD9, 0x44, 0x24, 0x08, 0xD9, 0xC0, 0xDE,
    0xCA, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x38, 0xD9, 0x47, 0x04, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x3C,
    0xD8, 0x4F, 0x08, 0xD9, 0x5C, 0x24, 0x40, 0xD9, 0x44, 0x24, 0x0C, 0xD9, 0xC0, 0xD8, 0x0C, 0x30,
    0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x44, 0x30, 0x04, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x18, 0xD8, 0x4C,
    0x30, 0x08, 0xD9, 0x5C, 0x24, 0x1C, 0xD9, 0x04, 0x32, 0xD9, 0x44, 0x24, 0x10, 0xD9, 0xC0, 0xDE,
    0xCA, 0xD9, 0xC9, 0x5F, 0xD9, 0x5C, 0x24, 0x1C, 0xD9, 0x44, 0x32, 0x04, 0xD8, 0xC9, 0xD9, 0x5C,
    0x24, 0x20, 0xD8, 0x4C, 0x32, 0x08, 0x5E, 0xD9, 0x5C, 0x24, 0x20, 0xD9, 0x44, 0x24, 0x18, 0xD8,
    0x44, 0x24, 0x0C, 0xD9, 0x5C, 0x24, 0x24, 0xD9, 0x44, 0x24, 0x1C, 0xD8, 0x44, 0x24, 0x10, 0xD9,
    0x5C, 0x24, 0x28, 0xD9, 0x44, 0x24, 0x20, 0xD8, 0x44, 0x24, 0x14, 0xD9, 0x5C, 0x24, 0x2C, 0xD9,
    0x44, 0x24, 0x24, 0xD8, 0x44, 0x24, 0x30, 0xD9, 0x5C, 0x24, 0x18, 0xD9, 0x44, 0x24, 0x28, 0xD8,
    0x44, 0x24, 0x34, 0xD9, 0x5C, 0x24, 0x1C, 0xD9, 0x44, 0x24, 0x2C, 0xD8, 0x44, 0x24, 0x38, 0xD9,
    0x5C, 0x24, 0x20, 0xD9, 0x44, 0x24, 0x18, 0xD8, 0x44, 0x24, 0x3C, 0xD9, 0x5C, 0x24, 0x30, 0x8B,
    0x54, 0x24, 0x30, 0xD9, 0x44, 0x24, 0x1C, 0x89, 0x11, 0xD8, 0x44, 0x24, 0x40, 0xD9, 0x5C, 0x24,
    0x34, 0x8B, 0x44, 0x24, 0x34, 0xD9, 0x44, 0x24, 0x20, 0x89, 0x41, 0x04, 0xD8, 0x44, 0x24, 0x44,
    0xD9, 0x5C, 0x24, 0x38, 0x8B, 0x54, 0x24, 0x38, 0x89, 0x51, 0x08, 0x83, 0xC4, 0x48, 0xC2, 0x04,
    0x00,
];
const SPLINE_EVAL_2ND_BODY: [u8; 833] = [
    0x8B, 0x41, 0x0C, 0x83, 0xEC, 0x48, 0x83, 0xF8, 0x02, 0x7D, 0x1E, 0xA1, 0xD0, 0xA6, 0x52, 0x02,
    0x89, 0x02, 0x8B, 0x0D, 0xD4, 0xA6, 0x52, 0x02, 0x89, 0x4A, 0x04, 0xA1, 0xD8, 0xA6, 0x52, 0x02,
    0x89, 0x42, 0x08, 0x83, 0xC4, 0x48, 0xC2, 0x04, 0x00, 0x0F, 0x57, 0xC9, 0xF3, 0x0F, 0x10, 0x44,
    0x24, 0x4C, 0x0F, 0x2F, 0xC8, 0x0F, 0x86, 0xA9, 0x00, 0x00, 0x00, 0x8B, 0x41, 0x08, 0xD9, 0x00,
    0xDD, 0x05, 0xE8, 0xBF, 0xE5, 0x00, 0xDC, 0xC9, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x40,
    0x04, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x10, 0xD8, 0x48, 0x08, 0x8B, 0x01, 0x8B, 0x49, 0x04, 0x83,
    0xC1, 0x0C, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x00, 0xD8, 0x64, 0x24, 0x0C, 0xD9, 0x5C, 0x24, 0x18,
    0xD9, 0x40, 0x04, 0xD8, 0x64, 0x24, 0x10, 0xD9, 0x5C, 0x24, 0x1C, 0xD9, 0x40, 0x08, 0xD8, 0x64,
    0x24, 0x14, 0xD9, 0x5C, 0x24, 0x20, 0xD9, 0x01, 0xD8, 0x44, 0x24, 0x18, 0xD9, 0x5C, 0x24, 0x0C,
    0xD9, 0x41, 0x04, 0xD8, 0x44, 0x24, 0x1C, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x41, 0x08, 0xD8, 0x44,
    0x24, 0x20, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x44, 0x24, 0x0C, 0xDD, 0x05, 0x58, 0xC0, 0xE5, 0x00,
    0xDC, 0xC9, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x18, 0x8B, 0x4C, 0x24, 0x18, 0xD9, 0x44, 0x24, 0x10,
    0x89, 0x0A, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x1C, 0x8B, 0x44, 0x24, 0x1C, 0x89, 0x42, 0x04, 0xD8,
    0x4C, 0x24, 0x14, 0xD9, 0x5C, 0x24, 0x20, 0x8B, 0x4C, 0x24, 0x20, 0x89, 0x4A, 0x08, 0x83, 0xC4,
    0x48, 0xC2, 0x04, 0x00, 0xD9, 0x44, 0x24, 0x4C, 0x83, 0xC0, 0xFF, 0x89, 0x44, 0x24, 0x4C, 0xDB,
    0x44, 0x24, 0x4C, 0x56, 0xD9, 0xC9, 0x57, 0xDB, 0xF1, 0xDD, 0xD9, 0x0F, 0x82, 0xC5, 0x00, 0x00,
    0x00, 0x8B, 0x41, 0x0C, 0xDD, 0xD8, 0x8B, 0x79, 0x04, 0x8D, 0x34, 0x40, 0x03, 0xF6, 0x03, 0xF6,
    0xD9, 0x44, 0x37, 0xF4, 0x8D, 0x7C, 0x37, 0xF4, 0xDD, 0x05, 0xE8, 0xBF, 0xE5, 0x00, 0x8D, 0x44,
    0x40, 0xFA, 0xDC, 0xC9, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x20, 0xD9, 0x47, 0x04, 0xD8, 0xC9, 0xD9,
    0x5C, 0x24, 0x24, 0xD8, 0x4F, 0x08, 0x8B, 0x79, 0x08, 0x8B, 0x09, 0x8D, 0x04, 0x87, 0xD9, 0x5C,
    0x24, 0x28, 0x5F, 0xD9, 0x00, 0xD8, 0x64, 0x24, 0x1C, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x40, 0x04,
    0xD8, 0x64, 0x24, 0x20, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x40, 0x08, 0x8D, 0x44, 0x0E, 0xF4, 0xD8,
    0x64, 0x24, 0x24, 0x5E, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x00, 0xD8, 0x44, 0x24, 0x0C, 0xD9, 0x5C,
    0x24, 0x18, 0xD9, 0x40, 0x04, 0xD8, 0x44, 0x24, 0x10, 0xD9, 0x5C, 0x24, 0x1C, 0xD9, 0x40, 0x08,
    0xD8, 0x44, 0x24, 0x14, 0xD9, 0x5C, 0x24, 0x20, 0xD9, 0x44, 0x24, 0x18, 0xDD, 0x05, 0x58, 0xC0,
    0xE5, 0x00, 0xDC, 0xC9, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x0C, 0x8B, 0x44, 0x24, 0x0C, 0xD9, 0x44,
    0x24, 0x1C, 0x89, 0x02, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x10, 0x8B, 0x4C, 0x24, 0x10, 0x89, 0x4A,
    0x04, 0xD8, 0x4C, 0x24, 0x20, 0xD9, 0x5C, 0x24, 0x14, 0x8B, 0x44, 0x24, 0x14, 0x89, 0x42, 0x08,
    0x83, 0xC4, 0x48, 0xC2, 0x04, 0x00, 0x53, 0xF3, 0x0F, 0x2C, 0xD8, 0x89, 0x5C, 0x24, 0x58, 0xDA,
    0x64, 0x24, 0x58, 0x8B, 0x31, 0x8B, 0x79, 0x04, 0x8D, 0x44, 0x5B, 0x03, 0x03, 0xC0, 0x03, 0xC0,
    0x8B, 0x49, 0x08, 0x03, 0xF8, 0xD9, 0x5C, 0x24, 0x58, 0xD9, 0x44, 0x24, 0x58, 0xDD, 0x05, 0x00,
    0xC5, 0xE5, 0x00, 0xD8, 0xC9, 0xDD, 0x05, 0x58, 0xC0, 0xE5, 0x00, 0xDC, 0xC1, 0xD9, 0xC9, 0xD9,
    0x5C, 0x24, 0x14, 0xD9, 0xC1, 0xDC, 0x0D, 0xF8, 0xC2, 0xE5, 0x00, 0xDC, 0x25, 0x30, 0xC5, 0xE5,
    0x00, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0xC1, 0xDC, 0x0D, 0x48, 0xC8, 0xE5, 0x00, 0xD8, 0xC1, 0xD9,
    0x5C, 0x24, 0x0C, 0xDE, 0xC9, 0xD9, 0x5C, 0x24, 0x58, 0xD9, 0x04, 0x30, 0xD9, 0x44, 0x24, 0x58,
    0xD9, 0xC0, 0xDE, 0xCA, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x48, 0xD9, 0x44, 0x30, 0x04, 0xD8, 0xC9,
    0xD9, 0x5C, 0x24, 0x4C, 0xD8, 0x4C, 0x30, 0x08, 0x8D, 0x04, 0x5B, 0x03, 0xC0, 0x03, 0xC0, 0xD9,
    0x5C, 0x24, 0x50, 0x03, 0xC8, 0xD9, 0x07, 0xD9, 0x44, 0x24, 0x0C, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9,
    0xC9, 0xD9, 0x5C, 0x24, 0x3C, 0xD9, 0x47, 0x04, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x40, 0xD8, 0x4F,
    0x08, 0xD9, 0x5C, 0x24, 0x44, 0xD9, 0x01, 0xD9, 0x44, 0x24, 0x10, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9,
    0xC9, 0xD9, 0x5C, 0x24, 0x18, 0xD9, 0x41, 0x04, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x1C, 0xD8, 0x49,
    0x08, 0xD9, 0x5C, 0x24, 0x20, 0xD9, 0x04, 0x30, 0xD9, 0x44, 0x24, 0x14, 0xD9, 0xC0, 0xDE, 0xCA,
    0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x24, 0xD9, 0x44, 0x30, 0x04, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x28,
    0xD8, 0x4C, 0x30, 0x08, 0xD9, 0x5C, 0x24, 0x2C, 0xD9, 0x44, 0x24, 0x24, 0xD8, 0x44, 0x24, 0x18,
    0xD9, 0x5C, 0x24, 0x30, 0xD9, 0x44, 0x24, 0x28, 0xD8, 0x44, 0x24, 0x1C, 0x5B, 0x5F, 0x5E, 0xD9,
    0x5C, 0x24, 0x28, 0xD9, 0x44, 0x24, 0x20, 0xD8, 0x44, 0x24, 0x14, 0xD9, 0x5C, 0x24, 0x2C, 0xD9,
    0x44, 0x24, 0x24, 0xD8, 0x44, 0x24, 0x30, 0xD9, 0x5C, 0x24, 0x18, 0xD9, 0x44, 0x24, 0x28, 0xD8,
    0x44, 0x24, 0x34, 0xD9, 0x5C, 0x24, 0x1C, 0xD9, 0x44, 0x24, 0x2C, 0xD8, 0x44, 0x24, 0x38, 0xD9,
    0x5C, 0x24, 0x20, 0xD9, 0x44, 0x24, 0x18, 0xD8, 0x44, 0x24, 0x3C, 0xD9, 0x5C, 0x24, 0x30, 0x8B,
    0x4C, 0x24, 0x30, 0xD9, 0x44, 0x24, 0x1C, 0x89, 0x0A, 0xD8, 0x44, 0x24, 0x40, 0xD9, 0x5C, 0x24,
    0x34, 0x8B, 0x44, 0x24, 0x34, 0xD9, 0x44, 0x24, 0x20, 0x89, 0x42, 0x04, 0xD8, 0x44, 0x24, 0x44,
    0xD9, 0x5C, 0x24, 0x38, 0x8B, 0x4C, 0x24, 0x38, 0x89, 0x4A, 0x08, 0x83, 0xC4, 0x48, 0xC2, 0x04,
    0x00,
];
const HULL_RELEASE_BODY: [u8; 288] = [
    0x8B, 0x47, 0x18, 0x53, 0x55, 0x33, 0xED, 0x3B, 0xC5, 0x56, 0x0F, 0x84, 0x0C, 0x01, 0x00, 0x00,
    0xF6, 0x40, 0x08, 0x01, 0x74, 0x67, 0x8B, 0x1D, 0xC0, 0xB8, 0x1F, 0x02, 0x3B, 0xDD, 0x8B, 0xF3,
    0x74, 0x32, 0x8B, 0x4E, 0x2C, 0x8B, 0xC1, 0x3B, 0xC5, 0x74, 0x1D, 0x8B, 0x57, 0x08, 0x8B, 0xFF,
    0x39, 0x50, 0x08, 0x74, 0x0C, 0x8B, 0x00, 0x3B, 0xC1, 0x74, 0x0D, 0x3B, 0xC5, 0x75, 0xF1, 0xEB,
    0x07, 0x8B, 0xD6, 0xE8, 0x98, 0xCE, 0xFF, 0xFF, 0x8B, 0x06, 0x3B, 0xC3, 0x74, 0x06, 0x8B, 0xF0,
    0x3B, 0xF5, 0x75, 0xCE, 0x8B, 0x47, 0x18, 0x39, 0x05, 0x90, 0xC1, 0x1F, 0x02, 0x75, 0x55, 0x39,
    0x00, 0x75, 0x10, 0x89, 0x28, 0x8B, 0x47, 0x18, 0x89, 0x68, 0x04, 0x89, 0x2D, 0x90, 0xC1, 0x1F,
    0x02, 0xEB, 0x66, 0x8B, 0x08, 0x89, 0x0D, 0x90, 0xC1, 0x1F, 0x02, 0xEB, 0x37, 0x8B, 0x70, 0x54,
    0x3B, 0xF5, 0x74, 0x0C, 0x55, 0xE8, 0xC6, 0xCE, 0xFF, 0xFF, 0x8B, 0x47, 0x18, 0x83, 0xC4, 0x04,
    0x39, 0x05, 0x98, 0xC1, 0x1F, 0x02, 0x75, 0x1C, 0x39, 0x00, 0x75, 0x10, 0x89, 0x28, 0x8B, 0x57,
    0x18, 0x89, 0x2D, 0x98, 0xC1, 0x1F, 0x02, 0x89, 0x6A, 0x04, 0xEB, 0x2D, 0x8B, 0x08, 0x89, 0x0D,
    0x98, 0xC1, 0x1F, 0x02, 0x8B, 0x48, 0x04, 0x3B, 0xCD, 0x74, 0x04, 0x8B, 0x10, 0x89, 0x11, 0x8B,
    0x47, 0x18, 0x39, 0x28, 0x74, 0x08, 0x8B, 0x08, 0x8B, 0x50, 0x04, 0x89, 0x51, 0x04, 0x8B, 0x47,
    0x18, 0x89, 0x28, 0x8B, 0x4F, 0x18, 0x89, 0x69, 0x04, 0xA1, 0x94, 0xC1, 0x1F, 0x02, 0x3B, 0xC5,
    0x75, 0x1B, 0x8B, 0x47, 0x18, 0x89, 0x00, 0x8B, 0x47, 0x18, 0x89, 0x40, 0x04, 0x8B, 0x57, 0x18,
    0x89, 0x15, 0x94, 0xC1, 0x1F, 0x02, 0x89, 0x6F, 0x18, 0x5E, 0x5D, 0x5B, 0xC3, 0x8B, 0x4F, 0x18,
    0x8B, 0x50, 0x04, 0x89, 0x51, 0x04, 0x8B, 0x4F, 0x18, 0x89, 0x01, 0x8B, 0x50, 0x04, 0x8B, 0x4F,
    0x18, 0x89, 0x0A, 0x8B, 0x57, 0x18, 0x89, 0x50, 0x04, 0x89, 0x6F, 0x18, 0x5E, 0x5D, 0x5B, 0xC3,
];
const HULL_RELEASE_BODY_CALLS: [usize; 2] = [0x43, 0x85];
const ROAD_ROUTE_LEN_BODY: [u8; 100] = [
    0x83, 0xEC, 0x08, 0x85, 0xF6, 0xD9, 0xEE, 0x53, 0xD9, 0x5C, 0x24, 0x04, 0x8A, 0x5C, 0x24, 0x10,
    0x8B, 0xC6, 0x74, 0x47, 0xDD, 0x05, 0x70, 0xBF, 0xE5, 0x00, 0x8B, 0x48, 0x0C, 0x8B, 0x51, 0x10,
    0xF7, 0xC2, 0x00, 0x00, 0x00, 0x20, 0x75, 0x27, 0x80, 0xFB, 0x01, 0xD9, 0x41, 0x14, 0xD9, 0x5C,
    0x24, 0x08, 0x75, 0x0F, 0xF6, 0xC2, 0x10, 0x74, 0x0A, 0xD9, 0x44, 0x24, 0x08, 0xD8, 0xC9, 0xD9,
    0x5C, 0x24, 0x08, 0xD9, 0x44, 0x24, 0x08, 0xD8, 0x44, 0x24, 0x04, 0xD9, 0x5C, 0x24, 0x04, 0x8B,
    0x00, 0x3B, 0xC6, 0x74, 0x04, 0x85, 0xC0, 0x75, 0xC1, 0xDD, 0xD8, 0xD9, 0x44, 0x24, 0x04, 0x5B,
    0x83, 0xC4, 0x08, 0xC3,
];
const TRI_EDGE_SIDE_BODY: [u8; 186] = [
    0x8B, 0x0C, 0x86, 0x83, 0xC0, 0x01, 0x83, 0xEC, 0x10, 0x99, 0x53, 0xBB, 0x03, 0x00, 0x00, 0x00,
    0xF7, 0xFB, 0x32, 0xC0, 0x8B, 0x14, 0x96, 0x3B, 0xCA, 0x76, 0x08, 0x8B, 0xC1, 0x8B, 0xCA, 0x8B,
    0xD0, 0xB0, 0x01, 0xD9, 0x42, 0x08, 0x84, 0xC0, 0xD8, 0x61, 0x08, 0xD9, 0x5C, 0x24, 0x0C, 0xD9,
    0x01, 0xD8, 0x22, 0xD9, 0x5C, 0x24, 0x10, 0xD9, 0x07, 0xD8, 0x21, 0xD9, 0x5C, 0x24, 0x04, 0xD9,
    0x47, 0x04, 0xD8, 0x61, 0x08, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x44, 0x24, 0x08, 0xD8, 0x4C, 0x24,
    0x10, 0xD9, 0x44, 0x24, 0x04, 0xD8, 0x4C, 0x24, 0x0C, 0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x04, 0xD9,
    0x44, 0x24, 0x04, 0xDC, 0x15, 0xA0, 0xC1, 0xE5, 0x00, 0xDF, 0xE0, 0x74, 0x28, 0xF6, 0xC4, 0x41,
    0x75, 0x0C, 0xDD, 0xD8, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x5B, 0x83, 0xC4, 0x10, 0xC3, 0xDC, 0x1D,
    0x30, 0xC4, 0xE5, 0x00, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7A, 0x28, 0xB8, 0x02, 0x00, 0x00, 0x00,
    0x5B, 0x83, 0xC4, 0x10, 0xC3, 0xF6, 0xC4, 0x41, 0x75, 0x0C, 0xDD, 0xD8, 0xB8, 0x02, 0x00, 0x00,
    0x00, 0x5B, 0x83, 0xC4, 0x10, 0xC3, 0xDC, 0x1D, 0x30, 0xC4, 0xE5, 0x00, 0xDF, 0xE0, 0xF6, 0xC4,
    0x05, 0x7B, 0xC1, 0x33, 0xC0, 0x5B, 0x83, 0xC4, 0x10, 0xC3,
];
const RECORD_VALID_BODY: [u8; 38] = [
    0x81, 0xE9, 0xD0, 0x00, 0xE4, 0x02, 0x78, 0x1B, 0x81, 0xF9, 0x00, 0x68, 0x00, 0x00, 0x73, 0x13,
    0xB8, 0x4F, 0xEC, 0xC4, 0x4E, 0xF7, 0xE1, 0xC1, 0xEA, 0x04, 0x6B, 0xD2, 0x34, 0x2B, 0xCA, 0x0F,
    0x94, 0xC0, 0xC3, 0x32, 0xC0, 0xC3,
];
const PATH_REQ_INIT_BODY: [u8; 129] = [
    0xD9, 0xEE, 0x33, 0xC0, 0x66, 0x89, 0x41, 0x08, 0x88, 0x41, 0x0A, 0x80, 0x61, 0x09, 0xBF, 0x8B,
    0x44, 0x24, 0x04, 0x89, 0x01, 0x8B, 0x44, 0x24, 0x08, 0x89, 0x41, 0x04, 0x66, 0x8B, 0x02, 0x66,
    0x89, 0x41, 0x08, 0x8A, 0x52, 0x02, 0x88, 0x51, 0x0A, 0xF6, 0x41, 0x09, 0x80, 0x74, 0x13, 0x8B,
    0x06, 0x89, 0x41, 0x0C, 0x8B, 0x56, 0x04, 0x89, 0x51, 0x10, 0x8B, 0x46, 0x08, 0x89, 0x41, 0x14,
    0xEB, 0x09, 0xD9, 0x51, 0x0C, 0xD9, 0x51, 0x10, 0xD9, 0x51, 0x14, 0xD9, 0x44, 0x24, 0x0C, 0xD9,
    0x51, 0x24, 0xD8, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x18, 0x8B, 0x17, 0xDD, 0xD8, 0x89,
    0x51, 0x18, 0x8B, 0x47, 0x04, 0x89, 0x41, 0x1C, 0x8B, 0x57, 0x08, 0x89, 0x51, 0x20, 0x8B, 0xC1,
    0xC2, 0x0C, 0x00, 0xD9, 0x51, 0x18, 0x8B, 0xC1, 0xD9, 0x51, 0x1C, 0xD9, 0x59, 0x20, 0xC2, 0x0C,
    0x00,
];
const LANES_ADD_BODY: [u8; 403] = [
    0x53, 0x33, 0xDB, 0x39, 0x18, 0x57, 0x0F, 0x8E, 0xB3, 0x00, 0x00, 0x00, 0x8D, 0x64, 0x24, 0x00,
    0x8B, 0x38, 0x3B, 0x7C, 0x24, 0x0C, 0x0F, 0x8D, 0xA3, 0x00, 0x00, 0x00, 0x8B, 0x0C, 0x9E, 0x0F,
    0xB7, 0x49, 0x36, 0x66, 0x81, 0xF9, 0xFF, 0xFF, 0x74, 0x3A, 0x0F, 0xB7, 0xC9, 0x8B, 0xD1, 0xC1,
    0xE2, 0x04, 0x2B, 0xD1, 0x8B, 0x0D, 0x64, 0x5B, 0x22, 0x02, 0x8B, 0x49, 0x04, 0x8D, 0x14, 0x91,
    0x85, 0xD2, 0x74, 0x20, 0x33, 0xC9, 0x85, 0xFF, 0x7E, 0x12, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00,
    0x39, 0x14, 0x8E, 0x74, 0x0F, 0x83, 0xC1, 0x01, 0x3B, 0xCF, 0x7C, 0xF4, 0x89, 0x14, 0xBE, 0x83,
    0xC7, 0x01, 0x89, 0x38, 0x8B, 0x0C, 0x9E, 0xF6, 0x41, 0x10, 0x01, 0x75, 0x47, 0x0F, 0xB7, 0x49,
    0x38, 0x66, 0x81, 0xF9, 0xFF, 0xFF, 0x74, 0x3C, 0x0F, 0xB7, 0xC9, 0x8B, 0xD1, 0xC1, 0xE2, 0x04,
    0x2B, 0xD1, 0x8B, 0x0D, 0x64, 0x5B, 0x22, 0x02, 0x8B, 0x49, 0x04, 0x8D, 0x14, 0x91, 0x85, 0xD2,
    0x74, 0x22, 0x8B, 0x38, 0x3B, 0x7C, 0x24, 0x0C, 0x7D, 0x1A, 0x33, 0xC9, 0x85, 0xFF, 0x7E, 0x0C,
    0x39, 0x14, 0x8E, 0x74, 0x0F, 0x83, 0xC1, 0x01, 0x3B, 0xCF, 0x7C, 0xF4, 0x89, 0x14, 0xBE, 0x83,
    0xC7, 0x01, 0x89, 0x38, 0x83, 0xC3, 0x01, 0x3B, 0x18, 0x0F, 0x8C, 0x51, 0xFF, 0xFF, 0xFF, 0x80,
    0x7C, 0x24, 0x10, 0x00, 0x0F, 0x84, 0xB9, 0x00, 0x00, 0x00, 0x8B, 0x18, 0x55, 0x33, 0xED, 0x85,
    0xDB, 0x7E, 0x58, 0x8B, 0x38, 0x3B, 0x7C, 0x24, 0x10, 0x7D, 0x50, 0x8B, 0x0C, 0xAE, 0xF6, 0x41,
    0x10, 0x01, 0x74, 0x40, 0x0F, 0xB7, 0x49, 0x38, 0x66, 0x81, 0xF9, 0xFF, 0xFF, 0x74, 0x35, 0x0F,
    0xB7, 0xC9, 0x8B, 0xD1, 0xC1, 0xE2, 0x04, 0x2B, 0xD1, 0x8B, 0x0D, 0x64, 0x5B, 0x22, 0x02, 0x8B,
    0x49, 0x04, 0x8D, 0x14, 0x91, 0x85, 0xD2, 0x74, 0x1B, 0x33, 0xC9, 0x85, 0xFF, 0x7E, 0x0D, 0x90,
    0x39, 0x14, 0x8E, 0x74, 0x0F, 0x83, 0xC1, 0x01, 0x3B, 0xCF, 0x7C, 0xF4, 0x89, 0x14, 0xBE, 0x83,
    0xC7, 0x01, 0x89, 0x38, 0x83, 0xC5, 0x01, 0x3B, 0xEB, 0x7C, 0xA8, 0x3B, 0x18, 0x8B, 0xEB, 0x7D,
    0x51, 0x8B, 0x38, 0x3B, 0x7C, 0x24, 0x10, 0x7D, 0x49, 0x8B, 0x0C, 0xAE, 0x0F, 0xB7, 0x49, 0x36,
    0x66, 0x81, 0xF9, 0xFF, 0xFF, 0x74, 0x34, 0x0F, 0xB7, 0xC9, 0x8B, 0xD1, 0xC1, 0xE2, 0x04, 0x2B,
    0xD1, 0x8B, 0x0D, 0x64, 0x5B, 0x22, 0x02, 0x8B, 0x49, 0x04, 0x8D, 0x14, 0x91, 0x85, 0xD2, 0x74,
    0x1A, 0x33, 0xC9, 0x85, 0xFF, 0x7E, 0x0C, 0x39, 0x14, 0x8E, 0x74, 0x0F, 0x83, 0xC1, 0x01, 0x3B,
    0xCF, 0x7C, 0xF4, 0x89, 0x14, 0xBE, 0x83, 0xC7, 0x01, 0x89, 0x38, 0x83, 0xC5, 0x01, 0x3B, 0x28,
    0x7C, 0xAF, 0x5D, 0x8B, 0x4C, 0x24, 0x0C, 0x33, 0xD2, 0x39, 0x08, 0x5F, 0x0F, 0x9D, 0xC2, 0x8A,
    0xC2, 0x5B, 0xC3,
];
const BIND_CHUNK_BODY: [u8; 169] = [
    0x83, 0xEC, 0x08, 0x8B, 0x4C, 0x24, 0x14, 0x8B, 0x81, 0x48, 0x01, 0x00, 0x00, 0x8B, 0x89, 0x44,
    0x01, 0x00, 0x00, 0x53, 0x8B, 0x5C, 0x24, 0x14, 0x33, 0xD2, 0x3B, 0xC2, 0x55, 0x8B, 0x6C, 0x24,
    0x14, 0x89, 0x4C, 0x24, 0x0C, 0x76, 0x7C, 0x3B, 0xDA, 0x7E, 0x78, 0x3B, 0xCA, 0x89, 0x54, 0x24,
    0x08, 0x7E, 0x70, 0x56, 0x57, 0x8B, 0xF8, 0x3B, 0xD3, 0x8B, 0xC2, 0x7D, 0x50, 0x8B, 0x37, 0x8D,
    0x0C, 0x92, 0x8D, 0x4C, 0x8D, 0x04, 0x39, 0x31, 0x74, 0x0C, 0x83, 0xC0, 0x01, 0x83, 0xC1, 0x14,
    0x3B, 0xC3, 0x7C, 0xF2, 0xEB, 0x37, 0x3B, 0xC3, 0x7D, 0x33, 0x8D, 0x0C, 0x80, 0x39, 0x74, 0x8D,
    0x04, 0x8D, 0x4C, 0x8D, 0x00, 0x75, 0x26, 0x83, 0x79, 0x08, 0xFF, 0x75, 0x12, 0x8B, 0x54, 0x24,
    0x24, 0x66, 0x8B, 0x52, 0x08, 0x66, 0x89, 0x11, 0x8B, 0x54, 0x24, 0x10, 0x89, 0x51, 0x08, 0x8B,
    0x51, 0x0C, 0x89, 0x57, 0x04, 0x8B, 0x49, 0x10, 0x89, 0x4F, 0x08, 0x8B, 0xD0, 0x8B, 0x44, 0x24,
    0x10, 0x83, 0xC0, 0x01, 0x83, 0xC7, 0x28, 0x3B, 0x44, 0x24, 0x14, 0x89, 0x44, 0x24, 0x10, 0x7C,
    0x96, 0x5F, 0x5E, 0x5D, 0x5B, 0x83, 0xC4, 0x08, 0xC3,
];
const HULL_BY_HANDLE_BODY: [u8; 39] = [
    0x83, 0xF9, 0xFF, 0x57, 0x74, 0x1F, 0x8B, 0xC1, 0x25, 0xFF, 0x0F, 0x00, 0x00, 0x8D, 0x3C, 0x80,
    0x39, 0x0C, 0xFD, 0xC0, 0xE0, 0xDE, 0x02, 0x8D, 0x3C, 0xFD, 0xB8, 0xE0, 0xDE, 0x02, 0x75, 0x05,
    0xE8, 0xDB, 0xCC, 0xFF, 0xFF, 0x5F, 0xC3,
];
const HULL_BY_HANDLE_BODY_CALLS: [usize; 1] = [0x20];
const LINK_CLOSEST_BODY: [u8; 399] = [
    0x8A, 0x51, 0x18, 0x83, 0xEC, 0x34, 0xF6, 0xC2, 0x02, 0x0F, 0x84, 0x93, 0x00, 0x00, 0x00, 0xF6,
    0xC2, 0x01, 0xD9, 0x41, 0x0C, 0xD8, 0x21, 0xD9, 0x5C, 0x24, 0x28, 0xD9, 0x41, 0x10, 0xD8, 0x61,
    0x04, 0xD9, 0x5C, 0x24, 0x2C, 0xD9, 0x41, 0x14, 0xD8, 0x61, 0x08, 0xD9, 0x5C, 0x24, 0x10, 0xD9,
    0x44, 0x24, 0x28, 0xD9, 0xE0, 0xD9, 0x5C, 0x24, 0x18, 0xD9, 0x00, 0xD8, 0x21, 0x0F, 0x84, 0xAC,
    0x00, 0x00, 0x00, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x40, 0x04, 0xD8, 0x61, 0x04, 0xD9, 0x5C, 0x24,
    0x08, 0xD9, 0x40, 0x08, 0xD8, 0x61, 0x08, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x04, 0xD9,
    0x44, 0x24, 0x10, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9, 0x44, 0x24, 0x08, 0xD9, 0x44, 0x24, 0x2C, 0xD9,
    0xC0, 0xDE, 0xCA, 0xD9, 0xCB, 0xDE, 0xC1, 0xD9, 0x44, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x18, 0xD9,
    0xC0, 0xDE, 0xCA, 0xD9, 0xCA, 0xDE, 0xC1, 0xD9, 0x1C, 0x24, 0xD9, 0x04, 0x24, 0xD9, 0xEE, 0xD8,
    0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x41, 0x75, 0x0E, 0xDD, 0xDA, 0xDD, 0xDA, 0xDD, 0xD9,
    0xDD, 0xD8, 0x32, 0xC0, 0x83, 0xC4, 0x34, 0xC3, 0xD9, 0x06, 0xD8, 0x21, 0xD9, 0x5C, 0x24, 0x04,
    0xD9, 0x46, 0x04, 0xD8, 0x61, 0x04, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x46, 0x08, 0xD8, 0x61, 0x08,
    0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x04, 0xDE, 0xCB, 0xD9, 0x44, 0x24, 0x08, 0xDE, 0xCC,
    0xD9, 0xCA, 0xDE, 0xC3, 0xD8, 0x4C, 0x24, 0x0C, 0xDE, 0xC2, 0xD9, 0xC9, 0xD9, 0x1C, 0x24, 0xD8,
    0x1C, 0x24, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x7B, 0xB9, 0xB0, 0x01, 0x83, 0xC4, 0x34, 0xC3, 0xD9,
    0x5C, 0x24, 0x1C, 0xD9, 0x40, 0x04, 0xD8, 0x61, 0x04, 0xD9, 0x5C, 0x24, 0x20, 0xD9, 0x40, 0x08,
    0xD8, 0x61, 0x08, 0xD9, 0x5C, 0x24, 0x24, 0xD9, 0x06, 0xD8, 0x21, 0xD9, 0x5C, 0x24, 0x04, 0xD9,
    0x46, 0x04, 0xD8, 0x61, 0x04, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x46, 0x08, 0xD8, 0x61, 0x08, 0xD9,
    0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x10, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9,
    0x44, 0x24, 0x08, 0xD9, 0x44, 0x24, 0x2C, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9, 0xCB, 0xDE, 0xC1, 0xD9,
    0x44, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x18, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9, 0xCA, 0xDE, 0xC1, 0xD9,
    0x1C, 0x24, 0xD9, 0x04, 0x24, 0xD9, 0x44, 0x24, 0x1C, 0xDE, 0xCB, 0xD9, 0x44, 0x24, 0x20, 0xDE,
    0xCC, 0xD9, 0xCA, 0xDE, 0xC3, 0xD8, 0x4C, 0x24, 0x24, 0xDE, 0xC2, 0xD9, 0xC9, 0xD9, 0x1C, 0x24,
    0xD8, 0x0C, 0x24, 0xDC, 0x1D, 0xA0, 0xBF, 0xE5, 0x00, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7A, 0x09,
    0xB8, 0x01, 0x00, 0x00, 0x00, 0x83, 0xC4, 0x34, 0xC3, 0x33, 0xC0, 0x83, 0xC4, 0x34, 0xC3,
];
const SEGMENT_INTERSECT_BODY: [u8; 281] = [
    0x83, 0xEC, 0x10, 0xD9, 0x06, 0x53, 0xD8, 0x21, 0x8B, 0x5C, 0x24, 0x18, 0xD9, 0x07, 0xD8, 0x22,
    0xD9, 0x47, 0x04, 0xD8, 0x62, 0x04, 0xD8, 0xCA, 0xD9, 0x46, 0x04, 0xD8, 0x61, 0x04, 0xD8, 0xCA,
    0xDE, 0xE9, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0xEE, 0xD9, 0xC0, 0xD9, 0x44, 0x24, 0x04, 0xDD, 0xE1,
    0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x44, 0x0F, 0x8B, 0xCD, 0x00, 0x00, 0x00, 0xD9, 0x01, 0xD8,
    0x22, 0xD9, 0x41, 0x04, 0xD8, 0x62, 0x04, 0xDE, 0xCC, 0xD9, 0x47, 0x04, 0xD8, 0x62, 0x04, 0xD8,
    0xC9, 0xDE, 0xEC, 0xD9, 0xCB, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x04, 0xD8, 0xF1, 0xD9,
    0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x04, 0xD8, 0xD2, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x0F, 0x8B,
    0x94, 0x00, 0x00, 0x00, 0xD9, 0xE8, 0xD8, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x0F, 0x8B, 0x85,
    0x00, 0x00, 0x00, 0xD9, 0x41, 0x04, 0xD8, 0x62, 0x04, 0xD8, 0xCD, 0xD9, 0x46, 0x04, 0xD8, 0x61,
    0x04, 0xDE, 0xCD, 0xDE, 0xE4, 0xD9, 0xCB, 0xD9, 0x5C, 0x24, 0x04, 0xD8, 0x7C, 0x24, 0x04, 0xD9,
    0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x04, 0xD8, 0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x05,
    0x7B, 0x5A, 0xD9, 0xE8, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7B, 0x51, 0xD9, 0xC9, 0xD9,
    0x5C, 0x24, 0x04, 0xD9, 0x46, 0x04, 0xD8, 0x61, 0x04, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x44, 0x24,
    0x04, 0xD8, 0xC9, 0xD9, 0x5C, 0x24, 0x0C, 0xD8, 0x4C, 0x24, 0x08, 0xD9, 0x5C, 0x24, 0x10, 0xD9,
    0x01, 0xD8, 0x44, 0x24, 0x0C, 0xD9, 0x5C, 0x24, 0x04, 0x8B, 0x44, 0x24, 0x04, 0xD9, 0x44, 0x24,
    0x10, 0xD8, 0x41, 0x04, 0x89, 0x03, 0xB0, 0x01, 0xD9, 0x5C, 0x24, 0x08, 0x8B, 0x4C, 0x24, 0x08,
    0x89, 0x4B, 0x04, 0x5B, 0x83, 0xC4, 0x10, 0xC3, 0xDD, 0xDB, 0xDD, 0xDA, 0xDD, 0xD8, 0xDD, 0xD8,
    0x32, 0xC0, 0xDD, 0xD8, 0x5B, 0x83, 0xC4, 0x10, 0xC3,
];
const QUERY_TREE_CB_BODY: [u8; 44] = [
    0x8B, 0x44, 0x24, 0x04, 0x8B, 0x54, 0x24, 0x08, 0x56, 0x8B, 0x30, 0x8B, 0x06, 0x8D, 0x4E, 0x1C,
    0x52, 0xE8, 0x2A, 0x92, 0xBA, 0xFF, 0x8B, 0x44, 0x24, 0x14, 0x50, 0x8B, 0x06, 0x8D, 0x4E, 0x22,
    0xE8, 0x1B, 0x92, 0xBA, 0xFF, 0x83, 0xC4, 0x08, 0xB0, 0x01, 0x5E, 0xC3,
];
const QUERY_TREE_CB_BODY_CALLS: [usize; 2] = [0x11, 0x20];
const QUERY_FILTER_BODY: [u8; 94] = [
    0x80, 0x3D, 0xCC, 0x8C, 0xFA, 0x02, 0x00, 0x8B, 0x42, 0x10, 0x74, 0x13, 0x8B, 0x0D, 0xC4, 0x8C,
    0xFA, 0x02, 0x56, 0x8B, 0xF0, 0x23, 0xF1, 0x3B, 0xF1, 0x5E, 0x74, 0x0B, 0xB0, 0x01, 0xC3, 0x85,
    0x05, 0xC4, 0x8C, 0xFA, 0x02, 0x74, 0xF5, 0x85, 0x05, 0xC0, 0x8C, 0xFA, 0x02, 0x75, 0xED, 0x8B,
    0x0D, 0xD0, 0x8C, 0xFA, 0x02, 0x83, 0xF9, 0xFF, 0x74, 0x0A, 0xC1, 0xE8, 0x1A, 0x83, 0xE0, 0x03,
    0x3B, 0xC1, 0x75, 0xD8, 0x8B, 0x0D, 0xD4, 0x8C, 0xFA, 0x02, 0x85, 0xC9, 0x74, 0x0D, 0x52, 0xE8,
    0x6C, 0x35, 0x00, 0x00, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x74, 0xC1, 0x32, 0xC0, 0xC3,
];
const QUERY_FILTER_BODY_CALLS: [usize; 1] = [0x4f];
const QUERY_FIRST_HIT_BODY: [u8; 65] = [
    0x8B, 0x44, 0x24, 0x04, 0x56, 0x8B, 0x30, 0x8B, 0xD6, 0xE8, 0x92, 0xFF, 0xFF, 0xFF, 0x84, 0xC0,
    0x74, 0x04, 0xB0, 0x01, 0x5E, 0xC3, 0x8B, 0x0D, 0x28, 0x8D, 0xFA, 0x02, 0x8B, 0x15, 0x24, 0x8D,
    0xFA, 0x02, 0x89, 0x34, 0x8A, 0xA1, 0x28, 0x8D, 0xFA, 0x02, 0x83, 0xC0, 0x01, 0x33, 0xC9, 0x3B,
    0x05, 0xC8, 0x8C, 0xFA, 0x02, 0xA3, 0x28, 0x8D, 0xFA, 0x02, 0x0F, 0x9C, 0xC1, 0x8A, 0xC1, 0x5E,
    0xC3,
];
const QUERY_FIRST_HIT_BODY_CALLS: [usize; 1] = [0x9];
const ROAD_PROBE_BODY: [u8; 133] = [
    0xA1, 0x64, 0x5B, 0x22, 0x02, 0x33, 0xC9, 0x3B, 0xC1, 0x74, 0x77, 0x39, 0x88, 0x84, 0x00, 0x00,
    0x00, 0x74, 0x6F, 0x89, 0x15, 0x24, 0x8D, 0xFA, 0x02, 0x8B, 0x54, 0x24, 0x0C, 0x89, 0x0D, 0x28,
    0x8D, 0xFA, 0x02, 0x89, 0x15, 0xC4, 0x8C, 0xFA, 0x02, 0x8B, 0x54, 0x24, 0x08, 0x89, 0x0D, 0xD4,
    0x8C, 0xFA, 0x02, 0x68, 0xB0, 0x9A, 0xA8, 0x00, 0xC7, 0x05, 0xC8, 0x8C, 0xFA, 0x02, 0x20, 0x00,
    0x00, 0x00, 0xC7, 0x05, 0xC0, 0x8C, 0xFA, 0x02, 0x00, 0x01, 0x00, 0x00, 0xC6, 0x05, 0xCC, 0x8C,
    0xFA, 0x02, 0x01, 0xC7, 0x05, 0xD0, 0x8C, 0xFA, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0x8B, 0x80, 0x84,
    0x00, 0x00, 0x00, 0x8B, 0x08, 0x68, 0x20, 0x9A, 0xA8, 0x00, 0x51, 0x8B, 0x4C, 0x24, 0x10, 0x52,
    0x8B, 0x50, 0x08, 0x51, 0x52, 0xE8, 0x66, 0xCD, 0x16, 0x00, 0xA1, 0x28, 0x8D, 0xFA, 0x02, 0x89,
    0x06, 0xC3, 0x89, 0x0E, 0xC3,
];
const ROAD_PROBE_BODY_CALLS: [usize; 1] = [0x75];
const FREE_PATH_LISTS_BODY: [u8; 60] = [
    0x53, 0x8B, 0x5C, 0x24, 0x08, 0x8B, 0x83, 0x58, 0x04, 0x00, 0x00, 0x56, 0x57, 0x8D, 0xBB, 0x58,
    0x04, 0x00, 0x00, 0x85, 0xC0, 0x74, 0x17, 0x8B, 0x08, 0x8B, 0xF1, 0x2B, 0x37, 0x8B, 0xD7, 0xF7,
    0xDE, 0x1B, 0xF6, 0x23, 0xF1, 0xE8, 0x76, 0x6B, 0xFF, 0xFF, 0x8B, 0xC6, 0xEB, 0xE5, 0x5F, 0x5E,
    0x8D, 0x83, 0x5C, 0x04, 0x00, 0x00, 0x5B, 0xE9, 0x94, 0x23, 0xEF, 0xFF,
];
const FREE_PATH_LISTS_BODY_CALLS: [usize; 1] = [0x25];
const ROUTE_REFILL_BODY: [u8; 105] = [
    0x55, 0x33, 0xED, 0x39, 0x2F, 0x56, 0x8B, 0xF0, 0x74, 0x5C, 0x53, 0xE8, 0xB0, 0x71, 0x00, 0x00,
    0x33, 0xDB, 0x8B, 0x07, 0x3B, 0xC5, 0x74, 0x4D, 0x8B, 0x48, 0x1C, 0x3B, 0xC8, 0x75, 0x0A, 0x89,
    0x68, 0x1C, 0x89, 0x68, 0x20, 0x89, 0x2F, 0xEB, 0x22, 0x89, 0x0F, 0x8B, 0x48, 0x20, 0x3B, 0xCD,
    0x74, 0x06, 0x8B, 0x50, 0x1C, 0x89, 0x51, 0x1C, 0x8B, 0x48, 0x1C, 0x3B, 0xCD, 0x74, 0x06, 0x8B,
    0x50, 0x20, 0x89, 0x51, 0x20, 0x89, 0x68, 0x1C, 0x89, 0x68, 0x20, 0x6A, 0x01, 0x55, 0x50, 0x89,
    0x40, 0x1C, 0x89, 0x40, 0x20, 0xE8, 0xA6, 0x71, 0x00, 0x00, 0x83, 0xC3, 0x01, 0x83, 0xC4, 0x0C,
    0x83, 0xFB, 0x03, 0x7C, 0xAD, 0x5B, 0x5E, 0x5D, 0xC3,
];
const ROUTE_REFILL_BODY_CALLS: [usize; 2] = [0xb, 0x55];
const PATH_MARK_ENDS_BODY: [u8; 71] = [
    0x51, 0x57, 0x8B, 0xC6, 0xE8, 0x47, 0xEB, 0xFF, 0xFF, 0x8B, 0x06, 0x83, 0xC4, 0x04, 0x85, 0xC0,
    0x74, 0x33, 0x8B, 0x40, 0x04, 0x80, 0x48, 0x37, 0x01, 0x8B, 0x06, 0x85, 0xC0, 0x74, 0x05, 0x8B,
    0x40, 0x04, 0xEB, 0x02, 0x33, 0xC0, 0x80, 0x48, 0x37, 0x02, 0xF6, 0x47, 0x09, 0x10, 0x74, 0x15,
    0x83, 0x3E, 0x00, 0x74, 0x10, 0x6A, 0x00, 0x6A, 0x00, 0x8D, 0x47, 0x08, 0x56, 0xE8, 0x7E, 0xDE,
    0xFF, 0xFF, 0x83, 0xC4, 0x0C, 0x59, 0xC3,
];
const PATH_MARK_ENDS_BODY_CALLS: [usize; 2] = [0x4, 0x3d];
const GOAL_INSTALL_BODY: [u8; 69] = [
    0x51, 0x53, 0x8B, 0x5C, 0x24, 0x0C, 0x0F, 0xB7, 0x53, 0x5C, 0x66, 0x85, 0xD2, 0x56, 0x57, 0x8B,
    0xF0, 0x74, 0x05, 0xE8, 0x38, 0x51, 0xB5, 0xFF, 0x85, 0xF6, 0x8B, 0x44, 0x24, 0x18, 0x89, 0x43,
    0x24, 0x74, 0x0A, 0x8D, 0x7B, 0x28, 0xB9, 0x0D, 0x00, 0x00, 0x00, 0xF3, 0xA5, 0x66, 0x8B, 0x4C,
    0x24, 0x1C, 0x6A, 0x00, 0x53, 0x66, 0x89, 0x4B, 0x5C, 0xE8, 0x82, 0xD3, 0xFF, 0xFF, 0x5F, 0x5E,
    0xB0, 0x01, 0x5B, 0x59, 0xC3,
];
const GOAL_INSTALL_BODY_CALLS: [usize; 2] = [0x13, 0x39];
// @@R4_BODIES_BEGIN
const SPLINE_ARC_LEN_BODY: [u8; 291] = [
    0x83, 0xEC, 0x30, 0xD9, 0x44, 0x24, 0x40, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x3C, 0xD9, 0x44, 0x24,
    0x3C, 0x0F, 0x57, 0xC9, 0xD9, 0xC0, 0x53, 0xDE, 0xEA, 0x8B, 0x5C, 0x24, 0x38, 0xDB, 0x44, 0x24,
    0x3C, 0x56, 0x57, 0x8B, 0x7C, 0x24, 0x44, 0xDE, 0xFA, 0x51, 0x8D, 0x74, 0x24, 0x28, 0x8B, 0xC3,
    0xF3, 0x0F, 0x11, 0x44, 0x24, 0x44, 0xF3, 0x0F, 0x11, 0x4C, 0x24, 0x48, 0xD9, 0xC9, 0xD9, 0x5C,
    0x24, 0x14, 0xD9, 0x1C, 0x24, 0xE8, 0xF6, 0xF3, 0xFF, 0xFF, 0x85, 0xFF, 0x0F, 0x8E, 0xC5, 0x00,
    0x00, 0x00, 0xD9, 0x44, 0x24, 0x40, 0xD8, 0x44, 0x24, 0x10, 0xD9, 0x44, 0x24, 0x4C, 0xDB, 0xF1,
    0x76, 0x04, 0xDD, 0xD8, 0xEB, 0x02, 0xDD, 0xD9, 0xD9, 0x5C, 0x24, 0x48, 0x51, 0xD9, 0x44, 0x24,
    0x4C, 0x8D, 0x74, 0x24, 0x1C, 0x8B, 0xC3, 0xD9, 0x1C, 0x24, 0xE8, 0xC1, 0xF3, 0xFF, 0xFF, 0xD9,
    0x44, 0x24, 0x18, 0xD8, 0x64, 0x24, 0x24, 0x51, 0xD9, 0x5C, 0x24, 0x34, 0xD9, 0x44, 0x24, 0x20,
    0xD8, 0x64, 0x24, 0x2C, 0xD9, 0x5C, 0x24, 0x38, 0xD9, 0x44, 0x24, 0x24, 0xD8, 0x64, 0x24, 0x30,
    0xD9, 0x5C, 0x24, 0x3C, 0xD9, 0x44, 0x24, 0x38, 0xD9, 0x44, 0x24, 0x34, 0xD9, 0x44, 0x24, 0x3C,
    0xD9, 0xC1, 0xDE, 0xCA, 0xD9, 0xC2, 0xDE, 0xCB, 0xD9, 0xC9, 0xDE, 0xC2, 0xDC, 0xC8, 0xDE, 0xC1,
    0xD9, 0x5C, 0x24, 0x18, 0xD9, 0x44, 0x24, 0x18, 0xD9, 0x1C, 0x24, 0xE8, 0x80, 0xA4, 0x80, 0xFF,
    0xD8, 0x44, 0x24, 0x48, 0x8B, 0x44, 0x24, 0x1C, 0x8B, 0x4C, 0x24, 0x20, 0x8B, 0x54, 0x24, 0x24,
    0xF3, 0x0F, 0x10, 0x44, 0x24, 0x4C, 0xD9, 0x5C, 0x24, 0x48, 0x83, 0xC4, 0x04, 0x83, 0xEF, 0x01,
    0xF3, 0x0F, 0x11, 0x44, 0x24, 0x40, 0x89, 0x44, 0x24, 0x24, 0x89, 0x4C, 0x24, 0x28, 0x89, 0x54,
    0x24, 0x2C, 0x0F, 0x85, 0x4A, 0xFF, 0xFF, 0xFF, 0xF3, 0x0F, 0x10, 0x44, 0x24, 0x44, 0x5F, 0x5E,
    0x5B, 0x83, 0xC4, 0x30, 0xC2, 0x10, 0x00, 0x5F, 0x5E, 0x0F, 0x28, 0xC1, 0x5B, 0x83, 0xC4, 0x30,
    0xC2, 0x10, 0x00,
];
const SPLINE_ARC_LEN_BODY_CALLS: [usize; 3] = [0x45, 0x7a, 0xcb];
const SPLINE_PARAM_DIST_BODY: [u8; 670] = [
    0x83, 0xEC, 0x38, 0x8B, 0x47, 0x0C, 0x83, 0xE8, 0x01, 0x89, 0x44, 0x24, 0x14, 0xDB, 0x44, 0x24,
    0x14, 0x56, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0xEE,
    0xD9, 0x44, 0x24, 0x40, 0xD8, 0xD1, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x7A, 0x07, 0xDD, 0xD8, 0x5E,
    0x83, 0xC4, 0x38, 0xC3, 0x85, 0xC9, 0xD9, 0x44, 0x24, 0x08, 0x74, 0x08, 0xD9, 0x01, 0xD9, 0x5C,
    0x24, 0x18, 0xEB, 0x30, 0x83, 0xEC, 0x08, 0xDD, 0xD9, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x1C, 0x24,
    0x6A, 0x05, 0x57, 0xE8, 0x48, 0x53, 0x1E, 0x00, 0xF3, 0x0F, 0x11, 0x44, 0x24, 0x18, 0xD9, 0x44,
    0x24, 0x18, 0xD9, 0x5C, 0x24, 0x18, 0xD9, 0x44, 0x24, 0x40, 0xD9, 0x44, 0x24, 0x08, 0xD9, 0xEE,
    0xD9, 0xCA, 0xD9, 0xC9, 0xD9, 0x44, 0x24, 0x18, 0xD8, 0xD2, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x7A,
    0x0B, 0xDD, 0xDB, 0xDD, 0xD9, 0xDD, 0xD9, 0x5E, 0x83, 0xC4, 0x38, 0xC3, 0xD9, 0xCB, 0xD9, 0x5C,
    0x24, 0x18, 0xD9, 0x5C, 0x24, 0x14, 0xDE, 0xF1, 0xD9, 0xE8, 0xD8, 0xD1, 0xDF, 0xE0, 0xF6, 0xC4,
    0x41, 0x75, 0x04, 0xDD, 0xD8, 0xEB, 0x02, 0xDD, 0xD9, 0xD9, 0x5C, 0x24, 0x1C, 0x51, 0xD9, 0x44,
    0x24, 0x20, 0x8D, 0x4C, 0x24, 0x30, 0xD8, 0x4C, 0x24, 0x08, 0x8B, 0xC7, 0xD9, 0x5C, 0x24, 0x20,
    0xD9, 0x44, 0x24, 0x20, 0xD9, 0x1C, 0x24, 0xE8, 0xF4, 0x48, 0x1E, 0x00, 0xD9, 0x44, 0x24, 0x2C,
    0x51, 0xD9, 0x44, 0x24, 0x34, 0xD9, 0x44, 0x24, 0x38, 0xD9, 0x44, 0x24, 0x44, 0xDD, 0x5C, 0x24,
    0x24, 0xD9, 0xC1, 0xDE, 0xCA, 0xD9, 0xC2, 0xDE, 0xCB, 0xD9, 0xC9, 0xDE, 0xC2, 0xDC, 0xC8, 0xDE,
    0xC1, 0xD9, 0x5C, 0x24, 0x20, 0xD9, 0x44, 0x24, 0x20, 0xD9, 0x1C, 0x24, 0xE8, 0xEF, 0xF7, 0x9E,
    0xFF, 0xDC, 0x7C, 0x24, 0x24, 0x83, 0xC4, 0x04, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x04,
    0xD9, 0x44, 0x24, 0x08, 0xD8, 0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x41, 0x74, 0x06, 0xD9,
    0x5C, 0x24, 0x04, 0xEB, 0x02, 0xDD, 0xD8, 0xD9, 0xEE, 0xD8, 0x54, 0x24, 0x04, 0xDF, 0xE0, 0xF6,
    0xC4, 0x05, 0x7B, 0x04, 0xD9, 0x54, 0x24, 0x04, 0x33, 0xF6, 0xD9, 0x44, 0x24, 0x04, 0x83, 0xEC,
    0x08, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x1C, 0x24, 0x6A, 0x05, 0x57, 0xE8, 0x50, 0x52, 0x1E, 0x00,
    0xF3, 0x0F, 0x11, 0x44, 0x24, 0x1C, 0xD9, 0x44, 0x24, 0x1C, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x44,
    0x24, 0x40, 0xD9, 0xC0, 0xD9, 0x44, 0x24, 0x08, 0xD9, 0xC0, 0xDE, 0xEA, 0xD9, 0xC9, 0xD9, 0x5C,
    0x24, 0x08, 0xD9, 0x44, 0x24, 0x08, 0xD9, 0xE1, 0xD9, 0x5C, 0x24, 0x20, 0xD9, 0x44, 0x24, 0x20,
    0xDC, 0x1D, 0xE8, 0x50, 0xDD, 0x00, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x0F, 0x8B, 0x00, 0x01, 0x00,
    0x00, 0xDE, 0xD9, 0xDF, 0xE0, 0xD9, 0x44, 0x24, 0x04, 0xF6, 0xC4, 0x41, 0x75, 0x06, 0xD9, 0x54,
    0x24, 0x14, 0xEB, 0x04, 0xD9, 0x54, 0x24, 0x18, 0xD9, 0x44, 0x24, 0x18, 0xD9, 0xC0, 0xD9, 0x44,
    0x24, 0x14, 0xD9, 0xC0, 0xDE, 0xEA, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x20, 0xD9, 0x44, 0x24, 0x20,
    0xD9, 0x44, 0x24, 0x44, 0xD8, 0xD1, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x24, 0xD9, 0xC9, 0xD9,
    0xE0, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7A, 0x1B, 0xDD, 0xDA, 0xDE, 0xC1, 0xDC, 0x0D,
    0x70, 0xBF, 0xE5, 0x00, 0xD9, 0x5C, 0x24, 0x40, 0xD9, 0x44, 0x24, 0x40, 0x5E, 0x83, 0xC4, 0x38,
    0xC3, 0xDD, 0xD9, 0xDD, 0xD8, 0xDD, 0xD9, 0x51, 0xDD, 0xD8, 0x8D, 0x4C, 0x24, 0x30, 0x8B, 0xC7,
    0xD9, 0x1C, 0x24, 0xE8, 0xB8, 0x47, 0x1E, 0x00, 0xD9, 0x44, 0x24, 0x2C, 0xD9, 0x44, 0x24, 0x30,
    0x51, 0xD9, 0x44, 0x24, 0x38, 0xD9, 0x44, 0x24, 0x0C, 0xDD, 0x5C, 0x24, 0x0C, 0xD9, 0xC1, 0xDE,
    0xCA, 0xD9, 0xC2, 0xDE, 0xCB, 0xD9, 0xC9, 0xDE, 0xC2, 0xDC, 0xC8, 0xDE, 0xC1, 0xD9, 0x5C, 0x24,
    0x24, 0xD9, 0x44, 0x24, 0x24, 0xD9, 0x1C, 0x24, 0xE8, 0xB3, 0xF6, 0x9E, 0xFF, 0xDC, 0x7C, 0x24,
    0x0C, 0x83, 0xC4, 0x04, 0xD8, 0x44, 0x24, 0x04, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x04,
    0xD9, 0x44, 0x24, 0x14, 0xD8, 0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x41, 0x74, 0x06, 0xD9,
    0x5C, 0x24, 0x04, 0xEB, 0x02, 0xDD, 0xD8, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x18, 0xD8,
    0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x05, 0x7B, 0x06, 0xD9, 0x5C, 0x24, 0x04, 0xEB, 0x02,
    0xDD, 0xD8, 0x83, 0xC6, 0x01, 0x83, 0xFE, 0x05, 0x7D, 0x0B, 0xD9, 0xEE, 0xE9, 0xA9, 0xFE, 0xFF,
    0xFF, 0xDD, 0xD8, 0xDD, 0xD8, 0xD9, 0x44, 0x24, 0x04, 0x5E, 0x83, 0xC4, 0x38, 0xC3,
];
const SPLINE_PARAM_DIST_BODY_CALLS: [usize; 6] = [0x53, 0xc7, 0xfc, 0x14b, 0x203, 0x238];
const SPLINE_PARAM_CHECKED_BODY: [u8; 95] = [
    0x83, 0xEC, 0x0C, 0x57, 0x8B, 0xF8, 0x85, 0xFF, 0x75, 0x0B, 0xD9, 0x05, 0x98, 0x79, 0xE8, 0x00,
    0x5F, 0x83, 0xC4, 0x0C, 0xC3, 0x8B, 0x47, 0x10, 0xC1, 0xE8, 0x13, 0xF6, 0xD0, 0x24, 0x01, 0x74,
    0x05, 0x8D, 0x4F, 0x14, 0xEB, 0x02, 0x33, 0xC9, 0xD9, 0x05, 0xFC, 0x09, 0xDD, 0x00, 0x83, 0xEC,
    0x08, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x1C, 0xD9, 0x1C, 0x24, 0xE8, 0x1F, 0xFD, 0xFF,
    0xFF, 0xD9, 0x5C, 0x24, 0x14, 0x83, 0xC4, 0x04, 0xD9, 0x44, 0x24, 0x10, 0x8B, 0xC7, 0xD9, 0x1C,
    0x24, 0xE8, 0xEA, 0x44, 0x1E, 0x00, 0xD9, 0x44, 0x24, 0x0C, 0x5F, 0x83, 0xC4, 0x0C, 0xC3,
];
const SPLINE_PARAM_CHECKED_BODY_CALLS: [usize; 2] = [0x3c, 0x51];
const SPLINE_CLOSEST_BODY: [u8; 52] = [
    0x51, 0x85, 0xFF, 0x75, 0x08, 0xD9, 0x05, 0x98, 0x79, 0xE8, 0x00, 0x59, 0xC3, 0x50, 0x57, 0xE8,
    0xDC, 0x53, 0x1E, 0x00, 0xF3, 0x0F, 0x11, 0x04, 0x24, 0xD9, 0x04, 0x24, 0x51, 0xD9, 0x5C, 0x24,
    0x04, 0x8B, 0xC7, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x1C, 0x24, 0xE8, 0xC1, 0x4B, 0x1E, 0x00, 0xD9,
    0x04, 0x24, 0x59, 0xC3,
];
const SPLINE_CLOSEST_BODY_CALLS: [usize; 2] = [0xf, 0x2a];
const SPLINE_CLOSEST_TAN_BODY: [u8; 70] = [
    0x51, 0x85, 0xFF, 0x75, 0x08, 0xD9, 0x05, 0x98, 0x79, 0xE8, 0x00, 0x59, 0xC3, 0x50, 0x57, 0xE8,
    0x5C, 0x53, 0x1E, 0x00, 0xF3, 0x0F, 0x11, 0x04, 0x24, 0xD9, 0x04, 0x24, 0x51, 0xD9, 0x5C, 0x24,
    0x04, 0x8B, 0xC7, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x1C, 0x24, 0xE8, 0x41, 0x4B, 0x1E, 0x00, 0xD9,
    0x04, 0x24, 0x51, 0x8B, 0x4C, 0x24, 0x0C, 0xD9, 0x1C, 0x24, 0x8B, 0xC7, 0xE8, 0x0F, 0x4D, 0x1E,
    0x00, 0xD9, 0x04, 0x24, 0x59, 0xC3,
];
const SPLINE_CLOSEST_TAN_BODY_CALLS: [usize; 3] = [0xf, 0x2a, 0x3c];
const SPLINE_CURVATURE_BODY: [u8; 238] = [
    0x83, 0xEC, 0x30, 0x85, 0xF6, 0x75, 0x0A, 0xD9, 0x05, 0x98, 0x79, 0xE8, 0x00, 0x83, 0xC4, 0x30,
    0xC3, 0xD9, 0x44, 0x24, 0x34, 0x51, 0x8D, 0x4C, 0x24, 0x1C, 0xD9, 0x1C, 0x24, 0x8B, 0xC6, 0xE8,
    0x9C, 0x46, 0x1E, 0x00, 0xD9, 0x44, 0x24, 0x34, 0x51, 0x8D, 0x54, 0x24, 0x28, 0xD9, 0x1C, 0x24,
    0x8B, 0xCE, 0xE8, 0x59, 0x49, 0x1E, 0x00, 0xD9, 0x44, 0x24, 0x18, 0xD9, 0x44, 0x24, 0x20, 0x51,
    0xD9, 0xC1, 0xDE, 0xCA, 0xD9, 0xEE, 0xDC, 0xC8, 0xDE, 0xC2, 0xDC, 0xC8, 0xDE, 0xC1, 0xD9, 0x5C,
    0x24, 0x04, 0xD9, 0x44, 0x24, 0x04, 0xD9, 0x1C, 0x24, 0xE8, 0x92, 0xF5, 0x9E, 0xFF, 0xD9, 0x5C,
    0x24, 0x04, 0xD9, 0x44, 0x24, 0x30, 0xD9, 0xC0, 0xD9, 0xEE, 0xDC, 0xC9, 0xD9, 0x44, 0x24, 0x24,
    0xD9, 0xC0, 0xD8, 0xCA, 0xDE, 0xEB, 0xD9, 0xCA, 0xD9, 0x5C, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x28,
    0xD9, 0xC0, 0xDE, 0xCB, 0xD9, 0x44, 0x24, 0x1C, 0xD9, 0xC0, 0xDE, 0xCD, 0xD9, 0xCB, 0xDE, 0xE4,
    0xD9, 0xCB, 0xD9, 0x5C, 0x24, 0x10, 0xDC, 0xC9, 0xDE, 0xCA, 0xDE, 0xE1, 0xD9, 0x5C, 0x24, 0x14,
    0xD9, 0x44, 0x24, 0x0C, 0xD9, 0x44, 0x24, 0x10, 0xD9, 0x44, 0x24, 0x14, 0xD9, 0x44, 0x24, 0x04,
    0xDD, 0x5C, 0x24, 0x0C, 0xD9, 0xC1, 0xDE, 0xCA, 0xD9, 0xC2, 0xDE, 0xCB, 0xD9, 0xC9, 0xDE, 0xC2,
    0xDC, 0xC8, 0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x44, 0x24, 0x08, 0xD9, 0x1C, 0x24, 0xE8,
    0x1C, 0xF5, 0x9E, 0xFF, 0xDD, 0x44, 0x24, 0x0C, 0x83, 0xC4, 0x04, 0xDC, 0xC8, 0xD8, 0x0C, 0x24,
    0xDE, 0xF9, 0xD9, 0x5C, 0x24, 0x04, 0xD9, 0x44, 0x24, 0x04, 0x83, 0xC4, 0x30, 0xC3,
];
const SPLINE_CURVATURE_BODY_CALLS: [usize; 4] = [0x1f, 0x32, 0x59, 0xcf];
const TRI_POINT_INSIDE_BODY: [u8; 134] = [
    0x83, 0xEC, 0x18, 0x53, 0x56, 0x8B, 0xF1, 0x57, 0x56, 0x8D, 0x54, 0x24, 0x1C, 0x8D, 0x4C, 0x24,
    0x14, 0x8B, 0xF8, 0xE8, 0x98, 0x1A, 0xAF, 0xFF, 0xD9, 0x07, 0xD9, 0x44, 0x24, 0x14, 0x83, 0xC4,
    0x04, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x74, 0x53, 0xD9, 0x47, 0x04, 0xD9, 0x44, 0x24,
    0x14, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x74, 0x43, 0xD9, 0x07, 0xD9, 0x44, 0x24, 0x18,
    0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7B, 0x34, 0xD9, 0x47, 0x04, 0xD9, 0x44, 0x24, 0x1C,
    0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7B, 0x24, 0x33, 0xDB, 0xEB, 0x03, 0x8D, 0x49, 0x00,
    0x8B, 0xC3, 0xE8, 0xC9, 0xF5, 0xFF, 0xFF, 0x83, 0xF8, 0x02, 0x75, 0x11, 0x83, 0xC3, 0x01, 0x83,
    0xFB, 0x03, 0x7C, 0xEC, 0xB0, 0x01, 0x5F, 0x5E, 0x5B, 0x83, 0xC4, 0x18, 0xC3, 0x5F, 0x5E, 0x32,
    0xC0, 0x5B, 0x83, 0xC4, 0x18, 0xC3,
];
const TRI_POINT_INSIDE_BODY_CALLS: [usize; 2] = [0x13, 0x62];
const TRI_HEIGHT_BODY: [u8; 119] = [
    0x83, 0xEC, 0x14, 0x8B, 0x41, 0x08, 0x53, 0x8B, 0x5C, 0x24, 0x1C, 0x56, 0x57, 0x8B, 0x39, 0x8B,
    0x49, 0x04, 0x57, 0x8D, 0x74, 0x24, 0x14, 0xE8, 0x24, 0xA8, 0x1D, 0x00, 0x83, 0xC4, 0x04, 0xE8,
    0x5C, 0x9B, 0x1D, 0x00, 0xD9, 0x47, 0x04, 0xD9, 0x44, 0x24, 0x14, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9,
    0x44, 0x24, 0x10, 0xD9, 0xC0, 0xD8, 0x0F, 0xDE, 0xC3, 0xD9, 0x47, 0x08, 0x5F, 0xD9, 0x44, 0x24,
    0x14, 0x5E, 0xD9, 0xC0, 0xDE, 0xCA, 0xD9, 0xCC, 0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x1C, 0xD9, 0x44,
    0x24, 0x1C, 0xDC, 0x0D, 0x80, 0xC1, 0xE5, 0x00, 0xD9, 0x5C, 0x24, 0x14, 0xD9, 0x43, 0x08, 0xDE,
    0xCB, 0xD8, 0x0B, 0xDE, 0xC2, 0xD9, 0x44, 0x24, 0x14, 0xDE, 0xC2, 0xDE, 0xF9, 0xD9, 0xE0, 0xD9,
    0x5B, 0x04, 0x5B, 0x83, 0xC4, 0x14, 0xC3,
];
const TRI_HEIGHT_BODY_CALLS: [usize; 2] = [0x17, 0x1f];
const TRI_CLOSEST_BODY: [u8; 634] = [
    0x83, 0xEC, 0x54, 0x53, 0x55, 0x8B, 0x6C, 0x24, 0x64, 0x85, 0xED, 0x56, 0x57, 0x8B, 0xF8, 0x75,
    0x1D, 0x8B, 0x44, 0x24, 0x68, 0x8B, 0x0D, 0xDC, 0xA6, 0x52, 0x02, 0x8B, 0x15, 0xE0, 0xA6, 0x52,
    0x02, 0x89, 0x08, 0x89, 0x50, 0x04, 0x5F, 0x5E, 0x5D, 0x5B, 0x83, 0xC4, 0x54, 0xC3, 0xD9, 0x05,
    0x98, 0x79, 0xE8, 0x00, 0xC7, 0x44, 0x24, 0x14, 0xFF, 0xFF, 0xFF, 0xFF, 0xD9, 0x5C, 0x24, 0x6C,
    0x33, 0xDB, 0x8B, 0xC3, 0x8B, 0xF5, 0xE8, 0x05, 0xB2, 0x00, 0x00, 0x83, 0xF8, 0x01, 0x0F, 0x85,
    0xB3, 0x00, 0x00, 0x00, 0x8B, 0x44, 0x9D, 0x00, 0x8B, 0x08, 0x8B, 0x50, 0x04, 0x8B, 0x40, 0x08,
    0x89, 0x44, 0x24, 0x50, 0x89, 0x54, 0x24, 0x4C, 0x89, 0x4C, 0x24, 0x48, 0xD9, 0x44, 0x24, 0x48,
    0x8D, 0x43, 0x01, 0xD9, 0x5C, 0x24, 0x40, 0x99, 0xD9, 0x44, 0x24, 0x50, 0xB9, 0x03, 0x00, 0x00,
    0x00, 0xD9, 0x5C, 0x24, 0x44, 0xF7, 0xF9, 0x8D, 0x74, 0x24, 0x28, 0x8B, 0x54, 0x95, 0x00, 0x8B,
    0x02, 0x8B, 0x4A, 0x04, 0x8B, 0x52, 0x08, 0x89, 0x44, 0x24, 0x54, 0xD9, 0x44, 0x24, 0x54, 0xD9,
    0x5C, 0x24, 0x38, 0x89, 0x54, 0x24, 0x5C, 0xD9, 0x44, 0x24, 0x5C, 0x89, 0x4C, 0x24, 0x58, 0x8D,
    0x54, 0x24, 0x38, 0xD9, 0x5C, 0x24, 0x3C, 0x8D, 0x4C, 0x24, 0x40, 0xE8, 0x10, 0x2A, 0x1E, 0x00,
    0xD9, 0x44, 0x24, 0x28, 0xD8, 0x27, 0xD9, 0x5C, 0x24, 0x30, 0xD9, 0x44, 0x24, 0x2C, 0xD8, 0x67,
    0x04, 0xD9, 0x5C, 0x24, 0x34, 0xD9, 0x44, 0x24, 0x34, 0xD9, 0x44, 0x24, 0x30, 0xDC, 0xC8, 0xD9,
    0xC1, 0xDE, 0xCA, 0xDE, 0xC1, 0xD9, 0x5C, 0x24, 0x1C, 0xD9, 0x44, 0x24, 0x1C, 0xD9, 0x44, 0x24,
    0x6C, 0xD8, 0xD1, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x74, 0x4C, 0xD9, 0xEE, 0xDE, 0xD9, 0xDF, 0xE0,
    0xF6, 0xC4, 0x41, 0x74, 0x43, 0xDD, 0xD8, 0x83, 0xC3, 0x01, 0x83, 0xFB, 0x03, 0x0F, 0x8C, 0x2F,
    0xFF, 0xFF, 0xFF, 0x83, 0x7C, 0x24, 0x14, 0x00, 0x0F, 0x8C, 0x46, 0x01, 0x00, 0x00, 0x8D, 0x44,
    0x24, 0x20, 0x8B, 0xCD, 0xE8, 0xF7, 0xBA, 0x00, 0x00, 0x84, 0xC0, 0x74, 0x35, 0x8B, 0x44, 0x24,
    0x68, 0x8B, 0x74, 0x24, 0x20, 0x8B, 0x7C, 0x24, 0x24, 0x89, 0x30, 0x89, 0x78, 0x04, 0x5F, 0x5E,
    0x5D, 0x5B, 0x83, 0xC4, 0x54, 0xC3, 0xDD, 0xD8, 0x8B, 0x44, 0x24, 0x28, 0xD9, 0x5C, 0x24, 0x6C,
    0x8B, 0x4C, 0x24, 0x2C, 0x89, 0x5C, 0x24, 0x14, 0x89, 0x44, 0x24, 0x20, 0x89, 0x4C, 0x24, 0x24,
    0xEB, 0xA5, 0x8B, 0xD5, 0x8D, 0x74, 0x24, 0x54, 0xE8, 0x43, 0xBB, 0x00, 0x00, 0xD9, 0x44, 0x24,
    0x54, 0xD9, 0x54, 0x24, 0x28, 0xD9, 0x44, 0x24, 0x5C, 0xD9, 0x54, 0x24, 0x2C, 0xD9, 0x44, 0x24,
    0x20, 0xDE, 0xEA, 0xD9, 0xC9, 0xD9, 0x5C, 0x24, 0x14, 0xD8, 0x64, 0x24, 0x24, 0xD9, 0x5C, 0x24,
    0x18, 0xD9, 0x44, 0x24, 0x18, 0xD9, 0x44, 0x24, 0x14, 0xDC, 0xC8, 0xD9, 0xC1, 0xDE, 0xCA, 0xDE,
    0xC1, 0xD9, 0x5C, 0x24, 0x6C, 0xD9, 0x44, 0x24, 0x6C, 0xD8, 0x1D, 0xC0, 0x32, 0xDD, 0x00, 0xDF,
    0xE0, 0xF6, 0xC4, 0x41, 0x0F, 0x85, 0x91, 0x00, 0x00, 0x00, 0x8D, 0x74, 0x24, 0x14, 0xE8, 0x9D,
    0x20, 0x1E, 0x00, 0xD9, 0x5C, 0x24, 0x1C, 0xD9, 0xEE, 0xD9, 0x5C, 0x24, 0x6C, 0x8D, 0x49, 0x00,
    0xD9, 0x44, 0x24, 0x6C, 0xDC, 0x05, 0xF0, 0xC4, 0xE5, 0x00, 0xD9, 0x5C, 0x24, 0x6C, 0xD9, 0x44,
    0x24, 0x6C, 0xD9, 0x44, 0x24, 0x1C, 0xD8, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7B, 0x5A, 0xD9,
    0x44, 0x24, 0x14, 0x8D, 0x44, 0x24, 0x40, 0xD8, 0xC9, 0x8B, 0xCD, 0xD9, 0x5C, 0x24, 0x30, 0xD8,
    0x4C, 0x24, 0x18, 0xD9, 0x5C, 0x24, 0x34, 0xD9, 0x44, 0x24, 0x30, 0xD8, 0x44, 0x24, 0x20, 0xD9,
    0x5C, 0x24, 0x38, 0x8B, 0x74, 0x24, 0x38, 0xD9, 0x44, 0x24, 0x34, 0x89, 0x74, 0x24, 0x40, 0xD8,
    0x44, 0x24, 0x24, 0xD9, 0x5C, 0x24, 0x3C, 0x8B, 0x7C, 0x24, 0x3C, 0x89, 0x7C, 0x24, 0x44, 0xE8,
    0xEC, 0xB9, 0x00, 0x00, 0x84, 0xC0, 0x74, 0x98, 0x8B, 0x44, 0x24, 0x68, 0x89, 0x30, 0x89, 0x78,
    0x04, 0x5F, 0x5E, 0x5D, 0x5B, 0x83, 0xC4, 0x54, 0xC3, 0xDD, 0xD8, 0x8B, 0x44, 0x24, 0x68, 0x8B,
    0x74, 0x24, 0x28, 0x8B, 0x7C, 0x24, 0x2C, 0x89, 0x30, 0x89, 0x78, 0x04, 0x5F, 0x5E, 0x5D, 0x5B,
    0x83, 0xC4, 0x54, 0xC3, 0x8B, 0x37, 0x8B, 0x7F, 0x04, 0x8B, 0x44, 0x24, 0x68, 0x89, 0x78, 0x04,
    0x5F, 0x89, 0x30, 0x5E, 0x5D, 0x5B, 0x83, 0xC4, 0x54, 0xC3,
];
const TRI_CLOSEST_BODY_CALLS: [usize; 6] = [0x46, 0xbb, 0x124, 0x168, 0x1be, 0x22f];
const CELL_PROJECT_BODY: [u8; 136] = [
    0x55, 0x8B, 0xEC, 0x83, 0xE4, 0xF8, 0x83, 0xEC, 0x18, 0x85, 0xFF, 0x75, 0x20, 0xD9, 0x05, 0xD0,
    0xA6, 0x52, 0x02, 0x8B, 0xC6, 0xD9, 0x1E, 0xD9, 0x05, 0xD4, 0xA6, 0x52, 0x02, 0xD9, 0x5E, 0x04,
    0xD9, 0x05, 0xD8, 0xA6, 0x52, 0x02, 0xD9, 0x5E, 0x08, 0x8B, 0xE5, 0x5D, 0xC3, 0xD9, 0x00, 0x57,
    0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x40, 0x08, 0x8D, 0x44, 0x24, 0x14, 0x50, 0xD9, 0x5C, 0x24, 0x10,
    0x8D, 0x44, 0x24, 0x0C, 0xE8, 0x47, 0x00, 0x00, 0x00, 0xD9, 0x44, 0x24, 0x18, 0xD9, 0x5C, 0x24,
    0x0C, 0x8D, 0x4C, 0x24, 0x0C, 0xD9, 0xEE, 0x51, 0xD9, 0x5C, 0x24, 0x14, 0x8B, 0xCF, 0xD9, 0x44,
    0x24, 0x20, 0xD9, 0x5C, 0x24, 0x18, 0xE8, 0x15, 0x03, 0x00, 0x00, 0xD9, 0x44, 0x24, 0x10, 0xD9,
    0x1E, 0x83, 0xC4, 0x0C, 0xD9, 0x44, 0x24, 0x08, 0x8B, 0xC6, 0xD9, 0x5E, 0x04, 0xD9, 0x44, 0x24,
    0x0C, 0xD9, 0x5E, 0x08, 0x8B, 0xE5, 0x5D, 0xC3,
];
const CELL_PROJECT_BODY_CALLS: [usize; 2] = [0x44, 0x66];
const LANE_WALK_FWD_BODY: [u8; 214] = [
    0xD9, 0xEE, 0xD8, 0x5C, 0x24, 0x0C, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x0F, 0x84, 0xC4, 0x00, 0x00,
    0x00, 0x56, 0x8B, 0x74, 0x24, 0x08, 0xB8, 0x00, 0x00, 0x00, 0x10, 0x85, 0x46, 0x10, 0x0F, 0x85,
    0xB0, 0x00, 0x00, 0x00, 0x09, 0x46, 0x10, 0xA1, 0x28, 0x8D, 0xFA, 0x02, 0x3B, 0x05, 0xC8, 0x8C,
    0xFA, 0x02, 0x0F, 0x8D, 0x9C, 0x00, 0x00, 0x00, 0x80, 0x3D, 0x20, 0x8D, 0xFA, 0x02, 0x00, 0x74,
    0x0C, 0x8D, 0x4C, 0x24, 0x08, 0x51, 0xE8, 0x95, 0xF5, 0xFF, 0xFF, 0xEB, 0x0A, 0x8D, 0x54, 0x24,
    0x08, 0x52, 0xE8, 0x09, 0xF2, 0xFF, 0xFF, 0x0F, 0xB7, 0x46, 0x30, 0x8B, 0x0D, 0x64, 0x5B, 0x22,
    0x02, 0x8B, 0x51, 0x24, 0x83, 0xC4, 0x04, 0x53, 0x8B, 0x5C, 0x24, 0x10, 0x84, 0xDB, 0x55, 0x57,
    0x0F, 0xB6, 0x7E, 0x2C, 0x8D, 0x2C, 0x42, 0x75, 0x0E, 0x0F, 0xB7, 0x46, 0x32, 0x8B, 0x51, 0x2C,
    0x0F, 0xB6, 0x7E, 0x2D, 0x8D, 0x2C, 0x42, 0xD9, 0x44, 0x24, 0x1C, 0xD8, 0x66, 0x14, 0x33, 0xF6,
    0x85, 0xFF, 0xD9, 0x5C, 0x24, 0x1C, 0x7E, 0x39, 0xEB, 0x0C, 0x8D, 0x9B, 0x00, 0x00, 0x00, 0x00,
    0x8B, 0x0D, 0x64, 0x5B, 0x22, 0x02, 0x0F, 0xB7, 0x44, 0x75, 0x00, 0xD9, 0x44, 0x24, 0x1C, 0x8B,
    0xD0, 0x51, 0xC1, 0xE2, 0x04, 0x2B, 0xD0, 0x8B, 0x41, 0x04, 0xD9, 0x1C, 0x24, 0x8D, 0x0C, 0x90,
    0x53, 0x51, 0xE8, 0x39, 0xFF, 0xFF, 0xFF, 0x83, 0xC6, 0x01, 0x83, 0xC4, 0x0C, 0x3B, 0xF7, 0x7C,
    0xCF, 0x5F, 0x5D, 0x5B, 0x5E, 0xC3,
];
const LANE_WALK_FWD_BODY_CALLS: [usize; 3] = [0x46, 0x52, 0xc2];
const LANE_WALK_BACK_BODY: [u8; 169] = [
    0xD9, 0xEE, 0xD9, 0x44, 0x24, 0x0C, 0xD8, 0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x05, 0x0F,
    0x8B, 0x91, 0x00, 0x00, 0x00, 0x8B, 0x44, 0x24, 0x04, 0x8B, 0x48, 0x10, 0xF7, 0xC1, 0x00, 0x00,
    0x00, 0x10, 0x0F, 0x84, 0x7E, 0x00, 0x00, 0x00, 0x0F, 0xB7, 0x50, 0x30, 0x53, 0x8B, 0x5C, 0x24,
    0x0C, 0x81, 0xE1, 0xFF, 0xFF, 0xFF, 0xEF, 0x84, 0xDB, 0x55, 0x89, 0x48, 0x10, 0x8B, 0x0D, 0x64,
    0x5B, 0x22, 0x02, 0x56, 0x8B, 0x71, 0x24, 0x57, 0x0F, 0xB6, 0x78, 0x2C, 0x8D, 0x2C, 0x56, 0x75,
    0x0E, 0x0F, 0xB7, 0x50, 0x32, 0x8B, 0x71, 0x2C, 0x0F, 0xB6, 0x78, 0x2D, 0x8D, 0x2C, 0x56, 0xD8,
    0x60, 0x14, 0x33, 0xF6, 0x85, 0xFF, 0xD9, 0x5C, 0x24, 0x1C, 0x7E, 0x35, 0xEB, 0x08, 0x8B, 0xFF,
    0x8B, 0x0D, 0x64, 0x5B, 0x22, 0x02, 0x0F, 0xB7, 0x44, 0x75, 0x00, 0xD9, 0x44, 0x24, 0x1C, 0x8B,
    0xD0, 0x51, 0xC1, 0xE2, 0x04, 0x2B, 0xD0, 0x8B, 0x41, 0x04, 0xD9, 0x1C, 0x24, 0x8D, 0x0C, 0x90,
    0x53, 0x51, 0xE8, 0x69, 0xFF, 0xFF, 0xFF, 0x83, 0xC6, 0x01, 0x83, 0xC4, 0x0C, 0x3B, 0xF7, 0x7C,
    0xCF, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3, 0xDD, 0xD8, 0xC3,
];
const LANE_WALK_BACK_BODY_CALLS: [usize; 1] = [0x92];
const ROAD_QUERY_BODY: [u8; 256] = [
    0x8B, 0x0D, 0x64, 0x5B, 0x22, 0x02, 0x83, 0xEC, 0x08, 0x33, 0xD2, 0x3B, 0xCA, 0x57, 0x0F, 0x84,
    0xE4, 0x00, 0x00, 0x00, 0x39, 0x91, 0x84, 0x00, 0x00, 0x00, 0x0F, 0x84, 0xD8, 0x00, 0x00, 0x00,
    0x89, 0x15, 0x28, 0x8D, 0xFA, 0x02, 0x8B, 0x46, 0x20, 0xA3, 0xC8, 0x8C, 0xFA, 0x02, 0x8B, 0x46,
    0x2C, 0xA3, 0x24, 0x8D, 0xFA, 0x02, 0x8B, 0x46, 0x18, 0xA3, 0xC0, 0x8C, 0xFA, 0x02, 0x8B, 0x46,
    0x14, 0xA3, 0xC4, 0x8C, 0xFA, 0x02, 0xD9, 0x46, 0x10, 0xDC, 0xC8, 0xD9, 0x1D, 0xFC, 0x8C, 0xFA,
    0x02, 0x8B, 0x06, 0x8B, 0x38, 0x89, 0x3D, 0xD8, 0x8C, 0xFA, 0x02, 0x8B, 0x78, 0x04, 0x89, 0x3D,
    0xDC, 0x8C, 0xFA, 0x02, 0x8B, 0x40, 0x08, 0xA3, 0xE0, 0x8C, 0xFA, 0x02, 0x8A, 0x46, 0x1C, 0xA2,
    0xCC, 0x8C, 0xFA, 0x02, 0x8B, 0x46, 0x34, 0xA3, 0xD0, 0x8C, 0xFA, 0x02, 0x8B, 0x46, 0x38, 0xA3,
    0xD4, 0x8C, 0xFA, 0x02, 0x38, 0x56, 0x1E, 0x74, 0x08, 0xD9, 0x05, 0xA8, 0xD0, 0xE5, 0x00, 0xEB,
    0x06, 0xD9, 0x05, 0x98, 0x79, 0xE8, 0x00, 0xD9, 0x5C, 0x24, 0x08, 0xD9, 0x44, 0x24, 0x08, 0xD9,
    0x1D, 0x1C, 0x8D, 0xFA, 0x02, 0x8B, 0x81, 0x84, 0x00, 0x00, 0x00, 0x8B, 0x08, 0xD9, 0x46, 0x10,
    0x38, 0x56, 0x1F, 0x8B, 0x40, 0x08, 0x8B, 0x16, 0x74, 0x1A, 0x51, 0x51, 0xD9, 0x1C, 0x24, 0x52,
    0x50, 0xE8, 0xFA, 0xD3, 0x16, 0x00, 0x8B, 0x0D, 0x28, 0x8D, 0xFA, 0x02, 0x89, 0x4E, 0x28, 0x5F,
    0x83, 0xC4, 0x08, 0xC3, 0x68, 0x00, 0x9B, 0xA8, 0x00, 0x68, 0x20, 0x9A, 0xA8, 0x00, 0x51, 0x51,
    0xD9, 0x1C, 0x24, 0x52, 0x50, 0xE8, 0xD6, 0xD2, 0x16, 0x00, 0x8B, 0x0D, 0x28, 0x8D, 0xFA, 0x02,
    0x89, 0x4E, 0x28, 0x5F, 0x83, 0xC4, 0x08, 0xC3, 0x89, 0x56, 0x28, 0x5F, 0x83, 0xC4, 0x08, 0xC3,
];
const ROAD_QUERY_BODY_CALLS: [usize; 2] = [0xc1, 0xe5];
const CB_NEAREST_BODY: [u8; 443] = [
    0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x14, 0xA1, 0x50, 0x0B, 0xE8, 0x00, 0x33, 0xC5, 0x89, 0x45, 0xFC,
    0x8B, 0x45, 0x08, 0x53, 0x56, 0x57, 0x8B, 0x38, 0x8B, 0xD7, 0x89, 0x7D, 0xF4, 0xE8, 0x2E, 0xFF,
    0xFF, 0xFF, 0x84, 0xC0, 0x0F, 0x85, 0xB9, 0x00, 0x00, 0x00, 0xA1, 0xD0, 0x8C, 0xFA, 0x02, 0x83,
    0xF8, 0xFF, 0x74, 0x11, 0x8B, 0x4F, 0x10, 0xC1, 0xE9, 0x1A, 0x83, 0xE1, 0x03, 0x3B, 0xC8, 0x0F,
    0x85, 0x9E, 0x00, 0x00, 0x00, 0x8B, 0x0D, 0xD4, 0x8C, 0xFA, 0x02, 0x85, 0xC9, 0x74, 0x11, 0x57,
    0xE8, 0xBB, 0x34, 0x00, 0x00, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x0F, 0x84, 0x83, 0x00, 0x00, 0x00,
    0x0F, 0xB6, 0x77, 0x2F, 0x8D, 0x04, 0x76, 0x03, 0xC0, 0x03, 0xC0, 0xE8, 0x50, 0x9A, 0x22, 0x00,
    0x8B, 0xDC, 0xD9, 0xEE, 0x89, 0x5D, 0xF0, 0xD9, 0x05, 0x1C, 0x8D, 0xFA, 0x02, 0xC6, 0x45, 0xFB,
    0x01, 0xD8, 0xD1, 0xDF, 0xE0, 0xDD, 0xD9, 0xF6, 0xC4, 0x41, 0x75, 0x6D, 0x33, 0xFF, 0x85, 0xF6,
    0x7E, 0x23, 0xDD, 0xD8, 0x8B, 0x55, 0xF4, 0x57, 0x8B, 0xC3, 0xE8, 0x21, 0x96, 0xCD, 0xFF, 0x83,
    0xC7, 0x01, 0x83, 0xC4, 0x04, 0x83, 0xC3, 0x0C, 0x3B, 0xFE, 0x7C, 0xE8, 0xD9, 0x05, 0x1C, 0x8D,
    0xFA, 0x02, 0x8B, 0x5D, 0xF0, 0x33, 0xC9, 0x85, 0xF6, 0xC6, 0x45, 0xFB, 0x00, 0x7E, 0x22, 0xD9,
    0x05, 0xDC, 0x8C, 0xFA, 0x02, 0x8D, 0x53, 0x04, 0xD9, 0x02, 0xD8, 0xE1, 0xD8, 0xDA, 0xDF, 0xE0,
    0xF6, 0xC4, 0x05, 0x7B, 0x36, 0x83, 0xC1, 0x01, 0x83, 0xC2, 0x0C, 0x3B, 0xCE, 0x7C, 0xE9, 0xDD,
    0xD9, 0xDD, 0xD8, 0xB0, 0x01, 0x8D, 0x65, 0xE0, 0x5F, 0x5E, 0x5B, 0x8B, 0x4D, 0xFC, 0x33, 0xCD,
    0xE8, 0x5A, 0xC4, 0x20, 0x00, 0x8B, 0xE5, 0x5D, 0xC3, 0x6A, 0x00, 0xDD, 0xD8, 0x8B, 0xD7, 0x8B,
    0xC3, 0xE8, 0xBA, 0x95, 0xCD, 0xFF, 0x83, 0xC4, 0x04, 0xEB, 0x04, 0xDD, 0xD9, 0xDD, 0xD8, 0x83,
    0xC6, 0xFF, 0x33, 0xFF, 0x85, 0xF6, 0x89, 0x75, 0xF0, 0x7E, 0x4B, 0x83, 0xC3, 0x0C, 0x8B, 0xFF,
    0x80, 0x7D, 0xFB, 0x00, 0x74, 0x11, 0x8D, 0x57, 0x01, 0x52, 0x8B, 0x55, 0xF4, 0x8B, 0xC3, 0xE8,
    0x8C, 0x95, 0xCD, 0xFF, 0x83, 0xC4, 0x04, 0x8D, 0x53, 0xF4, 0x68, 0xD8, 0x8C, 0xFA, 0x02, 0x8B,
    0xC3, 0x8D, 0x75, 0xEC, 0xE8, 0xB7, 0x67, 0x15, 0x00, 0xD9, 0x05, 0xFC, 0x8C, 0xFA, 0x02, 0xDE,
    0xD9, 0x83, 0xC4, 0x04, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x74, 0x21, 0x83, 0xC7, 0x01, 0x83, 0xC3,
    0x0C, 0x3B, 0x7D, 0xF0, 0x7C, 0xBA, 0xB0, 0x01, 0x8D, 0x65, 0xE0, 0x5F, 0x5E, 0x5B, 0x8B, 0x4D,
    0xFC, 0x33, 0xCD, 0xE8, 0xD7, 0xC3, 0x20, 0x00, 0x8B, 0xE5, 0x5D, 0xC3, 0xA1, 0x28, 0x8D, 0xFA,
    0x02, 0x8B, 0x0D, 0x24, 0x8D, 0xFA, 0x02, 0x8B, 0x55, 0xF4, 0x89, 0x14, 0x81, 0xA1, 0x28, 0x8D,
    0xFA, 0x02, 0x83, 0xC0, 0x01, 0x33, 0xC9, 0x3B, 0x05, 0xC8, 0x8C, 0xFA, 0x02, 0xA3, 0x28, 0x8D,
    0xFA, 0x02, 0x0F, 0x9C, 0xC1, 0x8A, 0xC1, 0x8D, 0x65, 0xE0, 0x5F, 0x5E, 0x5B, 0x8B, 0x4D, 0xFC,
    0x33, 0xCD, 0xE8, 0x98, 0xC3, 0x20, 0x00, 0x8B, 0xE5, 0x5D, 0xC3,
];
const CB_NEAREST_BODY_CALLS: [usize; 10] = [0x1d, 0x50, 0x6b, 0x9a, 0xf0, 0x101, 0x12f, 0x144, 0x173, 0x1b2];
const CB_NEAREST_B_BODY: [u8; 443] = [
    0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x14, 0xA1, 0x50, 0x0B, 0xE8, 0x00, 0x33, 0xC5, 0x89, 0x45, 0xFC,
    0x8B, 0x45, 0x08, 0x53, 0x56, 0x57, 0x8B, 0x38, 0x8B, 0xD7, 0x89, 0x7D, 0xF4, 0xE8, 0x6E, 0xFD,
    0xFF, 0xFF, 0x84, 0xC0, 0x0F, 0x85, 0xBB, 0x00, 0x00, 0x00, 0xA1, 0xD0, 0x8C, 0xFA, 0x02, 0x83,
    0xF8, 0xFF, 0x74, 0x11, 0x8B, 0x4F, 0x10, 0xC1, 0xE9, 0x1A, 0x83, 0xE1, 0x03, 0x3B, 0xC8, 0x0F,
    0x85, 0xA0, 0x00, 0x00, 0x00, 0x8B, 0x0D, 0xD4, 0x8C, 0xFA, 0x02, 0x85, 0xC9, 0x74, 0x11, 0x57,
    0xE8, 0xFB, 0x32, 0x00, 0x00, 0x83, 0xC4, 0x04, 0x84, 0xC0, 0x0F, 0x84, 0x85, 0x00, 0x00, 0x00,
    0x0F, 0xB6, 0x77, 0x2F, 0x8D, 0x04, 0x76, 0x03, 0xC0, 0x03, 0xC0, 0xE8, 0x90, 0x98, 0x22, 0x00,
    0x8B, 0xDC, 0xD9, 0xEE, 0x89, 0x5D, 0xF0, 0xD8, 0x1D, 0x1C, 0x8D, 0xFA, 0x02, 0xC6, 0x45, 0xFB,
    0x01, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x7A, 0x73, 0x33, 0xFF, 0x85, 0xF6, 0x7E, 0x1D, 0x8B, 0xFF,
    0x8B, 0x55, 0xF4, 0x57, 0x8B, 0xC3, 0xE8, 0x65, 0x94, 0xCD, 0xFF, 0x83, 0xC7, 0x01, 0x83, 0xC4,
    0x04, 0x83, 0xC3, 0x0C, 0x3B, 0xFE, 0x7C, 0xE8, 0x8B, 0x5D, 0xF0, 0x33, 0xFF, 0x85, 0xF6, 0xC6,
    0x45, 0xFB, 0x00, 0x7E, 0x30, 0x8B, 0x55, 0xF4, 0x57, 0x8B, 0xC3, 0xE8, 0x40, 0x94, 0xCD, 0xFF,
    0xD9, 0x43, 0x04, 0xD8, 0x25, 0xDC, 0x8C, 0xFA, 0x02, 0x83, 0xC4, 0x04, 0xD9, 0x05, 0x1C, 0x8D,
    0xFA, 0x02, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x74, 0x30, 0x83, 0xC7, 0x01, 0x83, 0xC3,
    0x0C, 0x3B, 0xFE, 0x7C, 0xD0, 0xB0, 0x01, 0x8D, 0x65, 0xE0, 0x5F, 0x5E, 0x5B, 0x8B, 0x4D, 0xFC,
    0x33, 0xCD, 0xE8, 0x98, 0xC2, 0x20, 0x00, 0x8B, 0xE5, 0x5D, 0xC3, 0x6A, 0x00, 0x8B, 0xD7, 0x8B,
    0xC3, 0xE8, 0xFA, 0x93, 0xCD, 0xFF, 0x83, 0xC4, 0x04, 0xEB, 0x03, 0x8B, 0x5D, 0xF0, 0x83, 0xC6,
    0xFF, 0x33, 0xFF, 0x85, 0xF6, 0x89, 0x75, 0xF0, 0x7E, 0x4C, 0x83, 0xC3, 0x0C, 0x8D, 0x49, 0x00,
    0x80, 0x7D, 0xFB, 0x00, 0x74, 0x11, 0x8D, 0x57, 0x01, 0x52, 0x8B, 0x55, 0xF4, 0x8B, 0xC3, 0xE8,
    0xCC, 0x93, 0xCD, 0xFF, 0x83, 0xC4, 0x04, 0x8D, 0x4B, 0xF4, 0x68, 0xD8, 0x8C, 0xFA, 0x02, 0x8B,
    0xC3, 0x8D, 0x75, 0xEC, 0xE8, 0x87, 0x69, 0x15, 0x00, 0xD9, 0x05, 0xFC, 0x8C, 0xFA, 0x02, 0xDE,
    0xD9, 0x83, 0xC4, 0x04, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x74, 0x21, 0x83, 0xC7, 0x01, 0x83, 0xC3,
    0x0C, 0x3B, 0x7D, 0xF0, 0x7C, 0xBA, 0xB0, 0x01, 0x8D, 0x65, 0xE0, 0x5F, 0x5E, 0x5B, 0x8B, 0x4D,
    0xFC, 0x33, 0xCD, 0xE8, 0x17, 0xC2, 0x20, 0x00, 0x8B, 0xE5, 0x5D, 0xC3, 0xA1, 0x28, 0x8D, 0xFA,
    0x02, 0x8B, 0x0D, 0x24, 0x8D, 0xFA, 0x02, 0x8B, 0x55, 0xF4, 0x89, 0x14, 0x81, 0xA1, 0x28, 0x8D,
    0xFA, 0x02, 0x83, 0xC0, 0x01, 0x33, 0xC9, 0x3B, 0x05, 0xC8, 0x8C, 0xFA, 0x02, 0xA3, 0x28, 0x8D,
    0xFA, 0x02, 0x0F, 0x9C, 0xC1, 0x8A, 0xC1, 0x8D, 0x65, 0xE0, 0x5F, 0x5E, 0x5B, 0x8B, 0x4D, 0xFC,
    0x33, 0xCD, 0xE8, 0xD8, 0xC1, 0x20, 0x00, 0x8B, 0xE5, 0x5D, 0xC3,
];
const CB_NEAREST_B_BODY_CALLS: [usize; 11] = [0x1d, 0x50, 0x6b, 0x96, 0xbb, 0xf2, 0x101, 0x12f, 0x144, 0x173, 0x1b2];
const CB_COLLECT_BODY: [u8; 319] = [
    0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x34, 0xA1, 0x50, 0x0B, 0xE8, 0x00, 0x33, 0xC5, 0x89, 0x45, 0xFC,
    0x8B, 0x45, 0x08, 0x53, 0x56, 0x57, 0x8B, 0x38, 0x8B, 0xD7, 0x89, 0x7D, 0xF0, 0xE8, 0xAE, 0xFB,
    0xFF, 0xFF, 0x84, 0xC0, 0x74, 0x16, 0xB0, 0x01, 0x8D, 0x65, 0xC0, 0x5F, 0x5E, 0x5B, 0x8B, 0x4D,
    0xFC, 0x33, 0xCD, 0xE8, 0x97, 0xC1, 0x20, 0x00, 0x8B, 0xE5, 0x5D, 0xC3, 0x0F, 0xB6, 0x5F, 0x2F,
    0x8D, 0x04, 0x5B, 0x03, 0xC0, 0x03, 0xC0, 0xE8, 0xF4, 0x96, 0x22, 0x00, 0x8B, 0xF4, 0x6A, 0x00,
    0x8B, 0xD7, 0x8B, 0xC6, 0xE8, 0xE7, 0x92, 0xCD, 0xFF, 0x83, 0xC3, 0xFF, 0x83, 0xC4, 0x04, 0x33,
    0xC0, 0x85, 0xDB, 0x89, 0x5D, 0xEC, 0x0F, 0x8E, 0xAE, 0x00, 0x00, 0x00, 0x83, 0xC6, 0x0C, 0xEB,
    0x03, 0x8B, 0x7D, 0xF0, 0x8D, 0x58, 0x01, 0x53, 0x8B, 0xD7, 0x8B, 0xC6, 0xE8, 0xBF, 0x92, 0xCD,
    0xFF, 0x56, 0x8D, 0x4E, 0xF4, 0x51, 0x8D, 0x55, 0xD4, 0x52, 0x8D, 0x45, 0xCC, 0x50, 0x8D, 0x4D,
    0xD0, 0x51, 0xB8, 0xE4, 0x8C, 0xFA, 0x02, 0xB9, 0xD8, 0x8C, 0xFA, 0x02, 0x8D, 0x7D, 0xE0, 0xE8,
    0xFC, 0x3C, 0x16, 0x00, 0xD9, 0x45, 0xD4, 0xD8, 0x65, 0xE0, 0x83, 0xC4, 0x18, 0xD9, 0x5D, 0xF4,
    0xD9, 0x45, 0xF4, 0xDC, 0xC8, 0xD9, 0x5D, 0xF8, 0xD9, 0x45, 0xD8, 0xD8, 0x65, 0xE4, 0xD9, 0x5D,
    0xF4, 0xD9, 0x45, 0xF4, 0xDC, 0xC8, 0xD8, 0x45, 0xF8, 0xD9, 0x5D, 0xF8, 0xD9, 0x45, 0xDC, 0xD8,
    0x65, 0xE8, 0xD9, 0x5D, 0xF4, 0xD9, 0x45, 0xF4, 0xDC, 0xC8, 0xD8, 0x45, 0xF8, 0xD9, 0x5D, 0xF8,
    0xD9, 0x45, 0xF8, 0xD9, 0x05, 0xFC, 0x8C, 0xFA, 0x02, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41,
    0x74, 0x10, 0x8B, 0xC3, 0x83, 0xC6, 0x0C, 0x3B, 0x45, 0xEC, 0x0F, 0x8C, 0x71, 0xFF, 0xFF, 0xFF,
    0xEB, 0x18, 0x8B, 0x15, 0x28, 0x8D, 0xFA, 0x02, 0xA1, 0x24, 0x8D, 0xFA, 0x02, 0x8B, 0x4D, 0xF0,
    0x89, 0x0C, 0x90, 0x83, 0x05, 0x28, 0x8D, 0xFA, 0x02, 0x01, 0x8B, 0x15, 0x28, 0x8D, 0xFA, 0x02,
    0x33, 0xC0, 0x3B, 0x15, 0xC8, 0x8C, 0xFA, 0x02, 0x0F, 0x9C, 0xC0, 0x8D, 0x65, 0xC0, 0x5F, 0x5E,
    0x5B, 0x8B, 0x4D, 0xFC, 0x33, 0xCD, 0xE8, 0x94, 0xC0, 0x20, 0x00, 0x8B, 0xE5, 0x5D, 0xC3,
];
const CB_COLLECT_BODY_CALLS: [usize; 7] = [0x1d, 0x33, 0x47, 0x54, 0x7c, 0x9f, 0x136];
const CB_RANDOM_BODY: [u8; 355] = [
    0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x10, 0xA1, 0x50, 0x0B, 0xE8, 0x00, 0x33, 0xC5, 0x89, 0x45, 0xFC,
    0x8B, 0x45, 0x08, 0x53, 0x56, 0x8B, 0x30, 0x57, 0x8B, 0xD6, 0x89, 0x75, 0xF8, 0xE8, 0x6E, 0xFA,
    0xFF, 0xFF, 0x84, 0xC0, 0x0F, 0x85, 0x23, 0x01, 0x00, 0x00, 0x66, 0x81, 0x7E, 0x36, 0xFF, 0xFF,
    0x0F, 0x85, 0x17, 0x01, 0x00, 0x00, 0xA1, 0x10, 0x8D, 0xFA, 0x02, 0x85, 0xC0, 0x74, 0x0F, 0x0F,
    0xB6, 0x4E, 0x28, 0xC1, 0xE9, 0x04, 0x3B, 0xC1, 0x0F, 0x85, 0xFF, 0x00, 0x00, 0x00, 0xD9, 0x46,
    0x14, 0xD9, 0x05, 0x14, 0x8D, 0xFA, 0x02, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x0F, 0x84,
    0xE9, 0x00, 0x00, 0x00, 0xD9, 0x46, 0x14, 0xD9, 0x05, 0x18, 0x8D, 0xFA, 0x02, 0xDE, 0xD9, 0xDF,
    0xE0, 0xF6, 0xC4, 0x05, 0x0F, 0x8B, 0xD3, 0x00, 0x00, 0x00, 0x0F, 0xB6, 0x5E, 0x2F, 0x8D, 0x04,
    0x5B, 0x03, 0xC0, 0x03, 0xC0, 0xE8, 0x76, 0x95, 0x22, 0x00, 0x8B, 0xFC, 0x6A, 0x00, 0x8B, 0xD6,
    0x8B, 0xC7, 0xE8, 0x69, 0x91, 0xCD, 0xFF, 0x83, 0xC4, 0x04, 0x33, 0xC0, 0x83, 0xC3, 0xFF, 0x89,
    0x5D, 0xF4, 0x0F, 0x84, 0xA5, 0x00, 0x00, 0x00, 0x83, 0xC7, 0x0C, 0xEB, 0x06, 0x8D, 0x49, 0x00,
    0x8B, 0x75, 0xF8, 0x8D, 0x58, 0x01, 0x53, 0x8B, 0xD6, 0x8B, 0xC7, 0xE8, 0x40, 0x91, 0xCD, 0xFF,
    0x8D, 0x57, 0xF4, 0x68, 0xD8, 0x8C, 0xFA, 0x02, 0x8B, 0xC7, 0x8D, 0x75, 0xF0, 0xE8, 0x6E, 0x63,
    0x15, 0x00, 0xD9, 0x05, 0xFC, 0x8C, 0xFA, 0x02, 0xDE, 0xD9, 0x83, 0xC4, 0x08, 0xDF, 0xE0, 0xF6,
    0xC4, 0x41, 0x74, 0x0C, 0x8B, 0xC3, 0x83, 0xC7, 0x0C, 0x3B, 0x45, 0xF4, 0x72, 0xC2, 0xEB, 0x5D,
    0xB8, 0x01, 0x00, 0x00, 0x00, 0x01, 0x05, 0x0C, 0x8D, 0xFA, 0x02, 0x83, 0x3D, 0x28, 0x8D, 0xFA,
    0x02, 0x00, 0x75, 0x12, 0x8B, 0x15, 0x24, 0x8D, 0xFA, 0x02, 0x8B, 0x4D, 0xF8, 0x89, 0x0A, 0xA3,
    0x28, 0x8D, 0xFA, 0x02, 0xEB, 0x37, 0xB8, 0xF8, 0x30, 0xEC, 0x00, 0xE8, 0x50, 0x2D, 0x15, 0x00,
    0xDB, 0x05, 0x0C, 0x8D, 0xFA, 0x02, 0x8B, 0x15, 0x0C, 0x8D, 0xFA, 0x02, 0x85, 0xD2, 0x7D, 0x06,
    0xD8, 0x05, 0xD8, 0xBF, 0xE5, 0x00, 0xD9, 0xE8, 0xDE, 0xF1, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4,
    0x41, 0x75, 0x0A, 0xA1, 0x24, 0x8D, 0xFA, 0x02, 0x8B, 0x4D, 0xF8, 0x89, 0x08, 0xB0, 0x01, 0x8D,
    0x65, 0xE4, 0x5F, 0x5E, 0x5B, 0x8B, 0x4D, 0xFC, 0x33, 0xCD, 0xE8, 0x30, 0xBF, 0x20, 0x00, 0x8B,
    0xE5, 0x5D, 0xC3,
];
const CB_RANDOM_BODY_CALLS: [usize; 7] = [0x1d, 0x85, 0x92, 0xbb, 0xcd, 0x11b, 0x15a];
const CB_RAY_BODY: [u8; 276] = [
    0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x1C, 0xA1, 0x50, 0x0B, 0xE8, 0x00, 0x33, 0xC5, 0x89, 0x45, 0xFC,
    0x8B, 0x45, 0x08, 0x53, 0x56, 0x8B, 0x30, 0x57, 0x8B, 0xD6, 0x89, 0x75, 0xF8, 0xE8, 0xFE, 0xF8,
    0xFF, 0xFF, 0x84, 0xC0, 0x74, 0x16, 0xB0, 0x01, 0x8D, 0x65, 0xD8, 0x5F, 0x5E, 0x5B, 0x8B, 0x4D,
    0xFC, 0x33, 0xCD, 0xE8, 0xE7, 0xBE, 0x20, 0x00, 0x8B, 0xE5, 0x5D, 0xC3, 0xD9, 0x05, 0x00, 0x8D,
    0xFA, 0x02, 0x0F, 0xB6, 0x5E, 0x2F, 0xDC, 0xC8, 0x8D, 0x04, 0x5B, 0x03, 0xC0, 0x03, 0xC0, 0xD9,
    0x5D, 0xF0, 0xD9, 0x05, 0x04, 0x8D, 0xFA, 0x02, 0xDC, 0xC8, 0xD9, 0x5D, 0xF4, 0xE8, 0x2E, 0x94,
    0x22, 0x00, 0x8B, 0xFC, 0x6A, 0x00, 0x8B, 0xD6, 0x8B, 0xC7, 0xE8, 0x21, 0x90, 0xCD, 0xFF, 0x83,
    0xC4, 0x04, 0x33, 0xC0, 0x83, 0xC3, 0xFF, 0x89, 0x5D, 0xEC, 0x74, 0x61, 0x83, 0xC7, 0x0C, 0xEB,
    0x03, 0x8B, 0x75, 0xF8, 0x8D, 0x58, 0x01, 0x53, 0x8B, 0xD6, 0x8B, 0xC7, 0xE8, 0xFF, 0x8F, 0xCD,
    0xFF, 0x8D, 0x57, 0xF4, 0x68, 0xD8, 0x8C, 0xFA, 0x02, 0x8B, 0xC7, 0x8D, 0x75, 0xE4, 0xE8, 0x2D,
    0x62, 0x15, 0x00, 0xD9, 0x5D, 0xE8, 0xD9, 0x45, 0xE8, 0x83, 0xC4, 0x08, 0xD9, 0x45, 0xF4, 0xD8,
    0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x75, 0x4A, 0xD9, 0x45, 0xF0, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6,
    0xC4, 0x05, 0x7A, 0x40, 0x8B, 0x0D, 0x28, 0x8D, 0xFA, 0x02, 0x8B, 0x15, 0x24, 0x8D, 0xFA, 0x02,
    0x8B, 0x45, 0xF8, 0x89, 0x04, 0x8A, 0x83, 0x05, 0x28, 0x8D, 0xFA, 0x02, 0x01, 0x8B, 0x0D, 0x28,
    0x8D, 0xFA, 0x02, 0x33, 0xC0, 0x3B, 0x0D, 0xC8, 0x8C, 0xFA, 0x02, 0x0F, 0x9C, 0xC0, 0x8D, 0x65,
    0xD8, 0x5F, 0x5E, 0x5B, 0x8B, 0x4D, 0xFC, 0x33, 0xCD, 0xE8, 0x21, 0xBE, 0x20, 0x00, 0x8B, 0xE5,
    0x5D, 0xC3, 0xDD, 0xD8, 0x8B, 0xC3, 0x83, 0xC7, 0x0C, 0x3B, 0x45, 0xEC, 0x0F, 0x82, 0x6F, 0xFF,
    0xFF, 0xFF, 0xEB, 0xC9,
];
const CB_RAY_BODY_CALLS: [usize; 7] = [0x1d, 0x33, 0x5d, 0x6a, 0x8c, 0x9e, 0xf9];
const CB_SEGDIST_BODY: [u8; 403] = [
    0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x30, 0xA1, 0x50, 0x0B, 0xE8, 0x00, 0x33, 0xC5, 0x89, 0x45, 0xFC,
    0x8B, 0x45, 0x08, 0x53, 0x56, 0x8B, 0x30, 0x57, 0x8B, 0xD6, 0x89, 0x75, 0xF4, 0xE8, 0xDE, 0xF7,
    0xFF, 0xFF, 0x84, 0xC0, 0x74, 0x16, 0xB0, 0x01, 0x8D, 0x65, 0xC4, 0x5F, 0x5E, 0x5B, 0x8B, 0x4D,
    0xFC, 0x33, 0xCD, 0xE8, 0xC7, 0xBD, 0x20, 0x00, 0x8B, 0xE5, 0x5D, 0xC3, 0xD9, 0x05, 0x00, 0x8D,
    0xFA, 0x02, 0x0F, 0xB6, 0x5E, 0x2F, 0xDC, 0xC8, 0x8D, 0x04, 0x5B, 0x03, 0xC0, 0x03, 0xC0, 0xD9,
    0x5D, 0xF0, 0xD9, 0x05, 0x04, 0x8D, 0xFA, 0x02, 0xDC, 0xC8, 0xD9, 0x5D, 0xDC, 0xE8, 0x0E, 0x93,
    0x22, 0x00, 0x8B, 0xFC, 0x6A, 0x00, 0x8B, 0xD6, 0x8B, 0xC7, 0xE8, 0x01, 0x8F, 0xCD, 0xFF, 0x83,
    0xC4, 0x04, 0x33, 0xC0, 0x83, 0xC3, 0xFF, 0x89, 0x5D, 0xEC, 0x0F, 0x84, 0xDC, 0x00, 0x00, 0x00,
    0x83, 0xC7, 0x0C, 0xEB, 0x03, 0x8B, 0x75, 0xF4, 0x8D, 0x58, 0x01, 0x53, 0x8B, 0xD6, 0x8B, 0xC7,
    0xE8, 0xDB, 0x8E, 0xCD, 0xFF, 0x83, 0xC4, 0x04, 0x8D, 0x57, 0xF4, 0x68, 0xD8, 0x8C, 0xFA, 0x02,
    0x8D, 0x75, 0xD0, 0x8B, 0xC7, 0xE8, 0x56, 0x5F, 0x15, 0x00, 0xD9, 0x5D, 0xF8, 0xD9, 0x45, 0xF8,
    0x83, 0xC4, 0x04, 0xD9, 0x45, 0xDC, 0xD8, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x41, 0x0F, 0x85, 0xBE,
    0x00, 0x00, 0x00, 0xD9, 0x45, 0xF0, 0xD8, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4, 0x05, 0x0F, 0x8A, 0xAE,
    0x00, 0x00, 0x00, 0xD9, 0x45, 0xD0, 0x51, 0xD8, 0x25, 0xD8, 0x8C, 0xFA, 0x02, 0xD9, 0x5D, 0xE0,
    0xD9, 0x45, 0xD4, 0xD8, 0x25, 0xDC, 0x8C, 0xFA, 0x02, 0xD9, 0x5D, 0xE4, 0xD9, 0x45, 0xD8, 0xD8,
    0x25, 0xE0, 0x8C, 0xFA, 0x02, 0xD9, 0x5D, 0xE8, 0xD9, 0x05, 0xF4, 0x8C, 0xFA, 0x02, 0xD8, 0x4D,
    0xE4, 0xD9, 0x05, 0xF0, 0x8C, 0xFA, 0x02, 0xD8, 0x4D, 0xE0, 0xDE, 0xC1, 0xD9, 0x05, 0xF8, 0x8C,
    0xFA, 0x02, 0xD8, 0x4D, 0xE8, 0xDE, 0xC1, 0xD9, 0x5D, 0xF8, 0xD9, 0x45, 0xF8, 0xD9, 0x5D, 0xF8,
    0xD9, 0x1C, 0x24, 0xE8, 0xA8, 0x46, 0x98, 0xFF, 0xD8, 0x7D, 0xF8, 0x83, 0xC4, 0x04, 0xD9, 0x5D,
    0xF8, 0xD9, 0x45, 0xF8, 0xD9, 0x05, 0x08, 0x8D, 0xFA, 0x02, 0xDE, 0xD9, 0xDF, 0xE0, 0xF6, 0xC4,
    0x05, 0x7A, 0x40, 0x8B, 0x0D, 0x28, 0x8D, 0xFA, 0x02, 0x8B, 0x15, 0x24, 0x8D, 0xFA, 0x02, 0x8B,
    0x45, 0xF4, 0x89, 0x04, 0x8A, 0x83, 0x05, 0x28, 0x8D, 0xFA, 0x02, 0x01, 0x8B, 0x0D, 0x28, 0x8D,
    0xFA, 0x02, 0x33, 0xC0, 0x3B, 0x0D, 0xC8, 0x8C, 0xFA, 0x02, 0x0F, 0x9C, 0xC0, 0x8D, 0x65, 0xC4,
    0x5F, 0x5E, 0x5B, 0x8B, 0x4D, 0xFC, 0x33, 0xCD, 0xE8, 0x82, 0xBC, 0x20, 0x00, 0x8B, 0xE5, 0x5D,
    0xC3, 0xDD, 0xD8, 0x8B, 0xC3, 0x83, 0xC7, 0x0C, 0x3B, 0x45, 0xEC, 0x0F, 0x82, 0xF4, 0xFE, 0xFF,
    0xFF, 0xEB, 0xC9,
];
const CB_SEGDIST_BODY_CALLS: [usize; 8] = [0x1d, 0x33, 0x5d, 0x6a, 0x90, 0xa5, 0x123, 0x178];
// @@R4_BODIES_END
