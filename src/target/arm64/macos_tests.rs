use super::encode::encode;
use super::inst::{A, R, text};
use super::macos::{IMPORTS, call, errno};

const U: &str = "arm64.f_s0";

fn texts(out: &[A]) -> Vec<String> {
    out.iter().map(text).collect()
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
