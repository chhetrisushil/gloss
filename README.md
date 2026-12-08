# Gloss

Gloss is a small language that reads like plain sentences and compiles straight to a native executable. It is for command-line programs that work on records and tables stored in files.

```gloss
record Expense
  name as text
  amount as number
  category as text

table expenses of Expense in "expenses.csv"

feature category_total
  needs wanted as text
  set total to 0
  for each expense in expenses
    if category of expense is wanted
      add amount of expense to total
  give total

test "category total is zero when nothing matches"
  expect category_total with "rent" is 0
```

## Why

Agents now write most code, and fewer people read it. Gloss aims to make program logic readable again, for three groups:

- **Developers who have drifted from code** use it to stay close to algorithms and to what the machine does.
- **People who have never programmed** use it to read what an agent wrote for them, check it through tests, and change it themselves.
- **Agents** write it. The whole language is small enough to fit in a prompt.

## Design rules

1. **Structured like code, worded like English.** Every statement starts with a fixed keyword.
2. **One form per idea.** There are no synonyms and no optional words.
3. **No grammar words.** There are no articles, pronouns or plurals.
4. **Symbols for arithmetic, words for everything else.**
5. **The compiler infers but never guesses.**
6. **Nothing hidden.** Every line can show the machine instructions it became, and file access is approved at build time.

## Status

Milestones 1 to 11b are built: all of v0, and v0.1's nested values (spec §17). The step viewer's two views are built too: the web view (milestone 9a) and the terminal view (milestone 9b). So are programs in several files (milestones 10a and 10b, with trace, charts, an overview chart and step-through across files; see [Programs in several files](#programs-in-several-files)). The compiler reads a Gloss program, reports every compile error and warning the spec defines, formats source into its one accepted form, and `gloss build` writes an executable for x86-64 Linux, for arm64 Linux (`--target arm64-linux`) or for arm64 macOS (`--target arm64-macos`), and picks the machine it runs on by default. Programs can declare tables, and `load` and `save` read and write CSV files, and `clear` empties a table. A program that touches files needs approval at build time (see [Tables and files](#tables-and-files)). Test blocks (`expect`, `input`) are left out of the built program; `gloss test` runs them (see [Tests](#tests)), `gloss trace` runs a program and narrates each step (see [Trace](#trace)), and `gloss explain` prints each source line beside the machine instructions it became (see [Explain](#explain)), and `gloss flowchart` draws each feature as an SVG chart (see [Flowchart](#flowchart)), and `gloss step --view web` replays a trace in a web page you can step through, forwards and backwards, and `gloss step --view terminal` does the same in the terminal (see [Step-through](#step-through)). Lists may hold lists, records may hold lists and other records, and a field may be `T or nothing`, so programs can build linked lists, trees and grids. Every value still behaves as its own copy: the compiler shares a value until something changes it, and frees it when nothing holds it any more, with no difference a program can see.

| Milestone | What it adds | State |
|---|---|---|
| 1 | Lexer, parser, checker, `gloss build` (checks only), `gloss format` | Done |
| 2 | Code generation and runtime: `gloss build` writes an x86-64 Linux executable | Done |
| 3 | Tables and files: CSV `load`/`save`/`clear`, file permissions, `--allow`, `.allow` | Done |
| 4 | `gloss test`: test blocks, `expect`, `input`, `shown`, pretend files | Done |
| 5 | `gloss trace`: events from a trace build, narrated in plain words | Done |
| 6 | `gloss explain`: the real instructions beside each source line, then the runtime | Done |
| 7 | `gloss flowchart`: one SVG chart per feature, drawn by the compiler | Done |
| 8a | Nested values (spec §17): lists of lists, records in records, `nothing`, checks over paths, deep changes | Done |
| 8b | Counted, shared and freed memory: values are shared until a change and freed when unused | Done |
| 9a | `gloss step --view web`: the trace replayed in one web page, forwards and backwards | Done |
| 9b | `gloss step --view terminal`: the same steps in the terminal | Done |
| 10a | Programs in several files (spec §16): `use`, `of FILE`, checking across files, `build`, `test`, `format`, `explain` | Done |
| 10b | Programs in several files: `trace`, `flowchart` with the overview chart, `step` | Done |
| 11a | arm64 Linux target: `--target arm64-linux` for `build`, `test`, `trace` and `explain` | Done |
| 11b | arm64 macOS target: `--target arm64-macos`, the default on an arm64 Mac, where `test` and `trace` run natively | Done |

## Getting started

### Download

Each [release](https://github.com/chhetrisushil/gloss/releases) has a ready-built `gloss` for x86-64 Linux and arm64 Linux (static, any distribution), macOS on Apple Silicon and macOS on Intel, with a `SHA256SUMS` file to check them:

```sh
tar -xzf gloss-v1.0.0-x86_64-unknown-linux-musl.tar.gz
./gloss-v1.0.0-x86_64-unknown-linux-musl/gloss build hello.gloss
```

- `gloss` writes executables for three targets, whatever machine the compiler runs on: `x86-64-linux`, `arm64-linux` and `arm64-macos` (`--target NAME` on `build`, `test`, `trace` and `explain`; once, anywhere after the file). Without `--target` the target is the host's own: arm64 macOS on an arm64 Mac, arm64 Linux on arm64 Linux, x86-64 Linux everywhere else. Any other name gives `unknown target "NAME"; use x86-64-linux, arm64-linux or arm64-macos`. The macOS executable calls `libSystem` (declared as borrowed code, spec §12), is ad-hoc signed and needs macOS 12 or later; `explain` lists its arm64 code with each libSystem call named. **No Linux machine is needed on an arm64 Mac:** `build`, `test`, `trace`, `explain`, `flowchart` and `step` all work there, and `gloss test` and `gloss trace` run the program natively. A Linux machine (see [OrbStack setup](#orbstack-setup-macos)) is needed only to run the Linux executables. `gloss test` and `gloss trace` run only the host's own target, and asked for another they print `gloss test runs programs for this machine only (arm64 Linux)` (or `gloss trace ...`, with the host's name) and exit 3.
- The macOS downloads are not signed, so macOS refuses to open them the first time. Clear the download mark with `xattr -d com.apple.quarantine gloss`, or build from source as below.

### Prerequisites

- Rust **1.87 or later** (edition 2024), with `rustfmt` and `clippy`: `rustup component add rustfmt clippy`.
- No other dependencies. The compiler uses only the Rust standard library.
- Running an executable Gloss produces needs the program's own system. On an arm64 Mac the `arm64-macos` executables run directly. The Linux executables need Linux of their architecture: on an Apple Silicon Mac, an x86-64 Linux machine in [OrbStack](https://orbstack.dev), run under QEMU, and an arm64 Linux machine, run natively; see [OrbStack setup](#orbstack-setup-macos). Building the compiler itself works on any platform Rust supports.

### Build

```sh
git clone git@github.com:chhetrisushil/gloss.git
cd gloss
cargo build --release          # the compiler is target/release/gloss
cargo install --path .         # optional: put `gloss` on your PATH
```

### Try it

Write a program, `hello.gloss`:

```gloss
feature start
  show "hello"
```

Build it. This checks the program and writes the executable `hello` beside the source:

```console
$ gloss build hello.gloss
Built hello
```

Run it: `./hello` on x86-64 Linux or on an arm64 Mac (where the build makes a macOS executable), or `orb -m gloss-amd64 ./hello` for an x86-64 Linux program on a Mac. It prints `hello`.

The [`examples/`](examples/README.md) folder holds more programs (FizzBuzz, greatest common divisor, primes, Collatz, square root, binary search, ...), each with the output it must produce and its own `test` blocks. The table examples include `inventory`, which loads, changes, appends to and saves a table. `linked_list` and `tree` build a linked list and a binary search tree from records that hold other records.

Errors name the line, quote it, explain the problem and suggest the fix:

```console
$ gloss build oops.gloss
line 2: set total as 0. set needs to. Did you mean set total to 0?
```

`gloss format` rewrites a file in place into its one accepted form, including rewrites such as `set t to t + 1` → `add 1 to t`:

```console
$ gloss format messy.gloss
Formatted messy.gloss
```

## Tables and files

A `table` holds records in memory and names a CSV file. The header row holds the field names; each later row is one record.

```gloss
table expenses of Expense in "expenses.csv"
```

- `load expenses` reads the file into the table. A missing file prints a notice and gives an empty table. Bad data stops the program with run-time failure 6 and names the file line.
- `save expenses` writes the table back. It writes `expenses.csv.gloss-new` beside the file, syncs it, and renames it over the original, so a failed save never leaves a half-written file. A table must be loaded or cleared before it is saved (failure 8). Failure 7 is a write that cannot happen.
- `clear expenses` empties the table in memory; a later `save` writes it.
- Files are found relative to the folder the program runs from. Paths that go through a symbolic link are refused.

File access is approved when you build, not when the program runs. `gloss build` prints what the program can touch and asks:

```console
$ gloss build expenses.gloss
This program can:
  read and replace   expenses.csv
  nothing else
Allow? y
Approval saved in expenses.allow
Built expenses
```

- Approval is stored in `expenses.allow` beside the source. After every successful build the file holds exactly the current list, so a file the program stops using loses its approval.
- `gloss build expenses.gloss --allow expenses.csv` approves a file without the question, once per file. `--allow` comes after the source file. Use it where there is no terminal. A file the program does not declare is a compile error (status 3).
- With no terminal and no approval, the build prints `Not approved: ...`, writes no executable and exits with status **4**.
- `./expenses --permissions` prints the same list from the built executable and exits 0.

## Programs in several files

A program can be split across files. The file you give to `gloss build` is the main file; it names the others with `use` lines, after any leading notes and before everything else:

```gloss
use "data.gloss"
use "reports.gloss"
use "billing/reports.gloss"

feature start
  load expenses of data.gloss
  run print_report of reports.gloss
  run print_invoice of billing/reports.gloss
  show "Food this month: ", (monthly_total of reports.gloss with "food")
```

- **Paths.** A `use` path is written from the main file's folder, in quotes: parts of letters, digits, `_` and `-` joined by `/`, ending in `.gloss`. `..`, a leading `/`, a spelling that differs from the file's name on disk (case included) and a link that leaves the folder are errors.
- **`of FILE`.** Anything from another file says so: `run print_report of reports.gloss`, `load expenses of data.gloss`, `Expense of models.gloss with name "Lunch", amount 120`, `count of expenses of data.gloss`. A name with no file is in the current file. A reference ends at a space, a comma, `)` or the end of the line. A file may only name files it uses itself; `use` does not carry through.
- **Cycles.** Files may use each other; each file is read once. A used file may name the main file; no file may use itself. A program has at most 1000 files.
- **Names and tables.** Names need only be unique within a file. A table is one table for the whole program, and two tables may not name the same CSV. The permission list and the `.allow` file cover every file's tables. Only the main file may contain `feature start`.
- **Messages.** A message about another file starts with its path: `reports.gloss line 12: ...`, and a run-time failure reads `reports.gloss line 12: failure 1: ...`.
- **Tests.** `gloss test` runs every file's tests; before a used file's tests it prints its path and a colon, such as `reports.gloss:`.
- **Explain and format.** `gloss explain` writes one listing with the file's path on headers and lines outside the main file. `gloss format FILE` formats that one file and never opens the others.
- **Trace, flowchart and step.** `gloss trace main.gloss` runs every file and writes one `main.trace`; an event in a used file carries `"source":"PATH"` and its features and tables read `NAME of PATH`, and the narration says `PATH line N:`. `gloss flowchart main.gloss` writes each file's charts beside the main file (`billing/reports.print_invoice.svg`), then the overview of which feature calls which, grouped by file, as `main.overview.svg` (`main.overview-of-files.svg` if the main file has a feature named `overview`). `gloss step` shows the file of the running line, and refuses a trace older than any file (`main.trace is older than reports.gloss; run gloss trace main.gloss again`).

`examples/expenses_split/` is a working program in five files.

## Tests

A `test` block names a promise in plain words and checks it with `expect`:

```gloss
test "expenses saved to a file load back"
  append Expense with name "Lunch", amount 12.5, category "food" to expenses
  append Expense with name "Bus", amount 3, category "travel" to expenses
  save expenses
  clear expenses
  load expenses
  expect count of expenses is 2
  expect name of first of expenses is "Lunch"
```

`gloss test expenses.gloss` builds a test executable, runs every test in source order and prints one block per test, then a blank line and a summary:

```console
$ gloss test expenses.gloss
pass  category total counts only the matching category
fail  largest expense is found
      line 23: expect name of largest_expense is "Dinner"
      shown:
        Largest so far: Bus at 40
pass  a cost that is not a number is asked for again

2 passed, 1 failed
```

- A test passes when every `expect` holds and no run-time failure happens. A failure stops that test only and is reported under its title, as `line N: expect <condition>` or as the usual failure message. `shown:` appears only when the test printed something.
- `gloss test` exits **0** when every test passed or the program has none (it prints `No tests in expenses.gloss`), **1** when a test failed, and **3** on a compile error. `--allow` is a usage error, because tests never ask.
- Each test runs in its own process, so a failing or crashing test cannot disturb the next one. A test that ends without a result is reported as `ended without a result (status N)`.
- Never a real file: every table starts empty and counts as cleared, and its file is a pretend file in memory, so `load` and `save` work as in a real run, with no approval and nothing written. `input` queues the answers `ask` gives, and `shown` lists what `show` printed. Output is quiet unless the test fails.
- The test executable is written to a private folder, run, and deleted. Nothing is written beside the source.
- **Linux or arm64 macOS only.** A test is run as a real program, for the host's own target (x86-64 Linux, arm64 Linux or arm64 macOS), so on any other host `gloss test` prints `gloss test runs tests on Linux or arm64 macOS only` and exits 3, after reporting any compile errors. On a host asked for another target with `--target`, it prints `gloss test runs programs for this machine only (arm64 Linux)` (the host's name) and exits 3. An arm64 Mac runs tests natively, with no Linux machine. A test that loops forever hangs the run; there is no time limit.

Every example carries tests; `tests/examples.rs` checks their reports.

## Trace

`gloss trace` runs a program and says what each step did. This program:

```gloss
feature start
  set total to 0

  for each price from 150 to 150
    if price is greater than 100
      set total to price
```

prints:

```console
$ gloss trace spec_trace.gloss
line 2: total is 0
line 4: price is 150
line 5: 150 is greater than 100, so the block runs
line 6: total becomes 150
```

- The program's own output is in the story where it happens: shown lines are printed as they are, and a call is `line 6: calling double with n = 21`, then `line 6: double gives 42`, indented as the caller is.
- The run is also written, one event per line, to `spec_trace.trace` beside the source. Each line is a JSON object (section 10 of the spec has the keys) and is what a viewer will replay.
- A run-time failure prints its usual message on standard error and exits **2**. A run that starts and then ends any other way prints `the traced run ended without finishing (status N)` and exits 2. The exit statuses are listed under Commands.
- `gloss trace` asks for approval of the program's files like `build`, and takes `--allow`. It needs Linux or an arm64 Mac (the host's own target), and elsewhere prints `gloss trace runs programs on Linux or arm64 macOS only` and exits 3. On a host asked for another target it prints `gloss trace runs programs for this machine only (x86-64 Linux)` (the host's name) and exits 3.
- There is no limit on the number of events: a long loop gives a long story, and Ctrl-C stops it.

## Explain

`gloss explain` prints the instructions `gloss build` makes for each line. This program:

```gloss
feature add_to_total
  needs price as number
  set total to 0
  add price to total
  give total

feature start
  show (add_to_total with 150)
```

prints, on an x86-64 machine (an arm64 Linux machine says `arm64 Linux` and writes `[x29, #16]`; `--target` picks the machine), for its first feature (cut here):

```console
$ gloss explain spec_explain.gloss
Explain spec_explain.gloss for x86-64 Linux

feature add_to_total (line 1)
  price: number, input 1, at [rbp+16]
  total: number, created on line 3, at [rbp-8]

line 1: feature add_to_total
    push rbp
    ...
line 4: add price to total
    mov rax, [rbp+16]               ; price
    mov rcx, rax
    mov rax, [rbp-8]                ; total
    add rax, rcx
    jo .L0                          ; failure 4: a number went out of range (add price to total)
```

- The instructions are the real ones: the listing is made from the same list that `build` encodes. Nothing is tidied.
- A comment after `;` names a variable or input, quotes a piece of text, or says what a system call or a failure jump does. A comment comes only from what the instruction refers to, so an instruction with nothing to name has none.
- A feature is called as `f_NAME`, as in `call f_sell`, so its name cannot clash with a runtime routine's. Instructions are in the order the machine runs them. A line whose code resumes after other code is headed again with `(continued)`; failure code is listed apart under `failure N, line L`.
- After the program's features comes `runtime`, then every runtime routine the executable contains, as `routine NAME`. The listing is long: most of it is runtime.
- Explain writes no file, asks for no approval and runs nothing, so it works on any host, not only Linux, for every target.

## Flowchart

`gloss flowchart` writes one SVG chart for each feature, in source order, beside the source, and prints one line for each. For the program in [Explain](#explain):

```console
$ gloss flowchart spec_explain.gloss
Wrote spec_explain.add_to_total.svg
Wrote spec_explain.start.svg
```

A file is named `SOURCE.FEATURE.svg`, so two features never share a file. A chart shows:

- A start box with the feature's line and its `needs` lines, and an end box. The end box receives the last statement and every `give`.
- One box per statement, one to a row, in source order. A statement that calls a feature has double side bars (a decision that calls keeps its pointed ends and has the bars at its shoulders). `if`, `otherwise if`, `for each` and `repeat while` are boxes with pointed ends; their arrows are labelled `yes` and `no`, or `next` and `done` for `for each`. Yes goes down and no goes right.
- `skip`, `stop` and `give` as boxes whose arrow goes to the loop's condition, past the loop, and to the end box.
- The lines as written, continuation lines included. `note` lines and tests are not charted.

The charts are black on white, in monospace text, and the same program always gives the same bytes. The compiler draws them itself, with no drawing tool. The command asks for no approval, runs nothing and works on any host. A compile error is printed as `build` prints it, with status 3, and nothing is written. A file that cannot be written prints `NAME.FEATURE.svg cannot be written: REASON` and exits 3; the files before it stay. `--allow` is a usage error.

## Step-through

`gloss step FILE --view web` replays a trace in one web page. It runs nothing: it reads the `NAME.trace` that `gloss trace` wrote. For the program in [Trace](#trace):

```console
$ gloss trace spec_trace.gloss
line 2: total is 0
line 4: price is 150
line 5: 150 is greater than 100, so the block runs
line 6: total becomes 150
$ gloss step spec_trace.gloss --view web
Wrote spec_trace.step.html
4 steps
```

Above 100 000 steps it prints a third line, `the page is B bytes`, so a very large page is not a surprise.

Open `spec_trace.step.html` in any browser. It is one self-contained file, with the program, the trace and the flowcharts inside it. It carries a Content-Security-Policy that blocks all network access, so it works offline and fetches nothing.

- **Panels.** At every step the page shows the source with the current line marked (a line that is waiting on a call is marked too), the calls (`start` and each open feature, with the line it was called from), the values of the selected call and of the tables, the flowchart of the feature the cursor is in, the condition just checked with its values and its `yes` or `no`, and the program's output so far, with the failure at the end of a run that failed. The step's narration and `step N of M` are above them. Click a call to see its values and its chart.
- **Controls.** Buttons for first, back, next, over (past a call), out (to the caller), last, a slider, a box to type a step number and press Enter, and play or pause with a speed slider. Play stops at the last step.
- **Keys.** `n` or `→` next, `b` or `←` back, `o` over, `u` out, `g` first, `G` last, space play or pause, `+` and `-` the speed.
- **Where it runs.** `gloss step` works on any host, as `explain` and `flowchart` do. `gloss trace` runs on Linux and on an arm64 Mac, where it needs no Linux machine; on an x86-64 Mac run it in the OrbStack machine (see [OrbStack setup](#orbstack-setup-macos)), with the Linux `gloss` from a [release](#download) (x86-64) or built for that machine, then run `gloss step` on the Mac. It asks for no approval, and `--allow` is a usage error.
- **Refusals.** `gloss step` needs `--view terminal` or `--view web`. A compile error is printed as `build` prints it. Every refusal exits **3**. The web view leaves an existing page untouched; the terminal view writes no page. The terminal view adds the last three:
  - `gloss step needs --view terminal or --view web`
  - `unknown view "x"; use --view terminal or --view web`
  - `NAME.trace not found; run gloss trace NAME.gloss first`
  - `NAME.trace is older than NAME.gloss; run gloss trace NAME.gloss again`
  - `NAME.trace cannot be read: <the reason>`
  - `NAME.trace line N cannot be read (<why>)`
  - `NAME.trace line N does not fit NAME.gloss (<why>); run gloss trace NAME.gloss again`
  - `NAME.step.html cannot be written: <the reason>`
  - `gloss step --view terminal needs a terminal`
  - `gloss step --view terminal needs a UTF-8 terminal (VAR is VALUE)`
  - `gloss step: cannot use the terminal (WHY)`

### Terminal view

`gloss step FILE --view terminal` shows the same steps in the terminal, on the alternate screen. Run `gloss trace FILE` first, as for the web view. It works on any host, asks for no approval and needs a terminal of at least 80 columns by 24 rows. A smaller window shows a notice instead.

- **Layout.** A status line (`step N of M`, the step's words, play and speed) over the source, the flowchart as text with the running box in reverse video, the calls with the condition just checked, and the values with the output. From 120 columns wide the flowchart and the values show together. Below that, `Tab` swaps them. `NO_COLOR` drops the colours and keeps reverse video.
- **Keys.** `n` or `→` next; `b` or `←` back; `o` over a call; `u` out of it; `g` first step; `G` last step; `:` then digits and `Enter` jumps to that step (`Backspace` deletes, `Esc` cancels); `space` plays or pauses; `+` and `-` change the speed (1 to 10 steps a second, 5 at the start); `H`, `J`, `K`, `L` scroll the flowchart left, down, up and right; `f` follows the running box again; `Tab` swaps the flowchart and the values; `?` shows help; `q`, `Ctrl-C` or `Ctrl-D` quits. Any other key is ignored. A test checks that each key the spec lists acts and that no other printable key does.
- **Leaving.** `q`, `Ctrl-C`, `Ctrl-D` and the end of input quit with status 0. The terminal is restored on all of them, after an internal error (a panic, which prints `gloss: internal error: MSG` and exits 101), and when a signal ends the viewer: a hang-up (`SIGHUP`, status 129), `SIGINT` (130) and `SIGTERM` (143). A step that cannot be replayed prints `gloss: internal error: WHY` and exits 3. If the restore fails, it prints `the terminal settings could not be restored (WHY); run stty sane`, and a status of 0 becomes 3.
- **Known limits.** `SIGKILL` (`kill -9`), any other signal the viewer does not catch that ends the process (`SIGQUIT`, `SIGUSR1`, `SIGUSR2`, `SIGALRM`, `SIGSEGV`), an abort (a stack overflow, a failed allocation, a second panic while one is handled) and a power loss leave the terminal raw; `SIGSTOP` and `SIGTSTP` leave it raw while the viewer is stopped. Then run `stty sane`. A signal that arrives while the viewer is blocked in a stalled write (a frozen terminal) is seen at the next read, so `kill` may need the write to return or a `kill -9`. A non-UTF-8 locale is refused (when no locale variable is set, the viewer runs). An escape sequence split across two reads can become one stray key. An East Asian wide or a combining character can garble its own cell and the one beside it, but the rest of its row stays in place. A hung-up terminal quits. The window size is checked once a second while paused, so a resize shows within a second.

## Commands

| Command | What it does | Available |
|---|---|---|
| `gloss build FILE [--allow F]...` | Checks the program, then writes the executable beside the source and prints `Built NAME`. Prints errors and warnings to standard error. | Now |
| `gloss format FILE` | Rewrites the file into the one accepted form. A file that does not parse is left untouched. Formats only that file, never the files it uses. | Now |
| `gloss test FILE` | Runs every test block, in the file and every file it uses, and prints each title with `pass` or `fail`, with a heading for each used file. Linux or arm64 macOS, for the host's own target. | Now |
| `gloss trace FILE [--allow F]...` | Runs the program, narrates each step in plain words and writes the events to `NAME.trace`. Linux or arm64 macOS, for the host's own target. Takes a program of several files. | Now |
| `gloss explain FILE` | Prints each source line beside the machine instructions it became, then the runtime routines; one listing for a program of several files. Works on any host. | Now |
| `gloss flowchart FILE` | Writes one SVG flowchart per feature beside the source and prints `Wrote NAME.FEATURE.svg` for each. Works on any host. For a program of several files it writes each file's charts and the overview. | Now |
| `gloss step FILE --view terminal` | Shows the same steps in the terminal, with keys to step, jump and play. Needs a terminal; works on any host. Takes a program of several files. | Now |
| `gloss step FILE --view web` | Replays `NAME.trace` in a page, `NAME.step.html`, that steps forwards and backwards, and prints `Wrote NAME.step.html`, the step count and, above 100 000 steps, `the page is B bytes`. Runs nothing; works on any host. Takes a program of several files. | Now |

Exit status is **0** on success, **1** when a test failed, **2** on a run-time failure (also from `gloss trace`), **3** on a compile error, wrong usage, a test or trace run that could not be started or written, an Explain listing that could not be written (`cannot write the explanation`), a flowchart file that could not be written, or a `gloss step` refusal (a missing or unknown view, a terminal view that cannot run, or a trace that is missing, older than the source, unreadable or does not fit, or a page that could not be written), **4** when file access was not approved, **101** for an internal error in the terminal view, and **129**, **130** or **143** when it is ended by `SIGHUP`, `SIGINT` or `SIGTERM`. Warnings alone do not fail a build. The full set of statuses (including failed tests and run-time failures) is in section 11 of the spec.

## Working on the compiler

### Tests and the verify gate

Run this before every pull request; CI runs the same three steps:

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

- **Run tests** (`tests/run.rs`, `tests/examples.rs` and others) build real programs and run the executables. They use the command in `GLOSS_RUNNER`, split on spaces: `orb -m gloss-amd64` on macOS when `orb` is on the path, nothing (run directly) on x86-64 Linux when it is unset. With no x86-64 Linux runner those cases are skipped, and print `run tests skipped: no x86-64 Linux runner (set GLOSS_RUNNER)`. On an arm64 Mac every case also runs natively for `arm64-macos`, directly, with no runner and no skip line. Each case is also built and run for arm64 Linux when a runner for it exists (`GLOSS_RUNNER_ARM64`; see [OrbStack setup](#orbstack-setup-macos)), against the same expected output. Every case also runs under `irsim`, the test-only IR interpreter, on any host. `irsim` also checks memory: at every exit with status 0 the blocks the program still holds must be exactly the live ones, each with the right count, and any read or write of a freed block fails the run.
- **Unit tests** sit beside each module (`#[cfg(test)]`) and assert exact diagnostic text, because messages are part of the language design.
- **`tests/cli.rs`** runs the real `gloss` binary.
- **Test cases** (`tests/test_cases/*.gloss`, with `.out`, `.err` and `.status`) are programs with test blocks. Each is built with `build_test_executable`, run as a real executable through the runner, and also run under `irsim`; the two must agree. The tests of `gloss test` itself (`src/testrun.rs`, the Linux-only cases of `tests/cli.rs`) need a real Linux host, which runs tests for its own machine only; on a Mac, see below.
- **Explain cases** (`tests/explain_cases/*.gloss`, with `.out`, the exact listing of the program part and the routine names) run on any host; `GLOSS_BLESS=1 cargo test --test explain_cases` rewrites the `.out` files. Section 10 of the spec is pinned to the `spec_explain` case.
- **Trace cases** (`tests/trace_cases/*.gloss`, with `.trace` (the exact events), `.out` (the narration) and optional `.in`, `.err`, `.status` and `.files/`) are built with `build_trace_executable` and run as real executables and under `irsim`; `tests/trace_narration.rs` turns each `.trace` into its `.out` on any host. Section 10 of the spec is pinned to the `spec_trace` case.
- **Step cases** (`tests/step_cases/*.gloss`, with `.trace` and `.steps`, the exact dump of each step) are checked by `tests/step_cases.rs`; `GLOSS_BLESS=1` rewrites the `.steps` files. `tests/step_sweep.rs` replays every trace case forwards and back, and checks each caption against the narrator (a `show` caption is the shown text and a `fail` caption the message, exactly; the narrator's own sentences are trimmed). `tests/step_web.rs` runs the page's JavaScript, the model and the view, under `node` on every trace case. Without `node`, CI fails, and a local run prints `SKIPPED: node not found; the step page's JavaScript was not run` and passes.
- **Terminal cases.** `tests/term_screens/` holds whole-screen goldens of the terminal view (`tests/term_screens.rs`), and `tests/term_charts/` the text-art flowchart goldens; `tests/term_charts.rs` also checks, on every example and flowchart case, that every box is drawn and every arrow joined. `tests/term_sweep.rs` draws every position of every trace case at three sizes, then runs a key script through the real session on a fake terminal, and feeds hostile text through it. `GLOSS_BLESS=1` rewrites the goldens.
- **`tests/spec_examples.rs`** compiles every ` ```gloss ` example in `spec/v0.md`, so the spec and the compiler cannot drift apart.
- **`tests/format_generated.rs`** checks that formatting never changes a program and is idempotent.

- `GLOSS_OBJDUMP=1 cargo test --test objdump` also checks every encoded instruction against `objdump` inside the machine (opt-in; needs a runner).
- On a Mac the machine runs x86-64 under QEMU, not on a real x86-64 kernel. QEMU ignores `ulimit -v` for x86-64 code, so the runs that need a memory limit are skipped, with the message `memory-limit run skipped: the runner ignores ulimit -v for x86-64 code (QEMU)`. CI runs the same tests on a real kernel, so it is the check of the real loader and of the memory limit.

### Running the Linux-only tests on a Mac

The tests that start `gloss test` as a program need a host that runs its own target: Linux, or an arm64 Mac, where they run natively. On an x86-64 Mac, cross-compile them for x86-64 and run them in the OrbStack machine `gloss-amd64`:

```sh
rustup target add x86_64-unknown-linux-musl
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
  cargo test --target x86_64-unknown-linux-musl --no-run
orb -m gloss-amd64 sh -c "cd $PWD && ./target/x86_64-unknown-linux-musl/debug/deps/<test executable>"
```

`--no-run` prints the path of each test executable. The machine has no network and no Rust, which is why the build happens on the Mac.

### OrbStack setup (macOS)

Once per Mac:

```sh
brew install --cask orbstack
orb start
orb config set rosetta false               # run x86-64 under QEMU
orb create --arch amd64 alpine gloss-amd64
orb -m gloss-amd64 sudo apk add binutils   # only for the objdump check
orb create --arch arm64 alpine gloss-arm64 # for --target arm64-linux
orb -m gloss-arm64 sudo apk add binutils linux-headers   # only for the opt-in checks
```

The `gloss-arm64` machine runs arm64 Linux natively, so `orb -m gloss-arm64 ./hello` runs a program built with `--target arm64-linux`. The run tests use `GLOSS_RUNNER_ARM64` (split on spaces) for arm64 Linux, `orb -m gloss-arm64` when that machine exists, or run directly on an arm64 Linux host. With no runner for arm64 Linux they print `run tests skipped for arm64 Linux: no runner (set GLOSS_RUNNER_ARM64)` and test x86-64 only.

Rosetta is turned off because it does not implement `openat2`, which the file code uses. OrbStack shares `/Users` with the machine, so `orb -m gloss-amd64 ./hello` runs a binary built on the Mac. The executables are static, so Alpine's small size is enough.

### Repository layout

| Path | What it holds |
|---|---|
| `spec/v0.md` | The language spec (binding). Appendix A is the complete grammar. |
| `docs/specs/` | Implementation design specs: decisions with ids (D1, D2, …) and rejected alternatives |
| `docs/plans/` | Milestone plans, one task per section |
| `src/source.rs`, `src/diag.rs` | Source text and diagnostics (`line N: <source>. <problem>.`) |
| `src/number.rs` | The fixed-point number type |
| `src/lexer/` | Tokens, line scanning, indentation, notes, continuation lines |
| `src/ast/` | The syntax tree, plus printers (source form and a compact debug form for tests) |
| `src/parser/` | Recursive-descent parser following Appendix A |
| `src/check/` | Names, types, statements, feature results, flow and mutation rules |
| `src/permissions.rs`, `src/approve.rs` | The permission list, the `.allow` file, and build-time approval |
| `src/ir/`, `src/lower/`, `src/runtime/` | The Gloss IR, lowering from the checked program, and the runtime written in IR |
| `src/target/` | The x86-64 and arm64 backends, encoders, static ELF writer, Mach-O writer with ad-hoc signature, and the Linux and macOS system layers |
| `src/irsim/` | Test-only IR interpreter, with the heap check |
| `src/explain/` | `gloss explain`: the listing printer, comments and failure headers |
| `src/trace/` | `gloss trace`: reading the traced executable's events and narrating them |
| `src/flowchart/` | `gloss flowchart`: the graph, layout, arrow routes and SVG text |
| `src/step/` | `gloss step`: the step engine, its JSON and the web page |
| `src/testrun.rs` | `gloss test`: the private folder, running the test executable, and its status |
| `src/step/term/` | The terminal view: screen, keys and the `stty` layer |
| `tests/term_charts/`, `tests/term_screens/` | The text-art chart goldens and the whole-screen goldens of the terminal view |
| `tests/step_cases/` | Programs with the `.trace` and the `.steps` dump the step engine must give |
| `examples/` | Programs that build and run, with expected output; programs that use files carry a `.allow` |
| `src/format/` | `gloss format`: canonical printing, rewrites, line wrapping |
| `src/cli.rs`, `src/main.rs` | The `gloss` command line |

### Contributing

- Read the spec section and the plan task before changing behaviour; the spec wins any disagreement.
- Keep pull requests small: at most 200 changed lines and 10 files. Larger work is split into sequential PRs.
- Open pull requests as drafts. CI runs when a PR is marked ready. Merges are rebase-only.
- No `#[rustfmt::skip]`, no new crates without a recorded decision, and no weakening of existing tests.

## License

Gloss is released under the [MIT License](LICENSE).
