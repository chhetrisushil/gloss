//! The arm64 Linux system-call wrappers behind `Inst::System` (ruling P11): `svc #0`, the number
//! in `x8`, arguments in `x0`-`x5`, the result in `x0`. The arguments were pushed left to right,
//! so they are popped in reverse. The kernel keeps every register but `x0`, but a call that loads
//! `x1` with an argument saves it in `x17` first and restores it last, so the lowering keeps `x1`.

use super::inst::{A, R};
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
        CLONE => "clone",
        RT_SIGACTION => "rt_sigaction",
        _ => return None,
    })
}

/// Appends the lowering of one primitive: the arguments were pushed left to right, `System`
/// pops them and leaves the result in `x0`, and `x1` is kept. `unique` makes this function's
/// labels distinct from every other's.
pub fn system(prim: Prim, unique: &str, out: &mut Vec<A>) -> Result<(), String> {
    let _ = unique;
    match prim {
        Prim::Write => transfer(WRITE, out),
        Prim::Read => transfer(READ, out),
        Prim::Exit => {
            pop(0, out);
            call(EXIT_GROUP, out);
        }
        Prim::Close => single(CLOSE, out),
        Prim::Sync => single(FSYNC, out),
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
