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

#[cfg(test)]
mod tests {
    use super::*;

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
}
