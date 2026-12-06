//! Every golden word below is the GNU assembler's (`as` and `objdump -d` in gloss-arm64), and
//! every text is the one objdump printed for it, so these also check `inst::text`.

use super::encode::encode;
use super::inst::{A, R, text};

pub(super) const X0: R = R::X(0);
pub(super) const X1: R = R::X(1);
pub(super) const X9: R = R::X(9);
pub(super) const X17: R = R::X(17);
pub(super) const X30: R = R::X(30);
pub(super) const SP: R = R::Sp;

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
