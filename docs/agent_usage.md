# Agent usage log

This log records how much each round of agents costs, so we can choose how many agents to run per round.
The plan is **Claude Pro**. Each round records:
- the 5-hour and weekly usage percentages, read just before the agents start and again after they finish;
- each agent's token count, as reported when it finishes;
- what each agent produced.

How to read it:
- **tokens per function** shows how efficient each kind of task is;
- **plan % per agent** sets how many agents fit in one 5-hour window and in one week.

## Rounds

### 2026-11-06 (6 porting + 2 analysis agents, Sonnet)

No plan readings were taken for this round.

| Agent | Tokens | Result | Tokens / function |
|---|---:|---|---:|
| hot57a (8 math leaves) | 240k | 8 ported | 30k |
| hot57b (10 math leaves) | 269k | 10 ported | 27k |
| render3 | 281k | 10 ported | 28k |
| frame3 | 418k | 6 ported | 70k |
| weather2 | 451k | 15 ported | 30k |
| cutscene2 | 369k | 1 ported | 369k |
| doc 59 (analysis) | 516k | port maps, 20 names | - |
| doc 60 (analysis) | 292k | 188 names | 1.6k / name |
| **Total** | **2.84M** | 50 ports, 208 names | |

### 2026-11-23 (12 porting + 1 analysis agents, Sonnet)

No plan readings were taken for this round.

| Agent | Tokens | Result | Tokens / function |
|---|---:|---|---:|
| small_a (class methods A-G) | 264k | 814 ported | 0.3k |
| small_b (class methods H-Q) | 475k | 85 ported (+115 copied-asm stubs, not counted) | 5.6k |
| small_c (class methods R-Z) | 312k | 86 ported | 3.6k |
| small_vint | 178k | 156 ported | 1.1k |
| small_data | 450k | 101 ported | 4.5k |
| small_game | 434k | 83 ported | 5.2k |
| hot60 | 288k | 20 ported | 14k |
| render4 | 338k | 11 ported | 31k |
| frame4 | 361k | 10 ported | 36k |
| tod_lights (hand port) | 327k | 1 ported | 327k |
| cutscene_load (hand ports) | 361k | 2 ported | 180k |
| nav2 | 525k+ | unfinished (shut down) | - |
| doc 61 (analysis) | 264k | 68 names | 3.9k / name |
| **Total** | **~4.6M** | about 1,370 ports | |

The lesson from these two rounds:
- Small-function list agents cost about 1k-6k tokens per function.
- Big hand ports cost 30k-370k tokens per function.
- An agent costs about 180k-525k tokens whatever it is given, so feeding it small functions gives far more ports for the same usage.

### 2026-11-26: shared test tool (judge)

| Time | 5-hour | Weekly (all models) |
|---|---:|---:|
| Before | 9% | 9% |
| After | 16% | 10% |

| Agent | Tokens | Result |
|---|---:|---|
| judge builder | about 274k after resuming, plus an unknown amount before the app restart | crates/sr2-judge built; judged all 3,975 ports |

That is about **7% of the 5-hour window and 1% of the week** for one big agent, including my own
coordination in the same window. So about 10 to 12 agents of this size fit in one 5-hour window,
and the weekly limit allows a few such rounds per week.

### 2026-11-26: judge fix round (9 Sonnet agents)

The user was also using another session in this window, so part of the change comes from that session.

| Time | 5-hour | Weekly (all models) |
|---|---:|---:|
| Before (agents launched) | 20% | 10% |
| After | 77% | 18% |

| Agent | Modules | FAILs given | Tokens | Now PASS |
|---|---|---:|---:|---:|
| fix_leaves_fp | port_leaves_fp | 202 | 280k | 175 PASS, 19 INCONCLUSIVE, 8 FAIL (judge limits) |
| fix_ai | port_ai | 135 | 352k | 68 PASS, 8 INCONCLUSIVE, 1 FAIL (judge); 71 ports replaced by lifted code (pending decision) |
| fix_small1 | small_vint, small_b, small_c | 168 | 365k | small_c 21/21 PASS; small_b 18 PASS; vint 109 INCONCLUSIVE (judge cannot stub vtable calls), 18 judge issues |
| fix_small2 | small_data, small_game | 132 | 449k | 115 PASS, 12 INCONCLUSIVE, 1 FAIL (judge limit) |
| fix_net | net, bindings2 | 100 (+26 exposed) | 558k | net 91 PASS, 15 INCONCLUSIVE, 11 FAIL (judge limits); bindings2 9 FAIL (judge) |
| fix_bindings | bindings3/4/5 | 134 | 320k | partial: 62 pass in a scratch judge with callee overrides, 72 unfixed |
| fix_leaves_nav | leaves, nav | 131 (116 its own) | 435k | 76 PASS, 12 INCONCLUSIVE, 28 FAIL (about 17 judge limits, 6 spline ports unfinished) |
| fix_gameplay | weapons_audio, activities, cutscene*, camanim, humans | ~120 | 478k | partial: weapons 62 PASS, activities2 29 PASS, cutscene 27 PASS; about 60 still FAIL |
| fix_engine | frame2-4, registrars, vint2, big, weather, physics, hot*, render*, shops, effects | ~250 | 371k | partial: about 80 PASS, most of frame3/4, hot57, render2, effects, big, weather still FAIL |

Total: about 3.6M tokens across the 9 agents, plus 15 helper agents the agents started themselves (stopped after about
30 minutes; they are counted in the plan % but not in the token totals). Plan cost: **57% of a 5-hour window and 8%
of the week**, including the user's other session in that window.

Lessons from this round:
- Fix work costs much more than porting. An agent cost about 280k-560k tokens, and the hard modules did not finish.
- Agents must be told not to start sub-agents; the helpers burned about 27% of a 5-hour window in 30 minutes.
- At this cost, about 6 agents fit in one 5-hour window with room to spare, and 9 agents use most of it.

### 2026-11-27: Haiku / Sonnet trial (8 porting agents on matched small-function lists)

The 1,133 small unported functions (16-200 bytes) were dealt round-robin into 8 lists of about 142. Agents h1-h4
run on **Haiku**, s1-s4 on **Sonnet**, with the same brief. The judge (hash 673aa7df...) is the only acceptance
test.

| Time | 5-hour | Weekly (all models) |
|---|---:|---:|
| Before (agents launched) | 10% | 19% |
| After | 25% | 21% |

| Agent | Model | Tokens | Accepted (PASS + INCONCLUSIVE) | Removed for FAIL | Tokens / accepted port |
|---|---|---:|---:|---:|---:|
| h1 | Haiku | 153k | 8 (7 PASS + 1 INC) | 0 | 19k |
| h2 | Haiku | 158k | 9 (9 PASS) | 1 | 17.6k |
| h3 | Haiku | 153k | 7 (4 PASS + 3 INC) | 0 | 22k |
| h4 | Haiku | 212k | 12 (10 PASS + 2 INC) | 1 | 17.7k |
| s1 | Sonnet | 386k | 73 (58 PASS + 15 INC) | 3 (+1 judge crash) | 5.3k |
| s2 | Sonnet | 361k | 34 (27 PASS + 7 INC) | 3 | 10.6k |
| s3 | Sonnet | 149k | 22 (20 PASS + 2 INC) | 0 | 6.8k |
| s4 | Sonnet | 278k | 57 (48 PASS + 9 INC) | 3 | 4.9k |

**Trial result**

| Model | Agents | Tokens | Ports accepted | Removed for FAIL | Tokens / port |
|---|---:|---:|---:|---:|---:|
| Haiku | 4 | 676k | 36 | 2 | 18.8k |
| Sonnet | 4 | 1,174k | 186 | 9 | 6.3k |

The round took 15% of the 5-hour window and 2% of the week. The plan does not report usage by model. If the plan
charges by API price (Haiku tokens cost about 1/20 of Sonnet's), the Haiku agents used under 1% of the window and
the Sonnet agents about 14%. That would make Haiku about 7 times cheaper per accepted port in plan terms, even though
it uses 3 times more tokens per port. This is an estimate, not a measurement.

What the trial showed:
- Quality is the same: every port either model submitted was accepted by the judge.
- Haiku ports a third as much per agent (about 9 each, against about 47 for Sonnet). It stops early, and it avoids
  vtable and x87 functions.
- Sonnet finds more of the judge's weak spots (the indirect-stub pop count, a rustc mask miscompile).

### 2026-11-28: round 9, plan cost measured per model (Haiku alone, then Sonnet alone)

No other Claude sessions were used during each phase. My own coordinating session also counts against the meter,
but it stayed quiet during each phase.

**Haiku phase** (h5-h8, on matched small-function lists):

| | 5-hour | Weekly |
|---|---:|---:|
| Before | 36% | 23% |
| After | 39% | 23% |

| Agent | Tokens | Accepted | Removed |
|---|---:|---:|---:|
| h5 | 189k | 10 (7 PASS + 3 INC) | 0 |
| h6 | 234k | 12 (8 PASS + 4 INC) | 0 (2 dropped: the judge process crashed on them) |
| h7 | 203k | 10 (7 PASS + 3 INC) | 0 (1 dropped: judge crash) |
| h8 | 231k | 13 (8 PASS + 5 INC) | 0 (1 dropped: judge crash) |
| **Total** | **857k** | **45** | 0 |

**Haiku: 3% of the 5-hour window and under 1% of the week for 45 ports, about 15 ports per 1% of the window.**

**Sonnet phase** (s5-s7 on matched small-function lists, s8 on doc 62's hot candidates). Read 7 minutes before
the 5-hour window reset, while s5 was still running:

| | 5-hour | Weekly |
|---|---:|---:|
| Before | 39% | 23% |
| At the reset (s5 still running) | 61% | 26% |

| Agent | Tokens | Accepted | Removed |
|---|---:|---:|---:|
| s6 | 408k | 67 (49 PASS + 18 INC) | 5 (3 judge pop-count, 2 judge crashes) |
| s7 | 374k | 53 (29 PASS + 24 INC) | 4 |
| s8 (hot candidates) | 412k | 23 (16 PASS + 7 INC) | 0 |
| s5 | (stopped at the reset; token count unknown) | 58 (41 PASS + 17 INC, judged by me after the stop) | 0 |

**Sonnet, without s5: 22% of the 5-hour window and 3% of the week for 143 ports, about 6.5 ports per 1% of the
window.** Taking only the small-list agents s6 and s7 (120 ports for about 2/3 of the cost), it is about 8 ports per
1%.

**Comparison (5-hour window):**
- Haiku: about 15 ports per 1%, but only about 11 ports per agent.
- Sonnet: about 6.5-8 ports per 1%, and about 60 ports per agent on small lists.

So on the subscription, **Haiku costs about half as much per port** (not 7 times less, as the API-price estimate
suggested). Sonnet gets about 5 times more done per agent and finds more judge weak spots.

**Round 9 total:** Haiku 45 + Sonnet 201 (s5 58, s6 67, s7 53, s8 23) = **246 ports**, all judge-accepted. s5 was
stopped at the 5-hour reset and its 58 ports were judged afterwards (all PASS or INCONCLUSIVE). Including s5,
Sonnet's ports per 1% of the window come to about 9 (201 ports for at least 22%), so Haiku's cost advantage per port
is somewhere between 1.7 and 2.3 times.

### 2026-11-28: round 10, 8 Sonnet porting agents + 2 Sonnet naming agents

No other sessions were active. Plan: 8 porting agents to land near 75% of the 5-hour window. The user added a
second naming pass during the round.

| | 5-hour | Weekly |
|---|---:|---:|
| Before | 12% | 28% |
| After both naming passes (porting running) | 37% | 31% |
| After the last porting agent | 58% | 34% |

| Agent | Tokens | Accepted | Removed |
|---|---:|---:|---:|
| p1 (script bindings) | 488k | 176 (156 PASS + 20 INC) | 4 |
| p2 (script bindings) | 455k | 123 (94 PASS + 29 INC) | 6 |
| p3 (script bindings) | 331k | 113 (104 PASS + 9 INC) | 0 |
| p4 (activity / objective classes) | 328k | 97 (83 PASS + 14 INC) | 3 (+3 zero-clean dropped) |
| p5 (diversion / complication classes) | 457k | 145 (133 PASS + 12 INC) | 2 |
| p6 (compressors, multi-session) | 469k | 151 (138 PASS + 13 INC) | 5 |
| p7 (mp / mayhem / script objects) | 512k | 159 (129 PASS + 30 INC) | 7 |
| p8 (render, mempools, vint, misc) | 455k | 131 (104 PASS + 27 INC) | 9 |
| **Porting total** | **3.50M** | **1,095** | 36 |
| naming doc 63 | 387k | 301 names | |
| naming doc 64 | 330k | 222 names | |

**Result: 46% of the 5-hour window and 6% of the week for 1,095 ports and 523 names.** Counting the naming
passes at about 10% (from the 12% -> 37% reading, which also had about 15 minutes of porting), the porting cost
about 36%: **about 30 ports per 1% of the window, about 4.5% per porting agent**, three times better than round 9
(about 9 per 1%). The lists were longer (about 180 rows each) and dominated by short script bindings and vtable
methods, so agents spent their context on porting rather than reading. Long lists of very small functions are the cheapest work per port.

For the next round: 8 Sonnet agents on such lists use about 36% of the window, so about 14 would reach 75%.

## Round 11 (2026-11-28): 8 porting agents, Sonnet, on uncommitted round 10

Lists: 1,373 named, unported functions of 16-300 bytes (about 172 per agent), mostly class methods, then net,
render, AI, vehicle, physics and script code. The rows round-10 agents were given and skipped were left out.

| Reading | 5-hour | Weekly |
|---|---:|---:|
| Before | 1% | 36% |
| After the last agent | 49% | 42% |

| Agent | Tokens | Installed by the agent | Removed or held by the agent |
|---|---:|---:|---:|
| q1 (AI orders, lookups, activities, diversions) | 570k | 77 (76 PASS + 1 INC) | 0 |
| q2 (fuzz crimes, diversions, widgets, havok filters) | 512k | 94 (91 PASS + 3 INC) | 7 (indirect pop) |
| q3 (allocator inits, compressors, multi-session) | 497k | 87 (85 PASS + 2 INC) | 7 held (indirect pop) |
| q4 (dtors, allocator inits, vint setters, mempools) | 490k | 87 (77 PASS + 10 INC) | 1 |
| q5 (math, human, effects, missions, data) | 444k | 98 (98 PASS) | 0 (+19 already ported elsewhere) |
| q6 (net handlers, object helpers, physics) | 285k | 53 (53 PASS) | 0 |
| q7 (render tables, unlockables, tod, luafn) | 323k | 38 (38 PASS) | 0 |
| q8 (vehicle/weapon/world, vint, luafn) | 648k | 117 (116 PASS + 1 INC) | 2 |
| **Total** | **3.77M** | **651** | |

**Result: 48% of the 5-hour window and 6% of the week for 651 ports: about 13.5 ports per 1%, about 6% per
agent.** Half the rate of round 10: the lists had larger functions (up to 300 bytes) and fewer one-line
bindings, and agents spent effort on x87 status words, stack cookies and framed thunks. Several agents also lost
time to the shared tree not building while other agents' files were mid-edit; each ended up building from a
scratch copy.

Coordinator follow-up: 9 ports duplicated replacements already in older modules (port_s1/s4/s5/s6) and were
removed; the judge's pop-count guess at indirect calls now skips saved registers that are rewritten before the
call, which turned several held allocator inits into PASS.

### 2026-11-28: naming round, 4 Sonnet naming agents (docs 65-68)

Candidates: 3,183 unnamed functions of 16-200 bytes with a caller score of 1.5 or more, split by address into 4
lists of about 800.

| | 5-hour | Week |
|---|---:|---:|
| Before | 27% | 48% |
| After the last agent | 32% | 49% |

| Agent | Tokens | Names (named / documented) | Tokens per name |
|---|---:|---:|---:|
| n1 doc 65 (0x401230-0x60C6C0) | 263k | 72 (15 / 57) | 3.7k |
| n2 doc 66 (0x60E100-0x835E50) | 234k | 78 (24 / 54) | 3.0k |
| n3 doc 67 (0x836C90-0xA68FD0) | 249k | 130 (20 / 110) | 1.9k |
| n4 doc 68 (0xA693E0-0xDA2B20) | 286k | 123 (48 / 75) | 2.3k |
| **Total** | **1.03M** | **403** | **2.6k** |

**Result: 5% of the 5-hour window and 1% of the week for 403 names: about 80 names per 1%.** Every agent stopped
well short of its list: past the first 300-500 cards the remaining small functions are mostly Havok / CRT / net
packet builders and handle-check fragments with no evidence, so yield fell to about 1 name in 4 cards.

### 2026-11-28: naming round on larger functions, 6 Sonnet naming agents (docs 69-74)

Candidates: 3,509 unnamed functions of 200-4000 bytes with a caller score of 1.5 or more, split by address into 6
lists of about 585. Agents read compact evidence cards (callers, callees, strings, globals with their named users)
and the full disassembly only when needed.

| | 5-hour | Week |
|---|---:|---:|
| Before | 32% | 49% |
| After the last agent | 41% | 50% |

| Agent | Tokens | Names (named / documented) | Tokens per name |
|---|---:|---:|---:|
| m1 doc 69 (0x4012B0-0x55E970) | 252k | 115 (27 / 88) | 2.2k |
| m2 doc 70 (0x55EC40-0x6CE030) | 211k | 223 (61 / 162) | 0.9k |
| m3 doc 71 (0x6CE1F0-0x84F5C0) | 250k | 142 (54 / 88) | 1.8k |
| m4 doc 72 (0x84F6C0-0x9C5A60) | 310k | 195 (108 / 87) | 1.6k |
| m5 doc 73 (0x9C6270-0xB0A670) | 304k | 129 (80 / 49) | 2.4k |
| m6 doc 74 (0xB0A960-0xDA0C50) | 292k | 104 (30 / 74) | 2.8k |
| **Total** | **1.62M** | **908** | **1.8k** |

**Result: 9% of the 5-hour window and 1% of the week for 908 names: about 100 names per 1%,** better than the
small-function round (80 per 1%): larger functions carry strings and named callees. Unnamed leftovers are mostly
Havok / CRT / Lua / zlib, ai_order helpers and string-less vehicle / nav / net bodies.

### 2026-11-28: 6 Sonnet porting agents on the naming docs' ranked candidates + 1 fixer agent

Lists: 248 candidates (port tables of docs 65-74, plus the net pool alloc / free and memb_pkt setter families),
about 42 per agent. The fixer repaired the 12 older ports that failed the tail-call argument check.

| | 5-hour | Week |
|---|---:|---:|
| Before | 41% | 50% |
| After the last agent | 58% | 52% |

| Agent | Tokens | Installed by the agent | Removed or skipped |
|---|---:|---:|---:|
| r1 (finders, cash, density, packet senders) | 397k | 38 (36 PASS + 2 INC) | 4 skipped |
| r2 (name-to-index tables, HUD msg lists) | 264k | 31 (30 PASS + 1 INC) | 11 skipped |
| r3 (net pools, deadlines) | 183k | 42 (42 PASS) | 0 |
| r4 (net pools, mp helpers, gamesave ammo) | 230k | 39 (39 PASS) | 1 skipped |
| r5 (rig getters, script lists, memb_pkt setters) | 356k | 41 (41 PASS) | 1 removed |
| r6 (vehicle helpers, text stream, math) | 298k | 32 (32 PASS) | 6 skipped |
| fixer (12 tail-call FAILs) | 115k | 12 fixed (12 PASS) | 0 |
| **Total** | **1.84M** | **226 new ports (coordinator re-judge: 223 PASS + 3 INC) + 12 fixes** | |

**Result: 17% of the 5-hour window and 2% of the week for 226 ports: about 13 ports per 1%, the same rate as the
last round.** The count was capped by the lists (most agents finished or nearly finished theirs), not speed;
the functions were larger (50-450 bytes), at about 7.6k tokens per port against 5.8k last round.

### 2026-11-29: 13 Sonnet agents: 5 fix judge-FAIL ports, 7 port new functions, 1 fixes the vint wrapper

Started right after a 5-hour reset. Fix lists: the 725 ports excluded for failing the judge, grouped by source file
(141-147 each). New-port lists: all 846 remaining named functions of 16-300 bytes (about 121 each).

| | 5-hour | Week |
|---|---:|---:|
| Before | 0% | 53% |
| After the last agent | 79% | 63% |

| Agent | Tokens | Result (agent's own judge) |
|---|---:|---|
| f1 (port_small_a: allocator overhead / init_default_pool) | 182k | 145 of 145 fixed |
| f2 (port_tables, bindings5/2, p1-p7) | 612k | 127 PASS + 10 INC of 147; wrote an x86-to-Rust lifter for 77 ports |
| f3 (bindings3/4, nav, vint2, s8) | 686k | 61 PASS + 1 INC of 143 |
| f4 (small_game, render, physics, weapons_audio, shops, frame2) | 643k | 59 of 144 |
| f5 (hot57a/b, camanim, render3/4, net, weather2, ...) | 710k | 47 of 141 |
| vint (port_small_vint wrapper) | 131k | root cause found (marker scan); 156 PASS |
| t1 | 418k | 68 new (66 PASS + 2 INC) |
| t2 | 513k | 69 new (67 PASS + 2 INC) |
| t3 | 254k | 70 new |
| t4 | 407k | 89 new |
| t5 | 442k | 60 new |
| t6 | 372k | 50 new |
| t7 | 418k | 87 new |
| **Total** | **5.79M** | **453 fixed + 156 vint back + 493 new** (before the coordinator re-judge) |

**Result: 79% of the 5-hour window and 10% of the week.** Fix agents on big files cost the most (600-700k each)
and fixed 33-100% of their lists: the small allocator family was trivial, while the leftovers are large functions
that need full register-by-register work. New-port agents finished about 60% of their lists each.
