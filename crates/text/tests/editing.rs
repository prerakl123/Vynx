//! Random edits checked against a plain byte vector, plus undo and position rules.

use editor_text::{Buffer, Document, Edit, EditKind, Error, Recovery, SaveOptions, Text, map_position};

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn check(text: &Text, model: &[u8], random: &mut Random) {
    assert_eq!(text.len(), model.len());
    assert_eq!(text.line_count(), model.iter().filter(|b| **b == b'\n').count() + 1);
    let at = random.below(model.len() + 1);
    let line = model[..at].iter().filter(|b| **b == b'\n').count();
    assert_eq!(text.line_at(at).unwrap(), line);
    let range = text.line_range(line).unwrap();
    let start = model[..at].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let end = model[start..].iter().position(|b| *b == b'\n').map_or(model.len(), |i| start + i);
    let end = if end < model.len() && end > start && model[end - 1] == b'\r' { end - 1 } else { end };
    assert_eq!(range, start..end);
    let to = (at + random.below(40_000)).min(model.len());
    assert_eq!(text.bytes(at..to).unwrap(), model[at..to]);
}

fn random_edits(document: &mut Document, mut model: Vec<u8>, rounds: usize, seed: u64) {
    let mut random = Random(seed);
    let words = ["x", "\n", "\r\n", "hello ", "नमस्ते", "😀", "", "one\ntwo\nthree\n"];
    // Texts before each undo step, and those undone.
    let (mut past, mut future) = (Vec::new(), Vec::new());
    for round in 0..rounds {
        match random.below(10) {
            0 | 1 => {
                let undone = document.undo().unwrap().is_some();
                assert_eq!(undone, !past.is_empty());
                if let Some(old) = past.pop() {
                    future.push(std::mem::replace(&mut model, old));
                }
            }
            2 => {
                let redone = document.redo().unwrap().is_some();
                assert_eq!(redone, !future.is_empty());
                if let Some(new) = future.pop() {
                    past.push(std::mem::replace(&mut model, new));
                }
            }
            _ => {
                let mut edits = Vec::new();
                let mut at = 0;
                for _ in 0..=random.below(4) {
                    let start = at + random.below(model.len() - at + 1);
                    let most = if random.below(20) == 0 { 50_000 } else { 12 };
                    let end = (start + random.below(most)).min(model.len());
                    let text = document.text();
                    let floor = |mut p: usize| {
                        while !text.is_char_boundary(p).unwrap() {
                            p -= 1;
                        }
                        p
                    };
                    let (start, end) = (floor(start), floor(end));
                    if start < at {
                        continue;
                    }
                    let mut word = words[random.below(words.len())].to_string();
                    if random.below(50) == 0 {
                        word = word.repeat(5000);
                    }
                    edits.push(Edit::new(start..end, word));
                    at = end;
                }
                let before = model.clone();
                for e in edits.iter().rev() {
                    model.splice(e.range.clone(), e.text.bytes());
                }
                let applied = document.edit(edits, EditKind::Step).unwrap();
                if !applied.changes.is_empty() {
                    past.push(before);
                    future.clear();
                }
            }
        }
        check(document.text(), &model, &mut random);
        if round % 50 == 0 {
            assert_eq!(document.text().bytes(0..model.len()).unwrap(), model);
        }
    }
    assert_eq!(document.text().bytes(0..model.len()).unwrap(), model);
}

#[test]
fn random_edits_from_empty() {
    let dir = tempfile::tempdir().unwrap();
    let recovery = Recovery::open(dir.path()).unwrap();
    for seed in 1..=8 {
        random_edits(&mut Document::new(&recovery), Vec::new(), 600, seed);
    }
}

#[test]
fn random_edits_in_a_large_file_then_save() {
    let dir = tempfile::tempdir().unwrap();
    let recovery = Recovery::open(dir.path().join("recovery")).unwrap();
    let mut model = b"\xEF\xBB\xBF".to_vec();
    let mut n = 0;
    while model.len() < 5_000_000 {
        n += 1;
        model.extend(format!("line {n} — some text\r\n").bytes());
    }
    let path = dir.path().join("large.txt");
    std::fs::write(&path, &model).unwrap();
    let mut document = Document::open(&path, &recovery).unwrap();
    random_edits(&mut document, model[3..].to_vec(), 150, 99);

    let mut expected = b"\xEF\xBB\xBF".to_vec();
    expected.extend(document.text().bytes(0..document.text().len()).unwrap());
    document.save(SaveOptions::default()).unwrap();
    assert!(std::fs::read(&path).unwrap() == expected);
    // Undo still reaches the content of the replaced file.
    while document.undo().unwrap().is_some() {}
    assert!(document.text().bytes(0..document.text().len()).unwrap() == model[3..]);
}

fn typed(buffer: &mut Buffer, text: &str) {
    for c in text.chars() {
        let end = buffer.text().len();
        buffer.edit(vec![Edit::new(end..end, c)], EditKind::Typing).unwrap();
    }
}

fn content(buffer: &Buffer) -> String {
    buffer.text().string(0..buffer.text().len()).unwrap()
}

#[test]
fn undo_goes_word_by_word() {
    let mut b = Buffer::default();
    typed(&mut b, "let total = 1\n");
    for expected in ["let total = 1", "let total = ", "let total ", "let ", ""] {
        b.undo().unwrap().unwrap();
        assert_eq!(content(&b), expected);
    }
    assert!(b.undo().unwrap().is_none());
    while b.redo().unwrap().is_some() {}
    assert_eq!(content(&b), "let total = 1\n");
}

#[test]
fn held_backspace_and_delete_are_single_steps() {
    for backspace in [true, false] {
        let mut b = Buffer::new("abcdef".into());
        for i in 0..4 {
            let at = if backspace { 5 - i } else { 1 };
            b.edit(vec![Edit::new(at..at + 1, "")], EditKind::Typing).unwrap();
        }
        assert_eq!(content(&b), if backspace { "ab" } else { "af" });
        b.undo().unwrap();
        assert_eq!(content(&b), "abcdef");
    }
}

#[test]
fn moving_the_cursor_ends_a_step() {
    let mut b = Buffer::default();
    typed(&mut b, "ab");
    b.end_undo_step();
    typed(&mut b, "cd");
    b.undo().unwrap();
    assert_eq!(content(&b), "ab");
}

#[test]
fn bad_edits_change_nothing() {
    let mut b = Buffer::new("a😀b".into());
    for edits in [
        vec![Edit::new(2..2, "x")],
        vec![Edit::new(0..3, "x")],
        vec![Edit::new(0..99, "x")],
        vec![Edit::new(0..5, "x"), Edit::new(1..6, "y")],
    ] {
        assert!(matches!(b.edit(edits, EditKind::Step), Err(Error::BadRange)));
    }
    assert_eq!((content(&b).as_str(), b.revision()), ("a😀b", 0));
}

#[test]
fn positions_follow_edits() {
    let mut b = Buffer::new("one two three".into());
    let edits = vec![Edit::new(0..0, ">> "), Edit::new(4..7, "2")];
    let changes = b.edit(edits, EditKind::Step).unwrap().changes;
    assert_eq!(content(&b), ">> one 2 three");
    assert_eq!(map_position(&changes, 0, true), 3);
    assert_eq!(map_position(&changes, 0, false), 0);
    assert_eq!(map_position(&changes, 5, false), 7);
    assert_eq!(map_position(&changes, 5, true), 8);
    assert_eq!(map_position(&changes, 8, true), 9);
    let undone = b.undo().unwrap().unwrap().changes;
    assert_eq!(map_position(&undone, 9, true), 8);
}

#[test]
fn several_cursors_share_undo_steps() {
    let mut b = Buffer::new("one\ntwo\n".into());
    for (n, c) in "ab c".char_indices() {
        // Both cursors move by their own text and by what was typed before them.
        b.edit(vec![Edit::new(3 + n..3 + n, c), Edit::new(7 + 2 * n..7 + 2 * n, c)], EditKind::Typing)
            .unwrap();
    }
    assert_eq!(content(&b), "oneab c\ntwoab c\n");
    b.end_undo_step();
    for n in 0..3 {
        let edits = vec![Edit::new(6 - n..7 - n, ""), Edit::new(14 - 2 * n..15 - 2 * n, "")];
        b.edit(edits, EditKind::Typing).unwrap();
    }
    assert_eq!(content(&b), "onea\ntwoa\n");
    for expected in ["oneab c\ntwoab c\n", "oneab \ntwoab \n", "one\ntwo\n"] {
        b.undo().unwrap().unwrap();
        assert_eq!(content(&b), expected);
    }
    while b.redo().unwrap().is_some() {}
    assert_eq!(content(&b), "onea\ntwoa\n");
}

#[test]
fn undo_and_redo_return_to_named_content() {
    let dir = tempfile::tempdir().unwrap();
    let mut document = Document::new(&Recovery::open(dir.path()).unwrap());
    let empty = document.content_id();
    document.edit(vec![Edit::new(0..0, "a")], EditKind::Step).unwrap();
    let a = document.content_id();
    assert_ne!(a, empty);
    document.undo().unwrap();
    assert_eq!(document.content_id(), empty);
    document.redo().unwrap();
    assert_eq!(document.content_id(), a);
}
