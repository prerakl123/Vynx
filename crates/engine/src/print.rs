//! Output for people. Scripts should ask for JSON.

use editor_engine::{Name, Reply, Withheld};
use std::io::{self, Write};

/// A path as the system spells it, so that it can be used again.
fn path(out: &mut impl Write, name: &Name) -> io::Result<()> {
    #[cfg(unix)]
    return out.write_all(std::os::unix::ffi::OsStrExt::as_bytes(name.0.as_os_str()));
    #[cfg(not(unix))]
    return write!(out, "{}", name.0.to_string_lossy().replace('\\', "/"));
}

fn withheld(withheld: &Withheld) {
    if withheld.count > 0 {
        eprintln!("withheld: {} files that may hold secrets", withheld.count);
    }
}

pub fn reply(out: &mut impl Write, reply: &Reply) -> io::Result<()> {
    match reply {
        Reply::Read(r) => {
            out.write_all(&r.content.0)?;
            if let Some(next) = r.next {
                eprintln!("cut: read on with --bytes {next}:");
            }
        }
        Reply::List(r) => {
            for file in &r.files {
                path(out, file)?;
                out.write_all(b"\n")?;
            }
            if r.capped {
                eprintln!("cut: more than {} files", r.count);
            }
        }
        Reply::Find(r) => {
            for found in &r.matches {
                path(out, &found.path)?;
                out.write_all(b"\n")?;
            }
        }
        Reply::Search(r) => {
            for file in &r.matches {
                for line in &file.lines {
                    path(out, &file.path)?;
                    writeln!(out, ":{}:{}: {}", line.line, line.column, line.preview)?;
                }
            }
            if r.capped {
                eprintln!("cut: stopped after {} matches", r.count);
            }
            withheld(&r.withheld);
        }
        Reply::Replace(r) => {
            for change in &r.changes {
                out.write_all(&change.diff.0)?;
                if change.diff_truncated {
                    eprintln!("cut: the diff of a file is longer than shown");
                }
            }
            let done = if r.written > 0 { "written" } else { "not written (--write applies)" };
            eprintln!("{} replacements in {} files, {done}", r.replacements, r.files);
            withheld(&r.withheld);
        }
        Reply::Edit(r) => {
            out.write_all(&r.diff.0)?;
            if r.diff_truncated {
                eprintln!("cut: the diff is longer than shown");
            }
            let done = if r.written { "written" } else { "not written (--write applies)" };
            eprintln!("{done}; identity {}", r.identity_after);
        }
        Reply::Setting(r) => {
            writeln!(out, "{}", r.value)?;
            r.problems.iter().for_each(|p| eprintln!("{p}"));
        }
        Reply::Explain(r) => {
            writeln!(out, "{} = {} (from {})", r.id, r.value, r.winner)?;
            for l in &r.layers {
                write!(out, "  {}: {}", l.layer, l.value)?;
                if let Some(file) = &l.file {
                    write!(out, "  ")?;
                    path(out, file)?;
                    write!(out, ":{}", l.line)?;
                }
                out.write_all(b"\n")?;
            }
            r.problems.iter().for_each(|p| eprintln!("{p}"));
        }
        Reply::SettingsList(r) => {
            for s in &r.settings {
                writeln!(out, "{} = {}  {}", s.id, s.value, s.description)?;
            }
            r.problems.iter().for_each(|p| eprintln!("{p}"));
        }
        Reply::SettingsSet(r) => {
            let done = if r.written { "written" } else { "not written (--write applies)" };
            writeln!(out, "{} = {}: {done}", r.id, r.value)?;
        }
        Reply::Schema(r) => writeln!(out, "{:#}", r.schema)?,
        Reply::Journals(r) => {
            for journal in &r.journals {
                path(out, &journal.path)?;
                out.write_all(b"\n")?;
            }
            if r.elsewhere > 0 {
                eprintln!("{} more for files outside the root or never saved", r.elsewhere);
            }
        }
    }
    out.flush()
}
