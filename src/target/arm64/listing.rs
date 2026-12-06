//! The arm64 assembly as a target-neutral listing.

use super::inst::{A, text};
use super::program::Assembly;
use crate::ir::Module;
use crate::target::listing::{Item, Ref, Routine};

/// The routine's own label `L<name>_<n>` as its number `n`.
pub(super) fn local(name: &str, label: &str) -> Option<u32> {
    let digits = label
        .strip_prefix('L')?
        .strip_prefix(name)?
        .strip_prefix('_')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// A branch target, `.L<n>` when it is the routine's own label; calls name routines.
fn operand(name: &str, label: &str) -> String {
    match local(name, label) {
        Some(n) => format!(".L{n}"),
        None => label.to_string(),
    }
}

pub fn listing(a: &Assembly, _m: &Module) -> Result<Vec<Routine>, String> {
    let mut out = Vec::new();
    for r in &a.routines {
        let mut items = Vec::new();
        for (i, x) in r.code.iter().enumerate() {
            match x {
                A::Comment(c) => {
                    let n = c.strip_prefix("line ").and_then(|n| n.parse().ok());
                    items.push(Item::Line(
                        n.ok_or_else(|| format!("unexpected comment {c:?}"))?,
                    ));
                }
                A::Label(_) if i == 0 => {}
                A::Label(l) => items.push(match local(&r.name, l) {
                    Some(n) => Item::Label {
                        text: format!(".L{n}"),
                        local: Some(n),
                    },
                    None => Item::Label {
                        text: l.clone(),
                        local: None,
                    },
                }),
                A::B(l) => items.push(jump(&r.name, l, A::B)),
                A::Bcc(c, l) => items.push(jump(&r.name, l, |l| A::Bcc(*c, l))),
                A::Cbz(g, l) => items.push(jump(&r.name, l, |l| A::Cbz(*g, l))),
                A::Cbnz(g, l) => items.push(jump(&r.name, l, |l| A::Cbnz(*g, l))),
                x => items.push(Item::Inst {
                    text: text(x),
                    refs: Vec::new(),
                }),
            }
        }
        out.push(Routine {
            name: r.name.clone(),
            items,
        });
    }
    Ok(out)
}

fn jump(name: &str, label: &str, make: impl Fn(String) -> A) -> Item {
    Item::Inst {
        text: text(&make(operand(name, label))),
        refs: local(name, label).map(Ref::Jump).into_iter().collect(),
    }
}
