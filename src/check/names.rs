use std::collections::HashMap;

use super::resolve::What;
use super::{Ctx, similar};
use crate::ast::program::{FeatureDecl, Item, Program};
use crate::ast::stmt::{Stmt, StmtKind, Target};
use crate::ast::walk::{for_each_expr_of, for_each_stmt};
use crate::ast::{ExprKind, ItemType, Type};
use crate::diag::Diagnostic;
use crate::program::{key, shown};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Record,
    Table,
    Feature,
}

impl Kind {
    fn noun(self) -> &'static str {
        match self {
            Kind::Record => "a record",
            Kind::Table => "a table",
            Kind::Feature => "a feature",
        }
    }
}

/// One reference written with `of FILE`.
struct FileRef {
    line: u32,
    what: What,
    name: String,
    file: String,
}

/// The table a target names in another file, looking through fields and items.
fn target_ref(t: &Target) -> Option<(&str, &str)> {
    match t {
        Target::Var(_) => None,
        Target::InFile { name, file } => Some((name, file)),
        Target::Field { of, .. } | Target::Item { of, .. } => target_ref(of),
    }
}

/// The record a type names in another file, looking through `list of`.
pub(super) fn type_ref(t: &ItemType) -> Option<(&str, &str)> {
    match t {
        ItemType::Record(name, Some(file)) => Some((name, file)),
        ItemType::List(inner) => type_ref(inner),
        _ => None,
    }
}

/// Every reference with `of FILE` in the current file, with the line it is on.
fn file_refs(program: &Program) -> Vec<FileRef> {
    let mut refs: Vec<FileRef> = Vec::new();
    let mut add = |line: u32, what: What, name: &str, file: &str| {
        let (name, file) = (name.to_string(), file.to_string());
        refs.push(FileRef {
            line,
            what,
            name,
            file,
        });
    };
    let body = |stmts: &[Stmt], add: &mut dyn FnMut(u32, What, &str, &str)| {
        for_each_stmt(stmts, &mut |s| {
            match &s.kind {
                StmtKind::Set { target, .. }
                | StmtKind::Add { target, .. }
                | StmtKind::Subtract { target, .. }
                | StmtKind::Multiply { target, .. }
                | StmtKind::Divide { target, .. }
                | StmtKind::Append { target, .. } => {
                    if let Some((n, f)) = target_ref(target) {
                        add(s.line, What::Table, n, f);
                    }
                }
                StmtKind::Run {
                    feature,
                    file: Some(f),
                    ..
                } => add(s.line, What::Feature, feature, f),
                StmtKind::Load(n, Some(f))
                | StmtKind::Save(n, Some(f))
                | StmtKind::Clear(n, Some(f)) => add(s.line, What::Table, n, f),
                _ => {}
            }
            for_each_expr_of(&s.kind, &mut |e| match &e.kind {
                ExprKind::InFile { name, file } => add(e.line, What::FeatureOrTable, name, file),
                ExprKind::Call {
                    feature,
                    file: Some(f),
                    ..
                } => add(e.line, What::Feature, feature, f),
                ExprKind::BuildRecord {
                    record,
                    file: Some(f),
                    ..
                } => add(e.line, What::Record, record, f),
                ExprKind::EmptyList(t) | ExprKind::Nothing(Some(t)) => {
                    if let Some((n, f)) = type_ref(t) {
                        add(e.line, What::Record, n, f);
                    }
                }
                _ => {}
            });
        });
    };
    for item in &program.items {
        match item {
            Item::Record(r) => {
                for f in r.fields() {
                    if let Some((n, file)) = type_ref(&f.ty.item) {
                        add(f.line, What::Record, n, file);
                    }
                }
            }
            Item::Table(t) => {
                if let Some(file) = &t.record_file {
                    add(t.line, What::Record, &t.record, file);
                }
            }
            Item::Feature(f) => {
                for i in &f.needs {
                    if let Some((n, file)) = type_ref(&i.ty.item) {
                        add(i.line, What::Record, n, file);
                    }
                }
                body(&f.body, &mut add);
            }
            Item::Test(t) => body(&t.body, &mut add),
            _ => {}
        }
    }
    refs
}

/// Resolves every `of FILE` reference of the current file (P11) and warns of a `use` that no
/// reference names.
fn file_references(ctx: &mut Ctx) {
    let mut refs = file_refs(ctx.program);
    refs.sort_by(|a, b| (a.line, &a.file, &a.name).cmp(&(b.line, &b.file, &b.name)));
    refs.dedup_by(|a, b| (a.line, &a.file, &a.name, a.what) == (b.line, &b.file, &b.name, b.what));
    for r in &refs {
        // The body checks type what resolves; a refusal is kept and said once.
        ctx.resolve(r.what, &r.name, Some(&r.file), r.line);
    }
    for u in &ctx.program.uses {
        if !refs.iter().any(|r| r.file == u.path) {
            let msg = format!("\"{}\" is used but nothing from it is named", u.path);
            ctx.diags.push(ctx.warning(u.line, msg));
        }
    }
}

pub fn check_program(ctx: &mut Ctx) {
    file_references(ctx);
    if ctx.current == 0 {
        start_rules(ctx);
    } else if let Some(f) = start_of(ctx.program) {
        let msg = "feature start belongs in the main file";
        ctx.diags.push(ctx.error(f.line, msg));
    }
    program_names(ctx);
    fields(ctx);
    input_names(ctx);
    test_titles(ctx);
    if ctx.current == 0 {
        table_files(ctx);
    }
    unknown_records(ctx);
    self_holding(ctx);
    flat_tables(ctx);
}

/// The feature `start` of a file, if it has one.
fn start_of(program: &Program) -> Option<&FeatureDecl> {
    program.features().find(|f| f.name == "start")
}

fn start_rules(ctx: &mut Ctx) {
    match start_of(ctx.program) {
        None => ctx.diags.push(Diagnostic::program(
            "This program has no feature start, so it has nowhere to begin",
        )),
        Some(f) => {
            if let Some(n) = f.needs.first() {
                let msg = "start cannot have a needs line; it is where the program begins";
                ctx.diags.push(ctx.error(n.line, msg));
            }
        }
    }
}

fn program_names(ctx: &mut Ctx) {
    let mut names: Vec<(&str, Kind, u32)> = Vec::new();
    names.extend(
        ctx.program
            .records()
            .map(|r| (&*r.name, Kind::Record, r.line)),
    );
    names.extend(
        ctx.program
            .tables()
            .map(|t| (&*t.name, Kind::Table, t.line)),
    );
    names.extend(
        ctx.program
            .features()
            .map(|f| (&*f.name, Kind::Feature, f.line)),
    );
    names.sort_by_key(|n| n.2);
    for (i, &(name, kind, line)) in names.iter().enumerate() {
        let earlier = &names[..i];
        let problem = if let Some(&(_, k, l)) = earlier.iter().find(|n| n.0 == name) {
            format!("{name} is already used on line {l} for {}", k.noun())
        } else if let Some(&(other, ..)) = earlier
            .iter()
            .find(|&&(o, k, _)| collides(name, kind, o, k))
        {
            format!("{name} and {other} differ only in case; rename one")
        } else {
            continue;
        };
        ctx.diags.push(ctx.error(line, problem));
    }
}

/// Equal when lowercased, except a record and a name that differs only in the first letter.
fn collides(a: &str, ka: Kind, b: &str, kb: Kind) -> bool {
    if a.to_lowercase() != b.to_lowercase() {
        return false;
    }
    let tail = |s: &str| s.chars().skip(1).collect::<String>();
    let exempt = (ka == Kind::Record) != (kb == Kind::Record) && tail(a) == tail(b);
    !exempt
}

/// An input is a name inside its feature, so it cannot reuse a feature, table or record name.
fn input_names(ctx: &mut Ctx) {
    for need in ctx.program.features().flat_map(|f| &f.needs) {
        if let Some(noun) = ctx.declared_as(&need.name) {
            let msg = format!("{} is {noun}; an input cannot reuse its name", need.name);
            ctx.diags.push(ctx.error(need.line, msg));
        }
    }
}

fn fields(ctx: &mut Ctx) {
    for r in ctx.program.records() {
        let mut seen: HashMap<&str, u32> = HashMap::new();
        let mut by_lower: HashMap<String, &str> = HashMap::new();
        for f in r.fields() {
            let first = by_lower.get(&f.name.to_lowercase()).copied();
            if seen.insert(&f.name, f.line).is_some() {
                let msg = format!("{} already has a field named {}", r.name, f.name);
                ctx.diags.push(ctx.error(f.line, msg));
            } else if let Some(other) = first {
                let msg = format!("{} and {other} differ only in case; rename one", f.name);
                ctx.diags.push(ctx.error(f.line, msg));
            }
            by_lower.entry(f.name.to_lowercase()).or_insert(&f.name);
        }
    }
}

fn test_titles(ctx: &mut Ctx) {
    let mut seen: HashMap<&str, u32> = HashMap::new();
    for t in ctx.program.tests() {
        if let Some(first) = seen.get(t.title.as_str()) {
            let msg = format!("Another test already has this title (line {first})");
            ctx.diags.push(ctx.error(t.line, msg));
        } else {
            seen.insert(&t.title, t.line);
        }
    }
}

/// Table files are fixed, relative and inside the program's folder. Every
/// rule rejects a spelling so each file has exactly one: that is what lets
/// duplicate files be found by comparing paths.
fn path_problem(path: &str) -> Option<String> {
    let mut parts = path.split('/');
    if path.starts_with('/') {
        Some(String::from(
            "The file name must not start with /; table files are found from the folder the program runs in",
        ))
    } else if path.contains('\\') {
        Some("Use / between folders, not \\".into())
    } else if parts.clone().any(|p| p == "..") {
        Some(String::from(
            "The file name must not use ..; table files stay inside the folder the program runs in",
        ))
    } else if parts.clone().any(|p| p == ".") {
        let without_dots: Vec<&str> = path.split('/').filter(|p| *p != ".").collect();
        let fixed = without_dots.join("/");
        let example = if fixed.is_empty() { "x.csv" } else { &fixed };
        Some(format!(
            "The file name must not use . as a folder; write {example}"
        ))
    } else if parts.clone().any(str::is_empty) {
        Some("The file name has an empty part; write folders as data/expenses.csv".into())
    } else if path.chars().any(crate::chars::unshowable) {
        Some(String::from(
            "The file name contains a character that cannot be shown, such as a tab, a control character or an invisible character",
        ))
    } else if parts
        .next_back()
        .is_some_and(|p| ends_with_ignoring_case(p, ".gloss-new"))
    {
        Some(String::from(
            "The file name must not end in .gloss-new; that ending is kept for files Gloss writes while saving",
        ))
    } else {
        later_path_problem(path)
    }
}

/// The rules added after the first seven: names that would read as a command-line option,
/// that hide a space, or that end in an ending Gloss keeps for its own files.
fn later_path_problem(path: &str) -> Option<String> {
    if path.starts_with('-') {
        return Some("The file name must not start with -".into());
    }
    if path
        .split('/')
        .any(|p| p.starts_with(' ') || p.ends_with(' '))
    {
        return Some(
            "A part of the file name starts or ends with a space; the permission list could not show it clearly".into(),
        );
    }
    if path.contains('"') {
        return Some(
            "A file name cannot contain a double quote, because the permission list could not show it clearly".into(),
        );
    }
    let last = path.rsplit('/').next().unwrap_or_default();
    let ending = [".gloss", ".allow", ".trace", ".svg"]
        .into_iter()
        .find(|e| ends_with_ignoring_case(last, e))?;
    Some(format!(
        "The file name must not end in {ending}; that ending is kept for files Gloss reads or writes"
    ))
}

/// Case-insensitive, because a case-insensitive file system treats `x.GLOSS` as `x.gloss`.
fn ends_with_ignoring_case(name: &str, ending: &str) -> bool {
    name.to_lowercase().ends_with(ending)
}

/// Checks the table files of every file of the program, in load order and then declaration
/// order, so one CSV file belongs to one table across the whole program (P13). A message is
/// said in the file of the later table and names the earlier one as that file writes it.
fn table_files(ctx: &mut Ctx) {
    let units = ctx.units;
    // The CSV path to the table (key, unit, line), and the lowercase path to its first spelling.
    let mut files: HashMap<&str, (String, usize, u32)> = HashMap::new();
    let mut by_case: HashMap<String, &str> = HashMap::new();
    for (u, unit) in units.iter().enumerate() {
        for t in unit.program.tables() {
            let problem = if let Some(p) = path_problem(&t.path) {
                p
            } else if let Some((k, at, line)) = files.get(t.path.as_str()) {
                let other = shown(k, unit.path.as_deref(), ctx.main_name);
                let at = match *at == u {
                    true => format!("line {line}"),
                    false => format!(
                        "{} line {line}",
                        units[*at].path.as_deref().unwrap_or(ctx.main_name)
                    ),
                };
                let path = &t.path;
                format!(
                    "{path} is already the file of table {other} ({at}); one file belongs to one table"
                )
            } else {
                files.insert(&t.path, (key(unit.path.as_deref(), &t.name), u, t.line));
                if let Some(other) = by_case.insert(t.path.to_lowercase(), &t.path) {
                    let msg = format!(
                        "{} and {other} differ only in case; on some systems they are the same file",
                        t.path
                    );
                    ctx.diags.push(ctx.warning_in(u, t.line, msg));
                }
                continue;
            };
            ctx.diags.push(ctx.error_in(u, t.line, problem));
        }
    }
}

fn unknown_records(ctx: &mut Ctx) {
    let program = ctx.program;
    let fields = program.records().flat_map(|r| r.fields());
    let declared = fields.map(|f| (f.line, &f.ty)).chain(
        program
            .features()
            .flat_map(|f| &f.needs)
            .map(|n| (n.line, &n.ty)),
    );
    let used = program
        .tables()
        .filter(|t| t.record_file.is_none())
        .map(|t| (t.line, &t.record))
        .chain(declared.filter_map(|(line, ty)| {
            let local = type_ref(&ty.item).is_none();
            ty.item
                .innermost_record()
                .filter(|_| local)
                .map(|r| (line, r))
        }));
    let known: Vec<&str> = ctx.program.records().map(|r| r.name.as_str()).collect();
    for (line, name) in used {
        if known.iter().any(|k| k == name) {
            continue;
        }
        let mut d = ctx.error(line, format!("There is no record named {name}"));
        if let Some(s) = similar::nearest(name, known.iter().copied()) {
            d = d.suggest(s);
        }
        ctx.diags.push(d);
    }
}

/// The records a record holds directly: a field of exactly that record, not `or nothing`
/// and not inside a list.
fn held(ctx: &Ctx, key: &str) -> Vec<String> {
    let Some((unit, r)) = ctx.record_by_key(key) else {
        return Vec::new();
    };
    r.fields()
        .filter_map(|f| plain_record(ctx, unit, &f.ty))
        .collect()
}

/// The key of the record a field holds directly, written in file `unit`.
fn plain_record(ctx: &Ctx, unit: usize, ty: &Type) -> Option<String> {
    match &ty.item {
        ItemType::Record(s, file) if !ty.or_nothing => ctx.record_key(unit, s, file.as_deref()),
        _ => None,
    }
}

fn reaches(ctx: &Ctx, from: &str, target: &str) -> bool {
    let mut seen: Vec<String> = Vec::new();
    let mut work = held(ctx, from);
    while let Some(n) = work.pop() {
        if n == target {
            return true;
        }
        if !seen.contains(&n) {
            work.extend(held(ctx, &n));
            seen.push(n);
        }
    }
    false
}

/// A record that holds itself through plain record fields could never be made. Each cycle is
/// reported once, on the field of its first record that leads into the cycle.
fn self_holding(ctx: &mut Ctx) {
    let program = ctx.program;
    let units = ctx.units;
    let mut done: Vec<String> = Vec::new();
    for r in program.records() {
        let me = ctx.own_key(&r.name);
        if done.contains(&me) || !reaches(ctx, &me, &me) {
            continue;
        }
        let in_cycle = |n: &str| n == me || (reaches(ctx, &me, n) && reaches(ctx, n, &me));
        // The records of the cycle, in any file. A cycle across files is said once, by the
        // first file that has a record in it.
        let members: Vec<(usize, String)> = (units.iter().enumerate())
            .flat_map(|(u, unit)| {
                let path = unit.path.as_deref();
                unit.program.records().map(move |o| (u, key(path, &o.name)))
            })
            .filter(|(_, k)| in_cycle(k))
            .collect();
        done.extend(
            members
                .iter()
                .filter(|m| m.0 == ctx.current)
                .map(|m| m.1.clone()),
        );
        if members.iter().any(|m| m.0 < ctx.current) {
            continue;
        }
        // `r` reaches itself, so one of its plain record fields leads into the cycle: that
        // field's record `s` is held by `r` and reaches `r` again, so `in_cycle(s)` holds.
        let (f, s) = r
            .fields()
            .find_map(|f| {
                let held = plain_record(ctx, ctx.current, &f.ty);
                held.filter(|s| in_cycle(s)).map(|s| (f, s))
            })
            .expect("a record that reaches itself holds a record of its cycle");
        let s = ctx.shown(&s);
        let (n, l) = (&f.name, &r.name);
        let msg = format!(
            "{n} as {s} would make every {l} hold another {l} forever. Write {n} as {s} or nothing, or children as list of {s}"
        );
        ctx.diags.push(ctx.error(f.line, msg));
    }
}

/// A table file holds only numbers, text and truth, so its record has only plain fields.
fn flat_tables(ctx: &mut Ctx) {
    let program = ctx.program;
    for t in program.tables() {
        let Some(record) = ctx.table_record(ctx.current, t) else {
            continue;
        };
        let Some((_, r)) = ctx.record_by_key(&record) else {
            continue;
        };
        let bad = r.fields().find_map(|f| {
            let what = if f.ty.or_nothing {
                "something that may be nothing"
            } else {
                match f.ty.item {
                    ItemType::Plain(_) => return None,
                    ItemType::Record(_, _) => "a record",
                    ItemType::List(_) => "a list",
                }
            };
            Some((f, what))
        });
        if let Some((f, what)) = bad {
            let (n, field) = (&t.name, &f.name);
            let msg = format!(
                "{n} cannot be a table: {field} of {} is {what}, and a table file holds only numbers, text and truth. Keep {n} in a list instead",
                ctx.shown(&record)
            );
            ctx.diags.push(ctx.error(t.line, msg));
        }
    }
}

#[cfg(test)]
mod tests {
    fn diags(s: &str) -> Vec<String> {
        crate::check_source(s).iter().map(|d| d.render()).collect()
    }
    const START: &str = "feature start\n  show 1\n";

    const A: &str = "record E\n  x as number\ntable t of E in \"t.csv\"\nfeature go\n  show 1\n\
                     feature f\n  needs n as number\n  give n\nfeature total\n  give 1\n";

    fn files(main: &str, files: &[(&str, &str)]) -> Vec<String> {
        let folder = crate::program::folder::MemFolder::new(files);
        let (ds, _) = crate::check_files("main.gloss", main, &folder);
        ds.iter().map(|d| d.render()).collect()
    }

    fn in_a(main: &str) -> Vec<String> {
        files(main, &[("a.gloss", A)])
    }

    #[test]
    fn a_field_naming_a_missing_record_is_refused_at_any_depth() {
        let p = "record Cell\n  next as Cll or nothing\n  rows as list of Missing\nfeature start\n  show 1\n";
        assert_eq!(
            diags(p),
            [
                "line 2: next as Cll or nothing. There is no record named Cll. Did you mean Cell?",
                "line 3: rows as list of Missing. There is no record named Missing.",
            ]
        );
    }

    #[test]
    fn each_record_form_of_another_file_is_built() {
        for src in [
            "feature start\n  set e to E of a.gloss with x 1\n  show x of e\n",
            "feature start\n  set e to empty list of E of a.gloss\n  show count of e\n",
            "feature g\n  needs e as E of a.gloss\n  show x of e\nfeature start\n  show 1\n",
            "feature start\n  set e to nothing as E of a.gloss\n  show (e is nothing)\n",
            "feature g\n  needs e as list of list of E of a.gloss\n  show 1\nfeature start\n  show 1\n",
            "feature start\n  set es to list of (E of a.gloss with x 1)\n  show count of es\n",
            "record R\n  e as list of E of a.gloss\nfeature start\n  show 1\n",
        ] {
            let ds = in_a(&format!("use \"a.gloss\"\n{src}"));
            assert_eq!(ds, [] as [&str; 0], "{src}");
        }
    }

    #[test]
    fn a_feature_of_a_used_file_is_not_reported_as_not_built() {
        for src in [
            "feature start\n  run go of a.gloss\n",
            "feature start\n  set t to f of a.gloss with 1\n  show t\n",
            "feature start\n  show total of a.gloss\n",
            "feature start\n  show 1\ntest \"t\"\n  expect (f of a.gloss with 1) is 1\n",
        ] {
            let ds = in_a(&format!("use \"a.gloss\"\n{src}"));
            assert_eq!(ds, [] as [&str; 0], "{src}");
        }
    }

    #[test]
    fn a_table_of_a_record_of_another_file_is_built() {
        let p = "use \"a.gloss\"\ntable t of E of a.gloss in \"u.csv\"\nfeature start\n  show 1\n";
        assert_eq!(in_a(p), [] as [&str; 0]);
    }

    const DATA: &str =
        "record R\n  n as number\ntable expenses of R in \"e.csv\"\nfeature go\n  show 1\n";

    fn two(second: &str) -> Vec<String> {
        let main = "use \"data.gloss\"\nuse \"other.gloss\"\nfeature start\n  run go of data.gloss\n  show count of expenses of data.gloss\n  show count of t of other.gloss\n";
        files(main, &[("data.gloss", DATA), ("other.gloss", second)])
    }

    #[test]
    fn two_files_naming_one_csv_is_an_error() {
        let got = two("record R\n  n as number\n\ntable t of R in \"e.csv\"\n");
        assert_eq!(
            got,
            [
                "other.gloss line 4: table t of R in \"e.csv\". e.csv is already the file of table expenses of data.gloss (data.gloss line 3); one file belongs to one table."
            ]
        );
        let main = "use \"data.gloss\"\nrecord R\n  n as number\ntable expenses of R in \"e.csv\"\nfeature start\n  show count of expenses of data.gloss\n  show count of expenses\n";
        assert_eq!(
            files(main, &[("data.gloss", DATA)]),
            [
                "data.gloss line 3: table expenses of R in \"e.csv\". e.csv is already the file of table expenses of main.gloss (main.gloss line 4); one file belongs to one table."
            ]
        );
    }

    #[test]
    fn a_case_only_csv_difference_across_files_is_warned() {
        let got = two("record R\n  n as number\ntable t of R in \"E.csv\"\n");
        assert_eq!(
            got,
            [
                "other.gloss line 3: warning: table t of R in \"E.csv\". E.csv and e.csv differ only in case; on some systems they are the same file."
            ]
        );
    }

    const UNUSED: &str =
        "line 1: warning: use \"a.gloss\". \"a.gloss\" is used but nothing from it is named.";

    #[test]
    fn the_same_name_in_two_files_is_fine() {
        let main = "use \"a.gloss\"\nfeature total\n  give 1\nfeature start\n  show total\n";
        let a = "feature total\n  give 2\n";
        assert_eq!(files(main, &[("a.gloss", a)]), [UNUSED]);
    }

    #[test]
    fn a_duplicate_within_a_file_is_still_an_error() {
        let main = "use \"a.gloss\"\nfeature start\n  show 1\n";
        let a = "feature f\n  show 1\nfeature f\n  show 2\n";
        assert_eq!(
            files(main, &[("a.gloss", a)]),
            [
                UNUSED,
                "a.gloss line 3: feature f. f is already used on line 1 for a feature."
            ]
        );
    }

    #[test]
    fn a_reference_to_an_unused_file_is_an_error() {
        let main = "feature start\n  run go of a.gloss\n";
        assert_eq!(
            files(main, &[("a.gloss", A)]),
            [
                "line 2: run go of a.gloss. a.gloss is not used by this file; add use \"a.gloss\" at the top."
            ]
        );
    }

    #[test]
    fn a_reference_to_this_file_is_an_error() {
        let main = "feature start\n  run go of main.gloss\n";
        assert_eq!(
            files(main, &[]),
            ["line 2: run go of main.gloss. main.gloss is this file; leave out \"of main.gloss\"."]
        );
        let main = "use \"a.gloss\"\nfeature start\n  show 1\n";
        let a = "feature go\n  run go of a.gloss\n";
        let got = files(main, &[("a.gloss", a)]);
        assert!(got.contains(&"a.gloss line 2: run go of a.gloss. a.gloss is this file; leave out \"of a.gloss\".".to_string()), "{got:?}");
    }

    #[test]
    fn a_missing_item_in_a_used_file_is_an_error() {
        let a =
            "record Entry\n  x as number\ntable rows of Entry in \"t.csv\"\nfeature go\n  show 1\n";
        let main = "use \"a.gloss\"\nfeature start\n  run got of a.gloss\n  set e to Entr of a.gloss with x 1\n  load rowz of a.gloss\n  show e\n";
        assert_eq!(
            files(main, &[("a.gloss", a)]),
            [
                "line 3: run got of a.gloss. There is no feature named got in a.gloss. Did you mean go?",
                "line 4: set e to Entr of a.gloss with x 1. There is no record named Entr in a.gloss. Did you mean Entry?",
                "line 5: load rowz of a.gloss. There is no table named rowz in a.gloss. Did you mean rows?",
            ]
        );
    }

    #[test]
    fn a_missing_bare_name_is_a_feature_or_a_table() {
        let main = "use \"a.gloss\"\nfeature start\n  show total of a.gloss\n  show t of a.gloss\n  show totl of a.gloss\n";
        assert_eq!(
            in_a(main),
            [
                "line 5: show totl of a.gloss. There is no feature or table named totl in a.gloss. Did you mean total?",
            ]
        );
    }

    #[test]
    fn a_refused_reference_keeps_the_name_errors_on_its_line() {
        let main = "record R\n  n as number\ntable t of R in \"a.csv\"\ntable t of E of zz.gloss in \"b.csv\"\ntable u of E of zz.gloss in \"/abs.csv\"\nfeature start\n  show 1\n";
        let got = files(main, &[]);
        let at = |n: u32| {
            got.iter()
                .filter(|d| d.starts_with(&format!("line {n}:")))
                .count()
        };
        assert_eq!((at(4), at(5)), (2, 2), "{got:?}");
        assert!(
            got[0].ends_with("t is already used on line 3 for a table."),
            "{got:?}"
        );
        assert!(
            got.iter()
                .any(|d| d.contains("zz.gloss is not used by this file"))
        );
    }

    #[test]
    fn a_refused_reference_is_said_once_and_the_rest_of_its_line_is_still_checked() {
        let main = "feature start\n  set x to nope + total of zz.gloss\n  show x\n";
        assert_eq!(
            files(main, &[]),
            [
                "line 2: set x to nope + total of zz.gloss. nope has no value.",
                "line 2: set x to nope + total of zz.gloss. zz.gloss is not used by this file; add use \"zz.gloss\" at the top."
            ]
        );
    }

    #[test]
    fn the_same_refusal_twice_on_a_line_is_said_once() {
        let main = "feature start\n  set t of b.gloss to t of b.gloss\n";
        let got = files(main, &[]);
        assert_eq!(got.len(), 1, "{got:?}");
    }

    #[test]
    fn a_refused_reference_names_its_file_so_the_use_is_not_unused() {
        let main = "use \"a.gloss\"\nfeature start\n  run gox of a.gloss\n";
        let got = in_a(main);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(
            got[0].contains("There is no feature named gox in a.gloss"),
            "{got:?}"
        );
    }

    #[test]
    fn an_unused_use_is_a_warning() {
        let main = "use \"a.gloss\"\nfeature start\n  show 1\n";
        let folder = crate::program::folder::MemFolder::new(&[("a.gloss", A)]);
        let (ds, built) = crate::check_files("main.gloss", main, &folder);
        assert_eq!(ds.iter().map(|d| d.render()).collect::<Vec<_>>(), [UNUSED]);
        assert!(built.is_some());
    }

    #[test]
    fn use_does_not_carry_through() {
        let main = "use \"a.gloss\"\nfeature start\n  run x of b.gloss\n";
        let a = "use \"b.gloss\"\nfeature f\n  show 1\n";
        let b = "feature x\n  show 1\n";
        assert_eq!(
            files(main, &[("a.gloss", a), ("b.gloss", b)]),
            [
                UNUSED,
                "line 3: run x of b.gloss. b.gloss is not used by this file; add use \"b.gloss\" at the top.",
                "a.gloss line 1: warning: use \"b.gloss\". \"b.gloss\" is used but nothing from it is named.",
            ]
        );
    }

    #[test]
    fn the_main_file_is_reached_by_its_name_from_a_file_that_uses_it() {
        let main = "use \"a.gloss\"\nfeature start\n  show 1\n";
        let a = "use \"main.gloss\"\nfeature f\n  run start of main.gloss\n";
        let got = files(main, &[("a.gloss", a)]);
        assert_eq!(
            got,
            ["line 1: warning: use \"a.gloss\". \"a.gloss\" is used but nothing from it is named."]
        );
    }

    #[test]
    fn start_in_a_used_file_is_not_the_main_start() {
        let main = "use \"a.gloss\"\nfeature other\n  show 1\n";
        let got = files(main, &[("a.gloss", "feature f\n  show 1\n")]);
        assert_eq!(
            got,
            [
                "This program has no feature start, so it has nowhere to begin.",
                UNUSED
            ]
        );
    }

    #[test]
    fn start_rules() {
        assert_eq!(
            diags("feature main\n  show 1\n"),
            ["This program has no feature start, so it has nowhere to begin."]
        );
        assert_eq!(
            diags("feature start\n  needs a as number\n  show 1\n"),
            [
                "line 2: needs a as number. start cannot have a needs line; it is where the program begins."
            ]
        );
    }

    #[test]
    fn duplicates_and_case() {
        let p = format!("{START}feature report\n  show 1\nfeature report\n  show 1\n");
        assert_eq!(
            diags(&p),
            ["line 5: feature report. report is already used on line 3 for a feature."]
        );
        let p = format!("{START}feature myTotal\n  show 1\nfeature mytotal\n  show 1\n");
        assert_eq!(
            diags(&p),
            ["line 5: feature mytotal. mytotal and myTotal differ only in case; rename one."]
        );
        let p = format!("{START}record E\n  a as text\n  a as number\n");
        assert_eq!(
            diags(&p),
            ["line 5: a as number. E already has a field named a."]
        );
        let p = format!("{START}test \"x\"\n  show 1\ntest \"x\"\n  show 1\n");
        assert_eq!(
            diags(&p),
            ["line 5: test \"x\". Another test already has this title (line 3)."]
        );
    }

    #[test]
    fn paths_differing_only_in_case_warn_on_the_second_table() {
        let two = format!(
            "{START}record E\n  a as text\ntable t of E in \"Data.csv\"\ntable u of E in \"data.csv\"\n"
        );
        assert_eq!(
            diags(&two),
            [
                "line 6: warning: table u of E in \"data.csv\". data.csv and Data.csv differ only in case; on some systems they are the same file."
            ]
        );
    }

    #[test]
    fn table_paths_are_a_security_boundary() {
        let t = |path: &str| {
            diags(&format!(
                "{START}record E\n  a as text\ntable t of E in \"{path}\"\n"
            ))
        };
        assert_eq!(
            t("/etc/passwd"),
            [
                r#"line 5: table t of E in "/etc/passwd". The file name must not start with /; table files are found from the folder the program runs in."#
            ]
        );
        assert_eq!(
            t("../x.csv"),
            [
                r#"line 5: table t of E in "../x.csv". The file name must not use ..; table files stay inside the folder the program runs in."#
            ]
        );
        assert_eq!(
            t("data/../../x.csv"),
            [
                r#"line 5: table t of E in "data/../../x.csv". The file name must not use ..; table files stay inside the folder the program runs in."#
            ]
        );
        assert_eq!(
            t("a//b.csv"),
            [
                r#"line 5: table t of E in "a//b.csv". The file name has an empty part; write folders as data/expenses.csv."#
            ]
        );
        assert_eq!(
            t(""),
            [
                r#"line 5: table t of E in "". The file name has an empty part; write folders as data/expenses.csv."#
            ]
        );
        assert_eq!(
            t("data/"),
            [
                r#"line 5: table t of E in "data/". The file name has an empty part; write folders as data/expenses.csv."#
            ]
        );
        assert_eq!(
            t(r"a\b.csv"),
            [r#"line 5: table t of E in "a\b.csv". Use / between folders, not \."#]
        );
        assert_eq!(
            t("./x.csv"),
            [
                r#"line 5: table t of E in "./x.csv". The file name must not use . as a folder; write x.csv."#
            ]
        );
        assert_eq!(
            t("-rf.csv"),
            [r#"line 5: table t of E in "-rf.csv". The file name must not start with -."#]
        );
        assert_eq!(
            t("data/ x.csv"),
            [
                r#"line 5: table t of E in "data/ x.csv". A part of the file name starts or ends with a space; the permission list could not show it clearly."#
            ]
        );
        assert_eq!(
            t(r#"a""b.csv"#),
            [
                r#"line 5: table t of E in "a""b.csv". A file name cannot contain a double quote, because the permission list could not show it clearly."#
            ]
        );
        for ending in [".gloss", ".allow", ".trace", ".svg"] {
            assert_eq!(
                t(&format!("x{ending}")),
                [format!(
                    "line 5: table t of E in \"x{ending}\". The file name must not end in {ending}; that ending is kept for files Gloss reads or writes."
                )]
            );
        }
        assert_eq!(
            t("x.GLOSS"),
            [
                r#"line 5: table t of E in "x.GLOSS". The file name must not end in .gloss; that ending is kept for files Gloss reads or writes."#
            ]
        );
        assert_eq!(t("x.Gloss-New").len(), 1);
        assert!(t("data/expenses.csv").is_empty());
        assert!(t("a..b.csv").is_empty());
        let two = format!(
            "{START}record E\n  a as text\ntable t of E in \"x.csv\"\ntable u of E in \"x.csv\"\n"
        );
        assert_eq!(
            diags(&two),
            [
                r#"line 6: table u of E in "x.csv". x.csv is already the file of table t (line 5); one file belongs to one table."#
            ]
        );
    }

    #[test]
    fn a_dot_part_is_fixed_from_the_users_own_path() {
        let t = |path: &str| {
            diags(&format!(
                "{START}record E\n  a as text\ntable t of E in \"{path}\"\n"
            ))
        };
        let wrote = |path: &str, fixed: &str| {
            format!(
                "line 5: table t of E in \"{path}\". The file name must not use . as a folder; write {fixed}."
            )
        };
        assert_eq!(t("./data/y.csv"), [wrote("./data/y.csv", "data/y.csv")]);
        assert_eq!(t("data/./y.csv"), [wrote("data/./y.csv", "data/y.csv")]);
        assert_eq!(t("."), [wrote(".", "x.csv")]);
    }

    #[test]
    fn unshowable_characters_and_reserved_ending_are_refused() {
        let t = |path: &str| {
            diags(&format!(
                "{START}record E\n  a as text\ntable t of E in \"{path}\"\n"
            ))
        };
        let shown = "The file name contains a character that cannot be shown, such as a tab, a control character or an invisible character";
        let cases = [
            ("\0x", "\\u{0000}x"),
            ("\x1b[2Kx", "\\u{001B}[2Kx"),
            ("\u{202E}x", "\\u{202E}x"),
            ("x\u{200B}.csv", "x\\u{200B}.csv"),
            ("x\u{2028}", "x\\u{2028}"),
        ];
        for (path, echoed) in cases {
            assert_eq!(
                t(path),
                [format!("line 5: table t of E in \"{echoed}\". {shown}.")],
                "{path:?}"
            );
        }
        // A tab or carriage return inside quotes is refused earlier, by the lexer.
        assert_eq!(
            t("a\tb"),
            ["line 5: table t of E in \"a\\u{0009}b\". Tabs are not allowed; use spaces."]
        );
        assert_eq!(
            t("a\rb"),
            [
                "line 5: table t of E in \"a\\u{000D}b\". A carriage return is not allowed inside text."
            ]
        );
        let reserved = "The file name must not end in .gloss-new; that ending is kept for files Gloss writes while saving";
        assert_eq!(
            t("x.csv.gloss-new"),
            [format!(
                "line 5: table t of E in \"x.csv.gloss-new\". {reserved}."
            )]
        );
    }

    #[test]
    fn unknown_records_suggest() {
        let p = format!("{START}record Expense\n  a as text\ntable t of Expens in \"x.csv\"\n");
        assert_eq!(
            diags(&p),
            [
                r#"line 5: table t of Expens in "x.csv". There is no record named Expens. Did you mean Expense?"#
            ]
        );
    }

    #[test]
    fn collides_exemption_and_cross_kind() {
        let p = format!("{START}record Expense\n  a as text\nfeature expense\n  show 1\n");
        assert!(diags(&p).is_empty());
        let p = format!("{START}record Expense\n  a as text\nrecord EXPENSE\n  a as text\n");
        assert_eq!(
            diags(&p),
            ["line 5: record EXPENSE. EXPENSE and Expense differ only in case; rename one."]
        );
        let p = format!(
            "{START}record E\n  a as text\ntable report of E in \"x.csv\"\nfeature report\n  show 1\n"
        );
        assert_eq!(
            diags(&p),
            ["line 6: feature report. report is already used on line 5 for a table."]
        );
    }

    #[test]
    fn unknown_list_input_suggests() {
        let p = format!(
            "{START}record Expense\n  a as text\nfeature f\n  needs x as list of Expens\n  show 1\n"
        );
        assert_eq!(
            diags(&p),
            [
                "line 6: needs x as list of Expens. There is no record named Expens. Did you mean Expense?"
            ]
        );
    }

    #[test]
    fn a_record_cannot_hold_itself() {
        let p = format!("{START}record Cell\n  value as number\n  next as Cell\n");
        assert_eq!(
            diags(&p),
            [
                "line 5: next as Cell. next as Cell would make every Cell hold another Cell forever. Write next as Cell or nothing, or children as list of Cell."
            ]
        );
    }

    #[test]
    fn two_records_cannot_hold_each_other() {
        let p = format!("{START}record A\n  b as B\nrecord B\n  a as A\n");
        assert_eq!(
            diags(&p),
            [
                "line 4: b as B. b as B would make every A hold another A forever. Write b as B or nothing, or children as list of B."
            ]
        );
        // A record outside the cycle that leads into it is not part of it.
        let p = format!("{START}record C\n  a as A\nrecord A\n  b as B\nrecord B\n  a as A\n");
        assert_eq!(
            diags(&p),
            [
                "line 6: b as B. b as B would make every A hold another A forever. Write b as B or nothing, or children as list of B."
            ]
        );
    }

    #[test]
    fn or_nothing_and_lists_break_the_cycle() {
        let p = format!(
            "{START}record Cell\n  next as Cell or nothing\nrecord Node\n  children as list of Node\nrecord A\n  b as B\nrecord B\n  a as A or nothing\n"
        );
        assert!(diags(&p).is_empty());
    }

    #[test]
    fn a_record_holding_itself_across_files_is_still_refused() {
        let main = "use \"a.gloss\"\nfeature start\n  set a to A of a.gloss with b 1\n  show a\n";
        let a = "use \"b.gloss\"\nrecord A\n  b as B of b.gloss\n";
        let b = "use \"a.gloss\"\nrecord B\n  a as A of a.gloss\n";
        let got = files(main, &[("a.gloss", a), ("b.gloss", b)]);
        let said: Vec<&String> = got.iter().filter(|d| d.contains("forever")).collect();
        assert_eq!(
            said,
            [
                "a.gloss line 3: b as B of b.gloss. b as B of b.gloss would make every A hold another A forever. Write b as B of b.gloss or nothing, or children as list of B of b.gloss."
            ]
        );
        let b = "use \"a.gloss\"\nrecord B\n  a as A of a.gloss or nothing\n";
        let got = files(main, &[("a.gloss", a), ("b.gloss", b)]);
        assert!(!got.iter().any(|d| d.contains("forever")), "{got:?}");
    }

    #[test]
    fn a_table_stays_flat_through_a_record_of_another_file() {
        let main = "use \"b.gloss\"\ntable t of Expense of b.gloss in \"t.csv\"\nfeature start\n  show 1\n";
        let b = "record Expense\n  tags as list of text\n";
        let got = files(main, &[("b.gloss", b)]);
        assert!(
            got.contains(&"line 2: table t of Expense of b.gloss in \"t.csv\". t cannot be a table: tags of Expense of b.gloss is a list, and a table file holds only numbers, text and truth. Keep t in a list instead.".to_string()),
            "{got:?}"
        );
    }

    #[test]
    fn a_message_in_a_third_file_names_a_record_of_another_file() {
        // here is b.gloss: neither the main file nor the file of the record.
        let main = "use \"b.gloss\"\nfeature start\n  show 1\n";
        let a = "record Expense\n  tags as list of text\n";
        let b = "use \"a.gloss\"\ntable t of Expense of a.gloss in \"t.csv\"\n";
        let got = files(main, &[("a.gloss", a), ("b.gloss", b)]);
        let got: Vec<&String> = got.iter().filter(|d| !d.contains("warning")).collect();
        assert_eq!(
            got,
            [
                "b.gloss line 2: table t of Expense of a.gloss in \"t.csv\". t cannot be a table: tags of Expense of a.gloss is a list, and a table file holds only numbers, text and truth. Keep t in a list instead."
            ]
        );
    }

    #[test]
    fn a_table_stays_flat_through_a_record_field_into_a_third_file() {
        let main =
            "use \"a.gloss\"\ntable t of Order of a.gloss in \"t.csv\"\nfeature start\n  show 1\n";
        let a = "use \"c.gloss\"\nrecord Order\n  owner as Person of c.gloss\n";
        let c = "record Person\n  name as text\n";
        let got = files(main, &[("a.gloss", a), ("c.gloss", c)]);
        assert_eq!(
            got,
            [
                "line 2: table t of Order of a.gloss in \"t.csv\". t cannot be a table: owner of Order of a.gloss is a record, and a table file holds only numbers, text and truth. Keep t in a list instead."
            ]
        );
    }

    #[test]
    fn tables_stay_flat() {
        let p = |field: &str| {
            let rec = format!("record Line\n  n as number\nrecord Order\n  {field}\n");
            format!("{START}{rec}table orders of Order in \"o.csv\"\n")
        };
        let said = |what: &str, field: &str| {
            format!(
                "line 7: table orders of Order in \"o.csv\". orders cannot be a table: {field} of Order is {what}, and a table file holds only numbers, text and truth. Keep orders in a list instead."
            )
        };
        assert_eq!(
            diags(&p("lines as list of Line")),
            [said("a list", "lines")]
        );
        assert_eq!(diags(&p("owner as Line")), [said("a record", "owner")]);
        assert_eq!(
            diags(&p("memo as text or nothing")),
            [said("something that may be nothing", "memo")]
        );
        assert!(diags(&p("memo as text")).is_empty());
    }

    #[test]
    fn a_self_holding_record_and_its_table_are_both_reported() {
        let p = format!("{START}record Cell\n  next as Cell\ntable cells of Cell in \"c.csv\"\n");
        assert_eq!(
            diags(&p),
            [
                "line 4: next as Cell. next as Cell would make every Cell hold another Cell forever. Write next as Cell or nothing, or children as list of Cell.",
                "line 5: table cells of Cell in \"c.csv\". cells cannot be a table: next of Cell is a record, and a table file holds only numbers, text and truth. Keep cells in a list instead."
            ]
        );
    }

    #[test]
    fn two_cycles_through_one_record_are_reported_once() {
        let p = format!(
            "{START}record A\n  b as B\n  c as C\nrecord B\n  a as A\nrecord C\n  a as A\n"
        );
        assert_eq!(
            diags(&p),
            [
                "line 4: b as B. b as B would make every A hold another A forever. Write b as B or nothing, or children as list of B."
            ]
        );
    }

    #[test]
    fn a_self_loop_and_a_longer_cycle_are_reported_once() {
        let p = format!("{START}record A\n  me as A\n  b as B\nrecord B\n  a as A\n");
        assert_eq!(
            diags(&p),
            [
                "line 4: me as A. me as A would make every A hold another A forever. Write me as A or nothing, or children as list of A."
            ]
        );
    }

    #[test]
    fn unknown_records_inside_types() {
        let p = format!(
            "{START}record Item\n  a as text\nrecord Box\n  items as list of list of Itme\n"
        );
        assert_eq!(
            diags(&p),
            [
                "line 6: items as list of list of Itme. There is no record named Itme. Did you mean Item?"
            ]
        );
        let body = "  set x to nothing as Itme\n  set y to empty list of list of Itme\n  show 1\n";
        let p = format!("record Item\n  a as text\nfeature start\n{body}");
        let d: Vec<String> = diags(&p)
            .into_iter()
            .filter(|m| !m.contains("warning"))
            .collect();
        assert_eq!(d.len(), 2, "{d:?}");
        assert!(
            d.iter()
                .all(|m| m.contains("There is no record named Itme. Did you mean Item?"))
        );
    }

    #[test]
    fn feature_start_outside_the_main_file_is_an_error() {
        let main = "use \"a.gloss\"\nfeature start\n  run go of a.gloss\n";
        let a = "feature go\n  show 1\nfeature start\n  show 2\n";
        assert_eq!(
            files(main, &[("a.gloss", a)]),
            ["a.gloss line 3: feature start. feature start belongs in the main file."]
        );
    }

    #[test]
    fn the_main_file_still_needs_start() {
        let main = "use \"a.gloss\"\nfeature f\n  run go of a.gloss\n";
        assert_eq!(
            files(main, &[("a.gloss", "feature go\n  show 1\n")]),
            ["This program has no feature start, so it has nowhere to begin."]
        );
    }

    #[test]
    fn a_used_file_with_start_still_errors_when_used() {
        let a = "feature go\n  show 1\nfeature start\n  run go\n";
        let folder = crate::program::folder::MemFolder::new(&[]);
        // Here a.gloss is the main file, so its start is the program's own start.
        let (ds, checked) = crate::check_files("a.gloss", a, &folder);
        assert!(ds.is_empty(), "a.gloss as the main file: {ds:?}");
        assert!(checked.is_some());
        let main = "use \"a.gloss\"\nfeature start\n  run go of a.gloss\n";
        assert_eq!(
            files(main, &[("a.gloss", a)]),
            ["a.gloss line 3: feature start. feature start belongs in the main file."]
        );
        // A needs line or a give in that start adds nothing to the one message.
        let a = "feature go\n  show 1\nfeature start\n  needs n as number\n  give n\n";
        assert_eq!(
            files(main, &[("a.gloss", a)]),
            ["a.gloss line 3: feature start. feature start belongs in the main file."]
        );
    }
}
