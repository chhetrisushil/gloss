#![deny(unsafe_code)]
pub mod approve;
pub mod ast;
pub mod chars;
pub mod check;
pub mod cli;
pub mod diag;
pub(crate) mod explain;
pub(crate) mod flowchart;
pub mod format;
pub mod ir;
#[cfg(test)]
mod irsim;
pub mod lexer;
pub mod lower;
pub mod number;
pub mod parser;
pub mod permissions;
pub mod program;
pub mod runtime;
pub mod source;
pub mod step;
pub mod target;
#[cfg(test)]
mod testing;
pub mod testrun;
pub mod trace;

pub use flowchart::{ChartArrow, ChartBox, TextChart};

use ast::program::Program;
use diag::Diagnostic;
use source::Source;
pub use target::TargetName;

/// Lexes and parses a whole program. The source returned with it reads a statement written
/// over several lines as one line, which is how diagnostics echo it.
fn front_end(src: &Source) -> Result<(Program, Source), Diagnostic> {
    let toks = lexer::lex(src)?;
    let src = src.with_statements(&lexer::statement_spans(&toks));
    Ok((parser::parse(&toks, &src)?, src))
}

/// Lexes and parses a whole program.
pub fn parse_source(src: &Source) -> Result<Program, Diagnostic> {
    front_end(src).map(|(program, _)| program)
}

/// Rewrites a program in the canonical layout.
pub fn format_source(text: &str) -> Result<String, Diagnostic> {
    let program = parse_source(&Source::new(text))?;
    format::verified(&program, format::format_program(&program))
}

/// Parses and checks a program; returns the parse error alone if parsing
/// fails, else the sorted check diagnostics.
pub fn check_source(text: &str) -> Vec<Diagnostic> {
    match front_end(&Source::new(text)) {
        Ok((program, src)) => check::check(&program, &src).diagnostics,
        Err(d) => vec![d],
    }
}

/// A program that checked without errors, ready to build.
pub struct Checked {
    loaded: program::load::Loaded,
    types: check::TypeInfo,
}

impl Checked {
    /// The main file as written, for the flowcharts, which label a node with each line of a
    /// statement continued over several lines.
    #[cfg(test)]
    fn written(&self) -> &Source {
        &self.loaded.units[0].written
    }

    /// The checked program, for the narrator.
    pub fn program(&self) -> &Program {
        &self.loaded.units[0].program
    }

    #[cfg(test)]
    fn src(&self) -> &Source {
        &self.loaded.units[0].src
    }

    /// The table files this program can touch, as a person approves them at build time.
    pub fn permissions(&self) -> Vec<permissions::Entry> {
        permissions::list_units(&self.loaded)
    }

    /// The files of the program: the main file first.
    pub fn units(&self) -> &[program::load::Unit] {
        &self.loaded.units
    }

    /// Lowers and encodes the program as an x86-64 Linux executable.
    pub fn executable(&self) -> Result<Vec<u8>, Diagnostic> {
        self.executable_for(TargetName::X86_64Linux)
    }

    /// Lowers and encodes the program as an executable for `target`.
    pub fn executable_for(&self, target: TargetName) -> Result<Vec<u8>, Diagnostic> {
        let machine = target::for_name(target).map_err(Diagnostic::program)?;
        let module = lower::lower_units(&self.loaded, &self.types)?;
        machine.executable(&module).map_err(Diagnostic::program)
    }

    /// Lowers and encodes the test executable `gloss test` runs: the features and a driver
    /// that runs each test in a child process of its own.
    pub fn test_executable(&self) -> Result<Vec<u8>, Diagnostic> {
        self.test_executable_for(TargetName::X86_64Linux)
    }

    /// `test_executable` for `target`.
    pub fn test_executable_for(&self, target: TargetName) -> Result<Vec<u8>, Diagnostic> {
        let machine = target::for_name(target).map_err(Diagnostic::program)?;
        let module = self.test_module()?;
        machine.executable(&module).map_err(Diagnostic::program)
    }

    /// The program `test_executable` encodes, before encoding.
    pub fn test_module(&self) -> Result<ir::Module, Diagnostic> {
        lower::lower_tests_units(&self.loaded, &self.types)
    }

    /// Lowers and encodes the executable `gloss trace` runs.
    pub fn trace_executable(&self) -> Result<Vec<u8>, Diagnostic> {
        self.trace_executable_for(TargetName::X86_64Linux)
    }

    /// `trace_executable` for `target`.
    pub fn trace_executable_for(&self, target: TargetName) -> Result<Vec<u8>, Diagnostic> {
        let machine = target::for_name(target).map_err(Diagnostic::program)?;
        let module = self.trace_module()?;
        machine.executable(&module).map_err(Diagnostic::program)
    }

    /// The program `trace_executable` encodes, before encoding.
    pub fn trace_module(&self) -> Result<ir::Module, Diagnostic> {
        lower::lower_trace_units(&self.loaded, &self.types)
    }

    /// The listing `gloss explain` prints for the program, named `name`.
    pub fn explanation(&self, name: &str) -> Result<String, Diagnostic> {
        self.explanation_for(name, TargetName::X86_64Linux)
    }

    /// `explanation` for `target`.
    pub fn explanation_for(&self, name: &str, target: TargetName) -> Result<String, Diagnostic> {
        let machine = target::for_name(target).map_err(Diagnostic::program)?;
        let (module, notes) = lower::lower_explained_units(&self.loaded, &self.types)?;
        let routines = machine.listing(&module).map_err(Diagnostic::program)?;
        Ok(explain::listing(
            name,
            &*machine,
            &self.loaded,
            &self.types,
            &notes,
            &routines,
            &module.texts,
        ))
    }

    /// The flowcharts `gloss flowchart` writes for the program, named `name`: a file name and
    /// the SVG for each feature, in source order: the main file's, then each used file's,
    /// named from its path.
    pub fn flowcharts(&self, name: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for unit in self.units() {
            let unit_name = unit.path.as_deref().unwrap_or(name);
            out.extend(flowchart::charts(
                &unit.program,
                &unit.written,
                &self.types,
                unit_name,
            ));
        }
        out
    }

    /// The overview chart `gloss flowchart` writes after the feature charts: a file name and
    /// the SVG, or `None` for a program in one file. The name is the main file's stem with
    /// `.overview.svg`, or `.overview-of-files.svg` when the main file has a feature `overview`.
    pub fn overview(&self, name: &str) -> Option<(String, String)> {
        if self.loaded.units.len() < 2 {
            return None;
        }
        let stem = flowchart::stem(name);
        let taken = self.program().features().any(|f| &*f.name == "overview");
        let suffix = if taken {
            "overview-of-files"
        } else {
            "overview"
        };
        let svg =
            flowchart::overview_chart(&self.loaded, &self.types, &format!("{name}: overview"));
        Some((format!("{stem}.{suffix}.svg"), svg))
    }

    /// The flowcharts of the step page, named `name`: one per feature, in source order, the main
    /// file's then each used file's, each box tagged with its source line. A used file's feature
    /// is named as a trace names it (`NAME of PATH`), and marker ids run on across files.
    pub fn step_charts(&self, name: &str) -> Vec<flowchart::StepChart> {
        let mut out: Vec<flowchart::StepChart> = Vec::new();
        for unit in self.units() {
            let unit_name = unit.path.as_deref().unwrap_or(name);
            let first = out.len();
            let charts =
                flowchart::step_charts(&unit.program, &unit.written, &self.types, unit_name, first);
            for mut chart in charts {
                if let Some(path) = &unit.path {
                    chart.feature = format!("{} of {path}", chart.feature);
                }
                out.push(chart);
            }
        }
        out
    }

    /// The text-art flowcharts of the terminal step view: one per feature, in source order,
    /// the main file's then each used file's, named as a trace names the feature (`NAME of PATH`).
    pub fn text_charts(&self) -> Vec<flowchart::TextChart> {
        let mut out = Vec::new();
        for unit in self.units() {
            for mut chart in flowchart::text_charts(&unit.program, &unit.written, &self.types) {
                if let Some(path) = &unit.path {
                    chart.feature = format!("{} of {path}", chart.feature);
                }
                out.push(chart);
            }
        }
        out
    }

    /// The step page of `timeline`, named `name`: one self-contained HTML file.
    pub fn step_page(&self, name: &str, timeline: &step::Timeline) -> String {
        let charts: Vec<(String, String)> = self
            .step_charts(name)
            .into_iter()
            .map(|c| (c.feature, c.svg))
            .collect();
        step::page::page(name, &timeline.data_json(), &charts)
    }

    /// The steps of a trace of this program.
    pub fn timeline(&self, trace: &str) -> Result<step::Timeline, step::StepError> {
        step::Timeline::build_units(&self.loaded, trace)
    }

    /// How many tests the program has.
    pub fn test_count(&self) -> usize {
        self.units().iter().map(|u| u.program.tests().count()).sum()
    }
}

/// Parses and checks a program once: the diagnostics, and the program when none is an error.
pub fn check_program(text: &str) -> (Vec<Diagnostic>, Option<Checked>) {
    check_files("main.gloss", text, &program::folder::MemFolder::new(&[]))
}

/// Loads the main file `text`, named `main_name`, and the files it uses from `folder`, then
/// checks them all. Load errors come back as diagnostics, like check errors.
pub fn check_files(
    main_name: &str,
    text: &str,
    folder: &dyn program::folder::Folder,
) -> (Vec<Diagnostic>, Option<Checked>) {
    let (diagnostics, outcome) = check_files_keeping(main_name, text, folder);
    (diagnostics, outcome.ok())
}

/// Like `check_files`, but a program that loaded and has an error gives the files it loaded
/// (`Err(Some(..))`), so a caller can look at them without reading them again; `Err(None)`
/// is a program whose files could not be loaded.
pub fn check_files_keeping(
    main_name: &str,
    text: &str,
    folder: &dyn program::folder::Folder,
) -> (
    Vec<Diagnostic>,
    Result<Checked, Option<program::load::Loaded>>,
) {
    let (mut diagnostics, loaded) = program::load::load(main_name, text, folder);
    let Some(loaded) = loaded else {
        return (diagnostics, Err(None));
    };
    let checked = check::check_units(&loaded);
    diagnostics.extend(checked.diagnostics);
    diag::sort(&mut diagnostics);
    let clean = !diagnostics.iter().any(Diagnostic::is_error);
    let outcome = match checked.types.filter(|_| clean) {
        Some(types) => Ok(Checked { loaded, types }),
        None => Err(Some(loaded)),
    };
    (diagnostics, outcome)
}

/// Checks, lowers and encodes a program as an x86-64 Linux executable. A program with an
/// error, or one that cannot be built yet, gives its diagnostics instead.
pub fn build_executable(text: &str) -> Result<Vec<u8>, Vec<Diagnostic>> {
    match check_program(text) {
        (_, Some(checked)) => checked.executable().map_err(|d| vec![d]),
        (diagnostics, None) => Err(diagnostics),
    }
}

/// `build_executable` for the trace executable: checks, lowers and encodes the program for
/// `gloss trace`. A program with an error gives its diagnostics instead.
pub fn build_trace_executable(text: &str) -> Result<Vec<u8>, Vec<Diagnostic>> {
    match check_program(text) {
        (_, Some(checked)) => checked.trace_executable().map_err(|d| vec![d]),
        (diagnostics, None) => Err(diagnostics),
    }
}

/// `build_executable` for the test executable: checks, lowers and encodes the features and a
/// driver that runs each test. A program with an error, or one that cannot be built yet, gives
/// its diagnostics instead.
pub fn build_test_executable(text: &str) -> Result<Vec<u8>, Vec<Diagnostic>> {
    match check_program(text) {
        (_, Some(checked)) => checked.test_executable().map_err(|d| vec![d]),
        (diagnostics, None) => Err(diagnostics),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn executables_are_built_for_every_target() {
        use crate::target::TargetName::{Arm64Linux, Arm64Macos, X86_64Linux};
        let (_, checked) = super::check_program("feature start\n  show 1\n");
        let checked = checked.unwrap();
        let machine = |t| {
            u16::from_le_bytes(
                checked.executable_for(t).unwrap()[18..20]
                    .try_into()
                    .unwrap(),
            )
        };
        assert_eq!((machine(X86_64Linux), machine(Arm64Linux)), (62, 183));
        let mac = checked.executable_for(Arm64Macos).unwrap();
        assert_eq!(&mac[..4], &0xfeed_facf_u32.to_le_bytes());
    }

    #[test]
    fn a_refused_target_gives_a_program_diagnostic_with_one_full_stop() {
        use crate::target::TargetName::Arm64Macos;
        let (_, checked) = super::check_program("feature start\n  show 1\n");
        let d = checked
            .unwrap()
            .explanation_for("x.gloss", Arm64Macos)
            .unwrap_err();
        assert_eq!(d.line, None);
        assert_eq!(d.problem, "gloss cannot explain for arm64 macOS yet");
        assert_eq!(d.render(), "gloss cannot explain for arm64 macOS yet.");
    }

    #[test]
    fn flowcharts_label_a_continued_statement_on_two_lines() {
        let text = "feature start\n  show 1,\n    2\n";
        let (_, checked) = super::check_program(text);
        let svg = &checked.unwrap().flowcharts("x.gloss")[0].1;
        assert!(svg.contains(">show 1,</text>"), "{svg}");
        assert!(svg.contains(">2</text>"), "{svg}");
    }

    const UTIL: &str = "feature answer\n  give 42\n";
    const CALLER: &str =
        "use \"util.gloss\"\nfeature start\n  set n to answer of util.gloss\n  show n\n";

    #[test]
    fn flowcharts_cover_every_file() {
        use crate::program::folder::MemFolder;
        let used = "feature print_invoice\n  show 1\n";
        let main = "use \"billing/reports.gloss\"\nfeature start\n  run print_invoice of billing/reports.gloss\n";
        let folder = MemFolder::new(&[("billing/reports.gloss", used)]);
        let (ds, checked) = super::check_files("main.gloss", main, &folder);
        assert!(ds.iter().all(|d| !d.is_error()), "{ds:?}");
        let charts = checked.unwrap().flowcharts("main.gloss");
        let names: Vec<&str> = charts.iter().map(|c| c.0.as_str()).collect();
        assert_eq!(
            names,
            ["main.start.svg", "billing/reports.print_invoice.svg"]
        );
        let title = "<title>billing/reports.gloss: feature print_invoice</title>";
        assert!(charts[1].1.contains(title), "{}", charts[1].1);
        let main_title = "<title>main.gloss: feature start</title>";
        assert!(charts[0].1.contains(main_title), "{}", charts[0].1);
    }

    #[test]
    fn a_bare_call_of_another_file_has_call_bars() {
        use crate::program::folder::MemFolder;
        let folder = MemFolder::new(&[("util.gloss", UTIL)]);
        let (ds, checked) = super::check_files("main.gloss", CALLER, &folder);
        assert!(ds.iter().all(|d| !d.is_error()), "{ds:?}");
        let svg = checked.unwrap().flowcharts("main.gloss")[0].1.clone();
        assert!(svg.contains("set n to answer of util.gloss"), "{svg}");
        let plain = CALLER.replace("answer of util.gloss", "42");
        let (_, control) = super::check_files("main.gloss", &plain, &folder);
        let control = control.unwrap().flowcharts("main.gloss")[0].1.clone();
        // The only `<line` elements of these charts are the two bars of a call box.
        let bars = |s: &str| {
            s.lines()
                .filter(|l| l.starts_with("<line x1=") && l.ends_with("stroke=\"black\"/>"))
                .count()
        };
        assert_eq!(bars(&control), 0, "{control}");
        assert_eq!(bars(&svg), 2, "{svg}");
    }

    #[test]
    fn check_files_reads_a_used_file_and_reports_a_load_error_as_a_diagnostic() {
        use crate::program::folder::MemFolder;
        let main = "use \"a.gloss\"\nfeature start\n  show 1\n";
        let (ds, _) = super::check_files("main.gloss", main, &MemFolder::new(&[]));
        assert_eq!(ds.len(), 1);
        assert_eq!(
            ds[0].render(),
            "line 1: use \"a.gloss\". \"a.gloss\" not found in the program's folder."
        );
        let folder = MemFolder::new(&[("a.gloss", "feature f\n  show 1\n")]);
        let (ds, checked) = super::check_files("main.gloss", main, &folder);
        assert_eq!(ds.len(), 1, "{ds:?}");
        assert!(
            ds[0]
                .render()
                .ends_with("is used but nothing from it is named.")
        );
        assert!(checked.is_some());
    }

    #[test]
    fn the_units_and_the_test_count_sum_every_file() {
        use crate::program::folder::MemFolder;
        let main = "use \"a.gloss\"\nfeature start\n  run f of a.gloss\ntest \"m\"\n  set y to 1\n";
        let a = "feature f\n  show 1\ntest \"a1\"\n  set y to 1\ntest \"a2\"\n  set y to 2\n";
        let folder = MemFolder::new(&[("a.gloss", a)]);
        let (_, checked) = super::check_files("main.gloss", main, &folder);
        let checked = checked.unwrap();
        assert_eq!(checked.units().len(), 2);
        assert_eq!(checked.test_count(), 3);
    }

    #[test]
    fn a_clean_program_has_no_diagnostics() {
        assert!(super::check_source("feature start\n  show 1\n").is_empty());
    }

    const TWO: &str =
        "feature start\n  show 1\n\ntest \"a\"\n  set y to 1\n\ntest \"b\"\n  set y to 2\n";

    #[test]
    fn build_trace_executable_gives_bytes_that_are_not_the_real_ones() {
        let bytes = super::build_trace_executable(TWO).unwrap();
        assert_eq!(&bytes[..4], b"\x7fELF");
        assert_ne!(bytes, super::build_executable(TWO).unwrap());
        assert!(super::build_trace_executable("feature start\n  show nope\n").is_err());
    }

    #[test]
    fn build_test_executable_gives_bytes_for_a_program_with_tests() {
        let bytes = super::build_test_executable(TWO).unwrap();
        assert_eq!(&bytes[..4], b"\x7fELF");
        // It is not the program's own executable, which has no driver.
        assert_ne!(bytes, super::build_executable(TWO).unwrap());
        let (_, checked) = super::check_program(TWO);
        assert_eq!(checked.unwrap().test_count(), 2);
        let (_, none) = super::check_program("feature start\n  show 1\n");
        assert_eq!(none.unwrap().test_count(), 0);
    }

    #[test]
    fn build_test_executable_gives_the_usual_errors() {
        let bad = "feature start\n  show x\n\ntest \"t\"\n  set y to 1\n";
        let errors = super::build_test_executable(bad).unwrap_err();
        assert!(errors.iter().any(|d| d.is_error()));
        assert_eq!(errors, super::build_executable(bad).unwrap_err());
        // A program that loads and saves builds: a test build has pretend files.
        let files = "record Row\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\n\
                     feature start\n  load rows\n  save rows\n\ntest \"t\"\n  show 1\n";
        assert!(super::build_test_executable(files).is_ok());
    }
}
