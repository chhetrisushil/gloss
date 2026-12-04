//! The terminal seam: everything the viewer needs from a terminal, and nothing
//! else touches `stty`, standard input or standard output (D84).

/// The outcome of one read (P3: a read waits at most 0.1 s).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Read {
    /// This many bytes were put at the front of the buffer.
    Bytes(usize),
    /// Nothing arrived within the read timeout.
    Timeout,
    /// The input has ended (only the fake returns this; P3).
    Eof,
}

pub trait Terminal {
    /// Standard input and standard output are both a terminal.
    fn is_terminal(&self) -> bool;
    /// The current settings (`stty -g`).
    fn save(&mut self) -> Result<String, String>;
    /// Raw mode (`stty raw -echo min 0 time 1`, P3).
    fn raw(&mut self) -> Result<(), String>;
    fn restore(&mut self, saved: &str) -> Result<(), String>;
    /// `(columns, rows)`.
    fn size(&mut self) -> Option<(usize, usize)>;
    fn read(&mut self, buf: &mut [u8]) -> Result<Read, String>;
    fn write(&mut self, bytes: &[u8]) -> Result<(), String>;
}
