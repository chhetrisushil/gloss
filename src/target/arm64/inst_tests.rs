use super::inst::{A, R, scaled_byte_offset, scaled_word_offset, text};

const X0: R = R::X(0);
const X1: R = R::X(1);
const X2: R = R::X(2);
const X3: R = R::X(3);
const FP: R = R::X(29);

#[test]
fn wide_moves_print_as_objdump_prints_them() {
    assert_eq!(text(&A::MovZ(X0, 1234, 0)), "mov x0, #0x4d2");
    assert_eq!(text(&A::MovZ(X0, 0x12, 16)), "mov x0, #0x120000");
    assert_eq!(text(&A::MovZ(X0, 0, 0)), "mov x0, #0x0");
    assert_eq!(text(&A::MovZ(X0, 0, 16)), "movz x0, #0x0, lsl #16");
    assert_eq!(text(&A::MovN(X0, 5, 0)), "mov x0, #0xfffffffffffffffa");
    assert_eq!(text(&A::MovN(X0, 5, 32)), "mov x0, #0xfffffffaffffffff");
    assert_eq!(text(&A::MovN(X0, 0, 0)), "mov x0, #0xffffffffffffffff");
    assert_eq!(text(&A::MovN(X0, 0, 16)), "movn x0, #0x0, lsl #16");
    assert_eq!(text(&A::MovK(X0, 0x12, 16)), "movk x0, #0x12, lsl #16");
    assert_eq!(text(&A::MovK(X1, 7, 0)), "movk x1, #0x7");
}

#[test]
fn moves_adds_and_subtracts() {
    assert_eq!(text(&A::MovR(X0, X1)), "mov x0, x1");
    assert_eq!(text(&A::MovR(X0, R::Xzr)), "mov x0, xzr");
    assert_eq!(text(&A::MovSp(FP, R::Sp)), "mov x29, sp");
    assert_eq!(text(&A::MovSp(R::Sp, FP)), "mov sp, x29");
    assert_eq!(text(&A::AddI(X0, X1, 5)), "add x0, x1, #0x5");
    assert_eq!(text(&A::AddI(X0, X1, 4095)), "add x0, x1, #0xfff");
    assert_eq!(text(&A::AddI(R::Sp, R::Sp, 32)), "add sp, sp, #0x20");
    assert_eq!(text(&A::SubI(R::Sp, R::Sp, 32)), "sub sp, sp, #0x20");
    assert_eq!(text(&A::AddsI(X0, X1, 5)), "adds x0, x1, #0x5");
    assert_eq!(text(&A::SubsI(X0, X1, 5)), "subs x0, x1, #0x5");
    assert_eq!(text(&A::Add(X0, X1, X2)), "add x0, x1, x2");
    assert_eq!(text(&A::Sub(X0, X1, X2)), "sub x0, x1, x2");
    assert_eq!(text(&A::Adds(X0, X1, X2)), "adds x0, x1, x2");
    assert_eq!(text(&A::Subs(X0, X1, X2)), "subs x0, x1, x2");
    assert_eq!(text(&A::Neg(X0, X1)), "neg x0, x1");
    assert_eq!(text(&A::Negs(X0, X0)), "negs x0, x0");
}

#[test]
fn logic_multiply_divide_and_shifts() {
    assert_eq!(text(&A::And(X0, X1, X2)), "and x0, x1, x2");
    assert_eq!(text(&A::Orr(X0, X1, X2)), "orr x0, x1, x2");
    assert_eq!(text(&A::Eor(X0, X1, X2)), "eor x0, x1, x2");
    assert_eq!(text(&A::Mul(X0, X1, X2)), "mul x0, x1, x2");
    assert_eq!(text(&A::Smulh(X0, X1, X2)), "smulh x0, x1, x2");
    assert_eq!(text(&A::Umulh(X0, X1, X2)), "umulh x0, x1, x2");
    assert_eq!(text(&A::Sdiv(X0, X1, X2)), "sdiv x0, x1, x2");
    assert_eq!(text(&A::Udiv(X0, X1, X2)), "udiv x0, x1, x2");
    assert_eq!(text(&A::Msub(X0, X1, X2, X3)), "msub x0, x1, x2, x3");
    assert_eq!(text(&A::Lsl(X0, X1, 3)), "lsl x0, x1, #3");
    assert_eq!(text(&A::Lsr(X0, X1, 3)), "lsr x0, x1, #3");
    assert_eq!(text(&A::Asr(X0, X1, 63)), "asr x0, x1, #63");
}

#[test]
fn word_loads_and_stores_are_scaled_for_a_non_negative_multiple_of_eight() {
    for o in [0, 8, 16, 264, 32760] {
        assert!(scaled_word_offset(o), "{o}");
    }
    for o in [-8, -256, 4, 255, 12, 32768, 32761] {
        assert!(!scaled_word_offset(o), "{o}");
    }
}

#[test]
fn byte_loads_and_stores_are_scaled_for_zero_to_4095() {
    for o in [0, 1, 5, 4095] {
        assert!(scaled_byte_offset(o), "{o}");
    }
    for o in [-1, -256, 4096] {
        assert!(!scaled_byte_offset(o), "{o}");
    }
}
