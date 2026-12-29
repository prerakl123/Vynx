//! Measures bringing a workspace back for the budget runner: `list`, `prepare L-13 <dir>`,
//! `run L-13 <dir>`. It reads the kept file, opens 30 files and arranges them in four
//! panes, without drawing.

#[path = "../src/session.rs"]
mod session;

use editor_text::{Document, Recovery};
use editor_view::{Axis, Workspace};
use session::Session;
use std::{error::Error, fs, hint::black_box, path::Path, process::ExitCode, time::Instant};

const ID: &str = "L-13";
const FILES: usize = 30;

type Outcome<T> = Result<T, Box<dyn Error>>;

fn prepare(dir: &Path) -> Outcome<()> {
    fs::create_dir_all(dir)?;
    let recovery = Recovery::open(dir.join("recovery"))?;
    let mut work = Workspace::new(Document::new(&recovery));
    let spare = work.focused().0;
    for n in 0..FILES {
        let path = dir.join(format!("file{n}.rs"));
        fs::write(&path, format!("    let value{n} = compute({n});\n").repeat(1000))?;
        work.open(Document::open(&path, &recovery)?);
        work.select(20_000, 20_010)?;
        if [10, 20, 25].contains(&n) {
            work.split(if n == 20 { Axis::Down } else { Axis::Right });
        }
    }
    work.close_file(spare, || Document::new(&recovery));
    let session = Session::of(&work).ok_or("nothing to keep")?;
    fs::write(dir.join("workspace"), session.write())?;
    Ok(())
}

fn run(dir: &Path) -> Outcome<u128> {
    let recovery = Recovery::open(dir.join("recovery"))?;
    let start = Instant::now();
    let session = Session::read(&fs::read_to_string(dir.join("workspace"))?).ok_or("damaged")?;
    let mut work = Workspace::new(Document::new(&recovery));
    let open = |path| Document::open(path, &recovery).ok();
    let documents: Vec<_> = session.files.iter().map(open).collect();
    let ids: Vec<_> = documents.into_iter().map(|d| d.map(|d| work.open(d))).collect();
    session.arrange(&mut work, &ids)?;
    let time = start.elapsed().as_nanos();
    if work.layout().panes().len() != 4 || work.focused().2.main().head != 20_010 {
        return Err("the workspace did not come back".into());
    }
    black_box(&work);
    Ok(time)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["list"] => {
            println!("{ID}");
            Ok(())
        }
        ["prepare", ID, dir] => prepare(&Path::new(dir).join(ID)),
        ["run", ID, dir] => run(&Path::new(dir).join(ID)).map(|ns| println!("{ID} {ns}")),
        _ => Err("usage: list | prepare <ID> <dir> | run <ID> <dir>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
