//! The arm64 Linux system-call wrappers behind `Inst::System` (ruling P11): `svc #0`, the number
//! in `x8`, arguments in `x0`-`x5`, the result in `x0`. The arguments were pushed left to right,
//! so they are popped in reverse. The kernel keeps every register but `x0`, but a call that loads
//! `x1` with an argument saves it in `x17` first and restores it last, so the lowering keeps `x1`.

use super::inst::{A, Cc, R};
use crate::ir::Prim;

const READ: i64 = 63;
const WRITE: i64 = 64;
/// The numbers the test launcher uses are public, so they live only here (D18).
pub const EXIT_GROUP: i64 = 94;
pub const CLONE: i64 = 220;
pub const RT_SIGACTION: i64 = 134;
pub const SIGCHLD: i64 = 17;
const CLOSE: i64 = 57;
const FSYNC: i64 = 82;
const MMAP: i64 = 222;
const GETRLIMIT: i64 = 163;
const RLIMIT_STACK: i64 = 3;
const PROT_READ_WRITE: i64 = 3;
const MAP_PRIVATE_ANONYMOUS: i64 = 0x22;
const FCHMOD: i64 = 52;
const RENAMEAT: i64 = 38;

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
        Prim::Rename => rename(out),
        Prim::Fork => fork(out),
        _ => return Err("arm64 Linux primitives arrive in task 9".to_string()),
    }
    Ok(())
}

fn pop(n: u8, out: &mut Vec<A>) {
    out.push(A::LdrPost(x(n), R::Sp, 16));
}

/// `r` = the constant `v`: one `movz`, or one `movn` for a negative.
fn imm(r: u8, v: i64, out: &mut Vec<A>) {
    match u16::try_from(v) {
        Ok(v) => out.push(A::MovZ(x(r), v, 0)),
        Err(_) => out.push(A::MovN(x(r), !v as u16, 0)),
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
