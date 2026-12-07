//! The `gloss` command line.

use std::io::Write;
use std::path::Path;

use crate::diag::Diagnostic;
use crate::format_source;
use crate::program::folder::StdFolder;
use crate::program::load::Unit;
use crate::step::term::Viewer;
use crate::step::term::run::run_loop;
use crate::step::term::session::session;
use crate::step::term::std_tty::StdTerminal;
use crate::step::term::tty::Terminal;
use crate::target::TargetName;

const USAGE: &str = "usage: gloss <command> <file.gloss>\ncommands: build, test, format, trace, explain, flowchart, step\noptions: --allow <file> (build, trace), --view terminal|web (step), --target x86-64-linux|arm64-linux|arm64-macos (build, test, trace, explain)\n";

/// Where questions to the person at the terminal go, and where their answers come from.
pub trait Prompt {
    /// Whether standard input is a terminal a person can answer at.
    fn is_terminal(&self) -> bool;
    /// Shows `question` and reads one line; `None` at the end of input.
    fn ask(&mut self, question: &str) -> Option<String>;
}

/// What `gloss build` was told beyond the source file.
pub struct BuildOptions {
    /// The files named by `--allow`, in the order given.
    pub allow: Vec<String>,
    /// The command, which the refusal to approve names.
    pub command: Command,
    /// The machine the program is built for.
    pub target: TargetName,
    /// The machine `gloss` runs on, which decides whether it can run the program.
    pub host: Host,
}

/// The commands that list and approve file permissions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Build,
    Trace,
}

impl std::fmt::Display for Command {
    /// The command's name as the refusal to approve says it: `Build` or `Trace`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Command::Build => "Build",
            Command::Trace => "Trace",
        })
    }
}

/// Every command `run` dispatches (the USAGE text names the same seven).
const COMMANDS: [&str; 7] = [
    "build",
    "format",
    "test",
    "trace",
    "explain",
    "flowchart",
    "step",
];

/// The commands that take `--allow` (the USAGE text names the same two).
const ALLOW_COMMANDS: [&str; 2] = ["build", "trace"];

/// The commands that take `--target` (the USAGE text names the same four).
const TARGET_COMMANDS: [&str; 4] = ["build", "test", "trace", "explain"];

/// The arguments of one command line.
#[derive(Debug, PartialEq)]
struct Args<'a> {
    command: &'a str,
    file: &'a str,
    allow: Vec<String>,
    /// The value of `--view`, which only `step` takes (P14).
    view: Option<String>,
    /// The value of `--target`, not yet looked up (P2).
    target: Option<String>,
}

/// The arguments after the command: the file, then any number of `--allow <file>`, one
/// `--target <name>` for the commands that build, or for `step` one `--view <name>`. A value
/// that is empty or starts with `-` is not a value.
fn parse_args(args: &[String]) -> Option<Args<'_>> {
    let (command, file) = (args.first()?, args.get(1)?);
    let (mut allow, mut view, mut target) = (Vec::new(), None, None);
    let mut rest = args[2..].iter();
    while let Some(arg) = rest.next() {
        let is_view = arg == "--view" && command == "step" && view.is_none();
        let is_target =
            arg == "--target" && TARGET_COMMANDS.contains(&command.as_str()) && target.is_none();
        let is_allow = arg == "--allow" && ALLOW_COMMANDS.contains(&command.as_str());
        if !is_view && !is_target && !is_allow {
            return None;
        }
        let value = rest.next()?;
        if value.is_empty() || value.starts_with('-') {
            return None;
        }
        if is_view {
            view = Some(value.clone());
        } else if is_target {
            target = Some(value.clone());
        } else {
            allow.push(value.clone());
        }
    }
    Some(Args {
        command,
        file,
        allow,
        view,
        target,
    })
}

/// The machine's operating system and architecture, as `std::env::consts` names them.
pub type Host = (&'static str, &'static str);

/// The target `--target` names, or the message that refuses it (P2). Without the flag it is
/// the host's own (P1): arm64 on arm64 Linux, arm64 macOS on an arm64 Mac, x86-64 Linux
/// everywhere else.
fn target_of(flag: Option<&str>, (os, arch): Host) -> Result<TargetName, String> {
    let Some(text) = flag else {
        return Ok(TargetName::host_for(os, arch));
    };
    match TargetName::parse(text) {
        None => Err(format!(
            "unknown target \"{text}\"; use x86-64-linux, arm64-linux or arm64-macos"
        )),
        // A target gloss cannot build for yet is refused here, before anything is read or
        // written, in `for_name`'s own words.
        Some(name) => crate::target::for_name(name).map(|_| name),
    }
}

/// Why `gloss <command>` cannot run a program built for `target` on this machine, if it
/// cannot (P3): the machine runs nothing, or runs another target's programs.
fn refusal_to_run(os: &str, arch: &str, target: TargetName, command: &str) -> Option<String> {
    use crate::testrun::host_runs;
    let host = TargetName::host_for(os, arch);
    let every = [
        TargetName::X86_64Linux,
        TargetName::Arm64Linux,
        TargetName::Arm64Macos,
    ];
    if every.into_iter().all(|each| !host_runs(os, arch, each)) {
        let what = if command == "test" {
            "tests"
        } else {
            "programs"
        };
        return Some(format!(
            "gloss {command} runs {what} on Linux or arm64 macOS only"
        ));
    }
    if host_runs(os, arch, target) {
        return None;
    }
    let machine = host.display();
    Some(format!(
        "gloss {command} runs programs for this machine only ({machine})"
    ))
}

/// Runs one command; returns the exit status (0 success, 3 anything else).
pub fn run(
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    prompt: &mut dyn Prompt,
) -> i32 {
    let real_env =
        |key: &str| std::env::var_os(key).map(|value| value.to_string_lossy().into_owned());
    run_in(args, out, err, prompt, &mut StdTerminal::new(), &real_env)
}

/// `run` with the terminal and the environment given, so tests can give a fake of each.
pub fn run_in(
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    prompt: &mut dyn Prompt,
    term: &mut dyn Terminal,
    env: &dyn Fn(&str) -> Option<String>,
) -> i32 {
    let host = (std::env::consts::OS, std::env::consts::ARCH);
    run_on(host, args, out, err, prompt, term, env)
}

/// `run_in` on a machine given, so tests can pretend to be another one.
pub fn run_on(
    host: Host,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    prompt: &mut dyn Prompt,
    term: &mut dyn Terminal,
    env: &dyn Fn(&str) -> Option<String>,
) -> i32 {
    let Some(Args {
        command,
        file,
        allow,
        view,
        target,
    }) = parse_args(args)
    else {
        let _ = err.write_all(USAGE.as_bytes());
        return 3;
    };
    if !COMMANDS.contains(&command) {
        let _ = err.write_all(USAGE.as_bytes());
        return 3;
    }
    let target = match target_of(target.as_deref(), host) {
        Ok(target) => target,
        Err(message) => {
            let _ = writeln!(err, "{message}");
            return 3;
        }
    };
    // The view is checked before the file is looked at (P14, X22).
    if command == "step" {
        if let Err(code) = check_view(view.as_deref(), err) {
            return code;
        }
    }
    let name = Path::new(file)
        .file_name()
        .map_or(file.to_string(), |n| n.to_string_lossy().into());
    // The program's executable is named by dropping `.gloss`; without it the two could clash.
    if name.strip_suffix(".gloss").is_none_or(str::is_empty) {
        let _ = writeln!(err, "the source file must end in .gloss");
        return 3;
    }
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) => {
            let _ = writeln!(err, "cannot read {file}: {e}");
            return 3;
        }
    };
    match command {
        "build" => {
            let options = BuildOptions {
                allow,
                command: Command::Build,
                target,
                host,
            };
            build(Path::new(file), &name, &text, &options, prompt, out, err)
        }
        "test" => test(file, &name, &text, target, host, out, err),
        "explain" => explain(file, &name, &text, target, out, err),
        "flowchart" => flowchart(file, &name, &text, out, err),
        "trace" => {
            let options = BuildOptions {
                allow,
                command: Command::Trace,
                target,
                host,
            };
            trace(Path::new(file), &name, &text, &options, prompt, out, err)
        }
        "format" => format(file, &name, &text, out, err),
        "step" if view.as_deref() == Some("web") => step_web(file, &name, &text, out, err),
        "step" => step_terminal(term, env, file, &name, &text, err),
        _ => unreachable!("checked against COMMANDS"),
    }
}

/// Refuses a missing or unknown `--view` with status 3 (P14); `Ok` for `terminal` or `web`.
fn check_view(view: Option<&str>, err: &mut dyn Write) -> Result<(), i32> {
    match view {
        Some("terminal" | "web") => Ok(()),
        None => {
            let _ = writeln!(err, "gloss step needs --view terminal or --view web");
            Err(3)
        }
        Some(other) => {
            let _ = writeln!(
                err,
                "unknown view \"{other}\"; use --view terminal or --view web"
            );
            Err(3)
        }
    }
}

/// `gloss step --view terminal`, once the file is read. The checks run in the order the
/// web view's do (P4): the program, the trace, and only then the terminal and its locale,
/// so nothing touches `stty` unless the view can run.
fn step_terminal(
    term: &mut dyn Terminal,
    env: &dyn Fn(&str) -> Option<String>,
    path: &str,
    name: &str,
    text: &str,
    err: &mut dyn Write,
) -> i32 {
    let (checked, timeline) = match load_timeline(path, name, text, err) {
        Ok(loaded) => loaded,
        Err(status) => return status,
    };
    if !term.is_terminal() {
        let _ = writeln!(err, "gloss step --view terminal needs a terminal");
        return 3;
    }
    if let Some(refusal) = locale_refusal(env) {
        let _ = writeln!(err, "{refusal}");
        return 3;
    }
    let colour = env("NO_COLOR").is_none_or(|v| v.is_empty());
    let mut viewer = Viewer::new(timeline, checked.text_charts());
    session(term, err, |t| run_loop(t, &mut viewer, colour))
}

/// R8: the first of LC_ALL, LC_CTYPE and LANG that is set and not empty decides the
/// locale; it must name UTF-8. No variable set is accepted.
fn locale_refusal(env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let (var, value) = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .find_map(|var| env(var).filter(|v| !v.is_empty()).map(|v| (var, v)))?;
    // `lang_COUNTRY.codeset@modifier`, or the bare codeset (`UTF-8`, as macOS has it).
    let lower = value.to_lowercase();
    let codeset = lower.split_once('.').map_or(&lower[..], |(_, rest)| rest);
    if matches!(codeset.split('@').next(), Some("utf-8" | "utf8")) {
        return None;
    }
    Some(format!(
        "gloss step --view terminal needs a UTF-8 terminal ({var} is {value})"
    ))
}

/// The most steps a page has before its size is reported (P15).
const SIZE_REPORT_STEPS: usize = 100_000;

/// `gloss step --view web`: check the program, replay `NAME.trace` (which is never made or
/// run here) and write `NAME.step.html` beside the source. Every refusal is status 3, and
/// none leaves a page behind, because the page is written last.
fn step_web(path: &str, name: &str, text: &str, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let (checked, timeline) = match load_timeline(path, name, text, err) {
        Ok(loaded) => loaded,
        Err(status) => return status,
    };
    let page = checked.step_page(name, &timeline);
    let page_name = format!("{}.step.html", name.strip_suffix(".gloss").unwrap_or(name));
    let target = Path::new(path).with_extension("step.html");
    if let Err(e) = write_atomically(&target, page.as_bytes(), Some(0o644)) {
        let _ = writeln!(err, "{page_name} cannot be written: {e}");
        return 3;
    }
    let count = timeline.steps.len();
    let steps = if count == 1 {
        "1 step".to_string()
    } else {
        format!("{count} steps")
    };
    let _ = writeln!(out, "Wrote {page_name}\n{steps}");
    if count > SIZE_REPORT_STEPS {
        let _ = writeln!(out, "the page is {} bytes", page.len());
    }
    0
}

/// The program checked and `NAME.trace` replayed against it, for both step views (P23).
/// Every refusal (a program that does not check, a trace that is missing, stale, unreadable
/// or does not fit) is printed on `err` and is status 3.
fn load_timeline(
    path: &str,
    name: &str,
    text: &str,
    err: &mut dyn Write,
) -> Result<(crate::Checked, crate::step::Timeline), i32> {
    let checked = checked_or_status(Path::new(path), name, text, err)?;
    let trace_name = format!("{}.trace", name.strip_suffix(".gloss").unwrap_or(name));
    let trace_path = Path::new(path).with_extension("trace");
    let trace_meta = match std::fs::metadata(&trace_path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let _ = writeln!(err, "{trace_name} not found; run gloss trace {name} first");
            return Err(3);
        }
        Err(e) => {
            let _ = writeln!(err, "{trace_name} cannot be read: {e}");
            return Err(3);
        }
    };
    // P16: strictly older is stale; equal times pass. A modified time that cannot be read
    // (on either file) skips the check, and the trace is accepted (R24). Every refusal
    // leaves an existing page untouched: the page is only replaced by a successful write.
    let modified = |m: &std::fs::Metadata| m.modified().ok();
    // The main file first, then each used file in load order (Q16), by its path from the
    // main file's folder.
    let folder = parent_of(Path::new(path));
    let files = checked.units().iter().map(|u| match &u.path {
        Some(p) => (p.as_str(), folder.join(p)),
        None => (name, Path::new(path).to_path_buf()),
    });
    for (shown, file) in files {
        let time = std::fs::metadata(file).ok().and_then(|m| modified(&m));
        if let (Some(trace), Some(source)) = (modified(&trace_meta), time) {
            if trace < source {
                let _ = writeln!(
                    err,
                    "{trace_name} is older than {shown}; run gloss trace {name} again"
                );
                return Err(3);
            }
        }
    }
    let trace = match std::fs::read_to_string(&trace_path) {
        Ok(trace) => trace,
        Err(e) => {
            let _ = writeln!(err, "{trace_name} cannot be read: {e}");
            return Err(3);
        }
    };
    match checked.timeline(&trace) {
        Ok(timeline) => Ok((checked, timeline)),
        Err(e) => {
            let _ = writeln!(err, "{}", step_refusal(&e, name, &trace_name));
            Err(3)
        }
    }
}

/// The refusal for a trace that does not replay (P9).
fn step_refusal(e: &crate::step::StepError, name: &str, trace_name: &str) -> String {
    use crate::step::ErrorKind;
    match e.kind {
        ErrorKind::Unreadable => format!("{trace_name} line {} cannot be read ({})", e.line, e.why),
        // Line 0 is a program with no `start`; the checker rejects that first, so no test
        // reaches this arm (X15).
        ErrorKind::NoFit if e.line == 0 => format!("{name} has no feature start"),
        ErrorKind::NoFit => format!(
            "{trace_name} line {} does not fit {name} ({}); run gloss trace {name} again",
            e.line, e.why
        ),
    }
}

/// Checks the program whose main file is `path`, reading the files it uses from the main
/// file's folder; an empty folder part means the current folder.
fn check_in_folder(
    path: &Path,
    name: &str,
    text: &str,
) -> (Vec<Diagnostic>, Option<crate::Checked>) {
    crate::check_files(name, text, &StdFolder::new(parent_of(path)))
}

/// The folder of a program: its main file's parent, empty when the name has none.
fn parent_of(path: &Path) -> &Path {
    path.parent().unwrap_or(Path::new(""))
}

/// Checks the program and prints its diagnostics, sorted, on `err`. `Err(3)` if any is an
/// error; the program is checked without errors otherwise.
fn checked_or_status(
    path: &Path,
    name: &str,
    text: &str,
    err: &mut dyn Write,
) -> Result<crate::Checked, i32> {
    let (mut diagnostics, checked) = check_in_folder(path, name, text);
    crate::diag::sort(&mut diagnostics);
    for d in &diagnostics {
        let _ = writeln!(err, "{}", d.render());
    }
    // `check_program` gives no program when a diagnostic is an error.
    checked.ok_or(3)
}

/// `gloss test`: check, then build and run the program's tests from a private folder.
/// Nothing is written beside the source, and `.allow` is never read.
fn test(
    path: &str,
    name: &str,
    text: &str,
    target: TargetName,
    (os, arch): Host,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let checked = match checked_or_status(Path::new(path), name, text, err) {
        Ok(checked) => checked,
        Err(status) => return status,
    };
    if checked.test_count() == 0 {
        let _ = writeln!(out, "No tests in {name}");
        return 0;
    }
    // After the errors above, so a Mac user still sees them.
    if let Some(refusal) = refusal_to_run(os, arch, target, "test") {
        let _ = writeln!(err, "{refusal}");
        return 3;
    }
    match checked.test_executable_for(target) {
        Ok(bytes) => crate::testrun::run_test_executable(&bytes, out, err),
        Err(d) => {
            let _ = writeln!(err, "{}", d.render());
            3
        }
    }
}

/// `gloss explain`: check, then write the listing of what the compiler made. Nothing is
/// written beside the source and nothing is asked.
fn explain(
    path: &str,
    name: &str,
    text: &str,
    target: TargetName,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let checked = match checked_or_status(Path::new(path), name, text, err) {
        Ok(checked) => checked,
        Err(status) => return status,
    };
    let listing = match checked.explanation_for(name, target) {
        Ok(listing) => listing,
        Err(d) => {
            let _ = writeln!(err, "{}", d.render());
            return 3;
        }
    };
    if out
        .write_all(listing.as_bytes())
        .and_then(|()| out.flush())
        .is_err()
    {
        let _ = writeln!(err, "cannot write the explanation");
        return 3;
    }
    0
}

/// `gloss flowchart`: check, then write one SVG per feature of every file, each beside that
/// file (under the main file's folder), and the overview of a program of several files last.
/// Nothing is asked. A file that cannot be written stops the command; the files before it stay.
fn flowchart(path: &str, name: &str, text: &str, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let checked = match checked_or_status(Path::new(path), name, text, err) {
        Ok(checked) => checked,
        Err(status) => return status,
    };
    let folder = parent_of(Path::new(path));
    let charts = checked
        .flowcharts(name)
        .into_iter()
        .chain(checked.overview(name));
    for (svg_name, svg) in charts {
        let target = folder.join(&svg_name);
        if let Err(e) = write_atomically(&target, svg.as_bytes(), Some(0o644)) {
            let _ = writeln!(err, "{svg_name} cannot be written: {e}");
            return 3;
        }
        let _ = writeln!(out, "Wrote {svg_name}");
    }
    0
}

/// The steps `build` and `trace` share: diagnostics, the `.gloss` clash rule, the `--allow`
/// flags and the file approval. `Err(status)` stops the command.
fn prepare(
    path: &Path,
    name: &str,
    text: &str,
    options: &BuildOptions,
    prompt: &mut dyn Prompt,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<crate::Checked, i32> {
    let (mut diagnostics, outcome) =
        crate::check_files_keeping(name, text, &StdFolder::new(parent_of(path)));
    // A program with a check error gives no `Checked`, but the files it loaded are still
    // used for the clash check, so the clashes are shown with the errors.
    let units = match &outcome {
        Ok(checked) => checked.units(),
        Err(loaded) => loaded.as_ref().map_or(&[][..], |l| &l.units[..]),
    };
    let clashes = executable_clashes(name, units, &diagnostics);
    diagnostics.extend(clashes);
    crate::diag::sort(&mut diagnostics);
    for d in &diagnostics {
        let _ = writeln!(err, "{}", d.render());
    }
    if diagnostics.iter().any(|d| d.is_error()) {
        return Err(3);
    }
    let checked = outcome.map_err(|_| 3)?;
    // After the errors above, so a Mac user still sees them, and before the approval can
    // write an `.allow` file.
    if options.command == Command::Trace {
        let (os, arch) = options.host;
        if let Some(refusal) = refusal_to_run(os, arch, options.target, "trace") {
            let _ = writeln!(err, "{refusal}");
            return Err(3);
        }
    }
    let entries = checked.permissions();
    crate::approve::check_flags(&entries, &options.allow, err).map_err(|_| 3)?;
    if !entries.is_empty() {
        let _ = out.write_all(crate::permissions::render(&entries).as_bytes());
        crate::approve::approve(path, name, &entries, options, prompt, out, err)?;
    }
    Ok(checked)
}

fn build(
    path: &Path,
    name: &str,
    text: &str,
    options: &BuildOptions,
    prompt: &mut dyn Prompt,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let checked = match prepare(path, name, text, options, prompt, out, err) {
        Ok(checked) => checked,
        Err(status) => return status,
    };
    let Some(bytes) = rendered_or_none(checked.executable_for(options.target), err) else {
        return 3;
    };
    let executable = path.with_extension("");
    if let Err(e) = write_atomically(&executable, &bytes, Some(0o755)) {
        let _ = writeln!(err, "cannot write {}: {e}", executable.display());
        return 3;
    }
    let _ = writeln!(out, "Built {}", name.strip_suffix(".gloss").unwrap_or(name));
    0
}

/// The bytes of a built executable, or `None` after printing why it could not be built.
fn rendered_or_none(built: Result<Vec<u8>, Diagnostic>, err: &mut dyn Write) -> Option<Vec<u8>> {
    built
        .inspect_err(|d| {
            let _ = writeln!(err, "{}", d.render());
        })
        .ok()
}

/// Lets the narrator and the runner both write to the one error stream.
struct Shared<'a, 'b>(&'a std::cell::RefCell<&'b mut dyn Write>);

impl Write for Shared<'_, '_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.borrow_mut().flush()
    }
}

/// What the event lines showed so far.
struct TraceState {
    /// The trace file's name, for its write errors.
    label: String,
    /// A `fail` event was seen.
    failed: bool,
    /// Why a line could not be read (`event N: <why>`); the run was stopped for it.
    unreadable: Option<String>,
}

/// Handles one event line: writes it and its newline to the trace file (a bad line too, so the
/// file is the program's output byte for byte), then narrates it. An error stops the run: a
/// write failure carries its message (`<name>.trace cannot be written: ...`), an unreadable
/// event is recorded in `state` and ends the run with a plain error.
fn handle_line(
    line: &str,
    file: &mut dyn Write,
    narrator: &mut crate::trace::narrate::Narrator,
    out: &mut dyn Write,
    err: &mut dyn Write,
    state: &mut TraceState,
) -> std::io::Result<()> {
    // One write for the line and its newline, flushed at once: a Ctrl-C keeps every line so far.
    let mut bytes = Vec::with_capacity(line.len() + 1);
    bytes.extend_from_slice(line.as_bytes());
    bytes.push(b'\n');
    let written = file.write_all(&bytes).and_then(|()| file.flush());
    written.map_err(|e| {
        std::io::Error::new(e.kind(), format!("{} cannot be written: {e}", state.label))
    })?;
    let narrated = narrator.line(line, out, err).map_err(|e| {
        std::io::Error::new(e.kind(), format!("cannot write the trace output: {e}"))
    })?;
    match narrated {
        Ok(crate::trace::narrate::Narrated::Failed) => state.failed = true,
        Ok(_) => {}
        Err(why) => {
            state.unreadable = Some(why);
            return Err(std::io::Error::other("unreadable event"));
        }
    }
    Ok(())
}

/// The status and the message for the end of a traced run. An unreadable event wins (3), then
/// a run error (3). A finished run is 0, or 2 when a `fail` event was seen; any other end is
/// 2 with the status in the message.
fn trace_outcome(
    ended: std::io::Result<crate::testrun::TraceEnd>,
    failed: bool,
    unreadable: Option<String>,
) -> (i32, Option<String>) {
    use crate::testrun::TraceEnd;
    if let Some(why) = unreadable {
        let message = format!("the traced run wrote an event gloss cannot read ({why})");
        return (3, Some(message));
    }
    match ended {
        Err(e) => (3, Some(e.to_string())),
        Ok(TraceEnd::Exited(0)) if !failed => (0, None),
        Ok(TraceEnd::Exited(0 | 2)) if failed => (2, None),
        Ok(TraceEnd::Exited(n) | TraceEnd::Unfinished(n)) => {
            let message = format!("the traced run ended without finishing (status {n})");
            (2, Some(message))
        }
    }
}

/// `gloss trace`: the steps of `build`, then run the traced executable, write each event line
/// to the `.trace` file beside the source and narrate it. 0 if the program ran to its end, 2 if
/// it failed or did not finish, 3 for a problem of gloss's own, 4 for no approval.
fn trace(
    path: &Path,
    name: &str,
    text: &str,
    options: &BuildOptions,
    prompt: &mut dyn Prompt,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let checked = match prepare(path, name, text, options, prompt, out, err) {
        Ok(checked) => checked,
        Err(status) => return status,
    };
    // `prepare` has refused a target this machine does not run.
    let Some(bytes) = rendered_or_none(checked.trace_executable_for(options.target), err) else {
        return 3;
    };
    let trace_path = path.with_extension("trace");
    let label = trace_path.file_name().map_or_else(
        || trace_path.display().to_string(),
        |n| n.to_string_lossy().into(),
    );
    let mut file = match std::fs::File::create(&trace_path) {
        Ok(file) => std::io::BufWriter::new(file),
        Err(e) => {
            let _ = writeln!(err, "{label} cannot be written: {e}");
            return 3;
        }
    };
    let mut state = TraceState {
        label,
        failed: false,
        unreadable: None,
    };
    // The narrator borrows `checked`'s programs, so it lives only inside this block.
    let ended = {
        let mut narrator = crate::trace::narrate::Narrator::for_units(checked.units());
        let borrowed: &mut dyn Write = &mut *err;
        let shared = std::cell::RefCell::new(borrowed);
        let mut on_line = |line: &str| {
            let mut err = Shared(&shared);
            handle_line(line, &mut file, &mut narrator, out, &mut err, &mut state)
        };
        crate::testrun::run_traced(&bytes, &mut on_line, &mut Shared(&shared))
    };
    // The file is complete before any message is printed, on every way the run ended.
    let outcome = trace_outcome(ended, state.failed, state.unreadable);
    let (status, message) = flushed(&mut file, &state.label, outcome);
    if let Some(message) = message {
        let _ = writeln!(err, "{message}");
    }
    status
}

/// Flushes the trace file; a failure to do so is a status 3 with its reason, unless the run
/// already ended with a status 3 and its own message.
fn flushed(
    file: &mut dyn Write,
    label: &str,
    outcome: (i32, Option<String>),
) -> (i32, Option<String>) {
    match file.flush() {
        Ok(()) => outcome,
        Err(_) if outcome.0 == 3 => outcome,
        Err(e) => (3, Some(format!("{label} cannot be written: {e}"))),
    }
}

/// A table file named like the program's executable (the source name without `.gloss`)
/// would be overwritten by the build, so it is refused on the table's line. A table whose
/// line already has an error (a bad or repeated file name) is left to that error. Every file's
/// tables are checked, and a line is told apart by its file as well as its number.
fn executable_clashes(name: &str, units: &[Unit], found: &[Diagnostic]) -> Vec<Diagnostic> {
    let executable = name.strip_suffix(".gloss").unwrap_or(name);
    let mut clashes = Vec::new();
    for (u, unit) in units.iter().enumerate() {
        let file = unit.path.as_ref().map(|p| (u as u32, p.clone()));
        let has_error = |line| {
            let same = |d: &Diagnostic| d.line == Some(line) && d.file == file;
            found.iter().any(|d| d.is_error() && same(d))
        };
        for t in unit.program.tables() {
            if t.path == executable && !has_error(t.line) {
                let msg = format!(
                    "{} is the name of this program's executable; choose another file name",
                    t.path
                );
                let d = Diagnostic::error(&unit.src, t.line, msg);
                clashes.push(match &file {
                    Some((index, path)) => d.in_file(*index, path),
                    None => d,
                });
            }
        }
    }
    clashes
}

fn format(path: &str, name: &str, text: &str, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let formatted = match format_source(text) {
        Ok(f) => f,
        Err(d) => {
            let _ = writeln!(err, "{}", d.render());
            return 3;
        }
    };
    if formatted == text {
        let _ = writeln!(out, "{name} is already formatted");
    } else if let Err(e) = write_atomically(Path::new(path), formatted.as_bytes(), None) {
        let _ = writeln!(err, "cannot write {path}: {e}");
        return 3;
    } else {
        let _ = writeln!(out, "Formatted {name}");
    }
    0
}

/// Replaces the file at `path` with `text` by writing a short-named temporary file beside it
/// and renaming it over the original, so an interrupted write cannot truncate the user's
/// source. A symlink is followed (the real file is replaced, the link stays a link), a
/// read-only file is refused, and the original's permissions are kept. With a `mode`, the
/// file gets that mode instead, and need not exist yet.
pub(crate) fn write_atomically(
    path: &Path,
    bytes: &[u8],
    mode: Option<u32>,
) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let (real, permissions) = match mode {
        Some(mode) => (path.to_path_buf(), std::fs::Permissions::from_mode(mode)),
        None => {
            let real = std::fs::canonicalize(path)?;
            let permissions = std::fs::metadata(&real)?.permissions();
            (real, permissions)
        }
    };
    if mode.is_none() && permissions.readonly() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "the file is read-only",
        ));
    }
    // O_EXCL, so a link planted at the temporary name is never followed.
    let (mut file, temp) = (0..100)
        .find_map(|n| {
            let name = format!(".gloss-write-{}-{n}.tmp", std::process::id());
            let temp = real.with_file_name(name);
            let opened = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp);
            match opened {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                other => Some(other.map(|f| (f, temp))),
            }
        })
        .unwrap_or_else(|| Err(std::io::Error::other("no free temporary file name")))?;
    let result = (|| {
        file.write_all(bytes)?;
        file.set_permissions(permissions)?;
        file.sync_all()?;
        std::fs::rename(&temp, &real)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder for one test, removed afterwards.
    fn folder(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("gloss-write-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_link_at_the_temporary_name_is_never_followed() {
        let dir = folder("link");
        let victim = dir.join("victim");
        std::fs::write(&victim, "keep").unwrap();
        let first = dir.join(format!(".gloss-write-{}-0.tmp", std::process::id()));
        std::os::unix::fs::symlink(&victim, &first).unwrap();
        write_atomically(&dir.join("t.allow"), b"new", Some(0o644)).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("t.allow")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        assert!(std::fs::symlink_metadata(&first).unwrap().is_symlink());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn writing_stops_when_every_temporary_name_is_taken() {
        let dir = folder("full");
        for n in 0..100 {
            let name = format!(".gloss-write-{}-{n}.tmp", std::process::id());
            std::fs::write(dir.join(name), "").unwrap();
        }
        let e = write_atomically(&dir.join("t.allow"), b"new", Some(0o644)).unwrap_err();
        assert_eq!(e.to_string(), "no free temporary file name");
        assert!(!dir.join("t.allow").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_timeline_refuses_in_the_web_views_words() {
        let dir = folder("timeline");
        let path = dir.join("x.gloss");
        let text = "feature start\n  show \"hi\"\n";
        std::fs::write(&path, text).unwrap();
        let path = path.to_str().unwrap();
        let refusal = |path: &str| {
            let mut err = Vec::new();
            let got = load_timeline(path, "x.gloss", text, &mut err);
            (got.err(), String::from_utf8(err).unwrap())
        };
        assert_eq!(
            refusal(path),
            (
                Some(3),
                "x.trace not found; run gloss trace x.gloss first\n".to_string()
            )
        );
        let trace = dir.join("x.trace");
        std::fs::write(&trace, "{\"line\":2,\"event\":\"show\",\"text\":\"hi\"}\n").unwrap();
        let at = |secs: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        for (file, secs) in [
            (&dir.join("x.gloss"), 1_700_000_010),
            (&trace, 1_700_000_009),
        ] {
            let f = std::fs::OpenOptions::new().write(true).open(file).unwrap();
            f.set_modified(at(secs)).unwrap();
        }
        assert_eq!(
            refusal(path),
            (
                Some(3),
                "x.trace is older than x.gloss; run gloss trace x.gloss again\n".to_string()
            )
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// In 3a nothing may ask a question, so any call fails the test.
    struct FakePrompt {
        terminal: bool,
    }

    impl Prompt for FakePrompt {
        fn is_terminal(&self) -> bool {
            self.terminal
        }
        fn ask(&mut self, question: &str) -> Option<String> {
            panic!("unexpected question: {question}");
        }
    }

    fn run_with(a: &[&str]) -> (i32, String) {
        let args: Vec<String> = a.iter().map(|s| s.to_string()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(
            &args,
            &mut out,
            &mut err,
            &mut FakePrompt { terminal: true },
        );
        (code, String::from_utf8(err).unwrap())
    }

    fn usage_error(a: &[&str]) {
        let (code, err) = run_with(a);
        assert_eq!((code, err.as_str()), (3, USAGE), "{a:?}");
    }

    #[test]
    fn allow_without_a_name_is_a_usage_error() {
        usage_error(&["build", "x.gloss", "--allow"]);
    }

    #[test]
    fn allow_needs_a_real_file_name() {
        usage_error(&["build", "x.gloss", "--allow", ""]);
        usage_error(&["build", "x.gloss", "--allow", "--allow", "x.csv"]);
        usage_error(&["build", "x.gloss", "--allow", "-q"]);
    }

    #[test]
    fn allow_has_one_spelling_and_follows_the_file() {
        usage_error(&["build", "x.gloss", "--allow=x.csv"]);
        usage_error(&["build", "--allow", "x.csv", "x.gloss"]);
    }

    #[test]
    fn allow_on_format_is_a_usage_error() {
        usage_error(&["format", "x.gloss", "--allow", "a.csv"]);
    }

    #[test]
    fn a_stray_word_is_a_usage_error() {
        usage_error(&["build", "x.gloss", "a.csv"]);
    }

    fn words(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    fn args<'a>(command: &'a str, allow: &[&str], view: Option<&str>) -> Args<'a> {
        Args {
            command,
            file: "x.gloss",
            allow: words(allow),
            view: view.map(String::from),
            target: None,
        }
    }

    #[test]
    fn parse_args_accepts_target_after_the_file_once_only() {
        for command in ["build", "test", "trace", "explain"] {
            let a = words(&[command, "x.gloss", "--target", "arm64-linux"]);
            let want = Args {
                target: Some("arm64-linux".into()),
                ..args(command, &[], None)
            };
            assert_eq!(parse_args(&a), Some(want), "{command}");
        }
        let a = words(&["build", "x.gloss", "--allow", "a.csv", "--target", "x"]);
        assert!(parse_args(&a).is_some());
        for bad in [
            &["build", "x.gloss", "--target", "a", "--target", "b"][..],
            &["build", "x.gloss", "--target"],
            &["build", "x.gloss", "--target", ""],
            &["build", "x.gloss", "--target", "-x"],
            &["build", "--target", "arm64-linux", "x.gloss"],
            &["format", "x.gloss", "--target", "arm64-linux"],
            &["flowchart", "x.gloss", "--target", "arm64-linux"],
            &["step", "x.gloss", "--target", "arm64-linux"],
        ] {
            assert_eq!(parse_args(&words(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn parse_args_reads_each_shape() {
        let a = words(&["build", "x.gloss"]);
        assert_eq!(parse_args(&a), Some(args("build", &[], None)));
        let a = words(&["trace", "x.gloss", "--allow", "a.csv", "--allow", "b.csv"]);
        assert_eq!(
            parse_args(&a),
            Some(args("trace", &["a.csv", "b.csv"], None))
        );
        let a = words(&["step", "x.gloss", "--view", "web"]);
        assert_eq!(parse_args(&a), Some(args("step", &[], Some("web"))));
        let a = words(&["step", "x.gloss"]);
        assert_eq!(parse_args(&a), Some(args("step", &[], None)));
    }

    #[test]
    fn parse_args_refuses_a_bad_view() {
        for bad in [
            &["step", "x.gloss", "--view", "web", "--view", "terminal"][..],
            &["step", "x.gloss", "--view"],
            &["step", "x.gloss", "--view", "-web"],
            &["step", "x.gloss", "--view", ""],
            &["step", "x.gloss", "--allow", "a.csv"],
            &["build", "x.gloss", "--view", "web"],
        ] {
            assert_eq!(parse_args(&words(bad)), None, "{bad:?}");
        }
    }

    #[test]
    fn step_checks_the_view_before_the_file() {
        let view = "gloss step needs --view terminal or --view web\n";
        for file in ["nothere.gloss", "nothere.txt"] {
            assert_eq!(run_with(&["step", file]), (3, view.to_string()), "{file}");
        }
        let unknown = "unknown view \"pdf\"; use --view terminal or --view web\n";
        assert_eq!(
            run_with(&["step", "nothere.txt", "--view", "pdf"]),
            (3, unknown.to_string())
        );
    }

    #[test]
    fn a_valid_view_then_reads_the_file() {
        for view in ["terminal", "web"] {
            let (code, err) = run_with(&["step", "nothere.txt", "--view", view]);
            assert_eq!(code, 3);
            assert!(err.contains("the source file must end in .gloss"), "{err}");
            let (code, err) = run_with(&["step", "nothere.gloss", "--view", view]);
            assert_eq!(code, 3);
            assert!(err.starts_with("cannot read nothere.gloss: "), "{err}");
        }
    }

    #[test]
    fn step_with_allow_and_view_on_build_are_usage_errors() {
        usage_error(&["step", "x.gloss", "--allow", "a.csv"]);
        usage_error(&["build", "x.gloss", "--view", "web"]);
        usage_error(&["step", "x.gloss", "--view", "web", "--view", "web"]);
    }

    #[test]
    fn trace_accepts_allow() {
        let (code, err) = run_with(&["trace", "x.gloss", "--allow", "a.csv"]);
        assert_eq!(code, 3);
        assert!(err.starts_with("cannot read x.gloss: "), "{err}");
    }

    #[test]
    fn trace_refuses_on_a_host_that_cannot_run_it() {
        use crate::target::TargetName::{Arm64Linux, X86_64Linux};
        let runs = crate::testrun::host_runs;
        assert!(runs("linux", "x86_64", X86_64Linux));
        assert!(!runs("macos", "aarch64", X86_64Linux));
        assert!(!runs("linux", "aarch64", X86_64Linux));
        assert!(runs("linux", "aarch64", Arm64Linux));
        assert!(!runs("linux", "x86_64", Arm64Linux));
    }

    #[test]
    fn the_default_target_runs_on_linux_and_arm64_macos_and_nowhere_else() {
        for (os, arch) in [
            ("linux", "x86_64"),
            ("linux", "aarch64"),
            ("macos", "aarch64"),
        ] {
            let target = target_of(None, (os, arch)).unwrap();
            assert_eq!(target, TargetName::host_for(os, arch));
            for command in ["test", "trace"] {
                assert_eq!(refusal_to_run(os, arch, target, command), None);
            }
        }
        let arm = target_of(None, ("linux", "aarch64")).unwrap();
        assert_eq!(arm, TargetName::Arm64Linux);
        let mac = target_of(None, ("macos", "aarch64")).unwrap();
        assert_eq!(mac, TargetName::Arm64Macos);
        let intel = target_of(None, ("macos", "x86_64")).unwrap();
        assert_eq!(intel, TargetName::X86_64Linux);
        assert!(refusal_to_run("macos", "x86_64", intel, "test").is_some());
    }

    #[test]
    fn running_is_refused_for_a_target_the_machine_does_not_run() {
        use TargetName::{Arm64Linux, Arm64Macos, X86_64Linux};
        let refusal = |os, arch, target, cmd| refusal_to_run(os, arch, target, cmd);
        assert_eq!(refusal("linux", "x86_64", X86_64Linux, "test"), None);
        assert_eq!(refusal("linux", "aarch64", Arm64Linux, "trace"), None);
        let only =
            |m: &str, cmd: &str| format!("gloss {cmd} runs programs for this machine only ({m})");
        assert_eq!(
            refusal("linux", "x86_64", Arm64Linux, "test"),
            Some(only("x86-64 Linux", "test"))
        );
        assert_eq!(
            refusal("linux", "aarch64", X86_64Linux, "trace"),
            Some(only("arm64 Linux", "trace"))
        );
        assert_eq!(refusal("macos", "aarch64", Arm64Macos, "test"), None);
        assert_eq!(
            refusal("macos", "aarch64", X86_64Linux, "trace"),
            Some(only("arm64 macOS", "trace"))
        );
        assert_eq!(
            refusal("macos", "x86_64", X86_64Linux, "trace").as_deref(),
            Some("gloss trace runs programs on Linux or arm64 macOS only")
        );
        assert_eq!(
            refusal("windows", "x86_64", X86_64Linux, "test").as_deref(),
            Some("gloss test runs tests on Linux or arm64 macOS only")
        );
    }

    #[test]
    fn the_usage_names_the_three_targets() {
        assert!(USAGE.contains(
            "--target x86-64-linux|arm64-linux|arm64-macos (build, test, trace, explain)"
        ));
    }

    #[test]
    fn a_linux_host_of_another_processor_runs_nothing() {
        use TargetName::{Arm64Linux, X86_64Linux};
        for arch in ["riscv64", "powerpc64", "s390x"] {
            for target in [X86_64Linux, Arm64Linux] {
                assert!(!crate::testrun::host_runs("linux", arch, target), "{arch}");
            }
            assert_eq!(
                refusal_to_run("linux", arch, X86_64Linux, "test").as_deref(),
                Some("gloss test runs tests on Linux or arm64 macOS only")
            );
            assert_eq!(
                refusal_to_run("linux", arch, X86_64Linux, "trace").as_deref(),
                Some("gloss trace runs programs on Linux or arm64 macOS only")
            );
        }
    }

    /// A program with a show, to give the narrator something real.
    fn narrated(lines: &[&str], file: &mut dyn Write) -> (std::io::Result<()>, TraceState, String) {
        let (_, checked) = crate::check_program("feature start\n  show \"hi\"\n");
        let checked = checked.unwrap();
        let mut narrator = crate::trace::narrate::Narrator::new(checked.program());
        let mut state = TraceState {
            label: "t.trace".into(),
            failed: false,
            unreadable: None,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut result = Ok(());
        for line in lines {
            result = handle_line(line, file, &mut narrator, &mut out, &mut err, &mut state);
            if result.is_err() {
                break;
            }
        }
        let text = String::from_utf8(out).unwrap() + &String::from_utf8(err).unwrap();
        (result, state, text)
    }

    const SHOW: &str = r#"{"line":2,"event":"show","text":"hi"}"#;
    const FAIL: &str = r#"{"line":2,"event":"fail","failure":1,"message":"boom"}"#;

    #[test]
    fn every_line_reaches_the_file_with_its_newline() {
        let mut file = Vec::new();
        let (result, state, text) = narrated(&[SHOW, FAIL], &mut file);
        assert!(result.is_ok() && state.failed && state.unreadable.is_none());
        assert_eq!(
            String::from_utf8(file).unwrap(),
            format!("{SHOW}\n{FAIL}\n")
        );
        assert_eq!(text, "hi\nline 2: failure 1: boom\n");
    }

    #[test]
    fn an_unreadable_line_is_written_then_stops_the_run() {
        let mut file = Vec::new();
        let (result, state, _) = narrated(&[SHOW, "nonsense", SHOW], &mut file);
        assert!(result.is_err() && !state.failed);
        assert!(state.unreadable.unwrap().starts_with("event 2: "));
        assert_eq!(
            String::from_utf8(file).unwrap(),
            format!("{SHOW}\nnonsense\n")
        );
    }

    struct Full;
    impl Write for Full {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("disk full"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_failing_trace_file_stops_before_narrating() {
        let (result, _, text) = narrated(&[SHOW], &mut Full);
        assert_eq!(
            result.unwrap_err().to_string(),
            "t.trace cannot be written: disk full"
        );
        assert_eq!(text, "");
    }

    #[test]
    fn a_failing_narration_says_it_is_the_output() {
        let (_, checked) = crate::check_program("feature start\n  show \"hi\"\n");
        let checked = checked.unwrap();
        let mut narrator = crate::trace::narrate::Narrator::new(checked.program());
        let mut state = TraceState {
            label: "t.trace".into(),
            failed: false,
            unreadable: None,
        };
        let e = handle_line(
            SHOW,
            &mut Vec::new(),
            &mut narrator,
            &mut Full,
            &mut Vec::new(),
            &mut state,
        )
        .unwrap_err();
        assert_eq!(e.to_string(), "cannot write the trace output: disk full");
    }

    /// Counts what reaches it before and after a flush.
    #[derive(Default)]
    struct Staged {
        pending: Vec<u8>,
        on_disk: Vec<u8>,
        fail_flush: bool,
    }
    impl Write for Staged {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.pending.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            if self.fail_flush {
                return Err(std::io::Error::other("disk full"));
            }
            let pending = std::mem::take(&mut self.pending);
            self.on_disk.extend(pending);
            Ok(())
        }
    }

    #[test]
    fn each_line_is_on_disk_as_soon_as_it_is_handled() {
        let mut file = Staged::default();
        let (_, checked) = crate::check_program("feature start\n  show \"hi\"\n");
        let checked = checked.unwrap();
        let mut narrator = crate::trace::narrate::Narrator::new(checked.program());
        let mut state = TraceState {
            label: "t.trace".into(),
            failed: false,
            unreadable: None,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        for (n, line) in [SHOW, SHOW, FAIL].iter().enumerate() {
            handle_line(
                line,
                &mut file,
                &mut narrator,
                &mut out,
                &mut err,
                &mut state,
            )
            .unwrap();
            assert!(file.pending.is_empty(), "line {n} is still buffered");
            let want = [SHOW, SHOW, FAIL][..=n]
                .iter()
                .fold(String::new(), |a, l| a + l + "\n");
            assert_eq!(String::from_utf8(file.on_disk.clone()).unwrap(), want);
        }
    }

    #[test]
    fn the_trace_file_is_flushed_whatever_the_status_and_a_failed_flush_is_3() {
        for outcome in [
            (0, None),
            (2, None),
            (
                2,
                Some("the traced run ended without finishing (status 1)".to_string()),
            ),
        ] {
            let mut file = Staged::default();
            file.write_all(b"x\n").unwrap();
            assert_eq!(flushed(&mut file, "t.trace", outcome.clone()), outcome);
            assert_eq!(file.on_disk, b"x\n");
        }
        let mut full = Staged {
            fail_flush: true,
            ..Staged::default()
        };
        let (status, message) = flushed(&mut full, "t.trace", (0, None));
        assert_eq!(
            (status, message.as_deref()),
            (3, Some("t.trace cannot be written: disk full"))
        );
        let own = (3, Some("gone".to_string()));
        assert_eq!(flushed(&mut full, "t.trace", own.clone()), own);
    }

    #[test]
    fn the_end_of_a_traced_run_gives_a_status_and_a_message() {
        use crate::testrun::TraceEnd::{Exited, Unfinished};
        let unfinished = |n| {
            Some(format!(
                "the traced run ended without finishing (status {n})"
            ))
        };
        assert_eq!(trace_outcome(Ok(Exited(0)), false, None), (0, None));
        assert_eq!(trace_outcome(Ok(Exited(0)), true, None), (2, None));
        assert_eq!(trace_outcome(Ok(Exited(2)), true, None), (2, None));
        assert_eq!(
            trace_outcome(Ok(Exited(2)), false, None),
            (2, unfinished(2))
        );
        assert_eq!(
            trace_outcome(Ok(Unfinished(139)), false, None),
            (2, unfinished(139))
        );
        assert_eq!(
            trace_outcome(Ok(Unfinished(0)), true, None),
            (2, unfinished(0))
        );
        let e = || std::io::Error::other("gone");
        assert_eq!(
            trace_outcome(Err(e()), false, None),
            (3, Some("gone".into()))
        );
        let why = Some("event 3: not an event".to_string());
        let read = Some(
            "the traced run wrote an event gloss cannot read (event 3: not an event)".to_string(),
        );
        assert_eq!(
            trace_outcome(Err(e()), false, why.clone()),
            (3, read.clone())
        );
        assert_eq!(trace_outcome(Ok(Unfinished(137)), true, why), (3, read));
    }

    /// A writer that always fails.
    struct Broken;

    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("full"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("full"))
        }
    }

    #[test]
    fn explain_write_failure_says_so() {
        let mut err = Vec::new();
        let code = explain(
            "x.gloss",
            "x.gloss",
            "feature start\n  show 1\n",
            TargetName::X86_64Linux,
            &mut Broken,
            &mut err,
        );
        assert_eq!(code, 3);
        assert_eq!(err, b"cannot write the explanation\n");
    }

    #[test]
    fn explain_of_a_table_program_asks_nothing() {
        let dir = std::env::temp_dir().join(format!("gloss-explain-table-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.gloss");
        let text = "record Row\n  name as text\n\ntable rows of Row in \"rows.csv\"\n\nfeature start\n  load rows\n";
        std::fs::write(&file, text).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let args: Vec<String> = ["explain", file.to_str().unwrap()]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let code = run(
            &args,
            &mut out,
            &mut err,
            &mut FakePrompt { terminal: true },
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
        assert!(
            String::from_utf8(out)
                .unwrap()
                .starts_with("Explain t.gloss")
        );
    }

    #[test]
    fn flowchart_of_a_table_program_asks_nothing() {
        let dir = std::env::temp_dir().join(format!("gloss-flow-table-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.gloss");
        let text = "record Row\n  name as text\n\ntable rows of Row in \"rows.csv\"\n\nfeature start\n  load rows\n";
        std::fs::write(&file, text).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let args: Vec<String> = ["flowchart", file.to_str().unwrap()]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let code = run(
            &args,
            &mut out,
            &mut err,
            &mut FakePrompt { terminal: true },
        );
        let written = dir.join("t.start.svg").exists();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
        assert_eq!(String::from_utf8(out).unwrap(), "Wrote t.start.svg\n");
        assert!(written);
    }

    #[test]
    fn the_executable_name_clash_covers_every_file() {
        let main = "use \"a.gloss\"\nrecord R\n  n as number\ntable t of R in \"/x.csv\"\nfeature start\n  show count of t\n  show count of u of a.gloss\n";
        let a =
            "record R\n  n as number\n\ntable u of R in \"prog\"\ntable v of R in \"prog.gloss\"\n";
        let folder = crate::program::folder::MemFolder::new(&[("a.gloss", a)]);
        let loaded = crate::program::load::load("prog.gloss", main, &folder)
            .1
            .unwrap();
        let found = crate::check::check_units(&loaded).diagnostics;
        let got: Vec<String> = executable_clashes("prog.gloss", &loaded.units, &found)
            .iter()
            .map(Diagnostic::render)
            .collect();
        assert_eq!(
            got,
            [
                "a.gloss line 4: table u of R in \"prog\". prog is the name of this program's executable; choose another file name."
            ]
        );
    }
}
