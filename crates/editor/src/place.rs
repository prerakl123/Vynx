//! Where everything is in a window, to bring it back later.

use crate::{
    layout::{Layout, PaneId, Tree},
    line::boundary,
    selection::Selection,
    view::View,
    workspace::{FileId, Pane, Workspace},
};
use editor_text::{Result, Text};
use std::collections::BTreeMap;

/// A pane's place in one file.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// Anchor and head of each selection.
    pub selections: Vec<(usize, usize)>,
    pub main: usize,
    pub top: f64,
    pub left: f64,
}

/// What a pane shows, and its place in every file it has shown.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneState {
    pub file: FileId,
    pub places: Vec<(FileId, Place)>,
    pub focused: bool,
}

impl Place {
    fn of(view: &View) -> Self {
        let selections = view.selections().iter().map(|s| (s.anchor, s.head)).collect();
        Self { selections, main: view.main_index(), top: view.top(), left: view.left() }
    }

    /// The file may have become shorter or different since.
    fn view(&self, text: &Text, tab: usize) -> Result<View> {
        let fit = |p: usize| boundary(text, p.min(text.len()));
        let mut view = View::new(tab);
        let selections = self.selections.iter().map(|(a, h)| Ok(Selection::new(fit(*a)?, fit(*h)?)));
        view.select(selections.collect::<Result<_>>()?, self.main.min(self.selections.len().max(1) - 1));
        // `max` also turns NaN into 0.
        view.set_place(self.top.max(0.0).min((text.line_count() - 1) as f64), self.left.max(0.0));
        Ok(view)
    }
}

impl Workspace {
    pub fn arrangement(&self) -> Tree<PaneState> {
        let state = |id: PaneId| {
            let pane = &self.panes[&id];
            let places = pane.views.iter().map(|(file, view)| (*file, Place::of(view))).collect();
            PaneState { file: pane.file, places, focused: id == self.focus() }
        };
        self.layout().tree().clone().map(&mut { state })
    }

    /// Replaces all panes. Files that are not open are left out.
    pub fn arrange(&mut self, tree: Tree<PaneState>) -> Result<()> {
        let mut panes = BTreeMap::new();
        let mut focus = None;
        let mut failed = Ok(());
        let spare = self.focused().0;
        let tree = tree.map(&mut |state: PaneState| {
            let id = PaneId(self.next_id);
            self.next_id += 1;
            let mut views = BTreeMap::new();
            for (file, place) in &state.places {
                let Some(text) = self.document(*file).map(|d| d.text()) else { continue };
                match place.view(text, self.tabs.0) {
                    Ok(view) => drop(views.insert(*file, view)),
                    Err(e) => failed = Err(e),
                }
            }
            let file = if self.document(state.file).is_some() { state.file } else { spare };
            views.entry(file).or_insert_with(|| View::new(self.tabs.0));
            panes.insert(id, Pane { file, views });
            if state.focused || focus.is_none() {
                focus = Some(id);
            }
            id
        });
        failed?;
        if let Some(focus) = focus {
            self.panes = panes;
            self.layout = Layout::from_tree(tree, focus);
        }
        Ok(())
    }
}
