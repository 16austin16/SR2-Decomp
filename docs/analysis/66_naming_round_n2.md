# 66: Naming round n2 (78 names: 24 named, 54 documented)

Input: `docs/analysis/63`/`64` method, `docs/functions.csv`, list `list_n2.txt` (797 starts, 0x6xxxxx to 0x82xxxx range). Output: `docs/candidates_doc66.csv` (every note ends in `(66)`). `functions.csv` and all `.rs` files untouched.

## 1. Method

Read the first ~190 list rows as full cards (score order), then filtered the remaining rows by pattern: all cards with `stricmp` / `string_hash_*` / `string_crc32` / handle-table lookups (60 cards), and all cards of at most 72 bytes (131) plus a first slice of 73..140 bytes. Names rest on strings, the owner of a table, or a single named caller (`xtbl_load_*`, `luafn_*`, `*_parse_*`). Roughly 70 percent of the cards read were skipped: net packet builders with the common `0x5xx` stack-cookie prologue, Havok SSE, glued second halves, and state-machine bodies whose role needs more context. The target of 250 names was not reached; the list was read only partially (about 330 of 797 cards).

## 2. Counts by subsystem

| subsystem | n |
|---|---:|
| missions | 16 |
| ui | 15 |
| player | 9 |
| progression | 6 |
| cutscene | 6 |
| physics | 6 |
| net | 4 |
| world | 3 |
| audio | 3 |
| anim | 3 |
| data | 2 |
| effects, havok, vehicle, math, multiplayer | 1 each |

## 3. Notable finds

* HUD slot array `0x29E6C28`: 0x3C entries of 0x3C bytes, handles use the low 13 bits (`& 0x1FFF`, limit 0x3C) and the full handle is compared with `[entry+0x20]`. `[entry+0x34]` is a state 0..4 set by `hud_slot_set_state_eax` (0x79D1B0, 146 callers). Companion list of messages at `0x1F91040` (0x7A2130). Six `0x120`-byte HUD entries at `0x29E46F0`.
* Name-to-index tables located (all used by one parser each): minimap icons (0xDD1718, 0x81 names), PCR anims (0xE8D29C, 5), cutscene actions (0xDD2B28, 0x3F x 16 bytes), cutscene table (0xDD28A0, 0x34 x 12 bytes), anim groups (0xE8EDD0, 0x2B), mission kinds (0xDD3004, 7), stats (0xE95C00 name/id pairs), contacts (0x29DC25C, 0x3AC bytes, count 0x2528400), cellphone contacts (0x29DF058, 0x2C bytes), customization items/groups (0x25288B8 / 0x25288D0), player presets (0x252898C), PCR regions/presets (0x2528A10), unlockables (0x27DD018, 0xD0 bytes, count 0x145A29C, fields +0xB0/+0xB4).
* Name hash index `0x1450418` (0x52A dwords, bucket = key mod 0x52A with linear probing) over 16-byte records at `0x27D5A78`; builder 0x6ABDB0, finder 0x6ABCE0 (41 callers, including `panic_reactions_parse_priority`).
* Diversion slot table `0x27A5EF8` (0x24-byte slots, count `[0x2527B2C]`) and the trigger list `0x27A3FB4` (circular, node +8 = trigger handle, type 7).
* Taxi rival: activity `[0x2527888]` kind 0x10 holds per-slot scores at `+0x8C`.
* Physics body pointer table `0x290FAA0` (0x28-byte entries, 0x1388 max).

## 4. Skipped / open

Not named: 0x6A71F0 (session create + script thread), 0x69B9D0 and 0x81EBD0 / 0x832AD0 (network slot and dialog timeout twins), the many net packet builders with the stack-cookie prologue, and the multi-registration anim layer helpers 0x6EFBC0..0x6EFCF0 (need the layer struct +0xCC / 0x34 stride).

## 5. Port candidates (ranked, small and clear)

| # | Address | Name |
|---|---|---|
| 1 | 0x00729d70 | hk_vec4_mul_in_place_ecx_stack |
| 2 | 0x007ff350 | vec3_within_tolerance_ecx_edx_stack |
| 3 | 0x007064c0 | vec4_list_push_eax_edx |
| 4 | 0x00735dd0 | obj_phys_pos_get_ecx_stack |
| 5 | 0x00735e70 | obj_phys_pos_set_ecx_stack |
| 6 | 0x00705420 | physics_body_ptr_by_index_eax |
| 7 | 0x007f4e00 | lstr_text_id_from_ptr_ecx |
| 8 | 0x007a4b30 | minimap_icon_index_by_name_edi |
| 9 | 0x007d0e60 | pcr_anim_index_by_name_edi |
| 10 | 0x006ccfa0 | cutscene_action_index_by_name_stack |
| 11 | 0x006e9f40 | anim_group_index_by_name_edi |
| 12 | 0x006b2be0 | stats_name_to_id_edi |
| 13 | 0x006a7c90 | mission_kind_index_by_name_edi |
| 14 | 0x006bc860 | unlockable_find_by_name_eax |
| 15 | 0x006bce50 | unlockable_field_b0_by_key_ecx |
| 16 | 0x006bce90 | unlockable_field_b4_by_key_ecx |
| 17 | 0x007ba860 | customization_item_find_by_name_eax |
| 18 | 0x00786fb0 | contact_index_by_name_eax |
| 19 | 0x00788410 | cellphone_contact_find_by_name_eax |
| 20 | 0x007d58c0 | player_preset_find_by_name_ecx |
| 21 | 0x006cefb0 | cs_camera_list_find_by_name_esi |
| 22 | 0x0062cb50 | taxi_rival_score_max_update_edi_esi |
| 23 | 0x006c70d0 | cutscene_start_nav_set_ecx_edx |
| 24 | 0x006ab3f0 | mp3_playlist_state_eaaf84_set_2 |
| 25 | 0x00782e60 | player_saved_weapon_clear_and_flags |
| 26 | 0x007ada20 | food_store_flag_b_set_by_name_edi |
| 27 | 0x007ad970 | food_store_flag_a_get_by_name_edi |
| 28 | 0x007ad9b0 | food_store_flag_b_get_by_name_edi |
