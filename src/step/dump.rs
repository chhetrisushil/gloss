//! A readable text dump of a timeline: one block per step, one line per change, old and new.

use super::Timeline;
use super::json;
use super::model::{Change, Cond, Cursor, Frame, Loc, Root, Value, written};

fn val(v: &Value) -> String {
    let mut o = String::new();
    json::value(&mut o, v);
    o
}

fn opt<T>(v: Option<T>, one: impl Fn(T) -> String) -> String {
    v.map_or_else(|| "none".to_string(), one)
}

/// Every text in the dump (caption, message, condition, output) is JSON-quoted and escaped: one
/// line each, and the quotes keep ` -> ` inside a value apart from the arrows between old and new.
fn quoted(s: &str) -> String {
    let mut o = String::new();
    json::string(&mut o, s);
    o
}

/// `f0.price`, `t1.xs`, `amount of item 2 of f0.expenses`.
fn path(at: &Loc) -> String {
    let (tag, i) = match at.root {
        Root::Frame(i) => ('f', i),
        Root::Table(i) => ('t', i),
    };
    // The path as the model writes it, with the root's tag in front of the name.
    let tagged = Loc {
        root: at.root.clone(),
        name: format!("{tag}{i}.{}", at.name),
        path: at.path.clone(),
    };
    written(&tagged, tagged.path.len())
}

fn cursor(c: &Cursor) -> String {
    let end = if c.end { " end" } else { "" };
    format!("{} {}{end}", c.line, c.feature)
}

fn named(vars: &[(String, Value)]) -> String {
    let each = vars.iter().map(|(n, v)| format!(" {n}={}", val(v)));
    each.collect()
}

fn frame(f: &Frame) -> String {
    let call = f.call_line.map_or(String::new(), |l| format!(" call {l}"));
    format!("{}{call}{}", f.feature, named(&f.vars))
}

fn cond(c: &Cond) -> String {
    let result = if c.result { "yes" } else { "no" };
    let text = quoted(&c.text);
    format!("line {}: {text}{} = {result}", c.line, named(&c.values))
}

fn change(c: &Change) -> String {
    match c {
        Change::Line { old, new } => format!("cursor {} -> {}", cursor(old), cursor(new)),
        Change::Push(f) => format!("push {}", frame(f)),
        Change::Pop(f) => format!("pop {}", frame(f)),
        Change::Set { at, old, new } => {
            let old = opt(old.as_ref(), val);
            format!("set {}: {old} -> {}", path(at), val(new))
        }
        Change::Forget {
            frame,
            index,
            name,
            old,
        } => {
            format!(
                "forget f{frame}.{name} at {}: {} -> none",
                index + 1,
                val(old)
            )
        }
        Change::Marker {
            frame,
            at,
            old,
            new,
        } => {
            let by = match at.root {
                Root::Frame(_) => String::new(),
                Root::Table(_) => format!(" in f{frame}"),
            };
            let n = |m: &Option<usize>| opt(*m, |i| i.to_string());
            format!("marker {}{by}: {} -> {}", path(at), n(old), n(new))
        }
        Change::Condition { old, new } => {
            format!("condition {} -> {}", opt(old.as_ref(), cond), cond(new))
        }
        Change::Output(o) => {
            let text = quoted(&o.text);
            format!("{} {text}", if o.answer { "answer" } else { "output" })
        }
        Change::Fail(f) => format!("fail {}: {}", f.failure, quoted(&f.message)),
    }
}

impl Timeline {
    /// `steps N`, then each step as a line of its own and one indented line per change.
    pub fn steps_dump(&self) -> String {
        let mut out = format!("steps {}\n", self.steps.len());
        for (i, s) in self.steps.iter().enumerate() {
            let file = match s.unit {
                0 => String::new(),
                u => format!("{} ", self.used[u - 1].0),
            };
            let head = format!("step {} depth {} {file}line {}", i + 1, s.depth, s.line);
            out.push_str(&format!("{head}: {}\n", quoted(&s.caption)));
            for c in &s.changes {
                out.push_str(&format!("  {}\n", change(c)));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step::{Change, Failure, OutLine, Seg, Step};

    fn dump(caption: &str, changes: Vec<Change>) -> String {
        let step = Step {
            caption: caption.into(),
            line: 3,
            unit: 0,
            depth: 1,
            changes,
        };
        let steps = vec![step];
        let (features, tables, source) = (vec![], vec![], vec![]);
        Timeline {
            steps,
            features,
            tables,
            source,
            used: vec![],
        }
        .steps_dump()
    }

    #[test]
    fn an_empty_timeline_and_a_bare_step() {
        let none = (vec![], vec![], vec![]);
        let t = Timeline {
            steps: vec![],
            features: none.0,
            tables: none.1,
            source: none.2,
            used: vec![],
        };
        assert_eq!(t.steps_dump(), "steps 0\n");
        assert_eq!(
            dump("cap", vec![]),
            "steps 1\nstep 1 depth 1 line 3: \"cap\"\n"
        );
    }

    #[test]
    fn a_backslash_n_and_a_newline_dump_differently() {
        let head = "steps 1\nstep 1 depth 1 line 3: ";
        assert_eq!(dump("a\\nb", vec![]), format!("{head}\"a\\\\nb\"\n"));
        assert_eq!(dump("a\nb", vec![]), format!("{head}\"a\\nb\"\n"));
        let fail = Change::Fail(Failure {
            failure: 4,
            message: "x\\ny\nz".into(),
        });
        let got = dump("c", vec![fail]);
        assert!(got.ends_with("  fail 4: \"x\\\\ny\\nz\"\n"), "{got}");
    }

    fn n(x: &str) -> Value {
        Value::Number(x.to_string())
    }

    fn at(root: Root, name: &str, path: &[Seg]) -> Loc {
        let path = path.to_vec();
        Loc {
            root,
            name: name.into(),
            path,
        }
    }

    fn cur(line: u32, end: bool) -> Cursor {
        let feature = "gcd".to_string();
        Cursor { line, feature, end }
    }

    fn cond_of(text: &str, values: Vec<(String, Value)>, result: bool) -> Cond {
        let text = text.to_string();
        Cond {
            line: 5,
            text,
            values,
            result,
        }
    }

    fn out(text: &str, answer: bool) -> Change {
        let text = text.to_string();
        Change::Output(OutLine { text, answer })
    }

    fn frame_of(feature: &str, call_line: Option<u32>, vars: Vec<(String, Value)>) -> Frame {
        let feature = feature.to_string();
        Frame {
            feature,
            call_line,
            vars,
        }
    }

    fn set(at: Loc, old: Option<Value>, new: Value) -> Change {
        Change::Set { at, old, new }
    }

    #[test]
    fn every_change_has_its_exact_form() {
        let b0 = || vec![("b".to_string(), n("0"))];
        let gcd = frame_of("gcd", Some(8), vec![("a".to_string(), n("48"))]);
        let field = [Seg::Item(2), Seg::Field("amount".into())];
        let deep = at(Root::Frame(0), "expenses", &field);
        let changes = vec![
            Change::Line {
                old: cur(2, true),
                new: cur(3, false),
            },
            Change::Line {
                old: cur(3, false),
                new: cur(4, true),
            },
            Change::Push(gcd.clone()),
            Change::Push(frame_of("start", None, vec![])),
            Change::Pop(gcd),
            Change::Pop(frame_of("start", None, vec![])),
            set(at(Root::Frame(0), "price", &[]), None, n("150")),
            set(deep.clone(), Some(n("1")), n("2")),
            set(
                at(Root::Frame(1), "x", &[Seg::Item(1)]),
                Some(n("1")),
                n("2"),
            ),
            set(at(Root::Table(0), "xs", &field), None, n("3")),
            Change::Forget {
                frame: 2,
                index: 1,
                name: "price".into(),
                old: n("150"),
            },
            Change::Marker {
                frame: 0,
                at: deep,
                old: None,
                new: Some(1),
            },
            Change::Marker {
                frame: 2,
                at: at(Root::Table(1), "xs", &[]),
                old: Some(3),
                new: None,
            },
            Change::Condition {
                old: None,
                new: cond_of("b is 0", b0(), false),
            },
            Change::Condition {
                old: Some(cond_of("b is 0", b0(), false)),
                new: cond_of("b is 0 b=1\n", b0(), true),
            },
            Change::Condition {
                old: None,
                new: cond_of("ok", vec![], true),
            },
            out("a\"b\n", false),
            out("Bo", true),
            Change::Fail(Failure {
                failure: 4,
                message: "bad\nthing".into(),
            }),
        ];
        let want = r#"steps 1
step 1 depth 1 line 3: "cap"
  cursor 2 gcd end -> 3 gcd
  cursor 3 gcd -> 4 gcd end
  push gcd call 8 a={"number":"48"}
  push start
  pop gcd call 8 a={"number":"48"}
  pop start
  set f0.price: none -> {"number":"150"}
  set amount of item 2 of f0.expenses: {"number":"1"} -> {"number":"2"}
  set item 1 of f1.x: {"number":"1"} -> {"number":"2"}
  set amount of item 2 of t0.xs: none -> {"number":"3"}
  forget f2.price at 2: {"number":"150"} -> none
  marker amount of item 2 of f0.expenses: none -> 1
  marker t1.xs in f2: 3 -> none
  condition none -> line 5: "b is 0" b={"number":"0"} = no
  condition line 5: "b is 0" b={"number":"0"} = no -> line 5: "b is 0 b=1\n" b={"number":"0"} = yes
  condition none -> line 5: "ok" = yes
  output "a\"b\n"
  answer "Bo"
  fail 4: "bad\nthing"
"#;
        assert_eq!(dump("cap", changes), want);
    }

    #[test]
    fn an_arrow_inside_a_value_does_not_split_the_line() {
        let text = |t: &str| Value::Text(t.to_string());
        let change = set(
            at(Root::Frame(0), "s", &[]),
            Some(text("a -> b")),
            text("c"),
        );
        let got = dump("cap", vec![change]);
        let line = got.lines().last().unwrap();
        // JSON escapes `>`, so ` -> ` appears once, between old and new.
        assert_eq!(line.split(" -> ").count(), 2, "{line}");
        assert!(line.starts_with("  set f0.s: {\"text\":\"a -"), "{line}");
    }
}
