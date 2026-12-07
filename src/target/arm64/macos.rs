//! The arm64 macOS lowering of the system primitives: calls into `libSystem`. Only the
//! import list is here so far; the primitives come with the shims (tasks 6 to 10).

use super::inst::A;
use crate::ir::Prim;

/// The `libSystem` functions every executable binds, in the order of the `__got` slots. The
/// Mach-O writer adds the leading `_` to each name (`_exit` becomes `__exit`).
pub const IMPORTS: [&str; 18] = [
    "write",
    "read",
    "mmap",
    "_exit",
    "getrlimit",
    "openat",
    "close",
    "fcntl",
    "fsync",
    "fstat",
    "fchmod",
    "renameat",
    "fork",
    "waitpid",
    "signal",
    "__error",
    "pthread_self",
    "pthread_get_stackaddr_np",
];

/// Appends the lowering of one primitive, as `linux::system` does. Not written yet.
pub fn system(prim: Prim, _unique: &str, _out: &mut Vec<A>) -> Result<(), String> {
    Err(format!("{prim:?} is not yet lowered for arm64 macOS"))
}
