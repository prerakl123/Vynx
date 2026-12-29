//! Terminal state: feeds a program's output to the emulator and reads it back.

use crate::{
    Size,
    filter::Filter,
    snapshot::{Attrs, Cell, Color, Cursor, CursorShape, Extra, Snapshot},
};
use alacritty_terminal::{
    Term,
    event::{Event as TermEvent, EventListener, WindowSize},
    grid::{Dimensions, Scroll as TermScroll},
    index::{Column, Line, Point, Side as TermSide},
    selection::{Selection, SelectionType},
    term::{self, TermDamage, TermMode, cell::Flags},
    vte::ansi::{self, CursorShape as TermShape, NamedColor, Processor, Rgb},
};
use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

/// Output between checks of the memory used by links and combining characters.
const CHECK_EVERY: usize = 4 << 20;
/// What those may use in total; older ones are removed first.
const MAX_EXTRA_BYTES: usize = 16 << 20;
/// Output, counting repeats, that a program may hold back from being drawn.
const MAX_HELD: usize = 4 << 20;
const MAX_REPLIES: usize = 16 << 10;
/// Tells apart the snapshots that each screen last updated.
static GENERATION: AtomicU64 = AtomicU64::new(1);
const MAX_TITLE_CHARS: usize = 256;

/// How the emulator says to write an answer it needs our values for.
type SizeFormat = Arc<dyn Fn(WindowSize) -> String + Send + Sync>;
type ColorFormat = Arc<dyn Fn(Rgb) -> String + Send + Sync>;

#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Lines kept above the screen.
    pub scrollback: usize,
    /// Foreground, background and cursor colour, told to programs that ask so
    /// they can choose light or dark colours. Unanswered when absent.
    pub colors: Option<[(u8, u8, u8); 3]>,
}

impl Default for Config {
    fn default() -> Self {
        Self { scrollback: 10_000, colors: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    TitleChanged,
    Bell,
    /// The program asks to put text on the clipboard. The caller may refuse.
    Clipboard {
        primary: bool,
        text: String,
    },
    /// The program ended; all its output has been read.
    Exited(crate::Exit),
}

/// What the program has switched on, as far as a caller needs to know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    pub alternate_screen: bool,
    pub application_cursor: bool,
    pub application_keypad: bool,
    pub bracketed_paste: bool,
    pub focus_events: bool,
    /// The wheel sends arrow keys on the alternate screen.
    pub alternate_scroll: bool,
    pub mouse: crate::MouseMode,
    pub mouse_sgr: bool,
    pub mouse_utf8: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    /// Positive goes back into history.
    Lines(i32),
    PageUp,
    PageDown,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionKind {
    Character,
    Word,
    Line,
    Block,
}

/// Which half of a cell the pointer is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Default)]
struct Outbox {
    replies: Vec<u8>,
    title: Option<String>,
    title_changed: bool,
    bell: bool,
    clipboard: Option<(bool, String)>,
    size_query: Vec<SizeFormat>,
    color_query: Vec<(usize, ColorFormat)>,
}

#[derive(Clone, Default)]
struct Listener(Arc<Mutex<Outbox>>);

impl Listener {
    fn lock(&self) -> MutexGuard<'_, Outbox> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: TermEvent) {
        let mut out = self.lock();
        match event {
            TermEvent::PtyWrite(text) => out.reply(&text),
            TermEvent::Title(title) => out.set_title(Some(clean_title(&title))),
            TermEvent::ResetTitle => out.set_title(None),
            TermEvent::Bell => out.bell = true,
            TermEvent::ClipboardStore(kind, text) => {
                out.clipboard = Some((kind == term::ClipboardType::Selection, text));
            }
            TermEvent::TextAreaSizeRequest(format) if out.size_query.len() < 4 => out.size_query.push(format),
            TermEvent::ColorRequest(index, format) if out.color_query.len() < 16 => {
                out.color_query.push((index, format));
            }
            // Reading the clipboard is never answered.
            _ => {}
        }
    }
}

impl Outbox {
    fn reply(&mut self, text: &str) {
        if self.replies.len() + text.len() <= MAX_REPLIES {
            self.replies.extend_from_slice(text.as_bytes());
        }
    }

    fn set_title(&mut self, title: Option<String>) {
        self.title_changed |= self.title != title;
        self.title = title;
    }
}

/// Removes characters that could disguise a title.
fn clean_title(title: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    title.chars().filter(|&c| !hidden(c)).take(MAX_TITLE_CHARS).collect()
}

struct Dims(Size);

impl Dimensions for Dims {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
    fn screen_lines(&self) -> usize {
        self.0.rows as usize
    }
    fn columns(&self) -> usize {
        self.0.cols as usize
    }
}

/// The state of one terminal, without a process.
pub struct Screen {
    term: Term<Listener>,
    parser: Processor,
    filter: Filter,
    filtered: Vec<u8>,
    listener: Listener,
    size: Size,
    config: Config,
    /// Output waiting in a held-back update.
    held: usize,
    /// Output since the last memory check, for the main and alternate screens.
    unchecked: [usize; 2],
    /// Identifies the snapshot that the emulator's change marks refer to.
    generation: u64,
}

impl Screen {
    pub fn new(size: Size, config: Config) -> Self {
        let size = size.clamped();
        let listener = Listener::default();
        let options = term::Config { scrolling_history: config.scrollback, ..Default::default() };
        let term = Term::new(options, &Dims(size), listener.clone());
        Screen {
            term,
            parser: Processor::new(),
            filter: Filter::default(),
            filtered: Vec::new(),
            listener,
            size,
            config,
            held: 0,
            unchecked: [0; 2],
            generation: 0,
        }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Applies output from the program. Any bytes are safe.
    pub fn feed(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(16 << 10) {
            self.filtered.clear();
            let repeated = self.filter.apply(chunk, &mut self.filtered);
            self.parser.advance(&mut self.term, &self.filtered);
            self.after_parsing(chunk.len() + repeated);
        }
    }

    /// When a program holds back drawing (synchronised update), the time to give
    /// up waiting and call [`Screen::flush_sync`].
    pub fn sync_deadline(&self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    pub fn flush_sync(&mut self) {
        self.parser.stop_sync(&mut self.term);
        self.after_parsing(0);
    }

    fn after_parsing(&mut self, cost: usize) {
        // A held-back update is applied all at once, too late for the check below
        // if it repeats a lot.
        self.held = if self.sync_deadline().is_some() { self.held + cost } else { 0 };
        if self.held > MAX_HELD {
            self.held = 0;
            self.parser.stop_sync(&mut self.term);
        }
        let alternate = self.term.mode().contains(TermMode::ALT_SCREEN) as usize;
        self.unchecked.iter_mut().for_each(|n| *n += cost);
        if self.unchecked[alternate] >= CHECK_EVERY {
            self.unchecked[alternate] = 0;
            self.limit_extras(MAX_EXTRA_BYTES);
        }

        let mut out = self.listener.lock();
        for format in std::mem::take(&mut out.size_query) {
            out.reply(&format(WindowSize {
                num_lines: self.size.rows,
                num_cols: self.size.cols,
                cell_width: self.size.cell_width,
                cell_height: self.size.cell_height,
            }));
        }
        for (index, format) in std::mem::take(&mut out.color_query) {
            let configured = self.config.colors.and_then(|c| {
                let slot = [NamedColor::Foreground, NamedColor::Background, NamedColor::Cursor];
                slot.iter().position(|&s| s as usize == index).map(|i| Rgb {
                    r: c[i].0,
                    g: c[i].1,
                    b: c[i].2,
                })
            });
            if let Some(rgb) = self.term.colors()[index].or(configured) {
                out.reply(&format(rgb));
            }
        }
    }

    /// Links and combining characters are the only parts of a cell whose size a
    /// program controls. Keeps the newest within `budget` bytes.
    fn limit_extras(&mut self, budget: usize) {
        let grid = self.term.grid_mut();
        let (top, bottom, cols) = (grid.topmost_line(), grid.bottommost_line(), grid.columns());
        let mut links = HashSet::new();
        let mut used = 0;
        for line in (top.0..=bottom.0).rev() {
            for col in 0..cols {
                let cell = &mut grid[Line(line)][Column(col)];
                if cell.extra.is_none() {
                    continue;
                }
                // With the allocation that holds them.
                used += cell.zerowidth().filter(|z| !z.is_empty()).map_or(0, |z| 64 + z.len() * 4);
                if let Some(link) = cell.hyperlink()
                    && links.insert(link.uri().as_ptr())
                {
                    used += 96 + link.uri().len() + link.id().len();
                }
                if used > budget {
                    cell.extra = None;
                }
            }
        }
    }

    /// Bytes the terminal owes the program in answer to its queries.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.listener.lock().replies)
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        let mut out = self.listener.lock();
        let mut events = Vec::new();
        if std::mem::take(&mut out.title_changed) {
            events.push(Event::TitleChanged);
        }
        if std::mem::take(&mut out.bell) {
            events.push(Event::Bell);
        }
        if let Some((primary, text)) = out.clipboard.take() {
            events.push(Event::Clipboard { primary, text });
        }
        events
    }

    pub fn title(&self) -> Option<String> {
        self.listener.lock().title.clone()
    }

    pub(crate) fn has_events(&self) -> bool {
        let out = self.listener.lock();
        out.title_changed || out.bell || out.clipboard.is_some()
    }

    /// Changes what [`Config::colors`] says, for a new theme.
    pub fn set_colors(&mut self, colors: [(u8, u8, u8); 3]) {
        self.config.colors = Some(colors);
    }

    pub fn modes(&self) -> Modes {
        let mode = self.term.mode();
        let has = |m| mode.contains(m);
        Modes {
            alternate_screen: has(TermMode::ALT_SCREEN),
            application_cursor: has(TermMode::APP_CURSOR),
            application_keypad: has(TermMode::APP_KEYPAD),
            bracketed_paste: has(TermMode::BRACKETED_PASTE),
            focus_events: has(TermMode::FOCUS_IN_OUT),
            alternate_scroll: has(TermMode::ALTERNATE_SCROLL),
            mouse: if has(TermMode::MOUSE_MOTION) {
                crate::MouseMode::Motion
            } else if has(TermMode::MOUSE_DRAG) {
                crate::MouseMode::Drag
            } else if has(TermMode::MOUSE_REPORT_CLICK) {
                crate::MouseMode::Click
            } else {
                crate::MouseMode::Off
            },
            mouse_sgr: has(TermMode::SGR_MOUSE),
            mouse_utf8: has(TermMode::UTF8_MOUSE),
        }
    }

    /// Changes the size, rewrapping long lines.
    pub fn resize(&mut self, size: Size) {
        self.size = size.clamped();
        self.term.resize(Dims(self.size));
    }

    pub fn scroll(&mut self, scroll: Scroll) {
        self.term.scroll_display(match scroll {
            Scroll::Lines(n) => TermScroll::Delta(n),
            Scroll::PageUp => TermScroll::PageUp,
            Scroll::PageDown => TermScroll::PageDown,
            Scroll::Top => TermScroll::Top,
            Scroll::Bottom => TermScroll::Bottom,
        });
    }

    /// A position on the visible screen as a position in the grid.
    fn point(&self, row: usize, col: usize) -> Point {
        let row = row.min(self.size.rows as usize - 1) as i32;
        let col = col.min(self.size.cols as usize - 1);
        Point::new(Line(row - self.term.grid().display_offset() as i32), Column(col))
    }

    pub fn start_selection(&mut self, kind: SelectionKind, row: usize, col: usize, side: Side) {
        let kind = match kind {
            SelectionKind::Character => SelectionType::Simple,
            SelectionKind::Word => SelectionType::Semantic,
            SelectionKind::Line => SelectionType::Lines,
            SelectionKind::Block => SelectionType::Block,
        };
        self.term.selection = Some(Selection::new(kind, self.point(row, col), term_side(side)));
    }

    pub fn extend_selection(&mut self, row: usize, col: usize, side: Side) {
        let point = self.point(row, col);
        if let Some(selection) = &mut self.term.selection {
            selection.update(point, term_side(side));
        }
    }

    pub fn clear_selection(&mut self) {
        self.term.selection = None;
    }

    /// The selected text, with wrapped lines joined.
    pub fn selection_text(&self) -> Option<String> {
        self.term.selection_to_string().filter(|s| !s.is_empty())
    }

    /// Brings `snapshot` up to date and lists the rows that differ.
    pub fn update(&mut self, snapshot: &mut Snapshot) {
        let (rows, cols) = (self.size.rows as usize, self.size.cols as usize);
        let offset = self.term.grid().display_offset();
        let resized = snapshot.resize(rows, cols);
        let known =
            !resized && offset == 0 && snapshot.scrolled == 0 && snapshot.generation == self.generation;
        let damaged: Option<Vec<usize>> = match self.term.damage() {
            TermDamage::Partial(lines) if known => Some(lines.map(|l| l.line).collect()),
            _ => None,
        };
        self.term.reset_damage();
        self.generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        snapshot.generation = self.generation;

        snapshot.changed.clear();
        let selection = self.term.selection.as_ref().and_then(|s| s.to_range(&self.term));
        let palette = self.term.colors();
        let grid = self.term.grid();
        for row in 0..rows {
            let line = Line(row as i32 - offset as i32);
            let selected = selection.and_then(|s| {
                if line < s.start.line || line > s.end.line {
                    return None;
                }
                let first = if s.is_block || line == s.start.line { s.start.column.0 } else { 0 };
                let last = if s.is_block || line == s.end.line { s.end.column.0 } else { cols - 1 };
                Some((first, last))
            });
            let mut changed = resized || snapshot.selected[row] != selected;
            snapshot.selected[row] = selected;
            if damaged.as_ref().is_none_or(|d| d.contains(&row)) {
                let source = &grid[line];
                for col in 0..cols {
                    changed |= snapshot.set(row, col, convert(&source[Column(col)], palette));
                }
            }
            if changed {
                snapshot.changed.push(row);
            }
        }

        let style = self.term.cursor_style();
        let point = grid.cursor.point;
        let row = point.line.0 as usize + offset;
        snapshot.cursor = Cursor {
            row: row.min(rows - 1),
            col: point.column.0,
            shape: match style.shape {
                TermShape::Underline => CursorShape::Underline,
                TermShape::Beam => CursorShape::Bar,
                TermShape::HollowBlock => CursorShape::HollowBlock,
                _ => CursorShape::Block,
            },
            visible: row < rows
                && style.shape != TermShape::Hidden
                && self.term.mode().contains(TermMode::SHOW_CURSOR),
            blinking: style.blinking,
        };
        snapshot.scrolled = offset;
        snapshot.history = grid.history_size();
        snapshot.title = self.listener.lock().title.clone();
    }
}

fn term_side(side: Side) -> TermSide {
    match side {
        Side::Left => TermSide::Left,
        Side::Right => TermSide::Right,
    }
}

fn convert(cell: &term::cell::Cell, palette: &term::color::Colors) -> Cell {
    const STYLES: [(Flags, Attrs); 13] = [
        (Flags::BOLD, Attrs::BOLD),
        (Flags::DIM, Attrs::DIM),
        (Flags::ITALIC, Attrs::ITALIC),
        (Flags::INVERSE, Attrs::INVERSE),
        (Flags::HIDDEN, Attrs::HIDDEN),
        (Flags::STRIKEOUT, Attrs::STRIKEOUT),
        (Flags::UNDERLINE, Attrs::UNDERLINE),
        (Flags::DOUBLE_UNDERLINE, Attrs::DOUBLE_UNDERLINE),
        (Flags::UNDERCURL, Attrs::UNDERCURL),
        (Flags::DOTTED_UNDERLINE, Attrs::DOTTED_UNDERLINE),
        (Flags::DASHED_UNDERLINE, Attrs::DASHED_UNDERLINE),
        (Flags::WIDE_CHAR, Attrs::WIDE),
        (Flags::WIDE_CHAR_SPACER.union(Flags::LEADING_WIDE_CHAR_SPACER), Attrs::SPACER),
    ];
    let mut attrs = Attrs::default();
    if !cell.flags.is_empty() {
        STYLES.iter().filter(|s| cell.flags.intersects(s.0)).for_each(|s| attrs.0 |= s.1.0);
    }
    let extra = cell.extra.as_ref().map(|_| {
        Box::new(Extra {
            combining: cell.zerowidth().into_iter().flatten().collect(),
            underline: cell.underline_color().map(|c| color(c, palette)),
            link: cell.hyperlink().map(|h| h.uri().into()),
        })
    });
    // The emulator stores a tab in the cell where it started.
    let ch = if cell.c == '\t' { ' ' } else { cell.c };
    Cell { ch, fg: color(cell.fg, palette), bg: color(cell.bg, palette), attrs, extra }
}

/// Applies colours the program has redefined.
fn color(color: ansi::Color, palette: &term::color::Colors) -> Color {
    let index = match color {
        ansi::Color::Spec(c) => return Color::Rgb(c.r, c.g, c.b),
        ansi::Color::Indexed(i) => i as usize,
        ansi::Color::Named(named) => named as usize,
    };
    match palette[index] {
        Some(c) => Color::Rgb(c.r, c.g, c.b),
        None if index < 256 => Color::Indexed(index as u8),
        None => Color::Default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_links_and_combining_characters_are_removed_first() {
        let mut screen = Screen::new(Size::new(2, 10), Config::default());
        for n in 0..20 {
            screen.feed(format!("\x1b]8;;http://host/{n:0>100}\x1b\\x\x1b]8;;\x1b\\\r\n").as_bytes());
        }
        screen.limit_extras(500);
        let kept = |screen: &Screen| {
            let grid = screen.term.grid();
            (grid.topmost_line().0..2).filter(|&l| grid[Line(l)][Column(0)].hyperlink().is_some()).count()
        };
        assert!((1..6).contains(&kept(&screen)), "{}", kept(&screen));
        let grid = screen.term.grid();
        assert!(grid[Line(0)][Column(0)].hyperlink().is_some());
    }

    #[test]
    fn combining_characters_cannot_grow_without_bound() {
        let mut screen = Screen::new(Size::new(2, 10), Config::default());
        screen.feed("a\u{301}".as_bytes());
        for _ in 0..3000 {
            screen.feed(b"\x1b[65535b");
        }
        let marks = screen.term.grid()[Line(0)][Column(0)].zerowidth().map_or(0, <[char]>::len);
        assert!(marks * 4 <= MAX_EXTRA_BYTES + CHECK_EVERY * 4, "{marks}");
    }
}
