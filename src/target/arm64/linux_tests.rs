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
fn map_is_anonymous_private_mmap_and_an_error_gives_zero() {
    assert_eq!(
        lines(Prim::Map),
        [
            "mov x17, x1",
            "ldr x1, [sp], #16",
            "mov x0, #0x0",
            "mov x2, #0x3",
            "mov x3, #0x22",
            "mov x4, #0xffffffffffffffff",
            "mov x5, #0x0",
            "mov x8, #0xde",
            "svc #0x0",
            "cmn x0, #0xfff",
            "b.cc arm64.f_s0_mapped",
            "mov x0, #0x0",
            "arm64.f_s0_mapped:",
            "mov x1, x17",
        ]
    );
}

#[test]
fn stack_size_reads_rlim_cur_and_unlimited_is_already_minus_one() {
    assert_eq!(
        lines(Prim::StackSize),
        [
            "mov x17, x1",
            "sub sp, sp, #0x10",
            "mov x0, #0x3",
            "mov x1, sp",
            "mov x8, #0xa3",
            "svc #0x0",
            "ldr x0, [sp]",
            "add sp, sp, #0x10",
            "mov x1, x17",
        ]
    );
}

#[test]
fn set_mode_and_rename_pop_in_reverse() {
    assert_eq!(
        lines(Prim::SetMode),
        [
            "mov x17, x1",
            "ldr x1, [sp], #16",
            "ldr x0, [sp], #16",
            "mov x8, #0x34",
            "svc #0x0",
            "mov x1, x17"
        ]
    );
    assert_eq!(
        lines(Prim::Rename),
        [
            "mov x17, x1",
            "ldr x3, [sp], #16",
            "ldr x1, [sp], #16",
            "ldr x0, [sp], #16",
            "mov x2, x0",
            "mov x8, #0x26",
            "svc #0x0",
            "mov x1, x17"
        ]
    );
}

#[test]
fn fork_is_clone_with_sigchld_and_zeros() {
    assert_eq!(
        lines(Prim::Fork),
        [
            "mov x17, x1",
            "mov x0, #0x11",
            "mov x1, #0x0",
            "mov x2, #0x0",
            "mov x3, #0x0",
            "mov x4, #0x0",
            "mov x8, #0xdc",
            "svc #0x0",
            "mov x1, x17"
        ]
    );
}

#[test]
fn syscall_names_cover_the_numbers_emitted() {
    for (n, name) in [
        (222, "mmap"),
        (163, "getrlimit"),
        (52, "fchmod"),
        (38, "renameat"),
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
