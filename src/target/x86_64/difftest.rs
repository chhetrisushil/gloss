//! A permanent differential test: whole modules run in `irsim` and as real executables
//! must give the same standard output, standard error and exit status. It needs a Linux
//! runner and says so on standard error when there is none.
//!
//! Every target shares these modules, each case run on every runner there is. They live under
//! `x86_64` because the difftest began as the x86-64 backend's and moving it would cost more
//! lines than a milestone's branch allows; nothing here is x86-64 only.

mod calls;
mod files;
mod memory;
mod num;
mod ops;
mod runner;
mod sys;

use runner::{DEADLINE, TempDir, run_program, targets};

use crate::ir::Reg::{A, B};
use crate::ir::{Data, Function, Inst, Module, Prim};
use crate::irsim;
use crate::target::TargetName;

/// What a run did: status, standard output and standard error.
type Ran = (i32, Vec<u8>, Vec<u8>);

/// Runs `m` for real on `target`, with `stdin`; `None` without a runner. A hang or a signal
/// is a failure.
fn real(target: TargetName, m: &Module, stdin: &[u8]) -> Option<Ran> {
    run_program(target, m, stdin, DEADLINE).map(|ran| ran.expect("the program ends"))
}

/// Says on standard error (shown with `--nocapture`) that `what` was run for real on `target`,
/// so the runs per target can be counted.
fn ran_note(target: TargetName, what: &str) {
    eprintln!("difftest ran on {}: {what}", target.display());
    RAN.with(|r| r.borrow_mut().push(target));
}

thread_local! {
    /// The targets this test (one thread) has run something on, one entry per run.
    static RAN: std::cell::RefCell<Vec<TargetName>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Fails when a runner is present for a target the test has not run anything on: a module that
/// silently ran nothing must not pass. Says how many runs each target had.
fn assert_ran_everywhere(module: &str) {
    assert_ran_on(module, &targets());
}

/// `assert_ran_everywhere` for the given targets.
fn assert_ran_on(module: &str, targets: &[TargetName]) {
    for &target in targets {
        let n = RAN.with(|r| r.borrow().iter().filter(|t| **t == target).count());
        eprintln!("difftest {module}: {} ran {n} runs", target.display());
        assert!(n > 0, "{module}: nothing ran on {}", target.display());
    }
}

fn simulated(m: &Module, stdin: &[u8]) -> Ran {
    let o = irsim::run(m, "_start", stdin);
    (o.status, o.stdout, o.stderr)
}

/// A module whose `_start` calls each case in turn, writing its result as 8 bytes.
fn value_module(helpers: Vec<Function>, cases: &[Function]) -> Module {
    let mut start = vec![Inst::Enter(0)];
    for c in cases {
        start.extend([
            Inst::Call(c.name.clone()),
            Inst::Push(A),
            Inst::StackPointer(B),
            Inst::Const(A, 1),
            Inst::Push(A),
            Inst::Push(B),
            Inst::Const(A, 8),
            Inst::Push(A),
            Inst::System(Prim::Write),
            Inst::Pop(A),
        ]);
    }
    start.extend([Inst::Const(A, 0), Inst::Push(A), Inst::System(Prim::Exit)]);
    let mut m = Module::default();
    m.functions.push(Function {
        name: "_start".into(),
        params: 0,
        slots: 0,
        body: start,
    });
    m.functions.extend(helpers);
    m.functions.extend(cases.iter().cloned());
    m
}

/// Compares the real run of `m` with the simulated one; `names` label the 8-byte results.
fn agree(target: TargetName, m: &Module, names: &[String], stdin: &[u8]) {
    let want = simulated(m, stdin);
    let Some(got) = real(target, m, stdin) else {
        return;
    };
    ran_note(target, "value cases");
    let words = |b: &[u8]| b.chunks(8).map(<[u8]>::to_vec).collect::<Vec<_>>();
    for (i, (g, w)) in words(&got.1).iter().zip(words(&want.1)).enumerate() {
        let name = names.get(i).map_or("?", String::as_str);
        assert_eq!(*g, w, "{name}: real {g:?} but irsim {w:?}");
    }
    assert_eq!(got, want);
}

#[test]
fn value_cases_agree() {
    let mut cases = calls::cases();
    cases.extend(ops::cases());
    cases.extend(memory::cases());
    let names: Vec<String> = cases.iter().map(|c| c.name.clone()).collect();
    for target in targets() {
        agree(target, &value_module(calls::helpers(), &cases), &names, b"");
    }
    assert_ran_everywhere("value cases");
}

/// A push moves the stack pointer by 8 bytes on x86-64 and 16 on arm64 (ruling P7). The real run
/// must show the target's own stride; where it agrees with `irsim` (which pushes 8) the two
/// must give the same bytes.
#[test]
fn a_push_moves_the_stack_pointer_by_the_targets_stride() {
    let case = memory::push_stride();
    let names = [case.name.clone()];
    let m = value_module(vec![], &[case]);
    let simulated = simulated(&m, b"");
    for target in targets() {
        let stride: i64 = match target {
            TargetName::Arm64Linux | TargetName::Arm64Macos => 16,
            _ => 8,
        };
        let Some(got) = real(target, &m, b"") else {
            continue;
        };
        assert_eq!(
            got.1,
            stride.to_le_bytes(),
            "{}: {}",
            target.display(),
            names[0]
        );
        if stride == 8 {
            assert_eq!(got, simulated, "{}", target.display());
        }
        ran_note(target, "push stride");
    }
    assert_ran_everywhere("push stride");
}

/// Writes the `words` words on top of the stack to standard output, one 8-byte write each, the
/// top one first (the push stride is 8 or 16 bytes, depending on the target, so the words are
/// not read as one block). It uses `b` as scratch.
fn write_words(words: u32) -> Vec<Inst> {
    let mut body = Vec::new();
    for k in 0..words {
        body.extend([
            Inst::PushedWord(B, k),
            Inst::Const(A, 1),
            Inst::Push(A),
            Inst::Push(B),
            Inst::Const(A, 8),
            Inst::Push(A),
            Inst::System(Prim::Write),
        ]);
    }
    body
}

/// Writes the text constant `text` (bytes only) to standard output, then clobbers `a`.
fn write_text(text: u32, len: i64) -> Vec<Inst> {
    vec![
        Inst::Const(A, 1),
        Inst::Push(A),
        Inst::AddressOf(A, Data::Text(text)),
        Inst::AddImm(A, 8),
        Inst::Push(A),
        Inst::Const(A, len),
        Inst::Push(A),
        Inst::System(Prim::Write),
    ]
}

/// A program: `_start` has the body `body`, which must end by exiting.
fn program(m: &mut Module, body: Vec<Inst>) {
    let mut all = vec![Inst::Enter(0)];
    all.extend(body);
    m.functions.push(Function {
        name: "_start".into(),
        params: 0,
        slots: 0,
        body: all,
    });
}

/// Runs the whole program in both machines and compares everything it did.
fn agree_program(target: TargetName, name: &str, m: &Module, stdin: &[u8]) {
    let want = simulated(m, stdin);
    if let Some(got) = real(target, m, stdin) {
        assert_eq!(got, want, "{}: {name}", target.display());
        ran_note(target, name);
    }
}

#[test]
fn number_programs_agree() {
    for target in targets() {
        num::programs(&mut |name, m| agree_program(target, name, m, b""));
    }
    assert_ran_everywhere("num");
}

#[test]
fn system_programs_agree() {
    for target in targets() {
        sys::programs(&mut |name, m, stdin| agree_program(target, name, m, stdin));
    }
    assert_ran_everywhere("sys");
}

/// A child killed by a signal gives `256 + signal` (11, `SIGSEGV`); only the real run can say.
#[test]
fn wait_decodes_a_signal() {
    let m = sys::fork_wait(&sys::child_faults());
    for target in targets() {
        let Some((status, out, _)) = real(target, &m, b"") else {
            continue;
        };
        let words: Vec<i64> = out
            .chunks(8)
            .map(|w| i64::from_le_bytes(w.try_into().unwrap()))
            .collect();
        // The status, then `b` and the sentinel word, as for the other fork cases.
        assert_eq!(
            (status, words),
            (0, vec![256 + 11, sys::B_VALUE, 0x5eed]),
            "{}",
            target.display()
        );
        ran_note(target, "wait decodes a signal");
    }
    assert_ran_everywhere("wait");
}

#[test]
fn file_programs_agree() {
    // The macOS probe is a pseudo-descriptor (R1, R12), which the module's cases do not model:
    // arm64 macOS gets the path-escape cases only.
    let visited: Vec<TargetName> = targets()
        .into_iter()
        .filter(|t| *t != TargetName::Arm64Macos)
        .collect();
    for &target in &visited {
        files::programs(target);
    }
    assert_ran_on("files", &visited);
    if targets().contains(&TargetName::Arm64Macos) {
        files::escapes(TargetName::Arm64Macos);
    }
    assert_ran_everywhere("files");
}

#[test]
fn a_program_that_never_ends_times_out() {
    let mut m = Module::default();
    program(
        &mut m,
        vec![
            Inst::Mark(crate::ir::Label(1)),
            Inst::Jump(crate::ir::Label(1)),
        ],
    );
    for target in targets() {
        let ran = run_program(target, &m, b"", std::time::Duration::from_millis(500));
        assert!(ran.unwrap().unwrap_err().starts_with("timed out"));
    }
}

/// A runner list that silently dropped arm64 would leave its difftest running nothing: with
/// `GLOSS_RUNNER_ARM64` set, arm64 Linux must be a target and a program must really run on it.
#[test]
fn a_set_arm64_runner_is_used() {
    if std::env::var("GLOSS_RUNNER_ARM64").is_ok_and(|v| !v.is_empty()) {
        assert!(targets().contains(&TargetName::Arm64Linux));
    }
    let mut m = Module::default();
    program(&mut m, vec![Inst::Const(A, 7), Inst::Push(A)]);
    m.functions[0].body.push(Inst::System(Prim::Exit));
    if targets().contains(&TargetName::Arm64Linux) {
        let got = real(TargetName::Arm64Linux, &m, b"").expect("arm64 has a runner");
        assert_eq!(got.0, 7);
    }
}

#[test]
fn the_temporary_folder_is_removed_when_dropped() {
    let dir = TempDir::new();
    let path = dir.0.clone();
    assert!(path.is_dir());
    drop(dir);
    assert!(!path.exists());
}

/// The runtime's own `_start` runs a `start` that buffers output, allocates, then fails with
/// a message: both machines must agree on every byte and the status.
#[test]
fn the_runtime_entry_and_failure_paths_agree() {
    use crate::runtime::add_reachable;
    let mut m = Module::default();
    let text = m.text(&[b'x'; 5000]);
    let (hello, boom) = (m.text(b"hello"), m.text(b"boom"));
    let print = |t| [Inst::AddressOf(A, Data::Text(t)), Inst::Push(A)];
    let mut body = vec![Inst::Enter(0)];
    for t in [hello, text, hello] {
        body.extend(print(t));
        body.push(Inst::Call("out_text".into()));
    }
    for n in [24, 1 << 20] {
        body.extend([
            Inst::Const(A, n),
            Inst::Push(A),
            Inst::Const(A, 3),
            Inst::Push(A),
        ]);
        body.push(Inst::Call("alloc".into()));
    }
    body.extend([
        Inst::Const(A, 9),
        Inst::Push(A),
        Inst::Const(A, 4),
        Inst::Push(A),
    ]);
    body.push(Inst::Call("fail_begin".into()));
    body.extend(print(boom));
    body.push(Inst::Call("err_text".into()));
    for n in [i64::MIN, -7, 0] {
        body.extend([
            Inst::Const(A, n),
            Inst::Push(A),
            Inst::Call("err_int".into()),
        ]);
    }
    body.push(Inst::Call("fail_end".into()));
    m.functions.push(Function {
        name: "f_start".into(),
        params: 0,
        slots: 0,
        body,
    });
    let listing = m.text(b"list\n");
    m.functions.push(Function {
        name: "permissions_text".into(),
        params: 0,
        slots: 0,
        body: vec![
            Inst::Enter(0),
            Inst::AddressOf(A, Data::Text(listing)),
            Inst::Return,
        ],
    });
    let called = [
        "_start",
        "out_text",
        "alloc",
        "fail_begin",
        "err_text",
        "fail_end",
    ];
    add_reachable(&mut m, &called.map(String::from));
    for target in targets() {
        agree_program(target, "runtime", &m, b"");
    }
    assert_ran_everywhere("runtime");
}
