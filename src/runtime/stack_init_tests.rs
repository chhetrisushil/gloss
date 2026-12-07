//! `stack_init_from_top` (B11, B12): the macOS `stack_init`, which asks the system for the stack
//! top instead of walking the entry stack.

use super::core::{routines, stack_init_from_top};
use crate::ir::Reg::{A, B};
use crate::ir::{Data, Global, Inst::*, Module, Prim};

#[test]
fn stack_init_from_top_is_named_stack_init_and_takes_no_parameters() {
    let f = stack_init_from_top();
    assert_eq!((f.name.as_str(), f.params), ("stack_init", 0));
}

#[test]
fn it_calls_stack_limit_with_the_size_then_the_top_and_stores_the_limit() {
    let f = stack_init_from_top();
    assert_eq!(
        f.body,
        [
            Enter(1),
            System(Prim::StackTop),
            StoreSlot(1, A),
            System(Prim::StackSize),
            // `stack_limit(size, top)`: argument 1 is pushed first.
            Push(A),
            LoadSlot(A, 1),
            Push(A),
            Call("stack_limit".to_string()),
            AddressOf(B, Data::Global(Global::StackLimit)),
            Store {
                base: B,
                offset: 0,
                from: A
            },
            Const(A, 0),
            Return,
        ]
    );
}

#[test]
fn the_linux_routines_are_unchanged_and_do_not_include_it() {
    let names: Vec<String> = routines().into_iter().map(|f| f.name).collect();
    assert_eq!(names.iter().filter(|n| *n == "stack_init").count(), 1);
    let linux = routines().into_iter().find(|f| f.name == "stack_init");
    assert_ne!(linux.unwrap().body, stack_init_from_top().body);
}

#[test]
#[should_panic(expected = "StackTop is not modelled")]
fn irsim_refuses_it() {
    let m = Module {
        functions: vec![stack_init_from_top()],
        ..Module::default()
    };
    crate::irsim::call(&m, "stack_init", &[]);
}
