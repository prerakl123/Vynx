//! Load-time measurements for the budget runner: `list`, `prepare <ID> <dir>`,
//! `run <ID> <dir>`. Each ID works in its own folder under `<dir>`.

use editor_settings::{
    Keymap, KeymapSources, Kind, Known, Language, Platform, Schema, Setting, Settings, Sources, Theme, Token,
    Value,
};
use std::{
    error::Error,
    fmt::Write,
    fs,
    hint::black_box,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant, SystemTime},
};

const IDS: [&str; 6] = ["L-01", "L-02", "L-03", "L-04", "L-05", "L-15"];
/// Texts of the program, with room to grow: the window has about 280.
const TEXTS: usize = 600;
/// Component settings, as if a number of components were installed.
const EXTRA: usize = 160;
/// The setting changed live; only the user and mode layers hold it.
const LIVE: &str = "cursor.width";

type Outcome<T> = Result<T, Box<dyn Error>>;

fn check(ok: bool, what: &str) -> Outcome<()> {
    if ok { Ok(()) } else { Err(what.into()) }
}

fn name(i: usize) -> String {
    format!("component.c{}.option_{}", i / 8, i % 8)
}

fn components() -> Vec<Setting> {
    let setting = |i| Setting::new(name(i), Kind::Int { min: 0, max: 1000 }, Value::Int(1), "An option.");
    (0..EXTRA).map(setting).collect()
}

fn sources(dir: &Path) -> Sources {
    let path = |name: &str| Some(dir.join(name));
    Sources {
        mode: path("mode.toml"),
        user: path("user.toml"),
        machine: path("machine.toml"),
        remote: path("remote.toml"),
        project: path("project/settings.toml"),
        folders: ["project/src", "project/src/deep"]
            .iter()
            .map(|f| (dir.join(f), dir.join(f).join("settings.toml")))
            .collect(),
        cache: path("cache/settings.bin"),
    }
}

/// Writes a file and dates it in the past, like one that was not just edited.
fn write(path: &Path, text: &str) -> Outcome<()> {
    fs::create_dir_all(path.parent().ok_or("no folder")?)?;
    fs::write(path, text)?;
    let past = SystemTime::now() - Duration::from_secs(60);
    fs::File::options().write(true).open(path)?.set_modified(past)?;
    Ok(())
}

/// A settings file with `count` component values and some ordinary ones.
fn layer(start: usize, count: usize, personal: bool, language: Option<&str>) -> Outcome<String> {
    let mut out = String::from("# Settings\n");
    for i in (start..start + count).map(|i| i % EXTRA) {
        writeln!(out, "{} = {i}", name(i))?;
    }
    out.push_str("\n[editor]\ntab_size = 4\ninsert_spaces = true  # spaces\n");
    if personal {
        out.push_str("font_family = \"monospace\"\nfont_size = 14.5\n\n[motion]\nenabled = true\n");
    }
    out.push_str("\n[files]\ntrailing_newline = true\n");
    if let Some(language) = language {
        write!(out, "\n[language.{language}]\neditor.tab_size = 2\neditor.insert_spaces = false\n")?;
        for i in (start..start + 10).map(|i| i % EXTRA) {
            writeln!(out, "{} = {i}", name(i))?;
        }
    }
    Ok(out)
}

fn load_settings(dir: &Path, components: Vec<Setting>) -> Outcome<Settings> {
    let mut schema = Schema::builtin();
    for setting in components {
        schema.register(setting)?;
    }
    Ok(Settings::load(schema, sources(dir), true))
}

fn keymap_sources(dir: &Path) -> KeymapSources {
    KeymapSources {
        // The preset with the most of its own, so that the measure covers one.
        name: "emacs".into(),
        user: Some(dir.join("keys.toml")),
        cache: Some(dir.join("cache/keys.bin")),
        ..KeymapSources::default()
    }
}

/// Keys and English texts, as a program would declare them; every eighth is counted.
fn texts() -> Vec<(String, String)> {
    (0..TEXTS).map(|i| (format!("SomeText{i}"), format!("Some words about {{}} and number {i}"))).collect()
}

fn known(texts: &[(String, String)]) -> Vec<Known<'_>> {
    let all = texts.iter().enumerate();
    all.map(|(i, (key, english))| Known { key, english, counted: i % 8 == 0 }).collect()
}

fn load_language(dir: &Path, texts: &[(String, String)]) -> editor_settings::LoadedLanguage {
    Language::load("xx", dir, Some(&dir.join("cache/language.bin")), &known(texts))
}

fn prepare(id: &str, dir: &Path) -> Outcome<()> {
    let _ = fs::remove_dir_all(dir.join("cache"));
    match id {
        "L-01" | "L-02" | "L-03" => {
            let s = sources(dir);
            let user = layer(1, 110, true, Some("rust"))? + "\n[cursor]\nwidth = 2\n";
            let files = [
                (s.mode, layer(0, 40, true, None)?),
                (s.user, user),
                (s.machine, layer(30, 40, true, None)?),
                (s.remote, layer(60, 30, true, Some("python"))?),
                (s.project, layer(90, 50, false, Some("rust"))?),
            ];
            for (path, text) in files {
                write(&path.ok_or("no path")?, &text)?;
            }
            for (i, (_, path)) in s.folders.iter().enumerate() {
                write(path, &layer(120 + i * 15, 20, false, None)?)?;
            }
            let settings = load_settings(dir, components())?;
            let problems = settings.problems();
            check(problems.is_empty(), &format!("the prepared settings have problems: {problems:#?}"))?;
        }
        "L-04" => {
            let mut text = String::from("# My shortcuts\n[[unbind]]\nkeys = \"mod+q\"\n");
            for i in 0..120 {
                let key = char::from(b'a' + (i % 26) as u8);
                let first = ["mod+k", "mod+m", "alt+m", "mod+alt+k", "mod+shift+m"][i / 26];
                write!(text, "\n[[bind]]\nkeys = \"{first} {key}\"\ncommand = \"user.command_{i}\"\n")?;
                text.push_str("when = \"editor && !readonly\"\n");
            }
            write(&dir.join("keys.toml"), &text)?;
            let map = Keymap::load(Platform::current(), &keymap_sources(dir));
            check(map.problems().is_empty(), "the prepared keymap has problems")?;
        }
        "L-05" => {
            let base = Theme::load("dark", None, None).theme;
            let mut text = String::from("extends = \"dark\"\n[colors]\n");
            for &token in Token::ALL {
                let c = base.color(token);
                writeln!(text, "\"{}\" = \"#{:02x}{:02x}{:02x}\"", token.name(), c.r, c.g, c.b)?;
            }
            write(&dir.join("mine.toml"), &text)?;
            let loaded = Theme::load("mine", Some(dir), Some(&dir.join("cache/theme.bin")));
            check(loaded.problems.is_empty(), "the prepared theme has problems")?;
        }
        "L-15" => {
            let texts = texts();
            let mut pack = String::from("language = \"pl\"\n[text]\n");
            for (i, (key, _)) in texts.iter().enumerate() {
                let text = format!("Jakieś dłuższe słowa o {{}} i liczbie {i}, żeby było więcej");
                if i % 8 == 0 {
                    writeln!(pack, "{key} = {{ one = \"{text}\", few = \"{text}\", other = \"{text}\" }}")?;
                } else {
                    writeln!(pack, "{key} = \"{text}\"")?;
                }
            }
            write(&dir.join("xx.toml"), &pack)?;
            let loaded = load_language(dir, &texts);
            check(loaded.language.is_some() && loaded.problems.is_empty(), "the pack has problems")?;
        }
        _ => return Err("unknown id".into()),
    }
    Ok(())
}

fn run(id: &str, dir: &Path) -> Outcome<u128> {
    let extra = components();
    Ok(match id {
        "L-01" | "L-02" => {
            let rebuild = id == "L-02";
            if rebuild {
                let _ = fs::remove_file(dir.join("cache/settings.bin"));
            }
            let start = Instant::now();
            let settings = black_box(load_settings(dir, extra)?);
            let time = start.elapsed();
            check(settings.from_cache() != rebuild, "the cache was not used as expected")?;
            check(settings.problems().is_empty(), "problems")?;
            time.as_nanos()
        }
        "L-03" => {
            let mut settings = load_settings(dir, extra)?;
            let old = settings.get(LIVE, Default::default()).and_then(Value::as_int).ok_or("no value")?;
            let new = Value::Int(if old == 2 { 3 } else { 2 });
            let start = Instant::now();
            let changed = black_box(settings.set(LIVE, Some(new), None)?);
            let time = start.elapsed();
            check(changed == [LIVE], "the change was not applied")?;
            time.as_nanos()
        }
        "L-04" => {
            let sources = keymap_sources(dir);
            let start = Instant::now();
            let map = black_box(Keymap::load(Platform::current(), &sources));
            let time = start.elapsed();
            check(map.from_cache() && map.problems().is_empty(), "the keymap did not load from cache")?;
            time.as_nanos()
        }
        "L-05" => {
            let cache = dir.join("cache/theme.bin");
            let start = Instant::now();
            let loaded = black_box(Theme::load("mine", Some(dir), Some(&cache)));
            let time = start.elapsed();
            check(loaded.from_cache && loaded.problems.is_empty(), "the theme did not load from cache")?;
            time.as_nanos()
        }
        "L-15" => {
            let texts = texts();
            let start = Instant::now();
            let loaded = black_box(load_language(dir, &texts));
            let time = start.elapsed();
            check(loaded.from_cache && loaded.problems.is_empty(), "the pack did not load from cache")?;
            time.as_nanos()
        }
        _ => return Err("unknown id".into()),
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let folder = |dir: &str, id: &str| PathBuf::from(dir).join(id);
    let result = match args[..] {
        ["list"] => {
            println!("{}", IDS.join("\n"));
            Ok(())
        }
        ["prepare", id, dir] if IDS.contains(&id) => prepare(id, &folder(dir, id)),
        ["run", id, dir] if IDS.contains(&id) => run(id, &folder(dir, id)).map(|ns| println!("{id} {ns}")),
        _ => Err("usage: list | prepare <ID> <dir> | run <ID> <dir>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
