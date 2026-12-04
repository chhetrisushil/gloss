//! Whole terminal screens of `gloss step --view terminal` (D84, P19): each is built with the
//! `Viewer` at a position and size, compared exactly with `tests/term_screens/`, and its cells
//! that matter are asserted from the case data before any golden is blessed.

mod golden_support;
mod step_support;
mod term_support;

use std::path::{Path, PathBuf};

use gloss::step::term::grid::{Grid, Style, only_known_escapes};
use gloss::step::term::keys::Key;
use gloss::step::term::viewer::Viewer;
use golden_support::blessing;
use term_support::check_goldens;

type Screen = (&'static str, usize, &'static str, usize, usize);

/// `(case, position, view, width, height)`; `values` presses `Tab` first, `help` presses `?`.
const SCREENS: &[Screen] = &[
    ("call_recursion", 5, "chart", 80, 24),
    ("call_recursion", 5, "values", 80, 24),
    ("call_recursion", 5, "chart", 120, 40),
    ("loop_list", 4, "chart", 120, 40),
];

fn tests_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn name_of(&(case, pos, view, w, h): &Screen) -> String {
    format!("{case}.p{pos}.{view}.{w}x{h}")
}

fn screen_of(&(case, pos, view, w, h): &Screen) -> Grid {
    let program = tests_dir().join(format!("step_cases/{case}.gloss"));
    let (checked, timeline) = step_support::timeline_of(&program).unwrap();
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
    let want: Vec<char> = text.chars().collect();
    for r in 0..g.height() {
        let line: Vec<char> = (0..g.width()).map(|c| g.cell(c, r).ch).collect();
        if let Some(c) = line.windows(want.len()).position(|w| w == want.as_slice()) {
            return (c, r);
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

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("term-screens-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn one(text: &str) -> Vec<(String, String)> {
    vec![("a".to_string(), text.to_string())]
}

#[test]
fn bless_writes_then_fails_and_stale_and_missing_fail() {
    let dir = scratch("harness");
    std::fs::write(dir.join("old.txt"), "old\n").unwrap();
    let err = check_goldens(&dir, &one("x\n"), true).unwrap_err();
    assert!(err.contains("stale golden: old.txt"), "{err}");
    assert!(dir.join("old.txt").is_file(), "a bless run never deletes");
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "x\n");
    std::fs::write(dir.join("a.txt"), "y\n").unwrap();
    let err = check_goldens(&dir, &one("x\n"), false).unwrap_err();
    assert!(err.contains("line 1 differs"), "{err}");
    std::fs::remove_file(dir.join("a.txt")).unwrap();
    let err = check_goldens(&dir, &one("x\n"), false).unwrap_err();
    assert!(err.contains("a.txt: missing golden"), "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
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
        .filter(|s| s.0 == "call_recursion" && s.3 == 80)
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
}
