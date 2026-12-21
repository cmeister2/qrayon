//! Size controls and the four handles on the picture preview.
use super::Picture;
use eframe::egui::{self, CursorIcon, Pos2, Rect, Ui, Vec2, vec2};
use image::imageops::FilterType;

/// A corner of the picture, in screen coordinates.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Corner {
    /// The right edge moves and the left stays fixed.
    right: bool,
    /// The bottom edge moves and the top stays fixed.
    bottom: bool,
}

impl Corner {
    /// The four visible resize handles.
    pub const ALL: [Self; 4] = [
        Self {
            right: false,
            bottom: false,
        },
        Self {
            right: true,
            bottom: false,
        },
        Self {
            right: true,
            bottom: true,
        },
        Self {
            right: false,
            bottom: true,
        },
    ];

    /// Point at which the two moving edges meet.
    pub fn point(self, bounds: Rect) -> Pos2 {
        egui::pos2(
            if self.right {
                bounds.max.x
            } else {
                bounds.min.x
            },
            if self.bottom {
                bounds.max.y
            } else {
                bounds.min.y
            },
        )
    }

    /// Leave the middle available for placement even when the picture is tiny.
    pub fn hit(bounds: Rect, point: Pos2) -> Option<Self> {
        let middle =
            Rect::from_center_size(bounds.center(), bounds.size().min(Vec2::splat(14.)) * 0.6);
        if middle.contains(point) {
            return None;
        }
        Self::ALL
            .into_iter()
            .min_by(|a, b| {
                a.point(bounds)
                    .distance_sq(point)
                    .total_cmp(&b.point(bounds).distance_sq(point))
            })
            .filter(|c| (c.point(bounds) - point).abs().max_elem() <= 7.)
    }

    /// Cursor orientation follows the diagonal through the chosen corner.
    pub fn cursor(self) -> CursorIcon {
        if self.right == self.bottom {
            CursorIcon::ResizeNwSe
        } else {
            CursorIcon::ResizeNeSw
        }
    }
}

impl Picture {
    /// Fit the original proportions into a box of whole grid squares.
    fn fit(&self, width: u32, height: u32) -> (u32, u32) {
        let w = self.source.width() as f32;
        let h = self.source.height() as f32;
        let scale = (width as f32 / w).min(height as f32 / h);
        (
            ((w * scale).round() as u32).clamp(1, width),
            ((h * scale).round() as u32).clamp(1, height),
        )
    }

    /// Resize to a given long side with the original proportions.
    pub(super) fn resize(&mut self, side: u32) {
        self.set_dimensions(self.fit(side, side));
    }

    /// Always sample the source so repeated changes never blur the previous preview.
    fn set_dimensions(&mut self, size: (u32, u32)) {
        let (old_w, old_h) = self.sample.dimensions();
        if (old_w, old_h) == size {
            return;
        }
        let (w, h) = size;
        self.sample = if w >= self.source.width() && h >= self.source.height() {
            self.source.resize_exact(w, h, FilterType::Nearest)
        } else if self.source.width().is_multiple_of(w) && self.source.height().is_multiple_of(h) {
            // Keep adjacent squares separate in grid-aligned artwork.
            self.source.thumbnail_exact(w, h)
        } else {
            self.source.resize_exact(w, h, FilterType::Triangle)
        }
        .into_luma_alpha8();
        // Preserve the offset from the grid center when the user changes a slider.
        let resized = |pos: usize, old: u32, new: u32| {
            let old_range = self.original.size() - old as usize;
            let new_range = self.original.size() - new as usize;
            (pos + new_range / 2)
                .saturating_sub(old_range / 2)
                .min(new_range)
        };
        self.x = resized(self.x, old_w, w);
        self.y = resized(self.y, old_h, h);
    }

    /// Drag one corner while the opposite corner remains anchored to the same grid point.
    pub(super) fn resize_corner(&mut self, corner: Corner, point: Vec2) {
        let n = self.original.size() as u32;
        let axis = |pos: usize, size: u32, end: bool, pointer: f32| {
            let fixed = if end { pos as u32 } else { pos as u32 + size };
            let limit = if end { n - fixed } else { fixed };
            let distance = if end {
                pointer - fixed as f32
            } else {
                fixed as f32 - pointer
            };
            (fixed, limit, distance)
        };
        let (x, max_w, w) = axis(self.x, self.sample.width(), corner.right, point.x);
        let (y, max_h, h) = axis(self.y, self.sample.height(), corner.bottom, point.y);
        let size = if self.keep_ratio {
            // Project the pointer onto the source diagonal so either axis can resize it.
            let diagonal = vec2(self.source.width() as f32, self.source.height() as f32);
            let scale = (vec2(w, h).dot(diagonal) / diagonal.length_sq())
                .min(max_w as f32 / diagonal.x)
                .min(max_h as f32 / diagonal.y);
            let scaled = diagonal * scale;
            (
                (scaled.x.round() as u32).clamp(1, max_w),
                (scaled.y.round() as u32).clamp(1, max_h),
            )
        } else {
            (
                (w.round() as u32).clamp(1, max_w),
                (h.round() as u32).clamp(1, max_h),
            )
        };
        self.set_dimensions(size);
        self.x = if corner.right { x } else { x - size.0 } as usize;
        self.y = if corner.bottom { y } else { y - size.1 } as usize;
    }

    /// Adjust either side numerically. Locked proportions use the original image ratio.
    pub(super) fn size_controls(&mut self, ui: &mut Ui) {
        let n = self.original.size() as u32;
        let (mut width, mut height) = self.sample.dimensions();
        ui.horizontal(|ui| {
            ui.strong("Resize");
            ui.label(format!("{width} × {height} squares"));
        });
        let (max_width, max_height) = if self.keep_ratio {
            self.fit(n, n)
        } else {
            (n, n)
        };
        if ui
            .add(egui::Slider::new(&mut width, 1..=max_width).text("Width"))
            .changed()
        {
            self.set_dimensions(if self.keep_ratio {
                self.fit(width, n)
            } else {
                (width, height)
            });
            height = self.sample.height();
        }
        if ui
            .add(egui::Slider::new(&mut height, 1..=max_height).text("Height"))
            .changed()
        {
            self.set_dimensions(if self.keep_ratio {
                self.fit(n, height)
            } else {
                (width, height)
            });
        }
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut self.keep_ratio, "Keep proportions")
                .changed()
                && self.keep_ratio
            {
                self.resize(self.sample.width().max(self.sample.height()));
            }
            if ui.button("Fit grid").clicked() {
                self.resize(n);
                self.center();
            }
        });
    }
}
