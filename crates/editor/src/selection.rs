//! Cursors and selections.

use editor_text::{Change, map_position};
use std::ops::Range;

/// A selection, or a cursor when both ends are the same.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Selection {
    /// The end that stays when extending.
    pub anchor: usize,
    /// The end that moves; the cursor is drawn here.
    pub head: usize,
    /// The column that moving up and down aims for, across shorter lines.
    pub(crate) goal: Option<usize>,
}

impl Selection {
    pub fn cursor(at: usize) -> Self {
        Self::new(at, at)
    }

    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head, goal: None }
    }

    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

/// Sorts and joins selections that overlap or touch a cursor. `main` is the index of
/// the one the view follows; the result has its new index.
pub(crate) fn merge(selections: Vec<Selection>, main: usize) -> (Vec<Selection>, usize) {
    let mut order: Vec<_> = selections.into_iter().enumerate().collect();
    order.sort_by_key(|(_, s)| (s.start(), s.end()));
    let mut out: Vec<Selection> = Vec::with_capacity(order.len());
    let mut new_main = 0;
    for (n, s) in order {
        let joins = |last: &Selection| {
            s.start() < last.end() || (s.start() == last.end() && (s.is_empty() || last.is_empty()))
        };
        match out.last_mut() {
            Some(last) if joins(last) => {
                let (start, end) = (last.start(), last.end().max(s.end()));
                // A cursor inside a selection must not decide its direction.
                let shape = if last.is_empty() { s } else { *last };
                *last = if shape.head < shape.anchor {
                    Selection { anchor: end, head: start, goal: shape.goal }
                } else {
                    Selection { anchor: start, head: end, goal: shape.goal }
                };
            }
            _ => out.push(s),
        }
        if n == main {
            new_main = out.len() - 1;
        }
    }
    (out, new_main)
}

/// Finds new positions quickly when both cursors and changes are many.
pub(crate) struct Mapper<'a> {
    changes: &'a [Change],
    /// Bytes added and removed before each change.
    before: Vec<(usize, usize)>,
}

impl<'a> Mapper<'a> {
    pub fn new(changes: &'a [Change]) -> Self {
        let mut sum = (0, 0);
        let before = changes
            .iter()
            .map(|c| {
                let now = sum;
                sum = (sum.0 + c.inserted.len(), sum.1 + c.removed.len());
                now
            })
            .collect();
        Self { changes, before }
    }

    /// The same as [`map_position`] with all the changes.
    pub fn map(&self, position: usize, after: bool) -> usize {
        // Only the last change that starts before the position can contain it.
        let n = self.changes.partition_point(|c| c.start < position || (after && c.start == position));
        if n == 0 {
            return position;
        }
        let (added, removed) = self.before[n - 1];
        map_position(&self.changes[n - 1..n], position, after) + added - removed
    }

    /// A selection keeps its size; a cursor moves after text inserted at it.
    pub fn selection(&self, s: Selection) -> Selection {
        let goal = s.goal;
        if s.is_empty() {
            return Selection { goal, ..Selection::cursor(self.map(s.head, true)) };
        }
        let at_end = |p: usize| p == s.end();
        Selection {
            anchor: self.map(s.anchor, at_end(s.anchor)),
            head: self.map(s.head, at_end(s.head)),
            goal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_text::{Buffer, Edit, EditKind};

    #[test]
    fn overlapping_selections_join() {
        let s = Selection::new;
        let c = Selection::cursor;
        for (given, main, expected, new_main) in [
            (vec![s(5, 9), s(0, 3)], 0, vec![s(0, 3), s(5, 9)], 1),
            (vec![s(0, 5), s(3, 9)], 1, vec![s(0, 9)], 0),
            (vec![s(5, 0), s(9, 3)], 1, vec![s(9, 0)], 0),
            // Touching selections stay apart, but a cursor at an edge is absorbed.
            (vec![s(0, 3), s(3, 6)], 1, vec![s(0, 3), s(3, 6)], 1),
            (vec![s(3, 0), c(3), c(7), c(7)], 3, vec![s(3, 0), c(7)], 1),
            (vec![c(2), s(4, 2)], 0, vec![s(4, 2)], 0),
        ] {
            assert_eq!(merge(given.clone(), main), (expected, new_main), "{given:?}");
        }
    }

    #[test]
    fn mapper_agrees_with_map_position() {
        let mut b = Buffer::new("0123456789abcdefghij".into());
        let edits = vec![
            Edit::new(0..0, "xx"),
            Edit::new(3..5, ""),
            Edit::new(5..5, "y"),
            Edit::new(5..8, "zzzz"),
            Edit::new(12..13, "w"),
            Edit::new(20..20, "end"),
        ];
        let changes = b.edit(edits, EditKind::Step).unwrap().changes;
        let mapper = Mapper::new(&changes);
        for position in 0..=20 {
            for after in [false, true] {
                assert_eq!(
                    mapper.map(position, after),
                    map_position(&changes, position, after),
                    "{position}"
                );
            }
        }
    }
}
