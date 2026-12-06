//! `gloss flowchart`: a feature's statements as a graph, then a layout and SVG text (§4.11).

#[cfg(test)]
mod check;
mod graph;
mod layout;
mod overview;
mod overview_draw;
mod route;
mod svg;
#[cfg(test)]
mod test_support;
mod text;

use crate::ast::program::Program;
use crate::check::TypeInfo;
use crate::source::Source;

/// The stem of a chart's file name: `name` without `.gloss`.
pub(crate) fn stem(name: &str) -> &str {
    name.strip_suffix(".gloss").unwrap_or(name)
}

/// One `(file name, svg)` pair per feature, in source order; the stem is `name` without `.gloss`.
pub(crate) fn charts(
    program: &Program,
    src: &Source,
    types: &TypeInfo,
    name: &str,
) -> Vec<(String, String)> {
    let stem = stem(name);
    program
        .features()
        .map(|f| {
            let (g, title) = (
                graph::graph(f, src, types),
                format!("{name}: feature {}", f.name),
            );
            let svg = svg::svg(&title, &g, &layout::layout(&g));
            (format!("{stem}.{}.svg", f.name), svg)
        })
        .collect()
}

/// The program overview's SVG, titled `title`.
pub(crate) fn overview_chart(
    loaded: &crate::program::load::Loaded,
    types: &TypeInfo,
    title: &str,
) -> String {
    overview_draw::overview_svg(title, &overview::overview(loaded, types))
}

/// One feature's chart for the step page: `data-line` on every box, its own marker id.
pub struct StepChart {
    /// The feature's name, raw: escape it before writing it into HTML.
    pub feature: String,
    /// The SVG text, already escaped.
    pub svg: String,
}

/// One `StepChart` per feature, in source order; feature `n` uses the marker id `arrow-{first+n}`
/// (P10), `first` being how many charts came before, so ids stay unique across files.
pub(crate) fn step_charts(
    program: &Program,
    src: &Source,
    types: &TypeInfo,
    name: &str,
    first: usize,
) -> Vec<StepChart> {
    program
        .features()
        .enumerate()
        .map(|(n, f)| {
            let g = graph::graph(f, src, types);
            let title = format!("{name}: feature {}", f.name);
            let svg = svg::render(&title, &g, &layout::layout(&g), Some(first + n));
            StepChart {
                feature: f.name.to_string(),
                svg,
            }
        })
        .collect()
}

pub use text::{ChartArrow, ChartBox, TextChart};

/// One `TextChart` per feature, in source order.
pub(crate) fn text_charts(program: &Program, src: &Source, types: &TypeInfo) -> Vec<TextChart> {
    let chart = |f: &crate::ast::program::FeatureDecl| {
        let g = graph::graph(f, src, types);
        text::chart(&f.name, &g, &layout::layout(&g))
    };
    program.features().map(chart).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn step_charts_follow_source_order_with_their_own_markers() {
        let text = "feature start\n  show 1\n\nfeature other\n  show 2\n";
        let (_, checked) = crate::check_program(text);
        let out = checked.unwrap().step_charts("x.gloss");
        let names: Vec<&str> = out.iter().map(|c| c.feature.as_str()).collect();
        assert_eq!(names, ["start", "other"]);
        assert!(out[0].svg.contains("<marker id=\"arrow-0\""));
        assert!(out[1].svg.contains("<marker id=\"arrow-1\""));
    }

    fn text_charts_of(text: &str) -> Vec<super::TextChart> {
        crate::check_program(text).1.unwrap().text_charts()
    }

    #[test]
    fn one_chart_per_feature_in_source_order() {
        let out = text_charts_of("feature start\n  show 1\n\nfeature helper\n  show 2\n");
        let names: Vec<&str> = out.iter().map(|c| c.feature.as_str()).collect();
        assert_eq!(names, ["start", "helper"]);
        let c = &out[1];
        assert_eq!((c.cells.len(), c.conflicts), (c.width * c.height, 0));
        let text = c.text();
        assert!(
            text.ends_with("└─────┘\n") && !text.contains(" \n"),
            "{text}"
        );
        assert_eq!(
            (c.cell(0, 0), c.cell(c.width, 0), c.cell(0, c.height)),
            ('┌', ' ', ' ')
        );
    }

    #[test]
    fn a_text_chart_labels_a_continued_statement_from_the_written_text() {
        let out = text_charts_of("feature start\n  show 1,\n    2\n");
        let end = out[0].boxes.iter().find(|b| b.end).unwrap();
        assert_eq!(end.line, 3, "the written text ends it on its last line");
    }

    #[test]
    fn lit_gives_the_end_box_alone_on_the_line_it_shares() {
        let c = &text_charts_of("feature start\n  show 1\n")[0];
        let at = |f: fn(&super::ChartBox) -> bool| c.boxes.iter().position(f).unwrap();
        let (show, end) = (at(|b| b.label[0] == "show 1"), at(|b| b.end));
        assert_eq!(c.boxes[show].line, c.boxes[end].line);
        let line = c.boxes[show].line;
        assert_eq!(
            (c.lit(line, true), c.lit(line, false)),
            (vec![end], vec![show])
        );
        assert!(c.lit(99, false).is_empty());
    }

    #[test]
    fn lit_follows_the_web_views_rule_over_call_recursion() {
        let case = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/trace_cases/call_recursion"
        );
        let text = std::fs::read_to_string(format!("{case}.gloss")).unwrap();
        let trace = std::fs::read_to_string(format!("{case}.trace")).unwrap();
        let checked = crate::check_program(&text).1.unwrap();
        let charts = checked.text_charts();
        let t = checked.timeline(&trace).unwrap();
        let mut m = t.initial();
        let (mut line_steps, mut leaves) = (0, 0);
        for s in &t.steps {
            for ch in &s.changes {
                m.apply(ch).unwrap();
            }
            let c = &m.cursor;
            let chart = charts.iter().find(|x| x.feature == c.feature).unwrap();
            let lit = chart.lit(c.line, c.end);
            if c.end {
                leaves += 1;
                assert!(lit.len() == 1 && chart.boxes[lit[0]].end);
            } else {
                line_steps += 1;
                assert!(lit.len() <= 1 && lit.iter().all(|&i| !chart.boxes[i].end));
                let has = chart.boxes.iter().any(|b| !b.end && b.line == c.line);
                assert_eq!(lit.len(), usize::from(has), "line {}", c.line);
            }
        }
        assert!(line_steps > 3 && leaves > 0);
    }

    #[test]
    fn charts_are_named_by_stem_and_feature_in_source_order() {
        let text = "feature start\n  show 1\n\nfeature other\n  show 2\n";
        let (_, checked) = crate::check_program(text);
        let checked = checked.unwrap();
        let src = crate::source::Source::new(text);
        let out = super::charts(checked.program(), &src, &checked.types, "x.gloss");
        let names: Vec<&str> = out.iter().map(|c| c.0.as_str()).collect();
        assert_eq!(names, ["x.start.svg", "x.other.svg"]);
        assert!(out[1].1.contains("<title>x.gloss: feature other</title>\n"));
    }

    #[test]
    fn a_feature_ending_in_a_continued_statement_ends_on_its_last_line() {
        let text = "feature start\n  show 1,\n    2\n";
        let (_, checked) = crate::check_program(text);
        let checked = checked.unwrap();
        let feature = checked.program().features().next().unwrap();
        let end = |src: &crate::source::Source| {
            let g = super::graph::graph(feature, src, &checked.types);
            g.nodes.last().unwrap().line
        };
        assert_eq!(end(checked.written()), 3);
        assert_eq!(end(checked.src()), 2, "the joined source ends it early");
    }
}
