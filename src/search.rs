//! Construct ordinary QR codes from painted squares, without an external solver.
//!
//! Each bit of the suffix has a measured effect on the grid. XOR combines those
//! effects, even in the error correction area. A linear solve can pick a good
//! combination quickly. Legal character domains require a separate repair step.

use crate::{
    Candidate, Cell, Draft, Ecc, Layout, Mode, Priority, Score, Solution,
    codec::{self, Model, Word},
};
use std::time::{Duration, Instant};

/// Influence tables remain valid across brush strokes, mask changes and rotations.
#[derive(Default)]
pub struct Engine {
    /// The fixed portion of each layout in the cache.
    basis: Option<(String, u8, Ecc)>,
    /// Most recently used tables come last. Limit memory during longer searches.
    cache: Vec<(Mode, usize, Table)>,
}

/// A failed layout's fixed squares and one local explanation.
/// This overlay is neither an encoded QR nor proof that another layout cannot fit.
#[derive(Debug, Clone)]
pub struct Guide {
    /// Mask and rotation of the attempted layout.
    pub layout: Layout,
    /// Alphabet chosen for this attempt.
    pub mode: Mode,
    /// Suffix character count, excluding the prefix.
    pub length: usize,
    /// Fixed colors in drawing coordinates. `None` leaves the square undecided.
    pub squares: Vec<Option<bool>>,
    /// Reason this particular attempt failed.
    pub conflict: String,
    /// Required requests that directly disagree with known fixed colors.
    pub blocked: usize,
}

/// Count attempted combinations, including retries, without double counting
/// their masks, rotations or distinct suffix choices.
#[derive(Default)]
struct Coverage {
    /// One bit for each attempted mask.
    masks: u8,
    /// One bit for each attempted rotation.
    rotations: u8,
    /// Alphabet and length pairs that reached at least one solve.
    choices: Vec<(Mode, usize)>,
    /// Actual solve calls, including retries on Improve.
    attempts: usize,
}

impl Coverage {
    /// Only record a combination once the cancellation checks have passed.
    fn record(&mut self, layout: Layout, mode: Mode, length: usize) {
        self.masks |= 1 << layout.mask;
        self.rotations |= 1 << layout.rotation;
        self.attempts += 1;
        if !self.choices.contains(&(mode, length)) {
            self.choices.push((mode, length));
        }
    }

    /// Describe actual coverage, even when a search ends mid-sweep.
    fn summary(&self, pin: Option<Layout>) -> String {
        let layout = if let Some(layout) = pin
            && self.attempts > 0
        {
            format!(
                "Pinned mask {} · {}°",
                layout.mask,
                u16::from(layout.rotation) * 90
            )
        } else {
            let masks = match self.masks.count_ones() {
                8 => "All 8 masks (0–7)".to_owned(),
                1 => format!("1 mask ({})", self.masks.trailing_zeros()),
                n => format!("{n} masks"),
            };
            let rotations = self.rotations.count_ones();
            format!(
                "{masks} · {rotations} rotation{}",
                if rotations == 1 { "" } else { "s" }
            )
        };
        let choices = self.choices.len();
        let attempts = self.attempts;
        format!(
            "{layout} · {choices} suffix {} · {attempts} attempt{}",
            if choices == 1 { "choice" } else { "choices" },
            if attempts == 1 { "" } else { "s" }
        )
    }
}

/// One encoding shape before the mask and whole-grid rotation are chosen.
struct Table {
    /// Per-bit influences and each mask's zero-bit grid.
    model: Model,
    /// One directly controlled square per variable, in unrotated coordinates.
    direct: Vec<usize>,
    /// Whether each unrotated square is independent of the suffix.
    fixed: Vec<bool>,
}

impl Engine {
    /// Retain a bounded set of probes for the current prefix and QR geometry.
    fn table(
        &mut self,
        draft: &Draft,
        mode: Mode,
        len: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<&Table, String> {
        let key = (draft.prefix.clone(), draft.version, draft.ecc);
        if self.basis.as_ref() != Some(&key) {
            self.cache.clear();
            self.basis = Some(key);
        }
        let table = if let Some(index) = self
            .cache
            .iter()
            .position(|(m, n, _)| (*m, *n) == (mode, len))
        {
            self.cache.remove(index)
        } else {
            let model = codec::probe(draft, mode, len, stop)?;
            let mut direct = vec![usize::MAX; model.bits];
            let mut fixed = Vec::with_capacity(model.rows.len());
            for (square, row) in model.rows.iter().enumerate() {
                let count = row.iter().map(|chunk| chunk.count_ones()).sum::<u32>();
                fixed.push(count == 0);
                if count == 1
                    && let Some(bit) = first_one(row)
                {
                    direct[bit] = square;
                }
            }
            if direct.contains(&usize::MAX) {
                return Err("The encoder did not expose every suffix bit.".into());
            }
            // Five positive lengths per alphabet and the prefix-only table.
            if self.cache.len() == 16 {
                self.cache.remove(0);
            }
            (
                mode,
                len,
                Table {
                    model,
                    direct,
                    fixed,
                },
            )
        };
        self.cache.push(table);
        Ok(&self.cache[self.cache.len() - 1].2)
    }

    /// Report verified candidates as soon as they become available.
    ///
    /// A quick search tries two lengths per alphabet. Improve also tries shorter
    /// suffixes and changes the free bits and tie order within the time budget.
    /// A heuristic failure never proves impossibility across all configurations.
    ///
    /// # Errors
    /// Returns an explanation for an invalid draft, encoding mismatch, cancellation
    /// before an initial result, or exhaustion of this search without a valid result.
    pub fn search(
        &mut self,
        draft: &Draft,
        improve: bool,
        cancelled: impl Fn() -> bool,
        emit: impl FnMut(Candidate),
    ) -> Result<String, String> {
        let mut guides = Vec::new();
        self.search_with_guides(draft, improve, cancelled, emit, &mut guides)
            .map_err(
                |message| match guides.iter().min_by_key(|guide| guide.blocked) {
                    Some(guide) => format!(
                        "{}. Example conflict: {}",
                        message.trim_end_matches('.'),
                        guide.conflict
                    ),
                    None => message,
                },
            )
    }

    /// Search as in [`Self::search`], with per-layout guidance on unsuccessful drafts.
    ///
    /// Clears `guides` at entry. If no result was verified, each failed mask and
    /// rotation contributes the attempt with the fewest fixed conflicts. Ties
    /// favor longer suffixes. Results are sorted by mask and then rotation.
    ///
    /// # Errors
    /// Reports invalid input, encoding errors, or no verified result within
    /// the search budget. Each guide describes only its own attempt.
    pub fn search_with_guides(
        &mut self,
        draft: &Draft,
        improve: bool,
        cancelled: impl Fn() -> bool,
        mut emit: impl FnMut(Candidate),
        guides: &mut Vec<Guide>,
    ) -> Result<String, String> {
        guides.clear();
        draft.validate()?;
        let start = Instant::now();
        let stop = || cancelled() || (improve && start.elapsed() >= Duration::from_secs(3));
        let mut modes = Vec::new();
        for mode in [Mode::Numeric, Mode::Alpha, Mode::Byte, Mode::Split] {
            if draft.mode.is_some_and(|wanted| mode != wanted) {
                continue;
            }
            let cap = codec::capacity(draft, mode)?;
            modes.push((mode, cap.min(draft.limit.unwrap_or(cap))));
        }
        let layouts: Vec<_> = if let Some(pin) = draft.layout {
            vec![pin]
        } else {
            (0..8)
                .flat_map(|mask| (0..4).map(move |rotation| Layout { mask, rotation }))
                .collect()
        };
        let mut coverage = Coverage::default();
        let mut failures = Vec::new();
        let mut best = None;
        let mut no_suffix = false;
        let mut seen = Vec::new();
        let rounds = if improve { 24 } else { 2 };
        'sweep: for round in 0..rounds {
            for &(mode, max) in &modes {
                if stop() {
                    break 'sweep;
                }
                let len = match round % 6 {
                    0 => max,
                    1 => max.saturating_sub(1),
                    2 => max.saturating_sub(2),
                    3 => max * 3 / 4,
                    4 => max / 2,
                    _ => 0,
                };
                if len == 0 {
                    if no_suffix {
                        continue;
                    }
                    no_suffix = true;
                }
                let variant = round / 6;
                if seen.contains(&(mode, len, variant)) {
                    continue;
                }
                seen.push((mode, len, variant));
                let table = match self.table(draft, mode, len, &stop) {
                    Ok(t) => t,
                    Err(_) if stop() => break 'sweep,
                    Err(e) => return Err(e),
                };
                let mut emitted = 0;
                for &layout in &layouts {
                    if stop() {
                        break 'sweep;
                    }
                    coverage.record(layout, mode, len);
                    let mut rng = Noise(42 + variant as u64 * 997);
                    let requests = Requests::new(draft, layout, table, &mut rng);
                    let (values, relaxed) = match requests.solve(table, &mut rng, false) {
                        Ok(values) => (values, false),
                        Err(_) if draft.art_budget > 0 => {
                            (requests.solve(table, &mut rng, true)?, true)
                        }
                        Err(reason) => {
                            if best.is_none() {
                                requests.record_failure(table, mode, len, reason, &mut failures);
                            }
                            continue;
                        }
                    };
                    let (solution, grid) = table.verify(draft, layout, mode, &values)?;
                    let mut candidate = match Candidate::from_grid(draft, solution, grid) {
                        Ok(candidate) => candidate,
                        Err(reason) if relaxed => {
                            if best.is_none() {
                                let conflict = format!(
                                    "At mask {}, {}°, {reason}",
                                    layout.mask,
                                    u16::from(layout.rotation) * 90
                                );
                                requests.record_failure(table, mode, len, conflict, &mut failures);
                            }
                            continue;
                        }
                        Err(error) => return Err(error),
                    };
                    if round == 0
                        || emitted < 3
                        || best.is_none_or(|score: Score| candidate.score < score)
                    {
                        candidate.fixed = vec![false; draft.cells.len()];
                        for (i, &is_fixed) in table.fixed.iter().enumerate() {
                            candidate.fixed[codec::rotated(i, draft.size(), layout.rotation)] =
                                is_fixed;
                        }
                        best =
                            Some(best.map_or(candidate.score, |score| score.min(candidate.score)));
                        emit(candidate);
                        emitted += 1;
                    }
                }
            }
        }
        let mut summary = coverage.summary(draft.layout);
        if modes.iter().all(|&(_, max)| max == 0) {
            summary.push_str(" · Prefix only, no suffix.");
        }
        if best.is_none() {
            failures.sort_by_key(|g| (g.layout.mask, g.layout.rotation));
            *guides = failures;
            let message = if stop() {
                "Search stopped before finding a verified result."
            } else {
                "No match found."
            };
            return Err(format!("{message} {summary}"));
        }
        if stop() {
            summary.push_str(" · Search stopped.");
        }
        Ok(summary)
    }
}

impl Table {
    /// Compare the full prediction with a fresh encoding before applying any artwork.
    fn verify(
        &self,
        draft: &Draft,
        layout: Layout,
        mode: Mode,
        values: &[u16],
    ) -> Result<(Solution, Vec<bool>), String> {
        let solution = Solution {
            mode,
            suffix: self.model.suffix(values)?,
            layout,
        };
        let grid = codec::encode(draft, &solution)?;
        let packed = pack(&self.model, values);
        for (i, row) in self.model.rows.iter().enumerate() {
            let expected = self.model.baselines[usize::from(layout.mask)][i] ^ dot(row, &packed);
            if grid[codec::rotated(i, draft.size(), layout.rotation)] != expected {
                return Err("Search prediction differs from a fresh QR encoding.".into());
            }
        }
        Ok((solution, grid))
    }
}

/// A drawing in unrotated coordinates, with the baseline XOR removed.
struct Requests {
    /// Raw equations indexed by square and grouped by priority.
    rows: Vec<(usize, bool, Priority)>,
    /// Each square's desired XOR result, including direct data requests.
    cells: Vec<Cell>,
    /// Layout used for diagnostics.
    layout: Layout,
    /// Width for coordinates in the user's drawing.
    size: usize,
}

impl Requests {
    /// Shuffle ties so retries explore different compatible subsets of requests.
    fn new(draft: &Draft, layout: Layout, table: &Table, rng: &mut Noise) -> Self {
        let size = draft.size();
        let mut cells = vec![Cell::Free; draft.cells.len()];
        let mut rows = Vec::new();
        for (i, &base) in table.model.baselines[usize::from(layout.mask)]
            .iter()
            .enumerate()
        {
            let final_index = codec::rotated(i, size, layout.rotation);
            if let Cell::Paint { dark, priority } = draft.cells[final_index] {
                cells[i] = Cell::Paint {
                    dark: dark ^ base,
                    priority,
                };
                rows.push((i, dark ^ base, priority));
            }
        }
        for end in (1..rows.len()).rev() {
            rows.swap(end, rng.index(end + 1));
        }
        rows.sort_by_key(|r| r.2);
        Self {
            rows,
            cells,
            layout,
            size,
        }
    }

    /// Report a specific layout's obstacle in the user's coordinate system.
    fn conflict(&self, i: usize, reason: &str) -> String {
        let pos = codec::rotated(i, self.size, self.layout.rotation);
        format!(
            "At mask {}, {}°, ({}, {}) {reason}.",
            self.layout.mask,
            u16::from(self.layout.rotation) * 90,
            pos % self.size,
            pos / self.size
        )
    }

    /// Keep a single representative for each mask and rotation. An XOR request
    /// of true asks to flip the baseline, which a fixed row cannot do.
    fn record_failure(
        &self,
        table: &Table,
        mode: Mode,
        length: usize,
        conflict: String,
        failures: &mut Vec<Guide>,
    ) {
        let blocked = self
            .rows
            .iter()
            .filter(|&&(i, flip, priority)| {
                priority == Priority::Required && flip && table.fixed[i]
            })
            .count();
        let earlier = failures.iter_mut().find(|g| g.layout == self.layout);
        if earlier
            .as_ref()
            .is_some_and(|g| g.blocked < blocked || (g.blocked == blocked && g.length >= length))
        {
            return;
        }
        let mut squares = vec![None; table.fixed.len()];
        let baseline = &table.model.baselines[usize::from(self.layout.mask)];
        for (i, &fixed) in table.fixed.iter().enumerate() {
            if fixed {
                let pos = codec::rotated(i, self.size, self.layout.rotation);
                squares[pos] = Some(baseline[i]);
            }
        }
        let guide = Guide {
            layout: self.layout,
            mode,
            length,
            squares,
            conflict,
            blocked,
        };
        if let Some(previous) = earlier {
            *previous = guide;
        } else {
            failures.push(guide);
        }
    }

    /// Fit the full linear model first, then reserve legal bit patterns as needed.
    /// A relaxed retry keeps Required ahead of both other priorities. The artwork
    /// check must still cover every missed Required square within its block budget.
    fn solve(&self, table: &Table, rng: &mut Noise, relaxed: bool) -> Result<Vec<u16>, String> {
        let m = &table.model;
        if !relaxed {
            for &(i, dark, priority) in &self.rows {
                if priority == Priority::Required && dark && table.fixed[i] {
                    return Err(self.conflict(i, "conflicts with a fixed square"));
                }
            }
        }
        if m.words.is_empty() {
            return Ok(Vec::new());
        }
        if m.words.len() == 1 {
            return self.exhaustive(m, relaxed);
        }
        let mut seed = Vec::with_capacity(m.words.len());
        for word in &m.words {
            let indices = &table.direct[word.offset..word.offset + word.width];
            let mut masks = [0u16; 3];
            let mut wanted = 0;
            for (j, &index) in indices.iter().enumerate() {
                if let Cell::Paint { dark, priority } = self.cells[index] {
                    let bit = 1 << (word.width - 1 - j);
                    masks[priority as usize] |= bit;
                    if dark {
                        wanted |= bit;
                    }
                }
            }
            let start = rng.index(word.allowed.len());
            let mut best = None;
            for j in 0..word.allowed.len() {
                let value = word.allowed[(j + start) % word.allowed.len()];
                let diff = value ^ wanted;
                if !relaxed && diff & masks[0] != 0 {
                    continue;
                }
                let cost = masks.map(|mask| (diff & mask).count_ones());
                if best.is_none_or(|(before, _)| cost < before) {
                    best = Some((cost, value));
                }
                if cost == [0; 3] {
                    break;
                }
            }
            let Some((_, value)) = best else {
                let i = indices
                    .iter()
                    .find(|&&i| {
                        matches!(
                            self.cells[i],
                            Cell::Paint {
                                priority: Priority::Required,
                                ..
                            }
                        )
                    })
                    .copied()
                    .unwrap_or(indices[0]);
                return Err(self.conflict(i, "belongs to a group with no legal character match"));
            };
            seed.push(value);
        }
        if self.rows.is_empty() {
            return Ok(seed);
        }
        let base = pack(m, &seed);
        let mut movable = vec![u64::MAX; base.len()];
        for round in 0..=3 {
            let mut basis = Basis::new(m.bits);
            for &(i, want, priority) in &self.rows {
                let raw = &m.rows[i];
                let row = raw.iter().zip(&movable).map(|(r, f)| r & f).collect();
                if !basis.add(row, want ^ dot(raw, &base))
                    && priority == Priority::Required
                    && !relaxed
                {
                    return Err(self.conflict(
                        i,
                        if round == 0 {
                            "conflicts with other required squares"
                        } else {
                            "could not be fitted during character repair"
                        },
                    ));
                }
            }
            let delta = basis.assignment();
            let mut result = Vec::with_capacity(seed.len());
            let mut valid = true;
            for (word, &origin) in m.words.iter().zip(&seed) {
                let value = origin ^ read(&delta, word);
                result.push(value);
                let legal = word.allowed.binary_search(&value).is_ok();
                valid &= legal;
                if !legal || round == 2 {
                    reserve(word, origin, &mut movable);
                }
            }
            if valid {
                return Ok(result);
            }
        }
        Err("Could not fit legal suffix characters.".into())
    }

    /// For one word, compare every legal value with every scored request.
    fn exhaustive(&self, m: &Model, relaxed: bool) -> Result<Vec<u16>, String> {
        let w = &m.words[0];
        let mut best = None;
        // If every legal value fails, the last surviving value identifies
        // the required request that rules out all remaining possibilities.
        let mut last_rejection = 0;
        for &value in w.allowed {
            let packed = u64::from(value.reverse_bits() >> (16 - w.width));
            let mut cost = [0usize; 3];
            let mut valid = true;
            for (position, &(i, want, priority)) in self.rows.iter().enumerate() {
                if (packed & m.rows[i][0]).count_ones().is_multiple_of(2) == want {
                    if priority == Priority::Required && !relaxed {
                        last_rejection = last_rejection.max(position);
                        valid = false;
                        break;
                    }
                    cost[priority as usize] += 1;
                }
            }
            if valid && best.is_none_or(|(prior, _)| cost < prior) {
                best = Some((cost, value));
            }
            if valid && cost == [0; 3] {
                break;
            }
        }
        best.map(|(_, value)| vec![value]).ok_or_else(|| {
            self.conflict(
                self.rows[last_rejection].0,
                "leaves no legal value with the other required squares",
            )
        })
    }
}

/// Keep a subset of one word's bits free where *every* combination is legal.
/// Start with a legal value close to the requested direct data squares. Each
/// newly freed bit doubles the set of possible words, so this loop visits
/// at most 2048 distinct values for an eleven-bit word.
fn reserve(word: &Word, seed: u16, movable: &mut [u64]) {
    let mut free = 0u16;
    for bit in 0..word.width {
        let choose = 1 << bit;
        let mut subset = free;
        loop {
            if word
                .allowed
                .binary_search(&(seed ^ choose ^ subset))
                .is_err()
            {
                let var = word.offset + word.width - 1 - bit;
                movable[var / 64] &= !(1 << (var % 64));
                break;
            }
            if subset == 0 {
                free |= choose;
                break;
            }
            subset = (subset - 1) & free;
        }
    }
}

/// Convert legal word values to the encoder's most-significant-bit-first order.
fn pack(m: &Model, values: &[u16]) -> Vec<u64> {
    let mut bits = vec![0; m.bits.div_ceil(64)];
    for (w, &v) in m.words.iter().zip(values) {
        for j in 0..w.width {
            let bit = w.offset + j;
            bits[bit / 64] |= u64::from((v >> (w.width - 1 - j)) & 1) << (bit % 64);
        }
    }
    bits
}

/// Read one word from a packed assignment, even across a machine word boundary.
fn read(bits: &[u64], w: &Word) -> u16 {
    (w.offset..w.offset + w.width).fold(0, |value, i| {
        (value << 1) | ((bits[i / 64] >> (i % 64)) & 1) as u16
    })
}

/// Evaluate one XOR equation on a packed bit vector.
fn dot(row: &[u64], bits: &[u64]) -> bool {
    row.iter()
        .zip(bits)
        .fold(0, |result, (a, b)| result ^ (a & b))
        .count_ones()
        % 2
        != 0
}

/// First variable that could serve as the pivot of a row.
fn first_one(coefficients: &[u64]) -> Option<usize> {
    coefficients
        .iter()
        .enumerate()
        .find_map(|(i, &chunk)| (chunk != 0).then(|| i * 64 + chunk.trailing_zeros() as usize))
}

/// Independent equations with distinct leading variables.
struct Basis {
    /// A pivot stores the equation that determines this variable.
    pivots: Vec<Option<(Vec<u64>, bool)>>,
}

impl Basis {
    /// Begin with no restrictions on any suffix bit.
    fn new(bits: usize) -> Self {
        Self {
            pivots: vec![None; bits],
        }
    }

    /// Insert an equation only if consistent with all higher-ranked requests.
    fn add(&mut self, mut row: Vec<u64>, mut rhs: bool) -> bool {
        while let Some(j) = first_one(&row) {
            let Some((old, value)) = &self.pivots[j] else {
                self.pivots[j] = Some((row, rhs));
                return true;
            };
            for (a, b) in row[j / 64..].iter_mut().zip(&old[j / 64..]) {
                *a ^= *b;
            }
            rhs ^= value;
        }
        !rhs
    }

    /// Solve from the last variable back, leaving unused bits at the legal seed.
    fn assignment(&self) -> Vec<u64> {
        let mut delta = vec![0; self.pivots.len().div_ceil(64)];
        for (j, pivot) in self.pivots.iter().enumerate().rev() {
            if let Some((row, rhs)) = pivot
                && dot(row, &delta) != *rhs
            {
                delta[j / 64] |= 1 << (j % 64);
            }
        }
        delta
    }
}

/// Deterministic variation for choosing free values and tie orders.
struct Noise(
    /// Nonzero state for the xorshift sequence.
    u64,
);

impl Noise {
    /// Select an index from a nonempty domain.
    fn index(&mut self, len: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize % len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keep layout selection deterministic when comparing suffixes.
    fn pinned(mode: Mode, limit: usize) -> Draft {
        Draft {
            prefix: "https://e.test/GO/".into(),
            version: 4,
            mode: Some(mode),
            limit: Some(limit),
            layout: Some(Layout {
                mask: 5,
                rotation: 2,
            }),
            cells: vec![Cell::Free; 33 * 33],
            ..Draft::default()
        }
    }

    /// Recover all required squares of a legal QR, regardless of suffix alphabet.
    #[test]
    fn reconstruct_exact_grids() {
        let mut engine = Engine::default();
        for (mode, suffix) in [
            (Mode::Numeric, "99800142"),
            (Mode::Alpha, "A-3Z.81"),
            (Mode::Byte, "a.Z-3_B~"),
        ] {
            let mut draft = pinned(mode, suffix.len());
            let solution = Solution {
                suffix: suffix.into(),
                mode,
                layout: draft.layout.unwrap(),
            };
            let grid = codec::encode(&draft, &solution).unwrap();
            draft.cells = grid
                .iter()
                .map(|&dark| Cell::Paint {
                    dark,
                    priority: Priority::Required,
                })
                .collect();
            let mut found = Vec::new();
            engine
                .search(&draft, false, || false, |c| found.push(c))
                .unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].solution, solution);
            assert_eq!(found[0].grid, grid);
        }
    }

    /// A hard conflict on a protected square never returns an approximate result.
    #[test]
    fn impossible_required_corner() {
        let mut draft = pinned(Mode::Numeric, 9);
        let size = draft.size();
        draft.cells[size * size - 1] = Cell::Paint {
            dark: false,
            priority: Priority::Required,
        };
        let err = Engine::default()
            .search(&draft, false, || false, |_| panic!("conflict exported"))
            .unwrap_err();
        assert!(err.contains("(32, 32)") && err.contains("fixed square"));
    }

    /// Rotation places the first two codewords at the top left of this single-block QR.
    /// Prefix-only requests can spend the allowance, but never alter the encoding.
    #[test]
    fn prefix_only_art_budget() {
        let mut draft = pinned(Mode::Numeric, 0);
        let solution = Solution {
            mode: Mode::Numeric,
            suffix: String::new(),
            layout: draft.layout.unwrap(),
        };
        let grid = codec::encode(&draft, &solution).unwrap();
        let mut engine = Engine::default();
        for i in [0, 4 * draft.size()] {
            draft.cells[i] = Cell::Paint {
                dark: !grid[i],
                priority: Priority::Required,
            };
            let err = engine
                .search(&draft, false, || false, |_| panic!())
                .unwrap_err();
            assert!(err.contains(if i == 0 { "fixed square" } else { "block 1" }));
            draft.art_budget += 1;
            let mut results = Vec::new();
            engine
                .search(&draft, false, || false, |c| results.push(c))
                .unwrap();
            assert_eq!(results.len(), 1);
            let candidate = &results[0];
            assert_eq!(candidate.solution, solution);
            assert_eq!(candidate.grid, grid);
            assert!(candidate.fixed[i]);
            assert_ne!(candidate.display()[i], grid[i]);
            assert_eq!(candidate.score.spent, usize::from(draft.art_budget));
        }
    }

    /// Request the impossible ten-bit decimal group 1023. Both the single-word
    /// exhaustive solver and multiword repair must still return legal text.
    #[test]
    fn art_covers_one_impossible_digit_group() {
        for len in [3, 6] {
            let mut draft = pinned(Mode::Numeric, len);
            draft.art_budget = 1;
            let mut engine = Engine::default();
            let table = engine.table(&draft, Mode::Numeric, len, &|| false).unwrap();
            let layout = draft.layout.unwrap();
            let baseline = &table.model.baselines[usize::from(layout.mask)];
            let n = draft.size();
            for &index in &table.direct[..10] {
                draft.cells[codec::rotated(index, n, layout.rotation)] = Cell::Paint {
                    dark: !baseline[index],
                    priority: Priority::Required,
                };
            }
            let mut results = Vec::new();
            engine
                .search(&draft, false, || false, |c| results.push(c))
                .unwrap();
            let candidate = results
                .iter()
                .find(|c| c.solution.suffix.len() == len)
                .unwrap();
            assert_eq!(candidate.score.changes, 1);
            assert_eq!(
                candidate.grid,
                codec::encode(&draft, &candidate.solution).unwrap()
            );
            for (i, cell) in draft.cells.iter().enumerate() {
                if let Cell::Paint { dark, .. } = cell {
                    assert_eq!(candidate.display()[i], *dark);
                }
            }
        }
    }

    /// A protected finder still rejects its layout. Later rotations may succeed.
    #[test]
    fn art_skips_protected_layouts() {
        let mut draft = pinned(Mode::Numeric, 0);
        draft.art_budget = 1;
        let corner = draft.cells.len() - 1;
        draft.cells[corner] = Cell::Paint {
            dark: false,
            priority: Priority::Required,
        };
        let mut engine = Engine::default();
        let err = engine
            .search(&draft, false, || false, |_| panic!())
            .unwrap_err();
        assert!(err.contains("protected") && err.contains("(32, 32)"));
        draft.layout = None;
        let mut found = Vec::new();
        engine
            .search(&draft, false, || false, |c| found.push(c))
            .unwrap();
        assert_eq!(found.len(), 8);
        assert!(
            found
                .iter()
                .all(|c| c.solution.layout.rotation == 0 && !c.display()[corner])
        );
    }

    /// For three digits use the actual encoder on all 1,000 assignments as a control.
    #[test]
    fn single_group_optimum_matches_plain_encoder() {
        let mut draft = pinned(Mode::Numeric, 3);
        for (i, cell) in draft.cells.iter_mut().enumerate() {
            *cell = Cell::Paint {
                dark: i % 3 == 1,
                priority: if i % 11 == 0 {
                    Priority::High
                } else {
                    Priority::Preferred
                },
            };
        }
        let mut scores = Vec::new();
        let mut engine = Engine::default();
        engine
            .search(
                &draft,
                false,
                || false,
                |c| {
                    if c.solution.suffix.len() == 3 {
                        scores.push((c.score.high, c.score.preferred));
                    }
                },
            )
            .unwrap();
        let optimal = (0..1000)
            .map(|i| {
                let s = Solution {
                    mode: Mode::Numeric,
                    suffix: format!("{i:03}"),
                    layout: draft.layout.unwrap(),
                };
                let score = Candidate::verify(&draft, s).unwrap().score;
                (score.high, score.preferred)
            })
            .min()
            .unwrap();
        assert_eq!(scores, vec![optimal]);
    }

    /// A new brush stroke reuses probes. An ECC change invalidates them.
    #[test]
    fn cache_and_prefix_only() {
        let mut draft = pinned(Mode::Byte, 0);
        let mut engine = Engine::default();
        let first = {
            let mut out = None;
            engine
                .search(&draft, false, || false, |c| out = Some(c))
                .unwrap();
            out.unwrap()
        };
        assert!(first.solution.suffix.is_empty());
        assert!(first.fixed.iter().all(|&v| v));
        let probe = engine.cache[0].2.model.rows.as_ptr();
        draft.cells[10] = Cell::Paint {
            dark: !first.grid[10],
            priority: Priority::High,
        };
        engine
            .search(&draft, false, || false, |c| assert_eq!(c.score.high, 1))
            .unwrap();
        assert_eq!(probe, engine.cache[0].2.model.rows.as_ptr());
        draft.ecc = Ecc::H;
        engine
            .search(&draft, false, || false, |c| assert_ne!(c.grid, first.grid))
            .unwrap();
        assert_eq!(engine.cache.len(), 1);
    }

    /// Stop at a candidate boundary while keeping the already published result.
    #[test]
    fn cancellation_after_first_result() {
        let draft = Draft {
            layout: None,
            ..pinned(Mode::Alpha, 17)
        };
        let count = std::cell::Cell::new(0);
        let summary = Engine::default()
            .search(
                &draft,
                true,
                || count.get() > 0,
                |c| {
                    assert_eq!(c.solution.suffix.len(), 17);
                    count.set(count.get() + 1);
                },
            )
            .unwrap();
        assert_eq!(count.get(), 1);
        assert!(summary.contains("1 mask (0) · 1 rotation · 1 suffix choice · 1 attempt"));
        assert!(summary.contains("stopped"));
    }

    /// Even an unsuccessful artwork attempt must surface a faulty prediction.
    #[test]
    fn art_cannot_hide_a_bad_prediction() {
        let mut draft = pinned(Mode::Numeric, 0);
        draft.art_budget = 1;
        let last = draft.cells.len() - 1;
        draft.cells[last] = Cell::Paint {
            dark: false,
            priority: Priority::Required,
        };
        let mut engine = Engine::default();
        engine.table(&draft, Mode::Numeric, 0, &|| false).unwrap();
        let mask = usize::from(draft.layout.unwrap().mask);
        engine.cache[0].2.model.baselines[mask][1] ^= true;
        let err = engine
            .search(&draft, false, || false, |_| panic!())
            .unwrap_err();
        assert!(err.contains("prediction differs"));
    }

    /// The same impossible drawing must report every orientation. For each
    /// returned guide, compare its fixed colors with every ordinary one-digit QR.
    #[test]
    fn browse_all_masks_after_failure() {
        let mut draft = Draft {
            layout: None,
            ..pinned(Mode::Numeric, 1)
        };
        let n = draft.size();
        let corners = [0, n - 1, n * (n - 1), n * n - 1];
        for i in corners {
            draft.cells[i] = Cell::Paint {
                dark: false,
                priority: Priority::Required,
            };
        }
        let mut engine = Engine::default();
        let mut guides = Vec::new();
        let err = engine
            .search_with_guides(
                &draft,
                false,
                || false,
                |_| panic!("conflict exported"),
                &mut guides,
            )
            .unwrap_err();
        assert_eq!(
            err,
            "No match found. All 8 masks (0–7) · 4 rotations · 2 suffix choices · 64 attempts"
        );
        assert_eq!(guides.len(), 32);
        for (slot, g) in guides.iter().enumerate() {
            assert_eq!(
                (g.layout.mask, g.layout.rotation),
                ((slot / 4) as u8, (slot % 4) as u8)
            );
            assert_eq!(g.mode, Mode::Numeric);
            assert!(g.conflict.contains(&format!(
                "At mask {}, {}°",
                g.layout.mask,
                u16::from(g.layout.rotation) * 90
            )));
            assert!(g.conflict.contains("fixed square"));
            assert_eq!(
                g.blocked,
                corners
                    .iter()
                    .filter(|&&i| g.squares[i] == Some(true))
                    .count()
            );
            assert!(g.blocked >= 3);
            let grids: Vec<_> = (0..10)
                .map(|digit| {
                    let suffix = if g.length == 0 {
                        String::new()
                    } else {
                        digit.to_string()
                    };
                    codec::encode(
                        &draft,
                        &Solution {
                            mode: g.mode,
                            suffix,
                            layout: g.layout,
                        },
                    )
                    .unwrap()
                })
                .collect();
            for (i, &fixed) in g.squares.iter().enumerate() {
                let first = grids[0][i];
                assert_eq!(
                    fixed,
                    grids.iter().all(|grid| grid[i] == first).then_some(first)
                );
            }
        }
        // The same vector must not retain stale guidance from the previous run.
        draft.mode = None;
        draft.limit = Some(4);
        draft.cells.fill(Cell::Free);
        let summary = engine
            .search_with_guides(&draft, false, || false, |_| {}, &mut guides)
            .unwrap();
        assert_eq!(
            summary,
            "All 8 masks (0–7) · 4 rotations · 8 suffix choices · 256 attempts"
        );
        assert!(guides.is_empty());
    }

    /// Prefer fewer fixed conflicts over a long suffix. Only required colors
    /// count. A preferred disagreement on another finder is harmless.
    #[test]
    fn pinned_guide_prefers_fewer_conflicts_then_longer_suffix() {
        let mut draft = pinned(Mode::Numeric, 9);
        let mut engine = Engine::default();
        let last = draft.cells.len() - 1;
        draft.cells[last] = Cell::Paint {
            dark: false,
            priority: Priority::Required,
        };
        draft.cells[last - 1] = Cell::Paint {
            dark: false,
            priority: Priority::Preferred,
        };
        let mut guides = Vec::new();
        let err = engine
            .search_with_guides(
                &draft,
                false,
                || false,
                |_| panic!("conflict exported"),
                &mut guides,
            )
            .unwrap_err();
        assert_eq!(
            err,
            "No match found. Pinned mask 5 · 180° · 2 suffix choices · 2 attempts"
        );
        assert_eq!(guides.len(), 1);
        let g = &guides[0];
        assert_eq!((g.length, g.blocked), (9, 1));
        assert!(g.conflict.contains("(32, 32)"));
        let shorter = codec::encode(
            &draft,
            &Solution {
                mode: g.mode,
                layout: g.layout,
                suffix: "0".repeat(8),
            },
        )
        .unwrap();
        let changed = g
            .squares
            .iter()
            .enumerate()
            .find(|(i, square)| square.is_some_and(|dark| dark != shorter[*i]))
            .unwrap()
            .0;
        draft.cells[changed] = Cell::Paint {
            dark: shorter[changed],
            priority: Priority::Required,
        };
        engine
            .search_with_guides(
                &draft,
                false,
                || false,
                |_| panic!("conflict exported"),
                &mut guides,
            )
            .unwrap_err();
        assert_eq!(guides.len(), 1);
        assert_eq!((guides[0].length, guides[0].blocked), (8, 1));
        draft.prefix.clear();
        assert!(
            engine
                .search_with_guides(&draft, false, || false, |_| {}, &mut guides)
                .is_err()
        );
        assert!(guides.is_empty());
    }

    /// Retry seeds change an assignment, not which suffix lengths were covered.
    #[test]
    fn improve_counts_distinct_suffix_choices() {
        let mut draft = pinned(Mode::Numeric, 3);
        let mut engine = Engine::default();
        let summary = engine.search(&draft, true, || false, |_| {}).unwrap();
        assert_eq!(
            summary,
            "Pinned mask 5 · 180° · 4 suffix choices · 13 attempts"
        );
        draft.limit = Some(0);
        let prefix = engine.search(&draft, true, || false, |_| {}).unwrap();
        assert_eq!(
            prefix,
            "Pinned mask 5 · 180° · 1 suffix choice · 1 attempt · Prefix only, no suffix."
        );
    }
}
