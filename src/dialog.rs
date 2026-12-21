//! In-window project, image import and export dialogs. No desktop portal is needed.

use crate::{ACCENT, INK, MUTED, PAPER};
use eframe::egui::{self, Button, Color32, Frame, Key, RichText, Stroke, Ui, vec2};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Operation that determines the title, file filter and overwrite policy.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    /// Load a saved painting.
    Open,
    /// Import artwork from an image.
    Import,
    /// Store a painting and its selected QR.
    Save,
    /// Export an opaque PNG.
    Png,
    /// Export a vector SVG.
    Svg,
}

impl Action {
    /// Window title for this operation.
    fn title(self) -> &'static str {
        match self {
            Self::Open => "Open project",
            Self::Import => "Import picture",
            Self::Save => "Save project",
            Self::Png => "Export PNG",
            Self::Svg => "Export SVG",
        }
    }

    /// File extensions without dots. Only single-format actions add a default.
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Open | Self::Save => &["qrayon"],
            Self::Import => &["png", "jpg", "jpeg", "bmp", "gif", "webp", "svg"],
            Self::Png => &["png"],
            Self::Svg => &["svg"],
        }
    }

    /// Compare case-insensitively so exported files from other systems appear too.
    fn accepts(self, path: &Path) -> bool {
        path.extension().is_some_and(|s| {
            self.extensions()
                .iter()
                .any(|ext| s.eq_ignore_ascii_case(ext))
        })
    }
}

/// A cached row in a directory listing.
struct Entry {
    /// A true value means the row opens a directory.
    folder: bool,
    /// The entry's file name relative to the current directory.
    name: String,
}

/// Browse directories and collect a path without touching the destination file.
pub(super) struct Dialog {
    /// Operation to perform once the user confirms a path.
    pub(super) action: Action,
    /// Folder displayed by the list.
    directory: PathBuf,
    /// Visible folders and matching documents, refreshed on navigation.
    entries: Vec<Entry>,
    /// A relative file name or a pasted absolute path.
    name: String,
    /// Last path or directory error.
    error: Option<String>,
    /// Explicit second step before replacing an existing file.
    replacement: Option<PathBuf>,
    /// The user dismissed the dialog without returning a file.
    cancelled: bool,
    /// Give focus to the file name on the first frame.
    focus: bool,
}

impl Dialog {
    /// Start in the proposed folder without suggesting the project name for an import.
    pub(super) fn new(action: Action, path: PathBuf) -> Self {
        let folder = action == Action::Import && path.is_dir();
        let directory = if folder {
            &path
        } else {
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
        };
        let mut dialog = Self {
            action,
            directory: directory.to_owned(),
            entries: Vec::new(),
            name: path
                .file_name()
                .filter(|_| action != Action::Import || (!folder && action.accepts(&path)))
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_owned(),
            error: None,
            replacement: None,
            cancelled: false,
            focus: true,
        };
        dialog.refresh();
        dialog
    }

    /// Report cancellation separately from an unfinished choice.
    pub(super) fn cancelled(&self) -> bool {
        self.cancelled
    }

    /// Refresh the list only when the folder changes or the user asks.
    fn refresh(&mut self) {
        self.error = None;
        self.entries.clear();
        let items = match fs::read_dir(&self.directory) {
            Ok(items) => items,
            Err(e) => {
                self.error = Some(format!("Cannot open this folder. {e}"));
                return;
            }
        };
        for item in items.flatten() {
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let folder = item.path().is_dir();
            if folder || self.action.accepts(&item.path()) {
                self.entries.push(Entry { folder, name });
            }
        }
        self.entries
            .sort_by_cached_key(|e| (!e.folder, e.name.to_lowercase()));
    }

    /// Retain only output file names when browsing to another folder.
    fn navigate(&mut self, directory: PathBuf) {
        self.directory = directory;
        if matches!(self.action, Action::Open | Action::Import) {
            self.name.clear();
        } else if let Some(name) = Path::new(&self.name).file_name().and_then(|s| s.to_str()) {
            self.name = name.to_owned();
        }
        self.refresh();
    }

    /// Validate the path and defer an overwrite until the user confirms it.
    fn submit(&mut self) -> Option<PathBuf> {
        self.error = None;
        if self.name.trim().is_empty() {
            self.error = Some("Enter a file name.".into());
            return None;
        }
        let mut path = self.directory.join(&self.name);
        if path.is_dir() {
            self.name.clear();
            self.navigate(path);
            return None;
        }
        if self.action == Action::Import {
            if !self.action.accepts(&path) || !path.is_file() {
                self.error = Some("Choose an existing image in a supported format.".into());
                return None;
            }
            return Some(path);
        }
        let extension = self.action.extensions()[0];
        if self.action == Action::Open {
            if !path.exists() && path.extension().is_none() {
                path.set_extension(extension);
            }
            if !path.is_file() {
                self.error = Some("Choose an existing project file.".into());
                return None;
            }
            return Some(path);
        }
        if path.file_name().is_none() || !path.parent().is_some_and(Path::is_dir) {
            self.error = Some("Choose an existing folder and enter a file name.".into());
            return None;
        }
        if !self.action.accepts(&path) {
            path.as_mut_os_string().push(format!(".{extension}"));
        }
        match fs::symlink_metadata(&path) {
            Ok(info) if info.is_file() => self.replacement = Some(path),
            Ok(_) => self.error = Some("Choose a regular file or a new name.".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(path),
            Err(e) => self.error = Some(format!("Cannot use this file. {e}")),
        }
        None
    }

    /// Offer shortcuts and the current path, with a tooltip for long paths.
    fn locations(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if let Some(parent) = self.directory.parent()
                && ui.button("Up").clicked()
            {
                self.navigate(parent.to_owned());
            }
            if let Some(home) = std::env::home_dir()
                && ui.button("Home").clicked()
            {
                self.navigate(home);
            }
            if ui.button("Refresh").clicked() {
                self.refresh();
            }
            let folder = self.directory.display().to_string();
            ui.add(egui::Label::new(RichText::new(&folder).color(MUTED)).truncate())
                .on_hover_text(folder);
        });
    }

    /// Render only visible rows. A click enters a folder or selects a file.
    fn listing(&mut self, ui: &mut Ui) -> bool {
        let mut chosen = None;
        let height = (ui.ctx().content_rect().height() - 320.).clamp(76., 246.);
        Frame::new()
            .fill(PAPER)
            .corner_radius(7)
            .inner_margin(7)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 2.;
                ui.spacing_mut().button_padding.y = 3.;
                if self.entries.is_empty() {
                    ui.set_min_height(height);
                    ui.colored_label(
                        MUTED,
                        format!("No .{} files here.", self.action.extensions().join(", .")),
                    );
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt(&self.directory)
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show_rows(ui, 30., self.entries.len(), |ui, range| {
                        for i in range {
                            let entry = &self.entries[i];
                            let label = if entry.folder {
                                RichText::new(&entry.name).color(ACCENT).strong()
                            } else {
                                RichText::new(&entry.name).color(INK)
                            };
                            let selected = !entry.folder && entry.name == self.name;
                            let row = Button::selectable(selected, label)
                                .right_text(if entry.folder { "Open folder  ›" } else { "" })
                                .truncate();
                            let response = ui.add_sized([ui.available_width(), 30.], row);
                            if entry.name.len() > 48 {
                                response.clone().on_hover_text(&entry.name);
                            }
                            if response.clicked() {
                                chosen = Some((i, response.double_clicked()));
                            }
                        }
                    });
            });
        if let Some((i, double)) = chosen {
            let entry = &self.entries[i];
            if entry.folder {
                self.navigate(self.directory.join(&entry.name));
            } else {
                self.name.clone_from(&entry.name);
                self.error = None;
                return double;
            }
        }
        false
    }

    /// Show the active file choice or the separate replacement confirmation.
    pub(super) fn show(&mut self, ctx: &egui::Context) -> Option<PathBuf> {
        let dialog = egui::Modal::new(egui::Id::new("file-dialog"))
            .frame(
                Frame::new()
                    .fill(Color32::WHITE)
                    .corner_radius(14)
                    .inner_margin(20),
            )
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 76.).clamp(240., 520.));
                ui.spacing_mut().item_spacing = vec2(8., 10.);
                ui.spacing_mut().interact_size.y = 28.;
                if let Some(path) = &self.replacement {
                    ui.heading("Replace this file?");
                    ui.label(path.display().to_string());
                    ui.label("Replacing the file will remove its current contents.");
                    let (replace, back) =
                        actions(ui, "Replace", Color32::from_rgb(169, 54, 36), "Back");
                    if back {
                        self.replacement = None;
                    }
                    if replace {
                        return self.replacement.take();
                    }
                    return None;
                }
                ui.heading(self.action.title());
                self.locations(ui);
                let mut submit = self.listing(ui);
                ui.colored_label(MUTED, "File name or full path");
                let mut edit = egui::TextEdit::singleline(&mut self.name)
                    .hint_text(if self.action == Action::Import {
                        self.action.extensions().join(", ").to_ascii_uppercase()
                    } else {
                        format!("Drawing.{}", self.action.extensions()[0])
                    })
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(8, 7))
                    .show(ui);
                let input = edit.response;
                if self.focus {
                    use egui::text::{CCursor, CCursorRange};
                    input.request_focus();
                    let range =
                        CCursorRange::two(CCursor::new(0), CCursor::new(self.name.chars().count()));
                    edit.state.cursor.set_char_range(Some(range));
                    edit.state.store(ui.ctx(), input.id);
                    self.focus = false;
                }
                if input.changed() {
                    self.error = None;
                }
                submit |= input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if let Some(error) = &self.error {
                    ui.colored_label(Color32::from_rgb(169, 54, 36), error);
                }
                let (confirm, cancel) = actions(ui, self.action.title(), ACCENT, "Cancel");
                self.cancelled |= cancel;
                submit |= confirm;
                if submit { self.submit() } else { None }
            });
        if dialog.should_close() {
            self.cancelled = true;
            None
        } else {
            dialog.inner
        }
    }
}

/// Align confirmation and dismissal buttons on the right.
fn actions(ui: &mut Ui, label: &str, color: Color32, back: &str) -> (bool, bool) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let yes = ui
            .add(
                Button::new(RichText::new(label).strong().color(Color32::WHITE))
                    .min_size(vec2(104., 32.))
                    .fill(color)
                    .stroke(Stroke::NONE),
            )
            .clicked();
        (yes, ui.button(back).clicked())
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Selecting an existing destination must not return a path on the first click.
    #[test]
    fn extension_and_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        for (action, name) in [
            (Action::Save, "drawing.qrayon"),
            (Action::Png, "drawing.png"),
            (Action::Svg, "drawing.svg"),
        ] {
            let mut dialog = Dialog::new(action, dir.path().join("drawing"));
            let path = dir.path().join(name);
            assert_eq!(dialog.submit().as_ref(), Some(&path));
            fs::write(&path, "existing").unwrap();
            assert!(dialog.submit().is_none());
            assert_eq!(dialog.replacement, Some(path));
        }
    }

    /// A pasted folder changes the location. A pasted document opens directly.
    #[test]
    fn navigate_and_open() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("art");
        fs::create_dir(&sub).unwrap();
        let project = sub.join("star.qrayon");
        fs::write(&project, "").unwrap();
        fs::write(sub.join("star.png"), "").unwrap();
        let mut dialog = Dialog::new(Action::Open, dir.path().join("art"));
        assert!(dialog.submit().is_none());
        assert_eq!(dialog.directory, sub);
        assert_eq!(dialog.entries.len(), 1);
        dialog.name = "star".into();
        assert_eq!(dialog.submit().as_ref(), Some(&project));
        dialog.navigate(dir.path().to_owned());
        dialog.name = project.display().to_string();
        assert_eq!(dialog.submit(), Some(project));
    }

    /// Image import accepts mixed-case image names and keeps folders browsable.
    #[test]
    fn navigate_and_import() {
        let dir = tempfile::tempdir().unwrap();
        let art = dir.path().join("my art");
        fs::create_dir(&art).unwrap();
        let images = [
            "a.PNG", "b.jpg", "c.Jpeg", "d.BMP", "e.gif", "f.WebP", "g.sVg",
        ];
        for name in images.into_iter().chain(["other.txt", "other.qrayon"]) {
            fs::write(art.join(name), "").unwrap();
        }
        let mut dialog = Dialog::new(Action::Import, dir.path().join("untitled.qrayon"));
        assert!(dialog.name.is_empty());
        assert_eq!(dialog.entries.len(), 1);
        assert!(dialog.entries[0].folder);
        dialog.name = "my art".into();
        assert!(dialog.submit().is_none());
        assert_eq!(dialog.directory, art);
        assert!(dialog.name.is_empty());
        assert_eq!(dialog.entries.len(), images.len());
        for (i, name) in images.into_iter().enumerate() {
            assert_eq!(dialog.entries[i].name, name);
            dialog.name = name.into();
            assert_eq!(dialog.submit(), Some(art.join(name)));
            assert!(dialog.replacement.is_none());
        }
        dialog.navigate(dir.path().to_owned());
        assert!(dialog.name.is_empty());
        let path = art.join("b.jpg");
        dialog.name = path.display().to_string();
        assert_eq!(dialog.submit(), Some(path));
        assert!(dialog.replacement.is_none());
    }

    /// A typed name must refer to an existing supported image without guessing an extension.
    #[test]
    fn import_requires_exact_image_path() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("art.png"), "").unwrap();
        fs::write(dir.path().join("art.txt"), "").unwrap();
        let mut dialog = Dialog::new(Action::Import, dir.path().to_owned());
        assert_eq!(dialog.directory, dir.path());
        assert!(dialog.name.is_empty());
        for name in ["", "art", "art.txt", "missing.jpg"] {
            dialog.name = name.into();
            assert!(dialog.submit().is_none());
            assert!(dialog.error.is_some());
            assert!(dialog.replacement.is_none());
        }
    }
}
