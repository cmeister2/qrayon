//! The per-block limit is separate from the QR error correction level.
use crate::{ACCENT, App, MUTED};
use eframe::egui::{self, Color32, RichText, Ui};
use qrayon::Candidate;

/// Amber draws attention to allowances above one quarter of the block capacity.
const WARNING: Color32 = Color32::from_rgb(167, 71, 16);

/// Show the worst block at a glance and the precise distribution on hover.
fn usage(ui: &mut Ui, candidate: &Candidate, capacity: usize) {
    let Some(art) = &candidate.artwork else {
        ui.colored_label(ACCENT, "No correction used");
        return;
    };
    let peak = candidate.score.peak;
    let left = capacity - peak;
    let color = if peak > capacity / 4 { WARNING } else { ACCENT };
    let squares = if art.changes == 1 {
        "square"
    } else {
        "squares"
    };
    let label = format!(
        "{} {squares} changed  ·  At least {left} left per block",
        art.changes
    );
    ui.colored_label(color, label).on_hover_ui(|ui| {
        ui.strong("Correction capacity in bytes");
        for (i, used) in art.used.iter().enumerate() {
            ui.label(format!(
                "Block {}   ·   {used} used   ·   {} left",
                i + 1,
                capacity - used
            ));
        }
        ui.small("This is a mathematical limit. Test the printed QR on its final material.");
    });
}

impl App {
    /// Show the requested limit and the actual cost of the selected result.
    pub(super) fn budget(&mut self, ui: &mut Ui) {
        let (_, capacity) = self.draft.correction_capacity();
        let mut bytes = self.draft.art_budget;
        ui.horizontal(|ui| {
            ui.label("Error correction for art").on_hover_text(
                "One byte can cover several painted squares. QR markers are always protected.",
            );
            ui.spacing_mut().slider_width = 178.;
            let slider = ui
                .add(egui::Slider::new(&mut bytes, 0..=capacity as u8).show_value(false))
                .on_hover_text(
                    "Start at zero. Try one byte if a few squares still miss. \
                     Reserve the rest for scanning errors.",
                );
            self.set_budget(bytes, slider.dragged());
            ui.label(RichText::new(format!("Limit  {bytes} / {capacity} bytes per block")).strong());
            ui.separator();
            if bytes == 0 {
                ui.colored_label(ACCENT, "Off · Full correction available");
            } else if let Some(candidate) = self.results.current() {
                usage(ui, candidate, capacity);
            } else {
                ui.colored_label(MUTED, "No QR selected");
            }
            if usize::from(bytes) > capacity / 4 {
                let message = if usize::from(bytes) == capacity {
                    "May leave no margin"
                } else {
                    "Over 25% allowed"
                };
                ui.colored_label(WARNING, message).on_hover_text(
                    "The limit applies to each block. Spending more leaves less room for real damage.",
                );
            }
        });
    }
}
