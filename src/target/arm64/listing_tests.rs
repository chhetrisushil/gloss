//! Tests of the arm64 assembly listing.

use super::inst::{A, R, text};
use super::listing::*;
use super::program::{Assembled, Assembly, assemble};
use crate::ir::{Cond, Function, Inst, Label, Module, Reg};
use crate::target::Sym;
use crate::target::listing::{Item, Ref};

fn module(src: &str) -> Module {
    let (_, checked) = crate::check_program(src);
    let c = checked.unwrap();
    crate::lower::lower(c.program(), &c.types, c.src()).unwrap()
}

fn shaped(params: u32, slots: u32, body: Vec<Inst>) -> Vec<Item> {
    let f = Function {
        name: "f".to_string(),
        params,
        slots,
        body,
    };
    let m = Module {
        functions: vec![f],
        texts: vec![],
        descs: vec![],
        table_records: vec![],
    };
    listing(&assemble(&m).unwrap(), &m).unwrap().remove(0).items
}

fn refs_of(items: &[Item], prefix: &str) -> Vec<Ref> {
    items
        .iter()
        .find_map(|i| match i {
            Item::Inst { text, refs } if text.starts_with(prefix) => Some(refs.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no instruction {prefix}"))
}

#[test]
fn the_listing_has_one_instruction_per_assembled_instruction() {
    let m = module(
        "feature start\n  for each i from 1 to 3\n    if i is 2\n      show \"two\"\n    otherwise\n      show i\n",
    );
    let a = assemble(&m).unwrap();
    let routines = listing(&a, &m).unwrap();
    assert_eq!(routines.len(), a.routines.len());
    for (r, asm) in routines.iter().zip(&a.routines) {
        let got: Vec<String> = r
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Inst { text, .. } => Some(text.replace(".L", &format!("L{}_", r.name))),
                _ => None,
            })
            .collect();
        let want: Vec<String> = asm
            .code
            .iter()
            .filter(|x| !matches!(x, A::Label(_) | A::Comment(_)))
            .map(text)
            .collect();
        assert_eq!(got, want, "routine {}", r.name);
    }
}

#[test]
fn line_markers_labels_and_jumps() {
    let items = shaped(
        0,
        0,
        vec![
            Inst::Line(3),
            Inst::Mark(Label(1)),
            Inst::Jump(Label(1)),
            Inst::Compare,
            Inst::JumpIf(Cond::Eq, Label(1)),
        ],
    );
    let at = items.iter().position(|i| *i == Item::Line(3)).unwrap();
    assert_eq!(
        items[at + 1],
        Item::Label {
            text: ".L1".to_string(),
            local: Some(1)
        }
    );
    assert_eq!(
        items[at + 2],
        Item::Inst {
            text: "b .L1".to_string(),
            refs: vec![Ref::Jump(1)]
        }
    );
    assert_eq!(refs_of(&items, "b.eq .L1"), vec![Ref::Jump(1)]);
    assert!(
        !items
            .iter()
            .any(|i| matches!(i, Item::Label { text, .. } if text == "f"))
    );
}

fn empty(functions: Vec<Function>) -> Module {
    Module {
        functions,
        texts: vec![],
        descs: vec![],
        table_records: vec![],
    }
}

/// The refs of each instruction of routine `f`, which has `params` and `slots`.
fn memory_refs(params: u32, slots: u32, code: Vec<A>) -> Vec<Vec<Ref>> {
    let m = empty(vec![Function {
        name: "f".to_string(),
        params,
        slots,
        body: vec![],
    }]);
    let mut all = vec![A::Label("f".to_string())];
    all.extend(code);
    let a = Assembly {
        routines: vec![Assembled {
            name: "f".to_string(),
            code: all,
        }],
    };
    listing(&a, &m)
        .unwrap()
        .remove(0)
        .items
        .into_iter()
        .filter_map(|i| match i {
            Item::Inst { refs, .. } => Some(refs),
            _ => None,
        })
        .collect()
}

const FP: R = R::X(29);

#[test]
fn slot_and_input_refs() {
    let items = shaped(
        2,
        3,
        vec![
            Inst::LoadSlot(Reg::A, 2),
            Inst::LoadArg(Reg::A, 1),
            Inst::Return,
        ],
    );
    // A negative offset is the unscaled `ldur`.
    assert_eq!(refs_of(&items, "ldur x0, [x29, #-16]"), vec![Ref::Slot(2)]);
    assert_eq!(refs_of(&items, "ldr x0, [x29, #32]"), vec![Ref::Input(1)]);
    // The saved `b` word, `[x29, #-32]`, is not a slot.
    assert_eq!(refs_of(&items, "ldur x1, [x29, #-32]"), vec![]);
}

#[test]
fn slot_and_input_bounds() {
    let load = |o| A::Ldr(R::X(0), FP, o);
    let got = memory_refs(
        2,
        3,
        vec![
            load(-8),  // first slot
            load(-24), // last slot
            load(-32), // saved b
            load(-4),  // misaligned
            load(0),   // saved x29
            load(8),   // saved x30
            load(16),  // input 2
            load(32),  // input 1
            load(48),  // past the inputs
            load(24),  // misaligned for an input
        ],
    );
    let none: Vec<Ref> = vec![];
    assert_eq!(
        got,
        vec![
            vec![Ref::Slot(1)],
            vec![Ref::Slot(3)],
            none.clone(),
            none.clone(),
            none.clone(),
            none.clone(),
            vec![Ref::Input(2)],
            vec![Ref::Input(1)],
            none.clone(),
            none,
        ]
    );
}

#[test]
fn only_the_frame_pointer_and_memory_forms_have_refs() {
    let got = memory_refs(
        1,
        1,
        vec![
            A::Ldr(R::X(0), R::X(1), -8),
            A::Ldr(R::X(0), R::Sp, 16),
            A::Ldrb(R::X(0), FP, -8),
            A::Strb(R::X(0), FP, 16),
            A::Str(R::X(0), FP, -8),
            A::AddI(R::X(0), FP, 8),
        ],
    );
    assert_eq!(
        got,
        vec![
            vec![],
            vec![],
            vec![Ref::Slot(1)],
            vec![Ref::Input(1)],
            vec![Ref::Slot(1)],
            vec![]
        ]
    );
}

#[test]
fn a_text_address_is_commented_on_its_add_and_not_its_adrp() {
    let got = memory_refs(
        0,
        0,
        vec![
            A::Adrp(R::X(0), Sym::Text(3)),
            A::AddLo(R::X(0), R::X(0), Sym::Text(3)),
            A::Adrp(R::X(0), Sym::Desc(3)),
            A::AddLo(R::X(0), R::X(0), Sym::Desc(3)),
        ],
    );
    assert_eq!(got, vec![vec![], vec![Ref::Text(3)], vec![], vec![]]);
}

#[test]
fn a_system_call_names_the_number_in_x8() {
    let m = module("feature start\n  show 1\n");
    let routines = listing(&assemble(&m).unwrap(), &m).unwrap();
    let svcs: Vec<&Vec<Ref>> = routines
        .iter()
        .flat_map(|r| &r.items)
        .filter_map(|i| match i {
            Item::Inst { text, refs } if text == "svc #0x0" => Some(refs),
            _ => None,
        })
        .collect();
    assert!(!svcs.is_empty());
    assert!(
        svcs.iter()
            .all(|r| matches!(r.as_slice(), [Ref::System(_)]))
    );
    assert!(svcs.contains(&&vec![Ref::System("write")]));
    assert!(svcs.contains(&&vec![Ref::System("exit_group")]));
}

#[test]
fn a_system_call_without_a_known_number_is_an_error() {
    let a = Assembly {
        routines: vec![Assembled {
            name: "f".to_string(),
            code: vec![A::Label("f".to_string()), A::Svc],
        }],
    };
    assert!(
        listing(&a, &empty(vec![]))
            .unwrap_err()
            .contains("has no name")
    );
}

#[test]
fn compare_and_branch_on_zero_are_renamed_and_calls_are_not() {
    let got = memory_refs(
        0,
        0,
        vec![
            A::Cbz(R::X(0), "Lf_4".to_string()),
            A::Cbnz(R::X(0), "Lg_4".to_string()),
            A::Bl("Lf_4".to_string()),
        ],
    );
    assert_eq!(got, vec![vec![Ref::Jump(4)], vec![], vec![]]);
    let m = module("feature start\n  show 1\n");
    let routines = listing(&assemble(&m).unwrap(), &m).unwrap();
    let calls: Vec<&String> = routines
        .iter()
        .flat_map(|r| &r.items)
        .filter_map(|i| match i {
            Item::Inst { text, .. } if text.starts_with("bl ") => Some(text),
            _ => None,
        })
        .collect();
    assert!(!calls.is_empty());
    assert!(calls.iter().all(|t| !t.starts_with("bl .L")));
}

#[test]
fn helper_labels_stay_as_they_are() {
    let m = module("feature start\n  show 1\n");
    let routines = listing(&assemble(&m).unwrap(), &m).unwrap();
    let labels: Vec<&Item> = routines
        .iter()
        .filter(|r| r.name.starts_with("arm64."))
        .flat_map(|r| &r.items)
        .filter(|i| matches!(i, Item::Label { .. }))
        .collect();
    assert!(!labels.is_empty());
    assert!(
        labels
            .iter()
            .all(|i| matches!(i, Item::Label { local: None, .. }))
    );
}

#[test]
fn a_libsystem_call_is_named_on_its_blr() {
    let m = module("feature start\n  show 1\n");
    let a = crate::target::arm64::macos_program::assemble(&m).unwrap();
    let routines = listing(&a, &m).unwrap();
    let calls: Vec<&Vec<Ref>> = routines
        .iter()
        .flat_map(|r| &r.items)
        .filter_map(|i| match i {
            Item::Inst { text, refs } if text == "blr x16" => Some(refs),
            _ => None,
        })
        .collect();
    assert!(!calls.is_empty());
    assert!(calls.iter().all(|r| matches!(r[..], [Ref::Import(_)])));
    assert!(calls.iter().any(|r| r[..] == [Ref::Import("write")]));
}

#[test]
fn an_adrp_into_any_register_drops_the_pending_import() {
    for reg in [10, 16] {
        let a = Assembly {
            routines: vec![Assembled {
                name: "f".to_string(),
                code: vec![
                    A::Label("f".to_string()),
                    A::LdrGot(R::X(16), Sym::Import("write")),
                    A::Adrp(R::X(reg), Sym::Import("read")),
                    A::Blr(R::X(16)),
                ],
            }],
        };
        let err = listing(&a, &empty(vec![])).unwrap_err();
        assert!(err.contains("blr x16 in f has no import"), "x{reg}: {err}");
    }
}

#[test]
fn an_unknown_comment_is_an_error() {
    let a = Assembly {
        routines: vec![Assembled {
            name: "f".to_string(),
            code: vec![A::Label("f".to_string()), A::Comment("hi".to_string())],
        }],
    };
    assert!(
        listing(&a, &empty(vec![]))
            .unwrap_err()
            .contains("unexpected comment")
    );
}
