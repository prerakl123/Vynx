//! Listing and searching the files of a project folder.
//!
//! `.gitignore` (also outside a Git repository), `.ignore` and `.git/info/exclude`
//! are respected, including those in folders above. The user's global Git ignore
//! file is not read. `.git` folders are never entered.
//!
//! With one thread, files come in name order. With more, the order varies.

use crate::{
    Cancel, Error, Pattern, Result,
    find::{CONTEXT, Sink, splits},
};
use editor_text::Text;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use ignore::{WalkBuilder, WalkState};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, Read},
    ops::{ControlFlow, Range},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
};

/// Matched lines, or files, sent at once.
const BATCH: usize = 64;
/// Problems reported; the rest are only counted.
const PROBLEMS: usize = 100;
/// A null byte this early marks a file as not text.
const SNIFF: usize = 8 * 1024;
/// Bytes of a line shown before a match, and at most in all.
const BEFORE: usize = 80;
const PREVIEW: usize = CONTEXT - 8;

/// Says which files to leave unread; see [`Options::skip`].
#[derive(Clone)]
pub struct Skip(pub Arc<dyn Fn(&Path) -> bool + Send + Sync>);

impl std::fmt::Debug for Skip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Skip")
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Include hidden files and folders.
    pub hidden: bool,
    /// Include what the ignore files leave out.
    pub ignored: bool,
    /// Search files that are not text. Listing never opens files, so it lists them
    /// either way.
    pub binary: bool,
    /// Follow symbolic links; otherwise they are skipped. Loops are reported.
    pub follow_links: bool,
    /// Keep only files matching one of these. A glob without `/` matches a name at
    /// any depth; one that matches a folder takes everything in it.
    pub include: Vec<String>,
    /// Leave out files and folders matching one of these.
    pub exclude: Vec<String>,
    /// Stop after this many matches, or files when listing.
    pub limit: usize,
    pub threads: usize,
    /// Files to leave unread, asked with the path relative to the project folder.
    pub skip: Option<Skip>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            hidden: false,
            ignored: false,
            binary: false,
            follow_links: false,
            include: Vec::new(),
            exclude: Vec::new(),
            limit: 200_000,
            threads: std::thread::available_parallelism().map_or(1, |n| n.get().min(4)),
            skip: None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LineMatch {
    /// From 0.
    pub line: usize,
    /// Bytes from the start of the line to the first match.
    pub column: usize,
    /// Position of the first match in the file, after any byte order mark.
    pub offset: usize,
    /// Part of the line; bytes that are not UTF-8 become replacement characters.
    pub preview: String,
    /// The matches within `preview`, cut off at its end.
    pub ranges: Vec<Range<usize>>,
    pub clipped_start: bool,
    pub clipped_end: bool,
}

/// A file may appear in more than one batch.
#[derive(Clone, Debug)]
pub struct FileMatches {
    /// Relative to the project folder.
    pub path: PathBuf,
    pub lines: Vec<LineMatch>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProblemKind {
    Io(io::ErrorKind),
    /// A symbolic link leads back to a folder that contains it.
    Loop,
    /// Such as a bad line in an ignore file.
    Other,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Problem {
    pub path: PathBuf,
    pub kind: ProblemKind,
}

pub enum Batch<T> {
    Found(Vec<T>),
    Problem(Problem),
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Summary {
    /// Matches, or files when listing.
    pub found: usize,
    /// Stopped at [`Options::limit`].
    pub capped: bool,
    pub problems: usize,
}

struct Filter {
    include: Option<GlobSet>,
    exclude: GlobSet,
    hidden: bool,
}

impl Filter {
    fn new(options: &Options) -> Result<Arc<Self>> {
        let set = |globs: &[String]| {
            let mut set = GlobSetBuilder::new();
            for glob in globs {
                let glob = glob.trim_end_matches('/');
                let anywhere = if glob.contains('/') { "" } else { "**/" };
                let glob = glob.trim_start_matches('/');
                for full in [format!("{anywhere}{glob}"), format!("{anywhere}{glob}/**")] {
                    let built = GlobBuilder::new(&full).literal_separator(true).build();
                    set.add(built.map_err(|e| Error::Glob(e.to_string()))?);
                }
            }
            set.build().map_err(|e| Error::Glob(e.to_string()))
        };
        let include = (!options.include.is_empty()).then(|| set(&options.include)).transpose()?;
        Ok(Arc::new(Self { include, exclude: set(&options.exclude)?, hidden: options.hidden }))
    }

    fn wants(&self, path: &Path) -> bool {
        self.include.as_ref().is_none_or(|set| set.is_match(path)) && !self.exclude.is_match(path)
    }

    /// The rules the walk applies, for an open document that is not on disk.
    fn wants_new(&self, path: &Path) -> bool {
        let hidden = path.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
        (self.hidden || !hidden) && self.wants(path) && !path.ancestors().any(|a| self.exclude.is_match(a))
    }
}

/// What the walking threads share.
struct Shared<'a> {
    cancel: &'a Cancel,
    /// The caller asked to stop, so nothing more is handed to it.
    broken: AtomicBool,
    found: AtomicUsize,
    capped: AtomicBool,
    limit: usize,
}

impl Shared<'_> {
    fn deaf(&self) -> bool {
        self.broken.load(Ordering::Relaxed) || self.cancel.is_cancelled()
    }

    /// No more searching is needed. Matches counted before the limit are still sent.
    fn stopped(&self) -> bool {
        self.capped.load(Ordering::Relaxed) || self.deaf()
    }

    /// Counts one result, unless that would pass the limit.
    fn take(&self) -> bool {
        let more = self
            .found
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < self.limit).then_some(n + 1));
        if more.is_err() {
            self.capped.store(true, Ordering::Relaxed);
        }
        more.is_ok()
    }
}

/// Calls `on` with the files under `root`, relative to it.
pub fn list_files(
    root: &Path,
    options: &Options,
    cancel: &Cancel,
    mut on: impl FnMut(Batch<PathBuf>) -> ControlFlow<()>,
) -> Result<Summary> {
    let filter = Filter::new(options)?;
    let shared = shared(options, cancel);
    let visit = |_: &Path, path: &Path, send: &mut dyn FnMut(Item<PathBuf>)| {
        if shared.take() {
            send(Item::Found(path.to_path_buf()));
        }
    };
    let mut batch = Vec::new();
    let mut problems = 0;
    walk(root, options, &filter, &shared, &visit, &mut |item| match item {
        Item::Found(path) => {
            batch.push(path);
            if batch.len() < BATCH {
                return ControlFlow::Continue(());
            }
            on(Batch::Found(std::mem::take(&mut batch)))
        }
        Item::Problem(problem) => report(&mut problems, problem, &mut on),
    })?;
    if cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    if !batch.is_empty() {
        let _ = on(Batch::Found(batch));
    }
    Ok(summary(shared, problems))
}

/// Searches the files under `root`. `open` holds unsaved documents as paths
/// (under `root`, or relative to it) with their current text, which is searched
/// instead of the file, even if the file does not exist yet.
pub fn search_files(
    root: &Path,
    pattern: &Pattern,
    options: &Options,
    open: &[(PathBuf, Text)],
    cancel: &Cancel,
    mut on: impl FnMut(Batch<FileMatches>) -> ControlFlow<()>,
) -> Result<Summary> {
    let filter = Filter::new(options)?;
    let shared = shared(options, cancel);
    let open: HashMap<&Path, &Text> =
        open.iter().map(|(p, t)| (p.strip_prefix(root).unwrap_or(p), t)).collect();
    let seen = Mutex::new(HashSet::new());
    let binary = options.binary;
    let visit = |full: &Path, path: &Path, send: &mut dyn FnMut(Item<FileMatches>)| {
        let text = open.get_key_value(path);
        if let Some((&key, _)) = text {
            seen.lock().unwrap_or_else(PoisonError::into_inner).insert(key);
        }
        search_one(pattern, &shared, path, send, |lines| match text {
            Some((_, text)) => lines.text(text),
            None => lines.file(full, binary),
        });
    };
    let mut problems = 0;
    let mut consume = |item| match item {
        Item::Found(file) => on(Batch::Found(vec![file])),
        Item::Problem(problem) => report(&mut problems, problem, &mut on),
    };
    walk(root, options, &filter, &shared, &visit, &mut consume)?;
    // New documents that have never been saved.
    let seen = seen.into_inner().unwrap_or_else(PoisonError::into_inner);
    let mut new: Vec<_> = open
        .iter()
        .filter(|(path, _)| !seen.contains(*path) && path.is_relative())
        .filter(|(path, _)| !options.skip.as_ref().is_some_and(|s| (s.0)(path)))
        .filter(|(path, _)| filter.wants_new(path) && !root.join(path).exists())
        .collect();
    new.sort_by_key(|(path, _)| *path);
    for (path, text) in new {
        if shared.stopped() {
            break;
        }
        let mut send = |item| {
            if !shared.deaf() && consume(item).is_break() {
                shared.broken.store(true, Ordering::Relaxed);
            }
        };
        search_one(pattern, &shared, path, &mut send, |lines| lines.text(text));
    }
    if cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    Ok(summary(shared, problems))
}

fn shared<'a>(options: &Options, cancel: &'a Cancel) -> Shared<'a> {
    Shared {
        cancel,
        broken: AtomicBool::new(false),
        found: AtomicUsize::new(0),
        capped: AtomicBool::new(false),
        limit: options.limit,
    }
}

fn summary(shared: Shared, problems: usize) -> Summary {
    Summary { found: shared.found.into_inner(), capped: shared.capped.into_inner(), problems }
}

fn report<T>(
    count: &mut usize,
    problem: Problem,
    on: &mut impl FnMut(Batch<T>) -> ControlFlow<()>,
) -> ControlFlow<()> {
    *count += 1;
    if *count > PROBLEMS { ControlFlow::Continue(()) } else { on(Batch::Problem(problem)) }
}

enum Item<T> {
    Found(T),
    Problem(Problem),
}

/// Runs `visit(full, relative, send)` for each wanted file. Everything sent, and
/// every problem, reaches `consume` on the calling thread.
fn walk<T: Send>(
    root: &Path,
    options: &Options,
    filter: &Arc<Filter>,
    shared: &Shared,
    visit: &(impl Fn(&Path, &Path, &mut dyn FnMut(Item<T>)) + Sync),
    consume: &mut impl FnMut(Item<T>) -> ControlFlow<()>,
) -> Result<()> {
    // A folder that cannot be opened at all is an error, not an empty project.
    std::fs::read_dir(root)?;
    let mut builder = WalkBuilder::new(root);
    let heed = !options.ignored;
    builder
        .hidden(!options.hidden)
        .ignore(heed)
        .git_ignore(heed)
        .git_exclude(heed)
        .parents(heed)
        .git_global(false)
        .require_git(false)
        .follow_links(options.follow_links)
        .threads(options.threads.max(1));
    let (excluded, base) = (filter.clone(), root.to_path_buf());
    builder.filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        let path = entry.path().strip_prefix(&base).unwrap_or(entry.path());
        entry.file_name() != ".git" && !excluded.exclude.is_match(path)
    });

    let handle = |entry: std::result::Result<ignore::DirEntry, ignore::Error>,
                  send: &mut dyn FnMut(Item<T>)| {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => return send(Item::Problem(problem(root, &e))),
        };
        if let Some(e) = entry.error() {
            send(Item::Problem(problem(root, e)));
        }
        // Not folders, links, pipes or devices.
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            return;
        }
        let path = entry.path().strip_prefix(root).unwrap_or(entry.path());
        if filter.wants(path) && !options.skip.as_ref().is_some_and(|s| (s.0)(path)) {
            visit(entry.path(), path, send);
        }
    };

    if options.threads <= 1 {
        builder.sort_by_file_name(|a, b| a.cmp(b));
        for entry in builder.build() {
            if shared.stopped() {
                break;
            }
            handle(entry, &mut |item| {
                if !shared.deaf() && consume(item).is_break() {
                    shared.broken.store(true, Ordering::Relaxed);
                }
            });
        }
        return Ok(());
    }
    std::thread::scope(|scope| {
        // Bounded, so that walking waits for a slow reader.
        let (sender, receiver) = mpsc::sync_channel(BATCH);
        let handle = &handle;
        scope.spawn(move || {
            builder.build_parallel().run(|| {
                let sender = sender.clone();
                Box::new(move |entry| {
                    if shared.stopped() {
                        return WalkState::Quit;
                    }
                    handle(entry, &mut |item| {
                        if sender.send(item).is_err() {
                            shared.broken.store(true, Ordering::Relaxed);
                        }
                    });
                    WalkState::Continue
                })
            });
        });
        for item in receiver {
            // Keeps reading after a stop, so that no thread is left waiting.
            if !shared.deaf() && consume(item).is_break() {
                shared.broken.store(true, Ordering::Relaxed);
            }
        }
    });
    Ok(())
}

fn problem(root: &Path, error: &ignore::Error) -> Problem {
    fn inside(error: &ignore::Error) -> (Option<&Path>, ProblemKind) {
        match error {
            ignore::Error::WithPath { path, err } => (Some(path), inside(err).1),
            ignore::Error::WithDepth { err, .. } | ignore::Error::WithLineNumber { err, .. } => inside(err),
            ignore::Error::Loop { child, .. } => (Some(child), ProblemKind::Loop),
            ignore::Error::Partial(all) => all.first().map_or((None, ProblemKind::Other), inside),
            ignore::Error::Io(e) => (None, ProblemKind::Io(e.kind())),
            _ => (None, ProblemKind::Other),
        }
    }
    let (path, kind) = inside(error);
    let path = path.map(|p| p.strip_prefix(root).unwrap_or(p).to_path_buf()).unwrap_or_default();
    Problem { path, kind }
}

/// Collects the matched lines of one file.
struct Lines<'a, 'b> {
    pattern: &'a Pattern,
    shared: &'a Shared<'b>,
    path: &'a Path,
    send: &'a mut dyn FnMut(Item<FileMatches>),
    lines: Vec<LineMatch>,
    /// The line at position `counted`, and where it starts.
    line: usize,
    line_start: usize,
    counted: usize,
    /// Positions in the file of the last preview.
    shown: Range<usize>,
    /// The bytes of that preview, before conversion.
    raw: Vec<u8>,
}

fn search_one(
    pattern: &Pattern,
    shared: &Shared,
    path: &Path,
    send: &mut dyn FnMut(Item<FileMatches>),
    search: impl FnOnce(&mut Lines) -> Result<()>,
) {
    let mut lines = Lines {
        pattern,
        shared,
        path,
        send,
        lines: Vec::new(),
        line: 0,
        line_start: 0,
        counted: 0,
        shown: 0..0,
        raw: Vec::new(),
    };
    let result = search(&mut lines);
    lines.flush();
    let kind = match result {
        Ok(()) | Err(Error::Cancelled) => return,
        Err(Error::Io(e)) => ProblemKind::Io(e.kind()),
        Err(_) => ProblemKind::Other,
    };
    (lines.send)(Item::Problem(Problem { path: path.to_path_buf(), kind }));
}

impl Lines<'_, '_> {
    fn text(&mut self, text: &Text) -> Result<()> {
        let mut at = 0;
        let fill = |window: &mut Vec<u8>, want: usize| {
            let end = text.len().min(at + want);
            text.read(at..end, |part| {
                window.extend_from_slice(part);
                Ok::<_, Error>(())
            })?;
            at = end;
            Ok(end == text.len())
        };
        let shared = self.shared;
        self.pattern.scan(0, &|| shared.stopped(), fill, self)
    }

    fn file(&mut self, path: &Path, binary: bool) -> Result<()> {
        let mut file = File::open(path)?;
        let mut first = true;
        let fill = |window: &mut Vec<u8>, want: usize| {
            let read = (&mut file).take(want as u64).read_to_end(window)?;
            if std::mem::take(&mut first) {
                if !binary && memchr::memchr(0, &window[..window.len().min(SNIFF)]).is_some() {
                    window.clear();
                    return Ok(true);
                }
                // As when the file is opened, so that positions agree.
                if window.starts_with(b"\xEF\xBB\xBF") {
                    window.drain(..3);
                }
            }
            Ok(read < want)
        };
        let shared = self.shared;
        let pattern = self.pattern;
        pattern.scan(0, &|| shared.stopped(), fill, self)
    }

    fn count_to(&mut self, window: &[u8], base: usize, to: usize) {
        if to <= self.counted {
            return;
        }
        let new = &window[self.counted - base..to - base];
        for i in memchr::memchr_iter(b'\n', new) {
            self.line += 1;
            self.line_start = self.counted + i + 1;
        }
        self.counted = to;
    }

    fn flush(&mut self) {
        if !self.lines.is_empty() {
            let lines = std::mem::take(&mut self.lines);
            (self.send)(Item::Found(FileMatches { path: self.path.to_path_buf(), lines }));
        }
    }
}

impl Sink for Lines<'_, '_> {
    fn found(&mut self, window: &[u8], base: usize, range: Range<usize>) -> Result<bool> {
        // The position after a final line break is not a line of the file.
        if range.is_empty() && range.start == base + window.len() && window.last().is_none_or(|&b| b == b'\n')
        {
            return Ok(true);
        }
        if !self.shared.take() {
            return Ok(false);
        }
        self.count_to(window, base, range.start);
        let same = self.lines.last().is_some_and(|l| l.line == self.line)
            && range.start >= self.shown.start
            && range.end <= self.shown.end;
        if !same {
            if self.lines.len() >= BATCH {
                self.flush();
            }
            let mut start = self.line_start.max(range.start.saturating_sub(BEFORE)).max(base);
            while start < range.start && splits(window, start - base) {
                start += 1;
            }
            let rest = &window[range.start - base..window.len().min(start - base + PREVIEW)];
            let newline = memchr::memchr(b'\n', rest);
            let mut end = range.start + newline.unwrap_or(rest.len());
            if newline.is_some() && end > start && window[end - 1 - base] == b'\r' {
                end -= 1;
            }
            while end > range.start && splits(window, end - base) {
                end -= 1;
            }
            let end = end.max(range.start);
            self.shown = start..end;
            self.raw.clear();
            self.raw.extend_from_slice(&window[start - base..end - base]);
            let after = window.get(end - base);
            self.lines.push(LineMatch {
                line: self.line,
                column: range.start - self.line_start,
                offset: range.start,
                preview: String::from_utf8_lossy(&self.raw).into_owned(),
                ranges: Vec::new(),
                clipped_start: start > self.line_start,
                clipped_end: !matches!(after, None | Some(b'\n' | b'\r')),
            });
        }
        // Positions shift where bytes that are not UTF-8 became replacements.
        let at = |i: usize| String::from_utf8_lossy(&self.raw[..i]).len();
        let from = at(range.start - self.shown.start);
        let to = at(range.end.min(self.shown.end) - self.shown.start);
        if let Some(line) = self.lines.last_mut() {
            line.ranges.push(from..to);
        }
        Ok(true)
    }

    fn discard(&mut self, window: &[u8], base: usize, gone: usize) {
        self.count_to(window, base, base + gone);
    }
}
