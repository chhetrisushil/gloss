# Gloss compiler M9b: the step-through viewer in the terminal - implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking. Ledger: `.superpowers/sdd/2026-12-04-compiler-m9b-step-terminal/progress.md`.

**Goal:** `gloss step FILE --view terminal` replays `NAME.trace` in the terminal, one screen that a person steps through forwards and backwards with the keys of D83: a status line, the source with the current line, the flowchart of the running feature drawn in box-drawing characters with the running box in reverse video, the calls with the last condition, and the values with the output. It quits on `q` with status 0 and leaves the terminal as it found it, even after a panic. Nothing runs and nothing touches the network. Every M9a case, trace case, flowchart file and web page is unchanged.

**Architecture:**
- **Seam (D83, D84).** A `Terminal` trait (settings save and restore, raw mode, size, read, write, and the signal flag, P25) is the only thing that touches `stty`, standard input or standard output. `StdTerminal` is the thin `stty` layer; `FakeTerminal` is a recording double. Every other line of the viewer is tested on the fake.
- **Session.** `session(term, err, body)` saves the settings, installs the signal handlers, goes raw, enters the alternate screen, runs the body under `catch_unwind`, then leaves the screen, restores the saved settings and puts the old handlers back, on every path. A caught `SIGINT`, `SIGHUP` or `SIGTERM` ends the loop and the process exits 128 plus the signal number (P25).
- **Screen.** A `Grid` of `(char, Style)` cells is what every panel draws into. Tests compare `Grid::text()` exactly; only the last step turns a grid into ANSI bytes. Program text is cleaned of control characters when it enters a grid, so a program cannot drive the terminal.
- **Engine (D79, D80).** A `Player` holds the M9a `Timeline` and `Model`, moves by applying and undoing steps, and finds over and out with `Timeline::over` and `Timeline::out` (`src/step/nav.rs`). There is no second navigation.
- **Chart (D82).** `flowchart::text` maps the same `Layout` the SVG uses (boxes, routes, arrow labels) to cells, 9 px a column and 20 px a row, and draws it as a `TextChart`.
- **Checks (D84).** Screen goldens at 80 by 24 and 120 by 40, a chart golden for every flowchart case feature, an invariant check (every box drawn, every arrow joined) over every example and flowchart case, the restore path under a panic on the fake, and a sweep of every position of every trace case at both sizes.

**Tech stack:** Rust 2024, stable 1.87 or later, std only, no crates. One small `unsafe` FFI to the C library's `signal`, in one file (`src/step/term/signals.rs`, P25); no other `unsafe` anywhere.

**Spec:** `docs/specs/2026-11-22-compiler-design.md` is binding: D77 to D84 (with their M9a "As built" tails) and section 4.13 ("Terminal view (D83)", "Order", "Testing and reviews"), and section 6 "Milestone 9a" As-built. The language is `spec/v0.md` (§11 commands, §15 the viewer). Conflicts about the language resolve against the language spec; conflicts about the implementation resolve against the design spec. Where the design is silent this plan decides and records it as a ruling (P1 to P25); the controller may overrule a ruling by writing a ledger entry. The design's As-built entry for 9b is the controller's job, not a task (see "After the last task").

**How to read the tasks.**
- **Binding:** the plan rulings (P1 to P24), exact strings, the tests named in each task with their assertions, and the types and signatures in each **Interfaces** block.
- **Guidance:** hook points (`file:line` at 33ae5436; find the named function when lines drift) and sketches.
- A test may change only if it contradicts the language spec or the design spec. Record each such change in the ledger.

## Global constraints

- [D1] Rust 2024, `rust-version = "1.87"`. [D3] No dependencies, no new crates. [D4] One crate. The terminal is driven through the `stty` command and ANSI escapes only. The one exception to "no `unsafe`" is `src/step/term/signals.rs` (P25, owner decision 2026-12-04): a C-ABI declaration of `signal`, allowed by `#[allow(unsafe_code)]` on its `mod` line under a crate-wide `#![deny(unsafe_code)]`, with a `// SAFETY:` comment on every block and `tests/no_unsafe.rs` guarding every other file.
- [D18, D19] Lowering, the IR and the runtime never name an x86 instruction, register or system-call number. M9b touches none of them.
- [D77] `gloss step FILE --view terminal|web`; `--view` is required. [D78] `gloss step` replays `NAME.trace` and never runs anything.
- [D79, D80] One engine. Both views apply the same change lists; the terminal uses `Timeline::over` and `Timeline::out` as they are.
- [D83] Raw input through `stty` (saved first with `stty -g`, restored on every exit, a panic included), ANSI escapes on the alternate screen, play on a 0.1 s read timeout (`stty min 0 time 1`), the size from `stty size` at each redraw, at least 80 by 24. `NO_COLOR` drops the colour and keeps reverse video. Refusal `gloss step --view terminal needs a terminal`, status 3. Quits on `q` with status 0.
- [D84] Screens render into a character grid and are compared exactly at 80 by 24 and 120 by 40. The text-art chart has a golden for each flowchart case and an invariant check over every example. The first review of the terminal restore is on the top tier. Every earlier case passes unchanged.
- The web view, its page, `src/step/web/` and every file under `tests/step_web/` are not touched. Only the `--view terminal` arm of `src/cli.rs` changes behaviour; the web arm's code moves in task 28 with its tests unchanged.
- Problem strings never end with a period. A user-facing message is quoted exactly as in this plan.

## Plan rulings (binding)

Where the design fixes a point the ruling only restates it; where the design is silent the ruling chooses and gives the reason.

- **P1 The seam (D84).** `trait Terminal` in `src/step/term/tty.rs`:
  ```rust
  pub enum Read { Bytes(usize), Timeout, Eof }
  pub trait Terminal {
      fn is_terminal(&self) -> bool;               // standard input AND standard output
      fn save(&mut self) -> Result<String, String>;            // stty -g
      fn raw(&mut self) -> Result<(), String>;                 // stty raw -echo min 0 time 1 (P3)
      fn restore(&mut self, saved: &str) -> Result<(), String>;
      fn size(&mut self) -> Option<(usize, usize)>;            // (columns, rows) from stty size
      fn read(&mut self, buf: &mut [u8]) -> Result<Read, String>;
      fn write(&mut self, bytes: &[u8]) -> Result<(), String>;
      // added in task 3b (P25):
      fn install_signals(&mut self) -> Result<(), String>;     // handlers for SIGINT, SIGHUP, SIGTERM
      fn pending_signal(&self) -> Option<i32>;                 // the first one caught since install
      fn uninstall_signals(&mut self);                         // put the old handlers back
  }
  ```
  Reason: `cli::Prompt` is about standard input only and answers questions; the viewer also needs standard output, `stty` and a timed read, and every one of them must be replaceable by a fake. `FakeTerminal` is `pub` and `#[doc(hidden)]` (not `cfg(test)`) because the integration tests under `tests/` use it too.
- **P2 Restore (D83).** `session` makes these calls, in this order, on every path after `save` succeeded: `raw`, write `ENTER`, the body, write `LEAVE`, `restore(saved)`. `ENTER` is `"\x1b[?1049h\x1b[?25l\x1b[2J"` (alternate screen, hide cursor, clear) and `LEAVE` is `"\x1b[0m\x1b[?25h\x1b[?1049l"`. The body runs under `std::panic::catch_unwind(AssertUnwindSafe(..))`. A panic is turned into status 101 and the line `gloss: internal error: MSG` on `err`, written after the restore (the default panic hook's own message goes to the alternate screen and is lost on leaving it, so the message is taken from the payload: `&str` or `String`, else `unknown`). No custom panic hook is installed: a hook is process-wide and the tests run on threads. `restore` is called exactly once; a failed `restore` writes `the terminal settings could not be restored (WHY); run stty sane` on `err` and turns status 0 into 3. A failed `save` writes `gloss step --view terminal cannot use the terminal (WHY)`, returns 3 and makes no other call. A failed `raw` still restores. Reason: restoring after `catch_unwind` in straight-line code needs no shared state between a hook and the loop, and is testable on a fake. From task 3b the order is `save`, `install_signals`, `raw`, `ENTER`, the body, `LEAVE`, `restore`, `uninstall_signals` (P25). Known limit: only `SIGKILL` (and a power loss or a crash of the process itself) leaves the terminal raw; the user runs `stty sane`.
- **P3 Raw and reading.** Raw is `stty raw -echo min 0 time 1` (one command): a read waits at most 0.1 s in every mode, so the loop looks at the signal flag ten times a second even when nothing is typed and play is paused (a blocking read is restarted by `signal()` handlers on Linux and macOS, so it would never see the flag). The viewer writes only absolute cursor moves (`ESC [ row ; 1 H`), never `\n`, so the lost output post-processing does not matter. There is no blocking mode, so `Wait` is gone and D83's "play on a 0.1 s read timeout" now holds in every mode (an owner-driven deviation, recorded by the controller). A read of 0 bytes is `Read::Timeout`; the real `StdTerminal` never returns `Read::Eof`, because an idle terminal and a closed one look alike to `Stdin::read`. A true end of input is a hang-up, which delivers `SIGHUP` (the flag, P25) or makes `read` or `write` fail (status 3, P24). `Read::Eof` stays in the trait for the fake, whose script ends with it, and the loop quits with status 0 on it. The bytes `0x03` (`Ctrl-C`) and `0x04` (`Ctrl-D`) are `Key::Interrupt` and quit with status 0, so raw mode never traps a user. Reason: the design names only `q`; a viewer that cannot be left by `Ctrl-C` is a trap.
- **P4 When the terminal is checked.** `gloss step FILE --view terminal` checks the view, then the file name, reads the file, checks the program, reads and replays the trace, and only then checks `Terminal::is_terminal`. A program that does not check, a missing or stale trace, or a trace that does not fit therefore gives its usual message with status 3 whether or not there is a terminal. Then `gloss step --view terminal needs a terminal` (status 3, nothing written to standard output, no `stty` call). Reason: the existing tests of the web view's refusals keep working for both views, and the message about the environment comes last. `cli::run` keeps its signature and calls `run_in(args, out, err, prompt, term)`, which takes the `&mut dyn Terminal`; `main` is unchanged.
- **P5 Size.** `size()` is asked at each redraw. `None`, or a size with a zero, means 80 by 24. A size below 80 columns or 24 rows draws only the notice `the terminal is W by H; gloss step needs at least 80 by 24` (cut to the width) on the first row and nothing else; keys still work and the next redraw uses the new size. Reason: D83 says "at least 80 by 24"; drawing an 80-column screen into a 60-column terminal wraps every row and destroys the picture.
- **P6 Nothing from the program reaches the terminal raw.** `Grid::put` replaces every control character (`char::is_control`, which covers `ESC`, `BEL`, `\r`, `\n` and the C1 range `U+0080` to `U+009F`) and the bidirectional and invisible format characters `U+200B` to `U+200F`, `U+202A` to `U+202E`, `U+2066` to `U+2069` and `U+FEFF` with `·` (`U+00B7`); a tab becomes one space. Every other character is one cell wide; East Asian wide characters misalign (known limit). The only escapes the viewer writes are `ESC [ ... H`, `ESC [ ... m`, `ESC [ 2 J`, `ESC [ ? ... h` and `ESC [ ? ... l`. Reason: program text, `show` output and trace values are untrusted (the same boundary D83 closes for the page with escaping).
- **P7 Styles.** `Style` is `Plain`, `Reverse`, `Dim`, `Heading`, `Fail`, `Answer`. SGR: `Reverse` `7`, `Dim` `2`, `Heading` `1;36`, `Fail` `1;31`, `Answer` `33`. With `NO_COLOR` (set and not empty, as no-color.org says) the colours go: `Heading` and `Fail` become `1`, `Answer` becomes plain; `Reverse` and `Dim` stay. Reverse video carries the running box, the current source line and the loop's marked cell, so a plain-text terminal loses nothing. Reason: D83 names only colour and reverse; bold and dim are not colour.
- **P8 Geometry.** `W` by `H`, both at least 80 by 24. Row 0 is the status line, row `H-1` is the hint line, the panels fill rows `1..H-1` (`body = H - 2` rows). Every panel has a one-cell border with its title in the top border (`┌ source ───┐`).
  - **Wide (W >= 120).** `lw = W / 2`. `th = (body + 1) / 2`, `bh = body - th`. Source `(0, 1, lw, th)`; chart `(lw, 1, W - lw, th)`; below them calls `(0, 1 + th, lw, bh - 4)` and condition `(0, 1 + th + bh - 4, lw, 4)`; values `(lw, 1 + th, W - lw, bh - bh / 2)` and output `(lw, 1 + th + bh - bh / 2, W - lw, bh / 2)`. Rects are `(col, row, width, height)`.
  - **Narrow (80 <= W < 120).** `lw = W / 2`. Left column as in wide (source, calls, condition). The right column is `(lw, 1, W - lw, body)` and holds either the chart or, stacked, values `(lw, 1, W - lw, body - body / 2)` over output `(lw, 1 + body - body / 2, W - lw, body / 2)`. `Tab` toggles which; wide width ignores `Tab`.
  - At 80 by 24 that is source `(0,1,40,11)`, calls `(0,12,40,7)`, condition `(0,19,40,4)`, chart `(40,1,40,22)`, or values `(40,1,40,11)` and output `(40,12,40,11)`. At 120 by 40: source `(0,1,60,19)`, chart `(60,1,60,19)`, calls `(0,20,60,15)`, condition `(0,35,60,4)`, values `(60,20,60,10)`, output `(60,30,60,9)`.
  - Reason: D83 fixes the panel order and the 120 threshold; the split is the choice. Source and calls stay on screen in both modes because they are what a person follows.
- **P9 Status and hint lines.** Status: `step N of M | CAPTION | STATE`, `N` the position, `M` the step count, `STATE` `paused` or `playing xS` (`S` the speed). `STATE` is always whole; the caption is cut with `…` to fit. Hint (a constant `HINT`, exactly 80 characters, cut to the width): `n/b step  o over  u out  g/G ends  : jump  space play  +/- speed  ? help  q quit`. While a number is being typed the hint line is `jump to step (0 to M): DIGITS`.
- **P10 Source panel.** Row text is `G NNN TEXT`: `G` is `>` for the current line, `~` for a line a call is waiting on (the `call_line` of every frame above `start`) and a space otherwise; `NNN` is the line number right-aligned to the digits of the last line (at least 2); text is cut with `…`. The current row is `Reverse` across the panel's inner width; a waiting row is `Dim`. The window is paged, not centred: with `h` inner rows and `i` the 0-based current line, the first visible line is `min((i / h) * h, max(0, n - h))`. Reason: no per-step jitter, and the current line is always visible. The current line wins over a waiting mark.
- **P11 Calls, condition, values, output.**
  - Calls: one row per frame, `start` first, `FEATURE` or `FEATURE  (line L)` for a callee (`L` the call line), `>` before the top frame and two spaces before the others. When the frames do not fit, the first row is `… K more` and the rest are the last frames. There is no frame selection: the values panel shows the top frame (the design's "or the clicked one" has no click here).
  - Condition: row 1 `line L: TEXT`, row 2 `NAME = VALUE, NAME = VALUE -> yes` (`no` for false); with no condition, `no condition yet`.
  - Values: the top frame's variables in order as `NAME = VALUE`, then every table as `NAME (table) = VALUE`; one row each, cut with `…`; rows past the panel are dropped and the last visible row becomes `… K more` when any were. A value is written in `show`'s words (`list of 1, 2, 3`, `Expense with name "Tea", amount 3`, `empty list`, `"a ""b"""`, `yes`, `nothing`, an open form inside a list or record in parentheses). The marked item of a list (a `Mark` whose `at` equals the list's place, frame roots matched against the top frame, table roots against the table) is `Reverse`. When a row is too long, `fit` keeps the first marked item visible (task 8).
  - Output: the last rows that fit, an `ask` answer `Answer`; on a failed step the last row is `failure N: MESSAGE` in `Fail`.
- **P12 Keys.** `n` and `→` next; `b` and `←` back; `o` over; `u` out; `g` first; `G` last (position 0 and M); `:` starts a number (digits, `Backspace` deletes, `Enter` jumps to it clamped to `0..=M`, any other key is ignored, `Esc` cancels, `Enter` with no digits cancels); space play or pause (at the last step it starts from 0); `+` and `-` speed, clamped to `1..=10`, default 5; `H` `J` `K` `L` scroll the chart left, down, up, right (8 columns, 4 rows, never below 0, clamped to the chart at draw); `f` turns follow on and scrolls to the running box now; `Tab` flips the right column (P8); `?` shows the help screen, which any key closes (`q` still quits); `q` quits. A manual move while playing keeps playing. Keys with no meaning are ignored. Reason: these are D83's keys; the extra choices above are the unspecified details. This is the web's key set too (D83 As built).
- **P13 Follow.** Follow is on at the start. `H` `J` `K` `L` turn it off; `f` turns it on. While it is on, each redraw first scrolls the chart the least that shows the lit box whole (and one cell of context), or its top-left corner if the box is larger than the panel. The chart panel's title is `flowchart FEATURE` plus ` (follow)` while it is on. Reason: the web scrolls the running box into view on every move; D83 names `f` without saying whether it toggles or jumps.
- **P14 Play.** The speed `S` (1 to 10) means `S` steps a second, driven by the read timeout (0.1 s a tick), not by a clock: each `Tick` adds `S` to an accumulator; at 10 or more one step is taken and 10 is taken off. So speed 10 is a step a tick, 5 every second tick, 1 every tenth. Playing stops at the last step (`paused`). The time spent redrawing delays play slightly; that is accepted. Reason: it is deterministic and testable with scripted timeouts.
- **P15 The cursor and the chart shown (D81 As built).** The chart shown is the one of `model.cursor.feature`; with no frame selection that is always the cursor's feature, so the lighting rule reduces to: on an `end` cursor the end box; otherwise every non-end box whose `line` equals `cursor.line`. `TextChart::lit(line, end) -> Vec<usize>` (box indices) is that rule, tested against the web's own: exactly one box per line step, the end box alone on a `leave`, none for a line with no box.
- **P16 Mapping pixels to cells (D83, D82). Owner-approved 2026-12-04; the controller records it as a D83 As-built deviation.** Plain division by 9 and by 20 makes rows touch (a 24 px gap is 1.2 rows, so an arrow has no room) and clips labels (a 4-letter label is 36 px in 40 px of room). So the mapper is a rank compression with minimum spans. For each axis, collect every coordinate that matters (box edges, route vertices, label origins), sort them, give the first cell 0, and give each next distinct value `previous cell + max(1, round(delta / unit))` (`unit` 9 for columns, 20 for rows, halves round up), then raise cells so that every `Need { from, to, cells }` holds (`cell(to) >= cell(from) + cells`), in one pass in sorted order. Equal coordinates share a cell, and order is preserved, so the picture has the same topology as the SVG. The needs:
  - a box is `label width + 3` columns from its left edge to its right edge (`│`, one blank, the text, one blank, `│`) and `lines + 1` rows from top edge to bottom edge;
  - the last vertex of a route to the edge it enters is at least 2 cells away on that axis (a line cell for the head, never the corner before it);
  - for an arrow with a label of length `n`, the next distinct x after the label's origin is at least `n + 2` columns right of it, and, for an arrow that leaves downward, the next distinct y after its start is at least 2 rows below it (the label sits right of the first line cell, one row below the start).
  Reason: D83 fixes the scale; the design is silent on collisions, and a drawing in which arrows fuse with borders fails its own invariant ("every arrow joined").
- **P17 Glyphs.** Lines are drawn into cells as a bit mask (`N=1, E=2, S=4, W=8`) so crossings and joins merge: `│ ─ ┌ ┐ └ ┘ ├ ┤ ┬ ┴ ┼`; a single bit is the straight glyph of its axis. A route's first line cell is the cell just outside the source border along the first segment; its last line cell is the arrowhead `▼ ▲ ▶ ◀` by the last segment's direction, replacing the line glyph; the head cell is locked and a later line merges into it only if it is the same head. Boxes: `Step`, `Start`, `End` are rectangles `┌─┐│└─┘` (the SVG's rounded start and end are not drawn rounded: D83 names rectangles); a statement that calls a feature has `║` for its side cells; a decision has `╱` and `╲` in the inset corners of its first and last rows (`╱─╲` on top, `╲─╱` below), `<` and `>` on the middle interior row at its outer columns and `│` at the outer columns of the other interior rows; a decision that calls has `║` in the blank next to each tip instead of a blank. The label's lines start at column `left + 2`, row `top + 1`. An arrow's word (`yes`, `no`, `next`, `done`) starts at the column right of its first line cell, one row below the start (`Skip`, `Stop`, `Give` have none). `TextChart.conflicts` counts every line or label written onto a box cell, a locked head, or non-blank text; it is 0 for every example and flowchart case.
- **P18 The text chart's public shape.** `flowchart::text` is `pub(crate)`; the public surface (for the integration tests) is `Checked::text_charts() -> Vec<TextChart>` and `TextChart` with `feature`, `width`, `height`, `cells` (row-major `char`s), `boxes: Vec<ChartBox>`, `arrows: Vec<ChartArrow>`, `conflicts`, `text()` (rows right-trimmed, joined with `\n`, ending in `\n`) and `lit`. Reason: the invariant check reads boxes and arrows as the chart drew them and the cells as they came out.
- **P19 Goldens.** Chart goldens are `tests/term_charts/CASE.FEATURE.txt`, one per feature of each `tests/flowchart_cases/*.gloss` (the programs are used where they are, not copied). Screen goldens are `tests/term_screens/CASE.pPOS.VIEW.WxH.txt` (`VIEW` is `chart` or `values`). Both harnesses copy `tests/flowchart_cases.rs`: `GLOSS_BLESS=1` rewrites and then fails, a stale golden fails, a missing one fails. `Grid::text()` is what is compared; styles are checked by separate assertions (P7). A golden is written by `GLOSS_BLESS=1` only after the task's independent assertions pass, and the reviewer reads each new golden against the program (every box, label and arrow of the SVG of the same case is there). The first chart golden (`straight.greet`) is also written by hand before blessing, and a bless run must change nothing.
- **P20 Invariant check (D84).** `tests/term_support/mod.rs::check_chart(chart, program) -> Result<(), String>` reads only the finished cells and the box and arrow lists: (1) every node's label lines are in its box at `left + 2`; (2) the four corners of every box are intact and its sides are `│`/`║` (or `<`, `>`, `╱`, `╲` for a decision) all the way; (3) for every arrow, every cell of its path holds a glyph whose bits join the cell before and the cell after (the table is inverted in the test, not shared with the drawing code), its first cell touches the source border, its last cell is the right arrowhead and touches the target border; (4) the arrowheads in the cells are exactly the set of arrows' head cells; (5) each label word is where P17 puts it; (6) `conflicts == 0`. It runs over every `examples/*.gloss` (14) and every flowchart case, every feature.
- **P21 Test doubles and scripts.** `FakeTerminal` takes a script of inputs (`Bytes(Vec<u8>)`, `Timeout`, `Eof`, `Panic`) and records `log: Vec<String>` (`save`, `raw`, `restore SAVED`, `size`, and from task 3b `install signals`, `uninstall signals`), `written: Vec<u8>` and failure switches (`fail_save`, `fail_raw`, `fail_restore`, `tty: false`, and from 3b `fail_install`); from 3b it also has `signal_after: Option<(usize, i32)>` (after that many `read` calls, `pending_signal` returns that number). A script that runs out gives `Eof`.
- **P22 Where things live.** `src/step/term/{mod,tty,fake,session,std_tty,signals,grid,player,screen,panels,values,keys,app,viewer,run}.rs`; `src/flowchart/text.rs` (plus `src/flowchart/text/` only if it passes 300 lines; it is split by task, not by size); `src/step/mod.rs` gains `pub mod term;`; `src/flowchart/mod.rs` gains `mod text; pub use text::TextChart;`; `src/lib.rs` gains `Checked::text_charts`. Tests: `tests/term_support/mod.rs`, `tests/term_charts.rs`, `tests/term_screens.rs`, `tests/term_sweep.rs`, goldens under `tests/term_charts/` and `tests/term_screens/`. A shared `tests/step_support/mod.rs` is used for the cases and is only extended, never changed.
- **P23 One reader of the trace.** The code that finds, ages and replays `NAME.trace` moves out of `step_web` into `load_timeline` (task 28), so both views refuse in the same words; the web view's tests are the guard and do not change.
- **P25 Signals (owner decision 2026-12-04, overriding the first default of Q7).** The viewer catches `SIGINT`, `SIGHUP` and `SIGTERM`.
  - **Mechanism.** One file, `src/step/term/signals.rs`, declares `unsafe extern "C" { fn signal(signum: i32, handler: usize) -> usize; }` (`signal`, not `sigaction`, because `struct sigaction` has a different layout on x86-64 Linux and arm64 macOS; the numbers 1, 2 and 15 are the same on both). The handler `extern "C" fn on_signal(sig: i32)` is one `compare_exchange(0, sig)` into a static `AtomicI32`: no allocation, no I/O, no `stty`, no lock, so it is async-signal-safe. The first signal wins. A previous handler of `SIG_IGN` is left alone (a signal the user ignored stays ignored); every other previous handler is saved and put back.
  - **Where.** Through the `Terminal` seam (`install_signals`, `pending_signal`, `uninstall_signals`), so the fake replaces it and no test but one sends a real signal. `session` calls `save`, `install_signals`, `raw`, `ENTER`, the body, `LEAVE`, `restore`, `uninstall_signals`. The loop calls `pending_signal()` after every read, including every timeout, and returns at once when it is `Some`.
  - **Exit.** After the restore, `session` returns `128 + n`: 130 for `SIGINT`, 129 for `SIGHUP`, 143 for `SIGTERM`, over any body status, and writes nothing on standard error (a shell reports a signal exit itself; a message would land on a terminal that may be gone). `SIGKILL` cannot be caught, and a power loss or a crash of the process leaves the terminal raw: `stty sane`. Reason: the owner asked for the terminal to be restored when the process is stopped from outside; `ISIG` is off in raw mode, so a typed `Ctrl-C` is a byte (P3), and `SIGINT` matters for the window before `raw` and if `stty` leaves `ISIG` on.
  - **Guard.** The crate had no `unsafe` and no lint against it (checked at 33ae5436). `#![deny(unsafe_code)]` goes in `src/lib.rs` and `src/main.rs`, `#[allow(unsafe_code)]` on the single `mod signals;`, every block has a `// SAFETY:` comment, and `tests/no_unsafe.rs` fails on `unsafe` or `extern "C"` anywhere else. Not `forbid`, which no `allow` can override.
- **P24 Exit.** `q`, `Ctrl-C`, `Ctrl-D` and end of input quit with status 0 (a caught signal exits 128 plus its number, P25). A read or write error on the terminal prints `gloss step: cannot use the terminal (WHY)` on standard error and returns 3, after the restore.

## Rules for every PR

- **One PR at a time.** A task's branch is cut from the previous task's last branch, recorded on the `dispatched` line. Task 1 is cut from `main` (M9a is merged; `main` is d980c7e1). Never stack PRs.
- **Size.** At most 200 changed lines (tests, cases, goldens and expected files included) and 10 files per branch. Estimates run about 40% low: a task whose estimate x 1.4 reaches 140 was already split below (every estimate here is under 100). Never trim comments or tests to fit; if a task still runs over, the controller splits it into `a` and `b` branches and records the split. The golden tasks (17 to 21, 24 to 26) are pre-split by case for this reason; if a blessed golden is larger than its estimate, move a case to a new branch.
- **Every branch passes the verify gate on its own**, clippy included, and every earlier case passes unchanged.
- **Branches:** `m9b/tNN-<slug>`. **Pull requests:** draft (`gh pr create --draft`), merged with `gh pr merge <n> --rebase` on the owner's word.
- **Commits:** one per branch, ending with
  ```
  Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>
  Claude-Session: https://claude.ai/code/session_011uGukQR6EwQQdiSVNu4ERC
  ```
- **Verify gate:** `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo fmt --check && CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo clippy --all-targets -- -D warnings && CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo test`. A full `cargo test` starts OrbStack for the Linux runs through the orb runner; run `orb stop` after the last gate and after any other full test.
- **Reviews:** implementers and reviewers use `sonnet`. **Risky** tasks (first review on `opus`): **2** (the restore), **3** (the `stty` layer), **3b** (signal handling and the one `unsafe` module), **4** (untrusted text into the terminal). Every re-review uses `sonnet`. The final whole-milestone review is `opus`.
- **Branch hygiene:** never delete a branch until `git cherry main <branch>` shows no `+` line, and check `git log main..<branch>` before any `branch -D`; never delete the dispatch branch.
- **Files and removal.** Never run `rm`, `rmdir` or `rm -rf` in any form on the local machine, in a step or a test helper's setup; if a file must go, ask the owner. Hand tests use a fresh folder under `~/.gloss/scratch/m9b/<task>-<n>/` that nobody else uses. Test code removes its own temporary folders with `std::fs` through the existing `TempDir` (tests/run_support/mod.rs:313).

## Resource limits

- One agent at a time. One `cargo` at a time, in the foreground, with `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2` and a timeout of 600000 ms. This 8 GB machine has frozen under more.
- No background processes, `sleep`, polling loops, `du`, `rm`, `rm -rf` or bare `git stash`. No heredocs, and no command that reads standard input: nothing here is run against a real terminal by an agent (the tests use the fake), and a command that could wait for input is never started. The shell is zsh: use `command ls`.
- `stty` is never run by a test against the agent's own terminal: `StdTerminal`'s tests give it `Stdio::null()` (task 3).
- Reviewers run targeted tests only (`cargo test --lib step::term`, `cargo test --test NAME`). The implementer runs the full gate once per branch.

## Findings that shape this plan (at 33ae5436)

| # | Finding | Consequence |
|---|---|---|
| F1 | `cli::Prompt` has `is_terminal()` for standard input only and `ask()`; `src/main.rs` implements it with `IsTerminal`. `run(args, out, err, prompt)` is called by `main` and by about 60 unit tests in `src/cli.rs` | P1, P4: a second trait; `run` keeps its signature and delegates to `run_in` |
| F2 | `step()` (src/cli.rs:166) sends `terminal` to the line `gloss step --view terminal is not built yet`; `step_web` (cli.rs:187-250) holds the whole find, age and replay logic and the refusal wording; `check_view` accepts `terminal` already | Tasks 28 and 29: `load_timeline` is extracted, the web arm unchanged; the old line is replaced in task 29 |
| F3 | `Timeline { steps, features, tables, source }`, `Step { caption, line, depth, changes }`, `Model` with `cursor`, `frames`, `tables`, `marks`, `condition`, `output`, `fail`, and `Timeline::{depth_at, over, out, initial}` are all `pub`; `Model::apply` and `undo` are `pub` (src/step/mod.rs, model.rs, nav.rs). `Timeline::build` and the page are `pub(crate)` | Task 5 builds `Player` on them; nothing in the engine changes |
| F4 | `flowchart::{graph, layout}` are private modules and their types `pub(crate)`; `Layout { width, height, boxes: Vec<Rect>, centres, loops, routes: Vec<Vec<(i32, i32)>> }` has no label positions: `svg::render` puts an arrow's word at `(x0 + 4, y0 + 12)` of the route's first point (svg.rs:~95). Every segment is horizontal or vertical. A route's first point is on the source border and its last on the target border (a back arrow ends on the left border at mid height) | Task 12 to 15 live in `src/flowchart/text.rs` where those types are visible; labels are derived the same way; P16, P17 |
| F5 | A box is `9 * chars + 24` by `20 * lines + 16` px; a decision adds its height to its width; gaps between rows are 24 px plus 10 per extra track; `LABEL_ROOM` is 40 px; lanes are 16 px apart | P16: pure division fails (24 px is 1.2 rows; 40 px is 4.4 columns for a 4-letter label); the mapper compresses ranks and enforces spans |
| F6 | `flowchart_cases` has 7 programs (calls, continued, if_chain, jumps, loops, nested_linked_list, straight) and 12 `.svg` files; `MIN_FLOWCHART_CASES = 7`; `examples/` has 14 `.gloss` programs, one with a `.trace`; the step cases (13, byte copies of trace cases) are `ask_then_set, call_recursion, check_repeat_while, fail_item, file_load_bad_row, file_load_rows, loop_feature_root, loop_list, loop_table, nested_grid, nested_linked_list, set_field_in_loop, show_markup` | Goldens per flowchart feature (12); invariants over 14 + 12; screen goldens use step cases; the sweep uses all 57 trace cases |
| F7 | `trace::value::say` writes `list of 1, 2, 3` (items past 3 cut), `Name with f v, g w`, quotes with `""` doubled and cuts text at 60 characters; its helpers are private | Task 8 writes its own value spans in the same words with no cuts (the `fit` step cuts) |
| F8 | `view.js` lights `[data-end]` on an end cursor, else shapes whose `data-line` equals the line, skipping end shapes; the web keys are `n/→ b/← o u g G space + -` | P12 and P15 follow them |
| F9 | `Cargo.toml` has no `[profile]`, so panics unwind and `catch_unwind` works. `std::io::Stdin::read` returns `Ok(0)` both for end of input and for a `min 0 time 1` timeout | P2, P3 |
| F10 | `tests/cli.rs` runs the real binary with `CARGO_BIN_EXE_gloss` and no terminal (standard input is not a terminal there); `stepped(tag, source, trace, source_at, trace_at)` makes a program with a trace beside it (tests/cli.rs:~880) | Task 29's refusal test needs no fake |
| F11 | CI (`.github/workflows/ci.yml`) already sets up node 22 and runs fmt, clippy and test on non-draft PRs | No CI change in M9b |

## File map

| File | Responsibility | Tasks |
|---|---|---|
| `src/step/term/tty.rs`, `src/step/term/session.rs` | The seam, the fake, the restore | 1, 2 |
| `src/step/term/std_tty.rs` | The `stty` layer | 3 |
| `src/step/term/signals.rs`, `tests/no_unsafe.rs`, `src/lib.rs`, `src/main.rs` | The one `unsafe` module, its guard and the `deny` | 3b |
| `src/step/term/grid.rs` | Cells, styles, cleaning, ANSI | 4 |
| `src/step/term/player.rs` | Moves over the engine | 5 |
| `src/step/term/screen.rs`, `panels.rs`, `values.rs` | Geometry, status and hint lines, panels, value text | 6 to 9, 22 |
| `src/step/term/keys.rs`, `app.rs` | Key decoding and the key state machine | 10, 11 |
| `src/flowchart/text.rs` | The text-art chart | 12 to 15 |
| `src/step/term/viewer.rs`, `run.rs` | The whole screen, the event loop | 23, 27 |
| `src/cli.rs`, `src/lib.rs`, `src/step/mod.rs` | `load_timeline`, `run_in`, the terminal arm, `Checked::text_charts` | 15, 28, 29 |
| `tests/term_support/mod.rs`, `tests/term_charts.rs`, `tests/term_charts/*` | Invariants and chart goldens | 16 to 21 |
| `tests/term_screens.rs`, `tests/term_screens/*` | Screen goldens | 24 to 26 |
| `tests/term_sweep.rs` | Every case, every position, both sizes | 30 |
| `tests/cli.rs`, `tests/spec_examples.rs`, `spec/v0.md`, `README.md` | The command and the docs | 29, 31, 32 |

---

## A. Raw mode and its restore

### Task 1: The terminal seam and its fake (`m9b/t01-seam`)

**Files:** `src/step/term/mod.rs` (new: `pub mod tty; pub mod fake;`), `src/step/term/tty.rs` (new), `src/step/term/fake.rs` (new), `src/step/mod.rs` (`pub mod term;`).

**Interfaces:**
- Produces: `Read` and `Terminal` as in P1 (without the three signal methods, which task 3b adds), and
  ```rust
  #[doc(hidden)] pub enum Input { Bytes(Vec<u8>), Timeout, Eof, Panic }
  #[doc(hidden)] pub struct FakeTerminal {
      pub log: Vec<String>, pub written: Vec<u8>, pub saved: String, pub tty: bool,
      pub size: Option<(usize, usize)>, pub input: std::collections::VecDeque<Input>,
      pub fail_save: bool, pub fail_raw: bool, pub fail_restore: bool, pub fail_write: bool,
      pub restored_after: Option<usize>,       // written.len() when restore was called
  }
  impl FakeTerminal { pub fn new() -> Self; pub fn with_input(self, input: Vec<Input>) -> Self; pub fn with_size(self, cols: usize, rows: usize) -> Self; }
  ```
  `new()` is a terminal (`tty: true`), saved string `"saved:1"`, size `Some((80, 24))`, no input. The fake logs `save`, `raw`, `restore SAVED`, `size`; `read` logs nothing; `Input::Bytes` copies into `buf` (truncating to its length) and returns `Read::Bytes(n)`; an empty script gives `Read::Eof`; `Input::Panic` panics with `fake terminal panic`. `fail_*` return `Err("fake failure")`.

- [ ] **Step 1: failing tests** in `fake.rs`:
  ```rust
  #[test]
  fn the_fake_logs_calls_and_replays_its_script() {
      let mut t = FakeTerminal::new().with_size(100, 30).with_input(vec![
          Input::Bytes(b"nq".to_vec()), Input::Timeout]);
      assert_eq!(t.save().unwrap(), "saved:1");
      t.raw().unwrap();
      assert_eq!(t.size(), Some((100, 30)));
      let mut buf = [0u8; 8];
      assert_eq!(t.read(&mut buf).unwrap(), Read::Bytes(2));
      assert_eq!(&buf[..2], b"nq");
      assert_eq!(t.read(&mut buf).unwrap(), Read::Timeout);
      assert_eq!(t.read(&mut buf).unwrap(), Read::Eof);        // the script ran out
      t.restore("saved:1").unwrap();
      assert_eq!(t.log, ["save", "raw", "size", "restore saved:1"]);
  }
  #[test] fn failure_switches_fail_only_their_call() { /* fail_save: save Err, raw Ok; fail_raw; fail_restore */ }
  #[test] #[should_panic(expected = "fake terminal panic")] fn a_panic_input_panics_on_read() { /* ... */ }
  ```
  `Read` derives `Debug, PartialEq`.
- [ ] **Step 2-3.** Implement; `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo test --lib step::term` prints `test result: ok. 3 passed`; the gate. Commit `Add the terminal seam and a recording fake`.

**Fail-proof:** a fake whose `read` ignores the script passes the log test only if the script is empty; the test reads `Bytes`, `Timeout` and the run-out `Eof` in order. A fake that logs the `read` calls breaks the exact `log` equality.
**Review model:** sonnet. **Risks:** none beyond naming; `Input::Panic` is the one way later tests make the loop panic.
**Estimate:** ~70 lines.

### Task 2: The session and the restore (`m9b/t02-session`) - risky

**Files:** `src/step/term/session.rs` (new), `src/step/term/mod.rs` (`pub mod session;`).

**Interfaces:**
- Produces: `pub const ENTER: &str`, `pub const LEAVE: &str` (P2) and
  ```rust
  pub fn session<T: Terminal>(term: &mut T, err: &mut dyn Write, body: impl FnOnce(&mut T) -> i32) -> i32;
  ```
  Behaviour exactly P2: `save` (Err: message, 3, stop), `raw` (Err: message, then restore and 3), write `ENTER`, body under `catch_unwind(AssertUnwindSafe(..))`, write `LEAVE`, `restore(&saved)` once, status. A panic gives 101 and `gloss: internal error: MSG\n` on `err`. A failed `restore` gives `the terminal settings could not be restored (fake failure); run stty sane\n` and turns 0 into 3. A write error in `ENTER` or `LEAVE` is ignored for `LEAVE` and treated like a failed `raw` for `ENTER`.

- [ ] **Step 1: failing tests** (unit, `session.rs`, on `FakeTerminal`):
  ```rust
  fn run(t: &mut FakeTerminal, body: impl FnOnce(&mut FakeTerminal) -> i32) -> (i32, String) {
      let mut err = Vec::new();
      let status = session(t, &mut err, body);
      (status, String::from_utf8(err).unwrap())
  }
  #[test]
  fn a_normal_exit_restores_once_in_order() {
      let mut t = FakeTerminal::new();
      assert_eq!(run(&mut t, |_| 0), (0, String::new()));
      assert_eq!(t.log, ["save", "raw", "restore saved:1"]);
      let w = String::from_utf8(t.written.clone()).unwrap();
      assert_eq!(w, format!("{ENTER}{LEAVE}"));
  }
  #[test]
  fn a_panic_in_the_body_still_restores_and_is_reported() {
      let mut t = FakeTerminal::new();
      let (status, err) = run(&mut t, |_| panic!("boom"));
      assert_eq!((status, err.as_str()), (101, "gloss: internal error: boom\n"));
      assert_eq!(t.log, ["save", "raw", "restore saved:1"]);
      assert!(String::from_utf8(t.written.clone()).unwrap().ends_with(LEAVE));
  }
  #[test]
  fn a_panic_with_a_formatted_message_and_a_non_string_payload() { /* panic!("n={}", 3) -> "n=3"; std::panic::panic_any(7u8) -> "unknown" */ }
  #[test] fn the_body_status_is_returned() { /* 5 -> 5, restore still logged */ }
  #[test] fn a_failed_save_touches_nothing() {
      // fail_save: (3, "gloss step --view terminal cannot use the terminal (fake failure)\n"),
      // log == ["save"], written empty, the body never runs (set a flag in the closure).
  }
  #[test] fn a_failed_raw_still_restores() { /* log == ["save","raw","restore saved:1"], status 3, message as above, body not run */ }
  #[test] fn a_failed_restore_is_reported_and_makes_success_a_failure() { /* (3, "the terminal settings could not be restored (fake failure); run stty sane\n") ; a body status of 2 stays 2 */ }
  #[test] fn restore_gets_exactly_the_saved_string() { /* t.saved = "gfmt1:cflag=4b00:x y"; log has "restore gfmt1:cflag=4b00:x y" */ }
  ```
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::session` (8 passed); the gate. Commit `Restore the terminal on every exit, a panic included`.

**Fail-proof:** a session that restores only after a normal return passes the first test and fails the panic test (its log lacks `restore`). A session that restores before writing `LEAVE` passes the log test; the fake therefore records the length of `written` at `restore` time in `restored_after: Option<usize>`, and a test asserts it equals the final `written.len()` (so `LEAVE` was written first). A session that calls `restore` twice (once in a `Drop`, once by hand) fails the exact log. A session that lets the panic payload escape (`resume_unwind`) aborts the test run.
**Review model:** **opus** first (risky: the restore is the design's named top-tier review), then sonnet for any re-review. The opus reviewer is asked: every exit path, an unwinding panic inside `write`, a panic payload that panics on `Drop`, and whether `ENTER` can be written without a later `LEAVE`.
**Risks:** `catch_unwind` needs the body to be unwind-safe; `AssertUnwindSafe` is sound because the terminal is only used afterwards to restore, which does not read state the body may have left half-written. `std::process::exit` or an abort inside the body skips the restore (documented in P2).
**Estimate:** ~85 lines.

### Task 3: The `stty` layer (`m9b/t03-stty`) - risky

**Files:** `src/step/term/std_tty.rs` (new), `src/step/term/mod.rs` (`pub mod std_tty;`).

**Interfaces:**
- Produces: `pub struct StdTerminal { stty: Stty }` with `StdTerminal::new()`; `struct Stty { program: String }` with `fn run(&self, args: &[&str], stdin: Stdio) -> Result<String, String>`; pure helpers `fn parse_size(s: &str) -> Option<(usize, usize)>` (`"24 80\n"` gives `(80, 24)`; anything else `None`) and `fn args(op: &Op) -> Vec<String>`. The commands, with nothing between them and `std::process::Command` (no shell, arguments as separate strings): save `stty -g`; raw `stty raw -echo min 0 time 1` (P3); restore `stty SAVED` (the saved string is one argument, so it cannot be split or interpreted); size `stty size`. `Stty::run` inherits standard input in production (`Stdio::inherit()`), because `stty` acts on its standard input; the tests pass `Stdio::null()`. Failure text is `stty ARGS failed: STDERR_TRIMMED` (or `cannot run PROGRAM: IO_ERROR` when the program cannot start).
- `impl Terminal for StdTerminal`: `is_terminal` is `stdin().is_terminal() && stdout().is_terminal()`; `read` loops on `ErrorKind::Interrupted`, maps `Ok(0)` to `Read::Timeout` (P3: it never returns `Eof`); `write` is `write_all` then `flush` on a locked standard output.

- [ ] **Step 1: failing tests:**
  ```rust
  #[test] fn parse_size_reads_rows_then_columns() {
      assert_eq!(parse_size("24 80\n"), Some((80, 24)));
      assert_eq!(parse_size("0 0\n"), Some((0, 0)));
      for bad in ["", "24", "a b", "24 80 1", "-1 80"] { assert_eq!(parse_size(bad), None, "{bad}"); }
  }
  #[test] fn the_commands_are_the_ones_the_design_names() {
      assert_eq!(args(&Op::Save), ["-g"]);
      assert_eq!(args(&Op::Raw), ["raw", "-echo", "min", "0", "time", "1"]);
      assert_eq!(args(&Op::Size), ["size"]);
      assert_eq!(args(&Op::Restore("a b;c".into())), ["a b;c"]);       // one argument, never split
  }
  #[test] fn stty_without_a_terminal_fails_with_its_own_message() {
      let s = Stty { program: "stty".into() };
      let e = s.run(&["-g"], Stdio::null()).unwrap_err();
      assert!(e.starts_with("stty -g failed: "), "{e}");
  }
  #[test] fn a_missing_program_says_so() {
      let s = Stty { program: "gloss-no-such-stty".into() };
      let e = s.run(&["-g"], Stdio::null()).unwrap_err();
      assert!(e.starts_with("cannot run gloss-no-such-stty: "), "{e}");
  }
  #[test] fn raw_on_a_missing_program_is_an_error_not_a_panic() { /* a StdTerminal whose Stty program is missing: raw() is Err("cannot run ...") */ }
  ```
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::std_tty` (5 passed); the gate. Commit `Drive the terminal through stty`.

**Fail-proof:** `parse_size` with the pair swapped passes `0 0` and fails `24 80`. A `Restore` built by `format!("stty {saved}")` and run through `sh -c` passes ordinary strings and fails the `a b;c` argument test. `stty_without_a_terminal_fails_with_its_own_message` is the one place the real `stty` is started: with `Stdio::null()` it cannot touch the developer's terminal and it fails on both macOS (`stdin isn't a terminal`) and Linux, so a layer that swallows the error (returns `Ok("")`) fails the test.
**Review model:** **opus** first (risky: the layer that changes a person's terminal settings, an argument that comes from a command's own output); sonnet after.
**Risks:** the real raw mode, a real timed read and a real restore cannot be exercised by `cargo test`. They are checked once by hand after the last task ("Real terminal" in "After the last task"); this task's evidence is the argument list and the error plumbing. `stty raw -echo min 0 time 1` is accepted by macOS and Linux `stty` (POSIX; `min` and `time` after `raw` override its defaults).
**Estimate:** ~80 lines.

### Task 3b: Signal handling (`m9b/t03b-signals`) - risky

**Files:** `src/step/term/signals.rs` (new, the only file with `unsafe`), `src/step/term/mod.rs` (`#[allow(unsafe_code)] mod signals;`, the one place the lint is relaxed), `src/step/term/tty.rs` (three methods, P1), `src/step/term/fake.rs`, `src/step/term/session.rs`, `src/step/term/std_tty.rs` (delegate to `signals`), `src/lib.rs` and `src/main.rs` (`#![deny(unsafe_code)]`), `tests/no_unsafe.rs` (new).

**Interfaces:**
- Produces, in `signals.rs` (P25): `pub(crate) struct Handlers { saved: Vec<(i32, usize)> }` with `Handlers::install() -> Result<Handlers, String>` and `Handlers::uninstall(self)`; `pub(crate) fn pending() -> Option<i32>`; `pub(crate) fn clear()`; a private `extern "C" fn on_signal(sig: i32)`; a private `fn set_handler(sig: i32, handler: usize) -> Result<usize, String>` (calls `signal`, returns the previous handler, `Err` on `SIG_ERR`); `const SIGHUP: i32 = 1; SIGINT: i32 = 2; SIGTERM: i32 = 15;` (the same numbers on x86-64 Linux and arm64 macOS). The FFI is exactly `unsafe extern "C" { fn signal(signum: i32, handler: usize) -> usize; }` (Rust 2024 needs `unsafe extern`; a function pointer and `usize` are the same size on both targets, `SIG_DFL` is 0, `SIG_IGN` is 1, `SIG_ERR` is `usize::MAX`). A test-only `unsafe extern "C" { fn raise(sig: i32) -> i32; }` sits in the same file's test module.
- `Terminal` gains `install_signals`, `pending_signal`, `uninstall_signals` (P1). `StdTerminal` keeps an `Option<Handlers>` and delegates. `FakeTerminal` logs `install signals` and `uninstall signals`, fails `install_signals` with `fake failure` when `fail_install`, and returns `pending_signal` per `signal_after` (counted in `read` calls).
- `session` (P2, P25): `save`, `install_signals` (Err: message `gloss step --view terminal cannot use the terminal (WHY)`, then `restore` and `uninstall_signals` and 3, body not run), `raw`, `ENTER`, body, `LEAVE`, `restore`, `uninstall_signals`; after the restore, a `pending_signal() == Some(n)` makes the status `128 + n` whatever the body returned (a signal wins over 0 and over 3), with nothing written to `err`.
- The task-2 session tests gain the two signal lines in their expected logs (`install signals` after `save`, `uninstall signals` last); that is the only change to an existing test, and it follows from P25.
- `tests/no_unsafe.rs`: walks `src/` and `tests/` and fails on any of the tokens `unsafe {`, `unsafe fn`, `unsafe impl`, `unsafe trait`, `unsafe extern`, `extern "C"` and `allow(unsafe_code)` in a file other than `src/step/term/signals.rs` (for the first six) and `src/step/term/mod.rs` (for the `allow`), skipping `tests/no_unsafe.rs` itself; the page's CSP text `'unsafe-inline'` does not match any token.

**The crate today:** there is no `unsafe` in `src/`, `tests/` or `Cargo.toml`, and no `#![forbid(unsafe_code)]`, `#![deny(...)]` or `[lints]` table (checked at 33ae5436). So this task adds the guard rather than lifting one: `#![deny(unsafe_code)]` at the top of the library root and of `src/main.rs`, which `#[allow(unsafe_code)]` on the one `mod signals;` declaration overrides (`deny`, not `forbid`, so that an `allow` is possible). Every `unsafe` block carries a `// SAFETY:` comment saying why the call is sound (`signal` is given a valid handler of the C ABI that only stores into an atomic, and a signal number from the three constants).

- [ ] **Step 1: failing tests:**
  ```rust
  // signals.rs, flag logic (no signal is sent)
  #[test] fn the_first_signal_wins_and_clear_resets() {
      clear(); assert_eq!(pending(), None);
      on_signal(SIGTERM); on_signal(SIGINT);
      assert_eq!(pending(), Some(SIGTERM));          // not the later SIGINT
      clear(); assert_eq!(pending(), None);
  }
  #[test] fn the_handler_only_touches_an_atomic() {
      // reads this file's text between the lines `// handler begin` and `// handler end`
      // and asserts none of: format!, println!, eprintln!, vec!, String, Vec, Box, Mutex, write, stty, Command, alloc
  }
  // the one test that sends a real signal (see below)
  #[cfg(unix)]
  #[test] fn a_real_sighup_sets_the_flag_and_the_old_handler_comes_back() {
      clear();
      let prev = set_handler(SIGHUP, on_signal as usize).unwrap();       // low level: always installs
      assert_eq!(prev, 0, "the test binary starts with the default action for SIGHUP");
      // SAFETY: raise delivers SIGHUP to this thread, whose handler is now on_signal.
      assert_eq!(unsafe { raise(SIGHUP) }, 0);
      assert_eq!(pending(), Some(SIGHUP));
      let back = set_handler(SIGHUP, prev).unwrap();
      assert_eq!(back, on_signal as usize);                              // uninstall puts the old one back
      clear();
  }
  #[test] fn install_leaves_an_ignored_signal_ignored() {
      // pure: `plan(&[previous handlers]) -> which signals to take over`: a previous SIG_IGN (1) is skipped
      // (nohup keeps working); SIG_DFL (0) and any other value are taken over
  }
  // session.rs, on FakeTerminal
  #[test] fn the_order_is_save_install_raw_restore_uninstall() {
      // log == ["save","install signals","raw","restore saved:1","uninstall signals"]
  }
  #[test] fn a_failed_install_restores_and_uninstalls_and_never_runs_the_body() { /* fail_install: log == ["save","install signals","restore saved:1","uninstall signals"], status 3, message "...(fake failure)" */ }
  #[test] fn a_panic_still_uninstalls() { /* log ends with "restore saved:1","uninstall signals"; status 101 */ }
  #[test] fn a_caught_signal_makes_the_status_128_plus_its_number() {
      for (sig, want) in [(SIGINT, 130), (SIGHUP, 129), (SIGTERM, 143)] {
          // FakeTerminal with signal_after = Some((0, sig)); the body returns 0 (and, in a second run, 3)
          // -> status == want, err empty, log still ends "restore saved:1","uninstall signals"
      }
  }
  #[test] fn no_signal_leaves_the_body_status_alone() { /* 0 -> 0, 5 -> 5 */ }
  // tests/no_unsafe.rs
  #[test] fn unsafe_exists_only_in_the_signals_module() { /* the walk above; plus a self-test on a TempDir holding a file with `unsafe {` that the walk rejects */ }
  ```
- [ ] **Step 2-3.** Implement; `CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 cargo test --lib step::term` and `cargo test --test no_unsafe`; the gate (clippy with `-D warnings` must accept the one `unsafe` module; `deny(unsafe_code)` must be satisfied everywhere else). Commit `Catch SIGINT, SIGHUP and SIGTERM so the terminal is restored`.

**The real-signal test.** It is included, once, because it is the only evidence the C call works on the platform. It cannot kill the test binary because (1) it installs the handler before it raises, with the low-level `set_handler`, which does not apply the "leave ignored alone" rule, and asserts the install succeeded; (2) `raise` sends the signal to the calling thread only, and the handler stores into an atomic and returns; (3) it is the only test that sends a signal and the only one that reads the global flag besides the pure flag test, so the two tests that touch the static (`the_first_signal_wins...` and this one) must not run at once: both take a `static LOCK: Mutex<()>` declared in the test module and clear the flag first. If the handler were missing, `SIGHUP`'s default action would end the test binary and `cargo test` would report the failure loudly (a signal exit, not a pass). It is `#[cfg(unix)]`, the only platforms the compiler's tests run on.

**Fail-proof:** a handler that records the last signal returns 143 for SIGINT then SIGTERM and fails `the_first_signal_wins`. A handler that allocates, prints or calls `stty` fails `the_handler_only_touches_an_atomic` (a source scan, not a proof of async-signal-safety: the opus review is the proof, with the rule that the body is one `compare_exchange`). A session that installs after `raw` fails the exact log; one that uninstalls before `restore` fails it too; one that forgets to uninstall on the panic path fails `a_panic_still_uninstalls`. A session that lets the body status win over a signal fails the 128-plus test with a body status of 3. An `install` that overwrites `SIG_IGN` fails the ignore test (it would break `nohup gloss step ...`, which cannot run anyway without a terminal, but a backgrounded job started with `trap '' INT` keeps its meaning). A second `unsafe` anywhere, or an `extern "C"` block elsewhere, fails `no_unsafe`, and a missing `deny` is caught by the walk's check that `src/lib.rs` and `src/main.rs` contain `#![deny(unsafe_code)]`. A `signal` declaration with the wrong return type would not be caught by a test on one platform: the review checks it against both ABIs, and the real-signal test checks the previous-handler value (`0`) and its restoration on the platform it runs on.
**Review model:** **opus** first (risky: the crate's only `unsafe`, process-wide state, async-signal-safety, the C ABI on two targets); sonnet for every re-review. The opus reviewer is asked: is `on_signal` async-signal-safe, is `signal` (BSD semantics, restarting reads) really what both targets give, what happens if a signal arrives between `install` and `raw`, between `restore` and `uninstall`, or during `catch_unwind`, and whether the previous handlers are restored on every path.
**Risks:** (1) `signal` has implementation-defined semantics in the C standard; glibc and macOS both give BSD semantics (the handler stays installed, system calls restart), which the plan relies on only for "the handler stays installed" and "reads restart", and the loop does not depend on either, because it reads with a 0.1 s timeout. `sigaction`'s `struct sigaction` differs between Linux and macOS, so it is not used. (2) The flag is a process-wide static: two sessions in one process share it, so `Handlers::install` clears it, and tests that touch it hold the lock. (3) A signal that arrives during `restore`'s `stty` child is recorded and acted on at the next `pending_signal` read, which is after the restore: the restore always completes first.
**Estimate:** ~95 lines (the source scan and the walk are about 30 of them).

---

## B. The screen grid and the panels

### Task 4: The grid, its cleaning and its ANSI form (`m9b/t04-grid`) - risky

**Files:** `src/step/term/grid.rs` (new), `src/step/term/mod.rs` (`pub mod grid;`).

**Interfaces:**
- Produces:
  ```rust
  #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Style { Plain, Reverse, Dim, Heading, Fail, Answer }
  #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct Cell { pub ch: char, pub style: Style }
  #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct Rect { pub col: usize, pub row: usize, pub w: usize, pub h: usize }
  pub struct Grid { /* w, h, cells row-major */ }
  impl Grid {
      pub fn new(w: usize, h: usize) -> Grid;                       // all Plain spaces
      pub fn width(&self) -> usize; pub fn height(&self) -> usize;
      pub fn cell(&self, col: usize, row: usize) -> Cell;
      pub fn put(&mut self, col: usize, row: usize, text: &str, style: Style) -> usize;  // cells written; clipped at the right edge and below; cleaned (P6)
      pub fn put_clipped(&mut self, r: Rect, row: usize, text: &str, style: Style);       // inside r, cut with `…` when longer than r.w (never below r)
      pub fn fill(&mut self, r: Rect, ch: char, style: Style);
      pub fn restyle(&mut self, r: Rect, style: Style);               // keeps the chars
      pub fn text(&self) -> String;                                   // rows right-trimmed, joined by '\n', ending with '\n'
      pub fn ansi(&self, colour: bool) -> Vec<u8>;
  }
  pub fn clean(c: char) -> char;                                      // P6
  ```
- `ansi`: for each row `ESC [ row+1 ; 1 H`, then runs of equal style: `ESC [ 0 m`, the SGR of the style (P7; no SGR for `Plain`), the characters. After the last row `ESC [ 0 m`. No `\n`, no `\r`. `colour == false` is `NO_COLOR`.

- [ ] **Step 1: failing tests:**
  ```rust
  #[test]
  fn control_characters_never_reach_the_screen() {
      let mut g = Grid::new(40, 1);
      g.put(0, 0, "a\u{1b}[2Jb\u{7}\u{9b}c\u{202e}d\r\n\te", Style::Plain);
      assert_eq!(g.text(), "a·[2Jb··c·d·· e\n");
  }
  #[test]
  fn the_only_escapes_in_the_output_are_the_ones_the_viewer_writes() {
      let mut g = Grid::new(30, 2);
      g.put(0, 0, "\u{1b}]0;title\u{7}\u{1b}[31mred", Style::Reverse);
      g.put(0, 1, "x\u{9b}31m", Style::Answer);
      assert_eq!(only_known_escapes(&g.ansi(true)), Ok(()));
  }
  fn only_known_escapes(b: &[u8]) -> Result<(), String> { /* after each 0x1b: '[' then [0-9;?]* then one of H m J l h; no other control byte anywhere */ }
  #[test] fn the_checker_itself_rejects_a_bare_escape() { assert!(only_known_escapes(b"\x1b]0;x\x07").is_err()); }
  #[test] fn put_clips_at_the_edges_and_reports_the_cells_written() { /* put at col 38 of a 40-wide grid with "abcdef" writes 2; a row past the height writes 0 */ }
  #[test] fn put_clipped_cuts_with_an_ellipsis_inside_its_rect() { /* "abcdefghij" in w=6 -> "abcde…"; exact fit unchanged; w=1 -> "…"; w=0 writes nothing */ }
  #[test] fn text_trims_trailing_spaces_and_ends_with_a_newline() { /* an empty 3x2 grid is "\n\n" */ }
  #[test] fn reverse_survives_no_colour_and_colours_do_not() {
      let mut g = Grid::new(10, 1);
      g.put(0, 0, "a", Style::Reverse); g.put(1, 0, "b", Style::Heading);
      g.put(2, 0, "c", Style::Fail);    g.put(3, 0, "d", Style::Answer); g.put(4, 0, "e", Style::Dim);
      let on = String::from_utf8(g.ansi(true)).unwrap();
      let off = String::from_utf8(g.ansi(false)).unwrap();
      for sgr in ["\x1b[7m", "\x1b[1;36m", "\x1b[1;31m", "\x1b[33m", "\x1b[2m"] { assert!(on.contains(sgr), "{sgr}"); }
      assert!(off.contains("\x1b[7m") && off.contains("\x1b[2m") && off.contains("\x1b[1m"));
      for colour in ["\x1b[1;36m", "\x1b[1;31m", "\x1b[33m"] { assert!(!off.contains(colour), "{colour}"); }
  }
  #[test] fn ansi_positions_each_row_and_writes_no_newline() { /* contains "\x1b[1;1H" and "\x1b[2;1H", no '\n' or '\r' */ }
  ```
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::grid` (7 passed); the gate. Commit `Add the screen grid with program text cleaned of control characters`.

**Fail-proof:** a `put` that cleans only `ESC` passes the first line of the escape test and fails on `U+009B` and `U+202E`; `only_known_escapes` rejects any other control byte, and `the_checker_itself_rejects_a_bare_escape` shows the checker can fail. A `text()` that does not trim makes every golden carry trailing spaces and fails the exact `"\n\n"` test. An `ansi` that emits colour under `NO_COLOR` fails the last-but-one test.
**Review model:** **opus** first (risky: untrusted program text becomes terminal output; the review asks whether any path writes a `Cell.ch` or other program-derived string to `write` without `clean`, and whether the C1 and bidi lists are complete); sonnet after.
**Risks:** every later task draws through `Grid::put` and never writes bytes itself; the sweep (task 30) re-checks the whole output of hostile text.
**Estimate:** ~90 lines.

### Task 5: The player (`m9b/t05-player`)

**Files:** `src/step/term/player.rs` (new), `src/step/term/mod.rs` (`pub mod player;`).

**Interfaces:**
- Produces: `pub struct Player { /* timeline, model, pos, applied (cfg(test) counter) */ }` with `Player::new(Timeline) -> Player`, `pos() -> usize`, `len() -> usize` (steps), `model() -> &Model`, `timeline() -> &Timeline`, `goto(&mut self, p: usize) -> Result<(), String>` (clamped to `0..=len`; applies the steps `pos..p` forward, or undoes `p..pos` in reverse, one `Change` list at a time; an `Err` from `apply` or `undo` is returned as `step N: WHY` and leaves the player at the position reached), `next`, `back`, `over`, `out`, `first`, `last` (each a `goto`; `over` and `out` are `Timeline::over(pos)` and `Timeline::out(pos)`), `caption() -> &str` (`""` at position 0, else `steps[pos-1].caption`).

- [ ] **Step 1: failing tests** (unit; the case is `tests/trace_cases/call_recursion` read as `nav.rs`'s tests read it):
  ```rust
  #[test]
  fn going_from_any_position_to_any_other_gives_the_forward_model() {
      let t = timeline();
      let mut m = t.initial();
      let mut want = vec![m.dump()];
      for s in &t.steps { for c in &s.changes { m.apply(c).unwrap(); } want.push(m.dump()); }
      let mut p = Player::new(t);
      for a in 0..=p.len() { for b in 0..=p.len() {
          p.goto(a).unwrap(); p.goto(b).unwrap();
          assert_eq!(p.model().dump(), want[b], "{a} -> {b}");
          assert_eq!(p.pos(), b);
      } }
  }
  #[test] fn over_and_out_use_the_engines_navigation() { /* at 1: over() == t.over(1) == 9; at 4: out() == 8; at the end both stay */ }
  #[test] fn next_and_back_stop_at_the_ends() { /* back at 0 stays 0; next at len stays len; first/last */ }
  #[test] fn goto_clamps() { /* goto(99) == len */ }
  #[test] fn one_move_applies_only_that_steps_changes() {
      // goto(4) then goto(5): the counter grew by steps[4].changes.len(), not by 5 steps' worth
  }
  #[test] fn the_caption_is_the_last_applied_steps() { /* "" at 0; steps[2].caption at 3 */ }
  ```
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::player` (6 passed); the gate. Commit `Move the step model forwards and back for the terminal`.

**Fail-proof:** a player that only applies forward and rebuilds from `initial()` on a back move passes the all-pairs test and fails `one_move_applies_only_that_steps_changes` (the counter would grow by `p` steps). A player that implements `over` as `next` passes a straight-line case and fails `call_recursion`, whose answers (9, 8) come from `nav.rs`.
**Review model:** sonnet. **Risks:** none; the engine does the work.
**Estimate:** ~75 lines.

### Task 6: The frame: geometry, status and hint lines (`m9b/t06-frame`)

**Files:** `src/step/term/screen.rs` (new), `src/step/term/mod.rs` (`pub mod screen;`).

**Interfaces:**
- Produces: `pub struct Panels { pub wide: bool, pub source: Rect, pub chart: Option<Rect>, pub calls: Rect, pub condition: Rect, pub values: Option<Rect>, pub output: Option<Rect> }`; `pub fn panels(w: usize, h: usize, show_values: bool) -> Panels` per P8 (`chart` and `values`/`output` are `Some` as P8 says: wide has all three; narrow has `chart` unless `show_values`, and `values` and `output` only when `show_values`); `pub const HINT: &str` (P9); `pub fn status_line(width: usize, pos: usize, steps: usize, caption: &str, playing: Option<u32>) -> String` (exactly `width` characters); `pub fn hint_line(width: usize, jump: Option<(&str, usize)>) -> String` (exactly `width` characters, padded with spaces); `pub fn frame(grid: &mut Grid, r: Rect, title: &str)` (border `┌ ─ ┐ │ └ ┘`, the title as `┌ TITLE ──…┐`, cut with `…` if long; the border's title in `Heading`); `pub fn too_small(w: usize, h: usize) -> Grid`-style notice text `the terminal is W by H; gloss step needs at least 80 by 24`.

- [ ] **Step 1: failing tests** (all exact):
  ```rust
  #[test] fn at_80_by_24_the_panels_are_where_p8_says() {
      let p = panels(80, 24, false);
      assert_eq!(p.source, Rect { col: 0, row: 1, w: 40, h: 11 });
      assert_eq!(p.calls, Rect { col: 0, row: 12, w: 40, h: 7 });
      assert_eq!(p.condition, Rect { col: 0, row: 19, w: 40, h: 4 });
      assert_eq!(p.chart, Some(Rect { col: 40, row: 1, w: 40, h: 22 }));
      assert_eq!((p.values, p.output), (None, None));
      let p = panels(80, 24, true);
      assert_eq!((p.chart, p.values, p.output), (None,
          Some(Rect { col: 40, row: 1, w: 40, h: 11 }), Some(Rect { col: 40, row: 12, w: 40, h: 11 })));
  }
  #[test] fn at_120_by_40_it_is_wide_and_show_values_changes_nothing() { /* the P8 numbers; panels(120,40,true) == panels(120,40,false) */ }
  #[test] fn the_threshold_is_120() { /* 119 narrow, 120 wide */ }
  #[test] fn panels_tile_the_body_with_no_gap_and_no_overlap() { /* for sizes (80,24) (101,30) (119,50) (120,24) (200,60): paint each rect's cells in a counter grid over rows 1..h-1; every body cell is covered exactly once (the chart/values pair counts once) */ }
  #[test] fn the_status_line_is_exact() {
      assert_eq!(status_line(40, 5, 10, "line 3: calling gcd", None),
                 "step 5 of 10 | line 3: calling gcd | paused");
      // truncated caption keeps the state whole
      assert_eq!(status_line(30, 5, 10, "line 3: calling gcd with a = 48", Some(5)),
                 "step 5 of 10 | line 3: … | playing x5");
  }
  #[test] fn the_hint_is_eighty_characters_and_cut_to_the_width() { assert_eq!(HINT.chars().count(), 80); assert_eq!(hint_line(80, None), HINT); assert_eq!(hint_line(120, None).chars().count(), 120); assert_eq!(hint_line(10, None), "n/b step  "); }
  #[test] fn typing_a_number_replaces_the_hint() { assert!(hint_line(80, Some(("12", 10))).starts_with("jump to step (0 to 10): 12")); }
  #[test] fn a_frame_draws_a_titled_border() { /* frame at (0,0,12,4) titled "calls": row0 "┌ calls ───┐", rows 1-2 "│          │", row 3 "└──────────┘"; the title cells are Heading */ }
  ```
  (Compute the `status_line(30, …)` expectation by the rule: width 30, `STATE` is `playing x5` (10), the fixed parts `step 5 of 10 | ` (15) and ` | ` (3) leave `30 - 15 - 3 - 10 = 2` for the caption: `l…`. The test's literal must be that exact result, so write it from the rule, not from the first output.)
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::screen` (8 passed); the gate. Commit `Lay out the terminal screen and its status and hint lines`.

**Fail-proof:** a tiling that leaves a one-row gap passes the rect literals only if the literals were copied from it; the tiling test counts coverage independently. A status line that truncates the state with the caption fails the second assertion. A `HINT` of 81 characters fails the count.
**Review model:** sonnet. **Risks:** the 80x24 and 120x40 numbers are P8's; a change to them is a ruling change.
**Estimate:** ~90 lines.

### Task 7: Source and calls panels (`m9b/t07-source-calls`)

**Files:** `src/step/term/panels.rs` (new), `src/step/term/mod.rs` (`pub mod panels;`).

**Interfaces:**
- Produces: `pub fn draw_source(g: &mut Grid, r: Rect, source: &[String], cursor_line: u32, waiting: &[u32])` (P10: the panel's border is drawn by the caller with `frame`; `r` is the whole panel and the content is inside it); `pub fn draw_calls(g: &mut Grid, r: Rect, frames: &[Frame])` (P11).

- [ ] **Step 1: failing tests** (a 10-line program, `r = Rect { col: 0, row: 0, w: 24, h: 8 }`, inner 22 by 6, so `Grid::text()` rows are compared exactly):
  - `the_current_line_has_a_marker_and_is_reverse`: cursor 3: row text `> 3 set a to 1`... the row string is built by the rule `G NNN TEXT` with `NN` two digits (`> ` + ` 3` + space), and the whole inner width of that row has `Style::Reverse` while others do not.
  - `a_waiting_call_line_is_marked_and_dim`: `waiting = [2]` gives `~ ` and `Dim`; the current line wins when it is also waiting.
  - `the_window_is_paged`: for `n = 10`, `h = 6`: current line 7 (0-based 6) shows lines 5 to 10 (`min((6/6)*6, 10-6) = 4`, first visible line 5 when 1-based) and line 3 shows 1 to 6; assert the first visible number each time for lines 1..=10 equals the formula.
  - `a_long_line_is_cut_with_an_ellipsis`, `line_numbers_widen_for_a_hundred_lines` (a 120-line source: three digits).
  - `calls_list_frames_bottom_up_with_the_top_marked` (`start`, `gcd  (line 8)`, `gcd  (line 3)`; the top has `> `), `too_many_frames_show_a_count_first` (`r.h` allows 3 rows, 6 frames: `… 3 more` then the last two), `a_cursor_line_past_the_source_draws_no_marker`.
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::panels` (7 passed); the gate. Commit `Draw the source and calls panels`.

**Fail-proof:** centring instead of paging passes `the_current_line_has_a_marker_and_is_reverse` and fails the formula test over all 10 lines. A reverse that stops at the text's end fails the style assertion over the whole inner width. Dropping the "current wins" rule makes the current line `~`.
**Review model:** sonnet. **Risks:** none.
**Estimate:** ~90 lines.

### Task 8: Value text and fitting (`m9b/t08-values`)

**Files:** `src/step/term/values.rs` (new), `src/step/term/mod.rs` (`pub mod values;`).

**Interfaces:**
- Produces: `pub struct Span { pub text: String, pub style: Style }`; `pub fn spans(v: &Value, at: &Loc, marks: &[Mark]) -> Vec<Span>` (P11's words; a list item at `at ++ [Item(i)]` is `Reverse` when a mark has `at` equal to the *list's* `at` and `item == i`; the recursion extends `at.path` with `Seg::Item(i)` for list items and `Seg::Field(f)` for record fields; the root of a mark is compared as is, so the caller passes `at` with `Root::Frame(top)` or `Root::Table(i)`); `pub fn fit(spans: Vec<Span>, width: usize) -> Vec<Span>`; `pub fn plain(spans: &[Span]) -> String`.
- `fit`: total length at most `width`: unchanged. Otherwise let `me` be the end of the first `Reverse` span (none: 0). Try no prefix: slice `[0, width-1)` plus `…`, valid if `me <= width - 1`. Else prefix `…`: `e = min(total, me + 3)`; the window has `width - 1 - (e < total) as usize` cells ending at `e`; add a suffix `…` when `e < total`. The marked span stays `Reverse` and whole whenever its length is at most `width - 2`.

- [ ] **Step 1: failing tests:**
  ```rust
  fn n(s: &str) -> Value { Value::Number(s.into()) }
  #[test] fn values_read_as_show_writes_them() {
      assert_eq!(plain(&spans(&n("3"), &loc(), &[])), "3");
      assert_eq!(plain(&spans(&Value::Text("a \"b\"".into()), &loc(), &[])), "\"a \"\"b\"\"\"");
      assert_eq!(plain(&spans(&Value::List(vec![]), &loc(), &[])), "empty list");
      assert_eq!(plain(&spans(&Value::List(vec![n("1"), n("2")]), &loc(), &[])), "list of 1, 2");
      assert_eq!(plain(&spans(&Value::Truth(true), &loc(), &[])), "yes");
      assert_eq!(plain(&spans(&Value::Nothing("Item".into()), &loc(), &[])), "nothing");
  }
  #[test] fn records_and_nested_lists_use_parentheses_inside_lists() {
      // Expense with name "Tea", amount 3 ; list of (Expense with name "Tea", amount 3), (Expense with ...)
      // list of (list of 1, 2), (list of 3)
  }
  #[test] fn the_marked_item_is_reverse() { /* list of 1,2,3 marked item 2: exactly the span "2" is Reverse */ }
  #[test] fn a_mark_on_a_nested_list_marks_that_list_only() { /* grid = list of (list of 1,2),(list of 3); mark at item 1 of grid, item 2 -> "2" in row 1 is Reverse, no other */ }
  #[test] fn a_mark_of_another_place_marks_nothing() { /* same list under a different name */ }
  #[test] fn fit_leaves_a_short_value_alone() { /* width >= total: identical spans */ }
  #[test] fn fit_cuts_the_right_end_when_the_mark_is_early_or_absent() {
      assert_eq!(plain(&fit(one("abcdefghij", None), 6)), "abcde…");
      assert_eq!(plain(&fit(one("abcdefghij", Some(4..5)), 6)), "abcde…");
  }
  #[test] fn fit_scrolls_to_a_late_mark() {
      assert_eq!(plain(&fit(one("abcdefghij", Some(7..8)), 6)), "…fghij");
      assert_eq!(plain(&fit(one("abcdefghij", Some(5..6)), 6)), "…fghi…");
  }
  #[test] fn fit_never_exceeds_the_width_and_keeps_the_mark() {
      // for every width 4..=40 and every mark position of a 60-character value:
      // chars <= width, and the Reverse span's text is present and Reverse
  }
  ```
  (`one(text, mark)` builds one `Plain` span with an optional `Reverse` sub-range split out; the exact strings above are computed from the `fit` rule.)
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::values` (9 passed); the gate. Commit `Write values in show's words with the loop's item marked`.

**Fail-proof:** a `fit` that always cuts on the right passes the first two tests and fails `fit_scrolls_to_a_late_mark`; the all-widths test is the property that would catch an off-by-one at the window edge. A `spans` that marks by the item's value (every `2`) instead of the place marks two cells in `list of 2, 2`; add that list to `the_marked_item_is_reverse` (mark item 2: only the second `2` is Reverse).
**Review model:** sonnet. **Risks:** none; the words follow `trace::value::say` (F7) and the tests pin them.
**Estimate:** ~95 lines.

### Task 9: Values, output and condition panels (`m9b/t09-values-output`)

**Files:** `src/step/term/panels.rs`.

**Interfaces:**
- Produces: `pub fn draw_values(g: &mut Grid, r: Rect, model: &Model)`, `pub fn draw_output(g: &mut Grid, r: Rect, model: &Model)`, `pub fn draw_condition(g: &mut Grid, r: Rect, model: &Model)`, all per P11 (the border and title are the caller's). `draw_values` takes the top frame (`model.frames.last()`), builds each variable's `Loc` (`Root::Frame(top)`, name, empty path) and each table's (`Root::Table(i)`), calls `values::spans` with `model.marks` and `values::fit` with the inner width minus the `NAME = ` prefix.

- [ ] **Step 1: failing tests** (models built with `Model::new` plus `apply` of hand-made changes, or taken from `timeline_of(loop_list)` at a position, as the unit tests of `nav.rs` do):
  - `variables_come_in_order_then_tables` (rows `a = 48`, `b = 36`, `expenses (table) = empty list`), `only_the_top_frame_is_shown` (`call_recursion` at position 5: the callee's `a`, `b`, not `start`'s), `the_loop_marker_is_reverse_on_the_walked_cell` (`loop_list` at a loop step: the marked cell of `list of …` is `Reverse`, and `Reverse` appears nowhere else on that row), `a_table_marker_is_shown` (`loop_table`), `rows_past_the_panel_become_a_count` (a frame of 12 variables in 4 rows: three rows then `… 9 more`), `a_long_value_keeps_its_marked_item_visible`.
  - `output_shows_the_last_rows_that_fit` (10 lines in 4 rows: lines 7 to 10), `answers_are_styled_apart` (`ask_then_set`: the answer row is `Style::Answer`, the question row `Plain`), `a_failure_is_the_last_row` (`fail_item` at the end: `failure 3: MESSAGE` in `Style::Fail`, exact text from the case's `.steps` file), `markup_in_output_is_plain_text` (`show_markup`: the row is `</script><b>x`).
  - `the_condition_shows_text_values_and_result` (`check_repeat_while` after a check: row 1 `line 5: n is less than 3`, row 2 `n = 2 -> yes`; the exact line numbers and values come from the case's `.steps`), `no_condition_yet`.
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::panels` (about 20 passed); the gate. Commit `Draw the values, output and condition panels`.

**Fail-proof:** a values panel that shows `frames[0]` passes single-frame cases and fails `call_recursion`. Marking the loop cell by drawing the whole row in reverse fails the "nowhere else on that row" assertion. An output panel that shows the first rows instead of the last passes a short output and fails the 10-line test.
**Review model:** sonnet. **Risks:** the expected text of failure and condition rows is read from the committed `.steps` files, not from the first run.
**Estimate:** ~90 lines.

---

## C. Keys and play

### Task 10: Key decoding (`m9b/t10-keys`)

**Files:** `src/step/term/keys.rs` (new), `src/step/term/mod.rs` (`pub mod keys;`).

**Interfaces:**
- Produces: `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Key { Right, Left, Char(char), Enter, Esc, Backspace, Tab, Interrupt }` and `pub fn decode(bytes: &[u8]) -> Vec<Key>`: `0x20..=0x7e` is `Char`; `0x0d` and `0x0a` `Enter`; `0x09` `Tab`; `0x7f` and `0x08` `Backspace`; `0x03` and `0x04` `Interrupt`; `ESC [ C` and `ESC O C` `Right`; `ESC [ D` and `ESC O D` `Left`; any other `ESC [ params final` or `ESC O x` sequence is consumed whole and gives nothing (so a function key or an up arrow never leaks its tail letters as commands); a bare `ESC` at the end of the bytes is `Esc`; a UTF-8 sequence (bytes `0x80` and up) and every other control byte give nothing.

- [ ] **Step 1: failing tests:**
  ```rust
  #[test] fn plain_keys_and_arrows() {
      assert_eq!(decode(b"nbq"), [Key::Char('n'), Key::Char('b'), Key::Char('q')]);
      assert_eq!(decode(b"\x1b[C\x1b[D"), [Key::Right, Key::Left]);
      assert_eq!(decode(b"\x1bOC\x1bOD"), [Key::Right, Key::Left]);
  }
  #[test] fn other_sequences_are_swallowed_whole() {
      assert_eq!(decode(b"\x1b[A"), []);                       // up
      assert_eq!(decode(b"\x1b[1;5C"), []);                    // ctrl-right
      assert_eq!(decode(b"\x1b[15~n"), [Key::Char('n')]);      // F5, then n
      assert_eq!(decode(b"\x1b[3~"), []);                      // delete: no stray `~`, no stray `3`
  }
  #[test] fn a_lone_escape_is_esc_and_control_bytes_have_names() {
      assert_eq!(decode(b"\x1b"), [Key::Esc]);
      assert_eq!(decode(b"\r\n\t\x7f\x08\x03\x04"), [Key::Enter, Key::Enter, Key::Tab, Key::Backspace, Key::Backspace, Key::Interrupt, Key::Interrupt]);
  }
  #[test] fn non_ascii_and_unknown_bytes_give_nothing() { assert_eq!(decode("é→x".as_bytes()), [Key::Char('x')]); assert_eq!(decode(&[0x00, 0x01, 0xff]), []); }
  #[test] fn a_truncated_sequence_gives_nothing_and_does_not_panic() { for cut in 0..6 { let _ = decode(&b"\x1b[1;5C"[..cut]); } }
  ```
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::keys` (5 passed); the gate. Commit `Decode terminal key bytes`.

**Fail-proof:** a decoder that treats `ESC [ 3 ~` as `Esc`, `[`, `3`, `~` fails the swallow test (`3` is not a command here, but `~` and `[` are ignored too; a function key `ESC [ 1 5 ~` followed by `n` would otherwise be fine, so the test uses `n` to prove the tail is consumed, not skipped by luck). A decoder that panics on a truncated sequence fails the cut loop.
**Review model:** sonnet. **Risks:** an arrow sequence split across two reads becomes `Esc`, `[`, `D`; `[` and `D` are ignored (no command), so the cost is a lost key, not a wrong one.
**Estimate:** ~70 lines.

### Task 11: The key state machine and play (`m9b/t11-app`)

**Files:** `src/step/term/app.rs` (new), `src/step/term/mod.rs` (`pub mod app;`).

**Interfaces:**
- Produces: `pub struct App { /* playing, speed, acc, follow, scroll: (usize, usize), show_values, help, jump: Option<String> */ }`; `pub enum Effect { None, Redraw, Quit }`; `App::new() -> App` (speed 5, follow on, not playing); `App::key(&mut self, key: Key, p: &mut Player) -> Result<Effect, String>`; `App::tick(&mut self, p: &mut Player) -> Result<Effect, String>`; accessors `playing()`, `speed()`, `follow()`, `scroll()`, `show_values()`, `help()`, `jump() -> Option<&str>`; `App::clamp_scroll(&mut self, max_col: usize, max_row: usize)`; `App::set_scroll_to(&mut self, col, row)` (used by follow). Behaviour is P12, P13 (follow flags only; the scrolling to the box is task 22), P14.

- [ ] **Step 1: failing tests** (on `call_recursion`'s player, 11 positions; `key(Key::Char('n'), &mut p)` and so on):
  ```rust
  #[test] fn the_navigation_keys_land_where_the_engine_says() {
      let mut p = player(); let mut a = App::new();
      for (key, from, to) in [('n', 0, 1), ('b', 1, 0), ('o', 1, 9), ('u', 4, 8), ('g', 7, 0), ('G', 3, 10)] {
          p.goto(from).unwrap(); a.key(Key::Char(key), &mut p).unwrap();
          assert_eq!(p.pos(), to, "{key} from {from}");
      }
      p.goto(2).unwrap(); a.key(Key::Right, &mut p).unwrap(); assert_eq!(p.pos(), 3);
      a.key(Key::Left, &mut p).unwrap(); assert_eq!(p.pos(), 2);
  }
  #[test] fn jumping_by_number() {
      // ':' '7' Enter -> 7 ; ':' '9' '9' Enter -> 10 (clamped) ; ':' Esc -> unchanged and jump() None ;
      // ':' 'x' ignored (jump() == Some("")) ; ':' '1' Backspace '4' Enter -> 4 ; ':' Enter -> cancels, unchanged ;
      // a non-digit key while typing does not leak as a command (':' 'n' leaves the position)
  }
  #[test] fn speed_stays_between_one_and_ten() { /* '+' x10 from 5 -> 10; '-' x20 -> 1 */ }
  #[test] fn play_takes_a_step_per_the_accumulator() {
      // speed 10: every tick steps; speed 5: ticks 1 -> no step, 2 -> step; speed 1: 9 ticks nothing, 10th steps
  }
  #[test] fn play_stops_at_the_last_step_and_space_there_restarts() {
      // speed 10 from 9: tick -> pos 10 and playing() false ; space at the end -> pos 0 and playing()
  }
  #[test] fn space_toggles_and_a_manual_move_keeps_playing() { /* space on; 'n' while playing; still playing; space off */ }
  #[test] fn q_and_ctrl_c_quit_and_q_in_the_jump_prompt_does_not() { /* Quit; ':' 'q' -> Effect::None, still running; ':' Interrupt -> Quit */ }
  #[test] fn scroll_keys_move_by_eight_and_four_and_turn_follow_off() {
      // 'L' -> (8,0); 'J' -> (8,4); 'H' -> (0,4); 'K' -> (0,0); 'H' at 0 stays 0; follow() false after any;
      // 'f' -> follow() true
  }
  #[test] fn tab_flips_the_right_column_and_help_closes_on_any_key() {
      // Tab -> show_values true, Tab -> false ; '?' -> help ; 'n' closes it and does NOT move ; '?' then 'q' quits
  }
  #[test] fn unknown_keys_are_ignored() { /* 'z', Esc, Backspace: Effect::None, nothing changes */ }
  #[test] fn clamp_scroll_pulls_back_into_range() { /* (50,50) with max (10,3) -> (10,3) */ }
  ```
  Each `Effect` is asserted too: a move is `Redraw`, an ignored key `None`, quit `Quit`.
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::app` (11 passed); the gate. Commit `Add the viewer's keys, play and number entry`.

**Fail-proof:** a navigation that calls `p.next()` for `o` passes `n` and fails `('o', 1, 9)`. A play loop that counts ticks (`speed` ticks per step) instead of the accumulator passes speed 10 and fails speed 5 and 1. A help screen that passes the closing key on fails `'n' closes it and does NOT move`. A jump prompt that lets `q` quit fails the prompt test.
**Review model:** sonnet. **Risks:** P12's unspecified choices (scroll sizes, `f` on, `Tab`) live here; changing one is a ruling change.
**Estimate:** ~95 lines.

---

## D. The text-art chart

### Task 12: Mapping pixels to cells (`m9b/t12-cell-axes`)

**Files:** `src/flowchart/text.rs` (new), `src/flowchart/mod.rs` (`mod text;`).

**Interfaces:**
- Produces, private to `text.rs`:
  ```rust
  pub(super) struct Need { pub from: i32, pub to: i32, pub cells: i32 }      // pixel coordinates; cell(to) >= cell(from) + cells
  pub(super) fn axis(values: &[i32], unit: i32, needs: &[Need]) -> BTreeMap<i32, i32>;
  pub(super) const COL_PX: i32 = 9;  pub(super) const ROW_PX: i32 = 20;
  ```
  P16's rule exactly: sort and dedupe `values`; the first value is cell 0; each next is `previous cell + max(1, (delta + unit / 2) / unit)`; then one pass in sorted order raises a cell to `cell(from) + cells` for each `Need` ending at it (a `Need` whose coordinates are not in `values` is a programming error and panics in debug).

- [ ] **Step 1: failing tests:**
  ```rust
  #[test] fn distant_values_scale_by_the_unit() { /* [16, 106, 196] unit 9 -> {16:0, 106:10, 196:20} */ }
  #[test] fn close_values_never_share_a_cell() { /* [0, 4, 8] unit 9 -> 0, 1, 2 ; equal values share one: [0, 0, 9] -> {0:0, 9:1} */ }
  #[test] fn halves_round_up() { /* delta 13 unit 9 -> 1 ; delta 14 -> 2 ; delta 27 -> 3 */ }
  #[test] fn a_need_raises_a_cell_and_what_follows_moves_with_it() {
      let m = axis(&[0, 13, 26, 100], 9, &[Need { from: 0, to: 26, cells: 5 }]);
      assert_eq!((m[&0], m[&13], m[&26], m[&100]), (0, 1, 5, 5 + 8));   // round(74/9) = 8 after the raised cell
  }
  #[test] fn needs_chain_in_one_pass() { /* a -> b needs 3 then b -> c needs 3: c >= 6 */ }
  #[test] fn the_mapping_preserves_order_and_equality() {
      // 200 pseudo-random value sets (a fixed LCG seed, no crates): for every pair a < b -> m[a] < m[b]; a == b -> equal
  }
  #[test] fn real_rows_get_room_for_an_arrow() {
      // the straight program's Layout rows: ys of box bottoms and next tops, with the head Need (2): cell(next top) - cell(bottom) >= 2
  }
  ```
  (The last test uses `graph_of` and `layout` from `test_support`, and asserts the arithmetic on the real gaps: a 24 px gap, `round(24/20) = 1`, is raised to 2 by the need.)
- [ ] **Step 2-3.** Implement; `cargo test --lib flowchart::text` (7 passed); the gate. Commit `Map the layout's pixels to terminal cells`.

**Fail-proof:** a mapper that is plain `x / 9` passes `distant_values_scale_by_the_unit` and fails `close_values_never_share_a_cell` and `real_rows_get_room_for_an_arrow`. A mapper that applies needs before accumulating the deltas moves later cells wrongly and fails the chained test.
**Review model:** sonnet. **Risks:** P16 is the plan's own rule where the design is silent; if a later task finds a collision it adds a `Need` here rather than special-casing a glyph.
**Estimate:** ~95 lines.

### Task 13: Boxes (`m9b/t13-chart-boxes`)

**Files:** `src/flowchart/text.rs`.

**Interfaces:**
- Produces: `struct Canvas { w, h, ch: Vec<char>, mask: Vec<u8>, locked: Vec<bool>, conflicts: usize }`; `pub struct ChartBox { pub line: u32, pub end: bool, pub col: usize, pub row: usize, pub w: usize, pub h: usize, pub label: Vec<String> }` (`w`, `h` count cells, borders included); `fn boxes(g: &Graph, l: &Layout) -> (Vec<Need>, Vec<Need>)` (the column and row needs of P16 for every box); `fn draw_box(c: &mut Canvas, b: &ChartBox, shape: Shape, calls: bool)` per P17. Boxes are drawn from the node index order, box `i` from `l.boxes[i]` mapped through the axes.
- This task builds the pieces and a private `render_boxes(text) -> String` for the tests; arrows and the public type come in tasks 14 and 15.

- [ ] **Step 1: failing tests** (exact strings; `render_boxes` on small programs):
  ```rust
  #[test] fn a_step_box_is_a_rectangle() {
      assert_eq!(draw_one(Shape::Step, false, &["show 1"]), "┌────────┐\n│ show 1 │\n└────────┘\n");
  }
  #[test] fn a_call_has_bars_for_sides() {
      assert_eq!(draw_one(Shape::Step, true, &["run f"]), "┌───────┐\n║ run f ║\n└───────┘\n");
  }
  #[test] fn a_decision_has_pointed_ends() {
      assert_eq!(draw_one(Shape::Decision, false, &["if x"]), " ╱──────╲\n< if x  >\n ╲──────╱\n");
  }
  ```
  (the strings are computed from P17 and the width rule `label width + 3` columns edge to edge; for `show 1` that is 6 + 3 = 9 columns apart, 10 cells wide; the implementer first writes the expected strings by hand from P17, and a decision's width follows the same rule, so `< if x  >` has the text at column 2 and a blank before each tip; recompute `draw_one`'s literals if the arithmetic differs and record the correction in the ledger.)
  - `a_two_line_label_makes_a_taller_box` (a continued statement: 4 rows, the label lines at rows 1 and 2), `a_two_line_decision_has_its_tips_on_the_middle_row`, `a_calling_decision_has_bars_beside_its_tips`, `start_and_end_boxes_are_rectangles_too`, `box_sizes_follow_the_needs` (every box's `w` is at least `label width + 4` and `h` at least `lines + 2`; the straight program's three boxes do not overlap), `a_box_cell_is_never_overwritten` (drawing a second box over the first counts a conflict).
- [ ] **Step 2-3.** Implement; `cargo test --lib flowchart::text` (about 13 passed); the gate. Commit `Draw the text chart's boxes`.

**Fail-proof:** drawing a decision as a plain rectangle passes the step test and fails the pointed-ends test; ignoring `calls` fails the bars tests; drawing the label at column 1 instead of 2 fails every exact string.
**Review model:** sonnet. **Risks:** the rectangle for `Start` and `End` departs from the SVG's rounded corners on purpose (P17).
**Estimate:** ~90 lines.

### Task 14: Arrow lines and junctions (`m9b/t14-chart-lines`)

**Files:** `src/flowchart/text.rs`.

**Interfaces:**
- Produces: `const N: u8 = 1; E = 2; S = 4; W = 8;` and `fn glyph(mask: u8) -> char` (P17's table; `0` is a space; a single `N` or `S` is `│`, a single `E` or `W` is `─`); `fn route_cells(route: &[(i32, i32)], cols: &BTreeMap<i32, i32>, rows: &BTreeMap<i32, i32>) -> Vec<(usize, usize, u8)>` (the cells of one route as `(col, row, mask)`: the first vertex is on the source border and gets no cell, so the first cell is one step along the first segment; every vertex between is a corner with the bits of the segment before and after; a straight cell has both bits of its axis; the last cell is the cell before the target border, with the bit toward the segment's start and a pending head, which task 15 turns into the head glyph); `Canvas::line(&mut self, cells: &[(usize, usize, u8)])` ORs masks into cells that are blank or already line glyphs, counts a conflict on a box cell or a locked head, and refreshes the glyph from the mask.
- Needs (P16) are added here: for every route the last-vertex-to-border need (2 cells on the axis of the last segment) goes into the same `Need` lists as the boxes'.

- [ ] **Step 1: failing tests:**
  ```rust
  #[test] fn the_glyph_table_is_complete() {
      let want = [(0, ' '), (N, '│'), (S, '│'), (E, '─'), (W, '─'), (N|S, '│'), (E|W, '─'),
                  (S|E, '┌'), (S|W, '┐'), (N|E, '└'), (N|W, '┘'),
                  (N|S|E, '├'), (N|S|W, '┤'), (E|W|S, '┬'), (E|W|N, '┴'), (N|E|S|W, '┼')];
      for (m, c) in want { assert_eq!(glyph(m), c, "{m:04b}"); }
  }
  #[test] fn a_straight_drop_has_cells_between_the_borders_only() {
      // route (50,40) -> (50,100) with rows {40:4, 100:8}: cells (c,5..=7) all N|S ; none at row 4 or 8
  }
  #[test] fn a_corner_has_the_bits_of_both_segments() { /* (0,0)->(0,40)->(90,40): the vertex cell is N|E */ }
  #[test] fn two_routes_that_cross_make_a_plus_and_two_that_join_make_a_tee() {
      // a vertical and a horizontal route over one cell -> '┼'; two routes meeting end to side -> '├'
  }
  #[test] fn a_line_over_a_box_cell_is_a_conflict() { /* Canvas with a drawn box; line through its border: conflicts == 1 and the border char unchanged */ }
  #[test] fn every_route_of_the_flowchart_cases_has_its_last_cell_two_from_the_border() {
      // for the loops, jumps and calls programs: the mapped last vertex is >= 2 cells from its border on the last segment's axis
  }
  #[test] fn a_back_arrow_enters_the_left_border_on_an_interior_row() { /* loops program: the back arrow's last cell row is strictly between its target box's top and bottom rows */ }
  ```
- [ ] **Step 2-3.** Implement; `cargo test --lib flowchart::text` (about 20 passed); the gate. Commit `Draw the text chart's arrow lines with joined corners`.

**Fail-proof:** drawing each cell as `│` or `─` by direction only passes the straight tests and fails the corner test; overwriting rather than OR-ing fails the crossing test; a route that includes the border cell breaks the "cells between the borders only" test.
**Review model:** sonnet. **Risks:** a crossing where two arrows share a cell with different needs may expose a case P16 does not cover; if the invariants (task 16) find one, add the missing `Need` here, with a test, and record it in the ledger.
**Estimate:** ~90 lines.

### Task 15: Arrowheads, labels and the public chart (`m9b/t15-chart-heads`)

**Files:** `src/flowchart/text.rs`, `src/flowchart/mod.rs` (`pub use text::{TextChart, ChartBox, ChartArrow}; pub(crate) fn text_charts(...)`), `src/lib.rs` (`Checked::text_charts`).

**Interfaces:**
- Produces (P18):
  ```rust
  pub struct ChartArrow { pub from: usize, pub to: usize, pub cells: Vec<(usize, usize)>, pub head: (usize, usize), pub label: Option<(String, usize, usize)> }
  pub struct TextChart { pub feature: String, pub width: usize, pub height: usize, pub cells: Vec<char>,
                         pub boxes: Vec<ChartBox>, pub arrows: Vec<ChartArrow>, pub conflicts: usize }
  impl TextChart { pub fn text(&self) -> String; pub fn lit(&self, line: u32, end: bool) -> Vec<usize>; pub fn cell(&self, col: usize, row: usize) -> char; }
  pub(crate) fn text_charts(program: &Program, src: &Source, types: &TypeInfo) -> Vec<TextChart>;   // one per feature, source order
  impl Checked { pub fn text_charts(&self) -> Vec<TextChart> }
  ```
  Heads `▼ ▲ ▶ ◀` by the last segment's direction replace the last line cell and lock it (P17); labels (`yes`, `no`, `next`, `done`) are written at the column right of the arrow's first line cell, one row below its start (P17) on blank cells, with their `Need`s (P16); `lit` is P15: `end == true` gives the indices of boxes with `end`, else boxes with `line` equal and not `end`; `text()` is the canvas rows right-trimmed, joined with `\n`, ending with `\n`.
- `charts` and `step_charts` and `svg` are not touched.

- [ ] **Step 1: failing tests:**
  - `a_two_box_chart_is_exact`: the chart of `feature start\n  show 1\n` (start, `show 1`, end) equals a literal of about 11 lines written by hand from P17 (three rectangles, two `│` and a `▼` between each pair).
  - `a_decision_chart_has_its_labels_and_heads`: `if 1 is 1 / show 1` has `yes` right of the down arrow, `no` right of the decision's right tip, and the heads: assert by cell lookups (`chart.cell(..)`) and by `chart.arrows[i].head` rather than another whole literal.
  - `heads_point_the_way_the_arrow_goes` (a drop `▼`; the loop's back arrow into the left border `▶`; a `done` arrow leaving to the right and coming back `▲` into a box from below, or the direction the program's last segment has: assert each against the route's last segment direction).
  - `labels_sit_on_blank_cells` (`conflicts == 0` for the loops program).
  - `lit_follows_the_cursor_rule`: `lit(3, false)` is the one box of line 3; `lit(6, true)` is the end box alone and `lit(6, false)` is the `run` box alone (STEP_PROGRAM-style: the last statement and the end share a line); `lit(99, false)` is empty.
  - `one_chart_per_feature_in_source_order` (names `["start", "helper"]`), `text_charts_do_not_change_the_flowchart_files` (`Checked::flowcharts` of the same text is byte-identical to before; the existing `tests/flowchart_cases` run in the gate).
- [ ] **Step 2-3.** Implement; `cargo test --lib flowchart::` and `cargo test --test flowchart_cases`; the gate. Commit `Finish the text chart: arrowheads, labels and the public type`.

**Fail-proof:** a head that is drawn as `▼` always passes the drop tests and fails the direction test on the back arrow. A `lit` that lights by line alone passes every line but the shared one; `lit(6, false)` and `lit(6, true)` are the shared-line test (the SVG view's F12/F8 case).
**Review model:** sonnet. **Risks:** this is the first task to touch `src/lib.rs` and `flowchart/mod.rs` since M9a; `StepChart` and `step_charts` are left exactly as they are.
**Estimate:** ~90 lines.

### Task 16: The invariant check (`m9b/t16-invariants`)

**Files:** `tests/term_support/mod.rs` (new), `tests/term_charts.rs` (new: only `every_example_and_flowchart_case_chart_is_sound` and the checker's own tests; the golden harness comes in task 17).

**Interfaces:**
- Produces `pub fn check_chart(chart: &TextChart) -> Result<(), String>` per P20, with an independent inverse glyph table in the test (`fn bits(c: char) -> Option<u8>`: `│` is `N|S`, `─` is `E|W`, ...; the arrowheads are separate), and `pub fn all_charts() -> Vec<(String, TextChart)>` over `examples/*.gloss` and `tests/flowchart_cases/*.gloss`, named `FILE:FEATURE`.
- The sweep asserts every chart passes, and `checked >= MIN_CHARTS_CHECKED` (the implementer counts the charts and sets the floor to that number).

- [ ] **Step 1: failing tests** (the checker must be seen failing):
  ```rust
  fn chart(text: &str) -> TextChart { gloss::check_program(text).1.unwrap().text_charts().remove(0) }
  #[test] fn a_sound_chart_passes() { check_chart(&chart(LOOPS)).unwrap(); }
  #[test] fn a_missing_head_is_found() { let mut c = chart(LOOPS); let (col, row) = c.arrows[0].head; c.cells[row * c.width + col] = '│'; assert!(check_chart(&c).unwrap_err().contains("head")); }
  #[test] fn a_gap_in_a_line_is_found() { /* blank one interior cell of the longest arrow's path */ }
  #[test] fn a_missing_box_label_character_is_found() { /* overwrite one label char */ }
  #[test] fn a_broken_corner_is_found() { /* replace a box corner with a space */ }
  #[test] fn an_arrow_that_does_not_touch_its_source_is_found() { /* blank the path's first cell */ }
  #[test] fn a_conflict_count_is_found() { let mut c = chart(LOOPS); c.conflicts = 1; assert!(check_chart(&c).is_err()); }
  #[test] fn every_example_and_flowchart_case_chart_is_sound() {
      let all = all_charts();
      assert!(all.len() >= MIN_CHARTS_CHECKED, "{}", all.len());
      let bad: Vec<String> = all.iter().filter_map(|(n, c)| check_chart(c).err().map(|e| format!("{n}: {e}"))).collect();
      assert!(bad.is_empty(), "{}", bad.join("\n"));
  }
  ```
- [ ] **Step 2-3.** Implement the checker; fix what the sweep finds in tasks 12 to 15's code (a fix is part of this task and its size; a missing `Need` is added with a test in `text.rs`); `cargo test --test term_charts`; the gate. Commit `Check that every box is drawn and every arrow joined`.

**Fail-proof:** each of the six mutation tests turns one property off and must fail with its own message, so a checker that checks nothing (`Ok(())`) fails six tests. The sweep covers all 14 examples, including `tree` and `linked_list` whose charts are the largest, so a mapper that works only for small programs fails here.
**Review model:** sonnet. **Risks:** the largest risk of the milestone sits here: the examples have many nested loops and lanes, where P16's needs may be incomplete. If the fixes grow past 200 lines the controller splits the task into `a` (checker and mutation tests, with the sweep run in report mode) and `b` (the fixes), and records it.
**Estimate:** ~90 lines (before any fixes).

### Task 17: Chart goldens: the harness and `straight` (`m9b/t17-golden-straight`)

**Files:** `tests/term_charts.rs`, `tests/term_charts/straight.start.txt`, `tests/term_charts/straight.greet.txt`.

**Interfaces:** `const CASES: &[&str] = &["straight"];` (each of tasks 18 to 21 adds names). The harness, like `tests/flowchart_cases.rs` (read it and copy its shape): for each name in `CASES`, check `tests/flowchart_cases/NAME.gloss`, take `text_charts()`, and compare each chart's `text()` with `tests/term_charts/NAME.FEATURE.txt` (a golden with no chart, and a chart with no golden, are failures; `GLOSS_BLESS=1` writes and then fails). Names the sweep finds in `tests/term_charts/` that match no `CASES` entry are failures (`stale golden`).

- [ ] **Step 1: failing tests:** `straight_charts_match_their_goldens`; `a_bless_run_fails_even_when_it_writes` (a `TempDir`); `a_stale_or_missing_golden_is_reported` (a `TempDir` with one extra and one missing file). Write `straight.greet.txt` by hand from P17 and the SVG of the same case (`tests/flowchart_cases/straight.greet.svg`), run the test (it must fail where the hand-written file and the output differ, and each difference is either a bug or a wrong hand-written line: decide which, record it), then bless `straight.start.txt` and read it against `straight.start.svg`.
- [ ] **Step 2-3.** `cargo test --test term_charts`; a `GLOSS_BLESS=1` run changes no file; the gate. Commit `Add the text chart golden harness and the straight case`.

**Fail-proof:** a golden produced only by blessing records whatever the code draws; `straight.greet.txt` is written by hand first, and the invariant sweep (task 16) is independent of every golden. The stale and missing tests fail a harness that compares nothing.
**Review model:** sonnet. **Risks:** the golden files' trailing newline and trailing spaces: `text()` trims, so no line ends in a space.
**Estimate:** ~95 lines (harness about 60, goldens about 35).

### Task 18: Chart goldens: `continued`, `if_chain`, `loops` (`m9b/t18-golden-loops`)

**Files:** `tests/term_charts.rs` (`CASES` gains `continued`, `if_chain`, `loops`), `tests/term_charts/continued.start.txt`, `tests/term_charts/if_chain.start.txt`, `tests/term_charts/loops.start.txt`.

- [ ] **Steps:** add the names (the test fails: no goldens), bless, then read each golden against its SVG (boxes, `yes`/`no`/`next`/`done` words, the back arrow into the loop's left side, the done arrow past the loop) and against `check_chart`; a bless run changes nothing; gate. Commit `Add text chart goldens for continued statements, if chains and loops`.

**Fail-proof:** `continued` has a two-line label (a taller box), `if_chain` has three decisions in a row with `no` columns stepping right, `loops` has a loop inside a loop with `done` lanes: a mapper that handles only a straight chain draws them wrongly or conflicts, and the invariant check (task 16) and these goldens both read the same files.
**Review model:** sonnet. **Risks:** if the three goldens together pass 140 changed lines, move `loops` to its own branch (`m9b/t18b-golden-loops`).
**Estimate:** ~80 lines.

### Task 19: Chart goldens: `jumps` (`m9b/t19-golden-jumps`)

**Files:** `tests/term_charts.rs` (`CASES` gains `jumps`), `tests/term_charts/jumps.start.txt`, `tests/term_charts/jumps.find.txt`.

- [ ] **Steps:** as task 18. `jumps` has `skip`, `stop` and `give`: the review checks the arrow that goes left then up the back lane (skip), the one past the loop (stop), and the one to the end box (give) against the SVG. Commit `Add text chart goldens for skip, stop and give`.

**Fail-proof:** the `give` lane runs along the right edge of the chart; a chart cut one column short loses it, and the invariant check reports a missing path cell.
**Review model:** sonnet. **Risks:** the size, as in task 18.
**Estimate:** ~70 lines.

### Task 20: Chart goldens: `calls` (`m9b/t20-golden-calls`)

**Files:** `tests/term_charts.rs` (`CASES` gains `calls`), `tests/term_charts/calls.start.txt`, `calls.greet.txt`, `calls.answer.txt`, `calls.double.txt`.

- [ ] **Steps:** as task 18. The review checks the `║` bars on every statement that calls (and on a decision that calls, if the case has one). Commit `Add text chart goldens for calls`.

**Fail-proof:** a chart that draws `│` for a calling statement passes the invariant check (it only needs a side) and fails these goldens; the bars are what D83 names.
**Review model:** sonnet. **Risks:** four charts: if over the size, split into `a` (`start`) and `b` (the three small ones).
**Estimate:** ~80 lines.

### Task 21: Chart goldens: `nested_linked_list`, and the completeness test (`m9b/t21-golden-nested`)

**Files:** `tests/term_charts.rs` (`CASES` gains `nested_linked_list`; new test), `tests/term_charts/nested_linked_list.start.txt` (and any other feature that case has).

- [ ] **Step 1: failing test first:** `every_flowchart_case_has_text_chart_goldens`: the set of `tests/flowchart_cases/*.gloss` names equals `CASES` (it fails now, listing `nested_linked_list`), and every `.svg` of `tests/flowchart_cases/` has a `.txt` of the same stem and feature in `tests/term_charts/`. Then add the case and bless, read, gate. Commit `Add the last text chart golden and require one per flowchart case`.

**Fail-proof:** the completeness test is the D84 clause "a golden for each flowchart case": adding a flowchart case later without a golden fails it, and `MIN_FLOWCHART_CASES` stays the flowchart harness's.
**Review model:** sonnet. **Risks:** none.
**Estimate:** ~60 lines.

---

## E. The whole screen, the loop and the command

### Task 22: The chart panel and following (`m9b/t22-chart-panel`)

**Files:** `src/step/term/panels.rs`.

**Interfaces:**
- Produces: `pub fn draw_chart(g: &mut Grid, r: Rect, chart: Option<&TextChart>, lit: &[usize], scroll: (usize, usize))` (inner area is `r` minus the border; the visible window starts at `scroll`; each cell is put as a one-character string through `Grid::put`; every lit box's rect (`col`, `row`, `w`, `h` of its `ChartBox`) is restyled `Reverse`; `None` writes `no chart` at the panel's first inner row); `pub fn follow_scroll(chart: &TextChart, lit: &[usize], view: (usize, usize), scroll: (usize, usize)) -> (usize, usize)` (P13: the least change that shows the first lit box whole plus one cell of context on each side that exists; the box's top-left corner if the box is larger than the view; unchanged with no lit box); `pub fn chart_title(feature: &str, follow: bool) -> String` (`flowchart start (follow)` or `flowchart start`); `pub fn max_scroll(chart: &TextChart, view: (usize, usize)) -> (usize, usize)`.

- [ ] **Step 1: failing tests:**
  - `the_lit_box_is_reverse_and_nothing_else_is`: the `loops` chart at a loop step; the set of `Reverse` cells equals the union of the lit boxes' rects exactly.
  - `scrolling_moves_the_window`: scroll `(2, 1)` shows the chart from that cell; past the end shows blanks, never panics.
  - `follow_shows_the_lit_box_whole` (a tall chart, a 38-by-20 view, the last box lit: the scroll puts it inside), `follow_does_not_move_when_the_box_is_already_visible`, `follow_with_a_box_larger_than_the_view_shows_its_corner`, `follow_with_no_lit_box_keeps_the_scroll`.
  - `the_title_says_follow`, `max_scroll_is_chart_minus_view_and_never_negative`, `a_missing_chart_says_so`.
  - `exactly_one_box_is_lit_at_every_line_step_of_call_recursion`: walk the case, at each position compute `lit` from `model.cursor` on the chart named `cursor.feature` (the same chart `Viewer` will pick), assert 1 lit box for every step except an `enter`-less position 0 (also 1: the start box) and `end` steps (the end box), never 0 and never 2.
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::panels`; the gate. Commit `Draw the chart panel with the running box in reverse and follow it`.

**Fail-proof:** restyling the whole panel passes "a reverse cell exists" and fails the exact-set test; lighting by line alone fails the `call_recursion` walk on the `leave` steps (it would light the call line's box and the end box, or two). A follow that always centres moves the window when the box is visible and fails the no-move test.
**Review model:** sonnet. **Risks:** none.
**Estimate:** ~90 lines.

### Task 23: The whole screen (`m9b/t23-viewer`)

**Files:** `src/step/term/viewer.rs` (new), `src/step/term/mod.rs` (`pub mod viewer;` and `pub use viewer::Viewer;`).

**Interfaces:**
- Produces:
  ```rust
  pub struct Viewer { /* Player, charts: Vec<TextChart>, App */ }
  impl Viewer {
      pub fn new(timeline: Timeline, charts: Vec<TextChart>) -> Viewer;
      pub fn key(&mut self, key: Key) -> Result<Effect, String>;
      pub fn tick(&mut self) -> Result<Effect, String>;
      pub fn goto(&mut self, pos: usize) -> Result<(), String>;      // for tests and the sweep
      pub fn playing(&self) -> bool;
      pub fn pos(&self) -> usize;
      pub fn screen(&mut self, w: usize, h: usize) -> Grid;            // P5, P8 to P11, P13: clamps and follows, then draws
  }
  ```
  `screen` draws, in order: the status line (`Heading` for `step N of M`), the six panels with `frame` titles (`source`, `flowchart FEATURE[ (follow)]`, `calls`, `condition`, `values`, `output`), their contents, the hint line (or the jump prompt), and for `help()` the help screen over the panels: a bordered panel titled `help` with exactly these rows (left column padded to 13): `n or Right   next step`, `b or Left    back one step`, `o            over: next step at the same depth or shallower`, `u            out: next step in the caller`, `g, G         first, last step`, `:            type a step number, then Enter`, `space        play or pause`, `+, -         speed`, `H J K L      scroll the chart left, down, up, right`, `f            follow the running box`, `Tab          flowchart or values (below 120 columns)`, `?            this help`, `q            quit`. Below 80 by 24 it returns the P5 notice only.

- [ ] **Step 1: failing tests** (independent assertions, on `call_recursion` at position 5, 80 by 24 and 120 by 40; goldens come in tasks 24 to 26):
  - `the_status_line_is_the_first_row` (`step 5 of 10 | line 4: ... | paused`, the caption read from the timeline), `the_hint_is_the_last_row`, `the_borders_have_their_titles` (row 1 starts with `┌ source ─`; at 120 the chart title is at column 60), `the_current_source_line_is_marked_and_reverse`, `the_running_box_is_reverse_in_the_chart`, `the_calls_panel_has_three_rows_at_position_5` (`start`, `gcd  (line 8)`, `gcd  (line 3)`... exact from the case's `.steps`), `tab_swaps_chart_for_values_at_80_and_not_at_120`, `help_replaces_the_panels_and_any_key_returns`, `the_jump_prompt_shows_the_digits`, `too_small_shows_only_the_notice` (79 by 24 and 80 by 23), `the_screen_is_exactly_w_by_h` (rows == h, each row at most w characters, at 80x24, 120x40, 200x60).
  - `a_screen_has_no_control_characters_or_markup_effects` (`show_markup` at the end: no cell holds a control character; the output row reads `</script><b>x`).
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::viewer`; the gate. Commit `Draw the whole terminal screen`.

**Fail-proof:** a screen that draws every panel but forgets `follow` passes at small charts and fails when the lit box is off the window (a `loops` chart in a 38-by-20 view at the last step: the reverse cells must be inside the chart panel's inner rect). A `Viewer::screen` that ignores `h` fails the exact-size test at 40 rows.
**Review model:** sonnet. **Risks:** this is the integration point of tasks 4 to 22; a failure here usually belongs to an earlier task, and is fixed there with its test.
**Estimate:** ~95 lines.

### Task 24: Screen goldens: the harness and 80 by 24 (`m9b/t24-screens-80`)

**Files:** `tests/term_screens.rs` (new), `tests/term_screens/call_recursion.p5.chart.80x24.txt`, `tests/term_screens/call_recursion.p5.values.80x24.txt`.

**Interfaces:** a table `const SCREENS: &[(&str, usize, &str, usize, usize)]` of `(case, position, view, w, h)` (view `chart` or `values`; `values` presses `Tab` first, only meaningful below 120); the harness builds the case from `tests/step_cases/CASE.gloss` and `.trace` with `step_support::timeline_text`, takes `Checked::text_charts()`, makes a `Viewer`, `goto(pos)`, for `values` sends `Key::Tab`, takes `screen(w, h).text()` and compares it with `tests/term_screens/CASE.pPOS.VIEW.WxH.txt` (copy the bless, stale and missing behaviour of task 17). It also asserts every golden file is in the table.

- [ ] **Steps:** failing harness tests as in task 17 (bless-fails, stale, missing), then add the two rows, bless, and read each golden: row 0 is the status line, row 23 the hint, the borders and titles are where P8 puts them, the chart panel shows the `gcd` chart with the running box where the status line's step says. A bless run changes nothing; gate. Commit `Add the screen golden harness and the 80 by 24 screens`.

**Fail-proof:** the independent assertions of task 23 stay the real check of cells that matter; a golden alone would record a wrong layout. The harness's missing and stale tests fail a harness that compares nothing.
**Review model:** sonnet. **Risks:** 24 rows each, about 48 lines of goldens.
**Estimate:** ~90 lines.

### Task 25: Screen goldens at 120 by 40 (`m9b/t25-screens-120`)

**Files:** `tests/term_screens.rs` (two rows), `tests/term_screens/call_recursion.p5.chart.120x40.txt`, `tests/term_screens/loop_list.p4.chart.120x40.txt` (the position is a loop step with a marked item; read it from `tests/step_cases/loop_list.steps`).

- [ ] **Steps:** add the rows, bless, read: all six panels at once, the values panel shows the marked cell (the golden cannot show reverse, so the task adds `the_loop_list_screen_marks_the_walked_cell` asserting the `Reverse` cell's text), the chart at the right half. Gate. Commit `Add the 120 by 40 screens`.

**Fail-proof:** `120x40` is the wide layout (P8 threshold): a layout that stays narrow at 120 puts values behind `Tab` and fails the golden, and `tab_swaps_chart_for_values_at_80_and_not_at_120` fails first.
**Review model:** sonnet. **Risks:** 40 rows each, about 80 lines.
**Estimate:** ~90 lines.

### Task 26: More screen goldens: grids, failure and help (`m9b/t26-screens-more`)

**Files:** `tests/term_screens.rs` (three rows), `tests/term_screens/nested_grid.pN.values.80x24.txt`, `tests/term_screens/fail_item.pN.chart.80x24.txt` (the last position), `tests/term_screens/call_recursion.p0.help.80x24.txt` (a `help` view: the harness sends `?` first).

- [ ] **Steps:** add the rows (`N` read from the `.steps` files: a position inside the grid's nested `set`s, and the failure step), bless, read: the nested list is in `show`'s words and cut with `…` at 38 columns, the failure row is last in the output panel, the help rows are the ones listed in task 23. Gate. Commit `Add screen goldens for nested values, a failure and the help screen`.

**Fail-proof:** the nested value is the longest row a case produces, so a `fit` that cuts without `…` or loses the marker shows here; the failure and help screens are the only goldens of those two states.
**Review model:** sonnet. **Risks:** if over the size, move the help screen to its own branch.
**Estimate:** ~90 lines.

### Task 27: The event loop (`m9b/t27-loop`)

**Files:** `src/step/term/run.rs` (new), `src/step/term/mod.rs` (`pub mod run;`).

**Interfaces:**
- Produces: `pub fn run_loop<T: Terminal>(term: &mut T, viewer: &mut Viewer, colour: bool, err: &mut dyn Write) -> i32`: draw once; then loop: `read` into a 64-byte buffer (every read is the 0.1 s read of P3, in every mode); first, if `term.pending_signal()` is `Some`, return 0 at once with no further redraw (`session` turns it into `128 + n`, P25); on `Bytes(n)` decode and feed each key to `viewer.key` (an `Effect::Quit` or `Key::Interrupt` returns 0 at once, with no further redraw), redraw once after the whole read if any key asked for it, on `Timeout` call `viewer.tick` (which does nothing unless playing) and redraw if it asks, on `Eof` return 0. A redraw asks `term.size()` first (`None` or a zero means 80 by 24, P5), builds `viewer.screen(w, h)` and writes `grid.ansi(colour)`. Errors from `read`, `write`, `viewer.key` and `viewer.tick` print `gloss step: cannot use the terminal (WHY)` on `err` and return 3 (P24).

- [ ] **Step 1: failing tests** (on `FakeTerminal` and a `call_recursion` viewer):
  ```rust
  #[test] fn q_quits_with_status_zero_and_draws_once() {
      let mut t = FakeTerminal::new().with_input(vec![Input::Bytes(b"q".to_vec())]);
      assert_eq!(run_loop(&mut t, &mut viewer(), true, &mut Vec::new()), 0);
      assert_eq!(t.log, ["size"]);                                  // one draw, then the quit
  }
  #[test] fn keys_in_one_read_cause_one_redraw() { /* "nnq" in one Bytes: log == ["size","size"] ; "n" "n" "q" as three reads: ["size","size","size"] */ }
  #[test] fn the_size_is_asked_at_every_redraw_and_a_none_means_80_by_24() { /* with_size absent -> size: None: the written bytes hold 24 rows ("\x1b[24;1H") and no "\x1b[25;1H" */ }
  #[test] fn a_resize_is_picked_up_at_the_next_redraw() { /* FakeTerminal whose size changes after the first call (a size script): the second frame has the 120-wide layout */ }
  #[test] fn play_advances_on_timeouts_and_stops_at_the_end() {
      // input: "+++++" (speed 10), " ", Timeout x30, then "q". A step per tick -> the last step after 10 ticks, then paused.
      // the last frame says "paused" and "step 10 of 10"; no frame says "step 11"
  }
  #[test] fn a_paused_viewer_does_not_redraw_on_timeouts() { /* Timeout x20 then "q": log == ["size"] (one draw) */ }
  #[test] fn a_caught_signal_ends_the_loop_promptly() {
      // signal_after = Some((3, SIGTERM)); script: Timeout x3, then Input::Panic (so a loop that never looks at the flag hits the panic).
      // run_loop returns 0 with no redraw after the flag; the fake's pending_signal was asked after each read
  }
  #[test] fn the_whole_session_turns_a_signal_into_143_and_still_restores() {
      // session(&mut t, &mut err, |t| run_loop(...)) with signal_after = Some((2, 15)): status 143, err empty,
      // log == ["save","install signals","raw","size","restore saved:1","uninstall signals"]
  }
  #[test] fn end_of_input_quits_with_status_zero() { /* Eof -> 0 */ }
  #[test] fn ctrl_c_quits() { /* Bytes(vec![3]) -> 0, no redraw after */ }
  #[test] fn a_write_error_is_reported_and_is_status_three() { /* a FakeTerminal with fail_write: "gloss step: cannot use the terminal (fake failure)\n", 3 */ }
  #[test] fn colour_off_writes_no_colour_codes() { /* run_loop(.., false, ..) on the loop_list case: written has "\x1b[7m" and none of "\x1b[1;36m", "\x1b[33m" */ }
  #[test] fn a_panic_inside_the_loop_is_restored_by_the_session() {
      // session(&mut t, &mut err, |t| run_loop(t, &mut viewer(), true, &mut Vec::new())) with input [Panic]
      // -> status 101, err "gloss: internal error: fake terminal panic\n", log == ["save","install signals","raw","size","restore saved:1","uninstall signals"], written ends with LEAVE
  }
  #[test] fn the_whole_session_on_a_normal_run_restores_once() { /* same composition with "nnbq": 0 and exactly one restore */ }
  ```
- [ ] **Step 2-3.** Implement; `cargo test --lib step::term::run` (about 14 passed); the gate. Commit `Run the viewer's loop on the terminal seam`.

**Fail-proof:** a loop that blocks on a read (no timeout) never sees the flag and hits the `Panic` in `a_caught_signal_ends_the_loop_promptly`; one that redraws on every timeout fails `a_paused_viewer_does_not_redraw_on_timeouts`; one that redraws after every key instead of every read fails `keys_in_one_read_cause_one_redraw`. The panic test composes the real session and the real loop, so a loop that catches panics itself (and hides them from the session) fails the `101` assertion.
**Review model:** sonnet. **Risks:** the real read-timeout behaviour is only checked by hand (task 3's risk).
**Estimate:** ~95 lines.

### Task 28: One reader of the trace (`m9b/t28-load-timeline`)

**Files:** `src/cli.rs`.

**Interfaces:**
- Produces: `fn load_timeline(path: &str, name: &str, text: &str, err: &mut dyn Write) -> Result<(crate::Checked, crate::step::Timeline), i32>`: exactly the code of `step_web` from `checked_or_status` to the `timeline` call (the trace's absence, its age, its read, its replay and every refusal wording, P23), returning the checked program and its timeline, or the status 3 after printing the refusal. `step_web` becomes `load_timeline`, then `step_page`, the write and the two output lines; its observable behaviour does not change by a byte.

- [ ] **Step 1: the guard is the existing tests.** Before editing, run `cargo test --lib cli::` and `cargo test --test cli` (both pass; this is the baseline). No test changes. Add one test, `load_timeline_refuses_in_the_web_views_words`, a unit test calling `load_timeline` on a missing trace and a stale trace (a `TempDir`, `stamp`-like file times through `std::fs::File::set_modified`) and asserting the two messages and `Err(3)`.
- [ ] **Step 2-3.** Extract; the two commands above pass unchanged; `git diff --stat` shows only `src/cli.rs`; the gate. Commit `Share the trace reader between the step views`.

**Fail-proof:** a refactor that changes a refusal's wording fails the 15 or so existing `tests/cli.rs` step tests (F10) which assert exact messages; a refactor that reorders the checks (trace before program) fails the "compile error first" test that already exists. The new test fails a `load_timeline` that skips the age check.
**Review model:** sonnet. **Risks:** a pure move that counts as about 90 changed lines; it is one commit and one reviewable diff, and no behaviour is added.
**Estimate:** ~90 lines.

### Task 29: `gloss step --view terminal` (`m9b/t29-command`)

**Files:** `src/cli.rs`, `tests/cli.rs`.

**Interfaces:**
- Produces: `pub fn run_in(args: &[String], out: &mut dyn Write, err: &mut dyn Write, prompt: &mut dyn Prompt, term: &mut dyn Terminal) -> i32` (the body of today's `run`); `run` becomes `run_in(args, out, err, prompt, &mut StdTerminal::new())`. `step()` sends `terminal` to `step_terminal(term, colour, path, name, text, err)`: `load_timeline`, then `if !term.is_terminal()` print `gloss step --view terminal needs a terminal` and return 3 (P4), then `let charts = checked.text_charts()`, a `Viewer::new(timeline, charts)`, and `session(term, err, |t| run_loop(t, &mut viewer, colour, err))`. `colour` is `std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())`, read in `run_in` and passed down so tests pass it. The line `gloss step --view terminal is not built yet` is deleted. `session` needs `T: Terminal` sized: `step_terminal` is generic or takes `&mut dyn Terminal` with `impl Terminal for &mut dyn Terminal`-free design (the implementer picks; `session` and `run_loop` may take `&mut dyn Terminal`).

- [ ] **Step 1: failing tests:**
  - unit (`src/cli.rs`, with `FakeTerminal`): `terminal_view_runs_and_quits_on_q` (a program and trace in a `TempDir`; input `n`, `q`; status 0; log `["save","install signals","raw","size","size","restore saved:1","uninstall signals"]`; `out` empty; the written bytes contain `step 1 of 1`), `terminal_view_refuses_without_a_terminal` (`tty: false`: `(3, "gloss step --view terminal needs a terminal\n")` on `err`, `log` empty, `written` empty), `the_trace_refusals_come_before_the_terminal_check` (no trace and `tty: false`: `x.trace not found; run gloss trace x.gloss first`, a compile error: its diagnostics and status 3), `no_color_is_passed_to_the_screen` (call `step_terminal(.., colour = false, ..)`: no `\x1b[1;36m` in `written`), `a_failed_stty_is_a_refusal` (`fail_save`: `gloss step --view terminal cannot use the terminal (fake failure)`, 3).
  - `tests/cli.rs` (the real binary, standard input and output not terminals): `step_terminal_without_a_terminal_says_so` using `stepped(...)` with a valid trace: `(3, "", "gloss step --view terminal needs a terminal\n")`; `step_terminal_still_refuses_a_missing_trace_first`; `step_terminal_with_a_compile_error_prints_it`; `the_not_built_yet_line_is_gone` (`!err.contains("not built yet")` for every view).
- [ ] **Step 2-3.** Implement; `cargo test --lib cli::` and `cargo test --test cli` (the real run: `gloss step … --view terminal` with a null standard input, which never reads it); the gate. Commit `Add gloss step --view terminal`.

**Fail-proof:** checking the terminal before the program passes the refusal test and fails `the_trace_refusals_come_before_the_terminal_check`. A command that calls `save` before the check fails `log` being empty. A real-binary test that passes only because `stty` is missing is impossible: the refusal comes first and no `stty` runs.
**Review model:** sonnet. **Risks:** `run_in`'s extra parameter is internal; `main` and `tests/cli.rs`' binary tests see no change.
**Estimate:** ~90 lines.

### Task 30: The sweep: every case, every position, both sizes (`m9b/t30-sweep`)

**Files:** `tests/term_sweep.rs` (new), `tests/step_support/mod.rs` (extended only if a helper is missing).

**Interfaces:** for each trace case (`step_support::trace_cases`, `timeline_of`): a `Viewer` with `checked.text_charts()`; for each size in `[(80, 24), (120, 40), (200, 50)]` and every position `0..=steps`, `goto(p)` and `screen(w, h)`; assert: no panic; `text()` has exactly `h` rows and none longer than `w`; no cell holds a control character; row 0 starts `step {p} of {n} | `; at least one `Reverse` cell in the chart panel when the chart shows (the lit box is in view because follow is on); `Heading`'s only use is titles and the status line's `step N of M`. Then a key script on every case through `session` and `run_loop` on a `FakeTerminal`: `G g n n b o u : 3 Enter space` + 5 `Timeout` + `space + - H J K L f Tab ? ? q` (as bytes), asserting status 0, one restore, and that `written` passes `only_known_escapes` (task 4's checker, moved to `term_support`).
- The hostile text: an inline program `feature start\n  show "x"\n` with the hand-written trace line `{"line":2,"event":"show","text":"\u001b[2J‮evil\u0007"}`; the screen text has no `ESC`, no `U+202E`, no `BEL`, and contains `·[2J·evil·`.
- The test asserts it covered `>= MIN_TRACE_CASES` cases.

- [ ] **Steps:** write the test; it fails on whatever the sweep finds in tasks 4 to 27 (a fix is part of this task and its size, each with its own unit test in the task that owns it); `cargo test --test term_sweep`; gate. Commit `Draw every position of every trace case at three sizes`.

**Fail-proof:** a sweep over one hand-picked case passes while a real trace panics (a table, a nested grid, a failure): it covers all 57. `compared >= MIN_TRACE_CASES` stops a silently empty sweep. The hostile-text test fails a viewer that writes program text without `clean`, and `only_known_escapes` fails any stray escape in the whole output of every case.
**Review model:** sonnet. **Risks:** run time: 57 cases times positions times three sizes of a full screen; if it passes 60 seconds the sweep takes every position for the cases with up to 40 steps and every 5th position beyond, and says so in the test.
**Estimate:** ~85 lines.

### Task 31: The language spec (`m9b/t31-spec`)

**Files:** `spec/v0.md`, `tests/spec_examples.rs`.

**Edits** (find the text, the lines are at 33ae5436): §11 "All commands" table row (spec/v0.md:760) becomes `Shows the same steps in the terminal: source, flowchart, calls, values and output, with keys to step, jump and play`; the §11 options bullet for `gloss step` (:776) gains the terminal's behaviour: it needs a terminal (`gloss step --view terminal needs a terminal`, status 3, after the program and trace are accepted), quits on `q` with status 0, works on any host, restores the terminal on exit, and the exact keys of P12; the decisions row at :945 loses "to come"; §15 (:989) becomes "`--view terminal` shows the same steps in the terminal, with the running box of the flowchart in reverse video." The status table's row 3 gains the terminal refusals.
- `tests/spec_examples.rs`: `the_spec_names_the_terminal_view_refusals` (both new strings appear in §11), `the_spec_lists_the_terminal_keys` (each key of P12 appears in the §11 bullet), `the_spec_no_longer_says_terminal_is_to_come` (no `not built yet` and no `to come` next to `terminal`). The existing `the_spec_names_every_command` stays green.

- [ ] **Steps:** failing tests first, then the edits, `cargo test --test spec_examples`, the gate. Commit `Describe the terminal view in the spec`.

**Fail-proof:** a spec edited without the tests passes today and drifts; the key test fails the day a key is renamed in P12 or the code and not in §11.
**Review model:** sonnet. **Risks:** none.
**Estimate:** ~45 lines.

### Task 32: README (`m9b/t32-readme`)

**Files:** `README.md`.

**Edits:** the status paragraph (README.md:44) says both views are built; the milestone table row `9b` reads `Done`; the `## Step-through` section gains a "Terminal view" subsection: `gloss step FILE --view terminal`, the layout (the panels and the 120-column rule with `Tab`), every key of P12, play and speed, `NO_COLOR`, that it needs a terminal and a size of at least 80 by 24, that it restores the terminal on `q`, `Ctrl-C`, a hang-up, `SIGINT`, `SIGHUP`, `SIGTERM` (exit status 130, 129 and 143) and a crash, and that only `kill -9` (`SIGKILL`) or a power loss leaves the terminal raw, so the user runs `stty sane`; the **Refusals** bullet loses "`--view terminal` is not built yet" and gains `gloss step --view terminal needs a terminal`; the command table row for `gloss step` names both views; the layout table gains `src/step/term/` ("the terminal view: screen, keys, `stty` layer") and `tests/term_charts/`, `tests/term_screens/`; the Tests section names the screen goldens, the chart goldens, the invariant check and the sweep.

- [ ] **Steps:** edit; check every command line the README shows runs as printed in a fresh folder under `~/.gloss/scratch/m9b/t32-1/` (copy `tests/step_cases/call_recursion.gloss` and its `.trace`, run `gloss step call_recursion.gloss --view terminal` with standard input and output redirected to files so it cannot wait for input, and check it prints the refusal and exits 3; do not start the viewer); the gate. Commit `Describe the terminal view in the README`.

**Fail-proof:** a README that describes a key the code does not have passes review by eye; the keys list is copied from the spec test of task 31, which is tied to the code's key table. The scratch run proves the refusal text, and its output is pasted into the ledger.
**Review model:** sonnet. **Risks:** none.
**Estimate:** ~45 lines.

---

## After the last task

- **Wave.** The deferred minors are fixed in one dispatch.
- **Final review:** `opus`, over the whole milestone diff against D77 to D84, P1 to P25 and spec §11 and §15, with the restore and the signals (tasks 2, 3, 3b, 27, and the one `unsafe` module), the text cleaning (task 4) and the escape set (task 30) as the named focus. Then one fix dispatch and a scoped `sonnet` re-review.
- **Real terminal (controller or owner).** `cargo test` cannot start `stty` against a terminal, so this is the one run in a real one, once, after the final review. In a terminal window: build, copy `tests/step_cases/call_recursion.gloss` and `.trace` into a scratch folder, run `gloss step call_recursion.gloss --view terminal`, and step with `n`, `b`, `o`, `u`, `g`, `G`, `: 7 Enter`, space and `+`/`-`, scroll with `H J K L`, press `f`, `Tab` (below 120 columns) and `?`, resize the window, then `q`. Check: the alternate screen is entered and left, no `^[[C` is echoed, the shell prompt and echo work afterwards, `stty -a` is as before (`stty -g` before and after are equal), and `NO_COLOR=1` keeps the reverse box. Then, with the viewer running, send it `kill PID`, `kill -HUP PID` and `kill -INT PID` from another window, one run each: the viewer leaves the alternate screen, the shell shows status 143, 129 and 130 (`echo $?`), and `stty -g` equals the value taken before. Last, once with `kill -9 PID`: the terminal stays raw, and `stty sane` repairs it (P25's known limit, as the README says). An agent without a terminal does not do this step: the controller asks the owner to run it and paste the output into the ledger, and never starts the viewer in a shell that has no terminal.
- **As built.** The controller (not a task) writes the design spec's "Milestone 9b" As-built entry and amends D83 and D84 and section 4.13 with an "As built (M9b ...)" tail, recording: the `Terminal` seam and the session (P1 to P3), the check order (P4), the size floor (P5), the cleaning of program text (P6), the geometry (P8), the rank-compression mapper (P16), the glyphs (P17), the keys' unspecified details (P12, P13, P14), the exit rules (P24), signal handling with its one `unsafe` module and the exit statuses 128 plus the signal (P25, an owner decision), the read timeout in every mode instead of D83's play-only timeout (P3), P16 as an owner-approved D83 deviation, and the known limits (`SIGKILL` and power loss, wide characters), sets the status line to "built (milestones 1 to 9b)", and closes the open questions below with the owner's answers.

## Open questions with defaults

| # | Question | Default the plan uses |
|---|---|---|
| Q1 | D83 says the size is "at least 80 by 24". Is that a floor on the size used, or a minimum below which the viewer refuses? | A notice, no refusal: below 80 by 24 the screen shows `the terminal is W by H; gloss step needs at least 80 by 24` and recovers on the next redraw (P5). A zero or unreadable size means 80 by 24 |
| Q2 | When is the terminal checked relative to the other refusals? | Last: after the program checks and the trace replays (P4) |
| Q3 | Does `f` toggle follow or jump once? | Follow is on from the start; the scroll keys turn it off; `f` turns it on and scrolls now (P13) |
| Q4 | Can the terminal select a frame (the web's click)? | No: the values panel shows the top frame; the design's key list has no frame key (P11) |
| Q5 | What do `Ctrl-C`, `Ctrl-D` and end of input do in raw mode? | Quit with status 0, like `q` (P3, P24) |
| Q6 | Which attributes does `NO_COLOR` keep? | Reverse, dim and bold stay; the colours go (P7) |
| Q7 | How are signals handled (`SIGTERM`, `SIGHUP`, `SIGINT`)? | **Answered by the owner, 2026-12-04: handled.** One `unsafe` FFI to `signal` in one file, a flag set by an async-signal-safe handler, exit 128 plus the signal number after the restore (P25, task 3b). Only `SIGKILL` and a power loss remain unhandled; README says so |
| Q8 | How do East Asian wide characters and combining marks draw? | One cell each; they misalign (P6). A width table would be a new, large dependency on Unicode data |
| Q9 | Are the start and end boxes rounded in the chart? | No: rectangles `┌─┐` as D83 says (P17) |
| Q10 | What do the two panel columns hold at 80 by 24? | Source and calls on the left; the right column is the chart, or `Tab` for values over output (P8) |
| Q11 | How fast is play? | The web's 1 to 10 steps a second, default 5, driven by the 0.1 s read timeout (P14) |
| Q12 | Do the screen goldens pin styles? | No: they pin characters; styles are asserted separately (P19) |

## Self-review

**Spec coverage** (each design requirement, and the task that builds and tests it):

| Design requirement | Task |
|---|---|
| D83: raw input through `stty`, settings saved first with `stty -g` | 3 (commands), 2 (order) |
| D83: restored on every exit, a panic included | 2 (session, panic test), 27 (composition with the real loop), 30 (all cases), 3b (uninstall on every path) |
| D83: ANSI escapes on the alternate screen | 2 (`ENTER`, `LEAVE`), 4 (`ansi`) |
| D83: play on a 0.1 s read timeout (`stty min 0 time 1`) (now the read mode at all times, P3, so the loop sees signals) | 3 (`raw` arguments), 11 (accumulator), 27 (`play_advances_on_timeouts_and_stops_at_the_end`) |
| D83: size from `stty size` at each redraw, at least 80 by 24 | 3 (`parse_size`), 23 (`too_small`), 27 (asked at every redraw) |
| D83: `NO_COLOR` drops colour, keeps reverse video | 4 (`reverse_survives_no_colour`), 27, 29 |
| D83 / 4.13: refusal `gloss step --view terminal needs a terminal`, status 3 | 29 (unit and real-binary tests) |
| D83 / 4.13: quits on `q` with status 0 | 11, 27, 29 |
| 4.13: status line (step N of M, caption, play state) | 6, 23 |
| 4.13: source and flowchart panels, calls with the condition, values with the output | 6 (geometry), 7, 9, 22, 23 |
| 4.13: below 120 columns flowchart and values take turns (Tab) | 6, 11, 23, 24, 25 |
| 4.13: keys `→`/`n`, `←`/`b`, `o`, `u`, `g`, `G`, `:`+number, space, `+`/`-`, `H J K L`, `f`, `?`, `q` | 10, 11, 23 (help), 31 (spec lists them) |
| D80 / D79: over and out from the engine, no second navigation | 5 (`over_and_out_use_the_engines_navigation`), 11 |
| 4.13: the chart maps pixels to cells, 9 px and 20 px | 12 |
| 4.13: rectangles `┌─┐`, decisions with pointed ends, a call's bars `║` | 13 |
| 4.13: arrows on the SVG's routes with their labels | 14, 15 |
| 4.13 / D81: the running box in reverse video; lighting follows the M9a cursor rule | 15 (`lit`), 22, 23 |
| D81: source with current line and waiting call lines faint | 7 |
| D81: values of the top frame and every table, marker on the walked cell, condition, output with answers, failure | 8, 9 |
| D84: screens render into a character grid | 4 |
| D84: compared exactly at 80 by 24 and 120 by 40 (goldens) | 24, 25, 26 |
| D84: a text-art chart golden for each flowchart case | 17 to 21 (21 requires completeness) |
| D84: an invariant check (every box drawn, every arrow joined) over every example | 16 (examples and flowchart cases) |
| D84: the restore path tested, including a panic, without a real terminal; a seam so all logic is tested on a fake | 1, 2, 27 |
| D83 "restored on every exit" extended by the owner to caught signals (P25): handlers installed before raw and removed after the restore, exit 128 plus the signal | 3b (flag, order, status, the one real-signal test, the `unsafe` guard), 27 (the loop sees the flag; the whole-session test) |
| D84: first review of the terminal restore on the top tier | 2, 3 and 3b (opus first review), final review |
| D84: each part ends with every earlier case passing unchanged | the verify gate of every task; 28 (web refusals unchanged) |
| D83 As built: the web keys are the terminal's keys | 11 (same key set as `view.js`, F8) |
| Spec §11, §15 text for the terminal view | 31 |
| README for the terminal view | 32 |
| Design As-built for 9b | the controller, "After the last task" |
| Untrusted program text must not drive the terminal (the D83 escaping boundary, applied to the terminal) | 4, 30 |

**Placeholder scan.** Every task names its files, interfaces, tests and commit message. The places the plan does not fix a byte, and says why: the exact golden contents (blessed after independent assertions and read against the SVG, P19); the exact arithmetic of the box literals in task 13 (the implementer writes them from P17 and records any correction); the minimal set of `Need`s (P16 gives the rule, tasks 14 and 16 add what the examples demand); the floor `MIN_CHARTS_CHECKED` (the count of charts the sweep finds).

**Consistency.** Types in later tasks match earlier ones: `Terminal`/`Read` (1; three signal methods added in 3b) used by `session` (2, extended in 3b), `StdTerminal` (3, extended in 3b), `run_loop` (27), `run_in` (29); `Grid`/`Style`/`Rect` (4) used by 6, 7, 9, 22, 23; `Player` (5) by `App` (11) and `Viewer` (23); `Key` (10) by `App` (11); `TextChart`/`ChartBox` (15) by 16, 22, 23; `Viewer` (23) by `run_loop` (27); `load_timeline` (28) by 29. The risky list (2, 3, 3b, 4) has opus first reviews and the final review is opus; every other review is sonnet. Every estimate is under 100, so the x1.4 rule holds, and the golden tasks are pre-split by case.

**Known tensions to surface to the owner:** Q1 and Q3 above. Resolved by the owner on 2026-12-04: P16 (approved, a D83 As-built deviation) and Q7 (signals are handled, P25). Still open from P25: the `unsafe` module is the first `unsafe` in the crate, and the read timeout is now the mode at all times (a deviation from D83's "play only").
