//! Encodes typed arm64 instructions to 32-bit words.

use std::collections::HashMap;

use super::inst::{A, R, text};
use crate::target::Sym;

/// The part of an address a data reference fills in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    /// The 21-bit page of an `adrp`.
    Page21,
    /// The low 12 bits of an `add`.
    Lo12,
}

/// A word at byte offset `at` that waits for the address of `sym`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataRef {
    pub at: usize,
    pub kind: RefKind,
    pub sym: Sym,
}

/// The words, the byte offset of every label, and the data references still to fill in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encoded {
    pub words: Vec<u32>,
    pub labels: HashMap<String, usize>,
    pub refs: Vec<DataRef>,
}

const NOT_YET: &str = "not yet encoded";

pub fn encode(xs: &[A]) -> Result<Encoded, String> {
    let mut e = Encoded {
        words: Vec::new(),
        labels: HashMap::new(),
        refs: Vec::new(),
    };
    for a in xs {
        match a {
            A::Label(l) => {
                if e.labels.insert(l.clone(), e.words.len() * 4).is_some() {
                    return Err(format!("label {l} defined twice"));
                }
            }
            A::Comment(_) => {}
            _ => {
                let word = one(a).map_err(|m| {
                    if m == NOT_YET {
                        m
                    } else {
                        format!("{m} in {}", text(a))
                    }
                })?;
                e.words.push(word);
            }
        }
    }
    Ok(e)
}

/// A register number where 31 is the zero register: `sp` is refused.
fn zr(r: R) -> Result<u32, String> {
    match r {
        R::X(n) if n <= 30 => Ok(u32::from(n)),
        R::X(n) => Err(format!("x{n} is not a register")),
        R::Xzr => Ok(31),
        R::Sp => Err("sp is not allowed here".to_string()),
    }
}

/// A register number where 31 is the stack pointer: `xzr` is refused.
fn spr(r: R) -> Result<u32, String> {
    match r {
        R::Sp => Ok(31),
        R::Xzr => Err("xzr is not allowed here".to_string()),
        R::X(_) => zr(r),
    }
}

/// The 12-bit immediate of `add`, `sub`, `adds`, `subs`, `cmp`, already in place.
fn imm12(v: u16) -> Result<u32, String> {
    if v > 4095 {
        return Err(format!("immediate {v} is not in 0..=4095"));
    }
    Ok(u32::from(v) << 10)
}

/// `movz`, `movn` or `movk`: `base` carries `sf` and the opcode.
fn wide(base: u32, d: R, v: u16, s: u8) -> Result<u32, String> {
    if !matches!(s, 0 | 16 | 32 | 48) {
        return Err(format!("shift {s} is not 0, 16, 32 or 48"));
    }
    Ok(base | u32::from(s / 16) << 21 | u32::from(v) << 5 | zr(d)?)
}

fn one(a: &A) -> Result<u32, String> {
    Ok(match a {
        A::MovZ(d, v, s) => wide(0xd280_0000, *d, *v, *s)?,
        A::MovN(d, v, s) => wide(0x9280_0000, *d, *v, *s)?,
        A::MovK(d, v, s) => wide(0xf280_0000, *d, *v, *s)?,
        // `orr d, xzr, s`
        A::MovR(d, s) => 0xaa00_03e0 | zr(*s)? << 16 | zr(*d)?,
        // `add d, s, #0`
        A::MovSp(d, s) => 0x9100_0000 | spr(*s)? << 5 | spr(*d)?,
        A::AddI(d, n, v) => 0x9100_0000 | imm12(*v)? | spr(*n)? << 5 | spr(*d)?,
        A::SubI(d, n, v) => 0xd100_0000 | imm12(*v)? | spr(*n)? << 5 | spr(*d)?,
        A::AddsI(d, n, v) => 0xb100_0000 | imm12(*v)? | spr(*n)? << 5 | zr(*d)?,
        A::SubsI(d, n, v) => 0xf100_0000 | imm12(*v)? | spr(*n)? << 5 | zr(*d)?,
        // `subs xzr, n, #v`
        A::CmpI(n, v) => 0xf100_001f | imm12(*v)? | spr(*n)? << 5,
        _ => return Err(NOT_YET.to_string()),
    })
}
