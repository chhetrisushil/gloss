//! Builds a `Timeline` from a trace: each event becomes a step of reversible changes.

use super::*;
use crate::trace::event::{Event, decode};
use crate::trace::narrate::Narrator;

pub(super) fn build(
    program: &Program,
    source: &Source,
    trace: &str,
) -> Result<Timeline, StepError> {
    let features: Vec<FeatureInfo> = program
        .features()
        .map(|f| FeatureInfo {
            name: f.name.clone(),
            line: f.line,
        })
        .collect();
    let tables: Vec<String> = program.tables().map(|t| t.name.clone()).collect();
    let Some(start) = features.iter().find(|f| f.name == "start") else {
        return Err(StepError {
            line: 0,
            kind: ErrorKind::NoFit,
            why: "the program has no feature start".to_string(),
        });
    };
    // The empty piece after a final newline is not a line of the program.
    let count = source.line_count();
    let last_line = if source.line(count).is_empty() {
        count - 1
    } else {
        count
    };
    let mut builder = Builder {
        model: Model::new(start.line, &tables),
        narrator: Narrator::new(program),
        last_line,
        at: 0,
    };
    let mut steps = vec![];
    for (i, raw) in trace.lines().enumerate() {
        builder.at = i + 1;
        steps.push(builder.step(raw)?);
    }
    let source = (1..=last_line)
        .map(|n| source.line(n).to_string())
        .collect();
    Ok(Timeline {
        steps,
        features,
        tables,
        source,
    })
}

/// The working model, and what is needed to read one trace line.
struct Builder<'p> {
    model: Model,
    narrator: Narrator<'p>,
    last_line: u32,
    /// The 1-based number of the trace line being read.
    at: usize,
}

impl Builder<'_> {
    fn error(&self, kind: ErrorKind, why: impl Into<String>) -> StepError {
        StepError {
            line: self.at,
            kind,
            why: why.into(),
        }
    }

    /// Applies `change` to the working model and keeps it.
    fn emit(&mut self, changes: &mut Vec<Change>, change: Change) -> Result<(), StepError> {
        self.model
            .apply(&change)
            .map_err(|why| self.error(ErrorKind::NoFit, why))?;
        changes.push(change);
        Ok(())
    }

    /// Moves the cursor; every event starts with this (P4).
    fn go(
        &mut self,
        changes: &mut Vec<Change>,
        line: u32,
        feature: String,
        end: bool,
    ) -> Result<(), StepError> {
        let old = self.model.cursor.clone();
        let new = Cursor { line, feature, end };
        self.emit(changes, Change::Line { old, new })
    }

    /// Calls open below `start`.
    fn open(&self) -> usize {
        self.model.frames.len() - 1
    }

    /// The cursor of an event that stays in the running feature.
    fn at_top(&mut self, changes: &mut Vec<Change>, line: u32) -> Result<(), StepError> {
        let feature = self.model.frames[self.open()].feature.clone();
        self.go(changes, line, feature, false)
    }

    fn unhandled(&self) -> StepError {
        self.error(ErrorKind::NoFit, "this event is not handled yet")
    }

    fn step(&mut self, raw: &str) -> Result<Step, StepError> {
        let event = decode(raw).map_err(|why| self.error(ErrorKind::Unreadable, why))?;
        let (Event::Set { line, .. }
        | Event::Check { line, .. }
        | Event::Loop { line, .. }
        | Event::Enter { line, .. }
        | Event::Leave { line, .. }
        | Event::Show { line, .. }
        | Event::Ask { line, .. }
        | Event::File { line, .. }
        | Event::Fail { line, .. }) = event;
        if line == 0 || line > self.last_line {
            return Err(self.error(
                ErrorKind::NoFit,
                format!("line {line} is not in the program"),
            ));
        }
        let (mut out, mut err) = (vec![], vec![]);
        let seen = self.narrator.line(raw, &mut out, &mut err);
        seen.expect("a Vec takes every write")
            .map_err(|why| self.error(ErrorKind::Unreadable, why))?;
        let caption = String::from_utf8_lossy(&out).trim().to_string();
        let mut changes = vec![];
        match event {
            Event::Show { text, .. } => {
                self.at_top(&mut changes, line)?;
                let out = OutLine {
                    text,
                    answer: false,
                };
                self.emit(&mut changes, Change::Output(out))?;
            }
            _ => return Err(self.unhandled()),
        }
        Ok(Step {
            caption,
            line,
            depth: self.open(),
            changes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAM: &str = "feature double\n  needs n as number\n  give n * 2\n\nfeature start\n  set r to double with 21\n  show r\n  ask \"Name?\" into who\n";
    const SHOW: &str = r#"{"line":7,"event":"show","text":"42"}"#;

    fn replay_to(t: &Timeline, p: usize) -> Model {
        let mut m = t.initial();
        for c in t.steps[..p].iter().flat_map(|s| &s.changes) {
            m.apply(c).unwrap();
        }
        m
    }

    /// Going forward, then undoing step by step, passes through every earlier state.
    fn assert_reversible(t: &Timeline) {
        let mut m = replay_to(t, t.steps.len());
        for p in (0..t.steps.len()).rev() {
            for c in t.steps[p].changes.iter().rev() {
                m.undo(c).unwrap();
            }
            assert_eq!(m, replay_to(t, p), "after undoing step {}", p + 1);
        }
        assert_eq!(m, t.initial());
    }

    fn timeline_str(trace: &str) -> Result<Timeline, StepError> {
        let (_, checked) = crate::check_program(PROGRAM);
        let t = checked.expect("the program checks").timeline(trace)?;
        assert_reversible(&t);
        Ok(t)
    }

    fn timeline(lines: &[&str]) -> Result<Timeline, StepError> {
        timeline_str(&lines.join("\n"))
    }

    fn fails(trace: &str, line: usize, kind: ErrorKind) {
        let e = timeline_str(trace).unwrap_err();
        assert_eq!((e.line, e.kind), (line, kind), "{}", e.why);
    }

    #[test]
    fn show_adds_an_output_line() {
        let t = timeline(&[SHOW]).unwrap();
        let out = OutLine {
            text: "42".to_string(),
            answer: false,
        };
        assert_eq!(replay_to(&t, 1).output, vec![out]);
        assert_eq!((t.steps[0].line, t.steps[0].depth), (7, 0));
        // The narrator writes a show as its bare text.
        assert_eq!(t.steps[0].caption, "42");
    }

    #[test]
    fn a_timeline_lists_features_tables_and_source() {
        let t = timeline(&[]).unwrap();
        let names: Vec<(&str, u32)> = t
            .features
            .iter()
            .map(|f| (f.name.as_str(), f.line))
            .collect();
        assert_eq!(names, [("double", 1), ("start", 5)]);
        // No empty line for the newline that ends the program.
        assert_eq!((t.source.len(), t.source[4].as_str()), (8, "feature start"));
        assert_eq!(t.initial().cursor.line, 5);
    }

    #[test]
    fn a_program_without_start_fails_at_line_0() {
        let src = Source::new("feature other\n  show \"x\"\n");
        let program = crate::parse_source(&src).unwrap();
        let e = Timeline::build(&program, &src, "").unwrap_err();
        let why = "the program has no feature start".to_string();
        let want = StepError {
            line: 0,
            kind: ErrorKind::NoFit,
            why,
        };
        assert_eq!(e, want);
    }

    #[test]
    fn errors_name_the_trace_line() {
        let at = |n: u32| format!(r#"{{"line":{n},"event":"show","text":"x"}}"#);
        fails(&format!("{SHOW}\nnot json"), 2, ErrorKind::Unreadable);
        fails(&at(0), 1, ErrorKind::NoFit);
        assert!(timeline_str(&at(8)).is_ok());
        fails(&format!("{SHOW}\n{}", at(9)), 2, ErrorKind::NoFit);
    }
}
