//! Costs of searching, for the `budgets` program.

use editor_search::{Batch, Cancel, Finder, Options, Pattern, Query, Result, search_files};
use editor_text::{Document, Recovery, Text};
use std::{fmt::Write as _, io::Write as _, ops::ControlFlow, path::Path, time::Instant};

/// The slowest key of a query typed against 100000 paths.
const PALETTE: &str = "R-05";
/// All matches in a 20 MB file read from disk.
const TEXT: &str = "search-text";
/// Searching a folder of 2000 files.
const PROJECT: &str = "search-project";

const TYPED: &str = "srcedview";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["list"] => println!("{PALETTE}\n{TEXT}\n{PROJECT}"),
        ["prepare", id, dir] => prepare(id, Path::new(dir))?,
        ["run", id, dir] => run(id, Path::new(dir))?,
        _ => {
            eprintln!("usage: budget_search list | prepare <id> <dir> | run <id> <dir>");
            std::process::exit(2);
        }
    }
    Ok(())
}

/// Varied paths like those of a large source tree, the same on every run.
fn paths(count: usize) -> String {
    const WORDS: [&str; 24] = [
        "src", "core", "editor", "view", "model", "server", "client", "util", "test", "config", "render",
        "buffer", "index", "search", "widget", "theme", "parser", "node", "async", "data", "shared", "api",
        "layout", "debug",
    ];
    let mut seed = 1u64;
    let mut random = |below: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below
    };
    let mut out = String::new();
    for n in 0..count {
        for _ in 0..2 + random(4) {
            out.push_str(WORDS[random(WORDS.len())]);
            out.push(if random(5) == 0 { '-' } else { '/' });
        }
        let (a, b) = (WORDS[random(WORDS.len())], WORDS[random(WORDS.len())]);
        let ext = ["rs", "ts", "py", "md", "json"][random(5)];
        if random(3) == 0 {
            let _ = writeln!(out, "{a}{}{}_{n}.{ext}", b[..1].to_uppercase(), &b[1..]);
        } else {
            let _ = writeln!(out, "{a}_{b}_{n}.{ext}");
        }
    }
    out
}

fn code(bytes: usize) -> String {
    let mut out = String::new();
    let mut n = 0;
    while out.len() < bytes {
        let _ = writeln!(out, "    let value_{n} = compute(value, {});", n % 977);
        n += 1;
    }
    out
}

fn prepare(id: &str, dir: &Path) -> Result<()> {
    match id {
        PALETTE => std::fs::write(dir.join("paths"), paths(100_000))?,
        TEXT => {
            let mut file = std::fs::File::create(dir.join("input"))?;
            file.write_all(code(20_000_000).as_bytes())?;
        }
        _ => {
            let content = code(8_000);
            for n in 0..2000 {
                let folder = dir.join(format!("project/m{}/s{}", n % 20, n % 7));
                std::fs::create_dir_all(&folder)?;
                std::fs::write(folder.join(format!("f{n}.rs")), &content)?;
            }
        }
    }
    Ok(())
}

fn query(pattern: &str) -> Result<Pattern> {
    Pattern::new(&Query { pattern: pattern.into(), ..Query::default() })
}

fn run(id: &str, dir: &Path) -> Result<()> {
    let cancel = Cancel::default();
    let time = match id {
        PALETTE => {
            // Two threads: the same work on every run, and modest on a small machine.
            let mut finder = Finder::new(2);
            for path in std::fs::read_to_string(dir.join("paths"))?.lines() {
                finder.push(path);
            }
            let mut worst = 0;
            for end in 1..=TYPED.len() {
                let start = Instant::now();
                let found = finder.search(&TYPED[..end], 50, &cancel)?;
                worst = worst.max(start.elapsed().as_nanos());
                assert_eq!(found.len(), 50);
            }
            worst
        }
        TEXT => {
            let recovery = Recovery::open(dir.join("recovery"))?;
            let document = Document::open(dir.join("input"), &recovery)?;
            let text: Text = document.text().clone();
            let pattern = query("compute(value, 7")?;
            let start = Instant::now();
            let count = pattern.count(&text, usize::MAX, &cancel)?;
            let time = start.elapsed().as_nanos();
            assert!(count.matches > 1000);
            document.discard();
            time
        }
        _ => {
            let pattern = query("value_42 ")?;
            // One thread, so that the count of instructions does not vary.
            let options = Options { threads: 1, ..Options::default() };
            let mut found = 0;
            let start = Instant::now();
            search_files(&dir.join("project"), &pattern, &options, &[], &cancel, |batch| {
                if let Batch::Found(files) = batch {
                    found += files.iter().map(|f| f.lines.len()).sum::<usize>();
                }
                ControlFlow::Continue(())
            })?;
            let time = start.elapsed().as_nanos();
            assert_eq!(found, 2000);
            time
        }
    };
    println!("{id} {time}");
    Ok(())
}
