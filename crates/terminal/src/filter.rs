//! Limits on a program's output before the parser sees it.
//!
//! The parser keeps a whole `ESC ]` string in memory however long it is, and
//! `CSI n b` repeats a character up to 65535 times for a few bytes. This follows
//! just enough of the escape sequence grammar to bound both.

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

/// Titles longer than this are cut off.
const MAX_TITLE: usize = 1024;
/// Hyperlinks and other short strings longer than this are dropped.
const MAX_STRING: usize = 4096;
/// Clipboard writes longer than this (in base64) are dropped, never truncated.
const MAX_CLIPBOARD: usize = 1 << 20;
const MAX_REPEAT: u32 = 4096;

#[derive(Default)]
enum State {
    #[default]
    Ground,
    Escape,
    /// `repeat` is the first number, or `None` once this cannot be a repeat.
    Csi {
        repeat: Option<u32>,
        first: bool,
    },
    Osc,
}

#[derive(Default)]
pub(crate) struct Filter {
    state: State,
    osc: Vec<u8>,
    too_long: bool,
}

impl Filter {
    /// Appends what the parser may see to `out`. Returns how many characters
    /// repeat sequences will add, which the input length does not show.
    pub(crate) fn apply(&mut self, mut bytes: &[u8], out: &mut Vec<u8>) -> usize {
        let mut repeated = 0;
        while let Some(&byte) = bytes.first() {
            match self.state {
                State::Ground => {
                    let plain = bytes.iter().position(|&b| b == ESC).unwrap_or(bytes.len());
                    out.extend_from_slice(&bytes[..plain]);
                    bytes = &bytes[plain..];
                    if !bytes.is_empty() {
                        out.push(ESC);
                        self.state = State::Escape;
                        bytes = &bytes[1..];
                    }
                    continue;
                }
                State::Escape => match byte {
                    b']' => {
                        // Held back until it ends, so that it can still be dropped.
                        self.state = State::Osc;
                        self.osc.clear();
                        self.too_long = false;
                    }
                    b'[' => {
                        out.push(byte);
                        self.state = State::Csi { repeat: Some(0), first: true };
                    }
                    // Controls are acted on without ending the sequence.
                    ESC | 0..=0x17 | 0x19 | 0x1c..=0x1f | 0x7f => out.push(byte),
                    _ => {
                        out.push(byte);
                        self.state = State::Ground;
                    }
                },
                State::Csi { ref mut repeat, ref mut first } => match byte {
                    b'0'..=b'9' => {
                        if let Some(n) = repeat.as_mut().filter(|_| *first) {
                            *n = n.saturating_mul(10).saturating_add((byte - b'0') as u32);
                        }
                        out.push(byte);
                    }
                    b';' | b':' => {
                        *first = false;
                        out.push(byte);
                    }
                    // Markers and intermediates make it a different command.
                    0x20..=0x2f | 0x3c..=0x3f => {
                        *repeat = None;
                        out.push(byte);
                    }
                    ESC => {
                        out.push(byte);
                        self.state = State::Escape;
                    }
                    CAN | SUB => {
                        out.push(byte);
                        self.state = State::Ground;
                    }
                    0x40..=0x7e => {
                        match repeat {
                            Some(n) if byte == b'b' && *n > MAX_REPEAT => {
                                // Cancel what was passed on and ask for less.
                                out.push(CAN);
                                out.extend_from_slice(format!("\x1b[{MAX_REPEAT}b").as_bytes());
                                repeated += MAX_REPEAT as usize;
                            }
                            Some(n) if byte == b'b' => {
                                out.push(byte);
                                repeated += (*n).max(1) as usize;
                            }
                            _ => out.push(byte),
                        }
                        self.state = State::Ground;
                    }
                    _ => out.push(byte),
                },
                State::Osc => match byte {
                    BEL | CAN | SUB | ESC => {
                        self.finish(byte, out);
                        self.state = if byte == ESC { State::Escape } else { State::Ground };
                    }
                    // The parser ignores other controls here.
                    0..=0x1f => {}
                    _ => {
                        let limit = match self.osc.get(..3) {
                            Some(b"52;") => MAX_CLIPBOARD,
                            Some([b'0' | b'2', b';', _]) => MAX_TITLE,
                            _ => MAX_STRING,
                        };
                        if self.osc.len() < limit {
                            self.osc.push(byte);
                        } else {
                            self.too_long = true;
                        }
                    }
                },
            }
            bytes = &bytes[1..];
        }
        repeated
    }

    fn finish(&mut self, end: u8, out: &mut Vec<u8>) {
        let title = matches!(self.osc.get(..2), Some(b"0;" | b"2;"));
        if self.too_long && title {
            // Cut at a character, or the parser would reject the whole title.
            while self.osc.pop().is_some_and(|b| (0x80..0xc0).contains(&b)) {}
        }
        if self.too_long && !title {
            // Return the parser to plain text without it having seen the string.
            out.push(CAN);
            if end == ESC {
                out.push(ESC);
            }
        } else {
            out.push(b']');
            out.extend_from_slice(&self.osc);
            out.push(end);
        }
        if self.osc.capacity() > MAX_STRING {
            self.osc = Vec::new();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(chunks: &[&[u8]]) -> Vec<u8> {
        let (mut filter, mut out) = (Filter::default(), Vec::new());
        chunks.iter().for_each(|c| {
            filter.apply(c, &mut out);
        });
        out
    }

    #[test]
    fn ordinary_output_is_unchanged() {
        let text = b"a\x1b[31mb\x1b[0m \x1b]0;t\x07\x1b]8;;http://x\x1b\\c\x1b]8;;\x1b\\\x1b[3b";
        assert_eq!(filter(&[text]), text);
        let split: Vec<&[u8]> = text.chunks(1).collect();
        assert_eq!(filter(&split), text);
    }

    #[test]
    fn long_strings_are_bounded() {
        let mut long = b"\x1b]52;c;".to_vec();
        long.resize(MAX_CLIPBOARD * 3, b'A');
        long.extend_from_slice(b"\x07after");
        assert_eq!(filter(&[&long]), b"\x1b\x18after");

        let mut title = b"\x1b]2;".to_vec();
        title.resize(100_000, b't');
        title.push(BEL);
        assert_eq!(filter(&[&title]).len(), MAX_TITLE + 2);
    }

    #[test]
    fn large_repeats_are_reduced() {
        assert_eq!(filter(&[b"x\x1b[65", b"535b"]), b"x\x1b[65535\x18\x1b[4096b");
        // A private sequence ending in `b` is not a repeat.
        assert_eq!(filter(&[b"\x1b[?99999b"]), b"\x1b[?99999b");
    }
}
