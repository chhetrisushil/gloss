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
        _ => return Err(NOT_YET.to_string()),
    })
}
