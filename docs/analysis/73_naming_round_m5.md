# 73: Naming round m5, larger functions at 0x9C6270 to 0xB07FE0 (129 names, 80 named, 49 documented)

Input: `bin/SR2_pc.unpacked.exe`, `docs/functions.csv` (15,270 rows), the m5 list of 585 unnamed starts of 200 to 4000 bytes, docs 57, 60, 63, 64.
Output: `docs/candidates_doc73.csv` (address,name,subsystem,status,notes), 129 rows, none in `functions.csv` or in `candidates_doc63..68.csv`, all addresses real starts from the list, names unique. No `.rs` file and no other doc was touched.

## 1. Method

1. Read all 585 evidence cards (callers, callees, strings, global owners). The list is dominated by half-named script / vehicle / human code, so most cards have only one or two weak signals; only about 22% could be named.
2. Strongest evidence, in order: (a) literal strings (xtbl element names, format strings, lstr keys); (b) the byte pair written at the start of a net packet buffer (packet id 0x67 / 0x68 / 0x6A / 0x6B / 0x6D / 0x6E / 0x70 / 0x72 plus sub-command), matched against the receive handlers already in `functions.csv` (`net_recv_hud_pkt`, `net_recv_chunk_swap_packet`, `scrpt_pkt_sub_XX`, ...); (c) luafn callers (a function with a single `luafn_*` caller is that binding's worker); (d) the structure of the code (static pool initialisers, circular list unlink).
3. Conventions follow docs 63 / 64: lower snake_case with subsystem prefix, `_eax` / `_ecx_edx` register suffixes, sibling names taken from existing families (`player_set_sync_flag_*` follows `npc_set_force_flag_*` / `vehicle_set_force_flag_*`; senders follow `scrpt_pkt_send_XX`, `misc_packet_send_XX`, `human_pkt_send_XX`). Where only the mechanics are clear the row is `documented` and the note says exactly what is known.
4. Checked by script: every address is in the list, none in `functions.csv` or earlier candidate files, no duplicate address or name.

## 2. Counts by subsystem

| subsystem | n | what |
|---|---:|---|
| script | 45 | scrpt_pkt senders (sub 0x00..0x2B, the 0x1A mover op family), script object pool inits and free-list releases, mission script loader / parser, name generation |
| vehicle | 29 | 18 vehicle info xtbl section parsers, memb_pkt property setters, repair cost, license plate / hydraulics / tire blown helpers |
| human | 18 | `player_set_sync_flag_*` memb_pkt setters, morph / character texture helpers, grenade helper |
| net | 17 | hud_pkt, misc_packet, human_pkt, veh_pkt, chunk_swap_packet, strm_set_change, vi senders |
| streamman | 6 | chunk extras anim steps, gang tag peg load, component logo steps |
| progression | 3 | shop purchase, style points, music store |
| other | 11 | ui 2, audio 2, world 2, debug, anim, render, file, activity |

## 3. Notable finds

* **memb_pkt (0x6E) property setters.** Every one has the same 313..322 byte body: if the handle is owned locally the value is written into the object, otherwise a packet `0x6E | len | crc("player") | crc(property) | net_id | value` goes to the owner connection. New setters: `player_set_sync_flag_allow_max_followers` (writes bit 0 of `[human+0x18E8]`), `_script_controlled`, `_use_melee_weapons_only`, `_warp_to_shore_disabled`, `_cant_bust_me`, `_ignore_equip_on_grab`, `_cant_enter_exit_vehicles`, `player_set_damage_percent`, `player_set_forced_vehicle_seat`, `player_set_forced_seat_vehicle_handle`, `npc_set_respawn_after_death_override`, `vehicle_set_explosion_multiplier`, `vehicle_set_max_speed_override`. The property string for the sync flags is `sync_flags<name>` (one string, as in `m_force_flags<name>` for vehicles). The class strings live at 0xDDA77C (`player`), 0xE2AADC (`npc`), `vehicle`.
* **script_mover scrpt_pkt 0x6B sub 0x1A family.** One sub-command, many ops. Sender of op 3 / 4 / 8 / 9 / 0xA / 0xD / 0xF are 0xA5B800, 0xA5B970, 0xA5BD40, 0xA5C250 (reset to action end), 0xA5C460 (reset to action start), 0xA5BC10 (adjust hit points / kill), 0xA5C140 (door close); the dispatcher is 0xA5D6D0. The packet buffer layout is `6B | len16 | 1A | mover id (u32 at +0xC) | op | args`.
* **Script object pools.** Each script class has a static pool linked into a circular free list by a pool init (`script_item_pool_init` at 0x2E823A0 with free list [0x2E896B0], npc 0x2EFF590 / [0x2F25250], vehicle 0x2F98458 / [0x2F9B188], group 0x2E7CED4 / [0x2E7DF08], spawn region 0x2F35718 / [0x2F369D0], 0x2F2537C / [0x2F30B58]). The active list is the other global of each pair (`[0x2E896B4]`, `[0x2F25254]`, `[0x2F9B18C]`, ...), nodes use next +0x8C / prev +0x90, and `script_*_release_by_id_edx` moves a node from the active list back to the free list and calls vf1. This resolves what `script_item::vf3` / `script_npc::vf3` / `script_vehicle::vf3` / `script_mover::vf3` / `script_group::vf3` do.
* **Packet ids resolved.** 0x67 = hud_pkt (senders 0xA6B910 sub 6, 0xA6BA90 sub 7, 0xA6B7A0 sub 8), 0x70 = chunk_swap_packet (0xA7C4F0), 0x72 = strm_set_change (0xA78AC0), 0x6A veh_pkt sub 0x13 (0xAAA540), 0x6D misc_packet sub 0x18 (radio, 0xA41880) and sub 0x0C (audio play, 0xA286C0), misc_packet sub 9 with ops 0 / 1 / 2 (0x9F6D40 shop enable, 0x9F68E0, 0x9F43A0).
* **Vehicle info xtbl parsers.** 17 element readers called from `vehicle_info_parse_record` / `vehicle_type_from_name` / `vehicle_info_parse_physics`, each recognisable from its xtbl strings: LODs, engine torque (Min/Opt/Max RPM), axles (Wheel_*), transmission, steering, braking, aerodynamics, Towable_Data, Foley, spin damping, Maximum_Speed, Weapon_Links, bike (Leaning / Wheelie / Drifting), helicopter (Rotor_* / Elevation_*), engine thrust (aircraft), engines list. Together with the existing `vehicle_info_parse_*` rows the whole vehicles.xtbl schema is now mapped.
* **Other string-backed names:** `vehicle_cust_color_pool_load` (vehicle_cust_color_pool.xtbl), `mission_script_text_parse` (#Includes / #Groups / #Navpoints / #Paths sections), `trees_billboard_shaders_init`, `vehicle_license_plate_shader_init` (shader sr2-vanityplate_s), `vehicle_hydraulics_hud_message_update`, `player_cruise_control_hud_draw`, `character_texture_file_name_build` (`%s_%d_%d.%s`), `script_unique_name_generate_ecx_edx` (`%s%s%s_%s%03d`, 50 callers), `file_size_aligned_edi` (24 callers).
* **Tables / fields:** `[human+0x18E8]` bit 0 = allow_max_followers sync flag; `[vehicle+0x8C24]` / `[vehicle+0x8C28]` damage ratio pair and `[class+0x2A0]` repair price used by `vehicle_garage_repair_cost_edi`; free list head [0x223E964] / active head [0x223E95C] of the activity node pool; interior list head [0x2529DEC] (crc at +0xC, next +0x1C).

## 4. What did not work

The large cards without strings or named callees (vehicle_update / vehicle_pre_update helpers 0xAD09E0..0xADE730, nav path helpers 0xA0xxxx / 0xA1xxxx, level_object mover helpers, havok body wrappers, ambulance / taxi / meter maid update pieces, r_tree_inst render pieces) were left alone: their only evidence is a numeric callee mix, which is not enough for a role name. The 0x9C6270 / 0x9C7940 / 0x9D35A0 giants mix several functions and were skipped or only named by their packet header.

## 5. Port candidates (ranked, small, clear, called from Rust)

All are single-purpose and 200 to 450 bytes; the first ones are the memb_pkt setters (identical shape, one template ports all thirteen), then the lookups.

| # | Address | Name | Notes |
|---|---|---|---|
| 1 | 0x009E0350 | player_set_sync_flag_allow_max_followers | 6 Rust callers; template for the other 12 setters; stack args (human, bool) |
| 2 | 0x009E0490 | player_set_sync_flag_script_controlled | 4 Rust callers; same template |
| 3 | 0x009E05D0 | player_set_sync_flag_use_melee_weapons_only | same template |
| 4 | 0x009E0AE0 | player_set_sync_flag_warp_to_shore_disabled | same template |
| 5 | 0x009E0860 | player_set_sync_flag_cant_enter_exit_vehicles | same template |
| 6 | 0x00A590F0 | script_interior_find_by_name_eax | pure list walk over [0x2529DEC] by crc; 2 Rust callers |
| 7 | 0x00AB80E0 | vehicle_garage_repair_cost_edi | x87 arithmetic only; 1 Rust caller, luafn callers |
| 8 | 0x00A93A10 | file_size_aligned_edi | 24 callers, no game state |
| 9 | 0x00A941D0 | node_pool_223e964_release_list_esi | 44 callers, pure list surgery on two globals |
| 10 | 0x00AB6E20 | vehicle_has_occupant_1178_or_player_edx | 34 callers, reads vehicle seat table only |
| 11 | 0x00AA8110 | vehicle_effective_speed_by_class_eax | 16 callers, small jump table |
| 12 | 0x00A5A950 | script_item_release_by_id_edx | list unlink / relink, 1 Rust caller |
| 13 | 0x00A62240 | script_npc_release_by_id_edx | same shape |
| 14 | 0x00A706A0 | script_vehicle_release_by_id_edx | same shape |
| 15 | 0x00A5DE10 | script_mover_release_by_id_edx | same shape |
| 16 | 0x00A58290 | script_group_release_by_id_edx | same shape |
| 17 | 0x00A6B910 | hud_pkt_send_06 | 4 Rust callers; packet builder |
| 18 | 0x00A41880 | misc_packet_send_18_radio | 3 Rust callers; packet builder |
| 19 | 0x00A5BC10 | scrpt_pkt_send_1a_op0d_mover_adjust_hit_points_ecx | 2 Rust callers |
| 20 | 0x00A5C140 | scrpt_pkt_send_1a_op0f_door_close_ecx | 1 Rust caller |
| 21 | 0x00A56E90 | scrpt_pkt_send_1f_audio_voice_stop | 8 callers |
| 22 | 0x00A5E7D0 | scrpt_pkt_send_07 | 14 callers |
| 23 | 0x00A25610 | script_unique_name_generate_ecx_edx | 50 callers, string formatting + callback |
| 24 | 0x009E0710 | player_set_sync_flag_ignore_equip_on_grab | same memb_pkt template |
| 25 | 0x009E0C20 | player_set_damage_percent | same memb_pkt template |
| 26 | 0x00ABB270 | vehicle_set_explosion_multiplier | same template, vehicle class |
| 27 | 0x00ABB3C0 | vehicle_set_max_speed_override | same template |
| 28 | 0x00AE8B70 | vehicle_info_parse_lods | xtbl reader, small, one caller |
| 29 | 0x00AEB4E0 | vehicle_info_parse_maximum_speed | xtbl reader, two floats |
| 30 | 0x00AE9DF0 | vehicle_info_parse_braking | xtbl reader, four floats |
