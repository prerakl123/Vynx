//! Reading the arguments by hand, to start fast and stay small.

use crate::{Failure, Format};
use editor_engine::*;
use serde_json::Value;
use std::{ffi::OsString, fs, io::Read, path::PathBuf, result::Result};

pub const USAGE: &str = "\
usage: editor-engine [options] <command>

  read <file> [--lines A[:B] | --bytes A[:B]] [--max-bytes N]
  list [folder]
  find <query> [folder]
  search <pattern> [folder]
  replace <pattern> <replacement> [folder] [--write]
  edit <file> --expect <identity> [--edits <file>|-] [--write]
  settings get|explain <id> [--language L]
  settings list [words] [--language L]
  settings set <id> <value> [--language L] [--write]
  settings unset <id> [--language L] [--write]
  settings schema
  journals
  serve [--allow-write]

options:
  --root <folder>            nothing outside is touched (default: here)
  --json | --json-lines      one object, or results as they come
  --allow-secrets            do not withhold .env files, keys and the like
  --user-settings <file>     or EDITOR_USER_SETTINGS
  --project-settings <file>  inside the root; never trusted
  --recovery-dir <folder>    or EDITOR_RECOVERY_DIR
files:    --hidden --ignored --include <glob> --exclude <glob> --limit N
matching: --regex --case --word
Edits are a JSON array such as [{\"n\":1,\"start_line\":2,\"end_line\":2,\"text\":\"x\\n\"}].
After --, nothing is taken as an option.
";

pub struct Command {
    pub config: Config,
    /// `None` to serve.
    pub request: Option<Request>,
}

fn usage(why: impl std::fmt::Display) -> Failure {
    Failure::Engine(Error::new(Code::BadRequest).message(why))
}

#[derive(Default)]
struct Given {
    words: Vec<OsString>,
    flags: Vec<&'static str>,
    values: Vec<(&'static str, OsString)>,
}

const FLAGS: [&str; 8] =
    ["--hidden", "--ignored", "--regex", "--case", "--word", "--write", "--allow-write", "--allow-secrets"];
const VALUES: [&str; 13] = [
    "--root",
    "--lines",
    "--bytes",
    "--max-bytes",
    "--include",
    "--exclude",
    "--limit",
    "--expect",
    "--edits",
    "--language",
    "--user-settings",
    "--project-settings",
    "--recovery-dir",
];

impl Given {
    /// Takes a flag, so that what is left over can be refused.
    fn flag(&mut self, name: &str) -> bool {
        let before = self.flags.len();
        self.flags.retain(|f| *f != name);
        self.flags.len() != before
    }

    fn all(&mut self, name: &str) -> Vec<OsString> {
        let (taken, left) = std::mem::take(&mut self.values).into_iter().partition(|(n, _)| *n == name);
        self.values = left;
        let taken: Vec<(&str, OsString)> = taken;
        taken.into_iter().map(|(_, v)| v).collect()
    }

    fn value(&mut self, name: &str) -> Option<OsString> {
        self.all(name).pop()
    }

    fn text(&mut self, name: &str) -> Result<Option<String>, Failure> {
        self.value(name).map(|v| text(v, name)).transpose()
    }

    fn number(&mut self, name: &str) -> Result<Option<usize>, Failure> {
        let parse = |v: String| v.parse().map_err(|_| usage(format!("{name} needs a whole number")));
        self.text(name)?.map(parse).transpose()
    }

    fn word(&mut self, what: &str) -> Result<OsString, Failure> {
        self.next_word().ok_or_else(|| usage(format!("{what} is missing")))
    }

    fn next_word(&mut self) -> Option<OsString> {
        (!self.words.is_empty()).then(|| self.words.remove(0))
    }

    fn text_word(&mut self, what: &str) -> Result<String, Failure> {
        let word = self.word(what)?;
        text(word, what)
    }

    fn path(&mut self, what: &str) -> Result<Name, Failure> {
        Ok(Name(self.word(what)?.into()))
    }

    fn filter(&mut self) -> Result<Filter, Failure> {
        let globs = |given: &mut Self, name: &str| {
            given.all(name).into_iter().map(|v| text(v, name)).collect::<Result<Vec<_>, _>>()
        };
        Ok(Filter {
            folder: Name(self.next_word().map(PathBuf::from).unwrap_or_default()),
            hidden: self.flag("--hidden"),
            ignored: self.flag("--ignored"),
            include: globs(self, "--include")?,
            exclude: globs(self, "--exclude")?,
        })
    }

    fn matching(&mut self) -> Result<Matching, Failure> {
        Ok(Matching {
            pattern: self.text_word("the pattern")?,
            regex: self.flag("--regex"),
            case_sensitive: self.flag("--case"),
            whole_word: self.flag("--word"),
        })
    }

    fn setting(&mut self) -> Result<SettingKey, Failure> {
        Ok(SettingKey { id: self.text_word("the setting")?, language: self.text("--language")? })
    }

    fn range(&mut self) -> Result<Option<Range>, Failure> {
        let parse = |text: String, name: &str| -> Result<(u64, Option<u64>), Failure> {
            let bad = || usage(format!("{name} needs A or A:B"));
            let number = |t: &str| t.parse().map_err(|_| bad());
            Ok(match text.split_once(':') {
                None => (number(&text)?, Some(number(&text)?)),
                Some((a, "")) => (number(a)?, None),
                Some((a, b)) => (number(a)?, Some(number(b)?)),
            })
        };
        match (self.text("--lines")?, self.text("--bytes")?) {
            (None, None) => Ok(None),
            (Some(v), None) => parse(v, "--lines").map(|(from, to)| Some(Range::Lines { from, to })),
            (None, Some(v)) => parse(v, "--bytes").map(|(from, to)| Some(Range::Bytes { from, to })),
            _ => Err(usage("give --lines or --bytes, not both")),
        }
    }
}

fn text(value: OsString, what: &str) -> Result<String, Failure> {
    value.into_string().map_err(|_| usage(format!("{what} must be UTF-8")))
}

/// The edits, from a file or the input. The file is the caller's own, not one of
/// the project, so it is not confined to the root.
fn edits(from: Option<OsString>) -> Result<Vec<NumberedEdit>, Failure> {
    let limit = MAX_LINE as u64;
    let mut json = Vec::new();
    match from.filter(|f| f != "-") {
        Some(path) => fs::File::open(path)?.take(limit + 1).read_to_end(&mut json)?,
        None => std::io::stdin().lock().take(limit + 1).read_to_end(&mut json)?,
    };
    if json.len() as u64 > limit {
        return Err(Error::new(Code::TooLarge).with("limit", limit).into());
    }
    serde_json::from_slice(&json).map_err(|e| usage(format!("the edits are not valid: {e}")))
}

/// The format is returned even for bad arguments, so errors use it.
pub fn parse(args: Vec<OsString>) -> (Format, Result<Command, Failure>) {
    let mut given = Given::default();
    let mut format = Format::Text;
    let mut args = args.into_iter();
    let mut problem = None;
    while let Some(arg) = args.next() {
        let name = arg.to_str().unwrap_or_default();
        if name == "--" {
            given.words.extend(args.by_ref());
        } else if name == "--json" {
            format = Format::Json;
        } else if name == "--json-lines" {
            format = Format::Lines;
        } else if name == "--help" || name == "-h" {
            return (format, Err(Failure::Usage));
        } else if let Some(flag) = FLAGS.iter().find(|f| **f == name) {
            given.flags.push(flag);
        } else if let Some(option) = VALUES.iter().find(|v| **v == name) {
            match args.next() {
                Some(value) => given.values.push((option, value)),
                None => problem = Some(format!("{option} needs a value")),
            }
        } else if name.starts_with("--") {
            problem = Some(format!("unknown option {name}"));
        } else {
            given.words.push(arg);
        }
    }
    let command = match problem {
        Some(why) => Err(usage(why)),
        None => command(given),
    };
    (format, command)
}

fn command(mut given: Given) -> Result<Command, Failure> {
    let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut config = Config {
        root: given.value("--root").map(PathBuf::from).unwrap_or_default(),
        allow_write: given.flag("--allow-write"),
        allow_secrets: given.flag("--allow-secrets"),
        user_settings: given
            .value("--user-settings")
            .map(PathBuf::from)
            .or_else(|| env("EDITOR_USER_SETTINGS")),
        project_settings: given.value("--project-settings").map(PathBuf::from),
        recovery_dir: given.value("--recovery-dir").map(PathBuf::from).or_else(|| env("EDITOR_RECOVERY_DIR")),
    };
    let name = given.text_word("a command")?;
    // On the command line, asking to write is also allowing it.
    let mut write = |given: &mut Given| {
        let write = given.flag("--write");
        config.allow_write |= write;
        write
    };
    let request = match name.as_str() {
        "serve" => None,
        "read" => Some(Request::Read(ReadRequest {
            path: given.path("the file")?,
            range: given.range()?,
            max_bytes: given.number("--max-bytes")?,
        })),
        "list" => {
            Some(Request::List(ListRequest { limit: given.number("--limit")?, filter: given.filter()? }))
        }
        "find" => Some(Request::Find(FindRequest {
            query: given.text_word("the query")?,
            limit: given.number("--limit")?,
            filter: given.filter()?,
        })),
        "search" => Some(Request::Search(SearchRequest {
            matching: given.matching()?,
            limit: given.number("--limit")?,
            filter: given.filter()?,
        })),
        "replace" => Some(Request::Replace(ReplaceRequest {
            matching: given.matching()?,
            replacement: given.text_word("the replacement")?,
            limit: given.number("--limit")?,
            filter: given.filter()?,
            write: write(&mut given),
        })),
        "edit" => Some(Request::Edit(EditRequest {
            path: given.path("the file")?,
            identity: given.text("--expect")?.ok_or_else(|| usage("--expect is missing"))?,
            write: write(&mut given),
            edits: edits(given.value("--edits"))?,
        })),
        "journals" => Some(Request::Journals(Empty {})),
        "settings" => Some(match given.text_word("get, explain, list, set, unset or schema")?.as_str() {
            "get" => Request::SettingsGet(given.setting()?),
            "explain" => Request::SettingsExplain(given.setting()?),
            "list" => Request::SettingsList(SettingsListRequest {
                query: given.next_word().map(|w| text(w, "the words")).transpose()?.unwrap_or_default(),
                language: given.text("--language")?,
            }),
            action @ ("set" | "unset") => {
                let SettingKey { id, language } = given.setting()?;
                let value = if action == "set" {
                    let typed = given.text_word("the value")?;
                    // `2`, `true` and `["a"]` are what they look like; the rest is text.
                    let textual = editor_settings::Schema::builtin().get(&id).is_some_and(|s| {
                        matches!(s.kind, editor_settings::Kind::String | editor_settings::Kind::Choice(_))
                    });
                    match serde_json::from_str(&typed) {
                        Ok(value) if !textual => value,
                        _ => Value::String(typed),
                    }
                } else {
                    Value::Null
                };
                let write = write(&mut given);
                Request::SettingsSet(SettingsSetRequest { id, value, language, write })
            }
            "schema" => Request::SettingsSchema(Empty {}),
            other => return Err(usage(format!("unknown settings command {other}"))),
        }),
        other => return Err(usage(format!("unknown command {other}"))),
    };
    // Anything not taken by this command is a mistake, not something to ignore.
    if let Some(word) = given.next_word() {
        return Err(usage(format!("unexpected {}", word.to_string_lossy())));
    }
    let left = given.flags.first().copied().or(given.values.first().map(|v| v.0));
    if let Some(option) = left {
        return Err(usage(format!("{option} does not apply here")));
    }
    Ok(Command { config, request })
}
