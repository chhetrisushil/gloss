//! The arm64 number helpers (multiply, divide, remainder). Task 8 writes them; the lowering
//! calls them through `call`.

use super::inst::A;

/// The prefix of every helper label; an IR function may not start with it.
pub const PREFIX: &str = "arm64.";
pub const MULTIPLY: &str = "arm64.multiply_number";
pub const DIVIDE: &str = "arm64.divide_number";
pub const REMAINDER: &str = "arm64.remainder_number";

/// Appends the call of the helper `name` (one of `MULTIPLY`, `DIVIDE`, `REMAINDER`): `x0` and
/// `x1` in, the result in `x0`, the status in `x9` (0 ok, 1 out of range, 2 divide by zero),
/// `x1` kept and only `x9`-`x17` clobbered (ruling P10). Task 8 replaces the body.
pub fn call(name: &str, out: &mut Vec<A>) -> Result<(), String> {
    let _ = (name, out);
    Err("arm64 number helpers arrive in task 8".to_string())
}
