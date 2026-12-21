//! Exhaust all decimal suffixes through three digits for a frozen QR layout.
//! This control compares painted squares ahead of appearance and URL length.
//! Appearance is a heuristic tie breaker, even for one decimal group.
//! Larger inputs use heuristic search. The control makes no claims about them.
//! Run `cargo test --release --test small -- --nocapture` for the score comparison.

use qrayon::{
    Candidate, Cell, Draft, Ecc, Layout, Mode, Priority, Score, Solution, codec, search::Engine,
};

/// A byte prefix, a pinned mask and a rotated 29-square grid.
fn drawing(limit: usize) -> Draft {
    Draft {
        version: 3,
        ecc: Ecc::M,
        prefix: "https://e.test/p/".into(),
        art_budget: 0,
        cells: vec![Cell::Free; 29 * 29],
        mode: Some(Mode::Numeric),
        layout: Some(Layout {
            mask: 3,
            rotation: 1,
        }),
        limit: Some(limit),
    }
}

/// Keep leading zeros and distinguish the empty suffix from the digit zero.
fn suffix(draft: &Draft, text: &str) -> Solution {
    Solution {
        suffix: text.into(),
        mode: Mode::Numeric,
        layout: draft.layout.unwrap(),
    }
}

/// Score each legal suffix directly with the ordinary encoder. No solver rows,
/// predicted grids or early exits enter the comparison.
fn enumerate(draft: &Draft) -> Vec<Candidate> {
    let mut results = Vec::new();
    let limit = draft.limit.unwrap();
    assert!(limit <= 3);
    assert!(codec::capacity(draft, Mode::Numeric).unwrap() >= limit);
    let mut count = 0;
    for width in 0..=limit {
        for value in 0..10usize.pow(width as u32) {
            let text = if width == 0 {
                String::new()
            } else {
                format!("{value:0width$}")
            };
            let choice = suffix(draft, &text);
            let grid = codec::encode(draft, &choice).unwrap();
            count += 1;
            let conflict=draft.cells.iter().zip(&grid).any(|(cell,&actual)| {
                 matches!(cell, Cell::Paint { priority: Priority::Required, dark } if *dark != actual)
            });
            if conflict {
                continue;
            }
            results.push(Candidate::verify(draft, choice).unwrap());
        }
    }
    assert_eq!(count, [1, 11, 111, 1111][limit]);
    results
}

/// Collect verified results from the longer search, which includes every
/// decimal width through three. The quick search can skip shorter widths.
fn search(draft: &Draft) -> Vec<Candidate> {
    let mut found = Vec::new();
    let status = Engine::default().search(
        draft,
        true,
        || false,
        |candidate| {
            let fresh = Candidate::verify(draft, candidate.solution.clone()).unwrap();
            assert_eq!(fresh.grid, candidate.grid);
            assert_eq!(fresh.score, candidate.score);
            found.push(candidate);
        },
    );
    assert_eq!(status.is_ok(), !found.is_empty(), "{status:?}");
    found
}

/// Recover each complete drawing exactly, including leading zeros. The short
/// target also tests that the longer search looks past the first two widths.
#[test]
fn unique_solution_with_required_white_and_black() {
    for (limit, text) in [(3, "007"), (3, "2"), (3, ""), (2, "04"), (1, "9"), (0, "")] {
        let mut draft = drawing(limit);
        let grid = codec::encode(&draft, &suffix(&draft, text)).unwrap();
        draft.cells = grid
            .into_iter()
            .map(|dark| Cell::Paint {
                dark,
                priority: Priority::Required,
            })
            .collect();
        let possible = enumerate(&draft);
        assert_eq!(possible.len(), 1);
        assert_eq!(possible[0].solution.suffix, text);
        let found = search(&draft);
        assert!(!found.is_empty());
        assert!(
            found
                .iter()
                .all(|result| result.solution == possible[0].solution)
        );
    }
}

/// The top right finder is fixed dark in this orientation for all 1,111 choices.
#[test]
fn impossible_required_square() {
    let mut draft = drawing(3);
    draft.cells[28] = Cell::Paint {
        dark: false,
        priority: Priority::Required,
    };
    assert!(enumerate(&draft).is_empty());
    assert!(search(&draft).is_empty());
}

/// Compare soft mistakes for each width against a separate ordinary enumeration.
#[test]
fn compare_all_decimal_widths() {
    let mut draft = drawing(3);
    for (i, cell) in draft.cells.iter_mut().enumerate() {
        *cell = Cell::Paint {
            dark: i % 5 <= 1,
            priority: if i % 9 == 0 {
                Priority::High
            } else {
                Priority::Preferred
            },
        };
    }
    let expected = enumerate(&draft);
    let found = search(&draft);
    let best = |list: &[Candidate], length: Option<usize>| -> Score {
        list.iter()
            .filter(|c| length.is_none_or(|n| c.solution.suffix.len() == n))
            .map(|c| c.score)
            .min()
            .unwrap()
    };
    for width in [None, Some(0), Some(1), Some(2), Some(3)] {
        let exact = best(&expected, width);
        let actual = best(&found, width);
        println!("{width:?} expected {exact:?}, actual {actual:?}");
        assert_eq!(
            (actual.high, actual.preferred),
            (exact.high, exact.preferred)
        );
    }
}

/// A sparse target allows ties on all requested colors. Keep the distinction
/// between matching those colors and minimizing the appearance tie breaker.
#[test]
fn sparse_tie() {
    let mut draft = drawing(3);
    draft.cells[20 * 29 + 9] = Cell::Paint {
        dark: true,
        priority: Priority::High,
    };
    let exact = enumerate(&draft)
        .into_iter()
        .min_by_key(|c| c.score)
        .unwrap();
    let best = search(&draft).into_iter().min_by_key(|c| c.score).unwrap();
    println!(
        "sparse winner {:?} {:?}, engine {:?} {:?}",
        exact.solution.suffix, exact.score, best.solution.suffix, best.score
    );
    assert_eq!(
        (best.score.high, best.score.preferred),
        (exact.score.high, exact.score.preferred)
    );
}
