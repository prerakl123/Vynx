//! Times the text layer on a file: `cargo run --release --example measure <file>`.
//! This is only the text layer; drawing and highlighting come on top.

use editor_text::{Document, Edit, EditKind, Recovery, SaveOptions};
use std::time::{Duration, Instant};

fn memory(when: &str) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in status.lines().filter(|l| l.starts_with("VmRSS") || l.starts_with("VmHWM")) {
        println!("  {when}: {line}");
    }
}

fn percentiles(name: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |p: usize| times[(times.len() - 1) * p / 100];
    println!("{name}: median {:?}, 95% {:?}, worst {:?}", at(50), at(95), at(100));
}

fn main() -> editor_text::Result<()> {
    let path = std::env::args().nth(1).expect("usage: measure <file>");
    let dir = tempfile::tempdir_in(".")?;
    let recovery = Recovery::open(dir.path())?;
    let start = Instant::now();
    let mut document = Document::open(&path, &recovery)?;
    let lines = document.text().line_count();
    for line in 0..lines.min(40) {
        document.text().line(line)?;
    }
    println!("open and read first 40 lines: {:?} ({} bytes)", start.elapsed(), document.text().len());
    memory("opened");

    let mut times = Vec::new();
    for n in 0..500 {
        let top = (n * 7919) % lines;
        let start = Instant::now();
        for line in top..(top + 40).min(lines) {
            document.text().line(line)?;
        }
        times.push(start.elapsed());
    }
    percentiles("read 40 lines at a random place", times);

    let middle = document.text().line_range(lines / 2)?.start;
    let mut times = Vec::new();
    for n in 0..5000 {
        let at = middle + n;
        let start = Instant::now();
        document.edit(vec![Edit::new(at..at, if n % 6 == 5 { " " } else { "x" })], EditKind::Typing)?;
        let line = document.text().line_at(at)?;
        document.text().line(line)?;
        times.push(start.elapsed());
        std::thread::sleep(Duration::from_micros(200));
    }
    percentiles("type a key and read its line", times);
    memory("typed");

    let target = dir.path().join("saved");
    let start = Instant::now();
    document.save(SaveOptions { path: Some(target), overwrite: false })?;
    println!("save: {:?}", start.elapsed());
    memory("saved");
    Ok(())
}
