//! Guard: every ```gloss block in the spec must compile as its kind demands.

mod run_support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use gloss::parser::parse_stmts_str;
use gloss::program::folder::MemFolder;
use gloss::source::Source;
use gloss::{check_files, check_source, format_source, parse_source};
use run_support::{
    DEADLINE, TempDir, build_command, count_cases, current_target, each_target, run_limited,
    run_within, runner_for,
};

static SPEC: LazyLock<String> = LazyLock::new(|| include_str!("../spec/v0.md").to_string());

/// The text of every block whose opening fence is ```gloss, possibly indented
/// inside a list item; the fence's indent is stripped from each block line.
fn gloss_blocks() -> Vec<String> {
    blocks_in(&SPEC)
}

fn blocks_in(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<(usize, String)> = None;
    let mut other_fence = false;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        match &mut current {
            // Inside some other fenced block, a ```gloss line is just text.
            None if other_fence => other_fence = trimmed != "```",
            None if trimmed == "```gloss" => {
                current = Some((line.len() - trimmed.len(), String::new()));
            }
            Some((_, text)) if trimmed == "```" => {
                blocks.push(std::mem::take(text));
                current = None;
            }
            Some((indent, text)) => {
                let pad = " ".repeat(*indent);
                text.push_str(line.strip_prefix(pad.as_str()).unwrap_or(line.trim_start()));
                text.push('\n');
            }
            None => other_fence = trimmed.starts_with("```"),
        }
    }
    assert!(
        current.is_none(),
        "a gloss block in the spec is never closed"
    );
    blocks
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Class {
    /// A program in several files: the main file, checked with its used files.
    Multi,
    Program,
    Top,
    Snippet,
}

fn classify(block: &str) -> Class {
    let first = block.lines().next().unwrap_or("");
    let top_starts = ["record ", "table ", "feature ", "test ", "note "];
    if block.contains("use \"") {
        Class::Multi
    } else if block.contains("feature start") {
        Class::Program
    } else if first == "note" || top_starts.iter().any(|s| first.starts_with(s)) {
        Class::Top
    } else {
        Class::Snippet
    }
}

/// The files section 16's program uses, as they would sit in its folder.
const SECTION_16_FILES: &[(&str, &str)] = &[
    (
        "data.gloss",
        "record Expense\n  amount as number\n\ntable expenses of Expense in \"expenses.csv\"\n",
    ),
    (
        "reports.gloss",
        "feature print_report\n  show 1\n\nfeature monthly_total\n  needs kind as text\n  give 1\n",
    ),
    ("billing/reports.gloss", "feature print_invoice\n  show 1\n"),
];

/// First lines of program blocks that show a warning on purpose; none do today.
const INTENTIONAL_WARNINGS: &[&str] = &[];

/// A block of top-level items made self-contained: the record and table of the running
/// example and its `category_total` feature (unless the block is one of them), and a
/// `start` that loads the table.
fn in_context(block: &str) -> String {
    let blocks = gloss_blocks();
    let find = |prefix: &str| {
        let found = blocks.iter().find(|b| b.starts_with(prefix));
        found.unwrap_or_else(|| panic!("no spec block starts with {prefix:?}"))
    };
    let parts = [find("record Expense"), find("feature category_total")];
    let mut text = String::new();
    for part in parts.iter().filter(|p| p.as_str() != block) {
        text.push_str(&format!("{part}\n"));
    }
    text.push_str(&format!(
        "{block}\nfeature start\n  load expenses\n  show 1\n"
    ));
    text
}

fn assert_formats_to_itself(name: &str, block: &str) {
    match format_source(block) {
        Ok(out) => assert_eq!(out, block, "{name}: format changed the block"),
        Err(d) => panic!("{name}: format failed: {d:?}"),
    }
}

fn check_block(index: usize, block: &str, class: Class) {
    let first = block.lines().next().unwrap_or("");
    let name = format!("spec block {index} ({class:?}, first line {first:?})");
    match class {
        Class::Multi => {
            let folder = MemFolder::new(SECTION_16_FILES);
            let (diags, _) = check_files("main.gloss", block, &folder);
            assert!(diags.is_empty(), "{name}: diagnostics: {diags:?}");
            assert_formats_to_itself(&name, block);
        }
        Class::Program => {
            let diags = check_source(block);
            let warnings: Vec<_> = diags.iter().filter(|d| !d.is_error()).collect();
            assert!(
                warnings.is_empty() || INTENTIONAL_WARNINGS.contains(&first),
                "{name}: warnings: {warnings:?}"
            );
            let errors: Vec<_> = diags.iter().filter(|d| d.is_error()).collect();
            assert!(errors.is_empty(), "{name}: check errors: {errors:?}");
            assert_formats_to_itself(&name, block);
        }
        Class::Top => {
            if let Err(d) = parse_source(&Source::new(block)) {
                panic!("{name}: parse failed: {d:?}");
            }
            assert_formats_to_itself(&name, block);
            let errors: Vec<_> = check_source(&in_context(block))
                .into_iter()
                .filter(|d| d.is_error())
                .collect();
            assert!(errors.is_empty(), "{name}: check errors: {errors:?}");
        }
        Class::Snippet => {
            if let Err(d) = parse_stmts_str(block) {
                panic!("{name}: statements failed to parse: {d:?}");
            }
        }
    }
}

#[test]
fn every_spec_example_compiles() {
    let blocks = gloss_blocks();
    let mut counts = [0usize; 4];
    for (index, block) in blocks.iter().enumerate() {
        let class = classify(block);
        counts[class as usize] += 1;
        check_block(index, block, class);
    }
    assert!(
        blocks.len() >= 10,
        "only {} gloss blocks found",
        blocks.len()
    );
    // [multi, program, top, snippet]: adding or removing an example must
    // update these numbers deliberately. Section 16's block used to be `Future`
    // (never compiled); it is now a program in several files that is checked with
    // `SECTION_16_FILES`, so the first count is still 1 and now means something.
    assert_eq!(counts, [1, 8, 4, 2], "blocks per class");
}

#[test]
fn extraction_ignores_gloss_fences_inside_other_blocks() {
    let md = "```\n```gloss\nfeature a\n```\n\n```gloss\nfeature b\n```\n";
    assert_eq!(blocks_in(md), ["feature b\n"]);
    assert_eq!(classify("notebook x\n"), Class::Snippet);
    assert_eq!(classify("note\n  text\n"), Class::Top);
    assert_eq!(classify("note a\n"), Class::Top);
}

/// Every compile message the spec quotes, with a small program that makes the compiler say it.
/// The spec leaves out the echoed source line, so only the message itself is compared.
const QUOTED_MESSAGES: &[(&str, &str)] = &[
    (
        "n stands for an item of numbers and cannot be set. To change the item, loop with for each i from 1 to count of numbers and set item i of numbers. To work on a copy, set m to n first.",
        "feature start\n  set numbers to list of 1\n  for each n in numbers\n    set n to 0\n",
    ),
    (
        "a may not have a value here; it is first set inside the if on line 5. Set it before the if.",
        "feature start\n  set x to 1\n  show x\n  show x\n  if x is 1\n    set a to 1\n  show a\n",
    ),
    (
        "totl has no value. Did you mean total?",
        "feature start\n  set total to 1\n  show total, totl\n",
    ),
    (
        "totl is set but never used",
        "feature start\n  set totl to 1\n",
    ),
    (
        "new name totl; did you mean total?",
        "feature start\n  set total to 1\n  set totl to 2\n  show total, totl\n",
    ),
    (
        "whole of a / b can be read two ways. Write (whole of a) / b or whole of (a / b).",
        "feature start\n  set a to 7\n  set b to 2\n  show whole of a / b\n",
    ),
    (
        "expenses is saved here but nothing in this program loads it. Add load expenses before the first change, or clear expenses if you mean to start the file again.",
        "record E\n  a as number\ntable expenses of E in \"e.csv\"\nfeature start\n  save expenses\n",
    ),
    (
        "category_total can reach its end without giving a value",
        "feature category_total\n  needs n as number\n  if n is 1\n    give 1\nfeature start\n  show (category_total with 1)\n",
    ),
    (
        "cannot work out what countdown gives; add a give that does not call countdown",
        "feature countdown\n  needs n as number\n  give countdown with n\nfeature start\n  show (countdown with 1)\n",
    ),
    (
        "set total as 0. set needs to. Did you mean set total to 0?",
        "feature start\n  set total as 0\n  show total\n",
    ),
    (
        "category_total gives a number; use it, as in set result to category_total with \"food\"",
        "feature category_total\n  needs kind as text\n  give 1\nfeature start\n  run category_total with \"food\"\n",
    ),
    (
        "cannot work out what find gives; add a give with a value",
        "feature find\n  needs n as number\n  give nothing\nfeature start\n  set r to find with 1\n  show r\n",
    ),
    (
        "next as Cell would make every Cell hold another Cell forever. Write next as Cell or nothing, or children as list of Cell.",
        "record Cell\n  value as number\n  next as Cell\nfeature start\n  show 1\n",
    ),
    (
        "nothing needs a type here, as in set best to nothing as Student",
        "record Student\n  n as number\nfeature start\n  set best to nothing\n  show best\n",
    ),
    (
        "orders cannot be a table: lines of Order is a list, and a table file holds only numbers, text and truth. Keep orders in a list instead.",
        "record Order\n  lines as list of number\ntable orders of Order in \"o.csv\"\nfeature start\n  show 1\n",
    ),
];

/// What a quoted file message needs to be said: the main file's name and text, and the files it uses.
type MultiCase = (
    &'static str,
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

const GO: &[(&str, &str)] = &[("a.gloss", "feature go\n  show 1\n")];
const ENTRY: &[(&str, &str)] = &[(
    "a.gloss",
    "record Entry\n  x as number\n\ntable rows of Entry in \"r.csv\"\n",
)];

/// Every message of section 16's table that a compile can say, with a program that says it.
const QUOTED_MULTI: &[MultiCase] = &[
    (
        "\"../a.gloss\" leaves the program's folder; a use names a file in the program's folder or below it",
        "main.gloss",
        "use \"../a.gloss\"\nfeature start\n  show 1\n",
        &[],
    ),
    (
        "\"a.txt\" is not a program file; a use names parts of letters, digits, _ and - joined by /, ending in .gloss",
        "main.gloss",
        "use \"a.txt\"\nfeature start\n  show 1\n",
        &[],
    ),
    (
        "\"none.gloss\" not found in the program's folder",
        "main.gloss",
        "use \"none.gloss\"\nfeature start\n  show 1\n",
        &[],
    ),
    (
        "\"A.gloss\" is spelled \"a.gloss\" in the program's folder; write it exactly as the file is named",
        "main.gloss",
        "use \"A.gloss\"\nfeature start\n  show 1\n",
        GO,
    ),
    (
        "a file cannot use itself",
        "main.gloss",
        "use \"main.gloss\"\nfeature start\n  show 1\n",
        &[],
    ),
    (
        "\"a.gloss\" is already used on line 1",
        "main.gloss",
        "use \"a.gloss\"\nuse \"a.gloss\"\nfeature start\n  run go of a.gloss\n",
        GO,
    ),
    (
        "use lines come before records, tables, features and tests",
        "main.gloss",
        "feature start\n  show 1\nuse \"a.gloss\"\n",
        GO,
    ),
    (
        "use needs a file in quotes, as in use \"reports.gloss\"",
        "main.gloss",
        "use reports.gloss\nfeature start\n  show 1\n",
        &[],
    ),
    (
        "a//b.gloss is not a file name; a file is written as parts of letters, digits, _ and - joined by /, ending in .gloss",
        "main.gloss",
        "feature start\n  run go of a//b.gloss\n",
        &[],
    ),
    (
        "a.gloss is this file; leave out \"of a.gloss\"",
        "a.gloss",
        "feature go\n  show 1\nfeature start\n  run go of a.gloss\n",
        &[],
    ),
    (
        "zz.gloss is not used by this file; add use \"zz.gloss\" at the top",
        "main.gloss",
        "feature start\n  run go of zz.gloss\n",
        &[],
    ),
    (
        "There is no feature named got in a.gloss",
        "main.gloss",
        "use \"a.gloss\"\nfeature start\n  run got of a.gloss\n",
        GO,
    ),
    (
        "There is no record named Entr in a.gloss",
        "main.gloss",
        "use \"a.gloss\"\nfeature start\n  set e to Entr of a.gloss with x 1\n  show e\n",
        ENTRY,
    ),
    (
        "There is no table named rowz in a.gloss",
        "main.gloss",
        "use \"a.gloss\"\nfeature start\n  load rowz of a.gloss\n",
        ENTRY,
    ),
    (
        "There is no feature or table named itemz in a.gloss",
        "main.gloss",
        "use \"a.gloss\"\nfeature start\n  show count of itemz of a.gloss\n",
        ENTRY,
    ),
    (
        "\"a.gloss\" is used but nothing from it is named",
        "main.gloss",
        "use \"a.gloss\"\nfeature start\n  show 1\n",
        GO,
    ),
    (
        "feature start belongs in the main file",
        "main.gloss",
        "use \"a.gloss\"\nfeature start\n  run go of a.gloss\n",
        &[(
            "a.gloss",
            "feature go\n  show 1\n\nfeature start\n  show 1\n",
        )],
    ),
    (
        "data.csv is already the file of table notes of main.gloss (main.gloss line 6); one file belongs to one table",
        "main.gloss",
        "use \"b.gloss\"\n\nrecord R\n  a as number\n\ntable notes of R in \"data.csv\"\n\nfeature start\n  show 1\n",
        &[(
            "b.gloss",
            "record R\n  a as number\n\ntable tags of R in \"data.csv\"\n",
        )],
    ),
];

/// Quoted messages that only a running program says, so there is nothing to compile.
const ILLUSTRATIVE: &[&str] = &[
    "\"link.gloss\" is a link to a file outside the program's folder",
    "\"bad.gloss\" cannot be read: it is not text",
    "\"real.gloss\" is the main file, which this program names \"link.gloss\"; write it that way",
    "this program has more than 1000 files",
    "this file has more than 1048575 lines, too many for a program in several files",
    "reports.gloss line 12: failure 1: dividing by zero (people is 0)",
    "reports.gloss line 12: ...",
    "reports.gloss: ...",
    "expenses.csv not found; starting with an empty table",
    "expenses.csv line 7: amount \"12,50\" is not a number",
    "line 12: failure 1: dividing by zero (people is 0)",
];

#[test]
fn the_readme_several_files_example_compiles() {
    let readme = include_str!("../README.md");
    let section = readme
        .split("## Programs in several files")
        .nth(1)
        .expect("the README has a section on programs in several files");
    let blocks = blocks_in(section.split("\n## ").next().unwrap());
    assert_eq!(blocks.len(), 1, "one example in that section");
    let (diags, _) = check_files("main.gloss", &blocks[0], &MemFolder::new(SECTION_16_FILES));
    assert!(diags.is_empty(), "diagnostics: {diags:?}");
    assert_eq!(
        blocks[0],
        gloss_blocks()[9],
        "the README repeats spec section 16"
    );
}

#[test]
fn every_quoted_file_message_is_what_the_compiler_says() {
    for (quoted, main_name, main, files) in QUOTED_MULTI {
        assert!(
            SPEC.contains(quoted),
            "the spec no longer quotes {quoted:?}"
        );
        let (diags, _) = check_files(main_name, main, &MemFolder::new(files));
        let said: Vec<String> = diags.iter().map(|d| d.render()).collect();
        assert!(
            said.iter().any(|m| m.contains(quoted)),
            "the compiler does not say {quoted:?}; it says {said:?}"
        );
    }
}

#[test]
fn every_quoted_message_is_what_the_compiler_says() {
    for (quoted, program) in QUOTED_MESSAGES {
        assert!(
            SPEC.contains(quoted),
            "the spec no longer quotes {quoted:?}"
        );
        let said: Vec<String> = check_source(program).iter().map(|d| d.render()).collect();
        let wanted = quoted.trim_end_matches('.');
        assert!(
            said.iter().any(|m| m.contains(wanted)),
            "the compiler does not say {quoted:?}; it says {said:?}"
        );
    }
    for quoted in ILLUSTRATIVE {
        assert!(
            SPEC.contains(quoted),
            "the spec no longer quotes {quoted:?}"
        );
    }
    // Each message the spec quotes with a "line N:" lead is accounted for above: the 14
    // compile messages that have one, and the run-time failure that is illustrative.
    assert_eq!(
        SPEC.matches("\"line ").count(),
        15,
        "a quoted message was added or removed"
    );
}

/// What each complete program in the spec prints, by block index: the spec's "prints "..."" sentences
/// (blocks 4 and 6) and the smallest complete program (block 0), whose `show "hello"` is plain.
const PRINTS: &[(usize, &str)] = &[
    (0, "hello\n"),
    (4, "Top student: Meera with 91\nSecond in list: Ravi\n"),
    (6, "Even numbers: 2\n"),
    (10, "1\n2\n3\n"),
    (12, "67\n"),
    (13, "1\n2\n5\n8\n9\n"),
    (
        14,
        "list of (list of 1, 9, 3, 0), (list of 4, 5, 6, 7, 0)\n",
    ),
];

/// Builds `source` as `<name>.gloss` in a fresh folder; returns the build result and the folder.
fn build(name: &str, source: &str) -> (std::process::Output, TempDir, PathBuf) {
    let dir = TempDir::new(&format!("spec-{name}"));
    let file = dir.0.join(format!("{name}.gloss"));
    std::fs::write(&file, source).unwrap();
    let out = build_command(&file).output().unwrap();
    let exe = dir.0.join(name);
    (out, dir, exe)
}

fn has_table(block: &str) -> bool {
    block.lines().any(|l| l.starts_with("table "))
}

#[test]
fn every_complete_spec_program_builds_and_runs() {
    each_target(|target| {
        let ran = build_and_run_the_programs();
        count_cases("spec_examples programs", target, ran, PRINTS.len());
    });
}

/// Builds and runs every complete spec program for the current target; how many ran.
fn build_and_run_the_programs() -> usize {
    let blocks = gloss_blocks();
    let sentences = SPEC.matches("prints \"").count();
    assert!(
        PRINTS.len() >= sentences,
        "the spec has {sentences} `prints \"` sentences but the table holds {}",
        PRINTS.len()
    );
    let (mut built, mut ran_programs) = (0, 0);
    for (index, block) in blocks.iter().enumerate() {
        if classify(block) != Class::Program {
            continue;
        }
        let name = format!("block{index}");
        let (out, dir, exe) = build(&name, block);
        if has_table(block) {
            // A table program needs approval (D25). Without it nothing is built; with
            // `--allow` for its file it builds, and only the build is checked here.
            assert_eq!(out.status.code(), Some(4), "{name}: {out:?}");
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(said.starts_with("Not approved: "), "{name}: {said}");
            assert!(
                !exe.exists(),
                "{name}: an unapproved build wrote an executable"
            );
            let file = dir.0.join(format!("{name}.gloss"));
            let allowed = Command::new(env!("CARGO_BIN_EXE_gloss"))
                .args(["build"])
                .arg(&file)
                .args(["--allow", "expenses.csv"])
                .output()
                .unwrap();
            assert_eq!(allowed.status.code(), Some(0), "{name}: {allowed:?}");
            assert!(exe.exists(), "{name}: the approved build wrote nothing");
            continue;
        }
        let first = block.lines().next().unwrap_or("");
        assert_eq!(out.status.code(), Some(0), "{name} ({first:?}): {out:?}");
        built += 1;
        let Some((_, want)) = PRINTS.iter().find(|(i, _)| *i == index) else {
            panic!("{name} ({first:?}) is a complete program with no expected output");
        };
        // No spec program asks a question, so there is no input.
        let Some(ran) = run_limited(&exe, b"", DEADLINE, &[], None) else {
            continue; // no runner: the build checks above were the case
        };
        ran_programs += 1;
        let (status, stdout, stderr) = ran.unwrap();
        assert_eq!(
            status,
            0,
            "{name} ({first:?}): {}",
            String::from_utf8_lossy(&stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&stdout),
            *want,
            "{name} ({first:?})"
        );
        drop(dir);
    }
    assert_eq!(built, PRINTS.len(), "programs built and checked");
    ran_programs
}

/// One minimal program per run-time failure: the number, the message after `line N: failure K: `
/// and the program. `at` is the text of the line that fails; the spec's `line 5` becomes its
/// real line. Every program shows "before" first, which must reach standard output.
struct Failure {
    number: u8,
    message: &'static str,
    at: &'static str,
    program: &'static str,
    input: &'static [u8],
    kib: Option<u64>,
}

const FAILURES: &[Failure] = &[
    f(
        1,
        "dividing by zero (people is 0)",
        "divide total",
        "feature start\n  set total to 120\n  set people to 0\n  show \"before\"\n  divide total by people\n",
    ),
    f(
        2,
        "there is no item 7 in prices; it has 3 items",
        "item 7",
        "feature start\n  set prices to list of 1, 2, 3\n  show \"before\"\n  show item 7 of prices\n",
    ),
    f(
        2,
        "there is no first item in prices; it is empty",
        "first of",
        "feature start\n  set prices to empty list of number\n  show \"before\"\n  show first of prices\n",
    ),
    f(
        3,
        "an item position must be whole (n is 2.5)",
        "item n",
        "feature start\n  set xs to list of 1, 2\n  set n to 2.5\n  show \"before\"\n  show item n of xs\n",
    ),
    f(
        3,
        "the end of a count must be whole (top is 2.5)",
        "for each",
        "feature start\n  set top to 2.5\n  show \"before\"\n  for each i from 1 to top\n    show i\n",
    ),
    f(
        3,
        "the start of a count must be whole (low is 0.5)",
        "for each",
        "feature start\n  set low to 0.5\n  show \"before\"\n  for each i from low to 3\n    show i\n",
    ),
    f(
        4,
        "a number went out of range (price * 1000000)",
        "price *",
        "feature start\n  set price to 922337203685477\n  show \"before\"\n  show price * 1000000\n",
    ),
    f(
        5,
        "\"12a\" is not a number (answer as number)",
        "answer as",
        "feature start\n  set answer to \"12a\"\n  show \"before\"\n  show answer as number\n",
    ),
    Failure {
        input: b"",
        ..f(
            9,
            "input ended while ask was waiting",
            "ask",
            "feature start\n  show \"before\"\n  ask \"Q\" into s\n  show s\n",
        )
    },
    // Out of memory needs a 1 GiB virtual-memory limit under Rosetta (ruling M2-R35).
    Failure {
        kib: Some(1_048_576),
        ..f(
            10,
            "out of memory",
            "append",
            "feature start\n  set xs to empty list of number\n  show \"before\"\n  repeat while yes\n    append 1 to xs\n",
        )
    },
    f(
        10,
        "calls nested too deep (countdown)",
        "give (countdown",
        "feature countdown\n  needs n as number\n  if n is -1\n    give 0\n  give (countdown with n + 1) + 1\n\nfeature start\n  show \"before\"\n  show (countdown with 1)\n",
    ),
];

const fn f(number: u8, message: &'static str, at: &'static str, program: &'static str) -> Failure {
    Failure {
        number,
        message,
        at,
        program,
        input: b"",
        kib: None,
    }
}

#[test]
fn every_run_time_failure_says_what_the_spec_says() {
    let numbers: Vec<u8> = FAILURES.iter().map(|f| f.number).collect();
    for n in [1, 2, 3, 4, 5, 9, 10] {
        assert!(numbers.contains(&n), "no program for failure {n}");
    }
    each_target(|target| {
        let (ran, limit_skipped) = run_the_failures();
        // Only a program whose memory limit the runner ignores (QEMU) may be left out.
        let least = FAILURES.len() - limit_skipped;
        count_cases("spec_examples failures", target, ran, least);
    });
}

/// Builds and runs every failure program for the current target; how many ran, and how many
/// were left out because the runner does not enforce their memory limit.
fn run_the_failures() -> (usize, usize) {
    let (mut ran_programs, mut limit_skipped) = (0, 0);
    for (i, fail) in FAILURES.iter().enumerate() {
        let tail = format!("failure {}: {}", fail.number, fail.message);
        // The table writes the first form in full and later forms as `…: <message>`.
        assert!(
            SPEC.contains(&format!("`line 5: {tail}`"))
                || SPEC.contains(&format!("`…: {}`", fail.message))
                || SPEC.contains(&format!("or `…: {}`", fail.message)),
            "the spec no longer words failure {} as {:?}",
            fail.number,
            fail.message
        );
        let line = fail
            .program
            .lines()
            .position(|l| l.contains(fail.at))
            .unwrap()
            + 1;
        let want = format!("line {line}: {tail}\n");
        let name = format!("failure{i}");
        let (out, _dir, exe) = build(&name, fail.program);
        assert_eq!(out.status.code(), Some(0), "{name}: {out:?}");
        let Some(ran) = run_limited(&exe, fail.input, DEADLINE, &[], fail.kib) else {
            limit_skipped += 1;
            continue;
        };
        let (status, stdout, stderr) = ran.unwrap();
        assert_eq!(String::from_utf8_lossy(&stderr), want, "{name}");
        assert_eq!(status, 2, "{name}");
        let shown = String::from_utf8_lossy(&stdout);
        assert!(
            shown.starts_with("before\n"),
            "{name}: standard output {shown:?}"
        );
        ran_programs += 1;
    }
    // Failures 6 to 8 are about table files: their messages are compared in
    // `table_failure_messages_match_the_design`.
    (ran_programs, limit_skipped)
}

const DESIGN: &str = include_str!("../docs/specs/2026-11-22-compiler-design.md");

/// The backtick-quoted spans of one table row.
fn spans(row: &str) -> Vec<&str> {
    row.split('`').skip(1).step_by(2).collect()
}

/// `(number, message)` for every failure 6 to 8 message in the rows of `text` that start with
/// `| N |`. The design writes every
/// message in full as `line N: failure K: ...`; the spec writes the first of a row that way
/// and the rest as `...: <message>`.
fn table_messages(text: &str, is_design: bool) -> Vec<(u8, String)> {
    let mut found = Vec::new();
    for n in 6..=8u8 {
        for row in text.lines().filter(|l| l.starts_with(&format!("| {n} |"))) {
            let lead = if is_design { "line N" } else { "line 5" };
            let full = format!("{lead}: failure {n}: ");
            // Other tables (the task list) have rows `| 6 |` with no failure message.
            let all = spans(row);
            if !all.iter().any(|s| s.starts_with(&full)) {
                continue;
            }
            // The design's cause column may hold backticks; its message is the last span.
            let quoted = if is_design {
                vec![all[all.len() - 1]]
            } else {
                all
            };
            for span in quoted {
                let message = span
                    .strip_prefix(&full)
                    .or_else(|| span.strip_prefix("…: "))
                    .unwrap_or_else(|| panic!("failure {n}: unexpected span {span:?} in {row}"));
                found.push((n, message.to_string()));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn table_failure_messages_match_the_design() {
    let design = table_messages(DESIGN, true);
    // Guard against a vacuous pass: 12 for failure 6, 3 for failure 7, 1 for failure 8.
    assert_eq!(
        design.len(),
        16,
        "the design's failure 6-8 table: {design:?}"
    );
    let spec = table_messages(&SPEC, false);
    assert_eq!(
        spec, design,
        "spec section 10 rows 6-8 and the design's table must hold the same messages"
    );
}

/// Whether a block has tests, and the number of them.
fn test_count(block: &str) -> usize {
    block.lines().filter(|l| l.starts_with("test \"")).count()
}

/// Builds `source` as a test executable for the current target and runs it with no input;
/// `None` (after the build, which is checked) without a runner.
fn run_tests(name: &str, source: &str) -> Option<(i32, String)> {
    let bytes = match gloss::check_program(source) {
        (_, Some(checked)) => checked.test_executable_for(current_target()),
        (diagnostics, None) => panic!("{name}: does not check: {diagnostics:?}"),
    }
    .unwrap_or_else(|d| panic!("{name}: does not build: {d:?}"));
    let dir = TempDir::new(&format!("spec-tests-{name}-{}", current_target().flag()));
    let exe = dir.0.join("tests");
    std::fs::write(&exe, bytes).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (status, out, _) = run_within(&exe, b"", DEADLINE)?.unwrap();
    Some((status, String::from_utf8(out).unwrap()))
}

#[test]
fn the_spec_13_program_is_the_expense_tracker_case() {
    let block = gloss_blocks()
        .into_iter()
        .find(|b| b.starts_with("note Expense tracker"))
        .expect("the section 13 program");
    let case = include_str!("test_cases/expense_tracker.gloss");
    assert_eq!(block, case, "spec section 13 and the test case differ");
}

#[test]
fn every_complete_spec_program_with_tests_passes() {
    each_target(|target| {
        let ran = run_the_programs_with_tests();
        count_cases("spec_examples with tests", target, ran, 2);
    });
}

/// Runs the tests of every complete spec program for the current target; how many ran.
fn run_the_programs_with_tests() -> usize {
    let mut run_programs = 0;
    for (index, block) in gloss_blocks().iter().enumerate() {
        let class = classify(block);
        let tests = test_count(block);
        if tests == 0 || !matches!(class, Class::Program | Class::Top) {
            continue;
        }
        let name = format!("block{index}");
        let source = if class == Class::Program {
            block.clone()
        } else {
            in_context(block)
        };
        let needs_start = block.contains("run start");
        if class == Class::Top && needs_start {
            // These tests run `start`, which the stand-in context does not have: build only.
            match gloss::check_program(&source) {
                (_, Some(checked)) => checked.test_executable_for(current_target()),
                (diagnostics, None) => panic!("{name}: does not check: {diagnostics:?}"),
            }
            .unwrap_or_else(|d| panic!("{name}: does not build: {d:?}"));
            continue;
        }
        let Some((status, out)) = run_tests(&name, &source) else {
            continue; // no runner: the build was the check
        };
        let want = format!("\n{tests} passed, 0 failed\n");
        assert!(out.ends_with(&want), "{name}: {out}");
        assert_eq!(status, 0, "{name}: {out}");
        run_programs += 1;
    }
    // The section 13 program and the section 9 `category_total` test.
    if runner_for(current_target()).is_some() {
        assert_eq!(run_programs, 2, "spec programs with tests that were run");
    }
    run_programs
}

#[test]
fn the_section_9_test_snippets_parse_check_and_format() {
    let blocks = gloss_blocks();
    let block = blocks
        .iter()
        .find(|b| b.contains("input \"Dinner\", \"300\", \"food\""))
        .expect("the section 9 whole-program test");
    assert!(block.contains("expect first of shown is \"Total for food: 420\""));
    assert_eq!(classify(block), Class::Top);
    check_block(0, block, Class::Top);
}

/// The section 9 report sample is what the real report looks like: a program with the
/// sample's titles, its failed `expect` on line 23 and its one printed line gives it exactly.
#[test]
fn the_section_9_report_sample_is_the_real_report() {
    let sample = SPEC
        .split("```text\n")
        .map(|part| part.split("```").next().unwrap())
        .find(|part| part.starts_with("pass  category total"))
        .expect("the section 9 report sample");
    let head = "record Expense\n  name as text\n  amount as number\n  category as text\n\n\
                feature largest_expense\n  give Expense with name \"Bus\", amount 40, category \"travel\"\n\n\
                feature start\n  show 1\n\n\
                test \"category total counts only the matching category\"\n  expect 1 is 1\n\n\
                test \"largest expense is found\"\n";
    let mut source = head.to_string();
    while source.lines().count() < 21 {
        source.push_str("  note padding so the failing expect is on line 23\n");
    }
    source.push_str("  show \"Largest so far: Bus at 40\"\n");
    source.push_str("  expect name of largest_expense is \"Dinner\"\n\n");
    source.push_str("test \"a cost that is not a number is asked for again\"\n  expect 1 is 1\n");
    assert_eq!(
        source
            .lines()
            .position(|l| l.contains("expect name of largest"))
            .unwrap()
            + 1,
        23
    );
    each_target(|_| {
        let Some((status, out)) = run_tests("report-sample", &source) else {
            return;
        };
        assert_eq!(out, sample, "the spec's report sample");
        assert_eq!(status, 1);
    });
}

/// The text of the first fenced block opened with `fence` after the line `heading`.
fn block_after(heading: &str, fence: &str) -> String {
    let rest = SPEC
        .split_once(heading)
        .expect("the heading is in the spec")
        .1;
    let rest = rest.split_once(&format!("\n{fence}\n")).expect("a block").1;
    format!("{}\n", rest.split_once("\n```").expect("a closed block").0)
}

/// Section 10's trace example is a real trace case: its sentences are the case's narration
/// (after the first line, which the case's first statement adds), and its events are the
/// case's events.
#[test]
fn the_spec_trace_example_is_a_trace_case() {
    let case = |ext: &str| {
        let path = format!(
            "{}/tests/trace_cases/spec_trace.{ext}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read_to_string(path).unwrap()
    };
    let sentences = block_after("\n### Trace\n", "```");
    assert!(
        sentences.starts_with("line 4: price is 150\n"),
        "{sentences}"
    );
    assert!(
        case("out").ends_with(&sentences),
        "the narration lacks the spec's sentences"
    );
    let events = block_after("\n### Trace\n", "```json");
    assert!(
        case("trace").ends_with(&events),
        "the events differ from the spec's"
    );
}

/// Section 10's explain example is a contiguous run of lines of a real explain case.
#[test]
fn the_spec_explain_example_is_an_explain_case() {
    let path = format!(
        "{}/tests/explain_cases/spec_explain.out",
        env!("CARGO_MANIFEST_DIR")
    );
    let listing = std::fs::read_to_string(path).unwrap();
    let example = block_after("\n### Explain\n", "```");
    assert!(
        example.starts_with("feature add_to_total (line 1)\n"),
        "{example}"
    );
    assert!(example.contains("add price to total"), "{example}");
    assert!(
        example.lines().count() < 25,
        "the example is too long: {example}"
    );
    assert!(
        listing.contains(&example),
        "the spec's example is not a run of lines of spec_explain.out"
    );
}

/// The text of section 10's trace-events part, through the end of the sentences table's
/// bullets (up to `### Explain`).
fn trace_section() -> &'static str {
    let rest = SPEC
        .split_once("**Trace events.**")
        .expect("trace events")
        .1;
    rest.split_once("\n### Explain\n")
        .expect("explain heading")
        .0
}

/// Every command in the binary's usage text is a row of section 11's "All commands" table.
#[test]
fn the_spec_names_every_command() {
    let out = Command::new(env!("CARGO_BIN_EXE_gloss"))
        .output()
        .expect("runs gloss");
    let usage = String::from_utf8(out.stderr).unwrap();
    let line = usage
        .lines()
        .find_map(|l| l.strip_prefix("commands: "))
        .expect("a commands line");
    let table = SPEC
        .split_once("### All commands\n")
        .expect("the table")
        .1
        .split_once("\n### ")
        .expect("the next heading")
        .0;
    let commands: Vec<&str> = line.split(", ").collect();
    assert!(commands.len() >= 7, "{commands:?}");
    for command in commands {
        assert!(
            table.contains(&format!("| `gloss {command} ")),
            "section 11 lacks a row for `gloss {command}`"
        );
    }
}

/// The `file` row ends in `values`, and a bullet says it is only for `load`.
#[test]
fn the_spec_names_the_load_values_key() {
    let text = trace_section();
    assert!(text.contains("`action`, `rows`, `values` (for a `load` only) |"));
    assert!(text.contains("`values` in a `load` event is the table's rows as a list of records"));
}

/// The `set` and `loop` rows name `positions` in the writer's place, and a bullet each says
/// what it holds.
#[test]
fn the_spec_names_the_positions_keys() {
    let text = trace_section();
    assert!(
        text.contains("`name`, `target` and `positions` (below the top level, section 17), `item`")
    );
    assert!(text.contains("`name`, `turn`, `positions` (for a list with item steps), `value` |"));
    assert!(text.contains("`positions` in a `set` event"));
    assert!(text.contains("`positions` in a `loop` event"));
}

fn commands_section() -> &'static str {
    SPEC.split_once("### All commands\n")
        .expect("the commands")
        .1
        .split_once("\n## 12.")
        .expect("section 12")
        .0
}

/// Every message and status the terminal view can end with is named in section 11.
#[test]
fn the_spec_names_the_terminal_view_refusals() {
    let text = commands_section();
    for message in [
        "gloss step --view terminal needs a terminal",
        "gloss step --view terminal needs a UTF-8 terminal (VAR is VALUE)",
        "gloss step: cannot use the terminal (WHY)",
        "the terminal settings could not be restored (WHY); run stty sane",
        "gloss: internal error: MSG",
        "gloss: internal error: WHY",
    ] {
        assert!(
            text.contains(&format!("`{message}`")),
            "section 11 lacks `{message}`"
        );
    }
    for status in ["101", "129", "130", "143"] {
        assert!(
            text.contains(&format!("\n| {status} |")),
            "the status table lacks {status}"
        );
    }
}

/// The spec and the README say truthfully what leaves the terminal raw (M1) and that a signal
/// during a stalled write is seen at the next read (M4); neither says "only SIGKILL".
#[test]
fn the_docs_list_what_leaves_the_terminal_raw() {
    let readme = include_str!("../README.md");
    for (name, text) in [("spec", commands_section()), ("README", readme)] {
        assert!(
            !text.contains("Only `SIGKILL`"),
            "{name} still says only SIGKILL"
        );
        for word in ["SIGQUIT", "SIGSTOP", "an abort", "stalled write"] {
            assert!(text.contains(word), "{name} lacks `{word}`");
        }
    }
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// One message for a terminal that cannot be used, as section 11 says: every place in the
/// source and the tests that writes it uses the same form.
#[test]
fn the_terminal_failure_message_has_one_form() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("tests"), &mut files);
    let mut seen = 0;
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for line in text
            .lines()
            .filter(|l| l.contains("cannot use the terminal"))
        {
            if file.ends_with("spec_examples.rs") {
                continue;
            }
            seen += 1;
            assert!(
                line.contains("gloss step: cannot use the terminal ("),
                "{}: {line}",
                file.display()
            );
        }
    }
    assert!(seen >= 3, "the message is written in few places: {seen}");
}

/// Section 11 lists each key of the terminal view; `App::key` is tested against the same
/// bullet (`step::term::app`), so the list cannot drift from the code.
#[test]
fn the_spec_lists_the_terminal_keys() {
    let bullet = commands_section()
        .lines()
        .find(|l| l.starts_with("- The terminal view's keys:"))
        .expect("the keys bullet");
    for key in [
        "n",
        "→",
        "b",
        "←",
        "o",
        "u",
        "g",
        "G",
        ":",
        "Enter",
        "Backspace",
        "Esc",
        "space",
        "+",
        "-",
        "H",
        "J",
        "K",
        "L",
        "f",
        "Tab",
        "?",
        "q",
        "Ctrl-C",
        "Ctrl-D",
    ] {
        assert!(
            bullet.contains(&format!("`{key}`")),
            "no `{key}` in {bullet}"
        );
    }
}

/// Every file under `dir`, recursively.
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn nothing_says_the_visual_commands_refuse_several_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![root.join("README.md")];
    files_under(&root.join("spec"), &mut files);
    files_under(&root.join("src"), &mut files);
    assert!(files.len() > 50, "too few files seen: {}", files.len());
    // Lower-case needles, so a paraphrase in other capitals is caught too.
    let needles = [
        "does not handle programs in several files",
        "until m10b",
        "refuses a program of several files",
        "refuse a program of several files",
        "refuses programs of several files",
        "refuse programs of several files",
    ];
    for file in files {
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text.to_lowercase(),
            // A file that is not text cannot say it.
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => continue,
            Err(e) => panic!("{} cannot be read: {e}", file.display()),
        };
        for needle in needles {
            assert!(
                !text.contains(needle),
                "{} still says a visual command refuses several files ({needle:?})",
                file.display()
            );
        }
    }
}

#[test]
fn the_spec_quotes_the_step_messages_about_several_files() {
    let cli = include_str!("../src/cli.rs");
    let build = include_str!("../src/step/build.rs");
    let viewer = include_str!("../src/step/term/viewer.rs");
    let view_js = include_str!("../src/step/web/view.js");
    let lib = include_str!("../src/lib.rs");
    for (quoted, in_code, code) in [
        (
            "main.trace is older than reports.gloss; run gloss trace main.gloss again",
            "{trace_name} is older than {shown}; run gloss trace {name} again",
            cli,
        ),
        (
            "line L is not in reports.gloss",
            "line {line} is not in {place}",
            build,
        ),
        (
            "line L is not in the program",
            "let place = path.unwrap_or(\"the program\");",
            build,
        ),
        (
            "hello of reports.gloss is in reports.gloss but the event is in the program",
            "{} is in {home} but the event is in {here}",
            build,
        ),
        (
            "the program has no file PATH",
            "the program has no file {}",
            build,
        ),
        (
            "main.trace line N does not fit main.gloss (",
            "line {} does not fit {name} ({})",
            cli,
        ),
        ("`source PATH`", "\"source {}\"", viewer),
        ("`Source PATH`", "\"Source \" + files[unit].path", view_js),
        (
            "`main.overview.svg`",
            "format!(\"{stem}.{suffix}.svg\")",
            lib,
        ),
        ("`main.overview-of-files.svg`", "\"overview-of-files\"", lib),
    ] {
        assert!(
            SPEC.contains(quoted),
            "the spec no longer quotes {quoted:?}"
        );
        assert!(
            code.contains(in_code),
            "the code no longer says {in_code:?}"
        );
    }
}

/// Section 12 must not say every executable is a static ELF that makes only direct system
/// calls: that is true of the Linux targets only, and arm64 macOS calls `libSystem`.
#[test]
fn the_spec_does_not_call_every_executable_a_static_elf() {
    assert!(!SPEC.contains("only through direct system calls"));
    assert!(!SPEC.contains("executable file (static ELF)"));
    assert!(SPEC.contains("through direct system calls on Linux and through `libSystem` on macOS"));
    assert!(SPEC.contains("Calling C libraries from a program"));
}

#[test]
fn the_spec_no_longer_says_terminal_is_to_come() {
    assert!(!SPEC.contains("not built yet"));
    for line in SPEC.lines().filter(|l| l.contains("terminal")) {
        assert!(!line.contains("to come"), "{line}");
        assert!(!line.contains("unbuilt"), "{line}");
    }
}

/// Every message `--target` adds is quoted in the spec in full, and the code still says it (M11a).
#[test]
fn the_spec_quotes_the_target_messages() {
    let cli = include_str!("../src/cli.rs");
    let runners = include_str!("../src/target/runners.rs");
    for (quoted, in_code, code) in [
        (
            "`unknown target \"NAME\"; use x86-64-linux, arm64-linux or arm64-macos`",
            "unknown target \\\"{text}\\\"; use x86-64-linux, arm64-linux or arm64-macos",
            cli,
        ),
        (
            "`gloss test runs programs for this machine only (arm64 Linux)`",
            "gloss {command} runs programs for this machine only ({machine})",
            cli,
        ),
        (
            "`gloss trace runs programs for this machine only (x86-64 Linux)`",
            "gloss {command} runs programs for this machine only ({machine})",
            cli,
        ),
        (
            "`gloss test runs tests on Linux or arm64 macOS only`",
            "gloss {command} runs {what} on Linux or arm64 macOS only",
            cli,
        ),
        (
            "`gloss trace runs programs on Linux or arm64 macOS only`",
            "gloss {command} runs {what} on Linux or arm64 macOS only",
            cli,
        ),
        (
            "`--target x86-64-linux|arm64-linux|arm64-macos (build, test, trace, explain)`",
            "--target x86-64-linux|arm64-linux|arm64-macos (build, test, trace, explain)",
            cli,
        ),
    ] {
        assert!(SPEC.contains(quoted), "the spec no longer quotes {quoted}");
        assert!(
            code.contains(in_code),
            "the code no longer says {in_code:?}"
        );
    }
    // The macOS target's row, borrowed-code declaration and file rules (M11b).
    for text in [
        "| `arm64-macos` | arm64 macOS 12 or later | Mach-O calling libSystem (declared borrowed code, rule 6), ad-hoc signed |",
        "`O_NOFOLLOW_ANY`",
        "`gloss test` and `gloss trace` run `arm64-macos` programs natively",
    ] {
        assert!(SPEC.contains(text), "the spec lacks {text:?}");
    }
    assert!(!SPEC.contains("on Linux only"), "an old refusal is quoted");
    assert!(!SPEC.contains("is refused for now"));
    let readme = include_str!("../README.md");
    for text in [
        "`gloss test runs tests on Linux or arm64 macOS only`",
        "`gloss trace runs programs on Linux or arm64 macOS only`",
    ] {
        assert!(readme.contains(text), "the README lacks {text}");
    }
    assert!(
        SPEC.contains("`gloss test runs programs for this machine only (arm64 macOS)`"),
        "the spec no longer quotes the arm64 Mac's refusal"
    );
    assert_eq!(
        gloss::target::TargetName::Arm64Macos.display(),
        "arm64 macOS"
    );
    // The machine names in the quoted refusals and the explain header are the real display names.
    use gloss::target::TargetName;
    assert_eq!(TargetName::Arm64Linux.display(), "arm64 Linux");
    assert_eq!(TargetName::X86_64Linux.display(), "x86-64 Linux");
    assert!(SPEC.contains("`Explain expenses.gloss for arm64 Linux`"));
    assert!(SPEC.contains("`[x29, #-8]`") && SPEC.contains("`[x29, #16]`"));
    // The harness's skip line is test tooling, so the design doc and the README quote it.
    let skip = "run tests skipped for arm64 Linux: no runner (set GLOSS_RUNNER_ARM64)";
    assert!(runners.contains(skip), "the code no longer says {skip:?}");
    assert!(
        DESIGN.contains(&format!("`{skip}`")),
        "the design lacks {skip:?}"
    );
    let readme = include_str!("../README.md");
    assert!(
        readme.contains(&format!("`{skip}`")),
        "the README lacks {skip:?}"
    );
}
