//! The frame of the terminal screen (P8): the panel rects.

use super::grid::Rect;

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
}
