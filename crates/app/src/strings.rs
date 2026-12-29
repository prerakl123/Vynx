//! Every text a person can see. Language packs replace these by key (D-042), so
//! nothing visible may be written anywhere else. `{}` marks where a value goes.

use crate::NAME;
use editor_settings::{Detail, Known, Language, Layer, Problem, ProblemKind, gaps};
use editor_text::Error;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError},
};

macro_rules! texts {
    ($($key:ident => $english:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Key { $($key),* }

        impl Key {
            /// The name in a language pack, and the English text, by number.
            const ALL: &[(Key, &str, &str)] = &[$((Key::$key, stringify!($key), $english)),*];

            fn english(self) -> &'static str {
                match self { $(Key::$key => $english),* }
            }
        }
    };
}

/// The texts whose wording depends on a number, with the English for one.
macro_rules! counted {
    ($($key:ident => $one:literal,)*) => {
        fn one(key: Key) -> Option<&'static str> {
            match key { $(Key::$key => Some($one),)* _ => None }
        }
    };
}

counted! {
    Cursors => "{} cursor",
    Matches => "{} match",
    ManyMatches => "more than {} match",
    Replaced => "Replaced {} match",
    Searching => "Searching; {} match so far",
    ListCount => "{} file",
    ListLoading => "Looking for files; {} so far",
    MoreProblems => "{} ({} more)",
    FoundMany => "The first {} match, in {}",
    SomeUnread => "{}; {} file could not be read",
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
    ListPresets => "Choose shortcuts",
    PresetVsCode => "VS Code",
    PresetJetBrains => "JetBrains",
    PresetSublime => "Sublime Text",
    PresetEmacs => "Emacs",
    PresetVim => "Vim keys without modes",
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
    ManyMatches => "more than {} matches",
    NoMatches => "No matches",
    BadPattern => "This pattern is not valid",
    Replaced => "Replaced {} matches",
    TooManyMatches => "Too many matches to replace at once",
    TextChanged => "The text changed meanwhile; try again",
    Searching => "Searching; {} matches so far",
    FoundIn => "{} in {}",
    FoundMany => "The first {} matches, in {}",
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
    StepLanguage => "Display language",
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
    ProblemUnknownText => "there is no text with this name",
    ProblemBadGaps => "must have the same gaps as the English text: {}",
    ProblemUnknownLanguage => "there is no language pack called {}",
    DetailBool => "true or false",
    DetailWholeNumber => "a whole number",
    DetailNumber => "a number",
    DetailQuotedText => "text in quotes",
    DetailTextList => "a list of texts",
    DetailTable => "a table",
    DetailThemeName => "a theme name",
    DetailNoSuchFile => "no such file",
    DetailNotAFile => "not a regular file",
    DetailTooLarge => "larger than 1 MiB",
    DetailNotUtf8 => "not UTF-8 text",
    DetailTooDeep => "nested too deeply",
    DetailOtherValue => "another kind of value",
    DetailRange => "from {} to {}",
    LayerDefault => "default",
    LayerMode => "mode",
    LayerUser => "user",
    LayerMachine => "machine",
    LayerRemote => "remote",
    LayerProject => "project",
    LayerFolder => "folder",
    LayerLanguage => "programming language",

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
    DoPreset => "Choose shortcuts from another editor",
    DoTheme => "Choose a theme",
    DoTrust => "Trust this project",
    DoUntrust => "Stop trusting this project",
    DoReport => "Startup report",
    DoAbout => "About",
}

thread_local! {
    /// The pack in use. Only the thread of the window puts words on the screen.
    static PACK: RefCell<Option<Arc<Language>>> = const { RefCell::new(None) };
}

/// Puts a language pack into use for the texts that follow; `None` is English.
pub fn install(pack: Option<Arc<Language>>) {
    PACK.set(pack);
}

/// What a language pack may replace.
pub fn known() -> Vec<Known<'static>> {
    let known = |&(key, name, english): &(Key, &'static str, &'static str)| Known {
        key: name,
        english,
        counted: one(key).is_some(),
    };
    Key::ALL.iter().map(known).collect()
}

/// Texts of packs live as long as the program, like the English ones, and each only
/// once however often a pack is read again.
fn kept(text: &str) -> &'static str {
    static KEPT: Mutex<BTreeSet<&str>> = Mutex::new(BTreeSet::new());
    let mut all = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&old) = all.get(text) {
        return old;
    }
    let new: &'static str = Box::leak(text.into());
    all.insert(new);
    new
}

pub fn text(key: Key) -> &'static str {
    let pack = PACK.with_borrow(|pack| pack.as_ref()?.text(key as usize).map(kept));
    pack.unwrap_or_else(|| key.english())
}

/// Puts `values` in place of each `{}`, or `{n}` for the `n`th one.
fn put(text: &str, values: &[&str]) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut next, mut rest) = (0, text);
    while let Some(open) = rest.find('{') {
        let (before, after) = rest.split_at(open);
        out.push_str(before);
        let gap = after[1..].find('}').map(|close| (&after[1..=close], &after[close + 2..]));
        // Anything else in braces stays as it is.
        match gap.filter(|g| gaps(&after[..g.0.len() + 2]).is_some_and(|g| g != 0)) {
            Some((number, tail)) => {
                let n = number.parse().unwrap_or_else(|_| {
                    next += 1;
                    next - 1
                });
                out.push_str(values.get(n).unwrap_or(&""));
                rest = tail;
            }
            None => {
                out.push('{');
                rest = &after[1..];
            }
        }
    }
    out + rest
}

pub fn fill(key: Key, values: &[&str]) -> String {
    put(text(key), values)
}

/// A text whose wording depends on `count`.
pub fn plural_with(key: Key, count: usize, values: &[&str]) -> String {
    let pack = PACK.with_borrow(|pack| pack.as_ref()?.counted(key as usize, count as u64).map(kept));
    let english = || one(key).filter(|_| count == 1).unwrap_or(key.english());
    put(pack.unwrap_or_else(english), values)
}

/// The same, for a text whose only value is the number.
pub fn plural(key: Key, count: usize) -> String {
    plural_with(key, count, &[&count.to_string()])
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
        ProblemKind::UnknownText => Key::ProblemUnknownText,
        ProblemKind::BadGaps => Key::ProblemBadGaps,
        ProblemKind::UnknownLanguage => Key::ProblemUnknownLanguage,
    }
}

fn detail(detail: &Detail) -> String {
    let key = match detail {
        Detail::None => return String::new(),
        // Syntax errors come with a drawing of the place below the first line.
        Detail::Text(words) => return words.lines().next().unwrap_or_default().to_owned(),
        Detail::Range(ends) => return fill(Key::DetailRange, &[&ends.0, &ends.1]),
        Detail::Layer(layer) => match layer {
            Layer::Default => Key::LayerDefault,
            Layer::Mode => Key::LayerMode,
            Layer::User => Key::LayerUser,
            Layer::Machine => Key::LayerMachine,
            Layer::Remote => Key::LayerRemote,
            Layer::Project => Key::LayerProject,
            Layer::Folder => Key::LayerFolder,
            Layer::Language => Key::LayerLanguage,
        },
        Detail::Bool => Key::DetailBool,
        Detail::WholeNumber => Key::DetailWholeNumber,
        Detail::Number => Key::DetailNumber,
        Detail::QuotedText => Key::DetailQuotedText,
        Detail::TextList => Key::DetailTextList,
        Detail::Table => Key::DetailTable,
        Detail::ThemeName => Key::DetailThemeName,
        Detail::NoSuchFile => Key::DetailNoSuchFile,
        Detail::NotAFile => Key::DetailNotAFile,
        Detail::TooLarge => Key::DetailTooLarge,
        Detail::NotUtf8 => Key::DetailNotUtf8,
        Detail::TooDeep => Key::DetailTooDeep,
        Detail::OtherValue => Key::DetailOtherValue,
    };
    text(key).into()
}

/// A problem in a configuration file, on one line.
pub fn problem(p: &Problem) -> String {
    let mut out = fill(kind(p.kind), &[&detail(&p.detail)]);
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
        assert_eq!(put("{1} of {0} {x} }{", &["a", "b"]), "b of a {x} }{");
        assert_eq!(
            (plural(Key::Matches, 1), plural(Key::Matches, 2)),
            ("1 match".into(), "2 matches".into())
        );
        // A value that looks like a gap is left alone.
        assert_eq!(error("{}.txt", &Error::NotAFile), "{}.txt: this is not a regular file");
    }
}
