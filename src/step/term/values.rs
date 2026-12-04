//! Values as styled spans (P11), in `show`'s words, and `fit` for a row too long for its panel.
//! Program text in a span reaches the grid only through the grid's cleaning put functions.

use super::grid::Style;
use crate::step::model::{Loc, Mark, Seg, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

fn span(text: &str, style: Style) -> Span {
    Span {
        text: text.into(),
        style,
    }
}

/// The value in `show`'s words; the item a mark names is `Reverse`. `at` is where the value
/// lives, with the root as a mark has it.
pub fn spans(v: &Value, at: &Loc, marks: &[Mark]) -> Vec<Span> {
    let plain = |s: String| vec![span(&s, Style::Plain)];
    match v {
        Value::Number(n) => plain(n.clone()),
        Value::Truth(b) => plain(if *b { "yes" } else { "no" }.into()),
        Value::Text(t) => plain(format!("\"{}\"", t.replace('"', "\"\""))),
        Value::Nothing(_) => plain("nothing".into()),
        Value::List(items) if items.is_empty() => plain("empty list".into()),
        Value::List(items) => {
            let mut out = vec![span("list of ", Style::Plain)];
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(span(", ", Style::Plain));
                }
                let mut item_at = at.clone();
                item_at.path.push(Seg::Item(i + 1));
                let mut part = part(item, &item_at, marks);
                if marks.iter().any(|m| m.at == *at && m.item == i + 1) {
                    part.iter_mut().for_each(|s| s.style = Style::Reverse);
                }
                out.extend(part);
            }
            out
        }
        Value::Record { name, fields } if fields.is_empty() => plain(name.clone()),
        Value::Record { name, fields } => {
            let mut out = vec![span(&format!("{name} with "), Style::Plain)];
            for (i, (field, value)) in fields.iter().enumerate() {
                out.push(span(
                    &format!("{}{field} ", if i > 0 { ", " } else { "" }),
                    Style::Plain,
                ));
                let mut field_at = at.clone();
                field_at.path.push(Seg::Field(field.clone()));
                out.extend(part(value, &field_at, marks));
            }
            out
        }
    }
}

/// A value inside a list or record: an open form is in parentheses.
fn part(v: &Value, at: &Loc, marks: &[Mark]) -> Vec<Span> {
    let open = match v {
        Value::List(items) => !items.is_empty(),
        Value::Record { fields, .. } => !fields.is_empty(),
        _ => false,
    };
    let mut out = spans(v, at, marks);
    if open {
        out.insert(0, span("(", Style::Plain));
        out.push(span(")", Style::Plain));
    }
    out
}

pub fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step::model::Root;

    fn n(s: &str) -> Value {
        Value::Number(s.into())
    }
    fn loc() -> Loc {
        Loc {
            root: Root::Frame(0),
            name: "v".into(),
            path: vec![],
        }
    }
    fn mark(at: Loc, item: usize) -> Mark {
        Mark { frame: 0, at, item }
    }
    fn list(items: &[&str]) -> Value {
        Value::List(items.iter().map(|s| n(s)).collect())
    }
    fn expense(name: &str, amount: &str) -> Value {
        Value::Record {
            name: "Expense".into(),
            fields: vec![
                ("name".into(), Value::Text(name.into())),
                ("amount".into(), n(amount)),
            ],
        }
    }
    fn reversed(spans: &[Span]) -> Vec<&str> {
        spans
            .iter()
            .filter(|s| s.style == Style::Reverse)
            .map(|s| s.text.as_str())
            .collect()
    }

    #[test]
    fn values_read_as_show_writes_them() {
        let say_it = |v: Value| plain(&spans(&v, &loc(), &[]));
        assert_eq!(say_it(n("3")), "3");
        assert_eq!(say_it(Value::Text("a \"b\"".into())), "\"a \"\"b\"\"\"");
        assert_eq!(say_it(Value::List(vec![])), "empty list");
        assert_eq!(say_it(list(&["1", "2"])), "list of 1, 2");
        assert_eq!(say_it(Value::Truth(true)), "yes");
        assert_eq!(say_it(Value::Truth(false)), "no");
        assert_eq!(say_it(Value::Nothing("Item".into())), "nothing");
    }

    #[test]
    fn records_and_nested_lists_use_parentheses_inside_lists() {
        let say_it = |v: Value| plain(&spans(&v, &loc(), &[]));
        assert_eq!(
            say_it(expense("Tea", "3")),
            "Expense with name \"Tea\", amount 3"
        );
        let two = Value::List(vec![expense("Tea", "3"), expense("Jam", "4")]);
        assert_eq!(
            say_it(two),
            "list of (Expense with name \"Tea\", amount 3), (Expense with name \"Jam\", amount 4)"
        );
        let grid = Value::List(vec![list(&["1", "2"]), list(&["3"]), Value::List(vec![])]);
        assert_eq!(
            say_it(grid),
            "list of (list of 1, 2), (list of 3), empty list"
        );
    }

    #[test]
    fn the_marked_item_is_reverse() {
        let at = loc();
        let s = spans(&list(&["1", "2", "3"]), &at, &[mark(at.clone(), 2)]);
        assert_eq!(reversed(&s), vec!["2"]);
        let s = spans(&list(&["2", "2"]), &at, &[mark(at.clone(), 2)]);
        assert_eq!(plain(&s), "list of 2, 2");
        assert_eq!(
            s.iter().map(|s| s.style).collect::<Vec<_>>(),
            vec![Style::Plain, Style::Plain, Style::Plain, Style::Reverse]
        );
    }

    #[test]
    fn a_mark_on_a_nested_list_marks_that_list_only() {
        let at = loc();
        let grid = Value::List(vec![list(&["1", "2"]), list(&["3"])]);
        let mut row = at.clone();
        row.path.push(Seg::Item(1));
        let s = spans(&grid, &at, &[mark(row, 2)]);
        assert_eq!(reversed(&s), vec!["2"]);
        let s = spans(&grid, &at, &[mark(at.clone(), 2)]);
        assert_eq!(reversed(&s).concat(), "(list of 3)");
        assert_eq!(s.first().map(|s| s.style), Some(Style::Plain));
    }

    #[test]
    fn a_mark_of_another_place_marks_nothing() {
        let mut other = loc();
        other.name = "w".into();
        let s = spans(&list(&["1", "2"]), &loc(), &[mark(other, 1)]);
        assert!(reversed(&s).is_empty());
    }
}
