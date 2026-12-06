# Gloss compiler M10b: programs in several files (trace, flowchart with the overview, step) - implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking. Ledger: `.superpowers/sdd/2026-12-06-compiler-m10b-multi-file-views/progress.md`.

**Goal:** `gloss trace`, `gloss flowchart` and `gloss step` handle a program in several files:
- the trace names the file of every event outside the main file, and its narration prefixes those sentences as messages are prefixed;
- each file's charts are written beside that file, and `MAIN.overview.svg` shows which feature calls which, grouped by file;
- the step viewer, in both views, shows the running line's file, the running feature's chart from its file, and calls across files.

Every single-file program's trace, narration, charts, steps, screens and step page are unchanged, byte for byte.

**Architecture:**
- **Trace (D94, D97).** `Checked::trace_module` lowers every unit (`lower::lower_trace_units` already loops over them). An event whose line is in a used file gains `"source":"PATH"` right after `"line"`. Compiler-written events get it from `ev_open` (the lowerer knows its unit); the two runtime-written events (`fail` and the `show` of an `ask`) take a packed `(unit << 20) | line` and learn to split it, writing the path from a table only a multi-file trace module holds. A feature or table in an event is named as `program::shown` names it from the main file: `NAME` for the main file, `NAME of PATH` otherwise.
- **Narration.** `Event` gains `source: Option<String>`. Every sentence that starts `line N:` starts `PATH line N:` when the event has a source. The narrator's conditions are keyed by `(source, line)` over every unit.
- **Flowchart (D94).** The loader keeps each file's written text. `Checked::flowcharts` makes the charts of every unit, named from that unit's path, and the CLI writes each one under the main file's folder at that path. Call boxes already show the written `NAME of FILE`; a bare `NAME of FILE` call gains the call bars it lacks today.
- **Overview (D95, D98).** A new `src/flowchart/overview.rs` builds frames of features and calling pairs, lays them out with the flowchart's box sizes, font and arrow marker, and writes `MAIN.overview.svg` (or `MAIN.overview-of-files.svg` when the main file has a feature named `overview`). Only programs with more than one file get one.
- **Step (D94).** A feature knows its file. The running line's file is always the running feature's file, so the cursor and the frames keep their shapes; `FeatureInfo` gains the unit, and `Timeline` gains the used files' lines. The `.steps` dump, the step page data and both views change only when there is more than one file.

**Tech stack:** Rust 2024, `rust-version = "1.87"` (no let chains, no newer std APIs), std only, no crates. The web view is plain JavaScript checked by `node` in `tests/step_web.rs`.

**Spec:** `docs/specs/2026-11-22-compiler-design.md` is binding: D94, D95, D96, D97, D98, sections 4.13 and 4.14, and the As-built entries of the milestones before (Milestone 10a's "Carried to M10b" names the gaps). The language is `spec/v0.md`: §10 (trace), §11 (commands), §15 (visual modes), §16 (programs in several files). Where the design is silent, this plan decides and records the choice as a ruling (Q1 to Q16). The controller may overrule a ruling by writing a ledger entry.

**How to read the tasks.**
- **Binding:** the rulings, exact strings and file names, the tests named in each task with their assertions, and the types and signatures in each **Interfaces** block.
- **Guidance:** hook points (`file:line` at `main` ebed06a8; find the named function when lines drift) and sketches.
- A test may change only if it contradicts the language spec or the design spec. Record each such change in the ledger.

## Global constraints

- [D1] Rust 2024, `rust-version = "1.87"`. [D3] No dependencies. [D4] One crate. `#![deny(unsafe_code)]` stays; no new `unsafe`.
- [D18, D19] Lowering, the IR and the runtime never name an x86 instruction, register or system-call number.
- [D94] **Nothing old changes.** Every existing golden and expected output (`tests/**/*.out`, `.err`, `.trace`, `.steps`, `.svg`, `tests/term_*`, `examples/*`) is byte-for-byte unchanged at the end of every task. A reviewer rejects any diff that touches one. The exceptions are new files, the refusal tests that this plan rewrites (Q15), and the spec guard lists task 15 updates.
- [D93] At most 1000 files in a program (unchanged).
- Problem strings never end with a period. A user-facing message is quoted exactly as in this plan.
- **Resources.** Cargo always runs with `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2`: one cargo at a time; a run the shell moves to the background is waited for before anything else. Nothing runs `rm` in any form. No heredocs or commands that read standard input in scripts. `ls` is aliased, so use `command ls`.
- **Branches and PRs.** Each task's work is made on its own branch, `m10b/tNN-short-name`, cut from the previous task's last branch. A branch has at most 200 changed lines and 10 files; when a task would exceed that, split it into `tNNa`, `tNNb` and so on, and never trim tests. Commits end with the session's attribution lines. The milestone lands as one draft PR of at most 100 commits, rebase-merged.
- **Verify, per task:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --lib`, and the integration targets the task names. The full `cargo test` runs at the end of tasks 4, 10 and 15, then `orb stop`.

## Plan rulings (binding)

- **Q1 The `source` key (D97).** An event whose line is in unit `u > 0` is written `{"line":L,"source":"PATH",...}` with `PATH` the unit's path as written (`Unit.path`), right after `"line"` and before `"event"`. Main-file events have no `source` key. A path is letters, digits, `_`, `-`, `/` and `.` (M10a P4), so it is written without escaping. The `file` event keeps its `"file"` key for the CSV name.
- **Q2 Names in events.** `"feature"` in `enter` and `leave`, and `"table"` in `file` events, are `program::shown(key, None, main_name)`: the bare name for the main file, `NAME of PATH` otherwise. Record names inside values stay bare (R15 of M10a). `lower/trace.rs`'s `enter_event` and `leave_event` index `types.features` by the feature's key, never its bare name.
- **Q3 Runtime-written lines.** In the trace backend, `fail_begin` and `ask` receive the packed line constant, as now. They write `line & 0xFFFFF` as the line. When `line >> 20` is not 0, they then write `,"source":"PATH"` through a new runtime routine `trace_source`, emitted only for a trace module of more than one unit (`Backend::Trace`'s `multi_routines`, empty today). `trace_source` takes the unit index and writes from a table of the used files' paths, like `add_err_file` but to standard output. A single-file trace module's routines and instructions are unchanged.
- **Q4 Narration.** `trace::event::Event`'s variants gain `source: Option<String>`, read with `optional(p, "source", ..)`. A helper `fn at(source: Option<&str>, line: u32) -> String` gives `line N` or `PATH line N`, and every sentence written as `line {line}: ...` today uses it, the failure line (`PATH line N: failure K: MESSAGE`) included. `Narrator::for_units(units: &[Unit], main_name: &str)` builds conditions keyed by `(Option<String>, Line)` from every unit; `Narrator::new(program)` stays as the one-unit form.
- **Q5 Trace refusal.** `gloss trace` stops refusing a program in several files in task 3; `gloss flowchart` in task 6; `gloss step` in task 11. Each task rewrites the matching half of `trace_flowchart_and_step_refuse_programs_in_several_files` (Q15).
- **Q6 Written text per unit.** `program::Unit` gains `pub written: Source`, the file's text as read (before statements are joined). `Checked.written` is removed; `Checked::written()` returns `&self.loaded.units[0].written`.
- **Q7 Chart files.** For unit `u`, charts are named from `name_u`: the main file's name for unit 0, the unit's path otherwise; so `billing/reports.gloss`'s feature `print_invoice` is `billing/reports.print_invoice.svg` with title `billing/reports.gloss: feature print_invoice`. `gloss flowchart` writes each at `parent_of(main).join(svg_name)` and prints `Wrote {svg_name}`, main file first, then units in load order, features in file order. A folder that does not exist is never created; such a write fails as today (`{svg_name} cannot be written: {e}`, status 3), which cannot happen for a loaded file.
- **Q8 Call boxes.** A box's label stays its written lines, which already read `NAME of FILE`. `graph::has_call` also counts `ExprKind::InFile` whose id `types.names` marks `NameKind::FeatureCall`, so a bare `answer of util.gloss` box gets call bars. Single-file charts cannot contain `InFile`, so they are unchanged.
- **Q9 The overview's content (D95).** One frame per unit, in load order (main first), labelled with the main file's name or the unit's path. In each frame, one box per feature in file order, labelled with the feature's bare name. One arrow per ordered calling pair `(caller, callee)` however many calls, self-calls included, built from the bodies: `Run`, `Call`, and a `Name` or `InFile` that `types.names` marks `FeatureCall`, nested blocks included. An `of FILE` resolves to the unit with that path, or to unit 0 when it is the main file's name.
- **Q10 The overview's layout (D95, D98).** Boxes use the flowchart's `Step` size rule (`w = 9 * chars + 24`, `h = 20 * lines + 16`), font, colours and arrow marker. Frames are stacked top to bottom, `MARGIN` apart; each frame holds its boxes one per row, left aligned, with a 24-pixel label band on top. Arrows leave the caller's right side, run right to their own lane, vertically to the callee's row and left into the callee's right side; lane `k` is at `right + 24 + 16 * k` where `right` is the widest frame's right edge, and arrows take lanes in `(caller index, callee index)` order. A self-call is the same shape with its two ends 6 pixels apart. This is the flowchart's look, not its row router; the design's "uses the flowchart layout" is met by the shared sizes and drawing, recorded as a deviation in As-built.
- **Q11 The overview's name (D98).** `{stem}.overview.svg` beside the main file, or `{stem}.overview-of-files.svg` when the main file has a feature named `overview` (no feature name contains `-`). Its title is `{name}: overview`. It is written after every feature chart and printed `Wrote {file}`. A single-file program writes no overview.
- **Q12 Step model.** `step::FeatureInfo` gains `unit: usize`, and its `name` is the shown-from-main name (Q2), which is what trace events carry. `Timeline` gains `used: Vec<(String, Vec<String>)>`, each used file's path and written lines in load order (unit `i` is `used[i - 1]`). `Cursor` and `Frame` keep their shapes: the running line is in the cursor's feature's unit, and a frame's `call_line` is in the previous frame's feature's unit. `build` checks each event's `source` names a loaded unit, and that the line fits that unit (`line N is not in PATH` for a used file; the main file keeps `line N is not in the program`). Loops and narrated conditions are keyed by `(unit, line)`.
- **Q13 Step data and dump.** `data_json()` writes `"files":[{"path":P,"source":[...]}...]` after `"source"` only when `used` is not empty, and `"unit":U` in a feature entry only when `U > 0`. The `.steps` dump writes `step N depth D PATH line L:` for a step whose line is in a used file. Single-file data and dumps are unchanged.
- **Q14 Views.** Terminal: the source panel shows the cursor's unit's lines; its title is `source` for the main file and `source PATH` otherwise; waiting call lines are marked only in the unit shown. A calls row reads `FEATURE (line L)` as now, where `FEATURE` is the shown name, so a used file's feature reads `print_report of reports.gloss  (line 4)`. Charts are every unit's text charts, keyed by the shown name. Web: the page embeds every file's lines and every unit's charts (`data-feature` is the shown name; marker ids stay unique across all charts); the source panel's heading is `Source` or `Source PATH`, and it shows the cursor's unit's rows.
- **Q15 Tests that change.** `tests/cli.rs`:
  - `trace_flowchart_and_step_refuse_programs_in_several_files` loses one command per task (Q5), and is deleted when the last goes; each task adds a test of the command working on the same fixture.
  - `a_bare_file_name_means_the_current_folder` asserts the charts written instead of the refusal (task 6).
  - `a_used_file_with_an_error_shows_the_error_not_the_refusal` keeps its error half, renamed `a_used_file_with_an_error_stops_trace_and_flowchart` in task 6.
  - `tests/spec_examples.rs`'s `ILLUSTRATIVE` loses the refusal string in task 15.
- **Q16 Staleness (D94).** `gloss step` refuses a trace older than any file of the program. For a used file the message is `{trace_name} is older than {PATH}; run gloss trace {name} again` (status 3), checked in load order after the main file. An unreadable time on either side skips that file, as now.

## File structure

- `src/lower/trace.rs`, `src/lower/stmt.rs`, `src/lower/mod.rs`: the `source` key, keyed feature lookups, shown names.
- `src/runtime/trace_backend.rs`, `src/runtime/files.rs`: split packed lines, `trace_source`.
- `src/lib.rs`: `trace_module`, `flowcharts`, `step_charts`, `text_charts`, `timeline`, `step_page` over units.
- `src/trace/event.rs`, `src/trace/narrate.rs`: `source`, `at`, `for_units`.
- `src/program/load.rs`, `src/program/mod.rs`: `Unit.written`.
- `src/flowchart/graph.rs`, `src/flowchart/mod.rs`; new `src/flowchart/overview.rs` (content) and `src/flowchart/overview_draw.rs` (layout and SVG).
- `src/step/{mod,build,model,data,dump}.rs`, `src/step/term/{viewer,panels}.rs`, `src/step/web/{view.js,page.rs}`.
- `src/cli.rs`: refusals, chart paths, staleness.
- Tests: `tests/multi_cases/*/` gain `main.trace`, `main.trace.out`, `*.svg`, `main.steps`; `tests/multi_sweep.inc`, `tests/multi_cases.rs`, `src/irsim/multi_cases.rs`; `tests/term_screens.rs`; `tests/step_web.rs`; `tests/cli.rs`.
- Docs: `spec/v0.md` §10, §11, §15, §16; `README.md`; `docs/specs/2026-11-22-compiler-design.md` As-built.

## Tasks

Each task: write the named tests, see them fail, implement, see them pass, verify, commit. The test names are binding; their fixtures may be shaped as the implementer likes.

### Task 1: the trace module covers every file, with `source` on compiler-written events

**Files:** `src/lib.rs` (`trace_module`), `src/lower/trace.rs` (`ev_open`, `enter_event`, `leave_event`, `file_event`), `src/lower/expr.rs` (~300, pass the key), `src/lower/tests.rs` or `src/irsim/trace_cases.rs`.

**Interfaces:**
- Consumes: `lower::lower_trace_units(&Loaded, &TypeInfo)`, `program::shown`, `Lowerer.cx.unit`, `cx.units[u].path`.
- Produces: `Checked::trace_module` lowers `&self.loaded`; `enter_event(&mut self, key: &str, ...)` and `leave_event(&mut self, key: &str)` take the feature key.

- [ ] Tests (under `irsim`, any host; a two-file `MemFolder` program checked with `check_files`):
  - `trace_names_the_source_of_a_used_files_events`: main runs `hello of greet.gloss`, which shows `hi`. The trace is exactly `{"line":2,"event":"enter","feature":"hello of greet.gloss","inputs":{}}`, `{"line":2,"source":"greet.gloss","event":"show","text":"hi"}`, `{"line":2,"event":"leave","feature":"hello of greet.gloss"}` (lines as the fixture puts them).
  - `trace_tells_same_named_features_apart`: both files have `twice`; the trace enters `twice` and `twice of b.gloss` with each one's own inputs.
  - `trace_names_a_used_files_table`: a `load rows of data.gloss` writes `"table":"rows of data.gloss"`, `"file":"rows.csv"` and `"source"` only when the load is in a used file.
  - `single_file_trace_module_is_unchanged`: the IR of every `tests/trace_cases/*.gloss` from `lower_trace` equals that from `lower_trace_units` of a one-unit `Loaded` (the existing irsim trace cases also stay green).
- [ ] Implement Q1 (compiler side) and Q2. Verify plus `--test trace_narration`.

### Task 2: runtime-written events in a used file

**Files:** `src/runtime/trace_backend.rs`, `src/runtime/files.rs` (`multi_routines` for `Backend::Trace`), `src/runtime/mod.rs` (constants), tests beside them.

**Interfaces:** `trace_source` routine (Q3), registered for reachability as `err_file` is.

- [ ] Tests (irsim):
  - `trace_fail_in_a_used_file_names_its_source`: division by zero in `calc.gloss` line 3 writes `{"line":3,"source":"calc.gloss","event":"fail","failure":1,"message":"..."}`.
  - `trace_ask_in_a_used_file_names_its_source`: the question's `show` event carries the line and `source`.
  - `single_file_trace_routines_are_unchanged`: a one-unit trace module's routine list and instructions equal those at the base of this task (pin the list, as M10a pinned the Real and Test lists).
- [ ] Implement Q3. Verify plus `--test trace_cases` (Linux) and `--test trace_narration`.

### Task 3: narration across files, and `gloss trace` takes several files

**Files:** `src/trace/event.rs`, `src/trace/narrate.rs`, `src/cli.rs` (`prepare`'s refusal, `Narrator` construction), `tests/cli.rs`.

**Interfaces:** `Event::* { source: Option<String>, .. }`; `fn at(source: Option<&str>, line: u32) -> String`; `Narrator::for_units(&[Unit], &str)`.

- [ ] Tests:
  - `narration_prefixes_a_used_files_lines`: the task 1 trace narrates `line 2: calling hello of greet.gloss`, `greet.gloss line 2: ...` style sentences (`hi` itself is shown bare, as now).
  - `narration_finds_a_used_files_conditions`: an `if` in a used file at the same line number as one in the main file narrates each one's own condition.
  - `narration_of_a_failure_in_a_used_file`: `calc.gloss line 3: failure 1: dividing by zero (n is 0)` on stderr.
  - `trace_writes_a_trace_for_several_files` (tests/cli.rs, Linux): `gloss trace main.gloss` on the refusal fixture exits 0, writes `main.trace` holding a `"source"` event, and narrates it. The refusal test drops `trace`.
- [ ] Implement Q4 and Q5 (trace). Verify plus `--test cli`, `--test trace_narration`.

### Task 4: trace goldens for the folder cases

**Files:** `tests/multi_sweep.inc` (`CASE_FILES` gains `main.trace`, `main.trace.out`), `tests/multi_cases.rs` (Linux: build the trace executable, compare `main.trace` and stderr), `src/irsim/multi_cases.rs` (any host: the irsim trace equals `main.trace`), a narration check (any host: narrating `main.trace` gives `main.trace.out`), new goldens in at least `features_across_files`, `same_names`, `failure_in_used_file`, `tables_across_files` and `cycle_works`.

- [ ] Tests: `multi_cases_trace_as_written` (real), the irsim twin, and `multi_cases_narrate_as_written`; a sweep guard that at least 5 cases hold `main.trace`.
- [ ] Goldens are written by hand from the programs and checked against the trace; never blessed from the output alone. Verify; full `cargo test`; `orb stop`.

### Task 5: each file's written text, and its charts

**Files:** `src/program/load.rs` and `mod.rs` (Q6), `src/lib.rs` (`written()`, `flowcharts` over units), `src/flowchart/graph.rs` (Q8), `src/flowchart/mod.rs`.

**Interfaces:** `Unit.written: Source`; `Checked::flowcharts(&self, name: &str) -> Vec<(String, String)>` gives every unit's charts in Q7's order.

- [ ] Tests:
  - `loader_keeps_each_files_written_text`: a used file with a continued line keeps its lines as written.
  - `flowcharts_cover_every_file`: names `main.start.svg`, `billing/reports.print_invoice.svg`, titles as Q7.
  - `a_bare_call_of_another_file_has_call_bars`: the box of `set n to answer of util.gloss` has the call bars.
  - `single_file_flowcharts_are_unchanged`: `tests/flowchart_cases` stays green.
- [ ] Verify plus `--test flowchart_cases`, `--test term_charts`.

### Task 6: `gloss flowchart` writes every file's charts

**Files:** `src/cli.rs` (`flowchart`, Q7 targets, refusal), `tests/cli.rs`.

- [ ] Tests:
  - `flowchart_writes_each_files_charts_beside_it`: on a `billing/reports.gloss` fixture, the files exist at those paths, and stdout lists them in Q7's order.
  - `a_bare_file_name_means_the_current_folder` rewritten per Q15; `a_used_file_with_an_error_stops_trace_and_flowchart`.
  - The refusal test drops `flowchart`.
- [ ] Implement. Verify plus `--test cli`.

### Task 7: the overview's content

**Files:** new `src/flowchart/overview.rs`, `src/flowchart/mod.rs`.

**Interfaces:**
```rust
pub(crate) struct Overview { pub frames: Vec<Frame>, pub arrows: Vec<(usize, usize)> }
pub(crate) struct Frame { pub label: String, pub features: Vec<String> }
pub(crate) fn overview(loaded: &Loaded, types: &TypeInfo) -> Overview
```
Feature indexes run across frames in order; `arrows` is sorted and has no duplicates.

- [ ] Tests: `overview_has_a_frame_per_file_main_first`; `overview_has_one_arrow_per_calling_pair` (two runs of the same feature make one arrow); `overview_counts_bare_and_nested_calls` (a `Name` call, an `InFile` call, a call inside a loop); `overview_keeps_self_and_cross_file_cycles` (recursion, and a used file calling back into the main file); `overview_ignores_a_variable_named_like_a_feature`.
- [ ] Verify.

### Task 8: drawing the overview

**Files:** new `src/flowchart/overview_draw.rs`; `src/flowchart/svg.rs` only to share `escape`, the marker and box drawing.

**Interfaces:** `pub(crate) fn overview_svg(title: &str, o: &Overview) -> String`.

- [ ] Tests: `overview_lanes_do_not_overlap` (every arrow's vertical run has its own x); `overview_boxes_fit_inside_their_frames`; `overview_self_call_is_drawn` ; a golden `src/flowchart/overview_tests/three_files.svg` (new file) of a three-file program, compared with `first_difference`-style output.
- [ ] Verify.

### Task 9: `gloss flowchart` writes the overview

**Files:** `src/lib.rs` (`Checked::overview(&self, name) -> Option<(String, String)>`), `src/cli.rs`, `tests/cli.rs`.

- [ ] Tests: `flowchart_writes_the_overview_last`; `the_overview_steps_aside_for_a_feature_named_overview` (Q11 name); `a_single_file_program_has_no_overview` (stdout and files as before).
- [ ] Verify plus `--test cli`, `--test flowchart_cases`.

### Task 10: chart goldens for the folder cases

**Files:** `tests/multi_sweep.inc` (a case may hold `*.svg` files at any depth), `tests/multi_cases.rs` (any host: when a case holds an `.svg`, the set of charts and overview `gloss flowchart` would write equals the set present, byte for byte; `GLOSS_BLESS=1` writes them and still fails), goldens in at least `features_across_files`, `deep_paths` and `cycle_works`.

- [ ] Tests: `multi_cases_chart_as_written`; a sweep guard that at least 3 cases hold charts and that an `.svg` no command writes is reported.
- [ ] Blessed goldens are opened and checked by eye in the report (frames, labels, lanes). Verify; full `cargo test`; `orb stop`.

### Task 11: the step engine across files, and `gloss step` takes several files

**Files:** `src/step/{mod,build,model,data,dump}.rs`, `src/lib.rs` (`timeline`), `src/cli.rs` (`load_timeline`: Q16, refusal), `tests/cli.rs`. Split as the size needs (engine; data and dump; CLI).

**Interfaces:** Q12, Q13; `Timeline::build_units(loaded: &Loaded, trace: &str)`, with `Timeline::build(program, source, trace)` kept as the one-unit form.

- [ ] Tests:
  - `steps_follow_a_call_into_a_used_file`: the cursor's feature is `hello of greet.gloss` and its unit 1; the frame's call line is the main file's.
  - `a_used_files_line_must_fit_that_file`: a `source` event whose line is past the used file's end gives `line N is not in greet.gloss`.
  - `a_source_the_program_does_not_have_is_refused`.
  - `step_data_lists_used_files_only_when_there_are_some`; `steps_dump_names_a_used_files_lines`.
  - `step_refuses_a_trace_older_than_a_used_file` (Q16 message); the refusal test drops `step` and is deleted.
  - Every `tests/step_cases` `.steps` and `tests/step_page.rs` output unchanged.
- [ ] Verify plus `--test step_cases`, `--test step_page`, `--test cli`.

### Task 12: the terminal view across files

**Files:** `src/step/term/{viewer,panels}.rs`, `src/lib.rs` (`text_charts` over units), `tests/term_screens.rs` (new entries), new `tests/term_screens/multi_*.txt` goldens read from a `tests/multi_cases` case.

- [ ] Tests: `source_panel_shows_the_running_files_lines_and_path` (title `source greet.gloss`); `waiting_lines_are_marked_in_their_own_file`; `calls_panel_names_a_used_files_feature`; `chart_panel_shows_a_used_files_chart`; two screen goldens of one case, one before and one after the call into the used file. Every existing screen golden unchanged.
- [ ] Verify plus `--test term_screens`, `--test term_charts`.

### Task 13: the web view across files

**Files:** `src/lib.rs` (`step_page`, `step_charts` over units with unique marker ids), `src/step/web/view.js`, `src/step/web/page.rs`, `tests/step_web.rs` and `tests/step_web/*.js`.

- [ ] Tests: `page_embeds_every_files_source_and_charts`; `view_switches_source_to_the_running_file` (node check: after the call step the source heading is `Source greet.gloss` and the highlighted row is the used file's); `marker_ids_are_unique_across_files`; the page's banned-string and placeholder tests pass; every single-file page unchanged.
- [ ] Verify plus `--test step_web`, `--test step_page`.

### Task 14: step goldens for the folder cases

**Files:** `tests/multi_sweep.inc` (`main.steps`), `tests/multi_cases.rs` (any host: the timeline of `main.trace` dumps as `main.steps`; bless supported), goldens for the cases of task 4.

- [ ] Tests: `multi_cases_step_as_written`; a guard that every case with `main.trace` has `main.steps`.
- [ ] Verify.

### Task 15: the spec, the README and the guard

**Files:** `spec/v0.md` (§10 the `source` key and shown names; §11 and §15 file charts and the overview with its name rule; §16 drop the "do not yet handle" paragraph and the "Planned for M10b" note, state the rules), `README.md` ("Programs in several files"), `tests/spec_examples.rs` (`ILLUSTRATIVE` loses the refusal string; new quoted messages: Q12's `line N is not in PATH`, Q16's), `examples/expenses_split/` (add its charts and overview as goldens if the example harness checks charts; otherwise note why not).

- [ ] Tests: the spec guards pass; a guard that no file under `spec/`, `README.md` or `src/` says `does not handle programs in several files`.
- [ ] Verify; full `cargo test`; `orb stop`.

## After the last task

- The wave fixes every deferred minor; the final whole-branch review is on the top tier; its fixes get one scoped re-review.
- The controller writes the Milestone 10b As-built entry (D97, D98, Q10's deviation, PR number), copies the ledger to `~/.gloss/ledgers/2026-12-06-compiler-m10b-multi-file-views/`, runs the per-commit gate, and opens one draft PR.

## Review model per task

- Opus first review: task 2 (runtime routine and packed lines) and task 11 (step engine invariants).
- Sonnet for the rest and for every re-review.

## Risks

- **Packed lines in the trace runtime (task 2).** A missed mask writes a huge line; the irsim tests in task 2 and the folder goldens in task 4 catch it.
- **Web view parity (task 13).** `model.js` and `view.js` are checked by `node`; a host without `node` skips with a printed reason, as today.
- **Size.** Tasks 1, 11, 12 and 13 are near the cap; split them before starting rather than mid-review.
