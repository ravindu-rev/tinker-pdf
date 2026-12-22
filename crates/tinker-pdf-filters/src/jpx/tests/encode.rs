//! What `jpx_encode` decides that no call of a test's size can show.
//!
//! `tests/jpx_encode.rs` asks the encoder for codestreams and reads them back.

use crate::jpx::encode::tile_part_length;
use crate::jpx::JpxEncodeError;

/// A.4.2's `Psot` is 32 bits and counts the tile-part from the first byte of
/// its SOT, fourteen bytes of header among them, so the most packets a tile
/// can hold is fourteen bytes short of 2^32 - 1. One more is refused, naming
/// the tile and the length it would have had.
#[test]
fn a_tile_past_psots_32_bits_is_refused_by_name() {
    let most = u64::from(u32::MAX) - 14;
    assert_eq!(tile_part_length(3, most), Ok(u32::MAX));
    assert_eq!(
        tile_part_length(3, most + 1),
        Err(JpxEncodeError::TileTooLong {
            tile: 3,
            bytes: 1 << 32
        })
    );
    // J.10.2: "The length of the tile-part is 30 bytes", sixteen of them
    // compressed data.
    assert_eq!(tile_part_length(0, 16), Ok(30));
}
