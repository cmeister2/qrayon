//! Pixel geometry for a single pointer gesture. Coordinates are QR squares.
use super::movement::Bounds;
use eframe::egui::PointerButton;
use qrayon::{Cell, Priority};

/// Drawing mode, independent of the color, priority and eraser.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    /// Connect consecutive samples as the pointer moves.
    Brush,
    /// Connect the press point to the current endpoint.
    Line,
    /// Drag from the center to the edge.
    Circle,
    /// Drag between opposite corners.
    Rectangle,
    /// Apply the current paint mode to the connected area under the pointer.
    Fill,
    /// Translate every painted square as one drawing.
    Move,
}

/// What each tool changes inside its footprint.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaintMode {
    /// Request a color at the selected priority.
    Color,
    /// Change the priority of existing paint without touching free cells.
    Priority,
    /// Release both the color and the priority.
    Erase,
}

/// Visit the same round stamp for brush previews, freehand paint and line caps.
/// Even widths place the center between the pointed cell and its lower-right neighbor.
pub(super) fn stamp(
    n: usize,
    (x, y): (usize, usize),
    width: usize,
    mut visit: impl FnMut(usize, usize),
) {
    let offset = (width - 1) / 2;
    for j in 0..width {
        for i in 0..width {
            let dx = (2 * i + 1).abs_diff(width);
            let dy = (2 * j + 1).abs_diff(width);
            if dx * dx + dy * dy <= width * width
                && let Some(u) = (x + i).checked_sub(offset)
                && let Some(v) = (y + j).checked_sub(offset)
                && u < n
                && v < n
            {
                visit(u, v);
            }
        }
    }
}

/// Find the four-connected region on the painting alone. Priorities do not
/// split a color, and unpainted cells are distinct from explicit white paint.
pub(super) fn fill_region(cells: &[Cell], n: usize, seed: usize, mode: PaintMode) -> Vec<usize> {
    let color = |cell: Cell| match cell {
        Cell::Free => None,
        Cell::Paint { dark, .. } => Some(dark),
    };
    let target = color(cells[seed]);
    if target.is_none() && mode != PaintMode::Color {
        return Vec::new();
    }
    let mut region = vec![seed];
    let mut visited = vec![false; cells.len()];
    visited[seed] = true;
    let mut cursor = 0;
    while cursor < region.len() {
        let i = region[cursor];
        cursor += 1;
        let mut visit = |next: usize| {
            if !visited[next] && color(cells[next]) == target {
                visited[next] = true;
                region.push(next);
            }
        };
        if i % n > 0 {
            visit(i - 1);
        }
        if i % n + 1 < n {
            visit(i + 1);
        }
        if i >= n {
            visit(i - n);
        }
        if i + n < cells.len() {
            visit(i + n);
        }
    }
    region
}

/// Capture the tool and its settings when the user presses the mouse button.
pub(super) struct StrokeState {
    /// Only this button can finish the gesture.
    pub button: PointerButton,
    /// Original grid for retracting shape previews.
    pub before: Vec<Cell>,
    /// Last brush position, or the fixed start point of a shape.
    pub anchor: (usize, usize),
    /// Effect on each covered square.
    pub mode: PaintMode,
    /// Black when true, white when false.
    pub dark: bool,
    /// Importance for new requests or priority edits.
    pub priority: Priority,
    /// Whether this gesture already created an undo entry.
    pub recorded: bool,
    /// The selected drawing tool.
    pub tool: Tool,
    /// Diameter of the brush or thickness of an outline, in grid squares.
    pub width: usize,
    /// Paint the full interior of a rectangle or circle.
    pub filled: bool,
}

impl StrokeState {
    /// Apply one brush sample. Priority changes only affect painted squares.
    fn apply(&self, cell: &mut Cell) {
        match self.mode {
            PaintMode::Color => {
                *cell = Cell::Paint {
                    dark: self.dark,
                    priority: self.priority,
                }
            }
            PaintMode::Priority => {
                if let Cell::Paint { priority, .. } = cell {
                    *priority = self.priority;
                }
            }
            PaintMode::Erase => *cell = Cell::Free,
        }
    }

    /// Freehand strokes accumulate. Other tools redraw from the press snapshot.
    pub fn draw(&mut self, cells: &mut [Cell], n: usize, to: (usize, usize)) {
        let (x, y) = self.anchor;
        let (u, v) = to;
        if matches!(self.tool, Tool::Line | Tool::Circle | Tool::Rectangle) {
            cells.copy_from_slice(&self.before);
        }
        match self.tool {
            Tool::Fill => {
                for i in fill_region(&self.before, n, y * n + x, self.mode) {
                    self.apply(&mut cells[i]);
                }
            }
            Tool::Move => {
                if let Some(bounds) = Bounds::of(&self.before, n) {
                    bounds.translate(
                        &self.before,
                        cells,
                        n,
                        u as isize - x as isize,
                        v as isize - y as isize,
                    );
                }
            }
            Tool::Brush | Tool::Line => {
                let steps = x.abs_diff(u).max(y.abs_diff(v)).max(1);
                for i in 0..=steps {
                    let lerp = |a, b| (a * (steps - i) + b * i + steps / 2) / steps;
                    stamp(n, (lerp(x, u), lerp(y, v)), self.width, |col, row| {
                        self.apply(&mut cells[row * n + col]);
                    });
                }
                if self.tool == Tool::Brush {
                    self.anchor = to;
                }
            }
            Tool::Rectangle => {
                let (left, right) = (x.min(u), x.max(u));
                let (top, bottom) = (y.min(v), y.max(v));
                for row in top..=bottom {
                    for col in left..=right {
                        let edge = (col - left)
                            .min(right - col)
                            .min(row - top)
                            .min(bottom - row);
                        if self.filled || edge < self.width {
                            self.apply(&mut cells[row * n + col]);
                        }
                    }
                }
            }
            Tool::Circle => {
                let radius = (x.abs_diff(u) as f32).hypot(y.abs_diff(v) as f32).round() as usize;
                // Compare doubled distances to include the half-cell rim. The
                // outline grows inward so the chosen radius stays put.
                let outer = 2 * radius + 1;
                let inner = outer.saturating_sub(2 * self.width);
                for row in y.saturating_sub(radius)..=(y + radius).min(n - 1) {
                    for col in x.saturating_sub(radius)..=(x + radius).min(n - 1) {
                        let d2 = 4 * (col.abs_diff(x).pow(2) + row.abs_diff(y).pow(2));
                        if d2 <= outer * outer && (self.filled || d2 >= inner * inner) {
                            self.apply(&mut cells[row * n + col]);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Diagonal contact and wrapping from one row to the next do not connect paint.
    #[test]
    fn fill_follows_edges_and_distinguishes_white_from_free() {
        let white = Cell::Paint {
            dark: false,
            priority: Priority::Required,
        };
        let mut cells = [Cell::Free; 16];
        for i in [2, 3, 4, 7, 10] {
            cells[i] = white;
        }
        cells[3] = Cell::Paint {
            dark: false,
            priority: Priority::High,
        };
        for mode in [PaintMode::Color, PaintMode::Priority, PaintMode::Erase] {
            assert_eq!(fill_region(&cells, 4, 2, mode), [2, 3, 7]);
        }
        assert!(fill_region(&cells, 4, 0, PaintMode::Erase).is_empty());
        assert!(fill_region(&cells, 4, 0, PaintMode::Priority).is_empty());
        assert_eq!(fill_region(&cells, 4, 0, PaintMode::Color).len(), 11);
    }

    /// Flooding the largest blank grid visits every cell exactly once.
    #[test]
    fn fill_whole_grid() {
        let n = 57;
        let mut area = fill_region(&vec![Cell::Free; n * n], n, n * n - 1, PaintMode::Color);
        area.sort_unstable();
        assert!(area.into_iter().eq(0..n * n));
    }

    /// All sizes have the promised diameter and stay inside the grid at each corner.
    #[test]
    fn stamp_width_and_clipping() {
        for width in 1..=9 {
            let mut marked = [false; 21 * 21];
            stamp(21, (10, 10), width, |x, y| marked[y * 21 + x] = true);
            assert_eq!(
                marked.chunks(21).filter(|row| row.contains(&true)).count(),
                width
            );
            assert_eq!(
                marked
                    .chunks(21)
                    .nth(10)
                    .unwrap()
                    .iter()
                    .filter(|&&c| c)
                    .count(),
                width
            );
            for center in [(0, 0), (20, 0), (20, 20), (0, 20)] {
                let mut seen = false;
                stamp(21, center, width, |x, y| {
                    assert!(x < 21 && y < 21);
                    seen |= (x, y) == center;
                });
                assert!(seen);
            }
        }
    }

    /// Circle outlines are symmetric and preserve earlier paint inside the ring.
    #[test]
    fn circle_outline_and_fill() {
        let ink = Cell::Paint {
            dark: true,
            priority: Priority::High,
        };
        let mut stroke = StrokeState {
            button: PointerButton::Primary,
            tool: Tool::Circle,
            width: 2,
            mode: PaintMode::Erase,
            dark: true,
            priority: Priority::High,
            recorded: false,
            filled: false,
            anchor: (7, 7),
            before: vec![ink; 225],
        };
        let mut cells = stroke.before.clone();
        stroke.draw(&mut cells, 15, (10, 11));
        for (i, &cell) in cells.iter().enumerate() {
            assert_eq!(cell, cells[224 - i]);
            assert_eq!(cell, cells[(i % 15) * 15 + i / 15]);
        }
        assert_eq!(
            &cells[112..119],
            &[ink, ink, ink, ink, Cell::Free, Cell::Free, ink]
        );
        stroke.filled = true;
        stroke.draw(&mut cells, 15, (7, 2));
        assert_eq!(cells[112], Cell::Free);
        stroke.anchor = (0, 0);
        stroke.draw(&mut cells, 15, (4, 0));
        assert_eq!(cells[4 * 15], Cell::Free);
        assert_eq!(cells[4 * 15 + 4], ink);
        assert_eq!(cells[112], ink);
    }
}
