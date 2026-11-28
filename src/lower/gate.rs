//! The gate: until nested values are lowered, a program that declares or uses one is refused
//! before anything is lowered.

use crate::ast::program::{FieldDecl, Program};
use crate::ast::stmt::Stmt;
use crate::ast::walk::{for_each_expr_of, for_each_stmt};
use crate::ast::{ItemType, Line};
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
                if let Some(Some(ty)) = types.expr_types.get(e.id.0 as usize)
                    && nested(ty)
                {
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
    use crate::source::Source;

    /// A `TypeInfo` that records `ty` for every expression, as if the checker had.
    fn info(ty: Option<Ty>) -> TypeInfo {
        TypeInfo {
            expr_types: vec![ty; 64],
            features: Default::default(),
            names: Default::default(),
            tests: Vec::new(),
        }
    }

    fn first(text: &str, ty: Option<Ty>) -> Option<Line> {
        let program = crate::parse_source(&Source::new(text)).expect("parses");
        first_nested(&program, &info(ty))
    }

    #[test]
    fn the_gate_names_the_first_nested_line() {
        let declared =
            "record Cell\n  value as number\n  next as Cell or nothing\nfeature start\n  show 1\n";
        assert_eq!(first(declared, None), Some(3));
        // Only an expression's type shows a value built in a body.
        let body = "feature start\n  set g to 1\n  show 1\n";
        let grid = Ty::List(Box::new(Ty::List(Box::new(Ty::Number))));
        assert_eq!(first(body, Some(grid)), Some(2));
    }

    #[test]
    fn every_mode_is_refused() {
        let text = "feature start\n  show 1\n";
        let src = Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = info(Some(Ty::Maybe(Box::new(Ty::Number))));
        let want = "line 2: show 1. nested values arrive in milestone 8a.";
        let (m, t) = (&program, &types);
        let refusals = [
            crate::lower::lower(m, t, &src),
            crate::lower::lower_tests(m, t, &src),
            crate::lower::lower_trace(m, t, &src),
        ];
        for r in refusals {
            assert_eq!(r.err().unwrap().render(), want);
        }
    }

    #[test]
    fn v0_programs_pass_the_gate() {
        let mut seen = 0;
        for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/examples")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "gloss") {
                let text = std::fs::read_to_string(&path).unwrap();
                let src = Source::new(&text);
                let program = crate::parse_source(&src).expect("parses");
                let types = crate::check::check(&program, &src)
                    .types
                    .expect("checks clean");
                assert_eq!(first_nested(&program, &types), None, "{}", path.display());
                seen += 1;
            }
        }
        assert!(seen > 0);
    }
}
