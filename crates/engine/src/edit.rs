//! Changing one file with a list of numbered edits, only if it is still the
//! version the edits were made for.

use crate::{Code, Data, Engine, Error, Name, Result, diff, files::Identity, guard};
use editor_search::Cancel;
use editor_text::{Document, Edit, EditKind, SaveOptions, Text};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Diff bytes in one response.
pub(crate) const MAX_DIFF: usize = 64 * 1024;
const MAX_EDITS: usize = 10_000;

/// Every position refers to the content named by the request's identity, so the
/// edits of one request do not move each other. Give either `start` and `end`
/// (bytes after any byte order mark, end excluded) or `start_line` and `end_line`
/// (from 1, both replaced whole, with their endings; `end_line` one less than
/// `start_line` inserts before it). `text` goes in as it is.
/// ```json
/// {"n":1,"start_line":2,"end_line":2,"text":"two\n"}
/// ```
#[derive(Deserialize, Serialize, Debug, Default, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct NumberedEdit {
    /// Chosen by the sender; errors name the edit by it.
    pub n: u64,
    pub start: Option<usize>,
    pub end: Option<usize>,
    pub start_line: Option<usize>,
    pub end_line: Option<usize>,
    pub text: Data,
}

/// ```json
/// {"path":"src/a.rs","identity":"12-5c2f8a01","write":true,
///  "edits":[{"n":1,"start":0,"end":3,"text":"ONE"}]}
/// ```
#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct EditRequest {
    pub path: Name,
    /// From `read`; a file that has changed since is left alone.
    pub identity: String,
    pub edits: Vec<NumberedEdit>,
    /// Without this, only the diff is produced.
    #[serde(default)]
    pub write: bool,
}

/// ```json
/// {"path":"src/a.rs","identity":"12-5c2f8a01","identity_after":"12-77aa0c3e","edits":1,
///  "written":true,"diff":"--- a/src/a.rs\n...","diff_truncated":false}
/// ```
#[derive(Serialize, Debug)]
pub struct EditResponse {
    pub path: Name,
    pub identity: String,
    pub identity_after: String,
    pub edits: usize,
    pub written: bool,
    pub diff: Data,
    pub diff_truncated: bool,
}

pub(crate) fn identity(text: &Text) -> Result<String> {
    identity_after(text, &[])
}

/// The identity once `edits`, sorted and apart, are applied.
pub(crate) fn identity_after(text: &Text, edits: &[(Range<usize>, &str)]) -> Result<String> {
    let mut identity = Identity::default();
    let add = |identity: &mut Identity, range: Range<usize>| {
        text.read(range, |part| {
            identity.add(part);
            Ok::<_, editor_text::Error>(())
        })
    };
    let mut at = 0;
    for (range, inserted) in edits {
        add(&mut identity, at..range.start)?;
        identity.add(inserted.as_bytes());
        at = range.end;
    }
    add(&mut identity, at..text.len())?;
    Ok(identity.name())
}

/// Saves through the document, which refuses if another program wrote meanwhile.
pub(crate) fn save(mut document: Document, options: SaveOptions) -> Result<()> {
    let result = document.save(options);
    if result.is_err() {
        // The sender still has its edits, so no recovery is offered for them.
        document.discard();
    }
    Ok(result?)
}

/// The byte range and text of each edit, sorted, or which one does not fit.
fn ranges<'a>(text: &Text, edits: &'a [NumberedEdit]) -> Result<Vec<(Range<usize>, &'a str)>> {
    let mut out = Vec::with_capacity(edits.len());
    let mut numbers: Vec<u64> = edits.iter().map(|e| e.n).collect();
    numbers.sort_unstable();
    if let Some(twice) = numbers.windows(2).find(|w| w[0] == w[1]) {
        return Err(Error::new(Code::BadEdit).with("edit", twice[0]).message("two edits have this number"));
    }
    // Lines that have content, and the place after the last one.
    let lines = text.line_count() - usize::from(diff::line_start(text, text.line_count() - 1)? == text.len());
    for edit in edits {
        let bad = |why: &str| Error::new(Code::BadEdit).with("edit", edit.n).message(why);
        let range = match (edit.start, edit.end, edit.start_line, edit.end_line) {
            (Some(start), Some(end), None, None) => {
                if start > end || end > text.len() {
                    return Err(bad("the range is not inside the text"));
                }
                if !text.is_char_boundary(start)? || !text.is_char_boundary(end)? {
                    return Err(bad("the range cuts a character in two"));
                }
                start..end
            }
            (None, None, Some(first), Some(last)) => {
                if first == 0 || first > lines + 1 || last > lines || last + 1 < first {
                    return Err(bad("there are no such lines").with("line_count", lines));
                }
                diff::line_start(text, first - 1)?..diff::line_start(text, last)?
            }
            _ => return Err(bad("give start and end, or start_line and end_line")),
        };
        let inserted =
            std::str::from_utf8(&edit.text.0).map_err(|_| Error::new(Code::NotUtf8).with("edit", edit.n))?;
        out.push((range, inserted, edit.n));
    }
    out.sort_by_key(|(range, _, _)| (range.start, range.end));
    for pair in out.windows(2) {
        let (a, b) = (&pair[0].0, &pair[1].0);
        // Two insertions at one place have no order.
        if b.start < a.end || (b.start == a.start) {
            return Err(Error::new(Code::BadEdit)
                .with("edit", pair[1].2)
                .with("other", pair[0].2)
                .message("the edits overlap"));
        }
    }
    Ok(out.into_iter().map(|(range, text, _)| (range, text)).collect())
}

impl Engine {
    pub fn edit(&self, request: &EditRequest, cancel: &Cancel) -> Result<EditResponse> {
        self.may_write(request.write)?;
        if request.edits.len() > MAX_EDITS {
            return Err(Error::new(Code::TooLarge).with("limit", MAX_EDITS));
        }
        let place = self.existing(&request.path)?;
        if request.write {
            self.may_change(&place)?;
        }
        // Even a diff would show what a secret file holds.
        if !self.config.allow_secrets && self.is_secret(&place.full, &place.relative) {
            return Err(Error::new(Code::Withheld).with("path", Name(place.relative)));
        }
        let mut document = Document::open(&place.full, &self.recovery(request.write)?)?;
        let text = document.text().clone();
        if !self.config.allow_secrets && guard::secret_start(&text.bytes(0..text.len().min(256))?) {
            return Err(Error::new(Code::Withheld).with("path", Name(place.relative)));
        }
        let found = identity(&text)?;
        if found != request.identity {
            return Err(Error::new(Code::Stale).with("expected", &request.identity).with("found", found));
        }
        let parts = ranges(&text, &request.edits)?;
        let after = identity_after(&text, &parts)?;
        let (diff, diff_truncated) = diff::unified(&place.relative, &text, &parts, MAX_DIFF)?;
        if cancel.is_cancelled() {
            return Err(Error::new(Code::Cancelled));
        }
        if request.write && after != found {
            let edits = parts.iter().map(|(range, text)| Edit::new(range.clone(), *text)).collect();
            document.edit(edits, EditKind::Step)?;
            save(document, SaveOptions::default())?;
        }
        Ok(EditResponse {
            path: Name(place.relative),
            identity: found,
            identity_after: after,
            edits: request.edits.len(),
            written: request.write,
            diff: Data(diff),
            diff_truncated,
        })
    }
}
