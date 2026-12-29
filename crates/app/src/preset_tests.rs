//! Every shortcut preset, on every system, against the commands of this window.

use crate::commands;
use editor_settings::{Binding, Keymap, KeymapSources, Lookup, Platform};

/// Without these a person is stuck.
const ESSENTIAL: &[&str] = &[
    "file.new",
    "file.open",
    "file.save",
    "file.save_as",
    "tab.close",
    "app.quit",
    "edit.undo",
    "edit.redo",
    "edit.cut",
    "edit.copy",
    "edit.paste",
    "edit.new_line",
    "edit.indent",
    "edit.outdent",
    "edit.backspace",
    "edit.delete",
    "select.all",
    "cursor.left",
    "cursor.right",
    "cursor.up",
    "cursor.down",
    "search.find",
    "search.replace",
    "search.next",
    "search.previous",
    "search.in_project",
    "search.close",
    "palette.commands",
    "palette.files",
    "go.line",
    "list.next",
    "list.previous",
    "list.accept",
    "list.close",
    "question.close",
];

const PLATFORMS: [(Platform, &str); 3] =
    [(Platform::Linux, "linux"), (Platform::Windows, "windows"), (Platform::Mac, "mac")];

/// Every situation the window can be in: where the keys go, and what is open.
fn states() -> Vec<Vec<&'static str>> {
    let mut all = Vec::new();
    for place in ["editor", "question", "list", "find", "replace", "results"] {
        for flags in 0..16u8 {
            let [question, asked, search, completion] = [1, 2, 4, 8].map(|bit| flags & bit != 0);
            let impossible = (asked && !question)
                || (place == "question" && !question)
                || (matches!(place, "find" | "replace" | "results") && !search)
                || (completion && place != "editor");
            if impossible {
                continue;
            }
            let mut state = vec![place];
            let flags =
                [("question", question), ("asked", asked), ("search", search), ("completion", completion)];
            state.extend(flags.iter().filter(|f| f.1).map(|f| f.0));
            all.push(state);
        }
    }
    all
}

fn holds(binding: &Binding, state: &[&str], system: &str) -> bool {
    binding.when.holds(|name| name == system || state.contains(&name))
}

fn load(name: &str, platform: Platform) -> Keymap {
    Keymap::load(platform, &KeymapSources { name: name.into(), ..KeymapSources::default() })
}

#[test]
fn presets_are_clean_and_leave_nothing_out_of_reach() {
    // What the default names beyond the window's own commands comes later.
    let base = load("default", Platform::Linux);
    let known = |id: &str| commands::find(id).is_some() || base.bindings().iter().any(|b| b.command == id);
    let states = states();
    for name in Keymap::preset_names() {
        for (platform, system) in PLATFORMS {
            let map = load(name, platform);
            let place = format!("{name} on {system}");
            assert_eq!(map.problems(), [], "{place}");
            for b in map.bindings() {
                assert!(known(&b.command), "{place}: {}", b.command);
            }
            // Two commands, or a command and the start of another, on the same keys.
            let bindings = map.bindings();
            for (n, a) in bindings.iter().enumerate() {
                for b in &bindings[n + 1..] {
                    let same = a.keys.len().min(b.keys.len());
                    if a.keys[..same] != b.keys[..same] || (a.keys == b.keys && a.command == b.command) {
                        continue;
                    }
                    let both = states.iter().find(|s| holds(a, s, system) && holds(b, s, system));
                    assert!(
                        both.is_none(),
                        "{place}: {} is {} and {} in {both:?}",
                        a.display(platform),
                        a.command,
                        b.command
                    );
                }
            }
            for &wanted in ESSENTIAL {
                let reached = bindings.iter().filter(|b| b.command == wanted).any(|b| {
                    states.iter().any(|state| {
                        let is = |n: &str| n == system || state.contains(&n);
                        matches!(map.lookup(&b.keys, is), Lookup::Command(found) if found.command == wanted)
                    })
                });
                assert!(reached, "{place}: {wanted} has no shortcut");
            }
        }
    }
}

#[test]
fn each_preset_changes_something() {
    for platform in PLATFORMS.map(|p| p.0) {
        let default = load("default", platform);
        for name in Keymap::preset_names().skip(1) {
            assert_ne!(load(name, platform).bindings(), default.bindings(), "{name}");
        }
    }
}
