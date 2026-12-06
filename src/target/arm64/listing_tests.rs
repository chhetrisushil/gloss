//! Tests of the arm64 assembly listing.

use super::inst::{A, text};
use super::listing::*;
use super::program::assemble;
use crate::ir::{Cond, Function, Inst, Label, Module};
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
