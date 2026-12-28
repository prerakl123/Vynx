//! Read-only view of a large file: the OS pages it in on demand, and we keep one
//! offset per 256 lines. Typed text lives in a small overlay.
use std::{collections::HashMap, fs::File, path::Path};

const STEP: usize = 256;

pub struct Doc {
    map: memmap2::Mmap,
    index: Vec<u64>,
    pub lines: usize,
    edits: HashMap<usize, String>,
}

impl Doc {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let file = File::open(path)?;
        // SAFETY: experiment only; the test file is not modified while mapped.
        let map = unsafe { memmap2::Mmap::map(&file)? };
        let (mut index, mut lines) = (vec![0u64], 0usize);
        for at in memchr::memchr_iter(b'\n', &map) {
            lines += 1;
            if lines % STEP == 0 {
                index.push(at as u64 + 1);
            }
        }
        // Indexing touched every page; let the OS drop them again.
        #[cfg(unix)]
        // SAFETY: the mapping is read-only and file-backed, so dropped pages reload.
        unsafe {
            let _ = map.unchecked_advise(memmap2::UncheckedAdvice::DontNeed);
        }
        Ok(Self { map, index, lines: lines + 1, edits: HashMap::new() })
    }

    pub fn line(&self, n: usize) -> String {
        if let Some(s) = self.edits.get(&n) {
            return s.clone();
        }
        if n >= self.lines {
            return String::new();
        }
        let mut rest = &self.map[self.index[n / STEP] as usize..];
        for _ in 0..n % STEP {
            match memchr::memchr(b'\n', rest) {
                Some(i) => rest = &rest[i + 1..],
                None => return String::new(),
            }
        }
        let end = memchr::memchr(b'\n', rest).unwrap_or(rest.len());
        String::from_utf8_lossy(&rest[..end]).replace('\t', "    ")
    }

    #[allow(dead_code)]
    pub fn set_line(&mut self, line: usize, text: String) {
        self.edits.insert(line, text);
    }

    #[allow(dead_code)]
    pub fn insert(&mut self, line: usize, col: usize, ch: char) {
        let mut s = self.line(line);
        let at = s.char_indices().nth(col).map_or(s.len(), |(i, _)| i);
        s.insert(at, ch);
        self.edits.insert(line, s);
    }
}
