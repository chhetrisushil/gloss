//! Checks over names and paths (spec section 17, "Checked before use"): which paths a
//! condition proves are not nothing, and where those checks hold.

use std::collections::BTreeMap;

use super::{Ctx, Ty};
use crate::ast::print;
use crate::ast::{CompareOp, Expr, ExprKind};

/// One step from a root: a field, or an item whose position is kept as `print::expr` writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Field(String),
    Item(String),
}

/// A name and the fields and items reached from it, such as `next of c`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathKey {
    pub root: String,
    pub steps: Vec<Step>,
}

/// The path an expression names, however it is written, or `None` for a call, a table or a
/// built value. The root is not checked to be a variable here; `key_of` does that.
pub(crate) fn path_of(e: &Expr) -> Option<PathKey> {
    let extend = |of: &Expr, step: Step| {
        let mut key = path_of(of)?;
        key.steps.push(step);
        Some(key)
    };
    match &e.kind {
        ExprKind::Name(root) => Some(PathKey {
            root: root.clone(),
            steps: vec![],
        }),
        ExprKind::Paren(inner) => path_of(inner),
        ExprKind::FieldOf { field, of } => extend(of, Step::Field(field.clone())),
        // Only a number or a name keeps its meaning as a position.
        ExprKind::ItemOf { position, of } => match position.kind {
            ExprKind::Number(_) | ExprKind::Name(_) => {
                extend(of, Step::Item(print::expr(position)))
            }
            _ => None,
        },
        _ => None,
    }
}

/// The path of `e` when it is rooted at a variable, an input or a loop variable.
pub(crate) fn key_of(e: &Expr, vars: &BTreeMap<String, Ty>) -> Option<PathKey> {
    path_of(e).filter(|k| vars.contains_key(&k.root))
}

/// The paths that are not nothing when a condition is true, and when it is false.
#[derive(Default)]
pub(crate) struct Facts {
    pub when_true: Vec<PathKey>,
    pub when_false: Vec<PathKey>,
}

pub(crate) fn facts(cond: &Expr) -> Facts {
    match &cond.kind {
        ExprKind::Paren(inner) => facts(inner),
        ExprKind::Not(inner) => {
            let f = facts(inner);
            Facts {
                when_true: f.when_false,
                when_false: f.when_true,
            }
        }
        // Every part holds when the whole does; when it fails, nothing is known.
        ExprKind::And(parts) => Facts {
            when_true: parts.iter().flat_map(|p| facts(p).when_true).collect(),
            when_false: Vec::new(),
        },
        ExprKind::Compare { op, left, right } => {
            let bare = |x: &Expr| matches!(x.kind, ExprKind::Nothing(_));
            let value = match (bare(left), bare(right)) {
                (false, true) => left,
                (true, false) => right,
                _ => return Facts::default(),
            };
            let keys: Vec<PathKey> = path_of(value).into_iter().collect();
            match op {
                CompareOp::IsNot => Facts {
                    when_true: keys,
                    ..Facts::default()
                },
                CompareOp::Is => Facts {
                    when_false: keys,
                    ..Facts::default()
                },
                _ => Facts::default(),
            }
        }
        _ => Facts::default(),
    }
}

/// The paths checked at one point of a walk.
#[derive(Clone, Default)]
pub struct Checked(Vec<PathKey>);

impl Checked {
    pub(crate) fn holds(&self, key: &PathKey) -> bool {
        self.0.contains(key)
    }

    pub(crate) fn add(&mut self, keys: &[PathKey]) {
        self.0.extend_from_slice(keys);
    }
}

/// A read of `T or nothing` at a checked path has type `T`; it is recorded in `narrowed` so
/// lowering reads through it.
pub(crate) fn read(
    ctx: &mut Ctx,
    checked: &Checked,
    vars: &BTreeMap<String, Ty>,
    e: &Expr,
    ty: Ty,
) -> Ty {
    match ty {
        Ty::Maybe(inner) if key_of(e, vars).is_some_and(|k| checked.holds(&k)) => {
            ctx.narrowed.insert(e.id);
            *inner
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Source;

    #[test]
    fn the_linked_list_checks_and_its_reads_are_recorded() {
        let text = "record Cell\n  value as number\n  next as Cell or nothing\n\nfeature start\n  set head to nothing as Cell\n  set head to Cell with value 3, next head\n  set head to Cell with value 2, next head\n  set c to head\n  repeat while c is not nothing\n    show value of c\n    set c to next of c\n  show c\n";
        let src = Source::new(text);
        let program = crate::parse_source(&src).unwrap();
        let info = crate::check::check(&program, &src).types.expect("checks");
        let mut reads = Vec::new();
        for f in program.features() {
            crate::ast::walk::for_each_stmt(&f.body, &mut |s| {
                crate::ast::walk::for_each_expr_of(&s.kind, &mut |e| {
                    if matches!(&e.kind, ExprKind::Name(n) if n == "c") {
                        reads.push(e.id);
                    }
                });
            });
        }
        // The loop test, `value of c`, `next of c` and the last `show c`.
        let narrowed: Vec<bool> = reads.iter().map(|id| info.narrowed.contains(id)).collect();
        assert_eq!(narrowed, [false, true, true, false]);
        let cell = Ty::Record("Cell".into());
        let at = |i: usize| info.expr_types[reads[i].0 as usize].clone();
        assert_eq!((at(1), at(2)), (Some(cell.clone()), Some(cell.clone())));
        assert_eq!(at(0), Some(Ty::Maybe(Box::new(cell))));
    }
}
