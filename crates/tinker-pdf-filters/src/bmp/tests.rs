//! Bitmaps written byte by byte from the Win32 structure layouts, and the
//! decoder held to them.
//!
//! The Pillow, imagecodecs and bmpsuite files in `tests/images/` carry the
//! exit criterion — authored pixels a third-party encoder wrote. These are the
//! other half: the headers and escapes a real encoder was not asked for, built
//! here so that every [`BmpError`] and every BMP [`Warning`] is reached by a
//! test rather than listed.

use super::*;

const CAP: Limits = Limits::new(1 << 24);

/// A whole file: `BITMAPFILEHEADER`, a `BITMAPINFOHEADER` of `size` bytes
/// (the fields past forty zero unless `extra` fills them), `table`, then
/// `pixels`.
#[allow(clippy::too_many_arguments)] // one per header field a test varies
fn bmp(
    size: u32,
    width: i32,
    height: i32,
    bits: u16,
    compression: u32,
    colours_used: u32,
    extra: &[u8],
    table: &[u8],
    pixels: &[u8],
) -> Vec<u8> {
    let mut info = Vec::new();
    info.extend_from_slice(&size.to_le_bytes());
    info.extend_from_slice(&width.to_le_bytes());
    info.extend_from_slice(&height.to_le_bytes());
    info.extend_from_slice(&1u16.to_le_bytes());
    info.extend_from_slice(&bits.to_le_bytes());
    info.extend_from_slice(&compression.to_le_bytes());
    info.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
    info.extend_from_slice(&2835u32.to_le_bytes());
    info.extend_from_slice(&2835u32.to_le_bytes());
    info.extend_from_slice(&colours_used.to_le_bytes());
    info.extend_from_slice(&0u32.to_le_bytes());
    info.extend_from_slice(extra);
    let target = (size as usize).max(info.len());
    info.resize(target, 0);
    let offset = 14 + info.len() + table.len();
    let mut out = Vec::new();
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((offset + pixels.len()) as u32).to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(offset as u32).to_le_bytes());
    out.extend_from_slice(&info);
    out.extend_from_slice(table);
    out.extend_from_slice(pixels);
    out
}

/// A colour table of `RGBQUAD`s, blue first.
fn quads(colours: &[[u8; 3]]) -> Vec<u8> {
    colours.iter().flat_map(|&[r, g, b]| [b, g, r, 0]).collect()
}

fn indexed(img: &BmpImage) -> (&[u8], &[u8]) {
    match &img.pixels {
        ImagePixels::Indexed {
            palette, indices, ..
        } => (palette, indices),
        other => panic!("expected an indexed image, got {other:?}"),
    }
}

const FOUR: [[u8; 3]; 4] = [[0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]];

// ---- geometry ----------------------------------------------------------

#[test]
fn rows_are_stored_bottom_up_and_padded_to_four_bytes() {
    // 3 x 2 at eight bits: three index bytes and one of padding per row, and
    // the first stored row is the *bottom* one.
    let pixels = [1, 2, 3, 0xEE, 0, 1, 2, 0xEE];
    let file = bmp(40, 3, 2, 8, 0, 4, &[], &quads(&FOUR), &pixels);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert_eq!((img.width, img.height), (3, 2));
    let (palette, indices) = indexed(&img);
    assert_eq!(indices, [0, 1, 2, 1, 2, 3]);
    // Padded with black out to 2^8 entries.
    assert_eq!(palette.len(), 256 * 3);
    assert_eq!(&palette[..12], [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
    assert!(img.complete);
    assert!(img.warnings.is_empty());
}

#[test]
fn a_negative_height_is_top_down() {
    let pixels = [1, 2, 3, 0, 0, 1, 2, 0];
    let file = bmp(40, 3, -2, 8, 0, 4, &[], &quads(&FOUR), &pixels);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert_eq!(indexed(&img).1, [1, 2, 3, 0, 1, 2]);
}

#[test]
fn one_two_and_four_bit_indices_are_read_most_significant_first() {
    // 1 bit: 10110 then padding.
    let file = bmp(
        40,
        5,
        1,
        1,
        0,
        2,
        &[],
        &quads(&FOUR[..2]),
        &[0b1011_0000, 0, 0, 0],
    );
    assert_eq!(
        indexed(&bmp_decode(&file, &CAP).unwrap()).1,
        [1, 0, 1, 1, 0]
    );
    // 2 bits: 3, 2, 1, 0, 1.
    let file = bmp(
        40,
        5,
        1,
        2,
        0,
        4,
        &[],
        &quads(&FOUR),
        &[0b1110_0100, 0b0100_0000, 0, 0],
    );
    assert_eq!(
        indexed(&bmp_decode(&file, &CAP).unwrap()).1,
        [3, 2, 1, 0, 1]
    );
    // 4 bits: 1, 2, 3.
    let file = bmp(40, 3, 1, 4, 0, 4, &[], &quads(&FOUR), &[0x12, 0x30, 0, 0]);
    assert_eq!(indexed(&bmp_decode(&file, &CAP).unwrap()).1, [1, 2, 3]);
}

#[test]
fn the_core_header_has_sixteen_bit_dimensions_and_three_byte_entries() {
    let mut info = Vec::new();
    info.extend_from_slice(&12u32.to_le_bytes());
    info.extend_from_slice(&2u16.to_le_bytes());
    info.extend_from_slice(&1u16.to_le_bytes());
    info.extend_from_slice(&1u16.to_le_bytes());
    info.extend_from_slice(&8u16.to_le_bytes());
    let mut table = Vec::new();
    for i in 0..256u32 {
        // RGBTRIPLE: blue, green, red.
        table.extend_from_slice(&[i as u8, 0, 255 - i as u8]);
    }
    let offset = 14 + info.len() + table.len();
    let mut file = b"BM".to_vec();
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&0u32.to_le_bytes());
    file.extend_from_slice(&(offset as u32).to_le_bytes());
    file.extend_from_slice(&info);
    file.extend_from_slice(&table);
    file.extend_from_slice(&[5, 250, 0, 0]);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    let (palette, indices) = indexed(&img);
    assert_eq!(indices, [5, 250]);
    assert_eq!(&palette[15..18], [250, 0, 5]);
}

// ---- direct colour -----------------------------------------------------

#[test]
fn twenty_four_bits_are_blue_green_red() {
    let pixels = [10, 20, 30, 40, 50, 60, 0, 0];
    let file = bmp(40, 2, 1, 24, 0, 0, &[], &[], &pixels);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.pixels, ImagePixels::Rgb(vec![30, 20, 10, 60, 50, 40]));
}

#[test]
fn sixteen_bit_bi_rgb_is_five_five_five_scaled_to_nearest() {
    // Red 31, green 16, blue 1 in X1R5G5B5.
    let v: u16 = (31 << 10) | (16 << 5) | 1;
    let mut pixels = v.to_le_bytes().to_vec();
    pixels.extend_from_slice(&[0, 0]);
    let file = bmp(40, 1, 1, 16, 0, 0, &[], &[], &pixels);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    // 16 x 255 / 31 = 131.6 and 1 x 255 / 31 = 8.2.
    assert_eq!(img.pixels, ImagePixels::Rgb(vec![255, 132, 8]));
}

#[test]
fn the_unused_byte_of_a_32_bit_bi_rgb_pixel_is_not_alpha() {
    let file = bmp(40, 1, 1, 32, 0, 0, &[], &[], &[1, 2, 3, 0x40]);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.pixels, ImagePixels::Rgb(vec![3, 2, 1]));
}

#[test]
fn bitfields_after_an_info_header_are_read_and_an_alpha_mask_makes_rgba() {
    // `BI_ALPHABITFIELDS`: four masks after a forty-byte header. Red in the
    // low byte, alpha in the high one — an order nothing could guess.
    let masks: Vec<u8> = [0x0000_00FFu32, 0x0000_FF00, 0x00FF_0000, 0xFF00_0000]
        .iter()
        .flat_map(|m| m.to_le_bytes())
        .collect();
    let mut file = bmp(40, 1, 1, 32, 6, 0, &[], &masks, &[9, 8, 7, 6]);
    // `bmp` counted the masks as a colour table, which puts them exactly
    // where `BI_ALPHABITFIELDS` says they are.
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.pixels, ImagePixels::Rgba(vec![9, 8, 7, 6]));

    // And `BI_BITFIELDS` with three masks is opaque whatever the fourth byte.
    let three = &masks[..12];
    file = bmp(40, 1, 1, 32, 3, 0, &[], three, &[9, 8, 7, 6]);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.pixels, ImagePixels::Rgb(vec![9, 8, 7]));
}

#[test]
fn a_v5_header_carries_its_masks_inside_itself() {
    let mut extra = Vec::new();
    for m in [0x0000_F800u32, 0x0000_07E0, 0x0000_001F, 0] {
        extra.extend_from_slice(&m.to_le_bytes());
    }
    // 5-6-5: red 31, green 63, blue 0.
    let v: u16 = (31 << 11) | (63 << 5);
    let mut pixels = v.to_le_bytes().to_vec();
    pixels.extend_from_slice(&[0, 0]);
    let file = bmp(124, 1, 1, 16, 3, 0, &extra, &[], &pixels);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.pixels, ImagePixels::Rgb(vec![255, 255, 0]));
}

// ---- RLE -----------------------------------------------------------------

#[test]
fn rle8_runs_literals_and_the_escapes_decode() {
    // 4 x 2, bottom row first: a run of three 1s and one literal 2, EOL; then
    // a literal run of three (3, 2, 1) padded to a word, one more 0, EOB.
    let stream = [
        3, 1, 1, 2, 0, 0, // run of three, run of one, EOL
        0, 3, 3, 2, 1, 0, // absolute: three bytes and a pad byte
        1, 0, // run of one 0
        0, 1, // EOB
    ];
    let file = bmp(40, 4, 2, 8, 1, 4, &[], &quads(&FOUR), &stream);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert_eq!(indexed(&img).1, [3, 2, 1, 0, 1, 1, 1, 2]);
    assert!(img.complete);
    assert!(img.warnings.is_empty(), "{:?}", img.warnings);
}

#[test]
fn rle4_alternates_nibbles_high_first() {
    let stream = [
        5, 0x12, // 1 2 1 2 1
        0, 0, // EOL
        0, 3, 0x32, 0x10, // absolute: 3 2 1, two bytes, already a word
        2, 0x33, // 3 3
        0, 1,
    ];
    let file = bmp(40, 5, 2, 4, 2, 4, &[], &quads(&FOUR), &stream);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert_eq!(indexed(&img).1, [3, 2, 1, 3, 3, 1, 2, 1, 2, 1]);
}

#[test]
fn a_delta_leaves_pixels_undefined_and_says_so() {
    // Skip two right and one up, then one pixel, EOB.
    let stream = [0, 2, 2, 1, 1, 3, 0, 1];
    let file = bmp(40, 4, 2, 8, 1, 4, &[], &quads(&FOUR), &stream);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert_eq!(indexed(&img).1, [0, 0, 3, 0, 0, 0, 0, 0]);
    assert!(img.warnings.contains(&Warning::BmpRleUndefinedPixels));
    assert!(img.complete, "the file said where it ended");
}

#[test]
fn a_run_past_its_row_is_clipped_not_wrapped() {
    let stream = [6, 2, 0, 1];
    let file = bmp(40, 4, 2, 8, 1, 4, &[], &quads(&FOUR), &stream);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    // The bottom row is four 2s and the top row was never written.
    assert_eq!(indexed(&img).1, [0, 0, 0, 0, 2, 2, 2, 2]);
    assert!(img.warnings.contains(&Warning::BmpRleOverrun));
}

#[test]
fn an_rle_stream_cut_off_is_incomplete() {
    let stream = [2, 1, 0, 3, 1];
    let file = bmp(40, 4, 1, 8, 1, 4, &[], &quads(&FOUR), &stream);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert!(!img.complete);
    assert!(img.warnings.contains(&Warning::TruncatedInput));

    // And one that simply stops, with no marker and rows still to come.
    let stream = [4, 1];
    let file = bmp(40, 4, 2, 8, 1, 4, &[], &quads(&FOUR), &stream);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert!(!img.complete);
    assert!(img.warnings.contains(&Warning::EarlyEod));
}

// ---- leniencies ----------------------------------------------------------

#[test]
fn an_index_past_the_table_is_black_and_warned() {
    let file = bmp(40, 2, 1, 8, 0, 2, &[], &quads(&FOUR[1..3]), &[1, 7, 0, 0]);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    let (palette, indices) = indexed(&img);
    assert_eq!(indices, [1, 7]);
    assert_eq!(&palette[21..24], [0, 0, 0]);
    assert!(img.warnings.contains(&Warning::BmpPaletteIndexOutOfRange));
}

#[test]
fn a_short_pixel_array_is_incomplete() {
    let file = bmp(40, 2, 2, 24, 0, 0, &[], &[], &[1, 2, 3, 4, 5, 6, 0, 0, 7]);
    let img = bmp_decode(&file, &CAP).expect("decodes");
    assert!(!img.complete);
    assert!(img.warnings.contains(&Warning::TruncatedInput));
}

// ---- a file in the pixels' place -------------------------------------------

/// **`BI_JPEG` and `BI_PNG`: the picture is that of the file in the pixels'
/// place**, `biSizeImage` bytes of it, of its own size and top row first,
/// whatever `biBitCount` and the sign of `biHeight` say.
#[test]
fn a_jpeg_or_a_png_in_a_bitmap_is_its_picture() {
    let (width, height) = (20u32, 9u32);
    let samples: Vec<u8> = (0..width * height * 3).map(|at| (at * 7) as u8).collect();
    for colour in [crate::JpegSourceColour::Gray, crate::JpegSourceColour::Rgb] {
        let stride = 20 * usize::from(colour.components());
        let source = crate::JpegSource {
            width,
            height,
            colour,
            stride,
            data: &samples[..stride * 9],
        };
        let jpeg = crate::jpeg_encode(&source, &crate::JpegOptions::default());
        let jpeg = jpeg.expect("it encodes");
        let own = crate::jpeg_decode(&jpeg, 1 << 20).expect("it decodes").data;
        for (rows, bits) in [(9, 0), (-9, 24)] {
            let mut file = bmp(40, 20, rows, bits, 4, 0, &[], &[], &jpeg);
            file.extend_from_slice(b"what follows is no part of it");
            let img = bmp_decode(&file, &CAP).expect("decodes");
            assert_eq!((img.width, img.height), (width, height));
            assert!(img.complete && img.warnings.is_empty());
            match (&img.pixels, colour) {
                (ImagePixels::Rgb(data), crate::JpegSourceColour::Rgb) => assert_eq!(data, &own),
                (
                    ImagePixels::Indexed {
                        palette, indices, ..
                    },
                    _,
                ) => {
                    assert_eq!(indices, &own);
                    assert!((0..=255u8).all(|v| palette[3 * usize::from(v)..][..3] == [v; 3]));
                }
                (other, _) => panic!("{colour:?} came back as {other:?}"),
            }
        }
        let cut = bmp(40, 20, 9, 0, 4, 0, &[], &[], &jpeg[..jpeg.len() - 60]);
        assert!(!bmp_decode(&cut, &CAP).expect("decodes").complete);
    }

    // Each layout of a PNG, and sixteen bits a sample to the nearest of eight.
    let deep: Vec<u8> = samples.iter().flat_map(|&s| [s, 0x90]).collect();
    let nearest = |s: u8| ((u32::from(s) * 256 + 0x90) * 255 + 32_767) / 65_535;
    // Table 11.1's colour types: grey, with alpha, a colour, with alpha.
    for (colour_type, bits, channels) in [
        (0u8, 8u8, 1usize),
        (4, 8, 2),
        (2, 8, 3),
        (6, 8, 4),
        (2, 16, 3),
    ] {
        let count = 5 * 3 * channels;
        let data = if bits == 16 {
            &deep[..2 * count]
        } else {
            &samples[..count]
        };
        let png = png_of((5, 3), colour_type, bits, data);
        let img = bmp_decode(&bmp(40, 5, 3, 0, 5, 0, &[], &[], &png), &CAP).expect("decodes");
        for (at, own) in samples[..count].chunks_exact(channels).enumerate() {
            let own: Vec<u8> = match bits {
                16 => own.iter().map(|&s| nearest(s) as u8).collect(),
                _ => own.to_vec(),
            };
            let expect = match own[..] {
                [v] => [v, v, v, 255],
                [v, a] => [v, v, v, a],
                [r, g, b] => [r, g, b, 255],
                [r, g, b, a] => [r, g, b, a],
                _ => unreachable!(),
            };
            assert_eq!(
                img.pixels.rgba_at(at),
                Some(expect),
                "colour type {colour_type} at {bits}"
            );
        }
    }
}

/// A PNG of one colour type and depth, from this crate's writer.
fn png_of((width, height): (u32, u32), colour_type: u8, bit_depth: u8, data: &[u8]) -> Vec<u8> {
    let format = crate::PngFormat {
        width,
        height,
        colour_type,
        bit_depth,
        palette: &[],
        transparency: None,
        profile: None,
    };
    let stride = data.len() / height as usize;
    crate::png_encode_samples(&format, stride, data).expect("it encodes")
}

/// The bounds are the embedded file's as well as the header's: neither the
/// bitmap's few pixels nor the caller's ceiling lets a larger picture through.
#[test]
fn a_picture_larger_than_its_bitmap_says_is_held_to_the_same_ceiling() {
    let samples = vec![7u8; 64 * 64];
    let png = png_of((64, 64), 0, 8, &samples);
    let file = bmp(40, 1, 1, 0, 5, 0, &[], &[], &png);
    let img = bmp_decode(&file, &Limits::new(64 * 64)).expect("decodes");
    assert_eq!((img.width, img.height), (64, 64), "the PNG's own size");
    assert!(matches!(
        bmp_decode(&file, &Limits::new(64 * 64 - 1)),
        Err(BmpError::Png(PngError::ExceedsOutputLimit { .. }))
    ));
}

// ---- ink -------------------------------------------------------------------

/// **`BI_CMYK`, `BI_CMYKRLE8` and `BI_CMYKRLE4` (MS-WMF 2.1.1.7) are ink**: four
/// bytes a pixel or a table's entry, black first and cyan last as
/// `BM_CMYKQUADS` has them, handed out cyan first.
#[test]
fn a_bitmap_of_ink_is_handed_out_as_ink() {
    let quads = [4, 3, 2, 1, 8, 7, 6, 5];
    let img = bmp_decode(&bmp(40, 2, 1, 32, 11, 0, &[], &[], &quads), &CAP).expect("decodes");
    assert_eq!(img.pixels, ImagePixels::Cmyk(vec![1, 2, 3, 4, 5, 6, 7, 8]));

    // The same two inks by a table, uncompressed and in both run lengths; what
    // the table lacks is black.
    for (bits, compression, stream, indices) in [
        (8u16, 11u32, &[1u8, 0, 1, 0][..], vec![1u8, 0, 1]),
        (4, 11, &[0x10, 0x10, 0, 0], vec![1, 0, 1]),
        (1, 11, &[0b1010_0000, 0, 0, 0], vec![1, 0, 1]),
        (8, 12, &[2, 1, 1, 0, 0, 1], vec![1, 1, 0]),
        (4, 13, &[3, 0x10, 0, 1], vec![1, 0, 1]),
    ] {
        let file = bmp(40, 3, 1, bits, compression, 2, &[], &quads, stream);
        let img = bmp_decode(&file, &CAP).expect("decodes");
        let mut palette = vec![1, 2, 3, 4, 5, 6, 7, 8];
        palette.extend([0, 0, 0, 255].repeat((1 << bits) - 2));
        let what = format!("{bits} bits, {compression}");
        assert_eq!(
            img.pixels,
            ImagePixels::IndexedCmyk { palette, indices },
            "{what}"
        );
        assert!(img.complete && img.warnings.is_empty(), "{what}");
    }
}

// ---- OS/2 2.x's two codings -------------------------------------------------

/// **RLE24 is the run lengths of `BI_RLE8` with three bytes to a pixel**, blue
/// first: a run, an end of line, a move, three pixels as they are and a byte
/// that fills up their word, and the end. OS/2 2.x's 64-byte header has it as 4,
/// and so may one of the 40 that Windows writes too.
#[test]
fn rle24_is_run_lengths_of_three_bytes_a_pixel() {
    let stream = [
        &[4, 0x16, 0xD4, 0x6F, 1, 1, 2, 3, 0, 0][..], // the bottom row, and its end
        &[0, 2, 1, 1],                                // one right and one up
        &[0, 3, 10, 11, 12, 20, 21, 22, 30, 31, 32, 0],
        &[1, 0xE4, 0xE5, 0xE6],
        &[0, 1],
    ]
    .concat();
    let black = [0, 0, 0];
    let expect = [
        // The move leaves the middle row's all undefined, and the top's first.
        [
            black,
            [12, 11, 10],
            [22, 21, 20],
            [32, 31, 30],
            [0xE6, 0xE5, 0xE4],
        ],
        [black; 5],
        [
            [0x6F, 0xD4, 0x16],
            [0x6F, 0xD4, 0x16],
            [0x6F, 0xD4, 0x16],
            [0x6F, 0xD4, 0x16],
            [3, 2, 1],
        ],
    ];
    for size in [64, 40, 20] {
        let mut file = bmp(40, 5, 3, 24, 4, 0, &[], &[], &stream);
        let shift = size as i64 - 40;
        if shift != 0 {
            let head = file[14..54].to_vec();
            let mut info = head;
            info.resize(size as usize, 0);
            info[..4].copy_from_slice(&(size as u32).to_le_bytes());
            let at = (14 + size) as u32;
            file = [&file[..10], &at.to_le_bytes(), &info, &stream].concat();
        }
        let img = bmp_decode(&file, &CAP).expect("decodes");
        assert_eq!(
            img.pixels,
            ImagePixels::Rgb(expect.concat().concat()),
            "{size}"
        );
        assert_eq!(img.warnings, [Warning::BmpRleUndefinedPixels], "{size}");
        assert!(img.complete, "{size}");
    }
    // Cut inside a run's three bytes, and inside the literal pixels.
    for kept in [3, 18] {
        let img = bmp_decode(&bmp(64, 5, 3, 24, 4, 0, &[], &[], &stream[..kept]), &CAP);
        let img = img.expect("decodes");
        assert!(!img.complete, "{kept}");
        assert!(img.warnings.contains(&Warning::TruncatedInput), "{kept}");
    }
}

/// **Huffman 1D is a fax's rows** (T.4 4.1.1), bottom row first, white index 0
/// and black index 1: `1011` is a white run of four, `10` a black one of three,
/// `1000` a white one of three, `0011 0101` a white one of none and
/// `0000 100` a black one of ten. The end-of-lines, `0000 0000 0001`, may stand
/// before each row and six of them after the last, or be left out.
#[test]
fn huffman_1d_is_the_rows_of_a_fax() {
    let eol = "000000000001";
    let (bottom, top) = ("1011101000", "001101010000100");
    let packed = |bits: String| -> Vec<u8> {
        let whole = bits.len().next_multiple_of(8);
        let bits = format!("{bits:0<whole$}");
        let byte = |byte: &[u8]| byte.iter().fold(0, |held, bit| held << 1 | (bit & 1));
        bits.as_bytes().chunks(8).map(byte).collect()
    };
    let framed = packed([eol, bottom, eol, top, &eol.repeat(6)].concat());
    let bare = packed([bottom, top].concat());
    let expect = [[1u8; 10], [0, 0, 0, 0, 1, 1, 1, 0, 0, 0]].concat();
    for stream in [&framed, &bare] {
        for size in [64, 40] {
            let file = bmp(size, 10, 2, 1, 3, 2, &[], &quads(&FOUR[..2]), stream);
            let img = bmp_decode(&file, &CAP).expect("decodes");
            assert_eq!(indexed(&img).1, expect, "{size}");
            assert!(
                img.complete && img.warnings.is_empty(),
                "{size}: {:?}",
                img.warnings
            );
        }
    }
    let cut = bmp(64, 10, 2, 1, 3, 2, &[], &quads(&FOUR[..2]), &framed[..3]);
    assert!(!bmp_decode(&cut, &CAP).expect("decodes").complete);
}

/// 3 and 4 are Windows' numbers too: the depth of a header that either may have
/// written tells whose they are, and a JPEG by its first bytes.
#[test]
fn a_number_of_both_is_read_by_the_depth_it_is_of() {
    // Bit fields at the depth of a Huffman 1D in a header only Windows writes.
    let masks = [0xF800u32, 0x07E0, 0x001F].map(u32::to_le_bytes).concat();
    let file = bmp(108, 8, 1, 1, 3, 2, &masks, &quads(&FOUR[..2]), &[0; 4]);
    assert_eq!(
        bmp_decode(&file, &CAP),
        Err(BmpError::UnsupportedBitDepth(1))
    );
    // The number of RLE24, the depth of it, and a JPEG.
    let file = bmp(40, 8, 1, 24, 4, 0, &[], &[], &[0xFF, 0xD8, 0xFF, 0xD9]);
    assert!(matches!(bmp_decode(&file, &CAP), Err(BmpError::Jpeg(_))));
    // OS/2's own header with Windows' depth of the bit fields.
    let file = bmp(64, 8, 1, 32, 3, 0, &[], &[], &[0; 32]);
    assert_eq!(
        bmp_decode(&file, &CAP),
        Err(BmpError::UnsupportedBitDepth(32))
    );
}

// ---- refusals, every one reached -------------------------------------------

#[test]
fn every_refusal_is_reached_by_name() {
    assert_eq!(bmp_decode(b"GIF89a", &CAP), Err(BmpError::NotBmp));
    assert_eq!(bmp_decode(b"BM\0\0", &CAP), Err(BmpError::NotBmp));

    let mut cut = bmp(40, 1, 1, 24, 0, 0, &[], &[], &[0; 4]);
    cut.truncate(30);
    assert_eq!(bmp_decode(&cut, &CAP), Err(BmpError::TruncatedHeader));

    let odd = bmp(40, 1, 1, 24, 0, 0, &[], &[], &[0; 4]);
    let mut odd = odd;
    odd[14..18].copy_from_slice(&200u32.to_le_bytes());
    assert_eq!(
        bmp_decode(&odd, &CAP),
        Err(BmpError::UnsupportedHeader(200))
    );

    let file = bmp(40, 0, 1, 24, 0, 0, &[], &[], &[]);
    assert!(matches!(
        bmp_decode(&file, &CAP),
        Err(BmpError::BadDimensions { width: 0, .. })
    ));
    let file = bmp(40, 1, 0, 24, 0, 0, &[], &[], &[]);
    assert!(matches!(
        bmp_decode(&file, &CAP),
        Err(BmpError::BadDimensions { height: 0, .. })
    ));

    // scRGB, and RLE8 at a depth it cannot carry.
    let file = bmp(40, 1, 1, 64, 0, 0, &[], &[], &[0; 8]);
    assert_eq!(
        bmp_decode(&file, &CAP),
        Err(BmpError::UnsupportedBitDepth(64))
    );
    let file = bmp(40, 1, 1, 4, 1, 0, &[], &quads(&FOUR), &[0; 4]);
    assert_eq!(
        bmp_decode(&file, &CAP),
        Err(BmpError::UnsupportedBitDepth(4))
    );

    // Ink at a depth it has not, and OS/2's codings at any but their own.
    for (size, bits, compression) in [(40, 24, 11), (40, 4, 12), (64, 8, 4), (64, 4, 3)] {
        let file = bmp(
            size,
            1,
            1,
            bits,
            compression,
            0,
            &[],
            &quads(&FOUR),
            &[0; 4],
        );
        assert_eq!(
            bmp_decode(&file, &CAP),
            Err(BmpError::UnsupportedBitDepth(bits)),
            "{compression} at {bits}"
        );
    }

    // A number that is nobody's, and a JPEG and a PNG that are none.
    let file = bmp(40, 1, 1, 24, 9, 0, &[], &[], &[0; 4]);
    assert_eq!(
        bmp_decode(&file, &CAP),
        Err(BmpError::UnsupportedCompression(9))
    );
    let file = bmp(40, 1, 1, 0, 4, 0, &[], &[], &[0; 4]);
    assert_eq!(
        bmp_decode(&file, &CAP),
        Err(BmpError::Jpeg(JpegError::NotJpeg))
    );
    let file = bmp(40, 1, 1, 0, 5, 0, &[], &[], &[0; 4]);
    assert_eq!(
        bmp_decode(&file, &CAP),
        Err(BmpError::Png(PngError::NotPng))
    );

    // A split mask.
    let masks: Vec<u8> = [0x0000_0F0Fu32, 0x0000_F000, 0x00FF_0000]
        .iter()
        .flat_map(|m| m.to_le_bytes())
        .collect();
    let file = bmp(40, 1, 1, 32, 3, 0, &[], &masks, &[0; 4]);
    assert_eq!(bmp_decode(&file, &CAP), Err(BmpError::BadBitfields));

    // An indexed image whose table is squeezed out by `bfOffBits`.
    let mut file = bmp(40, 1, 1, 8, 0, 0, &[], &[], &[0; 4]);
    assert_eq!(bmp_decode(&file, &CAP), Err(BmpError::NoPalette));
    file[10..14].copy_from_slice(&9999u32.to_le_bytes());
    assert_eq!(bmp_decode(&file, &CAP), Err(BmpError::BadDataOffset(9999)));

    let file = bmp(40, 4, 4, 24, 0, 0, &[], &[], &[0; 64]);
    assert_eq!(
        bmp_decode(&file, &Limits::new(10)),
        Err(BmpError::ExceedsOutputLimit {
            bytes: 48,
            limit: 10
        })
    );
}

/// **A bitmap is told from a text that begins with the same two letters** by its
/// info header, from its first thirty bytes, whether or not the decoder goes on
/// to refuse it.
#[test]
fn a_bitmap_is_told_from_a_text_by_its_info_header() {
    for size in [16, 40, 48, 52, 56, 64, 108, 124] {
        let file = bmp(size, 3, -2, 24, 0, 0, &[], &[], &[0; 24]);
        assert!(is_bmp(&file[..30]), "a header of {size} bytes");
        assert!(!is_bmp(&file[..29]), "{size}: cut before its depth ends");
    }
    let core = |bits: u8| {
        [
            b"BM",
            &[0; 12][..],
            &[12, 0, 0, 0, 2, 0, 1, 0, 1, 0, bits, 0],
        ]
        .concat()
    };
    assert!(
        is_bmp(&core(8)),
        "OS/2 1.x's, whose fields are of two bytes"
    );
    // Bitmaps the decoder refuses by name are bitmaps: a PNG inside one, and
    // scRGB.
    for (bits, compression) in [(0, 5), (64, 0)] {
        let file = bmp(40, 1, 1, bits, compression, 0, &[], &[], &[0; 8]);
        assert!(bmp_decode(&file, &CAP).is_err() && is_bmp(&file), "{bits}");
    }

    let not = [
        (
            "a text",
            b"BMW reports a record year, and so on, for ever and ever".to_vec(),
        ),
        (
            "another format",
            b"\x89PNG\r\n\x1a\n and what follows it, and so on".to_vec(),
        ),
        ("zeros after the letters", [b"BM", &[0; 60][..]].concat()),
        (
            "cut before its info header",
            bmp(40, 1, 1, 24, 0, 0, &[], &[], &[0; 4])[..14].to_vec(),
        ),
        (
            "a size past them all",
            bmp(200, 1, 1, 24, 0, 0, &[], &[], &[0; 4]),
        ),
        ("no width", bmp(40, 0, 1, 24, 0, 0, &[], &[], &[0; 4])),
        (
            "a width below none",
            bmp(40, -1, 1, 24, 0, 0, &[], &[], &[0; 4]),
        ),
        ("no height", bmp(40, 1, 0, 24, 0, 0, &[], &[], &[0; 4])),
        (
            "a depth nobody has",
            bmp(40, 1, 1, 13, 0, 0, &[], &[], &[0; 4]),
        ),
        ("a depth nobody has, in the core header", core(13)),
    ];
    for (what, bytes) in not {
        assert!(!is_bmp(&bytes), "{what}");
    }
}

#[test]
fn an_image_past_the_sample_cap_is_refused_before_it_allocates() {
    // 2^31 - 1 square at three components: about 1.4 x 10^19 samples, from a
    // fifty-four byte file.
    let file = bmp(40, i32::MAX, i32::MAX, 24, 0, 0, &[], &[], &[]);
    let Err(BmpError::TooManySamples { samples, max }) = bmp_decode(&file, &CAP) else {
        panic!("the sample cap did not fire");
    };
    assert_eq!(max, MAX_BMP_SAMPLES);
    assert!(samples > MAX_BMP_SAMPLES);

    // One index past it, so the cap is a bound rather than an order of
    // magnitude. 8192 x 8192 x 1 is exactly 2^26 indices, and at that size it
    // is the *caller's* ceiling that answers — the cap let it through — while
    // one more row is the cap's own refusal. Nothing is allocated either way.
    let at = bmp(40, 8192, 8192, 8, 0, 1, &[], &quads(&FOUR[..1]), &[]);
    assert!(matches!(
        bmp_decode(&at, &CAP),
        Err(BmpError::ExceedsOutputLimit {
            bytes: 67_108_864,
            ..
        })
    ));
    let over = bmp(40, 8192, 8193, 8, 0, 1, &[], &quads(&FOUR[..1]), &[]);
    assert!(matches!(
        bmp_decode(&over, &Limits::new(usize::MAX)),
        Err(BmpError::TooManySamples { .. })
    ));
    // And a top-down height of `i32::MIN` does not overflow on the way.
    let file = bmp(40, 1, i32::MIN, 24, 0, 0, &[], &[], &[]);
    assert!(matches!(
        bmp_decode(&file, &CAP),
        Err(BmpError::TooManySamples { .. })
    ));
}
