//! Lowers Gloss IR functions to arm64 instructions.
//!
//! `a` is `x0` and `b` is `x1`. Slot `k` is `[x29, #-8k]`; the frame has one more word, below
//! the last slot, where `Enter` saves `b` and `Return` restores it, so `b` survives every call.
//! Scratch registers (`x9`-`x17`) live only inside one instruction; `x16` holds an address or
//! immediate that does not fit an instruction's own field. `x18` is never used.

use std::collections::HashMap;

use super::inst::{A, R, scaled_byte_offset, scaled_word_offset};
use crate::ir::{Data, Function, Global, Inst, Reg};
use crate::target::Sym;

const FP: R = R::X(29);
const LR: R = R::X(30);
/// The scratch register for a far offset or a large immediate.
const FAR: R = R::X(16);

/// Lowers one function; `params` maps every callable function to its parameter count.
pub fn lower_function(f: &Function, params: &HashMap<String, u32>) -> Result<Vec<A>, String> {
    let mut out = vec![A::Label(f.name.clone())];
    if f.name == "_start" {
        // The kernel enters `_start` with `sp` at `argc`; keep it for the stack limit (P12).
        out.push(A::MovSp(R::X(9), R::Sp));
        address(R::X(10), Sym::Global(Global::EntrySp), &mut out);
        out.push(A::Str(R::X(9), R::X(10), 0));
    }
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

/// Whether a 64-bit load or store can name `offset` directly (scaled or unscaled form).
fn word_reach(offset: i32) -> bool {
    scaled_word_offset(offset) || (-256..=255).contains(&offset)
}

/// Whether a byte load or store can name `offset` directly.
fn byte_reach(offset: i32) -> bool {
    scaled_byte_offset(offset) || (-256..=255).contains(&offset)
}

/// The base and offset a word access at `base + offset` uses: as given when it fits, else
/// `x16` holds the address and the offset is 0.
fn word_at(base: R, offset: i64, out: &mut Vec<A>) -> (R, i32) {
    at(base, offset, word_reach, out)
}

/// As `word_at`, for the access whose direct offsets `reach` accepts.
fn at(base: R, offset: i64, reach: fn(i32) -> bool, out: &mut Vec<A>) -> (R, i32) {
    match i32::try_from(offset) {
        Ok(o) if reach(o) => return (base, o),
        _ => {}
    }
    constant(FAR, offset.unsigned_abs() as i64, out);
    out.push(if offset < 0 {
        A::Sub(FAR, base, FAR)
    } else {
        A::Add(FAR, base, FAR)
    });
    (FAR, 0)
}

/// Slot `k`, which must be in `1..=f.slots`, so the saved `b` word is never aliased.
fn slot(f: &Function, k: u32, out: &mut Vec<A>) -> Result<(R, i32), String> {
    if !(1..=f.slots).contains(&k) {
        return Err(format!("slot {k} is outside 1..={} in {}", f.slots, f.name));
    }
    Ok(word_at(FP, -8 * i64::from(k), out))
}

/// Argument `k` of the function, which must be in `1..=f.params`.
fn arg(f: &Function, k: u32, out: &mut Vec<A>) -> Result<(R, i32), String> {
    if !(1..=f.params).contains(&k) {
        return Err(format!(
            "argument {k} is outside 1..={} in {}",
            f.params, f.name
        ));
    }
    Ok(word_at(FP, 16 + 16 * i64::from(f.params - k), out))
}

/// `d = address of sym`: `adrp` then the low 12 bits (ruling P9).
fn address(d: R, sym: Sym, out: &mut Vec<A>) {
    out.push(A::Adrp(d, sym.clone()));
    out.push(A::AddLo(d, d, sym));
}

/// `d = v` as the shortest of `movz`, `movn`, or either followed by `movk`s (ruling P8).
fn constant(d: R, v: i64, out: &mut Vec<A>) {
    let chunks: Vec<u16> = (0..4).map(|i| (v as u64 >> (16 * i)) as u16).collect();
    let nonzero = chunks.iter().filter(|c| **c != 0).count();
    let not_ones = chunks.iter().filter(|c| **c != 0xffff).count();
    if not_ones == 0 {
        out.push(A::MovN(d, 0, 0));
        return;
    }
    if nonzero == 0 {
        out.push(A::MovZ(d, 0, 0));
        return;
    }
    // `movn` starts from all ones, `movz` from all zeros; either needs a `movk` for each
    // chunk that differs from that start.
    let skip: u16 = if not_ones < nonzero { 0xffff } else { 0 };
    let mut first = true;
    for (i, c) in chunks.iter().enumerate().filter(|(_, c)| **c != skip) {
        let shift = (16 * i) as u8;
        out.push(match (first, skip) {
            (true, 0) => A::MovZ(d, *c, shift),
            (true, _) => A::MovN(d, !*c, shift),
            (false, _) => A::MovK(d, *c, shift),
        });
        first = false;
    }
}

/// `sp = sp + n` (`sp - n` when not `up`), through `x16` when `n` does not fit 12 bits.
fn adjust_sp(n: u64, up: bool, out: &mut Vec<A>) {
    if n <= 4095 {
        let v = n as u16;
        out.push(if up {
            A::AddI(R::Sp, R::Sp, v)
        } else {
            A::SubI(R::Sp, R::Sp, v)
        });
        return;
    }
    constant(FAR, n as i64, out);
    out.push(if up {
        A::Add(R::Sp, R::Sp, FAR)
    } else {
        A::Sub(R::Sp, R::Sp, FAR)
    });
}

fn inst_a(
    f: &Function,
    params: &HashMap<String, u32>,
    inst: &Inst,
    out: &mut Vec<A>,
) -> Result<(), String> {
    match inst {
        Inst::LoadSlot(r, k) => {
            let (b, o) = slot(f, *k, out)?;
            out.push(A::Ldr(reg(*r), b, o));
        }
        Inst::StoreSlot(k, r) => {
            let (b, o) = slot(f, *k, out)?;
            out.push(A::Str(reg(*r), b, o));
        }
        Inst::LoadArg(r, k) => {
            let (b, o) = arg(f, *k, out)?;
            out.push(A::Ldr(reg(*r), b, o));
        }
        Inst::Return => {
            let (b, o) = word_at(FP, -8 * (i64::from(f.slots) + 1), out);
            out.push(A::Ldr(R::X(1), b, o));
            out.push(A::MovSp(R::Sp, FP));
            out.push(A::LdpPost(FP, LR, R::Sp, 16));
            out.push(A::Ret);
        }
        Inst::Enter(n) => enter(f, *n, out)?,
        Inst::StackPointer(r) => out.push(A::MovSp(reg(*r), R::Sp)),
        Inst::AddressOf(r, d) => {
            let sym = match d {
                Data::Text(n) => Sym::Text(*n),
                Data::Desc(n) => Sym::Desc(*n),
                Data::Global(g) => Sym::Global(*g),
            };
            address(reg(*r), sym, out);
        }
        Inst::Load { to, base, offset } => {
            let (b, o) = word_at(reg(*base), i64::from(*offset), out);
            out.push(A::Ldr(reg(*to), b, o));
        }
        Inst::Store { base, offset, from } => {
            let (b, o) = word_at(reg(*base), i64::from(*offset), out);
            out.push(A::Str(reg(*from), b, o));
        }
        Inst::LoadByte { to, base, offset } => {
            let (b, o) = at(reg(*base), i64::from(*offset), byte_reach, out);
            out.push(A::Ldrb(reg(*to), b, o));
        }
        Inst::StoreByte { base, offset, from } => {
            let (b, o) = at(reg(*base), i64::from(*offset), byte_reach, out);
            out.push(A::Strb(reg(*from), b, o));
        }
        Inst::Const(r, v) => constant(reg(*r), *v, out),
        Inst::Call(name) => {
            let Some(p) = params.get(name) else {
                return Err(format!("call to unknown function {name}"));
            };
            out.push(A::Bl(name.clone()));
            if *p > 0 {
                adjust_sp(16 * u64::from(*p), true, out);
            }
        }
        Inst::Line(n) => out.push(A::Comment(format!("line {n}"))),
        Inst::Move { to, from } => out.push(A::MovR(reg(*to), reg(*from))),
        Inst::Push(r) => out.push(A::StrPre(reg(*r), R::Sp, -16)),
        Inst::Pop(r) => out.push(A::LdrPost(reg(*r), R::Sp, 16)),
        other => return Err(format!("{other:?} is not lowered yet")),
    }
    Ok(())
}

/// Saves `b` in the word below the last slot, then zeroes slots 1..=n. `n` must be `f.slots`.
fn enter(f: &Function, n: u32, out: &mut Vec<A>) -> Result<(), String> {
    if n != f.slots {
        return Err(format!(
            "enter {n} does not match {} slots in {}",
            f.slots, f.name
        ));
    }
    out.push(A::StpPre(FP, LR, R::Sp, -16));
    out.push(A::MovSp(FP, R::Sp));
    // Slots and the saved `b`, rounded up so `sp` stays 16-byte aligned.
    adjust_sp((8 * (u64::from(n) + 1)).div_ceil(16) * 16, false, out);
    let (b, o) = word_at(FP, -8 * (i64::from(n) + 1), out);
    out.push(A::Str(R::X(1), b, o));
    for k in 1..=n {
        let (b, o) = slot(f, k, out)?;
        out.push(A::Str(R::Xzr, b, o));
    }
    Ok(())
}
