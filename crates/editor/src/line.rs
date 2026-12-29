//! Lines as they are drawn: safe characters only, and never more than fits.

use editor_text::{Result, Text};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Longer lines are only read around the visible part, and one byte counts as one
/// column in them. Finding true columns would mean reading everything before.
pub const LONG_LINE: usize = 2048;
/// Columns a tab takes up unless the settings say otherwise.
pub const TAB_WIDTH: usize = 4;

/// A piece of one line, ready to draw. Bytes that are not UTF-8, control characters
/// and invisible marks that reorder text are replaced by visible symbols; those
/// marks can make code look different from what it does.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub text: String,
    /// The positions this covers in the document.
    pub source: Range<usize>,
    replaced: Vec<Replaced>,
}

#[derive(Clone, Debug)]
struct Replaced {
    shown: Range<usize>,
    source: Range<usize>,
}

impl Shown {
    /// Nothing, at a position.
    pub fn empty(at: usize) -> Self {
        Self { source: at..at, ..Self::default() }
    }

    /// `range` must not contain a line ending.
    pub(crate) fn read(text: &Text, range: Range<usize>) -> Result<Self> {
        Ok(Self::new(&text.bytes(range.clone())?, range.start))
    }

    fn new(bytes: &[u8], start: usize) -> Self {
        let source = start..start + bytes.len();
        if let Ok(s) = std::str::from_utf8(bytes)
            && !s.contains(needs_symbol)
        {
            return Self { text: s.to_owned(), source, replaced: Vec::new() };
        }
        let mut shown = Self { text: String::with_capacity(bytes.len()), source, replaced: Vec::new() };
        let mut at = start;
        for chunk in bytes.utf8_chunks() {
            for c in chunk.valid().chars() {
                match symbol(c) {
                    Some(symbol) => shown.replace(symbol, at..at + c.len_utf8()),
                    None => shown.text.push(c),
                }
                at += c.len_utf8();
            }
            if !chunk.invalid().is_empty() {
                shown.replace(char::REPLACEMENT_CHARACTER, at..at + chunk.invalid().len());
                at += chunk.invalid().len();
            }
        }
        shown
    }

    fn replace(&mut self, symbol: char, source: Range<usize>) {
        let start = self.text.len();
        self.text.push(symbol);
        self.replaced.push(Replaced { shown: start..self.text.len(), source });
    }

    /// Byte offsets in `text` where a letter starts, together with its marks. A mark
    /// drawn without its letter gets a placeholder, which takes up extra room.
    pub fn letters(&self) -> impl Iterator<Item = usize> {
        self.text.grapheme_indices(true).map(|(at, _)| at)
    }

    /// Document position of a byte offset in `text`.
    pub fn to_source(&self, offset: usize) -> usize {
        let n = self.replaced.partition_point(|r| r.shown.start <= offset);
        match self.replaced[..n].last() {
            Some(r) if offset < r.shown.end => r.source.start,
            Some(r) => r.source.end + (offset - r.shown.end),
            None => self.source.start + offset,
        }
        .min(self.source.end)
    }

    /// Byte offset in `text` of a document position, or `None` if it is not covered.
    pub fn to_shown(&self, position: usize) -> Option<usize> {
        if position < self.source.start || position > self.source.end {
            return None;
        }
        let n = self.replaced.partition_point(|r| r.source.start <= position);
        Some(match self.replaced[..n].last() {
            Some(r) if position < r.source.end => r.shown.start,
            Some(r) => r.shown.end + (position - r.source.end),
            None => position - self.source.start,
        })
    }

    /// Keeps only the text before `offset`.
    fn cut(&mut self, offset: usize) {
        self.source.end = self.to_source(offset);
        self.text.truncate(offset);
        self.replaced.retain(|r| r.shown.end <= offset);
    }
}

fn needs_symbol(c: char) -> bool {
    symbol(c).is_some()
}

fn symbol(c: char) -> Option<char> {
    match c {
        '\t' => None,
        // Unicode has a picture for each of the old control characters.
        '\0'..='\x1F' => char::from_u32(0x2400 + c as u32),
        '\x7F' => Some('\u{2421}'),
        '\u{80}'..='\u{9F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => {
            Some(char::REPLACEMENT_CHARACTER)
        }
        _ => None,
    }
}

/// The part of a line that is worth drawing.
#[derive(Clone, Debug)]
pub struct Clip {
    pub shown: Shown,
    /// Column of the first character in `shown`. 0 except in long lines.
    pub column: usize,
    /// The whole line, without its ending.
    pub line: Range<usize>,
}

impl Clip {
    /// The part of `line` that covers `columns` columns from `left`, and maybe more.
    pub(crate) fn read(
        text: &Text,
        line: Range<usize>,
        left: usize,
        columns: usize,
        tab: usize,
    ) -> Result<Self> {
        if line.len() <= LONG_LINE {
            return Ok(Self { shown: Shown::read(text, line.clone())?, column: 0, line });
        }
        let start = boundary(text, (line.start + left).min(line.end))?.max(line.start);
        // No character takes more than 4 bytes; most take one, so cut after decoding.
        let end = boundary(text, (start + columns * 4).min(line.end))?;
        let mut shown = Shown::read(text, start..end.max(start))?;
        let mut width = 0;
        for (at, g) in shown.text.grapheme_indices(true) {
            if width >= columns {
                shown.cut(at);
                break;
            }
            width += grapheme_width(g, width, tab);
        }
        Ok(Self { shown, column: start - line.start, line })
    }
}

/// The nearest place at or before `position` that is not inside a character.
pub(crate) fn boundary(text: &Text, mut position: usize) -> Result<usize> {
    while !text.is_char_boundary(position)? {
        position -= 1;
    }
    Ok(position)
}

pub(crate) fn grapheme_width(g: &str, column: usize, tab: usize) -> usize {
    if g == "\t" { tab - column % tab } else { g.width() }
}

pub(crate) fn text_width(text: &str, tab: usize) -> usize {
    if text.bytes().all(|b| (b' '..=b'~').contains(&b)) {
        return text.len();
    }
    text.graphemes(true).fold(0, |column, g| column + grapheme_width(g, column, tab))
}

/// Column of a position in `line`.
pub(crate) fn column_at(text: &Text, line: &Range<usize>, position: usize, tab: usize) -> Result<usize> {
    let position = position.clamp(line.start, line.end);
    if line.len() > LONG_LINE {
        return Ok(position - line.start);
    }
    Ok(text_width(&Shown::read(text, line.start..position)?.text, tab))
}

/// The position in `line` at `column`, or the end if the line is shorter.
pub(crate) fn position_at(text: &Text, line: &Range<usize>, column: usize, tab: usize) -> Result<usize> {
    if line.len() > LONG_LINE {
        return boundary(text, line.start.saturating_add(column).min(line.end));
    }
    let shown = Shown::read(text, line.clone())?;
    let mut at = 0;
    for (offset, g) in shown.text.grapheme_indices(true) {
        at += grapheme_width(g, at, tab);
        if at > column {
            return Ok(shown.to_source(offset));
        }
    }
    Ok(line.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_text_is_unchanged() {
        let shown = Shown::new("a\tनमस्ते 😀".as_bytes(), 10);
        assert_eq!(shown.text, "a\tनमस्ते 😀");
        assert_eq!((shown.to_source(2), shown.to_shown(12), shown.to_shown(9)), (12, Some(2), None));
    }

    #[test]
    fn unsafe_characters_become_symbols() {
        let bytes = b"a\x00b\xFF\xE0\xA0c\r\xE2\x80\xAEd";
        let shown = Shown::new(bytes, 100);
        assert_eq!(shown.text, "a␀b\u{FFFD}\u{FFFD}c␍\u{FFFD}d");
        // Each character maps to its own bytes, and back.
        let expected = [100, 101, 102, 103, 104, 106, 107, 108, 111];
        for ((offset, _), source) in shown.text.char_indices().zip(expected) {
            assert_eq!(shown.to_source(offset), source);
            assert_eq!(shown.to_shown(source), Some(offset));
        }
        assert_eq!(shown.to_source(shown.text.len()), 112);
        assert_eq!(shown.to_shown(105), Some(shown.text.find('\u{FFFD}').unwrap() + 3), "inside a symbol");
    }

    #[test]
    fn columns_count_tabs_and_wide_characters() {
        let text = Text::from("\tx日本e\u{301}!");
        let line = text.line_range(0).unwrap();
        let positions: Vec<_> = (0..=11).map(|c| position_at(&text, &line, c, 4).unwrap()).collect();
        assert_eq!(positions, [0, 0, 0, 0, 1, 2, 2, 5, 5, 8, 11, 12]);
        for (position, column) in [(0, 0), (1, 4), (2, 5), (5, 7), (8, 9), (11, 10), (12, 11)] {
            assert_eq!(column_at(&text, &line, position, 4).unwrap(), column);
        }
    }

    #[test]
    fn long_lines_are_clipped() {
        let text = Text::from(format!("first\n{}\nlast", "0123456789".repeat(100_000)).as_str());
        let clip = Clip::read(&text, text.line_range(1).unwrap(), 500_003, 80, 4).unwrap();
        assert_eq!((clip.column, clip.shown.text.len()), (500_003, 80));
        assert!(clip.shown.text.starts_with("3456"));
        assert_eq!(clip.shown.source.start, 6 + 500_003);
        let past = Clip::read(&text, text.line_range(1).unwrap(), 99_000_000, 80, 4).unwrap();
        assert!(past.shown.text.is_empty());
    }

    #[test]
    fn clipping_does_not_break_characters() {
        let text = Text::from("日本".repeat(5000).as_str());
        for left in 100..106 {
            let clip = Clip::read(&text, 0..30_000, left, 20, 4).unwrap();
            assert_eq!(clip.column, left / 3 * 3);
            assert_eq!(clip.shown.text.chars().count(), 10);
        }
    }
}
