//! Terminal bytes to keys (P12, P24).
//!
//! Rule: one pass over the bytes. A `CSI` (`ESC [ params final`) or `SS3`
//! (`ESC O x`) sequence is consumed whole; only plain `C` and `D` finals are
//! arrows, the rest give nothing. `ESC` plus any other byte (an Alt chord) is
//! consumed as one unknown key and gives nothing; `ESC ESC` is `Esc` followed by
//! whatever the second `ESC` starts. A lone `ESC` at the end of a read is `Esc`.
//! A sequence cut off by the end of the bytes is dropped (a lost key, never a
//! wrong one). A UTF-8 character is skipped whole, not as separate garbage bytes.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Right,
    Left,
    Char(char),
    Enter,
    Esc,
    Backspace,
    Tab,
    Interrupt,
}

pub fn decode(bytes: &[u8]) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        match b {
            0x20..=0x7e => keys.push(Key::Char(b as char)),
            0x0d | 0x0a => keys.push(Key::Enter),
            0x09 => keys.push(Key::Tab),
            0x7f | 0x08 => keys.push(Key::Backspace),
            0x03 | 0x04 => keys.push(Key::Interrupt),
            0x1b => match bytes.get(i) {
                None => keys.push(Key::Esc),
                Some(0x1b) => keys.push(Key::Esc),
                Some(b'[') => {
                    let start = i + 1;
                    let mut end = start;
                    while end < bytes.len() && (0x20..=0x3f).contains(&bytes[end]) {
                        end += 1;
                    }
                    // No final byte: truncated, dropped.
                    if let Some(&fin) = bytes.get(end) {
                        if end == start {
                            match fin {
                                b'C' => keys.push(Key::Right),
                                b'D' => keys.push(Key::Left),
                                _ => {}
                            }
                        }
                        end += 1;
                    }
                    i = end;
                }
                Some(b'O') => {
                    match bytes.get(i + 1) {
                        Some(b'C') => keys.push(Key::Right),
                        Some(b'D') => keys.push(Key::Left),
                        _ => {}
                    }
                    i = (i + 2).min(bytes.len());
                }
                Some(_) => i += 1,
            },
            // Other control bytes and every byte of a UTF-8 character give nothing.
            _ => {}
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_keys_and_arrows() {
        assert_eq!(
            decode(b"nbq"),
            [Key::Char('n'), Key::Char('b'), Key::Char('q')]
        );
        assert_eq!(decode(b"\x1b[C\x1b[D"), [Key::Right, Key::Left]);
        assert_eq!(decode(b"\x1bOC\x1bOD"), [Key::Right, Key::Left]);
    }

    #[test]
    fn other_sequences_are_swallowed_whole() {
        assert_eq!(decode(b"\x1b[A"), []);
        assert_eq!(decode(b"\x1b[1;5C"), []);
        assert_eq!(decode(b"\x1b[15~n"), [Key::Char('n')]);
        assert_eq!(decode(b"\x1b[3~"), []);
        assert_eq!(decode(b"\x1bOPn"), [Key::Char('n')]);
    }

    #[test]
    fn a_lone_escape_is_esc_and_control_bytes_have_names() {
        assert_eq!(decode(b"\x1b"), [Key::Esc]);
        assert_eq!(decode(b"n\x1b"), [Key::Char('n'), Key::Esc]);
        assert_eq!(
            decode(b"\r\n\t\x7f\x08\x03\x04"),
            [
                Key::Enter,
                Key::Enter,
                Key::Tab,
                Key::Backspace,
                Key::Backspace,
                Key::Interrupt,
                Key::Interrupt
            ]
        );
    }

    #[test]
    fn escape_before_another_byte() {
        assert_eq!(decode(b"\x1bxn"), [Key::Char('n')]);
        assert_eq!(decode(b"\x1b\x1b[C"), [Key::Esc, Key::Right]);
    }

    #[test]
    fn non_ascii_and_unknown_bytes_give_nothing() {
        assert_eq!(decode("é→😀x".as_bytes()), [Key::Char('x')]);
        assert_eq!(decode(&[0x00, 0x01, 0xff]), []);
    }

    #[test]
    fn a_truncated_sequence_gives_nothing_and_does_not_panic() {
        for cut in 1..6 {
            assert_eq!(
                decode(&b"\x1b[1;5C"[..cut]),
                if cut == 1 { vec![Key::Esc] } else { vec![] }
            );
        }
        assert_eq!(decode(b"\x1bO"), []);
        assert_eq!(decode(b"\x1b[1;5Cn"), [Key::Char('n')]);
    }
}
