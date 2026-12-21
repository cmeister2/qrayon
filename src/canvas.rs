//! Editor gestures operate on painting coordinates, independent of the QR mask.
mod movement;
mod stroke;
use crate::{ACCENT, INK, MUTED, PAPER};
use eframe::egui::{
    self, Color32, CursorIcon, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2,
};
use movement::Bounds;
pub(super) use movement::shift;
use qrayon::{Candidate, Cell, Draft, Priority};
pub(super) use stroke::{PaintMode, Tool};
use stroke::{StrokeState, fill_region, stamp};

/// A full QR can supply every color. A guide can supply only the fixed colors.
#[derive(Clone, Copy)]
pub(super) enum Overlay<'a> {
    /// Verified for the active revision.
    Verified(&'a Candidate),
    /// Protected patterns and, when available, suffix-independent squares.
    Guide(&'a [Option<bool>]),
}

impl Overlay<'_> {
    /// Color available for checking a request. Unknown cells are never misses.
    fn color(self, i: usize) -> Option<bool> {
        match self {
            Self::Verified(c) => Some(c.display()[i]),
            Self::Guide(squares) => squares.get(i).copied().flatten(),
        }
    }

    /// Whether the displayed picture differs from the conventional encoding here.
    fn changed(self, i: usize) -> bool {
        matches!(self, Self::Verified(c) if c.grid[i] != c.display()[i])
    }

    /// The fixed overlay never fills a free cell with a speculative color.
    fn fixed(self, i: usize) -> Option<bool> {
        match self {
            Self::Verified(c) => (c.fixed.get(i) == Some(&true)).then_some(c.grid[i]),
            _ => self.color(i),
        }
    }
}

/// Blue tones distinguish fixed modules from user paint.
fn fixed_color(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(126, 151, 165)
    } else {
        Color32::from_rgb(209, 221, 227)
    }
}

/// Dots on the drawing match the priority controls.
pub(super) fn priority_color(priority: Priority) -> Color32 {
    match priority {
        Priority::Required => Color32::from_rgb(8, 172, 155),
        Priority::High => Color32::from_rgb(224, 155, 24),
        Priority::Preferred => Color32::from_rgb(161, 122, 224),
    }
}

/// Outline a known disagreement with the selected layout.
const MISS: Color32 = Color32::from_rgb(241, 89, 54);

/// Session-only painting and viewing controls.
pub(super) struct Canvas {
    /// Left button paints black when true. The right button paints the opposite color.
    pub(super) foreground: bool,
    /// Paint a color, adjust priorities, or erase.
    pub(super) mode: PaintMode,
    /// Priority for subsequent painted cells.
    pub(super) priority: Priority,
    /// Geometry of the next stroke.
    pub(super) tool: Tool,
    /// Brush diameter or outline thickness in QR squares.
    pub(super) width: usize,
    /// Fill the interior of a circle or rectangle.
    pub(super) filled: bool,
    /// Highlight mismatches on the painting only.
    pub(super) misses: bool,
    /// Overlay suffix-independent cells.
    pub(super) fixed: bool,
    /// Zoom relative to the available area.
    pub(super) zoom: f32,
    /// Offset of the zoomed viewport.
    pan: Vec2,
    /// Button and last position of a pan gesture.
    panning: Option<(PointerButton, Pos2)>,
    /// Currently active drag.
    stroke: Option<StrokeState>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            foreground: true,
            mode: PaintMode::Color,
            priority: Priority::High,
            tool: Tool::Brush,
            width: 1,
            filled: false,
            panning: None,
            misses: true,
            fixed: true,
            zoom: 1.,
            pan: Vec2::ZERO,
            stroke: None,
        }
    }
}

/// Clamp a pointer over the nearest grid cell, even during a drag outside the frame.
fn grid_pos(point: Pos2, origin: Pos2, pitch: f32, n: usize) -> (usize, usize) {
    let at = (point - origin) / pitch;
    ((at.x as usize).min(n - 1), (at.y as usize).min(n - 1))
}

impl Canvas {
    /// Block keyboard editing until the pointer gesture ends.
    pub(super) fn active(&self) -> bool {
        self.stroke.is_some() || self.panning.is_some()
    }

    /// An explicit paint command leaves Move and restores freehand drawing.
    pub(super) fn set_mode(&mut self, mode: PaintMode) {
        if self.tool == Tool::Move {
            self.select_tool(Tool::Brush);
        }
        self.mode = mode;
    }

    /// Choose the foreground and return to color painting.
    pub(super) fn set_color(&mut self, dark: bool) {
        self.foreground = dark;
        self.set_mode(PaintMode::Color);
    }

    /// Start with a circle outline and a filled rectangle.
    pub(super) fn select_tool(&mut self, tool: Tool) {
        if self.tool != tool {
            self.tool = tool;
            self.filled = tool == Tool::Rectangle;
        }
    }

    /// Render the editor and return the old painting once at the start of each gesture.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        draft: &mut Draft,
        overlay: Overlay<'_>,
    ) -> Option<Draft> {
        let size = ui.available_size();
        let side = size.min_elem().max(1.);
        let (frame, response) = ui.allocate_exact_size(vec2(side, side), Sense::drag());
        let n = draft.size();
        let scale = ui.ctx().pixels_per_point();
        let pointer = response.hover_pos();
        if pointer.is_some() && !self.active() {
            let wheel = ui.input(|i| i.smooth_scroll_delta.y);
            if wheel != 0. {
                self.zoom = (self.zoom * (wheel * 0.005).exp()).clamp(1., 4.);
            }
        }
        let p = ((side * self.zoom * scale / n as f32).floor() / scale).max(1.);
        let extent = n as f32 * p;
        let pan_limit = Vec2::splat(((extent - side) / 2.).max(0.));
        self.pan = self.pan.clamp(-pan_limit, pan_limit);
        let origin_at = |pan: Vec2| {
            let corner = frame.center() - Vec2::splat(extent / 2.) + pan;
            egui::pos2(
                (corner.x * scale).round() / scale,
                (corner.y * scale).round() / scale,
            )
        };
        let mut origin = origin_at(self.pan);
        let space = ui.input(|i| i.key_down(egui::Key::Space)) && !ui.ctx().wants_keyboard_input();
        let mut old = None;
        // Take samples in order so unpressed pointer motion after a release cannot paint.
        for event in ui.input(|i| i.events.clone()) {
            let (pos, release) = match event {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    ..
                } => {
                    if self.active()
                        || !frame.contains(pos)
                        || !ui.is_enabled()
                        || ui.ctx().layer_id_at(pos) != Some(response.layer_id)
                    {
                        continue;
                    }
                    if button == PointerButton::Middle
                        || (space && button == PointerButton::Primary)
                    {
                        self.panning = Some((button, pos));
                    } else if matches!(button, PointerButton::Primary | PointerButton::Secondary)
                        && Rect::from_min_size(origin, Vec2::splat(extent)).contains(pos)
                    {
                        self.stroke = Some(StrokeState {
                            button,
                            before: draft.cells.clone(),
                            anchor: grid_pos(pos, origin, p, n),
                            dark: self.foreground == (button == PointerButton::Primary),
                            mode: self.mode,
                            priority: self.priority,
                            tool: self.tool,
                            width: self.width,
                            filled: self.filled,
                            recorded: false,
                        });
                    }
                    (pos, false)
                }
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: false,
                    ..
                } if self.stroke.as_ref().is_some_and(|s| s.button == button)
                    || self.panning.is_some_and(|(b, _)| b == button) =>
                {
                    (pos, true)
                }
                egui::Event::PointerMoved(pos) => (pos, false),
                _ => continue,
            };
            if let Some((_, last)) = &mut self.panning {
                self.pan = (self.pan + (pos - *last)).clamp(-pan_limit, pan_limit);
                *last = pos;
                origin = origin_at(self.pan);
            } else if let Some(stroke) = &mut self.stroke
                && (stroke.tool != Tool::Fill
                    || matches!(event, egui::Event::PointerButton { pressed: true, .. }))
            {
                stroke.draw(&mut draft.cells, n, grid_pos(pos, origin, p, n));
                if !stroke.recorded && draft.cells != stroke.before {
                    old.get_or_insert_with(|| Draft {
                        cells: stroke.before.clone(),
                        ..draft.clone()
                    });
                    stroke.recorded = true;
                }
            }
            if release {
                self.stroke = None;
                self.panning = None;
            }
        }
        // Some window systems drop the release if focus moves to a different window.
        self.stroke = self
            .stroke
            .take()
            .filter(|s| ui.input(|i| i.pointer.button_down(s.button)));
        self.panning = self
            .panning
            .filter(|(b, _)| ui.input(|i| i.pointer.button_down(*b)));
        let pan = self.panning.is_some() || space;
        let board = Rect::from_min_size(origin, Vec2::splat(extent));
        let painter = ui.painter_at(frame);
        let cell = |x: usize, y: usize| {
            Rect::from_min_size(origin + vec2(x as f32 * p, y as f32 * p), Vec2::splat(p))
        };
        painter.rect_filled(board, 0, Color32::from_rgb(220, 229, 235));
        for (i, &request) in draft.cells.iter().enumerate() {
            let rect = cell(i % n, i / n);
            if !frame.intersects(rect) {
                continue;
            }
            let mut border = None;
            let fill = match request {
                Cell::Free if self.fixed => overlay.fixed(i).map_or(PAPER, fixed_color),
                Cell::Free => PAPER,
                Cell::Paint { dark, priority } => {
                    if self.misses && overlay.color(i).is_some_and(|actual| actual != dark) {
                        border = Some(MISS);
                    } else if self.misses && overlay.changed(i) {
                        border = Some(Color32::from_rgb(232, 157, 16));
                    } else if priority == Priority::Required {
                        border = Some(ACCENT);
                    } else if priority == Priority::Preferred {
                        border = Some(Color32::from_rgb(169, 145, 220));
                    }
                    if dark { INK } else { Color32::WHITE }
                }
            };
            painter.rect_filled(rect.shrink(0.5 / scale), 0, fill);
            if let Some(color) = border {
                painter.rect_stroke(rect, 0, Stroke::new(1.8_f32, color), StrokeKind::Inside);
            }
            if self.mode == PaintMode::Priority
                && let Cell::Paint { priority, .. } = request
            {
                painter.circle_filled(rect.center(), (p * 0.22).min(5.), priority_color(priority));
            }
        }
        if self.tool == Tool::Move
            && let Some(bounds) = Bounds::of(&draft.cells, n)
        {
            let rect = cell(bounds.left, bounds.top).union(cell(bounds.right, bounds.bottom));
            painter.rect_stroke(rect, 0, Stroke::new(2_f32, ACCENT), StrokeKind::Outside);
        }
        if let Some(pos) = pointer.filter(|pos| board.contains(*pos)) {
            let (x, y) = grid_pos(pos, origin, p, n);
            let i = y * n + x;
            let mut hint = String::new();
            if self.tool == Tool::Fill && !pan && !self.active() {
                let region = fill_region(&draft.cells, n, i, self.mode);
                let tint = if self.mode == PaintMode::Erase {
                    Color32::from_rgba_unmultiplied(244, 86, 46, 63)
                } else {
                    Color32::from_rgba_unmultiplied(12, 184, 156, 64)
                };
                for &index in &region {
                    let square = cell(index % n, index / n);
                    if frame.intersects(square) {
                        painter.rect_filled(square.shrink(0.5 / scale), 0, tint);
                    }
                }
                hint = match region.len() {
                    0 => "\nClick a painted area.".into(),
                    1 => "\nFill 1 square".into(),
                    count => format!("\nFill {count} connected squares"),
                };
            }
            if !pan && self.tool != Tool::Move {
                let width = if matches!(self.tool, Tool::Brush | Tool::Line) {
                    self.width
                } else {
                    1
                };
                stamp(n, (x, y), width, |u, v| {
                    let color = if self.mode == PaintMode::Erase {
                        MISS
                    } else {
                        ACCENT
                    };
                    painter.rect_stroke(
                        cell(u, v),
                        0,
                        Stroke::new(1.5_f32, color),
                        StrokeKind::Inside,
                    );
                });
            }
            let detail = if overlay.changed(i) {
                "Artwork changed this square using error correction"
            } else {
                match overlay.fixed(i) {
                    Some(true) => "Fixed black in this layout",
                    Some(false) => "Fixed white in this layout",
                    None if matches!(overlay, Overlay::Verified(_)) => "Influenced by the suffix",
                    None => "No fixed color shown here",
                }
            };
            let request = match draft.cells[i] {
                Cell::Free => "Untouched".into(),
                Cell::Paint { dark, priority } => {
                    format!("{} · {priority:?}", if dark { "Black" } else { "White" })
                }
            };
            response
                .on_hover_cursor(if pan {
                    CursorIcon::Grabbing
                } else if self.tool == Tool::Move {
                    CursorIcon::Move
                } else {
                    CursorIcon::Crosshair
                })
                .on_hover_text(format!(
                    "Column {x}, row {y}   ·   {request}\n{detail}{hint}"
                ));
        }
        old
    }
}

/// A diagram of the constraints, deliberately separate from an exportable QR.
/// Keep required paint visible in unknown areas and flag known conflicts in red.
pub(super) fn guide(ui: &mut Ui, side: f32, draft: &Draft, squares: &[Option<bool>]) {
    let (area, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let n = draft.size();
    let scale = ui.ctx().pixels_per_point();
    let pitch = ((side - 12.) * scale / n as f32).floor().max(1.) / scale;
    let origin = area.center() - Vec2::splat(pitch * n as f32 / 2.);
    let painter = ui.painter();
    painter.rect_filled(area, 8, PAPER);
    for (i, &cell) in draft.cells.iter().enumerate() {
        let fixed = squares.get(i).copied().flatten();
        let rect = Rect::from_min_size(
            origin + vec2((i % n) as f32, (i / n) as f32) * pitch,
            Vec2::splat(pitch),
        );
        if let Cell::Paint {
            dark,
            priority: Priority::Required,
        } = cell
        {
            let border = if fixed.is_some_and(|v| v != dark) {
                MISS
            } else {
                ACCENT
            };
            painter.rect_filled(rect, 0, if dark { INK } else { Color32::WHITE });
            painter.rect_stroke(rect, 0, Stroke::new(1_f32, border), StrokeKind::Inside);
        } else if let Some(dark) = fixed {
            painter.rect_filled(rect, 0, fixed_color(dark));
        }
    }
}

/// Draw an unmodified QR at an integer device-pixel scale with a four-module margin.
pub(super) fn preview(ui: &mut Ui, side: f32, grid: &[bool], n: usize) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let scale = ui.ctx().pixels_per_point();
    let pitch = (side * scale / (n + 8) as f32).floor().max(1.);
    let origin =
        (rect.center().to_vec2() * scale - Vec2::splat(pitch * n as f32 / 2.)).round() / scale;
    ui.painter().rect_filled(rect, 8, Color32::WHITE);
    for (i, &dark) in grid.iter().enumerate() {
        if dark {
            let pos = origin + vec2((i % n) as f32, (i / n) as f32) * pitch / scale;
            ui.painter().rect_filled(
                Rect::from_min_size(pos.to_pos2(), Vec2::splat(pitch / scale)),
                0,
                Color32::BLACK,
            );
        }
    }
    ui.painter().rect_stroke(
        rect,
        8,
        Stroke::new(1_f32, MUTED.gamma_multiply(0.25)),
        StrokeKind::Inside,
    );
}

/// Center the drawing on a new grid without stretching individual modules.
pub(super) fn resized(draft: &Draft, version: u8) -> Draft {
    let mut new = Draft {
        version,
        ..draft.clone()
    };
    new.clamp_budget();
    let n = new.size();
    new.cells = vec![Cell::Free; n * n];
    let old = draft.size();
    let overlap = n.min(old);
    for y in 0..overlap {
        let start = (y + (old - overlap) / 2) * old + (old - overlap) / 2;
        let dest = (y + (n - overlap) / 2) * n + (n - overlap) / 2;
        new.cells[dest..dest + overlap].copy_from_slice(&draft.cells[start..start + overlap]);
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Enlarging a drawing does not change it when cropped back to the original size.
    #[test]
    fn grid_round_trip() {
        let mut d = Draft::default();
        d.cells[1] = Cell::Paint {
            dark: true,
            priority: Priority::Required,
        };
        assert_eq!(resized(&resized(&d, 10), 6), d);
    }
}
