//! Display language packs: the texts of the program in another language, as data only.
//!
//! ```toml
//! language = "pl"            # decides which plural form a number takes
//! [text]
//! Ready = "Gotowe"
//! Position = "Wiersz {}, kolumna {}"
//! [text.Matches]             # a text chosen by a number can have forms
//! one = "{} wynik"
//! few = "{} wyniki"
//! many = "{} wyników"
//! other = "{} wyniku"
//! ```
//!
//! `{}` marks where a value goes; `{0}`, `{1}` and so on put the values in another order.
//! Whatever a pack leaves out stays English.

use crate::{
    Cost, Detail, Problem, ProblemKind, Value,
    cache::{self, Unit, Writer},
    problem::nearest,
    settings::{Entry, File, parse},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Misspelt names that get a suggestion; more would mean that the file is something else.
const SUGGESTIONS: usize = 8;

/// A text of the program that a pack may replace.
#[derive(Clone, Copy)]
pub struct Known<'a> {
    pub key: &'a str,
    pub english: &'a str,
    /// A number decides its wording, so a pack may give plural forms.
    pub counted: bool,
}

/// The plural categories of the Unicode CLDR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl Form {
    fn from_name(name: &str) -> Option<Form> {
        use Form::*;
        let all =
            [("zero", Zero), ("one", One), ("two", Two), ("few", Few), ("many", Many), ("other", Other)];
        all.into_iter().find(|f| f.0 == name).map(|f| f.1)
    }

    /// The form for a whole number in a language, by the CLDR's rules for the families
    /// that cover the common languages. An unknown one counts like English.
    pub fn of(language: &str, n: u64) -> Form {
        use Form::*;
        let (ten, hundred) = (n % 10, n % 100);
        match language.split(['-', '_']).next().unwrap_or_default() {
            "ja" | "zh" | "ko" | "vi" | "th" | "id" | "ms" => Other,
            "fr" | "pt" | "hi" | "bn" | "fa" if n <= 1 => One,
            "fr" | "pt" | "hi" | "bn" | "fa" => Other,
            "ru" | "uk" | "be" | "sr" | "hr" | "bs" => match (ten, hundred) {
                (1, h) if h != 11 => One,
                (2..=4, h) if !(12..=14).contains(&h) => Few,
                // The South Slavic ones have no "many".
                _ if matches!(language.get(..2), Some("sr" | "hr" | "bs")) => Other,
                _ => Many,
            },
            "pl" => match (ten, hundred) {
                _ if n == 1 => One,
                (2..=4, h) if !(12..=14).contains(&h) => Few,
                _ => Many,
            },
            "cs" | "sk" => match n {
                1 => One,
                2..=4 => Few,
                _ => Other,
            },
            "ro" => match n {
                1 => One,
                0 => Few,
                _ if (1..=19).contains(&hundred) => Few,
                _ => Other,
            },
            "he" => match n {
                1 => One,
                2 => Two,
                _ => Other,
            },
            "ar" => match (n, hundred) {
                (0, _) => Zero,
                (1, _) => One,
                (2, _) => Two,
                (_, 3..=10) => Few,
                (_, 11..=99) => Many,
                _ => Other,
            },
            _ if n == 1 => One,
            _ => Other,
        }
    }
}

/// The places for values in a text, one bit each; `None` if there are too many.
pub fn gaps(text: &str) -> Option<u32> {
    let (mut all, mut next, mut rest) = (0, 0, text);
    while let Some(open) = rest.find('{') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('}') else { break };
        let n = match &rest[..close] {
            "" => {
                next += 1;
                next - 1
            }
            number => match number.parse::<u32>() {
                Ok(n) => n,
                // Braces around anything else are just braces.
                Err(_) => continue,
            },
        };
        all |= 1u32.checked_shl(n)?;
        rest = &rest[close + 1..];
    }
    Some(all)
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Phrase {
    /// Used when there are no forms, and as "other".
    text: Option<String>,
    forms: Vec<(Form, String)>,
}

/// The texts of one pack, in the order of the [`Known`] ones it was loaded with.
#[derive(Clone, Debug, PartialEq)]
pub struct Language {
    pub name: String,
    /// The language tag that decides the plural forms.
    tag: String,
    texts: Vec<Phrase>,
}

impl Language {
    /// The replacement of the `n`th known text.
    pub fn text(&self, n: usize) -> Option<&str> {
        self.texts.get(n)?.text.as_deref()
    }

    /// The replacement of the `n`th known text for this number.
    pub fn counted(&self, n: usize, count: u64) -> Option<&str> {
        let phrase = self.texts.get(n)?;
        let wanted = Form::of(&self.tag, count);
        let form = phrase.forms.iter().find(|f| f.0 == wanted);
        form.map(|f| f.1.as_str()).or(phrase.text.as_deref())
    }
}

pub struct LoadedLanguage {
    /// `None` when there is no such pack, or nothing in it could be read.
    pub language: Option<Language>,
    pub problems: Vec<Problem>,
    pub from_cache: bool,
    /// Files looked for, including missing ones.
    pub costs: Vec<Cost>,
}

/// A name is a file name, never a path.
fn pack_path(name: &str, dir: &Path) -> Option<PathBuf> {
    let plain = !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'));
    plain.then(|| dir.join(format!("{name}.toml")))
}

impl Language {
    /// Loads `<dir>/<name>.toml`. Never fails: what cannot be used is reported and
    /// stays English.
    pub fn load(name: &str, dir: &Path, cache_path: Option<&Path>, known: &[Known]) -> LoadedLanguage {
        let missing = || Problem::new(0, "", ProblemKind::UnknownLanguage, name);
        let mut out =
            LoadedLanguage { language: None, problems: Vec::new(), from_cache: false, costs: Vec::new() };
        let Some(path) = pack_path(name, dir) else {
            out.problems.push(missing());
            return out;
        };
        let mut key = Writer::default();
        key.str("language");
        key.bytes(path.as_os_str().as_encoded_bytes());
        let key = key.into_bytes();
        let cached = cache_path.and_then(|c| cache::load::<File>(c, &key));
        let old = cached.and_then(|c| c.into_iter().next()).map(|c| c.1);
        let mut dirty = false;
        let (unit, kept) = Unit::reuse(old, &path, &mut dirty, parse);
        out.from_cache = kept;
        out.costs.push(unit.cost(&path));
        if let Some(cache) = cache_path
            && (dirty || !kept)
        {
            cache::store(cache, &key, std::iter::once(("", &unit)));
        }
        if unit.stamp.is_none() {
            out.problems.push(missing());
            return out;
        }
        // Checked here rather than when parsing, so the cache cannot get around it.
        let (language, mut problems) = check(name, &unit.data.entries, known);
        problems.splice(0..0, unit.data.problems.iter().cloned());
        out.language = unit.data.problems.is_empty().then_some(language);
        out.problems.extend(problems.into_iter().map(|p| Problem { file: path.clone(), ..p }));
        out
    }
}

fn check(name: &str, entries: &[Entry], known: &[Known]) -> (Language, Vec<Problem>) {
    let numbers: HashMap<&str, usize> = known.iter().enumerate().map(|(n, k)| (k.key, n)).collect();
    let mut language =
        Language { name: name.into(), tag: name.into(), texts: vec![Phrase::default(); known.len()] };
    let mut problems = Vec::new();
    let mut unknown = 0;
    for entry in entries {
        let problem = |kind, detail: Detail| Problem::new(entry.line, &*entry.name, kind, detail);
        let Value::Str(value) = &entry.value else {
            problems.push(problem(ProblemKind::WrongType, Detail::QuotedText));
            continue;
        };
        if entry.name == "language" {
            language.tag = value.to_ascii_lowercase();
            continue;
        }
        // `text.Key`, or `text.Key.form`.
        let mut parts = entry.name.split('.');
        let (table, key, form) = (parts.next(), parts.next(), parts.next());
        let n = key.filter(|_| table == Some("text") && parts.next().is_none()).and_then(|k| numbers.get(k));
        let form = form.map(Form::from_name);
        let (Some(&n), false) = (n, form == Some(None)) else {
            let kind =
                if table == Some("text") { ProblemKind::UnknownText } else { ProblemKind::UnknownField };
            let mut p = problem(kind, Detail::None);
            if unknown < SUGGESTIONS && kind == ProblemKind::UnknownText {
                unknown += 1;
                p.suggestion = nearest(key.unwrap_or_default(), known.iter().map(|k| k.key));
            }
            problems.push(p);
            continue;
        };
        let form = form.flatten();
        if form.is_some() && !known[n].counted {
            problems.push(problem(ProblemKind::UnknownField, Detail::None));
            continue;
        }
        let wanted = gaps(known[n].english).unwrap_or(0);
        // A form may leave a value out, as in "one file".
        let fits =
            gaps(value).is_some_and(|got| if form.is_some() { got & !wanted == 0 } else { got == wanted });
        if !fits {
            problems.push(problem(ProblemKind::BadGaps, known[n].english.into()));
            continue;
        }
        let phrase = &mut language.texts[n];
        match form {
            Some(Form::Other) | None => phrase.text = Some(value.clone()),
            Some(form) => phrase.forms.push((form, value.clone())),
        }
    }
    // Without "other" some numbers would have no words.
    for (phrase, known) in language.texts.iter_mut().zip(known) {
        if phrase.text.is_none() && !phrase.forms.is_empty() {
            phrase.forms.clear();
            let name = format!("text.{}", known.key);
            problems.push(Problem::new(0, name, ProblemKind::MissingField, "other"));
        }
    }
    (language, problems)
}
