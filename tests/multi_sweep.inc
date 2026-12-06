// Shared by tests/multi_cases.rs and src/irsim/multi_cases.rs through `include!`, so both read
// the multi-file cases the same way. Needs `std::path::{Path, PathBuf}` in scope, and
// tests/run_sweep.inc for the case-reading helpers (`case_lines`, `read_tree`, ...).

/// Raised by every task that adds cases.
const MIN_MULTI_CASES: usize = 16;

/// The least number of cases that hold a `main.trace` (and its narration, `main.trace.out`).
const MIN_MULTI_TRACE_CASES: usize = 5;

/// The files a case folder may hold at its top level besides the program's own files.
const CASE_FILES: [&str; 13] = [
    "main.trace",
    "main.steps",
    "main.trace.out",
    "main.gloss",
    "main.out",
    "main.in",
    "main.err",
    "main.warn",
    "main.status",
    "main.tests.out",
    "main.allow",
    "main.args",
    "main.links",
];

/// The `main.gloss` of each case folder in `dir`, sorted; an error naming every problem: a
/// plain file among the folders, a folder without `main.gloss` and `main.out` (`main.err`
/// when `main.status` is 3, and then no run file), a `main.*` file that is not part of a case,
/// or `main.files` that is not a folder.
fn multi_sweep(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut mains = Vec::new();
    let mut problems = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let case = entry.map_err(|e| e.to_string())?.path();
        if !case.is_dir() {
            problems.push(format!("{} is not a case folder", case.display()));
            continue;
        }
        // A case that does not build (status 3) has its compile messages in `main.err` and
        // nothing a run would use; any other case has the run's output in `main.out`.
        let main = case.join("main.gloss");
        let builds = !main.is_file() || case_status(&main) != 3;
        let (needed, ignored): (&[&str], &[&str]) = if builds {
            (&["main.gloss", "main.out"], &[])
        } else {
            (
                &["main.gloss", "main.err"],
                &[
                    "main.out",
                    "main.in",
                    "main.args",
                    "main.warn",
                    "main.allow",
                    "main.tests.out",
                    "main.trace",
                    "main.trace.out",
                    "main.files",
                ],
            )
        };
        for name in needed {
            if !case.join(name).is_file() {
                problems.push(format!("{} has no {name}", case.display()));
            }
        }
        for name in ignored {
            if case.join(name).exists() {
                let at = case.join(name);
                problems.push(format!("{} is ignored by a case with status 3", at.display()));
            }
        }
        for item in std::fs::read_dir(&case).map_err(|e| e.to_string())? {
            let path = item.map_err(|e| e.to_string())?.path();
            let name = path.file_name().unwrap().to_str().unwrap().to_string();
            let known = if name == "main.files" {
                path.is_dir()
            } else {
                !name.starts_with("main.")
                    || (CASE_FILES.contains(&name.as_str()) && path.is_file())
                    || (name.ends_with(".svg") && path.is_file())
            };
            if !known {
                problems.push(format!("{} is not part of a case", path.display()));
            }
        }
        mains.push(main);
    }
    mains.sort();
    if problems.is_empty() {
        Ok(mains)
    } else {
        Err(problems.join("; "))
    }
}

/// The cases among `mains` that hold a `main.trace`; one without its `main.trace.out` (or the
/// reverse) is an error naming it.
fn multi_trace_cases(mains: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for main in mains {
        let (trace, narrated) = (
            main.with_extension("trace").is_file(),
            main.with_extension("trace.out").is_file(),
        );
        if trace != narrated {
            return Err(format!("{main:?} needs main.trace and main.trace.out together"));
        }
        if trace {
            found.push(main.clone());
        }
    }
    Ok(found)
}

/// The run's exit status a case expects: `main.status`, else 0.
fn case_status(case: &Path) -> i32 {
    let text = std::fs::read_to_string(case.with_extension("status")).unwrap_or_default();
    text.trim().parse().unwrap_or(0)
}

/// The exit status `gloss test` gives for its output: 1 when a test failed, else 0.
fn tests_status(out: &[u8]) -> i32 {
    i32::from(!String::from_utf8_lossy(out).ends_with(", 0 failed\n"))
}

/// The copy of a case's folder that a case with links is loaded from, and the folder beside it
/// that holds the files the links point to. Both are removed when it is dropped, on every path.
struct LinkedCopy {
    copy: PathBuf,
    outside: PathBuf,
}

impl LinkedCopy {
    fn path(&self) -> &Path {
        &self.copy
    }
}

impl Drop for LinkedCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.copy);
        let _ = std::fs::remove_dir_all(&self.outside);
    }
}

/// True, with the reason printed, for a case that needs links on a host that has none: the
/// caller skips it.
fn skipped_without_links(case: &Path) -> bool {
    let needs = !case_lines(case, "links").is_empty() && case_status(case) == 3;
    let skip = needs && cfg!(not(unix));
    if skip {
        eprintln!("skipped {case:?}: it needs symbolic links, made on unix only");
    }
    skip
}

/// The folder a case that does not build (status 3) is loaded from. Loading follows links, so
/// a case with a `main.links` is loaded from a copy of its folder with the links made in it
/// (unix only). A target written `{outside}` is a file made in a second temporary folder,
/// outside the case and the copy, so no host file is needed. Any other case is loaded from its
/// own folder.
fn linked_copy(case: &Path) -> Option<LinkedCopy> {
    let links = case_lines(case, "links");
    if links.is_empty() || case_status(case) != 3 {
        return None;
    }
    let name = case.parent().unwrap().file_name().unwrap().to_str().unwrap();
    let tag = format!("{}-{name}", std::process::id());
    let temp = std::env::temp_dir();
    let (copy, outside) = (
        temp.join(format!("gloss-links-{tag}")),
        temp.join(format!("gloss-links-outside-{tag}")),
    );
    let _ = std::fs::remove_dir_all(&copy);
    let _ = std::fs::remove_dir_all(&outside);
    let made = LinkedCopy { copy, outside };
    for (path, bytes) in read_tree(case.parent().unwrap()) {
        let to = made.copy.join(&path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
    std::fs::create_dir_all(&made.outside).unwrap();
    let target = made.outside.join("target.gloss");
    std::fs::write(&target, "feature f\n  show 1\n").unwrap();
    for link in links {
        let (from, to) = link.split_once(" -> ").expect("a `link -> target` line");
        let to = to.replace("{outside}", target.to_str().unwrap());
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, made.copy.join(from)).unwrap();
    }
    Some(made)
}

/// The `.svg` files in a case's folder at any depth, as paths relative to it written with `/`,
/// sorted; the folder `main.files` is seed data for the run, not a chart folder.
fn case_svgs(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("the folder lists") {
            let path = entry.unwrap().path();
            let rel = path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/");
            if path.is_dir() {
                if rel != "main.files" {
                    walk(root, &path, out);
                }
            } else if rel.ends_with(".svg") {
                out.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}
