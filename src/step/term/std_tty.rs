//! The real terminal: `stty`, standard input and standard output (D84, P3).

use std::io::{ErrorKind, IsTerminal, Write as _};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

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
            let stderr = String::from_utf8_lossy(&out.stderr);
            let why = match out.status.signal() {
                Some(n) => format!("killed by signal {n}"),
                None => stderr.trim().to_string(),
            };
            Err(format!(
                "{} {} failed: {}",
                self.program,
                args.join(" "),
                why
            ))
        }
    }
}

/// The terminal of this process.
// A zero-byte read faster than this is not a real timeout (a real one takes
// about 100 ms).
const QUICK: Duration = Duration::from_millis(10);
// This many quick zero reads in a row mean the input has gone (R4).
const QUICK_LIMIT: u32 = 50;

pub struct StdTerminal {
    stty: Stty,
    /// The standard input given to `stty` (inherited, so it acts on the terminal).
    stdin: fn() -> Stdio,
    now: Box<dyn FnMut() -> Instant>,
    quick_zeros: u32,
}

impl StdTerminal {
    pub fn new() -> StdTerminal {
        StdTerminal {
            stty: Stty {
                program: "stty".into(),
            },
            stdin: Stdio::inherit,
            now: Box::new(Instant::now),
            quick_zeros: 0,
        }
    }

    fn ask(&self, op: &Op) -> Result<String, String> {
        let owned = args(op);
        let words: Vec<&str> = owned.iter().map(String::as_str).collect();
        self.stty.run(&words, (self.stdin)())
    }
}

impl StdTerminal {
    /// P3 and R4: a read of 0 bytes is a timeout, unless 50 in a row came back
    /// in under 10 ms, which is a closed terminal (a hang-up with SIGHUP ignored).
    fn read_from(&mut self, src: &mut impl std::io::Read, buf: &mut [u8]) -> Result<Read, String> {
        let start = (self.now)();
        let n = loop {
            match src.read(buf) {
                Ok(n) => break n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.to_string()),
            }
        };
        let took = (self.now)().saturating_duration_since(start);
        if n > 0 || took >= QUICK {
            self.quick_zeros = 0;
        } else {
            self.quick_zeros += 1;
        }
        Ok(match n {
            0 if self.quick_zeros >= QUICK_LIMIT => Read::Eof,
            0 => Read::Timeout,
            n => Read::Bytes(n),
        })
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
        match self.ask(&Op::Save)? {
            s if s.is_empty() => Err("stty -g printed nothing".into()),
            s => Ok(s),
        }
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
        self.read_from(&mut std::io::stdin().lock(), buf)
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
        let mut t = term("gloss-no-such-stty");
        let e = t.raw().unwrap_err();
        assert!(e.starts_with("cannot run gloss-no-such-stty: "), "{e}");
        assert!(t.restore("x").is_err());
        assert!(t.save().is_err());
        assert_eq!(t.size(), None);
    }

    // A terminal whose stty is `program` and whose stdin is never the real one.
    fn term(program: &str) -> StdTerminal {
        let mut t = StdTerminal::new();
        t.stty = Stty {
            program: program.into(),
        };
        t.stdin = Stdio::null;
        t
    }
}
