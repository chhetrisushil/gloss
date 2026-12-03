//! Every `tests/step_cases/<case>.gloss` is built into a timeline with its `.trace`, and
//! `steps_dump()` must equal `<case>.steps` exactly. `GLOSS_BLESS=1` rewrites the `.steps` files
//! and then fails, so a bless run never passes silently. A new case needs a hand-written `.steps`
//! (an empty file will do to start): bless only rewrites an existing one, and the sweep rejects
//! a case without it.

mod run_support;

use std::path::{Path, PathBuf};

use run_support::TempDir;

include!("step_sweep.inc");

fn blessing() -> bool {
    std::env::var_os("GLOSS_BLESS").is_some_and(|v| v == "1")
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

/// The dump of the case `program`, or why it has none.
fn dumped(program: &Path) -> Result<String, String> {
    let name = program.display();
    let read =
        |p: PathBuf| std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()));
    let (text, trace) = (
        read(program.into())?,
        read(program.with_extension("trace"))?,
    );
    let (diags, checked) = gloss::check_program(&text);
    let checked = checked.ok_or_else(|| format!("{name} does not check: {diags:?}"))?;
    let t = checked
        .timeline(&trace)
        .map_err(|e| format!("{name} does not build: {e:?}"))?;
    Ok(t.steps_dump())
}

#[test]
fn the_sweep_finds_the_step_cases() {
    let found = step_case_sweep(&root().join("step_cases")).unwrap();
    assert!(found.len() >= MIN_STEP_CASES, "too few step cases");
}

#[test]
fn the_step_sweep_rejects_stray_files() {
    let dir = TempDir::new("step-sweep");
    for ext in ["gloss", "trace", "steps"] {
        std::fs::write(dir.0.join(format!("a.{ext}")), "").unwrap();
    }
    assert_eq!(step_case_sweep(&dir.0).unwrap().len(), 1);
    for stray in ["x.steps", "a.out", "a.svg", "b.GLOSS", "notes"] {
        std::fs::write(dir.0.join(stray), "").unwrap();
        let err = step_case_sweep(&dir.0).unwrap_err();
        assert!(err.contains(stray), "{err}");
        std::fs::remove_file(dir.0.join(stray)).unwrap();
    }
    std::fs::write(dir.0.join("b.gloss"), "").unwrap();
    let err = step_case_sweep(&dir.0).unwrap_err();
    assert!(
        err.contains("b.gloss has no .trace") && err.contains("b.gloss has no .steps"),
        "{err}"
    );
}

#[test]
fn every_step_case_matches_its_steps_file() {
    let (dir, traces) = (root().join("step_cases"), root().join("trace_cases"));
    let found = step_case_sweep(&dir).unwrap();
    let mut problems = Vec::new();
    for case in &found {
        let name = case.file_name().unwrap();
        // P17: a step case is a trace case, byte for byte.
        for ext in ["gloss", "trace"] {
            let file = Path::new(name).with_extension(ext);
            if std::fs::read(dir.join(&file)).ok() != std::fs::read(traces.join(&file)).ok() {
                problems.push(format!("{} differs from tests/trace_cases", file.display()));
            }
        }
        match dumped(case) {
            Err(why) => problems.push(why),
            Ok(got) if blessing() => std::fs::write(case.with_extension("steps"), got).unwrap(),
            Ok(got) => {
                let want = std::fs::read_to_string(case.with_extension("steps")).unwrap();
                if got != want {
                    let at = got.lines().zip(want.lines()).position(|(g, w)| g != w);
                    let at = at.unwrap_or_else(|| got.lines().count().min(want.lines().count()));
                    let line = |t: &str| t.lines().nth(at).unwrap_or("<end>").to_string();
                    let (g, w) = (line(&got), line(&want));
                    problems.push(format!(
                        "{name:?} line {}\n  want: {w}\n  got:  {g}",
                        at + 1
                    ));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert!(
        !blessing(),
        "blessed {} cases, rerun without GLOSS_BLESS",
        found.len()
    );
}
