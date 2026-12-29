//! How panes share the window: a tree of splits.

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct PaneId(pub(crate) u32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axis {
    /// Side by side.
    Right,
    /// One above the other.
    Down,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The gap between two panes. `index` stays valid until the next split or close.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Divider {
    pub index: usize,
    pub axis: Axis,
    pub rect: Rect,
    /// The area shared by the two sides.
    pub area: Rect,
}

/// Panes and the splits between them.
#[derive(Clone, Debug, PartialEq)]
pub enum Tree<T> {
    Pane(T),
    /// `share` is the part of the space that the first side gets.
    Split {
        axis: Axis,
        share: f32,
        sides: Box<[Tree<T>; 2]>,
    },
}

impl<T> Tree<T> {
    /// The same splits with something else in each pane, in reading order.
    pub fn map<U>(self, f: &mut impl FnMut(T) -> U) -> Tree<U> {
        match self {
            Tree::Pane(pane) => Tree::Pane(f(pane)),
            Tree::Split { axis, share, sides } => {
                let [a, b] = *sides;
                let sides = Box::new([a.map(f), b.map(f)]);
                Tree::Split { axis, share: fair(share), sides }
            }
        }
    }
}

type Node = Tree<PaneId>;

/// Never empty; one pane always has the focus.
pub struct Layout {
    root: Node,
    focus: PaneId,
}

/// Neither side of a split gets less than this part of it.
const SMALLEST: f32 = 0.1;

fn fair(share: f32) -> f32 {
    if share.is_finite() { share.clamp(SMALLEST, 1.0 - SMALLEST) } else { 0.5 }
}

impl Layout {
    pub(crate) fn new(pane: PaneId) -> Self {
        Self { root: Node::Pane(pane), focus: pane }
    }

    /// `focus` must be in the tree.
    pub(crate) fn from_tree(root: Tree<PaneId>, focus: PaneId) -> Self {
        Self { root, focus }
    }

    pub fn tree(&self) -> &Tree<PaneId> {
        &self.root
    }

    pub fn focus(&self) -> PaneId {
        self.focus
    }

    /// Panes in reading order.
    pub fn panes(&self) -> Vec<PaneId> {
        fn walk(node: &Node, out: &mut Vec<PaneId>) {
            match node {
                Node::Pane(id) => out.push(*id),
                Node::Split { sides, .. } => sides.iter().for_each(|s| walk(s, out)),
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &mut out);
        out
    }

    /// False if there is no such pane.
    pub(crate) fn set_focus(&mut self, pane: PaneId) -> bool {
        let known = self.panes().contains(&pane);
        if known {
            self.focus = pane;
        }
        known
    }

    /// Moves the focus by `step` panes, going round at the ends.
    pub(crate) fn focus_next(&mut self, step: isize) {
        let panes = self.panes();
        let at = panes.iter().position(|p| *p == self.focus).unwrap_or(0) as isize;
        self.focus = panes[(at + step).rem_euclid(panes.len() as isize) as usize];
    }

    /// Halves the focused pane and gives the second half, and the focus, to `new`.
    pub(crate) fn split(&mut self, axis: Axis, new: PaneId) {
        fn walk(node: &mut Node, old: PaneId, axis: Axis, new: PaneId) {
            match node {
                Node::Pane(id) if *id == old => {
                    let sides = Box::new([Node::Pane(old), Node::Pane(new)]);
                    *node = Node::Split { axis, share: 0.5, sides };
                }
                Node::Pane(_) => {}
                Node::Split { sides, .. } => sides.iter_mut().for_each(|s| walk(s, old, axis, new)),
            }
        }
        walk(&mut self.root, self.focus, axis, new);
        self.focus = new;
    }

    /// Gives the pane's space to its neighbour. False for the last pane.
    pub(crate) fn close(&mut self, pane: PaneId) -> bool {
        /// Returns the tree without the pane.
        fn walk(node: Node, pane: PaneId) -> Option<Node> {
            match node {
                Node::Pane(id) => (id != pane).then_some(node),
                Node::Split { axis, share, sides } => {
                    let [a, b] = *sides;
                    match (walk(a, pane), walk(b, pane)) {
                        (Some(a), Some(b)) => Some(Node::Split { axis, share, sides: Box::new([a, b]) }),
                        (a, b) => a.or(b),
                    }
                }
            }
        }
        let panes = self.panes();
        let Some(at) = panes.iter().position(|p| *p == pane) else { return false };
        if panes.len() == 1 {
            return false;
        }
        let root = std::mem::replace(&mut self.root, Node::Pane(pane));
        if let Some(root) = walk(root, pane) {
            self.root = root;
        }
        if self.focus == pane {
            self.focus = panes[if at == 0 { 1 } else { at - 1 }];
        }
        true
    }

    /// Where everything goes in `area`, leaving `gap` between panes.
    pub fn arrange(&self, area: Rect, gap: f32) -> (Vec<(PaneId, Rect)>, Vec<Divider>) {
        fn walk(node: &Node, area: Rect, gap: f32, panes: &mut Vec<(PaneId, Rect)>, gaps: &mut Vec<Divider>) {
            let (axis, share, sides) = match node {
                Node::Pane(id) => return panes.push((*id, area)),
                Node::Split { axis, share, sides } => (*axis, *share, sides),
            };
            let (mut a, mut rect, mut b) = (area, area, area);
            // Whole pixels, so that nothing is drawn blurred.
            match axis {
                Axis::Right => {
                    a.width = ((area.width - gap) * share).round().max(0.0);
                    rect.x += a.width;
                    rect.width = gap;
                    b.x = rect.x + gap;
                    b.width = (area.width - gap - a.width).max(0.0);
                }
                Axis::Down => {
                    a.height = ((area.height - gap) * share).round().max(0.0);
                    rect.y += a.height;
                    rect.height = gap;
                    b.y = rect.y + gap;
                    b.height = (area.height - gap - a.height).max(0.0);
                }
            }
            gaps.push(Divider { index: gaps.len(), axis, rect, area });
            walk(&sides[0], a, gap, panes, gaps);
            walk(&sides[1], b, gap, panes, gaps);
        }
        let (mut panes, mut gaps) = (Vec::new(), Vec::new());
        walk(&self.root, area, gap, &mut panes, &mut gaps);
        (panes, gaps)
    }

    /// Moves a divider to a point, given in the same coordinates as its area.
    pub fn drag(&mut self, divider: Divider, x: f32, y: f32) {
        let part = match divider.axis {
            Axis::Right => (x - divider.area.x) / divider.area.width,
            Axis::Down => (y - divider.area.y) / divider.area.height,
        };
        self.set_ratio(divider.index, part);
    }

    /// Sets the first side's share of a split.
    pub fn set_ratio(&mut self, divider: usize, share: f32) {
        /// Counts splits in the same order as `arrange`.
        fn walk(node: &mut Node, left: &mut usize, share: f32) {
            let Node::Split { share: old, sides, .. } = node else { return };
            if *left == 0 {
                *old = share;
            }
            // Wraps after the one we want, and so never reaches 0 again.
            *left = left.wrapping_sub(1);
            sides.iter_mut().for_each(|s| walk(s, left, share));
        }
        if share.is_finite() {
            walk(&mut self.root, &mut { divider }, fair(share));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { x: 0.0, y: 0.0, width: 1004.0, height: 604.0 };

    fn rects(layout: &Layout) -> Vec<(u32, [f32; 4])> {
        let (panes, _) = layout.arrange(AREA, 4.0);
        panes.iter().map(|(id, r)| (id.0, [r.x, r.y, r.width, r.height])).collect()
    }

    #[test]
    fn splits_nest_and_close() {
        let mut layout = Layout::new(PaneId(0));
        layout.split(Axis::Right, PaneId(1));
        layout.split(Axis::Down, PaneId(2));
        assert_eq!(layout.focus(), PaneId(2));
        assert_eq!(
            rects(&layout),
            [
                (0, [0.0, 0.0, 500.0, 604.0]),
                (1, [504.0, 0.0, 500.0, 300.0]),
                (2, [504.0, 304.0, 500.0, 300.0])
            ]
        );
        assert!(layout.close(PaneId(1)));
        assert_eq!(layout.focus(), PaneId(2));
        assert_eq!(rects(&layout), [(0, [0.0, 0.0, 500.0, 604.0]), (2, [504.0, 0.0, 500.0, 604.0])]);
        assert!(layout.close(PaneId(2)));
        assert_eq!(layout.focus(), PaneId(0));
        assert!(!layout.close(PaneId(0)), "the last pane stays");
        assert!(!layout.close(PaneId(9)));
    }

    #[test]
    fn focus_goes_round() {
        let mut layout = Layout::new(PaneId(0));
        layout.split(Axis::Right, PaneId(1));
        layout.split(Axis::Down, PaneId(2));
        layout.focus_next(1);
        assert_eq!(layout.focus(), PaneId(0));
        layout.focus_next(-1);
        assert_eq!(layout.focus(), PaneId(2));
        assert!(!layout.set_focus(PaneId(7)));
    }

    #[test]
    fn dividers_resize_their_own_split() {
        let mut layout = Layout::new(PaneId(0));
        layout.split(Axis::Right, PaneId(1));
        layout.split(Axis::Down, PaneId(2));
        layout.set_focus(PaneId(0));
        layout.split(Axis::Down, PaneId(3));
        let (_, gaps) = layout.arrange(AREA, 4.0);
        assert_eq!(gaps.iter().map(|d| d.axis).collect::<Vec<_>>(), [Axis::Right, Axis::Down, Axis::Down]);
        // The third is on the right-hand side, between panes 1 and 2.
        layout.drag(gaps[2], 700.0, 151.0);
        let rects = rects(&layout);
        assert_eq!(rects[2], (1, [504.0, 0.0, 500.0, 150.0]));
        assert_eq!(rects[0].1[3], 300.0, "the left side is unchanged");
        layout.set_ratio(0, -5.0);
        assert_eq!(layout.arrange(AREA, 4.0).0[0].1.width, 100.0);
        layout.set_ratio(0, f32::NAN);
        assert_eq!(layout.arrange(AREA, 4.0).0[0].1.width, 100.0);
    }
}
