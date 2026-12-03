//! What the step test harnesses share: the trace cases, "check the program and build its
//! timeline", and the forward replay with a dump at every position.
#![allow(dead_code)] // shared by several test crates, each using some of it

use std::path::{Path, PathBuf};

use gloss::Checked;
use gloss::step::{Model, Timeline};

/// `trace_sweep.inc` is shared with harnesses that use the deep case; these do not.
mod sweep {
    use std::path::{Path, PathBuf};

    include!("../trace_sweep.inc");

    pub const MIN_CASES: usize = MIN_TRACE_CASES;

    pub fn sweep(dir: &Path) -> Result<Vec<PathBuf>, String> {
        trace_sweep(dir)
    }
}

/// The floor on the number of trace cases.
pub const MIN_TRACE_CASES: usize = sweep::MIN_CASES;

/// The `.gloss` program of every trace case, sorted.
pub fn trace_cases() -> Vec<PathBuf> {
    sweep::sweep(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/trace_cases")).unwrap()
}

/// The program `text` checked and its timeline over `trace`, or what went wrong.
pub fn timeline_text(text: &str, trace: &str) -> Result<(Checked, Timeline), String> {
    let (diags, checked) = gloss::check_program(text);
    let checked = checked.ok_or_else(|| format!("does not check: {diags:?}"))?;
    let t = checked
        .timeline(trace)
        .map_err(|e| format!("does not build: {e:?}"))?;
    Ok((checked, t))
}

/// The case `program` (a `.gloss` file with a `.trace` beside it), checked and built.
pub fn timeline_of(program: &Path) -> Result<(Checked, Timeline), String> {
    let read =
        |p: PathBuf| std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()));
    timeline_text(
        &read(program.into())?,
        &read(program.with_extension("trace"))?,
    )
}

/// Applies every step forwards: the model at the end, and its dump at every position (the
/// initial one first).
pub fn replay(t: &Timeline) -> Result<(Model, Vec<String>), String> {
    let mut m = t.initial();
    let mut dumps = vec![m.dump()];
    for (i, step) in t.steps.iter().enumerate() {
        for c in &step.changes {
            m.apply(c).map_err(|e| format!("apply {i}: {e}"))?;
        }
        dumps.push(m.dump());
    }
    Ok((m, dumps))
}
