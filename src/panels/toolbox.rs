//! Drawing tools, mouse button colors, priority and overlay controls.
use super::label;
use crate::{
    ACCENT, App, INK, MUTED, PAPER,
    canvas::{Canvas, PaintMode, Tool, priority_color},
    dialog::Action,
};
use eframe::egui::{self, Button, Color32, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use qrayon::{Cell, Priority};

/// Draw each tool with a small geometric icon and a text label.
fn button(ui: &mut Ui, canvas: &mut Canvas, tool: Tool, width: f32) {
    let (name, help) = match tool {
        Tool::Move => (
            "Move",
            "M · Move all painted squares together. The arrow keys move one square at a time.",
        ),
        Tool::Fill => (
            "Fill",
            "F · Fill a connected area. Diagonal corners stay separate.",
        ),
        Tool::Brush => ("Brush", "P · Paint freehand"),
        Tool::Line => ("Line", "L · Drag between two endpoints"),
        Tool::Circle => ("Circle", "C · Drag from the center to the edge"),
        Tool::Rectangle => ("Rect", "R · Drag between opposite corners"),
    };
    let selected = canvas.tool == tool;
    let fg = if selected { Color32::WHITE } else { INK };
    let bg = if selected { INK } else { PAPER };
    let response = ui.add_sized(
        [width, 34.],
        Button::new(RichText::new(format!("      {name}")).color(fg)).fill(bg),
    );
    let center = response.rect.left_center() + vec2(16., 0.);
    let painter = ui.painter();
    let stroke = Stroke::new(1.7_f32, fg);
    let start = center + vec2(-5., 5.);
    let end = center + vec2(5., -5.);
    match tool {
        Tool::Fill => {
            let bucket = [(-8., 1.), (-2., -5.), (5., 2.), (-1., 8.), (-8., 1.)];
            painter.add(egui::Shape::line(
                bucket.map(|(x, y)| center + vec2(x, y)).to_vec(),
                stroke,
            ));
            painter.line_segment([center + vec2(-6., -8.), center + vec2(-1., 0.)], stroke);
            painter.circle_filled(center + vec2(6., 6.), 2., fg);
        }
        Tool::Move => {
            for direction in [vec2(-1., 0.), vec2(1., 0.), vec2(0., -1.), vec2(0., 1.)] {
                let tip = center + direction * 8.;
                painter.line_segment([center, tip], stroke);
                for sign in [-1., 1.] {
                    painter.line_segment(
                        [tip, tip - direction * 3. + direction.rot90() * 3. * sign],
                        stroke,
                    );
                }
            }
        }
        Tool::Brush => {
            painter.line_segment([center + vec2(-1., 1.), end], Stroke::new(3.5_f32, fg));
            painter.circle_filled(start, 3.5, fg);
        }
        Tool::Line => {
            painter.line_segment([start, end], stroke);
            for pos in [start, end] {
                painter.circle_filled(pos, 2.3, fg);
            }
        }
        Tool::Circle => {
            painter.circle_stroke(center, 6.5, stroke);
        }
        Tool::Rectangle => {
            painter.rect_stroke(
                Rect::from_center_size(center, vec2(14., 11.)),
                1,
                stroke,
                StrokeKind::Middle,
            );
        }
    }
    if response.on_hover_text(help).clicked() {
        canvas.select_tool(tool);
    }
}

/// Paint overlapping foreground and background swatches, a swap arrow and a reset icon.
fn colors(ui: &mut Ui, canvas: &mut Canvas) {
    ui.horizontal(|ui| {
        let (area, response) = ui.allocate_exact_size(vec2(71., 54.), Sense::click());
        let front = Rect::from_min_size(area.min, vec2(46., 33.));
        let back = Rect::from_min_max(area.max - front.size(), area.max);
        let reset = Rect::from_min_size(area.min + vec2(0., 35.), vec2(22., 19.));
        let swap = Rect::from_min_size(area.min + vec2(48., 0.), vec2(23., 20.));
        let swatch = |rect, dark| {
            ui.painter().rect(
                rect,
                2,
                if dark { Color32::BLACK } else { Color32::WHITE },
                Stroke::new(1_f32, MUTED),
                StrokeKind::Inside,
            );
        };
        swatch(back, !canvas.foreground);
        swatch(front, canvas.foreground);
        swatch(
            Rect::from_min_max(reset.max - vec2(14., 12.), reset.max),
            false,
        );
        swatch(Rect::from_min_size(reset.min, vec2(14., 12.)), true);
        let a = swap.center() + vec2(-7., -5.);
        let b = swap.center() + vec2(6., 6.);
        let elbow = egui::pos2(b.x, a.y);
        let stroke = Stroke::new(1.7_f32, ACCENT);
        ui.painter().line_segment([a, elbow], stroke);
        ui.painter().line_segment([elbow, b], stroke);
        for sign in [-1., 1.] {
            ui.painter()
                .line_segment([a, a + vec2(4., 4. * sign)], stroke);
            ui.painter()
                .line_segment([b, b + vec2(4. * sign, -4.)], stroke);
        }
        if let Some(pos) = response.hover_pos() {
            let (dark, help) = if reset.contains(pos) {
                (true, "D · Reset to black and white")
            } else if front.contains(pos) {
                (
                    canvas.foreground,
                    "Paint with foreground and background colors",
                )
            } else {
                (!canvas.foreground, "X · Swap foreground and background")
            };
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(help)
                .clicked()
            {
                canvas.set_color(dark);
            }
        }
        ui.vertical(|ui| match canvas.mode {
            PaintMode::Color => {
                let (left, right) = if canvas.foreground {
                    ("Black", "White")
                } else {
                    ("White", "Black")
                };
                ui.label(format!("Left    {left}"));
                ui.label(format!("Right  {right}"));
                ui.small("X swap · D reset");
            }
            PaintMode::Priority => {
                ui.small("Dots show priority. Both buttons keep the colors.");
            }
            PaintMode::Erase => {
                ui.small("Both buttons remove color and priority.");
            }
        });
    });
}

impl App {
    /// Tool geometry is independent of the kind of edit and the chosen priority.
    pub(super) fn tools(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(5., 4.);
        let canvas = &mut self.canvas;
        label(ui, "TOOLS");
        let width = (ui.available_width() - 5.) / 2.;
        for row in [
            [Tool::Brush, Tool::Line],
            [Tool::Circle, Tool::Rectangle],
            [Tool::Fill, Tool::Move],
        ] {
            ui.horizontal(|ui| {
                for tool in row {
                    button(ui, canvas, tool, width);
                }
            });
        }
        let moving = canvas.tool == Tool::Move;
        ui.add_enabled_ui(
            !canvas.filled && !moving && canvas.tool != Tool::Fill,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label("Size");
                    ui.spacing_mut().slider_width = 94.;
                    ui.add(egui::Slider::new(&mut canvas.width, 1..=9).show_value(false))
                        .on_hover_text(
                            "Brush diameter or outline width in squares. Use [ and ] to adjust.",
                        );
                    ui.label(format!("{} px", canvas.width));
                });
            },
        );
        ui.horizontal(|ui| match canvas.tool {
            Tool::Fill => {
                ui.small("Click a connected area.");
            }
            Tool::Move => {
                ui.small("Drag all paint or use arrows.");
            }
            Tool::Brush => {
                ui.small("Drag to draw freehand.");
            }
            Tool::Line => {
                ui.small("Drag between two points.");
            }
            Tool::Circle => {
                ui.checkbox(&mut canvas.filled, "Fill");
                ui.small("Drag from center");
            }
            Tool::Rectangle => {
                ui.checkbox(&mut canvas.filled, "Fill rectangle");
            }
        });
        ui.separator();
        ui.add_enabled_ui(!moving, |ui| {
            label(ui, "PAINT");
            colors(ui, canvas);
            ui.horizontal(|ui| {
                ui.spacing_mut().button_padding.x = 6.;
                for (mode, name, help) in [
                    (
                        PaintMode::Color,
                        "Color",
                        "B or W · Paint black or white at the selected priority",
                    ),
                    (
                        PaintMode::Priority,
                        "Priority",
                        "T · Change only the priority of existing paint",
                    ),
                    (
                        PaintMode::Erase,
                        "Erase",
                        "E · Free the squares so either color is allowed",
                    ),
                ] {
                    ui.selectable_value(&mut canvas.mode, mode, name)
                        .on_hover_text(help);
                }
            });
            ui.separator();
            label(ui, "PRIORITY");
            ui.add_enabled_ui(canvas.mode != PaintMode::Erase, |ui| {
                for (priority, name) in [
                    (Priority::Required, "Required"),
                    (Priority::High, "High"),
                    (Priority::Preferred, "Preferred"),
                ] {
                    let selected = canvas.priority == priority;
                    let text =
                        RichText::new(name).color(if selected { Color32::WHITE } else { INK });
                    let response = ui.add_sized(
                        [ui.available_width(), 28.],
                        Button::new(text).fill(if selected { INK } else { PAPER }),
                    );
                    ui.painter().circle_filled(
                        response.rect.left_center() + vec2(15., 0.),
                        4.5,
                        priority_color(priority),
                    );
                    if response.clicked() {
                        canvas.priority = priority;
                    }
                }
            });
        });
        ui.separator();
        label(ui, "OVERLAYS");
        ui.checkbox(&mut canvas.fixed, "Fixed squares")
            .on_hover_text("Show QR patterns and colors the suffix cannot change in this layout. Hiding them keeps your paint intact.");
        ui.checkbox(&mut canvas.misses, "Show misses");
        ui.separator();
        if ui
            .add_sized([ui.available_width(), 30.], Button::new("Import picture"))
            .on_hover_text("Ctrl+I · Place a PNG, JPEG, BMP, GIF, WebP or SVG image")
            .clicked()
        {
            self.browse(Action::Import);
        }
        if ui
            .add_sized([ui.available_width(), 30.], Button::new("Clear drawing"))
            .clicked()
        {
            let mut draft = self.draft.clone();
            draft.cells.fill(Cell::Free);
            self.edit(draft);
        }
        ui.small("Scroll to zoom. Drag with the middle button or hold Space to pan.");
    }
}
