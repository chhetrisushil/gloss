use std::collections::BTreeMap;

use super::narrow::{self, Checked};
use super::resolve::What;
use super::{Ctx, NameKind, Ty, combine, features, names, similar};
use crate::ast::print;
use crate::ast::program::FeatureDecl;
use crate::ast::{
    ArithOp, CompareOp, Conversion, Expr, ExprKind, Fact, ItemType, Line, PlainType, Type,
};

#[derive(Clone, Copy)]
pub struct Env<'a> {
    pub vars: &'a BTreeMap<String, Ty>,
    pub results: &'a BTreeMap<String, Ty>,
    pub in_test: bool,
    /// The inputs of the feature, and the loop variables whose loops are being walked.
    pub inputs: &'a [String],
    pub loops: &'a [String],
    /// The paths a check covers here.
    pub checked: &'a Checked,
}

/// The one conversion from a declared type to a checker type: `list of` nests and
/// `or nothing` wraps in `Maybe`.
pub(crate) fn ty_of(t: &Type) -> Ty {
    let item = item_ty(&t.item);
    if t.or_nothing {
        Ty::Maybe(Box::new(item))
    } else {
        item
    }
}

fn item_ty(t: &ItemType) -> Ty {
    match t {
        ItemType::Plain(PlainType::Number) => Ty::Number,
        ItemType::Plain(PlainType::Text) => Ty::Text,
        ItemType::Plain(PlainType::Truth) => Ty::Truth,
        ItemType::Record(name, _) => Ty::Record(name.clone()),
        ItemType::List(inner) => Ty::List(Box::new(item_ty(inner))),
    }
}

pub fn report(ctx: &mut Ctx, e: &Expr, problem: String, suggest: Option<&str>) -> Ty {
    report_at(ctx, e.line, problem, suggest)
}

/// Like `report`, for a problem that belongs to a line rather than to one expression.
pub fn report_at(ctx: &mut Ctx, line: Line, problem: String, suggest: Option<&str>) -> Ty {
    let mut d = ctx.error(line, problem);
    if let Some(s) = suggest {
        d = d.suggest(s);
    }
    ctx.diags.push(d);
    Ty::Error
}

/// Types `e`, recording the type by expression id. Reports each cause once:
/// an `Error` operand makes its parent silent.
pub fn type_of(ctx: &mut Ctx, env: &Env, e: &Expr, types: &mut Vec<Option<Ty>>) -> Ty {
    let ty = infer(ctx, env, e, types);
    let ty = narrow::read(ctx, env.checked, env.vars, e, ty);
    record(e, ty, types)
}

/// Like `type_of`, for a path judged by its declared type, as `is nothing` and `is` do: a
/// check already made on it does not make it a `T`.
fn type_declared(ctx: &mut Ctx, env: &Env, e: &Expr, types: &mut Vec<Option<Ty>>) -> Ty {
    // A parenthesis is transparent: `(score of r) is nothing` judges the path as it is declared.
    if let ExprKind::Paren(inner) = &e.kind {
        let ty = type_declared(ctx, env, inner, types);
        return record(e, ty, types);
    }
    let ty = infer(ctx, env, e, types);
    record(e, ty, types)
}

fn record(e: &Expr, ty: Ty, types: &mut Vec<Option<Ty>>) -> Ty {
    let slot = e.id.0 as usize;
    if types.len() <= slot {
        types.resize(slot + 1, None);
    }
    types[slot] = Some(ty.clone());
    ty
}

/// Like `type_of`, for an operand that must be a value: a `T or nothing` is reported once, on
/// the operand, and is an error, so the expression around it stays silent.
pub(crate) fn type_value(ctx: &mut Ctx, env: &Env, e: &Expr, types: &mut Vec<Option<Ty>>) -> Ty {
    let t = type_of(ctx, env, e, types);
    narrow::require_value(ctx, env.vars, e, t)
}

/// The message for a bare `nothing` where no type is known, as in `set best to nothing as R`
/// with `R` the first record declared, or `number` when there is none.
pub(crate) fn needs_a_type(var: &str, ctx: &Ctx) -> String {
    let record = ctx.program.records().next().map_or("number", |r| &r.name);
    format!("nothing needs a type here, as in set {var} to nothing as {record}")
}

/// Like `type_of`, for a place that takes a bare `nothing` and checks it against a wanted type:
/// the bare literal is `Ty::NothingLit` there instead of an error.
pub fn type_of_loose(ctx: &mut Ctx, env: &Env, e: &Expr, types: &mut Vec<Option<Ty>>) -> Ty {
    if !matches!(e.kind, ExprKind::Nothing(None)) {
        return type_of(ctx, env, e, types);
    }
    let slot = e.id.0 as usize;
    if types.len() <= slot {
        types.resize(slot + 1, None);
    }
    types[slot] = Some(Ty::NothingLit);
    Ty::NothingLit
}

fn infer(ctx: &mut Ctx, env: &Env, e: &Expr, types: &mut Vec<Option<Ty>>) -> Ty {
    match &e.kind {
        ExprKind::Number(_) => Ty::Number,
        ExprKind::Text(_) => Ty::Text,
        ExprKind::Truth(_) => Ty::Truth,
        ExprKind::Name(name) => name_type(ctx, env, e, name),
        // Interim: a table, or a record of another file, is reported by `names` until built.
        ExprKind::InFile { name, file } => {
            let what = What::FeatureOrTable;
            match ctx.feature_of(what, name, Some(file), e.line) {
                Some((key, f)) => feature_value(ctx, env, e, f, &key),
                None => Ty::Error,
            }
        }
        ExprKind::Nothing(Some(item)) | ExprKind::EmptyList(item)
            if names::type_ref(item).is_some() =>
        {
            let (name, file) = names::type_ref(item).expect("a reference");
            ctx.resolve_record(name, Some(file), e.line);
            Ty::Error
        }
        ExprKind::Nothing(Some(item)) => match item.innermost_record() {
            Some(r) if !ctx.program.records().any(|d| &d.name == r) => {
                combine::no_record(ctx, e, r)
            }
            _ => Ty::Maybe(Box::new(item_ty(item))),
        },
        // A bare `nothing` has no type here; the places that take one use `type_of_loose`.
        ExprKind::Nothing(None) => {
            let msg = needs_a_type("x", ctx);
            report(ctx, e, msg, None)
        }
        ExprKind::Shown if env.in_test => Ty::List(Box::new(Ty::Text)),
        ExprKind::Shown => report(ctx, e, "shown can only be used inside a test".into(), None),
        ExprKind::EmptyList(item) => {
            let missing = item
                .innermost_record()
                .filter(|r| !ctx.program.records().any(|d| &d.name == *r));
            match missing {
                Some(r) => combine::no_record(ctx, e, r),
                None => Ty::List(Box::new(item_ty(item))),
            }
        }
        ExprKind::Paren(inner) => type_of(ctx, env, inner, types),
        ExprKind::FieldOf { field, of } => {
            let t = type_value(ctx, env, of, types);
            field_type(ctx, e, field, of, t)
        }
        ExprKind::Fact { fact, of } => {
            let t = type_value(ctx, env, of, types);
            fact_type(ctx, e, *fact, of, t)
        }
        ExprKind::ItemOf { position, of } => {
            let p = type_value(ctx, env, position, types);
            let t = type_value(ctx, env, of, types);
            item_of_type(ctx, e, (position, p), (of, t))
        }
        ExprKind::Remainder { of, by } => {
            let a = type_value(ctx, env, of, types);
            let b = type_value(ctx, env, by, types);
            let (a, b) = (
                number_only(ctx, e, "remainder of", of, a),
                number_only(ctx, e, "remainder of", by, b),
            );
            if a == Ty::Error || b == Ty::Error {
                Ty::Error
            } else {
                Ty::Number
            }
        }
        ExprKind::Negate(inner) => {
            let t = type_value(ctx, env, inner, types);
            number_only(ctx, e, "negation", inner, t)
        }
        ExprKind::Convert { value, to } => {
            let t = type_value(ctx, env, value, types);
            convert_type(ctx, e, *to, value, t)
        }
        ExprKind::Binary { op, left, right } => {
            let l = type_value(ctx, env, left, types);
            let r = type_value(ctx, env, right, types);
            binary_type(ctx, e, *op, (left, l), (right, r))
        }
        ExprKind::Compare { op, left, right } => {
            let is = matches!(op, CompareOp::Is | CompareOp::IsNot);
            let one = |ctx: &mut Ctx, x: &Expr, types: &mut Vec<Option<Ty>>| match is {
                true if matches!(x.kind, ExprKind::Nothing(None)) => {
                    type_of_loose(ctx, env, x, types)
                }
                true => type_declared(ctx, env, x, types),
                false => type_value(ctx, env, x, types),
            };
            let (l, r) = (one(ctx, left, types), one(ctx, right, types));
            combine::compare_type(ctx, e, *op, (left, l), (right, r))
        }
        ExprKind::IsNumber { value, negated } => {
            let t = type_value(ctx, env, value, types);
            combine::is_number_type(ctx, e, value, *negated, t)
        }
        ExprKind::Not(inner) => {
            let t = type_value(ctx, env, inner, types);
            combine::condition_type(ctx, e, "not works on a condition", &[(inner, t)])
        }
        ExprKind::And(parts) | ExprKind::Or(parts) => {
            let is_and = matches!(e.kind, ExprKind::And(_));
            let word = if is_and {
                "and joins conditions"
            } else {
                "or joins conditions"
            };
            let tys = combine::type_all(ctx, env, parts, types, is_and);
            let pairs: Vec<(&Expr, Ty)> = parts.iter().zip(tys).collect();
            combine::condition_type(ctx, e, word, &pairs)
        }
        ExprKind::Call {
            feature,
            file,
            inputs,
        } => {
            let tys = combine::type_args(ctx, env, inputs, types);
            let args: Vec<(&Expr, Ty)> = inputs.iter().zip(tys).collect();
            let at = (e.line, feature.as_str(), file.as_deref());
            let ty = combine::call_type(ctx, env.results, at, &args, env.vars);
            let written = features::written(feature, file.as_deref());
            features::as_value(ctx, e, &written, ty)
        }
        ExprKind::BuildRecord {
            record,
            file,
            fields,
        } => {
            let given: Vec<(&str, &Expr, Ty)> = fields
                .iter()
                .map(|(n, x)| (n.as_str(), x, type_of_loose(ctx, env, x, types)))
                .collect();
            if let Some(file) = file {
                ctx.resolve_record(record, Some(file), e.line);
                return Ty::Error;
            }
            combine::record_type(ctx, e, record, &given, env.vars)
        }
        ExprKind::BuildList(items) => {
            let tys: Vec<Ty> = (items.iter())
                .map(|x| type_of_loose(ctx, env, x, types))
                .collect();
            let pairs: Vec<(&Expr, Ty)> = items.iter().zip(tys).collect();
            combine::list_type(ctx, e, &pairs, env.vars)
        }
    }
}

fn binary_type(ctx: &mut Ctx, e: &Expr, op: ArithOp, l: (&Expr, Ty), r: (&Expr, Ty)) -> Ty {
    let sym = op.symbol();
    let mut bad = false;
    for (operand, t) in [&l, &r] {
        if !matches!(t, Ty::Number | Ty::Error) {
            let msg = format!(
                "{sym} needs numbers on both sides; {} is {}",
                print::expr(operand),
                t.described(ctx.view())
            );
            report(ctx, e, msg, None);
            bad = true;
        }
    }
    if bad {
        return Ty::Error;
    }
    if l.1 == Ty::Error || r.1 == Ty::Error {
        Ty::Error
    } else {
        Ty::Number
    }
}

fn convert_type(ctx: &mut Ctx, e: &Expr, to: Conversion, value: &Expr, t: Ty) -> Ty {
    let shown = print::expr(value);
    let (result, problem) = match (to, &t) {
        (_, Ty::Error) => return Ty::Error,
        (Conversion::ToNumber, Ty::Text) => (Ty::Number, None),
        (Conversion::ToNumber, Ty::Number) => (
            Ty::Number,
            Some(format!(
                "as number converts text; {shown} is already a number"
            )),
        ),
        (Conversion::ToNumber, _) => (
            Ty::Number,
            Some(format!(
                "as number converts text; {shown} is {}",
                t.described(ctx.view())
            )),
        ),
        (Conversion::ToText, Ty::Number | Ty::Truth) => (Ty::Text, None),
        (Conversion::ToText, Ty::Text) => (Ty::Text, Some(format!("{shown} is already text"))),
        (Conversion::ToText, _) => (
            Ty::Text,
            Some(format!(
                "Only numbers and truths can be converted to text; {shown} is {}",
                t.described(ctx.view())
            )),
        ),
        (Conversion::ToTextPlaces(_), Ty::Number) => (Ty::Text, None),
        (Conversion::ToTextPlaces(_), _) => (
            Ty::Text,
            Some(format!(
                "with places works on numbers; {shown} is {}",
                t.described(ctx.view())
            )),
        ),
    };
    match problem {
        None => result,
        Some(msg) => report(ctx, e, msg, None),
    }
}

/// Requires a number; reports once if the operand is a settled non-number.
fn number_only(ctx: &mut Ctx, e: &Expr, what: &str, operand: &Expr, t: Ty) -> Ty {
    match t {
        Ty::Number | Ty::Error => t,
        other => {
            let msg = format!(
                "{what} works on numbers; {} is {}",
                print::expr(operand),
                other.described(ctx.view())
            );
            report(ctx, e, msg, None)
        }
    }
}

/// A feature named as a value: it runs when it takes no input and gives one.
fn feature_value(ctx: &mut Ctx, env: &Env, e: &Expr, f: &FeatureDecl, key: &str) -> Ty {
    let shown = ctx.shown(key);
    if f.needs.is_empty() {
        ctx.names.insert(e.id, NameKind::FeatureCall);
        let ty = env.results.get(key).cloned().unwrap_or(Ty::Error);
        ctx.pending += usize::from(ty == Ty::Error);
        return features::as_value(ctx, e, &shown, ty);
    }
    let inputs: Vec<&str> = f.needs.iter().map(|n| n.name.as_str()).collect();
    let msg = format!(
        "{}, as in {shown} with ...",
        combine::needs_phrase(&shown, &inputs)
    );
    report(ctx, e, msg, None)
}

fn name_type(ctx: &mut Ctx, env: &Env, e: &Expr, name: &str) -> Ty {
    if let Some(t) = env.vars.get(name) {
        let kind = if env.loops.iter().any(|l| l == name) {
            NameKind::LoopVariable
        } else if env.inputs.iter().any(|i| i == name) {
            NameKind::Input
        } else {
            NameKind::Variable
        };
        ctx.names.insert(e.id, kind);
        return t.clone();
    }
    if let Some(t) = ctx.program.tables().find(|t| t.name == name) {
        ctx.names.insert(e.id, NameKind::Table);
        return Ty::Table {
            table: t.name.clone(),
            record: t.record.clone(),
        };
    }
    if let Some(f) = ctx.feature(name) {
        return feature_value(ctx, env, e, f, &ctx.own_key(name));
    }
    let candidates = env
        .vars
        .keys()
        .map(String::as_str)
        .chain(ctx.program.tables().map(|t| t.name.as_str()))
        .chain(ctx.program.features().map(|f| f.name.as_str()));
    let near = similar::nearest(name, candidates).map(str::to_string);
    report(ctx, e, format!("{name} has no value"), near.as_deref())
}

fn field_type(ctx: &mut Ctx, e: &Expr, field: &str, of: &Expr, t: Ty) -> Ty {
    match &t {
        Ty::Error => Ty::Error,
        Ty::Record(rec) => {
            let Some(decl) = ctx.program.records().find(|r| &r.name == rec) else {
                return Ty::Error;
            };
            if let Some(f) = decl.fields().find(|f| f.name == field) {
                return ty_of(&f.ty);
            }
            let near =
                similar::nearest(field, decl.fields().map(|f| f.name.as_str())).map(str::to_string);
            report(
                ctx,
                e,
                format!("{rec} has no field {field}"),
                near.as_deref(),
            )
        }
        other => {
            let msg = format!(
                "{} is {}, so it has no field {field}",
                print::expr(of),
                other.described(ctx.view())
            );
            report(ctx, e, msg, None)
        }
    }
}

fn fact_type(ctx: &mut Ctx, e: &Expr, fact: Fact, of: &Expr, t: Ty) -> Ty {
    if t == Ty::Error {
        return Ty::Error;
    }
    let (word, listy) = match fact {
        Fact::Count => ("count", true),
        Fact::First => ("first", true),
        Fact::Last => ("last", true),
        Fact::Whole => ("whole", false),
    };
    if !listy {
        return match number_only(ctx, e, "whole of", of, t) {
            Ty::Error => Ty::Error,
            _ => Ty::Number,
        };
    }
    match (fact, t.item()) {
        (Fact::Count, Some(_)) => Ty::Number,
        (_, Some(item)) => item,
        (_, None) => {
            let msg = format!(
                "{word} of works on lists and tables; {} is {}",
                print::expr(of),
                t.described(ctx.view())
            );
            report(ctx, e, msg, None)
        }
    }
}

fn item_of_type(ctx: &mut Ctx, e: &Expr, pos: (&Expr, Ty), of: (&Expr, Ty)) -> Ty {
    let (pos_e, pos_t) = pos;
    let (of_e, of_t) = of;
    let mut bad = pos_t == Ty::Error || of_t == Ty::Error;
    if !matches!(pos_t, Ty::Number | Ty::Error) {
        let msg = format!(
            "The position in item must be a number; {} is {}",
            print::expr(pos_e),
            pos_t.described(ctx.view())
        );
        report(ctx, e, msg, None);
        bad = true;
    }
    match of_t.item() {
        Some(item) if !bad => item,
        Some(_) => Ty::Error,
        None => {
            if of_t != Ty::Error {
                let msg = format!(
                    "item works on lists and tables; {} is {}",
                    print::expr(of_e),
                    of_t.described(ctx.view())
                );
                report(ctx, e, msg, None);
            }
            Ty::Error
        }
    }
}

#[cfg(test)]
mod tests {
    fn diags(s: &str) -> Vec<String> {
        crate::check_source(s).iter().map(|d| d.render()).collect()
    }
    fn body(lines: &str) -> Vec<String> {
        diags(&format!(
            "record E\n  amount as number\n  name as text\ntable es of E in \"e.csv\"\nfeature start\n{lines}"
        ))
    }

    #[test]
    fn names_have_values() {
        assert!(body("  set n to 1\n  show n, es, \"a\", yes\n").is_empty());
        assert!(diags("feature start\n  show 1\ntest \"t\"\n  show shown\n").is_empty());
        assert_eq!(
            body("  show totl\n"),
            ["line 6: show totl. totl has no value."]
        );
        assert_eq!(
            body("  set total to 1\n  show total, totl\n"),
            ["line 7: show total, totl. totl has no value. Did you mean total?"]
        );
    }

    #[test]
    fn values_and_facts() {
        assert!(
            body(
                "  set n to 1\n  show n + 2, count of es, amount of first of es, whole of n, -n\n"
            )
            .is_empty()
        );
        assert_eq!(
            body("  set e to first of es\n  show amout of e\n"),
            ["line 7: show amout of e. E has no field amout. Did you mean amount?"]
        );
        assert_eq!(
            body("  set n to 1\n  show amount of n\n"),
            ["line 7: show amount of n. n is a number, so it has no field amount."]
        );
        assert_eq!(
            body("  set xs to list of 1\n  show amount of xs\n"),
            ["line 7: show amount of xs. xs is a list of number, so it has no field amount."]
        );
        assert_eq!(
            body("  show amount of es\n"),
            ["line 6: show amount of es. es is the table es, so it has no field amount."]
        );
        assert_eq!(
            body("  set n to 1\n  show count of n\n"),
            ["line 7: show count of n. count of works on lists and tables; n is a number."]
        );
        assert_eq!(
            body("  show whole of \"a\"\n"),
            ["line 6: show whole of \"a\". whole of works on numbers; \"a\" is text."]
        );
        assert_eq!(
            body("  show item (\"a\") of es\n"),
            [
                "line 6: show item (\"a\") of es. The position in item must be a number; (\"a\") is text."
            ]
        );
    }

    #[test]
    fn arithmetic_and_conversion() {
        assert_eq!(
            body("  show 1 + \"a\"\n"),
            ["line 6: show 1 + \"a\". + needs numbers on both sides; \"a\" is text."]
        );
        assert_eq!(
            body("  show 1 as number\n"),
            ["line 6: show 1 as number. as number converts text; 1 is already a number."]
        );
        assert_eq!(
            body("  show \"a\" as text\n"),
            ["line 6: show \"a\" as text. \"a\" is already text."]
        );
        assert_eq!(
            body("  show \"a\" as text with 2 places\n"),
            [
                "line 6: show \"a\" as text with 2 places. with places works on numbers; \"a\" is text."
            ]
        );
        assert_eq!(
            body("  show first of es as text\n"),
            [
                "line 6: show first of es as text. Only numbers and truths can be converted to text; first of es is E."
            ]
        );
        assert!(body("  show yes as text, 1 as text with 2 places, \"3\" as number\n").is_empty());
        assert_eq!(
            body("  show 1 + (2 + \"a\")\n"),
            ["line 6: show 1 + (2 + \"a\"). + needs numbers on both sides; \"a\" is text."]
        );
    }

    #[test]
    fn last_negation_item_and_no_input_features() {
        assert!(body("  load es\n  show amount of last of es\n").is_empty());
        assert_eq!(
            body("  show last of 1\n"),
            ["line 6: show last of 1. last of works on lists and tables; 1 is a number."]
        );
        assert_eq!(
            body("  show -\"a\"\n"),
            ["line 6: show -\"a\". negation works on numbers; \"a\" is text."]
        );
        assert_eq!(
            body("  set n to 1\n  show item 1 of n\n"),
            ["line 7: show item 1 of n. item works on lists and tables; n is a number."]
        );
        let by_name = "feature start\n  show zero\nfeature zero\n  give 1\n";
        assert!(diags(by_name).is_empty());
    }
}
