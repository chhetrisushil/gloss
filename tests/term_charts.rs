//! The text-art flowcharts are sound (D84, P20): every box drawn and every arrow joined, on every
//! example and flowchart case. The checker is `term_support::check_chart`; its own tests corrupt
//! one thing in a real chart each and must see it fail.

mod golden_support;
mod run_support;
mod term_support;

use std::path::{Path, PathBuf};

use gloss::TextChart;
use golden_support::blessing;
use run_support::TempDir;
use term_support::{all_charts, check_against_svg, check_chart, check_goldens};

/// The flowchart cases that have goldens in `tests/term_charts/`.
const CASES: &[&str] = &[
    "straight",
    "continued",
    "if_chain",
    "loops",
    "jumps",
    "calls",
    "nested_linked_list",
];

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/term_charts")
}

/// `(CASE.FEATURE, text)` of every chart of every case in `CASES`.
fn case_charts() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (name, chart, _) in all_charts() {
        let (file, _) = name.split_once(':').unwrap();
        if CASES.iter().any(|c| file == format!("{c}.gloss")) {
            let case = file.trim_end_matches(".gloss");
            out.push((format!("{case}.{}", chart.feature), chart.text()));
        }
    }
    out
}

/// Facts about each golden's chart that come from the program and the SVG, not the drawing:
/// `(FILE:FEATURE, labels, arrow words, rows with a call bar)`. Each golden is blessed only
/// after `goldens_agree_with_the_programs` passes for its row.
const FACTS: &[(&str, &[&str], &[&str], usize)] = &[
    (
        "straight.gloss:start",
        &["feature start", "set n to 1", "show n", "run greet", "end"],
        &[],
        1,
    ),
    (
        "straight.gloss:greet",
        &["feature greet", "show \"hello\"", "end"],
        &[],
        0,
    ),
    (
        "continued.gloss:start",
        &["feature start", "show \"a\",", "end"],
        &[],
        0,
    ),
    (
        "if_chain.gloss:start",
        &[
            "feature start",
            "set n to 5",
            "if n is 1",
            "otherwise if n is 2",
            "show \"one\"",
            "show \"two\"",
            "show \"many\"",
            "show \"done\"",
            "end",
        ],
        &["yes", "no"],
        0,
    ),
    (
        "loops.gloss:start",
        &[
            "set xs to list of 1, 2",
            "for each x in xs",
            "set n to x",
            "repeat while n is less than 3",
            "add 1 to n",
            "for each i from 1 to 3",
            "show i",
        ],
        &["next", "done", "yes", "no"],
        0,
    ),
    (
        "jumps.gloss:start",
        &[
            "feature start",
            "set xs to list of 1, 2, 3",
            "show (find with xs)",
            "end",
        ],
        &[],
        1,
    ),
    (
        "jumps.gloss:find",
        &[
            "feature find",
            "needs xs as list of number",
            "for each x in xs",
            "if x is 1",
            "skip",
            "if x is 2",
            "stop",
            "if x is 3",
            "give x",
            "give 0",
            "end",
        ],
        &["next", "yes", "no", "done"],
        0,
    ),
    (
        "calls.gloss:start",
        &[
            "feature start",
            "run greet with 3",
            "set n to (double with 4)",
            "show n",
            "show answer",
            "if answer is 42",
            "show \"right\"",
            "end",
        ],
        &["yes", "no"],
        4,
    ),
    (
        "calls.gloss:greet",
        &[
            "feature greet",
            "needs times as number",
            "show times",
            "end",
        ],
        &[],
        0,
    ),
    (
        "calls.gloss:answer",
        &["feature answer", "give 42", "end"],
        &[],
        0,
    ),
    (
        "calls.gloss:double",
        &["feature double", "needs x as number", "give x * 2", "end"],
        &[],
        0,
    ),
    (
        "nested_linked_list.gloss:start",
        &[
            "feature start",
            "set head to nothing as Cell",
            "set head to Cell with value 3, next head",
            "set head to Cell with value 2, next head",
            "set head to Cell with value 1, next head",
            "set c to head",
            "repeat while c is not nothing",
            "show value of c",
            "set c to next of c",
            "end",
        ],
        &["yes", "no"],
        0,
    ),
];

#[test]
fn goldens_agree_with_the_programs() {
    let all = all_charts();
    for &(name, labels, words, bars) in FACTS {
        let (_, chart, svg) = all.iter().find(|(n, _, _)| n == name).expect(name);
        check_against_svg(chart, svg).unwrap_or_else(|e| panic!("{name}: {e}"));
        let text = chart.text();
        // lines can turn at `┌` too, so count the `┌` and `╱` at the top-left cell of each box
        let top = |b: &gloss::ChartBox| {
            chart.cell(b.col, b.row) == '┌' || chart.cell(b.col + 1, b.row) == '╱'
        };
        let tops = chart.boxes.iter().filter(|b| top(b)).count();
        // the SVG's boxes: its rectangles (not the background) and decision polygons
        let boxes = svg.matches("<rect x=").count() + svg.matches("<polygon").count();
        assert_eq!(tops, boxes, "{name}: box tops\n{text}");
        // A label is a line of some box's label and a word is some arrow's word: a text that
        // only appears elsewhere in the chart (inside another label) does not count.
        for label in labels {
            let found = chart
                .boxes
                .iter()
                .any(|b| b.label.iter().any(|l| l == label));
            assert!(found, "{name}: no box labelled {label:?}\n{text}");
        }
        for word in words {
            let said = |a: &gloss::ChartArrow| a.label.as_ref().is_some_and(|l| l.0 == *word);
            assert!(
                chart.arrows.iter().any(said),
                "{name}: no arrow says {word:?}\n{text}"
            );
        }
        let marked = text.lines().filter(|l| l.contains('║')).count();
        assert_eq!(marked, bars, "{name}: call bars\n{text}");
    }
}

#[test]
fn every_case_chart_matches_its_golden() {
    check_goldens(&golden_dir(), &case_charts(), blessing()).unwrap();
}

/// A fresh empty folder under the cargo target tmp dir, removed when it is dropped.
fn scratch(name: &str) -> TempDir {
    TempDir::new(&format!("term-charts-{name}"))
}

fn one(name: &str, text: &str) -> (String, String) {
    (name.to_string(), text.to_string())
}

#[test]
fn every_flowchart_case_has_text_chart_goldens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let names = |dir: &str, ext: &str| -> std::collections::BTreeSet<String> {
        let files = std::fs::read_dir(root.join(dir)).unwrap();
        let names = files.map(|e| e.unwrap().file_name().into_string().unwrap());
        let ext = format!(".{ext}");
        names
            .filter_map(|n| n.strip_suffix(&ext).map(str::to_string))
            .collect()
    };
    let cases = names("flowchart_cases", "gloss");
    let listed = CASES.iter().map(|c| c.to_string()).collect();
    assert_eq!(cases, listed, "CASES and tests/flowchart_cases differ");
    assert_eq!(
        names("flowchart_cases", "svg"),
        names("term_charts", "txt"),
        "a flowchart SVG has no text golden, or the reverse"
    );
}

#[test]
fn a_bless_run_fails_even_when_it_writes() {
    let tmp = scratch("bless");
    let dir = &tmp.0;
    let charts = vec![one("a.start", "x\n")];
    let err = check_goldens(dir, &charts, true).unwrap_err();
    assert!(err.contains("blessed 1"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("a.start.txt")).unwrap(),
        "x\n"
    );
    check_goldens(dir, &charts, false).unwrap();
}

#[test]
fn a_bless_run_never_deletes_a_stale_golden() {
    let tmp = scratch("bless-stale");
    let dir = &tmp.0;
    std::fs::write(dir.join("old.start.txt"), "old\n").unwrap();
    let err = check_goldens(dir, &[one("a.start", "x\n")], true).unwrap_err();
    assert!(
        err.contains("stale golden") && err.contains("old.start.txt"),
        "{err}"
    );
    assert!(dir.join("old.start.txt").is_file());
}

#[test]
fn a_stale_or_missing_golden_is_reported() {
    let tmp = scratch("stale-missing");
    let dir = &tmp.0;
    std::fs::write(dir.join("a.start.txt"), "x\n").unwrap();
    std::fs::write(dir.join("extra.start.txt"), "x\n").unwrap();
    let charts = vec![one("a.start", "x\n"), one("b.start", "x\n")];
    let err = check_goldens(dir, &charts, false).unwrap_err();
    assert!(err.contains("stale golden: extra.start.txt"), "{err}");
    assert!(err.contains("b.start.txt: missing golden"), "{err}");
    assert!(!err.contains("a.start.txt:"), "{err}");
}

#[test]
fn a_differing_golden_names_its_first_difference() {
    let tmp = scratch("differs");
    let dir = &tmp.0;
    std::fs::write(dir.join("a.start.txt"), "p\nq\nr\n").unwrap();
    let err = check_goldens(dir, &[one("a.start", "p\nX\nr\n")], false).unwrap_err();
    assert!(
        err.contains("line 2") && err.contains("\"q\"") && err.contains("\"X\""),
        "{err}"
    );
}

#[test]
fn final_newline_and_line_ending_differences_are_named() {
    let tmp = scratch("newlines");
    let dir = &tmp.0;
    std::fs::write(dir.join("a.start.txt"), "p\nq").unwrap();
    let err = check_goldens(dir, &[one("a.start", "p\nq\n")], false).unwrap_err();
    assert!(err.contains("final newline"), "{err}");
    std::fs::write(dir.join("a.start.txt"), "p\r\nq\n").unwrap();
    let err = check_goldens(dir, &[one("a.start", "p\nq\n")], false).unwrap_err();
    assert!(err.contains("line endings"), "{err}");
    std::fs::write(dir.join("a.start.txt"), "p\n").unwrap();
    let err = check_goldens(dir, &[one("a.start", "p\nq\n")], false).unwrap_err();
    assert!(
        err.contains("line 2") && err.contains("<end of file>"),
        "{err}"
    );
}

/// Statements that call features, and a decision that calls one.
const CALLS: &str = "feature start
  run greet with 3
  if answer is 42
    show \"right\"

feature greet
  needs times as number
  show times

feature answer
  give 42
";

/// The first feature's chart and its SVG flowchart.
fn pair(text: &str) -> (TextChart, String) {
    let checked = gloss::check_program(text).1.unwrap();
    let svg = checked.flowcharts("x.gloss").remove(0).1;
    (checked.text_charts().remove(0), svg)
}

fn svg_fails_with(c: &TextChart, svg: &str, what: &str) {
    let e = check_against_svg(c, svg).unwrap_err();
    assert!(e.contains(what), "wanted {what:?} in {e:?}\n{}", c.text());
}

/// The index of the first box whose first label line starts with `start`.
fn box_at(c: &TextChart, start: &str) -> usize {
    c.boxes
        .iter()
        .position(|b| b.label[0].starts_with(start))
        .unwrap()
}

/// The row inside box `i` that has a decision's `<` tip.
fn tip_row(c: &TextChart, i: usize) -> usize {
    let b = &c.boxes[i];
    (1..b.h - 1)
        .find(|&r| c.cell(b.col, b.row + r) == '<')
        .unwrap()
}

/// Writes `ch` at column `k`, row `r` of box `i`.
fn put(c: &mut TextChart, i: usize, k: usize, r: usize, ch: char) {
    let b = &c.boxes[i];
    c.cells[(b.row + r) * c.width + b.col + k] = ch;
}

/// The number of charts the sweep finds today (14 examples and the flowchart cases), as a floor.
const MIN_CHARTS_CHECKED: usize = 60;

/// Nested loops with decisions, so arrows have words, lanes and corners.
const LOOPS: &str = "feature start
  set xs to list of 1, 2
  for each x in xs
    set n to x
    repeat while n is less than 3
      add 1 to n
  for each i from 1 to 3
    show i
";

fn chart(text: &str) -> TextChart {
    gloss::check_program(text)
        .1
        .unwrap()
        .text_charts()
        .remove(0)
}

fn fails_with(c: &TextChart, what: &str) {
    let e = check_chart(c).unwrap_err();
    assert!(e.contains(what), "wanted {what:?} in {e:?}\n{}", c.text());
}

#[test]
fn a_sound_chart_passes() {
    check_chart(&chart(LOOPS)).unwrap();
}

#[test]
fn a_missing_box_label_character_is_found() {
    let mut c = chart(LOOPS);
    let b = c.boxes.iter().find(|b| !b.label.is_empty()).unwrap();
    let at = (b.row + 1) * c.width + b.col + 2;
    c.cells[at] = '#';
    fails_with(&c, "label");
}

#[test]
fn a_broken_corner_is_found() {
    let mut c = chart(LOOPS);
    let b = &c.boxes[1];
    c.cells[b.row * c.width + b.col] = ' ';
    fails_with(&c, "corner");
}

#[test]
fn a_broken_side_is_found() {
    let mut c = chart(LOOPS);
    let b = &c.boxes[1];
    c.cells[(b.row + 1) * c.width + b.col] = ' ';
    fails_with(&c, "side");
}

#[test]
fn a_broken_decision_corner_is_found() {
    let mut c = chart(LOOPS);
    let i = box_at(&c, "for each x");
    put(&mut c, i, 1, 0, '─');
    fails_with(&c, "corner");
}

#[test]
fn a_broken_decision_edge_is_found() {
    let mut c = chart(LOOPS);
    let i = box_at(&c, "for each x");
    let h = c.boxes[i].h;
    put(&mut c, i, 4, h - 1, ' ');
    fails_with(&c, "side");
}

#[test]
fn a_swapped_sideways_head_is_found() {
    let mut c = chart(LOOPS);
    let (col, row) = c
        .arrows
        .iter()
        .map(|a| a.head)
        .find(|&(col, row)| c.cell(col, row) == '▶')
        .unwrap();
    c.cells[row * c.width + col] = '◀';
    fails_with(&c, "does not point");
}

#[test]
fn a_missing_head_is_found() {
    let mut c = chart(LOOPS);
    let (col, row) = c.arrows[0].head;
    c.cells[row * c.width + col] = '│';
    fails_with(&c, "ends in");
}

#[test]
fn a_wrong_head_is_found() {
    let mut c = chart(LOOPS);
    let (col, row) = c.arrows[0].head;
    let at = row * c.width + col;
    c.cells[at] = if c.cells[at] == '▼' { '▲' } else { '▼' };
    fails_with(&c, "does not point");
}

#[test]
fn a_stray_head_is_found() {
    let mut c = chart(LOOPS);
    let blank = (0..c.cells.len()).find(|&at| {
        let (col, row) = (at % c.width, at / c.width);
        let free = |b: &gloss::ChartBox| {
            (b.col..b.col + b.w).contains(&col) && (b.row..b.row + b.h).contains(&row)
        };
        c.cells[at] == ' ' && !c.boxes.iter().any(free)
    });
    c.cells[blank.unwrap()] = '▼';
    fails_with(&c, "heads");
}

#[test]
fn a_gap_in_a_line_is_found() {
    let mut c = chart(LOOPS);
    let longest = c.arrows.iter().max_by_key(|a| a.cells.len()).unwrap();
    let (col, row) = longest.cells[longest.cells.len() / 2 - 1];
    c.cells[row * c.width + col] = ' ';
    fails_with(&c, "join");
}

#[test]
fn an_arrow_that_does_not_touch_its_source_is_found() {
    let mut c = chart(LOOPS);
    let longest = (0..c.arrows.len())
        .max_by_key(|&i| c.arrows[i].cells.len())
        .unwrap();
    let (col, row) = c.arrows[longest].cells[0];
    c.arrows[longest].cells[0] = (col + 5, row);
    fails_with(&c, "source");
}

#[test]
fn a_moved_word_is_found() {
    let mut c = chart(LOOPS);
    let a = c.arrows.iter_mut().find(|a| a.label.is_some()).unwrap();
    let (word, col, row) = a.label.take().unwrap();
    a.label = Some((word.clone(), col + 1, row));
    for k in 0..word.chars().count() {
        c.cells[row * c.width + col + k] = ' ';
    }
    for (k, ch) in word.chars().enumerate() {
        c.cells[row * c.width + col + 1 + k] = ch;
    }
    fails_with(&c, "word");
}

#[test]
fn a_box_off_the_grid_is_found() {
    let mut c = chart(LOOPS);
    c.boxes[1].col = c.width;
    fails_with(&c, "outside");
}

#[test]
fn a_stray_character_inside_a_box_is_found() {
    let mut c = chart(LOOPS);
    let i = box_at(&c, "set xs");
    put(&mut c, i, 1, 1, '#');
    fails_with(&c, "no label character");
    let mut c = chart(LOOPS);
    let (w, h) = (c.boxes[i].w, c.boxes[i].h);
    put(&mut c, i, w - 2, h - 2, '#');
    fails_with(&c, "no label character");
}

#[test]
fn a_duplicated_arrow_is_found() {
    let mut c = chart(LOOPS);
    c.arrows.push(c.arrows[0].clone());
    fails_with(&c, "duplicate");
}

/// The index of an arrow that ends in a box other than a decision, and its target box.
fn arrow_into_a_rectangle(c: &TextChart) -> usize {
    let rect = |i: usize| c.cell(c.boxes[i].col, c.boxes[i].row) == '┌';
    c.arrows.iter().position(|a| rect(a.to)).unwrap()
}

#[test]
fn a_head_pointing_into_a_blank_cell_of_its_target_is_found() {
    // A decision's outer corners are blank cells inside its rectangle; a head that points at
    // one touches nothing. The cell the head points at is blanked here.
    let mut c = chart(LOOPS);
    let i = arrow_into_a_rectangle(&c);
    let a = &c.arrows[i];
    let (col, row) = a.head;
    let ahead = match c.cell(col, row) {
        '▼' => (col, row + 1),
        '▲' => (col, row - 1),
        '▶' => (col + 1, row),
        _ => (col - 1, row),
    };
    c.cells[ahead.1 * c.width + ahead.0] = ' ';
    let e = term_support::check_arrow(&c, i, &c.arrows[i]).unwrap_err();
    assert!(e.contains("does not point"), "{e}");
}

#[test]
fn a_line_that_starts_beside_a_blank_cell_of_its_source_is_found() {
    let mut c = chart(LOOPS);
    let i = arrow_into_a_rectangle(&c);
    let a = &c.arrows[i];
    let first = a.cells[0];
    let source = c.boxes[a.from].clone();
    // The source border cell next to the first line cell is the one the line leaves from.
    let next = [(0, -1), (1, 0), (0, 1), (-1, 0)].map(|d| {
        (
            (first.0 as i64 + d.0) as usize,
            (first.1 as i64 + d.1) as usize,
        )
    });
    let border = next
        .into_iter()
        .find(|&(x, y)| {
            (source.col..source.col + source.w).contains(&x)
                && (source.row..source.row + source.h).contains(&y)
                && c.cell(x, y) != ' '
        })
        .unwrap();
    c.cells[border.1 * c.width + border.0] = ' ';
    let e = term_support::check_arrow(&c, i, &c.arrows[i]).unwrap_err();
    assert!(e.contains("source"), "{e}");
}

#[test]
fn the_head_check_finds_a_missing_and_a_stray_head_on_its_own() {
    // `check_chart` meets a missing head in `check_arrow` first; the head check must see it too.
    let mut c = chart(LOOPS);
    term_support::check_heads(&c).unwrap();
    let (col, row) = c.arrows[0].head;
    c.cells[row * c.width + col] = '│';
    let e = term_support::check_heads(&c).unwrap_err();
    assert!(e.contains("heads"), "{e}");
    let mut c = chart(LOOPS);
    let blank = (0..c.cells.len()).find(|&at| {
        let (col, row) = (at % c.width, at / c.width);
        let free = |b: &gloss::ChartBox| {
            (b.col..b.col + b.w).contains(&col) && (b.row..b.row + b.h).contains(&row)
        };
        c.cells[at] == ' ' && !c.boxes.iter().any(free)
    });
    c.cells[blank.unwrap()] = '▶';
    let e = term_support::check_heads(&c).unwrap_err();
    assert!(e.contains("heads"), "{e}");
}

#[test]
fn a_conflict_count_is_found() {
    let mut c = chart(LOOPS);
    c.conflicts = 1;
    fails_with(&c, "conflicts");
}

#[test]
fn every_example_and_flowchart_case_chart_is_sound() {
    let all = all_charts();
    assert!(all.len() >= MIN_CHARTS_CHECKED, "{}", all.len());
    let bad: Vec<String> = all
        .iter()
        .filter_map(|(n, c, svg)| check_against_svg(c, svg).err().map(|e| format!("{n}: {e}")))
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn a_dropped_arrow_is_found() {
    let (mut c, svg) = pair(LOOPS);
    c.arrows.pop();
    svg_fails_with(&c, &svg, "cross-check: arrows");
}

#[test]
fn a_dropped_box_is_found() {
    let (mut c, svg) = pair(LOOPS);
    c.boxes.pop();
    svg_fails_with(&c, &svg, "cross-check: boxes");
}

#[test]
fn a_dropped_word_is_found() {
    let (mut c, svg) = pair(LOOPS);
    c.arrows
        .iter_mut()
        .find(|a| a.label.is_some())
        .unwrap()
        .label = None;
    svg_fails_with(&c, &svg, "cross-check: words");
}

#[test]
fn a_swapped_yes_and_no_is_found() {
    let (mut c, svg) = pair(LOOPS);
    let word = |a: &gloss::ChartArrow| a.label.as_ref().map(|l| l.0.clone());
    let yes = c
        .arrows
        .iter()
        .position(|a| word(a).as_deref() == Some("yes"));
    let no = c
        .arrows
        .iter()
        .position(|a| word(a).as_deref() == Some("no"));
    let (yes, no) = (yes.unwrap(), no.unwrap());
    // Same words, same count, but each on the other's arrow.
    let (a, b) = (
        c.arrows[yes].label.clone().unwrap(),
        c.arrows[no].label.clone().unwrap(),
    );
    c.arrows[yes].label.as_mut().unwrap().0 = b.0;
    c.arrows[no].label.as_mut().unwrap().0 = a.0;
    svg_fails_with(&c, &svg, "cross-check: words");
}

#[test]
fn a_decision_drawn_as_a_rectangle_is_found() {
    let (mut c, svg) = pair(LOOPS);
    let i = box_at(&c, "for each x");
    let (w, h) = (c.boxes[i].w, c.boxes[i].h);
    let tip = tip_row(&c, i);
    let rect = [
        (0, 0, '┌'),
        (w - 1, 0, '┐'),
        (0, h - 1, '└'),
        (w - 1, h - 1, '┘'),
    ];
    for (k, r, ch) in rect {
        put(&mut c, i, k, r, ch);
    }
    for (k, r) in [(1, 0), (w - 2, 0), (1, h - 1), (w - 2, h - 1)] {
        put(&mut c, i, k, r, '─');
    }
    put(&mut c, i, 0, tip, '│');
    put(&mut c, i, w - 1, tip, '│');
    check_chart(&c).unwrap();
    svg_fails_with(&c, &svg, "shape");
}

#[test]
fn a_missing_decision_tip_is_found() {
    let (mut c, svg) = pair(LOOPS);
    let i = box_at(&c, "for each x");
    let tip = tip_row(&c, i);
    put(&mut c, i, 0, tip, '│');
    check_chart(&c).unwrap();
    svg_fails_with(&c, &svg, "shape");
}

#[test]
fn a_call_bar_drawn_as_a_plain_side_is_found() {
    let (mut c, svg) = pair(CALLS);
    let i = box_at(&c, "run greet");
    put(&mut c, i, 0, 1, '│');
    check_chart(&c).unwrap();
    svg_fails_with(&c, &svg, "shape");
}

#[test]
fn a_calling_decision_missing_its_bar_is_found() {
    let (mut c, svg) = pair(CALLS);
    let i = box_at(&c, "if answer");
    let tip = tip_row(&c, i);
    put(&mut c, i, 1, tip, ' ');
    check_chart(&c).unwrap();
    svg_fails_with(&c, &svg, "shape");
}
