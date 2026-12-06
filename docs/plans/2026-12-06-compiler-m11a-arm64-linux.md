# Gloss compiler M11a: the arm64 backend and the arm64 Linux target - implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking. Ledger: `.superpowers/sdd/2026-12-06-compiler-m11a-arm64-linux/progress.md`.

**Goal:** `gloss build --target arm64-linux` writes a static arm64 Linux executable that behaves exactly as the x86-64 one does on every case; on an arm64 Linux machine `gloss build`, `test` and `trace` use that target by default; `gloss explain --target arm64-linux` lists the arm64 instructions. Every x86-64 executable, listing and golden is unchanged, byte for byte.

**Architecture:**
- **Target choice (D100).** `target::TargetName` names the three targets; `--target NAME` on `build`, `test`, `trace` and `explain` picks one, the default being the host's. `Checked`'s executable and listing methods take the target. `arm64-macos` is refused until M11b.
- **Shared pieces.** `Sym`, the globals' layout and the ELF writer stop belonging to x86-64: `Sym` moves to `target`, `GLOBALS`/`global_size` to `target::layout`, and the ELF writer takes the machine type and the code bytes with their data references already resolved by the backend. x86-64 re-exports what moved, so its code and bytes do not change.
- **arm64 (D101, D102).** `src/target/arm64/`: `inst` (typed instructions and their text, in GNU objdump's preferred spelling), `encode` (32-bit words, labels, branch fixups), `lower` (IR to instructions), `arith` (`arm64.multiply_number`, `arm64.divide_number`, `arm64.remainder_number`), `linux` (the primitives as `svc #0`), `program` (assemble and lay out), `listing` (Explain), `difftest` (whole modules, `irsim` against real runs).
- **Running (D107).** Run suites build each case for every target that has a runner and run it there: x86-64 Linux through `GLOSS_RUNNER` or `orb -m gloss-amd64` as today, arm64 Linux through `GLOSS_RUNNER_ARM64` or `orb -m gloss-arm64` on a Mac, directly on an arm64 Linux host. CI gains an `ubuntu-24.04-arm` job.

**Tech stack:** Rust 2024, `rust-version = "1.87"` (no let chains, no newer std APIs), std only, no crates. Encodings are checked against GNU binutils (`as`, `objdump`) inside the `gloss-arm64` OrbStack machine.

**Spec:** `docs/specs/2026-11-22-compiler-design.md` is binding: D99 to D108 and section 4.15, with §4.6 (the IR machine, stack, memory) and §4.10 (Explain). The language is `spec/v0.md`: §10 (Explain), §11 (commands), §12 (target). Where the design is silent this plan decides, as rulings P1 to P16. The controller may overrule a ruling by writing a ledger entry.

**How to read the tasks.**
- **Binding:** the rulings, exact strings, register and encoding choices, the tests named in each task with their assertions, and the types and signatures in each **Interfaces** block.
- **Guidance:** hook points (`file:line` at `main` 68d27cc9; find the named function when lines drift) and sketches.
- A test may change only if it contradicts the language spec or the design spec. Record each such change in the ledger.

## Global constraints

- [D1] Rust 2024, `rust-version = "1.87"`. [D3] No dependencies. [D4] One crate. `#![deny(unsafe_code)]` stays.
- [D18, D19] Lowering, the IR and the runtime never name a CPU instruction, register or system-call number. The runtime (`src/runtime/`) does not change in M11a.
- [D108] **Nothing old changes.** Every x86-64 executable byte, Explain listing and golden (`tests/**/*.out`, `.err`, `.trace`, `.steps`, `.svg`, `.explain`, `tests/term_*`, `examples/*`) is unchanged at the end of every task. The exceptions are new files and the tests this plan names as changing.
- Problem strings never end with a period. A user-facing message is quoted exactly as in this plan.
- **Resources.** Cargo always runs with `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2`: one cargo at a time; a run moved to the background is waited for before anything else. Nothing runs `rm` in any form. No heredocs or commands that read standard input in scripts. `ls` is aliased, so use `command ls`. Edits use the Edit and Write tools only (no python, sed, `cat >>`, `mv`).
- **Branches and PRs.** Each task's work is made on its own branch, `m11a/tNN-short-name`, cut from the previous task's last branch. A branch has at most 200 changed lines and 10 files; when a task would exceed that, split it into `tNNa`, `tNNb` and so on, and never trim tests. Commits end with the session's attribution lines. The milestone lands as one draft PR of at most 100 commits, rebase-merged.
- **Verify, per task:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --lib`, and the integration targets the task names. The full `cargo test` runs at the end of tasks 10, 12 and 15, then `orb stop`.
- **Reviews (D108).** Tasks 4, 5, 8, 9 and 10 get an Opus first review; the others Sonnet. The final review is Opus.

## Setup (controller, before task 1)

The owner approved D107's arm64 machine with the design. The controller runs, once:
`orb create --arch arm64 alpine gloss-arm64`, then `orb -m gloss-arm64 -u root apk add binutils linux-headers`, then checks `orb -m gloss-arm64 uname -m` prints `aarch64` and `orb -m gloss-arm64 getconf PAGESIZE` (record it in the ledger). Implementers use `orb -m gloss-arm64 as` and `orb -m gloss-arm64 objdump` to check encodings, and `/usr/include/asm-generic/unistd.h` and `/usr/include/asm/*.h` there to check system-call numbers and layouts.

## Plan rulings (binding)

- **P1 Target names (D100).** `pub enum TargetName { X86_64Linux, Arm64Linux, Arm64Macos }` with `parse(&str) -> Option<TargetName>` for `x86-64-linux`, `arm64-linux`, `arm64-macos`; `flag(self) -> &'static str` giving those; `display(self) -> &'static str` giving `x86-64 Linux`, `arm64 Linux`, `arm64 macOS`. `TargetName::host_for(os, arch)`: `("linux","aarch64")` → `Arm64Linux`, everything else → `X86_64Linux` (arm64 macOS joins in M11b).
- **P2 The flag.** `--target NAME` may appear once, anywhere after the file, on `build`, `test`, `trace` and `explain`. Errors, status 3: `unknown target "NAME"; use x86-64-linux, arm64-linux or arm64-macos`; `gloss cannot build for arm64 macOS yet`; a second `--target` or one on another command is a usage error as today. The usage text's options line gains `--target x86-64-linux|arm64-linux (build, test, trace, explain)`.
- **P3 Running a target.** `testrun::host_can_run(os, arch)` becomes `host_runs(os, arch, target) -> bool`: true when `TargetName::host_for(os, arch) == target` and the host is Linux. `gloss test` and `gloss trace` keep their refusals on a host that runs nothing (`gloss test runs tests on Linux only`, `gloss trace runs programs on Linux only`); on a Linux host asked for a target it does not run they refuse with `gloss test runs programs for this machine only (arm64 Linux)` (or `gloss trace ...`, the machine's display name), status 3, before writing anything.
- **P4 Explain's header.** `Explain NAME for DISPLAY` with the target's display name. The names block prints a slot or input as the target writes it: x86-64 `[rbp-8]`, `[rbp+16]`; arm64 `[x29, #-8]`, `[x29, #16]`. `Target` gains `fn place(&self, offset: i64) -> String`.
- **P5 What moves.** `Sym` moves from `target::x86_64::inst` to `target` (`pub enum Sym`), re-exported by `x86_64::inst`. `GLOBALS` and `global_size` move from `x86_64::program` to `target::layout`, re-exported by `x86_64::program` (so `irsim/memory.rs` is untouched). `elf::Image` gains `machine: u16` (`EM_X86_64` 62, `EM_AARCH64` 183) and `align: u64` (x86-64 `0x1000`, arm64 `0x10000`); `elf::code_address() -> u64` gives the address of the first code byte. No x86-64 byte changes: task 2 proves it.
- **P6 Registers (D102).** `a` = `x0`, `b` = `x1`, frame pointer `x29`, link register `x30`, `sp`. Scratch inside one IR instruction: `x9`–`x15`, `x16`, `x17`. `x2`–`x8` are used only to pass system-call arguments and are scratch there. **`x18` is never used** (the platform register on macOS). Every IR instruction keeps `x1` unless it writes `b`.
- **P7 Frames.** `Enter(n)`: `stp x29, x30, [sp, #-16]!`, `mov x29, sp`, `sub sp, sp, #F` where `F` is `8 * (n + 1)` rounded up to 16, then store `x1` in word `n + 1` (`[x29, #-8(n+1)]`) and zero slots `1..=n` (with `xzr`), as x86-64's `enter` does. Slot `k` (1-based) is `[x29, #-8k]`. `Push(r)` is `str r, [sp, #-16]!`, `Pop(r)` is `ldr r, [sp], #16`. Input `k` (1-based, as x86-64's `arg`) is `[x29, #16 + 16 * (params - k)]`, x86-64's `[rbp + 16 + 8 * (params - k)]` with a 16-byte push stride. `Call(f)` is `bl f`; the caller drops its arguments with `add sp, sp, #16 * params`. `Return`: reload `x1` from its word, `mov sp, x29`, `ldp x29, x30, [sp], #16`, `ret`. A displacement or immediate outside an instruction's range goes through `x16` (`mov x16, #imm` then the register form); the lowering never fails for a frame the x86-64 lowering accepts.
- **P8 Constants.** `Const(r, v)` is the shortest of: one `movz`, one `movn`, or `movz` then up to three `movk`, choosing `movn` + `movk`s when that is shorter. Text follows objdump: `mov x0, #0x4d2` for a single `movz`/`movn`, `movk x0, #0x12, lsl #16` for a `movk`.
- **P9 Data addresses.** `AddressOf(r, data)` is `adrp r, SYM` then `add r, r, #:lo12:SYM`, listed as `adrp x0, <text 3>` / `add x0, x0, <text 3>` in the same comment form x86-64 uses for `lea`. The backend resolves them itself after layout (P5's `code_address` and the fixed `RODATA_BASE` and `DATA_BASE`), so `elf::Image.fixups` stays empty for arm64. Branches inside the code (`b`, `bl`, `b.cond`, `cbz`, `cbnz`) are resolved by the encoder.
- **P10 Numbers.** `NumAdd`, `NumSub`: `adds`/`subs` then `b.vs` to the range label. `NumNeg`: `negs` then `b.vs`. `NumMul`, `NumDiv`, `NumRem` call `arm64.multiply_number`, `arm64.divide_number`, `arm64.remainder_number` with `x0`, `x1` in and the result in `x0`, a status in `x9` (0 ok, 1 out of range, 2 divide by zero), as x86-64's helpers return it in `rdx`; the lowering branches on `x9` exactly as x86-64 branches on `rdx`. The helpers keep `x1` and clobber only `x9`–`x17`. `arm64.divide_number` divides the 128-bit scaled magnitude by a 64-bit magnitude by restoring shift-and-subtract, 128 steps, then rounds half away from zero. `IntOp::Div`/`Rem` use `sdiv` and `msub` (divisor > 0, ruling M2-R7). The helper labels start `arm64.` and an IR function may not (as `x86_64.`).
- **P11 Linux primitives.** `svc #0`, number in `x8`, arguments in `x0`–`x5`, result in `x0`, an error is `-4095..=-1`. Numbers (verify each against `asm-generic/unistd.h` in `gloss-arm64` and quote the lines in the report): `read` 63, `write` 64, `close` 57, `fsync` 82, `fstat` 80, `fchmod` 52, `renameat` 38, `openat2` 437, `mmap` 222, `exit_group` 94, `getrlimit` 163, `clone` 220, `wait4` 260, `rt_sigaction` 134. arm64 has no `fork`: `Fork` is `clone(SIGCHLD, 0, 0, 0, 0)`. arm64's `O_DIRECTORY` is `0o40000` and `O_NOFOLLOW` `0o100000` (x86-64: `0o200000`, `0o400000`); `O_PATH`, `O_CLOEXEC`, `O_CREAT`, `O_TRUNC` and `struct open_how` are the same; `struct stat` is 128 bytes with `st_mode` at offset 16. Check each in `asm/fcntl.h`, `asm-generic/fcntl.h` and `asm-generic/stat.h`. `x1` is saved in `x17` around a call that loads it.
- **P12 Entry.** `_start` stores `sp` (at `argc`, as on x86-64) in `EntrySp` with `mov x9, sp` then a store through `adrp`/`add`; the runtime's auxiliary-vector walk is unchanged.
- **P13 ELF.** `EM_AARCH64`, segments aligned to 64 KiB (`p_align` `0x10000`, addresses and offsets congruent modulo it) so the executable loads on 4, 16 and 64 KiB page kernels. The three bases stay `CODE_BASE`, `RODATA_BASE`, `DATA_BASE`.
- **P14 Runners (D107).** `tests/run_support` gains `pub fn runners() -> Vec<(TargetName, Vec<String>)>`: x86-64 Linux as `runner()` today; arm64 Linux from `GLOSS_RUNNER_ARM64` (split on spaces) if set, else `orb -m gloss-arm64` on macOS when `orb list` prints a line starting `gloss-arm64`, else direct on an arm64 Linux host. A target with no runner prints `run tests skipped for arm64 Linux: no runner (set GLOSS_RUNNER_ARM64)` once and is left out. `runner()` keeps its meaning (x86-64). The `orb` output-capture rule applies to both machines.
- **P15 Suites per target.** `tests/run.rs`, `tests/test_cases.rs`, `tests/trace_cases.rs`, `tests/permissions_run.rs`, `tests/executable_runs.rs`, `tests/examples.rs` and the `multi_cases` runs build each case with `--target` for every runner and compare against the same goldens; a failure names the target (`arm64 Linux: case foo: ...`). The difftest runs every module on every runner.
- **P16 Explain goldens.** `tests/explain_cases/` gains `NAME.arm64-linux.explain` for at least three cases (one with a table, one with a test, one multi-call recursion), and a lib test asserts the arm64 listing contains every routine the arm64 executable encodes, as the x86-64 one does (`explain/mod.rs` near line 607).

## Tasks

### Task 1: target names and `--target`

**Files:** Modify `src/target/mod.rs`, `src/cli.rs`, `src/lib.rs`, `src/testrun.rs`, `src/explain/mod.rs`; Test: `src/target/mod.rs` tests, `src/cli.rs` tests, `tests/cli.rs`.

**Interfaces:**
- Produces: `target::TargetName` (P1); `target::for_name(TargetName) -> Result<Box<dyn Target>, String>` (`Arm64Linux` gives `Err("gloss cannot build for arm64 Linux yet")` until task 10; `Arm64Macos` gives `Err("gloss cannot build for arm64 macOS yet")`); `Target::place(&self, offset: i64) -> String` (P4); `Checked::executable_for(TargetName)`, `test_executable_for`, `trace_executable_for`, `explanation_for(name, TargetName)`, with the old methods calling them with `X86_64Linux`; `testrun::host_runs(os, arch, TargetName) -> bool` (P3).

- [ ] **Step 1: failing tests.** In `src/target/mod.rs`: `target_names_parse_and_print` (the three flags round-trip; `"arm64"` and `""` give `None`; the display names), `the_host_target_is_arm64_linux_only_on_arm64_linux` (`host_for("linux","aarch64")`, `("linux","x86_64")`, `("macos","aarch64")`). In `src/cli.rs` tests: `parse_args` accepts `--target arm64-linux` after the file and once only; refuses it on `format`, `flowchart`, `step`. In `tests/cli.rs`: `an_unknown_target_is_refused` (status 3, the P2 message, nothing written), `arm64_macos_is_refused_until_m11b`, `arm64_linux_is_refused_until_its_backend_lands` (the `for_name` message; task 10 rewrites this test), `explain_names_the_target` (`--target x86-64-linux` output equals the default's byte for byte).
- [ ] **Step 2:** run them; quote the red lines.
- [ ] **Step 3:** implement. `explain::listing` takes the header's display name and a `&dyn Fn(i64) -> String` for places instead of writing `rbp` itself; x86-64's `place` gives exactly today's text.
- [ ] **Step 4:** green: `cargo test --lib`, `cargo test --test cli`, `cargo test --test explain_cases` (unchanged goldens).
- [ ] **Step 5:** commit.

**Fail-proof:** a `place` that ignores its target passes the x86-64 goldens; task 13's arm64 golden catches it. A flag accepted twice: the `parse_args` test.

### Task 2: shared `Sym`, layout and ELF machine

**Files:** Create `src/target/layout.rs`; Modify `src/target/mod.rs`, `src/target/x86_64/inst.rs`, `src/target/x86_64/program.rs`, `src/target/elf.rs`, `src/target/elf/tests.rs`.

**Interfaces:** Produces `target::Sym`, `target::layout::{GLOBALS, global_size}`, `elf::Image { machine, align, .. }`, `elf::EM_X86_64`, `elf::EM_AARCH64`, `elf::code_address() -> u64` (P5).

- [ ] **Step 1: failing test** `elf::tests::an_arm64_image_names_its_machine_and_aligns_to_64k`: an `Image` with `machine: EM_AARCH64, align: 0x10000` writes `e_machine` 183 and every `PT_LOAD`'s `p_align` `0x10000` with `p_vaddr % 0x10000 == p_offset % 0x10000`.
- [ ] **Step 2: pin x86-64.** Before moving anything, add `x86_64::tests::fizzbuzz_bytes_are_pinned`: build `examples/fizzbuzz.gloss` and assert its length and a hash computed by a small FNV-1a in the test, both taken from `main` before the change (write them in the test with a comment saying so). It must pass before and after.
- [ ] **Step 3:** move and re-export (P5); `code_address()` is the `CODE_BASE`-relative address the writer gives the first code byte today.
- [ ] **Step 4:** green: `cargo test --lib`, `cargo test --test elf_runs`.
- [ ] **Step 5:** commit.

**Fail-proof:** a move that changes a header byte fails the pinned hash.

### Task 3: arm64 instructions and their text

**Files:** Create `src/target/arm64/mod.rs`, `src/target/arm64/inst.rs`, `src/target/arm64/inst_tests.rs`; Modify `src/target/mod.rs`.

**Interfaces:** Produces `arm64::inst::{R, Cc, A, text(&A) -> String}`. `R` is `X(u8)` for `x0`–`x30` plus `Sp` and `Xzr`; `Cc` the 14 condition codes; `A` covers: `MovZ(R,u16,u8)`, `MovN(R,u16,u8)`, `MovK(R,u16,u8)` (shift in 0,16,32,48), `MovR(R,R)`, `MovSp(R,R)` (to or from `sp`), `AddI`/`SubI`/`AddsI`/`SubsI(R,R,u16)`, `Add`/`Sub`/`Adds`/`Subs(R,R,R)`, `Neg`/`Negs(R,R)`, `And`/`Orr`/`Eor(R,R,R)`, `Mul`/`Smulh`/`Umulh`/`Sdiv`/`Udiv(R,R,R)`, `Msub(R,R,R,R)`, `Lsl`/`Lsr`/`Asr(R,R,u8)`, `Cmp(R,R)`, `CmpI(R,u16)`, `Cset(R,Cc)`, `Ldr`/`Str(R,R,i32)` (unsigned scaled offset or unscaled `ldur`/`stur`, chosen by the encoder), `Ldrb`/`Strb(R,R,i32)`, `StrPre(R,R,i32)`, `LdrPost(R,R,i32)`, `Stp`/`LdpPost` for the frame record, `Adrp(R,Sym)`, `AddLo(R,R,Sym)`, `B(String)`, `Bl(String)`, `Bcc(Cc,String)`, `Cbz`/`Cbnz(R,String)`, `Blr(R)`, `Ret`, `Svc`, `Label(String)`, `Comment(String)`.

- [ ] **Step 1: failing tests:** one `text` assertion per variant, each string as GNU objdump prints that form (`mov x0, #0x4d2`, `ldr x0, [x29, #-8]` printed as objdump prints `ldur`, `stp x29, x30, [sp, #-16]!`, `cset x0, lt`, `cmp x0, x1`, `negs x0, x0`, `b.vs .L3`). Check each spelling by assembling it in `gloss-arm64` and disassembling it; paste the objdump lines into the report.
- [ ] **Step 2–4:** red, implement, green (`cargo test --lib arm64`).
- [ ] **Step 5:** commit.

**Fail-proof:** a spelling not matching objdump fails task 6's cross-check.

### Task 4: the encoder, data processing (Opus review)

**Files:** Create `src/target/arm64/encode.rs`, `src/target/arm64/encode_tests.rs`.

**Interfaces:** Produces `arm64::encode::{encode(&[A]) -> Result<Encoded, String>, Encoded { words: Vec<u32>, labels: HashMap<String, usize>, refs: Vec<DataRef> }, DataRef { at: usize, kind: RefKind, sym: Sym }, RefKind::{Page21, Lo12}}` (`at` is a byte offset). This task encodes every variant except loads, stores, branches, `adrp`/`add lo12` and `svc` (task 5), which return `Err("not yet encoded")`.

- [ ] **Step 1: failing tests:** golden words for every variant in this task, at least two register choices each, including `sp` where the form allows it and `xzr` where it is spelt (`cmp`, `negs`, `mov`). Each golden comes from `orb -m gloss-arm64 as` on the text from task 3; quote the assembler listing in the report.
- [ ] **Step 2–4:** red, implement, green.
- [ ] **Step 5:** commit.

**Fail-proof:** hand-derived bits are checked by the assembler, not by reasoning; a wrong `sf` bit (32-bit form) fails the golden. Out-of-range immediates return `Err`, tested.

### Task 5: the encoder, memory, branches and labels (Opus review)

**Files:** Modify `src/target/arm64/encode.rs`, `src/target/arm64/encode_tests.rs`; Create `src/target/arm64/encode_flow_tests.rs`.

- [ ] **Step 1: failing tests:** golden words for loads and stores (scaled offsets, negative offsets through `ldur`/`stur`, pre and post index), `ldrb`/`strb`, `stp`/`ldp`, `svc #0`, `blr`, `ret`; label resolution for `b`, `bl` (26-bit), `b.cond`, `cbz`, `cbnz` (19-bit) forward and backward; an out-of-range `b.cond` is an `Err` naming the label; a missing label is an `Err`; `adrp`/`add lo12` produce `DataRef`s at the right offsets with placeholder bits zero.
- [ ] **Step 2–4:** red, implement, green.
- [ ] **Step 5:** commit.

**Fail-proof:** offsets counted in bytes instead of words fail the backward-branch golden.

### Task 6: the objdump cross-check

**Files:** Create `tests/objdump_arm64.rs`, `tests/objdump_arm64/sweep.rs`; Modify `tests/run_support/mod.rs` (only if a helper is shared).

- [ ] **Step 1:** mirror `tests/objdump.rs`: opt-in with `GLOSS_OBJDUMP=1`; a sweep of every `A` form with varied registers and immediates is encoded, written as a raw binary, disassembled in `gloss-arm64` with `objdump -D -b binary -m aarch64`, and each line is compared with `text`, byte for byte and operand for operand. Labels are compared as offsets.
- [ ] **Step 2:** run it with `GLOSS_OBJDUMP=1`; it must pass; quote the count of instructions checked. Without the variable it prints `objdump arm64 check skipped: set GLOSS_OBJDUMP=1`.
- [ ] **Step 3:** commit.

**Fail-proof:** the sweep asserts at least one instance of every `A` variant (a `match` with no wildcard so a new variant fails to compile).

### Task 7: lowering IR to arm64

**Files:** Create `src/target/arm64/lower.rs`, `src/target/arm64/lower_tests.rs`.

**Interfaces:** Produces `arm64::lower::lower_function(&Function, &HashMap<String, u32>) -> Result<Vec<A>, String>` (as x86-64's). `NumMul`, `NumDiv`, `NumRem` and `System` call into task 8 and 9 (`arith::call`, `linux::system`), which until then are stubs returning `Err`.

- [ ] **Step 1: failing tests:** for every IR instruction other than those four, the exact instruction text of a small function, following P6 to P9 and P12: `Enter`, `Return`, slot and input addresses (P7's formula for 1, 2 and 3 inputs), a slot beyond `ldur`'s 256-byte reach going through `x16`, `Push`/`Pop`, `Call` with argument drop, `Compare`/`JumpIf`/`SetIf` for every `Cond`, `NumAdd` with its `b.vs`, `StackCheck`, `Line` (emits nothing), `Const` (P8's choice for 0, 1, -1, `0x12340000`, `i64::MIN`, a four-part value).
- [ ] **Step 2–4:** red, implement, green.
- [ ] **Step 5:** commit.

**Fail-proof:** P7's frame size rounding: a test with an odd slot count asserts `sub sp, sp, #F` with `F % 16 == 0`.

### Task 8: number helpers (Opus review)

**Files:** Create `src/target/arm64/arith.rs`, `src/target/arm64/arith_model.rs`, `src/target/arm64/arith_tests.rs`.

**Interfaces:** Produces `arm64::arith::{PREFIX = "arm64.", MULTIPLY, DIVIDE, REMAINDER, ENTRIES, helpers() -> Vec<A>, call(...)}` (P10).

- [ ] **Step 1: the model first.** `arith_model.rs` (test-only) is a Rust function per helper that follows the arm64 code step by step (128-bit magnitude in two `u64`s, the 128-step restoring divide, the rounding, the range checks) and returns `(result, status)`. Test it against `Number::mul_round`, `div_round` and `rem` on the edge set the x86-64 difftest uses (range ends, halves, negatives, zero divisor) and 20 000 values from a fixed-seed generator. Red first (stub), then green.
- [ ] **Step 2:** write `helpers()` instruction by instruction from the model, each block commented with the model line it mirrors. Text tests pin the entry labels and the status convention.
- [ ] **Step 3:** green (`cargo test --lib arm64`); commit. Real runs come in task 11.

**Fail-proof:** a model that matches `Number` but code that diverges from the model is caught by task 11's difftest on real arm64; a rounding bug in both is caught by the model's comparison with `Number`.

### Task 9: Linux primitives (Opus review)

**Files:** Create `src/target/arm64/linux.rs`, `src/target/arm64/linux_tests.rs`.

**Interfaces:** Produces `arm64::linux::{system(Prim, unique: &str, out: &mut Vec<A>), syscall_name(i64) -> Option<&'static str>, EXIT_GROUP, CLONE, SIGCHLD}`.

- [ ] **Step 1:** in `gloss-arm64`, quote from the headers every number and layout in P11 into the report.
- [ ] **Step 2: failing tests:** the instruction text of every `Prim` (every `OpenMode` too): arguments popped in reverse into `x0`–`x5`, `x1` kept in `x17` and restored, the number in `x8`, `svc #0`; `Map` turning an error into 0; `StackSize` giving -1 for `RLIM_INFINITY`; `Mode` reading `st_mode` at 16; `Wait` decoding the status into the IR's form (exit status, `256 + signal`, `-10`); `Fork` as `clone(SIGCHLD, 0, 0, 0, 0)`; `DefaultChildSignal` as x86-64's (`rt_sigaction` with a zeroed 32-byte action, mask size 8).
- [ ] **Step 3–4:** green; commit.

**Fail-proof:** wrong numbers are caught by task 11's difftest (`sys.rs` and `files.rs` modules) on real arm64; the header quotes let the reviewer check without a machine.

### Task 10: program, ELF and the first real run (Opus review)

**Files:** Create `src/target/arm64/program.rs`, `src/target/arm64/tests.rs`; Modify `src/target/mod.rs`, `src/target/arm64/mod.rs`, `tests/cli.rs`.

**Interfaces:** Produces `arm64::program::{assemble(&Module) -> Result<Assembly, String>, executable(&Module) -> Result<Vec<u8>, String>}`; `for_name(Arm64Linux)` gives the target.

- [ ] **Step 1: failing tests:** `assemble` refuses a function named with the `arm64.` prefix; `executable` writes an ELF with `EM_AARCH64`, entry at `_start`, every `DataRef` patched (decode the `adrp`/`add` pair back to an address and assert it equals the symbol's); `tests/cli.rs`: `arm64_linux_builds` replaces the task-1 refusal (an executable is written, its bytes start with the ELF magic and machine 183).
- [ ] **Step 2–3:** implement: lower each function, append the helpers, encode, resolve `DataRef`s from `code_address()`, `RODATA_BASE`, `DATA_BASE` and the globals' layout, call `elf::write`.
- [ ] **Step 4: first real run.** `gloss build --target arm64-linux examples/fizzbuzz.gloss` and run it with `orb -m gloss-arm64`; its output equals `examples/fizzbuzz.out`. Quote it.
- [ ] **Step 5:** full `cargo test`, `orb stop`; commit.

### Task 11: runners and the arm64 difftest

**Files:** Modify `tests/run_support/mod.rs`, `src/target/x86_64/difftest/runner.rs`, `src/target/x86_64/difftest.rs`; Create `src/target/arm64/difftest.rs` (and sub-files mirroring x86-64's, sharing its module-building helpers by moving them to `src/target/difftest_cases.rs` if needed).

- [ ] **Step 1:** P14 in `run_support` and in the difftest runner (which mirrors it). Tests: `runners_lists_arm64_when_its_variable_is_set` (sets `GLOSS_RUNNER_ARM64=true` in a child test process, or tests the pure function that takes the environment and host as arguments).
- [ ] **Step 2:** the arm64 difftest runs every module the x86-64 difftest has (`calls`, `files`, `memory`, `num`, `ops`, `sys`) under `irsim` and on arm64; all agree. Quote the module count.
- [ ] **Step 3:** commit.

**Fail-proof:** a runner list that silently drops arm64 is caught by a test asserting the skip line is printed when no arm64 runner exists, and by the sweep asserting a non-zero arm64 run count when `GLOSS_RUNNER_ARM64` is set.

### Task 12: every run suite on every target

**Files:** Modify `tests/run.rs`, `tests/test_cases.rs`, `tests/trace_cases.rs`, `tests/permissions_run.rs`, `tests/executable_runs.rs`, `tests/examples.rs`, the multi-case runner, and their shared helpers. Split by suite.

- [ ] **Step 1:** each suite loops over `runners()` (P15), building with `--target`. Goldens are shared: an arm64 result must equal the same `.out`, `.err`, `.trace`, `.after/`.
- [ ] **Step 2:** run each suite locally with both machines; every case passes on both. Any difference is a backend bug fixed in the task that owns the code, with a lib test pinning it, and recorded in the ledger.
- [ ] **Step 3:** full `cargo test`, `orb stop`; commit per suite.

**Fail-proof:** each suite asserts its per-target case count is at least its `MIN_CASES` for every runner present.

### Task 13: arm64 Explain

**Files:** Create `src/target/arm64/listing.rs`, `src/target/arm64/listing_tests.rs`, `tests/explain_cases/*.arm64-linux.explain`; Modify `tests/explain_cases.rs`, `src/explain/mod.rs` tests, `src/target/mod.rs`.

- [ ] **Step 1:** the listing mirrors `x86_64::listing`: routines in executable order, labels `.L<n>`, comments at column 36 (slot names, quoted texts, failures, `; write` for a system call via `syscall_name`, `; <text 3>` style for `adrp`/`add`). Feature calls are `bl f_NAME`.
- [ ] **Step 2:** P16's goldens, blessed and then read line by line against the encoded instructions (say what was checked); the completeness test.
- [ ] **Step 3:** commit.

### Task 14: the host default and CI

**Files:** Modify `src/cli.rs`, `src/testrun.rs`, `.github/workflows/ci.yml`, `tests/cli.rs`.

- [ ] **Step 1:** the default target is `host_for(OS, ARCH)` (P1); `gloss test` and `gloss trace` run on an arm64 Linux host (P3). Tests over `host_runs` and the refusals with explicit `os`/`arch` arguments.
- [ ] **Step 2:** `ci.yml` gains a job `test-arm64` on `ubuntu-24.04-arm`, with the same draft skip, `timeout-minutes: 30`, node 22, and `cargo test` only (fmt and clippy stay on the x86-64 job). Header comment: runners are free for this public repository; the job exists so arm64 runs on every ready PR.
- [ ] **Step 3:** commit.

### Task 15: spec, README and guards

**Files:** Modify `spec/v0.md` (§11 options, §12 target table with arm64 Linux, kernel 5.6, §14 decided table row), `README.md` (targets, `--target`, the arm64 machine for Mac users), `tests/spec_examples.rs` (guards for the new messages: P2's three, P3's), `docs/specs/2026-11-22-compiler-design.md` §4.4 (the `gloss-arm64` machine and `GLOSS_RUNNER_ARM64`).

- [ ] **Step 1:** write the changes; every new user-facing message is quoted in the spec and guarded.
- [ ] **Step 2:** full `cargo test`, `orb stop`; commit.

## Self-review

- **Spec coverage:** D99 (tasks 1–15), D100 (1, 14), D101 (3–13), D102 (7, 8), D107 (6, 11, 12, 14), D108 (Global constraints, reviews, task 2's pin). D103–D106 are M11b.
- **Order risks:** tasks 4–9 cannot run real code; task 8's model and tasks 4–6's assembler checks cover them until tasks 10–12 run everything for real.
- **Size:** about 15 tasks, 35 to 50 branches with splits, plus the wave and the final fixes: under 100 commits.
