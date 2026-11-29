# 65: Naming round n1 (72 names, address range 0x401230-0x60C6C0 low-score tail)

Input: `bin/SR2_pc.unpacked.exe`, `docs/functions.csv`, docs 63 and 64, list `list_n1.txt` (796 unnamed starts of 16-200 bytes). Output: `docs/candidates_doc65.csv` (15 `named`, 57 `documented`, every note ends in `(65)`). `functions.csv` and all `.rs` files untouched.

## 1. Method

Read the disassembly cards of list rows 0-520 in score order, then the filtered tail (cards with strings, or whose only caller is a `xtbl_*` / `*_parse_record` / `game_init_systems` function) of rows 520-796. Evidence used: strings (`"hud_touch_combo"`, `"fire_sticky"`, `"string_hash_table"`, `"car_jump_dust"`, `"FUZZ: Unknown parameter for this crime: %s"`), owner functions of tables (crib table 0x25274C0, garage rows 0x2797BE0, wind 0x2526E34, spawn info 0xF60D90), single named callers, and object-layout facts from docs 57 / 60 (`[obj+0x4C]` type, handle table 0x2149C64). About 90 percent of the cards were skipped: the range is dominated by AI order glue (`ai_order_k*`), glued neighbours, Havok / STL / CRT code, and handle-validation fragments with no distinguishing field. Check script: all 72 addresses are starts from the list, absent from functions.csv, unique; all names unique and absent from functions.csv.

## 2. Counts by subsystem

| subsystem | n |
|---|---:|
| audio | 14 |
| world | 11 |
| missions | 7 |
| ai | 6 |
| effects | 6 |
| math | 5 |
| data | 4 |
| util | 4 |
| progression | 4 |
| render | 4 |
| ui | 2 |
| camera | 2 |
| script | 1 |
| vehicle | 1 |
| weapons | 1 |

## 3. Notable finds

* Cash arithmetic: `cash_sub_clamped_i64_ecx_eax_stack` (0x545C70) and `cash_add_clamped_i64_ecx_eax_stack` (0x549D10) are the 64-bit saturating add / subtract (clamp to +-2,000,000,000: 0x77359400 / 0x88CA6C00) behind `crib_customization_charge_*` and the crib purchase.
* Crib table 0x25274C0 (0x19C-byte rows, count [0x25274B8]) now has two finders: by name (`crib_find_index_by_name`) and by hash (`crib_find_by_name_hash_ecx`).
* Name-lookup family over xtbl tables (stricmp / hash / crc32 linear searches): wind types (0x2526E34, 0x28 rows), shell types (0xF847A8, 12 rows), spawn info (0xF60D90, 0x674 rows), time-of-day records (0x263AF58, 0x84 rows), foley effect / collision tables (0xF5389C / 0xF53898), vehicle physics type table 0xF52E58, string hash table 0x260B644 (`hash_table_260b644_find_or_add_stack_key_flag`, 0x4A5F60, 100 callers).
* AI list initialisers called from `xtbl_load_ai_rank_attribs`: `ai_groups_lists_init`, `ai_vehicle_assignments_lists_init`, `ai_round_robin_state_init`, `ai_vehicle_records_lists_init`; they own the globals behind `ai_groups_release_finished` and the `*_prune` functions.
* `game_init_systems` sub-inits: `string_hash_table_init`, `explosions_lists_init`, `feedback_tables_init`, `glares_init_reset`, `jump_dust_effects_init`, `bloodsplat_textures_init`, `fire_sticky_effect_hashes_init`.
* Pushback / diversion hood records: entries of 0x24 bytes at `[obj+0x1288]` (count `[obj+0x133C]`), type-7 handles are triggers; `pushback_hood_triggers_set_active_stack`, `diversion_triggers_update_active_by_flag_stack`.
* Byte-identical twins: `audio_foley_cue_max_distance_eax_a` / `_b` (0x479710 / 0x479D10).

## 4. Ranked port candidates (small, leaf, clear)

| # | Address | Name |
|---|---|---|
| 1 | 0x005e6b20 | math_vec3_equal_ecx_edx |
| 2 | 0x0042eea0 | math_vec3_cross_ecx_stack_to_eax |
| 3 | 0x00545c70 | cash_sub_clamped_i64_ecx_eax_stack |
| 4 | 0x00549d10 | cash_add_clamped_i64_ecx_eax_stack |
| 5 | 0x0049edb0 | player_in_chunk_volume_flag8_eax |
| 6 | 0x00548330 | crib_find_index_by_name |
| 7 | 0x00549300 | crib_find_by_name_hash_ecx |
| 8 | 0x00427580 | math_float_to_half_stack |
| 9 | 0x004c7570 | gfx_set_color_floats_stack |
| 10 | 0x006097c0 | xtbl_driver_bailout_field_18_get_eax |
| 11 | 0x00479710 | audio_foley_cue_max_distance_eax_a |
| 12 | 0x00479d10 | audio_foley_cue_max_distance_eax_b |
| 13 | 0x0046f700 | audio_cue_record_by_index_ax |
| 14 | 0x004a6430 | spawn_group_kind_find_by_name_edi |
| 15 | 0x004e4f10 | wind_type_find_index_by_name_stack |
| 16 | 0x004bdd40 | shell_type_find_by_name_stack |
| 17 | 0x004c6650 | time_of_day_record_find_by_name |
| 18 | 0x00541da0 | chunk_swap_info_find_by_id_stack |
| 19 | 0x004a47b0 | table_2526c58_find_by_id_ecx |
| 20 | 0x00555d60 | garage_row_find_by_field_10_14_18_esi |
| 21 | 0x005feac0 | pushback_hood_entry_find_by_handle_ecx_esi |
| 22 | 0x00509650 | mem_copy_0x44_bytes_ecx_to_eax |
| 23 | 0x004bab10 | mem_copy_0x54_bytes_ecx_to_eax |
| 24 | 0x00465a00 | math_float_approach_target_ecx_current_edx_rate_stack |
| 25 | 0x00545f10 | lua_push_bool_from_byte_ptr_ecx_eax |

Re-check before porting: the glued neighbours of 0x418540 and 0x55f620 were not named; `table_2526c58_*` owner is not proven (name states the global only).
