//! Builds a `Timeline` from a trace: each event becomes a step of reversible changes.

use super::*;
use crate::trace::event::{Event, FileAction, decode};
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
        features: &features,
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

/// `item 2 of item 1 of grid` with `name = "grid"` is `[Item(1), Item(2)]`: outermost first.
fn parse_target(target: &str, name: &str) -> Result<Vec<Seg>, String> {
    let mut words: Vec<&str> = target.split(" of ").collect();
    if words.pop() != Some(name) {
        return Err("the target does not end in its name".to_string());
    }
    words.iter().rev().map(|w| seg(w)).collect()
}

fn seg(word: &str) -> Result<Seg, String> {
    match word.strip_prefix("item ") {
        Some(n) => n
            .parse()
            .map(Seg::Item)
            .map_err(|_| format!("{word} is not a position")),
        None => Ok(Seg::Field(word.to_string())),
    }
}

/// The working model, and what is needed to read one trace line.
struct Builder<'p> {
    model: Model,
    narrator: Narrator<'p>,
    features: &'p [FeatureInfo],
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

    fn unhandled(&self, kind: &str) -> StepError {
        self.error(
            ErrorKind::NoFit,
            format!("{kind} events are not handled yet"),
        )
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
        let mut caption = String::from_utf8_lossy(&out).trim().to_string();
        let entering = matches!(event, Event::Enter { .. });
        let mut changes = vec![];
        match event {
            Event::Enter {
                feature, inputs, ..
            } => self.enter(&mut changes, line, feature, inputs)?,
            Event::Leave { feature, .. } => self.leave(&mut changes, line, &feature)?,
            Event::Show { text, .. } => {
                self.at_top(&mut changes, line)?;
                let out = OutLine {
                    text,
                    answer: false,
                };
                self.emit(&mut changes, Change::Output(out))?;
            }
            Event::Ask { name, answer, .. } => {
                self.at_top(&mut changes, line)?;
                let at = Loc {
                    root: Root::Frame(self.open()),
                    name,
                    path: vec![],
                };
                let old = self.model.value(&at).cloned();
                let new = Value::Text(answer.clone());
                self.emit(&mut changes, Change::Set { at, old, new })?;
                let out = OutLine {
                    text: answer,
                    answer: true,
                };
                self.emit(&mut changes, Change::Output(out))?;
            }
            Event::Check {
                condition,
                values,
                result,
                ..
            } => {
                self.at_top(&mut changes, line)?;
                let old = self.model.condition.clone();
                let new = Cond {
                    line,
                    text: condition,
                    values,
                    result,
                };
                self.emit(&mut changes, Change::Condition { old, new })?;
            }
            Event::File {
                table,
                action,
                values,
                ..
            } => {
                self.at_top(&mut changes, line)?;
                let Some(i) = self.model.tables.iter().position(|(n, _)| *n == table) else {
                    return Err(self.error(ErrorKind::NoFit, format!("no table {table}")));
                };
                // A save changes nothing in the model but the caption and the cursor (P5).
                let new = match action {
                    FileAction::Load => Some(values.ok_or_else(|| {
                        self.error(ErrorKind::Unreadable, "the load event has no values")
                    })?),
                    FileAction::Clear => Some(Value::List(vec![])),
                    FileAction::Save => None,
                };
                if let Some(new) = new {
                    let root = Root::Table(i);
                    let at = Loc {
                        root,
                        name: table,
                        path: vec![],
                    };
                    let old = self.model.value(&at).cloned();
                    self.emit(&mut changes, Change::Set { at, old, new })?;
                }
            }
            Event::Fail {
                failure, message, ..
            } => {
                self.at_top(&mut changes, line)?;
                // The narrator writes the failure to its error stream as `line N: failure F:
                // MESSAGE`; the caption is the message, trimmed like the others (R2).
                caption = message.trim().to_string();
                self.emit(&mut changes, Change::Fail(Failure { failure, message }))?;
            }
            Event::Set {
                name,
                item,
                field,
                target,
                from,
                to,
                ..
            } => {
                self.at_top(&mut changes, line)?;
                self.set(
                    &mut changes,
                    name,
                    (item, field, target),
                    from.is_some(),
                    to,
                )?;
            }
            Event::Loop { .. } => return Err(self.unhandled("loop")),
        }
        // An enter and its leave belong to the caller; what is between them is one deeper.
        let depth = self.open() - usize::from(entering);
        Ok(Step {
            caption,
            line,
            depth,
            changes,
        })
    }

    /// The top frame's variable of that name, else a table (P5).
    fn resolve(&self, name: &str) -> Option<Root> {
        let top = self.open();
        if self.model.frames[top].vars.iter().any(|(k, _)| k == name) {
            return Some(Root::Frame(top));
        }
        let table = self.model.tables.iter().position(|(n, _)| n == name);
        table.map(Root::Table)
    }

    /// A set event becomes one `Set` at its path (P6); `old` is the model's (P7).
    fn set(
        &mut self,
        changes: &mut Vec<Change>,
        name: String,
        (item, field, target): (Option<i64>, Option<String>, Option<String>),
        had_from: bool,
        new: Value,
    ) -> Result<(), StepError> {
        // An append has an item and neither a field nor a from (X14).
        let append = item.is_some() && field.is_none() && !had_from;
        let item = item
            .map(|n| usize::try_from(n).map_err(|_| format!("item {n} is not a position")))
            .transpose()
            .map_err(|why| self.error(ErrorKind::NoFit, why))?;
        let mut path = match &target {
            Some(t) => parse_target(t, &name),
            None => Ok(vec![]),
        }
        .map_err(|why| self.error(ErrorKind::NoFit, why))?;
        match (&target, item, field) {
            (Some(_), Some(n), _) if append => path.push(Seg::Item(n)),
            (Some(_), ..) => {}
            (None, item, field) => {
                path.extend(item.map(Seg::Item));
                path.extend(field.map(Seg::Field));
            }
        }
        let root = match self.resolve(&name) {
            Some(root) => root,
            None if path.is_empty() => Root::Frame(self.open()),
            None => return Err(self.error(ErrorKind::NoFit, format!("no {name}"))),
        };
        let at = Loc { root, name, path };
        let old = if append {
            None
        } else {
            self.model.value(&at).cloned()
        };
        self.emit(changes, Change::Set { at, old, new })
    }

    fn enter(
        &mut self,
        changes: &mut Vec<Change>,
        line: u32,
        feature: String,
        inputs: Vec<(String, Value)>,
    ) -> Result<(), StepError> {
        let Some(info) = self.features.iter().find(|f| f.name == feature) else {
            return Err(self.error(ErrorKind::NoFit, format!("no feature {feature}")));
        };
        self.go(changes, info.line, feature.clone(), false)?;
        let frame = Frame {
            feature,
            call_line: Some(line),
            vars: inputs,
        };
        self.emit(changes, Change::Push(frame))
    }

    fn leave(
        &mut self,
        changes: &mut Vec<Change>,
        line: u32,
        feature: &str,
    ) -> Result<(), StepError> {
        let top = self.open();
        let frame = self.model.frames[top].clone();
        if top == 0 || frame.feature != feature {
            let why = format!("leave of {feature} but {} is running", frame.feature);
            return Err(self.error(ErrorKind::NoFit, why));
        }
        self.go(changes, line, frame.feature.clone(), true)?;
        // `Pop` keeps the popped frame's marks, so clear them first (R10). Marks are sorted
        // by frame, and the popped frame is the top one, so its marks end the list.
        let from = self.model.marks.partition_point(|m| m.frame < top);
        let clears: Vec<Change> = self.model.marks[from..]
            .iter()
            .map(|m| Change::Marker {
                frame: top,
                at: m.at.clone(),
                old: Some(m.item),
                new: None,
            })
            .collect();
        for clear in clears {
            self.emit(changes, clear)?;
        }
        self.emit(changes, Change::Pop(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAM: &str = "feature double\n  needs n as number\n  give n * 2\n\nfeature start\n  set r to double with 21\n  show r\n  ask \"Name?\" into who\n";
    const SHOW: &str = r#"{"line":7,"event":"show","text":"42"}"#;
    const ENTER: &str =
        r#"{"line":6,"event":"enter","feature":"double","inputs":{"n":{"number":"21"}}}"#;
    const LEAVE: &str = r#"{"line":6,"event":"leave","feature":"double","result":{"number":"42"}}"#;
    const ASK: &str = r#"{"line":8,"event":"ask","name":"who","question":"Name?","answer":"Ann"}"#;
    const NESTED: &str =
        "feature inner\n  give 1\n\nfeature outer\n  give inner\n\nfeature start\n  show outer\n";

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

    fn timeline_in(program: &str, trace: &str) -> Result<Timeline, StepError> {
        let (_, checked) = crate::check_program(program);
        let t = checked.expect("the program checks").timeline(trace)?;
        assert_reversible(&t);
        Ok(t)
    }

    fn timeline_str(trace: &str) -> Result<Timeline, StepError> {
        timeline_in(PROGRAM, trace)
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

    fn cursor(line: u32, feature: &str, end: bool) -> Cursor {
        let feature = feature.to_string();
        Cursor { line, feature, end }
    }

    #[test]
    fn a_call_pushes_and_pops_a_frame() {
        let t = timeline(&[ENTER, LEAVE]).unwrap();
        let n = ("n".to_string(), Value::Number("21".to_string()));
        let frame = Frame {
            feature: "double".to_string(),
            call_line: Some(6),
            vars: vec![n],
        };
        let line = Change::Line {
            old: cursor(5, "start", false),
            new: cursor(1, "double", false),
        };
        assert_eq!(t.steps[0].changes, vec![line, Change::Push(frame.clone())]);
        assert_eq!(t.steps[1].changes[1], Change::Pop(frame));
        assert_eq!(replay_to(&t, 1).frames.len(), 2);
        assert_eq!(replay_to(&t, 2).frames.len(), 1);
    }

    #[test]
    fn a_leave_shows_the_callee_chart_with_its_end_box() {
        let t = timeline(&[ENTER, LEAVE]).unwrap();
        assert_eq!(replay_to(&t, 2).cursor, cursor(6, "double", true));
        let said: Vec<&str> = t.steps.iter().map(|s| s.caption.as_str()).collect();
        assert_eq!(
            said,
            [
                "line 6: calling double with n = 21",
                "line 6: double gives 42"
            ]
        );
    }

    #[test]
    fn depth_is_the_open_calls_with_enter_and_leave_at_the_caller() {
        let at = |event: &str, feature: &str, line: u32| {
            let rest = if event == "enter" {
                r#","inputs":{}"#
            } else {
                ""
            };
            format!(r#"{{"line":{line},"event":"{event}","feature":"{feature}"{rest}}}"#)
        };
        let show = r#"{"line":8,"event":"show","text":"x"}"#;
        let trace = [
            at("enter", "outer", 8),
            at("enter", "inner", 5),
            show.to_string(),
            at("leave", "inner", 5),
            at("leave", "outer", 8),
        ];
        let t = timeline_in(NESTED, &trace.join("\n")).unwrap();
        let depths: Vec<usize> = t.steps.iter().map(|s| s.depth).collect();
        assert_eq!(depths, [0, 1, 2, 1, 0]);
    }

    #[test]
    fn a_leave_must_match_the_running_feature() {
        let ghost = r#"{"line":6,"event":"enter","feature":"ghost","inputs":{}}"#;
        fails(&format!("{SHOW}\n{ghost}"), 2, ErrorKind::NoFit);
        let start = r#"{"line":6,"event":"leave","feature":"start"}"#;
        fails(&format!("{ENTER}\n{start}"), 2, ErrorKind::NoFit);
        fails(LEAVE, 1, ErrorKind::NoFit);
        // Nothing is open, so this would pop `start` itself.
        let e = timeline_str(start).unwrap_err();
        assert_eq!((e.line, e.kind), (1, ErrorKind::NoFit));
        assert!(e.why.contains("start"), "{}", e.why);
    }

    #[test]
    fn a_leave_clears_the_marks_of_the_frame_it_pops() {
        // No event makes marks before task 8, which adds the end-to-end test of this.
        let (_, checked) = crate::check_program(PROGRAM);
        let program = checked.as_ref().unwrap().program();
        let features = [FeatureInfo {
            name: "double".to_string(),
            line: 1,
        }];
        let mut b = Builder {
            model: Model::new(5, &[]),
            narrator: Narrator::new(program),
            features: &features,
            last_line: 8,
            at: 1,
        };
        b.step(ENTER).unwrap();
        let at = Loc {
            root: Root::Frame(1),
            name: "n".to_string(),
            path: vec![],
        };
        b.model.set_mark(1, &at, Some(1));
        b.at = 2;
        let step = b.step(LEAVE).unwrap();
        assert!(matches!(step.changes[1], Change::Marker { new: None, .. }));
        assert!(matches!(step.changes[2], Change::Pop(_)));
        assert!(b.model.marks.is_empty());
    }

    fn text(s: &str) -> Value {
        Value::Text(s.to_string())
    }

    #[test]
    fn an_ask_adds_an_answer_line_and_a_text_variable() {
        let t = timeline(&[ASK]).unwrap();
        let m = replay_to(&t, 1);
        let out = OutLine {
            text: "Ann".to_string(),
            answer: true,
        };
        assert_eq!(m.output, vec![out]);
        assert_eq!(m.frames[0].vars, vec![("who".to_string(), text("Ann"))]);
        assert_eq!(
            t.steps[0].caption,
            "line 8: the answer \"Ann\" goes into who"
        );
    }

    #[test]
    fn a_second_ask_replaces_the_variable_in_place() {
        let again = ASK.replace("Ann", "Bo");
        let t = timeline(&[ASK, &again]).unwrap();
        assert_eq!(
            replay_to(&t, 2).frames[0].vars,
            vec![("who".to_string(), text("Bo"))]
        );
        assert!(matches!(&t.steps[1].changes[1],
            Change::Set { old: Some(old), .. } if *old == text("Ann")));
        // An input of the running call is replaced where it stands.
        let enter = r#"{"line":6,"event":"enter","feature":"double","inputs":{"a":{"number":"1"},"b":{"number":"2"}}}"#;
        let ask = ASK.replace("who", "a");
        let t = timeline(&[enter, &ask]).unwrap();
        let vars = replay_to(&t, 2).frames[1].vars.clone();
        let b = ("b".to_string(), Value::Number("2".to_string()));
        assert_eq!(vars, vec![("a".to_string(), text("Ann")), b]);
    }

    const TABLES: &str = "record Expense\n  name as text\n\ntable rows of Expense in \"rows.csv\"\n\nfeature start\n  load rows\n  if 1 is greater than 0\n    show \"yes\"\n  save rows\n  clear rows\n";
    const ROW: &str = r#"{"record":"Expense","fields":{"name":{"text":"Tea"}}}"#;
    const CHECK: &str = r#"{"line":8,"event":"check","condition":"1 is greater than 0","values":{},"result":"yes"}"#;

    fn tables(lines: &[&str]) -> Result<Timeline, StepError> {
        timeline_in(TABLES, &lines.join("\n"))
    }

    fn file(line: u32, table: &str, action: &str, values: &str) -> String {
        format!(
            r#"{{"line":{line},"event":"file","table":"{table}","file":"rows.csv","action":"{action}","rows":1{values}}}"#
        )
    }

    fn row_list() -> String {
        format!(r#","values":{{"list":[{ROW}]}}"#)
    }

    fn set_old(step: &Step) -> Option<Value> {
        match &step.changes[1] {
            Change::Set { old, .. } => old.clone(),
            other => panic!("not a set: {other:?}"),
        }
    }

    #[test]
    fn a_check_sets_the_condition_and_a_second_replaces_it() {
        let t = tables(&[CHECK, &CHECK.replace("yes", "no")]).unwrap();
        let first = replay_to(&t, 1).condition.unwrap();
        assert_eq!(
            (first.line, first.text.as_str(), first.result),
            (8, "1 is greater than 0", true)
        );
        assert!(!replay_to(&t, 2).condition.unwrap().result);
        let Change::Condition { old, .. } = &t.steps[1].changes[1] else {
            panic!("not a condition")
        };
        assert_eq!(old.as_ref(), Some(&first));
        assert_eq!(
            t.steps[0].caption,
            "line 8: 1 is greater than 0, so the block runs"
        );
    }

    #[test]
    fn a_check_on_an_impossible_line_is_no_fit_but_without_a_condition_unreadable() {
        for line in [0, 99] {
            fails_in(
                TABLES,
                &CHECK.replace(":8,", &format!(":{line},")),
                1,
                ErrorKind::NoFit,
            );
        }
        fails_in(
            TABLES,
            &CHECK.replace(":8,", ":7,"),
            1,
            ErrorKind::Unreadable,
        );
    }

    #[test]
    fn a_load_sets_the_table_to_its_values_and_a_clear_empties_it() {
        let (load, clear) = (
            file(7, "rows", "load", &row_list()),
            file(11, "rows", "clear", ""),
        );
        let t = tables(&[&load, &file(10, "rows", "save", ""), &clear, &load]).unwrap();
        let json = crate::trace::json::parse(ROW).unwrap();
        let row = crate::trace::event::decode_value(&json).unwrap();
        let rows = |p: usize| replay_to(&t, p).tables[0].1.clone();
        assert_eq!(rows(1), Value::List(vec![row]));
        assert_eq!(rows(2), rows(1));
        assert_eq!(rows(3), Value::List(vec![]));
        assert_eq!(set_old(&t.steps[0]), Some(Value::List(vec![])));
        assert_eq!(t.steps[1].changes.len(), 1);
        assert_eq!(set_old(&t.steps[3]), Some(Value::List(vec![])));
        assert_eq!(
            t.steps[0].caption,
            "line 7: loaded rows from rows.csv (1 row)"
        );
        assert_eq!(
            t.steps[1].caption,
            "line 10: saved rows to rows.csv (1 row)"
        );
    }

    fn fails_in(program: &str, trace: &str, line: usize, kind: ErrorKind) -> String {
        let e = timeline_in(program, trace).unwrap_err();
        assert_eq!((e.line, e.kind), (line, kind), "{}", e.why);
        e.why
    }

    #[test]
    fn file_events_on_a_bad_table_or_without_values_are_refused() {
        let why = fails_in(
            TABLES,
            &file(7, "rows", "load", ""),
            1,
            ErrorKind::Unreadable,
        );
        assert_eq!(why, "the load event has no values");
        for action in ["load", "clear", "save"] {
            let ghost = file(7, "ghost", action, &row_list());
            assert_eq!(
                fails_in(TABLES, &ghost, 1, ErrorKind::NoFit),
                "no table ghost"
            );
        }
    }

    #[test]
    fn a_fail_sets_the_failure_and_its_caption_is_the_trimmed_message() {
        let fail = r#"{"line":8,"event":"fail","failure":4,"message":" no "}"#;
        let t = tables(&[fail]).unwrap();
        let failure = Failure {
            failure: 4,
            message: " no ".to_string(),
        };
        assert_eq!(replay_to(&t, 1).fail, Some(failure));
        assert_eq!(t.steps[0].caption, "no");
    }

    #[test]
    fn set_and_loop_events_wait_for_their_tasks() {
        let looped = r#"{"line":8,"event":"loop","name":"x","turn":1,"value":{"number":"1"}}"#;
        fails_in(TABLES, looped, 1, ErrorKind::NoFit);
    }

    #[test]
    fn a_trailing_newline_is_no_line_and_a_blank_line_is_unreadable() {
        let trace = format!("{SHOW}\n{SHOW}\n");
        assert_eq!(timeline_str(&trace).unwrap().steps.len(), 2);
        fails(&format!("{SHOW}\n\n{SHOW}"), 2, ErrorKind::Unreadable);
    }
}
