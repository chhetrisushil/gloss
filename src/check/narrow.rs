//! Checks over names and paths (spec section 17, "Checked before use"): which paths a
//! condition proves are not nothing, and where those checks hold.

use std::collections::BTreeMap;

use super::uses::{self, Exits};
use super::{Ctx, Ty};
use crate::ast::print;
use crate::ast::stmt::{Stmt, StmtKind, Target};
use crate::ast::{CompareOp, Expr, ExprKind};

/// One step from a root: a field, an item at a number, an item at a name (which may hold any
/// number), or everything below an item position that has no key. Positions are kept as
/// `print::expr` writes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Field(String),
    Item(String),
    Named(String),
    Any,
}

/// A name and the fields and items reached from it, such as `next of c`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathKey {
    pub root: String,
    pub steps: Vec<Step>,
}

fn root(name: &str) -> Option<PathKey> {
    Some(PathKey {
        root: name.into(),
        steps: vec![],
    })
}

/// `key` followed by one more step, when both exist.
fn then(key: Option<PathKey>, step: Option<Step>) -> Option<PathKey> {
    let mut key = key?;
    key.steps.push(step?);
    Some(key)
}

/// Only a number or a name keeps its meaning as an item position.
fn item_step(position: &Expr) -> Option<Step> {
    match position.kind {
        ExprKind::Number(_) => Some(Step::Item(print::expr(position))),
        ExprKind::Name(_) => Some(Step::Named(print::expr(position))),
        _ => None,
    }
}

/// The path an expression names, however it is written, or `None` for a call, a table or a
/// built value. The root is not checked to be a variable here; `key_of` does that.
pub(crate) fn path_of(e: &Expr) -> Option<PathKey> {
    match &e.kind {
        ExprKind::Name(name) => root(name),
        ExprKind::Paren(inner) => path_of(inner),
        ExprKind::FieldOf { field, of } => then(path_of(of), Some(Step::Field(field.clone()))),
        ExprKind::ItemOf { position, of } => then(path_of(of), item_step(position)),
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

    /// These checks and `keys` as well.
    pub(crate) fn with(&self, keys: &[PathKey]) -> Checked {
        let mut all = self.clone();
        all.add(keys);
        all
    }
}

/// The loops being walked that go over a path: each loop variable and the path of its list.
pub(crate) type Walking = Vec<(String, PathKey)>;

/// The path of a list a loop walks. A position without a key ends it in `Step::Any`.
pub(crate) fn list_path(e: &Expr) -> Option<PathKey> {
    let step = |key: Option<PathKey>, step: Option<Step>| {
        let mut key = key?;
        if key.steps.last() != Some(&Step::Any) {
            key.steps.push(step.unwrap_or(Step::Any));
        }
        Some(key)
    };
    match &e.kind {
        ExprKind::Name(name) => root(name),
        // A table of another file is walked by `NAME of FILE`, as `changed_path` names it.
        ExprKind::InFile { name, file } => root(&format!("{name} of {file}")),
        ExprKind::Paren(inner) => list_path(inner),
        ExprKind::FieldOf { field, of } => step(list_path(of), Some(Step::Field(field.clone()))),
        ExprKind::ItemOf { position, of } => step(list_path(of), item_step(position)),
        _ => None,
    }
}

/// The loop variable `var` and the path of `list`, when the loop walks a path.
pub(crate) fn alias(var: &str, list: &Expr) -> Option<(String, PathKey)> {
    list_path(list).map(|k| (var.into(), k))
}

/// `at` with a loop variable at its root replaced by the item of its list it stands for (at any
/// position), through the loops around it. Two paths that reach one item by different routes
/// then compare as they are. A root that comes round again ends the walk, as in a loop named
/// after its own list, which is reported elsewhere.
pub(crate) fn through_loops(mut at: PathKey, walking: &Walking) -> PathKey {
    let mut seen = Vec::new();
    while !seen.contains(&at.root) {
        let Some((_, list)) = walking.iter().rev().find(|(var, _)| *var == at.root) else {
            break;
        };
        seen.push(at.root.clone());
        let mut steps = list.steps.clone();
        if steps.last() != Some(&Step::Any) {
            steps.push(Step::Named(String::new()));
            steps.extend(at.steps);
        }
        at = PathKey {
            root: list.root.clone(),
            steps,
        };
    }
    at
}

impl Checked {
    /// Ends every check a change to `changed` may end: the checks at the changed path, at a path
    /// below it, and at a path that reads a name from it in an item position. A change below a
    /// checked path leaves that check alone, since it cannot make the path nothing. A loop
    /// variable stands for an item of its list, so the change and each check are compared by
    /// the list item they reach, however the item is spelled.
    pub(crate) fn drop_overlapping(&mut self, changed: &Target, walking: &Walking) {
        let at = through_loops(changed_path(changed), walking);
        let name = changed.root();
        self.0
            .retain(|k| !overlaps(&at, name, &through_loops(k.clone(), walking)));
    }

    /// The checks at the start of a loop body, from those before the loop: a later turn starts
    /// after the changes of the body, and after the loop variable has moved on. `looping` is the
    /// loop variable of a `for each` and the list it walks; `walking` is the loops around it.
    pub(crate) fn entering(
        &self,
        looping: Option<(&str, Option<&Expr>)>,
        body: &[Stmt],
        walking: &mut Walking,
    ) -> Checked {
        let mut inside = self.clone();
        let kept = walking.len();
        if let Some((var, list)) = looping {
            inside.drop_overlapping(&Target::Var(var.into()), walking);
            walking.extend(list.and_then(|l| alias(var, l)));
        }
        body_changes(body, walking, &mut |t, w| inside.drop_overlapping(t, w));
        walking.truncate(kept);
        inside
    }

    /// The checks after `stmt`, from the checks before it: its own change ends checks, a block
    /// ends what any of its statements changes, and an `if` with one branch that always leaves
    /// proves the false facts of its condition for the rest of the block.
    pub(crate) fn after(&mut self, stmt: &Stmt, walking: &mut Walking) {
        if let StmtKind::If {
            branches,
            otherwise,
        } = &stmt.kind
        {
            if let ([(cond, body)], None) = (branches.as_slice(), otherwise) {
                if uses::diverges(body, Exits::Any) {
                    return self.add(&facts(cond).when_false);
                }
            }
        }
        let body = std::slice::from_ref(stmt);
        body_changes(body, walking, &mut |t, w| self.drop_overlapping(t, w));
    }
}

/// The longest path of a target that has a key. An item position that is not a number or a
/// name cuts the path short, so the change stands for everything below the cut.
pub(crate) fn changed_path(t: &Target) -> PathKey {
    let mut steps = Vec::new();
    let mut at = t;
    let root = loop {
        match at {
            Target::Var(name) => break name.clone(),
            // A table in another file is no local name.
            Target::InFile { name, file } => break format!("{name} of {file}"),
            Target::Field { field, of } => {
                steps.push(Some(Step::Field(field.clone())));
                at = of;
            }
            Target::Item { position, of } => {
                steps.push(item_step(position));
                at = of;
            }
        }
    };
    let steps = steps.into_iter().rev().map_while(|s| s).collect();
    PathKey { root, steps }
}

/// Whether two steps may name the same place: a name in a position may hold any number.
pub(crate) fn may_equal(a: &Step, b: &Step) -> bool {
    match (a, b) {
        (Step::Field(x), Step::Field(y)) | (Step::Item(x), Step::Item(y)) => x == y,
        (Step::Field(_), _) | (_, Step::Field(_)) => false,
        _ => true,
    }
}

/// True when a change at `changed` (whose root variable is `name`) ends the check of `key`.
fn overlaps(changed: &PathKey, name: &str, key: &PathKey) -> bool {
    let reads_name = key
        .steps
        .iter()
        .any(|s| matches!(s, Step::Named(p) if p == name));
    let same = |(a, b): (&Step, &Step)| match (a, b) {
        (Step::Any, _) | (_, Step::Any) => Some(true),
        _ => (!may_equal(a, b)).then_some(false),
    };
    let hit = changed.steps.iter().zip(&key.steps).find_map(same);
    let below = changed.steps.len() <= key.steps.len();
    reads_name || (key.root == changed.root && hit.unwrap_or(below))
}

/// Calls `f` with each target `stmt` itself changes: not those of the statements inside it, and
/// not a call, which cannot change its caller's variables.
pub(crate) fn changes(stmt: &Stmt, f: &mut dyn FnMut(&Target)) {
    match &stmt.kind {
        StmtKind::Set { target, .. }
        | StmtKind::Add { target, .. }
        | StmtKind::Subtract { target, .. }
        | StmtKind::Multiply { target, .. }
        | StmtKind::Divide { target, .. }
        | StmtKind::Append { target, .. } => f(target),
        StmtKind::Ask { into: name, .. }
        | StmtKind::Load(name, None)
        | StmtKind::Clear(name, None) => {
            f(&Target::Var(name.clone()));
        }
        // A table of another file is no local name, but it changes just the same.
        StmtKind::Load(name, Some(file)) | StmtKind::Clear(name, Some(file)) => {
            f(&Target::InFile {
                name: name.clone(),
                file: file.clone(),
            });
        }
        _ => {}
    }
}

/// Calls `f` with each target changed by a statement of `body`, however deep, and the loops
/// around it that walk a path.
pub(crate) fn body_changes(
    body: &[Stmt],
    walking: &mut Walking,
    f: &mut dyn FnMut(&Target, &Walking),
) {
    for stmt in body {
        changes(stmt, &mut |t| f(t, walking));
        match &stmt.kind {
            StmtKind::If {
                branches,
                otherwise,
            } => {
                branches
                    .iter()
                    .for_each(|(_, b)| body_changes(b, walking, f));
                body_changes(otherwise.as_deref().unwrap_or_default(), walking, f);
            }
            StmtKind::RepeatWhile { body, .. } => body_changes(body, walking, f),
            StmtKind::ForEachIn { var, list, body } => {
                f(&Target::Var(var.clone()), walking);
                let kept = walking.len();
                walking.extend(alias(var, list));
                body_changes(body, walking, f);
                walking.truncate(kept);
            }
            StmtKind::ForEachRange { var, body, .. } => {
                f(&Target::Var(var.clone()), walking);
                body_changes(body, walking, f);
            }
            _ => {}
        }
    }
}

/// The checks in force at a point of an `if` chain whose conditions are `conds`: the false facts
/// of the conditions before `i`, and for the block (not the condition) of `i` its own true facts.
/// `i == conds.len()` is the `otherwise` block.
pub(crate) fn chain(outer: &Checked, conds: &[&Expr], i: usize, block: bool) -> Checked {
    let mut all = outer.clone();
    for earlier in &conds[..i] {
        all.add(&facts(earlier).when_false);
    }
    match conds.get(i) {
        Some(own) if block => all.with(&facts(own).when_true),
        _ => all,
    }
}

/// The message for a `T or nothing` used where a value is needed. A path names the check that
/// would make the use safe; anything else (a call) must first be set to a name.
pub(crate) fn needs_check(shown: &str, keyed: bool) -> String {
    if keyed {
        format!("{shown} may be nothing here. Check it with if {shown} is not nothing first")
    } else {
        format!(
            "{shown} may be nothing here. Set a name to it first and check that name with is not nothing"
        )
    }
}

/// `ty`, the type of `e`, where a value is needed: a `T or nothing` is reported and is an error.
pub(crate) fn require_value(ctx: &mut Ctx, vars: &BTreeMap<String, Ty>, e: &Expr, ty: Ty) -> Ty {
    match ty {
        Ty::Maybe(_) => {
            let msg = needs_check(&print::expr(e), key_of(e, vars).is_some());
            super::expr::report(ctx, e, msg, None)
        }
        t => t,
    }
}

/// The message for a `T or nothing` at a path, used where `T` is wanted: the path can be
/// checked, so the check is asked for rather than a type mismatch reported.
pub(crate) fn unchecked(
    e: &Expr,
    got: &Ty,
    want: &Ty,
    vars: &BTreeMap<String, Ty>,
) -> Option<String> {
    let Ty::Maybe(inner) = got else { return None };
    let fits_inside = super::types::fits(inner, want) && !matches!(want, Ty::Maybe(_));
    (fits_inside && key_of(e, vars).is_some()).then(|| needs_check(&print::expr(e), true))
}

/// The path a target names; `path_of` for a target.
pub(crate) fn target_path(t: &Target) -> Option<PathKey> {
    match t {
        Target::Var(name) => root(name),
        Target::InFile { name, file } => root(&format!("{name} of {file}")),
        Target::Field { field, of } => then(target_path(of), Some(Step::Field(field.clone()))),
        Target::Item { position, of } => then(target_path(of), item_step(position)),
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
    use crate::ast::stmt::StmtKind;
    use crate::source::Source;

    /// The condition of the first `if` in a feature body.
    fn cond(text: &str) -> Expr {
        let src = Source::new(&format!("feature start\n  if {text}\n    show 1\n"));
        let program = crate::parse_source(&src).unwrap();
        match &program.features().next().unwrap().body[0].kind {
            StmtKind::If { branches, .. } => branches[0].0.clone(),
            _ => panic!("not an if"),
        }
    }

    fn key(root: &str, steps: &[Step]) -> PathKey {
        PathKey {
            root: root.into(),
            steps: steps.to_vec(),
        }
    }

    #[test]
    fn keys_follow_names_fields_and_items() {
        let of = |t: &str| facts(&cond(&format!("{t} is not nothing"))).when_true.pop();
        let field = |f: &str| Step::Field(f.into());
        assert_eq!(of("c"), Some(key("c", &[])));
        assert_eq!(of("next of c"), Some(key("c", &[field("next")])));
        let item = |p: &str| Step::Item(p.into());
        assert_eq!(
            of("(next of item 2 of cs)"),
            Some(key("cs", &[item("2"), field("next")]))
        );
        assert_eq!(
            of("next of item i of cs"),
            Some(key("cs", &[Step::Named("i".into()), field("next")]))
        );
        // A position that can change meaning, and a call, are not paths.
        assert_eq!(of("next of item (i + 1) of cs"), None);
        assert_eq!(of("next of (f with 1)"), None);
        let ExprKind::Compare { left, .. } = cond("c is 1").kind else {
            panic!("not a comparison")
        };
        let vars = BTreeMap::from([("c".to_string(), Ty::Number)]);
        assert!(key_of(&left, &vars).is_some());
        assert!(key_of(&left, &BTreeMap::new()).is_none());
    }

    #[test]
    fn facts_say_what_a_condition_proves() {
        let f = |t: &str| {
            let f = facts(&cond(t));
            (f.when_true, f.when_false)
        };
        let (x, nx) = (key("x", &[]), key("x", &[Step::Field("next".into())]));
        assert_eq!(f("x is not nothing"), (vec![x.clone()], vec![]));
        assert_eq!(f("x is nothing"), (vec![], vec![x.clone()]));
        assert_eq!(f("nothing is x"), (vec![], vec![x.clone()]));
        assert_eq!(f("not (x is nothing)"), (vec![x.clone()], vec![]));
        assert_eq!(f("not (x is not nothing)"), (vec![], vec![x.clone()]));
        let both = f("x is not nothing and next of x is not nothing and y is nothing");
        assert_eq!(both, (vec![x, nx], vec![]));
        assert_eq!(f("x is not nothing or y is not nothing"), (vec![], vec![]));
        assert_eq!(f("x is 3"), (vec![], vec![]));
        assert_eq!(f("nothing is nothing"), (vec![], vec![]));
    }

    const CELL: &str =
        "record Cell\n  value as number\n  left as Cell or nothing\n  right as Cell or nothing\n";
    /// `c` is always a cell; `m` may be nothing.
    fn run(lines: &str) -> Vec<String> {
        let start = "  set c to Cell with value 1, left nothing, right nothing\n  set m to nothing as Cell\n  show c, m\n";
        let text = format!("{CELL}feature start\n{start}{lines}");
        crate::check_source(&text)
            .iter()
            .map(|d| d.render())
            .collect()
    }

    #[test]
    fn a_check_covers_a_path() {
        // The spec's own example: a check of a path covers changes deep inside it.
        let body = "  if right of c is not nothing\n    set value of right of c to 9\n    add 1 to value of right of c\n";
        assert_eq!(run(body), Vec::<String>::new());
        // Another path under the same root, and a path inside the checked one, are not covered.
        let under = |show: &str| {
            run(&format!(
                "  if right of c is not nothing\n    show {show}\n"
            ))
        };
        let left = "value of left of c";
        assert_eq!(under(left), [msg(10, &format!("show {left}"), "left of c")]);
        let deep = "value of right of right of c";
        let culprit = "right of right of c";
        assert_eq!(under(deep), [msg(10, &format!("show {deep}"), culprit)]);
        let nested = "  if right of c is not nothing\n    if right of right of c is not nothing\n      show value of right of right of c\n";
        assert_eq!(run(nested), Vec::<String>::new());
    }

    #[test]
    fn a_check_holds_in_its_block_only() {
        let value = "  show value of m\n";
        assert_eq!(
            run(&format!("  if m is not nothing\n  {value}")),
            Vec::<String>::new()
        );
        let after = format!("  if m is not nothing\n    show 1\n{value}");
        assert_eq!(run(&after), [msg(11, "show value of m", "m")]);
        let wrong_way = format!("  if m is nothing\n  {value}");
        assert_eq!(run(&wrong_way), [msg(10, "show value of m", "m")]);
        let otherwise = format!("  if m is nothing\n    show 0\n  otherwise\n  {value}");
        assert_eq!(run(&otherwise), Vec::<String>::new());
        let inner =
            "  if m is not nothing\n    if 1 is 2\n      show value of m\n    show value of m\n";
        assert_eq!(run(inner), Vec::<String>::new());
    }

    #[test]
    fn otherwise_after_is_nothing() {
        let hit = "record Student\n  marks as number\nfeature start\n  set hit to nothing as Student\n  show hit\n";
        let chain =
            |c: &str| format!("{hit}  if {c}\n    show 0\n  otherwise\n    show marks of hit\n");
        let says = |text: &str| {
            let got = crate::check_source(text);
            got.iter().map(|d| d.render()).collect::<Vec<_>>()
        };
        assert_eq!(says(&chain("hit is nothing")), Vec::<String>::new());
        // An `if` that is not a test of nothing proves nothing for its `otherwise`.
        let want = msg(9, "show marks of hit", "hit");
        assert_eq!(says(&chain("1 is 2")), [want]);
        let more = format!(
            "{hit}  if 1 is 2\n    show 0\n  otherwise if hit is nothing\n    show 1\n  otherwise\n    show marks of hit\n"
        );
        assert_eq!(says(&more), Vec::<String>::new());
        let earlier = format!(
            "{hit}  if hit is nothing\n    show 0\n  otherwise if 1 is 2\n    show marks of hit\n"
        );
        assert_eq!(says(&earlier), Vec::<String>::new());
    }

    #[test]
    fn repeat_while_checks_its_body() {
        let list = "  repeat while right of c is not nothing\n    show value of right of c\n    add 1 to value of c\n";
        assert_eq!(run(list), Vec::<String>::new());
        let other = run("  repeat while 1 is 2\n    show value of m\n");
        assert_eq!(other, [msg(10, "show value of m", "m")]);
        let after = run("  repeat while m is not nothing\n    show 1\n  show value of m\n");
        assert_eq!(after, [msg(11, "show value of m", "m")]);
    }

    #[test]
    fn the_rest_of_an_and() {
        let and = |c: &str| run(&format!("  if {c}\n    show 1\n"));
        assert_eq!(
            and("m is not nothing and value of m is 3"),
            Vec::<String>::new()
        );
        assert_eq!(
            and("not (m is nothing) and value of m is 3"),
            Vec::<String>::new()
        );
        // `or` and a test for nothing prove nothing for the rest.
        for c in [
            "m is not nothing or value of m is 3",
            "m is nothing and value of m is 3",
        ] {
            assert_eq!(and(c), [msg(9, &format!("if {c}"), "m")], "{c}");
        }
    }

    #[test]
    fn not_before_and_is_not_a_check() {
        let c = "value of m is 3 and m is not nothing";
        let got = run(&format!("  if {c}\n    show 1\n"));
        assert_eq!(got, [msg(9, &format!("if {c}"), "m")]);
    }

    #[test]
    fn reading_through_nothing_needs_a_check() {
        let text = "record Cell\n  value as number\n  next as Cell or nothing\nfeature start\n  set c to Cell with value 1, next nothing\n  set d to Cell with value 2, next c\n  set c to d\n  show c\n  show value of next of c\n";
        let got: Vec<String> = crate::check_source(text)
            .iter()
            .map(|d| d.render())
            .collect();
        assert_eq!(
            got,
            [
                "line 9: show value of next of c. next of c may be nothing here. Check it with if next of c is not nothing first."
            ]
        );
    }

    #[test]
    fn a_maybe_in_a_list_literal_asks_for_the_check() {
        let head = "record Cell\n  value as number\nfeature start\n  set c to nothing as Cell\n";
        let got: Vec<String> = crate::check_source(&format!("{head}  show (list of c)\n"))
            .iter()
            .map(|d| d.render())
            .collect();
        assert_eq!(
            got,
            [
                "line 5: show (list of c). c may be nothing here. Check it with if c is not nothing first."
            ]
        );
        let ok = format!("{head}  if c is not nothing\n    show (list of c)\n");
        assert!(crate::check_source(&ok).is_empty());
    }

    /// What a `T or nothing` may do outside a check: be stored, compared and shown, nothing else.
    #[test]
    fn a_maybe_is_not_a_value_in_an_expression() {
        let start = "  set n to nothing as number\n  set t to nothing as text\n  set xs to nothing as list of number\n  show n, t, xs\n";
        let at = |line: &str| {
            let text = format!("feature start\n{start}{line}");
            let got = crate::check_source(&text);
            got.iter().map(|d| d.render()).collect::<Vec<_>>()
        };
        for ok in [
            "show (n is 1), (n is not nothing), (nothing is t)",
            "show n, t, xs",
        ] {
            assert!(at(&format!("  {ok}\n")).is_empty(), "{ok}");
        }
        let uses = [
            ("(n + 1)", "n"),
            ("(1 * n)", "n"),
            ("-n", "n"),
            ("whole of n", "n"),
            ("remainder of 4 by n", "n"),
            ("n as text", "n"),
            ("(n is greater than 1)", "n"),
            ("(not n)", "n"),
            ("(yes and n)", "n"),
            ("(n or yes)", "n"),
            ("(t is number)", "t"),
            ("count of xs", "xs"),
            ("first of xs", "xs"),
            ("item n of (list of 1)", "n"),
            ("item 1 of xs", "xs"),
        ];
        for (expr, culprit) in uses {
            let want = format!(
                "line 6: show {expr}. {culprit} may be nothing here. Check it with if {culprit} is not nothing first."
            );
            assert_eq!(at(&format!("  show {expr}\n")), [want], "{expr}");
        }
    }

    fn msg(line: u32, source: &str, culprit: &str) -> String {
        format!(
            "line {line}: {source}. {culprit} may be nothing here. Check it with if {culprit} is not nothing first."
        )
    }

    #[test]
    fn a_check_covers_a_path_to_change_it() {
        let body = "  if right of c is not nothing\n    set value of right of c to 9\n    add 1 to value of right of c\n";
        assert!(run(body).is_empty());
        let other = run("  if right of c is not nothing\n    show value of left of c\n");
        assert_eq!(other, [msg(10, "show value of left of c", "left of c")]);
        let set = run("  set value of right of c to 9\n");
        assert_eq!(set, [msg(9, "set value of right of c to 9", "right of c")]);
        let add = run("  add 1 to value of m\n");
        assert_eq!(add, [msg(9, "add 1 to value of m", "m")]);
        let item = run("  set cs to list of c\n  set value of item 1 of cs to 2\n  show cs\n");
        assert!(item.is_empty());
    }

    #[test]
    fn a_maybe_is_not_a_value_in_a_statement() {
        let start = "  set n to nothing as number\n  set xs to nothing as list of number\n  set k to 0\n  show n, xs, k\n";
        let at = |lines: &str| {
            let text = format!("feature start\n{start}{lines}");
            let got = crate::check_source(&text);
            got.iter().map(|d| d.render()).collect::<Vec<_>>()
        };
        let cases = [
            ("if n\n    show 1", "if n", "n"),
            ("add n to k", "add n to k", "n"),
            ("multiply k by n", "multiply k by n", "n"),
            ("for each x in xs\n    show x", "for each x in xs", "xs"),
            (
                "for each i from 1 to n\n    show i",
                "for each i from 1 to n",
                "n",
            ),
        ];
        for (lines, source, culprit) in cases {
            let want = [msg(6, source, culprit)];
            assert_eq!(at(&format!("  {lines}\n")), want, "{lines}");
        }
        // Storing, comparing and showing are fine.
        assert!(at("  set n to n\n  show (n is 1)\n").is_empty());
    }

    const HEAD: &str = "record Cell\n  value as number\n  left as Cell or nothing\n  right as Cell or nothing\nfeature need\n  needs x as Cell\n  show 1\nfeature find\n  needs c as Cell\n  if value of c is 1\n    give c\n  give nothing\nfeature keep\n  needs y as Cell or nothing\n  show y\nfeature start\n  set c to Cell with value 1, left nothing, right nothing\n  set m to nothing as Cell\n  set cells to list of c\n  show c, m, cells\n";

    #[test]
    fn a_maybe_with_a_path_asks_for_the_check_where_a_value_is_wanted() {
        let at = |lines: &str| {
            let got = crate::check_source(&format!("{HEAD}{lines}"));
            got.iter().map(|d| d.render()).collect::<Vec<_>>()
        };
        let cases = [
            ("set c to m", "m"),
            ("run need with m", "m"),
            ("append m to cells", "m"),
            ("set value of c to value of m", "m"),
            (
                "set d to Cell with value 1, left c, right c\n  set d to left of d",
                "left of d",
            ),
        ];
        for (lines, culprit) in cases {
            let last = lines.lines().last().unwrap().trim();
            let line = 20 + lines.lines().count() as u32;
            assert_eq!(
                at(&format!("  {lines}\n")),
                [msg(line, last, culprit)],
                "{lines}"
            );
        }
        let pair = format!("record Pair\n  a as Cell\n{HEAD}  show (Pair with a m)\n");
        let got = crate::check_source(&pair);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].render(), msg(23, "show (Pair with a m)", "m"));
        // Into a `T or nothing` a maybe is fine, and under a check it is a `T`.
        assert!(at("  run keep with m\n  run keep with c\n").is_empty());
        let under = "  if m is not nothing\n    set c to m\n    run need with m\n";
        assert!(at(under).is_empty());
    }

    #[test]
    fn a_maybe_without_a_path_keeps_the_type_message() {
        let text = format!("{HEAD}  run need with (find with c)\n");
        let got: Vec<String> = crate::check_source(&text)
            .iter()
            .map(|d| d.render())
            .collect();
        let want = "line 21: run need with (find with c). The input x of need is Cell; (find with c) is Cell or nothing.";
        assert_eq!(got, [want]);
    }

    #[test]
    fn a_variable_set_from_a_checked_read_has_the_type_of_the_read() {
        let set = "  if m is not nothing\n    set v to value of m\n";
        let count = format!("{set}    show count of v\n");
        let want = "line 11: show count of v. count of works on lists and tables; v is a number.";
        assert_eq!(run(&count), [want]);
        let again = format!("{set}    set v to \"text now\"\n    show v\n");
        let want = "line 11: set v to \"text now\". v is a number, so it cannot be set to text (line 10 made it a number).";
        assert_eq!(run(&again), [want]);
        // A variable set to the checked name is a Cell, not a maybe.
        assert_eq!(
            run("  if m is not nothing\n    set v to m\n    show value of v\n"),
            Vec::<String>::new()
        );
        // A loop variable over a checked list has the item type.
        let list = "feature start\n  set xs to nothing as list of number\n  show xs\n  if xs is not nothing\n    for each x in xs\n      set y to x\n      show count of y\n";
        let got = crate::check_source(list);
        let want = "line 7: show count of y. count of works on lists and tables; y is a number.";
        assert_eq!(got.iter().map(|d| d.render()).collect::<Vec<_>>(), [want]);
    }

    #[test]
    fn an_otherwise_if_condition_has_the_false_facts_before_it() {
        let chain = |first: &str| {
            let body =
                format!("  if {first}\n    show 0\n  otherwise if value of m is 3\n    show 1\n");
            run(&body)
        };
        assert_eq!(chain("m is nothing"), Vec::<String>::new());
        let want = "line 11: otherwise if value of m is 3. m may be nothing here. Check it with if m is not nothing first.";
        assert_eq!(chain("1 is 2"), [want]);
    }

    const TARGETS: &str = "record Cell\n  value as number\n  n as number or nothing\nfeature find\n  needs xs as list of number\n  if count of xs is 1\n    give first of xs\n  give nothing\nfeature start\n  set c to Cell with value 1, n nothing\n  set k to nothing as number\n  set xs to nothing as list of number\n  show c, k, xs\n";
    fn targets(lines: &str) -> Vec<String> {
        let got = crate::check_source(&format!("{TARGETS}{lines}"));
        got.iter().map(|d| d.render()).collect()
    }

    #[test]
    fn a_checked_target_is_a_value_and_an_unchecked_one_is_not() {
        let checked = "  if k is not nothing\n    add 1 to k\n  if n of c is not nothing\n    add 1 to n of c\n  if xs is not nothing\n    append 1 to xs\n";
        assert_eq!(targets(checked), Vec::<String>::new());
        for (line, culprit) in [
            ("add 1 to k", "k"),
            ("add 1 to n of c", "n of c"),
            ("append 1 to xs", "xs"),
        ] {
            assert_eq!(targets(&format!("  {line}\n")), [msg(14, line, culprit)]);
        }
        let item = "  set ys to list of 1, 2\n  set item k of ys to 3\n  show ys\n";
        assert_eq!(targets(item), [msg(15, "set item k of ys to 3", "k")]);
    }

    #[test]
    fn is_judges_a_path_by_its_declared_type() {
        let again = "  if k is not nothing\n    repeat while k is not nothing\n      show k\n";
        assert_eq!(targets(again), Vec::<String>::new());
        let tests =
            "  if k is not nothing\n    show (k is 3), (k is nothing), (k is not nothing)\n";
        assert_eq!(targets(tests), Vec::<String>::new());
    }

    #[test]
    fn a_maybe_without_a_path_asks_for_a_name() {
        let got = targets("  show first of (find with (list of 1))\n");
        let want = "line 14: show first of (find with (list of 1)). (find with (list of 1)) may be nothing here. Set a name to it first and check that name with is not nothing.";
        assert_eq!(got, [want]);
    }

    /// The first program of spec section 17, word for word.
    const LINKED_LIST: &str = "record Cell\n  value as number\n  next as Cell or nothing\n\nfeature start\n  set head to nothing as Cell\n  set head to Cell with value 3, next head\n  set head to Cell with value 2, next head\n  set head to Cell with value 1, next head\n\n  set c to head\n  repeat while c is not nothing\n    show value of c\n    set c to next of c\n";

    #[test]
    fn the_linked_list_checks() {
        assert_eq!(crate::check_source(LINKED_LIST), []);
    }

    #[test]
    fn narrowed_reads_are_recorded() {
        let src = Source::new(LINKED_LIST);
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
        // The loop test, `value of c` and `next of c`.
        let narrowed: Vec<bool> = reads.iter().map(|id| info.narrowed.contains(id)).collect();
        assert_eq!(narrowed, [false, true, true]);
        let cell = Ty::Record("Cell".into());
        let at = |i: usize| info.expr_types[reads[i].0 as usize].clone();
        assert_eq!((at(1), at(2)), (Some(cell.clone()), Some(cell.clone())));
        assert_eq!(at(0), Some(Ty::Maybe(Box::new(cell))));
    }

    /// Cells `c` and `m`, a list `cs` of cells and a position `i`; the body starts on line 11.
    fn ends(lines: &str) -> Vec<String> {
        let start = "  set c to Cell with value 1, left nothing, right nothing\n  set m to nothing as Cell\n  set cs to list of c\n  set i to 1\n  show c, m, cs, i\n";
        let text = format!("{CELL}feature start\n{start}{lines}");
        crate::check_source(&text)
            .iter()
            .map(|d| d.render())
            .collect()
    }

    #[test]
    fn setting_ends_a_check() {
        let body = "  if m is not nothing\n    set m to left of m\n    show value of m\n";
        assert_eq!(ends(body), [msg(13, "show value of m", "m")]);
        // Setting something else, or setting the path below, leaves the check alone.
        let other = "  if m is not nothing\n    set c to m\n    show value of m\n";
        assert!(ends(other).is_empty());
        // Every change form ends a check on its target.
        for change in [
            "add 1 to k",
            "subtract 1 from k",
            "multiply k by 2",
            "divide k by 2",
        ] {
            let body = format!(
                "  set k to nothing as number\n  if k is not nothing\n    {change}\n    show k + 1\n"
            );
            let want = "k may be nothing here. Check it with if k is not nothing first.";
            assert_eq!(
                ends(&body),
                [format!("line 14: show k + 1. {want}")],
                "{change}"
            );
        }
        let append = "  set xs to nothing as list of number\n  if xs is not nothing\n    append 1 to xs\n    show count of xs\n";
        let want = "line 14: show count of xs. xs may be nothing here. Check it with if xs is not nothing first.";
        assert_eq!(ends(append), [want]);
    }

    #[test]
    fn a_deep_set_ends_a_deeper_check() {
        let under = |change: &str| {
            let body = format!(
                "  if left of c is not nothing\n    {change}\n    show value of left of c\n"
            );
            ends(&body)
        };
        let want = [msg(13, "show value of left of c", "left of c")];
        assert_eq!(
            under("set c to Cell with value 2, left nothing, right nothing"),
            want
        );
        assert_eq!(under("set left of c to nothing"), want);
        // A change beside the checked path, or below it, leaves the check alone.
        assert!(under("set right of c to nothing").is_empty());
        assert!(under("set value of left of c to 3").is_empty());
    }

    #[test]
    fn a_position_change_ends_a_check() {
        let under = |change: &str| {
            let body = format!(
                "  if left of item i of cs is not nothing\n    {change}\n    show value of left of item i of cs\n"
            );
            ends(&body)
        };
        let want = [msg(
            13,
            "show value of left of item i of cs",
            "left of item i of cs",
        )];
        assert_eq!(under("set i to 2"), want);
        assert_eq!(under("add 1 to i"), want);
        // A change to the list ends it, at the item that may be item i or not.
        assert_eq!(under("set item 1 of cs to c"), want);
        assert_eq!(under("set cs to list of c"), want);
        assert!(under("set value of c to 3").is_empty());
        // Two numbers that differ are two places.
        let numbers = "  if left of item 2 of cs is not nothing\n    set item 1 of cs to c\n    show value of left of item 2 of cs\n";
        assert!(ends(numbers).is_empty());
    }

    #[test]
    fn an_if_ends_what_its_blocks_change() {
        let body =
            "  if m is not nothing\n    if i is 1\n      set m to left of m\n    show value of m\n";
        assert_eq!(ends(body), [msg(14, "show value of m", "m")]);
    }

    const GRADE: &str = "record Student\n  marks as number\nfeature find\n  needs wanted as number\n  if wanted is 1\n    give Student with marks 5\n  give nothing\nfeature grade\n  needs wanted as number\n  set hit to find with wanted\n";
    fn grade(lines: &str) -> Vec<String> {
        let text = format!("{GRADE}{lines}feature start\n  set g to grade with 1\n  show g\n");
        crate::check_source(&text)
            .iter()
            .map(|d| d.render())
            .collect()
    }

    #[test]
    fn after_a_give_the_check_holds() {
        assert!(grade("  if hit is nothing\n    give 0\n  give marks of hit\n").is_empty());
        let after = |head: &str| grade(&format!("{head}  give marks of hit\n"));
        // Lines 1 to 10 are the features above; the give is the last line of each program.
        let denied = |line: u32| msg(line, "give marks of hit", "hit");
        // A block that may not leave, an otherwise, or a second branch proves nothing.
        assert_eq!(after("  if hit is nothing\n    show 1\n"), [denied(13)]);
        let other = "  if hit is nothing\n    give 0\n  otherwise\n    show 1\n";
        assert_eq!(after(other), [denied(15)]);
        let two = "  if wanted is 2\n    give 1\n  otherwise if hit is nothing\n    give 0\n";
        assert_eq!(after(two), [denied(15)]);
        // The check ends where hit changes after it.
        let changed = "  if hit is nothing\n    give 0\n  set hit to find with 2\n";
        assert_eq!(after(changed), [denied(14)]);
        // A stop or skip leaves the pass of a loop, and a nested if with an otherwise that
        // always leaves counts too.
        let skip = "  for each n from 1 to 3\n    if hit is nothing\n      skip\n    show marks of hit\n  give 0\n";
        assert!(grade(skip).is_empty());
        let both = "  if hit is nothing\n    if wanted is 1\n      give 1\n    otherwise\n      give 2\n  give marks of hit\n";
        assert!(grade(both).is_empty());
        let not = "  if not (hit is not nothing)\n    give 0\n  give marks of hit\n";
        assert!(grade(not).is_empty());
    }

    const TREE: &str = "record Node\n  value as number\n  left as Node or nothing\n  right as Node or nothing\n\nfeature insert\n  needs tree as Node or nothing, v as number\n  if tree is nothing\n    give Node with value v, left nothing, right nothing\n  set t to tree\n  if v is less than value of t\n    set left of t to insert with left of t, v\n  otherwise\n    set right of t to insert with right of t, v\n  give t\n\nfeature show_in_order\n  needs tree as Node or nothing\n  if tree is not nothing\n    run show_in_order with left of tree\n    show value of tree\n    run show_in_order with right of tree\n\nfeature start\n  set numbers to list of 5, 2, 8, 1, 9\n  set tree to nothing as Node\n  for each n in numbers\n    set tree to insert with tree, n\n  run show_in_order with tree\n";

    #[test]
    fn the_spec_tree_checks() {
        // `set t to tree` is typed in the pre-pass after a give, so `t` must be a Node.
        assert_eq!(crate::check_source(TREE), []);
    }

    #[test]
    fn the_prepass_ends_a_check_at_a_change() {
        // `v` is first set after `m` is set again, so it holds a maybe, not a cell.
        let body =
            "  if m is not nothing\n    set m to left of m\n    set v to m\n    show value of v\n";
        assert_eq!(ends(body), [msg(14, "show value of v", "v")]);
        let holds = "  if m is not nothing\n    set v to m\n    show value of v\n";
        assert!(ends(holds).is_empty());
    }

    #[test]
    fn a_loop_body_change_ends_an_outer_check() {
        let at = |change: &str| {
            let body = format!(
                "  if m is not nothing\n    repeat while i is less than 3\n      show value of m\n      {change}\n      add 1 to i\n"
            );
            ends(&body)
        };
        // The change comes after the read, but a later turn starts after it.
        assert_eq!(at("set m to c"), [msg(13, "show value of m", "m")]);
        assert_eq!(at("show 1"), Vec::<String>::new());
        let nested = at("if i is 2\n        set m to c");
        assert_eq!(nested, [msg(13, "show value of m", "m")]);
        let each = "  if m is not nothing\n    for each x in cs\n      show value of m, x\n      set m to c\n";
        assert_eq!(ends(each), [msg(13, "show value of m, x", "m")]);
    }

    #[test]
    fn a_loop_ends_what_its_body_changes_after_it() {
        let body = "  if m is not nothing\n    for each x in cs\n      set m to c\n      show x\n    show value of m\n";
        assert_eq!(ends(body), [msg(15, "show value of m", "m")]);
        let calm =
            "  if m is not nothing\n    for each x in cs\n      show x\n    show value of m\n";
        assert!(ends(calm).is_empty());
    }

    #[test]
    fn a_repeat_while_checks_again_every_turn() {
        // The condition is read after the body's changes, and proves its own facts again.
        let linked = "  if m is not nothing\n    repeat while m is not nothing\n      show value of m\n      set m to c\n";
        assert!(ends(linked).is_empty());
        let outside = "  repeat while m is not nothing\n    set m to c\n  show value of m\n";
        assert_eq!(ends(outside), [msg(13, "show value of m", "m")]);
    }

    #[test]
    fn a_change_through_a_loop_variable_changes_the_list() {
        let item = "left of item 1 of cs";
        let inside = format!(
            "  for each r in cs\n    if {item} is not nothing\n      set left of r to nothing\n      show value of {item}\n"
        );
        assert_eq!(
            ends(&inside),
            [msg(14, &format!("show value of {item}"), item)]
        );
        let before = format!(
            "  if {item} is not nothing\n    for each r in cs\n      set left of r to nothing\n    show value of {item}\n"
        );
        assert_eq!(
            ends(&before),
            [msg(14, &format!("show value of {item}"), item)]
        );
    }

    #[test]
    fn a_loop_variable_cannot_take_the_name_of_a_checked_root() {
        // The language forbids it, so no check on `m` can meet a loop variable named `m`.
        let body = "  if m is not nothing\n    for each m in cs\n      show m\n";
        let text = "line 12: for each m in cs. m is already a variable in this feature; pick another name for the loop.";
        assert_eq!(ends(body), [text]);
        let twice = "  for each r in cs\n    show r\n  for each r in cs\n    show r\n";
        assert!(ends(twice).is_empty());
    }

    #[test]
    fn the_prepass_ends_a_check_at_a_loop() {
        // `v` is first set inside a loop whose body changes `m`, so it holds a maybe.
        let body = "  if m is not nothing\n    repeat while i is less than 3\n      set v to m\n      show value of v\n      set m to c\n      add 1 to i\n";
        assert_eq!(ends(body), [msg(14, "show value of v", "v")]);
        let kept = "  if m is not nothing\n    repeat while i is less than 3\n      set v to m\n      show value of v\n      add 1 to i\n";
        assert!(ends(kept).is_empty());
    }

    #[test]
    fn a_check_on_a_loop_variable_ends_at_a_change_through_another_route() {
        let shown = |line| msg(line, "show value of left of r", "left of r");
        // Through the list's own path.
        let list = "  for each r in cs\n    if left of r is not nothing\n      set left of item 1 of cs to nothing\n      show value of left of r\n";
        assert_eq!(ends(list), [shown(14)]);
        // Through a second loop variable over the same list.
        let sibling = "  for each r in cs\n    if left of r is not nothing\n      for each q in cs\n        set left of q to nothing\n      show value of left of r\n";
        assert_eq!(ends(sibling), [shown(15)]);
        // Through rows and cells of a grid.
        let grid = "  set grid to list of cs\n  for each row in grid\n    for each q in row\n      if left of q is not nothing\n        set left of item 1 of row to nothing\n        show value of left of q\n";
        let want = msg(16, "show value of left of q", "left of q");
        assert_eq!(ends(grid), [want]);
        // A change deeper than the check, through the variable, still leaves it alone.
        let deeper = "  for each r in cs\n    if left of r is not nothing\n      set value of left of r to 9\n      show value of left of r\n";
        assert!(ends(deeper).is_empty());
        // A list reached through a position without a key may be any item of anything below it.
        let unkeyed = "  set grid to list of cs\n  for each row in item (i + 1) of grid\n    if left of item 1 of item 1 of grid is not nothing\n      set left of row to nothing\n      show value of left of item 1 of item 1 of grid\n";
        let item = "left of item 1 of item 1 of grid";
        assert_eq!(
            ends(unkeyed),
            [msg(15, &format!("show value of {item}"), item)]
        );
    }

    #[test]
    fn a_loop_named_after_its_own_list_is_reported_and_finishes() {
        let body = "  for each cs in cs\n    set value of cs to 2\n";
        let want = "line 11: for each cs in cs. cs is already a variable in this feature; pick another name for the loop.";
        assert!(ends(body).contains(&want.to_string()));
    }

    #[test]
    fn the_list_of_a_loop_is_typed_with_the_checks_at_its_head() {
        let boxes = |change: &str| {
            let text = format!(
                "record Box\n  items as list of number or nothing\nfeature start\n  set b to Box with items (list of 1, 2)\n  set bs to list of b\n  set i to 1\n  if items of item i of bs is not nothing\n    for each x in items of item i of bs\n      set v to x\n      show count of v\n{change}"
            );
            let got = crate::check_source(&text);
            got.iter().map(|d| d.render()).collect::<Vec<_>>()
        };
        // The change in the body ends the check at the next turn, but the list is read once.
        let want = ["line 10: show count of v. count of works on lists and tables; v is a number."];
        assert_eq!(boxes(""), want);
        assert_eq!(boxes("      set i to 1\n"), want);
    }

    #[test]
    fn ask_ends_a_check_and_a_table_change_ends_its_own() {
        let text = "feature need\n  needs t as text\n  show t\nfeature start\n  set s to nothing as text\n  show s\n  if s is not nothing\n    run need with s\n    ask \"q\" into s\n    run need with s\n";
        let got = crate::check_source(text);
        let want = "line 10: run need with s. s may be nothing here. Check it with if s is not nothing first.";
        assert_eq!(got.iter().map(|d| d.render()).collect::<Vec<_>>(), [want]);
        // A table is no variable, so no check can name one; the change still goes through
        // the same path as every other.
        let src = Source::new("table es of E in \"e.csv\"\nfeature start\n  load es\n  clear es\n");
        let program = crate::parse_source(&src).unwrap();
        let body = &program.features().next().unwrap().body;
        for stmt in body {
            let mut checked = Checked::default().with(&[key("es", &[])]);
            checked.after(stmt, &mut Vec::new());
            assert!(!checked.holds(&key("es", &[])));
        }
    }

    #[test]
    fn stop_leaves_the_pass_like_skip() {
        let loop_with = |leave: &str| {
            let body = format!(
                "  for each n from 1 to 3\n    if hit is nothing\n      {leave}\n    show marks of hit\n  give 0\n"
            );
            grade(&body)
        };
        assert!(loop_with("stop").is_empty());
        assert!(loop_with("skip").is_empty());
        assert!(!loop_with("show 1").is_empty());
    }
}
