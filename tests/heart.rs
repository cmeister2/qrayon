//! Reproduce the high-priority heart drawing with QRayon's public API.
//! The original experiment also scored the background and editor markers.
//! Here they remain free. The first pass uses seed 42. Only complete black
//! and white heart rectangles count. This test measures picture quality alone.
//! Run the full control with `cargo test --release --test heart -- --ignored --nocapture`.

use qrayon::{Candidate, Cell, Draft, Ecc, Mode, Priority, search::Engine};
use std::time::{Duration, Instant};

/// All 289 squares are explicit requests, including every white dot.
const HEART: [&str; 17] = [
    ".................",
    ".................",
    "...####...####...",
    "..######.######..",
    ".###############.",
    ".###############.",
    ".###############.",
    ".###############.",
    "..#############..",
    "...###########...",
    "....#########....",
    ".....#######.....",
    "......#####......",
    ".......###.......",
    "........#........",
    ".................",
    ".................",
];

/// The version 6 grid excludes the four-square quiet zone.
const SIDE: usize = 41;

/// Positions clear of the original timing lines, three finders with format
/// strips, and bottom-right alignment pattern. The remainder bits lie left of
/// the vertical timing line, where a 17-square drawing never fits anyway.
/// Keep this selection fixed when testing other masks and orientations.
fn placements() -> Vec<(usize, usize)> {
    let mut positions = Vec::new();
    for y in 7..=SIDE - HEART.len() {
        for x in 7..=SIDE - HEART.len() {
            let right = x + HEART.len() - 1;
            let bottom = y + HEART.len() - 1;
            let finder = (y <= 8 && (x <= 8 || right >= 33)) || (x <= 8 && bottom >= 33);
            let alignment = right >= 32 && bottom >= 32;
            if !finder && !alignment {
                positions.push((x, y));
            }
        }
    }
    positions
}

/// Build the published numeric benchmark without loading a preselected QR.
fn draft_at(x: usize, y: usize) -> Draft {
    let mut draft = Draft {
        prefix: "HTTPS://X.TEST#".into(),
        version: 6,
        ecc: Ecc::L,
        mode: Some(Mode::Numeric),
        limit: Some(282),
        layout: None,
        art_budget: 0,
        cells: vec![Cell::Free; SIDE * SIDE],
    };
    for (dy, row) in HEART.iter().enumerate() {
        for (dx, pixel) in row.bytes().enumerate() {
            draft.cells[(y + dy) * SIDE + x + dx] = Cell::Paint {
                dark: pixel == b'#',
                priority: Priority::High,
            };
        }
    }
    draft
}

/// For each placement compare mask 2, all unrotated masks and all 32 layouts.
/// Time the first full-length preview and the complete normal search separately.
fn measure(engine: &mut Engine, draft: &Draft) -> ([usize; 3], Duration, Duration) {
    let mut first = None;
    let mut costs = [usize::MAX; 32];
    let mut best: Option<Candidate> = None;
    let start = Instant::now();
    engine
        .search(
            draft,
            false,
            || false,
            |candidate| {
                // The editor can also try shorter suffixes. Compare exactly 282 digits.
                if candidate.solution.suffix.len() != 282 {
                    return;
                }
                first.get_or_insert_with(|| start.elapsed());
                let layout = candidate.solution.layout;
                let slot = usize::from(layout.rotation) * 8 + usize::from(layout.mask);
                costs[slot] = costs[slot].min(candidate.score.high);
                if best.as_ref().is_none_or(|old| candidate.score < old.score) {
                    best = Some(candidate);
                }
            },
        )
        .unwrap();
    let elapsed = start.elapsed();
    assert!(
        !costs.contains(&usize::MAX),
        "Missing a 282-digit layout: {costs:?}"
    );
    let best = best.unwrap();
    let fresh = Candidate::verify(draft, best.solution).unwrap();
    assert_eq!(best.grid, fresh.grid);
    let misses = draft
        .cells
        .iter()
        .zip(&fresh.grid)
        .filter(|(request, actual)| matches!(request, Cell::Paint { dark, .. } if dark != *actual))
        .count();
    assert_eq!(misses, *costs.iter().min().unwrap());
    (
        [costs[2], *costs[..8].iter().min().unwrap(), misses],
        first.unwrap(),
        elapsed,
    )
}

/// An unpinned layout can preserve a picture near the right edge.
#[test]
fn heart_at_right() {
    let positions = placements();
    assert_eq!(positions.len(), 207);
    assert!(positions.contains(&(24, 12)));
    let (misses, _, _) = measure(&mut Engine::default(), &draft_at(24, 12));
    assert_eq!(misses[2], 0);
    assert!(misses[0] > misses[2]);
}

/// Report observed timings without making host speed a condition of correctness.
#[test]
#[ignore = "full 207-position release benchmark"]
fn heart_sweep() {
    let positions = placements();
    assert_eq!(positions.len(), 207);
    let mut engine = Engine::default();
    let mut exact = [0; 3];
    let mut totals = [0; 3];
    let mut cached = Vec::new();
    let mut elapsed = Duration::ZERO;
    for (i, &(x, y)) in positions.iter().enumerate() {
        let (misses, first, full) = measure(&mut engine, &draft_at(x, y));
        if i == 0 {
            println!("First verified preview with empty cache {first:?}");
        } else {
            cached.push(first);
        }
        elapsed += full;
        for j in 0..3 {
            exact[j] += usize::from(misses[j] == 0);
            totals[j] += misses[j];
        }
    }
    cached.sort_unstable();
    println!(
        "Cached first preview median {:?}, p95 {:?}",
        cached[cached.len() / 2],
        cached[cached.len() * 95 / 100]
    );
    println!("All normal search calls {elapsed:?}, including other lengths");
    for (i, label) in [
        "Mask 2 at 0°",
        "Eight masks at 0°",
        "Eight masks at four rotations",
    ]
    .iter()
    .enumerate()
    {
        println!(
            "{label} · {} / {} perfect, {:.2} mean misses",
            exact[i],
            positions.len(),
            totals[i] as f64 / positions.len() as f64
        );
    }
    assert!(
        exact[2] >= 191,
        "The full sweep lost exact matches against the reference control."
    );
}
