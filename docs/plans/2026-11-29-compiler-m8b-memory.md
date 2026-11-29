# Gloss compiler M8b: nested values, memory - implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking. Ledger: `.superpowers/sdd/2026-11-29-compiler-m8b-memory/progress.md`.

**Goal:** Every heap block carries a count. Values are shared until a change, then copied one level at a time along the changed path. Blocks are freed when their count reaches 0 and reused through a size-class allocator. A user sees no change: every M8a case passes byte for byte. Programs that rebuild or share large values now run in memory that M8a ran out of.

**Architecture:**
- **Blocks.** Every block starts with one header word holding its size and count. A value's address points just past the header, so every reader of a text, list or record is unchanged. Text constants carry an immortal count (D73).
- **Allocator.** `alloc` takes blocks from nine size-class free lists (16 B to 4 KiB) and one first-fit list for larger blocks. `free` puts a block back. Memory still comes from the OS in 64 MiB pieces (D75).
- **Counts.** `retain` adds one. `release` takes one away, and at 0 frees the block and releases its children by descriptor, through a work list (D70, D73).
- **Lowering.** Every heap-typed expression is either *owned*, carrying one reference that the receiver takes, or *borrowed*. Stores take a reference, overwrites and temporaries release one, and every return tears down the frame (D73).
- **Copy-on-change.** Before a change, each block on the changed path whose count is above 1 is replaced by a one-level copy (D74). `copy_value` retires.
- **Leak check.** `irsim` tracks every block and, at each successful exit, checks that the live blocks are exactly those the runtime's roots still hold (D76).

**Tech stack:** Rust 2024, stable 1.87 or later, no crates.

**Spec:** `docs/specs/2026-11-22-compiler-design.md` is binding: D66, D70, D73 to D76, §4.12 and the "Milestone 8a" As-built entry. The language is `spec/v0.md` (§4: every value is its own copy; §17). Conflicts about the language resolve against the language spec; conflicts about the implementation resolve against the design spec. The survey of hook points at `main` @ 9f95a30a is `~/.gloss/m8/findings-m8b.md`, cited below as `S§n`.

**How to read the tasks.**
- **Binding:** the plan rulings (P1 to P12), exact strings, the tests named in each task with their assertions, and the types and signatures in each **Interfaces** block.
- **Guidance:** hook points (`file:line` at 9f95a30a; find the named function when lines drift) and sketches.
- A test may change only if it contradicts the language spec or the design spec, or if it pins a heap address, a heap size or a listing that this plan changes on purpose. Record each such change in the ledger.

## Global constraints

- [D1] Rust 2024, `rust-version = "1.87"`. [D3] No dependencies. [D4] One crate.
- [D18, D19] Lowering, the IR and the runtime never name an x86 instruction, register or system-call number.
- [D70] Runtime routines never call themselves, directly or through another routine. `no_runtime_routine_recurses` keeps exact allowlists (M8a R23); a new routine may join a listed failure-path cycle only with a ruling.
- [D69] Every value stays 8 bytes. `nothing` is 0. `number or nothing` and `truth or nothing` hold the address of a one-word box.
- [D66] **No visible change.** Every run, test, trace and flowchart case, and every example, gives the same output, status, `.err`, trace and narration as at `main` @ 9f95a30a. Explain goldens change only where a task says so, and the reviewer reads each changed golden.
- [spec §4] Every value is its own copy. No program can observe that two names share a block.
- Problem strings never end with a period. Spec §17's quoted messages are binding, word for word.

## Plan rulings (binding)

- **P1 Header (D73).** Every block is `[header][payload]`, and the block's address is the payload's address. Header word: bits 0 to 31 are the count, and bits 32 to 63 are the block's whole size (header included) in 8-byte units. `IMMORTAL = 0xFFFF_FFFF` in the count field means "never counted and never freed". A size of 0 never occurs.
- **P2 Text constants.** `ir::rodata` lays out a text as `[header][len][bytes]`, with the header's count `IMMORTAL` and its size field 0. The text's address points at `len`, as today. Descriptor name texts and `permissions_text` get the same header. Rodata is read-only, so `retain` and `release` test for `IMMORTAL` before any write.
- **P3 Classes (D75).** There are nine classes with whole block sizes of 16, 32, 64, 128, 256, 512, 1024, 2048 and 4096 bytes. A request for `n` payload bytes uses the smallest class with `size >= n + 8`. A larger request rounds `n + 8` up to a multiple of 8 and uses `FreeLarge`, first fit, with no splitting and no joining. A free block's first payload word links to the next free block.
- **P4 Zeroing.** `alloc` returns a zeroed payload, whether the block is fresh or reused, so `tables_init` and the other readers of fresh zeros (S§1.1) stay correct.
- **P5 Where counts live.** A list is two blocks: the header block (the value) and its items block. Only the header block's count is a reference count. The items block always has count 1, belongs to its list, and is freed with it or when `list_push` grows the list. Work lists, `Tables`, `TestState`'s buffers and the CSV reader's internal blocks are runtime blocks with count 1, freed by the routine that made them when it is done with them, or kept for good as roots.
- **P6 Owned and borrowed.** Lowering classifies every expression whose type is text, record, list or a `Maybe` of one, or a boxed number or truth:
  - **Owned** (+1, the receiver takes it): a record build, a list build, `empty list of`, a call that gives a value, `as text`, `as text with N places`, `ask`, `shown`, a table `load` result, a box made by `box_value`, and a `unique` result (P10).
  - **Borrowed** (no reference): a name, an input, a loop variable, a field or item read, a text literal (immortal), and `nothing` (0).

  `own(e)` lowers `e` and, if it is borrowed, calls `retain` on the result. A store always stores an owned value. An owned value that is not stored is released after its last use.
- **P7 Overwrites.** A store into a slot that held a heap value goes in this order: compute the new owned value, load the old one, store the new one, then `release` the old one. This keeps D44's value-first order and makes `set x to x` safe.
- **P8 Calls and returns.** Inputs are borrowed for the whole call, because a feature cannot change its inputs and the caller's frame outlives the call. This narrows D73's "call arguments take a reference": a callee that keeps an input (stores or gives it) takes the reference then, through `own`. The As-built entry records the deviation. The caller releases an owned argument after the call returns. `give e` returns an owned value: `own(e)` first, then teardown, then `Return`. Every `Return` (`give`, a no-result feature's end, a test body's end, the table routines at S§4) is preceded by teardown. Teardown releases every slot of the feature's variables whose type is a heap type, plus any owned hidden temp live at that point (P11). It never releases inputs or loop variables. Frames are zero-filled (S§0), so `release` of a slot never set is `release(0)`, which does nothing.
- **P9 Counting needs descriptors.** `release(value, desc, line)` takes the static descriptor of the value's type, as `copy_value` did. `retain(value)` needs none.
- **P10 Copy-on-change (D74).** `unique(slot_address, desc, line)` loads the block in the slot. If the block is 0 or its count is 1, it returns the block. Otherwise it makes a one-level copy: for a record, a new block whose children are retained; for a list, a new header and items block whose items are retained. It stores the copy into the slot, releases the old block (which only decrements it, since its count was above 1), and returns the copy. A change through a path calls `unique` on every block it steps *through*: the record whose field is set, and every block above it on the path. It never calls `unique` on the value being overwritten. An `append` also calls `unique` on the list it appends to.
- **P11 Loops (D74).** Before the walk, when the walked list is rooted at a variable or a table (a list rooted at an input cannot be changed), and the body contains any change statement (`set`, `append`, `add`, `subtract`, `multiply` or `divide` with a path target), the walked list's path is made unique, list included. The walk holds no interior pointer across statements: the loop variable's slot address is re-derived from the walked path and the turn's index at each use, so a `unique` inside the body can never leave it pointing at a replaced block. A walked list that is not rooted at a name (a call result, `shown`) is an owned hidden temp: it is released at the loop's exit, at `stop`, and in the teardown of any `give` inside the loop.
- **P12 Leak check (D76).** `irsim` records each block `alloc` returns and each block `free` takes. At an `Exit` with status 0, in a real build and in each forked test child, it walks the roots by descriptor. The roots are the work-list globals, the `Tables` block with each table's list and rows, and `TestState`'s shown buffer, shown list and answers list. The set of live blocks must equal the set reached. Otherwise the run reports `heap check: N blocks leaked, M freed while still held` and fails the test that ran it. A failing run (status 2) is not checked.

## Rules for every PR

- **One PR at a time.** A task's branch is cut from the previous task's last branch, recorded on the `dispatched` line. When the owner asks for one PR for the milestone (M8a R44), the chain is pushed and merged as one rebase-merged PR.
- **Size.** At most 200 changed lines (tests and expected files included) and 10 files per branch. Plan estimates run about 40% low. A task whose estimate × 1.4 passes 200 is split into `m8b/tNNa-…`, `m8b/tNNb-…`; the controller records the split. Never trim comments or tests to fit.
- **Every intermediate branch passes the verify gate on its own**, clippy included.
- **Branches:** `m8b/tNN-<slug>`. **Pull requests:** draft, merged with `gh pr merge <n> --rebase` on the owner's word.
- **Commits:** one per branch, ending with
  ```
  Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>
  Claude-Session: https://claude.ai/code/session_011uGukQR6EwQQdiSVNu4ERC
  ```
- **Verify gate:** `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`. A full `cargo test` starts OrbStack for the Linux runs; run `orb stop` after the last gate.
- **Reviews:** implementers and reviewers use `sonnet`. **Risky** tasks (first review on `opus`): 1, 2, 4, 6, 9, 11, 12. Every re-review uses `sonnet`. The final review is `opus`.
- **Branch hygiene:** never delete a branch until `git cherry main <branch>` shows no `+` line.

## Resource limits

- One agent at a time. One `cargo` at a time, in the foreground, with `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2` (M8a R31). This 8 GB machine has frozen under more.
- No background processes, polling loops, `du`, `rm -rf` or bare `git stash`. The shell is zsh: use `command ls`.
- Reviewers run targeted tests only. The implementer runs the full gate once per branch.

## Findings that shape this plan (at 9f95a30a)

| # | Finding | Consequence |
|---|---|---|
| G1 | `alloc` is a bump allocator with no header and no size record. It promises zeroed bytes, and `tables_init` relies on that (S§1.1) | Tasks 1 and 2 (P1, P4) |
| G2 | Texts are shared by raw address and never copied. Text constants sit in read-only rodata as `[len][bytes]` (S§3) | P2: the header sits before `len`, and counting tests `IMMORTAL` first |
| G3 | `Maybe(Text)` is the text pointer itself. Only number and truth are boxed (S§0) | `release` of a `Maybe(Text)` is a text release; of `Maybe(Number/Truth)`, a box release |
| G4 | A list is a header block plus an items block, and `list_push` abandons the old items block (S§2) | P5 and Task 3 |
| G5 | `give` returns inline, possibly inside loops. There is no single epilogue (S§4) | P8: teardown before every `Return` |
| G6 | `is_fresh` / `copy_unless_fresh` (lower/copy.rs:12-81) are the only ownership logic today | Task 6 replaces them with P6 |
| G7 | `place` knows each step's slot address before loading it (path.rs:24-71). `append`'s `Var` branch bypasses `place` (list.rs:~233) | Task 11 |
| G8 | A loop variable holds an item slot's address, and the checker allows changing walked items by another route (S§5.2) | P11 and Task 12 |
| G9 | Five heap-growth test families, the allocator unit tests, rodata offset tests, the R23 allowlists, 14 explain goldens and `v0_descriptors_are_unchanged` pin today's layout (S§7) | Each task re-pins what it changes, on purpose and in the ledger |
| G10 | The only `.ulimit` case (`out_of_memory`) grows one live list. `irsim` skips `.ulimit` cases (S§7.4) | Task 14 adds cases that fail on M8a's allocator, and P12 guards leaks under `irsim` |

## File map

| File | Responsibility | Tasks |
|---|---|---|
| `src/runtime/core.rs`, `src/ir/mod.rs` (globals), `src/irsim/memory.rs`, `src/target/x86_64/program.rs` | Header, classes, `alloc`, `free`, globals | 1, 2 |
| `src/ir/rodata.rs` | Immortal text headers | 1 |
| `src/runtime/{lists,text,csv_*,pretend,save}.rs` | Freeing what the runtime abandons | 3 |
| `src/runtime/count.rs` (new), `src/runtime/work.rs` | `retain`, `release`, `unique`, the guard | 4, 11 |
| `src/irsim/{heap,mod,system}.rs` (heap.rs new) | Block tracking and the leak check | 5, 10 |
| `src/lower/{copy,expr,stmt,record,list,path,table,mod,fail,test,trace}.rs` | Ownership, overwrites, temporaries, teardown, copy-on-change, loops | 6 to 9, 11, 12 |
| `src/runtime/copy.rs` (removed) | `copy_value` retires | 13 |
| `tests/run/*`, `tests/explain_cases/*`, sweeps | Memory-limit and explain cases | 14 |
| `spec/v0.md`, `README.md` | Docs | 15 |

---

### Task 1: Block headers and immortal text constants (`m8b/t01-headers`) - risky

**Files:** `src/runtime/core.rs` (`alloc`), `src/ir/rodata.rs` (`add_text`), the tests that pin rodata offsets and heap growth (S§7.1, §7.2, `src/irsim/memory.rs` tests), and explain goldens whose `alloc` listing changes.

**Interfaces:**
- `alloc(bytes, line)` keeps its signature. It still bumps through 64 MiB pieces, but writes the header first (count 1, size per P1) and returns the address after it. The payload stays zeroed and 8-aligned.
- `pub const IMMORTAL: i64 = 0xFFFF_FFFF;` and `pub const HEADER: i64 = 8;` in `src/runtime/core.rs`, used by later tasks.
- Text constants are laid out per P2. Every text address still points at `len`.

- [ ] **Step 1: failing tests**
  - `a_block_has_a_header_with_its_size_and_count`: `alloc(24)`; the word at `addr - 8` is `(32 / 8) << 32 | 1`.
  - `a_text_constant_is_immortal`: the word before a rodata text's `len` has count `IMMORTAL`. Its `len` and bytes are unchanged.
  - `the_payload_is_zeroed_and_aligned`.
  - Every M8a run, test and trace case still passes under `irsim`.
- [ ] **Step 2-5.** Re-pin the rodata offset tests and the heap-growth numbers: each block now costs 8 more bytes. Record every re-pinned number in the report with its old and new value. Re-bless the explain goldens whose `alloc` routine listing changed, and read each diff. Commit `Give every block a header and every text constant an immortal count`.

**Fail-proof:** a header written after the payload, or an address pointing at the header, passes the size tests but breaks every text reader. The run-case sweep under `irsim` catches it. A rodata text with a writable count is caught by `a_text_constant_is_immortal`.
**Estimate:** ~150 lines, plus re-pinned numbers and goldens (×1.4 = 210+). Split: 1a (`alloc` header and its tests), 1b (rodata headers and their tests), 1c (re-pinned growth tests and goldens).

### Task 2: Size classes and `free` (`m8b/t02-classes`) - risky

**Files:** `src/runtime/core.rs`, `src/ir/mod.rs` (globals `FreeLists`, 72 bytes, and `FreeLarge`, 8 bytes), `src/irsim/memory.rs`, `src/target/x86_64/program.rs`, and the global-layout tests (S§1.2).

**Interfaces:**
- `alloc(bytes, line)`: picks a class per P3, takes the head of that class's free list if there is one (zeroing the payload, P4), and otherwise bumps a fresh block of the class size. A large request searches `FreeLarge` first fit, then bumps.
- `free(block)`: a leaf routine with no calls. It reads the size from the header, sets the count to 0, and pushes the block onto its class list or onto `FreeLarge`. Nothing calls it yet outside tests.

- [ ] **Step 1: failing tests**
  - `a_freed_block_is_reused_by_its_class`: alloc 24, free it, alloc 20; the same address comes back, zeroed.
  - `classes_do_not_mix`: a freed 16-byte block is not reused for 100 bytes.
  - `a_large_block_is_reused_first_fit`: free a 10 000-byte block, then alloc 9 000 bytes and get it back.
  - `a_reused_block_is_zeroed`.
  - `free_never_calls_anything`: checked through the guard's call graph.
  - The allocator tests at S§7.2 keep passing, with sizes re-pinned to classes.
- [ ] **Step 2-5.** Commit `Reuse freed blocks through size classes`.

**Fail-proof:** a `free` that pushes onto the wrong class passes the reuse test with one size. `classes_do_not_mix` and a test for each class boundary (8 B, 4088 B and 4089 B payloads) catch it.
**Estimate:** ~180 lines. Split: 2a (globals and `free`), 2b (`alloc` reuse and tests).

### Task 3: The runtime frees what it abandons (`m8b/t03-runtime-frees`)

**Files:** `src/runtime/lists.rs` (`list_push`), `src/runtime/text.rs` (`grow_text`), `src/runtime/{csv_read,csv_header,csv_write,file_read,pretend,save}.rs`.

**Interfaces:**
- `list_push` frees the old items block after it copies the words into the new one (P5).
- `grow_text` frees the old block.
- The CSV reader, the CSV writer, `file_bytes` and `pretend_save` free each internal block when they are done with it (S§2, "runtime-internal"). A cell text that ends up in a table row is not freed: it becomes the row's.

- [ ] **Step 1: failing tests** (heap tests that count live blocks with a test helper `Heap::live_blocks()`, which walks the pieces):
  - `growing_a_list_keeps_one_items_block`
  - `growing_a_text_keeps_one_block`
  - `reading_a_table_leaves_only_its_rows`
  - `saving_a_table_leaves_nothing_behind`
- [ ] **Step 2-5.** Commit `Free the blocks the runtime abandons`.

**Fail-proof:** freeing a cell text that a row still holds passes the live-count test but makes the next allocation overwrite a row. The test then reads the table back and compares every cell.
**Estimate:** ~170 lines. Split if needed: 3a (`list_push`, `grow_text`), 3b (CSV and files).

### Task 4: `retain` and `release` (`m8b/t04-counts`) - risky

**Files:** `src/runtime/count.rs` (new), `src/runtime/mod.rs`, `src/ir/mod.rs` (global `ReleaseWork`, 8 bytes), `src/runtime/work.rs` (the guard asserts the new routines exist and are off every cycle).

**Interfaces:**
- `retain(value)`: if the value is 0 or its count is `IMMORTAL`, do nothing; otherwise add one to the count. It is a leaf.
- `release(value, desc, line)`: a work-list routine in the pattern of `show_value` (M8a R25, R26, R30, R34). It has its own `ReleaseWork` global, reset per call, with scalars handled inline and one resume entry per container. For each block it pops, it does nothing if the value is 0 or immortal, and otherwise decrements. At 0 it releases the children by descriptor and then frees the block:
  - text: no children;
  - box (`Maybe` of number or truth): no children;
  - record: each field by its field descriptor;
  - list: each item, then the items block, then the header.
- `release` never calls itself and never calls `alloc` except through its work list's `list_push`.

- [ ] **Step 1: failing tests**
  - `retain_then_release_keeps_the_block`
  - `release_to_zero_frees_a_record_and_its_texts`
  - `a_shared_child_survives_its_parent`: a text held by two records.
  - `releasing_a_deep_chain_does_not_recurse`: a 100 000-deep `Cell` chain is freed and the heap's live count returns to its start.
  - `release_of_nothing_and_of_a_constant_do_nothing`
  - `a_wide_list_releases_in_bounded_work`: a list of 10 000 records leaves the work list's capacity at its first size.
  - `no_runtime_routine_recurses` passes with `retain` and `release` asserted present.
- [ ] **Step 2-5.** Commit `Count references and free at zero`.

**Fail-proof:** a release that frees a list's header but not its items block passes the record tests. `release_to_zero_frees_…` also checks the live block count. A release that recurses is caught by the guard.
**Estimate:** ~200 lines. Split: 4a (`retain`, `ReleaseWork`, records and texts), 4b (lists, `Maybe`, deep and wide tests).

### Task 5: The leak check in `irsim` (`m8b/t05-heap-check`)

**Files:** `src/irsim/heap.rs` (new), `src/irsim/{mod,system,machine}.rs`.

**Interfaces:**
- `irsim` records the address each `Call alloc` returns and each `Call free` argument (P12).
- `fn heap_check(&Machine, &Module) -> Result<(), String>`: walks the roots by descriptor, compares against the live set, and returns the P12 message on a mismatch.
- `Outcome` gains `heap: Option<String>`, which is `None` when the check is off or passes.
- `pub fn run_checked(...)` turns the check on. Plain `run` leaves it off until Task 10.

- [ ] **Step 1: failing tests**
  - `a_program_that_frees_everything_passes`: hand-built IR.
  - `a_leaked_block_is_reported`: exactly `heap check: 1 blocks leaked, 0 freed while still held`.
  - `a_block_freed_twice_is_reported`
  - `table_rows_are_roots`
  - `a_failing_run_is_not_checked`
  - `each_test_child_is_checked`
- [ ] **Step 2-5.** Commit `Check for leaks when an irsim run ends`.

**Fail-proof:** a check that only counts blocks, without comparing sets, passes when one leak and one double free cancel out. `a_block_freed_twice_is_reported` together with a leak in the same program catches it.
**Estimate:** ~180 lines.

### Task 6: Owned and borrowed values in lowering (`m8b/t06-ownership`) - risky

**Files:** `src/lower/copy.rs` (`is_fresh` and `copy_unless_fresh` become `ownership(e)` and `own(e)`), `src/lower/{stmt,record,list}.rs`.

**Interfaces:**
- `enum Ownership { Owned, Borrowed, Scalar }`
- `fn ownership(&self, e: &Expr) -> Ownership`, per P6. `Scalar` covers number and truth, which are not boxed.
- `fn own(&mut self, e: &Expr) -> Result<(), Diagnostic>`: lowers `e` and retains it if it is borrowed. The result is in `a`.
- These stores take an owned value through `own`: `set name to e` (releasing the old value per P7), record build fields, list build items and `append`.
- Until Task 11, a borrowed record or list is still copied with `copy_value` when stored. The copy is owned, so the M8a behaviour is kept and nothing is shared yet. A borrowed text or box is retained instead. Task 11 switches records and lists to retain as well, once copy-on-change is in place.

- [ ] **Step 1: failing tests** (through `irsim::run_checked`, which may still report leaks until Task 9; these tests assert output and counts, not the heap check):
  - `a_stored_text_is_retained_not_copied`: `set t to s` leaves one text block with count 2.
  - `a_record_build_owns_a_copy_of_a_borrowed_list`: a change to the source afterwards leaves the record's list unchanged.
  - `overwriting_a_variable_releases_the_old_value`: live blocks drop.
  - `set_x_to_x_is_safe`
- [ ] **Step 2-5.** Commit `Store owned values and share borrowed ones`.

**Fail-proof:** retaining a borrowed list in Task 6, before copy-on-change exists, lets a later change show through the other name. `a_record_build_owns_a_copy_of_a_borrowed_list` catches it.
**Estimate:** ~200 lines. Split: 6a (`ownership`, `own`, `set name`), 6b (builds and append).

### Task 7: Overwrites through paths, tables and `ask` (`m8b/t07-overwrites`)

**Files:** `src/lower/{path,stmt,table}.rs`.

**Interfaces:**
- `set_path` releases the overwritten value (P7). The verbs release the old box of a `number or nothing` target after storing the new one (M8a R15).
- `load` and `clear` release the table's old list.
- `ask into` releases the old text.

- [ ] **Step 1: failing tests**
  - `setting_a_field_releases_its_old_record`
  - `a_verb_on_a_boxed_number_releases_the_old_box`
  - `loading_a_table_twice_frees_the_first_rows`
  - `asking_twice_frees_the_first_answer`
- [ ] **Step 2-5.** Commit `Release what a change overwrites`.

**Estimate:** ~120 lines.

### Task 8: Temporaries (`m8b/t08-temporaries`)

**Files:** `src/lower/{expr,cond,list,stmt,trace}.rs`.

**Interfaces:**
- An owned value that is shown, compared, indexed, used as an operand, passed as an argument, or discarded by `run` is released after its last use (P6, P8).
- The release runs after the routine that reads it returns. In a trace build, the event that reads a value releases it after the event closes, not before (S§8 item 15).

- [ ] **Step 1: failing tests**
  - `showing_a_built_list_frees_it`
  - `comparing_two_call_results_frees_both`
  - `an_argument_built_for_a_call_is_freed_after_it`
  - `a_discarded_result_is_freed`
  - `as_text_in_a_show_is_freed`
  - `a_traced_show_still_writes_the_value`
- [ ] **Step 2-5.** Commit `Release temporaries after their last use`.

**Fail-proof:** releasing an argument before the call returns passes the leak tests but frees a value the callee is reading. `an_argument_built_for_a_call_is_freed_after_it` shows the value from inside the callee after the callee builds another value of the same size.
**Estimate:** ~180 lines.

### Task 9: Returns and teardown (`m8b/t09-teardown`) - risky

**Files:** `src/lower/{stmt,mod,fail,test,table,list}.rs`.

**Interfaces:**
- `fn teardown(&mut self) -> Result<(), Diagnostic>`: releases every heap-typed variable slot and every owned hidden temp live at that point (P8, P11). It emits nothing for a feature with none.
- `give e`: `own(e)`, store it in a hidden slot, teardown, load it back, `Return`.
- Every other `Return` site (S§4) runs teardown first.

- [ ] **Step 1: failing tests** (now with `run_checked` passing the heap check):
  - `a_feature_frees_its_locals`
  - `give_hands_over_its_value`
  - `give_of_an_input_retains_it`
  - `give_inside_a_loop_frees_the_walked_copy`
  - `the_search_tree_runs_clean`: the §17 tree program passes the heap check.
  - `a_test_body_frees_its_locals`
- [ ] **Step 2-5.** Commit `Tear down every frame before it returns`.

**Fail-proof:** a teardown that also releases inputs passes the local tests but frees the caller's value. `give_of_an_input_retains_it` shows the input in the caller afterwards.
**Estimate:** ~170 lines.

### Task 10: Every `irsim` run is leak-checked (`m8b/t10-check-everything`)

**Files:** `src/irsim/{mod,cases}.rs`, `tests/spec_examples.rs` if it runs through `irsim`, and any lowering fix the sweep finds.

**Interfaces:**
- `irsim::run` and every `irsim` sweep (run, test and trace cases, and the spec examples) run with the heap check on.
- A sweep failure names the case and the P12 message.

- [ ] **Step 1.** Turn the check on and run the sweeps. Every leak or double free it finds is a bug in Tasks 6 to 9: fix it here with a focused test, or split it into `t10b…` if it is large.
- [ ] **Step 2.** Add `the_heap_check_is_on_in_every_sweep`: a case that leaks on purpose, run in a test, makes the sweep fail.
- [ ] **Step 3-4.** Commit `Leak-check every irsim run`.

**Fail-proof:** a sweep that turns the check on but ignores `Outcome.heap` passes everything. `the_heap_check_is_on_in_every_sweep` catches it.
**Estimate:** ~60 lines plus fixes.

### Task 11: Copy-on-change (`m8b/t11-copy-on-change`) - risky

**Files:** `src/runtime/count.rs` (`unique`), `src/lower/{path,stmt,list}.rs`.

**Interfaces:**
- `unique(slot_address, desc, line) -> block` per P10. It is not a work-list routine: one level only, with children retained.
- `place`, when called for a change, calls `unique` on each slot it steps through, before loading it (S§5.1). Reads never do.
- `append` calls `unique` on its list. That covers the `Var` branch, the table list and a path.
- Stores of a borrowed record or list retain it instead of calling `copy_value` (Task 6's interim copy goes).

- [ ] **Step 1: failing tests**
  - `set_b_to_a_shares_until_a_change`: `set b to a` allocates nothing; `set item 1 of b to 0`, then `show a` prints `a` unchanged.
  - `a_change_copies_only_the_path`: share a 3-deep record with `set b to a`, change one leaf of `b`, then check `a` is unchanged and that the untouched siblings are the same blocks, by address and count.
  - `a_change_to_an_unshared_value_copies_nothing`: no allocation.
  - `append_to_a_shared_list_copies_it_once`
  - `a_change_through_a_table_row`
  - `set_c_to_next_of_c_walks_without_copying`: the linked-list walk allocates nothing after the build.
  - Every M8a case passes byte for byte, under the heap check.
- [ ] **Step 2-5.** Commit `Copy only what a change touches`.

**Fail-proof:** a `unique` that copies but forgets to retain the children passes the output tests. The heap check reports `freed while still held` when the original is released. `a_change_copies_only_the_path` also checks counts.
**Estimate:** ~200 lines. Split: 11a (`unique` and its tests), 11b (`place` and `append`, remove the interim copy).

### Task 12: Loops (`m8b/t12-loops`) - risky

**Files:** `src/lower/{list,copy,count}.rs`, with a helper that finds change statements in a body.

**Interfaces:**
- `fn body_changes(stmts: &[Stmt]) -> bool`: true when any statement in the body, nested blocks included, is a change with a path target (P11).
- Before the walk, if `body_changes`, the walked path is made unique, list included (`unique` on each step and on the list).
- The loop variable lowers to the slot address of item `at` of the walked list, re-derived at each use (P11). `walked_list`'s copy of an unrooted list becomes an owned hidden temp, released at exit, at `stop` and in teardown.

- [ ] **Step 1: failing tests**
  - `changing_items_of_a_shared_list_in_a_loop`: `set b to a`, `for each r in b` / `add 1 to qty of r`, `show a`, `show b`.
  - `a_change_by_another_route_during_a_walk_is_seen`: the M8a semantics of walking `es` while setting `amount of item 1 of es`, with `es` shared before the loop.
  - `sharing_inside_the_loop_then_changing`: `set k to es` inside the body, then a change through the loop variable; `k` keeps the old values.
  - `walking_a_call_result_frees_it`
  - `stop_and_give_inside_a_walk_free_the_temp`
- [ ] **Step 2-5.** Commit `Make walked lists unique and re-derive the loop variable`.

**Fail-proof:** a loop that keeps the slot address across statements passes the first two tests. `sharing_inside_the_loop_then_changing` catches it, because a `unique` in the body moves the list and the stale address then changes `k`'s copy.
**Estimate:** ~190 lines. Split: 12a (`body_changes` and unique before the walk), 12b (the re-derived loop variable and the temp releases).

### Task 13: Retire `copy_value` (`m8b/t13-retire-copy`)

**Files:** `src/runtime/{copy,copy_tests,mod,work}.rs`, `src/ir/mod.rs` (the `CopyWork` global), `src/irsim/memory.rs`, `src/target/x86_64/program.rs`, the global-layout tests, and the explain goldens that named `copy_value`.

**Interfaces:**
- `copy_value`, its tests and `CopyWork` are removed. Nothing calls them after Task 11.
- The guard's assertion list drops `copy_value` and adds `release`.

- [ ] **Steps:** delete, re-bless the explain goldens that change, read each diff, run the gate. Commit `Retire copy_value`.

**Estimate:** ~200 lines, mostly deletions. Split if the goldens push it over the limit.

### Task 14: Memory cases (`m8b/t14-memory-cases`)

**Files:** `tests/run/memory_*.{gloss,out,ulimit}`, `tests/explain_cases/memory_counts.{gloss,out}`, the sweep floors.

**Interfaces:**
- Run cases with a `.ulimit` of 262144 KiB:
  - `memory_rebuild`: 200 000 times, build a 1 000-item list and drop it. Prints its last item.
  - `memory_share`: a 10 000-item list shared with `set b to a` 100 000 times. Prints a count.
  - `memory_tree`: insert and rebuild a search tree 50 000 times. Prints the in-order walk once.
  - `memory_walk`: walk a 20 000-cell linked list with `set c to next of c` 50 times.
- Each case's program also runs as an `irsim` unit test with its loop counts divided by 100 and the heap check on (`irsim` skips `.ulimit` cases, S§7.4).
- The controller runs each case once on `main` @ 9f95a30a with its `.ulimit` and records in the ledger that it fails with `failure 10: out of memory` there (D76).
- An explain case `memory_counts` shows `retain`, `release` and teardown around a `set` and a `give`. Its golden is read by eye.
- `MIN_CASES` rises by 4 and `MIN_EXPLAIN_CASES` by 1.

- [ ] **Steps:** add the cases with hand-written `.out` files, raise the floors, run the gate. Commit `Add memory-limit and counting cases`.

**Fail-proof:** a case whose limit is too generous passes on M8a too. The controller's run on `main` is the check.
**Estimate:** ~120 lines.

### Task 15: Docs (`m8b/t15-docs`)

**Files:** `spec/v0.md` (§17 and §4 only if a sentence still says copies are eager or memory is never freed), `README.md` if it says the same.

- [ ] **Steps:** state that values are shared until a change and freed when unused, with no change a program can see. Commit `Describe shared, counted memory`.

**Estimate:** ~30 lines.

---

## After the last task

- **Wave.** The deferred minors are fixed in one dispatch.
- **Final review:** `opus`, over the whole milestone diff against D73 to D76, P1 to P12 and spec §4. Then one fix dispatch and a scoped `sonnet` re-review.
- **As built.** The controller writes the design spec's "Milestone 8b" As-built entry and sets the status line to "built (milestones 1 to 8)".
