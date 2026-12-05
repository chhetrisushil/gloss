use crate::chars::spell_invisible;
use crate::source::Source;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub line: Option<u32>,
    pub source_line: String,
    pub problem: String,
    pub suggestion: Option<String>,
    /// The unit index and path of the file this is about; `None` for the main file.
    pub file: Option<(u32, String)>,
}

/// The most characters of a source line a rendered message repeats.
const MAX_ECHO: usize = 200;

/// `text` as echoed in a message: cut at `MAX_ECHO` characters, ending in "…", with every
/// character that cannot be seen written as `\u{XXXX}`.
pub(crate) fn echoed(text: &str) -> String {
    let mut chars = text.chars();
    let kept: String = chars.by_ref().take(MAX_ECHO).collect();
    let kept = spell_invisible(&kept);
    if chars.next().is_some() {
        format!("{kept}…")
    } else {
        kept
    }
}

impl Diagnostic {
    fn at(severity: Severity, src: &Source, line: u32, problem: impl Into<String>) -> Self {
        Diagnostic {
            severity,
            line: Some(line),
            source_line: src.line(line).trim().to_string(),
            problem: problem.into(),
            suggestion: None,
            file: None,
        }
    }

    pub fn error(src: &Source, line: u32, problem: impl Into<String>) -> Self {
        Self::at(Severity::Error, src, line, problem)
    }

    pub fn warning(src: &Source, line: u32, problem: impl Into<String>) -> Self {
        Self::at(Severity::Warning, src, line, problem)
    }

    pub fn program(problem: impl Into<String>) -> Self {
        Diagnostic {
            severity: Severity::Error,
            line: None,
            source_line: String::new(),
            problem: problem.into(),
            suggestion: None,
            file: None,
        }
    }

    pub fn suggest(mut self, form: impl Into<String>) -> Self {
        self.suggestion = Some(form.into());
        self
    }

    /// Says the message is about the file at `path`, the unit with this index.
    pub fn in_file(mut self, index: u32, path: &str) -> Diagnostic {
        self.file = Some((index, path.to_string()));
        self
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// The source line as echoed in a message: cut at `MAX_ECHO` characters, ending in "…".
    /// Every character that cannot be seen is written as `\u{XXXX}`.
    fn echoed_line(&self) -> String {
        echoed(&self.source_line)
    }

    pub fn render(&self) -> String {
        // A problem that already ends in a question mark takes no full stop.
        let stop = if self.problem.ends_with('?') { "" } else { "." };
        let tag = if self.severity == Severity::Warning {
            "warning: "
        } else {
            ""
        };
        let mut out = match (self.line, &self.file) {
            (Some(n), file) => {
                let (at, gap) = file.as_ref().map_or(("", ""), |(_, p)| (p.as_str(), " "));
                format!(
                    "{at}{gap}line {n}: {tag}{}. {}{stop}",
                    self.echoed_line(),
                    self.problem
                )
            }
            (None, Some((_, path))) => format!("{path}: {tag}{}{stop}", self.problem),
            (None, None) => format!("{tag}{}{stop}", self.problem),
        };
        if let Some(s) = &self.suggestion {
            out.push_str(&format!(" Did you mean {s}?"));
        }
        out
    }
}

/// By unit index first (no file is the main file, unit 0), so a used file's file-level
/// message comes after every main-file message. Within a unit: program-level first,
/// then by line, errors before warnings on the same line.
pub fn sort(diags: &mut [Diagnostic]) {
    diags.sort_by_key(|d| {
        (
            d.file.as_ref().map_or(0, |(i, _)| *i),
            d.line.map_or(0, |n| n as u64 + 1),
            d.severity,
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Source;

    #[test]
    fn renders_spec_example_exactly() {
        let src = Source::new("feature start\n  x\n  set total as 0\n");
        let d = Diagnostic::error(&src, 3, "set needs to").suggest("set total to 0");
        assert_eq!(
            d.render(),
            "line 3: set total as 0. set needs to. Did you mean set total to 0?"
        );
    }

    #[test]
    fn an_echoed_line_writes_invisible_characters_out() {
        let src = Source::new("table t of E in \"a\u{200F}b\u{A0}c\td\"\n");
        let d = Diagnostic::error(&src, 1, "bad");
        assert_eq!(
            d.render(),
            "line 1: table t of E in \"a\\u{200F}b\\u{00A0}c\\u{0009}d\". bad."
        );
    }

    #[test]
    fn renders_warning_and_program_level() {
        let src = Source::new("a\nb\nc\n  set totl to 5\n");
        let w = Diagnostic::warning(&src, 4, "totl is set but never used");
        assert_eq!(
            w.render(),
            "line 4: warning: set totl to 5. totl is set but never used."
        );
        let p =
            Diagnostic::program("This program has no feature start, so it has nowhere to begin");
        assert_eq!(
            p.render(),
            "This program has no feature start, so it has nowhere to begin."
        );
    }

    #[test]
    fn sorts_program_first_then_line_then_errors_first() {
        let src = Source::new("a\nb\nc\n");
        let mut v = vec![
            Diagnostic::warning(&src, 2, "w2"),
            Diagnostic::error(&src, 3, "e3"),
            Diagnostic::error(&src, 2, "e2"),
            Diagnostic::program("p"),
        ];
        sort(&mut v);
        let order: Vec<&str> = v.iter().map(|d| d.problem.as_str()).collect();
        assert_eq!(order, ["p", "e2", "w2", "e3"]);
    }

    #[test]
    fn a_very_long_source_line_is_cut() {
        let long = format!("show {}", "x".repeat(500));
        let src = Source::new(&format!("feature start\n  {long}\n"));
        let d = Diagnostic::error(&src, 2, "p");
        let expected_line = format!("{}…", &long[..200]);
        assert_eq!(d.render(), format!("line 2: {expected_line}. p."));
        let exact = "y".repeat(200);
        let d = Diagnostic::error(&Source::new(&exact), 1, "p");
        assert_eq!(d.render(), format!("line 1: {exact}. p."));
    }

    #[test]
    fn a_question_takes_no_full_stop() {
        let src = Source::new("a\n  set totl to 5\n");
        let w = Diagnostic::warning(&src, 2, "new name totl; did you mean total?");
        assert_eq!(
            w.render(),
            "line 2: warning: set totl to 5. new name totl; did you mean total?"
        );
    }

    #[test]
    fn a_message_about_another_file_starts_with_its_path() {
        let src = Source::new("a\nb\nc\nd\n");
        let main = Diagnostic::error(&src, 4, "x").render();
        let other = Diagnostic::error(&src, 4, "x")
            .in_file(1, "reports.gloss")
            .render();
        assert!(other.starts_with("reports.gloss line 4: "), "{other}");
        assert_eq!(
            other["reports.gloss line 4: ".len()..],
            main["line 4: ".len()..]
        );
    }

    #[test]
    fn a_line_warning_in_another_file_names_the_file() {
        let src = Source::new("a\n  set totl to 5\n");
        let w = Diagnostic::warning(&src, 2, "totl is set but never used").in_file(1, "r.gloss");
        assert_eq!(
            w.render(),
            "r.gloss line 2: warning: set totl to 5. totl is set but never used."
        );
    }

    #[test]
    fn a_file_level_message_names_the_file() {
        let d = Diagnostic::program("p").in_file(2, "a/b.gloss");
        assert_eq!(d.render(), "a/b.gloss: p.");
        let q = Diagnostic::program("which?").in_file(2, "a/b.gloss");
        assert_eq!(q.render(), "a/b.gloss: which?");
    }

    #[test]
    fn a_file_level_warning_names_the_file() {
        let mut w = Diagnostic::program("never used").in_file(1, "r.gloss");
        w.severity = Severity::Warning;
        assert_eq!(w.render(), "r.gloss: warning: never used.");
    }

    #[test]
    fn a_main_file_message_is_unchanged() {
        let src = Source::new("a\n");
        let d = Diagnostic::error(&src, 1, "x");
        assert_eq!(d.file, None);
        assert_eq!(d.render(), "line 1: a. x.");
        assert_eq!(Diagnostic::program("p").render(), "p.");
    }

    #[test]
    fn a_same_line_tie_inside_a_used_file_puts_the_error_first() {
        let src = Source::new("a\nb\n");
        let mut v = vec![
            Diagnostic::warning(&src, 2, "w2").in_file(1, "a.gloss"),
            Diagnostic::error(&src, 2, "e2").in_file(1, "a.gloss"),
            Diagnostic::error(&src, 1, "e1").in_file(1, "a.gloss"),
            Diagnostic::error(&src, 1, "main").in_file(0, "m.gloss"),
        ];
        sort(&mut v);
        let order: Vec<&str> = v.iter().map(|d| d.problem.as_str()).collect();
        assert_eq!(order, ["main", "e1", "e2", "w2"]);
    }

    #[test]
    fn sorting_puts_files_in_load_order() {
        let src = Source::new("a\nb\nc\n");
        let mut v = vec![
            Diagnostic::error(&src, 1, "u2").in_file(2, "b.gloss"),
            Diagnostic::program("u1-file").in_file(1, "a.gloss"),
            Diagnostic::warning(&src, 2, "u0-w2"),
            Diagnostic::error(&src, 3, "u0-e3"),
            Diagnostic::error(&src, 2, "u0-e2"),
            Diagnostic::error(&src, 1, "u1-l1").in_file(1, "a.gloss"),
        ];
        sort(&mut v);
        let order: Vec<&str> = v.iter().map(|d| d.problem.as_str()).collect();
        assert_eq!(order, ["u0-e2", "u0-w2", "u0-e3", "u1-file", "u1-l1", "u2"]);
    }
}
