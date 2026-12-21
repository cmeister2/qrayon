//! Editable projects, verified artwork exports and optional optical tests on the exported PNG.

use crate::{Candidate, Draft, Solution, codec};
use image::{GrayImage, ImageEncoder, Luma, codecs::png::PngEncoder};
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::File,
    io::{Read, Write},
    path::Path,
    process::Command,
};
use tempfile::NamedTempFile;

/// Compatible with the original encoder-only editor.
const BASIC_FORMAT: u8 = 1;

/// Older editors must reject projects that spend an error correction budget.
const ART_FORMAT: u8 = 2;

/// An editable painting plus enough information to reproduce the selected QR.
/// The encoder rebuilds the pixels and score, so a file cannot assert verification.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    /// Serialization format of this file.
    format: u8,
    /// Includes untouched squares as well as white and black requests.
    draft: Draft,
    /// Absent when the user saves an unfinished drawing.
    selected: Option<Solution>,
}

/// Keep the old file intact until its complete replacement is on disk.
fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

/// Rebuild both the conventional QR and any budgeted edits before writing either file.
fn confirm(draft: &Draft, candidate: &Candidate) -> Result<(), String> {
    let fresh = Candidate::verify(draft, candidate.solution.clone())?;
    if fresh.grid != candidate.grid {
        return Err("The selected QR differs from a fresh encoding. Run the search again.".into());
    }
    if fresh.artwork != candidate.artwork {
        return Err("The artwork differs from the current settings. Run the search again.".into());
    }
    Ok(())
}

/// Save the draft, even when its URL is incomplete or no solution exists yet.
///
/// # Errors
/// Returns an error if the draft is malformed, the selected QR fails verification,
/// or the project cannot be serialized or written.
pub fn save(path: &Path, draft: &Draft, selected: Option<&Candidate>) -> Result<(), String> {
    draft.validate()?;
    if let Some(candidate) = selected {
        confirm(draft, candidate)?;
    }
    let project = Project {
        format: if draft.art_budget == 0 {
            BASIC_FORMAT
        } else {
            ART_FORMAT
        },
        draft: draft.clone(),
        selected: selected.map(|c| c.solution.clone()),
    };
    let bytes = serde_json::to_vec(&project).map_err(|e| e.to_string())?;
    replace(path, &bytes)
}

/// Rebuild the fixed-square overlay for the exact saved suffix length. A quick
/// search after reopening may never visit a layout found during Improve.
fn restore(draft: &Draft, solution: Solution) -> Result<Candidate, String> {
    let mut candidate = Candidate::verify(draft, solution)?;
    let selected = &candidate.solution;
    let model = codec::probe(draft, selected.mode, selected.suffix.len(), &|| false)?;
    candidate.fixed.resize(candidate.grid.len(), false);
    for (index, row) in model.rows.iter().enumerate() {
        let position = codec::rotated(index, draft.size(), selected.layout.rotation);
        candidate.fixed[position] = row.iter().all(|&bits| bits == 0);
    }
    Ok(candidate)
}

/// Reconstruct the selected result with the saved settings and check every hard request.
///
/// # Errors
/// Returns an error for an unreadable, unsupported or invalid project or an invalid result.
pub fn load(path: &Path) -> Result<(Draft, Option<Candidate>), String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    // Bound input even if the file changes size after opening.
    let mut bytes = Vec::new();
    file.take(4_194_305)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 4_194_304 {
        return Err("The project exceeds 4 MiB.".into());
    }
    let project: Project = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Cannot read this QRayon project. {e}"))?;
    if !matches!(project.format, BASIC_FORMAT | ART_FORMAT) {
        return Err(format!(
            "Unsupported QRayon project version {}.",
            project.format
        ));
    }
    if project.format == BASIC_FORMAT && project.draft.art_budget != 0 {
        return Err("An artwork budget requires QRayon project format 2.".into());
    }
    let draft = project.draft;
    draft.validate()?;
    let selected = project.selected.map(|s| restore(&draft, s)).transpose()?;
    Ok((draft, selected))
}

/// Width of the clear margin in QR squares, on each of the four sides.
const BORDER: usize = 4;

/// An integer scale keeps the raster free of interpolation.
const SCALE: usize = 8;

/// Produce a monochrome PNG with an opaque white background.
fn png(size: usize, grid: &[bool]) -> Result<Vec<u8>, String> {
    let width = ((size + 2 * BORDER) * SCALE) as u32;
    let span = BORDER..BORDER + size;
    let pixels = GrayImage::from_fn(width, width, |x, y| {
        let (col, row) = (x as usize / SCALE, y as usize / SCALE);
        let dark = span.contains(&col)
            && span.contains(&row)
            && grid[(row - BORDER) * size + col - BORDER];
        Luma([if dark { 0 } else { 255 }])
    });
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes)
        .write_image(&pixels, width, width, image::ExtendedColorType::L8)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Draw the exact matrix as vector squares above a white page.
fn svg(size: usize, grid: &[bool]) -> String {
    let span = size + BORDER * 2;
    let width = span * SCALE;
    let mut document = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {span} {span}" width="{width}" height="{width}" shape-rendering="crispEdges">
<rect width="{span}" height="{span}" fill="white"/>
<path fill="black" d=""#
    );
    for (index, &dark) in grid.iter().enumerate() {
        if dark {
            let x = index % size + BORDER;
            let y = index / size + BORDER;
            document.push_str(&format!("M{x} {y}h1v1h-1z"));
        }
    }
    document.push_str("\"/>\n</svg>\n");
    document
}

/// Write a PNG or SVG from the selected result, without editor overlays.
///
/// # Errors
/// Returns an error for an invalid result, unsupported extension or failed write.
pub fn export(path: &Path, draft: &Draft, selected: &Candidate) -> Result<(), String> {
    draft.validate()?;
    confirm(draft, selected)?;
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let size = draft.size();
    if extension.eq_ignore_ascii_case("png") {
        replace(path, &png(size, selected.display())?)
    } else if extension.eq_ignore_ascii_case("svg") {
        replace(path, svg(size, selected.display()).as_bytes())
    } else {
        Err("Choose a filename ending in .png or .svg.".into())
    }
}

/// A missing decoder supplies no reading. An empty reading means no QR was found.
fn status(reading: Option<&str>, expected: &str) -> &'static str {
    match reading {
        None => "untested",
        Some("") => "failed",
        Some(text) if text == expected => "passed",
        Some(_) => "URL mismatch",
    }
}

/// Ask independent readers for the entire text in the actual exported PNG.
/// Run this on a worker thread. No decoder result affects the verified grid.
pub fn decode(path: &Path, expected: &str) -> String {
    let python = env::var_os("QRAYON_PYTHON").unwrap_or_else(|| {
        if cfg!(windows) {
            "python".into()
        } else {
            "python3".into()
        }
    });
    let values = Command::new(python)
        .args(["-I", "-c", include_str!("decode.py")])
        .arg(path)
        .output()
        .ok()
        .filter(|run| run.status.success())
        .and_then(|run| serde_json::from_slice::<[Option<String>; 2]>(&run.stdout).ok())
        .unwrap_or_default();
    format!(
        "ZXing {} · OpenCV {}",
        status(values[0].as_deref(), expected),
        status(values[1].as_deref(), expected)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cell, Ecc, Layout, Mode, Priority};
    use std::fs;

    /// Pin the layout and include a case-sensitive path and explicit white paint.
    fn fixture(ecc: Ecc) -> (Draft, Candidate) {
        let layout = Layout {
            mask: 2,
            rotation: 1,
        };
        let mut draft = Draft {
            prefix: "https://example.org/Go/".into(),
            ecc,
            layout: Some(layout),
            ..Draft::default()
        };
        draft.cells[42] = Cell::Paint {
            dark: false,
            priority: Priority::High,
        };
        let solution = Solution {
            suffix: "A7k9".into(),
            mode: Mode::Byte,
            layout,
        };
        let candidate = Candidate::verify(&draft, solution).unwrap();
        (draft, candidate)
    }

    /// Ask for one edit to the first data bit, accounting for the pinned rotation.
    fn artwork_fixture() -> (Draft, Candidate) {
        let (mut draft, base) = fixture(Ecc::Q);
        draft.cells.fill(Cell::Free);
        draft.art_budget = 1;
        let bit = codec::rotated(
            draft.cells.len() - 1,
            draft.size(),
            base.solution.layout.rotation,
        );
        draft.cells[bit] = Cell::Paint {
            dark: !base.grid[bit],
            priority: Priority::High,
        };
        let candidate = Candidate::verify(&draft, base.solution).unwrap();
        assert_eq!(candidate.grid, base.grid);
        assert_ne!(candidate.display()[bit], candidate.grid[bit]);
        assert_eq!(candidate.artwork.as_ref().unwrap().changes, 1);
        (draft, candidate)
    }

    /// Projects from before artwork support default to exact conventional encoding.
    #[test]
    fn legacy_projects_have_no_budget() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.qrayon");
        let (draft, candidate) = fixture(Ecc::L);
        save(&path, &draft, Some(&candidate)).unwrap();
        let mut file: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(file["format"], 1);
        file["draft"].as_object_mut().unwrap().remove("art_budget");
        fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        let (reopened, result) = load(&path).unwrap();
        assert_eq!(reopened, draft);
        assert_eq!(result.unwrap().display(), candidate.grid);
    }

    /// Rebuild budgeted artwork from the solution alone and reject a downgraded file.
    #[test]
    fn artwork_requires_format_two() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("art.qrayon");
        let (draft, candidate) = artwork_fixture();
        save(&path, &draft, Some(&candidate)).unwrap();
        let mut file: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(file["format"], 2);
        assert_eq!(
            file["selected"],
            serde_json::to_value(&candidate.solution).unwrap()
        );
        let (reopened, result) = load(&path).unwrap();
        assert_eq!(reopened, draft);
        let result = result.unwrap();
        assert_eq!(result.grid, candidate.grid);
        assert_eq!(result.artwork, candidate.artwork);
        assert_eq!(result.score, candidate.score);
        file["format"] = 1.into();
        fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        assert!(load(&path).is_err());
        save(&path, &draft, None).unwrap();
        assert_eq!(load(&path).unwrap(), (draft, None));
    }

    /// Loading repeats the original encoding without searching or trusting cached pixels.
    #[test]
    fn save_and_reopen_every_correction_level() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.qrayon");
        for ecc in [Ecc::L, Ecc::M, Ecc::Q, Ecc::H] {
            let (draft, candidate) = fixture(ecc);
            save(&path, &draft, Some(&candidate)).unwrap();
            let (reopened, result) = load(&path).unwrap();
            assert_eq!(reopened, draft);
            let result = result.unwrap();
            assert_eq!(result.solution, candidate.solution);
            assert_eq!(result.grid, candidate.grid);
            assert_eq!(result.score, candidate.score);
            assert_eq!(result.fixed.len(), draft.cells.len());
        }
        let unfinished = Draft {
            prefix: "https://".into(),
            ..Draft::default()
        };
        save(&path, &unfinished, None).unwrap();
        assert_eq!(load(&path).unwrap(), (unfinished, None));
    }

    /// A one-digit suffix is outside the quick pass for a three-digit limit.
    /// Compare the reopened, rotated overlay with all ten legal encodings.
    #[test]
    fn reopen_shorter_improved_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("improved.qrayon");
        let (mut draft, original) = fixture(Ecc::L);
        draft.mode = Some(Mode::Numeric);
        draft.limit = Some(3);
        let mut solution = Solution {
            mode: Mode::Numeric,
            suffix: "7".into(),
            layout: original.solution.layout,
        };
        let selected = Candidate::verify(&draft, solution.clone()).unwrap();
        save(&path, &draft, Some(&selected)).unwrap();
        let reopened = load(&path).unwrap().1.unwrap();
        let mut fixed = vec![true; draft.cells.len()];
        for digit in 0..10 {
            solution.suffix = digit.to_string();
            let grid = codec::encode(&draft, &solution).unwrap();
            for (index, &dark) in grid.iter().enumerate() {
                fixed[index] &= dark == selected.grid[index];
            }
        }
        assert_eq!(reopened.fixed, fixed);
    }

    /// Even a syntactically valid save file cannot bypass a required square.
    #[test]
    fn reject_untrusted_saved_solution() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.qrayon");
        let (mut draft, candidate) = fixture(Ecc::M);
        draft.cells[0] = Cell::Paint {
            dark: !candidate.grid[0],
            priority: Priority::Required,
        };
        let project = Project {
            format: BASIC_FORMAT,
            draft,
            selected: Some(candidate.solution),
        };
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        assert!(load(&path).is_err());
    }

    /// A stale result cannot replace a previous export or project.
    #[test]
    fn refuse_modified_grid_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.png");
        fs::write(&path, b"existing").unwrap();
        let (draft, mut candidate) = fixture(Ecc::L);
        candidate.grid[0] = !candidate.grid[0];
        assert!(export(&path, &draft, &candidate).is_err());
        assert!(save(&path, &draft, Some(&candidate)).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"existing");
    }

    /// Even invisible changes to the underlying QR or budget accounting must block writes.
    #[test]
    fn reject_tampered_artwork() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.png");
        let (draft, mut candidate) = artwork_fixture();
        let rejected = |candidate: &Candidate| {
            assert!(export(&path, &draft, candidate).is_err());
            assert!(save(&path, &draft, Some(candidate)).is_err());
            assert!(!path.exists());
        };
        candidate.grid[0] ^= true;
        rejected(&candidate);
        candidate.grid[0] ^= true;
        candidate.artwork.as_mut().unwrap().grid[0] ^= true;
        rejected(&candidate);
        candidate.artwork.as_mut().unwrap().grid[0] ^= true;
        candidate.artwork.as_mut().unwrap().used.clear();
        rejected(&candidate);
        candidate.artwork = None;
        rejected(&candidate);
    }

    /// Both exports must use the rendered grid and omit overlays in either mode.
    #[test]
    fn export_without_overlays() {
        for (draft, candidate) in [fixture(Ecc::Q), artwork_fixture()] {
            check_exports(&draft, &candidate);
        }
    }

    /// Check every pixel and SVG square, including the white four-square border.
    fn check_exports(draft: &Draft, candidate: &Candidate) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("example.PNG");
        let vector = path.with_extension("svg");
        export(&path, draft, candidate).unwrap();
        export(&vector, draft, candidate).unwrap();
        let bitmap = image::open(&path).unwrap().to_luma8();
        let svg = fs::read_to_string(&vector).unwrap();
        assert_eq!(bitmap.dimensions(), (392, 392));
        assert!(svg.contains(r#"viewBox="0 0 49 49""#));
        for row in 0..49 {
            for col in 0..49 {
                let dark = (4..45).contains(&row)
                    && (4..45).contains(&col)
                    && candidate.display()[(row - 4) * 41 + (col - 4)];
                assert_eq!(svg.contains(&format!("M{col} {row}h1v1h-1z")), dark);
                let expected = if dark { 0 } else { 255 };
                for y in (row * 8)..(row * 8 + 8) {
                    for x in (col * 8)..(col * 8 + 8) {
                        assert_eq!(bitmap.get_pixel(x as u32, y as u32).0[0], expected);
                    }
                }
            }
        }
    }

    /// Run explicitly with QRAYON_PYTHON pointing to an environment with both readers.
    #[test]
    #[ignore = "needs Python, NumPy, ZXing and OpenCV"]
    fn optical_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("my qr.png");
        for level in [Ecc::L, Ecc::M, Ecc::Q, Ecc::H] {
            let (draft, candidate) = fixture(level);
            export(&path, &draft, &candidate).unwrap();
            assert_eq!(
                decode(&path, &candidate.url(&draft)),
                "ZXing passed · OpenCV passed",
                "Level {level:?}"
            );
        }
        let (draft, _) = fixture(Ecc::H);
        assert_eq!(
            decode(&path, &draft.prefix),
            "ZXing URL mismatch · OpenCV URL mismatch"
        );
        let (draft, candidate) = artwork_fixture();
        export(&path, &draft, &candidate).unwrap();
        assert_eq!(
            decode(&path, &candidate.url(&draft)),
            "ZXing passed · OpenCV passed"
        );
    }
}
