use editor_search::{Cancel, Error, Finder, Frecency};

fn finder(items: &[&str]) -> Finder {
    let mut finder = Finder::new(3);
    items.iter().for_each(|i| {
        finder.push(i);
    });
    finder
}

fn best<'a>(items: &[&'a str], query: &str) -> Vec<&'a str> {
    let found = finder(items).search(query, 10, &Cancel::default()).unwrap();
    found.into_iter().map(|m| items[m.index]).collect()
}

#[test]
fn prefers_the_places_people_mean() {
    // Word starts and camelCase humps beat letters in the middle.
    assert_eq!(best(&["abfxxbx", "foo_bar"], "fb")[0], "foo_bar");
    assert_eq!(best(&["offbeat", "FooBar"], "fb")[0], "FooBar");
    // The file name beats folder names.
    assert_eq!(best(&["main/other.rs", "other/main.rs"], "main")[0], "other/main.rs");
    // Letters next to each other beat scattered ones.
    assert_eq!(best(&["t_e_x_t", "text"], "text")[0], "text");
    // Equal matches: shorter first, then by name, however they were added.
    assert_eq!(best(&["b/x.rs", "a/x.rs", "x.rs"], "x"), ["x.rs", "a/x.rs", "b/x.rs"]);
}

#[test]
fn smart_case_words_and_positions() {
    assert_eq!(best(&["foobar", "fooBar"], "fB"), ["fooBar"]);
    assert_eq!(best(&["foobar", "FooBar"], "fb").len(), 2);
    assert_eq!(best(&["Open File", "Close File"], "file open"), ["Open File"]);
    assert_eq!(best(&["abc"], "abcd"), Vec::<&str>::new());
    let found = finder(&["src/editor/view.rs"]).search("edvi", 5, &Cancel::default()).unwrap();
    assert_eq!(found[0].positions, [4, 5, 11, 12]);
}

#[test]
fn text_beyond_ascii() {
    let items = ["Überblick/Ärger.rs", "日本語/テスト.md", "plain.rs"];
    let mut f = finder(&items);
    let cancel = Cancel::default();
    for (query, item, letters) in
        [("üä", 0, "ÜÄ"), ("Är", 0, "Är"), ("テス", 1, "テス"), ("日md", 1, "日md"), ("rs ä", 0, "Ärs")]
    {
        let found = f.search(query, 5, &cancel).unwrap();
        assert_eq!(found[0].index, item, "{query}");
        let matched: String =
            found[0].positions.iter().map(|&p| items[item][p..].chars().next().unwrap()).collect();
        assert_eq!(matched, letters, "{query}");
    }
    assert!(f.search("é", 5, &cancel).unwrap().is_empty());
}

/// Typing, deleting and retyping must give what a fresh search gives.
#[test]
fn incremental_results_equal_fresh_ones() {
    let words = ["src", "view", "Editor", "é", "_", "/", "test", "a", ".rs", " "];
    let mut seed = 3u64;
    let mut random = |below: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 33) as usize % below
    };
    let items: Vec<String> =
        (0..20_000).map(|_| (0..random(8)).map(|_| words[random(words.len())]).collect()).collect();
    let fresh = |threads| {
        let mut f = Finder::new(threads);
        items.iter().for_each(|i| {
            f.push(i);
        });
        f
    };
    let mut typed = fresh(4);
    let cancel = Cancel::default();
    let mut query = String::new();
    for step in 0..60 {
        match random(5) {
            0 => {
                query.pop();
            }
            _ if query.len() > 12 => query.clear(),
            _ => query.push(['s', 'r', 'c', 'e', 'E', 'é', ' ', 't', '/'][random(9)]),
        }
        let incremental = typed.search(&query, 20, &cancel).unwrap();
        assert_eq!(incremental, fresh(1).search(&query, 20, &cancel).unwrap(), "step {step}: {query:?}");
    }
}

#[test]
fn odd_input_does_not_panic() {
    let long = "ab/".repeat(5000);
    let mut f = finder(&["", "/", &long, "İstanbul", "ǅ"]);
    let cancel = Cancel::default();
    for query in ["", " ", "a", "ab", "İ", "i", "ǅ", &"a".repeat(500), "\0"] {
        for found in f.search(query, 3, &cancel).unwrap() {
            let item = f.item(found.index).unwrap();
            assert!(found.positions.iter().all(|&p| item.is_char_boundary(p) && p < item.len()));
        }
    }
    assert!(f.search("a", 0, &cancel).unwrap().is_empty());
    assert_eq!(f.item(99), None);
    cancel.cancel();
    assert!(matches!(f.search("zz", 3, &cancel), Err(Error::Cancelled)));
}

#[test]
fn chosen_items_rise_and_are_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/recent");
    let now = 1_000_000_000;
    let mut store = Frecency::load(&path);
    store.record("b/config.rs", now);
    store.record("b/config.rs", now);
    store.record("with\ttab", now - 90_000);
    store.record("line\nbreak", now);
    store.save().unwrap();
    let store = Frecency::load(&path);
    assert_eq!(store.boost("b/config.rs", now), 20);
    assert_eq!(store.boost("with\ttab", now), 8);
    assert_eq!(store.boost("line\nbreak", now), 0);

    let items = ["a/config.rs", "b/config.rs"];
    let mut f = finder(&items);
    let cancel = Cancel::default();
    assert_eq!(f.search("config", 5, &cancel).unwrap()[0].index, 0);
    f.set_boosts(&store, now);
    assert_eq!(f.search("config", 5, &cancel).unwrap()[0].index, 1);
    assert_eq!(f.search("", 5, &cancel).unwrap()[0].index, 1);
}

#[test]
fn damaged_store_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recent");
    for bad in [
        &b""[..],
        b"\xff\xfe\x00",
        b"frecency 9\n1\t2\tk\n",
        b"frecency 1\nx\ty\n\n1\t\t\n99999999999999999999\t1\tk",
    ] {
        std::fs::write(&path, bad).unwrap();
        let mut store = Frecency::load(&path);
        assert_eq!(store.boost("k", 5), 0);
        store.record("k", 5);
        store.save().unwrap();
        assert!(Frecency::load(&path).boost("k", 5) > 0);
    }
    std::fs::write(&path, b"frecency 1\ngarbage\n3\t5\tk\n4\t5").unwrap();
    assert!(Frecency::load(&path).boost("k", 5) > 0);
    // A folder in the way is neither read nor overwritten.
    let mut store = Frecency::load(dir.path());
    store.record("k", 1);
    assert!(store.save().is_err());
}

#[test]
fn a_short_list_is_the_start_of_the_whole_ranking() {
    let words = ["src", "view", "Editor", "_", "/", "test", "a", ".rs", "9", "-", "é"];
    let mut seed = 11u64;
    let mut random = |below: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 33) as usize % below
    };
    let mut finder = Finder::new(2);
    for _ in 0..12_000 {
        finder.push(&(0..random(9)).map(|_| words[random(words.len())]).collect::<String>());
    }
    let cancel = Cancel::default();
    for query in
        ["s", "sr", "src", "srcedview", "E", "Ed", "e9", "a a", "t-", "/v", "é", "_a.rs", "ttt", "sE"]
    {
        // Not incremental, so that both look at every item.
        let mut search = |limit| {
            finder.search("zzz", 0, &cancel).unwrap();
            finder.search(query, limit, &cancel).unwrap()
        };
        let whole = search(usize::MAX);
        for limit in [0, 1, 7, 50] {
            assert_eq!(search(limit), whole[..limit.min(whole.len())], "{query} {limit}");
        }
    }
}
