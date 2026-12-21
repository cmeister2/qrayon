//! Turn a local picture into editable paint, with a preview before applying any change.

#[cfg(test)]
mod drag_test;
#[cfg(test)]
mod format_tests;

mod resize;
use crate::{ACCENT, primary};
use eframe::egui::{self, Color32, Rect, Stroke, StrokeKind, Ui, Vec2, vec2};
use image::{DynamicImage, GrayAlphaImage, ImageDecoder, ImageReader, Limits};
use qrayon::{Cell, Draft, Priority};
use resize::Corner;
use std::path::Path;

/// Import settings and source data live only for the duration of the dialog.
pub(super) struct Picture {
    /// The unmodified drawing, including explicit white requests.
    original: Draft,
    /// Luminance multiplied by alpha so transparent pixels do not darken neighboring samples.
    source: DynamicImage,
    /// The source sampled at one pixel per requested QR square.
    sample: GrayAlphaImage,
    /// Column of the left edge in drawing coordinates.
    x: usize,
    /// Row of the top edge in drawing coordinates.
    y: usize,
    /// Keep the source aspect ratio while changing the size.
    keep_ratio: bool,
    /// A pressed corner resizes the picture. Its interior moves it.
    corner: Option<Corner>,
    /// Offset between the pointer and the grabbed corner or top left, in screen points.
    grab_offset: egui::Vec2,
    /// First luminance value interpreted as white.
    threshold: u8,
    /// Swap the two paint colors after thresholding.
    invert: bool,
    /// Leave the original drawing intact wherever the result is white.
    skip_white: bool,
    /// Applied only to the new paint.
    priority: Priority,
    /// The user applied the preview or dismissed the dialog.
    pub(super) closed: bool,
}

/// File extension used by the SVG renderer and its initial grid fit.
fn is_svg(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("svg"))
}

/// Rasterize shapes at eight samples per square on each axis. Do not follow file references.
fn svg(path: &Path, grid: u32) -> Result<GrayAlphaImage, String> {
    use resvg::{tiny_skia, usvg};
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|_, _, _| None),
        },
        ..Default::default()
    };
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let tree = usvg::Tree::from_data(&bytes, &options).map_err(|e| e.to_string())?;
    if tree.root().children().is_empty() {
        return Err("No SVG shapes to paint. Convert text to paths or import a PNG.".into());
    }
    let size = tree.size();
    let scale = (grid * 8) as f32 / size.width().max(size.height());
    let width = (size.width() * scale).round().max(1.) as u32;
    let height = (size.height() * scale).round().max(1.) as u32;
    let mut map =
        tiny_skia::Pixmap::new(width, height).ok_or("Cannot render the SVG at this size.")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut map.as_mut(),
    );
    // The renderer already multiplies RGB values by alpha.
    let rgba = image::RgbaImage::from_raw(width, height, map.take())
        .ok_or("Cannot read the SVG pixels.")?;
    Ok(DynamicImage::ImageRgba8(rgba).into_luma_alpha8())
}

/// Decode one frame with explicit limits before allocating its full raster.
fn read(path: &Path, grid: u32) -> Result<GrayAlphaImage, String> {
    let info = path.metadata().map_err(|e| e.to_string())?;
    if !info.is_file() || info.len() > 32 * 1024 * 1024 {
        return Err("Choose an image file of 32 MiB or less.".into());
    }
    if is_svg(path) {
        return svg(path, grid);
    }
    let mut reader = ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    if w == 0
        || h == 0
        || u64::from(w) * u64::from(h) > 16_777_216
        || decoder.total_bytes() > 64 * 1024 * 1024
    {
        return Err("Choose a smaller image, up to 16 megapixels at 8 bits per channel.".into());
    }
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    let mut gray = image.into_luma_alpha8();
    for pixel in gray.pixels_mut() {
        let [luma, alpha] = pixel.0;
        pixel.0[0] = ((u16::from(luma) * u16::from(alpha) + 127) / 255) as u8;
    }
    Ok(gray)
}

impl Picture {
    /// Decode and center the picture without changing the active document.
    ///
    /// # Errors
    /// Returns an error if the file is unreadable, too large or an unsupported image.
    pub(super) fn new(path: &Path, draft: &Draft, priority: Priority) -> Result<Self, String> {
        let gray = read(path, draft.size() as u32)?;
        let mut source = DynamicImage::ImageLumaA8(gray);
        let longest = source.width().max(source.height());
        // Preserve grid-aligned SVG shapes and small pixel art. Leave room around photos.
        let side = if is_svg(path) {
            draft.size() as u32
        } else if longest <= draft.size() as u32 {
            longest
        } else {
            (draft.size() * 2 / 3) as u32
        };
        if longest > 512 {
            source = source.thumbnail(512, 512);
        }
        let mut picture = Self {
            original: draft.clone(),
            source,
            sample: GrayAlphaImage::new(0, 0),
            x: 0,
            y: 0,
            keep_ratio: true,
            corner: None,
            grab_offset: egui::Vec2::ZERO,
            threshold: 128,
            invert: false,
            skip_white: false,
            priority,
            closed: false,
        };
        picture.resize(side);
        picture.center();
        Ok(picture)
    }

    /// Place the sample in the middle of the grid.
    fn center(&mut self) {
        self.x = (self.original.size() - self.sample.width() as usize) / 2;
        self.y = (self.original.size() - self.sample.height() as usize) / 2;
    }

    /// Snap the dragged picture to whole squares and keep it entirely within the grid.
    fn drag_to(&mut self, pointer_in_grid: egui::Vec2, pitch: f32) {
        let top_left = (pointer_in_grid - self.grab_offset) / pitch;
        if let Some(corner) = self.corner {
            self.resize_corner(corner, top_left);
            return;
        }
        let n = self.original.size();
        self.x = (top_left.x.round() as usize).min(n - self.sample.width() as usize);
        self.y = (top_left.y.round() as usize).min(n - self.sample.height() as usize);
    }

    /// Start from the untouched drawing on each preview, so moving never leaves a trail.
    fn painted(&self) -> Draft {
        let mut draft = self.original.clone();
        let n = draft.size();
        for (x, y, pixel) in self.sample.enumerate_pixels() {
            let [luma, alpha] = pixel.0;
            if alpha < 128 {
                continue;
            }
            let dark = (u16::from(luma) * 255 < u16::from(self.threshold) * u16::from(alpha))
                ^ self.invert;
            if dark || !self.skip_white {
                let i = (self.y + y as usize) * n + self.x + x as usize;
                draft.cells[i] = Cell::Paint {
                    dark,
                    priority: self.priority,
                };
            }
        }
        draft
    }

    /// Keep all positions within the chosen grid at every scale.
    fn controls(&mut self, ui: &mut Ui) {
        ui.set_width(290.);
        ui.spacing_mut().slider_width = 145.;
        let n = self.original.size();
        ui.spacing_mut().item_spacing.y = 5.;
        self.size_controls(ui);
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("Position");
            if ui.button("Center").clicked() {
                self.center();
            }
        });
        let (w, h) = self.sample.dimensions();
        ui.add(egui::Slider::new(&mut self.x, 0..=n - w as usize).text("Column"));
        ui.add(egui::Slider::new(&mut self.y, 0..=n - h as usize).text("Row"));
        ui.separator();
        ui.add(egui::Slider::new(&mut self.threshold, 1..=255).text("Threshold"));
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.invert, "Invert");
            ui.checkbox(&mut self.skip_white, "Ignore white")
                .on_hover_text("Keep existing paint and leave empty squares free wherever the picture is white.");
        });
        ui.label("Paint priority");
        ui.horizontal(|ui| {
            for (value, label) in [
                (Priority::Required, "Required"),
                (Priority::High, "High"),
                (Priority::Preferred, "Preferred"),
            ] {
                ui.selectable_value(&mut self.priority, value, label);
            }
        });
        ui.small("Transparent areas keep the existing drawing. Gray squares are free.");
    }

    /// Return the exact preview only when the user requests it.
    pub(super) fn show(&mut self, ctx: &egui::Context) -> Option<Draft> {
        let mut accepted = None;
        let popup = egui::Modal::new("import_picture".into()).show(ctx, |ui| {
            ui.heading("Import picture");
            ui.add_space(5.);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| self.controls(ui));
                ui.vertical(|ui| {
                    ui.label("Drag a corner to resize. Drag inside to move.");
                    let draft = egui::Frame::new()
                        .inner_margin(8)
                        .show(ui, |ui| preview(ui, self))
                        .inner;
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            self.closed = true;
                        }
                        if primary(ui, "Apply picture").clicked() {
                            accepted = Some(draft);
                            self.closed = true;
                        }
                    });
                });
            });
        });
        self.closed |= popup.should_close();
        accepted
    }
}

/// Handle placement before drawing and return the exact painting shown.
fn preview(ui: &mut Ui, picture: &mut Picture) -> Draft {
    let n = picture.original.size();
    let pitch = (340. / n as f32).floor();
    let (rect, _) =
        ui.allocate_exact_size(egui::Vec2::splat(pitch * n as f32), egui::Sense::hover());
    let position = |x: usize, y: usize| rect.min + vec2(x as f32, y as f32) * pitch;
    let picture_rect = |picture: &Picture| {
        let (w, h) = picture.sample.dimensions();
        Rect::from_min_size(
            position(picture.x, picture.y),
            vec2(w as f32, h as f32) * pitch,
        )
    };
    let bounds = picture_rect(picture);
    let drag = ui.interact(
        bounds.expand(7.),
        ui.id().with("picture"),
        egui::Sense::drag(),
    );
    if drag.drag_started()
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        picture.corner = Corner::hit(bounds, origin);
        picture.grab_offset = origin - picture.corner.map_or(bounds.min, |c| c.point(bounds));
    }
    let hovered = if drag.dragged() {
        picture.corner
    } else {
        drag.hover_pos().and_then(|pos| Corner::hit(bounds, pos))
    };
    if drag.dragged() || drag.hovered() {
        let cursor = if drag.dragged() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        };
        ui.ctx()
            .set_cursor_icon(hovered.map_or(cursor, Corner::cursor));
    }
    // Several pointer events can arrive in one frame. Do not use post-release motion.
    let pointer = if drag.drag_stopped() {
        ui.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pressed: false,
                    pos,
                    ..
                } => Some(*pos),
                _ => None,
            })
        })
    } else if drag.dragged() {
        drag.interact_pointer_pos()
    } else {
        None
    };
    if let Some(pointer) = pointer {
        picture.drag_to(pointer - rect.min, pitch);
    }
    let draft = picture.painted();
    let painter = ui.painter();
    painter.rect_filled(rect, 0, Color32::from_gray(190));
    for (i, cell) in draft.cells.iter().enumerate() {
        let color = match cell {
            Cell::Free => Color32::from_gray(223),
            Cell::Paint { dark: true, .. } => Color32::BLACK,
            Cell::Paint { dark: false, .. } => Color32::WHITE,
        };
        let square = Rect::from_min_size(position(i % n, i / n), egui::Vec2::splat(pitch));
        painter.rect_filled(square.shrink(0.35), 0, color);
    }
    let bounds = picture_rect(picture);
    painter.rect_stroke(bounds, 0, Stroke::new(2_f32, ACCENT), StrokeKind::Inside);
    for corner in Corner::ALL {
        let center = corner.point(bounds);
        let side = if hovered == Some(corner) { 12. } else { 9. };
        painter.rect(
            Rect::from_center_size(center, Vec2::splat(side)),
            2,
            Color32::WHITE,
            Stroke::new(2_f32, ACCENT),
            StrokeKind::Inside,
        );
    }
    draft
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    /// Use real transparent PNG pixels and a pre-existing required square.
    pub(super) fn example() -> Picture {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.png");
        let mut pixels = RgbaImage::new(3, 1);
        pixels.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        pixels.put_pixel(1, 0, Rgba([255, 255, 255, 255]));
        pixels.put_pixel(2, 0, Rgba([0, 0, 0, 255]));
        pixels.save(&path).unwrap();
        let mut draft = Draft::default();
        draft.cells[20 * 41 + 19] = Cell::Paint {
            dark: true,
            priority: Priority::Required,
        };
        Picture::new(&path, &draft, Priority::Preferred).unwrap()
    }

    /// Opaque white paints, while transparent pixels and ignored white preserve existing requests.
    #[test]
    fn transparent_and_white_are_distinct() {
        let mut picture = example();
        let result = picture.painted();
        let start = 20 * 41 + 19;
        assert_eq!(result.cells[start], picture.original.cells[start]);
        assert_eq!(
            result.cells[start + 1],
            Cell::Paint {
                dark: false,
                priority: Priority::Preferred
            }
        );
        assert_eq!(
            result.cells[start + 2],
            Cell::Paint {
                dark: true,
                priority: Priority::Preferred
            }
        );
        picture.skip_white = true;
        assert_eq!(picture.painted().cells[start + 1], Cell::Free);
        picture.invert = true;
        assert_eq!(
            picture.painted().cells[start + 1],
            Cell::Paint {
                dark: true,
                priority: Priority::Preferred
            }
        );
        assert_eq!(picture.painted().cells[start + 2], Cell::Free);
    }

    /// Dragging preserves the grab point, snaps to squares and stops at every edge.
    #[test]
    fn drag_placement() {
        let mut picture = example();
        picture.grab_offset = vec2(19., 4.);
        picture.drag_to(vec2(19. + 8. * 3.7, 4. + 8. * 2.1), 8.);
        assert_eq!((picture.x, picture.y), (4, 2));
        picture.drag_to(vec2(-10., -10.), 8.);
        assert_eq!((picture.x, picture.y), (0, 0));
        picture.drag_to(vec2(500., 500.), 8.);
        assert_eq!((picture.x, picture.y), (38, 40));
        assert_eq!(
            picture.painted().cells[41 * 41 - 1],
            Cell::Paint {
                dark: true,
                priority: Priority::Preferred,
            }
        );
    }

    /// A one-square step on the size slider must not accumulate rounding errors.
    #[test]
    fn resize_preserves_placement() {
        let mut picture = example();
        picture.x = 16;
        picture.y = 21;
        for side in (3..=32).chain((3..32).rev()) {
            picture.resize(side);
        }
        assert_eq!((picture.x, picture.y), (16, 21));
        picture.resize(41);
        assert_eq!(picture.x, 0);
        picture.center();
        assert_eq!(picture.y, 13);
    }

    /// A move changes only the new area and a resize retains the image proportions.
    #[test]
    fn position_and_priority() {
        let mut picture = example();
        assert_eq!((picture.x, picture.y), (19, 20));
        picture.resize(9);
        assert_eq!(picture.sample.dimensions(), (9, 3));
        picture.x = 1;
        picture.y = 2;
        picture.priority = Priority::High;
        let result = picture.painted();
        assert_eq!(result.cells[2 * 41 + 1], Cell::Free);
        assert_eq!(
            result.cells[2 * 41 + 4],
            Cell::Paint {
                dark: false,
                priority: Priority::High
            }
        );
        assert_eq!(
            result.cells[2 * 41 + 9],
            Cell::Paint {
                dark: true,
                priority: Priority::High
            }
        );
        assert_eq!(result.cells[20 * 41 + 20], Cell::Free);
        assert_eq!(picture.original.cells[2 * 41 + 4], Cell::Free);
    }
}
