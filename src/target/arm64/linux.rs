//! The arm64 Linux system-call wrappers behind `Inst::System` (ruling P11): `svc #0`, the number
//! in `x8`, arguments in `x0`-`x5`, the result in `x0`. The arguments were pushed left to right,
//! so they are popped in reverse. The kernel keeps every register but `x0`, but a call that loads
//! `x1` with an argument saves it in `x17` first and restores it last, so the lowering keeps `x1`.

use super::inst::{A, Cc, R};
use crate::ir::{OpenMode, Prim};

const READ: i64 = 63;
const WRITE: i64 = 64;
/// The numbers `tests/test_runs.rs` needs to build its arm64 launcher (an image that ignores
/// `SIGCHLD` and then runs a program) are public, so they live only here (D18).
pub const EXIT_GROUP: i64 = 94;
pub const EXECVE: i64 = 221;
pub const CLONE: i64 = 220;
pub const RT_SIGACTION: i64 = 134;
pub const SIGCHLD: i64 = 17;
/// `SIG_IGN`, the handler of an ignored signal.
pub const SIG_IGN: i64 = 1;
/// The size of the kernel's signal mask, in bytes.
pub const SIGSET_SIZE: i64 = 8;
/// The size of the kernel's `struct sigaction`: handler, flags, restorer and mask, 8 bytes each.
pub const SIGACTION_SIZE: u16 = 32;
const WAIT4: i64 = 260;
const CLOSE: i64 = 57;
const FSYNC: i64 = 82;
const MMAP: i64 = 222;
const GETRLIMIT: i64 = 163;
const RLIMIT_STACK: i64 = 3;
const PROT_READ_WRITE: i64 = 3;
const MAP_PRIVATE_ANONYMOUS: i64 = 0x22;
const FCHMOD: i64 = 52;
const RENAMEAT: i64 = 38;
const OPENAT2: i64 = 437;
const FSTAT: i64 = 80;
const O_WRONLY: i64 = 1;
const O_CREAT: i64 = 0o100;
const O_TRUNC: i64 = 0o1000;
/// arm64's `O_DIRECTORY` (x86-64: `0o200000`); `O_CLOEXEC` and `O_PATH` are the same.
const O_DIRECTORY: i64 = 0o40000;
const O_CLOEXEC: i64 = 0o2000000;
const O_PATH: i64 = 0o10000000;
/// `RESOLVE_NO_SYMLINKS | RESOLVE_BENEATH`.
const RESOLVE: i64 = 0x04 | 0x08;
/// `sizeof(struct open_how)`, kept in a 32-byte stack block so `sp` stays 16-aligned.
const OPEN_HOW_SIZE: i64 = 24;
/// `sizeof(struct stat)` on arm64, and where `st_mode` sits in it.
const STAT_SIZE: u16 = 128;
const ST_MODE: i32 = 16;
const PERMISSION_BITS: i64 = 0o777;

fn x(n: u8) -> R {
    R::X(n)
}

/// The name of a system call `system` emits.
pub fn syscall_name(n: i64) -> Option<&'static str> {
    Some(match n {
        READ => "read",
        WRITE => "write",
        EXIT_GROUP => "exit_group",
        CLOSE => "close",
        FSYNC => "fsync",
        MMAP => "mmap",
        GETRLIMIT => "getrlimit",
        WAIT4 => "wait4",
        OPENAT2 => "openat2",
        FSTAT => "fstat",
        FCHMOD => "fchmod",
        RENAMEAT => "renameat",
        CLONE => "clone",
        RT_SIGACTION => "rt_sigaction",
        _ => return None,
    })
}

/// Appends the lowering of one primitive: the arguments were pushed left to right, `System`
/// pops them and leaves the result in `x0`, and `x1` is kept. `unique` makes this function's
/// labels distinct from every other's.
pub fn system(prim: Prim, unique: &str, out: &mut Vec<A>) -> Result<(), String> {
    match prim {
        Prim::StackTop => return Err("StackTop is not provided on Linux".into()),
        Prim::Write => transfer(WRITE, out),
        Prim::Read => transfer(READ, out),
        Prim::Exit => {
            pop(0, out);
            call(EXIT_GROUP, out);
        }
        Prim::Close => single(CLOSE, out),
        Prim::Sync => single(FSYNC, out),
        Prim::Map => map(unique, out),
        Prim::StackSize => stack_size(out),
        Prim::SetMode => {
            out.push(A::MovR(x(17), x(1)));
            pop(1, out);
            pop(0, out);
            call(FCHMOD, out);
            out.push(A::MovR(x(1), x(17)));
        }
        Prim::Open(mode) => open(mode, out),
        Prim::Mode => mode(unique, out),
        Prim::Rename => rename(out),
        Prim::Fork => fork(out),
        Prim::Wait => wait(unique, out),
        Prim::DefaultChildSignal => default_child_signal(out),
    }
    Ok(())
}

fn pop(n: u8, out: &mut Vec<A>) {
    out.push(A::LdrPost(x(n), R::Sp, 16));
}

/// `r` = the constant `v`: `movz` then a `movk` per other non-zero 16-bit chunk (up to 32 bits),
/// or one `movn` for -1. Its domain is -1 and 0..2^32; any other value would give a wrong
/// constant, so a debug build refuses it.
pub(super) fn imm(r: u8, v: i64, out: &mut Vec<A>) {
    debug_assert!(
        v == -1 || (0..1 << 32).contains(&v),
        "imm cannot build {v}: only -1 and 0..2^32"
    );
    if v == -1 {
        out.push(A::MovN(x(r), 0, 0));
        return;
    }
    let (lo, hi) = (v as u16, (v >> 16) as u16);
    match (lo, hi) {
        (_, 0) => out.push(A::MovZ(x(r), lo, 0)),
        (0, _) => out.push(A::MovZ(x(r), hi, 16)),
        _ => out.extend([A::MovZ(x(r), lo, 0), A::MovK(x(r), hi, 16)]),
    }
}

/// `svc #0` with the number in `x8`.
fn call(number: i64, out: &mut Vec<A>) {
    imm(8, number, out);
    out.push(A::Svc);
}

fn transfer(number: i64, out: &mut Vec<A>) {
    out.push(A::MovR(x(17), x(1)));
    for r in [2, 1, 0] {
        pop(r, out);
    }
    call(number, out);
    out.push(A::MovR(x(1), x(17)));
}

/// A system call of one descriptor argument.
fn single(number: i64, out: &mut Vec<A>) {
    pop(0, out);
    call(number, out);
}

/// Sets the flags so that carry is set exactly for the kernel's errors (`-4095..=-1`, which
/// are unsigned at least `2^64 - 4095`): `x0 + 4095` carries out.
fn is_error(out: &mut Vec<A>) {
    out.push(A::AddsI(R::Xzr, x(0), 0xfff));
}

/// `mmap(0, len, PROT_READ|PROT_WRITE, MAP_PRIVATE|MAP_ANONYMOUS, -1, 0)`; any error,
/// including the kernel's refusal of a zero length, gives 0.
fn map(unique: &str, out: &mut Vec<A>) {
    let ok = format!("{unique}_mapped");
    out.push(A::MovR(x(17), x(1)));
    pop(1, out);
    for (r, v) in [
        (0, 0),
        (2, PROT_READ_WRITE),
        (3, MAP_PRIVATE_ANONYMOUS),
        (4, -1),
        (5, 0),
    ] {
        imm(r, v, out);
    }
    call(MMAP, out);
    is_error(out);
    out.extend([
        A::Bcc(Cc::Lo, ok.clone()),
        A::MovZ(x(0), 0, 0),
        A::Label(ok),
        A::MovR(x(1), x(17)),
    ]);
}

/// `openat2(folder, path, &open_how, 24)`, always `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS`.
/// `open_how` (flags, mode, resolve) is built in a 32-byte stack block; `Create` was given its
/// permissions last, every other mode creates nothing.
fn open(mode: OpenMode, out: &mut Vec<A>) {
    let flags = match mode {
        OpenMode::Read => O_CLOEXEC,
        OpenMode::Folder => O_DIRECTORY | O_CLOEXEC,
        OpenMode::Create => O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC,
        OpenMode::Probe => O_PATH | O_CLOEXEC,
    };
    out.push(A::MovR(x(17), x(1)));
    let permissions = if mode == OpenMode::Create {
        pop(9, out);
        x(9)
    } else {
        R::Xzr
    };
    pop(1, out);
    pop(0, out);
    out.push(A::SubI(R::Sp, R::Sp, 32));
    imm(10, flags, out);
    out.extend([A::Str(x(10), R::Sp, 0), A::Str(permissions, R::Sp, 8)]);
    imm(10, RESOLVE, out);
    out.extend([A::Str(x(10), R::Sp, 16), A::MovSp(x(2), R::Sp)]);
    imm(3, OPEN_HOW_SIZE, out);
    call(OPENAT2, out);
    out.extend([A::AddI(R::Sp, R::Sp, 32), A::MovR(x(1), x(17))]);
}

/// `fstat(fd, &stat)` into `sizeof(struct stat)` bytes of stack; the permission bits are the
/// low 9 bits of `st_mode`. An error is passed on as it is.
fn mode(unique: &str, out: &mut Vec<A>) {
    let failed = format!("{unique}_failed");
    out.push(A::MovR(x(17), x(1)));
    pop(0, out);
    out.extend([A::SubI(R::Sp, R::Sp, STAT_SIZE), A::MovSp(x(1), R::Sp)]);
    call(FSTAT, out);
    is_error(out);
    out.extend([A::Bcc(Cc::Hs, failed.clone()), A::Ldr(x(0), R::Sp, ST_MODE)]);
    imm(9, PERMISSION_BITS, out);
    out.extend([
        A::And(x(0), x(0), x(9)),
        A::Label(failed),
        A::AddI(R::Sp, R::Sp, STAT_SIZE),
        A::MovR(x(1), x(17)),
    ]);
}

/// `getrlimit(RLIMIT_STACK, buf)` into 16 bytes of stack; `RLIM_INFINITY` is `~0`, which is
/// already -1.
fn stack_size(out: &mut Vec<A>) {
    out.push(A::MovR(x(17), x(1)));
    out.push(A::SubI(R::Sp, R::Sp, 16));
    imm(0, RLIMIT_STACK, out);
    out.push(A::MovSp(x(1), R::Sp));
    call(GETRLIMIT, out);
    out.extend([
        A::Ldr(x(0), R::Sp, 0),
        A::AddI(R::Sp, R::Sp, 16),
        A::MovR(x(1), x(17)),
    ]);
}

/// `wait4(pid, &status, 0, 0)` with the status word in 16 bytes of stack. An error stays as it
/// is (`-10`, no such child); an exit gives `(w >> 8) & 0xff`, a signal `256 + (w & 0x7f)`.
fn wait(unique: &str, out: &mut Vec<A>) {
    let (signal, done) = (format!("{unique}_signal"), format!("{unique}_done"));
    out.push(A::MovR(x(17), x(1)));
    pop(0, out);
    out.extend([A::SubI(R::Sp, R::Sp, 16), A::MovSp(x(1), R::Sp)]);
    imm(2, 0, out);
    imm(3, 0, out);
    call(WAIT4, out);
    is_error(out);
    out.extend([A::Bcc(Cc::Hs, done.clone()), A::Ldr(x(9), R::Sp, 0)]);
    imm(10, 0x7f, out);
    out.extend([A::And(x(0), x(9), x(10)), A::Cbnz(x(0), signal.clone())]);
    out.push(A::Lsr(x(0), x(9), 8));
    imm(10, 0xff, out);
    out.extend([
        A::And(x(0), x(0), x(10)),
        A::B(done.clone()),
        A::Label(signal),
        A::AddI(x(0), x(0), 256),
        A::Label(done),
        A::AddI(R::Sp, R::Sp, 16),
        A::MovR(x(1), x(17)),
    ]);
}

/// `rt_sigaction(SIGCHLD, &action, NULL, 8)` with an all-zero 32-byte action (handler `SIG_DFL`,
/// no flags, no restorer, an empty mask: handler, flags, restorer and mask are 8 bytes each).
fn default_child_signal(out: &mut Vec<A>) {
    out.push(A::MovR(x(17), x(1)));
    out.push(A::SubI(R::Sp, R::Sp, 32));
    out.extend((0..4).map(|i| A::Str(R::Xzr, R::Sp, 8 * i)));
    imm(0, SIGCHLD, out);
    out.push(A::MovSp(x(1), R::Sp));
    imm(2, 0, out);
    imm(3, SIGSET_SIZE, out);
    call(RT_SIGACTION, out);
    out.extend([A::AddI(R::Sp, R::Sp, 32), A::MovR(x(1), x(17))]);
}

/// `renameat(folder, from, folder, to)`.
fn rename(out: &mut Vec<A>) {
    out.push(A::MovR(x(17), x(1)));
    for r in [3, 1, 0] {
        pop(r, out);
    }
    out.push(A::MovR(x(2), x(0)));
    call(RENAMEAT, out);
    out.push(A::MovR(x(1), x(17)));
}

/// arm64 has no `fork`: `clone(SIGCHLD, 0, 0, 0, 0)`. Zeros make the argument order of the
/// stack, parent and child tid and tls moot, so the child keeps the parent's stack as a copy.
fn fork(out: &mut Vec<A>) {
    out.push(A::MovR(x(17), x(1)));
    imm(0, SIGCHLD, out);
    for r in 1..=4 {
        imm(r, 0, out);
    }
    call(CLONE, out);
    out.push(A::MovR(x(1), x(17)));
}
