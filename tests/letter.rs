//! Exercise the editable project created with the rectangle tool in the desktop app.
use qrayon::{Candidate, Cell, Ecc, Mode, Priority, codec, files, search::Engine};
use std::path::Path;

/// The letter contains both colors, the counter inside the Q and an unpainted background.
#[test]
fn saved_letter() {
    let (draft, selected) = files::load(Path::new("examples/letter-q.qrayon")).unwrap();
    let qr = selected.unwrap();
    assert_eq!(draft.ecc, Ecc::L);
    assert_eq!(qr.solution.mode, Mode::Split);
    assert!(qr.solution.suffix.bytes().any(|b| b.is_ascii_uppercase()));
    assert!(qr.solution.suffix.bytes().any(|b| b.is_ascii_digit()));
    assert_eq!(qr.score.high, 0);
    assert_eq!(
        draft.cells.iter().filter(|&&v| v != Cell::Free).count(),
        121
    );
    for (x, dark) in [(15, true), (17, false), (20, true)] {
        let i = 20 * draft.size() + x;
        assert_eq!(
            draft.cells[i],
            Cell::Paint {
                dark,
                priority: Priority::High
            }
        );
        assert_eq!(qr.grid[i], dark);
    }
    assert_eq!(draft.cells[0], Cell::Free);
    assert_eq!(qr.fixed.len(), draft.cells.len());
}

/// A correction change can remove all capacity without invalidating the drawing itself.
#[test]
fn prefix_can_fit_at_low_but_exceed_high() {
    let (mut draft, _) = files::load(Path::new("examples/letter-q.qrayon")).unwrap();
    draft.prefix = format!("https://example.org/go/{}", "a".repeat(48));
    let painting = draft.cells.clone();
    assert!(codec::capacity(&draft, Mode::Byte).unwrap() > 0);
    draft.ecc = Ecc::H;
    assert!(codec::capacity(&draft, Mode::Byte).is_err());
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("unfinished.qrayon");
    files::save(&file, &draft, None).unwrap();
    let (draft, qr) = files::load(&file).unwrap();
    assert_eq!(draft.ecc, Ecc::H);
    assert_eq!(draft.cells, painting);
    assert!(qr.is_none());
}

/// Read the level from the two highest format bits after the QR rotation.
fn encoded_level(qr: &Candidate, size: usize) -> Ecc {
    let bit = |mut x, mut y| {
        for _ in 0..qr.solution.layout.rotation {
            (x, y) = (size - 1 - y, x);
        }
        u16::from(qr.grid[y * size + x])
    };
    let level = ((bit(0, 8) << 1) | bit(1, 8)) ^ (0x5412 >> 13);
    [Ecc::M, Ecc::L, Ecc::H, Ecc::Q][usize::from(level)]
}

/// Warm the same engine at the saved level before switching directly to H.
/// The GUI worker keeps that engine across further edits and Improve requests.
#[test]
fn switch_correction_on_saved_letter() {
    let (mut draft, selected) = files::load(Path::new("examples/letter-q.qrayon")).unwrap();
    assert_eq!(encoded_level(&selected.unwrap(), draft.size()), Ecc::L);
    let painting = draft.cells.clone();
    let mut engine = Engine::default();
    for (level, improve) in [
        (Ecc::L, false),
        (Ecc::H, false),
        (Ecc::H, true),
        (Ecc::M, false),
        (Ecc::Q, false),
        (Ecc::L, false),
    ] {
        draft.ecc = level;
        let mut count = 0;
        engine
            .search(
                &draft,
                improve,
                || false,
                |qr| {
                    assert_eq!(qr.solution.mode, Mode::Split);
                    assert_eq!(encoded_level(&qr, draft.size()), level);
                    let fresh = Candidate::verify(&draft, qr.solution.clone()).unwrap();
                    assert_eq!(qr.grid, fresh.grid);
                    assert_eq!(qr.score, fresh.score);
                    assert_eq!(qr.fixed.len(), painting.len());
                    count += 1;
                },
            )
            .unwrap();
        assert!(count > 0, "No results for {level:?}, improve={improve}");
        assert_eq!(draft.cells, painting);
    }
}

/// The saved heart requests both the white margin and the black shape.
#[test]
fn saved_heart() {
    let (draft, selected) = files::load(Path::new("examples/heart.qrayon")).unwrap();
    let qr = selected.unwrap();
    assert_eq!((draft.size(), draft.ecc), (41, Ecc::L));
    let mut painted = 0;
    for (i, &cell) in draft.cells.iter().enumerate() {
        if let Cell::Paint { dark, priority } = cell {
            assert_eq!(qr.grid[i], dark);
            assert_eq!(priority, Priority::High);
            painted += 1;
        }
    }
    assert_eq!(painted, 289);
}

/// Extend the tail of the Q by one square without changing its encoded URL.
#[test]
fn extended_tail_spends_one_byte() {
    let (mut draft, selected) = files::load(Path::new("examples/letter-q.qrayon")).unwrap();
    let tip = 24 * draft.size() + 24;
    draft.cells[tip] = Cell::Paint {
        dark: false,
        priority: Priority::Required,
    };
    draft.art_budget = 1;
    let qr = Candidate::verify(&draft, selected.unwrap().solution).unwrap();
    assert_eq!(qr.score.spent, 1);
    assert_eq!(qr.score.changes, 1);
    assert_eq!(qr.score.high, 0);
    assert!(qr.grid[tip] && !qr.display()[tip]);
    let mut engine = Engine::default();
    for limit in [0, 1, 2] {
        draft.art_budget = limit;
        let mut best = None;
        engine
            .search(
                &draft,
                false,
                || false,
                |c| {
                    if best
                        .as_ref()
                        .is_none_or(|old: &Candidate| c.score < old.score)
                    {
                        best = Some(c);
                    }
                },
            )
            .unwrap();
        let best = best.unwrap();
        assert_eq!(best.grid, codec::encode(&draft, &best.solution).unwrap());
        assert!(best.score.peak <= usize::from(limit));
        if limit > 0 {
            assert_eq!(best.score.high, 0);
            assert!(best.score.spent <= 1);
        } else {
            assert_eq!(best.display(), best.grid);
        }
    }
}
