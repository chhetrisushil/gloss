use super::token::{Kw, Sym, Tok, Token};
use crate::diag::Diagnostic;
use crate::number::{Number, NumberError, OUT_OF_RANGE};
use crate::source::Source;

/// The error for a run that ends in `.gloss` but is not a path, naming the run as written.
fn bad_file(path: &str) -> String {
    format!(
        "{} is not a file name; a file is written as parts of letters, digits, _ and - joined by /, ending in .gloss",
        crate::diag::echoed(path)
    )
}

fn is_path(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// When a file name starts at `start`, the end of it, `.gloss` included. When none does, the
/// end of the run of path characters that starts there (`start` itself when none starts): no
/// file name starts inside that run either, since it would end where this one does.
fn file_end(text: &str, start: usize) -> Result<usize, usize> {
    let rest = &text[start..];
    if !rest.starts_with(|c: char| is_path(c) || c == '/') {
        return Err(start);
    }
    let run = rest
        .find(|c: char| !(is_path(c) || c == '/'))
        .unwrap_or(rest.len());
    let Some(after) = rest[run..].strip_prefix(".gloss") else {
        return Err(start + run);
    };
    match after.chars().next() {
        None | Some(' ') | Some(',') | Some(')') => Ok(start + run + ".gloss".len()),
        _ => Err(start + run),
    }
}

/// Scans one line of text into tokens. Indentation, notes and continuation
/// are the caller's concern; every token has `blank_before: false`.
pub fn scan_line(src: &Source, line: u32, text: &str) -> Result<Vec<Token>, Diagnostic> {
    let err = |msg: String| Diagnostic::error(src, line, msg);
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = Vec::new();
    let mut i = 0;
    let mut no_file_until = 0;
    while let Some(c) = text[i..].chars().next() {
        let start = i;
        i += c.len_utf8();
        let mut digit = None;
        let found = if start < no_file_until {
            Err(no_file_until)
        } else {
            file_end(text, start)
        };
        no_file_until = found.err().unwrap_or(no_file_until);
        if let Ok(end) = found {
            let path = &text[start..end];
            let stem = &path[..path.len() - ".gloss".len()];
            let ok = stem
                .split('/')
                .all(|p| !p.is_empty() && p.chars().all(is_path));
            if !ok {
                return Err(err(bad_file(path)));
            }
            out.push(Token {
                tok: Tok::File(path.into()),
                line,
                blank_before: false,
                digit,
            });
            i = end;
            continue;
        }
        let tok = match c {
            ' ' => continue,
            '\t' => return Err(err("Tabs are not allowed; use spaces".into())),
            c if c.is_ascii_alphabetic() => {
                i += text[i..].find(|c| !is_word(c)).unwrap_or(text.len() - i);
                let word = &text[start..i];
                match Kw::from_word(word) {
                    Some(k) => Tok::Kw(k),
                    None if c.is_ascii_uppercase() => Tok::RecordName(word.into()),
                    None => Tok::Name(word.into()),
                }
            }
            c if c.is_ascii_digit() => {
                i += text[i..]
                    .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                    .unwrap_or(text.len() - i);
                let lexeme = &text[start..i];
                // The most negative number cannot be written without its minus sign.
                let lowest = || match out.last().map(|t: &Token| &t.tok) {
                    Some(Tok::Sym(Sym::Minus)) => Number::parse_text(&format!("-{lexeme}")).ok(),
                    _ => None,
                };
                let parsed = Number::parse_literal(lexeme);
                let n = parsed.or_else(|e| lowest().ok_or(e)).map_err(|e| {
                    err(match e {
                        NumberError::Malformed => {
                            format!("{lexeme} is not a number Gloss can read")
                        }
                        NumberError::TooManyPlaces => {
                            "Numbers have at most four decimal places".into()
                        }
                        NumberError::OutOfRange => OUT_OF_RANGE.into(),
                    })
                })?;
                if text[i..].chars().next().is_some_and(is_word) {
                    return Err(err("Put a space between a number and a word".into()));
                }
                digit = lexeme.parse().ok().filter(|_| lexeme.len() == 1);
                Tok::Number(n)
            }
            '"' => {
                let mut s = String::new();
                loop {
                    match text[i..].chars().next() {
                        None => return Err(err("Text is missing its closing quote".into())),
                        Some('"') if text[i + 1..].starts_with('"') => {
                            s.push('"');
                            i += 2;
                        }
                        Some('"') => {
                            i += 1;
                            break;
                        }
                        Some('\t') => return Err(err("Tabs are not allowed; use spaces".into())),
                        Some('\r') => {
                            return Err(err("A carriage return is not allowed inside text".into()));
                        }
                        Some(ch) => {
                            s.push(ch);
                            i += ch.len_utf8();
                        }
                    }
                }
                Tok::Text(s)
            }
            '+' => Tok::Sym(Sym::Plus),
            '-' => Tok::Sym(Sym::Minus),
            '*' => Tok::Sym(Sym::Star),
            '/' => Tok::Sym(Sym::Slash),
            '(' => Tok::Sym(Sym::LParen),
            ')' => Tok::Sym(Sym::RParen),
            ',' => Tok::Sym(Sym::Comma),
            '=' | '<' | '>' => {
                let word = match c {
                    '=' => "is",
                    '<' => "is less than",
                    _ => "is greater than",
                };
                return Err(err(format!(
                    "{c} is not part of Gloss. Comparisons are written in words, such as {word}"
                )));
            }
            c => return Err(err(format!("{c} is not part of Gloss"))),
        };
        out.push(Token {
            tok,
            line,
            blank_before: false,
            digit,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(text: &str) -> Vec<Tok> {
        scan_line(&Source::new(text), 1, text)
            .unwrap()
            .into_iter()
            .map(|t| t.tok)
            .collect()
    }
    fn problem(text: &str) -> String {
        scan_line(&Source::new(text), 1, text).unwrap_err().problem
    }

    fn file(p: &str) -> Tok {
        Tok::File(p.into())
    }

    #[test]
    fn a_long_run_of_path_characters_that_is_no_file_name_scans_in_linear_time() {
        let started = std::time::Instant::now();
        for run in ["a-".repeat(100_000), "x/".repeat(100_000)] {
            assert!(scan_line(&Source::new(&run), 1, &run).is_ok());
        }
        // Rescanning the run at every token start takes minutes at this length.
        assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
    }

    #[test]
    fn a_path_ending_in_gloss_is_one_file_token() {
        for p in [
            "reports.gloss",
            "billing/reports.gloss",
            "a-b_2.gloss",
            "2024.gloss",
        ] {
            assert_eq!(
                scan(&format!("run x of {p}")),
                vec![
                    Tok::Kw(Kw::Run),
                    Tok::Name("x".into()),
                    Tok::Kw(Kw::Of),
                    file(p)
                ]
            );
        }
    }

    #[test]
    fn a_file_token_ends_at_a_comma_or_the_line_end() {
        assert_eq!(
            scan("show a of r.gloss, 2"),
            vec![
                Tok::Kw(Kw::Show),
                Tok::Name("a".into()),
                Tok::Kw(Kw::Of),
                file("r.gloss"),
                Tok::Sym(Sym::Comma),
                Tok::Number(Number(20_000)),
            ]
        );
    }

    #[test]
    fn a_file_token_ends_at_a_space() {
        assert_eq!(
            scan("run x of r.gloss with 1"),
            vec![
                Tok::Kw(Kw::Run),
                Tok::Name("x".into()),
                Tok::Kw(Kw::Of),
                file("r.gloss"),
                Tok::Kw(Kw::With),
                Tok::Number(Number(10_000)),
            ]
        );
    }

    #[test]
    fn a_name_run_not_ending_in_gloss_is_not_a_file() {
        for t in ["r.glossy", "r.gloss.x"] {
            assert!(
                !scan_line(&Source::new(t), 1, t)
                    .map(|v| v.iter().any(|k| matches!(k.tok, Tok::File(_))))
                    .unwrap_or(false)
            );
            assert_eq!(problem(t), ". is not part of Gloss", "{t}");
        }
    }

    #[test]
    fn a_file_token_ends_at_a_closing_bracket() {
        assert_eq!(
            scan("show (total of reports.gloss) + 1"),
            vec![
                Tok::Kw(Kw::Show),
                Tok::Sym(Sym::LParen),
                Tok::Name("total".into()),
                Tok::Kw(Kw::Of),
                file("reports.gloss"),
                Tok::Sym(Sym::RParen),
                Tok::Sym(Sym::Plus),
                Tok::Number(Number(10_000)),
            ]
        );
    }

    #[test]
    fn division_and_numbers_lex_as_before() {
        assert_eq!(
            scan("x/y"),
            vec![
                Tok::Name("x".into()),
                Tok::Sym(Sym::Slash),
                Tok::Name("y".into())
            ]
        );
        let name = |n: &str| Tok::Name(n.into());
        assert_eq!(
            scan("a / b"),
            vec![name("a"), Tok::Sym(Sym::Slash), name("b")]
        );
        assert_eq!(
            scan("a-b"),
            vec![name("a"), Tok::Sym(Sym::Minus), name("b")]
        );
        assert_eq!(scan("1.5"), vec![Tok::Number(Number(15_000))]);
        assert_eq!(scan("12.25"), vec![Tok::Number(Number(122_500))]);
        assert_eq!(
            scan("amount of e"),
            vec![
                Tok::Name("amount".into()),
                Tok::Kw(Kw::Of),
                Tok::Name("e".into())
            ]
        );
    }

    #[test]
    fn a_bad_file_name_is_an_error() {
        for (t, path) in [
            ("of a//b.gloss", "a//b.gloss"),
            ("of /x.gloss", "/x.gloss"),
            ("of a/.gloss", "a/.gloss"),
        ] {
            let want = format!(
                "{path} is not a file name; a file is written as parts of letters, digits, _ and - joined by /, ending in .gloss"
            );
            assert_eq!(problem(t), want, "{t}");
        }
        assert_eq!(problem("of .gloss"), ". is not part of Gloss");
    }

    #[test]
    fn use_is_a_keyword() {
        assert_eq!(scan("use"), vec![Tok::Kw(Kw::Use)]);
    }

    #[test]
    fn words_numbers_symbols() {
        assert_eq!(
            scan("set total to total + 1"),
            vec![
                Tok::Kw(Kw::Set),
                Tok::Name("total".into()),
                Tok::Kw(Kw::To),
                Tok::Name("total".into()),
                Tok::Sym(Sym::Plus),
                Tok::Number(Number(10_000)),
            ]
        );
        assert_eq!(
            scan("Expense with item_2 (x9)"),
            vec![
                Tok::RecordName("Expense".into()),
                Tok::Kw(Kw::With),
                Tok::Name("item_2".into()),
                Tok::Sym(Sym::LParen),
                Tok::Name("x9".into()),
                Tok::Sym(Sym::RParen),
            ]
        );
        assert_eq!(scan("120.50"), vec![Tok::Number(Number(1_205_000))]);
    }

    #[test]
    fn text_with_doubled_quotes() {
        assert_eq!(
            scan(r#""say ""hi""""#),
            vec![Tok::Text(r#"say "hi""#.into())]
        );
        assert_eq!(
            scan(r#""" , "a,b""#),
            vec![
                Tok::Text(String::new()),
                Tok::Sym(Sym::Comma),
                Tok::Text("a,b".into()),
            ]
        );
    }

    #[test]
    fn errors() {
        assert_eq!(problem(r#"show "abc"#), "Text is missing its closing quote");
        assert_eq!(
            problem("if a = 3"),
            "= is not part of Gloss. Comparisons are written in words, such as is"
        );
        assert_eq!(
            problem("if a < 3"),
            "< is not part of Gloss. Comparisons are written in words, such as is less than"
        );
        assert_eq!(
            problem("set x to 0.12345"),
            "Numbers have at most four decimal places"
        );
        assert_eq!(
            problem("set x to 99999999999999999"),
            "This number is outside the range Gloss can hold, about 922 trillion either way"
        );
        assert_eq!(
            problem("set x to 2nd"),
            "Put a space between a number and a word"
        );
        assert_eq!(problem("set x to 5."), "5. is not a number Gloss can read");
        assert_eq!(problem("show\t1"), "Tabs are not allowed; use spaces");
        assert_eq!(problem("show 1 # 2"), "# is not part of Gloss");
        assert_eq!(problem("show \"a\tb\""), "Tabs are not allowed; use spaces");
        assert_eq!(
            problem("show \"a\rb\""),
            "A carriage return is not allowed inside text"
        );
    }

    #[test]
    fn non_ascii_is_fine_inside_text_only() {
        assert_eq!(scan("\"héllo\""), vec![Tok::Text("héllo".into())]);
        assert_eq!(problem("show é"), "é is not part of Gloss");
    }

    #[test]
    fn a_capitalised_keyword_is_a_record_name() {
        assert_eq!(scan("Set"), vec![Tok::RecordName("Set".into())]);
    }

    #[test]
    fn greater_than_sign_is_answered_in_words() {
        assert_eq!(
            problem("if a > 3"),
            "> is not part of Gloss. Comparisons are written in words, such as is greater than"
        );
    }
}
