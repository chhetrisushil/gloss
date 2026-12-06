use std::collections::{HashMap, HashSet};

use super::encode::encode;
use super::inst::{A, text};
use super::lower::lower_function;
use crate::ir::Reg::{A as RA, B as RB};
use crate::ir::{Function, Inst};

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
fn moves_pushes_pops_and_lines() {
    assert_eq!(one(Inst::Move { to: RA, from: RB }), ["mov x0, x1"]);
    assert_eq!(one(Inst::Push(RA)), ["str x0, [sp, #-16]!"]);
    assert_eq!(one(Inst::Pop(RB)), ["ldr x1, [sp], #16"]);
    let xs = lower_function(&func(0, 0, vec![Inst::Line(7)]), &known()).unwrap();
    assert_eq!(xs[1], A::Comment("line 7".to_string()));
    assert_eq!(encode(&xs).unwrap().words, Vec::<u32>::new());
}
