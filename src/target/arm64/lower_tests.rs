use std::collections::{HashMap, HashSet};

use super::encode::encode;
use super::inst::{A, R, text};
use super::lower::{lower_function, lower_function_for};
use super::{Os, macos};
use crate::ir::Reg::{A as RA, B as RB};
use crate::ir::{Cond, Data, Function, Global, Inst, IntOp, Label, Prim, Reg, Shift};
use crate::target::Sym;

fn func(params: u32, slots: u32, body: Vec<Inst>) -> Function {
    Function {
        name: "f".to_string(),
        params,
        slots,
        body,
    }
}

fn known() -> HashMap<String, u32> {
    HashMap::from([("two".to_string(), 2), ("none".to_string(), 0)])
}

/// Lowers `f`, checks the output encodes (with every jump target defined), and returns the
/// text of each instruction after the function label.
fn lines(f: &Function) -> Vec<String> {
    let xs = lower_function(f, &known()).unwrap();
    encode_all(&xs);
    xs.iter().skip(1).map(text).collect()
}

/// Encodes `xs` with a label added for every branch target the function does not define.
fn encode_all(xs: &[A]) {
    let mut all = xs.to_vec();
    let mut wanted = HashSet::new();
    for x in xs {
        if let A::B(l) | A::Bl(l) | A::Bcc(_, l) | A::Cbz(_, l) | A::Cbnz(_, l) = x {
            wanted.insert(l.clone());
        }
    }
    for x in xs {
        if let A::Label(l) = x {
            wanted.remove(l);
        }
    }
    all.extend(wanted.into_iter().map(A::Label));
    encode(&all).unwrap();
}

fn one(inst: Inst) -> Vec<String> {
    lines(&func(2, 3, vec![inst]))
}

#[test]
fn the_output_starts_with_the_function_label() {
    let xs = lower_function(&func(0, 0, vec![]), &known()).unwrap();
    assert_eq!(xs, vec![A::Label("f".to_string())]);
}

#[test]
fn enter_builds_the_frame_saves_b_and_zeroes_the_slots() {
    assert_eq!(
        lines(&func(2, 2, vec![Inst::Enter(2)])),
        [
            "stp x29, x30, [sp, #-16]!",
            "mov x29, sp",
            "sub sp, sp, #0x20",
            "stur x1, [x29, #-24]",
            "stur xzr, [x29, #-8]",
            "stur xzr, [x29, #-16]",
        ]
    );
}

#[test]
fn the_frame_size_is_a_multiple_of_sixteen_for_every_slot_count() {
    for n in 0..=9 {
        let xs = lower_function(&func(0, n, vec![Inst::Enter(n)]), &known()).unwrap();
        let sizes: Vec<u16> = xs
            .iter()
            .filter_map(|a| match a {
                A::SubI(R::Sp, R::Sp, v) => Some(*v),
                _ => None,
            })
            .collect();
        assert_eq!(sizes.len(), 1, "{n}");
        assert_eq!(sizes[0] % 16, 0, "{n}");
        assert!(u32::from(sizes[0]) >= 8 * (n + 1), "{n}");
    }
    let odd = lines(&func(0, 3, vec![Inst::Enter(3)]));
    assert_eq!(odd[2], "sub sp, sp, #0x20");
    let five = lines(&func(0, 4, vec![Inst::Enter(4)]));
    assert_eq!(five[2], "sub sp, sp, #0x30");
}

#[test]
fn enter_with_no_slots_zeroes_nothing() {
    assert_eq!(
        lines(&func(0, 0, vec![Inst::Enter(0)])),
        [
            "stp x29, x30, [sp, #-16]!",
            "mov x29, sp",
            "sub sp, sp, #0x10",
            "stur x1, [x29, #-8]",
        ]
    );
}

#[test]
fn a_deep_frame_reaches_its_words_through_x16() {
    let l = lines(&func(0, 40, vec![Inst::Enter(40)]));
    assert_eq!(l[2], "sub sp, sp, #0x150");
    assert_eq!(
        l[3..6],
        ["mov x16, #0x148", "sub x16, x29, x16", "str x1, [x16]"]
    );
    assert!(l.contains(&"stur xzr, [x29, #-256]".to_string()));
    assert!(l.contains(&"str xzr, [x16]".to_string()));
    let l = lines(&func(0, 600, vec![Inst::Enter(600)]));
    assert_eq!(l[2..4], ["mov x16, #0x12d0", "sub sp, sp, x16"]);
}

#[test]
fn a_mismatched_enter_is_refused() {
    let f = func(0, 2, vec![Inst::Enter(3)]);
    assert_eq!(
        lower_function(&f, &known()).unwrap_err(),
        "enter 3 does not match 2 slots in f"
    );
}

#[test]
fn return_restores_b_and_the_frame() {
    let f = func(0, 2, vec![Inst::Return]);
    assert_eq!(
        lines(&f),
        [
            "ldur x1, [x29, #-24]",
            "mov sp, x29",
            "ldp x29, x30, [sp], #16",
            "ret"
        ]
    );
}

#[test]
fn slots_have_frame_addresses_and_far_ones_go_through_x16() {
    assert_eq!(one(Inst::LoadSlot(RA, 2)), ["ldur x0, [x29, #-16]"]);
    assert_eq!(one(Inst::StoreSlot(1, RB)), ["stur x1, [x29, #-8]"]);
    let far = func(0, 40, vec![Inst::LoadSlot(RA, 40), Inst::StoreSlot(33, RB)]);
    assert_eq!(
        lines(&far),
        [
            "mov x16, #0x140",
            "sub x16, x29, x16",
            "ldr x0, [x16]",
            "mov x16, #0x108",
            "sub x16, x29, x16",
            "str x1, [x16]",
        ]
    );
    assert_eq!(
        lines(&func(0, 32, vec![Inst::LoadSlot(RA, 32)])),
        ["ldur x0, [x29, #-256]"]
    );
}

#[test]
fn inputs_are_sixteen_bytes_apart_above_the_saved_registers() {
    for (params, k, offset) in [(1, 1, 16), (2, 1, 32), (2, 2, 16), (3, 1, 48), (3, 3, 16)] {
        let f = func(params, 0, vec![Inst::LoadArg(RA, k)]);
        assert_eq!(lines(&f), [format!("ldr x0, [x29, #{offset}]")]);
    }
    let far = func(2100, 0, vec![Inst::LoadArg(RB, 1)]);
    assert_eq!(
        lines(&far),
        ["mov x16, #0x8340", "add x16, x29, x16", "ldr x1, [x16]"]
    );
}

#[test]
fn bad_slots_and_arguments_are_refused() {
    let err = |f: &Function| lower_function(f, &known()).unwrap_err();
    let f = func(1, 2, vec![Inst::LoadSlot(RA, 0)]);
    assert_eq!(err(&f), "slot 0 is outside 1..=2 in f");
    let f = func(1, 2, vec![Inst::StoreSlot(3, RA)]);
    assert_eq!(err(&f), "slot 3 is outside 1..=2 in f");
    let f = func(1, 2, vec![Inst::LoadArg(RA, 2)]);
    assert_eq!(err(&f), "argument 2 is outside 1..=1 in f");
    let f = func(1, 2, vec![Inst::LoadArg(RA, 0)]);
    assert_eq!(err(&f), "argument 0 is outside 1..=1 in f");
}

#[test]
fn constants_use_the_shortest_wide_move_sequence() {
    assert_eq!(one(Inst::Const(RA, 0)), ["mov x0, #0x0"]);
    assert_eq!(one(Inst::Const(RA, 1)), ["mov x0, #0x1"]);
    assert_eq!(one(Inst::Const(RA, -1)), ["mov x0, #0xffffffffffffffff"]);
    assert_eq!(one(Inst::Const(RA, 0x1234_0000)), ["mov x0, #0x12340000"]);
    assert_eq!(
        one(Inst::Const(RA, i64::MIN)),
        ["mov x0, #0x8000000000000000"]
    );
    assert_eq!(
        one(Inst::Const(RB, -0x1234_0001)),
        ["mov x1, #0xffffffffedcbffff"]
    );
    assert_eq!(
        one(Inst::Const(RA, 0x1234_5678_9abc_def0)),
        [
            "mov x0, #0xdef0",
            "movk x0, #0x9abc, lsl #16",
            "movk x0, #0x5678, lsl #32",
            "movk x0, #0x1234, lsl #48",
        ]
    );
    assert_eq!(
        one(Inst::Const(RB, 0xffff_ffff_2222_1111_u64 as i64)),
        ["mov x1, #0xffffffffffff1111", "movk x1, #0x2222, lsl #16"]
    );
    assert_eq!(
        one(Inst::Const(RA, 0x1_0000_0001)),
        ["mov x0, #0x1", "movk x0, #0x1, lsl #32"]
    );
}

#[test]
fn calls_drop_their_arguments_sixteen_bytes_each() {
    assert_eq!(
        one(Inst::Call("two".to_string())),
        ["bl two", "add sp, sp, #0x20"]
    );
    assert_eq!(one(Inst::Call("none".to_string())), ["bl none"]);
    let f = func(0, 0, vec![Inst::Call("nope".to_string())]);
    assert_eq!(
        lower_function(&f, &known()).unwrap_err(),
        "call to unknown function nope"
    );
    let many = HashMap::from([("many".to_string(), 300)]);
    let f = func(0, 0, vec![Inst::Call("many".to_string())]);
    let xs = lower_function(&f, &many).unwrap();
    let t: Vec<String> = xs.iter().skip(1).map(text).collect();
    assert_eq!(t, ["bl many", "mov x16, #0x12c0", "add sp, sp, x16"]);
}

#[test]
fn a_pushed_word_is_at_the_push_stride_above_the_stack_pointer() {
    // A push takes 16 bytes here, so the word below the top is 16 bytes up.
    let word = |r, k| func(0, 0, vec![Inst::PushedWord(r, k)]);
    assert_eq!(lines(&word(RA, 0)), ["mov x0, sp"]);
    assert_eq!(lines(&word(RA, 1)), ["mov x0, sp", "add x0, x0, #0x10"]);
    assert_eq!(lines(&word(RB, 3)), ["mov x1, sp", "add x1, x1, #0x30"]);
}

#[test]
fn the_stack_pointer_and_data_addresses() {
    assert_eq!(one(Inst::StackPointer(RA)), ["mov x0, sp"]);
    assert_eq!(
        one(Inst::AddressOf(RA, Data::Text(2))),
        ["adrp x0, text_2", "add x0, x0, :lo12:text_2"]
    );
    assert_eq!(
        one(Inst::AddressOf(RB, Data::Desc(1))),
        ["adrp x1, desc_1", "add x1, x1, :lo12:desc_1"]
    );
    assert_eq!(
        one(Inst::AddressOf(RA, Data::Global(Global::HeapNext))),
        ["adrp x0, heap_next", "add x0, x0, :lo12:heap_next"]
    );
}

#[test]
fn start_saves_the_entry_stack_pointer() {
    let mut f = func(0, 0, vec![]);
    f.name = "_start".to_string();
    assert_eq!(
        lines(&f),
        [
            "mov x9, sp",
            "adrp x10, entry_sp",
            "add x10, x10, :lo12:entry_sp",
            "str x9, [x10]",
        ]
    );
}

fn load(to: Reg, base: Reg, offset: i32) -> Inst {
    Inst::Load { to, base, offset }
}

#[test]
fn word_loads_and_stores_use_the_offset_when_it_fits() {
    assert_eq!(one(load(RA, RB, 8)), ["ldr x0, [x1, #8]"]);
    assert_eq!(one(load(RA, RB, 0)), ["ldr x0, [x1]"]);
    assert_eq!(one(load(RA, RB, 4)), ["ldur x0, [x1, #4]"]);
    assert_eq!(one(load(RA, RB, 32760)), ["ldr x0, [x1, #32760]"]);
    let store = Inst::Store {
        base: RA,
        offset: -8,
        from: RB,
    };
    assert_eq!(one(store), ["stur x1, [x0, #-8]"]);
}

#[test]
fn word_accesses_out_of_reach_go_through_x16() {
    assert_eq!(
        one(load(RA, RB, 300)),
        ["mov x16, #0x12c", "add x16, x1, x16", "ldr x0, [x16]"]
    );
    assert_eq!(
        one(load(RB, RA, -300)),
        ["mov x16, #0x12c", "sub x16, x0, x16", "ldr x1, [x16]"]
    );
    let store = Inst::Store {
        base: RB,
        offset: i32::MIN,
        from: RA,
    };
    assert_eq!(
        one(store),
        ["mov x16, #0x80000000", "sub x16, x1, x16", "str x0, [x16]"]
    );
}

#[test]
fn byte_loads_and_stores() {
    let lb = |offset| Inst::LoadByte {
        to: RB,
        base: RA,
        offset,
    };
    assert_eq!(one(lb(1)), ["ldrb w1, [x0, #1]"]);
    assert_eq!(one(lb(4095)), ["ldrb w1, [x0, #4095]"]);
    assert_eq!(one(lb(-256)), ["ldurb w1, [x0, #-256]"]);
    assert_eq!(
        one(lb(5000)),
        ["mov x16, #0x1388", "add x16, x0, x16", "ldrb w1, [x16]"]
    );
    assert_eq!(
        one(lb(-257)),
        ["mov x16, #0x101", "sub x16, x0, x16", "ldrb w1, [x16]"]
    );
    let sb = Inst::StoreByte {
        base: RB,
        offset: 0,
        from: RA,
    };
    assert_eq!(one(sb), ["strb w0, [x1]"]);
}

#[test]
fn integer_operations() {
    let ops = [
        (IntOp::Add, "add x0, x0, x1"),
        (IntOp::Sub, "sub x0, x0, x1"),
        (IntOp::And, "and x0, x0, x1"),
        (IntOp::Or, "orr x0, x0, x1"),
        (IntOp::Mul, "mul x0, x0, x1"),
        (IntOp::Div, "sdiv x0, x0, x1"),
    ];
    for (op, expected) in ops {
        assert_eq!(one(Inst::Int(op)), [expected]);
    }
    assert_eq!(
        one(Inst::Int(IntOp::Rem)),
        ["sdiv x9, x0, x1", "msub x0, x9, x1, x0"]
    );
}

#[test]
fn immediates_and_shifts() {
    assert_eq!(one(Inst::AddImm(RA, 5)), ["add x0, x0, #0x5"]);
    assert_eq!(one(Inst::AddImm(RB, -5)), ["sub x1, x1, #0x5"]);
    assert_eq!(one(Inst::AddImm(RA, 4095)), ["add x0, x0, #0xfff"]);
    assert_eq!(one(Inst::AddImm(RA, -4095)), ["sub x0, x0, #0xfff"]);
    assert_eq!(
        one(Inst::AddImm(RA, 4096)),
        ["mov x16, #0x1000", "add x0, x0, x16"]
    );
    assert_eq!(
        one(Inst::AddImm(RB, -4096)),
        ["mov x16, #0x1000", "sub x1, x1, x16"]
    );
    assert_eq!(
        one(Inst::AddImm(RA, i32::MIN)),
        ["mov x16, #0x80000000", "sub x0, x0, x16"]
    );
    assert_eq!(one(Inst::Shift(Shift::Left, 3)), ["lsl x0, x0, #3"]);
    assert_eq!(one(Inst::Shift(Shift::Right, 63)), ["asr x0, x0, #63"]);
    assert_eq!(one(Inst::Shift(Shift::RightLogical, 1)), ["lsr x0, x0, #1"]);
}

#[test]
fn comparisons_jump_and_set_for_every_condition() {
    assert_eq!(one(Inst::Compare), ["cmp x0, x1"]);
    let conds = [
        (Cond::Eq, "eq"),
        (Cond::Ne, "ne"),
        (Cond::Lt, "lt"),
        (Cond::Le, "le"),
        (Cond::Gt, "gt"),
        (Cond::Ge, "ge"),
    ];
    for (c, name) in conds {
        assert_eq!(
            one(Inst::JumpIf(c, Label(1))),
            [format!("b.{name} Lf_1")],
            "{name}"
        );
        assert_eq!(one(Inst::SetIf(c)), [format!("cset x0, {name}")], "{name}");
    }
    assert_eq!(one(Inst::Jump(Label(2))), ["b Lf_2"]);
    let f = func(0, 0, vec![Inst::Mark(Label(2)), Inst::Jump(Label(2))]);
    assert_eq!(lines(&f), ["Lf_2:", "b Lf_2"]);
}

#[test]
fn a_stack_check_compares_against_the_limit() {
    let check = |bytes| Inst::StackCheck {
        bytes,
        fail: Label(3),
    };
    let tail = [
        "adrp x10, stack_limit",
        "add x10, x10, :lo12:stack_limit",
        "ldr x10, [x10]",
        "cmp x9, x10",
        "b.cc Lf_3",
    ];
    let mut near = vec!["sub x9, sp, #0x40"];
    near.extend(tail);
    assert_eq!(one(check(64)), near);
    let mut far = vec!["mov x16, #0x1388", "sub x9, sp, x16"];
    far.extend(tail);
    assert_eq!(one(check(5000)), far);
}

#[test]
fn checked_numbers_branch_to_range_on_overflow() {
    let range = Label(4);
    assert_eq!(
        one(Inst::NumAdd { range }),
        ["adds x0, x0, x1", "b.vs Lf_4"]
    );
    assert_eq!(
        one(Inst::NumSub { range }),
        ["subs x0, x0, x1", "b.vs Lf_4"]
    );
    assert_eq!(one(Inst::NumNeg { range }), ["negs x0, x0", "b.vs Lf_4"]);
    assert_eq!(
        one(Inst::NumWhole),
        ["mov x9, #0x2710", "sdiv x10, x0, x9", "mul x0, x10, x9"]
    );
}

#[test]
fn mul_div_and_rem_call_their_helpers_and_dispatch_on_the_status() {
    let (zero, range) = (Label(1), Label(2));
    assert_eq!(
        one(Inst::NumMul { range }),
        ["bl arm64.multiply_number", "cbnz x9, Lf_2"]
    );
    assert_eq!(
        one(Inst::NumDiv { zero, range }),
        [
            "bl arm64.divide_number",
            "cmp x9, #0x2",
            "b.eq Lf_1",
            "cbnz x9, Lf_2"
        ]
    );
    assert_eq!(
        one(Inst::NumRem { zero }),
        ["bl arm64.remainder_number", "cbnz x9, Lf_1"]
    );
}

#[test]
fn a_system_instruction_lowers_to_its_system_call() {
    assert_eq!(
        lines(&func(0, 0, vec![Inst::System(Prim::Close)])),
        ["ldr x0, [sp], #16", "mov x8, #0x39", "svc #0x0"]
    );
}

#[test]
fn two_consecutive_systems_get_distinct_labels() {
    let f = func(
        0,
        0,
        vec![Inst::System(Prim::Map), Inst::System(Prim::Mode)],
    );
    let xs = lower_function(&f, &known()).unwrap();
    encode_all(&xs);
    let labels: Vec<&String> = xs
        .iter()
        .filter_map(|a| if let A::Label(l) = a { Some(l) } else { None })
        .collect();
    assert_eq!(labels.len(), 3, "the function label and one per primitive");
    assert!(labels[1] != labels[2], "{labels:?}");
}

#[test]
fn every_lowered_instruction_encodes() {
    let range = Label(1);
    let mut body = vec![Inst::Enter(40)];
    for r in [RA, RB] {
        body.extend([
            Inst::LoadSlot(r, 40),
            Inst::StoreSlot(33, r),
            Inst::LoadArg(r, 1),
            Inst::Const(r, i64::MIN),
            Inst::Const(r, 0x1234_5678_9abc_def0),
            Inst::Push(r),
            Inst::Pop(r),
            Inst::StackPointer(r),
            Inst::AddressOf(r, Data::Global(Global::InBuf)),
            Inst::AddImm(r, i32::MIN),
            Inst::AddImm(r, 7),
        ]);
        for base in [RA, RB] {
            for offset in [0, 4, 300, -300, 5000, i32::MAX, i32::MIN] {
                body.extend([
                    Inst::Load {
                        to: r,
                        base,
                        offset,
                    },
                    Inst::Store {
                        base,
                        offset,
                        from: r,
                    },
                    Inst::LoadByte {
                        to: r,
                        base,
                        offset,
                    },
                    Inst::StoreByte {
                        base,
                        offset,
                        from: r,
                    },
                ]);
            }
        }
    }
    body.extend([
        Inst::Mark(range),
        Inst::NumAdd { range },
        Inst::NumSub { range },
        Inst::NumNeg { range },
        Inst::NumWhole,
        Inst::Compare,
        Inst::JumpIf(Cond::Le, range),
        Inst::SetIf(Cond::Gt),
        Inst::StackCheck {
            bytes: 100_000,
            fail: range,
        },
        Inst::Call("two".to_string()),
        Inst::Return,
    ]);
    let f = func(2, 40, body);
    let xs = lower_function(&f, &known()).unwrap();
    encode_all(&xs);
}

#[test]
fn the_macos_switch_lowers_a_system_primitive_with_the_macos_shim() {
    let f = func(0, 0, vec![Inst::System(Prim::Fork)]);
    let mac = lower_function_for(Os::Macos, &f, &known()).unwrap();
    assert!(mac.contains(&A::LdrGot(R::X(16), Sym::Import("fork"))));
    // Linux is unchanged: `lower_function` is `lower_function_for(Os::Linux, ..)`.
    let linux = lower_function(&f, &known()).unwrap();
    assert_eq!(linux, lower_function_for(Os::Linux, &f, &known()).unwrap());
    assert_ne!(linux, mac);
}

#[test]
fn the_macos_imports_are_the_eighteen_of_b5_in_order_then_fstatat() {
    // The writer adds the leading `_`: `_exit` is libSystem's `__exit`.
    let want = [
        "write",
        "read",
        "mmap",
        "_exit",
        "getrlimit",
        "openat",
        "close",
        "fcntl",
        "fsync",
        "fstat",
        "fchmod",
        "renameat",
        "fork",
        "waitpid",
        "signal",
        "__error",
        "pthread_self",
        "pthread_get_stackaddr_np",
        // R1: appended, so no slot above moves.
        "fstatat",
    ];
    assert_eq!(macos::IMPORTS, want);
    // `macos_tests` pins only the length and two slots; the order is also pinned against the
    // design's own list of the eighteen, which was written apart from this constant.
    let design = include_str!("../../../docs/specs/2026-11-22-compiler-design.md");
    let listed: Vec<String> = want[..18].iter().map(|n| format!("`{n}`")).collect();
    assert!(
        design.contains(&listed.join(", ")),
        "the design's M11b shim list differs from IMPORTS"
    );
}

#[test]
fn moves_pushes_pops_and_lines() {
    assert_eq!(one(Inst::Move { to: RA, from: RB }), ["mov x0, x1"]);
    assert_eq!(one(Inst::Push(RA)), ["str x0, [sp, #-16]!"]);
    assert_eq!(one(Inst::Pop(RB)), ["ldr x1, [sp], #16"]);
    let xs = lower_function(&func(0, 0, vec![Inst::Line(7)]), &known()).unwrap();
    assert_eq!(xs[1], A::Comment("line 7".to_string()));
    assert_eq!(encode(&xs).unwrap().words, Vec::<u32>::new());
}
