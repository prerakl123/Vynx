//! How often and how recently each item was chosen. It only nudges the ranking,
//! so anything unreadable is forgotten rather than reported.

use crate::Result;
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

/// Items remembered; the least useful are dropped first.
const KEPT: usize = 2000;
/// Larger files are not ours.
const MAX_FILE: u64 = 4 * 1024 * 1024;
const HEADER: &str = "frecency 1";

#[derive(Clone, Copy)]
struct Use {
    count: u32,
    last: u64,
}

/// Times are seconds since 1970, passed in by the caller.
pub struct Frecency {
    path: PathBuf,
    uses: HashMap<String, Use>,
}

impl Frecency {
    /// A missing or damaged file gives an empty or partial store.
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let mut bytes = Vec::new();
        // Only a regular file: opening a pipe would wait for ever.
        if std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE)
            && let Ok(file) = File::open(&path)
            && file.take(MAX_FILE).read_to_end(&mut bytes).is_err()
        {
            bytes.clear();
        }
        let text = String::from_utf8_lossy(&bytes);
        let mut lines = text.split('\n');
        let mut uses = HashMap::new();
        if lines.next() == Some(HEADER) {
            for line in lines {
                let mut parts = line.splitn(3, '\t');
                let count = parts.next().and_then(|p| p.parse().ok());
                let last = parts.next().and_then(|p| p.parse().ok());
                let key = parts.next().filter(|k| !k.is_empty() && !k.contains('\u{FFFD}'));
                if let (Some(count), Some(last), Some(key)) = (count, last, key) {
                    uses.insert(key.to_string(), Use { count, last });
                }
            }
        }
        Self { path, uses }
    }

    pub fn record(&mut self, key: &str, now: u64) {
        // A line break cannot be stored.
        if key.is_empty() || key.contains('\n') {
            return;
        }
        let entry = self.uses.entry(key.to_string()).or_insert(Use { count: 0, last: now });
        entry.count = entry.count.saturating_add(1);
        entry.last = now;
    }

    /// Added to a match score: 0 for unknown items, at most 32, which is about one
    /// well placed letter, so a clearly better match still wins.
    pub fn boost(&self, key: &str, now: u64) -> u32 {
        self.uses.get(key).map_or(0, |&used| weight(used, now))
    }

    /// Replaces the file in one step, so a crash leaves the old or the new one.
    pub fn save(&self) -> Result<()> {
        let folder = self.path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder)?;
        let mut entries: Vec<_> = self.uses.iter().collect();
        entries.sort_by(|a, b| (b.1.last, b.1.count, a.0).cmp(&(a.1.last, a.1.count, b.0)));
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        let mut out = std::io::BufWriter::new(&mut file);
        writeln!(out, "{HEADER}")?;
        for (key, used) in entries.into_iter().take(KEPT) {
            writeln!(out, "{}\t{}\t{key}", used.count, used.last)?;
        }
        out.flush()?;
        drop(out);
        file.as_file().sync_all()?;
        file.persist(&self.path).map_err(|e| e.error)?;
        Ok(())
    }
}

fn weight(used: Use, now: u64) -> u32 {
    let recent = match now.saturating_sub(used.last) {
        0..3600 => 16,
        3600..86_400 => 12,
        86_400..604_800 => 8,
        604_800..2_592_000 => 4,
        _ => 1,
    };
    recent + (used.count.max(1).ilog2() * 4).min(16)
}
