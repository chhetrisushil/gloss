//! Drawing the program overview as SVG: a frame per file, a box per feature, an arrow per
//! calling pair on its own vertical lane (D95, D98).

use super::layout::{MARGIN, Rect, box_size};
use super::overview::Overview;
use super::svg::{escape, header};
use std::fmt::Write;

/// The height of the label band at the top of a frame.
const BAND: i32 = 24;
/// The gap from the widest frame to the first lane.
const LANE_GAP: i32 = 24;
/// The distance between two lanes.
const LANE_STEP: i32 = 16;
/// How far apart two arrows into one box end.
const ARRIVAL_GAP: i32 = 6;
/// How far apart a self-call's two ends are.
const SELF_GAP: i32 = 6;

/// Where everything goes: each frame, each feature's box (indexes run across frames), and each
/// arrow's polyline, with the canvas size.
pub(super) struct Placed {
    pub frames: Vec<Rect>,
    pub boxes: Vec<Rect>,
    pub routes: Vec<Vec<(i32, i32)>>,
    pub size: (i32, i32),
}

pub(super) fn place(o: &Overview) -> Placed {
    let (mut frames, mut boxes) = (vec![], vec![]);
    let mut y = MARGIN;
    for f in &o.frames {
        let sizes: Vec<(i32, i32)> = (f.features.iter())
            .map(|n| box_size(1, n.chars().count()))
            .collect();
        let widest = sizes.iter().map(|s| s.0).max().unwrap_or(0);
        let mut by = y + BAND;
        for &(w, h) in &sizes {
            boxes.push(Rect {
                x: 2 * MARGIN,
                y: by,
                w,
                h,
            });
            by += h + MARGIN;
        }
        let h = by - y + if sizes.is_empty() { MARGIN } else { 0 };
        // The label is drawn 8 pixels in and takes 9 a character, as a box's text does.
        let label = 9 * f.label.chars().count() as i32 + 16;
        frames.push(Rect {
            x: MARGIN,
            y,
            w: (widest + 2 * MARGIN).max(label),
            h,
        });
        y += h + MARGIN;
    }
    let right = frames.iter().map(|f| f.x + f.w).max().unwrap_or(MARGIN);
    let routes: Vec<Vec<(i32, i32)>> = (o.arrows.iter().enumerate())
        .map(|(k, &(from, to))| {
            let lane = right + LANE_GAP + LANE_STEP * k as i32;
            let (a, b) = (boxes[from], boxes[to]);
            // The arrows into one callee arrive 6 pixels apart, in lane order, centred on its side.
            let into: Vec<usize> = (0..o.arrows.len())
                .filter(|&j| o.arrows[j].1 == to)
                .collect();
            let rank = into.iter().position(|&j| j == k).unwrap_or(0) as i32;
            let yb = b.y + b.h / 2 + ARRIVAL_GAP * rank - ARRIVAL_GAP * (into.len() as i32 - 1) / 2;
            let ya = if from == to {
                yb - SELF_GAP
            } else {
                a.y + a.h / 2
            };
            vec![(a.x + a.w, ya), (lane, ya), (lane, yb), (b.x + b.w, yb)]
        })
        .collect();
    let lanes = o.arrows.len() as i32;
    let width = match lanes {
        0 => right + MARGIN,
        n => right + LANE_GAP + LANE_STEP * (n - 1) + MARGIN,
    };
    Placed {
        frames,
        boxes,
        routes,
        size: (width, y),
    }
}

/// The overview as SVG, in the flowchart's look.
pub(crate) fn overview_svg(title: &str, o: &Overview) -> String {
    let p = place(o);
    let mut s = header(title, p.size, "arrow");
    let mut boxes = p.boxes.iter();
    for (f, r) in o.frames.iter().zip(&p.frames) {
        let _ = writeln!(
            s,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"black\"/>",
            r.x, r.y, r.w, r.h
        );
        let _ = writeln!(
            s,
            "<text x=\"{}\" y=\"{}\">{}</text>",
            r.x + 8,
            r.y + 17,
            escape(&f.label)
        );
        for name in &f.features {
            let b = boxes.next().expect("a box per feature");
            let _ = writeln!(
                s,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"white\" stroke=\"black\"/>",
                b.x, b.y, b.w, b.h
            );
            let _ = writeln!(
                s,
                "<text x=\"{}\" y=\"{}\">{}</text>",
                b.x + 12,
                b.y + 23,
                escape(name)
            );
        }
    }
    for route in &p.routes {
        let points: Vec<String> = route.iter().map(|(x, y)| format!("{x},{y}")).collect();
        let _ = writeln!(
            s,
            "<polyline points=\"{}\" fill=\"none\" stroke=\"black\" marker-end=\"url(#arrow)\"/>",
            points.join(" ")
        );
    }
    s.push_str("</svg>\n");
    s
}

#[cfg(test)]
mod tests {
    use super::super::overview::Frame;
    use super::*;

    fn frame(label: &str, names: &[&str]) -> Frame {
        Frame {
            label: label.to_string(),
            features: names.iter().map(|n| n.to_string()).collect(),
        }
    }

    /// main: start, helper; a.gloss: report; b.gloss: fmt.
    fn three_files() -> Overview {
        Overview {
            frames: vec![
                frame("main.gloss", &["start", "helper"]),
                frame("a.gloss", &["report"]),
                frame("b.gloss", &["fmt"]),
            ],
            arrows: vec![(0, 1), (0, 2), (2, 3), (3, 3)],
        }
    }

    // The tests below write the numbers of Q10 as literals, so they pin the spec and not the
    // constants: label band 24, first lane 24 past the widest frame, lanes 16 apart, a
    // self-call's ends 6 apart.

    #[test]
    fn overview_lanes_start_past_the_widest_frame_not_the_first() {
        let o = Overview {
            frames: vec![
                frame("main.gloss", &["go"]),
                frame("wide.gloss", &["a_much_longer_feature_name"]),
            ],
            arrows: vec![(0, 1)],
        };
        let p = place(&o);
        assert!(p.frames[1].w > p.frames[0].w, "{:?}", p.frames);
        assert_eq!(p.routes[0][1].0, p.frames[1].x + p.frames[1].w + 24);
    }

    #[test]
    fn overview_escapes_labels_and_names() {
        let o = Overview {
            frames: vec![frame("a&b.gloss", &["x<y"])],
            arrows: vec![],
        };
        let s = overview_svg("t", &o);
        assert!(s.contains(">a&amp;b.gloss</text>"), "{s}");
        assert!(s.contains(">x&lt;y</text>"), "{s}");
        assert!(!s.contains("x<y"), "{s}");
    }

    #[test]
    fn overview_lanes_do_not_overlap() {
        let p = place(&three_files());
        let mut xs: Vec<i32> = p.routes.iter().map(|r| r[1].0).collect();
        let right = p.frames.iter().map(|f| f.x + f.w).max().unwrap();
        assert_eq!(xs[0], right + 24, "{xs:?}");
        assert_eq!(xs[3], right + 24 + 16 * 3, "{xs:?}");
        xs.sort();
        xs.dedup();
        assert_eq!(xs.len(), 4);
        assert!(p.size.0 > *xs.last().unwrap());
    }

    #[test]
    fn overview_boxes_fit_inside_their_frames() {
        let o = three_files();
        let p = place(&o);
        let mut at = 0;
        for (f, r) in o.frames.iter().zip(&p.frames) {
            for b in &p.boxes[at..at + f.features.len()] {
                assert!(b.x >= r.x && b.x + b.w <= r.x + r.w, "{b:?} in {r:?}");
                assert!(b.y >= r.y + 24 && b.y + b.h <= r.y + r.h, "{b:?} in {r:?}");
            }
            at += f.features.len();
        }
        for pair in p.frames.windows(2) {
            assert_eq!(pair[1].y, pair[0].y + pair[0].h + MARGIN);
        }
        assert!(p.size.1 >= p.frames[2].y + p.frames[2].h + MARGIN);
    }

    #[test]
    fn overview_frame_is_as_wide_as_its_label() {
        let o = Overview {
            frames: vec![
                frame("util/math_helpers.gloss", &["go"]),
                frame("models.gloss", &[]),
            ],
            arrows: vec![(0, 0)],
        };
        let p = place(&o);
        // Nine pixels a character and eight on each side, as for a box's label.
        for (f, r) in o.frames.iter().zip(&p.frames) {
            let label = 9 * f.label.chars().count() as i32 + 16;
            assert!(r.w >= label, "{r:?} for {}", f.label);
        }
        let right = p.frames.iter().map(|f| f.x + f.w).max().unwrap();
        assert_eq!(p.routes[0][1].0, right + 24, "{:?}", p.routes);
    }

    #[test]
    fn overview_arrows_into_one_callee_arrive_six_pixels_apart() {
        let mut o = three_files();
        o.arrows = vec![(0, 2), (1, 2), (3, 2)];
        let p = place(&o);
        let ends: Vec<(i32, i32)> = p.routes.iter().map(|r| r[3]).collect();
        let b = p.boxes[2];
        assert!(ends.iter().all(|e| e.0 == b.x + b.w), "{ends:?}");
        let ys: Vec<i32> = ends.iter().map(|e| e.1).collect();
        let mid = b.y + b.h / 2;
        assert_eq!(ys, [mid - 6, mid, mid + 6], "{ends:?}");
        // A lone arrival still ends at the middle of the callee's side.
        let one = place(&three_files());
        assert_eq!(one.routes[0][3].1, one.boxes[1].y + one.boxes[1].h / 2);
    }

    #[test]
    fn overview_self_call_is_drawn() {
        let p = place(&three_files());
        let r = &p.routes[3];
        assert_eq!(r[0].0, r[3].0);
        assert_eq!(r[3].1 - r[0].1, 6, "{r:?}");
        let s = overview_svg("t", &three_files());
        assert_eq!(s.matches("<polyline").count(), 4, "{s}");
    }

    #[test]
    fn overview_three_files_matches_its_golden() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/flowchart/overview_tests/three_files.svg"
        );
        let got = overview_svg("main.gloss: overview", &three_files());
        if std::env::var_os("GLOSS_BLESS").is_some_and(|v| v == "1") {
            std::fs::write(path, &got).expect("write the golden");
            panic!("blessed {path}, rerun without GLOSS_BLESS");
        }
        let want = std::fs::read_to_string(path).expect("the golden exists");
        if got != want {
            let (g, w): (Vec<&str>, Vec<&str>) = (got.lines().collect(), want.lines().collect());
            let at = (0..g.len().max(w.len()))
                .find(|&i| g.get(i) != w.get(i))
                .unwrap_or(0);
            panic!(
                "{path} differs at line {}:\n  got:  {:?}\n  want: {:?}",
                at + 1,
                g.get(at),
                w.get(at)
            );
        }
    }
}
