//! Builds a whole arm64 macOS executable from an IR module.

use std::collections::HashMap;

use super::Os;
use super::arith;
use super::encode::{Encoded, encode};
use super::inst::A;
use super::lower::lower_function_for;
use super::macos::IMPORTS;
use super::program::{Assembly, patch_at};
use super::relax::relax;
use crate::ir::{Function, Global, Module, Rodata, rodata};
use crate::runtime::stack_init_from_top;
use crate::target::Sym;
use crate::target::assemble::{self, Backend};
use crate::target::layout::data_layout;
use crate::target::macho::{self, Image, Layout};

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

/// An encoded program and the layout of the image around it.
pub(super) struct Built {
    pub code: Encoded,
    pub layout: Layout,
    pub rodata: Rodata,
    pub globals: HashMap<Global, usize>,
    pub data_size: usize,
}

pub(super) fn build(m: &Module) -> Result<Built, String> {
    let code = encode(&assemble(m)?.code())?;
    let code_len = code.words.len() * 4;
    let (globals, data_size) = data_layout(m);
    // The length of the rodata does not depend on where it is loaded.
    let rodata_len = rodata(m, 0).bytes.len();
    let layout = macho::layout(code_len, rodata_len, IMPORTS.len(), data_size);
    let rodata = rodata(m, layout.rodata_address);
    Ok(Built {
        code,
        layout,
        rodata,
        globals,
        data_size,
    })
}

pub fn executable(m: &Module) -> Result<Vec<u8>, String> {
    let mut b = build(m)?;
    let entry = *b
        .code
        .labels
        .get("_start")
        .ok_or("the module has no _start function")?;
    let l = b.layout;
    let address = |sym: &Sym| -> Result<u64, String> {
        let missing = || format!("no address for {sym:?}");
        match sym {
            Sym::Text(i) => {
                Ok(l.rodata_address + *b.rodata.texts.get(*i as usize).ok_or_else(missing)? as u64)
            }
            Sym::Desc(i) => {
                Ok(l.rodata_address + *b.rodata.descs.get(*i as usize).ok_or_else(missing)? as u64)
            }
            Sym::Global(g) => Ok(l.data_address + *b.globals.get(g).ok_or_else(missing)? as u64),
            Sym::Import(n) => {
                let at = IMPORTS.iter().position(|i| i == n).ok_or_else(missing)?;
                Ok(l.got_address + 8 * at as u64)
            }
            Sym::Label(_) => Err(format!("label {sym:?} is still unresolved")),
        }
    };
    patch_at(&mut b.code.words, &b.code.refs, l.code_address, address)?;
    macho::write(&Image {
        code: b.code.words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        entry,
        rodata: b.rodata.bytes,
        pointers: b.rodata.pointers,
        imports: &IMPORTS,
        data_size: b.data_size,
    })
}
