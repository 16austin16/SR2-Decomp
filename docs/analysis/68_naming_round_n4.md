# 68: Naming round n4 (123 names, address range 0xA6xxxx-0xD9xxxx list)

Input: `bin/SR2_pc.unpacked.exe`, `docs/functions.csv`, docs 57, 60, 63, 64, scratch list `list_n4.txt` (796 unnamed starts, 16-200 bytes). Output: `docs/candidates_doc68.csv` (address,name,subsystem,status,notes; 48 `named`, 75 `documented`, every note ends in `(68)`). `functions.csv` and all `.rs` files are untouched.

## 1. Method

Cards were read with `batch.py` in score order (rows 1-250 fully, then samples of rows 300-420, 480-540 and 560-620). Evidence, in order of trust: strings (`"Engine_Params"`, `"string_pool"`, `"(null)"`), named callees (`string_hash_lower`, `xml_find_child`, `xtbl_parse_*`, `vehicle_seat_occupant`, `rig_*`), single named callers, and the known tables (handle table 0x2149C64 with `[obj+0x4C]` type 5 = vehicle, `[[v+0x84E4]+0x9C]` vehicle class, rig table 0x340D240 with 0x5E8-byte rows indexed `idx mod 0xBE`, vehicle info rows 0x7D0 at 0x2FAD1F8). Conventions as in docs 63/64. Check script: every address is a list start, none in `functions.csv`, no duplicates, all names unique and absent from `functions.csv`.

## 2. Counts by subsystem

| subsystem | n |
|---|---:|
| vehicle | 30 |
| data | 22 |
| util | 13 |
| anim | 10 |
| crt | 7 |
| render | 6 |
| world | 4 |
| lua | 4 |
| script, ui, memory, math | 3 each |
| multiplayer, weapons, file, havok, effects | 2 each |
| streaming, progression, ai, missions, debug | 1 each |

## 3. Notable finds

* **xtbl child readers** (data): `xtbl_read_child_bool/int/short/byte_*` share one shape (xml_find_child, strncpy of `[node+0xC]`, `xtbl_parse_*`, store). Plus `xtbl_node_has_flag_child_named_eax` (0xB75500) and `xtbl_flag_children_to_bitmask_stack` (0xB75430): `"Flag"` children matched against a name list give a bit mask.
* **Text stream**: `text_stream_skip_space_and_comments_eax` (0xBF82F0), `_read_int_esi` (hex or decimal), `_read_vec3_edi_esi`; stream fields `+4` cursor, `+0x8C` line count. The very high-caller matchers 0xBF8970/0xBF8CA0 stay unnamed.
* **Rig table accessors**: eight thin wrappers that turn a rig index into `0x340D240 + (idx mod 0xBE)*0x5E8` and forward to a worker (`rig_row_from_index_then_ce8760_ecx`, `rig_pose_evaluate_blended_by_index_ecx_stack`, `rig_blend_weight_244_set_clamped_ecx_stack`, ...). New row fields: `+0x244` blend weight (clamped 0..1), `+0x5CC` lazily allocated buffer.
* **Vehicle layout**: seat records are `v+0x34C + i*0xA8` (8 of them), door records `v+0x560 + i*0x120` (count `[v+0x55C]`, name at `[[rec+0xB4]]`), seat handle array `[v+0x8ABC + i*0x24]` (count `[v+0x6CE8]`), class data pointer `v+0x2D4` (class 2) / `v+0x508` (class 3), three effect handles at `v+0x8C2C`, deadline stamp `v+0x8FFC`, flag byte `v+0x953A`.
* **Multiplayer activity mask**: 0xA6D1F0 / 0xA6D2E0 set / clear bit N of the 64-bit mask at 0x2223CB8 and, with the bool, broadcast packet 0x6B/'#' (id 1 / 0).
* **Time stamps**: `time_stamp_add_wrapped_esi` and two relatives implement the 0x6B49D200 / 0x94B62E00 wrap against the game time words 0xE843AC / 0xE843B4.
* **Mempool helpers**: `split_page_mempool_hash_find_or_add_esi` / `_remove_` and the pointer map at 0x3254A6C share the `x*0x9E3779B1`-style integer hash.

## 4. What did not work

About 80 percent of the cards read were skipped: Havok SSE helpers, Lua parser/GC internals, CRT locale/lock stubs, `net_send_*` packet builders (stack buffers of 0x500+ bytes, packet id in the first byte), and long object-graph walkers. Rows beyond 620 were not read. Names with weak evidence are `documented` and state the field offsets.

## 5. Ranked port candidates (small, clear, called from Rust)

| # | Address | Name |
|---|---|---|
| 1 | 0x00ab1740 | vehicle_phys_53c_by_handle_ecx |
| 2 | 0x00aa6f00 | vehicle_info_flags_5b0_bit9_eax |
| 3 | 0x00ab7200 | vehicle_flag_953a_bit1_by_handle_ecx |
| 4 | 0x00b03eb0 | vehicle_class_data_ptr_edx |
| 5 | 0x00aa6190 | vehicle_class_not_3_4_phys_flag180_bit1_eax |
| 6 | 0x00aa6210 | vehicle_class_not_3_4_phys_flag180_bit2_eax |
| 7 | 0x00aae4f0 | vehicle_info_field_3c_by_handle_ecx |
| 8 | 0x00b07ba0 | vehicle_interaction_rider_kind1_sub5_eax |
| 9 | 0x00ab4af0 | vehicle_deadline_8ffc_set_now_plus_300_ecx |
| 10 | 0x00aa37c0 | xtbl_float_e8798c_set_if_unit_range |
| 11 | 0x00c1a740 | vec4_min_in_place_ecx_edx |
| 12 | 0x00be5340 | mat33_rotation_y_esi_stack |
| 13 | 0x00c14ab0 | guid_compare_16_eax_ecx |
| 14 | 0x00c239a0 | byte_buffer_write_u16_be_eax_ecx |
| 15 | 0x00a94db0 | wstr_line_count_eax |
| 16 | 0x00bf2d10 | util_wstricmp_eax_ecx |
| 17 | 0x00bf2860 | util_strlower_copy_bounded_eax_stack |
| 18 | 0x00b81cc0 | util_wcscpy_safe_eax_ecx_stack |
| 19 | 0x00b81d50 | util_wstrlen_bounded_256_edx_esi |
| 20 | 0x00bdcb90 | crc32_lower_ucs2_ecx |
| 21 | 0x00bdd130 | time_stamp_add_wrapped_esi |
| 22 | 0x00bdd5f0 | time_stamp_set_delta_b4_wrapped_ecx_eax |
| 23 | 0x00a86e00 | lower_bound_dword_key_rec8_eax_ecx_stack |
| 24 | 0x00ab8250 | unlockable_progress_223f1ec_add_clamped_stack |
| 25 | 0x00b75500 | xtbl_node_has_flag_child_named_eax |
| 26 | 0x00cebca0 | rig_blend_weight_244_set_clamped_ecx_stack |
| 27 | 0x00aa7460 | vehicle_seat_occupant_by_slot_ecx_edx |
| 28 | 0x00c96870 | crt_strstr |
| 29 | 0x00c9b602 | crt_wcsstr |
| 30 | 0x00bf82f0 | text_stream_skip_space_and_comments_eax |
