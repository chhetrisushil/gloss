use std::collections::{BTreeMap, BTreeSet};

use super::Ctx;
use super::narrow::{PathKey, changed_path, list_path, may_equal};
use crate::ast::stmt::{Stmt, StmtKind, Target};
use crate::ast::walk::{self, blocks};
use crate::ast::{Expr, ExprKind, Line, print};
use crate::diag::Diagnostic;

/// For each feature: the tables it changes itself, and the features it calls.
/// Features have separate scopes, so only tables are shared between them.
struct Graph<'a> {
    tables: BTreeSet<&'a str>,
    changes: BTreeMap<&'a str, BTreeSet<&'a str>>,
    calls: BTreeMap<&'a str, Vec<&'a str>>,
}

/// The list variable whose item `target` names, if it is one.
fn item_list(target: &Target) -> Option<&str> {
    match target {
        Target::Item { of, .. } => match &**of {
            Target::Var(name) => Some(name),
            _ => None,
        },
        _ => None,
    }
}

/// The list a statement appends to, sets, clears or loads, or one of whose items it
/// replaces (`set item p of xs`, or a verb on `item p of xs`). Changing a field of a record
/// item changes the record, not the list, so it is not here.
fn restructures(kind: &StmtKind) -> Option<&str> {
    match kind {
        StmtKind::Set { target, .. }
        | StmtKind::Add { target, .. }
        | StmtKind::Subtract { target, .. }
        | StmtKind::Multiply { target, .. }
        | StmtKind::Divide { target, .. }
            if item_list(target).is_some() =>
        {
            item_list(target)
        }
        StmtKind::Append {
            target: Target::Var(name),
            ..
        }
        | StmtKind::Clear(name)
        | StmtKind::Load(name)
        | StmtKind::Set {
            target: Target::Var(name),
            ..
        } => Some(name),
        _ => None,
    }
}

/// Every feature a statement runs or an expression of it calls, not looking inside blocks.
pub(super) fn called<'a>(kind: &'a StmtKind, out: &mut Vec<&'a str>) {
    if let StmtKind::Run { feature, .. } = kind {
        out.push(feature);
    }
    walk::for_each_expr_of(kind, &mut |e| {
        if let ExprKind::Call { feature, .. } = &e.kind {
            out.push(feature);
        }
    });
}

impl<'a> Graph<'a> {
    fn collect(&mut self, name: &'a str, body: &'a [Stmt]) {
        for stmt in body {
            let own = self.changes.entry(name).or_default();
            own.extend(restructures(&stmt.kind).filter(|n| self.tables.contains(n)));
            called(&stmt.kind, self.calls.entry(name).or_default());
            for b in blocks(&stmt.kind) {
                self.collect(name, b);
            }
        }
    }

    /// The features from `from` down to one that changes `list`, if any.
    fn path(
        &self,
        from: &'a str,
        list: &str,
        seen: &mut BTreeSet<&'a str>,
    ) -> Option<Vec<&'a str>> {
        if !seen.insert(from) {
            return None;
        }
        if self.changes.get(from).is_some_and(|s| s.contains(list)) {
            return Some(vec![from]);
        }
        let next = self.calls.get(from)?;
        next.iter().find_map(|n| {
            let mut path = self.path(n, list, seen)?;
            path.insert(0, from);
            Some(path)
        })
    }
}

/// Rejects changes to a list inside a loop that walks it, directly or through calls.
pub fn check_walking(ctx: &mut Ctx) {
    let program = ctx.program;
    let mut graph = Graph {
        tables: program.tables().map(|t| t.name.as_str()).collect(),
        changes: BTreeMap::new(),
        calls: BTreeMap::new(),
    };
    for f in program.features() {
        graph.collect(&f.name, &f.body);
    }
    let bodies = program.features().map(|f| &f.body);
    for body in bodies.chain(program.tests().map(|t| &t.body)) {
        walk(ctx, &graph, body, &mut Vec::new());
    }
}

/// The number of fields and items a target goes through from its variable.
fn depth(t: &Target) -> usize {
    match t {
        Target::Var(_) => 0,
        Target::Field { of, .. } | Target::Item { of, .. } => 1 + depth(of),
    }
}

/// Whether changing `target` changes the list a loop walks at `walked`: the target is the
/// walked path or a prefix of it (so it replaces the list or something holding it), or it
/// replaces an item of the list (`set item p of W`; not an `append`, which adds inside an item).
/// A change further inside an item, or one through the loop variable, is not one.
fn conflicts(target: &Target, append: bool, walked: &PathKey) -> bool {
    let at = changed_path(target);
    if at.root != walked.root
        || !at
            .steps
            .iter()
            .zip(&walked.steps)
            .all(|(a, b)| may_equal(a, b))
    {
        return false;
    }
    let deep = depth(target);
    deep <= walked.steps.len()
        || (!append && deep == walked.steps.len() + 1 && matches!(target, Target::Item { .. }))
}

/// A loop in progress: the list it walks as printed, as a path, and the loop's line.
type Walked = (String, PathKey, Line);

/// The list expression without the parentheses around it, as a message names it.
fn bare(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Paren(inner) => bare(inner),
        _ => e,
    }
}

/// Whether a statement replaces, appends to, clears or loads the walked list, or replaces one
/// of its items.
fn changes_walked(kind: &StmtKind, walked: &PathKey) -> bool {
    match kind {
        StmtKind::Set { target, .. }
        | StmtKind::Add { target, .. }
        | StmtKind::Subtract { target, .. }
        | StmtKind::Multiply { target, .. }
        | StmtKind::Divide { target, .. } => conflicts(target, false, walked),
        StmtKind::Append { target, .. } => conflicts(target, true, walked),
        StmtKind::Clear(name) | StmtKind::Load(name) => {
            conflicts(&Target::Var(name.clone()), false, walked)
        }
        _ => false,
    }
}

fn walk(ctx: &mut Ctx, graph: &Graph, body: &[Stmt], walked: &mut Vec<Walked>) {
    for stmt in body {
        let mut runs = Vec::new();
        called(&stmt.kind, &mut runs);
        for (list, key, line) in walked.iter().rev() {
            let cause = if changes_walked(&stmt.kind, key) {
                Some(String::new())
            } else if key.steps.is_empty() {
                // Only a table is changed by a feature that is called; it is walked by its name.
                runs.iter().find_map(|f| {
                    let path = graph.path(f, &key.root, &mut BTreeSet::new())?;
                    let through = &path[1..];
                    let via = if through.is_empty() {
                        String::new()
                    } else {
                        format!(" (through {})", through.join(", "))
                    };
                    Some(format!(": {} changes it{via}", path[0]))
                })
            } else {
                None
            };
            if let Some(cause) = cause {
                let msg =
                    format!("{list} cannot change while the loop on line {line} walks it{cause}");
                ctx.diags.push(Diagnostic::error(ctx.src, stmt.line, msg));
                break;
            }
        }
        for b in blocks(&stmt.kind) {
            let before = walked.len();
            if let StmtKind::ForEachIn { list, .. } = &stmt.kind {
                if let Some(key) = list_path(list) {
                    walked.push((print::expr(bare(list)), key, stmt.line));
                }
            }
            walk(ctx, graph, b, walked);
            walked.truncate(before);
        }
    }
}

#[cfg(test)]
mod tests {
    const HEAD: &str = "record E\n  amount as number\ntable es of E in \"e.csv\"\n";

    fn diags(s: &str) -> Vec<String> {
        crate::check_source(s).iter().map(|d| d.render()).collect()
    }

    #[test]
    fn walking() {
        let p = format!(
            "{HEAD}feature start\n  load es\n  for each e in es\n    run add_one\n  save es\nfeature add_one\n  run put\nfeature put\n  append (E with amount 1) to es\n"
        );
        assert_eq!(
            diags(&p),
            [
                "line 7: run add_one. es cannot change while the loop on line 6 walks it: add_one changes it (through put)."
            ]
        );
    }
    #[test]
    fn walking_a_local_list() {
        let p = "feature start\n  set ns to list of 1\n  for each n in ns\n    append 2 to ns\n    show n\n";
        assert_eq!(
            diags(p),
            ["line 4: append 2 to ns. ns cannot change while the loop on line 3 walks it."]
        );
    }
    #[test]
    fn walking_through_parentheses() {
        let p = "feature start\n  set ns to list of 1\n  for each n in (ns)\n    append 2 to ns\n    show n\n";
        assert_eq!(
            diags(p),
            ["line 4: append 2 to ns. ns cannot change while the loop on line 3 walks it."]
        );
    }
    #[test]
    fn replacing_an_item_of_the_walked_list_is_refused() {
        let p = "feature start\n  set ns to list of 1, 2\n  for each n in ns\n    set item 1 of ns to 5\n    add 1 to item 2 of ns\n";
        assert_eq!(
            diags(p),
            [
                "line 4: set item 1 of ns to 5. ns cannot change while the loop on line 3 walks it.",
                "line 5: add 1 to item 2 of ns. ns cannot change while the loop on line 3 walks it."
            ]
        );
    }
    #[test]
    fn replacing_an_item_through_a_called_feature_is_refused() {
        let p = format!(
            "{HEAD}feature start\n  for each e in es\n    run put\nfeature put\n  set item 1 of es to E with amount 1\n"
        );
        assert_eq!(
            diags(&p),
            [
                "line 6: run put. es cannot change while the loop on line 5 walks it: put changes it."
            ]
        );
    }
    #[test]
    fn changing_a_field_of_an_item_is_allowed() {
        let p = "record E\n  amount as number\n\nfeature start\n  set es to list of (E with amount 1)\n  for each e in es\n    add 1 to amount of item 1 of es\n    add 1 to amount of e\n";
        assert!(diags(p).is_empty());
    }
    #[test]
    fn a_callee_changing_its_own_local_list_is_fine() {
        let p = "feature start\n  set items to list of 1\n  for each n in items\n    run helper\n    show n\nfeature helper\n  set items to list of 2\n  show items\n";
        assert!(diags(p).is_empty());
    }
    #[test]
    fn a_call_in_an_item_position_counts() {
        let p = format!(
            "{HEAD}feature start\n  set xs to list of 1\n  for each e in es\n    set item (bump with 1) of xs to 1\nfeature bump\n  needs n as number\n  append (E with amount 1) to es\n  give n\n"
        );
        assert_eq!(
            diags(&p),
            [
                "line 7: set item (bump with 1) of xs to 1. es cannot change while the loop on line 6 walks it: bump changes it."
            ]
        );
    }
    const ORDER: &str = "record Line\n  qty as number\nrecord Order\n  title as text\n  lines as list of Line\nfeature start\n  set order to Order with title \"a\", lines (empty list of Line)\n  set o2 to order\n  set l to Line with qty 2\n";
    /// The errors of `ORDER` followed by `rest`; warnings about unused variables are left out.
    fn walk_order(rest: &str) -> Vec<String> {
        let mut all = diags(&format!("{ORDER}{rest}"));
        all.retain(|d| !d.contains(": warning:"));
        all
    }
    #[test]
    fn a_walked_path_cannot_change() {
        let walk = |body: &str| walk_order(&format!("  for each x in lines of order\n{body}"));
        let msg = "lines of order cannot change while the loop on line 10 walks it.";
        for (change, shown) in [
            ("set order to o2", "set order to o2"),
            ("append l to lines of order", "append l to lines of order"),
            (
                "set lines of order to empty list of Line",
                "set lines of order to empty list of Line",
            ),
        ] {
            assert_eq!(
                walk(&format!("    {change}\n")),
                [format!("line 11: {shown}. {msg}")]
            );
        }
        // Not a prefix of the walked path: another field of the same record.
        assert!(walk("    set title of order to \"x\"\n").is_empty());
    }
    #[test]
    fn changes_inside_an_item_are_allowed() {
        let walk = |body: &str| walk_order(&format!("  for each x in lines of order\n{body}"));
        assert!(
            walk("    add 1 to qty of x\n    add 1 to qty of item 1 of lines of order\n")
                .is_empty()
        );
        let msg = "lines of order cannot change while the loop on line 10 walks it.";
        assert_eq!(
            walk("    set item 1 of lines of order to l\n"),
            [format!("line 11: set item 1 of lines of order to l. {msg}")]
        );
    }
    #[test]
    fn a_path_append_counts_as_a_change_to_the_walked_list() {
        let grid = "feature start\n  set grid to list of (list of 1), (list of 2)\n";
        let all = diags(&format!(
            "{grid}  for each n in item 1 of grid\n    append 3 to item 1 of grid\n    append 4 to item 2 of grid\n"
        ));
        assert_eq!(
            all,
            [
                "line 4: append 3 to item 1 of grid. item 1 of grid cannot change while the loop on line 3 walks it."
            ]
        );
        let all = diags(&format!(
            "{grid}  for each n in item 1 of grid\n    set item 1 of grid to list of 5\n"
        ));
        assert_eq!(all.len(), 1, "{all:?}");
    }
    #[test]
    fn the_spec_tree_program_checks() {
        let tree = "record Node\n  value as number\n  left as Node or nothing\n  right as Node or nothing\n\nfeature insert\n  needs tree as Node or nothing, v as number\n  if tree is nothing\n    give Node with value v, left nothing, right nothing\n  set t to tree\n  if v is less than value of t\n    set left of t to insert with left of t, v\n  otherwise\n    set right of t to insert with right of t, v\n  give t\n\nfeature show_in_order\n  needs tree as Node or nothing\n  if tree is not nothing\n    run show_in_order with left of tree\n    show value of tree\n    run show_in_order with right of tree\n\nfeature start\n  set numbers to list of 5, 2, 8, 1, 9\n  set tree to nothing as Node\n  for each n in numbers\n    set tree to insert with tree, n\n  run show_in_order with tree\n";
        assert!(diags(tree).is_empty(), "{:?}", diags(tree));
    }
}
