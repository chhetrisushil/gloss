//! Reference counts: `retain` adds one to a block's count. A text constant is `IMMORTAL` and
//! never written, since it is in read-only data.

use super::asm::Asm;
use super::copy::load;
use super::core::IMMORTAL;
use crate::ir::Cond::Eq;
use crate::ir::Reg::{A, B};
use crate::ir::{Function, HEADER, Inst::*, Shift};

/// `retain(value)`: adds one to the count of the block, unless the value is 0 or `IMMORTAL`.
/// A leaf: it calls nothing (D70).
fn retain() -> Function {
    let mut s = Asm::default();
    let done = s.label();
    s.i(LoadArg(A, 1));
    s.i(Const(B, 0));
    s.jump_if(Eq, done);
    load(&mut s, A, A, -(HEADER as i32));
    s.i(Shift(Shift::Left, 32));
    s.i(Shift(Shift::RightLogical, 32));
    s.i(Const(B, IMMORTAL));
    s.jump_if(Eq, done);
    s.i(LoadArg(B, 1));
    load(&mut s, A, B, -(HEADER as i32));
    s.i(AddImm(A, 1));
    s.i(Store {
        base: B,
        offset: -(HEADER as i32),
        from: A,
    });
    s.i(Mark(done));
    s.finish("retain", 1, 0)
}

pub(super) fn routines() -> Vec<Function> {
    vec![retain()]
}
