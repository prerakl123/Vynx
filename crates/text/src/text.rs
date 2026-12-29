//! Immutable text as a balanced tree (a treap) of pieces. Edits copy only the path
//! to the changed piece and share everything else with earlier versions.

use crate::{
    Error, Result,
    source::{BLOCK, FileSource, Piece, Source},
};
use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

/// Typing extends the piece before the cursor until it reaches this size, so a
/// session does not leave one piece per key press.
const GROW: usize = 1024;

type Link = Option<Arc<Node>>;

struct Node {
    piece: Piece,
    priority: u32,
    left: Link,
    right: Link,
    len: usize,
    newlines: usize,
}

/// Positions are byte offsets. Lines are numbered from 0 and end with `\n`.
#[derive(Clone, Default)]
pub struct Text {
    root: Link,
}

impl From<&str> for Text {
    fn from(s: &str) -> Self {
        Self::from_bytes(s.as_bytes())
    }
}

impl Text {
    pub(crate) fn from_bytes(bytes: &[u8]) -> Self {
        Self::from_shared(bytes.into(), 0)
    }

    /// Uses `data` from `start` onwards.
    pub(crate) fn from_shared(data: Arc<[u8]>, start: usize) -> Self {
        let mut root = None;
        let mut at = start;
        while at < data.len() {
            let len = BLOCK.min(data.len() - at);
            root = merge(root, leaf(Piece::memory(data.clone(), at, len)));
            at += len;
        }
        Self { root }
    }

    /// `newlines` has one count per block, for the bytes after `skip` in block 0.
    pub(crate) fn from_file(source: Arc<FileSource>, len: usize, skip: usize, newlines: &[usize]) -> Self {
        let mut root = None;
        for (n, &newlines) in newlines.iter().enumerate() {
            let start = if n == 0 { skip } else { n * BLOCK };
            let len = ((n + 1) * BLOCK).min(len) - start;
            if len > 0 {
                let source = Source::File(source.clone());
                root = merge(root, leaf(Piece { source, start, len, newlines }));
            }
        }
        Self { root }
    }

    pub fn len(&self) -> usize {
        len(&self.root)
    }

    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// Always at least 1.
    pub fn line_count(&self) -> usize {
        newlines(&self.root) + 1
    }

    /// The part of the text in `range`, sharing its storage.
    pub fn slice(&self, range: Range<usize>) -> Result<Text> {
        self.check(&range)?;
        let (rest, _) = split(&self.root, range.end)?;
        let (_, root) = split(&rest, range.start)?;
        Ok(Text { root })
    }

    pub(crate) fn replace(&self, range: Range<usize>, with: &Text) -> Result<Text> {
        self.check(&range)?;
        let (before, rest) = split(&self.root, range.start)?;
        let (_, after) = split(&rest, range.end - range.start)?;
        Ok(Text { root: merge(join(before, &with.root)?, after) })
    }

    pub(crate) fn concat(&self, other: &Text) -> Result<Text> {
        Ok(Text { root: join(self.root.clone(), &other.root)? })
    }

    fn check(&self, range: &Range<usize>) -> Result<()> {
        if range.start <= range.end && range.end <= self.len() { Ok(()) } else { Err(Error::BadRange) }
    }

    /// Calls `f` with the bytes of `range`, in order and in parts.
    pub fn read<E: From<Error>>(
        &self,
        range: Range<usize>,
        mut f: impl FnMut(&[u8]) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), E> {
        self.check(&range)?;
        visit(&self.root, range, &mut f)
    }

    pub fn bytes(&self, range: Range<usize>) -> Result<Vec<u8>> {
        self.check(&range)?;
        let mut out = Vec::with_capacity(range.len());
        self.read(range, |part| {
            out.extend_from_slice(part);
            Ok::<_, Error>(())
        })?;
        Ok(out)
    }

    /// For display: invalid UTF-8 becomes replacement characters.
    pub fn string(&self, range: Range<usize>) -> Result<String> {
        let bytes = self.bytes(range)?;
        Ok(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
    }

    /// Range of a line without its line ending. A line can be as long as the file,
    /// so clip the range before reading if only part of it is visible.
    pub fn line_range(&self, line: usize) -> Result<Range<usize>> {
        if line >= self.line_count() {
            return Err(Error::BadRange);
        }
        let start = if line == 0 { 0 } else { after_newline(&self.root, line)? };
        if line + 1 == self.line_count() {
            return Ok(start..self.len());
        }
        let mut end = after_newline(&self.root, line + 1)? - 1;
        if end > start && self.bytes(end - 1..end)? == b"\r" {
            end -= 1;
        }
        Ok(start..end)
    }

    /// A line for display, without its line ending.
    pub fn line(&self, line: usize) -> Result<String> {
        self.string(self.line_range(line)?)
    }

    /// The line that contains `position`.
    pub fn line_at(&self, position: usize) -> Result<usize> {
        self.check(&(position..position))?;
        let (mut link, mut at, mut lines) = (&self.root, position, 0);
        while let Some(node) = link {
            let left = len(&node.left);
            if at < left {
                link = &node.left;
                continue;
            }
            lines += newlines(&node.left);
            at -= left;
            if at < node.piece.len {
                return Ok(lines + node.piece.with(|b| crate::source::count_newlines(&b[..at]))?);
            }
            lines += node.piece.newlines;
            at -= node.piece.len;
            link = &node.right;
        }
        Ok(lines)
    }

    /// False inside a valid multi-byte character. Stray bytes count as characters,
    /// so text that is not UTF-8 can still be edited.
    pub fn is_char_boundary(&self, position: usize) -> Result<bool> {
        self.check(&(position..position))?;
        let from = position.saturating_sub(3);
        let near = self.bytes(from..self.len().min(position + 3))?;
        let at = position - from;
        if near.get(at).is_none_or(|b| b & 0xC0 != 0x80) {
            return Ok(true);
        }
        let Some(lead) = near[..at].iter().rposition(|b| b & 0xC0 != 0x80) else {
            return Ok(true);
        };
        let width = match near[lead] {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => return Ok(true),
        };
        let inside =
            lead + width > at && near.get(lead..lead + width).is_some_and(|b| std::str::from_utf8(b).is_ok());
        Ok(!inside)
    }

    /// Bytes this text keeps in memory, ignoring sharing with other texts.
    pub(crate) fn memory(&self) -> usize {
        fn sum(link: &Link) -> usize {
            link.as_ref().map_or(0, |n| {
                let own = match n.piece.source {
                    Source::Memory(_) => n.piece.len,
                    Source::File(_) => 0,
                };
                own + size_of::<Node>() + sum(&n.left) + sum(&n.right)
            })
        }
        sum(&self.root)
    }
}

fn len(link: &Link) -> usize {
    link.as_ref().map_or(0, |n| n.len)
}

fn newlines(link: &Link) -> usize {
    link.as_ref().map_or(0, |n| n.newlines)
}

fn node(piece: Piece, priority: u32, left: Link, right: Link) -> Link {
    let total = len(&left) + piece.len + len(&right);
    let lines = newlines(&left) + piece.newlines + newlines(&right);
    Some(Arc::new(Node { piece, priority, left, right, len: total, newlines: lines }))
}

fn leaf(piece: Piece) -> Link {
    // SplitMix64: priorities only need to be well spread, not secret.
    static SEED: AtomicU64 = AtomicU64::new(0);
    let mut z = SEED.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    node(piece, (z >> 32) as u32, None, None)
}

fn merge(a: Link, b: Link) -> Link {
    match (a, b) {
        (None, link) | (link, None) => link,
        (Some(a), Some(b)) if a.priority >= b.priority => {
            node(a.piece.clone(), a.priority, a.left.clone(), merge(a.right.clone(), Some(b)))
        }
        (Some(a), Some(b)) => {
            node(b.piece.clone(), b.priority, merge(Some(a), b.left.clone()), b.right.clone())
        }
    }
}

fn split(link: &Link, at: usize) -> Result<(Link, Link)> {
    let Some(n) = link else { return Ok((None, None)) };
    if at == 0 {
        return Ok((None, link.clone()));
    }
    if at >= n.len {
        return Ok((link.clone(), None));
    }
    let left = len(&n.left);
    if at <= left {
        let (a, b) = split(&n.left, at)?;
        Ok((a, node(n.piece.clone(), n.priority, b, n.right.clone())))
    } else if at >= left + n.piece.len {
        let (a, b) = split(&n.right, at - left - n.piece.len)?;
        Ok((node(n.piece.clone(), n.priority, n.left.clone(), a), b))
    } else {
        let (a, b) = n.piece.split(at - left)?;
        // The second half needs its own priority, or repeated splits of one piece
        // would build a long chain of equal ones.
        Ok((node(a, n.priority, n.left.clone(), None), merge(leaf(b), n.right.clone())))
    }
}

/// Like `merge`, but grows the last piece of `a` when `b` is a small insertion.
fn join(a: Link, b: &Link) -> Result<Link> {
    if let Some(n) = b
        && n.left.is_none()
        && n.right.is_none()
        && let Some(grown) = grow(&a, &n.piece)?
    {
        return Ok(Some(grown));
    }
    Ok(merge(a, b.clone()))
}

fn grow(link: &Link, extra: &Piece) -> Result<Option<Arc<Node>>> {
    let Some(n) = link else { return Ok(None) };
    if n.right.is_some() {
        let right = grow(&n.right, extra)?;
        return Ok(right.and_then(|r| node(n.piece.clone(), n.priority, n.left.clone(), Some(r))));
    }
    if n.piece.len + extra.len > GROW || !matches!(n.piece.source, Source::Memory(_)) {
        return Ok(None);
    }
    let mut data = Vec::with_capacity(n.piece.len + extra.len);
    n.piece.with(|b| data.extend_from_slice(b))?;
    extra.with(|b| data.extend_from_slice(b))?;
    let len = data.len();
    Ok(node(Piece::memory(data.into(), 0, len), n.priority, n.left.clone(), None))
}

fn visit<E: From<Error>>(
    link: &Link,
    range: Range<usize>,
    f: &mut impl FnMut(&[u8]) -> std::result::Result<(), E>,
) -> std::result::Result<(), E> {
    let Some(n) = link else { return Ok(()) };
    if range.is_empty() {
        return Ok(());
    }
    let left = len(&n.left);
    let after = left + n.piece.len;
    if range.start < left {
        visit(&n.left, range.start..range.end.min(left), f)?;
    }
    let (from, to) = (range.start.max(left), range.end.min(after));
    if from < to {
        n.piece.with(|b| f(&b[from - left..to - left]))??;
    }
    if range.end > after {
        visit(&n.right, range.start.max(after) - after..range.end - after, f)?;
    }
    Ok(())
}

/// Position just after the `nth` newline, counting from 1.
fn after_newline(link: &Link, mut nth: usize) -> Result<usize> {
    let (mut link, mut at) = (link, 0);
    while let Some(n) = link {
        let left = newlines(&n.left);
        if nth <= left {
            link = &n.left;
            continue;
        }
        nth -= left;
        at += len(&n.left);
        if nth <= n.piece.newlines {
            let found = n.piece.with(|b| memchr::memchr_iter(b'\n', b).nth(nth - 1))?;
            return found.map(|i| at + i + 1).ok_or(Error::BadRange);
        }
        nth -= n.piece.newlines;
        at += n.piece.len;
        link = &n.right;
    }
    Err(Error::BadRange)
}
