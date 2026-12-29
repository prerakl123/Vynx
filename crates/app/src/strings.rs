//! Every text a person can see. Language packs will replace these by key (D-042), so
//! nothing visible may be written anywhere else. `{}` marks where a value goes.

use crate::NAME;
use editor_text::Error;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Untitled,
    Unsaved,
    CloseTab,
    CloseSymbol,
    EditorLabel,
    Ready,
    Position,
    Cursors,
    Saving,
    Saved,
    Opened,
    NoMoreMatches,
    StoppedLooking,
    TooMuchToCopy,
    MotionOn,
    MotionOff,
    CloseAgain,
    About,
    AboutText,
    SlintCredit,
    OpenPrompt,
    SavePrompt,
    PathHint,
    Accept,
    Cancel,
    RecoveryFound,
    Restore,
    Discard,
    Later,
    Restored,
    RestoredChanged,
    RecoveryBroken,
    RecoveryElsewhere,
    ConflictPrompt,
    ExistsPrompt,
    Overwrite,
    Failed,
    BadRange,
    NotAFile,
    Encoding,
    ChangedOnDisk,
    AlreadyExists,
    SourceChanged,
    SaveInProgress,
    NoPath,
    RecoveryBaseChanged,
    BadJournal,
    Usage,
}

pub fn text(key: Key) -> &'static str {
    match key {
        Key::Untitled => "Untitled",
        Key::Unsaved => "unsaved",
        Key::CloseTab => "Close {}",
        Key::CloseSymbol => "×",
        Key::EditorLabel => "Editor",
        Key::Ready => "Ready",
        Key::Position => "Line {}, column {}",
        Key::Cursors => "{} cursors",
        Key::Saving => "Saving {}",
        Key::Saved => "Saved {}",
        Key::Opened => "Opened {}",
        Key::NoMoreMatches => "No more matches",
        Key::StoppedLooking => "No match nearby; stopped looking in this large file",
        Key::TooMuchToCopy => "The selection is too large to copy",
        Key::MotionOn => "Animations on",
        Key::MotionOff => "Animations off",
        Key::CloseAgain => "{} has unsaved changes. Close it again to discard them",
        Key::About => "About",
        Key::AboutText => "{} {}",
        Key::SlintCredit => "Made with Slint (https://slint.dev)",
        Key::OpenPrompt => "Open file",
        Key::SavePrompt => "Save as",
        Key::PathHint => "Path",
        Key::Accept => "OK",
        Key::Cancel => "Cancel",
        Key::RecoveryFound => "Unsaved work was found: {}",
        Key::Restore => "Restore",
        Key::Discard => "Delete it",
        Key::Later => "Later",
        Key::Restored => "Restored unsaved work",
        Key::RestoredChanged => "Restored, but {} has changed since; saving will ask first",
        Key::RecoveryBroken => "Unsaved work is not protected right now: {}",
        Key::RecoveryElsewhere => "Unsaved work is kept in {} until the usual folder works again",
        Key::ConflictPrompt => "{} was changed by another program",
        Key::ExistsPrompt => "{} already exists",
        Key::Overwrite => "Overwrite",
        Key::Failed => "{}: {}",
        Key::BadRange => "that position does not exist in this text",
        Key::NotAFile => "this is not a regular file",
        Key::Encoding => "UTF-16 files are not supported yet",
        Key::ChangedOnDisk => "the file was changed by another program",
        Key::AlreadyExists => "the file already exists",
        Key::SourceChanged => "the open file was overwritten by another program",
        Key::SaveInProgress => "a save is already in progress",
        Key::NoPath => "there is no file name yet",
        Key::RecoveryBaseChanged => "the original file for this recovery has changed",
        Key::BadJournal => "the recovery data is damaged",
        Key::Usage => "usage: {} [--recovery-dir <folder>] [--no-motion] [--script] [file ...]",
    }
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
