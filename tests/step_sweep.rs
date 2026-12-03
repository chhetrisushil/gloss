//! Every trace case is built into a timeline and replayed forwards and backwards: each position
//! must dump the same both ways, each caption must be the narrator's own sentence, and the
//! navigation helpers must stay inside the timeline.

use std::path::{Path, PathBuf};

use gloss::trace::event::{Event, decode};
use gloss::trace::narrate::Narrator;

/// `trace_sweep.inc` is shared with harnesses that use the deep case; this one does not.
#[allow(dead_code)]
mod sweep {
    use std::path::{Path, PathBuf};

    include!("trace_sweep.inc");

    pub const MIN_CASES: usize = MIN_TRACE_CASES;

    pub fn sweep(dir: &Path) -> Result<Vec<PathBuf>, String> {
        trace_sweep(dir)
    }
}
use sweep::{MIN_CASES as MIN_TRACE_CASES, sweep as trace_sweep};

fn cases() -> Vec<PathBuf> {
    trace_sweep(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/trace_cases")).unwrap()
}

/// One case, checked; the first thing wrong is the error, naming the position.
fn check(case: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(case).unwrap();
    let trace = std::fs::read_to_string(case.with_extension("trace")).unwrap();
    let (diags, checked) = gloss::check_program(&text);
    let checked = checked.ok_or_else(|| format!("does not check: {diags:?}"))?;
    let t = checked
        .timeline(&trace)
        .map_err(|e| format!("does not build: {e:?}"))?;
    let n = t.steps.len();

    // 1. Forwards, a dump at every position.
    let mut m = t.initial();
    let mut forward = vec![m.dump()];
    for (i, step) in t.steps.iter().enumerate() {
        for c in &step.changes {
            m.apply(c).map_err(|e| format!("apply {i}: {e}"))?;
        }
        forward.push(m.dump());
    }

    // 2. Backwards, the same dump at every position, and back to the initial model.
    for p in (0..n).rev() {
        for c in t.steps[p].changes.iter().rev() {
            m.undo(c).map_err(|e| format!("undo {p}: {e}"))?;
        }
        if m.dump() != forward[p] {
            return Err(format!("position {p} differs going back"));
        }
    }
    if m != t.initial() || m.dump() != t.initial().dump() {
        return Err("going back does not end at the initial model".to_string());
    }

    // 3. Captions are the narrator's own sentences, from a separate narrator.
    let mut narrator = Narrator::new(checked.program());
    let raws: Vec<&str> = trace.lines().collect();
    if raws.len() != n {
        return Err(format!("{} trace lines, {n} steps", raws.len()));
    }
    for (i, raw) in raws.iter().enumerate() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        narrator.line(raw, &mut out, &mut err).unwrap()?;
        let event = decode(raw)?;
        let (want, line) = match &event {
            Event::Fail { line, message, .. } => (message.trim().to_string(), *line),
            Event::Set { line, .. }
            | Event::Check { line, .. }
            | Event::Loop { line, .. }
            | Event::Enter { line, .. }
            | Event::Leave { line, .. }
            | Event::Show { line, .. }
            | Event::Ask { line, .. }
            | Event::File { line, .. } => {
                (String::from_utf8(out).unwrap().trim().to_string(), *line)
            }
        };
        let step = &t.steps[i];
        if step.caption != want {
            return Err(format!(
                "step {}: caption {:?}, narrator {want:?}",
                i + 1,
                step.caption
            ));
        }
        if step.line != line {
            return Err(format!("step {}: line {}, event {line}", i + 1, step.line));
        }
    }

    // 4. Navigation stays inside the timeline and moves forward.
    for p in 0..=n {
        let (over, out) = (t.over(p), t.out(p));
        let inside = |q: usize| if p < n { p < q && q <= n } else { q == n };
        if over > out || !inside(over) || !inside(out) {
            return Err(format!("position {p} of {n}: over {over}, out {out}"));
        }
    }
    Ok(())
}

#[test]
fn the_sweep_finds_the_trace_cases() {
    assert!(cases().len() >= MIN_TRACE_CASES, "too few trace cases");
}

#[test]
fn every_trace_case_replays_forwards_and_back() {
    let mut built = 0;
    let mut wrong = Vec::new();
    for case in cases() {
        match check(&case) {
            Ok(()) => built += 1,
            Err(why) => wrong.push(format!("{}: {why}", case.display())),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(built >= MIN_TRACE_CASES, "built only {built} timelines");
}
