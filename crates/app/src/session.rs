//! Which files a project had open and where, kept as plain text. A damaged file is
//! ignored as a whole: opening half a workspace would be more confusing than none.
//!
//! ```text
//! workspace 1
//! file /project/src/main.rs
//! split right 0.5
//! pane 0 focused
//! at 0 12.5 0 0 10:14 20:20
//! pane 0
//! end
//! ```
//!
//! A split comes before its two sides. `at` has the file, first line, first column, the
//! number of the main selection, and the anchor and head of each selection.

use editor_view::{Axis, Place, Tree};
use std::{fmt::Write, path::PathBuf, str::SplitWhitespace};

const HEADER: &str = "workspace 1";
/// More than anyone uses; a damaged file must not make us work for long.
const PANES: usize = 64;
const CURSORS: usize = 1000;

#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    /// Position in [`Session::files`].
    pub file: usize,
    pub places: Vec<(usize, Place)>,
    pub focused: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub files: Vec<PathBuf>,
    pub tree: Tree<Pane>,
}

impl Session {
    pub fn write(&self) -> String {
        fn walk(tree: &Tree<Pane>, out: &mut String) {
            match tree {
                Tree::Split { axis, share, sides } => {
                    let axis = if *axis == Axis::Right { "right" } else { "down" };
                    let _ = writeln!(out, "split {axis} {share}");
                    sides.iter().for_each(|side| walk(side, out));
                }
                Tree::Pane(pane) => {
                    let _ = writeln!(out, "pane {}{}", pane.file, if pane.focused { " focused" } else { "" });
                    for (file, place) in &pane.places {
                        // Many cursors are not worth keeping; the main one is.
                        let all = &place.selections;
                        let few = all.len() <= CURSORS;
                        let kept = if few { &all[..] } else { &all[place.main..=place.main] };
                        let main = if few { place.main } else { 0 };
                        let _ = write!(out, "at {file} {} {} {main}", place.top, place.left);
                        for (anchor, head) in kept {
                            let _ = write!(out, " {anchor}:{head}");
                        }
                        out.push('\n');
                    }
                }
            }
        }
        let mut out = format!("{HEADER}\n");
        for file in &self.files {
            // The caller leaves out paths that do not fit on a line.
            let _ = writeln!(out, "file {}", file.display());
        }
        walk(&self.tree, &mut out);
        out.push_str("end\n");
        out
    }

    pub fn read(text: &str) -> Option<Session> {
        let mut lines = text.lines().peekable();
        if lines.next()? != HEADER {
            return None;
        }
        let mut files = Vec::new();
        while let Some(path) = lines.peek().and_then(|l| l.strip_prefix("file ")) {
            files.push(PathBuf::from(path));
            lines.next();
        }
        let tree = read_tree(&mut lines, files.len(), &mut PANES.clone())?;
        (lines.next()? == "end" && lines.next().is_none()).then_some(Session { files, tree })
    }
}

type Lines<'a> = std::iter::Peekable<std::str::Lines<'a>>;

fn number<T: std::str::FromStr>(words: &mut SplitWhitespace) -> Option<T> {
    words.next()?.parse().ok()
}

fn read_tree(lines: &mut Lines, files: usize, left: &mut usize) -> Option<Tree<Pane>> {
    let mut words = lines.next()?.split_whitespace();
    match words.next()? {
        "split" => {
            let axis = match words.next()? {
                "right" => Axis::Right,
                "down" => Axis::Down,
                _ => return None,
            };
            let share = number(&mut words)?;
            // Also ends the recursion of a file that has only splits.
            *left = left.checked_sub(1)?;
            let sides = Box::new([read_tree(lines, files, left)?, read_tree(lines, files, left)?]);
            Some(Tree::Split { axis, share, sides })
        }
        "pane" => {
            let file = number(&mut words).filter(|f| *f < files)?;
            let focused = words.next() == Some("focused");
            let mut places = Vec::new();
            while let Some(line) = lines.peek().and_then(|l| l.strip_prefix("at ")) {
                let mut words = line.split_whitespace();
                let file = number(&mut words).filter(|f| *f < files)?;
                let (top, left, main) = (number(&mut words)?, number(&mut words)?, number(&mut words)?);
                let selection = |word: &str| {
                    let (anchor, head) = word.split_once(':')?;
                    Some((anchor.parse().ok()?, head.parse().ok()?))
                };
                let selections = words.map(selection).collect::<Option<Vec<_>>>()?;
                places.push((file, Place { selections, main, top, left }));
                lines.next();
            }
            Some(Tree::Pane(Pane { file, places, focused }))
        }
        _ => None,
    }
}
