//! Paths and bytes in JSON, which holds neither as they are.
//!
//! Text that is UTF-8 is an ordinary string. Anything else is an object, so the two
//! can never be confused: `{"base64":"..."}` for bytes (file content, and paths on
//! Unix), `{"wide":[..]}` for a Windows path that is not valid Unicode.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _, ser::SerializeMap};
use std::path::{Path, PathBuf};

/// A path. In a request it is relative to the root, or absolute inside it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Name(pub PathBuf);

/// Bytes of a file, or text to put into one.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Data(pub Vec<u8>);

#[derive(Deserialize)]
#[serde(untagged)]
enum Raw {
    Text(String),
    Bytes(Bytes),
    Wide(#[cfg_attr(not(windows), expect(dead_code, reason = "only Windows has such paths"))] Wide),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bytes {
    base64: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(not(windows), expect(dead_code, reason = "only Windows has such paths"))]
struct Wide {
    wide: Vec<u16>,
}

fn object<S: Serializer>(serializer: S, key: &str, value: impl Serialize) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(1))?;
    map.serialize_entry(key, &value)?;
    map.end()
}

impl Serialize for Name {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0.to_str() {
            // One spelling on every system.
            Some(text) if cfg!(windows) => serializer.serialize_str(&text.replace('\\', "/")),
            Some(text) => serializer.serialize_str(text),
            None => raw_name(&self.0, serializer),
        }
    }
}

#[cfg(unix)]
fn raw_name<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    use std::os::unix::ffi::OsStrExt;
    object(serializer, "base64", encode(path.as_os_str().as_bytes()))
}

#[cfg(windows)]
fn raw_name<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    use std::os::windows::ffi::OsStrExt;
    object(serializer, "wide", path.as_os_str().encode_wide().collect::<Vec<u16>>())
}

impl<'de> Deserialize<'de> for Name {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let path: Option<PathBuf> = match Raw::deserialize(deserializer)? {
            Raw::Text(text) => Some(text.into()),
            #[cfg(unix)]
            Raw::Bytes(b) => decode(&b.base64)
                .map(|b| <std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(b).into()),
            #[cfg(windows)]
            Raw::Wide(w) => {
                Some(<std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&w.wide).into())
            }
            _ => None,
        };
        path.map(Name).ok_or_else(|| D::Error::custom("this path form cannot be used on this system"))
    }
}

impl Serialize for Data {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match std::str::from_utf8(&self.0) {
            Ok(text) => serializer.serialize_str(text),
            Err(_) => object(serializer, "base64", encode(&self.0)),
        }
    }
}

impl<'de> Deserialize<'de> for Data {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Raw::deserialize(deserializer)? {
            Raw::Text(text) => Some(text.into_bytes()),
            Raw::Bytes(b) => decode(&b.base64),
            Raw::Wide(_) => None,
        }
        .map(Data)
        .ok_or_else(|| D::Error::custom("expected a string or {\"base64\": ...}"))
    }
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding; too small a job for another dependency.
fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let n = part.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= part.len() { DIGITS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn decode(text: &str) -> Option<Vec<u8>> {
    let body = text.trim_end_matches('=');
    if !text.len().is_multiple_of(4) || text.len() - body.len() > 2 {
        return None;
    }
    let (mut out, mut n, mut bits) = (Vec::with_capacity(body.len() / 4 * 3 + 2), 0u32, 0);
    for c in body.bytes() {
        n = n << 6 | DIGITS.iter().position(|&d| d == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_survive_json() {
        for len in 0..70 {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + 200) as u8).collect();
            assert_eq!(decode(&encode(&bytes)).unwrap(), bytes);
            let json = serde_json::to_string(&Data(bytes.clone())).unwrap();
            assert_eq!(serde_json::from_str::<Data>(&json).unwrap().0, bytes);
        }
        assert_eq!(encode(b"ab\xff"), "YWL/");
        assert_eq!(serde_json::to_string(&Data(b"hi".to_vec())).unwrap(), "\"hi\"");
        for bad in ["a", "a===", "ab!=", "===="] {
            assert_eq!(decode(bad), None, "{bad}");
        }
        assert!(serde_json::from_str::<Data>(r#"{"base64":"YQ==","x":1}"#).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn paths_that_are_not_utf8_survive_json() {
        use std::os::unix::ffi::OsStringExt;
        let path = Name(std::ffi::OsString::from_vec(b"a/\xfe.txt".to_vec()).into());
        let json = serde_json::to_string(&path).unwrap();
        assert!(json.starts_with("{\"base64\""), "{json}");
        assert_eq!(serde_json::from_str::<Name>(&json).unwrap(), path);
    }
}
