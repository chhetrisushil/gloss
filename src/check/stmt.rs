use std::collections::BTreeMap;

mod prepass;

use super::expr::{self, Env};
use super::narrow::{self, Checked};
use super::rules::target_text;
use super::types::fits;
use super::{Ctx, FeatureInfo, LoopVar, Ty, similar};
use crate::ast::print;
use crate::ast::stmt::{Stmt, StmtKind, Target};
use crate::ast::{Expr, ExprId, Line};

/// The state of walking one body: variables in scope and what made them.
struct Walk<'a, 'b> {
    ctx: &'a mut Ctx<'b>,
    results: &'a BTreeMap<String, Ty>,
    types: &'a mut Vec<Option<Ty>>,
    vars: BTreeMap<String, Ty>,
    made: Vec<(String, Ty, u32)>,
    /// Where each name is in `made`.
    made_at: BTreeMap<String, usize>,
    gives: Vec<(Line, Ty)>,
    /// The expression of each give, with its type.
    give_values: Vec<(ExprId, Ty)>,
    /// Gives whose type is unknown only because of a still-unknown feature result.
    waiting: usize,
    in_test: bool,
    loops: u32,
    /// The names of the loops being walked; changing one is reported by the mutation check.
    loop_vars: Vec<String>,
    /// The loop variables that count (`for each i from 1 to 3`) rather than stand for an item.
    count_vars: Vec<String>,
    /// The names of the feature's inputs.
    input_names: Vec<String>,
    /// Every loop variable walked, with its loop's line.
    loops_seen: Vec<LoopVar>,
    /// The paths a check covers at this point of the walk.
    checked: Checked,
    /// The loops being walked over a path, so a change through a loop variable is a change to
    /// the list.
    walking: narrow::Walking,
}

/// What a feature gives, from the types of its gives: the one type `T`, or `T or nothing` when
/// a give is `nothing` or already `T or nothing`. Only a type that is still unknown (an
/// error) leaves it out, so a result only ever grows from `T` to `T or nothing`.
fn join_gives(gives: &[(Line, Ty)]) -> Ty {
    let known: Vec<&Ty> = gives
        .iter()
        .map(|(_, t)| t)
        .filter(|t| **t != Ty::Error)
        .collect();
    let strip = |t: &Ty| match t {
        Ty::Maybe(inner) => (**inner).clone(),
        _ => t.clone(),
    };
    let base = known
        .iter()
        .find(|t| ***t != Ty::NothingLit)
        .map(|t| strip(t));
    match (base, gives.is_empty()) {
        (Some(t), _)
            if known
                .iter()
                .any(|t| matches!(t, Ty::NothingLit | Ty::Maybe(_))) =>
        {
            Ty::Maybe(Box::new(t))
        }
        (Some(t), _) => t,
        (None, true) => Ty::NoValue,
        (None, false) => Ty::Error,
    }
}

/// Types every statement of a feature or test body, in source order.
pub fn check_body(
    ctx: &mut Ctx,
    results: &BTreeMap<String, Ty>,
    inputs: &[(String, Ty)],
    body: &[Stmt],
    in_test: bool,
    types: &mut Vec<Option<Ty>>,
) -> FeatureInfo {
    let vars = inputs.iter().cloned().collect();
    let mut walk = Walk {
        ctx,
        results,
        types,
        vars,
        made: Vec::new(),
        made_at: BTreeMap::new(),
        gives: Vec::new(),
        give_values: Vec::new(),
        waiting: 0,
        in_test,
        loops: 0,
        loop_vars: Vec::new(),
        count_vars: Vec::new(),
        input_names: inputs.iter().map(|(n, _)| n.clone()).collect(),
        loops_seen: Vec::new(),
        checked: Checked::default(),
        walking: Vec::new(),
    };
    walk.type_variables(body);
    walk.stmts(body);
    let result = join_gives(&walk.gives);
    // A give of a plain number or truth is boxed when the feature may give nothing. Silent
    // inference passes write these marks too, but `infer_results` restores the marks after
    // them: a mark made against a result that was not final yet may not hold.
    for (id, ty) in &walk.give_values {
        if super::types::boxes(ty, &result) {
            walk.ctx.boxed.insert(*id);
        }
    }
    FeatureInfo {
        inputs: inputs.to_vec(),
        result,
        cycle: !walk.gives.is_empty() && walk.waiting == walk.gives.len(),
        gives: walk.gives,
        vars: walk.made,
        loops: walk.loops_seen,
    }
}

impl Walk<'_, '_> {
    fn ty(&mut self, e: &Expr) -> Ty {
        self.typed(e, false)
    }

    /// Like `ty`, for a value that is needed: a `T or nothing` is an error to check first.
    fn value(&mut self, e: &Expr) -> Ty {
        let t = self.ty(e);
        narrow::require_value(self.ctx, &self.vars, e, t)
    }

    /// Like `ty`, for a value that may be a bare `nothing` checked against a wanted type.
    fn ty_loose(&mut self, e: &Expr) -> Ty {
        self.typed(e, true)
    }

    fn typed(&mut self, e: &Expr, loose: bool) -> Ty {
        let env = Env {
            vars: &self.vars,
            results: self.results,
            in_test: self.in_test,
            inputs: &self.input_names,
            loops: &self.loop_vars,
            checked: &self.checked,
        };
        if loose {
            expr::type_of_loose(self.ctx, &env, e, self.types)
        } else {
            expr::type_of(self.ctx, &env, e, self.types)
        }
    }

    /// True when `line` is where `name` is first set and its type is still unknown.
    fn first_set(&self, line: Line, name: &str) -> bool {
        let made = self.made_at.get(name).map(|&i| &self.made[i]);
        made.is_some_and(|m| m.2 == line) && self.vars.get(name) == Some(&Ty::Error)
    }

    fn error(&mut self, line: Line, problem: String) {
        let d = self.ctx.error(line, problem);
        self.ctx.diags.push(d);
    }

    /// The type a target names, reporting a root, field or position that does not fit.
    fn target_ty(&mut self, line: Line, target: &Target) -> Ty {
        let program = self.ctx.program;
        match target {
            Target::InFile { .. } => Ty::Error,
            Target::Var(name) => {
                if let Some(t) = self.vars.get(name) {
                    return t.clone();
                }
                if let Some(t) = program.tables().find(|t| &t.name == name) {
                    let (table, record) = (t.name.clone(), self.ctx.table_record(t));
                    return Ty::Table { table, record };
                }
                let names = self.vars.keys().map(String::as_str);
                let near = similar::nearest(name, names.chain(program.tables().map(|t| &*t.name)))
                    .map(str::to_string);
                self.report(line, format!("{name} has no value"), near.as_deref())
            }
            Target::Field { field, of } => match self.holder(line, of) {
                Ty::Record(rec) => {
                    let decl = self.ctx.record_by_key(&rec);
                    let unit = decl.map_or(self.ctx.current, |(u, _)| u);
                    let fields: Vec<_> = decl.into_iter().flat_map(|(_, r)| r.fields()).collect();
                    if let Some(f) = fields.iter().find(|f| &f.name == field) {
                        return self.ctx.ty_in(unit, &f.ty);
                    }
                    let near = similar::nearest(field, fields.iter().map(|f| f.name.as_str()));
                    let msg = format!("{} has no field {field}", self.ctx.shown(&rec));
                    self.report(line, msg, near)
                }
                Ty::Error => Ty::Error,
                other => {
                    let msg = format!(
                        "{} is {}, so it has no field {field}",
                        target_text(of),
                        other.described(self.ctx.view())
                    );
                    self.report(line, msg, None)
                }
            },
            Target::Item { position, of } => {
                let p = self.value(position);
                if !matches!(p, Ty::Number | Ty::Error) {
                    let msg = format!(
                        "The position in item must be a number; {} is {}",
                        print::expr(position),
                        p.described(self.ctx.view())
                    );
                    self.report(line, msg, None);
                }
                match self.holder(line, of) {
                    Ty::Error => Ty::Error,
                    t => t.item().unwrap_or_else(|| {
                        let msg = format!(
                            "item works on lists and tables; {} is {}",
                            target_text(of),
                            t.described(self.ctx.view())
                        );
                        self.report(line, msg, None)
                    }),
                }
            }
        }
    }

    /// The type of a target that a field or item is taken from: a `T or nothing` is `T` under
    /// a check and an error otherwise.
    fn holder(&mut self, line: Line, of: &Target) -> Ty {
        match self.target_ty(line, of) {
            Ty::Maybe(inner) if narrow::target_path(of).is_some_and(|k| self.checked.holds(&k)) => {
                *inner
            }
            Ty::Maybe(_) => {
                let msg = narrow::needs_check(&target_text(of), narrow::target_path(of).is_some());
                self.report(line, msg, None)
            }
            t => t,
        }
    }

    fn report(&mut self, line: Line, problem: String, suggest: Option<&str>) -> Ty {
        let mut d = self.ctx.error(line, problem);
        if let Some(s) = suggest {
            d = d.suggest(s);
        }
        self.ctx.diags.push(d);
        Ty::Error
    }

    /// `add`, `subtract`, `multiply` and `divide`: a number target and a number value.
    fn arithmetic(&mut self, line: Line, verb: &str, target: &Target, value: &Expr) {
        let v = self.value(value);
        if !matches!(v, Ty::Number | Ty::Error) {
            let msg = format!(
                "{verb} works on numbers; {} is {}",
                print::expr(value),
                v.described(self.ctx.view())
            );
            self.report(line, msg, None);
        }
        let t = self.holder(line, target);
        let name = target_text(target);
        match (&t, target) {
            (Ty::Number | Ty::Error, _) => {}
            (_, Target::Var(_)) if verb == "add" && t.item().is_some() => {
                let msg = format!(
                    "add works on numbers; to put an item at the end of {name}, use append"
                );
                self.report(
                    line,
                    msg,
                    Some(&format!("append {} to {name}", print::expr(value))),
                );
            }
            _ => {
                let msg = format!(
                    "{verb} works on numbers; {name} is {}",
                    t.described(self.ctx.view())
                );
                self.report(line, msg, None);
            }
        }
    }

    fn stmts(&mut self, body: &[Stmt]) {
        for stmt in body {
            self.stmt(stmt);
            self.checked.after(stmt, &mut self.walking);
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Set { target, value } => {
                let ty = self.ty_loose(value).norm();
                if let Target::Var(name) = target {
                    if ty == Ty::NothingLit && self.first_set(stmt.line, name) {
                        let msg = expr::needs_a_type(name, self.ctx);
                        return self.error(stmt.line, msg);
                    }
                    if ty == Ty::NothingLit {
                        let have = self.vars.get(name).cloned();
                        let plain = |t: &Ty| !matches!(t, Ty::Maybe(_) | Ty::Error);
                        if let Some(have) = have.filter(plain) {
                            let msg = format!(
                                "{name} is {}, so it cannot be nothing",
                                have.described(self.ctx.view())
                            );
                            return self.error(stmt.line, msg);
                        }
                    }
                    let have = self.vars.get(name).cloned();
                    let check = have
                        .as_ref()
                        .and_then(|h| narrow::unchecked(value, &ty, h, &self.vars));
                    if let Some(msg) = check {
                        return self.error(stmt.line, msg);
                    }
                    let action = format!("be set to {}", ty.described(self.ctx.view()));
                    if let Some(have) = have {
                        self.ctx.mark_boxed(value, &ty, &have);
                    }
                    self.bind(stmt.line, name, ty, &action);
                } else {
                    let have = self.target_ty(stmt.line, target);
                    self.ctx.mark_boxed(value, &ty, &have);
                    if have != Ty::Error && ty != Ty::Error && !fits(&ty, &have) {
                        if let Some(msg) = narrow::unchecked(value, &ty, &have, &self.vars) {
                            return self.error(stmt.line, msg);
                        }
                        let cannot = match ty {
                            Ty::NothingLit => "be nothing".to_string(),
                            _ => format!("be set to {}", ty.described(self.ctx.view())),
                        };
                        let msg = format!(
                            "{} is {}, so it cannot {cannot}",
                            target_text(target),
                            have.described(self.ctx.view())
                        );
                        self.error(stmt.line, msg);
                    }
                }
            }
            StmtKind::Add { value, target } => self.arithmetic(stmt.line, "add", target, value),
            StmtKind::Subtract { value, target } => {
                self.arithmetic(stmt.line, "subtract", target, value);
            }
            StmtKind::Multiply { target, by } => {
                self.arithmetic(stmt.line, "multiply", target, by);
            }
            StmtKind::Divide { target, by } => self.arithmetic(stmt.line, "divide", target, by),
            StmtKind::Ask { question, into } => {
                self.require(stmt.line, question, &Ty::Text, "The question must be text");
                self.bind(stmt.line, into, Ty::Text, "be asked into, which gives text");
            }
            StmtKind::Show(items) => items.iter().for_each(|i| {
                self.ty(i);
            }),
            StmtKind::Give(value) => {
                if self.in_test {
                    self.error(stmt.line, "give can only be used inside a feature".into());
                }
                let (kept, pending) = (self.ctx.diags.len(), self.ctx.pending);
                let ty = self.ty_loose(value);
                let own_error = self.ctx.diags.len() > kept;
                if ty == Ty::Error && !own_error && self.ctx.pending > pending {
                    self.waiting += 1;
                }
                self.give_values.push((value.id, ty.clone()));
                self.gives.push((stmt.line, ty.norm()));
            }
            StmtKind::Run {
                feature,
                file,
                inputs,
            } => {
                let args: Vec<(&Expr, Ty)> = inputs.iter().map(|i| (i, self.ty_loose(i))).collect();
                let kept = self.ctx.diags.len();
                let vars = &self.vars;
                let at = (stmt.line, feature.as_str(), file.as_deref());
                let ty = super::combine::call_type(self.ctx, self.results, at, &args, vars);
                if self.ctx.diags.len() == kept {
                    let written = super::features::written(feature, file.as_deref());
                    super::features::check_run(self.ctx, stmt.line, &written, inputs, &ty);
                }
            }
            StmtKind::If {
                branches,
                otherwise,
            } => {
                // A check holds in a block: the true facts of its own condition, and the false
                // facts of the conditions before it.
                let outer = self.checked.clone();
                let conds: Vec<&Expr> = branches.iter().map(|(c, _)| c).collect();
                for (i, (cond, body)) in branches.iter().enumerate() {
                    self.checked = narrow::chain(&outer, &conds, i, false);
                    self.condition(cond.line, cond, "if");
                    self.checked = narrow::chain(&outer, &conds, i, true);
                    self.stmts(body);
                }
                self.checked = narrow::chain(&outer, &conds, conds.len(), true);
                self.stmts(otherwise.as_deref().unwrap_or_default());
                self.checked = outer;
            }
            StmtKind::RepeatWhile { cond, body } => {
                // The condition is read at the start of every turn, after the body's changes.
                let outer = self.checked.clone();
                self.checked = outer.entering(None, body, &mut self.walking);
                self.condition(stmt.line, cond, "repeat while");
                self.checked.add(&narrow::facts(cond).when_true);
                self.in_loop(body);
                self.checked = outer;
            }
            StmtKind::Append { value, target } => self.append(stmt.line, value, target),
            StmtKind::Load(name, Some(file))
            | StmtKind::Save(name, Some(file))
            | StmtKind::Clear(name, Some(file)) => {
                // Interim: a table of another file is reported by `names` until built.
                self.ctx.resolve_table(name, Some(file), stmt.line);
            }
            StmtKind::Load(name, None)
            | StmtKind::Save(name, None)
            | StmtKind::Clear(name, None) => {
                let verb = match &stmt.kind {
                    StmtKind::Load(..) => "load",
                    StmtKind::Save(..) => "save",
                    _ => "clear",
                };
                let t = self.target_ty(stmt.line, &Target::Var(name.clone()));
                if !matches!(t, Ty::Table { .. } | Ty::Error) {
                    let msg = format!(
                        "{verb} works on tables; {name} is {}",
                        t.described(self.ctx.view())
                    );
                    self.error(stmt.line, msg);
                }
            }
            StmtKind::ForEachIn { var, list, body } => {
                let t = self.value(list);
                let item = t.item().unwrap_or_else(|| {
                    if t != Ty::Error {
                        let what =
                            format!("for each … in walks a list or table; {}", print::expr(list));
                        self.error(
                            stmt.line,
                            format!("{what} is {}", t.described(self.ctx.view())),
                        );
                    }
                    Ty::Error
                });
                self.looped(stmt.line, var, item, Some(list), body);
            }
            StmtKind::ForEachRange {
                var,
                from,
                to,
                body,
            } => {
                for bound in [from, to] {
                    self.require(
                        stmt.line,
                        bound,
                        &Ty::Number,
                        "for each … from walks numbers",
                    );
                }
                self.looped(stmt.line, var, Ty::Number, None, body);
            }
            StmtKind::Skip | StmtKind::Stop if self.loops == 0 => {
                let word = if stmt.kind == StmtKind::Skip {
                    "skip"
                } else {
                    "stop"
                };
                self.error(stmt.line, format!("{word} can only be used inside a loop"));
            }
            StmtKind::Expect(cond) => {
                self.test_only(stmt.line, "expect");
                self.condition(stmt.line, cond, "expect");
            }
            StmtKind::Input(items) => {
                self.test_only(stmt.line, "input");
                for i in items {
                    if self.in_test {
                        self.require(stmt.line, i, &Ty::Text, "An input answer must be text");
                    } else {
                        // One error for the statement: the placement one.
                        self.ty(i);
                    }
                }
            }
            _ => {}
        }
    }

    fn in_loop(&mut self, body: &[Stmt]) {
        self.loops += 1;
        self.stmts(body);
        self.loops -= 1;
    }

    fn test_only(&mut self, line: Line, word: &str) {
        if !self.in_test {
            self.error(line, format!("{word} can only be used inside a test"));
        }
    }

    /// Types `e` and reports unless it is `want` (or already an error).
    fn require(&mut self, line: Line, e: &Expr, want: &Ty, lead: &str) {
        let t = self.value(e);
        if t != *want && t != Ty::Error {
            let msg = format!(
                "{lead}; {} is {}",
                print::expr(e),
                t.described(self.ctx.view())
            );
            self.error(line, msg);
        }
    }

    fn condition(&mut self, line: Line, cond: &Expr, word: &str) {
        let lead = format!("The condition of {word} must be yes or no");
        self.require(line, cond, &Ty::Truth, &lead);
    }

    /// Walks a loop body with its variable in scope, then puts back what it hid.
    fn looped(&mut self, line: Line, var: &str, ty: Ty, list: Option<&Expr>, body: &[Stmt]) {
        let reused = self.ctx.declared_as(var);
        if let Some(noun) = reused {
            let msg = format!("{var} is {noun}; a variable cannot reuse its name");
            self.error(line, msg);
        }
        let clash = self.vars.contains_key(var);
        if clash && reused.is_none() {
            let msg = format!(
                "{var} is already a variable in this feature; pick another name for the loop"
            );
            self.error(line, msg);
        }
        let ty = if clash || reused.is_some() {
            Ty::Error
        } else {
            ty
        };
        self.loops_seen.push(LoopVar {
            name: var.into(),
            ty: ty.clone(),
            line,
        });
        let hidden = self.vars.insert(var.into(), ty);
        self.loop_vars.push(var.into());
        if list.is_none() {
            self.count_vars.push(var.into());
        }
        let outer = self.checked.clone();
        self.checked = outer.entering(Some((var, list)), body, &mut self.walking);
        let kept = self.walking.len();
        self.walking
            .extend(list.and_then(|l| narrow::alias(var, l)));
        self.in_loop(body);
        self.checked = outer;
        self.walking.truncate(kept);
        self.loop_vars.pop();
        if list.is_none() {
            self.count_vars.pop();
        }
        match hidden {
            Some(old) => self.vars.insert(var.into(), old),
            None => self.vars.remove(var),
        };
    }

    fn append(&mut self, line: Line, value: &Expr, target: &Target) {
        // A count variable is reported by the mutation check, once.
        if matches!(target, Target::Var(name) if self.count_vars.contains(name)) {
            return;
        }
        let list = &target_text(target);
        let v = self.ty(value);
        let t = self.holder(line, target);
        let unchecked = narrow::unchecked(value, &v, &t.item().unwrap_or(Ty::Error), &self.vars);
        let Some(item) = t.item() else {
            if t != Ty::Error {
                let msg = format!(
                    "append works on lists and tables; {list} is {}",
                    t.described(self.ctx.view())
                );
                self.error(line, msg);
            }
            return;
        };
        if let Some(msg) = unchecked {
            self.error(line, msg);
        } else if v != Ty::Error && !fits(&v, &item) {
            let msg = format!(
                "{list} holds {}; {} is {}",
                item.describe(self.ctx.view()),
                print::expr(value),
                v.described(self.ctx.view())
            );
            self.error(line, msg);
        }
    }

    pub(super) fn quiet(&mut self, e: &Expr) -> Ty {
        let kept = self.ctx.diags.len();
        let ty = self.ty(e);
        self.ctx.diags.truncate(kept);
        ty
    }

    /// Creates `name` at its first `set` or `ask`; later ones must match its type.
    fn bind(&mut self, line: Line, name: &str, ty: Ty, action: &str) {
        if let Some(noun) = self.ctx.declared_as(name) {
            let msg = format!("{name} is {noun}; a variable cannot reuse its name");
            return self.error(line, msg);
        }
        let Some(have) = self.vars.get(name).cloned() else {
            return;
        };
        if ty == Ty::Error || have == Ty::Error || fits(&ty, &have) {
            return;
        }
        // Inputs and loop variables are reported by the mutation check, once.
        let Some(&(.., at)) = self.made_at.get(name).map(|&i| &self.made[i]) else {
            return;
        };
        if self.loop_vars.iter().any(|v| v == name) {
            return;
        }
        let origin = format!("line {at} made it {}", have.described(self.ctx.view()));
        let msg = format!(
            "{name} is {}, so it cannot {action} ({origin})",
            have.described(self.ctx.view())
        );
        self.error(line, msg);
    }
}

#[cfg(test)]
mod tests {
    fn diags(s: &str) -> Vec<String> {
        crate::check_source(s).iter().map(|d| d.render()).collect()
    }
    const HEAD: &str = "record E\n  amount as number\ntable es of E in \"e.csv\"\n";
    fn start(lines: &str) -> Vec<String> {
        diags(&format!("{HEAD}feature start\n{lines}"))
    }

    // Every variable below is also read, so the unused-variable warning from Task 17 never adds noise.
    #[test]
    fn variables_have_fixed_types() {
        assert_eq!(
            start("  set total to 0\n  set total to \"a\"\n  show total\n"),
            [
                "line 6: set total to \"a\". total is a number, so it cannot be set to text (line 5 made it a number)."
            ]
        );
        assert_eq!(
            start("  ask \"q\" into c\n  set c to 1\n  show c\n"),
            [
                "line 6: set c to 1. c is text, so it cannot be set to a number (line 5 made it text)."
            ]
        );
        assert_eq!(
            start("  set es to 1\n"),
            ["line 5: set es to 1. es is a table; a variable cannot reuse its name."]
        );
    }

    #[test]
    fn gives_runs_and_branches() {
        let f = "feature f\n  needs n as number\n  give n\n";
        let at = |lines: &str| diags(&format!("{HEAD}{f}feature start\n{lines}"));
        assert_eq!(
            at("  set x to f with 1\n  set x to \"a\"\n  show x\n"),
            [
                "line 9: set x to \"a\". x is a number, so it cannot be set to text (line 8 made it a number)."
            ]
        );
        assert_eq!(
            at("  run f\n"),
            ["line 8: run f. f needs 1 input: n; this call gives 0."]
        );
        assert!(at("  if yes\n    set y to 1\n  otherwise\n    set y to 2\n  repeat while no\n    show y\n").is_empty());
    }

    #[test]
    fn arithmetic_verbs_and_targets() {
        assert_eq!(
            start("  set xs to list of 1\n  add 5 to xs\n  show count of xs\n"),
            [
                "line 6: add 5 to xs. add works on numbers; to put an item at the end of xs, use append. Did you mean append 5 to xs?"
            ]
        );
        assert_eq!(
            start("  set n to 1\n  subtract \"a\" from n\n  multiply n by 2\n  show n\n"),
            ["line 6: subtract \"a\" from n. subtract works on numbers; \"a\" is text."]
        );
        assert_eq!(
            start("  set amount of item 1 of es to \"a\"\n  divide amout of item 1 of es by 2\n"),
            [
                "line 5: set amount of item 1 of es to \"a\". amount of item 1 of es is a number, so it cannot be set to text.",
                "line 6: divide amout of item 1 of es by 2. E has no field amout. Did you mean amount?"
            ]
        );
    }

    #[test]
    fn verbs_match_types() {
        assert_eq!(
            start("  set xs to list of 1\n  add 5 to xs\n  show count of xs\n"),
            [
                "line 6: add 5 to xs. add works on numbers; to put an item at the end of xs, use append. Did you mean append 5 to xs?"
            ]
        );
        assert_eq!(
            start("  set n to 1\n  append 5 to n\n  show n\n"),
            ["line 6: append 5 to n. append works on lists and tables; n is a number."]
        );
        assert_eq!(
            start("  append 5 to es\n"),
            ["line 5: append 5 to es. es holds E; 5 is a number."]
        );
        assert_eq!(
            start("  set n to 1\n  load n\n  show n\n"),
            ["line 6: load n. load works on tables; n is a number."]
        );
        assert_eq!(
            start("  if 1\n    show 1\n"),
            ["line 5: if 1. The condition of if must be yes or no; 1 is a number."]
        );
        assert_eq!(
            start("  for each x in 3\n    show x\n"),
            ["line 5: for each x in 3. for each … in walks a list or table; 3 is a number."]
        );
        assert_eq!(
            start("  ask 3 into c\n  show c\n"),
            ["line 5: ask 3 into c. The question must be text; 3 is a number."]
        );
        assert!(start("  load es\n  for each e in es\n    show amount of e\n  for each e from 1 to 3\n    show e\n  save es\n").is_empty());
    }

    #[test]
    fn branches_run_and_save_are_checked() {
        assert_eq!(
            start("  if yes\n    show 1\n  otherwise if 1\n    show 2\n"),
            ["line 7: otherwise if 1. The condition of if must be yes or no; 1 is a number."]
        );
        assert_eq!(
            start("  if yes\n    set v to 1\n  otherwise\n    set v to \"a\"\n  show v\n"),
            [
                "line 8: set v to \"a\". v is a number, so it cannot be set to text (line 6 made it a number)."
            ]
        );
        assert_eq!(
            diags(&format!(
                "{HEAD}feature f\n  needs n as number\n  give n\nfeature start\n  run f with \"a\"\n"
            )),
            ["line 8: run f with \"a\". The input n of f is a number; \"a\" is text."]
        );
        assert_eq!(
            start("  set n to 1\n  save n\n  show n\n"),
            ["line 6: save n. save works on tables; n is a number."]
        );
    }

    fn in_test(lines: &str) -> Vec<String> {
        diags(&format!(
            "{HEAD}feature start\n  show 1\ntest \"t\"\n{lines}"
        ))
    }

    #[test]
    fn input_answers_must_be_text() {
        assert_eq!(
            in_test("  input 5\n"),
            ["line 7: input 5. An input answer must be text; 5 is a number."]
        );
        assert_eq!(
            in_test("  input \"a\", yes\n"),
            ["line 7: input \"a\", yes. An input answer must be text; yes is a truth."]
        );
        assert_eq!(
            in_test("  input (list of 1, 2)\n"),
            [
                "line 7: input (list of 1, 2). An input answer must be text; (list of 1, 2) is a list of number."
            ]
        );
    }

    #[test]
    fn variables_and_features_are_checked_by_their_type() {
        assert_eq!(
            in_test("  set n to 3\n  input n\n  show n\n"),
            ["line 8: input n. An input answer must be text; n is a number."]
        );
        let with = |feature: &str| {
            let head = format!("{HEAD}feature word\n  give {feature}\n");
            diags(&format!(
                "{head}feature start\n  show 1\ntest \"t\"\n  input word\n"
            ))
        };
        assert_eq!(
            with("3"),
            ["line 9: input word. An input answer must be text; word is a number."]
        );
        assert!(with("\"x\"").is_empty());
        assert!(in_test("  set a to \"x\"\n  input a, \"b\"\n  show a\n").is_empty());
    }

    #[test]
    fn input_outside_a_test_gives_one_error() {
        assert_eq!(
            start("  input 5\n"),
            ["line 5: input 5. input can only be used inside a test."]
        );
    }

    #[test]
    fn text_answers_check_clean() {
        assert!(in_test("  input \"a\", \"b\"\n").is_empty());
    }

    #[test]
    fn spec_9_input_example_still_checks() {
        assert!(
            in_test("  input \"Lunch\", \"120\"\n  input \"Dinner\", \"300\", \"food\"\n")
                .is_empty()
        );
    }

    #[test]
    fn placement_rules() {
        assert_eq!(
            start("  skip\n"),
            ["line 5: skip. skip can only be used inside a loop."]
        );
        assert_eq!(
            start("  expect 1 is 1\n"),
            ["line 5: expect 1 is 1. expect can only be used inside a test."]
        );
        assert_eq!(
            start("  input \"a\"\n"),
            ["line 5: input \"a\". input can only be used inside a test."]
        );
        assert_eq!(
            start("  show count of shown\n"),
            ["line 5: show count of shown. shown can only be used inside a test."]
        );
        assert_eq!(
            start("  set x to 1\n  show x\n  for each x in es\n    show 1\n"),
            [
                "line 7: for each x in es. x is already a variable in this feature; pick another name for the loop."
            ]
        );
        assert!(
            start(
                "  for each x in es\n    show amount of x\n  for each x from 1 to 3\n    show x\n"
            )
            .is_empty()
        );
        let test = format!(
            "{HEAD}feature start\n  show 1\ntest \"t\"\n  input \"a\"\n  expect count of shown is 0\n"
        );
        assert!(diags(&test).is_empty());
        assert_eq!(
            start("  repeat while no\n    stop\n  stop\n"),
            ["line 7: stop. stop can only be used inside a loop."]
        );
    }

    #[test]
    fn variables_can_be_read_above_their_first_set() {
        assert_eq!(
            diags("feature start\n  show a\n  set a to 1\n"),
            [
                "line 2: show a. a may not have a value here; it is first set on line 3. Set it before this line."
            ]
        );
        assert_eq!(
            diags("feature start\n  show b\n  set a to 1\n  show a\n"),
            ["line 2: show b. b has no value."]
        );
        assert_eq!(
            start("  for each e in es\n    set t to amount of e\n  show t\n"),
            [
                "line 7: show t. t may not have a value here; it is first set inside the loop on line 5. Set it before the loop."
            ]
        );
    }

    #[test]
    fn pre_pass_resolves_forward_reads() {
        assert_eq!(
            start("  set a to b\n  set b to 1\n  set a to \"x\"\n  show a, b\n"),
            [
                "line 5: set a to b. b may not have a value here; it is first set on line 6. Set it before this line.",
                "line 7: set a to \"x\". a is a number, so it cannot be set to text (line 5 made it a number)."
            ]
        );
    }

    const NESTED: &str = "record Student\n  n as number\nrecord Box\n  s as Student or nothing\n  m as number or nothing\nrecord Pair\n  a as Student\nfeature take\n  needs x as Student or nothing\n  show 1\nfeature need\n  needs x as Student\n  show 1\n";
    fn nested(lines: &str) -> Vec<String> {
        diags(&format!(
            "{NESTED}feature start\n  set st to Student with n 1\n  set b to Box with s st, m 5\n  set p to Pair with a st\n  show st, b, p\n{lines}"
        ))
    }

    #[test]
    fn a_value_fits_its_maybe() {
        assert_eq!(
            nested("  set s of b to st\n  run take with st\n  set m of b to 6\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            nested("  set a of p to s of b\n"),
            [
                "line 19: set a of p to s of b. s of b may be nothing here. Check it with if s of b is not nothing first."
            ]
        );
        assert_eq!(
            nested("  run need with s of b\n"),
            [
                "line 19: run need with s of b. s of b may be nothing here. Check it with if s of b is not nothing first."
            ]
        );
    }

    #[test]
    fn is_compares_a_maybe_with_its_value_either_way() {
        assert_eq!(
            nested(
                "  set r1 to s of b is st\n  set r2 to st is s of b\n  set r3 to m of b is 5\n  set r4 to s of b is s of b\n  show r1, r2, r3, r4\n"
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            nested("  set r to st is m of b\n  show r\n"),
            [
                "line 19: set r to st is m of b. is compares two values of the same type; st is Student and m of b is number or nothing."
            ]
        );
    }

    #[test]
    fn a_new_variable_fits_its_maybe_and_not_the_reverse() {
        let at = |lines: &str| {
            diags(&format!(
                "record Student\n  n as number\nfeature start\n{lines}"
            ))
        };
        assert_eq!(
            at(
                "  set best to nothing as Student\n  set s to Student with n 1\n  set best to s\n  set best to nothing\n  show best\n"
            ),
            Vec::<String>::new()
        );
        assert_eq!(
            at(
                "  set s to Student with n 1\n  set best to s\n  set best to nothing as Student\n  show best\n"
            ),
            [
                "line 6: set best to nothing as Student. best is Student, so it cannot be set to Student or nothing (line 5 made it Student)."
            ]
        );
    }

    #[test]
    fn nothing_needs_a_type() {
        let at = |records: &str, lines: &str| diags(&format!("{records}feature start\n{lines}"));
        let student = "record Student\n  n as number\n";
        assert_eq!(
            at(student, "  set best to nothing\n  show best\n"),
            [
                "line 4: set best to nothing. nothing needs a type here, as in set best to nothing as Student."
            ]
        );
        assert_eq!(
            at("", "  show nothing\n"),
            ["line 2: show nothing. nothing needs a type here, as in set x to nothing as number."]
        );
        assert_eq!(
            at(student, "  set x to nothing + 1\n  show x\n"),
            [
                "line 4: set x to nothing + 1. nothing needs a type here, as in set x to nothing as Student."
            ]
        );
    }

    #[test]
    fn inputs_take_nothing() {
        assert_eq!(nested("  run take with nothing\n"), Vec::<String>::new());
        assert_eq!(
            nested("  run need with nothing\n"),
            [
                "line 19: run need with nothing. The input x of need is Student, so it cannot be nothing."
            ]
        );
        assert_eq!(
            nested("  set b to Box with s nothing, m nothing\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn nothing_cannot_go_where_a_value_is_wanted() {
        assert_eq!(
            nested("  set a of p to nothing\n"),
            ["line 19: set a of p to nothing. a of p is Student, so it cannot be nothing."]
        );
        assert_eq!(
            nested("  set st to nothing\n"),
            ["line 19: set st to nothing. st is Student, so it cannot be nothing."]
        );
        assert_eq!(
            nested("  set q to Pair with a nothing\n  show q\n"),
            [
                "line 19: set q to Pair with a nothing. The field a of Pair is Student, so it cannot be nothing."
            ]
        );
    }

    #[test]
    fn only_maybes_are_nothing() {
        assert_eq!(
            nested("  set r to s of b is nothing\n  set q to m of b is not nothing\n  show r, q\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            nested("  set r to st is nothing\n  show r\n"),
            ["line 19: set r to st is nothing. st is Student, so it is never nothing."]
        );
        assert_eq!(
            nested("  set r to 5 is not nothing\n  show r\n"),
            ["line 19: set r to 5 is not nothing. 5 is a number, so it is never nothing."]
        );
    }

    #[test]
    fn boxed_marks_plain_values_into_maybes() {
        use crate::ast::ExprKind;
        use crate::ast::stmt::StmtKind as K;
        let text = "record Box\n  m as number or nothing\n  t as truth or nothing\nfeature numeric\n  needs k as number or nothing\n  show 1\nfeature start\n  set b to Box with m 7, t yes\n  set n to 4\n  set v to m of b\n  set v to 5\n  set m of b to 6\n  set m of b to nothing\n  set m of b to m of b\n  run numeric with 8\n  set t to 5 is m of b\n  set u to m of b is 9\n  set t of b to no\n  show b, n, t, u, v\n";
        let src = crate::source::Source::new(text);
        let program = crate::parse_source(&src).unwrap();
        let info = crate::check::check(&program, &src)
            .types
            .expect("checks clean");
        let start = program.features().find(|f| f.name == "start").unwrap();
        let value = |i: usize| match &start.body[i].kind {
            K::Set { value, .. } => value,
            _ => unreachable!(),
        };
        let field = |i: usize| match &value(0).kind {
            ExprKind::BuildRecord { fields, .. } => fields[i].1.id,
            _ => unreachable!(),
        };
        let input = match &start.body[7].kind {
            K::Run { inputs, .. } => inputs[0].id,
            _ => unreachable!(),
        };
        let left = match &value(8).kind {
            ExprKind::Compare { left, .. } => left.id,
            _ => unreachable!(),
        };
        let right = match &value(9).kind {
            ExprKind::Compare { right, .. } => right.id,
            _ => unreachable!(),
        };
        let mut want = vec![
            field(0),
            field(1),
            value(3).id,
            value(4).id,
            input,
            left,
            right,
            value(10).id,
        ];
        want.sort();
        assert_eq!(info.boxed.iter().copied().collect::<Vec<_>>(), want);
        for plain in [1, 5, 6] {
            assert!(
                !info.boxed.contains(&value(plain).id),
                "stmt {plain} is marked"
            );
        }
    }
}
