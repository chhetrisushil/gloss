//! The variable pre-pass: each variable gets the type of its first `set` or `ask`, so a body can
//! read a variable above the line that sets it. Variables are typed in dependency order, each
//! statement once; a variable in a cycle of reads settles as unknown. Nothing is reported.

use std::collections::{HashMap, HashSet};

use super::Walk;
use crate::ast::stmt::{Stmt, StmtKind, Target};
use crate::ast::{Expr, Line};
use crate::check::narrow::{self, Checked};
use crate::check::{Ty, uses};

/// A loop around a first set: its variable, its list (none for a range, which makes numbers) and
/// the checks that held at the loop's head, where the list is read.
type Frame<'a> = (&'a str, Option<&'a Expr>, Checked);

/// The first `set` (a value) or `ask` (no value, text) of a variable, and the loops around it.
struct Def<'a> {
    name: &'a str,
    line: Line,
    value: Option<&'a Expr>,
    frames: Vec<Frame<'a>>,
    /// The checks that hold at the statement, for its value and for the lists of its loops.
    checked: Checked,
}

/// The loops around a statement that walk a path.
fn walking_of(frames: &[Frame]) -> narrow::Walking {
    let over = |(var, list, _): &Frame| narrow::alias(var, (*list)?);
    frames.iter().filter_map(over).collect()
}

impl Walk<'_, '_> {
    pub(super) fn type_variables(&mut self, body: &[Stmt]) {
        let mut defs = Vec::new();
        self.defs(
            body,
            &mut Vec::new(),
            &mut HashSet::new(),
            &mut defs,
            &self.checked,
        );
        for d in &defs {
            self.made_at.insert(d.name.into(), self.made.len());
            self.made.push((d.name.into(), Ty::Error, d.line));
            self.vars.insert(d.name.into(), Ty::Error);
        }
        let index: HashMap<&str, usize> =
            defs.iter().enumerate().map(|(i, d)| (d.name, i)).collect();
        // The defs each def reads; a loop's own variable is not one of them.
        let needs: Vec<Vec<usize>> = defs
            .iter()
            .map(|d| {
                let mut names = Vec::new();
                for e in d
                    .value
                    .into_iter()
                    .chain(d.frames.iter().filter_map(|f| f.1))
                {
                    uses::reads(e, &mut names);
                }
                let own = |n: &str| d.frames.iter().any(|f| f.0 == n);
                (names.into_iter())
                    .filter_map(|n| index.get(n).filter(|_| !own(n)).copied())
                    .collect()
            })
            .collect();
        // Depth first without recursion: 1 is being typed (a read of it is a cycle), 2 is typed.
        let mut state = vec![0u8; defs.len()];
        for root in 0..defs.len() {
            let mut stack = vec![(root, 0)];
            while let Some((i, at)) = stack.pop() {
                if at == 0 && std::mem::replace(&mut state[i], 1) != 0 {
                    continue;
                }
                if let Some(&j) = needs[i].get(at) {
                    stack.push((i, at + 1));
                    if state[j] == 0 {
                        stack.push((j, 0));
                    }
                } else {
                    self.resolve(&defs[i]);
                    state[i] = 2;
                }
            }
        }
    }

    /// The first `set` or `ask` of each name, in source order, with the loops around it.
    fn defs<'a>(
        &self,
        body: &'a [Stmt],
        frames: &mut Vec<Frame<'a>>,
        seen: &mut HashSet<&'a str>,
        out: &mut Vec<Def<'a>>,
        checked: &Checked,
    ) {
        let mut checked = checked.clone();
        let mut walking = walking_of(frames);
        for stmt in body {
            let mut add = |name: &'a str, value| {
                let known = self.ctx.declared_as(name).is_some() || self.vars.contains_key(name);
                if !known && !frames.iter().any(|f| f.0 == name) && seen.insert(name) {
                    let (line, frames) = (stmt.line, frames.clone());
                    let checked = checked.clone();
                    out.push(Def {
                        name,
                        line,
                        value,
                        frames,
                        checked,
                    });
                }
            };
            match &stmt.kind {
                StmtKind::Set {
                    target: Target::Var(name),
                    value,
                } => add(name, Some(value)),
                StmtKind::Ask { into, .. } => add(into, None),
                StmtKind::If {
                    branches,
                    otherwise,
                } => {
                    let conds: Vec<&Expr> = branches.iter().map(|(c, _)| c).collect();
                    let blocks = branches.iter().map(|(_, b)| b).chain(otherwise);
                    for (i, b) in blocks.enumerate() {
                        let inside = narrow::chain(&checked, &conds, i, true);
                        self.defs(b, frames, seen, out, &inside);
                    }
                }
                StmtKind::RepeatWhile { cond, body } => {
                    let mut inside = checked.entering(None, body, &mut walking);
                    inside.add(&narrow::facts(cond).when_true);
                    self.defs(body, frames, seen, out, &inside);
                }
                StmtKind::ForEachIn { var, list, body } => {
                    frames.push((var, Some(list), checked.clone()));
                    let inside = checked.entering(Some((var, Some(list))), body, &mut walking);
                    self.defs(body, frames, seen, out, &inside);
                    frames.pop();
                }
                StmtKind::ForEachRange { var, body, .. } => {
                    frames.push((var, None, checked.clone()));
                    let inside = checked.entering(Some((var, None)), body, &mut walking);
                    self.defs(body, frames, seen, out, &inside);
                    frames.pop();
                }
                _ => {}
            }
            checked.after(stmt, &mut walking);
        }
    }

    /// Types one def with its loop variables in scope and records the variable's type.
    fn resolve(&mut self, d: &Def) {
        let outer = std::mem::replace(&mut self.checked, d.checked.clone());
        let mut hidden = Vec::new();
        for (var, list, head) in &d.frames {
            self.checked = head.clone();
            let (var, list) = (*var, *list);
            let ty = list.map_or(Ty::Number, |l| self.quiet(l).item().unwrap_or(Ty::Error));
            hidden.push((var, self.vars.insert(var.into(), ty)));
        }
        self.checked = d.checked.clone();
        let ty = d.value.map_or(Ty::Text, |v| self.quiet(v)).norm();
        for (var, old) in hidden.into_iter().rev() {
            match old {
                Some(old) => self.vars.insert(var.into(), old),
                None => self.vars.remove(var),
            };
        }
        self.checked = outer;
        self.made[self.made_at[d.name]].1 = ty.clone();
        self.vars.insert(d.name.into(), ty);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn variables_that_read_each_other_settle_without_a_type_error() {
        let out = crate::check_source("feature start\n  set a to b\n  set b to a\n  show a, b\n");
        let said: Vec<String> = out.iter().map(|d| d.render()).collect();
        assert_eq!(
            said,
            [
                "line 2: set a to b. b may not have a value here; it is first set on line 3. Set it before this line."
            ]
        );
    }
}
