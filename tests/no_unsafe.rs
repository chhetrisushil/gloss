//! `unsafe` and C-ABI declarations exist only in `src/step/term/signals.rs` (P25).

use std::fs;
use std::path::{Path, PathBuf};

const SIGNALS: &str = "src/step/term/signals.rs";
const MOD: &str = "src/step/term/mod.rs";
/// `(name, first word, what follows it after any whitespace, newlines included)`.
const IN_SIGNALS: [(&str, &str, &str); 7] = [
    ("unsafe {", "unsafe", "{"),
    ("unsafe fn", "unsafe", "fn"),
    ("unsafe impl", "unsafe", "impl"),
    ("unsafe trait", "unsafe", "trait"),
    ("unsafe extern", "unsafe", "extern"),
    ("unsafe(", "unsafe", "("),
    ("extern \"C\"", "extern", "\"C\""),
];
const DENY: &str = "#![deny(unsafe_code)]";
const ALLOW: &str = "#[allow(unsafe_code)]";
/// The lint's name may appear only in the deny lines of the two roots and in
/// the one `allow` above `mod signals;`, each alone on its line.
const LINT: &str = "unsafe_code";

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Whether `first` is followed, after optional whitespace, by `then`.
fn mentions(text: &str, first: &str, then: &str) -> bool {
    let mut rest = text;
    while let Some(i) = rest.find(first) {
        rest = &rest[i + first.len()..];
        if rest.trim_start().starts_with(then) {
            return true;
        }
    }
    false
}

/// The offences under `root`, as `FILE: WHAT`. Everything Cargo may compile is walked: the
/// library and binary, the tests, benches and examples, and the build script.
fn offences(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    for dir in ["src", "tests", "benches", "examples"] {
        if root.join(dir).is_dir() {
            rust_files(&root.join(dir), &mut files);
        }
    }
    if root.join("build.rs").is_file() {
        files.push(root.join("build.rs"));
    }
    let mut found = Vec::new();
    for file in files {
        let rel = file
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if rel == "tests/no_unsafe.rs" {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap();
        for (name, first, then) in IN_SIGNALS {
            if rel != SIGNALS && mentions(&text, first, then) {
                found.push(format!("{rel}: {name}"));
            }
        }
        let root_file = rel == "src/lib.rs" || rel == "src/main.rs";
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        if root_file && !lines.contains(&DENY) {
            found.push(format!("{rel}: no `{DENY}` line"));
        }
        let mut allowed = false;
        for (i, line) in lines.iter().enumerate() {
            let permitted = (root_file && *line == DENY)
                || (rel == MOD
                    && !allowed
                    && *line == ALLOW
                    && lines.get(i + 1) == Some(&"mod signals;"));
            if permitted {
                allowed |= *line == ALLOW;
            } else if line.contains(LINT) {
                found.push(format!("{rel}: {LINT} in `{line}`"));
            }
        }
    }
    found
}

struct Scratch(PathBuf);

impl Scratch {
    /// A fresh directory holding these files.
    fn with(name: &str, files: &[(&str, &str)]) -> Scratch {
        let dir =
            std::env::temp_dir().join(format!("gloss-no-unsafe-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (path, text) in files {
            fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
            fs::write(dir.join(path), text).unwrap();
        }
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn unsafe_exists_only_in_the_signals_module() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert_eq!(offences(root), Vec::<String>::new());
}

const ROOTS: [(&str, &str); 2] = [
    ("src/lib.rs", "#![deny(unsafe_code)]\n"),
    ("src/main.rs", "#![deny(unsafe_code)]\n"),
];
const GOOD_MOD: (&str, &str) = (MOD, "#[allow(unsafe_code)]\nmod signals;\n");

#[test]
fn the_walk_accepts_the_one_allowed_shape() {
    let mut files = ROOTS.to_vec();
    files.push(GOOD_MOD);
    files.push((SIGNALS, "unsafe { }\nextern \"C\" fn g() {}\n"));
    files.push(("src/ok.rs", "fn f() {}\n"));
    let s = Scratch::with("ok", &files);
    assert_eq!(offences(&s.0), Vec::<String>::new());
}

#[test]
fn the_walk_rejects_each_way_round_the_guard() {
    // Each case names the offence it must be rejected for (FILE: WHAT, a prefix).
    let cases: [(&str, (&str, &str), &str); 17] = [
        (
            "nospace",
            ("tests/n.rs", "fn f() { unsafe{ } }\n"),
            "tests/n.rs: unsafe {",
        ),
        (
            "newline",
            ("tests/nl.rs", "fn f() { unsafe\n{ } }\n"),
            "tests/nl.rs: unsafe {",
        ),
        (
            "fn_newline",
            ("src/nf.rs", "unsafe\nfn f() {}\n"),
            "src/nf.rs: unsafe fn",
        ),
        (
            "extern_newline",
            ("tests/ne.rs", "extern\n\"C\" { }\n"),
            "tests/ne.rs: extern \"C\"",
        ),
        (
            "build",
            ("build.rs", "fn main() { unsafe { } }\n"),
            "build.rs: unsafe {",
        ),
        (
            "bench",
            ("benches/b.rs", "fn f() { unsafe { } }\n"),
            "benches/b.rs: unsafe {",
        ),
        (
            "block",
            ("src/bad.rs", "fn f() { unsafe { } }\n"),
            "src/bad.rs: unsafe {",
        ),
        (
            "extern",
            ("tests/ffi.rs", "extern \"C\" { }\n"),
            "tests/ffi.rs: extern \"C\"",
        ),
        (
            "attr",
            ("tests/a.rs", "#[unsafe(no_mangle)]\npub fn malloc() {}\n"),
            "tests/a.rs: unsafe(",
        ),
        (
            "allow",
            ("tests/b.rs", "#![allow(unsafe_code)]\n"),
            "tests/b.rs: unsafe_code in `#![allow(unsafe_code)]`",
        ),
        (
            "allows",
            ("tests/c.rs", "#![allow(dead_code, unsafe_code)]\n"),
            "tests/c.rs: unsafe_code in `#![allow(dead_code, unsafe_code)]`",
        ),
        (
            "expect",
            ("tests/d.rs", "#[expect(unsafe_code)]\nfn f() {}\n"),
            "tests/d.rs: unsafe_code in `#[expect(unsafe_code)]`",
        ),
        (
            "warn",
            ("tests/e.rs", "#![warn(unsafe_code)]\n"),
            "tests/e.rs: unsafe_code in `#![warn(unsafe_code)]`",
        ),
        (
            "commented",
            ("src/lib.rs", "// #![deny(unsafe_code)]\n"),
            "src/lib.rs: no `#![deny(unsafe_code)]` line",
        ),
        (
            "nodeny",
            ("src/main.rs", "fn main() {}\n"),
            "src/main.rs: no `#![deny(unsafe_code)]` line",
        ),
        (
            "second",
            (
                MOD,
                "#[allow(unsafe_code)]\nmod signals;\n#[allow(unsafe_code)]\npub mod fake;\n",
            ),
            "src/step/term/mod.rs: unsafe_code in `#[allow(unsafe_code)]`",
        ),
        (
            "elsewhere",
            (MOD, "#[allow(unsafe_code)]\npub mod fake;\nmod signals;\n"),
            "src/step/term/mod.rs: unsafe_code in `#[allow(unsafe_code)]`",
        ),
    ];
    for (name, (path, text), rule) in cases {
        let mut files: Vec<(&str, &str)> =
            ROOTS.iter().copied().filter(|(p, _)| *p != path).collect();
        if path != MOD {
            files.push(GOOD_MOD);
        }
        files.push((path, text));
        let s = Scratch::with(name, &files);
        let found = offences(&s.0);
        assert!(
            found.iter().any(|f| f.starts_with(rule)),
            "{name}: expected `{rule}`, got {found:?}"
        );
    }
}
