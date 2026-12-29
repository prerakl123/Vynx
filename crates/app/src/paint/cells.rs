//! Draws one row of a terminal at a time. Every character stays in its cell, whatever its
//! font wants, because programs count on columns.

use super::{Canvas, Painter, Pixels, width};
use crate::theme::{Color, Theme};
use cosmic_text::{Attrs, Buffer, CacheKey, Metrics, Shaping, Style, Weight, Wrap};
use editor_terminal::{Attrs as Marks, Cell, Color as Named, CursorShape};
use std::{collections::HashMap, rc::Rc};

/// Theme colours that come closer to each other than this are not left to be read.
const READABLE: f64 = 3.0;

/// A glyph with its place in the cell.
struct Glyph {
    key: CacheKey,
    x: i32,
    y: i32,
}

/// The measures of a terminal, in real pixels. Cells are whole pixels wide, so that lines
/// and blocks meet.
pub struct Grid {
    wanted: f32,
    size: f32,
    pub cell: u32,
    pub line: u32,
    baseline: i32,
    /// Goes up when rows must be drawn again.
    pub version: u64,
    glyphs: HashMap<(char, bool, bool), Rc<[Glyph]>>,
    /// Whether two colours can be told apart.
    readable: HashMap<(Color, Color), bool>,
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            wanted: 14.0,
            size: 1.0,
            cell: 1,
            line: 1,
            baseline: 0,
            version: 0,
            glyphs: HashMap::new(),
            readable: HashMap::new(),
        }
    }
}

/// How a row should look, apart from its cells.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RowLook {
    /// First and last selected column.
    pub selected: Option<(usize, usize)>,
    /// Column and shape of the cursor, if it is in this row.
    pub cursor: Option<(usize, CursorShape)>,
}

/// Whether nothing would be drawn on the background of the terminal.
fn blank(cell: &Cell) -> bool {
    // All that shows without a letter: turned colours, lines through and below.
    const SHOWN: u16 = Marks::INVERSE.0 | Marks::STRIKEOUT.0 | LINES;
    cell.ch == ' ' && cell.bg == Named::Default && cell.attrs.0 & SHOWN == 0 && cell.extra.is_none()
}

/// The ways to underline.
const LINES: u16 = Marks::UNDERLINE.0
    | Marks::DOUBLE_UNDERLINE.0
    | Marks::UNDERCURL.0
    | Marks::DOTTED_UNDERLINE.0
    | Marks::DASHED_UNDERLINE.0;

fn mix(a: Color, b: Color, part: f32) -> Color {
    std::array::from_fn(|i| (a[i] as f32 * part + b[i] as f32 * (1.0 - part)).round() as u8)
}

/// The colour, and whether the theme chose it rather than the program.
fn color(theme: &Theme, color: Named, usual: Color) -> (Color, bool) {
    match color {
        Named::Default => (usual, true),
        Named::Rgb(r, g, b) => ([r, g, b], false),
        Named::Indexed(n @ 0..=15) => (theme.terminal[n as usize], true),
        // A cube of 6 steps for each part, then a ramp of greys.
        Named::Indexed(n @ 16..=231) => {
            let step = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
            let n = n - 16;
            ([step(n / 36), step(n / 6 % 6), step(n % 6)], false)
        }
        Named::Indexed(n) => ([8 + 10 * (n - 232); 3], false),
    }
}

impl Painter {
    /// `size` is before the scale of the display, like that of the style.
    pub fn set_grid_size(&mut self, size: f32) {
        if self.grid.wanted != size {
            self.grid.wanted = size;
            self.measure_grid();
        }
    }

    pub(super) fn measure_grid(&mut self) {
        let size = (self.grid.wanted * self.scale).max(1.0);
        // Letters are rarely a whole number of pixels wide, but cells are. A slightly other
        // size makes them the same, so that no letter reaches into the next cell.
        let natural = width(&self.shape_cell("0", size, false, false)).max(1.0);
        self.grid.cell = natural.round() as u32;
        let size = size * self.grid.cell as f32 / natural;
        self.grid.size = size;
        let digit = self.shape_cell("0", size, false, false);
        let line = digit.lines.first().and_then(|l| l.layout_opt()).and_then(|l| l.first());
        // The font's own height, so that its line drawings reach the next row.
        let (up, down) = line.map_or((size, size * 0.25), |l| (l.max_ascent, l.max_descent));
        let height = (up + down).ceil().max(1.0);
        self.grid.line = height as u32;
        self.grid.baseline = (up + (height - up - down) / 2.0).round() as i32;
        self.grid.version += 1;
        self.grid.glyphs.clear();
    }

    fn shape_cell(&mut self, text: &str, size: f32, bold: bool, italic: bool) -> Buffer {
        let mut buffer = Buffer::new_empty(Metrics::new(size, size * 2.0));
        buffer.set_wrap(Wrap::None);
        buffer.set_size(None, Some(size * 2.0));
        let attrs: Attrs = self.attrs.as_attrs();
        let attrs = if bold { attrs.weight(Weight::BOLD) } else { attrs };
        let attrs = if italic { attrs.style(Style::Italic) } else { attrs };
        let shaping = if text.is_ascii() { Shaping::Basic } else { Shaping::Advanced };
        buffer.set_text(text, &attrs, shaping, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        buffer
    }

    /// Fits a character, with what is drawn over it, into its cells.
    fn cell_glyphs(&mut self, text: &str, wide: bool, bold: bool, italic: bool) -> Rc<[Glyph]> {
        let room = (self.grid.cell * if wide { 2 } else { 1 }) as f32;
        let mut buffer = self.shape_cell(text, self.grid.size, bold, italic);
        let mut wanted = width(&buffer);
        // Another font had to help out, and its letters are too wide here.
        if wanted > room * 1.15 {
            buffer = self.shape_cell(text, self.grid.size * room / wanted, bold, italic);
            wanted = width(&buffer);
        }
        let left = if (room - wanted).abs() > 1.0 { ((room - wanted) / 2.0).round() } else { 0.0 };
        let place = |g: &cosmic_text::LayoutGlyph| {
            let place = g.physical((left, self.grid.baseline as f32), 1.0);
            Glyph { key: place.cache_key, x: place.x, y: place.y }
        };
        buffer.layout_runs().flat_map(|run| run.glyphs.iter().map(place)).collect()
    }

    /// Whether a character takes two cells, for text that no program has placed yet.
    pub fn is_wide(&mut self, ch: char) -> bool {
        let buffer = self.shape_cell(ch.encode_utf8(&mut [0; 4]), self.grid.size, false, false);
        !ch.is_ascii() && width(&buffer) > self.grid.cell as f32 * 1.4
    }

    fn can_read(&mut self, text: Color, behind: Color) -> bool {
        let color = |[r, g, b]: Color| editor_settings::Color { r, g, b, a: 255 };
        let known = self.grid.readable.entry((text, behind));
        *known.or_insert_with(|| color(text).contrast(color(behind)) >= READABLE)
    }

    /// The colours of a cell's text and of what is behind it.
    fn cell_colors(&mut self, cell: &Cell, selected: bool) -> (Color, Color) {
        let theme = self.theme.clone();
        let marks = cell.attrs;
        let (mut fg, mut bg) = (color(&theme, cell.fg, theme.text), color(&theme, cell.bg, theme.background));
        if marks.contains(Marks::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if selected {
            bg = (theme.selection, true);
        }
        // Programs cannot know the theme, so one of its colours can end up on a similar one.
        // Exact colours are left as the program wants them.
        if (fg.1 && bg.1 || selected) && !self.can_read(fg.0, bg.0) {
            let other = if self.can_read(theme.text, bg.0) { theme.text } else { theme.background };
            fg.0 = other;
        }
        if marks.contains(Marks::DIM) {
            fg.0 = mix(fg.0, bg.0, 0.6);
        }
        if marks.contains(Marks::HIDDEN) {
            fg.0 = bg.0;
        }
        (fg.0, bg.0)
    }

    /// Draws a row. The image is only as wide as it needs to be.
    pub fn terminal_row(&mut self, cells: &[Cell], look: RowLook) -> Pixels {
        let theme = self.theme.clone();
        let (cell_width, height) = (self.grid.cell, self.grid.line);
        let selected = |n: usize| look.selected.is_some_and(|(a, b)| (a..=b).contains(&n));
        let last = cells.iter().rposition(|c| !blank(c)).map_or(0, |n| n + 1);
        let last = last.max(look.selected.map_or(0, |s| s.1 + 1)).max(look.cursor.map_or(0, |c| c.0 + 2));
        let last = last.min(cells.len());
        // Rounded up, so that output rarely changes the size of the image.
        let wide = (last as u32 * cell_width).max(1).next_multiple_of(64);
        let wide = wide.min((cells.len() as u32 * cell_width).max(1));
        let mut canvas = Canvas::new(wide, height, theme.background);

        let mut colors = Vec::with_capacity(last);
        for (n, cell) in cells[..last].iter().enumerate() {
            let (mut fg, mut bg) = self.cell_colors(cell, selected(n));
            let covered = look.cursor.is_some_and(|(at, shape)| {
                let wide = cells[at].attrs.contains(Marks::WIDE);
                shape == CursorShape::Block && (n == at || wide && n == at + 1)
            });
            if covered {
                (fg, bg) = (theme.background, theme.cursor);
            }
            colors.push((fg, bg));
        }
        let x = |n: usize| (n as u32 * cell_width) as f32;
        let mut from = 0;
        for run in colors.chunk_by(|a, b| a.1 == b.1) {
            if run[0].1 != theme.background {
                canvas.fill(x(from), x(from + run.len()), 0, height, 0, run[0].1);
            }
            from += run.len();
        }
        for (n, cell) in cells[..last].iter().enumerate() {
            let marks = cell.attrs;
            if marks.contains(Marks::SPACER) || blank(cell) {
                continue;
            }
            let wide = marks.contains(Marks::WIDE);
            let (fg, bg) = colors[n];
            if !marks.contains(Marks::HIDDEN) {
                self.cell_letter(&mut canvas, cell, n, wide, fg, bg);
            }
            let to = x(n + if wide { 2 } else { 1 });
            let line = cell.extra.as_ref().and_then(|e| e.underline).map(|c| color(&theme, c, fg).0);
            self.cell_lines(&mut canvas, cell, x(n), to, fg, line.unwrap_or(fg));
        }
        if let Some((at, shape)) = look.cursor {
            let wide = cells.get(at).is_some_and(|c| c.attrs.contains(Marks::WIDE));
            let (from, to) = (x(at), x(at + if wide { 2 } else { 1 }));
            let thick = (height / 9).max(1);
            let mut fill = |from, to, top, bottom| canvas.fill(from, to, top, bottom, 0, theme.cursor);
            match shape {
                CursorShape::Block => {}
                CursorShape::Underline => fill(from, to, height - thick, height),
                CursorShape::Bar => fill(from, from + thick as f32, 0, height),
                CursorShape::HollowBlock => {
                    fill(from, to, 0, 1);
                    fill(from, to, height - 1, height);
                    fill(from, from + 1.0, 0, height);
                    fill(to - 1.0, to, 0, height);
                }
            }
        }
        Pixels { data: canvas.data, width: wide.max(1) }
    }

    fn cell_letter(&mut self, canvas: &mut Canvas, cell: &Cell, n: usize, wide: bool, fg: Color, bg: Color) {
        let left = (n as u32 * self.grid.cell) as i32;
        let combining = cell.extra.as_ref().map_or("", |e| e.combining.as_str());
        if combining.is_empty() && (cell.ch == ' ' || drawing(canvas, cell.ch, left, self.grid.cell, fg, bg))
        {
            return;
        }
        let (bold, italic) = (cell.attrs.contains(Marks::BOLD), cell.attrs.contains(Marks::ITALIC));
        // Chinese or Japanese text can use thousands.
        if self.grid.glyphs.len() > 20_000 {
            self.grid.glyphs.clear();
        }
        let glyphs = if !combining.is_empty() {
            self.cell_glyphs(&format!("{}{combining}", cell.ch), wide, bold, italic)
        } else if let Some(known) = self.grid.glyphs.get(&(cell.ch, bold, italic)) {
            known.clone()
        } else {
            let new = self.cell_glyphs(cell.ch.encode_utf8(&mut [0; 4]), wide, bold, italic);
            self.grid.glyphs.insert((cell.ch, bold, italic), new.clone());
            new
        };
        for g in glyphs.iter() {
            self.glyph(canvas, g.key, left + g.x, g.y, 0, fg);
        }
    }

    /// Lines below and through a cell.
    fn cell_lines(&self, canvas: &mut Canvas, cell: &Cell, from: f32, to: f32, fg: Color, line: Color) {
        let marks = cell.attrs;
        let thick = (self.grid.size / 14.0).round().max(1.0) as u32;
        let height = self.grid.line;
        if marks.0 & LINES != 0 {
            let top = (self.grid.baseline as u32 + thick + 1).min(height.saturating_sub(2 * thick + 1));
            let mut dots = |on: usize, off: usize| {
                // Counted from the start of the row, so that cells join.
                for x in (from as usize..to as usize).filter(|x| x % (on + off) < on) {
                    canvas.fill(x as f32, x as f32 + 1.0, top, top + thick, 0, line);
                }
            };
            if marks.contains(Marks::DOTTED_UNDERLINE) {
                dots(thick as usize, thick as usize);
            } else if marks.contains(Marks::DASHED_UNDERLINE) {
                dots(3, 2);
            } else if marks.contains(Marks::UNDERCURL) {
                for x in from as u32..to as u32 {
                    let step = x / thick % 4;
                    let top = top + thick * if step == 3 { 1 } else { step };
                    let top = top.min(height.saturating_sub(thick));
                    canvas.fill(x as f32, x as f32 + 1.0, top, top + thick, 0, line);
                }
            } else {
                canvas.fill(from, to, top, top + thick, 0, line);
                if marks.contains(Marks::DOUBLE_UNDERLINE) {
                    canvas.fill(from, to, top + 2 * thick, top + 3 * thick, 0, line);
                }
            }
        }
        if marks.contains(Marks::STRIKEOUT) {
            let top = (self.grid.baseline as f32 - self.grid.size * 0.3).round().max(0.0) as u32;
            canvas.fill(from, to, top, top + thick, 0, fg);
        }
    }
}

/// Draws the characters that are meant to join with those around them: simple lines and
/// blocks. Fonts often leave gaps. Returns false for all others.
fn drawing(canvas: &mut Canvas, ch: char, left: i32, width: u32, fg: Color, bg: Color) -> bool {
    const LINES: &str = "─━│┃┌┏┐┓└┗┘┛├┣┤┫┬┳┴┻┼╋";
    /// Which ways each pair goes from the middle: 1 left, 2 right, 4 up, 8 down.
    const WAYS: [u8; 11] = [3, 12, 10, 9, 6, 5, 14, 13, 11, 7, 15];
    /// Which quarters are filled: 1 and 2 above, 4 and 8 below.
    const QUARTERS: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
    if !('─'..='▟').contains(&ch) {
        return false;
    }
    let (left, w, height) = (left as f32, width as f32, canvas.height);
    let mut fill = |x: (f32, f32), y: (f32, f32), color: Color| {
        let (top, bottom) = ((y.0 * height as f32).round() as u32, (y.1 * height as f32).round() as u32);
        canvas.fill(left + (x.0 * w).round(), left + (x.1 * w).round(), top, bottom, 0, color);
    };
    let n = ch as u32;
    let all = (0.0, 1.0);
    match ch {
        '▀' => fill(all, (0.0, 0.5), fg),
        '▁'..='█' => fill(all, (1.0 - (n - 0x2580) as f32 / 8.0, 1.0), fg),
        '▉'..='▏' => fill((0.0, (0x2590 - n) as f32 / 8.0), all, fg),
        '▐' => fill((0.5, 1.0), all, fg),
        '░'..='▓' => fill(all, all, mix(fg, bg, (n - 0x2590) as f32 / 4.0)),
        '▔' => fill(all, (0.0, 0.125), fg),
        '▕' => fill((0.875, 1.0), all, fg),
        '▖'..='▟' => {
            let filled = QUARTERS[(n - 0x2596) as usize];
            for (bit, x, y) in [(1, 0.0, 0.0), (2, 0.5, 0.0), (4, 0.0, 0.5), (8, 0.5, 0.5)] {
                if filled & bit != 0 {
                    fill((x, x + 0.5), (y, y + 0.5), fg);
                }
            }
        }
        '╭'..='╰' => {
            // Lines that stop short of the corner, and a step between them.
            let step = (width / 8).max(1) as i32;
            let (x, y) = ((width as i32 - step) / 2, (height as i32 - step) / 2);
            let (right, down) = (matches!(ch, '╭' | '╰'), matches!(ch, '╭' | '╮'));
            let mut fill = |x: (i32, i32), y: (i32, i32)| {
                canvas.fill(left + x.0 as f32, left + x.1 as f32, y.0 as u32, y.1 as u32, 0, fg);
            };
            fill(if right { (x + 2 * step, width as i32) } else { (0, x - step) }, (y, y + step));
            fill((x, x + step), if down { (y + 2 * step, height as i32) } else { (0, y - step) });
            let (x, y) = (if right { x + step } else { x - step }, if down { y + step } else { y - step });
            fill((x, x + step), (y, y + step));
        }
        _ => {
            let Some(at) = LINES.chars().position(|c| c == ch) else { return false };
            let (ways, thin) = (WAYS[at / 2], (width / 8).max(1));
            let thick = if at % 2 == 0 { thin } else { thin * 2 + 1 };
            let (x, y) = ((width - thick) / 2, (height - thick) / 2);
            let (x, end) = (left + x as f32, left + (x + thick) as f32);
            for (bit, from, to, top, bottom) in [
                (1, left, end, y, y + thick),
                (2, x, left + w, y, y + thick),
                (4, x, end, 0, y + thick),
                (8, x, end, y, height),
            ] {
                if ways & bit != 0 {
                    canvas.fill(from, to, top, bottom, 0, fg);
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::tests::painter;
    use editor_terminal::{Config, Screen, Size, Snapshot};

    fn row(painter: &mut Painter, text: &str, look: RowLook) -> Pixels {
        let mut screen = Screen::new(Size::new(2, 40), Config::default());
        screen.feed(text.as_bytes());
        let mut snapshot = Snapshot::default();
        screen.update(&mut snapshot);
        painter.terminal_row(snapshot.row(0), look)
    }

    /// Columns with anything but the background.
    fn inked(painter: &Painter, row: &Pixels) -> Vec<usize> {
        let (cell, back) = (painter.grid.cell as usize, painter.theme.background);
        let pixels = row.data.as_chunks::<3>().0;
        let on = |n: usize| {
            pixels.chunks_exact(row.width as usize).any(|line| {
                line[(n * cell).min(line.len())..((n + 1) * cell).min(line.len())].iter().any(|p| *p != back)
            })
        };
        (0..row.width as usize / cell).filter(|n| on(*n)).collect()
    }

    #[test]
    fn characters_stay_in_their_cells_at_every_scale() {
        let mut painter = painter();
        for scale in [1.0, 1.25, 2.0] {
            painter.set_scale(scale);
            let plain = row(&mut painter, "a  日  \x1b[41m \x1b[0m  ─", RowLook::default());
            let inked = inked(&painter, &plain);
            for n in [0, 3, 7, 10] {
                assert!(inked.contains(&n), "{n} in {inked:?} at {scale}");
            }
            for n in [1, 6, 8, 9] {
                assert!(!inked.contains(&n), "{n} in {inked:?} at {scale}");
            }
            assert_eq!(plain.data.len(), (plain.width * painter.grid.line * 3) as usize);
        }
    }

    #[test]
    fn letters_are_as_wide_as_their_cells() {
        let mut painter = painter();
        for size in [9.0, 11.0, 14.0, 17.0] {
            painter.set_grid_size(size);
            for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
                painter.set_scale(scale);
                let (used, cell) = (painter.grid.size, painter.grid.cell as f32);
                let letter = width(&painter.shape_cell("m", used, false, false));
                assert!((letter - cell).abs() < 0.05, "{letter} in {cell} at {size} times {scale}");
                assert!((used / (size * scale) - 1.0).abs() < 0.1, "{used} for {size} times {scale}");
            }
        }
    }

    #[test]
    fn styles_selection_and_cursor_show() {
        let mut painter = painter();
        let plain = row(&mut painter, "word", RowLook::default());
        for style in
            ["1", "2", "3", "7", "8", "9", "4", "4:2", "4:3", "4:4", "4:5", "31", "38;5;99", "48;5;240"]
        {
            let styled = row(&mut painter, &format!("\x1b[{style}mword"), RowLook::default());
            // Without a bold or slanted font there is nothing else to draw.
            assert!(styled.data != plain.data || ["1", "3"].contains(&style), "{style}");
        }
        let mut seen = vec![plain.data];
        for shape in [CursorShape::Block, CursorShape::HollowBlock, CursorShape::Bar, CursorShape::Underline]
        {
            let look = RowLook { cursor: Some((1, shape)), selected: None };
            let drawn = row(&mut painter, "word", look).data;
            assert!(!seen.contains(&drawn), "{shape:?}");
            seen.push(drawn);
        }
        let look = RowLook { selected: Some((0, 1)), cursor: None };
        assert!(!seen.contains(&row(&mut painter, "word", look).data));
        // The cursor may be in the last column.
        row(
            &mut painter,
            "word",
            RowLook { cursor: Some((39, CursorShape::Block)), selected: Some((39, 39)) },
        );
    }

    #[test]
    fn theme_colours_are_readable_on_each_other_and_exact_ones_are_kept() {
        for name in ["dark", "light", "high-contrast"] {
            let mut painter = painter();
            let theme = editor_settings::Theme::load(name, None, None).theme;
            painter.theme = std::sync::Arc::new((&theme).into());
            let contrast = |a: Color, b: Color| {
                let color = |[r, g, b]: Color| editor_settings::Color { r, g, b, a: 255 };
                color(a).contrast(color(b))
            };
            for fg in (0..16).map(Named::Indexed).chain([Named::Default]) {
                for bg in (0..16).map(Named::Indexed).chain([Named::Default]) {
                    let cell = Cell { ch: 'x', fg, bg, ..Cell::default() };
                    for selected in [false, true] {
                        let (text, behind) = painter.cell_colors(&cell, selected);
                        assert!(contrast(text, behind) >= READABLE, "{name}: {fg:?} on {bg:?}");
                    }
                }
            }
            let hidden =
                Cell { ch: 'x', fg: Named::Rgb(9, 9, 9), bg: Named::Rgb(9, 9, 9), ..Cell::default() };
            assert_eq!(painter.cell_colors(&hidden, false), ([9; 3], [9; 3]));
        }
    }
}
