//! The program overview's content: a frame of features per file and an arrow per calling pair.

use std::collections::{BTreeSet, HashMap};

use crate::ast::ExprKind;
use crate::ast::stmt::StmtKind;
use crate::ast::walk::{for_each_expr_of, for_each_stmt};
use crate::check::{NameKind, TypeInfo};
use crate::program::load::Loaded;

/// The frames, and the arrows between features by index across all frames in order.
pub(crate) struct Overview {
    pub frames: Vec<Frame>,
    /// `(caller, callee)`, sorted, each pair once.
    pub arrows: Vec<(usize, usize)>,
}

/// One file: its label (the main file's name, else the unit's path) and its features' names.
pub(crate) struct Frame {
    pub label: String,
    pub features: Vec<String>,
}

/// The overview of a checked program: one frame per file, one arrow per calling pair.
pub(crate) fn overview(loaded: &Loaded, types: &TypeInfo) -> Overview {
    let main = loaded.main_name.as_str();
    let label_of = |u: usize| loaded.units[u].path.as_deref().unwrap_or(main);
    let mut index: HashMap<(usize, &str), usize> = HashMap::new();
    let mut frames = Vec::new();
    for (u, unit) in loaded.units.iter().enumerate() {
        let mut features = Vec::new();
        for f in unit.program.features() {
            index.insert((u, f.name.as_str()), index.len());
            features.push(f.name.clone());
        }
        frames.push(Frame {
            label: label_of(u).to_string(),
            features,
        });
    }
    let mut unit_of: HashMap<&str, usize> = HashMap::new();
    for u in 0..loaded.units.len() {
        unit_of.entry(label_of(u)).or_insert(u);
    }
    let mut arrows = BTreeSet::new();
    for (u, unit) in loaded.units.iter().enumerate() {
        for f in unit.program.features() {
            let caller = index[&(u, f.name.as_str())];
            let mut callee = |name: &str, file: Option<&str>| {
                let target = match file {
                    None => Some(u),
                    Some(p) => unit_of.get(p).copied(),
                };
                if let Some(&to) = target.and_then(|v| index.get(&(v, name))) {
                    arrows.insert((caller, to));
                }
            };
            for_each_stmt(&f.body, &mut |s| {
                if let StmtKind::Run { feature, file, .. } = &s.kind {
                    callee(feature, file.as_deref());
                }
                for_each_expr_of(&s.kind, &mut |e| {
                    let marked = types.names.get(&e.id) == Some(&NameKind::FeatureCall);
                    match &e.kind {
                        ExprKind::Call { feature, file, .. } => callee(feature, file.as_deref()),
                        ExprKind::Name(n) if marked => callee(n, None),
                        ExprKind::InFile { name, file } if marked => callee(name, Some(file)),
                        _ => {}
                    }
                });
            });
        }
    }
    Overview {
        frames,
        arrows: arrows.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::folder::MemFolder;

    fn of(main: &str, used: &[(&str, &str)]) -> Overview {
        let (ds, checked) = crate::check_files("main.gloss", main, &MemFolder::new(used));
        assert!(ds.iter().all(|d| !d.is_error()), "{ds:?}");
        let checked = checked.unwrap();
        overview(&checked.loaded, &checked.types)
    }

    const UTIL: &str = "feature answer\n  give 42\n\nfeature other\n  show 1\n";

    #[test]
    fn overview_has_a_frame_per_file_main_first() {
        let main = "use \"util.gloss\"\nfeature start\n  run other of util.gloss\n";
        let o = of(main, &[("util.gloss", UTIL)]);
        let frames: Vec<_> = o
            .frames
            .iter()
            .map(|f| (&f.label[..], &f.features))
            .collect();
        let starts = vec!["start".to_string()];
        let util = vec!["answer".to_string(), "other".to_string()];
        assert_eq!(frames, [("main.gloss", &starts), ("util.gloss", &util)]);
    }

    #[test]
    fn overview_has_one_arrow_per_calling_pair() {
        let main = "use \"util.gloss\"\nfeature start\n  run other of util.gloss\n  run other of util.gloss\n";
        assert_eq!(of(main, &[("util.gloss", UTIL)]).arrows, [(0, 2)]);
    }

    #[test]
    fn overview_counts_bare_and_nested_calls() {
        let used = "feature a\n  give 1\n\nfeature b\n  needs n as number\n  give 2\n\nfeature c\n  show 3\n";
        let main = "use \"u.gloss\"\nfeature start\n  set x to a of u.gloss\n  repeat while x is 1\n    run c of u.gloss\n    set x to b of u.gloss with 1\n";
        let o = of(main, &[("u.gloss", used)]);
        assert_eq!(o.arrows, [(0, 1), (0, 2), (0, 3)]);
    }

    #[test]
    fn overview_counts_a_bare_call_of_the_same_file() {
        let local = "feature start\n  set x to one\n  show x\n\nfeature one\n  give 1\n";
        assert_eq!(of(local, &[]).arrows, [(0, 1)]);
    }

    #[test]
    fn overview_counts_calls_in_nested_expressions_and_otherwise_branches() {
        let used = "feature a\n  give 1\n\nfeature b\n  needs n as number\n  give 2\n\nfeature c\n  show 3\n";
        let main = "use \"u.gloss\"\nfeature start\n  show (b of u.gloss with a of u.gloss) + 1\n  if 1 is 2\n    show 1\n  otherwise\n    run c of u.gloss\n";
        let o = of(main, &[("u.gloss", used)]);
        assert_eq!(o.arrows, [(0, 1), (0, 2), (0, 3)]);
    }

    #[test]
    fn overview_reads_a_name_as_a_call_only_when_the_checker_marks_it() {
        let main = "use \"u.gloss\"\nfeature start\n  set x to one\n  set y to answer of u.gloss\n  show x + y\n\nfeature one\n  give 1\n";
        let used = "feature answer\n  give 42\n";
        let (ds, checked) =
            crate::check_files("main.gloss", main, &MemFolder::new(&[("u.gloss", used)]));
        assert!(ds.iter().all(|d| !d.is_error()), "{ds:?}");
        let checked = checked.unwrap();
        assert_eq!(
            overview(&checked.loaded, &checked.types).arrows,
            [(0, 1), (0, 2)]
        );
        // With no name marked as a call, neither a bare name nor an `of FILE` name is one.
        let unmarked = TypeInfo::default();
        assert_eq!(overview(&checked.loaded, &unmarked).arrows, []);
    }

    #[test]
    fn overview_keeps_self_and_cross_file_cycles() {
        let used = "use \"main.gloss\"\nfeature ping\n  run start of main.gloss\n";
        let main =
            "use \"u.gloss\"\nfeature start\n  run ping of u.gloss\n  if 1 is 2\n    run start\n";
        let o = of(main, &[("u.gloss", used)]);
        assert_eq!(o.arrows, [(0, 0), (0, 1), (1, 0)]);
    }

    #[test]
    fn overview_ignores_a_variable_named_like_a_feature() {
        let main = "use \"util.gloss\"\nfeature start\n  set answer to 1\n  show answer\n  run other of util.gloss\n";
        assert_eq!(of(main, &[("util.gloss", UTIL)]).arrows, [(0, 2)]);
    }
}
