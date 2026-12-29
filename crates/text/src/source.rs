//! Where the bytes of a piece live: in memory, or in a large file read on demand.

use crate::{Error, Result};
use std::{
    collections::VecDeque,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Files are split into blocks of this size. No piece crosses a block edge.
pub(crate) const BLOCK: usize = 16 * 1024;
/// Files up to this size are held in memory; larger ones are read on demand.
pub(crate) const IN_MEMORY: usize = 4 * 1024 * 1024;
/// Blocks kept per large file (512 KB).
const CACHED: usize = 32;

/// Length and checksum of a whole file, used to tell whether it changed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Identity {
    pub len: u64,
    pub crc: u32,
}

/// A large file. Reads are checked against checksums taken when it was opened, so
/// a change made in place by another program gives an error, never wrong text.
/// (Memory-mapping would crash or silently show the new bytes instead.)
pub(crate) struct FileSource {
    state: Mutex<State>,
    checksums: Vec<u32>,
    len: usize,
}

struct State {
    file: File,
    /// Most recently used last.
    cache: VecDeque<(usize, Arc<[u8]>)>,
}

impl FileSource {
    pub fn new(file: File, checksums: Vec<u32>, len: usize) -> Self {
        let state = Mutex::new(State { file, cache: VecDeque::new() });
        Self { state, checksums, len }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn block(&self, n: usize) -> Result<Arc<[u8]>> {
        let mut state = self.lock();
        if let Some(i) = state.cache.iter().position(|(m, _)| *m == n) {
            let hit = state.cache.remove(i).expect("index came from position");
            let data = hit.1.clone();
            state.cache.push_back(hit);
            return Ok(data);
        }
        let data: Arc<[u8]> = self.read_block(&mut state.file, n)?.into();
        if state.cache.len() == CACHED {
            state.cache.pop_front();
        }
        state.cache.push_back((n, data.clone()));
        Ok(data)
    }

    fn read_block(&self, file: &mut File, n: usize) -> Result<Vec<u8>> {
        let start = n * BLOCK;
        let mut data = vec![0; BLOCK.min(self.len - start)];
        file.seek(SeekFrom::Start(start as u64))?;
        file.read_exact(&mut data).map_err(|e| match e.kind() {
            std::io::ErrorKind::UnexpectedEof => Error::SourceChanged,
            _ => Error::Io(e),
        })?;
        if crc32fast::hash(&data) != self.checksums[n] {
            return Err(Error::SourceChanged);
        }
        Ok(data)
    }

    /// Copies the content to `copy` and reads from there from now on. Needed before
    /// overwriting the original in place.
    pub fn move_to(&self, mut copy: File) -> Result<()> {
        let mut state = self.lock();
        for n in 0..self.checksums.len() {
            let data = self.read_block(&mut state.file, n)?;
            copy.write_all(&data)?;
        }
        state.file = copy;
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) enum Source {
    Memory(Arc<[u8]>),
    File(Arc<FileSource>),
}

/// A run of bytes in a source, at most [`BLOCK`] long.
#[derive(Clone)]
pub(crate) struct Piece {
    pub source: Source,
    pub start: usize,
    pub len: usize,
    pub newlines: usize,
}

impl Piece {
    pub fn memory(data: Arc<[u8]>, start: usize, len: usize) -> Self {
        let newlines = count_newlines(&data[start..start + len]);
        Self { source: Source::Memory(data), start, len, newlines }
    }

    pub fn with<R>(&self, f: impl FnOnce(&[u8]) -> R) -> Result<R> {
        match &self.source {
            Source::Memory(data) => Ok(f(&data[self.start..self.start + self.len])),
            Source::File(file) => {
                let data = file.block(self.start / BLOCK)?;
                let at = self.start % BLOCK;
                Ok(f(&data[at..at + self.len]))
            }
        }
    }

    pub fn split(&self, at: usize) -> Result<(Piece, Piece)> {
        let before = self.with(|b| count_newlines(&b[..at]))?;
        let part = |start, len, newlines| Piece { source: self.source.clone(), start, len, newlines };
        Ok((part(self.start, at, before), part(self.start + at, self.len - at, self.newlines - before)))
    }
}

pub(crate) fn count_newlines(bytes: &[u8]) -> usize {
    memchr::memchr_iter(b'\n', bytes).count()
}
