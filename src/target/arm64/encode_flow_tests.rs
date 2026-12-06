//! Loads, stores, branches and data references. Every golden word is the GNU assembler's.

use super::encode::encode;
use super::encode_tests::{SP, X0, X1, X2, X9, X29, X30, ZR, check, refuses};
use super::inst::{A, R};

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
