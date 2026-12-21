//! QRayon keeps the editable drawing separate from every encoded QR candidate.
pub mod codec;
mod correction;
pub use correction::Artwork;
pub mod files;
pub mod search;

use serde::{Deserialize, Serialize};

/// QR error correction. The encoder must use exactly the chosen level.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Ecc {
    /// Low.
    L,
    /// Medium.
    M,
    /// Quartile.
    Q,
    /// High.
    H,
}

/// Encoding of the variable suffix.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Mode {
    /// Decimal groups.
    Numeric,
    /// QR alphanumeric subset.
    Alpha,
    /// Case-sensitive unreserved ASCII.
    Byte,
    /// Uppercase QR text followed by a decimal segment.
    Split,
}

/// A frozen mask and orientation. Rotations apply to the QR, never the painting.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Layout {
    /// Data mask, 0 through 7.
    pub mask: u8,
    /// Clockwise quarter turns.
    pub rotation: u8,
}

/// User priorities, in decreasing order of importance.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Priority {
    /// Reject any candidate with a mismatch.
    Required,
    /// First visual objective.
    High,
    /// Second visual objective.
    Preferred,
}

/// White paint is distinct from an erased square.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Cell {
    /// Either color is equally acceptable.
    Free,
    /// An explicit color request.
    Paint {
        /// True for black.
        dark: bool,
        /// Strength of this request.
        priority: Priority,
    },
}

/// User intent, independent of the selected preview.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Draft {
    /// Exact HTTP(S) prefix, including the user's separator.
    pub prefix: String,
    /// QR version, from 1 through 10.
    pub version: u8,
    /// Exact correction level.
    pub ecc: Ecc,
    /// Maximum deliberate byte errors per block. Zero keeps every encoded bit intact.
    #[serde(default)]
    pub art_budget: u8,
    /// Optional suffix mode restriction.
    pub mode: Option<Mode>,
    /// Maximum suffix characters, including zero to disable appending.
    pub limit: Option<usize>,
    /// An optional pinned layout.
    pub layout: Option<Layout>,
    /// Row-major painting, without the border.
    pub cells: Vec<Cell>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            prefix: "https://example.org/".into(),
            version: 6,
            ecc: Ecc::L,
            art_budget: 0,
            mode: None,
            limit: None,
            layout: None,
            cells: vec![Cell::Free; 41 * 41],
        }
    }
}

impl Draft {
    /// Width of the unbordered square in modules.
    pub fn size(&self) -> usize {
        17 + 4 * usize::from(self.version)
    }

    /// Validate persisted drawing data, allowing unfinished text while editing.
    ///
    /// # Errors
    /// Returns an error for an unsupported grid, malformed layout or invalid size.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=10).contains(&self.version) || self.cells.len() != self.size().pow(2) {
            return Err("Choose a QR version from 1 through 10 with a matching drawing.".into());
        }
        if usize::from(self.art_budget) > self.correction_capacity().1 {
            return Err(
                "The artwork allowance exceeds the correction capacity of this grid.".into(),
            );
        }
        if self.layout.is_some_and(|l| l.rotation > 3 || l.mask > 7) {
            return Err("The selected mask or rotation is invalid.".into());
        }
        if self.prefix.len() > 8192 {
            return Err("The URL prefix is too long.".into());
        }
        Ok(())
    }
}

/// Reproducible instructions for the conventional encoder.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Solution {
    /// Exact suffix including any leading zeros.
    pub suffix: String,
    /// QR mode of the suffix.
    pub mode: Mode,
    /// QR mask and orientation.
    pub layout: Layout,
}

/// Lexicographic order. One high-priority match beats any number of preferred matches.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Score {
    /// Misses at high priority.
    pub high: usize,
    /// Misses at preferred priority.
    pub preferred: usize,
    /// Most changes in a single correction block, in bytes.
    pub peak: usize,
    /// Total changed bytes across all blocks.
    pub spent: usize,
    /// Number of individual squares changed for the artwork.
    pub changes: usize,
    /// Penalty for long runs and uneven density.
    pub appearance: usize,
    /// Shorter suffix wins the final tie.
    pub length: usize,
}

/// An ordinary encoding accepted against one particular draft.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Candidate {
    /// Instructions to replay this result.
    pub solution: Solution,
    /// Exact conventional encoding after rotation.
    pub grid: Vec<bool>,
    /// Optional rendering that uses some of the correction capacity.
    pub artwork: Option<Artwork>,
    /// Measured cost of the rendered picture in ascending order.
    pub score: Score,
    /// Cells independent of the suffix for this encoding, if measured.
    pub fixed: Vec<bool>,
}

impl Candidate {
    /// Recompute every module from the literal URL and frozen configuration.
    ///
    /// # Errors
    /// Rejects invalid inputs and any mismatch on a required square.
    pub fn verify(draft: &Draft, solution: Solution) -> Result<Self, String> {
        draft.validate()?;
        let grid = codec::encode(draft, &solution)?;
        Self::from_grid(draft, solution, grid)
    }

    /// Score the displayed QR after checking a fresh conventional encoding.
    ///
    /// # Errors
    /// Rejects a grid of the wrong size or Required paint that the budget cannot satisfy.
    pub(crate) fn from_grid(
        draft: &Draft,
        solution: Solution,
        grid: Vec<bool>,
    ) -> Result<Self, String> {
        let n = draft.size();
        if grid.len() != draft.cells.len() {
            return Err("Unexpected QR dimensions.".into());
        }
        let artwork = correction::render(draft, solution.layout, &grid)?;
        let displayed = artwork
            .as_ref()
            .map_or(grid.as_slice(), |a| a.grid.as_slice());
        let mut score = Score {
            length: solution.suffix.len(),
            ..Score::default()
        };
        if let Some(art) = &artwork {
            score.peak = art.used.iter().copied().max().unwrap_or_default();
            score.spent = art.used.iter().sum();
            score.changes = art.changes;
        }
        for (i, (&cell, &actual)) in draft.cells.iter().zip(displayed).enumerate() {
            if let Cell::Paint { dark, priority } = cell
                && dark != actual
            {
                match priority {
                    Priority::Required => {
                        if draft.art_budget > 0 {
                            return Err(format!(
                                "Required square ({}, {}) is protected and cannot use error correction.",
                                i % n,
                                i / n
                            ));
                        }
                        return Err(format!(
                            "Required square ({}, {}) does not match.",
                            i % n,
                            i / n
                        ));
                    }
                    Priority::High => score.high += 1,
                    Priority::Preferred => score.preferred += 1,
                }
            }
        }
        score.appearance = appearance(displayed, n);
        Ok(Self {
            solution,
            grid,
            artwork,
            score,
            fixed: Vec::new(),
        })
    }
    /// The exact grid for the preview, PNG, SVG and scanner test.
    pub fn display(&self) -> &[bool] {
        self.artwork.as_ref().map_or(&self.grid, |a| &a.grid)
    }

    /// Complete text expected from a scanner.
    pub fn url(&self, draft: &Draft) -> String {
        format!("{}{}", draft.prefix, self.solution.suffix)
    }
}

/// Prefer short runs and a balanced grid after meeting the painting objectives.
fn appearance(grid: &[bool], n: usize) -> usize {
    let mut penalty = (2 * grid.iter().filter(|b| **b).count()).abs_diff(grid.len()) / 2;
    for i in 0..n {
        for (start, stride) in [(i * n, 1), (i, n)] {
            let mut run = 1;
            for j in 1..n {
                let k = start + j * stride;
                run = if grid[k] == grid[k - stride] {
                    run + 1
                } else {
                    1
                };
                if run >= 5 {
                    penalty += run - 4;
                }
            }
        }
    }
    penalty
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With no priorities, only the appearance tie breaker matters.
    #[test]
    fn priority_beats_background() {
        assert!(
            Score {
                preferred: 1000,
                appearance: 5000,
                ..Score::default()
            } < Score {
                high: 1,
                ..Score::default()
            }
        );
    }
}
