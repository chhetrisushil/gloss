//! Branch relaxation: a conditional branch reaches 1 MiB (a 19-bit word field), a `b` 128 MiB.
//! A conditional branch whose label lies farther away is replaced, before the code is listed
//! or encoded, by the opposite branch over a `b` to the label.

use std::collections::{HashMap, HashSet};

use super::inst::{A, Cc};

/// The words a conditional branch reaches, either way: its field is 19 bits.
const REACH: i64 = 1 << 18;

/// The condition that holds exactly when `c` does not.
fn opposite(c: Cc) -> Cc {
    match c {
        Cc::Eq => Cc::Ne,
        Cc::Ne => Cc::Eq,
        Cc::Hs => Cc::Lo,
        Cc::Lo => Cc::Hs,
        Cc::Mi => Cc::Pl,
        Cc::Pl => Cc::Mi,
        Cc::Vs => Cc::Vc,
        Cc::Vc => Cc::Vs,
        Cc::Hi => Cc::Ls,
        Cc::Ls => Cc::Hi,
        Cc::Ge => Cc::Lt,
        Cc::Lt => Cc::Ge,
        Cc::Gt => Cc::Le,
        Cc::Le => Cc::Gt,
    }
}

fn target(a: &A) -> Option<&str> {
    match a {
        A::Bcc(_, t) | A::Cbz(_, t) | A::Cbnz(_, t) => Some(t),
        _ => None,
    }
}

/// The routine `name`'s code with every conditional branch that cannot reach its label
/// relaxed. Making one branch two words can push another out of reach, so this repeats until
/// no branch is newly out of reach; a relaxed branch never shrinks, so it ends. Every label a
/// conditional branch names is in its own routine, so the distances need no other code.
pub(super) fn relax(name: &str, code: Vec<A>) -> Vec<A> {
    let mut far: HashSet<usize> = HashSet::new();
    loop {
        // The word of every item, and of every label, with the relaxed branches at two words.
        let mut at = Vec::with_capacity(code.len());
        let mut labels: HashMap<&str, i64> = HashMap::new();
        let mut word = 0i64;
        for (i, a) in code.iter().enumerate() {
            at.push(word);
            match a {
                A::Label(l) => {
                    labels.insert(l, word);
                }
                A::Comment(_) => {}
                _ => word += if far.contains(&i) { 2 } else { 1 },
            }
        }
        let grown: Vec<usize> = code
            .iter()
            .enumerate()
            .filter(|(i, _)| !far.contains(i))
            .filter_map(|(i, a)| {
                let to = labels.get(target(a)?)?;
                (!(-REACH..REACH).contains(&(to - at[i]))).then_some(i)
            })
            .collect();
        if grown.is_empty() {
            break;
        }
        far.extend(grown);
    }
    let mut out = Vec::with_capacity(code.len() + far.len() * 2);
    for (i, a) in code.into_iter().enumerate() {
        if !far.contains(&i) {
            out.push(a);
            continue;
        }
        let skip = format!("L{name}_far{i}");
        let (over, to) = match a {
            A::Bcc(c, t) => (A::Bcc(opposite(c), skip.clone()), t),
            A::Cbz(r, t) => (A::Cbnz(r, skip.clone()), t),
            A::Cbnz(r, t) => (A::Cbz(r, skip.clone()), t),
            _ => unreachable!("only conditional branches are relaxed"),
        };
        out.extend([over, A::B(to), A::Label(skip)]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{REACH, relax};
    use crate::target::arm64::encode::encode;
    use crate::target::arm64::inst::{A, Cc, R, text};

    fn rets(n: i64) -> Vec<A> {
        (0..n).map(|_| A::Ret).collect()
    }

    fn label(l: &str) -> A {
        A::Label(l.to_string())
    }

    #[test]
    fn a_far_conditional_branch_becomes_the_opposite_one_over_a_branch() {
        let mut code = vec![label("f"), A::Bcc(Cc::Vs, "Lf_1".into())];
        code.extend(rets(REACH));
        code.push(label("Lf_1"));
        // Without relaxing, the encoder refuses it.
        assert_eq!(
            encode(&code).err().as_deref(),
            Some("label Lf_1 is out of range")
        );
        let relaxed = relax("f", code);
        let words = encode(&relaxed).expect("encodes").words;
        // b.vc over the next word, then a b that lands on the label after the `ret`s.
        assert_eq!(words[0], 0x5400_0000 | 2 << 5 | 7, "b.vc .+8");
        assert_eq!(words[1], 0x1400_0000 | (REACH as u32 + 1), "b to the label");
        assert_eq!(words.len(), 2 + REACH as usize);
    }

    #[test]
    fn cbz_and_cbnz_relax_to_each_other_and_the_listing_text_shows_it() {
        let x = R::X(9);
        for (near, far, op) in [
            (A::Cbz(x, "Lf_1".into()), "cbnz x9", "cbz"),
            (A::Cbnz(x, "Lf_1".into()), "cbz x9", "cbnz"),
        ] {
            let mut code = vec![label("f"), near];
            code.extend(rets(REACH));
            code.push(label("Lf_1"));
            let relaxed = relax("f", code);
            assert!(text(&relaxed[1]).starts_with(far), "{op}");
            assert_eq!(text(&relaxed[2]), "b Lf_1");
            assert_eq!(relaxed[3], label("Lf_far1"));
            assert!(encode(&relaxed).is_ok());
        }
    }

    #[test]
    fn a_branch_in_reach_and_a_backward_branch_stay_as_they_are() {
        let mut code = vec![label("f"), A::Bcc(Cc::Eq, "Lf_1".into())];
        code.extend(rets(REACH - 2));
        code.push(label("Lf_1"));
        code.push(A::Bcc(Cc::Ne, "f".into()));
        assert_eq!(relax("f", code.clone()), code);
    }

    #[test]
    fn a_relaxed_branch_can_push_another_out_of_reach() {
        // The first branch is one word inside its reach; the second is outside, and relaxing
        // it adds the word that puts the first outside.
        let mut code = vec![
            label("f"),
            A::Bcc(Cc::Eq, "Lf_1".into()),
            A::Bcc(Cc::Ne, "Lf_2".into()),
        ];
        code.extend(rets(REACH - 3));
        code.push(label("Lf_1"));
        code.extend(rets(2));
        code.push(label("Lf_2"));
        let relaxed = relax("f", code.clone());
        assert_eq!(relaxed.len(), code.len() + 4, "both branches relax");
        assert!(encode(&relaxed).is_ok());
        // Without the second branch, the first stays.
        code.remove(2);
        assert_eq!(relax("f", code.clone()), code);
    }
}
