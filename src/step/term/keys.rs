//! Terminal bytes to keys (P12, P24).
//!
//! Rule: one pass over the bytes. A `CSI` (`ESC [ params final`) or `SS3`
//! (`ESC O x`) sequence is consumed whole; only plain `C` and `D` finals are
//! arrows, the rest give nothing. The final byte must be 0x40-0x7e (parameters
//! and intermediates are 0x20-0x3f): any other byte ends the sequence unread
//! and is decoded afresh, so a malformed sequence cannot swallow a Ctrl-C or
//! Enter. `ESC` plus a printable byte (an Alt chord) is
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
                    // The final byte is 0x40-0x7e. Any other byte (a control
                    // byte, a UTF-8 byte) or the end of the bytes stops the
                    // sequence: it is dropped, and that byte is decoded afresh.
                    if let Some(&fin) = bytes.get(end).filter(|b| (0x40..=0x7e).contains(*b)) {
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
                    i += 1;
                    match bytes.get(i) {
                        Some(&fin) if (0x40..=0x7e).contains(&fin) => {
                            match fin {
                                b'C' => keys.push(Key::Right),
                                b'D' => keys.push(Key::Left),
                                _ => {}
                            }
                            i += 1;
                        }
                        // Not a final byte: the sequence is dropped, the byte decoded afresh.
                        _ => {}
                    }
                }
                // An Alt chord: ESC and one printable byte. Any other byte is decoded afresh.
                Some(0x20..=0x7e) => i += 1,
                Some(_) => {}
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
    fn a_malformed_sequence_does_not_swallow_the_next_key() {
        assert_eq!(decode(b"\x1b[1\x03"), [Key::Interrupt]);
        assert_eq!(decode(b"\x1b[\r"), [Key::Enter]);
        assert_eq!(decode(b"\x1b[1;\rn"), [Key::Enter, Key::Char('n')]);
        assert_eq!(decode(b"\x1bO\x03"), [Key::Interrupt]);
        assert_eq!(decode(b"\x1bO\r"), [Key::Enter]);
        assert_eq!(decode(b"\x1b\x03"), [Key::Interrupt]);
        assert_eq!(decode(b"\x1b\r"), [Key::Enter]);
        assert_eq!(decode("\x1b[\u{e9}n".as_bytes()), [Key::Char('n')]);
    }

    #[test]
    fn space_and_tilde_are_characters() {
        assert_eq!(decode(b" ~"), [Key::Char(' '), Key::Char('~')]);
        assert_eq!(decode(b"\x1b "), []);
        assert_eq!(decode(b"\x1b~n"), [Key::Char('n')]);
    }

    #[test]
    fn csi_intermediate_bytes_belong_to_the_sequence() {
        assert_eq!(decode(b"\x1b[ q"), []);
        assert_eq!(decode(b"\x1b[ qn"), [Key::Char('n')]);
        assert_eq!(decode(b"\x1b[1 q"), []);
        assert_eq!(decode(b"\x1b[/Cn"), [Key::Char('n')]);
    }

    #[test]
    fn capitals_are_not_their_lowercase() {
        assert_eq!(
            decode(b"GHJKLghjkl"),
            "GHJKLghjkl".chars().map(Key::Char).collect::<Vec<_>>()
        );
        assert_ne!(decode(b"G"), decode(b"g"));
        assert_ne!(decode(b"H"), decode(b"h"));
        assert_ne!(decode(b"J"), decode(b"j"));
        assert_ne!(decode(b"K"), decode(b"k"));
        assert_ne!(decode(b"L"), decode(b"l"));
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
