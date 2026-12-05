//! Which file a name written as `NAME of FILE` comes from (P11).

use super::{Ctx, Ty, similar};
use crate::ast::program::{FeatureDecl, RecordDecl, TableDecl};
use crate::ast::{ItemType, PlainType, Type};
use crate::diag::Diagnostic;
use crate::program::key;

/// What a reference names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Feature,
    Record,
    Table,
    /// A bare `NAME of FILE`: a table, or a feature with no inputs.
    FeatureOrTable,
}

/// What a bare `NAME of FILE` names.
pub enum Named<'a> {
    Feature(String, &'a FeatureDecl),
    Table(Ty),
}

impl What {
    fn noun(self) -> &'static str {
        match self {
            What::Feature => "feature",
            What::Record => "record",
            What::Table => "table",
            What::FeatureOrTable => "feature or table",
        }
    }
}

impl<'a> Ctx<'a> {
    /// The names of one kind declared in unit `index`.
    fn names_in(&self, index: usize, what: What) -> Vec<&'a str> {
        let units = self.units;
        let p = &units[index].program;
        let mut names: Vec<&'a str> = Vec::new();
        if matches!(what, What::Feature | What::FeatureOrTable) {
            names.extend(p.features().map(|f| f.name.as_str()));
        }
        if matches!(what, What::Record) {
            names.extend(p.records().map(|r| r.name.as_str()));
        }
        if matches!(what, What::Table | What::FeatureOrTable) {
            names.extend(p.tables().map(|t| t.name.as_str()));
        }
        names
    }

    /// Reports `problem` at `line` as the one message about that reference.
    fn reject(&mut self, line: u32, problem: String) -> Option<usize> {
        let d = self.error(line, problem);
        self.refuse(d);
        None
    }

    /// Keeps a refusal once, however many times a line repeats the reference.
    fn refuse(&mut self, d: Diagnostic) {
        if !self.refused.contains(&d) {
            self.refused.push(d);
        }
    }

    /// The unit named by `of P` from the current file, or the P11 message that refuses it.
    fn reach(&mut self, p: &str, line: u32) -> Option<usize> {
        let own = self.path().unwrap_or(self.main_name);
        if p == own {
            return self.reject(line, format!("{p} is this file; leave out \"of {p}\""));
        }
        if !self.program.uses.iter().any(|u| u.path == p) {
            let msg = format!("{p} is not used by this file; add use \"{p}\" at the top");
            return self.reject(line, msg);
        }
        let units = self.units;
        let main = self.main_name;
        let index = units
            .iter()
            .position(|u| u.path.as_deref().unwrap_or(main) == p);
        Some(index.expect("the loader loads every file a use names"))
    }

    /// The key of the item `name` of kind `what`, found in the current file when `file` is
    /// `None`, else in the file `file` after the checks of P11. A missing item in the current
    /// file gives `None` with no message: the body checks word that. Every other refusal is
    /// reported here, once.
    pub(super) fn resolve(
        &mut self,
        what: What,
        name: &str,
        file: Option<&str>,
        line: u32,
    ) -> Option<String> {
        self.resolve_unit(what, name, file, line).map(|(_, k)| k)
    }

    /// Like `resolve`, with the index of the file the item is in.
    fn resolve_unit(
        &mut self,
        what: What,
        name: &str,
        file: Option<&str>,
        line: u32,
    ) -> Option<(usize, String)> {
        let (unit, shown_file) = match file {
            None => (self.current, None),
            Some(p) => (self.reach(p, line)?, Some(p)),
        };
        let names = self.names_in(unit, what);
        if names.contains(&name) {
            return Some((unit, key(self.units[unit].path.as_deref(), name)));
        }
        let p = shown_file?;
        let msg = format!("There is no {} named {name} in {p}", what.noun());
        let mut d = self.error(line, msg);
        if let Some(s) = similar::nearest(name, names.iter().copied()) {
            d = d.suggest(s);
        }
        self.refuse(d);
        None
    }

    /// The feature `name` as written in the current file, with its key: `what` is `Feature`, or
    /// `FeatureOrTable` for a bare `NAME of FILE`, which gives `None` for a table. A refusal
    /// is reported once; a feature missing from the current file gives `None` with no message.
    pub fn feature_of(
        &mut self,
        what: What,
        name: &str,
        file: Option<&str>,
        line: u32,
    ) -> Option<(String, &'a FeatureDecl)> {
        let (unit, key) = self.resolve_unit(what, name, file, line)?;
        let units = self.units;
        let decl = units[unit].program.features().find(|f| f.name == name)?;
        Some((key, decl))
    }

    /// The file `of P` names when written in file `from`, with no message: `None` when `P` is
    /// that file itself or `from` has no `use` of it.
    pub fn unit_used(&self, from: usize, p: &str) -> Option<usize> {
        let units = self.units;
        let own = units[from].path.as_deref().unwrap_or(self.main_name);
        if p == own || !units[from].program.uses.iter().any(|u| u.path == p) {
            return None;
        }
        let main = self.main_name;
        units
            .iter()
            .position(|u| u.path.as_deref().unwrap_or(main) == p)
    }

    /// The first feature declared under `key`, with the index of its file.
    pub fn feature_by_key(&self, wanted: &str) -> Option<(usize, &'a FeatureDecl)> {
        let units = self.units;
        units.iter().enumerate().find_map(|(u, unit)| {
            let path = unit.path.as_deref();
            let found = unit
                .program
                .features()
                .find(|f| key(path, &f.name) == wanted);
            found.map(|f| (u, f))
        })
    }

    /// The key of the record `name` as written in unit `unit`, with no message: `None` when its
    /// `of FILE` is refused (the reference's own message says so) or names no such record.
    pub fn record_key(&self, unit: usize, name: &str, file: Option<&str>) -> Option<String> {
        let at = match file {
            None => unit,
            Some(p) => self.unit_used(unit, p)?,
        };
        let units = self.units;
        let there = &units[at];
        let found = there.program.records().any(|r| r.name == name);
        (found || file.is_none()).then(|| key(there.path.as_deref(), name))
    }

    /// The checker type of a declared type written in unit `unit`; a record of another file
    /// that cannot be found is `Ty::Error`.
    pub fn ty_in(&self, unit: usize, t: &Type) -> Ty {
        let item = self.item_ty_in(unit, &t.item);
        match t.or_nothing {
            true => Ty::Maybe(Box::new(item)),
            false => item,
        }
    }

    /// Like `ty_in`, for the current file.
    pub fn ty_here(&self, t: &Type) -> Ty {
        self.ty_in(self.current, t)
    }

    pub fn item_ty_in(&self, unit: usize, t: &ItemType) -> Ty {
        match t {
            ItemType::Plain(PlainType::Number) => Ty::Number,
            ItemType::Plain(PlainType::Text) => Ty::Text,
            ItemType::Plain(PlainType::Truth) => Ty::Truth,
            ItemType::Record(name, file) => match self.record_key(unit, name, file.as_deref()) {
                Some(k) => Ty::Record(k),
                None => Ty::Error,
            },
            ItemType::List(inner) => match self.item_ty_in(unit, inner) {
                Ty::Error => Ty::Error,
                item => Ty::List(Box::new(item)),
            },
        }
    }

    /// The key of the record a table declared in unit `unit` holds: `None` when its `of FILE`
    /// is refused or the record is missing there (the reference's own message says so).
    pub fn table_record(&self, unit: usize, t: &TableDecl) -> Option<String> {
        self.record_key(unit, &t.record, t.record_file.as_deref())
    }

    /// The type of the table `t` declared in unit `unit`; `Ty::Error` when its record is unknown.
    pub fn table_ty(&self, unit: usize, t: &TableDecl) -> Ty {
        let path = self.units[unit].path.as_deref();
        match self.table_record(unit, t) {
            Some(record) => Ty::Table {
                table: key(path, &t.name),
                record,
            },
            None => Ty::Error,
        }
    }

    /// The key of the table `name` as written in unit `unit`, with no message: `None` when its
    /// `of FILE` is refused or no such table is there.
    pub fn table_key(&self, unit: usize, name: &str, file: Option<&str>) -> Option<String> {
        let at = match file {
            None => unit,
            Some(p) => self.unit_used(unit, p)?,
        };
        let there = &self.units[at];
        let found = there.program.tables().any(|t| t.name == name);
        found.then(|| key(there.path.as_deref(), name))
    }

    /// The table `name` as written in the current file, with no `of FILE` or after the checks
    /// of P11 (reported once). A missing table in the current file gives `None` with no message.
    pub fn table_of(&mut self, name: &str, file: Option<&str>, line: u32) -> Option<Ty> {
        let (unit, _) = self.resolve_unit(What::Table, name, file, line)?;
        let units = self.units;
        let decl = units[unit].program.tables().find(|t| t.name == name)?;
        Some(self.table_ty(unit, decl))
    }

    /// A bare `NAME of FILE`: the feature or the table of that name, after the checks of P11.
    pub fn named_in(&mut self, name: &str, file: &str, line: u32) -> Option<Named<'a>> {
        let (unit, key) = self.resolve_unit(What::FeatureOrTable, name, Some(file), line)?;
        let units = self.units;
        let program = &units[unit].program;
        match program.features().find(|f| f.name == name) {
            Some(f) => Some(Named::Feature(key, f)),
            None => {
                let table = program.tables().find(|t| t.name == name)?;
                Some(Named::Table(self.table_ty(unit, table)))
            }
        }
    }

    /// The record declared under `wanted`, with the index of its file.
    pub fn record_by_key(&self, wanted: &str) -> Option<(usize, &'a RecordDecl)> {
        let units = self.units;
        units.iter().enumerate().find_map(|(u, unit)| {
            let path = unit.path.as_deref();
            let found = unit
                .program
                .records()
                .find(|r| key(path, &r.name) == wanted);
            found.map(|r| (u, r))
        })
    }

    pub fn resolve_feature(&mut self, name: &str, file: Option<&str>, line: u32) -> Option<String> {
        self.resolve(What::Feature, name, file, line)
    }

    pub fn resolve_record(&mut self, name: &str, file: Option<&str>, line: u32) -> Option<String> {
        self.resolve(What::Record, name, file, line)
    }

    pub fn resolve_table(&mut self, name: &str, file: Option<&str>, line: u32) -> Option<String> {
        self.resolve(What::Table, name, file, line)
    }

    /// A bare `NAME of FILE`: a table or a feature of that file.
    pub fn resolve_name(&mut self, name: &str, file: Option<&str>, line: u32) -> Option<String> {
        self.resolve(What::FeatureOrTable, name, file, line)
    }
}

#[cfg(test)]
mod tests {
    use crate::check::Ctx;

    #[test]
    fn record_types_are_keyed_by_the_file_they_are_written_in() {
        use crate::ast::{ItemType, Type};
        use crate::check::Ty;
        let main = "use \"a.gloss\"\nrecord E\n  n as number\nfeature start\n  show 1\n";
        let a = "record E\n  n as number\n";
        let folder = crate::program::folder::MemFolder::new(&[("a.gloss", a)]);
        let loaded = crate::program::load::load("main.gloss", main, &folder)
            .1
            .unwrap();
        let mut ctx = Ctx::new(&loaded);
        let ty = |name: &str, file: Option<&str>| Type {
            item: ItemType::Record(name.into(), file.map(String::from)),
            or_nothing: false,
        };
        assert_eq!(ctx.ty_here(&ty("E", None)), Ty::Record("E".into()));
        assert_eq!(
            ctx.ty_here(&ty("E", Some("a.gloss"))),
            Ty::Record("a.gloss/E".into())
        );
        assert_eq!(ctx.ty_here(&ty("E", Some("zz.gloss"))), Ty::Error);
        assert_eq!(ctx.ty_here(&ty("F", Some("a.gloss"))), Ty::Error);
        assert_eq!(ctx.record_by_key("a.gloss/E").map(|r| r.0), Some(1));
        ctx.set_current(1);
        assert_eq!(
            ctx.ty_here(&ty("E", Some("main.gloss"))),
            Ty::Error,
            "a.gloss does not use main.gloss"
        );
        assert_eq!(ctx.ty_here(&ty("E", None)), Ty::Record("a.gloss/E".into()));
        assert_eq!(ctx.ty_in(0, &ty("E", None)), Ty::Record("E".into()));
    }

    #[test]
    fn resolution_gives_keys() {
        let main = "use \"a.gloss\"\nfeature start\n  show 1\n";
        let a = "use \"main.gloss\"\nfeature f\n  show 1\n";
        let folder = crate::program::folder::MemFolder::new(&[("a.gloss", a)]);
        let loaded = crate::program::load::load("main.gloss", main, &folder)
            .1
            .unwrap();
        let mut ctx = Ctx::new(&loaded);
        assert_eq!(ctx.resolve_feature("start", None, 1), Some("start".into()));
        assert_eq!(
            ctx.resolve_feature("f", Some("a.gloss"), 1),
            Some("a.gloss/f".into())
        );
        assert_eq!(ctx.resolve_feature("f", Some("b.gloss"), 1), None);
        ctx.set_current(1);
        assert_eq!(
            ctx.resolve_feature("start", Some("main.gloss"), 1),
            Some("start".into())
        );
        assert_eq!(ctx.resolve_feature("f", None, 1), Some("a.gloss/f".into()));
        assert_eq!(ctx.resolve_record("E", Some("main.gloss"), 1), None);
    }

    #[test]
    fn features_are_found_by_file_and_by_key() {
        use super::What;
        let main = "use \"a.gloss\"\nfeature start\n  show 1\n";
        let a = "feature f\n  show 1\n";
        let folder = crate::program::folder::MemFolder::new(&[("a.gloss", a)]);
        let loaded = crate::program::load::load("main.gloss", main, &folder)
            .1
            .unwrap();
        let mut ctx = Ctx::new(&loaded);
        assert_eq!(ctx.unit_used(0, "a.gloss"), Some(1));
        assert_eq!(ctx.unit_used(0, "main.gloss"), None);
        assert_eq!(ctx.unit_used(1, "main.gloss"), None);
        assert_eq!(ctx.unit_used(0, "b.gloss"), None);
        let (key, f) = ctx
            .feature_of(What::Feature, "f", Some("a.gloss"), 1)
            .unwrap();
        assert_eq!((key.as_str(), f.name.as_str()), ("a.gloss/f", "f"));
        assert!(ctx.feature_of(What::Feature, "f", None, 1).is_none());
        assert_eq!(ctx.feature_by_key("a.gloss/f").map(|(u, _)| u), Some(1));
        assert_eq!(ctx.feature_by_key("start").map(|(u, _)| u), Some(0));
        assert!(ctx.feature_by_key("f").is_none());
    }
}
