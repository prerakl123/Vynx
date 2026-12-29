//! The editor's engine without a window, for scripts and AI agents.
//!
//! An [`Engine`] is confined to one root folder. Each command is a typed request
//! ([`Request`]) with a typed response ([`Reply`]); long results are handed over
//! in [`Part`]s as they are found. The command line and [`serve`] are two ways to
//! send the same requests. `serve` is not the remote protocol, which is still to
//! be decided; its framing is kept apart from the requests so that it can change.
//!
//! # Output
//!
//! Every JSON object carries `"v"`, the version of these shapes ([`VERSION`]).
//! Fields may be added within a version; none are renamed, removed or changed.
//! Each request and response type shows an example.
//!
//! ```json
//! {"v":1,"ok":true,"result":{"files":["a.rs"],"count":1,"capped":false,"problems":0}}
//! {"v":1,"ok":false,"error":{"code":"stale","message":"...","details":{}}}
//! ```
//!
//! When streamed, lines of `{"v":1,"part":{...}}` come first, each holding a piece
//! of one array of the result, which is then left empty in the last line.
//!
//! Paths are relative to the root, with `/`. A path or content that is not UTF-8
//! is given as `{"base64":"..."}` (a Windows path that is not Unicode as
//! `{"wide":[..]}`) and can be sent back the same way.
//!
//! # Safety
//!
//! - Nothing outside the root is read or written, also through links and `..`.
//!   The settings and recovery folders are chosen by whoever starts the engine,
//!   never by a request.
//! - Nothing is written unless the engine was started allowing it and the request
//!   says `write`. Nothing inside `.git` is ever written.
//! - Files that look like secrets are withheld from read, search, replace and edit
//!   unless the engine was started allowing them.
//! - A project's settings that need trust never apply, and no request can change a
//!   setting that needs trust.
//! - Saving goes through [`editor_text::Document`], which does not overwrite a
//!   change made by another program.
//!
//! These guard against mistaken or misled requests, not against other programs
//! running as the same user; see the notes on links in the source of `guard`.

mod config;
mod diff;
mod edit;
mod error;
mod files;
mod guard;
mod search;
mod serve;
mod wire;

pub use config::*;
pub use edit::{EditRequest, EditResponse, NumberedEdit};
pub use editor_search::Cancel;
pub use error::{Code, Error, Result};
pub use files::{
    Filter, FindRequest, FindResponse, Found, ListRequest, ListResponse, MAX_READ, Range, ReadRequest,
    ReadResponse,
};
pub use search::{
    FileChange, FileFailure, FileHits, FileProblem, LineHit, Matching, ReplaceRequest, ReplaceResponse,
    SearchRequest, SearchResponse, Withheld,
};
pub use serve::{Handler, MAX_LINE, serve, serve_with};
pub use wire::{Data, Name};

use editor_text::Recovery;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    ops::ControlFlow,
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

/// Version of the JSON shapes.
pub const VERSION: u32 = 1;

/// What whoever starts the engine allows. Requests cannot widen any of it.
#[derive(Clone, Debug, Default)]
pub struct Config {
    pub root: PathBuf,
    pub allow_write: bool,
    pub allow_secrets: bool,
    /// The user's settings file.
    pub user_settings: Option<PathBuf>,
    /// The project's settings file, inside the root.
    pub project_settings: Option<PathBuf>,
    /// Where crash journals are kept. Without it, saving uses a temporary folder.
    pub recovery_dir: Option<PathBuf>,
}

/// ```json
/// {"command":"read","params":{"path":"a.rs"}}
/// ```
#[derive(Deserialize, Serialize, Debug)]
#[serde(tag = "command", content = "params")]
pub enum Request {
    #[serde(rename = "read")]
    Read(ReadRequest),
    #[serde(rename = "list")]
    List(ListRequest),
    #[serde(rename = "find")]
    Find(FindRequest),
    #[serde(rename = "search")]
    Search(SearchRequest),
    #[serde(rename = "replace")]
    Replace(ReplaceRequest),
    #[serde(rename = "edit")]
    Edit(EditRequest),
    #[serde(rename = "settings.get")]
    SettingsGet(SettingKey),
    #[serde(rename = "settings.explain")]
    SettingsExplain(SettingKey),
    #[serde(rename = "settings.list")]
    SettingsList(SettingsListRequest),
    #[serde(rename = "settings.set")]
    SettingsSet(SettingsSetRequest),
    #[serde(rename = "settings.schema")]
    SettingsSchema(Empty),
    #[serde(rename = "journals")]
    Journals(Empty),
}

#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Empty {}

impl Request {
    /// Whether it can take long or give much, so that others go ahead of it.
    pub fn is_bulk(&self) -> bool {
        matches!(self, Request::List(_) | Request::Find(_) | Request::Search(_) | Request::Replace(_))
    }
}

/// A piece of a result, serialized as the field of the response it belongs to.
#[derive(Serialize, Debug)]
#[serde(untagged)]
pub enum Part {
    Files { files: Vec<Name> },
    Matches { matches: Vec<FileHits> },
    Changes { changes: Vec<FileChange> },
}

#[derive(Serialize, Debug)]
#[serde(untagged)]
pub enum Reply {
    Read(ReadResponse),
    List(ListResponse),
    Find(FindResponse),
    Search(SearchResponse),
    Replace(ReplaceResponse),
    Edit(EditResponse),
    Setting(SettingResponse),
    Explain(ExplainResponse),
    SettingsList(SettingsListResponse),
    SettingsSet(SettingsSetResponse),
    Schema(SchemaResponse),
    Journals(JournalsResponse),
}

/// Receives the parts; `Break` stops the work.
pub(crate) type Sink<'a> = &'a mut dyn FnMut(Part) -> ControlFlow<()>;

pub struct Engine {
    pub(crate) config: Config,
    /// Canonical.
    pub(crate) root: PathBuf,
    /// The root as given, made absolute.
    spelled: PathBuf,
    temporary: Mutex<Option<(tempfile::TempDir, Recovery)>>,
    kept: Mutex<Option<Recovery>>,
}

impl Engine {
    pub fn new(config: Config) -> Result<Self> {
        let root = if config.root.as_os_str().is_empty() { ".".into() } else { config.root.clone() };
        let spelled = std::path::absolute(&root)?;
        let root = fs::canonicalize(root)?;
        if !root.is_dir() {
            return Err(Error::new(Code::BadRequest).message("the root is not a folder"));
        }
        Ok(Self { config, root, spelled, temporary: Mutex::default(), kept: Mutex::default() })
    }

    /// Does one request, handing long results to `on` as they come.
    pub fn run(
        &self,
        request: &Request,
        cancel: &Cancel,
        on: &mut dyn FnMut(Part) -> ControlFlow<()>,
    ) -> Result<Reply> {
        if cancel.is_cancelled() {
            return Err(Error::new(Code::Cancelled));
        }
        Ok(match request {
            Request::Read(r) => Reply::Read(self.read(r, cancel)?),
            Request::List(r) => Reply::List(self.list_into(r, cancel, on)?),
            Request::Find(r) => Reply::Find(self.find(r, cancel)?),
            Request::Search(r) => Reply::Search(self.search_into(r, cancel, on)?),
            Request::Replace(r) => {
                let reply = self.replace_into(r, cancel, on)?;
                if !reply.failed.is_empty() {
                    return Err(Error::new(Code::Partial)
                        .with("failed", &reply.failed)
                        .with("written", reply.written));
                }
                Reply::Replace(reply)
            }
            Request::Edit(r) => Reply::Edit(self.edit(r, cancel)?),
            Request::SettingsGet(r) => Reply::Setting(self.settings_get(r)?),
            Request::SettingsExplain(r) => Reply::Explain(self.settings_explain(r)?),
            Request::SettingsList(r) => Reply::SettingsList(self.settings_list(r)?),
            Request::SettingsSet(r) => Reply::SettingsSet(self.settings_set(r)?),
            Request::SettingsSchema(_) => Reply::Schema(self.settings_schema()?),
            Request::Journals(_) => Reply::Journals(self.journals()?),
        })
    }

    /// Does one request and gathers its parts into the response.
    pub fn call(&self, request: &Request, cancel: &Cancel) -> Result<Reply> {
        let (mut files, mut matches, mut changes) = (Vec::new(), Vec::new(), Vec::new());
        let mut reply = self.run(request, cancel, &mut |part| {
            match part {
                Part::Files { files: more } => files.extend(more),
                Part::Matches { matches: more } => matches.extend(more),
                Part::Changes { changes: more } => changes.extend(more),
            }
            ControlFlow::Continue(())
        })?;
        match &mut reply {
            Reply::List(r) => {
                files.sort();
                r.files = files;
            }
            Reply::Search(r) => {
                // Threads find files in any order; a file can come in pieces.
                matches.sort_by(|a: &FileHits, b| a.path.cmp(&b.path));
                matches.dedup_by(|later, first| {
                    let same = later.path == first.path;
                    if same {
                        first.lines.append(&mut later.lines);
                    }
                    same
                });
                r.matches = matches;
            }
            Reply::Replace(r) => r.changes = changes,
            _ => {}
        }
        Ok(reply)
    }

    pub(crate) fn may_write(&self, wanted: bool) -> Result<()> {
        if wanted && !self.config.allow_write {
            return Err(Error::new(Code::WriteNotAllowed));
        }
        Ok(())
    }

    /// Places that are never written, even when writing is allowed.
    pub(crate) fn may_change(&self, place: &guard::Place) -> Result<()> {
        let is = |path: &Option<PathBuf>| {
            path.as_ref().is_some_and(|p| fs::canonicalize(p).is_ok_and(|p| p == place.full))
        };
        if guard::in_git(&place.relative)
            || is(&self.config.user_settings)
            || self.recovery_within().is_some_and(|r| place.relative.starts_with(r))
        {
            return Err(Error::new(Code::Protected).with("path", Name(place.relative.clone())));
        }
        Ok(())
    }

    pub(crate) fn resolve(&self, path: &std::path::Path) -> Result<guard::Place> {
        guard::resolve(&self.root, &self.spelled, path)
    }

    pub(crate) fn existing(&self, path: &Name) -> Result<guard::Place> {
        let place = self.resolve(&path.0)?;
        if !place.exists {
            return Err(Error::new(Code::NotFound).with("path", path));
        }
        Ok(place)
    }

    /// The recovery folder relative to the root, if it lies inside: its journals
    /// hold file content, secrets included.
    pub(crate) fn recovery_within(&self) -> Option<PathBuf> {
        let dir = fs::canonicalize(self.config.recovery_dir.as_ref()?).ok()?;
        dir.strip_prefix(&self.root).ok().map(PathBuf::from)
    }

    pub(crate) fn is_secret(&self, full: &std::path::Path, relative: &std::path::Path) -> bool {
        self.recovery_within().is_some_and(|r| relative.starts_with(r))
            || guard::secret_name(relative)
            || guard::secret_file(full, relative)
    }

    /// Where documents keep their journals. Only a request that writes may create
    /// the chosen folder; the others get a temporary one that stays empty.
    pub(crate) fn recovery(&self, write: bool) -> Result<Recovery> {
        if write && let Some(dir) = &self.config.recovery_dir {
            let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
            if kept.is_none() {
                *kept = Some(Recovery::open(dir)?);
            }
            return Ok(kept.clone().expect("just set"));
        }
        let mut temporary = self.temporary.lock().unwrap_or_else(PoisonError::into_inner);
        if temporary.is_none() {
            let dir = tempfile::tempdir()?;
            let recovery = Recovery::open(dir.path())?;
            *temporary = Some((dir, recovery));
        }
        Ok(temporary.as_ref().expect("just set").1.clone())
    }
}
