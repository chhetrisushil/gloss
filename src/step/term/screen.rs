//! The frame of the terminal screen (P5, P8, P9): panel rects, the status and
//! hint lines and the titled border. Program text only reaches the grid
//! through `Grid::put`, which cleans it.

use super::grid::{Grid, Rect, Style};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panels {
    pub wide: bool,
    pub source: Rect,
    pub chart: Option<Rect>,
    pub calls: Rect,
    pub condition: Rect,
    pub values: Option<Rect>,
    pub output: Option<Rect>,
}

pub const HINT: &str =
    "n/b step  o over  u out  g/G ends  : jump  space play  +/- speed  ? help  q quit";

fn rect(col: usize, row: usize, w: usize, h: usize) -> Rect {
    Rect { col, row, w, h }
}

/// P8. `w` and `h` are at least 80 by 24 (P5 handles smaller sizes).
pub fn panels(w: usize, h: usize, show_values: bool) -> Panels {
    let body = h.saturating_sub(2);
    let lw = w / 2;
    let rw = w - lw;
    let wide = w >= 120;
    // The left column: source over calls over a four-row condition.
    let th = body.div_ceil(2);
    let bh = body - th;
    let source = rect(0, 1, lw, th);
    let calls = rect(0, 1 + th, lw, bh - 4);
    let condition = rect(0, 1 + th + bh - 4, lw, 4);
    let (mut chart, mut values, mut output) = (None, None, None);
    if wide {
        chart = Some(rect(lw, 1, rw, th));
        values = Some(rect(lw, 1 + th, rw, bh - bh / 2));
        output = Some(rect(lw, 1 + th + bh - bh / 2, rw, bh / 2));
    } else {
        if show_values {
            values = Some(rect(lw, 1, rw, body - body / 2));
            output = Some(rect(lw, 1 + body - body / 2, rw, body / 2));
        } else {
            chart = Some(rect(lw, 1, rw, body));
        }
    }
    Panels {
        wide,
        source,
        chart,
        calls,
        condition,
        values,
        output,
    }
}

/// `text` cut with `…` to `room` characters when longer.
fn cut(text: &str, room: usize) -> String {
    if text.chars().count() <= room {
        text.to_string()
    } else if room == 0 {
        String::new()
    } else {
        text.chars()
            .take(room - 1)
            .chain(Some('\u{2026}'))
            .collect()
    }
}

/// `text` cut or padded with spaces to exactly `width` characters.
fn fit(text: &str, width: usize) -> String {
    let mut s: String = text.chars().take(width).collect();
    let n = s.chars().count();
    s.extend(std::iter::repeat_n(' ', width - n));
    s
}

/// P9: `step N of M | CAPTION | STATE`, exactly `width` characters. `STATE`
/// stays whole; the caption is cut to what is left. The caption is cleaned
/// when the line is put on the grid.
pub fn status_line(
    width: usize,
    pos: usize,
    steps: usize,
    caption: &str,
    playing: Option<u32>,
) -> String {
    let head = format!("step {pos} of {steps} | ");
    let state = match playing {
        Some(s) => format!("playing x{s}"),
        None => "paused".to_string(),
    };
    let fixed = head.chars().count() + 3 + state.chars().count();
    let caption = cut(caption, width.saturating_sub(fixed));
    fit(&format!("{head}{caption} | {state}"), width)
}

/// P9: the key hint, or the jump prompt while a number is typed.
pub fn hint_line(width: usize, jump: Option<(&str, usize)>) -> String {
    match jump {
        Some((digits, steps)) => fit(&format!("jump to step (0 to {steps}): {digits}"), width),
        None => fit(HINT, width),
    }
}

/// A border with the title in the top edge: `┌ TITLE ──┐`. Only the border is
/// drawn; the inside is left alone.
pub fn frame(grid: &mut Grid, r: Rect, title: &str) {
    if r.w < 2 || r.h < 2 {
        return;
    }
    let (right, bottom) = (r.col + r.w - 1, r.row + r.h - 1);
    let edge = |ch| rect(r.col, ch, r.w, 1);
    grid.fill(edge(r.row), '\u{2500}', Style::Plain);
    grid.fill(edge(bottom), '\u{2500}', Style::Plain);
    for row in r.row + 1..bottom {
        grid.put(r.col, row, "\u{2502}", Style::Plain);
        grid.put(right, row, "\u{2502}", Style::Plain);
    }
    grid.put(r.col, r.row, "\u{250c}", Style::Plain);
    grid.put(right, r.row, "\u{2510}", Style::Plain);
    grid.put(r.col, bottom, "\u{2514}", Style::Plain);
    grid.put(right, bottom, "\u{2518}", Style::Plain);
    // Room for the title: the corners and a space on each side take four.
    let room = r.w.saturating_sub(4);
    if room > 0 {
        grid.put(r.col + 1, r.row, " ", Style::Plain);
        let t = cut(title, room);
        let n = grid.put(r.col + 2, r.row, &t, Style::Heading);
        grid.put(r.col + 2 + n, r.row, " ", Style::Plain);
    }
}

/// P5: the notice for a terminal below 80 by 24; the caller cuts it to the
/// width with `put_clipped`.
pub fn too_small(w: usize, h: usize) -> String {
    format!("the terminal is {w} by {h}; gloss step needs at least 80 by 24")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(col: usize, row: usize, w: usize, h: usize) -> Rect {
        Rect { col, row, w, h }
    }

    #[test]
    fn at_80_by_24_the_panels_are_where_p8_says() {
        let p = panels(80, 24, false);
        assert!(!p.wide);
        assert_eq!(p.source, r(0, 1, 40, 11));
        assert_eq!(p.calls, r(0, 12, 40, 7));
        assert_eq!(p.condition, r(0, 19, 40, 4));
        assert_eq!(p.chart, Some(r(40, 1, 40, 22)));
        assert_eq!((p.values, p.output), (None, None));
        let p = panels(80, 24, true);
        assert_eq!(
            (p.chart, p.values, p.output),
            (None, Some(r(40, 1, 40, 11)), Some(r(40, 12, 40, 11)))
        );
    }

    #[test]
    fn at_120_by_40_it_is_wide_and_show_values_changes_nothing() {
        let p = panels(120, 40, false);
        assert!(p.wide);
        assert_eq!(p.source, r(0, 1, 60, 19));
        assert_eq!(p.chart, Some(r(60, 1, 60, 19)));
        assert_eq!(p.calls, r(0, 20, 60, 15));
        assert_eq!(p.condition, r(0, 35, 60, 4));
        assert_eq!(p.values, Some(r(60, 20, 60, 10)));
        assert_eq!(p.output, Some(r(60, 30, 60, 9)));
        assert_eq!(p, panels(120, 40, true));
    }

    // Odd body heights, by hand from P8: th = (body + 1) / 2 rounds up and
    // the values/output split is `body - body / 2` over `body / 2`.
    #[test]
    fn at_81_by_25_the_odd_body_rounds_as_p8_says() {
        // body 23, lw 40, th 12, bh 11.
        let p = panels(81, 25, false);
        assert_eq!(p.source, r(0, 1, 40, 12));
        assert_eq!(p.calls, r(0, 13, 40, 7));
        assert_eq!(p.condition, r(0, 20, 40, 4));
        assert_eq!(p.chart, Some(r(40, 1, 41, 23)));
        assert_eq!((p.values, p.output), (None, None));
        let p = panels(81, 25, true);
        assert_eq!(p.chart, None);
        assert_eq!(p.values, Some(r(40, 1, 41, 12)));
        assert_eq!(p.output, Some(r(40, 13, 41, 11)));
    }

    #[test]
    fn at_119_by_39_the_odd_body_rounds_as_p8_says() {
        // body 37, lw 59, th 19, bh 18.
        let p = panels(119, 39, false);
        assert_eq!(p.source, r(0, 1, 59, 19));
        assert_eq!(p.calls, r(0, 20, 59, 14));
        assert_eq!(p.condition, r(0, 34, 59, 4));
        assert_eq!(p.chart, Some(r(59, 1, 60, 37)));
        let p = panels(119, 39, true);
        assert_eq!(p.values, Some(r(59, 1, 60, 19)));
        assert_eq!(p.output, Some(r(59, 20, 60, 18)));
    }

    #[test]
    fn at_121_by_41_the_wide_odd_body_rounds_as_p8_says() {
        // body 39, lw 60, th 20, bh 19, values 10 rows, output 9.
        let p = panels(121, 41, false);
        assert!(p.wide);
        assert_eq!(p.source, r(0, 1, 60, 20));
        assert_eq!(p.calls, r(0, 21, 60, 15));
        assert_eq!(p.condition, r(0, 36, 60, 4));
        assert_eq!(p.chart, Some(r(60, 1, 61, 20)));
        assert_eq!(p.values, Some(r(60, 21, 61, 10)));
        assert_eq!(p.output, Some(r(60, 31, 61, 9)));
        assert_eq!(p, panels(121, 41, true));
    }

    #[test]
    fn the_threshold_is_120() {
        assert!(!panels(119, 24, false).wide);
        assert!(panels(120, 24, false).wide);
    }

    #[test]
    fn panels_tile_the_body_with_no_gap_and_no_overlap() {
        for (w, h) in [(80, 24), (101, 30), (119, 50), (120, 24), (200, 60)] {
            for show in [false, true] {
                let p = panels(w, h, show);
                // Narrow shows the chart or the values/output pair, never
                // both; wide shows all three, stacked in the right column.
                let mut rects = vec![p.source, p.calls, p.condition];
                rects.extend([p.chart, p.values, p.output].into_iter().flatten());
                let mut count = vec![0u8; w * h];
                for q in rects {
                    for row in q.row..q.row + q.h {
                        for col in q.col..q.col + q.w {
                            count[row * w + col] += 1;
                        }
                    }
                }
                for row in 0..h {
                    for col in 0..w {
                        let want = u8::from((1..h - 1).contains(&row));
                        assert_eq!(
                            count[row * w + col],
                            want,
                            "{w}x{h} show={show} at {col},{row}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_status_line_is_exact() {
        // Rule (P9): `step N of M | CAPTION | STATE`, exactly `width` chars,
        // STATE whole, the caption cut with an ellipsis. At 40 the fixed parts
        // are 15 + 3 and STATE `paused` is 6, so 16 remain for the caption.
        let s = status_line(40, 5, 10, "line 3: calling gcd", None);
        assert_eq!(s, "step 5 of 10 | line 3: calling\u{2026} | paused");
        assert_eq!(s.chars().count(), 40);
        // A short caption is not cut; the line is padded on the right.
        assert_eq!(
            status_line(50, 5, 10, "ok", None),
            format!("{:<50}", "step 5 of 10 | ok | paused")
        );
        // At 30: 30 - 15 - 3 - 10 = 2 for the caption, `l` and an ellipsis.
        assert_eq!(
            status_line(30, 5, 10, "line 3: calling gcd with a = 48", Some(5)),
            "step 5 of 10 | l\u{2026} | playing x5"
        );
    }

    #[test]
    fn the_hint_is_eighty_characters_and_cut_to_the_width() {
        assert_eq!(HINT.chars().count(), 80);
        assert_eq!(hint_line(80, None), HINT);
        assert_eq!(hint_line(120, None).chars().count(), 120);
        assert_eq!(hint_line(10, None), "n/b step  ");
    }

    #[test]
    fn typing_a_number_replaces_the_hint() {
        let h = hint_line(80, Some(("12", 10)));
        assert!(h.starts_with("jump to step (0 to 10): 12"));
        assert_eq!(h.chars().count(), 80);
    }

    #[test]
    fn a_frame_draws_a_titled_border() {
        let mut g = Grid::new(12, 4);
        frame(&mut g, r(0, 0, 12, 4), "calls");
        let row = |y: usize| (0..12).map(|x| g.cell(x, y).ch).collect::<String>();
        assert_eq!(row(0), "┌ calls ───┐");
        assert_eq!(row(1), "│          │");
        assert_eq!(row(2), "│          │");
        assert_eq!(row(3), "└──────────┘");
        for x in 2..7 {
            assert_eq!(g.cell(x, 0).style, Style::Heading);
        }
        assert_eq!(g.cell(1, 0).style, Style::Plain);
        assert_eq!(g.cell(7, 0).ch, ' ');
        assert_eq!(g.cell(7, 0).style, Style::Plain);
        let mut g = Grid::new(10, 3);
        frame(&mut g, r(0, 0, 10, 3), "a long title");
        let top: String = (0..10).map(|x| g.cell(x, 0).ch).collect();
        assert_eq!(top, "┌ a lon\u{2026} ┐");
    }

    #[test]
    fn a_frame_with_no_title_or_no_room_for_one_still_draws() {
        let top = |w: usize, title: &str| {
            let mut g = Grid::new(w, 3);
            frame(&mut g, r(0, 0, w, 3), title);
            (0..w).map(|x| g.cell(x, 0).ch).collect::<String>()
        };
        assert_eq!(top(8, ""), "┌  ────┐");
        assert_eq!(top(3, "calls"), "┌─┐");
        assert_eq!(top(2, "calls"), "┌┐");
        assert_eq!(top(1, "calls"), " ");
    }

    #[test]
    fn a_caption_with_no_room_is_dropped_and_the_line_keeps_its_width() {
        // Below the fixed parts (15 + 3 + 6) there is no room at all: the
        // caption is empty and the line is cut to the width.
        let s = status_line(10, 5, 10, "abc", None);
        assert_eq!(s, "step 5 of ");
        let s = status_line(24, 5, 10, "abc", None);
        assert_eq!(s, "step 5 of 10 |  | paused");
    }

    #[test]
    fn the_notice_names_the_size() {
        assert_eq!(
            too_small(60, 20),
            "the terminal is 60 by 20; gloss step needs at least 80 by 24"
        );
    }
}
