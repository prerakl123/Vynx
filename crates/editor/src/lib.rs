//! Everything an editor window needs to know that does not depend on how it is drawn.
//!
//! - [`Workspace`] owns the open files and the panes that show them. Every [`Command`]
//!   goes through it, so an edit in one pane also moves the cursors of the others.
//! - [`View`] is one pane's look at one file: its cursors and scroll position.
//! - [`Layout`] is the tree of splits.
//! - [`Workspace::arrangement`] tells where everything is, to bring it back later.
//! - [`motion`] has blinking and gliding as functions of time.
//! - [`Shown`] turns a line into text that is safe to draw.
//!
//! Lines longer than [`LONG_LINE`] bytes are never read whole. In those, one byte
//! counts as one column.

mod layout;
mod line;
pub mod motion;
mod movement;
mod place;
mod selection;
mod view;
mod workspace;

pub use layout::{Axis, Divider, Layout, PaneId, Rect, Tree};
pub use line::{Clip, LONG_LINE, Shown, TAB_WIDTH};
pub use movement::Motion;
pub use place::{PaneState, Place};
pub use selection::Selection;
pub use view::View;
pub use workspace::{Command, FileId, Outcome, Workspace};
