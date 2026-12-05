use super::Ty;
use crate::program::shown;

/// The file a message is written in, which decides how a record or table of another file
/// reads: types reach a reader only through `describe` and `described`, which take it.
#[derive(Clone, Copy)]
pub struct View<'a> {
    /// The path of the file, `None` for the main file.
    pub here: Option<&'a str>,
    pub main: &'a str,
}

impl View<'_> {
    /// A message in the main file.
    pub const MAIN: View<'static> = View {
        here: None,
        main: "",
    };
}

impl Ty {
    /// How the type reads in messages.
    pub fn describe(&self, v: View) -> String {
        match self {
            Ty::Number => "number".into(),
            Ty::Text => "text".into(),
            Ty::Truth => "truth".into(),
            Ty::Record(key) => shown(key, v.here, v.main),
            Ty::List(item) => format!("list of {}", item.describe(v)),
            Ty::Table { table, .. } => format!("table {}", shown(table, v.here, v.main)),
            Ty::NoValue | Ty::NothingLit => "nothing".into(),
            Ty::Maybe(inner) => format!("{} or nothing", inner.describe(v)),
            Ty::Error => "an error".into(),
        }
    }

    /// The item type of a list or table.
    pub fn item(&self) -> Option<Ty> {
        match self {
            Ty::List(item) => Some((**item).clone()),
            Ty::Table { record, .. } => Some(Ty::Record(record.clone())),
            _ => None,
        }
    }

    /// A table taken as a value is a list of its record; only the name of a declared table
    /// keeps `Ty::Table`, so variables, gives and comparisons never see one.
    pub fn norm(self) -> Ty {
        match self {
            Ty::Table { record, .. } => Ty::List(Box::new(Ty::Record(record))),
            Ty::Maybe(inner) => Ty::Maybe(Box::new(inner.norm())),
            other => other,
        }
    }

    /// The type with its article, as in "n is a number".
    pub fn described(&self, v: View) -> String {
        match self {
            Ty::Number | Ty::Truth | Ty::List(_) => format!("a {}", self.describe(v)),
            Ty::Table { .. } => format!("the {}", self.describe(v)),
            _ => self.describe(v),
        }
    }
}

/// True when a value of type `got` may be stored, passed or given where `want` is wanted: the
/// types are equal (a table taken as the list of its record), or `want` is `T or nothing` and
/// `got` is `T`. It has a direction: a `T or nothing` never fits a `T`.
pub(crate) fn fits(got: &Ty, want: &Ty) -> bool {
    let (got, want) = (got.clone().norm(), want.clone().norm());
    got == want || matches!(&want, Ty::Maybe(inner) if **inner == got || got == Ty::NothingLit)
}

/// True when a plain number or truth `got` is stored where `T or nothing` is wanted, so it
/// needs a box. A value that is already a `T or nothing`, or `nothing`, never does.
pub(crate) fn boxes(got: &Ty, want: &Ty) -> bool {
    matches!(got, Ty::Number | Ty::Truth) && fits(got, want) && got != want
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_and_itemises() {
        let list = Ty::List(Box::new(Ty::Number));
        assert_eq!(list.describe(View::MAIN), "list of number");
        let table = Ty::Table {
            table: "es".into(),
            record: "E".into(),
        };
        assert_eq!(table.describe(View::MAIN), "table es");
        assert_eq!(Ty::NoValue.describe(View::MAIN), "nothing");
        assert_eq!(list.item(), Some(Ty::Number));
        assert_eq!(table.item(), Some(Ty::Record("E".into())));
        assert_eq!(Ty::Text.item(), None);
        assert_eq!(Ty::Number.described(View::MAIN), "a number");
        assert_eq!(Ty::Text.described(View::MAIN), "text");
        assert_eq!(list.described(View::MAIN), "a list of number");
        assert_eq!(table.described(View::MAIN), "the table es");
    }

    #[test]
    fn a_value_fits_its_maybe_and_not_the_reverse() {
        let cell = Ty::Record("Cell".into());
        let maybe = Ty::Maybe(Box::new(cell.clone()));
        assert!(fits(&cell, &cell));
        assert!(fits(&cell, &maybe));
        assert!(fits(&maybe, &maybe));
        assert!(!fits(&maybe, &cell));
        assert!(!fits(&Ty::Text, &maybe));
        assert!(fits(&Ty::NothingLit, &maybe));
        assert!(!fits(&Ty::NothingLit, &cell));
        assert!(!fits(&maybe, &Ty::NothingLit));
        let number = Ty::Maybe(Box::new(Ty::Number));
        assert!(boxes(&Ty::Number, &number));
        assert!(!boxes(&number, &number));
        assert!(!boxes(&Ty::NothingLit, &number));
        assert!(!boxes(&Ty::Number, &Ty::Number));
        assert!(!boxes(&Ty::Text, &Ty::Maybe(Box::new(Ty::Text))));
        let table = Ty::Table {
            table: "cells".into(),
            record: "Cell".into(),
        };
        assert!(fits(&table, &Ty::List(Box::new(cell))));
    }

    #[test]
    fn maybe_describes_and_has_no_item() {
        let cell = Ty::Maybe(Box::new(Ty::Record("Cell".into())));
        assert_eq!(cell.describe(View::MAIN), "Cell or nothing");
        assert_eq!(cell.described(View::MAIN), "Cell or nothing");
        assert_eq!(cell.item(), None);
        let grid = Ty::List(Box::new(Ty::List(Box::new(Ty::Number))));
        assert_eq!(grid.describe(View::MAIN), "list of list of number");
        assert_eq!(cell.clone().norm(), cell);
    }
}
