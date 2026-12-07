//! Finds a way to run the executables of each target, builds tiny ones and runs them.
#![allow(dead_code)] // shared by several test crates, each using some of it

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gloss::ir::Global;
use gloss::target::TargetName;
use gloss::target::elf::{EM_X86_64, Image, write};
use gloss::target::runners::{host_runners, skip_lines};
use gloss::target::x86_64::encode::encode;
use gloss::target::x86_64::inst::{Sym, X};

pub const SKIP: &str = "run tests skipped: no x86-64 Linux runner (set GLOSS_RUNNER)";
pub const DEADLINE: Duration = Duration::from_secs(10);

/// Exit status, standard output and standard error; or why the program did not exit.
pub type Ran = Result<(i32, Vec<u8>, Vec<u8>), String>;

/// The command prefix that runs an x86-64 Linux executable, empty to run it directly, `None`
/// for no runner. Split on spaces by design (ruling M2-R11): a runner path with a space is
/// unsupported.
pub fn runner() -> Option<Vec<String>> {
    runner_for(TargetName::X86_64Linux)
}

/// Like `runner()` for any target, without a skip message.
pub fn runner_for(target: TargetName) -> Option<Vec<String>> {
    host_runners()
        .iter()
        .find(|(t, _)| *t == target)
        .map(|(_, r)| r.clone())
}

/// Every target with a runner and its command prefix (ruling P14). The skip line of a target
/// with no runner (arm64 Linux) is printed once, here, to standard error past the harness.
pub fn runners() -> Vec<(TargetName, Vec<String>)> {
    static NOTE: std::sync::Once = std::sync::Once::new();
    NOTE.call_once(|| {
        for line in skip_lines(host_runners()) {
            let _ = writeln!(std::io::stderr(), "{line}");
        }
    });
    host_runners().to_vec()
}

thread_local! {
    static CURRENT: std::cell::Cell<TargetName> = const { std::cell::Cell::new(TargetName::X86_64Linux) };
}

/// The target the `run*` functions of this thread run for: x86-64 Linux outside `each_target`.
pub fn current_target() -> TargetName {
    CURRENT.with(|c| c.get())
}

/// The targets a suite visits: x86-64 Linux always (its build-time checks need no runner, as at
/// base; its `run*` calls give `None` without one), then every other target with a runner.
pub fn visited(found: &[(TargetName, Vec<String>)]) -> Vec<TargetName> {
    let others = found.iter().map(|(t, _)| *t);
    let mut all = vec![TargetName::X86_64Linux];
    all.extend(others.filter(|t| *t != TargetName::X86_64Linux));
    all
}

/// Runs `body` once for x86-64 Linux and once for every other target with a runner (ruling
/// P15), the `run*` functions of this thread using that target's runner (they give `None`, after
/// the skip message, for a target with none: the body then does its build-only checks and
/// skips the runs). Every target is visited even when one fails; the failures are then raised
/// together, one per line, each with its target named first, as `arm64 Linux: ...`.
pub fn each_target(body: impl FnMut(TargetName)) {
    each_of(&visited(&runners()), body);
}

/// `each_target` over the given targets.
pub fn each_of(targets: &[TargetName], mut body: impl FnMut(TargetName)) {
    let mut failures = Vec::new();
    for &target in targets {
        CURRENT.with(|c| c.set(target));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| body(target)));
        CURRENT.with(|c| c.set(TargetName::X86_64Linux));
        if let Err(payload) = result {
            let message = match payload.downcast_ref::<String>() {
                Some(s) => s.clone(),
                None => payload
                    .downcast_ref::<&str>()
                    .map_or_else(|| "panicked".to_string(), |s| s.to_string()),
            };
            failures.push(format!("{}: {message}", target.display()));
        }
    }
    if !failures.is_empty() {
        panic!("{}", failures.join("\n"));
    }
}

/// Prints how many cases `suite` really ran for `target` (to standard error, past the harness's
/// capture) and fails when that is fewer than `min`: a runner that runs nothing must not pass.
pub fn count_cases(suite: &str, target: TargetName, ran: usize, min: usize) {
    if runner_for(target).is_none() {
        return; // nothing could run: the skip message has said so
    }
    let _ = writeln!(
        std::io::stderr(),
        "{suite}: {} ran {ran} cases",
        target.display()
    );
    assert!(ran >= min, "{suite}: ran {ran} cases, fewer than {min}");
}

/// `gloss build --target <current target> <source>`, ready to run.
pub fn build_command(source: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gloss"));
    cmd.arg("build")
        .arg(source)
        .arg("--target")
        .arg(current_target().flag());
    cmd
}

/// Prints the skip message straight to standard error, past the test harness's capture.
/// Once per test binary: the build-only checks go on, so a skipped run is not repeated per case.
pub fn skip() {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        let _ = writeln!(std::io::stderr(), "{SKIP}");
    });
}

/// The message for a memory-limit run left out because that target's runner ignores `ulimit -v`
/// (QEMU user emulation does); the suites' minimum case counts relax by one for each.
pub fn limits_skip(target: TargetName) -> String {
    format!(
        "memory-limit run skipped for {}: the runner ignores ulimit -v",
        target.display()
    )
}

/// Whether the runner enforces `ulimit -v` on x86-64 programs: `dd` needs a 200 MB buffer,
/// which a 64 MB limit must refuse. QEMU user emulation ignores the limit, so a program
/// meant to run out of memory would instead be killed by the machine's OOM killer.
pub fn limits_hold(prefix: &[String]) -> bool {
    // Probed once per runner: each target's machine answers for itself.
    static HOLD: std::sync::Mutex<Vec<(Vec<String>, bool)>> = std::sync::Mutex::new(Vec::new());
    let mut known = HOLD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, hold)) = known.iter().find(|(p, _)| p == prefix) {
        return *hold;
    }
    let probe = "ulimit -v 65536; dd if=/dev/zero of=/dev/null bs=200M count=1";
    let mut words = prefix.iter().map(String::as_str).chain(["sh", "-c", probe]);
    let program = words.next().expect("the probe has a program");
    let status = Command::new(program)
        .args(words)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("the runner starts");
    let hold = !status.success();
    known.push((prefix.to_vec(), hold));
    hold
}

/// Whether `id -u` says the runner's user is root, which ignores permission bits: a case that
/// relies on a mode 000 file or a read-only folder cannot fail there.
pub fn runs_as_root(prefix: &[String]) -> bool {
    let mut words = prefix.iter().map(String::as_str).chain(["id", "-u"]);
    let program = words.next().expect("the command has a program");
    let id = Command::new(program).args(words).output();
    id.expect("the runner starts").stdout.trim_ascii() == b"0"
}

/// Whether this process runs as root.
pub fn running_as_root() -> bool {
    runs_as_root(&[])
}

/// Runs `path` with `stdin`; `None` (after the skip message) when there is no runner.
pub fn run(path: &Path, stdin: &[u8]) -> Option<Ran> {
    run_within(path, stdin, DEADLINE)
}

pub fn run_within(path: &Path, stdin: &[u8], deadline: Duration) -> Option<Ran> {
    run_env(path, stdin, deadline, &[])
}

/// Like `run_within`, with extra environment variables (forwarded into the machine by
/// `ORBENV` under `orb`).
pub fn run_env(
    path: &Path,
    stdin: &[u8],
    deadline: Duration,
    vars: &[(&str, String)],
) -> Option<Ran> {
    run_limited(path, stdin, deadline, vars, None)
}

/// Like `run_env`, with `ulimit -v <kib>` applied in the shell that execs the program.
pub fn run_limited(
    path: &Path,
    stdin: &[u8],
    deadline: Duration,
    vars: &[(&str, String)],
    kib: Option<u64>,
) -> Option<Ran> {
    run_full(path, stdin, deadline, vars, kib, &[])
}

/// Like `run_limited`, with program arguments after the program's name.
pub fn run_full(
    path: &Path,
    stdin: &[u8],
    deadline: Duration,
    vars: &[(&str, String)],
    kib: Option<u64>,
    args: &[&str],
) -> Option<Ran> {
    run_core(path, stdin, deadline, vars, kib, args, None)
}

/// Like `run_full` with no variables, with `folder` as the program's current folder (set
/// with `current_dir` when run directly; under a runner the shell that runs the program
/// `cd`s there first) and `ulimit -v <kib>` applied when given.
pub fn run_case(
    path: &Path,
    stdin: &[u8],
    deadline: Duration,
    folder: &Path,
    args: &[&str],
    kib: Option<u64>,
) -> Option<Ran> {
    run_core(path, stdin, deadline, &[], kib, args, Some(folder))
}

fn run_core(
    path: &Path,
    stdin: &[u8],
    deadline: Duration,
    vars: &[(&str, String)],
    kib: Option<u64>,
    args: &[&str],
    folder: Option<&Path>,
) -> Option<Ran> {
    let Some(prefix) = runner_for(current_target()) else {
        skip();
        return None;
    };
    if kib.is_some() && !limits_hold(&prefix) {
        let _ = writeln!(std::io::stderr(), "{}", limits_skip(current_target()));
        return None;
    }
    // OrbStack's `orb` drops the tail of a program's stdout and stderr when the program exits
    // while output is still in flight, so under `orb` (the runner's first word, exactly; a
    // wrapped runner such as `env orb ...` is not covered) the program writes them to files in
    // its shared folder instead, read back once it has exited.
    let files = (prefix.first().map(String::as_str) == Some("orb")).then(|| {
        // Fresh names, so concurrent or repeated runs of one program never share a file.
        static RUNS: AtomicUsize = AtomicUsize::new(0);
        let n = RUNS.fetch_add(1, Ordering::SeqCst);
        let ext = |what: &str| path.with_extension(format!("{what}-{n}"));
        let files = (ext("stdout"), ext("stderr"));
        let _ = std::fs::remove_file(&files.0);
        let _ = std::fs::remove_file(&files.1);
        files
    });
    // The command line after the runner prefix. The paths, the limit, the folder and the
    // arguments are positional arguments of a fixed script, never interpolated into it:
    // the program, then the output files, the limit, the folder and the arguments.
    let limit = kib.map(|k| k.to_string());
    let mut tail: Vec<&std::ffi::OsStr> = vec![path.as_os_str()];
    let mut script = String::new();
    if let Some((o, e)) = &files {
        tail.extend([o.as_os_str(), e.as_os_str()]);
        script.push_str(r#"o="$1"; e="$2"; "#);
    }
    if let Some(l) = &limit {
        script.push_str(&format!(r#"ulimit -v "${}"; "#, tail.len()));
        tail.push(l.as_ref());
    }
    // Run directly, the folder is set with `current_dir` below; under a runner, by `cd`.
    if let Some(f) = folder.filter(|_| !prefix.is_empty()) {
        script.push_str(&format!(r#"cd "${}" || exit 125; "#, tail.len()));
        tail.push(f.as_os_str());
    }
    let own = tail.len() - 1;
    tail.extend(args.iter().map(std::ffi::OsStr::new));
    // A limit, a folder or output files still need the `exec` that runs the program.
    if own > 0 || !args.is_empty() {
        let redirect = if files.is_some() {
            r#" >"$o" 2>"$e""#
        } else {
            ""
        };
        script.push_str(&format!(r#"shift {own}; exec "$0" "$@"{redirect}"#));
    }
    let script = (!script.is_empty()).then_some(script);
    if let Some(script) = &script {
        tail.splice(0..0, ["sh".as_ref(), "-c".as_ref(), script.as_ref()]);
    }
    let mut cmd = match prefix.split_first() {
        Some((program, args)) => {
            let mut c = Command::new(program);
            c.args(args).args(&tail);
            c
        }
        None if script.is_some() => {
            let mut c = Command::new(tail[0]);
            c.args(&tail[1..]);
            c
        }
        None => Command::new(path),
    };
    if let (true, Some(folder)) = (prefix.is_empty(), folder) {
        cmd.current_dir(folder);
    }
    cmd.envs(vars.iter().map(|(k, v)| (k, v)));
    let names: Vec<&str> = vars.iter().map(|(k, _)| *k).collect();
    if !names.is_empty() {
        cmd.env("ORBENV", names.join(":"));
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // `ETXTBSY` (26): another test thread that forked while this executable was being written
    // can hold its write end for a moment, so the spawn is retried, as `gloss test` does.
    let mut tries = 0;
    let mut child = loop {
        match cmd.spawn() {
            Err(e) if e.raw_os_error() == Some(26) && tries < 5 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(10 << tries));
            }
            other => break other.expect("the runner starts"),
        }
    };
    let mut feed = child.stdin.take().expect("stdin");
    let input = stdin.to_vec();
    // A program may exit without reading its input: a broken pipe is not an error.
    let feeder = std::thread::spawn(move || drop(feed.write_all(&input)));
    let drain = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    };
    let out = drain(Box::new(child.stdout.take().expect("stdout")));
    let err = drain(Box::new(child.stderr.take().expect("stderr")));
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().expect("the program can be waited for") {
            break Some(s);
        }
        if start.elapsed() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let _ = feeder.join();
    let (mut out, mut err) = (out.join().expect("stdout"), err.join().expect("stderr"));
    if let (Some((o, e)), Some(_)) = (&files, status) {
        let read = read_back(o, e);
        let _ = (std::fs::remove_file(o), std::fs::remove_file(e));
        match read {
            Ok((o, e)) => {
                out.extend(o);
                err.extend(e);
            }
            Err(msg) => {
                let runner_err = String::from_utf8_lossy(&err);
                return Some(Err(format!("{msg}; runner stderr: {runner_err}")));
            }
        }
    }
    let stderr = String::from_utf8_lossy(&err);
    Some(match status {
        None => Err(format!("timed out after {deadline:?}; stderr: {stderr}")),
        Some(s) => match (s.code(), s.signal()) {
            (Some(code), _) => Ok((code, out, err)),
            (None, Some(sig)) => Err(format!("killed by signal {sig}; stderr: {stderr}")),
            (None, None) => Err(format!("ended without a status; stderr: {stderr}")),
        },
    })
}

/// The standard output and error a program redirected into files; an `Err` naming the file
/// that is missing or unreadable (never mistaken for empty output).
pub fn read_back(out: &Path, err: &Path) -> Result<(Vec<u8>, Vec<u8>), String> {
    let read = |p: &Path| {
        std::fs::read(p)
            .map_err(|e| format!("cannot read the program's output file {}: {e}", p.display()))
    };
    Ok((read(out)?, read(err)?))
}

/// A temporary folder under `target/`, which the Linux machine can see (the system temp
/// folder is not shared), removed on drop.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(name: &str) -> TempDir {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let dir = base.join(format!("{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temporary folder is created");
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Copies the files of `from` into `to`, creating folders as needed.
pub fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let dest = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_tree(&path, &dest);
        } else {
            std::fs::copy(&path, &dest).unwrap();
        }
    }
}

/// Writes an arm64 Linux executable (mode 0755) whose code is `xs`, with no data.
pub fn executable_arm64(dir: &TempDir, xs: &[gloss::target::arm64::inst::A]) -> PathBuf {
    let enc = gloss::target::arm64::encode::encode(xs).expect("the code encodes");
    assert!(enc.refs.is_empty(), "the code names no data");
    let img = Image {
        machine: gloss::target::elf::EM_AARCH64,
        align: 0x1_0000,
        code: enc.words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        entry: 0,
        fixups: Vec::new(),
        rodata: Vec::new(),
        symbols: HashMap::new(),
        data_size: 0,
        globals: HashMap::new(),
    };
    let path = dir.0.join("prog");
    std::fs::write(&path, write(&img).expect("the image is written")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Writes an executable (mode 0755) whose code is `xs`. `Sym::Text(0)` is the start of
/// `rodata` and `Global::OutBuf` the start of a data segment of `data_size` bytes.
pub fn executable(dir: &TempDir, xs: &[X], rodata: Vec<u8>, data_size: usize) -> PathBuf {
    let enc = encode(xs).expect("the code encodes");
    let img = Image {
        machine: EM_X86_64,
        align: 0x1000,
        code: enc.bytes,
        entry: 0,
        fixups: enc.fixups,
        rodata,
        symbols: HashMap::from([(Sym::Text(0), 0)]),
        data_size,
        globals: HashMap::from([(Global::OutBuf, 0)]),
    };
    let path = dir.0.join("prog");
    std::fs::write(&path, write(&img).expect("the image is written")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}
