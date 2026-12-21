//! Desktop controls, drawing area and clean QR preview.
mod budget;
mod toolbox;
use crate::{ACCENT, App, Confirm, INK, MUTED, PAPER, canvas, dialog::Action, primary, window};
use eframe::egui::{
    self, Align, Button, Color32, ComboBox, Context, Frame, Layout, RichText, Ui, vec2,
};
use qrayon::{Cell, Ecc, Mode, Priority, codec};

/// Small section label.
fn label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).strong().size(12.).color(MUTED));
}

/// Short, human-readable suffix mode.
fn mode_name(mode: Option<Mode>) -> &'static str {
    match mode {
        None => "Auto",
        Some(Mode::Numeric) => "Digits",
        Some(Mode::Alpha) => "Uppercase",
        Some(Mode::Byte) => "Mixed case",
        Some(Mode::Split) => "Upper + digits",
    }
}

/// Labeled frame with breathing room around controls.
fn frame() -> Frame {
    Frame::new().fill(Color32::WHITE).inner_margin(16)
}

/// Draw the square mark at the left edge of the menu.
fn logo(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(29., 29.), egui::Sense::hover());
    ui.painter().rect_filled(r, 7, ACCENT);
    for (x, y) in [(6., 6.), (16., 6.), (6., 16.), (19., 19.)] {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(r.min + vec2(x, y), vec2(7., 7.)),
            1,
            Color32::WHITE,
        );
    }
    ui.label(RichText::new("QRayon").strong().size(21.));
}

impl App {
    /// Arrange the document controls around a canvas that grows with the window.
    pub(super) fn panels(&mut self, ctx: &Context) {
        egui::TopBottomPanel::top("header")
            .frame(frame().inner_margin(egui::Margin::symmetric(18, 12)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    logo(ui);
                    ui.add_space(10.);
                    if ui.button("New").clicked() {
                        self.request(ctx, Confirm::New);
                    }
                    if ui.button("Open").clicked() {
                        self.request(ctx, Confirm::Open);
                    }
                    if ui.button("Save").clicked() {
                        self.browse(Action::Save);
                    }
                    ui.separator();
                    if ui
                        .add_enabled(!self.undo.is_empty(), Button::new("Undo"))
                        .clicked()
                    {
                        self.history(true);
                    }
                    if ui
                        .add_enabled(!self.redo.is_empty(), Button::new("Redo"))
                        .clicked()
                    {
                        self.history(false);
                    }
                    let name = self
                        .path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .and_then(|s| s.to_str())
                        .unwrap_or("Untitled");
                    let title = format!(
                        "{}{}",
                        name.chars().take(20).collect::<String>(),
                        if self.changed() { " *" } else { "" }
                    );
                    if !self.integrated {
                        ui.label(RichText::new(&title).color(MUTED))
                            .on_hover_text(name);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.integrated {
                            window::buttons(ui);
                        }
                        ui.add_enabled_ui(self.results.current().is_some(), |ui| {
                            if primary(ui, "Export PNG").clicked() {
                                self.browse(Action::Png);
                            }
                            if ui.button("Export SVG").clicked() {
                                self.browse(Action::Svg);
                            }
                        });
                        if self.integrated {
                            window::title(ui, &title);
                        }
                    });
                });
            });
        egui::TopBottomPanel::top("settings")
            .frame(frame().inner_margin(egui::Margin::symmetric(18, 10)))
            .show(ctx, |ui| self.settings(ui));
        egui::TopBottomPanel::bottom("status")
            .frame(frame().inner_margin(egui::Margin::symmetric(18, 8)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.results.busy {
                        ui.spinner();
                    }
                    ui.label(&self.results.status).on_hover_text(
                        "A suffix choice is one mode and length. Improve can retry the same choice. Pin layout limits the search to one mask and rotation.",
                    );
                    if self.results.current().is_some() {
                        ui.separator();
                        ui.label(self.results.evidence());
                    }
                    if self.notice.is_some() {
                        ui.separator();
                        if ui.small_button("Dismiss").clicked() {
                            self.notice = None;
                        }
                        if let Some(msg) = &self.notice {
                            ui.add(egui::Label::new(msg).truncate()).on_hover_text(msg);
                        }
                    }
                });
            });
        egui::SidePanel::left("tools")
            .resizable(false)
            .exact_width(206.)
            .frame(frame())
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.tools(ui));
            });
        egui::SidePanel::right("preview")
            .resizable(false)
            .exact_width(342.)
            .frame(frame())
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.preview(ui));
            });
        egui::CentralPanel::default()
            .frame(frame().fill(Color32::from_rgb(225, 233, 239)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Your drawing").size(18.).strong());
                    let painted = self.draft.cells.iter().filter(|&&c| c != Cell::Free).count();
                    ui.label(
                        RichText::new(format!("{painted} painted"))
                            .color(MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Fit").clicked() {
                            self.canvas.zoom = 1.;
                        }
                        if ui.button("+").clicked() {
                            self.canvas.zoom = (self.canvas.zoom + 0.5).min(4.);
                        }
                        ui.monospace(format!("{:.0}%", self.canvas.zoom * 100.));
                        if ui.button("−").clicked() {
                            self.canvas.zoom = (self.canvas.zoom - 0.5).max(1.);
                        }
                    });
                });
                let height = (ui.available_height() - 32.).max(100.);
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), height),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.set_max_height(height);
                        let before = self.draft.cells.clone();
                        let overlay = match self.results.current() {
                            Some(qr) => canvas::Overlay::Verified(qr),
                            None => canvas::Overlay::Guide(self.results.guide_squares()),
                        };
                        let old = self.canvas.show(ui, &mut self.draft, overlay);
                        if let Some(snapshot) = old {
                            self.remember(snapshot);
                        }
                        if self.draft.cells != before {
                            self.refresh();
                        }
                    },
                );
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new(if self.draft.art_budget > 0 {
                                "Gray = free   ·   Blue = fixed   ·   Red = conflict   ·   Gold = uses correction"
                            } else {
                                "Gray = unpainted    ·    Blue = fixed in this layout    ·    Red = conflict"
                            })
                            .size(12.)
                            .color(MUTED),
                    )
                    .on_hover_text(
                        "Blue squares include QR markers and colors fixed by the URL prefix and suffix format. A different layout can change them.",
                    );
                });
            });
    }

    /// Record each change as a draft revision. Keep a preview of grid size changes.
    fn settings(&mut self, ui: &mut Ui) {
        let mut next = self.draft.clone();
        let mut version = next.version;
        ui.horizontal(|ui| {
            ui.label("Prefix");
            let w = (ui.available_width() - 570.).max(185.);
            ui.add(
                egui::TextEdit::singleline(&mut next.prefix)
                    .desired_width(w)
                    .char_limit(8192)
                    .hint_text("https://example.org/"),
            );
            ui.label("Grid");
            ComboBox::from_id_salt("version")
                .width(87.)
                .selected_text(format!("{} × {}", next.size(), next.size()))
                .show_ui(ui, |ui| {
                    for v in 1..=10 {
                        let n = 17 + 4 * v;
                        ui.selectable_value(&mut version, v, format!("{n} × {n}"));
                    }
                });
            ui.label("Error correction");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                for (level, help) in [
                    (Ecc::L, "Low"),
                    (Ecc::M, "Medium"),
                    (Ecc::Q, "Quartile"),
                    (Ecc::H, "High"),
                ] {
                    let selected = next.ecc == level;
                    let b = Button::new(RichText::new(format!("{level:?}")).color(if selected {
                        Color32::WHITE
                    } else {
                        INK
                    }))
                    .fill(if selected { ACCENT } else { PAPER });
                    if ui.add_sized([30., 30.], b).on_hover_text(help).clicked() {
                        next.ecc = level;
                    }
                }
            });
            ui.label("Suffix").on_hover_text("Auto tries all four encodings. Upper + digits uses uppercase QR text followed by decimal digits.");
            ComboBox::from_id_salt("suffix")
                .width(118.)
                .selected_text(mode_name(next.mode))
                .show_ui(ui, |ui| {
                    for m in [
                        None,
                        Some(Mode::Numeric),
                        Some(Mode::Alpha),
                        Some(Mode::Byte),
                        Some(Mode::Split),
                    ] {
                        ui.selectable_value(&mut next.mode, m, mode_name(m));
                    }
                });
        });
        if next
            .prefix
            .split_once("://")
            .is_some_and(|(_, s)| !s.is_empty() && !s.contains(['/', '?', '#']))
        {
            ui.horizontal(|ui| {
                ui.label("Append to");
                for (title, ch) in [("Path  /", '/'), ("Query  ?", '?'), ("Fragment  #", '#')] {
                    if ui.button(title).clicked() {
                        next.prefix.push(ch);
                    }
                }
            });
        }
        next.clamp_budget();
        self.edit(next);
        self.budget(ui);
        if version != self.draft.version {
            self.confirm = Some(Confirm::Resize(version));
        }
    }

    /// Display a clean QR and identify the exact URL and layout producing it.
    fn preview(&mut self, ui: &mut Ui) {
        let mut next = self.draft.clone();
        let inspecting = self.results.current().is_none();
        ui.horizontal(|ui| {
            let title = if inspecting {
                "Layout guide"
            } else {
                "Complete QR"
            };
            ui.label(RichText::new(title).size(18.).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (i, count) = if inspecting {
                    (self.results.guide_index, self.results.guides.len())
                } else {
                    (self.results.index(), self.results.items.len())
                };
                if count == 0 {
                    return;
                }
                let mut index = i;
                if ui.add_enabled(i + 1 < count, Button::new("Next")).clicked() {
                    index += 1;
                }
                ui.label(format!("{} / {count}", i + 1));
                if ui.add_enabled(i > 0, Button::new("Prev")).clicked() {
                    index = i.saturating_sub(1);
                }
                if inspecting {
                    self.results.guide_index = index;
                } else if index != i {
                    self.results.choose(index);
                }
            });
        });
        let side = ui
            .available_width()
            .min((ui.available_height() - 288.).clamp(215., 310.));
        if let Some(c) = self.results.current() {
            let s = &c.solution;
            ui.vertical_centered(|ui| canvas::preview(ui, side, c.display(), self.draft.size()));
            ui.horizontal(|ui| {
                if let Some(art) = &c.artwork {
                    ui.colored_label(Color32::from_rgb(164, 89, 5),RichText::new("Adjusted").strong())
                        .on_hover_text(format!("The base QR matches a fresh encoding. The picture changes {} squares in {} bytes. Export a PNG to test scanning.",art.changes,c.score.spent));
                } else {
                    ui.colored_label(ACCENT, RichText::new("Verified").strong())
                        .on_hover_text(
                            "A fresh QR encoding matches every square. Scanning is a separate test.",
                        );
                }
                ui.label(format!(
                    "Mask {}   ·   {}°",
                    s.layout.mask,
                    u16::from(s.layout.rotation) * 90
                ));
                if ui
                    .button(if next.layout.is_some() {
                        "Unpin"
                    } else {
                        "Pin layout"
                    })
                    .clicked()
                {
                    next.layout = if next.layout.is_some() {
                        None
                    } else {
                        Some(s.layout)
                    };
                }
            });
            let url = c.url(&self.draft);
            let mut keep = false;
            ui.horizontal(|ui| {
                if ui.button("Full URL").on_hover_text(&url).clicked() {
                    keep = true;
                    self.show_url = true;
                }
                if ui.button("Copy URL").clicked() {
                    keep = true;
                    ui.ctx().copy_text(url.clone());
                    self.notice = Some("Copied the complete URL.".into());
                }
            });
            ui.label(
                RichText::new(format!(
                    "{}   ·   {} suffix characters",
                    mode_name(Some(s.mode)),
                    s.suffix.len()
                ))
                .color(MUTED),
            );
            ui.separator();
            if self.draft.cells.iter().all(|&c| c == Cell::Free) {
                if s.suffix.is_empty() {
                    ui.label("This QR encodes your prefix alone.");
                } else {
                    ui.label("This QR encodes your prefix plus a generated suffix.");
                }
                ui.small(
                    "Paint on the left to guide the search. Blue squares are fixed in this layout.",
                );
            } else {
                label(ui, "MATCHED SQUARES");
                ui.horizontal(|ui| {
                    for (p, name, misses) in [
                        (Priority::Required, "Required", 0),
                        (Priority::High, "High", c.score.high),
                        (Priority::Preferred, "Preferred", c.score.preferred),
                    ] {
                        let count = self
                            .draft
                            .cells
                            .iter()
                            .filter(|&&v| matches!(v,Cell::Paint{priority,..} if priority==p))
                            .count();
                        ui.vertical(|ui| {
                            ui.set_width(88.);
                            ui.small(name);
                            ui.label(
                                RichText::new(format!("{} / {count}", count - misses))
                                    .strong()
                                    .size(16.)
                                    .color(if misses > 0 {
                                        Color32::from_rgb(184, 65, 29)
                                    } else {
                                        INK
                                    }),
                            );
                        });
                    }
                });
            }
            if keep {
                self.results.keep_current();
            }
        } else {
            let layout = self.results.guide_layout();
            ui.vertical_centered(|ui| {
                canvas::guide(ui, side, &self.draft, self.results.guide_squares());
            });
            ui.horizontal(|ui| {
                ui.strong(format!(
                    "Mask {}   ·   {}°",
                    layout.mask,
                    u16::from(layout.rotation) * 90
                ));
                if next.layout.is_some() && ui.button("Unpin layout").clicked() {
                    next.layout = None;
                }
            });
            if let Some(guide) = self.results.guides.get(self.results.guide_index) {
                ui.small(format!(
                    "{}   ·   {} suffix characters",
                    mode_name(Some(guide.mode)),
                    guide.length
                ));
                ui.separator();
                ui.colored_label(
                    Color32::from_rgb(184, 65, 29),
                    RichText::new("No verified match").strong(),
                );
                ui.label(&guide.conflict);
                if guide.blocked > 0 {
                    let noun = if guide.blocked == 1 {
                        "square conflicts"
                    } else {
                        "squares conflict"
                    };
                    ui.small(format!(
                        "{} Required {noun} with fixed colors here. The guide marks them in red.",
                        guide.blocked
                    ));
                }
                if self.results.guides.len() > 1 {
                    ui.small("Prev and Next show one example per mask and rotation.");
                }
            } else {
                ui.label(&self.results.status);
                ui.small("Showing fixed colors and Required paint only.");
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            let mut limit = next.limit.is_some();
            if ui.checkbox(&mut limit, "Limit suffix").changed() {
                next.limit = limit.then_some(32);
            }
            if let Some(max) = &mut next.limit {
                ui.add(egui::DragValue::new(max).range(0..=7089));
            }
            if self.results.busy {
                if ui.button("Stop").clicked() {
                    self.results.stop();
                }
            } else if primary(ui, "Improve").clicked() {
                self.results.follow_best();
                self.results.start(&self.draft, true, None);
            }
        });
        if !self
            .capacities
            .as_ref()
            .is_some_and(|(prefix, version, ecc, _)| {
                *prefix == next.prefix && *version == next.version && *ecc == next.ecc
            })
        {
            let caps = [Mode::Numeric, Mode::Alpha, Mode::Byte, Mode::Split]
                .map(|m| codec::capacity(&next, m).unwrap_or(0));
            self.capacities = Some((next.prefix.clone(), next.version, next.ecc, caps));
        }
        if let Some((_, _, _, [a, b, c, d])) = &self.capacities
            && *a + *b + *c + *d > 0
        {
            ui.small(format!("Fits {a} digits  /  {b} upper  /  {c} mixed  /  {d} split"))
                .on_hover_text("Maximum suffix lengths at the selected grid size and correction level, before applying your limit.");
        }
        if self.draft.cells.iter().any(|&c| c != Cell::Free)
            && ui
                .button("Try nearby positions")
                .on_hover_text("Compare eight one-square moves without changing your drawing.")
                .clicked()
        {
            self.nearby = Some(crate::nearby::Nearby::new(ui.ctx(), self.draft.clone()));
        }
        self.edit(next);
    }
}
