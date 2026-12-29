//! A project folder with secrets inside and a marker file outside it. Everything
//! is in one temporary folder, also what the escape attempts aim at.

use editor_engine::{Cancel, Code, Config, Engine, Reply, Request};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

pub const OUTSIDE: &str = "OUTSIDE-MARKER";
pub const SECRET: &str = "API_KEY=hunter2";

pub struct Project {
    pub dir: tempfile::TempDir,
    pub root: PathBuf,
}

impl Project {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(dir.path().join("outside.txt"), OUTSIDE).unwrap();
        let project = Self { dir, root };
        project.write("src/a.rs", "fn one() {}\nfn two() {}\nfn three() {}\n");
        project.write("src/b.rs", "// one\n");
        project.write(".env", SECRET);
        project.write("deploy", "-----BEGIN OPENSSH PRIVATE KEY-----\nhunter2\n");
        project.write(".git/config", "url = https://token@example.com\n");
        project
    }

    pub fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        fs::write(self.root.join(path), content).unwrap();
    }

    #[allow(dead_code, reason = "not every test program reads")]
    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }

    pub fn config(&self) -> Config {
        Config { root: self.root.clone(), ..Config::default() }
    }

    #[allow(dead_code, reason = "not every test program writes")]
    pub fn writable(&self) -> Engine {
        Engine::new(Config { allow_write: true, ..self.config() }).unwrap()
    }

    /// Beside the project, not in it.
    #[allow(dead_code, reason = "not every test program looks outside")]
    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
}

/// The request as it would arrive, and the reply as it would leave.
#[allow(dead_code, reason = "not every test program calls the library")]
pub fn call(engine: &Engine, command: &str, params: Value) -> Result<Value, Code> {
    let request: Request = serde_json::from_value(json!({"command": command, "params": params})).unwrap();
    let reply: Result<Reply, _> = engine.call(&request, &Cancel::default());
    reply.map(|r| serde_json::to_value(r).unwrap()).map_err(|e| e.code)
}
