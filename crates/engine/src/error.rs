//! Every way a request can fail, as a stable code with its own exit code.

use serde::Serialize;
use serde_json::{Map, Value};
use std::{fmt, io};

pub type Result<T> = std::result::Result<T, Error>;

macro_rules! codes {
    ($($name:ident => $text:literal $exit:literal $english:literal;)*) => {
        /// Codes and exit codes are part of the interface: never reuse or renumber one.
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Code { $($name),* }

        impl Code {
            pub const ALL: &[Code] = &[$(Code::$name),*];

            pub fn text(self) -> &'static str {
                match self { $(Code::$name => $text),* }
            }

            pub fn exit(self) -> u8 {
                match self { $(Code::$name => $exit),* }
            }

            fn english(self) -> &'static str {
                match self { $(Code::$name => $english),* }
            }
        }
    };
}

codes! {
    Internal => "internal" 1 "something went wrong inside the engine";
    BadRequest => "bad_request" 2 "the request is not understood";
    NotFound => "not_found" 3 "there is no such file or folder";
    OutsideRoot => "outside_root" 4 "the path leads outside the root folder";
    Withheld => "withheld" 5 "the file may hold secrets and was withheld";
    WriteNotAllowed => "write_not_allowed" 6 "writing was not allowed";
    Stale => "stale" 7 "the file is not the version that was expected";
    NotAFile => "not_a_file" 8 "not a regular file";
    UnsupportedEncoding => "unsupported_encoding" 9 "UTF-16 files are not supported yet";
    NotUtf8 => "not_utf8" 10 "the text to insert is not valid UTF-8";
    TooLarge => "too_large" 11 "more than the limit allows";
    Partial => "partial" 12 "only some of the files were changed";
    Cancelled => "cancelled" 13 "the request was cancelled";
    Io => "io" 14 "the system refused a file operation";
    BadEdit => "bad_edit" 15 "an edit does not fit the text";
    BadPattern => "bad_pattern" 16 "the search pattern or file filter is not valid";
    UnknownSetting => "unknown_setting" 17 "there is no such setting";
    InvalidValue => "invalid_value" 18 "the value is not allowed for this setting";
    NotEditable => "not_editable" 19 "the settings file has errors and was not changed";
    Protected => "protected" 20 "the engine never writes there";
    Busy => "busy" 21 "too many requests are waiting";
    NotConfigured => "not_configured" 22 "the file or folder for this was not given";
    NeedsTrust => "needs_trust" 23 "only the user may change this setting";
}

#[derive(Debug)]
pub struct Error {
    pub code: Code,
    /// English; other programs should go by the code.
    pub message: String,
    pub details: Map<String, Value>,
}

impl Error {
    pub fn new(code: Code) -> Self {
        Self { code, message: code.english().into(), details: Map::new() }
    }

    pub fn with(mut self, key: &str, value: impl Serialize) -> Self {
        self.details.insert(key.into(), serde_json::to_value(value).unwrap_or(Value::Null));
        self
    }

    pub fn message(mut self, message: impl fmt::Display) -> Self {
        self.message = message.to_string();
        self
    }
}

impl Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Shape<'a> {
            code: &'a str,
            message: &'a str,
            details: &'a Map<String, Value>,
        }
        Shape { code: self.code.text(), message: &self.message, details: &self.details }.serialize(serializer)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.text(), self.message)?;
        if !self.details.is_empty() {
            write!(f, " {}", Value::Object(self.details.clone()))?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        let code = if e.kind() == io::ErrorKind::NotFound { Code::NotFound } else { Code::Io };
        Error::new(code).message(e)
    }
}

impl From<editor_text::Error> for Error {
    fn from(e: editor_text::Error) -> Self {
        use editor_text::Error as T;
        let code = match e {
            T::Io(e) => return e.into(),
            T::NotAFile => Code::NotAFile,
            T::UnsupportedEncoding => Code::UnsupportedEncoding,
            T::ChangedOnDisk | T::SourceChanged => Code::Stale,
            T::BadRange => Code::BadEdit,
            _ => Code::Internal,
        };
        Error::new(code).message(e)
    }
}

impl From<editor_search::Error> for Error {
    fn from(e: editor_search::Error) -> Self {
        use editor_search::Error as S;
        let code = match e {
            S::Io(e) => return e.into(),
            S::Text(e) => return e.into(),
            S::Cancelled => Code::Cancelled,
            S::Pattern(_) | S::Glob(_) => Code::BadPattern,
            S::NotUtf8 => Code::NotUtf8,
            S::TooMany => Code::TooLarge,
        };
        Error::new(code).message(e)
    }
}

impl From<editor_settings::Error> for Error {
    fn from(e: editor_settings::Error) -> Self {
        use editor_settings::Error as S;
        let code = match e {
            S::Io(e) => return e.into(),
            S::UnknownSetting => Code::UnknownSetting,
            S::InvalidValue => Code::InvalidValue,
            S::NoUserFile => Code::NotConfigured,
            S::NotEditable => Code::NotEditable,
            S::ChangedOnDisk => Code::Stale,
        };
        Error::new(code).message(e)
    }
}

#[cfg(test)]
mod tests {
    use super::Code;

    #[test]
    fn codes_and_exit_codes_are_distinct() {
        let mut exits: Vec<u8> = Code::ALL.iter().map(|c| c.exit()).collect();
        let mut texts: Vec<&str> = Code::ALL.iter().map(|c| c.text()).collect();
        exits.sort_unstable();
        texts.sort_unstable();
        exits.dedup();
        texts.dedup();
        assert_eq!((exits.len(), texts.len()), (Code::ALL.len(), Code::ALL.len()));
        assert!(!exits.contains(&0));
    }
}
