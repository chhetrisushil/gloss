//! The text-art flowcharts are sound (D84, P20): every box drawn and every arrow joined, on every
//! example and flowchart case. The checker is `term_support::check_chart`; its own tests corrupt
//! one thing in a real chart each and must see it fail.

mod term_support;

use gloss::TextChart;
use term_support::check_chart;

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
    let b = c
        .boxes
        .iter()
        .find(|b| b.label[0].starts_with("for each x"))
        .unwrap();
    c.cells[b.row * c.width + b.col + 1] = '─';
    fails_with(&c, "corner");
}
