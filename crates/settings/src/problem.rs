//! Things wrong with a configuration file. They are reported, never fatal.

use crate::cache::{Reader, Writer};
use std::{fmt, path::PathBuf};

macro_rules! kinds {
    ($($name:ident => $key:literal, $text:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum ProblemKind { $($name),* }

        impl ProblemKind {
            const ALL: &[ProblemKind] = &[$(ProblemKind::$name),*];

            /// Translation key for the interface (D-042).
            pub fn key(self) -> &'static str {
                match self { $(ProblemKind::$name => concat!("problem.", $key)),* }
            }

            /// English text; `{}` stands for [`Problem::detail`].
            fn english(self) -> &'static str {
                match self { $(ProblemKind::$name => $text),* }
            }
        }
    };
}

kinds! {
    Unreadable => "unreadable", "cannot read the file: {}";
    Syntax => "syntax", "not valid TOML: {}";
    UnknownSetting => "unknown_setting", "there is no setting with this name";
    WrongType => "wrong_type", "expected {}";
    OutOfRange => "out_of_range", "must be {}";
    BadChoice => "bad_choice", "must be one of {}";
    NotAllowedHere => "not_allowed_here", "cannot be set in the {} layer";
    NeedsTrust => "needs_trust", "ignored until this project is trusted";
    BadKeys => "bad_keys", "not a key sequence: {}";
    BadWhen => "bad_when", "not a `when` condition: {}";
    MissingField => "missing_field", "`{}` is missing";
    UnknownField => "unknown_field", "there is no field with this name";
    BadColor => "bad_color", "expected a colour such as #1a2b3c, got {}";
    UnknownColor => "unknown_color", "there is no colour with this name";
    UnknownTheme => "unknown_theme", "there is no theme called {}";
    ThemeLoop => "theme_loop", "themes extend each other in a circle at {}";
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Empty for built-in data.
    pub file: PathBuf,
    /// Counted from 1; 0 when the problem is not about one line.
    pub line: u32,
    /// The setting, field or colour; empty when the whole file is meant.
    pub name: String,
    pub kind: ProblemKind,
    pub detail: String,
    /// The nearest existing name, for misspellings.
    pub suggestion: Option<String>,
}

impl Problem {
    pub(crate) fn new(
        line: u32,
        name: impl Into<String>,
        kind: ProblemKind,
        detail: impl Into<String>,
    ) -> Self {
        let (file, name, detail) = (PathBuf::new(), name.into(), detail.into());
        Self { file, line, name, kind, detail, suggestion: None }
    }

    // The file is not stored: whoever loads the cache knows which file it asked for.
    pub(crate) fn write(&self, w: &mut Writer) {
        w.u32(self.line);
        w.str(&self.name);
        w.u8(self.kind as u8);
        w.str(&self.detail);
        w.opt_str(self.suggestion.as_deref());
    }

    pub(crate) fn read(r: &mut Reader) -> Option<Self> {
        let (line, name) = (r.u32()?, r.str()?);
        let kind = *ProblemKind::ALL.get(r.u8()? as usize)?;
        let detail = r.str()?;
        let suggestion = r.opt_str()?;
        Some(Self { file: PathBuf::new(), line, name, kind, detail, suggestion })
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.file.as_os_str().is_empty() {
            write!(f, "{}:", self.file.display())?;
        }
        if self.line > 0 {
            write!(f, "{}:", self.line)?;
        }
        if !self.name.is_empty() {
            write!(f, " `{}`:", self.name)?;
        }
        write!(f, " {}", self.kind.english().replace("{}", &self.detail))?;
        match &self.suggestion {
            Some(s) => write!(f, " (did you mean `{s}`?)"),
            None => Ok(()),
        }
    }
}

/// The known name closest to `wrong`, if it is close enough to be a likely typo.
pub(crate) fn nearest<'a>(wrong: &str, known: impl IntoIterator<Item = &'a str>) -> Option<String> {
    // Long names come from broken files; comparing them would only waste time.
    if wrong.len() > 80 {
        return None;
    }
    let limit = (wrong.len() / 3).clamp(1, 4);
    known
        .into_iter()
        .filter(|k| k.len().abs_diff(wrong.len()) <= limit)
        .map(|k| (distance(wrong, k), k))
        .filter(|&(d, _)| d <= limit)
        .min()
        .map(|(_, k)| k.to_owned())
}

/// Edit distance in which swapping two neighbours counts as one step.
fn distance(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut before = vec![0; b.len() + 1];
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut next = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            next[j] = (row[j] + 1).min(next[j - 1] + 1).min(row[j - 1] + same);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                next[j] = next[j].min(before[j - 2] + 1);
            }
        }
        before = std::mem::replace(&mut row, next);
    }
    row[b.len()]
}
