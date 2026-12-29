//! The mouse in the terminal: for programs that ask for it, for selecting, and for looking
//! through the history. Distances are in window pixels from the first cell.

use super::{App, Panel};
use crate::app::{DOUBLE_CLICK, Travel};
use editor_terminal::{
    self as terminal, Mods, MouseButton, MouseEvent, MouseKind, MouseMode, Scroll, SelectionKind, Side,
};
use slint::language::{KeyboardModifiers, PointerEvent, PointerEventButton, PointerEventKind};

/// Mouse reports or arrow keys sent for one turn of the wheel.
const MOST_STEPS: i32 = 12;

/// What a pressed mouse button does until it is released.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Held {
    /// The program gets its moves.
    Program(MouseButton),
    /// It selects; this is where the pointer is, in window pixels.
    Select(f32, f32),
}

impl Panel {
    /// The pointer is above or below the rows during a selection.
    pub(in crate::app) fn outside(&self) -> bool {
        let height = self.snapshot.rows as f32 * self.line;
        matches!(self.held, Some(Held::Select(_, y)) if !(0.0..height).contains(&y))
    }
}

/// Reads an address around a column: a link the program marked, or one in the text.
fn link_at(cells: &[terminal::Cell], at: usize) -> Option<String> {
    let cell = cells.get(at)?;
    if let Some(link) = cell.extra.as_ref().and_then(|e| e.link.as_ref()) {
        return Some(link.to_string());
    }
    let part = |c: &terminal::Cell| !c.ch.is_whitespace() && !"\"'<>`|{}".contains(c.ch);
    let from = cells[..at].iter().rposition(|c| !part(c)).map_or(0, |n| n + 1);
    let to = cells[at..].iter().position(|c| !part(c)).map_or(cells.len(), |n| at + n);
    let word: Vec<char> = cells.get(from..to)?.iter().map(|c| c.ch).collect();
    // Something can be in front, as in `(https://`.
    let starts = |n: &usize| {
        let rest: String = word[*n..].iter().take(8).collect();
        ["https://", "http://", "file://"].iter().any(|s| rest.starts_with(s))
    };
    let start = (0..word.len()).filter(starts).rfind(|n| from + n <= at)?;
    let link: String = word[start..].iter().collect();
    Some(link.trim_end_matches(|c| ".,;:!?)]".contains(c)).into())
}

fn mods(m: &KeyboardModifiers) -> Mods {
    let mac = cfg!(target_os = "macos");
    Mods { shift: m.shift, alt: m.alt, ctrl: if mac { m.meta } else { m.control } }
}

impl App {
    /// Row, column and half of the cell under a point, or of the nearest one.
    fn terminal_cell(&self, x: f32, y: f32) -> (usize, usize, Side) {
        let (grid, snapshot) = (&self.painter.grid, &self.panel.snapshot);
        let x = (x * self.scale / grid.cell as f32).max(0.0);
        let row = (y * self.scale / grid.line as f32).max(0.0) as usize;
        let side = if x.fract() < 0.5 { Side::Left } else { Side::Right };
        let last = snapshot.cols.saturating_sub(1);
        let side = if x as usize > last { Side::Right } else { side };
        (row.min(snapshot.rows.saturating_sub(1)), (x as usize).min(last), side)
    }

    pub(in crate::app) fn terminal_pointer(&mut self, x: f32, y: f32, event: &PointerEvent) {
        let button = match event.button {
            PointerEventButton::Left => MouseButton::Left,
            PointerEventButton::Middle => MouseButton::Middle,
            PointerEventButton::Right => MouseButton::Right,
            _ => MouseButton::None,
        };
        match event.kind {
            PointerEventKind::Down => self.terminal_pressed(x, y, button, &event.modifiers),
            PointerEventKind::Move => match self.panel.held {
                Some(Held::Select(..)) => {
                    self.panel.held = Some(Held::Select(x, y));
                    self.extend_selection();
                }
                Some(Held::Program(button)) => self.report_mouse(MouseKind::Move, button, x, y, event),
                None if self.panel.mouse == MouseMode::Motion => {
                    self.report_mouse(MouseKind::Move, MouseButton::None, x, y, event);
                }
                None => {}
            },
            _ => {
                if let Some(Held::Program(button)) = self.panel.held.take() {
                    self.report_mouse(MouseKind::Release, button, x, y, event);
                }
            }
        }
    }

    fn report_mouse(&mut self, kind: MouseKind, button: MouseButton, x: f32, y: f32, event: &PointerEvent) {
        let (row, col, _) = self.terminal_cell(x, y);
        if kind == MouseKind::Move && self.panel.pointer == (row, col) {
            return;
        }
        self.panel.pointer = (row, col);
        if let Some(terminal) = self.panel.terminal() {
            // A program that does not read loses the report, and nothing else.
            let _ = terminal.mouse(MouseEvent { kind, button, row, col, mods: mods(&event.modifiers) });
        }
    }

    fn terminal_pressed(&mut self, x: f32, y: f32, button: MouseButton, m: &KeyboardModifiers) {
        self.close_list();
        self.asked = false;
        self.set_home(true);
        let (row, col, side) = self.terminal_cell(x, y);
        let known = m.control && button == MouseButton::Left && row < self.panel.snapshot.rows;
        if let Some(link) = known.then(|| link_at(self.panel.snapshot.row(row), col)).flatten() {
            // Untrusted, so it is only shown.
            self.status = link;
            return self.refresh(Travel::Glide);
        }
        // Shift takes the mouse back from the program.
        if self.panel.mouse != MouseMode::Off && !m.shift {
            self.panel.held = Some(Held::Program(button));
            let event = MouseEvent { kind: MouseKind::Press, button, row, col, mods: mods(m) };
            let _ = self.panel.terminal().map(|t| t.mouse(event));
            self.panel.pointer = (row, col);
        } else if button == MouseButton::Left {
            let now = self.now();
            let (last, count, last_row, last_col) = self.panel.clicks;
            let again = now.saturating_sub(last) < DOUBLE_CLICK && (last_row, last_col) == (row, col);
            let count = if again && count > 0 { count % 3 + 1 } else { 1 };
            self.panel.clicks = (now, count, row, col);
            let kind = match count {
                2 => SelectionKind::Word,
                3 => SelectionKind::Line,
                _ if m.alt => SelectionKind::Block,
                _ => SelectionKind::Character,
            };
            let longer = m.shift && self.panel.snapshot.selected.iter().any(Option::is_some);
            if let Some(terminal) = self.panel.terminal() {
                let mut screen = terminal.screen();
                if longer {
                    screen.extend_selection(row, col, side);
                } else {
                    screen.start_selection(kind, row, col, side);
                }
            }
            self.panel.held = Some(Held::Select(x, y));
        }
        if let Some(tab) = self.panel.tabs.get_mut(self.panel.shown) {
            tab.bell = false;
        }
        self.refresh(Travel::Glide);
        self.show_terminal_now();
    }

    fn extend_selection(&mut self) {
        let Some(Held::Select(x, y)) = self.panel.held else { return };
        let (row, col, side) = self.terminal_cell(x, y);
        if let Some(terminal) = self.panel.terminal() {
            terminal.screen().extend_selection(row, col, side);
        }
        self.show_terminal_now();
    }

    /// Goes on selecting while the pointer is outside.
    pub(in crate::app) fn select_on(&mut self) {
        let Some(Held::Select(_, y)) = self.panel.held else { return };
        if let Some(terminal) = self.panel.terminal() {
            terminal.screen().scroll(Scroll::Lines(if y < 0.0 { 1 } else { -1 }));
        }
        let Some(Held::Select(x, y)) = self.panel.held else { return };
        let (row, col, side) = self.terminal_cell(x, y);
        if let Some(terminal) = self.panel.terminal() {
            terminal.screen().extend_selection(row, col, side);
        }
        if let Some(ui) = self.ui.upgrade() {
            self.draw_terminal(&ui);
            self.draw_terminal_tabs(&ui);
        }
    }

    pub(in crate::app) fn terminal_wheel(&mut self, x: f32, y: f32, by: f32, m: &KeyboardModifiers) {
        self.panel.turned += by * self.scale / self.painter.grid.line as f32;
        let lines = self.panel.turned as i32;
        self.panel.turned -= lines as f32;
        if lines == 0 {
            return;
        }
        if self.panel.wheel_taken && !m.shift {
            let (row, col, _) = self.terminal_cell(x, y);
            let button = if lines > 0 { MouseButton::WheelUp } else { MouseButton::WheelDown };
            let event = MouseEvent { kind: MouseKind::Press, button, row, col, mods: mods(m) };
            for _ in 0..lines.abs().min(MOST_STEPS) {
                let _ = self.panel.terminal().map(|t| t.mouse(event));
            }
            return;
        }
        self.scroll_terminal(Scroll::Lines(lines));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_terminal::{Size, Snapshot};

    #[test]
    fn addresses_are_found_in_the_text() {
        let mut screen = terminal::Screen::new(Size::new(2, 80), terminal::Config::default());
        screen.feed(
            b"see (https://example.org/a?b=1), or \x1b]8;;http://hidden.example/\x1b\\here\x1b]8;;\x1b\\ x",
        );
        let mut snapshot = Snapshot::default();
        screen.update(&mut snapshot);
        let at = |col| link_at(snapshot.row(0), col);
        assert_eq!(at(10).as_deref(), Some("https://example.org/a?b=1"));
        assert_eq!(at(30).as_deref(), Some("https://example.org/a?b=1"));
        assert_eq!(at(37).as_deref(), Some("http://hidden.example/"));
        for nothing in [0, 3, 4, 42, 79, 500] {
            assert_eq!(at(nothing), None, "{nothing}");
        }
    }
}
