//! Every golden word below is the GNU assembler's (`as` and `objdump -d` in gloss-arm64), and
//! every text is the one objdump printed for it, so these also check `inst::text`.

use super::encode::encode;
use super::inst::{A, Cc, R, text};
use crate::target::Sym;

pub(super) const X0: R = R::X(0);
pub(super) const X1: R = R::X(1);
pub(super) const X2: R = R::X(2);
pub(super) const X10: R = R::X(10);
pub(super) const X15: R = R::X(15);
pub(super) const X16: R = R::X(16);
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
fn add_and_subtract_registers() {
    check(A::Add(X0, X1, X2), "add x0, x1, x2", 0x8b020020);
    check(A::Add(X17, X16, X15), "add x17, x16, x15", 0x8b0f0211);
    check(A::Add(X0, SP, X1), "add x0, sp, x1", 0x8b2163e0);
    check(A::Add(SP, SP, X1), "add sp, sp, x1", 0x8b2163ff);
    check(A::Sub(X0, X1, X2), "sub x0, x1, x2", 0xcb020020);
    check(A::Sub(X0, SP, X2), "sub x0, sp, x2", 0xcb2263e0);
    check(A::Sub(SP, X1, X2), "sub sp, x1, x2", 0xcb22603f);
    check(A::Adds(X0, X1, X2), "adds x0, x1, x2", 0xab020020);
    check(A::Adds(X17, X16, X15), "adds x17, x16, x15", 0xab0f0211);
    check(A::Adds(X9, X10, R::X(11)), "adds x9, x10, x11", 0xab0b0149);
    check(A::Adds(X0, SP, X1), "adds x0, sp, x1", 0xab2163e0);
    check(A::Subs(X0, X1, X2), "subs x0, x1, x2", 0xeb020020);
    check(A::Subs(X9, SP, X10), "subs x9, sp, x10", 0xeb2a63e9);
}

#[test]
fn negate_compare_and_set() {
    check(A::Neg(X0, X1), "neg x0, x1", 0xcb0103e0);
    check(A::Neg(X9, X9), "neg x9, x9", 0xcb0903e9);
    check(A::Neg(X0, ZR), "neg x0, xzr", 0xcb1f03e0);
    check(A::Negs(X0, X1), "negs x0, x1", 0xeb0103e0);
    check(A::Negs(X17, X29), "negs x17, x29", 0xeb1d03f1);
    check(A::Negs(X9, X10), "negs x9, x10", 0xeb0a03e9);
    check(A::Negs(X0, X0), "negs x0, x0", 0xeb0003e0);
    check(A::Negs(X0, ZR), "negs x0, xzr", 0xeb1f03e0);
    check(A::Cmp(X0, X1), "cmp x0, x1", 0xeb01001f);
    check(A::Cmp(X9, X10), "cmp x9, x10", 0xeb0a013f);
    check(A::Cmp(SP, X1), "cmp sp, x1", 0xeb2163ff);
    check(A::Cmp(X0, ZR), "cmp x0, xzr", 0xeb1f001f);
    let all = [
        (Cc::Eq, "eq", 0x9a9f17e0),
        (Cc::Ne, "ne", 0x9a9f07e0),
        (Cc::Hs, "cs", 0x9a9f37e0),
        (Cc::Lo, "cc", 0x9a9f27e0),
        (Cc::Mi, "mi", 0x9a9f57e0),
        (Cc::Pl, "pl", 0x9a9f47e0),
        (Cc::Vs, "vs", 0x9a9f77e0),
        (Cc::Vc, "vc", 0x9a9f67e0),
        (Cc::Hi, "hi", 0x9a9f97e0),
        (Cc::Ls, "ls", 0x9a9f87e0),
        (Cc::Ge, "ge", 0x9a9fb7e0),
        (Cc::Lt, "lt", 0x9a9fa7e0),
        (Cc::Gt, "gt", 0x9a9fd7e0),
        (Cc::Le, "le", 0x9a9fc7e0),
    ];
    for (c, name, word) in all {
        check(A::Cset(X0, c), &format!("cset x0, {name}"), word);
    }
    check(A::Cset(X17, Cc::Lt), "cset x17, lt", 0x9a9fa7f1);
    check(A::Cset(X9, Cc::Hi), "cset x9, hi", 0x9a9f97e9);
}

#[test]
fn registers_a_register_form_cannot_name_are_refused() {
    assert!(refuses(A::Add(X0, X1, SP)).contains("sp"));
    assert!(refuses(A::Add(ZR, SP, X1)).contains("xzr"));
    assert!(refuses(A::Adds(SP, X1, X2)).contains("sp"));
    assert!(refuses(A::Subs(SP, SP, X2)).contains("sp"));
    assert!(refuses(A::Neg(SP, X1)).contains("sp"));
    assert!(refuses(A::Negs(X0, SP)).contains("sp"));
    assert!(refuses(A::Cmp(X0, SP)).contains("sp"));
    assert!(refuses(A::Cset(SP, Cc::Eq)).contains("sp"));
    assert!(refuses(A::Add(X0, X1, R::X(32))).contains("x32"));
}

#[test]
fn logic_multiply_and_divide() {
    check(A::And(X0, X1, X2), "and x0, x1, x2", 0x8a020020);
    check(A::And(X9, X10, R::X(11)), "and x9, x10, x11", 0x8a0b0149);
    check(A::And(X0, ZR, X1), "and x0, xzr, x1", 0x8a0103e0);
    check(A::Orr(X0, X1, X2), "orr x0, x1, x2", 0xaa020020);
    check(A::Orr(X9, X10, R::X(11)), "orr x9, x10, x11", 0xaa0b0149);
    check(A::Eor(X0, X1, X2), "eor x0, x1, x2", 0xca020020);
    check(A::Eor(X17, X16, X15), "eor x17, x16, x15", 0xca0f0211);
    let (x11, x12) = (R::X(11), R::X(12));
    check(A::Mul(X0, X1, X2), "mul x0, x1, x2", 0x9b027c20);
    check(A::Mul(X9, X10, x11), "mul x9, x10, x11", 0x9b0b7d49);
    check(A::Smulh(X0, X1, X2), "smulh x0, x1, x2", 0x9b427c20);
    check(A::Smulh(X9, X10, x11), "smulh x9, x10, x11", 0x9b4b7d49);
    check(A::Umulh(X0, X1, X2), "umulh x0, x1, x2", 0x9bc27c20);
    check(A::Umulh(X9, X10, x11), "umulh x9, x10, x11", 0x9bcb7d49);
    check(A::Sdiv(X0, X1, X2), "sdiv x0, x1, x2", 0x9ac20c20);
    check(A::Sdiv(X9, X10, x11), "sdiv x9, x10, x11", 0x9acb0d49);
    check(A::Udiv(X0, X1, X2), "udiv x0, x1, x2", 0x9ac20820);
    check(A::Udiv(X9, X10, x11), "udiv x9, x10, x11", 0x9acb0949);
    check(
        A::Msub(X0, X1, X2, R::X(3)),
        "msub x0, x1, x2, x3",
        0x9b028c20,
    );
    check(
        A::Msub(X9, X10, x11, x12),
        "msub x9, x10, x11, x12",
        0x9b0bb149,
    );
}

#[test]
fn shifts_by_an_immediate() {
    check(A::Lsl(X0, X1, 3), "lsl x0, x1, #3", 0xd37df020);
    check(A::Lsl(X0, X1, 63), "lsl x0, x1, #63", 0xd3410020);
    check(A::Lsl(X9, X10, 5), "lsl x9, x10, #5", 0xd37be949);
    check(A::Lsl(X30, X29, 1), "lsl x30, x29, #1", 0xd37ffbbe);
    check(A::Lsl(X0, X1, 0), "lsr x0, x1, #0", 0xd340fc20);
    check(A::Lsr(X0, X1, 3), "lsr x0, x1, #3", 0xd343fc20);
    check(A::Lsr(X9, X10, 63), "lsr x9, x10, #63", 0xd37ffd49);
    check(A::Lsr(X0, X1, 0), "lsr x0, x1, #0", 0xd340fc20);
    check(A::Asr(X0, X1, 1), "asr x0, x1, #1", 0x9341fc20);
    check(A::Asr(X0, X1, 63), "asr x0, x1, #63", 0x937ffc20);
    check(A::Asr(X9, X10, 0), "asr x9, x10, #0", 0x9340fd49);
}

#[test]
fn shifts_out_of_range_and_sp_in_these_forms_are_refused() {
    for n in [64, 65, 255] {
        assert!(refuses(A::Lsl(X0, X1, n)).contains("shift"), "{n}");
        assert!(refuses(A::Lsr(X0, X1, n)).contains("shift"), "{n}");
        assert!(refuses(A::Asr(X0, X1, n)).contains("shift"), "{n}");
    }
    assert!(refuses(A::And(SP, X1, X2)).contains("sp"));
    assert!(refuses(A::Orr(X0, SP, X2)).contains("sp"));
    assert!(refuses(A::Eor(X0, X1, SP)).contains("sp"));
    assert!(refuses(A::Mul(SP, X1, X2)).contains("sp"));
    assert!(refuses(A::Sdiv(X0, SP, X2)).contains("sp"));
    assert!(refuses(A::Msub(X0, X1, X2, SP)).contains("sp"));
    assert!(refuses(A::Lsl(SP, X1, 1)).contains("sp"));
    assert!(refuses(A::Asr(X0, SP, 1)).contains("sp"));
    assert!(refuses(A::Udiv(X0, X1, R::X(31))).contains("x31"));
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
fn a_writeback_that_also_transfers_its_base_is_refused() {
    assert!(refuses(A::StrPre(X1, X1, -16)).contains("base"));
    assert!(refuses(A::LdrPost(X1, X1, 16)).contains("base"));
    assert!(refuses(A::StpPre(X0, X1, X1, -16)).contains("base"));
    assert!(refuses(A::LdpPost(X1, X0, X1, 16)).contains("base"));
    assert!(encode(&[A::StpPre(X29, X30, SP, -16)]).is_ok());
    assert!(encode(&[A::StrPre(X0, X1, -16)]).is_ok());
}

#[test]
fn a_load_pair_into_one_register_twice_is_refused() {
    // the architecture leaves `ldp t, t` unpredictable, `xzr` included; a store pair may repeat
    for t in [X0, X9, ZR] {
        let m = refuses(A::LdpPost(t, t, SP, 16));
        assert!(m.contains("one register twice"), "{m}");
    }
    assert!(encode(&[A::StpPre(X0, X0, SP, -16)]).is_ok());
    assert!(encode(&[A::StpPre(ZR, ZR, SP, -16)]).is_ok());
    assert!(encode(&[A::LdpPost(X0, ZR, SP, 16)]).is_ok());
}

#[test]
fn a_low_twelve_bit_add_naming_sp_is_refused() {
    let s = Sym::Text(3);
    assert!(refuses(A::AddLo(SP, X0, s.clone())).contains("sp"));
    assert!(refuses(A::AddLo(X0, SP, s.clone())).contains("sp"));
    assert!(refuses(A::AddLo(X0, ZR, s)).contains("xzr"));
}

#[test]
fn registers_a_wide_move_cannot_name_are_refused() {
    assert!(refuses(A::MovZ(SP, 1, 0)).contains("sp"));
    assert!(refuses(A::MovN(SP, 1, 0)).contains("sp"));
    assert!(refuses(A::MovK(SP, 1, 0)).contains("sp"));
    assert!(refuses(A::MovZ(R::X(31), 1, 0)).contains("x31"));
    assert!(refuses(A::MovK(R::X(32), 1, 0)).contains("x32"));
}

#[test]
fn sign_extend_and_the_word_and_halfword_forms() {
    // Words from `as` and `objdump -d` in gloss-arm64.
    check(A::Sxtw(X0, X0), "sxtw x0, w0", 0x93407c00);
    check(A::Sxtw(X17, X9), "sxtw x17, w9", 0x93407d31);
    check(A::LdrW(X0, X9, 0), "ldr w0, [x9]", 0xb9400120);
    check(A::LdrW(X0, X9, 4), "ldr w0, [x9, #4]", 0xb9400520);
    check(A::LdrW(X17, SP, 0), "ldr w17, [sp]", 0xb94003f1);
    check(A::LdrW(X17, SP, 16380), "ldr w17, [sp, #16380]", 0xb97ffff1);
    check(A::Ldrh(X0, X9, 0), "ldrh w0, [x9]", 0x79400120);
    check(A::Ldrh(X0, X9, 4), "ldrh w0, [x9, #4]", 0x79400920);
    check(A::Ldrh(X17, SP, 0), "ldrh w17, [sp]", 0x794003f1);
    check(A::Ldrh(X17, SP, 8190), "ldrh w17, [sp, #8190]", 0x797ffff1);
    check(A::StrW(X0, X9, 0), "str w0, [x9]", 0xb9000120);
    check(A::StrW(X0, X9, 4), "str w0, [x9, #4]", 0xb9000520);
    check(A::StrW(X17, SP, 0), "str w17, [sp]", 0xb90003f1);
    check(A::StrW(X17, SP, 16380), "str w17, [sp, #16380]", 0xb93ffff1);
}

#[test]
fn a_word_or_halfword_offset_that_is_not_scaled_is_refused() {
    for o in [1, 2, 3, 6, -4, 16384, 16388] {
        assert!(refuses(A::LdrW(X0, X9, o)).contains("offset"), "{o}");
        assert!(refuses(A::StrW(X0, X9, o)).contains("offset"), "{o}");
    }
    for o in [1, 3, -2, 8192, 8194] {
        assert!(refuses(A::Ldrh(X0, X9, o)).contains("offset"), "{o}");
    }
    assert!(encode(&[A::Ldrh(X0, X9, 2)]).is_ok());
}

#[test]
fn a_refused_word_or_halfword_is_named_by_its_registers_not_printed_as_a_form() {
    for a in [A::LdrW(X0, X9, -4), A::StrW(X0, X9, 2), A::Ldrh(X0, X9, -2)] {
        let err = refuses(a.clone());
        assert!(err.ends_with("in a load or store of x0 from x9"), "{err}");
        assert!(!err.contains(&text(&a)), "{err}");
    }
}

#[test]
fn a_got_load_leaves_its_offset_zero_and_asks_for_the_scaled_low_bits() {
    let s = Sym::Import("write");
    let a = A::LdrGot(X16, s.clone());
    assert_eq!(text(&a), "ldr x16, [x16, got_write]");
    let e = encode(&[A::MovR(X0, X1), a]).unwrap();
    // `ldr x16, [x16]`
    assert_eq!(e.words[1], 0xf9400210);
    assert_eq!(
        e.refs,
        vec![super::encode::DataRef {
            at: 4,
            kind: super::encode::RefKind::Lo12Scaled8,
            sym: s
        }]
    );
    assert!(refuses(A::LdrGot(SP, Sym::Import("read"))).contains("sp"));
    assert!(refuses(A::LdrGot(ZR, Sym::Import("read"))).contains("xzr"));
}
