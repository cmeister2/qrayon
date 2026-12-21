//! Optional artwork on a separately verified QR. One changed byte uses one correction
//! in its own Reed–Solomon block, regardless of how many bits in that byte change.
mod map;

use crate::{Cell, Draft, Layout, Priority};
use std::cmp::Reverse;

/// A rendering derived solely from the original encoding and the current painting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artwork {
    /// Display and export squares, in drawing coordinates.
    pub grid: Vec<bool>,
    /// Number of distinct changed bytes in each correction block.
    pub used: Vec<usize>,
    /// Number of painted squares changed across all blocks.
    pub changes: usize,
}

impl Draft {
    /// Number of blocks and the maximum number of unknown byte errors per block.
    /// Invalid QR versions have no capacity.
    pub fn correction_capacity(&self) -> (usize, usize) {
        map::parameters(self.version, self.ecc).unwrap_or_default()
    }

    /// Reduce the allowance if a smaller grid or different level has less capacity.
    pub fn clamp_budget(&mut self) {
        self.art_budget = self.art_budget.min(self.correction_capacity().1 as u8);
    }
}

/// Spend the minimum number of bytes needed for the best match to this encoding.
/// All mismatched bits in a chosen byte can be corrected for the same cost.
/// With independent limits per block, sorting by benefit gives the best subset.
///
/// # Errors
/// Returns an error if a block cannot fit all its mandatory changes, or the
/// encoder layout cannot be mapped. The caller checks protected squares too.
pub(crate) fn render(
    draft: &Draft,
    layout: Layout,
    base: &[bool],
) -> Result<Option<Artwork>, String> {
    let limit = usize::from(draft.art_budget);
    if limit == 0 {
        return Ok(None);
    }
    let (blocks, capacity) = draft.correction_capacity();
    if limit > capacity {
        return Err(format!(
            "This grid can correct at most {capacity} bytes per block."
        ));
    }
    let words = map::words(draft.version, draft.ecc, layout.rotation)?;
    let mut choices = Vec::new();
    let mut mandatory = vec![0; blocks];
    for (block, indices) in words {
        let mut counts = [0_u8; 3];
        for i in indices {
            if let Cell::Paint { dark, priority } = draft.cells[i]
                && dark != base[i]
            {
                counts[priority as usize] += 1;
            }
        }
        if counts != [0; 3] {
            if counts[Priority::Required as usize] != 0 {
                mandatory[block] += 1;
            }
            choices.push((counts, block, indices));
        }
    }
    for (block, &needed) in mandatory.iter().enumerate() {
        if needed > limit {
            return Err(format!(
                "Required paint needs {needed} changed bytes in block {}. The limit is {limit}.",
                block + 1
            ));
        }
    }
    if choices.is_empty() {
        return Ok(None);
    }
    // A stable sort breaks ties in QR codeword order, including after reopening.
    choices.sort_by_key(|&(counts, _, _)| Reverse(counts));
    let mut grid = base.to_vec();
    let mut used = vec![0; blocks];
    let mut changes = 0;
    for (_, block, indices) in choices {
        if used[block] >= limit {
            continue;
        }
        used[block] += 1;
        for i in indices {
            if let Cell::Paint { dark, .. } = draft.cells[i]
                && dark != base[i]
            {
                grid[i] = dark;
                changes += 1;
            }
        }
    }
    Ok(Some(Artwork {
        grid,
        used,
        changes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Candidate, Ecc, Mode, Solution, codec};

    /// A chosen byte covers all its mismatched bits, even across priorities.
    /// Unused room in another block cannot pay for a second byte in this one.
    #[test]
    fn group_bits_and_rank_whole_bytes() {
        let mut draft = Draft {
            art_budget: 1,
            ..Draft::default()
        };
        let layout = Layout {
            mask: 5,
            rotation: 1,
        };
        let solution = Solution {
            mode: Mode::Byte,
            suffix: "abc".into(),
            layout,
        };
        let base = codec::encode(&draft, &solution).unwrap();
        let words = map::words(6, Ecc::L, 1).unwrap();
        let request = |i: usize, priority| Cell::Paint {
            dark: !base[i],
            priority,
        };
        // Alternate blocks. In block 0 one high request beats eight preferred.
        for &i in &words[0].1 {
            draft.cells[i] = request(i, Priority::Preferred);
        }
        let high = words[2].1[0];
        draft.cells[high] = request(high, Priority::High);
        let first = Candidate::verify(&draft, solution.clone()).unwrap();
        assert_eq!(first.score.high, 0);
        assert_eq!(first.score.preferred, 8);
        assert_eq!(first.artwork.unwrap().used, [1, 0]);
        let mandatory = words[0].1[3];
        draft.cells[mandatory] = request(mandatory, Priority::Required);
        let other = words[1].1[0];
        draft.cells[other] = request(other, Priority::High);
        let second = Candidate::verify(&draft, solution.clone()).unwrap();
        assert_eq!(second.score.high, 1);
        assert_eq!(second.score.preferred, 0);
        assert_eq!(second.score.changes, 9);
        assert_eq!(second.artwork.unwrap().used, [1, 1]);
        draft.cells[other] = Cell::Free;
        draft.cells[high] = request(high, Priority::Required);
        assert!(
            Candidate::verify(&draft, solution)
                .unwrap_err()
                .contains("block 1")
        );
    }

    /// The full limit never permits changes to markers, format or remainder squares.
    #[test]
    fn protected_and_unused_bits_are_immutable() {
        let mut draft = Draft {
            art_budget: 9,
            ..Draft::default()
        };
        let solution = Solution {
            mode: Mode::Byte,
            suffix: "abc".into(),
            layout: Layout {
                mask: 4,
                rotation: 3,
            },
        };
        let base = codec::encode(&draft, &solution).unwrap();
        let mut protected = vec![true; base.len()];
        for (_, indices) in map::words(6, Ecc::L, 3).unwrap() {
            for i in indices {
                protected[i] = false;
            }
        }
        for (i, &dark) in base.iter().enumerate() {
            if protected[i] {
                draft.cells[i] = Cell::Paint {
                    dark: !dark,
                    priority: Priority::High,
                };
            }
        }
        let untouched = Candidate::verify(&draft, solution.clone()).unwrap();
        assert!(untouched.artwork.is_none());
        assert_eq!(untouched.display(), base);
        assert_eq!(
            untouched.score.high,
            protected.iter().filter(|&&p| p).count()
        );
        let functions = codec::function_modules(6, Ecc::L, solution.layout).unwrap();
        let remainder = (0..base.len())
            .find(|&i| protected[i] && functions[i].is_none())
            .unwrap();
        draft.cells[remainder] = Cell::Paint {
            dark: !base[remainder],
            priority: Priority::Required,
        };
        assert!(
            Candidate::verify(&draft, solution)
                .unwrap_err()
                .contains("protected")
        );
    }

    /// An invalid saved allowance fails validation, while a UI resize can reduce it.
    #[test]
    fn clamp_after_level_or_version_change() {
        let mut d = Draft {
            art_budget: 9,
            ..Draft::default()
        };
        d.ecc = Ecc::M;
        assert!(d.validate().is_err());
        d.clamp_budget();
        assert_eq!(d.art_budget, 8);
        d.version = 1;
        d.clamp_budget();
        assert_eq!(d.art_budget, 5);
    }
}
