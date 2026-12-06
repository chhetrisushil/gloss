//! Lowers Gloss IR functions to arm64 instructions.
//!
//! `a` is `x0` and `b` is `x1`. Slot `k` is `[x29, #-8k]`; the frame has one more word, below
//! the last slot, where `Enter` saves `b` and `Return` restores it, so `b` survives every call.
//! Scratch registers (`x9`-`x17`) live only inside one instruction; `x16` holds an address or
//! immediate that does not fit an instruction's own field. `x18` is never used.

use std::collections::HashMap;

use super::inst::{A, R};
use crate::ir::{Function, Inst, Reg};

/// Lowers one function; `params` maps every callable function to its parameter count.
pub fn lower_function(f: &Function, params: &HashMap<String, u32>) -> Result<Vec<A>, String> {
    let mut out = vec![A::Label(f.name.clone())];
    for inst in &f.body {
        inst_a(f, params, inst, &mut out)?;
    }
    Ok(out)
}

fn reg(r: Reg) -> R {
    match r {
        Reg::A => R::X(0),
        Reg::B => R::X(1),
    }
}

fn inst_a(
    _f: &Function,
    _params: &HashMap<String, u32>,
    inst: &Inst,
    out: &mut Vec<A>,
) -> Result<(), String> {
    match inst {
        Inst::Line(n) => out.push(A::Comment(format!("line {n}"))),
        Inst::Move { to, from } => out.push(A::MovR(reg(*to), reg(*from))),
        Inst::Push(r) => out.push(A::StrPre(reg(*r), R::Sp, -16)),
        Inst::Pop(r) => out.push(A::LdrPost(reg(*r), R::Sp, 16)),
        other => return Err(format!("{other:?} is not lowered yet")),
    }
    Ok(())
}
