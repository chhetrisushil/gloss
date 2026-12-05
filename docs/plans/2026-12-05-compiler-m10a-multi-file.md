# Gloss compiler M10a: programs in several files (the language, build, test, format, explain) - implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking. Ledger: `.superpowers/sdd/2026-12-05-compiler-m10a-multi-file/progress.md`.

**Goal:** A Gloss program may be split across files. Its parts are:
- `use "PATH"` lines at the top of a file;
- `NAME of PATH` references to another file's features, records and tables;
- a check of every file together;
- one executable from `gloss build MAIN`;
- every file's tests from `gloss test MAIN`;
- one listing from `gloss explain MAIN`;
- `gloss format FILE` for any one file.

Until M10b, `gloss trace`, `gloss flowchart` and `gloss step` refuse a program with a `use` line. Every single-file program's output is unchanged, byte for byte.

**Architecture:**
- **Loader (`src/program/`, D87, D89, D93).** It reads the main file's text, then each `use` in order, each file once, through a `Folder` trait. `StdFolder` is the disk, with the spelling and link rules; `MemFolder` is an in-memory folder for unit tests. Each file is lexed and parsed alone, but all files share one expression-id counter, so `TypeInfo`'s tables stay valid across files.
- **Keys (D86).** Every top-level item has a key: its name in the main file, and `PATH/NAME` in any other file (`reports.gloss/print_report`). No name contains `/`, and every path ends in `.gloss`, so a key is never ambiguous.
  - The checker, the types, `TypeInfo` and lowering work on keys where they now work on bare names.
  - A key is never shown to a reader. `program::shown(key, here)` turns it back into `NAME` (same file) or `NAME of PATH`.
  - Because the main file's keys are its bare names, single-file programs see no change at all.
- **References (D88).** The parser keeps `of PATH` as `Option<String>` on the reference. The checker resolves it in the current file's context: a reference with no file means the current file; one with a file requires a `use` of that path in the current file.
- **Messages (D91).** `Diagnostic` gains the file. Rendering puts `PATH ` before `line N:` for any file but the main one, and sorting puts files in load order.
- **Run-time failures (D91).** A failure's line constant carries the file in its upper bits: `(file_index << 20) | line`. The main file is index 0, so every single-file constant, and every instruction that pushes one, is unchanged. Only the runtime's `fail_begin` learns to print `PATH ` from a table when the upper bits are set.
- **Commands (D92).** `cli` reads the main file, builds a `StdFolder` on its folder and calls `check_files`. `check_program(text)` keeps its signature and checks with an empty folder.

**Tech stack:** Rust 2024, `rust-version = "1.87"` (no let chains, no newer std APIs), std only, no crates.

**Spec:** `docs/specs/2026-11-22-compiler-design.md` is binding:
- D85 to D96;
- section 4.14;
- the As-built entries of the milestones before.

The language is `spec/v0.md`: §16 (programs in several files), Appendix A (grammar), §8 (tables and permissions) and §11 (commands). Conflicts about the language resolve against the language spec as this plan changes it (task 21). Conflicts about the implementation resolve against the design spec. Where the design is silent, this plan decides and records the choice as a ruling (P1 to P20). The controller may overrule a ruling by writing a ledger entry.

**How to read the tasks.**
- **Binding:** the rulings, exact strings, the tests named in each task with their assertions, and the types and signatures in each **Interfaces** block.
- **Guidance:** hook points (`file:line` at `main` cfcb5257; find the named function when lines drift) and sketches.
- A test may change only if it contradicts the language spec or the design spec. Record each such change in the ledger.

## Global constraints

- [D1] Rust 2024, `rust-version = "1.87"`. [D3] No dependencies. [D4] One crate. `#![deny(unsafe_code)]` stays; no new `unsafe`.
- [D18, D19] Lowering, the IR and the runtime never name an x86 instruction, register or system-call number.
- [D91] **Nothing old changes.** Every existing golden and expected output (`tests/**/*.out`, `.err`, `.trace`, `.steps`, `.svg`, `tests/term_*`, `examples/*.out`, `examples/*.svg`) is byte-for-byte unchanged at the end of every task. A reviewer rejects any diff that touches one. The only exceptions are new files and the spec guard counts that task 21 updates.
- [D85] M10a does not change `gloss trace`, `gloss flowchart` or `gloss step` except to add the refusal of P18.
- [D93] At most 1000 files in a program.
- Problem strings never end with a period. A user-facing message is quoted exactly as in this plan.
- **Resources.** Cargo always runs with `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2`: one cargo at a time, in the foreground, never in the background. Nothing runs `rm` in any form. No heredocs or commands that read standard input in scripts. `ls` is aliased, so use `command ls`.
- **Branches and PRs.** Each task's work is made on its own branch, `m10a/tNN-short-name`, cut from the previous task's last branch. A branch has at most 200 changed lines and 10 files; when a task would exceed that, split it into `tNNa`, `tNNb` and so on, and never trim tests. Commits end with the session's attribution lines. The milestone lands as draft PRs of at most 100 commits each, rebase-merged.
- **Verify, per task:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --lib`, and the integration targets the task names. The full `cargo test` runs at the end of tasks 13, 18 and 21, then `orb stop`.

## Plan rulings (binding)

- **P1 Keys.** `pub fn key(path: Option<&str>, name: &str) -> String` in `src/program/mod.rs` returns `name` for `None`, which is the main file, and `format!("{path}/{name}")` otherwise.
  - Feature, record and table keys all use it.
  - `TypeInfo.features`, the result map of `infer_results`, `Ty::Record(String)` and `Ty::Table { table, record }` hold keys.
  - `shown(key: &str, here: Option<&str>) -> String` gives `NAME` when the key's path equals `here` (both `None` for the main file), and `NAME of PATH` otherwise.
  - Every message that names a record, a table or a feature, or prints a type, goes through `shown`.
  - Reason: string keys keep the checker's maps and the 30-odd scans by name in one shape. Unprefixed main-file keys keep every single-file output as it is.
- **P2 Units.**
  ```rust
  pub struct Unit { pub path: Option<String>, pub src: Source, pub program: Program }
  ```
  `path` is `None` for the main file and the `use` path as written for the others.
  ```rust
  pub struct Loaded { pub units: Vec<Unit> }
  ```
  `units[0]` is the main file, and the rest follow in load order: breadth-first over `use` lines, each file once.
- **P3 One id counter.** `Parser::new(toks, src)` keeps starting at 0. A new `Parser::starting_at(toks, src, first_id: u32)` is added, and `parse_from(toks, src, first_id) -> Result<(Program, u32), Diagnostic>` returns the next free id. The loader threads the counter through each file in load order, so `ExprId`s are unique across the program.
- **P4 The `FILE` token (D88).** In `scan_line`, before the number and word branches, a candidate is the longest run of `[A-Za-z0-9_-]` and `/` starting here.
  - It is a `Tok::File(run)` when it ends in `.gloss` and the character after it is a space, a comma or the end of the line.
  - Its parts, split on `/`, must each be non-empty `[A-Za-z0-9_-]+`, and the last part must have a stem before `.gloss`. When they aren't, it is an error at that line: `PATH is not a file name; a file is written as parts of letters, digits, _ and - joined by /, ending in .gloss`.
  - Otherwise, when the run doesn't end in `.gloss` that way, lexing goes on exactly as now.
  - The candidate scan itself reads `.` only inside the final `.gloss`, so `amount.5` and `x/y` lex as before.
- **P5 `use` is a keyword.** `Kw::Use => "use"` is added; `Kw::ALL` grows by one, and spec line 63's keyword list gains `use` (the guard `keyword_list_matches_language_spec` must pass). Before the task, the implementer greps every `.gloss` under `tests/` and `examples/`, and the spec's fences, for `use` as a name. Any hit stops the task and goes to the controller.
- **P6 AST.**
  - `Program` gains `pub uses: Vec<UseDecl>`, with `pub struct UseDecl { pub line: Line, pub path: String }`.
  - References gain `file: Option<String>`:
    - `StmtKind::Run { feature, file, inputs }`;
    - `ExprKind::Call { feature, file, inputs }`;
    - `ExprKind::BuildRecord { record, file, fields }`;
    - `ItemType::Record(String, Option<String>)`;
    - `TableDecl { .., record_file: Option<String> }`;
    - `StmtKind::Load(String, Option<String>)`, and the same for `Save` and `Clear`.
  - `ExprKind::InFile { name, file: String }` is a bare `NAME of FILE`: a table, or a feature with no inputs.
  - `Target::InFile { name, file: String }` is a table named in another file (`append x to expenses of data.gloss`).
  - Reason: a file is `Some` only where the reader wrote one; the checker decides what it means.
- **P7 Grammar placement.** `use` lines must come after any leading notes and before every record, table, feature and test.
  - A `use` after a non-note item is the error `use lines come before records, tables, features and tests`.
  - A `use` with no quoted path is the error `use needs a file in quotes, as in use "reports.gloss"`.
  - `of FILE` binds only directly after the names listed in P6. In `fact` (`NAME of fact`) and `parse_target` (`NAME of target`), a `Tok::File` after `of` makes it an `InFile`, never a field read.
- **P8 Path rules on the `use` text (D87).** `program::path::check(text) -> Result<(), String>`, in this order:
  1. empty, or a leading `/`: `"P" leaves the program's folder; a use names a file in the program's folder or below it`;
  2. any `..` part: the same message;
  3. any `.` part, an empty part, a character outside `[A-Za-z0-9_-]` in a part, or a last part that doesn't end in `.gloss` with a non-empty stem: `"P" is not a program file; a use names parts of letters, digits, _ and - joined by /, ending in .gloss`.

  `P` is the text as written, with control and format characters spelled `\u{XXXX}` as in other messages.
- **P9 Folder (D87).**
  ```rust
  pub enum FolderError { Missing, Spelling(String), Leaves, Unreadable(String) }
  pub trait Folder { fn read(&self, path: &str) -> Result<String, FolderError>; }
  ```
  - `StdFolder { root: PathBuf }`. For each part from the root: list the directory, and look for the exact name, then a case-insensitive match. No match gives `Missing`. Only a case-insensitive match gives `Spelling(actual path so far)`.
  - If a part is a symbolic link, canonicalise it. When the result is not under the canonicalised root, that is `Leaves`; a link that stays inside is followed.
  - The read itself failing, or bytes that aren't UTF-8, gives `Unreadable(reason)`.
  - `MemFolder { files: BTreeMap<String, String> }` matches exactly or case-insensitively in the same way, never `Leaves`.

  The messages, at the `use` line:
  - `Missing`: `"P" not found in the program's folder`;
  - `Spelling(a)`: `"P" is spelled "A" in the program's folder; write it exactly as the file is named`;
  - `Leaves`: `"P" is a link to a file outside the program's folder`;
  - `Unreadable(r)`: `"P" cannot be read: R`.
- **P10 Loader rules (D87, D89, D93).** For each file, in load order:
  - a `use` of the file's own path: `a file cannot use itself`. The main file's own path is its file name, so `use "main.gloss"` inside `main.gloss` is caught too.
  - the same path used twice in one file: `"P" is already used on line L`.
  - the 1001st distinct file: `this program has more than 1000 files`, at the `use` line that reached it. Loading stops there.
  - a file of the program, other than a single-file program's main file, with more than 1 048 575 lines: `this file has more than 1048575 lines, too many for a program in several files`, as a file-level message with no line, attributed to that file.

  Each file's lex or parse error is reported, and loading goes on with the other files; the program does not check when any file has an error.
- **P11 Resolution (D88).** In file `F`:
  - A reference with no file looks in `F`.
  - A reference `of P` checks the following, in order:
    1. `P` is `F`'s own path (for the main file, its file name): `P is this file; leave out "of P"`;
    2. `F` has no `use "P"`: `P is not used by this file; add use "P" at the top`;
    3. the item is missing in `P`: `There is no feature named N in P`, `There is no record named N in P` or `There is no table named N in P`, each with the usual `similar::nearest` suggestion over that file's names;
    4. otherwise it resolves to `key(Some(P), N)`.

  `use` doesn't carry through. A `use` whose path no reference in the file names is the warning `"P" is used but nothing from it is named`.
- **P12 Names per file (D88).** `program_names` runs per file with its existing messages; uniqueness is within a file. When one message names an item in another file, the line is written `PATH line N` instead of `line N`.
- **P13 Tables (D90).** Each table is one slot, keyed by `key(file, name)`, in load order and then declaration order. Duplicate CSV paths and case-only differences are checked across the whole program, with the existing messages; the other table is named with `shown` and its line written as in P12. `permissions::list` marks a table read-and-replace by key. The list is every table in slot order, so a single-file list is unchanged. `executable_clashes` checks every file's tables.
- **P14 `feature start` (D90).** In any file but the main one: `feature start belongs in the main file`, at its line. The main-file rule ("This program has no feature start …") is unchanged.
- **P15 Messages (D91).**
  - `Diagnostic` gains `pub file: Option<(u32, String)>`: the unit index and path, `None` for the main file.
  - `render` puts `PATH ` before `line N: …` when the file is `Some`. A file-level message with no line becomes `PATH: PROBLEM`.
  - `diag::sort` orders by unit index first (main file first), then by the existing key.
  - `Diagnostic::error(src, line, problem)` stays. The checker uses `ctx.error(line, problem)` and `ctx.warning(...)`, which take the current unit's `Source` and set `file`.
- **P16 Run-time failure lines (D91).**
  - In a unit other than the main one, a failure's line constant is `(index << 20) | line`.
  - The runtime's `fail_begin` prints `PATH line N: failure K: ` when `line >> 20` is not zero: it reads entry `index - 1` of a new read-only table `file_names` (one text per unit after the main one), writes it and a space, then `line & 0xFFFFF`.
  - A single-file program's `file_names` table is empty. Its failure constants, and every instruction of its features, are unchanged.
  - The test checks that every existing explain golden is unchanged; this is the proof.
- **P17 Routines and listings (D92).**
  - A feature routine is `f_{key}`: `f_print_report` in the main file and `f_reports.gloss/print_report` elsewhere. `f_start` stays.
  - Explain:
    - a feature header outside the main file is `feature NAME of PATH (line N)`;
    - a line header is `PATH line N: …`;
    - a failure comment is `failure K, PATH line N`.
  - `FunctionNotes` gains `file: Option<String>`.
- **P18 Refusal until M10b (D85).** When the loaded program has more than one unit, `gloss trace`, `gloss flowchart` and both `gloss step` views print `gloss COMMAND does not handle programs in several files yet` and exit 3. `COMMAND` is `trace`, `flowchart` or `step`. This happens after the program checks and before anything else is read or written.
- **P19 Tests (D92).**
  - One test executable holds every unit's tests, in load order and declaration order.
  - Before the first test of each unit after the main one, the driver prints a blank line, then the unit's path and `:` on a line of its own (`reports.gloss:`).
  - The summary and the status cover all the tests. `No tests in NAME` is printed only when no unit has a test.
  - A test's failure line follows P16.
- **P20 Format (D92).** `gloss format FILE` parses one file and prints it: `use` lines first, one per line, as written, with a blank line after them when anything follows. `of PATH` is printed as written. It never opens another file. `format::verified` and `shape` cover the new forms.

## File structure

| Path | Responsibility |
|---|---|
| `src/program/mod.rs` (new) | `key`, `shown`, `Unit`, `Loaded`, `load` |
| `src/program/path.rs` (new) | the `use` path text rules (P8) |
| `src/program/folder.rs` (new) | `Folder`, `FolderError`, `StdFolder`, `MemFolder` (P9) |
| `src/lexer/token.rs`, `src/lexer/scan.rs` | `Kw::Use`, `Tok::File`, the `FILE` scan (P4, P5) |
| `src/ast/*`, `src/parser/*`, `src/format/*` | `UseDecl`, the `file` fields, parsing and printing (P6, P7, P20) |
| `src/diag.rs` | the file on a diagnostic, rendering and sorting (P15) |
| `src/check/*` | a context over units, resolution, per-file names, keyed types (P1, P11 to P14) |
| `src/permissions.rs`, `src/cli.rs` | keyed permissions, every file's CSV clashes, the loader in commands, the refusal (P13, P18) |
| `src/lower/*`, `src/runtime/output.rs`, `src/runtime/mod.rs` | keyed routines and tables, packed failure lines, `file_names` (P16, P17) |
| `src/lower/test.rs` | per-unit test headings (P19) |
| `src/explain/mod.rs`, `src/lower/notes.rs` | headers with files (P17) |
| `src/lib.rs` | `check_files`, and `Checked` over `Loaded` |
| `tests/multi_cases.rs` (new), `tests/multi_cases/NAME/` (new) | cases as folders |
| `src/irsim/multi_cases.rs` (new) | the same cases under `irsim` |
| `examples/expenses_split/` (new), `tests/examples.rs` | the example, and a harness that skips folders |
| `spec/v0.md`, `README.md`, `tests/spec_examples.rs` | the language, the docs and the guard |

## Tasks

Each task lists its review model. **Risky** tasks get the top tier for their first review.

---

### Task 1: the `FILE` token and the `use` keyword

**Files:** modify `src/lexer/token.rs`, `src/lexer/scan.rs` and `spec/v0.md` (line 63, the keyword list only).

**Interfaces:**
- Produces:
  - `Kw::Use`;
  - `Tok::File(String)`, whose `Display` is the path itself;
  - the P4 scanning rule.

- [ ] **Step 1: Run the P5 grep.** Find `use` used as a name in any `.gloss` file or spec fence. Stop and report if there is a hit.
- [ ] **Step 2: Write the failing tests** in `scan.rs`'s test module:
  - `a_path_ending_in_gloss_is_one_file_token`: `run x of reports.gloss` gives `[Kw(Run), Name("x"), Kw(Of), File("reports.gloss")]`. Also `billing/reports.gloss` and `a-b_2.gloss`.
  - `a_file_token_ends_at_a_comma_or_the_line_end`: `show a of r.gloss, 2` gives `..File("r.gloss"), Sym(Comma), Number(2)`.
  - `division_and_numbers_lex_as_before`: `x/y`, `a / b`, `1.5`, `12.25` and `amount of e` give the same tokens as at `main`.
  - `a_bad_file_name_is_an_error`: `of a//b.gloss` and `of /x.gloss` give the P4 message. `of .gloss` lexes as now, an error at `.`.
  - `use_is_a_keyword`: `use` gives `Kw(Use)`, and `set use to 1` fails with the existing reserved-word message.
- [ ] **Step 3:** Run `cargo test --lib lexer` and see the new tests fail.
- [ ] **Step 4:** Implement P4 and P5. Add `use` to spec line 63.
- [ ] **Step 5:** Run `cargo test --lib`; the keyword guard passes.
- [ ] **Step 6:** Commit.

**Fail-proof.** A scanner that took every `/` as part of a path would pass the path tests but break `x/y`, which `division_and_numbers_lex_as_before` catches. A scanner that accepted `a//b.gloss` is caught by the error test.
**Review:** sonnet.

---

### Task 2: a diagnostic knows its file

**Files:** modify `src/diag.rs`, and the struct literal in `src/lexer/layout.rs:144`.

**Interfaces:**
- Produces:
  - `Diagnostic.file: Option<(u32, String)>`;
  - `Diagnostic::in_file(self, index: u32, path: &str) -> Diagnostic`;
  - `render` with the P15 prefix;
  - `sort` by unit, then the existing key.

- [ ] **Step 1: Write the failing tests:**
  - `a_message_about_another_file_starts_with_its_path`: `Diagnostic::error(&src, 4, "x").in_file(1, "reports.gloss").render()` starts with `reports.gloss line 4: `. The rest of the text equals the main-file render's text after `line 4: `.
  - `a_file_level_message_names_the_file`: `Diagnostic::program("p").in_file(2, "a/b.gloss").render()` is `a/b.gloss: p` plus the existing ending.
  - `sorting_puts_files_in_load_order`: diagnostics for units 2, 0 and 1 sort as 0, 1, 2; within a unit, the existing order holds.
  - `a_main_file_message_is_unchanged`: the existing render tests pass untouched.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib`. Commit.

**Fail-proof.** A prefix added to main-file messages fails every existing golden; `a_main_file_message_is_unchanged` and the full suite catch it.
**Review:** sonnet.

---

### Task 3: `use` lines in the tree, the parser and the formatter

**Files:**
- modify `src/ast/program.rs`, `src/parser/top.rs`, `src/ast/sexpr.rs` (or wherever the program's s-expression is printed), `src/format/mod.rs`;
- `src/check/names.rs`, for the interim rule.

**Interfaces:**
- Produces:
  - `UseDecl`;
  - `Program.uses`;
  - parsing of P7;
  - formatting of P20 for `use` lines;
  - **an interim check:** any `use` gives `programs in several files are not built yet` at its line. Task 8 removes it, and that removal is recorded in the ledger.

- [ ] **Step 1: Write the failing tests:**
  - `use_lines_parse_in_order`: `use "a.gloss"` then `use "b/c.gloss"` gives `uses` with paths `a.gloss` and `b/c.gloss` at lines 1 and 2.
  - `notes_may_come_before_use_lines`: a note then a `use` parses.
  - `a_use_after_a_feature_is_an_error`: gives P7's first message.
  - `a_use_without_quotes_is_an_error`: `use reports.gloss` gives P7's second message.
  - `format_keeps_use_lines_first_with_one_blank_line_after`: the formatted text has the `use` lines, one blank line, then the items. Running format again changes nothing.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib` and `cargo test --test format_generated`. Commit.

**Fail-proof.** A parser that accepted `use` anywhere passes the first test but fails `a_use_after_a_feature_is_an_error`.
**Review:** sonnet.

---

### Task 4: `of FILE` after features and records

**Files:** modify `src/ast/mod.rs`, `src/ast/stmt.rs`, `src/parser/value.rs`, `src/parser/expr.rs`, `src/parser/stmt.rs`, `src/parser/top.rs`, `src/ast/print.rs`, `src/ast/sexpr.rs`, `src/ast/stmt_sexpr.rs` and `src/format/print.rs`. This is likely to exceed the cap; split it as follows:
- **4a:** the AST fields from P6, with every existing match updated and `None` everywhere;
- **4b:** parsing and printing for `run`, a call, a record build and `ItemType::Record`;
- **4c:** parsing and printing for a table declaration's `record_file`.

**Interfaces:**
- Produces the P6 fields. Every existing construction site passes `None`.

- [ ] **Step 1: Write the failing tests** (parse, then print the source form and the s-expression):
  - `run_of_file_parses`: `run print_report of reports.gloss with 3` gives `Run { feature: "print_report", file: Some("reports.gloss"), inputs: [3] }`.
  - `call_of_file_parses`: `set t to monthly_total of reports.gloss with "food"` gives `Call { file: Some(..) }`.
  - `record_of_file_parses_in_a_build_and_in_types`:
    - `Expense of models.gloss with name "Lunch", amount 120`;
    - `needs e as Expense of models.gloss`;
    - `needs es as list of Expense of models.gloss or nothing`;
    - `empty list of Expense of models.gloss`.
  - `a_table_may_hold_another_files_record`: `table expenses of Expense of models.gloss in "expenses.csv"`.
  - `every_new_form_formats_back_to_itself`: format, then parse, then format again gives the same text for each form above.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib` and `cargo test --test format_generated`. Commit per sub-branch.

**Fail-proof.** A printer that dropped `of FILE` would still parse each form; `every_new_form_formats_back_to_itself`, through `format::verified`, catches it.
**Review:** sonnet.

---

### Task 5: `of FILE` after tables, and the bare `NAME of FILE`

**Files:** modify `src/ast/mod.rs`, `src/ast/stmt.rs`, `src/parser/expr.rs`, `src/parser/stmt.rs`, the printers from task 4, and `src/ast/walk.rs`.

**Interfaces:**
- Produces:
  - `Load`, `Save` and `Clear` with a file;
  - `ExprKind::InFile`;
  - `Target::InFile`;
  - walkers that visit them.

- [ ] **Step 1: Write the failing tests:**
  - `load_save_clear_of_file_parse`: `load expenses of data.gloss`, and likewise for `save` and `clear`.
  - `a_bare_name_of_a_file_is_in_file`: `show total of reports.gloss` gives `InFile { name: "total", file: "reports.gloss" }`.
  - `a_field_read_is_unchanged`: `show amount of e` still gives `FieldOf`.
  - `count_and_for_each_take_a_table_of_a_file`: `count of expenses of data.gloss`, and `for each e in expenses of data.gloss`.
  - `append_to_a_table_of_a_file`: `append x to expenses of data.gloss` gives `Target::InFile`.
  - `every_new_form_formats_back_to_itself` is extended to these forms.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib`. Commit.

**Fail-proof.** A parser that read `amount of e` as `InFile` is caught by `a_field_read_is_unchanged`.
**Review:** sonnet.

---

### Task 6: the `use` path rules

**Files:** create `src/program/mod.rs` (with only `key` and `shown` for now) and `src/program/path.rs`; add `pub mod program;` to `src/lib.rs`.

**Interfaces:**
- Produces:
  - `key(path: Option<&str>, name: &str) -> String`;
  - `shown(key: &str, here: Option<&str>) -> String`;
  - `path::check(text: &str) -> Result<(), String>` (P8).

- [ ] **Step 1: Write the failing tests:**
  - `keys_of_the_main_file_are_bare_names`: `key(None, "total")` is `"total"`.
  - `keys_of_other_files_carry_the_path`: `key(Some("a/b.gloss"), "x")` is `"a/b.gloss/x"`.
  - `shown_names_a_key_from_another_file`: `shown("a.gloss/x", None)` is `"x of a.gloss"`, and `shown("a.gloss/x", Some("a.gloss"))` is `"x"`.
  - `path_rules`, a table of cases:
    - `a.gloss` and `a/b-c_1.gloss` are ok;
    - `""`, `/a.gloss`, `../a.gloss` and `a/../b.gloss` give the leaving message;
    - `./a.gloss`, `a//b.gloss`, `a.txt`, `.gloss`, `a b.gloss` and `a/b.GLOSS` give the not-a-program-file message, quoted exactly.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib`. Commit.

**Fail-proof.** Checking `..` only at the start would pass `../a.gloss` but not `a/../b.gloss`; the table has both.
**Review:** **risky, opus first** (a security boundary: paths read at build time).

---

### Task 7: the folder and the loader

**Files:** create `src/program/folder.rs`; modify `src/program/mod.rs` and `src/parser/mod.rs` (for `starting_at` and `parse_from`, P3). The loader uses the existing lexer and parser entry points through `src/lib.rs`'s `front_end` shape. Split as follows:
- **7a:** the folder;
- **7b:** the loader.

**Interfaces:**
- Produces:
  - `Folder`, `FolderError`, `StdFolder::new(root: &Path)`, `MemFolder::new(files: &[(&str, &str)])`, all `pub` and `#[doc(hidden)]` where only tests need them;
  - `load(main_name: &str, main_text: &str, folder: &dyn Folder) -> (Vec<Diagnostic>, Option<Loaded>)` (P2, P3, P9, P10).

- [ ] **Step 1: Write the failing tests:**
  - **7a, against `StdFolder`.** Each test makes its own directory under `std::env::temp_dir()`, with a unique name from the process id and a counter. The test may remove its own directory in code with `std::fs::remove_dir_all`; that is test code, not a shell command.
    - `std_folder_reads_a_nested_file`.
    - `std_folder_reports_a_missing_file`.
    - `std_folder_reports_a_case_only_difference`: write `Reports.gloss` and read `reports.gloss`. This must give `Spelling("Reports.gloss")` on case-insensitive and case-sensitive systems alike.
    - `std_folder_refuses_a_link_that_leaves`, unix only: a symlink in the root pointing at a file in another temp directory gives `Leaves`.
    - `std_folder_follows_a_link_that_stays`: it reads the target.
    - `std_folder_reports_bytes_that_are_not_text`: `Unreadable`.
  - **7b, against `MemFolder`.**
    - `load_reads_every_file_once_in_use_order`: `main` uses `b` and `a`, `b` uses `a` and `c`, and the unit order is main, `b.gloss`, `a.gloss`, `c.gloss`.
    - `load_handles_cycles`: `a` uses `b` and `b` uses `a`; each is loaded once.
    - `expression_ids_are_unique_across_files`: across all units' expressions, every `ExprId` is distinct.
    - `load_messages`: each message of P8, P9 and P10, at the right line and attributed to the right unit, with `render` giving the right prefix. This includes `use "main.gloss"` inside `main.gloss`, and the 1001-file limit, built in memory.
    - `a_parse_error_in_one_file_does_not_hide_another`: errors in two used files are both reported.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib`. Commit per sub-branch.

**Fail-proof.** A loader that recursed depth-first would load main, `b`, `a`, `c` in a different order; the order test pins breadth-first. A folder that only compared names exactly would read the wrong file on macOS; the case test runs on both kinds of filesystem by creating the differently-cased file itself.
**Review:** **risky, opus first.**

---

### Task 8: the checker's context over units, and names per file

**Files:** modify `src/check/mod.rs`, `src/check/names.rs`, and `src/lib.rs` (for `check_files` and `Checked` over `Loaded`). Split as follows:
- **8a:** `Ctx` over units, `ctx.error` and `ctx.warning`, and `check_files` running the existing checks on unit 0 only;
- **8b:** `program_names` and the other names rules per file, the P11 resolution helpers, and the unused-`use` warning. 8b also removes task 3's interim message.

**Interfaces:**
- Consumes: `Loaded` and `load` (task 7).
- Produces:
  - `check::check_units(loaded: &Loaded) -> CheckResult`;
  - `Ctx { units, current: usize, .. }`;
  - `ctx.resolve_feature(name, file: Option<&str>, line) -> Option<String>` (a key), and the same for `resolve_record` and `resolve_table`;
  - `lib::check_files(main_name: &str, text: &str, folder: &dyn Folder) -> (Vec<Diagnostic>, Option<Checked>)`.
  - `check_program(text)` becomes `check_files("main.gloss", text, &MemFolder::new(&[]))`. Its output for every existing test is unchanged.

- [ ] **Step 1: Write the failing tests** (in `src/check/`, through `check_files` and `MemFolder`):
  - `the_same_name_in_two_files_is_fine`: `total` in `main` and in `a.gloss`.
  - `a_duplicate_within_a_file_is_still_an_error`: the existing message, prefixed with `a.gloss line N:`.
  - `a_reference_to_an_unused_file_is_an_error`, `a_reference_to_this_file_is_an_error` and `a_missing_item_in_a_used_file_is_an_error`: the P11 messages, exactly, including a suggestion.
  - `an_unused_use_is_a_warning`: P11's warning, and the program still builds.
  - `use_does_not_carry_through`: `main` uses `a`, `a` uses `b`, and `main` refers to `x of b.gloss`, which gives the not-used error.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib`. Commit per sub-branch.

**Fail-proof.** A resolver that looked up names in every file would pass the first test but fail `use_does_not_carry_through`.
**Review:** **risky, opus first** (per-file scopes touch every name lookup).

---

### Task 9: features across files

**Files:** modify `src/check/combine.rs` (`call_type`), `src/check/expr.rs` (`name_type`, `InFile`), `src/check/stmt.rs` (`Run`) and `src/check/features.rs` (`infer_results`, `check_run`, keyed by key).

**Interfaces:**
- Produces:
  - `TypeInfo.features` keyed by key;
  - `NameKind::FeatureCall` for `InFile` naming a feature;
  - the result types of features in other files.

- [ ] **Step 1: Write the failing tests:**
  - `run_of_another_file_checks_its_inputs`: a wrong input type gives the existing message, with the feature shown as `print of r.gloss`.
  - `a_call_of_another_file_has_its_result_type`: `set n to double of m.gloss with 2` then `show n + 1` checks.
  - `a_bare_feature_of_another_file`: `show total of t.gloss`, where `total` gives a number.
  - `features_in_two_files_may_call_each_other`: a cycle across files in which each calls the other checks. It follows the existing rules on recursion, with nothing new.
  - `a_feature_result_inferred_across_files`: a feature in `a.gloss` gives the result of a feature in `b.gloss`.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib`. Commit.

**Fail-proof.** Results keyed by bare name would make `total` in `main` and in `t.gloss` collide; add a test where the two have different result types.
**Review:** sonnet.

---

### Task 10: records across files

**Files:** modify `src/check/types.rs`, `src/check/combine.rs` (`record_type`), `src/check/names.rs` (`unknown_records`, `self_holding`, `reaches`, `held`) and the other record scans named in the code map (`check/expr.rs`, `check/stmt.rs`, `check/flow.rs`, `check/walking.rs`). Split as follows:
- **10a:** types and building;
- **10b:** field access and the name rules.

**Interfaces:**
- Produces: `Ty::Record(key)` everywhere, and a type shown with `shown` in every message.

- [ ] **Step 1: Write the failing tests:**
  - `a_record_of_another_file_builds_and_reads_fields`.
  - `two_records_with_one_name_are_different_types`: passing `Expense of a.gloss` where `Expense of b.gloss` is needed gives the existing type-mismatch message, with both shown with their files.
  - `a_needs_line_takes_a_record_of_another_file`.
  - `a_record_holding_itself_across_files_is_still_refused`: `A` in `a.gloss` holds `B of b.gloss`, which holds `A of a.gloss`. That gives the existing self-holding message.
  - `a_main_file_type_message_is_unchanged`: the existing type-message tests pass untouched.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib`. Commit per sub-branch.

**Fail-proof.** Records keyed by bare name make the two `Expense` types equal; `two_records_with_one_name_are_different_types` fails.
**Review:** sonnet.

---

### Task 11: tables across files, and permissions

**Files:** modify `src/check/stmt.rs` (`Load`, `Save`, `Clear` and `append`), `src/check/expr.rs` (a table through `InFile`), `src/check/saving.rs`, `src/check/names.rs` (`table_files`, made program-wide), `src/permissions.rs` and `src/cli.rs` (`executable_clashes`).

**Interfaces:**
- Produces:
  - `Ty::Table { table: key, record: key }`;
  - P13's program-wide CSV checks;
  - `permissions::list(loaded: &Loaded) -> Vec<Entry>`, with the old `list(program)` kept as a wrapper for one unit if callers need it.

- [ ] **Step 1: Write the failing tests:**
  - `load_and_save_a_table_of_another_file`.
  - `count_and_for_each_over_a_table_of_another_file`.
  - `two_files_naming_one_csv_is_an_error`: the existing message, naming the other table as `expenses of data.gloss` and its line as `data.gloss line 3`.
  - `a_case_only_csv_difference_across_files_is_warned`.
  - `the_permission_list_covers_every_file`: `main` saves `t of d.gloss`, so `d.gloss`'s CSV is listed read-and-replace, in slot order.
  - `the_executable_name_clash_covers_every_file`.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib`. Commit.

**Fail-proof.** A `ReadReplace` keyed by bare name marks the wrong file when two files each have a table `rows`; add that case.
**Review:** sonnet.

---

### Task 12: `feature start`, and the main-file rules

**Files:** modify `src/check/names.rs` (`start_rules`) and `src/check/features.rs`.

- [ ] **Step 1: Write the failing tests:**
  - `feature_start_outside_the_main_file_is_an_error`: P14's message, at `a.gloss line N`.
  - `the_main_file_still_needs_start`: unchanged.
  - `a_used_file_may_be_the_main_file_of_its_own_program`: `check_files("a.gloss", text_of_a, ..)` with its own `start` checks.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib`. Commit.

**Review:** sonnet.

---

### Task 13: the commands read the program through the loader

**Files:** modify `src/cli.rs` (`run_in`, `checked_or_status`, `prepare`, `build`, `test`, `explain`, `format`, `trace`, `flowchart`, both `step` views), and `tests/cli.rs`.

**Interfaces:**
- Produces: every command but `format` calls `check_files(name, &text, &StdFolder::new(dir))`, where `dir` is the main file's folder, and P18's refusal.

- [ ] **Step 1: Write the failing tests** in `tests/cli.rs`, with a temp folder per test:
  - `build_reads_used_files`: `gloss build main.gloss` with a used file prints `Built main` (the run itself is tested in task 18).
  - `an_error_in_a_used_file_is_shown_with_its_path`: status 3, and standard error has `r.gloss line 2: …`.
  - `format_formats_one_file_and_opens_no_other`: formatting `main.gloss` with a missing used file succeeds.
  - `trace_flowchart_and_step_refuse_programs_in_several_files`: P18's three messages, each with status 3, and no file written.
  - `single_file_commands_are_unchanged`: the existing `tests/cli.rs` passes untouched.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib`, `cargo test --test cli`, then the full `cargo test`, then `orb stop`. Commit.

**Fail-proof.** A refusal that ran before the check would hide compile errors; one test has an error in a used file and expects the error, not the refusal.
**Review:** sonnet.

---

### Task 14: lowering with keys

**Files:** modify `src/lower/mod.rs` (`function_name`, `Lowerer` with the current unit), `src/lower/expr.rs` (calls), `src/lower/stmt.rs` (`run`), `src/lower/table.rs` (`table_index` by key, `tables_init` over every unit), `src/lower/record.rs` (`record_decl` by key) and `src/lower/path.rs`. Split as follows:
- **14a:** features and calls;
- **14b:** tables and records.

**Interfaces:**
- Consumes: `Checked` over `Loaded`.
- Produces:
  - `lower(loaded, types)` and its variants;
  - P17's routine names;
  - one table slot per key, in slot order.

- [ ] **Step 1: Write the failing tests**, in `src/lower/tests.rs` or a new `src/lower/multi_tests.rs`, running the lowered module under `irsim`:
  - `a_run_of_another_file_runs_it`.
  - `a_table_of_another_file_is_shared`: `main` appends to `t of d.gloss`, a feature in `d.gloss` counts `t`, and the result is shown.
  - `two_features_named_alike_in_two_files_are_two_routines`.
  - `routine_names_follow_keys`: `f_d.gloss/count_rows` is among the routine names.
- [ ] **Step 2:** Run them and see them fail. Implement. Run `cargo test --lib` and `cargo test --test explain_cases`, which must be unchanged. Commit per sub-branch.

**Fail-proof.** `table_index` by bare name would make two `rows` tables share one slot; add that case under `irsim`.
**Review:** sonnet.

---

### Task 15: run-time failure lines name the file

**Files:** modify `src/lower/fail.rs` (the packed constant), `src/runtime/output.rs` (`fail_begin`), `src/runtime/mod.rs` (the `file_names` table and its texts), and the read-only data setup in `src/lower/mod.rs`.

- [ ] **Step 1: Write the failing tests**, under `irsim`:
  - `a_failure_in_another_file_names_it`: dividing by zero in `r.gloss` line 3 prints `r.gloss line 3: failure 3: …` to standard error.
  - `a_failure_in_the_main_file_is_unchanged`.
  - `a_csv_failure_in_another_file_names_it`: a load in `d.gloss` of a badly formed CSV gives the existing failure 6 line, prefixed with `d.gloss `.
  - `single_file_failure_constants_are_unchanged`: the existing explain goldens pass untouched.
- [ ] **Step 2:** Run them and see them fail. Implement P16. Run `cargo test --lib` and `cargo test --test explain_cases`. Commit.

**Fail-proof.** Packing the main file as index 1 would change every constant; the explain goldens fail.
**Review:** **risky, opus first** (the runtime's failure path).

---

### Task 16: `gloss test` over every file

**Files:** modify `src/lower/test.rs` (`lower_driver`), `src/runtime/mod.rs` (heading texts if needed), `src/lib.rs` (`test_count`) and `src/cli.rs` (`No tests in`).

- [ ] **Step 1: Write the failing tests**, under `irsim` and in `tests/cli.rs` (Linux runner only, skipped otherwise as now):
  - `tests_of_every_file_run_with_headings`: `main` has one test and `r.gloss` has two. The output is main's test line, a blank line, `r.gloss:`, then its two lines, then the summary `3 passed, 0 failed` (in the existing summary format).
  - `no_tests_only_when_no_file_has_one`.
  - `a_used_files_failing_test_fails_the_run`: the existing failed status.
  - `a_single_file_test_run_is_unchanged`: the existing test cases pass untouched.
- [ ] **Step 2:** Run them and see them fail. Implement P19. Run `cargo test --lib` and `cargo test --test test_cases`. Commit.

**Review:** sonnet.

---

### Task 17: `gloss explain` across files

**Files:** modify `src/lower/notes.rs` (`FunctionNotes.file`) and `src/explain/mod.rs` (headers, line headers, failure comments, the source per unit).

- [ ] **Step 1: Write the failing tests:**
  - `a_feature_of_another_file_has_its_path_in_the_header`: `feature count_rows of d.gloss (line 4)`.
  - `its_lines_carry_the_path`: `d.gloss line 5: …`, with the text of `d.gloss` line 5.
  - `a_failure_comment_carries_the_path`.
  - `single_file_listings_are_unchanged`: the existing explain goldens pass untouched.
- [ ] **Step 2:** Run them and see them fail. Implement P17. Run `cargo test --lib` and `cargo test --test explain_cases`. Commit.

**Review:** sonnet.

---

### Task 18: cases as folders

**Files:** create `tests/multi_cases.rs`, `src/irsim/multi_cases.rs` and the first cases under `tests/multi_cases/`; modify `tests/run_support/mod.rs` if a helper is shared.

**Interfaces:**
- A case is a folder `tests/multi_cases/NAME/` holding:
  - `main.gloss` and its used files;
  - `main.out`, the run's standard output;
  - optionally `main.in`, `main.err` (compile messages or run standard error) and `main.status`;
  - optionally `main.tests.out`, the `gloss test` output.
- The sweep fails on an unknown `main.*` file and on a folder without `main.gloss`. `MIN_MULTI_CASES` is the number of cases at the end of task 19.
- Each case builds through `check_files` with a `StdFolder` on its folder. It runs under `irsim` always, and as a real executable through the runner when there is one. Both must give the expected output.

- [ ] **Step 1: Write the harness and three cases:**
  - `features_across_files`;
  - `records_across_files`;
  - `tables_across_files`, with a `.files/` CSV as in `tests/run`.
- [ ] **Step 2:** Run `cargo test --test multi_cases` and `cargo test --lib irsim`. Then run the full `cargo test`, then `orb stop`. Commit.

**Fail-proof.** A sweep that found no cases would pass empty; the floor makes it fail.
**Review:** sonnet.

---

### Task 19: the rules as cases

**Files:** new folders under `tests/multi_cases/`, and the floor in `tests/multi_cases.rs`. Split as needed to stay within 10 files a branch.

Cases, each with its expected messages or output:
- `use_errors`: one used file per P8 and P10 message that a folder can show, plus an unused `use`;
- `case_mismatch`: the file on disk is `Reports.gloss`;
- `link_leaves`, unix only: the harness makes the link at run time, as `tests/run`'s `.links` does;
- `reference_errors`: the P11 messages;
- `start_in_used_file`;
- `csv_clash`;
- `cycle_works`;
- `failure_in_used_file`;
- `tests_in_every_file`;
- `deep_paths` (`a/b/c.gloss`);
- `same_names` (`total` in three files).

- [ ] **Step 1:** Add the cases and raise the floor. Run `cargo test --test multi_cases`. Commit.

**Review:** sonnet.

---

### Task 20: the example

**Files:** create `examples/expenses_split/`, holding:
- `main.gloss`;
- `data.gloss`;
- `reports.gloss`;
- `billing/reports.gloss`;
- `models.gloss`;
- `main.allow`;
- `main.out`;
- the `.files/` CSV.

Also modify `tests/examples.rs`: `snapshot()` and the walk skip directories, and a new test builds and runs `examples/expenses_split/main.gloss` against `main.out`.

- [ ] **Step 1:** Write the example from spec §16's sketch, so it uses every form in P6. Add its harness test.
- [ ] **Step 2:** Run `cargo test --test examples`. Commit.

**Review:** sonnet.

---

### Task 21: the spec, the README and the guard

**Files:** modify `spec/v0.md` (§16 rewritten as rules from D87 to D93 and P7 to P20; Appendix A as in design section 4.14; §8 on the shared permission list; §11 for `gloss test` headings and the refusal), `README.md` (a "Programs in several files" section and the command table) and `tests/spec_examples.rs`. In that guard, §16's examples become programs, and the counts are updated, with the reason recorded in the ledger.

- [ ] **Step 1:** Write the spec changes. Every quoted message must equal the code's: `spec_examples`'s quoted-message check covers the new ones.
- [ ] **Step 2:** Run `cargo test --test spec_examples` and the full `cargo test`, then `orb stop`. Commit.

**Review:** sonnet.

## After the last task

The controller, in order:
1. Runs the wave of deferred minors.
2. Runs the final review, opus over the whole milestone, then one fix dispatch and a scoped re-review.
3. Runs the per-commit gate.
4. Writes the M10a As-built entry in the design doc.
5. Copies the ledger to `~/.gloss/ledgers/`.
6. Opens the draft PRs, at most 100 commits each.
