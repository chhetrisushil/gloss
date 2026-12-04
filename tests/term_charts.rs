//! The text-art flowcharts are sound (D84, P20): every box drawn and every arrow joined, on every
//! example and flowchart case. The checker is `term_support::check_chart`; its own tests corrupt
//! one thing in a real chart each and must see it fail.

mod term_support;

use gloss::TextChart;
use term_support::{all_charts, check_against_svg, check_chart};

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
