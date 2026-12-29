//! Each setting is declared once; validation, search, documentation and editor
//! completion all come from that declaration.

use crate::{Detail, ProblemKind, Value};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
    fmt::{self, Write},
};

type Text = Cow<'static, str>;

/// Where a value comes from. Later layers win.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    Default,
    Mode,
    User,
    Machine,
    Remote,
    Project,
    Folder,
    /// `[language.<id>]` sections of any file.
    Language,
}

impl Layer {
    pub const ALL: [Layer; 8] = [
        Layer::Default,
        Layer::Mode,
        Layer::User,
        Layer::Machine,
        Layer::Remote,
        Layer::Project,
        Layer::Folder,
        Layer::Language,
    ];

    pub fn name(self) -> &'static str {
        ["default", "mode", "user", "machine", "remote", "project", "folder", "language"][self as usize]
    }

    /// Whether the file belongs to the project, which someone else may have written.
    pub fn from_project(self) -> bool {
        matches!(self, Layer::Project | Layer::Folder)
    }
}

/// Which layers may set a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layers(u8);

impl Layers {
    pub const ALL: Layers = Layers(0xff);
    /// Personal choices that a project has no say in.
    pub const PERSONAL: Layers = Layers::of(&[Layer::Mode, Layer::User, Layer::Machine, Layer::Remote]);

    pub const fn of(layers: &[Layer]) -> Layers {
        let (mut bits, mut i) = (0, 0);
        while i < layers.len() {
            bits |= 1 << layers[i] as u8;
            i += 1;
        }
        Layers(bits)
    }

    pub fn contains(self, layer: Layer) -> bool {
        self.0 & (1 << layer as u8) != 0
    }
}

#[derive(Clone, Debug)]
pub enum Kind {
    Bool,
    Int { min: i64, max: i64 },
    Number { min: f64, max: f64 },
    String,
    Choice(Vec<Text>),
    StringList,
}

impl Kind {
    pub fn choice(options: &[&'static str]) -> Kind {
        Kind::Choice(options.iter().map(|&s| s.into()).collect())
    }

    /// The value in this kind's form, or what is wrong with it.
    pub(crate) fn check(&self, value: &Value) -> Result<Value, (ProblemKind, Detail)> {
        use ProblemKind::{BadChoice, OutOfRange, WrongType};
        let wrong = |expected| Err((WrongType, expected));
        let range = |least: &dyn fmt::Display, most: &dyn fmt::Display| {
            Err((OutOfRange, Detail::Range(least.to_string().into(), most.to_string().into())))
        };
        match (self, value) {
            (Kind::Bool, Value::Bool(_)) => Ok(value.clone()),
            (Kind::Bool, _) => wrong(Detail::Bool),
            (&Kind::Int { min, max }, &Value::Int(v)) if (min..=max).contains(&v) => Ok(value.clone()),
            (Kind::Int { min, max }, Value::Int(_)) => range(min, max),
            (Kind::Int { .. }, _) => wrong(Detail::WholeNumber),
            (&Kind::Number { min, max }, _) => match value.as_float() {
                // NaN is in no range.
                Some(v) if (min..=max).contains(&v) => Ok(Value::Float(v)),
                Some(_) => range(&min, &max),
                None => wrong(Detail::Number),
            },
            (Kind::String, Value::Str(_)) => Ok(value.clone()),
            (Kind::String, _) => wrong(Detail::QuotedText),
            (Kind::Choice(all), Value::Str(v)) if all.iter().any(|c| c == v) => Ok(value.clone()),
            (Kind::Choice(all), _) => Err((BadChoice, all.join(", ").into())),
            (Kind::StringList, Value::List(_)) => Ok(value.clone()),
            (Kind::StringList, _) => wrong(Detail::TextList),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Setting {
    /// Dotted name, such as `editor.tab_size`.
    pub id: Text,
    pub kind: Kind,
    pub default: Value,
    /// English description; [`Setting::key`] is used to translate it.
    pub english: Text,
    /// Everyday words people might search for.
    pub words: Text,
    pub layers: Layers,
    /// It runs programs, changes tool paths or grants permissions, so an
    /// untrusted project cannot set it, and a mode never can.
    pub needs_trust: bool,
}

impl Setting {
    pub fn new(id: impl Into<Text>, kind: Kind, default: Value, english: impl Into<Text>) -> Self {
        let (id, english) = (id.into(), english.into());
        Self { id, kind, default, english, words: "".into(), layers: Layers::ALL, needs_trust: false }
    }
    pub fn words(mut self, words: impl Into<Text>) -> Self {
        self.words = words.into();
        self
    }
    pub fn layers(mut self, layers: Layers) -> Self {
        self.layers = layers;
        self
    }
    pub fn needs_trust(mut self) -> Self {
        self.needs_trust = true;
        self
    }
    /// Translation key of the description.
    pub fn key(&self) -> std::string::String {
        format!("setting.{}", self.id)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RegisterError {
    /// Names are lower-case words joined by dots, not starting with `language.`.
    BadId(String),
    /// The name is taken, or is the group of another setting.
    Taken(String),
    BadDefault(String),
}

impl fmt::Display for RegisterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegisterError::BadId(id) => write!(f, "`{id}` is not a valid setting name"),
            RegisterError::Taken(id) => write!(f, "`{id}` clashes with an existing setting"),
            RegisterError::BadDefault(id) => write!(f, "the default of `{id}` is not valid"),
        }
    }
}

impl std::error::Error for RegisterError {}

#[derive(Clone, Default)]
pub struct Schema {
    settings: Vec<Setting>,
    ids: HashMap<Text, usize>,
    /// Names used as groups, such as `editor`.
    groups: HashSet<String>,
}

impl Schema {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, setting: Setting) -> Result<(), RegisterError> {
        let id = setting.id.clone();
        let part = |p: &str| {
            !p.is_empty() && p.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
        };
        let parts = id.split('.').count();
        if !(2..=8).contains(&parts) || !id.split('.').all(part) || id.starts_with("language.") {
            return Err(RegisterError::BadId(id.into_owned()));
        }
        let groups: Vec<&str> = id.match_indices('.').map(|(i, _)| &id[..i]).collect();
        if self.ids.contains_key(&id)
            || self.groups.contains(&*id)
            || groups.iter().any(|g| self.ids.contains_key(*g))
        {
            return Err(RegisterError::Taken(id.into_owned()));
        }
        if setting.kind.check(&setting.default).is_err() {
            return Err(RegisterError::BadDefault(id.into_owned()));
        }
        self.groups.extend(groups.iter().map(|g| (*g).to_owned()));
        self.ids.insert(setting.id.clone(), self.settings.len());
        self.settings.push(setting);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Setting> {
        self.ids.get(id).map(|&i| &self.settings[i])
    }

    /// In the order they were declared.
    pub fn settings(&self) -> &[Setting] {
        &self.settings
    }

    /// Settings matching everyday words, best first. Those matching the most words
    /// are returned.
    pub fn search(&self, query: &str) -> Vec<&Setting> {
        const FILLER: &[&str] = &["a", "an", "the", "of", "to", "my", "is", "how", "do", "i", "in", "on"];
        let query = query.to_lowercase();
        let tokens: Vec<&str> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty() && !FILLER.contains(t))
            .collect();
        let mut hits: Vec<(usize, usize, &Setting)> = Vec::new();
        for s in &self.settings {
            let texts = [(&*s.id, 4), (&*s.words, 3), (&*s.english, 1)];
            let texts = texts.map(|(t, weight)| (t.to_lowercase(), weight));
            let (mut found, mut score) = (0, 0);
            for token in &tokens {
                let best = texts.iter().filter_map(|(text, weight)| {
                    let mut words = text.split(|c: char| !c.is_alphanumeric());
                    words.any(|w| w.starts_with(token)).then_some(*weight)
                });
                if let Some(best) = best.max() {
                    found += 1;
                    score += best;
                }
            }
            if found > 0 {
                hits.push((found, score, s));
            }
        }
        let most = hits.iter().map(|h| h.0).max().unwrap_or(0);
        hits.retain(|h| h.0 == most);
        hits.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.id.cmp(&b.2.id)));
        hits.into_iter().map(|h| h.2).collect()
    }

    fn sorted(&self) -> Vec<&Setting> {
        let mut all: Vec<&Setting> = self.settings.iter().collect();
        all.sort_by(|a, b| a.id.split('.').cmp(b.id.split('.')));
        all
    }

    /// Reference documentation of every setting.
    pub fn markdown(&self) -> String {
        let mut out = String::from("# Settings\n");
        let mut group = "";
        for s in self.sorted() {
            let top = s.id.split('.').next().unwrap_or("");
            if top != group {
                group = top;
                let _ = write!(out, "\n## {top}\n");
            }
            let kind = match &s.kind {
                Kind::Bool => "true or false".to_owned(),
                Kind::Int { min, max } => format!("whole number from {min} to {max}"),
                Kind::Number { min, max } => format!("number from {min} to {max}"),
                Kind::String => "text".to_owned(),
                Kind::Choice(all) => format!("one of `{}`", all.join("`, `")),
                Kind::StringList => "list of texts".to_owned(),
            };
            let default = s.default.to_toml().map(|v| v.to_string()).unwrap_or_default();
            let _ = write!(out, "\n### `{}`\n\n{}\n\n", s.id, s.english);
            let _ = writeln!(out, "- Value: {kind}\n- Default: `{}`", default.trim());
            let layers: Vec<&str> =
                Layer::ALL[1..].iter().filter(|l| s.layers.contains(**l)).map(|l| l.name()).collect();
            let _ = writeln!(out, "- Layers: {}", layers.join(", "));
            if s.needs_trust {
                out.push_str("- A project can set this only after you trust it.\n");
            }
        }
        out
    }

    /// JSON Schema of a settings file, for completion and checking in editors.
    pub fn json_schema(&self) -> String {
        let mut root = Node::default();
        for s in &self.settings {
            s.id.split('.').fold(&mut root, |n, part| n.children.entry(part).or_default()).setting = Some(s);
        }
        let mut groups = String::new();
        root.properties(&mut groups);
        // The same settings again for each `[language.<id>]` section.
        let comma = if groups.is_empty() { "" } else { "," };
        let section = format!("{{\"type\":\"object\",\"properties\":{{{groups}}}}}");
        format!(
            "{{\"$schema\":\"http://json-schema.org/draft-07/schema#\",\"type\":\"object\",\
             \"additionalProperties\":false,\"properties\":{{{groups}{comma}\
             \"language\":{{\"type\":\"object\",\"additionalProperties\":{section}}}}}}}"
        )
    }
}

#[derive(Default)]
struct Node<'a> {
    children: BTreeMap<&'a str, Node<'a>>,
    setting: Option<&'a Setting>,
}

impl Node<'_> {
    fn properties(&self, out: &mut String) {
        for (i, (name, child)) in self.children.iter().enumerate() {
            let comma = if i > 0 { "," } else { "" };
            let _ = write!(out, "{comma}{}:", quote(name));
            child.emit(out);
        }
    }

    fn emit(&self, out: &mut String) {
        let Some(s) = self.setting else {
            out.push_str("{\"type\":\"object\",\"additionalProperties\":false,\"properties\":{");
            self.properties(out);
            out.push_str("}}");
            return;
        };
        let kind = match &s.kind {
            Kind::Bool => "\"type\":\"boolean\"".to_owned(),
            Kind::Int { min, max } => format!("\"type\":\"integer\",\"minimum\":{min},\"maximum\":{max}"),
            Kind::Number { min, max } => format!("\"type\":\"number\",\"minimum\":{min},\"maximum\":{max}"),
            Kind::String => "\"type\":\"string\"".to_owned(),
            Kind::Choice(all) => {
                let all: Vec<String> = all.iter().map(|c| quote(c)).collect();
                format!("\"enum\":[{}]", all.join(","))
            }
            Kind::StringList => "\"type\":\"array\",\"items\":{\"type\":\"string\"}".to_owned(),
        };
        let default = match &s.default {
            Value::Str(v) => quote(v),
            Value::List(v) => format!("[{}]", v.iter().map(|v| quote(v)).collect::<Vec<_>>().join(",")),
            Value::Bool(v) => v.to_string(),
            Value::Int(v) => v.to_string(),
            Value::Float(v) if v.is_finite() => v.to_string(),
            Value::Float(_) | Value::Other => "null".to_owned(),
        };
        let _ = write!(out, "{{{kind},\"default\":{default},\"description\":{}}}", quote(&s.english));
    }
}

fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
