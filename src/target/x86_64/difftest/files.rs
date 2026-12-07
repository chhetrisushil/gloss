//! Programs for the four file primitives, run in a real folder that holds the files the
//! test created (the program's current folder) and in `irsim` with the same files. Each step
//! writes its result and `b` (set beforehand, so a clobbered `b` shows); the files left
//! behind must agree too.

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::Path;

use super::runner::{DEADLINE, TempDir, run_in, under_orb};
use super::write_words;
use crate::ir::Reg::{A, B};
use crate::ir::{
    CWD, Cond, Data, ESCAPES, Function, Global, Inst, LINK, Label, Module, NOT_FOUND, OpenMode,
    Prim,
};
use crate::irsim::{self, Faults, Files};
use crate::target::TargetName;

const B_VALUE: i64 = 0x1111_2222_3333;
/// The descriptor the first successful `Open` gives (0 to 2 are standard).
const FD: i64 = 3;
const EBADF: i64 = -9;
const ENOTDIR: i64 = -20;

/// What a test puts in the folder: `(name, bytes)` files, folders, `(name, target)` links.
#[derive(Default)]
struct Setup {
    files: Vec<(&'static str, &'static str)>,
    folders: Vec<&'static str>,
    links: Vec<(&'static str, &'static str)>,
}

/// One step of a program: a primitive, its arguments, and whether to echo `out_buf` after.
struct Step {
    prim: Prim,
    args: Vec<Arg>,
    echo: usize,
}

enum Arg {
    Int(i64),
    Text(&'static str),
    OutBuf,
    /// The raw result of the last `Probe` (a descriptor, whatever the target makes of it).
    Probed,
}

/// The slots of `_start`: the raw result of the last `Probe`, and `b` while that is recorded.
const PROBED: u32 = 1;
const SAVED_B: u32 = 2;

fn probed_step(prim: Prim) -> Step {
    step(prim, vec![Arg::Probed])
}

fn step(prim: Prim, args: Vec<Arg>) -> Step {
    Step {
        prim,
        args,
        echo: 0,
    }
}

fn open(mode: OpenMode, path: &'static str) -> Step {
    open_in(mode, CWD, path)
}

/// `Open` relative to the folder descriptor `folder` (or `CWD`).
fn open_in(mode: OpenMode, folder: i64, path: &'static str) -> Step {
    let mut args = vec![Arg::Int(folder), Arg::Text(path)];
    if mode == OpenMode::Create {
        args.push(Arg::Int(0o644));
    }
    step(Prim::Open(mode), args)
}

/// `Create` with the given permissions.
fn create_with(path: &'static str, permissions: i64) -> Step {
    let args = vec![Arg::Int(CWD), Arg::Text(path), Arg::Int(permissions)];
    step(Prim::Open(OpenMode::Create), args)
}

fn fd_step(prim: Prim) -> Step {
    step(prim, vec![Arg::Int(FD)])
}

fn module(steps: &[Step]) -> Module {
    let mut m = Module::default();
    let mut body = vec![Inst::Enter(2)];
    for (i, s) in steps.iter().enumerate() {
        body.push(Inst::Const(B, B_VALUE));
        for arg in &s.args {
            match arg {
                Arg::Int(n) => body.push(Inst::Const(A, *n)),
                Arg::Text(t) => {
                    let mut bytes = t.as_bytes().to_vec();
                    bytes.push(0);
                    let id = m.text(&bytes);
                    body.extend([Inst::AddressOf(A, Data::Text(id)), Inst::AddImm(A, 8)]);
                }
                Arg::OutBuf => body.push(Inst::AddressOf(A, Data::Global(Global::OutBuf))),
                Arg::Probed => body.push(Inst::LoadSlot(A, PROBED)),
            }
            body.push(Inst::Push(A));
        }
        body.push(Inst::System(s.prim));
        if s.prim == Prim::Open(OpenMode::Probe) {
            // R19: a Probe's descriptor differs by target (macOS gives a pseudo-descriptor),
            // so the result is recorded by its sign: a non-negative one as 0, an error as
            // itself. The raw result stays in a slot for `Arg::Probed`; `b` is kept aside.
            let negative = Label(i as u32 + 1);
            body.extend([
                Inst::StoreSlot(PROBED, A),
                Inst::StoreSlot(SAVED_B, B),
                Inst::Const(B, 0),
                Inst::Compare,
                Inst::JumpIf(Cond::Lt, negative),
                Inst::Const(A, 0),
                Inst::Mark(negative),
                Inst::LoadSlot(B, SAVED_B),
            ]);
        }
        body.extend([Inst::Push(B), Inst::Push(A)]);
        body.extend(write_words(2));
        if s.echo > 0 {
            let len = i64::try_from(s.echo).unwrap();
            body.extend([
                Inst::Const(A, 1),
                Inst::Push(A),
                Inst::AddressOf(A, Data::Global(Global::OutBuf)),
                Inst::Push(A),
                Inst::Const(A, len),
                Inst::Push(A),
                Inst::System(Prim::Write),
            ]);
        }
    }
    body.extend([Inst::Const(A, 0), Inst::Push(A), Inst::System(Prim::Exit)]);
    m.functions.push(Function {
        name: "_start".into(),
        params: 0,
        slots: 2,
        body,
    });
    m
}

/// The files `setup` describes, as `irsim` keeps them.
fn model(setup: &Setup) -> Files {
    Files {
        files: setup
            .files
            .iter()
            .map(|(n, b)| (n.to_string(), b.as_bytes().to_vec()))
            .collect::<BTreeMap<_, _>>(),
        folders: setup.folders.iter().map(|f| f.to_string()).collect(),
        links: setup.links.iter().map(|(l, _)| l.to_string()).collect(),
        ..Files::default()
    }
}

/// The `(result, b)` words of each step in the program's standard output; `echo` bytes
/// follow the words of the step that asked for them.
fn results(out: &[u8], steps: &[Step]) -> Vec<i64> {
    let (mut at, mut found) = (0, Vec::new());
    for s in steps {
        let word =
            |i: usize| i64::from_le_bytes(out[at + 8 * i..at + 8 * i + 8].try_into().unwrap());
        assert_eq!(word(1), B_VALUE, "b did not survive {:?}", s.prim);
        found.push(word(0));
        at += 16 + s.echo;
    }
    found
}

/// Everything under `dir` except the runner's own files, as the in-memory model keeps it.
fn snapshot(dir: &Path) -> Files {
    fn walk(dir: &Path, rel: &str, out: &mut Files) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            if rel.is_empty() && name.starts_with("prog") {
                continue;
            }
            let path = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let kind = entry.file_type().unwrap();
            if kind.is_symlink() {
                out.links.insert(path);
            } else if kind.is_dir() {
                out.folders.insert(path.clone());
                walk(&entry.path(), &path, out);
            } else {
                out.files.insert(path, std::fs::read(entry.path()).unwrap());
            }
        }
    }
    let mut out = Files::default();
    walk(dir, "", &mut out);
    out
}

/// `ENOSYS`: what Rosetta, which runs the Linux machine on a Mac, gives for `openat2`.
const ENOSYS: i64 = -38;

/// Whether the machine that runs the programs knows the call behind `Open`: on Linux
/// `openat2` (Rosetta answers `ENOSYS`); macOS has no such call and always knows its own
/// `fstatat`, so it is true there.
fn has_path_open(target: TargetName) -> Option<bool> {
    let steps = [open(OpenMode::Probe, ".")];
    let dir = TempDir::new();
    let ran = run_in(target, &module(&steps), b"", DEADLINE, &dir)?;
    Some(results(&ran.expect("the program ends").1, &steps) != [ENOSYS])
}

/// Runs the program in `irsim` and, if `real` names a target, for real on it; both must give
/// `wants` as the step results, and the same output and files.
fn check(name: &str, setup: &Setup, steps: &[Step], wants: &[i64], real: Option<TargetName>) {
    let m = module(steps);
    let mut files = model(setup);
    let want = irsim::run_with(&m, "_start", b"", &[], Faults::default(), &mut files);
    assert_eq!(results(&want.stdout, steps), wants, "{name}: irsim");
    let Some(target) = real else {
        return;
    };
    let dir = TempDir::new();
    for f in &setup.folders {
        std::fs::create_dir_all(dir.0.join(f)).unwrap();
    }
    for (n, b) in &setup.files {
        std::fs::write(dir.0.join(n), b).unwrap();
    }
    for (l, target) in &setup.links {
        symlink(target, dir.0.join(l)).unwrap();
    }
    let Some(got) = run_in(target, &m, b"", DEADLINE, &dir) else {
        return;
    };
    let got = got.expect("the program ends");
    assert_eq!(got, (want.status, want.stdout, want.stderr), "{name}");
    super::ran_note(target, &format!("file {name}"));
    let (real, model) = (snapshot(&dir.0), (files.files, files.folders, files.links));
    assert_eq!(
        (real.files, real.folders, real.links),
        model,
        "{name}: files"
    );
}

/// Every primitive that takes a path refuses one that leaves the folder with `ESCAPES`, and
/// leaves the files as they were (R17: on macOS the shims check the bytes themselves).
pub fn escapes(target: TargetName) {
    let a = Setup {
        files: vec![("a.txt", "hello")],
        ..Setup::default()
    };
    let rename = |old, new| {
        step(
            Prim::Rename,
            vec![Arg::Int(FD), Arg::Text(old), Arg::Text(new)],
        )
    };
    let steps = [
        open(OpenMode::Read, "../x"),
        open(OpenMode::Read, "/a.txt"),
        open(OpenMode::Probe, "../a.txt"),
        open(OpenMode::Probe, "/a.txt"),
        open(OpenMode::Create, "../y"),
        open(OpenMode::Folder, ".."),
    ];
    check("path escapes", &a, &steps, &[ESCAPES; 6], Some(target));
    // `irsim` takes single names for `Rename` and answers `EINVAL` or `EBUSY` for these, so
    // only the real run is asked: each name is refused and nothing moves.
    let steps = [
        open(OpenMode::Folder, "."),
        rename("a.txt", "../z"),
        rename("../a.txt", "z"),
        rename("a.txt", "/z"),
        rename("..", "z"),
    ];
    let dir = TempDir::new();
    std::fs::write(dir.0.join("a.txt"), "hello").unwrap();
    let Some(ran) = run_in(target, &module(&steps), b"", DEADLINE, &dir) else {
        return;
    };
    let got = results(&ran.expect("the program ends").1, &steps);
    assert_eq!(
        got,
        [FD, ESCAPES, ESCAPES, ESCAPES, ESCAPES],
        "rename escapes"
    );
    super::ran_note(target, "file rename escapes");
    let real = snapshot(&dir.0);
    assert_eq!(real.files.keys().collect::<Vec<_>>(), ["a.txt"]);
    // R20: the macOS check is stricter than Linux, so these too are asked of the real run
    // only. Any `..` component is refused, even one that stays beneath the folder; a name that
    // only looks like it (`..a`, `a..`, `...`) is not refused and is just missing.
    let steps = [
        open(OpenMode::Folder, "sub/.."),
        open(OpenMode::Read, "sub/../a.txt"),
        open(OpenMode::Read, "..a"),
        open(OpenMode::Read, "a.."),
        open(OpenMode::Read, "..."),
    ];
    let dir = TempDir::new();
    std::fs::create_dir(dir.0.join("sub")).unwrap();
    std::fs::write(dir.0.join("a.txt"), "hello").unwrap();
    let Some(ran) = run_in(target, &module(&steps), b"", DEADLINE, &dir) else {
        return;
    };
    let got = results(&ran.expect("the program ends").1, &steps);
    let wants = [ESCAPES, ESCAPES, NOT_FOUND, NOT_FOUND, NOT_FOUND];
    assert_eq!(got, wants, "interior dotdot");
    super::ran_note(target, "file interior dotdot");
}

/// Runs every file program. Under `orb` on Rosetta, which lacks `openat2`, the real runs are
/// skipped, visibly, and only `irsim` is checked against the expected results; ENOSYS on any
/// other runner is a failure. The real runs are on `target`.
pub fn programs(target: TargetName) {
    let real = match has_path_open(target) {
        Some(true) => Some(target),
        // Rosetta, which `orb` may use on a Mac for x86-64, has no openat2: skip, visibly.
        Some(false) if target == TargetName::X86_64Linux && under_orb(target) => None,
        Some(false) => panic!("openat2 gives ENOSYS on a native runner"),
        None => None,
    };
    if real.is_none() {
        let note = "difftest files skipped: no runner, or `orb` on Rosetta lacks openat2\n";
        let _ = std::io::stderr().write_all(note.as_bytes());
    }
    let a = Setup {
        files: vec![("a.txt", "hello")],
        ..Setup::default()
    };
    let mut read = step(Prim::Read, vec![Arg::Int(FD), Arg::OutBuf, Arg::Int(5)]);
    read.echo = 5;
    let steps = [
        open(OpenMode::Read, "a.txt"),
        read,
        fd_step(Prim::Close),
        fd_step(Prim::Close),
    ];
    check("open read", &a, &steps, &[FD, 5, 0, EBADF], real);
    let missing = [open(OpenMode::Read, "nope")];
    check("missing", &a, &missing, &[NOT_FOUND], real);
    let escapes = [open(OpenMode::Read, "../x")];
    check("escapes", &a, &escapes, &[ESCAPES], real);
    let link = Setup {
        files: vec![("a.txt", "hello"), ("real/x", "in")],
        folders: vec!["real"],
        links: vec![("ln", "a.txt"), ("link", "real")],
    };
    let steps = [open(OpenMode::Read, "ln"), open(OpenMode::Folder, "ln")];
    check("link final", &link, &steps, &[LINK, LINK], real);
    // A link in the middle of the path, not the last component, must be refused too.
    let steps = [
        open(OpenMode::Read, "link/x"),
        open(OpenMode::Create, "link/y"),
        open(OpenMode::Probe, "link/x"),
        open(OpenMode::Read, "real/x"),
    ];
    check("link inside", &link, &steps, &[LINK, LINK, LINK, FD], real);

    let steps = [
        open(OpenMode::Probe, "a.txt"),
        probed_step(Prim::Close),
        open(OpenMode::Probe, "nope"),
    ];
    check("probe", &a, &steps, &[0, 0, NOT_FOUND], real);
    let old = Setup {
        files: vec![("t", "old bytes")],
        ..Setup::default()
    };
    let steps = [open(OpenMode::Create, "t"), fd_step(Prim::Close)];
    check("create truncates", &old, &steps, &[FD, 0], real);
    let rename = |from, to| {
        let names = vec![Arg::Int(FD), Arg::Text(from), Arg::Text(to)];
        step(Prim::Rename, names)
    };
    let steps = [
        open(OpenMode::Create, "t.new"),
        step(
            Prim::Write,
            vec![Arg::Int(FD), Arg::Text("data!"), Arg::Int(5)],
        ),
        fd_step(Prim::Sync),
        fd_step(Prim::Close),
        open(OpenMode::Folder, "."),
        rename("t.new", "t"),
        rename("t", "u"),
        fd_step(Prim::Sync),
        fd_step(Prim::Close),
    ];
    check(
        "create and rename",
        &old,
        &steps,
        &[FD, 5, 0, 0, FD, 0, 0, 0, 0],
        real,
    );
    let steps = [
        open(OpenMode::Folder, "."),
        fd_step(Prim::Sync),
        open(OpenMode::Folder, "a.txt"),
        step(Prim::Sync, vec![Arg::Int(77)]),
    ];
    check("sync folder", &a, &steps, &[FD, 0, ENOTDIR, EBADF], real);
    folder_cases(real);
    mode_cases(real);
    // Linux's `renameat` takes any name, so only the macOS shims, which check the bytes (R17),
    // are asked to refuse the escaping ones.
    if real == Some(TargetName::Arm64Macos) {
        self::escapes(TargetName::Arm64Macos);
    }
}

/// `Mode` reads the permission bits through any kind of descriptor, a probe included.
fn mode_cases(real: Option<TargetName>) {
    let setup = Setup {
        files: vec![("a.txt", "x"), ("sub/x", "in")],
        folders: vec!["sub"],
        ..Setup::default()
    };
    let steps = [
        open(OpenMode::Probe, "a.txt"),
        probed_step(Prim::Mode),
        probed_step(Prim::Close),
        open(OpenMode::Folder, "sub"),
        fd_step(Prim::Mode),
        step(Prim::Mode, vec![Arg::Int(77)]),
    ];
    check(
        "mode",
        &setup,
        &steps,
        &[0, 0o644, 0, FD, 0o755, EBADF],
        real,
    );
    // A created file gets the permissions asked for, less the umask's; a file that exists
    // keeps its own.
    let steps = [
        create_with("private", 0o600),
        fd_step(Prim::Mode),
        create_with("group", 0o640),
        step(Prim::Mode, vec![Arg::Int(FD + 1)]),
        create_with("wide", 0o666),
        step(Prim::Mode, vec![Arg::Int(FD + 2)]),
        create_with("a.txt", 0o600),
        step(Prim::Mode, vec![Arg::Int(FD + 3)]),
    ];
    let wants = [FD, 0o600, FD + 1, 0o640, FD + 2, 0o644, FD + 3, 0o644];
    check("created modes", &setup, &steps, &wants, real);
    // `SetMode` sets the bits exactly, the umask does not narrow them, on a file that exists.
    let steps = [
        open(OpenMode::Create, "a.txt"),
        step(Prim::SetMode, vec![Arg::Int(FD), Arg::Int(0o600)]),
        fd_step(Prim::Mode),
        step(Prim::SetMode, vec![Arg::Int(FD), Arg::Int(0o666)]),
        fd_step(Prim::Mode),
        step(Prim::SetMode, vec![Arg::Int(77), Arg::Int(0o600)]),
    ];
    check(
        "set mode",
        &setup,
        &steps,
        &[FD, 0, 0o600, 0, 0o666, EBADF],
        real,
    );
}

/// Opens and renames relative to a folder descriptor, as `save` does: "beneath" is the
/// descriptor's folder, not the current one.
fn folder_cases(real: Option<TargetName>) {
    let setup = Setup {
        files: vec![("a.txt", "top"), ("sub/x", "in")],
        folders: vec!["sub"],
        ..Setup::default()
    };
    let steps = [
        open(OpenMode::Folder, "sub"),
        open_in(OpenMode::Read, FD, "x"),
        open_in(OpenMode::Read, FD, "../a.txt"),
        open_in(OpenMode::Create, FD, "y"),
        open(OpenMode::Read, "/a.txt"),
        open(OpenMode::Probe, "sub"),
        probed_step(Prim::Mode),
    ];
    // The probe is recorded by its sign; `Mode` on it shows a wrong positive value.
    let wants = [FD, FD + 1, ESCAPES, FD + 2, ESCAPES, 0, 0o755];
    check("beneath a folder", &setup, &steps, &wants, real);
    let steps = [
        open(OpenMode::Folder, "sub"),
        step(
            Prim::Rename,
            vec![Arg::Int(FD), Arg::Text("x"), Arg::Text("z")],
        ),
        fd_step(Prim::Sync),
        fd_step(Prim::Close),
    ];
    check("rename in a folder", &setup, &steps, &[FD, 0, 0, 0], real);
}
