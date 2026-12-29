mod common;

use common::{OUTSIDE, Project, SECRET, call};
use editor_engine::{Code, Config, Engine};
use serde_json::{Value, json};
use std::fs;

fn identity(engine: &Engine, path: &str) -> String {
    call(engine, "read", json!({"path": path})).unwrap()["identity"].as_str().unwrap().to_owned()
}

/// Every command that takes a path, aimed at `path`. The writing ones could only
/// ever match the marker, so a fault here changes nothing but the test's own file.
fn every_way_in(engine: &Engine, path: &str) -> Vec<Result<Value, Code>> {
    let edit = json!({"path": path, "identity": "0-00000000", "edits": [], "write": true});
    let replace = json!({"pattern": OUTSIDE, "replacement": "x", "folder": path, "write": true});
    vec![
        call(engine, "read", json!({"path": path})),
        call(engine, "list", json!({"folder": path})),
        call(engine, "find", json!({"query": "o", "folder": path})),
        call(engine, "search", json!({"pattern": OUTSIDE, "folder": path})),
        call(engine, "replace", replace),
        call(engine, "edit", edit),
    ]
}

#[test]
fn nothing_outside_the_root_can_be_reached() {
    let project = Project::new();
    let engine = project.writable();
    let absolute = project.path("outside.txt");
    #[cfg_attr(not(unix), expect(unused_mut, reason = "links are added on Unix"))]
    let mut ways = vec![
        "..".to_owned(),
        "../outside.txt".to_owned(),
        "src/../../outside.txt".to_owned(),
        "../nothing-there".to_owned(),
        "missing/../../outside.txt".to_owned(),
        absolute.to_str().unwrap().to_owned(),
    ];
    #[cfg(unix)]
    {
        let link = |target: &std::path::Path, at: &str| {
            std::os::unix::fs::symlink(target, project.root.join(at)).unwrap();
        };
        link(&absolute, "file-link");
        link(project.dir.path(), "folder-link");
        // From `src`, this leads to the test's own temporary folder.
        link("../..".as_ref(), "src/up");
        link(&project.path("not-there"), "broken");
        ways.extend(
            ["file-link", "folder-link", "folder-link/outside.txt", "src/up/outside.txt", "broken"]
                .map(String::from),
        );
        // A link followed by `..` goes up from where it leads, not from where it is.
        ways.push("folder-link/project/../outside.txt".into());
    }
    for way in &ways {
        for result in every_way_in(&engine, way) {
            assert_eq!(result, Err(Code::OutsideRoot), "{way}");
        }
    }
    // Walks do not follow links either.
    let all = json!({"pattern": OUTSIDE, "hidden": true, "ignored": true});
    assert_eq!(call(&engine, "search", all).unwrap()["count"], 0);
    assert_eq!(fs::read_to_string(absolute).unwrap(), OUTSIDE);
}

#[cfg(unix)]
#[test]
fn links_inside_the_root_work() {
    let project = Project::new();
    std::os::unix::fs::symlink(project.root.join("src"), project.root.join("same")).unwrap();
    std::os::unix::fs::symlink(project.root.join(".env"), project.root.join("innocent")).unwrap();
    let engine = project.writable();
    let read = call(&engine, "read", json!({"path": "same/b.rs"})).unwrap();
    assert_eq!((&read["path"], &read["content"]), (&json!("src/b.rs"), &json!("// one\n")));
    // A root given through a link accepts absolute paths spelled that way.
    let linked = project.path("linked");
    std::os::unix::fs::symlink(&project.root, &linked).unwrap();
    let through = Engine::new(Config { root: linked.clone(), ..Config::default() }).unwrap();
    // The temporary folder of macOS is itself behind a link, which nobody gave here.
    let real = fs::canonicalize(&project.root).unwrap();
    for path in [linked.join("src/b.rs"), real.join("src/b.rs")] {
        let read = call(&through, "read", json!({"path": path.to_str().unwrap()})).unwrap();
        assert_eq!(read["path"], "src/b.rs");
    }
    // The name of a link does not hide what it leads to.
    assert_eq!(call(&engine, "read", json!({"path": "innocent"})), Err(Code::Withheld));
}

#[test]
fn secrets_are_withheld_and_said_to_be() {
    let project = Project::new();
    let engine = project.writable();
    project.write("notes.txt", "-----BEGIN PRIVATE KEY-----\nhunter2\n");
    for path in [".env", "deploy", ".git/config", "notes.txt"] {
        assert_eq!(call(&engine, "read", json!({"path": path})), Err(Code::Withheld), "{path}");
        let edit = json!({"path": path, "identity": "0-00000000", "edits": []});
        assert_eq!(call(&engine, "edit", edit), Err(Code::Withheld), "{path}");
    }
    // Whether a secret matches must not show: the answer is the same for any pattern.
    for pattern in ["hunter2", "nowhere"] {
        let found = call(&engine, "search", json!({"pattern": pattern, "hidden": true})).unwrap();
        assert_eq!((&found["count"], &found["matches"]), (&json!(0), &json!([])), "{found}");
        assert_eq!(found["withheld"], json!({"count": 3, "paths": [".env", "deploy", "notes.txt"]}));
    }
    let replace = json!({"pattern": "hunter2", "replacement": "x", "hidden": true, "write": true});
    let done = call(&engine, "replace", replace).unwrap();
    assert_eq!((&done["replacements"], &done["withheld"]["count"]), (&json!(0), &json!(3)));
    assert_eq!(project.read(".env"), SECRET);
    let inside = call(&engine, "search", json!({"pattern": "token", "folder": ".git"})).unwrap();
    assert_eq!((&inside["count"], &inside["withheld"]["paths"]), (&json!(0), &json!([".git/config"])));

    let open = Engine::new(Config { allow_secrets: true, ..project.config() }).unwrap();
    assert_eq!(call(&open, "read", json!({"path": ".env"})).unwrap()["content"], SECRET);
    let found = call(&open, "search", json!({"pattern": "hunter2", "hidden": true})).unwrap();
    assert_eq!((&found["count"], &found["withheld"]["count"]), (&json!(3), &json!(0)));
}

#[test]
fn writing_needs_to_be_allowed_and_asked_for() {
    let project = Project::new();
    let reader = Engine::new(project.config()).unwrap();
    let writer = project.writable();
    let before = project.read("src/a.rs");
    let found = identity(&reader, "src/a.rs");
    let edit = |write| {
        json!({"path": "src/a.rs", "identity": found, "write": write,
               "edits": [{"n": 1, "start_line": 2, "end_line": 2, "text": "fn 2() {}\n"}]})
    };
    let replace = |write| json!({"pattern": "one", "replacement": "uno", "write": write});
    assert_eq!(call(&reader, "edit", edit(true)), Err(Code::WriteNotAllowed));
    assert_eq!(call(&reader, "replace", replace(true)), Err(Code::WriteNotAllowed));
    let set = json!({"id": "editor.tab_size", "value": 2, "write": true});
    assert_eq!(call(&reader, "settings.set", set), Err(Code::WriteNotAllowed));
    // Without asking, only the difference is shown, allowed or not.
    for engine in [&reader, &writer] {
        let dry = call(engine, "edit", edit(false)).unwrap();
        assert!(dry["diff"].as_str().unwrap().contains("-fn two() {}\n+fn 2() {}\n"), "{dry}");
        assert_eq!(dry["written"], false);
        let dry = call(engine, "replace", replace(false)).unwrap();
        assert_eq!((&dry["files"], &dry["written"]), (&json!(2), &json!(0)));
    }
    assert_eq!(project.read("src/a.rs"), before);
}

#[test]
fn an_edit_applies_only_to_the_version_it_was_made_for() {
    let project = Project::new();
    let engine = project.writable();
    let found = identity(&engine, "src/a.rs");
    let edit = |identity: &str, edits: Value| {
        let params = json!({"path": "src/a.rs", "identity": identity, "edits": edits, "write": true});
        call(&engine, "edit", params)
    };
    // Positions all refer to the version read, in any order.
    let done = edit(
        &found,
        json!([
            {"n": 7, "start": 27, "end": 32, "text": "drei"},
            {"n": 3, "start": 3, "end": 6, "text": "eins"},
            {"n": 4, "start_line": 4, "end_line": 3, "text": "// end\n"},
        ]),
    )
    .unwrap();
    assert_eq!(project.read("src/a.rs"), "fn eins() {}\nfn two() {}\nfn drei() {}\n// end\n");
    assert_eq!(done["identity_after"], json!(identity(&engine, "src/a.rs")));
    assert_eq!(edit(&found, json!([])), Err(Code::Stale));

    let now = identity(&engine, "src/a.rs");
    let before = project.read("src/a.rs");
    let one = |start: u32, end: u32, n: u32| json!({"n": n, "start": start, "end": end, "text": "a"});
    for (edits, code) in [
        (json!([one(0, 999, 1)]), Code::BadEdit),
        (json!([one(5, 2, 1)]), Code::BadEdit),
        (json!([{"n": 1, "start": 0, "text": ""}]), Code::BadEdit),
        (json!([{"n": 1, "start_line": 9, "end_line": 9, "text": ""}]), Code::BadEdit),
        (json!([{"n": 1, "start_line": 0, "end_line": 0, "text": ""}]), Code::BadEdit),
        (json!([one(0, 3, 1), one(4, 5, 1)]), Code::BadEdit),
        (json!([one(0, 3, 1), one(2, 5, 2)]), Code::BadEdit),
        (json!([one(2, 2, 1), one(2, 2, 2)]), Code::BadEdit),
        (json!([{"n": 1, "start": 0, "end": 0, "text": {"base64": "/w=="}}]), Code::NotUtf8),
    ] {
        assert_eq!(edit(&now, edits.clone()), Err(code), "{edits}");
    }
    assert_eq!(project.read("src/a.rs"), before);
}

#[test]
fn bytes_that_are_not_utf8_and_marks_are_kept() {
    let project = Project::new();
    project.write("odd", b"\xEF\xBB\xBFone\r\n\xff\xfe two\r\n");
    let engine = project.writable();
    let read = call(&engine, "read", json!({"path": "odd"})).unwrap();
    assert_eq!(read["content"], json!({"base64": "b25lDQr//iB0d28NCg=="}));
    assert_eq!((&read["bom"], &read["utf8"]), (&json!(true), &json!(false)));
    assert_eq!((&read["size"], &read["line_count"]), (&json!(16), &json!(2)));
    assert_eq!(read["line_ending"], "crlf");
    let edit = json!({"path": "odd", "identity": read["identity"], "write": true,
                      "edits": [{"n": 1, "start": 0, "end": 3, "text": "ONE"}]});
    let done = call(&engine, "edit", edit).unwrap();
    assert!(done["diff"]["base64"].is_string(), "{done}");
    assert_eq!(fs::read(project.root.join("odd")).unwrap(), b"\xEF\xBB\xBFONE\r\n\xff\xfe two\r\n");

    project.write("wide", b"\xff\xfea\0");
    assert_eq!(call(&engine, "read", json!({"path": "wide"})), Err(Code::UnsupportedEncoding));
}

#[cfg(target_os = "linux")]
#[test]
fn paths_that_are_not_utf8_go_out_and_come_back() {
    use std::os::unix::ffi::OsStrExt;
    let project = Project::new();
    let name = std::ffi::OsStr::from_bytes(b"odd\xff.txt");
    fs::write(project.root.join(name), "needle\n").unwrap();
    let engine = Engine::new(project.config()).unwrap();
    let found = call(&engine, "search", json!({"pattern": "needle"})).unwrap();
    let path = found["matches"][0]["path"].clone();
    assert!(path["base64"].is_string(), "{found}");
    assert_eq!(call(&engine, "read", json!({ "path": path })).unwrap()["content"], "needle\n");
}

#[test]
fn reading_in_ranges_and_pieces() {
    let project = Project::new();
    let text = "héllo wörld\n".repeat(30_000);
    project.write("big", &text);
    let engine = Engine::new(project.config()).unwrap();
    // Following `next` gives the whole file, cut only between characters.
    let (mut all, mut from) = (String::new(), 0);
    loop {
        let params = json!({"path": "big", "range": {"bytes": {"from": from}}, "max_bytes": 100_001});
        let read = call(&engine, "read", params).unwrap();
        all.push_str(read["content"].as_str().unwrap());
        assert_eq!((&read["line_count"], &read["utf8"]), (&json!(30_000), &json!(true)));
        let Some(next) = read["next"].as_u64() else { break };
        from = next;
    }
    assert_eq!(all, text);
    let lines =
        |from: u32, to: Value| json!({"path": "src/a.rs", "range": {"lines": {"from": from, "to": to}}});
    let read = call(&engine, "read", lines(2, json!(2))).unwrap();
    assert_eq!((&read["content"], &read["start"]), (&json!("fn two() {}\n"), &json!(12)));
    assert_eq!(read["first_line"], 2);
    let past = call(&engine, "read", lines(9, Value::Null)).unwrap();
    assert_eq!(
        (&past["content"], &past["first_line"], &past["next"]),
        (&json!(""), &Value::Null, &Value::Null)
    );
    assert_eq!(call(&engine, "read", json!({"path": "src"})), Err(Code::NotAFile));
    assert_eq!(call(&engine, "read", json!({"path": "none"})), Err(Code::NotFound));
}

#[cfg(unix)]
#[test]
fn a_pipe_is_refused_rather_than_waited_for() {
    let project = Project::new();
    let made = std::process::Command::new("mkfifo").arg(project.root.join("pipe")).status().unwrap();
    assert!(made.success());
    let engine = project.writable();
    assert_eq!(call(&engine, "read", json!({"path": "pipe"})), Err(Code::NotAFile));
    assert_eq!(call(&engine, "search", json!({"pattern": "zzz"})).unwrap()["count"], 0);
}

#[test]
fn output_is_limited_and_says_so() {
    let project = Project::new();
    let engine = Engine::new(project.config()).unwrap();
    let list = call(&engine, "list", json!({"limit": 2})).unwrap();
    assert_eq!((&list["count"], &list["capped"]), (&json!(2), &json!(true)));
    let found = call(&engine, "search", json!({"pattern": "fn", "limit": 1})).unwrap();
    assert_eq!((&found["count"], &found["capped"]), (&json!(1), &json!(true)));
    let replace = json!({"pattern": "fn", "replacement": "x", "limit": 2, "write": true});
    assert_eq!(call(&project.writable(), "replace", replace), Err(Code::TooLarge));
    assert!(project.read("src/a.rs").starts_with("fn one"));
    let files = call(&engine, "list", json!({})).unwrap();
    assert_eq!(files["files"], json!(["deploy", "src/a.rs", "src/b.rs"]));
    let best = call(&engine, "find", json!({"query": "ars"})).unwrap();
    assert_eq!(best["matches"][0]["path"], "src/a.rs");
}

#[test]
fn the_repository_folder_and_own_files_are_never_written() {
    let project = Project::new();
    project.write("user.toml", "");
    project.write(".git/HEAD", "ref\n");
    let config = Config {
        allow_write: true,
        allow_secrets: true,
        user_settings: Some(project.root.join("user.toml")),
        recovery_dir: Some(project.root.join("journals")),
        ..project.config()
    };
    let engine = Engine::new(config).unwrap();
    for path in [".git/HEAD", "user.toml"] {
        let edit = json!({"path": path, "identity": identity(&engine, path), "write": true,
                          "edits": [{"n": 1, "start": 0, "end": 0, "text": "x"}]});
        assert_eq!(call(&engine, "edit", edit), Err(Code::Protected), "{path}");
    }
}

#[test]
fn settings_are_read_and_changed_without_trusting_the_project() {
    let project = Project::new();
    project.write("project.toml", "[editor]\ntab_size = 2\n[terminal]\nshell = \"not-trusted\"\n");
    let user = project.path("config/user.toml");
    let config = Config {
        allow_write: true,
        user_settings: Some(user.clone()),
        project_settings: Some("project.toml".into()),
        ..project.config()
    };
    let engine = Engine::new(config).unwrap();
    let shell = call(&engine, "settings.get", json!({"id": "terminal.shell"})).unwrap();
    assert_eq!((&shell["value"], &shell["layer"]), (&json!(""), &json!("default")));
    assert_eq!(shell["problems"].as_array().unwrap().len(), 1, "{shell}");
    let tab = call(&engine, "settings.explain", json!({"id": "editor.tab_size"})).unwrap();
    assert_eq!((&tab["value"], &tab["winner"]), (&json!(2), &json!("project")));
    let set = |id: &str, value: Value, write: bool| {
        call(&engine, "settings.set", json!({"id": id, "value": value, "write": write}))
    };
    assert_eq!(set("terminal.shell", json!("sh"), true), Err(Code::NeedsTrust));
    assert_eq!(set("editor.tab_size", json!(99), true), Err(Code::InvalidValue));
    assert_eq!(set("editor.nothing", json!(1), true), Err(Code::UnknownSetting));
    set("cursor.width", json!(3), false).unwrap();
    assert!(!user.exists());
    assert_eq!(set("cursor.width", json!(3), true).unwrap()["changed"], json!(["cursor.width"]));
    assert!(fs::read_to_string(&user).unwrap().contains("width = 3"));
    set("cursor.width", Value::Null, true).unwrap();
    assert!(!fs::read_to_string(&user).unwrap().contains("width"));
    let list = call(&engine, "settings.list", json!({"query": "tab width"})).unwrap();
    assert_eq!(list["settings"][0]["id"], "editor.tab_size");
    assert_eq!(call(&engine, "settings.schema", json!({})).unwrap()["schema"]["type"], "object");

    // The project's file is confined like any other.
    let outside = Config { project_settings: Some("../outside.txt".into()), ..project.config() };
    let engine = Engine::new(outside).unwrap();
    assert_eq!(call(&engine, "settings.get", json!({"id": "editor.tab_size"})), Err(Code::OutsideRoot));
}

#[test]
fn journals_are_listed_without_their_content() {
    let project = Project::new();
    let dir = project.path("recovery");
    let engine = Engine::new(Config { recovery_dir: Some(dir.clone()), ..project.config() }).unwrap();
    assert_eq!(call(&engine, "journals", json!({})).unwrap()["journals"], json!([]));
    assert!(!dir.exists());
    let recovery = editor_text::Recovery::open(&dir).unwrap();
    for path in [project.root.join("src/a.rs"), project.path("outside.txt")] {
        let mut document = editor_text::Document::open(path, &recovery).unwrap();
        let edit = editor_text::Edit::new(0..0, "unsaved words");
        document.edit(vec![edit], editor_text::EditKind::Step).unwrap();
        assert!(document.flush_recovery());
        // Dropped with unsaved work, as after a crash.
    }
    drop(recovery);
    let listed = call(&engine, "journals", json!({})).unwrap();
    assert_eq!(listed["journals"][0]["path"], "src/a.rs");
    assert_eq!(listed["elsewhere"], 1);
    assert!(!listed.to_string().contains("unsaved words"));
    let none = Engine::new(project.config()).unwrap();
    assert_eq!(call(&none, "journals", json!({})), Err(Code::NotConfigured));
}
