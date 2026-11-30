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
