//! One long-lived search worker. Draft revisions invalidate both queued and running work.
use eframe::egui;
use qrayon::{
    Candidate, Draft, Ecc, Layout, Mode, Solution, codec, files,
    search::{Engine, Guide},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

/// The worker only needs the most recent drawing.
struct Job {
    /// Cancellation token captured at submission.
    revision: u64,
    /// Snapshot with no UI state.
    draft: Draft,
    /// Spend extra time on an existing drawing.
    improve: bool,
}

/// Native threads post plain data to the event loop.
enum Event {
    /// A candidate that passed fresh encoding.
    Found(Candidate),
    /// Search coverage plus one example per failed layout if no match was found.
    Done(String, Vec<Guide>),
    /// Independent scan results for one particular export.
    Scan(u64, Solution, String),
}

/// A paint-only change leaves the displayed fixed colors valid.
#[derive(PartialEq)]
struct Encoding {
    /// The exact fixed part of the URL.
    prefix: String,
    /// QR version and error correction.
    grid: (u8, Ecc),
    /// Mode and maximum length restrictions.
    suffix: (Option<Mode>, Option<usize>),
    /// A pin can change which orientation we must display.
    pin: Option<Layout>,
}

/// State owned by the window. Stop never removes a verified result.
pub(super) struct Results {
    /// Incremented before issuing or cancelling work.
    revision: Arc<AtomicU64>,
    /// Producer for the search queue.
    jobs: Sender<Job>,
    /// Receiver for search and decoder updates.
    events: Receiver<(u64, Event)>,
    /// Sender cloned for optical tests.
    sender: Sender<(u64, Event)>,
    /// Current alternatives, sorted by score.
    pub(super) items: Vec<Candidate>,
    /// Explicit selection, stable across worker updates.
    choice: Option<Solution>,
    /// Configuration that supplied the most recent fixed colors.
    encoding: Option<Encoding>,
    /// The fixed colors to display during a search or an invalid prefix edit.
    structure: Vec<Option<bool>>,
    /// Orientation used when only the protected patterns are available.
    orientation: Layout,
    /// Diagnostic overlays never enter the list of exportable results.
    pub(super) guides: Vec<Guide>,
    /// Layout being inspected after a failed search.
    pub(super) guide_index: usize,
    /// True until the worker completes or Stop is pressed.
    pub(super) busy: bool,
    /// Short status from the latest search.
    pub(super) status: String,
    /// Most recent export generation.
    export_id: u64,
    /// Decoder evidence applies to a single image.
    scan: Option<(Solution, String)>,
}

impl Results {
    /// Start the worker and keep its model cache across edits.
    pub(super) fn new(ctx: &egui::Context) -> Self {
        let revision = Arc::new(AtomicU64::new(0));
        let active = revision.clone();
        let (jobs, rx) = mpsc::channel::<Job>();
        let (sender, events) = mpsc::channel();
        let tx = sender.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let mut engine = Engine::default();
            while let Ok(mut job) = rx.recv() {
                // Coalesce rapid strokes instead of building a queue of obsolete models.
                while let Ok(newer) = rx.recv_timeout(Duration::from_millis(22)) {
                    job = newer;
                }
                let id = job.revision;
                let cancelled = || active.load(Ordering::Relaxed) != id;
                if cancelled() {
                    continue;
                }
                let post = |event| {
                    if !cancelled() && tx.send((id, event)).is_ok() {
                        ctx.request_repaint();
                    }
                };
                let mut guides = Vec::new();
                let summary = engine.search_with_guides(
                    &job.draft,
                    job.improve,
                    cancelled,
                    |c| post(Event::Found(c)),
                    &mut guides,
                );
                post(Event::Done(summary.unwrap_or_else(|e| e), guides));
            }
        });
        Self {
            revision,
            jobs,
            events,
            sender,
            items: vec![],
            choice: None,
            encoding: None,
            structure: vec![],
            orientation: Layout {
                mask: 0,
                rotation: 0,
            },
            guides: vec![],
            guide_index: 0,
            busy: false,
            status: String::new(),
            export_id: 0,
            scan: None,
        }
    }

    /// Replace or refine the current results. Reopened projects retain their saved selection.
    pub(super) fn start(&mut self, draft: &Draft, improve: bool, saved: Option<Candidate>) {
        let revision = self.revision.fetch_add(1, Ordering::Relaxed) + 1;
        if !improve {
            // Keep the markers still during a drag, even after rejecting the old QR.
            self.orientation = draft
                .layout
                .or_else(|| saved.as_ref().map(|c| c.solution.layout))
                .or_else(|| self.current().map(|c| c.solution.layout))
                .unwrap_or_else(|| self.guide_layout());
            let encoding = Encoding {
                prefix: draft.prefix.clone(),
                grid: (draft.version, draft.ecc),
                suffix: (draft.mode, draft.limit),
                pin: draft.layout,
            };
            if self.encoding.as_ref() != Some(&encoding) || saved.is_some() {
                self.structure =
                    codec::function_modules(draft.version, draft.ecc, self.orientation)
                        .unwrap_or_default();
                self.encoding = Some(encoding);
            } else if let Some(c) = self.current() {
                self.structure = c
                    .fixed
                    .iter()
                    .zip(&c.grid)
                    .map(|(&fixed, &dark)| fixed.then_some(dark))
                    .collect();
            } else if let Some(g) = self.guides.get(self.guide_index) {
                self.structure.clone_from(&g.squares);
            }
            self.guides.clear();
            self.guide_index = 0;
            self.items.clear();
            self.choice = saved.as_ref().map(|c| c.solution.clone());
            self.items.extend(saved);
            self.scan = None;
            self.export_id += 1;
        }
        self.busy = self
            .jobs
            .send(Job {
                revision,
                draft: draft.clone(),
                improve,
            })
            .is_ok();
        self.status = if self.busy {
            "Searching layouts…"
        } else {
            "Search worker stopped."
        }
        .into();
    }

    /// Keep the incumbent and ignore pending worker messages.
    pub(super) fn stop(&mut self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.busy = false;
        self.status = if self.items.is_empty() {
            "Stopped. No verified result yet."
        } else {
            "Stopped. Kept verified results."
        }
        .into();
    }

    /// Collect only messages for the current revision.
    pub(super) fn poll(&mut self) {
        while let Ok((id, event)) = self.events.try_recv() {
            // A scan may finish after Stop or Improve, which keep the same
            // drawing. Any actual edit cancels the scan via its export id.
            if id != self.revision.load(Ordering::Relaxed) && !matches!(event, Event::Scan(..)) {
                continue;
            }
            match event {
                Event::Done(summary, guides) => {
                    self.busy = false;
                    self.status = summary;
                    if self.items.is_empty() {
                        let prior = self.guide_layout();
                        self.guide_index = guides
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, g)| (g.blocked, g.layout != prior))
                            .map_or(0, |(index, _)| index);
                        self.guides = guides;
                    }
                }
                Event::Scan(serial, solution, report) if serial == self.export_id => {
                    self.scan = Some((solution, report))
                }
                Event::Scan(..) => (),
                Event::Found(c) => {
                    self.guides.clear();
                    self.guide_index = 0;
                    if let Some(old) = self.items.iter_mut().find(|a| a.solution == c.solution) {
                        *old = c;
                        continue;
                    }
                    let pos = self.items.partition_point(|old| old.score <= c.score);
                    self.items.insert(pos, c);
                    if self.items.len() > 12 {
                        let last = self.items.len() - 1;
                        let pinned = self.choice.as_ref() == Some(&self.items[last].solution);
                        self.items.remove(last - usize::from(pinned));
                    }
                }
            }
        }
    }

    /// The guide for the selected attempt, or just QR geometry while waiting.
    pub(super) fn guide_squares(&self) -> &[Option<bool>] {
        self.guides
            .get(self.guide_index)
            .map_or(&self.structure, |g| &g.squares)
    }

    /// Identify the pattern shown when the editor has no verified result.
    pub(super) fn guide_layout(&self) -> Layout {
        self.guides
            .get(self.guide_index)
            .map_or(self.orientation, |g| g.layout)
    }

    /// Index of the chosen alternative, or the best result so far.
    pub(super) fn index(&self) -> usize {
        self.items
            .iter()
            .position(|c| Some(&c.solution) == self.choice.as_ref())
            .unwrap_or(0)
    }

    /// The selected result for this revision only.
    pub(super) fn current(&self) -> Option<&Candidate> {
        self.items.get(self.index())
    }

    /// Browse a verified alternative without replacing the draft.
    pub(super) fn choose(&mut self, index: usize) {
        self.choice = self.items.get(index).map(|c| c.solution.clone());
    }

    /// Preserve the QR a user saw when opening a dialog or copying a URL.
    pub(super) fn keep_current(&mut self) {
        self.choose(self.index());
    }

    /// Follow ongoing improvements unless the user explicitly browses a result.
    pub(super) fn follow_best(&mut self) {
        self.choice = None;
    }

    /// Test the exported image off the UI thread.
    pub(super) fn decode(&mut self, ctx: egui::Context, path: PathBuf, draft: &Draft) {
        let Some(c) = self.current() else { return };
        let url = c.url(draft);
        let solution = c.solution.clone();
        let tx = self.sender.clone();
        let id = self.revision.load(Ordering::Relaxed);
        self.export_id += 1;
        let serial = self.export_id;
        self.scan = Some((solution.clone(), "Reading PNG…".into()));
        thread::spawn(move || {
            let report = format!("PNG · {}", files::decode(&path, &url));
            let _ = tx.send((id, Event::Scan(serial, solution, report)));
            ctx.request_repaint();
        });
    }

    /// Never show decoder evidence from another selection.
    pub(super) fn evidence(&self) -> &str {
        self.scan
            .as_ref()
            .filter(|(s, _)| self.current().is_some_and(|c| &c.solution == s))
            .map_or("Decoders untested", |(_, s)| s.as_str())
    }
}

impl Drop for Results {
    fn drop(&mut self) {
        self.stop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qrayon::{Cell, Priority};

    /// Paint edits keep fixed colors without keeping an exportable result.
    /// An invalid URL or a resized grid still gets the correct QR patterns.
    #[test]
    fn paint_edits_keep_guides_but_invalidate_exports() {
        let mut results = Results::new(&egui::Context::default());
        let (mut draft, selected) =
            files::load(std::path::Path::new("examples/letter-q.qrayon")).unwrap();
        let saved = selected.unwrap();
        results.start(&draft, false, Some(saved.clone()));
        draft.cells[0] = Cell::Paint {
            dark: false,
            priority: Priority::Required,
        };
        results.start(&draft, false, None);
        assert!(results.current().is_none());
        assert_eq!(results.guide_layout(), saved.solution.layout);
        for (i, &color) in results.guide_squares().iter().enumerate() {
            assert_eq!(color, saved.fixed[i].then_some(saved.grid[i]));
        }
        let mut guides = Vec::new();
        draft.layout = Some(saved.solution.layout);
        results.start(&draft, false, None);
        let error = Engine::default()
            .search_with_guides(
                &draft,
                false,
                || false,
                |_| panic!("unexpected match"),
                &mut guides,
            )
            .unwrap_err();
        let rev = results.revision.load(Ordering::Relaxed);
        results
            .sender
            .send((rev, Event::Done(error, guides)))
            .unwrap();
        results.poll();
        assert!(results.current().is_none());
        assert_eq!(results.guides.len(), 1);
        assert_eq!(results.guide_squares()[0], Some(true));
        draft.prefix.clear();
        draft.version = 2;
        draft.cells.resize(draft.size().pow(2), Cell::Free);
        results.start(&draft, false, None);
        results.stop();
        results.poll();
        assert!(results.guides.is_empty());
        assert!(results.current().is_none());
        assert_eq!(results.guide_squares().len(), 25 * 25);
        assert_eq!(results.guide_squares()[0], Some(true));
        assert_eq!(results.guide_squares()[24 * 25 + 24], None);
    }

    /// A late result cannot enable export for a changed or stopped project.
    #[test]
    fn obsolete_events_are_ignored() {
        let mut results = Results::new(&egui::Context::default());
        results.stop();
        results
            .sender
            .send((0, Event::Done("obsolete".into(), vec![])))
            .unwrap();
        results.poll();
        assert!(results.items.is_empty());
        assert!(!results.status.contains("obsolete"));
    }
}
