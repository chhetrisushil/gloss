//! What every golden-file harness shares: the `GLOSS_BLESS` flag and the first-difference message.
#![allow(dead_code)] // shared by several test crates, each using some of it

/// True when `GLOSS_BLESS=1`: the harness rewrites its goldens (and then fails).
pub fn blessing() -> bool {
    std::env::var_os("GLOSS_BLESS").is_some_and(|v| v == "1")
}

/// The first line where `got` and `want` differ, as a message, or `None` when they are equal.
pub fn first_difference(file: &str, got: &str, want: &str) -> Option<String> {
    if got == want {
        return None;
    }
    if got.lines().eq(want.lines()) {
        let how = if got.ends_with('\n') != want.ends_with('\n') {
            "the final newline differs"
        } else {
            "the files differ only in line endings"
        };
        return Some(format!("{file}: {how}"));
    }
    let at = got
        .lines()
        .zip(want.lines())
        .position(|(g, w)| g != w)
        .unwrap_or_else(|| got.lines().count().min(want.lines().count()));
    let line = |t: &str| t.lines().nth(at).unwrap_or("<end of file>").to_string();
    Some(format!(
        "{file}: line {} differs\n  expected: {:?}\n  got:      {:?}",
        at + 1,
        line(want),
        line(got)
    ))
}
