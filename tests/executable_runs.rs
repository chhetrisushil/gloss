//! Whole IR modules become executables that run on Linux, on every target with a runner.

mod run_support;

use gloss::ir::Reg::A;
use gloss::ir::{Function, Inst, Module, Prim};
use gloss::target::x86_64_linux;
use run_support::{TempDir, count_cases, current_target, each_target, run};
use std::os::unix::fs::PermissionsExt;

fn start(body: Vec<Inst>) -> Function {
    Function {
        name: "_start".to_string(),
        params: 0,
        slots: 0,
        body,
    }
}

/// Builds `m` for the current target, runs it with no input, and returns what it did.
fn build_and_run(m: &Module, name: &str) -> Option<run_support::Ran> {
    let target = gloss::target::for_name(current_target()).expect("the target builds");
    let bytes = target.executable(m).expect("the module builds");
    let dir = TempDir::new(&format!("{name}-{}", current_target().flag()));
    let path = dir.0.join("prog");
    std::fs::write(&path, bytes).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    run(&path, b"")
}

#[test]
fn a_module_writing_hi_prints_it_and_exits_zero() {
    let mut m = Module::default();
    let hi = m.text(b"hi\n");
    m.functions.push(start(vec![
        Inst::Enter(0),
        Inst::Const(A, 1),
        Inst::Push(A),
        Inst::AddressOf(A, gloss::ir::Data::Text(hi)),
        Inst::AddImm(A, 8),
        Inst::Push(A),
        Inst::Const(A, 3),
        Inst::Push(A),
        Inst::System(Prim::Write),
        Inst::Const(A, 0),
        Inst::Push(A),
        Inst::System(Prim::Exit),
    ]));
    each_target(|target| {
        let Some(ran) = build_and_run(&m, "hi") else {
            return;
        };
        assert_eq!(ran.unwrap(), (0, b"hi\n".to_vec(), Vec::new()));
        count_cases("executable_runs hi", target, 1, 1);
    });
}

#[test]
fn a_module_without_start_is_refused() {
    let err = x86_64_linux().executable(&Module::default()).unwrap_err();
    assert_eq!(err, "the module has no _start function");
}

fn function(name: &str, body: Vec<Inst>) -> Function {
    Function {
        name: name.to_string(),
        params: 0,
        slots: 0,
        body,
    }
}

#[test]
fn a_function_named_like_a_helper_does_not_clash() {
    let (range, exit) = (gloss::ir::Label(1), |status| {
        vec![
            Inst::Const(A, status),
            Inst::Push(A),
            Inst::System(Prim::Exit),
        ]
    });
    let mut m = Module::default();
    m.functions.push(function(
        "multiply_number",
        vec![Inst::Enter(0), Inst::Const(A, 7), Inst::Return],
    ));
    let mut body = vec![
        Inst::Enter(0),
        Inst::Const(A, 30_000),
        Inst::Const(gloss::ir::Reg::B, 20_000),
        Inst::NumMul { range },
        Inst::Call("multiply_number".to_string()),
        Inst::Push(A),
        Inst::System(Prim::Exit),
        Inst::Mark(range),
    ];
    body.extend(exit(99));
    m.functions.push(function("_start", body));
    each_target(|target| {
        let Some(ran) = build_and_run(&m, "clash") else {
            return;
        };
        assert_eq!(ran.unwrap().0, 7);
        count_cases("executable_runs clash", target, 1, 1);
    });
}

#[test]
fn a_function_in_the_backend_namespace_is_refused() {
    let mut m = Module::default();
    m.functions.push(function("_start", vec![Inst::Enter(0)]));
    m.functions
        .push(function("x86_64.multiply_number", vec![Inst::Enter(0)]));
    let err = x86_64_linux().executable(&m).expect_err("refused");
    assert_eq!(
        err,
        "function x86_64.multiply_number uses the reserved x86_64. prefix"
    );
}
