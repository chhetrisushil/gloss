//! The macOS `_start` entry code (B12): dyld enters with `x0` = argc and `x1` = argv, and the code
//! builds the Linux-shaped block `EntrySp` points at: argc, argv, NULL, a NULL ending envp, and
//! a 0 `AT_NULL`.

use std::collections::HashMap;

use super::Os;
use super::encode::encode;
use super::inst::{A, text};
use super::lower::lower_function_for;
use crate::ir::Function;

fn start() -> Function {
    Function {
        name: "_start".to_string(),
        params: 0,
        slots: 0,
        body: vec![],
    }
}

fn entry() -> Vec<A> {
    let code = lower_function_for(Os::Macos, &start(), &HashMap::new()).unwrap();
    encode(&code).expect("the entry code must encode");
    code
}

#[test]
fn the_entry_code_builds_the_block_and_stores_it_in_entry_sp() {
    let lines: Vec<String> = entry().iter().map(text).collect();
    assert_eq!(
        lines,
        [
            "_start:",
            "add x9, x0, #0x4",
            "lsl x9, x9, #3",
            "add x9, x9, #0xf",
            "mov x10, #0xfffffffffffffff0",
            "and x9, x9, x10",
            "mov x11, sp",
            "sub x11, x11, x9",
            "mov sp, x11",
            "str x0, [x11]",
            "add x12, x11, #0x8",
            "mov x13, x1",
            "mov x14, x0",
            "_start_args:",
            "cbz x14, _start_args_done",
            "ldr x15, [x13]",
            "str x15, [x12]",
            "add x13, x13, #0x8",
            "add x12, x12, #0x8",
            "sub x14, x14, #0x1",
            "b _start_args",
            "_start_args_done:",
            "str xzr, [x12]",
            "str xzr, [x12, #8]",
            "str xzr, [x12, #16]",
            "adrp x10, entry_sp",
            "add x10, x10, :lo12:entry_sp",
            "str x11, [x10]",
        ]
    );
}
