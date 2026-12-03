//! The step engine: the model a trace is replayed into, and the changes that move it.

mod build;
mod data;
mod dump;
mod json;
pub mod model;
mod nav;
#[allow(dead_code)] // `Checked::step_page` uses it in the next branch
pub(crate) mod page;

use crate::ast::program::Program;
use crate::source::Source;

pub use model::{
    Change, Cond, Cursor, Failure, Frame, Loc, Mark, Model, OutLine, Root, Seg, Value,
};

/// One trace event as the changes it makes to the model.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub caption: String,
    pub line: u32,
    pub depth: usize,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FeatureInfo {
    pub name: String,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub steps: Vec<Step>,
    pub features: Vec<FeatureInfo>,
    pub tables: Vec<String>,
    pub source: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub enum ErrorKind {
    Unreadable,
    NoFit,
}

/// Why a trace does not replay. `line` is the 1-based trace line, 0 for a program fault.
#[derive(Debug, PartialEq)]
pub struct StepError {
    pub line: usize,
    pub kind: ErrorKind,
    pub why: String,
}

impl Timeline {
    /// Replays `trace` over `program`; `source` is the program as written.
    pub fn build(program: &Program, source: &Source, trace: &str) -> Result<Timeline, StepError> {
        build::build(program, source, trace)
    }

    /// The model before the first step.
    pub fn initial(&self) -> Model {
        let start = self.features.iter().find(|f| f.name == "start");
        Model::new(start.map_or(0, |f| f.line), &self.tables)
    }
}
