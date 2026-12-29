//! Draws one line of text at a time into an image, on the CPU.
//!
//! All sizes here are in real pixels, so text stays sharp on scaled displays.

mod cells;

use crate::theme::{Color, Theme};
pub use cells::{Grid, RowLook};
use cosmic_text::{
    Attrs, AttrsOwned, Buffer, CacheKey, Family, FeatureTag, FontFeatures, FontSystem, Metrics, Shaping,
    SwashCache, SwashContent, Wrap,
};
use editor_view::Clip;
use std::{collections::HashSet, ops::Range, sync::Arc};

/// Put before a line that may contain right-to-left text. Without it, a line of code
/// that starts with Arabic would be laid out from right to left as a whole.
const LEFT_TO_RIGHT: &str = "\u{200E}";

/// Used in this order when the settings do not name an installed font.
const FONTS: [&str; 7] = [
    "JetBrains Mono",
    "DejaVu Sans Mono",
    "Cascadia Mono",
    "Consolas",
    "Menlo",
    "Noto Sans Mono",
    "Liberation Mono",
];

/// The font as the settings ask for it, before the scale of the display.
#[derive(Clone, PartialEq, Debug)]
pub struct Style {
    pub font: String,
    pub size: f32,
    /// A multiple of the size.
    pub line_height: f32,
    pub tab: usize,
}

pub struct Painter {
    fonts: FontSystem,
    glyphs: SwashCache,
    seen: HashSet<CacheKey>,
    attrs: AttrsOwned,
    pub theme: Arc<Theme>,
    style: Style,
    scale: f32,
    metrics: Metrics,
    /// Goes up when lines must be laid out again.
    pub version: u64,
    /// Height of a line.
    pub line: u32,
    /// Width of one column.
    pub column: f32,
    pub grid: Grid,
}

/// A line ready to be drawn and measured.
pub struct Line {
    buffer: Buffer,
    /// Bytes put before the text.
    prefix: usize,
    /// Unfinished input-method text, as a range of what is drawn.
    composing: Range<usize>,
    pub clip: Clip,
}

/// How a line should look, apart from its text.
#[derive(Clone, PartialEq, Eq, Hash, Default)]
pub struct Look {
    /// Selected parts, as byte offsets into the clip's text.
    pub selected: Vec<Range<usize>>,
    /// The line ending is selected too.
    pub past_end: bool,
    /// Search results, and whether the cursor is at each.
    pub found: Vec<(Range<usize>, bool)>,
    pub active: bool,
}

/// Where things go in a row, from the left edge of the pane.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Columns {
    pub width: u32,
    /// Where the text area begins, after the line numbers.
    pub text: i32,
    /// First visible column, for horizontal scrolling.
    pub left: f64,
}

pub struct Pixels {
    pub data: Vec<u8>,
    pub width: u32,
}

impl Painter {
    /// `fonts` come from outside because finding them takes a while.
    pub fn new(fonts: FontSystem, theme: Arc<Theme>, style: Style) -> Self {
        let mut painter = Self {
            fonts,
            glyphs: SwashCache::new(),
            seen: HashSet::new(),
            attrs: AttrsOwned::new(&Attrs::new()),
            theme,
            style,
            scale: 1.0,
            metrics: Metrics::new(1.0, 1.0),
            version: 0,
            line: 1,
            column: 1.0,
            grid: Grid::default(),
        };
        painter.measure();
        painter
    }

    /// Call it when the window moves to a display with another scale factor.
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
        self.measure();
    }

    pub fn set_style(&mut self, style: Style) {
        if self.style != style {
            self.style = style;
            self.measure();
        }
    }

    fn installed(&self, name: &str) -> bool {
        let families = [cosmic_text::fontdb::Family::Name(name)];
        let query = cosmic_text::fontdb::Query { families: &families, ..Default::default() };
        self.fonts.db().query(&query).is_some()
    }

    /// Whether the settings name a font that is not here.
    pub fn font_missing(&self) -> bool {
        let name = self.style.font.as_str();
        !name.is_empty() && name != "monospace" && !self.installed(name)
    }

    fn measure(&mut self) {
        let wanted = std::iter::once(self.style.font.as_str()).chain(FONTS);
        let family = wanted.filter(|name| *name != "monospace").find(|name| self.installed(name));
        let family = family.map_or(Family::Monospace, Family::Name);
        // Many developers dislike ligatures; they become a setting later.
        let mut features = FontFeatures::new();
        features.disable(FeatureTag::STANDARD_LIGATURES).disable(FeatureTag::CONTEXTUAL_LIGATURES);
        features.disable(FeatureTag::CONTEXTUAL_ALTERNATES);
        self.attrs = AttrsOwned::new(&Attrs::new().family(family).font_features(features));
        let size = (self.style.size * self.scale).max(1.0);
        self.line = (size * self.style.line_height).round().max(1.0) as u32;
        self.metrics = Metrics::new(size, self.line as f32);
        self.glyphs = SwashCache::new();
        self.seen.clear();
        let digits = self.shape("0000000000");
        self.column = (width(&digits) / 10.0).max(1.0);
        self.version += 1;
        self.measure_grid();
    }

    fn shape(&mut self, text: &str) -> Buffer {
        let mut buffer = Buffer::new_empty(self.metrics);
        buffer.set_wrap(Wrap::None);
        buffer.set_tab_width(self.style.tab as u16);
        buffer.set_size(None, Some(self.line as f32));
        // The quick way gives the same result for plain letters.
        let shaping = if text.is_ascii() { Shaping::Basic } else { Shaping::Advanced };
        buffer.set_text(text, &self.attrs.as_attrs(), shaping, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        buffer
    }

    /// `compose` is unfinished input-method text and where it goes.
    pub fn layout(&mut self, clip: Clip, compose: Option<(usize, &str)>) -> Line {
        let mut text = clip.shown.text.clone();
        let mut composing = 0..0;
        if let Some((at, new)) = compose {
            text.insert_str(at, new);
            composing = at..at + new.len();
        }
        let mut prefix = 0;
        if !text.is_ascii() {
            text.insert_str(0, LEFT_TO_RIGHT);
            prefix = LEFT_TO_RIGHT.len();
        }
        Line { buffer: self.shape(&text), prefix, composing, clip }
    }

    /// Draws a line and its number. The image is only as wide as it needs to be.
    pub fn row(&mut self, line: &Line, number: Option<usize>, look: &Look, columns: Columns) -> Pixels {
        let theme = self.theme.clone();
        let origin = line.origin(columns, self.column);
        let mut spans: Vec<_> = look.selected.iter().flat_map(|r| line.spans(r.clone())).collect();
        if look.past_end {
            let end = width(&line.buffer);
            spans.push((end, end + self.column / 2.0));
        }
        let end = spans.iter().fold(width(&line.buffer), |a, s| a.max(s.1));
        // Rounded up, so that typing rarely changes the size of the image.
        let wide =
            ((origin + end).max(columns.text as f32) as u32 + 2).next_multiple_of(64).min(columns.width);
        let background = if look.active { theme.active_line } else { theme.background };
        let mut canvas = Canvas::new(wide, self.line, background);
        let results = |here: bool| look.found.iter().filter(move |f| f.1 == here).map(|f| f.0.clone());
        for (from, to) in results(false).flat_map(|r| line.spans(r)) {
            canvas.fill(origin + from, origin + to, 0, self.line, columns.text, theme.found);
        }
        for (from, to) in spans {
            canvas.fill(origin + from, origin + to, 0, self.line, columns.text, theme.selection);
        }
        // The result under the cursor is selected, but should look like a result.
        for (from, to) in results(true).flat_map(|r| line.spans(r)) {
            canvas.fill(origin + from, origin + to, 0, self.line, columns.text, theme.found_here);
        }
        if !line.composing.is_empty() {
            for (from, to) in
                line.spans_drawn(line.prefix + line.composing.start..line.prefix + line.composing.end)
            {
                let (top, bottom) = (self.line - self.line / 10 - 1, self.line - 1);
                canvas.fill(origin + from, origin + to, top, bottom, columns.text, theme.composing);
            }
        }
        self.glyphs(&mut canvas, &line.buffer, origin, columns.text, theme.text);

        if let Some(number) = number {
            let number = self.shape(&number.to_string());
            let at = columns.text as f32 - 2.0 * self.column - width(&number);
            let color = if look.active { theme.active_line_number } else { theme.line_number };
            self.glyphs(&mut canvas, &number, at, 0, color);
        }
        Pixels { data: canvas.data, width: wide }
    }

    /// Draws glyphs from `x`, but nothing left of `edge`.
    fn glyphs(&mut self, canvas: &mut Canvas, buffer: &Buffer, x: f32, edge: i32, color: Color) {
        for run in buffer.layout_runs() {
            for g in run.glyphs {
                // Fonts draw a box for tabs.
                let tab = run.text.get(g.start..g.end) == Some("\t");
                if tab || x + g.x + g.w * 2.0 < edge as f32 || x + g.x - g.w > canvas.width as f32 {
                    continue;
                }
                let place = g.physical((x, run.line_y.round()), 1.0);
                self.glyph(canvas, place.cache_key, place.x, place.y, edge, color);
            }
        }
    }

    /// Draws one glyph with its origin at `x` and `y`.
    fn glyph(&mut self, canvas: &mut Canvas, key: CacheKey, x: i32, y: i32, edge: i32, color: Color) {
        // Chinese or Japanese files can use thousands of glyphs; start over at about 10 MB.
        if self.seen.len() > 20_000 {
            self.glyphs = SwashCache::new();
            self.seen.clear();
        }
        self.seen.insert(key);
        let Some(image) = self.glyphs.get_image(&mut self.fonts, key) else { return };
        let (left, top) = (x + image.placement.left, y - image.placement.top);
        let color = (image.content == SwashContent::Mask).then_some(color);
        canvas.glyph(left, top, image.placement.width as usize, &image.data, edge, color);
    }
}

impl Line {
    /// Whether it shows unfinished input-method text.
    pub fn composing(&self) -> bool {
        !self.composing.is_empty()
    }

    /// Where the text starts, from the left edge of the pane.
    fn origin(&self, columns: Columns, column: f32) -> f32 {
        // Whole pixels, so that scrolling does not change the shape of letters.
        columns.text as f32 + ((self.clip.column as f64 - columns.left) * column as f64).round() as f32
    }

    /// Byte offset in what is drawn, for an offset in the clip's text.
    fn drawn(&self, offset: usize) -> usize {
        let shift = if offset > self.composing.start { self.composing.len() } else { 0 };
        self.prefix + offset + shift
    }

    /// Where the cursor goes, from the left edge of the pane.
    pub fn cursor(&self, offset: usize, columns: Columns, column: f32) -> f32 {
        // While composing, the cursor is after the unfinished text.
        let after = offset == self.composing.start && !self.composing.is_empty();
        let at = if after { self.prefix + self.composing.end } else { self.drawn(offset) };
        self.origin(columns, column) + self.x(at)
    }

    /// Distance from the start of the line to before the byte `at` of what is drawn.
    fn x(&self, at: usize) -> f32 {
        let Some(run) = self.buffer.layout_runs().next() else { return 0.0 };
        for g in run.glyphs {
            if g.start <= at && at < g.end {
                // One glyph can stand for several letters; step through them evenly.
                let cluster = &run.text[g.start..g.end];
                let letters = |s: &str| s.chars().count() as f32;
                let part = letters(&run.text[g.start..at]) / letters(cluster).max(1.0);
                return if g.level.is_rtl() { g.x + g.w * (1.0 - part) } else { g.x + g.w * part };
            }
        }
        // At the end: after the last letter in reading order.
        let last = run.glyphs.iter().max_by_key(|g| g.end);
        last.map_or(0.0, |g| if g.level.is_rtl() { g.x } else { g.x + g.w })
    }

    /// Horizontal parts covered by a range of the clip's text. Mixed directions can
    /// give several.
    fn spans(&self, range: Range<usize>) -> Vec<(f32, f32)> {
        self.spans_drawn(self.drawn(range.start)..self.drawn(range.end))
    }

    fn spans_drawn(&self, range: Range<usize>) -> Vec<(f32, f32)> {
        let mut spans: Vec<(f32, f32)> = Vec::new();
        let Some(run) = self.buffer.layout_runs().next() else { return spans };
        for g in run.glyphs.iter().filter(|g| g.start < range.end && g.end > range.start) {
            match spans.last_mut() {
                Some(last) if (last.1 - g.x).abs() < 0.5 => last.1 = g.x + g.w,
                _ => spans.push((g.x, g.x + g.w)),
            }
        }
        spans
    }

    /// The offset in the clip's text nearest to `x`, from the left edge of the pane.
    pub fn hit(&self, x: f32, columns: Columns, column: f32) -> usize {
        let x = x - self.origin(columns, column);
        let end = self.clip.shown.text.len();
        if x >= width(&self.buffer) {
            return end;
        }
        let at = self.buffer.hit(x.max(0.0), 0.0).map_or(0, |c| c.index).saturating_sub(self.prefix);
        let c = &self.composing;
        let at = if at <= c.start { at } else { at.saturating_sub(c.len()).max(c.start) };
        // Never inside a character, whatever the input method did.
        (0..=at.min(end)).rev().find(|i| self.clip.shown.text.is_char_boundary(*i)).unwrap_or(0)
    }
}

fn width(buffer: &Buffer) -> f32 {
    buffer.layout_runs().next().map_or(0.0, |run| run.glyphs.iter().fold(0.0, |w, g| (g.x + g.w).max(w)))
}

struct Canvas {
    data: Vec<u8>,
    width: u32,
    height: u32,
}

impl Canvas {
    fn new(width: u32, height: u32, color: Color) -> Self {
        Self { data: color.repeat((width * height) as usize), width, height }
    }

    fn fill(&mut self, from: f32, to: f32, top: u32, bottom: u32, edge: i32, color: Color) {
        let limit = |x: f32| (x.round().max(edge as f32) as u32).min(self.width) as usize * 3;
        let (from, to) = (limit(from), limit(to));
        for row in
            self.data.chunks_exact_mut(self.width as usize * 3).take(bottom as usize).skip(top as usize)
        {
            if from < to {
                row[from..to].as_chunks_mut().0.fill(color);
            }
        }
    }

    /// Without a color, `data` has its own, as emoji do.
    fn glyph(&mut self, left: i32, top: i32, width: usize, data: &[u8], edge: i32, color: Option<Color>) {
        let bytes = if color.is_some() { 1 } else { 4 };
        if width == 0 {
            return;
        }
        for (row, line) in data.chunks_exact(width * bytes).enumerate() {
            let y = top + row as i32;
            if y < 0 || y >= self.height as i32 {
                continue;
            }
            for (col, pixel) in line.chunks_exact(bytes).enumerate() {
                let x = left + col as i32;
                if x < edge || x >= self.width as i32 {
                    continue;
                }
                let (color, alpha) = match color {
                    Some(color) => (color, pixel[0] as u32),
                    None => ([pixel[0], pixel[1], pixel[2]], pixel[3] as u32),
                };
                let at = (y as usize * self.width as usize + x as usize) * 3;
                for (old, new) in self.data[at..at + 3].iter_mut().zip(color) {
                    *old = ((new as u32 * alpha + *old as u32 * (255 - alpha) + 127) / 255) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use editor_text::{Document, Edit, EditKind, Recovery};
    use editor_view::Workspace;

    const WIDE: Columns = Columns { width: 1200, text: 60, left: 0.0 };

    pub fn painter() -> Painter {
        let theme = editor_settings::Theme::load("dark", None, None).theme;
        let style = Style { font: "monospace".into(), size: 14.0, line_height: 1.4, tab: 4 };
        Painter::new(FontSystem::new(), Arc::new((&theme).into()), style)
    }

    fn clip(text: &str) -> Clip {
        let dir = tempfile::tempdir().unwrap();
        let mut document = Document::new(&Recovery::open(dir.path()).unwrap());
        document.edit(vec![Edit::new(0..0, text)], EditKind::Step).unwrap();
        let workspace = Workspace::new(document);
        let (_, document, view) = workspace.focused();
        view.clip(document.text(), 0).unwrap()
    }

    #[test]
    fn columns_match_the_text() {
        let mut painter = painter();
        let line = painter.layout(clip("ab\tcd"), None);
        let x: Vec<_> = (0..=5).map(|at| line.cursor(at, WIDE, painter.column)).collect();
        let columns: Vec<_> = x.iter().map(|x| ((x - 60.0) / painter.column).round() as i32).collect();
        assert_eq!(columns, [0, 1, 2, 4, 5, 6]);
        for (at, x) in x.iter().enumerate() {
            assert_eq!(line.hit(x + 1.0, WIDE, painter.column), at);
        }
        assert_eq!(line.hit(-50.0, WIDE, painter.column), 0);
        assert_eq!(line.hit(5000.0, WIDE, painter.column), 5);
    }

    #[test]
    fn code_that_starts_with_arabic_stays_left_to_right() {
        let mut painter = painter();
        let text = "سلام = x";
        let line = painter.layout(clip(text), None);
        let x = |at| line.cursor(at, WIDE, painter.column);
        let equals = text.find('=').unwrap();
        // The word itself runs to the left, but the code after it is on its right.
        assert!(x(2) < x(0));
        assert!(x(equals) > x(0));
        assert!(x(text.len()) > x(equals));
        // Selecting the first letter covers the right-hand end of the word only.
        let spans = line.spans(0..2);
        assert_eq!(spans.len(), 1);
        assert!(spans[0].0 > 0.0);
    }

    #[test]
    fn unfinished_text_moves_the_cursor_but_not_positions() {
        let mut painter = painter();
        let plain = painter.layout(clip("abcd"), None);
        let line = painter.layout(clip("abcd"), Some((2, "한")));
        let x = |line: &Line, at| line.cursor(at, WIDE, painter.column);
        assert_eq!(x(&line, 1), x(&plain, 1));
        assert!(x(&line, 2) > x(&plain, 2) + painter.column / 2.0);
        assert!(x(&line, 4) > x(&plain, 4) + painter.column / 2.0);
        assert_eq!(line.hit(x(&line, 3) + 1.0, WIDE, painter.column), 3);
    }

    #[test]
    fn rows_stay_inside_their_image() {
        let mut painter = painter();
        for scale in [1.0, 1.25, 2.0] {
            painter.set_scale(scale);
            let text = format!("{}日本 नमस्ते 😀", "wide ".repeat(100));
            let line = painter.layout(clip(&text), None);
            for (width, left) in [(1200, 0.0), (300, 40.0), (61, 0.0), (1200, 5000.0)] {
                let look = Look {
                    selected: std::iter::once(0..text.len()).collect(),
                    found: vec![(0..text.len(), false), (3..9, true)],
                    past_end: true,
                    active: true,
                };
                let columns = Columns { width, text: 60, left };
                let row = painter.row(&line, Some(123_456), &look, columns);
                assert!(row.width <= width);
                assert_eq!(row.data.len(), (row.width * painter.line * 3) as usize);
            }
        }
    }
}
