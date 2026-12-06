//! Compares the encoder's words with an objdump listing of the same bytes.

use gloss::target::arm64::encode::{DataRef, Encoded, RefKind, encode};
use gloss::target::arm64::inst::{A, text};

/// One disassembled instruction.
#[derive(Debug, PartialEq)]
pub struct Line {
    pub addr: usize,
    pub word: u32,
    pub text: String,
}

/// Reads `objdump -D` output: `   0:\td2800000 \tmov\tx0, #0x0`.
pub fn parse(dis: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for ln in dis.lines() {
        let parts: Vec<&str> = ln.split('\t').collect();
        let Some(head) = parts[0].trim().strip_suffix(':') else {
            continue;
        };
        let (Ok(addr), Some(hex), Some(t)) = (
            usize::from_str_radix(head, 16),
            parts.get(1),
            parts.get(2..),
        ) else {
            continue;
        };
        let Ok(word) = u32::from_str_radix(hex.trim(), 16) else {
            continue;
        };
        out.push(Line {
            addr,
            word,
            text: t.join(" "),
        });
    }
    out
}

/// The label a branch names, if `a` is one.
fn target(a: &A) -> Option<&str> {
    match a {
        A::B(l) | A::Bl(l) | A::Bcc(_, l) | A::Cbz(_, l) | A::Cbnz(_, l) => Some(l),
        _ => None,
    }
}

/// Mnemonic, then the operands without spaces. `cs`/`cc` and `hs`/`lo` are the same
/// condition and binutils versions differ in which they print, so both become `cs`/`cc`.
fn squash(t: &str) -> String {
    let t = t.trim();
    let (m, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
    let m = m.replace("b.hs", "b.cs").replace("b.lo", "b.cc");
    let mut rest = rest.replace(' ', "");
    if m == "cset" {
        rest = rest.replace(",hs", ",cs").replace(",lo", ",cc");
    }
    format!("{m} {rest}").trim().to_string()
}

/// The last operand of `t` replaced by `to`.
fn with_last(t: &str, to: &str) -> String {
    let t = t.trim();
    match t.rfind(' ') {
        Some(i) => format!("{} {to}", &t[..i]),
        None => t.to_string(),
    }
}

/// objdump's text without its `//` comment; a branch target or `adrp` page becomes the
/// distance from the instruction (the page of the instruction, for `adrp`).
fn norm_objdump(t: &str, a: &A, addr: usize) -> String {
    let t = t.split("//").next().unwrap_or("").trim();
    let last = t.rsplit([',', ' ']).next().unwrap_or("");
    let abs = last
        .strip_prefix("0x")
        .and_then(|h| usize::from_str_radix(h, 16).ok());
    let t = match (a, abs) {
        (A::Adrp(..), Some(p)) => with_last(t, &(p as i64 - (addr & !0xfff) as i64).to_string()),
        _ if target(a).is_some() => match abs {
            Some(p) => with_last(t, &(p as i64 - addr as i64).to_string()),
            None => t.to_string(),
        },
        _ => t.to_string(),
    };
    squash(&t)
}

/// Our text in the same form. A label shows its distance from the instruction, `adrp` a
/// page distance of 0 and `add :lo12:` the immediate 0 (the placeholders of a data reference).
fn norm_ours(a: &A, enc: &Encoded, addr: usize) -> String {
    let t = text(a);
    let t = match (a, target(a).and_then(|l| enc.labels.get(l))) {
        (_, Some(&at)) => with_last(&t, &(at as i64 - addr as i64).to_string()),
        (A::Adrp(..), _) => with_last(&t, "0"),
        (A::AddLo(..), _) => with_last(&t, "#0x0"),
        _ => t,
    };
    squash(&t)
}

/// Checks each instruction of `xs` (labels and comments make no words) against `dis`.
/// Returns how many there were and what differed.
pub fn compare(xs: &[A], dis: &str) -> (usize, Vec<String>) {
    let enc = encode(xs).expect("the sweep encodes");
    let lines = parse(dis);
    let real: Vec<&A> = xs
        .iter()
        .filter(|x| !matches!(x, A::Label(_) | A::Comment(_)))
        .collect();
    let mut bad = Vec::new();
    if lines.len() != real.len() || real.len() != enc.words.len() {
        bad.push(format!(
            "{} instructions, {} words, objdump has {}",
            real.len(),
            enc.words.len(),
            lines.len()
        ));
    }
    for (i, (a, l)) in real.iter().zip(&lines).enumerate() {
        let at = i * 4;
        let (want, got) = (norm_ours(a, &enc, at), norm_objdump(&l.text, a, l.addr));
        if l.addr != at || Some(&l.word) != enc.words.get(i) {
            bad.push(format!(
                "{} at {at}: objdump has {:08x} at {}",
                text(a),
                l.word,
                l.addr
            ));
        }
        if want != got {
            bad.push(format!(
                "{} at {at}: objdump says {got:?}, expected {want:?}",
                text(a)
            ));
        }
    }
    bad.extend(ref_problems(&real, &enc));
    (real.len(), bad)
}

/// Each `adrp` has a `Page21` reference and each `add :lo12:` a `Lo12` one, at its own word.
fn ref_problems(real: &[&A], enc: &Encoded) -> Vec<String> {
    let want: Vec<DataRef> = real
        .iter()
        .enumerate()
        .filter_map(|(i, a)| match a {
            A::Adrp(_, s) => Some((i, RefKind::Page21, s)),
            A::AddLo(_, _, s) => Some((i, RefKind::Lo12, s)),
            _ => None,
        })
        .map(|(i, kind, s)| DataRef {
            at: i * 4,
            kind,
            sym: s.clone(),
        })
        .collect();
    if want == enc.refs {
        vec![]
    } else {
        vec![format!("data references {:?}, expected {want:?}", enc.refs)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gloss::target::arm64::inst::R;

    const MOV: &str = "   0:\td2800020 \tmov\tx0, #0x1\n";

    #[test]
    fn a_listing_that_agrees_has_no_mismatches() {
        assert_eq!(compare(&[A::MovZ(R::X(0), 1, 0)], MOV), (1, vec![]),);
    }

    #[test]
    fn a_deliberately_wrong_listing_is_reported() {
        let xs = [A::MovZ(R::X(0), 1, 0)];
        assert_eq!(compare(&xs, &MOV.replace("#0x1", "#0x2")).1.len(), 1);
        assert_eq!(
            compare(&xs, &MOV.replace("d2800020", "d2800040")).1.len(),
            1
        );
        assert!(
            !compare(&[A::Ret, A::Ret], "   0:\td65f03c0 \tret\n")
                .1
                .is_empty()
        );
    }
}
