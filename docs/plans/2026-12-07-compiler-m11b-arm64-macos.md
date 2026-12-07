# Gloss compiler M11b: the arm64 macOS target - implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking. Ledger: `.superpowers/sdd/2026-12-07-compiler-m11b-arm64-macos/progress.md`.

**Goal:** `gloss build --target arm64-macos` writes a signed arm64 Mach-O executable that calls `libSystem` and behaves exactly as the Linux executables do on every case. On an arm64 Mac, `gloss build`, `test` and `trace` use that target by default and run natively. `gloss explain --target arm64-macos` lists the instructions, with the `libSystem` calls named. Every x86-64 and arm64 Linux executable, listing and golden is unchanged, byte for byte.

**Architecture:**
- **One CPU, two operating systems (D101).** The arm64 lowering, encoder, helpers and relaxation from M11a are shared. Only three things differ by operating system: the primitives, the entry code and the file format. `arm64::lower` takes an `Os` (`Linux`, `Macos`), and `Os::Macos` calls `arm64::macos::system` in place of `arm64::linux::system`.
- **macOS primitives (D103, D104).** `src/target/arm64/macos.rs` holds one shim per `Prim`. Each shim calls a `libSystem` function through its `__got` slot (`adrp x16`, `ldr x16`, `blr x16`). A `-1` result becomes `-errno`, with the errno read through `__error()` and converted to Linux's number. `CWD` becomes `AT_FDCWD`. Opens use `O_NOFOLLOW_ANY`.
- **Mach-O and signature (D103, D105).** `src/target/macho.rs` writes the executable. Its read-only data holds absolute addresses, so the chained fixups carry rebases as well as binds. `src/target/sha256.rs` provides SHA-256, and `src/target/sign.rs` builds the ad-hoc signature over the written image.
- **Stack limit (D106).** The macOS entry code builds a Linux-shaped entry block (`argc`, argv, empty envp, empty auxiliary vector), so the runtime's argument code is unchanged. The macOS backend then swaps the runtime's `stack_init` for `stack_init_from_top`. That variant asks the new `Prim::StackTop` (`pthread_get_stackaddr_np(pthread_self())`) for the stack top and applies the same `stack_limit` rule.
- **Running (D107).** On an arm64 Mac, arm64 macOS executables run directly. Every run suite and the difftest gain that target. CI gains a `test-macos` job on `macos-15`, which also runs the `codesign -v` check.

**Tech stack:** Rust 2024 with `rust-version = "1.87"` (no let chains, no newer std APIs). std only, no crates. macOS facts (constants, struct layouts, the shapes of `ld`'s output) are checked on the owner's arm64 Mac against the SDK headers with `clang`, `otool`, `dyld_info` and `codesign`. Those tools are used only to check, never to build.

**Spec:** `docs/specs/2026-11-22-compiler-design.md` is binding: D99 to D108, section 4.15, and the "Milestone 11a" As-built entry. The language is `spec/v0.md`: §11 (commands) and §12 (target). Where the design is silent, this plan decides, as rulings B1 to B20. The controller may overrule a ruling by writing a ledger entry.

**How to read the tasks.**
- **Binding:** the rulings, exact strings, constants (once task 1 has confirmed them), the tests named in each task with their assertions, and the types and signatures in each **Interfaces** block.
- **Guidance:** hook points (`file:line` at `main` 03280b22; find the named function when lines drift) and sketches.
- A test may change only if it contradicts the language spec or the design spec. Record each such change in the ledger.

## Global constraints

- [D1] Rust 2024, `rust-version = "1.87"`. [D3] No dependencies. [D4] One crate. `#![deny(unsafe_code)]` stays.
- [D18, D19] Lowering and the IR never name a CPU instruction, register, system-call number or `libSystem` function. The runtime changes in one place only: B12's `stack_init_from_top`, which only the macOS backend uses.
- [D108] **Nothing old changes.** Every x86-64 and arm64 Linux executable byte, Explain listing and golden (`tests/**/*.out`, `.err`, `.trace`, `.steps`, `.svg`, `.explain`, `.arm64-linux.explain`, `tests/term_*`, `examples/*`) stays unchanged at the end of every task. The exceptions are new files and the tests this plan names as changing. `x86_64::tests::fizzbuzz_bytes_are_pinned` must pass at every commit.
- Problem strings never end with a period. A user-facing message is quoted exactly as in this plan.
- **Resources.**
  - Cargo always runs with `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2`, one cargo at a time. A run moved to the background is waited for before anything else.
  - Nothing runs `rm` in any form.
  - Nothing creates a git worktree or a second checkout.
  - Scripts use no heredocs and no commands that read standard input.
  - `ls` is aliased, so use `command ls`.
  - Edits use only the Edit and Write tools (no python, sed, `cat >>` or `mv`).
  - No git stash.
  - Throwaway files (spike programs, built executables) go in the session scratchpad, never in the repository.
- **Branches and PRs.**
  - Each task's work is made on its own branch, `m11b/tNN-short-name`, cut from the previous task's last branch.
  - A branch has at most 200 changed lines and 10 files. When a task would exceed that, split it into `tNNa`, `tNNb` and so on; never trim tests.
  - Commits end with the session's attribution lines.
  - The milestone lands as one draft PR of at most 100 commits, rebase-merged (B20).
- **Verify, per task:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --lib`, and the integration targets the task names. The full `cargo test` runs at the end of tasks 12, 14 and 17, followed by `orb stop`.
- **Reviews (D108).** Tasks 6, 7, 8, 9, 10, 11 and 12 get an Opus first review: the Mach-O writer, the fixups, the signature, the three shim tasks and the first run. All other reviews use Sonnet, and the final review uses Opus.

## Plan rulings (binding)

- **B1 The spike decides constants (D104).** Task 1 confirms, on the owner's Mac, every constant and layout these rulings name. Where the Mac disagrees with a ruling, the Mac wins: the controller writes a ledger ruling, and every later brief uses the confirmed value.
- **B2 Target choice (D100).** `TargetName::host_for("macos", "aarch64")` returns `Arm64Macos`, but only from task 16 on. Until then it stays `X86_64Linux`, as M11a's R1 did. `testrun::host_runs(os, arch, Arm64Macos)` is true only for `("macos", "aarch64")`.
  - The refusal on a host that runs nothing becomes `gloss test runs tests on Linux or arm64 macOS only` (and `gloss trace runs programs on Linux or arm64 macOS only`).
  - The usage line becomes `--target x86-64-linux|arm64-linux|arm64-macos (build, test, trace, explain)`.
  - `for_name(Arm64Macos)` keeps its refusal until task 12.
- **B3 Explain's header.** The macOS target's `name()` is `arm64 macOS (calls libSystem)`, which gives the header `Explain NAME for arm64 macOS (calls libSystem)`. `TargetName::display` stays `arm64 macOS` for messages. Places are written as on arm64 Linux.
- **B4 New instructions.** `arm64::inst::A` gains:
  - `Sxtw(R, R)`: `sxtw x0, w0`.
  - `LdrW(R, R, i32)`: 32-bit load, zero-extended, printed `ldr w0, [x9, #4]`.
  - `Ldrh(R, R, i32)`: printed `ldrh w0, [x9, #4]`.
  - `StrW(R, R, i32)`: printed `str w0, [sp]`.
  - `LdrGot(R, Sym)`: `ldr x16, [x16, #:lo12:SYM]`, printed `ldr x16, [x16, got_NAME]` in R2's symbolic style, producing a `DataRef` of the new kind `RefKind::Lo12Scaled8` (the low 12 bits divided by 8 go in imm12).

  Each new form gets golden words from `orb -m gloss-arm64 as`, an entry in the objdump sweep, and its text as objdump prints it.
- **B5 Imports.** `Sym` gains `Import(&'static str)` (listed as `got_NAME`). `arm64::macos::IMPORTS` is the fixed list, in this order:
  - `write`, `read`, `mmap`, `_exit`, `getrlimit`;
  - `openat`, `close`, `fcntl`, `fsync`, `fstat`, `fchmod`, `renameat`;
  - `fork`, `waitpid`, `signal`;
  - `__error`, `pthread_self`, `pthread_get_stackaddr_np`.

  Every executable binds all 18. The symbol names carry a leading underscore (`_write`).
- **B6 The call sequence (D103).**
  - Every `libSystem` call is `adrp x16, got_NAME`, then `ldr x16, [x16, got_NAME]`, then `blr x16`. The `blr` carries the comment `; libSystem NAME`.
  - Before the first call of a shim, `x1` is saved in `x19`; after the last call it is restored. `x19` is callee-saved and nothing else uses it.
  - `sp` is 16-aligned at every call (16-byte pushes, P7).
  - Apple's arm64 ABI passes variadic arguments on the stack. `openat`'s mode is therefore stored at `[sp]` after `sub sp, sp, #16` and dropped after the call. `fcntl(fd, F_FULLFSYNC)` passes no variadic argument.
  - A function that returns `int` is followed by `sxtw x0, w0`.
- **B7 Errors (D103).** When a shim's call returns `-1` (`MAP_FAILED` for `mmap`, `SIG_ERR` for `signal`), it calls `__error()`, loads the `int` with `LdrW`, maps it, and negates it.
  - macOS errno numbers 1 to 34 equal Linux's and pass through, as does any number the runtime does not distinguish.
  - `ELOOP` (62) becomes Linux's 40 (`ir::LINK`).
  - `Map` gives 0 on failure, as on Linux.
- **B8 Folders.** An `Open` or `Rename` folder argument equal to `ir::CWD` (-100) becomes `AT_FDCWD` (-2) before the call.
- **B9 Opens (D104).** Flags, to be confirmed by task 1:
  - `O_NOFOLLOW_ANY` 0x20000000, `O_CLOEXEC` 0x1000000, `O_DIRECTORY` 0x100000, `O_EVTONLY` 0x8000;
  - `O_CREAT` 0x200, `O_TRUNC` 0x400, `O_WRONLY` 1.

  Each mode becomes:
  - `Read`: `O_RDONLY|O_NOFOLLOW_ANY|O_CLOEXEC`.
  - `Folder`: `O_RDONLY|O_DIRECTORY|O_NOFOLLOW_ANY|O_CLOEXEC`.
  - `Create`: `O_WRONLY|O_CREAT|O_TRUNC|O_NOFOLLOW_ANY|O_CLOEXEC`, with the mode variadic (B6).
  - `Probe`: `O_EVTONLY|O_NOFOLLOW_ANY|O_CLOEXEC`, or, if task 1's spike shows that it fails on a mode-000 file, D104's fallback.
- **B10 The other primitives.**
  - `Write`/`Read`: `write`/`read`, which return `ssize_t` (no `sxtw`).
  - `Exit`: `_exit`.
  - `Close`, `SetMode` (`fchmod`) and `Rename` (`renameat(fd, from, fd, to)`) are plain calls.
  - `Sync`: `fcntl(fd, F_FULLFSYNC=51)`. If that fails, the shim calls `fsync(fd)` and gives its result.
  - `Mode`: `fstat` into a 144-byte stack block, then `st_mode` (`u16` at offset 4) masked with 0o777.
  - `Map`: `mmap(0, len, PROT_READ|PROT_WRITE, MAP_PRIVATE|MAP_ANON = 0x1002, -1, 0)`.
  - `StackSize`: `getrlimit(RLIMIT_STACK = 3)`. The result is -1 when `rlim_cur` is `RLIM_INFINITY` (`0x7fffffffffffffff`).
  - `Fork`: `fork`.
  - `Wait`: `waitpid(pid, &status, 0)`, with `status` decoded as on Linux (low 7 bits 0 → `(status >> 8) & 0xff`, else `256 + signal`). The macOS signal numbers that differ are mapped to Linux's: SIGBUS 10→7, SIGSYS 12→31, SIGUSR1 30→10, SIGUSR2 31→12; others pass through.
  - `DefaultChildSignal`: `signal(SIGCHLD = 20, SIG_DFL = 0)`, giving 0 or `-errno`.
  - `StackTop` (new): `pthread_get_stackaddr_np(pthread_self())`.
- **B11 The new primitive.** `ir::Prim::StackTop` is documented as "the address just above the main thread's stack; only targets with no auxiliary vector provide it". The Linux backends return `Err("StackTop is not provided on Linux")` for it and never see it. `irsim` refuses it the same way. No Linux byte changes.
- **B12 Entry and stack limit (D106).**
  - **Entry.** `_start` is entered from dyld with `x0` = argc and `x1` = argv. The macOS entry code, which takes the place of P12, works as follows:
    1. It reserves `16 * ceil((argc + 4) / 2)` bytes below `sp`.
    2. It stores argc, then argv's argc pointers and its NULL, then a NULL envp end and a 0 `AT_NULL`.
    3. It stores the block's address in `EntrySp`.
  - **Runtime.** `runtime::core::stack_init_from_top()` is an IR function named `stack_init`. It calls `System(StackTop)` and `System(StackSize)`, then `stack_limit`, then stores `StackLimit`.
  - **Swap.** The macOS `assemble` replaces the module's `stack_init` function with it before lowering. Linux modules never contain it.
- **B13 Mach-O layout (D103, D105).** All values are little-endian, with 16 KiB pages.
  - **Header:** `MH_MAGIC_64`, `CPU_TYPE_ARM64` (0x0100000c), subtype 0, `MH_EXECUTE`. Flags are `MH_NOUNDEFS|MH_DYLDLINK|MH_TWOLEVEL|MH_PIE` (0x200085), unless task 1 shows `ld` sets others; follow `ld`.
  - **Segments**, in order:
    - `__PAGEZERO`: vm 0, size 0x1_0000_0000.
    - `__TEXT`: vm 0x1_0000_0000, file 0, r-x. It holds the header and load commands in the first page and the section `__text` at file offset 0x4000.
    - `__DATA_CONST`: rw-, with flag `SG_READ_ONLY` (0x10). Its sections are `__got` (8 bytes per import, B5 order) and then `__const` (the rodata, 8-aligned).
    - `__DATA`: rw-. Its section `__bss` (`S_ZEROFILL`) has `data_size` bytes and no file bytes.
    - `__LINKEDIT`: the chained fixups, an empty symbol and string table, then the signature.
  - **Placement:** each segment starts on a 16 KiB boundary, in memory and in the file.
  - **Load commands:** `LC_SEGMENT_64` ×5, `LC_DYLD_CHAINED_FIXUPS`, `LC_SYMTAB`, `LC_DYSYMTAB`, `LC_LOAD_DYLINKER` (`/usr/lib/dyld`), `LC_UUID`, `LC_BUILD_VERSION` (platform macOS 1, minos 12.0, sdk 12.0, no tools), `LC_MAIN` (entryoff = 0x4000 + `_start`'s offset, stacksize 0), `LC_LOAD_DYLIB` (`/usr/lib/libSystem.B.dylib`, compatibility 1.0.0, current 1.0.0), `LC_CODE_SIGNATURE`.
  - **UUID:** the first 16 bytes of the SHA-256 of the image with the UUID zeroed and before signing, with the version nibble set to 4 and the variant bits set to 10. The same program always gives the same bytes.
- **B14 Chained fixups (D103, corrected).** The descriptors in the read-only data hold absolute addresses, and arm64 macOS always slides executables, so the fixups carry **rebases** for those words as well as **binds** for the `__got`. This corrects D103's "binds only"; record it in As-built.
  - **Format:** `DYLD_CHAINED_PTR_64_OFFSET` (6), unless task 1 shows `ld` uses `DYLD_CHAINED_PTR_64` (2) for macOS 12; follow `ld`.
  - **Header:** fixups version 0; imports format `DYLD_CHAINED_IMPORT` (1); symbols format 0.
  - **Starts:** one `dyld_chained_starts_in_segment` for `__DATA_CONST`, with page size 0x4000 and `DYLD_CHAINED_PTR_START_NONE` (0xFFFF) for any page with no fixup. Every other segment's start offset is 0.
  - **Chains:** each 16 KiB page's fixups are chained in address order, with `next` in 4-byte strides.
  - **Pointers:** a rebase's target is the address's offset from `__TEXT`'s vmaddr. A bind's ordinal is the import index, with addend 0.
  - **Imports:** library ordinal 1, not weak, with the name offset into the symbol string (`\0_write\0_read...`).
  - `ir::rodata`'s `Rodata` gains `pointers: Vec<usize>`, the offsets of the words it writes as absolute addresses. This is additive; the Linux writers ignore it.
- **B15 Signature (D105).**
  - **SuperBlob** (`0xfade0cc0`) with two entries:
    - a CodeDirectory (slot 0);
    - an empty requirements blob (`0xfade0c01`, length 12, count 0) at slot 2.
  - **CodeDirectory:** version 0x20400; flags `adhoc` (0x2) | `linker-signed` (0x20000); hash type SHA-256 (2), hash size 32; page size 2^12; 2 special slots, of which slot -2 is the requirements blob's hash and slot -1 is zeros; one code slot per 4 KiB page up to `codeLimit`, the signature's file offset; identifier `gloss-program`; `execSeg` base 0, limit = `__TEXT` file size, flags `CS_EXECSEG_MAIN_BINARY` (1).
  - **Byte order:** all fields are big-endian.
  - **Placement and size:** the signature starts 16-aligned at the end of `__LINKEDIT`, and its size is computed before writing so `LC_CODE_SIGNATURE` and `__LINKEDIT`'s sizes are exact.
  - **Check:** if `codesign -v --strict` disagrees with the two-entry form, task 8 follows `ld`'s linker-signed form, as task 1 recorded it, and the controller records a ruling.
- **B16 Writing over an executable.** macOS caches a signed file's pages by vnode, so overwriting an executable in place can get the new one killed. Task 14 checks that `gloss build` writes a new file and renames it into place. If it writes in place, task 14 fixes it.
- **B17 Runners (D107).** `runners_for` adds `(Arm64Macos, [])` when `os == "macos" && arch == "aarch64"`, with no variable and no skip line elsewhere.
- **B18 The SIGCHLD launcher on macOS.** The launcher case runs the program as `sh -c 'trap "" CHLD; exec "$0"' PROGRAM`, because `trap ""` makes the signal ignored across `exec`.
- **B19 Checks against Apple's tools.** `GLOSS_MACHO=1 cargo test --test macho_tools` runs, on an arm64 Mac:
  - `codesign -v --strict` on executables built from three cases;
  - `otool -l`, checking the load commands against B13;
  - `dyld_info -fixups`, checking every rebase and bind against the writer's own list.

  Without the variable, it prints `macho tools check skipped: set GLOSS_MACHO=1` once. The `test-macos` CI job sets the variable.
- **B20 Commit budget.** M11a used 86 commits for 15 tasks. If the branch count reaches 90 before the wave, the controller opens a PR for the finished, reviewed tasks, gets it merged (one PR at a time), and continues on a second PR (D108's a and b parts). A task is never trimmed to fit.

## Tasks

### Task 1: the macOS facts spike (controller, no commit)

**Files:** none in the repository. Everything goes in the session scratchpad, and the results go in the ledger.

- [ ] **Step 1:** write `spike.c` in the scratchpad and build it with `clang`. It prints:
  - every constant in B7 to B10 and B13 to B14 from the SDK headers (`O_*`, `ELOOP`, `F_FULLFSYNC`, `AT_FDCWD`, `MAP_*`, `PROT_*`, `RLIMIT_STACK`, `RLIM_INFINITY`, `SIGCHLD`, `SIG_DFL`, the four mapped signals);
  - `sizeof(struct stat)` and `offsetof(struct stat, st_mode)` with `sizeof(st_mode)`;
  - `sizeof(struct rlimit)`.
- [ ] **Step 2:** in the same program, check the following, printing each result:
  - `openat(AT_FDCWD, f, O_EVTONLY|O_NOFOLLOW_ANY)` on a mode-000 file succeeds and `fstat` gives mode 0;
  - the same call on a symbolic link, and on a path whose folder component is a link, fails with `ELOOP`;
  - `fcntl(F_FULLFSYNC)` on a folder descriptor fails, and with which errno;
  - `pthread_get_stackaddr_np(pthread_self())` is above `&argc` and 16 KiB-aligned.
- [ ] **Step 3:** build a minimal C program with `clang -mmacosx-version-min=12.0` and record:
  - `otool -hl` (header flags, load command order, segment flags);
  - `dyld_info -fixups` (pointer format);
  - `codesign -d -vvvv` (CodeDirectory version, flags, special slots, whether a requirements blob is present).
- [ ] **Step 4:** write every value, and each place where the Mac disagrees with B7 to B15, into the ledger as `Ruling:` lines (B1). Copy the spike's output to `~/.gloss/ledgers/2026-12-07-compiler-m11b-arm64-macos/spike.txt`.

**Fail-proof:** later tasks quote the ledger values, so a wrong guess in a ruling never reaches code unchecked. Task 12's native run and task 7's `dyld_info` check prove the layout.

### Task 2: macOS in the target table and the CLI

**Files:** Modify `src/target/mod.rs`, `src/testrun.rs`, `src/cli.rs`, `tests/cli.rs`.

**Interfaces:** Produces `testrun::host_runs(os, arch, Arm64Macos)` (B2), B2's new refusal texts and the usage line, and `struct Arm64Macos` implementing `Target`. Its `name()`, `place()` and `input_place()` follow B3. `executable` and `listing` return `Err("gloss cannot build for arm64 macOS yet")` until task 12. `for_name` keeps refusing.

- [ ] **Step 1: failing tests:**
  - `host_runs` for `("macos","aarch64")` with each target;
  - `("macos","x86_64")` runs nothing;
  - `refusal_to_run` gives B2's texts on `("windows","x86_64")` and `("macos","x86_64")`;
  - the usage text;
  - in `tests/cli.rs`, `an_unknown_target_is_refused` still lists the three names.
- [ ] **Step 2–4:** red, implement, green: `cargo test --lib`, `cargo test --test cli`.
- [ ] **Step 5:** commit.

**Fail-proof:** a `host_runs` that returns true for `("macos","x86_64")` fails the explicit case. The host default does not move until task 16 (B2).

### Task 3: SHA-256

**Files:** Create `src/target/sha256.rs`; Modify `src/target/mod.rs`.

**Interfaces:** Produces `sha256::digest(&[u8]) -> [u8; 32]`.

- [ ] **Step 1: failing tests:**
  - the NIST FIPS 180-4 vectors: `""`, `"abc"`, the 448-bit `"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"`, the 896-bit two-block message, and one million `a` (all digests written in the test);
  - every length from 0 to 130 bytes of a fixed pattern, compared with the digests that `shasum -a 256` gives on the owner's Mac (generated once; the command is quoted in the report);
  - a 4096-byte page.
- [ ] **Step 2–4:** red, implement (constants and the compression function as FIPS 180-4 writes them), green.
- [ ] **Step 5:** commit.

**Fail-proof:** a padding bug at the 55/56/64-byte boundaries fails the 0 to 130 sweep.

### Task 4: the new arm64 forms

**Files:** Modify `src/target/arm64/inst.rs`, `inst_tests.rs`, `encode.rs`, `encode_tests.rs`, `tests/objdump_arm64/sweep.rs`; `src/target/mod.rs` (`Sym::Import`, `sym()` gives `got_NAME`).

**Interfaces:** Produces B4's variants, `RefKind::Lo12Scaled8`, and `Sym::Import(&'static str)`.

- [ ] **Step 1: failing tests:**
  - text and golden words for `sxtw`, `ldr w`, `ldrh`, `str w` (two register choices each, offsets 0 and the largest scaled offset), with goldens from `orb -m gloss-arm64 as` and the listing quoted;
  - `LdrGot` encodes with zero immediate bits and a `Lo12Scaled8` `DataRef` at its offset;
  - an `ldr w` offset that is not a multiple of 4 is an `Err`.
- [ ] **Step 2–4:** red, implement, green. Extend the objdump sweep so every new variant appears (its `match` has no wildcard). Run `GLOSS_OBJDUMP=1 cargo test --test objdump_arm64` and quote the count.
- [ ] **Step 5:** commit.

**Fail-proof:** a 64-bit `sf` bit on `ldr w` fails the golden. A sweep that misses a variant fails to compile.

### Task 5: rodata pointers and the macOS lowering switch

**Files:** Modify `src/ir/rodata.rs` (and its tests), `src/ir/mod.rs` (`Prim::StackTop`, B11), `src/target/x86_64/lower.rs` (or wherever x86-64 matches `Prim`), `src/target/arm64/linux.rs`, `src/irsim/` (the `Prim` match), `src/target/arm64/lower.rs`; Create `src/target/arm64/macos.rs` (a stub `system` that returns `Err("not yet")` and `IMPORTS`).

**Interfaces:**
- Produces `Rodata.pointers: Vec<usize>`, `Prim::StackTop`, and `arm64::Os { Linux, Macos }`.
- Produces `arm64::lower::lower_function_for(os: Os, f: &Function, params: &HashMap<String, u32>) -> Result<Vec<A>, String>`. `lower_function` stays and calls it with `Os::Linux`.
- Produces `arm64::macos::{IMPORTS, system(Prim, unique: &str, out: &mut Vec<A>) -> Result<(), String>}`.

- [ ] **Step 1: failing tests:**
  - `rodata_lists_every_absolute_word`: a module with a record, a list and a maybe descriptor. Each listed offset holds a value in `[base, base + len)`, and no other word in the descriptors does.
  - Each Linux backend refuses `StackTop` with B11's message.
  - `lower_function_for(Os::Macos, ..)` of a function using `System(Write)` returns the stub's error.
- [ ] **Step 2–4:** red, implement, green. The fizzbuzz pin and `cargo test --test explain_cases` must pass unchanged.
- [ ] **Step 5:** commit.

**Fail-proof:** a pointer list that misses a descriptor field leaves a word that is not slid; the test's "no other word" check catches it.

### Task 6: the Mach-O writer, layout and load commands (Opus review)

**Files:** Create `src/target/macho.rs`, `src/target/macho/tests.rs`; Modify `src/target/mod.rs`.

**Interfaces:**
- Produces `macho::Layout { code_address: u64, got_address: u64, rodata_address: u64, data_address: u64 }` and `macho::layout(code_len: usize, rodata_len: usize, imports: usize, data_size: usize) -> Layout`. The backend patches against this before writing.
- Produces `macho::Image { code: Vec<u8>, entry: usize, rodata: Vec<u8>, pointers: Vec<usize>, imports: &'static [&'static str], data_size: usize }` and `macho::write(&Image) -> Result<Vec<u8>, String>`. Until task 8, `write` leaves `LC_CODE_SIGNATURE` out; task 8 adds it.

- [ ] **Step 1: failing tests**, using a small Mach-O reader written in the test file:
  - the header (magic, CPU type, file type, flags, the number and size of the load commands);
  - each segment's name, vmaddr, vmsize, fileoff, filesize, protections and flags, per B13;
  - `__text` at file offset 0x4000;
  - `__got` with 18 × 8 bytes;
  - `__const` holding the rodata bytes;
  - `__bss` with `S_ZEROFILL` and `data_size`;
  - `LC_MAIN`'s entryoff;
  - `LC_LOAD_DYLINKER` and `LC_LOAD_DYLIB` strings, padded to 8;
  - `LC_BUILD_VERSION`;
  - the UUID is stable across two writes and changes when one code byte changes;
  - `layout` agrees with the written addresses.
- [ ] **Step 2–4:** red, implement, green.
- [ ] **Step 5:** commit.

**Fail-proof:** sizes taken by construction would pass a self-consistent wrong layout. The reader asserts literal values for a fixed input (written in the test), and task 12's native run checks the real loader.

### Task 7: chained fixups (Opus review)

**Files:** Modify `src/target/macho.rs`; Create `src/target/macho/fixups.rs`, `src/target/macho/fixups_tests.rs`.

**Interfaces:** Produces `macho::fixups::{Fixup { at: u64, kind: FixupKind }, FixupKind::{Rebase(u64), Bind(u32)}, encode(...)}`. These are B14's header, starts, imports and symbols, plus the chained pointer words, which `write` puts in place.

- [ ] **Step 1: failing tests:**
  - decode the written blob back with an independent reader in the test, and compare: every `__got` slot is a bind to its import, in order; every rodata pointer is a rebase to the right target; chains follow address order within each page; pages without fixups have `0xFFFF`;
  - a rodata large enough to cross a 16 KiB page has two chain starts;
  - the import names are `_write` and so on, NUL-separated.
- [ ] **Step 2–4:** red, implement, green.
- [ ] **Step 5:** commit. (`dyld_info -fixups` checks it for real in task 12 and in B19's opt-in test.)

**Fail-proof:** a `next` counted in bytes rather than 4-byte strides fails the decoded chain. A missed page start fails the two-page case.

### Task 8: the ad-hoc signature (Opus review)

**Files:** Create `src/target/sign.rs`, `src/target/sign_tests.rs`; Modify `src/target/macho.rs`.

**Interfaces:** Produces `sign::size(code_limit: usize) -> usize` and `sign::signature(image: &[u8], text_file_size: u64) -> Vec<u8>` (B15). `macho::write` reserves `size` in `__LINKEDIT`, writes `LC_CODE_SIGNATURE`, and appends the signature over the bytes before it.

- [ ] **Step 1: failing tests:**
  - the SuperBlob and CodeDirectory fields read back, big-endian, as B15 says;
  - each code slot equals `sha256::digest` of its 4 KiB page, with the last page short;
  - special slot -2 is the digest of the 12-byte requirements blob;
  - `size` equals the signature's length;
  - `LC_CODE_SIGNATURE` points at it;
  - the file ends there.
- [ ] **Step 2:** on the owner's Mac, write an executable from a fixed module (the program comes in task 12; use a module whose code is `mov x0, #0; ret`-style words from the encoder) to the scratchpad and run `codesign -v --strict` and `codesign -d -vvvv` on it. Both must succeed; quote them. If `codesign` disagrees with B15, follow task 1's recorded `ld` form and record the ruling.
- [ ] **Step 3:** commit.

### Task 9: macOS shims, output, memory and exit (Opus review)

**Files:** Modify `src/target/arm64/macos.rs`; Create `src/target/arm64/macos_tests.rs`.

**Interfaces:** `macos::system` handles `Write`, `Read`, `Map`, `Exit`, `StackSize` and `StackTop` (B6, B7, B10). It also provides `macos::call(name: &'static str, out: &mut Vec<A>)` (B6's three instructions) and `macos::errno(unique, out)`, the shared `-1` → `-errno` tail (B7).

- [ ] **Step 1: failing tests:**
  - the exact instruction text of each primitive: arguments popped in reverse into `x0`–`x5`, `x1` saved in `x19` and restored, B6's call, `sxtw` only after `int` functions;
  - the errno tail's mapping of 62 to 40;
  - `Map` giving 0 on `MAP_FAILED`;
  - `StackSize` giving -1 for `RLIM_INFINITY` from a 16-byte `rlimit` block on the stack.
- [ ] **Step 2–4:** red, implement, green.
- [ ] **Step 5:** commit.

### Task 10: macOS shims, files (Opus review)

**Files:** Modify `src/target/arm64/macos.rs`, `src/target/arm64/macos_tests.rs` (split the tests into `macos_file_tests.rs` if needed).

- [ ] **Step 1: failing tests:**
  - every `OpenMode`'s flags (B9) and the variadic mode at `[sp]` for `Create` (B6);
  - B8's `CWD` mapping for `Open` and `Rename` (both folder arguments);
  - `Close`, `SetMode`, `Rename`;
  - `Sync`'s `F_FULLFSYNC`, falling back to `fsync`;
  - `Mode` reading `ldrh` at offset 4 of a 144-byte block (task 1's values).
- [ ] **Step 2–4:** red, implement, green.
- [ ] **Step 5:** commit.

### Task 11: macOS shims, processes, the entry code and the stack limit (Opus review)

**Files:** Modify `src/target/arm64/macos.rs`, `src/target/arm64/lower.rs`, `src/runtime/core.rs` (`stack_init_from_top`, B12); Create `src/target/arm64/macos_process_tests.rs`.

**Interfaces:** Produces `runtime::core::stack_init_from_top() -> Function` (`pub(crate)`) and the macOS entry code inside `lower_function_for(Os::Macos, ..)` for `_start`.

- [ ] **Step 1: failing tests:**
  - `Fork` and `Wait`: status read with `ldr w` from a zeroed stack word, decoded as B10 says, with the signal mapping for 10, 12, 30 and 31 and a pass-through for 9;
  - `DefaultChildSignal` with `signal(20, 0)` and `SIG_ERR` handling;
  - the entry code's text: the block size for argc 1 and 3 in a model test, the copy loop, the NULLs, `EntrySp`;
  - `stack_init_from_top`'s IR is named `stack_init`, has 0 parameters, and calls `stack_limit` with the `StackSize` and `StackTop` results in `stack_limit`'s order;
  - running `stack_init_from_top` through `irsim` is refused (B11).
- [ ] **Step 2–4:** red, implement, green. The fizzbuzz pin is unchanged, because no Linux module calls the new function.
- [ ] **Step 5:** commit.

### Task 12: the program and the first native run (Opus review)

**Files:** Create `src/target/arm64/macos_program.rs`, `src/target/arm64/macos_program_tests.rs`; Modify `src/target/mod.rs` (`for_name(Arm64Macos)` builds), `src/target/arm64/mod.rs`, `tests/cli.rs`.

**Interfaces:** Produces `arm64::macos_program::{assemble(&Module) -> Result<Assembly, String>, executable(&Module) -> Result<Vec<u8>, String>}`.
- `assemble` swaps `stack_init` (B12), then lowers with `Os::Macos`, appends the helpers and relaxes, as the Linux `assemble` does.
- `executable` encodes, computes `macho::layout`, and patches each `DataRef`: `Page21`/`Lo12` against the layout, and `Lo12Scaled8` against the import's `__got` slot. It then builds `macho::Image` and writes it.

- [ ] **Step 1: failing tests:**
  - every `adrp` pair decodes back to its symbol's layout address, including a `got_NAME` pair;
  - the entry offset is `_start`'s;
  - `tests/cli.rs` `arm64_macos_builds` replaces `arm64_macos_is_refused_until_m11b`: the output starts with `MH_MAGIC_64`, and on an arm64 Mac it passes `codesign -v`.
- [ ] **Step 2:** build `examples/fizzbuzz.gloss` with `--target arm64-macos` into the scratchpad and run it natively. Its output must equal `examples/fizzbuzz.out`; quote it. Then run `dyld_info -fixups` on it and quote the summary. Then run a case that fails at run time (`show 1 / 0`) and a deep recursion that hits the stack limit; both must match their goldens' status and stderr.
- [ ] **Step 3:** full `cargo test`, then `orb stop`; commit.

**Fail-proof:** a wrong rebase passes every lib test but crashes the first record `show`. Step 2's run covers it, and task 14 runs every case.

### Task 13: runners, the difftest and the launcher on macOS

**Files:** Modify `src/target/runners.rs` (B17), `tests/run_support/mod.rs`, the shared difftest runner under `src/target/x86_64/difftest/`, `tests/test_runs.rs` (B18).

- [ ] **Step 1: failing tests:**
  - `runners_for` on `("macos","aarch64")` includes `(Arm64Macos, [])`;
  - on `("macos","x86_64")` and every Linux host it does not;
  - no skip line is printed for macOS.
- [ ] **Step 2:** the difftest runs every module on arm64 macOS under `irsim` and natively; all agree. Quote the module count. The `DefaultChildSignal` case runs through B18's launcher.
- [ ] **Step 3:** commit.

**Fail-proof:** each difftest module asserts a non-zero run count for every runner present.

### Task 14: every run suite on arm64 macOS

**Files:** Modify the suites M11a's task 12 made per-target (`tests/run.rs`, `tests/test_cases.rs`, `tests/trace_cases.rs`, `tests/permissions_run.rs`, `tests/executable_runs.rs`, `tests/examples.rs`, the multi-case runner) only where macOS needs something; split by suite. Also `src/cli.rs` or `src/program/` for B16 if needed.

- [ ] **Step 1:** run each suite with the three runners on the owner's Mac. Every case must pass on arm64 macOS against the same goldens. A difference is a backend bug: fix it in the file that owns the code, with a lib test pinning it, and record it in the ledger.
- [ ] **Step 2: B16:** a `tests/cli.rs` test that builds, runs, rebuilds a changed program to the same path, and runs again; the second run gives the new output, and nothing is killed. Fix the writing path if it fails.
- [ ] **Step 3:** each suite asserts its per-target case count is at least its `MIN_CASES` for every runner present.
- [ ] **Step 4:** full `cargo test`, then `orb stop`; commit per suite.

### Task 15: Explain for arm64 macOS

**Files:** Modify `src/target/arm64/listing.rs`, `listing_tests.rs`, `src/target/mod.rs` (`Arm64Macos::listing`), `tests/explain_cases.rs`; Create `tests/explain_cases/*.arm64-macos.explain`.

- [ ] **Step 1:**
  - the listing names each call as `; libSystem NAME` on the `blr`;
  - `adrp x16, got_NAME` / `ldr x16, [x16, got_NAME]` are listed in R2's style;
  - the header follows B3.
- [ ] **Step 2:**
  - at least four `NAME.arm64-macos.explain` goldens (a table, a test, a multi-call recursion, `feature_inputs`), blessed and then read line by line against the encoded instructions (say what was checked);
  - the completeness test (every routine the executable encodes is listed) for this target;
  - `tests/explain_cases.rs` asserts at least 4 macOS goldens.
- [ ] **Step 3:** commit.

### Task 16: the host default, `test` and `trace` on a Mac, and CI

**Files:** Modify `src/target/mod.rs` (`host_for`, B2), `src/cli.rs`, `src/testrun.rs`, `tests/cli.rs`, `.github/workflows/ci.yml`; Create `tests/macho_tools.rs` (B19).

- [ ] **Step 1:** on an arm64 Mac, the default target is `arm64-macos`, and `gloss test` and `gloss trace` run there. Tests over `host_for`, `host_runs` and the refusals use explicit `os`/`arch` arguments. Tests in `tests/cli.rs` that assumed the macOS default was x86-64 Linux are rewritten to pass `--target` (list each one in the report).
- [ ] **Step 2:** B19's opt-in test.
- [ ] **Step 3:** add a `test-macos` job to `ci.yml`:
  - `runs-on: macos-15`, with the same draft skip and `timeout-minutes: 30`;
  - node 22 as the other jobs have;
  - `GLOSS_MACHO=1 cargo test` only (fmt and clippy stay on the x86-64 job).

  Its header comment says the runners are free for this public repository and that the job exists so arm64 macOS runs natively on every ready PR. Linux-target suites on that runner print their skip lines.
- [ ] **Step 4:** commit.

### Task 17: spec, README and guards

**Files:** Modify:
- `spec/v0.md`:
  - §11's options line;
  - §12's target table, which gains the row `arm64-macos | arm64 macOS 12 or later | Mach-O calling libSystem (declared borrowed code, rule 6), ad-hoc signed`;
  - §12's text: `gloss test` and `gloss trace` no longer need Linux on an arm64 Mac;
  - §14's decided table.
- `README.md`: targets, the Mac default, and that no Linux machine is needed on an arm64 Mac.
- `tests/spec_examples.rs`: guards for B2's messages.
- `docs/specs/2026-11-22-compiler-design.md` §4.4: the macOS runner.

- [ ] **Step 1:** write the changes. Every new user-facing message is quoted in the spec and guarded.
- [ ] **Step 2:** full `cargo test`, then `orb stop`; commit.

## Self-review

- **Spec coverage:**
  - D99 (tasks 2–17), D100 (2, 16), D101 (5, 11, 12);
  - D103 (5, 6, 7, 9–12; B14 corrects "binds only");
  - D104 (1, 9, 10);
  - D105 (3, 6, 8, 16);
  - D106 (11; B12 adds one runtime function, which only macOS uses);
  - D107 (13, 14, 16, B19);
  - D108 (the Global constraints, the Opus reviews, the fizzbuzz pin, B20).
- **Order risks:** nothing runs on macOS until task 12. Tasks 1, 3, 7 and 8 check the format against Apple's own tools before then.
- **Size:** 16 coded tasks. At M11a's rate of about 5.7 branches per task, that is roughly 90 with the wave and final fixes; B20 covers an overrun.
- **Corrections to record in As-built:**
  - D103's "binds only" becomes rebases and binds (B14).
  - The runtime gains one macOS-only `stack_init` variant and `Prim::StackTop` (B11, B12). D106's rule is unchanged, but its source of the stack top needed them.
