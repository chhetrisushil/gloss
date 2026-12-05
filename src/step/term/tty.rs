//! The terminal seam: everything the viewer needs from a terminal, and nothing
//! else touches `stty`, standard input or standard output (D84).

/// The outcome of one read (P3: a read waits at most 0.1 s).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Read {
    /// This many bytes were put at the front of the buffer.
    Bytes(usize),
    /// Nothing arrived within the read timeout.
    Timeout,
    /// The input has ended: the fake returns this when its script runs out, and `StdTerminal`
    /// after 50 quick zero-byte reads in a row (R4).
    Eof,
}

pub trait Terminal {
    /// Standard input and standard output are both a terminal.
    fn is_terminal(&self) -> bool;
    /// The current settings (`stty -g`).
    fn save(&mut self) -> Result<String, String>;
    /// Raw mode (`stty raw -echo min 0 time 1`, P3).
    fn raw(&mut self) -> Result<(), String>;
    /// Puts back the settings `save` returned.
    fn restore(&mut self, saved: &str) -> Result<(), String>;
    /// `(columns, rows)`.
    fn size(&mut self) -> Option<(usize, usize)>;
    /// Reads up to `buf.len()` bytes, waiting at most the read timeout (P3).
    fn read(&mut self, buf: &mut [u8]) -> Result<Read, String>;
    /// Writes every byte to the terminal and flushes.
    fn write(&mut self, bytes: &[u8]) -> Result<(), String>;
    /// Catch SIGHUP, SIGINT and SIGTERM (P25); `uninstall_signals` puts the old handlers back.
    fn install_signals(&mut self) -> Result<(), String>;
    /// The first signal caught since `install_signals`.
    fn pending_signal(&self) -> Option<i32>;
    /// Puts the handlers from before `install_signals` back.
    fn uninstall_signals(&mut self);
}
