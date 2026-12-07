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
#[cfg(debug_assertions)]
#[should_panic(expected = "nope is not in IMPORTS")]
fn call_refuses_a_name_that_is_not_an_import() {
    call("nope", &mut Vec::new());
}

#[test]
fn fstatat_is_the_last_import_so_no_slot_moves() {
    assert_eq!(IMPORTS.len(), 19);
    assert_eq!(IMPORTS[17], "pthread_get_stackaddr_np");
    assert_eq!(IMPORTS[18], "fstatat");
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
fn map_is_an_anonymous_private_mmap_and_failure_gives_zero() {
    assert_eq!(
        lines(Prim::Map),
        join(&[
            one("mov x19, x1"),
            one(&pop("x1")),
            vec![
                "mov x0, #0x0".to_string(),
                "mov x2, #0x3".to_string(),
                "mov x3, #0x1002".to_string(),
                "mov x4, #0xffffffffffffffff".to_string(),
                "mov x5, #0x0".to_string(),
            ],
            call_text("mmap"),
            vec![
                "cmn x0, #0x1".to_string(),
                format!("b.ne {U}_mapped"),
                "mov x0, #0x0".to_string(),
                format!("{U}_mapped:"),
                "mov x1, x19".to_string(),
            ],
        ])
    );
}

#[test]
fn stack_size_reads_rlim_cur_from_a_16_byte_block_and_maps_infinity_to_minus_one() {
    assert_eq!(
        lines(Prim::StackSize),
        join(&[
            one("mov x19, x1"),
            vec![
                "sub sp, sp, #0x10".to_string(),
                "mov x0, #0x3".to_string(),
                "mov x1, sp".to_string(),
            ],
            call_text("getrlimit"),
            one("sxtw x0, w0"),
            // The raw result decides: only 0 reaches the load, so errno 0 cannot.
            one(&format!("cbz x0, {U}_ok")),
            errno_text(),
            vec![
                format!("b {U}_fin"),
                format!("{U}_ok:"),
                "ldr x0, [sp]".to_string(),
                "mov x9, #0xffffffffffffffff".to_string(),
                "lsr x9, x9, #1".to_string(),
                "cmp x0, x9".to_string(),
                format!("b.ne {U}_fin"),
                "mov x0, #0xffffffffffffffff".to_string(),
                format!("{U}_fin:"),
                "add sp, sp, #0x10".to_string(),
                "mov x1, x19".to_string(),
            ],
        ])
    );
}

#[test]
fn sxtw_only_after_the_int_function() {
    for p in [
        Prim::Write,
        Prim::Read,
        Prim::Map,
        Prim::StackTop,
        Prim::Exit,
    ] {
        assert!(!lines(p).iter().any(|l| l.starts_with("sxtw")), "{p:?}");
    }
    assert!(lines(Prim::StackSize).contains(&"sxtw x0, w0".to_string()));
}

#[test]
fn x19_is_only_the_save_and_the_restore() {
    for p in [
        Prim::Write,
        Prim::Read,
        Prim::Map,
        Prim::StackSize,
        Prim::StackTop,
    ] {
        let l = lines(p);
        let touching: Vec<&String> = l.iter().filter(|t| t.contains("x19")).collect();
        assert_eq!(touching, ["mov x19, x1", "mov x1, x19"], "{p:?}");
        assert_eq!(l.first().map(String::as_str), Some("mov x19, x1"));
        assert_eq!(l.last().map(String::as_str), Some("mov x1, x19"));
    }
}

#[test]
fn every_name_the_shims_call_is_an_import() {
    for p in [
        Prim::Write,
        Prim::Read,
        Prim::Map,
        Prim::Exit,
        Prim::StackSize,
        Prim::StackTop,
    ] {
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
