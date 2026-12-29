//! Settings, and the list of unsaved work left by crashes.

use crate::{Code, Engine, Error, Name, Result};
use editor_settings::{Context, Kind, Schema, Setting, Settings, Sources, Value};
use editor_text::Recovery;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::{fs, path::PathBuf, time::UNIX_EPOCH};

/// Which setting, and for what.
#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub struct SettingKey {
    pub id: String,
    pub language: Option<String>,
}

#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub struct SettingsListRequest {
    /// Everyday words; every setting if empty.
    pub query: String,
    pub language: Option<String>,
}

/// `value` of `null` removes the user's value.
/// ```json
/// {"id":"editor.tab_size","value":2,"write":true}
/// ```
#[derive(Deserialize, Serialize, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub struct SettingsSetRequest {
    pub id: String,
    pub value: Json,
    pub language: Option<String>,
    pub write: bool,
}

/// ```json
/// {"id":"editor.tab_size","value":4,"layer":"default","problems":[]}
/// ```
#[derive(Serialize, Debug)]
pub struct SettingResponse {
    pub id: String,
    pub value: Json,
    /// Where the value comes from.
    pub layer: &'static str,
    /// What is wrong with the settings files.
    pub problems: Vec<String>,
}

/// ```json
/// {"id":"editor.tab_size","value":2,"winner":"user","problems":[],
///  "layers":[{"layer":"user","value":2,"file":"/c/settings.toml","line":1}]}
/// ```
#[derive(Serialize, Debug)]
pub struct ExplainResponse {
    pub id: String,
    pub value: Json,
    pub winner: &'static str,
    /// Only layers that have a value, lowest first.
    pub layers: Vec<LayerEntry>,
    pub problems: Vec<String>,
}

#[derive(Serialize, Debug)]
pub struct LayerEntry {
    pub layer: &'static str,
    pub value: Json,
    pub file: Option<Name>,
    pub line: u32,
}

/// ```json
/// {"settings":[{"id":"editor.tab_size","value":4,"default":4,"type":"integer",
///   "description":"Columns that a tab takes up.","needs_trust":false}],"problems":[]}
/// ```
#[derive(Serialize, Debug)]
pub struct SettingsListResponse {
    pub settings: Vec<SettingEntry>,
    pub problems: Vec<String>,
}

#[derive(Serialize, Debug)]
pub struct SettingEntry {
    pub id: String,
    pub value: Json,
    pub default: Json,
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    pub description: String,
    pub needs_trust: bool,
}

/// ```json
/// {"id":"editor.tab_size","value":2,"written":true,"changed":["editor.tab_size"]}
/// ```
#[derive(Serialize, Debug)]
pub struct SettingsSetResponse {
    pub id: String,
    pub value: Json,
    pub written: bool,
    /// Settings whose value is now different.
    pub changed: Vec<String>,
}

/// ```json
/// {"schema":{"$schema":"http://json-schema.org/draft-07/schema#","type":"object"}}
/// ```
#[derive(Serialize, Debug)]
pub struct SchemaResponse {
    pub schema: Json,
}

/// Unsaved work of files under the root. What it holds is never shown.
/// ```json
/// {"journals":[{"path":"src/a.rs","modified":1798500000}],"elsewhere":0}
/// ```
#[derive(Serialize, Debug, Default)]
pub struct JournalsResponse {
    pub journals: Vec<JournalEntry>,
    /// Journals of files outside the root, or never saved.
    pub elsewhere: usize,
}

#[derive(Serialize, Debug)]
pub struct JournalEntry {
    pub path: Name,
    /// Seconds since 1970.
    pub modified: Option<u64>,
}

fn json_of(value: &Value) -> Json {
    match value {
        Value::Bool(v) => json!(v),
        Value::Int(v) => json!(v),
        Value::Float(v) => json!(v),
        Value::Str(v) => json!(v),
        Value::List(v) => json!(v),
        Value::Other => Json::Null,
    }
}

fn value_of(json: &Json) -> Option<Value> {
    Some(match json {
        Json::Bool(v) => Value::Bool(*v),
        Json::Number(n) => {
            n.as_i64().map_or_else(|| n.as_f64().map(Value::Float), |v| Some(Value::Int(v)))?
        }
        Json::String(v) => Value::Str(v.clone()),
        Json::Array(a) => {
            Value::List(a.iter().map(|v| v.as_str().map(str::to_owned)).collect::<Option<_>>()?)
        }
        _ => return None,
    })
}

fn kind_name(kind: &Kind) -> &'static str {
    match kind {
        Kind::Bool => "boolean",
        Kind::Int { .. } => "integer",
        Kind::Number { .. } => "number",
        Kind::String => "string",
        Kind::Choice(_) => "choice",
        Kind::StringList => "list",
    }
}

impl Engine {
    /// The project's settings are never trusted: the request cannot say otherwise.
    fn load_settings(&self) -> Result<Settings> {
        let project = match &self.config.project_settings {
            Some(path) => Some(crate::guard::resolve(&self.root, path)?.full),
            None => None,
        };
        let sources = Sources { user: self.config.user_settings.clone(), project, ..Sources::default() };
        Ok(Settings::load(Schema::builtin(), sources, false))
    }

    fn known<'a>(settings: &'a Settings, id: &str) -> Result<&'a Setting> {
        settings.schema().get(id).ok_or_else(|| Error::new(Code::UnknownSetting).with("id", id))
    }

    pub fn settings_get(&self, key: &SettingKey) -> Result<SettingResponse> {
        let explained = self.settings_explain(key)?;
        let ExplainResponse { id, value, winner, problems, .. } = explained;
        Ok(SettingResponse { id, value, layer: winner, problems })
    }

    pub fn settings_explain(&self, key: &SettingKey) -> Result<ExplainResponse> {
        let settings = self.load_settings()?;
        Self::known(&settings, &key.id)?;
        let context = Context { language: key.language.as_deref(), path: None };
        let found = settings.explain(&key.id, context).ok_or_else(|| Error::new(Code::Internal))?;
        let layers = found.layers.into_iter().filter_map(|l| {
            let value = json_of(&l.value?);
            Some(LayerEntry { layer: l.layer.name(), value, file: l.file.map(Name), line: l.line })
        });
        Ok(ExplainResponse {
            id: key.id.clone(),
            value: json_of(&found.value),
            winner: found.winner.name(),
            layers: layers.collect(),
            problems: settings.problems().iter().map(ToString::to_string).collect(),
        })
    }

    pub fn settings_list(&self, request: &SettingsListRequest) -> Result<SettingsListResponse> {
        let settings = self.load_settings()?;
        let schema = settings.schema();
        let chosen: Vec<&Setting> = if request.query.is_empty() {
            schema.settings().iter().collect()
        } else {
            schema.search(&request.query)
        };
        let context = Context { language: request.language.as_deref(), path: None };
        let entries = chosen.into_iter().map(|s| SettingEntry {
            id: s.id.to_string(),
            value: json_of(settings.get(&s.id, context).unwrap_or(&s.default)),
            default: json_of(&s.default),
            kind: kind_name(&s.kind),
            choices: match &s.kind {
                Kind::Choice(all) => all.iter().map(|c| c.to_string()).collect(),
                _ => Vec::new(),
            },
            description: s.english.to_string(),
            needs_trust: s.needs_trust,
        });
        let entries = entries.collect();
        let problems = settings.problems().iter().map(ToString::to_string).collect();
        Ok(SettingsListResponse { settings: entries, problems })
    }

    pub fn settings_set(&self, request: &SettingsSetRequest) -> Result<SettingsSetResponse> {
        self.may_write(request.write)?;
        let mut settings = self.load_settings()?;
        let setting = Self::known(&settings, &request.id)?;
        // These run programs, so an agent must not choose them for the user.
        if setting.needs_trust {
            return Err(Error::new(Code::NeedsTrust).with("id", &request.id));
        }
        let invalid = || Error::new(Code::InvalidValue).with("id", &request.id);
        let value = match &request.value {
            Json::Null => None,
            json => Some(value_of(json).ok_or_else(invalid)?),
        };
        let changed = if request.write {
            settings.set(&request.id, value, request.language.as_deref())?
        } else {
            Vec::new()
        };
        Ok(SettingsSetResponse {
            id: request.id.clone(),
            value: request.value.clone(),
            written: request.write,
            changed,
        })
    }

    pub fn settings_schema(&self) -> Result<SchemaResponse> {
        let schema = serde_json::from_str(&Schema::builtin().json_schema())
            .map_err(|e| Error::new(Code::Internal).message(e))?;
        Ok(SchemaResponse { schema })
    }

    pub fn journals(&self) -> Result<JournalsResponse> {
        let Some(dir) = &self.config.recovery_dir else {
            return Err(Error::new(Code::NotConfigured).message("no recovery folder was given"));
        };
        // Opening would create the folder.
        if matches!(fs::metadata(dir), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            return Ok(JournalsResponse::default());
        }
        let mut reply = JournalsResponse::default();
        for pending in Recovery::open(dir)?.pending()? {
            let original: Option<PathBuf> = pending.original.clone();
            // The folder is followed, as the file itself may be gone.
            let relative = original.and_then(|path| {
                let folder = fs::canonicalize(path.parent()?).ok()?;
                Some(folder.strip_prefix(&self.root).ok()?.join(path.file_name()?))
            });
            match relative {
                Some(path) => reply.journals.push(JournalEntry {
                    path: Name(path),
                    modified: pending
                        .modified
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|t| t.as_secs()),
                }),
                None => reply.elsewhere += 1,
            }
        }
        Ok(reply)
    }
}
