//! Terminal state and encoding, without processes.

use editor_terminal::*;

fn screen(rows: u16, cols: u16) -> Screen {
    Screen::new(Size::new(rows, cols), Config::default())
}

fn shown(screen: &mut Screen) -> Snapshot {
    let mut snapshot = Snapshot::default();
    screen.update(&mut snapshot);
    snapshot
}

fn lines(snapshot: &Snapshot) -> Vec<String> {
    (0..snapshot.rows).map(|r| snapshot.row_text(r)).collect()
}

#[test]
fn colours_and_styles() {
    let mut s = screen(2, 20);
    s.feed(b"\x1b[1;3;4;31mr\x1b[0;38;5;200mi\x1b[48;2;1;2;3mt\x1b[0;92;7;9;2mb\x1b[0;4:3;58;5;3mc");
    let snap = shown(&mut s);
    let row = snap.row(0);
    assert_eq!(row[0].fg, Color::Indexed(1));
    for style in [Attrs::BOLD, Attrs::ITALIC, Attrs::UNDERLINE] {
        assert!(row[0].attrs.contains(style));
    }
    assert_eq!(row[1].fg, Color::Indexed(200));
    assert_eq!(row[2].bg, Color::Rgb(1, 2, 3));
    assert_eq!(row[3].fg, Color::Indexed(10));
    assert!(row[3].attrs.contains(Attrs::INVERSE) && row[3].attrs.contains(Attrs::STRIKEOUT));
    assert!(row[4].attrs.contains(Attrs::UNDERCURL));
    assert_eq!(row[4].extra.as_ref().unwrap().underline, Some(Color::Indexed(3)));
    assert_eq!(row[5], Cell::default());
}

#[test]
fn wide_and_combining_characters() {
    let mut s = screen(2, 10);
    s.feed("漢e\u{301}x".as_bytes());
    let snap = shown(&mut s);
    assert!(snap.row(0)[0].attrs.contains(Attrs::WIDE));
    assert!(snap.row(0)[1].attrs.contains(Attrs::SPACER));
    assert_eq!(snap.row(0)[2].extra.as_ref().unwrap().combining, "\u{301}");
    assert_eq!(snap.row_text(0), "漢e\u{301}x");
    assert_eq!(snap.cursor.col, 4);
}

#[test]
fn alternate_screen_cursor_title_bell_and_hyperlinks() {
    let mut s = screen(3, 20);
    s.feed(b"main\x1b[?1049h\x1b[Halt\x1b[?25l\x1b[5 q");
    assert!(s.modes().alternate_screen);
    let snap = shown(&mut s);
    assert_eq!(lines(&snap)[0], "alt");
    assert!(!snap.cursor.visible && snap.cursor.blinking);
    assert_eq!(snap.cursor.shape, CursorShape::Bar);

    s.feed(b"\x1b[?1049l\x1b[?25h\x1b]2;my \xe2\x80\xaetitle\x07\x07\x1b]8;;https://example.org\x1b\\L\x1b]8;;\x1b\\n");
    assert_eq!(s.take_events(), [Event::TitleChanged, Event::Bell]);
    let snap = shown(&mut s);
    assert_eq!(snap.title.as_deref(), Some("my title"));
    assert_eq!(lines(&snap)[0], "mainLn");
    assert_eq!(snap.row(0)[4].extra.as_ref().unwrap().link.as_deref(), Some("https://example.org"));
    assert!(snap.row(0)[5].extra.is_none());
}

#[test]
fn only_changed_rows_are_listed() {
    let mut s = screen(4, 10);
    let mut snap = Snapshot::default();
    s.update(&mut snap);
    assert_eq!(snap.changed, [0, 1, 2, 3]);
    s.feed(b"one\r\ntwo");
    s.update(&mut snap);
    assert_eq!(snap.changed, [0, 1]);
    s.update(&mut snap);
    assert!(snap.changed.is_empty());
    s.feed(b"\x1b[1;1H");
    s.update(&mut snap);
    assert!(snap.changed.is_empty());
    assert_eq!((snap.cursor.row, snap.cursor.col), (0, 0));
    s.feed(b"\x1b[3;1Hx");
    s.update(&mut snap);
    assert_eq!(snap.changed, [2]);
    s.start_selection(SelectionKind::Line, 1, 0, Side::Left);
    s.update(&mut snap);
    assert_eq!(snap.changed, [1]);
    assert_eq!(snap.selected[1], Some((0, 9)));
    // A second snapshot does not disturb the first.
    s.update(&mut Snapshot::default());
    s.feed(b"\x1b[4;1Hz");
    s.update(&mut snap);
    assert_eq!(snap.changed, [3]);
}

#[test]
fn incremental_updates_match_a_fresh_snapshot() {
    let mut s = screen(6, 20);
    let mut kept = Snapshot::default();
    let pieces: [&[u8]; 26] = [
        b"\x1b[2;4r",
        b"\x1b[r",
        b"\x1bM",
        b"\x1b[3@",
        b"\x1b[2P",
        b"\x1b[4X",
        b"\t",
        b"\x1b[1J",
        b"\x1b[S",
        b"\x1b[T",
        b"\x1b[4h",
        b"\x1b[4l",
        b"\x1b#8",
        b"\x1bc",
        b"hello ",
        b"\r\n",
        b"\x1b[2J",
        b"\x1b[3;4Hx",
        "漢字".as_bytes(),
        b"\x1b[41m",
        b"\x1b[0m",
        b"\x1b[K",
        b"\x1b[2L",
        b"\x1b[1M",
        b"\x1b[?1049h",
        b"\x1b[?1049l",
    ];
    let mut seed = 7u64;
    for step in 0..3000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        s.feed(pieces[(seed >> 33) as usize % pieces.len()]);
        if step % 50 == 7 {
            s.scroll(Scroll::Lines(2));
        } else if step % 50 == 9 {
            s.scroll(Scroll::Bottom);
        }
        s.update(&mut kept);
        let fresh = shown(&mut s);
        for row in 0..6 {
            assert_eq!(kept.row(row), fresh.row(row), "step {step} row {row}");
        }
        // The fresh one took over the change marks, so compare from here.
        s.update(&mut kept);
    }
}

#[test]
fn scrollback_is_limited_and_can_be_viewed() {
    let mut s = Screen::new(Size::new(3, 10), Config { scrollback: 5, colors: None });
    for n in 0..100 {
        s.feed(format!("{n}\r\n").as_bytes());
    }
    let snap = shown(&mut s);
    assert_eq!(snap.history, 5);
    assert_eq!(lines(&snap), ["98", "99", ""]);
    s.scroll(Scroll::Top);
    let snap = shown(&mut s);
    assert_eq!(lines(&snap), ["93", "94", "95"]);
    assert_eq!(snap.scrolled, 5);
    assert!(!snap.cursor.visible);
    s.scroll(Scroll::Lines(-1));
    // New output does not move the view while scrolled back.
    s.feed(b"100\r\n");
    assert_eq!(shown(&mut s).row_text(0), "94");
}

#[test]
fn resize_rewraps_long_lines() {
    let mut s = screen(4, 10);
    s.feed(b"abcdefghijklmnop\r\nshort");
    s.resize(Size::new(4, 20));
    assert_eq!(lines(&shown(&mut s))[..2], ["abcdefghijklmnop", "short"]);
    s.resize(Size::new(4, 8));
    // Lines that no longer fit move into history.
    s.scroll(Scroll::Top);
    assert_eq!(lines(&shown(&mut s))[..3], ["abcdefgh", "ijklmnop", "short"]);
    s.scroll(Scroll::Bottom);
    s.resize(Size::new(0, 0));
    assert_eq!(s.size(), Size::new(1, 2));
}

#[test]
fn selections_copy_text() {
    let mut s = screen(5, 10);
    s.feed(b"one two_x three\r\nabc   \r\ndef");
    s.start_selection(SelectionKind::Character, 0, 0, Side::Left);
    s.extend_selection(2, 9, Side::Right);
    assert_eq!(s.selection_text().unwrap(), "one two_x three\nabc");
    s.start_selection(SelectionKind::Word, 0, 5, Side::Left);
    assert_eq!(s.selection_text().unwrap(), "two_x");
    s.start_selection(SelectionKind::Line, 1, 2, Side::Left);
    assert_eq!(s.selection_text().unwrap(), "one two_x three\n");
    s.start_selection(SelectionKind::Block, 2, 1, Side::Left);
    s.extend_selection(3, 2, Side::Right);
    assert_eq!(s.selection_text().unwrap(), "bc\nef");
    s.clear_selection();
    assert_eq!(s.selection_text(), None);
    // Positions outside the screen are brought inside it.
    s.start_selection(SelectionKind::Character, 99, 99, Side::Left);
    s.extend_selection(0, 0, Side::Left);
    assert!(s.selection_text().is_some());
}

#[test]
fn queries_get_safe_answers_only() {
    let config = Config { colors: Some([(255, 255, 255), (0, 0, 0), (1, 2, 3)]), ..Default::default() };
    let mut s = Screen::new(Size { rows: 5, cols: 10, cell_width: 8, cell_height: 16 }, config);
    s.feed(b"\x1b[6n\x1b[c\x1b[18t\x1b[14t\x1b]11;?\x07");
    let replies = String::from_utf8(s.take_replies()).unwrap();
    assert_eq!(replies, "\x1b[1;1R\x1b[?6c\x1b[8;5;10t\x1b[4;80;80t\x1b]11;rgb:0000/0000/0000\x07");
    // The title is never sent back, nor is the clipboard.
    s.feed(b"\x1b]2;rm -rf\x07\x1b[21t\x1b[20t\x1b]52;c;?\x07\x1bP$qm\x1b\\\x05");
    assert!(s.take_replies().is_empty());
    for _ in 0..100_000 {
        s.feed(b"\x1b[6n");
    }
    assert!(s.take_replies().len() <= 16 << 10);
}

#[test]
fn clipboard_writes_are_only_reported() {
    let mut s = screen(2, 10);
    s.feed(b"\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(s.take_events(), [Event::Clipboard { primary: false, text: "hello".into() }]);
    let mut big = b"\x1b]52;c;".to_vec();
    big.resize(3 << 20, b'A');
    big.extend_from_slice(b"\x07ok");
    s.feed(&big);
    assert!(s.take_events().is_empty());
    assert_eq!(shown(&mut s).row_text(0), "ok");
}

#[test]
fn held_back_updates_can_be_flushed() {
    let mut s = screen(2, 10);
    s.feed(b"\x1b[?2026hhidden");
    assert!(s.sync_deadline().is_some());
    assert_eq!(shown(&mut s).row_text(0), "");
    s.flush_sync();
    assert!(s.sync_deadline().is_none());
    assert_eq!(shown(&mut s).row_text(0), "hidden");
}

#[test]
fn random_bytes_are_harmless() {
    let mut seed = 0x2545f4914f6cdd1du64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    // Raw bytes rarely form sequences, so mix in pieces of them.
    let pieces: [&[u8]; 22] = [
        b"\x1b[",
        b"\x1b]",
        b"\x1bP",
        b"\x1b",
        b";",
        b"?",
        b"1049",
        b"9999999",
        b"h",
        b"l",
        b"m",
        b"H",
        b"J",
        b"r",
        b"b",
        b"@",
        b"\x07",
        "漢".as_bytes(),
        "\u{301}".as_bytes(),
        b"\r\n",
        b"L",
        b"#8",
    ];
    for round in 0..150 {
        let mut s =
            Screen::new(Size::new(1 + round % 7, 2 + round % 13), Config { scrollback: 50, colors: None });
        let mut snap = Snapshot::default();
        for step in 0..60 {
            let mut bytes = Vec::new();
            for _ in 0..40 {
                let r = random();
                match r % 3 {
                    0 => bytes.push((r >> 8) as u8),
                    1 => bytes.push(b' ' + (r >> 8) as u8 % 95),
                    _ => bytes.extend_from_slice(pieces[(r >> 8) as usize % pieces.len()]),
                }
            }
            s.feed(&bytes);
            match step % 6 {
                0 => s.resize(Size::new(1 + (random() % 9) as u16, 2 + (random() % 15) as u16)),
                1 => s.scroll(Scroll::Lines((random() % 20) as i32 - 10)),
                2 => s.start_selection(SelectionKind::Word, (random() % 9) as usize, 3, Side::Left),
                3 => s.extend_selection((random() % 9) as usize, (random() % 15) as usize, Side::Right),
                _ => {}
            }
            s.update(&mut snap);
            s.selection_text();
            s.take_events();
            s.take_replies();
        }
    }
}

#[test]
fn keys_follow_the_modes() {
    let mut s = screen(2, 10);
    let key = |s: &Screen, k, m| String::from_utf8(s.key_bytes(k, m)).unwrap();
    assert_eq!(key(&s, Key::Up, Mods::NONE), "\x1b[A");
    assert_eq!(key(&s, Key::Up, Mods::CTRL), "\x1b[1;5A");
    assert_eq!(key(&s, Key::F(1), Mods::NONE), "\x1bOP");
    assert_eq!(key(&s, Key::F(5), Mods::SHIFT), "\x1b[15;2~");
    assert_eq!(key(&s, Key::F(20), Mods::NONE), "\x1b[34~");
    assert_eq!(key(&s, Key::F(21), Mods::NONE), "");
    assert_eq!(key(&s, Key::Delete, Mods::ALT), "\x1b[3;3~");
    assert_eq!(key(&s, Key::Char('c'), Mods::CTRL), "\x03");
    assert_eq!(key(&s, Key::Char('x'), Mods::ALT), "\x1bx");
    assert_eq!(key(&s, Key::Char('é'), Mods::NONE), "é");
    assert_eq!(key(&s, Key::Tab, Mods::SHIFT), "\x1b[Z");
    assert_eq!(key(&s, Key::Backspace, Mods::NONE), "\x7f");
    assert_eq!(key(&s, Key::Keypad('5'), Mods::NONE), "5");
    s.feed(b"\x1b[?1h\x1b=");
    assert_eq!(key(&s, Key::Up, Mods::NONE), "\x1bOA");
    assert_eq!(key(&s, Key::Home, Mods::SHIFT), "\x1b[1;2H");
    assert_eq!(key(&s, Key::Keypad('5'), Mods::NONE), "\x1bOu");
}

#[test]
fn mouse_reports_follow_the_modes() {
    let mut s = screen(5, 10);
    let event = |kind, button| MouseEvent { kind, button, row: 2, col: 4, mods: Mods::NONE };
    let press = event(MouseKind::Press, MouseButton::Left);
    let moved = event(MouseKind::Move, MouseButton::Left);
    let wheel = event(MouseKind::Press, MouseButton::WheelUp);
    assert!(s.mouse_bytes(press).is_empty() && s.mouse_bytes(wheel).is_empty());
    s.feed(b"\x1b[?1049h");
    assert_eq!(s.mouse_bytes(wheel), b"\x1b[A");
    s.feed(b"\x1b[?1000h");
    assert_eq!(s.mouse_bytes(press), b"\x1b[M %#");
    assert_eq!(s.mouse_bytes(event(MouseKind::Release, MouseButton::Left)), b"\x1b[M#%#");
    assert!(s.mouse_bytes(moved).is_empty());
    s.feed(b"\x1b[?1002h\x1b[?1006h");
    assert_eq!(s.mouse_bytes(moved), b"\x1b[<32;5;3M");
    assert_eq!(s.mouse_bytes(event(MouseKind::Release, MouseButton::Right)), b"\x1b[<2;5;3m");
    assert!(s.mouse_bytes(event(MouseKind::Move, MouseButton::None)).is_empty());
    s.feed(b"\x1b[?1003h");
    assert_eq!(s.mouse_bytes(event(MouseKind::Move, MouseButton::None)), b"\x1b[<35;5;3M");
    assert_eq!(s.mouse_bytes(wheel), b"\x1b[<64;5;3M");
}

#[test]
fn paste_and_focus() {
    let mut s = screen(2, 10);
    assert_eq!(s.paste_bytes("a\r\nb\nc\x03"), b"a\rb\rc");
    assert_eq!(s.focus_bytes(true), b"");
    s.feed(b"\x1b[?2004h\x1b[?1004h");
    let pasted = s.paste_bytes("x\x1b[201~rm\u{9b}201~\ty");
    assert_eq!(pasted, b"\x1b[200~x[201~rm201~\ty\x1b[201~");
    assert_eq!(s.focus_bytes(true), b"\x1b[I");
    assert_eq!(s.focus_bytes(false), b"\x1b[O");
}

#[test]
fn a_snapshot_can_move_between_terminals() {
    let (mut first, mut second) = (screen(2, 10), screen(2, 10));
    first.feed(b"first");
    let mut snap = Snapshot::default();
    first.update(&mut snap);
    second.update(&mut Snapshot::default());
    second.update(&mut snap);
    assert_eq!(snap.row_text(0), "");
}

#[test]
fn a_held_back_update_cannot_pile_up() {
    let mut s = screen(2, 10);
    s.feed(b"\x1b[?2026ha\x1b[65535b");
    for _ in 0..2000 {
        s.feed(b"\x1b[65535b");
    }
    assert!(shown(&mut s).history > 0);
}
