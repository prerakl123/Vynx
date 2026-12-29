//! The terminal panel, with a real but harmless shell that reads no files of the user.

use super::*;

/// Generous, for loaded build machines. Passing tests never wait this long.
const LIMIT: Duration = Duration::from_secs(60);
const STATUS: f32 = 24.0;
const WINDOWS: bool = cfg!(windows);

impl Test {
    /// Lets terminals and time go on until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&Test) -> bool) -> &mut Self {
        let start = Instant::now();
        loop {
            // The event loop would do this when a terminal wakes it.
            self.ui.invoke_terminal_news();
            self.wait(20);
            if done(self) {
                return self;
            }
            let (screen, tabs) = (self.screen(), self.app.borrow().terminal_tabs());
            assert!(start.elapsed() < LIMIT, "no {what}: {tabs:?} {} {screen}", self.status());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn screen(&self) -> String {
        self.app.borrow().terminal_text()
    }

    fn expect(&mut self, wanted: &str) -> &mut Self {
        self.until(wanted, |t| t.screen().contains(wanted))
    }

    /// Opens the panel and waits for the prompt.
    fn terminal(&mut self) -> &mut Self {
        self.held(REAL_CONTROL, "`").background();
        self.prompt()
    }

    fn prompt(&mut self) -> &mut Self {
        self.until("prompt", |t| t.screen().trim_end().ends_with(if WINDOWS { '>' } else { '$' }))
    }

    /// Types a command. The words are there once more in the output than on the way there.
    fn run(&mut self, command: &str) -> &mut Self {
        self.typed(command).typed("\n")
    }

    fn quiet(&mut self) -> &mut Self {
        for _ in 0..15 {
            self.ui.invoke_terminal_news();
            self.wait(20);
            std::thread::sleep(Duration::from_millis(10));
        }
        self
    }

    /// Middle of a cell of the terminal.
    fn terminal_at(&self, row: usize, col: usize) -> (f32, f32) {
        let (width, height) = self.app.borrow().terminal_grid();
        let top = HEIGHT as f32 - STATUS - self.ui.get_terminal_height() + 31.0;
        (4.0 + (col as f32 + 0.3) * width, top + (row as f32 + 0.5) * height)
    }

    fn copied(&mut self) -> String {
        self.act(Action::Copy);
        self.clipboard.borrow().clone()
    }

    /// Ends all programs, so that none keeps its folder in use when that is removed.
    fn end(self) {
        self.app.borrow_mut().finish();
    }
}

fn project(settings: &str) -> Test {
    Test::project(&[("marker.txt", "text\n")], settings)
}

#[test]
fn a_shell_opens_in_the_project_and_typing_goes_where_it_should() {
    let mut test = project("");
    test.typed("one").terminal();
    assert!(test.ui.get_terminal_visible() && test.app.borrow().terminal_is_home());
    test.run(if WINDOWS { "dir /b" } else { "ls" }).expect("marker.txt");
    assert_eq!(test.text(), "one", "nothing went to the editor");
    test.wait(400).shot("terminal");

    // Back to the text without closing it, by key and by mouse.
    test.held(Key::Control, "1").typed("two");
    assert!(test.ui.get_terminal_visible() && !test.app.borrow().terminal_is_home());
    assert_eq!(test.text(), "onetwo");
    test.wait(20).shot("terminal-behind");
    let (x, y) = test.terminal_at(2, 5);
    test.click(x, y).run("echo by-mouse").expect("by-mouse\n");
    test.click(300.0, 60.0).typed("!");
    assert_eq!(test.text(), "onetwo!");
    // The same key goes there, and then hides it.
    test.held(REAL_CONTROL, "`").run("echo again").expect("again\n");
    test.held(REAL_CONTROL, "`").typed("?");
    assert!(!test.ui.get_terminal_visible());
    assert_eq!(test.text(), "onetwo!?");
    test.held(REAL_CONTROL, "`");
    assert!(test.screen().contains("by-mouse"), "it was only hidden");
    test.end();
}

#[test]
fn programs_get_all_keys_but_a_few() {
    let mut test = project("");
    test.terminal();
    let files = test.app.borrow().work.files().count();
    // All of these mean something in the editor.
    for key in ["n", "f", "p", "k", "z", "d"].iter().filter(|_| !WINDOWS) {
        test.held(REAL_CONTROL, *key);
    }
    test.key(Key::Escape).held(REAL_CONTROL, "c").quiet();
    assert_eq!(test.app.borrow().work.files().count(), files);
    assert!(!test.ui.get_list_visible() && !test.ui.get_search_visible());
    test.end();

    let second = std::thread::spawn(|| {
        let mut test = project("");
        test.terminal();
        // Letters pressed while the shell starts are kept, and lists give the focus back.
        test.held_two(Key::Control, Key::Shift, "P").typed("new terminal").key(Key::Return);
        test.run("echo ear''ly").background();
        test.until("both", |t| t.app.borrow().terminal_ids().len() == 2);
        test.expect(if WINDOWS { "ear''ly\n" } else { "early\n" });
        if !WINDOWS {
            // Interrupts a program instead of copying.
            test.run("echo sta''rted; sleep 600; echo after").expect("\nstarted\n").quiet();
            test.held(REAL_CONTROL, "c").prompt().run("echo st''opped").expect("\nstopped\n");
        }
        test.end();
    });
    second.join().unwrap();
}

#[test]
fn copying_and_pasting() {
    let mut test = project("");
    test.terminal().run("echo some words here").expect("\nsome words here\n");
    let line = test.screen().lines().position(|l| l == "some words here").unwrap();
    let (x, y) = test.terminal_at(line, 7);
    test.click(x, y).click(x, y);
    let mac = cfg!(target_os = "macos");
    if mac {
        test.held(Key::Control, "c");
    } else {
        test.held_two(Key::Control, Key::Shift, "C");
    }
    assert_eq!(test.clipboard.borrow().as_str(), "words", "a double click takes a word");
    test.wait(20).shot("terminal-selected");
    test.click(x, y);
    assert_eq!(test.copied().trim_end(), "some words here", "a third one the line");
    test.wait(500);
    // By character, and beyond the end of the line.
    let (x, y) = test.terminal_at(line, 5);
    test.mouse(x, y, true);
    let (x, _) = test.terminal_at(line, 40);
    test.move_to(x, y);
    test.mouse(x, y, false);
    assert_eq!(test.copied().trim_end(), "words here");
    // A selection has nothing to do with the one in the editor.
    *test.clipboard.borrow_mut() = "echo past\u{7}ed".into();
    if mac {
        test.held(Key::Control, "v");
    } else {
        test.held_two(Key::Control, Key::Shift, "V");
    }
    test.typed("\n").expect("\npasted\n");
    assert_eq!(test.text(), "");
    test.end();
}

#[test]
fn only_changed_rows_are_drawn_and_nothing_when_nothing_happens() {
    let mut test = project("cursor.blink = false\n");
    test.terminal().run("echo one").expect("\none\n");
    test.quiet().wait(1000).draw();
    test.app.borrow_mut().terminal_work();
    test.typed("x");
    test.until("echo", |t| t.app.borrow().terminal_cursor().1 > 0 && t.screen().trim_end().ends_with('x'));
    // The rows of the panel are 14 pixels wide less than the window.
    let mut most = 0;
    test.typed("y");
    let start = Instant::now();
    while !test.screen().trim_end().ends_with("xy") {
        test.ui.invoke_terminal_news();
        most = most.max(test.wait_most(20));
        assert!(start.elapsed() < LIMIT);
    }
    let row = WIDTH * test.app.borrow().terminal_grid().1.ceil() as u32;
    assert!(most > 0 && most <= 2 * row, "a letter drew {most} pixels, a row is {row}");
    test.quiet().wait(4000);
    assert!(!test.app.borrow().waiting(), "no timer is left running");
    test.app.borrow_mut().terminal_work();
    let frames = test.frames(3000);
    assert!(frames.iter().all(|pixels| *pixels <= 4), "{frames:?}");
    assert_eq!(test.app.borrow_mut().terminal_work().0, 0);
    test.end();
}

const FLOOD: &str = if WINDOWS { "for /l %i in (0,0,1) do @echo flooding" } else { "yes flooding" };

#[test]
fn a_flood_is_drawn_now_and_then_and_not_at_all_when_hidden() {
    let mut test = project("terminal.history_lines = 200\n");
    test.terminal().run(FLOOD).expect("flooding\nflooding\nflooding\n");
    test.act(Action::Editor);
    test.app.borrow_mut().terminal_work();
    // More wake-ups than anyone needs, within a tenth of a second on the clock.
    for step in 0..100 {
        test.ui.invoke_terminal_news();
        test.wait(1);
        if step % 10 == 0 {
            test.typed("x");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let (count, _) = test.app.borrow_mut().terminal_work();
    assert!(count <= 7, "drawn {count} times in 100 ms");
    // A loaded machine may print nothing in so short a time, but it does go on.
    let mut drawn = count;
    while drawn == 0 {
        drawn = test.quiet().app.borrow_mut().terminal_work().0;
    }
    assert_eq!(test.text(), "x".repeat(10), "typing went on");
    assert!(test.app.borrow().terminal_history() <= 200);

    test.act(Action::HideTerminal).quiet();
    test.app.borrow_mut().terminal_work();
    test.quiet();
    assert_eq!(test.app.borrow_mut().terminal_work().0, 0, "hidden terminals are never drawn");
    assert!(!test.app.borrow().waiting() || !test.app.borrow().terminal_is_woken(), "nor looked at");

    // Another tab in front of it hides it too.
    test.act(Action::NewTerminal).background().prompt();
    test.quiet().app.borrow_mut().terminal_work();
    test.quiet();
    assert_eq!(test.app.borrow_mut().terminal_work().0, 0);
    test.act(Action::NextTerminal(1)).expect("flooding\nflooding\n");
    test.held(REAL_CONTROL, "c").quiet();
    test.end();
}

#[test]
fn the_wheel_looks_through_history() {
    let mut test = project("");
    test.terminal();
    test.run(if WINDOWS {
        "for /l %i in (1,1,60) do @echo line %i."
    } else {
        "for i in 1 2 3 4 5 6; do for j in 0 1 2 3 4 5 6 7 8 9; do echo \"line $i$j.\"; done; done"
    });
    let last = if WINDOWS { "line 60." } else { "line 69." };
    test.expect(last).prompt();
    let (x, y) = test.terminal_at(3, 3);
    let wheel = |test: &Test, delta_y| {
        let position = LogicalPosition::new(x, y);
        test.window.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y });
    };
    wheel(&test, 300.0);
    assert!(!test.screen().contains(last));
    assert!(test.ui.get_terminal_note().ends_with("lines back"), "{}", test.ui.get_terminal_note());
    test.wait(20).shot("terminal-history");
    // Dragging above the first row goes on.
    let note = test.ui.get_terminal_note();
    test.mouse(x, y, true);
    test.move_to(x, 60.0);
    for _ in 0..10 {
        test.wait(55);
    }
    assert_ne!(test.ui.get_terminal_note(), note);
    test.mouse(x, 60.0, false);
    assert!(test.copied().lines().count() > 8);
    let note = test.ui.get_terminal_note();
    test.wait(300);
    assert_eq!(test.ui.get_terminal_note(), note, "stops with the button");
    wheel(&test, -3000.0);
    assert!(test.screen().contains(last) && test.ui.get_terminal_note().is_empty());
    // By key, and typing goes back to the end.
    test.held(Key::Shift, Key::PageUp);
    assert!(!test.ui.get_terminal_note().is_empty());
    test.held(Key::Shift, Key::Home);
    assert!(!test.screen().contains(last));
    test.typed("x");
    assert!(test.ui.get_terminal_note().is_empty());
    test.end();
}

#[test]
fn links_are_shown_and_nothing_is_opened() {
    let mut test = project("");
    test.terminal().run("echo see https://example.org/page.").expect("\nsee https://example.org/page.\n");
    let row = test.screen().lines().position(|l| l.starts_with("see")).unwrap();
    let (x, y) = test.terminal_at(row, 10);
    test.window.dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    test.click(x, y);
    test.window.dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
    assert_eq!(test.status(), "https://example.org/page");
    assert_eq!(test.copied(), "", "nothing was selected");
    test.end();
}

#[test]
fn an_input_method_works_in_the_terminal() {
    let mut test = project("");
    test.terminal().typed("echo ab").until("echo", |t| t.screen().contains("echo ab"));
    test.quiet();
    let (row, col) = test.app.borrow().terminal_cursor();
    // The field has what is on the screen, with the cursor in it.
    test.wait(400);
    let page = test.ui.get_terminal_page().to_string();
    assert_eq!(page.lines().nth(row).unwrap(), test.screen().lines().nth(row).unwrap());
    let before = &page[..test.ui.get_terminal_caret() as usize];
    assert_eq!(before.lines().last().unwrap().len(), col);
    test.app.borrow_mut().composing("ㅎ");
    test.app.borrow_mut().composing("한");
    test.wait(20).shot("terminal-composing");
    assert!(!test.screen().contains('한'), "unfinished text is only shown");
    test.app.borrow_mut().composing("");
    if WINDOWS {
        return test.end();
    }
    // The input method puts the finished text into the field.
    let (before, after) = page.split_at(before.len());
    test.ui.set_terminal_page(format!("{before}한{after}").into());
    test.ui.invoke_terminal_edited();
    test.typed("\n").expect("\nab한\n");
    // What it holds cannot be changed in any other way.
    test.ui.set_terminal_page("something else".into());
    test.ui.invoke_terminal_edited();
    assert!(test.ui.get_terminal_page().contains("ab한"));
    test.end();
}

#[test]
fn ended_programs_say_how_or_close_their_tab() {
    let mut test = project("");
    test.terminal().run("exit 3");
    test.until("status", |t| t.app.borrow().terminal_tabs()[0].ends_with("(ended: 3)"));
    test.shot("terminal-ended");
    test.typed("x").quiet();
    assert_eq!(test.app.borrow().terminal_tabs().len(), 1);
    test.key(Key::Return);
    assert!(!test.ui.get_terminal_visible());
    test.typed("y");
    assert_eq!(test.text(), "y", "the editor has the focus");
    // One that ends well closes its tab, also from behind.
    test.terminal().run("exit 0").until("end", |t| !t.ui.get_terminal_visible());
    test.terminal().act(Action::NewTerminal).background().prompt();
    assert_eq!(test.app.borrow().terminal_tabs().len(), 2);
    test.run("exit 0").until("one tab", |t| t.app.borrow().terminal_tabs().len() == 1);
    assert!(test.ui.get_terminal_visible() && test.app.borrow().terminal_is_home());
    test.run("echo first").expect("first\n");
    test.end();
}

#[test]
fn tabs_can_be_changed_and_closed() {
    let mut test = project("");
    test.terminal().run("echo first").expect("\nfirst\n");
    test.act(Action::NewTerminal).background().prompt().run("echo second").expect("\nsecond\n");
    assert!(!test.screen().contains("first"));
    test.act(Action::NextTerminal(1));
    assert!(test.screen().contains("first") && !test.screen().contains("second"));
    test.held(REAL_CONTROL, Key::PageUp).wait(20).shot("terminal-tabs");
    assert!(test.screen().contains("second"));
    // By mouse: the first tab, then its cross.
    let top = HEIGHT as f32 - STATUS - test.ui.get_terminal_height() + 15.0;
    test.click(60.0, top);
    assert!(test.screen().contains("first"));
    test.click(168.0, top).quiet();
    assert_eq!(test.app.borrow().terminal_tabs().len(), 1);
    assert!(test.screen().contains("second"));
    test.act(Action::CloseTerminal);
    assert!(!test.ui.get_terminal_visible() && !test.app.borrow().terminal_is_home());
    test.end();
}

#[test]
fn the_panel_shares_the_window() {
    let mut test = project("");
    test.terminal();
    let height = test.ui.get_terminal_height();
    let edge = HEIGHT as f32 - STATUS - height + 2.0;
    test.mouse(300.0, edge, true);
    test.move_to(300.0, edge + 100.0);
    test.mouse(300.0, edge + 100.0, false);
    assert_eq!(test.ui.get_terminal_height(), height - 100.0);
    if !WINDOWS {
        test.run("stty size").until("size", |t| t.screen().contains(" 99\n") || t.screen().contains(" 98\n"));
    }
    // Far too high: some of the editor stays.
    test.app.borrow_mut().drag_terminal(-5000.0);
    test.wait(20);
    assert!(test.ui.get_area_height() >= 79.0, "{}", test.ui.get_area_height());
    test.typed("echo x").act(Action::FindInProject).typed("text").background().wait(20);
    test.wait(20).shot("terminal-search");
    assert!(test.ui.get_area_height() >= 40.0, "{}", test.ui.get_area_height());
    let shown: Vec<f32> = vec![test.ui.get_terminal_height(), test.ui.get_area_height()];
    assert!(shown.iter().all(|h| *h > 40.0), "{shown:?}");
    // Closing the search gives the room back, and typing goes on in the editor.
    test.key(Key::Escape).wait(20);
    assert!(!test.ui.get_search_visible() && test.ui.get_terminal_height() > height);
    test.end();
}

#[test]
fn settings_of_the_terminal() {
    // A shell that is not there; the tests bring their own only if nothing is set.
    let mut test = project("terminal.font_size = 20\nterminal.history_lines = 50\n");
    test.terminal();
    let (_, tall) = test.app.borrow().terminal_grid();
    let count =
        if WINDOWS { "for /l %i in (1,1,200) do @echo n%i" } else { "yes n | head -n 200; echo n200" };
    test.run(count).until("lines", |t| t.app.borrow().terminal_history() == 50).quiet();
    assert_eq!(test.app.borrow().terminal_history(), 50);
    write(&test.config("settings.toml"), "editor.font_size = 14\n");
    test.away(1500).wait(20);
    let (_, usual) = test.app.borrow().terminal_grid();
    assert!(usual < tall * 0.8, "{usual} after {tall}");
    test.act(Action::Zoom(6));
    assert!(test.app.borrow().terminal_grid().1 > usual * 1.3, "follows the text of the editor");
    test.end();
}

#[test]
fn a_missing_shell_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("config/settings.toml"), "terminal.shell = \"no-such-shell-here\"\n");
    let mut test = Test::in_dir(dir, &[], 1.0);
    test.app.borrow_mut().use_own_shell();
    test.held(REAL_CONTROL, "`").background();
    assert!(test.status().starts_with("The terminal could not be started: "), "{}", test.status());
    assert!(!test.ui.get_terminal_visible());
    test.typed("x");
    assert_eq!(test.text(), "x");
}

#[cfg(unix)]
mod unix {
    use super::*;
    use slint::Model;

    /// Whether a process still runs; one waiting to be collected does not.
    fn running(pid: &str) -> bool {
        let state = std::process::Command::new("ps").args(["-o", "state=", "-p", pid]).output().unwrap();
        let state = String::from_utf8_lossy(&state.stdout);
        !state.trim().is_empty() && !state.trim().starts_with('Z')
    }

    #[test]
    fn title_bell_and_clipboard() {
        let mut test = project("");
        test.terminal().run("printf '\\033]2;my title\\007\\007\\033]52;c;c3RvbGVu\\007'");
        test.until("title", |t| t.app.borrow().terminal_tabs() == ["my title"]);
        test.until("bell", |t| t.ui.get_terminal_tabs().row_data(0).unwrap().unsaved);
        test.wait(20).shot("terminal-bell");
        assert!(test.status().contains("terminal.clipboard_write"), "{}", test.status());
        assert_eq!(test.clipboard.borrow().as_str(), "");
        test.typed("x");
        assert!(!test.ui.get_terminal_tabs().row_data(0).unwrap().unsaved, "heard");
        // Nobody can read the clipboard, whatever is set.
        write(&test.config("settings.toml"), "terminal.clipboard_write = true\n");
        *test.clipboard.borrow_mut() = "secret".into();
        test.away(1500).key(Key::Backspace);
        test.run("printf '\\033]52;c;?\\007'; read -r x").quiet();
        test.typed("\n").run("echo got $x").expect("got\n");
        test.run("printf '\\033]52;c;d3JpdHRlbg==\\007'");
        test.until("text", |t| t.clipboard.borrow().as_str() == "written");
        test.end();
    }

    #[test]
    fn programs_can_have_the_mouse() {
        let mut test = project("");
        test.terminal();
        test.run("stty raw -echo; printf '\\033[2J\\033[?1002h\\033[?1006h@'; cat -v");
        // The command shows an @ too, until the program clears the screen.
        test.until("answer", |t| t.screen().trim() == "@");
        let (x, y) = test.terminal_at(2, 4);
        test.mouse(x, y, true);
        let (to, _) = test.terminal_at(2, 6);
        test.move_to(to, y);
        test.mouse(to, y, false);
        test.expect("^[[<0;5;3M^[[<32;7;3M^[[<0;7;3m");
        let position = LogicalPosition::new(x, y);
        let wheel = WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: 20.0 };
        test.window.dispatch_event(wheel);
        test.expect("^[[<64;5;3M");
        // Shift selects as usual.
        test.window.dispatch_event(WindowEvent::KeyPressed { text: Key::Shift.into() });
        let screen = test.screen();
        let found = screen.lines().enumerate().find_map(|(n, line)| Some((n, line.find("<64")?)));
        let (row, col) = found.unwrap();
        let (x, y) = test.terminal_at(row, col + 1);
        test.click(x, y).click(x, y);
        test.window.dispatch_event(WindowEvent::KeyReleased { text: Key::Shift.into() });
        assert!(test.copied().contains("64"));
        test.end();
    }

    #[test]
    fn closing_the_window_leaves_no_program_behind() {
        let mut test = project("");
        test.terminal();
        // These ignore being asked to end: the shell itself, a job of its own, and one that
        // has let go of the terminal.
        test.run(
            "trap '' HUP TERM; set -m; sleep 600 & sleep 601 </dev/null >/dev/null 2>&1 & echo p $! $$ p",
        );
        let found = |t: &Test| -> Vec<String> {
            let screen = t.screen();
            let line = screen.lines().find(|l| l.starts_with("p ") && l.ends_with(" p"));
            line.map(|l| l.split(' ').skip(1).take(2).map(str::to_owned).collect()).unwrap_or_default()
        };
        test.until("numbers", |t| found(t).len() == 2);
        let mut pids = found(&test);
        test.act(Action::NewTerminal).background().prompt().run("exec sleep 602").quiet();
        test.act(Action::HideTerminal);
        pids.extend(test.app.borrow().terminal_ids().iter().map(u32::to_string));
        assert!(pids.len() == 4 && pids.iter().all(|p| running(p)), "{pids:?}");
        // One was closed just before.
        test.act(Action::NewTerminal).background().prompt().run("trap '' HUP; echo ready; sleep 603");
        test.expect("\nready\n");
        pids.push(test.app.borrow().terminal_ids()[2].to_string());
        test.act(Action::CloseTerminal);
        let start = Instant::now();
        test.app.borrow_mut().finish();
        let took = start.elapsed();
        let left: Vec<_> = pids.iter().filter(|p| running(p)).collect();
        assert!(left.is_empty(), "{left:?} of {pids:?}");
        assert!(took < Duration::from_millis(900), "closing took {took:?}");
    }

    #[test]
    fn everything_looks_right() {
        const SHOW: &str = r#"clear; printf '\033[1mbold\033[0m \033[2mdim\033[0m \033[3mitalic\033[0m \033[4munder\033[0m \033[4:2mdouble\033[0m \033[4:3m\033[58;5;1mcurl\033[0m \033[4:4mdots\033[0m \033[4:5mdashes\033[0m \033[7mturned\033[0m \033[9mstruck\033[0m \033[38;2;255;120;0m\033[48;5;17mexact\033[0m\n'; for r in 3 9 4 10; do for c in 0 1 2 3 4 5 6 7; do printf "\033[${r}${c}m %s%s text " $r $c; done; printf '\033[0m\n'; done; printf '┌──┬──┐ ╭──╮ ╔══╗ ┏━━┓ ▀▄█▌▐░▒▓ ▁▂▃▄▅▆▇█ ▖▗▘▙▚▛▜▝▞▟\n│ab│日│ │ab│ ║ab║ ┃ab┃ 日本語 한국어 नमस्ते é 😀 →\n├──┼──┤ ╰──╯ ╚══╝ ┗━━┛ end\n└──┴──┘\n'"#;
        for theme in ["dark", "light", "high-contrast"] {
            for scale in [1.0, 2.0] {
                std::thread::spawn(move || {
                    let dir = tempfile::tempdir().unwrap();
                    let settings = format!("appearance.theme = \"{theme}\"\n");
                    write(&dir.path().join("config/settings.toml"), &settings);
                    write(&dir.path().join("show.sh"), SHOW);
                    let path = dir.path().join("show.sh");
                    let mut test = Test::in_dir(dir, &[path], scale);
                    test.terminal().run(". ./show.sh").expect("end").prompt();
                    test.wait(400).shot(&format!("terminal-{theme}-{scale}"));
                })
                .join()
                .unwrap();
            }
        }
    }
}
