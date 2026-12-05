//! A program in several files: how names are keyed and shown.

pub mod folder;
pub mod load;
pub mod path;

/// The key of `name` in the file at `path`; `None` is the main file, whose keys are bare names.
/// `shown` reads a key's path as everything before its last `/`, so names must never contain `/`.
pub fn key(path: Option<&str>, name: &str) -> String {
    match path {
        None => name.to_string(),
        Some(path) => format!("{path}/{name}"),
    }
}

/// A key as a message shows it: `NAME` for a name in file `here` (`None` is the main file),
/// `NAME of PATH` for a name in another file. A key without `/` belongs to the main file,
/// whose own path is `main`. A key's path is everything before its last `/`; this relies on
/// names never containing `/` (paths may).
pub fn shown(key: &str, here: Option<&str>, main: &str) -> String {
    let (path, name) = match key.rsplit_once('/') {
        Some((path, name)) => (path, name),
        None => (main, key),
    };
    if path == here.unwrap_or(main) {
        name.to_string()
    } else {
        format!("{name} of {path}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_of_the_main_file_are_bare_names() {
        assert_eq!(key(None, "total"), "total");
    }

    #[test]
    fn keys_of_other_files_carry_the_path() {
        assert_eq!(key(Some("a/b.gloss"), "x"), "a/b.gloss/x");
    }

    #[test]
    fn shown_names_a_key_from_another_file() {
        assert_eq!(shown("a.gloss/x", None, "main.gloss"), "x of a.gloss");
        assert_eq!(shown("a.gloss/x", Some("a.gloss"), "main.gloss"), "x");
        assert_eq!(shown("x", Some("a.gloss"), "main.gloss"), "x of main.gloss");
        assert_eq!(shown("x", None, "main.gloss"), "x");
        assert_eq!(shown("x", Some("main.gloss"), "main.gloss"), "x");
        assert_eq!(
            shown("d/a.gloss/x", Some("a.gloss"), "main.gloss"),
            "x of d/a.gloss"
        );
        assert_eq!(shown("d/a.gloss/x", Some("d/a.gloss"), "main.gloss"), "x");
    }
}
