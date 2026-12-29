//! Costs of the terminal layer, for the `budgets` program. No process is started.
//! `memory` also reports what a full scrollback takes (Linux).

use editor_terminal::{Config, Screen, Size, Snapshot};
use std::{error::Error, fmt::Write, hint::black_box, path::Path, time::Instant};

/// Applying 5 MB of coloured output.
const OUTPUT: &str = "terminal-output";
/// 1000 snapshots of a 50x160 screen, each after a small change.
const SNAPSHOT: &str = "terminal-snapshot";

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["list"] => println!("{OUTPUT}\n{SNAPSHOT}"),
        ["prepare", id, dir] => {
            let bytes = if id == OUTPUT { 5_000_000 } else { 20_000 };
            std::fs::write(Path::new(dir).join("input"), output(bytes))?;
        }
        ["run", id, dir] => run(id, &std::fs::read(Path::new(dir).join("input"))?),
        ["memory"] => memory()?,
        _ => {
            eprintln!("usage: budget_terminal list | prepare <id> <dir> | run <id> <dir> | memory");
            std::process::exit(2);
        }
    }
    Ok(())
}

/// Something like a build log: colours, long lines that wrap, some non-ASCII.
fn output(bytes: usize) -> String {
    let mut text = String::new();
    for n in 0.. {
        if text.len() >= bytes {
            break;
        }
        let color = 31 + n % 6;
        let _ = write!(text, "\x1b[1;32m   Compiling\x1b[0m package-{n} v0.{}.{}\r\n", n % 17, n % 5);
        if n % 4 == 0 {
            let _ = write!(
                text,
                "\x1b[{color}mwarning\x1b[0m: \x1b[38;5;{}munused value\x1b[0m in src/module_{}.rs → café 漢字 {}\r\n",
                n % 256,
                n % 31,
                "-".repeat(n % 120),
            );
        }
        if n % 9 == 0 {
            let _ = write!(text, "\x1b[38;2;{};120;200m{:>6}\x1b[0m\tdone\r\n", n % 256, n);
        }
    }
    text
}

fn run(id: &str, input: &[u8]) {
    let mut screen = Screen::new(Size::new(50, 160), Config::default());
    let start;
    if id == OUTPUT {
        start = Instant::now();
        // In the pieces a pseudo-terminal would deliver.
        input.chunks(4096).for_each(|chunk| screen.feed(chunk));
        black_box(&screen);
    } else {
        screen.feed(input);
        let mut snapshot = Snapshot::default();
        screen.update(&mut snapshot);
        start = Instant::now();
        for n in 0..1000 {
            // A status line rewritten, and now and then a new line that scrolls.
            let change = if n % 50 == 49 { "\r\nnext " } else { "\rprogress \x1b[33m*\x1b[0m" };
            screen.feed(change.as_bytes());
            screen.update(&mut snapshot);
            black_box(&snapshot.changed);
        }
    }
    println!("{id} {}", start.elapsed().as_nanos());
}

fn resident() -> Result<f64, Box<dyn Error>> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:")).ok_or("no VmRSS")?;
    Ok(line.trim().trim_end_matches(" kB").parse::<f64>()? / 1024.0)
}

fn memory() -> Result<(), Box<dyn Error>> {
    let before = resident()?;
    let mut screen = Screen::new(Size::new(50, 120), Config::default());
    let empty = resident()?;
    for n in 0..10_050 {
        screen.feed(format!("\x1b[32m{n:<119}\x1b[0m\r\n").as_bytes());
    }
    let full = resident()?;
    let mut snapshot = Snapshot::default();
    screen.update(&mut snapshot);
    println!("history lines: {}", snapshot.history);
    println!("empty terminal: {:.1} MB", empty - before);
    println!("10000 lines of 120 columns: {:.1} MB", full - before);
    Ok(())
}
