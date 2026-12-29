//! Fuzzy matching for names and paths.
//!
//! The letters typed must appear in order. Each word of the query (separated by
//! spaces) is matched on its own. A small letter matches both cases; a capital
//! matches only a capital. Matches score higher at the start of a word, path part
//! or camelCase hump, in the file name, and next to each other.

use crate::{Cancel, Error, Frecency, Result};
use std::{cmp::Ordering, collections::BinaryHeap};

const LETTER: i32 = 16;
const NEXT_TO_LAST: i32 = 12;
const GAP_OPEN: i32 = 3;
const GAP_MORE: i32 = 1;
/// The most a letter gets for its place.
const PLACE: i32 = 10;
const IN_NAME: i32 = 2;
/// Longer queries are cut off.
const MAX_QUERY: usize = 64;
/// Longer items are matched at the first place each letter fits, not the best.
const MAX_SCORED: usize = 1024;
/// Earlier result lists kept, so that deleting a letter is also quick.
const DEPTH: usize = 16;
const NONE: i32 = i32::MIN / 2;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Match {
    /// The number [`Finder::push`] returned.
    pub index: usize,
    pub score: i32,
    /// Byte position of each matched character, ascending.
    pub positions: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Item {
    start: u32,
    len: u32,
    /// Which characters occur, to reject most items at a glance.
    mask: u64,
    ascii: bool,
    /// Small letters found in the file name, at the start of a word, and both.
    places: [u32; 3],
    /// Which small letters stand next to each other; several pairs share a bit.
    pairs: u64,
}

impl Item {
    /// No match of `term` can score more than this.
    fn most(&self, term: &Term) -> i32 {
        let letters = term.chars.iter().enumerate();
        let score = letters.map(|(i, &c)| {
            let letter = u8::try_from(fold(c)).map_or(u32::MAX, letter);
            let place = match self.places.map(|p| p & letter != 0) {
                [_, _, true] => PLACE + IN_NAME,
                [_, true, _] => PLACE,
                [true, _, _] => IN_NAME,
                _ => 0,
            };
            if i == 0 {
                return LETTER + place * 2;
            }
            // Only ASCII items are judged by this, and other letters are not in them.
            let small = |c| u8::try_from(fold(c)).unwrap_or(0);
            let together = self.pairs & pair(small(term.chars[i - 1]), small(c)) != 0;
            LETTER + place + if together { NEXT_TO_LAST } else { -GAP_OPEN }
        });
        score.sum()
    }
}

/// One word of the query.
struct Term {
    chars: Vec<char>,
    /// The same letters as bytes, or empty if not ASCII.
    bytes: Vec<u8>,
    mask: u64,
}

/// Ranked so that the greatest is the worst, for a heap of the best few.
#[derive(PartialEq, Eq)]
struct Rank<'a> {
    score: i32,
    text: &'a str,
    index: u32,
}

impl Ord for Rank<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        (other.score, self.text.len(), self.text, self.index).cmp(&(
            self.score,
            other.text.len(),
            other.text,
            other.index,
        ))
    }
}

impl PartialOrd for Rank<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Buffers reused from item to item.
#[derive(Default)]
struct Scratch {
    chars: Vec<char>,
    folded: Vec<char>,
    offsets: Vec<usize>,
    bonus: Vec<u8>,
    first: Vec<usize>,
    last: Vec<usize>,
    previous: Vec<i32>,
    row: Vec<i32>,
    from: Vec<u32>,
}

pub struct Finder {
    text: String,
    /// `text` in small letters where that keeps the length, byte for byte.
    folded: Vec<u8>,
    /// The bonus for matching at each byte of an ASCII item.
    bonus: Vec<u8>,
    items: Vec<Item>,
    boosts: Vec<u8>,
    threads: usize,
    /// For each earlier query, the items that matched it.
    history: Vec<(String, Vec<u32>)>,
}

impl Default for Finder {
    fn default() -> Self {
        Self::new(std::thread::available_parallelism().map_or(1, |n| n.get().min(4)))
    }
}

impl Finder {
    pub fn new(threads: usize) -> Self {
        Self {
            text: String::new(),
            folded: Vec::new(),
            bonus: Vec::new(),
            items: Vec::new(),
            boosts: Vec::new(),
            threads: threads.max(1),
            history: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Adds an item and returns its number. Items beyond 4 GB in total are
    /// shortened to nothing rather than stored.
    pub fn push(&mut self, item: &str) -> usize {
        let start = self.text.len();
        let item = if u32::try_from(start + item.len()).is_ok() { item } else { "" };
        self.text.push_str(item);
        let ascii = item.is_ascii();
        let mut mask = 0;
        let (mut places, mut pairs) = ([u32::MAX; 3], u64::MAX);
        if ascii {
            (places, pairs) = ([0; 3], 0);
            let name = item.rfind(['/', '\\']).map_or(0, |i| i + 1);
            let mut before = None;
            for (i, b) in item.bytes().enumerate() {
                let folded = b.to_ascii_lowercase();
                self.folded.push(folded);
                let bonus = bonus(before, b as char, i >= name);
                self.bonus.push(bonus);
                let letter = letter(folded);
                if i >= name {
                    places[0] |= letter;
                }
                if i32::from(bonus) > IN_NAME {
                    places[1] |= letter;
                    if i >= name {
                        places[2] |= letter;
                    }
                }
                mask |= bit(folded as char);
                if let Some(before) = before {
                    pairs |= pair((before as u8).to_ascii_lowercase(), folded);
                }
                before = Some(b as char);
            }
        } else {
            for c in item.chars() {
                mask |= bit(fold(c));
            }
            self.folded.resize(self.text.len(), 0);
            self.bonus.resize(self.text.len(), 0);
        }
        self.items.push(Item { start: start as u32, len: item.len() as u32, mask, ascii, places, pairs });
        self.boosts.push(0);
        self.history.clear();
        self.items.len() - 1
    }

    pub fn item(&self, index: usize) -> Option<&str> {
        self.items.get(index).map(|&item| self.str(item))
    }

    /// Reads the boosts once, so that typing does not look each item up.
    pub fn set_boosts(&mut self, store: &Frecency, now: u64) {
        for (i, &item) in self.items.iter().enumerate() {
            let text = &self.text[item.start as usize..][..item.len as usize];
            self.boosts[i] = store.boost(text, now).min(u8::MAX.into()) as u8;
        }
    }

    fn str(&self, item: Item) -> &str {
        &self.text[item.start as usize..][..item.len as usize]
    }

    /// The best `limit` matches, best first. An empty query gives boosted items
    /// first, then the rest in the order they were added.
    pub fn search(&mut self, query: &str, limit: usize, cancel: &Cancel) -> Result<Vec<Match>> {
        let terms = terms(query);
        if terms.is_empty() {
            let mut all: Vec<usize> = (0..self.items.len()).filter(|&i| self.boosts[i] > 0).collect();
            all.sort_by_key(|&i| (std::cmp::Reverse(self.boosts[i]), i));
            all.extend((0..self.items.len()).filter(|&i| self.boosts[i] == 0).take(limit));
            let found = all.into_iter().take(limit);
            return Ok(found
                .map(|index| Match { index, score: self.boosts[index].into(), positions: Vec::new() })
                .collect());
        }
        // Adding letters can only remove matches, so start from an earlier list.
        while self.history.last().is_some_and(|(q, _)| !query.starts_with(q.as_str())) {
            self.history.pop();
        }
        let all: Vec<u32>;
        let candidates = match self.history.last() {
            Some((_, found)) => found,
            None => {
                all = (0..self.items.len() as u32).collect();
                &all
            }
        };
        let this = &*self;
        let threads = this.threads.min(candidates.len() / 4096 + 1);
        let size = candidates.len().div_ceil(threads).max(1);
        let parts: Vec<_> = std::thread::scope(|scope| {
            let mut chunks = candidates.chunks(size);
            let own = chunks.next().unwrap_or_default();
            let terms = &terms;
            let others: Vec<_> =
                chunks.map(|c| scope.spawn(move || this.rank(c, terms, limit, cancel))).collect();
            let mut parts = vec![this.rank(own, terms, limit, cancel)];
            parts.extend(
                others.into_iter().map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))),
            );
            parts
        });
        let mut found = Vec::new();
        let mut best = BinaryHeap::new();
        for part in parts {
            let (matched, ranks) = part?;
            found.extend(matched);
            best.extend(ranks);
        }
        while best.len() > limit {
            best.pop();
        }
        let mut scratch = Scratch::default();
        let results = best
            .into_sorted_vec()
            .into_iter()
            .map(|rank| {
                let index = rank.index as usize;
                let mut positions = Vec::new();
                for term in &terms {
                    self.score(self.items[index], term, &mut scratch, Some(&mut positions));
                }
                positions.sort_unstable();
                positions.dedup();
                Match { index, score: rank.score, positions }
            })
            .collect();
        if self.history.last().is_none_or(|(q, _)| q != query) {
            if self.history.len() == DEPTH {
                self.history.remove(0);
            }
            self.history.push((query.to_string(), found));
        }
        Ok(results)
    }

    /// Every candidate that matches, and the best `limit` of them.
    fn rank(
        &self,
        candidates: &[u32],
        terms: &[Term],
        limit: usize,
        cancel: &Cancel,
    ) -> Result<(Vec<u32>, BinaryHeap<Rank<'_>>)> {
        let mask = terms.iter().fold(0, |m, t| m | t.mask);
        let mut scratch = Scratch::default();
        let mut found = Vec::new();
        let mut best = BinaryHeap::new();
        'items: for (n, &index) in candidates.iter().enumerate() {
            if n % 1024 == 0 && cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let item = self.items[index as usize];
            if mask & !item.mask != 0 {
                continue;
            }
            let mut score = i32::from(self.boosts[index as usize]);
            // Most items cannot reach the list however well the letters fall, and then
            // only whether they match is of interest, for the next letter typed.
            let most = score + terms.iter().map(|t| item.most(t)).sum::<i32>();
            let hopeless = best.len() == limit
                && best
                    .peek()
                    .is_none_or(|worst| Rank { score: most, text: self.str(item), index } >= *worst);
            if hopeless && item.ascii {
                if terms.iter().all(|t| self.contains(item, t)) {
                    found.push(index);
                }
                continue;
            }
            for term in terms {
                match self.score(item, term, &mut scratch, None) {
                    Some(s) => score += s,
                    None => continue 'items,
                }
            }
            found.push(index);
            if limit == 0 {
                continue;
            }
            let rank = Rank { score, text: self.str(item), index };
            if best.len() < limit {
                best.push(rank);
            } else if let Some(mut worst) = best.peek_mut()
                && rank < *worst
            {
                *worst = rank;
            }
        }
        Ok((found, best))
    }

    /// Whether the letters of `term` occur in order in an ASCII item.
    fn contains(&self, item: Item, term: &Term) -> bool {
        let range = item.start as usize..item.start as usize + item.len as usize;
        let text = self.text.as_bytes()[range.clone()].iter().zip(&self.folded[range]);
        let mut typed = term.bytes.iter();
        let Some(mut next) = typed.next() else { return false };
        for (text, folded) in text {
            if next == if next.is_ascii_uppercase() { text } else { folded } {
                match typed.next() {
                    Some(letter) => next = letter,
                    None => return true,
                }
            }
        }
        false
    }

    /// The best score of `term` in an item. With `positions`, also where.
    fn score(
        &self,
        item: Item,
        term: &Term,
        s: &mut Scratch,
        positions: Option<&mut Vec<usize>>,
    ) -> Option<i32> {
        let range = item.start as usize..item.start as usize + item.len as usize;
        if item.ascii {
            // A letter outside ASCII is not in an ASCII item.
            if term.bytes.is_empty() {
                return None;
            }
            let text = &self.text.as_bytes()[range.clone()];
            let folded = &self.folded[range.clone()];
            let matches = |i: usize, j: usize| {
                let typed = term.bytes[i];
                if typed.is_ascii_uppercase() { text[j] == typed } else { folded[j] == typed }
            };
            let bonus = &self.bonus[range];
            return align(term.bytes.len(), bonus, matches, s, positions);
        }
        let text = self.str(item);
        let name = text.rfind(['/', '\\']).map_or(0, |i| i + 1);
        s.chars.clear();
        s.folded.clear();
        s.offsets.clear();
        let mut bonuses = std::mem::take(&mut s.bonus);
        bonuses.clear();
        let mut before = None;
        for (i, c) in text.char_indices() {
            s.chars.push(c);
            s.folded.push(fold(c));
            s.offsets.push(i);
            bonuses.push(bonus(before, c, i >= name));
            before = Some(c);
        }
        let (chars, folded) = (std::mem::take(&mut s.chars), std::mem::take(&mut s.folded));
        let matches = |i: usize, j: usize| {
            let typed = term.chars[i];
            if typed.is_uppercase() { chars[j] == typed } else { folded[j] == typed }
        };
        let start = positions.as_ref().map_or(0, |p| p.len());
        let mut positions = positions;
        let score = align(term.chars.len(), &bonuses, matches, s, positions.as_deref_mut());
        if let Some(positions) = positions {
            positions[start..].iter_mut().for_each(|p| *p = s.offsets[*p]);
        }
        (s.chars, s.folded, s.bonus) = (chars, folded, bonuses);
        score
    }
}

/// Finds the best places for `m` letters in an item of `bonus.len()` characters.
fn align(
    m: usize,
    bonus: &[u8],
    matches: impl Fn(usize, usize) -> bool,
    s: &mut Scratch,
    positions: Option<&mut Vec<usize>>,
) -> Option<i32> {
    let n = bonus.len();
    // The first and last place each letter can take bound the work below.
    s.first.clear();
    let mut j = 0;
    for i in 0..m {
        while j < n && !matches(i, j) {
            j += 1;
        }
        if j == n {
            return None;
        }
        s.first.push(j);
        j += 1;
    }
    if n > MAX_SCORED {
        let mut score = 0;
        for (i, &at) in s.first.iter().enumerate() {
            let next = i > 0 && at == s.first[i - 1] + 1;
            score += LETTER + i32::from(bonus[at]) + if next { NEXT_TO_LAST } else { 0 };
        }
        if let Some(positions) = positions {
            positions.extend_from_slice(&s.first);
        }
        return Some(score);
    }
    s.last.clear();
    s.last.resize(m, 0);
    let mut j = n;
    for i in (0..m).rev() {
        j -= 1;
        while !matches(i, j) {
            j -= 1;
        }
        s.last[i] = j;
    }

    s.previous.clear();
    s.previous.resize(n, NONE);
    s.row.clear();
    s.row.resize(n, NONE);
    let keep = positions.is_some();
    if keep {
        s.from.clear();
        s.from.resize(m * n, 0);
    }
    for i in 0..m {
        let (start, end) = (s.first[i], s.last[i]);
        // The best earlier letter that leaves a gap before `j`, and where it was.
        let (mut gap, mut gap_at) = (NONE, 0);
        let lowest = if i == 0 { start } else { s.first[i - 1] + 1 };
        for j in lowest..=end {
            if i > 0 {
                gap -= GAP_MORE;
                if j >= 2 && s.previous[j - 2] - GAP_OPEN > gap {
                    (gap, gap_at) = (s.previous[j - 2] - GAP_OPEN, j - 2);
                }
            }
            if j < start {
                continue;
            }
            let mut value = NONE;
            if matches(i, j) {
                let here = i32::from(bonus[j]);
                if i == 0 {
                    // Where a word starts matters most.
                    value = LETTER + here * 2;
                } else {
                    let next = s.previous[j - 1] + NEXT_TO_LAST;
                    let (before, at) = if next >= gap { (next, j - 1) } else { (gap, gap_at) };
                    value = before + LETTER + here;
                    if keep {
                        s.from[i * n + j] = at as u32;
                    }
                }
            }
            s.row[j] = value;
        }
        std::mem::swap(&mut s.previous, &mut s.row);
        // Only these places were written.
        if i > 0 {
            s.row[s.first[i - 1]..=s.last[i - 1]].fill(NONE);
        }
    }
    let (start, end) = (s.first[m - 1], s.last[m - 1]);
    let mut at = start;
    for j in start + 1..=end {
        if s.previous[j] > s.previous[at] {
            at = j;
        }
    }
    let score = s.previous[at];
    if let Some(positions) = positions {
        let from = positions.len();
        for i in (0..m).rev() {
            positions.push(at);
            if i > 0 {
                at = s.from[i * n + at] as usize;
            }
        }
        positions[from..].reverse();
    }
    Some(score)
}

fn terms(query: &str) -> Vec<Term> {
    let mut left = MAX_QUERY;
    let mut terms = Vec::new();
    for word in query.split_whitespace() {
        let chars: Vec<char> = word.chars().take(left).collect();
        if chars.is_empty() {
            break;
        }
        left -= chars.len();
        let bytes = if chars.iter().all(char::is_ascii) {
            chars.iter().map(|&c| c as u8).collect()
        } else {
            Vec::new()
        };
        let mask = chars.iter().fold(0, |m, &c| m | bit(fold(c)));
        terms.push(Term { chars, bytes, mask });
    }
    terms
}

/// One small letter per character, so that positions stay the same.
fn fold(c: char) -> char {
    if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) }
}

fn bit(c: char) -> u64 {
    match c {
        'a'..='z' => 1 << (c as u32 - 'a' as u32),
        '0'..='9' => 1 << (26 + c as u32 - '0' as u32),
        c => 1 << (36 + c as u32 % 28),
    }
}

/// All other characters share the last bits, so they may seem to be where they are not.
fn letter(folded: u8) -> u32 {
    if folded.is_ascii_lowercase() { 1 << (folded - b'a') } else { 1 << (26 + folded % 6) }
}

fn pair(a: u8, b: u8) -> u64 {
    1 << ((u32::from(a) * 37 + u32::from(b) * 11) % 64)
}

/// What matching `c` is worth because of where it is.
fn bonus(before: Option<char>, c: char, in_name: bool) -> u8 {
    let place = match before {
        None | Some('/' | '\\') => PLACE,
        Some('_' | '-' | ' ' | '.' | ':') => 8,
        Some(b) if b.is_lowercase() && c.is_uppercase() => 7,
        Some(b) if b.is_alphabetic() && c.is_numeric() => 4,
        _ => 0,
    };
    (place + if in_name { IN_NAME } else { 0 }) as u8
}
