//! What the PNG encoder is held to, before PngSuite ever sees it.
//!
//! # The two things a writer's own tests cannot do
//!
//! A test in this file can read the bytes back with [`super::super::png_decode`]
//! and find them unchanged, and that proves the pair self-consistent and
//! nothing more — gap 18 milestone 6's JPEG 2000 plane count is the standing
//! record of what that is worth. So the assertions here are of two kinds and
//! neither is a round trip through our own decoder:
//!
//! 1. **The container is asserted against ISO/IEC 15948's own text**, byte
//!    offset by byte offset: the signature, IHDR first with the fields 11.2.2
//!    names in the order it names them, IEND last and empty, and every chunk's
//!    CRC recomputed here over the type and the data.
//! 2. **The filtered stream is asserted against 9.2 by hand**, on images small
//!    enough that the right answer can be written out literally — which is
//!    what catches a filter emitted under the wrong type byte, the defect a
//!    round trip through a decoder sharing the same table cannot see.
//!
//! The third leg, and the one that reaches every colour type and bit depth, is
//! `tests/png_suite.rs`: 176 files produced by an encoder nobody here wrote,
//! decoded, re-encoded and unfiltered again by a transcription of 9.2 living
//! in that test rather than in this crate.

use super::*;
use crate::png::{png_decode, png_scan, PngColour, PNG_SIGNATURE};
use crate::{crc32, Limits};

const CAP: Limits = Limits::new(1 << 22);

/// A source over a tightly packed buffer — stride equal to the row.
fn packed<'a>(width: u32, height: u32, colour: PngColour, data: &'a [u8]) -> PngSource<'a> {
    PngSource {
        width,
        height,
        colour,
        stride: width as usize * colour.components() as usize,
        data,
    }
}

/// Walks a file the way 5.3 says to, returning `(type, data)` in file order.
///
/// Written here rather than reached for from `png.rs` on purpose: this is a
/// test of what the writer emitted, and asking the reader what it made of it
/// would check only that the two agree.
fn walk(file: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    assert_eq!(&file[..8], &PNG_SIGNATURE, "5.2's eight-byte signature");
    let mut out = Vec::new();
    let mut at = 8usize;
    while at + 12 <= file.len() {
        let len = u32::from_be_bytes([file[at], file[at + 1], file[at + 2], file[at + 3]]) as usize;
        let kind = [file[at + 4], file[at + 5], file[at + 6], file[at + 7]];
        let data = file[at + 8..at + 8 + len].to_vec();
        let declared = u32::from_be_bytes([
            file[at + 8 + len],
            file[at + 9 + len],
            file[at + 10 + len],
            file[at + 11 + len],
        ]);
        // 5.3: over the type and the data, and not over the length.
        let mut body = Vec::from(kind);
        body.extend_from_slice(&data);
        assert_eq!(
            declared,
            crc32(&body),
            "chunk {} carries the wrong CRC",
            String::from_utf8_lossy(&kind)
        );
        out.push((kind, data));
        at += 12 + len;
    }
    assert_eq!(at, file.len(), "a chunk ran off the end of the file");
    out
}

/// The inflated contents of every IDAT, concatenated the way 10.3 says one
/// zlib stream may be.
fn filtered_stream(file: &[u8]) -> Vec<u8> {
    let mut idat = Vec::new();
    for (kind, data) in walk(file) {
        if &kind == b"IDAT" {
            idat.extend_from_slice(&data);
        }
    }
    let (data, complete) = crate::inflate::flate_bytes(
        &idat,
        &CAP,
        crate::Tail::Nothing,
        &mut crate::Warnings::default(),
    );
    assert!(complete, "the IDAT zlib stream did not inflate whole");
    data
}

// --- the container ------------------------------------------------------

/// 5.2, 5.6 and 11.2: the signature, IHDR first with 11.2.2's thirteen bytes,
/// IEND last and empty, and nothing else in a file this writer produces.
#[test]
fn the_container_is_the_one_clause_5_and_clause_11_describe() {
    let file = png_encode(&packed(2, 3, PngColour::Rgb, &[7u8; 18])).expect("a 2 x 3 RGB");
    assert_eq!(
        &file[..8],
        &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
    );

    let chunks = walk(&file);
    let kinds: Vec<String> = chunks
        .iter()
        .map(|(k, _)| String::from_utf8_lossy(k).into_owned())
        .collect();
    assert_eq!(kinds, vec!["IHDR", "IDAT", "IEND"]);

    let (_, ihdr) = &chunks[0];
    assert_eq!(ihdr.len(), 13, "11.2.2's IHDR is thirteen bytes");
    assert_eq!(&ihdr[0..4], &2u32.to_be_bytes(), "width");
    assert_eq!(&ihdr[4..8], &3u32.to_be_bytes(), "height");
    assert_eq!(ihdr[8], 8, "bit depth");
    assert_eq!(ihdr[9], 2, "colour type 2, truecolour");
    assert_eq!(
        ihdr[10], 0,
        "compression method 0, the zlib deflate of 10.3"
    );
    assert_eq!(ihdr[11], 0, "filter method 0, the five filters of 9.2");
    assert_eq!(ihdr[12], 0, "interlace method 0, one raster");

    assert!(chunks[2].1.is_empty(), "IEND carries no data");
}

/// The CRC covers the **type and the data**, and not the length.
///
/// A checksum over `length || type || data` is self-consistent: a writer and a
/// reader that shared the mistake would agree on every file and no other
/// program in the world would read one. So the number is recomputed here from
/// the two covered slices and compared against the wrong reading as well, to
/// show the two are not the same number.
#[test]
fn the_crc_covers_the_type_and_the_data_and_not_the_length() {
    let file = png_encode(&packed(1, 1, PngColour::Grey, &[0x5A])).expect("a 1 x 1 grey");
    for (kind, data) in walk(&file) {
        let mut right = Vec::from(kind);
        right.extend_from_slice(&data);
        let mut wrong = (data.len() as u32).to_be_bytes().to_vec();
        wrong.extend_from_slice(&right);
        if !data.is_empty() {
            assert_ne!(
                crc32(&right),
                crc32(&wrong),
                "the two readings coincide, so this test proves nothing"
            );
        }
    }
    // And the file the walk accepted is the one `png_scan` accepts, which is
    // the same check from the other side: a critical chunk whose CRC is wrong
    // is `PngError::ChunkCrc` there.
    assert!(png_scan(&file).is_ok());
}

/// The IDAT payload is exactly the fast level's zlib stream of the filtered
/// stream — no second wrapper, no re-framing, nothing between — though the
/// writer fed it a row at a time, and a byte for each row's type.
#[test]
fn the_idat_is_the_fast_levels_zlib_stream_of_the_filtered_stream() {
    let data: Vec<u8> = (0..64u8).collect();
    let file = png_encode(&packed(8, 8, PngColour::Grey, &data)).expect("an 8 x 8 grey");
    let mut idat = Vec::new();
    for (kind, body) in walk(&file) {
        if &kind == b"IDAT" {
            idat.extend_from_slice(&body);
        }
    }
    assert_eq!(
        idat,
        crate::zlib_compress_at(&filtered_stream(&file), DeflateLevel::Fast)
    );
}

// --- Table 11.1 ---------------------------------------------------------

/// Each of the four layouts this writer emits carries the colour type Table
/// 11.1 gives it, and the pairing with depth 8 is one the table permits.
///
/// The four numbers are written out rather than derived, because deriving them
/// from the component count is the plausible version that is wrong: grey+alpha
/// has two components and is type **4** while truecolour has three and is type
/// **2**, so any ordering by width disagrees with the table.
#[test]
fn every_layout_carries_table_11_1s_own_colour_type() {
    const EXPECT: [(PngColour, u8, usize); 4] = [
        (PngColour::Grey, 0, 1),
        (PngColour::Rgb, 2, 3),
        (PngColour::GreyAlpha, 4, 2),
        (PngColour::Rgba, 6, 4),
    ];
    for (colour, want, components) in EXPECT {
        assert_eq!(colour.components() as usize, components, "{colour:?}");
        assert!(
            crate::colour_type_depth_is_legal(want, 8),
            "colour type {want} at depth 8 is not in Table 11.1"
        );
        let data = vec![0x33u8; components * 2];
        let file = png_encode(&packed(2, 1, colour, &data)).expect("two pixels");
        assert_eq!(walk(&file)[0].1[9], want, "{colour:?}: IHDR colour type");
        // And the header the decoder reads back agrees, which is the claim a
        // consumer actually depends on.
        let header = png_scan(&file).expect("valid").header;
        assert_eq!(header.colour_type, want);
        assert_eq!(header.bit_depth, 8);
        assert!(!header.interlaced);
    }
}

// --- clause 9.2 ---------------------------------------------------------

/// A one-row image whose bytes rise by one: **Sub** predicts every byte after
/// the first exactly, so its filtered row is all ones and no other filter can
/// beat a sum of `width - 1`.
///
/// The type byte is asserted to be **1** and the row to the literal bytes 9.2
/// gives, so a Sub row emitted under any other tag fails here even though a
/// decoder unfiltering with the wrong formula would still be self-consistent
/// with an encoder that filtered with it.
#[test]
fn a_ramp_row_is_filtered_as_sub_and_tagged_as_one() {
    let row: Vec<u8> = (0..16u8).collect();
    let file = png_encode(&packed(16, 1, PngColour::Grey, &row)).expect("a ramp");
    let stream = filtered_stream(&file);
    assert_eq!(stream.len(), 17, "one tag plus sixteen bytes");
    assert_eq!(stream[0], 1, "9.2 type 1, Sub");
    assert_eq!(stream[1], 0, "the first byte has no left neighbour");
    assert!(stream[2..].iter().all(|&b| b == 1), "every step is +1");
}

/// Rows identical to the one above them: **Up** zeroes all of them, so every
/// row after the first is tagged **2** and is all zeroes.
#[test]
fn identical_rows_are_filtered_as_up_and_tagged_as_two() {
    let row = [10u8, 90, 200, 7];
    let mut data = Vec::new();
    for _ in 0..4 {
        data.extend_from_slice(&row);
    }
    let file = png_encode(&packed(4, 4, PngColour::Grey, &data)).expect("four equal rows");
    let stream = filtered_stream(&file);
    assert_eq!(stream.len(), 20);
    for y in 1..4 {
        let at = y * 5;
        assert_eq!(stream[at], 2, "row {y}: 9.2 type 2, Up");
        assert_eq!(&stream[at + 1..at + 5], &[0, 0, 0, 0], "row {y}");
    }
}

/// 9.2's five formulas, applied by hand to a three-pixel grey image, checked
/// against what the encoder actually emitted for each row.
///
/// The point is the **tag**, not the bytes: a filtered row and its type byte
/// have to agree, and an encoder that computed Average and wrote 4 produces a
/// file every decoder in the world reads as noise while a round trip through a
/// decoder making the same substitution reads it back perfectly.
#[test]
fn the_emitted_tag_names_the_formula_that_was_applied() {
    // A raster with no structure any one filter dominates, so several rows
    // choose differently and several tags get exercised at once.
    let data: [u8; 12] = [0, 40, 200, 3, 41, 190, 90, 90, 90, 255, 1, 128];
    let file = png_encode(&packed(4, 3, PngColour::Grey, &data)).expect("a 4 x 3 grey");
    let stream = filtered_stream(&file);
    assert_eq!(stream.len(), 15);

    let mut prior = [0u8; 4];
    for y in 0..3usize {
        let tag = stream[y * 5];
        let got = &stream[y * 5 + 1..y * 5 + 5];
        let row: [u8; 4] = data[y * 4..y * 4 + 4].try_into().expect("four bytes");
        // 9.2, Table 9.1 — the filtering direction, transcribed here and not
        // called from the encoder.
        let mut want = [0u8; 4];
        for i in 0..4usize {
            let x = row[i];
            let a = if i >= 1 { row[i - 1] } else { 0 };
            let b = prior[i];
            let c = if i >= 1 { prior[i - 1] } else { 0 };
            want[i] = match tag {
                0 => x,
                1 => x.wrapping_sub(a),
                2 => x.wrapping_sub(b),
                3 => x.wrapping_sub(((u16::from(a) + u16::from(b)) / 2) as u8),
                4 => {
                    let (ai, bi, ci) = (i32::from(a), i32::from(b), i32::from(c));
                    let p = ai + bi - ci;
                    let (pa, pb, pc) = ((p - ai).abs(), (p - bi).abs(), (p - ci).abs());
                    let pred = if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    };
                    x.wrapping_sub(pred)
                }
                other => panic!("row {y} was tagged {other}, which 9.2 does not define"),
            };
        }
        assert_eq!(got, want, "row {y} was tagged {tag} and is not that filter");
        prior = row;
    }
}

/// The heuristic is 12.8's: the **signed** sum of absolute differences.
///
/// Read unsigned, a filtered byte of `0xFF` scores 255 — the worst there is —
/// when it is a difference of minus one and the best prediction a filter can
/// make. So an image whose rows each step *down* by one is the case that parts
/// the two readings: Sub produces `0xFF` everywhere, which the signed rule
/// scores at `width - 1` and the unsigned rule at `255 x (width - 1)`, and only
/// the signed rule picks it.
#[test]
fn the_filter_choice_reads_a_filtered_byte_as_signed() {
    let row: Vec<u8> = (0..16u8).map(|i| 200 - i).collect();
    let file = png_encode(&packed(16, 1, PngColour::Grey, &row)).expect("a falling ramp");
    let stream = filtered_stream(&file);
    assert_eq!(stream[0], 1, "Sub, chosen only if 0xFF reads as -1");
    assert!(stream[2..].iter().all(|&b| b == 0xFF));

    // And the scoring function itself, on the two bytes that decide it.
    assert_eq!(cost_of(&[0xFF]), 1, "-1");
    assert_eq!(cost_of(&[0x80]), 128, "-128, the largest magnitude");
    assert_eq!(cost_of(&[0x7F]), 127);
    assert_eq!(cost_of(&[0x00]), 0);
}

/// A tie goes to the lower-numbered filter, so the choice does not depend on
/// the order five candidates happen to be visited in (ruling 4).
///
/// A single black pixel is the smallest image where every filter scores zero.
#[test]
fn a_tie_between_filters_resolves_to_the_lowest_numbered_one() {
    let file = png_encode(&packed(1, 1, PngColour::Grey, &[0])).expect("one black pixel");
    assert_eq!(filtered_stream(&file), vec![0, 0], "type 0, None");
}

/// Two encodes of the same raster are the same bytes, and a padded buffer
/// encodes to the same file as the packed one it pads (ruling 4).
#[test]
fn the_same_raster_encodes_to_the_same_bytes_every_time() {
    let data: Vec<u8> = (0..120u8).map(|i| i.wrapping_mul(37)).collect();
    let once = png_encode(&packed(10, 4, PngColour::Rgb, &data)).expect("a 10 x 4 RGB");
    let twice = png_encode(&packed(10, 4, PngColour::Rgb, &data)).expect("again");
    assert_eq!(once, twice);
}

// --- the stride ---------------------------------------------------------

/// **Padding is not pixels.** A buffer whose stride exceeds its row length
/// holds bytes that are not part of the image, and an encoder reading the
/// raster as one contiguous run writes them — shifting every row after the
/// first and producing a sheared picture that is still a valid PNG.
///
/// Nothing in this engine pads today, which is exactly why the fixture is
/// here: a `Canvas` that starts padding would make the defect appear with no
/// test failing.
#[test]
fn a_padded_stride_is_not_read_as_pixels() {
    let rows: [[u8; 3]; 3] = [[1, 2, 3], [4, 5, 6], [7, 8, 9]];
    let mut padded = Vec::new();
    for r in rows {
        padded.extend_from_slice(&r);
        // Values a contiguous read would mistake for pixels, and which no row
        // of the image contains.
        padded.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD, 0xEE]);
    }
    let file = png_encode(&PngSource {
        width: 3,
        height: 3,
        colour: PngColour::Grey,
        stride: 8,
        data: &padded,
    })
    .expect("a padded 3 x 3 grey");

    let packed_file =
        png_encode(&packed(3, 3, PngColour::Grey, &[1, 2, 3, 4, 5, 6, 7, 8, 9])).expect("packed");
    assert_eq!(
        file, packed_file,
        "the padding changed the file, so it was written as pixels"
    );
    let image = png_decode(&file, &CAP).expect("valid");
    assert_eq!(image.data, vec![1, 2, 3, 4, 5, 6, 7, 8, 9]);
}

/// A buffer that stops at the last pixel is complete: the final row is charged
/// at its own width and not at the stride.
#[test]
fn a_buffer_ending_at_the_final_pixel_is_enough() {
    let mut data = vec![1u8, 2, 3, 0, 0];
    data.extend_from_slice(&[4, 5, 6]);
    let file = png_encode(&PngSource {
        width: 3,
        height: 2,
        colour: PngColour::Grey,
        stride: 5,
        data: &data,
    })
    .expect("the last row may stop at its last pixel");
    assert_eq!(
        png_decode(&file, &CAP).expect("valid").data,
        vec![1, 2, 3, 4, 5, 6]
    );
}

// --- the refusals -------------------------------------------------------

/// Each [`PngEncodeError`] is reached, because a variant nothing can produce is
/// a claim rather than a check.
#[test]
fn every_refusal_is_reachable() {
    for (width, height) in [(0u32, 4u32), (4, 0), (0, 0)] {
        assert_eq!(
            png_encode(&PngSource {
                width,
                height,
                colour: PngColour::Grey,
                stride: 4,
                data: &[0u8; 16],
            }),
            Err(PngEncodeError::BadDimensions { width, height })
        );
    }

    assert_eq!(
        png_encode(&PngSource {
            width: 4,
            height: 2,
            colour: PngColour::Rgb,
            // A row is twelve bytes; eleven would overlap the next.
            stride: 11,
            data: &[0u8; 64],
        }),
        Err(PngEncodeError::ShortStride {
            stride: 11,
            row_bytes: 12
        })
    );

    assert_eq!(
        png_encode(&packed(4, 4, PngColour::Rgba, &[0u8; 63])),
        Err(PngEncodeError::ShortData { have: 63, need: 64 })
    );

    // And every one says which number was wrong, so a caller can act on it.
    for e in [
        PngEncodeError::BadDimensions {
            width: 0,
            height: 1,
        },
        PngEncodeError::ShortStride {
            stride: 1,
            row_bytes: 2,
        },
        PngEncodeError::ShortData { have: 1, need: 2 },
        PngEncodeError::RowCount { height: 2, rows: 3 },
    ] {
        assert!(!e.to_string().is_empty());
    }
}

/// 11.2.2's ceiling is honoured on the way out as well as on the way in: a
/// dimension past `2^31 - 1` is refused without a buffer being asked for.
#[test]
fn a_dimension_past_clause_11_2_2s_ceiling_is_refused() {
    assert_eq!(
        png_encode(&PngSource {
            width: MAX_DIMENSION + 1,
            height: 1,
            colour: PngColour::Grey,
            stride: 1 << 31,
            data: &[0u8; 4],
        }),
        Err(PngEncodeError::BadDimensions {
            width: MAX_DIMENSION + 1,
            height: 1
        })
    );
}

// --- what a reader makes of it ------------------------------------------

/// The one round trip in this file, kept small and labelled for what it is
/// worth: it shows the two halves of this crate agree, which is a necessary
/// condition and not evidence about the standard. The evidence is
/// `tests/png_suite.rs`.
#[test]
fn a_file_this_writer_produced_reads_back_through_this_crates_decoder() {
    for colour in [
        PngColour::Grey,
        PngColour::GreyAlpha,
        PngColour::Rgb,
        PngColour::Rgba,
    ] {
        let n = colour.components() as usize;
        let data: Vec<u8> = (0..(7 * 5 * n) as u32)
            .map(|i| (i.wrapping_mul(97) >> 1) as u8)
            .collect();
        let file = png_encode(&packed(7, 5, colour, &data)).expect("a 7 x 5");
        let image = png_decode(&file, &CAP).expect("valid");
        assert_eq!(image.width, 7);
        assert_eq!(image.height, 5);
        assert_eq!(image.colour, colour);
        assert_eq!(image.bits_per_component, 8);
        assert_eq!(image.data, data, "{colour:?}");
        assert!(image.complete);
        // Ruling 10: a file this engine wrote must take no leniency at all
        // from this engine's reader.
        assert!(
            image.warnings.is_empty(),
            "{colour:?}: {:?}",
            image.warnings
        );
    }
}

/// Alpha survives. A `GreyAlpha` or `Rgba` raster whose alpha varies comes
/// back with the same alpha, which an encoder that wrote the colour channels
/// and dropped the last one would fail while still producing a valid picture.
#[test]
fn a_varying_alpha_channel_survives_the_write() {
    let data: Vec<u8> = vec![
        10, 0, // grey 10, transparent
        20, 128, // grey 20, half
        30, 255, // grey 30, opaque
    ];
    let file = png_encode(&packed(3, 1, PngColour::GreyAlpha, &data)).expect("grey+alpha");
    assert_eq!(png_decode(&file, &CAP).expect("valid").data, data);

    let rgba: Vec<u8> = vec![1, 2, 3, 0, 4, 5, 6, 77, 7, 8, 9, 255];
    let file = png_encode(&packed(3, 1, PngColour::Rgba, &rgba)).expect("RGBA");
    assert_eq!(png_decode(&file, &CAP).expect("valid").data, rgba);
}

// --- one pass, and the stream as it is written ------------------------------

/// The choice the encoder made before the one pass: each of the five filters
/// applied to the row and costed, the first of the cheapest kept.
fn five_passes(row: &[u8], prior: &[u8], bpp: usize) -> u8 {
    let mut candidate = vec![0u8; row.len()];
    let (mut best_kind, mut best_cost) = (0u8, u64::MAX);
    for kind in FILTERS {
        filter_row(kind, row, prior, bpp, &mut candidate);
        let cost = cost_of(&candidate);
        if cost < best_cost {
            best_cost = cost;
            best_kind = kind;
        }
    }
    best_kind
}

/// A seeded stream of numbers.
fn seeded(mut state: u64) -> impl FnMut() -> u64 {
    move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    }
}

/// The one pass's five sums are the five costs the five passes took, filter
/// by filter, and it picks the filter they picked, ties included: on random
/// rows and natural ones — flat, a ramp, a falling ramp, ink dotted on white,
/// a row repeating the one above — under a random row above and under the
/// zero row above the first, where None ties Up and Sub ties Paeth, at one to
/// four bytes a pixel and widths from one pixel up.
#[test]
fn the_one_pass_cost_chooses_what_five_passes_chose() {
    let mut next = seeded(0x9E37_79B9_7F4A_7C15);
    let mut chosen = [0usize; 5];
    for bpp in 1..=4 {
        for width in [1usize, 2, 3, 7, 64, 333] {
            let len = width * bpp;
            let random = |next: &mut dyn FnMut() -> u64| -> Vec<u8> {
                (0..len).map(|_| next() as u8).collect()
            };
            let above = random(&mut next);
            let rows = [
                random(&mut next),
                vec![200u8; len],
                (0..len).map(|i| i as u8).collect(),
                (0..len).map(|i| 250u8.wrapping_sub(i as u8)).collect(),
                (0..len)
                    .map(|i| if i % 7 == 3 { 24 } else { 255 })
                    .collect(),
                above.clone(),
                vec![0u8; len],
            ];
            for prior in [above.clone(), vec![0u8; len]] {
                for row in &rows {
                    let sums = costs(row, &prior, bpp);
                    let mut filtered = vec![0u8; len];
                    for kind in FILTERS {
                        filter_row(kind, row, &prior, bpp, &mut filtered);
                        assert_eq!(
                            sums[usize::from(kind)],
                            cost_of(&filtered),
                            "filter {kind}, {bpp} bytes a pixel, {width} wide"
                        );
                    }
                    let kind = cheapest(&sums);
                    assert_eq!(
                        kind,
                        five_passes(row, &prior, bpp),
                        "{row:?} under {prior:?}"
                    );
                    chosen[usize::from(kind)] += 1;
                }
            }
        }
    }
    assert!(
        chosen.iter().all(|&n| n > 0),
        "every filter is chosen somewhere: {chosen:?}"
    );
}

/// The IDAT chunks of a large image are cut as the deflater emits: every
/// chunk but the last holds 64 KiB or more, none is empty, and together they
/// are the fast level's zlib stream of the filtered rows.
#[test]
fn the_idat_is_cut_into_chunks_as_the_deflater_emits() {
    let mut next = seeded(17);
    let (width, height) = (300u32, 300u32);
    let data: Vec<u8> = (0..width * height * 3).map(|_| next() as u8).collect();
    let file = png_encode(&packed(width, height, PngColour::Rgb, &data)).expect("a noisy page");
    let idats: Vec<Vec<u8>> = walk(&file)
        .into_iter()
        .filter(|(kind, _)| kind == b"IDAT")
        .map(|(_, data)| data)
        .collect();
    assert!(idats.len() > 2, "{} chunks", idats.len());
    let (last, full) = idats.split_last().expect("chunks");
    assert!(full.iter().all(|chunk| chunk.len() >= IDAT_SIZE));
    assert!(!last.is_empty());
    assert_eq!(
        idats.concat(),
        crate::zlib_compress_at(&filtered_stream(&file), DeflateLevel::Fast)
    );
    assert_eq!(png_decode(&file, &CAP).expect("valid").data, data);
}

/// The writer holds no buffer sized from the image: three rows, the
/// deflater's fixed state and the file. On a flat page of 2 000 by 2 000
/// RGBA, sixteen million bytes whose file is small, that is a few per cent
/// of the image, and it includes the file.
#[test]
fn the_writer_holds_rows_its_deflater_and_its_file() {
    let (width, height) = (2_000u32, 2_000u32);
    let data = vec![0x7Fu8; (width * height * 4) as usize];
    let (file, held) =
        png_encode_counted(&packed(width, height, PngColour::Rgba, &data)).expect("a flat page");
    assert_eq!(held.image_scratch, 0, "no whole-image buffer");
    assert!(held.peak >= file.len() + 3 * (width as usize * 4));
    assert!(
        held.peak < data.len() / 20,
        "{} bytes held for an image of {}",
        held.peak,
        data.len()
    );
    assert_eq!(
        png_encode(&packed(width, height, PngColour::Rgba, &data)),
        Ok(file)
    );
}

// --- rows in bands --------------------------------------------------------

/// A raster of `width` by `height` in `colour`, `pad` bytes of junk after
/// each row: its left half noise, then a ramp and a flat quarter, so every
/// filter and both stored and coded blocks have rows to choose and the noise
/// fills several IDAT chunks, and the junk differs from the pixels so that
/// reading it would show.
fn banded_raster(width: u32, height: u32, colour: PngColour, pad: usize, seed: u64) -> Vec<u8> {
    let mut next = seeded(seed);
    let n = colour.components() as usize;
    let row = width as usize * n;
    let mut data = Vec::with_capacity((row + pad) * height as usize);
    for y in 0..height as usize {
        for x in 0..width as usize {
            for c in 0..n {
                let value = if x < width as usize / 2 {
                    next() as u8
                } else if x < 3 * width as usize / 4 {
                    (x + 3 * y + 17 * c) as u8
                } else {
                    0xC8
                };
                data.push(value);
            }
        }
        data.extend(core::iter::repeat_n(0x5A, pad));
    }
    data
}

/// `data` written through a [`PngWriter`] in bands of `band` rows, the output
/// drained after every call as a sink would drain it, each call's bytes
/// required to be whole chunks.
fn written_in_bands(layout: &PngLayout, stride: usize, data: &[u8], band: u32) -> Vec<u8> {
    let mut file = Vec::new();
    let mut out = Vec::new();
    let mut writer = PngWriter::new(layout, &mut out).expect("a picture");
    file.append(&mut out);
    let mut top = 0u32;
    while top < layout.height {
        let rows = band.min(layout.height - top);
        let from = top as usize * stride;
        writer
            .rows(
                &PngRows {
                    rows,
                    stride,
                    data: &data[from..],
                },
                &mut out,
            )
            .expect("a band of the picture");
        whole_chunks(&out);
        file.append(&mut out);
        top += rows;
        assert_eq!(writer.rows_left(), layout.height - top);
    }
    writer.finish(&mut out).expect("every row was handed over");
    whole_chunks(&out);
    file.append(&mut out);
    file
}

/// `bytes`, appended by one call of the writer, as whole chunks: each a
/// length, a type, that many bytes and a CRC over the type and the data, and
/// nothing left over, so a caller may drain its output after any call.
fn whole_chunks(bytes: &[u8]) {
    let mut at = 0usize;
    while at < bytes.len() {
        assert!(at + 12 <= bytes.len(), "a chunk's head cut off");
        let len =
            u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize;
        assert!(at + 12 + len <= bytes.len(), "a chunk cut off");
        let declared = u32::from_be_bytes([
            bytes[at + 8 + len],
            bytes[at + 9 + len],
            bytes[at + 10 + len],
            bytes[at + 11 + len],
        ]);
        assert_eq!(
            declared,
            crc32(&bytes[at + 4..at + 8 + len]),
            "a chunk's CRC"
        );
        at += 12 + len;
    }
}

/// **A PNG written in bands is the PNG written whole** (RC-16.2,
/// `docs/design/banded-output.md`): rasters of the four colour types, tight
/// and padded, several IDAT chunks long, written in bands of one row, of
/// every prime height up to 61 and of all rows at once, are `png_encode`'s
/// bytes for the raster whole: the same writes reach the deflater whatever
/// band a row arrives in, so the same chunks close at the same places. A
/// raster whose rows pass `FEED`, so that each row is fed in pieces, does too.
#[test]
fn a_png_written_in_bands_is_the_png_written_whole() {
    let primes = [
        2u32, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61,
    ];
    let (width, height) = (307u32, 251u32);
    let mut chunked = 0;
    for colour in [
        PngColour::Grey,
        PngColour::GreyAlpha,
        PngColour::Rgb,
        PngColour::Rgba,
    ] {
        for pad in [0usize, 5] {
            let n = colour.components() as usize;
            let stride = width as usize * n + pad;
            let data = banded_raster(width, height, colour, pad, 0x51 + pad as u64);
            let whole = png_encode(&PngSource {
                width,
                height,
                colour,
                stride,
                data: &data,
            })
            .expect("the raster encodes whole");
            let idats = walk(&whole)
                .iter()
                .filter(|(kind, _)| kind == b"IDAT")
                .count();
            if idats > 1 {
                chunked += 1;
            }
            let layout = PngLayout {
                width,
                height,
                colour,
            };
            for band in core::iter::once(1).chain(primes).chain([height]) {
                assert_eq!(
                    written_in_bands(&layout, stride, &data, band),
                    whole,
                    "{colour:?}, {pad} bytes of padding, bands of {band}"
                );
            }
        }
    }
    assert!(
        chunked >= 4,
        "too few rasters span several IDAT chunks to test the framing: {chunked}"
    );

    // Rows longer than a feed: each is handed to the deflater in pieces.
    let (wide, rows) = (17_000u32, 5u32);
    let data = banded_raster(wide, rows, PngColour::Rgba, 3, 9);
    let stride = wide as usize * 4 + 3;
    assert!(wide as usize * 4 > FEED, "a row of several feeds");
    let whole = png_encode(&PngSource {
        width: wide,
        height: rows,
        colour: PngColour::Rgba,
        stride,
        data: &data,
    })
    .expect("the wide raster encodes");
    let layout = PngLayout {
        width: wide,
        height: rows,
        colour: PngColour::Rgba,
    };
    for band in [1u32, 2, 3, 5] {
        assert_eq!(
            written_in_bands(&layout, stride, &data, band),
            whole,
            "wide rows in bands of {band}"
        );
    }
}

/// **A writer refuses rows its picture does not have, and takes nothing of a
/// refused band**: more rows than are left, at once or after the bands so
/// far, and a finish short of the height are each
/// [`PngEncodeError::RowCount`], counting the rows handed over; a band whose
/// stride overlaps its rows or whose buffer is short is refused as
/// `png_encode` refuses a raster; no refusal appends a byte, and the writer
/// goes on to write the file the picture whole writes. A band of no rows is
/// nothing, whatever it carries, and a writer for no picture writes nothing.
#[test]
fn a_writer_refuses_rows_its_picture_does_not_have() {
    let (width, height) = (9u32, 6u32);
    let colour = PngColour::Rgb;
    let stride = 27usize;
    let data = banded_raster(width, height, colour, 0, 3);
    let layout = PngLayout {
        width,
        height,
        colour,
    };
    let whole = png_encode(&packed(width, height, colour, &data)).expect("whole");
    let band = |rows: u32, top: u32| PngRows {
        rows,
        stride,
        data: &data[top as usize * stride..],
    };

    let mut file = Vec::new();
    let mut writer = PngWriter::new(&layout, &mut file).expect("a picture");
    assert_eq!(
        writer.rows(&band(7, 0), &mut file),
        Err(PngEncodeError::RowCount { height: 6, rows: 7 }),
        "seven rows at once"
    );
    writer.rows(&band(4, 0), &mut file).expect("four rows");
    let after_four = file.len();
    assert_eq!(
        writer.rows(&band(3, 3), &mut file),
        Err(PngEncodeError::RowCount { height: 6, rows: 7 }),
        "three more after four"
    );
    assert_eq!(
        writer.rows(
            &PngRows {
                rows: 2,
                stride: 26,
                data: &data[4 * stride..],
            },
            &mut file
        ),
        Err(PngEncodeError::ShortStride {
            stride: 26,
            row_bytes: 27
        })
    );
    assert_eq!(
        writer.rows(
            &PngRows {
                rows: 2,
                stride,
                data: &data[4 * stride..4 * stride + 53],
            },
            &mut file
        ),
        Err(PngEncodeError::ShortData { have: 53, need: 54 })
    );
    assert_eq!(
        writer.rows(
            &PngRows {
                rows: 0,
                stride: 0,
                data: &[],
            },
            &mut file
        ),
        Ok(()),
        "no rows are nothing"
    );
    assert_eq!(file.len(), after_four, "a refusal appended bytes");
    assert_eq!(writer.rows_left(), 2);
    writer.rows(&band(2, 4), &mut file).expect("the last two");
    writer.finish(&mut file).expect("every row");
    assert_eq!(file, whole, "the refusals left their mark on the file");

    // Finished short.
    let mut out = Vec::new();
    let mut short = PngWriter::new(&layout, &mut out).expect("a picture");
    short.rows(&band(5, 0), &mut out).expect("five rows");
    let before = out.len();
    assert_eq!(
        short.finish(&mut out),
        Err(PngEncodeError::RowCount { height: 6, rows: 5 })
    );
    assert_eq!(out.len(), before, "a refused finish appended bytes");

    // A writer for no picture writes nothing.
    let mut nothing = Vec::new();
    assert!(matches!(
        PngWriter::new(
            &PngLayout {
                width: 0,
                height: 4,
                colour
            },
            &mut nothing
        ),
        Err(PngEncodeError::BadDimensions {
            width: 0,
            height: 4
        })
    ));
    assert!(nothing.is_empty());
    assert!(!PngEncodeError::RowCount { height: 6, rows: 7 }
        .to_string()
        .is_empty());
}

/// **The chunk's bound is the design's**: one write appends at most 137 516
/// bytes and the open chunk holds at most 203 059
/// (`docs/design/banded-output.md`), and a picture whose whole stream is
/// shorter reserves its chunk at that instead.
#[test]
fn the_open_chunk_is_reserved_at_its_bound() {
    assert_eq!(WRITE_BOUND, 137_516);
    assert_eq!(CHUNK_BOUND, 203_059);
    let small = PngLayout {
        width: 3,
        height: 2,
        colour: PngColour::Rgb,
    };
    // Two rows of nine bytes and their type bytes, 20 bytes at 9 bits, one
    // block's 10 bits, the stream's six bytes and the chunk's eight.
    assert_eq!(
        small.chunk_capacity(),
        8 + 6 + (20 * 9 + 10_usize).div_ceil(8)
    );
    let large = PngLayout {
        width: 2_480,
        height: 3_509,
        colour: PngColour::Rgb,
    };
    assert_eq!(large.chunk_capacity(), CHUNK_BOUND);
    let mut out = Vec::new();
    let writer = PngWriter::new(&small, &mut out).expect("a picture");
    assert!(
        writer.held().peak < 400_000 + 64,
        "a small picture holds the deflater and a small chunk: {}",
        writer.held().peak
    );
}

/// **A writer holds three rows, its deflater and one chunk**, whatever the
/// picture's height: on a noisy raster written in bands and drained as it
/// goes, what it reports holding at most is at least its three rows and at
/// most those, the deflater's fixed state and the chunk
/// `docs/design/banded-output.md` bounds (65 535 bytes of data before a
/// write, 137 516 one write appends, and the chunk's eight bytes of length
/// and type), with no buffer sized from the image, at ten times the height as
/// at once.
#[test]
fn a_writer_holds_three_rows_its_deflater_and_one_chunk() {
    let width = 600u32;
    let row = width as usize * 4;
    // The deflater's 393 216 bytes of tables, window and symbols, and its
    // fields, under 400 000.
    let bound = 3 * row + 400_000 + 8 + 65_535 + 137_516;
    for height in [60u32, 600] {
        let data = banded_raster(width, height, PngColour::Rgba, 0, 77);
        let layout = PngLayout {
            width,
            height,
            colour: PngColour::Rgba,
        };
        let mut out = Vec::new();
        let mut writer = PngWriter::new(&layout, &mut out).expect("a picture");
        let mut top = 0;
        while top < height {
            let rows = 37.min(height - top);
            writer
                .rows(
                    &PngRows {
                        rows,
                        stride: row,
                        data: &data[top as usize * row..],
                    },
                    &mut out,
                )
                .expect("a band");
            // Drained, as a sink drains it.
            out.clear();
            top += rows;
        }
        let during = writer.held();
        let held = writer.finish(&mut out).expect("every row");
        assert_eq!(held.image_scratch, 0, "no buffer sized from the image");
        assert_eq!(during.image_scratch, 0);
        assert!(held.peak >= during.peak, "the peak went down");
        assert!(held.peak >= 3 * row, "{} under three rows", held.peak);
        assert!(
            held.peak <= bound,
            "{height} rows high: {} held, past {bound}",
            held.peak
        );
    }
}

/// **A one-bit picture is written as greyscale of bit depth 1**: IHDR says
/// depth 1 and colour type 0 (Table 11.1), each row is `ceil(width / 8)`
/// bytes filtered a byte at a time, and the raster read back is the bits'
/// samples, 255 where a bit is set — 10 by 3 pixels, a row that ends inside
/// its second byte, from a padded buffer whose padding is not written.
#[test]
fn a_bilevel_picture_is_greyscale_of_depth_one() {
    let stride = 4;
    let rows: [[u8; 4]; 3] = [
        [0b1010_1010, 0b1100_0000, 0xEE, 0xEE],
        [0b1111_1111, 0b0100_0000, 0xEE, 0xEE],
        [0b0000_0001, 0b1000_0000, 0xEE, 0xEE],
    ];
    let data: Vec<u8> = rows.iter().flatten().copied().collect();
    let file = png_encode_bilevel(10, 3, stride, &data).expect("a picture");
    assert_eq!(&file[..8], &PNG_SIGNATURE);
    // The IHDR's data starts at 16: width, height, then depth and type.
    assert_eq!(&file[16..20], &10u32.to_be_bytes());
    assert_eq!(&file[20..24], &3u32.to_be_bytes());
    assert_eq!((file[24], file[25]), (1, 0), "bit depth 1, greyscale");
    let image = png_decode(&file, &CAP).expect("valid");
    assert_eq!(
        (image.width, image.height, image.colour),
        (10, 3, PngColour::Grey)
    );
    let expected: Vec<u8> = rows
        .iter()
        .flat_map(|row| {
            (0..10).map(move |x| {
                let bit = (row[x / 8] >> (7 - x % 8)) & 1;
                if bit == 1 {
                    255
                } else {
                    0
                }
            })
        })
        .collect();
    assert_eq!(image.data, expected);
    assert!(matches!(
        png_encode_bilevel(0, 3, stride, &data),
        Err(PngEncodeError::BadDimensions { .. })
    ));
    assert!(matches!(
        png_encode_bilevel(40, 3, stride, &data),
        Err(PngEncodeError::ShortStride { .. })
    ));
}

/// **A profile is carried in an `iCCP` chunk right after IHDR**
/// (ISO/IEC 15948 11.3.3.3): its name, a null, compression method 0 and the
/// profile as a zlib stream that inflates to the bytes given; every other
/// chunk as the file had it, and the samples unchanged; and no file for
/// bytes that are no PNG this module wrote, or a name 11.3.3.3 does not
/// allow.
#[test]
fn a_profile_is_carried_in_an_iccp_chunk_after_the_header() {
    let data = [10u8, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120];
    let file = png_encode(&packed(2, 2, PngColour::Rgb, &data)).expect("a picture");
    let profile: Vec<u8> = (0..600u32).map(|i| (i * 7 % 251) as u8).collect();
    let carried = png_with_profile(&file, b"ICC profile", &profile).expect("a file");
    let chunks = walk(&carried);
    let before = walk(&file);
    assert_eq!(&chunks[0].0, b"IHDR");
    assert_eq!(chunks[0].1, before[0].1);
    assert_eq!(&chunks[1].0, b"iCCP");
    let payload = &chunks[1].1;
    let name_end = payload.iter().position(|&b| b == 0).expect("a null");
    assert_eq!(&payload[..name_end], b"ICC profile");
    assert_eq!(payload[name_end + 1], 0, "compression method 0");
    let (inflated, complete) = crate::inflate::flate_bytes(
        &payload[name_end + 2..],
        &CAP,
        crate::Tail::Nothing,
        &mut crate::Warnings::default(),
    );
    assert!(complete);
    assert_eq!(inflated, profile);
    assert_eq!(&chunks[2..], &before[1..], "every other chunk as it was");
    let image = png_decode(&carried, &CAP).expect("valid");
    assert_eq!(image.data, data);
    assert_eq!(
        png_with_profile(b"not a png", b"ICC profile", &profile),
        None
    );
    assert_eq!(png_with_profile(&file, b"", &profile), None);
    assert_eq!(png_with_profile(&file, &[b'a'; 80], &profile), None);
    assert_eq!(png_with_profile(&file, b"tab\there", &profile), None);
}

// --- every pair Table 11.1 permits ----------------------------------------

/// ISO/IEC 15948 Table 11.1, transcribed here rather than read from the crate:
/// each colour type with every bit depth it permits — fifteen pairs.
const TABLE_11_1: [(u8, &[u8]); 5] = [
    (0, &[1, 2, 4, 8, 16]),
    (2, &[8, 16]),
    (3, &[1, 2, 4, 8]),
    (4, &[8, 16]),
    (6, &[8, 16]),
];

/// Table 11.1's samples a pixel for a colour type, transcribed likewise.
fn samples_a_pixel(colour_type: u8) -> usize {
    match colour_type {
        0 | 3 => 1,
        4 => 2,
        2 => 3,
        6 => 4,
        other => panic!("colour type {other} is not in Table 11.1"),
    }
}

/// Sets the `index`-th sample of a scanline at `depth` bits: 7.2's packing,
/// most significant first below eight bits, big-endian at sixteen.
fn put_sample(row: &mut [u8], index: usize, depth: u8, value: u16) {
    match depth {
        16 => row[index * 2..index * 2 + 2].copy_from_slice(&value.to_be_bytes()),
        8 => row[index] = value as u8,
        d => {
            let per = 8 / usize::from(d);
            let shift = 8 - usize::from(d) * (index % per + 1);
            row[index / per] |= (value as u8) << shift;
        }
    }
}

/// ISO/IEC 15948 9.2's **reconstruction** formulas, transcribed from the
/// clause and not called from the crate, over rows of `row_bytes` and a filter
/// unit of `bpp` — "the number of bytes per complete pixel, rounding up to
/// one" — so a filter emitted under the wrong unit for a depth fails here.
fn unfilter_by_clause_9_2(stream: &[u8], row_bytes: usize, height: usize, bpp: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(row_bytes * height);
    let mut prior = vec![0u8; row_bytes];
    let mut at = 0usize;
    for _ in 0..height {
        let kind = stream[at];
        let filt = &stream[at + 1..at + 1 + row_bytes];
        at += 1 + row_bytes;
        let mut recon = vec![0u8; row_bytes];
        for i in 0..row_bytes {
            let a = if i >= bpp { recon[i - bpp] } else { 0 };
            let b = prior[i];
            let c = if i >= bpp { prior[i - bpp] } else { 0 };
            recon[i] = match kind {
                0 => filt[i],
                1 => filt[i].wrapping_add(a),
                2 => filt[i].wrapping_add(b),
                3 => filt[i].wrapping_add(((u16::from(a) + u16::from(b)) / 2) as u8),
                4 => {
                    let (ai, bi, ci) = (i32::from(a), i32::from(b), i32::from(c));
                    let p = ai + bi - ci;
                    let (pa, pb, pc) = ((p - ai).abs(), (p - bi).abs(), (p - ci).abs());
                    let predictor = if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    };
                    filt[i].wrapping_add(predictor)
                }
                other => panic!("filter type {other}, which 9.2 does not define"),
            };
        }
        out.extend_from_slice(&recon);
        prior = recon;
    }
    assert_eq!(at, stream.len(), "the filtered stream has bytes left over");
    out
}

/// **Every pair Table 11.1 permits round-trips at its own depth** (FT-29.2):
/// a raster of each of the fifteen pairs, 13 pixels wide so that a row below
/// eight bits ends inside a byte, from a buffer whose stride pads each row
/// with bytes that are not samples, is written by [`png_encode_samples`] —
/// IHDR carrying the pair, `PLTE` for an indexed image and a suggested one
/// for truecolour with alpha, `tRNS` in each form a colour type takes, in
/// 5.6's order — and read back through [`png_scan`], inflate and 9.2's
/// reconstruction transcribed here, which returns the same samples, the same
/// palette and the same transparency; and this crate's decoder takes each
/// file with no leniency (ruling 10).
#[test]
fn every_table_11_1_pair_round_trips_at_its_own_depth() {
    let mut next = seeded(0x2902);
    let (width, height) = (13u32, 7u32);
    let mut pairs = 0;
    for (colour_type, depths) in TABLE_11_1 {
        for &bit_depth in depths {
            pairs += 1;
            let label = format!("colour type {colour_type} at {bit_depth} bits");
            assert!(
                crate::colour_type_depth_is_legal(colour_type, bit_depth),
                "{label}"
            );
            let channels = samples_a_pixel(colour_type);
            let bits = width as usize * channels * usize::from(bit_depth);
            let row_bytes = bits.div_ceil(8);
            let stride = row_bytes + 3;
            // An indexed image's palette as long as its depth indexes, and at
            // eight bits shorter than that, so every index stays inside it.
            let entries = match colour_type {
                3 => (1usize << bit_depth).min(200),
                6 => 4,
                _ => 0,
            };
            let palette: Vec<u8> = (0..entries * 3).map(|_| next() as u8).collect();
            let mut rows = Vec::new();
            let mut data = Vec::new();
            for _ in 0..height {
                let mut row = vec![0u8; row_bytes];
                let samples = width as usize * channels;
                for index in 0..samples {
                    let value = if colour_type == 3 {
                        (next() % entries as u64) as u16
                    } else {
                        (next() as u16) & (((1u32 << bit_depth) - 1) as u16)
                    };
                    put_sample(&mut row, index, bit_depth, value);
                }
                data.extend_from_slice(&row);
                data.extend_from_slice(&[0xA5, 0x5A, 0xC3]);
                rows.push(row);
            }
            let top = ((1u32 << bit_depth) - 1) as u16;
            let transparency = match colour_type {
                0 => Some(PngTransparency::Grey(top / 3)),
                2 => Some(PngTransparency::Rgb(top, top / 2, 0)),
                3 => Some(PngTransparency::Palette(
                    (0..entries.min(5)).map(|k| (k * 60) as u8).collect(),
                )),
                _ => None,
            };
            let format = PngFormat {
                width,
                height,
                colour_type,
                bit_depth,
                palette: &palette,
                transparency: transparency.as_ref(),
                profile: None,
            };
            let file = png_encode_samples(&format, stride, &data)
                .unwrap_or_else(|e| panic!("{label}: {e}"));

            // The container: IHDR's thirteen bytes carry the pair, and the
            // chunks before the data come in 5.6's order.
            let chunks = walk(&file);
            let (_, ihdr) = &chunks[0];
            assert_eq!(&ihdr[0..4], &width.to_be_bytes(), "{label}");
            assert_eq!(&ihdr[4..8], &height.to_be_bytes(), "{label}");
            assert_eq!(&ihdr[8..13], &[bit_depth, colour_type, 0, 0, 0], "{label}");
            let mut expected: Vec<&[u8]> = vec![b"IHDR"];
            if entries > 0 {
                expected.push(b"PLTE");
            }
            if transparency.is_some() {
                expected.push(b"tRNS");
            }
            let kinds: Vec<&[u8]> = chunks.iter().map(|(kind, _)| kind.as_slice()).collect();
            assert_eq!(&kinds[..expected.len()], expected.as_slice(), "{label}");
            assert!(
                kinds[expected.len()..kinds.len() - 1]
                    .iter()
                    .all(|kind| *kind == b"IDAT"),
                "{label}: {kinds:?}"
            );
            assert_eq!(kinds.last(), Some(&b"IEND".as_slice()), "{label}");

            // Read back: the header, the palette and the transparency through
            // the scan, and the samples through inflate and 9.2.
            let scan = png_scan(&file).unwrap_or_else(|e| panic!("{label}: {e}"));
            assert_eq!(
                (
                    scan.header.width,
                    scan.header.height,
                    scan.header.colour_type,
                    scan.header.bit_depth
                ),
                (width, height, colour_type, bit_depth),
                "{label}"
            );
            assert_eq!(scan.palette, palette, "{label}: the palette");
            assert_eq!(scan.transparency, transparency, "{label}: tRNS");
            assert!(scan.warnings.is_empty(), "{label}: {:?}", scan.warnings);
            let (stream, complete) = crate::inflate::flate_bytes(
                &scan.idat,
                &CAP,
                crate::Tail::Nothing,
                &mut crate::Warnings::default(),
            );
            assert!(complete, "{label}: the IDAT did not inflate whole");
            let unit = (channels * usize::from(bit_depth) / 8).max(1);
            assert_eq!(
                unfilter_by_clause_9_2(&stream, row_bytes, height as usize, unit),
                rows.concat(),
                "{label}: the samples"
            );

            let image = png_decode(&file, &CAP).unwrap_or_else(|e| panic!("{label}: {e}"));
            assert!(image.complete, "{label}");
            assert!(image.warnings.is_empty(), "{label}: {:?}", image.warnings);
        }
    }
    assert_eq!(pairs, 15, "Table 11.1 has fifteen pairs");
}

/// **An `iCCP` chunk carries the profile** (FT-29.2, ISO/IEC 15948
/// 11.3.3.3): the chunk comes after IHDR and before `PLTE` and IDAT (5.6), and
/// holds the profile name — one to 79 bytes, printable Latin-1 with single
/// spaces between its words — a null separator, compression method 0 and the
/// profile as a zlib datastream (10.3) that inflates to the bytes handed over;
/// [`png_scan`] returns the profile, inflated under the caller's ceiling and
/// not past it; the samples door and [`png_with_profile`] over the eight-bit
/// door write one file; and a name 11.3.3.3 does not allow is refused by
/// both.
#[test]
fn an_iccp_chunk_carries_the_profile() {
    let profile: Vec<u8> = (0..900u32).map(|i| (i * 13 % 251) as u8).collect();
    let name: &[u8] = b"Wide \xA1gamut \xFF";
    let palette = [0u8, 0, 0, 255, 255, 255, 200, 30, 40];
    let alphas = PngTransparency::Palette(vec![0, 128]);
    // Two rows of four 2-bit indices.
    let rows = [0b0001_1000u8, 0b1001_0000];
    let indexed = PngFormat {
        width: 4,
        height: 2,
        colour_type: 3,
        bit_depth: 2,
        palette: &palette,
        transparency: Some(&alphas),
        profile: Some(PngProfile {
            name,
            profile: &profile,
        }),
    };
    let file = png_encode_samples(&indexed, 1, &rows).expect("an indexed picture");
    let chunks = walk(&file);
    let kinds: Vec<&[u8]> = chunks.iter().map(|(kind, _)| kind.as_slice()).collect();
    assert_eq!(
        kinds,
        [
            b"IHDR".as_slice(),
            b"iCCP",
            b"PLTE",
            b"tRNS",
            b"IDAT",
            b"IEND"
        ],
        "5.6: iCCP before PLTE, tRNS after it, both before IDAT"
    );

    // 11.3.3.3's fields, in order.
    let iccp = &chunks[1].1;
    let null = iccp.iter().position(|&b| b == 0).expect("a null separator");
    assert!((1..=79).contains(&null), "a name of one to 79 bytes");
    assert_eq!(&iccp[..null], name, "the profile name");
    assert_eq!(iccp[null + 1], 0, "compression method 0");
    // 10.3's zlib datastream (RFC 1950): CM 8, a window CINFO allows, the
    // check bits, and no preset dictionary.
    let stream = &iccp[null + 2..];
    assert_eq!(stream[0] & 0x0F, 8, "CM 8, deflate");
    assert!(stream[0] >> 4 <= 7, "CINFO at most 7");
    assert_eq!(
        (u16::from(stream[0]) * 256 + u16::from(stream[1])) % 31,
        0,
        "FCHECK"
    );
    assert_eq!(stream[1] & 0x20, 0, "no preset dictionary");
    let (inflated, complete) = crate::inflate::flate_bytes(
        stream,
        &CAP,
        crate::Tail::Nothing,
        &mut crate::Warnings::default(),
    );
    assert!(complete);
    assert_eq!(inflated, profile, "the profile, whole");

    // The scan hands it back, compressed, and inflates it on request.
    let scan = png_scan(&file).expect("valid");
    assert!(scan.warnings.is_empty(), "{:?}", scan.warnings);
    let found = scan.profile.as_ref().expect("the scan returns the profile");
    assert_eq!(found.name, name);
    assert_eq!(found.compressed, stream);
    assert_eq!(found.inflate(&CAP), Some(profile.clone()));
    assert_eq!(
        found.inflate(&Limits::new(profile.len())),
        Some(profile.clone())
    );
    assert_eq!(
        found.inflate(&Limits::new(profile.len() - 1)),
        None,
        "a profile past the caller's ceiling is not read in part"
    );
    assert_eq!(scan.palette, palette);
    assert_eq!(scan.transparency, Some(alphas.clone()));
    let image = png_decode(&file, &CAP).expect("valid");
    assert!(image.warnings.is_empty(), "{:?}", image.warnings);

    // The two doors write one file for one picture and one profile.
    let rgb = [10u8, 20, 30, 40, 50, 60];
    let plain = png_encode(&packed(2, 1, PngColour::Rgb, &rgb)).expect("an RGB picture");
    let truecolour = PngFormat {
        width: 2,
        height: 1,
        colour_type: 2,
        bit_depth: 8,
        palette: &[],
        transparency: None,
        profile: Some(PngProfile {
            name,
            profile: &profile,
        }),
    };
    assert_eq!(
        png_encode_samples(&truecolour, 6, &rgb),
        Ok(png_with_profile(&plain, name, &profile).expect("a name 11.3.3.3 allows")),
    );
    assert_eq!(
        png_encode_samples(
            &PngFormat {
                profile: None,
                ..truecolour
            },
            6,
            &rgb
        ),
        Ok(plain.clone()),
        "with no chunk beside it, the samples door is the eight-bit door"
    );

    // Names 11.3.3.3 does not allow, refused by both.
    let long = [b'n'; 80];
    let refused: [&[u8]; 9] = [
        b"",
        &long,
        b" leading",
        b"trailing ",
        b"two  spaces",
        b"tab\there",
        b"\x7Fdelete",
        b"no\xA0break",
        b"control\x1f",
    ];
    for bad in refused {
        let format = PngFormat {
            profile: Some(PngProfile {
                name: bad,
                profile: &profile,
            }),
            ..truecolour
        };
        assert_eq!(
            png_encode_samples(&format, 6, &rgb),
            Err(PngEncodeError::BadProfile),
            "{bad:?}"
        );
        assert_eq!(png_with_profile(&plain, bad, &profile), None, "{bad:?}");
    }
    let longest = [b'n'; 79];
    let format = PngFormat {
        profile: Some(PngProfile {
            name: &longest,
            profile: &profile,
        }),
        ..truecolour
    };
    assert!(png_encode_samples(&format, 6, &rgb).is_ok(), "79 bytes");
}

/// **A format a PNG cannot carry is refused by name, before a byte is
/// written**: a pair Table 11.1 does not permit, a palette 11.2.3 does not
/// give the colour type — of a length that is not entries, missing for an
/// indexed image, on a greyscale one, longer than the depth indexes or than
/// 256 — and a `tRNS` 11.3.2.1 does not: another colour type's form, a key
/// past the depth's range, more alphas than entries, any on a type with
/// alpha; and each refusal says what it is.
#[test]
fn a_format_a_png_cannot_carry_is_refused_by_name() {
    let base = PngFormat {
        width: 2,
        height: 1,
        colour_type: 0,
        bit_depth: 8,
        palette: &[],
        transparency: None,
        profile: None,
    };
    let refused = |format: PngFormat<'_>| {
        let mut out = Vec::new();
        let refusal = PngWriter::with_format(&format, &mut out).err();
        assert_eq!(
            out.is_empty(),
            refusal.is_some(),
            "a refusal appended bytes"
        );
        assert_eq!(png_encode_samples(&format, 64, &[0u8; 64]).err(), refusal);
        refusal
    };
    for (colour_type, bit_depth) in [(0u8, 3u8), (1, 8), (2, 4), (3, 16), (4, 1), (6, 2), (7, 8)] {
        assert_eq!(
            refused(PngFormat {
                colour_type,
                bit_depth,
                ..base
            }),
            Some(PngEncodeError::BadColourTypeDepth {
                colour_type,
                bit_depth
            })
        );
    }

    let two = [1u8, 2, 3, 4, 5, 6];
    let big = [7u8; 3 * 257];
    let indexed = |bit_depth: u8, palette: &'static [u8]| PngFormat {
        colour_type: 3,
        bit_depth,
        palette,
        ..base
    };
    assert_eq!(
        refused(PngFormat {
            palette: &two[..5],
            ..indexed(8, &[])
        }),
        Some(PngEncodeError::PaletteLength(5))
    );
    assert_eq!(
        refused(indexed(8, &[])),
        Some(PngEncodeError::MissingPalette)
    );
    for colour_type in [0u8, 4] {
        assert_eq!(
            refused(PngFormat {
                colour_type,
                palette: &[9, 9, 9],
                ..base
            }),
            Some(PngEncodeError::PaletteNotAllowed { colour_type })
        );
    }
    let three = [0u8; 9];
    assert_eq!(
        refused(PngFormat {
            palette: &three,
            ..indexed(1, &[])
        }),
        Some(PngEncodeError::PaletteTooLarge { entries: 3, max: 2 })
    );
    assert_eq!(
        refused(PngFormat {
            colour_type: 2,
            palette: &big,
            ..base
        }),
        Some(PngEncodeError::PaletteTooLarge {
            entries: 257,
            max: 256
        })
    );
    assert!(refused(PngFormat {
        palette: &two,
        ..indexed(1, &[])
    })
    .is_none());

    let wrong = [
        (0u8, 8u8, PngTransparency::Rgb(1, 2, 3)),
        (0, 4, PngTransparency::Grey(16)),
        (2, 8, PngTransparency::Grey(1)),
        (2, 8, PngTransparency::Rgb(1, 256, 3)),
        (3, 1, PngTransparency::Palette(vec![1, 2, 3])),
        (3, 1, PngTransparency::Grey(0)),
        (4, 8, PngTransparency::Grey(0)),
        (6, 16, PngTransparency::Rgb(0, 0, 0)),
    ];
    for (colour_type, bit_depth, transparency) in &wrong {
        let palette: &[u8] = if *colour_type == 3 { &two } else { &[] };
        assert_eq!(
            refused(PngFormat {
                colour_type: *colour_type,
                bit_depth: *bit_depth,
                palette,
                transparency: Some(transparency),
                ..base
            }),
            Some(PngEncodeError::BadTransparency {
                colour_type: *colour_type
            }),
            "{transparency:?} on colour type {colour_type} at {bit_depth} bits"
        );
    }
    assert!(refused(PngFormat {
        bit_depth: 4,
        transparency: Some(&PngTransparency::Grey(15)),
        ..base
    })
    .is_none());

    for refusal in [
        PngEncodeError::BadColourTypeDepth {
            colour_type: 1,
            bit_depth: 8,
        },
        PngEncodeError::PaletteLength(5),
        PngEncodeError::MissingPalette,
        PngEncodeError::PaletteNotAllowed { colour_type: 0 },
        PngEncodeError::PaletteTooLarge { entries: 3, max: 2 },
        PngEncodeError::BadTransparency { colour_type: 4 },
        PngEncodeError::BadProfile,
    ] {
        assert!(!refusal.to_string().is_empty());
    }
}
