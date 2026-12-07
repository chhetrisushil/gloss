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
        // objdump prints the zero offset away: `ldr x16, [x16]`
        (A::LdrGot(..), _) => format!("{}]", t.rsplit_once(", ").map_or("", |p| p.0)),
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
            A::LdrGot(_, s) => Some((i, RefKind::Lo12Scaled8, s)),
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

/// A distinct number for every variant: the `match` has no wildcard, so adding a variant to
/// `A` fails to compile until it is listed here and in `VARIANTS`.
pub fn index(a: &A) -> usize {
    match a {
        A::MovZ(..) => 0,
        A::MovN(..) => 1,
        A::MovK(..) => 2,
        A::MovR(..) => 3,
        A::MovSp(..) => 4,
        A::AddI(..) => 5,
        A::SubI(..) => 6,
        A::AddsI(..) => 7,
        A::SubsI(..) => 8,
        A::Add(..) => 9,
        A::Sub(..) => 10,
        A::Adds(..) => 11,
        A::Subs(..) => 12,
        A::Neg(..) => 13,
        A::Negs(..) => 14,
        A::And(..) => 15,
        A::Orr(..) => 16,
        A::Eor(..) => 17,
        A::Mul(..) => 18,
        A::Smulh(..) => 19,
        A::Umulh(..) => 20,
        A::Sdiv(..) => 21,
        A::Udiv(..) => 22,
        A::Msub(..) => 23,
        A::Lsl(..) => 24,
        A::Lsr(..) => 25,
        A::Asr(..) => 26,
        A::Cmp(..) => 27,
        A::CmpI(..) => 28,
        A::Cset(..) => 29,
        A::Ldr(..) => 30,
        A::Str(..) => 31,
        A::Ldrb(..) => 32,
        A::Strb(..) => 33,
        A::StrPre(..) => 34,
        A::LdrPost(..) => 35,
        A::StpPre(..) => 36,
        A::LdpPost(..) => 37,
        A::Adrp(..) => 38,
        A::AddLo(..) => 39,
        A::B(..) => 40,
        A::Bl(..) => 41,
        A::Bcc(..) => 42,
        A::Cbz(..) => 43,
        A::Cbnz(..) => 44,
        A::Blr(..) => 45,
        A::Ret => 46,
        A::Svc => 47,
        A::Label(..) => 48,
        A::Comment(..) => 49,
        A::Sxtw(..) => 50,
        A::LdrW(..) => 51,
        A::Ldrh(..) => 52,
        A::StrW(..) => 53,
        A::LdrGot(..) => 54,
    }
}

/// How many variants `A` has.
pub const VARIANTS: usize = 55;

#[cfg(test)]
mod tests {
    use super::*;
    use gloss::target::arm64::inst::{Cc, R};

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

    #[test]
    fn conditions_comments_and_targets_are_normalised() {
        let xs = [A::Label("a".into()), A::Bcc(Cc::Hs, "a".into())];
        let ok = "   0:\t54000002 \tb.hs\t0x0\t// b.nlast\n";
        assert_eq!(compare(&xs, ok), (1, vec![]));
        assert_eq!(compare(&xs, &ok.replace("b.hs", "b.cs")), (1, vec![]));
        assert_eq!(compare(&xs, &ok.replace("0x0", "0x4")).1.len(), 1);
        assert_eq!(compare(&xs, &ok.replace("b.hs", "b.eq")).1.len(), 1);
    }

    #[test]
    fn a_data_reference_compares_as_a_zero_placeholder() {
        let xs = [A::Adrp(R::X(1), gloss::target::Sym::Text(3))];
        assert_eq!(
            compare(&xs, "   0:\t90000001 \tadrp\tx1, 0x0\n"),
            (1, vec![])
        );
        assert_eq!(
            compare(&xs, "   0:\t90000001 \tadrp\tx1, 0x1000\n").1.len(),
            1
        );
    }
}
