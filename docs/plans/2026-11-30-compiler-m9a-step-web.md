# Gloss compiler M9a: the step-through viewer on the web - implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking. Ledger: `.superpowers/sdd/2026-11-30-compiler-m9a-step-web/progress.md`.

**Goal:** `gloss step FILE --view web` turns `NAME.trace` into one self-contained page, `NAME.step.html`, that a person opens in a browser and steps through forwards and backwards: the source with the current line, the call stack with each frame's values, the loop marker, the last condition, the output, the caption and the flowchart of the running feature with the running box lit. Nothing runs and nothing touches the network. Every M8 case, trace case and flowchart file is unchanged, except that the `.trace` files of the trace cases that `load` a table gain a `values` key.

**Architecture:**
- **Trace.** A `load`'s `file` event gains a last key, `values`: the loaded rows as a typed list (D82). The decoder reads it as optional. The narration does not change.
- **Engine (`src/step/`, D79).** `Timeline::build` reads the checked program and the trace through `trace::event::decode` and gives each event one `Step { caption, line, depth, changes }`. Captions are the narrator's sentences. A `Model` is the state both views draw; `Model::apply` and `Model::undo` are the only code that changes it. The model is never rebuilt from events.
- **Page (D83).** `src/step/web/` holds `page.html`, `style.css`, `model.js` (apply, undo, dump, over, out: no DOM) and `view.js` (DOM: draws, handles controls). `include_str!` pulls them into one file with the data JSON and the flowchart SVGs inline.
- **Charts (D82).** `gloss step` calls the flowchart's `graph` and `layout` directly and asks `svg` for `data-line` on each box's shape. `gloss flowchart`'s bytes do not change.
- **Checks (D84).** An engine sweep replays all trace cases forward then back. `tests/step_cases/` pin the changes in a readable dump. A test runs `model.js` and `view.js` under `node` on every step case.

**Tech stack:** Rust 2024, stable 1.87 or later, no crates. JavaScript and CSS with no framework and no network.

**Spec:** `docs/specs/2026-11-22-compiler-design.md` is binding: D77 to D84 and §4.13. The language is `spec/v0.md` (§10 trace, §11 commands, §15 visual modes). Conflicts about the language resolve against the language spec; conflicts about the implementation resolve against the design spec. M9b (the terminal view) is not in this plan, but the engine's model is what it draws too.

**How to read the tasks.**
- **Binding:** the plan rulings (P1 to P20), exact strings, the tests named in each task with their assertions, and the types and signatures in each **Interfaces** block.
- **Guidance:** hook points (`file:line` at 56c83b12; find the named function when lines drift) and sketches.
- A test may change only if it contradicts the language spec or the design spec. Record each such change in the ledger.

## Global constraints

- [D1] Rust 2024, `rust-version = "1.87"`. [D3] No dependencies, no new crates. [D4] One crate.
- [D18, D19] Lowering, the IR and the runtime never name an x86 instruction, register or system-call number.
- [D77] `gloss step FILE --view terminal|web`; `--view` is required.
- [D78] `gloss step` replays `NAME.trace` and never runs anything. A missing trace, a trace older than the source, or an event that does not fit the program is refused with status 3 and a message that names what to run.
- [D79] One trace event is one step. The model changes only by applying a step's changes forward or undoing them in reverse. The page never reads events.
- [D82] The `load` event's `values` is the only trace change. The narration and the `gloss flowchart` files do not change.
- [D83] The page is one file: inline CSS, JavaScript and data; no network, no framework. The JavaScript writes data only as text, never as HTML. Data JSON has `<` escaped as `\u003c` (P11).
- [D84] Every earlier case passes unchanged; only the `.trace` files of cases that load a table change. A failing run of the JavaScript check is a CI failure when `node` is missing.
- Problem strings never end with a period. A user-facing message is quoted exactly as in this plan.

## Plan rulings (binding)

- **P1 Captions reuse the narrator (D79).** The engine feeds each raw trace line to `Narrator::line(raw, &mut out, &mut err)` (narrate.rs:48) and keeps the sentence with its indent trimmed (`trim_start`). A `show` event's caption is `line N: shows "TEXT"`, built with `trace::value::say(&Value::Text(..))`, because the narrator prints the bare text. A `fail` event's caption is the narrator's `err` line (`line N: failure F: MESSAGE`). Reason: one sentence per event, one place that writes it; the narrator also keeps its own call depth and condition map in step.
- **P2 Positions.** A `Timeline` has `steps.len()` steps. A position `p` in `0..=steps.len()` means "the first `p` steps are applied". Position 0 is the state before any event: one frame (`start`), tables empty, cursor on `start`'s line. The page says `step p of M`. Reason: the viewer needs a state to go back to, and `start` has no `enter` event (spec §10).
- **P3 Depth.** `Step.depth` is the narrator's indent depth of the event: an `enter` and its `leave` carry the caller's depth, events inside the callee carry one more. `depth_at(0) = 0`, `depth_at(p) = steps[p-1].depth`. `over(p)` is the smallest `q > p` with `depth_at(q) <= depth_at(p)`, or `steps.len()` if none; `out(p)` is the smallest `q > p` with `depth_at(q) < depth_at(p)`, or `steps.len()` if none. Reason: from an `enter` step, `over` runs to its `leave`; from inside a call, `out` stops on the `leave`.
- **P4 Cursor (resolves D81's "running box").** `Cursor { line, feature, end }` says which source line is current and which chart shows the running box. `enter`: line is the callee's `feature` line, `feature` is the callee, so its `start` box lights; the call line is the new frame's `call_line` and is marked faintly. `leave`: the frame is popped; line is the event's line (the call line in the caller); `feature` is the callee that just returned and `end` is true, so that chart shows with its `end` box lit. Every other event: line is the event's line, `feature` is the top frame's feature, `end` is false. Reason: D81 says "the flowchart of the feature at the top of the stack" and also "`end` on a `leave` step", which only the returning callee has; this keeps both.
- **P5 Tables are places.** Tables are globals that `set`, `append`, `load` and `clear` change (spec §8), so a `Loc` has a root of `Frame(index)` or `Table(index)` (table index in declaration order). The design's `set (frame, path, …)` is widened to this. A name resolves to the top frame's variable if there is one, otherwise to a table (spec §3: a variable cannot reuse a table name). A `file load` is a `Set` of the whole table to the event's `values`; `clear` is a `Set` to the empty list; `save` changes nothing but the caption and cursor. A `load` event with no `values` (an old trace) is refused as unreadable: `the load event has no values`.
- **P6 Set paths.** A `set` event's `Loc` is `name` plus: the parsed `target` if present (split on ` of `, read right to left: `item N` is `Seg::Item(N)`, any other word is `Seg::Field(word)`, the last word must equal `name`), otherwise `item` then `field` (`field of item n of name` is `[Item(n), Field(f)]`). An event with `item` and no `from` is an append: the path ends in `Item(new count)`, the old value is none, apply pushes and undo pops. An event with no path and no `from` creates the variable at the end of the frame's list; undo removes it.
- **P7 Old values come from the model.** `old` in a `Set` is read from the model before applying, never from the event's `from`. Reason: `from` is absent on a first set and may be stale for a loop variable (P8); replays must return to the exact earlier state.
- **P8 Loops, markers and aliases.** A `loop` event sets the loop variable (create or replace) and, when the loop's list expression is a path the engine can resolve (a name, `field of`, `item N of` with N a number literal or a number variable, through any parens), sets the `Mark` for that list to `item = turn`. A range loop (`for each i from 1 to 5`) and a list that is not a path (a call result, `shown`) get no mark. The loop variable stands for the item (spec §17), so a `set` whose `Loc` is the loop variable or inside it also changes the walked list's item at the current turn, as a second `Set` in the same step, and the other way round (a change inside the walked item also changes the loop variable). A loop is open from its `loop` event until the first later event of the same frame whose line is outside `[loop line, last line of its body]`, or the frame's `leave`; closing it clears its mark and forgets its loop variable (`Change::Forget`, which keeps the variable's index so undo restores the order). The end of the trace closes nothing. Reason: spec §5 gives a loop variable a lifetime only inside its loop, and the trace has no event for a loop's end.
- **P9 Errors.** `StepError { line, kind, why }` with `line` the 1-based trace line (0 for a program fault) and `kind` `Unreadable` or `NoFit`. A line that does not decode, or a `check` with no condition at its line, or a `load` without `values`, is `Unreadable`. An event whose `line` is 0 or past the source's last line, an `enter` of a feature the program lacks, a `leave` that does not match the running feature (or pops `start`), and a change through a variable or item that is not there, is `NoFit`. A program with no `start` feature fails with line 0, `NoFit` and `the program has no feature start`. The CLI words them (task 20).
- **P10 Page data and charts.** Data JSON has the shape in task 15. Flowchart SVGs are not in the JSON: Rust writes each as an element in the HTML (`<div class="chart" data-feature="NAME">`) from `svg.rs`, whose text is already escaped (svg.rs:8), so the JavaScript only shows one chart and toggles classes and never builds markup. In the step page each chart's arrow marker id is `arrow-N` (N is the feature's index in source order) and its references use it, because a hidden chart's `#arrow` would otherwise be found first. Reason: honest "text only" for everything the program can influence.
- **P11 Escaping.** `json::string` escapes `"`, `\`, control characters, and `<`, `>`, `&` as `\u003c`, `\u003e`, `\u0026`; D83 names `\u003c`, the others are a safe superset. HTML text and attribute values (the title, a feature name in `data-feature`) pass through `html_escape` (`& < > " '`). The page is assembled by splitting the template once at its placeholders (`{{title}}`, `{{css}}`, `{{charts}}`, `{{data}}`, `{{model_js}}`, `{{view_js}}`), never by repeated replace, so a placeholder written in a program's text is never expanded. `style.css`, `model.js`, `view.js` and `page.html` contain no `</script`, no `<!--` and none of `http:`, `https:`, `fetch(`, `XMLHttpRequest`, `import(`, `innerHTML`, `outerHTML`, `insertAdjacentHTML`, `document.write`, `eval(`.
- **P12 Web files.** `model.js` ends with `if (typeof module !== "undefined") module.exports = {...}` so `node` can load it; in the page it defines `GlossModel` as a global. `view.js` takes `document` through a function (`GlossView.mount(doc, model, data)`) so a fake document can drive it under `node`.
- **P13 Node policy.** `node_policy(have_node: bool, in_ci: bool) -> NodePolicy { Run, Skip, Fail }`: `Run` if node exists; otherwise `Fail` when the `CI` environment variable is set, else `Skip`. A skip writes `SKIPPED: node not found; the step page's JavaScript was not run` straight to standard error (as `run_support::skip` does). CI installs node explicitly (`actions/setup-node@v4`, node 22) so a runner image change cannot turn the check into a failure by surprise.
- **P14 Command shape.** `--view` takes one value. It is accepted only by `step`; `--allow` with `step` is a usage error. `--view` is validated before the file is read: missing is `gloss step needs --view terminal or --view web`, any other value is `unknown view "X"; use --view terminal or --view web`, both status 3 on standard error with no usage text. Until M9b, `--view terminal` prints `gloss step --view terminal is not built yet` and returns 3; M9b replaces that line.
- **P15 Output.** The web view prints `Wrote NAME.step.html`, then `N steps` (`1 step` when N is 1). Above 100 000 steps it adds a third line, `the page is B bytes`. A trace with no events is a page with 0 steps.
- **P16 Freshness.** The trace is older than the source when its modified time is strictly earlier. Equal times pass. `gloss trace` writes the trace after the source was last saved, so it is never older.
- **P17 Step cases are trace cases.** Every `tests/step_cases/NAME.gloss` and `.trace` is a byte copy of the trace case `tests/trace_cases/NAME.*`, and a test asserts that. A trace case is run for real on Linux, so a step case's trace is the real one. `.steps` is the readable dump (task 10).
- **P18 State JSON.** `Model::dump` writes the model as the compact JSON of task 5. `model.js`'s state, after `JSON.parse`/`stringify`, must deep-equal it at every position, forwards and back. Key order is not compared.
- **P19 Hot paths.** `Timeline::build` is linear in events plus value sizes; `Model::apply` clones nothing but the changed spot. The page's data grows with steps, not steps times value size (D79). A list in a `Change::Set` is the changed spot only; a whole-list `set` carries the whole list.
- **P20 Appends of whole tables.** A `load` of a large table writes its rows into the trace and into the page data once. That is the cost D82 accepts.

## Rules for every PR

- **One PR at a time.** A task's branch is cut from the previous task's last branch, recorded on the `dispatched` line. Never stack PRs.
- **Size.** At most 200 changed lines (tests, cases and expected files included) and 10 files per branch. Estimates run about 40% low: a task whose estimate x 1.4 reaches 140 was already split below. Never trim comments or tests to fit; if a task still runs over, the controller splits it and records the split.
- **Every branch passes the verify gate on its own**, clippy included, and every earlier case passes unchanged.
- **Branches:** `m9a/tNN-<slug>`. **Pull requests:** draft (`gh pr create --draft`), merged with `gh pr merge <n> --rebase` on the owner's word.
- **Commits:** one per branch, ending with
  ```
  Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>
  Claude-Session: https://claude.ai/code/session_011uGukQR6EwQQdiSVNu4ERC
  ```
- **Verify gate:** `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`. A full `cargo test` starts OrbStack for the Linux runs; run `orb stop` after the last gate.
- **Reviews:** implementers and reviewers use `sonnet`. **Risky** tasks (first review on `opus`): 1, 5, 15, 18. Every re-review uses `sonnet`. The final whole-milestone review is `opus`.
- **Branch hygiene:** never delete a branch until `git cherry main <branch>` shows no `+` line, and check `git log main..<branch>` before any `branch -D`.
- **Files and removal.** Never run `rm` on a local machine, in a step or a test helper's setup. Hand tests use a fresh folder under `~/.gloss/scratch/m9a/<task>-<n>/` that nobody else uses. Test code removes its own temporary folders with `std::fs` through the existing `TempDir` (tests/run_support/mod.rs:313).

## Resource limits

- One agent at a time. One `cargo` at a time, in the foreground, with `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2` and a timeout of 600000 ms. This 8 GB machine has frozen under more.
- No background processes, `sleep`, polling loops, `du`, `rm`, `rm -rf` or bare `git stash`. The shell is zsh: use `command ls`.
- `node` runs one short script at a time, never a server and never a browser. Nothing here needs the network.
- Reviewers run targeted tests only (`cargo test --lib step::`, `cargo test --test NAME`). The implementer runs the full gate once per branch.

## Findings that shape this plan (at 56c83b12)

| # | Finding | Consequence |
|---|---|---|
| F1 | `node` v24.18.0 is on this machine (`command -v node` gives `/Users/such/.nvm/versions/node/v24.18.0/bin/node`). `ubuntu-latest` ships node, but `.github/workflows/ci.yml` does not name it | P13: the node check runs locally; CI gets `actions/setup-node@v4` in task 17 |
| F2 | The `file` event is written by `file_event(index, action)` (src/lower/trace.rs:275-308) for `clear`, `load` and `save` alike (src/lower/stmt.rs:158-178). It writes `rows` from word 0 of the table's list, then closes | Task 1 adds `values` for `load` only, from the table's list read again after `read_table` |
| F3 | `ev_value_from_slot(slot, &Ty)` writes any typed value with `json_value` (trace.rs:124); a table's list type is `Ty::List(Box::new(Ty::Record(table.record)))` (`type_desc` does the same for `Ty::Table`, list.rs:47) | No runtime change: task 1 only emits calls the runtime already has |
| F4 | Only 2 of the 50 trace cases load a table: `file_load_save` (`"rows":1`) and `file_missing` (`"rows":0`). Trace cases are compared byte for byte against a real run (tests/trace_cases.rs) and under `irsim` (src/irsim/trace_cases.rs); there is no bless mode, `.trace` files are hand-edited | Task 1 edits those two files and adds `file_load_rows`; `git diff --stat -- 'tests/trace_cases/*.out'` must stay empty |
| F5 | `Event::File { line, table, file, action, rows }` (src/trace/event.rs:139-146, decode at :234-246) is destructured by name in narrate.rs:152 and in event.rs's own tests. Unknown keys are ignored by `decode` | Task 2 adds `values: Option<Value>`; narrate.rs takes `..` |
| F6 | `Narrator::line` (narrate.rs:48-181) decodes, writes one sentence indented by its own depth, and keeps `depth` and the condition map. It returns `Err("event N: why")` for a bad line or a `check` with no condition on that line | P1: reuse it; strip `event N: ` for the engine's message |
| F7 | `set` carries `item`, `field` and, below the top level, `target` (spec §17 line 1163; the §10 table at spec/v0.md:646 does not list `target`). An `item` with no `from` is an append (narrate.rs:~240) | P6; the spec task also adds `target` to the §10 table row |
| F8 | The loop variable is an alias of the walked item: `set amount of e to 12` inside `for each e in expenses` changes `expenses` (tests/trace_cases/set_field_in_loop.*: the later `show expenses` has both amounts 12, and the trace has no `set expenses` event) | P8: the engine must mirror the change, or the list panel is wrong |
| F9 | A `loop` event is written at each turn start; nothing is written when a loop ends (src/lower/trace.rs:411) | P8: close loops by line range |
| F10 | `enter` and `leave` are written with `self.line`, the line of the call in the caller (trace.rs:424-462); `start` has neither; `ask` writes a `show` of the question first, then `ask`, which creates or replaces a text variable (spec §10, §5) | P4, and `ask`'s step only appends the answer to the output |
| F11 | `Checked` has private fields (`program`, `src`, `written`, `types`) that every module of the crate can read (src/lib.rs:59-66); `Checked::flowcharts` calls `flowchart::charts(&self.program, &self.written, &self.types, name)` (lib.rs:132) | Tasks 6 and 14 add `Checked::timeline` and `Checked::step_page` the same way; no new public field |
| F12 | `flowchart::charts` builds `graph::graph(f, src, types)`, then `svg::svg(&title, &g, &layout::layout(&g))` (flowchart/mod.rs:15-32). `Node` has `shape`, `label`, `line`, `calls` (graph.rs:19-26). The end box's `line` is the last body line (graph.rs:294) and can equal the last statement's `line` | Task 14: the end box also gets `data-end="1"`, and the JavaScript looks it up by that, not by line |
| F13 | `svg::svg` writes each shape as one `<rect …/>` or `<polygon …/>` line (svg.rs:44-71) and has tests that pin whole files; `tests/flowchart_cases/` (19 files, floor `MIN_FLOWCHART_CASES = 7`) pin every byte | Task 14 adds a flag with the same output when off |
| F14 | Statement and condition `line` numbers are original file lines (the flowchart indexes `written` by them, mod.rs:23); `Source::line_count` and `Source::line` exist (src/source.rs:39-46). `Stmt.line` is the first line only (ast/stmt.rs:34) | Task 8 computes a loop's last line as the largest `line` of any statement or condition nested in it |
| F15 | `cli::run` dispatches on `COMMANDS` (cli.rs:29); `parse_args` returns `(command, file, allow)` and treats any flag other than `--allow` as a usage error (cli.rs:36-52); `flowchart` writes with `write_atomically(&target, bytes, Some(0o644))` and prints `Wrote NAME` (cli.rs:170-185); `trace` finds its file with `path.with_extension("trace")` (cli.rs:360) | Tasks 19 and 20: `with_extension("step.html")`, same writer |
| F16 | Sweep floors live in `tests/*_sweep.inc` as `MIN_*` consts (`MIN_TRACE_CASES = 50`, trace_sweep.inc:5) and each harness asserts `found >= MIN` | Task 10: `MIN_STEP_CASES` in `tests/step_sweep.inc` |
| F17 | `tests/cli.rs` runs the real binary with `CARGO_BIN_EXE_gloss` and a `TempFile` per test (cli.rs:8-60); `src/cli.rs` has unit tests with a `FakePrompt` (cli.rs:546-569) | Tasks 19, 20 use both |
| F18 | The spec's §10 trace example is pinned to the `spec_trace` case by `tests/spec_examples.rs:691`; §11's "All commands" table is spec/v0.md:746-756, its options list :760-781; §15's last sentence is spec/v0.md:977; README's command table is README.md:280-290, its layout table README.md:340-366 | Tasks 27, 28 |
| F19 | There is no `src/step/`, `tests/step_cases/`, `tests/step_*` or `web` folder yet | New files only, except the hook points above |

## File map

| File | Responsibility | Tasks |
|---|---|---|
| `src/lower/trace.rs`, `tests/trace_cases/*` | The `values` key and its cases | 1, 13 |
| `src/trace/event.rs`, `src/trace/narrate.rs` | Decode `values`; narrator ignores it | 2 |
| `src/step/mod.rs`, `src/step/model.rs` | `Value` reuse, `Loc`, `Change`, `Model`, apply and undo | 3, 4 |
| `src/step/json.rs` | JSON writers, escaping, `Model::dump` | 5 |
| `src/step/build.rs` | `Timeline::build`, captions, calls, sets, loops | 6, 7, 8 |
| `src/step/nav.rs` | `depth_at`, `over`, `out` | 9 |
| `src/step/dump.rs`, `tests/step_cases.rs`, `tests/step_sweep.inc`, `tests/step_cases/*` | Readable dump, step cases, floor | 10 to 13 |
| `tests/step_sweep.rs` | Replay of every trace case | 9 |
| `src/flowchart/{mod,svg}.rs` | `StepChart`, marked SVG | 14 |
| `src/step/data.rs` | Page data JSON | 15 |
| `src/step/web/model.js`, `tests/step_web/check.js`, `tests/step_web.rs`, `.github/workflows/ci.yml` | The page's model under `node` | 16, 17 |
| `src/step/page.rs`, `src/step/web/{page.html,style.css,view.js}` | One file, escaping | 18 |
| `src/cli.rs`, `src/lib.rs`, `tests/cli.rs` | `gloss step` | 19, 20 |
| `src/step/web/view.js`, `src/step/web/style.css`, `tests/step_web/view_check.js` | The view | 21 to 26 |
| `spec/v0.md`, `README.md` | Docs | 27, 28 |

---

### Task 1: The `load` event carries its rows (`m9a/t01-load-values`) - risky

**Files:** `src/lower/trace.rs` (`file_event`), `tests/trace_cases/file_load_save.trace`, `tests/trace_cases/file_missing.trace`, new case `tests/trace_cases/file_load_rows.{gloss,trace,out}` with `file_load_rows.files/rows.csv`, `tests/trace_sweep.inc` (`MIN_TRACE_CASES` 50 to 51).

**Interfaces:**
- Consumes: `Lowerer::load_table(index)` (table.rs:77), `ev_value_from_slot(slot, &Ty)`, `ev_key`, `ev_close`, `new_temp`.
- Produces: `file_event(index, action)` keeps its signature. For `action == "load"` it writes `,"values":` and the table's list as a typed value after `rows`, before the closing `}`. `save` and `clear` events are byte for byte as before.
- New text of a load event: `{"line":8,"event":"file","table":"expenses","file":"expenses.csv","action":"load","rows":1,"values":{"list":[{"record":"Expense","fields":{"name":{"text":"Tea"},"amount":{"number":"1"}}}]}}`.

- [ ] **Step 1: failing tests (re-record first).**
  - Edit the two `.trace` files to the new text: `file_load_save` (one row), `file_missing` (`"values":{"list":[]}`).
  - Add `file_load_rows`: a table of `Expense` (text, number) with `rows.csv` of three rows, one text holding `"` and a comma (`"a ""b"", c"`) and one empty text. The program is `load rows`, `show count of rows`. Its `.trace` is written by hand from the CSV and its `.out` is the narration (`line 6: loaded rows from rows.csv (3 rows)` and the `show` text). The `.out` must be exact.
  - `tests/trace_cases.rs` (Linux, real run) and `src/irsim/trace_cases.rs` (irsim) now fail on all three.
- [ ] **Step 2: emit.** In `file_event`, for `"load"`: after the `rows` slot is stored, also store the list address in a temp (`load_table(index)`, `StoreSlot`), write `rows` from it as today, then `ev_key("values")` and `ev_value_from_slot(list, &Ty::List(Box::new(Ty::Record(table.record.clone()))))`. Nothing else changes; a real or test build still emits nothing (`self.mode != Mode::Trace` returns first).
- [ ] **Step 3: verify.**
  - `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo test --lib irsim::trace_cases` and `cargo test --test trace_narration` pass (the narrator ignores unknown keys, F5).
  - `git diff --stat main -- 'tests/trace_cases/*.out'` lists only the new `file_load_rows.out`.
  - Full gate once. Commit `Write the loaded rows into the load event`.

**Fail-proof:** writing `values` for `save` and `clear` too passes the `file_load_save` load line but breaks its `save` line and `file_clear`; those cases are in the sweep. Writing the rows before the load runs gives `[]` for a table with rows: `file_load_rows` has three rows. Skipping JSON escaping is impossible (`json_value` does it), but a hand-written `.trace` that is wrong would pass nothing: the real Linux run and `irsim` both compare it.
**Estimate:** ~55 lines (about 25 of code).

### Task 2: The decoder reads `values` (`m9a/t02-decode-values`)

**Files:** `src/trace/event.rs` (`Event::File`, `decode`, tests), `src/trace/narrate.rs` (the `Event::File` arm).

**Interfaces:**
- Produces: `Event::File { line: u32, table: String, file: String, action: FileAction, rows: i64, values: Option<Value> }`. `values` is `Some(Value::List(..))` when the key is present and a list, `None` when absent. A key that is there but not a typed value is an error naming it (`optional(p, "values", decode_value)`). Decoding a `values` that is not a list is `key "values" must be a list`.
- narrate.rs matches `Event::File { line, table, file, action, rows, .. }`; the sentence is unchanged.

- [ ] **Step 1: failing tests** in `event.rs`: `a_load_event_decodes_its_values` (two rows, one record each), `a_file_event_without_values_still_decodes` (the old text), `values_must_be_a_list` (`{"number":"1"}` gives the error), and every line of every recorded trace still decodes (`every_line_of_every_recorded_trace_decodes`, raise its `files >= 44` check to `>= 51`). Existing `file` expectations gain `values: None`.
- [ ] **Step 2-3.** Implement, run `cargo test --lib trace::`, `cargo test --test trace_narration`, the gate. Commit `Decode the loaded rows of a load event`.

**Fail-proof:** a decoder that requires `values` fails `a_file_event_without_values_still_decodes` and every `save` or `clear` line in the sweep. A decoder that reads `values` as a plain `Json` array and skips the type check passes the positive test; `values_must_be_a_list` and the nested-record test catch it.
**Estimate:** ~60 lines.

### Task 3: Model types and value paths (`m9a/t03-model-types`)

**Files:** `src/step/mod.rs` (new), `src/step/model.rs` (new), `src/lib.rs` (`pub mod step;`).

**Interfaces:**
- Produces, in `src/step/model.rs`, all `#[derive(Clone, Debug, PartialEq)]`:
  ```rust
  pub use crate::trace::event::Value;
  pub enum Root { Frame(usize), Table(usize) }
  pub enum Seg { Item(usize), Field(String) }                 // Item is 1-based, as in the trace
  pub struct Loc { pub root: Root, pub name: String, pub path: Vec<Seg> }
  pub struct Cursor { pub line: u32, pub feature: String, pub end: bool }
  pub struct Frame { pub feature: String, pub call_line: Option<u32>, pub vars: Vec<(String, Value)> }
  pub struct Mark { pub frame: usize, pub at: Loc, pub item: usize }
  pub struct Cond { pub line: u32, pub text: String, pub values: Vec<(String, Value)>, pub result: bool }
  pub struct OutLine { pub text: String, pub answer: bool }
  pub struct Failure { pub failure: i64, pub message: String }
  pub enum Change {
      Line { old: Cursor, new: Cursor },
      Push(Frame),                       // forward pushes, undo pops
      Pop(Frame),                        // forward pops (the frame as it was), undo pushes it back
      Set { at: Loc, old: Option<Value>, new: Value },
      Forget { frame: usize, index: usize, name: String, old: Value },
      Marker { frame: usize, at: Loc, old: Option<usize>, new: Option<usize> },
      Condition { old: Option<Cond>, new: Cond },
      Output(OutLine),                   // forward appends, undo removes the last
      Fail(Failure),
  }
  pub struct Model {
      pub cursor: Cursor, pub frames: Vec<Frame>, pub tables: Vec<(String, Value)>,
      pub marks: Vec<Mark>, pub condition: Option<Cond>, pub output: Vec<OutLine>,
      pub fail: Option<Failure>,
  }
  impl Model {
      pub fn new(start_line: u32, tables: &[String]) -> Model;   // P2: one `start` frame, empty lists
      pub fn value(&self, at: &Loc) -> Option<&Value>;
      pub(crate) fn put(&mut self, at: &Loc, v: Option<Value>) -> Result<(), String>;
  }
  ```
- `value` follows the path: `Item(n)` into `Value::List` (1-based), `Field(f)` into `Value::Record`. `put(at, Some(v))` replaces the spot, or creates the variable at the end of its frame's list (empty path, absent name), or pushes onto a list when the last segment is `Item(len+1)`. `put(at, None)` removes: the last item of a list (only when `Item(len)`), or a variable. A path through something that is not there is `Err("no <what> at <path as Gloss writes it>")`, with the path written as `item 2 of item 1 of grid`.
- `mod.rs` declares `pub mod model;` and re-exports its types; the later modules are declared by the tasks that add them.

- [ ] **Step 1: failing tests** (unit, `model.rs`): `a_new_model_has_one_start_frame_and_empty_tables`; `value_follows_items_and_fields`; `put_replaces_creates_and_appends`; `put_none_removes_a_variable_and_the_last_item`; `put_through_a_missing_item_names_the_path` (`no item 5 of grid`).
- [ ] **Step 2-3.** Implement, `cargo test --lib step::model`, gate. Commit `Add the step model's types and value paths`.

**Fail-proof:** a `put` that clones the whole frame to change one field passes every value test but is the P19 violation; `put_replaces_creates_and_appends` also asserts the other variables' addresses are untouched by holding no clone (it compares a 10 000-item list's pointer, `as_ptr`, before and after changing another variable). A 0-based `Item` passes self-made tests and fails against the trace's 1-based items: the test uses `item 1` of a one-item list.
**Estimate:** ~90 lines.

### Task 4: Apply and undo (`m9a/t04-apply-undo`)

**Files:** `src/step/model.rs`.

**Interfaces:**
- Produces: `impl Model { pub fn apply(&mut self, c: &Change) -> Result<(), String>; pub fn undo(&mut self, c: &Change) -> Result<(), String>; }`. `undo` of `c` after `apply(c)` returns the model to a `PartialEq`-equal value. `Forget` removes `vars[index]` of `frames[frame]` (forward) or reinserts `(name, old)` at `index` (undo). `Marker` sets, replaces or removes the entry for `(frame, at)`; marks keep insertion order, and undo of a removal puts the mark back at its old index (the `Change` does not carry it, so `apply` of a clearing `Marker` records nothing extra: the marks list is searched by `(frame, at)` and a re-add appends. Marks are therefore compared as a set in `dump` (task 5 sorts them)).
- `Line` sets `cursor`; `Condition` sets `condition` (undo restores `old`); `Fail` sets `fail` (undo sets `None`).

- [ ] **Step 1: failing tests:** one forward-then-back test for each of the nine `Change` variants on a hand-built model, asserting `==` after undo; `a_pop_gives_the_frame_back_exactly` (vars and call line); `undo_in_reverse_order_restores_a_sequence` (push, set, set, forget, output, then undo all); `apply_reports_a_missing_variable` (a `Set` with a `Loc` whose name is absent and path non-empty is `Err`).
- [ ] **Step 2-3.** Implement; gate. Commit `Apply and undo a step's changes`.

**Fail-proof:** an `undo` of `Pop` that pushes a fresh empty frame passes the cursor and output tests; `a_pop_gives_the_frame_back_exactly` compares the variables. An `undo` of `Forget` that appends instead of inserting at `index` passes one-variable tests; the sequence test forgets a middle variable.
**Estimate:** ~90 lines.

### Task 5: JSON writers and the state dump (`m9a/t05-json`) - risky

**Files:** `src/step/json.rs` (new), `src/step/mod.rs` (`mod json;`, `pub use json::...` only what later tasks need).

**Interfaces:**
- Produces (all append to a `&mut String`, compact, no spaces):
  ```rust
  pub(crate) fn string(out: &mut String, s: &str);          // "…" with P11 escapes
  pub(crate) fn value(out: &mut String, v: &Value);         // the trace's value forms: {"number":"3"}, {"text":"a"}, {"truth":"yes"}, {"list":[…]}, {"record":"R","fields":{…}}, {"nothing":"T"}
  pub(crate) fn loc(out: &mut String, l: &Loc);             // [["f",1]|["t",0],"name",[["i",2],["f","amount"]]]
  pub(crate) fn cursor(out: &mut String, c: &Cursor);       // [line,"feature",0|1]
  pub(crate) fn frame(out: &mut String, f: &Frame);         // {"f":"gcd","c":8|null,"v":[["a",VALUE],…]}
  pub(crate) fn cond(out: &mut String, c: &Cond);           // [line,"text",[["name",VALUE],…],0|1]
  pub(crate) fn out_line(out: &mut String, o: &OutLine);    // ["text",0|1]
  impl Model { pub fn dump(&self) -> String }
  ```
- `Model::dump` is `{"cursor":CURSOR,"frames":[FRAME…],"tables":[["name",VALUE]…],"marks":[[frame,LOC,item]…],"cond":COND|null,"out":[OUT…],"fail":null|[failure,"message"]}`, marks sorted by `(frame, loc as written)` so the order of adding does not matter.
- `string` writes `\"`, `\\`, `\n`, `\r`, `\t`, `\b`, `\f`, every other control character below U+0020 as `\u00XX`, and `<`, `>`, `&` as `\u003c`, `\u003e`, `\u0026`. Everything else, including non-ASCII, is written as is.

- [ ] **Step 1: failing tests:**
  - `string_escapes_markup_and_controls`: input `</script><!-- a&b "q" \ \u{1}` gives exactly `"\u003c/script\u003e\u003c!-- a\u0026b \"q\" \\ \u0001"`.
  - `no_output_ever_contains_a_raw_angle_bracket`: for text made of every ASCII byte and of `</script>`, `<!--`, `]]>`, the writer's output has no `<`, `>` or `&`.
  - `values_round_trip_through_the_trace_decoder`: for each value form, `json::value` output with the three `\u00XX` escapes undone parses with `trace::json::parse` and `decode_value` back to the same `Value`.
  - `dump_of_a_new_model_is_exact` (one literal) and `dump_sorts_marks`.
- [ ] **Step 2-3.** Implement, gate. Commit `Write the step model as JSON with markup escaped`.

**Fail-proof:** escaping only `<` passes the `<` tests; the `>`/`&` assertion in `no_output_ever_contains_a_raw_angle_bracket` catches a half-done writer. A writer that escapes only in `string` but writes record or field names raw passes value tests with ordinary names; the test builds a `Value::Record` whose name and field name come from the same hostile text (identifiers cannot, but `Value` is a plain type and the engine must not trust it).
**Estimate:** ~95 lines.

### Task 6: The builder: calls, output, checks, files, failures (`m9a/t06-build`)

**Files:** `src/step/build.rs` (new), `src/step/mod.rs` (`Step`, `FeatureInfo`, `Timeline`, `StepError`, `ErrorKind`), `src/lib.rs` (`Checked::timeline`).

**Interfaces:**
- Produces, in `mod.rs`:
  ```rust
  pub struct Step { pub caption: String, pub line: u32, pub depth: usize, pub changes: Vec<Change> }
  pub struct FeatureInfo { pub name: String, pub line: u32 }
  pub struct Timeline { pub steps: Vec<Step>, pub features: Vec<FeatureInfo>, pub tables: Vec<String>, pub source: Vec<String> }
  #[derive(Debug, PartialEq)] pub enum ErrorKind { Unreadable, NoFit }
  #[derive(Debug, PartialEq)] pub struct StepError { pub line: usize, pub kind: ErrorKind, pub why: String }
  impl Timeline {
      pub fn build(program: &Program, source: &Source, trace: &str) -> Result<Timeline, StepError>;
      pub fn initial(&self) -> Model;     // Model::new(start's line, &self.tables)
  }
  ```
  `source` is `Checked.written` (P-F14); `Timeline.source` holds its lines. `features` is the program's features in source order; `tables` the table names in declaration order.
- `Checked::timeline(&self, trace: &str) -> Result<step::Timeline, step::StepError>` calls `Timeline::build(&self.program, &self.written, trace)`.
- `build` keeps a working `Model`, applies each change as it creates it (`Model::apply`, an `Err` becomes `NoFit`), and stores the change list. Per event it makes `Change::Line` first (P4).
- This task handles `enter`, `leave`, `show`, `ask`, `check`, `file`, `fail`; `set` and `loop` events return `StepError { kind: NoFit, why: "set events are not handled yet" }` until tasks 7 and 8 (and are never merged in that state: this task's tests use only the other events).
  - `enter`: `Push(Frame { feature, call_line: Some(event line), vars: inputs })`; cursor per P4; `NoFit` if the feature is not in the program.
  - `leave`: `Pop(frame)` then the cursor of P4; `NoFit` if the top frame's feature differs from the event's or the top frame is `start`. (Open-loop closing joins in task 8.)
  - `show`: `Output(OutLine { text, answer: false })`. `ask`: a `Set` of text variable `name` (create or replace) and `Output(OutLine { text: answer, answer: true })`.
  - `check`: `Condition { old, new: Cond { line, text: condition, values, result } }`.
  - `file`: P5.
  - `fail`: `Fail(Failure { failure, message })`.
- Depth per P3. A `Step`'s `line` is the event's line.

- [ ] **Step 1: failing tests** (unit, `build.rs`, small programs written inline with `check_program`): `a_call_pushes_and_pops_a_frame` (cursor and `call_line` per P4), `a_leave_shows_the_callee_chart_with_its_end_box`, `show_and_ask_add_output_lines`, `a_check_sets_the_condition`, `a_load_sets_the_table_to_its_values_and_a_clear_empties_it` (P5), `a_load_without_values_is_unreadable`, `a_fail_sets_the_failure`, `captions_are_the_narrators_sentences` (`line 3: calling gcd with a = 48, b = 36`, a show caption is `line 8: shows "gcd is 12"`, a fail caption is `line 2: failure 4: no`), the error cases of P9 (`line 0`, an unknown feature, a mismatched leave, a `check` with no condition, a line that is not JSON: its `StepError.line` is that trace line's number).
- [ ] **Step 2-3.** Implement; the gate. Commit `Build the step timeline for calls, output, checks and files`.

**Fail-proof:** a caption built by copying the narrator's `format!` strings passes these tests and drifts the day the narrator changes; `captions_are_the_narrators_sentences` is paired with the sweep in task 9, which asserts that for every trace case and event the caption equals the narrator's own output for that line (the sweep calls `Narrator::line` itself). A `leave` that pops without checking the feature passes well-formed traces; the mismatch test catches it.
**Estimate:** ~100 lines.

### Task 7: The builder: `set` events (`m9a/t07-build-set`)

**Files:** `src/step/build.rs`.

**Interfaces:**
- Consumes: P5 and P6. Produces: a `Set` event becomes `Change::Set { at, old, new }`, `at` per P6, `old` from the model (P7), `new` the event's `to`.
- `fn parse_target(target: &str, name: &str) -> Result<Vec<Seg>, String>`: `"item 2 of item 1 of grid"` with `name = "grid"` gives `[Item(1), Item(2)]` (outermost first); a last word other than `name` is `Err("the target does not end in its name")`.
- `fn resolve(&self, name: &str) -> Option<Root>`: the top frame's variable, else a table.
- An append at `target`: `at.path = parse_target(..) ++ [Item(item)]`, `old = None`.

- [ ] **Step 1: failing tests:** `a_first_set_creates_the_variable_in_order` (a, then b, then a again: order stays a, b); `a_field_set_changes_only_the_field`; `an_item_set_with_a_field_is_field_of_item`; `a_target_path_is_read_outermost_first` (the `nested_grid` events); `an_append_pushes_and_its_undo_pops` (with and without `target`, and to a table); `a_set_through_a_missing_item_is_nofit` (`item 5 of grid` of a two-item list, the trace line number reported); `a_set_of_an_unknown_name_with_a_path_is_nofit`; `the_old_value_is_the_models_not_the_events` (an event whose `from` is wrong still records the model's old value).
- [ ] **Step 2-3.** Implement; the gate. Commit `Turn set events into changes at their path`.

**Fail-proof:** reading `old` from the event's `from` passes every honest trace and breaks undo exactness for a stale `from`; `the_old_value_is_the_models_not_the_events` is the test. Parsing `target` left to right builds `[Item(2), Item(1)]`, which is the wrong spot and still "works" on a symmetric grid: the `nested_grid` test uses `item 2 of item 1` on a 2x3 grid where the two orders differ.
**Estimate:** ~90 lines.

### Task 8: The builder: loops, markers and aliases (`m9a/t08-build-loops`)

**Files:** `src/step/build.rs`.

**Interfaces:**
- Produces, inside `Builder` (private): `open: Vec<Vec<OpenLoop>>` (one list per frame) with `struct OpenLoop { var: String, first: u32, last: u32, list: Option<Loc>, turn: usize }`.
- `fn body_last_line(stmts: &[Stmt]) -> u32`: the largest `line` of any statement or condition in the body, recursively (`If` branches and `otherwise`, nested loops, `ExprKind` conditions). Statements come from the program's `FeatureDecl.body`; a loop is found by its `line`.
- `fn list_loc(&self, e: &Expr) -> Option<Loc>`: P8's rule (`Paren` stripped; `Name` through `resolve`; `FieldOf`; `ItemOf` with a `Number` literal or a number variable as position).
- A `loop` event: close the loops of this frame the event's line has left, then `Set` the variable (create or replace), then `Marker { frame, at: list, old, new: Some(turn) }` if `list` resolves. The first turn is told by there being no open loop with this `var` and `first == line` in this frame.
- Closing a loop emits `Marker { new: None }` and `Forget`, in that order, before the step's other changes. A `leave` closes every open loop of the frame it pops, before its `Pop`. Any event in a frame (not only `loop`) first closes the loops of that frame whose range its line is outside.
- Aliases (P8): a `Set` whose `Loc` is the loop variable or inside it also emits a `Set` on the walked item (`list.path ++ [Item(turn)] ++ rest`), and a `Set` whose `Loc` is the walked list's item `turn` or inside it also emits a `Set` on the loop variable. Never both for one change.

- [ ] **Step 1: failing tests:** `a_loop_sets_its_variable_and_marks_the_turn` (`loop_list`); `the_mark_moves_each_turn_and_is_cleared_at_the_loop_end`; `the_loop_variable_is_forgotten_at_the_loop_end_keeping_its_place` (a later variable stays after the earlier ones; undo restores the order); `a_range_loop_has_no_mark`; `a_walked_call_result_has_no_mark`; `a_nested_loop_clears_the_inner_mark_each_outer_turn`; `a_leave_closes_open_loops_before_it_pops`; `a_set_through_the_loop_variable_changes_the_walked_item_too` (the `set_field_in_loop` events: after the loop the table's item 1 and 2 both read 12, and the walked list's items change on the same step as the loop variable); `a_change_of_the_walked_item_by_position_changes_the_loop_variable`; `a_loop_over_item_i_of_a_grid_marks_that_row` (position is a variable holding a number).
- [ ] **Step 2-3.** Implement; the gate. Commit `Track loops with markers, aliases and scope`.

**Fail-proof:** a builder without aliases passes every test about the loop variable alone; `a_set_through_the_loop_variable_changes_the_walked_item_too` fails because the list still holds 10 and 3. A builder that never closes loops passes the first test and leaves the variable in the frame forever: the loop-end test reads the frame's variable list. A builder that closes on `line > last` for the *next event of any frame* clears an outer loop when a call's inner events run; `a_call_inside_a_loop_keeps_the_mark` (events of a callee, then back) catches it. Add that test.
**Estimate:** ~100 lines.

### Task 9: Navigation and the replay sweep (`m9a/t09-nav-sweep`)

**Files:** `src/step/nav.rs` (new), `src/step/mod.rs` (`mod nav;`), `tests/step_sweep.rs` (new).

**Interfaces:**
- Produces: `impl Timeline { pub fn depth_at(&self, pos: usize) -> usize; pub fn over(&self, from: usize) -> usize; pub fn out(&self, from: usize) -> usize; }`, per P3. `from` above `steps.len()` is clamped.
- `tests/step_sweep.rs`: for each trace case (`trace_sweep` from `trace_sweep.inc`, as `tests/trace_narration.rs` does) build the timeline from the case's `.gloss` and `.trace`; then
  1. apply every step forward, collecting `Model::dump` at each position;
  2. apply every step's changes in reverse order backwards, asserting each position's dump equals the forward one and the final model equals `timeline.initial()` (`==`, and the dump strings);
  3. for each step, `step.caption` equals the narrator's own line for that event (the test runs a second `Narrator` over the raw trace and trims it; for `show` and `fail` events it applies P1's rule), and `step.line` equals the event's `line`;
  4. `over` and `out` are in `p..=n`, never equal to `p` unless `p == n`, and `over(p) <= out(p)` is false only where `out` has no answer (`n`).
  A case that fails to build is a test failure naming the case and the `StepError`. The test asserts it built `>= MIN_TRACE_CASES` timelines.
- Unit tests in `nav.rs` on the `call_recursion` events: `over` from the first `enter` is the position of the last `leave` of that call; `out` from inside the second call is the position of that call's `leave`; `over` at the last position is itself.

- [ ] **Step 1-3.** Write the tests, run `cargo test --lib step::nav` and `cargo test --test step_sweep`; fix what they find in tasks 6 to 8's code (a fix here is part of this task and its size). Gate. Commit `Replay every trace case forwards and back`.

**Fail-proof:** a sweep that only applies forward passes an `undo` that is wrong; step 2 asserts every intermediate dump. A sweep over a single hand-picked program passes while real traces fail: it covers all 50+ cases, and `compared >= MIN_TRACE_CASES` stops a silently empty sweep.
**Estimate:** ~100 lines.

### Task 10: The readable dump and the step-case harness (`m9a/t10-step-cases`)

**Files:** `src/step/dump.rs` (new), `src/step/mod.rs`, `tests/step_sweep.inc` (new: `MIN_STEP_CASES`, `step_case_sweep`), `tests/step_cases.rs` (new), `tests/step_cases/loop_list.{gloss,trace,steps}`, `tests/step_cases/nested_grid.{gloss,trace,steps}`.

**Interfaces:**
- Produces: `impl Timeline { pub fn steps_dump(&self) -> String }`, one block per step:
  ```
  step 2 depth 0 line 3: line 3: price is 150
    cursor 2 start -> 3 start
    set f0.price: none -> {"number":"150"}
    marker f0.prices: none -> 1
  ```
  `f0` is `Frame(0)`, `t0` is `Table(0)`; a path is written as Gloss writes it (`amount of item 2 of f0.expenses`); values with `json::value`; the other changes as `push gcd call 8 a={"number":"48"}`, `pop gcd`, `forget f0.price`, `condition line 5: b is 0 = no`, `output "150"` or `answer "Bo"`, `fail 4: message`. The dump of a timeline ends with a newline and has a first line `steps N`.
- `tests/step_sweep.inc`: `const MIN_STEP_CASES: usize = 2;` (raised by tasks 11 to 13), and `step_case_sweep(dir) -> Result<Vec<PathBuf>, String>`: the `.gloss` programs, an error naming every file that is not `.gloss`, `.trace` or `.steps`, or that has no `.trace` or `.steps`.
- `tests/step_cases.rs`: for each case, build and compare `steps_dump()` with `.steps` exactly (`GLOSS_BLESS=1` rewrites and then fails, as `flowchart_cases.rs` does); assert P17: the `.gloss` and `.trace` equal the same-named files in `tests/trace_cases/` byte for byte; assert `found >= MIN_STEP_CASES`; sweep rejects a stray file (a test with a `TempDir`).

- [ ] **Step 1: failing tests** as above, with the two cases' `.steps` written by hand from the traces (they are the readable expected change lists; the author checks each by eye against the narration) and then confirmed with a bless run that changes nothing.
- [ ] **Step 2-3.** Implement; the gate. Commit `Add the step dump and the first step cases`.

**Fail-proof:** a `.steps` made only by blessing records whatever the engine does, wrong or right: each case's `.steps` is written by hand first and a bless run must be a no-op. A case that drifts from its trace case passes alone and breaks in the real run: the byte-equality assertion.
**Estimate:** ~100 lines (the cases are about 45 of them).

### Task 11: Step cases: calls and fields in loops (`m9a/t11-cases-calls`)

**Files:** `tests/step_cases/call_recursion.*`, `tests/step_cases/set_field_in_loop.*`, `tests/step_sweep.inc` (`MIN_STEP_CASES` 4).

- [ ] **Steps:** copy each program and trace from `tests/trace_cases/`, write `.steps` by hand, check with a bless run that changes nothing, raise the floor, gate. Commit `Add step cases for recursion and loop aliases`.

**Fail-proof:** `set_field_in_loop.steps` must show the `set` of `e` and the `set` of `item 1 of f0.expenses` in one step; an engine without aliases cannot match it. `call_recursion.steps` must show three `push gcd` and the `leave` steps popping with the cursor's `end` flag; an engine that keeps the callee's frame on leave cannot.
**Estimate:** ~100 lines.

### Task 12: Step cases: input, failure and loading (`m9a/t12-cases-io`)

**Files:** `tests/step_cases/ask_then_set.*`, `tests/step_cases/fail_item.*`, `tests/step_cases/file_load_rows.*` (and its `.files/rows.csv` is not needed: step cases never run), `tests/step_sweep.inc` (`MIN_STEP_CASES` 7).

- [ ] **Steps:** as task 11. `file_load_rows.steps` shows the table `Set` from an empty list to the three rows (`t0.rows: {"list":[]} -> …`), with the hostile text `"a ""b"", c"` written as the escaped JSON text. Commit `Add step cases for ask, failure and load`.

**Fail-proof:** an engine that ignores `values` shows the table empty after `load`; `file_load_rows.steps` has the three rows. An engine that drops the `fail` step's change leaves no failure; `fail_item.steps` has `fail 3: …`.
**Estimate:** ~100 lines.

### Task 13: Step cases: lists of records, `repeat while`, markup (`m9a/t13-cases-more`)

**Files:** `tests/step_cases/nested_linked_list.*`, `tests/step_cases/check_repeat_while.*`, `tests/step_cases/show_markup.*`; the same three added to `tests/trace_cases/` (`show_markup` is new there: `.gloss`, `.trace`, `.out`; the two others already exist), `tests/trace_sweep.inc` (`MIN_TRACE_CASES` 52 after task 1's 51), `tests/step_sweep.inc` (`MIN_STEP_CASES` 10).

**Interfaces:** `show_markup.gloss` is `feature start\n  show "</script><b>x"\n`; its `.trace` is `{"line":2,"event":"show","text":"</script><b>x"}\n` (the narrator and a real run write `<` raw) and its `.out` is `</script><b>x\n`.

- [ ] **Steps:** as task 11; the real Linux run of the new trace case is what proves its `.trace`. Commit `Add step cases for linked lists, loops and markup`.

**Fail-proof:** `show_markup` is the program every later escaping test uses; a `.trace` that is not the real one would make those tests pass on a lie, so it is a trace case first (Linux and `irsim` compare it).
**Estimate:** ~100 lines.

### Task 14: Flowchart SVG for the step page (`m9a/t14-chart-lines`)

**Files:** `src/flowchart/svg.rs`, `src/flowchart/mod.rs`.

**Interfaces:**
- Produces: `pub(crate) struct StepChart { pub feature: String, pub line: u32, pub svg: String }` and `pub(crate) fn step_charts(program: &Program, src: &Source, types: &TypeInfo, name: &str) -> Vec<StepChart>`, one per feature in source order (`line` is the feature's `FeatureDecl.line`).
- `svg.rs`: `pub(crate) fn svg(title, g, l) -> String` is unchanged and calls `render(title, g, l, None)`. New `pub(crate) fn render(title: &str, g: &Graph, l: &Layout, step: Option<usize>) -> String`. With `Some(n)`: every box's shape element (`rect` or `polygon`) gets ` data-line="L"` (the node's `line`) before its `fill`, an end box also gets ` data-end="1"`, and the marker's id and its `marker-end` use `arrow-n` (P10). With `None` the bytes are exactly today's.

- [ ] **Step 1: failing tests:** `the_plain_svg_is_unchanged` (the whole expected strings already in svg.rs's tests still pass, plus `tests/flowchart_cases` untouched); `a_step_chart_marks_every_box_with_its_line` (a program with an `if`, a loop and a call: every shape has `data-line`, equal to the source line the box holds; only the end box has `data-end`); `a_decision_keeps_its_polygon_with_data_line`; `two_step_charts_use_different_marker_ids`; `a_step_chart_differs_from_the_plain_one_only_in_those_attributes` (remove the attributes and rename the marker: bytes equal).
- [ ] **Step 2-3.** Implement; `cargo test --lib flowchart::`, `cargo test --test flowchart_cases`, the gate (it also runs every `gloss flowchart` golden). Commit `Draw the step page's flowcharts with a line on each box`.

**Fail-proof:** adding `data-line` always passes the new test and fails the 19 flowchart goldens and the unit test with the whole string; that is why both run. An end box found by `data-line` alone lights two boxes when the last statement is the feature's last line: `a_step_chart_marks_every_box_with_its_line` uses that program and asserts exactly one `data-end`.
**Estimate:** ~70 lines.

### Task 15: The page's data JSON (`m9a/t15-data`) - risky

**Files:** `src/step/data.rs` (new), `src/step/mod.rs`.

**Interfaces:**
- Produces: `impl Timeline { pub fn data_json(&self, title: &str) -> String }`, compact, with this shape (all text through `json::string`):
  ```
  {"title":"NAME.gloss",
   "source":["line 1","line 2",…],
   "features":[{"name":"start","line":5},…],
   "tables":["expenses"],
   "steps":[{"c":CAPTION,"l":LINE,"d":DEPTH,"ch":[CHANGE,…]},…]}
  CHANGE = ["line",CURSOR,CURSOR]
         | ["push",FRAME] | ["pop",FRAME]
         | ["set",LOC,VALUE|null,VALUE]
         | ["forget",FRAMEINDEX,INDEX,"name",VALUE]
         | ["mark",FRAMEINDEX,LOC,ITEM|null,ITEM|null]
         | ["cond",COND|null,COND]
         | ["out",OUT]
         | ["fail",FAILURE,"message"]
  ```
  with `CURSOR`, `FRAME`, `LOC`, `COND`, `OUT`, `VALUE` exactly as task 5 writes them. No SVG is in the data (P10).
- A function `fn change(out: &mut String, c: &Change)` in `data.rs` writes one change.

- [ ] **Step 1: failing tests:**
  - `the_data_for_a_small_program_is_exact`: one literal for a two-step trace.
  - `every_change_kind_has_its_tag` (nine changes, nine tags).
  - `hostile_text_never_leaves_a_raw_angle_bracket`: for the `show_markup` case, the whole data string contains no `<`, `>` or `&`, and `</script` appears nowhere; `JSON.parse`-equivalent: `trace::json::parse` of the string (its parser handles `\u` escapes; if it does not, the test uses a four-line local unescape) gives back the text `</script><b>x` in the first step's output change.
  - `the_data_parses_for_every_step_case`: each step case's data string is valid JSON per `trace::json::parse` and has `steps.len()` entries.
  - `the_data_does_not_grow_with_value_size_per_step`: a 2 000-item list appended to 100 times: the data is under 4 times the size of the final list plus the steps (a snapshot-per-step writer is about 50 times).
- [ ] **Step 2-3.** Implement; the gate. Commit `Write the step timeline as page data`.

**Fail-proof:** a writer that puts the whole model in each step passes the exactness test on a tiny program and fails the growth test. A writer that escapes `<` in values but writes the caption or source lines raw passes value tests; `hostile_text_never_leaves_a_raw_angle_bracket` covers the caption (a `show` caption holds the text) and the source (a second program whose source line has `</script>` in a text literal).
**Estimate:** ~100 lines.

### Task 16: The page's model in JavaScript (`m9a/t16-model-js`)

**Files:** `src/step/web/model.js` (new), `tests/step_web/check.js` (new; the self-test only in this task).

**Interfaces:**
- Produces `GlossModel` (P12) with:
  ```js
  GlossModel.load(data)            // -> { data, pos: 0, state }    state per P18, at position 0
  GlossModel.apply(state, change)  // mutates state
  GlossModel.undo(state, change)
  GlossModel.step(m, to)           // moves m.pos to `to` by applying or undoing the steps between, returns m
  GlossModel.dump(state)           // a plain object deep-equal to Model::dump's JSON
  ```
  `state` is `{cursor, frames, tables, marks, cond, out, fail}` with the shapes of task 5. `apply`/`undo` implement the nine changes exactly as `Model::apply`/`undo` (list items are 1-based; `put` creates a variable at the end, appends at `len+1`, removes the last item or a variable; a mark list is searched by `(frame, loc)`). Values and locs are the JSON forms, never copied beyond the changed spot.
- `check.js` is a command-line script: `node tests/step_web/check.js --self-test` runs a built-in two-step example through `load`, `step` to the end and back and `assert.deepStrictEqual`s the start state, and exits 1 with the failing text otherwise. `check.js <data.json> <states.json>` is added in task 17.

- [ ] **Step 1: failing tests:** the self-test cases: a set, an append and its undo, a push and a pop, a forget in the middle, a mark and its clear, a condition, an output and a failure.
- [ ] **Step 2-3.** Implement; verify with `node tests/step_web/check.js --self-test` (prints `self-test ok`) and the Rust gate (nothing Rust changed, so it only confirms the tree is clean). Commit `Add the step page's model in JavaScript`.

**Fail-proof:** a `step` that applies changes of a step in reverse order on the way forward passes one-change steps; the self-test's multi-change step (a loop turn: set, alias set, mark) catches it. A `put` that replaces a list item by index 0-based passes a self-made self-test; task 17 compares against Rust's dumps.
**Estimate:** ~110 lines (about 80 of JavaScript).

### Task 17: The `node` check, over and out, CI (`m9a/t17-node-check`)

**Files:** `src/step/web/model.js` (`over`, `out`, `depthAt`), `tests/step_web/check.js`, `tests/step_web.rs` (new), `.github/workflows/ci.yml`.

**Interfaces:**
- `GlossModel.over(data, pos)` and `GlossModel.out(data, pos)` and `GlossModel.depthAt(data, pos)` with P3's rules.
- `check.js <data.json> <states.json>`: `states.json` is `{"states":[DUMP…],"over":[…],"out":[…]}` with one entry per position `0..=n`. The script loads `model.js`, walks forward to the end asserting `GlossModel.dump(state)` deep-equals `states[p]` at every position, then back to 0 asserting the same, then checks `over(data, p)` and `out(data, p)` against the arrays; exits 1 with `case differs at position P (forward|back)` and both JSON texts.
- `tests/step_web.rs`: for every step case, builds the timeline, writes `data.json` (`Timeline::data_json`) and `states.json` (built from `Model::dump` while applying forward, `Timeline::over`, `Timeline::out`) into a `TempDir`, and runs `node tests/step_web/check.js …` with `Command`, failing with the script's output. `fn node_policy(have_node: bool, in_ci: bool) -> NodePolicy` (P13) and unit tests for its three outcomes. A `node` run with `--self-test` first.
- `ci.yml`: add `- uses: actions/setup-node@v4` with `with: { node-version: 22 }` before `cargo test`.

- [ ] **Step 1: failing tests:** `node_policy` cases; `every_step_case_runs_forwards_and_back_under_node`; `a_changed_model_js_is_caught` (the test writes a copy of `model.js` with the `put` that appends changed to prepend into the `TempDir` and asserts `check.js` fails on `loop_list`; the script takes the model path as an optional third argument).
- [ ] **Step 2-3.** Implement; `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo test --test step_web`; gate. Commit `Run the page's model under node on every step case`.

**Fail-proof:** a harness that exits 0 when `node` fails to start passes everywhere: `node_policy` makes a missing `node` a failure in CI and a visible skip locally, and `a_changed_model_js_is_caught` shows the check can fail. A check that compares only the final state passes a wrong intermediate; it compares every position both ways.
**Estimate:** ~110 lines.

### Task 18: The page (`m9a/t18-page`) - risky

**Files:** `src/step/page.rs` (new), `src/step/web/page.html`, `src/step/web/style.css`, `src/step/web/view.js` (a first version: boots, shows `step p of M`, the caption, and next and back buttons), `src/step/mod.rs`, `src/lib.rs` (`Checked::step_page`).

**Interfaces:**
- Produces: `pub(crate) fn page(title: &str, data_json: &str, charts: &[(String, String)]) -> String` where `charts` is `(feature, svg)`; and `Checked::step_page(&self, name: &str, timeline: &step::Timeline) -> String`, which makes the charts with `flowchart::step_charts` (task 14) and calls `page(name, &timeline.data_json(name), …)`.
- `page.html` is a complete document with the placeholders of P11 and the structure `<head><meta charset="utf-8"><meta name="viewport" …><title>{{title}} - steps</title><style>{{css}}</style></head><body><div id="app"></div><div id="charts" hidden>{{charts}}</div><script type="application/json" id="gloss-data">{{data}}</script><script>{{model_js}}</script><script>{{view_js}}</script></body>`. Each chart is `<div class="chart" data-feature="ESCAPED">SVG</div>`.
- `page` splits the template once at the placeholders (P11) and appends the pieces in order. `html_escape(&str) -> String` escapes `& < > " '`.
- `view.js`: `GlossView.mount(doc, GlossModel, data)` and, at the end of the file, a call that mounts on `document` when it exists and `module.exports` otherwise (P12).

- [ ] **Step 1: failing tests** (`page.rs` unit and `tests/step_page.rs`, which reads step cases):
  - `the_page_has_one_data_block_and_it_is_the_data` (extract between the data script tags; equals `data_json`).
  - `the_only_closing_script_tags_are_the_three_of_the_template` (`</script` occurs exactly 3 times in the page of `show_markup`).
  - `a_program_that_prints_markup_cannot_end_a_script`: for the `show_markup` page, `<b>x` appears nowhere unescaped, and `</script><b>x` appears nowhere; the text `</script><b>x` appears in the data.
  - `a_program_that_prints_a_placeholder_is_not_expanded`: a program `show "{{view_js}}{{css}}"` (a test-local case through `check_program`): the page holds `{{view_js}}` exactly where the data holds it, and `model_js`'s text appears exactly once.
  - `the_title_and_feature_names_are_html_escaped` (a file name `a<b>&'".gloss` given as `name`).
  - `the_web_files_hold_nothing_forbidden`: P11's list over the four files.
  - `the_page_embeds_the_web_files_verbatim`.
  - `a_page_of_a_trace_with_no_events_has_zero_steps`.
- [ ] **Step 2-3.** Implement; the gate. Commit `Write the step page as one file with markup escaped`.

**Fail-proof:** a template filled by `replace` in sequence passes the markup test and fails the placeholder test when a program prints `{{model_js}}`. A page with the data inside `<script>` text rather than a JSON-typed block passes the extraction test with a looser regular expression; the closing-tag count and the unescaped-text assertions catch it. Escaping the title and not the feature attribute is caught by the hostile-name test.
**Estimate:** ~100 lines (about 50 of JavaScript, HTML and CSS).

### Task 19: `gloss step`: arguments and the view refusals (`m9a/t19-step-args`)

**Files:** `src/cli.rs`, `tests/cli.rs`.

**Interfaces:**
- `COMMANDS` gains `"step"` (7 entries); the usage text becomes `usage: gloss <command> <file.gloss>\ncommands: build, test, format, trace, explain, flowchart, step\noptions: --allow <file> (build, trace), --view terminal|web (step)\n`.
- `parse_args` returns a struct `Args { command: &str, file: &str, allow: Vec<String>, view: Option<String> }` (replacing the tuple): `--view V` is accepted once and only for `step` (P14); `--allow` with `step` and `--view` with any other command are usage errors; an empty or dash-led value is a usage error.
- `fn step(path: &str, name: &str, view: Option<&str>, out, err) -> i32` is called from `run` before the file is read (P14): a missing view prints `gloss step needs --view terminal or --view web`, an unknown one `unknown view "X"; use --view terminal or --view web`, `terminal` prints `gloss step --view terminal is not built yet`, each returning 3. `web` is wired in task 20 (until then the branch returns 3 with `gloss step --view web is not built yet`, in this task only).

- [ ] **Step 1: failing tests:** unit tests in `cli.rs` for each refusal text and status, `step_with_allow_is_a_usage_error`, `view_on_build_is_a_usage_error`, `the_other_commands_parse_as_before` (the existing tests are untouched and still pass); a `tests/cli.rs` test that runs the binary for the missing-view case.
- [ ] **Step 2-3.** Implement; `cargo test --lib cli::`, `cargo test --test cli`; gate. Commit `Add the step command's arguments and view refusals`.

**Fail-proof:** reading the file first passes tests with a real file and fails the missing-file-and-missing-view case: `gloss step nothere.gloss` with no view must print the view message, not `cannot read`. A parser that lets `--view` through to `build` is caught by `view_on_build_is_a_usage_error`.
**Estimate:** ~90 lines.

### Task 20: `gloss step --view web` (`m9a/t20-step-web`)

**Files:** `src/cli.rs`, `tests/cli.rs`.

**Interfaces:**
- Consumes: `checked_or_status`, `Checked::timeline`, `Checked::step_page`, `write_atomically`.
- `fn step_web(path: &str, name: &str, text: &str, out, err) -> i32`: check the program as `flowchart` does (errors are status 3); find the trace at `Path::new(path).with_extension("trace")`; refuse in this order, each on `err`, status 3:
  - the trace is missing: `NAME.trace not found; run gloss trace NAME.gloss first`;
  - the trace is older than the source (P16): `NAME.trace is older than NAME.gloss; run gloss trace NAME.gloss again`;
  - the trace cannot be read as text: `NAME.trace cannot be read: WHY`;
  - `StepError { kind: Unreadable }`: `NAME.trace line N cannot be read (WHY)`;
  - `StepError { kind: NoFit }`: `NAME.trace line N does not fit NAME.gloss (WHY); run gloss trace NAME.gloss again`, and with line 0: `NAME.gloss has no feature start`.
  Then write `with_extension("step.html")` with `write_atomically(.., Some(0o644))` (`NAME.step.html cannot be written: WHY` and 3 on failure) and print P15's lines. `NAME` is the file's name as in `flowchart`, so `NAME.trace` is `x.trace`.
- A trace that ends in a failure is a normal page and status 0.

- [ ] **Step 1: failing tests** (`tests/cli.rs`, with `TempFile` and `std::fs::File::set_modified` to make the trace older): every refusal above with its exact text and status; `a_trace_that_ends_in_a_failure_writes_the_page`; `the_page_is_written_beside_the_source_and_named`; `a_program_with_a_compile_error_writes_nothing`; `the_page_is_the_same_bytes_every_time`; `a_trace_the_same_age_as_the_source_is_accepted`; `a_trace_for_other_source_is_refused_not_misdrawn` (a trace whose `enter` names a missing feature); `an_empty_trace_gives_a_zero_step_page` (prints `0 steps`); `a_large_trace_prints_its_size` (a generated 100 001-event trace of `show` lines: third line starts `the page is `).
- [ ] **Step 2-3.** Implement; `cargo test --test cli`; gate. Commit `Write the step page from a trace with gloss step --view web`.

**Fail-proof:** comparing modified times with `<=` refuses an equal-time trace; comparing with `>` accepts a stale one; the two tests pin both sides. A command that writes the page before checking the trace leaves a partial file after a refusal: each refusal test asserts the page file does not exist.
**Estimate:** ~100 lines.

### Task 21: The view, harness and source panel (`m9a/t21-view-source`)

**Files:** `src/step/web/view.js`, `src/step/web/style.css`, `tests/step_web/view_check.js` (new), `tests/step_web.rs`.

**Interfaces:**
- `view_check.js` provides a fake document (`createElement`, `appendChild`, `textContent` and `className` and `dataset` as plain properties, `querySelector` over data attributes and ids, `addEventListener` recording handlers so the script can fire `click` and `keydown`), whose `innerHTML`, `outerHTML` and `insertAdjacentHTML` setters throw `markup written`. `node tests/step_web/view_check.js <data.json> [model.js] [view.js]` mounts the view on it, walks every position forward and back, and after each asserts the rendered text: the source panel has one row per source line, the row of the cursor's line has class `current`, and the rows of the open frames' `call_line`s have class `waiting`. It exits 1 with the position and the difference.
- `view.js`: the source panel (`<ol id="source">`, rows with `textContent` of the line and a line-number cell), redrawn by `render()` on every move; the current row is scrolled into view with `scrollIntoView({block:"nearest"})` when it exists (the fake defines it as a recorder). The buttons and `step p of M` of task 18 stay.
- `tests/step_web.rs` runs `view_check.js` for every step case after the model check and uses the same `node_policy`.

- [ ] **Step 1: failing tests:** `every_step_case_renders_its_source_panel_under_node`; `markup_assignment_is_caught` (a copy of `view.js` with one `innerHTML =` fails the check); `the_current_row_is_the_cursors_line_at_every_position`.
- [ ] **Step 2-3.** Implement; `cargo test --test step_web`; gate. Commit `Draw the source with its current and waiting lines`.

**Fail-proof:** a check that never throws on markup passes the harness; `markup_assignment_is_caught` proves it throws. A view that marks `waiting` rows from the current frame only passes single-call cases and fails `call_recursion`, whose three open calls have three waiting lines.
**Estimate:** ~110 lines.

### Task 22: The view's toolbar and keys (`m9a/t22-view-toolbar`)

**Files:** `src/step/web/view.js`, `src/step/web/style.css`, `tests/step_web/view_check.js`.

**Interfaces:**
- Toolbar buttons (each a `<button>` with a text label and `data-action`): `first` (`|<`), `back` (`<`), `next` (`>`), `over` (`>>`), `out` (`^`), `last` (`>|`); a `<input type="range" id="slider" min="0" max="N">` and `<input id="stepbox">` showing the position; `Enter` in the box jumps to its number (clamped to `0..=N`; a non-number is ignored and the box is rewritten).
- Keys, on `document`: `ArrowRight` and `n` next, `ArrowLeft` and `b` back, `o` over, `u` out, `g` first, `G` last (the terminal's keys, D83). Keys typed into the step box do nothing else. A key with ctrl, alt or meta is ignored.
- `over` and `out` use `GlossModel.over/out`; first and last are `0` and `N`.

- [ ] **Step 1: failing tests** in `view_check.js` (fire events on the fake document): each button and key lands on the position `Timeline::over/out` gave (the check compares against the same `states.json` arrays); `jump_clamps_and_ignores_text`; `keys_with_modifiers_are_ignored`; `the_slider_follows_every_move`.
- [ ] **Step 2-3.** Implement; `cargo test --test step_web`; gate. Commit `Add the step page's toolbar and keys`.

**Fail-proof:** a toolbar that moves the position without redrawing passes the position checks and fails the source-panel assertion that already runs after every move. `over` implemented in the view as "next" passes a straight-line case and fails `call_recursion`, whose expected positions come from Rust.
**Estimate:** ~100 lines.

### Task 23: The view's calls and values (`m9a/t23-view-values`)

**Files:** `src/step/web/view.js`, `src/step/web/style.css`, `tests/step_web/view_check.js`.

**Interfaces:**
- Calls panel (`<ol id="calls">`): one row per frame from `start` up, top frame last, with the feature name and, below `start`, `line N` of the call. Clicking a row selects that frame (class `selected`; the selection resets to the top frame on every move). The values panel (`<div id="values">`) shows the selected frame's variables in order, and the tables, each as a labelled box. A value is drawn as nested boxes: a number, text (in quotes as `show` writes it, with `"` doubled), a truth (`yes` or `no`), `nothing`, a record as a box of `field: value` rows headed by its name, a list as a row of cells. Every string is set with `textContent`.
- The tests read the rendered tree through the fake DOM.

- [ ] **Step 1: failing tests:** `the_calls_are_the_frames_bottom_up` (`call_recursion` has up to four rows); `clicking_a_frame_shows_its_values`; `the_selection_resets_on_a_move`; `values_are_text_in_nested_boxes` (the `nested_grid` list of lists is two nested rows; a record shows its name and fields in order); `a_text_with_quotes_is_shown_as_show_writes_it`.
- [ ] **Step 2-3.** Implement; `cargo test --test step_web`; gate. Commit `Show the call stack and each frame's values`.

**Fail-proof:** a values panel that builds markup strings passes visual checks and is caught by the throwing setters. A panel that shows the top frame's variables for a clicked lower frame passes single-frame cases; `clicking_a_frame_shows_its_values` clicks the bottom frame of `call_recursion` and checks its own `a` and `b`.
**Estimate:** ~100 lines.

### Task 24: The view's long lists and markers (`m9a/t24-view-lists`)

**Files:** `src/step/web/view.js`, `src/step/web/style.css`, `tests/step_web/view_check.js`.

**Interfaces:**
- A list of more than 12 cells shows its first 5 and last 5 and a cell `… N more` between (N = length minus 10); clicking that cell expands that list (state kept by the list's `Loc` and frame, reset on a move that changes the frame set); a list of 12 or fewer shows every cell. `const SHOWN_ENDS = 5; const SHOWN_MAX = 12;` at the top of the file.
- Markers: the cell of a list that has a `Mark` for it (`marks` entry whose `at` is that list's `Loc`) gets class `marker`. If the marked item is inside the hidden middle, the list shows the marked cell too, between the ends, and the `more` cell counts what is still hidden. A marker on a list that is not drawn (another frame's) is ignored.

- [ ] **Step 1: failing tests:** a generated data set (the check builds one in memory with a 40-item list, a mark on item 20 and a mark on item 2): `a_long_list_shows_its_ends_and_the_count`; `a_click_expands_it`; `the_marked_cell_is_always_drawn`; `the_marker_is_on_the_turns_cell_in_loop_list`; `a_short_list_shows_every_cell`.
- [ ] **Step 2-3.** Implement; `cargo test --test step_web`; gate. Commit `Cut long lists to their ends and mark the loop's cell`.

**Fail-proof:** a cut that drops the marked cell from the hidden middle passes the ends test and loses the loop's position; `the_marked_cell_is_always_drawn` marks item 20 of 40. A `… N more` that counts from the wrong base (N = length minus 5) is caught by its exact text.
**Estimate:** ~90 lines.

### Task 25: The view's chart, condition and output (`m9a/t25-view-chart`)

**Files:** `src/step/web/view.js`, `src/step/web/style.css`, `tests/step_web/view_check.js`.

**Interfaces:**
- Chart panel (`<div id="chart">`): shows the one `.chart` div of `cursor.feature` (or of the selected frame's feature, task 23), hides the others (class `hidden`), and lights the box: on an `end` cursor the shape with `data-end`, otherwise the shapes whose `data-line` equals the cursor's line (class `running`, set through `classList`); the lit shape is scrolled into view. A selected frame below the top shows its feature's chart with no box lit.
- Condition panel (`<div id="condition">`): the last condition's text, each of its values as `name = value` (`say`-style text from the value), and `yes` or `no`; empty text when none.
- Output panel (`<pre id="output">`): the output lines, an `answer` line in a span with class `answer`; every text through `textContent`. A `fail` shows a box (`<div id="failure">`) with `failure N: MESSAGE`.

- [ ] **Step 1: failing tests:** `the_chart_of_the_cursors_feature_is_shown` (inside a call the callee's, after the leave the callee's with `end` lit, then the caller's again); `exactly_one_box_is_lit_per_line_step` (and none on a chart of a lower selected frame); `the_end_box_is_lit_on_a_leave_even_when_it_shares_a_line`; `the_condition_shows_its_values_and_result`; `the_output_shows_answers_apart`; `the_failure_is_shown`; `markup_in_output_is_text` (the `show_markup` case: the output panel's text is `</script><b>x`, and no element named `b` was created).
- [ ] **Step 2-3.** Implement; `cargo test --test step_web`; gate. Commit `Light the running box and show the condition, output and failure`.

**Fail-proof:** lighting by `data-line` alone lights the end box and the last statement together; the shared-line test needs exactly one. The markup test fails any implementation that creates elements from output text.
**Estimate:** ~100 lines.

### Task 26: The view's play, speed and polish (`m9a/t26-view-play`)

**Files:** `src/step/web/view.js`, `src/step/web/style.css`, `tests/step_web/view_check.js`, `tests/step_page.rs`.

**Interfaces:**
- A play and pause button (`data-action="play"`, label `play` or `pause`, key `space`), a speed control (`<input type="range" id="speed" min="1" max="10" value="5">`; keys `+` and `-` move it) and a timer through an injectable `scheduler` (`mount(doc, model, data, {setTimer, clearTimer})`; the page passes `setInterval` and `clearInterval`). The interval is `1000 / speed` ms rounded. Playing stops at the last step and the button reads `play` again; pressing play at the last step starts from 0.
- Light and dark follow the system through `@media (prefers-color-scheme: dark)` in `style.css`; layout has the six panels, the chart scrolls, the toolbar stays at the top (`position: sticky`).

- [ ] **Step 1: failing tests:** (fake scheduler) `play_advances_one_step_per_tick_and_stops_at_the_end`; `play_at_the_end_restarts`; `speed_changes_the_interval`; `space_toggles_play`; `a_manual_move_while_playing_keeps_playing`; and in `tests/step_page.rs` `the_css_has_a_dark_scheme_and_a_sticky_toolbar`.
- [ ] **Step 2-3.** Implement; `cargo test --test step_web --test step_page`; the gate. Commit `Add play, pause and speed to the step page`.

**Fail-proof:** a timer that is never cleared at the end passes the advance test and keeps ticking; the check asserts `clearTimer` was called exactly once. A real `setInterval` hard-coded in `mount` makes the test hang; the injectable scheduler is why the test cannot hang.
**Estimate:** ~80 lines.

### Task 27: The language spec (`m9a/t27-spec`)

**Files:** `spec/v0.md`, `tests/spec_examples.rs`.

**Interfaces / edits:**
- §10 event table (spec/v0.md:646 and :653): the `set` row lists `target` (`name`, `item`, `field`, `target`, `from`, `to`, as §17 already says, line 1163); the `file` row's keys end `rows`, `values` (for a `load` only). One bullet below the table: "`values` in a `load` event is the table's rows as a list of records, in the value forms above; `save` and `clear` have no `values`. The step-through viewer draws a loaded table from it."
- §11 "All commands" table gains ``| `gloss step expenses.gloss --view web` | Writes `expenses.step.html`, a page that replays `expenses.trace` step by step, forwards and backwards | `` and `--view terminal` as its own row marked for the terminal (still to come in the design; the spec states the command, M9b builds it). The options list gains one bullet that states: `--view terminal` or `--view web` is required; the command replays `expenses.trace` and runs nothing; refusals (P-texts of task 19 and 20) and status 3; the web view writes `expenses.step.html` and works on any host. The status table's row 3 gains `gloss step`'s refusals.
- §15 (spec/v0.md:977): the last paragraph becomes "The step-through viewer is the `gloss step` command (section 11). `--view web` writes one self-contained page, `NAME.step.html`; `--view terminal` shows the same steps in the terminal." The mode table's "Built from" is unchanged.
- `tests/spec_examples.rs`: the existing test that pins §10 to `spec_trace` is unchanged; add `the_spec_names_every_command` (each entry of the usage text's command list appears in §11's "All commands" table) and `the_spec_names_the_load_values_key`.

- [ ] **Steps:** failing tests first, then the spec edits, `cargo test --test spec_examples`, the gate. Commit `Describe gloss step and the load event's values in the spec`.

**Fail-proof:** a spec edited without the test passes today and drifts; `the_spec_names_every_command` fails when a command is added to the CLI and not to §11.
**Estimate:** ~40 lines.

### Task 28: README (`m9a/t28-readme`)

**Files:** `README.md`.

**Edits:** the status paragraph (README.md:44) says the step viewer's web view is built; the milestone table row for M9 reads `9a: gloss step --view web | Done` and `9b: the terminal view | Planned`; a new `## Step-through` section after Flowchart with the commands (`gloss trace` then `gloss step FILE --view web`), what the page shows (the six panels, the controls and keys), the refusals in the exact words of tasks 19 and 20, that it works on any host, and that it needs no network; the command table row for `gloss step`; the exit-status paragraph names the step refusals; the layout table gains `src/step/` ("`gloss step`: the step engine, its JSON and the web page") and `tests/step_cases/`. The Tests section names the step sweep, the step cases and the `node` check, including that CI fails without `node` and a local run says `SKIPPED` without it.

- [ ] **Steps:** edit, check that every command line shown in the README runs as printed against a fresh folder under `~/.gloss/scratch/m9a/t28-1/` (a program, `gloss trace` on a Linux host or a copied trace case, `gloss step … --view web`), then the gate. Commit `Describe the step page in the README`.

**Fail-proof:** a README that shows a command that no longer prints what it says passes review by eye; the scratch run is the check, and its output is pasted into the ledger.
**Estimate:** ~40 lines.

---

## After the last task

- **Wave.** The deferred minors are fixed in one dispatch.
- **Final review:** `opus`, over the whole milestone diff against D77 to D84, P1 to P20 and spec §10, §11, §15. Then one fix dispatch and a scoped `sonnet` re-review.
- **Open the page.** The controller runs `gloss step` on `tests/step_cases/call_recursion.gloss` copied into a scratch folder, opens the page in a browser, and steps through it once with the keys and the buttons (the `node` check uses a fake document, so this is the one run in a real one). Findings go into the ledger.
- **As built.** The controller writes the design spec's "Milestone 9a" As-built entry (recording P4's cursor ruling, P5's table widening and P8's `Forget` and aliases against D79's change list), sets the status line to "built (milestones 1 to 9a)" and hands M9b its starting point: the engine's `Model` and `Timeline`.
