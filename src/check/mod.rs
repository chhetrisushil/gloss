pub mod combine;
pub mod expr;
mod features;
mod flow;
mod mutation;
pub mod names;
mod narrow;
mod order;
pub mod resolve;
pub mod rules;
mod saving;
pub mod similar;
pub mod stmt;
mod types;
pub mod uses;
pub use types::View;
mod walking;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::ast::program::{FeatureDecl, Program};
use crate::ast::{Expr, ExprId};
use crate::diag::{self, Diagnostic};
use crate::program::load::{Loaded, Unit};
use crate::program::{key, shown};
use crate::source::Source;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Number,
    Text,
    Truth,
    Record(String),
    List(Box<Ty>),
    Table {
        table: String,
        record: String,
    },
    /// A feature that gives no value.
    NoValue,
    /// The type of a bare `nothing`, which fits any `T or nothing`.
    NothingLit,
    /// `T or nothing`: the value, or no value.
    Maybe(Box<Ty>),
    Error,
}

/// What a name in an expression refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameKind {
    Variable,
    LoopVariable,
    Input,
    Table,
    /// A feature with no inputs, used by its name.
    FeatureCall,
}

/// A loop variable and the line of the loop that makes it, where its scope starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopVar {
    pub name: String,
    pub ty: Ty,
    pub line: u32,
}

/// What the checker found out about one test body.
pub struct TestInfo {
    pub title: String,
    pub vars: Vec<(String, Ty, u32)>,
    pub loops: Vec<LoopVar>,
}

pub struct FeatureInfo {
    pub inputs: Vec<(String, Ty)>,
    pub result: Ty,
    pub gives: Vec<(u32, Ty)>,
    /// True when every give's type is unknown only because it waits on a feature result
    /// that is itself unknown (a cycle), with no error of its own.
    pub cycle: bool,
    pub vars: Vec<(String, Ty, u32)>,
    pub loops: Vec<LoopVar>,
}

#[derive(Default)]
pub struct TypeInfo {
    pub expr_types: Vec<Option<Ty>>,
    pub features: BTreeMap<String, FeatureInfo>,
    /// What each `Name` expression refers to.
    pub names: BTreeMap<ExprId, NameKind>,
    /// Each expression of type number or truth that is stored, passed or compared where a
    /// `T or nothing` is wanted. Lowering puts exactly these in a box.
    pub boxed: BTreeSet<ExprId>,
    /// Each read of a `T or nothing` path inside a check, recorded in `expr_types` as `T`.
    pub narrowed: BTreeSet<ExprId>,
    /// One entry per test, in source order.
    pub tests: Vec<TestInfo>,
}

pub struct CheckResult {
    pub diagnostics: Vec<Diagnostic>,
    pub types: Option<TypeInfo>,
}

pub struct Ctx<'a> {
    /// Every file of the program; `units[0]` is the main file.
    pub units: &'a [Unit],
    /// The file being checked: `program` and `src` are its program and source.
    pub current: usize,
    /// The main file's name, as another file writes it after `of`.
    pub main_name: &'a str,
    pub program: &'a Program,
    pub src: &'a Source,
    pub diags: Vec<Diagnostic>,
    /// The messages of references that `of FILE` resolution refuses, kept apart so each is
    /// said once however often the checks look the reference up.
    refused: Vec<Diagnostic>,
    /// How many times a feature result that is still unknown was looked up.
    pub pending: usize,
    pub names: BTreeMap<ExprId, NameKind>,
    pub boxed: BTreeSet<ExprId>,
    pub narrowed: BTreeSet<ExprId>,
    features: HashMap<&'a str, &'a FeatureDecl>,
    declared: HashMap<&'a str, &'static str>,
}

impl<'a> Ctx<'a> {
    pub fn new(loaded: &'a Loaded) -> Self {
        let mut ctx = Ctx {
            units: &loaded.units,
            current: 0,
            main_name: &loaded.main_name,
            program: &loaded.units[0].program,
            src: &loaded.units[0].src,
            diags: Vec::new(),
            refused: Vec::new(),
            pending: 0,
            names: BTreeMap::new(),
            boxed: BTreeSet::new(),
            narrowed: BTreeSet::new(),
            features: HashMap::new(),
            declared: HashMap::new(),
        };
        ctx.set_current(0);
        ctx
    }

    /// Makes unit `index` the file being checked: its program and source, and its names.
    pub fn set_current(&mut self, index: usize) {
        let units = self.units;
        let unit = &units[index];
        self.current = index;
        self.program = &unit.program;
        self.src = &unit.src;
        self.features.clear();
        self.declared.clear();
        for t in self.program.tables() {
            self.declared.entry(t.name.as_str()).or_insert("a table");
        }
        for f in self.program.features() {
            self.features.entry(f.name.as_str()).or_insert(f);
            self.declared.entry(f.name.as_str()).or_insert("a feature");
        }
        for r in self.program.records() {
            self.declared.entry(r.name.as_str()).or_insert("a record");
        }
    }

    /// The path of the current file; `None` for the main file.
    pub fn path(&self) -> Option<&'a str> {
        let units = self.units;
        units[self.current].path.as_deref()
    }

    /// An error at `line` of the current file.
    pub fn error(&self, line: u32, problem: impl Into<String>) -> Diagnostic {
        self.error_in(self.current, line, problem)
    }

    /// A warning at `line` of the current file.
    pub fn warning(&self, line: u32, problem: impl Into<String>) -> Diagnostic {
        self.warning_in(self.current, line, problem)
    }

    /// An error at `line` of unit `unit`.
    pub fn error_in(&self, unit: usize, line: u32, problem: impl Into<String>) -> Diagnostic {
        let src = &self.units[unit].src;
        self.tag(unit, Diagnostic::error(src, line, problem))
    }

    /// A warning at `line` of unit `unit`.
    pub fn warning_in(&self, unit: usize, line: u32, problem: impl Into<String>) -> Diagnostic {
        let src = &self.units[unit].src;
        self.tag(unit, Diagnostic::warning(src, line, problem))
    }

    fn tag(&self, unit: usize, d: Diagnostic) -> Diagnostic {
        match self.units[unit].path.as_deref() {
            Some(p) => d.in_file(unit as u32, p),
            None => d,
        }
    }

    /// Records that `e`, of type `got`, is stored where `want` is wanted, so lowering boxes it
    /// when `want` is `T or nothing` and `got` is a plain number or truth.
    pub fn mark_boxed(&mut self, e: &Expr, got: &Ty, want: &Ty) {
        if types::boxes(got, want) {
            self.boxed.insert(e.id);
        }
    }

    /// The key of `name` in the current file.
    pub fn own_key(&self, name: &str) -> String {
        key(self.path(), name)
    }

    /// A key as a message in the current file shows it: `NAME of PATH` in another file.
    pub fn shown(&self, key: &str) -> String {
        shown(key, self.path(), self.main_name)
    }

    /// The file messages are written in, for showing a type with `describe` or `described`.
    pub fn view(&self) -> View<'a> {
        View {
            here: self.path(),
            main: self.main_name,
        }
    }

    /// The first feature declared with this name.
    pub fn feature(&self, name: &str) -> Option<&'a FeatureDecl> {
        self.features.get(name).copied()
    }

    /// What a name is already used for ("a feature", "a table" or "a record"), if anything.
    pub fn declared_as(&self, name: &str) -> Option<&'static str> {
        self.declared.get(name).copied()
    }
}

/// Runs every check pass over one file; `types` is `Some` only when no errors were found.
pub fn check(program: &Program, src: &Source) -> CheckResult {
    let loaded = Loaded {
        main_name: "main.gloss".to_string(),
        units: vec![Unit {
            path: None,
            src: src.clone(),
            written: src.clone(),
            program: program.clone(),
        }],
    };
    check_units(&loaded)
}

/// Runs every check pass over a program's files; `types` is `Some` only when no errors were found.
pub fn check_units(loaded: &Loaded) -> CheckResult {
    let mut ctx = Ctx::new(loaded);
    for i in 0..loaded.units.len() {
        ctx.set_current(i);
        names::check_program(&mut ctx);
    }
    let info = check_bodies(&mut ctx);
    let refused = std::mem::take(&mut ctx.refused);
    ctx.diags.extend(refused);
    diag::sort(&mut ctx.diags);
    let types = (!ctx.diags.iter().any(Diagnostic::is_error)).then_some(info);
    CheckResult {
        diagnostics: ctx.diags,
        types,
    }
}

/// Checks the bodies of every file in load order, with every feature's result known.
fn check_bodies(ctx: &mut Ctx) -> TypeInfo {
    let mut info = TypeInfo::default();
    let results = features::infer_results(ctx);
    let graph = walking::Graph::of(ctx);
    for unit in 0..ctx.units.len() {
        ctx.set_current(unit);
        check_unit_bodies(ctx, &results, &graph, &mut info);
    }
    info.names = std::mem::take(&mut ctx.names);
    info.boxed = std::mem::take(&mut ctx.boxed);
    info.narrowed = std::mem::take(&mut ctx.narrowed);
    info
}

/// Checks every feature of the current file, then every test, then the passes over the file.
fn check_unit_bodies(
    ctx: &mut Ctx,
    results: &BTreeMap<String, Ty>,
    graph: &walking::Graph,
    info: &mut TypeInfo,
) {
    let program = ctx.program;
    let known = flow::Known::of_program(program);
    for f in program.features() {
        let kept = ctx.diags.len();
        let inputs = features::inputs_of(ctx, f);
        let checked = stmt::check_body(ctx, results, &inputs, &f.body, false, &mut info.expr_types);
        features::check_result(ctx, f, &checked, kept);
        features::check_gives(ctx, f, &checked);
        flow::check_flow(ctx, &known, &inputs, &f.body);
        rules::check_rules(ctx, &info.expr_types, &f.body);
        mutation::check_mutation(ctx, &inputs, &f.body);
        info.features.insert(ctx.own_key(&f.name), checked);
    }
    for t in program.tests() {
        let checked = stmt::check_body(ctx, results, &[], &t.body, true, &mut info.expr_types);
        info.tests.push(TestInfo {
            title: t.title.clone(),
            vars: checked.vars,
            loops: checked.loops,
        });
        flow::check_flow(ctx, &known, &[], &t.body);
        rules::check_rules(ctx, &info.expr_types, &t.body);
        mutation::check_mutation(ctx, &[], &t.body);
    }
    walking::check_walking(ctx, graph);
    saving::check_saving(ctx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::stmt::Stmt;
    use crate::ast::{ExprKind, walk};

    fn names_in(stmts: &[Stmt], out: &mut Vec<(ExprId, String)>) {
        walk::for_each_stmt(stmts, &mut |s| {
            walk::for_each_expr_of(&s.kind, &mut |e| {
                if let ExprKind::Name(n) = &e.kind {
                    out.push((e.id, n.clone()));
                }
            });
        });
    }

    #[test]
    fn errors_and_warnings_name_the_current_file() {
        use crate::program::folder::MemFolder;
        let folder = MemFolder::new(&[("d/a.gloss", "feature f\n  show 1\n")]);
        let main = "use \"d/a.gloss\"\nfeature start\n  show 1\n";
        let (ds, loaded) = crate::program::load::load("main.gloss", main, &folder);
        assert_eq!(ds, []);
        let loaded = loaded.unwrap();
        let mut ctx = Ctx::new(&loaded);
        assert_eq!(ctx.path(), None);
        assert_eq!(ctx.error(2, "bad").render(), "line 2: feature start. bad.");
        ctx.set_current(1);
        assert_eq!(ctx.path(), Some("d/a.gloss"));
        assert_eq!(ctx.feature("f").map(|f| f.line), Some(1));
        assert!(ctx.feature("start").is_none());
        let e = ctx.error(2, "bad");
        assert_eq!(e.render(), "d/a.gloss line 2: show 1. bad.");
        assert_eq!(e.file, Some((1, "d/a.gloss".to_string())));
        let w = ctx.warning(1, "odd");
        assert_eq!(w.render(), "d/a.gloss line 1: warning: feature f. odd.");
        ctx.set_current(0);
        assert!(ctx.error(1, "x").file.is_none());
    }

    fn checked(main: &str, files: &[(&str, &str)]) -> CheckResult {
        let folder = crate::program::folder::MemFolder::new(files);
        let (ds, loaded) = crate::program::load::load("main.gloss", main, &folder);
        assert_eq!(ds, []);
        check_units(&loaded.unwrap())
    }

    #[test]
    fn the_bodies_of_a_used_file_are_checked_and_name_the_file() {
        let main = "use \"a.gloss\"\nfeature start\n  show 1\n";
        let a = "feature f\n  show nope\ntest \"t\"\n  set n to 1\n  set n to n + \"x\"\n";
        let got: Vec<String> = checked(main, &[("a.gloss", a)])
            .diagnostics
            .iter()
            .map(Diagnostic::render)
            .collect();
        assert!(got.contains(&"a.gloss line 2: show nope. nope has no value.".to_string()));
        assert!(
            got.iter().any(|d| d.starts_with("a.gloss line 5:")),
            "{got:?}"
        );
    }

    #[test]
    fn the_tests_of_every_file_follow_in_load_order() {
        let main = "use \"a.gloss\"\nfeature start\n  show 1\ntest \"m\"\n  show 1\n";
        let a = "feature f\n  show 1\ntest \"x\"\n  set n to 1\n  show n\ntest \"y\"\n  show 2\n";
        let info = checked(main, &[("a.gloss", a)]).types.expect("checks");
        let titles: Vec<&str> = info.tests.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["m", "x", "y"]);
        assert_eq!(info.tests[1].vars, [("n".to_string(), Ty::Number, 4)]);
        assert!(info.features.contains_key("start"));
        assert!(info.features.contains_key("a.gloss/f"));
    }

    fn lines(main: &str, files: &[(&str, &str)]) -> Vec<String> {
        let result = checked(main, files);
        result.diagnostics.iter().map(Diagnostic::render).collect()
    }

    const PRINT: &str = "feature print\n  needs n as number\n  show n\n";

    #[test]
    fn run_of_another_file_checks_its_inputs() {
        let main = "use \"r.gloss\"\nfeature start\n  run print of r.gloss with \"x\"\n";
        assert_eq!(
            lines(main, &[("r.gloss", PRINT)]),
            [
                "line 3: run print of r.gloss with \"x\". The input n of print of r.gloss is a number; \"x\" is text."
            ]
        );
        let main = "use \"r.gloss\"\nfeature start\n  run print of r.gloss\n";
        assert_eq!(
            lines(main, &[("r.gloss", PRINT)]),
            ["line 3: run print of r.gloss. print of r.gloss needs 1 input: n; this call gives 0."]
        );
    }

    #[test]
    fn a_call_of_another_file_has_its_result_type() {
        let m = "feature double\n  needs n as number\n  give n * 2\n";
        let main =
            "use \"m.gloss\"\nfeature start\n  set n to double of m.gloss with 2\n  show n + 1\n";
        assert_eq!(lines(main, &[("m.gloss", m)]), [] as [&str; 0]);
        let main = "use \"m.gloss\"\nfeature start\n  set n to double of m.gloss with 2\n  show n + \"x\"\n";
        let got = lines(main, &[("m.gloss", m)]);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("needs numbers on both sides"), "{got:?}");
    }

    #[test]
    fn a_bare_feature_of_another_file() {
        let t = "feature total\n  give 4\nfeature two\n  needs n as number\n  give n\n";
        let main = "use \"t.gloss\"\nfeature start\n  show total of t.gloss + 1\n";
        assert_eq!(lines(main, &[("t.gloss", t)]), [] as [&str; 0]);
        let main = "use \"t.gloss\"\nfeature start\n  show two of t.gloss\n";
        assert_eq!(
            lines(main, &[("t.gloss", t)]),
            [
                "line 3: show two of t.gloss. two of t.gloss needs 1 input: n, as in two of t.gloss with ...."
            ]
        );
    }

    #[test]
    fn features_in_two_files_may_call_each_other() {
        let a = "use \"main.gloss\"\nfeature ping\n  needs n as number\n  if n is 0\n    give 0\n  give pong of main.gloss with n - 1\n";
        let main = "use \"a.gloss\"\nfeature pong\n  needs n as number\n  if n is 0\n    give 1\n  give ping of a.gloss with n - 1\nfeature start\n  show (pong with 3)\n";
        assert_eq!(lines(main, &[("a.gloss", a)]), [] as [&str; 0]);
        let a = "use \"main.gloss\"\nfeature ping\n  needs n as number\n  give pong of main.gloss with n\n";
        let main = "use \"a.gloss\"\nfeature pong\n  needs n as number\n  give ping of a.gloss with n\nfeature start\n  show (pong with 3)\n";
        let got = lines(main, &[("a.gloss", a)]);
        assert_eq!(
            got,
            [
                "line 2: feature pong. cannot work out what pong gives; add a give that does not call pong.",
                "a.gloss line 2: feature ping. cannot work out what ping gives; add a give that does not call ping."
            ]
        );
    }

    #[test]
    fn a_feature_result_inferred_across_files() {
        let a = "use \"b.gloss\"\nfeature f\n  give g of b.gloss\n";
        let b = "feature g\n  give \"x\"\n";
        let main = "use \"a.gloss\"\nfeature start\n  set n to f of a.gloss\n  show n + 1\n";
        let got = lines(main, &[("a.gloss", a), ("b.gloss", b)]);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("needs numbers on both sides"), "{got:?}");
    }

    #[test]
    fn two_features_named_alike_with_different_results() {
        let t = "feature total\n  give \"text\"\n";
        let main = "use \"t.gloss\"\nfeature total\n  give 5\nfeature start\n  show total + 1\n  show total of t.gloss + 1\n  show (total is 5)\n  show (total of t.gloss is \"text\")\n";
        let got = lines(main, &[("t.gloss", t)]);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].starts_with("line 6:"), "{got:?}");
        assert!(got[0].contains("needs numbers on both sides"), "{got:?}");
    }

    const EXPENSE: &str = "record Expense\n  amount as number\n";

    #[test]
    fn a_record_of_another_file_builds() {
        let main = "use \"b.gloss\"\nfeature start\n  set e to Expense of b.gloss with amount 3\n  set l to empty list of Expense of b.gloss\n  set m to nothing as Expense of b.gloss\n  show e, l, (m is nothing)\n";
        assert_eq!(lines(main, &[("b.gloss", EXPENSE)]), [] as [&str; 0]);
        let main = "use \"b.gloss\"\nfeature start\n  set e to Expense of b.gloss with amount \"x\"\n  show e\n";
        assert_eq!(
            lines(main, &[("b.gloss", EXPENSE)]),
            [
                "line 3: set e to Expense of b.gloss with amount \"x\". The field amount of Expense of b.gloss is a number; \"x\" is text."
            ]
        );
    }

    #[test]
    fn a_record_of_another_file_builds_and_reads_fields() {
        let b = "record Expense\n  amount as number\n  tag as text\nfeature make\n  give Expense with amount 2, tag \"t\"\n";
        let main = "use \"b.gloss\"\nfeature start\n  set e to make of b.gloss\n  set e2 to Expense of b.gloss with amount 1, tag \"u\"\n  show amount of e + amount of e2, tag of e\n  set amount of e2 to 5\n";
        assert_eq!(lines(main, &[("b.gloss", b)]), [] as [&str; 0]);
        let main = "use \"b.gloss\"\nfeature start\n  set e to make of b.gloss\n  show price of e\n  set price of e to 1\n";
        assert_eq!(
            lines(main, &[("b.gloss", b)]),
            [
                "line 4: show price of e. Expense of b.gloss has no field price.",
                "line 5: set price of e to 1. Expense of b.gloss has no field price."
            ]
        );
    }

    #[test]
    fn two_records_with_one_name_are_different_types() {
        let main = "use \"b.gloss\"\nrecord Expense\n  amount as number\nfeature take\n  needs e as Expense of b.gloss\n  show 1\nfeature start\n  set e to Expense with amount 1\n  run take with e\n";
        assert_eq!(
            lines(main, &[("b.gloss", EXPENSE)]),
            ["line 9: run take with e. The input e of take is Expense of b.gloss; e is Expense."]
        );
        let b = "use \"main.gloss\"\nfeature take\n  needs e as Expense of main.gloss\n  show 1\n";
        let main = "use \"b.gloss\"\nrecord Expense\n  amount as number\nfeature start\n  set e to Expense with amount 1\n  run take of b.gloss with e\n";
        assert_eq!(lines(main, &[("b.gloss", b)]), [] as [&str; 0]);
    }

    #[test]
    fn a_needs_line_takes_a_record_of_another_file() {
        let b = "use \"c.gloss\"\nfeature make\n  give Expense of c.gloss with amount 2\n";
        let main = "use \"b.gloss\"\nuse \"c.gloss\"\nfeature show_it\n  needs e as Expense of c.gloss\n  show 1\nfeature start\n  run show_it with make of b.gloss\n";
        assert_eq!(
            lines(main, &[("b.gloss", b), ("c.gloss", EXPENSE)]),
            [] as [&str; 0]
        );
        let main = "use \"c.gloss\"\nfeature show_it\n  needs e as Expense of c.gloss\n  show 1\nfeature start\n  run show_it with 3\n";
        assert_eq!(
            lines(main, &[("c.gloss", EXPENSE)]),
            [
                "line 6: run show_it with 3. The input e of show_it is Expense of c.gloss; 3 is a number."
            ]
        );
    }

    const ROWS: &str = "record Expense\n  amount as number\ntable rows of Expense in \"r.csv\"\n";

    #[test]
    fn count_and_for_each_over_a_table_of_another_file() {
        let main = "use \"d.gloss\"\nfeature start\n  show count of rows of d.gloss\n  for each e in rows of d.gloss\n    show amount of e + 1\n  set all to rows of d.gloss\n  show count of all\n";
        assert_eq!(lines(main, &[("d.gloss", ROWS)]), [] as [&str; 0]);
        let main = "use \"d.gloss\"\nfeature start\n  for each e in rows of d.gloss\n    show e + 1\n  show amount of rows of d.gloss\n";
        let got = lines(main, &[("d.gloss", ROWS)]);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[0].contains("Expense of d.gloss"), "{got:?}");
        assert!(got[1].contains("the table rows of d.gloss"), "{got:?}");
    }

    #[test]
    fn a_table_of_another_file_is_its_own_type() {
        let main = "use \"d.gloss\"\nrecord Expense\n  amount as number\ntable rows of Expense in \"m.csv\"\nfeature start\n  for each e in rows of d.gloss\n    show amount of e\n  for each f in rows\n    show amount of f\n";
        let got = lines(main, &[("d.gloss", ROWS)]);
        assert_eq!(got, [] as [&str; 0], "{got:?}");
        let main = "use \"d.gloss\"\nrecord Expense\n  amount as number\ntable rows of Expense in \"m.csv\"\nfeature take\n  needs l as list of Expense\n  show 1\nfeature start\n  run take with rows of d.gloss\n";
        let got = lines(main, &[("d.gloss", ROWS)]);
        assert_eq!(
            got,
            [
                "line 9: run take with rows of d.gloss. The input l of take is a list of Expense; rows of d.gloss is the table rows of d.gloss."
            ]
        );
    }

    fn in_d(body: &str) -> Vec<String> {
        let main = format!("use \"d.gloss\"\nfeature start\n{body}");
        lines(&main, &[("d.gloss", ROWS)])
    }

    #[test]
    fn load_and_save_a_table_of_another_file() {
        let all = "  load rows of d.gloss\n  append (Expense of d.gloss with amount 1) to rows of d.gloss\n  save rows of d.gloss\n  clear rows of d.gloss\n  save rows of d.gloss\n";
        assert_eq!(in_d(all), [] as [&str; 0]);
        assert_eq!(
            in_d("  load rows of d.gloss\n  append 1 to rows of d.gloss\n"),
            [
                "line 4: append 1 to rows of d.gloss. rows of d.gloss holds Expense of d.gloss; 1 is a number."
            ]
        );
        assert_eq!(
            in_d("  save rows of d.gloss\n"),
            [
                "line 3: save rows of d.gloss. rows of d.gloss is saved here but nothing in this program loads it. Add load rows of d.gloss before the first change, or clear rows of d.gloss if you mean to start the file again."
            ]
        );
        assert_eq!(
            in_d(
                "  append (Expense of d.gloss with amount 1) to rows of d.gloss\n  load rows of d.gloss\n  save rows of d.gloss\n"
            ),
            [
                "line 4: warning: load rows of d.gloss. load rows of d.gloss replaces the rows appended on line 3."
            ]
        );
    }

    #[test]
    fn two_tables_named_alike_are_kept_apart_by_the_loads_and_appends() {
        let main = "use \"d.gloss\"\ntable rows of Expense of d.gloss in \"m.csv\"\nfeature start\n  append (Expense of d.gloss with amount 1) to rows\n  load rows of d.gloss\n  load rows\n  save rows\n  save rows of d.gloss\n";
        let got = lines(main, &[("d.gloss", ROWS)]);
        let want = "line 6: warning: load rows. load rows replaces the rows appended on line 4.";
        assert_eq!(got, [want]);
    }

    #[test]
    fn a_table_of_another_file_never_changes_a_local_name() {
        let kept = "  set rows to nothing as Expense of d.gloss\n  set rows to Expense of d.gloss with amount 1\n  if rows is not nothing\n    load rows of d.gloss\n    clear rows of d.gloss\n    show amount of rows\n";
        assert_eq!(in_d(kept), [] as [&str; 0]);
        let walked = "  set rows to list of 1, 2\n  for each r in rows\n    clear rows of d.gloss\n    load rows of d.gloss\n    show r\n";
        assert_eq!(in_d(walked), [] as [&str; 0]);
        let take = "feature take\n  needs rows as list of number\n  append (Expense of d.gloss with amount 1) to rows of d.gloss\n";
        let main = format!("use \"d.gloss\"\n{take}feature start\n  show 1\n");
        assert_eq!(lines(&main, &[("d.gloss", ROWS)]), [] as [&str; 0]);
    }

    const WALKED: &str = "cannot change while the loop on line 3 walks it";

    #[test]
    fn a_loop_over_a_table_of_another_file_rejects_a_direct_change() {
        for change in [
            "load rows of d.gloss",
            "clear rows of d.gloss",
            "append (Expense of d.gloss with amount 1) to rows of d.gloss",
        ] {
            let body = format!("  for each e in rows of d.gloss\n    {change}\n    show e\n");
            let got = in_d(&body);
            let want = format!("line 4: {change}. rows of d.gloss {WALKED}.");
            assert_eq!(got, [want], "{change}");
        }
    }

    #[test]
    fn a_called_feature_that_changes_the_walked_table_of_another_file_is_caught() {
        let local = "feature grow\n  append (Expense of d.gloss with amount 1) to rows of d.gloss\nfeature wipe\n  clear rows of d.gloss\nfeature start\n  for each e in rows of d.gloss\n    run grow\n    run wipe\n    show e\n";
        let got = lines(&format!("use \"d.gloss\"\n{local}"), &[("d.gloss", ROWS)]);
        assert_eq!(
            got,
            [
                "line 8: run grow. rows of d.gloss cannot change while the loop on line 7 walks it: grow changes it.",
                "line 9: run wipe. rows of d.gloss cannot change while the loop on line 7 walks it: wipe changes it."
            ]
        );
        let d = format!(
            "{ROWS}feature add_row\n  append (Expense with amount 1) to rows\n  show 1\nfeature outer\n  run add_row\n"
        );
        let main = "use \"d.gloss\"\nfeature start\n  for each e in rows of d.gloss\n    run add_row of d.gloss\n    run outer of d.gloss\n    show e\n";
        assert_eq!(
            lines(main, &[("d.gloss", &d)]),
            [
                "line 4: run add_row of d.gloss. rows of d.gloss cannot change while the loop on line 3 walks it: add_row of d.gloss changes it.",
                "line 5: run outer of d.gloss. rows of d.gloss cannot change while the loop on line 3 walks it: outer of d.gloss changes it (through add_row of d.gloss)."
            ]
        );
    }

    #[test]
    fn a_called_feature_of_another_file_changing_its_own_table_is_fine() {
        let d =
            format!("{ROWS}feature add_row\n  append (Expense with amount 1) to rows\n  show 1\n");
        let main = "use \"d.gloss\"\nrecord Expense\n  amount as number\ntable rows of Expense in \"m.csv\"\nfeature start\n  for each e in rows\n    run add_row of d.gloss\n    show e\n";
        assert_eq!(lines(main, &[("d.gloss", &d)]), [] as [&str; 0]);
    }

    #[test]
    fn a_table_of_another_file_is_changed_by_load_and_clear_for_narrowing() {
        let program = crate::parse_source(&crate::source::Source::new(
            "feature start\n  load rows of d.gloss\n  clear rows\n",
        ))
        .unwrap();
        let f = program.features().next().unwrap();
        let mut got = Vec::new();
        for s in &f.body {
            narrow::changes(s, &mut |t| got.push(narrow::changed_path(t).root));
        }
        assert_eq!(got, ["rows of d.gloss", "rows"]);
    }

    #[test]
    fn a_table_whose_record_is_refused_never_takes_the_local_record_of_that_name() {
        let main = "record Expense\n  amount as number\ntable rows of Expense of zz.gloss in \"r.csv\"\nfeature start\n  for each e in rows\n    show price of e + 1\n";
        let got = lines(main, &[]);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(
            got[0].contains("zz.gloss is not used by this file"),
            "{got:?}"
        );
    }

    #[test]
    fn a_bare_name_in_one_file_never_finds_the_item_of_another() {
        let both = "record Expense\n  amount as number\nfeature total\n  give 1\n";
        let main = "use \"a.gloss\"\nrecord Expense\n  amount as number\nfeature total\n  give 1\nfeature start\n  show 1\n";
        let a =
            "feature f\n  set e to Expense with amount 1\n  show total\n  run total\n  show e\n";
        let got = lines(main, &[("a.gloss", a)]);
        for want in [
            "a.gloss line 2: set e to Expense with amount 1. There is no record named Expense.",
            "a.gloss line 3: show total. total has no value.",
            "a.gloss line 4: run total. There is no feature named total.",
        ] {
            assert!(got.contains(&want.to_string()), "{want}: {got:?}");
        }
        let main = "use \"a.gloss\"\nfeature start\n  set e to Expense with amount 1\n  show total, e\n  run total\n";
        let got = lines(main, &[("a.gloss", both)]);
        for want in [
            "line 3: set e to Expense with amount 1. There is no record named Expense.",
            "line 4: show total, e. total has no value.",
            "line 5: run total. There is no feature named total.",
        ] {
            assert!(got.contains(&want.to_string()), "{want}: {got:?}");
        }
    }

    #[test]
    fn check_units_of_one_unit_is_check() {
        let text = "feature start\n  show nope\n";
        let src = Source::new(text);
        let program = crate::parse_source(&src).unwrap();
        let loaded = Loaded {
            main_name: "main.gloss".into(),
            units: vec![Unit {
                path: None,
                src: src.clone(),
                written: src.clone(),
                program: program.clone(),
            }],
        };
        assert_eq!(
            check_units(&loaded).diagnostics,
            check(&program, &src).diagnostics
        );
    }

    #[test]
    fn nested_types_check() {
        let p = "record Line\n  n as number\nrecord Page\n  lines as list of Line\n  next as Page or nothing\n\
                 feature start\n  show 1\nfeature f\n  needs grid as list of list of number\n  show 1\n";
        assert_eq!(crate::check_source(p), []);
    }

    #[test]
    fn type_info_says_what_every_name_in_the_complete_example_refers_to() {
        let text = crate::testing::expenses();
        let src = Source::new(&text);
        let program = crate::parse_source(&src).unwrap();
        let info = check(&program, &src)
            .types
            .expect("the example checks clean");
        let mut found = Vec::new();
        for f in program.features() {
            names_in(&f.body, &mut found);
        }
        for t in program.tests() {
            names_in(&t.body, &mut found);
        }
        assert!(found.len() > 10);
        for (id, name) in &found {
            assert!(info.names.contains_key(id), "no entry for {name}");
        }
        let kinds: Vec<NameKind> = info.names.values().copied().collect();
        for kind in [
            NameKind::Variable,
            NameKind::LoopVariable,
            NameKind::Input,
            NameKind::Table,
        ] {
            assert!(kinds.contains(&kind), "no name is a {kind:?}");
        }
        let total = found.iter().find(|(_, n)| n == "total").unwrap();
        assert_eq!(info.names[&total.0], NameKind::Variable);
        assert_eq!(info.tests.len(), program.tests().count());
        let looped: Vec<&str> = info.features["category_total"]
            .loops
            .iter()
            .map(|l| l.name.as_str())
            .collect();
        assert_eq!(looped, ["expense"]);
        assert!(
            info.features["category_total"]
                .loops
                .iter()
                .all(|l| l.line > 0)
        );
    }

    #[test]
    fn type_info_has_feature_calls_and_test_variables() {
        let text = "feature one\n  give 1\nfeature start\n  show one\ntest \"t\"\n  set x to one\n  for each i from 1 to 2\n    show i, x\n";
        let src = Source::new(text);
        let program = crate::parse_source(&src).unwrap();
        let info = check(&program, &src).types.expect("checks clean");
        assert!(info.names.values().any(|k| *k == NameKind::FeatureCall));
        let test = &info.tests[0];
        assert_eq!(test.title, "t");
        assert_eq!(test.vars, [("x".to_string(), Ty::Number, 6)]);
        assert_eq!(
            test.loops,
            [LoopVar {
                name: "i".into(),
                ty: Ty::Number,
                line: 7
            }]
        );
    }
}
