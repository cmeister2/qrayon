//! Compare all one-square moves without changing the current draft.
use crate::{
    canvas::{self, shift},
    primary,
};
use eframe::egui;
use qrayon::{Candidate, Draft, search::Engine};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
};

/// A shift with a complete verified result and the exact painting that produced it.
struct Proposal {
    /// Screen coordinates relative to the original.
    shift: (isize, isize),
    /// The entire drawing after translation.
    draft: Draft,
    /// Best verified result here.
    preview: Candidate,
}

/// A modal comparison keeps a fixed original painting until accepted or dismissed.
pub(super) struct Nearby {
    /// Close this worker when the dialog goes away.
    cancel: Arc<AtomicBool>,
    /// Each offset sends one outcome, including failed searches.
    rx: Receiver<Option<Proposal>>,
    /// Best verified proposal so far.
    best: Option<Proposal>,
    /// Number of offsets examined.
    done: usize,
    /// The user elected to keep or change the drawing.
    pub(super) closed: bool,
}

impl Nearby {
    /// Search neighbors with a separate model cache. Never publish them to the live preview.
    pub(super) fn new(ctx: &egui::Context, draft: Draft) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let token = cancel.clone();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let mut engine = Engine::default();
            let stop = || token.load(Ordering::Relaxed);
            for (x, y) in [
                (-1, 0),
                (1, 0),
                (0, -1),
                (0, 1),
                (-1, -1),
                (-1, 1),
                (1, -1),
                (1, 1),
            ] {
                if stop() {
                    return;
                }
                let item = shift(&draft, x, y).and_then(|d| {
                    let mut best: Option<Candidate> = None;
                    let _ = engine.search(&d, false, stop, |c| {
                        if best.as_ref().is_none_or(|b| c.score < b.score) {
                            best = Some(c);
                        }
                    });
                    best.map(|preview| Proposal {
                        shift: (x, y),
                        draft: d,
                        preview,
                    })
                });
                if tx.send(item).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Self {
            cancel,
            rx,
            best: None,
            done: 0,
            closed: false,
        }
    }

    /// Compare against the current result. A button press is the only way to apply the move.
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        current: Option<&Candidate>,
    ) -> Option<Draft> {
        while let Ok(item) = self.rx.try_recv() {
            self.done += 1;
            if let Some(item) = item
                && self
                    .best
                    .as_ref()
                    .is_none_or(|b| item.preview.score < b.preview.score)
            {
                self.best = Some(item);
            }
        }
        let mut accepted = None;
        let modal = egui::Modal::new("nearby".into()).show(ctx, |ui| {
            ui.set_width(360.);
            ui.heading("Try a nearby position");
            ui.label(format!(
                "{} / 8 positions checked. Moves never crop paint.",
                self.done
            ));
            let misses =
                |c: &Candidate| format!("{} high, {} preferred", c.score.high, c.score.preferred);
            if let Some(c) = current {
                ui.label(format!("Current misses   ·   {}", misses(c)));
            }
            if let Some(b) = &self.best {
                let (x, y) = b.shift;
                ui.label(format!("Best move   ·   {x:+} columns, {y:+} rows"));
                ui.label(format!("New misses   ·   {}", misses(&b.preview)));
                if let Some(art) = &b.preview.artwork {
                    ui.small(format!(
                        "Artwork changes {} squares in {} bytes.",
                        art.changes, b.preview.score.spent
                    ));
                }
                ui.vertical_centered(|ui| {
                    canvas::preview(ui, 294., b.preview.display(), b.draft.size())
                });
            } else if self.done == 8 {
                ui.label("No verified alternative found in the eight neighboring positions.");
            } else {
                ui.spinner();
            }
            ui.horizontal(|ui| {
                if ui.button("Keep current").clicked() {
                    self.closed = true;
                }
                if self.done == 8
                    && let Some(b) = &self.best
                    && primary(ui, "Move drawing").clicked()
                {
                    accepted = Some(b.draft.clone());
                    self.closed = true;
                }
            });
        });
        self.closed |= modal.should_close();
        accepted
    }
}

impl Drop for Nearby {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qrayon::Cell;
    /// A white request at the edge is just as important as a black one.
    #[test]
    fn no_cropping() {
        let mut d = Draft::default();
        d.cells[0] = Cell::Paint {
            dark: false,
            priority: qrayon::Priority::Required,
        };
        assert!(shift(&d, -1, 0).is_none());
        assert_eq!(shift(&d, 1, 1).unwrap().cells[42], d.cells[0]);
    }
}
