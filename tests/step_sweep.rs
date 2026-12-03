//! Every trace case is built into a timeline and replayed forwards and backwards: each position
//! must dump the same both ways, each caption must be the narrator's own sentence, and the
//! navigation helpers must stay inside the timeline.

mod step_support;

use std::path::Path;

use gloss::trace::event::{Event, decode};
use gloss::trace::narrate::Narrator;
use step_support::{MIN_TRACE_CASES, replay, timeline_of, trace_cases as cases};

/// One case, checked; the first thing wrong is the error, naming the position.
fn check(case: &Path) -> Result<(), String> {
    let trace = std::fs::read_to_string(case.with_extension("trace"))
        .map_err(|e| format!("read trace: {e}"))?;
    let (checked, t) = timeline_of(case)?;
    let n = t.steps.len();

    // 1. Forwards, a dump at every position.
    let (mut m, forward) = replay(&t)?;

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
    // Depth, derived on its own from the raw events (X3): an enter carries the calls open before
    // it, a leave the calls left once it closes, anything else the calls open.
    let mut open = 0usize;
    for (i, raw) in raws.iter().enumerate() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        narrator
            .line(raw, &mut out, &mut err)
            .map_err(|e| format!("narrator io, step {}: {e}", i + 1))??;
        let event = decode(raw)?;
        let depth = match &event {
            Event::Enter { .. } => {
                open += 1;
                open - 1
            }
            Event::Leave { .. } => {
                open = open.checked_sub(1).ok_or("a leave with no call open")?;
                open
            }
            _ => open,
        };
        if t.steps[i].depth != depth {
            let got = t.steps[i].depth;
            return Err(format!("step {}: depth {got}, events say {depth}", i + 1));
        }
        let (want, line) = match &event {
            // A fail caption is the message and a show caption the text, exactly (R29).
            Event::Fail { line, message, .. } => (message.clone(), *line),
            Event::Show { line, text, .. } => (text.clone(), *line),
            Event::Set { line, .. }
            | Event::Check { line, .. }
            | Event::Loop { line, .. }
            | Event::Enter { line, .. }
            | Event::Leave { line, .. }
            | Event::Ask { line, .. }
            | Event::File { line, .. } => {
                let said = String::from_utf8(out).map_err(|e| format!("narrator text: {e}"))?;
                (said.trim().to_string(), *line)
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
