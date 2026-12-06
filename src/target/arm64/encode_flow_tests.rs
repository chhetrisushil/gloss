//! Loads, stores, branches and data references. Every golden word is the GNU assembler's.

use super::encode::{DataRef, RefKind, encode};
use super::encode_tests::{SP, X0, X1, X2, X9, X17, X29, X30, ZR, check, refuses};
use super::inst::{A, R};
use crate::target::Sym;

const X3: R = R::X(3);
const X16: R = R::X(16);

#[test]
fn word_loads_and_stores_scaled_and_unscaled() {
    check(A::Ldr(X0, X1, 0), "ldr x0, [x1]", 0xf9400020);
    check(A::Ldr(X0, X1, 8), "ldr x0, [x1, #8]", 0xf9400420);
    check(A::Ldr(X2, X3, 32760), "ldr x2, [x3, #32760]", 0xf97ffc62);
    check(A::Ldr(X0, SP, 16), "ldr x0, [sp, #16]", 0xf9400be0);
    check(A::Ldr(X0, X1, 256), "ldr x0, [x1, #256]", 0xf9408020);
    check(A::Ldr(X0, X1, -8), "ldur x0, [x1, #-8]", 0xf85f8020);
    check(A::Ldr(X0, X1, -256), "ldur x0, [x1, #-256]", 0xf8500020);
    check(A::Ldr(X0, X1, 255), "ldur x0, [x1, #255]", 0xf84ff020);
    check(A::Ldr(X0, X1, 1), "ldur x0, [x1, #1]", 0xf8401020);
    check(A::Str(X0, X1, 0), "str x0, [x1]", 0xf9000020);
    check(A::Str(X9, X29, 24), "str x9, [x29, #24]", 0xf9000fa9);
    check(A::Str(X0, X1, 32760), "str x0, [x1, #32760]", 0xf93ffc20);
    check(A::Str(X0, X29, -8), "stur x0, [x29, #-8]", 0xf81f83a0);
    check(A::Str(X0, X1, -256), "stur x0, [x1, #-256]", 0xf8100020);
    check(A::Str(ZR, X1, 8), "str xzr, [x1, #8]", 0xf900043f);
}

#[test]
fn word_offsets_outside_both_ranges_are_refused_naming_the_offset() {
    for o in [-257, -300, 256 + 4, 32768, 32764, 12_000_000, 300, -32768] {
        let m = refuses(A::Ldr(X0, X1, o));
        assert!(m.contains(&format!("offset {o}")), "{o}: {m}");
        let m = refuses(A::Str(X0, X1, o));
        assert!(m.contains(&format!("offset {o}")), "{o}: {m}");
    }
}

#[test]
fn an_offset_neither_form_holds_is_refused_without_naming_a_form() {
    let want = "offset 300 is not encodable in a load or store of x0 from x1";
    assert_eq!(refuses(A::Ldr(X0, X1, 300)), want);
    assert_eq!(refuses(A::Str(X0, X1, 300)), want);
    let want = "offset 5000 is not encodable in a load or store of x9 from x29";
    assert_eq!(refuses(A::Ldrb(X9, X29, 5000)), want);
    assert_eq!(refuses(A::Strb(X9, X29, 5000)), want);
}

#[test]
fn byte_loads_and_stores() {
    check(A::Ldrb(X0, X1, 0), "ldrb w0, [x1]", 0x39400020);
    check(A::Ldrb(X0, X1, 4095), "ldrb w0, [x1, #4095]", 0x397ffc20);
    check(A::Ldrb(X2, X3, 255), "ldrb w2, [x3, #255]", 0x3943fc62);
    check(A::Ldrb(X0, X1, -1), "ldurb w0, [x1, #-1]", 0x385ff020);
    check(A::Ldrb(X0, X1, -256), "ldurb w0, [x1, #-256]", 0x38500020);
    check(A::Strb(X0, X1, 0), "strb w0, [x1]", 0x39000020);
    check(A::Strb(X0, X1, 4095), "strb w0, [x1, #4095]", 0x393ffc20);
    check(A::Strb(X0, X1, -256), "sturb w0, [x1, #-256]", 0x38100020);
}

#[test]
fn byte_offsets_outside_both_ranges_are_refused_naming_the_offset() {
    for o in [-257, 4096, 100_000] {
        assert!(refuses(A::Ldrb(X0, X1, o)).contains(&format!("offset {o}")));
        assert!(refuses(A::Strb(X0, X1, o)).contains(&format!("offset {o}")));
    }
}

#[test]
fn pre_and_post_index() {
    check(A::StrPre(X1, SP, -16), "str x1, [sp, #-16]!", 0xf81f0fe1);
    check(A::StrPre(X0, X1, 255), "str x0, [x1, #255]!", 0xf80ffc20);
    check(A::StrPre(X0, X1, -256), "str x0, [x1, #-256]!", 0xf8100c20);
    check(A::LdrPost(X0, SP, 16), "ldr x0, [sp], #16", 0xf84107e0);
    check(A::LdrPost(X0, X1, -256), "ldr x0, [x1], #-256", 0xf8500420);
    check(A::LdrPost(X0, X1, 255), "ldr x0, [x1], #255", 0xf84ff420);
    assert!(refuses(A::StrPre(X0, X1, 256)).contains("offset 256"));
    assert!(refuses(A::StrPre(X0, X1, -257)).contains("offset -257"));
    assert!(refuses(A::LdrPost(X0, X1, 256)).contains("offset 256"));
    assert!(refuses(A::LdrPost(X0, X1, -257)).contains("offset -257"));
}

#[test]
fn pairs() {
    check(
        A::StpPre(X29, X30, SP, -16),
        "stp x29, x30, [sp, #-16]!",
        0xa9bf7bfd,
    );
    check(
        A::StpPre(X0, X1, SP, 504),
        "stp x0, x1, [sp, #504]!",
        0xa99f87e0,
    );
    check(
        A::StpPre(X0, X1, SP, -512),
        "stp x0, x1, [sp, #-512]!",
        0xa9a007e0,
    );
    check(
        A::LdpPost(X29, X30, SP, 16),
        "ldp x29, x30, [sp], #16",
        0xa8c17bfd,
    );
    check(
        A::LdpPost(X0, X1, SP, 504),
        "ldp x0, x1, [sp], #504",
        0xa8df87e0,
    );
    check(
        A::LdpPost(X0, X1, SP, -512),
        "ldp x0, x1, [sp], #-512",
        0xa8e007e0,
    );
    for o in [512, -520, 12, 1] {
        assert!(refuses(A::StpPre(X0, X1, SP, o)).contains(&format!("offset {o}")));
        assert!(refuses(A::LdpPost(X0, X1, SP, o)).contains(&format!("offset {o}")));
    }
}

#[test]
fn system_call_indirect_call_and_return() {
    check(A::Svc, "svc #0x0", 0xd4000001);
    check(A::Blr(X16), "blr x16", 0xd63f0200);
    check(A::Blr(X30), "blr x30", 0xd63f03c0);
    check(A::Ret, "ret", 0xd65f03c0);
    assert!(refuses(A::Blr(SP)).contains("sp"));
    assert!(refuses(A::Blr(ZR)).contains("xzr"));
}

#[test]
fn registers_that_memory_forms_cannot_name_are_refused() {
    assert!(refuses(A::Ldr(SP, X1, 0)).contains("sp"));
    assert!(refuses(A::Ldr(X0, ZR, 0)).contains("xzr"));
    assert!(refuses(A::Str(X0, R::X(31), 0)).contains("x31"));
    assert!(encode(&[A::Ldr(X0, X1, 0), A::Ret]).is_ok());
}

fn l(s: &str) -> String {
    s.to_string()
}

#[test]
fn branches_resolve_forward_and_backward_in_words() {
    use super::inst::Cc;
    let mut xs = vec![
        A::Label(l("back")),
        A::Ret,
        A::B(l("back")),
        A::Bl(l("back")),
        A::Bcc(Cc::Ne, l("back")),
        A::Cbz(X2, l("back")),
        A::Cbnz(X3, l("back")),
        A::B(l("fwd")),
        A::Bl(l("fwd")),
        A::Bcc(Cc::Lt, l("fwd")),
        A::Cbz(X0, l("fwd")),
        A::Cbnz(X30, l("fwd")),
        A::Cbz(ZR, l("fwd")),
        A::Ret,
        A::Label(l("fwd")),
        A::Ret,
        A::B(l("fwd")),
        A::Label(l("self")),
        A::B(l("self")),
    ];
    xs.push(A::Label(l("end")));
    let e = encode(&xs).unwrap();
    let golden = [
        0xd65f03c0, 0x17ffffff, 0x97fffffe, 0x54ffffa1, 0xb4ffff82, 0xb5ffff63, 0x14000007,
        0x94000006, 0x540000ab, 0xb4000080, 0xb500007e, 0xb400005f, 0xd65f03c0, 0xd65f03c0,
        0x17ffffff, 0x14000000,
    ];
    assert_eq!(e.words, golden);
    // labels are byte offsets; branch fields count words
    assert_eq!(e.labels["back"], 0);
    assert_eq!(e.labels["fwd"], 0x34);
    assert_eq!(e.labels["self"], 0x3c);
    assert_eq!(e.labels["end"], 0x40);
}

#[test]
fn every_condition_branches() {
    use super::inst::Cc::*;
    let all = [Eq, Ne, Hs, Lo, Mi, Pl, Vs, Vc, Hi, Ls, Ge, Lt, Gt, Le];
    let mut xs: Vec<A> = all.iter().map(|c| A::Bcc(*c, l("c0"))).collect();
    xs.push(A::Label(l("c0")));
    let e = encode(&xs).unwrap();
    let golden = [
        0x540001c0, 0x540001a1, 0x54000182, 0x54000163, 0x54000144, 0x54000125, 0x54000106,
        0x540000e7, 0x540000c8, 0x540000a9, 0x5400008a, 0x5400006b, 0x5400004c, 0x5400002d,
    ];
    assert_eq!(e.words, golden);
}

#[test]
fn nineteen_bit_branches_reach_exactly_a_megabyte_either_way() {
    use super::inst::Cc::Eq;
    let filler = |n: usize| vec![A::Ret; n];
    let build = |first: A, n: usize, label_first: bool, last: A| {
        let mut xs = Vec::new();
        if label_first {
            xs.push(A::Label(l("t")));
        }
        xs.push(first);
        xs.extend(filler(n));
        if !label_first {
            xs.push(A::Label(l("t")));
        }
        xs.push(last);
        encode(&xs)
    };
    let word_at = |r: Result<super::encode::Encoded, String>, i: usize| r.map(|e| e.words[i]);
    let fwd = |n| word_at(build(A::Bcc(Eq, l("t")), n, false, A::Ret), 0);
    assert_eq!(fwd(262142).unwrap(), 0x547fffe0);
    let e = fwd(262143).unwrap_err();
    assert!(e.contains("label t is out of range"), "{e}");
    let fz = |n| word_at(build(A::Cbz(R::X(4), l("t")), n, false, A::Ret), 0);
    assert_eq!(fz(262142).unwrap(), 0xb47fffe4);
    assert!(fz(262143).unwrap_err().contains("label t"));
    // backward: the branch is the last word
    let back = |n, a: A| {
        let mut xs = vec![A::Label(l("t")), A::Ret];
        xs.extend(filler(n));
        xs.push(a);
        encode(&xs).map(|e| *e.words.last().unwrap())
    };
    assert_eq!(back(262143, A::Bcc(Eq, l("t"))).unwrap(), 0x54800000);
    assert!(
        back(262144, A::Bcc(Eq, l("t")))
            .unwrap_err()
            .contains("label t is out of range")
    );
    assert_eq!(back(262143, A::Cbnz(R::X(4), l("t"))).unwrap(), 0xb5800004);
    assert!(back(262144, A::Cbnz(R::X(4), l("t"))).is_err());
}

#[test]
fn twenty_six_bit_displacements_reach_128_mebibytes_either_way() {
    use super::encode::field;
    let max = (1i64 << 25) - 1;
    assert_eq!(field(max, 26), Some(0x01ff_ffff));
    assert_eq!(field(-max - 1, 26), Some(0x0200_0000));
    assert_eq!(field(-1, 26), Some(0x03ff_ffff));
    assert_eq!(field(max + 1, 26), None);
    assert_eq!(field(-max - 2, 26), None);
    assert_eq!(field(262143, 19), Some(0x3ffff));
    assert_eq!(field(262144, 19), None);
    assert_eq!(field(-262144, 19), Some(0x40000));
    assert_eq!(field(-262145, 19), None);
}

/// A program of 2^25 instructions would take over a gigabyte, so the 26-bit reach of `b` and
/// `bl` is tested on `displacement`, the one function `encode` resolves every label with.
#[test]
fn a_b_or_bl_just_out_of_reach_is_refused_naming_the_label() {
    use super::encode::displacement;
    let words = 1usize << 25;
    // forward: the last word the field reaches is words - 1 after the branch
    assert_eq!(displacement(0, (words - 1) * 4, "far", 26), Ok(0x01ff_ffff));
    assert_eq!(
        displacement(0, words * 4, "far", 26),
        Err("label far is out of range".to_string())
    );
    // backward: the field reaches `words` words back
    assert_eq!(displacement(words, 0, "far", 26), Ok(0x0200_0000));
    assert_eq!(
        displacement(words + 1, 0, "far", 26),
        Err("label far is out of range".to_string())
    );
    // the same arithmetic as the whole encoder does it, at a distance a test can build
    let near = [A::B(l("t")), A::Label("t".to_string())];
    assert_eq!(encode(&near).unwrap().words, vec![0x1400_0001]);
}

#[test]
fn a_missing_label_is_refused_naming_it() {
    for a in [
        A::B(l("nowhere")),
        A::Bl(l("nowhere")),
        A::Bcc(super::inst::Cc::Eq, l("nowhere")),
        A::Cbz(X0, l("nowhere")),
        A::Cbnz(X0, l("nowhere")),
    ] {
        let e = refuses(a);
        assert!(e.contains("label nowhere is not defined"), "{e}");
    }
}

#[test]
fn a_branch_register_that_cannot_be_tested_is_refused() {
    assert!(
        encode(&[A::Cbz(SP, l("x")), A::Label(l("x"))])
            .unwrap_err()
            .contains("sp")
    );
}

#[test]
fn data_addresses_leave_the_placeholder_bits_zero() {
    let ext = || Sym::Label(l("ext"));
    check(A::Adrp(X0, ext()), "adrp x0, ext", 0x90000000);
    check(A::AddLo(X0, X0, ext()), "add x0, x0, :lo12:ext", 0x91000000);
    check(A::Adrp(X17, ext()), "adrp x17, ext", 0x90000011);
    check(
        A::AddLo(X9, X17, ext()),
        "add x9, x17, :lo12:ext",
        0x91000229,
    );
    check(A::Adrp(X30, ext()), "adrp x30, ext", 0x9000001e);
    check(A::AddLo(X1, X2, ext()), "add x1, x2, :lo12:ext", 0x91000041);
    assert!(refuses(A::AddLo(SP, X3, ext())).contains("sp"));
    assert!(refuses(A::Adrp(SP, ext())).contains("sp"));
    assert!(refuses(A::Adrp(ZR, ext())).contains("xzr"));
    assert!(refuses(A::AddLo(ZR, X0, ext())).contains("xzr"));
}

#[test]
fn data_references_record_the_byte_offset_of_their_word() {
    let xs = [
        A::Ret,
        A::Comment(l("data")),
        A::Adrp(X0, Sym::Text(3)),
        A::Label(l("mid")),
        A::AddLo(X0, X0, Sym::Text(3)),
        A::Ret,
        A::Adrp(X1, Sym::Desc(2)),
    ];
    let e = encode(&xs).unwrap();
    assert_eq!(
        e.words,
        vec![0xd65f03c0, 0x90000000, 0x91000000, 0xd65f03c0, 0x90000001]
    );
    assert_eq!(e.labels["mid"], 8);
    let at = |at, kind, sym| DataRef { at, kind, sym };
    assert_eq!(
        e.refs,
        vec![
            at(4, RefKind::Page21, Sym::Text(3)),
            at(8, RefKind::Lo12, Sym::Text(3)),
            at(16, RefKind::Page21, Sym::Desc(2)),
        ]
    );
}
