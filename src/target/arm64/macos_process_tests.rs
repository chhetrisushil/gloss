//! The macOS process shims: exact text for `Fork` and `DefaultChildSignal` (B10).

use super::encode::encode;
use super::inst::text;
use super::macos::{errno, system};
use crate::ir::Prim;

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

#[test]
fn fork_is_fork_sxtw_and_the_errno_tail() {
    assert_eq!(
        lines(Prim::Fork),
        [
            s(&["mov x19, x1"]),
            call_text("fork"),
            s(&["sxtw x0, w0"]),
            errno_text(),
            s(&["mov x1, x19"]),
        ]
        .concat()
    );
}

#[test]
fn default_child_signal_is_signal_20_default_and_zero_or_the_errno() {
    assert_eq!(
        lines(Prim::DefaultChildSignal),
        [
            s(&["mov x19, x1", "mov x0, #0x14", "mov x1, #0x0"]),
            call_text("signal"),
            // The result is a pointer: no `sxtw`.
            s(&["cmn x0, #0x1", &format!("b.ne {U}_ok")]),
            errno_text(),
            s(&[
                &format!("b {U}_fin"),
                &format!("{U}_ok:"),
                "mov x0, #0x0",
                &format!("{U}_fin:"),
                "mov x1, x19",
            ]),
        ]
        .concat()
    );
}
