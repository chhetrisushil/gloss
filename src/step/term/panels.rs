//! Every panel of the screen: source, calls, condition, values, output and the chart
//! (P10, P11). The caller draws the border.

use super::grid::{Grid, Rect, Style};
use super::values::{Span, fit, spans};
use crate::flowchart::TextChart;
use crate::step::{Frame, Loc, Model, Root, Value};

/// The panel's inside: `r` less its one-cell border.
fn inner(r: Rect) -> Rect {
    Rect {
        col: r.col + 1,
        row: r.row + 1,
        w: r.w.saturating_sub(2),
        h: r.h.saturating_sub(2),
    }
}

/// P10: `G NNN TEXT` rows, paged. `cursor_line` is 1-based.
pub fn draw_source(g: &mut Grid, r: Rect, source: &[String], cursor_line: u32, waiting: &[u32]) {
    let r = inner(r);
    let (n, h) = (source.len(), r.h);
    if h == 0 {
        return;
    }
    let i = (cursor_line as usize).saturating_sub(1);
    let first = ((i / h) * h).min(n.saturating_sub(h));
    let digits = n.to_string().len().max(2);
    for (k, text) in source.iter().enumerate().skip(first).take(h) {
        let line = k as u32 + 1;
        let (mark, style) = if line == cursor_line {
            ('>', Style::Reverse)
        } else if waiting.contains(&line) {
            ('~', Style::Dim)
        } else {
            (' ', Style::Plain)
        };
        let row = r.row + k - first;
        g.put_clipped(
            r,
            row,
            &format!("{mark} {line:>digits$} {text}"),
            Style::Plain,
        );
        if style != Style::Plain {
            g.restyle(Rect { row, h: 1, ..r }, style);
        }
    }
}

/// P11: one row per frame, `>` before the top; `… K more` first when they do not fit.
pub fn draw_calls(g: &mut Grid, r: Rect, frames: &[Frame]) {
    let r = inner(r);
    let h = r.h;
    if h == 0 {
        return;
    }
    let (hidden, shown) = if frames.len() > h {
        let hidden = frames.len() - (h - 1);
        (hidden, &frames[hidden..])
    } else {
        (0, frames)
    };
    let mut row = r.row;
    if hidden > 0 {
        g.put_clipped(r, row, &format!("\u{2026} {hidden} more"), Style::Plain);
        row += 1;
    }
    for (k, f) in shown.iter().enumerate() {
        let mark = if hidden + k + 1 == frames.len() {
            "> "
        } else {
            "  "
        };
        let text = match f.call_line {
            Some(l) => format!("{mark}{}  (line {l})", f.feature),
            None => format!("{mark}{}", f.feature),
        };
        g.put_clipped(r, row + k, &text, Style::Plain);
    }
}

/// P11: the last rows that fit; an `ask` answer is `Answer`, a failed step ends in
/// `failure N: MESSAGE` in `Fail`.
pub fn draw_output(g: &mut Grid, r: Rect, model: &Model) {
    let r = inner(r);
    let mut lines: Vec<(String, Style)> = model
        .output
        .iter()
        .map(|o| {
            (
                o.text.clone(),
                if o.answer {
                    Style::Answer
                } else {
                    Style::Plain
                },
            )
        })
        .collect();
    if let Some(f) = &model.fail {
        lines.push((format!("failure {}: {}", f.failure, f.message), Style::Fail));
    }
    let from = lines.len().saturating_sub(r.h);
    for (k, (text, style)) in lines[from..].iter().enumerate() {
        g.put_clipped(r, r.row + k, text, *style);
    }
}

/// P11: `line L: TEXT`, then `NAME = VALUE, ... -> yes` (or `no`); the result stays when the
/// values are cut.
pub fn draw_condition(g: &mut Grid, r: Rect, model: &Model) {
    let r = inner(r);
    let Some(c) = &model.condition else {
        g.put_clipped(r, r.row, "no condition yet", Style::Plain);
        return;
    };
    g.put_clipped(
        r,
        r.row,
        &format!("line {}: {}", c.line, c.text),
        Style::Plain,
    );
    // A condition's values are never marked (`spans` gets no marks), so this Loc
    // is only a placeholder for the argument; its root names no real frame.
    let at = |name: &String| Loc {
        root: Root::Frame(0),
        name: name.clone(),
        path: vec![],
    };
    let mut all: Vec<Span> = Vec::new();
    for (i, (name, v)) in c.values.iter().enumerate() {
        let sep = if i > 0 { ", " } else { "" };
        all.push(Span {
            text: format!("{sep}{name} = "),
            style: Style::Plain,
        });
        all.extend(spans(v, &at(name), &[]));
    }
    let tail = format!(" -> {}", if c.result { "yes" } else { "no" });
    let room = r.w.saturating_sub(tail.chars().count());
    let mut row = fit(all, room);
    row.push(Span {
        text: tail,
        style: Style::Plain,
    });
    put_spans(g, r, r.row + 1, r.col, &row);
}

/// Put `spans` from `col` on `row`, never past the right edge of `r` and never on a row
/// outside it. The text goes through `Grid::put`, which cleans it.
fn put_spans(g: &mut Grid, r: Rect, row: usize, col: usize, spans: &[Span]) {
    if row < r.row || row >= r.row + r.h {
        return;
    }
    let mut col = col;
    for s in spans {
        let room = (r.col + r.w).saturating_sub(col);
        let text: String = s.text.chars().take(room).collect();
        col += g.put(col, row, &text, s.style);
    }
}

/// P11: the top frame's variables, then every table, one row each. Rows past the panel become
/// `… K more` on the last visible row.
pub fn draw_values(g: &mut Grid, r: Rect, model: &Model) {
    let r = inner(r);
    if r.h == 0 {
        return;
    }
    let top = model.frames.len().saturating_sub(1);
    let vars = model.frames.last().map_or(&[][..], |f| &f.vars[..]);
    let loc = |root, name: &String| Loc {
        root,
        name: name.clone(),
        path: vec![],
    };
    let entries: Vec<(String, &Value, Loc)> = vars
        .iter()
        .map(|(n, v)| (format!("{n} = "), v, loc(Root::Frame(top), n)))
        .chain(
            model
                .tables
                .iter()
                .enumerate()
                .map(|(i, (n, v))| (format!("{n} (table) = "), v, loc(Root::Table(i), n))),
        )
        .collect();
    let shown = if entries.len() > r.h { r.h - 1 } else { r.h };
    for (k, (label, v, at)) in entries.iter().take(shown).enumerate() {
        let row = r.row + k;
        let used = label.chars().count();
        if used >= r.w {
            g.put_clipped(r, row, label, Style::Plain);
            continue;
        }
        g.put(r.col, row, label, Style::Plain);
        let cut = fit(spans(v, at, &model.marks), r.w - used);
        put_spans(g, r, row, r.col + used, &cut);
    }
    if entries.len() > shown {
        let text = format!("\u{2026} {} more", entries.len() - shown);
        g.put_clipped(r, r.row + shown, &text, Style::Plain);
    }
}

/// P13: the chart panel's title.
/// When the whole title is longer than `room` characters, the name is cut with `…` and the
/// ` (follow)` mark stays whole; a `room` too small for that leaves the title to the frame.
pub fn chart_title(feature: &str, follow: bool, room: usize) -> String {
    let (head, tail) = ("flowchart ", if follow { " (follow)" } else { "" });
    let fixed = head.chars().count() + tail.chars().count();
    if fixed + feature.chars().count() <= room || room <= fixed {
        return format!("{head}{feature}{tail}");
    }
    let name: String = feature
        .chars()
        .take(room - fixed - 1)
        .chain(Some('\u{2026}'))
        .collect();
    format!("{head}{name}{tail}")
}

/// The furthest scroll that still shows chart cells in a `view` (width, height).
pub fn max_scroll(chart: &TextChart, view: (usize, usize)) -> (usize, usize) {
    (
        chart.width.saturating_sub(view.0),
        chart.height.saturating_sub(view.1),
    )
}

/// P13: the scroll that shows the first lit box whole plus a cell of context where the chart
/// has one, moving least; its top-left corner when the box is larger than `view`.
pub fn follow_scroll(
    chart: &TextChart,
    lit: &[usize],
    view: (usize, usize),
    scroll: (usize, usize),
) -> (usize, usize) {
    let Some(b) = lit.first().and_then(|&i| chart.boxes.get(i)) else {
        return scroll;
    };
    if b.w > view.0 || b.h > view.1 {
        return (b.col, b.row);
    }
    let axis = |start: usize, len: usize, view: usize, total: usize, at: usize| {
        let (mut lo, mut hi) = (start.saturating_sub(1), (start + len + 1).min(total));
        if hi - lo > view {
            (lo, hi) = (start, start + len);
        }
        if lo < at {
            lo
        } else if hi > at + view {
            hi - view
        } else {
            at
        }
    };
    (
        axis(b.col, b.w, view.0, chart.width, scroll.0),
        axis(b.row, b.h, view.1, chart.height, scroll.1),
    )
}

/// P15: the chart from `scroll` in the panel's inside, every cell through `Grid::put` (so
/// R8 cleaning applies), the `lit` boxes in `Reverse`.
pub fn draw_chart(
    g: &mut Grid,
    r: Rect,
    chart: Option<&TextChart>,
    lit: &[usize],
    scroll: (usize, usize),
) {
    let r = inner(r);
    let Some(c) = chart else {
        g.put_clipped(r, r.row, "no chart", Style::Plain);
        return;
    };
    let (col0, row0) = scroll;
    for row in 0..r.h {
        for col in 0..r.w {
            let ch = c.cell(col0 + col, row0 + row);
            g.put(r.col + col, r.row + row, &ch.to_string(), Style::Plain);
        }
    }
    for b in lit.iter().filter_map(|&i| c.boxes.get(i)) {
        let (left, top) = (b.col.max(col0), b.row.max(row0));
        let right = (b.col + b.w).min(col0 + r.w);
        let bottom = (b.row + b.h).min(row0 + r.h);
        if left < right && top < bottom {
            let area = Rect {
                col: r.col + left - col0,
                row: r.row + top - row0,
                w: right - left,
                h: bottom - top,
            };
            g.restyle(area, Style::Reverse);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step::term::player::Player;
    use crate::step::{Mark, OutLine};

    const VR: Rect = Rect {
        col: 0,
        row: 0,
        w: 32,
        h: 6,
    };

    fn case(name: &str, pos: usize) -> Player {
        let dir = format!("{}/tests/step_cases/{name}", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(format!("{dir}.gloss")).unwrap();
        let trace = std::fs::read_to_string(format!("{dir}.trace")).unwrap();
        let t = crate::check_program(&text)
            .1
            .unwrap()
            .timeline(&trace)
            .unwrap();
        let mut p = Player::new(t);
        p.goto(pos).unwrap();
        p
    }

    fn num(s: &str) -> Value {
        Value::Number(s.into())
    }

    fn values_grid(m: &Model, r: Rect) -> Grid {
        let mut g = Grid::new(r.w, r.h);
        draw_values(&mut g, r, m);
        g
    }

    fn reversed(g: &Grid, row: usize) -> String {
        (0..g.width())
            .map(|c| g.cell(c, row))
            .filter(|c| c.style == Style::Reverse)
            .map(|c| c.ch)
            .collect()
    }

    #[test]
    fn variables_come_in_order_then_tables() {
        let mut m = Model::new(1, &["expenses".to_string()]);
        m.frames[0].vars = vec![("a".into(), num("48")), ("b".into(), num("36"))];
        let g = values_grid(&m, VR);
        assert_eq!(
            &rows(&g)[1..4],
            ["a = 48", "b = 36", "expenses (table) = empty list"].map(|s| format!(" {s}"))
        );
    }

    #[test]
    fn only_the_top_frame_is_shown() {
        let mut m = Model::new(1, &[]);
        m.frames[0].vars = vec![("outer".into(), num("1"))];
        m.frames.push(Frame {
            feature: "gcd".into(),
            call_line: Some(8),
            vars: vec![("a".into(), num("12")), ("b".into(), num("0"))],
        });
        assert_eq!(&rows(&values_grid(&m, VR))[1..4], [" a = 12", " b = 0", ""]);
        let p = case("call_recursion", 5);
        assert_eq!(
            &rows(&values_grid(p.model(), VR))[1..4],
            [" a = 12", " b = 0", ""]
        );
    }

    #[test]
    fn the_loop_marker_is_reverse_on_the_walked_cell() {
        let p = case("loop_list", 4);
        let g = values_grid(p.model(), VR);
        assert_eq!(rows(&g)[1], " prices = list of 150, 20");
        assert_eq!(rows(&g)[2], " price = 20");
        assert_eq!(reversed(&g, 1), "20");
        assert_eq!(reversed(&g, 2), "");
    }

    #[test]
    fn a_table_marker_is_shown() {
        let p = case("loop_table", 5);
        let g = values_grid(p.model(), Rect { w: 80, ..VR });
        let r = rows(&g);
        assert!(
            r[2].starts_with(" rows (table) = list of (Row with name \"  a\""),
            "{r:?}"
        );
        assert_eq!(reversed(&g, 2), "(Row with name \"b\", n 2)");
        assert_eq!(reversed(&g, 1), "");
    }

    #[test]
    fn a_mark_of_another_frame_is_not_shown() {
        let mut m = Model::new(1, &[]);
        let xs = || ("xs".into(), Value::List(vec![num("1"), num("2")]));
        m.frames[0].vars = vec![xs()];
        let at = Loc {
            root: Root::Frame(0),
            name: "xs".into(),
            path: vec![],
        };
        m.marks.push(Mark {
            frame: 0,
            at,
            item: 1,
        });
        assert_eq!(reversed(&values_grid(&m, VR), 1), "1");
        m.frames.push(Frame {
            feature: "f".into(),
            call_line: Some(2),
            vars: vec![xs()],
        });
        assert_eq!(reversed(&values_grid(&m, VR), 1), "");
    }

    fn panel(f: fn(&mut Grid, Rect, &Model), m: &Model, r: Rect) -> Grid {
        let mut g = Grid::new(r.w, r.h);
        f(&mut g, r, m);
        g
    }

    fn row_style(g: &Grid, row: usize) -> Style {
        g.cell(1, row).style
    }

    const OR: Rect = Rect {
        col: 0,
        row: 0,
        w: 60,
        h: 6,
    };

    fn out(text: &str, answer: bool) -> OutLine {
        OutLine {
            text: text.into(),
            answer,
        }
    }

    #[test]
    fn output_shows_the_last_rows_that_fit() {
        let mut m = Model::new(1, &[]);
        m.output = (1..=10).map(|i| out(&format!("line {i}"), false)).collect();
        let g = panel(draw_output, &m, OR);
        assert_eq!(
            &rows(&g)[1..5],
            [" line 7", " line 8", " line 9", " line 10"]
        );
    }

    #[test]
    fn answers_are_styled_apart() {
        let g = panel(draw_output, case("ask_then_set", 2).model(), OR);
        assert_eq!(&rows(&g)[1..3], [" Name?", " Bo"]);
        assert_eq!(row_style(&g, 1), Style::Plain);
        assert_eq!(row_style(&g, 2), Style::Answer);
    }

    #[test]
    fn a_failure_is_the_last_row() {
        let g = panel(draw_output, case("fail_item", 3).model(), OR);
        assert_eq!(
            &rows(&g)[1..3],
            [
                " have xs",
                " failure 2: there is no item 7 in xs; it has 3 items"
            ]
        );
        assert_eq!(row_style(&g, 1), Style::Plain);
        assert_eq!(row_style(&g, 2), Style::Fail);
        let mut m = Model::new(1, &[]);
        m.output = (1..=9).map(|i| out(&format!("line {i}"), false)).collect();
        m.fail = Some(crate::step::Failure {
            failure: 1,
            message: "bad".into(),
        });
        let g = panel(draw_output, &m, OR);
        assert_eq!(rows(&g)[4], " failure 1: bad");
        assert_eq!(rows(&g)[3], " line 9");
    }

    #[test]
    fn markup_in_output_is_plain_text() {
        let g = panel(draw_output, case("show_markup", 1).model(), OR);
        assert_eq!(rows(&g)[1], " </script><b>x");
    }

    #[test]
    fn hostile_output_is_cleaned_on_the_grid() {
        let mut m = Model::new(1, &[]);
        m.output = vec![out("a\x1b[2Jb\u{202e}c", true)];
        let g = panel(draw_output, &m, OR);
        assert_eq!(rows(&g)[1], " a\u{b7}[2Jb\u{b7}c");
        crate::step::term::grid::only_known_escapes(&g.ansi(true)).unwrap();
    }

    #[test]
    fn the_condition_shows_text_values_and_result() {
        let g = panel(draw_condition, case("check_repeat_while", 2).model(), OR);
        assert_eq!(
            &rows(&g)[1..3],
            [" line 3: n is less than 2", " n = 0 -> yes"]
        );
        let g = panel(draw_condition, case("check_repeat_while", 6).model(), OR);
        assert_eq!(
            &rows(&g)[1..3],
            [" line 3: n is less than 2", " n = 2 -> no"]
        );
        let mut m = Model::new(1, &[]);
        m.condition = Some(crate::step::Cond {
            line: 4,
            text: "a is b".into(),
            values: vec![("a".into(), num("1")), ("b".into(), Value::Truth(true))],
            result: false,
        });
        let g = panel(draw_condition, &m, OR);
        assert_eq!(rows(&g)[2], " a = 1, b = yes -> no");
    }

    #[test]
    fn a_long_condition_keeps_its_result() {
        let mut m = Model::new(1, &[]);
        m.condition = Some(crate::step::Cond {
            line: 4,
            text: "x".into(),
            values: vec![("xs".into(), Value::Text("y".repeat(60)))],
            result: true,
        });
        let g = panel(draw_condition, &m, Rect { w: 30, ..OR });
        assert!(
            rows(&g)[2].ends_with("\u{2026} -> yes"),
            "{:?}",
            rows(&g)[2]
        );
        assert_eq!(rows(&g)[2].chars().count(), 29);
    }

    #[test]
    fn no_condition_yet() {
        let g = panel(draw_condition, &Model::new(1, &[]), OR);
        assert_eq!(rows(&g)[1], " no condition yet");
    }

    #[test]
    fn rows_past_the_panel_become_a_count() {
        let mut m = Model::new(1, &[]);
        m.frames[0].vars = (1..=12).map(|i| (format!("v{i}"), num("1"))).collect();
        let g = values_grid(&m, Rect { h: 6, ..VR });
        assert_eq!(
            &rows(&g)[1..5],
            [" v1 = 1", " v2 = 1", " v3 = 1", " \u{2026} 9 more"]
        );
        m.frames[0].vars.truncate(4);
        assert_eq!(rows(&values_grid(&m, Rect { h: 6, ..VR }))[4], " v4 = 1");
    }

    #[test]
    fn a_long_value_keeps_its_marked_item_visible() {
        let mut m = Model::new(1, &[]);
        let items: Vec<Value> = (100..140).map(|i| num(&i.to_string())).collect();
        m.frames[0].vars = vec![("xs".into(), Value::List(items))];
        let at = Loc {
            root: Root::Frame(0),
            name: "xs".into(),
            path: vec![],
        };
        m.marks.push(Mark {
            frame: 0,
            at,
            item: 30,
        });
        let g = values_grid(&m, VR);
        assert_eq!(reversed(&g, 1), "129");
        assert!(
            rows(&g)[1].starts_with(" xs = \u{2026}"),
            "{:?}",
            rows(&g)[1]
        );
        assert!(rows(&g)[1].chars().count() <= 31);
    }

    #[test]
    fn hostile_values_are_cleaned_on_the_grid() {
        let mut m = Model::new(1, &[]);
        m.frames[0].vars = vec![("t".into(), Value::Text("a\x1b[2Jb\u{202e}c".into()))];
        let g = values_grid(&m, VR);
        assert_eq!(rows(&g)[1], " t = \"a\u{b7}[2Jb\u{b7}c\"");
        crate::step::term::grid::only_known_escapes(&g.ansi(true)).unwrap();
    }

    const R: Rect = Rect {
        col: 0,
        row: 0,
        w: 24,
        h: 8,
    };

    fn src(n: usize) -> Vec<String> {
        (1..=n).map(|i| format!("set a to {i}")).collect()
    }

    fn frame(feature: &str, call_line: Option<u32>) -> Frame {
        Frame {
            feature: feature.into(),
            call_line,
            vars: vec![],
        }
    }

    fn rows(g: &Grid) -> Vec<String> {
        g.text().lines().map(String::from).collect()
    }

    fn styles(g: &Grid, row: usize) -> Vec<Style> {
        (1..23).map(|c| g.cell(c, row).style).collect()
    }

    fn source_grid(n: usize, cur: u32, waiting: &[u32]) -> Grid {
        let mut g = Grid::new(24, 8);
        draw_source(&mut g, R, &src(n), cur, waiting);
        g
    }

    #[test]
    fn the_current_line_has_a_marker_and_is_reverse() {
        let g = source_grid(10, 3, &[]);
        assert_eq!(rows(&g)[3], " >  3 set a to 3");
        assert_eq!(rows(&g)[1], "    1 set a to 1");
        assert!(styles(&g, 3).iter().all(|s| *s == Style::Reverse));
        assert!(styles(&g, 2).iter().all(|s| *s == Style::Plain));
    }

    #[test]
    fn a_waiting_call_line_is_marked_and_dim() {
        let g = source_grid(10, 3, &[2, 3]);
        assert_eq!(rows(&g)[2], " ~  2 set a to 2");
        assert!(styles(&g, 2).iter().all(|s| *s == Style::Dim));
        assert_eq!(rows(&g)[3], " >  3 set a to 3");
        assert!(styles(&g, 3).iter().all(|s| *s == Style::Reverse));
    }

    #[test]
    fn the_window_is_paged() {
        // Six rows: lines 1-6 show from line 1; the last page ends at line 10, so from 5.
        let first = [1, 1, 1, 1, 1, 1, 5, 5, 5, 5];
        for line in 1..=10u32 {
            let g = source_grid(10, line, &[]);
            let want = first[line as usize - 1];
            assert!(
                rows(&g)[1].ends_with(&format!("{want:>2} set a to {want}")),
                "line {line}"
            );
        }
    }

    #[test]
    fn a_long_line_is_cut_with_an_ellipsis() {
        let mut g = Grid::new(24, 8);
        let s = vec!["abcdefghijklmnopqrstuvwxyz".to_string()];
        draw_source(&mut g, R, &s, 1, &[]);
        assert_eq!(rows(&g)[1], " >  1 abcdefghijklmnop\u{2026}");
    }

    #[test]
    fn line_numbers_widen_for_a_hundred_lines() {
        let g = source_grid(120, 1, &[]);
        assert_eq!(rows(&g)[1], " >   1 set a to 1");
    }

    #[test]
    fn a_cursor_line_past_the_source_draws_no_marker() {
        let g = source_grid(3, 9, &[]);
        assert_eq!(rows(&g)[1], "    1 set a to 1");
        assert!(rows(&g).iter().all(|r| !r.contains('>')));
        assert!(styles(&g, 1).iter().all(|s| *s == Style::Plain));
    }

    #[test]
    fn calls_list_frames_bottom_up_with_the_top_marked() {
        let frames = [
            frame("start", None),
            frame("gcd", Some(8)),
            frame("gcd", Some(3)),
        ];
        let mut g = Grid::new(24, 8);
        draw_calls(&mut g, R, &frames);
        let r = rows(&g);
        assert_eq!(
            &r[1..4],
            ["   start", "   gcd  (line 8)", " > gcd  (line 3)"]
        );
    }

    #[test]
    fn the_real_recursion_at_step_five_has_four_frames() {
        let p = case("call_recursion", 5);
        let mut g = Grid::new(24, 8);
        draw_calls(&mut g, R, &p.model().frames);
        assert_eq!(
            &rows(&g)[1..5],
            [
                "   start",
                "   gcd  (line 8)",
                "   gcd  (line 5)",
                " > gcd  (line 5)"
            ]
        );
        let waiting: Vec<u32> = p
            .model()
            .frames
            .iter()
            .filter_map(|f| f.call_line)
            .collect();
        assert_eq!(waiting, [8, 5, 5]);
        let mut g = Grid::new(24, 8);
        draw_source(
            &mut g,
            R,
            &p.timeline().source,
            p.model().cursor.line,
            &waiting,
        );
        let r = rows(&g);
        assert!(r[1].starts_with(" >  1 feature gcd"), "{r:?}");
        assert!(r[5].starts_with(" ~  5 "), "{r:?}");
    }

    #[test]
    fn too_many_frames_show_a_count_first() {
        let frames: Vec<Frame> = (0..6).map(|i| frame(&format!("f{i}"), Some(i))).collect();
        let r3 = Rect { h: 5, ..R };
        let mut g = Grid::new(24, 8);
        draw_calls(&mut g, r3, &frames);
        assert_eq!(
            &rows(&g)[1..4],
            [" \u{2026} 4 more", "   f4  (line 4)", " > f5  (line 5)"]
        );
    }

    #[test]
    fn frames_that_exactly_fit_show_no_count() {
        // Inner height 4 and four frames: all shown, no `more` row.
        let frames: Vec<Frame> = (0..4).map(|i| frame(&format!("f{i}"), Some(i))).collect();
        let mut g = Grid::new(24, 8);
        draw_calls(&mut g, Rect { h: 6, ..R }, &frames);
        assert_eq!(
            &rows(&g)[1..5],
            [
                "   f0  (line 0)",
                "   f1  (line 1)",
                "   f2  (line 2)",
                " > f3  (line 3)"
            ]
        );
    }

    #[test]
    fn panels_with_no_room_or_one_row_stay_inside() {
        let frames: Vec<Frame> = (0..3).map(|i| frame(&format!("f{i}"), Some(i))).collect();
        let mut m = Model::new(1, &[]);
        m.frames[0].vars = vec![("a".into(), num("1")), ("b".into(), num("2"))];
        m.output = vec![out("one", false), out("two", false)];
        let one = [
            " >  3 set a to 3",
            " \u{2026} 3 more",
            " \u{2026} 2 more",
            " two",
        ];
        for (outer_h, inner) in [(2, 0), (3, 1)] {
            let r = Rect { h: outer_h, ..R };
            let mut grids = (0..4).map(|_| Grid::new(24, 8)).collect::<Vec<_>>();
            draw_source(&mut grids[0], r, &src(10), 3, &[]);
            draw_calls(&mut grids[1], r, &frames);
            draw_values(&mut grids[2], r, &m);
            draw_output(&mut grids[3], r, &m);
            for (g, want) in grids.iter().zip(one) {
                let r = rows(g);
                let drawn = r.iter().filter(|l| !l.trim().is_empty()).count();
                assert_eq!(drawn, inner, "{r:?}");
                if inner == 1 {
                    assert_eq!(r[1], want, "{r:?}");
                }
            }
        }
    }

    #[test]
    fn a_waiting_line_outside_the_window_draws_nothing() {
        let mut g = Grid::new(24, 8);
        draw_source(&mut g, R, &src(10), 1, &[9]);
        assert!(rows(&g).iter().all(|r| !r.contains('~')));
        assert!(styles(&g, 5).iter().all(|s| *s == Style::Plain));
    }

    #[test]
    fn the_condition_values_stay_inside_a_one_row_panel() {
        let mut m = Model::new(1, &[]);
        m.condition = Some(crate::step::Cond {
            line: 4,
            text: "a is b".into(),
            values: vec![("a".into(), num("1"))],
            result: true,
        });
        let mut g = Grid::new(24, 4);
        draw_condition(&mut g, Rect { h: 3, ..R }, &m);
        assert_eq!(rows(&g)[1], " line 4: a is b");
        assert!(
            rows(&g)[2..].iter().all(|r| r.trim().is_empty()),
            "{:?}",
            rows(&g)
        );
    }

    #[test]
    fn a_mark_on_the_second_table_is_shown() {
        let mut m = Model::new(1, &["xs".to_string(), "ys".to_string()]);
        m.tables[1].1 = Value::List(vec![num("5"), num("6")]);
        let at = Loc {
            root: Root::Table(1),
            name: "ys".into(),
            path: vec![],
        };
        m.marks.push(Mark {
            frame: 0,
            at,
            item: 2,
        });
        let g = values_grid(&m, VR);
        assert_eq!(rows(&g)[2], " ys (table) = list of 5, 6");
        assert_eq!(
            (reversed(&g, 1), reversed(&g, 2)),
            (String::new(), "6".into())
        );
    }

    #[test]
    fn a_mark_in_a_frame_above_the_first_is_shown() {
        let mut m = Model::new(1, &[]);
        m.frames.push(Frame {
            feature: "f".into(),
            call_line: Some(2),
            vars: vec![("xs".into(), Value::List(vec![num("1"), num("2")]))],
        });
        let at = Loc {
            root: Root::Frame(1),
            name: "xs".into(),
            path: vec![],
        };
        m.marks.push(Mark {
            frame: 1,
            at,
            item: 2,
        });
        assert_eq!(reversed(&values_grid(&m, VR), 1), "2");
    }

    #[test]
    fn one_row_too_many_becomes_a_count_of_two() {
        // Inner height 4, five entries: three shown, then `… 2 more`.
        let mut m = Model::new(1, &[]);
        m.frames[0].vars = (1..=5).map(|i| (format!("v{i}"), num("1"))).collect();
        let g = values_grid(&m, Rect { h: 6, ..VR });
        assert_eq!(
            &rows(&g)[1..5],
            [" v1 = 1", " v2 = 1", " v3 = 1", " \u{2026} 2 more"]
        );
    }

    #[test]
    fn hostile_condition_text_values_and_names_are_cleaned() {
        let mut m = Model::new(1, &[]);
        m.condition = Some(crate::step::Cond {
            line: 4,
            text: "a\x1b[2Jb\u{202e}c".into(),
            values: vec![(
                "n\x1b[1m\u{202e}".into(),
                Value::Text("x\x1b[2Jy\u{202e}z".into()),
            )],
            result: true,
        });
        let g = panel(draw_condition, &m, OR);
        assert_eq!(rows(&g)[1], " line 4: a\u{b7}[2Jb\u{b7}c");
        assert_eq!(
            rows(&g)[2],
            " n\u{b7}[1m\u{b7} = \"x\u{b7}[2Jy\u{b7}z\" -> yes"
        );
        crate::step::term::grid::only_known_escapes(&g.ansi(true)).unwrap();
    }

    #[test]
    fn hostile_text_is_cleaned_on_the_grid() {
        let mut g = Grid::new(24, 8);
        let s = vec!["a\x1b[31mb\u{202e}c".to_string()];
        draw_source(&mut g, R, &s, 1, &[]);
        draw_calls(
            &mut g,
            Rect { row: 4, h: 4, ..R },
            &[frame("x\x1b[2Jy\u{202e}z", None)],
        );
        let t = g.text();
        assert!(!t.contains('\x1b') && !t.contains('\u{202e}'), "{t:?}");
        assert!(
            t.contains("a\u{b7}[31mb\u{b7}c") && t.contains("x\u{b7}[2Jy\u{b7}z"),
            "{t:?}"
        );
    }

    fn charts(src: &str) -> Vec<TextChart> {
        crate::check_program(src).1.unwrap().text_charts()
    }

    fn chart_grid(c: &TextChart, lit: &[usize], scroll: (usize, usize)) -> Grid {
        let mut g = Grid::new(c.width + 2, c.height + 2);
        let r = Rect {
            col: 0,
            row: 0,
            w: c.width + 2,
            h: c.height + 2,
        };
        draw_chart(&mut g, r, Some(c), lit, scroll);
        g
    }

    #[test]
    fn the_lit_box_is_reverse_and_nothing_else_is() {
        let p = case("loop_list", 3);
        let c = &charts(&std::fs::read_to_string("tests/step_cases/loop_list.gloss").unwrap())[0];
        let cur = &p.model().cursor;
        let lit = c.lit(cur.line, cur.end);
        assert!(!lit.is_empty());
        let b = &c.boxes[lit[0]];
        // Whole, shifted, and partly outside the window (cut on its top-left).
        for s in [(0, 0), (1, 1), (b.col + 2, b.row + 1)] {
            let g = chart_grid(c, &lit, s);
            for row in 0..g.height() {
                for col in 0..g.width() {
                    let (x, y) = (col + s.0, row + s.1);
                    let inside = (1..g.width() - 1).contains(&col)
                        && (1..g.height() - 1).contains(&row)
                        && lit.iter().any(|&i| {
                            let b = &c.boxes[i];
                            (b.col + 1..b.col + 1 + b.w).contains(&x)
                                && (b.row + 1..b.row + 1 + b.h).contains(&y)
                        });
                    let is = g.cell(col, row).style == Style::Reverse;
                    assert_eq!(is, inside, "{col},{row} at {s:?}");
                }
            }
        }
    }

    #[test]
    fn scrolling_moves_the_window() {
        let c = &charts("feature start\n  set a to 1\n  show a\n")[0];
        let g = chart_grid(c, &[], (2, 1));
        let mut seen = 0;
        for row in 0..c.height {
            for col in 0..c.width {
                let want = clean_of(c.cell(col + 2, row + 1));
                assert_eq!(g.cell(col + 1, row + 1).ch, want, "{col},{row}");
                seen += (want != ' ') as usize;
            }
        }
        assert!(seen > 10, "the window must show chart cells");
        let g = chart_grid(c, &[0], (c.width + 9, c.height + 9));
        assert!(g.text().trim().is_empty());
    }

    fn clean_of(c: char) -> char {
        crate::step::term::grid::clean(c)
    }

    #[test]
    fn the_title_says_follow() {
        assert_eq!(chart_title("start", true, 80), "flowchart start (follow)");
        assert_eq!(chart_title("start", false, 80), "flowchart start");
    }

    #[test]
    fn a_long_name_is_cut_and_follow_is_kept() {
        let long = "hello of greet.gloss";
        assert_eq!(
            chart_title(long, true, 36),
            "flowchart hello of greet.g\u{2026} (follow)"
        );
        assert_eq!(
            chart_title(long, true, 39),
            "flowchart hello of greet.gloss (follow)"
        );
        assert_eq!(chart_title(long, false, 14), "flowchart hel\u{2026}");
        // No room for even one character of the name: the frame cuts the whole title.
        assert_eq!(
            chart_title(long, true, 19),
            "flowchart hello of greet.gloss (follow)"
        );
    }

    #[test]
    fn max_scroll_is_chart_minus_view_and_never_negative() {
        let c = &charts("feature start\n  show 1\n")[0];
        assert_eq!(max_scroll(c, (c.width - 3, c.height - 1)), (3, 1));
        assert_eq!(max_scroll(c, (c.width + 5, c.height + 5)), (0, 0));
    }

    #[test]
    fn a_missing_chart_says_so() {
        let mut g = Grid::new(20, 5);
        draw_chart(
            &mut g,
            Rect {
                col: 0,
                row: 0,
                w: 20,
                h: 5,
            },
            None,
            &[],
            (0, 0),
        );
        assert_eq!(rows(&g)[1], " no chart");
    }

    #[test]
    fn a_hostile_label_is_cleaned_on_the_screen() {
        // The chart escapes labels itself; the grid is the second line of defence.
        let src = "feature start\n  show \"a\u{202e}b\x1b[31mc\"\n";
        let mut c = charts(src).remove(0);
        let at = c.cells.iter().position(|&ch| ch == 'h').unwrap();
        c.cells[at + 1] = '\u{202e}';
        c.cells[at + 2] = '\x1b';
        let g = chart_grid(&c, &[], (0, 0));
        let t = g.text();
        assert!(t.contains("sh\u{b7}\u{b7} "), "{t:?}");
        assert!(!t.contains('\x1b') && !t.contains('\u{202e}'));
        crate::step::term::grid::only_known_escapes(&g.ansi(true)).unwrap();
    }

    fn synth(w: usize, h: usize, b: (usize, usize, usize, usize)) -> TextChart {
        let mut c = charts("feature start\n  show 1\n").remove(0);
        c.width = w;
        c.height = h;
        c.cells = vec![' '; w * h];
        c.boxes.truncate(1);
        let first = &mut c.boxes[0];
        (first.col, first.row, first.w, first.h) = b;
        c
    }

    #[test]
    fn follow_shows_the_lit_box_whole() {
        let c = synth(60, 100, (10, 90, 12, 3));
        assert_eq!(follow_scroll(&c, &[0], (38, 20), (0, 0)), (0, 74));
        let up = follow_scroll(&c, &[0], (38, 20), (0, 95));
        assert_eq!(up, (0, 89));
    }

    fn follows(
        chart: (usize, usize),
        b: (usize, usize, usize, usize),
        at: (usize, usize),
    ) -> (usize, usize) {
        follow_scroll(&synth(chart.0, chart.1, b), &[0], (38, 20), at)
    }

    #[test]
    fn follow_moves_horizontally_both_ways() {
        let big = (100, 100);
        assert_eq!(follows(big, (80, 5, 10, 3), (0, 0)), (53, 0));
        assert_eq!(follows(big, (5, 5, 10, 3), (50, 0)), (4, 0));
        assert_eq!(follows(big, (50, 5, 10, 3), (45, 0)), (45, 0));
    }

    #[test]
    fn follow_context_stops_at_the_chart_edges() {
        let big = (100, 100);
        assert_eq!(follows(big, (0, 0, 10, 3), (30, 30)), (0, 0));
        assert_eq!(follows(big, (90, 97, 10, 3), (0, 0)), (62, 80));
    }

    #[test]
    fn follow_does_not_move_when_the_box_is_already_visible() {
        let c = synth(60, 100, (10, 90, 12, 3));
        assert_eq!(follow_scroll(&c, &[0], (38, 20), (0, 80)), (0, 80));
    }

    #[test]
    fn follow_with_a_box_larger_than_the_view_shows_its_corner() {
        let c = synth(80, 100, (5, 30, 50, 25));
        assert_eq!(follow_scroll(&c, &[0], (38, 20), (0, 0)), (5, 30));
    }

    #[test]
    fn follow_with_no_lit_box_keeps_the_scroll() {
        let c = synth(60, 100, (10, 90, 12, 3));
        assert_eq!(follow_scroll(&c, &[], (38, 20), (3, 4)), (3, 4));
    }

    fn walk_charts(name: &str) -> (Player, Vec<TextChart>) {
        let p = case(name, 0);
        let text = std::fs::read_to_string(format!("tests/step_cases/{name}.gloss")).unwrap();
        (p, charts(&text))
    }

    #[test]
    fn lighting_follows_the_cursor_kind() {
        let (_, cs) = walk_charts("loop_list");
        assert_eq!(cs[0].lit(99, false), Vec::<usize>::new());
        let end = cs[0].lit(1, true);
        assert!(end.len() == 1 && cs[0].boxes[end[0]].end);
        let line = cs[0].lit(3, false);
        assert!(line.len() == 1 && cs[0].boxes[line[0]].line == 3);
    }

    #[test]
    fn exactly_one_box_is_lit_at_every_step_of_call_recursion() {
        let (mut p, cs) = walk_charts("call_recursion");
        for pos in 0..p.len() {
            p.goto(pos).unwrap();
            let cur = &p.model().cursor;
            let c = cs.iter().find(|c| c.feature == cur.feature).unwrap();
            let lit = c.lit(cur.line, cur.end);
            assert_eq!(lit.len(), 1, "step {pos}: {cur:?}");
            let widest = c.boxes.iter().map(|b| b.w).max().unwrap();
            let view = (widest + 3, 6);
            let at = follow_scroll(c, &lit, view, (0, 0));
            let b = &c.boxes[lit[0]];
            assert!(b.row >= at.1 && b.row + b.h <= at.1 + view.1, "{pos}");
            assert!(b.col >= at.0 && b.col + b.w <= at.0 + view.0, "{pos}");
        }
    }
}
