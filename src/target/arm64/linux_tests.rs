use super::encode::encode;
use super::inst::{A, text};
use super::linux::{CLONE, EXIT_GROUP, RT_SIGACTION, SIGCHLD, imm, syscall_name, system};
use crate::ir::{OpenMode, Prim};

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
fn stack_top_is_refused_on_linux() {
    let mut out = Vec::new();
    let err = system(Prim::StackTop, "arm64.f_s0", &mut out).unwrap_err();
    assert_eq!(err, "StackTop is not provided on Linux");
    assert!(out.is_empty());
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

/// `openat2(folder, path, &how, 24)` with `how` = flags, mode, resolve (`BENEATH | NO_SYMLINKS`)
/// built in 32 bytes of stack; `Create` pops its permissions first.
fn open(flags: &[&str], mode: &str, popped: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = vec!["mov x17, x1".into()];
    v.extend(popped.iter().map(|r| pop(r)));
    v.push("sub sp, sp, #0x20".into());
    v.extend(flags.iter().map(|f| f.to_string()));
    v.extend(["str x10, [sp]".into(), format!("str {mode}, [sp, #8]")]);
    v.extend(["mov x10, #0xc".into(), "str x10, [sp, #16]".into()]);
    v.extend(["mov x2, sp".into(), "mov x3, #0x18".into()]);
    v.extend(["mov x8, #0x1b5".into(), "svc #0x0".into()]);
    v.extend(["add sp, sp, #0x20".into(), "mov x1, x17".into()]);
    v
}

#[test]
fn open_builds_open_how_per_mode_with_arm64_flags() {
    // O_CLOEXEC 0o2000000 = 0x80000, O_DIRECTORY (arm64) 0o40000 = 0x4000, O_PATH 0o10000000.
    let two = ["x1", "x0"];
    let read = lines(Prim::Open(OpenMode::Read));
    assert_eq!(read, open(&["mov x10, #0x80000"], "xzr", &two));
    let folder = lines(Prim::Open(OpenMode::Folder));
    let folder_flags = ["mov x10, #0x4000", "movk x10, #0x8, lsl #16"];
    assert_eq!(folder, open(&folder_flags, "xzr", &two));
    let probe = lines(Prim::Open(OpenMode::Probe));
    assert_eq!(probe, open(&["mov x10, #0x280000"], "xzr", &two));
    // O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC = 0x80241, the mode popped first, into x9.
    let create = lines(Prim::Open(OpenMode::Create));
    let create_flags = ["mov x10, #0x241", "movk x10, #0x8, lsl #16"];
    assert_eq!(create, open(&create_flags, "x9", &["x9", "x1", "x0"]));
}

#[test]
fn imm_builds_minus_one_and_the_32_bit_range() {
    let texts = |v| {
        let mut out = Vec::new();
        imm(3, v, &mut out);
        out.iter().map(text).collect::<Vec<_>>()
    };
    assert_eq!(texts(-1), ["mov x3, #0xffffffffffffffff"]);
    assert_eq!(texts(0), ["mov x3, #0x0"]);
    assert_eq!(
        texts(0xffff_ffff),
        ["mov x3, #0xffff", "movk x3, #0xffff, lsl #16"]
    );
}

/// A value outside `imm`'s domain used to give a wrong constant silently (`-2` came out as
/// `0xfffffffe`); a debug build now refuses it.
#[cfg(debug_assertions)]
#[test]
fn imm_refuses_a_value_outside_its_domain() {
    for v in [-2, i64::MIN, 1 << 32, i64::MAX] {
        let caught = std::panic::catch_unwind(|| imm(3, v, &mut Vec::new()));
        assert!(caught.is_err(), "{v}");
    }
}

#[test]
fn mode_masks_st_mode_at_offset_16_and_passes_an_error_on() {
    assert_eq!(
        lines(Prim::Mode),
        [
            "mov x17, x1",
            "ldr x0, [sp], #16",
            "sub sp, sp, #0x80",
            "mov x1, sp",
            "mov x8, #0x50",
            "svc #0x0",
            "cmn x0, #0xfff",
            "b.cs arm64.f_s0_failed",
            "ldr x0, [sp, #16]",
            "mov x9, #0x1ff",
            "and x0, x0, x9",
            "arm64.f_s0_failed:",
            "add sp, sp, #0x80",
            "mov x1, x17",
        ]
    );
}

#[test]
fn wait_decodes_the_status_as_exit_status_or_256_plus_signal_and_keeps_an_error() {
    assert_eq!(
        lines(Prim::Wait),
        [
            "mov x17, x1",
            "ldr x0, [sp], #16",
            "sub sp, sp, #0x10",
            "mov x1, sp",
            "mov x2, #0x0",
            "mov x3, #0x0",
            "mov x8, #0x104",
            "svc #0x0",
            "cmn x0, #0xfff",
            "b.cs arm64.f_s0_done",
            "ldr x9, [sp]",
            "mov x10, #0x7f",
            "and x0, x9, x10",
            "cbnz x0, arm64.f_s0_signal",
            "lsr x0, x9, #8",
            "mov x10, #0xff",
            "and x0, x0, x10",
            "b arm64.f_s0_done",
            "arm64.f_s0_signal:",
            "add x0, x0, #0x100",
            "arm64.f_s0_done:",
            "add sp, sp, #0x10",
            "mov x1, x17",
        ]
    );
}

#[test]
fn default_child_signal_is_rt_sigaction_of_a_zeroed_32_byte_action_and_mask_size_8() {
    let mut want = vec!["mov x17, x1".to_string(), "sub sp, sp, #0x20".to_string()];
    want.extend(["str xzr, [sp]", "str xzr, [sp, #8]", "str xzr, [sp, #16]"].map(String::from));
    want.extend(["str xzr, [sp, #24]", "mov x0, #0x11", "mov x1, sp"].map(String::from));
    want.extend(["mov x2, #0x0", "mov x3, #0x8", "mov x8, #0x86"].map(String::from));
    want.extend(["svc #0x0", "add sp, sp, #0x20", "mov x1, x17"].map(String::from));
    assert_eq!(lines(Prim::DefaultChildSignal), want);
}

#[test]
fn every_primitive_encodes_and_defines_every_label_it_uses() {
    let modes = [
        OpenMode::Read,
        OpenMode::Folder,
        OpenMode::Create,
        OpenMode::Probe,
    ];
    let mut all = vec![
        Prim::Write,
        Prim::Read,
        Prim::Map,
        Prim::Exit,
        Prim::StackSize,
        Prim::Close,
        Prim::Sync,
        Prim::Mode,
        Prim::SetMode,
        Prim::Rename,
        Prim::Fork,
        Prim::Wait,
        Prim::DefaultChildSignal,
    ];
    all.extend(modes.map(Prim::Open));
    for p in all {
        let mut out = Vec::new();
        system(p, "u", &mut out).unwrap();
        assert!(!out.is_empty() && !matches!(out[0], A::Label(_)), "{p:?}");
        encode(&out).unwrap_or_else(|e| panic!("{p:?}: {e}"));
    }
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
        (260, "wait4"),
        (437, "openat2"),
        (80, "fstat"),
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
