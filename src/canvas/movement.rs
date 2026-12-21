//! Whole-drawing movement for drags, keyboard nudges and searches in nearby positions.
use qrayon::{Cell, Draft};

/// The smallest rectangle around all explicit requests, including white ones.
pub(super) struct Bounds {
    /// Leftmost painted column.
    pub left: usize,
    /// Rightmost painted column.
    pub right: usize,
    /// Top painted row.
    pub top: usize,
    /// Bottom painted row.
    pub bottom: usize,
}

impl Bounds {
    /// Ignore the QR overlay and any unpainted margin.
    pub fn of(cells: &[Cell], n: usize) -> Option<Self> {
        let mut bounds = Self {
            left: n,
            right: 0,
            top: n,
            bottom: 0,
        };
        for (i, &cell) in cells.iter().enumerate() {
            if cell != Cell::Free {
                bounds.left = bounds.left.min(i % n);
                bounds.right = bounds.right.max(i % n);
                bounds.top = bounds.top.min(i / n);
                bounds.bottom = bounds.bottom.max(i / n);
            }
        }
        (bounds.left < n).then_some(bounds)
    }

    /// Clamp each coordinate independently so a drawing can slide along an edge.
    fn clamp(&self, n: usize, x: isize, y: isize) -> (isize, isize) {
        (
            x.clamp(-(self.left as isize), (n - 1 - self.right) as isize),
            y.clamp(-(self.top as isize), (n - 1 - self.bottom) as isize),
        )
    }

    /// Copy from the press snapshot so overlapping moves leave no trail.
    pub fn translate(&self, source: &[Cell], dest: &mut [Cell], n: usize, x: isize, y: isize) {
        let (dx, dy) = self.clamp(n, x, y);
        dest.fill(Cell::Free);
        let width = self.right - self.left + 1;
        for row in self.top..=self.bottom {
            let from = row * n + self.left;
            let to = row.saturating_add_signed(dy) * n + self.left.saturating_add_signed(dx);
            dest[to..to + width].copy_from_slice(&source[from..from + width]);
        }
    }
}

/// Return only exact shifts for keyboard movement and search. Skip blocked directions.
pub(crate) fn shift(draft: &Draft, x: isize, y: isize) -> Option<Draft> {
    let n = draft.size();
    let bounds = Bounds::of(&draft.cells, n)?;
    if bounds.clamp(n, x, y) != (x, y) {
        return None;
    }
    let mut moved = draft.clone();
    bounds.translate(&draft.cells, &mut moved.cells, n, x, y);
    Some(moved)
}
