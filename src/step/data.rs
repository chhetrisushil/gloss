//! The page's data: the whole timeline as one compact JSON object, safe inside a `<script>`
//! element. Every piece of text goes through `json::string`, so no `<`, `>` or `&` is raw.

use super::json::{cond, cursor, failure, frame, loc, out_line, string, value};
use super::{Change, Timeline};
use std::fmt::Write;

fn opt<T>(out: &mut String, v: &Option<T>, one: impl FnOnce(&mut String, &T)) {
    match v {
        Some(v) => one(out, v),
        None => out.push_str("null"),
    }
}

fn item(out: &mut String, n: usize) {
    let _ = write!(out, "{n}");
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
            item(out, *frame);
            out.push(',');
            item(out, *index);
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
            item(out, *frame);
            out.push(',');
            loc(out, at);
            out.push(',');
            opt(out, old, |o, n| item(o, *n));
            out.push(',');
            opt(out, new, |o, n| item(o, *n));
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
    pub fn data_json(&self, title: &str) -> String {
        let mut o = String::from("{\"title\":");
        string(&mut o, title);
        o.push_str(",\"source\":[");
        for (i, line) in self.source.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            string(&mut o, line);
        }
        o.push_str("],\"features\":[");
        for (i, f) in self.features.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            o.push_str("{\"name\":");
            string(&mut o, &f.name);
            let _ = write!(o, ",\"line\":{}}}", f.line);
        }
        o.push_str("],\"tables\":[");
        for (i, t) in self.tables.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            string(&mut o, t);
        }
        o.push_str("],\"steps\":[");
        for (i, s) in self.steps.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            o.push_str("{\"c\":");
            string(&mut o, &s.caption);
            let _ = write!(o, ",\"l\":{},\"d\":{},\"ch\":[", s.line, s.depth);
            for (j, c) in s.changes.iter().enumerate() {
                if j > 0 {
                    o.push(',');
                }
                change(&mut o, c);
            }
            o.push_str("]}");
        }
        o.push_str("]}");
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let data = timeline(ASK, ASK_TRACE).data_json("t.gloss");
        let want = r#"{"title":"t.gloss","source":["feature start","  ask \"Name?\" into who","  set who to \"Ann\""],"features":[{"name":"start","line":1}],"tables":[],"steps":[{"c":"Name?","l":2,"d":0,"ch":[["line",[1,"start",0],[2,"start",0]],["out",["Name?",0]]]},{"c":"line 2: the answer \"Bo\" goes into who","l":2,"d":0,"ch":[["line",[2,"start",0],[2,"start",0]],["set",[["f",0],"who",[]],null,{"text":"Bo"}],["out",["Bo",1]]]}]}"#;
        assert_eq!(data, want);
    }
}
