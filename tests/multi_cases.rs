//! Every folder `tests/multi_cases/<name>/` is a program in several files: `main.gloss`, the
//! files it uses (any depth) and, beside `main.gloss`, `main.out` (required), and optional
//! `main.in`, `main.err`, `main.warn` (the warnings of a program that builds), `main.status`,
//! `main.tests.out` (the output of the test build; its status is 1 if a test failed, else 0),
//! `main.allow`, `main.args`,
//! `main.links` and `main.files/` (seeded into the program's current folder, `work/`). The
//! folder is loaded with `check_files`. `main.err` is the compile messages when the status is
//! 3 and the program does not build; otherwise the run's standard error. `src/irsim/
//! multi_cases.rs` runs the same cases under `irsim`.

// The shared sweep files hold helpers for other kinds of case that this file does not use.
#![allow(dead_code)]

mod golden_support;
mod run_support;

use std::path::{Path, PathBuf};

use golden_support::{blessing, first_difference};

use gloss::program::folder::StdFolder;
use gloss::trace::narrate::Narrator;
use run_support::{
    DEADLINE, Ran, TempDir, copy_tree, count_cases, current_target, each_target, run_case,
};

include!("run_sweep.inc");
include!("multi_sweep.inc");

/// The name of the case folder that holds `main`, a case's `main.gloss` (or a file beside it).
fn case_name(main: &Path) -> String {
    main.parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string()
}

fn cases() -> Vec<PathBuf> {
    multi_sweep(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/multi_cases")).unwrap()
}

#[test]
fn the_sweep_finds_the_multi_cases() {
    assert!(cases().len() >= MIN_MULTI_CASES, "too few multi cases");
}

#[test]
fn the_sweep_reports_what_is_not_part_of_a_case() {
    let dir = TempDir::new("multi-sweep");
    let case = dir.0.join("a");
    std::fs::create_dir(&case).unwrap();
    std::fs::write(case.join("main.gloss"), "").unwrap();
    std::fs::write(case.join("main.out"), "").unwrap();
    std::fs::write(case.join("used.gloss"), "").unwrap();
    assert_eq!(multi_sweep(&dir.0).unwrap().len(), 1);
    std::fs::create_dir(case.join("main.files")).unwrap();
    assert_eq!(multi_sweep(&dir.0).unwrap().len(), 1);
    for orphan in ["main.txt", "main.csv", "main.ulimit", "main.files.out"] {
        std::fs::write(case.join(orphan), "").unwrap();
        let err = multi_sweep(&dir.0).unwrap_err();
        assert!(err.contains(orphan), "{err}");
        std::fs::remove_file(case.join(orphan)).unwrap();
    }
    std::fs::remove_dir(case.join("main.files")).unwrap();
    std::fs::write(case.join("main.files"), "").unwrap();
    assert!(multi_sweep(&dir.0).unwrap_err().contains("main.files"));
    std::fs::remove_file(case.join("main.files")).unwrap();
    std::fs::remove_file(case.join("main.out")).unwrap();
    assert!(multi_sweep(&dir.0).unwrap_err().contains("no main.out"));
    std::fs::create_dir(dir.0.join("b")).unwrap();
    let err = multi_sweep(&dir.0).unwrap_err();
    assert!(err.contains("b has no main.gloss"), "{err}");
    std::fs::write(dir.0.join("c.gloss"), "").unwrap();
    assert!(
        multi_sweep(&dir.0)
            .unwrap_err()
            .contains("c.gloss is not a case")
    );
}

#[test]
fn a_case_that_does_not_build_needs_its_messages_and_nothing_a_run_uses() {
    let dir = TempDir::new("multi-sweep-status");
    let case = dir.0.join("a");
    std::fs::create_dir(&case).unwrap();
    std::fs::write(case.join("main.gloss"), "").unwrap();
    std::fs::write(case.join("main.status"), "3\n").unwrap();
    assert!(multi_sweep(&dir.0).unwrap_err().contains("no main.err"));
    std::fs::write(case.join("main.err"), "").unwrap();
    assert_eq!(multi_sweep(&dir.0).unwrap().len(), 1);
    for ignored in [
        "main.out",
        "main.in",
        "main.warn",
        "main.allow",
        "main.tests.out",
    ] {
        std::fs::write(case.join(ignored), "").unwrap();
        let err = multi_sweep(&dir.0).unwrap_err();
        let at = case.join(ignored).display().to_string();
        assert!(err.contains(&format!("{at} is ignored")), "{err}");
        std::fs::remove_file(case.join(ignored)).unwrap();
    }
    std::fs::write(case.join("main.links"), "").unwrap();
    assert_eq!(multi_sweep(&dir.0).unwrap().len(), 1);
}

/// The checked program of a case, or the compile messages the way `gloss build` prints them.
fn build(case: &Path) -> Result<gloss::Checked, String> {
    let text = std::fs::read_to_string(case).unwrap();
    let copy = linked_copy(case);
    let folder = StdFolder::new(
        copy.as_ref()
            .map_or(case.parent().unwrap(), LinkedCopy::path),
    );
    let (diagnostics, checked) = gloss::check_files("main.gloss", &text, &folder);
    drop(copy);
    let Some(checked) = checked else {
        return Err(diagnostics
            .iter()
            .map(|d| format!("{}\n", d.render()))
            .collect());
    };
    let warnings: String = diagnostics
        .iter()
        .map(|d| format!("{}\n", d.render()))
        .collect();
    let warned = std::fs::read_to_string(case.with_extension("warn")).unwrap_or_default();
    assert_eq!(warned, warnings, "{case:?}: main.warn is the warnings");
    let entries = checked.permissions();
    let needed = if entries.is_empty() {
        String::new()
    } else {
        gloss::permissions::allow_file("main.gloss", &entries)
    };
    let allowed = std::fs::read_to_string(case.with_extension("allow")).unwrap_or_default();
    assert_eq!(
        allowed, needed,
        "{case:?}: main.allow lists the files the program touches"
    );
    Ok(checked)
}

/// Runs `executable` in a fresh folder seeded like the case says: its `main.files` and links.
/// `None` when there is no runner.
fn run_in_work(case: &Path, name: &str, executable: Vec<u8>, args: &[&str]) -> Option<Ran> {
    let dir = TempDir::new(&format!("multi-{name}-{}", current_target().flag()));
    let program = dir.0.join("main");
    std::fs::write(&program, executable).unwrap();
    std::fs::set_permissions(
        &program,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let work = dir.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    if case.with_extension("files").is_dir() {
        copy_tree(&case.with_extension("files"), &work);
    }
    for link in case_lines(case, "links") {
        let (from, to) = link.split_once(" -> ").expect("a `link -> target` line");
        std::os::unix::fs::symlink(to, work.join(from)).unwrap();
    }
    let input = std::fs::read(case.with_extension("in")).unwrap_or_default();
    let ran = run_case(&program, &input, DEADLINE, &work, args, None)?;
    // The tests build never writes a file, and a run must leave the folder as the case says.
    let left = compare_trees(&read_tree(&work), &expected_tree(case));
    Some(ran.and_then(|r| {
        left.map(|()| r)
            .map_err(|p| format!("the folder differs: {p}"))
    }))
}

#[test]
fn every_multi_case_builds_and_runs_on_every_target() {
    each_target(|target| {
        let (ran, left_out) = run_every_case();
        // Only the cases that do not build (status 3) or need links the checkout lacks may be
        // left out.
        let least = MIN_MULTI_CASES.saturating_sub(left_out);
        count_cases("multi_cases", target, ran, least);
    });
}

/// Builds every case for the current target and runs it (and its tests); how many programs
/// ran, and how many cases were left out without a run.
fn run_every_case() -> (usize, usize) {
    let (mut ran_cases, mut left_out) = (0, 0);
    for case in cases() {
        let name = case_name(&case);
        let name = name.as_str();
        let beside = |ext: &str| std::fs::read(case.with_extension(ext)).ok();
        if skipped_without_links(&case) {
            left_out += 1;
            continue;
        }
        let built = build(&case);
        if case_status(&case) == 3 {
            let messages = built.err().unwrap_or_else(|| panic!("{name} builds"));
            assert_eq!(
                messages.into_bytes(),
                beside("err").unwrap_or_default(),
                "{name}"
            );
            left_out += 1;
            continue;
        }
        let checked = built.unwrap_or_else(|e| panic!("{name}: {e}"));
        let executable = checked
            .executable_for(current_target())
            .unwrap_or_else(|d| panic!("{name}: {}", d.render()));
        let args = case_lines(&case, "args");
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let Some(ran) = run_in_work(&case, name, executable, &args) else {
            continue; // no runner: the build checks above were the case
        };
        let want = (
            case_status(&case),
            beside("out").unwrap(),
            beside("err").unwrap_or_default(),
        );
        assert_eq!(
            ran.unwrap_or_else(|e| panic!("{name}: {e}")),
            want,
            "{name}"
        );
        ran_cases += 1;
        if let Some(want) = beside("tests.out") {
            let tests = checked
                .test_executable_for(current_target())
                .unwrap_or_else(|d| panic!("{name}: {}", d.render()));
            if let Some(ran) = run_in_work(&case, name, tests, &[]) {
                let want = (tests_status(&want), want, Vec::new());
                assert_eq!(
                    ran.unwrap_or_else(|e| panic!("{name}: {e}")),
                    want,
                    "{name} tests"
                );
            }
        }
    }
    (ran_cases, left_out)
}

/// The cases that hold a `main.trace`, built (they all build).
fn trace_cases() -> Vec<(String, PathBuf, gloss::Checked)> {
    let mains = multi_trace_cases(&cases()).unwrap();
    assert!(mains.len() >= MIN_MULTI_TRACE_CASES, "too few trace cases");
    mains
        .into_iter()
        .map(|case| {
            let name = case_name(&case);
            let checked = build(&case).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, case, checked)
        })
        .collect()
}

#[test]
fn multi_cases_trace_as_written() {
    let cases = trace_cases();
    each_target(|target| {
        let mut ran_cases = 0;
        for (name, case, checked) in &cases {
            let bytes = checked
                .trace_executable_for(target)
                .unwrap_or_else(|d| panic!("{name}: {}", d.render()));
            // The trace run's standard error is empty: a failure is the trace's last event,
            // and the narrator (not the trace program) writes it to standard error.
            let want = (
                case_status(case),
                std::fs::read(case.with_extension("trace")).unwrap(),
                Vec::new(),
            );
            let Some(ran) = run_in_work(case, &format!("{name}-trace"), bytes, &[]) else {
                continue; // no runner: the trace build was the check
            };
            assert_eq!(
                ran.unwrap_or_else(|e| panic!("{name}: {e}")),
                want,
                "{name}"
            );
            ran_cases += 1;
        }
        count_cases(
            "multi_cases trace",
            target,
            ran_cases,
            MIN_MULTI_TRACE_CASES,
        );
    });
}

#[test]
fn multi_cases_narrate_as_written() {
    for (name, case, checked) in trace_cases() {
        let mut narrator = Narrator::for_units(checked.units());
        let trace = std::fs::read_to_string(case.with_extension("trace")).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        for line in trace.lines() {
            narrator
                .line(line, &mut out, &mut err)
                .unwrap()
                .unwrap_or_else(|e| panic!("{name}: {e} in {line}"));
        }
        let want = std::fs::read(case.with_extension("trace.out")).unwrap();
        assert_eq!(String::from_utf8(out).unwrap().as_bytes(), want, "{name}");
        // What the narrator writes for a failure is what the real program writes.
        let real = std::fs::read(case.with_extension("err")).unwrap_or_default();
        assert_eq!(
            String::from_utf8(err).unwrap().as_bytes(),
            real,
            "{name} stderr"
        );
    }
}

#[test]
fn the_sweep_reports_a_trace_without_its_narration_and_the_reverse() {
    let dir = TempDir::new("multi-trace-pair");
    let case = dir.0.join("a");
    std::fs::create_dir(&case).unwrap();
    std::fs::write(case.join("main.gloss"), "").unwrap();
    std::fs::write(case.join("main.out"), "").unwrap();
    let mains = multi_sweep(&dir.0).unwrap();
    assert!(multi_trace_cases(&mains).unwrap().is_empty());
    std::fs::write(case.join("main.trace"), "").unwrap();
    let err = multi_trace_cases(&mains).unwrap_err();
    assert!(
        err.contains("needs main.trace and main.trace.out together"),
        "{err}"
    );
    std::fs::write(case.join("main.trace.out"), "").unwrap();
    assert_eq!(multi_trace_cases(&mains).unwrap(), mains);
    std::fs::remove_file(case.join("main.trace")).unwrap();
    let err = multi_trace_cases(&mains).unwrap_err();
    assert!(
        err.contains("needs main.trace and main.trace.out together"),
        "{err}"
    );
}

#[test]
fn a_case_with_status_3_may_not_hold_a_trace() {
    let dir = TempDir::new("multi-trace-status3");
    let case = dir.0.join("a");
    std::fs::create_dir(&case).unwrap();
    std::fs::write(case.join("main.gloss"), "").unwrap();
    std::fs::write(case.join("main.err"), "").unwrap();
    std::fs::write(case.join("main.status"), "3\n").unwrap();
    assert_eq!(multi_sweep(&dir.0).unwrap().len(), 1);
    std::fs::write(case.join("main.trace"), "").unwrap();
    let err = multi_sweep(&dir.0).unwrap_err();
    assert!(
        err.contains("main.trace is ignored by a case with status 3"),
        "{err}"
    );
}

#[test]
fn every_multi_trace_case_has_its_steps() {
    let with_trace = multi_trace_cases(&cases()).unwrap();
    assert!(
        with_trace.len() >= MIN_MULTI_TRACE_CASES,
        "too few trace cases"
    );
    for case in with_trace {
        assert!(
            case.with_extension("steps").is_file(),
            "{case:?} has a main.trace but no main.steps"
        );
    }
    for case in cases() {
        if !case.with_extension("trace").is_file() {
            let steps = case.with_extension("steps");
            assert!(!steps.exists(), "{steps:?} has no main.trace");
        }
    }
}

#[test]
fn multi_cases_step_as_written() {
    let mut problems = Vec::new();
    for (name, case, checked) in trace_cases() {
        if !blessing() && !case.with_extension("steps").is_file() {
            problems.push(format!("{name}/main.steps is missing"));
            continue;
        }
        let trace = std::fs::read_to_string(case.with_extension("trace")).unwrap();
        let timeline = checked
            .timeline(&trace)
            .unwrap_or_else(|e| panic!("{name}: trace line {}: {}", e.line, e.why));
        let got = timeline.steps_dump();
        let file = case.with_extension("steps");
        if blessing() {
            std::fs::write(&file, &got).unwrap();
        } else {
            let want = std::fs::read_to_string(&file).unwrap_or_default();
            problems.extend(first_difference(&format!("{name}/main.steps"), &got, &want));
        }
    }
    assert!(!blessing(), "blessed: rerun without GLOSS_BLESS");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn the_tests_status_follows_the_summary() {
    assert_eq!(tests_status(b"pass  a\n\n1 passed, 0 failed\n"), 0);
    assert_eq!(tests_status(b"fail  a\n\n0 passed, 1 failed\n"), 1);
    assert_eq!(
        tests_status(b"pass  a, 0 failed\n\n0 passed, 1 failed\n"),
        1
    );
}

/// The cases whose charts must be goldens; `GLOSS_BLESS=1` writes the charts of these cases
/// only. Any other case that already holds an `.svg` is checked against it, not blessed.
const CHART_CASES: [&str; 3] = ["features_across_files", "deep_paths", "cycle_works"];

/// The least number of cases that hold charts.
const MIN_MULTI_CHART_CASES: usize = 3;

/// The charts `gloss flowchart main.gloss` writes for a case, as a path in the case's folder and
/// the SVG: every feature's chart, then the overview.
fn charts_of(checked: &gloss::Checked) -> Vec<(String, String)> {
    let mut charts = checked.flowcharts("main.gloss");
    charts.extend(checked.overview("main.gloss"));
    charts
}

/// What is wrong with `produced` charts against the `.svg` files in `dir`: a chart that differs
/// or has no file, and a file no chart is written to.
fn chart_problems(dir: &Path, produced: &[(String, String)]) -> Vec<String> {
    let mut problems = Vec::new();
    for (file, svg) in produced {
        match std::fs::read_to_string(dir.join(file)) {
            Ok(want) => problems.extend(first_difference(file, svg, &want)),
            Err(_) => problems.push(format!("{file}: produced, but there is no expected file")),
        }
    }
    for file in case_svgs(dir) {
        if !produced.iter().any(|(name, _)| *name == file) {
            problems.push(format!("{file}: expected, but no command writes it"));
        }
    }
    problems
}

#[test]
fn an_svg_no_command_writes_is_reported() {
    let dir = TempDir::new("multi-charts");
    std::fs::create_dir(dir.0.join("sub")).unwrap();
    std::fs::write(dir.0.join("sub/a.x.svg"), "x\n").unwrap();
    std::fs::write(dir.0.join("main.files.svg"), "x\n").unwrap();
    let produced = vec![("sub/a.x.svg".to_string(), "x\n".to_string())];
    let stray = chart_problems(&dir.0, &produced);
    assert_eq!(stray.len(), 1, "{stray:?}");
    assert!(stray[0].contains("main.files.svg") && stray[0].contains("no command"));
    std::fs::create_dir(dir.0.join("main.files")).unwrap();
    std::fs::write(dir.0.join("main.files/seed.svg"), "x\n").unwrap();
    assert_eq!(
        chart_problems(&dir.0, &produced).len(),
        1,
        "seeds are not charts"
    );
    let more = vec![("new.svg".to_string(), "y\n".to_string())];
    let problems = chart_problems(&dir.0, &more);
    assert!(
        problems
            .iter()
            .any(|p| p.contains("new.svg") && p.contains("no expected"))
    );
    let differ = vec![("sub/a.x.svg".to_string(), "z\n".to_string())];
    assert!(chart_problems(&dir.0, &differ)[0].contains("line 1 differs"));
}

#[test]
fn the_sweep_accepts_main_charts_and_charts_at_any_depth() {
    let dir = TempDir::new("multi-sweep-svg");
    let case = dir.0.join("a");
    std::fs::create_dir_all(case.join("deep/er")).unwrap();
    std::fs::write(case.join("main.gloss"), "").unwrap();
    std::fs::write(case.join("main.out"), "").unwrap();
    std::fs::write(case.join("main.start.svg"), "").unwrap();
    std::fs::write(case.join("deep/er/f.start.svg"), "").unwrap();
    assert_eq!(multi_sweep(&dir.0).unwrap().len(), 1);
    assert_eq!(case_svgs(&case), ["deep/er/f.start.svg", "main.start.svg"]);
    std::fs::create_dir(case.join("main.x.svg.d")).unwrap();
    assert!(multi_sweep(&dir.0).unwrap_err().contains("main.x.svg.d"));
}

#[test]
fn multi_cases_hold_charts() {
    let held: Vec<String> = cases()
        .iter()
        .filter(|case| !case_svgs(case.parent().unwrap()).is_empty())
        .map(|case| case_name(case))
        .collect();
    assert!(
        held.len() >= MIN_MULTI_CHART_CASES,
        "too few cases hold charts: {held:?}"
    );
    for name in CHART_CASES {
        assert!(held.iter().any(|h| h == name), "{name} holds no chart");
    }
}

#[test]
fn multi_cases_chart_as_written() {
    let mut problems = Vec::new();
    for case in cases() {
        let dir = case.parent().unwrap();
        let name = dir.file_name().unwrap().to_str().unwrap();
        let named = CHART_CASES.contains(&name);
        if !named && case_svgs(dir).is_empty() {
            continue;
        }
        let checked = build(&case).unwrap_or_else(|e| panic!("{name}: {e}"));
        let produced = charts_of(&checked);
        if blessing() && named {
            for (file, svg) in &produced {
                let path = dir.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, svg).unwrap();
            }
        }
        problems.extend(
            chart_problems(dir, &produced)
                .into_iter()
                .map(|p| format!("{name}/{p}")),
        );
    }
    if blessing() {
        panic!("GLOSS_BLESS=1 wrote the charts; run again without it ({problems:?})");
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
