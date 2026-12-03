//! The model: what the program looks like at one step, and the paths that name a value in it.

pub use crate::trace::event::Value;
use std::cmp::Ordering;

/// Where a path starts: a variable of a frame, or a table.
#[derive(Clone, Debug, PartialEq)]
pub enum Root {
    Frame(usize),
    Table(usize),
}

/// One step of a path. `Item` is 1-based, as in the trace.
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Item(usize),
    Field(String),
}

/// A spot in the model: a named variable, then a path into it.
/// A spot in the model. For a `Root::Frame(i)` loc, frame `i` is where the variable lives.
#[derive(Clone, Debug, PartialEq)]
pub struct Loc {
    pub root: Root,
    pub name: String,
    pub path: Vec<Seg>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    pub line: u32,
    pub feature: String,
    pub end: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub feature: String,
    pub call_line: Option<u32>,
    pub vars: Vec<(String, Value)>,
}

/// An item of a list the viewer marks. `frame` is authoritative: it is the frame the mark
/// belongs to, and when `at.root` is `Root::Frame(i)`, `i` must equal it (`set_mark` refuses
/// a mark where it does not). A mark on a table has `at.root = Root::Table(_)` and the frame
/// that was running.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub frame: usize,
    pub at: Loc,
    pub item: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cond {
    pub line: u32,
    pub text: String,
    pub values: Vec<(String, Value)>,
    pub result: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutLine {
    pub text: String,
    pub answer: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub failure: i64,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Line {
        old: Cursor,
        new: Cursor,
    },
    /// Forward pushes, undo pops.
    Push(Frame),
    /// Forward pops (the frame as it was), undo pushes it back.
    Pop(Frame),
    /// Forward replaces or creates the spot, undo puts `old` back. Undoing a `Set` that created
    /// a variable (`old` is `None`) removes it by name, which is exact only when undos run in
    /// reverse order: the variable is then the one the `Set` made, and nothing was made since.
    Set {
        at: Loc,
        old: Option<Value>,
        new: Value,
    },
    Forget {
        frame: usize,
        index: usize,
        name: String,
        old: Value,
    },
    Marker {
        frame: usize,
        at: Loc,
        old: Option<usize>,
        new: Option<usize>,
    },
    Condition {
        old: Option<Cond>,
        new: Cond,
    },
    /// Forward appends, undo removes the last.
    Output(OutLine),
    Fail(Failure),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub cursor: Cursor,
    pub frames: Vec<Frame>,
    pub tables: Vec<(String, Value)>,
    /// Kept sorted so that undoing the removal of a mark gives back an equal model. Change it
    /// only through `set_mark`. The order is: `frame`, then the loc's root kind (`Frame` before
    /// `Table`), root index and variable name (code-point order, Rust's `str` `Ord`), then the
    /// path segments in order. Across variants a `Field` sorts before an `Item`; `Item`s compare
    /// as numbers (2 before 10), `Field`s by name in code-point order; a shorter path sorts
    /// first. The JS twin must compare names by code point, not with UTF-16 `<`.
    pub marks: Vec<Mark>,
    pub condition: Option<Cond>,
    pub output: Vec<OutLine>,
    pub fail: Option<Failure>,
}

/// The path as Gloss writes it: `item 2 of item 1 of grid`, using the first `n` segments.
pub(super) fn written(at: &Loc, n: usize) -> String {
    let mut out = String::new();
    for seg in at.path[..n].iter().rev() {
        match seg {
            Seg::Item(i) => out.push_str(&format!("item {i} of ")),
            Seg::Field(f) => out.push_str(&format!("{f} of ")),
        }
    }
    out.push_str(&at.name);
    out
}

pub(super) fn step<'a>(v: &'a Value, seg: &Seg) -> Option<&'a Value> {
    match (v, seg) {
        (Value::List(l), Seg::Item(n)) => n.checked_sub(1).and_then(|i| l.get(i)),
        (Value::Record { fields, .. }, Seg::Field(f)) => {
            fields.iter().find(|(k, _)| k == f).map(|(_, v)| v)
        }
        _ => None,
    }
}

fn step_mut<'a>(v: &'a mut Value, seg: &Seg) -> Option<&'a mut Value> {
    match (v, seg) {
        (Value::List(l), Seg::Item(n)) => n.checked_sub(1).and_then(|i| l.get_mut(i)),
        (Value::Record { fields, .. }, Seg::Field(f)) => {
            fields.iter_mut().find(|(k, _)| k == f).map(|(_, v)| v)
        }
        _ => None,
    }
}

impl Model {
    /// The model before the first event: one `start` frame, empty lists.
    pub fn new(start_line: u32, tables: &[String]) -> Model {
        Model {
            cursor: Cursor {
                line: start_line,
                feature: "start".to_string(),
                end: false,
            },
            frames: vec![Frame {
                feature: "start".to_string(),
                call_line: None,
                vars: vec![],
            }],
            tables: tables
                .iter()
                .map(|t| (t.clone(), Value::List(vec![])))
                .collect(),
            marks: vec![],
            condition: None,
            output: vec![],
            fail: None,
        }
    }

    /// The value `at` names. A variable name is found by its first match; names are unique in
    /// a frame because `put` only creates a variable that is absent.
    pub(super) fn value(&self, at: &Loc) -> Option<&Value> {
        let mut v = match at.root {
            Root::Frame(i) => {
                &self
                    .frames
                    .get(i)?
                    .vars
                    .iter()
                    .find(|(k, _)| *k == at.name)?
                    .1
            }
            Root::Table(i) => {
                let (name, v) = self.tables.get(i)?;
                if *name != at.name {
                    return None;
                }
                v
            }
        };
        for seg in &at.path {
            v = step(v, seg)?;
        }
        Some(v)
    }

    /// Replaces, creates or removes (`None`) the spot `at` names.
    pub(super) fn put(&mut self, at: &Loc, v: Option<Value>) -> Result<(), String> {
        let missing = |n: usize| Err(format!("no {}", written(at, n)));
        let gone = || missing(at.path.len());
        match at.root {
            Root::Table(i) => {
                let Some((name, root)) = self.tables.get_mut(i) else {
                    return gone();
                };
                if *name != at.name {
                    return missing(0);
                }
                match at.path.split_last() {
                    Some((last, walk)) => put_path(root, at, walk, last, v),
                    None => match v {
                        Some(v) => {
                            *root = v;
                            Ok(())
                        }
                        None => Err(format!("cannot remove {}", at.name)),
                    },
                }
            }
            Root::Frame(i) => {
                let Some(frame) = self.frames.get_mut(i) else {
                    return gone();
                };
                let vars = &mut frame.vars;
                debug_assert!(
                    vars.iter().filter(|(k, _)| *k == at.name).count() <= 1,
                    "a frame has two variables named {}",
                    at.name
                );
                let index = vars.iter().position(|(k, _)| *k == at.name);
                let Some((last, walk)) = at.path.split_last() else {
                    return match (index, v) {
                        (Some(i), Some(v)) => {
                            vars[i].1 = v;
                            Ok(())
                        }
                        (Some(i), None) => {
                            vars.remove(i);
                            Ok(())
                        }
                        (None, Some(v)) => {
                            vars.push((at.name.clone(), v));
                            Ok(())
                        }
                        (None, None) => missing(0),
                    };
                };
                match index {
                    Some(i) => put_path(&mut vars[i].1, at, walk, last, v),
                    None => missing(0),
                }
            }
        }
    }

    /// Applies a change going forward.
    pub fn apply(&mut self, c: &Change) -> Result<(), String> {
        match c {
            Change::Line { new, .. } => self.cursor = new.clone(),
            Change::Push(f) => self.frames.push(f.clone()),
            Change::Pop(f) => self.pop_frame(f)?,
            Change::Set { at, new, .. } => self.put(at, Some(new.clone()))?,
            Change::Forget {
                frame, index, name, ..
            } => {
                let vars = self.vars_of(*frame)?;
                if vars.get(*index).is_none_or(|(k, _)| k != name) {
                    return Err(format!("no {name}"));
                }
                vars.remove(*index);
            }
            Change::Marker { frame, at, new, .. } => self.set_mark(*frame, at, *new)?,
            Change::Condition { new, .. } => self.condition = Some(new.clone()),
            Change::Output(o) => self.output.push(o.clone()),
            Change::Fail(f) => self.fail = Some(f.clone()),
        }
        Ok(())
    }

    /// Takes a change back; after `apply(c)` it gives a model `==` to the one before.
    pub fn undo(&mut self, c: &Change) -> Result<(), String> {
        match c {
            Change::Line { old, .. } => self.cursor = old.clone(),
            Change::Push(f) => self.pop_frame(f)?,
            Change::Pop(f) => self.frames.push(f.clone()),
            Change::Set { at, old, .. } => self.put(at, old.clone())?,
            Change::Forget {
                frame,
                index,
                name,
                old,
            } => {
                let vars = self.vars_of(*frame)?;
                if *index > vars.len() {
                    return Err(format!("no place for {name}"));
                }
                vars.insert(*index, (name.clone(), old.clone()));
            }
            Change::Marker { frame, at, old, .. } => self.set_mark(*frame, at, *old)?,
            Change::Condition { old, .. } => self.condition = old.clone(),
            Change::Output(o) => {
                if self.output.last() != Some(o) {
                    return Err("the last output is not the one to remove".into());
                }
                self.output.pop();
            }
            Change::Fail(f) => {
                if self.fail.as_ref() != Some(f) {
                    return Err("the failure is not the one to remove".into());
                }
                self.fail = None;
            }
        }
        Ok(())
    }

    /// Removes the top frame, which must be `f`.
    fn pop_frame(&mut self, f: &Frame) -> Result<(), String> {
        if self.frames.last() != Some(f) {
            return Err("the top frame is not the one to remove".into());
        }
        self.frames.pop();
        Ok(())
    }

    fn vars_of(&mut self, frame: usize) -> Result<&mut Vec<(String, Value)>, String> {
        match self.frames.get_mut(frame) {
            Some(f) => Ok(&mut f.vars),
            None => Err(format!("no frame {frame}")),
        }
    }

    /// The item marked at `(frame, at)`, if any.
    pub(super) fn mark_of(&self, frame: usize, at: &Loc) -> Option<usize> {
        let found = self
            .marks
            .binary_search_by(|m| m.frame.cmp(&frame).then_with(|| cmp_loc(&m.at, at)));
        found.ok().map(|i| self.marks[i].item)
    }

    /// Sets (`Some`) or clears (`None`) the mark at `(frame, at)`, keeping `marks` sorted.
    /// Refuses, leaving the model as it was, a frame that does not exist, or a loc on another frame.
    pub(super) fn set_mark(
        &mut self,
        frame: usize,
        at: &Loc,
        item: Option<usize>,
    ) -> Result<(), String> {
        if frame >= self.frames.len() {
            return Err(format!("no frame {frame}"));
        }
        if matches!(at.root, Root::Frame(i) if i != frame) {
            return Err("a mark's frame and its loc's frame differ".into());
        }
        let found = self
            .marks
            .binary_search_by(|m| m.frame.cmp(&frame).then_with(|| cmp_loc(&m.at, at)));
        match (found, item) {
            (Ok(i), Some(item)) => self.marks[i].item = item,
            (Ok(i), None) => drop(self.marks.remove(i)),
            (Err(i), Some(item)) => self.marks.insert(
                i,
                Mark {
                    frame,
                    at: at.clone(),
                    item,
                },
            ),
            (Err(_), None) => {}
        }
        Ok(())
    }
}

/// Walks `walk` from `root`, then changes what `last` names there.
fn put_path(
    root: &mut Value,
    at: &Loc,
    walk: &[Seg],
    last: &Seg,
    v: Option<Value>,
) -> Result<(), String> {
    let mut cur = root;
    for (n, seg) in walk.iter().enumerate() {
        cur = step_mut(cur, seg).ok_or_else(|| format!("no {}", written(at, n + 1)))?;
    }
    let exists = step(cur, last).is_some();
    let removing = v.is_none();
    match (cur, last, v) {
        (Value::List(l), Seg::Item(n), Some(v)) if (1..=l.len()).contains(n) => {
            l[*n - 1] = v;
            Ok(())
        }
        (Value::List(l), Seg::Item(n), Some(v)) if *n == l.len() + 1 => {
            l.push(v);
            Ok(())
        }
        (Value::List(l), Seg::Item(n), None) if *n >= 1 && *n == l.len() => {
            l.pop();
            Ok(())
        }
        (cur @ Value::Record { .. }, Seg::Field(_), Some(v)) if step(cur, last).is_some() => {
            *step_mut(cur, last).unwrap() = v;
            Ok(())
        }
        _ if removing && exists => Err(format!("cannot remove {}", written(at, at.path.len()))),
        _ => Err(format!("no {}", written(at, at.path.len()))),
    }
}

/// The order of marks within a frame: root kind (`Frame` < `Table`), root index, name, then the
/// path segment by segment (see `Model::marks`).
fn cmp_loc(a: &Loc, b: &Loc) -> Ordering {
    let root = |l: &Loc| match l.root {
        Root::Frame(i) => (0, i),
        Root::Table(i) => (1, i),
    };
    root(a)
        .cmp(&root(b))
        .then_with(|| a.name.cmp(&b.name))
        .then_with(|| {
            let by_seg = a.path.iter().zip(&b.path).map(|(x, y)| match (x, y) {
                (Seg::Item(x), Seg::Item(y)) => x.cmp(y),
                (Seg::Field(x), Seg::Field(y)) => x.cmp(y),
                (Seg::Field(_), Seg::Item(_)) => Ordering::Less,
                (Seg::Item(_), Seg::Field(_)) => Ordering::Greater,
            });
            by_seg
                .fold(Ordering::Equal, Ordering::then)
                .then(a.path.len().cmp(&b.path.len()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(n: &str) -> Value {
        Value::Number(n.to_string())
    }

    fn var(name: &str) -> Loc {
        Loc {
            root: Root::Frame(0),
            name: name.to_string(),
            path: vec![],
        }
    }

    fn item(name: &str, n: usize) -> Loc {
        Loc {
            path: vec![Seg::Item(n)],
            ..var(name)
        }
    }

    #[test]
    fn a_new_model_has_one_start_frame_and_empty_tables() {
        let m = Model::new(3, &["people".to_string()]);
        assert_eq!(
            m.cursor,
            Cursor {
                line: 3,
                feature: "start".into(),
                end: false
            }
        );
        assert_eq!(m.frames.len(), 1);
        assert_eq!(m.frames[0].feature, "start");
        assert_eq!(m.frames[0].call_line, None);
        assert!(m.frames[0].vars.is_empty());
        assert_eq!(m.tables, vec![("people".to_string(), Value::List(vec![]))]);
        assert!(m.marks.is_empty() && m.output.is_empty());
        assert!(m.condition.is_none() && m.fail.is_none());
    }

    #[test]
    fn value_follows_items_and_fields() {
        let mut m = Model::new(1, &[]);
        let rec = Value::Record {
            name: "Point".into(),
            fields: vec![("x".into(), num("7"))],
        };
        m.frames[0]
            .vars
            .push(("grid".into(), Value::List(vec![rec])));
        assert_eq!(
            m.value(&item("grid", 1))
                .map(|v| matches!(v, Value::Record { .. })),
            Some(true)
        );
        let x = Loc {
            path: vec![Seg::Item(1), Seg::Field("x".into())],
            ..var("grid")
        };
        assert_eq!(m.value(&x), Some(&num("7")));
        assert_eq!(m.value(&item("grid", 0)), None);
        assert_eq!(m.value(&item("grid", 2)), None);
        assert_eq!(m.value(&var("nope")), None);
    }

    #[test]
    fn put_replaces_creates_and_appends() {
        let mut m = Model::new(1, &[]);
        let big = Value::List((0..10_000).map(|i| num(&i.to_string())).collect());
        m.frames[0].vars.push(("big".into(), big));
        m.frames[0]
            .vars
            .push(("one".into(), Value::List(vec![num("5")])));
        // `as_ptr` is the heap buffer of the 10 000-item list. It is the same after changing
        // other variables, so no put cloned the frame or the whole `vars`. It does not show
        // that the changed spot itself is written in place.
        let before = match &m.frames[0].vars[0].1 {
            Value::List(l) => l.as_ptr(),
            _ => unreachable!(),
        };
        m.put(&var("n"), Some(num("1"))).unwrap();
        assert_eq!(m.frames[0].vars.last().unwrap().0, "n");
        m.put(&var("n"), Some(num("2"))).unwrap();
        assert_eq!(m.value(&var("n")), Some(&num("2")));
        // item 1 of a one-item list: 1-based
        m.put(&item("one", 1), Some(num("6"))).unwrap();
        assert_eq!(m.value(&item("one", 1)), Some(&num("6")));
        m.put(&item("one", 2), Some(num("7"))).unwrap();
        assert_eq!(m.value(&item("one", 2)), Some(&num("7")));
        let after = match &m.frames[0].vars[0].1 {
            Value::List(l) => l.as_ptr(),
            _ => unreachable!(),
        };
        assert_eq!(before, after);
    }

    #[test]
    fn put_none_removes_a_variable_and_the_last_item() {
        let mut m = Model::new(1, &[]);
        m.frames[0]
            .vars
            .push(("a".into(), Value::List(vec![num("1"), num("2")])));
        m.frames[0].vars.push(("b".into(), num("3")));
        m.put(&item("a", 2), None).unwrap();
        assert_eq!(m.frames[0].vars[0].1, Value::List(vec![num("1")]));
        assert_eq!(
            m.put(&item("a", 3), None),
            Err("no item 3 of a".to_string())
        );
        m.put(&var("b"), None).unwrap();
        assert_eq!(m.frames[0].vars.len(), 1);
        assert!(m.put(&var("b"), None).is_err());
    }

    #[test]
    fn put_through_a_missing_item_names_the_path() {
        let mut m = Model::new(1, &[]);
        m.frames[0]
            .vars
            .push(("grid".into(), Value::List(vec![num("1")])));
        assert_eq!(
            m.put(&item("grid", 5), Some(num("9"))),
            Err("no item 5 of grid".to_string())
        );
        let deep = Loc {
            path: vec![Seg::Item(1), Seg::Item(2)],
            ..var("grid")
        };
        assert_eq!(
            m.put(&deep, Some(num("9"))),
            Err("no item 2 of item 1 of grid".to_string())
        );
        let gone = Loc {
            path: vec![Seg::Item(4), Seg::Item(2)],
            ..var("grid")
        };
        assert_eq!(
            m.put(&gone, Some(num("9"))),
            Err("no item 4 of grid".to_string())
        );
        assert_eq!(m.put(&var("zip"), None), Err("no zip".to_string()));
    }

    fn loc(root: Root, name: &str, path: &[Seg]) -> Loc {
        Loc {
            root,
            name: name.to_string(),
            path: path.to_vec(),
        }
    }

    fn field(f: &str) -> Seg {
        Seg::Field(f.to_string())
    }

    /// The marks in the order the model must keep them, as `(frame, loc)`.
    fn sorted_locs() -> Vec<(usize, Loc)> {
        let f = |name: &str, path: &[Seg]| (0, loc(Root::Frame(0), name, path));
        let t = |i: usize, name: &str| (0, loc(Root::Table(i), name, &[]));
        vec![
            f("a", &[]),
            f("a", &[field("z")]),
            f("a", &[Seg::Item(2)]),
            f("a", &[Seg::Item(2), field("f")]),
            f("a", &[Seg::Item(10)]),
            f("\u{e9}", &[]),
            f("\u{fffd}", &[]),
            f("\u{1f600}", &[]),
            t(0, "zz"),
            t(1, "a"),
            (1, loc(Root::Frame(1), "a", &[])),
        ]
    }

    #[test]
    fn marks_stay_in_the_structural_order_whatever_the_insert_order() {
        let want = sorted_locs();
        for rotate in [0, 3, 7] {
            let mut order = want.clone();
            order.reverse();
            order.rotate_left(rotate);
            let mut m = Model::new(1, &[]);
            m.frames.push(frame("g"));
            for (n, (frame, at)) in order.iter().enumerate() {
                m.set_mark(*frame, at, Some(n)).unwrap();
            }
            let got: Vec<_> = m.marks.iter().map(|k| (k.frame, k.at.clone())).collect();
            assert_eq!(got, want, "rotated by {rotate}");
        }
    }

    #[test]
    fn undoing_a_mark_removal_restores_an_equal_model() {
        let mut m = Model::new(1, &[]);
        m.frames.push(frame("g"));
        for (n, (frame, at)) in sorted_locs().iter().enumerate().rev() {
            m.set_mark(*frame, at, Some(n + 1)).unwrap();
        }
        let full = m.clone();
        let (frame, middle) = &sorted_locs()[4];
        m.set_mark(*frame, middle, None).unwrap();
        assert_eq!(m.marks.len(), full.marks.len() - 1);
        m.set_mark(*frame, middle, Some(5)).unwrap();
        assert_eq!(m, full);
        // setting an existing mark changes its item in place; clearing an absent one does nothing
        m.set_mark(0, &var("a"), Some(99)).unwrap();
        assert_eq!((m.marks.len(), m.marks[0].item), (full.marks.len(), 99));
        let before = m.clone();
        m.set_mark(0, &var("absent"), None).unwrap();
        assert_eq!(m, before);
    }

    #[test]
    fn a_mark_on_a_missing_frame_or_another_frame_is_refused() {
        let mut m = base();
        let before = m.clone();
        assert_eq!(m.set_mark(3, &var("a"), Some(1)), Err("no frame 3".into()));
        let mut other = var("a");
        other.root = Root::Frame(1);
        m.frames.push(frame("g"));
        let before_two = m.clone();
        assert_eq!(
            m.set_mark(0, &other, Some(1)),
            Err("a mark's frame and its loc's frame differ".into())
        );
        assert_eq!(m, before_two);
        assert_ne!(m, before);
        // A table mark still needs the frame that was running.
        let table = loc(Root::Table(0), "people", &[]);
        assert_eq!(m.set_mark(2, &table, Some(1)), Err("no frame 2".into()));
        assert_eq!(m, before_two);
    }

    fn record(fields: &[(&str, Value)]) -> Value {
        let fields = fields.iter().map(|(k, v)| (k.to_string(), v.clone()));
        Value::Record {
            name: "R".into(),
            fields: fields.collect(),
        }
    }

    fn with_vars(vars: &[(&str, Value)]) -> Model {
        let mut m = Model::new(1, &["people".to_string()]);
        m.frames[0].vars = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        m
    }

    #[test]
    fn put_on_a_table_root_replaces_appends_and_refuses_the_rest() {
        let mut m = with_vars(&[]);
        let table = |path: &[Seg]| loc(Root::Table(0), "people", path);
        m.put(&table(&[]), Some(Value::List(vec![num("1"), num("2")])))
            .unwrap();
        m.put(&table(&[Seg::Item(3)]), Some(num("3"))).unwrap();
        m.put(&table(&[Seg::Item(1)]), Some(num("9"))).unwrap();
        assert_eq!(
            m.tables[0].1,
            Value::List(vec![num("9"), num("2"), num("3")])
        );
        assert_eq!(m.value(&table(&[Seg::Item(3)])), Some(&num("3")));
        m.put(&table(&[Seg::Item(3)]), None).unwrap();
        assert_eq!(m.tables[0].1, Value::List(vec![num("9"), num("2")]));
        let before = m.clone();
        let wrong = loc(Root::Table(0), "other", &[]);
        let bad = [
            (table(&[]), None, "cannot remove people"),
            (wrong, Some(num("1")), "no other"),
            (
                loc(Root::Table(9), "people", &[]),
                Some(num("1")),
                "no people",
            ),
            (
                table(&[Seg::Item(7)]),
                Some(num("1")),
                "no item 7 of people",
            ),
        ];
        for (at, v, why) in bad {
            assert_eq!(m.put(&at, v), Err(why.to_string()));
            assert_eq!(m, before);
        }
    }

    #[test]
    fn put_on_records_replaces_a_field_but_adds_and_removes_none() {
        let mut m = with_vars(&[("r", record(&[("x", num("1"))]))]);
        let x = Loc {
            path: vec![field("x")],
            ..var("r")
        };
        m.put(&x, Some(num("2"))).unwrap();
        assert_eq!(m.value(&x), Some(&num("2")));
        let before = m.clone();
        let y = Loc {
            path: vec![field("y")],
            ..var("r")
        };
        assert_eq!(m.put(&y, Some(num("3"))), Err("no y of r".to_string()));
        assert_eq!(m.put(&x, None), Err("cannot remove x of r".to_string()));
        assert_eq!(m, before);
    }

    #[test]
    fn put_reaches_deep_and_refuses_what_is_not_a_list_or_record() {
        let inner = record(&[("xs", Value::List(vec![num("1")]))]);
        let mut m = with_vars(&[
            ("g", Value::List(vec![inner])),
            ("n", num("5")),
            ("z", Value::Nothing("Number".into())),
        ]);
        let deep = |path: &[Seg]| loc(Root::Frame(0), "g", path);
        let xs2 = deep(&[Seg::Item(1), field("xs"), Seg::Item(2)]);
        m.put(&xs2, Some(num("7"))).unwrap();
        assert_eq!(m.value(&xs2), Some(&num("7")));
        let before = m.clone();
        let bad = [
            (loc(Root::Frame(0), "n", &[field("f")]), "no f of n"),
            (loc(Root::Frame(0), "z", &[field("f")]), "no f of z"),
            (loc(Root::Frame(0), "n", &[Seg::Item(1)]), "no item 1 of n"),
            (
                deep(&[Seg::Item(1), Seg::Item(1)]),
                "no item 1 of item 1 of g",
            ),
            (loc(Root::Frame(3), "g", &[]), "no g"),
        ];
        for (at, why) in bad {
            assert_eq!(m.value(&at), None);
            assert_eq!(m.put(&at, Some(num("0"))), Err(why.to_string()));
            assert_eq!(m, before);
        }
    }

    #[test]
    fn put_refuses_item_zero_removing_from_an_empty_list_and_removing_a_middle_item() {
        let mut m = with_vars(&[
            ("a", Value::List(vec![num("1"), num("2")])),
            ("e", Value::List(vec![])),
        ]);
        let before = m.clone();
        let bad = [
            (item("a", 0), Some(num("9")), "no item 0 of a"),
            (item("a", 0), None, "no item 0 of a"),
            (item("e", 0), None, "no item 0 of e"),
            (item("e", 1), None, "no item 1 of e"),
            (item("a", 1), None, "cannot remove item 1 of a"),
        ];
        for (at, v, why) in bad {
            assert_eq!(m.put(&at, v), Err(why.to_string()));
            assert_eq!(m, before);
        }
        m.put(&item("e", 1), Some(num("4"))).unwrap();
        assert_eq!(m.frames[0].vars[1].1, Value::List(vec![num("4")]));
    }

    fn cursor(line: u32, feature: &str) -> Cursor {
        Cursor {
            line,
            feature: feature.into(),
            end: false,
        }
    }

    fn cond(line: u32, result: bool) -> Cond {
        Cond {
            line,
            text: "x is 1".into(),
            values: vec![("x".into(), num("1"))],
            result,
        }
    }

    /// Applies `c`, checks the model changed, undoes it and checks the model is equal again.
    fn round_trip(mut m: Model, c: Change) {
        let before = m.clone();
        m.apply(&c).unwrap();
        assert_ne!(m, before, "apply changed nothing");
        m.undo(&c).unwrap();
        assert_eq!(m, before);
    }

    fn base() -> Model {
        with_vars(&[("a", num("1")), ("b", num("2")), ("c", num("3"))])
    }

    #[test]
    fn line_round_trips() {
        let new = cursor(9, "start");
        round_trip(
            base(),
            Change::Line {
                old: cursor(1, "start"),
                new,
            },
        );
    }

    #[test]
    fn push_and_pop_round_trip() {
        let f = Frame {
            feature: "f".into(),
            call_line: Some(4),
            vars: vec![("p".into(), num("8"))],
        };
        round_trip(base(), Change::Push(f));
        let mut m = base();
        m.frames.push(Frame {
            feature: "f".into(),
            call_line: Some(4),
            vars: vec![("p".into(), num("8")), ("q".into(), num("9"))],
        });
        let top = m.frames[1].clone();
        round_trip(m, Change::Pop(top));
    }

    #[test]
    fn a_pop_gives_the_frame_back_exactly() {
        let mut m = base();
        m.frames.push(Frame {
            feature: "f".into(),
            call_line: Some(4),
            vars: vec![("p".into(), num("8")), ("q".into(), num("9"))],
        });
        let c = Change::Pop(m.frames[1].clone());
        let before = m.clone();
        m.apply(&c).unwrap();
        assert_eq!(m.frames.len(), 1);
        m.undo(&c).unwrap();
        assert_eq!(m.frames[1].vars, before.frames[1].vars);
        assert_eq!(m.frames[1].call_line, Some(4));
    }

    #[test]
    fn set_round_trips_replace_create_and_append() {
        round_trip(
            base(),
            Change::Set {
                at: var("a"),
                old: Some(num("1")),
                new: num("5"),
            },
        );
        round_trip(
            base(),
            Change::Set {
                at: var("fresh"),
                old: None,
                new: num("5"),
            },
        );
        let m = with_vars(&[("l", Value::List(vec![num("1")]))]);
        round_trip(
            m,
            Change::Set {
                at: item("l", 2),
                old: None,
                new: num("2"),
            },
        );
    }

    #[test]
    fn forget_round_trips_and_reinserts_in_place() {
        let c = Change::Forget {
            frame: 0,
            index: 1,
            name: "b".into(),
            old: num("2"),
        };
        round_trip(base(), c);
    }

    #[test]
    fn marker_set_replace_and_clear_round_trip() {
        let at = var("a");
        let mk = |old, new| Change::Marker {
            frame: 0,
            at: at.clone(),
            old,
            new,
        };
        round_trip(base(), mk(None, Some(1)));
        let mut m = base();
        m.set_mark(0, &at, Some(1)).unwrap();
        round_trip(m.clone(), mk(Some(1), Some(2)));
        round_trip(m, mk(Some(1), None));
    }

    #[test]
    fn a_marker_removed_from_the_middle_comes_back_in_place() {
        let mut m = base();
        for name in ["a", "b", "c"] {
            m.set_mark(0, &var(name), Some(1)).unwrap();
        }
        round_trip(
            m,
            Change::Marker {
                frame: 0,
                at: var("b"),
                old: Some(1),
                new: None,
            },
        );
    }

    #[test]
    fn condition_output_and_fail_round_trip() {
        round_trip(
            base(),
            Change::Condition {
                old: None,
                new: cond(3, true),
            },
        );
        let mut m = base();
        m.condition = Some(cond(3, true));
        round_trip(
            m,
            Change::Condition {
                old: Some(cond(3, true)),
                new: cond(5, false),
            },
        );
        let line = |t: &str| OutLine {
            text: t.into(),
            answer: false,
        };
        let mut m = base();
        m.output.push(line("one"));
        round_trip(m, Change::Output(line("two")));
        round_trip(
            base(),
            Change::Fail(Failure {
                failure: 2,
                message: "boom".into(),
            }),
        );
    }

    #[test]
    fn undo_in_reverse_order_restores_a_sequence() {
        let mut m = base();
        let start = m.clone();
        let set = |name: &str, old: &str, new: &str| Change::Set {
            at: var(name),
            old: Some(num(old)),
            new: num(new),
        };
        let changes = [
            Change::Push(Frame {
                feature: "f".into(),
                call_line: Some(2),
                vars: vec![],
            }),
            set("a", "1", "10"),
            set("c", "3", "30"),
            Change::Forget {
                frame: 0,
                index: 1,
                name: "b".into(),
                old: num("2"),
            },
            Change::Marker {
                frame: 0,
                at: var("a"),
                old: None,
                new: Some(1),
            },
            Change::Condition {
                old: None,
                new: cond(3, true),
            },
            Change::Output(OutLine {
                text: "hi".into(),
                answer: true,
            }),
            Change::Fail(Failure {
                failure: 2,
                message: "boom".into(),
            }),
            Change::Pop(Frame {
                feature: "f".into(),
                call_line: Some(2),
                vars: vec![],
            }),
        ];
        for c in &changes {
            m.apply(c).unwrap();
        }
        assert_eq!(
            m.frames[0].vars,
            vec![("a".into(), num("10")), ("c".into(), num("30"))]
        );
        for c in changes.iter().rev() {
            m.undo(c).unwrap();
        }
        assert_eq!(m, start);
    }

    #[test]
    fn apply_reports_a_missing_variable() {
        let mut m = base();
        let before = m.clone();
        let c = Change::Set {
            at: item("nope", 1),
            old: None,
            new: num("1"),
        };
        assert_eq!(m.apply(&c), Err("no nope".to_string()));
        assert_eq!(m, before);
    }

    fn line(text: &str) -> OutLine {
        let text = text.to_string();
        OutLine {
            text,
            answer: false,
        }
    }

    fn frame(feature: &str) -> Frame {
        let feature = feature.to_string();
        Frame {
            feature,
            call_line: Some(2),
            vars: vec![],
        }
    }

    /// A change that removes something other than what it names is refused, the model intact.
    fn refused(mut m: Model, c: Change, undo: bool) {
        let before = m.clone();
        let got = if undo { m.undo(&c) } else { m.apply(&c) };
        assert!(got.is_err());
        assert_eq!(m, before);
    }

    #[test]
    fn removing_the_wrong_frame_is_refused() {
        let mut none = base();
        none.frames.clear();
        refused(none.clone(), Change::Push(frame("f")), true);
        refused(none, Change::Pop(frame("f")), false);
        refused(base(), Change::Push(frame("f")), true);
        refused(base(), Change::Pop(frame("f")), false);
        let mut m = base();
        m.frames.push(frame("g"));
        refused(m, Change::Push(frame("f")), true);
        // Same feature, another call line or other variables: still not that frame.
        let mut m = base();
        m.frames.push(frame("f"));
        let other_line = Frame {
            call_line: Some(5),
            ..frame("f")
        };
        let other_vars = Frame {
            vars: vec![("x".into(), num("1"))],
            ..frame("f")
        };
        refused(m.clone(), Change::Push(other_line.clone()), true);
        refused(m.clone(), Change::Pop(other_vars.clone()), false);
        refused(m.clone(), Change::Push(other_vars), true);
        refused(m, Change::Pop(other_line), false);
    }

    #[test]
    fn removing_the_wrong_output_is_refused() {
        refused(base(), Change::Output(line("a")), true);
        let mut m = base();
        m.output.push(line("b"));
        refused(m, Change::Output(line("a")), true);
        // The same text, but an answer rather than a show.
        let mut m = base();
        m.output.push(line("a"));
        let answer = OutLine {
            answer: true,
            ..line("a")
        };
        refused(m, Change::Output(answer), true);
    }

    #[test]
    fn clearing_the_wrong_failure_is_refused() {
        let f = |failure: i64, message: &str| Failure {
            failure,
            message: message.into(),
        };
        refused(base(), Change::Fail(f(1, "a")), true);
        let mut m = base();
        m.fail = Some(f(1, "b"));
        refused(m, Change::Fail(f(1, "a")), true);
        // The same message, another failure number.
        let mut m = base();
        m.fail = Some(f(1, "a"));
        refused(m, Change::Fail(f(2, "a")), true);
    }

    #[test]
    fn table_root_set_and_marker_round_trip() {
        let people = || loc(Root::Table(0), "people", &[]);
        round_trip(
            base(),
            Change::Set {
                at: people(),
                old: Some(Value::List(vec![])),
                new: Value::List(vec![num("1")]),
            },
        );
        let mk = |old, new| Change::Marker {
            frame: 0,
            at: people(),
            old,
            new,
        };
        round_trip(base(), mk(None, Some(1)));
        let mut m = base();
        m.set_mark(0, &people(), Some(1)).unwrap();
        round_trip(m.clone(), mk(Some(1), Some(2)));
        round_trip(m, mk(Some(1), None));
    }

    #[test]
    fn a_marker_replaced_in_the_middle_keeps_its_place() {
        let mut m = base();
        for name in ["a", "b", "c"] {
            m.set_mark(0, &var(name), Some(1)).unwrap();
        }
        round_trip(
            m,
            Change::Marker {
                frame: 0,
                at: var("b"),
                old: Some(1),
                new: Some(7),
            },
        );
    }

    /// `Line` and `Condition` only replace a field, so neither can be refused.
    #[test]
    fn every_change_that_can_fail_leaves_the_model_unchanged() {
        let set = |at, old, new| Change::Set { at, old, new };
        refused(base(), set(item("a", 1), None, num("1")), false);
        refused(base(), set(var("zz"), None, num("1")), true);
        let forget = |frame, index, name: &str| Change::Forget {
            frame,
            index,
            name: name.into(),
            old: num("2"),
        };
        refused(base(), forget(0, 1, "zz"), false);
        refused(base(), forget(0, 7, "b"), false);
        refused(base(), forget(4, 1, "b"), false);
        refused(base(), forget(0, 9, "b"), true);
        refused(base(), forget(4, 1, "b"), true);
        let marker = |frame, at| Change::Marker {
            frame,
            at,
            old: Some(1),
            new: Some(2),
        };
        for undo in [false, true] {
            refused(base(), marker(5, var("a")), undo);
            refused(base(), marker(1, var("a")), undo);
        }
        refused(base(), Change::Push(frame("f")), true);
        refused(base(), Change::Pop(frame("f")), false);
        refused(base(), Change::Output(line("a")), true);
        refused(
            base(),
            Change::Fail(Failure {
                failure: 1,
                message: "a".into(),
            }),
            true,
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "a frame has two variables named a")]
    fn put_asserts_on_two_variables_with_one_name() {
        let mut m = with_vars(&[("a", num("1")), ("a", num("2"))]);
        let _ = m.put(&var("a"), Some(num("3")));
    }
}
