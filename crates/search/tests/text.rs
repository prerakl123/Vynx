use editor_search::{Cancel, Count, Error, Pattern, Query};
use editor_text::{Document, Edit, EditKind, Recovery, Text};
use std::{ops::ControlFlow, ops::Range, time::Instant};

fn pattern(source: &str, regex: bool) -> Pattern {
    Pattern::new(&Query { pattern: source.into(), regex, case_sensitive: true, whole_word: false }).unwrap()
}

fn all(pattern: &Pattern, text: &Text) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    pattern
        .batches(text, 100, &Cancel::default(), |batch| {
            found.extend(batch);
            ControlFlow::Continue(())
        })
        .unwrap();
    found
}

fn reference(source: &str, bytes: &[u8]) -> Vec<Range<usize>> {
    let re = regex::bytes::RegexBuilder::new(source).multi_line(true).crlf(true).build().unwrap();
    re.find_iter(bytes).map(|m| m.range()).collect()
}

/// A file large enough to be read from disk, with edits that split its pieces.
#[test]
fn paged_file_with_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big");
    let mut content = Vec::new();
    let mut n = 0;
    while content.len() < 6_000_000 {
        content.extend_from_slice(format!("line {n} héllo wörld needle{}\n", n % 10).as_bytes());
        // Some very long lines and some bytes that are not UTF-8.
        if n % 30_000 == 0 {
            content.extend(std::iter::repeat_n(b'x', 200_000));
            content.extend_from_slice(b"needle\xff\xfe needle\n");
        }
        n += 1;
    }
    std::fs::write(&path, &content).unwrap();
    let recovery = Recovery::open(dir.path().join("recovery")).unwrap();
    let mut document = Document::open(&path, &recovery).unwrap();
    let mut edits = Vec::new();
    // Around block edges, where pieces end.
    for block in 1..200 {
        let mut at = block * 16 * 1024 - 3;
        while !document.text().is_char_boundary(at).unwrap() {
            at += 1;
        }
        edits.push(Edit::new(at..at, "needle7\né"));
    }
    document.edit(edits, EditKind::Step).unwrap();
    let text = document.text().clone();
    let bytes = text.bytes(0..text.len()).unwrap();
    for (source, regex) in [
        ("needle7", false),
        ("wörld needle3\nline", false),
        (r"x+needle", true),
        (r"^line \d+7 h.llo", true),
        (r"e3\s+line", true),
    ] {
        let expected =
            reference(&if regex { source.to_string() } else { source.replace('\n', "\r?\n") }, &bytes);
        assert!(!expected.is_empty(), "{source}");
        let pattern = pattern(source, regex);
        assert_eq!(all(&pattern, &text), expected, "{source}");
        let cancel = Cancel::default();
        let middle = expected.len() / 2;
        let here = expected[middle].clone();
        let next = pattern.next(&text, here.clone(), &cancel).unwrap().unwrap();
        assert_eq!((next.range, next.wrapped), (expected[middle + 1].clone(), false));
        let previous = pattern.previous(&text, here, &cancel).unwrap().unwrap();
        assert_eq!((previous.range, previous.wrapped), (expected[middle - 1].clone(), false));
        let wrapped = pattern.next(&text, expected.last().unwrap().clone(), &cancel).unwrap().unwrap();
        assert_eq!((wrapped.range, wrapped.wrapped), (expected[0].clone(), true));
        let wrapped = pattern.previous(&text, expected[0].clone(), &cancel).unwrap().unwrap();
        assert_eq!((wrapped.range, wrapped.wrapped), (expected.last().unwrap().clone(), true));
    }
    document.discard();
}

#[test]
fn replaces_with_groups_through_the_buffer() {
    let mut buffer = editor_text::Buffer::default();
    buffer.edit(vec![Edit::new(0..0, "let a = 1;\r\nlet bé = 22;\r\n")], EditKind::Step).unwrap();
    let p = pattern(r"let (\S+) = (?P<v>\d+);$", true);
    let cancel = Cancel::default();
    let edits = p.replace_all(buffer.text(), "const $1: u32 = ${v}; $$", 10, &cancel).unwrap();
    let second = all(&p, buffer.text())[1].clone();
    let one = p.replacement(buffer.text(), second, "$v", &cancel).unwrap().unwrap();
    assert_eq!(one.text, "22");
    assert!(p.replacement(buffer.text(), 1..3, "$v", &cancel).unwrap().is_none());
    buffer.edit(edits, EditKind::Step).unwrap();
    let text = buffer.text();
    assert_eq!(text.string(0..text.len()).unwrap(), "const a: u32 = 1; $\r\nconst bé: u32 = 22; $\r\n");
    // A plain search replaces literally.
    let edits = pattern("u32", false).replace_all(text, "$1", 10, &cancel).unwrap();
    assert_eq!(edits.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["$1", "$1"]);
    assert!(matches!(pattern("u32", false).replace_all(text, "", 1, &cancel), Err(Error::TooMany)));
}

#[test]
fn options_counting_and_cancelling() {
    let text = Text::from("Foo foo food _foo foo-bar -x a-x");
    let query = |pattern: &str, case_sensitive, whole_word| {
        Pattern::new(&Query { pattern: pattern.into(), regex: false, case_sensitive, whole_word }).unwrap()
    };
    let cancel = Cancel::default();
    let count = |p: &Pattern| p.count(&text, 100, &cancel).unwrap().matches;
    assert_eq!(count(&query("foo", true, false)), 4);
    assert_eq!(count(&query("foo", false, false)), 5);
    assert_eq!(count(&query("foo", false, true)), 3);
    assert_eq!(count(&query("-x", false, true)), 1);
    assert_eq!(query("o", true, false).count(&text, 3, &cancel).unwrap(), Count { matches: 3, capped: true });
    // Whole word looks for another way to match, not just the first.
    let either = Pattern::new(&Query {
        pattern: "foo|food".into(),
        regex: true,
        case_sensitive: true,
        whole_word: true,
    });
    assert!(all(&either.unwrap(), &text).contains(&(8..12)));
    cancel.cancel();
    assert!(matches!(query("o", true, false).count(&text, 9, &cancel), Err(Error::Cancelled)));
    for bad in ["", "(", "a)|(b", r"\w{9999999}"] {
        let query = Query { pattern: bad.into(), regex: true, whole_word: true, case_sensitive: false };
        assert!(matches!(Pattern::new(&query), Err(Error::Pattern(_))), "{bad}");
    }
}

#[test]
fn bytes_that_are_not_utf8() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("f"), b"a\xff\x80b \xc3 ab\xf0\x9f").unwrap();
    let recovery = Recovery::open(dir.path().join("recovery")).unwrap();
    let document = Document::open(dir.path().join("f"), &recovery).unwrap();
    assert_eq!(all(&pattern("b", false), document.text()), [3..4, 8..9]);
    assert_eq!(all(&pattern(".", true), document.text()).len(), 6);
    let raw = pattern(r"(?-u)(\xff)", true);
    let cancel = Cancel::default();
    assert!(matches!(raw.replace_all(document.text(), "$1", 9, &cancel), Err(Error::NotUtf8)));
}

/// Would take for ever with a backtracking engine.
#[test]
fn no_catastrophic_patterns() {
    let text = Text::from(format!("{}!", "a".repeat(2_000_000)).as_str());
    let start = Instant::now();
    assert!(all(&pattern("(a+)+b", true), &text).is_empty());
    assert!(all(&pattern("(a|a?)+$", true), &text).len() <= 2);
    assert!(start.elapsed().as_secs() < 60);
}

#[test]
fn visible_lines_agree_with_a_full_search() {
    let dir = tempfile::tempdir().unwrap();
    let mut document = Document::new(&Recovery::open(dir.path()).unwrap());
    let content: String = (0..3000).map(|n| format!("a needle in line {n}, héllo needles\n")).collect();
    document.edit(vec![Edit::new(0..0, content)], EditKind::Step).unwrap();
    let text = document.text();
    for pattern in [pattern("needle", false), pattern(r"\bn\w+$", true), pattern("needles\na", false)] {
        let all = all(&pattern, text);
        for line in [0, 1, 1500, 2990] {
            let range = text.line_range(line).unwrap().start..text.line_range(line + 9).unwrap().end;
            let mut found = Vec::new();
            let on = |m| {
                found.push(m);
                ControlFlow::Continue(())
            };
            pattern.in_range(text, range.clone(), &Cancel::default(), on).unwrap();
            let expected: Vec<_> = all.iter().filter(|m| range.contains(&m.start)).cloned().collect();
            assert!(!found.is_empty());
            assert_eq!(found, expected);
        }
    }
}
