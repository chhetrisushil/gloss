//! The macOS file shims: exact instruction text per primitive and per `OpenMode` (B6 to B10, R1).

use super::encode::encode;
use super::inst::text;
use super::macos::{IMPORTS, errno, system};
use crate::ir::{OpenMode, Prim};

const U: &str = "arm64.f_s0";

fn lines(p: Prim) -> Vec<String> {
    let mut out = Vec::new();
    system(p, U, &mut out).unwrap();
    encode(&out).unwrap_or_else(|e| panic!("{p:?} must encode: {e}"));
    out.iter().map(text).collect()
}

fn s(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| p.to_string()).collect()
}

fn call_text(name: &str) -> Vec<String> {
    s(&[
        &format!("adrp x16, got_{name}"),
        &format!("ldr x16, [x16, got_{name}]"),
        "blr x16",
    ])
}

fn errno_text() -> Vec<String> {
    let mut out = Vec::new();
    errno(U, &mut out);
    out.iter().map(text).collect()
}

fn join(parts: &[Vec<String>]) -> Vec<String> {
    parts.concat()
}

/// B8: `ir::CWD` (-100) in `x0` becomes `AT_FDCWD` (-2); `label` is the skip label.
fn cwd_text(label: &str) -> Vec<String> {
    s(&[
        "cmn x0, #0x64",
        &format!("b.ne {U}_{label}"),
        "mov x0, #0xfffffffffffffffe",
        &format!("{U}_{label}:"),
    ])
}

fn open_with(flags: &[&str], mode: Prim) -> Vec<String> {
    let permissions = mode == Prim::Open(OpenMode::Create);
    join(&[
        s(&["mov x19, x1"]),
        if permissions {
            s(&["ldr x9, [sp], #16"])
        } else {
            vec![]
        },
        s(&["ldr x1, [sp], #16", "ldr x0, [sp], #16"]),
        cwd_text("cwd"),
        s(flags),
        if permissions {
            s(&["sub sp, sp, #0x10", "str x9, [sp]"])
        } else {
            vec![]
        },
        call_text("openat"),
        if permissions {
            s(&["add sp, sp, #0x10"])
        } else {
            vec![]
        },
        s(&["sxtw x0, w0"]),
        errno_text(),
        s(&["mov x1, x19"]),
    ])
}

#[test]
fn open_read_is_rdonly_nofollow_any_cloexec() {
    let p = Prim::Open(OpenMode::Read);
    assert_eq!(lines(p), open_with(&["mov x2, #0x21000000"], p));
}

#[test]
fn open_folder_adds_o_directory() {
    let p = Prim::Open(OpenMode::Folder);
    assert_eq!(lines(p), open_with(&["mov x2, #0x21100000"], p));
}

#[test]
fn open_create_passes_its_mode_variadically_at_sp() {
    let p = Prim::Open(OpenMode::Create);
    // O_WRONLY | O_CREAT | O_TRUNC | O_NOFOLLOW_ANY | O_CLOEXEC = 0x21000601.
    assert_eq!(
        lines(p),
        open_with(&["mov x2, #0x601", "movk x2, #0x2100, lsl #16"], p)
    );
}

/// Every file primitive lowered so far.
fn lowered() -> Vec<Prim> {
    vec![
        Prim::Open(OpenMode::Read),
        Prim::Open(OpenMode::Folder),
        Prim::Open(OpenMode::Create),
    ]
}

#[test]
fn the_file_shims_only_call_imports_and_keep_x19_for_x1() {
    for p in lowered() {
        let l = lines(p);
        for t in &l {
            if let Some(name) = t.strip_prefix("adrp x16, got_") {
                assert!(IMPORTS.contains(&name), "{p:?}: {name}");
            }
        }
        let touching: Vec<&String> = l.iter().filter(|t| t.contains("x19")).collect();
        assert_eq!(touching, ["mov x19, x1", "mov x1, x19"], "{p:?}");
    }
}

#[test]
fn only_int_returning_calls_get_sxtw() {
    // Every file call here returns an `int`, so each shim has exactly one `sxtw`.
    for p in lowered() {
        assert_eq!(lines(p).iter().filter(|t| t.starts_with("sxtw")).count(), 1);
    }
}

#[test]
fn probe_is_not_lowered_yet() {
    let mut out = Vec::new();
    assert!(system(Prim::Open(OpenMode::Probe), U, &mut out).is_err());
}
