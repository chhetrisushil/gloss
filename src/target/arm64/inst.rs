//! Typed arm64 instructions and their text, as GNU objdump prints the same bytes (branches and
//! data addresses are written symbolically, as the x86-64 listing writes them).

use crate::target::{Sym, sym};

/// A 64-bit register: `x0`..`x30`, the stack pointer, or the zero register.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum R {
    X(u8),
    Sp,
    Xzr,
}

/// A condition code. `Hs` and `Lo` are objdump's `cs` and `cc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cc {
    Eq,
    Ne,
    Hs,
    Lo,
    Mi,
    Pl,
    Vs,
    Vc,
    Hi,
    Ls,
    Ge,
    Lt,
    Gt,
    Le,
}

/// One arm64 instruction. Shifts of the `Mov*` forms are 0, 16, 32 or 48.
#[derive(Clone, Debug, PartialEq)]
pub enum A {
    MovZ(R, u16, u8),
    MovN(R, u16, u8),
    MovK(R, u16, u8),
    MovR(R, R),
    MovSp(R, R),
    /// `add d, n, #v`. The architecture's immediate is 12 bits, or 12 bits shifted left by 12;
    /// this encoder takes the unshifted form only, 0..=4095 (larger values are an `Err`, so
    /// the lowering sends them through `x16`).
    AddI(R, R, u16),
    /// `sub d, n, #v`, with the immediates of `AddI`.
    SubI(R, R, u16),
    AddsI(R, R, u16),
    SubsI(R, R, u16),
    Add(R, R, R),
    Sub(R, R, R),
    Adds(R, R, R),
    Subs(R, R, R),
    Neg(R, R),
    Negs(R, R),
    And(R, R, R),
    Orr(R, R, R),
    Eor(R, R, R),
    Mul(R, R, R),
    Smulh(R, R, R),
    Umulh(R, R, R),
    Sdiv(R, R, R),
    Udiv(R, R, R),
    Msub(R, R, R, R),
    Lsl(R, R, u8),
    Lsr(R, R, u8),
    Asr(R, R, u8),
    Cmp(R, R),
    CmpI(R, u16),
    Cset(R, Cc),
    /// `ldr` when `scaled_word_offset` holds, else `ldur`. The encoder accepts only a scaled
    /// offset (a non-negative multiple of 8 up to 32760) or one in -256..=255; any other offset
    /// (such as 12 000 000, or 300 that is not a multiple of 8) is an `Err`, so the lowering
    /// moves it through a scratch register first.
    Ldr(R, R, i32),
    /// `str` or `stur`, with the same encodable offsets as `Ldr`.
    Str(R, R, i32),
    /// `ldrb` when `scaled_byte_offset` holds, else `ldurb`.
    Ldrb(R, R, i32),
    Strb(R, R, i32),
    /// `sxtw d, w(s)`: the low 32 bits sign-extended.
    Sxtw(R, R),
    /// A 32-bit load, zero-extended; the offset is a multiple of 4 in 0..=16380 (else `Err`).
    LdrW(R, R, i32),
    /// A 16-bit load, zero-extended; the offset is a multiple of 2 in 0..=8190 (else `Err`).
    Ldrh(R, R, i32),
    /// A 32-bit store, with the offsets of `LdrW`.
    StrW(R, R, i32),
    /// `ldr r, [r, #:lo12:sym]`: loads the 8-byte `__got` slot of `sym`, the base being the
    /// destination. The offset is left zero for `RefKind::Lo12Scaled8`.
    LdrGot(R, Sym),
    StrPre(R, R, i32),
    LdrPost(R, R, i32),
    StpPre(R, R, R, i32),
    LdpPost(R, R, R, i32),
    Adrp(R, Sym),
    AddLo(R, R, Sym),
    B(String),
    Bl(String),
    Bcc(Cc, String),
    Cbz(R, String),
    Cbnz(R, String),
    Blr(R),
    Ret,
    Svc,
    Label(String),
    Comment(String),
}

/// Whether a 64-bit load or store at `offset` uses the scaled form (`ldr`, `str`): a
/// non-negative multiple of 8 up to 32760. Every other offset is the unscaled `ldur`, `stur`.
pub fn scaled_word_offset(offset: i32) -> bool {
    (0..=32760).contains(&offset) && offset % 8 == 0
}

/// Whether a byte load or store at `offset` uses the scaled form (`ldrb`, `strb`): 0 to 4095.
pub fn scaled_byte_offset(offset: i32) -> bool {
    (0..=4095).contains(&offset)
}

/// Prints one instruction.
pub fn text(a: &A) -> String {
    match a {
        A::MovZ(d, v, s) => mov_wide(*d, *v, *s, false),
        A::MovN(d, v, s) => mov_wide(*d, *v, *s, true),
        A::MovK(d, v, 0) => format!("movk {}, #{v:#x}", reg(*d)),
        A::MovK(d, v, s) => format!("movk {}, #{v:#x}, lsl #{s}", reg(*d)),
        // `add d, s, #0` names `sp` for the alias; with neither, objdump prints the `add`.
        A::MovSp(d, s) if *d != R::Sp && *s != R::Sp => {
            format!("add {}, {}, #0x0", reg(*d), reg(*s))
        }
        A::MovR(d, s) | A::MovSp(d, s) => format!("mov {}, {}", reg(*d), reg(*s)),
        // objdump prints `add x0, sp, #0` (and every `add` of 0 that touches sp) as `mov`.
        A::AddI(d, n, 0) if *d == R::Sp || *n == R::Sp => {
            format!("mov {}, {}", reg(*d), reg(*n))
        }
        A::AddI(d, n, v) => format!("add {}, {}, #{v:#x}", reg(*d), reg(*n)),
        A::SubI(d, n, v) => format!("sub {}, {}, #{v:#x}", reg(*d), reg(*n)),
        // objdump prints `adds`/`subs` into `xzr` as `cmn`/`cmp`.
        A::AddsI(R::Xzr, n, v) => format!("cmn {}, #{v:#x}", reg(*n)),
        A::SubsI(R::Xzr, n, v) => format!("cmp {}, #{v:#x}", reg(*n)),
        A::AddsI(d, n, v) => format!("adds {}, {}, #{v:#x}", reg(*d), reg(*n)),
        A::SubsI(d, n, v) => format!("subs {}, {}, #{v:#x}", reg(*d), reg(*n)),
        A::Add(d, n, m) => three("add", *d, *n, *m),
        // `sub d, xzr, m` is `neg`, `subs d, xzr, m` is `negs`.
        A::Sub(d, R::Xzr, m) => format!("neg {}, {}", reg(*d), reg(*m)),
        A::Sub(d, n, m) => three("sub", *d, *n, *m),
        A::Adds(R::Xzr, n, m) => format!("cmn {}, {}", reg(*n), reg(*m)),
        A::Adds(d, n, m) => three("adds", *d, *n, *m),
        A::Subs(R::Xzr, n, m) => format!("cmp {}, {}", reg(*n), reg(*m)),
        A::Subs(d, R::Xzr, m) => format!("negs {}, {}", reg(*d), reg(*m)),
        A::Subs(d, n, m) => three("subs", *d, *n, *m),
        A::Neg(d, s) => format!("neg {}, {}", reg(*d), reg(*s)),
        // `subs xzr, xzr, s` is `cmp xzr, s`.
        A::Negs(R::Xzr, s) => format!("cmp xzr, {}", reg(*s)),
        A::Negs(d, s) => format!("negs {}, {}", reg(*d), reg(*s)),
        A::And(d, n, m) => three("and", *d, *n, *m),
        // `orr d, xzr, m` is `mov`.
        A::Orr(d, R::Xzr, m) => format!("mov {}, {}", reg(*d), reg(*m)),
        A::Orr(d, n, m) => three("orr", *d, *n, *m),
        A::Eor(d, n, m) => three("eor", *d, *n, *m),
        A::Mul(d, n, m) => three("mul", *d, *n, *m),
        A::Smulh(d, n, m) => three("smulh", *d, *n, *m),
        A::Umulh(d, n, m) => three("umulh", *d, *n, *m),
        A::Sdiv(d, n, m) => three("sdiv", *d, *n, *m),
        A::Udiv(d, n, m) => three("udiv", *d, *n, *m),
        // `msub d, n, m, xzr` is `mneg`.
        A::Msub(d, n, m, R::Xzr) => three("mneg", *d, *n, *m),
        A::Msub(d, n, m, a) => format!("msub {}, {}, {}, {}", reg(*d), reg(*n), reg(*m), reg(*a)),
        // `lsl #0` is `ubfm #0, #63`, which objdump prints as `lsr #0`.
        A::Lsl(d, s, 0) => format!("lsr {}, {}, #0", reg(*d), reg(*s)),
        A::Lsl(d, s, n) => format!("lsl {}, {}, #{n}", reg(*d), reg(*s)),
        A::Lsr(d, s, n) => format!("lsr {}, {}, #{n}", reg(*d), reg(*s)),
        A::Asr(d, s, n) => format!("asr {}, {}, #{n}", reg(*d), reg(*s)),
        A::Cmp(n, m) => format!("cmp {}, {}", reg(*n), reg(*m)),
        A::CmpI(n, v) => format!("cmp {}, #{v:#x}", reg(*n)),
        A::Cset(d, c) => format!("cset {}, {}", reg(*d), cc(*c)),
        A::Ldr(t, b, o) => mem_op("ldr", "ldur", scaled_word_offset(*o), reg(*t), *b, *o),
        A::Str(t, b, o) => mem_op("str", "stur", scaled_word_offset(*o), reg(*t), *b, *o),
        A::Ldrb(t, b, o) => mem_op("ldrb", "ldurb", scaled_byte_offset(*o), wreg(*t), *b, *o),
        A::Strb(t, b, o) => mem_op("strb", "sturb", scaled_byte_offset(*o), wreg(*t), *b, *o),
        A::Sxtw(d, s) => format!("sxtw {}, {}", reg(*d), wreg(*s)),
        A::LdrW(t, b, o) => mem_op("ldr", "ldr", true, wreg(*t), *b, *o),
        A::Ldrh(t, b, o) => mem_op("ldrh", "ldrh", true, wreg(*t), *b, *o),
        A::StrW(t, b, o) => mem_op("str", "str", true, wreg(*t), *b, *o),
        A::LdrGot(t, s) => format!("ldr {}, [{}, {}]", reg(*t), reg(*t), sym(s)),
        A::StrPre(t, b, o) => format!("str {}, [{}, #{o}]!", reg(*t), reg(*b)),
        A::LdrPost(t, b, o) => format!("ldr {}, [{}], #{o}", reg(*t), reg(*b)),
        A::StpPre(t, u, b, o) => format!("stp {}, {}, [{}, #{o}]!", reg(*t), reg(*u), reg(*b)),
        A::LdpPost(t, u, b, o) => format!("ldp {}, {}, [{}], #{o}", reg(*t), reg(*u), reg(*b)),
        A::Adrp(d, s) => format!("adrp {}, {}", reg(*d), sym(s)),
        A::AddLo(d, n, s) => format!("add {}, {}, :lo12:{}", reg(*d), reg(*n), sym(s)),
        A::B(l) => format!("b {l}"),
        A::Bl(l) => format!("bl {l}"),
        A::Bcc(c, l) => format!("b.{} {l}", cc(*c)),
        A::Cbz(r, l) => format!("cbz {}, {l}", reg(*r)),
        A::Cbnz(r, l) => format!("cbnz {}, {l}", reg(*r)),
        A::Blr(r) => format!("blr {}", reg(*r)),
        A::Ret => "ret".to_string(),
        A::Svc => "svc #0x0".to_string(),
        A::Label(l) => format!("{l}:"),
        A::Comment(c) => format!("; {c}"),
    }
}

fn three(op: &str, d: R, n: R, m: R) -> String {
    format!("{op} {}, {}, {}", reg(d), reg(n), reg(m))
}

/// objdump prints `movz` and `movn` as `mov` of the whole value, except a zero chunk that is
/// shifted, which it prints as written.
fn mov_wide(d: R, v: u16, s: u8, not: bool) -> String {
    if v == 0 && s != 0 {
        let op = if not { "movn" } else { "movz" };
        return format!("{op} {}, #0x0, lsl #{s}", reg(d));
    }
    // A shift of 64 or more is not encodable, but the text of it must not panic.
    let value = u64::from(v).checked_shl(u32::from(s)).unwrap_or(0);
    let value = if not { !value } else { value };
    format!("mov {}, #{value:#x}", reg(d))
}

fn mem_op(scaled: &str, unscaled: &str, is_scaled: bool, t: String, b: R, o: i32) -> String {
    let op = if is_scaled { scaled } else { unscaled };
    match o {
        0 => format!("{op} {t}, [{}]", reg(b)),
        _ => format!("{op} {t}, [{}, #{o}]", reg(b)),
    }
}

fn cc(c: Cc) -> &'static str {
    match c {
        Cc::Eq => "eq",
        Cc::Ne => "ne",
        Cc::Hs => "cs",
        Cc::Lo => "cc",
        Cc::Mi => "mi",
        Cc::Pl => "pl",
        Cc::Vs => "vs",
        Cc::Vc => "vc",
        Cc::Hi => "hi",
        Cc::Ls => "ls",
        Cc::Ge => "ge",
        Cc::Lt => "lt",
        Cc::Gt => "gt",
        Cc::Le => "le",
    }
}

pub(super) fn reg(r: R) -> String {
    match r {
        R::X(n) => format!("x{n}"),
        R::Sp => "sp".to_string(),
        R::Xzr => "xzr".to_string(),
    }
}

fn wreg(r: R) -> String {
    match r {
        R::X(n) => format!("w{n}"),
        R::Sp => "wsp".to_string(),
        R::Xzr => "wzr".to_string(),
    }
}
