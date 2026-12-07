//! The arm64 macOS lowering of the system primitives: calls into `libSystem`. Only the
//! import list is here so far; the primitives come with the shims (tasks 6 to 10).

use super::inst::{A, Cc, R};
use crate::ir::Prim;
use crate::target::Sym;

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

/// macOS's `ELOOP`, and Linux's, which is what `ir::LINK` names.
const ELOOP_MACOS: u16 = 62;
const ELOOP_LINUX: u16 = 40;

fn x(n: u8) -> R {
    R::X(n)
}

/// Calls the `libSystem` function `name` through its `__got` slot (B6). No comment: the listing
/// names the call from the `Sym::Import` of the `ldr` (R10).
pub fn call(name: &'static str, out: &mut Vec<A>) {
    debug_assert!(IMPORTS.contains(&name), "{name} is not in IMPORTS");
    let sym = Sym::Import(name);
    out.extend([
        A::Adrp(x(16), sym.clone()),
        A::LdrGot(x(16), sym),
        A::Blr(x(16)),
    ]);
}

/// The tail after a call whose failure value is -1 (`cmn x0, #1` is `adds xzr, x0, #1`): any
/// other value stays; -1 becomes `-errno`, with macOS's `ELOOP` as Linux's (B7).
pub fn errno(unique: &str, out: &mut Vec<A>) {
    let (keep, done) = (format!("{unique}_keep"), format!("{unique}_done"));
    out.extend([A::AddsI(R::Xzr, x(0), 1), A::Bcc(Cc::Ne, done.clone())]);
    call("__error", out);
    out.extend([
        A::LdrW(x(0), x(0), 0),
        A::CmpI(x(0), ELOOP_MACOS),
        A::Bcc(Cc::Ne, keep.clone()),
        A::MovZ(x(0), ELOOP_LINUX, 0),
        A::Label(keep),
        A::Neg(x(0), x(0)),
        A::Label(done),
    ]);
}

fn pop(n: u8, out: &mut Vec<A>) {
    out.push(A::LdrPost(x(n), R::Sp, 16));
}

/// Appends the lowering of one primitive, as `linux::system` does. `x1` lives in `x19` (callee
/// saved) across the calls. The rest are not written yet.
pub fn system(prim: Prim, unique: &str, out: &mut Vec<A>) -> Result<(), String> {
    match prim {
        Prim::Write => transfer("write", unique, out),
        Prim::Read => transfer("read", unique, out),
        Prim::Exit => {
            pop(0, out);
            call("_exit", out);
        }
        Prim::StackTop => {
            out.push(A::MovR(x(19), x(1)));
            call("pthread_self", out);
            call("pthread_get_stackaddr_np", out);
            out.push(A::MovR(x(1), x(19)));
        }
        _ => return Err(format!("{prim:?} is not yet lowered for arm64 macOS")),
    }
    Ok(())
}

/// `write` or `read` (fd, buffer, length), which return `ssize_t`.
fn transfer(name: &'static str, unique: &str, out: &mut Vec<A>) {
    out.push(A::MovR(x(19), x(1)));
    for r in [2, 1, 0] {
        pop(r, out);
    }
    call(name, out);
    errno(unique, out);
    out.push(A::MovR(x(1), x(19)));
}
