//! Whole terminal screens of `gloss step --view terminal` (D84, P19): each is built with the
//! `Viewer` at a position and size, compared exactly with `tests/term_screens/`, and its cells
//! that matter are asserted from the case data before any golden is blessed.

mod golden_support;
mod run_support;
mod step_support;
mod term_support;

use std::path::{Path, PathBuf};

use gloss::step::term::grid::{Grid, Style, only_known_escapes};
use gloss::step::term::keys::Key;
use gloss::step::term::viewer::Viewer;
use golden_support::blessing;
use run_support::TempDir;
use term_support::check_goldens;

type Screen = (&'static str, usize, &'static str, usize, usize);

/// `(case, position, view, width, height)`; `values` presses `Tab` first, `help` presses `?`.
const SCREENS: &[Screen] = &[
    ("call_recursion", 5, "chart", 80, 24),
    ("call_recursion", 5, "values", 80, 24),
    ("call_recursion", 5, "chart", 120, 40),
    ("loop_list", 4, "chart", 120, 40),
    ("nested_grid", 5, "values", 80, 24),
    ("set_field_in_loop", 5, "values", 80, 24),
    ("fail_item", 3, "values", 80, 24),
    ("call_recursion", 0, "help", 80, 24),
    ("check_repeat_while", 4, "values", 80, 24),
    ("show_markup", 1, "values", 80, 24),
    ("multi_features_across_files", 0, "chart", 80, 24),
    ("multi_features_across_files", 2, "chart", 80, 24),
];

fn tests_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn name_of(&(case, pos, view, w, h): &Screen) -> String {
    format!("{case}.p{pos}.{view}.{w}x{h}")
}

/// A case named `multi_NAME` is the program in several files `tests/multi_cases/NAME/main.gloss`
/// with its `main.trace`; any other is a single-file `step_cases` case.
fn built(case: &str) -> (gloss::Checked, gloss::step::Timeline) {
    let Some(name) = case.strip_prefix("multi_") else {
        let program = tests_dir().join(format!("step_cases/{case}.gloss"));
        return step_support::timeline_of(&program).unwrap();
    };
    let dir = tests_dir().join("multi_cases").join(name);
    let text = std::fs::read_to_string(dir.join("main.gloss")).unwrap();
    let trace = std::fs::read_to_string(dir.join("main.trace")).unwrap();
    let folder = gloss::program::folder::StdFolder::new(&dir);
    let checked = gloss::check_files("main.gloss", &text, &folder).1.unwrap();
    let timeline = checked.timeline(&trace).unwrap();
    (checked, timeline)
}

fn screen_of(&(case, pos, view, w, h): &Screen) -> Grid {
    let (checked, timeline) = built(case);
    let mut viewer = Viewer::new(timeline, checked.text_charts());
    viewer.goto(pos).unwrap();
    match view {
        "chart" => {}
        "values" => drop(viewer.key(Key::Tab).unwrap()),
        "help" => drop(viewer.key(Key::Char('?')).unwrap()),
        other => panic!("unknown view {other}"),
    }
    viewer.screen(w, h)
}

fn row(g: &Grid, row: usize) -> String {
    g.text().lines().nth(row).unwrap().to_string()
}

/// Where `text` first starts (`(col, row)`), by cell.
fn find(g: &Grid, text: &str) -> (usize, usize) {
    find_from(g, text, 0)
}

/// Where `text` first starts at or right of column `from`.
fn find_from(g: &Grid, text: &str, from: usize) -> (usize, usize) {
    let want: Vec<char> = text.chars().collect();
    for r in 0..g.height() {
        let line: Vec<char> = (from..g.width()).map(|c| g.cell(c, r).ch).collect();
        if let Some(c) = line.windows(want.len()).position(|w| w == want.as_slice()) {
            return (c + from, r);
        }
    }
    panic!("no {text:?} on the screen\n{}", g.text());
}

#[test]
fn every_screen_matches_its_golden() {
    let all: Vec<(String, String)> = SCREENS
        .iter()
        .map(|s| (name_of(s), screen_of(s).text()))
        .collect();
    check_goldens(&tests_dir().join("term_screens"), &all, blessing()).unwrap();
}

#[test]
fn every_screen_writes_only_known_escapes() {
    for s in SCREENS {
        for colour in [true, false] {
            let bytes = screen_of(s).ansi(colour);
            only_known_escapes(&bytes).unwrap_or_else(|e| panic!("{}: {e}", name_of(s)));
        }
    }
}

#[test]
fn every_golden_file_is_in_the_table() {
    let listed: Vec<String> = SCREENS.iter().map(|s| name_of(s) + ".txt").collect();
    for f in std::fs::read_dir(tests_dir().join("term_screens")).unwrap() {
        let f = f.unwrap().file_name().into_string().unwrap();
        assert!(listed.contains(&f), "{f} is not in SCREENS");
    }
}

fn scratch(name: &str) -> TempDir {
    TempDir::new(&format!("term-screens-{name}"))
}

fn one(text: &str) -> Vec<(String, String)> {
    vec![("a".to_string(), text.to_string())]
}

#[test]
fn bless_writes_then_fails_and_stale_and_missing_fail() {
    let tmp = scratch("harness");
    let dir = &tmp.0;
    std::fs::write(dir.join("old.txt"), "old\n").unwrap();
    let err = check_goldens(dir, &one("x\n"), true).unwrap_err();
    assert!(err.contains("stale golden: old.txt"), "{err}");
    assert!(dir.join("old.txt").is_file(), "a bless run never deletes");
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "x\n");
    std::fs::write(dir.join("a.txt"), "y\n").unwrap();
    let err = check_goldens(dir, &one("x\n"), false).unwrap_err();
    assert!(err.contains("line 1 differs"), "{err}");
    std::fs::remove_file(dir.join("a.txt")).unwrap();
    let err = check_goldens(dir, &one("x\n"), false).unwrap_err();
    assert!(err.contains("a.txt: missing golden"), "{err}");
}

/// Rows that start with the text, read from the case's `.gloss` and `.steps`, not the viewer.
fn starts(g: &Grid, rows: &[(usize, &str)], name: &str) {
    for &(r, want) in rows {
        assert!(row(g, r).starts_with(want), "{name} row {r}: {want:?}");
    }
}

#[test]
fn call_recursion_at_step_5_has_its_facts() {
    // step 5 is `push gcd call 5 a=12 b=0`: cursor line 1, frames start, gcd 8, gcd 5, gcd 5,
    // and the condition last evaluated (step 4) is b = 12 -> no.
    for s in SCREENS
        .iter()
        .filter(|s| s.0 == "call_recursion" && s.1 == 5 && s.3 == 80)
    {
        let (g, name) = (screen_of(s), name_of(s));
        assert_eq!(g.cell(0, 0).style, Style::Heading, "{name}");
        assert_eq!(
            row(&g, 0),
            "step 5 of 10 | line 5: calling gcd with a = 12, b = 0 | paused"
        );
        assert!(row(&g, 23).starts_with("n/b step  o over"), "{name} hint");
        let left = [
            (2, "│>  1 feature gcd"),
            (6, "│~  5   give gcd"),
            (9, "│~  8   show \"gcd is \""),
            (13, "│  start"),
            (14, "│  gcd  (line 8)"),
            (15, "│  gcd  (line 5)"),
            (16, "│> gcd  (line 5)"),
            (20, "│line 3: b is 0"),
            (21, "│b = 12 -> no"),
        ];
        starts(&g, &left, &name);
        assert!(
            (1..39).all(|c| g.cell(c, 2).style == Style::Reverse),
            "{name}"
        );
        if s.2 == "values" {
            assert!(row(&g, 1).contains("┌ values"));
            assert!(row(&g, 2).contains("│a = 12") && row(&g, 3).contains("│b = 0"));
        } else {
            assert!(row(&g, 1).contains("┌ flowchart gcd (follow)"));
            let (c, r) = find(&g, "│ feature gcd");
            assert_eq!((r, c > 40), (3, true), "chart header box");
            assert_eq!(g.cell(c + 2, r).style, Style::Reverse, "running box lit");
            let (c, r) = find(&g, "if b is 0       >");
            assert_ne!(g.cell(c, r).style, Style::Reverse, "other box not lit");
        }
    }
}

fn screen_named(name: &str) -> Grid {
    screen_of(SCREENS.iter().find(|s| name_of(s) == name).unwrap())
}

#[test]
fn call_recursion_at_120_by_40_shows_all_six_panels() {
    // Same step 5 as at 80 by 24, on the wide layout: values and output are always shown.
    let g = screen_named("call_recursion.p5.chart.120x40");
    let name = "call_recursion 120";
    assert_eq!(
        row(&g, 0),
        "step 5 of 10 | line 5: calling gcd with a = 12, b = 0 | paused"
    );
    let rows = [
        (2, "│>  1 feature gcd"),
        (6, "│~  5   give gcd"),
        (9, "│~  8   show \"gcd is \""),
        (21, "│  start"),
        (22, "│  gcd  (line 8)"),
        (23, "│  gcd  (line 5)"),
        (24, "│> gcd  (line 5)"),
        (36, "│line 3: b is 0"),
        (37, "│b = 12 -> no"),
        (39, "n/b step  o over"),
    ];
    starts(&g, &rows, name);
    for (r, title) in [(1, "flowchart gcd"), (20, "values"), (30, "output")] {
        assert!(row(&g, r).contains(&format!("┌ {title}")), "{title}");
    }
    assert!(row(&g, 21).contains("│a = 12") && row(&g, 22).contains("│b = 0"));
    let (c, r) = find(&g, "│ feature gcd");
    assert_eq!(g.cell(c + 2, r).style, Style::Reverse, "running box lit");
    let (c, r) = find(&g, "║ give gcd");
    assert_ne!(g.cell(c + 2, r).style, Style::Reverse, "call box not lit");
}

#[test]
fn the_loop_list_screen_marks_the_walked_cell() {
    // Step 4: `set f0.price: 150 -> 20`, `marker f0.prices: 1 -> 2`, cursor at line 3; the
    // output so far is "150"; no condition has been evaluated.
    let g = screen_named("loop_list.p4.chart.120x40");
    assert_eq!(row(&g, 0), "step 4 of 5 | line 3: price is 20 | paused");
    let rows = [
        (4, "│>  3   for each price in prices"),
        (21, "│> start"),
        (36, "│no condition yet"),
        (39, "n/b step  o over"),
    ];
    starts(&g, &rows, "loop_list 120");
    let (c, r) = find(&g, "prices = list of 150, 20");
    let list = c + "prices = list of ".len();
    let style = |i: usize| g.cell(list + i, r).style;
    assert!(
        (0..3).all(|i| style(i) == Style::Plain),
        "150 is not marked"
    );
    assert!(
        (5..7).all(|i| style(i) == Style::Reverse),
        "item 2 is marked"
    );
    assert!(row(&g, 22).contains("│price = 20") && row(&g, 31).contains("│150"));
    assert!(row(&g, 1).contains("┌ flowchart start"));
    // The cursor is on line 3, so the `for each` box of the chart (not the source line) is lit.
    let (c, r) = find_from(&g, "for each price in prices", 41);
    assert!(
        (c..c + "for each price in prices".chars().count())
            .all(|k| g.cell(k, r).style == Style::Reverse),
        "the for-each box is lit"
    );
    let (c, r) = find_from(&g, "│ feature start", 41);
    assert_ne!(
        g.cell(c + 2, r).style,
        Style::Reverse,
        "the start box is not"
    );
}

/// The first column inside the right-hand panel: the left column is half the width.
fn right_edge(g: &Grid) -> usize {
    g.width() / 2 + 1
}

/// The text between the borders of the right-hand panel on `row` (the screens that use it are
/// 80 columns wide: columns 41..79).
fn right(g: &Grid, r: usize) -> String {
    let (from, w) = (right_edge(g), g.width());
    let text: String = row(g, r)
        .chars()
        .skip(from)
        .take(w - 2 - from + 1)
        .collect();
    text.trim_end().to_string()
}

#[test]
fn the_nested_grid_is_cut_with_an_ellipsis_in_the_words_of_show() {
    // Step 5 of nested_grid: grid is [[1, 9, 3], [4, 5, 6, 7]] and the last `show` printed it.
    let g = screen_named("nested_grid.p5.values.80x24");
    let shown = "list of (list of 1, 9, 3), (list of 4, 5, 6, 7)";
    let cut: String = shown.chars().take(37).chain(['…']).collect();
    assert_eq!(
        row(&g, 0),
        format!("step 5 of 5 | {shown} | paused"),
        "status line"
    );
    let rows = [
        (7, "│>  6   show grid"),
        (13, "│> start"),
        (20, "│no condition yet"),
    ];
    starts(&g, &rows, "nested_grid");
    let head: String = shown.chars().take(30).collect();
    assert_eq!(
        right(&g, 2),
        format!("grid = {head}…"),
        "the value is cut at 38"
    );
    assert_eq!(right(&g, 13), "9");
    assert_eq!(right(&g, 14), cut, "the last output row is the cut show");
    assert!(
        (right_edge(&g)..g.width() - 1).all(|c| g.cell(c, 2).style != Style::Reverse),
        "no item is marked"
    );
}

#[test]
fn a_marker_on_a_nested_set_position_is_shown_on_its_item() {
    // Step 5 of set_field_in_loop: `set amount of item 2 of f0.expenses` with the marker on
    // `expenses` at item 2 (step 4: `marker f0.expenses: 1 -> 2`), the list cut at the left.
    let g = screen_named("set_field_in_loop.p5.values.80x24");
    assert_eq!(
        row(&g, 0),
        "step 5 of 6 | line 8: amount of e becomes 12 | paused"
    );
    let lit: String = (right_edge(&g)..g.width() - 1)
        .filter(|&c| g.cell(c, 2).style == Style::Reverse)
        .map(|c| g.cell(c, 2).ch)
        .collect();
    // Only the second Expense is marked; its words end the row (the first is cut away).
    assert!(lit.starts_with("th name \"Food\""), "{lit:?}");
    assert!(
        lit.ends_with("amount 12)") && !lit.contains("Rent"),
        "{lit:?}"
    );
    assert!(
        (right_edge(&g)..g.width() - 1).all(|c| g.cell(c, 3).style != Style::Reverse),
        "`e` is not marked"
    );
    assert!(right(&g, 3).starts_with("e = Expense with name \"Food\""));
}

#[test]
fn the_failure_is_the_last_output_row() {
    // fail_item ends with `fail 2: "there is no item 7 in xs; it has 3 items"` after the output
    // "have xs".
    let g = screen_named("fail_item.p3.values.80x24");
    assert_eq!(
        row(&g, 0),
        "step 3 of 3 | there is no item 7 in xs; it has 3 items | paused"
    );
    starts(
        &g,
        &[(5, "│>  4   show item 7 of xs"), (13, "│> start")],
        "fail_item",
    );
    assert_eq!(right(&g, 2), "xs = list of 4, 9, 2");
    assert_eq!(right(&g, 13), "have xs");
    assert!(right(&g, 14).starts_with("failure 2: there is no item 7 in xs; "));
    assert!(right(&g, 14).ends_with('…'));
    assert_eq!(right(&g, 15), "", "nothing below the failure");
    assert_eq!(g.cell(41, 14).style, Style::Fail, "failure row");
    assert_ne!(g.cell(41, 13).style, Style::Fail, "output row");
}

#[test]
fn the_loop_condition_and_its_value_are_shown() {
    // Step 4: `condition ... n={1} = yes` at line 3, and `n` is 1 after step 3.
    let g = screen_named("check_repeat_while.p4.values.80x24");
    assert_eq!(
        row(&g, 0),
        "step 4 of 6 | line 3: 1 is less than 2, so the loop runs | paused"
    );
    let rows = [
        (4, "│>  3   repeat while n is less than 2"),
        (13, "│> start"),
    ];
    starts(&g, &rows, "check_repeat_while");
    assert_eq!(right(&g, 2), "n = 1");
    assert_eq!(right(&g, 13), "", "no output yet");
    starts(
        &g,
        &[(20, "│line 3: n is less than 2"), (21, "│n = 1 -> yes")],
        "condition",
    );
}

#[test]
fn markup_in_show_is_written_as_plain_text() {
    // show_markup prints `</script><b>x`; the terminal has no markup, so it is the same text.
    let g = screen_named("show_markup.p1.values.80x24");
    assert_eq!(row(&g, 0), "step 1 of 1 | </script><b>x | paused");
    starts(
        &g,
        &[(3, "│>  2   show \"</script><b>x\""), (13, "│> start")],
        "show_markup",
    );
    assert_eq!(right(&g, 13), "</script><b>x");
    assert_eq!(right(&g, 2), "", "no values");
    assert!(row(&g, 19).starts_with("┌ condition"));
    assert!(row(&g, 20).starts_with("│no condition yet"));
}

#[test]
fn the_help_screen_lists_the_keys_over_the_panels() {
    let g = screen_named("call_recursion.p0.help.80x24");
    assert!(row(&g, 0).starts_with("step 0 of 10"));
    assert!(row(&g, 1).starts_with("┌ help ─") && row(&g, 22).starts_with("└──"));
    let keys = [
        "n or Right   next step",
        "b or Left    back one step",
        "o            over: next step at the same depth or shallower",
        "u            out: next step in the caller",
        "g, G         first, last step",
        ":            type a step number, then Enter",
        "space        play or pause",
        "+, -         speed",
        "H J K L      scroll the chart left, down, up, right",
        "f            follow the running box",
        "Tab          flowchart or values (below 120 columns)",
        "?            this help",
        "q            quit",
    ];
    for (i, k) in keys.iter().enumerate() {
        assert!(row(&g, 2 + i).starts_with(&format!("│{k}")), "help row {i}");
    }
    assert!(row(&g, 23).starts_with("n/b step  o over"), "hint stays");
    assert!(!g.text().contains("┌ calls"), "the panels are covered");
}

#[test]
fn the_screens_of_a_program_in_several_files_follow_the_file_the_step_is_in() {
    // Facts from main.gloss, greet.gloss and main.trace: step 0 is on `feature start` (line 4
    // of main.gloss, which has 10 lines); step 2 is the show at line 2 of greet.gloss, inside
    // `hello of greet.gloss`, called from line 5 of the main file.
    let g = screen_named("multi_features_across_files.p0.chart.80x24");
    let rows = [
        (1, "┌ source ─"),
        (5, "│>  4 feature start"),
        (13, "│> start"),
    ];
    starts(&g, &rows, "before the call");
    assert!(row(&g, 1).contains("┌ flowchart start (follow)"));
    let g = screen_named("multi_features_across_files.p2.chart.80x24");
    assert_eq!(row(&g, 0), "step 2 of 16 | hello from greet | paused");
    let rows = [
        (1, "┌ source greet.gloss ─"),
        (2, "│   1 feature hello"),
        (3, "│>  2   show \"hello from greet\""),
        (13, "│  start"),
        (14, "│> hello of greet.gloss  (line 5)"),
    ];
    starts(&g, &rows, "inside greet.gloss");
    // The panel is too narrow for the whole title: the name is cut, `(follow)` is kept.
    assert!(row(&g, 1).contains("┌ flowchart hello of greet.g… (follow) ┐"));
    assert!(
        !row(&g, 5).contains("run hello"),
        "no main-file line is shown"
    );
    let (c, r) = find_from(&g, "show \"hello from greet\"", 41);
    assert_eq!(g.cell(c, r).style, Style::Reverse, "the show box is lit");
}
