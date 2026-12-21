//! Exercise the image codecs used by the import dialog.

use super::*;
use image::{Rgb, RgbImage};

/// Check the final paint so JPEG compression can vary without breaking the test.
#[test]
fn import_each_supported_format() {
    let dir = tempfile::tempdir().unwrap();
    let mut pixels = RgbImage::new(2, 1);
    pixels.put_pixel(1, 0, Rgb([255; 3]));
    let draft = Draft::default();
    let priority = Priority::High;
    let expected = [true, false].map(|dark| Cell::Paint { dark, priority });
    for ext in ["png", "jpg", "jpeg", "bmp", "gif", "webp"] {
        let path = dir.path().join(format!("sample.{ext}"));
        pixels.save(&path).unwrap();
        let picture = Picture::new(&path, &draft, priority).unwrap();
        let start = picture.y * draft.size() + picture.x;
        assert_eq!(picture.painted().cells[start..start + 2], expected, "{ext}");
    }
}

/// A recognizable header without pixel data must fail before opening a preview.
#[test]
fn reject_truncated_png() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("truncated.png");
    std::fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
    assert!(Picture::new(&path, &Draft::default(), Priority::High).is_err());
}

/// A very wide but short image exceeds the dimension limit despite its small file size.
#[test]
fn reject_excessive_width() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.png");
    RgbImage::new(8193, 1).save(&path).unwrap();
    assert!(read(&path, 41).is_err());
}

/// A 41-square SVG with one-square shapes must retain them exactly when fit to the grid.
#[test]
fn fit_svg_shapes_without_importing_the_background() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("drawing.svg");
    std::fs::write(
        &path,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 41 41" width="410" height="410">
        <rect x="18" y="12" width="1" height="1" fill="black"/>
        <path d="M19 12h1v1h-1z" fill="white"/>
    </svg>"#,
    )
    .unwrap();
    let mut expected = Draft::default();
    let priority = Priority::Preferred;
    let picture = Picture::new(&path, &expected, priority).unwrap();
    assert_eq!(picture.sample.dimensions(), (41, 41));
    for (x, dark) in [(18, true), (19, false)] {
        expected.cells[12 * 41 + x] = Cell::Paint { dark, priority };
    }
    assert_eq!(picture.painted(), expected);
}
