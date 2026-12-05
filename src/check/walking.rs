use std::collections::{BTreeMap, BTreeSet};

use super::Ctx;
use super::features::stmt_refs;
use super::narrow::{PathKey, Step, Walking, changed_path, list_path, may_equal, through_loops};
use crate::ast::stmt::{Stmt, StmtKind, Target};
use crate::ast::walk::blocks;
use crate::ast::{Expr, ExprKind, Line, print};
use crate::program::key;

/// For each feature of the whole program, by key: the tables (by key) it changes itself, and the
/// features (by key) it calls. Features have separate scopes, so only tables are shared.
pub struct Graph {
    changes: BTreeMap<String, BTreeSet<String>>,
    calls: BTreeMap<String, Vec<String>>,
}

/// The list variable or table, and its file, whose item `target` names, if it is one.
fn item_list(target: &Target) -> Option<(&str, Option<&str>)> {
    match target {
        Target::Item { of, .. } => match &**of {
            Target::Var(name) => Some((name, None)),
            Target::InFile { name, file } => Some((name, Some(file))),
            _ => None,
        },
        _ => None,
    }
}

/// The list a statement appends to, sets, clears or loads, or one of whose items it
/// replaces (`set item p of xs`, or a verb on `item p of xs`). Changing a field of a record
/// item changes the record, not the list, so it is not here.
/// It is the key of a table of the program, as written in unit `unit`; other lists are no one's
/// but their feature's.
fn restructures(ctx: &Ctx, unit: usize, kind: &StmtKind) -> Option<String> {
    let table = |name: &str, file: Option<&str>| ctx.table_key(unit, name, file);
    match kind {
        StmtKind::Set { target, .. }
        | StmtKind::Add { target, .. }
        | StmtKind::Subtract { target, .. }
        | StmtKind::Multiply { target, .. }
        | StmtKind::Divide { target, .. }
            if item_list(target).is_some() =>
        {
            item_list(target).and_then(|(name, file)| table(name, file))
        }
        StmtKind::Append {
            target: Target::Var(name),
            ..
        }
        | StmtKind::Set {
            target: Target::Var(name),
            ..
        } => table(name, None),
        StmtKind::Append {
            target: Target::InFile { name, file },
            ..
        }
        | StmtKind::Set {
            target: Target::InFile { name, file },
            ..
        } => table(name, Some(file)),
        StmtKind::Clear(name, file) | StmtKind::Load(name, file) => table(name, file.as_deref()),
        _ => None,
    }
}

impl Graph {
    /// The graph of every feature of every file of the program.
    pub(super) fn of(ctx: &Ctx) -> Graph {
        let mut graph = Graph {
            changes: BTreeMap::new(),
            calls: BTreeMap::new(),
        };
        for (unit, u) in ctx.units.iter().enumerate() {
            for f in u.program.features() {
                let name = key(u.path.as_deref(), &f.name);
                graph.collect(ctx, unit, &name, &f.body);
            }
        }
        graph
    }

    /// A bare name or `NAME of FILE` may be a feature taking no input, which runs it.
    fn collect(&mut self, ctx: &Ctx, unit: usize, name: &str, body: &[Stmt]) {
        for stmt in body {
            let own = self.changes.entry(name.to_string()).or_default();
            own.extend(restructures(ctx, unit, &stmt.kind));
            let mut refs = Vec::new();
            stmt_refs(ctx, unit, &stmt.kind, &mut refs);
            let calls = self.calls.entry(name.to_string()).or_default();
            calls.extend(refs.into_iter().map(|(k, _)| k));
            for b in blocks(&stmt.kind) {
                self.collect(ctx, unit, name, b);
            }
        }
    }

    /// The features from `from` down to one that changes the table `list`, if any.
    fn path(&self, from: &str, list: &str, seen: &mut BTreeSet<String>) -> Option<Vec<String>> {
        if !seen.insert(from.to_string()) {
            return None;
        }
        if self.changes.get(from).is_some_and(|s| s.contains(list)) {
            return Some(vec![from.to_string()]);
        }
        let next = self.calls.get(from)?;
        next.iter().find_map(|n| {
            let mut path = self.path(n, list, seen)?;
            path.insert(0, from.to_string());
            Some(path)
        })
    }
}

/// Rejects changes to a list inside a loop that walks it, directly or through calls. The graph
/// is of the whole program and is built once; this checks the current file.
pub fn check_walking(ctx: &mut Ctx, graph: &Graph) {
    let program = ctx.program;
    let bodies = program.features().map(|f| &f.body);
    for body in bodies.chain(program.tests().map(|t| &t.body)) {
        walk(ctx, graph, body, &mut Vec::new(), &mut Vec::new());
    }
}

/// The number of fields and items a target goes through from its variable.
fn depth(t: &Target) -> usize {
    match t {
        Target::Var(_) | Target::InFile { .. } => 0,
        Target::Field { of, .. } | Target::Item { of, .. } => 1 + depth(of),
    }
}

/// Whether changing `target` changes the list a loop walks at `walked`: the target is the
/// walked path or a prefix of it (so it replaces the list or something holding it), or it
/// replaces an item of the list (`set item p of W`; not an `append`, which adds inside an item).
/// A change further inside an item, or one through the loop variable, is not one.
/// A loop variable stands for any item of its list, so the target is compared by the list item
/// it reaches, through the loops around it (`aliases`); `walked` is resolved the same way.
fn conflicts(target: &Target, append: bool, walked: &PathKey, aliases: &Walking) -> bool {
    // Setting a loop variable itself is reported by the mutation check, once.
    if !append && matches!(target, Target::Var(name) if aliases.iter().any(|(v, _)| v == name)) {
        return false;
    }
    let cut = changed_path(target);
    let beyond = depth(target) - cut.steps.len();
    let at = through_loops(cut, aliases);
    if at.root != walked.root
        || !at
            .steps
            .iter()
            .zip(&walked.steps)
            .all(|(a, b)| may_equal(a, b))
    {
        return false;
    }
    // A path ending in a position without a key swallowed the steps below it, so a change
    // through the loop variable is at least one step deeper than it shows.
    let swallowed = usize::from(at.steps.last() == Some(&Step::Any));
    let deep = at.steps.len() + beyond + swallowed;
    deep <= walked.steps.len()
        || (!append && deep == walked.steps.len() + 1 && matches!(target, Target::Item { .. }))
}

/// The key of the table a walked path starts from: a bare name of this file, or the synthetic
/// root `NAME of FILE` of a table of another file.
fn walked_table(ctx: &Ctx, root: &str) -> Option<String> {
    match root.split_once(" of ") {
        Some((name, file)) => ctx.table_key(ctx.current, name, Some(file)),
        None => ctx.table_key(ctx.current, root, None),
    }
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
fn changes_walked(kind: &StmtKind, walked: &PathKey, aliases: &Walking) -> bool {
    match kind {
        StmtKind::Set { target, .. }
        | StmtKind::Add { target, .. }
        | StmtKind::Subtract { target, .. }
        | StmtKind::Multiply { target, .. }
        | StmtKind::Divide { target, .. } => conflicts(target, false, walked, aliases),
        StmtKind::Append { target, .. } => conflicts(target, true, walked, aliases),
        StmtKind::Clear(name, file) | StmtKind::Load(name, file) => {
            let (name, file) = (name.clone(), file.clone());
            let target = match file {
                None => Target::Var(name),
                Some(file) => Target::InFile { name, file },
            };
            conflicts(&target, false, walked, aliases)
        }
        _ => false,
    }
}

fn walk(
    ctx: &mut Ctx,
    graph: &Graph,
    body: &[Stmt],
    walked: &mut Vec<Walked>,
    aliases: &mut Walking,
) {
    for stmt in body {
        let mut refs = Vec::new();
        stmt_refs(ctx, ctx.current, &stmt.kind, &mut refs);
        let calls: Vec<String> = refs.into_iter().map(|(k, _)| k).collect();
        for (list, key, line) in walked.iter().rev() {
            let cause = if changes_walked(&stmt.kind, key, aliases) {
                Some(String::new())
            } else if key.steps.is_empty() {
                // Only a table is changed by a feature that is called; it is walked by its name.
                let table = walked_table(ctx, &key.root);
                calls.iter().find_map(|f| {
                    let path = graph.path(f, table.as_deref()?, &mut BTreeSet::new())?;
                    let shown: Vec<String> = path.iter().map(|k| ctx.shown(k)).collect();
                    let via = if shown.len() == 1 {
                        String::new()
                    } else {
                        format!(" (through {})", shown[1..].join(", "))
                    };
                    Some(format!(": {} changes it{via}", shown[0]))
                })
            } else {
                None
            };
            if let Some(cause) = cause {
                let msg =
                    format!("{list} cannot change while the loop on line {line} walks it{cause}");
                let d = ctx.error(stmt.line, msg);
                ctx.diags.push(d);
                break;
            }
        }
        for b in blocks(&stmt.kind) {
            let (before, aliased) = (walked.len(), aliases.len());
            if let StmtKind::ForEachIn { var, list, .. } = &stmt.kind {
                if let Some(key) = list_path(list) {
                    let resolved = through_loops(key.clone(), aliases);
                    walked.push((print::expr(bare(list)), resolved, stmt.line));
                    aliases.push((var.clone(), key));
                }
            }
            walk(ctx, graph, b, walked, aliases);
            walked.truncate(before);
            aliases.truncate(aliased);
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
    fn a_call_cycle_across_two_files_ends_the_search() {
        // pong (main) runs ping (a.gloss), which runs pong again: the search for who changes
        // `es` has to stop at the cycle, and still finds the change in pong.
        let main = format!(
            "use \"a.gloss\"\n{HEAD}feature start\n  load es\n  for each e in es\n    run ping of a.gloss\nfeature pong\n  run ping of a.gloss\n  append (E with amount 1) to es\n"
        );
        let a = "use \"main.gloss\"\nfeature ping\n  run pong of main.gloss\n";
        let folder = crate::program::folder::MemFolder::new(&[("a.gloss", a)]);
        let (ds, _) = crate::check_files("main.gloss", &main, &folder);
        let got: Vec<String> = ds.iter().map(|d| d.render()).collect();
        assert_eq!(
            got,
            [
                "line 8: run ping of a.gloss. es cannot change while the loop on line 7 walks it: ping of a.gloss changes it (through pong)."
            ]
        );
    }

    #[test]
    fn the_spec_tree_program_checks() {
        let tree = "record Node\n  value as number\n  left as Node or nothing\n  right as Node or nothing\n\nfeature insert\n  needs tree as Node or nothing, v as number\n  if tree is nothing\n    give Node with value v, left nothing, right nothing\n  set t to tree\n  if v is less than value of t\n    set left of t to insert with left of t, v\n  otherwise\n    set right of t to insert with right of t, v\n  give t\n\nfeature show_in_order\n  needs tree as Node or nothing\n  if tree is not nothing\n    run show_in_order with left of tree\n    show value of tree\n    run show_in_order with right of tree\n\nfeature start\n  set numbers to list of 5, 2, 8, 1, 9\n  set tree to nothing as Node\n  for each n in numbers\n    set tree to insert with tree, n\n  run show_in_order with tree\n";
        assert!(diags(tree).is_empty(), "{:?}", diags(tree));
    }

    #[test]
    fn a_change_reaching_a_walked_list_by_another_route_is_refused() {
        let grid = "feature start\n  set grid to list of (list of 1), (list of 2)\n";
        let msg = |w: &str, line: usize| {
            format!("{w} cannot change while the loop on line {line} walks it.")
        };
        // a1: x walks `row`, which is some item of grid.
        let all = diags(&format!(
            "{grid}  for each row in grid\n    for each x in row\n      append 9 to item 1 of grid\n"
        ));
        assert_eq!(all.len(), 1, "{all:?}");
        assert!(all[0].ends_with(&msg("row", 4)), "{all:?}");
        // a5: row may be item 1 of grid.
        let all = diags(&format!(
            "{grid}  for each row in grid\n    for each x in item 1 of grid\n      append 9 to row\n"
        ));
        assert_eq!(all.len(), 1, "{all:?}");
        assert!(all[0].ends_with(&msg("item 1 of grid", 4)), "{all:?}");
        // a11: the walked list is item 1; row ranges over every item.
        let all = diags(&format!(
            "{grid}  for each x in item 1 of grid\n    for each row in grid\n      append 9 to row\n"
        ));
        assert_eq!(all.len(), 1, "{all:?}");
        assert!(all[0].ends_with(&msg("item 1 of grid", 3)), "{all:?}");
        // b2: lines of o reached as lines of item 1 of orders.
        let orders = "record Line\n  qty as number\nrecord Order\n  lines as list of Line\nfeature start\n  set orders to list of (Order with lines (empty list of Line))\n  set l to Line with qty 1\n";
        let all = diags(&format!(
            "{orders}  for each o in orders\n    for each x in lines of o\n      append l to lines of item 1 of orders\n"
        ));
        assert_eq!(all.len(), 1, "{all:?}");
        assert!(all[0].ends_with(&msg("lines of o", 9)), "{all:?}");
    }

    #[test]
    fn changes_through_the_loop_variable_stay_allowed() {
        let all = walk_order(
            "  for each x in lines of order\n    add 1 to qty of x\n    set qty of x to 3\n",
        );
        assert!(all.is_empty(), "{all:?}");
        let grid = "feature start\n  set grid to list of (list of 1)\n  for each row in grid\n    for each x in row\n      show x\n    append 0 to row\n";
        assert!(diags(grid).is_empty(), "{:?}", diags(grid));
    }

    #[test]
    fn a_variable_position_may_be_the_walked_item() {
        let all = diags(
            "feature start\n  set grid to list of (list of 1), (list of 2)\n  set i to 1\n  for each n in item 1 of grid\n    set item i of grid to list of 5\n",
        );
        assert_eq!(
            all,
            [
                "line 5: set item i of grid to list of 5. item 1 of grid cannot change while the loop on line 4 walks it."
            ]
        );
    }

    #[test]
    fn a_zero_input_feature_that_changes_the_walked_table_is_refused() {
        let wipe = "feature wipe\n  clear es\n  give 1\n";
        let rerow = "feature rerow\n  set item 1 of es to E with amount 1\n  give 1\n";
        let msg = |f: &str, line: usize| {
            format!("es cannot change while the loop on line {line} walks it: {f} changes it.")
        };
        for (feature, body, shown) in [
            (
                wipe,
                "    set k to wipe\n    show amount of e\n",
                "set k to wipe",
            ),
            (wipe, "    if (wipe) is 1\n      show 1\n", "if (wipe) is 1"),
            (
                rerow,
                "    set k to rerow\n    show amount of e\n",
                "set k to rerow",
            ),
        ] {
            let name = if feature == wipe { "wipe" } else { "rerow" };
            let p = format!("{HEAD}{feature}feature start\n  load es\n  for each e in es\n{body}");
            let mut all = diags(&p);
            all.retain(|d| !d.contains(": warning:"));
            let line = 3 + feature.lines().count() + 3;
            assert_eq!(all.len(), 1, "{all:?}");
            assert!(
                all[0].contains(shown) && all[0].ends_with(&msg(name, line)),
                "{all:?}"
            );
        }
    }

    #[test]
    fn a_feature_reaching_a_changing_zero_input_feature_is_refused() {
        let p = format!(
            "{HEAD}feature wipe\n  clear es\n  give 1\nfeature outer\n  set k to wipe\nfeature start\n  load es\n  for each e in es\n    run outer\n"
        );
        let mut all = diags(&p);
        all.retain(|d| !d.contains(": warning:"));
        assert_eq!(
            all,
            [
                "line 12: run outer. es cannot change while the loop on line 11 walks it: outer changes it (through wipe)."
            ]
        );
    }

    /// The language forbids a variable or an input named like a feature, so `calls_in` never
    /// sees a shadowing name; the rejections are pinned here (T12 N3).
    #[test]
    fn a_name_cannot_shadow_a_zero_input_feature() {
        let f = "feature f\n  give 1\nfeature g\n";
        let input = format!("{f}  needs f as number\n  give f\nfeature start\n  show (g with 1)\n");
        assert_eq!(
            diags(&input),
            ["line 4: needs f as number. f is a feature; an input cannot reuse its name."]
        );
        let local = format!("{f}  set f to 1\n  give f\nfeature start\n  show g\n");
        assert_eq!(
            diags(&local),
            ["line 4: set f to 1. f is a feature; a variable cannot reuse its name."]
        );
    }
}
