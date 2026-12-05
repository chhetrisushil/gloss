//! The text rules for the path of a `use`.

use crate::diag::echoed;

/// Checks the text of a `use` path; the error is the message, without the line.
pub fn check(text: &str) -> Result<(), String> {
    let spelled = || echoed(text);
    let parts: Vec<&str> = text.split('/').collect();
    if text.is_empty() || text.starts_with('/') || parts.contains(&"..") {
        return Err(format!(
            "\"{}\" leaves the program's folder; a use names a file in the program's folder or below it",
            spelled()
        ));
    }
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
    fn a_long_path_is_cut_in_the_message() {
        let long = format!("{}.txt", "a".repeat(10_000));
        let said = check(&long).unwrap_err();
        assert_eq!(said, not_program(&format!("{}…", "a".repeat(200))));
        let leaving = check(&format!("../{}", "b".repeat(10_000))).unwrap_err();
        assert!(leaving.len() < 400, "{}", leaving.len());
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
