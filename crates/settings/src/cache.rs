//! Compiled binary caches of text files.
//!
//! A cache holds, for every source file, its size, modification time and parsed
//! form. It is only ever an optimisation: anything unexpected in it (cut short,
//! changed bytes, another version) makes it count as absent.

use crate::Detail;
use std::{
    fs::{self, File, Metadata},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAGIC: &[u8; 4] = b"CFGC";
/// Raise this when the layout or the meaning of anything stored changes.
const VERSION: u32 = 2;
/// Larger configuration files are refused.
pub(crate) const MAX_SOURCE: u64 = 1 << 20;
const MAX_CACHE: u64 = 64 << 20;
/// A file written this recently may change again without its time moving, so its
/// content is compared as well.
const RACY: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Writer(Vec<u8>);

impl Writer {
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
    pub fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn bytes(&mut self, v: &[u8]) {
        self.u32(v.len() as u32);
        self.0.extend_from_slice(v);
    }
    pub fn str(&mut self, v: &str) {
        self.bytes(v.as_bytes());
    }
    pub fn opt_str(&mut self, v: Option<&str>) {
        self.u8(v.is_some() as u8);
        if let Some(v) = v {
            self.str(v);
        }
    }
    pub fn list<T>(&mut self, items: &[T], each: impl Fn(&T, &mut Writer)) {
        self.u32(items.len() as u32);
        for item in items {
            each(item, self);
        }
    }
}

/// Every read is checked, so wrong lengths cannot panic or reserve huge memory.
pub(crate) struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }
    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    pub fn str(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?.to_vec()).ok()
    }
    pub fn opt_str(&mut self) -> Option<Option<String>> {
        match self.u8()? {
            0 => Some(None),
            1 => Some(Some(self.str()?)),
            _ => None,
        }
    }
    pub fn list<T>(&mut self, each: impl Fn(&mut Reader<'a>) -> Option<T>) -> Option<Vec<T>> {
        let n = self.u32()? as usize;
        // Grown one by one: the count is not trusted.
        let mut out = Vec::with_capacity(n.min(self.0.len()).min(1024));
        for _ in 0..n {
            out.push(each(self)?);
        }
        Some(out)
    }
}

/// Size and modification time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    len: u64,
    secs: u64,
    nanos: u32,
}

impl Stamp {
    fn of(meta: &Metadata) -> Self {
        let time = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
        Self { len: meta.len(), secs: time.as_secs(), nanos: time.subsec_nanos() }
    }

    /// `None` when there is no file.
    pub fn read(path: &Path) -> Option<Self> {
        match fs::metadata(path) {
            Ok(meta) => Some(Self::of(&meta)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(_) => Some(Self { len: u64::MAX, secs: 0, nanos: 0 }),
        }
    }

    fn recent(self) -> bool {
        let modified = UNIX_EPOCH.checked_add(Duration::new(self.secs, self.nanos));
        // A time in the future also counts as recent.
        modified.is_none_or(|m| SystemTime::now().duration_since(m).map_or(true, |age| age < RACY))
    }
}

/// The content of a source file, or why there is none.
pub(crate) enum Content {
    Absent,
    Text(Vec<u8>),
    Failed(Detail),
}

pub(crate) fn read_source(path: &Path) -> Content {
    let read = || -> io::Result<std::result::Result<Vec<u8>, Detail>> {
        // Checked before opening, because opening a pipe can wait forever.
        if !fs::metadata(path)?.is_file() {
            return Ok(Err(Detail::NotAFile));
        }
        let mut data = Vec::new();
        File::open(path)?.take(MAX_SOURCE + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_SOURCE {
            return Ok(Err(Detail::TooLarge));
        }
        Ok(Ok(data))
    };
    match read() {
        Ok(Ok(data)) => Content::Text(data),
        Ok(Err(reason)) => Content::Failed(reason),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Content::Absent,
        Err(e) => Content::Failed(e.to_string().into()),
    }
}

/// What one configuration file cost at the last load, for the startup report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cost {
    pub file: PathBuf,
    pub time: Duration,
    /// The compiled form was still good, so nothing was parsed.
    pub cached: bool,
    pub exists: bool,
}

/// What a source file looked like when it was parsed, and the result.
#[derive(Clone)]
pub(crate) struct Unit<T> {
    pub stamp: Option<Stamp>,
    /// The stamp alone cannot be trusted; compare `crc` too.
    racy: bool,
    crc: u32,
    pub data: T,
    /// How long the last look at the file took, and whether `data` was reused.
    took: Duration,
    kept: bool,
}

pub(crate) trait Packed: Sized {
    fn write(&self, w: &mut Writer);
    fn read(r: &mut Reader) -> Option<Self>;
}

impl<T> Unit<T> {
    /// `old` if the file is unchanged (and `true`), else a newly parsed unit.
    pub fn reuse(
        old: Option<Self>,
        path: &Path,
        dirty: &mut bool,
        parse: impl FnOnce(Content) -> T,
    ) -> (Self, bool) {
        let began = Instant::now();
        let old = old.and_then(|mut unit| unit.fresh(path, dirty).then_some(unit));
        let (mut unit, kept) = match old {
            Some(unit) => (unit, true),
            None => (Self::build(path, parse), false),
        };
        (unit.took, unit.kept) = (began.elapsed(), kept);
        (unit, kept)
    }

    pub fn cost(&self, file: &Path) -> Cost {
        Cost { file: file.to_path_buf(), time: self.took, cached: self.kept, exists: self.stamp.is_some() }
    }

    /// Data built into the program; the cache key must identify its version.
    pub fn fixed(data: T) -> Self {
        Self { stamp: None, racy: false, crc: 0, data, took: Duration::ZERO, kept: false }
    }

    /// Reads and parses `path`. The stamp is taken first, so that a change made
    /// while reading is noticed next time.
    pub fn build(path: &Path, parse: impl FnOnce(Content) -> T) -> Self {
        let stamp = Stamp::read(path);
        let content = read_source(path);
        let (crc, failed) = match &content {
            Content::Text(data) => (crc32fast::hash(data), false),
            Content::Absent => (0, false),
            // Permissions can change without the stamp changing.
            Content::Failed(_) => (0, true),
        };
        let racy = failed || stamp.is_some_and(Stamp::recent);
        Self { stamp, racy, crc, data: parse(content), took: Duration::ZERO, kept: false }
    }

    /// Whether the file is still as it was. Sets `dirty` if the cache should be
    /// rewritten so that later loads need not read the file.
    fn fresh(&mut self, path: &Path, dirty: &mut bool) -> bool {
        if Stamp::read(path) != self.stamp {
            return false;
        }
        if !self.racy {
            return true;
        }
        let same = matches!(read_source(path), Content::Text(d) if crc32fast::hash(&d) == self.crc);
        if same && !self.stamp.is_some_and(Stamp::recent) {
            self.racy = false;
            *dirty = true;
        }
        same
    }
}

/// Loads the units of a cache made for the same `key`. `None` if unusable.
pub(crate) fn load<T: Packed>(path: &Path, key: &[u8]) -> Option<Vec<(String, Unit<T>)>> {
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut data = Vec::new();
    File::open(path).ok()?.take(MAX_CACHE).read_to_end(&mut data).ok()?;
    let (body, crc) = data.split_at_checked(data.len().checked_sub(4)?)?;
    if crc32fast::hash(body) != u32::from_le_bytes(crc.try_into().ok()?) {
        return None;
    }
    let mut r = Reader(body);
    if r.take(4)? != MAGIC || r.u32()? != VERSION || r.bytes()? != key {
        return None;
    }
    let units = r.list(|r| {
        let name = r.str()?;
        let stamp = match r.u8()? {
            0 => None,
            _ => Some(Stamp { len: r.u64()?, secs: r.u64()?, nanos: r.u32()?.min(999_999_999) }),
        };
        let (racy, crc) = (r.u8()? != 0, r.u32()?);
        Some((name, Unit { stamp, racy, crc, data: T::read(r)?, took: Duration::ZERO, kept: false }))
    })?;
    r.0.is_empty().then_some(units)
}

/// Replaces the cache atomically. Failure only costs time later, so it is ignored.
pub(crate) fn store<'a, T: Packed + 'a>(
    path: &Path,
    key: &[u8],
    units: impl ExactSizeIterator<Item = (&'a str, &'a Unit<T>)>,
) {
    let mut w = Writer(MAGIC.to_vec());
    w.u32(VERSION);
    w.bytes(key);
    w.u32(units.len() as u32);
    for (name, unit) in units {
        w.str(name);
        w.u8(unit.stamp.is_some() as u8);
        if let Some(s) = unit.stamp {
            w.u64(s.len);
            w.u64(s.secs);
            w.u32(s.nanos);
        }
        w.u8(unit.racy as u8);
        w.u32(unit.crc);
        unit.data.write(&mut w);
    }
    let crc = crc32fast::hash(&w.0);
    w.u32(crc);
    let write = || -> io::Result<()> {
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        // Not synced: a torn cache fails its checksum and is rebuilt.
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&w.0)?;
        file.persist(path)?;
        Ok(())
    };
    let _ = write();
}
