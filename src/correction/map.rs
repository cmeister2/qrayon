//! Associate each complete QR codeword with its correction block and drawing squares.
use crate::{Ecc, Layout, codec};

/// QR block counts and parity bytes per block for versions 1 through 10.
/// Each row follows the L, M, Q, H order of the tables in qrcodegen 1.8.
const BLOCKS: [[(usize, usize); 4]; 10] = [
    [(1, 7), (1, 10), (1, 13), (1, 17)],
    [(1, 10), (1, 16), (1, 22), (1, 28)],
    [(1, 15), (1, 26), (2, 18), (2, 22)],
    [(1, 20), (2, 18), (2, 26), (4, 16)],
    [(1, 26), (2, 24), (4, 18), (4, 22)],
    [(2, 18), (4, 16), (4, 24), (4, 28)],
    [(2, 20), (4, 18), (6, 18), (5, 26)],
    [(2, 24), (4, 22), (6, 22), (6, 26)],
    [(2, 30), (5, 22), (8, 20), (8, 24)],
    [(4, 18), (5, 26), (8, 24), (8, 28)],
];

/// Look up the exact parity length, including odd lengths in early versions.
fn block_spec(version: u8, ecc: Ecc) -> Option<(usize, usize)> {
    let row = BLOCKS.get(usize::from(version.checked_sub(1)?))?;
    let level = match ecc {
        Ecc::L => 0,
        Ecc::M => 1,
        Ecc::Q => 2,
        Ecc::H => 3,
    };
    Some(row[level])
}

/// Return the block count and the number of unknown byte errors correctable per block.
pub(super) fn parameters(version: u8, ecc: Ecc) -> Option<(usize, usize)> {
    block_spec(version, ecc).map(|(count, parity)| (count, parity / 2))
}

/// Return the zero-based block and eight rotated module indices for each byte
/// in interleaved QR order. The first index holds the most significant bit.
///
/// # Errors
///
/// Returns an error for an unsupported version or rotation.
pub(super) fn words(
    version: u8,
    ecc: Ecc,
    rotation: u8,
) -> Result<Vec<(usize, [usize; 8])>, String> {
    let (blocks, parity) = block_spec(version, ecc).ok_or("Choose a QR version from 1 to 10.")?;
    if rotation > 3 {
        return Err("Choose a rotation from 0 to 3 quarter turns.".into());
    }
    let fixed = codec::function_modules(
        version,
        ecc,
        Layout {
            mask: 0,
            rotation: 0,
        },
    )?;
    let n = 17 + 4 * usize::from(version);
    let mut bits = Vec::with_capacity(n * n);
    // Start at bottom right. Each pair of columns reverses direction, and
    // the vertical timing line at x = 6 takes no part in the pairs.
    for pair in 0..n / 2 {
        let mut right = n - 1 - 2 * pair;
        if right <= 6 {
            right -= 1;
        }
        for row in 0..n {
            let y = if pair.is_multiple_of(2) {
                n - 1 - row
            } else {
                row
            };
            for x in [right, right - 1] {
                let i = y * n + x;
                if fixed[i].is_none() {
                    bits.push(codec::rotated(i, n, rotation));
                }
            }
        }
    }
    // Remainder modules never belong to a codeword. Long blocks contribute
    // one extra data byte just before all blocks start their parity bytes.
    let (bytes, _) = bits.as_chunks::<8>();
    let data_rows = bytes.len() / blocks - parity;
    let first_long = blocks - bytes.len() % blocks;
    let rows = |count| (0..count).flat_map(|_| 0..blocks);
    let order = rows(data_rows)
        .chain(first_long..blocks)
        .chain(rows(parity));
    Ok(order.zip(bytes.iter().copied()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use qrcodegen::{Mask, QrCode, QrCodeEcc, Version};

    /// A valid QR block, including its parity, vanishes at each generator root
    /// 2^k in GF(256). Multiplication by 2 reduces modulo x^8 + x^4 + x^3 + x^2 + 1.
    fn check_parity(block: &[u8], parity: usize) {
        for k in 0..parity {
            let mut value = 0u8;
            for &byte in block {
                for _ in 0..k {
                    value = (value << 1) ^ if value & 0x80 != 0 { 0x1d } else { 0 };
                }
                value ^= byte;
            }
            assert_eq!(value, 0, "invalid parity at root {k}");
        }
    }

    /// Read back raw bytes from the encoder and independently check the data
    /// and parity order of each block, including mixed short and long blocks.
    #[test]
    fn every_block_matches_the_encoder() {
        for version in 1..=10 {
            for (ecc, level) in [
                (Ecc::L, QrCodeEcc::Low),
                (Ecc::M, QrCodeEcc::Medium),
                (Ecc::Q, QrCodeEcc::Quartile),
                (Ecc::H, QrCodeEcc::High),
            ] {
                let map = words(version, ecc, 0).unwrap();
                let (count, parity) = block_spec(version, ecc).unwrap();
                let data: Vec<_> = (0..map.len() - count * parity)
                    .map(|i| (i * 149 + 79) as u8)
                    .collect();
                let qr = QrCode::encode_codewords(
                    Version::new(version),
                    level,
                    &data,
                    Some(Mask::new(0)),
                );
                let n = qr.size() as usize;
                let mut blocks = vec![Vec::new(); count];
                for (block, positions) in map {
                    let mut byte = 0u8;
                    for i in positions {
                        let (x, y) = (i % n, i / n);
                        let bit = qr.get_module(x as i32, y as i32) ^ (x + y).is_multiple_of(2);
                        byte = (byte << 1) | u8::from(bit);
                    }
                    blocks[block].push(byte);
                }
                let mut recovered = Vec::new();
                for block in blocks {
                    check_parity(&block, parity);
                    recovered.extend_from_slice(&block[..block.len() - parity]);
                }
                assert_eq!(recovered, data, "version {version} {ecc:?}");
            }
        }
    }

    /// Version 5-Q has two blocks of 15 data bytes and two of 16. Only
    /// blocks 2 and 3 supply a sixteenth byte before parity resumes at block 0.
    #[test]
    fn long_blocks_supply_the_last_partial_data_row() {
        let map = words(5, Ecc::Q, 0).unwrap();
        let order: Vec<_> = map.iter().map(|&(block, _)| block).collect();
        assert_eq!(order.len(), 134);
        assert_eq!(&order[56..66], &[0, 1, 2, 3, 2, 3, 0, 1, 2, 3]);
    }

    /// Every rotation preserves byte order and visits each eligible square once.
    #[test]
    fn rotated_words_exclude_function_patterns_and_remainder_bits() {
        for version in 1..=10 {
            let n = 17 + 4 * usize::from(version);
            let mut map = words(version, Ecc::Q, 0).unwrap();
            for rotation in 0..4 {
                assert_eq!(map, words(version, Ecc::Q, rotation).unwrap());
                let fixed =
                    codec::function_modules(version, Ecc::Q, Layout { mask: 0, rotation }).unwrap();
                let mut seen: Vec<_> = fixed.iter().map(Option::is_some).collect();
                for (_, indices) in &mut map {
                    for i in indices {
                        assert!(!seen[*i]);
                        seen[*i] = true;
                        *i = (*i % n) * n + (n - 1 - *i / n);
                    }
                }
                let remainder = if (2..=6).contains(&version) { 7 } else { 0 };
                assert_eq!(seen.iter().filter(|&&v| !v).count(), remainder);
            }
        }
    }

    /// Unknown byte errors cost two parity bytes each, rounding down on odd lengths.
    #[test]
    fn capacities_and_invalid_inputs() {
        assert_eq!(parameters(1, Ecc::L), Some((1, 3)));
        assert_eq!(parameters(6, Ecc::L), Some((2, 9)));
        assert_eq!(parameters(10, Ecc::H), Some((8, 14)));
        for version in [0, 11, 255] {
            assert_eq!(parameters(version, Ecc::L), None);
            assert!(words(version, Ecc::L, 0).is_err());
        }
        assert!(words(1, Ecc::L, 4).is_err());
    }
}
