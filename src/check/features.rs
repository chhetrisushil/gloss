use std::collections::{BTreeMap, HashMap, HashSet};

use super::expr::report;
use super::uses::{self, Exits};
use super::{Ctx, FeatureInfo, Ty, order, stmt};
use crate::ast::program::FeatureDecl;
use crate::ast::stmt::{Stmt, StmtKind};
use crate::ast::walk::{for_each_expr_of, for_each_stmt};
use crate::ast::{Expr, ExprKind, Line, print};
use crate::program::key;

/// The declared inputs of a feature with their types.
pub fn inputs_of(ctx: &Ctx, f: &FeatureDecl) -> Vec<(String, Ty)> {
    f.needs
        .iter()
        .map(|n| (n.name.clone(), ctx.ty_here(&n.ty)))
        .collect()
}

/// What every feature gives. A result starts as `Error`, meaning "being worked out".
/// Features are worked out callees first, so a feature that calls another (or uses it by
/// name) sees its final result; features that call each other are worked out as a group,
/// typing their bodies silently until nothing changes. A feature can be used before it is
/// declared, or call itself.
pub fn infer_results(ctx: &mut Ctx) -> BTreeMap<String, Ty> {
    let (units, current) = (ctx.units, ctx.current);
    // Every feature of every file, with its key, in load order.
    let mut features: Vec<(usize, &FeatureDecl)> = Vec::new();
    for (u, unit) in units.iter().enumerate() {
        features.extend(unit.program.features().map(|f| (u, f)));
    }
    let keys: Vec<String> = (features.iter())
        .map(|(u, f)| key(units[*u].path.as_deref(), &f.name))
        .collect();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for (i, k) in keys.iter().enumerate() {
        at.entry(k.as_str()).or_insert(i);
    }
    let edges: Vec<Vec<usize>> = features
        .iter()
        .map(|(u, f)| {
            let refs = feature_refs(ctx, *u, &f.body);
            let mut to: Vec<usize> = (refs.iter())
                .filter_map(|(k, _)| at.get(k.as_str()).copied())
                .collect();
            to.sort_unstable();
            to.dedup();
            to
        })
        .collect();
    let mut results: BTreeMap<String, Ty> = keys.iter().map(|k| (k.clone(), Ty::Error)).collect();
    // The passes below are silent. They type a call as it is known so far, which can be a
    // narrower type than the final one, so their marks may not hold. Only the final pass in
    // `check_bodies` keeps its marks.
    let (boxed, narrowed) = (ctx.boxed.clone(), ctx.narrowed.clone());
    for group in order::components(&edges) {
        let cyclic = group.len() > 1 || edges[group[0]].contains(&group[0]);
        // Every changing pass changes at least one result. A result changes at most twice
        // by growing (`Error`, then `T`, then `T or nothing`) and otherwise only by moving to
        // an earlier give's type, at most once per give. So `2 * features + gives` passes can
        // change something; two more see no change and cover features with no give.
        let gives: usize = group.iter().map(|&i| gives_in(&features[i].1.body)).sum();
        let passes = if cyclic {
            2 * group.len() + gives + 2
        } else {
            1
        };
        let mut converged = false;
        for _ in 0..passes {
            let mut changed = false;
            for &i in &group {
                let (u, f) = features[i];
                ctx.set_current(u);
                let kept = ctx.diags.len();
                let inputs = inputs_of(ctx, f);
                let checked =
                    stmt::check_body(ctx, &results, &inputs, &f.body, false, &mut Vec::new());
                ctx.diags.truncate(kept);
                changed |=
                    results.insert(keys[i].clone(), checked.result.clone()) != Some(checked.result);
            }
            if !changed || !cyclic {
                converged = true;
                break;
            }
        }
        debug_assert!(converged, "feature results did not settle");
    }
    (ctx.boxed, ctx.narrowed) = (boxed, narrowed);
    ctx.set_current(current);
    results
}

/// The text a reference to a feature is written as: `NAME`, or `NAME of FILE`.
pub fn written(feature: &str, file: Option<&str>) -> String {
    match file {
        None => feature.to_string(),
        Some(file) => format!("{feature} of {file}"),
    }
}

/// The key of a feature named in file `from`, written with `file` or not, when it names a used
/// file or this one. No message: the checks of P11 word a refusal.
pub(super) fn feature_key(
    ctx: &Ctx,
    from: usize,
    name: &str,
    file: Option<&str>,
) -> Option<String> {
    let unit = match file {
        None => from,
        Some(p) => ctx.unit_used(from, p)?,
    };
    Some(key(ctx.units[unit].path.as_deref(), name))
}

/// Every key in a body that can make it depend on a feature's result: features it runs or
/// calls, and any name that may be a feature used as a value, nested blocks included. The
/// flag is true for a name used as a value, which may not be a feature at all.
fn feature_refs(ctx: &Ctx, from: usize, body: &[Stmt]) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for_each_stmt(body, &mut |stmt| stmt_refs(ctx, from, &stmt.kind, &mut out));
    out
}

/// The one walk of who calls whom: the keys of the features a statement runs or an expression
/// of it calls, as written in unit `from`, not looking inside blocks. The flag is true for a
/// name used as a value, which may not be a feature at all (a name that is no feature has no
/// key, so it is harmless).
pub(super) fn stmt_refs(ctx: &Ctx, from: usize, kind: &StmtKind, out: &mut Vec<(String, bool)>) {
    if let StmtKind::Run { feature, file, .. } = kind {
        out.extend(feature_key(ctx, from, feature, file.as_deref()).map(|k| (k, false)));
    }
    for_each_expr_of(kind, &mut |e| match &e.kind {
        ExprKind::Call { feature, file, .. } => {
            out.extend(feature_key(ctx, from, feature, file.as_deref()).map(|k| (k, false)));
        }
        ExprKind::Name(name) => out.extend(feature_key(ctx, from, name, None).map(|k| (k, true))),
        ExprKind::InFile { name, file } => {
            out.extend(feature_key(ctx, from, name, Some(file)).map(|k| (k, true)));
        }
        _ => {}
    });
}

/// How many give statements a body holds, nested ones included.
fn gives_in(body: &[Stmt]) -> usize {
    let mut gives = 0;
    for_each_stmt(body, &mut |s| {
        gives += usize::from(matches!(s.kind, StmtKind::Give(_)))
    });
    gives
}

/// Reports a feature whose result is still unknown with nothing else wrong.
pub fn check_result(ctx: &mut Ctx, f: &FeatureDecl, checked: &FeatureInfo, kept: usize) {
    // A cycle is reported even beside unrelated errors, unless a give already has its own.
    // A feature merely waiting on a broken one is not in a cycle; the broken one reports itself.
    let only_nothing = checked.gives.iter().all(|(_, t)| *t == Ty::NothingLit);
    let unknown = !only_nothing
        && (checked.cycle || (checked.result == Ty::Error && ctx.diags.len() == kept));
    if unknown && reaches_itself(ctx, &ctx.own_key(&f.name)) {
        let name = &f.name;
        let msg =
            format!("cannot work out what {name} gives; add a give that does not call {name}");
        let d = ctx.error(f.line, msg);
        ctx.diags.push(d);
    }
}

/// True when the feature under `name` can call itself, directly or through other features, in
/// any file. Any call counts, not only those in gives, because a give can use a value set
/// from a call. A name used as a value calls a feature that takes no input.
fn reaches_itself(ctx: &Ctx, name: &str) -> bool {
    let mut todo = vec![name.to_string()];
    let mut seen = HashSet::new();
    while let Some(current) = todo.pop() {
        let Some((unit, feature)) = ctx.feature_by_key(&current) else {
            continue;
        };
        for (next, by_name) in feature_refs(ctx, unit, &feature.body) {
            let Some((_, callee)) = ctx.feature_by_key(&next) else {
                continue;
            };
            if by_name && !callee.needs.is_empty() {
                continue;
            }
            if next == name {
                return true;
            }
            if seen.insert(next.clone()) {
                todo.push(next);
            }
        }
    }
    false
}

/// Checks the gives of one feature: `start` has none, they agree, and every path reaches one.
pub fn check_gives(ctx: &mut Ctx, f: &FeatureDecl, checked: &FeatureInfo) {
    let view = ctx.view();
    let in_main = ctx.current == 0;
    let mut error = |line, msg: String| {
        let d = ctx.error(line, msg);
        ctx.diags.push(d);
    };
    if f.name == "start" {
        // In a used file the one message is that start belongs in the main file.
        if !in_main {
            return;
        }
        for (line, _) in &checked.gives {
            error(
                *line,
                "start cannot give a value; it is where the program begins".into(),
            );
        }
        return;
    }
    let strip = |t: &Ty| match t {
        Ty::Maybe(inner) => (**inner).clone(),
        _ => t.clone(),
    };
    let mut known = checked
        .gives
        .iter()
        .filter(|(_, t)| !matches!(t, Ty::Error | Ty::NothingLit));
    if let Some((first, want)) = known.next() {
        // `nothing` and `T or nothing` agree with `T`, in any order.
        let same = |t: &Ty| strip(t) == strip(want);
        for (line, got) in known.filter(|(_, t)| !same(t)) {
            let msg = format!(
                "Every give in {} must give the same type: line {first} gives {}, this line gives {}",
                f.name,
                want.described(view),
                got.described(view)
            );
            error(*line, msg);
        }
    }
    let only_nothing = checked.gives.iter().all(|(_, t)| *t == Ty::NothingLit);
    if let (Some((line, _)), true) = (checked.gives.first(), only_nothing) {
        let msg = format!(
            "cannot work out what {} gives; add a give with a value",
            f.name
        );
        error(*line, msg);
    }
    if !checked.gives.is_empty() && !uses::diverges(&f.body, Exits::Give) {
        error(
            f.line,
            format!("{} can reach its end without giving a value", f.name),
        );
    }
}

/// A feature used as a value must give one.
pub fn as_value(ctx: &mut Ctx, e: &Expr, feature: &str, ty: Ty) -> Ty {
    if ty != Ty::NoValue {
        return ty;
    }
    let msg =
        format!("{feature} gives nothing, so it cannot be used as a value; use run {feature}");
    report(ctx, e, msg, None)
}

/// `run` of a feature that gives a value: say how to use the value, from the user's own call.
pub fn check_run(ctx: &mut Ctx, line: Line, feature: &str, inputs: &[Expr], ty: &Ty) {
    if matches!(ty, Ty::NoValue | Ty::Error) {
        return;
    }
    let args: Vec<String> = inputs.iter().map(print::expr).collect();
    let call = match inputs {
        [] => feature.to_string(),
        _ => format!("{feature} with {}", args.join(", ")),
    };
    let msg = format!(
        "{feature} gives {}; use it, as in set result to {call}",
        ty.described(ctx.view())
    );
    let d = ctx.error(line, msg);
    ctx.diags.push(d);
}

#[cfg(test)]
mod tests {
    /// Two features that call each other, both giving `number or nothing`.
    pub const CYCLE: &str = "feature p\n  needs k as number\n  set m to nothing as number\n  set m to q with 3\n  show m\n  show (m is (q with 3))\n  if k is 0\n    give nothing\n  give q with k\n\nfeature q\n  needs k as number\n  if k is 5\n    give p with k\n  give k\n\nfeature start\n  set z to p with 1\n  show z\n";

    fn diags(s: &str) -> Vec<String> {
        crate::check_source(s).iter().map(|d| d.render()).collect()
    }

    #[test]
    fn results() {
        let p = "feature start\n  show (twice with 2)\nfeature twice\n  needs n as number\n  give n * 2\n";
        assert!(diags(p).is_empty());
        let rec = "feature start\n  show (down with 3)\nfeature down\n  needs n as number\n  if n is 0\n    give 0\n  give down with n - 1\n";
        assert!(diags(rec).is_empty());
        let mutual = "feature start\n  show (a with 1)\nfeature a\n  needs n as number\n  give b with n\nfeature b\n  needs n as number\n  give a with n\n";
        assert_eq!(
            diags(mutual),
            [
                "line 3: feature a. cannot work out what a gives; add a give that does not call a.",
                "line 6: feature b. cannot work out what b gives; add a give that does not call b.",
            ]
        );
    }

    #[test]
    fn a_cycle_is_reported_beside_unrelated_errors() {
        let p = "feature start\n  show (f with 1)\nfeature f\n  needs n as number\n  show n + \"a\"\n  give f with n\n";
        assert_eq!(
            diags(p),
            [
                "line 3: feature f. cannot work out what f gives; add a give that does not call f.",
                "line 5: show n + \"a\". + needs numbers on both sides; \"a\" is text."
            ]
        );
        let own = "feature start\n  show (f with 1)\nfeature f\n  needs n as number\n  give f with n + \"a\"\n";
        assert_eq!(diags(own).len(), 1);
    }

    #[test]
    fn a_feature_waiting_on_a_broken_feature_is_not_a_cycle() {
        let p = "feature start\n  show (f with 1)\nfeature f\n  needs n as number\n  give g with n\nfeature g\n  needs n as number\n  give n + \"a\"\n";
        assert_eq!(
            diags(p),
            ["line 8: give n + \"a\". + needs numbers on both sides; \"a\" is text."]
        );
        let late = "feature start\n  show (g with 1)\nfeature g\n  needs n as number\n  give n + \"a\"\nfeature f\n  needs n as number\n  give g with n\n";
        assert_eq!(diags(late).len(), 1);
    }

    #[test]
    fn a_zero_input_feature_that_gives_itself_is_a_cycle() {
        let p = "feature start\n  show f\nfeature f\n  give f\n";
        assert_eq!(
            diags(p),
            ["line 3: feature f. cannot work out what f gives; add a give that does not call f."]
        );
    }

    #[test]
    fn a_cycle_through_a_helper_is_still_reported() {
        let p = "feature start\n  show (f with 1)\nfeature f\n  needs n as number\n  set x to f with n\n  give x\n";
        assert_eq!(
            diags(p),
            ["line 3: feature f. cannot work out what f gives; add a give that does not call f."]
        );
    }

    #[test]
    fn give_rules() {
        let mixed = "feature start\n  show (f with 1)\nfeature f\n  needs n as number\n  if n is 1\n    give \"one\"\n  give n\n";
        assert_eq!(
            diags(mixed),
            [
                "line 7: give n. Every give in f must give the same type: line 6 gives text, this line gives a number."
            ]
        );
        let partial = "feature start\n  show (f with 1)\nfeature f\n  needs n as number\n  if n is 1\n    give 1\n";
        assert_eq!(
            diags(partial),
            ["line 3: feature f. f can reach its end without giving a value."]
        );
        assert_eq!(
            diags("feature start\n  give 1\n"),
            ["line 2: give 1. start cannot give a value; it is where the program begins."]
        );
    }

    #[test]
    fn run_versus_value() {
        let p = "feature start\n  run total with \"food\"\nfeature total\n  needs k as text\n  give 1\n";
        assert_eq!(
            diags(p),
            [
                "line 2: run total with \"food\". total gives a number; use it, as in set result to total with \"food\"."
            ]
        );
        let q = "feature start\n  show report\nfeature report\n  show 1\n";
        assert_eq!(
            diags(q),
            [
                "line 2: show report. report gives nothing, so it cannot be used as a value; use run report."
            ]
        );
        let r = "feature start\n  run nothing_here\n";
        assert_eq!(
            diags(r),
            ["line 2: run nothing_here. There is no feature named nothing_here."]
        );
    }

    #[test]
    fn recursive_give_before_the_base_case_resolves() {
        let p = "feature start\n  show (down with 3)\nfeature down\n  needs n as number\n  if n is 0\n    give down with n\n  give 0\n";
        assert!(diags(p).is_empty());
    }

    #[test]
    fn a_give_inside_a_loop_is_not_on_every_path() {
        let p = "feature start\n  show (f with 1)\nfeature f\n  needs n as number\n  repeat while n is 1\n    give 1\n";
        assert_eq!(
            diags(p),
            ["line 3: feature f. f can reach its end without giving a value."]
        );
    }

    #[test]
    fn a_trailing_note_after_the_final_give_is_fine() {
        let p = "feature start\n  show (f with 1)\nfeature f\n  needs n as number\n  give n\n  note done\n";
        assert!(diags(p).is_empty());
    }

    #[test]
    fn run_suggestion_lists_every_input() {
        let p = "feature start\n  run f with 1, 2\nfeature f\n  needs a as number, b as number\n  give a\n";
        assert_eq!(
            diags(p),
            ["line 2: run f with 1, 2. f gives a number; use it, as in set result to f with 1, 2."]
        );
    }

    fn result_of(text: &str, feature: &str) -> String {
        let src = crate::source::Source::new(text);
        let program = crate::parse_source(&src).unwrap();
        let info = crate::check::check(&program, &src)
            .types
            .expect("checks clean");
        info.features[feature]
            .result
            .described(crate::check::View::MAIN)
    }

    const FIND: &str = "record Student\n  name as text\n  marks as number\nfeature find\n  needs students as list of Student, wanted as text\n  for each s in students\n    if name of s is wanted\n      give s\n  give nothing\nfeature start\n  set students to list of (Student with name \"Asha\", marks 82)\n  set hit to find with students, \"Ravi\"\n  show hit\n";

    #[test]
    fn find_gives_student_or_nothing() {
        assert_eq!(result_of(FIND, "find"), "Student or nothing");
        let first = FIND.replace(
            "  for each s in students\n    if name of s is wanted\n      give s\n  give nothing\n",
            "  if wanted is \"\"\n    give nothing\n  for each s in students\n    give s\n  give nothing\n",
        );
        assert_eq!(result_of(&first, "find"), "Student or nothing");
        let wrong = FIND.replace("  give nothing\nfeature start", "  give 3\nfeature start");
        assert_eq!(
            diags(&wrong),
            [
                "line 9: give 3. Every give in find must give the same type: line 8 gives Student, this line gives a number."
            ]
        );
    }

    #[test]
    fn give_nothing_alone() {
        let p = "feature start\n  show (find with 1)\nfeature find\n  needs n as number\n  if n is 1\n    give nothing\n  give nothing\n";
        assert_eq!(
            diags(p),
            ["line 6: give nothing. cannot work out what find gives; add a give with a value."]
        );
    }

    #[test]
    fn recursive_results_converge() {
        let p = "feature start\n  show (f with 3)\nfeature f\n  needs n as number\n  if n is 0\n    give 1\n  if n is 1\n    give nothing\n  give f with n - 1\n";
        assert_eq!(result_of(p, "f"), "number or nothing");
        let insert = "record Node\n  value as number\n  left as Node or nothing\nfeature insert\n  needs tree as Node or nothing, v as number\n  if tree is nothing\n    give Node with value v, left nothing\n  set t to tree\n  give insert with tree, v\nfeature start\n  show 1\n";
        assert_eq!(result_of(insert, "insert"), "Node");
    }

    #[test]
    fn gives_into_a_maybe_result_are_boxed() {
        use crate::ast::stmt::StmtKind as K;
        let p = "feature f\n  needs n as number\n  if n is 0\n    give n\n  give nothing\nfeature h\n  needs n as number\n  if n is 1\n    give yes\n  give nothing\nfeature g\n  needs n as number\n  give n\nfeature start\n  show (f with 1), (g with 1), (h with 1)\n";
        let src = crate::source::Source::new(p);
        let program = crate::parse_source(&src).unwrap();
        let info = crate::check::check(&program, &src).types.expect("clean");
        let gives = |name: &str| {
            let mut ids = Vec::new();
            let f = program.features().find(|f| f.name == name).unwrap();
            crate::ast::walk::for_each_stmt(&f.body, &mut |s| {
                if let K::Give(v) = &s.kind {
                    ids.push(v.id);
                }
            });
            ids
        };
        let f = gives("f");
        assert!(info.boxed.contains(&f[0]));
        assert!(!info.boxed.contains(&f[1]));
        assert!(info.boxed.contains(&gives("h")[0]));
        assert!(!info.boxed.contains(&gives("h")[1]));
        assert!(!info.boxed.contains(&gives("g")[0]));
    }

    /// The silent passes type `q with 3` as a `number`, so they mark it boxed; only the final
    /// pass types it as `number or nothing`, and its marks must be the only ones left.
    #[test]
    fn silent_passes_leave_no_stale_marks() {
        let src = crate::source::Source::new(CYCLE);
        let program = crate::parse_source(&src).unwrap();
        let info = crate::check::check(&program, &src).types.expect("clean");
        let call = |text: &str| {
            let mut found = None;
            crate::ast::walk::for_each_stmt(
                &program.features().find(|f| f.name == "p").unwrap().body,
                &mut |s| {
                    crate::ast::walk::for_each_expr_of(&s.kind, &mut |e| {
                        if crate::ast::print::expr(e) == text {
                            found = Some(e.id);
                        }
                    });
                },
            );
            found.expect(text)
        };
        assert!(!info.boxed.contains(&call("q with 3")));
        assert!(!info.boxed.contains(&call("q with k")));
    }

    #[test]
    fn results_are_keyed_by_file_and_name() {
        use super::infer_results;
        use crate::check::{Ctx, Ty};
        let main = "use \"a.gloss\"\nfeature total\n  give 1\nfeature start\n  show total\n";
        let a = "feature total\n  give \"x\"\n";
        let folder = crate::program::folder::MemFolder::new(&[("a.gloss", a)]);
        let loaded = crate::program::load::load("main.gloss", main, &folder)
            .1
            .unwrap();
        let mut ctx = Ctx::new(&loaded);
        let results = infer_results(&mut ctx);
        assert_eq!(results["total"], Ty::Number);
        assert_eq!(results["a.gloss/total"], Ty::Text);
        assert_eq!(results["start"], Ty::NoValue);
        assert_eq!(ctx.current, 0);
    }

    #[test]
    fn a_ring_passes_nothing_to_every_feature() {
        // `a` gives nothing, `b1` to `b6` each give the next, `c` gives a number and closes the
        // ring: the number reaches the ring first and `nothing` must travel round after it.
        let mut p = String::from("feature start\n  show (a with 1)\n");
        p += "feature a\n  needs n as number\n  if n is 0\n    give nothing\n  give b1 with n\n";
        for i in 1..=6 {
            let next = if i == 6 {
                "c".to_string()
            } else {
                format!("b{}", i + 1)
            };
            p += &format!("feature b{i}\n  needs n as number\n  give {next} with n\n");
        }
        p += "feature c\n  needs n as number\n  if n is 1\n    give 1\n  give a with n\n";
        for f in ["a", "b1", "b6", "c"] {
            assert_eq!(result_of(&p, f), "number or nothing");
        }
    }
}
