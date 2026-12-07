//! The macOS path check (R17): the shims refuse a path that starts with `/` or has a component
//! exactly `..` with `ir::ESCAPES`, before every `openat`, `fstatat` and `renameat`. Linux gets
//! this from `openat2` with `RESOLVE_BENEATH`; macOS has no such call. The byte check is
//! stricter by design (R20): it refuses any `..` component, even `sub/..` or `sub/../a.txt`,
//! which stay beneath the folder, and it refuses before a bad folder descriptor is seen. The
//! checker makes both differences unreachable from Gloss source.

use super::arith;
use super::inst::{A, Cc, R};

/// The helper routine: the path address in `x10`; `x10` is 0 for a path that stays beneath its
/// folder and -18 (`ir::ESCAPES`) for one that does not. Clobbers only `x10`-`x12`.
pub const PATH_ESCAPES: &str = "arm64.path_escapes";
/// The labels the macOS helpers' routines start at: the number helpers, then this one.
pub const ENTRIES: [&str; 4] = [
    arith::MULTIPLY,
    arith::DIVIDE,
    arith::REMAINDER,
    PATH_ESCAPES,
];

const fn x(n: u8) -> R {
    R::X(n)
}

/// The number helpers, then `PATH_ESCAPES`.
pub fn helpers() -> Vec<A> {
    let mut xs = arith::helpers();
    path_escapes(&mut xs);
    xs
}

/// Appends the check of the path at `x10`'s address, then, when it escapes, a jump to `escaped`
/// with -18 in `x10`. Clobbers `x10`-`x12` and `x30`.
pub fn check(escaped: &str, out: &mut Vec<A>) {
    out.extend([
        A::Bl(PATH_ESCAPES.to_string()),
        A::Cbnz(x(10), escaped.to_string()),
    ]);
}

/// A component is the text between `/`s or the ends. `x12` counts the dots of the current
/// component, and is 3 once it has any other byte, so it is exactly 2 only for `..`.
fn path_escapes(out: &mut Vec<A>) {
    let l = |s: &str| format!("{PATH_ESCAPES}_{s}");
    out.extend([
        A::Label(PATH_ESCAPES.to_string()),
        A::Ldrb(x(11), x(10), 0),
        A::CmpI(x(11), b'/'.into()),
        A::Bcc(Cc::Eq, l("yes")),
        A::MovZ(x(12), 0, 0),
        A::Label(l("loop")),
        A::Ldrb(x(11), x(10), 0),
        A::Cbz(x(11), l("end")),
        A::AddI(x(10), x(10), 1),
        A::CmpI(x(11), b'/'.into()),
        A::Bcc(Cc::Eq, l("slash")),
        A::CmpI(x(11), b'.'.into()),
        A::Bcc(Cc::Ne, l("other")),
        A::AddI(x(12), x(12), 1),
        A::B(l("loop")),
        A::Label(l("other")),
        A::MovZ(x(12), 3, 0),
        A::B(l("loop")),
        A::Label(l("slash")),
        A::CmpI(x(12), 2),
        A::Bcc(Cc::Eq, l("yes")),
        A::MovZ(x(12), 0, 0),
        A::B(l("loop")),
        A::Label(l("end")),
        A::CmpI(x(12), 2),
        A::Bcc(Cc::Eq, l("yes")),
        A::MovZ(x(10), 0, 0),
        A::Ret,
        A::Label(l("yes")),
        A::MovN(x(10), 17, 0),
        A::Ret,
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::ESCAPES;
    use crate::target::arm64::encode::encode;

    /// A step-by-step Rust model of the routine, over the bytes up to the first NUL.
    fn model(path: &[u8]) -> i64 {
        let bytes = path.split(|b| *b == 0).next().unwrap();
        if bytes.first() == Some(&b'/') {
            return ESCAPES;
        }
        let mut dots = 0;
        for &b in bytes {
            match b {
                b'/' => {
                    if dots == 2 {
                        return ESCAPES;
                    }
                    dots = 0;
                }
                b'.' => dots += 1,
                _ => dots = 3,
            }
        }
        if dots == 2 { ESCAPES } else { 0 }
    }

    /// The definition: a leading `/`, or a component that is exactly `..`.
    fn escapes(path: &str) -> bool {
        path.starts_with('/') || path.split('/').any(|c| c == "..")
    }

    #[test]
    fn the_model_refuses_exactly_a_leading_slash_or_a_dotdot_component() {
        let cases = [
            ("a", false),
            ("/a", true),
            ("..", true),
            ("../a", true),
            ("a/..", true),
            ("a/../b", true),
            ("..a", false),
            ("a..", false),
            ("...", false),
            ("a/./b", false),
            ("", false),
            (".", false),
            ("a//b", false),
            (".a/..b/c.", false),
        ];
        for (path, want) in cases {
            assert_eq!(escapes(path), want, "{path:?}");
            assert_eq!(model(path.as_bytes()) == ESCAPES, want, "{path:?}");
            assert_eq!(model(path.as_bytes()) == 0, !want, "{path:?}");
        }
        // The scan stops at the NUL.
        assert_eq!(model(b"a\0../b"), 0);
        assert_eq!(model(b"../b\0a"), ESCAPES);
    }

    #[test]
    fn the_model_agrees_with_the_definition_on_every_short_path() {
        let alphabet = ['a', '.', '/'];
        let mut paths = vec![String::new()];
        for _ in 0..6 {
            let more: Vec<String> = paths
                .iter()
                .flat_map(|p| alphabet.map(|c| format!("{p}{c}")))
                .collect();
            for p in &more {
                assert_eq!(model(p.as_bytes()) == ESCAPES, escapes(p), "{p:?}");
            }
            paths = more;
        }
    }

    #[test]
    fn the_routine_text_is_pinned() {
        let text: Vec<String> = {
            let mut xs = Vec::new();
            path_escapes(&mut xs);
            xs.iter().map(crate::target::arm64::inst::text).collect()
        };
        let want = [
            "arm64.path_escapes:",
            "ldrb w11, [x10]",
            "cmp x11, #0x2f",
            "b.eq arm64.path_escapes_yes",
            "mov x12, #0x0",
            "arm64.path_escapes_loop:",
            "ldrb w11, [x10]",
            "cbz x11, arm64.path_escapes_end",
            "add x10, x10, #0x1",
            "cmp x11, #0x2f",
            "b.eq arm64.path_escapes_slash",
            "cmp x11, #0x2e",
            "b.ne arm64.path_escapes_other",
            "add x12, x12, #0x1",
            "b arm64.path_escapes_loop",
            "arm64.path_escapes_other:",
            "mov x12, #0x3",
            "b arm64.path_escapes_loop",
            "arm64.path_escapes_slash:",
            "cmp x12, #0x2",
            "b.eq arm64.path_escapes_yes",
            "mov x12, #0x0",
            "b arm64.path_escapes_loop",
            "arm64.path_escapes_end:",
            "cmp x12, #0x2",
            "b.eq arm64.path_escapes_yes",
            "mov x10, #0x0",
            "ret",
            "arm64.path_escapes_yes:",
            "mov x10, #0xffffffffffffffee",
            "ret",
        ];
        assert_eq!(text, want);
        // Only the scratch registers x10 to x12 are written.
        for t in &text {
            for r in ["x0", "x1", "x2", "x3", "x9", "x13", "x16", "x19"] {
                let words: Vec<&str> = t.split([' ', ',', '[', ']']).collect();
                assert!(!words.contains(&r), "{t}");
            }
        }
    }

    #[test]
    fn the_helpers_encode_and_end_with_this_routine_after_the_number_ones() {
        let xs = helpers();
        encode(&xs).expect("encodes");
        let entries: Vec<&str> = xs
            .iter()
            .filter_map(|a| match a {
                A::Label(l) if ENTRIES.contains(&l.as_str()) => Some(l.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(entries, ENTRIES);
    }
}
