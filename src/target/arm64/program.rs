//! Builds a whole arm64 Linux executable from an IR module.

use std::collections::HashMap;

use super::arith;
use super::encode::{DataRef, RefKind, encode};
use super::inst::A;
use super::lower::lower_function;
use crate::ir::Module;
use crate::target::Sym;
use crate::target::elf::{DATA_BASE, EM_AARCH64, Image, RODATA_BASE, code_address, write};
use crate::target::layout::{data_layout, rodata};

/// One function or helper of the executable, in layout order.
pub struct Assembled {
    pub name: String,
    pub code: Vec<A>,
}

/// Every routine of the executable in the order `executable` encodes them: the module's
/// functions, then the arithmetic helpers.
pub struct Assembly {
    pub routines: Vec<Assembled>,
}

impl Assembly {
    /// The routines' instructions, one after another, as they are encoded.
    pub fn code(&self) -> Vec<A> {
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
    for a in arith::helpers() {
        if let A::Label(l) = &a {
            if arith::ENTRIES.contains(&l.as_str()) {
                helpers.push(Assembled {
                    name: l.clone(),
                    code: Vec::new(),
                });
            }
        }
        helpers
            .last_mut()
            .ok_or("the arithmetic helpers do not start with a label")?
            .code
            .push(a);
    }
    routines.extend(helpers);
    Ok(Assembly { routines })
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
    for r in refs {
        let addr = resolve(&r.sym)?;
        let word = words
            .get_mut(r.at / 4)
            .ok_or_else(|| format!("data reference at {} is outside the code", r.at))?;
        match r.kind {
            RefKind::Page21 => {
                let pc = code_address() + r.at as u64;
                let pages = ((addr & !0xfff) as i64 - (pc & !0xfff) as i64) >> 12;
                if !(-(1 << 20)..(1 << 20)).contains(&pages) {
                    return Err(format!("{:?} is out of adrp reach", r.sym));
                }
                let imm = pages as u32 & 0x1f_ffff;
                *word |= (imm & 3) << 29 | (imm >> 2) << 5;
            }
            RefKind::Lo12 => *word |= ((addr & 0xfff) as u32) << 10,
        }
    }
    Ok(())
}

/// Encodes `xs` and lays the executable out around them: rodata, globals and the ELF.
pub(super) fn image(m: &Module, xs: &[A]) -> Result<Vec<u8>, String> {
    let mut code = encode(xs)?;
    let entry = *code
        .labels
        .get("_start")
        .ok_or("the module has no _start function")?;
    let (rodata, symbols) = rodata(m);
    let (globals, data_size) = data_layout(m);
    patch(&mut code.words, &code.refs, |sym| match sym {
        Sym::Text(_) | Sym::Desc(_) => symbols
            .get(sym)
            .map(|o| RODATA_BASE + *o as u64)
            .ok_or_else(|| format!("no address for {sym:?}")),
        Sym::Global(g) => globals
            .get(g)
            .map(|o| DATA_BASE + *o as u64)
            .ok_or_else(|| format!("no address for {sym:?}")),
        Sym::Label(_) => Err(format!("label {sym:?} is still unresolved")),
    })?;
    write(&Image {
        machine: EM_AARCH64,
        align: 0x1_0000,
        code: code.words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        entry,
        fixups: Vec::new(),
        rodata,
        symbols,
        data_size,
        globals,
    })
}
