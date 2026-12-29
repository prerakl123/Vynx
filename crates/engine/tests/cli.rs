//! The program itself.

mod common;

use common::{Project, SECRET};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Command, Output, Stdio},
};

fn command(project: &Project, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_editor-engine"));
    command.current_dir(&project.root).args(args);
    command.env_remove("EDITOR_USER_SETTINGS").env_remove("EDITOR_RECOVERY_DIR");
    command
}

fn run(project: &Project, args: &[&str], input: &str) -> Output {
    let mut command = command(project, args);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    // A command that refuses its arguments may not read at all.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn lines(output: &Output) -> Vec<Value> {
    text(&output.stdout).lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn json_of(project: &Project, args: &[&str]) -> (i32, Value) {
    let output = run(project, args, "");
    let mut all = lines(&output);
    assert_eq!(all.len(), 1, "{args:?}: {} {}", text(&output.stdout), text(&output.stderr));
    (output.status.code().unwrap(), all.remove(0))
}

#[test]
fn reads_lists_finds_and_searches() {
    let project = Project::new();
    let out = run(&project, &["read", "src/a.rs", "--lines", "2"], "");
    assert_eq!(text(&out.stdout), "fn two() {}\n");
    assert_eq!(text(&run(&project, &["list", "src"], "").stdout), "src/a.rs\nsrc/b.rs\n");
    assert!(text(&run(&project, &["find", "brs"], "").stdout).starts_with("src/b.rs\n"));
    let out = run(&project, &["search", "two", "src"], "");
    assert_eq!(text(&out.stdout), "src/a.rs:2:4: fn two() {}\n");
    let out = run(&project, &["search", "hunter2", "--hidden"], "");
    assert_eq!(text(&out.stdout), "");
    assert!(text(&out.stderr).contains("withheld: 2 files"));
    let out = run(&project, &["--allow-secrets", "read", ".env"], "");
    assert_eq!(text(&out.stdout), SECRET);

    let (code, found) = json_of(&project, &["--json", "search", "one", "--case", "--word"]);
    assert_eq!((code, &found["v"], &found["ok"]), (0, &json!(1), &json!(true)));
    assert_eq!(found["result"]["count"], 2);
    let out = run(&project, &["--json-lines", "search", "one"], "");
    let all = lines(&out);
    let (last, parts) = all.split_last().unwrap();
    assert!(parts.iter().all(|p| p["part"]["matches"].is_array()) && !parts.is_empty());
    assert_eq!((&last["ok"], &last["result"]["matches"]), (&json!(true), &json!([])));
}

#[test]
fn each_failure_has_its_own_exit_code() {
    let project = Project::new();
    for (args, code, exit) in [
        (&["read", "nothing"][..], "not_found", 3),
        (&["read", "../outside.txt"], "outside_root", 4),
        (&["read", ".env"], "withheld", 5),
        (&["read", "src"], "not_a_file", 8),
        (&["search", "(", "--regex"], "bad_pattern", 16),
        (&["settings", "get", "no.such"], "unknown_setting", 17),
        (&["journals"], "not_configured", 22),
        (&["explode"], "bad_request", 2),
        (&["read"], "bad_request", 2),
        (&["read", "src/a.rs", "--write"], "bad_request", 2),
        (&["read", "src/a.rs", "extra"], "bad_request", 2),
        (&["list", "--limit", "many"], "bad_request", 2),
        (&["list", "--allow-everything"], "bad_request", 2),
    ] {
        let (status, reply) = json_of(&project, &[&["--json"], args].concat());
        assert_eq!((status, &reply["error"]["code"]), (exit, &json!(code)), "{args:?} {reply}");
        let plain = run(&project, args, "");
        assert_eq!(plain.status.code(), Some(exit), "{args:?}");
        assert!(plain.stdout.is_empty() && text(&plain.stderr).starts_with(&format!("error: {code}")));
    }
    assert!(text(&run(&project, &["--help"], "").stdout).starts_with("usage:"));
}

#[test]
fn edits_replaces_and_changes_settings() {
    let project = Project::new();
    let (_, read) = json_of(&project, &["--json", "read", "src/a.rs"]);
    let identity = read["result"]["identity"].as_str().unwrap();
    let edits = r#"[{"n":1,"start_line":1,"end_line":1,"text":"fn uno() {}\n"}]"#;
    let args = ["edit", "src/a.rs", "--expect", identity];
    let write = [&args[..], &["--write"]].concat();
    let dry = run(&project, &args, edits);
    assert!(text(&dry.stdout).contains("+fn uno() {}"), "{}", text(&dry.stderr));
    assert!(project.read("src/a.rs").starts_with("fn one"));
    let done = run(&project, &write, edits);
    assert!(done.status.success(), "{}", text(&done.stderr));
    assert!(project.read("src/a.rs").starts_with("fn uno"));
    assert_eq!(run(&project, &write, edits).status.code(), Some(7));

    let replace = ["replace", r"fn (\w+)", "pub fn $1", "src", "--regex"];
    let dry = run(&project, &replace, "");
    assert!(text(&dry.stdout).contains("+pub fn two() {}"), "{}", text(&dry.stderr));
    assert!(project.read("src/a.rs").starts_with("fn uno"));
    assert!(run(&project, &[&replace[..], &["--write"]].concat(), "").status.success());
    assert_eq!(project.read("src/a.rs"), "pub fn uno() {}\npub fn two() {}\npub fn three() {}\n");

    let user = project.path("settings/user.toml");
    let user = user.to_str().unwrap();
    let settings =
        |rest: &[&str]| run(&project, &[&["--user-settings", user, "settings"], rest].concat(), "");
    let set = settings(&["set", "editor.tab_size", "2", "--write"]);
    assert!(set.status.success(), "{}", text(&set.stderr));
    // A number given for a text setting stays text.
    assert!(settings(&["set", "appearance.theme", "123", "--write"]).status.success());
    assert_eq!(text(&settings(&["get", "editor.tab_size"]).stdout), "2\n");
    let explain = text(&settings(&["explain", "appearance.theme"]).stdout);
    assert!(explain.contains("\"123\" (from user)"), "{explain}");
}

#[test]
fn a_file_changed_by_another_program_is_not_overwritten() {
    let project = Project::new();
    let (_, read) = json_of(&project, &["--json", "read", "src/b.rs"]);
    project.write("src/b.rs", "// someone else\n");
    let edits = r#"[{"n":1,"start":0,"end":0,"text":"x"}]"#;
    let identity = read["result"]["identity"].as_str().unwrap();
    let out = run(&project, &["edit", "src/b.rs", "--expect", identity, "--write"], edits);
    assert_eq!(out.status.code(), Some(7));
    assert_eq!(project.read("src/b.rs"), "// someone else\n");
}

#[test]
fn serves_until_the_input_closes() {
    let project = Project::new();
    let mut command = command(&project, &["serve"]);
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |request: Value| {
        writeln!(input, "{request}").unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    let read = ask(json!({"id": 1, "command": "read", "params": {"path": "src/b.rs"}}));
    assert_eq!(read["result"]["content"], "// one\n");
    let edit = json!({"path": "src/b.rs", "identity": read["result"]["identity"], "write": true,
                      "edits": [{"n": 1, "start": 0, "end": 0, "text": "x"}]});
    // Started without --allow-write, so no request can write.
    let refused = ask(json!({"id": 2, "command": "edit", "params": edit}));
    assert_eq!(refused["error"]["code"], "write_not_allowed");
    drop(input);
    let mut rest = String::new();
    output.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "");
    assert!(child.wait().unwrap().success());
}
