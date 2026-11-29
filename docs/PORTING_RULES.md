# Porting rules (read fully before starting)

These are the rules every porting agent follows. This file is the master copy; keep it up to date when a round teaches something new.

Project: Saints Row 2 PC (x86, MSVC 2005 LTCG) rewritten in Rust, one function at a time, inside a hook DLL.

Where things are:
- Repo: F:\Saints Row 2 Decomp (Windows; Bash or PowerShell).
- Run python WITHOUT -I, because the tools need capstone.
- Exe bytes: bin/SR2_pc.unpacked.exe (image base 0x400000).
- Named functions: docs/functions.csv.
- Docs: docs/analysis/.
- Skipped or pending functions: docs/skipped_ports.md.

## Exactness
- Callees stay original. Call them BY ADDRESS through call_regs (crates/sr2-hook/src/portlib.rs), with exactly
  the registers and stack arguments the original sets up. That includes registers that pass through unchanged to
  a callee, so check what each callee reads on entry.
- Pop callees that return on ST0 (see call_regs_st0 in port_humans2.rs; copy helpers into your own file).
- Confirm EVERY comparison's polarity at the disassembly. That covers setcc / sbb / and masks, jae versus jge,
  and x87 `fnstsw; test ah, 5 / 0x41 / 0x44`:
  - 5 then jp: taken when ST0 >= operand, or NaN.
  - 0x41 then jne: taken when ST0 <= operand, or NaN.
  - 0x44 then jnp: taken on exact equality.
  comiss / ucomiss: an unordered result sets ZF, PF and CF. A port once inverted a mask and crashed the game.
- x87 runs at 53-bit precision. Use f64 arithmetic with `as f32` at every `fstp dword`, and read constants
  from the exe with their exact bits (doubles stay doubles). SSE scalar ops are f32 ops. `fld dword` quiets a
  signalling NaN.
- Reproduce exact outputs (full EAX vs AX vs AL, ST0, XMM0) and the registers the original preserves. LTCG
  callers may keep values in ECX / EDX / XMM registers across a call to a function that preserves them.
- Scratch registers are outputs too: when the original leaves a value in ECX or EDX (a `sete cl`, a
  loaded pointer, a zeroed counter), the port must leave the same value. Do NOT "safely" restore the
  caller's ECX / EDX instead. LTCG callers can read them: vehicle_is_helicopter's port restored ECX
  and police helicopters stopped tracking the player (2026-11-26).
- No inline / naked asm that copies the original body. A port must be Rust; asm is only for thunks.
- Decode jump tables from their bytes.
- (Round 10) Functions that keep locals at `sub esp, N` and leave a pointer to one in ECX / EDX / ESI: use a
  framed thunk (`sub esp, FRAME` before pushad, port_p6.rs `thunk_f!`) so the locals sit at the original's
  addresses. Without it such ports FAIL on registers.
- (Round 11) A load the original makes but does not use on some path still faults: use `read_volatile`, or
  the compiler drops it and the port runs on where the original crashed.
- (Round 11) A cdecl callee without `ret N` / `add esp` sees the stack words above its arguments too (the
  original's saved registers and leftover pushes); pass the same words.
- (Round 11) The shared tree may not build while other agents are mid-edit: build from a scratch copy with
  your file copied in.
- (Round 10) After a callee, use the registers the callee left (the judge's stubs clobber them), not saved copies.
- (Round 10) Indirect callees see the original's stack words above their arguments (saved registers, return
  address, caller args), and the judge compares several of them: rebuild them (port_p5.rs `frame()`, port_p7.rs
  `tail8`).
- (Round 10) rustc dropped the upper bytes in `(eax & 0xFFFF_FF00) | b` written to a saved register once
  (port_p5.rs trip_complication::vf15); a byte store through a pointer fixed it. Null-pointer reads can be
  optimised away: use volatile reads where the original's fault matters (port_p1.rs).
- For C++ objects built on the stack, reserve a buffer of the same size and alignment, and call the
  constructor / destructor by address on every path the original does.
- Size every stack buffer exactly as the original does, and bound every count.
- Keep the original's quirks, except on paths where the original corrupts memory or crashes; note any such
  deviation in the report.
- Never replace an address whose docs/functions.csv status is `rust`, or that appears in any other
  crates/sr2-hook/src/*.rs file (unless your task says so explicitly). Check both forms: 0x00XX_XXXX and plain hex.
- Pin each port to its whole original body with replace_pinned and `python tools/body_bytes.py NAME 0xADDR 0xEND`.
  Pass the end explicitly whenever the default would run past the function.

## The judge (the only test that accepts a port)
- `crates/sr2-judge` is the one shared, strict judge. A port is accepted ONLY when `sr2-judge <address or name>` prints
  PASS. Your own offline differential tests help you debug but never accept a port.
- NEVER edit `crates/sr2-judge` (its sources, `build.rs`, `callees.toml`) or `crates/sr2-hook/src/registry.rs`, and never
  change how `portlib::replace_pinned` behaves in registry mode. Do not work around the judge: no code that
  detects it, no `cfg` switches for it, no thunks that behave differently under it.
- Inline asm may only be used for thunks (entering your Rust from the game's register / stack convention). The port body
  itself is Rust. Copying the original's bytes into asm, or running the original, is not a port.
- Build and run (each run prints the judge's source hash on its first line; it must equal the hash below):
  `cargo build --release -p sr2-judge --target i686-pc-windows-msvc`
  `target/i686-pc-windows-msvc/release/sr2-judge.exe 0xADDR --cases 500` (or a port name; `--verbose` prints every case;
  `--list` lists the registered ports; `--all [--cases N]` judges every port except portlib's EXCLUDED ones).
- Verdicts: PASS (every non-faulting case matched, at least 20 cases ran without faulting, and the clean cases reached
  at least half of the function's blocks), FAIL (first differences are printed), INCONCLUSIVE (fewer than 20 clean
  cases even after the extension below, or "low coverage": a function of 4+ blocks whose clean cases reached under
  half of them; say so in the report, do not call it passed), ERROR (the pinned body does not match the exe).
- Every result notes "covered X of Y blocks in clean cases"; `--verbose` lists the blocks never reached.
- Since 2026-11-28 (judge v2):
  - Half of the worlds are pointer-rich (most values are valid arena pointers, callees mostly return objects); the
    other half keep the plain mix with nulls and unmapped values.
  - When fewer than 40 of the requested cases ran clean, the judge keeps going (up to 10x the cases or 30 s).
  - Pop counts it can only guess (indirect call sites, `jmp [IAT]` import thunks) are calibrated on the original
    first: the value with which the original returns with a balanced stack wins; the note says what changed. Ports no
    longer need to work around "the original faulted but the port ran" caused by a wrong guess.
  - Each indirect call compares only the stack dwords its own call site pops.
  - The whole game image is non-executable while judging, except the function and the stubbed callee entries.
  - Coverage: for matching cases a third, traced run of the original (trap flag) records which basic blocks ran.
  - Script bindings (`luafn_*`) get a well-formed Lua 5.1 `lua_State` as argument 0 (top at +8, base at +0xC,
    0-5 typed arguments, a CallInfo); its memory is compared like the arena.
  - The arena is filled lazily per page from (seed, page), about 25x faster; `--all --jobs 8` judges every port
    in parallel (about 20 minutes for all of them at 200 cases).
- Since 2026-11-28 (judge v3, towards zero INCONCLUSIVE):
  - The pinned body must hold the whole function: if an instruction reachable from the entry runs on past the end
    of the body (a body cut short), the verdict is ERROR with the address. Pin the full function, up to its last
    `ret` / `jmp`.
  - Tail jumps (`jmp reg` / `jmp [mem]` out of the function) go to the indirect stub and count as exits.
  - Repair: when both sides crash, the judge traces the original, finds where the bad pointer came from (an input
    register, a stack argument, a callee result, a global or an arena word) and puts a valid pointer there (or
    the indirect stub, for a call through garbage), then runs the case again. Up to 64 repairs per case.
  - Rescue: a world that still crashes on both sides is searched (flipping the comparisons the original made on it,
    then repairing) until one gets through.
  - Steering: clean worlds are mutated one read location at a time (half the tries set one side of a `cmp` / `test`
    the original ran to the other side's value, or the constant +- 1) towards blocks no clean case reached; a
    steered world that crashes is repaired and compared again. Steered worlds that run clean are full comparisons:
    a difference on one is a FAIL ("a steered world of seed ..."), and they count towards the 20 clean cases.
  - Thread-local storage: during a run `fs:[0x2C]` points at a fake TLS array whose slots lead to an arena page, so
    the render functions that read `*(fs:[0x2C])[0]` get a world like any other memory.
  - `_chkstk` 0xCA0820 (big stack frames) runs for real instead of being stubbed.
  - A call the port makes through a function pointer or vtable pops what the original's call at the same position
    popped (a helper that leaves the cleanup to the callee works as in the game).
  - Up to 4096 callee calls per run.
  - Tail jumps: the callee of a `jmp reg` / `jmp [mem]` gets the caller's own arguments, so the judge compares
    the words it sees above its return address (the function's own argument words, at least 4). A port must
    hand the caller's arguments on unchanged, as the original does.
  - Steering keeps clean worlds that took different paths, flips two comparisons at once in a quarter of the
    tries, tries values either side of every compared value, can have a callee write memory before it returns
    (a count a function resets and a callee fills), and runs a short rescue search from tries that crash.
  - Repair also fills a callee's out-parameter through the pointer the caller passed, and makes a callee
    whose result it repaired return valid pointers on every later call.
  - Random pointers leave the last 512 KB of the arena free, and the address space around the world regions
    is reserved, so an overrun faults instead of writing into the judge.
  - The pop count of an indirect call no longer counts a saved EBX / ESI / EDI / EBP (pushed, then rewritten
    before the call) as an argument.
  - A difference on a world where the original read or wrote memory outside the world (a computed address that
    lands in the judge's own heap) is not counted: the judge's memory changes between the two runs.
- What it compares on every case: all general registers (ECX / EDX too), ESP, x87 depth and ST0, XMM0-7, the stack
  arguments, every byte of the arena and every page of the exe image that was written, and the ordered list of calls
  to functions outside the body (target, the registers the callee reads, its stack arguments, x87 depth). A fault on
  one side only is a FAIL. Calls through a function pointer or a vtable go to the indirect stub (random objects
  carry vtable pointers into the judge's vtable page) and are compared like direct calls.
- To override a wrongly detected callee (stack size, float result, which registers it keeps), ask the coordinator; do not
  edit `callees.toml` yourself.
- Judge changes of 2026-11-29: the test stack below the arguments is filled with stale words (marker constants,
  0xCDCDCDCD / 0xCCCCCCCC, return addresses, stack and arena pointers), and some stack argument words get them too.
  A port must not read uninitialised stack (an original that copies uninitialised locals into memory needs a framed
  thunk that reads the same slots), and a wrapper must call through the caller's real stack, never copy it and
  search it for a marker (the port_small_vint crash). An indirect call whose arguments the caller cleans up with a
  later, merged `add esp` counts as cdecl. A case where only one side hits the time limit is not counted.
- Judge source hash (SHA-256 of `crates/sr2-judge/src/*.rs`, `build.rs`, `callees.toml` and `crates/sr2-hook/src/registry.rs`):
  `f3813f0ed811ac29d15339db08c52d5d30d48c2bba034621e050d2c576b22fb3`. If a run prints a different hash, stop and tell the coordinator.

## Checks
- Pure functions: a relocated-original shadow (detour::relocate) for the first 3000 calls, keeping the
  original's result on a mismatch.
- Writers with small, known writes: a snapshot shadow (run original, save, restore, run Rust, compare,
  keep the original's writes on a mismatch).
- Functions that write too much, or whose callees have side effects: per-branch call counters only.
  Say which you used for each.
- Patterns to copy: port_shops.rs, port_frame3.rs, port_hot57b.rs, port_render3.rs, port_cutscene2.rs.
- Offline native differential testing against the original bytes is required for every port. Use ignored
  #[cfg(test)] tests, linked at a fixed base, as in those files:
  RUSTFLAGS="-C target-feature=+crt-static -C link-arg=/DYNAMICBASE:NO -C link-arg=/BASE:0x10000000"
  cargo test --release -p sr2-hook --target i686-pc-windows-msvc <name> -- --ignored --test-threads=1
  Run each test in its own process. If another agent's file breaks `cargo test`, test from a scratch copy of
  the repo with that file stubbed.

## Performance (a port once dropped the game to 5 fps)
- After the shadow window, a port must cost about what the original does: no per-call allocation, no
  logging, no write recording, no big copies.
- If a shadow's writes can exceed 64 KB, shadow only the first 16 calls.
- Mechanically translated loops can be ~100x slower than the original; hand-write any loop that runs over
  big tables or many elements.
- State on the render thread must be atomics.

## Rules
- NEVER launch sub-agents (no Agent tool, no forks). Do all the work yourself. Helper agents
  multiply plan usage: on 2026-11-26, 9 agents started 15 helpers and used 27% of a 5-hour window in 30 minutes.
- Edit ONLY your own file(s), named in your task. Do not commit, do not run the game, and do not touch docs
  or functions.csv.
- install() logs "<module>: replaced N/M with Rust".
- summary() returns "<module>: name calls (mismatches), ...", or an empty string if nothing ran.
- Build with ZERO warnings from your file: `cargo build --release -p sr2-hook --target i686-pc-windows-msvc`.
  - About 7 agents edit other files at the same time. If the build fails in someone else's file, wait a minute
    and retry; never edit it. If it stays broken, build from a scratch copy of the repo.
  - No cargo fmt.
- The recursive register checker can use many GB of memory. Use depth 2, ALWAYS run it under `timeout 120`,
  and never leave it running. Kill your own background jobs before you finish.
- Put your scripts in your own scratchpad subfolder (the coordinator names it in your task), not in the repo.
- FINAL REPORT (under 40 lines, no code):
  - per function: address, true size, check type, difftest case count;
  - discrepancies with the docs;
  - skips with reasons;
  - total bytes;
  - build result.
