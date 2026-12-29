//! Searches a large file and shows time, memory and how fast cancelling works:
//! `cargo run --release -p editor-search --example measure_search -- <file> <pattern>...`

use editor_search::{Cancel, Error, Pattern, Query};
use editor_text::{Document, Recovery};
use std::time::{Duration, Instant};

fn memory() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status.lines().find(|l| l.starts_with("VmHWM")).unwrap_or("memory unknown").to_string()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("usage: measure_search <file> <pattern>...")?;
    let dir = tempfile::tempdir()?;
    let recovery = Recovery::open(dir.path())?;
    let document = Document::open(path, &recovery)?;
    let text = document.text();
    println!("opened {} bytes, {}", text.len(), memory());
    for source in args {
        let pattern = Pattern::new(&Query { pattern: source.clone(), regex: true, ..Query::default() })?;
        let start = Instant::now();
        let count = pattern.count(text, usize::MAX, &Cancel::default())?;
        println!("{source}: {} matches in {:?}, {}", count.matches, start.elapsed(), memory());

        let cancel = Cancel::default();
        let (result, delay) = std::thread::scope(|scope| {
            let worker = scope.spawn(|| pattern.count(text, usize::MAX, &cancel));
            std::thread::sleep(Duration::from_millis(5));
            let start = Instant::now();
            cancel.cancel();
            (worker.join(), start.elapsed())
        });
        match result {
            Ok(Err(Error::Cancelled)) => println!("  cancelled in {delay:?}"),
            _ => println!("  finished before it could be cancelled"),
        }
    }
    Ok(())
}
