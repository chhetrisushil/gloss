//! The source and calls panels (P10, P11). The caller draws the border.

use super::grid::{Grid, Rect, Style};
use super::values::{Span, fit, spans};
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

/// Put `spans` from `col` on `row`, never past the right edge of `r`. The text goes through
/// `Grid::put`, which cleans it.
fn put_spans(g: &mut Grid, r: Rect, row: usize, col: usize, spans: &[Span]) {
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
        for line in 1..=10u32 {
            let g = source_grid(10, line, &[]);
            let want = ((line as usize - 1) / 6 * 6).min(4) + 1;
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
        let case = format!(
            "{}/tests/trace_cases/call_recursion",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(format!("{case}.gloss")).unwrap();
        let trace = std::fs::read_to_string(format!("{case}.trace")).unwrap();
        let t = crate::check_program(&text)
            .1
            .unwrap()
            .timeline(&trace)
            .unwrap();
        let mut p = Player::new(t);
        p.goto(5).unwrap();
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
}
