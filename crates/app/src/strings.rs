//! Every text a person can see. Language packs will replace these by key (D-042), so
//! nothing visible may be written anywhere else. `{}` marks where a value goes.

use crate::NAME;
use editor_settings::{Problem, ProblemKind};
use editor_text::Error;

macro_rules! texts {
    ($($key:ident => $english:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Key { $($key),* }

        pub fn text(key: Key) -> &'static str {
            match key { $(Key::$key => $english),* }
        }
    };
}

texts! {
    Untitled => "Untitled",
    Unsaved => "unsaved",
    CloseTab => "Close {}",
    CloseSymbol => "×",
    EditorLabel => "Editor",
    Ready => "Ready",
    Position => "Line {}, column {}",
    Cursors => "{} cursors",
    Saving => "Saving {}",
    Saved => "Saved {}",
    Opened => "Opened {}",
    NoMoreMatches => "No more matches",
    StoppedLooking => "No match nearby; stopped looking in this large file",
    TooMuchToCopy => "The selection is too large to copy",
    MotionOn => "Animations on",
    MotionOff => "Animations off",
    CloseAgain => "{} has unsaved changes. Close it again to discard them",
    About => "About",
    AboutText => "{} {}",
    OpenPrompt => "Open file",
    SavePrompt => "Save as",
    PathHint => "Path",
    Accept => "OK",
    Cancel => "Cancel",
    RecoveryFound => "Unsaved work was found: {}",
    Restore => "Restore",
    Discard => "Delete it",
    Later => "Later",
    Restored => "Restored unsaved work",
    RestoredChanged => "Restored, but {} has changed since; saving will ask first",
    RecoveryBroken => "Unsaved work is not protected right now: {}",
    RecoveryElsewhere => "Unsaved work is kept in {} until the usual folder works again",
    ConflictPrompt => "{} was changed by another program",
    ExistsPrompt => "{} already exists",
    Overwrite => "Overwrite",
    Failed => "{}: {}",
    BadRange => "that position does not exist in this text",
    NotAFile => "this is not a regular file",
    Encoding => "UTF-16 files are not supported yet",
    ChangedOnDisk => "the file was changed by another program",
    AlreadyExists => "the file already exists",
    SourceChanged => "the open file was overwritten by another program",
    SaveInProgress => "a save is already in progress",
    NoPath => "there is no file name yet",
    RecoveryBaseChanged => "the original file for this recovery has changed",
    BadJournal => "the recovery data is damaged",
    Usage => "usage: {} [--config-dir <folder>] [--recovery-dir <folder>] [--no-motion] [--script] [folder] [file ...]",

    NotYet => "{} is not available yet",
    NoShortcut => "{} is not a shortcut",
    FontMissing => "The font {} is not installed",
    NotChanged => "The setting could not be changed: {}",
    NotEditable => "the settings file has errors that must be fixed first",
    BadValue => "that value does not fit",
    TrustPrompt => "Settings of {} can run programs. Trust this folder?",
    Trust => "Trust",
    NotNow => "Not now",
    Trusted => "{} is trusted",
    Untrusted => "{} is not trusted",
    NoProject => "Start with a folder to use this",
    ProblemPlace => "{}, line {}: {}",
    ProblemFile => "{}: {}",
    ProblemNamed => "{}: {}",
    ProblemHint => "{} (did you mean {}?)",
    MoreProblems => "{} ({} more)",
    NoProblems => "No problems in the settings",

    ListCommands => "Run a command",
    ListFiles => "Open a file by name",
    ListThemes => "Choose a theme",
    ListConfig => "Open a settings file",
    ListProblems => "Problems in the settings",
    ListLine => "Line, or line:column (1 to {})",
    ListNone => "Nothing matches",
    ListLoading => "Looking for files; {} so far",
    ListCount => "{} files",
    ListFailed => "The folder could not be read: {}",
    UserSettings => "User settings",
    MachineSettings => "Settings of this machine",
    ProjectSettings => "Project settings",
    Shortcuts => "Shortcuts",
    NotCreated => "not created yet",
    CurrentTheme => "in use",

    FindHint => "Find",
    ReplaceHint => "Replace with",
    ProjectHint => "Search in all files",
    CaseSymbol => "Aa",
    CaseLabel => "Match capitals",
    WordSymbol => "W",
    WordLabel => "Whole words",
    RegexSymbol => ".*",
    RegexLabel => "Regular expression",
    PreviousSymbol => "↑",
    NextSymbol => "↓",
    ReplaceOne => "Replace",
    ReplaceAll => "Replace all",
    MatchOf => "{} of {}",
    Matches => "{} matches",
    OneMatch => "1 match",
    ManyMatches => "more than {} matches",
    NoMatches => "No matches",
    BadPattern => "This pattern is not valid",
    Replaced => "Replaced {} matches",
    TooManyMatches => "Too many matches to replace at once",
    TextChanged => "The text changed meanwhile; try again",
    Searching => "Searching; {} matches so far",
    FoundIn => "{} matches in {} files",
    FoundMany => "The first {} matches, in {} files",
    SomeUnread => "{}; {} files could not be read",

    TerminalLabel => "Terminal",
    TerminalNew => "+",
    TerminalStarting => "Starting",
    TerminalBell => "rang the bell",
    TerminalExit => "{} (ended: {})",
    TerminalSignal => "signal {}",
    TerminalUnknown => "status unknown",
    TerminalEnded => "The program has ended; press Enter to close its tab",
    TerminalBack => "{} lines back",
    TerminalNoFolder => "The folder {} does not exist",
    TerminalNotStarted => "The terminal could not be started: {}",
    TerminalBusy => "The program is not reading its input",
    TerminalClipboard => "A program was not allowed to change the clipboard (terminal.clipboard_write)",

    ReportTitle => "Startup report",
    ReportDrawn => "First drawing after {}.",
    ReportSlowStep => "Slowest step: {}, {}.",
    ReportSteps => "Steps, from the start of the program",
    ReportStep => "started",
    ReportTook => "took",
    ReportBeside => "at the same time as others",
    ReportFiles => "Configuration files",
    ReportNoFiles => "none",
    ReportSlowest => "Slowest file: {}, {}.",
    ReportCached => "from the cache",
    ReportRead => "read again",
    ReportAbsent => "does not exist",
    ReportNotDrawn => "Nothing was drawn yet.",
    StepSettings => "Settings",
    StepKeymap => "Shortcuts",
    StepTheme => "Theme",
    StepFonts => "Fonts",
    StepDisplay => "Connection to the display",
    StepRecovery => "Recovery folder",
    StepWindow => "Window",
    StepConnect => "Editor",
    StepFiles => "Files and workspace",
    StepDraw => "First drawing",

    ProblemUnreadable => "cannot be read: {}",
    ProblemSyntax => "not valid TOML: {}",
    ProblemUnknownSetting => "there is no setting with this name",
    ProblemWrongType => "expected {}",
    ProblemOutOfRange => "must be {}",
    ProblemBadChoice => "must be one of {}",
    ProblemNotAllowedHere => "cannot be set in the {} settings",
    ProblemNeedsTrust => "ignored until this project is trusted",
    ProblemBadKeys => "not a key sequence: {}",
    ProblemBadWhen => "not a condition: {}",
    ProblemMissingField => "{} is missing",
    ProblemUnknownField => "there is no field with this name",
    ProblemBadColor => "expected a colour such as #1a2b3c, got {}",
    ProblemUnknownColor => "there is no colour with this name",
    ProblemUnknownTheme => "there is no theme called {}",
    ProblemThemeLoop => "themes extend each other in a circle at {}",

    DoNew => "New file",
    DoOpen => "Open file",
    DoSave => "Save",
    DoSaveAs => "Save as",
    DoSaveAll => "Save all",
    DoClose => "Close file",
    DoReopen => "Reopen closed file",
    DoNextTab => "Next file",
    DoPreviousTab => "Previous file",
    DoQuit => "Quit",
    DoUndo => "Undo",
    DoRedo => "Redo",
    DoCut => "Cut",
    DoCopy => "Copy",
    DoPaste => "Paste",
    DoNewLine => "New line",
    DoIndent => "Indent",
    DoOutdent => "Outdent",
    DoBackspace => "Delete left",
    DoDelete => "Delete right",
    DoDeleteWordLeft => "Delete word left",
    DoDeleteWordRight => "Delete word right",
    DoSelectAll => "Select all",
    DoSelectLine => "Select line",
    DoSelectNextMatch => "Select next occurrence",
    DoSelectSingle => "Keep one cursor",
    DoAddAbove => "Add cursor above",
    DoAddBelow => "Add cursor below",
    DoLeft => "Cursor left",
    DoRight => "Cursor right",
    DoUp => "Cursor up",
    DoDown => "Cursor down",
    DoWordLeft => "Cursor to previous word",
    DoWordRight => "Cursor to next word",
    DoLineStart => "Cursor to start of line",
    DoLineEnd => "Cursor to end of line",
    DoPageUp => "Cursor page up",
    DoPageDown => "Cursor page down",
    DoStart => "Cursor to start of file",
    DoEnd => "Cursor to end of file",
    DoSelectLeft => "Select left",
    DoSelectRight => "Select right",
    DoSelectUp => "Select up",
    DoSelectDown => "Select down",
    DoSelectWordLeft => "Select to previous word",
    DoSelectWordRight => "Select to next word",
    DoSelectLineStart => "Select to start of line",
    DoSelectLineEnd => "Select to end of line",
    DoSelectPageUp => "Select page up",
    DoSelectPageDown => "Select page down",
    DoSelectStart => "Select to start of file",
    DoSelectEnd => "Select to end of file",
    DoFind => "Find in file",
    DoReplace => "Replace in file",
    DoFindNext => "Next match",
    DoFindPrevious => "Previous match",
    DoReplaceOne => "Replace this match",
    DoReplaceAll => "Replace all matches",
    DoCase => "Search: match capitals",
    DoWord => "Search: whole words",
    DoRegex => "Search: regular expression",
    DoFindInProject => "Search in all files",
    DoCloseSearch => "Close search",
    DoCommands => "Show all commands",
    DoFiles => "Open a file by name",
    DoGoToLine => "Go to line",
    DoListUp => "List: previous",
    DoListDown => "List: next",
    DoListPageUp => "List: page up",
    DoListPageDown => "List: page down",
    DoListAccept => "List: accept",
    DoListClose => "List: close",
    DoAnswer => "Go to the open question",
    DoCloseQuestion => "Close the question",
    DoSplit => "Split to the right",
    DoSplitDown => "Split down",
    DoClosePane => "Close split",
    DoNextPane => "Next split",
    DoPreviousPane => "Previous split",
    DoMotion => "Turn animations on or off",
    DoZoomIn => "Larger text",
    DoZoomOut => "Smaller text",
    DoZoomReset => "Normal text size",
    DoTerminal => "Show or hide the terminal",
    DoEditor => "Go to the editor",
    DoHideTerminal => "Hide the terminal",
    DoNewTerminal => "New terminal",
    DoCloseTerminal => "Close terminal",
    DoNextTerminal => "Next terminal",
    DoPreviousTerminal => "Previous terminal",
    DoTerminalPageUp => "Terminal: page up",
    DoTerminalPageDown => "Terminal: page down",
    DoTerminalTop => "Terminal: to the first line",
    DoTerminalBottom => "Terminal: to the last line",
    DoSettings => "Open user settings",
    DoConfigFiles => "Open a settings file",
    DoProblems => "Show problems in the settings",
    DoKeys => "Open shortcuts",
    DoTheme => "Choose a theme",
    DoTrust => "Trust this project",
    DoUntrust => "Stop trusting this project",
    DoReport => "Startup report",
    DoAbout => "About",
}
/// Puts `values` in place of each `{}`.
pub fn fill(key: Key, values: &[&str]) -> String {
    let mut parts = text(key).split("{}");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for (n, part) in parts.enumerate() {
        out.push_str(values.get(n).unwrap_or(&""));
        out.push_str(part);
    }
    out
}

/// What went wrong, for the status line.
pub fn error(what: &str, e: &Error) -> String {
    let reason = match e {
        // The system's own words, already in the user's language.
        Error::Io(e) => return fill(Key::Failed, &[what, &e.to_string()]),
        Error::BadRange => Key::BadRange,
        Error::NotAFile => Key::NotAFile,
        Error::UnsupportedEncoding => Key::Encoding,
        Error::ChangedOnDisk => Key::ChangedOnDisk,
        Error::AlreadyExists => Key::AlreadyExists,
        Error::SourceChanged => Key::SourceChanged,
        Error::SaveInProgress => Key::SaveInProgress,
        Error::NoPath => Key::NoPath,
        Error::RecoveryBaseChanged => Key::RecoveryBaseChanged,
        Error::BadJournal => Key::BadJournal,
    };
    fill(Key::Failed, &[what, text(reason)])
}

fn kind(kind: ProblemKind) -> Key {
    match kind {
        ProblemKind::Unreadable => Key::ProblemUnreadable,
        ProblemKind::Syntax => Key::ProblemSyntax,
        ProblemKind::UnknownSetting => Key::ProblemUnknownSetting,
        ProblemKind::WrongType => Key::ProblemWrongType,
        ProblemKind::OutOfRange => Key::ProblemOutOfRange,
        ProblemKind::BadChoice => Key::ProblemBadChoice,
        ProblemKind::NotAllowedHere => Key::ProblemNotAllowedHere,
        ProblemKind::NeedsTrust => Key::ProblemNeedsTrust,
        ProblemKind::BadKeys => Key::ProblemBadKeys,
        ProblemKind::BadWhen => Key::ProblemBadWhen,
        ProblemKind::MissingField => Key::ProblemMissingField,
        ProblemKind::UnknownField => Key::ProblemUnknownField,
        ProblemKind::BadColor => Key::ProblemBadColor,
        ProblemKind::UnknownColor => Key::ProblemUnknownColor,
        ProblemKind::UnknownTheme => Key::ProblemUnknownTheme,
        ProblemKind::ThemeLoop => Key::ProblemThemeLoop,
    }
}

/// A problem in a configuration file, on one line.
pub fn problem(p: &Problem) -> String {
    // Syntax errors come with a drawing of the place below the first line.
    let mut out = fill(kind(p.kind), &[p.detail.lines().next().unwrap_or_default()]);
    if let Some(name) = &p.suggestion {
        out = fill(Key::ProblemHint, &[&out, name]);
    }
    if !p.name.is_empty() {
        out = fill(Key::ProblemNamed, &[&p.name, &out]);
    }
    let Some(file) = p.file.file_name().map(|f| f.to_string_lossy()) else { return out };
    match p.line {
        0 => fill(Key::ProblemFile, &[&file, &out]),
        line => fill(Key::ProblemPlace, &[&file, &line.to_string(), &out]),
    }
}

pub fn about() -> String {
    fill(Key::AboutText, &[NAME, env!("CARGO_PKG_VERSION")])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_fill_the_gaps() {
        assert_eq!(fill(Key::Position, &["3", "14"]), "Line 3, column 14");
        assert_eq!(fill(Key::Ready, &["unused"]), "Ready");
        // A value that looks like a gap is left alone.
        assert_eq!(error("{}.txt", &Error::NotAFile), "{}.txt: this is not a regular file");
    }
}
