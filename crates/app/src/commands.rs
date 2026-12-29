//! Every command by name. Shortcuts, the palette and the window all use this one list.

use crate::strings::Key;
use editor_terminal::Scroll;
use editor_view::{Axis, Command as Edit, Motion};

#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Edit(Edit),
    Copy,
    Cut,
    Paste,
    NewFile,
    OpenFile,
    Save,
    SaveAs,
    SaveAll,
    CloseFile,
    ReopenFile,
    /// Shows another open file; the number is how many tabs to move.
    NextFile(isize),
    Quit,
    Split(Axis),
    ClosePane,
    NextPane(isize),
    ToggleMotion,
    /// Changes the text size by this many steps; 0 goes back to the setting.
    Zoom(i32),
    About,
    Report,

    Find,
    Replace,
    FindNext,
    FindPrevious,
    ReplaceOne,
    ReplaceAll,
    ToggleCase,
    ToggleWord,
    ToggleRegex,
    FindInProject,
    CloseSearch,

    Commands,
    Files,
    GoToLine,
    Themes,
    Presets,
    ConfigFiles,
    Problems,
    /// Moves in the open list, by lines or by pages.
    Step(isize),
    Page(isize),
    Accept,
    CloseList,
    FocusQuestion,
    CloseQuestion,

    /// Shows the terminal and goes there, or hides it.
    Terminal,
    /// Goes back to the text and leaves the terminal open.
    Editor,
    HideTerminal,
    NewTerminal,
    CloseTerminal,
    NextTerminal(isize),
    ScrollTerminal(Scroll),

    OpenSettings,
    OpenKeys,
    Trust(bool),
}

impl Action {
    /// Text fields do these by themselves.
    pub fn is_for_text(&self) -> bool {
        matches!(self, Action::Edit(_) | Action::Copy | Action::Cut | Action::Paste)
    }

    /// Whether it is about the open files, so the keyboard goes to them afterwards even
    /// if it came from the terminal.
    pub fn is_for_editor(&self) -> bool {
        use Action::*;
        let edits = matches!(self, Edit(_) | Cut | NewFile | OpenFile | SaveAs | CloseFile | ReopenFile);
        let moves = matches!(self, NextFile(_) | Split(_) | ClosePane | NextPane(_) | Report | GoToLine);
        let looks = matches!(self, Find | Replace | FindNext | FindPrevious | ReplaceOne | ReplaceAll);
        edits || moves || looks || matches!(self, FindInProject | OpenSettings | OpenKeys)
    }
}

pub struct Command {
    pub id: &'static str,
    pub name: Key,
    pub action: Action,
}

const fn new(id: &'static str, name: Key, action: Action) -> Command {
    Command { id, name, action }
}

const fn go(id: &'static str, name: Key, motion: Motion) -> Command {
    new(id, name, Action::Edit(Edit::Move(motion)))
}

const fn select(id: &'static str, name: Key, motion: Motion) -> Command {
    new(id, name, Action::Edit(Edit::Extend(motion)))
}

const fn edit(id: &'static str, name: Key, command: Edit) -> Command {
    new(id, name, Action::Edit(command))
}

pub static COMMANDS: &[Command] = &[
    new("file.new", Key::DoNew, Action::NewFile),
    new("file.open", Key::DoOpen, Action::OpenFile),
    new("file.save", Key::DoSave, Action::Save),
    new("file.save_as", Key::DoSaveAs, Action::SaveAs),
    new("file.save_all", Key::DoSaveAll, Action::SaveAll),
    new("tab.close", Key::DoClose, Action::CloseFile),
    new("tab.reopen", Key::DoReopen, Action::ReopenFile),
    new("tab.next", Key::DoNextTab, Action::NextFile(1)),
    new("tab.previous", Key::DoPreviousTab, Action::NextFile(-1)),
    new("app.quit", Key::DoQuit, Action::Quit),
    edit("edit.undo", Key::DoUndo, Edit::Undo),
    edit("edit.redo", Key::DoRedo, Edit::Redo),
    new("edit.cut", Key::DoCut, Action::Cut),
    new("edit.copy", Key::DoCopy, Action::Copy),
    new("edit.paste", Key::DoPaste, Action::Paste),
    edit("edit.new_line", Key::DoNewLine, Edit::NewLine),
    edit("edit.indent", Key::DoIndent, Edit::Tab),
    edit("edit.outdent", Key::DoOutdent, Edit::Outdent),
    edit("edit.backspace", Key::DoBackspace, Edit::Backspace),
    edit("edit.delete", Key::DoDelete, Edit::Delete),
    edit("edit.delete_word_left", Key::DoDeleteWordLeft, Edit::DeleteWordLeft),
    edit("edit.delete_word_right", Key::DoDeleteWordRight, Edit::DeleteWordRight),
    edit("select.all", Key::DoSelectAll, Edit::SelectAll),
    edit("select.line", Key::DoSelectLine, Edit::SelectLine),
    edit("select.next_match", Key::DoSelectNextMatch, Edit::AddNextMatch),
    edit("select.single", Key::DoSelectSingle, Edit::SingleCursor),
    edit("cursor.add_above", Key::DoAddAbove, Edit::AddCursorAbove),
    edit("cursor.add_below", Key::DoAddBelow, Edit::AddCursorBelow),
    go("cursor.left", Key::DoLeft, Motion::Left),
    go("cursor.right", Key::DoRight, Motion::Right),
    go("cursor.up", Key::DoUp, Motion::Up),
    go("cursor.down", Key::DoDown, Motion::Down),
    go("cursor.word_left", Key::DoWordLeft, Motion::WordLeft),
    go("cursor.word_right", Key::DoWordRight, Motion::WordRight),
    go("cursor.line_start", Key::DoLineStart, Motion::LineStart),
    go("cursor.line_end", Key::DoLineEnd, Motion::LineEnd),
    go("cursor.page_up", Key::DoPageUp, Motion::PageUp),
    go("cursor.page_down", Key::DoPageDown, Motion::PageDown),
    go("cursor.start", Key::DoStart, Motion::DocumentStart),
    go("cursor.end", Key::DoEnd, Motion::DocumentEnd),
    select("select.left", Key::DoSelectLeft, Motion::Left),
    select("select.right", Key::DoSelectRight, Motion::Right),
    select("select.up", Key::DoSelectUp, Motion::Up),
    select("select.down", Key::DoSelectDown, Motion::Down),
    select("select.word_left", Key::DoSelectWordLeft, Motion::WordLeft),
    select("select.word_right", Key::DoSelectWordRight, Motion::WordRight),
    select("select.line_start", Key::DoSelectLineStart, Motion::LineStart),
    select("select.line_end", Key::DoSelectLineEnd, Motion::LineEnd),
    select("select.page_up", Key::DoSelectPageUp, Motion::PageUp),
    select("select.page_down", Key::DoSelectPageDown, Motion::PageDown),
    select("select.start", Key::DoSelectStart, Motion::DocumentStart),
    select("select.end", Key::DoSelectEnd, Motion::DocumentEnd),
    new("search.find", Key::DoFind, Action::Find),
    new("search.replace", Key::DoReplace, Action::Replace),
    new("search.next", Key::DoFindNext, Action::FindNext),
    new("search.previous", Key::DoFindPrevious, Action::FindPrevious),
    new("search.replace_one", Key::DoReplaceOne, Action::ReplaceOne),
    new("search.replace_all", Key::DoReplaceAll, Action::ReplaceAll),
    new("search.case", Key::DoCase, Action::ToggleCase),
    new("search.word", Key::DoWord, Action::ToggleWord),
    new("search.regex", Key::DoRegex, Action::ToggleRegex),
    new("search.in_project", Key::DoFindInProject, Action::FindInProject),
    new("search.close", Key::DoCloseSearch, Action::CloseSearch),
    new("palette.commands", Key::DoCommands, Action::Commands),
    new("palette.files", Key::DoFiles, Action::Files),
    new("go.line", Key::DoGoToLine, Action::GoToLine),
    new("list.previous", Key::DoListUp, Action::Step(-1)),
    new("list.next", Key::DoListDown, Action::Step(1)),
    new("list.previous_page", Key::DoListPageUp, Action::Page(-1)),
    new("list.next_page", Key::DoListPageDown, Action::Page(1)),
    new("list.accept", Key::DoListAccept, Action::Accept),
    new("list.close", Key::DoListClose, Action::CloseList),
    new("question.focus", Key::DoAnswer, Action::FocusQuestion),
    new("question.close", Key::DoCloseQuestion, Action::CloseQuestion),
    new("view.split", Key::DoSplit, Action::Split(Axis::Right)),
    new("view.split_down", Key::DoSplitDown, Action::Split(Axis::Down)),
    new("view.close_pane", Key::DoClosePane, Action::ClosePane),
    new("view.next_pane", Key::DoNextPane, Action::NextPane(1)),
    new("view.previous_pane", Key::DoPreviousPane, Action::NextPane(-1)),
    new("view.toggle_motion", Key::DoMotion, Action::ToggleMotion),
    new("view.zoom_in", Key::DoZoomIn, Action::Zoom(1)),
    new("view.zoom_out", Key::DoZoomOut, Action::Zoom(-1)),
    new("view.zoom_reset", Key::DoZoomReset, Action::Zoom(0)),
    new("view.terminal", Key::DoTerminal, Action::Terminal),
    new("view.editor", Key::DoEditor, Action::Editor),
    new("view.hide_terminal", Key::DoHideTerminal, Action::HideTerminal),
    new("terminal.new", Key::DoNewTerminal, Action::NewTerminal),
    new("terminal.close", Key::DoCloseTerminal, Action::CloseTerminal),
    new("terminal.next", Key::DoNextTerminal, Action::NextTerminal(1)),
    new("terminal.previous", Key::DoPreviousTerminal, Action::NextTerminal(-1)),
    new("terminal.page_up", Key::DoTerminalPageUp, Action::ScrollTerminal(Scroll::PageUp)),
    new("terminal.page_down", Key::DoTerminalPageDown, Action::ScrollTerminal(Scroll::PageDown)),
    new("terminal.top", Key::DoTerminalTop, Action::ScrollTerminal(Scroll::Top)),
    new("terminal.bottom", Key::DoTerminalBottom, Action::ScrollTerminal(Scroll::Bottom)),
    new("settings.open", Key::DoSettings, Action::OpenSettings),
    new("settings.files", Key::DoConfigFiles, Action::ConfigFiles),
    new("settings.problems", Key::DoProblems, Action::Problems),
    new("keys.open", Key::DoKeys, Action::OpenKeys),
    new("keys.choose_preset", Key::DoPreset, Action::Presets),
    new("theme.choose", Key::DoTheme, Action::Themes),
    new("project.trust", Key::DoTrust, Action::Trust(true)),
    new("project.untrust", Key::DoUntrust, Action::Trust(false)),
    new("help.startup_report", Key::DoReport, Action::Report),
    new("help.about", Key::DoAbout, Action::About),
];

/// `None` for a command that a newer version or a component may have.
pub fn find(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.id == id)
}

/// Commands worth offering in a list. Those that only work inside a list are not.
pub fn offered() -> impl Iterator<Item = &'static Command> {
    COMMANDS.iter().filter(|c| {
        let steps =
            matches!(c.action, Action::Step(_) | Action::Page(_) | Action::Accept | Action::CloseList);
        !steps && !matches!(c.action, Action::Commands | Action::FocusQuestion | Action::CloseQuestion)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_settings::{Keymap, KeymapSources, Platform};

    #[test]
    fn names_are_unique_and_the_preset_uses_them() {
        for (n, c) in COMMANDS.iter().enumerate() {
            assert!(COMMANDS[..n].iter().all(|other| other.id != c.id), "{}", c.id);
        }
        // These come with later milestones. A misspelt name would show up here.
        const LATER: [&str; 14] = [
            "completion.accept",
            "completion.close",
            "completion.show",
            "edit.toggle_comment",
            "go.back",
            "go.definition",
            "go.forward",
            "go.references",
            "line.delete",
            "line.move_down",
            "line.move_up",
            "symbol.rename",
            "view.bottom_panel",
            "view.side_panel",
        ];
        for platform in [Platform::Linux, Platform::Windows, Platform::Mac] {
            let map = Keymap::load(platform, &KeymapSources::default());
            let commands = map.bindings().iter().map(|b| &*b.command);
            let mut missing: Vec<&str> = commands.filter(|c| find(c).is_none()).collect();
            missing.sort();
            missing.dedup();
            assert_eq!(missing, LATER);
        }
    }
}
