//! Writing a layout as SVG text, one element per line (§4.11).

use super::graph::{Graph, Shape};
use super::layout::Layout;
use std::fmt::Write;

/// Replaces the four characters XML text and attributes cannot hold as they are. The step page
/// has its own `html_escape` with a fifth (the single quote): this one must stay as it is, because
/// the `.svg` files of `gloss flowchart` keep their bytes (D82).
pub(super) fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Two vertical bars from `y` down `h`, the mark of a statement that calls a feature.
fn bars(o: &mut String, xs: [i32; 2], y: i32, h: i32) {
    for x in xs {
        let _ = writeln!(
            o,
            "<line x1=\"{x}\" y1=\"{y}\" x2=\"{x}\" y2=\"{}\" stroke=\"black\"/>",
            y + h
        );
    }
}

/// The opening of every chart: the `<svg>` element, title, arrow marker `arrow` and white ground.
pub(super) fn header(title: &str, (w, h): (i32, i32), arrow: &str) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" font-family=\"monospace\" font-size=\"15\">\n\
<title>{}</title>\n\
<defs><marker id=\"{arrow}\" viewBox=\"0 0 10 10\" refX=\"10\" refY=\"5\" markerWidth=\"8\" markerHeight=\"8\" orient=\"auto\"><path d=\"M0,0 L10,5 L0,10 z\"/></marker></defs>\n\
<rect width=\"100%\" height=\"100%\" fill=\"white\"/>\n",
        escape(title)
    )
}

pub(crate) fn svg(title: &str, g: &Graph, l: &Layout) -> String {
    render(title, g, l, None)
}

/// The chart as SVG. With `Some(n)` (the step page, P10) every box's shape carries its source
/// line as `data-line`, the end box also `data-end="1"`, and the arrow marker is `arrow-n`.
pub(crate) fn render(title: &str, g: &Graph, l: &Layout, step: Option<usize>) -> String {
    let arrow = match step {
        Some(n) => format!("arrow-{n}"),
        None => "arrow".to_string(),
    };
    let mut o = header(title, (l.width, l.height), &arrow);
    for (node, r) in g.nodes.iter().zip(&l.boxes) {
        let (x, y, w, h) = (r.x, r.y, r.w, r.h);
        let mut text_x = x + 12;
        let tag = match step {
            Some(_) => format!(
                " data-line=\"{}\"{}",
                node.line,
                if node.shape == Shape::End {
                    " data-end=\"1\""
                } else {
                    ""
                }
            ),
            None => String::new(),
        };
        match node.shape {
            Shape::Decision => {
                let (cy, e) = (y + h / 2, h / 2);
                text_x += e;
                let _ = writeln!(
                    o,
                    "<polygon points=\"{x},{cy} {},{y} {},{y} {},{cy} {},{} {},{}\"{tag} fill=\"white\" stroke=\"black\"/>",
                    x + e,
                    x + w - e,
                    x + w,
                    x + w - e,
                    y + h,
                    x + e,
                    y + h
                );
                if node.calls {
                    bars(&mut o, [x + e, x + w - e], y, h);
                }
            }
            shape => {
                let round = matches!(shape, Shape::Start | Shape::End);
                let rx = if round { " rx=\"12\"" } else { "" };
                let _ = writeln!(
                    o,
                    "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\"{rx}{tag} fill=\"white\" stroke=\"black\"/>"
                );
                if node.calls {
                    bars(&mut o, [x + 6, x + w - 6], y, h);
                }
            }
        }
        for (i, line) in node.label.iter().enumerate() {
            let _ = writeln!(
                o,
                "<text x=\"{text_x}\" y=\"{}\">{}</text>",
                y + 23 + 20 * i as i32,
                escape(line)
            );
        }
    }
    for (a, route) in g.arrows.iter().zip(&l.routes) {
        let points: Vec<String> = route.iter().map(|(x, y)| format!("{x},{y}")).collect();
        let _ = writeln!(
            o,
            "<polyline points=\"{}\" fill=\"none\" stroke=\"black\" marker-end=\"url(#{arrow})\"/>",
            points.join(" ")
        );
        if let (Some(word), Some(&(x0, y0))) = (a.kind.label(), route.first()) {
            let _ = writeln!(
                o,
                "<text x=\"{}\" y=\"{}\" font-size=\"12\">{word}</text>",
                x0 + 4,
                y0 + 12
            );
        }
    }
    o.push_str("</svg>\n");
    o
}

#[cfg(test)]
mod tests {
    use super::super::test_support::graph_of;
    use super::*;

    fn chart(text: &str) -> String {
        let g = graph_of(text);
        svg(
            "x.gloss: feature start",
            &g,
            &super::super::layout::layout(&g),
        )
    }

    fn step_chart(text: &str, n: usize) -> String {
        let g = graph_of(text);
        render("x", &g, &super::super::layout::layout(&g), Some(n))
    }

    /// A guard, not a red test: it is green before `render` exists, because `svg` already
    /// writes these bytes. It keeps `svg` equal to `render(.., None)`.
    #[test]
    fn the_plain_svg_is_unchanged() {
        let g = graph_of("feature start\n  show 1\n");
        let l = super::super::layout::layout(&g);
        let plain = svg("x", &g, &l);
        assert_eq!(plain, render("x", &g, &l, None));
        assert!(plain.contains("<marker id=\"arrow\""), "{plain}");
        assert!(!plain.contains("data-"), "{plain}");
    }

    const STEP_PROGRAM: &str = "feature start\n  if 1 is 1\n    show 1\n  for each i from 1 to 2\n    show i\n  run helper\n\nfeature helper\n  show 2\n";

    #[test]
    fn a_step_chart_marks_every_box_with_its_line() {
        let s = step_chart(STEP_PROGRAM, 0);
        let shapes: Vec<&str> = s
            .lines()
            .filter(|l| l.starts_with("<rect x=") || l.starts_with("<polygon"))
            .collect();
        assert_eq!(shapes.len(), 7, "{s}");
        let want = [
            ("feature start", 1),
            ("if 1 is 1", 2),
            ("show 1", 3),
            ("for each", 4),
            ("show i", 5),
            ("run helper", 6),
            ("end", 6),
        ];
        assert_eq!(s.matches(" data-line=\"").count(), shapes.len(), "{s}");
        let all: Vec<&str> = s.lines().collect();
        for (shape, (label, _)) in shapes.iter().zip(&want) {
            let at = all.iter().position(|l| l == shape).unwrap();
            let text = all[at..].iter().find(|l| l.starts_with("<text")).unwrap();
            assert!(text.contains(&format!(">{label}")), "{label}: {text}");
        }
        let lines: Vec<u32> = shapes
            .iter()
            .map(|l| {
                let at = l.find(" data-line=\"").expect(l) + 12;
                l[at..l[at..].find('"').unwrap() + at].parse().unwrap()
            })
            .collect();
        let want_lines: Vec<u32> = want.iter().map(|w| w.1).collect();
        assert_eq!(lines, want_lines, "{s}");
        // The end box shares its line with the last statement; only it has data-end.
        assert_eq!(s.matches(" data-end=\"1\"").count(), 1, "{s}");
        assert!(shapes[6].contains(" data-end=\"1\""), "{s}");
        assert!(!shapes[5].contains("data-end"), "{s}");
    }

    #[test]
    fn a_decision_keeps_its_polygon_with_data_line() {
        let s = step_chart(STEP_PROGRAM, 0);
        let poly = s.lines().find(|l| l.starts_with("<polygon")).expect(&s);
        assert!(
            poly.ends_with("\" data-line=\"2\" fill=\"white\" stroke=\"black\"/>"),
            "{s}"
        );
    }

    #[test]
    fn two_step_charts_use_different_marker_ids() {
        let (a, b) = (step_chart(STEP_PROGRAM, 0), step_chart(STEP_PROGRAM, 1));
        assert!(a.contains("<marker id=\"arrow-0\""), "{a}");
        assert!(a.contains("marker-end=\"url(#arrow-0)\""), "{a}");
        assert!(b.contains("<marker id=\"arrow-1\""), "{b}");
        assert!(!b.contains("arrow-0"), "{b}");
    }

    #[test]
    fn a_step_chart_differs_from_the_plain_one_only_in_those_attributes() {
        let g = graph_of(STEP_PROGRAM);
        let l = super::super::layout::layout(&g);
        let step = render("x", &g, &l, Some(3));
        let mut stripped = step
            .replace(" data-end=\"1\"", "")
            .replace("arrow-3", "arrow");
        while let Some(at) = stripped.find(" data-line=\"") {
            let end = stripped[at + 12..].find('"').unwrap() + at + 13;
            stripped.replace_range(at..end, "");
        }
        assert_eq!(stripped, svg("x", &g, &l));
    }

    #[test]
    fn escape_replaces_the_four_characters() {
        assert_eq!(escape("a<b>&\"c\""), "a&lt;b&gt;&amp;&quot;c&quot;");
    }

    #[test]
    fn a_one_statement_chart() {
        let want = "\
<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"213\" height=\"188\" viewBox=\"0 0 213 188\" font-family=\"monospace\" font-size=\"15\">
<title>x.gloss: feature start</title>
<defs><marker id=\"arrow\" viewBox=\"0 0 10 10\" refX=\"10\" refY=\"5\" markerWidth=\"8\" markerHeight=\"8\" orient=\"auto\"><path d=\"M0,0 L10,5 L0,10 z\"/></marker></defs>
<rect width=\"100%\" height=\"100%\" fill=\"white\"/>
<rect x=\"16\" y=\"16\" width=\"141\" height=\"36\" rx=\"12\" fill=\"white\" stroke=\"black\"/>
<text x=\"28\" y=\"39\">feature start</text>
<rect x=\"47\" y=\"76\" width=\"78\" height=\"36\" fill=\"white\" stroke=\"black\"/>
<text x=\"59\" y=\"99\">show 1</text>
<rect x=\"61\" y=\"136\" width=\"51\" height=\"36\" rx=\"12\" fill=\"white\" stroke=\"black\"/>
<text x=\"73\" y=\"159\">end</text>
<polyline points=\"86,52 86,76\" fill=\"none\" stroke=\"black\" marker-end=\"url(#arrow)\"/>
<polyline points=\"86,112 86,136\" fill=\"none\" stroke=\"black\" marker-end=\"url(#arrow)\"/>
</svg>
";
        assert_eq!(chart("feature start\n  show 1\n"), want);
    }

    #[test]
    fn labels_are_escaped() {
        let s = chart("feature start\n  show \"a<b & \"\"c\"\"\"\n");
        assert!(
            s.contains(">show &quot;a&lt;b &amp; &quot;&quot;c&quot;&quot;&quot;</text>"),
            "{s}"
        );
    }

    #[test]
    fn a_decision_and_a_call_chart() {
        let want = "\
<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"253\" height=\"248\" viewBox=\"0 0 253 248\" font-family=\"monospace\" font-size=\"15\">
<title>x.gloss: feature start</title>
<defs><marker id=\"arrow\" viewBox=\"0 0 10 10\" refX=\"10\" refY=\"5\" markerWidth=\"8\" markerHeight=\"8\" orient=\"auto\"><path d=\"M0,0 L10,5 L0,10 z\"/></marker></defs>
<rect width=\"100%\" height=\"100%\" fill=\"white\"/>
<rect x=\"16\" y=\"16\" width=\"141\" height=\"36\" rx=\"12\" fill=\"white\" stroke=\"black\"/>
<text x=\"28\" y=\"39\">feature start</text>
<polygon points=\"16,94 34,76 139,76 157,94 139,112 34,112\" fill=\"white\" stroke=\"black\"/>
<text x=\"46\" y=\"99\">if 1 is 1</text>
<rect x=\"29\" y=\"136\" width=\"114\" height=\"36\" fill=\"white\" stroke=\"black\"/>
<line x1=\"35\" y1=\"136\" x2=\"35\" y2=\"172\" stroke=\"black\"/>
<line x1=\"137\" y1=\"136\" x2=\"137\" y2=\"172\" stroke=\"black\"/>
<text x=\"41\" y=\"159\">run helper</text>
<rect x=\"61\" y=\"196\" width=\"51\" height=\"36\" rx=\"12\" fill=\"white\" stroke=\"black\"/>
<text x=\"73\" y=\"219\">end</text>
<polyline points=\"86,52 86,76\" fill=\"none\" stroke=\"black\" marker-end=\"url(#arrow)\"/>
<polyline points=\"86,112 86,136\" fill=\"none\" stroke=\"black\" marker-end=\"url(#arrow)\"/>
<text x=\"90\" y=\"124\" font-size=\"12\">yes</text>
<polyline points=\"86,172 86,196\" fill=\"none\" stroke=\"black\" marker-end=\"url(#arrow)\"/>
<polyline points=\"157,94 197,94 197,188 86,188 86,196\" fill=\"none\" stroke=\"black\" marker-end=\"url(#arrow)\"/>
<text x=\"161\" y=\"106\" font-size=\"12\">no</text>
</svg>
";
        let text = "feature start\n  if 1 is 1\n    run helper\n\nfeature helper\n  show 2\n";
        assert_eq!(chart(text), want);
    }

    #[test]
    fn a_decision_that_calls_keeps_its_shape_and_gets_bars_at_its_shoulders() {
        let text = "feature start\n  if helper\n    show 1\n\nfeature helper\n  give 1 is 1\n";
        let want = "\
<polygon points=\"16,94 34,76 139,76 157,94 139,112 34,112\" fill=\"white\" stroke=\"black\"/>
<line x1=\"34\" y1=\"76\" x2=\"34\" y2=\"112\" stroke=\"black\"/>
<line x1=\"139\" y1=\"76\" x2=\"139\" y2=\"112\" stroke=\"black\"/>
<text x=\"46\" y=\"99\">if helper</text>
";
        let s = chart(text);
        assert!(s.contains(want), "{s}");
        // The same decision with no call has the polygon and no bars.
        let plain = chart("feature start\n  if 1 is 1\n    show 1\n");
        assert!(!plain.contains("<line"), "{plain}");
    }
}
