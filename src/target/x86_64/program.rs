//! Builds a whole executable from an IR module.

use super::arith;
use super::encode::encode;
use super::inst::X;
use super::lower::lower_function;
use crate::ir::Module;
use crate::target::assemble::{self, Backend};
use crate::target::elf::{EM_X86_64, Image, write};
#[cfg(test)]
pub(crate) use crate::target::layout::{GLOBALS, global_size};
use crate::target::layout::{data_layout, rodata};

/// One function or helper of the executable, in layout order.
pub type Assembled = assemble::Assembled<X>;

/// Every routine of the executable in the order `executable` encodes them: the module's
/// functions, then the arithmetic helpers.
pub type Assembly = assemble::Assembly<X>;

fn label(x: &X) -> Option<&str> {
    match x {
        X::Label(l) => Some(l),
        _ => None,
    }
}

/// Lowers each function and appends the helpers, without encoding anything.
pub fn assemble(m: &Module) -> Result<Assembly, String> {
    let backend = Backend {
        lower: lower_function,
        helpers: arith::helpers,
        prefix: arith::PREFIX,
        entries: &arith::ENTRIES,
        label,
    };
    assemble::assemble(m, &backend)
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
