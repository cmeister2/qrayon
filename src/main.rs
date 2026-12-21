//! QRayon, an offline native editor for QR artwork.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod canvas;
mod dialog;
#[cfg(test)]
mod gesture_tests;
mod import;
mod nearby;
mod panels;
mod window;
mod worker;

use canvas::{Canvas, PaintMode, Tool};
use dialog::{Action, Dialog};
use eframe::egui::{self, Color32, Context, Key, Modifiers, RichText, Ui, ViewportCommand, vec2};
use qrayon::{Candidate, Cell, Draft, Ecc, files};
use std::path::PathBuf;
use worker::Results;

/// Main text and dark controls.
const INK: Color32 = Color32::from_rgb(21, 39, 52);
/// Secondary text.
const MUTED: Color32 = Color32::from_rgb(82, 105, 122);
/// The active color for controls and required squares.
const ACCENT: Color32 = Color32::from_rgb(5, 121, 111);
/// Cool gray untouched canvas.
const PAPER: Color32 = Color32::from_rgb(238, 243, 247);

/// Actions which could lose work or crop the drawing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirm {
    /// Replace the drawing and clear history.
    New,
    /// Select a project to load.
    Open,
    /// Close the application.
    Quit,
    /// Show how the painting fits another QR version.
    Resize(u8),
}

/// State that stays on the native event loop.
struct App {
    /// Draw window controls inside the toolbar on WSLg.
    integrated: bool,
    /// Active project.
    draft: Draft,
    /// The last saved or opened document for change detection.
    saved: Draft,
    /// Restore the exact saved QR when an undo returns to the saved drawing.
    saved_qr: Option<Candidate>,
    /// Project path for Save, when known.
    path: Option<PathBuf>,
    /// Oldest to newest history snapshots.
    undo: Vec<Draft>,
    /// Snapshots for redo.
    redo: Vec<Draft>,
    /// A continuous drag on the artwork budget slider creates one undo step.
    budget_drag: bool,
    /// Painting gestures and view options.
    canvas: Canvas,
    /// Current search and verified alternatives.
    results: Results,
    /// Pending file operation.
    dialog: Option<Dialog>,
    /// Uncommitted picture placement and threshold.
    picture: Option<import::Picture>,
    /// Confirmation modal.
    confirm: Option<Confirm>,
    /// Allow the next close request.
    closing: bool,
    /// Most recent user-facing file action or error.
    notice: Option<String>,
    /// Recompute capacities only when a size, level or prefix changes.
    capacities: Option<(String, u8, Ecc, [usize; 4])>,
    /// Extra information under the preview.
    show_url: bool,
    /// An optional placement experiment kept separate until accepted.
    nearby: Option<nearby::Nearby>,
}

impl App {
    /// Set up the editor and immediately search the initial document.
    fn new(ctx: &Context, integrated: bool) -> Self {
        theme(ctx);
        let draft = Draft::default();
        let mut results = Results::new(ctx);
        results.start(&draft, false, None);
        Self {
            integrated,
            saved: draft.clone(),
            saved_qr: None,
            draft,
            path: None,
            undo: vec![],
            redo: vec![],
            budget_drag: false,
            canvas: Canvas::default(),
            results,
            dialog: None,
            picture: None,
            confirm: None,
            closing: false,
            notice: None,
            capacities: None,
            show_url: false,
            nearby: None,
        }
    }

    /// Invalidate results synchronously before the next export or selection.
    fn refresh(&mut self) {
        self.notice = None;
        let prior = if self.saved == self.draft {
            self.saved_qr.clone()
        } else {
            None
        };
        self.results.start(&self.draft, false, prior);
    }

    /// A different URL in a saved project matters even if no paint changed.
    fn changed(&self) -> bool {
        self.draft != self.saved
            || self.saved_qr.as_ref().is_some_and(|saved| {
                self.results
                    .current()
                    .is_some_and(|c| c.solution != saved.solution)
            })
    }

    /// Capture a complete change, including resize operations and prefix edits.
    fn remember(&mut self, old: Draft) {
        if self.undo.len() >= 128 {
            self.undo.remove(0);
        }
        self.undo.push(old);
        self.redo.clear();
    }

    /// Replace one document state with the preceding or following state.
    fn history(&mut self, back: bool) {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some(snapshot) = from.pop() {
            to.push(std::mem::replace(&mut self.draft, snapshot));
            self.refresh();
        }
    }

    /// Replace this document with an undoable edit.
    fn edit(&mut self, new: Draft) {
        if self.draft != new {
            let old = std::mem::replace(&mut self.draft, new);
            self.remember(old);
            self.refresh();
        }
    }

    /// Retest the visible solution as the budget changes, including results found by Improve.
    fn set_budget(&mut self, bytes: u8, dragging: bool) {
        if bytes != self.draft.art_budget {
            if !self.budget_drag {
                self.remember(self.draft.clone());
            }
            self.draft.art_budget = bytes;
            self.notice = None;
            let saved = (self.draft == self.saved)
                .then(|| self.saved_qr.clone())
                .flatten();
            let keep_saved = saved.is_some();
            let prior = saved.or_else(|| {
                let old = self.results.current()?;
                let mut fresh = Candidate::verify(&self.draft, old.solution.clone()).ok()?;
                fresh.fixed.clone_from(&old.fixed);
                Some(fresh)
            });
            self.results.start(&self.draft, false, prior);
            if !keep_saved {
                self.results.follow_best();
            }
            self.budget_drag = dragging;
        } else if !dragging {
            self.budget_drag = false;
        }
    }

    /// Choose a path without requiring any desktop portal service.
    fn browse(&mut self, action: Action) {
        if !matches!(action, Action::Open | Action::Import) {
            self.results.keep_current();
        }
        let mut path = self.path.clone().unwrap_or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map_or_else(
                    || std::env::current_dir().unwrap_or_default(),
                    PathBuf::from,
                )
                .join("untitled.qrayon")
        });
        path.set_extension(match action {
            Action::Png => "png",
            Action::Svg => "svg",
            _ => "qrayon",
        });
        self.dialog = Some(Dialog::new(action, path));
    }

    /// Execute a user-confirmed action. Reopen the exact saved selection before searching.
    fn file(&mut self, ctx: &Context, action: Action, path: PathBuf) -> Result<(), String> {
        let label = match action {
            Action::Import => {
                self.picture = Some(import::Picture::new(
                    &path,
                    &self.draft,
                    self.canvas.priority,
                )?);
                return Ok(());
            }
            Action::Open => {
                let (draft, selected) = files::load(&path)?;
                self.draft = draft;
                self.saved = self.draft.clone();
                self.saved_qr = selected.clone();
                self.path = Some(path.clone());
                self.undo.clear();
                self.redo.clear();
                self.canvas = Canvas::default();
                self.results.start(&self.draft, false, selected);
                "Opened"
            }
            Action::Save => {
                files::save(&path, &self.draft, self.results.current())?;
                self.saved = self.draft.clone();
                self.results.keep_current();
                self.saved_qr = self.results.current().cloned();
                self.path = Some(path.clone());
                "Saved"
            }
            Action::Png | Action::Svg => {
                let candidate = self
                    .results
                    .current()
                    .ok_or("No verified QR for this drawing yet.")?;
                files::export(&path, &self.draft, candidate)?;
                if action == Action::Png {
                    self.results.decode(ctx.clone(), path.clone(), &self.draft);
                }
                "Exported"
            }
        };
        self.notice = Some(format!("{label} {}", path.display()));
        Ok(())
    }

    /// Confirm destructive actions before changing the project.
    fn request(&mut self, ctx: &Context, action: Confirm) {
        if !self.changed() && !matches!(action, Confirm::Resize(_)) {
            self.proceed(ctx, action);
        } else {
            self.confirm = Some(action);
        }
    }

    /// Perform an action once the user accepts its consequences.
    fn proceed(&mut self, ctx: &Context, action: Confirm) {
        match action {
            Confirm::New => {
                self.saved = Draft::default();
                self.saved_qr = None;
                self.draft = self.saved.clone();
                self.path = None;
                self.canvas = Canvas::default();
                self.undo.clear();
                self.redo.clear();
                self.refresh();
            }
            Confirm::Open => self.browse(Action::Open),
            Confirm::Quit => {
                self.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Confirm::Resize(v) => {
                self.edit(canvas::resized(&self.draft, v));
                self.canvas.zoom = 1.;
            }
        }
    }

    /// One modal at a time, including a preview for potentially cropped drawings.
    fn modal(&mut self, ctx: &Context) {
        if let Some(confirm) = self.confirm {
            let popup = egui::Modal::new("confirm".into()).show(ctx, |ui| {
                ui.set_width(340.);
                let resize = if let Confirm::Resize(v) = confirm {
                    let d = canvas::resized(&self.draft, v);
                    let painted = |d: &Draft| d.cells.iter().filter(|&&c| c != Cell::Free).count();
                    ui.heading(format!("Center on {} × {}?", d.size(), d.size()));
                    ui.label(format!(
                        "{} painted squares will be cropped. Undo restores the previous grid.",
                        painted(&self.draft) - painted(&d)
                    ));
                    let (rect, _) = ui.allocate_exact_size(vec2(340., 180.), egui::Sense::hover());
                    let pitch = 176. / d.size() as f32;
                    for (i, &c) in d.cells.iter().enumerate() {
                        let color = match c {
                            Cell::Free => Color32::LIGHT_GRAY,
                            Cell::Paint { dark: true, .. } => INK,
                            _ => Color32::WHITE,
                        };
                        let at = rect.center() - vec2(88., 88.)
                            + vec2((i % d.size()) as f32, (i / d.size()) as f32) * pitch;
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(at, vec2(pitch, pitch)),
                            0,
                            color,
                        );
                    }
                    true
                } else {
                    ui.heading("Discard unsaved changes?");
                    ui.label("Cancel to save the drawing and selected QR first.");
                    false
                };
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        self.confirm = None;
                    }
                    if primary(
                        ui,
                        if resize {
                            "Resize grid"
                        } else {
                            "Discard changes"
                        },
                    )
                    .clicked()
                    {
                        self.confirm = None;
                        self.proceed(ctx, confirm);
                    }
                });
            });
            if popup.should_close() {
                self.confirm = None;
            }
        } else if let Some(dialog) = &mut self.dialog {
            if let Some(path) = dialog.show(ctx) {
                let action = dialog.action;
                self.dialog = None;
                if let Err(e) = self.file(ctx, action, path) {
                    self.notice = Some(e);
                }
            } else if dialog.cancelled() {
                self.dialog = None;
            }
        } else if let Some(picture) = &mut self.picture {
            let accepted = picture.show(ctx);
            if picture.closed {
                self.picture = None;
            }
            if let Some(draft) = accepted {
                self.edit(draft);
            }
        } else if let Some(nearby) = &mut self.nearby {
            let moved = nearby.show(ctx, self.results.current());
            if nearby.closed {
                self.nearby = None;
            }
            if let Some(d) = moved {
                self.edit(d);
            }
        } else if self.show_url {
            let popup = egui::Modal::new("full_url".into()).show(ctx, |ui| {
                ui.set_width(500.);
                ui.heading("Encoded URL");
                if let Some(c) = self.results.current() {
                    let url = c.url(&self.draft);
                    let mut address = egui::text::LayoutJob::default();
                    let font = egui::FontId::monospace(14.);
                    address.append(
                        &self.draft.prefix,
                        0.,
                        egui::TextFormat::simple(font.clone(), INK),
                    );
                    address.append(
                        &c.solution.suffix,
                        0.,
                        egui::TextFormat::simple(font, ACCENT),
                    );
                    ui.horizontal(|ui| {
                        ui.colored_label(INK, "Your prefix");
                        if c.solution.suffix.is_empty() {
                            ui.small("No suffix");
                        } else {
                            ui.colored_label(
                                ACCENT,
                                format!(
                                    "+ Generated suffix ({} characters)",
                                    c.solution.suffix.len()
                                ),
                            );
                        }
                    });
                    ui.add(egui::Label::new(address).wrap());
                    if primary(ui, "Copy URL").clicked() {
                        ctx.copy_text(url);
                    }
                }
                if ui.button("Close").clicked() {
                    self.show_url = false;
                }
            });
            if popup.should_close() {
                self.show_url = false;
            }
        }
    }

    /// Avoid stealing text-edit shortcuts when typing or navigating a dialog.
    fn shortcuts(&mut self, ctx: &Context) {
        if self.nearby.is_some()
            || self.confirm.is_some()
            || self.dialog.is_some()
            || self.picture.is_some()
            || self.show_url
            || self.canvas.active()
        {
            return;
        }
        if let Some(path) = ctx.input(|i| {
            i.raw
                .dropped_files
                .first()
                .and_then(|file| file.path.clone())
        }) {
            if let Err(error) = self.file(ctx, Action::Import, path) {
                self.notice = Some(error);
            }
            return;
        }
        let pressed = |k| ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, k));
        if pressed(Key::S) {
            self.browse(Action::Save);
        } else if pressed(Key::I) {
            self.browse(Action::Import);
        } else if pressed(Key::O) {
            self.request(ctx, Confirm::Open);
        } else if pressed(Key::N) {
            self.request(ctx, Confirm::New);
        } else if !ctx.wants_keyboard_input() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z))
                || pressed(Key::Y)
            {
                self.history(false);
            } else if pressed(Key::Z) {
                self.history(true);
            } else {
                self.canvas.shortcuts(ctx);
                if self.canvas.tool == Tool::Move {
                    for (key, dx, dy) in [
                        (Key::ArrowLeft, -1, 0),
                        (Key::ArrowRight, 1, 0),
                        (Key::ArrowUp, 0, -1),
                        (Key::ArrowDown, 0, 1),
                    ] {
                        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key))
                            && let Some(draft) = canvas::shift(&self.draft, dx, dy)
                        {
                            self.edit(draft);
                        }
                    }
                }
            }
        }
    }
}

impl Canvas {
    /// Single-key tools are available when no text box or modal has focus.
    fn shortcuts(&mut self, ctx: &Context) {
        let pressed = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if pressed(Key::B) || pressed(Key::D) {
            self.set_color(true);
        } else if pressed(Key::W) {
            self.set_color(false);
        } else if pressed(Key::X) {
            self.set_color(!self.foreground);
        } else if pressed(Key::E) {
            self.set_mode(PaintMode::Erase);
        } else if pressed(Key::T) {
            self.set_mode(PaintMode::Priority);
        } else if pressed(Key::F) {
            self.select_tool(Tool::Fill);
        } else if pressed(Key::M) {
            self.select_tool(Tool::Move);
        } else if pressed(Key::P) {
            self.select_tool(Tool::Brush);
        } else if pressed(Key::L) {
            self.select_tool(Tool::Line);
        } else if pressed(Key::C) {
            self.select_tool(Tool::Circle);
        } else if pressed(Key::R) {
            self.select_tool(Tool::Rectangle);
        } else if pressed(Key::OpenBracket) {
            self.width = (self.width - 1).max(1);
        } else if pressed(Key::CloseBracket) {
            self.width = (self.width + 1).min(9);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing && self.changed() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.dialog = None;
            self.confirm = Some(Confirm::Quit);
        }
        self.results.poll();
        self.shortcuts(ctx);
        self.panels(ctx);
        self.modal(ctx);
        if self.integrated && !self.canvas.active() {
            window::resize(ctx);
        }
    }
}

/// Primary call to action.
fn primary(ui: &mut Ui, title: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(title).strong().color(Color32::WHITE)).fill(ACCENT))
}

/// Common color and type scale for native controls.
fn theme(ctx: &Context) {
    ctx.set_visuals(egui::Visuals::light());
    ctx.style_mut(|style| {
        style.spacing.item_spacing = vec2(8., 8.);
        style.spacing.button_padding = vec2(11., 7.);
        style.spacing.interact_size.y = 30.;
        style.visuals.override_text_color = Some(INK);
        style.visuals.panel_fill = Color32::WHITE;
        style.visuals.window_fill = Color32::WHITE;
        style.visuals.selection.bg_fill = Color32::from_rgb(190, 236, 228);
        style.visuals.selection.stroke = egui::Stroke::new(1_f32, ACCENT);
        style.visuals.widgets.inactive.weak_bg_fill = PAPER;
        style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(219, 238, 235);
        style.visuals.widgets.inactive.bg_stroke =
            egui::Stroke::new(1_f32, Color32::from_rgb(211, 222, 229));
        for (kind, font) in &mut style.text_styles {
            font.size = if kind == &egui::TextStyle::Heading {
                19.
            } else if kind == &egui::TextStyle::Small {
                12.
            } else {
                14.
            };
        }
    });
}

/// Teal window icon matching the in-app mark.
fn icon() -> egui::IconData {
    let mut rgba = vec![];
    for y in 0..32 {
        for x in 0..32 {
            let white = [(6, 6), (18, 6), (6, 18), (21, 21)]
                .iter()
                .any(|&(a, b)| (a..a + 8).contains(&x) && (b..b + 8).contains(&y));
            let pixel = if white { Color32::WHITE } else { ACCENT };
            rgba.extend(pixel.to_array());
        }
    }
    egui::IconData {
        rgba,
        width: 32,
        height: 32,
    }
}

/// Run the native OS event loop.
fn main() -> eframe::Result {
    let integrated = window::integrated();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_decorations(!integrated)
            .with_icon(icon())
            .with_inner_size([1250., 850.])
            .with_min_inner_size([1020., 740.]),
        ..Default::default()
    };
    eframe::run_native(
        "QRayon",
        options,
        Box::new(move |cc| {
            let mut app = App::new(&cc.egui_ctx, integrated);
            if let Some(path) = std::env::args_os().nth(1)
                && let Err(message) = app.file(&cc.egui_ctx, Action::Open, path.into())
            {
                app.notice = Some(message);
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use qrayon::{Layout, Mode, Solution};

    /// Dragging through several allowances creates one revision. A zero allowance
    /// invalidates the old selection if it needed a change to satisfy Required paint.
    #[test]
    fn budget_drag_and_undo() {
        let ctx = Context::default();
        let mut app = App::new(&ctx, false);
        let (mut draft, selected) =
            files::load(std::path::Path::new("examples/letter-q.qrayon")).unwrap();
        let tip = 24 * draft.size() + 24;
        draft.cells[tip] = Cell::Paint {
            dark: false,
            priority: qrayon::Priority::Required,
        };
        draft.art_budget = 1;
        let qr = Candidate::verify(&draft, selected.unwrap().solution).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("adjusted.qrayon");
        files::save(&path, &draft, Some(&qr)).unwrap();
        app.file(&ctx, Action::Open, path).unwrap();
        let old = app.results.current().unwrap().clone();
        app.set_budget(2, true);
        app.set_budget(5, true);
        app.set_budget(0, false);
        assert_eq!(app.undo.len(), 1);
        assert!(app.results.current().is_none());
        app.history(true);
        assert_eq!(app.draft.art_budget, 1);
        assert_eq!(app.results.current(), Some(&old));
        assert!(!app.changed());
        app.history(false);
        assert_eq!(app.draft.art_budget, 0);
        assert!(app.results.current().is_none());
    }

    /// A better background result cannot change the URL while a dialog is open.
    #[test]
    fn save_preserves_the_visible_qr_and_remembers_the_choice() {
        let ctx = Context::default();
        let mut app = App::new(&ctx, false);
        app.results.stop();
        let candidates = ["Hello", "World"].map(|suffix| {
            Candidate::verify(
                &app.draft,
                Solution {
                    suffix: suffix.into(),
                    mode: Mode::Byte,
                    layout: Layout {
                        mask: 1,
                        rotation: 0,
                    },
                },
            )
            .unwrap()
        });
        let [visible, other] = candidates;
        app.results.items.push(visible.clone());
        app.browse(Action::Save);
        app.results.items.insert(0, other);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.qrayon");
        app.file(&ctx, Action::Save, path.clone()).unwrap();
        assert_eq!(
            files::load(&path).unwrap().1.unwrap().solution,
            visible.solution
        );
        assert!(!app.changed());
        app.results.choose(0);
        assert!(app.changed());
        app.results.choose(1);
        assert!(!app.changed());
        app.edit(Draft {
            ecc: Ecc::Q,
            ..app.draft.clone()
        });
        assert!(app.changed());
        assert!(app.results.current().is_none());
        app.history(true);
        assert_eq!(app.results.current().unwrap().solution, visible.solution);
        assert!(!app.changed());
    }
}
