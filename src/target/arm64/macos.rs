//! The arm64 macOS lowering of the system primitives: calls into `libSystem`. It holds the
//! import list (the `__got` slots), the call sequence (`call`), the shared `-1` to `-errno` tail
//! (`errno`) and the shims built on them (`system`).

use super::inst::{A, Cc, R};
use super::linux::imm;
use super::macos_path as path;
use crate::ir::{Global, OpenMode, Prim};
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
/// macOS's `SIGCHLD`.
const SIGCHLD: i64 = 20;
const PROT_READ_WRITE: i64 = 3;
/// `MAP_PRIVATE | MAP_ANON`.
const MAP_PRIVATE_ANON: i64 = 0x1002;
/// macOS's `ELOOP`, and Linux's, which is what `ir::LINK` names.
const ELOOP_MACOS: u16 = 62;
const ELOOP_LINUX: u16 = 40;

const F_FULLFSYNC: i64 = 51;
const O_WRONLY: i64 = 1;
const O_CREAT: i64 = 0x200;
const O_TRUNC: i64 = 0x400;
const O_DIRECTORY: i64 = 0x10_0000;
const O_CLOEXEC: i64 = 0x100_0000;
const O_NOFOLLOW_ANY: i64 = 0x2000_0000;
/// `AT_SYMLINK_NOFOLLOW_ANY`: `fstatat` refuses a link anywhere before the last component.
const AT_SYMLINK_NOFOLLOW_ANY: i64 = 0x800;
const STAT_SIZE: u16 = 144;
/// `struct stat`'s `st_mode`, a `u16`.
const ST_MODE: i32 = 4;
const PERMISSION_BITS: i64 = 0o777;
/// What `Open(Probe)` gives (R1, R12): a pseudo-descriptor above every real one, plus the
/// permission bits. `Mode` and `Close` recognise any value at or above it with no call. Its low
/// 32 bits are a negative `int`, so a stray use in a real call gives EBADF, not a real descriptor.
const PROBE_FD: u64 = 0x1_8000_0000;

/// `r = PROBE_FD`: `movz r, #1, lsl #32` then `movk r, #0x8000, lsl #16`.
fn probe_fd(r: u8, out: &mut Vec<A>) {
    out.extend([
        A::MovZ(x(r), (PROBE_FD >> 32) as u16, 32),
        A::MovK(x(r), (PROBE_FD >> 16) as u16, 16),
    ]);
}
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

/// R17: refuses the path in `from` (it goes to `x10`) when it leaves its folder, jumping to the
/// shim's `_esc` label with -18 in `x10`.
fn escape_check(from: u8, unique: &str, out: &mut Vec<A>) {
    out.push(A::MovR(x(10), x(from)));
    path::check(&format!("{unique}_esc"), out);
}

/// The end of a shim with `escape_check`s: the normal flow skips the escape's result, -18.
fn escape_tail(unique: &str, out: &mut Vec<A>) {
    out.extend([
        A::B(format!("{unique}_out")),
        A::Label(format!("{unique}_esc")),
        A::MovR(x(0), x(10)),
        A::Label(format!("{unique}_out")),
    ]);
}

fn pop(n: u8, out: &mut Vec<A>) {
    out.push(A::LdrPost(x(n), R::Sp, 16));
}

/// The entry code of `_start` (B12). dyld calls it as `main(argc, argv, ..)`: `x0` = argc, `x1` =
/// argv. It reserves `16 * ceil((argc + 4) / 2)` bytes below `sp` and builds the Linux-shaped
/// block there: argc, the argc argv pointers, argv's NULL, a NULL ending envp and a 0
/// `AT_NULL`. The block's address, which is also the new `sp`, goes to `EntrySp`.
pub fn entry(out: &mut Vec<A>) {
    let (copy, done) = ("_start_args".to_string(), "_start_args_done".to_string());
    out.extend([
        // argc is an `int`: the upper half of x0 is undefined, so zero-extend it first (R13).
        A::Lsl(x(0), x(0), 32),
        A::Lsr(x(0), x(0), 32),
        // x9 = (8 * (argc + 4) + 15) & -16
        A::AddI(x(9), x(0), 4),
        A::Lsl(x(9), x(9), 3),
        A::AddI(x(9), x(9), 15),
        A::MovN(x(10), 15, 0),
        A::And(x(9), x(9), x(10)),
        // x11 = the block, and `sp`.
        A::MovSp(x(11), R::Sp),
        A::Sub(x(11), x(11), x(9)),
        A::MovSp(R::Sp, x(11)),
        A::Str(x(0), x(11), 0),
        // Copy argc pointers from x13 to x12, counting down in x14.
        A::AddI(x(12), x(11), 8),
        A::MovR(x(13), x(1)),
        A::MovR(x(14), x(0)),
        A::Label(copy.clone()),
        A::Cbz(x(14), done.clone()),
        A::Ldr(x(15), x(13), 0),
        A::Str(x(15), x(12), 0),
        A::AddI(x(13), x(13), 8),
        A::AddI(x(12), x(12), 8),
        A::SubI(x(14), x(14), 1),
        A::B(copy),
        A::Label(done),
        // argv's NULL, envp's NULL and `AT_NULL`.
        A::Str(R::Xzr, x(12), 0),
        A::Str(R::Xzr, x(12), 8),
        A::Str(R::Xzr, x(12), 16),
    ]);
    let entry_sp = Sym::Global(Global::EntrySp);
    out.extend([
        A::Adrp(x(10), entry_sp.clone()),
        A::AddLo(x(10), x(10), entry_sp),
        A::Str(x(11), x(10), 0),
    ]);
}

/// Appends the lowering of one primitive, as `linux::system` does. `x1` lives in `x19` (callee
/// saved) across the calls.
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
        Prim::Open(OpenMode::Probe) => probe(unique, out),
        Prim::Open(mode) => open(mode, unique, out),
        Prim::Close => close(unique, out),
        Prim::Mode => mode(unique, out),
        Prim::Sync => sync(unique, out),
        Prim::SetMode => {
            out.push(A::MovR(x(19), x(1)));
            pop(1, out);
            pop(0, out);
            call("fchmod", out);
            out.push(A::Sxtw(x(0), x(0)));
            errno(unique, out);
            out.push(A::MovR(x(1), x(19)));
        }
        Prim::Rename => {
            out.push(A::MovR(x(19), x(1)));
            for r in [3, 1, 0] {
                pop(r, out);
            }
            // One folder in the IR serves both sides of `renameat`.
            folder(unique, out);
            escape_check(1, unique, out);
            escape_check(3, unique, out);
            out.push(A::MovR(x(2), x(0)));
            call("renameat", out);
            out.push(A::Sxtw(x(0), x(0)));
            errno(unique, out);
            escape_tail(unique, out);
            out.push(A::MovR(x(1), x(19)));
        }
        Prim::Fork => {
            out.push(A::MovR(x(19), x(1)));
            call("fork", out);
            out.push(A::Sxtw(x(0), x(0)));
            errno(unique, out);
            out.push(A::MovR(x(1), x(19)));
        }
        Prim::Wait => wait(unique, out),
        Prim::DefaultChildSignal => default_child_signal(unique, out),
    }
    Ok(())
}

/// `waitpid(pid, &status, 0)` with `status` in a zeroed 16-byte block, read with `ldr w`.
/// -1 is `-errno`. Else the status decodes as on Linux (R5): low 7 bits 0 is the exit code
/// `(status >> 8) & 0xff`, otherwise `256 + signal`, with the signal numbers that differ
/// mapped to Linux's (SIGBUS 10 to 7, SIGSYS 12 to 31, SIGUSR1 30 to 10, SIGUSR2 31 to 12).
fn wait(unique: &str, out: &mut Vec<A>) {
    let l = |name: &str| format!("{unique}_{name}");
    out.extend([
        A::MovR(x(19), x(1)),
        A::LdrPost(x(0), R::Sp, 16),
        A::SubI(R::Sp, R::Sp, 16),
        A::Str(R::Xzr, R::Sp, 0),
        A::Str(R::Xzr, R::Sp, 8),
        A::MovSp(x(1), R::Sp),
    ]);
    imm(2, 0, out);
    call("waitpid", out);
    out.extend([
        A::Sxtw(x(0), x(0)),
        A::AddsI(R::Xzr, x(0), 1),
        A::Bcc(Cc::Ne, l("decode")),
    ]);
    errno(unique, out);
    out.extend([
        A::B(l("fin")),
        A::Label(l("decode")),
        A::LdrW(x(9), R::Sp, 0),
    ]);
    imm(10, 0x7f, out);
    out.extend([
        A::And(x(11), x(9), x(10)),
        A::Cbnz(x(11), l("signal")),
        A::Lsr(x(0), x(9), 8),
    ]);
    imm(10, 0xff, out);
    out.extend([
        A::And(x(0), x(0), x(10)),
        A::B(l("fin")),
        A::Label(l("signal")),
    ]);
    // (macOS number, Linux number, label of the next test).
    for (from, to, next) in [(10, 7, "s12"), (12, 31, "s30"), (30, 10, "s31")] {
        out.extend([
            A::CmpI(x(11), from),
            A::Bcc(Cc::Ne, l(next)),
            A::MovZ(x(11), to, 0),
            A::B(l("mapped")),
            A::Label(l(next)),
        ]);
    }
    out.extend([
        A::CmpI(x(11), 31),
        A::Bcc(Cc::Ne, l("mapped")),
        A::MovZ(x(11), 12, 0),
        A::Label(l("mapped")),
        A::AddI(x(0), x(11), 256),
        A::Label(l("fin")),
        A::AddI(R::Sp, R::Sp, 16),
        A::MovR(x(1), x(19)),
    ]);
}

/// `signal(SIGCHLD, SIG_DFL)`: the result is the old handler, a pointer, so no `sxtw`; `SIG_ERR`
/// (-1) is `-errno`, anything else 0.
fn default_child_signal(unique: &str, out: &mut Vec<A>) {
    let (ok, fin) = (format!("{unique}_ok"), format!("{unique}_fin"));
    out.push(A::MovR(x(19), x(1)));
    imm(0, SIGCHLD, out);
    imm(1, 0, out);
    call("signal", out);
    out.extend([A::AddsI(R::Xzr, x(0), 1), A::Bcc(Cc::Ne, ok.clone())]);
    errno(unique, out);
    out.extend([
        A::B(fin.clone()),
        A::Label(ok),
        A::MovZ(x(0), 0, 0),
        A::Label(fin),
        A::MovR(x(1), x(19)),
    ]);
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
    escape_check(1, unique, out);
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
    escape_tail(unique, out);
    out.push(A::MovR(x(1), x(19)));
}

/// R1: `Open(Probe)` is `fstatat(folder, path, &st, AT_SYMLINK_NOFOLLOW_ANY)` into a 144-byte
/// block. A failure is `-errno`; a final component that is a link is `ir::LINK` (-40); else
/// `PROBE_FD` plus the permission bits.
fn probe(unique: &str, out: &mut Vec<A>) {
    let (ok, notlink, fin) = (
        format!("{unique}_ok"),
        format!("{unique}_notlink"),
        format!("{unique}_fin"),
    );
    out.push(A::MovR(x(19), x(1)));
    pop(1, out);
    pop(0, out);
    folder(unique, out);
    escape_check(1, unique, out);
    out.extend([A::SubI(R::Sp, R::Sp, STAT_SIZE), A::MovSp(x(2), R::Sp)]);
    imm(3, AT_SYMLINK_NOFOLLOW_ANY, out);
    call("fstatat", out);
    out.extend([A::Sxtw(x(0), x(0)), A::Cbz(x(0), ok.clone())]);
    errno(unique, out);
    out.extend([
        A::B(fin.clone()),
        A::Label(ok),
        A::Ldrh(x(9), R::Sp, ST_MODE),
        // `st_mode >> 12 == 0xa` is `S_IFLNK`.
        A::Lsr(x(10), x(9), 12),
        A::CmpI(x(10), 0xa),
        A::Bcc(Cc::Ne, notlink.clone()),
        A::MovN(x(0), 39, 0),
        A::B(fin.clone()),
        A::Label(notlink),
    ]);
    imm(10, PERMISSION_BITS, out);
    out.push(A::And(x(9), x(9), x(10)));
    probe_fd(10, out);
    out.extend([
        A::Add(x(0), x(9), x(10)),
        A::Label(fin),
        A::AddI(R::Sp, R::Sp, STAT_SIZE),
    ]);
    escape_tail(unique, out);
    out.push(A::MovR(x(1), x(19)));
}

/// `close(fd)`; any `fd` at or above `PROBE_FD` is a probe result and has nothing to close (R1).
fn close(unique: &str, out: &mut Vec<A>) {
    let (real, fin) = (format!("{unique}_real"), format!("{unique}_fin"));
    out.push(A::MovR(x(19), x(1)));
    pop(0, out);
    probe_fd(9, out);
    out.extend([
        A::Cmp(x(0), x(9)),
        A::Bcc(Cc::Lt, real.clone()),
        A::MovZ(x(0), 0, 0),
        A::B(fin.clone()),
        A::Label(real),
    ]);
    call("close", out);
    out.push(A::Sxtw(x(0), x(0)));
    errno(unique, out);
    out.extend([A::Label(fin), A::MovR(x(1), x(19))]);
}

/// The permission bits of `fd`: any `fd` at or above `PROBE_FD` is a probe result that carries
/// them (R1, no call); else `fstat` into a 144-byte block and `st_mode & 0o777`, or `-errno`.
fn mode(unique: &str, out: &mut Vec<A>) {
    let (stat, ok, end, fin) = (
        format!("{unique}_stat"),
        format!("{unique}_ok"),
        format!("{unique}_end"),
        format!("{unique}_fin"),
    );
    out.push(A::MovR(x(19), x(1)));
    pop(0, out);
    probe_fd(9, out);
    out.extend([
        A::Cmp(x(0), x(9)),
        A::Bcc(Cc::Lt, stat.clone()),
        A::Sub(x(0), x(0), x(9)),
        A::B(fin.clone()),
        A::Label(stat),
        A::SubI(R::Sp, R::Sp, STAT_SIZE),
        A::MovSp(x(1), R::Sp),
    ]);
    call("fstat", out);
    out.extend([A::Sxtw(x(0), x(0)), A::Cbz(x(0), ok.clone())]);
    errno(unique, out);
    out.extend([
        A::B(end.clone()),
        A::Label(ok),
        A::Ldrh(x(0), R::Sp, ST_MODE),
    ]);
    imm(9, PERMISSION_BITS, out);
    out.extend([
        A::And(x(0), x(0), x(9)),
        A::Label(end),
        A::AddI(R::Sp, R::Sp, STAT_SIZE),
        A::Label(fin),
        A::MovR(x(1), x(19)),
    ]);
}

/// `fcntl(fd, F_FULLFSYNC)`; when that gives -1, `fsync(fd)` and its result. The descriptor stays
/// in its stack slot so the fallback can reload it.
fn sync(unique: &str, out: &mut Vec<A>) {
    let synced = format!("{unique}_synced");
    out.extend([A::MovR(x(19), x(1)), A::Ldr(x(0), R::Sp, 0)]);
    imm(1, F_FULLFSYNC, out);
    call("fcntl", out);
    out.extend([
        A::Sxtw(x(0), x(0)),
        A::AddsI(R::Xzr, x(0), 1),
        A::Bcc(Cc::Ne, synced.clone()),
        A::Ldr(x(0), R::Sp, 0),
    ]);
    call("fsync", out);
    out.push(A::Sxtw(x(0), x(0)));
    errno(unique, out);
    out.extend([
        A::Label(synced),
        A::AddI(R::Sp, R::Sp, 16),
        A::MovR(x(1), x(19)),
    ]);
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
