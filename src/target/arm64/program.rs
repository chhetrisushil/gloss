//! Builds a whole arm64 Linux executable from an IR module.

use super::arith;
use super::encode::{DataRef, Encoded, RefKind, encode};
use super::inst::A;
use super::lower::lower_function;
use super::relax::relax;
use crate::ir::Module;
use crate::target::Sym;
use crate::target::assemble::{self, Backend, Lower};
use crate::target::elf::{EM_AARCH64, Image, code_address, target_address, write};
use crate::target::layout::{data_layout, rodata};

/// One function or helper of the executable, in layout order.
pub type Assembled = assemble::Assembled<A>;

/// Every routine of the executable in the order `executable` encodes them: the module's
/// functions, then the arithmetic helpers.
pub type Assembly = assemble::Assembly<A>;

fn label(a: &A) -> Option<&str> {
    match a {
        A::Label(l) => Some(l),
        _ => None,
    }
}

/// Lowers each function and appends the helpers, without encoding anything.
pub fn assemble(m: &Module) -> Result<Assembly, String> {
    assemble_with(m, lower_function)
}

/// The byte offset of `_start` in encoded code.
pub(super) fn start_offset(code: &Encoded) -> Result<usize, String> {
    code.labels
        .get("_start")
        .copied()
        .ok_or_else(|| "the module has no _start function".to_string())
}

/// `assemble` with the OS's lowering of a function.
pub(super) fn assemble_with(m: &Module, lower: Lower<A>) -> Result<Assembly, String> {
    assemble_helpers(m, lower, arith::helpers, &arith::ENTRIES)
}

/// `assemble_with` and the helpers the OS appends, with the labels their routines start at.
pub(super) fn assemble_helpers(
    m: &Module,
    lower: Lower<A>,
    helpers: fn() -> Vec<A>,
    entries: &'static [&'static str],
) -> Result<Assembly, String> {
    let backend = Backend {
        lower,
        helpers,
        prefix: arith::PREFIX,
        entries,
        label,
    };
    let mut assembly = assemble::assemble(m, &backend)?;
    // A conditional branch reaches 1 MiB, so a long function relaxes its far ones here, where
    // the listing and the encoder both see the result.
    for r in &mut assembly.routines {
        r.code = relax(&r.name, std::mem::take(&mut r.code));
    }
    Ok(assembly)
}

pub fn executable(m: &Module) -> Result<Vec<u8>, String> {
    image(m, &assemble(m)?.code())
}

/// Fills in each `adrp` and `add` of `refs` with the address `resolve` gives its symbol.
/// The code starts at `code_address()`.
pub(super) fn patch(
    words: &mut [u32],
    refs: &[DataRef],
    resolve: impl Fn(&Sym) -> Result<u64, String>,
) -> Result<(), String> {
    patch_at(words, refs, code_address(), resolve)
}

/// As `patch`, for code that starts at `code_start`.
pub(super) fn patch_at(
    words: &mut [u32],
    refs: &[DataRef],
    code_start: u64,
    resolve: impl Fn(&Sym) -> Result<u64, String>,
) -> Result<(), String> {
    for r in refs {
        let addr = resolve(&r.sym)?;
        let word = words
            .get_mut(r.at / 4)
            .ok_or_else(|| format!("data reference at {} is outside the code", r.at))?;
        match r.kind {
            RefKind::Page21 => {
                let pc = code_start + r.at as u64;
                let pages = ((addr & !0xfff) as i64 - (pc & !0xfff) as i64) >> 12;
                if !(-(1 << 20)..(1 << 20)).contains(&pages) {
                    return Err(format!("{:?} is out of adrp reach", r.sym));
                }
                let imm = pages as u32 & 0x1f_ffff;
                *word |= (imm & 3) << 29 | (imm >> 2) << 5;
            }
            RefKind::Lo12 => *word |= ((addr & 0xfff) as u32) << 10,
            RefKind::Lo12Scaled8 => {
                if addr % 8 != 0 {
                    return Err(format!("{:?} is not 8-aligned", r.sym));
                }
                *word |= ((addr & 0xfff) as u32 >> 3) << 10;
            }
        }
    }
    Ok(())
}

/// Encodes `xs` and lays the executable out around them: rodata, globals and the ELF.
pub(super) fn image(m: &Module, xs: &[A]) -> Result<Vec<u8>, String> {
    let mut code = encode(xs)?;
    let entry = start_offset(&code)?;
    let (rodata, symbols) = rodata(m);
    let (globals, data_size) = data_layout(m);
    let mut img = Image {
        machine: EM_AARCH64,
        align: 0x1_0000,
        code: Vec::new(),
        entry,
        fixups: Vec::new(),
        rodata,
        symbols,
        data_size,
        globals,
    };
    patch(&mut code.words, &code.refs, |sym| target_address(&img, sym))?;
    img.code = code.words.iter().flat_map(|w| w.to_le_bytes()).collect();
    write(&img)
}
