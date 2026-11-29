# 74: Naming round m6, larger functions at 0xB0xxxx to 0xD9xxxx (104 names)

Input: `bin/SR2_pc.unpacked.exe`, `docs/functions.csv` (15,270 rows), list `list_m6.txt` (584 unnamed starts of 200 to 4,000 bytes, sorted by score), docs 57, 60, 63, 64. Output: `docs/candidates_doc74.csv` (104 rows: 30 `named`, 74 `documented`, every note ends in `(74)`). `functions.csv` and all `.rs` files are untouched.

## 1. Method

Read the evidence cards of every list row (callers, callees, strings, globals with their named users), then the disassembly of the first function of the span for every candidate with a string, a table or a clear callee pattern. Names follow docs 63 / 64 (subsystem prefix, `_eax` / `_ecx_edx` register suffixes). Cards of this range often cover two or three glued functions (the span runs to the next start), so a name always describes the first function and the note says when later ones are visible.

The range is mostly Havok (0xBB..0xD9), CRT / Lua / zlib and vehicle-AI internals whose only evidence is "sole caller is X"; Havok `hk*` internals (about 150 of the 584) and the large vehicle-AI / net packet handlers (0xB3.., 0xB5.., 0xB6.. with no strings) were skipped on purpose. Only 104 names have real evidence.

## 2. Counts by subsystem

| subsystem | n | | subsystem | n |
|---|---:|---|---|---:|
| render | 16 | | input | 4 |
| vint | 13 | | weapons | 4 |
| vehicle | 12 | | util | 3 |
| anim | 10 | | memory | 3 |
| math | 9 | | lua | 3 |
| data | 8 | | ui | 2 |
| file | 4 | | core / net / app | 2 each |
| debug | 4 | | zlib / world / game | 1 each |

## 3. Notable finds

* **Text stream reader** (object at which `[+4]` is the cursor, `[+0x90]` the limit): `text_stream_read_float_esi` (0xBF8E40, 86 callers), `text_stream_read_delimited_ecx` (0xBF9080, 89 callers), `text_stream_read_line_edi`, `text_stream_find_substring_edi`, `text_stream_read_quoted_choice_index_ecx`. Together with `text_stream_skip_space_and_comments_eax` they are the config / audio list parser family; the token expect helper 0xBF8CA0 (101 callers, prints the expected token in quotes) is not in this list but sits next to them.
* **vint loader** now has its XML section parsers named from their element strings: properties / elements / animations (v2), per-resolution overrides, project resolutions / settings / documents, document create from xml and binary, bitmap sheet table and image name parsers.
* **Fonts**: `font_text_size_wide` / `_narrow_eax` (out width, out height, string, max chars, font) and `font_line_height_scaled_ecx` (word [font+0x14] times the scale table at 0x234F238) cover 331 call sites.
* **Mersenne twister**: `rng_mt19937_refill_eax` (0xBDCC70), generator state of 624 words with index at +0x9C0, init seed 5489, twist table 0xEDFFA4.
* **AABB helpers**: `aabb_extend_by_point_ecx_edx` / `_esi`, `aabb_corner_select_esi_ecx_edx` (8-way jump table 0xBF625C).
* **Vehicle**: `vehicle_interactions_debug_draw` (strings "Num interaction instances: %d", "Num remote events: %d", "interacting with door %d") sits under the code labelled `human::activate`; `human_vehicle_interaction_rider_busy_ecx` documents the handle chain human +0x10E0 -> vehicle handle and the rider record state [+8].
* **Quaternions**: 0xC053E0 is matrix to quaternion (130 callers) for the rig and net remote paths; 0xC05AC0 (sin / cos, called from it) is left unnamed.
* **Network**: `net_stream_write_vec3_esi_edi` is the vec3 writer used by every `*_multi_registration::write_state_delta`.
* Console: `console_commands_dump_to_file` writes `console_commands.txt`; `console_char_class_table_init` fills the 0x23423A0 class table.

## 4. Ranked port candidates (small, clear)

| # | Address | Name | Notes |
|---|---|---|---|
| 1 | 0x00C15D60 | font_line_height_scaled_ecx | 108 callers, one table read and _ftol2 |
| 2 | 0x00BF6180 | aabb_corner_select_esi_ecx_edx | 17 callers, 8-way switch of vec3 copies |
| 3 | 0x00BF50A0 | aabb_extend_by_point_ecx_edx | 8 callers, six min / max compares |
| 4 | 0x00BF53F0 | aabb_extend_by_point_ecx_esi | 9 callers, twin of the above with ESI |
| 5 | 0x00BDDCC0 | vec3_normalize_xz_default_x_edi_to_esi | 9 callers |
| 6 | 0x00BDDBA0 | vec3_normalize_default_x_edi_to_esi | 32 callers |
| 7 | 0x00BDE410 | vec3_normalize_xz_in_place_esi | 11 callers |
| 8 | 0x00BFEF40 | net_stream_write_vec3_esi_edi | 36 callers, three float writes |
| 9 | 0x00BF28D0 | util_strncpy_upper_eax | toupper copy, 4 callers |
| 10 | 0x00BE12F0 | console_char_class_table_init | fills a 256-entry table |
| 11 | 0x00BDCC70 | rng_mt19937_refill_eax | standard MT19937 regeneration |
| 12 | 0x00BF8E40 | text_stream_read_float_esi | 86 callers, float parser |
| 13 | 0x00BF8890 | text_stream_read_line_edi | line copy |
| 14 | 0x00BF9080 | text_stream_read_delimited_ecx | delimited copy |
| 15 | 0x00BDD520 | game_time_word_elapsed_ticks | wrapped 16-bit time difference |
| 16 | 0x00B0B370 | human_vehicle_interaction_rider_busy_ecx | pure predicate over handle table |
| 17 | 0x00BDC630 | font_text_size_wide | 140 callers, depends on font_lookup |
| 18 | 0x00BD7730 | font_text_size_narrow_eax | 83 callers |
| 19 | 0x00C14B50 | util_vsnwprintf_narrow_format | widen format then vsnwprintf |
| 20 | 0x00C14930 | input_pad_set_rumble_eax | XInput set state |
| 21 | 0x00B0A960 excluded | vehicle_interactions_debug_draw | debug only, not a port candidate |

(The list has 20 real entries; the 21st row only records an exclusion.)
