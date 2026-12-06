//! The page's data: the whole timeline as one compact JSON object, safe inside a `<script>`
//! element. Every piece of text goes through `json::string`, so no `<`, `>` or `&` is raw.

use super::json::{cond, cursor, failure, frame, loc, num, out_line, seq, string, value};
use super::{Change, Timeline};
use std::fmt::Write;

fn opt<T>(out: &mut String, v: &Option<T>, one: impl FnOnce(&mut String, &T)) {
    match v {
        Some(v) => one(out, v),
        None => out.push_str("null"),
    }
}

/// Writes one change as `[tag, …]`. Task 16's JS mirrors these shapes, in this field order:
/// - `["line",CURSOR,CURSOR]` (old, new)
/// - `["push",FRAME]`, `["pop",FRAME]`
/// - `["set",LOC,VALUE|null,VALUE]` (at, old, new)
/// - `["forget",FRAMEINDEX,INDEX,"name",VALUE]` (frame, variable index 0-based, name, old value)
/// - `["mark",FRAMEINDEX,LOC,ITEM|null,ITEM|null]` (frame, at, old item, new item; items 1-based)
/// - `["cond",COND|null,COND]` (old, new)
/// - `["out",OUT]`
/// - `["fail",FAILURE]` (`[failure,"message"]`)
///
/// `FRAMEINDEX`, `INDEX` and `ITEM` are plain JSON integers.
fn change(out: &mut String, c: &Change) {
    match c {
        Change::Line { old, new } => {
            out.push_str("[\"line\",");
            cursor(out, old);
            out.push(',');
            cursor(out, new);
        }
        Change::Push(f) => {
            out.push_str("[\"push\",");
            frame(out, f);
        }
        Change::Pop(f) => {
            out.push_str("[\"pop\",");
            frame(out, f);
        }
        Change::Set { at, old, new } => {
            out.push_str("[\"set\",");
            loc(out, at);
            out.push(',');
            opt(out, old, value);
            out.push(',');
            value(out, new);
        }
        Change::Forget {
            frame,
            index,
            name,
            old,
        } => {
            out.push_str("[\"forget\",");
            num(out, frame);
            out.push(',');
            num(out, index);
            out.push(',');
            string(out, name);
            out.push(',');
            value(out, old);
        }
        Change::Marker {
            frame,
            at,
            old,
            new,
        } => {
            out.push_str("[\"mark\",");
            num(out, frame);
            out.push(',');
            loc(out, at);
            out.push(',');
            opt(out, old, |o, n| num(o, n));
            out.push(',');
            opt(out, new, |o, n| num(o, n));
        }
        Change::Condition { old, new } => {
            out.push_str("[\"cond\",");
            opt(out, old, cond);
            out.push(',');
            cond(out, new);
        }
        Change::Output(o) => {
            out.push_str("[\"out\",");
            out_line(out, o);
        }
        Change::Fail(f) => {
            out.push_str("[\"fail\",");
            failure(out, f);
        }
    }
    out.push(']');
}

impl Timeline {
    /// The page's data, compact. The size grows with the steps and the changed spots, never
    /// with a snapshot of the model per step.
    pub fn data_json(&self) -> String {
        let mut o = String::from("{\"source\":[");
        seq(&mut o, &self.source, |o, line| string(o, line));
        o.push(']');
        if !self.used.is_empty() {
            o.push_str(",\"files\":[");
            seq(&mut o, &self.used, |o, (path, lines)| {
                o.push_str("{\"path\":");
                string(o, path);
                o.push_str(",\"source\":[");
                seq(o, lines, |o, line| string(o, line));
                o.push_str("]}");
            });
            o.push(']');
        }
        o.push_str(",\"features\":[");
        seq(&mut o, &self.features, |o, f| {
            o.push_str("{\"name\":");
            string(o, &f.name);
            let _ = write!(o, ",\"line\":{}", f.line);
            if f.unit > 0 {
                let _ = write!(o, ",\"unit\":{}", f.unit);
            }
            o.push('}');
        });
        o.push_str("],\"tables\":[");
        seq(&mut o, &self.tables, |o, t| string(o, t));
        o.push_str("],\"steps\":[");
        seq(&mut o, &self.steps, |o, s| {
            o.push_str("{\"c\":");
            string(o, &s.caption);
            let _ = write!(o, ",\"d\":{}", s.depth);
            if s.unit > 0 {
                let _ = write!(o, ",\"u\":{}", s.unit);
            }
            o.push_str(",\"ch\":[");
            seq(o, &s.changes, change);
            o.push_str("]}");
        });
        o.push_str("]}");
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step::{Cond, Cursor, Failure, Frame, Loc, OutLine, Root, Seg, Step, Value};
    use crate::trace::json::{Json, parse};

    fn timeline(program: &str, trace: &str) -> Timeline {
        let (diags, checked) = crate::check_program(program);
        checked
            .unwrap_or_else(|| panic!("does not check: {diags:?}"))
            .timeline(trace)
            .unwrap_or_else(|e| panic!("does not build: {e:?}"))
    }

    const ASK: &str = "feature start\n  ask \"Name?\" into who\n  set who to \"Ann\"\n";
    const ASK_TRACE: &str = concat!(
        r#"{"line":2,"event":"show","text":"Name?"}"#,
        "\n",
        r#"{"line":2,"event":"ask","name":"who","question":"Name?","answer":"Bo"}"#,
    );

    #[test]
    fn the_data_for_a_small_program_is_exact() {
        let data = timeline(ASK, ASK_TRACE).data_json();
        let want = r#"{"source":["feature start","  ask \"Name?\" into who","  set who to \"Ann\""],"features":[{"name":"start","line":1}],"tables":[],"steps":[{"c":"Name?","d":0,"ch":[["line",[1,"start",0],[2,"start",0]],["out",["Name?",0]]]},{"c":"line 2: the answer \"Bo\" goes into who","d":0,"ch":[["line",[2,"start",0],[2,"start",0]],["set",[["f",0],"who",[]],null,{"text":"Bo"}],["out",["Bo",1]]]}]}"#;
        assert_eq!(data, want);
    }

    fn n(x: &str) -> Value {
        Value::Number(x.into())
    }

    fn cur(line: u32) -> Cursor {
        Cursor {
            line,
            feature: "start".into(),
            end: false,
        }
    }

    fn at() -> Loc {
        Loc {
            root: Root::Table(1),
            name: "t".into(),
            path: vec![Seg::Item(2)],
        }
    }

    #[test]
    fn every_change_kind_has_its_tag() {
        let f = || Frame {
            feature: "g".into(),
            call_line: Some(4),
            vars: vec![("a".into(), n("1"))],
        };
        let c = || Cond {
            line: 3,
            text: "a is 1".into(),
            values: vec![],
            result: true,
        };
        let out = OutLine {
            text: "hi".into(),
            answer: false,
        };
        let fail = Failure {
            failure: 2,
            message: "bad".into(),
        };
        let cases = [
            (
                Change::Line {
                    old: cur(1),
                    new: cur(2),
                },
                r#"["line",[1,"start",0],[2,"start",0]]"#,
            ),
            (
                Change::Push(f()),
                r#"["push",{"f":"g","c":4,"v":[["a",{"number":"1"}]]}]"#,
            ),
            (
                Change::Pop(f()),
                r#"["pop",{"f":"g","c":4,"v":[["a",{"number":"1"}]]}]"#,
            ),
            (
                Change::Set {
                    at: at(),
                    old: None,
                    new: n("5"),
                },
                r#"["set",[["t",1],"t",[["i",2]]],null,{"number":"5"}]"#,
            ),
            (
                Change::Forget {
                    frame: 1,
                    index: 3,
                    name: "b".into(),
                    old: n("2"),
                },
                r#"["forget",1,3,"b",{"number":"2"}]"#,
            ),
            (
                Change::Marker {
                    frame: 0,
                    at: at(),
                    old: Some(1),
                    new: None,
                },
                r#"["mark",0,[["t",1],"t",[["i",2]]],1,null]"#,
            ),
            (
                Change::Condition {
                    old: None,
                    new: c(),
                },
                r#"["cond",null,[3,"a is 1",[],1]]"#,
            ),
            (Change::Output(out), r#"["out",["hi",0]]"#),
            (Change::Fail(fail), r#"["fail",[2,"bad"]]"#),
        ];
        for (c, want) in cases {
            let mut o = String::new();
            change(&mut o, &c);
            assert_eq!(o, want);
        }
    }

    /// The value at `path`: a key for an object, a number for an array index.
    fn dig<'a>(j: &'a Json, path: &[&str]) -> &'a Json {
        path.iter().fold(j, |j, k| match j {
            Json::Object(o) => &o.iter().find(|(x, _)| x == k).unwrap().1,
            Json::Array(a) => &a[k.parse::<usize>().unwrap()],
            other => panic!("cannot step into {other:?}"),
        })
    }

    fn text(s: &str) -> Json {
        Json::Str(s.into())
    }

    /// No raw markup anywhere, and the text parses back to the original.
    fn safe(data: &str) -> Json {
        assert!(!data.contains(['<', '>', '&']), "raw markup in {data}");
        parse(data).expect("the data parses")
    }

    #[test]
    fn hostile_text_never_leaves_a_raw_angle_bracket() {
        let hostile = "</script><b>x";
        // The show_markup case: the caption and the output both hold the text.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/step_cases");
        let read = |e: &str| std::fs::read_to_string(dir.join(format!("show_markup.{e}"))).unwrap();
        let t = timeline(&read("gloss"), &read("trace"));
        let j = safe(&t.data_json());
        // The data holds no title: the page's title goes through html_escape alone.
        assert!(matches!(&j, Json::Object(o) if o.iter().all(|(k, _)| k != "title")));
        assert_eq!(dig(&j, &["steps", "0", "c"]), &text(hostile));
        assert_eq!(
            dig(&j, &["steps", "0", "ch", "1", "1", "0"]),
            &text(hostile)
        );
        // A source line with a script end and a comment start in a text literal.
        let nasty = "</script><!-- & -->";
        let program = format!("feature start\n  show \"{nasty}\"\n");
        let trace = format!(r#"{{"line":2,"event":"show","text":"{nasty}"}}"#);
        let j = safe(&timeline(&program, &trace).data_json());
        assert_eq!(
            dig(&j, &["source", "1"]),
            &text(&format!("  show \"{nasty}\""))
        );
        // Feature and table names are identifiers, so the language allows no hostile one.
    }

    #[test]
    fn the_data_parses_for_every_step_case() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/step_cases");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "gloss") {
                let text = std::fs::read_to_string(&path).unwrap();
                let trace = std::fs::read_to_string(path.with_extension("trace")).unwrap();
                let t = timeline(&text, &trace);
                let j = safe(&t.data_json());
                let Json::Array(steps) = dig(&j, &["steps"]) else {
                    panic!("steps is not an array");
                };
                assert_eq!(steps.len(), t.steps.len(), "{path:?}");
                for (i, s) in t.steps.iter().enumerate() {
                    let at = |key: &str| dig(&j, &["steps", &i.to_string(), key]).clone();
                    assert_eq!(at("c"), self::text(&s.caption), "{path:?} step {i}");
                    let Json::Object(keys) = dig(&j, &["steps", &i.to_string()]) else {
                        panic!("a step is not an object");
                    };
                    let keys: Vec<&str> = keys.iter().map(|(k, _)| k.as_str()).collect();
                    assert_eq!(keys, ["c", "d", "ch"], "{path:?} step {i}");
                    assert_eq!(at("d"), Json::Int(s.depth as i64), "{path:?} step {i}");
                }
                seen += 1;
            }
        }
        assert!(seen >= 13, "only {seen} step cases");
    }

    #[test]
    fn two_tables_are_separated_by_a_comma() {
        let (features, source) = (vec![], vec![]);
        let tables = vec!["a".to_string(), "b".to_string()];
        let steps = vec![];
        let t = Timeline {
            steps,
            features,
            tables,
            source,
            used: vec![],
        };
        assert!(t.data_json().contains(r#""tables":["a","b"]"#));
    }

    fn growing() -> Timeline {
        let big = Value::List((0..2000).map(|i| n(&i.to_string())).collect());
        let step = |i: usize| Step {
            caption: "step".into(),
            line: 2,
            unit: 0,
            depth: 0,
            changes: vec![Change::Set {
                at: Loc {
                    root: Root::Frame(0),
                    name: "xs".into(),
                    path: if i == 0 {
                        vec![]
                    } else {
                        vec![Seg::Item(2000 + i)]
                    },
                },
                old: None,
                new: if i == 0 { big.clone() } else { n("7") },
            }],
        };
        Timeline {
            steps: (0..=100).map(step).collect(),
            features: vec![],
            tables: vec![],
            source: vec![],
            used: vec![],
        }
    }

    #[test]
    fn the_data_does_not_grow_with_value_size_per_step() {
        let t = growing();
        let mut list = String::new();
        let items = (0..2100).map(|i| n(&i.to_string())).collect();
        value(&mut list, &Value::List(items));
        let data = t.data_json();
        // The list once, plus a small record per step; a snapshot per step is about 50 times.
        assert!(
            data.len() < 2 * (list.len() + 100 * 100),
            "{} bytes for a {} byte list",
            data.len(),
            list.len()
        );
    }
}
