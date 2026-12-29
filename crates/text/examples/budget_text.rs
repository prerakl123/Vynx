//! Costs of the text layer, for the `budgets` program.

use editor_text::{Document, Edit, EditKind, Recovery, Result};
use std::{io::Write, path::Path, time::Instant};

/// Opening a 100 MB file and reading the first screen.
const OPEN: &str = "R-03";
/// 1000 keys typed in the middle of a 1 MB file, reading the line after each.
const TYPE: &str = "text-type";
/// Bringing back 1000 unsaved edits after a crash.
const RECOVER: &str = "text-recover";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["list"] => println!("{OPEN}\n{TYPE}\n{RECOVER}"),
        ["prepare", id, dir] => prepare(id, Path::new(dir))?,
        ["run", id, dir] => run(id, Path::new(dir))?,
        _ => {
            eprintln!("usage: budget_text list | prepare <id> <dir> | run <id> <dir>");
            std::process::exit(2);
        }
    }
    Ok(())
}

fn prepare(id: &str, dir: &Path) -> Result<()> {
    let bytes = if id == OPEN { 100_000_000 } else { 1_000_000 };
    let mut file = std::io::BufWriter::new(std::fs::File::create(dir.join("input"))?);
    let (mut written, mut n) = (0, 0);
    while written < bytes {
        let line = format!("    value_{n} = compute(value, {})\n", n % 977);
        file.write_all(line.as_bytes())?;
        written += line.len();
        n += 1;
    }
    file.flush()?;
    if id == RECOVER {
        // Dropping a document with unsaved edits leaves its journal, like a crash.
        type_keys(&mut Document::open(dir.join("input"), &Recovery::open(dir.join("crashed"))?)?)?;
    }
    Ok(())
}

fn type_keys(document: &mut Document) -> Result<()> {
    let middle = document.text().line_range(document.text().line_count() / 2)?.start;
    for n in 0..1000 {
        let at = middle + n;
        document.edit(vec![Edit::new(at..at, if n % 6 == 5 { " " } else { "x" })], EditKind::Typing)?;
        let line = document.text().line_at(at)?;
        std::hint::black_box(document.text().line(line)?);
    }
    Ok(())
}

fn run(id: &str, dir: &Path) -> Result<()> {
    if id == RECOVER {
        // Recovery consumes the journal, so each run works on a copy.
        let copy = tempfile::tempdir_in(dir)?;
        for entry in std::fs::read_dir(dir.join("crashed"))? {
            let entry = entry?;
            std::fs::copy(entry.path(), copy.path().join(entry.file_name()))?;
        }
        let start = Instant::now();
        let recovery = Recovery::open(copy.path())?;
        let pending = recovery.pending()?.pop().expect("prepare left a journal");
        let document = Document::restore(pending, &recovery)?.document;
        println!("{id} {}", start.elapsed().as_nanos());
        assert_eq!(document.text().len() as u64, std::fs::metadata(dir.join("input"))?.len() + 1000);
        document.discard();
        return Ok(());
    }
    let recovery = Recovery::open(dir.join("recovery"))?;
    let start = Instant::now();
    let mut document = Document::open(dir.join("input"), &recovery)?;
    if id == OPEN {
        for line in 0..40 {
            std::hint::black_box(document.text().line(line)?);
        }
    } else {
        type_keys(&mut document)?;
    }
    println!("{id} {}", start.elapsed().as_nanos());
    document.discard();
    Ok(())
}
