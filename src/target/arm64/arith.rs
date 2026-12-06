//! The number routines `Num` multiplication, division and remainder call, written in `A`.
//!
//! Each takes `a` (`x0`) and `b` (`x1`) and returns the result in `x0` and a status in `x9`:
//! 0 ok, 1 out of range, 2 divide by zero. They keep `x1` and clobber only `x9`-`x17`
//! (and `x0`, the result). They equal `Number::mul_round`, `div_round` and `rem`: the rounding
//! works on the 128-bit magnitude, half away from zero. `arith_model.rs` is a Rust model that
//! follows this code step by step; each block below names the model line it mirrors.
//!
//! Multiply divides the 128-bit magnitude by 10000 with `udiv` (the high half, then the low
//! half in two 32-bit chunks, each partial dividend below 2^46). Divide has no 128/64
//! instruction, so it divides by restoring shift-and-subtract, 128 steps. The remainder
//! is `sdiv` and `msub`.

use super::inst::{A, Cc, R};
use crate::number::SCALE;

/// The prefix of every helper label; an IR function may not start with it.
pub const PREFIX: &str = "arm64.";
pub const MULTIPLY: &str = "arm64.multiply_number";
pub const DIVIDE: &str = "arm64.divide_number";
pub const REMAINDER: &str = "arm64.remainder_number";
/// The helpers other code calls, in layout order. The other `arm64.` labels are jump targets
/// inside them, so `assemble` starts a routine only at these. The shared tail (`FINISH`,
/// `RANGE`, `ZERO`), which multiply and divide branch into, is laid out after `REMAINDER`, so
/// it lists under that routine.
pub const ENTRIES: [&str; 3] = [MULTIPLY, DIVIDE, REMAINDER];
/// Shared tail: `x10:x11` is the magnitude of the quotient and `x16` its sign (0 or 1).
const FINISH: &str = "arm64.number_finish";
const RANGE: &str = "arm64.number_range";
const ZERO: &str = "arm64.number_zero";

const fn x(n: u8) -> R {
    R::X(n)
}

fn label(name: &str) -> A {
    A::Label(name.to_string())
}

fn mov(d: R, v: u16) -> A {
    A::MovZ(d, v, 0)
}

fn neg(r: R) -> A {
    A::Sub(r, R::Xzr, r)
}

/// Appends the call of the helper `name` (one of `MULTIPLY`, `DIVIDE`, `REMAINDER`): `x0` and
/// `x1` in, the result in `x0`, the status in `x9` (0 ok, 1 out of range, 2 divide by zero),
/// `x1` kept and only `x9`-`x17` clobbered (ruling P10).
pub fn call(name: &str, out: &mut Vec<A>) -> Result<(), String> {
    if !ENTRIES.contains(&name) {
        return Err(format!("{name} is not an arm64 number helper"));
    }
    out.push(A::Bl(name.to_string()));
    Ok(())
}

/// Every helper, ready to append after the lowered functions.
pub fn helpers() -> Vec<A> {
    let mut xs = Vec::new();
    multiply(&mut xs);
    divide(&mut xs);
    remainder(&mut xs);
    finish(&mut xs);
    xs
}

/// Model `multiply`. Registers: x13 lo, x14 hi, x15 a constant, x16 sign, x10:x11 quotient.
fn multiply(out: &mut Vec<A>) {
    let (lo, hi, k, sign) = (x(13), x(14), x(15), x(16));
    let (q_hi, q_lo, part, q1) = (x(10), x(11), x(12), x(17));
    out.extend([
        label(MULTIPLY),
        // let mut lo = a.wrapping_mul(b); let mut hi = smulh(a, b); let sign = hi >> 63
        A::Mul(lo, x(0), x(1)),
        A::Smulh(hi, x(0), x(1)),
        A::Lsr(sign, hi, 63),
        // if sign != 0 { ... } negates the 128-bit product: -hi, less one more unless lo is 0.
        A::Cbz(sign, "arm64.multiply_magnitude".into()),
        neg(hi),
        A::Cbz(lo, "arm64.multiply_low".into()),
        A::SubI(hi, hi, 1),
        label("arm64.multiply_low"),
        neg(lo),
        label("arm64.multiply_magnitude"),
        // lo.overflowing_add(SCALE / 2): half the scale across the pair, so the floor rounds.
        mov(k, (SCALE / 2) as u16),
        A::Adds(lo, lo, k),
        A::Bcc(Cc::Lo, "arm64.multiply_carried".into()),
        A::AddI(hi, hi, 1),
        label("arm64.multiply_carried"),
        // let q_hi = hi / SCALE; let r = hi - q_hi * SCALE
        mov(k, SCALE as u16),
        A::Udiv(q_hi, hi, k),
        A::Msub(hi, q_hi, k, hi),
        // let part = (r << 32) | (lo >> 32); let q1 = part / SCALE; let r1 = part - q1 * SCALE
        A::Lsr(part, lo, 32),
        A::Lsl(hi, hi, 32),
        A::Orr(hi, hi, part),
        A::Udiv(q1, hi, k),
        A::Msub(hi, q1, k, hi),
        // let part = (r1 << 32) | (lo & 0xffff_ffff); let q0 = part / SCALE
        A::Lsl(lo, lo, 32),
        A::Lsr(lo, lo, 32),
        A::Lsl(hi, hi, 32),
        A::Orr(hi, hi, lo),
        A::Udiv(lo, hi, k),
        // (q1 << 32) | q0
        A::Lsl(q1, q1, 32),
        A::Orr(q_lo, q1, lo),
        A::B(FINISH.into()),
    ]);
}

/// Model `divide`. Registers: x15 |b|, x10:x11 the dividend then the quotient, x12 the
/// remainder, x13 and x17 scratch, x14 the step count, x16 the quotient's sign.
fn divide(out: &mut Vec<A>) {
    let (d, hi, lo, rem) = (x(15), x(10), x(11), x(12));
    let (t, u, count, sign) = (x(13), x(17), x(14), x(16));
    out.extend([
        label(DIVIDE),
        // if b == 0 { return (0, ZERO) }
        A::Cbz(x(1), ZERO.into()),
        // let (sa, sb) = (a >> 63, b >> 63): the signs as 0 or -1 (rem and count hold them).
        A::Asr(rem, x(0), 63),
        A::Asr(count, x(1), 63),
        // let magnitude_a = (a ^ sa) - sa; let d = (b ^ sb) - sb
        A::Eor(t, x(0), rem),
        A::Sub(t, t, rem),
        A::Eor(d, x(1), count),
        A::Sub(d, d, count),
        // let sign = (sa ^ sb) >> 63
        A::Eor(sign, rem, count),
        A::Lsr(sign, sign, 63),
        // lo = magnitude_a * SCALE; hi = umulh(magnitude_a, SCALE); rem = 0
        mov(u, SCALE as u16),
        A::Mul(lo, t, u),
        A::Umulh(hi, t, u),
        mov(rem, 0),
        // for _ in 0..128 {
        mov(count, 128),
        label("arm64.divide_step"),
        //     let top = hi >> 63; let carry = lo >> 63
        A::Lsr(t, hi, 63),
        A::Lsr(u, lo, 63),
        //     hi = (hi << 1) | carry; lo <<= 1
        A::Lsl(hi, hi, 1),
        A::Orr(hi, hi, u),
        A::Lsl(lo, lo, 1),
        //     rem = (rem << 1) | top
        A::Lsl(rem, rem, 1),
        A::Orr(rem, rem, t),
        //     if rem >= d { rem -= d; lo += 1 }
        A::Cmp(rem, d),
        A::Bcc(Cc::Lo, "arm64.divide_next".into()),
        A::Sub(rem, rem, d),
        A::AddI(lo, lo, 1),
        label("arm64.divide_next"),
        // }
        A::SubsI(count, count, 1),
        A::Bcc(Cc::Ne, "arm64.divide_step".into()),
        // if rem >= d - rem { lo.overflowing_add(1); carry into hi }
        A::Sub(t, d, rem),
        A::Cmp(rem, t),
        A::Bcc(Cc::Lo, FINISH.into()),
        A::AddsI(lo, lo, 1),
        A::Bcc(Cc::Lo, FINISH.into()),
        A::AddI(hi, hi, 1),
        A::B(FINISH.into()),
    ]);
}

/// Model `remainder`: the remainder keeps the dividend's sign. `sdiv` of `i64::MIN / -1`
/// gives `i64::MIN` without trapping and `msub` then gives 0, so -1 needs no case.
fn remainder(out: &mut Vec<A>) {
    let q = x(10);
    out.extend([
        label(REMAINDER),
        // if b == 0 { return (0, ZERO) }
        A::Cbz(x(1), ZERO.into()),
        // let q = a / b; a - q * b
        A::Sdiv(q, x(0), x(1)),
        A::Msub(x(0), q, x(1), x(0)),
        mov(x(9), 0),
        A::Ret,
    ]);
}

/// Model `finish`: range-checks the quotient `x10:x11` and applies the sign in `x16`: the
/// magnitude may reach `i64::MAX`, or 2^63 when negative.
fn finish(out: &mut Vec<A>) {
    let (hi, lo, sign, limit) = (x(10), x(11), x(16), x(12));
    out.extend([
        label(FINISH),
        // if hi != 0 { return RANGE }
        A::Cbnz(hi, RANGE.into()),
        // let limit = i64::MAX + sign; if limit < lo { return RANGE }
        A::MovN(limit, 0x8000, 48),
        A::Add(limit, limit, sign),
        A::Cmp(limit, lo),
        A::Bcc(Cc::Lo, RANGE.into()),
        // let value = if sign == 0 { lo } else { 0 - lo }; (value, OK)
        A::Cbz(sign, "arm64.number_signed".into()),
        neg(lo),
        label("arm64.number_signed"),
        A::MovR(x(0), lo),
        mov(x(9), 0),
        A::Ret,
        label(RANGE),
        mov(x(9), 1),
        A::Ret,
        label(ZERO),
        mov(x(9), 2),
        A::Ret,
    ]);
}
