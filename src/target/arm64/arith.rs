//! The number routines `Num` multiplication, division and remainder call, written in `A`.
//!
//! Each takes `a` (`x0`) and `b` (`x1`) and returns the result in `x0` and a status in `x9`:
//! 0 ok, 1 out of range, 2 divide by zero. They keep `x1` and clobber only `x9`-`x17`
//! (and `x0`, the result).

use super::inst::A;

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
