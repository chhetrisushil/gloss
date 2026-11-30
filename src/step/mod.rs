//! The step engine: the model a trace is replayed into, and the changes that move it.

mod json;
pub mod model;

pub use model::{
    Change, Cond, Cursor, Failure, Frame, Loc, Mark, Model, OutLine, Root, Seg, Value,
};
