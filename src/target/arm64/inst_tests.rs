use super::inst::{A, Cc, R, scaled_byte_offset, scaled_word_offset, text};
use crate::target::Sym;

const X0: R = R::X(0);
const X1: R = R::X(1);
const X2: R = R::X(2);
const X3: R = R::X(3);
const FP: R = R::X(29);
const LR: R = R::X(30);

fn l(s: &str) -> String {
    s.to_string()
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
fn objdump_spells_lsl_zero_as_lsr_and_add_zero_of_sp_as_mov() {
    // GNU as and objdump in gloss-arm64: d340fc20 `lsr x0, x1, #0`, 910003e0 `mov x0, sp`,
    // 9100003f `mov sp, x1`, 91000041 `add x1, x2, #0x0`, d10003e0 `sub x0, sp, #0x0`.
    assert_eq!(text(&A::Lsl(X0, X1, 0)), "lsr x0, x1, #0");
    assert_eq!(text(&A::Lsl(X0, X1, 3)), "lsl x0, x1, #3");
    assert_eq!(text(&A::AddI(X0, R::Sp, 0)), "mov x0, sp");
    assert_eq!(text(&A::AddI(R::Sp, X1, 0)), "mov sp, x1");
    assert_eq!(text(&A::AddI(FP, R::Sp, 0)), "mov x29, sp");
    assert_eq!(text(&A::AddI(X1, X2, 0)), "add x1, x2, #0x0");
    assert_eq!(text(&A::AddI(X0, R::Sp, 16)), "add x0, sp, #0x10");
    assert_eq!(text(&A::SubI(X0, R::Sp, 0)), "sub x0, sp, #0x0");
}

#[test]
fn compares_and_condition_codes() {
    assert_eq!(text(&A::Cmp(X0, X1)), "cmp x0, x1");
    assert_eq!(text(&A::CmpI(X0, 7)), "cmp x0, #0x7");
    assert_eq!(text(&A::CmpI(X0, 4095)), "cmp x0, #0xfff");
    let all = [
        (Cc::Eq, "eq"),
        (Cc::Ne, "ne"),
        (Cc::Hs, "cs"),
        (Cc::Lo, "cc"),
        (Cc::Mi, "mi"),
        (Cc::Pl, "pl"),
        (Cc::Vs, "vs"),
        (Cc::Vc, "vc"),
        (Cc::Hi, "hi"),
        (Cc::Ls, "ls"),
        (Cc::Ge, "ge"),
        (Cc::Lt, "lt"),
        (Cc::Gt, "gt"),
        (Cc::Le, "le"),
    ];
    for (c, name) in all {
        assert_eq!(text(&A::Cset(X0, c)), format!("cset x0, {name}"));
        assert_eq!(text(&A::Bcc(c, l(".L3"))), format!("b.{name} .L3"));
    }
}

#[test]
fn loads_and_stores_pick_ldr_or_ldur_by_offset() {
    assert_eq!(text(&A::Ldr(X0, FP, 0)), "ldr x0, [x29]");
    assert_eq!(text(&A::Ldr(X0, FP, 8)), "ldr x0, [x29, #8]");
    assert_eq!(text(&A::Ldr(X0, FP, 32760)), "ldr x0, [x29, #32760]");
    assert_eq!(text(&A::Ldr(X0, R::Sp, 16)), "ldr x0, [sp, #16]");
    assert_eq!(text(&A::Ldr(X0, FP, -8)), "ldur x0, [x29, #-8]");
    assert_eq!(text(&A::Ldr(X0, FP, 4)), "ldur x0, [x29, #4]");
    assert_eq!(text(&A::Ldr(X0, FP, -256)), "ldur x0, [x29, #-256]");
    assert_eq!(text(&A::Str(X0, FP, 8)), "str x0, [x29, #8]");
    assert_eq!(text(&A::Str(X0, FP, -8)), "stur x0, [x29, #-8]");
    assert_eq!(text(&A::Str(R::Xzr, FP, -16)), "stur xzr, [x29, #-16]");
    assert_eq!(text(&A::Str(R::Xzr, FP, 16)), "str xzr, [x29, #16]");
}

#[test]
fn byte_loads_and_stores_name_the_word_register() {
    assert_eq!(text(&A::Ldrb(X0, X1, 0)), "ldrb w0, [x1]");
    assert_eq!(text(&A::Ldrb(X0, X1, 5)), "ldrb w0, [x1, #5]");
    assert_eq!(text(&A::Ldrb(X0, X1, -1)), "ldurb w0, [x1, #-1]");
    assert_eq!(text(&A::Strb(X0, X1, 5)), "strb w0, [x1, #5]");
    assert_eq!(text(&A::Strb(X0, X1, -1)), "sturb w0, [x1, #-1]");
    assert_eq!(text(&A::Strb(R::Xzr, X1, 0)), "strb wzr, [x1]");
}

#[test]
fn the_macos_forms_print_as_objdump_does() {
    assert_eq!(text(&A::Sxtw(X0, X1)), "sxtw x0, w1");
    assert_eq!(text(&A::LdrW(X0, X1, 0)), "ldr w0, [x1]");
    assert_eq!(text(&A::Ldrh(X0, X1, 6)), "ldrh w0, [x1, #6]");
    assert_eq!(text(&A::StrW(X0, R::Sp, 8)), "str w0, [sp, #8]");
    assert_eq!(
        text(&A::LdrGot(R::X(16), Sym::Import("write"))),
        "ldr x16, [x16, got_write]"
    );
}

#[test]
fn the_frame_record_and_stack_forms() {
    assert_eq!(text(&A::StrPre(X0, R::Sp, -16)), "str x0, [sp, #-16]!");
    assert_eq!(text(&A::LdrPost(X0, R::Sp, 16)), "ldr x0, [sp], #16");
    assert_eq!(
        text(&A::StpPre(FP, LR, R::Sp, -16)),
        "stp x29, x30, [sp, #-16]!"
    );
    assert_eq!(
        text(&A::LdpPost(FP, LR, R::Sp, 16)),
        "ldp x29, x30, [sp], #16"
    );
}

#[test]
fn data_addresses_and_branches_are_symbolic() {
    assert_eq!(text(&A::Adrp(X0, Sym::Text(3))), "adrp x0, text_3");
    assert_eq!(
        text(&A::AddLo(X0, X0, Sym::Text(3))),
        "add x0, x0, :lo12:text_3"
    );
    assert_eq!(text(&A::Adrp(X0, Sym::Desc(2))), "adrp x0, desc_2");
    assert_eq!(text(&A::B(l(".L3"))), "b .L3");
    assert_eq!(text(&A::Bl(l("main"))), "bl main");
    assert_eq!(text(&A::Bcc(Cc::Vs, l(".L3"))), "b.vs .L3");
    assert_eq!(text(&A::Cbz(X0, l(".L3"))), "cbz x0, .L3");
    assert_eq!(text(&A::Cbnz(X0, l(".L3"))), "cbnz x0, .L3");
    assert_eq!(text(&A::Blr(R::X(16))), "blr x16");
}

#[test]
fn forms_objdump_prints_as_an_alias_are_printed_as_the_alias() {
    let zr = R::Xzr;
    assert_eq!(text(&A::MovSp(X1, X0)), "add x1, x0, #0x0");
    assert_eq!(text(&A::MovSp(X1, R::Sp)), "mov x1, sp");
    assert_eq!(text(&A::Adds(zr, X0, X1)), "cmn x0, x1");
    assert_eq!(text(&A::Subs(zr, X0, X1)), "cmp x0, x1");
    assert_eq!(text(&A::AddsI(zr, X0, 5)), "cmn x0, #0x5");
    assert_eq!(text(&A::SubsI(zr, X0, 5)), "cmp x0, #0x5");
    assert_eq!(text(&A::Sub(X0, zr, X1)), "neg x0, x1");
    assert_eq!(text(&A::Subs(X0, zr, X1)), "negs x0, x1");
    assert_eq!(text(&A::Negs(zr, X1)), "cmp xzr, x1");
    assert_eq!(text(&A::Orr(X0, zr, X1)), "mov x0, x1");
    assert_eq!(text(&A::Msub(X0, X1, X2, zr)), "mneg x0, x1, x2");
    assert_eq!(text(&A::Msub(X0, X1, X2, X3)), "msub x0, x1, x2, x3");
}

#[test]
fn control_and_markers() {
    assert_eq!(text(&A::Ret), "ret");
    assert_eq!(text(&A::Svc), "svc #0x0");
    assert_eq!(text(&A::Label(l(".L3"))), ".L3:");
    assert_eq!(text(&A::Comment(l("note"))), "; note");
}
