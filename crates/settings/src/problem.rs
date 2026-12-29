//! Things wrong with a configuration file. They are reported, never fatal.

use crate::{
    Layer,
    cache::{Reader, Writer},
};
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
    UnknownText => "unknown_text", "there is no text with this name";
    BadGaps => "bad_gaps", "must have the same gaps as the English text: {}";
    UnknownLanguage => "unknown_language", "there is no language pack called {}";
}

/// What a problem is about, in a form that an interface can put into any language.
macro_rules! details {
    ($($name:ident => $text:literal,)*) => {
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum Detail {
            None,
            /// Words from a file, the system or the TOML reader, shown as they are.
            Text(String),
            /// The least and greatest value.
            Range(Box<str>, Box<str>),
            Layer(Layer),
            $($name,)*
        }

        impl Detail {
            /// The details that carry nothing, in the order the cache numbers them.
            const PLAIN: &[Detail] = &[Detail::None, $(Detail::$name),*];

            fn english(&self) -> Option<&'static str> {
                match self { $(Detail::$name => Some($text),)* _ => None }
            }
        }
    };
}

details! {
    Bool => "true or false",
    WholeNumber => "a whole number",
    Number => "a number",
    QuotedText => "text in quotes",
    TextList => "a list of texts",
    Table => "a table",
    ThemeName => "a theme name",
    NoSuchFile => "no such file",
    NotAFile => "not a regular file",
    TooLarge => "larger than 1 MiB",
    NotUtf8 => "not UTF-8 text",
    TooDeep => "nested too deeply",
    OtherValue => "another kind of value",
}

impl From<&str> for Detail {
    fn from(text: &str) -> Self {
        if text.is_empty() { Detail::None } else { Detail::Text(text.to_owned()) }
    }
}

impl From<String> for Detail {
    fn from(text: String) -> Self {
        if text.is_empty() { Detail::None } else { Detail::Text(text) }
    }
}

impl fmt::Display for Detail {
    // English is for logs and the command line; the interface translates (D-042).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Detail::Text(text) => f.write_str(text),
            Detail::Range(least, most) => write!(f, "from {least} to {most}"),
            Detail::Layer(layer) => f.write_str(layer.name()),
            other => f.write_str(other.english().unwrap_or_default()),
        }
    }
}

impl Detail {
    pub(crate) fn write(&self, w: &mut Writer) {
        match self {
            Detail::Text(text) => {
                w.u8(0);
                w.str(text);
            }
            Detail::Range(least, most) => {
                w.u8(1);
                w.str(least);
                w.str(most);
            }
            Detail::Layer(layer) => {
                w.u8(2);
                w.u8(*layer as u8);
            }
            plain => {
                w.u8(3);
                w.u8(Detail::PLAIN.iter().position(|d| d == plain).unwrap_or(0) as u8);
            }
        }
    }

    pub(crate) fn read(r: &mut Reader) -> Option<Self> {
        Some(match r.u8()? {
            0 => Detail::Text(r.str()?),
            1 => Detail::Range(r.str()?.into(), r.str()?.into()),
            2 => Detail::Layer(*Layer::ALL.get(r.u8()? as usize)?),
            3 => Detail::PLAIN.get(r.u8()? as usize)?.clone(),
            _ => return None,
        })
    }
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
    pub detail: Detail,
    /// The nearest existing name, for misspellings.
    pub suggestion: Option<String>,
}

impl Problem {
    pub(crate) fn new(
        line: u32,
        name: impl Into<String>,
        kind: ProblemKind,
        detail: impl Into<Detail>,
    ) -> Self {
        let (file, name, detail) = (PathBuf::new(), name.into(), detail.into());
        Self { file, line, name, kind, detail, suggestion: None }
    }

    // The file is not stored: whoever loads the cache knows which file it asked for.
    pub(crate) fn write(&self, w: &mut Writer) {
        w.u32(self.line);
        w.str(&self.name);
        w.u8(self.kind as u8);
        self.detail.write(w);
        w.opt_str(self.suggestion.as_deref());
    }

    pub(crate) fn read(r: &mut Reader) -> Option<Self> {
        let (line, name) = (r.u32()?, r.str()?);
        let kind = *ProblemKind::ALL.get(r.u8()? as usize)?;
        let detail = Detail::read(r)?;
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
        write!(f, " {}", self.kind.english().replace("{}", &self.detail.to_string()))?;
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
