//! Every golden word below is the GNU assembler's (`as` and `objdump -d` in gloss-arm64), and
//! every text is the one objdump printed for it, so these also check `inst::text`.

use super::encode::encode;
use super::inst::{A, R, text};

pub(super) const X0: R = R::X(0);
pub(super) const X1: R = R::X(1);
pub(super) const X2: R = R::X(2);
pub(super) const X9: R = R::X(9);
pub(super) const X17: R = R::X(17);
pub(super) const X29: R = R::X(29);
pub(super) const X30: R = R::X(30);
pub(super) const SP: R = R::Sp;
pub(super) const ZR: R = R::Xzr;

pub(super) fn check(a: A, expected_text: &str, word: u32) {
    assert_eq!(text(&a), expected_text);
    let e = encode(std::slice::from_ref(&a)).unwrap();
    assert_eq!(e.words, vec![word], "{expected_text}");
}

pub(super) fn refuses(a: A) -> String {
    encode(&[a]).unwrap_err()
}

#[test]
fn wide_moves() {
    check(A::MovZ(X0, 1234, 0), "mov x0, #0x4d2", 0xd2809a40);
    check(A::MovZ(X17, 0x12, 16), "mov x17, #0x120000", 0xd2a00251);
    check(A::MovZ(X0, 0, 0), "mov x0, #0x0", 0xd2800000);
    check(
        A::MovZ(R::X(5), 0, 16),
        "movz x5, #0x0, lsl #16",
        0xd2a00005,
    );
    check(
        A::MovZ(X30, 0xffff, 48),
        "mov x30, #0xffff000000000000",
        0xd2fffffe,
    );
    check(A::MovZ(X9, 1, 32), "mov x9, #0x100000000", 0xd2c00029);
    check(A::MovN(X0, 5, 0), "mov x0, #0xfffffffffffffffa", 0x928000a0);
    check(
        A::MovN(R::X(2), 0, 16),
        "movn x2, #0x0, lsl #16",
        0x92a00002,
    );
    check(
        A::MovN(X9, 0xffff, 48),
        "mov x9, #0xffffffffffff",
        0x92ffffe9,
    );
    check(A::MovN(X0, 0, 0), "mov x0, #0xffffffffffffffff", 0x92800000);
    check(A::MovK(X0, 0x12, 16), "movk x0, #0x12, lsl #16", 0xf2a00240);
    check(A::MovK(X1, 7, 0), "movk x1, #0x7", 0xf28000e1);
    check(
        A::MovK(R::X(10), 0xffff, 48),
        "movk x10, #0xffff, lsl #48",
        0xf2ffffea,
    );
    check(
        A::MovK(R::X(3), 1, 32),
        "movk x3, #0x1, lsl #32",
        0xf2c00023,
    );
}

#[test]
fn register_moves_and_moves_through_sp() {
    check(A::MovR(X0, X1), "mov x0, x1", 0xaa0103e0);
    check(A::MovR(X17, X9), "mov x17, x9", 0xaa0903f1);
    check(A::MovR(X0, ZR), "mov x0, xzr", 0xaa1f03e0);
    check(A::MovR(X30, X29), "mov x30, x29", 0xaa1d03fe);
    check(A::MovSp(X29, SP), "mov x29, sp", 0x910003fd);
    check(A::MovSp(SP, X29), "mov sp, x29", 0x910003bf);
    check(A::MovSp(X0, SP), "mov x0, sp", 0x910003e0);
    check(A::MovSp(SP, X1), "mov sp, x1", 0x9100003f);
}

#[test]
fn add_and_subtract_an_immediate() {
    check(A::AddI(X0, X1, 5), "add x0, x1, #0x5", 0x91001420);
    check(A::AddI(X2, R::X(3), 4095), "add x2, x3, #0xfff", 0x913ffc62);
    check(A::AddI(SP, SP, 32), "add sp, sp, #0x20", 0x910083ff);
    check(A::AddI(X0, SP, 0), "mov x0, sp", 0x910003e0);
    check(A::AddI(SP, X1, 0), "mov sp, x1", 0x9100003f);
    check(A::AddI(X0, SP, 16), "add x0, sp, #0x10", 0x910043e0);
    check(A::AddI(X29, SP, 0), "mov x29, sp", 0x910003fd);
    check(A::AddI(X1, X2, 0), "add x1, x2, #0x0", 0x91000041);
    check(A::SubI(SP, SP, 32), "sub sp, sp, #0x20", 0xd10083ff);
    check(A::SubI(X0, X1, 1), "sub x0, x1, #0x1", 0xd1000420);
    check(A::SubI(X0, SP, 0), "sub x0, sp, #0x0", 0xd10003e0);
    check(A::SubI(X9, X29, 4095), "sub x9, x29, #0xfff", 0xd13fffa9);
    check(A::AddsI(X0, X1, 5), "adds x0, x1, #0x5", 0xb1001420);
    check(A::AddsI(X0, SP, 5), "adds x0, sp, #0x5", 0xb10017e0);
    check(
        A::AddsI(R::X(15), R::X(16), 4095),
        "adds x15, x16, #0xfff",
        0xb13ffe0f,
    );
    check(A::SubsI(X0, X1, 5), "subs x0, x1, #0x5", 0xf1001420);
    check(
        A::SubsI(R::X(2), SP, 4095),
        "subs x2, sp, #0xfff",
        0xf13fffe2,
    );
    check(A::SubsI(X9, R::X(10), 0), "subs x9, x10, #0x0", 0xf1000149);
    check(A::CmpI(X0, 7), "cmp x0, #0x7", 0xf1001c1f);
    check(A::CmpI(SP, 4095), "cmp sp, #0xfff", 0xf13fffff);
    check(A::CmpI(X30, 0), "cmp x30, #0x0", 0xf10003df);
}

#[test]
fn immediates_out_of_range_are_refused() {
    assert!(refuses(A::AddI(X0, X1, 4096)).contains("immediate"));
    assert!(refuses(A::SubI(X0, X1, 4096)).contains("immediate"));
    assert!(refuses(A::AddsI(X0, X1, 4096)).contains("immediate"));
    assert!(refuses(A::SubsI(X0, X1, 4096)).contains("immediate"));
    assert!(refuses(A::CmpI(X0, 4096)).contains("immediate"));
    assert!(refuses(A::CmpI(X0, u16::MAX)).contains("immediate"));
}

#[test]
fn registers_a_move_or_immediate_form_cannot_name_are_refused() {
    assert!(refuses(A::MovR(SP, X1)).contains("sp"));
    assert!(refuses(A::MovR(X0, SP)).contains("sp"));
    assert!(refuses(A::MovSp(ZR, SP)).contains("xzr"));
    assert!(refuses(A::MovSp(X0, ZR)).contains("xzr"));
    assert!(refuses(A::MovR(R::X(31), X1)).contains("x31"));
    assert!(refuses(A::MovR(X0, R::X(32))).contains("x32"));
    assert!(refuses(A::AddI(ZR, X1, 1)).contains("xzr"));
    assert!(refuses(A::AddI(X0, ZR, 1)).contains("xzr"));
    assert!(refuses(A::SubI(X0, ZR, 1)).contains("xzr"));
    assert!(refuses(A::AddsI(SP, X1, 1)).contains("sp"));
    assert!(refuses(A::SubsI(SP, X1, 1)).contains("sp"));
    assert!(refuses(A::CmpI(ZR, 1)).contains("xzr"));
}

#[test]
fn a_label_defined_twice_is_refused() {
    let xs = [A::Label("a".to_string()), A::Label("a".to_string())];
    assert_eq!(encode(&xs).unwrap_err(), "label a defined twice");
}

#[test]
fn forms_that_belong_to_task_five_say_so() {
    for a in [
        A::Ldr(X0, X1, 0),
        A::Str(X0, X1, 0),
        A::B("x".to_string()),
        A::Svc,
        A::Ret,
    ] {
        assert_eq!(refuses(a), "not yet encoded");
    }
}

#[test]
fn labels_record_a_byte_offset_and_comments_encode_nothing() {
    let xs = [
        A::Comment("start".to_string()),
        A::Label("a".to_string()),
        A::MovZ(X0, 0, 0),
        A::Label("b".to_string()),
        A::MovZ(X1, 0, 0),
        A::Label("c".to_string()),
    ];
    let e = encode(&xs).unwrap();
    assert_eq!(e.words, vec![0xd2800000, 0xd2800001]);
    assert_eq!(e.labels["a"], 0);
    assert_eq!(e.labels["b"], 4);
    assert_eq!(e.labels["c"], 8);
    assert!(e.refs.is_empty());
}

#[test]
fn wide_move_shifts_out_of_range_are_refused() {
    for s in [1, 8, 15, 17, 47, 49, 64] {
        assert!(refuses(A::MovZ(X0, 1, s)).contains("shift"), "{s}");
    }
    assert!(refuses(A::MovN(X0, 1, 8)).contains("shift"));
    assert!(refuses(A::MovK(X0, 1, 64)).contains("shift"));
}

#[test]
fn registers_a_wide_move_cannot_name_are_refused() {
    assert!(refuses(A::MovZ(SP, 1, 0)).contains("sp"));
    assert!(refuses(A::MovN(SP, 1, 0)).contains("sp"));
    assert!(refuses(A::MovK(SP, 1, 0)).contains("sp"));
    assert!(refuses(A::MovZ(R::X(31), 1, 0)).contains("x31"));
    assert!(refuses(A::MovK(R::X(32), 1, 0)).contains("x32"));
}
