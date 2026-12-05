use std::collections::{BTreeMap, BTreeSet};

use super::Ctx;
use crate::ast::Line;
use crate::ast::stmt::{Stmt, StmtKind, Target};
use crate::ast::walk::{blocks, for_each_stmt};

/// Rejects a table that is saved but never loaded or cleared, and warns when a
/// `load` replaces rows appended earlier in the same block.
pub fn check_saving(ctx: &mut Ctx) {
    let program = ctx.program;
    let features: Vec<&[Stmt]> = program.features().map(|f| f.body.as_slice()).collect();
    // Only the executable's own features load: a test uses pretend files (M4), so a `load`
    // there would leave the built program stopping at its first `save` (failure 8). Any file
    // of the program may load a table, so the loads are those of every file, by table key.
    let mut loaded = BTreeSet::new();
    for (unit, u) in ctx.units.iter().enumerate() {
        for f in u.program.features() {
            loaded_in(ctx, unit, &f.body, &mut loaded);
        }
    }
    let mut reported = BTreeSet::new();
    let tests = program.tests().map(|t| t.body.as_slice());
    // A test body is left out of `unloaded_saves`: its tables start cleared (spec 9), and its
    // `save` never runs in the built program.
    for body in &features {
        unloaded_saves(ctx, body, &loaded, &mut reported);
    }
    for body in features.iter().copied().chain(tests) {
        load_after_append(ctx, body, &mut BTreeMap::new());
    }
}

/// The keys of the tables a body of unit `unit` loads or clears.
fn loaded_in(ctx: &Ctx, unit: usize, body: &[Stmt], out: &mut BTreeSet<String>) {
    for_each_stmt(body, &mut |stmt| {
        if let StmtKind::Load(t, file) | StmtKind::Clear(t, file) = &stmt.kind {
            out.extend(ctx.table_key(unit, t, file.as_deref()));
        }
    });
}

/// The key of the table a target starts from, when it names one.
fn appended_table(ctx: &Ctx, target: &Target) -> Option<String> {
    match target {
        Target::Var(name) => ctx.table_key(ctx.current, name, None),
        Target::InFile { name, file } => ctx.table_key(ctx.current, name, Some(file)),
        Target::Field { of, .. } | Target::Item { of, .. } => appended_table(ctx, of),
    }
}

fn unloaded_saves(
    ctx: &mut Ctx,
    body: &[Stmt],
    loaded: &BTreeSet<String>,
    reported: &mut BTreeSet<String>,
) {
    for stmt in body {
        if let StmtKind::Save(name, file) = &stmt.kind {
            let key = ctx.table_key(ctx.current, name, file.as_deref());
            if let Some(key) = key.filter(|k| !loaded.contains(k) && reported.insert(k.clone())) {
                let t = ctx.shown(&key);
                let msg = format!(
                    "{t} is saved here but nothing in this program loads it. Add load {t} before the first change, or clear {t} if you mean to start the file again"
                );
                let d = ctx.error(stmt.line, msg);
                ctx.diags.push(d);
            }
        }
        for b in blocks(&stmt.kind) {
            unloaded_saves(ctx, b, loaded, reported);
        }
    }
}

/// `appended` is shared with the blocks inside `body`, so an append anywhere earlier in the
/// feature counts, including one inside an if or a loop.
fn load_after_append(ctx: &mut Ctx, body: &[Stmt], appended: &mut BTreeMap<String, Line>) {
    for stmt in body {
        match &stmt.kind {
            StmtKind::Append { target, .. } => {
                if let Some(key) = appended_table(ctx, target) {
                    appended.entry(key).or_insert(stmt.line);
                }
            }
            StmtKind::Load(t, file) => {
                let key = ctx.table_key(ctx.current, t, file.as_deref());
                if let Some((key, line)) = key.and_then(|k| Some((k.clone(), appended.remove(&k)?)))
                {
                    let msg = format!(
                        "load {} replaces the rows appended on line {line}",
                        ctx.shown(&key)
                    );
                    let d = ctx.warning(stmt.line, msg);
                    ctx.diags.push(d);
                }
            }
            // After a `save` the appended rows are on file, so a later `load` does not lose them.
            StmtKind::Clear(t, file) | StmtKind::Save(t, file) => {
                let key = ctx.table_key(ctx.current, t, file.as_deref());
                let _ = key.map(|k| appended.remove(&k));
            }
            _ => {}
        }
        blocks(&stmt.kind)
            .into_iter()
            .for_each(|b| load_after_append(ctx, b, appended));
    }
}

#[cfg(test)]
mod tests {
    const HEAD: &str = "record E\n  amount as number\ntable es of E in \"e.csv\"\n";

    fn diags(s: &str) -> Vec<String> {
        crate::check_source(s).iter().map(|d| d.render()).collect()
    }

    #[test]
    fn saving() {
        assert_eq!(
            diags(&format!("{HEAD}feature start\n  save es\n")),
            [
                "line 5: save es. es is saved here but nothing in this program loads it. Add load es before the first change, or clear es if you mean to start the file again."
            ]
        );
        assert_eq!(
            diags(&format!(
                "{HEAD}table fs of E in \"f.csv\"\nfeature start\n  load fs\n  save es\n"
            )),
            [
                "line 7: save es. es is saved here but nothing in this program loads it. Add load es before the first change, or clear es if you mean to start the file again."
            ]
        );
        assert_eq!(
            diags(&format!(
                "{HEAD}feature start\n  append (E with amount 1) to es\n  load es\n  save es\n"
            )),
            ["line 6: warning: load es. load es replaces the rows appended on line 5."]
        );
        let warns = |body: &str| diags(&format!("{HEAD}feature start\n{body}  save es\n"));
        let msg = "line 7: warning: load es. load es replaces the rows appended on line 6.";
        let inside_if = "  if 1 is 1\n    append (E with amount 1) to es\n  load es\n";
        assert_eq!(
            warns(inside_if),
            ["line 7: warning: load es. load es replaces the rows appended on line 6."]
        );
        let in_loop = "  for each i from 1 to 2\n    append (E with amount i) to es\n  load es\n";
        assert_eq!(warns(in_loop), [msg]);
        let load_inside = "  append (E with amount 1) to es\n  if 1 is 1\n    load es\n";
        assert_eq!(warns(load_inside).len(), 1);
        assert!(
            diags(&format!(
                "{HEAD}feature start\n  clear es\n  append (E with amount 1) to es\n  save es\n"
            ))
            .is_empty()
        );
    }

    #[test]
    fn a_load_in_a_test_does_not_count_for_a_save_in_a_feature() {
        let only_in_test = format!("{HEAD}feature start\n  save es\ntest \"t\"\n  load es\n");
        assert_eq!(
            diags(&only_in_test),
            [
                "line 5: save es. es is saved here but nothing in this program loads it. Add load es before the first change, or clear es if you mean to start the file again."
            ]
        );
        let in_feature =
            format!("{HEAD}feature start\n  load es\n  save es\ntest \"t\"\n  load es\n");
        assert!(diags(&in_feature).is_empty());
    }

    #[test]
    fn a_save_between_the_append_and_the_load_silences_the_warning() {
        let body = |mid: &str| {
            format!(
                "{HEAD}table fs of E in \"f.csv\"\nfeature start\n  load fs\n  save fs\n  clear es\n  save es\n  append (E with amount 1) to es\n{mid}  load es\n  save es\n"
            )
        };
        assert!(diags(&body("  save es\n")).is_empty());
        // A save of another table does not.
        assert_eq!(diags(&body("  save fs\n")).len(), 1);
        assert_eq!(diags(&body("")).len(), 1);
        // The same in a test, where the pattern is common.
        let in_test = format!(
            "{HEAD}feature start\n  clear es\n  save es\ntest \"t\"\n  append (E with amount 1) to es\n  save es\n  load es\n"
        );
        assert!(diags(&in_test).is_empty());
    }

    #[test]
    fn a_save_in_a_test_needs_no_load_in_a_feature() {
        // Spec 9: a table in a test counts as cleared, and a test never runs in the built program.
        let p = format!("{HEAD}feature start\n  show 1\ntest \"t\"\n  save es\n  load es\n");
        assert!(diags(&p).is_empty());
        // A load in a test still does not count for a save in a feature.
        let p = format!("{HEAD}feature start\n  save es\ntest \"t\"\n  save es\n  load es\n");
        assert_eq!(diags(&p).len(), 1);
    }

    #[test]
    fn loading_a_list_only_gets_the_load_error() {
        let p = "feature start\n  set mine to list of 1\n  append 2 to mine\n  load mine\n  show mine\n";
        assert_eq!(
            diags(p),
            ["line 4: load mine. load works on tables; mine is a list of number."]
        );
    }
}
