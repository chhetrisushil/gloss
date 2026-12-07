//! The arm64 macOS lowering of the system primitives: calls into `libSystem`. It holds the
//! import list (the `__got` slots), the call sequence (`call`), the shared `-1` to `-errno` tail
//! (`errno`) and the shims built on them (`system`); not every primitive is lowered yet.

use super::inst::{A, Cc, R};
use super::linux::imm;
use crate::ir::{OpenMode, Prim};
use crate::target::Sym;

/// The `libSystem` functions every executable binds, in the order of the `__got` slots. The
/// Mach-O writer adds the leading `_` to each name (`_exit` becomes `__exit`).
pub const IMPORTS: [&str; 19] = [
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
    // Last, so no earlier slot moves: `Open(Probe)` is an `fstatat` (R1).
    "fstatat",
];

const RLIMIT_STACK: i64 = 3;
const PROT_READ_WRITE: i64 = 3;
/// `MAP_PRIVATE | MAP_ANON`.
const MAP_PRIVATE_ANON: i64 = 0x1002;
/// macOS's `ELOOP`, and Linux's, which is what `ir::LINK` names.
const ELOOP_MACOS: u16 = 62;
const ELOOP_LINUX: u16 = 40;

const O_WRONLY: i64 = 1;
const O_CREAT: i64 = 0x200;
const O_TRUNC: i64 = 0x400;
const O_DIRECTORY: i64 = 0x10_0000;
const O_CLOEXEC: i64 = 0x100_0000;
const O_NOFOLLOW_ANY: i64 = 0x2000_0000;
/// `ir::CWD` is -100; it becomes `AT_FDCWD` (-2), `movn x0, #1` (B8).
const CWD: u16 = 100;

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
        Prim::Map => map(unique, out),
        Prim::StackSize => stack_size(unique, out),
        Prim::StackTop => {
            out.push(A::MovR(x(19), x(1)));
            call("pthread_self", out);
            call("pthread_get_stackaddr_np", out);
            out.push(A::MovR(x(1), x(19)));
        }
        Prim::Open(mode) if mode != OpenMode::Probe => open(mode, unique, out),
        _ => return Err(format!("{prim:?} is not yet lowered for arm64 macOS")),
    }
    Ok(())
}

/// B8: `x0` equal to `ir::CWD` (-100) becomes `AT_FDCWD` (-2).
fn folder(unique: &str, out: &mut Vec<A>) {
    let skip = format!("{unique}_cwd");
    out.extend([
        A::AddsI(R::Xzr, x(0), CWD),
        A::Bcc(Cc::Ne, skip.clone()),
        A::MovN(x(0), 1, 0),
        A::Label(skip),
    ]);
}

/// `openat(folder, path, flags[, mode])`. `Create`'s mode is variadic, so on Apple arm64 it is
/// a stack word (B6).
fn open(mode: OpenMode, unique: &str, out: &mut Vec<A>) {
    let flags = O_NOFOLLOW_ANY | O_CLOEXEC;
    let flags = match mode {
        OpenMode::Folder => flags | O_DIRECTORY,
        OpenMode::Create => flags | O_WRONLY | O_CREAT | O_TRUNC,
        _ => flags,
    };
    let create = mode == OpenMode::Create;
    out.push(A::MovR(x(19), x(1)));
    if create {
        pop(9, out);
    }
    pop(1, out);
    pop(0, out);
    folder(unique, out);
    imm(2, flags, out);
    if create {
        out.extend([A::SubI(R::Sp, R::Sp, 16), A::Str(x(9), R::Sp, 0)]);
    }
    call("openat", out);
    if create {
        out.push(A::AddI(R::Sp, R::Sp, 16));
    }
    out.push(A::Sxtw(x(0), x(0)));
    errno(unique, out);
    out.push(A::MovR(x(1), x(19)));
}

/// `mmap(0, len, PROT_READ|PROT_WRITE, MAP_PRIVATE|MAP_ANON, -1, 0)`; `MAP_FAILED` gives 0.
fn map(unique: &str, out: &mut Vec<A>) {
    let mapped = format!("{unique}_mapped");
    out.push(A::MovR(x(19), x(1)));
    pop(1, out);
    for (r, v) in [
        (0, 0),
        (2, PROT_READ_WRITE),
        (3, MAP_PRIVATE_ANON),
        (4, -1),
        (5, 0),
    ] {
        imm(r, v, out);
    }
    call("mmap", out);
    out.extend([
        A::AddsI(R::Xzr, x(0), 1),
        A::Bcc(Cc::Ne, mapped.clone()),
        A::MovZ(x(0), 0, 0),
        A::Label(mapped),
        A::MovR(x(1), x(19)),
    ]);
}

/// `getrlimit(RLIMIT_STACK, &block)` into 16 bytes of stack: `rlim_cur`, with `RLIM_INFINITY`
/// (`0x7fffffffffffffff`) as -1 and a failure as `-errno`.
fn stack_size(unique: &str, out: &mut Vec<A>) {
    let (ok, fin) = (format!("{unique}_ok"), format!("{unique}_fin"));
    out.extend([A::MovR(x(19), x(1)), A::SubI(R::Sp, R::Sp, 16)]);
    imm(0, RLIMIT_STACK, out);
    out.push(A::MovSp(x(1), R::Sp));
    call("getrlimit", out);
    // The raw result decides: 0 reads `rlim_cur`, anything else is the errno path.
    out.extend([A::Sxtw(x(0), x(0)), A::Cbz(x(0), ok.clone())]);
    errno(unique, out);
    out.extend([
        A::B(fin.clone()),
        A::Label(ok),
        A::Ldr(x(0), R::Sp, 0),
        // `~0 >> 1`: the 64-bit value `imm` cannot build.
        A::MovN(x(9), 0, 0),
        A::Lsr(x(9), x(9), 1),
        A::Cmp(x(0), x(9)),
        A::Bcc(Cc::Ne, fin.clone()),
        A::MovN(x(0), 0, 0),
        A::Label(fin),
        A::AddI(R::Sp, R::Sp, 16),
        A::MovR(x(1), x(19)),
    ]);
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
