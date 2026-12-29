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

use editor_text::Result;
use editor_view::{Axis, FileId, PaneState, Place, Tree, Workspace};
use std::{
    fmt::Write,
    path::{Path, PathBuf},
    str::SplitWhitespace,
};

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
    /// `None` if no open file has a name.
    pub fn of(work: &Workspace) -> Option<Session> {
        // Paths go on lines of their own.
        let fits = |path: &Path| path.to_str().is_some_and(|p| !p.contains(['\n', '\r']));
        let (mut ids, mut files) = (Vec::new(), Vec::new());
        for (id, document) in work.files() {
            if let Some(path) = document.path().filter(|p| fits(p)) {
                ids.push(id);
                files.push(path.to_path_buf());
            }
        }
        if files.is_empty() {
            return None;
        }
        let number = |id: FileId| ids.iter().position(|i| *i == id);
        let tree = work.arrangement().map(&mut |pane: PaneState| Pane {
            file: number(pane.file).unwrap_or(0),
            places: pane.places.into_iter().filter_map(|(id, place)| Some((number(id)?, place))).collect(),
            focused: pane.focused,
        });
        Some(Session { files, tree })
    }

    /// Brings the panes back. `ids` are the files in the same order, without those that
    /// could not be opened.
    pub fn arrange(self, work: &mut Workspace, ids: &[Option<FileId>]) -> Result<()> {
        let id = |file: usize| ids.get(file).copied().flatten();
        let Some(spare) = ids.iter().flatten().next().copied() else { return Ok(()) };
        work.arrange(self.tree.map(&mut |pane: Pane| PaneState {
            file: id(pane.file).unwrap_or(spare),
            places: pane.places.into_iter().filter_map(|(file, place)| Some((id(file)?, place))).collect(),
            focused: pane.focused,
        }))
    }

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
                if !f64::is_finite(top) || !f64::is_finite(left) {
                    return None;
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        let place = Place { selections: vec![(3, 9), (12, 12)], main: 1, top: 4.5, left: 0.0 };
        let pane = |file, focused| Tree::Pane(Pane { file, places: vec![(file, place.clone())], focused });
        let below =
            Tree::Split { axis: Axis::Down, share: 0.25, sides: Box::new([pane(1, true), pane(0, false)]) };
        Session {
            files: vec!["/a b/c".into(), "/end".into()],
            tree: Tree::Split { axis: Axis::Right, share: 0.5, sides: Box::new([pane(0, false), below]) },
        }
    }

    #[test]
    fn what_is_written_can_be_read() {
        assert_eq!(Session::read(&session().write()), Some(session()));
    }

    #[test]
    fn damaged_files_are_refused() {
        let whole = session().write();
        for end in 0..whole.len() - 1 {
            assert_eq!(Session::read(&whole[..end]), None);
        }
        for (old, new) in [
            ("workspace 1", "workspace 2"),
            ("4.5", "inf"),
            ("at 1", "at 7"),
            ("3:9", "3:-9"),
            ("pane 0", "pan 0"),
        ] {
            assert_eq!(Session::read(&whole.replace(old, new)), None, "{new}");
        }
        // Splits without end must not use up the stack.
        let deep = format!("{HEADER}\nfile /a\n{}", "split right 0.5\n".repeat(100_000));
        assert_eq!(Session::read(&deep), None);
    }
}
