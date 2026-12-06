//! The arm64 assembly as a target-neutral listing.

use super::inst::{A, R, text};
use super::linux::syscall_name;
use super::program::Assembly;
use crate::ir::Module;
use crate::target::Sym;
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

pub fn listing(a: &Assembly, m: &Module) -> Result<Vec<Routine>, String> {
    let mut out = Vec::new();
    for r in &a.routines {
        let mut items = Vec::new();
        // Helpers have no IR function, so no slots or inputs.
        let (slots, params) = m
            .functions
            .iter()
            .find(|f| f.name == r.name)
            .map_or((0, 0), |f| (i64::from(f.slots), i64::from(f.params)));
        // The system call number, known from a `mov x8, #N` that nothing has touched since.
        let mut x8: Option<i64> = None;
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
                x => {
                    match x {
                        A::MovZ(R::X(8), v, s) => x8 = Some(i64::from(*v) << s),
                        A::MovK(R::X(8), v, s) => {
                            x8 = x8.map(|n| (n & !(0xffff << s)) | i64::from(*v) << s);
                        }
                        // The `svc` itself reads the number below.
                        A::Svc => {}
                        _ => x8 = None,
                    }
                    let mut refs: Vec<Ref> = frame_ref(x, slots, params).into_iter().collect();
                    // The `add` completes the address, so it carries the comment.
                    if let A::AddLo(_, _, Sym::Text(k)) = x {
                        refs.push(Ref::Text(*k));
                    }
                    if matches!(x, A::Svc) {
                        let name = x8
                            .take()
                            .and_then(syscall_name)
                            .ok_or_else(|| format!("svc in {} has no name", r.name))?;
                        refs.push(Ref::System(name));
                    }
                    items.push(Item::Inst {
                        text: text(x),
                        refs,
                    });
                }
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

/// Slot `k` is `[x29, #-8k]`; argument `k` of `p` is `[x29, #16+16(p-k)]`. The saved `b` word
/// below the slots is neither.
fn frame_ref(x: &A, slots: i64, params: i64) -> Option<Ref> {
    let d = match x {
        A::Ldr(_, R::X(29), d)
        | A::Str(_, R::X(29), d)
        | A::Ldrb(_, R::X(29), d)
        | A::Strb(_, R::X(29), d) => i64::from(*d),
        _ => return None,
    };
    if d < 0 && d % 8 == 0 && (1..=slots).contains(&(-d / 8)) {
        Some(Ref::Slot((-d / 8) as u32))
    } else if d >= 16 && (d - 16) % 16 == 0 && (1..=params).contains(&(params - (d - 16) / 16)) {
        Some(Ref::Input((params - (d - 16) / 16) as u32))
    } else {
        None
    }
}
