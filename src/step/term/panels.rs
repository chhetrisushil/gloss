//! The source and calls panels (P10, P11). The caller draws the border.

use super::grid::{Grid, Rect, Style};
use crate::step::Frame;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step::term::player::Player;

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
