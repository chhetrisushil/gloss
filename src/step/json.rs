//! The step model as compact JSON, safe to embed in a `<script>` element: `<`, `>` and `&`
//! are always written as `<`, `>` and `&`.

use super::model::{Cond, Cursor, Failure, Frame, Loc, Model, OutLine, Root, Seg, Value};
use std::fmt::Write;

fn num(out: &mut String, n: impl std::fmt::Display) {
    let _ = write!(out, "{n}");
}

/// Writes `items` separated by commas, each through `one`.
fn seq<T>(out: &mut String, items: &[T], mut one: impl FnMut(&mut String, &T)) {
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

pub(crate) fn string(out: &mut String, s: &str) {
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

pub(crate) fn value(out: &mut String, v: &Value) {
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

pub(crate) fn loc(out: &mut String, l: &Loc) {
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

pub(crate) fn cursor(out: &mut String, c: &Cursor) {
    out.push('[');
    num(out, c.line);
    out.push(',');
    string(out, &c.feature);
    out.push(',');
    num(out, u8::from(c.end));
    out.push(']');
}

pub(crate) fn frame(out: &mut String, f: &Frame) {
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

pub(crate) fn cond(out: &mut String, c: &Cond) {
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

pub(crate) fn out_line(out: &mut String, o: &OutLine) {
    out.push('[');
    string(out, &o.text);
    out.push(',');
    num(out, u8::from(o.answer));
    out.push(']');
}

pub(crate) fn failure(out: &mut String, f: &Failure) {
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
