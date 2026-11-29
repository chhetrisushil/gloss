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

