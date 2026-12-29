//! Display language packs.

use editor_settings::{Detail, Form, Known, Language, ProblemKind, gaps};
use std::fs;

fn known() -> [Known<'static>; 3] {
    let new = |key, english, counted| Known { key, english, counted };
    [new("Ready", "Ready", false), new("Pair", "{} of {}", false), new("Files", "{} files", true)]
}

#[test]
fn a_pack_replaces_texts_and_the_rest_stays() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let text = "language = \"pl\"\n[text]\nPair = \"{1}: {0}\"\nFiles = { one = \"jeden plik\", few = \"{} pliki\", other = \"{} pliku\", many = \"{} plików\" }\n";
    fs::write(dir.path().join("xx.toml"), text).unwrap();
    for from_cache in [false, true] {
        let loaded = Language::load("xx", dir.path(), Some(&cache), &known());
        assert_eq!((loaded.from_cache, &*loaded.problems), (from_cache, &[][..]));
        let pack = loaded.language.unwrap();
        assert_eq!((pack.text(0), pack.text(1)), (None, Some("{1}: {0}")));
        assert_eq!(pack.counted(2, 1), Some("jeden plik"));
        assert_eq!(pack.counted(2, 3), Some("{} pliki"));
        assert_eq!(pack.counted(2, 5), Some("{} plików"));
    }
}

#[test]
fn mistakes_are_reported_and_stay_english() {
    let dir = tempfile::tempdir().unwrap();
    let text =
        "[text]\nReady = 3\nReedy = \"x\"\nPair = \"{} only\"\n[text.Files]\none = \"{} {}\"\nfew = \"f\"\n";
    fs::write(dir.path().join("xx.toml"), text).unwrap();
    let loaded = Language::load("xx", dir.path(), None, &known());
    let kinds: Vec<_> = loaded.problems.iter().map(|p| (p.line, p.kind)).collect();
    use ProblemKind::*;
    assert_eq!(kinds, [(2, WrongType), (3, UnknownText), (4, BadGaps), (6, BadGaps), (0, MissingField)]);
    assert_eq!(loaded.problems[1].suggestion.as_deref(), Some("Ready"));
    let pack = loaded.language.unwrap();
    assert!((0..3).all(|n| pack.text(n).is_none() && pack.counted(n, 3).is_none()));

    for name in ["none", "../xx", ""] {
        let loaded = Language::load(name, dir.path(), None, &known());
        assert!(loaded.language.is_none());
        assert_eq!(loaded.problems[0].kind, UnknownLanguage);
        assert_eq!(loaded.problems[0].detail, Detail::from(name));
    }
    fs::write(dir.path().join("broken.toml"), "[text\n").unwrap();
    let loaded = Language::load("broken", dir.path(), None, &known());
    assert_eq!((loaded.language, loaded.problems[0].kind), (None, Syntax));
}

#[test]
fn plural_forms_and_gaps() {
    use Form::*;
    let of = |language, numbers: &[u64]| numbers.iter().map(|&n| Form::of(language, n)).collect::<Vec<_>>();
    assert_eq!(of("en", &[0, 1, 2]), [Other, One, Other]);
    assert_eq!(of("fr-CA", &[0, 1, 2]), [One, One, Other]);
    assert_eq!(of("ja", &[1, 5]), [Other, Other]);
    assert_eq!(of("ru", &[1, 2, 5, 11, 12, 21, 22]), [One, Few, Many, Many, Many, One, Few]);
    assert_eq!(of("pl", &[1, 2, 5, 12, 21, 22]), [One, Few, Many, Many, Many, Few]);
    assert_eq!(of("hr", &[1, 3, 5]), [One, Few, Other]);
    assert_eq!(of("cs", &[1, 3, 5]), [One, Few, Other]);
    assert_eq!(of("ar", &[0, 1, 2, 5, 15, 100]), [Zero, One, Two, Few, Many, Other]);
    assert_eq!((gaps("{} of {}"), gaps("{1} {0}"), gaps("{x} }{")), (Some(3), Some(3), Some(0)));
    assert_eq!(gaps("{40}"), None);
}
