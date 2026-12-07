use super::encode::encode;
use super::inst::{A, R, text};
use super::macos::{IMPORTS, call, errno, system};
use crate::ir::Prim;

const U: &str = "arm64.f_s0";

fn texts(out: &[A]) -> Vec<String> {
    out.iter().map(text).collect()
}

/// The instruction text of one primitive, after checking it encodes.
fn lines(p: Prim) -> Vec<String> {
    let mut out = Vec::new();
    system(p, U, &mut out).unwrap();
    encode(&out).unwrap_or_else(|e| panic!("{p:?} must encode: {e}"));
    texts(&out)
}

fn pop(r: &str) -> String {
    format!("ldr {r}, [sp], #16")
}

fn join(parts: &[Vec<String>]) -> Vec<String> {
    parts.concat()
}

fn one(s: &str) -> Vec<String> {
    vec![s.to_string()]
}

fn call_text(name: &str) -> Vec<String> {
    vec![
        format!("adrp x16, got_{name}"),
        format!("ldr x16, [x16, got_{name}]"),
        "blr x16".to_string(),
    ]
}

/// The B7 tail after a call whose failure value is -1, for the label prefix `U`.
fn errno_text() -> Vec<String> {
    let mut v = vec!["cmn x0, #0x1".to_string(), format!("b.ne {U}_done")];
    v.extend(call_text("__error"));
    v.extend([
        "ldr w0, [x0]".to_string(),
        "cmp x0, #0x3e".to_string(),
        format!("b.ne {U}_keep"),
        "mov x0, #0x28".to_string(),
        format!("{U}_keep:"),
        "neg x0, x0".to_string(),
        format!("{U}_done:"),
    ]);
    v
}

#[test]
fn call_is_exactly_the_three_instructions_and_no_comment() {
    let mut out = Vec::new();
    call("write", &mut out);
    assert_eq!(texts(&out), call_text("write"));
    encode(&out).unwrap();
}

#[test]
fn call_accepts_every_import() {
    for name in IMPORTS {
        let mut out = Vec::new();
        call(name, &mut out);
        assert_eq!(texts(&out), call_text(name));
    }
}

#[test]
fn errno_maps_eloop_to_link_and_negates() {
    let mut out = Vec::new();
    errno(U, &mut out);
    assert_eq!(texts(&out), errno_text());
    encode(&out).unwrap();
    // ELOOP is 62 on macOS, 40 on Linux.
    assert!(out.contains(&A::CmpI(R::X(0), 62)));
    assert!(out.contains(&A::MovZ(R::X(0), 40, 0)));
}

#[test]
fn errno_labels_follow_the_unique_prefix() {
    let (mut a, mut b) = (Vec::new(), Vec::new());
    errno("f_s0", &mut a);
    errno("f_s1", &mut b);
    let labels = |v: &[A]| -> Vec<String> {
        v.iter()
            .filter_map(|i| match i {
                A::Label(l) => Some(l.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(labels(&a), ["f_s0_keep", "f_s0_done"]);
    assert_eq!(labels(&b), ["f_s1_keep", "f_s1_done"]);
}

#[test]
fn write_and_read_pop_in_reverse_and_keep_x1_in_x19() {
    for (p, name) in [(Prim::Write, "write"), (Prim::Read, "read")] {
        assert_eq!(
            lines(p),
            join(&[
                one("mov x19, x1"),
                vec![pop("x2"), pop("x1"), pop("x0")],
                call_text(name),
                errno_text(),
                one("mov x1, x19"),
            ])
        );
    }
}

#[test]
fn exit_pops_the_status_and_calls_underscore_exit() {
    assert_eq!(
        lines(Prim::Exit),
        join(&[one(&pop("x0")), call_text("_exit")])
    );
}

#[test]
fn stack_top_is_pthread_get_stackaddr_np_of_pthread_self() {
    assert_eq!(
        lines(Prim::StackTop),
        join(&[
            one("mov x19, x1"),
            call_text("pthread_self"),
            call_text("pthread_get_stackaddr_np"),
            one("mov x1, x19"),
        ])
    );
}

#[test]
fn no_sxtw_after_the_64_bit_and_pointer_functions() {
    for p in [Prim::Write, Prim::Read, Prim::StackTop, Prim::Exit] {
        assert!(!lines(p).iter().any(|l| l.starts_with("sxtw")), "{p:?}");
    }
}

#[test]
fn x19_is_only_the_save_and_the_restore() {
    for p in [Prim::Write, Prim::Read, Prim::StackTop] {
        let l = lines(p);
        let touching: Vec<&String> = l.iter().filter(|t| t.contains("x19")).collect();
        assert_eq!(touching, ["mov x19, x1", "mov x1, x19"], "{p:?}");
        assert_eq!(l.first().map(String::as_str), Some("mov x19, x1"));
        assert_eq!(l.last().map(String::as_str), Some("mov x1, x19"));
    }
}

#[test]
fn every_name_the_shims_call_is_an_import() {
    for p in [Prim::Write, Prim::Read, Prim::Exit, Prim::StackTop] {
        for l in lines(p) {
            if let Some(name) = l.strip_prefix("adrp x16, got_") {
                assert!(IMPORTS.contains(&name), "{name} is not in IMPORTS");
            }
        }
    }
}

#[test]
fn other_primitives_are_still_unlowered() {
    let mut out = Vec::new();
    assert!(system(Prim::Close, U, &mut out).is_err());
}
