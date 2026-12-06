use super::encode::encode;
use super::inst::{A, text};
use super::linux::{CLONE, EXIT_GROUP, RT_SIGACTION, SIGCHLD, syscall_name, system};
use crate::ir::Prim;

/// The instruction text of one primitive, without comments, after checking it encodes.
fn lines(p: Prim) -> Vec<String> {
    let mut out = Vec::new();
    system(p, "arm64.f_s0", &mut out).unwrap();
    encode(&out).unwrap_or_else(|e| panic!("{p:?} must encode: {e}"));
    out.iter()
        .filter(|a| !matches!(a, A::Comment(_)))
        .map(text)
        .collect()
}

fn pop(r: &str) -> String {
    format!("ldr {r}, [sp], #16")
}

#[test]
fn write_and_read_pop_in_reverse_and_keep_x1_in_x17() {
    for (p, n) in [(Prim::Write, 64), (Prim::Read, 63)] {
        assert_eq!(
            lines(p),
            [
                "mov x17, x1".to_string(),
                pop("x2"),
                pop("x1"),
                pop("x0"),
                format!("mov x8, #{n:#x}"),
                "svc #0x0".to_string(),
                "mov x1, x17".to_string(),
            ]
        );
    }
}

#[test]
fn exit_pops_the_status_and_calls_exit_group() {
    assert_eq!(
        lines(Prim::Exit),
        [
            pop("x0"),
            "mov x8, #0x5e".to_string(),
            "svc #0x0".to_string()
        ]
    );
    assert_eq!(
        (EXIT_GROUP, CLONE, SIGCHLD, RT_SIGACTION),
        (94, 220, 17, 134)
    );
}

#[test]
fn close_and_sync_take_one_descriptor_and_never_touch_x1() {
    for (p, n) in [(Prim::Close, "0x39"), (Prim::Sync, "0x52")] {
        assert_eq!(
            lines(p),
            [pop("x0"), format!("mov x8, #{n}"), "svc #0x0".to_string()]
        );
    }
}

#[test]
fn syscall_names_cover_the_numbers_emitted() {
    for (n, name) in [
        (63, "read"),
        (64, "write"),
        (57, "close"),
        (82, "fsync"),
        (94, "exit_group"),
        (220, "clone"),
        (134, "rt_sigaction"),
    ] {
        assert_eq!(syscall_name(n), Some(name));
    }
    assert_eq!(syscall_name(1), None);
}
