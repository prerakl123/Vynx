//! A copy of the visible rows for drawing, kept by the caller and updated in place.

use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Color {
    /// The theme's foreground or background.
    #[default]
    Default,
    /// The 16 theme colours, then the 256-colour table.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// Bit set of cell styles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Attrs(pub u16);

impl Attrs {
    pub const BOLD: Self = Self(1);
    pub const DIM: Self = Self(1 << 1);
    pub const ITALIC: Self = Self(1 << 2);
    pub const INVERSE: Self = Self(1 << 3);
    pub const HIDDEN: Self = Self(1 << 4);
    pub const STRIKEOUT: Self = Self(1 << 5);
    pub const UNDERLINE: Self = Self(1 << 6);
    pub const DOUBLE_UNDERLINE: Self = Self(1 << 7);
    pub const UNDERCURL: Self = Self(1 << 8);
    pub const DOTTED_UNDERLINE: Self = Self(1 << 9);
    pub const DASHED_UNDERLINE: Self = Self(1 << 10);
    /// A character two cells wide; the next cell is its `SPACER`.
    pub const WIDE: Self = Self(1 << 11);
    /// Nothing is drawn here.
    pub const SPACER: Self = Self(1 << 12);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// What few cells have.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Extra {
    /// Combining characters drawn over the cell's character.
    pub combining: String,
    pub underline: Option<Color>,
    /// Address of an OSC 8 hyperlink. Untrusted: show it and ask before opening.
    pub link: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub ch: char,
    pub fg: Color,
    pub bg: Color,
    pub attrs: Attrs,
    pub extra: Option<Box<Extra>>,
}

impl Default for Cell {
    fn default() -> Self {
        Cell { ch: ' ', fg: Color::Default, bg: Color::Default, attrs: Attrs::default(), extra: None }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
    HollowBlock,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cursor {
    pub row: usize,
    pub col: usize,
    pub shape: CursorShape,
    /// False when the program hides it or it is scrolled out of view.
    pub visible: bool,
    pub blinking: bool,
}

/// The visible screen. Start with `Snapshot::default()` and pass the same value
/// to every update.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub rows: usize,
    pub cols: usize,
    /// Rows redrawn by the last update, in order. Moving the cursor alone
    /// changes no row; compare `cursor`.
    pub changed: Vec<usize>,
    pub cursor: Cursor,
    /// Selected columns of each row, inclusive.
    pub selected: Vec<Option<(usize, usize)>>,
    /// Lines scrolled back from the newest output.
    pub scrolled: usize,
    /// Lines available above the screen.
    pub history: usize,
    pub title: Option<String>,
    cells: Vec<Cell>,
    pub(crate) generation: u64,
}

impl Snapshot {
    pub fn row(&self, row: usize) -> &[Cell] {
        &self.cells[row * self.cols..][..self.cols]
    }

    /// The row's characters without trailing blanks.
    pub fn row_text(&self, row: usize) -> String {
        let mut text = String::new();
        for cell in self.row(row).iter().filter(|c| !c.attrs.contains(Attrs::SPACER)) {
            text.push(cell.ch);
            if let Some(extra) = &cell.extra {
                text.push_str(&extra.combining);
            }
        }
        text.truncate(text.trim_end().len());
        text
    }

    /// Returns whether the size changed, which clears every cell.
    pub(crate) fn resize(&mut self, rows: usize, cols: usize) -> bool {
        if (self.rows, self.cols) == (rows, cols) {
            return false;
        }
        (self.rows, self.cols) = (rows, cols);
        self.cells.clear();
        self.cells.resize(rows * cols, Cell::default());
        self.selected.clear();
        self.selected.resize(rows, None);
        true
    }

    pub(crate) fn set(&mut self, row: usize, col: usize, cell: Cell) -> bool {
        let old = &mut self.cells[row * self.cols + col];
        let changed = *old != cell;
        if changed {
            *old = cell;
        }
        changed
    }
}
