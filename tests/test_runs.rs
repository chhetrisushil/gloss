//! The test executable `gloss test` builds runs on Linux and reports each test.

mod run_support;

use gloss::ir::Reg::{A, B};
use gloss::ir::{Cond, Function, Inst, Label, Module, Prim};
use gloss::target::TargetName;
use gloss::target::x86_64::inst::{AluOp, Mem, R, X};
use gloss::target::x86_64::linux::{
    EXECVE, EXIT_GROUP, RT_SIGACTION, SIG_IGN, SIGACTION_SIZE, SIGCHLD, SIGSET_SIZE,
};
use run_support::{TempDir, count_cases, each_target, executable, run, run_full};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

const PASSING: &str = "feature start\n  show 1\n\ntest \"t\"\n  set y to 1\n";

const REPORT: &[u8] = b"pass  t\n\n1 passed, 0 failed\n";

#[test]
fn a_test_executable_reports_a_pass() {
    each_target(|target| {
        let dir = TempDir::new(&format!("test-runs-pass-{}", target.flag()));
        let bytes = match gloss::check_program(PASSING) {
            (_, Some(checked)) => checked.test_executable_for(target).expect("builds"),
            (diagnostics, None) => panic!("does not check: {diagnostics:?}"),
        };
        let path = dir.0.join("tests");
        std::fs::write(&path, bytes).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let Some(ran) = run(&path, b"") else {
            return;
        };
        assert_eq!(ran.unwrap(), (0, REPORT.to_vec(), Vec::new()));
        count_cases("test_runs", target, 1, 1);
    });
}

/// The launcher of `target`: a program that ignores `SIGCHLD` and then runs its first argument,
/// as a parent that ignores it would start the program: the disposition survives `execve`.
/// On Linux it is an image that calls `rt_sigaction`, because busybox's `trap` leaves `SIGCHLD`
/// alone; on macOS it is a `/bin/sh` script, whose `trap ""` does leave it ignored.
fn launcher(dir: &TempDir, target: TargetName) -> PathBuf {
    match target {
        TargetName::Arm64Macos => macos_launcher(dir),
        TargetName::Arm64Linux => arm64_launcher(dir),
        _ => x86_64_launcher(dir),
    }
}

/// The macOS launcher (B18): a script, because macOS's `sh` makes `trap ""` leave `SIGCHLD`
/// ignored across `exec` (checked with a C program that reads the old handler). It runs its
/// first argument, as the Linux images do.
fn macos_launcher(dir: &TempDir) -> PathBuf {
    let path = dir.0.join("launcher");
    std::fs::write(&path, "#!/bin/sh\ntrap \"\" CHLD\nexec \"$@\"\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// The arm64 launcher: the same steps as the x86-64 one, with the arguments in `x0`-`x3`.
fn arm64_launcher(dir: &TempDir) -> PathBuf {
    use gloss::target::arm64::inst::{A as I, R as G};
    use gloss::target::arm64::linux as sys;
    let x = G::X;
    let mov = |r: u8, v: i64| I::MovZ(x(r), v as u16, 0);
    // The kernel's `struct sigaction` at sp: the handler, then zero flags, restorer and mask.
    let mut code = vec![
        I::SubI(G::Sp, G::Sp, sys::SIGACTION_SIZE),
        mov(9, sys::SIG_IGN),
        I::Str(x(9), G::Sp, 0),
    ];
    code.extend((1..4).map(|i| I::Str(G::Xzr, G::Sp, 8 * i)));
    code.extend([
        mov(0, sys::SIGCHLD),
        I::MovSp(x(1), G::Sp),
        mov(2, 0),
        mov(3, sys::SIGSET_SIZE),
        mov(8, sys::RT_SIGACTION),
        I::Svc,
        I::AddI(G::Sp, G::Sp, sys::SIGACTION_SIZE),
        // `execve(argv[1], &argv[1], NULL)` (at sp: argc, argv[0], argv[1]...), and exit
        // `EXEC_FAILED` if it fails.
        I::Ldr(x(0), G::Sp, 16),
        I::AddI(x(1), G::Sp, 16),
        mov(2, 0),
        mov(8, sys::EXECVE),
        I::Svc,
        mov(0, EXEC_FAILED),
        mov(8, sys::EXIT_GROUP),
        I::Svc,
    ]);
    run_support::executable_arm64(dir, &code)
}

fn x86_64_launcher(dir: &TempDir) -> PathBuf {
    // The kernel's `struct sigaction` is the handler, the flags, the restorer and the mask.
    let (flags, restorer, mask) = (0, 0, 0);
    let words = [mask, restorer, flags, SIG_IGN];
    let mut ignore: Vec<X> = Vec::new();
    for word in words {
        ignore.extend([X::MovRI(R::R11, word), X::Push(R::R11)]);
    }
    ignore.extend([
        X::MovRI(R::Rdi, SIGCHLD),
        X::MovRR(R::Rsi, R::Rsp),
        X::MovRI(R::Rdx, 0),
        X::MovRI(R::R10, SIGSET_SIZE),
        X::MovRI(R::Rax, RT_SIGACTION),
        X::Syscall,
        X::AluI(AluOp::Add, R::Rsp, SIGACTION_SIZE),
    ]);
    // `execve(argv[1], &argv[1], NULL)` (at rsp: argc, argv[0], argv[1]...), and exit
    // `EXEC_FAILED` if it fails.
    let argv1 = Mem::Base(R::Rsp, 16);
    let exec = [
        X::MovRM(R::Rdi, argv1.clone()),
        X::Lea(R::Rsi, argv1),
        X::MovRI(R::Rdx, 0),
        X::MovRI(R::Rax, EXECVE),
        X::Syscall,
        X::MovRI(R::Rdi, EXEC_FAILED),
        X::MovRI(R::Rax, EXIT_GROUP),
        X::Syscall,
    ];
    executable(dir, &[&ignore[..], &exec].concat(), Vec::new(), 0)
}

/// The launcher's exit status when it cannot run its argument.
const EXEC_FAILED: i64 = 127;

/// Runs `exe` through the launcher.
fn run_ignoring_sigchld(
    parent: &TempDir,
    exe: &std::path::Path,
    target: TargetName,
) -> Option<run_support::Ran> {
    let args = [exe.to_str().unwrap()];
    run_full(
        &launcher(parent, target),
        b"",
        Duration::from_secs(60),
        &[],
        None,
        &args,
    )
}

#[test]
fn a_test_executable_started_with_sigchld_ignored_still_reports_a_pass() {
    // With SIGCHLD ignored, the kernel reaps children itself and every Wait would fail with
    // no such child, reporting the test lost; the executable resets the signal at its start.
    each_target(|target| {
        let (tests, parent) = (
            TempDir::new(&format!("test-runs-sigchld-{}", target.flag())),
            TempDir::new(&format!("test-runs-parent-{}", target.flag())),
        );
        let bytes = match gloss::check_program(PASSING) {
            (_, Some(checked)) => checked.test_executable_for(target).expect("builds"),
            (diagnostics, None) => panic!("does not check: {diagnostics:?}"),
        };
        let path = tests.0.join("tests");
        std::fs::write(&path, bytes).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        if let Some(ran) = run_ignoring_sigchld(&parent, &path, target) {
            assert_eq!(ran.unwrap(), (0, REPORT.to_vec(), Vec::new()));
        }
    });
}

/// A module that forks a child exiting 0 and exits with `Wait`'s result for it, the first
/// thing it does being `DefaultChildSignal` when `reset` is set.
fn fork_and_wait(reset: bool) -> Module {
    let mut body = vec![Inst::Enter(1)];
    if reset {
        body.push(Inst::System(Prim::DefaultChildSignal));
    }
    body.extend([
        Inst::System(Prim::Fork),
        Inst::StoreSlot(1, A),
        Inst::Const(B, 0),
        Inst::Compare,
        Inst::JumpIf(Cond::Eq, Label(1)),
        Inst::LoadSlot(A, 1),
        Inst::Push(A),
        Inst::System(Prim::Wait),
        Inst::Push(A),
        Inst::System(Prim::Exit),
        Inst::Mark(Label(1)),
        Inst::Const(A, 0),
        Inst::Push(A),
        Inst::System(Prim::Exit),
    ]);
    let mut m = Module::default();
    m.functions.push(Function {
        name: "_start".into(),
        params: 0,
        slots: 1,
        body,
    });
    m
}

#[test]
fn the_launcher_really_ignores_sigchld_and_the_reset_undoes_it() {
    // The control for the test above: a Wait through the same launcher gives -10 (the low
    // byte of it is the status) unless the program resets the signal first.
    each_target(|target| {
        let status_of = |reset: bool, name: &str| {
            let (dir, parent) = (
                TempDir::new(&format!("{name}-{}", target.flag())),
                TempDir::new(&format!("test-runs-control-{}", target.flag())),
            );
            let backend = gloss::target::for_name(target).unwrap();
            let bytes = backend.executable(&fork_and_wait(reset)).unwrap();
            let path = dir.0.join("prog");
            std::fs::write(&path, bytes).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            run_ignoring_sigchld(&parent, &path, target).map(|ran| ran.unwrap().0)
        };
        if let (Some(plain), Some(reset)) = (
            status_of(false, "control-plain"),
            status_of(true, "control-reset"),
        ) {
            // On macOS an ignored `SIGCHLD` inherited across `exec` does not stop `waitpid`
            // (only a `signal` call in the process itself does; checked with a C program), so
            // the control has nothing to show there: both runs are 0.
            let plain_status = match target {
                TargetName::Arm64Macos => 0,
                _ => (-10i64 & 0xff) as i32,
            };
            assert_eq!((plain, reset), (plain_status, 0));
        }
    });
}
