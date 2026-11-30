//! The model: what the program looks like at one step, and the paths that name a value in it.

pub use crate::trace::event::Value;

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
/// belongs to, and when `at.root` is `Root::Frame(i)`, `i` must equal it (`set_mark` asserts
/// this in debug builds). A mark on a table has `at.root = Root::Table(_)` and the frame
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

fn step<'a>(v: &'a Value, seg: &Seg) -> Option<&'a Value> {
    match (v, seg) {
        (Value::List(l), Seg::Item(n)) => n.checked_sub(1).and_then(|i| l.get(i)),
        (Value::Record { fields, .. }, Seg::Field(f)) => {
            fields.iter().find(|(k, _)| k == f).map(|(_, v)| v)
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
    pub fn value(&self, at: &Loc) -> Option<&Value> {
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
}
