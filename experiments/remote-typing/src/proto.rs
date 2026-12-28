use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{self, Read, Write};

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Edit { pub seq: u64, pub at: usize, pub del: usize, pub ins: String }

#[derive(Serialize, Deserialize, Debug)]
pub enum ToAgent {
    /// `epoch` goes up each time the client loses its link. Of several attempts made in one
    /// epoch, the agent takes the first and turns the rest away.
    Hello { session: u64, epoch: u64 },
    Edit(Edit),
    Complete { id: u32, at: usize },
    /// Ask for a large background transfer. `window` is how much may be on its way at once.
    Fetch { bytes: usize, window: usize },
    Credit(usize),
    Ping,
    Check,
}

#[derive(Serialize, Deserialize, Debug)]
pub enum ToClient {
    /// `applied` is the last edit the agent has.
    Welcome { applied: u64 },
    Ack(u64),
    /// Positions of a marker word, true for the text after edit `seq`.
    Marks { seq: u64, at: Vec<usize> },
    /// A change suggested by a tool on the host, based on the text after edit `seq`.
    Proposal { seq: u64, at: usize, del: usize, ins: String },
    Completion { id: u32, items: Vec<String> },
    Chunk(Vec<u8>),
    Pong,
    /// `task` is a counter that a background job raises ten times a second, since it began.
    Checked { applied: u64, hash: u64, task: u64 },
}

pub fn send<T: Serialize>(w: &mut impl Write, m: &T) -> io::Result<()> {
    let body = postcard::to_stdvec(m).map_err(io::Error::other)?;
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend(body);
    w.write_all(&out)?;
    w.flush()
}

pub fn recv<T: DeserializeOwned>(r: &mut impl Read) -> io::Result<T> {
    let mut n = [0; 4];
    r.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n) as usize;
    if n > 1 << 24 { return Err(io::Error::other("message too large")); }
    let mut body = vec![0; n];
    r.read_exact(&mut body)?;
    postcard::from_bytes(&body).map_err(io::Error::other)
}

/// Move a range past a later edit. None means the edit touched the range.
pub fn shift(at: usize, len: usize, e: &Edit) -> Option<usize> {
    if e.at + e.del <= at { Some(at + e.ins.chars().count() - e.del) }
    else if e.at >= at + len { Some(at) }
    else { None }
}

pub fn hash(r: &ropey::Rope) -> u64 {
    r.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// The same starting document on both sides: about 1 MB, with marker words.
pub fn document() -> ropey::Rope {
    let mut s = String::new();
    for i in 0..25_000 {
        s += &if i % 50 == 0 { format!("# MARK {i}\n") } else { format!("value_{i} = compute(value_{i}, {i})\n") };
    }
    ropey::Rope::from_str(&s)
}

pub fn marks(r: &ropey::Rope) -> Vec<usize> {
    let mut out = vec![];
    let mut start = 0;
    for l in r.lines() {
        if l.len_chars() > 6 && l.char(0) == '#' && l.slice(2..6) == "MARK" { out.push(start + 2); }
        start += l.len_chars();
    }
    out
}
