//! The macOS file shims: exact instruction text per primitive and per `OpenMode` (B6 to B10, R1).

use super::encode::encode;
use super::inst::text;
use super::macos::{IMPORTS, errno, system};
use crate::ir::{OpenMode, Prim};

const U: &str = "arm64.f_s0";

fn lines(p: Prim) -> Vec<String> {
    let mut out = Vec::new();
    system(p, U, &mut out).unwrap();
    // With the helpers the shims call.
    let all = [out.clone(), super::macos_path::helpers()].concat();
    encode(&all).unwrap_or_else(|e| panic!("{p:?} must encode: {e}"));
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

/// R17: the check of the path in `from`: it goes to `x10`, `arm64.path_escapes` answers 0 or -18,
/// and a -18 jumps to the shim's `_esc` label.
fn escape_text(from: &str) -> Vec<String> {
    s(&[
        &format!("mov x10, {from}"),
        "bl arm64.path_escapes",
        &format!("cbnz x10, {U}_esc"),
    ])
}

/// The end of a shim that checks its paths: the call's result goes on to `done`; an escape
/// gives `x10` (-18) as the result.
fn escaped_tail(done: &[&str]) -> Vec<String> {
    join(&[
        s(&[&format!("b {U}_out"), &format!("{U}_esc:"), "mov x0, x10"]),
        s(&[&format!("{U}_out:")]),
        s(done),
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
        escape_text("x1"),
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
        escaped_tail(&["mov x1, x19"]),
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
        Prim::Open(OpenMode::Probe),
        Prim::Close,
        Prim::Mode,
        Prim::Sync,
        Prim::SetMode,
        Prim::Rename,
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
    // Every file call returns an `int`: one `sxtw` per call, none after `__error`.
    for p in lowered() {
        let l = lines(p);
        let calls = l
            .iter()
            .filter(|t| t.starts_with("adrp x16, got_") && !t.ends_with("__error"))
            .count();
        assert_eq!(
            l.iter().filter(|t| t.starts_with("sxtw")).count(),
            calls,
            "{p:?}"
        );
    }
}

#[test]
fn mode_gives_a_probe_descriptor_its_bits_and_otherwise_reads_st_mode() {
    assert_eq!(
        lines(Prim::Mode),
        join(&[
            s(&[
                "mov x19, x1",
                "ldr x0, [sp], #16",
                "mov x9, #0x100000000",
                "movk x9, #0x8000, lsl #16",
                "cmp x0, x9",
                &format!("b.lt {U}_stat"),
                "sub x0, x0, x9",
                &format!("b {U}_fin"),
                &format!("{U}_stat:"),
                "sub sp, sp, #0x90",
                "mov x1, sp",
            ]),
            call_text("fstat"),
            s(&["sxtw x0, w0", &format!("cbz x0, {U}_ok")]),
            errno_text(),
            s(&[
                &format!("b {U}_end"),
                &format!("{U}_ok:"),
                "ldrh w0, [sp, #4]",
                "mov x9, #0x1ff",
                "and x0, x0, x9",
                &format!("{U}_end:"),
                "add sp, sp, #0x90",
                &format!("{U}_fin:"),
                "mov x1, x19",
            ]),
        ])
    );
}

#[test]
fn sync_is_full_fsync_then_fsync_when_that_fails() {
    assert_eq!(
        lines(Prim::Sync),
        join(&[
            // The descriptor stays on the stack, so the fallback can reload it.
            s(&["mov x19, x1", "ldr x0, [sp]", "mov x1, #0x33"]),
            call_text("fcntl"),
            s(&[
                "sxtw x0, w0",
                "cmn x0, #0x1",
                &format!("b.ne {U}_synced"),
                "ldr x0, [sp]",
            ]),
            call_text("fsync"),
            s(&["sxtw x0, w0"]),
            errno_text(),
            s(&[&format!("{U}_synced:"), "add sp, sp, #0x10", "mov x1, x19"]),
        ])
    );
}

#[test]
fn set_mode_is_fchmod_of_fd_and_permissions() {
    assert_eq!(
        lines(Prim::SetMode),
        join(&[
            s(&["mov x19, x1", "ldr x1, [sp], #16", "ldr x0, [sp], #16"]),
            call_text("fchmod"),
            s(&["sxtw x0, w0"]),
            errno_text(),
            s(&["mov x1, x19"]),
        ])
    );
}

#[test]
fn rename_is_renameat_with_the_folder_mapped_for_both_sides() {
    assert_eq!(
        lines(Prim::Rename),
        join(&[
            s(&[
                "mov x19, x1",
                "ldr x3, [sp], #16",
                "ldr x1, [sp], #16",
                "ldr x0, [sp], #16",
            ]),
            cwd_text("cwd"),
            escape_text("x1"),
            escape_text("x3"),
            s(&["mov x2, x0"]),
            call_text("renameat"),
            s(&["sxtw x0, w0"]),
            errno_text(),
            escaped_tail(&["mov x1, x19"]),
        ])
    );
}

#[test]
fn open_probe_is_fstatat_with_no_follow_any_and_gives_probe_fd_plus_the_mode() {
    assert_eq!(
        lines(Prim::Open(OpenMode::Probe)),
        join(&[
            s(&["mov x19, x1", "ldr x1, [sp], #16", "ldr x0, [sp], #16"]),
            cwd_text("cwd"),
            escape_text("x1"),
            s(&["sub sp, sp, #0x90", "mov x2, sp", "mov x3, #0x800"]),
            call_text("fstatat"),
            s(&["sxtw x0, w0", &format!("cbz x0, {U}_ok")]),
            errno_text(),
            s(&[
                &format!("b {U}_fin"),
                &format!("{U}_ok:"),
                "ldrh w9, [sp, #4]",
                "lsr x10, x9, #12",
                "cmp x10, #0xa",
                &format!("b.ne {U}_notlink"),
                "mov x0, #0xffffffffffffffd8",
                &format!("b {U}_fin"),
                &format!("{U}_notlink:"),
                "mov x10, #0x1ff",
                "and x9, x9, x10",
                "mov x10, #0x100000000",
                "movk x10, #0x8000, lsl #16",
                "add x0, x9, x10",
                &format!("{U}_fin:"),
                "add sp, sp, #0x90",
            ]),
            escaped_tail(&["mov x1, x19"]),
        ])
    );
}

#[test]
fn close_of_a_probe_descriptor_makes_no_call() {
    assert_eq!(
        lines(Prim::Close),
        join(&[
            s(&[
                "mov x19, x1",
                "ldr x0, [sp], #16",
                "mov x9, #0x100000000",
                "movk x9, #0x8000, lsl #16",
                "cmp x0, x9",
                &format!("b.lt {U}_real"),
                "mov x0, #0x0",
                &format!("b {U}_fin"),
                &format!("{U}_real:"),
            ]),
            call_text("close"),
            s(&["sxtw x0, w0"]),
            errno_text(),
            s(&[&format!("{U}_fin:"), "mov x1, x19"]),
        ])
    );
}
