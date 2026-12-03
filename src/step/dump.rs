//! A readable text dump of a timeline: one block per step, one line per change, old and new.

use super::Timeline;
use super::json;
use super::model::{Change, Cond, Cursor, Frame, Loc, Root, Seg, Value};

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
    let steps = at.path.iter().rev().map(|s| match s {
        Seg::Item(n) => format!("item {n} of "),
        Seg::Field(f) => format!("{f} of "),
    });
    format!("{}{tag}{i}.{}", steps.collect::<String>(), at.name)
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
            let head = format!("step {} depth {} line {}", i + 1, s.depth, s.line);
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
    use crate::step::{Change, Failure, Step};

    fn dump(caption: &str, changes: Vec<Change>) -> String {
        let step = Step {
            caption: caption.into(),
            line: 3,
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
}
