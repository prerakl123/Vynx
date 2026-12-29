//! A unified diff made straight from the edits, which already say what changed.

use editor_text::{Result, Text};
use std::{io::Write as _, ops::Range, path::Path};

/// Unchanged lines shown around a change.
const CONTEXT: usize = 3;

/// Lines `first..first + old` of the old text, and what replaces them.
struct Block {
    first: usize,
    old: usize,
    new: Vec<u8>,
}

/// Where line `line` starts; the end of the text for the line after the last.
pub(crate) fn line_start(text: &Text, line: usize) -> Result<usize> {
    if line >= text.line_count() { Ok(text.len()) } else { Ok(text.line_range(line)?.start) }
}

/// Lines of `bytes` with their endings.
fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.split_inclusive(|&b| b == b'\n')
}

/// `edits` are sorted and do not overlap. The result is cut after a whole line
/// when it would pass `max` bytes, and the flag says so.
pub(crate) fn unified(
    path: &Path,
    text: &Text,
    edits: &[(Range<usize>, &str)],
    max: usize,
) -> Result<(Vec<u8>, bool)> {
    let blocks = blocks(text, edits)?;
    let mut out = Vec::new();
    if blocks.is_empty() {
        return Ok((out, false));
    }
    // A line break in a name must not look like a line of the diff.
    let name = path.to_string_lossy().replace('\n', "\\n").replace('\r', "\\r");
    let name = if cfg!(windows) { name.replace('\\', "/") } else { name };
    let _ = write!(out, "--- a/{name}\n+++ b/{name}\n");
    // Lines that exist: the empty one after a final line break does not count.
    let count = text.line_count() - usize::from(line_start(text, text.line_count() - 1)? == text.len());
    let mut moved: isize = 0;
    let mut i = 0;
    while i < blocks.len() && out.len() <= max {
        let mut j = i + 1;
        while j < blocks.len() && blocks[j].first <= blocks[j - 1].first + blocks[j - 1].old + 2 * CONTEXT {
            j += 1;
        }
        let from = blocks[i].first.saturating_sub(CONTEXT);
        let last = &blocks[j - 1];
        let to = (last.first + last.old + CONTEXT).min(count);
        let added: isize = blocks[i..j].iter().map(|b| lines(&b.new).count() as isize - b.old as isize).sum();
        let (old_len, new_len) = (to - from, (to - from).saturating_add_signed(added));
        // An empty range names the line before it.
        let at = |line: usize, len: usize| line + usize::from(len > 0);
        let new_from = from.saturating_add_signed(moved);
        let _ = writeln!(out, "@@ -{},{old_len} +{},{new_len} @@", at(from, old_len), at(new_from, new_len));
        let mut line = from;
        for block in &blocks[i..j] {
            if out.len() > max {
                break;
            }
            keep(&mut out, text, line..block.first, max)?;
            let old =
                text.bytes(line_start(text, block.first)?..line_start(text, block.first + block.old)?)?;
            lines(&old).for_each(|l| put(&mut out, b'-', l, max));
            lines(&block.new).for_each(|l| put(&mut out, b'+', l, max));
            line = block.first + block.old;
        }
        keep(&mut out, text, line..to, max)?;
        moved += added;
        i = j;
    }
    let cut = out.len() > max;
    if cut {
        out.truncate(max);
        out.truncate(memchr::memrchr(b'\n', &out).map_or(0, |i| i + 1));
    }
    Ok((out, cut))
}

/// Stops adding once over the limit, so a huge change does not fill memory.
fn put(out: &mut Vec<u8>, sign: u8, line: &[u8], max: usize) {
    if out.len() > max {
        return;
    }
    out.push(sign);
    out.extend_from_slice(&line[..line.len().min(max)]);
    if !line.ends_with(b"\n") {
        out.extend_from_slice(b"\n\\ No newline at end of file\n");
    }
}

fn keep(out: &mut Vec<u8>, text: &Text, range: Range<usize>, max: usize) -> Result<()> {
    let bytes = text.bytes(line_start(text, range.start)?..line_start(text, range.end)?)?;
    lines(&bytes).for_each(|l| put(out, b' ', l, max));
    Ok(())
}

/// The whole lines each group of edits touches, before and after.
fn blocks(text: &Text, edits: &[(Range<usize>, &str)]) -> Result<Vec<Block>> {
    let mut out: Vec<Block> = Vec::new();
    let mut i = 0;
    while i < edits.len() {
        let first = text.line_at(edits[i].0.start)?;
        let start = line_start(text, first)?;
        let mut last = text.line_at(edits[i].0.end)?;
        let mut new = Vec::new();
        // How far `new` is built, and up to where the old text went into it.
        let (mut j, mut at) = (i, start);
        loop {
            // Asked only when the block grows, as finding a line means counting.
            let mut limit = line_start(text, last + 1)?;
            while j < edits.len() {
                let (range, inserted) = &edits[j];
                // At the very end of the text the position alone does not tell.
                let inside =
                    range.start < limit || (limit == text.len() && text.line_at(range.start)? <= last);
                if !inside {
                    break;
                }
                new.extend(text.bytes(at..range.start)?);
                new.extend_from_slice(inserted.as_bytes());
                at = range.end;
                if at >= limit {
                    last = last.max(text.line_at(at)?);
                    limit = line_start(text, last + 1)?;
                }
                j += 1;
            }
            let end = line_start(text, last + 1)?;
            new.extend(text.bytes(at..end)?);
            at = end;
            // An edit that takes a line break joins the line that follows.
            if new.is_empty() || new.ends_with(b"\n") || end >= text.len() {
                break;
            }
            last += 1;
        }
        push(&mut out, first, &text.bytes(start..at)?, new);
        i = j;
    }
    Ok(out)
}

/// Adds a block without the lines that did not change.
fn push(out: &mut Vec<Block>, first: usize, old: &[u8], new: Vec<u8>) {
    let old: Vec<&[u8]> = lines(old).collect();
    let fresh: Vec<&[u8]> = lines(&new).collect();
    let before = old.iter().zip(&fresh).take_while(|(a, b)| a == b).count();
    let after =
        old[before..].iter().rev().zip(fresh[before..].iter().rev()).take_while(|(a, b)| a == b).count();
    if before + after == old.len() && old.len() == fresh.len() {
        return;
    }
    let new = fresh[before..fresh.len() - after].concat();
    out.push(Block { first: first + before, old: old.len() - before - after, new });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Applies a diff strictly: every kept and removed line must be where it says.
    fn apply(old: &[u8], diff: &[u8]) -> Vec<u8> {
        if diff.is_empty() {
            return old.to_vec();
        }
        let old: Vec<&[u8]> = lines(old).collect();
        let mut out: Vec<Vec<u8>> = Vec::new();
        let mut at = 0;
        let mut last = b' ';
        for line in lines(diff).skip(2) {
            let body = &line[1..];
            match line[0] {
                b'@' => {
                    let text = std::str::from_utf8(line).unwrap();
                    let mut ranges = text.split([' ', '-', '+']).filter(|p| p.contains(','));
                    let mut range = || {
                        let (a, b) = ranges.next().unwrap().split_once(',').unwrap();
                        let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
                        a - usize::from(b > 0)
                    };
                    let (from, new_from) = (range(), range());
                    out.extend(old[at..from].iter().map(|l| l.to_vec()));
                    at = from;
                    assert_eq!(out.len(), new_from, "{text}");
                }
                b' ' | b'-' => {
                    assert_eq!(old[at].strip_suffix(b"\n").unwrap_or(old[at]), &body[..body.len() - 1]);
                    if line[0] == b' ' {
                        out.push(old[at].to_vec());
                    }
                    at += 1;
                }
                b'+' => out.push(body.to_vec()),
                // The line before has no ending.
                b'\\' => {
                    if last == b'+' {
                        out.last_mut().unwrap().pop();
                    }
                }
                other => panic!("{other}"),
            }
            last = line[0];
        }
        out.extend(old[at..].iter().map(|l| l.to_vec()));
        out.concat()
    }

    #[test]
    fn random_edits_give_diffs_that_apply() {
        const PARTS: [&str; 6] = ["a", "bb", "\n", "\n", "\r\n", "é"];
        let mut seed = 7u64;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below
        };
        for round in 0..4_000 {
            let size = random(if round % 10 == 0 { 120 } else { 24 });
            let source: String = (0..size).map(|_| PARTS[random(PARTS.len())]).collect();
            let text = Text::from(source.as_str());
            let ends: Vec<usize> = source.char_indices().map(|(i, _)| i).chain([source.len()]).collect();
            let mut points: Vec<usize> = (0..2 * (1 + random(5))).map(|_| ends[random(ends.len())]).collect();
            points.sort_unstable();
            points.dedup();
            let inserted: Vec<String> =
                points.iter().map(|_| (0..random(4)).map(|_| PARTS[random(PARTS.len())]).collect()).collect();
            let edits: Vec<(Range<usize>, &str)> = points
                .as_chunks::<2>()
                .0
                .iter()
                .zip(&inserted)
                .map(|(p, t)| (p[0]..p[1], t.as_str()))
                .collect();
            let mut expected = source.clone();
            for (range, inserted) in edits.iter().rev() {
                expected.replace_range(range.clone(), inserted);
            }
            let (diff, cut) = unified(Path::new("f"), &text, &edits, 1 << 20).unwrap();
            assert!(!cut);
            let got = apply(source.as_bytes(), &diff);
            let shown = String::from_utf8_lossy(&diff);
            assert_eq!(String::from_utf8_lossy(&got), expected, "{source:?} {edits:?}\n{shown}");
        }
    }

    #[test]
    fn a_long_diff_is_cut_after_a_line() {
        let source = "x\n".repeat(1_000);
        let text = Text::from(source.as_str());
        let edits: Vec<(Range<usize>, &str)> = (0..1_000).map(|i| (i * 2..i * 2 + 1, "y")).collect();
        let (diff, cut) = unified(Path::new("f"), &text, &edits, 1000).unwrap();
        assert!(cut && diff.len() <= 1000 && diff.ends_with(b"\n"));
    }
}
