//! The screen grid every terminal panel draws into (P6, P7, P8).
//!
//! Program text, `show` output and trace values are untrusted. They enter the
//! grid only through `Grid::put` (and what is built on it), which clean every
//! character with [`clean`]; a `Cell` never holds a control or bidirectional
//! character, so nothing downstream can drive the user's terminal with it.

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

/// What a character becomes on the screen (P6): control characters (C0, `DEL`
/// and C1) and the bidirectional and invisible format characters become `·`; a
/// tab becomes one space; everything else is itself.
pub fn clean(c: char) -> char {
    match c {
        '\t' => ' ',
        '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}'
        | '\u{feff}' => '\u{b7}',
        c if c.is_control() => '\u{b7}',
        c => c,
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
            cells: vec![blank; w * h],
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
        let mut n = 0;
        for (i, c) in text.chars().take(self.w - col).enumerate() {
            self.cells[row * self.w + col + i] = Cell {
                ch: clean(c),
                style,
            };
            n += 1;
        }
        n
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
    fn every_listed_invisible_and_control_character_is_replaced() {
        let mut bad: Vec<char> = (0u32..0x20).filter_map(char::from_u32).collect();
        bad.retain(|&c| c != '\t');
        bad.push('\u{7f}');
        bad.extend('\u{80}'..='\u{9f}');
        bad.extend('\u{200b}'..='\u{200f}');
        bad.extend('\u{202a}'..='\u{202e}');
        bad.extend('\u{2066}'..='\u{2069}');
        bad.push('\u{feff}');
        for c in bad {
            assert_eq!(clean(c), '·', "U+{:04X}", c as u32);
        }
        assert_eq!(clean('\t'), ' ');
        for c in ['a', ' ', '~', 'é', '→', '…', '日'] {
            assert_eq!(clean(c), c);
        }
    }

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
}
