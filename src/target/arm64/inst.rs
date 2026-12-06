//! Typed arm64 instructions and their text, as GNU objdump prints the same bytes (branches and
//! data addresses are written symbolically, as the x86-64 listing writes them).

use crate::target::Sym;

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
    AddI(R, R, u16),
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
    /// `ldr` when `scaled_word_offset` holds, else `ldur`.
    Ldr(R, R, i32),
    Str(R, R, i32),
    /// `ldrb` when `scaled_byte_offset` holds, else `ldurb`.
    Ldrb(R, R, i32),
    Strb(R, R, i32),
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
