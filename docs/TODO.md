# To do

The work agreed for later, in rough priority order. Done items move to the commit log.

## Decomp

1. **Judge improvements** (crates/sr2-judge). These are what keep the remaining 387 FAILs and 572 INCONCLUSIVEs from
   giving real verdicts:
   - stub indirect and vtable calls; this is the biggest gap, and every vint wrapper is INCONCLUSIVE because of it;
   - callee live-in analysis: a prologue `push reg` is not a read of `reg`;
   - `__security_check_cookie` 0xC9604F takes ECX and no stack arguments;
   - keep random pointers out of the judge's own heap (arena_a / arena_snap aliasing makes some cases flaky);
   - compare pointers to stack locals relative to the entry ESP;
   - float returns: 0x40EA20 and 0x49EE60 return ST0, and `_ftol2_sse` 0xDA0140 pops ST0;
   - callees that write out-structures, such as 0x4DDA50 for the weather blends.
   - Judge follow-ups found by the 2026-11-27 trial:
     - (Done 2026-11-28: the indirect-stub pop count now comes from the epilogue balance.) 0xB8A010 now crashes
       the judge process.
     - 0xB92270 crashes the judge process at 60+ cases.
   - Judge issues found in round 9:
     - (Done 2026-11-28: tail jmps count as exits for the pop count; import-table calls go to their own stub,
       which reads no register; a bad stub id is a fault, not a panic; game code outside the function under test
       is non-executable while judging.)
     - Still open: the judge process segfaults on 0x68F6F0 game_event_human_killed at case 145 (seed 1, 200
       cases), even with the code containment. It calls through a table of real function pointers. Debug it with
       --verbose and a single-case seed.
     - Newly visible real FAILs to fix: the render_list*_add family (0x52FDA0..0x5300A0, ECX / EDX leftovers
       after the import call), 0x47CDB0 audio_voice_slot_alloc, 0x68E560 gameplay_exit.
   - (Done 2026-11-28, judge v2: pop-count calibration on the original; import thunks calibrated; per-site stack
     args at indirect calls; pointer-rich worlds for half the cases; adaptive case count; a Lua state for luafn_*;
     block coverage with a low-coverage rule; lazy arena (25x faster); `--all --jobs N`; the whole image
     non-executable while judging; a guard page and stack wipe so a misaligned original cannot kill the judge.)
     Still open: tail jumps through a vtable (the vf3 family) stay INCONCLUSIVE with 0 clean cases; steering the
     worlds towards unreached blocks; comparing buffers passed to callees by pointer; the judge-process deaths
     listed in the last --all run.
   - (Done 2026-11-28, judge v3: tail jumps; crash repair; rescue search; comparison-guided steering whose clean
     worlds count as cases; fake TLS for `fs:[0x2C]` readers; `_chkstk` runs for real; port vtable calls pop like
     the original's; 4096 calls per run; truncated pinned bodies are an ERROR; a worker dying between ports no
     longer reruns its tail. All ports at 200 cases: PASS 4791, FAIL 716, INCONCLUSIVE 32, ERROR 18, from
     4659 / 600 / 297 / 1.)
     Still open:
     - (Done: the 17 short pinned bodies are extended; 16 PASS. 0xC1CF50 page_mempool::vf23 now PASSes too: its
       FAIL came from a world where the original read the judge's own heap, which the judge now discards.) 0x4471D0 ai_order_k00_net_read stays ERROR:
       its callees 0x447CD0 and 0x447CD3 are too close to patch both.
     - 32 INCONCLUSIVE: mostly low coverage where one-location steering cannot reach a path (multi-step
       conditions, loops over tables); weather_update, net_pool_find_by_id_c and mission_restart_from_checkpoint
       still never run clean.
     - In `--all` runs a few ports flip between runs (0x694800, 0x6CB2E0, 0x713830 judged alone PASS or differ):
       state leaks between ports in the same judge process. Find what is not reset.
     - Editing the co-op session name (pause menu, Coop tab) crashes in frame::overlays_render (the overlay list
       pointer at 0xEAC4E0 is null while the count still has entries). Not from rounds 10/11 (it crashes with
       them skipped). Low priority: the co-op system is GameSpy-based and will be redone.
     - (Done 2026-11-28: the judge compares the arguments a tail jump hands on. Of the 31 excluded round 10/11
       tail-jmp ports, 19 pass and are installed again; 12 FAIL and stay excluded.) The 12 older play-tested ports
       that failed this check (vhashtable::reset family, diversion_current_type_id, gr_vertex_buffer::Release and
       its twin) now forward the caller's stack words and PASS (pending play test).
     - (Done 2026-11-29: every installed port that FAILed the last all-ports judge run, 708 of them plus the 17
       garage / activity ports found in play, is in portlib EXCLUDED; the game runs the original for each. The play
       test found the garage marker / screen missing (garages_load_table) and the Mayhem and other activities
       missing (activity_info::load_from_table and 14 more).) **Redo these ports** against the current judge: they
       are back to `named` in functions.csv; by subsystem class 184, script 158, render 71, data 34, vint 28, math 24,
       camera 20, nav 19, ...
     - (2026-11-29, pending play test) Fix agents brought 453 of the 725 back (re-judged: 442 PASS + 11 INC); 268 still
       FAIL and 4 give no verdict, still EXCLUDED: mostly large functions (weather blenders, camera, frame, human
       state machines, nav / spline / road, vehicle AI, net_object_*) and x87 status-word code. port_small_vint's
       wrapper is fixed (it searched the stack for a marker word and found a stale copy) and the module is back on.
       f2's lifter regenerated 77 small ports (`lifted` module in port_bindings5.rs): add them to the hand-rewrite
       list. It also re-enabled 0x4C8B80, 0x6BDC80, 0x6D16C0, which were off after play tests (red clothes-store
       lights, cutscene characters missing): check those in the play test.
     - (2026-11-29) Judge blind spot 2: four lifted ports (0x4AC000 vhashtable find, 0x9FE6B0 find_4, 0xAD32A0 find_8,
       0x6942D0 gamesave_s04) that wrote results into their own stack argument slots passed the judge and crashed
       chunk loading in game. Reverted and excluded. The judge should compare the words above the return address
       against what a real caller keeps there (the caller's own locals), not only the function's argument count.
     - (Done 2026-11-29: the 4 lifted ports work; the crash came from the in-game shadow-compare window, whose
       recording pass ran the Rust body on the real argument slots. sewage_info::load_from_table passed a callee its
       own return-address slot; the judge counts any two stack pointers as equal, so it could not see it.) Still
       excluded: 0x72A100 / 0xBB8A10 hkvector4 stores (Havok contact solver crash, no cause found; maybe the shadow
       window). Judge follow-up: compare stack pointers passed to callees relative to the entry ESP.
     - The judge now fills the test stack with stale words (f13d95a): 83 more installed ports failed and are excluded,
       17 judge-excluded ones passed and are back.
     - Judge: likely false positives from the pop-count guess at indirect calls (merged `add esp` cleanup, or a
       function pointer equal to a direct callee's stub): 0x57B630, 0x57D430, 0x582AB0, 0x5C6E30, 0x62C790,
       0x62C970, 0x7BCC60, 0xA33800, 0xA3DB40, 0xA43C90; calibration never tries 8 at those sites. Also
       0xA024C0 (wall-clock hang race on absurd counts), 0x9F3C00, judge-process deaths on 0xB693E0, 0xA77940,
       0xA93FF0, 0xA45790.
     - Judge blind spot shown by port_small_vint: poison the stack above the arguments (tool constants, return
       addresses, leftovers from the previous case), nest calls, and give some stubs `ret N` / stack-touching
       variants; compare ESP and stack words after indirect calls.
     - Offline `cargo test` no longer builds (port_vint2.rs object_rehash arity; some difftest stubs no longer
       redirect after this round's rewrites).
     - port_small_vint (156 vint property getters / setters through one wrapper, wrap_entry) is switched off
       (SMALL_VINT_ON in hooks.rs): dying in a mission crashed in it (eip garbage after the wrapper's call to
       obj->vtable[slot], reached from vint_object_base::clone through vint_prop_get_bitmap_circle_end_angle
       0xBA5C30). Every port in it PASSes the judge, so the judge misses something here: likely the wrapper
       copies only 10 words of the caller's frame for the method's stack arguments, or a method takes more.
     - 18 INCONCLUSIVE left (all ports at 200 cases: PASS 5450, FAIL 737, INC 18, ERROR 1): low coverage needing
       three or more conditions (ai_order_k0b/k1a net read/write, cam_4938c0, misc_packet_sub_0b, net_object_*,
       nav_route_record_free, vint_value_equals, physics_contact_lists_init, ...), and two that never run clean:
       net_pool_find_by_id_c (a pointer computed from two globals) and mission_restart_from_checkpoint (333 blocks).
     - 0xA77940 vhashtable::clear_buckets_7 kills the judge process (0xC0000409) once repair gives its loop a valid
       buffer and a huge count; not a panic, not the watchdog, not a stack overflow. Judged with SR2J_NOREPAIR it
       passes.
     - luafn_is_signed_in (round 10): ECX after the cookie-check stub differs between the original and the port.
   - **More realistic random worlds**, to turn the ~265 INCONCLUSIVE ports into real verdicts. INCONCLUSIVE means
     that over 80% of the random cases crash on both sides before doing much, so most of the function goes untested.
     Ideas:
     - a valid Lua state (stack, top, base) for the script bindings;
     - sensible values for well-known game globals (the player human at 0x21703D4, the human ring, object and
       handle tables, the shop array) instead of random words;
     - handles that resolve through the game's own handle tables;
     - learn what each port reads through a short in-game trace, and seed the world with it.
2. **Porting round on small-function lists** with the Haiku trial: a few Haiku agents and the rest on Sonnet.
   - The judge is the only acceptance test.
   - Agents must not start sub-agents.
   - Track usage in docs/agent_usage.md.
3. **Hand-rewrite the 71 machine-lifted AI ports** in port_ai.rs (`mod lifted`), with the judge as referee.
4. **Navigation:**
   - run port_nav2's tests and play-test it;
   - finish the spline ports in port_nav;
   - the 0xA02A50 cop-chase crash, whose suspect is nav_tri_closest_point_xz 0xA04180 leaving best-edge = -1.
5. **The three excluded ports:** 0xBF65F0, 0xBB8A10 and 0x72A100.
6. Rewrite the 115 IDirect3DDevice9Lost stubs in port_small_b as real Rust.

## Game quality

- **Anti-aliasing, especially in cutscenes,** which show jagged edges. Options:
  - a post-process AA pass (FXAA or SMAA) drawn at Present, which fits with the ImGui renderer work, since both hook
    the end of the frame;
  - forcing MSAA when the game creates its D3D9 device. That may clash with the game's render targets and is riskier.
  - Possibly only during cutscenes, where the frame rate matters less.

## Tools

- **Own 2D renderer for the F7 menu.** DONE 2026-11-28 (crates/sr2-hook/src/overlay, opt-in with
  `sr2-imgui.txt`; all pages and the F8 label box ported, mouse, wheel and keyboard play-tested). Left over:
  make it the default menu and remove the old one. Original plan: Use Dear ImGui (Rust bindings with the Direct3D 9 backend) and draw at
  `EndScene` / `Present`. That gives:
  - real anti-aliased rounded corners, any font, icons and mouse support;
  - no dependence on the game's HUD state.

  The work:
  - save and restore the render state;
  - handle device loss (the game's IDirect3DDevice9Lost wrappers);
  - feed input to ImGui;
  - port the Player, World, Cheats, Shops and Logging pages and the F8 label box.
- **Remake of the in-game UI:** a modern, mouse-clickable version of the game's own menus and HUD, such as the
  pause menu, map, phone, store menus, options and HUD widgets.
  - Builds on the ImGui renderer above.
  - The game draws these through its vint UI system (Lua scripts + vint_* bindings, docs/analysis/49_vint_system.md).
    The likely route is to replace the screens one at a time, while the game logic underneath, such as buying an item
    or changing a setting, keeps calling the game's own functions.
  - Adds mouse support where the original is keyboard/controller only.
- **Automatic bisect script:** launch with a skip list, auto-press Continue, wait for a crash or steady frames,
  then halve the list.

## Later: optimisation (when most of the game is in Rust)

- **Frame drops while driving (reported 2026-11-28).** The log shows dips to about 32-35 fps while driving; the
  original game is known to run poorly on modern PCs. Agreed with the user to optimise near the end, once the slow
  paths are our own code. First check with `all_ports` that ports are not the cause.

