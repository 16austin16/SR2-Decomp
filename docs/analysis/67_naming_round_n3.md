# 67: Naming round n3 (130 names, address range 0x836C90..0xA66740)

Input: `bin/SR2_pc.unpacked.exe`, `docs/functions.csv`, docs 63/64, `doc65/list_n3.txt` (796 unnamed starts of 16-200 bytes, score sorted). Output: `docs/candidates_doc67.csv` (20 `named`, 110 `documented`, every note ends in `(67)`). No other file was touched. Checked by script: every address is a list start, none is in `functions.csv`, no duplicate address, all names unique and new.

## Method
Cards (`batch.py` / a compacted variant) were read top down for the first 140 rows, then the 16-80 byte rows, then the 81-140 byte rows (about 330 cards in all). Evidence used: strings (`"NPCReference"`, `"Navpoint"`, `"mp_game_gsi"`, `"mp_player_info_popup"`, `"PointScale"`/`"MinPerHit"`/`"MaxPerHit"`/`"DestructionReward"`, `"icon_green"`, `"Icon_lg_c"`, the sake URL), named callers (`luafn_*`, `mp_bh_activity_*`, `script_*::vf*`), owned lists and tables, and the handle-table / human / vehicle layouts of docs 57, 60. About 60 percent of the cards were skipped: Lua argument readers with no distinguishing caller, GameSpy / sockets, long multi-purpose functions, and node unlinkers whose list owner was not provable.

## Counts by subsystem
| subsystem | n |
|---|---:|
| script | 30 |
| multiplayer | 24 |
| world | 17 |
| human | 16 |
| net | 15 |
| ai | 9 |
| player | 5 |
| ui | 4 |
| vehicle | 3 |
| streamman, data, weapons | 2 each |
| gamespy | 1 |

## Notable finds
* Script circular-list families (head global, next-pointer offset): `find_first_vf0` finders and `destroy_all` routines now cover 0x2E7DF0C (+0x30), 0x2E896B4 (+0x8C), 0x2F25254 (+0x17C), 0x2F30B5C (+0x120), 0x2F3524C (+0x8C), 0x2E95C64 (+0xD4) and the parking-spot list 0x2C0F894 (+0x78). The destroy pattern is: clear both head words, call `vf1(0)` on each node, tail-jump to a list-specific finalizer (0xA583D0, 0xA5AA90, 0xA62380, 0xA63280, 0xA65270, 0x94A370).
* Script object link / unlink pairs over owner lists at +0x20/+0x24/+0x28 with link words +0x58/+0x5C and +0x64/+0x68 (0xA57D30, 0xA57CD0, 0xA57D90, 0xA57E10); `[obj+0x54]` is reset to the null script id `[0x33D6308]` on unlink.
* Factories: `script_npc_reference_create` (0xA620A0, "NPCReference") and `script_navpoint_reference_create` (0xA5F6F0, "Navpoint") share one shape (name string, callback table, 0xA25610 builder).
* Net deadline records `{+0 time, +4 pending offset}` against the session clock (`[[0x2528C14]+8]`, fallback `[0x212B160]`): set / set-from-offset / reached / remaining (0x87F680, 0x87F6C0, 0x87F760, 0x87F700).
* Chunk objects (`[+0x114]` count, `[+0x118]` rows of 0x1C bytes, row name at +0): lookup by name (0x9F7AF0) and by containing address (0x919F70).
* Human rig action-slot scanners (3 slots at 0x34 stride from `[rig+0xC8]`, bit0 of `[+0x1C]`): ids 0x1B1/0x165, 0x1B2, 0x47/0x13D (0x960930, 0x9609A0, 0x9609E0).
* Net-id word to object map: pointer table 0xF7AAE8 (0x866 entries), record field `[[obj+0x4C] + idx*0x50 + 0xC]` (0x84B670, 0x84F2B0).
* Mover multi-registration deadline `[mover+0x810]` (+100 ms, wrapped time constants 0x6B49D200 / 0x94B62E00).

## Ranked port candidates (small, clear, leaves)
| # | Address | Name |
|---|---|---|
| 1 | 0x009c4ed0 | weapon_fire_all_zero_args_stack |
| 2 | 0x0098e900 | human_handle_is_player_or_follower_ecx |
| 3 | 0x0096f240 | human_rig_field_c_from_table_215fef4_ecx |
| 4 | 0x008ce720 | pc_multi_session_name_ptr_or_null_eax |
| 5 | 0x00a59560 | script_interior_name_handles_release_edi |
| 6 | 0x00960930 | human_rig_has_action_1b1_or_165_eax |
| 7 | 0x009609a0 | human_rig_has_action_1b2_eax |
| 8 | 0x009609e0 | human_rig_has_action_47_or_13d_eax |
| 9 | 0x0087f760 | net_deadline_reached_eax |
| 10 | 0x0087f6c0 | net_deadline_set_from_offset_eax |
| 11 | 0x0087f680 | net_deadline_set_ecx_edx |
| 12 | 0x0087f700 | net_deadline_remaining_edx |
| 13 | 0x008cd1b0 | mp_list_252933c_find_by_id_edx |
| 14 | 0x0088cab0 | mp_list_2136b74_find_by_field4_edx |
| 15 | 0x0084b5e0 | net_list_2a4765c_find_by_id_edx |
| 16 | 0x00a5ae40 | script_list_2e896b4_find_first_vf0_edi_b |
| 17 | 0x00a58680 | script_list_2e7df0c_find_first_vf0_edi_b |
| 18 | 0x00a62760 | script_list_2f25254_find_first_vf0_edi_d |
| 19 | 0x00a655b0 | script_list_2f3524c_find_first_vf0_edi_b |
| 20 | 0x009b37a0 | human_rig_any_track_action_2f9_or_2fa_eax |
| 21 | 0x0096d8b0 | human_rig_any_track_action_flag3_eax |
| 22 | 0x008c9df0 | mp_team_damage_scale_eax |
| 23 | 0x0089baf0 | mp_variant_flag10_count_eax |
| 24 | 0x00922c50 | notoriety_team_row_by_index_ecx_eax |
| 25 | 0x009df280 | player_float_188c_set_ecx_edx_stack |
| 26 | 0x008391f0 | mover_net_deadline_810_set_100ms_ecx |
| 27 | 0x00839230 | mover_net_deadline_810_expired_edx |
| 28 | 0x0096b0e0 | table_215e910_index_by_name_stack |
| 29 | 0x00960e00 | table_dd0c10_name_by_index_eax |
| 30 | 0x00a52e00 | script_vehicle_class_to_lua_type_eax |
