// Shared by tests/multi_cases.rs and src/irsim/multi_cases.rs through `include!`, so both read
// the multi-file cases the same way. Needs `std::path::{Path, PathBuf}` in scope, and
// tests/run_sweep.inc for the case-reading helpers (`case_lines`, `read_tree`, ...).

/// Raised by every task that adds cases.
const MIN_MULTI_CASES: usize = 2;

/// The files a case folder may hold at its top level besides the program's own files.
const CASE_FILES: [&str; 9] = [
    "main.gloss",
    "main.out",
    "main.in",
    "main.err",
    "main.status",
    "main.tests.out",
    "main.allow",
    "main.args",
    "main.links",
];

/// The `main.gloss` of each case folder in `dir`, sorted; an error naming every problem: a
/// plain file among the folders, a folder without `main.gloss` or `main.out`, a `main.*` file
/// that is not part of a case, or `main.files` that is not a folder.
fn multi_sweep(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut mains = Vec::new();
    let mut problems = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let case = entry.map_err(|e| e.to_string())?.path();
        if !case.is_dir() {
            problems.push(format!("{} is not a case folder", case.display()));
            continue;
        }
        for needed in ["main.gloss", "main.out"] {
            if !case.join(needed).is_file() {
                problems.push(format!("{} has no {needed}", case.display()));
            }
        }
        for item in std::fs::read_dir(&case).map_err(|e| e.to_string())? {
            let path = item.map_err(|e| e.to_string())?.path();
            let name = path.file_name().unwrap().to_str().unwrap().to_string();
            let known = if name == "main.files" {
                path.is_dir()
            } else {
                !name.starts_with("main.") || (CASE_FILES.contains(&name.as_str()) && path.is_file())
            };
            if !known {
                problems.push(format!("{} is not part of a case", path.display()));
            }
        }
        mains.push(case.join("main.gloss"));
    }
    mains.sort();
    if problems.is_empty() { Ok(mains) } else { Err(problems.join("; ")) }
}
