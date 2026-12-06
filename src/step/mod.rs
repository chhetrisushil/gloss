//! The step engine: the model a trace is replayed into, and the changes that move it.

mod build;
mod data;
mod dump;
#[cfg(test)]
mod files_tests;
mod json;
pub mod model;
mod nav;
pub(crate) mod page;
pub mod term;

use crate::ast::program::Program;
use crate::program::load::Loaded;
use crate::source::Source;
use crate::trace::narrate::Narrator;

pub use model::{
    Change, Cond, Cursor, Failure, Frame, Loc, Mark, Model, OutLine, Root, Seg, Value,
};

/// One trace event as the changes it makes to the model.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub caption: String,
    pub line: u32,
    /// The file the line is in: 0 for the main file. The views follow the cursor's feature's
    /// file (R7), except at a leave step, where they follow this unit: the line is the
    /// caller's, whatever the callee's file is.
    pub unit: usize,
    pub depth: usize,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FeatureInfo {
    /// The name as a trace event carries it: `NAME of PATH` for a used file's feature.
    pub name: String,
    pub line: u32,
    /// The file the feature is in: 0 for the main file, else its place in load order.
    pub unit: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub steps: Vec<Step>,
    pub features: Vec<FeatureInfo>,
    pub tables: Vec<String>,
    pub source: Vec<String>,
    /// Each used file's path and written lines, in load order: unit `i` is `used[i - 1]`.
    pub used: Vec<(String, Vec<String>)>,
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
    /// Replays `trace` over `program`; `source` is the program as written. The one-file form.
    #[cfg(test)]
    pub(crate) fn build(
        program: &Program,
        source: &Source,
        trace: &str,
    ) -> Result<Timeline, StepError> {
        let part = build::Part {
            path: None,
            program,
            written: source,
        };
        build::build(&[part], "", Narrator::new(program), trace)
    }

    /// Replays `trace` over every file of `loaded`.
    pub(crate) fn build_units(loaded: &Loaded, trace: &str) -> Result<Timeline, StepError> {
        let parts: Vec<build::Part> = loaded
            .units
            .iter()
            .map(|u| build::Part {
                path: u.path.as_deref(),
                program: &u.program,
                written: &u.written,
            })
            .collect();
        let narrator = Narrator::for_units(&loaded.units);
        build::build(&parts, &loaded.main_name, narrator, trace)
    }

    /// The model before the first step.
    pub fn initial(&self) -> Model {
        let start = self.features.iter().find(|f| f.name == "start");
        Model::new(start.map_or(0, |f| f.line), &self.tables)
    }
}
