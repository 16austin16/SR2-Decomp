# 69: Naming round m1 (larger functions, range 0x401000-0x55F000; 115 names)

Input: `bin/SR2_pc.unpacked.exe`, `docs/functions.csv` (15,270 rows), docs 63 / 64, agent list `list_m1.txt` (585 unnamed starts of 200-4000 bytes). Output: `docs/candidates_doc69.csv` (27 `named`, 88 `documented`, every note ends in `(69)`). Nothing else was edited.

## Method

1. Read every evidence card of the list (callers, named / hex callees, strings, global co-users), top down in batches of 25-90.
2. Used `fulldis.py` only where a card was not enough (net senders, string owners, jump-table dispatchers).
3. Names follow docs 63 / 64: lower snake_case, subsystem prefix, register arguments as suffix. A function was named only when it had a string, a named single caller with a distinctive callee set, a proven table, or a dispatcher position (jump table of a named function, profiler label order in `render_frame`).
4. Checked by script: every address is in the list, none is in `functions.csv`, no duplicate addresses, all names unique and absent from `functions.csv`.

## Counts by subsystem

| subsystem | n |
|---|---:|
| audio | 28 |
| render | 12 |
| ai | 11 |
| input | 8 |
| net | 7 |
| effects | 6 |
| anim | 5 |
| streamman | 5 |
| world | 4 |
| activity | 4 |
| vehicle | 4 |
| debug, weapons, progression, hud | 3 each |
| camera, crt, ui, player | 2 each |
| missions | 1 |

## Notable finds

* Ambient audio emitter dispatch (`audio_ambient_emitters_update`, 0x477250): the shape test is chosen by bits 12-14 of `[emitter+0x88]` through jump table 0x477600 (kinds 0-4: 0x470520, 0x4707A0, 0x470FB0, 0x471B20, 0x471DA0, which `audio_voices_update`'s neighbour 0x46E4B0 also calls), the condition by bits 15-17 (kinds 0-3, 0x475D60 / 0x475E60 / 0x475F30 / 0x475F70), the sound type by bits 18-20 through table 0x477614 (types 0-5: 0x473330, 0x473930, 0x473EB0, 0x474440, 0x474CC0, 0x475130). Shape kinds are only numbered; the `$Shape` strings of `audio_ambients_load` (Sphere / Cylinder / dimensions / knots) are not yet matched to the numbers.
* `render_frame` stage functions were named from the profiler label order: 0x528820 (render2:b), 0x528A10 (render3), 0x518810 (inside render4b), 0x5293D0 (between render4b and render4d), 0x517D40 (render5, compiles vs_3_0 / ps_3_0), 0x529EB0 (first call, before render1), 0x531840 (after render2:a3).
* Net packet family 0x67 is the HUD packet: `hud_pkt_send_13` (0x4C4550, with local half 0x4C3810 shared with receiver `hud_pkt_sub_13`, 43 callers) and `hud_pkt_send_14` (0x4B1DD0, hood pulsing bit 0x10 of `[hood+0x58]`, hood rows are 0xA8 bytes in table 0x2526C94). 0x66 is the notoriety broadcast, 0x6D the effect start, 0x59 the controller-mode change (state 0xE9D47C / 0xE9D480).
* Control scheme application: 0x500340 / 0x500630 copy 16-byte rows from default tables (0xDD4A58.., 0xDD4BB0..) into the action table 0xF9EA38 for scheme ESI = 0..2.
* Character data loaders: `character_height_design_xtbls_load` (0x4A3E20), `character_xtbl_parse_entry` (0x4A3690, recursive), `character_resource_files_register` (0x4A40F0).
* Not named on purpose: about 60 `ai_order_kXX` helpers (they share one inlined net-sync snippet of `human_owned_locally` + `net_send_packet` + `human_pkt_send_21`, repeated in 0x409B30, 0x40C7A0, 0x4051F0, 0x404A90, 0x408160, 0x42F140, 0x45C500, 0x461BC0, 0x457500, 0x45F9F0), Havok / std::stream / CSpeedWind pieces, shadow-map and camera-mode helpers.

## Port candidates (small, clear, called from Rust or Rust-adjacent; ranked)

1. 0x004b1dd0 `hud_pkt_send_14` (220 B, packet build plus one bit write)
2. 0x004f5210 `input_ctrl_mode_release_net_send` (326 B)
3. 0x004f50e0 `input_ctrl_mode_acquire_net_send` (292 B)
4. 0x004d1400 `screen_fade_out_net_send` (258 B)
5. 0x0050e090 `effect_start_pkt_send_6d` (657 B, packet build only)
6. 0x0055d860 `notoriety_pkt_send_66_broadcast` (269 B)
7. 0x004c4550 `hud_pkt_send_13` (315 B)
8. 0x00443880 `net_send_prop_human_ai_data_cower_flee_disposition` (310 B)
9. 0x004a7a80 `distant_vehicles_spawn_density_by_day_night` (480 B, one callee)
10. 0x004a7c90 `distant_peds_spawn_density_by_day_night` (611 B)
11. 0x00475d60 `audio_ambient_cond_kind0_check_eax` (241 B, table reads only)
12. 0x00475e60 `audio_ambient_cond_kind1_check_esi` (203 B)
13. 0x00470520 `audio_zone_shape_kind0_test` (633 B, pure math)
14. 0x00471b20 `audio_zone_shape_kind3_test` (627 B, pure math)
15. 0x004f7bc0 `player_vehicle_hydraulics_input_update` (283 B)
16. 0x005008d0 `input_direction_history_stick_sample` (538 B)
17. 0x0055c270 `player_interact_set_forced_target_net` (255 B)
18. 0x0055c370 `player_interact_ai_order_k05_start_net` (207 B)
19. 0x00409440 `ai_order_k04_choose_and_equip_weapon` (243 B)
20. 0x00542e20 `chunk_swap_sequence_restore_saved_apply` (238 B)
21. 0x005427a0 `chunk_swap_sequence_make_permanent_apply` (222 B)
22. 0x004bdfc0 `brass_impact_sound_play` (547 B)
23. 0x00486c60 `vehicle_nitro_start_sound_play` (267 B)
24. 0x00489190 `vehicle_siren_voice_play` (329 B)
25. 0x00543b10 `hud_document_close_release_unlink` (350 B)
