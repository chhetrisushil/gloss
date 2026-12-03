//! The step page: what is in it, and that nothing a program prints can change its markup.

mod step_support;

use std::path::Path;

use step_support::timeline_text;

const OPEN: &str = "<script type=\"application/json\" id=\"gloss-data\">";

fn read(path: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// `(page, data)` of a program and its trace, the page named `name`.
fn build(name: &str, gloss: &str, trace: &str) -> (String, String) {
    let (checked, t) = timeline_text(gloss, trace).unwrap_or_else(|e| panic!("{e}"));
    (checked.step_page(name, &t), t.data_json())
}

fn case(stem: &str) -> (String, String) {
    let dir = format!("tests/step_cases/{stem}");
    build(
        "c.gloss",
        &read(&format!("{dir}.gloss")),
        &read(&format!("{dir}.trace")),
    )
}

/// The template's placeholders in order, read from the template itself (the lib's page tests
/// pin the list, so it is written once).
fn placeholders() -> Vec<String> {
    let template = read("src/step/web/page.html");
    let (mut found, mut rest) = (vec![], template.as_str());
    while let Some(from) = rest.find("{{") {
        let to = from + rest[from..].find("}}").expect("a placeholder closes") + 2;
        found.push(rest[from..to].to_string());
        rest = &rest[to..];
    }
    assert!(found.len() >= 6, "{found:?}");
    found
}

/// The text of the data block.
fn data_block(page: &str) -> &str {
    let from = page.find(OPEN).expect("a data block") + OPEN.len();
    &page[from..from + page[from..].find("</script>").expect("it ends")]
}

/// A backslash-u escape written as the JSON does, built so no source text decodes it.
fn esc(c: char) -> String {
    format!("{}u{:04x}", '\\', c as u32)
}

#[test]
fn the_page_has_one_data_block_and_it_is_the_data() {
    let (page, data) = case("loop_list");
    assert_eq!(page.matches(OPEN).count(), 1);
    assert_eq!(data_block(&page), data);
}

#[test]
fn the_only_closing_script_tags_are_the_three_of_the_template() {
    let (page, _) = case("show_markup");
    assert_eq!(page.matches("</script").count(), 3);
}

#[test]
fn a_program_that_prints_markup_cannot_end_a_script() {
    let (page, data) = case("show_markup");
    assert!(!page.contains("<b>x"));
    assert!(!page.contains("</script><b>x"));
    let escaped = format!("{}/script{}{}b{}x", esc('<'), esc('>'), esc('<'), esc('>'));
    assert!(data.contains(&escaped), "{data}");
    // No raw markup characters from program text reach the data block's bytes.
    let block = data_block(&page);
    assert!(!block.contains(['<', '>', '&']), "{block}");
}

#[test]
fn a_closing_tag_in_mixed_case_is_not_special() {
    // The JSON escapes `<`, so no case of `</script` can appear in the data.
    let gloss = "feature start\n  show \"</ScRiPt><i>\"\n";
    let trace = "{\"line\":2,\"event\":\"show\",\"text\":\"</ScRiPt><i>\"}\n";
    let (page, _) = build("c.gloss", gloss, trace);
    assert_eq!(page.to_lowercase().matches("</script").count(), 3);
    assert!(!page.contains("<i>"));
}

#[test]
fn a_program_that_prints_a_placeholder_is_not_expanded() {
    // All six are printed, and the name holds one, so the data, the chart labels and the title
    // each hold placeholders: a fill that replaces one placeholder before another, in any order,
    // expands something.
    let placeholders = placeholders();
    let all = placeholders.concat();
    let gloss = format!("feature start\n  show \"{all}\"\n");
    let trace = format!("{{\"line\":2,\"event\":\"show\",\"text\":\"{all}\"}}\n");
    let name = "{{data}}.gloss";
    let (page, data) = build(name, &gloss, &trace);
    let charts = gloss::check_program(&gloss).1.unwrap().step_charts(name);
    for p in placeholders.iter().map(String::as_str) {
        // The text is in the data (caption, output), in the chart labels and in the title.
        let in_data = data.matches(p).count();
        assert!(in_data >= 1);
        let in_charts: usize = charts.iter().map(|c| c.svg.matches(p).count()).sum();
        let in_title = name.matches(p).count();
        assert_eq!(
            page.matches(p).count(),
            in_data + in_charts + in_title,
            "{p} expanded or lost"
        );
    }
    for file in ["model.js", "view.js", "style.css"] {
        let text = read(&format!("src/step/web/{file}"));
        assert_eq!(page.matches(&text).count(), 1, "{file} appears once");
    }
}

#[test]
fn the_title_is_html_escaped_wherever_it_appears() {
    // A feature name cannot be hostile: identifiers rule that out (page.rs tests the attribute).
    let gloss = read("tests/step_cases/loop_list.gloss");
    let trace = read("tests/step_cases/loop_list.trace");
    let (page, _) = build("a<b>&'\".gloss", &gloss, &trace);
    assert!(page.contains("<title>a&lt;b&gt;&amp;&#39;&quot;.gloss - steps</title>"));
    assert!(!page.contains("a<b>"), "a raw title leaked");
    assert!(!page.contains("&'\""), "a raw title leaked");
    assert_eq!(page.matches("</script").count(), 3);
}

#[test]
fn the_page_embeds_the_web_files_and_the_template_text_verbatim() {
    let (page, _) = case("loop_list");
    // The template's text between its placeholders appears in the page, in order.
    let mut pieces = vec![read("src/step/web/page.html")];
    for p in placeholders() {
        let last = pieces.pop().unwrap();
        let (before, after) = last.split_once(p.as_str()).unwrap();
        pieces.extend([before.to_string(), after.to_string()]);
    }
    let mut at = 0;
    for piece in &pieces {
        let found = page[at..]
            .find(piece.as_str())
            .expect("a template piece is lost");
        at += found + piece.len();
    }
    for file in ["style.css", "model.js", "view.js"] {
        assert!(
            page.contains(&read(&format!("src/step/web/{file}"))),
            "{file}"
        );
    }
}

#[test]
fn a_page_of_a_trace_with_no_events_has_zero_steps() {
    let (page, data) = build("c.gloss", "feature start\n  show \"x\"\n", "");
    assert!(data.contains("\"steps\":[]"), "{data}");
    assert_eq!(data_block(&page), data);
}

#[test]
fn only_the_mount_line_names_a_timer() {
    let js = read("src/step/web/view.js");
    let lines: Vec<&str> = js
        .lines()
        .filter(|l| l.contains("setInterval") || l.contains("setTimeout"))
        .collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let l = lines[0];
    assert!(
        l.starts_with("  GlossView.mount(document, GlossModel,"),
        "{l}"
    );
    assert!(l.contains("typeof setInterval === \"function\""), "{l}");
    assert!(!js.contains("setTimeout"));
}

#[test]
fn the_css_has_a_dark_scheme_and_a_sticky_toolbar() {
    let css = read("src/step/web/style.css");
    assert!(css.contains("@media (prefers-color-scheme: dark)"));
    let rule = |sel: &str| {
        let from = css.find(sel).unwrap_or_else(|| panic!("no rule {sel}"));
        css[from..from + css[from..].find('}').unwrap()].to_string()
    };
    assert!(rule(".toolbar {").contains("position: sticky"));
    assert!(rule(".chartpanel {").contains("overflow: auto"));
    assert!(rule(".toolbar {").contains("flex-wrap: wrap"));
    assert!(rule(":root {").contains("color-scheme: light dark"));
    // B2: two columns at wide widths only; the base layout is one column.
    let wide = &css[css
        .find("@media (min-width: 70rem)")
        .expect("a wide-window rule")..];
    let wide = &wide[..wide.find("\n}").unwrap()];
    assert!(
        wide.contains(".columns {") && wide.contains("display: grid"),
        "{wide}"
    );
    assert!(
        wide.contains("grid-template-columns: minmax(0, 1fr) minmax(0, 1fr)"),
        "{wide}"
    );
    assert!(
        !css[..css.find("@media").unwrap()].contains("grid"),
        "grid outside the query"
    );
    // The dark block holds real declarations: a page colour, a current row and a lit chart frame.
    let dark = &css[css.find("@media (prefers-color-scheme: dark)").unwrap()..];
    let decl = |sel: &str, prop: &str| {
        let at = dark
            .find(sel)
            .unwrap_or_else(|| panic!("dark has no {sel}"));
        let body = &dark[at..at + dark[at..].find('}').unwrap()];
        assert!(body.contains(prop), "{sel} lacks {prop}: {body}");
    };
    decl("body {", "background:");
    decl("body {", " color:");
    decl(".source .row.current {", "background:");
    decl(".chartpanel {", "background: #fff");
}
