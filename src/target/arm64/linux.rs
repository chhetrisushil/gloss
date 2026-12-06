//! The arm64 Linux system-call wrappers behind `Inst::System`. Task 9 writes them.

use super::inst::A;
use crate::ir::Prim;

/// Appends the lowering of one primitive (ruling P11): the arguments were pushed left to right,
/// `System` pops them and leaves the result in `x0`, and `x1` is kept. `unique` makes this
/// function's labels distinct from every other's. Task 9 replaces the body.
pub fn system(prim: Prim, unique: &str, out: &mut Vec<A>) -> Result<(), String> {
    let _ = (prim, unique, out);
    Err("arm64 Linux primitives arrive in task 9".to_string())
}
