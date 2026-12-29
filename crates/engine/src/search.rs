//! Searching and replacing in the files of the project.

use crate::{Code, Engine, Error, Filter, Name, Part, Result, Sink, diff, edit, guard};
use editor_search::{Batch, Cancel, Options, Pattern, Query, Skip, search_files};
use editor_text::{Document, Edit, EditKind, SaveOptions};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    ops::ControlFlow,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

const SEARCH_LIMIT: usize = 500;
const SEARCH_MAX: usize = 100_000;
const REPLACE_LIMIT: usize = 10_000;
/// Withheld files and unreadable ones named; the rest are only counted.
const NAMED: usize = 100;

#[derive(Deserialize, Serialize, Debug, Default, Clone)]
#[serde(default)]
pub struct Matching {
    pub pattern: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

impl Matching {
    fn compile(&self) -> Result<Pattern> {
        let Matching { ref pattern, regex, case_sensitive, whole_word } = *self;
        Ok(Pattern::new(&Query { pattern: pattern.clone(), regex, case_sensitive, whole_word })?)
    }
}

/// ```json
/// {"pattern":"todo","regex":false,"folder":"src","limit":100}
/// ```
#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(default)]
pub struct SearchRequest {
    #[serde(flatten)]
    pub matching: Matching,
    #[serde(flatten)]
    pub filter: Filter,
    /// Matches at most.
    pub limit: Option<usize>,
}

/// Lines and columns count from 1, columns in bytes; `offset` counts from 0 after
/// any byte order mark.
/// ```json
/// {"path":"src/a.rs","lines":[{"line":3,"column":5,"offset":20,"preview":"    todo!()",
///   "ranges":[[4,8]],"clipped_start":false,"clipped_end":false,"lossy":false}]}
/// ```
#[derive(Serialize, Debug)]
pub struct FileHits {
    pub path: Name,
    pub lines: Vec<LineHit>,
}

#[derive(Serialize, Debug)]
pub struct LineHit {
    pub line: usize,
    pub column: usize,
    pub offset: usize,
    pub preview: String,
    /// Bytes of `preview` that matched.
    pub ranges: Vec<[usize; 2]>,
    pub clipped_start: bool,
    pub clipped_end: bool,
    /// The preview shows bytes that are not UTF-8 as replacement characters; read
    /// the file from `offset` for the exact bytes.
    pub lossy: bool,
}

/// Secret files that were not searched, whether or not they would have matched.
#[derive(Serialize, Debug, Default)]
pub struct Withheld {
    pub count: usize,
    pub paths: Vec<Name>,
}

/// ```json
/// {"matches":[],"count":0,"capped":false,"problems":[],"withheld":{"count":1,"paths":["a.pem"]}}
/// ```
#[derive(Serialize, Debug, Default)]
pub struct SearchResponse {
    pub matches: Vec<FileHits>,
    pub count: usize,
    /// Stopped at the limit.
    pub capped: bool,
    pub problems: Vec<FileProblem>,
    pub withheld: Withheld,
}

#[derive(Serialize, Debug)]
pub struct FileProblem {
    pub path: Name,
    pub kind: String,
}

/// ```json
/// {"pattern":"colour","replacement":"color","write":false}
/// ```
#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(default)]
pub struct ReplaceRequest {
    #[serde(flatten)]
    pub matching: Matching,
    /// In a regex search `$1`, `${name}` and `$$` work.
    pub replacement: String,
    #[serde(flatten)]
    pub filter: Filter,
    /// More replacements than this and nothing is changed.
    pub limit: Option<usize>,
    /// Without this, only the diff is produced.
    pub write: bool,
}

/// ```json
/// {"path":"a.rs","replacements":1,"identity":"4-1a2b3c4d","identity_after":"5-9f8e7d6c",
///  "diff":"--- a/a.rs\n+++ b/a.rs\n...","diff_truncated":false,"written":false}
/// ```
#[derive(Serialize, Debug)]
pub struct FileChange {
    pub path: Name,
    pub replacements: usize,
    pub identity: String,
    pub identity_after: String,
    pub diff: crate::Data,
    pub diff_truncated: bool,
    pub written: bool,
}

/// ```json
/// {"changes":[],"files":1,"replacements":1,"written":0,"failed":[],
///  "withheld":{"count":0,"paths":[]},"problems":[]}
/// ```
#[derive(Serialize, Debug, Default)]
pub struct ReplaceResponse {
    pub changes: Vec<FileChange>,
    /// Files with replacements.
    pub files: usize,
    pub replacements: usize,
    /// Files that were saved.
    pub written: usize,
    pub failed: Vec<FileFailure>,
    pub withheld: Withheld,
    pub problems: Vec<FileProblem>,
}

#[derive(Serialize, Debug)]
pub struct FileFailure {
    pub path: Name,
    pub error: Error,
}

struct Walked {
    withheld: Withheld,
    problems: Vec<FileProblem>,
    count: usize,
    capped: bool,
}

impl Engine {
    /// Runs a search that never opens a secret file, and notes those it left out.
    fn search_walk(
        &self,
        pattern: &Pattern,
        filter: &Filter,
        limit: usize,
        cancel: &Cancel,
        mut on: impl FnMut(PathBuf, Vec<editor_search::LineMatch>) -> ControlFlow<()>,
    ) -> Result<Walked> {
        let (place, mut options) = self.walk(filter)?;
        options.limit = limit;
        let seen = Arc::new(Mutex::new((0, BTreeSet::new())));
        if !self.config.allow_secrets {
            let (seen, folder, full) = (seen.clone(), place.relative.clone(), place.full.clone());
            let recovery = self.recovery_within();
            options.skip = Some(Skip(Arc::new(move |path| {
                let relative = folder.join(path);
                let secret = recovery.as_ref().is_some_and(|r| relative.starts_with(r))
                    || guard::secret_file(&full.join(path), &relative);
                if secret {
                    let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
                    seen.0 += 1;
                    seen.1.insert(relative);
                    if seen.1.len() > NAMED {
                        seen.1.pop_last();
                    }
                }
                secret
            })));
        }
        let mut problems = Vec::new();
        let options: Options = options;
        let summary = search_files(&place.full, pattern, &options, &[], cancel, |batch| match batch {
            Batch::Found(files) => {
                files.into_iter().try_for_each(|f| on(place.relative.join(f.path), f.lines))
            }
            Batch::Problem(p) => {
                let path = Name(place.relative.join(p.path));
                problems.push(FileProblem { path, kind: format!("{:?}", p.kind) });
                ControlFlow::Continue(())
            }
        })?;
        let seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
        let withheld = Withheld { count: seen.0, paths: seen.1.iter().cloned().map(Name).collect() };
        Ok(Walked { withheld, problems, count: summary.found, capped: summary.capped })
    }

    pub(crate) fn search_into(
        &self,
        request: &SearchRequest,
        cancel: &Cancel,
        on: Sink,
    ) -> Result<SearchResponse> {
        let pattern = request.matching.compile()?;
        let limit = request.limit.unwrap_or(SEARCH_LIMIT).min(SEARCH_MAX);
        let walked = self.search_walk(&pattern, &request.filter, limit, cancel, |path, lines| {
            let lines = lines
                .into_iter()
                .map(|l| LineHit {
                    line: l.line + 1,
                    column: l.column + 1,
                    offset: l.offset,
                    lossy: l.preview.contains('\u{fffd}'),
                    preview: l.preview,
                    ranges: l.ranges.into_iter().map(|r| [r.start, r.end]).collect(),
                    clipped_start: l.clipped_start,
                    clipped_end: l.clipped_end,
                })
                .collect();
            on(Part::Matches { matches: vec![FileHits { path: Name(path), lines }] })
        })?;
        Ok(SearchResponse {
            matches: Vec::new(),
            count: walked.count,
            capped: walked.capped,
            problems: walked.problems,
            withheld: walked.withheld,
        })
    }

    /// Changes files one at a time: a file that fails is reported and the others
    /// are still done, so this is not one step.
    pub(crate) fn replace_into(
        &self,
        request: &ReplaceRequest,
        cancel: &Cancel,
        on: Sink,
    ) -> Result<ReplaceResponse> {
        self.may_write(request.write)?;
        let pattern = request.matching.compile()?;
        let limit = request.limit.unwrap_or(REPLACE_LIMIT).min(SEARCH_MAX);
        let too_many = || Error::new(Code::TooLarge).with("limit", limit);
        let mut files = BTreeSet::new();
        let walked = self.search_walk(&pattern, &request.filter, limit, cancel, |path, _| {
            files.insert(path);
            ControlFlow::Continue(())
        })?;
        if walked.capped {
            return Err(too_many());
        }
        let mut reply =
            ReplaceResponse { withheld: walked.withheld, problems: walked.problems, ..Default::default() };
        let mut left = limit;
        for path in files {
            if cancel.is_cancelled() {
                // What is already saved stays saved, so say which.
                return Err(Error::new(Code::Cancelled).with("written", reply.written));
            }
            match self.replace_one(&pattern, request, &path, left, cancel) {
                Ok(None) => {}
                Ok(Some(change)) => {
                    left = left.saturating_sub(change.replacements);
                    reply.files += 1;
                    reply.replacements += change.replacements;
                    reply.written += usize::from(change.written);
                    // Nobody is listening; stop changing files.
                    if on(Part::Changes { changes: vec![change] }).is_break() {
                        return Err(Error::new(Code::Cancelled).with("written", reply.written));
                    }
                }
                Err(error) if error.code == Code::Cancelled => {
                    return Err(error.with("written", reply.written));
                }
                Err(error) => reply.failed.push(FileFailure { path: Name(path), error }),
            }
        }
        Ok(reply)
    }

    fn replace_one(
        &self,
        pattern: &Pattern,
        request: &ReplaceRequest,
        path: &std::path::Path,
        left: usize,
        cancel: &Cancel,
    ) -> Result<Option<FileChange>> {
        let place = self.existing(&Name(path.to_path_buf()))?;
        if request.write {
            self.may_change(&place)?;
        }
        let mut document = Document::open(&place.full, &self.recovery(request.write)?)?;
        let text = document.text().clone();
        let mut edits = pattern.replace_all(&text, &request.replacement, left, cancel)?;
        // Replacing something with itself changes nothing.
        let mut kept = Vec::with_capacity(edits.len());
        for e in edits.drain(..) {
            if text.bytes(e.range.clone())? != e.text.as_bytes() {
                kept.push(e);
            }
        }
        if kept.is_empty() {
            return Ok(None);
        }
        let parts: Vec<_> = kept.iter().map(|e| (e.range.clone(), e.text.as_str())).collect();
        let identity = edit::identity(&text)?;
        let after = edit::identity_after(&text, &parts)?;
        let (diff, diff_truncated) = diff::unified(&place.relative, &text, &parts, edit::MAX_DIFF)?;
        let replacements = kept.len();
        if request.write {
            let edits: Vec<Edit> = kept;
            document.edit(edits, EditKind::Step)?;
            edit::save(document, SaveOptions::default())?;
        }
        Ok(Some(FileChange {
            path: Name(place.relative),
            replacements,
            identity,
            identity_after: after,
            diff: crate::Data(diff),
            diff_truncated,
            written: request.write,
        }))
    }
}
