//! The hidden text field that connects us to input methods and screen readers. It
//! holds a copy of the visible text.

use super::{App, Travel};
use crate::{commands::Action, ui::Shell};
use editor_view::{Command, Shown};
use std::time::Duration;

/// The field is updated at most this often, because Slint lays out all of its text
/// each time, which costs more than drawing the changed line.
const PAGE_SYNC: Duration = Duration::from_millis(250);

impl App {
    /// The hidden field changed by itself: an input method finished some text, or a
    /// screen reader wrote into it.
    pub(super) fn edited(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let (old, new) = (self.page_text(), ui.get_page());
        if new == old.as_str() {
            return;
        }
        let (from, to) = self.page_ends;
        // Whatever happens next, the field must be filled again.
        self.page_synced = None;
        self.last_input = self.now();
        self.compose.clear();
        let typed = new.len() + to >= old.len() + from
            && new.as_bytes().starts_with(&old.as_bytes()[..from])
            && new.as_bytes().ends_with(&old.as_bytes()[to..]);
        if typed {
            // Exactly the selection was replaced, so do the same at every cursor.
            let typed = new[from..new.len() - (old.len() - to)].to_owned();
            let command = if typed.is_empty() { Command::Backspace } else { Command::Insert(typed) };
            return self.act(Action::Edit(command));
        }
        if self.page_due {
            // Written into text that has changed since; positions would be wrong.
            return self.refresh(Travel::Jump);
        }
        let same = |a: &mut dyn Iterator<Item = (char, char)>| -> usize {
            a.take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum()
        };
        let start = same(&mut old.chars().zip(new.chars()));
        let end = same(&mut old[start..].chars().rev().zip(new[start..].chars().rev()));
        let (from, to) = (self.page_position(start), self.page_position(old.len() - end));
        let result = self.work.select(from, to);
        if self.check(result).is_some() {
            self.act(Action::Edit(Command::Insert(new[start..new.len() - end].into())));
        }
    }

    /// A screen reader moved the cursor of the hidden field.
    pub(super) fn caret_moved(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.page_due || !self.compose.is_empty() || ui.get_page() != self.page_text() {
            return;
        }
        let main = self.work.focused().2.main();
        let (anchor, head) = (ui.get_caret_anchor().max(0) as usize, ui.get_caret().max(0) as usize);
        if (anchor, head) != (self.page_offset(main.anchor), self.page_offset(main.head)) {
            let result = self.work.select(self.page_position(anchor), self.page_position(head));
            self.check(result);
            self.refresh(Travel::Jump);
        }
    }

    pub fn composing(&mut self, new: &str) {
        if self.panel.home {
            return self.terminal_composing(new);
        }
        if self.compose != new {
            if self.compose.is_empty()
                && let Some(ui) = self.ui.upgrade()
            {
                // The input method builds on what is in the field.
                self.sync_page(&ui);
            }
            self.compose = new.into();
            self.last_input = self.now();
            self.refresh(Travel::Jump);
        }
    }

    pub(super) fn page_text(&self) -> String {
        self.page.iter().map(|(_, s)| s.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    /// Where a document position is in the field. Positions outside go to its ends.
    pub(super) fn page_offset(&self, position: usize) -> usize {
        let n = self.page.partition_point(|(_, s)| s.source.start <= position);
        let Some((start, shown)) = n.checked_sub(1).and_then(|n| self.page.get(n)) else { return 0 };
        start + shown.to_shown(position.min(shown.source.end)).unwrap_or(shown.text.len())
    }

    pub(super) fn page_position(&self, offset: usize) -> usize {
        let n = self.page.partition_point(|(start, _)| *start <= offset);
        let part = n.checked_sub(1).and_then(|n| self.page.get(n));
        part.map_or(0, |(start, shown)| shown.to_source(offset - start))
    }

    /// Time until the field may be updated again.
    pub(super) fn page_wait(&self, now: Duration) -> Duration {
        self.page_synced.map_or(Duration::ZERO, |last| (last + PAGE_SYNC).saturating_sub(now))
    }

    pub(super) fn sync_page_if_time(&mut self, ui: &Shell) {
        if self.page_due && self.page_wait(self.now()).is_zero() {
            self.sync_page(ui);
        }
    }

    /// Copies the visible text and the cursor into the field.
    pub(super) fn sync_page(&mut self, ui: &Shell) {
        self.page_due = !self.compose.is_empty();
        if !self.compose.is_empty() {
            return;
        }
        let (_, _, view) = self.work.focused();
        let main = view.main();
        let pane = self.panes.iter().find(|p| p.id == self.work.focus());
        let visible = pane.filter(|p| {
            p.row_of(main.head).is_some_and(|(_, r)| r.line.clip.shown.to_shown(main.head).is_some())
        });
        self.page.clear();
        match visible {
            Some(pane) => {
                let mut start = 0;
                for row in pane.rows.iter().flatten() {
                    let shown = row.line.clip.shown.clone();
                    let next = start + shown.text.len() + 1;
                    self.page.push((start, shown));
                    start = next;
                }
            }
            // Scrolled away: typing still works, and scrolls back.
            None => self.page.push((0, Shown::empty(main.head))),
        }
        let page = self.page_text();
        let changed = ui.get_page() != page.as_str();
        if changed {
            ui.set_page(page.into());
        }
        self.page_synced = Some(self.now());
        self.page_ends = (self.page_offset(main.start()), self.page_offset(main.end()));
        let place = (self.page_offset(main.anchor) as i32, self.page_offset(main.head) as i32);
        if changed || place != (ui.get_caret_anchor(), ui.get_caret()) {
            ui.invoke_select(place.0, place.1);
        }
    }
}
