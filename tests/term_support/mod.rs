//! What the terminal tests share: the invariant check of the text-art flowchart (D84, P20). The
//! check reads only the finished cells and the box and arrow lists; its glyph table is its own,
//! not the drawing code's.
#![allow(dead_code)] // shared by several test crates, each using some of it

use std::path::{Path, PathBuf};

use gloss::{ChartArrow, ChartBox, TextChart};

use crate::golden_support::first_difference;

const N: u8 = 1;
const E: u8 = 2;
const S: u8 = 4;
const W: u8 = 8;

/// The line bits of a line glyph, or `None` for any other character.
fn bits(c: char) -> Option<u8> {
    Some(match c {
        '│' => N | S,
        '─' => E | W,
        '┌' => S | E,
        '┐' => S | W,
        '└' => N | E,
        '┘' => N | W,
        '├' => N | S | E,
        '┤' => N | S | W,
        '┬' => E | W | S,
        '┴' => E | W | N,
        '┼' => N | E | S | W,
        _ => return None,
    })
}

/// The step `(dx, dy)` an arrowhead points along, or `None` for any other character.
fn pointing(c: char) -> Option<(i64, i64)> {
    Some(match c {
        '▼' => (0, 1),
        '▲' => (0, -1),
        '▶' => (1, 0),
        '◀' => (-1, 0),
        _ => return None,
    })
}

type Pt = (usize, usize);

fn step(p: Pt, d: (i64, i64)) -> Option<Pt> {
    let (c, r) = (p.0 as i64 + d.0, p.1 as i64 + d.1);
    (c >= 0 && r >= 0).then_some((c as usize, r as usize))
}

/// The bit of the step from `from` to the adjacent `to`, or `None` when they are not adjacent.
fn bit_toward(from: Pt, to: Pt) -> Option<u8> {
    match (to.0 as i64 - from.0 as i64, to.1 as i64 - from.1 as i64) {
        (0, -1) => Some(N),
        (1, 0) => Some(E),
        (0, 1) => Some(S),
        (-1, 0) => Some(W),
        _ => None,
    }
}

const NEIGHBOURS: [(i64, i64); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

fn inside(b: &ChartBox, p: Pt) -> bool {
    (b.col..b.col + b.w).contains(&p.0) && (b.row..b.row + b.h).contains(&p.1)
}

/// Invariants 1 and 2: the label at `left + 2`, the corners and the sides.
fn check_box(c: &TextChart, i: usize, b: &ChartBox) -> Result<(), String> {
    let at = |k: usize, r: usize| c.cell(b.col + k, b.row + r);
    let (last_k, last_r) = (b.w - 1, b.h - 1);
    // `cell` reads a blank outside the chart, so a box off the grid must be refused first.
    if b.col + b.w > c.width || b.row + b.h > c.height {
        return Err(format!(
            "box: box {i} lies outside the {}x{} chart",
            c.width, c.height
        ));
    }
    let decision = at(1, 0) == '╱' && at(b.w - 2, 0) == '╲' && at(0, 0) == ' ';
    for (r, line) in b.label.iter().enumerate() {
        for (k, ch) in line.chars().enumerate() {
            let got = at(2 + k, 1 + r);
            if got != ch {
                return Err(format!(
                    "label: box {i} line {r} char {k} is {got:?}, want {ch:?}"
                ));
            }
        }
    }
    // The other way round: inside the sides, a cell is a label character or blank (a
    // decision's call bars sit one cell in from its tips).
    for r in 1..last_r {
        for k in 1..last_k {
            let want = b
                .label
                .get(r - 1)
                .and_then(|l| l.chars().nth(k.wrapping_sub(2)));
            let got = at(k, r);
            let bar = decision && got == '║' && (k == 1 || k == last_k - 1);
            if got != want.unwrap_or(' ') && !bar {
                return Err(format!(
                    "label: box {i} cell ({k},{r}) is {got:?} but no label character is there"
                ));
            }
        }
    }
    let corners = [
        (0, 0, '┌'),
        (last_k, 0, '┐'),
        (0, last_r, '└'),
        (last_k, last_r, '┘'),
    ];
    for (k, r, want) in corners {
        let got = at(k, r);
        let ok = if decision { got == ' ' } else { got == want };
        if !ok {
            return Err(format!(
                "corner: box {i} ({k},{r}) is {got:?}, want {want:?}"
            ));
        }
    }
    let (lo, hi) = if decision { (2, b.w - 2) } else { (1, b.w - 1) };
    for k in lo..hi {
        for r in [0, last_r] {
            if at(k, r) != '─' {
                return Err(format!(
                    "side: box {i} edge cell ({k},{r}) is {:?}",
                    at(k, r)
                ));
            }
        }
    }
    if decision {
        let (ok_top, ok_bot) = (
            at(last_k - 1, 0) == '╲' && at(1, last_r) == '╲',
            at(1, 0) == '╱' && at(last_k - 1, last_r) == '╱',
        );
        if !(ok_top && ok_bot) {
            return Err(format!("corner: decision box {i} has broken inset corners"));
        }
    }
    for r in 1..last_r {
        for k in [0, last_k] {
            let got = at(k, r);
            let ok = if decision {
                matches!(got, '│' | '<' | '>')
            } else {
                matches!(got, '│' | '║')
            };
            if !ok {
                return Err(format!("side: box {i} side cell ({k},{r}) is {got:?}"));
            }
        }
    }
    Ok(())
}

/// A cell drawn as part of `b`: inside it and not blank, which leaves out the blank outer
/// corners of a decision (a head or line there would not touch the box).
fn drawn_in(c: &TextChart, b: &ChartBox, p: Pt) -> bool {
    inside(b, p) && c.cell(p.0, p.1) != ' '
}

/// The cell beside `p` that is drawn as part of `b`, if any.
fn beside(c: &TextChart, p: Pt, b: &ChartBox) -> Option<Pt> {
    let near = NEIGHBOURS.iter().filter_map(|d| step(p, *d));
    near.into_iter().find(|q| drawn_in(c, b, *q))
}

/// Invariant 3 for one arrow: its path joins its neighbours, touches the source border and ends
/// in the right head at the target border.
pub fn check_arrow(c: &TextChart, i: usize, a: &ChartArrow) -> Result<(), String> {
    let n = a.cells.len();
    if n == 0 || a.cells[n - 1] != a.head {
        return Err(format!("head: arrow {i} has no head as its last cell"));
    }
    let Some(mut prev) = beside(c, a.cells[0], &c.boxes[a.from]) else {
        return Err(format!("source: arrow {i} does not touch its source box"));
    };
    for (k, &p) in a.cells[..n - 1].iter().enumerate() {
        let next = a.cells[k + 1];
        let (Some(back), Some(fwd)) = (bit_toward(p, prev), bit_toward(p, next)) else {
            return Err(format!(
                "join: arrow {i} cell {k} {p:?} is not next to its neighbours"
            ));
        };
        let got = c.cell(p.0, p.1);
        if bits(got).is_none_or(|m| m & (back | fwd) != back | fwd) {
            return Err(format!(
                "join: arrow {i} cell {k} {p:?} is {got:?}, a gap in the line"
            ));
        }
        prev = p;
    }
    let h = a.head;
    let glyph = c.cell(h.0, h.1);
    let Some(d) = pointing(glyph) else {
        return Err(format!(
            "head: arrow {i} ends in {glyph:?}, not an arrowhead"
        ));
    };
    let ahead = step(h, d).filter(|q| drawn_in(c, &c.boxes[a.to], *q));
    if ahead.is_none() || step(h, (-d.0, -d.1)) != Some(prev) {
        return Err(format!(
            "head: arrow {i} head {glyph:?} does not point from its line into its target"
        ));
    }
    Ok(())
}

/// Invariant 4: the arrowheads in the cells outside boxes are exactly the arrows' head cells.
/// (Public so a test can call it alone: `check_arrow` finds a missing head first in a chart.)
pub fn check_heads(chart: &TextChart) -> Result<(), String> {
    let mut heads: Vec<Pt> = chart.arrows.iter().map(|a| a.head).collect();
    let mut drawn = Vec::new();
    for r in 0..chart.height {
        for col in 0..chart.width {
            let in_box = chart.boxes.iter().any(|b| inside(b, (col, r)));
            if !in_box && pointing(chart.cell(col, r)).is_some() {
                drawn.push((col, r));
            }
        }
    }
    heads.sort_unstable_by_key(|p| (p.1, p.0));
    heads.dedup();
    if drawn != heads {
        return Err(format!(
            "heads: the arrowheads drawn {drawn:?} are not the arrows' heads {heads:?}"
        ));
    }
    Ok(())
}

/// Invariant 5: an arrow's word starts right of its first path cell, one row below the source
/// border cell its line leaves from (P17), and is in the cells.
fn check_word(c: &TextChart, i: usize, a: &ChartArrow) -> Result<(), String> {
    let Some((word, col, row)) = &a.label else {
        return Ok(());
    };
    let from = beside(c, a.cells[0], &c.boxes[a.from]).ok_or("word: arrow has no source")?;
    let want = (a.cells[0].0 + 1, from.1 + 1);
    if (*col, *row) != want {
        return Err(format!(
            "word: arrow {i} {word:?} is at ({col},{row}), want {want:?}"
        ));
    }
    for (k, ch) in word.chars().enumerate() {
        if c.cell(col + k, *row) != ch {
            return Err(format!(
                "word: arrow {i} {word:?} is not in the cells at ({col},{row})"
            ));
        }
    }
    Ok(())
}

/// Checks a chart against D84: every box drawn, every arrow joined (P20).
pub fn check_chart(chart: &TextChart) -> Result<(), String> {
    if chart.cells.len() != chart.width * chart.height {
        return Err("cells: the grid is not width * height".to_string());
    }
    for (i, b) in chart.boxes.iter().enumerate() {
        check_box(chart, i, b)?;
    }
    for (i, a) in chart.arrows.iter().enumerate() {
        check_arrow(chart, i, a)?;
        check_word(chart, i, a)?;
        if let Some(j) = chart.arrows[..i]
            .iter()
            .position(|b| (b.from, b.to, &b.cells) == (a.from, a.to, &a.cells))
        {
            return Err(format!("duplicate: arrow {i} repeats arrow {j}"));
        }
    }
    check_heads(chart)?;
    if chart.conflicts != 0 {
        return Err(format!(
            "conflicts: {} writes hit a box, a head or text",
            chart.conflicts
        ));
    }
    Ok(())
}

/// The boxes `(is a decision, calls)` and each arrow's word, in order, of an SVG flowchart (a
/// word follows its arrow's polyline).
fn svg_facts(svg: &str) -> (Vec<(bool, bool)>, Vec<Option<String>>) {
    let (mut boxes, mut arrows): (Vec<(bool, bool)>, Vec<Option<String>>) =
        (Vec::new(), Vec::new());
    for line in svg.lines() {
        if line.starts_with("<polygon") {
            boxes.push((true, false));
        } else if line.starts_with("<rect x=") {
            boxes.push((false, false));
        } else if line.starts_with("<line ") {
            boxes.last_mut().unwrap().1 = true;
        } else if line.starts_with("<polyline") {
            arrows.push(None);
        } else if let Some((_, rest)) = line.split_once("font-size=\"12\">") {
            *arrows.last_mut().unwrap() = Some(rest.trim_end_matches("</text>").to_string());
        }
    }
    (boxes, arrows)
}

/// A box's shape as the graph has it: a decision has its tip and inset corners, a call has its
/// bars (R12).
fn check_shape(c: &TextChart, i: usize, decision: bool, calls: bool) -> Result<(), String> {
    let b = &c.boxes[i];
    let at = |k: usize, r: usize| c.cell(b.col + k, b.row + r);
    let (last_k, last_r) = (b.w - 1, b.h - 1);
    let bad = |what: &str| Err(format!("shape: box {i} {what}"));
    if !decision {
        let corners = [at(0, 0), at(last_k, 0), at(0, last_r), at(last_k, last_r)];
        let side = if calls { '║' } else { '│' };
        let sides = (1..last_r).all(|r| at(0, r) == side && at(last_k, r) == side);
        return if corners == ['┌', '┐', '└', '┘'] && sides {
            Ok(())
        } else {
            bad(&format!("is not a rectangle with {side:?} sides"))
        };
    }
    let tips: Vec<usize> = (1..last_r).filter(|&r| at(0, r) == '<').collect();
    let [tip] = tips[..] else {
        return bad("has not exactly one left tip");
    };
    let insets = [
        at(1, 0),
        at(last_k - 1, 0),
        at(1, last_r),
        at(last_k - 1, last_r),
    ];
    let others = (1..last_r).filter(|&r| r != tip);
    let sides = others
        .into_iter()
        .all(|r| at(0, r) == '│' && at(last_k, r) == '│');
    let blanks = [at(0, 0), at(last_k, 0), at(0, last_r), at(last_k, last_r)];
    let bar = if calls { '║' } else { ' ' };
    let ok = at(last_k, tip) == '>'
        && insets == ['╱', '╲', '╲', '╱']
        && sides
        && blanks == [' '; 4]
        && at(1, tip) == bar
        && at(last_k - 1, tip) == bar;
    if ok {
        Ok(())
    } else {
        bad("is not a decision with its tips, corners and bars")
    }
}

/// Checks a chart against the SVG flowchart of the same feature, an independent output of the
/// same layout (R12): the same boxes, arrows and words, and each box's shape and calls as the
/// graph has them; then the chart's own invariants.
pub fn check_against_svg(chart: &TextChart, svg: &str) -> Result<(), String> {
    let (boxes, words) = svg_facts(svg);
    let cross = |what: &str, got: usize, want: usize| {
        let msg = format!("cross-check: {what}: the chart has {got}, the SVG {want}");
        if got == want { Ok(()) } else { Err(msg) }
    };
    cross("boxes", chart.boxes.len(), boxes.len())?;
    cross("arrows", chart.arrows.len(), words.len())?;
    // Arrow by arrow, so a swapped `yes` and `no` is not the same list of words.
    let drawn: Vec<Option<String>> = chart
        .arrows
        .iter()
        .map(|a| a.label.as_ref().map(|l| l.0.clone()))
        .collect();
    if drawn != words {
        return Err(format!(
            "cross-check: words: {drawn:?} but the SVG has {words:?}"
        ));
    }
    check_chart(chart)?;
    for (i, &(decision, calls)) in boxes.iter().enumerate() {
        check_shape(chart, i, decision, calls)?;
    }
    Ok(())
}

/// The `.gloss` files of `dir`, sorted.
fn programs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "gloss"))
        .collect();
    out.sort();
    out
}

/// Every feature's chart and SVG flowchart of every example and flowchart case, named
/// `FILE:FEATURE`.
pub fn all_charts() -> Vec<(String, TextChart, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = programs(&root.join("examples"));
    let files = files
        .into_iter()
        .chain(programs(&root.join("tests/flowchart_cases")));
    let mut out = Vec::new();
    for path in files {
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        let text = std::fs::read_to_string(&path).unwrap();
        let (diags, checked) = gloss::check_program(&text);
        let checked = checked.unwrap_or_else(|| panic!("{name} does not check: {diags:?}"));
        let svgs = checked.flowcharts(&name);
        assert_eq!(svgs.len(), checked.text_charts().len(), "{name}");
        for (chart, (_, svg)) in checked.text_charts().into_iter().zip(svgs) {
            out.push((format!("{name}:{}", chart.feature), chart, svg));
        }
    }
    out
}

/// Compares `charts` (`(NAME, text)`; the golden is `dir/NAME.txt`) with the goldens of `dir`.
/// Every difference is reported together. With `bless` set it writes every golden and then
/// returns `Err` (a bless run never passes); it never deletes one, so a golden with no chart
/// is a `stale golden` failure either way.
pub fn check_goldens(dir: &Path, charts: &[(String, String)], bless: bool) -> Result<(), String> {
    let mut problems = Vec::new();
    for (name, got) in charts {
        let file = format!("{name}.txt");
        if bless {
            std::fs::write(dir.join(&file), got).unwrap();
        } else {
            match std::fs::read_to_string(dir.join(&file)) {
                Ok(want) => problems.extend(first_difference(&file, got, &want)),
                Err(_) => problems.push(format!("{file}: missing golden")),
            }
        }
    }
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".txt"))
        .filter(|n| !charts.iter().any(|(c, _)| format!("{c}.txt") == *n))
        .collect();
    names.sort();
    problems.extend(names.iter().map(|n| format!("stale golden: {n}")));
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    if bless {
        return Err(format!(
            "blessed {} goldens, rerun without GLOSS_BLESS",
            charts.len()
        ));
    }
    Ok(())
}
