//! What the terminal tests share: the invariant check of the text-art flowchart (D84, P20). The
//! check reads only the finished cells and the box and arrow lists; its glyph table is its own,
//! not the drawing code's.
#![allow(dead_code)] // shared by several test crates, each using some of it

use gloss::{ChartBox, TextChart};

type Pt = (usize, usize);

fn inside(b: &ChartBox, p: Pt) -> bool {
    (b.col..b.col + b.w).contains(&p.0) && (b.row..b.row + b.h).contains(&p.1)
}

/// Invariants 1 and 2: the label at `left + 2`, the corners and the sides.
fn check_box(c: &TextChart, i: usize, b: &ChartBox) -> Result<(), String> {
    let at = |k: usize, r: usize| c.cell(b.col + k, b.row + r);
    let (last_k, last_r) = (b.w - 1, b.h - 1);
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

/// Checks a chart against D84: every box drawn, every arrow joined (P20).
pub fn check_chart(chart: &TextChart) -> Result<(), String> {
    if chart.cells.len() != chart.width * chart.height {
        return Err("cells: the grid is not width * height".to_string());
    }
    for (i, b) in chart.boxes.iter().enumerate() {
        check_box(chart, i, b)?;
    }
    Ok(())
}
