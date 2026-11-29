//! The leak check: what it reports at an exit with status 0.

use super::{Faults, Files, Outcome, run_checked};
use crate::ir::{Function, Inst, Inst::*, Module, Prim, Reg::A};

/// `_start` with `slots` slots, running `body`, then exiting with `status`.
fn program(slots: u32, body: Vec<Inst>, status: i64) -> Module {
    let mut code = vec![Enter(slots)];
    code.extend(body);
    code.extend([Const(A, status), Push(A), System(Prim::Exit)]);
    let called: Vec<String> = code
        .iter()
        .filter_map(|i| {
            if let Call(n) = i {
                Some(n.clone())
            } else {
                None
            }
        })
        .collect();
    let mut m = Module::default();
    let start = Function {
        name: "_start".into(),
        params: 0,
        slots,
        body: code,
    };
    m.functions.push(start);
    crate::runtime::add_reachable(&mut m, &called);
    m
}

/// Makes a block with the runtime's `alloc`, keeping it in `slot`.
fn alloc(slot: u32) -> Vec<Inst> {
    let size = [Const(A, 16), Push(A), Const(A, 0), Push(A)];
    let call = [Call("alloc".into()), StoreSlot(slot, A)];
    size.into_iter().chain(call).collect()
}

/// Gives the block in `slot` back with the runtime's `free`.
fn free(slot: u32) -> Vec<Inst> {
    vec![LoadSlot(A, slot), Push(A), Call("free".into())]
}

fn checked(m: &Module, files: &mut Files) -> Outcome {
    run_checked(m, "_start", b"", &[], Faults::default(), files)
}

fn heap_of(slots: u32, body: Vec<Inst>, status: i64) -> (i32, Option<String>) {
    let o = checked(&program(slots, body, status), &mut Files::default());
    (o.status, o.heap)
}

#[test]
fn a_program_that_frees_everything_passes() {
    let body = [alloc(1), alloc(2), free(2), free(1)].concat();
    assert_eq!(heap_of(2, body, 0), (0, None));
}

#[test]
fn a_leaked_block_is_reported() {
    let body = [alloc(1), alloc(2), free(2)].concat();
    let want = "heap check: 1 blocks leaked, 0 freed while still held";
    assert_eq!(heap_of(2, body, 0), (0, Some(want.to_string())));
}

#[test]
fn a_block_freed_twice_is_reported() {
    let body = [alloc(1), free(1), free(1)].concat();
    let want = "heap check: 0 blocks leaked, 1 freed while still held";
    assert_eq!(heap_of(1, body, 0), (0, Some(want.to_string())));
    // A leak and a double free in one program do not cancel out.
    let body = [alloc(1), alloc(2), free(1), free(1)].concat();
    let want = "heap check: 1 blocks leaked, 1 freed while still held";
    assert_eq!(heap_of(2, body, 0), (0, Some(want.to_string())));
}

#[test]
fn a_failing_run_is_not_checked() {
    assert_eq!(heap_of(1, alloc(1), 2), (2, None));
}
