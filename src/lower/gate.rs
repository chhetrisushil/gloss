//! The gate: until nested values are lowered, a program that declares or uses one is refused
//! before anything is lowered.

use crate::ast::program::{FieldDecl, Program};
use crate::ast::stmt::Stmt;
use crate::ast::walk::{for_each_expr_of, for_each_stmt};
use crate::ast::{ExprKind, ItemType, Line};
use crate::check::{Ty, TypeInfo};

/// Whether a type holds a `Maybe`, or a list inside a list.
fn nested(ty: &Ty) -> bool {
    match ty {
        Ty::Maybe(_) => true,
        Ty::List(item) => matches!(**item, Ty::List(_)) || nested(item),
        _ => false,
    }
}

/// The first line that declares or uses a nested value: a type that is not v0 (a record
/// field is v0 only when it is plain), or an expression whose type is nested.
pub(crate) fn first_nested(program: &Program, types: &TypeInfo) -> Option<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for record in program.records() {
        let plain = |f: &&FieldDecl| !(f.ty.is_v0() && matches!(f.ty.item, ItemType::Plain(_)));
        lines.extend(record.fields().filter(plain).map(|f| f.line));
    }
    for feature in program.features() {
        lines.extend(
            feature
                .needs
                .iter()
                .filter(|n| !n.ty.is_v0())
                .map(|n| n.line),
        );
    }
    let mut body = |stmts: &[Stmt]| {
        for_each_stmt(stmts, &mut |s| {
            for_each_expr_of(&s.kind, &mut |e| {
                let typed = matches!(types.expr_types.get(e.id.0 as usize),
                    Some(Some(ty)) if nested(ty));
                // The literal may have no recorded type, so it is counted as it is written.
                if typed || matches!(e.kind, ExprKind::Nothing(_)) {
                    lines.push(e.line);
                }
            });
        });
    };
    for feature in program.features() {
        body(&feature.body);
    }
    for test in program.tests() {
        body(&test.body);
    }
    lines.into_iter().min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::check;
    use crate::source::Source;

    fn first(text: &str) -> Option<Line> {
        let src = Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = check(&program, &src).types.expect("checks clean");
        first_nested(&program, &types)
    }

    #[test]
    fn the_gate_names_the_first_nested_line() {
        let declared =
            "record Cell\n  value as number\n  next as Cell or nothing\nfeature start\n  show 1\n";
        assert_eq!(first(declared), Some(3));
        // Only an expression's type shows it, whether the list is empty or built.
        let empty = "feature start\n  set g to empty list of list of number\n  show 1\n";
        assert_eq!(first(empty), Some(2));
        let built = "feature start\n  set g to list of (list of 1, 2)\n  show 1\n";
        assert_eq!(first(built), Some(2));
    }

    #[test]
    fn a_nothing_literal_is_counted() {
        let text = "record Cell\n  value as number\nfeature start\n  show 1\n  set c to nothing as Cell\n  show c\n";
        assert_eq!(first(text), Some(5));
    }

    #[test]
    fn every_mode_is_refused_and_the_ungated_lowering_is_not() {
        let text = "feature start\n  set g to empty list of list of number\n  show 1\n";
        let src = Source::new(text);
        let program = crate::parse_source(&src).unwrap();
        let types = check(&program, &src).types.unwrap();
        let want =
            "line 2: set g to empty list of list of number. nested values arrive in milestone 8a.";
        let (m, t) = (&program, &types);
        let refusals = [
            crate::lower::lower(m, t, &src),
            crate::lower::lower_tests(m, t, &src),
            crate::lower::lower_trace(m, t, &src),
            crate::lower::lower_explained(m, t, &src).map(|(module, _)| module),
        ];
        for r in refusals {
            assert_eq!(r.err().unwrap().render(), want);
        }
        let mode = crate::lower::Mode::Real;
        assert!(crate::lower::lower_ungated(&program, &types, &src, mode).is_ok());
    }

    #[test]
    fn v0_programs_pass_the_gate() {
        let mut seen = 0;
        for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/examples")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "gloss") {
                let text = std::fs::read_to_string(&path).unwrap();
                assert_eq!(first(&text), None, "{}", path.display());
                seen += 1;
            }
        }
        assert!(seen > 0);
    }
}
