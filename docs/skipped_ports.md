# Skipped ports

Functions still left in the original code, grouped by why. Remove a row when the function is ported
(its docs/functions.csv status becomes `rust`). Rewritten 2026-11-03 to drop rows that later rounds
ported.

## Broke the game when installed

| Function(s) | Where | What happened | What it needs |
|---|---|---|---|
| aabb_point_dist_sq_x87 0xBF65F0 | port_render4 (excluded in portlib EXCLUDED) | crashed loading a save: a return landed on a float (2026-11-26) | find the stack / x87 imbalance |
| hkvector4_equal_store 0xBB8A10, hkvector4_less_store 0x72A100 | port_hot60 (excluded) | crash in the Havok contact solver while loading (2026-11-26) | check the mask results and the registers the originals leave |
| port_nav2 (doc 59 nav functions) | port_nav2 (not installed) | its agent never finished its tests | run its difftests, then play-test with a cop chase |
| 115 IDirect3DDevice9Lost stubs | port_small_b D3D_PORTS (not installed) | were naked asm copied from the original bytes | rewrite as real Rust functions |
| tod_light_sets_parse 0x4C8B80 | port_tables (lifted, excluded) | lit the player solid red in the clothes store (2026-11-07) | hand port |
| cutscene_player_create 0x6BDC80, cutscene_parse_characters 0x6D16C0 | port_tables (lifted, excluded) | cutscenes played with no characters (2026-11-07) | hand port |

## Failed or not covered by their test

| Function(s) | Where | Reason |
|---|---|---|
| camera_follow_update 0x49B4B0, camera_update 0x4932F0, 0x49F320; cam_498d40 and cam_49d7a0 (machine-translated); 0x4969B0, 0x497220, 0x4A01B0, 0x499B50 | port_big | mismatches or low coverage in the whole-function test; to be rewritten by hand |

## Too large or complex so far (port maps exist for most)

| Function(s) | Area | Reason |
|---|---|---|
| ai_order_k00_update 0x448CE0, ai_order_k0d_update 0x42D2B0 | AI | 1,100 to 1,560 instructions of x87 and callee-driven control flow; port maps in doc 59 |
| 8 activity functions: 0x6A0080 mission_restart_from_checkpoint, 0x585C60, 0x5934B0 piracy load, 0x5CC540 hooker_revolt::update, 0x580A40, 0x5AC6D0, 0x6740A0, 0x599F80 security update (16 KB) | activities | 4 to 16 KB each; the difftest kit in port_activities.rs is ready |
| cutscene_stop 0x6C44C0 (8.7 KB), cutscene_begin_callback 0x6BFB50 (6.9 KB), and cutscene action functions from 0x6CB920 on | cutscenes | long chains of unrelated subsystem setup / teardown with register-convention callees; too big for one agent session (2026-11-06) |
| rain_start_init 0x4CE230 | weather | 3.8 KB of x87 and sin / cos; runs once per rain start |
| glare_occlusion_query_update 0x4C5180; tree walks 0x4B6A20, 0x4B6B60, 0x4B6CC0; aabb_point_dist_sq_x87 0xBF65F0; 0xCF64A0, 0xD19E30 | render thread | D3D query polling; explicit-stack tree walks; mixed x87 / SSE with writes through ESI; last two only inferred (2026-11-06) |
| physics_linear_cast 0x6FA820, object_item_create 0x931140, ragdoll_build_for_object 0x711D40 | physics | not reached; maps in doc 53 |
| vehicle_ai_pathfind_to / _nodes / _navmesh, nav_path_search 0xA121B0, nav_cells_heuristic 0xA11750, nav_poly_link_match 0xA16650, 0xA14230 / 0xA14560 / 0xA147E0, road_query_random_lane_setup 0xA8A4F0 | navigation | 13 KB of result-driven control flow; port maps and a test-harness plan in doc 59 |
| vehicle_camera_record_parse 0xAED2D0, anim_track_sample_vec3 0xCE3610, anim_tracks_update_frame 0xCE7520, the vehicle / camera_free xtbl parsers 0xAE5C50-0xAEE5F0 and 0x495AC0 | camera / animation | per-callee register mapping needed |
| net_state_sync_send 0x805FC0; 17 packet receivers (drafts in scratchpad/net3/port_net_with_recv.rs) | networking | x87 distance buckets and qsort; receivers not verified |
| weapon_info_parse_record (13.7 KB), ambient_audio_sequences_update 0x490940 (radio) | weapons / audio | size; FPU rounding-mode change, a lock and 13 callees |
| about 50 frame-loop callees (activity_hud_markers_apply, pushback_phone_call_hud_text, remote_do_frame ...) | frame loop | size; not reached yet |
| spline_eval_tangent 0xC03AF0, spline_eval_second_derivative 0xC03DC0 | navigation | long mixed SSE / x87 code |
| nav_detour_release_hull 0xA0AED0 | navigation | unbounded writes into hull rings |
| luafn_explosion_create | script bindings | effect structs and x87 vectors on the stack |

## Small groups not done yet

| Group | Where | Reason |
|---|---|---|
| about 50 float leaves that call CRT maths; mesh_decals_fade_update, effect_list_expire_timed, occluder_contains_point | port_leaves_fp | not examined; loops over game lists |
| 16 integer leaves that use ESP frames, 18 with unknown conventions, 39 that other code jumps into | port_leaves | calling conventions |
| three pool lookups 0x817D80, 0x817F40, 0x818020 | networking | one body with different globals; not reached |

## Can't be patched (under 5 bytes)

| Function(s) | Reason |
|---|---|
| luafn_set_mission_author 0xA44F10, luafn_script_profiler_start_section 0xA43360, luafn_script_profiler_end_section, dump_fps_tagged, cutscene 1-byte `ret` stubs (0x6D7500, 0x6D76C0, 0x6D8160, 0x6D8230, 0x6D82F0, 0x6CAA60, 0x6CAA70), 0x6829E0, 0x608F00 | a detour needs 5 bytes and the next bytes are not padding |

## Machine-translated ports (installed, to rewrite by hand later)

These run as Rust and pass their tests, but they are one-statement-per-instruction translations. The user's decision (2026-11-01) is to keep them and rewrite them by hand later.

| Group | File |
|---|---|
| 57 startup / load functions (xtbl loaders, load_from_table / init, gameplay constants, cutscene_player_create ...) | port_tables.rs |
| the integer and float leaf sweeps' generated bodies | port_leaves.rs, port_leaves_fp.rs |

## Known issues (not tied to a port yet)

| Issue | Notes |
|---|---|
| ~~Police helicopters hover instead of chasing~~ | **Fixed 2026-11-27** by the judge fix round (AI / nav ports now leave ECX / EDX like the originals); confirmed in the play test. |
| Ports in port_hot60 that restore ECX / EDX where the original leaves a value | 0xCF7760 (ECX = 0), 0xA96A70 (ECX, EDX = pos.z), 0x71A0A0 (ECX = &s), 0x485D30 (ECX = &b): reproduce the original's values (rule added to docs/PORTING_RULES.md) |

## Not ported in the 2026-11-23 round

| Function(s) | Reason |
|---|---|
| remote_do_frame bodies: item 0x843C20, mover 0x84C0A0, npc 0x852580, pipebomb 0x85CCA0, player 0x8633D0, prop 0x86C0F0, rocket 0x86F310, vehicle 0x874310 | 0.9-8 KB of SSE quaternion maths on overlapping stack buffers |
| distant_peds_update 0xB7CA80 | __alloca_probe and stack out-buffers filled by callees |

## Machine-lifted AI ports (2026-11-27)

The judge fix round replaced 71 hand-written AI ports in port_ai.rs with machine-lifted bodies (`mod lifted`;
lifter at scratchpad/fix/fix_ai/lift.py). They pass the strict judge and the 2026-11-27 play test, but they are
one-statement-per-instruction translations. The hand versions are still in the file, bypassed by
`lifted::thunk_for`. To do: hand-rewrite them with the judge as referee, then delete `mod lifted`.

## Round 10 (2026-11-28, port_p1-p8): removed after a judge FAIL or skipped

Most removals are judge limits on functions with several indirect calls (the stub's pop count is wrong, so the
original faults while the port runs on). They are probably good ports that need callees.toml pop overrides.

| Function(s) | Reason |
|---|---|
| 0x7DDE10, 0x7EE410 (p1) | FAIL in one fixed random world, cause not found |
| 0x7EF170, 0x752CF0 (p1) | original faults inside the judge stub region (judge artifact) |
| 0x7EF5E0, 0x89D910, 0x7B8FA0 (p1) | nested stack buffers / out-structs of unknown size |
| 0xA31460 hud_timer_pause, 0xA31800 hud_x_of_y_set_value (p2) | memory diff, cause not found |
| 0xA37570 item_hide, 0xA375D0 item_show, 0xA335B0, 0xA33B30 (p2) | judge stub stack imbalance around a virtual call |
| 0xA2A400, 0xA2C680, 0xA30CA0, 0xA30D50, 0xA33640, 0xA39560, 0xA34900 (p2) | 0x520-byte message buffers; pointers to locals through the Lua optional-arg helpers |
| vehicle_show, vehicle_get_driver, searchlight_*, persona_override_character_stop_all, group_give_to_client, wander_stop, set_cower_flee_mode (p3) | virtual calls the judge cannot stub |
| vehicle_detonate, vehicle_door_open, drug_*, customization_item_revert, prison_blackout_*, waiting_for_player_dialog (p3) | stack structs / x87 argument blocks |
| shop_unlock_all, vint_object_parent / first_child / next_sibling (p3) | unbounded loops on random worlds |
| 0x585200, 0x5851B0 gang_fight_objective vf4 / vf3 (p4) | wild table index, verdict flips between runs |
| 0x5C7CC0 (p4) | original faults (stub stack imbalance) |
| 0x5D13A0, 0x577130, 0x54B560 (p4) | zero clean judge cases |
| 0x5211C0, 0x53DCB0, 0x567070 (p4) | tail jump through unknown slot; no-return path; ST0-only return |
| 0x66DAE0 complication::vf12, 0x601B60 combat_trick::vf1 (p5) | judge pop-count artifact; code saved in scratchpad/r10/p5/skipped_judge_artifact.txt |
| 0x811CA0, 0x811AA0, 0x84E2C0, 0x859570, 0x859AF0, 0x7FE360, 0x7FE570, 0x7FE4C0, 0x811180, 0x8111C0, 0x8599D0, 0x8614F0, 0x862290, 0x811EC0 (p6) | import thunk / second vtable call pop counts |
| 0x6FDCA0 MyAction::vf3 (p6) | SSE aligned buffers, stack cookie, ESI-implicit callee |
| 0x879AD0, 0x879D10, 0x87A110, 0xA59C90, 0xA59D20 (p7) | judge stub stack imbalance (several indirect calls) |
| 0x89A330 custom_match_tags::vf1 (p7) | ECX mismatch, cause not found |
| 0xA642F0 script_respawn::vf3 (p7) | the judge hung |
| 0x8B4E70 mayhem_participant::vf2 (p7) | two stacked ST0-returning callees |
| 0xAD5100, 0xC00E80, 0xBF4A60, 0x4CAEF0, 0x4CB2E0, 0x6D6A30, 0x6D6AC0, 0xB85A50 (p8) | judge indirect-pop heuristic; needed pops: AD5100 call@AD5112 pops 8; C00E80 slots 0xC/0x18/0x1C; BF4A60 8 then 0x14; 4CAEF0/4CB2E0 import pops 4; 6D6A30/6D6AC0 vcall pops 8; B85A50 import via EBP pops 4 |
| 0xA74F50 (p8) | flaky: one FAIL in about 6 runs |
| vehicle_light_manager::vf16, human_set_look_at_point, distant_vehicle_light_fade_step (p8) | `fnstsw ax` leaves the live FPU status in EAX |
| C++ standard library vtable methods (about 55, p4); CRT undname nodes (p8) | library code |

**Excluded after the coordinator re-judge** (portlib EXCLUDED; the agents had them as PASS / INC): 0x7EE790 luafn_send_mp_lobby_player_invite (memory), 0x8C55B0 mp_bh_activity_trafficking_host_instance::vf6 (calls), 0x96D880 human_action_flag_bit2 (regs). Re-judge of all 1,095: 945 PASS, 147 INCONCLUSIVE, 3 FAIL.

**Weakest INCONCLUSIVE ports of round 10** (0 to 6 clean judge cases; first suspects if the play test breaks):
p1 0x7CAB40 0x7EECC0 0x7EF8A0 0x89D9C0 0x7D2520 0x7EC910; p2 virtual-call paths 0xA32D30 0xA36440 0xA37A00 0xA37DA0
0xA37EB0 0xA33800 0xA35810; p5 0x601EF0 0x602B80; p6 tail-jump vf3 0x7FE830 0x8595C0 0x859B60; p7 0x8CE420 0x8D1070
0x8D18E0 0x8D18F0 0xA6C0F0; p8 0xD21450 0xD21520 0xD215E0 0xD21740 0xBA9C70 0xBA9CC0.

## Round 11 (2026-11-28, port_q1-q8)

Excluded in portlib (FAIL on the coordinator re-judge): 0x5C7A10, 0x5C80A0, 0x5C8260, 0x5CB0E0, 0x5D2D80 (fuzz
crimes: one-sided fault at an indirect call), 0x6AFDA0 / 0x850940 allocator init_6 / init_33 (fault),
0xA67D40 / 0xA95E80 / 0xADD580 allocator init_75 / 78 / 84 (ECX left on the element-init path).
Removed by agents: 0x68A500 game_clock_day_night_factor (fnstsw leaves live x87 status in EAX), 0xA439C0
luafn_set_attack_enemies_flag, vint_object_base::destroy.
Duplicates of older ports, removed: 0x53ED30, 0x5C7EC0, 0x5CDE70, 0x609960, 0x6111F0, 0x70BCE0, 0x8799E0,
0x879A40, 0xB92270 (and 19 in q5: the IDirect3DDevice9Lost wrappers 0xCF5180-0xCF5890, 0xCF60F0).
Families skipped by the agents: stack-cookie frames, `and esp,-N` aligned frames, functions returning fnstsw /
lahf status bits, long x87 compare loops, jump-table entry points, big xtbl loaders, cutscene and multi_*_text
init code, functions under 5 bytes, MSVC STL stream classes.

## Ranked candidates from naming docs 65-74 (2026-11-28, port_r1-r6)

Removed by agents: 0xA5BC10 scrpt_pkt_send_1a_op0d_mover_adjust_hit_points (one world reaches a path where the
original's stack drifts across indirect calls; the port cannot reproduce it).
Not attempted (x87 geometry / rounding, big cookie frames, packet builders, random-pick bodies): r1 0x470520
0x471B20 0x4BDFC0 0x5008D0; r2 0x5E3F50 0x62EA20 0x64BE70 0x66AC00 0x6785D0 0x796140 0x796240 0x796330 0x798B90
0x79CA80; r4 0x8D47E0 (GameSpy); r6 0xAB80E0 0xABB270 0xAE8B70 0xAEB4E0 0xB0A960 (debug draw), 0xC9B602 (CRT).
Under 5 bytes: 0x6097C0.

## Switched off after the 2026-11-29 play test

- portlib EXCLUDED: 708 ports that FAIL the current judge (all-ports run of 2026-11-28), plus 0x550D60
  garages_load_table and 0x554E20 garage_exit_tutorial (garage marker and screen missing in game) and 15 activity
  ports led by 0x53D7C0 activity_info::load_from_table (Mayhem and other activities missing). To be redone.
- port_small_vint (156 ports) is off: crash on the mission-failed screen through its shared wrapper.
- 2026-11-29 fix round: 453 of the 725 judge-FAIL ports fixed and re-enabled; 272 remain EXCLUDED (see TODO.md).
  New-port agents skipped mostly SEH / cookie / `and esp` frames, jump tables, ST0 returns, functions that pass
  stack-local pointers to callees, and functions with many indirect call sites (lists in scratchpad/r13 reports).
