//! Convert literal URL prefixes and editable suffixes into fixed-layout QR grids.
//!
//! Only the probe builder uses raw segment bits. Every candidate goes through
//! the encoder's ordinary text constructors with the selected correction level.

use crate::{Draft, Ecc, Mode, Solution};
use qrcodegen::{Mask, QrCode, QrCodeEcc, QrSegment, Version};
use std::fmt::Write as _;
use std::sync::LazyLock;

/// The QR alphanumeric alphabet in its specified order, including punctuation.
const ALPHA: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
/// Even an all-numeric version 40 cannot exceed this character count.
const MAX_CHARS: usize = 7089;

/// Check the prefix without rewriting its case, escapes or separators.
///
/// # Errors
///
/// Rejects malformed HTTP(S) prefixes, ambiguous bytes and a missing
/// path, query or fragment where the generated text can go.
pub fn validate_prefix(prefix: &str) -> Result<(), String> {
    let Some((scheme, rest)) = prefix.split_once("://") else {
        return Err("Start the prefix with https:// or http://.".into());
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err("Start the prefix with https:// or http://.".into());
    }
    if !prefix.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') {
        return Err("Use an ASCII URL. Percent-encode spaces and non-ASCII text.".into());
    }
    if prefix.match_indices('%').any(|(at, _)| {
        !prefix
            .as_bytes()
            .get(at + 1..at + 3)
            .is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))
    }) {
        return Err("Follow each % with two hexadecimal digits.".into());
    }
    if rest.starts_with(['/', '?', '#']) || !url::Url::parse(prefix).is_ok_and(|u| u.has_host()) {
        return Err("Enter a complete URL with a valid host.".into());
    }
    if !rest.contains(['/', '?', '#']) {
        return Err("Add / for a path, ? for a query or # for a fragment after the host.".into());
    }
    Ok(())
}

/// An encoder configuration with a validated version and no automatic upgrades.
struct Encoder {
    /// The fixed grid size.
    version: Version,
    /// Correction selected by the user.
    ecc: QrCodeEcc,
}

impl Encoder {
    /// Validate the input once before trying many segment values.
    fn new(draft: &Draft) -> Result<Self, String> {
        validate_prefix(&draft.prefix)?;
        Self::for_layout(draft.version, draft.ecc)
    }

    /// Construct the encoder without requiring a URL for the structural overlay.
    fn for_layout(version: u8, ecc: Ecc) -> Result<Self, String> {
        if !(1..=10).contains(&version) {
            return Err("Choose a QR version from 1 to 10.".into());
        }
        let ecc = match ecc {
            Ecc::L => QrCodeEcc::Low,
            Ecc::M => QrCodeEcc::Medium,
            Ecc::Q => QrCodeEcc::Quartile,
            Ecc::H => QrCodeEcc::High,
        };
        Ok(Self {
            version: Version::new(version),
            ecc,
        })
    }

    /// Freeze the mask, version and correction level for a single encoding.
    fn qr(&self, segments: &[QrSegment], mask: u8) -> Result<QrCode, String> {
        if mask > 7 {
            return Err("Choose a mask from 0 to 7.".into());
        }
        QrCode::encode_segments_advanced(
            segments,
            self.ecc,
            self.version,
            self.version,
            Some(Mask::new(mask)),
            false,
        )
        .map_err(|_| {
            "The URL does not fit. Try a larger grid, shorter URL or lower correction level.".into()
        })
    }

    /// Return the unbordered grid with clockwise quarter turns.
    fn grid(&self, segments: &[QrSegment], mask: u8, rotation: u8) -> Result<Vec<bool>, String> {
        if rotation > 3 {
            return Err("Choose a rotation from 0 to 3 quarter turns.".into());
        }
        let qr = self.qr(segments, mask)?;
        let size = qr.size() as usize;
        let mut cells = vec![false; size * size];
        for i in 0..cells.len() {
            cells[rotated(i, size, rotation)] = qr.get_module((i % size) as i32, (i / size) as i32);
        }
        Ok(cells)
    }
}

/// Map a row-major index in the unrotated grid into the drawing coordinates.
pub(crate) fn rotated(index: usize, size: usize, rotation: u8) -> usize {
    let (x, y) = (index % size, index / size);
    match rotation {
        0 => index,
        1 => x * size + size - 1 - y,
        2 => size * size - 1 - index,
        _ => (size - 1 - x) * size + y,
    }
}

/// Return the QR function patterns in drawing coordinates, without the border.
///
/// Each protected square is `Some(true)` for dark or `Some(false)` for light.
/// Data, parity and remainder squares are `None` even if a particular prefix
/// would fix their color. This overlay works before the user enters a URL.
///
/// # Errors
///
/// Returns an error for an unsupported version, mask or rotation.
pub fn function_modules(
    version: u8,
    ecc: Ecc,
    layout: crate::Layout,
) -> Result<Vec<Option<bool>>, String> {
    let encoder = Encoder::for_layout(version, ecc)?;
    let grid = encoder.grid(&[], layout.mask, layout.rotation)?;
    let size = 17 + 4 * usize::from(version);
    let mut modules = vec![None; grid.len()];
    let mut mark = |left: usize, top: usize, width: usize, height: usize| {
        for y in top..top + height {
            for x in left..left + width {
                let i = rotated(y * size + x, size, layout.rotation);
                modules[i] = Some(grid[i]);
            }
        }
    };

    // The three corner regions include separators, format bits and the dark module.
    mark(0, 0, 9, 9);
    mark(size - 8, 0, 8, 9);
    mark(0, size - 8, 9, 8);
    mark(6, 0, 1, size);
    mark(0, 6, size, 1);
    if version >= 2 {
        mark(size - 9, size - 9, 5, 5);
    }
    if version >= 7 {
        // Two copies of the version information.
        mark(size - 11, 0, 3, 6);
        mark(0, size - 11, 6, 3);
        // Versions 7 through 10 add a middle row and column of alignment
        // patterns. Two of these cross the timing lines at coordinate 6.
        let middle = size / 2;
        for center in [6, middle, size - 7] {
            mark(middle - 2, center - 2, 5, 5);
            mark(center - 2, middle - 2, 5, 5);
        }
    }
    Ok(modules)
}

/// Character domain of a single homogeneous suffix segment.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Alphabet {
    /// Decimal digits in groups of at most three.
    Numeric,
    /// Uppercase QR characters in pairs or a single tail.
    Alpha,
    /// Unreserved ASCII in one byte each.
    Byte,
}

/// Suffix segments in transmission order. Omitting zero-length runs means a
/// one-character split suffix has just one digit and no extra header.
fn runs(
    mode: Mode,
    len: usize,
) -> impl Iterator<Item = (Alphabet, std::ops::Range<usize>)> + Clone {
    use Alphabet::{Alpha, Byte, Numeric};
    let empty = (Numeric, 0..0);
    match mode {
        Mode::Numeric => [(Numeric, 0..len), empty],
        Mode::Alpha => [(Alpha, 0..len), empty],
        Mode::Byte => [(Byte, 0..len), empty],
        Mode::Split => [(Alpha, 0..len / 2), (Numeric, len / 2..len)],
    }
    .into_iter()
    .filter(|(_, chars)| !chars.is_empty())
}

/// Use explicit segment boundaries so a change of text cannot move a data bit.
/// Merge adjacent segments only when every suffix word remains independent.
fn segments(prefix: &str, mode: Mode, suffix: &str) -> Vec<QrSegment> {
    let alpha = QrSegment::is_alphanumeric(prefix);
    let mut parts = QrSegment::make_segments(prefix);
    for (kind, chars) in runs(mode, suffix.len()) {
        let text = &suffix[chars];
        match kind {
            Alphabet::Numeric => parts.push(QrSegment::make_numeric(text)),
            Alphabet::Alpha if alpha && prefix.len().is_multiple_of(2) => {
                parts[0] = QrSegment::make_alphanumeric(&[prefix, text].concat());
            }
            Alphabet::Byte if !alpha => {
                parts[0] = QrSegment::make_bytes([prefix, text].concat().as_bytes());
            }
            Alphabet::Alpha => parts.push(QrSegment::make_alphanumeric(text)),
            Alphabet::Byte => parts.push(QrSegment::make_bytes(text.as_bytes())),
        }
    }
    parts
}

/// Find the longest suffix in this mode for the selected size and correction.
/// This reports encoding capacity before any user length limit.
///
/// # Errors
///
/// Returns an error for an invalid prefix, unsupported version, or if the
/// prefix alone exceeds the grid capacity.
pub fn capacity(draft: &Draft, mode: Mode) -> Result<usize, String> {
    let encoder = Encoder::new(draft)?;
    encoder.qr(&segments(&draft.prefix, mode, ""), 0)?;
    let (mut fits, mut fails) = (0, MAX_CHARS + 1);
    while fails - fits > 1 {
        let n = fits + (fails - fits) / 2;
        let parts = segments(&draft.prefix, mode, &"0".repeat(n));
        if encoder.qr(&parts, 0).is_ok() {
            fits = n;
        } else {
            fails = n;
        }
    }
    Ok(fits)
}

/// True for generated suffix bytes that cannot introduce URL delimiters.
fn allowed(mode: Alphabet, byte: u8) -> bool {
    match mode {
        Alphabet::Numeric => byte.is_ascii_digit(),
        Alphabet::Alpha => {
            byte.is_ascii_uppercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'.')
        }
        Alphabet::Byte => byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~'),
    }
}

/// Reproduce the entire QR from the saved literal URL and layout.
///
/// # Errors
///
/// Rejects settings or characters outside the draft's policy, invalid layouts,
/// malformed prefixes and text that exceeds the selected capacity.
pub fn encode(draft: &Draft, solution: &Solution) -> Result<Vec<bool>, String> {
    let encoder = Encoder::new(draft)?;
    let mode = solution.mode;
    let suffix = &solution.suffix;
    if draft.mode.is_some_and(|m| m != mode)
        || draft.layout.is_some_and(|l| l != solution.layout)
        || suffix.len() > MAX_CHARS
        || draft.limit.is_some_and(|limit| suffix.len() > limit)
        || !runs(mode, suffix.len())
            .all(|(kind, chars)| suffix.as_bytes()[chars].iter().all(|&b| allowed(kind, b)))
    {
        return Err("The suffix or layout falls outside the project settings.".into());
    }
    encoder.grid(
        &segments(&draft.prefix, mode, suffix),
        solution.layout.mask,
        solution.layout.rotation,
    )
}

/// The allowed values of one encoded suffix word, in ascending order.
#[derive(Clone, Copy)]
pub(crate) struct Word {
    /// First variable in the packed influence matrix.
    pub offset: usize,
    /// Number of variables, most significant bit first.
    pub width: usize,
    /// Legal numeric values in the encoder's own bit representation.
    pub allowed: &'static [u16],
    /// How each permitted value maps back to text.
    alphabet: Alphabet,
}

/// Reuse the same domain for every word of a given size and mode.
fn domain(mode: Alphabet, chars: usize) -> (usize, &'static [u16]) {
    /// Each decimal word can end after one, two or three characters.
    static NUMBERS: LazyLock<Vec<u16>> = LazyLock::new(|| (0..1000).collect());
    /// Unreserved characters retain their original indices in the QR alphabet.
    static SINGLE: LazyLock<Vec<u16>> = LazyLock::new(|| {
        ALPHA
            .iter()
            .enumerate()
            .filter(|&(_, b)| allowed(Alphabet::Alpha, *b))
            .map(|(i, _)| i as u16)
            .collect()
    });
    /// Two alphanumeric characters share an eleven-bit base-45 value.
    static PAIR: LazyLock<Vec<u16>> = LazyLock::new(|| {
        SINGLE
            .iter()
            .flat_map(|&x| SINGLE.iter().map(move |&y| 45 * x + y))
            .collect()
    });
    /// The leading bit of each ASCII byte is always zero.
    static ASCII: LazyLock<Vec<u16>> = LazyLock::new(|| {
        (0..128)
            .filter(|&b| allowed(Alphabet::Byte, b))
            .map(u16::from)
            .collect()
    });
    match mode {
        Alphabet::Numeric => (chars * 3 + 1, &NUMBERS[..10_usize.pow(chars as u32)]),
        Alphabet::Alpha if chars == 2 => (11, &PAIR),
        Alphabet::Alpha => (6, &SINGLE),
        Alphabet::Byte => (7, &ASCII),
    }
}

/// All masks share the same changes to the unrotated grid.
pub(crate) struct Model {
    /// Grid for each mask with all editable bits clear. Only a mathematical
    /// reference, since zero is outside the byte-mode suffix alphabet.
    pub baselines: [Vec<bool>; 8],
    /// One packed bit set per square. Bit j controls variable j.
    pub rows: Vec<Vec<u64>>,
    /// Legal words in suffix order.
    pub words: Vec<Word>,
    /// Number of editable data bits, excluding fixed ASCII high bits.
    pub bits: usize,
}

impl Model {
    /// Reconstruct the literal suffix after checking each chosen value.
    pub(crate) fn suffix(&self, values: &[u16]) -> Result<String, String> {
        if self.words.len() != values.len() {
            return Err("The number of suffix words changed.".into());
        }
        let mut text = String::new();
        for (word, &v) in self.words.iter().zip(values) {
            if word.allowed.binary_search(&v).is_err() {
                return Err("An encoded word cannot represent a legal suffix.".into());
            }
            match word.alphabet {
                Alphabet::Numeric => {
                    let width = (word.width - 1) / 3;
                    let _ = write!(text, "{v:0width$}");
                }
                Alphabet::Alpha => {
                    if word.width == 11 {
                        text.push(char::from(ALPHA[usize::from(v / 45)]));
                    }
                    text.push(char::from(ALPHA[usize::from(v % 45)]));
                }
                Alphabet::Byte => text.push(char::from(v as u8)),
            }
        }
        Ok(text)
    }
}

/// Build the common bit matrix for every mask and rotation of a suffix length.
/// A single raw bit flip measures both data and error correction changes.
pub(crate) fn probe(
    draft: &Draft,
    mode: Mode,
    len: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Model, String> {
    let encoder = Encoder::new(draft)?;
    if len > MAX_CHARS {
        return Err("The suffix is too long.".into());
    }
    // The character "0" has zero-valued data bits in numeric and alphanumeric
    // segments. Byte segments use a raw zero byte only for measuring changes.
    let zero = if mode == Mode::Byte { "\0" } else { "0" };
    let mut parts = segments(&draft.prefix, mode, &zero.repeat(len));
    encoder.qr(&parts, 0)?;
    let mut words = Vec::new();
    let mut positions = Vec::new();
    let runs = runs(mode, len);
    let first = parts.len() - runs.clone().count();
    for (part, (alphabet, chars)) in (first..).zip(runs) {
        let per_word = match alphabet {
            Alphabet::Numeric => 3,
            Alphabet::Alpha => 2,
            Alphabet::Byte => 1,
        };
        for index in (0..chars.len()).step_by(per_word) {
            let (width, allowed) = domain(alphabet, per_word.min(chars.len() - index));
            words.push(Word {
                offset: positions.len(),
                width,
                allowed,
                alphabet,
            });
            // Count the bits from the end of each suffix segment, so merged
            // prefix bits are left alone. Skip the fixed high bit of ASCII.
            let last = parts[part].data().len();
            let remaining = chars.len() - index;
            let position = match alphabet {
                Alphabet::Byte => last - remaining * 8 + 1,
                Alphabet::Alpha => last - (remaining * 11).div_ceil(2),
                Alphabet::Numeric => last - (remaining * 10).div_ceil(3),
            };
            positions.extend((position..position + width).map(|p| (part, p)));
        }
    }
    let bits = positions.len();
    let mut baselines = std::array::from_fn(|_| Vec::new());
    for (mask, cells) in baselines.iter_mut().enumerate() {
        *cells = encoder.grid(&parts, mask as u8, 0)?;
    }
    let mut rows = vec![vec![0_u64; bits.div_ceil(64)]; baselines[0].len()];
    for (j, &(part, pos)) in positions.iter().enumerate() {
        if cancel() {
            return Err("Search stopped.".into());
        }
        let mut raw = parts[part].data().clone();
        raw[pos] = true;
        let changed = QrSegment::new(parts[part].mode(), parts[part].num_chars(), raw);
        let baseline = std::mem::replace(&mut parts[part], changed);
        let qr = encoder.qr(&parts, 0)?;
        parts[part] = baseline;
        let size = qr.size() as usize;
        for (i, row) in rows.iter_mut().enumerate() {
            if qr.get_module((i % size) as i32, (i / size) as i32) != baselines[0][i] {
                row[j / 64] |= 1 << (j % 64);
            }
        }
    }
    Ok(Model {
        baselines,
        rows,
        words,
        bits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Layout;

    /// Construct an upright solution for a known text.
    fn example(mode: Mode, suffix: &str) -> Solution {
        Solution {
            mode,
            suffix: suffix.into(),
            layout: Layout {
                mask: 3,
                rotation: 0,
            },
        }
    }

    /// Compare all structural colors to a nonempty encoding, and the number
    /// of unmarked cells to the QR codeword capacities including remainder bits.
    #[test]
    fn structural_colors_and_counts() {
        let codewords = [26, 44, 70, 100, 134, 172, 196, 242, 292, 346];
        for version in 1..=10 {
            let v = Version::new(version);
            let remainder = if (2..=6).contains(&version) { 7 } else { 0 };
            let raw = 8 * codewords[usize::from(version - 1)] + remainder;
            for (ecc, level) in [
                (Ecc::L, QrCodeEcc::Low),
                (Ecc::M, QrCodeEcc::Medium),
                (Ecc::Q, QrCodeEcc::Quartile),
                (Ecc::H, QrCodeEcc::High),
            ] {
                for mask in 0..8 {
                    let qr = QrCode::encode_segments_advanced(
                        &[QrSegment::make_numeric("123")],
                        level,
                        v,
                        v,
                        Some(Mask::new(mask)),
                        false,
                    )
                    .unwrap();
                    let size = qr.size() as usize;
                    for rotation in 0..4 {
                        let cells =
                            function_modules(version, ecc, Layout { mask, rotation }).unwrap();
                        assert_eq!(cells.len(), size * size);
                        assert_eq!(cells.iter().filter(|c| c.is_none()).count(), raw);
                        for (i, &cell) in cells.iter().enumerate() {
                            if let Some(color) = cell {
                                let (mut x, mut y) = (i % size, i / size);
                                for _ in 0..rotation {
                                    (x, y) = (y, size - 1 - x);
                                }
                                assert_eq!(color, qr.get_module(x as i32, y as i32));
                            }
                        }
                    }
                }
            }
        }
    }

    /// Only versions 7 and above put alignment patterns on the timing lines.
    #[test]
    fn alignment_crossings_and_format_regions() {
        let layout = Layout {
            mask: 2,
            rotation: 0,
        };
        for version in 1..=10 {
            let cells = function_modules(version, Ecc::H, layout).unwrap();
            let n = 17 + 4 * usize::from(version);
            let at = |x: usize, y: usize| cells[y * n + x];
            assert_eq!(at(7, 7), Some(false));
            assert_eq!(at(8, n - 8), Some(true));
            assert_eq!(at(n - 1, n - 1), None);
            assert_eq!(at(n - 7, n - 7).is_some(), version >= 2);
            assert_eq!(at(n - 11, 5).is_some(), version >= 7);
            assert_eq!(at(5, n - 11).is_some(), version >= 7);
            for (x, y) in [(6, n / 2), (n / 2, 6)] {
                assert_eq!(at(x, y), Some(true));
                assert_eq!(at(x + 1, y + 1), (version >= 7).then_some(false));
                assert_eq!(at(x + 2, y + 2), (version >= 7).then_some(true));
            }
        }
        assert!(function_modules(0, Ecc::M, layout).is_err());
        assert!(function_modules(11, Ecc::M, layout).is_err());
        assert!(function_modules(1, Ecc::M, Layout { mask: 8, ..layout }).is_err());
        assert!(
            function_modules(
                1,
                Ecc::M,
                Layout {
                    rotation: 4,
                    ..layout
                }
            )
            .is_err()
        );
    }

    /// Never extend the hostname or reinterpret a malformed separator or escape.
    #[test]
    fn literal_prefix_and_suffix() {
        for prefix in [
            "file://example.org/",
            "https://",
            "http:///path",
            "https://example.org",
            "http://a/?x=%",
            "http://a/a b",
        ] {
            assert!(validate_prefix(prefix).is_err(), "{prefix}");
        }
        for prefix in [
            "https://e.org/Path/",
            "http://EXAMPLE.ORG?x=%2f",
            "HTTPS://X.TEST#",
        ] {
            let draft = Draft {
                prefix: prefix.into(),
                ..Draft::default()
            };
            let text = "A7k9-._~";
            let grid = encode(&draft, &example(Mode::Byte, text)).unwrap();
            let expected = [QrSegment::make_bytes(format!("{prefix}{text}").as_bytes())];
            assert_eq!(
                grid,
                Encoder::new(&draft).unwrap().grid(&expected, 3, 0).unwrap()
            );
            for (mode, invalid) in [
                (Mode::Byte, "/"),
                (Mode::Byte, "?"),
                (Mode::Alpha, "%"),
                (Mode::Alpha, "k"),
                (Mode::Numeric, "K"),
            ] {
                assert!(encode(&draft, &example(mode, invalid)).is_err());
            }
        }
    }

    /// Read the two correction bits from the actual format strip, after removing its mask.
    #[test]
    fn exact_correction_and_capacity() {
        for (ecc, expected) in [(Ecc::L, 1), (Ecc::M, 0), (Ecc::Q, 3), (Ecc::H, 2)] {
            let draft = Draft {
                ecc,
                ..Draft::default()
            };
            let grid = encode(&draft, &example(Mode::Byte, "")).unwrap();
            let i = draft.size() * 8;
            let level = (u16::from(grid[i]) << 1 | u16::from(grid[i + 1])) ^ (0x5412 >> 13);
            assert_eq!(level, expected);
            for mode in [Mode::Numeric, Mode::Alpha, Mode::Byte, Mode::Split] {
                let max = capacity(&draft, mode).unwrap();
                assert!(encode(&draft, &example(mode, &"0".repeat(max))).is_ok());
                assert!(encode(&draft, &example(mode, &"0".repeat(max + 1))).is_err());
            }
        }
        let mut draft = Draft {
            prefix: "https://x.test/a/".into(),
            version: 1,
            ..Draft::default()
        };
        assert_eq!(capacity(&draft, Mode::Numeric).unwrap(), 0);
        draft.ecc = Ecc::H;
        assert!(capacity(&draft, Mode::Numeric).is_err());
    }

    /// Replay the packed equations against independent conventional encoding for each mask.
    #[test]
    fn probes_include_rotated_parity_and_mode_boundaries() {
        for (prefix, mode, len) in [
            ("http://a/", Mode::Numeric, 19),
            ("HTTP://X.TEST/", Mode::Numeric, 20),
            ("HTTPS://X.TEST/", Mode::Alpha, 15),
            ("HTTP://X.TEST/", Mode::Alpha, 16),
            ("https://x.test/", Mode::Byte, 18),
            ("HTTP://X.TEST/", Mode::Byte, 15),
            ("http://a/", Mode::Alpha, 0),
            ("HTTP://X.TEST/", Mode::Split, 24),
            ("HTTPS://X.TEST/", Mode::Split, 23),
            ("http://a/", Mode::Split, 5),
            ("http://a/", Mode::Split, 1),
            ("http://a/", Mode::Split, 0),
        ] {
            let draft = Draft {
                prefix: prefix.into(),
                ..Draft::default()
            };
            let model = probe(&draft, mode, len, &|| false).unwrap();
            let values = model
                .words
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    assert!(w.allowed.windows(2).all(|a| a[0] < a[1]));
                    w.allowed[(127 * i) % w.allowed.len()]
                })
                .collect::<Vec<_>>();
            let mut packed = vec![0u64; model.bits.div_ceil(64)];
            for (word, value) in model.words.iter().zip(&values) {
                for j in 0..word.width {
                    let i = word.offset + j;
                    if value & (1 << (word.width - 1 - j)) != 0 {
                        packed[i / 64] |= 1 << (i % 64);
                    }
                }
            }
            let suffix = model.suffix(&values).unwrap();
            assert_eq!(suffix.len(), len);
            for mask in 0..8 {
                let rotation = mask % 4;
                let solution = Solution {
                    mode,
                    suffix: suffix.clone(),
                    layout: Layout { mask, rotation },
                };
                let qr = encode(&draft, &solution).unwrap();
                for (i, row) in model.rows.iter().enumerate() {
                    let flips = packed
                        .iter()
                        .zip(row)
                        .map(|(a, b)| (a & b).count_ones())
                        .sum::<u32>();
                    assert_eq!(
                        qr[rotated(i, draft.size(), rotation)],
                        model.baselines[mask as usize][i] ^ (flips % 2 == 1),
                        "{prefix} {mode:?} {i}"
                    );
                }
            }
        }
    }

    /// Suffix letters, including singleton words, keep their own segment.
    #[test]
    fn split_preserves_exact_boundaries() {
        let draft = Draft::default();
        let model = probe(&draft, Mode::Split, 7, &|| false).unwrap();
        let suffix = model.suffix(&[10 * 45 + 35, 11, 9, 3]).unwrap();
        assert_eq!(suffix, "AZB0093");
        let expected = [
            QrSegment::make_bytes(draft.prefix.as_bytes()),
            QrSegment::make_alphanumeric("AZB"),
            QrSegment::make_numeric("0093"),
        ];
        assert_eq!(
            encode(&draft, &example(Mode::Split, &suffix)).unwrap(),
            Encoder::new(&draft).unwrap().grid(&expected, 3, 0).unwrap()
        );
        assert!(encode(&draft, &example(Mode::Split, "AZBB001")).is_err());
        assert!(encode(&draft, &example(Mode::Split, "a001")).is_err());
    }

    /// A raw ten-bit value of 1000 must never become a four-digit word.
    #[test]
    fn word_ranges_and_leading_zeroes() {
        let draft = Draft::default();
        let model = probe(&draft, Mode::Numeric, 5, &|| false).unwrap();
        assert_eq!(model.suffix(&[1, 2]).unwrap(), "00102");
        assert!(model.suffix(&[1000, 2]).is_err());
        assert!(model.suffix(&[0, 100]).is_err());
        assert!(probe(&draft, Mode::Alpha, 5, &|| true).is_err());
    }
}
