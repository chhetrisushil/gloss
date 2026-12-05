//! The text rules for the path of a `use`.

use crate::chars::unshowable;

/// Checks the text of a `use` path; the error is the message, without the line.
pub fn check(text: &str) -> Result<(), String> {
    let spelled = || -> String {
        text.chars()
            .map(|c| {
                if unshowable(c) {
                    format!("\\u{{{:04X}}}", c as u32)
                } else {
                    c.to_string()
                }
            })
            .collect()
    };
    if text.is_empty() || text.starts_with('/') || text.split('/').any(|part| part == "..") {
        return Err(format!(
            "\"{}\" leaves the program's folder; a use names a file in the program's folder or below it",
            spelled()
        ));
    }
    let parts: Vec<&str> = text.split('/').collect();
    let last = parts.len() - 1;
    let word = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    let good = parts.iter().enumerate().all(|(i, part)| {
        if i == last {
            part.strip_suffix(".gloss").is_some_and(word)
        } else {
            word(part)
        }
    });
    if good {
        Ok(())
    } else {
        Err(format!(
            "\"{}\" is not a program file; a use names parts of letters, digits, _ and - joined by /, ending in .gloss",
            spelled()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves(p: &str) -> String {
        format!(
            "\"{p}\" leaves the program's folder; a use names a file in the program's folder or below it"
        )
    }

    fn not_program(p: &str) -> String {
        format!(
            "\"{p}\" is not a program file; a use names parts of letters, digits, _ and - joined by /, ending in .gloss"
        )
    }

    #[test]
    fn path_rules() {
        for ok in [
            "a.gloss",
            "a/b-c_1.gloss",
            "A/B_9.gloss",
            "a/b/c.gloss",
            "-.gloss",
        ] {
            assert_eq!(check(ok), Ok(()), "{ok}");
        }
        for p in [
            "",
            "/a.gloss",
            "../a.gloss",
            "a/../b.gloss",
            "a/..",
            "..",
            "/",
        ] {
            assert_eq!(check(p), Err(leaves(p)), "{p:?}");
        }
        for p in [
            "./a.gloss",
            "a//b.gloss",
            "a.txt",
            ".gloss",
            "a b.gloss",
            "a/b.GLOSS",
            "a/",
            "a.gloss/b.gloss",
            "a/.gloss",
            "é.gloss",
            "a\\b.gloss",
            "a.",
            "a/.",
            "a.gloss.gloss",
            "a.gloss ",
            "a\nb.gloss",
        ] {
            assert_eq!(
                check(p),
                Err(not_program(&p.replace('\n', "\\u{000A}"))),
                "{p:?}"
            );
        }
    }

    #[test]
    fn control_characters_are_spelled_out() {
        assert_eq!(
            check("a\u{0}/../b.gloss"),
            Err(leaves("a\\u{0000}/../b.gloss"))
        );
        assert_eq!(check("a\u{202E}.txt"), Err(not_program("a\\u{202E}.txt")));
    }
}
