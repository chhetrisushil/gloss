use std::path::PathBuf;
use std::process::Command;

mod run_support;
#[cfg(unix)]
use run_support::running_as_root;

fn gloss(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_gloss"))
        .args(args)
        // The test command makes its private folder under the temporary folder.
        .env("TMPDIR", env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();
    let text = |b| String::from_utf8(b).unwrap();
    (o.status.code().unwrap(), text(o.stdout), text(o.stderr))
}

/// A test file in a folder of its own; dropping it removes the folder, even when a test fails.
struct TempFile(PathBuf);

impl std::ops::Deref for TempFile {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

impl AsRef<std::path::Path> for TempFile {
    fn as_ref(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let dir = self.0.parent().unwrap();
        // A test may have made the folder read-only; undo that so it can be removed.
        if let Ok(meta) = std::fs::metadata(dir) {
            let mut mode = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            mode.set_readonly(false);
            let _ = std::fs::set_permissions(dir, mode);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn temp_file(name: &str, text: &str) -> TempFile {
    temp_named(name, &format!("{name}.gloss"), text)
}

/// Like `temp_file`, with the file name chosen separately from the folder tag.
fn temp_named(tag: &str, file_name: &str, text: &str) -> TempFile {
    let dir = std::env::temp_dir().join(format!("gloss-cli-{}-{}", tag, std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(file_name);
    std::fs::write(&p, text).unwrap();
    TempFile(p)
}

#[test]
fn build_reports_errors_with_status_3() {
    let p = temp_file("bad", "feature start\n  set total as 0\n");
    let (code, out, err) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert_eq!(
        err,
        "line 2: set total as 0. set needs to. Did you mean set total to 0?\n"
    );
}

#[test]
fn build_writes_an_executable_beside_the_source() {
    let p = temp_file("hello", "feature start\n  show \"hello\"\n");
    let (code, out, err) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "Built hello\n", ""));
    let exe = p.with_extension("");
    let mode =
        std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&exe).unwrap().permissions());
    assert_eq!(mode & 0o777, 0o755);
    // the default target is the host's own: Mach-O on an arm64 Mac, else ELF
    let magic: &[u8] = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        &0xfeed_facf_u32.to_le_bytes()
    } else {
        b"\x7fELF"
    };
    assert_eq!(&std::fs::read(&exe).unwrap()[..4], magic);
}

#[test]
fn a_table_program_builds() {
    let text = "record Row\n  name as text\n\ntable rows of Row in \"rows.csv\"\n\nfeature start\n  show \"x\"\n";
    let p = temp_file("tabled", text);
    let (code, out, err) = gloss(&["build", p.to_str().unwrap(), "--allow", "rows.csv"]);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.ends_with("Approval saved in tabled.allow\nBuilt tabled\n"),
        "{out}"
    );
    assert_eq!(err, "");
    assert!(p.with_extension("").exists());
}

#[test]
fn usage_and_unknown_commands_exit_3() {
    assert_eq!(gloss(&[]).0, 3);
    let (code, out, err) = gloss(&["frobnicate", "x.gloss"]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("usage: gloss <command>"), "{err}");
    let (code, _, err) = gloss(&["build", "/nonexistent/x.gloss"]);
    assert_eq!(code, 3);
    assert!(
        err.starts_with("cannot read /nonexistent/x.gloss: "),
        "{err}"
    );
}

#[test]
fn build_with_only_warnings_exits_0() {
    let p = temp_file("warn", "feature start\n  set unused to 1\n  show \"hi\"\n");
    let (code, _, err) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert!(err.starts_with("line 2: warning: "), "{err}");
    assert!(p.with_extension("").exists());
}

#[test]
fn warnings_print_for_a_table_program_that_builds() {
    // The warning prints, and the build goes on.
    let p = temp_file(
        "warn2",
        "record Row\n  name as text\n\ntable rows of Row in \"rows.csv\"\n\nfeature start\n  set xs to 1\n",
    );
    let (code, _, err) = gloss(&["build", p.to_str().unwrap(), "--allow", "rows.csv"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.starts_with("line 7: warning: "), "{err}");
    assert!(p.with_extension("").exists());
}

#[test]
fn format_rewrites_in_place() {
    let p = temp_file(
        "fmt",
        "feature start\n  set  t to 1\n  set t to t + 1\n  show t\n",
    );
    assert_eq!(gloss(&["format", p.to_str().unwrap()]).0, 0);
    assert_eq!(
        std::fs::read_to_string(&p).unwrap(),
        "feature start\n  set t to 1\n  add 1 to t\n  show t\n"
    );
    let (code, out, _) = gloss(&["format", p.to_str().unwrap()]);
    assert_eq!(
        (code, out.as_str()),
        (0, "fmt.gloss is already formatted\n")
    );
}

#[test]
fn format_leaves_unparsable_file_untouched() {
    let text = "feature start\n  set total as 0\n";
    let p = temp_file("fmtbad", text);
    let (code, out, err) = gloss(&["format", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert_eq!(
        err,
        "line 2: set total as 0. set needs to. Did you mean set total to 0?\n"
    );
    assert_eq!(std::fs::read(&p).unwrap(), text.as_bytes());
}

fn leftovers(p: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(p.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into())
        .collect();
    names.sort();
    names
}

#[test]
fn format_leaves_no_temporary_file() {
    let p = temp_file("fmttmp", "feature start\n  set  t to 1\n  show t\n");
    assert_eq!(gloss(&["format", p.to_str().unwrap()]).0, 0);
    assert_eq!(leftovers(&p), ["fmttmp.gloss"]);
}

#[cfg(unix)]
#[test]
fn format_keeps_the_file_mode() {
    use std::os::unix::fs::PermissionsExt;
    let p = temp_file("fmtmode", "feature start\n  set  t to 1\n  show t\n");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(gloss(&["format", p.to_str().unwrap()]).0, 0);
    let mode = std::fs::metadata(&p).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[cfg(unix)]
#[test]
fn format_through_a_symlink_formats_the_real_file() {
    let real = temp_file("fmtreal", "feature start\n  set  t to 1\n  show t\n");
    let link_dir = temp_file("fmtlink", "");
    let link = link_dir.parent().unwrap().join("link.gloss");
    std::os::unix::fs::symlink(&*real, &link).unwrap();
    assert_eq!(gloss(&["format", link.to_str().unwrap()]).0, 0);
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(
        std::fs::read_to_string(&*real).unwrap(),
        "feature start\n  set t to 1\n  show t\n"
    );
}

#[cfg(unix)]
#[test]
fn format_refuses_a_read_only_file() {
    use std::os::unix::fs::PermissionsExt;
    if running_as_root() {
        return;
    }
    let text = "feature start\n  set  t to 1\n  show t\n";
    let p = temp_file("fmtreadonly", text);
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o444)).unwrap();
    let (code, out, err) = gloss(&["format", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert_eq!(
        err,
        format!("cannot write {}: the file is read-only\n", p.display())
    );
    assert_eq!(std::fs::read(&p).unwrap(), text.as_bytes());
    assert_eq!(leftovers(&p), ["fmtreadonly.gloss"]);
}

#[test]
fn format_handles_a_very_long_file_name() {
    let name = format!("{}.gloss", "a".repeat(240 - ".gloss".len()));
    let p = temp_named("fmtlong", &name, "feature start\n  set  t to 1\n  show t\n");
    let (code, _, err) = gloss(&["format", p.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        std::fs::read_to_string(&p).unwrap(),
        "feature start\n  set t to 1\n  show t\n"
    );
}

#[cfg(unix)]
#[test]
fn format_write_failure_keeps_original_and_reports_os_error() {
    use std::os::unix::fs::PermissionsExt;
    let text = "feature start\n  set  t to 1\n  show t\n";
    if running_as_root() {
        return;
    }
    let p = temp_file("fmtro", text);
    let dir = p.parent().unwrap();
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let (code, out, err) = gloss(&["format", p.to_str().unwrap()]);
    let names = leftovers(&p);
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(
        err.starts_with(&format!("cannot write {}: ", p.display())),
        "{err}"
    );
    assert_eq!(std::fs::read(&p).unwrap(), text.as_bytes());
    assert_eq!(names, ["fmtro.gloss"]);
}

fn leftover_files(p: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(p.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn an_unknown_target_is_refused() {
    let p = temp_file("badtarget", "feature start\n  show 1\n");
    let before = leftover_files(&p);
    for command in ["build", "test", "trace", "explain"] {
        let (code, out, err) = gloss(&[command, p.to_str().unwrap(), "--target", "arm64"]);
        assert_eq!((code, out.as_str()), (3, ""), "{command}");
        assert_eq!(
            err,
            "unknown target \"arm64\"; use x86-64-linux, arm64-linux or arm64-macos\n"
        );
    }
    assert_eq!(leftover_files(&p), before);
}

#[test]
fn arm64_macos_builds() {
    let p = temp_file("macos", "feature start\n  show 1\n");
    let (code, out, err) = gloss(&["build", p.to_str().unwrap(), "--target", "arm64-macos"]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "Built macos\n", ""));
    let exe = p.with_extension("");
    let bytes = std::fs::read(&exe).unwrap();
    assert_eq!(&bytes[..4], &0xfeed_facf_u32.to_le_bytes());
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        let signed = Command::new("codesign")
            .args(["-v", "--strict"])
            .arg(&exe)
            .output()
            .unwrap();
        assert!(signed.status.success(), "{signed:?}");
    }
}

/// B16: macOS caches a signed file's pages by vnode, so a rebuild written over the old
/// executable in place can get the new one killed (status 137, signal 9).
#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn rebuilding_to_the_same_path_runs_the_new_program() {
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::process::ExitStatusExt;
    let p = temp_file("rebuild", "feature start\n  show \"one\"\n");
    let exe = p.with_extension("");
    let inode = || std::fs::metadata(&exe).unwrap().ino();
    let run = |want: &str| {
        let (code, out, err) = gloss(&["build", p.to_str().unwrap(), "--target", "arm64-macos"]);
        assert_eq!((code, err.as_str()), (0, ""), "{out}");
        let ran = Command::new(&exe).output().unwrap();
        assert_eq!(ran.status.signal(), None, "killed: {ran:?}");
        assert_eq!(ran.status.code(), Some(0), "{ran:?}");
        assert_eq!(String::from_utf8(ran.stdout).unwrap(), want);
    };
    run("one\n");
    let first = inode();
    std::fs::write(&p.0, "feature start\n  show \"two, changed\"\n").unwrap();
    run("two, changed\n");
    // The kill is OS-version dependent and cannot be seen here, so pin the cause: the rebuild
    // is a new file renamed over the old path, never a write into the old file.
    assert_ne!(inode(), first, "the rebuild wrote into the old executable");
}

#[test]
fn arm64_linux_builds() {
    let p = temp_file("arm", "feature start\n  show 1\n");
    let (code, out, err) = gloss(&["build", p.to_str().unwrap(), "--target", "arm64-linux"]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "Built arm\n", ""));
    let bytes = std::fs::read(p.with_extension("")).unwrap();
    assert_eq!(&bytes[..4], b"\x7fELF");
    // e_machine 183 is arm64
    assert_eq!(u16::from_le_bytes([bytes[18], bytes[19]]), 183);
}

#[test]
fn explain_for_arm64_linux_lists_the_arm64_code() {
    let p = temp_file("armexplain", "feature start\n  show 1\n");
    let before = leftover_files(&p);
    let (code, out, err) = gloss(&["explain", p.to_str().unwrap(), "--target", "arm64-linux"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.starts_with("Explain "), "{out}");
    assert!(
        out.contains(" for arm64 Linux\n\nfeature start (line 1)\n"),
        "{out}"
    );
    assert!(out.contains("    stp x29, x30, [sp, #-16]!"), "{out}");
    assert!(out.contains("    svc #0x0"), "{out}");
    assert!(out.contains("\nruntime\n\nroutine "), "{out}");
    assert!(out.contains("\nroutine arm64."), "{out}");
    assert!(!out.contains("rbp"), "{out}");
    assert_eq!(leftover_files(&p), before);
}

#[test]
fn trace_refuses_a_target_this_machine_does_not_run_before_writing_anything() {
    let text = "record Row\n  name as text\n\ntable rows of Row in \"rows.csv\"\n\nfeature start\n  show 1\n";
    let p = temp_file("tracerefuse", text);
    let before = leftover_files(&p);
    // a target no machine that can run programs runs here: this one never builds for arm64
    // macOS, so use the Linux target the host is not
    let other = if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "x86-64-linux"
    } else {
        "arm64-linux"
    };
    let args = [
        "trace",
        p.to_str().unwrap(),
        "--allow",
        "rows.csv",
        "--target",
        other,
    ];
    let (code, out, err) = gloss(&args);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("gloss trace runs "), "{err}");
    assert_eq!(leftover_files(&p), before);
    assert!(!p.with_extension("allow").exists());
}

#[test]
fn explain_names_the_target() {
    let p = temp_file("named", "feature start\n  show 1\n");
    let (code, default, _) = gloss(&["explain", p.to_str().unwrap()]);
    assert_eq!(code, 0);
    // an arm64 Linux host defaults to arm64 (P1), an arm64 Mac to arm64 macOS (its header
    // adds what it calls); every other host to x86-64 Linux
    let host = if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "arm64 Linux"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "arm64 macOS (calls libSystem)"
    } else {
        "x86-64 Linux"
    };
    assert!(
        default.starts_with(&format!("Explain named.gloss for {host}\n")),
        "{default}"
    );
    let (_, explicit, _) = gloss(&["explain", p.to_str().unwrap(), "--target", "x86-64-linux"]);
    assert!(explicit.starts_with("Explain named.gloss for x86-64 Linux\n"));
    // the target's flag decides the header and how the slots are written, on every host
    let q = temp_file("slots", "feature start\n  set a to 1\n  show a\n");
    let explain = |target: &str| gloss(&["explain", q.to_str().unwrap(), "--target", target]);
    let (code, x86, err) = explain("x86-64-linux");
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(
        x86.starts_with("Explain slots.gloss for x86-64 Linux\n"),
        "{x86}"
    );
    assert!(x86.contains("[rbp-8]") && !x86.contains("[x29"), "{x86}");
    let (code, arm, err) = explain("arm64-linux");
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(
        arm.starts_with("Explain slots.gloss for arm64 Linux\n"),
        "{arm}"
    );
    assert!(arm.contains("[x29, #-8]") && !arm.contains("[rbp"), "{arm}");
}

#[test]
fn extra_arguments_print_the_usage() {
    let p = temp_file("extra", "feature start\n  show 1\n");
    let (code, out, err) = gloss(&["build", p.to_str().unwrap(), "extra"]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("usage: gloss"), "{err}");
}

#[test]
fn a_table_file_named_like_the_executable_is_refused() {
    let text = "record E\n  a as text\ntable es of E in \"clash\"\nfeature start\n  show 1\n";
    let p = temp_file("clash", text);
    let (code, _, err) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!(code, 3);
    assert_eq!(
        err,
        "line 3: table es of E in \"clash\". clash is the name of this program's executable; choose another file name.\n"
    );
}

#[test]
fn a_table_with_a_path_error_gets_no_executable_clash() {
    // The first table is only a clash; the second also repeats the file, which is its one error.
    let text = "record E\n  a as text\ntable es of E in \"dup\"\ntable fs of E in \"dup\"\nfeature start\n  show 1\n";
    let p = temp_file("dup", text);
    let (code, _, err) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!(code, 3);
    assert_eq!(
        err,
        "line 3: table es of E in \"dup\". dup is the name of this program's executable; choose another file name.\nline 4: table fs of E in \"dup\". dup is already the file of table es (line 3); one file belongs to one table.\n"
    );
}

#[test]
fn build_and_format_refuse_a_source_not_ending_in_gloss() {
    let program = "feature start\n  set  x  to 1\n  show x\n";
    for (tag, file_name) in [("noext", "prog"), ("txt", "prog.txt"), ("bare", ".gloss")] {
        let p = temp_named(tag, file_name, program);
        let path = p.to_str().unwrap();
        for command in ["build", "format"] {
            let (code, out, err) = gloss(&[command, path]);
            assert_eq!(
                (code, out.as_str(), err.as_str()),
                (3, "", "the source file must end in .gloss\n"),
                "{command} {file_name}"
            );
        }
        assert_eq!(std::fs::read_to_string(&p).unwrap(), program);
    }
}

#[test]
fn the_usage_lists_the_options() {
    let (code, _, err) = gloss(&[]);
    assert_eq!(code, 3);
    assert!(
        err.ends_with(
            "\noptions: --allow <file> (build, trace), --view terminal|web (step), \
             --target x86-64-linux|arm64-linux|arm64-macos (build, test, trace, explain)\n"
        ),
        "{err}"
    );
}

#[test]
fn allow_needs_a_file_name() {
    let p = temp_file("allowname", "feature start\n  show 1\n");
    let (code, out, err) = gloss(&["build", p.to_str().unwrap(), "--allow"]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("usage: gloss"), "{err}");
}

#[test]
fn format_refuses_allow() {
    let p = temp_file("fmtallow", "feature start\n  show 1\n");
    let (code, out, err) = gloss(&["format", p.to_str().unwrap(), "--allow", "a.csv"]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("usage: gloss"), "{err}");
}

#[test]
fn allow_may_repeat_after_the_file() {
    let p = temp_file("allowtwice", "feature start\n  show 1\n");
    let a = [
        "build",
        p.to_str().unwrap(),
        "--allow",
        "a.csv",
        "--allow",
        "b.csv",
    ];
    let (_, _, err) = gloss(&a);
    assert!(!err.contains("usage:"), "{err}");
    let (code, _, err) = gloss(&["build", p.to_str().unwrap(), "--other", "a.csv"]);
    assert_eq!(code, 3);
    assert!(err.starts_with("usage: gloss"), "{err}");
}

const E_HEAD: &str = "record E\n  amount as number\ntable es of E in \"e.csv\"\n";
const LISTED: &str = "This program can:\n  read only          e.csv\n  nothing else\n";

fn allow_body(lines: &str) -> String {
    format!("note Files this program may touch; approved for t.gloss.\n{lines}")
}

fn tabled(tag: &str, body: &str) -> TempFile {
    temp_named(tag, "t.gloss", &format!("{E_HEAD}{body}"))
}

#[test]
fn a_table_program_without_approval_exits_4() {
    let p = tabled("noapproval", "feature start\n  load es\n");
    let (code, out, err) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (4, LISTED));
    assert_eq!(
        err,
        "Not approved: e.csv. Build in a terminal to answer, or add --allow e.csv.\n"
    );
    assert!(!p.with_extension("").exists() && !p.with_extension("allow").exists());
}

#[test]
fn allow_writes_the_approval() {
    let p = tabled("writes", "feature start\n  load es\n  save es\n");
    let (code, out, err) = gloss(&["build", p.to_str().unwrap(), "--allow", "e.csv"]);
    let list = "This program can:\n  read and replace   e.csv\n  nothing else\n";
    assert_eq!(code, 0);
    assert_eq!(out, format!("{list}Approval saved in t.allow\nBuilt t\n"));
    assert_eq!(err, "");
    let want = allow_body("  read and replace   e.csv\n");
    assert_eq!(
        std::fs::read_to_string(p.with_extension("allow")).unwrap(),
        want
    );
    let mode = std::fs::metadata(p.with_extension("allow")).unwrap();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode.permissions()) & 0o777,
        0o644
    );
}

#[test]
fn a_recorded_approval_asks_nothing() {
    let p = tabled("recorded", "feature start\n  load es\n");
    gloss(&["build", p.to_str().unwrap(), "--allow", "e.csv"]);
    let before = std::fs::metadata(p.with_extension("allow"))
        .unwrap()
        .modified()
        .unwrap();
    let (code, out, err) = gloss(&["build", p.to_str().unwrap()]);
    let built = format!("{LISTED}Built t\n");
    assert_eq!((code, out.as_str(), err.as_str()), (0, built.as_str(), ""));
    let after = std::fs::metadata(p.with_extension("allow"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(before, after);
}

#[test]
fn read_only_to_replace_needs_approval_again() {
    let p = tabled("replace", "feature start\n  load es\n  save es\n");
    let old = allow_body("  read only          e.csv\n");
    std::fs::write(p.with_extension("allow"), &old).unwrap();
    let (code, _, err) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!(code, 4, "{err}");
    assert_eq!(
        std::fs::read_to_string(p.with_extension("allow")).unwrap(),
        old
    );
    assert!(!p.with_extension("").exists());
    assert!(err.starts_with("Not approved: e.csv."), "{err}");
}

#[test]
fn a_dropped_table_shrinks_allow() {
    let p = tabled("shrink", "feature start\n  load es\n");
    let old = allow_body("  read only          e.csv\n  read only          f.csv\n");
    std::fs::write(p.with_extension("allow"), old).unwrap();
    let (code, out, _) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(
        out.ends_with("Approval saved in t.allow\nBuilt t\n"),
        "{out}"
    );
    let want = allow_body("  read only          e.csv\n");
    assert_eq!(
        std::fs::read_to_string(p.with_extension("allow")).unwrap(),
        want
    );
}

#[test]
fn a_broken_allow_exits_3() {
    let p = tabled("broken", "feature start\n  load es\n");
    std::fs::write(p.with_extension("allow"), "note x\nnonsense\n").unwrap();
    let (code, _, err) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!(code, 3);
    assert_eq!(
        err,
        "t.allow line 2: this line is not an approval; expected read only or read and replace and a file name.\n"
    );
}

#[test]
fn an_allow_for_an_unknown_file_exits_3() {
    let p = tabled("unknown", "feature start\n  load es\n");
    let (code, out, err) = gloss(&["build", p.to_str().unwrap(), "--allow", "x.csv"]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert_eq!(err, "--allow x.csv: this program has no table in x.csv.\n");
    assert!(!p.with_extension("allow").exists());
}

#[test]
fn a_program_without_tables_prints_no_list() {
    let p = temp_named("notables", "x.gloss", "feature start\n  show 1\n");
    let (code, out, err) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "Built x\n", ""));
    assert!(!p.with_extension("allow").exists());
    let (code, _, err) = gloss(&["build", p.to_str().unwrap(), "--allow", "x.csv"]);
    assert_eq!(
        (code, err.as_str()),
        (3, "--allow x.csv: this program has no table in x.csv.\n")
    );
}

#[test]
fn test_reports_errors_with_status_3() {
    // Errors come before the platform refusal, so a Mac user sees them, not the Linux message.
    let p = temp_file(
        "testerr",
        "feature start\n  show nope\n\ntest \"t\"\n  expect 1 is 1\n",
    );
    let (code, out, err) = gloss(&["test", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("line 2: show nope"), "{err}");
    assert!(!err.contains("Linux only"), "{err}");
}

#[test]
fn test_with_no_tests_says_so() {
    let p = temp_file("notests", "feature start\n  show 1\n");
    let dir = p.parent().unwrap().to_path_buf();
    let (code, out, err) = gloss(&["test", p.to_str().unwrap()]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (0, "No tests in notests.gloss\n", "")
    );
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
}

/// Passes before `test` is built (the parser already refuses `--allow` on it); kept as a
/// regression guard so that stays true.
#[test]
fn test_refuses_allow() {
    let p = temp_file("testallow", "feature start\n  show 1\n");
    let (code, out, err) = gloss(&["test", p.to_str().unwrap(), "--allow", "a.csv"]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("usage: gloss"), "{err}");
}

/// Runs `gloss test` on a program that has a table, `load`, `save` and a test, with an `.allow`
/// file beside it: the listing and the `.allow` bytes must be the same afterwards.
#[cfg(target_os = "linux")]
#[test]
fn test_never_touches_allow_or_beside_the_source() {
    let text = "record Row\n  name as text\n\ntable rows of Row in \"rows.csv\"\n\nfeature start\n  load rows\n  save rows\n\ntest \"saves and loads\"\n  append Row with name \"a\" to rows\n  save rows\n  load rows\n  expect count of rows is 1\n";
    let p = temp_file("testkeep", text);
    let allow = p.with_extension("allow");
    std::fs::write(&allow, "note keep me\n").unwrap();
    let listing = |d: &std::path::Path| {
        let mut names: Vec<_> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let before = listing(p.parent().unwrap());
    let (code, out, err) = gloss(&["test", p.to_str().unwrap()]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (0, "pass  saves and loads\n\n1 passed, 0 failed\n", "")
    );
    assert_eq!(listing(p.parent().unwrap()), before);
    assert_eq!(std::fs::read(&allow).unwrap(), b"note keep me\n");
}

/// Whether this machine runs its own default target's programs: Linux, or an arm64 Mac.
const HOST_RUNS: bool = cfg!(any(
    target_os = "linux",
    all(target_os = "macos", target_arch = "aarch64")
));

/// What `gloss COMMAND` says on a machine that runs nothing (neither Linux nor an arm64 Mac).
fn refusal_of_a_host_that_runs_nothing(command: &str, what: &str) -> String {
    format!("gloss {command} runs {what} on Linux or arm64 macOS only\n")
}

#[cfg(not(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
#[test]
fn test_refuses_off_linux() {
    let p = temp_file(
        "offlinux",
        "feature start\n  show 1\n\ntest \"t\"\n  expect 1 is 1\n",
    );
    let (code, out, err) = gloss(&["test", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert_eq!(err, refusal_of_a_host_that_runs_nothing("test", "tests"));
}

/// An arm64 Mac runs its default target, arm64 macOS, with no `--target`.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn an_arm64_mac_tests_and_traces_by_default() {
    let tested = "feature start\n  show 1\n\ntest \"t\"\n  expect 1 is 1\n";
    let p = temp_file("macdefault", tested);
    let (code, out, err) = gloss(&["test", p.to_str().unwrap()]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (0, "pass  t\n\n1 passed, 0 failed\n", "")
    );
    let (code, out, err) = gloss(&["trace", p.to_str().unwrap()]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(out.ends_with("1\n"), "{out}");
    assert!(p.with_extension("trace").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn a_passing_program_exits_0() {
    let p = temp_file(
        "testpass",
        "feature start\n  show 1\n\ntest \"t\"\n  expect 1 is 1\n",
    );
    let (code, out, err) = gloss(&["test", p.to_str().unwrap()]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (0, "pass  t\n\n1 passed, 0 failed\n", "")
    );
    assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn a_failing_program_exits_1() {
    let text = "feature start\n  show 1\n\ntest \"t\"\n  expect 1 is 2\n";
    let p = temp_file("testfail", text);
    let (code, out, _) = gloss(&["test", p.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(out.starts_with("fail  t\n"), "{out}");
    assert!(out.ends_with("0 passed, 1 failed\n"), "{out}");
}

/// The program of the trace tests: a call, a set, an if and a show.
#[cfg(target_os = "linux")]
const TRACED: &str = "feature double\n  needs n as number\n  give n * 2\n\nfeature start\n  set r to double with 21\n  if r is greater than 5\n    show \"big\"\n";

#[cfg(target_os = "linux")]
#[test]
fn trace_narrates_and_writes_the_trace_file() {
    let p = temp_file("tracenarrates", TRACED);
    let (code, out, err) = gloss(&["trace", p.to_str().unwrap()]);
    let narration = "line 6: calling double with n = 21\nline 6: double gives 42\nline 6: r is 42\nline 7: 42 is greater than 5, so the block runs\nbig\n";
    assert_eq!((code, out.as_str(), err.as_str()), (0, narration, ""));
    let events = concat!(
        "{\"line\":6,\"event\":\"enter\",\"feature\":\"double\",\"inputs\":{\"n\":{\"number\":\"21\"}}}\n",
        "{\"line\":6,\"event\":\"leave\",\"feature\":\"double\",\"result\":{\"number\":\"42\"}}\n",
        "{\"line\":6,\"event\":\"set\",\"name\":\"r\",\"to\":{\"number\":\"42\"}}\n",
        "{\"line\":7,\"event\":\"check\",\"condition\":\"r is greater than 5\",\"values\":{\"r\":{\"number\":\"42\"}},\"result\":\"yes\"}\n",
        "{\"line\":8,\"event\":\"show\",\"text\":\"big\"}\n",
    );
    assert_eq!(
        std::fs::read_to_string(p.with_extension("trace")).unwrap(),
        events
    );
}

#[cfg(target_os = "linux")]
#[test]
fn trace_of_a_failure_exits_2() {
    let text = "feature start\n  set n to 0\n  set x to 10\n  divide x by n\n";
    let p = temp_file("tracefail", text);
    let (code, out, err) = gloss(&["trace", p.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert_eq!(out, "line 2: n is 0\nline 3: x is 10\n");
    assert_eq!(err, "line 4: failure 1: dividing by zero (n is 0)\n");
    // The buffered file is complete: it ends with the failure event and its newline.
    let events = std::fs::read_to_string(p.with_extension("trace")).unwrap();
    assert_eq!(events.lines().count(), 3, "{events}");
    assert!(
        events
            .lines()
            .last()
            .unwrap()
            .contains("\"event\":\"fail\"")
    );
    assert!(events.ends_with("}\n"));
}

/// On a host that runs the default target; elsewhere the host check comes first.
#[cfg(target_os = "linux")]
#[test]
fn trace_with_a_table_asks_for_approval() {
    let p = tabled("tracenoapproval", "feature start\n  load es\n");
    let (code, out, err) = gloss(&["trace", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (4, LISTED));
    assert_eq!(
        err,
        "Not approved: e.csv. Trace in a terminal to answer, or add --allow e.csv.\n"
    );
    assert!(!p.with_extension("trace").exists() && !p.with_extension("allow").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn trace_with_allow_runs() {
    let p = tabled("traceallow", "feature start\n  show 1\n  load es\n");
    let (code, out, _) = gloss(&["trace", p.to_str().unwrap(), "--allow", "e.csv"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("Approval saved in t.allow\n"), "{out}");
    assert!(out.contains("\n1\n"), "{out}");
    assert!(p.with_extension("allow").exists());
    assert!(p.with_extension("trace").exists());
}

#[cfg(not(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
#[test]
fn trace_refuses_off_linux() {
    let p = temp_file("traceoff", "feature start\n  show 1\n");
    let (code, out, err) = gloss(&["trace", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert_eq!(
        err,
        refusal_of_a_host_that_runs_nothing("trace", "programs")
    );
    assert!(!p.with_extension("trace").exists());
}

/// Where nothing runs the refusal comes first: no approval is asked for or recorded.
#[cfg(not(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
#[test]
fn trace_refuses_off_linux_before_recording_an_approval() {
    let p = tabled("traceoffallow", "feature start\n  load es\n");
    let (code, out, err) = gloss(&["trace", p.to_str().unwrap(), "--allow", "e.csv"]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("gloss trace runs "), "{err}");
    assert!(!p.with_extension("allow").exists());
}

/// A folder where the private folder for a run cannot be made, so setup fails.
#[cfg(target_os = "linux")]
fn gloss_with_no_temp_folder(args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_gloss"))
        .args(args)
        .env("TMPDIR", "/gloss-no-such-folder/tmp")
        .output()
        .unwrap();
    (
        o.status.code().unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

#[cfg(target_os = "linux")]
#[test]
fn trace_setup_failures_do_not_say_test() {
    let p = temp_file("tracesetup", TRACED);
    let (code, err) = gloss_with_no_temp_folder(&["trace", p.to_str().unwrap()]);
    assert_eq!(code, 3);
    assert!(
        err.starts_with("cannot make a private folder for the traced run: "),
        "{err}"
    );
    assert!(!err.contains("test"), "{err}");
}

#[cfg(target_os = "linux")]
#[test]
fn test_setup_failures_keep_the_test_wording() {
    let text = "feature start\n  show 1\n\ntest \"t\"\n  expect 1 is 1\n";
    let p = temp_file("testsetup", text);
    let (code, err) = gloss_with_no_temp_folder(&["test", p.to_str().unwrap()]);
    assert_eq!(code, 3);
    assert!(
        err.starts_with("cannot make a private folder for the test run: "),
        "{err}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn trace_file_that_cannot_be_created_says_why() {
    let p = temp_file("tracecreate", TRACED);
    std::fs::create_dir(p.with_extension("trace")).unwrap();
    let (code, out, err) = gloss(&["trace", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert_eq!(
        err,
        "tracecreate.trace cannot be written: Is a directory (os error 21)\n"
    );
}

#[test]
fn explain_prints_the_listing_and_exits_0() {
    let p = temp_file("x", "feature start\n  show 1\n");
    let dir = p.parent().unwrap().to_path_buf();
    let args = ["explain", p.to_str().unwrap(), "--target", "x86-64-linux"];
    let (code, out, err) = gloss(&args);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(
        out.starts_with("Explain x.gloss for x86-64 Linux\n\nfeature start (line 1)\n"),
        "{out}"
    );
    assert!(out.contains("\nruntime\n"), "{out}");
    let names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["x.gloss"]);
}

#[test]
fn explain_of_a_program_with_errors_exits_3() {
    let p = temp_file("experr", "feature start\n  show nope\n");
    let (code, out, err) = gloss(&["explain", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("line 2: show nope"), "{err}");
}

#[test]
fn explain_with_allow_is_a_usage_error() {
    let p = temp_file("expallow", "feature start\n  show 1\n");
    let (code, out, err) = gloss(&["explain", p.to_str().unwrap(), "--allow", "a.csv"]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("usage: gloss"), "{err}");
}

const TWO_FEATURES: &str = "feature start\n  show 1\n\nfeature helper\n  show 2\n";

fn beside(p: &std::path::Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(p.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn flowchart_writes_one_svg_per_feature() {
    use std::os::unix::fs::PermissionsExt;
    let p = temp_named("flowtwo", "x.gloss", TWO_FEATURES);
    let (code, out, err) = gloss(&["flowchart", p.to_str().unwrap()]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(out, "Wrote x.start.svg\nWrote x.helper.svg\n");
    for name in ["x.start.svg", "x.helper.svg"] {
        let svg = std::fs::read_to_string(p.with_file_name(name)).unwrap();
        assert!(svg.starts_with("<svg "), "{svg}");
        let mode = std::fs::metadata(p.with_file_name(name)).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o644);
    }
}

#[test]
fn flowchart_of_a_program_with_errors_writes_nothing() {
    let p = temp_named("flowerr", "x.gloss", "feature start\n  show nope\n");
    let (code, out, err) = gloss(&["flowchart", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("line 2: show nope"), "{err}");
    assert_eq!(beside(&p), ["x.gloss"]);
}

#[test]
fn flowchart_with_allow_is_a_usage_error() {
    let p = temp_named("flowallow", "x.gloss", TWO_FEATURES);
    let (code, out, err) = gloss(&["flowchart", p.to_str().unwrap(), "--allow", "a.csv"]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("usage: gloss"), "{err}");
    assert_eq!(beside(&p), ["x.gloss"]);
}

#[test]
fn flowchart_reports_a_file_it_cannot_write() {
    let p = temp_named("flowfail", "x.gloss", TWO_FEATURES);
    std::fs::create_dir(p.with_file_name("x.start.svg")).unwrap();
    let (code, out, err) = gloss(&["flowchart", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("x.start.svg cannot be written: "), "{err}");
    assert!(
        err.trim_end().len() > "x.start.svg cannot be written: ".len(),
        "{err}"
    );
    assert!(!p.with_file_name("x.helper.svg").exists());
}

#[test]
fn flowchart_keeps_the_files_written_before_a_failure() {
    let p = temp_named("flowsecond", "x.gloss", TWO_FEATURES);
    std::fs::create_dir(p.with_file_name("x.helper.svg")).unwrap();
    let (code, out, err) = gloss(&["flowchart", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (3, "Wrote x.start.svg\n"));
    let prefix = "x.helper.svg cannot be written: ";
    assert!(err.starts_with(prefix), "{err}");
    assert!(err.trim_end().len() > prefix.len(), "{err}");
    assert!(p.with_file_name("x.start.svg").is_file());
}

#[test]
fn flowchart_of_a_bare_file_name_writes_in_the_current_folder() {
    let p = temp_named("flowbare", "x.gloss", TWO_FEATURES);
    let o = Command::new(env!("CARGO_BIN_EXE_gloss"))
        .args(["flowchart", "x.gloss"])
        .current_dir(p.parent().unwrap())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(o.stdout).unwrap(),
        "Wrote x.start.svg\nWrote x.helper.svg\n"
    );
    assert!(p.with_file_name("x.start.svg").is_file());
    assert!(p.with_file_name("x.helper.svg").is_file());
}

#[test]
fn flowchart_of_a_program_with_only_warnings_still_writes() {
    let p = temp_named(
        "flowwarn",
        "x.gloss",
        "feature helper\n  give 1\n  show 2\n\nfeature start\n  show 1\n",
    );
    let (code, out, err) = gloss(&["flowchart", p.to_str().unwrap()]);
    assert_eq!(
        (code, out.as_str()),
        (0, "Wrote x.helper.svg\nWrote x.start.svg\n"),
        "{err}"
    );
    assert!(err.contains("this line never runs"), "{err}");
    assert!(p.with_file_name("x.start.svg").is_file());
}

#[test]
fn step_without_a_view_says_so_before_looking_at_the_file() {
    let (code, out, err) = gloss(&["step", "nothere.gloss"]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (3, "", "gloss step needs --view terminal or --view web\n")
    );
}

const ONE_SHOW: &str = "feature start\n  show \"hi\"\n";
const SHOW_EVENT: &str = "{\"line\":2,\"event\":\"show\",\"text\":\"hi\"}\n";

/// Sets the modified time of `path` to `secs` seconds after a fixed point.
fn stamp(path: &std::path::Path, secs: u64) {
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + secs);
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(at).unwrap();
}

/// A program and a trace beside it, both stamped `source_at` and `trace_at`.
fn stepped(tag: &str, source: &str, trace: &[u8], source_at: u64, trace_at: u64) -> TempFile {
    let p = temp_named(tag, "x.gloss", source);
    std::fs::write(p.with_extension("trace"), trace).unwrap();
    stamp(&p, source_at);
    stamp(&p.with_extension("trace"), trace_at);
    p
}

fn step_web(p: &TempFile) -> (i32, String, String) {
    gloss(&["step", p.to_str().unwrap(), "--view", "web"])
}

fn refused(p: &TempFile, want: &str) {
    let (code, out, err) = step_web(p);
    assert_eq!((code, out.as_str(), err.as_str()), (3, "", want));
    assert!(!p.with_extension("step.html").exists());
}

#[test]
fn a_missing_trace_is_refused() {
    let p = temp_named("stepmiss", "x.gloss", ONE_SHOW);
    refused(&p, "x.trace not found; run gloss trace x.gloss first\n");
}

#[test]
fn a_trace_older_than_the_source_is_refused() {
    let p = stepped("stepold", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 9);
    refused(
        &p,
        "x.trace is older than x.gloss; run gloss trace x.gloss again\n",
    );
}

#[test]
fn a_trace_the_same_age_as_the_source_is_accepted() {
    let p = stepped("stepsame", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    let (code, out, err) = step_web(&p);
    assert_eq!(
        (code, out.as_str()),
        (0, "Wrote x.step.html\n1 step\n"),
        "{err}"
    );
}

#[test]
fn a_trace_that_is_not_text_is_refused() {
    let p = stepped("stepbytes", ONE_SHOW, &[0xff, 0xfe], 10, 10);
    let (code, out, err) = step_web(&p);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("x.trace cannot be read: "), "{err}");
    assert!(!p.with_extension("step.html").exists());
}

#[test]
fn a_line_that_does_not_decode_is_refused() {
    let p = stepped("stepbad", ONE_SHOW, b"nonsense\n", 10, 10);
    let (code, out, err) = step_web(&p);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("x.trace line 1 cannot be read ("), "{err}");
    assert!(err.ends_with(")\n"), "{err}");
    assert!(!p.with_extension("step.html").exists());
}

#[test]
fn a_trace_for_other_source_is_refused_not_misdrawn() {
    let trace = "{\"line\":2,\"event\":\"enter\",\"feature\":\"nope\",\"inputs\":{}}\n";
    let p = stepped("stepother", ONE_SHOW, trace.as_bytes(), 10, 10);
    let (code, out, err) = step_web(&p);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(
        err.starts_with("x.trace line 1 does not fit x.gloss ("),
        "{err}"
    );
    assert!(err.ends_with("); run gloss trace x.gloss again\n"), "{err}");
    assert!(!p.with_extension("step.html").exists());
}

#[test]
fn a_program_with_a_compile_error_writes_nothing() {
    let p = stepped("stepcompile", "feature start\n  show nope\n", b"", 10, 10);
    let (code, out, err) = step_web(&p);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(!err.is_empty());
    assert!(!p.with_extension("step.html").exists());
}

#[test]
fn a_trace_that_ends_in_a_failure_writes_the_page() {
    let trace = format!(
        "{SHOW_EVENT}{{\"line\":2,\"event\":\"fail\",\"failure\":1,\"message\":\"boom\"}}\n"
    );
    let p = stepped("stepfail", ONE_SHOW, trace.as_bytes(), 10, 10);
    let (code, out, err) = step_web(&p);
    assert_eq!(
        (code, out.as_str()),
        (0, "Wrote x.step.html\n2 steps\n"),
        "{err}"
    );
}

#[test]
fn the_page_is_written_beside_the_source_and_named() {
    let p = stepped("steppage", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    let (code, _, err) = step_web(&p);
    assert_eq!(code, 0, "{err}");
    let page = std::fs::read_to_string(p.with_extension("step.html")).unwrap();
    assert!(
        page.starts_with("<!DOCTYPE html>") || page.contains("<html"),
        "{page:.80}"
    );
    let names = leftovers(&p);
    assert_eq!(names, ["x.gloss", "x.step.html", "x.trace"]);
}

#[test]
fn the_page_is_the_same_bytes_every_time() {
    let p = stepped("stepsamebytes", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    assert_eq!(step_web(&p).0, 0);
    let first = std::fs::read(p.with_extension("step.html")).unwrap();
    assert_eq!(step_web(&p).0, 0);
    assert_eq!(std::fs::read(p.with_extension("step.html")).unwrap(), first);
}

#[test]
fn an_empty_trace_gives_a_zero_step_page() {
    let p = stepped("stepempty", ONE_SHOW, b"", 10, 10);
    let (code, out, err) = step_web(&p);
    assert_eq!(
        (code, out.as_str()),
        (0, "Wrote x.step.html\n0 steps\n"),
        "{err}"
    );
}

#[test]
fn a_large_trace_prints_its_size() {
    let trace = SHOW_EVENT.repeat(100_001);
    let p = stepped("steplarge", ONE_SHOW, trace.as_bytes(), 10, 10);
    let (code, out, err) = step_web(&p);
    assert_eq!(code, 0, "{err}");
    let page = std::fs::metadata(p.with_extension("step.html"))
        .unwrap()
        .len();
    assert_eq!(
        out,
        format!("Wrote x.step.html\n100001 steps\nthe page is {page} bytes\n")
    );
}

#[test]
fn a_refusal_leaves_an_existing_page_alone() {
    let p = temp_named("stepkeep", "x.gloss", ONE_SHOW);
    std::fs::write(p.with_extension("step.html"), "OLD").unwrap();
    let (code, _, _) = step_web(&p);
    assert_eq!(code, 3);
    assert_eq!(
        std::fs::read_to_string(p.with_extension("step.html")).unwrap(),
        "OLD"
    );
}

#[test]
fn a_newer_trace_is_accepted() {
    let p = stepped("stepnewer", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 11);
    let (code, out, err) = step_web(&p);
    assert_eq!(
        (code, out.as_str()),
        (0, "Wrote x.step.html\n1 step\n"),
        "{err}"
    );
}

#[test]
fn the_page_is_world_readable_and_a_write_failure_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    let p = stepped("stepmode", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    assert_eq!(step_web(&p).0, 0);
    let mode = std::fs::metadata(p.with_extension("step.html"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o644);
    let q = stepped("stepdir", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    std::fs::create_dir(q.with_extension("step.html")).unwrap();
    let (code, out, err) = step_web(&q);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(err.starts_with("x.step.html cannot be written: "), "{err}");
}

#[test]
fn exactly_a_hundred_thousand_steps_print_two_lines() {
    let trace = SHOW_EVENT.repeat(100_000);
    let p = stepped("stepedge", ONE_SHOW, trace.as_bytes(), 10, 10);
    let (code, out, err) = step_web(&p);
    assert_eq!(
        (code, out.as_str()),
        (0, "Wrote x.step.html\n100000 steps\n"),
        "{err}"
    );
}

#[test]
fn the_page_is_titled_with_the_file_name() {
    let p = stepped("steptitle", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    assert_eq!(step_web(&p).0, 0);
    let page = std::fs::read_to_string(p.with_extension("step.html")).unwrap();
    assert!(page.starts_with("<!DOCTYPE html>"), "{page:.80}");
    assert!(page.contains("<title>x.gloss - steps</title>"));
}

#[test]
fn a_compile_error_is_shown_before_a_missing_trace() {
    let p = temp_named("steporder1", "x.gloss", "feature start\n  show nope\n");
    let (code, out, err) = step_web(&p);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(!err.contains("not found"), "{err}");
    assert!(!err.is_empty());
}

#[test]
fn a_stale_trace_is_refused_as_stale_even_when_it_is_not_text() {
    let p = stepped("steporder2", ONE_SHOW, &[0xff, 0xfe], 10, 9);
    refused(
        &p,
        "x.trace is older than x.gloss; run gloss trace x.gloss again\n",
    );
}

// The terminal view, driven through `run_in` with a fake terminal and a given environment.

struct NoPrompt;

impl gloss::cli::Prompt for NoPrompt {
    fn is_terminal(&self) -> bool {
        false
    }
    fn ask(&mut self, question: &str) -> Option<String> {
        panic!("unexpected question: {question}");
    }
}

fn step_terminal_in(
    p: &TempFile,
    term: &mut gloss::step::term::fake::FakeTerminal,
    vars: &[(&str, &str)],
) -> (i32, String, String) {
    let args: Vec<String> = ["step", p.to_str().unwrap(), "--view", "terminal"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let env = |key: &str| {
        vars.iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_string())
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = gloss::cli::run_in(&args, &mut out, &mut err, &mut NoPrompt, term, &env);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn keys(keys: &[&str]) -> gloss::step::term::fake::FakeTerminal {
    use gloss::step::term::fake::{FakeTerminal, Input};
    FakeTerminal::new().with_input(
        keys.iter()
            .map(|k| Input::Bytes(k.as_bytes().to_vec()))
            .collect(),
    )
}

#[test]
fn terminal_view_runs_and_quits_on_q() {
    let p = stepped("termrun", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    let mut term = keys(&["n", "q"]);
    let (code, out, err) = step_terminal_in(&p, &mut term, &[]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
    assert_eq!(
        term.log,
        [
            "save",
            "install signals",
            "raw",
            "size",
            "size",
            "restore saved:1",
            "uninstall signals"
        ]
    );
    let shown = String::from_utf8_lossy(&term.written);
    assert!(shown.contains("step 1 of 1"), "{shown}");
}

#[test]
fn terminal_view_refuses_without_a_terminal() {
    let p = stepped("termnotty", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    let mut term = keys(&[]);
    term.tty = false;
    let (code, out, err) = step_terminal_in(&p, &mut term, &[]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (3, "", "gloss step --view terminal needs a terminal\n")
    );
    assert!(term.log.is_empty() && term.written.is_empty());
}

#[test]
fn the_trace_refusals_come_before_the_terminal_check() {
    let mut term = keys(&[]);
    term.tty = false;
    let p = temp_named("termorder1", "x.gloss", ONE_SHOW);
    let (code, out, err) = step_terminal_in(&p, &mut term, &[]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (3, "", "x.trace not found; run gloss trace x.gloss first\n")
    );
    let p = temp_named("termorder2", "x.gloss", "feature start\n  show nope\n");
    let (code, out, err) = step_terminal_in(&p, &mut term, &[]);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(
        !err.is_empty() && !err.contains("needs a terminal"),
        "{err}"
    );
    assert!(term.log.is_empty());
}

#[test]
fn no_color_is_passed_to_the_screen() {
    let p = stepped("termcolour", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    let shown = |vars: &[(&str, &str)]| {
        let mut term = keys(&["q"]);
        assert_eq!(step_terminal_in(&p, &mut term, vars).0, 0);
        String::from_utf8_lossy(&term.written).into_owned()
    };
    assert!(shown(&[]).contains("\x1b[1;36m"));
    assert!(shown(&[("NO_COLOR", "")]).contains("\x1b[1;36m"));
    assert!(!shown(&[("NO_COLOR", "1")]).contains("\x1b[1;36m"));
}

#[test]
fn a_failed_stty_is_a_refusal() {
    let p = stepped("termstty", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    let mut term = keys(&[]);
    term.fail_save = true;
    let (code, out, err) = step_terminal_in(&p, &mut term, &[]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (
            3,
            "",
            "gloss step: cannot use the terminal (fake failure)\n"
        )
    );
}

#[test]
fn a_locale_that_is_not_utf_8_is_refused_by_the_variable_in_use() {
    let p = stepped("termlocale", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    let refusal = |vars: &[(&str, &str)]| {
        let mut term = keys(&["q"]);
        let (code, out, err) = step_terminal_in(&p, &mut term, vars);
        assert!(out.is_empty());
        (code, err, term.log.is_empty())
    };
    let said = |var: &str, value: &str| {
        (
            3,
            format!("gloss step --view terminal needs a UTF-8 terminal ({var} is {value})\n"),
            true,
        )
    };
    assert_eq!(refusal(&[("LANG", "C")]), said("LANG", "C"));
    assert_eq!(refusal(&[("LANG", "xutf8")]), said("LANG", "xutf8"));
    assert_eq!(
        refusal(&[("LANG", "en_US.xutf-8")]),
        said("LANG", "en_US.xutf-8")
    );
    assert_eq!(
        refusal(&[("LC_ALL", "POSIX"), ("LANG", "en_US.UTF-8")]),
        said("LC_ALL", "POSIX")
    );
    assert_eq!(
        refusal(&[("LC_ALL", ""), ("LC_CTYPE", "C"), ("LANG", "en_US.UTF-8")]),
        said("LC_CTYPE", "C")
    );
    for ok in [
        &[][..],
        &[("LANG", "en_US.UTF-8")],
        &[("LANG", "de_DE.utf8")],
        &[("LANG", "UTF-8")],
        &[("LANG", "en_US.UTF-8@euro")],
        &[("LC_ALL", "C.UTF-8"), ("LANG", "C")],
        &[("LC_ALL", ""), ("LANG", "en_GB.UTF-8")],
    ] {
        assert_eq!(refusal(ok).0, 0, "{ok:?}");
    }
}

#[test]
fn the_locale_check_comes_after_the_trace_and_terminal_checks() {
    let bad = [("LANG", "C")];
    let p = temp_named("termlocale1", "x.gloss", ONE_SHOW);
    let (code, out, err) = step_terminal_in(&p, &mut keys(&[]), &bad);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (3, "", "x.trace not found; run gloss trace x.gloss first\n")
    );
    let p = stepped("termlocale2", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    let mut term = keys(&[]);
    term.tty = false;
    let (code, out, err) = step_terminal_in(&p, &mut term, &bad);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (3, "", "gloss step --view terminal needs a terminal\n")
    );
}

fn step_terminal_binary(p: &TempFile) -> (i32, String, String) {
    gloss(&["step", p.to_str().unwrap(), "--view", "terminal"])
}

#[test]
fn step_terminal_without_a_terminal_says_so() {
    let p = stepped("termbin", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    assert_eq!(
        step_terminal_binary(&p),
        (
            3,
            "".into(),
            "gloss step --view terminal needs a terminal\n".into()
        )
    );
}

#[test]
fn step_terminal_still_refuses_a_missing_trace_first() {
    let p = temp_named("termbin2", "x.gloss", ONE_SHOW);
    assert_eq!(
        step_terminal_binary(&p),
        (
            3,
            "".into(),
            "x.trace not found; run gloss trace x.gloss first\n".into()
        )
    );
}

#[test]
fn step_terminal_with_a_compile_error_prints_it() {
    let p = temp_named("termbin3", "x.gloss", "feature start\n  show nope\n");
    let (code, out, err) = step_terminal_binary(&p);
    assert_eq!((code, out.as_str()), (3, ""));
    assert!(
        !err.is_empty() && !err.contains("needs a terminal"),
        "{err}"
    );
}

#[test]
fn the_not_built_yet_line_is_gone() {
    let p = stepped("termbin4", ONE_SHOW, SHOW_EVENT.as_bytes(), 10, 10);
    for view in ["terminal", "web"] {
        let (_, _, err) = gloss(&["step", p.to_str().unwrap(), "--view", view]);
        assert!(!err.contains("not built yet"), "{err}");
    }
}

const USING: &str = "use \"r.gloss\"\nfeature start\n  run f of r.gloss\n";
const USED: &str = "feature f\n  show 1\n";

/// A program in two files, in a folder of its own; the main file is the one returned.
fn two_files(tag: &str, main: &str, used: &str) -> TempFile {
    let p = temp_named(tag, "main.gloss", main);
    std::fs::write(p.with_file_name("r.gloss"), used).unwrap();
    p
}

#[test]
fn build_reads_used_files() {
    let p = two_files("multibuild", USING, USED);
    let (code, out, err) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "Built main\n", ""));
}

#[test]
fn an_error_in_a_used_file_is_shown_with_its_path() {
    let p = two_files("multierr", USING, "feature f\n  show nope\n");
    let (code, _, err) = gloss(&["build", p.to_str().unwrap()]);
    assert_eq!(code, 3);
    assert!(err.contains("r.gloss line 2: "), "{err}");
}

#[test]
fn format_formats_one_file_and_opens_no_other() {
    let text = "use \"gone.gloss\"\n\nfeature start\n  show 1\n";
    let p = temp_named("multifmt", "main.gloss", text);
    let (code, out, err) = gloss(&["format", p.to_str().unwrap()]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (0, "main.gloss is already formatted\n", "")
    );
}

/// A trace of `USING`: the call into `r.gloss`, its show, and the return.
const MULTI_TRACE: &str = concat!(
    r#"{"line":3,"event":"enter","feature":"f of r.gloss","inputs":{}}"#,
    "\n",
    r#"{"line":2,"source":"r.gloss","event":"show","text":"1"}"#,
    "\n",
    r#"{"line":3,"event":"leave","feature":"f of r.gloss"}"#,
    "\n",
);

/// Q5: `gloss step` takes a program in several files.
#[test]
fn step_takes_programs_in_several_files() {
    let p = two_files("multistep", USING, USED);
    std::fs::write(p.with_extension("trace"), MULTI_TRACE).unwrap();
    let (code, out, err) = gloss(&["step", p.to_str().unwrap(), "--view", "web"]);
    assert!(!err.contains("several files"), "{err}");
    assert_eq!(
        (code, out.as_str()),
        (0, "Wrote main.step.html\n3 steps\n"),
        "{err}"
    );
    // The terminal view runs on the same files: step 2 is inside r.gloss.
    let mut term = keys(&["n", "n", "q"]);
    let (code, out, err) = step_terminal_in(&p, &mut term, &[]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
    let shown = String::from_utf8_lossy(&term.written);
    assert!(shown.contains("source r.gloss"), "{shown}");
    assert!(shown.contains("> f of r.gloss  (line 3)"), "{shown}");
}

/// Q16: a trace older than a used file is stale, and the page is not written.
#[test]
fn step_refuses_a_trace_older_than_a_used_file() {
    let p = two_files("multistale", USING, USED);
    std::fs::write(p.with_extension("trace"), MULTI_TRACE).unwrap();
    stamp(&p, 5);
    stamp(&p.with_extension("trace"), 9);
    stamp(&p.with_file_name("r.gloss"), 10);
    let before = leftovers(&p);
    let (code, out, err) = gloss(&["step", p.to_str().unwrap(), "--view", "web"]);
    let said = "main.trace is older than r.gloss; run gloss trace main.gloss again\n";
    assert_eq!((code, out.as_str(), err.as_str()), (3, "", said));
    assert_eq!(leftovers(&p), before);
}

/// Q5: `gloss trace` runs a program in several files, on Linux; elsewhere it gets as
/// far as the host check, never the refusal for several files.
#[test]
fn trace_writes_a_trace_for_several_files() {
    let p = two_files("multitrace", USING, USED);
    let (code, out, err) = gloss(&["trace", p.to_str().unwrap()]);
    if !HOST_RUNS {
        eprintln!("skipped the run of the trace: this host runs no programs");
        assert_eq!((code, out.as_str()), (3, ""));
        assert_eq!(
            err,
            refusal_of_a_host_that_runs_nothing("trace", "programs")
        );
        return;
    }
    let narration = "line 3: calling f of r.gloss\n1\nline 3: f of r.gloss ends\n";
    assert_eq!((code, out.as_str(), err.as_str()), (0, narration, ""));
    let trace = std::fs::read_to_string(p.with_extension("trace")).unwrap();
    assert!(
        trace.contains("{\"line\":2,\"source\":\"r.gloss\",\"event\":\"show\",\"text\":\"1\"}\n"),
        "{trace}"
    );
}

#[test]
fn a_used_file_with_an_error_stops_trace_and_flowchart() {
    let p = two_files("multirefuse2", USING, "feature f\n  show nope\n");
    let path = p.to_str().unwrap();
    for args in [vec!["trace", path], vec!["flowchart", path]] {
        let (code, _, err) = gloss(&args);
        assert_eq!(code, 3);
        assert!(err.contains("r.gloss line 2: "), "{err}");
        assert!(!err.contains("several files"), "{err}");
    }
}

#[test]
fn explain_lists_a_program_in_several_files() {
    let p = two_files("multiexplain", USING, USED);
    let (code, out, err) = gloss(&["explain", p.to_str().unwrap()]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.contains("\nfeature f of r.gloss (line 1)\n"), "{out}");
    assert!(out.contains("\nr.gloss line 2: show 1\n"), "{out}");
}

#[test]
fn no_tests_only_when_no_file_has_one() {
    let p = two_files("multinotests", USING, USED);
    let (code, out, _) = gloss(&["test", p.to_str().unwrap()]);
    assert_eq!((code, out.as_str()), (0, "No tests in main.gloss\n"));
    let used = format!("{USED}\ntest \"a\"\n  set y to 1\n");
    let p = two_files("multinotests2", USING, &used);
    let (code, out, err) = gloss(&["test", p.to_str().unwrap()]);
    assert!(!out.contains("No tests in"), "{out}");
    if !HOST_RUNS {
        eprintln!("skipped the run of r.gloss's test: this host runs no programs");
    }
    assert_used_file_test_run(HOST_RUNS, code, &out, &err);
}

/// What `gloss test` gives for a program whose used file has one passing test: the run on a
/// host that runs programs, the refusal elsewhere. `runs` says which of the two to expect.
fn assert_used_file_test_run(runs: bool, code: i32, out: &str, err: &str) {
    if runs {
        assert_eq!(code, 0, "{err}");
        assert_eq!(out, "\nr.gloss:\npass  a\n\n1 passed, 0 failed\n", "{err}");
    } else {
        assert_eq!(code, 3, "{err}");
        let refusal = refusal_of_a_host_that_runs_nothing("test", "tests");
        assert!(err.ends_with(&refusal), "{err}");
    }
}

#[test]
fn the_used_file_test_check_accepts_each_hosts_output_and_refuses_the_other() {
    let run = "\nr.gloss:\npass  a\n\n1 passed, 0 failed\n";
    let refusal = refusal_of_a_host_that_runs_nothing("test", "tests");
    assert_used_file_test_run(true, 0, run, "");
    assert_used_file_test_run(false, 3, "", &refusal);
    let wrong = |linux, code, out, err| {
        std::panic::catch_unwind(|| assert_used_file_test_run(linux, code, out, err)).is_err()
    };
    assert!(wrong(true, 3, "", &refusal));
    assert!(wrong(false, 0, run, ""));
}

#[cfg(target_os = "linux")]
#[test]
fn tests_of_every_file_run_and_a_failing_one_fails_the_run() {
    let main = format!("{USING}\ntest \"m\"\n  set y to 1\n");
    let used = format!("{USED}\ntest \"a\"\n  set y to 1\n\ntest \"b\"\n  expect 1 is 2\n");
    let p = two_files("multitestrun", &main, &used);
    let (code, out, _) = gloss(&["test", p.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.starts_with("pass  m\n\nr.gloss:\npass  a\nfail  b\n"),
        "{out}"
    );
    assert!(out.ends_with("\n2 passed, 1 failed\n"), "{out}");
}

/// The program's folder is the one the named file is in, so a link to the main file finds the
/// used files beside the link, not beside the file it points to.
#[cfg(unix)]
#[test]
fn a_symlinked_main_file_reads_used_files_beside_the_link() {
    let beside_link = temp_named("multilinkdir", "r.gloss", USED);
    let real = temp_named("multilinkreal", "main.gloss", USING);
    let link = beside_link.with_file_name("main.gloss");
    std::os::unix::fs::symlink(&*real, &link).unwrap();
    assert!(!real.with_file_name("r.gloss").exists());
    let (code, out, err) = gloss(&["build", link.to_str().unwrap()]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "Built main\n", ""));
    // Dropping the file removes its whole folder: the link and the built file go with it.
    let folders = [
        link.parent().unwrap().to_path_buf(),
        real.parent().unwrap().to_path_buf(),
    ];
    drop(beside_link);
    drop(real);
    assert!(folders.iter().all(|f| !f.exists()), "{folders:?}");
}

#[test]
fn a_relative_path_with_a_folder_reads_used_files_from_that_folder() {
    let p = two_files("multirelative", USING, USED);
    let dir = p.parent().unwrap();
    let arg = format!("{}/main.gloss", dir.file_name().unwrap().to_str().unwrap());
    let o = Command::new(env!("CARGO_BIN_EXE_gloss"))
        .args(["build", &arg])
        .current_dir(dir.parent().unwrap())
        .output()
        .unwrap();
    let (out, err) = (
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    );
    assert_eq!(
        (o.status.code(), out.as_str(), err.as_str()),
        (Some(0), "Built main\n", "")
    );
}

#[test]
fn a_bare_file_name_means_the_current_folder() {
    let p = two_files("multicwd", USING, USED);
    let dir = p.parent().unwrap().join("sub");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("s.gloss"), "feature g\n  show 2\n").unwrap();
    let main = "use \"r.gloss\"\nuse \"sub/s.gloss\"\nfeature start\n  run f of r.gloss\n  run g of sub/s.gloss\n";
    std::fs::write(&*p, main).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_gloss"))
        .args(["flowchart", "main.gloss"])
        .current_dir(p.parent().unwrap())
        .output()
        .unwrap();
    let err = String::from_utf8(o.stderr).unwrap();
    let out = String::from_utf8(o.stdout).unwrap();
    assert_eq!((o.status.code(), err.as_str()), (Some(0), ""));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            "Wrote main.start.svg",
            "Wrote r.f.svg",
            "Wrote sub/s.g.svg",
            "Wrote main.overview.svg"
        ],
        "{out}"
    );
    assert!(p.with_file_name("r.f.svg").exists());
    assert!(dir.join("s.g.svg").exists());
}

/// Q11: the overview is written after every feature chart.
#[test]
fn flowchart_writes_the_overview_last() {
    let p = two_files("overviewlast", USING, USED);
    let (code, out, err) = gloss(&["flowchart", p.to_str().unwrap()]);
    assert_eq!((code, err.as_str()), (0, ""));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            "Wrote main.start.svg",
            "Wrote r.f.svg",
            "Wrote main.overview.svg"
        ],
        "{out}"
    );
    let svg = std::fs::read_to_string(p.with_file_name("main.overview.svg")).unwrap();
    assert!(svg.starts_with("<svg "), "{svg}");
    assert!(svg.contains("<title>main.gloss: overview</title>"), "{svg}");
    assert!(svg.contains(">r.gloss</text>"), "{svg}");
}

/// Q11: a feature named `overview` keeps its own chart's name.
#[test]
fn the_overview_steps_aside_for_a_feature_named_overview() {
    let p = two_files(
        "overviewaside",
        "use \"r.gloss\"\nfeature start\n  run overview\nfeature overview\n  run f of r.gloss\n",
        USED,
    );
    let (code, out, err) = gloss(&["flowchart", p.to_str().unwrap()]);
    assert_eq!((code, err.as_str()), (0, ""));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            "Wrote main.start.svg",
            "Wrote main.overview.svg",
            "Wrote r.f.svg",
            "Wrote main.overview-of-files.svg"
        ],
        "{out}"
    );
    let own = std::fs::read_to_string(p.with_file_name("main.overview.svg")).unwrap();
    assert!(own.contains("feature overview"), "{own}");
}

#[test]
fn a_single_file_program_has_no_overview() {
    let p = temp_named("overviewnone", "x.gloss", TWO_FEATURES);
    let (code, out, err) = gloss(&["flowchart", p.to_str().unwrap()]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(out, "Wrote x.start.svg\nWrote x.helper.svg\n");
    assert!(!p.with_file_name("x.overview.svg").exists());
}

/// Q7: a used file's charts are written beside it, in its folder under the main file's.
#[test]
fn flowchart_writes_each_files_charts_beside_it() {
    let p = temp_named(
        "multichart",
        "main.gloss",
        "use \"billing/reports.gloss\"\nfeature start\n  run print_invoice of billing/reports.gloss\n",
    );
    let dir = p.parent().unwrap().join("billing");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("reports.gloss"),
        "feature print_invoice\n  show 1\n",
    )
    .unwrap();
    let (code, out, err) = gloss(&["flowchart", p.to_str().unwrap()]);
    assert_eq!((code, err.as_str()), (0, ""));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            "Wrote main.start.svg",
            "Wrote billing/reports.print_invoice.svg",
            "Wrote main.overview.svg"
        ],
        "{out}"
    );
    assert!(dir.join("reports.print_invoice.svg").exists());
    assert!(p.with_file_name("main.start.svg").exists());
}

/// `gloss` on a pretend host (P1, P3): the default target and the refusals follow the machine.
fn gloss_on(host: (&'static str, &'static str), args: &[&str]) -> (i32, String, String) {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let env = |_: &str| None;
    let mut term = gloss::step::term::fake::FakeTerminal::new();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = gloss::cli::run_on(
        host,
        &args,
        &mut out,
        &mut err,
        &mut NoPrompt,
        &mut term,
        &env,
    );
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn the_default_target_is_the_hosts() {
    let machine = |host, arg: &[&str]| {
        let p = temp_file("hostdefault", "feature start\n  show 1\n");
        let mut args = vec!["explain", p.to_str().unwrap()];
        args.extend_from_slice(arg);
        gloss_on(host, &args).1
    };
    let header = |text: &str| text.lines().next().unwrap().to_string();
    assert_eq!(
        header(&machine(("linux", "aarch64"), &[])),
        "Explain hostdefault.gloss for arm64 Linux"
    );
    for host in [("linux", "x86_64"), ("macos", "x86_64")] {
        assert_eq!(
            header(&machine(host, &[])),
            "Explain hostdefault.gloss for x86-64 Linux"
        );
    }
    // an arm64 Mac defaults to arm64 macOS; its listing header adds what it calls
    assert!(
        header(&machine(("macos", "aarch64"), &[]))
            .starts_with("Explain hostdefault.gloss for arm64 macOS"),
    );
    let flagged = machine(("linux", "aarch64"), &["--target", "x86-64-linux"]);
    assert_eq!(
        header(&flagged),
        "Explain hostdefault.gloss for x86-64 Linux"
    );
}

#[test]
fn an_arm64_linux_host_builds_arm64_by_default() {
    let p = temp_file("hostbuild", "feature start\n  show 1\n");
    let path = p.to_str().unwrap();
    assert_eq!(gloss_on(("linux", "aarch64"), &["build", path]).0, 0);
    let bytes = std::fs::read(p.with_extension("")).unwrap();
    assert_eq!(u16::from_le_bytes([bytes[18], bytes[19]]), 183);
    assert_eq!(gloss_on(("linux", "x86_64"), &["build", path]).0, 0);
    let bytes = std::fs::read(p.with_extension("")).unwrap();
    assert_eq!(u16::from_le_bytes([bytes[18], bytes[19]]), 62);
}

#[test]
fn test_and_trace_refuse_by_host_and_default() {
    let tested = "feature start\n  show 1\n\ntest \"t\"\n  expect 1 is 1\n";
    let p = temp_file("hostrefuse", tested);
    let path = p.to_str().unwrap();
    let only = |m: &str, c: &str| format!("gloss {c} runs programs for this machine only ({m})\n");
    let nothing = |c: &str, w: &str| format!("gloss {c} runs {w} on Linux or arm64 macOS only\n");
    for (command, what) in [("test", "tests"), ("trace", "programs")] {
        // a host that runs nothing says so, whatever the target
        for host in [("macos", "x86_64"), ("windows", "x86_64")] {
            let err = gloss_on(host, &[command, path]).2;
            assert_eq!(err, nothing(command, what), "{host:?}");
        }
        // an arm64 Mac runs its default target, arm64 macOS, and refuses a Linux one
        let mac = gloss_on(
            ("macos", "aarch64"),
            &[command, path, "--target", "x86-64-linux"],
        );
        assert_eq!(mac.2, only("arm64 macOS", command));
        // a Linux host refuses the other machine's target, before anything is written
        let arm = gloss_on(
            ("linux", "aarch64"),
            &[command, path, "--target", "x86-64-linux"],
        );
        assert_eq!(arm.2, only("arm64 Linux", command));
        let x86 = gloss_on(
            ("linux", "x86_64"),
            &[command, path, "--target", "arm64-linux"],
        );
        assert_eq!(x86.2, only("x86-64 Linux", command));
        assert!(!p.with_extension("trace").exists());
    }
}

/// The real binary on the real host, on every host: asked for a target this machine does not
/// run, `test` and `trace` refuse with status 3 before writing anything. This is the
/// CI-reachable check of the path through `std::env::consts`; the `*_refuses_off_linux` tests
/// compile in only on a host that runs nothing, which no CI host is.
#[test]
fn the_real_host_refuses_a_target_it_does_not_run() {
    use gloss::target::TargetName;
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let other = [
        TargetName::X86_64Linux,
        TargetName::Arm64Linux,
        TargetName::Arm64Macos,
    ]
    .into_iter()
    .find(|t| !gloss::testrun::host_runs(os, arch, *t))
    .expect("no machine runs all three targets");
    let runs_something = [
        TargetName::X86_64Linux,
        TargetName::Arm64Linux,
        TargetName::Arm64Macos,
    ]
    .into_iter()
    .any(|t| gloss::testrun::host_runs(os, arch, t));
    let tested = "feature start\n  show 1\n\ntest \"t\"\n  expect 1 is 1\n";
    let p = temp_file("realhostrefuse", tested);
    for (command, what) in [("test", "tests"), ("trace", "programs")] {
        let (code, out, err) = gloss(&[command, p.to_str().unwrap(), "--target", other.flag()]);
        let want = if runs_something {
            format!(
                "gloss {command} runs programs for this machine only ({})\n",
                TargetName::host_for(os, arch).display()
            )
        } else {
            refusal_of_a_host_that_runs_nothing(command, what)
        };
        assert_eq!((code, out.as_str(), err), (3, "", want), "{command}");
        assert!(!p.with_extension("trace").exists());
        assert!(!p.with_extension("").exists(), "nothing is built");
    }
}
