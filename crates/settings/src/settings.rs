//! The layered settings of one window.

use crate::{
    Cost, Detail, Error, Kind, Layer, Problem, ProblemKind, Result, Schema, Setting, Value,
    cache::{self, Content, Packed, Reader, Unit, Writer},
    problem::nearest,
    schema::RegisterError,
    toml, write,
};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
};

/// The files of each layer. Missing files are fine.
#[derive(Clone, Default, Debug)]
pub struct Sources {
    pub mode: Option<PathBuf>,
    pub user: Option<PathBuf>,
    pub machine: Option<PathBuf>,
    pub remote: Option<PathBuf>,
    pub project: Option<PathBuf>,
    /// `(folder, its settings file)`; a value applies to files inside the folder,
    /// and deeper folders win.
    pub folders: Vec<(PathBuf, PathBuf)>,
    /// Where the compiled form is kept; `None` to do without. It must not be
    /// inside a project, and each project should have its own.
    pub cache: Option<PathBuf>,
}

struct Slot {
    layer: Layer,
    path: PathBuf,
    /// Index into [`Sources::folders`].
    folder: Option<usize>,
}

impl Sources {
    fn slots(&self) -> Vec<Slot> {
        let single = [
            (Layer::Mode, &self.mode),
            (Layer::User, &self.user),
            (Layer::Machine, &self.machine),
            (Layer::Remote, &self.remote),
            (Layer::Project, &self.project),
        ];
        let single =
            single.into_iter().filter_map(|(layer, p)| Some(Slot { layer, path: p.clone()?, folder: None }));
        let folders = self.folders.iter().enumerate();
        single
            .chain(folders.map(|(i, (_, p))| Slot { layer: Layer::Folder, path: p.clone(), folder: Some(i) }))
            .collect()
    }
}

/// What to ask a value for.
#[derive(Clone, Copy, Default, Debug)]
pub struct Context<'a> {
    pub language: Option<&'a str>,
    /// The file being edited, spelled like the folders in [`Sources`].
    pub path: Option<&'a Path>,
}

#[derive(Clone)]
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) language: Option<String>,
    pub(crate) line: u32,
    pub(crate) value: Value,
}

#[derive(Default)]
pub(crate) struct File {
    pub(crate) entries: Vec<Entry>,
    pub(crate) problems: Vec<Problem>,
}

impl Packed for File {
    fn write(&self, w: &mut Writer) {
        w.list(&self.entries, |e, w| {
            w.str(&e.name);
            w.opt_str(e.language.as_deref());
            w.u32(e.line);
            e.value.write(w);
        });
        w.list(&self.problems, Problem::write);
    }

    fn read(r: &mut Reader) -> Option<Self> {
        let entries = r.list(|r| {
            Some(Entry { name: r.str()?, language: r.opt_str()?, line: r.u32()?, value: Value::read(r)? })
        })?;
        Some(File { entries, problems: r.list(Problem::read)? })
    }
}

pub(crate) fn parse(content: Content) -> File {
    let leaves = toml::text_of(&content).and_then(|t| t.map(toml::leaves).transpose());
    match leaves {
        Err(problem) => File { entries: Vec::new(), problems: vec![problem] },
        Ok(leaves) => {
            let entries = leaves.unwrap_or_default().into_iter().map(|leaf| {
                let (language, names) = match &leaf.path[..] {
                    [first, language, rest @ ..] if first == "language" && !rest.is_empty() => {
                        (Some(language.clone()), rest)
                    }
                    all => (None, all),
                };
                Entry { name: names.join("."), language, line: leaf.line, value: leaf.value }
            });
            File { entries: entries.collect(), problems: Vec::new() }
        }
    }
}

/// A value that passed every check.
#[derive(Clone, PartialEq)]
struct Candidate {
    /// Language sections first, then layer, folder depth and file order.
    rank: (bool, Layer, usize, usize),
    language: Option<String>,
    folder: Option<usize>,
    line: u32,
    value: Value,
}

/// The value of one layer, for showing where a setting comes from.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerValue {
    pub layer: Layer,
    pub value: Option<Value>,
    pub file: Option<PathBuf>,
    pub line: u32,
}

#[derive(Debug)]
pub struct Explanation {
    pub value: Value,
    pub winner: Layer,
    /// One for each layer, lowest first.
    pub layers: Vec<LayerValue>,
}

pub struct Settings {
    schema: Schema,
    sources: Sources,
    trusted: bool,
    slots: Vec<Slot>,
    files: Vec<Unit<File>>,
    /// Candidates of each known setting, lowest rank first.
    index: HashMap<String, Vec<Candidate>>,
    /// `(slot, problem)` found while checking values.
    rejected: Vec<(usize, Problem)>,
    from_cache: bool,
}

/// Paths belong to the key: a cache of other files is no use.
fn cache_key(slots: &[Slot]) -> Vec<u8> {
    let mut w = Writer::default();
    w.str("settings");
    for slot in slots {
        w.u8(slot.layer as u8);
        w.bytes(slot.path.as_os_str().as_encoded_bytes());
    }
    w.into_bytes()
}

/// The files, reusing what is unchanged. The flag tells whether nothing was parsed.
fn read_files(
    slots: &[Slot],
    mut old: Vec<Option<Unit<File>>>,
    cache: Option<&Path>,
) -> (Vec<Unit<File>>, bool) {
    let (mut dirty, mut reused) = (false, true);
    old.resize_with(slots.len(), || None);
    let files: Vec<Unit<File>> = slots
        .iter()
        .zip(old)
        .map(|(slot, old)| {
            let (unit, kept) = Unit::reuse(old, &slot.path, &mut dirty, parse);
            reused &= kept;
            unit
        })
        .collect();
    if let Some(cache) = cache
        && (dirty || !reused)
    {
        cache::store(cache, &cache_key(slots), files.iter().map(|f| ("", f)));
    }
    (files, reused)
}

impl Settings {
    /// Never fails: what cannot be used is reported by [`Settings::problems`] and
    /// the next lower value applies. `trusted` says whether the user trusts the project.
    pub fn load(schema: Schema, sources: Sources, trusted: bool) -> Settings {
        let slots = sources.slots();
        let cached = sources.cache.as_deref().and_then(|c| cache::load::<File>(c, &cache_key(&slots)));
        let cached = cached.filter(|c| c.len() == slots.len());
        let had_cache = cached.is_some();
        let old = cached.into_iter().flatten().map(|(_, unit)| Some(unit)).collect();
        let (files, reused) = read_files(&slots, old, sources.cache.as_deref());
        let mut settings = Settings {
            schema,
            sources,
            trusted,
            slots,
            files,
            index: HashMap::new(),
            rejected: Vec::new(),
            from_cache: had_cache && reused,
        };
        settings.check();
        settings
    }

    /// Checks every entry against the schema. The cache holds what was written,
    /// not what was accepted, so nothing in it can get around these checks.
    fn check(&mut self) {
        self.index.clear();
        self.rejected.clear();
        for (i, (slot, file)) in self.slots.iter().zip(&self.files).enumerate() {
            let depth = slot.folder.map_or(0, |f| self.sources.folders[f].0.components().count());
            for entry in &file.data.entries {
                let reject = |kind, detail: Detail| (i, Problem::new(entry.line, &*entry.name, kind, detail));
                let Some(setting) = self.schema.get(&entry.name) else {
                    self.rejected.push(reject(ProblemKind::UnknownSetting, Detail::None));
                    continue;
                };
                let language = entry.language.is_some();
                if !setting.layers.contains(slot.layer)
                    // Modes can be shared, so they cannot grant anything.
                    || (setting.needs_trust && slot.layer == Layer::Mode)
                    || (language && !setting.layers.contains(Layer::Language))
                {
                    let layer = if language { Layer::Language } else { slot.layer };
                    self.rejected.push(reject(ProblemKind::NotAllowedHere, Detail::Layer(layer)));
                } else if setting.needs_trust && slot.layer.from_project() && !self.trusted {
                    self.rejected.push(reject(ProblemKind::NeedsTrust, Detail::None));
                } else {
                    match setting.kind.check(&entry.value) {
                        Err((kind, detail)) => self.rejected.push(reject(kind, detail)),
                        Ok(value) => self.index.entry(entry.name.clone()).or_default().push(Candidate {
                            rank: (language, slot.layer, depth, i),
                            language: entry.language.clone(),
                            folder: slot.folder,
                            line: entry.line,
                            value,
                        }),
                    }
                }
            }
        }
        for candidates in self.index.values_mut() {
            candidates.sort_by_key(|c| c.rank);
        }
    }

    /// Everything wrong with the files, for showing to the user.
    pub fn problems(&self) -> Vec<Problem> {
        let parsed = self.files.iter().enumerate();
        let parsed = parsed.flat_map(|(i, f)| f.data.problems.iter().map(move |p| (i, p.clone())));
        parsed
            .chain(self.rejected.iter().cloned())
            .map(|(slot, mut p)| {
                p.file = self.slots[slot].path.clone();
                // Worked out only when asked for, to keep loading quick.
                p.suggestion = match p.kind {
                    ProblemKind::UnknownSetting => {
                        nearest(&p.name, self.schema.settings().iter().map(|s| &*s.id))
                    }
                    ProblemKind::BadChoice => self.suggest_choice(slot, &p),
                    _ => None,
                };
                p
            })
            .collect()
    }

    fn suggest_choice(&self, slot: usize, problem: &Problem) -> Option<String> {
        let entries = &self.files[slot].data.entries;
        let entry = entries.iter().find(|e| e.line == problem.line && e.name == problem.name)?;
        let Kind::Choice(all) = &self.schema.get(&problem.name)?.kind else { return None };
        nearest(entry.value.as_str()?, all.iter().map(|c| &**c))
    }

    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// Adds component settings; values already in the files start to apply.
    pub fn register(
        &mut self,
        settings: impl IntoIterator<Item = Setting>,
    ) -> std::result::Result<(), RegisterError> {
        let result = settings.into_iter().try_for_each(|s| self.schema.register(s));
        self.check();
        result
    }

    /// What each file cost at the last load.
    pub fn costs(&self) -> impl Iterator<Item = Cost> {
        self.slots.iter().zip(&self.files).map(|(slot, file)| file.cost(&slot.path))
    }

    /// Whether the last load took every file from the cache.
    pub fn from_cache(&self) -> bool {
        self.from_cache
    }

    fn applies(&self, c: &Candidate, context: Context) -> bool {
        c.language.as_deref().is_none_or(|l| context.language == Some(l))
            && c.folder
                .is_none_or(|f| context.path.is_some_and(|p| p.starts_with(&self.sources.folders[f].0)))
    }

    fn winner<'a>(&self, candidates: &'a [Candidate], context: Context) -> Option<&'a Candidate> {
        candidates.iter().rev().find(|c| self.applies(c, context))
    }

    /// `None` only if there is no such setting.
    pub fn get(&self, id: &str, context: Context) -> Option<&Value> {
        let setting = self.schema.get(id)?;
        let candidates = self.index.get(id).map_or(&[][..], Vec::as_slice);
        Some(self.winner(candidates, context).map_or(&setting.default, |c| &c.value))
    }

    /// The value at each layer and which one won.
    pub fn explain(&self, id: &str, context: Context) -> Option<Explanation> {
        let setting = self.schema.get(id)?;
        let none = |layer| LayerValue { layer, value: None, file: None, line: 0 };
        let mut layers: Vec<LayerValue> = Layer::ALL.into_iter().map(none).collect();
        layers[0].value = Some(setting.default.clone());
        let mut winner = Layer::Default;
        for c in self.index.get(id).into_iter().flatten().filter(|c| self.applies(c, context)) {
            winner = if c.language.is_some() { Layer::Language } else { c.rank.1 };
            let file = Some(self.slots[c.rank.3].path.clone());
            layers[winner as usize] =
                LayerValue { layer: winner, value: Some(c.value.clone()), file, line: c.line };
        }
        let value = layers[winner as usize].value.clone()?;
        Some(Explanation { value, winner, layers })
    }

    /// Whether the value differs in any language or folder that has its own.
    fn differs(&self, default: &Value, old: &[Candidate], new: &[Candidate]) -> bool {
        let mut languages: BTreeSet<Option<&str>> = BTreeSet::from([None]);
        languages.extend(old.iter().chain(new).map(|c| c.language.as_deref()));
        let folders = self.sources.folders.iter().map(|(dir, _)| Some(dir.as_path()));
        let paths: Vec<Option<&Path>> = folders.chain([None]).collect();
        languages.iter().any(|&language| {
            paths.iter().any(|&path| {
                let context = Context { language, path };
                let value = |list| self.winner(list, context).map_or(default, |c| &c.value);
                value(old) != value(new)
            })
        })
    }

    /// Runs `change` and returns the settings whose value is now different somewhere.
    fn compare(&mut self, change: impl FnOnce(&mut Self)) -> Vec<String> {
        let old = std::mem::take(&mut self.index);
        change(self);
        self.check();
        let ids: BTreeSet<&String> = old.keys().chain(self.index.keys()).collect();
        let list =
            |index: &HashMap<String, Vec<Candidate>>, id: &str| index.get(id).cloned().unwrap_or_default();
        ids.into_iter()
            .filter(|&id| {
                let (a, b) = (list(&old, id), list(&self.index, id));
                let default = self.schema.get(id).map(|s| &s.default);
                a != b && default.is_some_and(|d| self.differs(d, &a, &b))
            })
            .cloned()
            .collect()
    }

    /// Reads the files again, parsing only those that changed. Returns the
    /// settings that changed.
    pub fn reload(&mut self) -> Vec<String> {
        self.compare(|s| {
            let old = std::mem::take(&mut s.files).into_iter().map(Some).collect();
            let (files, reused) = read_files(&s.slots, old, s.sources.cache.as_deref());
            s.files = files;
            s.from_cache = reused;
        })
    }

    /// Trust, or stop trusting, the project.
    pub fn set_trusted(&mut self, trusted: bool) -> Vec<String> {
        self.compare(|s| s.trusted = trusted)
    }

    /// Changes one value in the user's file (`None` removes it) and returns the
    /// settings that changed, including any changed by others since the last load.
    /// A higher layer may still hide the new value.
    pub fn set(&mut self, id: &str, value: Option<Value>, language: Option<&str>) -> Result<Vec<String>> {
        let setting = self.schema.get(id).ok_or(Error::UnknownSetting)?;
        let language_refused = language.is_some() && !setting.layers.contains(Layer::Language);
        if !setting.layers.contains(Layer::User) || language_refused {
            return Err(Error::InvalidValue);
        }
        let value = value.map(|v| setting.kind.check(&v).map_err(|_| Error::InvalidValue)).transpose()?;
        let path = self.sources.user.clone().ok_or(Error::NoUserFile)?;
        let name = match language {
            // A dot would turn one name into two.
            Some(l) if l.is_empty() || l.contains('.') => return Err(Error::InvalidValue),
            Some(l) => format!("language.{l}.{id}"),
            None => id.to_owned(),
        };
        write::edit_file(&path, |text| write::set_in(text, &name, value.as_ref()), &mut || {})?;
        // Its time may not have moved, so it is read again whatever the stamp says.
        if let Some(i) = self.slots.iter().position(|s| s.layer == Layer::User) {
            self.files[i].stamp = None;
        }
        Ok(self.reload())
    }
}
