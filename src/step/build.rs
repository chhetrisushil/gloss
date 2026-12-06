//! Builds a `Timeline` from a trace: each event becomes a step of reversible changes.

use super::*;
use crate::ast::stmt::{Stmt, StmtKind};
use crate::ast::{Expr, ExprKind};
use crate::trace::event::{Event, FileAction, decode};
use crate::trace::narrate::Narrator;
use std::collections::HashMap;

/// A loop that has begun and not closed (P8). `turn` is the turn its mark shows.
struct OpenLoop {
    var: String,
    first: u32,
    last: u32,
    list: Option<Loc>,
    turn: usize,
}

/// A walked list's root and name (its path is not part of the key): a table or frame index, and
/// the variable's name.
type ListKey = (bool, usize, String);

fn list_key(at: &Loc) -> ListKey {
    match at.root {
        Root::Frame(i) => (false, i, at.name.clone()),
        Root::Table(i) => (true, i, at.name.clone()),
    }
}

/// The loops of the program by their line: the last line of the body, and the list walked.
type Loops<'p> = HashMap<(usize, u32), (u32, Option<&'p Expr>)>;

fn collect_loops<'p>(unit: usize, stmts: &'p [Stmt], into: &mut Loops<'p>) {
    for s in stmts {
        match &s.kind {
            StmtKind::ForEachIn { list, body, .. } => {
                into.insert(
                    (unit, s.line),
                    (body_last_line(body).max(s.line), Some(list)),
                );
                collect_loops(unit, body, into);
            }
            StmtKind::ForEachRange { body, .. } => {
                into.insert((unit, s.line), (body_last_line(body).max(s.line), None));
                collect_loops(unit, body, into);
            }
            StmtKind::RepeatWhile { body, .. } => collect_loops(unit, body, into),
            StmtKind::If {
                branches,
                otherwise,
            } => {
                let bodies = branches.iter().map(|(_, b)| b);
                bodies
                    .chain(otherwise)
                    .for_each(|b| collect_loops(unit, b, into));
            }
            _ => {}
        }
    }
}

/// The largest line of any statement or condition in the body, nested ones too.
fn body_last_line(stmts: &[Stmt]) -> u32 {
    let inner = |s: &Stmt| match &s.kind {
        StmtKind::If {
            branches,
            otherwise,
        } => {
            let each = branches.iter().map(|(c, b)| c.line.max(body_last_line(b)));
            each.chain(otherwise.iter().map(|o| body_last_line(o)))
                .max()
                .unwrap_or(0)
        }
        StmtKind::RepeatWhile { cond, body } => cond.line.max(body_last_line(body)),
        StmtKind::ForEachIn { body, .. } | StmtKind::ForEachRange { body, .. } => {
            body_last_line(body)
        }
        _ => 0,
    };
    stmts
        .iter()
        .map(|s| s.line.max(inner(s)))
        .max()
        .unwrap_or(0)
}

/// The name a list path starts from, and its steps: `Some(field)` or `None` for an item.
/// The root is a name and the file it is written with, if any (`people of data.gloss`).
type Spine = ((String, Option<String>), Vec<Option<String>>);

fn spine(e: &Expr) -> Option<Spine> {
    let (of, step) = match &e.kind {
        ExprKind::Paren(x) => return spine(x),
        ExprKind::Name(n) => return Some(((n.clone(), None), vec![])),
        ExprKind::InFile { name, file } => {
            return Some(((name.clone(), Some(file.clone())), vec![]));
        }
        ExprKind::FieldOf { field, of } => (of, Some(field.clone())),
        ExprKind::ItemOf { of, .. } => (of, None),
        _ => return None,
    };
    let (root, mut steps) = spine(of)?;
    steps.push(step);
    Some((root, steps))
}

/// One file of the program: `path` is none for the main file.
pub(super) struct Part<'a> {
    pub path: Option<&'a str>,
    pub program: &'a Program,
    pub written: &'a Source,
}

/// The name a trace event gives `name` of the file at `path` (`None` is the main file, whose
/// name is `main`): `NAME of PATH`, and bare in the main file.
fn shown(path: Option<&str>, name: &str, main: &str) -> String {
    crate::program::shown(&crate::program::key(path, name), None, main)
}

/// The lines of a file as written. The empty piece after a final newline is not a line.
fn written_lines(source: &Source) -> Vec<String> {
    let count = source.line_count();
    let last = if source.line(count).is_empty() {
        count - 1
    } else {
        count
    };
    (1..=last).map(|n| source.line(n).to_string()).collect()
}

pub(super) fn build(
    parts: &[Part],
    main_name: &str,
    narrator: Narrator,
    trace: &str,
) -> Result<Timeline, StepError> {
    let features: Vec<FeatureInfo> = parts
        .iter()
        .enumerate()
        .flat_map(|(unit, p)| {
            p.program.features().map(move |f| FeatureInfo {
                name: shown(p.path, &f.name, main_name),
                line: f.line,
                unit,
            })
        })
        .collect();
    let tables: Vec<String> = parts
        .iter()
        .flat_map(|p| {
            p.program
                .tables()
                .map(|t| shown(p.path, &t.name, main_name))
        })
        .collect();
    let Some(start) = features.iter().find(|f| f.name == "start") else {
        return Err(StepError {
            line: 0,
            kind: ErrorKind::NoFit,
            why: "the program has no feature start".to_string(),
        });
    };
    let mut lines: Vec<Vec<String>> = parts.iter().map(|p| written_lines(p.written)).collect();
    let mut loops = Loops::new();
    for (unit, p) in parts.iter().enumerate() {
        let each = p.program.features();
        each.for_each(|f| collect_loops(unit, &f.body, &mut loops));
    }
    let mut builder = Builder {
        model: Model::new(start.line, &tables),
        narrator,
        features: &features,
        loops,
        open: vec![vec![]],
        by_list: HashMap::new(),
        files: parts
            .iter()
            .zip(&lines)
            .map(|(p, l)| (p.path, l.len() as u32))
            .collect(),
        unit: 0,
        main: main_name,
        at: 0,
    };
    let mut steps = vec![];
    for (i, raw) in trace.lines().enumerate() {
        builder.at = i + 1;
        steps.push(builder.step(raw)?);
    }
    let used = parts[1..]
        .iter()
        .zip(lines.split_off(1))
        .map(|(p, l)| (p.path.unwrap_or_default().to_string(), l))
        .collect();
    Ok(Timeline {
        steps,
        features,
        tables,
        source: lines.remove(0),
        used,
    })
}

/// `item 2 of item 1 of grid` with `name = "grid"` is `[Item(1), Item(2)]`: outermost first.
/// The text gives only the shape (R15): which steps are items and which are fields. Each item
/// step takes its number from `positions`, in order, never from the text.
fn parse_target(
    target: &str,
    name: &str,
    positions: Option<&[i64]>,
) -> Result<Vec<Seg>, (ErrorKind, String)> {
    // A table of another file is named `NAME of PATH`, which is several words of its own.
    let mut words = split_top(target);
    let tail = split_top(name);
    let at = words.len().saturating_sub(tail.len());
    if words[at..] != tail[..] {
        let why = "the target does not end in its name".to_string();
        return Err((ErrorKind::NoFit, why));
    }
    words.truncate(at);
    let items = words.iter().filter(|w| w.starts_with("item ")).count();
    let given = positions.unwrap_or(&[]);
    if items != given.len() {
        let why = format!(
            "the target {target} has {items} item steps but the event gives {} positions",
            given.len()
        );
        return Err((ErrorKind::Unreadable, why));
    }
    let mut next = given.iter();
    let mut path = vec![];
    for word in words.iter().rev() {
        path.push(
            match next.clone().next().filter(|_| word.starts_with("item ")) {
                Some(&p) => {
                    next.next();
                    let at = usize::try_from(p).ok().filter(|&p| p >= 1);
                    Seg::Item(at.ok_or_else(|| {
                        (
                            ErrorKind::NoFit,
                            format!("position {p} is below 1 in {target}"),
                        )
                    })?)
                }
                None => Seg::Field(word.to_string()),
            },
        );
    }
    Ok(path)
}

/// Splits at ` of ` outside parentheses and text. Text is in double quotes and a quote inside
/// it is written twice (spec §3), so toggling on every quote also skips the escape.
fn split_top(text: &str) -> Vec<&str> {
    let (mut parts, mut depth, mut from, mut quoted) = (vec![], 0usize, 0, false);
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ' ' if depth == 0 && text[i..].starts_with(" of ") => {
                parts.push(&text[from..i]);
                from = i + 4;
            }
            _ => {}
        }
    }
    parts.push(&text[from..]);
    parts
}

/// A set event's `(item, field, (target, positions))`.
type Path = (
    Option<i64>,
    Option<String>,
    (Option<String>, Option<Vec<i64>>),
);

/// The working model, and what is needed to read one trace line.
struct Builder<'p> {
    model: Model,
    narrator: Narrator<'p>,
    features: &'p [FeatureInfo],
    loops: Loops<'p>,
    /// The open loops of each frame, outermost first.
    open: Vec<Vec<OpenLoop>>,
    /// The open loops by the list they walk: `(frame, position in open[frame])`, oldest first.
    /// Loops close newest first, so a list's entries are a stack (M11).
    by_list: HashMap<ListKey, Vec<(usize, usize)>>,
    /// Each file's path (none for the main file) and its last line.
    files: Vec<(Option<&'p str>, u32)>,
    /// The file the event being read is in.
    unit: usize,
    /// The main file's name, as another file writes it after `of`.
    main: &'p str,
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

    fn step(&mut self, raw: &str) -> Result<Step, StepError> {
        let event = decode(raw).map_err(|why| self.error(ErrorKind::Unreadable, why))?;
        let (Event::Set { line, source, .. }
        | Event::Check { line, source, .. }
        | Event::Loop { line, source, .. }
        | Event::Enter { line, source, .. }
        | Event::Leave { line, source, .. }
        | Event::Show { line, source, .. }
        | Event::Ask { line, source, .. }
        | Event::File { line, source, .. }
        | Event::Fail { line, source, .. }) = &event;
        let line = *line;
        let Some(unit) = self.files.iter().position(|f| f.0 == source.as_deref()) else {
            let why = format!(
                "the program has no file {}",
                source.as_deref().unwrap_or("")
            );
            return Err(self.error(ErrorKind::NoFit, why));
        };
        self.unit = unit;
        let (path, last_line) = self.files[unit];
        if line == 0 || line > last_line {
            let place = path.unwrap_or("the program");
            return Err(self.error(ErrorKind::NoFit, format!("line {line} is not in {place}")));
        }
        // The event belongs to the running feature's file: an enter and a leave to the caller's.
        let below = match event {
            Event::Enter { .. } => Some(self.open()),
            Event::Leave { .. } => self.open().checked_sub(1),
            _ => Some(self.open()),
        };
        if let Some(frame) = below {
            let running = &self.model.frames[frame].feature;
            let of = self.features.iter().find(|f| f.name == *running);
            if let Some(of) = of.filter(|f| f.unit != unit) {
                let home = self.files[of.unit].0.unwrap_or("the program");
                let here = path.unwrap_or("the program");
                let why = format!("{} is in {home} but the event is in {here}", of.name);
                return Err(self.error(ErrorKind::NoFit, why));
            }
        }
        let (mut out, mut err) = (vec![], vec![]);
        let seen = self.narrator.line(raw, &mut out, &mut err);
        seen.expect("a Vec takes every write")
            .map_err(|why| self.error(ErrorKind::Unreadable, why))?;
        let mut caption = String::from_utf8_lossy(&out).trim().to_string();
        let entering = matches!(event, Event::Enter { .. });
        let mut changes = vec![];
        // A leave closes all of its frame's loops itself.
        if !matches!(event, Event::Leave { .. }) {
            self.close(&mut changes, |l| (l.first..=l.last).contains(&line))?;
        }
        match event {
            Event::Enter {
                feature, inputs, ..
            } => self.enter(&mut changes, line, feature, inputs)?,
            Event::Leave { feature, .. } => self.leave(&mut changes, line, &feature)?,
            Event::Show { text, .. } => {
                self.at_top(&mut changes, line)?;
                // The caption is the shown text exactly (R29); only the narrator's own
                // sentences are trimmed.
                caption = text.clone();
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
                // MESSAGE`; the caption is the message exactly (R29).
                caption = message.clone();
                self.emit(&mut changes, Change::Fail(Failure { failure, message }))?;
            }
            Event::Set {
                name,
                item,
                field,
                target,
                positions,
                from,
                to,
                ..
            } => {
                self.at_top(&mut changes, line)?;
                self.set(
                    &mut changes,
                    name,
                    (item, field, (target, positions)),
                    from.is_some(),
                    to,
                )?;
            }
            Event::Loop {
                name,
                turn,
                positions,
                value,
                ..
            } => {
                self.at_top(&mut changes, line)?;
                self.turn(&mut changes, line, name, (turn, positions), value)?;
            }
        }
        // An enter and its leave belong to the caller; what is between them is one deeper.
        let depth = self.open() - usize::from(entering);
        Ok(Step {
            caption,
            line,
            unit: self.unit,
            depth,
            changes,
        })
    }

    /// The top frame's variable of that name, else a table (P5). Spec §3 forbids a variable
    /// that reuses a table's name, so for a valid program the order cannot matter.
    fn resolve(&self, name: &str) -> Option<Root> {
        let top = self.open();
        if self.model.frames[top].vars.iter().any(|(k, _)| k == name) {
            return Some(Root::Frame(top));
        }
        // A table of a used file is named `NAME of PATH`; a bare name is a table of the main
        // file, which a used file's feature cannot see by it.
        if self.unit > 0 && !name.contains(" of ") {
            return None;
        }
        let table = self.model.tables.iter().position(|(n, _)| n == name);
        table.map(Root::Table)
    }

    /// The place a loop's list starts from, written in the file being read as `name`, with
    /// `file` after it or not, and the name its events give it: a variable of the top frame,
    /// else a table of that file (or of the named one).
    fn list_root(&self, (name, file): (&str, Option<&str>)) -> Option<(Root, String)> {
        let top = self.open();
        if file.is_none() && self.model.frames[top].vars.iter().any(|(k, _)| k == name) {
            return Some((Root::Frame(top), name.to_string()));
        }
        let shown = match (file, self.files[self.unit].0) {
            (Some(file), _) => crate::program::shown(&format!("{file}/{name}"), None, self.main),
            (None, Some(path)) => format!("{name} of {path}"),
            (None, None) => name.to_string(),
        };
        let table = self.model.tables.iter().position(|(n, _)| *n == shown)?;
        Some((Root::Table(table), shown))
    }

    /// The root a target is spelled from: its name, the file after it when it names one of the
    /// program's files, and the text of both (`people of main.gloss`).
    fn spell<'t>(&self, target: &'t str) -> (&'t str, Option<&'t str>, String) {
        let words = split_top(target);
        let n = words.len();
        let last = words[n - 1];
        let is_file = |f: &str| f == self.main || self.files.iter().any(|(p, _)| *p == Some(f));
        if n >= 2 && is_file(last) {
            (
                words[n - 2],
                Some(last),
                format!("{} of {last}", words[n - 2]),
            )
        } else {
            (last, None, last.to_string())
        }
    }

    /// A set event becomes one `Set` at its path (P6); `old` is the model's (P7).
    fn set(
        &mut self,
        changes: &mut Vec<Change>,
        name: String,
        (item, field, (target, positions)): Path,
        had_from: bool,
        new: Value,
    ) -> Result<(), StepError> {
        // An append has an item and neither a field nor a from (X14).
        let append = item.is_some() && field.is_none() && !had_from;
        let position = |n: i64| {
            usize::try_from(n)
                .map_err(|_| self.error(ErrorKind::NoFit, format!("item {n} is not a position")))
        };
        // The target is read as the statement spelled it, in this event's file (R10): its root
        // is a variable, a table of this file, or `NAME of FILE`.
        let mut found = None;
        let mut path = match &target {
            Some(t) => {
                let (root, file, text) = self.spell(t);
                found = self.list_root((root, file));
                if found.as_ref().is_some_and(|(_, shown)| *shown != name) {
                    let why = "the target does not end in its name".to_string();
                    return Err(self.error(ErrorKind::NoFit, why));
                }
                parse_target(t, &text, positions.as_deref())
                    .map_err(|(kind, why)| self.error(kind, why))?
            }
            None => vec![],
        };
        match (&target, item, field) {
            (Some(_), Some(n), _) if append => path.push(Seg::Item(position(n)?)),
            (Some(_), ..) => {}
            (None, item, field) => {
                if let Some(n) = item {
                    path.push(Seg::Item(position(n)?));
                }
                path.extend(field.map(Seg::Field));
            }
        }
        let root = match found.map(|(root, _)| root).or_else(|| self.resolve(&name)) {
            Some(root) => root,
            None if path.is_empty() => Root::Frame(self.open()),
            None => return Err(self.error(ErrorKind::NoFit, format!("no {name}"))),
        };
        let at = self.canon(Loc { root, name, path });
        let old = if append {
            None
        } else {
            self.model.value(&at).cloned()
        };
        let synced = self.synced(&at, &new);
        let change = Change::Set { at, old, new };
        self.emit(changes, change)?;
        for (at, new) in synced {
            let old = self.model.value(&at).cloned();
            self.emit(changes, Change::Set { at, old, new })?;
        }
        Ok(())
    }

    /// The real place of `at` (R18): a path through a loop variable is the walked list's item at
    /// the current turn, and the list is already canonical, so one step reaches the root.
    fn canon(&self, at: Loc) -> Loc {
        let top = self.open();
        let walking = self.open[top].iter().rev().find(|l| l.var == at.name);
        match (&at.root, walking) {
            (Root::Frame(f), Some(l)) if *f == top => match &l.list {
                Some(list) => {
                    let mut path = list.path.clone();
                    path.push(Seg::Item(l.turn));
                    path.extend(at.path);
                    let (root, name) = (list.root.clone(), list.name.clone());
                    Loc { root, name, path }
                }
                None => at,
            },
            _ => at,
        }
    }

    /// The loop variables, in any frame, that stand for something the canonical change at `at`
    /// touches, with their new values (P8, R18): a variable whose item holds the place changes
    /// at the rest of the path; one whose item lies inside the place takes that part of `new`.
    /// The second kind is reached by checked programs only through the first (the checker
    /// forbids changing a walked list inside its loop); it is kept because P8 binds it.
    fn synced(&self, at: &Loc, new: &Value) -> Vec<(Loc, Value)> {
        let mut out = vec![];
        // Only the loops over this root and name are visited, not every open loop (M11).
        for &(frame, pos) in self.by_list.get(&list_key(at)).into_iter().flatten() {
            let l = &self.open[frame][pos];
            let list = l.list.as_ref().expect("an indexed loop has a list");
            let mut item = list.path.clone();
            item.push(Seg::Item(l.turn));
            let var = |path: &[Seg]| Loc {
                root: Root::Frame(frame),
                name: l.var.clone(),
                path: path.to_vec(),
            };
            if let Some(rest) = at.path.strip_prefix(item.as_slice()) {
                out.push((var(rest), new.clone()));
            } else if let Some(rest) = item.strip_prefix(at.path.as_slice()) {
                let part = rest.iter().try_fold(new, |v, s| super::model::step(v, s));
                out.extend(part.map(|v| (var(&[]), v.clone())));
            }
        }
        out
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
        self.emit(changes, Change::Push(frame))?;
        self.open.push(vec![]);
        Ok(())
    }

    /// Closes the innermost loops of the top frame, while `keep` says no more: each clears its
    /// mark, then forgets its variable where it stands (P8). Loops nest, so an outer one is
    /// never closed before the inner ones.
    fn close(
        &mut self,
        changes: &mut Vec<Change>,
        keep: impl Fn(&OpenLoop) -> bool,
    ) -> Result<(), StepError> {
        let frame = self.open();
        while let Some(l) = self.open[frame].pop_if(|l| !keep(l)) {
            if let Some(at) = &l.list {
                let popped = self.by_list.get_mut(&list_key(at)).and_then(Vec::pop);
                debug_assert_eq!(popped, Some((frame, self.open[frame].len())));
            }
            if let Some(at) = l.list {
                // An enclosing loop over the same list gets its turn back; else no mark (I1).
                let outer = self.open[frame]
                    .iter()
                    .rev()
                    .find(|o| o.list.as_ref() == Some(&at));
                let new = outer.map(|o| o.turn);
                let old = self.model.mark_of(frame, &at);
                self.emit(
                    changes,
                    Change::Marker {
                        frame,
                        at,
                        old,
                        new,
                    },
                )?;
            }
            let vars = &self.model.frames[frame].vars;
            let Some(index) = vars.iter().position(|(k, _)| *k == l.var) else {
                return Err(self.error(ErrorKind::NoFit, format!("no {}", l.var)));
            };
            let old = vars[index].1.clone();
            let forget = Change::Forget {
                frame,
                index,
                name: l.var,
                old,
            };
            self.emit(changes, forget)?;
        }
        Ok(())
    }

    /// One turn of a loop: on the first, the loop opens and its list is located (R17).
    fn turn(
        &mut self,
        changes: &mut Vec<Change>,
        line: u32,
        var: String,
        (turn, positions): (i64, Option<Vec<i64>>),
        value: Value,
    ) -> Result<(), StepError> {
        let frame = self.open();
        let Some(&(last, list)) = self.loops.get(&(self.unit, line)) else {
            return Err(self.error(ErrorKind::NoFit, format!("no loop at line {line}")));
        };
        let turn = usize::try_from(turn)
            .map_err(|_| self.error(ErrorKind::NoFit, format!("turn {turn} is not a number")))?;
        let again = self.open[frame]
            .last()
            .is_some_and(|l| l.var == var && l.first == line);
        let list = match (again, list) {
            (true, _) => self.open[frame].last().and_then(|l| l.list.clone()),
            (false, Some(e)) => self
                .list_loc(e, positions.as_deref())?
                .map(|at| self.canon(at)),
            (false, None) => None,
        };
        let at = Loc {
            root: Root::Frame(frame),
            name: var.clone(),
            path: vec![],
        };
        let old = self.model.value(&at).cloned();
        self.emit(
            changes,
            Change::Set {
                at,
                old,
                new: value,
            },
        )?;
        if let Some(at) = list.clone() {
            let (old, new) = (self.model.mark_of(frame, &at), Some(turn));
            self.emit(
                changes,
                Change::Marker {
                    frame,
                    at,
                    old,
                    new,
                },
            )?;
        }
        let key = list.as_ref().map(list_key);
        let open = &mut self.open[frame];
        match again {
            true => open.last_mut().expect("the loop is open").turn = turn,
            false => {
                open.push(OpenLoop {
                    var,
                    first: line,
                    last,
                    list,
                    turn,
                });
                let at = (frame, open.len() - 1);
                if let Some(key) = key {
                    self.by_list.entry(key).or_default().push(at);
                }
            }
        }
        Ok(())
    }

    /// Where the list of a loop is, when it is a path: only its shape is read from the program,
    /// and each item step takes its number from the event's `positions` (R17).
    fn list_loc(&self, e: &Expr, positions: Option<&[i64]>) -> Result<Option<Loc>, StepError> {
        let Some(((name, file), steps)) = spine(e) else {
            return Ok(None);
        };
        // A root that is not a variable or a table (a feature called by its bare name) is not a
        // place, and the writer gives it no positions: nothing to mark, so nothing to count.
        // It is read in the loop's own file, whatever the event's name for it.
        let Some((root, name)) = self.list_root((&name, file.as_deref())) else {
            return Ok(None);
        };
        let given = positions.unwrap_or(&[]);
        let items = steps.iter().filter(|s| s.is_none()).count();
        if items != given.len() {
            let why = format!(
                "the loop's list has {items} item steps but the event gives {} positions",
                given.len()
            );
            return Err(self.error(ErrorKind::Unreadable, why));
        }
        let mut next = given.iter();
        let mut path = vec![];
        for step in steps {
            path.push(match step {
                Some(field) => Seg::Field(field),
                None => {
                    let p = *next.next().expect("the counts match");
                    let at = usize::try_from(p).ok().filter(|&p| p >= 1);
                    let why = format!("position {p} is below 1");
                    Seg::Item(at.ok_or_else(|| self.error(ErrorKind::NoFit, why))?)
                }
            });
        }
        Ok(Some(Loc { root, name, path }))
    }

    fn leave(
        &mut self,
        changes: &mut Vec<Change>,
        line: u32,
        feature: &str,
    ) -> Result<(), StepError> {
        let top = self.open();
        let running = &self.model.frames[top].feature;
        if top == 0 || running != feature {
            let why = format!("leave of {feature} but {running} is running");
            return Err(self.error(ErrorKind::NoFit, why));
        }
        self.go(changes, line, running.clone(), true)?;
        // Closing every loop clears every mark of the frame (R10), before its `Pop`.
        self.close(changes, |_| false)?;
        debug_assert!(self.model.marks.iter().all(|m| m.frame != top));
        // The frame as the closed loops left it, so undoing the pop gives that back.
        let frame = self.model.frames[top].clone();
        self.emit(changes, Change::Pop(frame))?;
        self.open.pop();
        Ok(())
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
        // A loop of the callee is still open at its leave.
        let program = "feature walk\n  needs xs as list of number\n  for each x in xs\n    show x\n\nfeature start\n  run walk with (list of 4, 5)\n";
        let enter = r#"{"line":7,"event":"enter","feature":"walk","inputs":{"xs":{"list":[{"number":"4"},{"number":"5"}]}}}"#;
        let show = r#"{"line":4,"event":"show","text":"4"}"#;
        let leave = r#"{"line":7,"event":"leave","feature":"walk"}"#;
        let trace = [enter.to_string(), lp(3, "x", 1, "", 4), show.to_string()];
        let t = timeline_in(program, &[&trace.join("\n"), leave].join("\n")).unwrap();
        assert_eq!(replay_to(&t, 3).marks.len(), 1);
        let leaving = &t.steps[3].changes;
        assert!(matches!(leaving[1], Change::Marker { new: None, .. }));
        assert!(matches!(leaving[3], Change::Pop(_)));
        assert!(replay_to(&t, 4).marks.is_empty());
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
    fn a_fail_sets_the_failure_and_its_caption_is_the_exact_message() {
        let fail = r#"{"line":8,"event":"fail","failure":4,"message":" no "}"#;
        let t = tables(&[fail]).unwrap();
        let failure = Failure {
            failure: 4,
            message: " no ".to_string(),
        };
        assert_eq!(replay_to(&t, 1).fail, Some(failure));
        assert_eq!(t.steps[0].caption, " no ");
    }

    #[test]
    fn a_show_caption_is_the_exact_text_with_its_edge_spaces() {
        let show = r#"{"line":8,"event":"show","text":"  total \n"}"#;
        let t = tables(&[show]).unwrap();
        assert_eq!(t.steps[0].caption, "  total \n");
        assert_eq!(replay_to(&t, 1).output[0].text, "  total \n");
    }

    fn set(name: &str, extra: &str, to: &str) -> String {
        format!(r#"{{"line":7,"event":"set","name":"{name}"{extra},"to":{{{to}}}}}"#)
    }

    fn n(v: &str) -> String {
        format!(r#""number":"{v}""#)
    }

    fn num_list(items: &[&str]) -> String {
        let items: Vec<String> = items.iter().map(|i| format!("{{{}}}", n(i))).collect();
        format!(r#""list":[{}]"#, items.join(","))
    }

    fn vars(t: &Timeline, p: usize) -> Vec<(String, Value)> {
        replay_to(t, p).frames[0].vars.clone()
    }

    fn numbers(items: &[&str]) -> Value {
        Value::List(items.iter().map(|i| Value::Number(i.to_string())).collect())
    }

    #[test]
    fn a_first_set_creates_the_variable_in_order() {
        let (a, b) = (set("a", "", &n("1")), set("b", "", &n("2")));
        let t = timeline(&[&a, &b, &set("a", "", &n("3"))]).unwrap();
        let names = |p| -> Vec<String> { vars(&t, p).into_iter().map(|v| v.0).collect() };
        let ab = ["a", "b"].map(String::from).to_vec();
        assert_eq!((names(0), names(1)), (vec![], vec!["a".to_string()]));
        assert_eq!((names(2), names(3)), (ab.clone(), ab));
        assert_eq!(vars(&t, 3)[0].1, Value::Number("3".into()));
        assert_eq!(t.steps[0].caption, "line 7: a is 1");
    }

    #[test]
    fn a_field_set_changes_only_the_field() {
        let rec = |x: &str, y: &str| {
            format!(
                r#""record":"P","fields":{{"x":{{{}}},"y":{{{}}}}}"#,
                n(x),
                n(y)
            )
        };
        let from = format!(r#","field":"x","from":{{{}}}"#, n("1"));
        let t = timeline(&[&set("p", "", &rec("1", "2")), &set("p", &from, &n("5"))]).unwrap();
        assert_eq!(vars(&t, 2)[0].1.clone(), {
            let Value::Record { name, .. } = &vars(&t, 1)[0].1 else {
                panic!("not a record")
            };
            let f = |k: &str, v: &str| (k.to_string(), Value::Number(v.to_string()));
            Value::Record {
                name: name.clone(),
                fields: vec![f("x", "5"), f("y", "2")],
            }
        });
    }

    #[test]
    fn an_item_set_with_a_field_is_field_of_item() {
        let rec = |x: &str| format!(r#"{{"record":"P","fields":{{"x":{{{}}}}}}}"#, n(x));
        let list = format!(r#""list":[{},{}]"#, rec("1"), rec("2"));
        let extra = format!(r#","item":2,"field":"x","from":{{{}}}"#, n("2"));
        let t = timeline(&[&set("l", "", &list), &set("l", &extra, &n("7"))]).unwrap();
        let Change::Set { at, .. } = &t.steps[1].changes[1] else {
            panic!("not a set")
        };
        assert_eq!(at.path, vec![Seg::Item(2), Seg::Field("x".to_string())]);
    }

    #[test]
    fn a_target_path_is_read_outermost_first() {
        let program = include_str!("../../tests/trace_cases/nested_grid.gloss");
        let trace = include_str!("../../tests/trace_cases/nested_grid.trace");
        let t = timeline_in(program, trace).unwrap();
        let Change::Set { at, old, .. } = &t.steps[1].changes[1] else {
            panic!("not a set")
        };
        assert_eq!(at.path, vec![Seg::Item(1), Seg::Item(2)]);
        assert_eq!(old, &Some(Value::Number("2".into())));
        let Value::List(grid) = &vars(&t, 3)[0].1 else {
            panic!("not a list")
        };
        assert_eq!(grid[0], numbers(&["1", "9", "3"]));
        assert_eq!(grid[1], numbers(&["4", "5", "6", "7"]));
        let shape = |t: &str, p: &[i64]| parse_target(t, "g", Some(p));
        assert_eq!(shape("item 2 of item 1 of g", &[1, 2]).unwrap().len(), 2);
        let (kind, why) = parse_target("item 1 of rows", "grid", Some(&[1])).unwrap_err();
        assert_eq!(
            (kind, why.as_str()),
            (ErrorKind::NoFit, "the target does not end in its name")
        );
        assert_eq!(
            shape("x of item i of g", &[3]),
            Ok(vec![Seg::Item(3), Seg::Field("x".to_string())])
        );
        assert_eq!(split_top("item (a of b) of g"), ["item (a of b)", "g"]);
        assert_eq!(
            split_top(r#"item (find "a) of" in xs) of g"#),
            [r#"item (find "a) of" in xs)"#, "g"]
        );
        let escaped = r#"item (find "say ""hi) of"" x" in xs) of g"#;
        assert_eq!(split_top(escaped).len(), 2);
        assert_eq!(shape("item 1 of g", &[0]).unwrap_err().0, ErrorKind::NoFit);
        assert_eq!(shape("item 1 of g", &[-2]).unwrap_err().0, ErrorKind::NoFit);
    }

    const POSITIONS_PROGRAM: &str = include_str!("../../tests/trace_cases/nested_positions.gloss");

    #[test]
    fn positions_name_the_items_whatever_the_target_text_says() {
        let grid = |rows: &[&[&str]]| {
            let rows: Vec<String> = rows
                .iter()
                .map(|r| format!("{{{}}}", num_list(r)))
                .collect();
            format!(r#""list":[{}]"#, rows.join(","))
        };
        let g = set("grid", "", &grid(&[&["1", "2", "3"], &["4", "5", "6"]]));
        let name =
            r#","target":"item i of item 1 of grid","positions":[1,3],"from":{"number":"3"}"#;
        let paren = r#","target":"item (count of xs) of item 2 of grid","positions":[2,2],"from":{"number":"5"}"#;
        let t = timeline_in(
            POSITIONS_PROGRAM,
            &[g, set("grid", name, &n("9")), set("grid", paren, &n("8"))].join("\n"),
        )
        .unwrap();
        let Value::List(rows) = &vars(&t, 3)[0].1 else {
            panic!("not a list")
        };
        assert_eq!(
            (&rows[0], &rows[1]),
            (&numbers(&["1", "2", "9"]), &numbers(&["4", "8", "6"]))
        );
        // An append into a nested list: the last position is the new count.
        let app = r#","target":"item k of grid","positions":[2],"item":4"#;
        let t = timeline_in(
            POSITIONS_PROGRAM,
            &[
                set("grid", "", &grid(&[&["1"], &["4", "5", "6"]])),
                set("grid", app, &n("7")),
            ]
            .join("\n"),
        )
        .unwrap();
        let Change::Set { at, old, .. } = &t.steps[1].changes[1] else {
            panic!("not a set")
        };
        assert_eq!(
            (at.path.clone(), old.clone()),
            (vec![Seg::Item(2), Seg::Item(4)], None)
        );
    }

    #[test]
    fn a_target_without_its_positions_is_unreadable() {
        let g = set("grid", "", &num_list(&["1", "2"]));
        let missing = set(
            "grid",
            r#","target":"item i of grid","from":{"number":"1"}"#,
            &n("3"),
        );
        let why = fails_in(
            PROGRAM,
            &[g.clone(), missing].join("\n"),
            2,
            ErrorKind::Unreadable,
        );
        assert!(
            why.contains("1 item steps") && why.contains("0 positions"),
            "{why}"
        );
        let many = r#","target":"item i of grid","positions":[1,2],"from":{"number":"1"}"#;
        let why = fails_in(
            PROGRAM,
            &[g.clone(), set("grid", many, &n("3"))].join("\n"),
            2,
            ErrorKind::Unreadable,
        );
        assert!(why.contains("2 positions"), "{why}");
        let low = r#","target":"item i of grid","positions":[0],"from":{"number":"1"}"#;
        fails_in(
            PROGRAM,
            &[g, set("grid", low, &n("3"))].join("\n"),
            2,
            ErrorKind::NoFit,
        );
    }

    #[test]
    fn the_nested_positions_case_steps_end_to_end() {
        let trace = include_str!("../../tests/trace_cases/nested_positions.trace");
        let t = timeline_in(POSITIONS_PROGRAM, trace).unwrap();
        let end = replay_to(&t, t.steps.len());
        let var = |k: &str| {
            end.frames[0]
                .vars
                .iter()
                .find(|v| v.0 == k)
                .unwrap()
                .1
                .clone()
        };
        let Value::List(grid) = var("grid") else {
            panic!("not a list")
        };
        assert_eq!(
            (&grid[0], &grid[1]),
            (&numbers(&["1", "8", "3"]), &numbers(&["4", "5", "9"]))
        );
        let Value::List(cube) = var("cube") else {
            panic!("not a list")
        };
        let Value::List(second) = &cube[1] else {
            panic!("not a list")
        };
        assert_eq!(second[0], numbers(&["2", "7"]));
        assert_eq!(second[1], numbers(&["3", "6"]));
    }

    #[test]
    fn an_append_pushes_and_its_undo_pops() {
        let item = |n: u32| format!(r#","item":{n}"#);
        let t = timeline(&[
            &set("l", "", &num_list(&["1"])),
            &set("l", &item(2), &n("2")),
        ])
        .unwrap();
        assert_eq!(vars(&t, 2)[0].1, numbers(&["1", "2"]));
        assert_eq!(vars(&t, 1)[0].1, numbers(&["1"]));
        assert!(matches!(
            &t.steps[1].changes[1],
            Change::Set { old: None, .. }
        ));
        let nested = [
            set("g", "", &format!(r#""list":[{{{}}}]"#, num_list(&["1"]))),
            set(
                "g",
                r#","target":"item 1 of g","positions":[1],"item":2"#,
                &n("2"),
            ),
        ];
        let t = timeline(&[&nested[0], &nested[1]]).unwrap();
        let Value::List(g) = &vars(&t, 2)[0].1 else {
            panic!("not a list")
        };
        assert_eq!(g[0], numbers(&["1", "2"]));
        let row = set(
            "rows",
            &item(1),
            r#""record":"Expense","fields":{"name":{"text":"Tea"}}"#,
        );
        let t = tables(&[&row]).unwrap();
        assert_eq!(
            replay_to(&t, 1).tables[0].1,
            Value::List(vec![Value::Record {
                name: "Expense".into(),
                fields: vec![("name".into(), text("Tea"))],
            }])
        );
    }

    #[test]
    fn an_item_set_with_a_from_is_a_replace_not_an_append() {
        let from = |n2: &str| format!(r#","item":1,"from":{{{}}}"#, n(n2));
        let t = timeline(&[
            &set("l", "", &num_list(&["1"])),
            &set("l", &from("1"), &n("8")),
        ])
        .unwrap();
        assert_eq!(vars(&t, 2)[0].1, numbers(&["8"]));
        assert!(matches!(&t.steps[1].changes[1],
            Change::Set { old: Some(old), .. } if *old == Value::Number("1".into())));
        let both = r#","target":"item 1 of g","positions":[1],"item":1,"from":{"number":"1"}"#;
        let g = set("g", "", &format!(r#""list":[{{{}}}]"#, num_list(&["1"])));
        let t = timeline(&[&g, &set("g", both, &n("4"))]).unwrap();
        let Change::Set { at, .. } = &t.steps[1].changes[1] else {
            panic!("not a set")
        };
        assert_eq!(at.path, vec![Seg::Item(1)]);
    }

    #[test]
    fn a_set_in_a_callee_changes_the_callee_frame_only() {
        let t = timeline(&[
            &set("n", "", &n("1")),
            ENTER,
            &set("n", r#","from":{"number":"21"}"#, &n("5")),
        ])
        .unwrap();
        let end = replay_to(&t, 3);
        let n = |f: usize| end.frames[f].vars[0].1.clone();
        assert_eq!((n(0), n(1)), (numbers_of("1"), numbers_of("5")));
    }

    fn numbers_of(v: &str) -> Value {
        Value::Number(v.to_string())
    }

    #[test]
    fn a_populated_table_is_set_by_item_and_by_field() {
        let row = |name: &str| {
            format!(r#"{{"record":"Expense","fields":{{"name":{{"text":"{name}"}}}}}}"#)
        };
        let rows = format!(r#","values":{{"list":[{},{}]}}"#, row("Tea"), row("Jam"));
        let replace = set(
            "rows",
            r#","item":2,"from":{"text":"stale"}"#,
            &row("Cake")[1..row("Cake").len() - 1],
        );
        let field = set(
            "rows",
            r#","item":1,"field":"name","from":{"text":"stale"}"#,
            r#""text":"Milk""#,
        );
        let t = tables(&[&file(7, "rows", "load", &rows), &replace, &field]).unwrap();
        let jam = Value::Record {
            name: "Expense".into(),
            fields: vec![("name".into(), text("Jam"))],
        };
        let old_jam = jam.clone();
        let tea = Value::Record {
            name: "Expense".into(),
            fields: vec![("name".into(), text("Tea"))],
        };
        let Change::Set { at, old, .. } = &t.steps[1].changes[1] else {
            panic!("not a set")
        };
        assert_eq!((&at.root, old), (&Root::Table(0), &Some(jam)));
        let Change::Set { at, old, .. } = &t.steps[2].changes[1] else {
            panic!("not a set")
        };
        assert_eq!(at.path, vec![Seg::Item(1), Seg::Field("name".into())]);
        assert_eq!(old, &Some(text("Tea")));
        let expense = |name: &str| Value::Record {
            name: "Expense".into(),
            fields: vec![("name".into(), text(name))],
        };
        let rows = |p: usize| replay_to(&t, p).tables[0].1.clone();
        assert_eq!(rows(2), Value::List(vec![expense("Tea"), expense("Cake")]));
        assert_eq!(rows(3), Value::List(vec![expense("Milk"), expense("Cake")]));
        // Undo is covered by `timeline_in`; the load step ends with both rows.
        assert_eq!(
            replay_to(&t, 1).tables[0].1,
            Value::List(vec![tea, old_jam])
        );
    }

    #[test]
    fn a_set_through_a_missing_item_is_nofit() {
        let trace = format!(
            "{}\n{}",
            set("grid", "", &num_list(&["1", "2"])),
            set("grid", r#","item":5,"from":{"number":"1"}"#, &n("3"))
        );
        let why = fails_in(PROGRAM, &trace, 2, ErrorKind::NoFit);
        assert_eq!(why, "no item 5 of grid");
        let target = r#","target":"item 5 of grid","positions":[5],"from":{"number":"1"}"#;
        let trace = format!(
            "{}\n{}",
            set("grid", "", &num_list(&["1"])),
            set("grid", target, &n("3"))
        );
        fails_in(PROGRAM, &trace, 2, ErrorKind::NoFit);
        let bad = set(
            "grid",
            r#","target":"item 1 of other","positions":[1]"#,
            &n("3"),
        );
        fails_in(PROGRAM, &bad, 1, ErrorKind::NoFit);
    }

    #[test]
    fn a_set_of_an_unknown_name_with_a_path_is_nofit() {
        let why = fails_in(
            PROGRAM,
            &set("ghost", r#","item":1"#, &n("1")),
            1,
            ErrorKind::NoFit,
        );
        assert_eq!(why, "no ghost");
        fails_in(
            PROGRAM,
            &set("ghost", r#","field":"x","from":{"number":"1"}"#, &n("1")),
            1,
            ErrorKind::NoFit,
        );
    }

    #[test]
    fn the_old_value_is_the_models_not_the_events() {
        let stale = format!(r#","from":{{{}}}"#, n("99"));
        let t = timeline(&[&set("a", "", &n("1")), &set("a", &stale, &n("2"))]).unwrap();
        assert!(matches!(&t.steps[1].changes[1],
            Change::Set { old: Some(old), .. } if *old == Value::Number("1".into())));
    }

    #[test]
    fn a_loop_event_on_a_line_with_no_loop_is_nofit() {
        let looped = r#"{"line":8,"event":"loop","name":"x","turn":1,"value":{"number":"1"}}"#;
        fails_in(TABLES, looped, 1, ErrorKind::NoFit);
    }

    #[test]
    fn a_trailing_newline_is_no_line_and_a_blank_line_is_unreadable() {
        let trace = format!("{SHOW}\n{SHOW}\n");
        assert_eq!(timeline_str(&trace).unwrap().steps.len(), 2);
        fails(&format!("{SHOW}\n\n{SHOW}"), 2, ErrorKind::Unreadable);
    }

    const LOOP_LIST: &str = include_str!("../../tests/trace_cases/loop_list.gloss");

    fn lp(line: u32, var: &str, turn: u32, positions: &str, to: i64) -> String {
        format!(
            r#"{{"line":{line},"event":"loop","name":"{var}","turn":{turn}{positions},"value":{{"number":"{to}"}}}}"#
        )
    }

    fn prices() -> String {
        let to = num_list(&["150", "20"]);
        format!(r#"{{"line":2,"event":"set","name":"prices","to":{{{to}}}}}"#)
    }

    fn mark(frame: usize, name: &str, path: Vec<Seg>, item: usize) -> Mark {
        let root = Root::Frame(frame);
        let at = Loc {
            root,
            name: name.to_string(),
            path,
        };
        Mark { frame, at, item }
    }

    #[test]
    fn a_loop_sets_its_variable_and_marks_the_turn() {
        let trace = [prices(), lp(3, "price", 1, "", 150)];
        let t = timeline_in(LOOP_LIST, &trace.join("\n")).unwrap();
        let m = replay_to(&t, 2);
        let price = ("price".to_string(), Value::Number("150".to_string()));
        assert_eq!(m.frames[0].vars[1], price);
        assert_eq!(m.marks, vec![mark(0, "prices", vec![], 1)]);
        assert_eq!(t.steps[1].changes.len(), 3);
        assert_eq!(t.steps[1].caption, "line 3: price is 150");
    }

    fn var_names(t: &Timeline, p: usize) -> Vec<String> {
        vars(t, p).into_iter().map(|v| v.0).collect()
    }

    #[test]
    fn a_range_loop_has_no_mark() {
        let program = include_str!("../../tests/trace_cases/loop_range.gloss");
        let trace = include_str!("../../tests/trace_cases/loop_range.trace");
        let t = timeline_in(program, trace.trim_end()).unwrap();
        assert!((0..=t.steps.len()).all(|p| replay_to(&t, p).marks.is_empty()));
        assert_eq!(var_names(&t, 2), ["i"]);
    }

    #[test]
    fn a_walked_call_result_has_no_mark() {
        let program = "feature nums\n  give list of 1, 2\n\nfeature start\n  for each n in nums\n    show n\n";
        let result = num_list(&["1", "2"]);
        let trace = [
            r#"{"line":5,"event":"enter","feature":"nums","inputs":{}}"#.to_string(),
            format!(r#"{{"line":5,"event":"leave","feature":"nums","result":{{{result}}}}}"#),
            lp(5, "n", 1, "", 1),
        ];
        let t = timeline_in(program, &trace.join("\n")).unwrap();
        assert_eq!(var_names(&t, 3), ["n"]);
        assert!(replay_to(&t, 3).marks.is_empty());
    }

    const POSITIONS: &str = include_str!("../../tests/trace_cases/loop_positions.gloss");

    #[test]
    fn a_list_path_with_missing_or_extra_positions_is_unreadable() {
        let sets = [
            r#"{"line":2,"event":"set","name":"grid","to":{"list":[{"list":[{"number":"1"}]}]}}"#,
            r#"{"line":3,"event":"set","name":"xs","to":{"list":[{"number":"1"}]}}"#,
            r#"{"line":4,"event":"set","name":"i","to":{"number":"1"}}"#,
        ];
        for positions in ["", r#","positions":[1,1]"#] {
            let trace = [&sets.join("\n"), &lp(5, "x", 1, positions, 1)];
            let e = timeline_in(POSITIONS, &format!("{}\n{}", trace[0], trace[1])).unwrap_err();
            assert_eq!((e.line, e.kind), (4, ErrorKind::Unreadable), "{}", e.why);
        }
    }

    const ENDS: &str = "feature start\n  set prices to list of 150, 20\n  for each price in prices\n    set total to price\n  show \"done\"\n";

    fn put(line: u32, name: &str, to: i64) -> String {
        format!(r#"{{"line":{line},"event":"set","name":"{name}","to":{{"number":"{to}"}}}}"#)
    }

    fn ends_trace() -> Vec<String> {
        let (total, show) = (
            put(4, "total", 150),
            r#"{"line":5,"event":"show","text":"done"}"#,
        );
        vec![
            prices(),
            lp(3, "price", 1, "", 150),
            total,
            lp(3, "price", 2, "", 20),
            put(4, "total", 20),
            show.to_string(),
        ]
    }

    #[test]
    fn the_mark_moves_each_turn_and_is_cleared_at_the_loop_end() {
        let t = timeline_in(ENDS, &ends_trace().join("\n")).unwrap();
        let item = |p: usize| {
            replay_to(&t, p)
                .marks
                .iter()
                .map(|m| m.item)
                .collect::<Vec<_>>()
        };
        assert_eq!((item(2), item(4), item(6)), (vec![1], vec![2], vec![]));
        let Change::Marker { old, new, .. } = &t.steps[3].changes[2] else {
            panic!("no marker")
        };
        assert_eq!((*old, *new), (Some(1), Some(2)));
    }

    fn positions_timeline() -> Timeline {
        let trace = include_str!("../../tests/trace_cases/loop_positions.trace");
        timeline_in(POSITIONS, trace.trim_end()).unwrap()
    }

    #[test]
    fn a_loop_over_item_i_of_a_grid_marks_that_row() {
        let t = positions_timeline();
        // `i` is 2 when the loop starts, so the row is item 2; the list's own text says item i.
        let row = |n| vec![Seg::Item(n)];
        assert_eq!(replay_to(&t, 4).marks, vec![mark(0, "grid", row(2), 1)]);
        let both = vec![mark(0, "grid", row(1), 1), mark(0, "grid", row(2), 1)];
        assert_eq!(replay_to(&t, 6).marks, both);
    }

    #[test]
    fn the_loop_variable_is_forgotten_at_the_loop_end_keeping_its_place() {
        let t = timeline_in(ENDS, &ends_trace().join("\n")).unwrap();
        let (a, b) = (var_names(&t, 5), var_names(&t, 6));
        assert_eq!(a, ["prices", "price", "total"]);
        assert_eq!(b, ["prices", "total"]);
        // The clear and the forget come before the show's own changes.
        let kinds: Vec<&Change> = t.steps[5].changes.iter().take(3).collect();
        assert!(matches!(kinds[0], Change::Marker { new: None, .. }));
        assert!(matches!(kinds[1], Change::Forget { index: 1, .. }));
        assert!(matches!(kinds[2], Change::Line { .. }));
    }

    #[test]
    fn a_nested_loop_clears_the_inner_mark_each_outer_turn() {
        let t = positions_timeline();
        let items =
            |p: usize| -> Vec<usize> { replay_to(&t, p).marks.iter().map(|m| m.item).collect() };
        assert_eq!(
            (items(9), items(10), items(12)),
            (vec![2, 1], vec![2], vec![1, 2])
        );
        assert_eq!(var_names(&t, 10), ["grid", "xs", "i", "x"]);
        assert!(matches!(
            t.steps[9].changes[0],
            Change::Marker { new: None, .. }
        ));
        assert!(matches!(t.steps[9].changes[1], Change::Forget { .. }));
    }

    #[test]
    fn a_call_inside_a_loop_keeps_the_mark() {
        let program = "feature one\n  show \"hi\"\n  give 1\n\nfeature start\n  set xs to list of 7, 8\n  for each x in xs\n    set y to one\n";
        let xs = num_list(&["7", "8"]);
        let trace = [
            format!(r#"{{"line":6,"event":"set","name":"xs","to":{{{xs}}}}}"#),
            lp(7, "x", 1, "", 7),
            r#"{"line":8,"event":"enter","feature":"one","inputs":{}}"#.to_string(),
            r#"{"line":2,"event":"show","text":"hi"}"#.to_string(),
            r#"{"line":8,"event":"leave","feature":"one","result":{"number":"1"}}"#.to_string(),
            put(8, "y", 1),
            lp(7, "x", 2, "", 8),
        ];
        let t = timeline_in(program, &trace.join("\n")).unwrap();
        for p in [3, 4, 5, 6, 7] {
            let m = replay_to(&t, p);
            assert_eq!(m.marks.len(), 1, "after step {p}");
            assert!(m.frames[0].vars.iter().any(|(k, _)| k == "x"));
        }
        assert!(
            t.steps[3]
                .changes
                .iter()
                .all(|c| !matches!(c, Change::Marker { .. }))
        );
    }

    #[test]
    fn a_leave_closes_open_loops_before_it_pops() {
        let program = "feature walk\n  needs xs as list of number\n  for each x in xs\n    show x\n\nfeature start\n  run walk with (list of 4, 5)\n";
        let xs = num_list(&["4", "5"]);
        let enter =
            format!(r#"{{"line":7,"event":"enter","feature":"walk","inputs":{{"xs":{{{xs}}}}}}}"#);
        let show = |x: i64| format!(r#"{{"line":4,"event":"show","text":"{x}"}}"#);
        let trace = [
            enter,
            lp(3, "x", 1, "", 4),
            show(4),
            lp(3, "x", 2, "", 5),
            show(5),
            r#"{"line":7,"event":"leave","feature":"walk"}"#.to_string(),
        ];
        let t = timeline_in(program, &trace.join("\n")).unwrap();
        // The leave is the last step; its loop was still open.
        assert_eq!(replay_to(&t, 5).marks, vec![mark(1, "xs", vec![], 2)]);
        let changes = &t.steps[5].changes;
        assert!(matches!(changes[1], Change::Marker { new: None, .. }));
        assert!(matches!(changes[2], Change::Forget { frame: 1, .. }));
        assert!(matches!(changes[3], Change::Pop(_)));
        assert!(replay_to(&t, 6).marks.is_empty());
        // Undoing the leave brings the mark and the variable back.
        let mut m = replay_to(&t, 6);
        changes.iter().rev().for_each(|c| m.undo(c).unwrap());
        assert_eq!(m, replay_to(&t, 5));
        assert_eq!(m.marks.len(), 1);
    }

    fn show_at(line: u32, text: &str) -> String {
        format!(r#"{{"line":{line},"event":"show","text":"{text}"}}"#)
    }

    #[test]
    fn two_loops_over_one_list_share_a_mark_and_the_inner_close_gives_the_turn_back() {
        let program = "feature start\n  set xs to list of 1, 2\n  for each a in xs\n    for each b in xs\n      show b\n    show a\n  show \"done\"\n";
        let xs = num_list(&["1", "2"]);
        let mut trace = vec![format!(
            r#"{{"line":2,"event":"set","name":"xs","to":{{{xs}}}}}"#
        )];
        for a in 1..=2 {
            trace.push(lp(3, "a", a, "", a as i64));
            for b in 1..=2 {
                trace.push(lp(4, "b", b, "", b as i64));
                trace.push(show_at(5, "b"));
            }
            trace.push(show_at(6, "a"));
        }
        trace.push(show_at(7, "done"));
        // Every undo goes through `timeline_in`'s reversibility check.
        let t = timeline_in(program, &trace.join("\n")).unwrap();
        let item = |p: usize| {
            replay_to(&t, p)
                .marks
                .iter()
                .map(|m| m.item)
                .collect::<Vec<_>>()
        };
        // The inner loop moves the one mark; after it closes, the outer turn is back (I1).
        assert_eq!((item(2), item(3), item(5)), (vec![1], vec![1], vec![2]));
        assert_eq!((item(6), item(7)), (vec![2], vec![1]));
        assert_eq!((item(8), item(9), item(13)), (vec![2], vec![1], vec![2]));
        assert_eq!(item(14), Vec::<usize>::new());
        let Change::Marker { old, new, .. } = &t.steps[6].changes[0] else {
            panic!("no marker")
        };
        assert_eq!((*old, *new), (Some(2), Some(1)));
    }

    #[test]
    fn a_loop_stays_open_through_the_last_line_of_its_if_otherwise_and_repeat_while_bodies() {
        let branches = "feature start\n  set n to 1\n  for each i from 1 to 2\n    if n is 1\n      set n to 2\n    otherwise\n      set n to 3\n";
        let waiting = "feature start\n  set n to 0\n  for each i from 1 to 2\n    repeat while n is less than 2\n      add 1 to n\n";
        for (program, last, name) in [(branches, 7, "otherwise"), (waiting, 5, "while")] {
            let trace = [put(2, "n", 1), lp(3, "i", 1, "", 1), put(last, "n", 3)];
            let t = timeline_in(program, &trace.join("\n")).unwrap();
            assert_eq!(var_names(&t, 3), ["n", "i"], "{name}");
        }
    }

    #[test]
    fn two_loops_in_a_row_with_one_variable_name_are_two_loops() {
        let program = "feature start\n  set xs to list of 1, 2\n  for each x in xs\n    show x\n  for each x in xs\n    show x\n";
        let xs = num_list(&["1", "2"]);
        let trace = [
            format!(r#"{{"line":2,"event":"set","name":"xs","to":{{{xs}}}}}"#),
            lp(3, "x", 1, "", 1),
            show_at(4, "1"),
            lp(3, "x", 2, "", 2),
            show_at(4, "2"),
            lp(5, "x", 1, "", 1),
            show_at(6, "1"),
        ];
        let t = timeline_in(program, &trace.join("\n")).unwrap();
        // The first loop closed when line 5 came: its mark clears and `x` goes, then the
        // second loop opens its own.
        let first = &t.steps[5].changes;
        assert!(matches!(first[0], Change::Marker { new: None, .. }));
        assert!(matches!(first[1], Change::Forget { .. }));
        assert_eq!(var_names(&t, 6), ["xs", "x"]);
        assert_eq!(replay_to(&t, 6).marks, vec![mark(0, "xs", vec![], 1)]);
    }

    #[test]
    fn a_loop_in_a_recursive_call_has_its_own_frame_state() {
        let program = "feature walk\n  needs xs as list of number, d as number\n  for each x in xs\n    if d is 0\n      run walk with xs, 1\n\nfeature start\n  run walk with (list of 4, 5), 0\n";
        let xs = num_list(&["4", "5"]);
        let enter = |line: u32, d: i64| {
            format!(
                r#"{{"line":{line},"event":"enter","feature":"walk","inputs":{{"xs":{{{xs}}},"d":{{"number":"{d}"}}}}}}"#
            )
        };
        let check = |d: i64, result: &str| {
            format!(
                r#"{{"line":4,"event":"check","condition":"d is 0","values":{{"d":{{"number":"{d}"}}}},"result":"{result}"}}"#
            )
        };
        let leave = |line: u32| format!(r#"{{"line":{line},"event":"leave","feature":"walk"}}"#);
        let trace = [
            enter(8, 0),
            lp(3, "x", 1, "", 4),
            check(0, "yes"),
            enter(5, 1),
            lp(3, "x", 1, "", 4),
            check(1, "no"),
            lp(3, "x", 2, "", 5),
            check(1, "no"),
            leave(5),
            lp(3, "x", 2, "", 5),
            check(0, "no"),
            leave(8),
        ];
        let t = timeline_in(program, &trace.join("\n")).unwrap();
        let both = |p: usize| {
            replay_to(&t, p)
                .marks
                .iter()
                .map(|m| (m.frame, m.item))
                .collect::<Vec<_>>()
        };
        assert_eq!(both(5), [(1, 1), (2, 1)]);
        assert_eq!(both(7), [(1, 1), (2, 2)]);
        // The inner call returns: its loop closes with it and the outer one is untouched.
        assert_eq!(both(9), [(1, 1)]);
        assert_eq!(both(10), [(1, 2)]);
        assert_eq!(both(12), []);
    }

    fn at(name: &str, path: Vec<Seg>) -> Loc {
        let name = name.to_string();
        Loc {
            root: Root::Frame(0),
            name,
            path,
        }
    }

    fn int(n: i64) -> Option<Value> {
        Some(Value::Number(n.to_string()))
    }

    #[test]
    fn a_set_through_the_loop_variable_changes_the_walked_item_too() {
        let program = include_str!("../../tests/trace_cases/set_field_in_loop.gloss");
        let trace = include_str!("../../tests/trace_cases/set_field_in_loop.trace");
        let t = timeline_in(program, trace.trim_end()).unwrap();
        let amount = |p: usize, n: usize| {
            let path = vec![Seg::Item(n), Seg::Field("amount".to_string())];
            replay_to(&t, p).value(&at("expenses", path)).cloned()
        };
        // Turn 1 sets 12 through `e`: the list's item 1 changes on the same step.
        assert_eq!((amount(3, 1), amount(3, 2)), (int(12), int(3)));
        assert_eq!((amount(5, 1), amount(5, 2)), (int(12), int(12)));
        let [_, _, Change::Set { old, .. }] = &t.steps[2].changes[..] else {
            panic!("not line, set, set")
        };
        assert_eq!(*old, int(10));
    }

    // The language forbids changing a walked list inside its loop, so the next two traces are
    // written by hand: the builder only follows what the events say.
    #[test]
    fn a_change_of_the_walked_item_by_position_changes_the_loop_variable() {
        let program = include_str!("../../tests/trace_cases/set_field_in_loop.gloss");
        let real = include_str!("../../tests/trace_cases/set_field_in_loop.trace");
        let by = |n: i64, from: i64, to: i64| {
            format!(
                r#"{{"line":8,"event":"set","name":"expenses","item":{n},"field":"amount","from":{{"number":"{from}"}},"to":{{"number":"{to}"}}}}"#
            )
        };
        let mut trace: Vec<String> = real.lines().take(2).map(String::from).collect();
        trace.extend([by(1, 10, 12), by(2, 3, 5)]);
        let t = timeline_in(program, &trace.join("\n")).unwrap();
        let amount = |p: usize| {
            let path = vec![Seg::Field("amount".to_string())];
            replay_to(&t, p).value(&at("e", path)).cloned()
        };
        assert_eq!(
            (amount(2), amount(3), amount(4)),
            (int(10), int(12), int(12))
        );
        // Item 2 is not the walked one: one set, and the variable is not touched.
        assert_eq!((t.steps[2].changes.len(), t.steps[3].changes.len()), (3, 2));
    }

    #[test]
    fn a_change_inside_the_walked_item_of_a_nested_list_changes_the_loop_variable() {
        let sets = [
            r#"{"line":2,"event":"set","name":"grid","to":{"list":[{"list":[{"number":"1"},{"number":"2"}]},{"list":[{"number":"3"},{"number":"4"}]}]}}"#,
            r#"{"line":3,"event":"set","name":"xs","to":{"list":[{"number":"1"}]}}"#,
        ];
        // The loop walks item i of grid with i at 2, so its list is item 2 of grid.
        let cell = r#"{"line":6,"event":"set","name":"grid","target":"item k of item i of grid","positions":[2,1],"from":{"number":"3"},"to":{"number":"9"}}"#;
        let trace = [
            sets[0].to_string(),
            sets[1].to_string(),
            put(4, "i", 2),
            lp(5, "x", 1, r#","positions":[2]"#, 3),
            cell.to_string(),
        ];
        let t = timeline_in(POSITIONS, &trace.join("\n")).unwrap();
        // Turn 1 walks item 1 of item 2, so that cell is the loop variable.
        assert_eq!(replay_to(&t, 4).value(&at("x", vec![])).cloned(), int(3));
        assert_eq!(replay_to(&t, 5).value(&at("x", vec![])).cloned(), int(9));
        let path = vec![Seg::Item(2), Seg::Item(1)];
        assert_eq!(replay_to(&t, 5).value(&at("grid", path)).cloned(), int(9));
        assert_eq!(t.steps[4].changes.len(), 3);
    }

    const GRID: &str = "feature start\n  set grid to list of (list of 1, 2), (list of 3, 4)\n  for each row in grid\n    for each cell in row\n      show cell\n";
    const GRID_SET: &str = r#"{"line":2,"event":"set","name":"grid","to":{"list":[{"list":[{"number":"1"},{"number":"2"}]},{"list":[{"number":"3"},{"number":"4"}]}]}}"#;

    fn row_loop(turn: u32, a: i64, b: i64) -> String {
        let value = format!(r#"{{"list":[{{"number":"{a}"}},{{"number":"{b}"}}]}}"#);
        format!(r#"{{"line":3,"event":"loop","name":"row","turn":{turn},"value":{value}}}"#)
    }

    fn change(line: u32, name: &str, extra: &str, to: i64) -> String {
        format!(
            r#"{{"line":{line},"event":"set","name":"{name}"{extra},"to":{{"number":"{to}"}}}}"#
        )
    }

    #[test]
    fn a_set_through_cell_in_row_in_grid_changes_all_three() {
        // The language cannot set a loop variable, so this event is written by hand.
        let trace = [
            GRID_SET.to_string(),
            row_loop(1, 1, 2),
            lp(4, "cell", 1, "", 1),
            change(5, "cell", r#","from":{"number":"1"}"#, 9),
        ];
        let t = timeline_in(GRID, &trace.join("\n")).unwrap();
        let m = replay_to(&t, 4);
        let value = |name: &str, path: Vec<Seg>| m.value(&at(name, path)).cloned();
        assert_eq!(value("grid", vec![Seg::Item(1), Seg::Item(1)]), int(9));
        assert_eq!(value("row", vec![Seg::Item(1)]), int(9));
        assert_eq!(value("cell", vec![]), int(9));
        // The grid, the row and the cell: three sets and the cursor.
        assert_eq!(t.steps[3].changes.len(), 4);
        // The marks are on the real places too.
        let at_grid = |p: Vec<Seg>| mark(0, "grid", p, 1).at;
        assert_eq!(m.marks[1].at, at_grid(vec![Seg::Item(1)]));
    }

    #[test]
    fn two_loops_at_one_item_both_change() {
        let program = "feature start\n  set xs to list of 1, 2\n  for each a in xs\n    for each b in xs\n      show b\n";
        let trace = [
            format!(
                r#"{{"line":2,"event":"set","name":"xs","to":{{{}}}}}"#,
                num_list(&["1", "2"])
            ),
            lp(3, "a", 1, "", 1),
            lp(4, "b", 1, "", 1),
            change(5, "b", r#","from":{"number":"1"}"#, 9),
        ];
        let t = timeline_in(program, &trace.join("\n")).unwrap();
        let m = replay_to(&t, 4);
        let at_xs = at("xs", vec![Seg::Item(1)]);
        let (a, b) = (m.value(&at("a", vec![])), m.value(&at("b", vec![])));
        assert_eq!(
            (m.value(&at_xs).cloned(), a.cloned(), b.cloned()),
            (int(9), int(9), int(9))
        );
        assert_eq!(t.steps[3].changes.len(), 4);
    }

    #[test]
    fn a_callee_walking_the_same_table_changes_the_callers_loop_variable_too() {
        let program = "record Expense\n  name as text\n\ntable rows of Expense in \"rows.csv\"\n\nfeature peek\n  for each r in rows\n    show name of r\n\nfeature start\n  for each e in rows\n    run peek\n";
        let name =
            |s: &str| format!(r#"{{"record":"Expense","fields":{{"name":{{"text":"{s}"}}}}}}"#);
        let lp_of = |line: u32, var: &str| {
            format!(
                r#"{{"line":{line},"event":"loop","name":"{var}","turn":1,"value":{}}}"#,
                name("Tea")
            )
        };
        let rename = r#"{"line":8,"event":"set","name":"r","field":"name","from":{"text":"Tea"},"to":{"text":"Cha"}}"#;
        let trace = [
            file(
                11,
                "rows",
                "load",
                &format!(r#","values":{{"list":[{}]}}"#, name("Tea")),
            ),
            lp_of(11, "e"),
            r#"{"line":12,"event":"enter","feature":"peek","inputs":{}}"#.to_string(),
            lp_of(7, "r"),
            rename.to_string(),
        ];
        let t = timeline_in(program, &trace.join("\n")).unwrap();
        let m = replay_to(&t, 5);
        let field = vec![Seg::Field("name".to_string())];
        let cha = Some(Value::Text("Cha".to_string()));
        let table = Loc {
            root: Root::Table(0),
            name: "rows".to_string(),
            path: vec![Seg::Item(1), field[0].clone()],
        };
        assert_eq!(m.value(&table).cloned(), cha);
        let caller = Loc {
            root: Root::Frame(0),
            name: "e".to_string(),
            path: field.clone(),
        };
        let callee = Loc {
            root: Root::Frame(1),
            name: "r".to_string(),
            path: field,
        };
        assert_eq!(
            (m.value(&caller).cloned(), m.value(&callee).cloned()),
            (cha.clone(), cha)
        );
        assert_eq!(t.steps[4].changes.len(), 4);
    }

    #[test]
    fn an_append_through_a_loop_variable_appends_to_the_walked_list_too() {
        let program = "feature start\n  set grid to list of (list of 1, 2), (list of 3, 4)\n  for each row in grid\n    append 0 to row\n";
        let append = r#"{"line":4,"event":"set","name":"row","item":3,"to":{"number":"0"}}"#;
        let trace = [GRID_SET.to_string(), row_loop(1, 1, 2), append.to_string()];
        let t = timeline_in(program, &trace.join("\n")).unwrap();
        let m = replay_to(&t, 3);
        let three = Value::List(
            ["1", "2", "0"]
                .map(|n| Value::Number(n.to_string()))
                .to_vec(),
        );
        assert_eq!(m.value(&at("row", vec![])), Some(&three));
        assert_eq!(m.value(&at("grid", vec![Seg::Item(1)])), Some(&three));
        // The grid's second row is untouched.
        let row2 = m.value(&at("grid", vec![Seg::Item(2)]));
        assert_eq!(row2, Some(&numbers(&["3", "4"])));
        assert_eq!(t.steps[2].changes.len(), 3);
    }

    #[test]
    fn replacing_a_whole_list_gives_the_loop_variable_its_part_of_the_new_value() {
        // Hand-made: a checked program cannot change the grid inside its own loop.
        let swapped = r#"{"line":4,"event":"set","name":"grid","from":{"list":[]},"to":{"list":[{"list":[{"number":"7"},{"number":"8"}]},{"list":[{"number":"5"},{"number":"6"}]}]}}"#;
        let trace = [GRID_SET.to_string(), row_loop(1, 1, 2), swapped.to_string()];
        let t = timeline_in(GRID, &trace.join("\n")).unwrap();
        let m = replay_to(&t, 3);
        // `row` is item 1 of the grid, so it becomes the new item 1, not the whole new grid.
        assert_eq!(m.value(&at("row", vec![])), Some(&numbers(&["7", "8"])));
        assert_eq!(t.steps[2].changes.len(), 3);
    }
}
