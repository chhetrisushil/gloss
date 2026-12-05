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

#[cfg(test)]
pub fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

/// The spans' characters from `from` to `to`, keeping styles.
fn slice(spans: &[Span], from: usize, to: usize) -> Vec<Span> {
    let mut out = Vec::new();
    let mut pos = 0;
    for s in spans {
        let len = s.text.chars().count();
        let (a, b) = (from.max(pos), to.min(pos + len));
        if a < b {
            let text: String = s.text.chars().skip(a - pos).take(b - a).collect();
            out.push(Span {
                text,
                style: s.style,
            });
        }
        pos += len;
    }
    out
}

/// At most `width` cells. A longer row is cut on the right with `…`, unless the first
/// run of `Reverse` spans (ending at `me`) would be cut: then it starts with `…` and shows the mark and
/// up to three cells after it (`me + min(3, width - 3)`), ending in `…` if more follows.
pub fn fit(spans: Vec<Span>, width: usize) -> Vec<Span> {
    let total: usize = spans.iter().map(|s| s.text.chars().count()).sum();
    if total <= width {
        return spans;
    }
    if width == 0 {
        return Vec::new();
    }
    let mut me = 0;
    let mut pos = 0;
    for s in &spans {
        if s.style != Style::Reverse && me > 0 {
            break;
        }
        pos += s.text.chars().count();
        if s.style == Style::Reverse {
            me = pos;
        }
    }
    let dots = span("…", Style::Plain);
    if me < width {
        let mut out = slice(&spans, 0, width - 1);
        out.push(dots);
        return out;
    }
    let e = total.min(me + 3.min(width.saturating_sub(3)));
    let more = e < total;
    let cells = width - 1 - more as usize;
    let mut out = vec![dots.clone()];
    out.extend(slice(&spans, e.saturating_sub(cells), e));
    if more {
        out.push(dots);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step::model::Root;
    use crate::trace::value::say;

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
    fn one(text: &str, mark: Option<std::ops::Range<usize>>) -> Vec<Span> {
        let Some(r) = mark else {
            return vec![span(text, Style::Plain)];
        };
        let c: Vec<char> = text.chars().collect();
        let s = |a: usize, b: usize, st| span(&c[a..b].iter().collect::<String>(), st);
        vec![
            s(0, r.start, Style::Plain),
            s(r.start, r.end, Style::Reverse),
            s(r.end, c.len(), Style::Plain),
        ]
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

    #[test]
    fn fit_leaves_a_short_value_alone() {
        let v = one("abcdef", Some(2..3));
        assert_eq!(fit(v.clone(), 6), v);
        assert_eq!(fit(v.clone(), 9), v);
    }

    #[test]
    fn fit_cuts_the_right_end_when_the_mark_is_early_or_absent() {
        assert_eq!(plain(&fit(one("abcdefghij", None), 6)), "abcde…");
        assert_eq!(plain(&fit(one("abcdefghij", Some(4..5)), 6)), "abcde…");
    }

    #[test]
    fn fit_scrolls_to_a_late_mark() {
        assert_eq!(plain(&fit(one("abcdefghij", Some(7..8)), 6)), "…fghij");
        assert_eq!(plain(&fit(one("abcdefghij", Some(5..6)), 6)), "…fghi…");
    }

    #[test]
    fn fit_never_exceeds_the_width_and_keeps_the_mark() {
        let text = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWX";
        assert_eq!(text.chars().count(), 60);
        for width in 4..=40 {
            for m in 0..60 {
                let s = fit(one(text, Some(m..m + 1)), width);
                let want = text.chars().nth(m).unwrap().to_string();
                assert!(plain(&s).chars().count() <= width, "width {width} mark {m}");
                assert_eq!(reversed(&s), vec![want.as_str()], "width {width} mark {m}");
            }
        }
    }

    #[test]
    fn fit_keeps_a_marked_record_whole_when_it_fits() {
        let at = loc();
        let rows = (1..=4).map(|i| expense("Tea", &i.to_string())).collect();
        let s = spans(&Value::List(rows), &at, &[mark(at.clone(), 3)]);
        let want = "(Expense with name \"Tea\", amount 3)";
        assert_eq!(reversed(&s).concat(), want);
        let cut = fit(s, 50);
        assert!(plain(&cut).chars().count() <= 50);
        assert_eq!(reversed(&cut).concat(), want);
    }

    #[test]
    fn fit_follows_the_first_of_two_marks() {
        let at = loc();
        let v = Value::List((10..22).map(|i| n(&i.to_string())).collect());
        let s = spans(&v, &at, &[mark(at.clone(), 11), mark(at.clone(), 3)]);
        assert_eq!(reversed(&fit(s, 20)), vec!["12"]);
    }

    #[test]
    fn fit_keeps_a_long_mark_whole_up_to_width_minus_five() {
        let text = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWX";
        for width in 6..=40 {
            for m in 0..=(60 - (width - 5)) {
                let s = fit(one(text, Some(m..m + width - 5)), width);
                assert!(plain(&s).chars().count() <= width, "width {width} mark {m}");
                let want: String = text.chars().skip(m).take(width - 5).collect();
                assert_eq!(reversed(&s).concat(), want, "width {width} mark {m}");
            }
        }
    }

    #[test]
    fn spans_do_not_cut_long_lists_or_texts() {
        let items: Vec<Value> = (1..=5).map(|i| n(&i.to_string())).collect();
        assert_eq!(
            plain(&spans(&Value::List(items), &loc(), &[])),
            "list of 1, 2, 3, 4, 5"
        );
        let long = "x".repeat(70);
        assert_eq!(
            plain(&spans(&Value::Text(long.clone()), &loc(), &[])),
            format!("\"{long}\"")
        );
    }

    #[test]
    fn the_words_match_trace_say_where_say_does_not_cut() {
        let long_free = Value::Text("say \"hi\" to Ann".into());
        let values = vec![
            n("3"),
            n("7.5"),
            long_free,
            Value::Truth(true),
            Value::Truth(false),
            Value::Nothing("Item".into()),
            Value::List(vec![]),
            list(&["1", "2", "3"]),
            Value::List(vec![Value::Text("a".into()), Value::Text("b\"".into())]),
            expense("Tea", "3"),
            Value::List(vec![expense("Tea", "3"), expense("Jam", "4")]),
            Value::List(vec![list(&["1", "2"]), Value::List(vec![]), list(&["3"])]),
            Value::Record {
                name: "Empty".into(),
                fields: vec![],
            },
        ];
        for v in values {
            assert_eq!(plain(&spans(&v, &loc(), &[])), say(&v));
        }
    }
}
