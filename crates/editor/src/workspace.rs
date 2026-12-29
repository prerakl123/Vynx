//! Open files, the panes that show them, and what each command does.

use crate::{
    layout::{Axis, Layout, PaneId},
    line::{TAB_WIDTH, boundary, column_at},
    movement::{
        Motion, indentation, is_whole_word, line_of, lines_of, next, previous, vertical, word_around,
        word_left, word_right,
    },
    selection::{Mapper, Selection},
    view::{View, whole_lines},
};
use editor_text::{
    Applied, Document, Edit, EditKind, Error, Result, SaveJob, SaveOptions, SaveOutcome, Text,
};
use std::{collections::BTreeMap, ops::Range};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct FileId(u32);

/// Acts on every cursor of the focused pane.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Command {
    Move(Motion),
    /// The same movement, keeping the other end of the selection.
    Extend(Motion),
    SelectAll,
    SelectLine,
    AddCursorAbove,
    AddCursorBelow,
    /// Selects the word at the cursor, then its next occurrence each time.
    AddNextMatch,
    SingleCursor,
    Insert(String),
    NewLine,
    Tab,
    Outdent,
    Backspace,
    Delete,
    DeleteWordLeft,
    DeleteWordRight,
    Undo,
    Redo,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Done,
    NoMatch,
    /// Looking further would make typing wait.
    StoppedLooking,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Indent {
    Tabs,
    Spaces(usize),
}

/// Cursors for each content of a file, named by [`Document::content_id`].
#[derive(Default)]
struct History {
    /// Cursors when that content appeared, and when it was last edited.
    kept: BTreeMap<u64, [Option<Cursors>; 2]>,
    count: usize,
}

type Cursors = (Vec<Selection>, usize);

const ARRIVED: usize = 0;
const LEFT: usize = 1;

impl History {
    fn keep(&mut self, content: u64, when: usize, view: &View) {
        let cursors = (view.selections().to_vec(), view.main_index());
        self.count += cursors.0.len();
        let old = self.kept.entry(content).or_default()[when].replace(cursors);
        self.count -= old.map_or(0, |c| c.0.len());
        // About 4 MB. Undo still works without them, but puts one cursor at the change.
        while self.count > 100_000 && self.kept.len() > 1 {
            let Some((_, old)) = self.kept.pop_first() else { break };
            self.count -= old.iter().flatten().map(|c| c.0.len()).sum::<usize>();
        }
    }

    fn find(&self, content: u64, when: usize) -> Option<Cursors> {
        self.kept.get(&content)?[when].clone()
    }
}

struct File {
    document: Document,
    /// How its first lines are indented, if they are.
    indent: Option<Indent>,
    history: History,
}

/// A pane remembers its place in every file it has shown.
pub(crate) struct Pane {
    pub(crate) file: FileId,
    pub(crate) views: BTreeMap<FileId, View>,
}

/// What was copied, to paste one part at each cursor.
struct Copied {
    text: String,
    parts: Vec<String>,
    /// Copied without a selection, so it goes above the line it is pasted in.
    lines: bool,
}

pub struct Workspace {
    files: BTreeMap<FileId, File>,
    pub(crate) panes: BTreeMap<PaneId, Pane>,
    pub(crate) layout: Layout,
    pub(crate) next_id: u32,
    /// Columns in a tab, and whether to indent with spaces where a file does not show
    /// how it is indented.
    pub(crate) tabs: (usize, bool),
    copied: Option<Copied>,
    /// Set while the main selection is a word that [`Command::AddNextMatch`] chose.
    whole_word: bool,
}

/// More than this is not copied, because other programs would struggle with it too.
const COPY_LIMIT: usize = 64 << 20;
/// [`Command::AddNextMatch`] gives up after this many bytes, because it runs between key presses.
const SEARCH_LIMIT: usize = 32 << 20;

impl Workspace {
    /// Starts with one pane showing `document`.
    pub fn new(document: Document) -> Self {
        let (file, pane) = (FileId(0), PaneId(0));
        Self {
            files: BTreeMap::from([(file, File::new(document))]),
            panes: BTreeMap::from([(pane, Pane { file, views: BTreeMap::from([(file, View::default())]) })]),
            layout: Layout::new(pane),
            next_id: 1,
            tabs: (TAB_WIDTH, true),
            copied: None,
            whole_word: false,
        }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// For moving dividers; panes are added and removed by [`Workspace::split`] and
    /// [`Workspace::close_pane`].
    pub fn layout_mut(&mut self) -> &mut Layout {
        &mut self.layout
    }

    pub fn focus(&self) -> PaneId {
        self.layout.focus()
    }

    /// Open files, oldest first.
    pub fn files(&self) -> impl Iterator<Item = (FileId, &Document)> {
        self.files.iter().map(|(id, f)| (*id, &f.document))
    }

    pub fn document(&self, file: FileId) -> Option<&Document> {
        self.files.get(&file).map(|f| &f.document)
    }

    /// What a pane shows.
    pub fn pane(&self, pane: PaneId) -> Option<(FileId, &Document, &View)> {
        let p = self.panes.get(&pane)?;
        Some((p.file, &self.files.get(&p.file)?.document, p.views.get(&p.file)?))
    }

    pub fn focused(&self) -> (FileId, &Document, &View) {
        self.pane(self.focus()).expect("the focused pane always shows an open file")
    }

    fn parts(&mut self, pane: PaneId) -> Option<(&mut File, &mut View)> {
        let p = self.panes.get_mut(&pane)?;
        Some((self.files.get_mut(&p.file)?, p.views.get_mut(&p.file)?))
    }

    fn current(&mut self) -> (&mut File, &mut View) {
        self.parts(self.focus()).expect("the focused pane always shows an open file")
    }

    // Files and panes.

    /// Opens a document in the focused pane.
    pub fn open(&mut self, document: Document) -> FileId {
        let id = FileId(self.next_id);
        self.next_id += 1;
        self.files.insert(id, File::new(document));
        self.show(id);
        id
    }

    /// Shows an open file in the focused pane, where it was last time.
    pub fn show(&mut self, file: FileId) {
        self.show_in(self.focus(), file);
        self.whole_word = false;
    }

    fn show_in(&mut self, pane: PaneId, file: FileId) {
        if let Some(p) = self.panes.get_mut(&pane)
            && self.files.contains_key(&file)
        {
            let size = p.views.get(&p.file).map(View::like).unwrap_or_default();
            let (lines, columns) = (size.lines(), size.columns());
            p.views.entry(file).or_insert(size).resize(lines, columns);
            p.file = file;
        }
    }

    /// Takes a file out of all panes and returns it, so the caller decides about
    /// unsaved changes. `spare` makes an empty document if this was the last file.
    pub fn close_file(&mut self, file: FileId, spare: impl FnOnce() -> Document) -> Option<Document> {
        if !self.files.contains_key(&file) {
            return None;
        }
        if self.files.len() == 1 {
            self.files.insert(FileId(self.next_id), File::new(spare()));
            self.next_id += 1;
        }
        let near = self.files.range(..file).next_back().or_else(|| self.files.range(file..).nth(1));
        let near = near.map(|(id, _)| *id)?;
        for pane in self.panes.keys().copied().collect::<Vec<_>>() {
            if self.panes.get(&pane).is_some_and(|p| p.file == file) {
                self.show_in(pane, near);
            }
        }
        self.panes.values_mut().for_each(|p| drop(p.views.remove(&file)));
        self.files.remove(&file).map(|f| f.document)
    }

    /// Splits the focused pane. The new one shows the same place, and gets the focus.
    pub fn split(&mut self, axis: Axis) -> PaneId {
        let id = PaneId(self.next_id);
        self.next_id += 1;
        let (file, _, view) = self.focused();
        let views = BTreeMap::from([(file, view.copy())]);
        self.panes.insert(id, Pane { file, views });
        self.layout.split(axis, id);
        id
    }

    /// Closes the focused pane, but never the last one. Files stay open.
    pub fn close_pane(&mut self) -> bool {
        let pane = self.focus();
        self.layout.close(pane) && self.panes.remove(&pane).is_some()
    }

    pub fn set_focus(&mut self, pane: PaneId) {
        if pane != self.focus() && self.layout.set_focus(pane) {
            self.leave_step();
        }
    }

    /// Moves the focus by `step` panes in reading order.
    pub fn focus_next(&mut self, step: isize) {
        self.layout.focus_next(step);
        self.leave_step();
    }

    /// See [`Document::start_save`].
    pub fn start_save(&mut self, file: FileId, options: SaveOptions) -> Result<SaveJob> {
        self.files.get_mut(&file).ok_or(Error::NoPath)?.document.start_save(options)
    }

    /// See [`Document::finish_save`]. A file closed meanwhile is ignored.
    pub fn finish_save(&mut self, file: FileId, outcome: SaveOutcome) -> Result<()> {
        self.files.get_mut(&file).map_or(Ok(()), |f| f.document.finish_save(outcome))
    }

    /// Columns that a tab takes up, and whether to indent with spaces. The way a file is
    /// already indented goes before the second.
    pub fn set_tabs(&mut self, size: usize, spaces: bool) {
        self.tabs = (size.max(1), spaces);
        let views = self.panes.values_mut().flat_map(|p| p.views.values_mut());
        views.for_each(|v| v.tab = size.max(1));
    }

    /// Ends the last line of a file if it has no ending. Cursors stay where they are.
    pub fn end_last_line(&mut self, file: FileId) -> Result<()> {
        let focused = self.focused().0 == file;
        let pane = self.focus();
        let Some(document) = self.document(file) else { return Ok(()) };
        let len = document.text().len();
        if len == 0 || document.text().bytes(len - 1..len)? == b"\n" {
            return Ok(());
        }
        let ending = document.line_ending()?;
        if focused && let Some((file, view)) = self.parts(pane) {
            file.history.keep(file.document.content_id(), LEFT, view);
        }
        if let Some(file) = self.files.get_mut(&file) {
            file.document.edit(vec![Edit::new(len..len, ending)], EditKind::Step)?;
        }
        Ok(())
    }

    // Scrolling and the mouse.

    /// Line and column of the main cursor, counted from 0. In a long line the column
    /// is in bytes.
    pub fn position(&self) -> Result<(usize, usize)> {
        let (_, document, view) = self.focused();
        let (line, range) = line_of(document.text(), view.main().head)?;
        Ok((line, column_at(document.text(), &range, view.main().head, self.tabs.0)?))
    }

    /// Moves a view sideways without limits, for text drawn wider than its columns.
    pub fn shift(&mut self, pane: PaneId, columns: f64) {
        if let Some((_, view)) = self.parts(pane) {
            view.shift(columns);
        }
    }

    /// Tells a view how many lines and columns fit in it.
    pub fn resize(&mut self, pane: PaneId, lines: f64, columns: f64) {
        if let Some((_, view)) = self.parts(pane) {
            view.resize(lines, columns);
        }
    }

    pub fn scroll(&mut self, pane: PaneId, lines: f64, columns: f64) -> Result<()> {
        let Some((file, view)) = self.parts(pane) else { return Ok(()) };
        view.scroll(file.document.text(), lines, columns)
    }

    /// Scrolls until the main cursor is in the middle, as far as the text allows.
    pub fn center(&mut self) -> Result<()> {
        let line = self.position()?.0;
        let view = self.focused().2;
        let by = line as f64 - ((view.lines() - 1.0) / 2.0).floor().max(0.0) - view.top();
        self.scroll(self.focus(), by, 0.0)
    }

    /// A mouse press at a position: one click puts the cursor there, two select a
    /// word and three a line. `extend` keeps the start of the selection, and `add`
    /// keeps the other cursors.
    pub fn press(&mut self, position: usize, clicks: u32, extend: bool, add: bool) -> Result<()> {
        self.leave_step();
        let (file, view) = self.current();
        view.press(file.document.text(), position, clicks, extend, add)
    }

    /// The mouse moved with the button held.
    pub fn drag(&mut self, position: usize) -> Result<()> {
        let (file, view) = self.current();
        if !view.dragging() {
            return Ok(());
        }
        view.drag_to(file.document.text(), position)?;
        view.reveal(file.document.text())
    }

    pub fn release(&mut self) {
        self.current().1.release();
    }

    /// Selects a range, for example when a screen reader asks for it.
    pub fn select(&mut self, anchor: usize, head: usize) -> Result<()> {
        self.leave_step();
        let (file, view) = self.current();
        let text = file.document.text();
        let fit = |p: usize| boundary(text, p.min(text.len()));
        view.select(vec![Selection::new(fit(anchor)?, fit(head)?)], 0);
        view.reveal(text)
    }

    // Commands.

    /// The next key press starts a new undo step.
    fn leave_step(&mut self) {
        self.whole_word = false;
        self.current().0.document.end_undo_step();
    }

    pub fn run(&mut self, command: Command) -> Result<Outcome> {
        // An edit during a mouse selection would leave it pointing at old positions.
        self.release();
        let whole_word = self.whole_word;
        let edits = matches!(
            command,
            Command::Insert(_)
                | Command::NewLine
                | Command::Tab
                | Command::Outdent
                | Command::Backspace
                | Command::Delete
                | Command::DeleteWordLeft
                | Command::DeleteWordRight
        );
        if edits {
            self.whole_word = false;
        } else {
            self.leave_step();
        }
        match command {
            Command::Move(motion) => self.move_all(motion, false)?,
            Command::Extend(motion) => self.move_all(motion, true)?,
            Command::SelectAll => {
                let (file, view) = self.current();
                view.select(vec![Selection::new(0, file.document.text().len())], 0);
            }
            Command::SelectLine => {
                let lines = |text: &Text, s: &Selection| {
                    let range = whole_lines(text, s)?;
                    Ok(Selection::new(range.start, range.end))
                };
                self.select_each(lines)?;
            }
            Command::AddCursorAbove => self.add_cursors(-1)?,
            Command::AddCursorBelow => self.add_cursors(1)?,
            Command::AddNextMatch => return self.add_next_match(whole_word),
            Command::SingleCursor => {
                let (_, view) = self.current();
                let main = view.main();
                let one = view.selections().len() == 1;
                view.select(vec![if one { Selection::cursor(main.head) } else { main }], 0);
            }
            Command::Insert(text) => {
                self.replace_each(EditKind::Typing, |_, s| Ok((s.range(), text.clone())))?;
            }
            Command::NewLine => self.new_line()?,
            Command::Tab => self.tab()?,
            Command::Outdent => self.outdent()?,
            Command::Backspace => {
                let indent = self.indentation();
                self.delete(|text, at| backspace(text, at, indent))?;
            }
            Command::Delete => self.delete(next)?,
            Command::DeleteWordLeft => self.delete(word_left)?,
            Command::DeleteWordRight => self.delete(word_right)?,
            Command::Undo => self.undo(true)?,
            Command::Redo => self.undo(false)?,
        }
        Ok(Outcome::Done)
    }

    fn move_all(&mut self, motion: Motion, extend: bool) -> Result<()> {
        let (file, view) = self.current();
        view.move_all(file.document.text(), motion, extend)?;
        view.reveal(file.document.text())
    }

    fn select_each(&mut self, f: impl Fn(&Text, &Selection) -> Result<Selection>) -> Result<()> {
        let (file, view) = self.current();
        let text = file.document.text();
        let new = view.selections().iter().map(|s| f(text, s)).collect::<Result<_>>()?;
        view.select(new, view.main_index());
        Ok(())
    }

    fn add_cursors(&mut self, step: isize) -> Result<()> {
        let tab = self.tabs.0;
        let (file, view) = self.current();
        let text = file.document.text();
        let mut all = view.selections().to_vec();
        let mut main = view.main_index();
        for (n, s) in view.selections().iter().enumerate() {
            if let Some(new) = vertical(text, s, s.head, step, tab)? {
                if n == view.main_index() {
                    main = all.len();
                }
                all.push(new);
            }
        }
        view.select(all, main);
        view.reveal(text)
    }

    fn add_next_match(&mut self, whole_word: bool) -> Result<Outcome> {
        let (file, view) = self.current();
        let text = file.document.text();
        let main = view.main();
        if main.is_empty() {
            self.select_each(|text, s| {
                let word = if s.is_empty() { word_around(text, s.head)? } else { s.range() };
                Ok(Selection::new(word.start, word.end))
            })?;
            self.whole_word = true;
            return Ok(Outcome::Done);
        }
        if main.range().len() > 1 << 16 {
            return Ok(Outcome::StoppedLooking);
        }
        let needle = text.bytes(main.range())?;
        let mut budget = SEARCH_LIMIT;
        for mut range in [main.end()..text.len(), 0..main.start()] {
            while let Some(at) = find(text, &needle, range.clone(), &mut budget)? {
                let found = at..at + needle.len();
                range.start = found.end;
                let n = view.selections().partition_point(|s| s.end() <= found.start);
                let taken = view.selections().get(n).is_some_and(|s| s.start() < found.end);
                let clean = text.is_char_boundary(found.start)? && text.is_char_boundary(found.end)?;
                if taken || !clean || (whole_word && !is_whole_word(text, &found)?) {
                    continue;
                }
                let mut all = view.selections().to_vec();
                all.push(Selection::new(found.start, found.end));
                let main = all.len() - 1;
                view.select(all, main);
                view.reveal(text)?;
                self.whole_word = whole_word;
                return Ok(Outcome::Done);
            }
            if budget == 0 {
                self.whole_word = whole_word;
                return Ok(Outcome::StoppedLooking);
            }
        }
        self.whole_word = whole_word;
        Ok(Outcome::NoMatch)
    }

    // Editing.

    /// Makes changes worked out elsewhere, such as replacing every search result, as one
    /// step for undo. They must fit the present text of the focused file.
    pub fn change(&mut self, edits: Vec<Edit>) -> Result<()> {
        self.release();
        self.leave_step();
        self.apply(edits, EditKind::Step, None)
    }

    fn delete(&mut self, to: impl Fn(&Text, usize) -> Result<usize>) -> Result<()> {
        self.replace_each(EditKind::Typing, |text, s| {
            if !s.is_empty() {
                return Ok((s.range(), String::new()));
            }
            let to = to(text, s.head)?;
            Ok((s.head.min(to)..s.head.max(to), String::new()))
        })
    }

    fn new_line(&mut self) -> Result<()> {
        let ending = self.current().0.document.line_ending()?;
        self.replace_each(EditKind::Typing, |text, s| {
            let (_, line) = line_of(text, s.start())?;
            let indent = indentation(text, &line)?;
            let kept = text.string(indent.start..indent.end.min(s.start()))?;
            Ok((s.range(), format!("{ending}{kept}")))
        })
    }

    fn indentation(&self) -> Indent {
        let found = self.files.get(&self.focused().0).and_then(|f| f.indent);
        found.unwrap_or(if self.tabs.1 { Indent::Spaces(self.tabs.0) } else { Indent::Tabs })
    }

    fn tab(&mut self) -> Result<()> {
        let indent = self.indentation();
        let tab = self.tabs.0;
        let (file, view) = self.current();
        let text = file.document.text();
        for s in view.selections() {
            let (first, last) = lines_of(text, s)?;
            if first != last {
                return self.indent();
            }
        }
        self.replace_each(EditKind::Typing, |text, s| {
            let tab = match indent {
                Indent::Tabs => "\t".into(),
                Indent::Spaces(n) => {
                    let (_, line) = line_of(text, s.start())?;
                    " ".repeat(n - column_at(text, &line, s.start(), tab)? % n)
                }
            };
            Ok((s.range(), tab))
        })
    }

    fn indent(&mut self) -> Result<()> {
        let unit = match self.indentation() {
            Indent::Tabs => "\t".into(),
            Indent::Spaces(n) => " ".repeat(n),
        };
        self.edit_lines(|_, line| Ok((!line.is_empty()).then(|| (line.start..line.start, unit.clone()))))
    }

    fn outdent(&mut self) -> Result<()> {
        let width = match self.indentation() {
            Indent::Tabs => self.tabs.0,
            Indent::Spaces(n) => n,
        };
        self.edit_lines(|text, line| {
            let near = text.bytes(line.start..line.end.min(line.start + width))?;
            let spaces = near.iter().take_while(|b| **b == b' ').count();
            let n = if near.get(spaces) == Some(&b'\t') { spaces + 1 } else { spaces };
            Ok((n > 0).then(|| (line.start..line.start + n, String::new())))
        })
    }

    /// Edits each line touched by a selection. The selections stay on their text.
    fn edit_lines(
        &mut self,
        f: impl Fn(&Text, Range<usize>) -> Result<Option<(Range<usize>, String)>>,
    ) -> Result<()> {
        let (file, view) = self.current();
        let text = file.document.text();
        let (mut edits, mut done) = (Vec::new(), 0);
        for s in view.selections() {
            let (first, last) = lines_of(text, s)?;
            for line in first.max(done)..=last {
                if let Some((range, new)) = f(text, text.line_range(line)?)? {
                    edits.push(Edit::new(range, new));
                }
            }
            done = done.max(last + 1);
        }
        self.apply(edits, EditKind::Step, None)
    }

    /// Replaces something at each selection and leaves a cursor after it.
    fn replace_each(
        &mut self,
        kind: EditKind,
        f: impl Fn(&Text, &Selection) -> Result<(Range<usize>, String)>,
    ) -> Result<()> {
        let (file, view) = self.current();
        let text = file.document.text();
        let mut edits: Vec<Edit> = Vec::with_capacity(view.selections().len());
        // Which edit each selection became part of.
        let mut owners = Vec::with_capacity(view.selections().len());
        for s in view.selections() {
            let (range, new) = f(text, s)?;
            match edits.last_mut() {
                // Two cursors in one word both delete it.
                Some(last) if range.start < last.range.end => {
                    last.range = last.range.start.min(range.start)..last.range.end.max(range.end);
                    last.text.push_str(&new);
                }
                _ => edits.push(Edit::new(range, new)),
            }
            owners.push(edits.len() - 1);
        }
        let (mut added, mut removed) = (0, 0);
        let ends: Vec<_> = edits
            .iter()
            .map(|e| {
                added += e.text.len();
                removed += e.range.len();
                e.range.start + added + e.range.len() - removed
            })
            .collect();
        let after = owners.iter().map(|n| Selection::cursor(ends[*n])).collect();
        self.apply(edits, kind, Some(after))
    }

    /// Every edit goes through here. `after` has the new cursors, or `None` to move
    /// the present ones along with the text.
    fn apply(&mut self, edits: Vec<Edit>, kind: EditKind, after: Option<Vec<Selection>>) -> Result<()> {
        let tops = self.tops()?;
        let (file, view) = self.current();
        let content = file.document.content_id();
        file.history.keep(content, LEFT, view);
        let applied = file.document.edit(edits, kind)?;
        self.follow(&applied, tops)?;
        let (file, view) = self.current();
        if let Some(after) = after {
            view.select(after, view.main_index());
        }
        view.reveal(file.document.text())?;
        file.history.keep(file.document.content_id(), ARRIVED, view);
        Ok(())
    }

    fn undo(&mut self, back: bool) -> Result<()> {
        let tops = self.tops()?;
        let (file, _) = self.current();
        let applied = if back { file.document.undo()? } else { file.document.redo()? };
        let Some(applied) = applied else { return Ok(()) };
        self.follow(&applied, tops)?;
        let (file, view) = self.current();
        let content = file.document.content_id();
        let cursors = file.history.find(content, if back { LEFT } else { ARRIVED }).or_else(|| {
            let (mut added, mut removed) = (0, 0);
            let last = applied.changes.last()?;
            for c in &applied.changes {
                added += c.inserted.len();
                removed += c.removed.len();
            }
            Some((vec![Selection::cursor(last.start + last.removed.len() + added - removed)], 0))
        });
        if let Some((selections, main)) = cursors {
            view.select(selections, main);
        }
        view.reveal(file.document.text())
    }

    /// The start of the first visible line, in each view of the current file.
    fn tops(&self) -> Result<Vec<(PaneId, usize)>> {
        let (file, document, _) = self.focused();
        let views = self.panes.iter().filter_map(|(id, p)| Some((*id, p.views.get(&file)?)));
        views.map(|(id, view)| Ok((id, view.top_position(document.text())?))).collect()
    }

    /// Moves cursors in all views of the current file along with a change.
    fn follow(&mut self, applied: &Applied, tops: Vec<(PaneId, usize)>) -> Result<()> {
        let mapper = Mapper::new(&applied.changes);
        let (id, ..) = self.focused();
        let Some(file) = self.files.get(&id) else { return Ok(()) };
        for (pane, top) in tops {
            if let Some(view) = self.panes.get_mut(&pane).and_then(|p| p.views.get_mut(&id)) {
                view.follow(file.document.text(), &mapper, top)?;
            }
        }
        Ok(())
    }

    // Clipboard. The caller moves the text to and from the system.

    /// The selected text; without a selection, the lines with cursors.
    /// `None` if it is too much for a clipboard.
    pub fn copy(&mut self) -> Result<Option<String>> {
        self.release();
        let (file, view) = self.current();
        let text = file.document.text();
        let lines = view.selections().iter().all(Selection::is_empty);
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for s in view.selections() {
            let range = if lines { whole_lines(text, s)? } else { s.range() };
            if ranges.last() != Some(&range) && !(range.is_empty() && !lines) {
                ranges.push(range);
            }
        }
        if ranges.iter().map(|r| r.len()).sum::<usize>() > COPY_LIMIT {
            return Ok(None);
        }
        let ending = file.document.line_ending()?;
        let mut parts = ranges.into_iter().map(|r| text.string(r)).collect::<Result<Vec<_>>>()?;
        if lines {
            // The last line of a file may have no ending of its own.
            parts.iter_mut().filter(|p| !p.ends_with('\n')).for_each(|p| p.push_str(ending));
        }
        let text = parts.join(if lines { "" } else { ending });
        self.copied = Some(Copied { text: text.clone(), parts, lines });
        Ok(Some(text))
    }

    /// Deletes what [`Workspace::copy`] returns.
    pub fn cut(&mut self) -> Result<Option<String>> {
        self.leave_step();
        let Some(copied) = self.copy()? else { return Ok(None) };
        let lines = self.copied.as_ref().is_some_and(|c| c.lines);
        self.replace_each(EditKind::Step, |text, s| {
            Ok((if lines { whole_lines(text, s)? } else { s.range() }, String::new()))
        })?;
        Ok(Some(copied))
    }

    /// Inserts text at every cursor. If it has as many parts or lines as there are
    /// cursors, each gets its own.
    pub fn paste(&mut self, new: &str) -> Result<()> {
        self.release();
        self.leave_step();
        // Programs differ in which line endings they put on the clipboard.
        let plain = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n");
        let new = plain(new);
        let ending = self.current().0.document.line_ending()?;
        let count = self.current().1.selections().len();
        let empty = self.current().1.selections().iter().all(Selection::is_empty);
        let ours = self.copied.as_ref().filter(|c| plain(&c.text) == new);
        let above = empty && ours.is_some_and(|c| c.lines);
        let mut parts: Vec<String> = match ours {
            Some(c) => c.parts.iter().map(|p| plain(p)).collect(),
            None => new.strip_suffix('\n').unwrap_or(&new).split('\n').map(str::to_owned).collect(),
        };
        if count == 1 || parts.len() != count {
            parts = vec![new];
        }
        if ending != "\n" {
            parts.iter_mut().for_each(|p| *p = p.replace('\n', ending));
        }
        if above {
            // The cursors stay on their lines, which move down.
            let (file, view) = self.current();
            let text = file.document.text();
            let mut edits: Vec<Edit> = Vec::new();
            for (n, s) in view.selections().iter().enumerate() {
                let start = line_of(text, s.head)?.1.start;
                if edits.last().is_none_or(|e| e.range.start != start) {
                    edits.push(Edit::new(start..start, parts[n % parts.len()].as_str()));
                }
            }
            return self.apply(edits, EditKind::Step, None);
        }
        let n = std::cell::Cell::new(0);
        self.replace_each(EditKind::Step, |_, s| {
            let part = &parts[n.replace(n.get() + 1) % parts.len()];
            Ok((s.range(), part.clone()))
        })
    }
}

impl File {
    fn new(document: Document) -> Self {
        // Failing to read the start only costs the guess.
        let indent = find_indent(document.text()).unwrap_or(None);
        Self { document, indent, history: History::default() }
    }
}

/// Guesses how a file is indented from its first lines.
fn find_indent(text: &Text) -> Result<Option<Indent>> {
    let start = text.string(0..boundary(text, text.len().min(1 << 16))?)?;
    let (mut tabs, mut spaces, mut width) = (0, 0, usize::MAX);
    for line in start.lines() {
        let n = line.bytes().take_while(|b| *b == b' ').count();
        let comment = line[n..].starts_with('*');
        if line.starts_with('\t') {
            tabs += 1;
        } else if n >= 2 && n < line.len() && !comment {
            spaces += 1;
            width = width.min(n);
        }
    }
    Ok(match width {
        _ if tabs > spaces => Some(Indent::Tabs),
        2..=8 => Some(Indent::Spaces(width)),
        _ => None,
    })
}

/// Where Backspace deletes to. In indentation made of spaces, that is one level.
fn backspace(text: &Text, at: usize, indent: Indent) -> Result<usize> {
    if let Indent::Spaces(n) = indent {
        let (_, line) = line_of(text, at)?;
        let before = at.saturating_sub(line.start);
        if before > 0 && indentation(text, &line)?.end >= at {
            let to = line.start + (before - 1) / n * n;
            if text.bytes(to..at)?.iter().all(|b| *b == b' ') {
                return Ok(to);
            }
        }
    }
    previous(text, at)
}

/// Reads at most `budget` bytes, and takes what it read off the budget.
fn find(text: &Text, needle: &[u8], range: Range<usize>, budget: &mut usize) -> Result<Option<usize>> {
    const PART: usize = 1 << 16;
    let finder = memchr::memmem::Finder::new(needle);
    let mut at = range.start;
    while at + needle.len() <= range.end && *budget > 0 {
        // Parts overlap, so that a match across an edge is found.
        let end = (at + PART + needle.len() - 1).min(range.end);
        if let Some(n) = finder.find(&text.bytes(at..end)?) {
            return Ok(Some(at + n));
        }
        *budget = budget.saturating_sub(PART);
        at += PART;
    }
    Ok(None)
}
