# 70: Naming round m2 (larger functions, 0x0054xxxx to 0x006cxxxx, 223 names)

Input: `bin/SR2_pc.unpacked.exe`, `docs/functions.csv`, docs 57, 60, 63, 64, scratch list `doc69/list_m2.txt` (585 unnamed starts of 200 to 4000 bytes). Output: `docs/candidates_doc70.csv` (61 `named`, 162 `documented`; every note ends in `(70)`). `functions.csv` and all `.rs` files untouched. Analysis only.

## 1. Method

Read the evidence cards (`summary.py`) of list rows 1 to 586 top down; `fulldis.py` for two functions (0x69e1c0, 0x6a6e50). Evidence used, in order of trust: strings (xtbl element names, `ACT_*` / `DIVERSION_*` text ids, sound and effect names), the named caller (`*_instance::update`, `luafn_*`, `act_packet_sub_*`), named callees. Functions whose only evidence was an anonymous caller family were skipped. Names of the "update body" kind (a big function called from exactly one named `::update`) are `documented`, because only the owner is proven, not the inner role. Checked by script: all addresses are in the list, none in functions.csv, no duplicates, names unique and absent from functions.csv.

## 2. Counts by subsystem

| subsystem | n |
|---|---:|
| activity | 76 |
| diversion | 69 |
| ai | 17 |
| ui | 12 |
| audio | 11 |
| missions | 11 |
| world | 6 |
| debug | 5 |
| effects | 5 |
| cutscene | 5 |
| vehicle | 2 |
| multiplayer | 2 |
| data | 1 |
| streamman | 1 |

## 3. Notable finds

* Mission table: 0x69e1c0 `mission_record_find_by_name_hash_ecx` searches rows of 0xE8 bytes at 0x27AC860, count at [0x1450384], key = first dword (string hash). 54 callers; 0x6a6e50 reads bit1 of byte [row+8] from a stack name. Many other unnamed mission functions (0x69e3e0, 0x6a71f0, 0x6a2680) hang off this table.
* About 25 xtbl parsers named from element-name strings: `fraud_globals_xtbl_parse` (+ `fraud_multiplier_xtbl_parse`), `pimping_xtbl_parse_level_params`, `trafficking_xtbl_parse_*`, `sewage_xtbl_parse_*` (4), `human_torch_xtbl_parse_*` (4), `zombie_xtbl_parse_level`, `fuzz_xtbl_parse_crimes` / `_crime_levels`, `escort_xtbl_parse_passenger`, `demo_derby_globals_xtbl_parse`, `demo_derby_special_xtbl_parse` (demoderby_sp.xtbl), `racing_race_types_xtbl_parse`, `crowd_common_xtbl_parse`, `preload_tbl_parse`.
* Diversion award helpers share one shape (`human_callback_thread_begin`, `script_object_name`, `lua_pushstring`, `diversion_award_cash_and_respect`, `stat_award_check`): low flying, near miss, oncoming traffic, peel out, drifting, hydraulics, stunt jumping.
* Persona override net senders: `persona_override_character_start/stop_impl`, `persona_override_persona_start/stop_impl` (all call `net_send_packet_to_remotes`, called from `luafn_persona_override_*` and `misc_packet_sub_0e`).
* 0x6ae180, 0x6ae420, 0x6ae560 (238, 46, 31 callers) belong to the persona / voice family (calls `audio_voice_*`, `net_send_persona`) but I could not prove their role; left unnamed.
* Twin pairs with identical shape: `fuzz_crime_environmentalist_state3_body` / `fuzz_crime_ecoterrorist_state3_body` (1791 B each), `trafficking_xtbl_parse_weapon` / `vandalism_xtbl_parse_weapon`.

## 4. Port candidates

Few small leaves in this range; the named ones are mostly large update bodies. The least risky:

| # | Address | Name | Notes |
|---|---|---|---|
| 1 | 0x0069e1c0 | mission_record_find_by_name_hash_ecx | 21 lines of asm, pure table search, 54 callers |
| 2 | 0x006a6e50 | mission_record_flag8_bit1_by_name_stack | wraps #1 |
| 3 | 0x0056dd00 | guardian_angel_add_members | small loop |
| 4 | 0x005e3f50 | level_neighborhood_find_by_name_wrapper | single callee |
| 5 | 0x0062ea20 | tow_truck_diversion_audio_play | audio calls only |
| 6 | 0x00561880 | combo_elements_xtbl_parse | xtbl walk, two callers |
| 7 | 0x0064be70 | fraud_multiplier_xtbl_parse | xtbl floats |
| 8 | 0x0065ef70 | trafficking_xtbl_parse_weapon | xtbl + weapon lookup |
| 9 | 0x0066ac00 | vandalism_xtbl_parse_weapon | twin of #8 |
| 10 | 0x006785d0 | escort_xtbl_parse_passenger | xtbl walk |
