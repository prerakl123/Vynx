mod common;

use common::{age, damage, write};
use editor_settings::{
    Context, Error, Kind, Layer, Layers, ProblemKind, RegisterError, Schema, Setting, Settings, Sources,
    Value,
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

fn sources(dir: &Path) -> Sources {
    let p = |name: &str| Some(dir.join(name));
    Sources {
        mode: p("mode.toml"),
        user: p("user.toml"),
        machine: p("machine.toml"),
        remote: p("remote.toml"),
        project: p("project/settings.toml"),
        folders: vec![
            (dir.join("project/src"), dir.join("project/src/settings.toml")),
            (dir.join("project/src/deep"), dir.join("project/src/deep/settings.toml")),
        ],
        cache: p("cache/settings.bin"),
    }
}

fn load(sources: &Sources, trusted: bool) -> Settings {
    Settings::load(Schema::builtin(), sources.clone(), trusted)
}

fn int(settings: &Settings, context: Context) -> i64 {
    settings.get("editor.tab_size", context).unwrap().as_int().unwrap()
}

#[test]
fn nothing_configured_gives_defaults() {
    let dir = TempDir::new().unwrap();
    let settings = load(&sources(dir.path()), false);
    assert!(settings.problems().is_empty());
    assert_eq!(int(&settings, Context::default()), 4);
    assert_eq!(settings.get("editor.nothing", Context::default()), None);
    // Absent files are cached too, and creating one is noticed.
    assert!(load(&sources(dir.path()), false).from_cache());
    write(dir.path(), "user.toml", "editor.tab_size = 2\n");
    let settings = load(&sources(dir.path()), false);
    assert!(!settings.from_cache());
    assert_eq!(int(&settings, Context::default()), 2);
}

#[test]
fn later_layers_win() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    let sources = sources(d);
    let files = ["mode.toml", "user.toml", "machine.toml", "remote.toml", "project/settings.toml"];
    let inside = d.join("project/src/main.rs");
    let deep = d.join("project/src/deep/a.rs");
    for (i, file) in files.iter().enumerate() {
        write(d, file, format!("[editor]\ntab_size = {}\n", i + 5));
        assert_eq!(int(&load(&sources, false), Context::default()), i as i64 + 5);
    }
    write(d, "project/src/settings.toml", "editor.tab_size = 10\n");
    write(d, "project/src/deep/settings.toml", "editor.tab_size = 11\n");
    // A language section of a lower file still beats plain values of higher ones.
    write(d, "user.toml", "editor.tab_size = 6\n[language.rust]\neditor.tab_size = 2\n");
    let settings = load(&sources, false);
    let at = |language, path: &Path| int(&settings, Context { language, path: Some(path) });
    assert_eq!(int(&settings, Context::default()), 9);
    assert_eq!(at(None, &inside), 10);
    assert_eq!(at(None, &deep), 11);
    assert_eq!(at(Some("rust"), &deep), 2);
    assert_eq!(at(Some("python"), &inside), 10);

    let why = settings.explain("editor.tab_size", Context { language: Some("rust"), path: Some(&deep) });
    let why = why.unwrap();
    assert_eq!(why.winner, Layer::Language);
    assert_eq!(why.value, Value::Int(2));
    let values: Vec<_> = why.layers.iter().map(|l| l.value.as_ref().and_then(Value::as_int)).collect();
    assert_eq!(values, [4, 5, 6, 7, 8, 9, 11, 2].map(Some));
    let user = &why.layers[Layer::Language as usize];
    assert_eq!((user.file.as_deref(), user.line), (Some(d.join("user.toml").as_path()), 3));
    assert!(settings.problems().is_empty(), "{:?}", settings.problems());
}

#[test]
fn bad_values_are_reported_and_skipped() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    write(d, "user.toml", "[editor]\ntab_size = 8\nfont_size = 20\nline_numbers = \"off\"\n");
    write(
        d,
        "machine.toml",
        "[editor]\ntab_size = 99\nfont_size = nan\nline_numbers = \"relativ\"\ninsert_spaces = 1\n\
         tab_sise = 2\nfont_family = 1979-05-27\n",
    );
    write(d, "remote.toml", "editor.tab_size = \n");
    write(d, "project/settings.toml", "[editor]\nfont_size = 30\n");
    write(d, "mode.toml", [0xff, 0xfe, 0x00]);
    fs::create_dir(d.join("folder")).unwrap();
    let mut sources = sources(d);
    sources.folders = vec![(d.to_path_buf(), d.join("folder"))];
    // Twice: the second time from the cache.
    for _ in 0..2 {
        let settings = load(&sources, true);
        assert_eq!(int(&settings, Context::default()), 8);
        let get = |id| settings.get(id, Context::default()).unwrap().clone();
        assert_eq!(get("editor.font_size"), Value::Float(20.0));
        assert_eq!(get("editor.line_numbers"), Value::Str("off".into()));
        assert_eq!(get("editor.insert_spaces"), Value::Bool(true));
        let problems = settings.problems();
        let find = |file: &str, name: &str| {
            let found = problems.iter().find(|p| p.file.ends_with(file) && p.name == name);
            found.unwrap_or_else(|| panic!("{file} {name}: {problems:#?}"))
        };
        assert_eq!(find("machine.toml", "editor.tab_size").kind, ProblemKind::OutOfRange);
        assert_eq!(find("machine.toml", "editor.tab_size").line, 2);
        assert_eq!(find("machine.toml", "editor.font_size").kind, ProblemKind::OutOfRange);
        let choice = find("machine.toml", "editor.line_numbers");
        assert_eq!(choice.suggestion.as_deref(), Some("relative"));
        assert_eq!(find("machine.toml", "editor.insert_spaces").kind, ProblemKind::WrongType);
        assert_eq!(find("machine.toml", "editor.font_family").kind, ProblemKind::WrongType);
        let typo = find("machine.toml", "editor.tab_sise");
        assert_eq!(typo.suggestion.as_deref(), Some("editor.tab_size"));
        let text = typo.to_string();
        assert!(
            text.contains("machine.toml:6: `editor.tab_sise`") && text.contains("did you mean"),
            "{text}"
        );
        assert_eq!((find("remote.toml", "").kind, find("remote.toml", "").line), (ProblemKind::Syntax, 1));
        assert_eq!(find("project/settings.toml", "editor.font_size").kind, ProblemKind::NotAllowedHere);
        assert_eq!(find("mode.toml", "").kind, ProblemKind::Unreadable);
        assert_eq!(find("folder", "").kind, ProblemKind::Unreadable);
    }
}

#[test]
fn a_project_needs_trust_to_run_programs() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    write(d, "user.toml", "terminal.shell = \"mine\"\n");
    write(d, "mode.toml", "terminal.shell = \"mode\"\n");
    write(
        d,
        "project/settings.toml",
        "terminal.shell = \"evil\"\n[language.rust]\nterminal.shell = \"e2\"\n",
    );
    write(d, "project/src/settings.toml", "terminal.shell = \"evil3\"\n");
    let inside = d.join("project/src/a.rs");
    let context = Context { language: Some("rust"), path: Some(&inside) };
    let mut settings = load(&sources(d), false);
    let shell = |s: &Settings| s.get("terminal.shell", context).unwrap().as_str().unwrap().to_owned();
    assert_eq!(shell(&settings), "mine");
    let blocked = settings.problems();
    assert_eq!(blocked.iter().filter(|p| p.kind == ProblemKind::NeedsTrust).count(), 3);
    assert!(blocked.iter().any(|p| p.kind == ProblemKind::NotAllowedHere && p.file.ends_with("mode.toml")));
    assert_eq!(settings.set_trusted(true), ["terminal.shell"]);
    assert_eq!(shell(&settings), "e2");
    assert_eq!(settings.set_trusted(false), ["terminal.shell"]);
    assert_eq!(shell(&settings), "mine");
    // Trust is not remembered by the cache.
    assert_eq!(shell(&load(&sources(d), true)), "e2");
    let again = load(&sources(d), false);
    assert!(again.from_cache());
    assert_eq!(shell(&again), "mine");
}

#[test]
fn a_damaged_cache_is_ignored() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    write(d, "user.toml", "editor.tab_size = 8\nbad = [\"a\"]\nappearance.theme = \"light\"\n");
    write(
        d,
        "machine.toml",
        "editor.font_size = 12.5\nx.y = 1979-01-01\n[language.c]\neditor.tab_size = 3\n",
    );
    write(d, "remote.toml", "nonsense");
    for file in ["user.toml", "machine.toml", "remote.toml"] {
        age(&d.join(file), 60);
    }
    let sources = sources(d);
    let cache = sources.cache.clone().unwrap();
    let first = load(&sources, true);
    let expected = first.problems();
    let same = |s: &Settings| {
        assert_eq!(int(s, Context::default()), 8);
        assert_eq!(int(s, Context { language: Some("c"), path: None }), 3);
        assert_eq!(s.problems(), expected);
    };
    let good = fs::read(&cache).unwrap();
    // A flip with a repaired checksum may change a cached value, which is allowed
    // (the file is the user's own), but must never crash.
    let mut wrong = 0;
    damage(&cache, || {
        let settings = load(&sources, true);
        let _ = settings.problems();
        if fs::read(&cache).unwrap() == good {
            same(&settings);
        } else {
            wrong += 1;
        }
    });
    same(&load(&sources, true));
    // Without a repaired checksum the cache is rebuilt exactly.
    for end in [0, 3, good.len() / 2, good.len() - 1] {
        fs::write(&cache, &good[..end]).unwrap();
        let settings = load(&sources, true);
        assert!(!settings.from_cache());
        same(&settings);
        assert_eq!(fs::read(&cache).unwrap(), good);
    }
    // Another version, with a valid checksum.
    let mut other = good.clone();
    other[4] += 1;
    let body = other.len() - 4;
    let crc = crc32fast::hash(&other[..body]).to_le_bytes();
    other[body..].copy_from_slice(&crc);
    fs::write(&cache, other).unwrap();
    let settings = load(&sources, true);
    assert!(!settings.from_cache());
    same(&settings);
    assert!(wrong > 0);
}

#[test]
fn an_unusable_cache_place_does_no_harm() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    write(d, "user.toml", "editor.tab_size = 8\n");
    let mut sources = sources(d);
    fs::create_dir(d.join("adir")).unwrap();
    for cache in [d.join("adir"), d.join("user.toml/under/cache")] {
        sources.cache = Some(cache);
        assert_eq!(int(&load(&sources, false), Context::default()), 8);
    }
    sources.cache = None;
    assert_eq!(int(&load(&sources, false), Context::default()), 8);
}

#[test]
fn a_change_within_the_same_instant_is_noticed() {
    let dir = TempDir::new().unwrap();
    let path = write(dir.path(), "user.toml", "editor.tab_size = 2\n");
    let sources = sources(dir.path());
    let time = fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(int(&load(&sources, false), Context::default()), 2);
    // Same size and same time.
    fs::write(&path, "editor.tab_size = 3\n").unwrap();
    fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
    assert_eq!(int(&load(&sources, false), Context::default()), 3);
}

#[test]
fn setting_a_value_keeps_the_file() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    let text = "# Mine\n\n[editor]\n# wide\ntab_size = 8   # tabs\nfont_family = 'A B' # font\n\n[cursor]\nblink = false\n";
    let path = write(d, "user.toml", text);
    let mut settings = load(&sources(d), false);
    let read = || fs::read_to_string(&path).unwrap();

    assert_eq!(settings.set("editor.tab_size", Some(Value::Int(2)), None).unwrap(), ["editor.tab_size"]);
    assert_eq!(read(), text.replace("= 8   #", "= 2   #"));
    assert!(settings.set("editor.tab_size", Some(Value::Int(2)), None).unwrap().is_empty());

    // New key in an existing table, new table, and a language section.
    settings.set("editor.insert_spaces", Some(Value::Bool(false)), None).unwrap();
    settings.set("motion.enabled", Some(Value::Bool(false)), None).unwrap();
    settings.set("editor.tab_size", Some(Value::Int(3)), Some("rust")).unwrap();
    let now = read();
    assert!(now.starts_with("# Mine\n\n[editor]\n# wide\ntab_size = 2   # tabs\n"), "{now}");
    assert!(now.contains("insert_spaces = false") && now.contains("[motion]\nenabled = false"), "{now}");
    assert!(now.contains("[language.rust.editor]\ntab_size = 3"), "{now}");
    assert_eq!(int(&settings, Context { language: Some("rust"), path: None }), 3);

    // Removing keeps the comment above.
    assert_eq!(settings.set("editor.tab_size", None, None).unwrap(), ["editor.tab_size"]);
    assert!(read().contains("# wide\nfont_family = 'A B' # font\n"), "{}", read());
    assert_eq!(int(&settings, Context::default()), 4);
    assert!(settings.problems().is_empty());
    assert_eq!(int(&load(&sources(d), false), Context { language: Some("rust"), path: None }), 3);
}

#[test]
fn setting_works_with_every_layout() {
    for text in [
        "editor.tab_size = 8\neditor.font_size = 10\n",
        "editor = { tab_size = 8, font_size = 10 }\n",
        "[editor]\ntab_size = 8\nfont_size = 10",
        "\"editor\".\"tab_size\" = 8\neditor.font_size = 10\n",
        "\u{feff}[editor]\r\ntab_size = 8\r\nfont_size = 10\r\n",
        "editor = { font_size = 10 }\n",
        "[editor.other]\nx = 1\n[cursor]\nblink = true\n",
        "",
    ] {
        let dir = TempDir::new().unwrap();
        let path = write(dir.path(), "user.toml", text);
        let mut settings = load(&sources(dir.path()), false);
        settings
            .set("editor.tab_size", Some(Value::Int(2)), None)
            .unwrap_or_else(|e| panic!("{text:?}: {e}"));
        assert_eq!(int(&settings, Context::default()), 2, "{text:?}");
        let now = fs::read_to_string(&path).unwrap();
        if text.contains("\r\n") {
            assert!(now.starts_with('\u{feff}') && !now.replace("\r\n", "").contains('\n'), "{now:?}");
        }
        settings.set("editor.tab_size", None, None).unwrap_or_else(|e| panic!("{text:?}: {e}"));
        assert_eq!(int(&settings, Context::default()), 4, "{text:?}");
        if text.contains("font_size") {
            let size = settings.get("editor.font_size", Context::default()).unwrap();
            assert_eq!(size, &Value::Float(10.0), "{text:?}");
        }
    }
}

#[test]
fn setting_refuses_what_it_cannot_do_safely() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    let path = write(d, "user.toml", "editor = 3\n");
    let mut settings = load(&sources(d), false);
    let two = || Some(Value::Int(2));
    assert!(matches!(settings.set("editor.tab_size", two(), None), Err(Error::NotEditable)));
    assert!(matches!(settings.set("editor.nothing", two(), None), Err(Error::UnknownSetting)));
    assert!(matches!(settings.set("editor.tab_size", Some(Value::Int(0)), None), Err(Error::InvalidValue)));
    assert!(matches!(settings.set("editor.tab_size", two(), Some("a.b")), Err(Error::InvalidValue)));
    assert_eq!(fs::read_to_string(&path).unwrap(), "editor = 3\n");
    fs::write(&path, "broken = [").unwrap();
    assert!(matches!(settings.set("editor.tab_size", two(), None), Err(Error::NotEditable)));
    assert_eq!(fs::read_to_string(&path).unwrap(), "broken = [");
    let mut without = Settings::load(Schema::builtin(), Sources::default(), false);
    assert!(matches!(without.set("editor.tab_size", two(), None), Err(Error::NoUserFile)));
}

#[cfg(unix)]
#[test]
fn a_linked_user_file_stays_linked() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    let real = write(d, "dotfiles/settings.toml", "editor.tab_size = 8\n");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    symlink("dotfiles/settings.toml", d.join("user.toml")).unwrap();
    let mut settings = load(&sources(d), false);
    settings.set("editor.tab_size", Some(Value::Int(2)), None).unwrap();
    assert!(fs::symlink_metadata(d.join("user.toml")).unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&real).unwrap(), "editor.tab_size = 2\n");
    assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o640);

    // A link to a file that does not exist yet.
    fs::remove_file(&real).unwrap();
    settings.set("editor.tab_size", Some(Value::Int(3)), None).unwrap();
    assert!(fs::symlink_metadata(d.join("user.toml")).unwrap().is_symlink());
    assert!(real.exists());

    fs::set_permissions(&real, fs::Permissions::from_mode(0o400)).unwrap();
    assert!(settings.set("editor.tab_size", Some(Value::Int(5)), None).is_err());
    assert_eq!(int(&load(&sources(d), false), Context::default()), 3);
}

#[test]
fn reload_returns_only_what_changed() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    write(d, "user.toml", "editor.tab_size = 8\ncursor.width = 3\n");
    write(d, "machine.toml", "cursor.width = 4\n");
    let mut settings = load(&sources(d), false);
    // Hidden by a higher layer, or equal to what applied before: no change.
    write(d, "user.toml", "editor.tab_size = 8\ncursor.width = 5\ncursor.blink = true\n");
    assert!(settings.reload().is_empty());
    write(d, "user.toml", "editor.tab_size = 8\n[language.go]\neditor.insert_spaces = false\n");
    assert_eq!(settings.reload(), ["editor.insert_spaces"]);
    write(d, "project/src/settings.toml", "editor.tab_size = 2\n");
    assert_eq!(settings.reload(), ["editor.tab_size"]);
}

#[test]
fn components_add_settings_later() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    write(d, "user.toml", "[lint]\nlevel = 3\nignore = [\"a\", \"b\"]\n");
    let mut settings = load(&sources(d), false);
    assert_eq!(settings.problems().len(), 2);
    let new = |id: &'static str, kind, default| Setting::new(id, kind, default, "Linting.");
    settings
        .register([
            new("lint.level", Kind::Int { min: 0, max: 5 }, Value::Int(1)),
            new("lint.ignore", Kind::StringList, Value::List(Vec::new())),
        ])
        .unwrap();
    assert!(settings.problems().is_empty());
    assert_eq!(settings.get("lint.level", Context::default()), Some(&Value::Int(3)));
    assert_eq!(settings.get("lint.ignore", Context::default()).unwrap().as_list().unwrap(), ["a", "b"]);

    let mut schema = Schema::builtin();
    let mut add = |id: &'static str, default| schema.register(new(id, Kind::Bool, default));
    let yes = || Value::Bool(true);
    assert_eq!(add("editor.tab_size", yes()), Err(RegisterError::Taken("editor.tab_size".into())));
    assert_eq!(add("editor.tab_size.more", yes()), Err(RegisterError::Taken("editor.tab_size.more".into())));
    for bad in ["plain", "Editor.x", "a..b", "language.rust", "a.b c"] {
        assert!(matches!(add(bad, yes()), Err(RegisterError::BadId(_))), "{bad}");
    }
    assert_eq!(add("a.b", Value::Int(1)), Err(RegisterError::BadDefault("a.b".into())));
    assert!(add("a.b.c", yes()).is_ok());
    assert_eq!(add("a.b", yes()), Err(RegisterError::Taken("a.b".into())));
}

#[test]
fn schema_search_documentation_and_completion() {
    let schema = Schema::builtin();
    // Every declaration was accepted.
    assert_eq!(schema.settings().len(), 22);
    let first = |query| schema.search(query).first().map(|s| &*s.id);
    assert_eq!(first("make the text bigger"), Some("editor.font_size"));
    assert_eq!(first("tab width"), Some("editor.tab_size"));
    assert_eq!(first("caret flash"), Some("cursor.blink"));
    assert_eq!(first("dark mode"), Some("appearance.theme"));
    assert_eq!(first("shortcuts"), Some("keys.preset"));
    assert_eq!(first("auto save"), Some("files.autosave"));
    assert!(schema.search("zzz").is_empty() && schema.search("").is_empty());

    let docs = schema.markdown();
    for s in schema.settings() {
        assert!(docs.contains(&format!("### `{}`", s.id)), "{}", s.id);
        assert_eq!(s.key(), format!("setting.{}", s.id));
    }
    assert!(docs.contains("- Value: whole number from 1 to 16\n- Default: `4`"), "{docs}");
    assert!(docs.contains("only after you trust"));

    let json = schema.json_schema();
    assert!(json.contains("\"tab_size\":{\"type\":\"integer\",\"minimum\":1,\"maximum\":16,\"default\":4,"));
    assert!(json.contains("\"language\":{\"type\":\"object\",\"additionalProperties\":{"));
    assert_balanced(&json);
    assert_balanced(&Schema::new().json_schema());
    let limited = Setting::new("a.b", Kind::Bool, Value::Bool(true), "q\"\\\n").layers(Layers::PERSONAL);
    let mut schema = Schema::new();
    schema.register(limited).unwrap();
    assert!(schema.json_schema().contains(r#""q\"\\\u000a""#));
}

/// A rough check that the JSON nests correctly.
fn assert_balanced(json: &str) {
    let (mut depth, mut quoted, mut escaped, mut last) = (Vec::new(), false, false, ' ');
    for c in json.chars() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '"' => quoted = true,
            '{' | '[' => depth.push(c),
            '}' | ']' => assert_eq!(depth.pop(), Some(if c == '}' { '{' } else { '[' }), "{json}"),
            _ => {}
        }
        assert!(!(last == ',' && matches!(c, ',' | '}' | ']')) && !(last == '{' && c == ','), "{json}");
        last = c;
    }
    assert!(depth.is_empty() && !quoted, "{json}");
}

#[test]
fn no_input_file_causes_a_panic() {
    let dir = TempDir::new().unwrap();
    let path: PathBuf = dir.path().join("user.toml");
    let mut sources = sources(dir.path());
    sources.cache = None;
    let deep_dots = format!("{}a = 1", "a.".repeat(200_000));
    let deep_header = format!("[{}a]\nx = 1", "a.".repeat(200_000));
    let spread = (0..5000).map(|i| format!("[{}b{i}]\n", "a.".repeat(60))).collect::<String>();
    let mut cases: Vec<Vec<u8>> = [
        format!("a = {}", "[".repeat(100_000)),
        format!("a = {}", "{a=".repeat(100_000)),
        deep_dots,
        deep_header,
        spread,
        // Dotted names inside inline tables multiply the parser's own limits.
        {
            let name = "a.".repeat(78);
            let inner = format!("{{{name}a=").repeat(78);
            format!("[{name}a]\n{name}a={inner}1{}", "}".repeat(78))
        },
        format!("# {}\nx = [\n{}\n]\n", ".".repeat(500), "1.5, ".repeat(500)),
        "[[editor]]\ntab_size = 1\n[[editor]]\n".into(),
        "[language]\nrust = 1\n[language.go]\n".into(),
        "editor.tab_size = 99999999999999999999".into(),
        "a = 1\n".repeat(3),
        " ".repeat(2 << 20),
    ]
    .map(String::into_bytes)
    .into();
    let sample = "# c\n[editor]\ntab_size = 4\nfont_family = \"é\\u0041\"\nx = [ \"a\", ]\n\
                  [language.rust]\neditor = { tab_size = 2 }\n";
    let mut random = common::Random(7);
    for end in 0..sample.len() {
        cases.push(sample.as_bytes()[..end].to_vec());
    }
    for _ in 0..2000 {
        let mut bad = sample.as_bytes().to_vec();
        for _ in 0..1 + random.below(5) {
            let at = random.below(bad.len());
            const NOISE: &[u8] = b"[]{}.=\"'#\n\\ 1a\xc3\r,";
            bad[at] = NOISE[random.below(NOISE.len())];
        }
        cases.push(bad);
    }
    for case in cases {
        fs::write(&path, &case).unwrap();
        let mut settings = load(&sources, true);
        let _ = settings.problems();
        let _ = settings.set("editor.tab_size", Some(Value::Int(3)), None);
        let _ = settings.set("editor.tab_size", None, None);
        let _ = settings.set("editor.tab_size", Some(Value::Int(3)), Some("rust"));
    }
}
