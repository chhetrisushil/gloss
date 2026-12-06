//! Every `examples/<name>.gloss` is built by the real `gloss` binary and run on Linux, and its
//! output must equal `<name>.out` beside it. Each runs in a temporary copy of `examples/` as its
//! current folder, so a program that saves never changes the committed files. Each example must
//! also already be in the layout `gloss format` writes, so the examples read as canonical Gloss.

mod run_support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use run_support::{
    DEADLINE, TempDir, build_command, copy_tree, count_cases, each_target, run_case,
};

/// The `.gloss` files of `examples/expenses_split/`, so a lost file fails its test.
const MIN_SPLIT_FILES: usize = 5;

/// Raised by every change that adds examples, so a lost file fails the sweep.
const MIN_EXAMPLES: usize = 14;

/// Raised by every change that gives an example tests.
const MIN_EXAMPLES_WITH_TESTS: usize = 14;

fn examples() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "gloss"))
        .collect();
    found.sort();
    found
}

fn gloss(args: &[&str], file: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_gloss"))
        .args(args)
        .arg(file)
        .output()
        .unwrap()
}

/// The names of the files in `examples/` and their contents, to check a run changed none.
fn snapshot() -> Vec<(PathBuf, Vec<u8>)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| !p.is_dir())
        .map(|p| (p.clone(), std::fs::read(&p).unwrap()))
        .collect();
    files.sort();
    files
}

/// Every file under `examples/` at any depth, with its contents: covers the example folders.
fn deep_snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(deep_snapshot(&path));
        } else {
            let bytes = std::fs::read(&path).unwrap();
            files.push((path, bytes));
        }
    }
    files.sort();
    files
}

#[test]
fn every_example_builds_runs_and_shows_its_output() {
    let found = examples();
    assert!(found.len() >= MIN_EXAMPLES, "too few examples");
    let before = snapshot();
    let examples_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let deep_before = deep_snapshot(&examples_dir);
    each_target(|target| {
        // A fresh folder per target: a program that saves would otherwise start the next
        // target from the files the last one left. Every file of `examples/` (sources,
        // approvals, data) is copied beside the executables.
        let folder = TempDir::new(&format!("examples-{}", target.flag()));
        for (path, bytes) in &before {
            std::fs::write(folder.0.join(path.file_name().unwrap()), bytes).unwrap();
        }
        let mut ran_examples = 0;
        for example in &found {
            let name = example.file_stem().unwrap().to_str().unwrap();
            let source = folder.0.join(format!("{name}.gloss"));
            let built = build_command(&source).output().unwrap();
            assert_eq!(built.status.code(), Some(0), "case {name}: {built:?}");
            // The build rewrites a changed `.allow` (D28), so compare it with the committed
            // one: a stale or over-broad approval must fail here.
            if let Ok(committed) = std::fs::read(example.with_extension("allow")) {
                let rebuilt = std::fs::read(source.with_extension("allow")).unwrap();
                assert_eq!(
                    rebuilt, committed,
                    "case {name}: {name}.allow is not what the build writes"
                );
            }
            let Some(ran) = run_case(&folder.0.join(name), b"", DEADLINE, &folder.0, &[], None)
            else {
                continue; // no runner: the build checks above were the case
            };
            let want =
                std::fs::read(example.with_extension("out")).expect("every example has an .out");
            assert_eq!(ran.unwrap(), (0, want, Vec::new()), "case {name}");
            ran_examples += 1;
        }
        count_cases("examples", target, ran_examples, MIN_EXAMPLES);
    });
    // A tripwire for harness regressions (such as running in the real folder), not a check on
    // programs: RESOLVE_BENEATH and the temporary folder already keep a save out of `examples/`.
    assert!(
        snapshot() == before,
        "running the examples changed the committed examples/ folder"
    );
    assert!(
        deep_snapshot(&examples_dir) == deep_before,
        "running the examples changed a file inside an example folder"
    );
}

#[test]
fn the_folder_example_builds_runs_tests_and_is_formatted() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/expenses_split");
    let files = gloss_files(&source);
    assert!(files.len() >= MIN_SPLIT_FILES, "too few files: {files:?}");
    let dir = TempDir::new("expenses-split");
    let copy = dir.0.join("program");
    copy_tree(&source, &copy);
    let text = std::fs::read_to_string(source.join("main.gloss")).unwrap();
    let folder = gloss::program::folder::StdFolder::new(&source);
    let checked = gloss::check_files("main.gloss", &text, &folder)
        .1
        .expect("the folder example checks clean");
    each_target(|target| {
        // Its own tree per target, so no build starts from what another left.
        let program = dir.0.join(format!("program-{}", target.flag()));
        copy_tree(&source, &program);
        let main = program.join("main.gloss");
        let built = build_command(&main).output().unwrap();
        assert_eq!(built.status.code(), Some(0), "{built:?}");
        let allowed = std::fs::read(source.join("main.allow")).expect("a committed main.allow");
        assert_eq!(std::fs::read(program.join("main.allow")).unwrap(), allowed);
        // The program runs in a folder seeded with `main.files`, beside the executable.
        let work = dir.0.join(format!("work-{}", target.flag()));
        copy_tree(&source.join("main.files"), &work);
        let want = std::fs::read(source.join("main.out")).expect("a committed main.out");
        assert!(!want.is_empty());
        if let Some(ran) = run_case(&program.join("main"), b"", DEADLINE, &work, &[], None) {
            assert_eq!(ran.unwrap(), (0, want, Vec::new()));
        }
        // The tests of every file, through the test build as in
        // `every_example_with_tests_passes_them`.
        let bytes = checked
            .test_executable_for(target)
            .expect("builds as tests");
        let exe = dir.0.join(format!("tests-{}", target.flag()));
        std::fs::write(&exe, bytes).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let empty = dir.0.join(format!("empty-{}", target.flag()));
        std::fs::create_dir(&empty).unwrap();
        let want =
            std::fs::read(source.join("main.tests.out")).expect("a committed main.tests.out");
        if let Some(ran) = run_case(&exe, b"", DEADLINE, &empty, &[], None) {
            assert_eq!(ran.unwrap(), (0, want, Vec::new()));
        }
    });
    // Every file is already in the layout `gloss format` writes.
    for file in files {
        let rel = file.strip_prefix(&source).unwrap();
        let target = copy.join(rel);
        let formatted = gloss(&["format"], &target);
        assert_eq!(formatted.status.code(), Some(0), "{rel:?}: {formatted:?}");
        assert_eq!(
            std::fs::read(&target).unwrap(),
            std::fs::read(&file).unwrap(),
            "{rel:?} is not formatted"
        );
    }
}

/// Every `.gloss` file under `dir`, sorted.
fn gloss_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(gloss_files(&path));
        } else if path.extension().is_some_and(|x| x == "gloss") {
            found.push(path);
        }
    }
    found.sort();
    found
}

#[test]
fn every_example_is_already_formatted() {
    for example in examples() {
        let name = example.file_stem().unwrap().to_str().unwrap();
        let dir = TempDir::new(&format!("format-{name}"));
        let copy = dir.0.join(format!("{name}.gloss"));
        std::fs::copy(&example, &copy).unwrap();
        let formatted = gloss(&["format"], &copy);
        assert_eq!(formatted.status.code(), Some(0), "{name}: {formatted:?}");
        let before = std::fs::read(&example).unwrap();
        assert_eq!(
            std::fs::read(&copy).unwrap(),
            before,
            "{name} is not formatted"
        );
    }
}

fn test_outputs() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_str().is_some_and(|s| s.ends_with(".tests.out")))
        .collect();
    found.sort();
    found
}

/// The example a `<name>.tests.out` belongs to.
fn program_of(tests_out: &Path) -> PathBuf {
    let name = tests_out.file_name().unwrap().to_str().unwrap();
    tests_out.with_file_name(format!(
        "{}.gloss",
        name.strip_suffix(".tests.out").unwrap()
    ))
}

#[test]
fn every_tests_out_has_its_example() {
    for out in test_outputs() {
        assert!(
            program_of(&out).is_file(),
            "{} has no .gloss",
            out.display()
        );
    }
}

/// Runs each example's tests through `build_test_executable` and the runner, not through
/// `gloss test`, which refuses to run on a host that is not Linux (D38). The folder the tests
/// run in is empty: tests use pretend files, so none is created.
#[test]
fn every_example_with_tests_passes_them() {
    let outs = test_outputs();
    assert!(
        outs.len() >= MIN_EXAMPLES_WITH_TESTS,
        "too few examples with tests"
    );
    each_target(|target| {
        let folder = TempDir::new(&format!("example-tests-{}", target.flag()));
        let mut ran_examples = 0;
        for out in &outs {
            let program = program_of(out);
            let name = program.file_stem().unwrap().to_str().unwrap();
            let text = std::fs::read_to_string(&program).unwrap();
            let checked = gloss::check_program(&text)
                .1
                .unwrap_or_else(|| panic!("{name}: does not check clean"));
            let module = checked.test_module().unwrap();
            assert!(
                !module.has_file_primitive(),
                "{name} reaches a file primitive"
            );
            let bytes = checked
                .test_executable_for(target)
                .unwrap_or_else(|d| panic!("{name}: does not build as tests: {d:?}"));
            let exe = folder.0.join(format!("{name}.tests"));
            std::fs::write(&exe, bytes).unwrap();
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
            let Some(ran) = run_case(&exe, b"", DEADLINE, &folder.0, &[], None) else {
                continue; // no runner: the build was the check
            };
            let want = std::fs::read(out).unwrap();
            assert_eq!(ran.unwrap(), (0, want, Vec::new()), "case {name}");
            ran_examples += 1;
        }
        count_cases(
            "examples tests",
            target,
            ran_examples,
            MIN_EXAMPLES_WITH_TESTS,
        );
        let left: Vec<_> = std::fs::read_dir(&folder.0)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(
            left.iter().all(|f| f.to_str().unwrap().ends_with(".tests")),
            "a test run left files behind: {left:?}"
        );
    });
}
