//! Builds a whole executable from an IR module.

use std::collections::HashMap;

use super::arith;
use super::encode::encode;
use super::inst::X;
use super::lower::lower_function;
use crate::ir::Module;
use crate::target::elf::{EM_X86_64, Image, write};
#[cfg(test)]
pub(crate) use crate::target::layout::{GLOBALS, global_size};
use crate::target::layout::{data_layout, rodata};

/// One function or helper of the executable, in layout order.
pub struct Assembled {
    pub name: String,
    pub code: Vec<X>,
}

/// Every routine of the executable in the order `executable` encodes them: the module's
/// functions, then the arithmetic helpers.
pub struct Assembly {
    pub routines: Vec<Assembled>,
}

impl Assembly {
    /// The routines' instructions, one after another, as they are encoded.
    pub fn code(&self) -> Vec<X> {
        self.routines
            .iter()
            .flat_map(|r| r.code.iter().cloned())
            .collect()
    }
}

/// Lowers each function and appends the helpers, without encoding anything.
pub fn assemble(m: &Module) -> Result<Assembly, String> {
    let params: HashMap<String, u32> = m
        .functions
        .iter()
        .map(|f| (f.name.clone(), f.params))
        .collect();
    if let Some(f) = m
        .functions
        .iter()
        .find(|f| f.name.starts_with(arith::PREFIX))
    {
        return Err(format!(
            "function {} uses the reserved {} prefix",
            f.name,
            arith::PREFIX
        ));
    }
    let mut routines = Vec::new();
    for f in &m.functions {
        routines.push(Assembled {
            name: f.name.clone(),
            code: lower_function(f, &params)?,
        });
    }
    let mut helpers: Vec<Assembled> = Vec::new();
    for x in arith::helpers() {
        match &x {
            X::Label(l) if arith::ENTRIES.contains(&l.as_str()) => helpers.push(Assembled {
                name: l.clone(),
                code: Vec::new(),
            }),
            _ => {}
        }
        helpers
            .last_mut()
            .ok_or("the arithmetic helpers do not start with a label")?
            .code
            .push(x);
    }
    routines.extend(helpers);
    Ok(Assembly { routines })
}

pub fn executable(m: &Module) -> Result<Vec<u8>, String> {
    image(m, &assemble(m)?.code())
}

/// Encodes `xs` and lays the executable out around them: rodata, globals and the ELF.
pub(super) fn image(m: &Module, xs: &[X]) -> Result<Vec<u8>, String> {
    let code = encode(xs)?;
    let entry = *code
        .labels
        .get("_start")
        .ok_or("the module has no _start function")?;
    let (rodata, symbols) = rodata(m);
    let (globals, data_size) = data_layout(m);
    write(&Image {
        machine: EM_X86_64,
        align: 0x1000,
        code: code.bytes,
        entry,
        fixups: code.fixups,
        rodata,
        symbols,
        data_size,
        globals,
    })
}
