//! `unsafe` and C-ABI declarations exist only in `src/step/term/signals.rs` (P25).

use std::fs;
use std::path::{Path, PathBuf};

const SIGNALS: &str = "src/step/term/signals.rs";
const MOD: &str = "src/step/term/mod.rs";
const IN_SIGNALS: [&str; 6] = [
    "unsafe {",
    "unsafe fn",
    "unsafe impl",
    "unsafe trait",
    "unsafe extern",
    "extern \"C\"",
];
const ALLOW: &str = "allow(unsafe_code)";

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

/// The offences under `root`, as `FILE: TOKEN`.
fn offences(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    for dir in ["src", "tests"] {
        if root.join(dir).is_dir() {
            rust_files(&root.join(dir), &mut files);
        }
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
        for token in IN_SIGNALS {
            if rel != SIGNALS && text.contains(token) {
                found.push(format!("{rel}: {token}"));
            }
        }
        if rel != MOD && text.contains(ALLOW) {
            found.push(format!("{rel}: {ALLOW}"));
        }
    }
    found
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn unsafe_exists_only_in_the_signals_module() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert_eq!(offences(root), Vec::<String>::new());
    for file in ["src/lib.rs", "src/main.rs"] {
        let text = fs::read_to_string(root.join(file)).unwrap();
        assert!(
            text.contains("#![deny(unsafe_code)]"),
            "{file} lacks the deny"
        );
    }
}

#[test]
fn the_walk_rejects_a_stray_unsafe() {
    let dir = std::env::temp_dir().join(format!("gloss-no-unsafe-{}", std::process::id()));
    let scratch = Scratch(dir.clone());
    fs::create_dir_all(dir.join("src/step/term")).unwrap();
    fs::create_dir_all(dir.join("tests")).unwrap();
    fs::write(dir.join("src/ok.rs"), "fn f() {}\n").unwrap();
    assert!(offences(&dir).is_empty());
    fs::write(
        dir.join("src/step/term/signals.rs"),
        "unsafe { }\nextern \"C\" fn g() {}\n",
    )
    .unwrap();
    fs::write(dir.join(MOD), "#[allow(unsafe_code)]\nmod signals;\n").unwrap();
    assert!(offences(&dir).is_empty(), "the one module may hold them");
    fs::write(dir.join("src/bad.rs"), "fn f() { unsafe { } }\n").unwrap();
    fs::write(dir.join("tests/ffi.rs"), "extern \"C\" { }\n").unwrap();
    fs::write(dir.join("tests/lint.rs"), "#![allow(unsafe_code)]\n").unwrap();
    assert_eq!(
        offences(&dir).len(),
        3,
        "unsafe block, extern C and a stray allow"
    );
    drop(scratch);
}
