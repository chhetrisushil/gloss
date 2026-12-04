//! The real terminal: `stty`, standard input and standard output (D84, P3).

use std::io::{ErrorKind, IsTerminal, Read as _, Write as _};
use std::process::{Command, Stdio};

use super::tty::{Read, Terminal};

/// One `stty` request.
enum Op {
    Save,
    Raw,
    Restore(String),
    Size,
}

/// The arguments of one request: separate strings, no shell. The saved
/// settings are a single argument, so they are never split or interpreted.
fn args(op: &Op) -> Vec<String> {
    let words: &[&str] = match op {
        Op::Save => &["-g"],
        Op::Raw => &["raw", "-echo", "min", "0", "time", "1"],
        Op::Size => &["size"],
        Op::Restore(saved) => return vec![saved.clone()],
    };
    words.iter().map(|w| w.to_string()).collect()
}

/// `stty size` prints `ROWS COLUMNS`; the result is `(columns, rows)`.
fn parse_size(s: &str) -> Option<(usize, usize)> {
    let mut words = s.split_whitespace();
    let rows = words.next()?.parse().ok()?;
    let columns = words.next()?.parse().ok()?;
    match words.next() {
        None => Some((columns, rows)),
        Some(_) => None,
    }
}

struct Stty {
    program: String,
}

impl Stty {
    /// Runs the program; `stty` acts on its standard input.
    fn run(&self, args: &[&str], stdin: Stdio) -> Result<String, String> {
        let out = Command::new(&self.program)
            .args(args)
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("cannot run {}: {e}", self.program))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
        } else {
            let why = String::from_utf8_lossy(&out.stderr);
            Err(format!(
                "{} {} failed: {}",
                self.program,
                args.join(" "),
                why.trim()
            ))
        }
    }
}

/// The terminal of this process.
pub struct StdTerminal {
    stty: Stty,
}

impl StdTerminal {
    pub fn new() -> StdTerminal {
        StdTerminal {
            stty: Stty {
                program: "stty".into(),
            },
        }
    }

    fn ask(&self, op: &Op) -> Result<String, String> {
        let owned = args(op);
        let words: Vec<&str> = owned.iter().map(String::as_str).collect();
        self.stty.run(&words, Stdio::inherit())
    }
}

impl Default for StdTerminal {
    fn default() -> StdTerminal {
        StdTerminal::new()
    }
}

impl Terminal for StdTerminal {
    fn is_terminal(&self) -> bool {
        std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
    }
    fn save(&mut self) -> Result<String, String> {
        self.ask(&Op::Save)
    }
    fn raw(&mut self) -> Result<(), String> {
        self.ask(&Op::Raw).map(|_| ())
    }
    fn restore(&mut self, saved: &str) -> Result<(), String> {
        self.ask(&Op::Restore(saved.to_string())).map(|_| ())
    }
    fn size(&mut self) -> Option<(usize, usize)> {
        self.ask(&Op::Size).ok().and_then(|s| parse_size(&s))
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<Read, String> {
        // P3: a read of 0 bytes is a timeout; the real terminal never ends.
        loop {
            match std::io::stdin().lock().read(buf) {
                Ok(0) => return Ok(Read::Timeout),
                Ok(n) => return Ok(Read::Bytes(n)),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
    }
    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut out = std::io::stdout().lock();
        out.write_all(bytes)
            .and_then(|()| out.flush())
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_size_reads_rows_then_columns() {
        assert_eq!(parse_size("24 80\n"), Some((80, 24)));
        assert_eq!(parse_size("0 0\n"), Some((0, 0)));
        for bad in ["", "24", "a b", "24 80 1", "-1 80"] {
            assert_eq!(parse_size(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_commands_are_the_ones_the_design_names() {
        assert_eq!(args(&Op::Save), ["-g"]);
        assert_eq!(args(&Op::Raw), ["raw", "-echo", "min", "0", "time", "1"]);
        assert_eq!(args(&Op::Size), ["size"]);
        assert_eq!(args(&Op::Restore("a b;c".into())), ["a b;c"]);
    }

    #[test]
    fn stty_without_a_terminal_fails_with_its_own_message() {
        let s = Stty {
            program: "stty".into(),
        };
        let e = s.run(&["-g"], Stdio::null()).unwrap_err();
        assert!(e.starts_with("stty -g failed: "), "{e}");
    }

    #[test]
    fn a_missing_program_says_so() {
        let s = Stty {
            program: "gloss-no-such-stty".into(),
        };
        let e = s.run(&["-g"], Stdio::null()).unwrap_err();
        assert!(e.starts_with("cannot run gloss-no-such-stty: "), "{e}");
    }

    #[test]
    fn raw_on_a_missing_program_is_an_error_not_a_panic() {
        let mut t = StdTerminal {
            stty: Stty {
                program: "gloss-no-such-stty".into(),
            },
        };
        let e = t.raw().unwrap_err();
        assert!(e.starts_with("cannot run gloss-no-such-stty: "), "{e}");
        assert!(t.restore("x").is_err());
        assert!(t.save().is_err());
        assert_eq!(t.size(), None);
    }
}
