//! Reading TOML as a flat list of dotted names, with places for messages and edits.

use crate::{
    cache::{Content, Reader, Writer},
    problem::{Problem, ProblemKind},
};
use std::ops::Range;
use toml_edit::{Document, Item, TableLike, Value as TomlValue};

/// A value as written in a file, before it is checked against anything.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<String>),
    /// A kind of value that no setting uses, such as a date.
    Other,
}

impl Value {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_float(&self) -> Option<f64> {
        match self {
            Value::Float(v) => Some(*v),
            Value::Int(v) => Some(*v as f64),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<&[String]> {
        match self {
            Value::List(v) => Some(v),
            _ => None,
        }
    }

    pub(crate) fn to_toml(&self) -> Option<TomlValue> {
        Some(match self {
            Value::Bool(v) => (*v).into(),
            Value::Int(v) => (*v).into(),
            Value::Float(v) => (*v).into(),
            Value::Str(v) => v.as_str().into(),
            Value::List(v) => TomlValue::Array(v.iter().map(String::as_str).collect()),
            Value::Other => return None,
        })
    }

    fn from_toml(value: &TomlValue) -> Self {
        match value {
            TomlValue::Boolean(v) => Value::Bool(*v.value()),
            TomlValue::Integer(v) => Value::Int(*v.value()),
            TomlValue::Float(v) => Value::Float(*v.value()),
            TomlValue::String(v) => Value::Str(v.value().clone()),
            TomlValue::Array(a) => a
                .iter()
                .map(|v| v.as_str().map(str::to_owned))
                .collect::<Option<_>>()
                .map_or(Value::Other, Value::List),
            _ => Value::Other,
        }
    }

    pub(crate) fn write(&self, w: &mut Writer) {
        match self {
            Value::Bool(v) => {
                w.u8(0);
                w.u8(*v as u8);
            }
            Value::Int(v) => {
                w.u8(1);
                w.u64(*v as u64);
            }
            Value::Float(v) => {
                w.u8(2);
                w.u64(v.to_bits());
            }
            Value::Str(v) => {
                w.u8(3);
                w.str(v);
            }
            Value::List(v) => {
                w.u8(4);
                w.list(v, |s, w| w.str(s));
            }
            Value::Other => w.u8(5),
        }
    }

    pub(crate) fn read(r: &mut Reader) -> Option<Self> {
        Some(match r.u8()? {
            0 => Value::Bool(r.u8()? != 0),
            1 => Value::Int(r.u64()? as i64),
            2 => Value::Float(f64::from_bits(r.u64()?)),
            3 => Value::Str(r.str()?),
            4 => Value::List(r.list(Reader::str)?),
            5 => Value::Other,
            _ => return None,
        })
    }
}

/// Deeper names are meaningless here, and walking them could exhaust the stack.
const MAX_DEPTH: usize = 16;

pub(crate) struct Leaf {
    /// The names from the top, unjoined.
    pub path: Vec<String>,
    pub value: Value,
    pub line: u32,
    /// Bytes of the key and of the value, for edits.
    pub key: Range<usize>,
    pub span: Range<usize>,
}

pub(crate) struct Lines(Vec<usize>);

impl Lines {
    pub fn new(text: &str) -> Self {
        Self(text.bytes().enumerate().filter(|&(_, b)| b == b'\n').map(|(i, _)| i).collect())
    }
    pub fn at(&self, offset: usize) -> u32 {
        self.0.partition_point(|&n| n < offset) as u32 + 1
    }
}

/// Refuses deep nesting before the parser builds it: walking and freeing what it
/// builds uses the stack. No real settings file comes near the limit.
fn check_depth(text: &str, lines: &Lines) -> Result<(), Problem> {
    let b = text.as_bytes();
    let (mut i, mut brackets, mut dots) = (0, 0usize, 0);
    while i < b.len() {
        match b[i] {
            b'#' => {
                i += b[i..].iter().position(|&c| c == b'\n').unwrap_or(b.len() - i);
                continue;
            }
            // Text is skipped, whatever it holds.
            quote @ (b'"' | b'\'') => {
                let long = b[i..].starts_with(&[quote; 3]);
                i += if long { 3 } else { 1 };
                while i < b.len() && !(b[i] == quote && (!long || b[i..].starts_with(&[quote; 3]))) {
                    if b[i] == b'\n' && !long {
                        break;
                    }
                    i += if b[i] == b'\\' && quote == b'"' { 2 } else { 1 };
                }
                i += if long { 2 } else { 0 };
            }
            b'[' | b'{' => (brackets, dots) = (brackets + 1, 0),
            b']' | b'}' => (brackets, dots) = (brackets.saturating_sub(1), 0),
            b'=' | b',' | b'\n' => dots = 0,
            b'.' => dots += 1,
            _ => {}
        }
        if brackets > MAX_DEPTH || dots > MAX_DEPTH {
            return Err(Problem::new(lines.at(i), "", ProblemKind::Syntax, "nested too deeply"));
        }
        i += 1;
    }
    Ok(())
}

pub(crate) fn document(text: &str) -> Result<Document<&str>, Problem> {
    let lines = Lines::new(text);
    check_depth(text, &lines)?;
    Document::parse(text).map_err(|e| {
        let line = e.span().map_or(0, |s| lines.at(s.start));
        Problem::new(line, "", ProblemKind::Syntax, e.message())
    })
}

/// Every value in `text`, in file order.
pub(crate) fn leaves(text: &str) -> Result<Vec<Leaf>, Problem> {
    let doc = document(text)?;
    let mut out = Vec::new();
    walk(doc.as_table(), &mut Vec::new(), &Lines::new(text), &mut out)?;
    out.sort_by_key(|l| l.span.start);
    Ok(out)
}

fn walk(
    table: &dyn TableLike,
    path: &mut Vec<String>,
    lines: &Lines,
    out: &mut Vec<Leaf>,
) -> Result<(), Problem> {
    for (name, item) in table.iter() {
        let key = table.key(name).and_then(toml_edit::Key::span).unwrap_or_default();
        path.push(name.to_owned());
        if path.len() > MAX_DEPTH {
            let line = lines.at(key.start);
            return Err(Problem::new(line, "", ProblemKind::Syntax, "name is nested too deeply"));
        }
        if let Some(inner) = item.as_table_like() {
            walk(inner, path, lines, out)?;
        } else {
            let (value, span) = match item {
                Item::Value(v) => (Value::from_toml(v), v.span()),
                other => (Value::Other, other.span()),
            };
            let span = span.unwrap_or_else(|| key.clone());
            let at = if key.is_empty() { span.start } else { key.start };
            out.push(Leaf { path: path.clone(), value, line: lines.at(at), key: key.clone(), span });
        }
        path.pop();
    }
    Ok(())
}

/// Text of a source file, without a byte order mark. `Ok(None)` if there is no file.
pub(crate) fn text_of(content: &Content) -> Result<Option<&str>, Problem> {
    match content {
        Content::Absent => Ok(None),
        Content::Failed(e) => Err(Problem::new(0, "", ProblemKind::Unreadable, e.as_str())),
        Content::Text(data) => match std::str::from_utf8(data) {
            Ok(text) => Ok(Some(text.strip_prefix('\u{feff}').unwrap_or(text))),
            Err(_) => Err(Problem::new(0, "", ProblemKind::Unreadable, "not UTF-8 text")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_nesting_is_limited() {
        let dots = ".".repeat(100);
        for fine in [
            format!(
                "# {dots} [[[[[[[[[[[[[[[[[[[[\na = \"{dots}\"\nb = '''\n{dots}\n{{{{'''\nc = \"\"\"\\\"{dots}\"\"\"\n"
            ),
            format!("x = [\n{}\n]\n", "1.5, ".repeat(500)),
            "a = \"\\\"\"\n[b.c.d]\ne = [[[1]]]".into(),
        ] {
            assert!(leaves(&fine).is_ok(), "{fine}");
        }
        for deep in [format!("a = {}", "[".repeat(100_000)), format!("{}a = 1", "\"[\".".repeat(100_000))] {
            assert_eq!(leaves(&deep).err().unwrap().kind, ProblemKind::Syntax);
        }
    }
}
