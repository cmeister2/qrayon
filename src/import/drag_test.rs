//! Exercise import placement through the live preview without a desktop window.

use super::{Picture, preview, tests::example};
use eframe::egui::{self, Event, RawInput, pos2, vec2};

/// Simulate a pointer gesture with a fast move away just after release.
fn drag(picture: &mut Picture, start: egui::Pos2, drop: egui::Pos2) {
    let ctx = egui::Context::default();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    for events in [
        vec![Event::PointerMoved(start)],
        vec![button(start, true)],
        vec![
            Event::PointerMoved(drop),
            button(drop, false),
            Event::PointerMoved(pos2(8., 300.)),
        ],
    ] {
        let input = RawInput {
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| preview(ui, picture));
        });
    }
}

/// The 41-square grid has an eight-point pitch. Grab the middle of the tiny picture.
#[test]
fn drag_ends_at_release() {
    let mut picture = example();
    let start = pos2(164., 164.);
    drag(&mut picture, start, start + vec2(3., -4.) * 8.);
    assert_eq!((picture.x, picture.y), (19 + 3, 20 - 4));
    assert_eq!(picture.sample.dimensions(), (3, 1));
}

/// All four corners preserve the opposite edge and the original 3:1 aspect ratio.
#[test]
fn drag_corners_proportionally() {
    for right in [false, true] {
        for bottom in [false, true] {
            let mut picture = example();
            picture.resize(9);
            let x = if right { 25. } else { 16. };
            let y = if bottom { 22. } else { 19. };
            let start = pos2(x * 8., y * 8.);
            let delta = vec2(if right { 6. } else { -6. }, if bottom { 2. } else { -2. });
            drag(&mut picture, start, start + delta * 8.);
            assert_eq!(picture.sample.dimensions(), (15, 5));
            assert_eq!(picture.x, if right { 16 } else { 10 });
            assert_eq!(picture.y, if bottom { 19 } else { 17 });
        }
    }
}

/// With the lock off, width and height change independently and still fit the grid.
#[test]
fn unlocked_corner_stops_at_the_grid_edges() {
    let mut picture = example();
    picture.keep_ratio = false;
    let start = pos2(22. * 8., 21. * 8.);
    drag(&mut picture, start, pos2(26. * 8., 50. * 8.));
    assert_eq!((picture.x, picture.y), (19, 20));
    assert_eq!(picture.sample.dimensions(), (7, 21));
    assert_eq!(
        picture.painted().cells[40 * 41 + 25],
        picture.painted().cells[20 * 41 + 25]
    );
    drag(&mut picture, pos2(26. * 8., 41. * 8.), pos2(10., 10.));
    assert_eq!(picture.sample.dimensions(), (1, 1));
    assert_eq!((picture.x, picture.y), (19, 20));
}
