//! Encodes typed arm64 instructions to 32-bit words.

use std::collections::HashMap;

use super::inst::{A, Cc, R, reg, scaled_byte_offset, scaled_word_offset, text};
use crate::target::Sym;

/// The part of an address a data reference fills in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    /// The 21-bit page of an `adrp`.
    Page21,
    /// The low 12 bits of an `add`.
    Lo12,
    /// The low 12 bits of an 8-byte-aligned address divided by 8, in the `imm12` of an `ldr`.
    Lo12Scaled8,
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

pub fn encode(xs: &[A]) -> Result<Encoded, String> {
    let mut e = Encoded {
        words: Vec::new(),
        labels: HashMap::new(),
        refs: Vec::new(),
    };
    // Branches waiting for their label: word index, label, field width in bits, field position.
    let mut waiting: Vec<(usize, &str, u32, u32)> = Vec::new();
    for a in xs {
        match a {
            A::B(t) | A::Bl(t) | A::Bcc(_, t) | A::Cbz(_, t) | A::Cbnz(_, t) => {
                let (base, bits, at) = branch(a).map_err(|m| format!("{m} in {}", text(a)))?;
                waiting.push((e.words.len(), t, bits, at));
                e.words.push(base);
            }
            A::Label(l) => {
                if e.labels.insert(l.clone(), e.words.len() * 4).is_some() {
                    return Err(format!("label {l} defined twice"));
                }
            }
            A::Comment(_) => {}
            _ => {
                let word = one(a).map_err(|m| format!("{m} in {}", shown(a)))?;
                let at = e.words.len() * 4;
                match a {
                    A::Adrp(_, sym) => e.refs.push(DataRef {
                        at,
                        kind: RefKind::Page21,
                        sym: sym.clone(),
                    }),
                    A::AddLo(_, _, sym) => e.refs.push(DataRef {
                        at,
                        kind: RefKind::Lo12,
                        sym: sym.clone(),
                    }),
                    A::LdrGot(_, sym) => e.refs.push(DataRef {
                        at,
                        kind: RefKind::Lo12Scaled8,
                        sym: sym.clone(),
                    }),
                    _ => {}
                }
                e.words.push(word);
            }
        }
    }
    for (i, label, bits, at) in waiting {
        let Some(&target) = e.labels.get(label) else {
            return Err(format!("label {label} is not defined"));
        };
        e.words[i] |= displacement(i, target, label, bits)? << at;
    }
    Ok(e)
}

/// The `bits`-wide field for a branch at word `i` to a label at byte offset `target`.
pub(super) fn displacement(i: usize, target: usize, label: &str, bits: u32) -> Result<u32, String> {
    let delta = (target / 4) as i64 - i as i64;
    field(delta, bits).ok_or_else(|| format!("label {label} is out of range"))
}

/// A branch with its label field left zero: the word, the field's width and its position.
fn branch(a: &A) -> Result<(u32, u32, u32), String> {
    Ok(match a {
        A::B(_) => (0x1400_0000, 26, 0),
        A::Bl(_) => (0x9400_0000, 26, 0),
        A::Bcc(c, _) => (0x5400_0000 | cond(*c), 19, 5),
        A::Cbz(r, _) => (0xb400_0000 | zr(*r)?, 19, 5),
        A::Cbnz(r, _) => (0xb500_0000 | zr(*r)?, 19, 5),
        _ => unreachable!("not a branch"),
    })
}

/// A signed distance in words as a `bits`-wide field, or `None` when it does not fit.
pub(super) fn field(delta: i64, bits: u32) -> Option<u32> {
    let half = 1i64 << (bits - 1);
    if !(-half..half).contains(&delta) {
        return None;
    }
    Some((delta & ((1i64 << bits) - 1)) as u32)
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

/// `add`, `sub`, `adds`, `subs` of registers. Naming `sp` needs the extended-register form
/// (`uxtx #0`), which GNU as picks too; the shifted form reads register 31 as `xzr`.
fn addsub(base: u32, flags: bool, d: R, n: R, m: R) -> Result<u32, String> {
    if d != R::Sp && n != R::Sp {
        return Ok(base | zr(m)? << 16 | zr(n)? << 5 | zr(d)?);
    }
    let rd = if flags { zr(d)? } else { spr(d)? };
    Ok(base | 0x0020_6000 | zr(m)? << 16 | spr(n)? << 5 | rd)
}

/// A three-register form (logic, multiply, divide): no `sp`, `xzr` reads as zero.
fn three(base: u32, d: R, n: R, m: R) -> Result<u32, String> {
    Ok(base | zr(m)? << 16 | zr(n)? << 5 | zr(d)?)
}

/// `ubfm` or `sbfm` (`base`) for a shift by `n`; `left` makes it `lsl`.
fn bitfield(base: u32, d: R, s: R, n: u8, left: bool) -> Result<u32, String> {
    if n > 63 {
        return Err(format!("shift {n} is not in 0..=63"));
    }
    let n = u32::from(n);
    let (immr, imms) = if left {
        ((64 - n) % 64, 63 - n)
    } else {
        (n, 63)
    };
    Ok(base | immr << 16 | imms << 10 | zr(s)? << 5 | zr(d)?)
}

/// The condition field of `c`.
fn cond(c: Cc) -> u32 {
    match c {
        Cc::Eq => 0,
        Cc::Ne => 1,
        Cc::Hs => 2,
        Cc::Lo => 3,
        Cc::Mi => 4,
        Cc::Pl => 5,
        Cc::Vs => 6,
        Cc::Vc => 7,
        Cc::Hi => 8,
        Cc::Ls => 9,
        Cc::Ge => 10,
        Cc::Lt => 11,
        Cc::Gt => 12,
        Cc::Le => 13,
    }
}

/// `movz`, `movn` or `movk`: `base` carries `sf` and the opcode.
fn wide(base: u32, d: R, v: u16, s: u8) -> Result<u32, String> {
    if !matches!(s, 0 | 16 | 32 | 48) {
        return Err(format!("shift {s} is not 0, 16, 32 or 48"));
    }
    Ok(base | u32::from(s / 16) << 21 | u32::from(v) << 5 | zr(d)?)
}

/// A load or store of a register at `base + offset`. `scaled` is the opcode of the unsigned
/// scaled-offset form (offset divided by `unit`, 12 bits), used when `is_scaled` holds (the
/// `inst` predicate that also decides the text); `unscaled` that of the 9-bit signed form.
/// Both are checked against the ranges and named in the error.
fn mem(
    (scaled, unscaled, unit): (u32, u32, i32),
    is_scaled: fn(i32) -> bool,
    t: R,
    b: R,
    o: i32,
) -> Result<u32, String> {
    let (rt, rn) = (zr(t)?, spr(b)?);
    if is_scaled(o) {
        return Ok(scaled | ((o / unit) as u32) << 10 | rn << 5 | rt);
    }
    if (-256..=255).contains(&o) {
        return Ok(unscaled | ((o & 0x1ff) as u32) << 12 | rn << 5 | rt);
    }
    Err(format!("offset {o} is not encodable"))
}

/// A load or store with only the scaled form: a non-negative multiple of `unit` up to 4095
/// units.
fn scaled_only(base: u32, unit: i32, t: R, b: R, o: i32) -> Result<u32, String> {
    if o < 0 || o % unit != 0 || o / unit > 4095 {
        return Err(format!(
            "offset {o} is not a multiple of {unit} up to {}",
            4095 * unit
        ));
    }
    Ok(base | ((o / unit) as u32) << 10 | spr(b)? << 5 | zr(t)?)
}

/// An instruction as an error names it: a load or store by its registers (its text would
/// name `ldur` for an offset `ldur` cannot hold, and print an offset `ldr w` or `ldrh` cannot
/// hold as if it were a form), any other by its text.
fn shown(a: &A) -> String {
    match a {
        A::Ldr(t, b, _)
        | A::Str(t, b, _)
        | A::Ldrb(t, b, _)
        | A::Strb(t, b, _)
        | A::LdrW(t, b, _)
        | A::Ldrh(t, b, _)
        | A::StrW(t, b, _) => {
            format!("a load or store of {} from {}", reg(*t), reg(*b))
        }
        _ => text(a),
    }
}

/// A load or store that writes its base back may not also transfer the base register
/// (the architecture leaves the result unpredictable).
fn writeback_base(transfer: &[R], b: R) -> Result<(), String> {
    if b != R::Sp && transfer.contains(&b) {
        return Err("the base is also a transfer register".to_string());
    }
    Ok(())
}

/// `str` pre-indexed or `ldr` post-indexed: a 9-bit signed offset.
fn indexed(base: u32, t: R, b: R, o: i32) -> Result<u32, String> {
    if !(-256..=255).contains(&o) {
        return Err(format!("offset {o} is not in -256..=255"));
    }
    writeback_base(&[t], b)?;
    Ok(base | ((o & 0x1ff) as u32) << 12 | spr(b)? << 5 | zr(t)?)
}

/// `stp` pre-indexed or `ldp` post-indexed: a multiple of 8 in -512..=504.
fn pair(base: u32, t: R, u: R, b: R, o: i32) -> Result<u32, String> {
    if o % 8 != 0 || !(-512..=504).contains(&o) {
        return Err(format!("offset {o} is not a multiple of 8 in -512..=504"));
    }
    writeback_base(&[t, u], b)?;
    Ok(base | (((o / 8) & 0x7f) as u32) << 15 | zr(u)? << 10 | spr(b)? << 5 | zr(t)?)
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
        A::Add(d, n, m) => addsub(0x8b00_0000, false, *d, *n, *m)?,
        A::Sub(d, n, m) => addsub(0xcb00_0000, false, *d, *n, *m)?,
        A::Adds(d, n, m) => addsub(0xab00_0000, true, *d, *n, *m)?,
        A::Subs(d, n, m) => addsub(0xeb00_0000, true, *d, *n, *m)?,
        // `sub d, xzr, s` and `subs d, xzr, s`
        A::Neg(d, s) => 0xcb00_03e0 | zr(*s)? << 16 | zr(*d)?,
        A::Negs(d, s) => 0xeb00_03e0 | zr(*s)? << 16 | zr(*d)?,
        // `subs xzr, n, m`
        A::Cmp(n, m) => addsub(0xeb00_0000, true, R::Xzr, *n, *m)?,
        // `csinc d, xzr, xzr, !c`
        A::Cset(d, c) => 0x9a9f_07e0 | (cond(*c) ^ 1) << 12 | zr(*d)?,
        A::And(d, n, m) => three(0x8a00_0000, *d, *n, *m)?,
        A::Orr(d, n, m) => three(0xaa00_0000, *d, *n, *m)?,
        A::Eor(d, n, m) => three(0xca00_0000, *d, *n, *m)?,
        // `madd d, n, m, xzr`
        A::Mul(d, n, m) => three(0x9b00_7c00, *d, *n, *m)?,
        A::Smulh(d, n, m) => three(0x9b40_7c00, *d, *n, *m)?,
        A::Umulh(d, n, m) => three(0x9bc0_7c00, *d, *n, *m)?,
        A::Sdiv(d, n, m) => three(0x9ac0_0c00, *d, *n, *m)?,
        A::Udiv(d, n, m) => three(0x9ac0_0800, *d, *n, *m)?,
        A::Msub(d, n, m, a) => three(0x9b00_8000, *d, *n, *m)? | zr(*a)? << 10,
        A::Lsl(d, s, n) => bitfield(0xd340_0000, *d, *s, *n, true)?,
        A::Lsr(d, s, n) => bitfield(0xd340_0000, *d, *s, *n, false)?,
        A::Asr(d, s, n) => bitfield(0x9340_0000, *d, *s, *n, false)?,
        A::Ldr(t, b, o) => mem(
            (0xf940_0000, 0xf840_0000, 8),
            scaled_word_offset,
            *t,
            *b,
            *o,
        )?,
        A::Str(t, b, o) => mem(
            (0xf900_0000, 0xf800_0000, 8),
            scaled_word_offset,
            *t,
            *b,
            *o,
        )?,
        A::Ldrb(t, b, o) => mem(
            (0x3940_0000, 0x3840_0000, 1),
            scaled_byte_offset,
            *t,
            *b,
            *o,
        )?,
        A::Strb(t, b, o) => mem(
            (0x3900_0000, 0x3800_0000, 1),
            scaled_byte_offset,
            *t,
            *b,
            *o,
        )?,
        A::Sxtw(d, s) => 0x9340_7c00 | zr(*s)? << 5 | zr(*d)?,
        A::LdrW(t, b, o) => scaled_only(0xb940_0000, 4, *t, *b, *o)?,
        A::Ldrh(t, b, o) => scaled_only(0x7940_0000, 2, *t, *b, *o)?,
        A::StrW(t, b, o) => scaled_only(0xb900_0000, 4, *t, *b, *o)?,
        // `ldr r, [r, #0]`: the scaled low bits are filled in after layout
        A::LdrGot(R::Xzr, _) => return Err("xzr is not allowed here".to_string()),
        A::LdrGot(r, _) => 0xf940_0000 | zr(*r)? << 5 | zr(*r)?,
        A::StrPre(t, b, o) => indexed(0xf800_0c00, *t, *b, *o)?,
        A::LdrPost(t, b, o) => indexed(0xf840_0400, *t, *b, *o)?,
        A::StpPre(t, u, b, o) => pair(0xa980_0000, *t, *u, *b, *o)?,
        // a load into one register twice is unpredictable (`xzr` included)
        A::LdpPost(t, u, ..) if t == u => return Err("a load pair names one register twice".into()),
        A::LdpPost(t, u, b, o) => pair(0xa8c0_0000, *t, *u, *b, *o)?,
        A::Blr(R::Xzr) => return Err("xzr is not allowed here".to_string()),
        A::Blr(r) => 0xd63f_0000 | zr(*r)? << 5,
        A::Ret => 0xd65f_03c0,
        A::Svc => 0xd400_0001,
        // `adrp d, 0` and `add d, n, #0`: the address bits are filled in after layout
        A::Adrp(R::Xzr, _) => return Err("xzr is not allowed here".to_string()),
        A::Adrp(d, _) => 0x9000_0000 | zr(*d)?,
        // objdump prints `add x0, sp, #0` as `mov`, so `sp` is refused (the lowering adds a
        // symbol's low bits to a scratch register only)
        A::AddLo(R::Sp, ..) | A::AddLo(_, R::Sp, _) => {
            return Err("sp is not allowed here".to_string());
        }
        A::AddLo(d, n, _) => 0x9100_0000 | spr(*n)? << 5 | spr(*d)?,
        A::B(_)
        | A::Bl(_)
        | A::Bcc(..)
        | A::Cbz(..)
        | A::Cbnz(..)
        | A::Label(_)
        | A::Comment(_) => {
            unreachable!("handled by encode")
        }
    })
}
