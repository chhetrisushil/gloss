//! Builds a whole arm64 macOS executable from an IR module.

use std::collections::HashMap;

use super::Os;
use super::arith;
use super::inst::A;
use super::lower::lower_function_for;
use super::program::Assembly;
use super::relax::relax;
use crate::ir::{Function, Module};
use crate::runtime::stack_init_from_top;
use crate::target::assemble::{self, Backend};

fn label(a: &A) -> Option<&str> {
    match a {
        A::Label(l) => Some(l),
        _ => None,
    }
}

fn lower_function_macos(f: &Function, params: &HashMap<String, u32>) -> Result<Vec<A>, String> {
    lower_function_for(Os::Macos, f, params)
}

/// Lowers each function for macOS and appends the helpers, without encoding anything. The
/// Linux `stack_init`, which walks the entry stack, is swapped for the one that asks the
/// system for the stack's top (B12).
pub fn assemble(m: &Module) -> Result<Assembly, String> {
    let mut m = m.clone();
    for f in &mut m.functions {
        if f.name == "stack_init" {
            *f = stack_init_from_top();
        }
    }
    let backend = Backend {
        lower: lower_function_macos,
        helpers: arith::helpers,
        prefix: arith::PREFIX,
        entries: &arith::ENTRIES,
        label,
    };
    let mut assembly = assemble::assemble(&m, &backend)?;
    for r in &mut assembly.routines {
        r.code = relax(&r.name, std::mem::take(&mut r.code));
    }
    Ok(assembly)
}
