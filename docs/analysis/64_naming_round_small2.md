# 64: Second naming pass on small unnamed functions (222 names, 50 ranked port candidates)

Input: `bin/SR2_pc.unpacked.exe`, `docs/functions.csv` (already containing doc 63's 301 names), docs 60 and 63, `tools/x86dis.py`. Output: `docs/candidates_doc64.csv` (address,name,subsystem,status,notes; 87 `named`, 135 `documented`, every note ends in `(64)`). `functions.csv` and all `.rs` files are untouched. Scratch scripts: session scratchpad `doc64/` (copy of `doc63/`, plus `b3.py` card batch printer and `names64.txt`, the pipe-separated source of the CSV).

## 1. Method

1. Reused doc 63's loader, function-start sweep (`base.pkl`) and candidate set (9,240 starts of 16 to 200 bytes). Rebuilt the global-referrer map (`gref.py`) and the ranking (`rank.py`) against the new `functions.csv`, so doc 63's 301 names now count as named callers and as global owners; 8,939 candidates remain.
2. Read order: score >= 3 at 65 to 100 bytes (all 430 cards, in score order), then score 1.5 to 3 at 16 to 48 bytes (all 297), then the first ~100 cards of score 1.5 to 3 at 49 to 100 bytes. Cards are cut at the first `int3`, so glued neighbours are not misread.
3. Evidence per name, in order of trust: strings (`"Hud_has_focus"`, `"molotov"`, `"Default"`, `"Ambients"`, `"SELECT"` / `"SIGN_IN"`), named callers (`luafn_*` bindings gave about 40 names, `xtbl_load_*` parsers, diversion / mission `::update`), the owner of a table (neighborhood table 0x2526C94, panic reactions 0x253EF58, weapon-info table 0x22D7BCC, rig table 0x340D240, vehicle info rows of 0x7D0 bytes) and the object layout from docs 57, 60, 63 (handle table 0x2149C64, `[obj+0x4C]` type, `[[v+0x84E4]+0x9C]` class, `[v+0x8F48]` / `[v+0x8F50]` flag words). When a role was not proven the name states the field, bit or table (`vehicle_flags_8f50_bit4_and_bit6_or_bit8_eax`, `list_2526b84_contains_esi_edx`).
4. Conventions as in docs 60 / 63: lower snake_case with the subsystem prefix, register arguments as suffix (`_eax`, `_ecx_edx`), byte-identical twins get `_a` / `_b` / `_c`. All 222 addresses were checked: real function starts from the sweep, inside the candidate set, not in `functions.csv`, unique; all names unique and absent from `functions.csv`.

## 2. Summary by subsystem

| subsystem | n |
|---|---:|
| vehicle | 27 |
| script | 22 |
| ui | 18 |
| missions | 17 |
| world | 13 |
| human | 12 |
| audio | 10 |
| anim | 10 |
| ai | 9 |
| effects | 9 |
| math | 8 |
| net | 8 |
| weapons | 8 |
| progression | 7 |
| data | 7 |
| util | 6 |
| cutscene | 5 |
| render | 4 |
| physics | 4 |
| vint | 4 |
| multiplayer | 4 |
| file | 3 |
| activity | 2 |
| streamman | 2 |
| player | 1 |
| debug | 1 |
| object | 1 |

Patterns that produced many names at once: script-list finders (the circular-list "first node where `vf0(node)` is true" shape, 11 names over the lists 0x2F369D4, 0x2F3524C, 0x2F25254 (3 twins), 0x2E896B4 (3 twins), 0x2E7DF0C, 0x2F8E88C, 0x2F30B5C, 0x2EFF40C, 0x2C0F894), reference-list adders (`ref_list_add_type0/1/4`), per-name table finders called from `luafn_*` bindings (`spawn_region_find_by_name`, `parking_spot_find_by_name`, `weapon_record_74_find_by_name`, `activity_kind_index_by_name`), vehicle class / flag predicates, and the rig-slot accessors over table 0x340D240.

## 3. What did not work

* The very high caller counts (0xBF8970 / 0xBF8CA0 token matchers, 0x7A2130 / 0x7A20A0 / 0x7A1EA0 / 0x7A2030 HUD message list helpers, 0xA26380) stayed unnamed again: they need the text-stream and HUD message structures, which no leaf in this pass defines. Only the bool reader `text_stream_read_bool_eax` (0xBF8CF0) was usable.
* About 55 to 60 percent of the cards read were skipped: Havok SSE matrix helpers (0xD776D0, 0xD77C10), Lua parser / stack helpers, GameSpy buffer helpers, CRT x87 stubs, std::basic_streambuf pieces, and multi-function bodies whose first half is a thunk.
* Several candidates are the glued first half of two functions (0x9636F0 also holds a jump-table switch, 0x7371A0 a second function at 0x7371D0); the name describes the first one and the note says so.
* The rig table (0x340D240, 0x5E8-byte rows), the weapon "record" table 0x25296C4 (0x74-byte rows) and the weapon-info table 0x22D7BCC (0x498-byte rows) are three different tables. The `weapon_info_class_is_*` / `_is_molotov` predicates (0xB72EB0..0xB72F50) test a record whose name is at +0 and class at +0x34; I could not prove which weapon table it is, so they keep the neutral `weapon_info_` prefix. Re-check before porting.
* 0xADD870 / 0xADD8C0 are an x87 sign pair: the first returns 1 when the float at `[[v+0x53C]+0x4F8]` is negative, the second when it is positive (derived from the `fnstsw` bit tests); the names carry the sign.
* Time-stamp wrap logic (`0x6B49D200` / `0x94B62E00` / `0x35A4E900`) appears in about 15 candidates (deadline setters, `game_time_delta_wrapped_eax`); those were named only when the owner field was visible.

## 4. Fifty easiest port candidates (ranked)

All are leaves or near-leaves (at most a few jumps, no unnamed callees), 19 to 90 bytes. Ranked: single-bit / compare predicates first, then small selectors and table lookups.

| # | Address | Name | Notes |
|---|---|---|---|
| 1 | 0x00ab6e00 | vehicle_flag_8f48_bit1_eax | 1 callers, 19 B; EAX=vehicle or 0 |
| 2 | 0x009dd9a0 | player_field_14c4_get | 1 callers, 19 B; returns dword [player+0x14C4] (player [0x21703D4]) or 0 |
| 3 | 0x00b72eb0 | weapon_info_flag_c_bit0_eax | 1 callers, 19 B; EAX=weapon info or 0 |
| 4 | 0x00b72ef0 | weapon_info_class_is_13_eax | 1 callers, 19 B; EAX=weapon info or 0 |
| 5 | 0x00b72f30 | weapon_info_class_is_0f_eax | 1 callers, 19 B; EAX=weapon info or 0 |
| 6 | 0x00abee00 | human_attachment_type_is_6_or_19_eax | 1 callers, 25 B; EAX=attachment |
| 7 | 0x00abeda0 | human_attachment_type_is_2_or_3_eax | 5 callers, 89 B; EAX=attachment |
| 8 | 0x00ab50c0 | vehicle_info_field_2c0_is_8_eax | 4 callers, 60 B; EAX=vehicle or 0 |
| 9 | 0x00ab5280 | vehicle_info_index_class_is_3_eax | 1 callers, 36 B; EAX=vehicle info index (0..[0x252A0D8]) |
| 10 | 0x00aabff0 | vehicle_flags_8f50_bit4_and_bit6_or_bit8_eax | 1 callers, 30 B; EAX=vehicle |
| 11 | 0x0095e6b0 | human_field_111c_differs_from_player_eax | 10 callers, 65 B; EAX=human |
| 12 | 0x005483a0 | table_25274c0_entry_from_index_eax | 4 callers, 24 B; EAX=index |
| 13 | 0x005c2930 | vehicle_obstacle_by_word36_eax | 8 callers, 36 B; EAX=object |
| 14 | 0x00851530 | net_id_counter_168d678_next | 2 callers, 31 B; returns the next id of the counter at [[0x168D678]+0x38], wrapping to [+0x30] once it reaches 0x10000 |
| 15 | 0x00a9d510 | damage_counter_subtract_clamp_eax_edx | 1 callers, 26 B; EAX=record {+4 max, +8 current}, EDX=amount |
| 16 | 0x00454140 | panic_reaction_value_by_order_eax | 1 callers, 32 B; EAX=order |
| 17 | 0x00aa3790 | xtbl_float_e87988_set_if_unit_range | 1 callers, 42 B; stack float |
| 18 | 0x00aa3700 | xtbl_float_e87980_set_if_in_range | 1 callers, 46 B; stack float |
| 19 | 0x007371a0 | human_zero_vec4_140_160_stack | 1 callers, 39 B; stack human |
| 20 | 0x0061d9a0 | stunt_peel_out_info_init | 1 callers, 34 B; sets [0xEA08C0], [0xEA0958], [0xEA095C] to -1, [0xEA08B0] to 0xDF6994 and returns 0xEA08B0 (the diversion info record) |
| 21 | 0x005285c0 | render_shadow_list_add_ecx_stack | 1 callers, 42 B; ECX=a, stack b |
| 22 | 0x00a17600 | nav_chunk_list_add_stack | 1 callers, 48 B; stack ptr |
| 23 | 0x00b168f0 | vehicle_interactions_find_slot_by_value_ecx_edx | 4 callers, 30 B; ECX=vehicle, EDX=value |
| 24 | 0x00b71790 | weapon_info_find_by_field_44_esi | 1 callers, 37 B; ESI=value |
| 25 | 0x00545500 | crib_entry_find_by_field_64_eax_edi | 1 callers, 46 B; EAX=crib set, EDI=key |
| 26 | 0x005552c0 | ovl_garage_in_overlay_stack | 3 callers, 47 B; AL=1 iff the overlay stack ([0xEAC4E0], count [0xEAC4E8]) contains the ovl_garage object 0xE9DA70 |
| 27 | 0x007acd20 | overlay_29e8098_in_overlay_stack | 2 callers, 47 B; AL=1 iff the overlay stack ([0xEAC4E0], count [0xEAC4E8]) contains the overlay object 0x29E8098 |
| 28 | 0x00a8b970 | vehicle_obstacles_clear_flag_100000 | 1 callers, 47 B; clears bit 0x100000 of the first dword of every 0x3C byte entry (offset +0x10) of the table at [[0x2225B64]+4] (count [[0x2225B64]]) |
| 29 | 0x00940690 | spawn_node_list_increment_all | 1 callers, 35 B; walks the circular list at [0x2BE0A0C] (next at +0x60) adding 1 to dword [node+4] |
| 30 | 0x008bce00 | mp_snatch_player_slots_all_assigned_ecx | 1 callers, 42 B; ECX=snatch host instance |
| 31 | 0x004d0c70 | float_array_find_index_edi | 1 callers, 48 B; EAX={float* data, ?, int count}, EDI=pointer to float |
| 32 | 0x00805f30 | net_session_find_peer_by_id_eax_dx | 1 callers, 35 B; EAX=session, DX=word id |
| 33 | 0x008d09f0 | net_session_count_nodes_flag65_ecx | 7 callers, 41 B; ECX=session |
| 34 | 0x0048b190 | list_2526b84_contains_esi_edx | 10 callers, 48 B; ESI=word id, EDX=dword |
| 35 | 0x00c07120 | xtbl_string_hash_edx | 5 callers, 50 B; EDX=string (0 gives 0xFFFF in AX) |
| 36 | 0x004f18c0 | copy_0x60_byte_records_eax_edx_stack | 6 callers, 45 B; EAX=dest (0 skips), EDX=first, stack end |
| 37 | 0x00a8f310 | byte_lerp_to_int_al_cl | 4 callers, 65 B; AL=a, CL=b (bytes), stack float t |
| 38 | 0x00ceb1b0 | anim_job_slot_alloc | 2 callers, 70 B; appends a zeroed 0x1C byte slot to the table at 0x236FA00 (count [0x252A634]) |
| 39 | 0x006df020 | byte_to_unit_float_clamped_eax | 7 callers, 87 B; EAX=pointer to byte |
| 40 | 0x0096dc20 | human_anim_164_in_ranges_6f_7e_c1_df_132_139_eax | 12 callers, 76 B; EAX=human |
| 41 | 0x00add870 | vehicle_class_1_field_53c_4f8_negative_eax | 6 callers, 72 B; EAX=vehicle or 0 |
| 42 | 0x00add8c0 | vehicle_class_1_field_53c_4f8_positive_eax | 4 callers, 72 B; EAX=vehicle or 0 |
| 43 | 0x0058ccd0 | vec3_length_xz_eax | 3 callers, 71 B; EAX=pointer to vec3 |
| 44 | 0x0097f500 | human_seat_value_is_3_eax | 62 callers, 77 B; EAX=human or 0 |
| 45 | 0x0096e3a0 | human_timer_1024_tick_ecx | 2 callers, 87 B; ECX=human, stack dt |
| 46 | 0x00aab870 | vehicle_no_contact_or_flag84_bit0_eax | 8 callers, 41 B; EAX=vehicle |
| 47 | 0x00ab5340 | vehicle_class_2_or_3_no_contact_eax | 20 callers, 74 B; EAX=vehicle or 0 |
| 48 | 0x006c80e0 | cutscene_effect_handle_attached_esi | 2 callers, 68 B; ESI=handle |
| 49 | 0x0073ffc0 | ui_scaled_min_of_22dbfa8_22dbfac | 30 callers, 66 B; returns min(float [0x22DBFA8], float [0x22DBFAC]) * double [0xE5C268] on x87 |
| 50 | 0x00aa64e0 | vehicle_handle_class_float_ecx | 5 callers, 92 B; ECX=handle |

Port notes: follow the doc 60 recipe for register-argument functions (calling convention, clobbered registers, compare polarity). `vehicle_class_1_field_53c_4f8_negative_eax` / `_positive_eax` use `fldz; fcomp; test ah,...`: reproduce the unordered case. `xtbl_string_hash_edx` returns the hash in EAX (AX = 0xFFFF for a null string) and only folds A-Z. `ui_scaled_min_of_22dbfa8_22dbfac` multiplies the smaller float by the double at 0xE5C268 (x87, one rounding to f32).

## 5. Open items

* Merge `docs/candidates_doc64.csv` into `docs/functions.csv` (adds 222 rows).
* Remaining pool: about 700 candidates of score 1.5 to 3 at 49 to 100 bytes and about 1,000 of score 0.5 to 1.5 are unread; evidence per card, not pool size, limits the rate (about one name per four cards read here).
* The script list owners from doc 63 are still unproven; this pass added predicate finders for them but not class names. Likely from callers: 0x2F25254 = script objects (`script_object_name`), 0x2E896B4 = script items (`script_item::vf3`), 0x2E7DF0C = script groups (`script_group::vf0`), 0x2F8E88C = triggers, 0x2F369D4 = spawn regions, 0x2F3524C = searchlights, 0x2C0F894 = parking spots.
