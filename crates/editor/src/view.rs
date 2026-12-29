//! One pane's look at one file: cursors and scroll position.

use crate::{
    line::{Clip, LONG_LINE, Shown, TAB_WIDTH, boundary, column_at, grapheme_width, text_width},
    movement::{Motion, line_of, moved, word_around},
    selection::{Mapper, Selection, merge},
};
use editor_text::{Result, Text};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Lines kept visible above and below the cursor.
const MARGIN: f64 = 2.0;
/// Columns kept visible beside the cursor.
const SIDE: f64 = 4.0;

#[derive(Clone, Copy)]
enum Unit {
    Character,
    Word,
    Line,
}

/// A mouse selection being made: what the first click selected, and by which steps
/// it grows.
#[derive(Clone)]
struct Drag {
    base: Range<usize>,
    unit: Unit,
}

pub struct View {
    /// Never empty. In order and without overlaps, except during a mouse selection.
    selections: Vec<Selection>,
    main: usize,
    drag: Option<Drag>,
    /// First visible line, with a fraction. This is where scrolling ends up; an
    /// animation on the way there is up to whoever draws.
    top: f64,
    /// First visible column.
    left: f64,
    lines: f64,
    columns: f64,
    /// Columns in a tab.
    pub(crate) tab: usize,
}

impl Default for View {
    fn default() -> Self {
        Self {
            selections: vec![Selection::default()],
            main: 0,
            drag: None,
            top: 0.0,
            left: 0.0,
            lines: 40.0,
            columns: 80.0,
            tab: TAB_WIDTH,
        }
    }
}

impl View {
    /// Never empty. In order and without overlaps, except during a mouse selection.
    pub fn selections(&self) -> &[Selection] {
        &self.selections
    }

    /// The selection added last. The view follows it.
    pub fn main(&self) -> Selection {
        self.selections[self.main]
    }

    pub fn top(&self) -> f64 {
        self.top
    }

    pub fn left(&self) -> f64 {
        self.left
    }

    /// Height in lines.
    pub fn lines(&self) -> f64 {
        self.lines
    }

    /// Width in columns.
    pub fn columns(&self) -> f64 {
        self.columns
    }

    /// Lines at least partly visible when `top` is the first one. Pass a place on the
    /// way to [`View::top`] while scrolling smoothly.
    pub fn visible(&self, text: &Text, top: f64) -> Range<usize> {
        let count = text.line_count();
        let first = (top.max(0.0) as usize).min(count - 1);
        first..((top + self.lines).ceil().max(0.0) as usize).clamp(first + 1, count)
    }

    /// The part of a line to draw.
    pub fn clip(&self, text: &Text, line: usize) -> Result<Clip> {
        Clip::read(
            text,
            text.line_range(line)?,
            self.left as usize,
            self.columns.ceil() as usize + 8,
            self.tab,
        )
    }

    pub(crate) fn new(tab: usize) -> Self {
        Self { tab, ..Self::default() }
    }

    pub(crate) fn like(other: &View) -> Self {
        Self { lines: other.lines, columns: other.columns, tab: other.tab, ..Self::default() }
    }

    /// The same place in the same file, for a new pane.
    pub(crate) fn copy(&self) -> Self {
        Self { selections: self.selections.clone(), drag: None, ..*self }
    }

    pub(crate) fn resize(&mut self, lines: f64, columns: f64) {
        (self.lines, self.columns) = (lines.max(1.0), columns.max(1.0));
    }

    pub(crate) fn main_index(&self) -> usize {
        self.main
    }

    pub(crate) fn select(&mut self, selections: Vec<Selection>, main: usize) {
        if !selections.is_empty() {
            (self.selections, self.main) = merge(selections, main);
        }
    }

    pub(crate) fn move_all(&mut self, text: &Text, motion: Motion, extend: bool) -> Result<()> {
        let page = (self.lines as usize).saturating_sub(1).max(1);
        let new = self
            .selections
            .iter()
            .map(|s| moved(text, s, motion, extend, (page, self.tab)))
            .collect::<Result<Vec<_>>>()?;
        self.select(new, self.main);
        // The cursor stays at the same height of the window.
        match motion {
            Motion::PageUp => self.scroll(text, -(page as f64), 0.0)?,
            Motion::PageDown => self.scroll(text, page as f64, 0.0)?,
            _ => {}
        }
        Ok(())
    }

    /// Moves cursors and scroll position along with changes made elsewhere.
    pub(crate) fn follow(&mut self, text: &Text, mapper: &Mapper, top_line: usize) -> Result<()> {
        let new = self.selections.iter().map(|s| mapper.selection(*s)).collect();
        self.select(new, self.main);
        if let Some(drag) = &mut self.drag {
            drag.base = mapper.map(drag.base.start, false)..mapper.map(drag.base.end, false);
        }
        self.top = text.line_at(mapper.map(top_line, false))? as f64 + self.top.fract();
        Ok(())
    }

    /// Start of the first visible line.
    pub(crate) fn top_position(&self, text: &Text) -> Result<usize> {
        Ok(text.line_range((self.top as usize).min(text.line_count() - 1))?.start)
    }

    pub(crate) fn scroll(&mut self, text: &Text, lines: f64, columns: f64) -> Result<()> {
        self.top = (self.top + lines).clamp(0.0, (text.line_count() - 1) as f64);
        if columns != 0.0 {
            let mut widest = 0;
            for line in self.visible(text, self.top) {
                let range = text.line_range(line)?;
                widest = widest.max(column_at(text, &range, range.end, self.tab)?);
            }
            let most = (widest as f64 + SIDE - self.columns).max(self.left.min(widest as f64)).max(0.0);
            self.left = (self.left + columns).clamp(0.0, most);
        }
        Ok(())
    }

    pub(crate) fn set_place(&mut self, top: f64, left: f64) {
        (self.top, self.left) = (top, left);
    }

    pub(crate) fn shift(&mut self, columns: f64) {
        self.left = (self.left + columns).max(0.0);
    }

    /// Scrolls just far enough to show the main cursor.
    pub(crate) fn reveal(&mut self, text: &Text) -> Result<()> {
        // Under the mouse, text must not move until the pointer leaves the pane.
        let margin = if self.dragging() { 0.0 } else { MARGIN };
        let head = self.main().head;
        let (line, range) = line_of(text, head)?;
        let margin = margin.min(((self.lines - 1.0) / 2.0).max(0.0));
        let above = (line as f64 - margin).max(0.0);
        let below = (line as f64 + 1.0 + margin).min(text.line_count() as f64) - self.lines;
        self.top = self.top.max(below).min(above).max(0.0);

        let side = SIDE.min(self.columns / 4.0);
        let column = column_at(text, &range, head, self.tab)? as f64;
        if column < self.left + side {
            self.left = (column - side).max(0.0).min(self.left);
        } else if range.len() <= LONG_LINE {
            self.left = self.left.max(column + side - self.columns);
        } else {
            // Bytes are not columns here, so measure back from the cursor.
            let room = (self.columns - side).max(1.0) as usize;
            let from = head.saturating_sub(room * 4).max(range.start + self.left as usize);
            let from = boundary(text, from)?;
            let shown = Shown::read(text, from..head.min(range.end))?;
            if from > range.start + self.left as usize || text_width(&shown.text, self.tab) > room {
                let (mut width, mut start) = (0, shown.text.len());
                for (at, g) in shown.text.grapheme_indices(true).rev() {
                    width += grapheme_width(g, 0, self.tab);
                    if width > room {
                        break;
                    }
                    start = at;
                }
                self.left = (shown.to_source(start) - range.start) as f64;
            }
        }
        Ok(())
    }

    fn unit_at(text: &Text, position: usize, unit: Unit) -> Result<Range<usize>> {
        match unit {
            Unit::Character => Ok(position..position),
            Unit::Word => word_around(text, position),
            Unit::Line => whole_lines(text, &Selection::cursor(position)),
        }
    }

    pub(crate) fn press(
        &mut self,
        text: &Text,
        position: usize,
        clicks: u32,
        extend: bool,
        add: bool,
    ) -> Result<()> {
        let position = boundary(text, position.min(text.len()))?;
        let unit = match clicks {
            0 | 1 => Unit::Character,
            2 => Unit::Word,
            _ => Unit::Line,
        };
        if add && clicks <= 1 && self.selections.len() > 1 {
            // A second click on an extra cursor takes it away.
            let same = self.selections.iter().position(|s| s.is_empty() && s.head == position);
            if let Some(same) = same {
                self.selections.remove(same);
                self.main = self.selections.len() - 1;
                self.drag = None;
                return Ok(());
            }
        }
        let base = if extend {
            let anchor = self.main().anchor;
            anchor..anchor
        } else {
            Self::unit_at(text, position, unit)?
        };
        self.drag = Some(Drag { base: base.clone(), unit });
        // Not joined with the others yet; see `release`.
        if !add {
            self.selections.clear();
        }
        self.selections.push(Selection::new(base.start, base.end));
        self.main = self.selections.len() - 1;
        if extend { self.drag_to(text, position) } else { Ok(()) }
    }

    pub(crate) fn drag_to(&mut self, text: &Text, position: usize) -> Result<()> {
        let Some(Drag { base, unit }) = self.drag.clone() else { return Ok(()) };
        let position = boundary(text, position.min(text.len()))?;
        let to = Self::unit_at(text, position, unit)?;
        self.selections[self.main] = if to.start < base.start {
            Selection::new(base.end, to.start)
        } else {
            Selection::new(base.start, to.end.max(base.end))
        };
        Ok(())
    }

    /// Ends a mouse selection. Selections it was dragged over are joined only now, so
    /// that dragging back brings them out again.
    pub(crate) fn release(&mut self) {
        if self.drag.take().is_some() {
            let all = std::mem::take(&mut self.selections);
            self.select(all, self.main);
        }
    }

    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

/// The lines a selection touches, with the last line ending.
pub(crate) fn whole_lines(text: &Text, s: &Selection) -> Result<Range<usize>> {
    let (first, last) = crate::movement::lines_of(text, s)?;
    let start = text.line_range(first)?.start;
    let end = if last + 1 < text.line_count() { text.line_range(last + 1)?.start } else { text.len() };
    Ok(start..end)
}
