//! Costs of the engine's commands, for the `budgets` program. Both go through the
//! same code as a request to `serve`.

use editor_engine::{Config, Engine, serve};
use serde_json::{Value, json};
use std::{error::Error, fmt::Write as _, fs, path::Path, time::Instant};

/// One read of a 100 KB file.
const READ: &str = "engine-read";
/// One request with 100 edits to a 1 MB file, saved.
const EDIT: &str = "engine-edit";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["list"] => println!("{READ}\n{EDIT}"),
        ["prepare", id, dir] => prepare(id, Path::new(dir))?,
        ["run", id, dir] => run(id, Path::new(dir))?,
        _ => {
            eprintln!("usage: budget_engine list | prepare <id> <dir> | run <id> <dir>");
            std::process::exit(2);
        }
    }
    Ok(())
}

/// Lines of 40 bytes each.
fn code(bytes: usize) -> String {
    let mut out = String::new();
    for n in 0..bytes / 40 {
        let _ = writeln!(out, "    let value_{n:06} = compute(value);  ");
    }
    out
}

fn engine(dir: &Path) -> Result<Engine> {
    let config = Config {
        root: dir.join("project"),
        allow_write: true,
        // On the same disk as the file, as the real folder is.
        recovery_dir: Some(dir.join("recovery")),
        ..Config::default()
    };
    Ok(Engine::new(config)?)
}

/// Sends one request and returns the result.
fn ask(engine: &Engine, request: &str) -> Result<Value> {
    let mut output = Vec::new();
    serve(engine, request.as_bytes(), &mut output)?;
    let mut reply: Value = serde_json::from_slice(&output)?;
    if reply["ok"] != true {
        return Err(reply.to_string().into());
    }
    Ok(reply["result"].take())
}

fn prepare(id: &str, dir: &Path) -> Result<()> {
    fs::create_dir(dir.join("project"))?;
    let content = code(if id == READ { 100_000 } else { 1_000_000 });
    fs::write(dir.join("project/file.rs"), &content)?;
    fs::write(dir.join("master"), content)?;
    let read = ask(&engine(dir)?, r#"{"id":1,"command":"read","params":{"path":"file.rs","max_bytes":4}}"#)?;
    fs::write(dir.join("identity"), read["identity"].as_str().ok_or("no identity")?)?;
    Ok(())
}

fn run(id: &str, dir: &Path) -> Result<()> {
    let request = if id == READ {
        json!({"id": 1, "command": "read", "params": {"path": "file.rs"}})
    } else {
        // The last run changed it.
        fs::copy(dir.join("master"), dir.join("project/file.rs"))?;
        let edits: Vec<Value> = (0..100)
            .map(|n| json!({"n": n, "start_line": n * 250 + 1, "end_line": n * 250 + 1, "text": "// changed\n"}))
            .collect();
        let identity = fs::read_to_string(dir.join("identity"))?;
        json!({"id": 1, "command": "edit",
               "params": {"path": "file.rs", "identity": identity, "edits": edits, "write": true}})
    };
    let request = request.to_string();
    let start = Instant::now();
    let result = ask(&engine(dir)?, &request)?;
    let time = start.elapsed().as_nanos();
    match id {
        READ => assert_eq!(result["line_count"], 2500),
        _ => assert_eq!((&result["written"], &result["edits"]), (&json!(true), &json!(100))),
    }
    println!("{id} {time}");
    Ok(())
}
