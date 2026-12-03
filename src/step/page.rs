//! The step page: one self-contained HTML file. Every piece of text in it may come from the traced
//! program, so the template is filled by one pass over its own text (a placeholder inside a value
//! is never looked at again), HTML text goes through `html_escape`, and the data is JSON that
//! escapes `<`, `>` and `&`.

const TEMPLATE: &str = include_str!("web/page.html");
const CSS: &str = include_str!("web/style.css");
const MODEL_JS: &str = include_str!("web/model.js");
const VIEW_JS: &str = include_str!("web/view.js");

/// `& < > " '` as character references, so the text is safe in element text and in attributes.
/// Not the flowchart's `svg::escape`: that one stays at four characters because the `.svg` files
/// `gloss flowchart` writes must not change a byte (D82), and an SVG title needs no more.
fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// The page. `charts` is `(feature, svg)` with the feature raw and the svg already escaped.
pub(crate) fn page(title: &str, data_json: &str, charts: &[(String, String)]) -> String {
    let mut chart_html = String::new();
    for (feature, svg) in charts {
        chart_html.push_str("<div class=\"chart\" data-feature=\"");
        chart_html.push_str(&html_escape(feature));
        chart_html.push_str("\">");
        chart_html.push_str(svg);
        chart_html.push_str("</div>");
    }
    let title = html_escape(title);
    let values: [(&str, &str); 6] = [
        ("{{title}}", &title),
        ("{{css}}", CSS),
        ("{{charts}}", &chart_html),
        ("{{data}}", data_json),
        ("{{model_js}}", MODEL_JS),
        ("{{view_js}}", VIEW_JS),
    ];
    // Split the template once: copy its text up to the next placeholder, then that value.
    let mut out = String::with_capacity(TEMPLATE.len() + data_json.len() + chart_html.len());
    let mut rest = TEMPLATE;
    while let Some(at) = rest.find("{{") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match values.iter().find(|(name, _)| rest.starts_with(name)) {
            Some((name, value)) => {
                out.push_str(value);
                rest = &rest[name.len()..];
            }
            None => {
                out.push_str("{{");
                rest = &rest[2..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_escape_covers_the_five_characters() {
        assert_eq!(html_escape("a<b>&'\""), "a&lt;b&gt;&amp;&#39;&quot;");
    }

    #[test]
    fn a_hostile_feature_name_cannot_leave_its_attribute() {
        // Identifiers rule such a name out; the page does not rely on that.
        let charts = [("x\"><b>".to_string(), "<svg></svg>".to_string())];
        let html = page("t", "{}", &charts);
        assert!(html.contains("data-feature=\"x&quot;&gt;&lt;b&gt;\"><svg></svg></div>"));
        assert!(!html.contains("<b>"));
    }

    const PLACEHOLDERS: [&str; 6] = [
        "{{title}}",
        "{{css}}",
        "{{charts}}",
        "{{data}}",
        "{{model_js}}",
        "{{view_js}}",
    ];

    #[test]
    fn the_template_has_each_placeholder_once_in_order() {
        let mut at = 0;
        for p in PLACEHOLDERS {
            assert_eq!(TEMPLATE.matches(p).count(), 1, "{p}");
            let found = TEMPLATE.find(p).unwrap();
            assert!(found > at, "{p} is out of order");
            at = found;
        }
        assert_eq!(TEMPLATE.matches("{{").count(), PLACEHOLDERS.len());
        for (name, text) in [("css", CSS), ("model.js", MODEL_JS), ("view.js", VIEW_JS)] {
            assert!(!text.contains("{{"), "{name} holds a placeholder");
        }
    }

    #[test]
    fn the_web_files_hold_nothing_forbidden() {
        let banned = [
            "<!--",
            "http:",
            "https:",
            "fetch(",
            "xmlhttprequest",
            "import(",
            "innerhtml",
            "outerhtml",
            "insertadjacenthtml",
            "document.write",
            "eval(",
        ];
        let files = [
            ("page.html", TEMPLATE),
            ("style.css", CSS),
            ("model.js", MODEL_JS),
            ("view.js", VIEW_JS),
        ];
        for (file, text) in files {
            let lower = text.to_ascii_lowercase();
            for b in banned {
                assert!(!lower.contains(b), "{file} holds {b}");
            }
            // Only the template closes its three scripts and its one style.
            let own = file == "page.html";
            assert_eq!(
                lower.matches("</script").count(),
                if own { 3 } else { 0 },
                "{file}"
            );
            assert_eq!(lower.matches("</style").count(), usize::from(own), "{file}");
        }
    }

    #[test]
    fn the_policy_is_the_first_element_of_the_head() {
        let policy = "<head><meta http-equiv=\"Content-Security-Policy\" content=\"default-src \
            'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; base-uri 'none'; \
            form-action 'none'\">";
        assert!(page("t", "{}", &[]).contains(policy));
        assert!(TEMPLATE.contains(policy));
    }
}
