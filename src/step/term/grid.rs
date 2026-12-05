//! The screen grid every terminal panel draws into (P6, P7, P8).
//!
//! Program text, `show` output and trace values are untrusted. They enter the
//! grid only through `Grid::put` and `Grid::fill` (and what is built on them),
//! which clean every character with [`clean`]; a `Cell` never holds a control,
//! bidirectional or invisible character, so nothing downstream can drive the
//! user's terminal with it. Later code must not add another way to set `ch`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Plain,
    Reverse,
    Dim,
    Heading,
    Fail,
    Answer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub style: Style,
}

/// `(col, row, width, height)` (P8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub col: usize,
    pub row: usize,
    pub w: usize,
    pub h: usize,
}

pub struct Grid {
    w: usize,
    h: usize,
    cells: Vec<Cell>,
}
/// The SGR for a style (P7); without colour the colours go, bold, dim and
/// reverse stay.
fn sgr(style: Style, colour: bool) -> &'static str {
    match (style, colour) {
        (Style::Plain, _) | (Style::Answer, false) => "",
        (Style::Reverse, _) => "\x1b[7m",
        (Style::Dim, _) => "\x1b[2m",
        (Style::Heading, true) => "\x1b[1;36m",
        (Style::Fail, true) => "\x1b[1;31m",
        (Style::Heading | Style::Fail, false) => "\x1b[1m",
        (Style::Answer, true) => "\x1b[33m",
    }
}

/// Every Bidi_Control, Cf, Zl and Zp character (P6 as amended by R8), as
/// ranges so that no Unicode table is needed. Combining marks and variation
/// selectors are not here (the known limit, Q8).
const INVISIBLE: [(char, char); 21] = [
    ('\u{ad}', '\u{ad}'),
    ('\u{600}', '\u{605}'),
    ('\u{61c}', '\u{61c}'),
    ('\u{6dd}', '\u{6dd}'),
    ('\u{70f}', '\u{70f}'),
    ('\u{890}', '\u{891}'),
    ('\u{8e2}', '\u{8e2}'),
    ('\u{180e}', '\u{180e}'),
    ('\u{200b}', '\u{200f}'),
    ('\u{2028}', '\u{202e}'),
    ('\u{2060}', '\u{2064}'),
    ('\u{2066}', '\u{206f}'),
    ('\u{feff}', '\u{feff}'),
    ('\u{fff9}', '\u{fffb}'),
    ('\u{110bd}', '\u{110bd}'),
    ('\u{110cd}', '\u{110cd}'),
    ('\u{13430}', '\u{1343f}'),
    ('\u{1bca0}', '\u{1bca3}'),
    ('\u{1d173}', '\u{1d17a}'),
    ('\u{e0001}', '\u{e0001}'),
    ('\u{e0020}', '\u{e007f}'),
];

/// What a character becomes on the screen (P6, R8): control characters (C0,
/// `DEL` and C1) and the invisible and bidirectional format characters become
/// `·`; a tab becomes one space; everything else is itself.
pub fn clean(c: char) -> char {
    if c == '\t' {
        ' '
    } else if c.is_control() || INVISIBLE.iter().any(|&(lo, hi)| lo <= c && c <= hi) {
        '\u{b7}'
    } else {
        c
    }
}

/// Whether `c` surely takes one column: ASCII, Latin, general punctuation, arrows, box
/// drawing, blocks and shapes. Anything else (East Asian wide, combining marks, ...) may not.
fn one_column(c: char) -> bool {
    matches!(c as u32, 0..=0x2ff | 0x2000..=0x206f | 0x2190..=0x25ff)
}

impl Grid {
    /// All plain spaces.
    pub fn new(w: usize, h: usize) -> Grid {
        let blank = Cell {
            ch: ' ',
            style: Style::Plain,
        };
        Grid {
            w,
            h,
            cells: vec![blank; w.checked_mul(h).expect("the grid size fits in memory")],
        }
    }

    pub fn width(&self) -> usize {
        self.w
    }

    pub fn height(&self) -> usize {
        self.h
    }

    /// A cell outside the grid reads as a plain space.
    pub fn cell(&self, col: usize, row: usize) -> Cell {
        if col < self.w && row < self.h {
            self.cells[row * self.w + col]
        } else {
            Cell {
                ch: ' ',
                style: Style::Plain,
            }
        }
    }

    /// Write cleaned `text` from `(col, row)`; clipped at the right edge and
    /// below. Returns the cells written.
    pub fn put(&mut self, col: usize, row: usize, text: &str, style: Style) -> usize {
        if row >= self.h || col >= self.w {
            return 0;
        }
        let mut written = 0;
        for (i, c) in text.chars().take(self.w - col).enumerate() {
            self.cells[row * self.w + col + i] = Cell {
                ch: clean(c),
                style,
            };
            written = i + 1;
        }
        written
    }

    /// The columns and rows of `r` that lie on the grid.
    fn clip(&self, r: Rect) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let cols = r.col.min(self.w)..r.col.saturating_add(r.w).min(self.w);
        let rows = r.row.min(self.h)..r.row.saturating_add(r.h).min(self.h);
        (cols, rows)
    }

    /// Write `text` on grid row `row` inside `r` (as far as `r` is on the
    /// grid), cut with `…` when longer than that; nothing is written outside.
    pub fn put_clipped(&mut self, r: Rect, row: usize, text: &str, style: Style) {
        let (cols, rows) = self.clip(r);
        let room = cols.len();
        if room == 0 || !rows.contains(&row) {
            return;
        }
        if text.chars().count() <= room {
            self.put(cols.start, row, text, style);
        } else {
            let head: String = text
                .chars()
                .take(room - 1)
                .chain(Some('\u{2026}'))
                .collect();
            self.put(cols.start, row, &head, style);
        }
    }

    /// Set every cell of `r` (clipped to the grid) to `ch`.
    pub fn fill(&mut self, r: Rect, ch: char, style: Style) {
        let ch = clean(ch);
        let (cols, rows) = self.clip(r);
        for row in rows {
            for col in cols.clone() {
                self.cells[row * self.w + col] = Cell { ch, style };
            }
        }
    }

    /// Change the style of `r` and keep the characters.
    pub fn restyle(&mut self, r: Rect, style: Style) {
        let (cols, rows) = self.clip(r);
        for row in rows {
            for col in cols.clone() {
                self.cells[row * self.w + col].style = style;
            }
        }
    }

    /// The grid as terminal bytes: per row `ESC [ row;1 H`, then per run of
    /// equal style `ESC [ 0 m`, the style's SGR (P7) and the cells' characters;
    /// last `ESC [ 0 m`. After a cell that may not take one column (`one_column`) the
    /// cursor move `ESC [ row;col H` is repeated for the next cell. Those are the only escapes written; every other byte
    /// is a cell's character, which `put` cleaned. No `\n`, no `\r`.
    /// `colour == false` is `NO_COLOR`.
    pub fn ansi(&self, colour: bool) -> Vec<u8> {
        let mut out = String::new();
        for row in 0..self.h {
            out.push_str(&format!("\x1b[{};1H", row + 1));
            let cells = &self.cells[row * self.w..(row + 1) * self.w];
            let mut prev = None;
            // After a character that may not take one column the cursor is put back on
            // its cell, so the damage of a wide or zero-width character is one cell (M2).
            let mut resync = None;
            for (col, cell) in cells.iter().enumerate() {
                if let Some(at) = resync.take() {
                    out.push_str(&format!("\x1b[{};{}H", row + 1, at + 1));
                }
                if prev != Some(cell.style) {
                    out.push_str("\x1b[0m");
                    out.push_str(sgr(cell.style, colour));
                    prev = Some(cell.style);
                }
                debug_assert_eq!(
                    clean(cell.ch),
                    cell.ch,
                    "a cell holds an uncleaned character"
                );
                out.push(cell.ch);
                if !one_column(cell.ch) && col + 1 < self.w {
                    resync = Some(col + 1);
                }
            }
        }
        out.push_str("\x1b[0m");
        out.into_bytes()
    }

    /// Rows right-trimmed of spaces, each ending with `\n`.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for row in 0..self.h {
            let line: String = (0..self.w)
                .map(|c| self.cells[row * self.w + c].ch)
                .collect();
            out.push_str(line.trim_end_matches(' '));
            out.push('\n');
        }
        out
    }
}

/// Check that `bytes` holds only what the viewer may write (P6, R8): UTF-8 in
/// which every escape is exactly `ESC [ r ; c H` (digits), `ESC [ 2 J`,
/// `ESC [ ? 1049 | 25 | 7 h` or `l`, or `ESC [ <sgr> m` (empty, or `0 1 2 7 31
/// 33 36` joined by `;`), and every other character is printable: no C0
/// control, `DEL`, C1 control (so no 8-bit CSI), and none of the invisible or
/// bidirectional characters of P6. It does not call `clean`, so it stays an
/// independent oracle. Used by the unit tests here and by the integration sweep.
#[doc(hidden)]
pub fn only_known_escapes(bytes: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("not UTF-8: {e}"))?;
    let mut chars = text.chars().enumerate();
    while let Some((at, c)) = chars.next() {
        if c != '\u{1b}' {
            if !printable(c) {
                return Err(format!("character {c:?} at {at} would drive the terminal"));
            }
            continue;
        }
        if !matches!(chars.next(), Some((_, '['))) {
            return Err(format!("escape at {at} is not followed by `[`"));
        }
        let mut params = String::new();
        let last = loop {
            match chars.next() {
                Some((_, p @ ('0'..='9' | ';' | '?'))) => params.push(p),
                Some((_, f @ ('H' | 'J' | 'h' | 'l' | 'm'))) => break f,
                Some((i, other)) => {
                    return Err(format!("escape at {at}: unexpected {other:?} at {i}"));
                }
                None => return Err(format!("escape at {at} is cut short")),
            }
        };
        let known = match last {
            'H' => matches!(params.split_once(';'), Some((r, c)) if digits(r) && digits(c)),
            'J' => params == "2",
            'h' | 'l' => matches!(params.as_str(), "?1049" | "?25" | "?7"),
            _ => {
                params.is_empty()
                    || params
                        .split(';')
                        .all(|p| matches!(p, "0" | "1" | "2" | "7" | "31" | "33" | "36"))
            }
        };
        if !known {
            return Err(format!(
                "escape at {at}: `ESC [ {params} {last}` is not one the viewer writes"
            ));
        }
    }
    Ok(())
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// A character that may appear in output as itself. Written out apart from
/// `clean` and `INVISIBLE` on purpose (the checker is the oracle for them).
fn printable(c: char) -> bool {
    !matches!(c as u32,
        0..=0x1f | 0x7f..=0x9f | 0xad | 0x600..=0x605 | 0x61c | 0x6dd | 0x70f | 0x890..=0x891
        | 0x8e2 | 0x180e | 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x2064
        | 0x2066..=0x206f | 0xfeff | 0xfff9..=0xfffb | 0x110bd | 0x110cd | 0x13430..=0x1343f
        | 0x1bca0..=0x1bca3 | 0x1d173..=0x1d17a | 0xe0001 | 0xe0020..=0xe007f)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small terminal: cursor moves set the position, a wide character takes two columns,
    /// a combining mark none. Returns the character at each `(row, col)` it ends up on.
    fn screen_of(bytes: &[u8]) -> std::collections::BTreeMap<(usize, usize), char> {
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        let mut at = (1usize, 1usize);
        let mut out = std::collections::BTreeMap::new();
        let mut rest = text.as_str();
        while let Some(c) = rest.chars().next() {
            if c == '\u{1b}' {
                let end = rest.find(|c: char| c.is_ascii_alphabetic()).unwrap();
                let seq = &rest[2..end];
                if rest[..=end].ends_with('H') {
                    let (r, col) = seq.split_once(';').unwrap();
                    at = (r.parse().unwrap(), col.parse().unwrap());
                }
                rest = &rest[end + 1..];
                continue;
            }
            let width = match c as u32 {
                0x300..=0x36f => 0,
                0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xff00..=0xff60 => 2,
                _ => 1,
            };
            out.insert(at, c);
            at.1 += width;
            rest = &rest[c.len_utf8()..];
        }
        out
    }

    #[test]
    fn wide_characters_do_not_move_the_cells_after_them() {
        use super::super::screen::status_line;
        let caption = "漢".repeat(30);
        for playing in [None, Some(5)] {
            let mut g = Grid::new(80, 3);
            let line = status_line(80, 3, 9, &caption, playing);
            g.put(0, 0, &line, Style::Plain);
            g.put(0, 1, "漢字abc", Style::Plain);
            g.put(0, 2, "e\u{301}xy", Style::Plain);
            let bytes = g.ansi(false);
            assert_eq!(only_known_escapes(&bytes), Ok(()));
            let screen = screen_of(&bytes);
            let state = playing.map_or("paused".to_string(), |s| format!("playing x{s}"));
            let want = format!(" | {state}");
            // The cell column the state starts at in the line (one-based on the screen).
            let first = line
                .rfind(" | ")
                .map(|b| line[..b].chars().count())
                .unwrap()
                + 1;
            for (i, ch) in want.chars().enumerate() {
                assert_eq!(screen[&(1, first + i)], ch, "status column {}", first + i);
            }
            // The row after a wide character stays on its own cells.
            assert_eq!([3, 4, 5].map(|c| screen[&(2, c)]), ['a', 'b', 'c']);
            assert_eq!([screen[&(3, 3)], screen[&(3, 4)]], ['x', 'y']);
        }
    }

    #[test]
    fn a_row_of_narrow_characters_has_one_cursor_move() {
        let mut g = Grid::new(20, 1);
        g.put(0, 0, "┌─ title … ─┐ é ▶", Style::Plain);
        let text = String::from_utf8(g.ansi(false)).unwrap();
        assert_eq!(text.matches("H").count(), 1);
    }

    #[test]
    fn control_characters_never_reach_the_screen() {
        let mut g = Grid::new(40, 1);
        g.put(
            0,
            0,
            "a\u{1b}[2Jb\u{7}\u{9b}c\u{202e}d\r\n\te",
            Style::Plain,
        );
        assert_eq!(g.text(), "a·[2Jb··c·d·· e\n");
    }

    #[test]
    fn every_control_character_is_replaced_and_a_tab_is_a_space() {
        let mut bad: Vec<char> = (0u32..0x20).filter_map(char::from_u32).collect();
        bad.retain(|&c| c != '\t');
        bad.push('\u{7f}');
        bad.extend('\u{80}'..='\u{9f}');
        for c in bad {
            assert_eq!(clean(c), '·', "U+{:04X}", c as u32);
        }
        assert_eq!(clean('\t'), ' ');
        for c in ['a', ' ', '~', 'é', '→', '…', '日', '\u{a0}', '\u{202f}'] {
            assert_eq!(clean(c), c);
        }
    }

    /// One test per range of R8: every code point in `lo..=hi` is cleaned and
    /// the code points just outside it (which are in no other range) are kept.
    macro_rules! range_is_cleaned {
        ($name:ident, $lo:expr, $hi:expr) => {
            #[test]
            fn $name() {
                let (lo, hi) = ($lo as u32, $hi as u32);
                for u in lo..=hi {
                    let c = char::from_u32(u).unwrap();
                    assert_eq!(clean(c), '·', "U+{u:04X}");
                }
                for u in [lo - 1, hi + 1] {
                    let c = char::from_u32(u).unwrap();
                    assert_eq!(clean(c), c, "neighbour U+{u:04X}");
                }
            }
        };
    }
    range_is_cleaned!(soft_hyphen, '\u{ad}', '\u{ad}');
    range_is_cleaned!(arabic_number_signs, '\u{600}', '\u{605}');
    range_is_cleaned!(arabic_letter_mark, '\u{61c}', '\u{61c}');
    range_is_cleaned!(arabic_end_of_ayah, '\u{6dd}', '\u{6dd}');
    range_is_cleaned!(syriac_abbreviation_mark, '\u{70f}', '\u{70f}');
    range_is_cleaned!(arabic_pound_marks, '\u{890}', '\u{891}');
    range_is_cleaned!(arabic_disputed_end_of_ayah, '\u{8e2}', '\u{8e2}');
    range_is_cleaned!(mongolian_vowel_separator, '\u{180e}', '\u{180e}');
    range_is_cleaned!(zero_width_and_marks, '\u{200b}', '\u{200f}');
    range_is_cleaned!(separators_and_embeddings, '\u{2028}', '\u{202e}');
    range_is_cleaned!(word_joiner_and_invisible_operators, '\u{2060}', '\u{2064}');
    range_is_cleaned!(isolates_and_deprecated_shaping, '\u{2066}', '\u{206f}');
    range_is_cleaned!(byte_order_mark, '\u{feff}', '\u{feff}');
    range_is_cleaned!(interlinear_annotation, '\u{fff9}', '\u{fffb}');
    range_is_cleaned!(kaithi_number_sign, '\u{110bd}', '\u{110bd}');
    range_is_cleaned!(kaithi_number_sign_above, '\u{110cd}', '\u{110cd}');
    range_is_cleaned!(egyptian_format_controls, '\u{13430}', '\u{1343f}');
    range_is_cleaned!(shorthand_format_controls, '\u{1bca0}', '\u{1bca3}');
    range_is_cleaned!(musical_format_controls, '\u{1d173}', '\u{1d17a}');
    range_is_cleaned!(language_tag, '\u{e0001}', '\u{e0001}');
    range_is_cleaned!(tag_characters, '\u{e0020}', '\u{e007f}');

    #[test]
    fn put_clips_at_the_edges_and_reports_the_cells_written() {
        let mut g = Grid::new(40, 2);
        assert_eq!(g.put(38, 0, "abcdef", Style::Plain), 2);
        assert_eq!(g.put(0, 2, "abc", Style::Plain), 0);
        assert_eq!(g.put(40, 0, "abc", Style::Plain), 0);
        assert_eq!(g.cell(39, 0).ch, 'b');
        assert_eq!(g.cell(0, 1).ch, ' ');
    }

    #[test]
    fn text_trims_trailing_spaces_and_ends_with_a_newline() {
        assert_eq!(Grid::new(3, 2).text(), "\n\n");
        let mut g = Grid::new(5, 1);
        g.put(0, 0, "a b", Style::Plain);
        assert_eq!(g.text(), "a b\n");
    }

    #[test]
    fn fill_cleans_too() {
        let mut g = Grid::new(3, 1);
        g.fill(
            Rect {
                col: 0,
                row: 0,
                w: 3,
                h: 1,
            },
            '\u{1b}',
            Style::Plain,
        );
        assert_eq!(g.text(), "···\n");
    }

    #[test]
    fn put_clipped_cuts_with_an_ellipsis_inside_its_rect() {
        let r = |w| Rect {
            col: 1,
            row: 1,
            w,
            h: 1,
        };
        let mut g = Grid::new(10, 3);
        g.put_clipped(r(6), 1, "abcdefghij", Style::Plain);
        assert_eq!(g.text(), "\n abcde…\n\n");
        let mut g = Grid::new(10, 3);
        g.put_clipped(r(6), 1, "abcdef", Style::Plain);
        assert_eq!(g.text(), "\n abcdef\n\n");
        let mut g = Grid::new(10, 3);
        g.put_clipped(r(1), 1, "abc", Style::Plain);
        assert_eq!(g.text(), "\n …\n\n");
        let mut g = Grid::new(10, 3);
        g.put_clipped(r(0), 1, "abc", Style::Plain);
        g.put_clipped(r(6), 0, "abc", Style::Plain);
        g.put_clipped(r(6), 2, "abc", Style::Plain);
        assert_eq!(g.text(), "\n\n\n");
    }

    #[test]
    fn put_clipped_stays_inside_a_rect_that_overhangs_the_grid() {
        let mut g = Grid::new(4, 1);
        g.put_clipped(
            Rect {
                col: 2,
                row: 0,
                w: 9,
                h: 1,
            },
            0,
            "abcdefghij",
            Style::Plain,
        );
        assert_eq!(g.text(), "  a…\n");
        // A rect wholly off the grid, and one whose end overflows, write nothing.
        let mut g = Grid::new(4, 1);
        let r = Rect {
            col: 9,
            row: 0,
            w: 3,
            h: 1,
        };
        g.put_clipped(r, 0, "abc", Style::Plain);
        let r = Rect {
            col: 1,
            row: 0,
            w: usize::MAX,
            h: usize::MAX,
        };
        g.put_clipped(r, 0, "xyzzy", Style::Plain);
        assert_eq!(g.text(), " xy…\n");
    }

    #[test]
    fn fill_and_restyle_stop_at_the_right_edge_and_leave_the_next_row_alone() {
        let wide = Rect {
            col: 2,
            row: 0,
            w: usize::MAX,
            h: usize::MAX,
        };
        let mut g = Grid::new(4, 2);
        g.fill(wide, 'x', Style::Dim);
        assert_eq!(g.text(), "  xx\n  xx\n");
        let mut g = Grid::new(4, 2);
        g.put(0, 0, "abcd", Style::Plain);
        g.put(0, 1, "efgh", Style::Plain);
        g.restyle(
            Rect {
                col: 3,
                row: 0,
                w: 9,
                h: 1,
            },
            Style::Reverse,
        );
        assert_eq!(g.cell(3, 0).style, Style::Reverse);
        assert_eq!(g.cell(0, 1).style, Style::Plain);
        assert_eq!(g.cell(1, 1).style, Style::Plain);
    }

    #[test]
    fn restyle_keeps_the_characters_and_changes_only_the_style() {
        let mut g = Grid::new(4, 1);
        g.put(0, 0, "abcd", Style::Plain);
        g.restyle(
            Rect {
                col: 1,
                row: 0,
                w: 2,
                h: 5,
            },
            Style::Reverse,
        );
        assert_eq!(g.text(), "abcd\n");
        let styles: Vec<Style> = (0..4).map(|c| g.cell(c, 0).style).collect();
        assert_eq!(
            styles,
            [Style::Plain, Style::Reverse, Style::Reverse, Style::Plain]
        );
    }

    #[test]
    fn the_only_escapes_in_the_output_are_the_ones_the_viewer_writes() {
        let mut g = Grid::new(30, 2);
        g.put(0, 0, "\u{1b}]0;title\u{7}\u{1b}[31mred", Style::Reverse);
        g.put(0, 1, "x\u{9b}31m", Style::Answer);
        assert_eq!(only_known_escapes(&g.ansi(true)), Ok(()));
        assert_eq!(only_known_escapes(&g.ansi(false)), Ok(()));
    }

    #[test]
    fn the_checker_itself_rejects_what_the_viewer_never_writes() {
        assert!(only_known_escapes(b"\x1b]0;x\x07").is_err());
        assert!(only_known_escapes(b"\x1b").is_err());
        assert!(only_known_escapes(b"\x1b[").is_err());
        assert!(only_known_escapes(b"\x1b[2").is_err());
        assert!(only_known_escapes(b"\x1b[3A").is_err());
        assert!(only_known_escapes(b"\x1b[3\x07m").is_err());
        assert!(only_known_escapes(b"a\x07b").is_err());
        assert!(only_known_escapes(b"a\nb").is_err());
        assert!(only_known_escapes(b"a\rb").is_err());
        assert!(only_known_escapes(b"a\tb").is_err());
        assert!(only_known_escapes("a\u{9b}b".as_bytes()).is_err());
        assert!(only_known_escapes("a\u{202e}b".as_bytes()).is_err());
        assert!(only_known_escapes("a\u{feff}b".as_bytes()).is_err());
        assert!(only_known_escapes(b"a\xffb").is_err());
        for ok in [
            "\x1b[2J",
            "\x1b[1;1H",
            "\x1b[0m",
            "\x1b[?25l",
            "\x1b[?1049h",
            "é·…",
        ] {
            assert_eq!(only_known_escapes(ok.as_bytes()), Ok(()), "{ok:?}");
        }
    }

    #[test]
    fn hostile_text_never_reaches_the_output_raw() {
        let hostile = [
            "\u{1b}[2J",
            "\u{1b}]0;title\u{7}",
            "\u{9b}2J",
            "\u{9d}0;t\u{9c}",
            "a\rb",
            "a\nb",
            "\u{7}",
            "\u{202e}rtl\u{202c}",
            "\u{2066}x\u{2069}",
            "z\u{200b}w\u{200d}v",
            "\u{feff}bom",
            "tab\there",
            "\u{0}\u{8}\u{7f}",
        ];
        for style in [Style::Plain, Style::Reverse, Style::Heading, Style::Answer] {
            for colour in [true, false] {
                let mut g = Grid::new(40, hostile.len());
                for (row, text) in hostile.iter().enumerate() {
                    g.put(0, row, text, style);
                }
                let out = g.ansi(colour);
                assert_eq!(only_known_escapes(&out), Ok(()), "{style:?} {colour}");
                let s = String::from_utf8(out).unwrap();
                for raw in [
                    '\u{7}', '\r', '\n', '\t', '\u{9b}', '\u{202e}', '\u{200b}', '\u{feff}',
                ] {
                    assert!(!s.contains(raw), "{raw:?} {style:?} {colour}");
                }
                // Every ESC is the start of an `ESC [ ... final` the writer chose:
                // none of the hostile text's `ESC ]` or `ESC [31m` survives.
                assert!(!s.contains("\u{1b}]") && !s.contains("\u{1b}[31m"));
                assert!(s.contains("·[2J") && s.contains("·]0;title·"));
            }
        }
    }

    #[test]
    fn ansi_output_is_exact_for_a_small_grid() {
        let mut g = Grid::new(3, 2);
        g.put(0, 0, "a\u{1b}b", Style::Reverse);
        g.put(0, 1, "xy", Style::Plain);
        assert_eq!(
            String::from_utf8(g.ansi(true)).unwrap(),
            "\x1b[1;1H\x1b[0m\x1b[7ma·b\x1b[2;1H\x1b[0mxy \x1b[0m"
        );
    }

    #[test]
    fn reverse_survives_no_colour_and_colours_do_not() {
        let mut g = Grid::new(10, 1);
        g.put(0, 0, "a", Style::Reverse);
        g.put(1, 0, "b", Style::Heading);
        g.put(2, 0, "c", Style::Fail);
        g.put(3, 0, "d", Style::Answer);
        g.put(4, 0, "e", Style::Dim);
        let on = String::from_utf8(g.ansi(true)).unwrap();
        let off = String::from_utf8(g.ansi(false)).unwrap();
        for sgr in ["\x1b[7m", "\x1b[1;36m", "\x1b[1;31m", "\x1b[33m", "\x1b[2m"] {
            assert!(on.contains(sgr), "{sgr}");
        }
        assert!(off.contains("\x1b[7m") && off.contains("\x1b[2m") && off.contains("\x1b[1m"));
        for colour in ["\x1b[1;36m", "\x1b[1;31m", "\x1b[33m"] {
            assert!(!off.contains(colour), "{colour}");
        }
        // Answer is plain without colour: no SGR between `d` and `e`.
        assert!(off.contains("\x1b[0md\x1b[0m\x1b[2me"));
    }

    #[test]
    fn heading_and_fail_are_each_bold_without_colour() {
        let mut g = Grid::new(4, 1);
        g.put(0, 0, "b", Style::Heading);
        g.put(1, 0, "c", Style::Fail);
        let off = String::from_utf8(g.ansi(false)).unwrap();
        assert!(off.contains("\x1b[0m\x1b[1mb"), "{off:?}");
        assert!(off.contains("\x1b[0m\x1b[1mc"), "{off:?}");
    }

    #[test]
    fn the_checker_accepts_exactly_what_the_viewer_writes() {
        use super::super::session::{ENTER, LEAVE};
        for ok in [
            "\x1b[1;1H",
            "\x1b[24;80H",
            "\x1b[2J",
            "\x1b[?1049h",
            "\x1b[?1049l",
            "\x1b[?25h",
            "\x1b[?25l",
            "\x1b[?7h",
            "\x1b[?7l",
            "\x1b[m",
            "\x1b[0m",
            "\x1b[7m",
            "\x1b[2m",
            "\x1b[1m",
            "\x1b[33m",
            "\x1b[1;36m",
            "\x1b[1;31m",
            "\x1b[0;1;2;7;31;33;36m",
            "é·…日 ~",
            ENTER,
            LEAVE,
        ] {
            assert_eq!(only_known_escapes(ok.as_bytes()), Ok(()), "{ok:?}");
        }
    }

    #[test]
    fn the_checker_rejects_modes_erasures_and_malformed_escapes() {
        for bad in [
            "\x1b[2h",
            "\x1b[4h",
            "\x1b[12l",
            "\x1b[20h",
            "\x1b[3J",
            "\x1b[J",
            "\x1b[0J",
            "\x1b[?1000h",
            "\x1b[?1003h",
            "\x1b[?25",
            "\x1b[1?m",
            "\x1b[?7m",
            "\x1b[?2J",
            "\x1b[4m",
            "\x1b[38;5;1m",
            "\x1b[1;;36m",
            "\x1b[;m",
            "\x1b[H",
            "\x1b[1H",
            "\x1b[1;H",
            "\x1b[?1;1H",
            "\x1b[1;1;1H",
            "\x1b[3A",
            "\x1b[1\x1b[2J",
        ] {
            assert!(only_known_escapes(bad.as_bytes()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_checker_rejects_other_introducers_and_truncated_escapes() {
        for bad in [
            "\x1bP1$r\x1b\\",
            "\x1b]0;t\x07",
            "\x1bX",
            "\x1b^",
            "\x1b_",
            "\x1bc",
            "\x1b7",
            "\x1b8",
            "\x1b",
            "\x1b[",
            "\x1b[2",
            "\x1b[1;",
            "a\x1b",
        ] {
            assert!(only_known_escapes(bad.as_bytes()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_checker_rejects_8_bit_c1_controls_even_in_utf8_form() {
        for u in 0x80u32..=0x9f {
            let s = format!("a{}b", char::from_u32(u).unwrap());
            assert!(only_known_escapes(s.as_bytes()).is_err(), "U+{u:04X}");
        }
    }

    #[test]
    fn the_checkers_list_and_the_invisible_ranges_agree_on_every_character() {
        // `printable` is written out apart from `INVISIBLE` on purpose, so the
        // two lists cannot share code; this keeps them from drifting.
        for u in 0..=0x10ffffu32 {
            let Some(c) = char::from_u32(u) else { continue };
            let hidden = c.is_control() || INVISIBLE.iter().any(|&(lo, hi)| lo <= c && c <= hi);
            assert_eq!(!printable(c), hidden, "U+{u:04X}");
        }
    }

    #[test]
    fn the_checker_rejects_text_without_asking_clean() {
        // Its own list of code points, written out again on purpose: the
        // checker must not trust `clean` or `INVISIBLE`.
        let mut bad: Vec<u32> = (0u32..0x20).filter(|&u| u != 0x1b).collect();
        bad.push(0x7f);
        for (lo, hi) in [
            (0xad, 0xad),
            (0x600, 0x605),
            (0x61c, 0x61c),
            (0x6dd, 0x6dd),
            (0x70f, 0x70f),
            (0x890, 0x891),
            (0x8e2, 0x8e2),
            (0x180e, 0x180e),
            (0x200b, 0x200f),
            (0x2028, 0x202e),
            (0x2060, 0x2064),
            (0x2066, 0x206f),
            (0xfeff, 0xfeff),
            (0xfff9, 0xfffb),
            (0x110bd, 0x110bd),
            (0x110cd, 0x110cd),
            (0x13430, 0x1343f),
            (0x1bca0, 0x1bca3),
            (0x1d173, 0x1d17a),
            (0xe0001, 0xe0001),
            (0xe0020, 0xe007f),
        ] {
            bad.extend([lo, hi]);
        }
        for u in bad {
            let s = format!("a{}b", char::from_u32(u).unwrap());
            assert!(only_known_escapes(s.as_bytes()).is_err(), "U+{u:04X}");
        }
        assert!(only_known_escapes(b"a\xffb").is_err());
    }

    #[test]
    fn ansi_positions_each_row_and_writes_no_newline() {
        let mut g = Grid::new(4, 3);
        g.put(0, 0, "a", Style::Plain);
        let s = String::from_utf8(g.ansi(true)).unwrap();
        for pos in ["\x1b[1;1H", "\x1b[2;1H", "\x1b[3;1H"] {
            assert!(s.contains(pos), "{pos}");
        }
        assert!(!s.contains('\n') && !s.contains('\r'));
        assert!(s.ends_with("\x1b[0m"));
    }
}
