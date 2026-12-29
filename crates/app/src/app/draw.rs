//! Turns the workspace into rows of pixels, cursors and labels, touching only what
//! changed.

use super::{
    App, DIVIDER, DRAG_SCROLL, FRAME, Pane, Row, Travel,
    find::{Goal, Mode},
};
use crate::{
    NAME,
    config::{CursorStyle, Numbers},
    paint::{Columns, Look},
    strings::{Key, fill, plural},
    ui::{CursorUi, DividerUi, PaneUi, RowUi, Shell, TabUi},
};
use editor_search::Cancel;
use editor_text::Result;
use editor_view::{
    LONG_LINE, Rect,
    motion::{Glide, blink, next_blink},
};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, VecModel};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    ops::ControlFlow,
    time::{Duration, Instant},
};

/// Search results drawn in one pane.
const MARKS: usize = 5000;

pub(super) fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Columns or lines that a jump must cover to leave a smear.
const LONG_JUMP: (f64, f64) = (8.0, 3.0);

/// Draws the cursor back to where it was a moment ago, along the longer way only: a box
/// over both ends of a slanting jump would be a block, not a smear.
fn stretch(cursor: &mut CursorUi, dx: f32, dy: f32) {
    let (length, way) = if dx.abs() >= dy.abs() { (&mut cursor.width, dx) } else { (&mut cursor.height, dy) };
    *length += way.abs();
    if way > 0.0 {
        if dx.abs() >= dy.abs() {
            cursor.x -= way;
        } else {
            cursor.y -= way;
        }
    }
    cursor.strength *= 0.6;
}

/// Changes only what differs, so that only that is drawn again.
pub(super) fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, new: Vec<T>) {
    while model.row_count() > new.len() {
        model.remove(model.row_count() - 1);
    }
    for (n, item) in new.into_iter().enumerate() {
        match model.row_data(n) {
            Some(old) if old == item => {}
            Some(_) => model.set_row_data(n, item),
            None => model.push(item),
        }
    }
}

impl App {
    /// Brings the whole window up to date. Only lines that changed are drawn.
    pub fn refresh(&mut self, travel: Travel) {
        let start = Instant::now();
        let Some(ui) = self.ui.upgrade() else { return };
        self.arrange(&ui);
        for n in 0..self.panes.len() {
            let result = self.draw_rows(n, travel);
            self.check(result);
        }
        self.draw_cursors(&ui);
        self.page_due = true;
        self.sync_page_if_time(&ui);
        self.draw_panels(&ui);
        self.draw_search(&ui);
        self.refresh_terminal(&ui);
        if self.search.open == Some(Mode::Project) {
            self.draw_results();
        }
        self.schedule(&ui);
        if let Some(timings) = &mut self.timings {
            timings.push(start.elapsed());
        }
    }

    /// Only what moves by itself: scrolling, the cursor and its blinking.
    pub(super) fn tick(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if self.panel.outside() && self.drag_wait(self.now()).is_zero() {
            self.dragged = self.now();
            self.select_on();
        }
        if self.drag_outside() && self.drag_wait(self.now()).is_zero() {
            self.dragged = self.now();
            self.drag_on();
            return self.refresh(Travel::Jump);
        }
        let now = self.now();
        for n in 0..self.panes.len() {
            if self.panes[n].top.position(now) != self.panes[n].drawn_top {
                let result = self.draw_rows(n, Travel::Glide);
                self.page_due = true;
                self.check(result);
            }
        }
        self.draw_cursors(&ui);
        self.sync_page_if_time(&ui);
        self.terminal_tick(&ui);
        if self.count_wait(now) == Some(Duration::ZERO) {
            self.look(Goal::Count);
        }
        if self.autosave_wait(now) == Some(Duration::ZERO) {
            self.save_all(true);
            return self.refresh(Travel::Glide);
        }
        self.schedule(&ui);
    }

    /// Time until a selection scrolls on. Counted, because output of a terminal can come more
    /// often than this and starts the timer anew.
    fn drag_wait(&self, now: Duration) -> Duration {
        (self.dragged + DRAG_SCROLL).saturating_sub(now)
    }

    /// Sets the blink and starts the timer for the next change, if there will be one.
    pub(super) fn schedule(&mut self, ui: &Shell) {
        let now = self.now();
        let blinks = self.animate() && self.applied.prefs.blink && self.window_active && !self.panel.home;
        let idle = now.saturating_sub(self.last_input);
        ui.set_blink(if blinks { blink(idle) } else { 1.0 });
        let moving = self.panes.iter().any(|p| !p.finished(now));
        let next = if moving {
            Some(FRAME)
        } else if self.drag_outside() || self.panel.outside() {
            Some(self.drag_wait(now))
        } else if blinks {
            next_blink(idle)
        } else {
            None
        };
        let page = (self.page_due && self.compose.is_empty()).then(|| self.page_wait(now));
        let waits = [next, page, self.count_wait(now), self.autosave_wait(now), self.panel.wait(now)];
        match waits.into_iter().flatten().min() {
            Some(wait) => {
                self.timer.set_interval(wait);
                self.timer.restart();
            }
            None => self.timer.stop(),
        }
    }

    pub(super) fn arrange(&mut self, ui: &Shell) {
        let scale = ui.window().scale_factor();
        if scale != self.scale {
            self.scale = scale;
            self.painter.set_scale(scale);
        }
        // Together with a terminal, both must leave something for the text.
        let (part, most) = if self.panel.is_open() { (0.25, 8) } else { (0.4, 16) };
        let rows = (ui.get_window_height() * part / 24.0) as usize;
        self.results.rows = rows.clamp(3, most);
        self.arrange_terminal(ui);
        let area = Rect { x: 0.0, y: 0.0, width: ui.get_area_width(), height: ui.get_area_height() };
        let (rects, dividers) = self.work.layout().arrange(area, DIVIDER);
        let line = self.painter.line as f32;
        ui.set_row_height(line / scale);
        ui.set_display_scale(scale);
        let mut old = std::mem::take(&mut self.panes);
        for (id, rect) in rects {
            let Some((file, document, _)) = self.work.pane(id) else { continue };
            let known = old.iter().position(|p| p.id == id).map(|n| old.swap_remove(n));
            let mut pane = known.unwrap_or_else(|| Pane::new(id, file));
            let digits = document.text().line_count().ilog10() + 1;
            let digits = if self.applied.prefs.numbers == Numbers::Off { 0 } else { digits.max(3) + 2 };
            let numbers = ((digits + 1) as f32 * self.painter.column).round();
            let width = (rect.width * scale).max(0.0);
            pane.rect = rect;
            pane.columns = Columns { width: width as u32, text: numbers as i32, left: 0.0 };
            let columns = (width - numbers) / self.painter.column;
            self.work.resize(id, (rect.height * scale / line) as f64, columns as f64);
            self.panes.push(pane);
        }
        let ui_dividers = dividers.iter().map(|d| DividerUi {
            x: d.rect.x,
            y: d.rect.y,
            width: d.rect.width,
            height: d.rect.height,
            sideways: d.axis == editor_view::Axis::Right,
        });
        update(&self.models.dividers, ui_dividers.collect());
        self.dividers = dividers;
    }

    /// Some scripts are drawn wider or narrower than the columns they count as, above all
    /// when their font is missing. If the cursor is still out of sight, goes the rest
    /// of the way.
    pub(super) fn show_cursor(&mut self) {
        // Letters can change shape at a new starting point, so look again.
        for _ in 0..4 {
            if !self.shift_to_cursor() {
                break;
            }
        }
    }

    /// Returns whether it had to move.
    fn shift_to_cursor(&mut self) -> bool {
        let Some(pane) = self.panes.iter().find(|p| p.id == self.work.focus()) else { return false };
        let head = self.work.focused().2.main().head;
        let Some((_, row)) = pane.row_of(head) else { return false };
        let Some(at) = row.line.clip.shown.to_shown(head) else { return false };
        let column = self.painter.column;
        let x = row.line.cursor(at, pane.columns, column);
        let past = x + column - pane.columns.width as f32;
        let before = x < pane.columns.text as f32 - 1.0 && pane.columns.left > 0.0;
        let hidden = (past > 0.0 || before) && pane.columns.width > 0;
        if hidden {
            let clip = &row.line.clip;
            let shift = if past > 0.0 && clip.line.len() > LONG_LINE {
                // Bytes count as columns here, so find the letter to start from.
                let edge = pane.columns.text as f32 + past;
                let mut starts = clip.shown.letters();
                let start = starts.find(|&o| o >= at || row.line.cursor(o, pane.columns, column) >= edge);
                let start = clip.shown.to_source(start.unwrap_or(at)) - clip.line.start;
                start as f64 - pane.columns.left
            } else {
                (past / column).ceil() as f64
            };
            self.work.shift(pane.id, shift);
            self.refresh(Travel::Jump);
        }
        hidden
    }

    /// Search results in the visible lines, found again only when something changed.
    fn mark(&mut self, n: usize) -> Result<()> {
        let pane = &mut self.panes[n];
        let marks = self.search.marks().zip(self.work.pane(pane.id));
        let (Some((marks, (file, document, view))), Some(pattern)) = (marks, &self.search.pattern) else {
            pane.found = (0, Vec::new());
            return Ok(());
        };
        let text = document.text();
        let lines = view.visible(text, pane.drawn_top);
        let key =
            hash((marks, file, document.revision(), &lines, view.left().to_bits(), view.columns().to_bits()));
        if pane.found.0 == key || lines.is_empty() {
            return Ok(());
        }
        let mut found = Vec::new();
        let on = |m| {
            found.push(m);
            // A pattern can match everywhere; more than this cannot be told apart.
            if found.len() < MARKS { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
        };
        let whole = text.line_range(lines.start)?.start..text.line_range(lines.end - 1)?.end;
        // Never cancelled; and without marks the text can still be read.
        let _ = if whole.len() < lines.len().max(16) * LONG_LINE {
            pattern.in_range(text, whole, &Cancel::default(), on)
        } else {
            let mut on = on;
            lines.clone().try_for_each(|line| {
                let part = view.clip(text, line)?.shown.source;
                pattern.in_range(text, part, &Cancel::default(), &mut on)
            })
        };
        pane.found = (key, found);
        Ok(())
    }

    pub(super) fn draw_rows(&mut self, n: usize, travel: Travel) -> Result<()> {
        let now = self.now();
        let animate = self.animate();
        let glides = animate && self.applied.prefs.glide;
        let numbers = self.applied.prefs.numbers;
        let pane = &mut self.panes[n];
        let Some((file, _, view)) = self.work.pane(pane.id) else { return Ok(()) };
        let grid = (self.painter.version, pane.columns.text);
        let travel = if std::mem::replace(&mut pane.grid, grid) == grid { travel } else { Travel::Jump };
        let focused = pane.id == self.work.focus();
        if pane.file != file || pane.rows.is_empty() {
            pane.file = file;
            pane.top = Glide::still(view.top());
        }
        if travel == Travel::Jump || !animate {
            pane.top = Glide::still(view.top());
        } else if pane.top.target() != view.top() {
            pane.top = pane.top.toward(view.top(), view.lines(), now);
        }
        pane.columns.left = view.left();
        pane.drawn_top = pane.top.position(now);
        self.mark(n)?;
        let pane = &mut self.panes[n];
        let Some((_, document, view)) = self.work.pane(pane.id) else { return Ok(()) };
        let text = document.text();
        let top = pane.drawn_top;
        let lines = view.visible(text, top);
        pane.move_rows(lines.start, lines.len());

        let basis = hash((
            file,
            document.revision(),
            view.left().to_bits(),
            view.columns().to_bits(),
            self.painter.version,
        ));
        let same = basis == pane.basis;
        pane.basis = basis;
        let main = view.main();
        let theme = hash(&self.painter.theme.name);
        let main_line = if numbers == Numbers::Relative { text.line_at(main.head)? } else { 0 };
        let compose = (focused && !self.compose.is_empty()).then_some(self.compose.as_str());
        for (n, number) in lines.clone().enumerate() {
            let old = pane.rows[n].take();
            let composed_before = old.as_ref().is_some_and(|r| r.line.composing());
            let mut row = match old {
                Some(row) if same && compose.is_none() && !composed_before => row,
                old => {
                    let clip = view.clip(text, number)?;
                    let here = (clip.line.start..=clip.line.end).contains(&main.head);
                    let compose =
                        compose.filter(|_| here).and_then(|c| Some((clip.shown.to_shown(main.head)?, c)));
                    let key = hash((&clip.shown.text, clip.column, compose, self.painter.version));
                    match old {
                        Some(mut row) if row.text == key => {
                            row.line.clip = clip;
                            row
                        }
                        // The old image stays until the new one replaces it.
                        _ => Row { line: self.painter.layout(clip, compose), text: key, look: 0 },
                    }
                }
            };
            let clip = &row.line.clip;
            let mut look = Look::default();
            let line = clip.line.start..clip.line.end + 1;
            let first = pane.found.1.partition_point(|m| m.end <= line.start);
            for m in pane.found.1[first..].iter().take_while(|m| m.start < line.end) {
                let covered = &clip.shown.source;
                let shown = |p: usize| clip.shown.to_shown(p.clamp(covered.start, covered.end));
                if let (Some(a), Some(b)) = (shown(m.start), shown(m.end))
                    && a < b
                {
                    look.found.push((a..b, focused && *m == main.range()));
                }
            }
            for s in view.selections().iter().filter(|s| !s.is_empty()) {
                if s.end() < clip.line.start || s.start() > clip.line.end {
                    continue;
                }
                let covered = &clip.shown.source;
                let shown = |p: usize| clip.shown.to_shown(p.clamp(covered.start, covered.end));
                if let (Some(a), Some(b)) = (shown(s.start()), shown(s.end()))
                    && a < b
                {
                    look.selected.push(a..b);
                }
                look.past_end |= s.end() > clip.line.end;
            }
            let here = (clip.line.start..=clip.line.end).contains(&main.head);
            look.active = focused && main.is_empty() && here;
            let c = pane.columns;
            let shown_number = match numbers {
                Numbers::Off => None,
                Numbers::Relative if number != main_line => Some(number.abs_diff(main_line)),
                _ => Some(number + 1),
            };
            let key = hash((row.text, shown_number, &look, c.width, c.text, c.left.to_bits(), theme));
            if row.look != key {
                row.look = key;
                let pixels = self.painter.row(&row.line, shown_number, &look, c);
                let buffer = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
                    &pixels.data,
                    pixels.width,
                    self.painter.line,
                );
                pane.images.set_row_data(n, RowUi { source: Image::from_rgb8(buffer), active: look.active });
            }
            pane.rows[n] = Some(row);
        }

        let hidden = (top - lines.start as f64) as f32 * self.painter.line as f32;
        let ui = PaneUi {
            x: pane.rect.x,
            y: pane.rect.y,
            width: pane.rect.width,
            height: pane.rect.height,
            offset: hidden.round() / self.scale,
            rows: ModelRc::from(pane.images.clone()),
        };
        match self.models.panes.row_data(n) {
            Some(old) if old == ui => {}
            Some(_) => self.models.panes.set_row_data(n, ui),
            None => self.models.panes.push(ui),
        }

        // Send the cursor on its way.
        let target = pane.row_of(main.head).and_then(|(line, row)| {
            let at = row.line.clip.shown.to_shown(main.head)?;
            Some((row.line.cursor(at, pane.columns, self.painter.column) as f64, line as f64))
        });
        if let Some((x, line)) = target {
            for (glide, to, reach) in
                [(&mut pane.cursor.0, x, f64::MAX), (&mut pane.cursor.1, line, view.lines())]
            {
                if travel == Travel::Jump || !glides {
                    *glide = Glide::still(to);
                } else if glide.target() != to {
                    *glide = glide.toward(to, reach, now);
                }
            }
        }
        Ok(())
    }

    pub(super) fn draw_cursors(&mut self, ui: &Shell) {
        let now = self.now();
        let (line, column) = (self.painter.line as f32, self.painter.column);
        let mut cursors = Vec::new();
        let smears = self.applied.prefs.stretch && self.animate();
        while self.models.panes.row_count() > self.panes.len() {
            self.models.panes.remove(self.models.panes.row_count() - 1);
        }
        for pane in &self.panes {
            let Some((_, _, view)) = self.work.pane(pane.id) else { continue };
            let live = pane.id == self.work.focus() && !self.panel.home;
            let top = pane.top.position(now);
            let main = view.main();
            let (style, border) = (self.applied.prefs.cursor, self.applied.prefs.cursor_width);
            let place = |x: f32, y: f64, wide: f32, target: bool| {
                let y = ((y - top) as f32 * line).round();
                let (from, to) = (y.max(0.0), (y + line).min(pane.rect.height * self.scale));
                let inside = x >= pane.columns.text as f32 - 1.0 && x < pane.columns.width as f32;
                let (x, y) = (pane.rect.x + x.round() / self.scale, pane.rect.y + from / self.scale);
                if target {
                    ui.set_caret_x(x);
                    ui.set_caret_y(y);
                } else if inside && to > from {
                    let height = (to - from) / self.scale;
                    let wide = wide.round() / self.scale;
                    let filled = CursorUi { x, y, width: wide, height, border: 0.0, strength: 1.0, live };
                    return Some(match style {
                        CursorStyle::Bar => CursorUi { width: border, ..filled },
                        CursorStyle::Block => CursorUi { strength: 0.5, ..filled },
                        CursorStyle::Outline => CursorUi { border, ..filled },
                        CursorStyle::Underline => CursorUi {
                            y: y + (height - border).max(0.0),
                            height: border.min(height),
                            ..filled
                        },
                    });
                }
                None
            };
            for s in view.selections() {
                let Some((number, row)) = pane.row_of(s.head) else { continue };
                let Some(at) = row.line.clip.shown.to_shown(s.head) else { continue };
                let x = row.line.cursor(at, pane.columns, column);
                // As wide as the letter it is on; a bar does not need to know.
                let shown = &row.line.clip.shown;
                let next = (style != CursorStyle::Bar).then(|| shown.letters().find(|&l| l > at));
                let next = next.map(|n| n.unwrap_or(shown.text.len())).filter(|n| *n > at);
                let wide = next.map_or(0.0, |n| (row.line.cursor(n, pane.columns, column) - x).abs());
                let wide = if wide < column / 2.0 { column } else { wide };
                if *s == main && live {
                    let (across, down) = &pane.cursor;
                    let mut drawn = place(across.position(now) as f32, down.position(now), wide, false);
                    // Input-method windows open where the cursor will be.
                    place(x, number as f64, wide, true);
                    let long =
                        across.distance() >= LONG_JUMP.0 * column as f64 || down.distance() >= LONG_JUMP.1;
                    if smears
                        && long
                        && let Some(cursor) = &mut drawn
                    {
                        let dx = (across.position(now) - across.tail(now)) as f32 / self.scale;
                        let dy = (down.position(now) - down.tail(now)) as f32 * line / self.scale;
                        stretch(cursor, dx, dy);
                        // Never over the line numbers or out of the pane.
                        let left = pane.rect.x + pane.columns.text as f32 / self.scale;
                        let (x, y) = (cursor.x.max(left), cursor.y.max(pane.rect.y));
                        cursor.width = (cursor.x + cursor.width).min(pane.rect.x + pane.rect.width) - x;
                        cursor.height = (cursor.y + cursor.height).min(pane.rect.y + pane.rect.height) - y;
                        (cursor.x, cursor.y) = (x, y);
                    }
                    cursors.extend(drawn);
                } else {
                    cursors.extend(place(x, number as f64, wide, false));
                }
            }
        }
        update(&self.models.cursors, cursors);
    }

    pub(super) fn draw_panels(&mut self, ui: &Shell) {
        let shown = self.work.focused().0;
        let tabs = self.work.files().map(|(id, document)| {
            let title = self.title(id);
            TabUi {
                close_label: fill(Key::CloseTab, &[&title]).into(),
                title: title.into(),
                active: id == shown,
                unsaved: document.has_unsaved_changes(),
            }
        });
        update(&self.models.tabs, tabs.collect());
        ui.set_window_title(format!("{} - {NAME}", self.title(shown)).into());
        if let Ok((line, column)) = self.work.position() {
            let mut position = fill(Key::Position, &[&(line + 1).to_string(), &(column + 1).to_string()]);
            let count = self.work.focused().2.selections().len();
            if count > 1 {
                position = format!("{}   {position}", plural(Key::Cursors, count));
            }
            ui.set_position(position.into());
        }
        // This matters more than any other message.
        let problem = self.recovery.problem().map(|p| fill(Key::RecoveryBroken, &[&p]));
        ui.set_status(problem.unwrap_or_else(|| self.status.clone()).into());
    }
}
