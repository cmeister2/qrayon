//! On WSLg, draw the frame in the same Wayland surface as the editor.
//! The default frame uses separate shared-memory buffers for the title and
//! borders. Weston can crash while copying those buffers after a resize.
//! See <https://github.com/microsoft/wslg/issues/1386>.

use crate::{INK, MUTED};
use eframe::egui::{
    Align2, Color32, Context, CursorIcon, FontId, PointerButton, Pos2, Rect, ResizeDirection,
    Sense, Stroke, StrokeKind, Ui, ViewportCommand, vec2,
};

/// Leave the system frame in place on X11 and outside WSL.
pub(super) fn integrated() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("WSL_DISTRO_NAME").is_some()
        && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
}

/// Ask the compositor to maximize or restore the window.
fn toggle_size(ctx: &Context) {
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
}

/// Native window actions at the right of the document toolbar, in right-to-left order.
pub(super) fn buttons(ui: &mut Ui) {
    let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
    let toggle = if maximized { "Restore" } else { "Maximize" };
    for action in ["Close", toggle, "Minimize"] {
        let (rect, response) = ui.allocate_exact_size(vec2(34., 30.), Sense::click());
        let close = action == "Close";
        let mut color = INK;
        if response.hovered() {
            let fill = if close {
                color = Color32::WHITE;
                Color32::from_rgb(187, 51, 47)
            } else {
                Color32::from_rgb(219, 238, 235)
            };
            ui.painter().rect_filled(rect, 4., fill);
        }
        let icon = Rect::from_center_size(rect.center(), vec2(11., 11.));
        let stroke = Stroke::new(1.4_f32, color);
        let painter = ui.painter();
        match action {
            "Close" => {
                painter.line_segment([icon.left_top(), icon.right_bottom()], stroke);
                painter.line_segment([icon.left_bottom(), icon.right_top()], stroke);
            }
            "Minimize" => {
                painter.line_segment([icon.left_bottom(), icon.right_bottom()], stroke);
            }
            _ => {
                if maximized {
                    painter.rect_stroke(
                        icon.translate(vec2(2., -2.)),
                        1.,
                        stroke,
                        StrokeKind::Inside,
                    );
                }
                painter.rect(
                    icon,
                    1.,
                    ui.visuals().panel_fill,
                    stroke,
                    StrokeKind::Inside,
                );
            }
        }
        if response.on_hover_text(action).clicked() {
            match action {
                "Close" => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                "Minimize" => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
                _ => toggle_size(ui.ctx()),
            }
        }
    }
    ui.separator();
}

/// Use the empty area between the editing and export controls as a drag handle.
pub(super) fn title(ui: &mut Ui, text: &str) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::click_and_drag());
    ui.painter().with_clip_rect(rect).text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(14.),
        MUTED,
    );
    if response.double_clicked() {
        toggle_size(ui.ctx());
    } else if response.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

/// Keep resize targets inside the outer margin, clear of the drawing.
fn edge(bounds: Rect, pos: Pos2) -> Option<(ResizeDirection, CursorIcon)> {
    use ResizeDirection::*;
    let left = pos.x < bounds.left() + 6.;
    let right = pos.x > bounds.right() - 6.;
    let top = pos.y < bounds.top() + 6.;
    let bottom = pos.y > bounds.bottom() - 6.;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some((NorthWest, CursorIcon::ResizeNwSe)),
        (true, _, _, true) => Some((SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, true, _) => Some((NorthEast, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => Some((SouthEast, CursorIcon::ResizeNwSe)),
        (true, _, _, _) => Some((West, CursorIcon::ResizeHorizontal)),
        (_, true, _, _) => Some((East, CursorIcon::ResizeHorizontal)),
        (_, _, true, _) => Some((North, CursorIcon::ResizeVertical)),
        (_, _, _, true) => Some((South, CursorIcon::ResizeVertical)),
        _ => None,
    }
}

/// Hand resizing to the compositor on the initial pointer press.
pub(super) fn resize(ctx: &Context) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let (pos, pressed) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed()));
    if let Some((direction, cursor)) = pos.and_then(|p| edge(ctx.viewport_rect(), p)) {
        ctx.set_cursor_icon(cursor);
        if pressed {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}
