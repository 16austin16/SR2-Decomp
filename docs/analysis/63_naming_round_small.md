# 63: Naming round on small unnamed functions (301 names, 50 ranked port candidates)

Input: `bin/SR2_pc.unpacked.exe`, `docs/functions.csv` (14,747 rows), `tools/x86dis.py`, `tools/xrefs.py`, `tools/rtti_dump.py`, docs 40 to 62 (mainly 57, 58, 60, 61).
Output: `docs/candidates_doc63.csv` (address,name,subsystem,status,notes), 301 rows (296 `named`, 5 `documented`), none of which is in `functions.csv`. `functions.csv` and all `.rs` files are untouched.
Scratch scripts are in the session scratchpad `doc63/` (`lib.py` loader, `build.py` function-start sweep, `cand.py` candidate set, `rank.py` ranking, `card.py` disassembly card printer with global-referrer annotation, `refs.py` immediate and data-pointer references).

## 1. Method

1. **Function starts.** About 32,300 starts: every `functions.csv` row, every E8/E9 target in .text preceded by CC, 90, C3 or a `ret n` (same sweep as doc 60), plus every .rdata/.data pointer into .text with the same padding test. A function body is the span up to the next start with trailing CC trimmed.
2. **Candidates.** Starts not in `functions.csv` whose body is 16 to 200 bytes: 9,240 functions. Vtable slots of the RTTI classes were checked too: every slot of every game class is already named (3,116 `::vfN` rows), so the vtable route added nothing.
3. **Ranking.** Each candidate was scored by its call sites: 3 points per caller that is a `rust` function, 1.5 per other named non-library caller, +2 for a `luafn_*` caller, 0.3 for an unnamed caller, 0 for CRT / Havok / GameSpy / Lua callers. 1,828 candidates score 3 or more, 3,672 score 1.5 or more. Read order: score >= 3 up to 64 bytes (all 402), score 1.5 to 3 up to 48 bytes, score >= 3 from 65 to 100 bytes (about 190 of 463), score 0.5 to 1.5 up to 48 bytes (70 of 118), and the 15 candidates referenced from named code through `push offset` or data tables.
4. **Evidence per name.** Capstone disassembly cards with callee names, strings, and for every global the names of the named functions that reference it (built by scanning all named bodies for absolute operands). Name sources in order of trust: strings (`"sr2_city"`, `"5552628"`, the attribute names `X Y Z` / `R G B`), the owner of a table (0x2AEF860 is read by `xtbl_load_drugs`, 0x21F2AA8 by `shops_do_frame`, 0x2526C94 by `xtbl_load_neighborhoods`; 0x2FAD290 is the vehicle info table because `[vehicle+0x84E4]` points into it), the callers' names, and the object layout from docs 57 and 60 (table 0x2149C64, `[obj+0x44]` handle, `+0x4C` type with 5 = vehicle, `+0x84D8` sim state, `+0x84E4 -> +0x9C` class).
5. **Conventions.** Same as doc 60: lower snake_case with the subsystem prefix; register-argument functions carry the register in the suffix (`_eax`, `_ecx_edx`); when the role of a field or table is not proven the name states the field or table (`human_field_1178_b8_nonzero_eax`, `table_29e6c28_handle_valid`) instead of guessing. Byte-identical twins get `_a` / `_b` suffixes. All 301 addresses were checked as real starts, not in `functions.csv`, unique; names are unique and not in `functions.csv`.

## 2. Summary by subsystem (301 names)

| subsystem | n | what |
|---|---:|---|
| human | 39 | flag / field predicates on the human struct (+0xC4, +0x1162, +0x1163, +0x1178, +0xE88), human_state5 anim id selectors, weapon-info flag bits |
| vehicle | 29 | class predicates (`vehicle_class_is_2/4`), handle-form accessors over table 0x2149C64, vehicle info table helpers, aircraft / brake wrappers |
| script | 28 | circular name-crc lists (objects, doors, triggers, positions, searchlights), script thread stack push / pop, trigger type loops |
| ui | 25 | screen-state tests, pushback / cellphone state, HUD tables, text formatting buffers, browser cursor wrap |
| ai | 17 | order slot / scheduled task lookups, spawn info groups, distant ped / vehicle entry resets, notoriety tables |
| render | 17 | gfx command reader twins, render-list pushes, flags, thread-state getters |
| audio | 15 | voice slot lookups, handle validity, foley touch table, category / focus lookups |
| util | 14 | string and array helpers (toupper, wide/narrow truncate, pointer hash probe, array remove / index) |
| progression | 13 | cash clamp helpers, shop / drug / outfit / pcu item tables |
| missions | 11 | deadline setters, mission table lookups, mission subsystem notifiers |
| anim | 10 | rig slot lookups by handle, morph / trigger name lookups, pose buffer clear |
| world | 8 | neighborhood table, city instance flags, navpoint lookup |
| activity | 8 | activity / tag / table lookups |
| object | 8 | object handle resolvers (type 0xC, human), kind predicates |
| data | 8 | xml attribute readers (R G B, X Y Z), child value helpers |
| effects | 7 | effect-handle stop wrappers, explosion table lookup |
| multiplayer | 7 | lobby / race / team table lookups |
| weapons | 7 | weapon class / info lookups, store ammo take |
| math | 6 | vec3 dot, mat33 copies, random table pick, time-window checks |
| streamman | 6 | peg / rsched / job table helpers |
| file | 5 | stream write u16 / u32 / string, async cancel flag |
| net | 4 | registration slot priority, remote handle map |
| physics | 3 | transform slot store, body table, ragdoll release |
| vint | 3 | input event byte, state table init |
| camera | 1 | mode 11 reset |
| cutscene | 1 | cutscene slot reset |
| debug | 1 | debug vsnprintf wrapper |

Most names are direct callees of AI order handlers (`ai_order_kXX_*`), `player_controls_*`, `human_*` update functions, the `luafn_*` bindings and the xtbl loaders. About 85 of the 301 are leaf predicates of 16 to 40 bytes with no callees.

## 3. What did not work

* The highest-scoring candidates (0xBF8970 / 0xBF8CA0 text-stream token matchers, 0xC07160 xtbl hash lookup, 0x7A2130 / 0x7A20A0 / 0x7A1EA0 / 0x7A2030 message-list helpers on head 0x1F91040, 0xA26380) have 70 to 250 callers but need the surrounding parser or HUD structures; I named only the ones whose role was visible in the 50 to 100 bytes (for example `audio_voice_slot_find_for_object_ecx`).
* Vtable slots: all game-class slots are already named, so the vtable pool is empty. CRT, Havok (`hkThreadMemory` wrappers, hash probes with 24 to 58 callers whose owners are only Havok classes), GameSpy and Lua helpers were skipped on purpose; `ptr_hash_probe_index_ecx` / `ptr_hash_set_init_esi` are the only Havok-adjacent ones kept (their callers are mixed game code).
* Candidates without call sites (score 0, about 1,230 under 48 bytes) are mostly dead code, table-jumped switch bodies, or the second half of a function whose first start ends in `ret` (0x418540 also holds `human_field_11c6_bit2` right behind it; several `0x4B..`/`0x9B..` entries have a sibling start hidden behind them). They were only sampled. Bodies that include a second function are named after the first one.
* Script list owners remain guesses for 0x2E896B4 / 0x2F9B18C / 0x2F25254 / 0x2E95C64 / 0x2F8E88C: they are the script object lists behind `luafn_object_destroy`, `script_door_find_by_name`, `script_position_from_name` and the script triggers; their class names are not proven, so the finders carry the list address.
* Only about 40% of the cards I read were nameable with evidence; the rest were large wrappers, unnamed-global readers or x87 helpers and were left out.

## 4. Fifty easiest port candidates (ranked)

All are leaves (no callees except where noted), 16 to 90 bytes, and need only the struct offsets in the CSV note. Ranked by simplicity first, then caller count; the first 30 are single-expression predicates or selectors.

| # | Address | Name | Callers / notes |
|---|---|---|---|
| 1 | 0x00AB5140 | vehicle_class_is_2 | 18 callers; EAX=vehicle or 0; AL = ([[veh+0x84E4]+0x9C] == 2); sibling of vehicle_class_is_1 / vehicle_is_helicopter |
| 2 | 0x00AB51D0 | vehicle_class_is_4 | 15 callers; EAX=vehicle or 0; AL = ([[veh+0x84E4]+0x9C] == 4) |
| 3 | 0x00AE2920 | vehicle_handle_is_helicopter | 4 callers; ECX=handle; type 5 and [[obj+0x84E4]+0x9C]==3; handle form of vehicle_is_helicopter |
| 4 | 0x0040EA40 | vec3_dot_eax_ecx | 15 callers; EAX=&a, ECX=&b, result ST0 = f32((a.y*b.y + a.x*b.x) + a.z*b.z); 15 callers; no stack args |
| 5 | 0x009F5CC0 | ui_screen_state_is_8 | 1 callers; AL=1 iff [0xE8CF80] == 8 or [0xE8CF7C] == 8 (interface_screen_state); ui_blocks_player |
| 6 | 0x00549A30 | ui_screen_state_is_9 | 1 callers; AL=1 iff [0xE8CF80] == 9 or [0xE8CF7C] == 9; ui_blocks_player |
| 7 | 0x007BA420 | ui_screen_state_is_4 | 2 callers; AL=1 iff [0xE8CF80] == 4 or [0xE8CF7C] == 4; ui_blocks_player |
| 8 | 0x009823D0 | human_flags_c4_low2_set_eax | 4 callers; EAX=human or 0; AL=1 iff [h+0xC4] & 3 |
| 9 | 0x00782CE0 | human_flags_1162_low2_set_eax | 4 callers; EAX=human or 0; AL=1 iff [h+0x1162] & 3 |
| 10 | 0x006A7060 | pushback_state_is_5_or_6 | 7 callers; AL=1 iff [0x1450380] is 5 or 6; pushback_do_frame and HUD callers |
| 11 | 0x00566430 | pushback_state_e3f8_is_1_or_2 | 2 callers; AL=1 iff [0xE9E3F8] is 1 or 2 |
| 12 | 0x004B83D0 | city_instance_type_is_7_or_8_eax | 2 callers; EAX=city instance; AL=1 iff dword [eax+0x20] is 7 or 8 |
| 13 | 0x004B45F0 | city_current_chunk_flag_bit3 | 2 callers; AL = bit 3 of [[0x2612D00]+0x20], 0 if pointer null; occluders_select / city_instance_submit |
| 14 | 0x004B4470 | city_current_chunk_flag_bit8 | 2 callers; AL = bit 8 of [[0x2612D00]+0x20], 0 if pointer null; sibling of city_current_chunk_flag_bit3 |
| 15 | 0x00621390 | object_kind_18_in_1_to_5_eax | 1 callers; EAX=object; AL=1 iff [eax+0x18] is 1..5 |
| 16 | 0x00B72F10 | object_kind_34_is_0b_eax | 2 callers; EAX=object or 0; AL=1 iff [obj+0x34]==0xB |
| 17 | 0x006019E0 | object_kind_34_is_4_or_5_or_null_eax | 1 callers; EAX=object; null gives 1; else AL = ([eax+0x34]-4) unsigned <= 1 |
| 18 | 0x009B8A30 | anim_id_is_a2_to_a4_eax | 3 callers; EAX=id; AL=1 iff 0xA2 <= id <= 0xA4 |
| 19 | 0x00997360 | human_state5_anim_id_19e_by_f64 | 1 callers; ECX=human; signed byte [h+0xF64]: 0 gives 0x19E, 1 gives 0x19F, 2 gives 0x1A0, else -1 |
| 20 | 0x009973C0 | human_state5_anim_id_1a1_by_f64 | 1 callers; ECX=human; [h+0xF64] 0/1/2 gives 0x1A1/0x1A2/0x1A3, else -1 |
| 21 | 0x00997390 | human_state5_anim_id_1a5_by_f64 | 1 callers; ECX=human; [h+0xF64] 0/1/2 gives 0x1A5/0x1A6/0x1A7, else -1 |
| 22 | 0x009973F0 | human_state5_anim_id_1aa_by_f64 | 1 callers; ECX=human; [h+0xF64] 0/1/2 gives 0x1AA/0x1AB/0x1AC, else -1 |
| 23 | 0x0097F550 | human_weapon_info_flag_bit12_eax | 4 callers; EAX=human; weapon slot byte [h+0xB25]; bit 12 of the 0x74-byte weapon record flags at +0x48 (twin of ..._bit13 |
| 24 | 0x0097B8C0 | human_weapon_info_flag_bit13_eax | 1 callers; EAX=human; same as ..._bit14_eax but bit 13 of [rec+0x48] |
| 25 | 0x0097B8F0 | human_weapon_info_flag_bit14_eax | 1 callers; EAX=human; weapon slot byte [h+0xB25] (0xFF gives 0); record 0x74 bytes in table [0x25296C4]; returns bit 14 o |
| 26 | 0x00970C30 | cash_times_100_clamp_store | 11 callers; ECX=amount, EAX=&out; out = amount*100 saturated to +-2,000,000,000 (0x77359400 / 0x88CA6C00); unconditionally |
| 27 | 0x00545CE0 | cash_subtract_clamp_ecx | 4 callers; ECX=&cash (int32), stack amount; cash - amount computed in 64 bit then clamped to [-2000000000, 2000000000] (0 |
| 28 | 0x00BD5570 | gfx_cmd_read_u32_a | 10 callers; EAX=reader, reads dword at [[eax+0x14]] to *arg, advances cursor +4; used by gfx_execute_commands |
| 29 | 0x00BD5650 | gfx_cmd_read_vec4 | 3 callers; EAX=reader, EDX=&out; copies 16 bytes at [[eax+0x14]] to out and advances cursor 0x10; gfx_execute_commands |
| 30 | 0x00AAE6F0 | vehicle_handle_get_sim_state | 11 callers; ECX=handle; resolves object table 0x2149C64, requires type [+0x4C]==5, returns byte [obj+0x84D8] |
| 31 | 0x00AAB290 | vehicle_handle_flag_8f48_bit8 | 9 callers; ECX=handle; resolves object type 5; returns ([obj+0x8F48]>>8)&1 |
| 32 | 0x00AAE720 | vehicle_handle_get_field_554 | 12 callers; ECX=handle; resolves in object table 0x2149C64, type [+0x4C]==5 and sim state [+0x84D8]==1, returns [obj+0x554 |
| 33 | 0x009F58D0 | human_field_1178_b8_nonzero_eax | 21 callers; EAX=human; [h+0x1178] non-null and [that+0xB8] non-zero |
| 34 | 0x00994E70 | human_anim_state_is_170_eax | 1 callers; EAX=human; AL=1 iff [[h+0x5E0]+0x40] == 0x170 or [[h+0x5E0]+0x6C] == 0x170 |
| 35 | 0x00971DE0 | human_anim_164_is_52b_or_52d_eax | 2 callers; EAX=human; [[h+0x5E0]+0x164] is 0x52D or 0x52B; human_ai_think |
| 36 | 0x006122D0 | player_anim_164_is_33f | 1 callers; player [0x21703D4]: [[p+0x5E0]+0x164] == 0x33F |
| 37 | 0x006122B0 | player_anim_164_is_minus1 | 1 callers; player [0x21703D4]: [[p+0x5E0]+0x164] == -1 |
| 38 | 0x009635A0 | human_npc_field_1178_has_178_eax | 11 callers; EAX=human; kind [h+0x3CC]==2, [h+0x1178] non-null and byte [[h+0x1178]+0x178] non-zero |
| 39 | 0x009C4FF0 | human_equipped_weapon_field_2c_nonneg_eax | 11 callers; EAX=human; AL=1 iff [h+0x10CC] and its [+0xC4] exist and [[+0xC4]+0x2C] >= 0 |
| 40 | 0x009B7450 | human_field_e88_is_2_or_5_eax | 3 callers; EAX=human; AL=1 iff [h+0xE88] is 2 or 5 |
| 41 | 0x004484D0 | human_state_zero_and_flag_150_bit7_eax | 6 callers; EAX=human; if byte [h+0x149]!=0 returns 0 else [h+0x150]>>7 |
| 42 | 0x0041D110 | ai_order_k0b_flags_150_bits5_6_set | 2 callers; EAX=order; AL=1 iff bits 0x20 and 0x40 of byte [order+0x150] are both set |
| 43 | 0x00406680 | human_field_1163_bit6_unless_state3 | 5 callers; EAX=human, ECX=human; state byte [eax+0x149]==3 gives 0 else ([ecx+0x1163]>>6)&1 |
| 44 | 0x00D079E0 | physics_transform_slot_store | 10 callers; EAX=&id (0 or >0x80 skip), ECX=&pos (3 dwords), stack &mat33; slot 0x324F7C4 + id*0x4C: pos at +4..+0xC, mat33 |
| 45 | 0x00783950 | cellphone_state_is_b_d_or_e | 1 callers; AL=1 iff [0x29DC1E8] is 0xB, 0xD or 0xE |
| 46 | 0x00D1C2F0 | render_flags_252a2a3_and_252a2ec | 6 callers; AL=1 iff bytes 0x252A2A3 and 0x252A2EC are both non-zero; mesh_render_depth |
| 47 | 0x00740070 | ui_overlay_flags_all_clear | 31 callers; AL=1 iff bytes 0x2527F27, 0x2527F48, 0x2527F7E, 0x2527F7F are all zero; 31 callers in ovl_activity_type::updat |
| 48 | 0x004920C0 | foley_touch_dword_by_index_ax | 4 callers; AX=index (0xFFFF gives 0); returns dword at [0xF538A0]+idx*12+4 (xtbl_load_foley_touch table) |
| 49 | 0x00787090 | cellphone_entry_from_index_eax | 4 callers; EAX=index; valid when 0<=i<[0x2528400]; returns 0x29DC238 + i*0x3AC else 0 |
| 50 | 0x006E9340 | anim_motion_def_ptr_from_index_eax | 24 callers; EAX=index <[0x2527D6C]; returns 0x15B8800 + idx*0x54 else 0; reverse (pointer to index, 0xFFFF on miss) follow |

Port notes: for the predicates with `EAX` / `ECX` register arguments follow the doc 60 recipe format (calling convention, clobbered registers, compare polarity). `vec3_dot_eax_ecx` (0x40EA40) computes `(a.y*b.y + a.x*b.x) + a.z*b.z` with the sum stored once as f32 (same x87 pattern as `vec3_length_sq_eax`). `cash_times_100_clamp_store` saturates at the thresholds visible in the listing (inputs above 20,000,000 or below -20,000,000 take the clamp branch before the multiply). `physics_transform_slot_store` (0xD079E0) is the second half of the already ported `vehicle_transform_store`. The gfx_cmd_read_u32 family has 7 byte-identical twins (a to g, 0xBD55B0..0xBD5630 and 0xBD5570, 0xBD56A0); port one body and register all addresses.

## 5. Open items

* Merge `docs/candidates_doc63.csv` into `docs/functions.csv` (adds 301 rows).
* A second pass over the roughly 270 unread candidates with score >= 3 between 65 and 100 bytes and the 1,000+ with score 1.5 to 3 should yield another 150 to 200 names at the same rate; the bottleneck is evidence per function, not the pool.
* Prove the identity of the five script lists (0x2E896B4, 0x2F9B18C, 0x2F25254, 0x2E95C64, 0x2F8E88C) from `luafn_object_*` / trigger loaders so the finders can be renamed.