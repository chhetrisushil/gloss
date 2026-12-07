//! The macOS process shims: exact text for `Fork`, `Wait` and `DefaultChildSignal` (B10, R5), and
//! the `Wait` status decode run on real statuses by a small model of the instructions it uses.

use super::encode::encode;
use super::inst::{A, Cc, R, text};
use super::macos::{errno, system};
use crate::ir::Prim;

const U: &str = "arm64.f_s0";

fn build(p: Prim) -> Vec<A> {
    let mut out = Vec::new();
    system(p, U, &mut out).unwrap();
    encode(&out).unwrap_or_else(|e| panic!("{p:?} must encode: {e}"));
    out
}

fn lines(p: Prim) -> Vec<String> {
    build(p).iter().map(text).collect()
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
fn wait_is_waitpid_with_a_zeroed_status_block_and_a_decode() {
    assert_eq!(
        lines(Prim::Wait),
        [
            s(&[
                "mov x19, x1",
                "ldr x0, [sp], #16",
                "sub sp, sp, #0x10",
                "str xzr, [sp]",
                "str xzr, [sp, #8]",
                "mov x1, sp",
                "mov x2, #0x0",
            ]),
            call_text("waitpid"),
            s(&["sxtw x0, w0", "cmn x0, #0x1", &format!("b.ne {U}_decode"),]),
            errno_text(),
            s(&[
                &format!("b {U}_fin"),
                &format!("{U}_decode:"),
                "ldr w9, [sp]",
                "mov x10, #0x7f",
                "and x11, x9, x10",
                &format!("cbnz x11, {U}_signal"),
                "lsr x0, x9, #8",
                "mov x10, #0xff",
                "and x0, x0, x10",
                &format!("b {U}_fin"),
                &format!("{U}_signal:"),
                "cmp x11, #0xa",
                &format!("b.ne {U}_s12"),
                "mov x11, #0x7",
                &format!("b {U}_mapped"),
                &format!("{U}_s12:"),
                "cmp x11, #0xc",
                &format!("b.ne {U}_s30"),
                "mov x11, #0x1f",
                &format!("b {U}_mapped"),
                &format!("{U}_s30:"),
                "cmp x11, #0x1e",
                &format!("b.ne {U}_s31"),
                "mov x11, #0xa",
                &format!("b {U}_mapped"),
                &format!("{U}_s31:"),
                "cmp x11, #0x1f",
                &format!("b.ne {U}_mapped"),
                "mov x11, #0xc",
                &format!("{U}_mapped:"),
                "add x0, x11, #0x100",
                &format!("{U}_fin:"),
                "add sp, sp, #0x10",
                "mov x1, x19",
            ]),
        ]
        .concat()
    );
}

fn at_label(code: &[A], l: &str) -> usize {
    code.iter()
        .position(|a| *a == A::Label(l.to_string()))
        .unwrap_or_else(|| panic!("no label {l}"))
}

/// Runs the decode of `Wait` (from `{U}_decode:` to `{U}_fin:`) on `status`.
fn decode(status: u32) -> u64 {
    let code = build(Prim::Wait);
    let (start, end) = (
        at_label(&code, &format!("{U}_decode")),
        at_label(&code, &format!("{U}_fin")),
    );
    let mut regs = [0u64; 32];
    let mut z = false;
    let mut pc = start;
    let reg = |r: &R| match r {
        R::X(n) => *n as usize,
        other => panic!("unmodelled register {other:?}"),
    };
    while pc < end {
        let mut next = pc + 1;
        match &code[pc] {
            A::Label(_) => {}
            A::LdrW(d, R::Sp, 0) => regs[reg(d)] = u64::from(status),
            A::MovZ(d, v, 0) => regs[reg(d)] = u64::from(*v),
            A::And(d, a, b) => regs[reg(d)] = regs[reg(a)] & regs[reg(b)],
            A::Lsr(d, a, n) => regs[reg(d)] = regs[reg(a)] >> n,
            A::AddI(d, a, v) => regs[reg(d)] = regs[reg(a)] + u64::from(*v),
            A::CmpI(a, v) => z = regs[reg(a)] == u64::from(*v),
            A::Bcc(cc, l) => {
                assert_eq!(*cc, Cc::Ne);
                if !z {
                    next = at_label(&code, l);
                }
            }
            A::Cbnz(a, l) => {
                if regs[reg(a)] != 0 {
                    next = at_label(&code, l);
                }
            }
            A::B(l) => next = at_label(&code, l),
            other => panic!("unmodelled {}", text(other)),
        }
        pc = next;
    }
    regs[0]
}

#[test]
fn wait_decodes_exits_and_maps_macos_signals_to_linuxs() {
    // Exit 7 is 0x700; SIGKILL 9 passes through; SIGBUS 10 is 7; SIGSYS 12 is 31; SIGUSR1 30
    // is 10; SIGUSR2 31 is 12 (R5).
    for (status, want) in [
        (0x700, 7),
        (0x0, 0),
        (0xff00, 255),
        (0x9, 256 + 9),
        (0xa, 256 + 7),
        (0xc, 256 + 31),
        (0x1e, 256 + 10),
        (0x1f, 256 + 12),
        // A core dump flag (0x80) leaves the signal in the low 7 bits.
        (0x8b, 256 + 11),
    ] {
        assert_eq!(decode(status), want, "status {status:#x}");
    }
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
