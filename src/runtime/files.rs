//! Naming the file in a failure line (P16): a line of a file after the main one is packed as
//! `(index << 20) | line`. A program of several files carries `err_file` (`add_err_file`) and
//! the messages that call it; a program of one file has neither.

use super::Backend;
use super::asm::Asm;
use crate::ir::Cond::{Eq, Ne};
use crate::ir::Reg::{A, B};
use crate::ir::{Data, Function, Inst::*, IntOp, Module, Shift};

pub const ERR_FILE: &str = "err_file";

/// Adds `err_file(index)` to `m`: writes the path of unit `index` (1 is the first after the
/// main file; `paths[0]`) and a space, to standard error.
pub fn add_err_file(m: &mut Module, paths: &[&str]) {
    let mut s = Asm::default();
    let done = s.label();
    for (k, path) in paths.iter().enumerate() {
        let next = s.label();
        s.i(LoadArg(A, 1));
        s.i(Const(B, k as i64 + 1));
        s.jump_if(Ne, next);
        let text = m.text(format!("{path} ").as_bytes());
        s.i(AddressOf(A, Data::Text(text)));
        s.i(Push(A));
        s.call("err_text");
        s.i(Jump(done));
        s.i(Mark(next));
    }
    s.i(Mark(done));
    m.functions.push(s.finish(ERR_FILE, 1, 0));
}

/// Writes `line N` for the packed line in argument `arg`; with `multi`, `PATH line N` when
/// the line is in another file.
pub(super) fn put_line(s: &mut Asm, arg: u32, multi: bool) {
    if multi {
        let plain = s.label();
        s.i(LoadArg(A, arg));
        s.i(Shift(Shift::RightLogical, 20));
        s.i(Const(B, 0));
        s.jump_if(Eq, plain);
        s.i(Push(A));
        s.call(ERR_FILE);
        s.i(Mark(plain));
    }
    s.push_text(super::LINE);
    s.call("err_text");
    s.i(LoadArg(A, arg));
    if multi {
        s.i(Const(B, 0xF_FFFF));
        s.i(Int(IntOp::And));
    }
    s.i(Push(A));
    s.call("err_int");
}

/// The routines a program of several files uses in place of the ones of the same name.
pub(super) fn multi_routines(backend: Backend) -> Vec<Function> {
    match backend {
        Backend::Real => vec![super::output::fail_begin(true)],
        Backend::Test | Backend::Trace => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Backend, add_reachable_for};
    use crate::ir::Reg::A;
    use crate::ir::{Data, Function, Inst, Inst::*, Module, Prim};
    use crate::irsim;

    /// The packed line of line `line` in the unit `unit`.
    fn packed(unit: i64, line: i64) -> i64 {
        (unit << 20) | line
    }

    fn push(n: i64) -> Vec<Inst> {
        vec![Const(A, n), Push(A)]
    }

    /// A program of the files `a.gloss` and `b.gloss` after the main one, whose `_start` is
    /// `body`, text 0 being `boom`; runs it and gives standard output, then standard error.
    fn run(backend: Backend, body: Vec<Inst>) -> (String, String) {
        let mut m = Module::default();
        m.text(b"boom");
        super::add_err_file(&mut m, &["a.gloss", "b.gloss"]);
        let mut code = vec![Enter(0)];
        code.extend(body);
        code.extend([Const(A, 0), Push(A), System(Prim::Exit)]);
        let called: Vec<String> = code
            .iter()
            .filter_map(|i| match i {
                Call(name) => Some(name.clone()),
                _ => None,
            })
            .collect();
        m.functions.push(Function {
            name: "_start".into(),
            params: 0,
            slots: 0,
            body: code,
        });
        add_reachable_for(&mut m, &called, backend);
        let o = irsim::run(&m, "_start", b"");
        (
            String::from_utf8(o.stdout).unwrap(),
            String::from_utf8(o.stderr).unwrap(),
        )
    }

    fn fail(line: i64) -> Vec<Inst> {
        let mut body = push(line);
        body.extend(push(3));
        body.extend([
            Call("fail_begin".into()),
            AddressOf(A, Data::Text(0)),
            Push(A),
            Call("err_text".into()),
            Call("fail_end".into()),
        ]);
        body
    }

    #[test]
    fn a_failure_in_another_file_names_it() {
        let (_, err) = run(Backend::Real, fail(packed(2, 3)));
        assert_eq!(err, "b.gloss line 3: failure 3: boom\n");
        let (_, err) = run(Backend::Real, fail(packed(1, 1_048_575)));
        assert_eq!(err, "a.gloss line 1048575: failure 3: boom\n");
    }

    #[test]
    fn a_failure_in_the_main_file_is_unchanged() {
        let (_, err) = run(Backend::Real, fail(7));
        assert_eq!(err, "line 7: failure 3: boom\n");
    }
}
