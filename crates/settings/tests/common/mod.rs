#![allow(dead_code)]

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

pub fn write(dir: &Path, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

/// Makes a file look long settled, so that its time is trusted.
pub fn age(path: &Path, seconds: u64) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(seconds)).unwrap();
}

/// Small repeatable pseudo-random numbers.
pub struct Random(pub u64);

impl Random {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Damages a cache in every way, expecting `check` to succeed each time.
pub fn damage(cache: &Path, mut check: impl FnMut()) {
    let good = fs::read(cache).unwrap();
    for end in 0..good.len() {
        fs::write(cache, &good[..end]).unwrap();
        check();
    }
    let mut random = Random(0x9e3779b97f4a7c15);
    for round in 0..3000 {
        let mut bad = good.clone();
        for _ in 0..1 + random.below(4) {
            let at = random.below(bad.len());
            bad[at] ^= 1 << random.below(8);
        }
        // Half get a correct checksum, to reach the decoder behind it.
        if round % 2 == 0 && bad.len() > 4 {
            let body = bad.len() - 4;
            let crc = crc32fast::hash(&bad[..body]).to_le_bytes();
            bad[body..].copy_from_slice(&crc);
        }
        fs::write(cache, &bad).unwrap();
        check();
    }
    // Huge lengths and counts, with a correct checksum.
    for at in 0..good.len().saturating_sub(8) {
        let mut bad = good.clone();
        bad[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let body = bad.len() - 4;
        let crc = crc32fast::hash(&bad[..body]).to_le_bytes();
        bad[body..].copy_from_slice(&crc);
        fs::write(cache, &bad).unwrap();
        check();
    }
    fs::write(cache, good).unwrap();
}
