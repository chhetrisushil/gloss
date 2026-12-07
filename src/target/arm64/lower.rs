//! Lowers Gloss IR functions to arm64 instructions.
//!
//! `a` is `x0` and `b` is `x1`. Slot `k` is `[x29, #-8k]`; the frame has one more word, below
//! the last slot, where `Enter` saves `b` and `Return` restores it, so `b` survives every call.
//! Scratch registers (`x9`-`x17`) live only inside one instruction; `x16` holds an address or
//! immediate that does not fit an instruction's own field. `x18` is never used. On macOS a
//! `System` also saves `b` in `x19` and, through `blr`, clobbers `x0`-`x17` and `x30`; that is
//! safe because `Enter` saves `x30` and nothing else lives in a register across an instruction.

use std::collections::HashMap;

use super::inst::{A, Cc, R, scaled_byte_offset, scaled_word_offset};
use super::{Os, arith, linux, macos};
use crate::ir::{Cond, Data, Function, Global, Inst, IntOp, Label, Reg, Shift};
use crate::number::SCALE;
use crate::target::Sym;

const FP: R = R::X(29);
const LR: R = R::X(30);
/// The scratch register for a far offset or a large immediate.
const FAR: R = R::X(16);

/// Lowers one function for Linux; `params` maps every callable function to its parameter count.
pub fn lower_function(f: &Function, params: &HashMap<String, u32>) -> Result<Vec<A>, String> {
    lower_function_for(Os::Linux, f, params)
}

/// Lowers one function for `os`. The two differ in the system primitives and in the entry code
/// of `_start` (B12).
pub fn lower_function_for(
    os: Os,
    f: &Function,
    params: &HashMap<String, u32>,
) -> Result<Vec<A>, String> {
    let mut out = vec![A::Label(f.name.clone())];
    if f.name == "_start" && os == Os::Macos {
        macos::entry(&mut out);
    } else if f.name == "_start" {
        // The kernel enters `_start` with `sp` at `argc`; keep it for the stack limit (P12).
        out.push(A::MovSp(R::X(9), R::Sp));
        address(R::X(10), Sym::Global(Global::EntrySp), &mut out);
        out.push(A::Str(R::X(9), R::X(10), 0));
    }
    for inst in &f.body {
        inst_a(os, f, params, inst, &mut out)?;
    }
    Ok(out)
}

fn reg(r: Reg) -> R {
    match r {
        Reg::A => R::X(0),
        Reg::B => R::X(1),
    }
}

fn label(f: &Function, l: Label) -> String {
    format!("L{}_{}", f.name, l.0)
}

fn cc(c: Cond) -> Cc {
    match c {
        Cond::Eq => Cc::Eq,
        Cond::Ne => Cc::Ne,
        Cond::Lt => Cc::Lt,
        Cond::Le => Cc::Le,
        Cond::Gt => Cc::Gt,
        Cond::Ge => Cc::Ge,
    }
}

fn int_op(op: IntOp, out: &mut Vec<A>) {
    let (a, b) = (R::X(0), R::X(1));
    match op {
        IntOp::Add => out.push(A::Add(a, a, b)),
        IntOp::Sub => out.push(A::Sub(a, a, b)),
        IntOp::And => out.push(A::And(a, a, b)),
        IntOp::Or => out.push(A::Orr(a, a, b)),
        IntOp::Mul => out.push(A::Mul(a, a, b)),
        // The divisor is greater than 0 (ruling M2-R7), so `sdiv` needs no check.
        IntOp::Div => out.push(A::Sdiv(a, a, b)),
        IntOp::Rem => out.extend([A::Sdiv(R::X(9), a, b), A::Msub(a, R::X(9), b, a)]),
    }
}

/// `r = r + n`, through `x16` when `|n|` does not fit 12 bits.
fn add_imm(r: R, n: i32, out: &mut Vec<A>) {
    let magnitude = i64::from(n).unsigned_abs();
    if magnitude <= 4095 {
        let v = magnitude as u16;
        out.push(if n < 0 {
            A::SubI(r, r, v)
        } else {
            A::AddI(r, r, v)
        });
        return;
    }
    constant(FAR, magnitude as i64, out);
    out.push(if n < 0 {
        A::Sub(r, r, FAR)
    } else {
        A::Add(r, r, FAR)
    });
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
    os: Os,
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
        // A push takes 16 bytes here.
        Inst::PushedWord(r, k) => {
            out.push(A::MovSp(reg(*r), R::Sp));
            if *k > 0 {
                let bytes = i32::try_from(16 * u64::from(*k))
                    .map_err(|_| format!("pushed word {k} is out of reach"))?;
                add_imm(reg(*r), bytes, out);
            }
        }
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
        Inst::Int(op) => int_op(*op, out),
        Inst::AddImm(r, n) => add_imm(reg(*r), *n, out),
        Inst::Shift(s, n) => {
            debug_assert!(*n < 64, "shift count {n} out of range");
            out.push(match s {
                Shift::Left => A::Lsl(R::X(0), R::X(0), *n),
                Shift::Right => A::Asr(R::X(0), R::X(0), *n),
                Shift::RightLogical => A::Lsr(R::X(0), R::X(0), *n),
            });
        }
        Inst::Compare => out.push(A::Cmp(R::X(0), R::X(1))),
        Inst::JumpIf(c, l) => out.push(A::Bcc(cc(*c), label(f, *l))),
        Inst::SetIf(c) => out.push(A::Cset(R::X(0), cc(*c))),
        Inst::Jump(l) => out.push(A::B(label(f, *l))),
        Inst::Mark(l) => out.push(A::Label(label(f, *l))),
        Inst::StackCheck { bytes, fail } => {
            // The check is not exact. The IR counts `8 * (slots + 3)` bytes a frame, but this
            // frame is `16 + round16(8 * (slots + 1))` (P7), 8 bytes more when `slots` is
            // even, and the number helpers and syscall wrappers use a few words below the
            // stack. The `+ 64` margin per frame in `bytes` covers both; keep it.
            let (x9, x10) = (R::X(9), R::X(10));
            if *bytes <= 4095 {
                out.push(A::SubI(x9, R::Sp, *bytes as u16));
            } else {
                constant(FAR, i64::from(*bytes), out);
                out.push(A::Sub(x9, R::Sp, FAR));
            }
            address(x10, Sym::Global(Global::StackLimit), out);
            out.push(A::Ldr(x10, x10, 0));
            out.push(A::Cmp(x9, x10));
            out.push(A::Bcc(Cc::Lo, label(f, *fail)));
        }
        Inst::NumAdd { range } => {
            out.push(A::Adds(R::X(0), R::X(0), R::X(1)));
            out.push(A::Bcc(Cc::Vs, label(f, *range)));
        }
        Inst::NumSub { range } => {
            out.push(A::Subs(R::X(0), R::X(0), R::X(1)));
            out.push(A::Bcc(Cc::Vs, label(f, *range)));
        }
        Inst::NumNeg { range } => {
            out.push(A::Negs(R::X(0), R::X(0)));
            out.push(A::Bcc(Cc::Vs, label(f, *range)));
        }
        Inst::NumWhole => {
            let (x9, x10) = (R::X(9), R::X(10));
            constant(x9, SCALE, out);
            out.push(A::Sdiv(x10, R::X(0), x9));
            out.push(A::Mul(R::X(0), x10, x9));
        }
        Inst::System(p) => {
            let unique = format!("{}{}_s{}", arith::PREFIX, f.name, out.len());
            match os {
                Os::Linux => linux::system(*p, &unique, out)?,
                Os::Macos => macos::system(*p, &unique, out)?,
            }
        }
        // The helpers return a status in `x9`: 0 ok, 1 out of range, 2 divide by zero.
        Inst::NumMul { range } => {
            arith::call(arith::MULTIPLY, out)?;
            out.push(A::Cbnz(R::X(9), label(f, *range)));
        }
        Inst::NumDiv { zero, range } => {
            arith::call(arith::DIVIDE, out)?;
            out.push(A::CmpI(R::X(9), 2));
            out.push(A::Bcc(Cc::Eq, label(f, *zero)));
            out.push(A::Cbnz(R::X(9), label(f, *range)));
        }
        Inst::NumRem { zero } => {
            arith::call(arith::REMAINDER, out)?;
            out.push(A::Cbnz(R::X(9), label(f, *zero)));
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
