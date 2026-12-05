//! Which file a name written as `NAME of FILE` comes from (P11).

use super::{Ctx, similar};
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
        self.rejected.insert((self.current, line));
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
        let (unit, shown_file) = match file {
            None => (self.current, None),
            Some(p) => (self.reach(p, line)?, Some(p)),
        };
        let names = self.names_in(unit, what);
        if names.contains(&name) {
            return Some(key(self.units[unit].path.as_deref(), name));
        }
        let p = shown_file?;
        let msg = format!("There is no {} named {name} in {p}", what.noun());
        self.rejected.insert((self.current, line));
        let mut d = self.error(line, msg);
        if let Some(s) = similar::nearest(name, names.iter().copied()) {
            d = d.suggest(s);
        }
        self.refuse(d);
        None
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
}
