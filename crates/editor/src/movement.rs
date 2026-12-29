//! Where cursor movements lead. Everything here reads a bounded amount of text, even
//! in a file that is one long line.

use crate::{
    line::{Shown, boundary, column_at, position_at},
    selection::Selection,
};
use editor_text::{Result, Text};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    /// To the first character that is not a space, or to column 0 if already there.
    LineStart,
    LineEnd,
    PageUp,
    PageDown,
    DocumentStart,
    DocumentEnd,
}

/// Enough for any real character, however many marks it has.
const NEAR: usize = 256;
/// Words, and spaces at the start of a line, are followed this far.
const FAR: usize = 1 << 20;

/// The line of a position, and its range without the line ending.
pub(crate) fn line_of(text: &Text, position: usize) -> Result<(usize, Range<usize>)> {
    let line = text.line_at(position)?;
    Ok((line, text.line_range(line)?))
}

pub(crate) fn next(text: &Text, at: usize) -> Result<usize> {
    let (line, range) = line_of(text, at)?;
    if at >= range.end {
        return if line + 1 < text.line_count() { Ok(text.line_range(line + 1)?.start) } else { Ok(at) };
    }
    let shown = Shown::read(text, at..boundary(text, (at + NEAR).min(range.end))?)?;
    Ok(shown.text.graphemes(true).next().map_or(range.end, |g| shown.to_source(g.len())))
}

pub(crate) fn previous(text: &Text, at: usize) -> Result<usize> {
    let (line, range) = line_of(text, at)?;
    if at <= range.start {
        return if line > 0 { Ok(text.line_range(line - 1)?.end) } else { Ok(0) };
    }
    if at > range.end {
        // Between the two bytes of a Windows line ending.
        return Ok(range.end);
    }
    let from = boundary(text, at.saturating_sub(NEAR).max(range.start))?;
    let shown = Shown::read(text, from..at)?;
    Ok(shown.text.grapheme_indices(true).next_back().map_or(range.start, |(i, _)| shown.to_source(i)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Other,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Other
    }
}

/// Goes right over characters that `keep` accepts, up to `end`.
fn skip_right(text: &Text, mut at: usize, end: usize, keep: impl Fn(char) -> bool) -> Result<usize> {
    let limit = end.min(at + FAR);
    while at < limit {
        let shown = Shown::read(text, at..boundary(text, (at + NEAR).min(end))?)?;
        // Marks on a letter are part of it.
        for (i, g) in shown.text.grapheme_indices(true) {
            if !g.chars().next().is_some_and(&keep) {
                return Ok(shown.to_source(i));
            }
        }
        at = shown.source.end;
    }
    Ok(at)
}

fn skip_left(text: &Text, mut at: usize, start: usize, keep: impl Fn(char) -> bool) -> Result<usize> {
    let limit = start.max(at.saturating_sub(FAR));
    while at > limit {
        let from = boundary(text, at.saturating_sub(NEAR).max(start))?;
        let shown = Shown::read(text, from..at)?;
        let mut kept = shown.text.len();
        for (i, g) in shown.text.grapheme_indices(true).rev() {
            if !g.chars().next().is_some_and(&keep) {
                return Ok(shown.to_source(kept));
            }
            kept = i;
        }
        at = from;
    }
    Ok(at)
}

fn char_at(text: &Text, at: usize, end: usize) -> Result<Option<char>> {
    Ok(Shown::read(text, at..boundary(text, (at + NEAR).min(end))?)?.text.chars().next())
}

fn char_before(text: &Text, at: usize, start: usize) -> Result<Option<char>> {
    let from = boundary(text, at.saturating_sub(NEAR).max(start))?;
    Ok(Shown::read(text, from..at)?.text.graphemes(true).next_back().and_then(|g| g.chars().next()))
}

pub(crate) fn word_right(text: &Text, at: usize) -> Result<usize> {
    let (_, range) = line_of(text, at)?;
    if at >= range.end {
        return next(text, at);
    }
    let at = skip_right(text, at, range.end, |c| class(c) == Class::Space)?;
    match char_at(text, at, range.end)? {
        Some(c) => skip_right(text, at, range.end, |d| class(d) == class(c)),
        None => Ok(at),
    }
}

pub(crate) fn word_left(text: &Text, at: usize) -> Result<usize> {
    let (_, range) = line_of(text, at)?;
    if at <= range.start || at > range.end {
        return previous(text, at);
    }
    let at = skip_left(text, at, range.start, |c| class(c) == Class::Space)?;
    match char_before(text, at, range.start)? {
        Some(c) => skip_left(text, at, range.start, |d| class(d) == class(c)),
        None => Ok(at),
    }
}

/// The word at a position, or the run of spaces or symbols there. Prefers a word that
/// ends at the position to symbols that start there.
pub(crate) fn word_around(text: &Text, at: usize) -> Result<Range<usize>> {
    let (_, range) = line_of(text, at)?;
    let at = at.min(range.end);
    let (before, after) = (char_before(text, at, range.start)?, char_at(text, at, range.end)?);
    let kind = match (before.map(class), after.map(class)) {
        (Some(Class::Word), _) | (_, Some(Class::Word)) => Class::Word,
        (_, Some(kind)) | (Some(kind), None) => kind,
        (None, None) => return Ok(at..at),
    };
    let same = |c| class(c) == kind;
    Ok(skip_left(text, at, range.start, same)?..skip_right(text, at, range.end, same)?)
}

/// Whether `range` is not part of a longer word.
pub(crate) fn is_whole_word(text: &Text, range: &Range<usize>) -> Result<bool> {
    let word = |c: Option<char>| c.is_some_and(|c| class(c) == Class::Word);
    let (_, first) = line_of(text, range.start)?;
    let (_, last) = line_of(text, range.end)?;
    Ok(!word(char_before(text, range.start, first.start)?) && !word(char_at(text, range.end, last.end)?))
}

/// Line numbers of the first and last line that a selection touches. A selection that
/// ends at the start of a line does not touch that line.
pub(crate) fn lines_of(text: &Text, s: &Selection) -> Result<(usize, usize)> {
    let first = text.line_at(s.start())?;
    let last = text.line_at(s.end())?;
    let at_start = last > first && text.line_range(last)?.start == s.end();
    Ok((first, last - at_start as usize))
}

/// Spaces and tabs at the start of a line.
pub(crate) fn indentation(text: &Text, line: &Range<usize>) -> Result<Range<usize>> {
    Ok(line.start..skip_right(text, line.start, line.end, |c| c == ' ' || c == '\t')?)
}

/// Moves up or down by lines. `None` when there are not that many.
pub(crate) fn vertical(
    text: &Text,
    s: &Selection,
    from: usize,
    lines: isize,
    tab: usize,
) -> Result<Option<Selection>> {
    let (line, range) = line_of(text, from)?;
    let goal = match s.goal {
        Some(goal) => goal,
        None => column_at(text, &range, from, tab)?,
    };
    let target = line.checked_add_signed(lines).filter(|l| *l < text.line_count());
    let Some(target) = target else { return Ok(None) };
    let head = position_at(text, &text.line_range(target)?, goal, tab)?;
    Ok(Some(Selection { anchor: head, head, goal: Some(goal) }))
}

/// Moves one selection. `page` is the number of lines in a page, and `tab` the columns in
/// a tab.
pub(crate) fn moved(
    text: &Text,
    s: &Selection,
    motion: Motion,
    extend: bool,
    (page, tab): (usize, usize),
) -> Result<Selection> {
    let collapse = !extend && !s.is_empty();
    let up_down = |lines: isize| -> Result<Selection> {
        let from = match (collapse, lines < 0) {
            (false, _) => s.head,
            (true, true) => s.start(),
            (true, false) => s.end(),
        };
        // Near an end, a page goes as far as there are lines.
        let line = text.line_at(from)?;
        let most = if lines < 0 { line } else { text.line_count() - 1 - line };
        let fits = lines.signum() * lines.unsigned_abs().min(most) as isize;
        let lines = if fits == 0 { lines } else { fits };
        Ok(vertical(text, s, from, lines, tab)?.unwrap_or_else(|| Selection {
            goal: s.goal,
            ..Selection::cursor(if lines < 0 { 0 } else { text.len() })
        }))
    };
    let mut new = match motion {
        Motion::Up => up_down(-1)?,
        Motion::Down => up_down(1)?,
        Motion::PageUp => up_down(-(page.max(1) as isize))?,
        Motion::PageDown => up_down(page.max(1) as isize)?,
        Motion::Left if collapse => Selection::cursor(s.start()),
        Motion::Right if collapse => Selection::cursor(s.end()),
        Motion::Left => Selection::cursor(previous(text, s.head)?),
        Motion::Right => Selection::cursor(next(text, s.head)?),
        Motion::WordLeft => Selection::cursor(word_left(text, s.head)?),
        Motion::WordRight => Selection::cursor(word_right(text, s.head)?),
        Motion::LineStart => {
            let (_, range) = line_of(text, s.head)?;
            let first = indentation(text, &range)?.end;
            Selection::cursor(if s.head == first { range.start } else { first })
        }
        // Going down from the end of a line follows the ends of lines.
        Motion::LineEnd => {
            let (_, range) = line_of(text, s.head)?;
            Selection { goal: Some(usize::MAX), ..Selection::cursor(range.end) }
        }
        Motion::DocumentStart => Selection::cursor(0),
        Motion::DocumentEnd => Selection::cursor(text.len()),
    };
    if extend {
        new.anchor = s.anchor;
    }
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All stops from one end to the other.
    fn stops(text: &Text, mut at: usize, step: fn(&Text, usize) -> Result<usize>) -> Vec<usize> {
        let mut out = vec![at];
        loop {
            let new = step(text, at).unwrap();
            if new == at {
                return out;
            }
            out.push(new);
            at = new;
        }
    }

    #[test]
    fn characters_are_what_people_see() {
        // Combining accent, family emoji, flag, Hindi syllables and a Windows ending.
        let s = "e\u{301}👨‍👩‍👧🇮🇳नमस्ते\r\nz";
        let text = Text::from(s);
        let mut expected: Vec<_> = s.grapheme_indices(true).map(|(i, _)| i).collect();
        expected.push(s.len());
        let right = stops(&text, 0, next);
        assert_eq!(right, expected);
        let mut left = stops(&text, s.len(), previous);
        left.reverse();
        assert_eq!(left, expected);
    }

    #[test]
    fn words() {
        let text = Text::from("let  naïve_x = foo(1);\n\n  end");
        let s = text.string(0..text.len()).unwrap();
        let pieces = |stops: Vec<usize>| -> Vec<String> {
            stops.windows(2).map(|w| s[w[0].min(w[1])..w[0].max(w[1])].to_string()).collect()
        };
        assert_eq!(
            pieces(stops(&text, 0, word_right)),
            ["let", "  naïve_x", " =", " foo", "(", "1", ");", "\n", "\n", "  end"]
        );
        assert_eq!(
            pieces(stops(&text, s.len(), word_left)),
            ["end", "  ", "\n", "\n", ");", "1", "(", "foo", "= ", "naïve_x ", "let  "]
        );
        assert_eq!(word_around(&text, 9).unwrap(), 5..13);
        assert_eq!(word_around(&text, 13).unwrap(), 5..13, "at its end");
        assert_eq!(word_around(&text, 4).unwrap(), 3..5, "spaces");
        assert_eq!(word_around(&text, 24).unwrap(), 24..24, "empty line");
    }

    #[test]
    fn one_huge_line_stays_quick() {
        let text = Text::from("x".repeat(20_000_000).as_str());
        let start = std::time::Instant::now();
        assert_eq!(next(&text, 10_000_000).unwrap(), 10_000_001);
        assert_eq!(previous(&text, 10_000_000).unwrap(), 9_999_999);
        assert_eq!(word_right(&text, 5).unwrap(), 5 + (1 << 20));
        assert!(start.elapsed().as_secs() < 2);
    }

    #[test]
    fn stray_bytes_can_be_passed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f"), b"a\xFF\xE0\xA0b\n").unwrap();
        let recovery = editor_text::Recovery::open(dir.path().join("r")).unwrap();
        let document = editor_text::Document::open(dir.path().join("f"), &recovery).unwrap();
        assert_eq!(stops(document.text(), 0, next), [0, 1, 2, 4, 5, 6]);
        assert_eq!(stops(document.text(), 6, previous), [6, 5, 4, 2, 1, 0]);
    }
}
