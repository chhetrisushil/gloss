//! A recording terminal for tests: it logs the settings calls, keeps what was
//! written and replays a script of inputs.

use std::collections::VecDeque;

use super::tty::{Read, Terminal};

/// One scripted answer to a `read`.
#[doc(hidden)]
pub enum Input {
    Bytes(Vec<u8>),
    Timeout,
    Eof,
    Panic,
}

#[doc(hidden)]
pub struct FakeTerminal {
    pub log: Vec<String>,
    pub written: Vec<u8>,
    pub saved: String,
    pub tty: bool,
    pub size: Option<(usize, usize)>,
    pub input: VecDeque<Input>,
    pub fail_save: bool,
    pub fail_raw: bool,
    pub fail_restore: bool,
    pub fail_write: bool,
    /// `Some(n)`: every `write` after the first `n` fails.
    pub fail_write_after: Option<usize>,
    pub fail_read: bool,
    writes: usize,
    pub fail_install: bool,
    /// `Some((n, sig))`: once `n` reads have been made, `pending_signal` is `sig`.
    pub signal_after: Option<(usize, i32)>,
    /// How many times `read` was called.
    pub reads: usize,
    /// `written.len()` when `restore` was called.
    pub restored_after: Option<usize>,
}

impl FakeTerminal {
    pub fn new() -> Self {
        FakeTerminal {
            log: Vec::new(),
            written: Vec::new(),
            saved: "saved:1".to_string(),
            tty: true,
            size: Some((80, 24)),
            input: VecDeque::new(),
            fail_save: false,
            fail_raw: false,
            fail_restore: false,
            fail_write: false,
            fail_write_after: None,
            fail_read: false,
            writes: 0,
            fail_install: false,
            signal_after: None,
            reads: 0,
            restored_after: None,
        }
    }

    pub fn with_input(mut self, input: Vec<Input>) -> Self {
        self.input = input.into();
        self
    }

    pub fn with_size(mut self, cols: usize, rows: usize) -> Self {
        self.size = Some((cols, rows));
        self
    }
}

impl Default for FakeTerminal {
    fn default() -> Self {
        Self::new()
    }
}

const FAILURE: &str = "fake failure";

impl Terminal for FakeTerminal {
    fn is_terminal(&self) -> bool {
        self.tty
    }

    fn save(&mut self) -> Result<String, String> {
        self.log.push("save".to_string());
        if self.fail_save {
            return Err(FAILURE.to_string());
        }
        Ok(self.saved.clone())
    }

    fn raw(&mut self) -> Result<(), String> {
        self.log.push("raw".to_string());
        if self.fail_raw {
            return Err(FAILURE.to_string());
        }
        Ok(())
    }

    fn restore(&mut self, saved: &str) -> Result<(), String> {
        self.log.push(format!("restore {saved}"));
        self.restored_after = Some(self.written.len());
        if self.fail_restore {
            return Err(FAILURE.to_string());
        }
        Ok(())
    }

    fn size(&mut self) -> Option<(usize, usize)> {
        self.log.push("size".to_string());
        self.size
    }

    fn read(&mut self, buf: &mut [u8]) -> Result<Read, String> {
        self.reads += 1;
        if self.fail_read {
            return Err(FAILURE.to_string());
        }
        match self.input.pop_front() {
            None | Some(Input::Eof) => Ok(Read::Eof),
            Some(Input::Timeout) => Ok(Read::Timeout),
            Some(Input::Panic) => panic!("fake terminal panic"),
            Some(Input::Bytes(bytes)) => {
                let n = bytes.len().min(buf.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                Ok(Read::Bytes(n))
            }
        }
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.writes += 1;
        if self.fail_write || self.fail_write_after.is_some_and(|n| self.writes > n) {
            return Err(FAILURE.to_string());
        }
        self.written.extend_from_slice(bytes);
        Ok(())
    }

    fn install_signals(&mut self) -> Result<(), String> {
        self.log.push("install signals".to_string());
        if self.fail_install {
            return Err(FAILURE.to_string());
        }
        Ok(())
    }

    fn pending_signal(&self) -> Option<i32> {
        match self.signal_after {
            Some((n, sig)) if self.reads >= n => Some(sig),
            _ => None,
        }
    }

    fn uninstall_signals(&mut self) {
        self.log.push("uninstall signals".to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fake_logs_calls_and_replays_its_script() {
        let mut t = FakeTerminal::new()
            .with_size(100, 30)
            .with_input(vec![Input::Bytes(b"nq".to_vec()), Input::Timeout]);
        assert_eq!(t.save().unwrap(), "saved:1");
        t.raw().unwrap();
        assert_eq!(t.size(), Some((100, 30)));
        let mut buf = [0u8; 8];
        assert_eq!(t.read(&mut buf).unwrap(), Read::Bytes(2));
        assert_eq!(&buf[..2], b"nq");
        assert_eq!(t.read(&mut buf).unwrap(), Read::Timeout);
        assert_eq!(t.read(&mut buf).unwrap(), Read::Eof); // the script ran out
        t.restore("saved:1").unwrap();
        assert_eq!(t.log, ["save", "raw", "size", "restore saved:1"]);
        assert_eq!(t.restored_after, Some(0));
    }

    #[test]
    fn restored_after_counts_the_bytes_written_before_the_restore() {
        let mut t = FakeTerminal::new();
        t.write(b"abc").unwrap();
        t.restore("saved:1").unwrap();
        t.write(b"de").unwrap();
        assert_eq!(t.restored_after, Some(3));
        assert_eq!(t.written, b"abcde");
    }

    #[test]
    fn failure_switches_fail_only_their_call() {
        let mut t = FakeTerminal::new();
        t.fail_save = true;
        assert_eq!(t.save(), Err("fake failure".to_string()));
        assert!(t.raw().is_ok());
        let mut t = FakeTerminal::new();
        t.fail_raw = true;
        assert!(t.save().is_ok());
        assert_eq!(t.raw(), Err("fake failure".to_string()));
        assert!(t.restore("saved:1").is_ok());
        let mut t = FakeTerminal::new();
        t.fail_restore = true;
        assert!(t.raw().is_ok());
        assert_eq!(t.restore("saved:1"), Err("fake failure".to_string()));
        let mut t = FakeTerminal::new();
        t.fail_write = true;
        assert_eq!(t.write(b"x"), Err("fake failure".to_string()));
        assert!(t.written.is_empty());
        let mut t = FakeTerminal::new();
        t.write(b"ab").unwrap();
        assert_eq!(t.written, b"ab");
    }

    #[test]
    fn the_fake_logs_signals_and_counts_reads_for_signal_after() {
        let mut t = FakeTerminal::new();
        t.signal_after = Some((2, 15));
        t.install_signals().unwrap();
        let mut buf = [0u8; 4];
        assert_eq!(t.pending_signal(), None);
        let _ = t.read(&mut buf);
        assert_eq!(t.pending_signal(), None);
        let _ = t.read(&mut buf);
        assert_eq!((t.reads, t.pending_signal()), (2, Some(15)));
        t.uninstall_signals();
        assert_eq!(t.log, ["install signals", "uninstall signals"]);
        let mut t = FakeTerminal::new();
        t.fail_install = true;
        assert_eq!(t.install_signals(), Err("fake failure".to_string()));
    }

    #[test]
    #[should_panic(expected = "fake terminal panic")]
    fn a_panic_input_panics_on_read() {
        let mut t = FakeTerminal::new().with_input(vec![Input::Panic]);
        let mut buf = [0u8; 4];
        let _ = t.read(&mut buf);
    }
}
