// The step cases, read by tests/step_cases.rs through `include!`. Needs `std::path::{Path, PathBuf}`.

/// Raised by every task that adds step cases.
const MIN_STEP_CASES: usize = 11;

/// The `.gloss` programs in `dir`, sorted; an error naming every file that is not a `.gloss`,
/// `.trace` or `.steps` of an existing `<stem>.gloss`, and every program with no `.trace` or `.steps`.
fn step_case_sweep(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut programs = Vec::new();
    let mut orphans = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let owned = path.with_extension("gloss").is_file();
        match path.extension().and_then(|x| x.to_str()) {
            Some("gloss") if path.is_file() => {
                for needed in ["trace", "steps"] {
                    if !path.with_extension(needed).is_file() {
                        orphans.push(format!("{} has no .{needed}", path.display()));
                    }
                }
                programs.push(path);
            }
            Some("trace" | "steps") if owned && path.is_file() => {}
            _ => orphans.push(path.display().to_string()),
        }
    }
    programs.sort();
    if orphans.is_empty() {
        Ok(programs)
    } else {
        Err(format!("not part of a step case: {}", orphans.join(", ")))
    }
}
