// The explain cases, read by tests/explain_cases.rs through `include!`. Needs
// `std::path::{Path, PathBuf}` in scope.

/// Raised by every change that adds cases.
const MIN_EXPLAIN_CASES: usize = 17;

/// The cases with an `.arm64-linux.explain` golden; raised by every change that adds one.
const MIN_ARM64_EXPLAIN: usize = 4;

/// The cases with an `.arm64-macos.explain` golden; raised by every change that adds one.
const MIN_MACOS_EXPLAIN: usize = 4;

/// The program `<stem>.gloss` that the golden `<stem>.arm64-linux.explain` (or
/// `.arm64-macos.explain`) belongs to.
fn arm64_program(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let stem = name
        .strip_suffix(".arm64-linux.explain")
        .or_else(|| name.strip_suffix(".arm64-macos.explain"))?;
    Some(path.with_file_name(format!("{stem}.gloss")))
}

/// The `.gloss` programs in `dir`, sorted; an error naming every file that is not part of a
/// case: an extension other than gloss, out, `.arm64-linux.explain` and `.arm64-macos.explain`, no `<stem>.gloss`, or a
/// folder. A `.gloss` with no `.out` is also an error, naming the program, unless `bless` is
/// set (the run then creates it). Dotfiles such as `.DS_Store` are ignored.
fn explain_sweep(dir: &Path, bless: bool) -> Result<Vec<PathBuf>, String> {
    let mut programs = Vec::new();
    let mut orphans = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b".")) {
            continue;
        }
        let owned = path.with_extension("gloss").is_file();
        match path.extension().and_then(|x| x.to_str()) {
            Some("gloss") if path.is_file() => {
                if !bless && !path.with_extension("out").is_file() {
                    orphans.push(format!("{} has no .out", path.display()));
                }
                programs.push(path);
            }
            Some("out") if owned && path.is_file() => {}
            Some("explain")
                if path.is_file() && arm64_program(&path).is_some_and(|p| p.is_file()) => {}
            _ => orphans.push(path.display().to_string()),
        }
    }
    programs.sort();
    if orphans.is_empty() {
        Ok(programs)
    } else {
        Err(format!("not part of an explain case: {}", orphans.join(", ")))
    }
}
