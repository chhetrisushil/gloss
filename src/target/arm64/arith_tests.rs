use super::arith::{DIVIDE, ENTRIES, MULTIPLY, PREFIX, REMAINDER, call, helpers};
use super::encode::encode;
use super::inst::{A, R, text};

#[test]
fn every_helper_instruction_encodes() {
    encode(&helpers()).unwrap();
}

#[test]
fn every_helper_label_starts_with_the_prefix() {
    for a in helpers() {
        if let A::Label(l) = a {
            assert!(l.starts_with(PREFIX), "{l}");
        }
    }
}

#[test]
fn the_status_is_set_in_x9_and_x1_is_never_written() {
    let xs = helpers();
    let status = |n: u16| A::MovZ(R::X(9), n, 0);
    assert!(xs.contains(&status(0)) && xs.contains(&status(1)) && xs.contains(&status(2)));
    let x1 = R::X(1);
    for a in &xs {
        // Exhaustive, so a new variant must say whether it writes a register.
        let written = match a {
            A::MovZ(d, ..) | A::MovN(d, ..) | A::MovK(d, ..) | A::MovR(d, _) => Some(*d),
            A::MovSp(d, _) | A::Neg(d, _) | A::Negs(d, _) | A::Cset(d, _) => Some(*d),
            A::AddI(d, ..) | A::SubI(d, ..) | A::AddsI(d, ..) | A::SubsI(d, ..) => Some(*d),
            A::Add(d, ..) | A::Sub(d, ..) | A::Adds(d, ..) | A::Subs(d, ..) => Some(*d),
            A::And(d, ..) | A::Orr(d, ..) | A::Eor(d, ..) | A::Mul(d, ..) => Some(*d),
            A::Smulh(d, ..) | A::Umulh(d, ..) | A::Sdiv(d, ..) | A::Udiv(d, ..) => Some(*d),
            A::Msub(d, ..) | A::Lsl(d, ..) | A::Lsr(d, ..) | A::Asr(d, ..) => Some(*d),
            A::Ldr(t, ..) | A::Ldrb(t, ..) | A::LdrPost(t, ..) => Some(*t),
            A::Sxtw(d, _) | A::LdrW(d, ..) | A::Ldrh(d, ..) | A::LdrGot(d, _) => Some(*d),
            A::StrW(..) => None,
            A::LdpPost(t, u, ..) => {
                assert_ne!(*u, x1, "{}", text(a));
                Some(*t)
            }
            A::Adrp(d, _) | A::AddLo(d, ..) => Some(*d),
            A::Cmp(..) | A::CmpI(..) | A::Str(..) | A::Strb(..) | A::StrPre(..) => None,
            A::StpPre(..) | A::B(_) | A::Bl(_) | A::Bcc(..) | A::Cbz(..) | A::Cbnz(..) => None,
            A::Blr(_) | A::Ret | A::Svc | A::Label(_) | A::Comment(_) => None,
        };
        let Some(written) = written else { continue };
        assert_ne!(written, x1, "{}", text(a));
        // Only x0 (the result) and x9-x17 are written.
        if let R::X(n) = written {
            assert!(n == 0 || (9..=17).contains(&n), "{}", text(a));
        }
    }
}

#[test]
fn the_entries_are_laid_out_in_order() {
    let labels: Vec<String> = helpers()
        .into_iter()
        .filter_map(|a| match a {
            A::Label(l) if ENTRIES.contains(&l.as_str()) => Some(l),
            _ => None,
        })
        .collect();
    assert_eq!(labels, ENTRIES);
    assert_eq!(text(&helpers()[0]), format!("{MULTIPLY}:"));
}

#[test]
fn the_entries_are_the_three_helpers_with_the_prefix() {
    assert_eq!(ENTRIES, [MULTIPLY, DIVIDE, REMAINDER]);
    assert!(ENTRIES.iter().all(|e| e.starts_with(PREFIX)));
}

#[test]
fn call_emits_the_branch_and_link_and_refuses_other_names() {
    for name in [MULTIPLY, DIVIDE, REMAINDER] {
        let mut out = Vec::new();
        call(name, &mut out).unwrap();
        assert_eq!(out, [A::Bl(name.to_string())]);
    }
    let mut out = Vec::new();
    assert!(call("arm64.other", &mut out).is_err());
    assert!(out.is_empty());
}
