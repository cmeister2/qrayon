//! Headless pointer gestures through the same egui canvas used by the editor.
use super::*;
use crate::canvas::{Overlay, PaintMode, Tool};
use egui::{Event, PointerButton, RawInput, Rect, Vec2, pos2};
use qrayon::Priority;

/// Run one headless editor frame at ten points per unzoomed module.
fn frame(ctx: &Context, app: &mut App, events: Vec<Event>) {
    let side = app.draft.size() as f32 * 10.;
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(side))),
        events,
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                if let Some(old) = app.canvas.show(ui, &mut app.draft, Overlay::Guide(&[])) {
                    app.remember(old);
                }
            });
    });
}

/// Press or release a mouse button at the given screen position.
fn button(button: PointerButton, pos: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        pressed,
        button,
        modifiers: Modifiers::NONE,
    }
}

/// Drag from (14, 14) to (17, 18), taking a detour well outside the final shape.
fn replay_drag(ctx: &Context, app: &mut App, mouse: PointerButton) {
    let center = |x: u8, y: u8| pos2(f32::from(x) * 10. + 5., f32::from(y) * 10. + 5.);
    let start = center(14, 14);
    for events in [
        vec![], // Establish the canvas layer for hit testing.
        vec![Event::PointerMoved(start), button(mouse, start, true)],
        vec![Event::PointerMoved(center(24, 14))],
        vec![Event::PointerMoved(center(24, 22))],
        vec![
            button(mouse, center(17, 18), false),
            Event::PointerMoved(center(28, 28)),
        ],
    ] {
        frame(ctx, app, events);
    }
    assert!(!app.canvas.active());
}

/// An edit should create one undo entry and ignore motion after release.
fn drag(ctx: &Context, app: &mut App, mouse: PointerButton) {
    let before = app.draft.clone();
    let edits = app.undo.len();
    replay_drag(ctx, app, mouse);
    assert_eq!(&app.undo[edits..], &[before]);
    assert_eq!(cell(app, 28, 28), Cell::Free);
}

/// Read a module in painting coordinates.
fn cell(app: &App, x: usize, y: usize) -> Cell {
    app.draft.cells[y * app.draft.size() + x]
}

/// A right drag paints the background. Undo restores the entire erased stroke.
#[test]
fn erase_undo_and_redo_cover_the_whole_stroke() {
    let ctx = Context::default();
    let mut app = App::new(&ctx, false);
    app.canvas.tool = Tool::Brush;
    app.canvas.width = 3;
    app.canvas.foreground = true;
    app.canvas.priority = Priority::Required;
    drag(&ctx, &mut app, PointerButton::Secondary);
    for (x, y) in [(14, 14), (19, 13), (19, 15), (24, 19), (17, 18)] {
        assert_eq!(
            cell(&app, x, y),
            Cell::Paint {
                dark: false,
                priority: Priority::Required
            }
        );
    }
    let painted = app.draft.clone();
    app.canvas.mode = PaintMode::Erase;
    drag(&ctx, &mut app, PointerButton::Primary);
    assert_eq!(app.draft, app.saved);
    app.history(true);
    assert_eq!(app.draft, painted);
    app.history(false);
    assert_eq!(app.draft, app.saved);
}

/// Changing priority leaves both colors and all untouched cells intact.
#[test]
fn priority_brush_changes_only_existing_paint_in_its_path() {
    let ctx = Context::default();
    let mut app = App::new(&ctx, false);
    app.canvas.tool = Tool::Brush;
    app.canvas.width = 1;
    app.canvas.mode = PaintMode::Priority;
    app.canvas.priority = Priority::High;
    let n = app.draft.size();
    let paint = |dark, priority| Cell::Paint { dark, priority };
    app.draft.cells[14 * n + 14] = paint(true, Priority::Preferred);
    app.draft.cells[14 * n + 20] = paint(false, Priority::Required);
    app.draft.cells[13 * n + 20] = paint(false, Priority::Preferred);
    let before = app.draft.clone();
    let mut expected = before.clone();
    expected.cells[14 * n + 14] = paint(true, Priority::High);
    expected.cells[14 * n + 20] = paint(false, Priority::High);

    drag(&ctx, &mut app, PointerButton::Primary);
    assert_eq!(app.draft, expected);
    app.history(true);
    assert_eq!(app.draft, before);
    app.history(false);
    assert_eq!(app.draft, expected);
}

/// A priority stroke over free cells leaves both the drawing and history alone.
#[test]
fn priority_brush_and_fill_skip_undo_when_they_miss_all_paint() {
    let ctx = Context::default();
    let mut app = App::new(&ctx, false);
    app.canvas.mode = PaintMode::Priority;
    app.canvas.priority = Priority::Required;
    app.draft.cells[0] = Cell::Paint {
        dark: true,
        priority: Priority::Preferred,
    };
    let before = app.draft.clone();
    for tool in [Tool::Brush, Tool::Fill] {
        app.canvas.select_tool(tool);
        replay_drag(&ctx, &mut app, PointerButton::Primary);
        assert_eq!(app.draft, before);
        assert!(app.undo.is_empty());
    }
}

/// One click fills connected white paint across priorities, excluding diagonal neighbors.
#[test]
fn fill_click_is_one_undoable_edit() {
    let ctx = Context::default();
    let mut app = App::new(&ctx, false);
    app.canvas.select_tool(Tool::Fill);
    app.canvas.set_color(true);
    app.canvas.priority = Priority::High;
    let n = app.draft.size();
    let seed = 14 * n + 14;
    let white = |priority| Cell::Paint {
        dark: false,
        priority,
    };
    app.draft.cells[seed] = white(Priority::Preferred);
    app.draft.cells[seed + 1] = white(Priority::Required);
    app.draft.cells[seed + n + 2] = white(Priority::Required);
    let before = app.draft.clone();
    let mut expected = before.clone();
    expected.cells[seed..=seed + 1].fill(Cell::Paint {
        dark: true,
        priority: Priority::High,
    });

    let pos = pos2(145., 145.);
    frame(&ctx, &mut app, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            &ctx,
            &mut app,
            vec![button(PointerButton::Primary, pos, pressed)],
        );
    }
    assert_eq!(app.draft, expected);
    assert_eq!(app.undo.len(), 1);
    app.history(true);
    assert_eq!(app.draft, before);
    app.history(false);
    assert_eq!(app.draft, expected);
}

/// A right drag fills only the initial region, even when motion and release
/// each land in a different region beyond a painted border.
#[test]
fn fill_uses_background_once_per_right_drag() {
    let ctx = Context::default();
    let mut app = App::new(&ctx, false);
    app.canvas.select_tool(Tool::Fill);
    app.canvas.set_color(true);
    app.canvas.priority = Priority::Required;
    let n = app.draft.size();
    for row in app.draft.cells.chunks_mut(n) {
        row[16] = Cell::Paint {
            dark: true,
            priority: Priority::High,
        };
        row[21] = row[16];
    }
    let mut expected = app.draft.clone();
    for row in expected.cells.chunks_mut(n) {
        row[..16].fill(Cell::Paint {
            dark: false,
            priority: Priority::Required,
        });
    }
    drag(&ctx, &mut app, PointerButton::Secondary);
    assert_eq!(app.draft, expected);
}

/// Move starts on a free cell and clamps the whole drawing at the right and bottom edges.
#[test]
fn move_preserves_every_request_and_undo_restores_original_positions() {
    let ctx = Context::default();
    let mut app = App::new(&ctx, false);
    app.canvas.select_tool(Tool::Move);
    let n = app.draft.size();
    let black = Cell::Paint {
        dark: true,
        priority: Priority::Required,
    };
    let white = Cell::Paint {
        dark: false,
        priority: Priority::Preferred,
    };
    // The pointer moves (+3, +4). Each color can limit a different axis.
    for (x, y, dx, dy) in [(20, 19, 3, 4), (n - 2, n - 3, 1, 2)] {
        app.draft = app.saved.clone();
        app.draft.cells[13 * n + x] = black;
        app.draft.cells[y * n + 15] = white;
        let before = app.draft.clone();
        let mut expected = app.saved.clone();
        expected.cells[(13 + dy) * n + x + dx] = black;
        expected.cells[(y + dy) * n + 15 + dx] = white;

        drag(&ctx, &mut app, PointerButton::Primary);
        assert_eq!(app.draft, expected);
        app.history(true);
        assert_eq!(app.draft, before);
    }
}

/// Panning moves the zoomed canvas without painting or recording an edit.
#[test]
fn middle_and_space_primary_pan_without_painting() {
    let space = |pressed| Event::Key {
        key: Key::Space,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    for mouse in [PointerButton::Middle, PointerButton::Primary] {
        let ctx = Context::default();
        let mut app = App::new(&ctx, false);
        app.canvas.zoom = 2.;
        let mid = app.draft.size() / 2;
        let start = Vec2::splat(app.draft.size() as f32 * 5.).to_pos2();
        let end = start + vec2(40., 0.);
        let mut hover = vec![Event::PointerMoved(start)];
        if mouse == PointerButton::Primary {
            hover.push(space(true));
        }
        frame(&ctx, &mut app, hover);
        frame(&ctx, &mut app, vec![button(mouse, start, true)]);
        frame(&ctx, &mut app, vec![Event::PointerMoved(end)]);
        frame(&ctx, &mut app, vec![button(mouse, end, false)]);
        assert_eq!(app.draft, app.saved);
        assert!(app.undo.is_empty());

        // The center module should now be two zoomed modules to the right.
        frame(&ctx, &mut app, vec![space(false)]);
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut app,
                vec![button(PointerButton::Primary, end, pressed)],
            );
        }
        assert_ne!(cell(&app, mid, mid), Cell::Free);
    }
}

/// Shapes retract transient outlines and use the release position for the final geometry.
#[test]
fn shape_previews_retract_on_release() {
    let ctx = Context::default();
    for tool in [Tool::Line, Tool::Rectangle, Tool::Circle] {
        let mut app = App::new(&ctx, false);
        app.canvas.tool = tool;
        app.canvas.width = 1;
        app.canvas.filled = matches!(tool, Tool::Circle);
        app.canvas.priority = Priority::Preferred;
        drag(&ctx, &mut app, PointerButton::Primary);
        let ink = Cell::Paint {
            dark: true,
            priority: Priority::Preferred,
        };
        assert_eq!(cell(&app, 14, 14), ink);
        assert_eq!(cell(&app, 17, 18), ink);
        assert_eq!(cell(&app, 24, 14), Cell::Free);
        assert_eq!(cell(&app, 24, 22), Cell::Free);
        match tool {
            Tool::Line => {
                assert_eq!(cell(&app, 15, 15), ink);
                assert_eq!(cell(&app, 17, 14), Cell::Free);
            }
            Tool::Rectangle => {
                assert_eq!(cell(&app, 17, 14), ink);
                assert_eq!(cell(&app, 15, 16), Cell::Free);
            }
            Tool::Circle => {
                assert_eq!(cell(&app, 9, 14), ink);
                assert_eq!(cell(&app, 8, 14), Cell::Free);
            }
            Tool::Brush | Tool::Move | Tool::Fill => unreachable!(),
        }
    }
}
