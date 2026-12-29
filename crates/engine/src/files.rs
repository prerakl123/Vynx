//! Reading a file, and listing and finding files by name.

use crate::{Code, Data, Engine, Error, Name, Part, Result, Sink, guard};
use editor_search::{Batch, Cancel, Finder, Options, list_files};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Read as _,
    ops::ControlFlow,
    path::PathBuf,
};

/// Content in one response, so that no message is large. Read on from `next`.
pub const MAX_READ: usize = 256 * 1024;
const LIST_LIMIT: usize = 5_000;
const LIST_MAX: usize = 200_000;
const FIND_LIMIT: usize = 50;
const FIND_MAX: usize = 1_000;

/// Which part to read. Lines count from 1; bytes count from 0, after any byte
/// order mark. Ends are included for lines and excluded for bytes.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Range {
    Lines { from: u64, to: Option<u64> },
    Bytes { from: u64, to: Option<u64> },
}

#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct ReadRequest {
    pub path: Name,
    #[serde(default)]
    pub range: Option<Range>,
    /// At most [`MAX_READ`].
    #[serde(default)]
    pub max_bytes: Option<usize>,
}

/// ```json
/// {"path":"src/a.rs","identity":"12-5c2f8a01","size":12,"bom":false,"utf8":true,
///  "binary":false,"line_ending":"lf","line_count":2,"start":0,"end":12,
///  "first_line":1,"content":"one\ntwo\nsix\n","next":null}
/// ```
#[derive(Serialize, Debug, Default)]
pub struct ReadResponse {
    pub path: Name,
    /// Names this content; give it to an edit.
    pub identity: String,
    /// Bytes on disk, including a byte order mark.
    pub size: u64,
    pub bom: bool,
    /// The whole file is valid UTF-8.
    pub utf8: bool,
    pub binary: bool,
    /// `lf`, `crlf`, `mixed` or `none`.
    pub line_ending: &'static str,
    /// A last line without an ending counts.
    pub line_count: u64,
    /// Where `content` starts and ends, in bytes after any byte order mark.
    pub start: u64,
    pub end: u64,
    /// The line that `start` is on, or `None` when nothing was in the range.
    pub first_line: Option<u64>,
    pub content: Data,
    /// The output was cut: ask again from this byte.
    pub next: Option<u64>,
}

/// Length and checksum of a file's content, which is what an edit expects.
#[derive(Default, Clone)]
pub(crate) struct Identity {
    len: u64,
    hash: crc32fast::Hasher,
}

impl Identity {
    pub fn add(&mut self, bytes: &[u8]) {
        self.len += bytes.len() as u64;
        self.hash.update(bytes);
    }

    pub fn name(self) -> String {
        format!("{}-{:08x}", self.len, self.hash.finalize())
    }
}

/// Facts about a whole file, gathered one part at a time.
#[derive(Default)]
struct Scan {
    identity: Identity,
    /// Of the next byte.
    position: u64,
    newlines: u64,
    crlf: u64,
    last: u8,
    /// The start of a character that the last part cut off.
    partial: Vec<u8>,
    not_utf8: bool,
    start: Option<(u64, u64)>,
    out: Vec<u8>,
    cut: bool,
}

impl Scan {
    fn add(&mut self, bytes: &[u8], range: Range, max: usize) {
        self.identity.add(bytes);
        self.check_utf8(bytes);
        let mut at = 0;
        while at < bytes.len() {
            // One line, or what there is of it.
            let end = memchr::memchr(b'\n', &bytes[at..]).map_or(bytes.len(), |i| at + i + 1);
            let part = &bytes[at..end];
            let line = self.newlines + 1;
            let position = self.position;
            let wanted = match range {
                Range::Lines { from, to } => {
                    (line >= from && to.is_none_or(|to| line <= to)).then_some((0, part.len()))
                }
                Range::Bytes { from, to } => {
                    let clip = |p: u64| p.saturating_sub(position).min(part.len() as u64) as usize;
                    let (a, b) = (clip(from), to.map_or(part.len(), clip));
                    (a < b).then_some((a, b))
                }
            };
            if let Some((a, b)) = wanted {
                self.start.get_or_insert((position + a as u64, line));
                let room = max - self.out.len();
                self.out.extend_from_slice(&part[a..b.min(a + room)]);
                self.cut |= b - a > room;
            }
            if part.ends_with(b"\n") {
                self.newlines += 1;
                let before = if part.len() > 1 { part[part.len() - 2] } else { self.last };
                self.crlf += u64::from(before == b'\r');
            }
            self.last = part[part.len() - 1];
            self.position += part.len() as u64;
            at = end;
        }
    }

    fn check_utf8(&mut self, bytes: &[u8]) {
        if self.not_utf8 {
            return;
        }
        let mut bytes = bytes;
        // Finish a character that began in the last part, one byte at a time.
        while !self.partial.is_empty() {
            let Some((&first, rest)) = bytes.split_first() else { return };
            self.partial.push(first);
            bytes = rest;
            match std::str::from_utf8(&self.partial) {
                Ok(_) => self.partial.clear(),
                Err(e) if e.error_len().is_none() => {}
                Err(_) => {
                    self.not_utf8 = true;
                    return;
                }
            }
        }
        if let Err(e) = std::str::from_utf8(bytes) {
            match e.error_len() {
                None => self.partial = bytes[e.valid_up_to()..].to_vec(),
                Some(_) => self.not_utf8 = true,
            }
        }
    }
}

impl Engine {
    pub fn read(&self, request: &ReadRequest, cancel: &Cancel) -> Result<ReadResponse> {
        let place = self.existing(&request.path)?;
        // Checked before opening, because opening a pipe can wait forever.
        let meta = fs::metadata(&place.full)?;
        if !meta.is_file() {
            return Err(Error::new(Code::NotAFile));
        }
        let withheld = || Error::new(Code::Withheld).with("path", Name(place.relative.clone()));
        let hide = !self.config.allow_secrets;
        if hide && self.is_secret(&place.full, &place.relative) {
            return Err(withheld());
        }
        let range = request.range.unwrap_or(Range::Bytes { from: 0, to: None });
        if matches!(range, Range::Lines { from: 0, .. }) {
            return Err(Error::new(Code::BadRequest).message("lines are counted from 1"));
        }
        // Room for any one character, so that reading on always gets somewhere.
        let max = request.max_bytes.unwrap_or(MAX_READ).clamp(4, MAX_READ);

        let mut file = File::open(&place.full)?;
        let mut scan = Scan::default();
        let (mut bom, mut binary) = (false, false);
        let mut buffer = Vec::with_capacity(64 * 1024);
        let mut first = true;
        loop {
            if cancel.is_cancelled() {
                return Err(Error::new(Code::Cancelled));
            }
            buffer.clear();
            (&mut file).take(64 * 1024).read_to_end(&mut buffer)?;
            if buffer.is_empty() {
                break;
            }
            let mut bytes = &buffer[..];
            if std::mem::take(&mut first) {
                if bytes.starts_with(b"\xFF\xFE") || bytes.starts_with(b"\xFE\xFF") {
                    return Err(Error::new(Code::UnsupportedEncoding));
                }
                if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
                    (bom, bytes) = (true, rest);
                }
                if hide && guard::secret_start(bytes) {
                    return Err(withheld());
                }
                binary = memchr::memchr(0, &bytes[..bytes.len().min(8 * 1024)]).is_some();
            }
            scan.add(bytes, range, max);
        }

        let utf8 = !scan.not_utf8 && scan.partial.is_empty();
        // Cut between characters, so that text stays text.
        if scan.cut
            && let Err(e) = std::str::from_utf8(&scan.out)
            && e.error_len().is_none()
            && e.valid_up_to() > 0
        {
            scan.out.truncate(e.valid_up_to());
        }
        let size = scan.position + if bom { 3 } else { 0 };
        let (start, first_line) = scan.start.map_or((0, None), |(at, line)| (at, Some(line)));
        let end = start + scan.out.len() as u64;
        Ok(ReadResponse {
            path: Name(place.relative),
            identity: scan.identity.name(),
            size,
            bom,
            utf8,
            binary,
            line_ending: match (scan.newlines, scan.crlf) {
                (0, _) => "none",
                (_, 0) => "lf",
                (all, crlf) if all == crlf => "crlf",
                _ => "mixed",
            },
            line_count: scan.newlines + u64::from(scan.position > 0 && scan.last != b'\n'),
            start,
            end,
            first_line,
            next: scan.cut.then_some(end),
            content: Data(scan.out),
        })
    }
}

/// Which files of a folder to look at.
#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Filter {
    /// The root if not given.
    pub folder: Name,
    /// Include hidden files.
    pub hidden: bool,
    /// Include what ignore files leave out.
    pub ignored: bool,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

/// ```json
/// {"folder":"","hidden":true,"ignored":false,"include":["*.rs"],"limit":100}
/// ```
#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(default)]
pub struct ListRequest {
    #[serde(flatten)]
    pub filter: Filter,
    pub limit: Option<usize>,
}

/// Paths are relative to the root and, when not streamed, in order.
/// ```json
/// {"files":["a.rs","src/b.rs"],"count":2,"capped":false,"problems":0}
/// ```
#[derive(Serialize, Debug, Default)]
pub struct ListResponse {
    pub files: Vec<Name>,
    pub count: usize,
    /// There are more files than the limit.
    pub capped: bool,
    /// Folders that could not be read.
    pub problems: usize,
}

/// ```json
/// {"query":"edvi","folder":"","limit":10}
/// ```
#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(default)]
pub struct FindRequest {
    pub query: String,
    #[serde(flatten)]
    pub filter: Filter,
    pub limit: Option<usize>,
}

/// ```json
/// {"matches":[{"path":"src/editor_view.rs","score":84}],"searched":120,"capped":false}
/// ```
#[derive(Serialize, Debug, Default)]
pub struct FindResponse {
    /// Best first.
    pub matches: Vec<Found>,
    /// How many files were ranked.
    pub searched: usize,
    /// The folder has more files than can be ranked.
    pub capped: bool,
}

#[derive(Serialize, Debug)]
pub struct Found {
    pub path: Name,
    pub score: i32,
}

impl Engine {
    /// The folder of a request, and the options that keep a walk inside it.
    pub(crate) fn walk(&self, filter: &Filter) -> Result<(crate::guard::Place, Options)> {
        let place = self.existing(&filter.folder)?;
        if !fs::metadata(&place.full)?.is_dir() {
            return Err(Error::new(Code::BadRequest).message("not a folder"));
        }
        // Links are not followed, so a walk cannot leave the root.
        let options = Options {
            hidden: filter.hidden,
            ignored: filter.ignored,
            include: filter.include.clone(),
            exclude: filter.exclude.clone(),
            follow_links: false,
            ..Options::default()
        };
        Ok((place, options))
    }

    pub(crate) fn list_into(&self, request: &ListRequest, cancel: &Cancel, on: Sink) -> Result<ListResponse> {
        let (place, mut options) = self.walk(&request.filter)?;
        options.limit = request.limit.unwrap_or(LIST_LIMIT).min(LIST_MAX);
        // One thread gives name order.
        options.threads = 1;
        let summary = list_files(&place.full, &options, cancel, |batch| match batch {
            Batch::Found(paths) => {
                let paths = paths.into_iter().map(|p| Name(place.relative.join(p))).collect();
                on(Part::Files { files: paths })
            }
            Batch::Problem(_) => ControlFlow::Continue(()),
        })?;
        Ok(ListResponse {
            files: Vec::new(),
            count: summary.found,
            capped: summary.capped,
            problems: summary.problems,
        })
    }

    pub fn find(&self, request: &FindRequest, cancel: &Cancel) -> Result<FindResponse> {
        let (place, mut options) = self.walk(&request.filter)?;
        options.limit = LIST_MAX;
        options.threads = 1;
        let mut finder = Finder::new(2);
        let mut paths: Vec<PathBuf> = Vec::new();
        let summary = list_files(&place.full, &options, cancel, |batch| {
            if let Batch::Found(found) = batch {
                for path in found {
                    let path = place.relative.join(path);
                    finder.push(&path.to_string_lossy());
                    paths.push(path);
                }
            }
            ControlFlow::Continue(())
        })?;
        let limit = request.limit.unwrap_or(FIND_LIMIT).min(FIND_MAX);
        let matches = finder.search(&request.query, limit, cancel)?;
        Ok(FindResponse {
            matches: matches
                .into_iter()
                .map(|m| Found { path: Name(paths[m.index].clone()), score: m.score })
                .collect(),
            searched: paths.len(),
            capped: summary.capped,
        })
    }
}
