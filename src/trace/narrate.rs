//! Sentences for trace events: one per event, indented by call depth, and the map from a line
//! to the condition that starts on it.

use std::collections::HashMap;
use std::io::{self, Write};

use super::event::{Event, FileAction, Value, decode};
use super::value::say;
use crate::ast::print::{expr, expr_with};
use crate::ast::program::Program;
use crate::ast::stmt::{Stmt, StmtKind};
use crate::ast::{Expr, ExprKind, Line};
use crate::program::load::Unit;

/// Which statement a condition belongs to: an `if` or `otherwise if`, or a `repeat while`.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Branch {
    Block,
    Loop,
}

/// What `Narrator::line` saw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Narrated {
    /// An ordinary event.
    Event,
    /// A `fail` event: the run failed and its failure line is on the error stream.
    Failed,
}

pub struct Narrator<'p> {
    /// Keyed by the used file's path (none for the main file) and the line.
    conditions: HashMap<(Option<String>, Line), (&'p Expr, Branch)>,
    /// Open calls below `start`: each sentence is indented 2 spaces per call.
    depth: usize,
    /// Trace lines read so far, for error messages.
    events: usize,
}

impl<'p> Narrator<'p> {
    /// Maps each line where a condition starts to that condition.
    pub fn new(program: &'p Program) -> Self {
        let mut conditions = HashMap::new();
        add_conditions(None, program, &mut conditions);
        Narrator {
            conditions,
            depth: 0,
            events: 0,
        }
    }

    /// Like `new`, for every file of a program, the main file first. `_main_name` is not read:
    /// trace events already carry the shown names and the `source` path of their file.
    pub fn for_units(units: &'p [Unit], _main_name: &str) -> Self {
        let mut conditions = HashMap::new();
        for unit in units {
            add_conditions(unit.path.as_deref(), &unit.program, &mut conditions);
        }
        Narrator {
            conditions,
            depth: 0,
            events: 0,
        }
    }

    /// Narrates one trace line: a `show` text on `out`, a `fail` on `err`, anything else as a
    /// sentence on `out`. The outer error is a write failure (the caller's I/O). The inner
    /// error is a corrupt stream: `event N: <why>` with N the 1-based number of the line in the
    /// stream, for a line that is not an event or a `check` on a line where no condition
    /// starts; nothing is written for it. `Narrated::Failed` tells the caller a `fail` event
    /// was seen, so it need not decode the line again.
    pub fn line(
        &mut self,
        event_line: &str,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> io::Result<Result<Narrated, String>> {
        self.events += 1;
        let n = self.events;
        let event = match decode(event_line) {
            Ok(event) => event,
            Err(e) => return Ok(Err(format!("event {n}: {e}"))),
        };
        let enters = matches!(event, Event::Enter { .. });
        let sentence = match event {
            Event::Show { text, .. } => {
                writeln!(out, "{text}")?;
                return Ok(Ok(Narrated::Event));
            }
            Event::Fail {
                line,
                source,
                failure,
                message,
            } => {
                let at = at(source.as_deref(), line);
                writeln!(err, "{at}: failure {failure}: {message}")?;
                return Ok(Ok(Narrated::Failed));
            }
            Event::Set {
                line,
                source,
                name,
                item,
                field,
                target,
                from,
                to,
                ..
            } => {
                let path = Path {
                    name: &name,
                    item,
                    field: field.as_deref(),
                    target: target.as_deref(),
                };
                set_sentence(&at(source.as_deref(), line), &path, from.is_some(), &to)
            }
            Event::Check {
                line,
                source,
                values,
                result,
                ..
            } => match self.check_at(source.as_deref(), line, &values, result) {
                Some(sentence) => Some(sentence),
                None => {
                    return Ok(Err(format!(
                        "event {n}: no condition starts on {}",
                        at(source.as_deref(), line)
                    )));
                }
            },
            Event::Loop {
                line,
                source,
                name,
                value,
                ..
            } => Some(format!(
                "{}: {name} is {}",
                at(source.as_deref(), line),
                say(&value)
            )),
            Event::Enter {
                line,
                source,
                feature,
                inputs,
            } => {
                let with: Vec<String> = inputs
                    .iter()
                    .map(|(k, v)| format!("{k} = {}", say(v)))
                    .collect();
                let with = if with.is_empty() {
                    String::new()
                } else {
                    format!(" with {}", with.join(", "))
                };
                Some(format!(
                    "{}: calling {feature}{with}",
                    at(source.as_deref(), line)
                ))
            }
            Event::Leave {
                line,
                source,
                feature,
                result,
            } => {
                let at = at(source.as_deref(), line);
                // The callee's own sentences are one level deeper than its enter and leave.
                self.depth = self.depth.saturating_sub(1);
                Some(match result {
                    Some(v) => format!("{at}: {feature} gives {}", say(&v)),
                    None => format!("{at}: {feature} ends"),
                })
            }
            Event::Ask {
                line,
                source,
                name,
                answer,
                ..
            } => Some(format!(
                "{}: the answer {} goes into {name}",
                at(source.as_deref(), line),
                say(&Value::Text(answer))
            )),
            Event::File {
                line,
                source,
                table,
                file,
                action,
                rows,
                ..
            } => {
                let s = if rows == 1 { "" } else { "s" };
                let at = at(source.as_deref(), line);
                Some(match action {
                    FileAction::Load => {
                        format!("{at}: loaded {table} from {file} ({rows} row{s})")
                    }
                    FileAction::Save => {
                        format!("{at}: saved {table} to {file} ({rows} row{s})")
                    }
                    FileAction::Clear => format!("{at}: cleared {table}"),
                })
            }
        };
        if let Some(sentence) = sentence {
            writeln!(out, "{}{sentence}", "  ".repeat(self.depth))?;
        }
        // An enter opens a level for the callee's sentences, after its own is written.
        if enters {
            self.depth += 1;
        }
        Ok(Ok(Narrated::Event))
    }

    /// The sentence for a `check` event on `line`, or none when no condition starts there.
    pub fn check(&self, line: Line, values: &[(String, Value)], result: bool) -> Option<String> {
        self.check_at(None, line, values, result)
    }

    /// Like `check`, for a line of the used file `source` (the main file when none).
    pub fn check_at(
        &self,
        source: Option<&str>,
        line: Line,
        values: &[(String, Value)],
        result: bool,
    ) -> Option<String> {
        let (cond, branch) = self.conditions.get(&(source.map(str::to_string), line))?;
        let at = at(source, line);
        let (runs, skips) = match branch {
            Branch::Block => ("the block runs", "the block is skipped"),
            Branch::Loop => ("the loop runs", "the loop ends"),
        };
        let truth = if result { "yes" } else { "no" };
        let tail = if result { runs } else { skips };
        // A bare name or field read is written `<name> is yes` / `<name> is no`.
        if matches!(cond.kind, ExprKind::Name(_) | ExprKind::FieldOf { .. }) {
            return Some(format!("{at}: {} is {truth}, so {tail}", expr(cond)));
        }
        let said: HashMap<&str, String> =
            values.iter().map(|(k, v)| (k.as_str(), say(v))).collect();
        let shown = expr_with(cond, &|e| match e.kind {
            ExprKind::Name(_) | ExprKind::FieldOf { .. } => said.get(expr(e).as_str()).cloned(),
            _ => None,
        });
        // Any other truth that is not a comparison (an item, a call, `first of`) is told its
        // value the same way.
        let mut inner: &Expr = cond;
        while let ExprKind::Paren(x) = &inner.kind {
            inner = &**x;
        }
        let comparison = matches!(
            inner.kind,
            ExprKind::Compare { .. }
                | ExprKind::IsNumber { .. }
                | ExprKind::Not(_)
                | ExprKind::And(_)
                | ExprKind::Or(_)
        );
        if !comparison {
            return Some(format!("{at}: {shown} is {truth}, so {tail}"));
        }
        let is_no = if result { "" } else { " is no" };
        Some(format!("{at}: {shown}{is_no}, so {tail}"))
    }
}

/// What a `set` event changed: the variable, and the item, field or whole path below it.
struct Path<'a> {
    name: &'a str,
    item: Option<i64>,
    field: Option<&'a str>,
    target: Option<&'a str>,
}

/// The sentence for a `set` event. An item with no old value and no field is an append. A
/// `target` is the whole path and stands in for the name, item and field.
fn set_sentence(at: &str, path: &Path, had_old: bool, to: &Value) -> Option<String> {
    let value = say(to);
    let Path {
        name,
        item,
        field,
        target,
    } = *path;
    let appended = |n: i64, whole: &str| {
        let s = if n == 1 { "" } else { "s" };
        format!("{at}: {value} is appended to {whole} (now {n} item{s})")
    };
    if let Some(whole) = target {
        return Some(match item {
            Some(n) if !had_old => appended(n, whole),
            _ => format!("{at}: {whole} becomes {value}"),
        });
    }
    let target = match (item, field) {
        (None, None) if !had_old => return Some(format!("{at}: {name} is {value}")),
        (None, None) => name.to_string(),
        (None, Some(f)) => format!("{f} of {name}"),
        (Some(n), None) if !had_old => return Some(appended(n, name)),
        (Some(n), None) => format!("item {n} of {name}"),
        (Some(n), Some(f)) => format!("{f} of item {n} of {name}"),
    };
    Some(format!("{at}: {target} becomes {value}"))
}

/// `line N`, or `PATH line N` for a line of the used file `PATH`.
pub fn at(source: Option<&str>, line: u32) -> String {
    match source {
        Some(path) => format!("{path} line {line}"),
        None => format!("line {line}"),
    }
}

type Conditions<'p> = HashMap<(Option<String>, Line), (&'p Expr, Branch)>;

fn add_conditions<'p>(source: Option<&str>, program: &'p Program, map: &mut Conditions<'p>) {
    for feature in program.features() {
        collect(source, &feature.body, map);
    }
}

fn collect<'p>(source: Option<&str>, stmts: &'p [Stmt], map: &mut Conditions<'p>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::If {
                branches,
                otherwise,
            } => {
                for (cond, body) in branches {
                    map.insert(
                        (source.map(str::to_string), cond.line),
                        (cond, Branch::Block),
                    );
                    collect(source, body, map);
                }
                collect(source, otherwise.as_deref().unwrap_or(&[]), map);
            }
            StmtKind::RepeatWhile { cond, body } => {
                map.insert(
                    (source.map(str::to_string), cond.line),
                    (cond, Branch::Loop),
                );
                collect(source, body, map);
            }
            StmtKind::ForEachIn { body, .. } | StmtKind::ForEachRange { body, .. } => {
                collect(source, body, map);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Source;

    fn num(s: &str) -> Value {
        Value::Number(s.into())
    }

    /// The sentence for a check on `line` of `body` (inside `feature start`).
    fn sentence(body: &str, line: Line, values: &[(&str, Value)], result: bool) -> String {
        let text = format!("feature start\n{body}");
        let src = Source::new(&text);
        let program = crate::parse_source(&src).expect("parses");
        let values: Vec<(String, Value)> = values
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        Narrator::new(&program)
            .check(line, &values, result)
            .expect("a condition starts there")
    }

    /// The narration of `lines`: (stdout, stderr).
    fn narrate(body: &str, lines: &[&str]) -> (String, String) {
        let text = format!("feature start\n{body}");
        let src = Source::new(&text);
        let program = crate::parse_source(&src).expect("parses");
        let mut n = Narrator::new(&program);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        for l in lines {
            n.line(l, &mut out, &mut err).unwrap().unwrap();
        }
        (
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    const N: &str = "{\"number\":\"";

    #[test]
    fn show_and_fail_are_printed_unindented_on_their_streams() {
        let (out, err) = narrate(
            "  show 1\n",
            &[
                r#"{"line":2,"event":"show","text":"hi \"there\""}"#,
                r#"{"line":2,"event":"fail","failure":1,"message":"dividing by zero (n is 0)"}"#,
            ],
        );
        assert_eq!(out, "hi \"there\"\n");
        assert_eq!(err, "line 2: failure 1: dividing by zero (n is 0)\n");
    }

    /// The narration of one `set` event whose keys after `name` are `rest`.
    fn set_line(rest: &str) -> String {
        let l = format!(r#"{{"line":6,"event":"set","name":"grid"{rest}}}"#);
        narrate("  show 1\n", &[l.as_str()]).0
    }

    #[test]
    fn deep_sets_are_narrated() {
        let said = set_line(&format!(
            r#","target":"item 2 of item 1 of grid","from":{N}2"}},"to":{N}9"}}"#
        ));
        assert_eq!(said, "line 6: item 2 of item 1 of grid becomes 9\n");
    }

    #[test]
    fn nothing_is_said() {
        let cell = r#"{"nothing":"Cell"}"#;
        assert_eq!(
            set_line(&format!(r#","to":{cell}"#)),
            "line 6: grid is nothing\n"
        );
        assert_eq!(
            set_line(&format!(r#","from":{N}1"}},"to":{cell}"#)),
            "line 6: grid becomes nothing\n"
        );
        let said = set_line(&format!(
            r#","target":"next of grid","from":{N}1"}},"to":{cell}"#
        ));
        assert_eq!(said, "line 6: next of grid becomes nothing\n");
    }

    #[test]
    fn nested_values_are_said_in_source_form() {
        let row = |a: &str, b: &str| format!(r#"{{"list":[{N}{a}"}},{N}{b}"}}]}}"#);
        let grid = format!(r#"{{"list":[{},{}]}}"#, row("1", "2"), row("3", "4"));
        assert_eq!(
            set_line(&format!(r#","to":{grid}"#)),
            "line 6: grid is list of (list of 1, 2), (list of 3, 4)\n"
        );
        let cell = r#"{"record":"Cell","fields":{"value":{"number":"1"},"next":{"record":"Cell","fields":{"value":{"number":"2"},"next":{"nothing":"Cell"}}}}}"#;
        assert_eq!(
            set_line(&format!(r#","to":{cell}"#)),
            "line 6: grid is Cell with value 1, next (Cell with value 2, next nothing)\n"
        );
        // The three-item cut is for the top level only; inner lists are said whole.
        let long = format!(
            r#"{{"list":[{}]}}"#,
            row("1", "2").replace("]}", ",{\"number\":\"3\"},{\"number\":\"4\"}]}")
        );
        let outer = format!(r#"{{"list":[{long}]}}"#);
        assert_eq!(
            set_line(&format!(r#","to":{outer}"#)),
            "line 6: grid is list of (list of (list of 1, 2, 3, 4))\n"
        );
    }

    #[test]
    fn appends_to_paths_are_narrated() {
        assert_eq!(
            set_line(&format!(
                r#","target":"item 1 of grid","item":4,"to":{N}7"}}"#
            )),
            "line 6: 7 is appended to item 1 of grid (now 4 items)\n"
        );
        assert_eq!(
            set_line(&format!(
                r#","target":"children of root","item":1,"to":{N}7"}}"#
            )),
            "line 6: 7 is appended to children of root (now 1 item)\n"
        );
    }

    #[test]
    fn set_sentences() {
        let set = |extra: &str, to: &str| {
            let l = format!(r#"{{"line":4,"event":"set","name":"x"{extra},"to":{to}}}"#);
            narrate("  show 1\n", &[l.as_str()]).0
        };
        let from = format!(r#","from":{N}1"}}"#);
        let (to, five) = (format!(r#"{N}12"}}"#), format!(r#"{N}5"}}"#));
        assert_eq!(set("", &to), "line 4: x is 12\n");
        assert_eq!(set(&from, &to), "line 4: x becomes 12\n");
        assert_eq!(
            set(&format!(r#","field":"amount"{from}"#), &to),
            "line 4: amount of x becomes 12\n"
        );
        assert_eq!(
            set(&format!(r#","item":2{from}"#), &to),
            "line 4: item 2 of x becomes 12\n"
        );
        assert_eq!(
            set(&format!(r#","item":2,"field":"amount"{from}"#), &to),
            "line 4: amount of item 2 of x becomes 12\n"
        );
        assert_eq!(
            set(r#","item":1"#, &five),
            "line 4: 5 is appended to x (now 1 item)\n"
        );
        assert_eq!(
            set(r#","item":4"#, &five),
            "line 4: 5 is appended to x (now 4 items)\n"
        );
    }

    #[test]
    fn loop_ask_file_and_calls_are_narrated_with_a_staircase() {
        let lines = [
            r#"{"line":9,"event":"loop","name":"price","turn":1,"value":{"number":"150"}}"#,
            r#"{"line":8,"event":"enter","feature":"gcd","inputs":{"a":{"number":"48"},"b":{"number":"36"}}}"#,
            r#"{"line":3,"event":"enter","feature":"report","inputs":{}}"#,
            r#"{"line":4,"event":"ask","name":"item","question":"q","answer":"a \"b\""}"#,
            r#"{"line":3,"event":"leave","feature":"report"}"#,
            r#"{"line":8,"event":"leave","feature":"gcd","result":{"number":"12"}}"#,
            r#"{"line":2,"event":"file","table":"expenses","file":"expenses.csv","action":"load","rows":12}"#,
            r#"{"line":3,"event":"file","table":"expenses","file":"expenses.csv","action":"save","rows":1}"#,
            r#"{"line":4,"event":"file","table":"expenses","file":"expenses.csv","action":"clear","rows":0}"#,
        ];
        let (out, err) = narrate("  show 1\n", &lines);
        assert_eq!(
            out,
            "line 9: price is 150\n\
             line 8: calling gcd with a = 48, b = 36\n\
             \x20 line 3: calling report\n\
             \x20   line 4: the answer \"a \"\"b\"\"\" goes into item\n\
             \x20 line 3: report ends\n\
             line 8: gcd gives 12\n\
             line 2: loaded expenses from expenses.csv (12 rows)\n\
             line 3: saved expenses to expenses.csv (1 row)\n\
             line 4: cleared expenses\n"
        );
        assert_eq!(err, "");
    }

    const FAIL: &str =
        r#"{"line":6,"event":"fail","failure":1,"message":"dividing by zero (n is 0)"}"#;

    #[test]
    fn a_fail_and_a_show_at_depth_two_are_never_indented() {
        let enter =
            |f: &str| format!(r#"{{"line":3,"event":"enter","feature":"{f}","inputs":{{}}}}"#);
        let (a, b) = (enter("a"), enter("b"));
        let show = r#"{"line":4,"event":"show","text":"deep"}"#;
        let (out, err) = narrate("  show 1\n", &[&a, &b, show, FAIL]);
        assert_eq!(out, "line 3: calling a\n  line 3: calling b\ndeep\n");
        assert_eq!(err, "line 6: failure 1: dividing by zero (n is 0)\n");
    }

    #[test]
    fn line_reports_a_fail_and_numbers_a_bad_line() {
        let src = Source::new("feature start\n  if 1 is 1\n    show 1\n");
        let program = crate::parse_source(&src).unwrap();
        let mut n = Narrator::new(&program);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let show = r#"{"line":3,"event":"show","text":"x"}"#;
        let mut run = |l: &str| n.line(l, &mut out, &mut err).unwrap();
        assert_eq!(run(show), Ok(Narrated::Event));
        assert_eq!(run(FAIL), Ok(Narrated::Failed));
        let e = run("nope").unwrap_err();
        assert!(e.starts_with("event 3: "), "{e}");
        assert!(!e.contains("nope"), "{e}");
        // A check where no condition starts is a corrupt stream too.
        let check = r#"{"line":9,"event":"check","condition":"c","values":{},"result":"yes"}"#;
        assert_eq!(
            run(check),
            Err("event 4: no condition starts on line 9".to_string())
        );
    }

    #[test]
    fn long_text_in_an_enter_is_cut() {
        let long = "x".repeat(70);
        let l = format!(
            r#"{{"line":3,"event":"enter","feature":"f","inputs":{{"t":{{"text":"{long}"}}}}}}"#
        );
        let (out, _) = narrate("  show 1\n", &[&l]);
        assert_eq!(
            out,
            format!("line 3: calling f with t = \"{}…\"\n", "x".repeat(60))
        );
    }

    #[test]
    fn a_check_event_is_narrated_and_a_bad_line_is_an_error() {
        let body = "  if paid\n    show 1\n";
        let (out, _) = narrate(
            body,
            &[
                r#"{"line":2,"event":"check","condition":"paid","values":{"paid":{"truth":"no"}},"result":"no"}"#,
            ],
        );
        assert_eq!(out, "line 2: paid is no, so the block is skipped\n");
        let src = Source::new("feature start\n  show 1\n");
        let program = crate::parse_source(&src).unwrap();
        let r = Narrator::new(&program).line("nope", &mut Vec::new(), &mut Vec::new());
        assert!(r.unwrap().is_err());
    }

    #[test]
    fn a_name_is_replaced_by_its_value() {
        let body = "  set price to 150\n  if price is greater than 100\n    show \"x\"\n";
        assert_eq!(
            sentence(body, 3, &[("price", num("150"))], true),
            "line 3: 150 is greater than 100, so the block runs"
        );
        assert_eq!(
            sentence(body, 3, &[("price", num("50"))], false),
            "line 3: 50 is greater than 100 is no, so the block is skipped"
        );
    }

    #[test]
    fn a_field_read_and_a_name_are_replaced_in_an_and() {
        let body = "  if name of e is \"tea\" and paid\n    show \"x\"\n";
        let values = [
            ("name of e", Value::Text("tea".into())),
            ("paid", Value::Truth(true)),
        ];
        assert_eq!(
            sentence(body, 2, &values, true),
            "line 2: \"tea\" is \"tea\" and yes, so the block runs"
        );
    }

    #[test]
    fn a_single_name_is_written_name_is_yes_or_no() {
        let body = "  if paid\n    show \"x\"\n";
        let values = [("paid", Value::Truth(true))];
        assert_eq!(
            sentence(body, 2, &values, true),
            "line 2: paid is yes, so the block runs"
        );
        let values = [("paid", Value::Truth(false))];
        assert_eq!(
            sentence(body, 2, &values, false),
            "line 2: paid is no, so the block is skipped"
        );
    }

    #[test]
    fn any_condition_that_is_a_truth_not_a_comparison_is_written_is_yes_or_no() {
        let flags = "  set flags to list of yes, no\n  set i to 2\n";
        let item = format!("{flags}  if item i of flags\n    show 1\n");
        let at = [("i", num("2"))];
        assert_eq!(
            sentence(&item, 4, &at, true),
            "line 4: item 2 of flags is yes, so the block runs"
        );
        assert_eq!(
            sentence(&item, 4, &at, false),
            "line 4: item 2 of flags is no, so the block is skipped"
        );
        let first = format!("{flags}  if first of flags\n    show 1\n");
        assert_eq!(
            sentence(&first, 4, &[], true),
            "line 4: first of flags is yes, so the block runs"
        );
        let call = "  set x to 1\n  if ready with x\n    show 1\n";
        assert_eq!(
            sentence(call, 3, &[], false),
            "line 3: ready with x is no, so the block is skipped"
        );
        let looped = "  repeat while item 1 of flags\n    show 1\n";
        assert_eq!(
            sentence(looped, 2, &[], true),
            "line 2: item 1 of flags is yes, so the loop runs"
        );
    }

    #[test]
    fn a_call_stays_as_written() {
        // A call with inputs is a `Call` node; only names are ever looked up, so even a
        // value listed under the call's own name is not used.
        let body = "  if f with 1 is greater than 5\n    show \"x\"\n";
        assert_eq!(
            sentence(body, 2, &[("f", num("7"))], true),
            "line 2: f with 1 is greater than 5, so the block runs"
        );
    }

    #[test]
    fn a_call_keeps_its_name_but_its_inputs_are_replaced() {
        let body = "  if f with price is greater than 5\n    show \"x\"\n";
        assert_eq!(
            sentence(body, 2, &[("price", num("150")), ("f", num("7"))], true),
            "line 2: f with 150 is greater than 5, so the block runs"
        );
    }

    #[test]
    fn an_item_position_name_is_replaced_but_the_list_is_not() {
        let body = "  if item i of xs is 9\n    show \"x\"\n";
        assert_eq!(
            sentence(body, 2, &[("i", num("2"))], true),
            "line 2: item 2 of xs is 9, so the block runs"
        );
    }

    #[test]
    fn otherwise_if_and_repeat_while_find_their_own_lines() {
        let body = "  if n is 1\n    show \"a\"\n  otherwise if n is 2\n    show \"b\"\n  repeat while n is less than 2\n    add 1 to n\n";
        let n = |v| [("n", num(v))];
        assert_eq!(
            sentence(body, 4, &n("2"), true),
            "line 4: 2 is 2, so the block runs"
        );
        assert_eq!(
            sentence(body, 6, &n("1"), true),
            "line 6: 1 is less than 2, so the loop runs"
        );
        assert_eq!(
            sentence(body, 6, &n("2"), false),
            "line 6: 2 is less than 2 is no, so the loop ends"
        );
    }

    #[test]
    fn a_line_with_no_condition_has_no_sentence() {
        let src = Source::new("feature start\n  show 1\n");
        let program = crate::parse_source(&src).expect("parses");
        assert_eq!(Narrator::new(&program).check(2, &[], true), None);
    }

    const MAIN: &str = "use \"greet.gloss\"\nfeature start\n  set n to 0\n  if n is 0\n    run hello of greet.gloss\n";
    const GREET: &str = "feature hello\n  set k to 5\n  if k is 5\n    show \"hi\"\n";

    /// The narration of `lines` for MAIN and GREET: (stdout, stderr).
    fn narrate_two(lines: &[&str]) -> (String, String) {
        let folder = crate::program::folder::MemFolder::new(&[("greet.gloss", GREET)]);
        let (ds, checked) = crate::check_files("main.gloss", MAIN, &folder);
        let checked = checked.unwrap_or_else(|| panic!("checks: {ds:?}"));
        let mut n = Narrator::for_units(checked.units(), "main.gloss");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        for l in lines {
            n.line(l, &mut out, &mut err).unwrap().unwrap();
        }
        (
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn narration_prefixes_a_used_files_lines() {
        let (out, _) = narrate_two(&[
            r#"{"line":5,"event":"enter","feature":"hello of greet.gloss","inputs":{}}"#,
            r#"{"line":2,"source":"greet.gloss","event":"set","name":"k","to":{"number":"5"}}"#,
            r#"{"line":4,"source":"greet.gloss","event":"show","text":"hi"}"#,
            r#"{"line":5,"event":"leave","feature":"hello of greet.gloss"}"#,
        ]);
        assert_eq!(
            out,
            "line 5: calling hello of greet.gloss\n  greet.gloss line 2: k is 5\nhi\nline 5: hello of greet.gloss ends\n"
        );
    }

    #[test]
    fn narration_finds_a_used_files_conditions() {
        // Both `if`s start on line 3 of their file's text.
        let main =
            "use \"greet.gloss\"\nfeature start\n  if 1 is 1\n    run hello of greet.gloss\n";
        let used = "feature hello\n  set k to 5\n  if k is 5\n    show \"hi\"\n";
        let folder = crate::program::folder::MemFolder::new(&[("greet.gloss", used)]);
        let (_, checked) = crate::check_files("main.gloss", main, &folder);
        let checked = checked.expect("checks");
        let n = Narrator::for_units(checked.units(), "main.gloss");
        let v = [("k".to_string(), num("5"))];
        assert_eq!(
            n.check_at(Some("greet.gloss"), 3, &v, true).as_deref(),
            Some("greet.gloss line 3: 5 is 5, so the block runs")
        );
        assert_eq!(
            n.check_at(None, 3, &[], true).as_deref(),
            Some("line 3: 1 is 1, so the block runs")
        );
        assert_eq!(n.check_at(Some("nope.gloss"), 3, &[], true), None);
    }

    #[test]
    fn narration_of_a_failure_in_a_used_file() {
        let (out, err) = narrate_two(&[
            r#"{"line":3,"source":"greet.gloss","event":"fail","failure":1,"message":"dividing by zero (n is 0)"}"#,
        ]);
        assert_eq!(out, "");
        assert_eq!(
            err,
            "greet.gloss line 3: failure 1: dividing by zero (n is 0)\n"
        );
    }

    #[test]
    fn at_names_the_file_only_for_a_used_file() {
        assert_eq!(at(None, 4), "line 4");
        assert_eq!(at(Some("a/b.gloss"), 4), "a/b.gloss line 4");
    }
}
