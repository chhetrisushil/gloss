//! The real terminal: `stty`, standard input and standard output (D84, P3).

use std::io::{ErrorKind, IsTerminal, Write as _};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::signals::Handlers;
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
                None if stderr.trim().is_empty() => match out.status.code() {
                    Some(n) => format!("exit status {n}"),
                    None => "failed".to_string(),
                },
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

// A zero-byte read faster than this is not a real timeout (a real one takes
// about 100 ms).
const QUICK: Duration = Duration::from_millis(10);
// This many quick zero reads in a row mean the input has gone (R4).
const QUICK_LIMIT: u32 = 50;

/// The terminal of this process.
pub struct StdTerminal {
    stty: Stty,
    /// The standard input given to `stty` (inherited, so it acts on the terminal).
    stdin: fn() -> Stdio,
    now: Box<dyn FnMut() -> Instant>,
    quick_zeros: u32,
    handlers: Option<Handlers>,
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
            handlers: None,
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
    fn install_signals(&mut self) -> Result<(), String> {
        if let Some(old) = self.handlers.take() {
            old.uninstall();
        }
        self.handlers = Some(Handlers::install()?);
        Ok(())
    }
    fn pending_signal(&self) -> Option<i32> {
        super::signals::pending()
    }
    fn uninstall_signals(&mut self) {
        if let Some(handlers) = self.handlers.take() {
            handlers.uninstall();
        }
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
    fn a_failure_with_no_stderr_gives_the_exit_status() {
        // `false` exits with 1 and prints nothing.
        let s = Stty {
            program: "false".into(),
        };
        let e = s.run(&["-g"], Stdio::null()).unwrap_err();
        assert_eq!(e, "false -g failed: exit status 1");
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

    #[test]
    fn the_success_path_captures_trims_and_keeps_one_argument() {
        let s = Stty {
            program: "echo".into(),
        };
        assert_eq!(s.run(&["a b;c"], Stdio::null()), Ok("a b;c".to_string()));
        let mut t = term("echo");
        assert_eq!(t.save(), Ok("-g".to_string()));
        assert_eq!(t.size(), None);
    }

    #[test]
    fn an_empty_save_is_an_error() {
        assert_eq!(
            term("true").save(),
            Err("stty -g printed nothing".to_string())
        );
    }

    #[test]
    fn a_child_killed_by_a_signal_gives_that_reason() {
        let s = Stty {
            program: "sh".into(),
        };
        let e = s.run(&["-c", "kill -9 $$"], Stdio::null()).unwrap_err();
        assert!(e.ends_with("failed: killed by signal 9"), "{e}");
    }

    // Reads that take `delay` ms on a clock the test controls; 0 bytes or `n`.
    struct Script {
        clock: std::rc::Rc<std::cell::Cell<u64>>,
        steps: std::vec::IntoIter<(u64, usize)>,
    }
    impl std::io::Read for Script {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            let (delay, n) = self.steps.next().unwrap_or((0, 0));
            self.clock.set(self.clock.get() + delay);
            Ok(n)
        }
    }

    // Runs the steps and returns what each read gave.
    fn run_reads(steps: Vec<(u64, usize)>) -> Vec<Read> {
        let clock = std::rc::Rc::new(std::cell::Cell::new(0));
        let base = Instant::now();
        let c = clock.clone();
        let mut t = term("stty");
        t.now = Box::new(move || base + Duration::from_millis(c.get()));
        let count = steps.len();
        let mut src = Script {
            clock,
            steps: steps.into_iter(),
        };
        let mut buf = [0u8; 8];
        (0..count)
            .map(|_| t.read_from(&mut src, &mut buf).unwrap())
            .collect()
    }

    #[test]
    fn fifty_instant_zero_reads_in_a_row_are_the_end() {
        let got = run_reads(vec![(0, 0); 50]);
        assert!(got[..49].iter().all(|r| *r == Read::Timeout));
        assert_eq!(got[49], Read::Eof);
    }

    #[test]
    fn a_slow_zero_read_or_a_byte_resets_the_count() {
        for reset in [(100, 0), (0, 3)] {
            let mut steps = vec![(0, 0); 49];
            steps.push(reset);
            steps.extend(vec![(0, 0); 49]);
            let got = run_reads(steps);
            assert!(got.iter().all(|r| *r != Read::Eof), "{reset:?}");
        }
        assert_eq!(run_reads(vec![(0, 3)]), [Read::Bytes(3)]);
    }
}
