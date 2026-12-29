//! Whole commands on a workspace. In the texts, `|` is a cursor and `^` is the other
//! end of its selection.

use editor_text::{Document, Edit, EditKind, Recovery};
use editor_view::{Axis, Command, Motion, Outcome, Selection, Workspace};
use tempfile::TempDir;

struct Test {
    workspace: Workspace,
    recovery: Recovery,
    _dir: TempDir,
}

/// Splits a marked text into plain text and selections.
fn unmark(marked: &str) -> (String, Vec<Selection>) {
    let (mut text, mut found) = (String::new(), Vec::new());
    let mut anchor = None;
    let mut head: Option<usize> = None;
    for c in marked.chars() {
        match c {
            '|' if anchor.is_some() => found.push(Selection::new(anchor.take().unwrap(), text.len())),
            // A head may come before its anchor, if one follows before the next head.
            '|' => {
                found.extend(head.take().map(Selection::cursor));
                head = Some(text.len());
            }
            '^' if head.is_some() => found.push(Selection::new(text.len(), head.take().unwrap())),
            '^' => anchor = Some(text.len()),
            c => text.push(c),
        }
    }
    found.extend(head.map(Selection::cursor));
    (text, found)
}

fn mark(text: &str, selections: &[Selection]) -> String {
    // Where one selection ends and another starts, the end comes first.
    let mut marks = Vec::new();
    for s in selections {
        marks.push((s.head, s.head < s.anchor, '|'));
        if !s.is_empty() {
            marks.push((s.anchor, s.anchor < s.head, '^'));
        }
    }
    marks.sort();
    let mut out = text.to_string();
    for (at, _, c) in marks.into_iter().rev() {
        out.insert(at, c);
    }
    out
}

impl Test {
    fn new(marked: &str) -> Self {
        let (text, selections) = unmark(marked);
        let dir = tempfile::tempdir().unwrap();
        let recovery = Recovery::open(dir.path()).unwrap();
        let mut document = Document::new(&recovery);
        document.edit(vec![Edit::new(0..0, text)], EditKind::Step).unwrap();
        let mut workspace = Workspace::new(document);
        workspace.resize(workspace.focus(), 10.0, 40.0);
        for (n, s) in selections.iter().enumerate() {
            workspace.press(s.anchor, 1, false, n > 0).unwrap();
            workspace.drag(s.head).unwrap();
            workspace.release();
        }
        let test = Self { workspace, recovery, _dir: dir };
        assert_eq!(test.state(), marked);
        test
    }

    fn state(&self) -> String {
        let (_, document, view) = self.workspace.focused();
        mark(&document.text().string(0..document.text().len()).unwrap(), view.selections())
    }

    fn run(&mut self, command: Command) -> &mut Self {
        self.workspace.run(command).unwrap();
        self
    }

    #[track_caller]
    fn is(&mut self, expected: &str) -> &mut Self {
        assert_eq!(self.state(), expected);
        self
    }

    fn typed(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
            self.run(Insert(c.into()));
        }
        self
    }
}

#[track_caller]
fn check(before: &str, commands: &[Command], after: &str) {
    let mut test = Test::new(before);
    for c in commands {
        test.run(c.clone());
    }
    test.is(after);
}

use Command::*;

#[test]
fn moving_and_selecting() {
    check("a|b", &[Move(Motion::Left), Move(Motion::Left)], "|ab");
    check("a|b\nc", &[Move(Motion::Right), Move(Motion::Right)], "ab\n|c");
    check("one ^two| x", &[Move(Motion::Left)], "one |two x");
    check("one ^two| x", &[Move(Motion::Right)], "one two| x");
    check("one ^two| x", &[Move(Motion::Up)], "|one two x");
    check("o|ne two", &[Extend(Motion::WordRight), Extend(Motion::WordRight)], "o^ne two|");
    check("ab\nc|d", &[Extend(Motion::Up)], "a|b\nc^d");
    check("  fo|o", &[Move(Motion::LineStart)], "  |foo");
    check("  fo|o", &[Move(Motion::LineStart), Move(Motion::LineStart)], "|  foo");
    check("a|b\ncd", &[Extend(Motion::DocumentEnd)], "a^b\ncd|");
    check("ab\nc|d", &[Move(Motion::DocumentStart)], "|ab\ncd");
    check("a|b\ncd", &[SelectAll], "^ab\ncd|");
    check("a|b\ncd", &[SelectLine], "^ab\n|cd");
    check("a^b\n|cd", &[SelectLine], "^ab\n|cd");
    check("ab\nc|d", &[SelectLine], "ab\n^cd|");
}

#[test]
fn column_is_kept_across_short_lines() {
    let down = [Move(Motion::Down), Move(Motion::Down)];
    check("abcde|f\nx\nabcdefgh", &down, "abcdef\nx\nabcde|fgh");
    check("\tab|c\n\nabcdefgh", &down, "\tabc\n\nabcdef|gh");
    check("日本|\n\nabcdefgh", &down, "日本\n\nabcd|efgh");
    check("ab|\nabcd\nabc", &[Move(Motion::LineEnd), down[0].clone()], "ab\nabcd|\nabc");
    // Any other movement forgets it.
    check(
        "abcde|f\nx\nabcdefgh",
        &[Move(Motion::Down), Move(Motion::Left), Move(Motion::Down)],
        "abcdef\nx\n|abcdefgh",
    );
    check("a|b", &[Move(Motion::Down)], "ab|");
    check("a|b", &[Move(Motion::Up)], "|ab");
}

#[test]
fn several_cursors_move_and_join() {
    check("a|b|c", &[Move(Motion::Left), Move(Motion::Left)], "|abc");
    check("on|e two| x", &[Extend(Motion::WordLeft)], "|on^e |two^ x");
    check("a|b c|d", &[Extend(Motion::LineEnd)], "a^b cd|");
    check("a|b|c", &[SingleCursor], "ab|c");
    check("a^b|c", &[SingleCursor], "ab|c");
}

#[test]
fn typing_with_several_cursors() {
    check("a| b| c|", &[Insert("xy".into())], "axy| bxy| cxy|");
    check("^aa|^bb| |cc^", &[Insert("x".into())], "x|x| x|");
    check("a|b|c|", &[Backspace], "|");
    check("|a|bc", &[Delete], "|c");
    check("foo.b|ar b|az", &[DeleteWordLeft], "foo.|ar |az");
    check("a|bcd|e f", &[DeleteWordLeft], "|e f");
    check("a|bc|d f", &[DeleteWordRight], "a| f");
    check("ab|\r\ncd", &[Delete], "ab|cd");
    check("ab\r\n|cd", &[Backspace], "ab|cd");
    check("👨‍👩‍👧|", &[Backspace], "|");
}

#[test]
fn enter_copies_indentation_and_line_ending() {
    check("  a|b", &[NewLine], "  a\n  |b");
    check("\t a|\r\n", &[NewLine], "\t a\r\n\t |\r\n");
    check(" |   a", &[NewLine], " \n |   a");
    check("  ^a\n b| c", &[NewLine], "  \n  | c");
    check("  a|\n b|", &[NewLine], "  a\n  |\n b\n |");
}

#[test]
fn tabs_and_indentation() {
    check("ab|", &[Tab], "ab  |");
    check("x\n\ty\nab|", &[Tab], "x\n\ty\nab\t|");
    check("a\n  b\n  c|", &[Tab], "a\n  b\n  c |");
    check("a^b|c", &[Tab], "a   |c");
    check("^a\n\nb\n|c", &[Tab], "^    a\n\n    b\n|c");
    check("a^a\nb|b", &[Tab, Tab], "        a^a\n        b|b");
    check("      a|\n\tb|\nc|\n  d|", &[Outdent], "    a|\nb|\nc|\nd|");
    check("    |x", &[Backspace], "|x");
    check("  a\n     |x", &[Backspace], "  a\n    |x");
    check("a    |x", &[Backspace], "a   |x");
}

#[test]
fn cursors_above_and_below() {
    check("ab|c\nx\nabcd", &[AddCursorBelow, AddCursorBelow], "ab|c\nx|\nab|cd");
    check("abc\nab|c", &[AddCursorAbove, AddCursorAbove, Insert("-".into())], "ab-|c\nab-|c");
    check("a|b", &[AddCursorBelow], "a|b");
}

#[test]
fn next_match() {
    // From a cursor, only whole words match.
    check("fo|o food foo\nfoo", &vec![AddNextMatch; 3], "^foo| food ^foo|\n^foo|");
    // From a selection, everything matches, and the search goes round.
    check("foo food ^foo|", &vec![AddNextMatch; 1], "^foo| food ^foo|");
    check("foo food ^foo|", &vec![AddNextMatch; 9], "^foo| ^foo|d ^foo|");
    let mut test = Test::new("^a| b");
    assert_eq!(test.workspace.run(AddNextMatch).unwrap(), Outcome::NoMatch);
    // Across the edge of the parts that are searched.
    let text = format!("{}|needle needle", "x".repeat((1 << 16) - 10) + " ");
    let mut test = Test::new(&text);
    test.run(AddNextMatch).run(AddNextMatch).run(Insert("n".into()));
    assert!(test.state().ends_with(" n| n|"));
}

#[test]
fn undo_restores_cursors() {
    let mut test = Test::new("one\ntw|o\nthr|ee");
    test.typed("ab").is("one\ntwab|o\nthrab|ee");
    test.run(Move(Motion::DocumentStart)).typed("z").is("z|one\ntwabo\nthrabee");
    test.run(Undo).is("|one\ntwabo\nthrabee");
    test.run(Undo).is("one\ntw|o\nthr|ee");
    test.run(Redo).is("one\ntwab|o\nthrab|ee");
    test.run(Redo).is("z|one\ntwabo\nthrabee");

    let mut test = Test::new("^selected| text");
    test.typed("ab").run(Undo).is("^selected| text");
    test.run(Undo).run(Undo).run(Undo).is("|");
}

#[test]
fn undo_after_a_new_branch() {
    let mut test = Test::new("|");
    test.typed("one ").typed("two").run(Undo).is("one |");
    test.run(Move(Motion::Left)).typed("X").run(Undo).is("one| ");
    test.run(Undo).is("|");
}

#[test]
fn clipboard() {
    let mut test = Test::new("^ab| ^cd|\nx");
    assert_eq!(test.workspace.copy().unwrap().unwrap(), "ab\ncd");
    test.run(Move(Motion::Right)).run(Insert(":".into()));
    test.workspace.paste("ab\ncd").unwrap();
    test.is("ab:ab| cd:cd|\nx");

    // Lines from another program go to one cursor each, but only if they fit.
    test.workspace.paste("1\r\n2\r\n").unwrap();
    test.is("ab:ab1| cd:cd2|\nx");
    test.workspace.paste("1\n2\n3").unwrap();
    test.is("ab:ab11\n2\n3| cd:cd21\n2\n3|\nx");

    // Without a selection, whole lines.
    let mut test = Test::new("on|e\ntwo");
    assert_eq!(test.workspace.cut().unwrap().unwrap(), "one\n");
    test.is("|two").run(Move(Motion::LineEnd));
    test.workspace.paste("one\n").unwrap();
    test.is("one\ntwo|");
    assert_eq!(test.workspace.copy().unwrap().unwrap(), "two\n", "a line ending is added");

    let mut test = Test::new("|a\r\nb");
    test.workspace.paste("x\ny").unwrap();
    test.is("x\r\ny|a\r\nb");
}

#[test]
fn mouse() {
    let mut test = Test::new("|one two\nthree four\nfive");
    let w = &mut test.workspace;
    w.press(5, 2, false, false).unwrap();
    test.is("one ^two|\nthree four\nfive");
    // Dragging after a double click selects by word, in both directions.
    test.workspace.drag(10).unwrap();
    test.is("one ^two\nthree| four\nfive");
    test.workspace.drag(1).unwrap();
    test.is("|one two^\nthree four\nfive");
    test.workspace.release();
    test.workspace.drag(12).unwrap();
    test.is("|one two^\nthree four\nfive");

    test.workspace.press(10, 3, false, false).unwrap();
    test.is("one two\n^three four\n|five");
    test.workspace.press(1, 1, false, false).unwrap();
    test.workspace.press(5, 1, true, false).unwrap();
    test.is("o^ne t|wo\nthree four\nfive");
    // Alt adds a cursor, and takes it away again.
    test.workspace.press(9, 1, false, true).unwrap();
    test.is("o^ne t|wo\nt|hree four\nfive");
    test.workspace.press(9, 1, false, true).unwrap();
    test.is("o^ne t|wo\nthree four\nfive");
}

#[test]
fn dragging_over_another_cursor_joins_it_at_the_end() {
    let mut test = Test::new("|one two three");
    test.workspace.press(5, 1, false, true).unwrap();
    test.workspace.press(9, 1, false, true).unwrap();
    test.workspace.drag(3).unwrap();
    test.workspace.drag(8).unwrap();
    test.is("|one t|wo |t^hree");
    test.workspace.drag(3).unwrap();
    test.workspace.release();
    test.is("|one| two t^hree");
}

#[test]
fn two_panes_share_a_file() {
    let mut test = Test::new(&("|".to_string() + &"line\n".repeat(100)));
    let w = &mut test.workspace;
    let first = w.focus();
    w.scroll(first, 50.0, 0.0).unwrap();
    let second = w.split(Axis::Right);
    assert_eq!(w.pane(second).unwrap().2.top(), 50.0, "starts at the same place");
    w.press(50 * 5, 1, false, false).unwrap();
    w.set_focus(first);
    w.press(0, 1, false, false).unwrap();
    w.run(Insert("two\nmore ".into())).unwrap();
    let (file, document, view) = w.pane(second).unwrap();
    assert_eq!(document.text().line(1).unwrap(), "more line");
    assert_eq!(view.selections(), [Selection::cursor(250 + 9)]);
    assert_eq!(view.top(), 51.0, "the other view does not jump");
    // Undo from the other pane.
    w.set_focus(second);
    w.run(Undo).unwrap();
    assert_eq!(w.pane(second).unwrap().1.text().line(0).unwrap(), "line");
    assert_eq!(w.pane(first).unwrap().2.selections(), [Selection::cursor(0)]);
    assert!(w.pane(first).unwrap().0 == file);
    assert!(w.close_pane());
    assert_eq!(w.focus(), first);
    assert!(!w.close_pane());
}

#[test]
fn files_keep_their_place_and_close() {
    let mut test = Test::new("one\ntw|o");
    let first = test.workspace.focused().0;
    let second = test.workspace.open(Document::new(&test.recovery));
    test.is("|").typed("new");
    test.workspace.show(first);
    test.is("one\ntw|o");
    test.workspace.split(Axis::Down);
    test.workspace.show(second);
    test.is("|new");
    let recovery = test.recovery.clone();
    let closed = test.workspace.close_file(second, || unreachable!()).unwrap();
    assert!(closed.has_unsaved_changes());
    test.is("one\ntw|o");
    let w = &mut test.workspace;
    assert!(w.close_file(second, || unreachable!()).is_none());
    w.close_file(first, || Document::new(&recovery)).unwrap();
    test.is("|");
    assert_eq!(test.workspace.files().count(), 1);
}

#[test]
fn view_follows_the_cursor() {
    let mut test = Test::new(&("|".to_string() + &"0123456789".repeat(10) + &"\n".repeat(100)));
    let top = |t: &Test| t.workspace.focused().2.top();
    for _ in 0..7 {
        test.run(Move(Motion::Down));
    }
    assert_eq!(top(&test), 0.0);
    test.run(Move(Motion::Down));
    assert_eq!(top(&test), 1.0, "two lines stay visible below");
    test.run(Move(Motion::DocumentEnd));
    assert_eq!(top(&test), 91.0, "no space is left below the last line");
    test.run(Move(Motion::PageUp));
    assert_eq!(top(&test), 84.0);
    assert_eq!(test.workspace.focused().2.visible(test.workspace.focused().1.text(), 82.5), 82..93);

    test.run(Move(Motion::DocumentStart)).run(Move(Motion::LineEnd));
    assert_eq!(test.workspace.focused().2.left(), 64.0);
    test.run(Move(Motion::LineStart));
    assert_eq!((top(&test), test.workspace.focused().2.left()), (0.0, 0.0));

    let pane = test.workspace.focus();
    test.workspace.scroll(pane, 1e9, 1e9).unwrap();
    assert_eq!(top(&test), 100.0);
    test.workspace.scroll(pane, -1e9, 0.0).unwrap();
    test.workspace.scroll(pane, 0.0, 1e9).unwrap();
    assert_eq!(test.workspace.focused().2.left(), 64.0);
}

#[test]
fn cursor_is_visible_in_a_long_line() {
    for piece in ["x", "日", "\t", "e\u{301}"] {
        let mut test = Test::new(&("|".to_string() + &piece.repeat(5000)));
        let visible = |t: &Test| {
            let (_, document, view) = t.workspace.focused();
            let clip = view.clip(document.text(), 0).unwrap();
            assert!(clip.shown.text.len() < 1000, "only a part is read");
            clip.shown.to_shown(view.main().head).is_some()
        };
        test.run(Move(Motion::LineEnd));
        assert!(visible(&test), "{piece:?} at the end");
        for _ in 0..200 {
            test.run(Move(Motion::Left));
            assert!(visible(&test), "{piece:?} going left");
        }
        for _ in 0..200 {
            test.run(Move(Motion::Right));
            assert!(visible(&test), "{piece:?} going right");
        }
    }
}

#[test]
fn many_cursors_stay_quick() {
    let mut test = Test::new(&("^a|".to_string() + &" a\n".repeat(20_000)));
    test.run(SelectAll).run(Move(Motion::DocumentStart));
    for _ in 0..200 {
        test.run(AddCursorBelow);
    }
    let start = std::time::Instant::now();
    test.typed("0123456789");
    assert!(start.elapsed().as_secs() < 5);
    assert_eq!(test.workspace.focused().2.selections().len(), 201);
}

/// Random commands in two panes must never leave a cursor out of place.
#[test]
fn random_commands_keep_cursors_valid() {
    let commands = [
        Move(Motion::Left),
        Move(Motion::Right),
        Extend(Motion::WordRight),
        Extend(Motion::Up),
        Move(Motion::Down),
        Extend(Motion::PageDown),
        Move(Motion::LineStart),
        SelectLine,
        AddCursorAbove,
        AddCursorBelow,
        AddNextMatch,
        SingleCursor,
        Insert("é日".into()),
        Insert("\t".into()),
        NewLine,
        Tab,
        Outdent,
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        Undo,
        Redo,
    ];
    let mut seed = 42u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..20 {
        let mut test = Test::new("|let naïve = 1;\r\n\tfoo(naïve);\r\n\r\n    👨‍👩‍👧 नमस्ते\r\nend");
        test.workspace.split(Axis::Right);
        for _ in 0..300 {
            match below(12) {
                0 => test.workspace.focus_next(1),
                1 => {
                    let at = below(80);
                    test.workspace.press(at, below(3) as u32 + 1, below(2) == 0, below(2) == 0).unwrap();
                    test.workspace.drag(below(80)).unwrap();
                }
                2 => drop(test.workspace.cut().unwrap()),
                3 => test.workspace.paste("a\nb").unwrap(),
                _ => {
                    test.run(commands[below(commands.len())].clone());
                }
            }
            test.workspace.release();
            for pane in test.workspace.layout().panes() {
                let (_, document, view) = test.workspace.pane(pane).unwrap();
                let mut end = 0;
                for s in view.selections() {
                    assert!(s.start() >= end);
                    assert!(document.text().is_char_boundary(s.head).unwrap());
                    assert!(document.text().is_char_boundary(s.anchor).unwrap());
                    end = s.end();
                }
                assert!((view.top() as usize) < document.text().line_count());
            }
        }
    }
}

#[test]
fn tab_settings_apply_where_a_file_shows_no_habit() {
    let mut test = Test::new("|");
    test.workspace.set_tabs(3, true);
    test.workspace.run(Command::Tab).unwrap();
    test.workspace.run(Command::Insert("x".into())).unwrap();
    test.workspace.run(Command::Tab).unwrap();
    assert_eq!(test.state(), "   x  |");
    test.workspace.set_tabs(8, false);
    test.workspace.run(Command::Tab).unwrap();
    assert_eq!(test.state(), "   x  \t|");
    assert_eq!(test.workspace.position().unwrap(), (0, 8));
    // A file that is indented with tabs stays that way.
    let mut test = Test::new("a\n\tb\n\tc\n|");
    test.workspace.set_tabs(2, true);
    test.workspace.run(Command::Tab).unwrap();
    assert_eq!(test.state(), "a\n\tb\n\tc\n\t|");
}

#[test]
fn the_last_line_gets_an_ending_without_moving_cursors() {
    let mut test = Test::new("a\r\nb|");
    let file = test.workspace.focused().0;
    test.workspace.end_last_line(file).unwrap();
    test.workspace.end_last_line(file).unwrap();
    assert_eq!(test.state(), "a\r\nb|\r\n");
    test.workspace.run(Command::Undo).unwrap();
    assert_eq!(test.state(), "a\r\nb|");
    let mut empty = Test::new("|");
    let file = empty.workspace.focused().0;
    empty.workspace.end_last_line(file).unwrap();
    assert_eq!(empty.state(), "|");
}

#[test]
fn changes_worked_out_elsewhere_are_one_step() {
    let mut test = Test::new("a b| a");
    test.workspace.change(vec![Edit::new(0..1, "xyz"), Edit::new(4..5, "")]).unwrap();
    assert_eq!(test.state(), "xyz b| ");
    test.workspace.run(Command::Undo).unwrap();
    assert_eq!(test.state(), "a b| a");
}

#[test]
fn an_arrangement_comes_back() {
    let mut test = Test::new(&format!("{}|", "line\n".repeat(100)));
    let first = test.workspace.focused().0;
    test.workspace.select(12, 7).unwrap();
    test.workspace.split(Axis::Right);
    test.workspace.layout_mut().set_ratio(0, 0.3);
    let second = test.workspace.open(Document::new(&test.recovery));
    test.workspace.split(Axis::Down);
    test.workspace.show(first);
    test.workspace.scroll(test.workspace.focus(), 1e9, 0.0).unwrap();
    test.workspace.focus_next(-1);
    let before = test.workspace.arrangement();
    let tree = before.clone();
    test.workspace.close_pane();
    test.workspace.close_pane();
    test.workspace.arrange(tree.clone()).unwrap();
    assert_eq!(test.workspace.arrangement(), before);
    assert_eq!(test.workspace.focused().0, second);
    // Places that no longer exist are moved to ones that do.
    let odd = tree.map(&mut |mut state| {
        for (_, place) in &mut state.places {
            place.selections = vec![(usize::MAX, 3), (4, 4)];
            (place.main, place.top, place.left) = (9, f64::NAN, -1.0);
        }
        state
    });
    test.workspace.close_file(second, || unreachable!());
    test.workspace.arrange(odd).unwrap();
    assert_eq!(test.workspace.layout().panes().len(), 3);
    let (file, _, view) = test.workspace.focused();
    assert_eq!((file, view.top(), view.left()), (first, 0.0, 0.0));
}

#[test]
fn a_far_place_is_shown_in_the_middle() {
    let mut work = Test::new(&format!("|{}", "line\n".repeat(200))).workspace;
    let pane = work.focus();
    work.resize(pane, 21.0, 80.0);
    let at = work.focused().1.text().line_range(100).unwrap().start;
    work.select(at, at).unwrap();
    work.center().unwrap();
    assert_eq!(work.focused().2.top(), 90.0);
    work.select(0, 0).unwrap();
    work.center().unwrap();
    assert_eq!(work.focused().2.top(), 0.0);
}
