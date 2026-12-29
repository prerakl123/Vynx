mod common;

use common::{age, damage, write};
use editor_settings::{
    Appearance, Chord, Color, Keymap, KeymapSources, Lookup, Platform, ProblemKind, Theme, Token, When,
};
use std::fs;
use tempfile::TempDir;

fn keys(text: &str) -> Vec<Chord> {
    Chord::parse_sequence(text, Platform::Linux).unwrap()
}

fn command<'a>(map: &'a Keymap, pressed: &str, contexts: &[&str]) -> Option<&'a str> {
    match map.lookup(&keys(pressed), |c| contexts.contains(&c)) {
        Lookup::Command(b) => Some(&b.command),
        _ => None,
    }
}

/// Whether some state of the window makes both conditions true. The keys go to one
/// place at a time, and there is one system.
fn can_meet(a: &When, b: &When) -> bool {
    const PLACES: [&str; 6] = ["editor", "list", "find", "replace", "results", "bar"];
    const STATES: [&str; 4] = ["search", "question", "asked", "completion"];
    (0..(PLACES.len() * 3) << STATES.len()).any(|n| {
        let (states, rest) = (n % (1 << STATES.len()), n >> STATES.len());
        let (place, system) = (PLACES[rest % PLACES.len()], ["linux", "windows", "mac"][rest / PLACES.len()]);
        let is = |name: &str| {
            name == place
                || name == system
                || STATES.iter().position(|s| *s == name).is_some_and(|i| states >> i & 1 == 1)
        };
        // Completions show only while typing in the editor.
        (place == "editor" || !is("completion")) && a.holds(is) && b.holds(is)
    })
}

#[test]
fn the_default_preset_is_sound() {
    for platform in [Platform::Linux, Platform::Windows, Platform::Mac] {
        let map = Keymap::load(platform, &KeymapSources::default());
        assert!(map.problems().is_empty(), "{:?}", map.problems());
        assert!(map.bindings().len() > 50);
        // Shared keys must be told apart by their conditions.
        if let Some(c) = map.conflicts().iter().find(|c| can_meet(&c.first.when, &c.second.when)) {
            panic!("{platform:?} {} {} {}", c.first.command, c.second.command, c.first.display(platform));
        }
    }
}

#[test]
fn chords_are_read_and_written() {
    let show = |text: &str, p| Chord::parse(text, p).unwrap().display(p);
    assert_eq!(show("mod+shift+p", Platform::Linux), "Ctrl+Shift+P");
    assert_eq!(show("mod+shift+p", Platform::Mac), "⇧⌘P");
    assert_eq!(show("ctrl+alt+up", Platform::Mac), "⌃⌥↑");
    assert_eq!(show("cmd+enter", Platform::Windows), "Win+Enter");
    assert_eq!(show("super+f12", Platform::Linux), "Super+F12");
    assert_eq!(show("ctrl++", Platform::Linux), "Ctrl+Plus");
    assert_eq!(show("+", Platform::Linux), "Plus");
    assert_eq!(show("Ctrl+ESC", Platform::Linux), "Ctrl+Esc");
    for bad in ["", "ctrl+", "hyper+a", "ctrl+ab", "f25", "f0", "a b c d e"] {
        assert!(Chord::parse_sequence(bad, Platform::Linux).is_none(), "{bad}");
    }
    assert_eq!(Chord::parse("A", Platform::Linux), Chord::parse("a", Platform::Linux));
    assert!(When::parse("a && !b || c").unwrap().holds(|n| n == "c"));
    assert!(!When::parse("a && !b").unwrap().holds(|_| true));
    assert!(When::parse("a &&").is_none() && When::parse("a | b").is_none() && When::parse("(a)").is_none());
}

#[test]
fn user_changes_sit_on_top() {
    let dir = TempDir::new().unwrap();
    let user = write(
        dir.path(),
        "keys.toml",
        "[[unbind]]\nkeys = \"ctrl+s\"\n\n[[bind]]\nkeys = \"mod+s\"\ncommand = \"mine.save\"\nwhen = \"editor\"\n\n\
         [[bind]]\nkeys = \"mod+w w\"\ncommand = \"mine.chord\"\n\n[[unbind]]\nkeys = \"mod+z\"\ncommand = \"other\"\n\n\
         [[bind]]\nkeys = \"hyper+x\"\ncommand = \"a\"\n[[bind]]\nkeys = \"mod+t\"\n\
         [[bind]]\nkeys = \"mod+t\"\ncommand = \"a\"\nwhen = \"((\"\n[[bind]]\nkeys = 3\ncommand = \"a\"\n\
         [[bind]]\nkeys = \"f9\"\ncommand = \"a\"\nwen = \"x\"\n[other]\n",
    );
    let sources = KeymapSources {
        user: Some(user),
        cache: Some(dir.path().join("keys.bin")),
        ..KeymapSources::default()
    };
    for _ in 0..2 {
        let map = Keymap::load(Platform::Linux, &sources);
        assert_eq!(command(&map, "ctrl+s", &[]), None);
        assert_eq!(command(&map, "ctrl+s", &["editor"]), Some("mine.save"));
        assert_eq!(command(&map, "ctrl+z", &["editor"]), Some("edit.undo"));
        // The newest binding makes `ctrl+w` a beginning rather than a command.
        let Lookup::Pending(next) = map.lookup(&keys("ctrl+w"), |_| false) else { panic!() };
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].display(Platform::Linux), "Ctrl+W W");
        assert_eq!(command(&map, "ctrl+w w", &[]), Some("mine.chord"));
        let Lookup::Pending(next) = map.lookup(&keys("ctrl+k"), |_| false) else { panic!() };
        assert!(next.len() >= 3);
        assert_eq!(command(&map, "ctrl+k ctrl+s", &[]), Some("keys.open"));
        assert_eq!(map.lookup(&keys("ctrl+k x"), |_| false), Lookup::Unbound);
        assert_eq!(map.lookup(&[], |_| false), Lookup::Unbound);
        assert_eq!(map.binding_for("mine.save").unwrap().display(Platform::Linux), "Ctrl+S");
        let prefix = map.conflicts().into_iter().find(|c| c.second.command == "mine.chord").unwrap();
        assert!(prefix.prefix && prefix.first.command == "tab.close" && prefix.second.user);
        let found: Vec<_> = map.problems().iter().map(|p| (p.kind, p.line)).collect();
        use ProblemKind::*;
        for kind in [BadKeys, BadWhen, MissingField, WrongType, UnknownField] {
            assert!(found.iter().any(|f| f.0 == kind && f.1 > 10), "{kind:?} {found:?}");
        }
        assert_eq!(found.len(), 6, "{:?}", map.problems());
    }
    assert!(Keymap::load(Platform::Linux, &sources).from_cache());
    // The cache holds what was written, so it also serves another system.
    let mac = Keymap::load(Platform::Mac, &sources);
    assert!(mac.from_cache());
    assert_eq!(mac.binding_for("mine.save").unwrap().display(Platform::Mac), "⌘S");
}

#[test]
fn a_preset_file_replaces_the_built_in_one() {
    let dir = TempDir::new().unwrap();
    let preset = write(dir.path(), "preset.toml", "bind = [{ keys = \"f1\", command = \"help\" }, 3]\n");
    let user = write(dir.path(), "keys.toml", "bind = 3\nnot toml");
    let sources = KeymapSources { preset: Some(preset), user: Some(user), ..KeymapSources::default() };
    let map = Keymap::load(Platform::Linux, &sources);
    assert_eq!(map.bindings().len(), 1);
    assert_eq!(command(&map, "f1", &[]), Some("help"));
    assert_eq!(map.problems().len(), 2, "{:?}", map.problems());
}

#[test]
fn keymap_and_theme_caches_can_be_damaged() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    let user = write(
        d,
        "keys.toml",
        "bind = [{ keys = \"f1\", command = \"help\", when = \"a\" }, { keys = \"?!\", command = \"x\" }]\n",
    );
    let theme =
        write(d, "mine.toml", "extends = \"light\"\n[colors]\n\"text.primary\" = \"#000\"\nbad = 1\n");
    age(&user, 60);
    age(&theme, 60);
    let sources =
        KeymapSources { user: Some(user), cache: Some(d.join("keys.bin")), ..KeymapSources::default() };
    let count = Keymap::load(Platform::Linux, &sources).bindings().len();
    let good = fs::read(d.join("keys.bin")).unwrap();
    damage(&d.join("keys.bin"), || {
        let map = Keymap::load(Platform::Linux, &sources);
        let _ = map.conflicts();
    });
    let map = Keymap::load(Platform::Linux, &sources);
    assert!(map.from_cache());
    assert_eq!((map.bindings().len(), map.problems().len()), (count, 1));
    fs::write(d.join("keys.bin"), &good[..good.len() / 2]).unwrap();
    assert!(!Keymap::load(Platform::Linux, &sources).from_cache());

    let cache = d.join("theme.bin");
    let expected = Theme::load("mine", Some(d), Some(&cache));
    damage(&cache, || {
        let _ = Theme::load("mine", Some(d), Some(&cache));
    });
    let loaded = Theme::load("mine", Some(d), Some(&cache));
    assert!(loaded.from_cache);
    assert_eq!(loaded.theme, expected.theme);
    assert_eq!(loaded.problems, expected.problems);
}

#[test]
fn built_in_themes_are_complete_and_readable() {
    assert_eq!(Theme::builtin_names().collect::<Vec<_>>(), ["dark", "light", "high-contrast"]);
    for name in Theme::builtin_names() {
        let loaded = Theme::load(name, None, None);
        assert!(loaded.problems.is_empty(), "{name}: {:?}", loaded.problems);
        let theme = loaded.theme;
        for &token in Token::ALL {
            assert_eq!(theme.color(token).a, 255, "{name} lacks {}", token.name());
        }
        let minimum = if name == "high-contrast" { 7.0 } else { 4.5 };
        let issues = theme.contrast_issues(minimum);
        assert!(issues.is_empty(), "{name}: {issues:?}");
        let surface = theme.color(Token::SurfacePrimary);
        // Programs write with every colour; black is a background, except on light ones.
        for &token in Token::ALL.iter().filter(|t| t.name().starts_with("terminal.")) {
            let ratio = theme.color(token).contrast(surface);
            let background = token == Token::TerminalBlack && theme.appearance == Appearance::Dark;
            assert!(background || ratio >= minimum, "{name} {}: {ratio}", token.name());
        }
        for token in [Token::CursorPrimary, Token::BorderFocus] {
            assert!(theme.color(token).contrast(surface) >= 3.0, "{name} {}", token.name());
        }
    }
    assert_eq!(Theme::load("light", None, None).theme.appearance, Appearance::Light);
}

#[test]
fn colours_and_contrast() {
    let c = |t| Color::parse(t).unwrap();
    assert_eq!(c("#fff"), c("#ffffff"));
    assert!((c("#000").contrast(c("#fff")) - 21.0).abs() < 0.01);
    assert!((c("#777777").contrast(c("#ffffff")) - 4.48).abs() < 0.01);
    assert_eq!(c("#ff000080").over(c("#000")), c("#800000"));
    for bad in ["", "#", "#12", "#12345g", "123456", "#é1", "#+1+2+3"] {
        assert_eq!(Color::parse(bad), None, "{bad}");
    }
}

#[test]
fn themes_extend_others() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    let cache = d.join("theme.bin");
    write(
        d,
        "base.toml",
        "appearance = \"light\"\n[colors.text]\nprimary = \"#111111\"\nmuted = \"#dddddd\"\n",
    );
    write(d, "mine.toml", "extends = \"base\"\n[colors.text]\nprimary = \"#222222\"\n");
    let load = |name: &str| Theme::load(name, Some(d), Some(&cache));
    let color = |t: &Theme, token| t.color(token);
    let hex = |t| Color::parse(t).unwrap();
    let light = Theme::load("light", None, None).theme;
    for round in 0..2 {
        let mine = load("mine");
        assert_eq!(mine.from_cache, round == 1);
        assert!(mine.problems.is_empty(), "{:?}", mine.problems);
        assert_eq!(mine.theme.appearance, Appearance::Light);
        assert_eq!(color(&mine.theme, Token::TextPrimary), hex("#222222"));
        assert_eq!(color(&mine.theme, Token::TextMuted), hex("#dddddd"));
        assert_eq!(color(&mine.theme, Token::SurfacePrimary), light.color(Token::SurfacePrimary));
        assert!(mine.theme.contrast_issues(4.5).iter().any(|i| i.text == Token::TextMuted));
    }
    // A change in the base is seen.
    write(d, "base.toml", "[colors.text]\nmuted = \"#333333\"\n");
    let mine = load("mine");
    assert!(!mine.from_cache);
    assert_eq!(color(&mine.theme, Token::TextMuted), hex("#333333"));
    // A user file may replace a built-in theme and still extend it.
    assert_eq!(load("light").theme, light);
    write(d, "light.toml", "extends = \"light\"\n[colors.text]\nprimary = \"#000000\"\n");
    let replaced = load("light");
    assert!(replaced.problems.is_empty(), "{:?}", replaced.problems);
    assert_eq!(color(&replaced.theme, Token::TextPrimary), hex("#000000"));
    assert_eq!(color(&replaced.theme, Token::TextMuted), light.color(Token::TextMuted));
}

#[test]
fn broken_themes_still_load() {
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    let dark = Theme::load("dark", None, None).theme;
    write(
        d,
        "bad.toml",
        "appearance = \"dim\"\nshade = 1\n[colors.text]\nprimry = \"#000\"\nmuted = \"red\"\n",
    );
    write(d, "a.toml", "extends = \"b\"\n");
    write(d, "b.toml", "extends = \"a\"\n");
    write(d, "self.toml", "extends = \"self\"\n");
    write(d, "orphan.toml", "extends = \"nowhere\"\n");
    write(d, "syntax.toml", "colors = [");
    write(d, "number.toml", "extends = 4\n");
    for i in 0..12 {
        write(d, &format!("c{i}.toml"), format!("extends = \"c{}\"\n", i + 1));
    }
    let load = |name: &str| Theme::load(name, Some(d), None);
    let bad = load("bad");
    let kinds: Vec<_> = bad.problems.iter().map(|p| p.kind).collect();
    use ProblemKind::*;
    assert_eq!(kinds, [BadChoice, UnknownField, UnknownColor, BadColor]);
    assert_eq!(bad.problems[2].suggestion.as_deref(), Some("text.primary"));
    assert_eq!(bad.problems[3].line, 5);
    assert_eq!(bad.theme.color(Token::TextMuted), dark.color(Token::TextMuted));
    for (name, kind) in [
        ("a", ThemeLoop),
        ("self", ThemeLoop),
        ("c0", ThemeLoop),
        ("orphan", UnknownTheme),
        ("missing", UnknownTheme),
        ("../bad", UnknownTheme),
        ("syntax", Syntax),
        ("number", WrongType),
    ] {
        let loaded = load(name);
        assert!(loaded.problems.iter().any(|p| p.kind == kind), "{name}: {:?}", loaded.problems);
        assert_eq!(loaded.theme.color(Token::TextPrimary), dark.color(Token::TextPrimary), "{name}");
    }
}

#[test]
fn a_missing_preset_falls_back() {
    let dir = TempDir::new().unwrap();
    let sources = KeymapSources { preset: Some(dir.path().join("none.toml")), ..KeymapSources::default() };
    let map = Keymap::load(Platform::Linux, &sources);
    assert_eq!(command(&map, "ctrl+s", &[]), Some("file.save"));
    assert_eq!(map.problems().len(), 1);
}

#[test]
fn a_place_can_keep_most_keys_for_itself() {
    let dir = TempDir::new().unwrap();
    let user = write(
        dir.path(),
        "keys.toml",
        "bind = [{ keys = \"f5\", command = \"a\" }, { keys = \"f6\", command = \"b\", when = \"!editor\" },\n\
         { keys = \"f7\", command = \"c\", when = \"editor || terminal\" }]\n",
    );
    let map = Keymap::load(Platform::Linux, &KeymapSources { user: Some(user), ..KeymapSources::default() });
    let found = |keys: &str| {
        let pressed = Chord::parse_sequence(keys, Platform::Linux).unwrap();
        match map.lookup_in("terminal", &pressed, |name| name == "terminal") {
            Lookup::Command(b) => Some(b.command.clone()),
            _ => None,
        }
    };
    for keys in ["f5", "f6", "ctrl+n", "ctrl+k", "ctrl+c", "escape"] {
        assert_eq!(found(keys), None, "{keys}");
    }
    assert_eq!(found("f7").as_deref(), Some("c"));
    assert_eq!(found("ctrl+shift+c").as_deref(), Some("edit.copy"));
    assert_eq!(found("ctrl+`").as_deref(), Some("view.terminal"));
}
