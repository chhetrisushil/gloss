use std::collections::HashMap;

use super::Os;
use super::encode::{DataRef, RefKind};
use super::lower::lower_function_for;
use super::macos_program::assemble;
use super::program::patch_at;
use crate::ir::Module;
use crate::runtime::{routines, stack_init_from_top};
use crate::target::Sym;

fn small_module() -> Module {
    let (_, checked) = crate::check_program("feature start\n  show 1 + 2\n");
    let c = checked.unwrap();
    crate::lower::lower(c.program(), &c.types, c.src()).unwrap()
}

#[test]
fn the_assembled_routines_have_one_stack_init_and_it_is_the_one_from_the_top() {
    let m = small_module();
    let a = assemble(&m).unwrap();
    let named: Vec<_> = a
        .routines
        .iter()
        .filter(|r| r.name == "stack_init")
        .collect();
    assert_eq!(named.len(), 1);
    let params: HashMap<String, u32> = m
        .functions
        .iter()
        .map(|f| (f.name.clone(), f.params))
        .collect();
    let lowered = |f| lower_function_for(Os::Macos, &f, &params).unwrap();
    assert_eq!(named[0].code, lowered(stack_init_from_top()));
    let linux = routines()
        .into_iter()
        .find(|f| f.name == "stack_init")
        .unwrap();
    assert_ne!(named[0].code, lowered(linux));
}

#[test]
fn patching_measures_the_page_from_the_code_start_it_is_given() {
    let refs = [DataRef {
        at: 0,
        kind: RefKind::Page21,
        sym: Sym::Text(0),
    }];
    // The code at 0x1_0000_4000 and the target on the next page: one page up.
    let mut words = [0x9000_0000u32];
    patch_at(&mut words, &refs, 0x1_0000_4000, |_| Ok(0x1_0000_5008)).unwrap();
    assert_eq!(words, [0x9000_0000 | 1 << 29]);
}
