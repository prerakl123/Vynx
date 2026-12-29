//! Numbered edits and undo.

use crate::{Error, Result, Text};
use std::{collections::VecDeque, ops::Range};

/// Undo drops its oldest steps beyond this much memory. Text deleted from a large
/// file costs nothing, because it stays in the file.
const UNDO_MEMORY: usize = 16 * 1024 * 1024;

/// One replacement. Several cursors give several edits, applied together.
#[derive(Clone, Debug)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

impl Edit {
    pub fn new(range: Range<usize>, text: impl Into<String>) -> Self {
        Self { range, text: text.into() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditKind {
    /// Joins the previous undo step when it continues the same word or deletion.
    Typing,
    /// Always its own undo step: paste, replace all, formatting.
    Step,
}

/// What an edit did. `start` is a position in the text before the edit.
#[derive(Clone)]
pub struct Change {
    pub start: usize,
    pub removed: Text,
    pub inserted: Text,
}

/// Sent to the engine and used to move cursors, highlights and the like.
#[derive(Clone)]
pub struct Applied {
    pub revision: u64,
    /// In order, without overlaps.
    pub changes: Vec<Change>,
}

/// Moves a position from before `changes` to after them. At the exact place of an
/// insertion, `after` chooses the side; a cursor uses `true`.
pub fn map_position(changes: &[Change], position: usize, after: bool) -> usize {
    let (mut added, mut removed) = (0, 0);
    for change in changes {
        let end = change.start + change.removed.len();
        if position < change.start || (position == change.start && !after) {
            break;
        }
        if position < end {
            // The surroundings were replaced; stay at the nearer kept edge.
            return change.start + added - removed + if after { change.inserted.len() } else { 0 };
        }
        added += change.inserted.len();
        removed += change.removed.len();
    }
    position + added - removed
}

struct Step {
    changes: Vec<Change>,
    before: u64,
    after: u64,
    memory: usize,
}

#[derive(Default)]
pub struct Buffer {
    text: Text,
    revision: u64,
    /// Names the current content. Undo returns to an earlier name, which is how
    /// undoing back to the saved text clears the "unsaved" mark.
    state: u64,
    last_state: u64,
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    undo_memory: usize,
    /// Whether the last undo step may still grow.
    open: bool,
}

impl Buffer {
    pub fn new(text: Text) -> Self {
        Self { text, ..Self::default() }
    }

    pub fn text(&self) -> &Text {
        &self.text
    }

    /// Goes up by one with every change, including undo and redo.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// See [`crate::Document::content_id`].
    pub(crate) fn state(&self) -> u64 {
        self.state
    }

    /// Applies edits together. Ranges refer to the text before any of them and must
    /// not overlap. On an error, nothing changes.
    pub fn edit(&mut self, mut edits: Vec<Edit>, kind: EditKind) -> Result<Applied> {
        edits.sort_by_key(|e| (e.range.start, e.range.end));
        for e in &edits {
            if !self.text.is_char_boundary(e.range.start)? || !self.text.is_char_boundary(e.range.end)? {
                return Err(Error::BadRange);
            }
        }
        let edits = edits.into_iter().map(|e| (e.range, Text::from(e.text.as_str()))).collect();
        self.edit_text(edits, kind)
    }

    /// Like [`Buffer::edit`] for sorted edits whose text may not be UTF-8.
    pub(crate) fn edit_text(&mut self, edits: Vec<(Range<usize>, Text)>, kind: EditKind) -> Result<Applied> {
        let mut changes = Vec::with_capacity(edits.len());
        let mut end = 0;
        for (range, inserted) in edits {
            if range.start < end {
                return Err(Error::BadRange);
            }
            let removed = self.text.slice(range.clone())?;
            end = range.end;
            if !removed.is_empty() || !inserted.is_empty() {
                changes.push(Change { start: range.start, removed, inserted });
            }
        }
        if changes.is_empty() {
            return Ok(Applied { revision: self.revision, changes });
        }
        let joined = match (kind, self.open, self.undo.back()) {
            (EditKind::Typing, true, Some(last)) => join(last, &changes)?,
            _ => None,
        };
        self.text = apply(&self.text, &changes)?;

        let before = self.state;
        self.last_state += 1;
        self.state = self.last_state;
        self.revision += 1;
        self.redo.clear();
        let mut step = Step { changes: changes.clone(), before, after: self.state, memory: 0 };
        if let Some(joined) = joined
            && let Some(last) = self.undo.pop_back()
        {
            self.undo_memory -= last.memory;
            step.changes = joined;
            step.before = last.before;
        }
        step.memory = step.changes.iter().map(|c| c.removed.memory() + c.inserted.memory()).sum();
        self.undo_memory += step.memory;
        self.undo.push_back(step);
        while self.undo_memory > UNDO_MEMORY && self.undo.len() > 1 {
            self.undo_memory -= self.undo.pop_front().map_or(0, |s| s.memory);
        }
        self.open = kind == EditKind::Typing;
        Ok(Applied { revision: self.revision, changes })
    }

    /// Makes the next edit start a new undo step. Call it when the cursor moves or
    /// typing pauses.
    pub fn end_undo_step(&mut self) {
        self.open = false;
    }

    /// Returns `None` when there is nothing to undo.
    pub fn undo(&mut self) -> Result<Option<Applied>> {
        let Some(step) = self.undo.back() else { return Ok(None) };
        let changes = invert(&step.changes);
        self.text = apply(&self.text, &changes)?;
        self.state = step.before;
        if let Some(step) = self.undo.pop_back() {
            self.undo_memory -= step.memory;
            self.redo.push(step);
        }
        Ok(Some(self.moved(changes)))
    }

    /// Returns `None` when there is nothing to redo.
    pub fn redo(&mut self) -> Result<Option<Applied>> {
        let Some(step) = self.redo.last() else { return Ok(None) };
        let changes = step.changes.clone();
        self.text = apply(&self.text, &changes)?;
        self.state = step.after;
        if let Some(step) = self.redo.pop() {
            self.undo_memory += step.memory;
            self.undo.push_back(step);
        }
        Ok(Some(self.moved(changes)))
    }

    fn moved(&mut self, changes: Vec<Change>) -> Applied {
        self.open = false;
        self.revision += 1;
        Applied { revision: self.revision, changes }
    }
}

fn apply(text: &Text, changes: &[Change]) -> Result<Text> {
    let mut text = text.clone();
    // Last first, so earlier positions stay valid.
    for c in changes.iter().rev() {
        text = text.replace(c.start..c.start + c.removed.len(), &c.inserted)?;
    }
    Ok(text)
}

fn invert(changes: &[Change]) -> Vec<Change> {
    let (mut added, mut removed) = (0, 0);
    let mut out = Vec::with_capacity(changes.len());
    for c in changes {
        let start = c.start + added - removed;
        out.push(Change { start, removed: c.inserted.clone(), inserted: c.removed.clone() });
        added += c.inserted.len();
        removed += c.removed.len();
    }
    out
}

/// Combines a typed character or a single deletion with the step before it, or
/// returns `None` when it should be a new step. With several cursors, every one of
/// them must continue its own change.
fn join(last: &Step, changes: &[Change]) -> Result<Option<Vec<Change>>> {
    if last.changes.len() != changes.len() {
        return Ok(None);
    }
    let (mut added, mut removed) = (0, 0);
    let mut out = Vec::with_capacity(changes.len());
    for (a, b) in last.changes.iter().zip(changes) {
        let Some(joined) = join_one(a, a.start + added - removed, b)? else { return Ok(None) };
        out.push(joined);
        added += a.inserted.len();
        removed += a.removed.len();
    }
    Ok(Some(out))
}

/// `now` is where `a` starts in the text that `b` refers to.
fn join_one(a: &Change, now: usize, b: &Change) -> Result<Option<Change>> {
    if b.removed.is_empty() && !a.inserted.is_empty() && b.start == now + a.inserted.len() {
        let end = a.inserted.len();
        let previous = a.inserted.bytes(end - 1..end)?[0];
        let next = b.inserted.bytes(0..1)?[0];
        // A new word or line starts a new step.
        let new_word = previous.is_ascii_whitespace() && !next.is_ascii_whitespace();
        if new_word || previous == b'\n' || next == b'\n' || next == b'\r' {
            return Ok(None);
        }
        let inserted = a.inserted.concat(&b.inserted)?;
        return Ok(Some(Change { start: a.start, removed: a.removed.clone(), inserted }));
    }
    if a.inserted.is_empty() && b.inserted.is_empty() {
        if b.start + b.removed.len() == now {
            let removed = b.removed.concat(&a.removed)?;
            return Ok(Some(Change { start: a.start - b.removed.len(), removed, inserted: Text::default() }));
        }
        if b.start == now {
            return Ok(Some(Change { removed: a.removed.concat(&b.removed)?, ..a.clone() }));
        }
    }
    Ok(None)
}
