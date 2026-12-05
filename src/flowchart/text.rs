//! The text-art flowchart (D83): the layout's pixel coordinates mapped to terminal cells (P16).

use super::graph::{Graph, Shape};
use super::layout::Layout;
use std::collections::BTreeMap;

/// Pixels a terminal column stands for.
pub(super) const COL_PX: i32 = 9;
/// Pixels a terminal row stands for.
pub(super) const ROW_PX: i32 = 20;

/// `cell(to) >= cell(from) + cells`, both in pixel coordinates of the same axis.
#[derive(Clone, Copy)]
pub(super) struct Need {
    pub from: i32,
    pub to: i32,
    pub cells: i32,
}

/// Rank compression with minimum spans (P16): the first value is cell 0, each next distinct value
/// is `max(1, round(delta / unit))` cells after the previous one (halves round up), and a cell is
/// raised to meet every `Need` ending at it, in one pass in sorted order, so later cells move too.
pub(super) fn axis(values: &[i32], unit: i32, needs: &[Need]) -> BTreeMap<i32, i32> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    debug_assert!(
        needs.iter().all(|n| sorted.binary_search(&n.to).is_ok()),
        "a need ends at a coordinate that is not a value"
    );
    let mut cells: BTreeMap<i32, i32> = BTreeMap::new();
    let mut prev: Option<(i32, i32)> = None;
    for &v in &sorted {
        // Saturating, so that absurd coordinates give a wrong chart, not an overflow.
        let mut cell = match prev {
            None => 0,
            Some((pv, pc)) => {
                pc.saturating_add((v.saturating_sub(pv).saturating_add(unit / 2) / unit).max(1))
            }
        };
        for n in needs.iter().filter(|n| n.to == v) {
            let from = cells.get(&n.from);
            debug_assert!(
                from.is_some(),
                "a need starts at a coordinate not yet mapped"
            );
            cell = cell.max(from.copied().unwrap_or(0).saturating_add(n.cells));
        }
        cells.insert(v, cell);
        prev = Some((v, cell));
    }
    cells
}

/// The cell grid a chart is drawn into: glyphs, line bits (task 14), locked cells, and the count
/// of writes that hit a locked or non-blank cell (P17).
pub(super) struct Canvas {
    pub w: usize,
    pub h: usize,
    pub ch: Vec<char>,
    pub mask: Vec<u8>,
    pub locked: Vec<bool>,
    pub conflicts: usize,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Canvas {
        Canvas {
            w,
            h,
            ch: vec![' '; w * h],
            mask: vec![0; w * h],
            locked: vec![false; w * h],
            conflicts: 0,
        }
    }

    /// Writes a box cell: a locked or non-blank cell is left alone and counted as a conflict.
    pub fn put(&mut self, col: usize, row: usize, c: char) {
        if col >= self.w || row >= self.h {
            debug_assert!(false, "a write outside the canvas");
            return;
        }
        let i = row * self.w + col;
        if self.locked[i] || self.ch[i] != ' ' {
            self.conflicts += 1;
        } else {
            self.ch[i] = c;
            self.locked[i] = true;
        }
    }

    /// ORs line cells in (P17): a locked cell or non-blank text is a conflict and left alone.
    pub fn line(&mut self, cells: &[(usize, usize, u8)]) {
        for &(col, row, m) in cells {
            if col >= self.w || row >= self.h {
                debug_assert!(false, "a write outside the canvas");
                continue;
            }
            let i = row * self.w + col;
            if self.locked[i] || (self.ch[i] != ' ' && self.mask[i] == 0) {
                self.conflicts += 1;
            } else {
                self.mask[i] |= m;
                self.ch[i] = glyph(self.mask[i]);
            }
        }
    }

    /// Writes an arrowhead over a blank or line cell and locks it (P17); the same head again is
    /// fine, anything else locked or any text is a conflict.
    pub fn head(&mut self, col: usize, row: usize, c: char) {
        if col >= self.w || row >= self.h {
            debug_assert!(false, "a write outside the canvas");
            return;
        }
        let i = row * self.w + col;
        if self.locked[i] && self.ch[i] == c {
            return;
        }
        if self.locked[i] || (self.ch[i] != ' ' && self.mask[i] == 0) {
            self.conflicts += 1;
        } else {
            self.ch[i] = c;
            self.locked[i] = true;
        }
    }

    /// The rows, right-trimmed, each ending in a newline.
    #[cfg(test)]
    pub fn text(&self) -> String {
        rows_text(&self.ch, self.w)
    }
}

fn rows_text(cells: &[char], width: usize) -> String {
    let rows = cells.chunks(width.max(1));
    rows.map(|r| r.iter().collect::<String>().trim_end().to_string() + "\n")
        .collect()
}

/// One feature's flowchart as terminal cells (P18): boxes and arrows as drawn, and the cells.
#[derive(Clone, Debug)]
pub struct TextChart {
    /// The feature's name, raw.
    pub feature: String,
    pub width: usize,
    pub height: usize,
    /// Row-major, `width * height` of them.
    pub cells: Vec<char>,
    pub boxes: Vec<ChartBox>,
    pub arrows: Vec<ChartArrow>,
    /// Writes that hit a box cell, a locked head or text (0 for every example).
    pub conflicts: usize,
}

impl TextChart {
    /// The rows right-trimmed, each ending in a newline.
    pub fn text(&self) -> String {
        rows_text(&self.cells, self.width)
    }

    /// The cell at `col`, `row`; a blank outside the chart.
    pub fn cell(&self, col: usize, row: usize) -> char {
        if col >= self.width || row >= self.height {
            return ' ';
        }
        self.cells[row * self.width + col]
    }

    /// The boxes a cursor lights (P15): on an end cursor the end box, otherwise every box of
    /// that line but the end box.
    pub fn lit(&self, line: u32, end: bool) -> Vec<usize> {
        let on = |b: &ChartBox| if end { b.end } else { !b.end && b.line == line };
        let boxes = self.boxes.iter().enumerate();
        boxes.filter(|(_, b)| on(b)).map(|(i, _)| i).collect()
    }
}

/// The chart of a feature's graph and layout.
pub(super) fn chart(feature: &str, g: &Graph, l: &Layout) -> TextChart {
    let (c, boxes, arrows) = draw(g, l);
    TextChart {
        feature: feature.to_string(),
        width: c.w,
        height: c.h,
        cells: c.ch,
        boxes,
        arrows,
        conflicts: c.conflicts,
    }
}

pub(super) const N: u8 = 1;
pub(super) const E: u8 = 2;
pub(super) const S: u8 = 4;
pub(super) const W: u8 = 8;

/// The glyph of a line cell's bits (P17).
pub(super) fn glyph(mask: u8) -> char {
    match mask & 15 {
        0 => ' ',
        m if m == N || m == S || m == N | S => '│',
        m if m == E || m == W || m == E | W => '─',
        m if m == S | E => '┌',
        m if m == S | W => '┐',
        m if m == N | E => '└',
        m if m == N | W => '┘',
        m if m == N | S | E => '├',
        m if m == N | S | W => '┤',
        m if m == E | W | S => '┬',
        m if m == E | W | N => '┴',
        _ => '┼',
    }
}

/// The bit of the step from one cell to the next one over.
fn toward(from: (i32, i32), to: (i32, i32)) -> u8 {
    debug_assert!(from != to, "no step between a cell and itself");
    match ((to.0 - from.0).signum(), (to.1 - from.1).signum()) {
        (1, _) => E,
        (-1, _) => W,
        (_, 1) => S,
        _ => N,
    }
}

/// The line cells of one route as `(col, row, mask)` (P17): none on the two borders; the last
/// cell has only the bit toward its start, and task 15 makes it the head.
pub(super) fn route_cells(
    route: &[(i32, i32)],
    cols: &BTreeMap<i32, i32>,
    rows: &BTreeMap<i32, i32>,
) -> Vec<(usize, usize, u8)> {
    let mut pts: Vec<(i32, i32)> = route.iter().map(|p| (cols[&p.0], rows[&p.1])).collect();
    pts.dedup();
    let mut path: Vec<(i32, i32)> = pts.first().copied().into_iter().collect();
    for w in pts.windows(2) {
        debug_assert!(w[0].0 == w[1].0 || w[0].1 == w[1].1, "a diagonal segment");
        let mut at = w[0];
        while at != w[1] {
            at = (
                at.0 + (w[1].0 - at.0).signum(),
                at.1 + (w[1].1 - at.1).signum(),
            );
            path.push(at);
        }
    }
    let mut cells = Vec::new();
    for i in 1..path.len().saturating_sub(1) {
        let mut mask = toward(path[i], path[i - 1]);
        if i + 2 < path.len() {
            mask |= toward(path[i], path[i + 1]);
        }
        cells.push((path[i].0 as usize, path[i].1 as usize, mask));
    }
    cells
}

/// A box as drawn: `w` and `h` count cells, borders included.
#[derive(Clone, Debug)]
pub struct ChartBox {
    pub line: u32,
    pub end: bool,
    pub col: usize,
    pub row: usize,
    pub w: usize,
    pub h: usize,
    pub label: Vec<String>,
}

/// Draws a box (P17, X12): every cell is written once; a decision's two outer corner cells of its
/// first and last rows stay blank and unlocked. Label chars are put through as given: cleaning is
/// the graph's job (its labels went through `spell_invisible`), and the grid cleans on copy.
pub(super) fn draw_box(c: &mut Canvas, b: &ChartBox, shape: Shape, calls: bool) {
    let label: Vec<Vec<char>> = b.label.iter().map(|l| l.chars().collect()).collect();
    let decision = shape == Shape::Decision;
    // The upper middle interior row of the box as placed (X12).
    let tip_row = 1 + b.h.saturating_sub(3) / 2;
    let side = if calls { '║' } else { '│' };
    for r in 0..b.h {
        for k in 0..b.w {
            let (first, last) = (r == 0, r + 1 == b.h);
            let (left, right) = (k == 0, k + 1 == b.w);
            let edge = left || right;
            let ch = if decision && (first || last) {
                match (left || right, k == 1, k + 2 == b.w) {
                    (true, _, _) => continue,
                    (_, true, _) => {
                        if first {
                            '╱'
                        } else {
                            '╲'
                        }
                    }
                    (_, _, true) => {
                        if first {
                            '╲'
                        } else {
                            '╱'
                        }
                    }
                    _ => '─',
                }
            } else if decision && edge {
                match (r == tip_row, left) {
                    (true, true) => '<',
                    (true, false) => '>',
                    _ => '│',
                }
            } else if decision && calls && r == tip_row && (k == 1 || k + 2 == b.w) {
                '║'
            } else if first || last {
                match (left, right, first) {
                    (true, _, true) => '┌',
                    (_, true, true) => '┐',
                    (true, _, false) => '└',
                    (_, true, false) => '┘',
                    _ => '─',
                }
            } else if edge {
                side
            } else {
                let at = |l: &Vec<char>| l.get(k.wrapping_sub(2)).copied();
                label.get(r - 1).and_then(at).unwrap_or(' ')
            };
            c.put(b.col + k, b.row + r, ch);
        }
    }
}

fn label_width(label: &[String]) -> usize {
    label.iter().map(|l| l.chars().count()).max().unwrap_or(0)
}

/// The column and row needs of every box (P16): `label width + 3` columns and `lines + 1` rows
/// from edge to edge.
pub(super) fn boxes(g: &Graph, l: &Layout) -> (Vec<Need>, Vec<Need>) {
    let (mut cols, mut rows) = (Vec::new(), Vec::new());
    for (n, r) in g.nodes.iter().zip(&l.boxes) {
        let need = |from, to, cells: usize| Need {
            from,
            to,
            cells: cells as i32,
        };
        cols.push(need(r.x, r.x + r.w, label_width(&n.label) + 3));
        rows.push(need(r.y, r.y + r.h, n.label.len() + 1));
    }
    (cols, rows)
}

/// The needs of the routes (P16): the last vertex is at least 2 cells from the corner or start
/// before it, on the axis of the last segment, so a line cell is left for the head.
pub(super) fn route_needs(l: &Layout) -> (Vec<Need>, Vec<Need>) {
    let (mut cols, mut rows) = (Vec::new(), Vec::new());
    for r in &l.routes {
        let [.., a, b] = r.as_slice() else { continue };
        let (list, p, q) = if a.0 == b.0 {
            (&mut rows, a.1, b.1)
        } else {
            (&mut cols, a.0, b.0)
        };
        if p != q {
            list.push(Need {
                from: p.min(q),
                to: p.max(q),
                cells: 2,
            });
        }
    }
    (cols, rows)
}

/// The needs of the arrows' words (P16): the next distinct x after a word's origin is at least
/// `len + 2` columns right of it, and for an arrow that leaves downward the next distinct y after
/// its start is at least 2 rows below. `xs` and `ys` are every coordinate of the axis.
pub(super) fn label_needs(g: &Graph, l: &Layout, xs: &[i32], ys: &[i32]) -> (Vec<Need>, Vec<Need>) {
    let (mut cols, mut rows) = (Vec::new(), Vec::new());
    let next = |all: &[i32], v: i32| all.iter().copied().filter(|&a| a > v).min();
    for (a, r) in g.arrows.iter().zip(&l.routes) {
        let (Some(word), [first, rest @ ..]) = (a.kind.label(), r.as_slice()) else {
            continue;
        };
        if let Some(to) = next(xs, first.0) {
            let cells = word.chars().count() as i32 + 2;
            cols.push(Need {
                from: first.0,
                to,
                cells,
            });
        }
        let down = rest
            .first()
            .is_some_and(|p| p.0 == first.0 && p.1 > first.1);
        if let (true, Some(to)) = (down, next(ys, first.1)) {
            rows.push(Need {
                from: first.1,
                to,
                cells: 2,
            });
        }
    }
    (cols, rows)
}

/// The column and row maps of the whole chart: box edges and route vertices, with every need.
pub(super) fn axes(g: &Graph, l: &Layout) -> (BTreeMap<i32, i32>, BTreeMap<i32, i32>) {
    let (mut col_needs, mut row_needs) = boxes(g, l);
    let (rc, rr) = route_needs(l);
    col_needs.extend(rc);
    row_needs.extend(rr);
    let vertices = l.routes.iter().flatten();
    let mut xs: Vec<i32> = l.boxes.iter().flat_map(|r| [r.x, r.x + r.w]).collect();
    let mut ys: Vec<i32> = l.boxes.iter().flat_map(|r| [r.y, r.y + r.h]).collect();
    xs.extend(vertices.clone().map(|p| p.0));
    ys.extend(vertices.map(|p| p.1));
    let (wc, wr) = label_needs(g, l, &xs, &ys);
    col_needs.extend(wc);
    row_needs.extend(wr);
    (axis(&xs, COL_PX, &col_needs), axis(&ys, ROW_PX, &row_needs))
}

/// Every box at the cells the axes give it, in node order. A decision is at least `label + 4`
/// wide (X12).
#[cfg(test)]
pub(super) fn place(g: &Graph, l: &Layout) -> Vec<ChartBox> {
    let (cols, rows) = axes(g, l);
    place_on(g, l, &cols, &rows)
}

/// `place` on axes already computed, so `draw` ranks the chart once.
fn place_on(
    g: &Graph,
    l: &Layout,
    cols: &BTreeMap<i32, i32>,
    rows: &BTreeMap<i32, i32>,
) -> Vec<ChartBox> {
    let span = |m: &BTreeMap<i32, i32>, a: i32, z: i32| (m[&z] - m[&a]) as usize + 1;
    let mut out = Vec::new();
    for (n, r) in g.nodes.iter().zip(&l.boxes) {
        let w = span(cols, r.x, r.x + r.w);
        let h = span(rows, r.y, r.y + r.h);
        // `boxes` already needs these spans of every box, so no clamp is applied (X12).
        debug_assert!(w >= label_width(&n.label) + 4 && h >= n.label.len() + 2);
        out.push(ChartBox {
            line: n.line,
            end: n.shape == Shape::End,
            col: cols[&r.x] as usize,
            row: rows[&r.y] as usize,
            w,
            h,
            label: n.label.clone(),
        });
    }
    out
}

/// An arrow as drawn: its line cells in order (the last is the head), and its word with the
/// column and row it starts at.
#[derive(Clone, Debug)]
pub struct ChartArrow {
    pub from: usize,
    pub to: usize,
    pub cells: Vec<(usize, usize)>,
    pub head: (usize, usize),
    pub label: Option<(String, usize, usize)>,
}

/// The head of an arrow whose last cell has the one bit toward its start (P17).
fn head_glyph(last: u8) -> char {
    match last {
        N => '▼',
        S => '▲',
        W => '▶',
        _ => '◀',
    }
}

/// Every box, route and word drawn on a canvas sized for all of them (loop lanes run past the
/// boxes).
pub(super) fn draw(g: &Graph, l: &Layout) -> (Canvas, Vec<ChartBox>, Vec<ChartArrow>) {
    let (cols, rows) = axes(g, l);
    let boxes = place_on(g, l, &cols, &rows);
    let routes: Vec<_> = l
        .routes
        .iter()
        .map(|r| route_cells(r, &cols, &rows))
        .collect();
    let (mut arrows, mut lines) = (Vec::new(), Vec::new());
    for ((a, route), cells) in g.arrows.iter().zip(&l.routes).zip(&routes) {
        let (Some(first), Some(last)) = (cells.first(), cells.last()) else {
            debug_assert!(false, "a route has at least its head's cell");
            continue;
        };
        let at = (rows[&route[0].1] as usize + 1, first.0 + 1);
        arrows.push(ChartArrow {
            from: a.from,
            to: a.to,
            cells: cells.iter().map(|c| (c.0, c.1)).collect(),
            head: (last.0, last.1),
            label: a.kind.label().map(|w| (w.to_string(), at.1, at.0)),
        });
        lines.push((cells, last.2));
    }
    let w = boxes.iter().map(|b| b.col + b.w);
    let h = boxes.iter().map(|b| b.row + b.h);
    let (cells, words) = (
        arrows.iter().flat_map(|a| a.cells.iter()),
        arrows.iter().filter_map(|a| a.label.as_ref()),
    );
    let w = w.chain(cells.clone().map(|c| c.0 + 2));
    let w = w.chain(words.clone().map(|k| k.1 + k.0.chars().count()));
    let h = h
        .chain(cells.map(|c| c.1 + 2))
        .chain(words.map(|k| k.2 + 1));
    let mut c = Canvas::new(w.max().unwrap_or(0), h.max().unwrap_or(0));
    for (b, n) in boxes.iter().zip(&g.nodes) {
        draw_box(&mut c, b, n.shape, n.calls);
    }
    for (cells, last) in &lines {
        let n = cells.len() - 1;
        c.line(&cells[..n]);
        c.head(cells[n].0, cells[n].1, head_glyph(*last));
    }
    for (word, col, row) in arrows.iter().filter_map(|a| a.label.as_ref()) {
        for (k, ch) in word.chars().enumerate() {
            c.put(col + k, *row, ch);
        }
    }
    (c, boxes, arrows)
}

#[cfg(test)]
fn render_boxes(text: &str) -> String {
    let g = super::test_support::graph_of(text);
    let placed = place(&g, &super::layout::layout(&g));
    let w = placed.iter().map(|b| b.col + b.w).max().unwrap_or(0);
    let h = placed.iter().map(|b| b.row + b.h).max().unwrap_or(0);
    let mut c = Canvas::new(w, h);
    for (b, n) in placed.iter().zip(&g.nodes) {
        draw_box(&mut c, b, n.shape, n.calls);
    }
    assert_eq!(c.conflicts, 0);
    c.text()
}

#[cfg(test)]
mod tests {
    use super::super::layout::layout;
    use super::super::test_support::graph_of;
    use super::*;

    fn chart_box(label: &[&str]) -> ChartBox {
        let lw = label.iter().map(|l| l.chars().count()).max().unwrap_or(0);
        ChartBox {
            line: 1,
            end: false,
            col: 0,
            row: 0,
            w: lw + 4,
            h: label.len() + 2,
            label: label.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn draw_one(shape: Shape, calls: bool, label: &[&str]) -> String {
        let b = chart_box(label);
        let mut c = Canvas::new(b.w, b.h);
        draw_box(&mut c, &b, shape, calls);
        assert_eq!(c.conflicts, 0);
        c.text()
    }

    #[test]
    fn a_step_box_is_a_rectangle() {
        let want = "┌────────┐\n│ show 1 │\n└────────┘\n";
        assert_eq!(draw_one(Shape::Step, false, &["show 1"]), want);
    }

    #[test]
    fn a_call_has_bars_for_sides() {
        let want = "┌───────┐\n║ run f ║\n└───────┘\n";
        assert_eq!(draw_one(Shape::Step, true, &["run f"]), want);
    }

    #[test]
    fn a_tall_decision_has_its_tips_on_the_middle_interior_row() {
        // The box as placed, two rows taller than its label needs: three interior rows.
        let mut b = chart_box(&["if x"]);
        b.h += 2;
        let mut c = Canvas::new(b.w, b.h);
        draw_box(&mut c, &b, Shape::Decision, false);
        let want = " ╱────╲\n│ if x │\n<      >\n│      │\n ╲────╱\n";
        assert_eq!(c.text(), want);
    }

    #[test]
    fn a_decision_has_pointed_ends() {
        let want = " ╱────╲\n< if x >\n ╲────╱\n";
        assert_eq!(draw_one(Shape::Decision, false, &["if x"]), want);
    }

    #[test]
    fn a_two_line_label_makes_a_taller_box() {
        let want = "┌─────┐\n│ a   │\n│ bcd │\n└─────┘\n";
        assert_eq!(draw_one(Shape::Step, false, &["a", "bcd"]), want);
    }

    #[test]
    fn a_two_line_decision_has_its_tips_on_the_middle_row() {
        // Two interior rows: the tips are on the upper one (X12).
        let want = " ╱───╲\n< a   >\n│ bcd │\n ╲───╱\n";
        assert_eq!(draw_one(Shape::Decision, false, &["a", "bcd"]), want);
    }

    #[test]
    fn a_calling_decision_has_bars_beside_its_tips() {
        let want = " ╱────╲\n<║if x║>\n ╲────╱\n";
        assert_eq!(draw_one(Shape::Decision, true, &["if x"]), want);
    }

    #[test]
    fn start_and_end_boxes_are_rectangles_too() {
        let want = "┌───────┐\n│ start │\n└───────┘\n";
        assert_eq!(draw_one(Shape::Start, false, &["start"]), want);
        let want = "┌─────┐\n│ end │\n└─────┘\n";
        assert_eq!(draw_one(Shape::End, false, &["end"]), want);
    }

    #[test]
    fn box_sizes_follow_the_needs() {
        let g = graph_of("feature start\n  show 1\n  show 2\n");
        let boxes = place(&g, &layout(&g));
        assert_eq!(boxes.len(), g.nodes.len());
        for b in &boxes {
            assert!(b.w >= label_width(&b.label) + 4 && b.h >= b.label.len() + 2);
        }
        for (i, a) in boxes.iter().enumerate() {
            for z in &boxes[i + 1..] {
                let apart = a.row + a.h <= z.row || z.row + z.h <= a.row;
                assert!(apart || a.col + a.w <= z.col || z.col + z.w <= a.col);
            }
        }
        let text = render_boxes("feature start\n  show 1\n  show 2\n");
        assert_eq!(text.matches("│ show 2 │").count(), 1);
        assert_eq!(text.matches('┌').count(), 4);
    }

    #[test]
    fn a_box_cell_is_never_overwritten() {
        let first = chart_box(&["abc"]);
        let mut c = Canvas::new(first.w, first.h);
        draw_box(&mut c, &first, Shape::Step, false);
        let before = c.text();
        draw_box(&mut c, &chart_box(&["xyz"]), Shape::Step, true);
        // Every one of the 7 x 3 cells of the first box is hit once.
        assert_eq!(c.conflicts, 21);
        assert_eq!(c.text(), before);
    }

    #[test]
    fn a_three_line_decision_has_its_tips_on_the_middle_line() {
        let want = " ╱─╲\n│ a │\n< b >\n│ c │\n ╲─╱\n";
        assert_eq!(draw_one(Shape::Decision, false, &["a", "b", "c"]), want);
    }

    #[test]
    fn boxes_need_label_width_plus_3_columns_and_lines_plus_1_rows() {
        let g = graph_of("feature start\n  show 1,\n    2\n");
        let l = layout(&g);
        let (cols, rows) = boxes(&g, &l);
        assert_eq!((cols.len(), rows.len()), (g.nodes.len(), g.nodes.len()));
        let r = l.boxes[1];
        assert_eq!(g.nodes[1].label.len(), 2);
        let (c, w) = (cols[1], rows[1]);
        assert_eq!(
            (c.from, c.to, c.cells),
            (r.x, r.x + r.w, label_width(&g.nodes[1].label) as i32 + 3)
        );
        assert_eq!((w.from, w.to, w.cells), (r.y, r.y + r.h, 3));
    }

    #[test]
    fn the_needs_not_the_clamps_set_a_boxes_cells() {
        let g = graph_of("feature start\n  show 1\n  show 2\n");
        let mut l = layout(&g);
        // Squeeze box 1 to 9 x 5 px and put box 2's edges just past it: only the needs keep room.
        l.boxes[1].w = 9;
        l.boxes[1].h = 5;
        l.boxes[2].x = l.boxes[1].x + 20;
        l.boxes[2].y = l.boxes[1].y + 10;
        let b = place(&g, &l);
        assert!(b[2].col > b[1].col + 6 + 3, "{b:?}");
        assert!(b[2].row > b[1].row + 2, "{b:?}");
    }

    #[test]
    fn a_decision_is_placed_with_pointed_ends_and_room_for_its_label() {
        let src = "feature start\n  if 1 is 1\n    show 1\n";
        let g = graph_of(src);
        let b = place(&g, &layout(&g));
        let d = g
            .nodes
            .iter()
            .position(|n| n.shape == Shape::Decision)
            .unwrap();
        assert!(b[d].w >= label_width(&b[d].label) + 4);
        let text = render_boxes(src);
        assert_eq!(
            (text.matches('╱').count(), text.matches('╲').count()),
            (2, 2)
        );
        let tip = text.lines().find(|l| l.contains('<')).unwrap();
        assert!(tip.starts_with("< ") && tip.ends_with(" >"), "{tip}");
    }

    #[test]
    fn the_glyph_table_is_complete() {
        let want = [
            (0, ' '),
            (N, '│'),
            (S, '│'),
            (E, '─'),
            (W, '─'),
            (N | S, '│'),
            (E | W, '─'),
            (S | E, '┌'),
            (S | W, '┐'),
            (N | E, '└'),
            (N | W, '┘'),
            (N | S | E, '├'),
            (N | S | W, '┤'),
            (E | W | S, '┬'),
            (E | W | N, '┴'),
            (N | E | S | W, '┼'),
        ];
        for (m, c) in want {
            assert_eq!(glyph(m), c, "{m:04b}");
        }
    }

    fn map(pairs: &[(i32, i32)]) -> BTreeMap<i32, i32> {
        pairs.iter().copied().collect()
    }

    #[test]
    fn a_straight_drop_has_cells_between_the_borders_only() {
        let cells = route_cells(
            &[(50, 40), (50, 100)],
            &map(&[(50, 5)]),
            &map(&[(40, 4), (100, 8)]),
        );
        assert_eq!(cells, [(5, 5, N | S), (5, 6, N | S), (5, 7, N)]);
    }

    #[test]
    fn a_corner_has_the_bits_of_both_segments() {
        let (cols, rows) = (map(&[(0, 1), (90, 3)]), map(&[(0, 2), (40, 4)]));
        let cells = route_cells(&[(0, 0), (0, 40), (90, 40)], &cols, &rows);
        assert_eq!(cells, [(1, 3, N | S), (1, 4, N | E), (2, 4, W)]);
        // Going left and up: the corner joins south and west.
        let cells = route_cells(&[(90, 40), (0, 40), (0, 0)], &cols, &rows);
        assert_eq!(cells, [(2, 4, E | W), (1, 4, E | N), (1, 3, S)]);
    }

    #[test]
    fn two_routes_that_cross_make_a_plus_and_two_that_join_make_a_tee() {
        let mut c = Canvas::new(5, 5);
        c.line(&[(2, 1, N | S), (2, 2, N | S), (2, 3, N | S)]);
        c.line(&[(1, 2, E | W), (2, 2, E | W), (3, 2, E | W)]);
        assert_eq!((c.ch[2 * 5 + 2], c.conflicts), ('┼', 0));
        let mut c = Canvas::new(5, 5);
        c.line(&[(2, 1, N | S), (2, 2, N | S), (2, 3, N | S)]);
        c.line(&[(2, 2, E), (3, 2, E | W)]);
        assert_eq!(
            (c.ch[2 * 5 + 2], c.ch[2 * 5 + 3], c.conflicts),
            ('├', '─', 0)
        );
    }

    #[test]
    fn a_line_over_a_box_cell_or_text_is_a_conflict() {
        let b = chart_box(&["a"]);
        let mut c = Canvas::new(8, 5);
        draw_box(&mut c, &b, Shape::Step, false);
        let before = c.text();
        c.line(&[(0, 1, N | S)]);
        assert_eq!((c.conflicts, c.text()), (1, before));
        c.ch[4 * 8 + 7] = 'x';
        c.line(&[(7, 4, E | W)]);
        assert_eq!((c.conflicts, c.ch[4 * 8 + 7]), (2, 'x'));
    }

    /// The canvas of a program with its boxes and every route drawn, and each route's cells.
    type Drawn = (Canvas, Vec<ChartBox>, Vec<Vec<(usize, usize, u8)>>);

    fn drawn(src: &str) -> Drawn {
        let g = graph_of(src);
        let l = layout(&g);
        let (cols, rows) = axes(&g, &l);
        let placed = place(&g, &l);
        let routes: Vec<_> = l
            .routes
            .iter()
            .map(|r| route_cells(r, &cols, &rows))
            .collect();
        let cells = routes.iter().flatten();
        let w = placed.iter().map(|b| b.col + b.w);
        let h = placed.iter().map(|b| b.row + b.h);
        let w = w.chain(cells.clone().map(|c| c.0 + 2)).max().unwrap_or(0);
        let h = h.chain(cells.map(|c| c.1 + 2)).max().unwrap_or(0);
        let mut c = Canvas::new(w, h);
        for (b, n) in placed.iter().zip(&g.nodes) {
            draw_box(&mut c, b, n.shape, n.calls);
        }
        for r in &routes {
            c.line(r);
        }
        (c, placed, routes)
    }

    const CASES: [&str; 2] = [
        include_str!("../../tests/flowchart_cases/loops.gloss"),
        include_str!("../../tests/flowchart_cases/jumps.gloss"),
    ];

    #[test]
    fn drawn_routes_are_contiguous_joined_and_end_one_cell_off_a_box() {
        for src in CASES {
            let (c, _, routes) = drawn(src);
            assert!(routes.len() > 5);
            assert_eq!(c.conflicts, 0);
            for r in &routes {
                assert!(!r.is_empty(), "a route needs at least its head's cell");
                let at = |col: usize, row: usize| row * c.w + col;
                let step = |a: (usize, usize), b: (usize, usize)| match (
                    b.0 as i32 - a.0 as i32,
                    b.1 as i32 - a.1 as i32,
                ) {
                    (0, -1) => N,
                    (1, 0) => E,
                    (0, 1) => S,
                    (-1, 0) => W,
                    d => panic!("not adjacent: {d:?}"),
                };
                for (i, &(col, row, own)) in r.iter().enumerate() {
                    let (m, ch) = (c.mask[at(col, row)], c.ch[at(col, row)]);
                    assert_eq!(ch, glyph(m), "the glyph follows the mask");
                    let back = i.checked_sub(1).map(|p| step((col, row), (r[p].0, r[p].1)));
                    let fwd = r.get(i + 1).map(|n| step((col, row), (n.0, n.1)));
                    // Mutant: adjacent cells skipped (a gap) panics in step; an overwrite or a
                    // direction-only glyph drops a neighbour's bit here. The route's own
                    // mask is read, not the canvas's: a crossing route could add the bit.
                    for bit in back.into_iter().chain(fwd) {
                        assert_eq!(own & bit, bit, "{ch} at {col},{row}");
                    }
                    assert_eq!(m & own, own, "the canvas keeps the route's bits");
                    assert!(!c.locked[at(col, row)], "a line cell is not a box cell");
                }
                // The head's place: the last cell is straight into the border, which is a box
                // cell, and the first cell touches the source border. Mutant: a corner as the
                // last cell, or a cell missing before a border, fails here.
                let (lc, lr, lm) = r[r.len() - 1];
                let delta = |bit| match bit {
                    N => (0, -1),
                    E => (1, 0),
                    S => (0, 1),
                    _ => (-1, 0),
                };
                let opposite = |bit| match bit {
                    N => S,
                    E => W,
                    S => N,
                    _ => E,
                };
                let beyond = |cell: (usize, usize, u8), bit| {
                    let d = delta(bit);
                    at(
                        (cell.0 as i32 + d.0) as usize,
                        (cell.1 as i32 + d.1) as usize,
                    )
                };
                assert!(
                    c.locked[beyond((lc, lr, 0), opposite(lm))],
                    "the target border"
                );
                if r.len() > 1 {
                    let before = r[r.len() - 2].2;
                    assert_eq!(before & opposite(lm), opposite(lm), "head out of line");
                }
                // The first cell's bit that is not toward its successor faces the source.
                let first = r[0];
                let onward = r.get(1).map_or(0, |n| step((first.0, first.1), (n.0, n.1)));
                let from = first.2 & !onward;
                assert!(c.locked[beyond(first, from)], "the source border");
            }
        }
    }

    #[test]
    fn a_back_arrow_enters_the_left_border_on_an_interior_row() {
        let (_, boxes, arrows, _) = chart_of(CASES[0]);
        let mut back = 0;
        for a in &arrows {
            // A back arrow goes to a box above its source, or level with it.
            if boxes[a.to].row > boxes[a.from].row {
                continue;
            }
            let (col, row) = a.head;
            assert_eq!(a.cells.last(), Some(&a.head));
            let target = boxes
                .iter()
                .find(|b| b.col == col + 1 && b.row <= row && row < b.row + b.h)
                .expect("a box on the left border");
            assert!(std::ptr::eq(target, &boxes[a.to]), "{a:?}");
            assert!(
                target.row < row && row + 1 < target.row + target.h,
                "{row} {target:?}"
            );
            back += 1;
        }
        assert!(back > 0, "the loops case has back arrows");
    }

    fn chart_of(src: &str) -> (Canvas, Vec<ChartBox>, Vec<ChartArrow>, Layout) {
        let g = graph_of(src);
        let l = layout(&g);
        let (c, b, a) = draw(&g, &l);
        (c, b, a, l)
    }

    fn at(c: &Canvas, (col, row): (usize, usize)) -> char {
        c.ch[row * c.w + col]
    }

    #[test]
    fn a_two_box_chart_is_exact() {
        let (c, ..) = chart_of("feature start\n  show 1\n");
        // Hand-written from P17: three rectangles, one cell between each pair for the head.
        // (The start box reads `feature start`; boxes are centred on the arrows' column.)
        let want = "┌───────────────┐\n│ feature start │\n└───────────────┘\n        ▼\n   ┌────────┐\n   │ show 1 │\n   └────────┘\n        ▼\n     ┌─────┐\n     │ end │\n     └─────┘\n";
        assert_eq!((c.text().as_str(), c.conflicts), (want, 0));
    }

    #[test]
    fn a_decision_chart_has_its_labels_and_heads() {
        let (c, boxes, arrows, _) = chart_of("feature start\n  if 1 is 1\n    show 1\n");
        assert_eq!(c.conflicts, 0);
        let word = |a: &ChartArrow| a.label.clone().map(|l| l.0);
        let yes = arrows.iter().find(|a| word(a).as_deref() == Some("yes"));
        let no = arrows.iter().find(|a| word(a).as_deref() == Some("no"));
        let (yes, no) = (yes.expect("a yes arrow"), no.expect("a no arrow"));
        // `yes` leaves the bottom tip down: right of its first cell, one row below the start.
        let (word, col, row) = yes.label.clone().unwrap();
        assert_eq!((col, row), (yes.cells[0].0 + 1, yes.cells[0].1));
        assert_eq!(at(&c, (col, row)), word.chars().next().unwrap());
        assert_eq!(at(&c, yes.head), '▼');
        // `no` leaves the right tip: its first cell is right of the box, its word one row below.
        let d = boxes.iter().find(|b| b.label[0].starts_with("if")).unwrap();
        assert_eq!(no.cells[0].0, d.col + d.w);
        let (word, col, row) = no.label.clone().unwrap();
        assert_eq!((col, row), (no.cells[0].0 + 1, no.cells[0].1 + 1));
        assert_eq!(at(&c, (col, row)), 'n');
        assert_eq!(c.text().matches(&word).count(), 1);
        assert!("▼▲▶◀".contains(at(&c, no.head)));
    }

    #[test]
    fn heads_point_the_way_the_arrow_goes() {
        let mut seen = String::new();
        for src in CASES {
            let (c, _, arrows, l) = chart_of(src);
            for (a, route) in arrows.iter().zip(&l.routes) {
                let [.., p, q] = route.as_slice() else {
                    panic!()
                };
                let want = match ((q.0 - p.0).signum(), (q.1 - p.1).signum()) {
                    (0, 1) => '▼',
                    (0, -1) => '▲',
                    (1, 0) => '▶',
                    _ => '◀',
                };
                assert_eq!(at(&c, a.head), want, "{a:?}");
                assert!(c.locked[a.head.1 * c.w + a.head.0]);
                seen.push(want);
            }
        }
        // Mutant: every head a `▼` fails on the back arrows into a left border.
        assert!(seen.contains('▶') && seen.contains('▼'));
        // The cases draw no `▲` or `◀` (no route ends upward or leftward); `head_glyph`'s own
        // test pins those two.
    }

    #[test]
    fn labels_sit_on_blank_cells() {
        for src in CASES {
            let (c, _, arrows, _) = chart_of(src);
            assert_eq!(c.conflicts, 0);
            let words: Vec<_> = arrows.iter().filter_map(|a| a.label.as_ref()).collect();
            assert!(words.len() > 3);
            for (w, col, row) in words {
                let got: String = (0..w.len()).map(|k| at(&c, (col + k, *row))).collect();
                assert_eq!(&got, w);
            }
        }
    }

    #[test]
    fn a_label_has_room_after_its_origin() {
        let g = graph_of("feature start\n  if 1 is 1\n    show 1\n");
        let l = layout(&g);
        let xs: Vec<i32> = l.routes.iter().flatten().map(|p| p.0).collect();
        let ys: Vec<i32> = l.routes.iter().flatten().map(|p| p.1).collect();
        let (cols, rows) = label_needs(&g, &l, &xs, &ys);
        let words = g.arrows.iter().filter(|a| a.kind.label().is_some()).count();
        assert_eq!(words, 2);
        assert!(cols.iter().any(|n| n.cells == 5), "yes: 3 + 2");
        assert!(cols.iter().any(|n| n.cells == 4), "no: 2 + 2");
        assert!(cols.iter().all(|n| n.to > n.from));
        assert!(rows.iter().all(|n| n.cells == 2 && n.to > n.from));
        assert!(!rows.is_empty(), "the yes arrow leaves downward");
    }

    fn pairs(m: &BTreeMap<i32, i32>) -> Vec<(i32, i32)> {
        m.iter().map(|(a, b)| (*a, *b)).collect()
    }

    #[test]
    fn distant_values_scale_by_the_unit() {
        let m = axis(&[16, 106, 196], 9, &[]);
        assert_eq!(pairs(&m), [(16, 0), (106, 10), (196, 20)]);
    }

    #[test]
    fn close_values_never_share_a_cell() {
        assert_eq!(pairs(&axis(&[0, 4, 8], 9, &[])), [(0, 0), (4, 1), (8, 2)]);
        assert_eq!(pairs(&axis(&[0, 0, 9], 9, &[])), [(0, 0), (9, 1)]);
        assert_eq!(pairs(&axis(&[9, 0, 9, 0], 9, &[])), [(0, 0), (9, 1)]);
    }

    #[test]
    fn halves_round_up() {
        let at = |d| axis(&[0, d], 9, &[])[&d];
        assert_eq!((at(9), at(13), at(14), at(18), at(27)), (1, 1, 2, 2, 3));
        // 13.5 px is the half: 27 px on a 18 px unit (13.5 columns of 2) rounds up.
        assert_eq!(axis(&[0, 27], 18, &[])[&27], 2);
        assert_eq!(axis(&[0, 9], 18, &[])[&9], 1);
    }

    #[test]
    fn a_need_raises_a_cell_and_what_follows_moves_with_it() {
        let m = axis(
            &[0, 13, 26, 100],
            9,
            &[Need {
                from: 0,
                to: 26,
                cells: 5,
            }],
        );
        assert_eq!((m[&0], m[&13], m[&26], m[&100]), (0, 1, 5, 5 + 8));
    }

    #[test]
    fn needs_chain_in_one_pass() {
        let needs = [
            Need {
                from: 0,
                to: 5,
                cells: 3,
            },
            Need {
                from: 5,
                to: 10,
                cells: 3,
            },
        ];
        let m = axis(&[0, 5, 10], 9, &needs);
        assert_eq!((m[&0], m[&5], m[&10]), (0, 3, 6));
        // Listed in the other order, the result is the same: the pass is in sorted order.
        let m = axis(&[10, 0, 5], 9, &[needs[1], needs[0]]);
        assert_eq!((m[&0], m[&5], m[&10]), (0, 3, 6));
    }

    #[test]
    fn a_need_that_is_already_met_changes_nothing() {
        let m = axis(
            &[0, 90],
            9,
            &[Need {
                from: 0,
                to: 90,
                cells: 2,
            }],
        );
        assert_eq!(m[&90], 10);
    }

    #[test]
    fn the_mapping_preserves_order_and_equality() {
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move |m: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % m
        };
        for _ in 0..200 {
            let values: Vec<i32> = (0..1 + next(30)).map(|_| next(300) as i32).collect();
            let unit = [COL_PX, ROW_PX][next(2) as usize];
            let needs: Vec<Need> = (0..next(5))
                .map(|_| {
                    let (a, b) = (
                        values[next(values.len() as u64) as usize],
                        values[next(values.len() as u64) as usize],
                    );
                    Need {
                        from: a.min(b),
                        to: a.max(b),
                        cells: next(6) as i32,
                    }
                })
                .filter(|n| n.from < n.to)
                .collect();
            let m = axis(&values, unit, &needs);
            for &a in &values {
                for &b in &values {
                    assert_eq!(a.cmp(&b), m[&a].cmp(&m[&b]), "{values:?} {a} {b}");
                }
            }
            for n in &needs {
                assert!(m[&n.to] >= m[&n.from] + n.cells, "{values:?}");
            }
        }
    }

    #[test]
    fn real_rows_get_room_for_an_arrow() {
        let g = graph_of("feature start\n  show 1\n  show 2\n");
        let l = layout(&g);
        let mut boxes: Vec<_> = l.boxes.iter().collect();
        boxes.sort_by_key(|r| r.y);
        let mut ys = Vec::new();
        let mut needs = Vec::new();
        for w in boxes.windows(2) {
            let (bottom, top) = (w[0].y + w[0].h, w[1].y);
            assert_eq!(top - bottom, 24, "the gap between rows");
            ys.extend([bottom, top]);
            needs.push(Need {
                from: bottom,
                to: top,
                cells: 2,
            });
        }
        assert!(needs.len() > 1, "more than one row pair");
        // Without the needs a 24 px gap is one cell; with them it is two, for every pair.
        let plain = axis(&ys, ROW_PX, &[]);
        let m = axis(&ys, ROW_PX, &needs);
        for n in &needs {
            assert_eq!(plain[&n.to] - plain[&n.from], 1, "{} -> {}", n.from, n.to);
            assert_eq!(m[&n.to] - m[&n.from], 2, "{} -> {}", n.from, n.to);
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "not a value")]
    fn a_need_ending_outside_the_values_is_a_bug() {
        let need = Need {
            from: 0,
            to: 50,
            cells: 2,
        };
        axis(&[0, 10], 9, &[need]);
    }

    #[test]
    fn absurd_coordinates_do_not_overflow() {
        let m = axis(&[i32::MIN, 0, i32::MAX], 9, &[]);
        assert_eq!(m.len(), 3);
        assert!(m[&i32::MIN] <= m[&0] && m[&0] <= m[&i32::MAX]);
        let need = Need {
            from: 0,
            to: i32::MAX,
            cells: i32::MAX,
        };
        let m = axis(&[0, 5, i32::MAX], 9, &[need]);
        assert_eq!(m[&i32::MAX], i32::MAX);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "no step between")]
    fn a_step_from_a_cell_to_itself_is_a_bug() {
        toward((3, 4), (3, 4));
    }

    #[test]
    fn the_four_steps_are_the_four_bits() {
        assert_eq!(toward((3, 4), (4, 4)), E);
        assert_eq!(toward((3, 4), (2, 4)), W);
        assert_eq!(toward((3, 4), (3, 5)), S);
        assert_eq!(toward((3, 4), (3, 3)), N);
    }

    #[test]
    fn a_head_points_away_from_its_last_cells_line() {
        // The last cell has the one bit toward the route's start.
        assert_eq!(
            [N, S, W, E].map(head_glyph),
            ['\u{25bc}', '\u{25b2}', '\u{25b6}', '\u{25c0}']
        );
    }

    #[test]
    fn route_needs_ask_two_cells_on_the_axis_of_the_last_segment() {
        let g = graph_of("feature start\n  show 1\n");
        let mut l = layout(&g);
        l.routes = vec![
            // Last segment vertical: a row need, from the smaller y to the larger.
            vec![(0, 0), (30, 0), (30, 90)],
            // Last segment horizontal, leftward: a column need, still from the smaller x.
            vec![(5, 5), (80, 40), (20, 40)],
            // A last segment of no length, and a route of one point: no need.
            vec![(0, 0), (7, 7), (7, 7)],
            vec![(1, 1)],
            vec![],
        ];
        let (cols, rows) = route_needs(&l);
        let list = |v: &[Need]| {
            v.iter()
                .map(|n| (n.from, n.to, n.cells))
                .collect::<Vec<_>>()
        };
        assert_eq!(list(&rows), [(0, 90, 2)]);
        assert_eq!(list(&cols), [(20, 80, 2)]);
    }

    #[test]
    fn a_chart_has_no_trailing_blank_row() {
        for src in CASES.iter().copied().chain([
            "feature start\n  show 1\n",
            "feature start\n  if 1 is 1\n    show 1\n",
        ]) {
            let g = graph_of(src);
            let (c, ..) = draw(&g, &layout(&g));
            let last = c.ch[c.w * (c.h - 1)..].iter();
            assert!(last.into_iter().any(|&ch| ch != ' '), "{}", c.text());
        }
    }
}
