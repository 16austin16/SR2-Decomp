# 71: Naming round m3 (larger functions, range 0x6C.. to 0x85.. : HUD, UI, customisation, net pools; 142 names)

Input: `bin/SR2_pc.unpacked.exe`, `docs/functions.csv`, list `list_m3.txt` (585 unnamed starts of 200 to 4000 bytes). Output: `docs/candidates_doc71.csv` (54 `named`, 88 `documented`; every note ends in `(71)`). `functions.csv` and all `.rs` files are untouched.

## 1. Method

Read the evidence cards of the whole list (callers, callees, strings, global owners), then `fulldis.py` for the ambiguous ones. Names follow docs 63 / 64 (subsystem prefix, `_eax` / `_esi` register suffix, role only when proven). Checked by script: every address is a start in the list, none is in `functions.csv`, no duplicate address or name.

## 2. Counts by subsystem

| subsystem | n |
|---|---:|
| ui | 64 |
| net | 37 |
| progression | 12 |
| cutscene | 5 |
| human | 4 |
| physics | 4 |
| multiplayer | 4 |
| streamman | 3 |
| data | 2 |
| render | 2 |
| app | 2 |
| ai | 2 |
| activity | 1 |

## 3. Notable finds

* Net object pools (26 names). Every `allocator_init_<x>` constructor is followed by the pool's functions of 209 to 253 bytes: `pool_<x>_alloc` (pops the head of the free list, links it into the used list under the critical section at pool+0x24, returns the node or 0), `pool_<x>_free_esi` (node in ESI), `pool_<x>_free_all` (moves every used node back). Pools covered: object_create / destroy / new_owner / delayed_give data, item_state_data (three variants: base, deltacomp_gb, coop_mp), item_sim_state, mover_state_data, variant_update_data, explosion_event_data, player_respawn_data, multi_game_sim_event, objective_icon_hookups. Elements carry their list links at +0x208 / +0x234 (the pool struct is 0x2A46F34-style: used head, free head, count, enabled byte, critical section).
* HUD packet 0x67 senders: `hud_msg_create_send_pkt_sub_0d`, `..._sub_0e/_0f/_10/_11`, each builds the packet with `net_send_packet_to_list_or_remotes` and has a local half (`hud_slot_set_state_eax`, message lists). Hud message node lists: active `0x1F91030[8]`, free `0x1F91010[8]`, node fields +8 id, +0x1C priority, +0x20 key (`hud_msg_list_1f91030_release_by_id_edi`, `..._by_field_20_esi`, `hud_msg_node_alloc_to_active_edx`).
* `net_recv_memb_pkt` is a dispatcher over six apply functions keyed by `string_crc32("<group><flag>")`: human_force_flags, npc_force_flags, player sync_flags, vehicle m_force_flags, human ai_force_flags, vehicle vai_force_flags (0x847D00, 0x848A90, 0x848FE0, 0x8492F0, 0x849A10, 0x84A750; 11,000 bytes of setter calls). Handy list of every force flag name.
* Inventory weapon enable/disable net wrappers (0x796140, 0x796240, 0x796330) sit under `luafn_inv_weapon_*`; packet 0x67 sub 0x17.
* Overlay enter / exit pair: `ovl_menu_enter_suspend_player` (0x7400A0, called from every overlay `::show`) and `ovl_menu_exit_restore_player` (0x740730, from every `::hide`).
* Cutscene camera-list xtbl parsers (0x6CF2F0 navpoints, 0x6D03C0 vehicles, 0x6D1F10 shots, 0x6D65F0 tod lights, 0x6D8340 shot options) and game_init_systems table initialisers (`character_table_xtbl_load`, `customization_tables_init`, `player_creation_tables_init`, `ui_ornate_menu_bitmaps_init`, `hud_bitmap_sheets_init`).
* Customisation (pcu / pcr) glue: `pcr_enter_customisation_scene` (strings tssp01, sr2_mp_custbg, pcr01), `pcr_hair_change_common`, `pcr_body_gender_apply`, `pcu_worn_set_from_mesh_names` (shares the "Could not find player component information for mesh" message with `pcu_worn_item_apply_checked` and `pcu_worn_add_item_apply_slots`).

## 4. What did not work

* The very high caller counts (0x79CD40 hud slot find, 0x6EF010, 0x78D440 `_sprintf` text helper, 0x73F730 audio click, 0x747930 / 0x747680 overlay layout helpers) have no string or table evidence and stayed unnamed.
* About 40 percent of the list is Havok / physics solver internals, net session code (0x80xxxx) and cell_spawn_group::update steps; the latter got one `documented` name (`_part_785e20`), the rest need the cell-phone call state struct (0x29DC1D0..) first.
* `0x7A2370`, `0x7B0B30`, `0x7ED9B0`, `0x7C7E80` names state the role seen in strings but the flow was not traced end to end.

## 5. Port candidates (small, clear)

| # | Address | Name | Notes |
|---|---|---|---|
| 1 | 0x007a1b10 | hud_msg_list_1f91030_release_by_id_edi | 400 B list unlink, no calls |
| 2 | 0x007a1be0 | hud_msg_list_1f91030_release_by_field_20_esi | same shape, no calls |
| 3 | 0x007a0e40 | hud_msg_node_alloc_to_active_edx | list move, no calls |
| 4 | 0x007a4330 | hud_flags_140c8a3_set_from_1f8b0cc | jump table over one global |
| 5 | 0x00845f80 | pool_item_state_data_alloc | pool pattern, one global set |
| 6 | 0x00846080 | pool_item_state_data_free_esi | same |
| 7 | 0x00846180 | pool_item_state_data_free_all | same |
| 8 | 0x00807c40 | pool_object_create_data_alloc | same pattern |
| 9 | 0x00807d40 | pool_object_create_data_free_esi | same pattern |
| 10 | 0x008470f0 | pool_item_sim_state_alloc | same pattern |
| 11 | 0x008471f0 | pool_item_sim_state_free_esi | same pattern |
| 12 | 0x0084f4c0 | pool_mover_state_data_alloc | same pattern |
| 13 | 0x0084f5c0 | pool_mover_state_data_free_esi | same pattern |
| 14 | 0x00796140 | inv_weapon_disable_slot_net | packet 0x67/0x17 + inventory_equip_slot |
| 15 | 0x00796240 | inv_weapon_disable_all_but_slot_net | same |
| 16 | 0x00796330 | inv_weapon_enable_or_disable_all_slots_net | same |
| 17 | 0x006fc610 | human_pkt_send_14_anim_ctrl_field_2c_esi | 98 callers, small |
| 18 | 0x0079ca80 | hud_slot_set_state_and_send_pkt_sub_11 | packet + one call |
| 19 | 0x00798b90 | hud_fake_notoriety_set_send | net send of one value |
