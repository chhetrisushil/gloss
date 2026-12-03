//! The step model as compact JSON, safe to embed in a `<script>` element: `<`, `>` and `&`
//! are always written as `\u003c`, `\u003e` and `\u0026`.

use super::model::{Cond, Cursor, Failure, Frame, Loc, Model, OutLine, Root, Seg, Value};
use std::fmt::Write;

pub(super) fn num(out: &mut String, n: impl std::fmt::Display) {
    let _ = write!(out, "{n}");
}

/// Writes `items` separated by commas, each through `one`.
pub(super) fn seq<T>(out: &mut String, items: &[T], mut one: impl FnMut(&mut String, &T)) {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        one(out, item);
    }
}

fn pair(out: &mut String, name: &str, v: &Value) {
    out.push('[');
    string(out, name);
    out.push(',');
    value(out, v);
    out.push(']');
}

fn pairs(out: &mut String, items: &[(String, Value)]) {
    out.push('[');
    seq(out, items, |o, (n, v)| pair(o, n, v));
    out.push(']');
}

/// `"…"` with every character that could end a script or a string escaped.
pub(super) fn string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '<' | '>' | '&' | '\0'..='\u{1f}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub(super) fn value(out: &mut String, v: &Value) {
    match v {
        Value::Number(n) => tagged(out, "number", n),
        Value::Text(t) => tagged(out, "text", t),
        Value::Truth(b) => tagged(out, "truth", if *b { "yes" } else { "no" }),
        Value::Nothing(t) => tagged(out, "nothing", t),
        Value::List(items) => {
            out.push_str("{\"list\":[");
            seq(out, items, value);
            out.push_str("]}");
        }
        Value::Record { name, fields } => {
            out.push_str("{\"record\":");
            string(out, name);
            out.push_str(",\"fields\":{");
            seq(out, fields, |o, (n, v)| {
                string(o, n);
                o.push(':');
                value(o, v);
            });
            out.push_str("}}");
        }
    }
}

fn tagged(out: &mut String, tag: &str, s: &str) {
    out.push_str("{\"");
    out.push_str(tag);
    out.push_str("\":");
    string(out, s);
    out.push('}');
}

pub(super) fn loc(out: &mut String, l: &Loc) {
    out.push_str(match l.root {
        Root::Frame(_) => "[[\"f\",",
        Root::Table(_) => "[[\"t\",",
    });
    let (Root::Frame(i) | Root::Table(i)) = l.root;
    num(out, i);
    out.push_str("],");
    string(out, &l.name);
    out.push_str(",[");
    seq(out, &l.path, |o, s| match s {
        Seg::Item(i) => {
            o.push_str("[\"i\",");
            num(o, i);
            o.push(']');
        }
        Seg::Field(f) => {
            o.push_str("[\"f\",");
            string(o, f);
            o.push(']');
        }
    });
    out.push_str("]]");
}

pub(super) fn cursor(out: &mut String, c: &Cursor) {
    out.push('[');
    num(out, c.line);
    out.push(',');
    string(out, &c.feature);
    out.push(',');
    num(out, u8::from(c.end));
    out.push(']');
}

pub(super) fn frame(out: &mut String, f: &Frame) {
    out.push_str("{\"f\":");
    string(out, &f.feature);
    out.push_str(",\"c\":");
    match f.call_line {
        Some(n) => num(out, n),
        None => out.push_str("null"),
    }
    out.push_str(",\"v\":");
    pairs(out, &f.vars);
    out.push('}');
}

pub(super) fn cond(out: &mut String, c: &Cond) {
    out.push('[');
    num(out, c.line);
    out.push(',');
    string(out, &c.text);
    out.push(',');
    pairs(out, &c.values);
    out.push(',');
    num(out, u8::from(c.result));
    out.push(']');
}

pub(super) fn out_line(out: &mut String, o: &OutLine) {
    out.push('[');
    string(out, &o.text);
    out.push(',');
    num(out, u8::from(o.answer));
    out.push(']');
}

pub(super) fn failure(out: &mut String, f: &Failure) {
    out.push('[');
    num(out, f.failure);
    out.push(',');
    string(out, &f.message);
    out.push(']');
}

impl Model {
    /// The whole model as one JSON object. Marks are written in the model's own order.
    pub fn dump(&self) -> String {
        let mut o = String::from("{\"cursor\":");
        cursor(&mut o, &self.cursor);
        o.push_str(",\"frames\":[");
        seq(&mut o, &self.frames, frame);
        o.push_str("],\"tables\":");
        pairs(&mut o, &self.tables);
        o.push_str(",\"marks\":[");
        seq(&mut o, &self.marks, |o, m| {
            o.push('[');
            num(o, m.frame);
            o.push(',');
            loc(o, &m.at);
            o.push(',');
            num(o, m.item);
            o.push(']');
        });
        o.push_str("],\"cond\":");
        match &self.condition {
            Some(c) => cond(&mut o, c),
            None => o.push_str("null"),
        }
        o.push_str(",\"out\":[");
        seq(&mut o, &self.output, out_line);
        o.push_str("],\"fail\":");
        match &self.fail {
            Some(f) => failure(&mut o, f),
            None => o.push_str("null"),
        }
        o.push('}');
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::event::decode_value;
    use crate::trace::json::{Json, parse};

    fn s(text: &str) -> String {
        let mut o = String::new();
        string(&mut o, text);
        o
    }

    fn v(x: &Value) -> String {
        let mut o = String::new();
        value(&mut o, x);
        o
    }

    #[test]
    fn string_escapes_markup_and_controls() {
        assert_eq!(
            s("</script><!-- a&b \"q\" \\ \u{1}"),
            r#""\u003c/script\u003e\u003c!-- a\u0026b \"q\" \\ \u0001""#
        );
        assert_eq!(
            s("\n\r\t\u{8}\u{c}\u{1f}é😀"),
            "\"\\n\\r\\t\\b\\f\\u001fé😀\""
        );
    }

    fn hostile() -> Vec<String> {
        let all: String = (0u8..=127).map(char::from).collect();
        vec![
            all,
            "</script>".into(),
            "<!--".into(),
            "]]>".into(),
            "&amp;<>".into(),
        ]
    }

    #[test]
    fn no_output_ever_contains_a_raw_angle_bracket() {
        let ok = |t: &str| !t.contains(['<', '>', '&']);
        for h in hostile() {
            assert!(ok(&s(&h)), "string {h:?}");
            let rec = Value::Record {
                name: h.clone(),
                fields: vec![
                    (h.clone(), Value::Text(h.clone())),
                    ("x".into(), Value::Nothing(h.clone())),
                    ("l".into(), Value::List(vec![Value::Number(h.clone())])),
                ],
            };
            assert!(ok(&v(&rec)), "value {h:?}");
            let mut o = String::new();
            loc(
                &mut o,
                &Loc {
                    root: Root::Table(1),
                    name: h.clone(),
                    path: vec![Seg::Field(h.clone()), Seg::Item(2)],
                },
            );
            frame(
                &mut o,
                &Frame {
                    feature: h.clone(),
                    call_line: None,
                    vars: vec![(h.clone(), rec.clone())],
                },
            );
            cursor(
                &mut o,
                &Cursor {
                    line: 1,
                    feature: h.clone(),
                    end: true,
                },
            );
            cond(
                &mut o,
                &Cond {
                    line: 2,
                    text: h.clone(),
                    values: vec![(h.clone(), rec)],
                    result: false,
                },
            );
            out_line(
                &mut o,
                &OutLine {
                    text: h.clone(),
                    answer: true,
                },
            );
            failure(
                &mut o,
                &Failure {
                    failure: 1,
                    message: h.clone(),
                },
            );
            assert!(ok(&o), "writers {h:?}");
            let mut m = Model::new(1, std::slice::from_ref(&h));
            m.cursor.feature = h.clone();
            m.frames[0].feature = h.clone();
            m.frames[0]
                .vars
                .push((h.clone(), Value::Nothing(h.clone())));
            m.set_mark(
                0,
                &Loc {
                    root: Root::Frame(0),
                    name: h.clone(),
                    path: vec![Seg::Field(h.clone()), Seg::Item(1)],
                },
                Some(1),
            )
            .unwrap();
            m.condition = Some(Cond {
                line: 1,
                text: h.clone(),
                values: vec![(h.clone(), Value::Text(h.clone()))],
                result: true,
            });
            m.output.push(OutLine {
                text: h.clone(),
                answer: false,
            });
            m.fail = Some(Failure {
                failure: 1,
                message: h.clone(),
            });
            let d = m.dump();
            assert!(ok(&d), "dump {h:?}");
            let Ok(Json::Object(top)) = parse(&d) else {
                panic!("dump parses {h:?}");
            };
            let get = |key: &str| top.iter().find(|(k, _)| k == key).unwrap().1.clone();
            let at = |j: Json, i: usize| match j {
                Json::Array(a) => a[i].clone(),
                other => panic!("not an array: {other:?}"),
            };
            let want = Json::Str(h.clone());
            assert_eq!(at(at(get("tables"), 0), 0), want);
            assert_eq!(at(at(get("out"), 0), 0), want);
            assert_eq!(at(get("fail"), 1), want);
        }
    }
    #[test]
    fn values_round_trip_through_the_trace_decoder() {
        let forms = vec![
            Value::Number("-3".into()),
            Value::Text("</script> & \"q\" \\ \u{1} é😀".into()),
            Value::Truth(true),
            Value::Truth(false),
            Value::Nothing("T<&>".into()),
            Value::List(vec![]),
            Value::List(vec![Value::Number("1".into()), Value::Text("a".into())]),
            Value::Record {
                name: "R<".into(),
                fields: vec![
                    ("a>".into(), Value::Text("&".into())),
                    ("b".into(), Value::List(vec![Value::Truth(true)])),
                ],
            },
        ];
        for f in forms {
            let json: Json = parse(&v(&f)).expect("parses");
            assert_eq!(decode_value(&json).expect("decodes"), f);
        }
        assert_eq!(v(&Value::Number("3".into())), r#"{"number":"3"}"#);
        assert_eq!(v(&Value::Truth(true)), r#"{"truth":"yes"}"#);
        assert_eq!(v(&Value::Nothing("T".into())), r#"{"nothing":"T"}"#);
    }

    #[test]
    fn small_writers_have_the_brief_shapes() {
        let mut o = String::new();
        loc(
            &mut o,
            &Loc {
                root: Root::Frame(1),
                name: "name".into(),
                path: vec![Seg::Item(2), Seg::Field("amount".into())],
            },
        );
        assert_eq!(o, r#"[["f",1],"name",[["i",2],["f","amount"]]]"#);
        let mut o = String::new();
        loc(
            &mut o,
            &Loc {
                root: Root::Table(0),
                name: "t".into(),
                path: vec![],
            },
        );
        assert_eq!(o, r#"[["t",0],"t",[]]"#);
        let mut o = String::new();
        frame(
            &mut o,
            &Frame {
                feature: "gcd".into(),
                call_line: Some(8),
                vars: vec![("a".into(), Value::Number("1".into()))],
            },
        );
        assert_eq!(o, r#"{"f":"gcd","c":8,"v":[["a",{"number":"1"}]]}"#);
        let mut o = String::new();
        cond(
            &mut o,
            &Cond {
                line: 4,
                text: "a > 1".into(),
                values: vec![("a".into(), Value::Number("2".into()))],
                result: true,
            },
        );
        assert_eq!(o, r#"[4,"a \u003e 1",[["a",{"number":"2"}]],1]"#);
        let mut o = String::new();
        cursor(
            &mut o,
            &Cursor {
                line: 3,
                feature: "start".into(),
                end: false,
            },
        );
        out_line(
            &mut o,
            &OutLine {
                text: "hi".into(),
                answer: true,
            },
        );
        failure(
            &mut o,
            &Failure {
                failure: 2,
                message: "bad".into(),
            },
        );
        assert_eq!(o, r#"[3,"start",0]["hi",1][2,"bad"]"#);
    }

    #[test]
    fn dump_of_a_new_model_is_exact() {
        let m = Model::new(1, &["items".to_string()]);
        assert_eq!(
            m.dump(),
            r#"{"cursor":[1,"start",0],"frames":[{"f":"start","c":null,"v":[]}],"tables":[["items",{"list":[]}]],"marks":[],"cond":null,"out":[],"fail":null}"#
        );
    }

    #[test]
    fn dump_writes_marks_in_the_models_order() {
        let at = |path: Vec<Seg>| Loc {
            root: Root::Frame(0),
            name: "a".into(),
            path,
        };
        let marks = [
            (vec![], 1),
            (vec![Seg::Item(9)], 2),
            (vec![Seg::Item(10)], 3),
        ];
        let build = |order: [usize; 3]| {
            let mut m = Model::new(1, &[]);
            for i in order {
                m.set_mark(0, &at(marks[i].0.clone()), Some(marks[i].1))
                    .unwrap();
            }
            m.dump()
        };
        let d = build([2, 0, 1]);
        assert_eq!(d, build([0, 1, 2]));
        // Model order (shorter path, then 9 before 10), not the order of the written text.
        assert!(d.contains(
            r#""marks":[[0,[["f",0],"a",[]],1],[0,[["f",0],"a",[["i",9]]],2],[0,[["f",0],"a",[["i",10]]],3]]"#
        ));
    }
}
