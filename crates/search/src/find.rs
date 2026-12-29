//! Search and replace. Text is read in order into a sliding window, so a large
//! file is never held whole.
//!
//! # Patterns that span lines
//!
//! A pattern that cannot match a line break (most of them) is found wherever it
//! is, however long the lines are, with one limit: a single match longer than
//! 1 MB may be cut short or missed.
//!
//! A pattern that can match a line break (`\n`, `\s`, `[^x]`, `(?s).`) also works
//! across lines, with the same 1 MB limit on the length of one match. `^` and `$`
//! mean the start and end of a line, `\r\n` counts as one line ending, and `.`
//! does not match it. A line break in a plain (not regex) search matches both
//! `\n` and `\r\n`.
//!
//! # Time
//!
//! The regex engine never backtracks, so no pattern takes exponential time. A
//! few patterns that must look far ahead for every match (such as `a.*b|a` on a
//! very long line) still slow down with the length of the line.
//!
//! Bytes that are not UTF-8 are passed over: `.` and classes do not match them.

use crate::{Cancel, Error, Result};
use editor_text::{Edit, Text};
use regex::bytes::{Regex, RegexBuilder};
use regex_syntax::hir::{Class, Hir, HirKind};
use std::ops::{ControlFlow, Range};

/// Bytes read at a time.
const CHUNK: usize = 64 * 1024;
/// Longest match that is guaranteed to be found.
const MAX_MATCH: usize = 1024 * 1024;
/// Bytes kept around a match, for word boundaries and line previews.
pub(crate) const CONTEXT: usize = 256;

#[derive(Clone, Debug, Default)]
pub struct Query {
    pub pattern: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

/// A compiled [`Query`].
#[derive(Clone, Debug)]
pub struct Pattern {
    re: Regex,
    regex: bool,
    multiline: bool,
    chunk: usize,
    /// Bytes that must follow a match's start before it can be trusted.
    margin: usize,
    keep: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Count {
    pub matches: usize,
    /// There are more than `matches`.
    pub capped: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Hit {
    pub range: Range<usize>,
    /// The search passed the end (or start) of the text.
    pub wrapped: bool,
}

/// Receives the matches of a scan. `window` starts at position `base`.
pub(crate) trait Sink {
    /// Returns false to stop.
    fn found(&mut self, window: &[u8], base: usize, range: Range<usize>) -> Result<bool>;

    /// The first `gone` bytes of the window are about to be dropped.
    fn discard(&mut self, _window: &[u8], _base: usize, _gone: usize) {}
}

impl<F: FnMut(&[u8], usize, Range<usize>) -> Result<bool>> Sink for F {
    fn found(&mut self, window: &[u8], base: usize, range: Range<usize>) -> Result<bool> {
        self(window, base, range)
    }
}

impl Pattern {
    pub fn new(query: &Query) -> Result<Self> {
        if query.pattern.is_empty() {
            return Err(Error::Pattern("empty".into()));
        }
        let mut source = if query.regex {
            query.pattern.clone()
        } else {
            regex::escape(&query.pattern.replace("\r\n", "\n")).replace('\n', "\r?\n")
        };
        let build = |source: &str| {
            RegexBuilder::new(source)
                .case_insensitive(!query.case_sensitive)
                .multi_line(true)
                .crlf(true)
                .build()
                .map_err(|e| Error::Pattern(e.to_string()))
        };
        let mut re = build(&source)?;
        if query.whole_word {
            // Compiled alone first, so that wrapping cannot make a broken pattern valid.
            source = format!(r"\b{{start-half}}(?:{source})\b{{end-half}}");
            re = build(&source)?;
        }
        let hir = regex_syntax::ParserBuilder::new()
            .case_insensitive(!query.case_sensitive)
            .multi_line(true)
            .crlf(true)
            .utf8(false)
            .build()
            .parse(&source)
            .map_err(|e| Error::Pattern(e.to_string()))?;
        let reach = hir.properties().maximum_len().map_or(MAX_MATCH, |n| n.min(MAX_MATCH));
        Ok(Self {
            re,
            regex: query.regex,
            multiline: has_newline(&hir),
            chunk: CHUNK,
            margin: (reach + 4).max(CONTEXT),
            keep: CONTEXT,
        })
    }

    /// Calls `f` with every match, in order.
    pub fn for_each(
        &self,
        text: &Text,
        cancel: &Cancel,
        mut f: impl FnMut(Range<usize>) -> ControlFlow<()>,
    ) -> Result<()> {
        self.in_text(text, 0, cancel, &mut |_: &[u8], _, range| Ok(f(range).is_continue()))
    }

    /// Calls `f` with the matches that touch `range`, reading little more than that, for
    /// drawing the visible lines. Start at a line start to agree with a full search. A
    /// pattern that spans many lines may miss a match that began before `range`.
    pub fn in_range(
        &self,
        text: &Text,
        range: Range<usize>,
        cancel: &Cancel,
        mut f: impl FnMut(Range<usize>) -> ControlFlow<()>,
    ) -> Result<()> {
        // A few lines more, for matches that go on below.
        let end = text.len().min(range.end.saturating_add(16 * CONTEXT));
        self.in_text(&text.slice(0..end)?, range.start, cancel, &mut |_: &[u8], _, found: Range<usize>| {
            Ok(found.start < range.end && f(found).is_continue())
        })
    }

    /// Like [`for_each`](Self::for_each), with up to `size` matches at a time.
    pub fn batches(
        &self,
        text: &Text,
        size: usize,
        cancel: &Cancel,
        mut f: impl FnMut(Vec<Range<usize>>) -> ControlFlow<()>,
    ) -> Result<()> {
        let mut batch = Vec::new();
        let mut stopped = false;
        self.for_each(text, cancel, |range| {
            batch.push(range);
            if batch.len() >= size.max(1) {
                stopped = f(std::mem::take(&mut batch)).is_break();
            }
            if stopped { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
        })?;
        if !stopped && !batch.is_empty() {
            let _ = f(batch);
        }
        Ok(())
    }

    pub fn count(&self, text: &Text, cap: usize, cancel: &Cancel) -> Result<Count> {
        let mut count = Count { matches: 0, capped: false };
        self.for_each(text, cancel, |_| {
            if count.matches == cap {
                count.capped = true;
                return ControlFlow::Break(());
            }
            count.matches += 1;
            ControlFlow::Continue(())
        })?;
        Ok(count)
    }

    /// The first match after `selection` (an empty range is a cursor), wrapping.
    pub fn next(&self, text: &Text, selection: Range<usize>, cancel: &Cancel) -> Result<Option<Hit>> {
        let first = |from: usize, skip: Option<&Range<usize>>| {
            let mut found = None;
            self.in_text(text, from, cancel, &mut |_: &[u8], _, range| {
                if skip == Some(&range) {
                    return Ok(true);
                }
                found = Some(range);
                Ok(false)
            })?;
            Ok::<_, Error>(found)
        };
        if let Some(range) = first(selection.end.min(text.len()), Some(&selection))? {
            return Ok(Some(Hit { range, wrapped: false }));
        }
        Ok(first(0, None)?.map(|range| Hit { range, wrapped: true }))
    }

    /// The last match before `selection`, wrapping.
    pub fn previous(&self, text: &Text, selection: Range<usize>, cancel: &Cancel) -> Result<Option<Hit>> {
        let before = selection.start.min(text.len());
        if let Some(range) = self.last(text, before, Some(&selection), cancel)? {
            return Ok(Some(Hit { range, wrapped: false }));
        }
        Ok(self.last(text, text.len(), None, cancel)?.map(|range| Hit { range, wrapped: true }))
    }

    /// The last match ending at or before `end`.
    fn last(
        &self,
        text: &Text,
        end: usize,
        skip: Option<&Range<usize>>,
        cancel: &Cancel,
    ) -> Result<Option<Range<usize>>> {
        let mut back = self.chunk;
        loop {
            // Looks at a stretch before `end`, longer each time. Starting at a line
            // start gives the same matches as a forward search; a pattern that
            // crosses lines has no such point, so it starts at the top.
            let from = if self.multiline || back >= end {
                0
            } else {
                text.line_range(text.line_at(end - back)?)?.start
            };
            let mut found = None;
            self.in_text(text, from, cancel, &mut |_: &[u8], _, range: Range<usize>| {
                if range.start > end {
                    return Ok(false);
                }
                if range.end <= end && skip != Some(&range) {
                    found = Some(range);
                }
                Ok(true)
            })?;
            if found.is_some() || from == 0 {
                return Ok(found);
            }
            back = back.saturating_mul(4);
        }
    }

    /// The edit that replaces the match at `range`, or `None` if there is no match
    /// there any more. In a regex search `$1`, `${name}` and `$$` work in `with`.
    pub fn replacement(
        &self,
        text: &Text,
        range: Range<usize>,
        with: &str,
        cancel: &Cancel,
    ) -> Result<Option<Edit>> {
        let mut edit = None;
        self.in_text(text, range.start, cancel, &mut |window: &[u8], base, found: Range<usize>| {
            if found == range {
                edit = Some(self.edit(window, base, found, with)?);
            }
            Ok(false)
        })?;
        Ok(edit)
    }

    /// Edits for every match, ready for one call to `Buffer::edit`.
    pub fn replace_all(&self, text: &Text, with: &str, limit: usize, cancel: &Cancel) -> Result<Vec<Edit>> {
        let mut edits = Vec::new();
        self.in_text(text, 0, cancel, &mut |window: &[u8], base, range| {
            if edits.len() == limit {
                return Err(Error::TooMany);
            }
            edits.push(self.edit(window, base, range, with)?);
            Ok(true)
        })?;
        Ok(edits)
    }

    fn edit(&self, window: &[u8], base: usize, range: Range<usize>, with: &str) -> Result<Edit> {
        if !self.regex || !with.contains('$') {
            return Ok(Edit::new(range, with));
        }
        let mut out = Vec::new();
        if let Some(captures) = self.re.captures_at(window, range.start - base) {
            captures.expand(with.as_bytes(), &mut out);
        }
        Ok(Edit::new(range, String::from_utf8(out).map_err(|_| Error::NotUtf8)?))
    }

    fn in_text(&self, text: &Text, from: usize, cancel: &Cancel, sink: &mut impl Sink) -> Result<()> {
        let from = from.min(text.len());
        let len = text.len();
        let mut at = from.saturating_sub(self.keep);
        let fill = |window: &mut Vec<u8>, want: usize| {
            let end = len.min(at.saturating_add(want));
            text.read(at..end, |part| {
                window.extend_from_slice(part);
                Ok::<_, Error>(())
            })?;
            at = end;
            Ok(end == len)
        };
        self.scan(from, &|| cancel.is_cancelled(), fill, sink)
    }

    /// `fill` appends about `want` more bytes and says whether that was the end. Its
    /// first byte must be at `from` less the kept context.
    pub(crate) fn scan(
        &self,
        from: usize,
        stop: &dyn Fn() -> bool,
        mut fill: impl FnMut(&mut Vec<u8>, usize) -> Result<bool>,
        sink: &mut impl Sink,
    ) -> Result<()> {
        let mut window = Vec::new();
        let mut base = from.saturating_sub(self.keep);
        let mut at = from;
        let mut last_end = usize::MAX;
        loop {
            if stop() {
                return Err(Error::Cancelled);
            }
            // Doubling when nothing can be dropped keeps rescans of a long line cheap.
            let want = window.len().max(self.chunk);
            let done = fill(&mut window, want)?;
            let end = base + window.len();
            // Matches that start before `safe` cannot change when more text arrives.
            let safe = if done {
                usize::MAX
            } else {
                let by_length = end.saturating_sub(self.margin);
                match memchr::memrchr(b'\n', &window) {
                    Some(i) if !self.multiline => by_length.max(base + i + 1),
                    _ => by_length,
                }
            };
            let mut found = 0u32;
            while at < safe && at <= end {
                let Some(m) = self.re.find_at(&window, at - base) else { break };
                let range = base + m.start()..base + m.end();
                if range.start >= safe {
                    break;
                }
                found = found.wrapping_add(1);
                if found.is_multiple_of(256) && stop() {
                    return Err(Error::Cancelled);
                }
                let empty = range.is_empty();
                at = range.end + usize::from(empty);
                // As in the regex crate, no empty match right after another match.
                if (empty && range.end == last_end) || splits(&window, m.start()) || splits(&window, m.end())
                {
                    continue;
                }
                last_end = range.end;
                if !sink.found(&window, base, range)? {
                    return Ok(());
                }
            }
            if done {
                return Ok(());
            }
            at = at.max(safe);
            let gone = at.saturating_sub(self.keep).saturating_sub(base).min(window.len());
            sink.discard(&window, base, gone);
            window.drain(..gone);
            base += gone;
        }
    }
}

/// Whether position `i` is inside a valid multi-byte character.
pub(crate) fn splits(bytes: &[u8], i: usize) -> bool {
    let continues = |b: u8| b & 0xC0 == 0x80;
    if !bytes.get(i).is_some_and(|&b| continues(b)) {
        return false;
    }
    let from = i.saturating_sub(3);
    let Some(lead) = bytes[from..i].iter().rposition(|&b| !continues(b)).map(|n| from + n) else {
        return false;
    };
    let width = match bytes[lead] {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return false,
    };
    lead + width > i && bytes.get(lead..lead + width).is_some_and(|b| std::str::from_utf8(b).is_ok())
}

/// Whether a match can contain a line break.
fn has_newline(hir: &Hir) -> bool {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => false,
        HirKind::Literal(literal) => literal.0.contains(&b'\n'),
        HirKind::Class(Class::Unicode(c)) => c.ranges().iter().any(|r| (r.start()..=r.end()).contains(&'\n')),
        HirKind::Class(Class::Bytes(c)) => c.ranges().iter().any(|r| (r.start()..=r.end()).contains(&b'\n')),
        HirKind::Repetition(r) => has_newline(&r.sub),
        HirKind::Capture(c) => has_newline(&c.sub),
        HirKind::Concat(all) | HirKind::Alternation(all) => all.iter().any(has_newline),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The simple way: the whole text at once.
    fn reference(pattern: &Pattern, bytes: &[u8]) -> Vec<Range<usize>> {
        let found = pattern.re.find_iter(bytes).map(|m| m.range());
        found.filter(|r| !splits(bytes, r.start) && !splits(bytes, r.end)).collect()
    }

    fn random(seed: &mut u64, below: usize) -> usize {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*seed >> 33) as usize % below
    }

    /// Tiny windows put an edge inside every kind of match and character.
    #[test]
    fn windows_agree_with_searching_the_whole_text() {
        const PARTS: [&str; 14] =
            ["a", "b", "ab", " ", "\n", "\r\n", "é", "日本", "🎉", "_", "A", "foo", ".", "É"];
        const QUERIES: [(&str, bool); 22] = [
            ("a", false),
            ("ab", false),
            ("é", false),
            ("a\nb", false),
            ("🎉", false),
            (".", true),
            (".*", true),
            ("a+", true),
            ("^", true),
            ("$", true),
            ("^a", true),
            ("b$", true),
            (r"\b", true),
            ("x*", true),
            (r"\s+", true),
            ("a[^b]{0,3}b", true),
            ("(?s)a.{2}", true),
            ("[é日]+", true),
            (r"\w+", true),
            (r"\Afoo", true),
            (r"foo\z", true),
            ("foo|fooab", true),
        ];
        let mut seed = 7;
        for round in 0..300 {
            let mut text = Text::default();
            let mut pieces = String::new();
            for _ in 0..random(&mut seed, 60) {
                pieces.push_str(PARTS[random(&mut seed, PARTS.len())]);
            }
            if round % 2 == 0 {
                text = Text::from(pieces.as_str());
            } else {
                // Inserting part by part splits the text into many pieces.
                let mut buffer = editor_text::Buffer::default();
                for c in pieces.chars().rev() {
                    let edit = Edit::new(0..0, c.to_string());
                    buffer.edit(vec![edit], editor_text::EditKind::Step).unwrap();
                    text = buffer.text().clone();
                }
            }
            let bytes = text.bytes(0..text.len()).unwrap();
            for (source, regex) in QUERIES {
                for whole_word in [false, true] {
                    let query =
                        Query { pattern: source.into(), regex, whole_word, case_sensitive: round % 3 == 0 };
                    let mut pattern = Pattern::new(&query).unwrap();
                    let expected = reference(&pattern, &bytes);
                    pattern.chunk = 1 + random(&mut seed, 9);
                    pattern.keep = 4 + random(&mut seed, 3);
                    // Long enough for every match in these texts.
                    pattern.margin = pattern.margin.min(700);
                    if source.len() < 4 {
                        pattern.margin = if pattern.margin < 700 { 12 } else { 700 };
                    }
                    let mut found = Vec::new();
                    pattern
                        .for_each(&text, &Cancel::default(), |r| {
                            found.push(r);
                            ControlFlow::Continue(())
                        })
                        .unwrap();
                    assert_eq!(found, expected, "{source:?} word {whole_word} in {pieces:?}");

                    let cursor = random(&mut seed, bytes.len() + 1);
                    let cursor = (0..=cursor).rev().find(|&i| !splits(&bytes, i)).unwrap();
                    if !pattern.multiline {
                        let line = text.line_range(text.line_at(cursor).unwrap()).unwrap().start;
                        let full = expected.iter().rfind(|r| r.end <= cursor && **r != (cursor..cursor));
                        let got = pattern.last(&text, cursor, Some(&(cursor..cursor)), &Cancel::default());
                        assert_eq!(
                            got.unwrap().as_ref(),
                            full,
                            "{source:?} before {cursor} ({line}) in {pieces:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn knows_which_patterns_cross_lines() {
        for (source, expected) in
            [("a.b", false), (r"a\sb", true), ("[^a]", true), ("(?s).", true), (r"\w+$", false)]
        {
            let query = Query { pattern: source.into(), regex: true, ..Query::default() };
            assert_eq!(Pattern::new(&query).unwrap().multiline, expected, "{source}");
        }
    }
}
