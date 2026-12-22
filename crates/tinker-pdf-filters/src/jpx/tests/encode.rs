//! What `jpx_encode` decides that no call of a test's size can show.
//!
//! `tests/jpx_encode.rs` asks the encoder for codestreams and reads them back.

use crate::jpx::encode::{box_header, image_and_tiles, tile_part_length, JpxGrid};
use crate::jpx::{JpxColour, JpxEncodeError, JpxOptions, JpxSource};

/// **B.4's worked example**, "Example of the mapping of components to the
/// reference grid": a 1 280 by 720 image from (152, 234) in tiles of 396 by
/// 297, its second component at half size either way.
///
/// The text gives the sixteen tiles' corners on the grid and Figure B.7 draws
/// the second component's, each with its size.
#[test]
fn b_4s_worked_tiling_is_the_one_the_standard_draws() {
    let source = JpxSource {
        width: 1280,
        height: 720,
        components: 2,
        precision: 8,
        signed: false,
        colour: JpxColour::Unstated,
        stride: 2560,
        data: &[],
    };
    let options = JpxOptions {
        grid: JpxGrid {
            image_offset: (152, 234),
            tile_size: Some((396, 297)),
            tile_offset: (0, 0),
        },
        subsampling: vec![(1, 1), (2, 2)],
        ..JpxOptions::default()
    };
    let siz = image_and_tiles(&source, &options).expect("B.4's grid");
    assert_eq!((siz.xsiz, siz.ysiz), (1432, 954));
    assert_eq!((siz.tiles_x, siz.tiles_y), (4, 4), "(B-5)");
    let (tx0, tx1) = ([152, 396, 792, 1188], [396, 792, 1188, 1432]);
    let (ty0, ty1) = ([234, 297, 594, 891], [297, 594, 891, 954]);
    // Figure B.7.
    let (left, across) = ([76, 198, 396, 594], [122, 198, 198, 122]);
    let (top, down) = ([117, 149, 297, 446], [32, 148, 149, 31]);
    for q in 0..4 {
        for p in 0..4 {
            let t = (4 * q + p) as u32;
            let tile = (tx0[p], ty0[q], tx1[p], ty1[q]);
            assert_eq!(siz.tile_bounds(t), tile, "tile {t}");
            assert_eq!(siz.tile_component_bounds(t, 0), tile, "tile {t}");
            assert_eq!(
                siz.tile_component_bounds(t, 1),
                (left[p], top[q], left[p] + across[p], top[q] + down[q]),
                "tile {t} of component 1"
            );
        }
    }
}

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

/// I.4: a box whose length passes 32 bits says one in `LBox` and its length in
/// the 64 bits of `XLBox` after the type, which the length counts too.
#[test]
fn a_box_past_32_bits_has_its_length_in_xlbox() {
    assert_eq!(box_header(*b"jp2c", 100), *b"\0\0\0\x6cjp2c");
    let most = u64::from(u32::MAX) - 8;
    assert_eq!(box_header(*b"jp2c", most), *b"\xff\xff\xff\xffjp2c");
    // One byte more is 2^32 + 8 with the longer header.
    assert_eq!(
        box_header(*b"jp2c", most + 1),
        *b"\0\0\0\x01jp2c\0\0\0\x01\0\0\0\x08"
    );
}
