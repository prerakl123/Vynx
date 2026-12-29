//! Key sequences to command names: a base preset with the user's changes on top.

use crate::{
    Cost, Detail, Problem, ProblemKind,
    cache::{self, Content, Packed, Reader, Unit, Writer},
    toml::{self, Lines},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use toml_edit::{Item, TableLike};

const DEFAULT: &str = include_str!("../data/keymaps/default.toml");
/// What people coming from another editor expect, read on top of the default.
const PRESETS: [(&str, &str); 5] = [
    ("vscode", include_str!("../data/keymaps/vscode.toml")),
    ("jetbrains", include_str!("../data/keymaps/jetbrains.toml")),
    ("sublime", include_str!("../data/keymaps/sublime.toml")),
    ("emacs", include_str!("../data/keymaps/emacs.toml")),
    ("vim", include_str!("../data/keymaps/vim.toml")),
];
const MAX_SEQUENCE: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Windows,
    Mac,
}

impl Platform {
    pub fn current() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::Mac
        } else if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }
}

/// Keys that are not a single character: written name, label, and Mac symbol.
const NAMED: &[(&str, &str, &str)] = &[
    ("enter", "Enter", "↩"),
    ("escape", "Esc", "⎋"),
    ("tab", "Tab", "⇥"),
    ("space", "Space", "Space"),
    ("backspace", "Backspace", "⌫"),
    ("delete", "Delete", "⌦"),
    ("insert", "Insert", "Insert"),
    ("home", "Home", "↖"),
    ("end", "End", "↘"),
    ("pageup", "PageUp", "⇞"),
    ("pagedown", "PageDown", "⇟"),
    ("up", "Up", "↑"),
    ("down", "Down", "↓"),
    ("left", "Left", "←"),
    ("right", "Right", "→"),
    ("plus", "Plus", "+"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// Lower case.
    Char(char),
    /// An index into the named keys; see [`Key::from_name`].
    Named(u8),
    F(u8),
}

impl Key {
    pub fn from_name(name: &str) -> Option<Key> {
        let mut chars = name.chars();
        match (chars.next()?, chars.next()) {
            ('+', None) => return Key::from_name("plus"),
            (' ', None) => return Key::from_name("space"),
            (c, None) if !c.is_control() => return c.to_lowercase().next().map(Key::Char),
            _ => {}
        }
        let name = name.to_ascii_lowercase();
        let name = match name.as_str() {
            "esc" => "escape",
            "return" => "enter",
            "del" => "delete",
            other => other,
        };
        if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse().ok()) {
            return (1..=24).contains(&n).then_some(Key::F(n));
        }
        NAMED.iter().position(|k| k.0 == name).map(|i| Key::Named(i as u8))
    }
}

/// One key with its modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    mods: u8,
    pub key: Key,
}

impl Chord {
    pub const CTRL: u8 = 1;
    pub const ALT: u8 = 2;
    pub const SHIFT: u8 = 4;
    /// ⌘ on a Mac, the Windows or Super key elsewhere.
    pub const META: u8 = 8;
    /// `mod` in files: ⌘ on a Mac, Ctrl elsewhere.
    const MOD: u8 = 16;

    pub fn new(mods: u8, key: Key) -> Chord {
        Chord { mods: mods & 15, key }
    }

    pub fn mods(self) -> u8 {
        self.mods
    }

    /// Reads a chord such as `mod+shift+p`.
    pub fn parse(text: &str, platform: Platform) -> Option<Chord> {
        // The key itself may be `+`.
        let (mods, key) = match text.strip_suffix("++") {
            Some(mods) => (mods, "+"),
            None if text == "+" => ("", "+"),
            None => text.rsplit_once('+').unwrap_or(("", text)),
        };
        let mut bits = 0;
        for name in mods.split('+').filter(|_| !mods.is_empty()) {
            bits |= match name.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => Self::CTRL,
                "alt" | "option" => Self::ALT,
                "shift" => Self::SHIFT,
                "meta" | "cmd" | "super" | "win" => Self::META,
                "mod" => Self::MOD,
                _ => return None,
            };
        }
        if bits & Self::MOD != 0 {
            bits &= !Self::MOD;
            bits |= if platform == Platform::Mac { Self::META } else { Self::CTRL };
        }
        Some(Chord { mods: bits, key: Key::from_name(key)? })
    }

    /// Reads a sequence such as `ctrl+k ctrl+s`.
    pub fn parse_sequence(text: &str, platform: Platform) -> Option<Vec<Chord>> {
        let mut out = Vec::new();
        for part in text.split_whitespace() {
            if out.len() == MAX_SEQUENCE {
                return None;
            }
            out.push(Chord::parse(part, platform)?);
        }
        (!out.is_empty()).then_some(out)
    }

    /// How this system writes the shortcut in menus.
    pub fn display(self, platform: Platform) -> String {
        let mac = platform == Platform::Mac;
        let meta = if platform == Platform::Windows { "Win" } else { "Super" };
        let mods = [
            (Self::CTRL, "⌃", "Ctrl"),
            (Self::ALT, "⌥", "Alt"),
            (Self::SHIFT, "⇧", "Shift"),
            (Self::META, "⌘", meta),
        ];
        let mut out = String::new();
        for (bit, symbol, word) in mods {
            if self.mods & bit != 0 {
                out.push_str(if mac { symbol } else { word });
                if !mac {
                    out.push('+');
                }
            }
        }
        match self.key {
            Key::Char(c) => out.extend(c.to_uppercase()),
            Key::F(n) => out.push_str(&format!("F{n}")),
            Key::Named(i) => {
                if let Some(&(_, word, symbol)) = NAMED.get(usize::from(i)) {
                    out.push_str(if mac { symbol } else { word });
                }
            }
        }
        out
    }
}

/// A condition on the interface, such as `editor && !readonly || terminal`.
/// Alternatives of requirements; no requirement at all means always.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct When(Vec<Vec<(bool, String)>>);

impl When {
    pub fn parse(text: &str) -> Option<When> {
        if text.trim().is_empty() {
            return Some(When::default());
        }
        let name = |part: &str| {
            let part = part.trim();
            let (wanted, part) = match part.strip_prefix('!') {
                Some(rest) => (false, rest.trim()),
                None => (true, part),
            };
            let valid = !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
            valid.then(|| (wanted, part.to_owned()))
        };
        text.split("||").map(|any| any.split("&&").map(name).collect()).collect::<Option<_>>().map(When)
    }

    pub fn holds(&self, is: impl Fn(&str) -> bool) -> bool {
        self.0.is_empty() || self.0.iter().any(|all| all.iter().all(|(wanted, name)| is(name) == *wanted))
    }

    /// Whether it asks for this name to hold, at least in one alternative.
    fn names(&self, name: &str) -> bool {
        self.0.iter().flatten().any(|(wanted, n)| *wanted && n == name)
    }

    /// False only when the two can never hold together.
    fn overlaps(&self, other: &When) -> bool {
        self.0.is_empty()
            || other.0.is_empty()
            || self.0.iter().any(|a| {
                other.0.iter().any(|b| !a.iter().any(|(w, n)| b.iter().any(|(w2, n2)| n == n2 && w != w2)))
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub keys: Vec<Chord>,
    pub command: String,
    pub when: When,
    /// From the user's file rather than the preset.
    pub user: bool,
}

impl Binding {
    pub fn display(&self, platform: Platform) -> String {
        self.keys.iter().map(|c| c.display(platform)).collect::<Vec<_>>().join(" ")
    }
}

#[derive(Debug, PartialEq)]
pub enum Lookup<'a> {
    Command(&'a Binding),
    /// More keys are needed; these can still be completed.
    Pending(Vec<&'a Binding>),
    Unbound,
}

#[derive(Debug)]
pub struct Conflict<'a> {
    pub first: &'a Binding,
    /// The later one, which wins when both use the same keys.
    pub second: &'a Binding,
    /// One sequence begins the other, rather than being the same.
    pub prefix: bool,
}

#[derive(Clone, Default, Debug)]
pub struct KeymapSources {
    /// The built-in preset to use, as [`Keymap::preset_names`] has it; empty or unknown
    /// means the default.
    pub name: String,
    /// A preset file to use instead of the built-in ones.
    pub preset: Option<PathBuf>,
    pub user: Option<PathBuf>,
    pub cache: Option<PathBuf>,
}

/// A `[[bind]]` or `[[unbind]]` entry as written.
struct Entry {
    unbind: bool,
    keys: String,
    command: String,
    when: Option<String>,
    line: u32,
}

#[derive(Default)]
struct File {
    entries: Vec<Entry>,
    problems: Vec<Problem>,
}

impl Packed for File {
    fn write(&self, w: &mut Writer) {
        w.list(&self.entries, |e, w| {
            w.u8(e.unbind as u8);
            w.str(&e.keys);
            w.str(&e.command);
            w.opt_str(e.when.as_deref());
            w.u32(e.line);
        });
        w.list(&self.problems, Problem::write);
    }

    fn read(r: &mut Reader) -> Option<Self> {
        let entries = r.list(|r| {
            let (unbind, keys, command) = (r.u8()? != 0, r.str()?, r.str()?);
            Some(Entry { unbind, keys, command, when: r.opt_str()?, line: r.u32()? })
        })?;
        Some(File { entries, problems: r.list(Problem::read)? })
    }
}

fn parse(content: Content) -> File {
    let mut file = File::default();
    match toml::text_of(&content) {
        Ok(Some(text)) => read_entries(text, &mut file),
        Ok(None) => {}
        Err(problem) => file.problems.push(problem),
    }
    file
}

fn read_entries(text: &str, file: &mut File) {
    let doc = match toml::document(text) {
        Ok(doc) => doc,
        Err(problem) => return file.problems.push(problem),
    };
    let lines = Lines::new(text);
    let at = |span: Option<std::ops::Range<usize>>| span.map_or(0, |s| lines.at(s.start));
    for (name, item) in doc.as_table().iter() {
        let line = at(doc.as_table().key(name).and_then(toml_edit::Key::span).or_else(|| item.span()));
        if name != "bind" && name != "unbind" {
            file.problems.push(Problem::new(line, name, ProblemKind::UnknownField, ""));
            continue;
        }
        // Both `[[bind]]` sections and `bind = [{ … }]` are accepted.
        let tables: Vec<(u32, Option<&dyn TableLike>)> = match item {
            Item::ArrayOfTables(a) => a.iter().map(|t| (at(t.span()), Some(t as &dyn TableLike))).collect(),
            Item::Value(toml_edit::Value::Array(a)) => {
                a.iter().map(|v| (at(v.span()), v.as_inline_table().map(|t| t as &dyn TableLike))).collect()
            }
            _ => vec![(line, None)],
        };
        for (line, table) in tables {
            match table {
                Some(table) => read_entry(name == "unbind", table, line, file),
                None => file.problems.push(Problem::new(line, name, ProblemKind::WrongType, Detail::Table)),
            }
        }
    }
}

fn read_entry(unbind: bool, table: &dyn TableLike, line: u32, file: &mut File) {
    let (mut keys, mut command, mut when) = (None, None, None);
    for (name, item) in table.iter() {
        let slot = match name {
            "keys" => &mut keys,
            "command" => &mut command,
            "when" => &mut when,
            _ => {
                file.problems.push(Problem::new(line, name, ProblemKind::UnknownField, ""));
                continue;
            }
        };
        *slot = item.as_str().map(str::to_owned);
        if slot.is_none() {
            // A half-understood entry could do something that was not asked for.
            file.problems.push(Problem::new(line, name, ProblemKind::WrongType, Detail::QuotedText));
            return;
        }
    }
    let command = command.filter(|c| !c.is_empty());
    let missing = match (&keys, &command) {
        (None, _) => Some("keys"),
        (_, None) if !unbind => Some("command"),
        _ => None,
    };
    match (missing, keys) {
        (None, Some(keys)) => {
            let command = command.unwrap_or_default();
            file.entries.push(Entry { unbind, keys, command, when, line });
        }
        (missing, _) => {
            let missing = missing.unwrap_or("keys");
            file.problems.push(Problem::new(line, "", ProblemKind::MissingField, missing));
        }
    }
}

pub struct Keymap {
    platform: Platform,
    /// Later entries win.
    bindings: Vec<Binding>,
    /// Positions in `bindings` by first chord.
    first: HashMap<Chord, Vec<usize>>,
    problems: Vec<Problem>,
    from_cache: bool,
    costs: Vec<Cost>,
}

impl Keymap {
    /// Never fails: entries that cannot be used are reported and left out.
    pub fn load(platform: Platform, sources: &KeymapSources) -> Keymap {
        let preset = sources.preset.as_deref();
        let named = PRESETS.iter().find(|p| p.0 == sources.name && preset.is_none()).map(|p| p.1);
        // The base, what a named preset changes in it, and what the user changes.
        let layers: [(Option<&Path>, Option<&str>, bool); 3] = [
            (preset, preset.is_none().then_some(DEFAULT), false),
            (None, named, false),
            (sources.user.as_deref(), None, true),
        ];
        let mut key = Writer::default();
        key.str("keymap");
        for (path, builtin, _) in layers {
            key.u32(builtin.map_or(0, |text| crc32fast::hash(text.as_bytes())));
            key.u8(path.is_some() as u8);
            key.bytes(path.map_or(&[], |p| p.as_os_str().as_encoded_bytes()));
        }
        let key = key.into_bytes();

        let cached = sources.cache.as_deref().and_then(|c| cache::load::<File>(c, &key));
        let mut cached = cached.filter(|c| c.len() == layers.len()).map(Vec::into_iter);
        let (mut dirty, mut from_cache) = (false, cached.is_some());
        let files: Vec<(Unit<File>, Option<&Path>, bool)> = layers
            .into_iter()
            .map(|(path, builtin, user)| {
                let old = cached.as_mut().and_then(Iterator::next).map(|(_, unit)| unit);
                let (unit, kept) = match (path, old) {
                    (Some(path), old) => Unit::reuse(old, path, &mut dirty, parse),
                    // Data built into the program is as good as its key.
                    (None, Some(unit)) => (unit, true),
                    (None, None) => {
                        let built = builtin.map(|text| parse(Content::Text(text.into())));
                        (Unit::fixed(built.unwrap_or_default()), false)
                    }
                };
                from_cache &= kept;
                (unit, path, user)
            })
            .collect();
        if let Some(path) = &sources.cache
            && (dirty || !from_cache)
        {
            cache::store(path, &key, files.iter().map(|f| ("", &f.0)));
        }

        let mut map = Keymap {
            platform,
            bindings: Vec::new(),
            first: HashMap::new(),
            problems: Vec::new(),
            from_cache,
            costs: files.iter().filter_map(|(unit, path, _)| Some(unit.cost((*path)?))).collect(),
        };
        for (unit, path, user) in &files {
            let path = path.unwrap_or(Path::new(""));
            map.apply(&unit.data, path, *user);
            // Without shortcuts the editor would be unusable.
            if !*user && !path.as_os_str().is_empty() && map.bindings.is_empty() {
                if unit.stamp.is_none() {
                    let mut problem = Problem::new(0, "", ProblemKind::Unreadable, Detail::NoSuchFile);
                    problem.file = path.to_path_buf();
                    map.problems.push(problem);
                }
                map.apply(&parse(Content::Text(DEFAULT.into())), Path::new(""), false);
            }
        }
        for (i, binding) in map.bindings.iter().enumerate() {
            map.first.entry(binding.keys[0]).or_default().push(i);
        }
        map
    }

    /// Checked here rather than when parsing, so the cache cannot get around it.
    fn apply(&mut self, file: &File, path: &Path, user: bool) {
        let mut problems = file.problems.clone();
        for entry in &file.entries {
            let problem = |kind, name: &str, detail: &str| Problem::new(entry.line, name, kind, detail);
            let Some(keys) = Chord::parse_sequence(&entry.keys, self.platform) else {
                problems.push(problem(ProblemKind::BadKeys, "keys", &entry.keys));
                continue;
            };
            let text = entry.when.as_deref().unwrap_or("");
            let Some(when) = When::parse(text) else {
                problems.push(problem(ProblemKind::BadWhen, "when", text));
                continue;
            };
            if entry.unbind {
                self.bindings.retain(|b| {
                    !(b.keys == keys
                        && (entry.command.is_empty() || b.command == entry.command)
                        && (entry.when.is_none() || b.when == when))
                });
            } else if !entry.command.is_empty() {
                self.bindings.push(Binding { keys, command: entry.command.clone(), when, user });
            }
        }
        self.problems.extend(problems.into_iter().map(|p| Problem { file: path.to_path_buf(), ..p }));
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// The presets that come with the editor, the default first.
    pub fn preset_names() -> impl Iterator<Item = &'static str> {
        std::iter::once("default").chain(PRESETS.iter().map(|p| p.0))
    }

    /// What each file cost to load; the built-in presets are not files.
    pub fn costs(&self) -> &[Cost] {
        &self.costs
    }

    pub fn from_cache(&self) -> bool {
        self.from_cache
    }

    /// What the keys pressed so far mean, given which contexts are active.
    pub fn lookup(&self, pressed: &[Chord], is: impl Fn(&str) -> bool) -> Lookup<'_> {
        self.find(pressed, |when| when.holds(&is))
    }

    /// The same for a place that wants most keys for itself, such as a terminal: only
    /// bindings whose condition names it count.
    pub fn lookup_in(&self, place: &str, pressed: &[Chord], is: impl Fn(&str) -> bool) -> Lookup<'_> {
        self.find(pressed, |when| when.names(place) && when.holds(&is))
    }

    fn find(&self, pressed: &[Chord], counts: impl Fn(&When) -> bool) -> Lookup<'_> {
        let Some(indices) = pressed.first().and_then(|c| self.first.get(c)) else { return Lookup::Unbound };
        let mut exact = None;
        let mut longer = Vec::new();
        for &i in indices {
            let b = &self.bindings[i];
            if b.keys.starts_with(pressed) && counts(&b.when) {
                if b.keys.len() == pressed.len() {
                    exact = Some(i);
                } else {
                    longer.push(i);
                }
            }
        }
        // When a key is both a command and a beginning, the later binding decides.
        match exact {
            Some(i) if longer.last().is_none_or(|&l| l < i) => Lookup::Command(&self.bindings[i]),
            _ if !longer.is_empty() => Lookup::Pending(longer.iter().map(|&i| &self.bindings[i]).collect()),
            _ => Lookup::Unbound,
        }
    }

    /// The newest shortcut of a command, for menus.
    pub fn binding_for(&self, command: &str) -> Option<&Binding> {
        self.bindings.iter().rev().find(|b| b.command == command)
    }

    /// Bindings that get in each other's way.
    pub fn conflicts(&self) -> Vec<Conflict<'_>> {
        let mut out = Vec::new();
        for (i, first) in self.bindings.iter().enumerate() {
            let indices = &self.first[&first.keys[0]];
            for &j in indices.iter().filter(|&&j| j > i) {
                let second = &self.bindings[j];
                let prefix = first.keys.len() != second.keys.len();
                let n = first.keys.len().min(second.keys.len());
                if first.keys[..n] == second.keys[..n]
                    && (prefix || first.command != second.command)
                    && first.when.overlaps(&second.when)
                {
                    out.push(Conflict { first, second, prefix });
                }
            }
        }
        out
    }
}
