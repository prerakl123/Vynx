//! Checks measured costs against the limits. Run it with
//! `cargo run --release -p budgets -- [--limits <budgets.csv>] [--strict]`.
//!
//! What to measure comes from programs named `crates/*/examples/budget_*.rs`:
//!
//! - `list` prints the ids it can measure, one per line;
//! - `prepare <id> <dir>` creates the input files;
//! - `run <id> <dir>` does the work once and prints `<id> <nanoseconds>`.
//!
//! **Instructions** decide whether a change passes, because they hardly vary on
//! shared machines. This needs valgrind. More than 5% over `baseline.csv` fails: make
//! it cheaper, or raise the baseline and write the reason beside it.
//!
//! **Times** are always shown, but only `--strict` fails on them, because it needs a
//! quiet machine. Limits for the slowest computers (tier T0) are compared with five
//! times the time measured here, until there is a real one to test on.

mod table;

use std::{
    error::Error,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};
use table::{duration, read_table};

const RUNS: usize = 15;
const ALLOWED_RISE: f64 = 1.05;
const T0_SLOWDOWN: f64 = 5.0;
const BASELINE: &str = "crates/budgets/baseline.csv";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct Limit {
    id: String,
    what: String,
    target: f64,
    hard: f64,
    tier: String,
}

fn main() -> ExitCode {
    match check() {
        Ok(problems) if problems.is_empty() => {
            println!("\nAll budget checks passed.");
            ExitCode::SUCCESS
        }
        Ok(problems) => {
            println!("\nBudget checks failed:");
            problems.iter().for_each(|p| println!("- {p}"));
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn check() -> Result<Vec<String>> {
    let (mut limits, mut strict) = (None, false);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--limits" => limits = Some(read_limits(&args.next().ok_or("--limits needs a file")?)?),
            "--strict" => strict = true,
            _ => return Err(format!("unknown option {arg}").into()),
        }
    }
    if strict && limits.is_none() {
        return Err("--strict needs --limits".into());
    }
    let baseline = read_table(&std::fs::read_to_string(BASELINE)?, ["id", "instructions"])?;
    let count = Command::new("valgrind").arg("--version").output().is_ok_and(|o| o.status.success());
    if !count {
        println!("valgrind is not installed, so instructions are not checked.\n");
    }

    let mut problems = Vec::new();
    println!(
        "{:<14} {:>12} {:>12} {:>12} {:>15}  what",
        "id", "median", "slowest", "hard limit", "instructions"
    );
    for program in programs()? {
        for id in output(Command::new(&program).arg("list"))?.lines() {
            // Not the system folder for temporary files, which may be in memory.
            let dir = tempfile::tempdir_in(program.parent().unwrap_or(&program))?;
            output(Command::new(&program).args(["prepare", id]).arg(dir.path()))?;
            let run = || time_once(&program, id, dir.path());
            run()?; // Fills the disk cache; limits are for a warm one.
            let mut times = (0..RUNS).map(|_| run()).collect::<Result<Vec<f64>>>()?;
            times.sort_by(f64::total_cmp);
            let (median, slowest) = (times[RUNS / 2], times[RUNS - 1]);

            let limit = limits.iter().flatten().find(|l| l.id == id);
            let instructions = if count { Some(instructions(&program, id, dir.path())?) } else { None };
            println!(
                "{id:<14} {:>12} {:>12} {:>12} {:>15}  {}",
                ms(median),
                ms(slowest),
                limit.map_or("-".into(), |l| format!("{} {}", ms(l.hard), l.tier)),
                instructions.map_or("-".into(), |n| n.to_string()),
                limit.map_or("", |l| &l.what),
            );

            if let Some(limit) = limit {
                let slowdown = if limit.tier == "T0" { T0_SLOWDOWN } else { 1.0 };
                let expected = median * slowdown;
                let note = format!("{id}: expected {} on {}", ms(expected), limit.tier);
                if expected > limit.hard {
                    let text = format!("{note}, over the hard limit of {}", ms(limit.hard));
                    if strict { problems.push(text) } else { println!("  warning: {text}") }
                } else if expected > limit.target {
                    println!("  note: {note}, over the target of {}", ms(limit.target));
                }
            } else if limits.is_some() && id.starts_with("L-") {
                problems.push(format!("{id}: no row in the budget file"));
            }

            let Some(now) = instructions else { continue };
            match baseline.iter().find(|row| row[0] == id) {
                None => problems.push(format!("{id}: add `{id},{now},first measurement` to {BASELINE}")),
                Some(row) => {
                    let before: u64 = row[1].parse()?;
                    let change = now as f64 / before as f64;
                    if change > ALLOWED_RISE {
                        let rise = (change - 1.0) * 100.0;
                        problems.push(format!("{id}: {now} instructions, {rise:.1}% more than {before}"));
                    } else if change < 1.0 / ALLOWED_RISE {
                        println!("  note: {id} got cheaper; lower its baseline from {before} to {now}");
                    }
                }
            }
        }
    }
    Ok(problems)
}

fn ms(ns: f64) -> String {
    format!("{:.3} ms", ns / 1e6)
}

fn read_limits(path: &str) -> Result<Vec<Limit>> {
    let rows = read_table(&std::fs::read_to_string(path)?, ["id", "what", "target", "hard_limit", "tier"])?;
    // Rows about memory, size or percentages are checked elsewhere.
    let timed = rows.into_iter().filter_map(|[id, what, target, hard, tier]| {
        Some(Limit { id, what, target: duration(&target)?, hard: duration(&hard)?, tier })
    });
    Ok(timed.collect())
}

/// Builds every `budget_*` example and returns the paths of the programs.
fn programs() -> Result<Vec<PathBuf>> {
    let mut names = Vec::new();
    for folder in std::fs::read_dir("crates").map_err(|_| "run this from the top folder of the repository")? {
        let Ok(files) = std::fs::read_dir(folder?.path().join("examples")) else { continue };
        for file in files {
            let path = file?.path();
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            if stem.starts_with("budget_") && path.extension().is_some_and(|e| e == "rs") {
                names.push(stem.to_string());
            }
        }
    }
    names.sort();
    let mut build = Command::new("cargo");
    build.args(["build", "--release", "--locked", "--workspace"]);
    names.iter().for_each(|n| {
        build.args(["--example", n]);
    });
    if names.is_empty() || !build.status()?.success() {
        return Err("could not build the budget programs".into());
    }
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or("target".into(), PathBuf::from);
    let folder = std::path::absolute(target.join("release/examples"))?;
    Ok(names.iter().map(|n| folder.join(n).with_extension(std::env::consts::EXE_EXTENSION)).collect())
}

fn output(command: &mut Command) -> Result<String> {
    let out = command.output()?;
    if !out.status.success() {
        return Err(format!("{command:?} failed: {}", String::from_utf8_lossy(&out.stderr)).into());
    }
    Ok(String::from_utf8(out.stdout)?)
}

fn time_once(program: &Path, id: &str, dir: &Path) -> Result<f64> {
    let text = output(Command::new(program).args(["run", id]).arg(dir))?;
    let time = text.trim().strip_prefix(id).and_then(|t| t.trim().parse().ok());
    time.ok_or_else(|| format!("{id}: unexpected output {text:?}").into())
}

/// Instructions for one run, without those needed just to start the program.
fn instructions(program: &Path, id: &str, dir: &Path) -> Result<u64> {
    let count = |args: &[&std::ffi::OsStr]| -> Result<u64> {
        let mut command = Command::new("valgrind");
        command.args(["--tool=cachegrind", "--cache-sim=no", "--cachegrind-out-file=/dev/null"]);
        let out = command.arg(program).args(args).output()?;
        let text = String::from_utf8_lossy(&out.stderr);
        let total = text.lines().find_map(|l| l.split_once("I refs:")).map(|(_, n)| n.replace(',', ""));
        match total.and_then(|n| n.trim().parse().ok()) {
            Some(n) if out.status.success() => Ok(n),
            _ => Err(format!("valgrind failed for {id}: {text}").into()),
        }
    };
    let start = count(&["list".as_ref()])?;
    let run = count(&["run".as_ref(), id.as_ref(), dir.as_os_str()])?;
    Ok(run.saturating_sub(start))
}
