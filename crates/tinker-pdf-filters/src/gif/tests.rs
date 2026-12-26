//! GIFs written block by block from the GIF89a specification, and the decoder
//! held to them.
//!
//! The Pillow files in `tests/images/gif/` carry the exit criterion — authored
//! pixels a real encoder compressed. These build what an encoder was not asked
//! for: a local table, a first image smaller than its screen, an animation,
//! Appendix F's KwKwK code, every root size, and one file per [`GifError`].
//!
//! [`literal`] is a deliberately naive LZW coder: it emits every index as a
//! root code, clearing nothing, and so exercises the width rule and the table
//! the decoder builds without ever using an entry. Pillow's files are the ones
//! that use entries.

use super::*;

const CAP: Limits = Limits::new(1 << 24);

/// Every index as a root code, least significant bit first, with Appendix
/// F's width rule tracked the way a decoder tracks it.
fn literal(indices: &[u8], min: u8) -> Vec<u8> {
    let clear = 1u32 << min;
    let mut width = u32::from(min) + 1;
    let mut next = clear + 2;
    let mut bits = BitWriter::default();
    bits.push(clear, width);
    for (n, &index) in indices.iter().enumerate() {
        bits.push(u32::from(index), width);
        if n > 0 && next < 4096 {
            next += 1;
        }
        if next == 1 << width && width < 12 {
            width += 1;
        }
    }
    bits.push(clear + 1, width);
    bits.finish()
}

#[derive(Default)]
struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    bits: u32,
}

impl BitWriter {
    fn push(&mut self, code: u32, width: u32) {
        self.acc |= u64::from(code) << self.bits;
        self.bits += width;
        while self.bits >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.bits -= 8;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

/// A colour table, padded to a power of two, and its size field.
fn table(colours: &[[u8; 3]]) -> (Vec<u8>, u8) {
    let mut n = 0u8;
    while (2usize << n) < colours.len() {
        n += 1;
    }
    let mut out: Vec<u8> = colours.iter().flatten().copied().collect();
    out.resize((2usize << n) * 3, 0);
    (out, n)
}

/// Data sub-blocks of at most 255 bytes, and the terminator.
fn sub_blocks(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in data.chunks(255) {
        out.push(chunk.len() as u8);
        out.extend_from_slice(chunk);
    }
    out.push(0);
    out
}

fn gif(
    screen: (u16, u16),
    global: Option<&[[u8; 3]]>,
    background: u8,
    blocks: &[Vec<u8>],
) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&screen.0.to_le_bytes());
    out.extend_from_slice(&screen.1.to_le_bytes());
    match global {
        Some(colours) => {
            let (bytes, n) = table(colours);
            out.extend_from_slice(&[0x80 | 0x70 | n, background, 0]);
            out.extend_from_slice(&bytes);
        }
        None => out.extend_from_slice(&[0x70, background, 0]),
    }
    for block in blocks {
        out.extend_from_slice(block);
    }
    out.push(0x3B);
    out
}

#[allow(clippy::too_many_arguments)] // one per descriptor field a test varies
fn image(
    left: u16,
    top: u16,
    width: u16,
    height: u16,
    local: Option<&[[u8; 3]]>,
    interlaced: bool,
    min: u8,
    indices: &[u8],
) -> Vec<u8> {
    let mut out = vec![0x2C];
    for v in [left, top, width, height] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    let mut packed = if interlaced { 0x40 } else { 0 };
    let local_bytes = local.map(|colours| {
        let (bytes, n) = table(colours);
        packed |= 0x80 | n;
        bytes
    });
    out.push(packed);
    if let Some(bytes) = local_bytes {
        out.extend_from_slice(&bytes);
    }
    out.push(min);
    out.extend_from_slice(&sub_blocks(&literal(indices, min)));
    out
}

/// §23's graphic control extension, with or without a transparent index.
fn control(transparent: Option<u8>) -> Vec<u8> {
    vec![
        0x21,
        0xF9,
        4,
        u8::from(transparent.is_some()),
        0,
        0,
        transparent.unwrap_or(0),
        0,
    ]
}

const FOUR: [[u8; 3]; 4] = [[0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]];

fn indexed(img: &GifImage) -> (&[u8], &[u8], Option<u8>) {
    match &img.pixels {
        ImagePixels::Indexed {
            palette,
            indices,
            transparent,
        } => (palette, indices, *transparent),
        other => panic!("expected indexed, got {other:?}"),
    }
}

// ---- the picture -------------------------------------------------------

#[test]
fn a_whole_screen_image_decodes_to_its_indices_over_the_global_table() {
    let indices = [0, 1, 2, 3, 3, 2, 1, 0];
    let file = gif(
        (4, 2),
        Some(&FOUR),
        0,
        &[image(0, 0, 4, 2, None, false, 2, &indices)],
    );
    let img = gif_decode(&file, &CAP).expect("decodes");
    assert_eq!((img.width, img.height), (4, 2));
    let (palette, got, transparent) = indexed(&img);
    assert_eq!(got, indices);
    assert_eq!(transparent, None);
    assert_eq!(&palette[..12], FOUR.as_flattened());
    assert_eq!(palette.len(), 256 * 3);
    assert!(img.complete);
    assert!(img.warnings.is_empty(), "{:?}", img.warnings);
}

#[test]
fn every_root_size_decodes() {
    for min in 1..=8u8 {
        let n = 1usize << min;
        // Enough indices to walk the width up through several steps.
        let indices: Vec<u8> = (0..300).map(|i| (i % n) as u8).collect();
        let colours: Vec<[u8; 3]> = (0..n).map(|i| [i as u8, 0, 0]).collect();
        let file = gif(
            (30, 10),
            Some(&colours),
            0,
            &[image(0, 0, 30, 10, None, false, min, &indices)],
        );
        let img = gif_decode(&file, &CAP).unwrap_or_else(|e| panic!("min {min}: {e}"));
        assert_eq!(indexed(&img).1, indices, "min {min}");
    }
}

#[test]
fn interlaced_rows_are_put_back_in_order() {
    // Ten rows, row y filled with y. Stored in pass order: 0 and 8, then 4,
    // then 2 and 6, then 1, 3, 5, 7 and 9.
    let stored_rows = [0u8, 8, 4, 2, 6, 1, 3, 5, 7, 9];
    let indices: Vec<u8> = stored_rows.iter().flat_map(|&r| [r, r]).collect();
    let colours: Vec<[u8; 3]> = (0..16).map(|i| [i as u8; 3]).collect();
    let file = gif(
        (2, 10),
        Some(&colours),
        0,
        &[image(0, 0, 2, 10, None, true, 4, &indices)],
    );
    let img = gif_decode(&file, &CAP).expect("decodes");
    let want: Vec<u8> = (0..10u8).flat_map(|r| [r, r]).collect();
    assert_eq!(indexed(&img).1, want);
}

#[test]
fn the_kwkwk_code_is_the_string_being_defined() {
    // Min 2: clear 4, end 5, first free 6. Codes: clear, 1, 6, 5. The 6 is
    // being defined by the very code that names it — Appendix F's case — and
    // is "1 1", so the output is three 1s.
    let mut bits = BitWriter::default();
    for code in [4u32, 1, 6, 5] {
        bits.push(code, 3);
    }
    let mut block = vec![0x2C, 0, 0, 0, 0, 3, 0, 1, 0, 0, 2];
    block.extend_from_slice(&sub_blocks(&bits.finish()));
    let file = gif((3, 1), Some(&FOUR), 0, &[block]);
    let img = gif_decode(&file, &CAP).expect("decodes");
    assert_eq!(indexed(&img).1, [1, 1, 1]);
}

#[test]
fn a_transparent_index_stays_an_index() {
    let file = gif(
        (2, 1),
        Some(&FOUR),
        0,
        &[control(Some(2)), image(0, 0, 2, 1, None, false, 2, &[2, 1])],
    );
    let img = gif_decode(&file, &CAP).expect("decodes");
    assert_eq!(indexed(&img).2, Some(2));
    assert_eq!(img.pixels.rgba_at(0), Some([0, 255, 0, 0]));
    assert_eq!(img.pixels.rgba_at(1), Some([255, 0, 0, 255]));
}

/// A graphic control extension is of "the graphic rendering block that follows
/// it" (§23), which a plain text extension (§25) is and a comment (§24) is not.
#[test]
fn a_control_is_of_the_graphic_after_it_and_no_other() {
    let text = [&[0x21, 0x01, 12][..], &[0; 12], b"\x02hi\0"].concat();
    let comment = b"\x21\xFE\x02hi\0".to_vec();
    for (between, transparent) in [(vec![], Some(2)), (comment, Some(2)), (text, None)] {
        let own = image(0, 0, 2, 1, None, false, 2, &[2, 1]);
        let file = gif((2, 1), Some(&FOUR), 0, &[control(Some(2)), between, own]);
        let img = gif_decode(&file, &CAP).expect("decodes");
        assert_eq!(indexed(&img).2, transparent);
    }
}

#[test]
fn a_local_table_is_the_one_the_image_uses() {
    let local = [[9, 9, 9], [8, 8, 8]];
    let file = gif(
        (2, 1),
        Some(&FOUR),
        0,
        &[image(0, 0, 2, 1, Some(&local), false, 2, &[1, 0])],
    );
    let img = gif_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.pixels.rgba_at(0), Some([8, 8, 8, 255]));
    assert_eq!(img.pixels.rgba_at(1), Some([9, 9, 9, 255]));
}

#[test]
fn an_uncovered_screen_is_the_global_background() {
    // A 1 x 1 image at (1, 1) on a 3 x 2 screen, background index 3.
    let file = gif(
        (3, 2),
        Some(&FOUR),
        3,
        &[image(1, 1, 1, 1, None, false, 2, &[1])],
    );
    let img = gif_decode(&file, &CAP).expect("decodes");
    assert_eq!(indexed(&img).1, [3, 3, 3, 3, 1, 3]);
}

#[test]
fn a_local_table_on_a_partial_image_is_expanded_to_rgba() {
    let local = [[9, 9, 9], [8, 8, 8]];
    let with_global = gif(
        (2, 1),
        Some(&FOUR),
        2,
        &[image(1, 0, 1, 1, Some(&local), false, 2, &[1])],
    );
    let img = gif_decode(&with_global, &CAP).expect("decodes");
    assert_eq!(
        img.pixels,
        ImagePixels::Rgba(vec![0, 255, 0, 255, 8, 8, 8, 255])
    );

    // And with no global table the background is meaningless (§18), so the
    // uncovered pixel is transparent.
    let without = gif(
        (2, 1),
        None,
        2,
        &[image(1, 0, 1, 1, Some(&local), false, 2, &[1])],
    );
    let img = gif_decode(&without, &CAP).expect("decodes");
    assert_eq!(
        img.pixels,
        ImagePixels::Rgba(vec![0, 0, 0, 0, 8, 8, 8, 255])
    );
}

// ---- every image ---------------------------------------------------------

/// [`control`] with a disposal method beside the index.
fn disposing(method: u8, transparent: Option<u8>) -> Vec<u8> {
    let mut out = control(transparent);
    out[3] |= method << 2;
    out
}

/// The screen with each image of a GIF: a digit for each pixel in one of
/// [`FOUR`]'s colours and `.` for one that is nothing's, and whether it is whole.
fn screens(file: &[u8]) -> Vec<Result<(String, bool), GifError>> {
    let letter = |pixel: [u8; 4]| match pixel {
        [0, 0, 0, 0] => '.',
        [r, g, b, 255] => {
            let at = FOUR.iter().position(|own| *own == [r, g, b]);
            char::from(b'0' + at.expect("one of the four") as u8)
        }
        other => panic!("a colour under a pixel that is not there: {other:?}"),
    };
    let screen = |image: GifImage| {
        let pixels = (0..(image.width * image.height) as usize).map(|at| {
            let pixel = image.pixels.rgba_at(at);
            letter(pixel.expect("a pixel"))
        });
        (pixels.collect(), image.complete)
    };
    let frames = gif_frames(file, &CAP).expect("a GIF");
    frames.map(|frame| frame.map(screen)).collect()
}

/// **An image is drawn over what the ones before it left** (§23): the area of
/// one is left, "restored to background color" or "to what was there prior", its
/// transparent index leaves what is under it, and methods 4 to 7, which are "to
/// be defined", leave as 0 does. What an extension says is of the next image
/// only.
#[test]
fn each_image_is_drawn_over_what_the_ones_before_it_left() {
    let file = every_disposal();
    let expect = ["1233", "1213", "1322", "1032", "1031", "2031"];
    let shown = expect.map(|screen| Ok((screen.to_owned(), true)));
    assert_eq!(screens(&file), shown);
    assert_eq!(gif_frame_count(&file), 6);
    let still = gif_decode(&file, &CAP).expect("decodes");
    assert_eq!(indexed(&still).1, [1, 2, 3, 3], "the first is the picture");

    // The `gif` target's seed, behind the byte that is its ceiling.
    let seed = [&[3], &file[..]].concat();
    assert_eq!(std::fs::read(SEED).ok(), Some(seed), "run the writer below");
}

const SEED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fuzz/corpus/gif/every-disposal"
);

#[test]
#[ignore = "writes a file of fuzz/corpus/gif, which is committed"]
fn write_the_animated_seed() {
    std::fs::write(SEED, [&[3], &every_disposal()[..]].concat()).expect("a seed is written");
}

/// Six images on a screen of four pixels, by every method there is.
fn every_disposal() -> Vec<u8> {
    gif(
        (4, 1),
        Some(&FOUR),
        3,
        &[
            disposing(1, None),
            image(0, 0, 2, 1, None, false, 2, &[1, 2]),
            disposing(2, Some(0)),
            image(1, 0, 2, 1, None, false, 2, &[0, 1]),
            disposing(3, None),
            image(2, 0, 2, 1, None, false, 2, &[2, 2]),
            disposing(0, Some(1)),
            image(0, 0, 4, 1, None, false, 2, &[1, 0, 1, 2]),
            disposing(7, None),
            image(3, 0, 1, 1, None, false, 2, &[1]),
            image(0, 0, 1, 1, None, false, 2, &[2]),
        ],
    )
}

/// **The first screen is the still picture**, which has the background beside its
/// image and nothing where its image has the index that is not drawn. An image
/// over it leaves what is there at that index, and the first one's area is
/// background once it is restored, by either method.
#[test]
fn the_first_image_has_nothing_under_what_it_does_not_draw() {
    let through = |method| {
        [
            disposing(method, Some(1)),
            image(0, 0, 2, 1, None, false, 2, &[1, 2]),
            control(Some(1)),
            image(0, 0, 4, 1, None, false, 2, &[1, 1, 1, 0]),
        ]
    };
    for (method, second) in [(1, ".230"), (2, "3330"), (3, "3330")] {
        let file = gif((4, 1), Some(&FOUR), 3, &through(method));
        let shown = [".233", second].map(|screen| Ok((screen.to_owned(), true)));
        assert_eq!(screens(&file), shown, "{method}");
        let still = gif_decode(&file, &CAP).expect("decodes").pixels;
        let alpha = (0..4).map(|at| still.rgba_at(at).map(|pixel| pixel[3]));
        assert_eq!(alpha.collect::<Vec<_>>(), [0, 255, 255, 255].map(Some));
    }
}

/// Rows of an interlaced image, one past the edge of the screen, and a screen
/// left at nought, which is the first image's own extent.
#[test]
fn an_image_is_placed_as_the_still_one_is() {
    let column = |rows: &[u8]| image(1, 0, 1, rows.len() as u16, None, true, 2, rows);
    // Five rows in §20's passes: 0, then 4, then 2, then 1 and 3.
    let file = gif((2, 4), Some(&FOUR), 0, &[column(&[1, 3, 2, 0, 1])]);
    assert_eq!(screens(&file), [Ok(("01000201".to_owned(), true))]);
    let frames = gif_frames(&file, &CAP).expect("a GIF");
    let warnings: Vec<_> = frames.flatten().map(|frame| frame.warnings).collect();
    assert_eq!(warnings, [[Warning::GifFrameOutsideScreen]]);

    let two = [
        image(1, 0, 1, 1, None, false, 2, &[2]),
        image(0, 0, 3, 1, None, false, 2, &[1, 1, 1]),
    ];
    let file = gif((0, 0), Some(&FOUR), 3, &two);
    let shown = ["32", "11"].map(|screen| Ok((screen.to_owned(), true)));
    assert_eq!(screens(&file), shown);
}

/// **The background is one thing**: what the still picture has beside its image is
/// what any image leaves where its area is restored "to background color",
/// whichever way the picture is held and whatever its background is — a colour,
/// the index that is not drawn, an index past the table, or nothing, where there
/// is no global table — and whatever table and index the image has of its own.
#[test]
fn a_restored_area_is_what_a_still_picture_has_beside_its_image() {
    let local = [[9, 9, 9], [8, 8, 8]];
    let two: &[[u8; 3]] = &FOUR[..2];
    let mut seen = Vec::new();
    for global in [Some(two), None] {
        for background in [1u8, 3] {
            for own in [None, Some(&local[..])] {
                for transparent in [None, Some(1u8), Some(3)] {
                    if global.is_none() && own.is_none() {
                        continue; // no colour table at all
                    }
                    let small = |at| image(at, 0, 1, 1, own, false, 2, &[0]);
                    let file = |blocks: &[Vec<u8>]| gif((3, 1), global, background, blocks);
                    let still = gif_decode(&file(&[control(transparent), small(1)]), &CAP);
                    let still = still.expect("decodes").pixels;
                    let nothing = |[r, g, b, a]: [u8; 4]| match a {
                        0 => [0; 4],
                        _ => [r, g, b, a],
                    };
                    let beside = nothing(still.rgba_at(0).expect("a pixel"));
                    // The first image is restored, and the second is elsewhere.
                    let moving = file(&[
                        disposing(2, transparent),
                        small(1),
                        control(transparent),
                        small(2),
                    ]);
                    let what = format!("{global:?} {background} {own:?} {transparent:?}");
                    let pixel = |file: &[u8], frame: usize, at| {
                        let frames = gif_frames(file, &CAP).expect("a GIF");
                        let frame = frames.flatten().nth(frame).expect("decodes");
                        frame.pixels.rgba_at(at)
                    };
                    assert_eq!(
                        pixel(&moving, 0, 0),
                        Some(beside),
                        "{what}: beside the first"
                    );
                    assert_eq!(pixel(&moving, 1, 1), Some(beside), "{what}: restored");
                    // The first stays where it is, and one of every kind there
                    // is over all of it is restored.
                    for (table, index) in [
                        (Some(&local[..]), None),
                        (Some(&local[..]), Some(background)),
                        (own, Some(0)),
                    ] {
                        let other = file(&[
                            control(transparent),
                            small(1),
                            disposing(2, index),
                            image(0, 0, 3, 1, table, false, 2, &[0; 3]),
                            image(2, 0, 1, 1, Some(&local), false, 2, &[0]),
                        ]);
                        let what = format!("{what}, then {table:?} {index:?}");
                        assert_eq!(pixel(&other, 2, 0), Some(beside), "{what}");
                        assert_eq!(pixel(&other, 2, 1), Some(beside), "{what}");
                    }
                    seen.push(beside);
                }
            }
        }
    }
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen, [[0; 4], [0, 0, 0, 255], [255, 0, 0, 255]]);
}

/// An image that cannot be decoded is its error, its area is still disposed of,
/// and every screen that lacks it says that it is not whole.
#[test]
fn an_image_that_cannot_be_decoded_is_missed_until_it_is_gone() {
    let bad = |at: u16, width: u16| {
        let mut block = image(at, 0, width, 1, None, false, 2, &[0]);
        block[10] = 12;
        block
    };
    let whole = |indices: &[u8; 3]| image(0, 0, 3, 1, None, false, 2, indices);
    let blocks = [
        whole(&[1, 1, 1]),
        bad(0, 3),
        image(1, 0, 1, 1, None, false, 2, &[2]),
        whole(&[3, 3, 3]),
        disposing(2, None),
        bad(0, 2),
        image(2, 0, 1, 1, None, false, 2, &[2]),
    ];
    let shown = |screen: &str, whole| Ok((screen.to_owned(), whole));
    let refused = Err(GifError::BadCodeSize(12));
    let file = gif((3, 1), Some(&FOUR), 0, &blocks);
    assert_eq!(
        screens(&file),
        [
            shown("111", true),
            refused.clone(),
            shown("121", false),
            shown("333", true),
            refused,
            shown("002", true),
        ]
    );
    assert_eq!(gif_frame_count(&file), 6);

    // An image without a table, and one of no width, which lacks nothing.
    let local = Some(&FOUR[..]);
    let blocks = [
        image(0, 0, 1, 1, local, false, 2, &[1]),
        image(0, 0, 1, 1, None, false, 2, &[1]),
        image(0, 0, 0, 1, None, false, 2, &[]),
        image(0, 0, 1, 1, local, false, 2, &[2]),
    ];
    let none = GifError::BadDimensions {
        width: 0,
        height: 1,
    };
    let expect = [
        shown("1", true),
        Err(GifError::NoColourTable),
        Err(none),
        shown("2", true),
    ];
    assert_eq!(screens(&gif((1, 1), None, 0, &blocks)), expect);
}

/// A file that stops leaves the pixels it does not come to as they were, and
/// none after them; a descriptor cut short is of no image; and a table cut short
/// is one that cannot be decoded.
#[test]
fn a_file_cut_short_ends_with_what_it_has() {
    let blocks = [
        image(0, 0, 3, 1, None, false, 2, &[1, 1, 1]),
        image(0, 0, 3, 1, Some(&FOUR), false, 2, &[2, 2, 2]),
    ];
    let file = gif((3, 1), Some(&FOUR), 0, &blocks);
    let second = file.len() - 1 - blocks[1].len();
    let first = || Ok(("111".to_owned(), true));
    // The clear code and one index, of three bits each, are in the first byte.
    let data = second + 10 + 12 + 2;
    assert_eq!(
        screens(&file[..data + 1]),
        [first(), Ok(("211".to_owned(), false))]
    );
    let cut = Err(GifError::TruncatedHeader);
    assert_eq!(screens(&file[..second + 14]), [first(), cut]);
    assert_eq!(gif_frame_count(&file[..second + 14]), 2);
    for end in [second + 9, second + 1, second] {
        assert_eq!(screens(&file[..end]), [first()]);
        assert_eq!(gif_frame_count(&file[..end]), 1);
    }
    assert_eq!(gif_frame_count(b"GIF89"), 0);
    assert_eq!(gif_frames(b"GIF89", &CAP).err(), Some(GifError::NotGif));
}

/// The caller's ceiling is on the screen in four samples a pixel, which every
/// image hands back, before any is decoded; and on an image of its own.
#[test]
fn the_callers_ceiling_is_on_the_screen_and_on_each_image() {
    let wide = image(0, 0, 9, 9, None, false, 2, &[1; 81]);
    let small = image(0, 0, 1, 1, None, false, 2, &[1]);
    let file = gif((4, 1), Some(&FOUR), 0, &[small.clone(), wide, small]);
    let past = |bytes, limit| Some(GifError::ExceedsOutputLimit { bytes, limit });
    let limit = Limits::new(15);
    assert_eq!(gif_frames(&file, &limit).err(), past(16, 15));
    let frames = gif_frames(&file, &Limits::new(16)).expect("the screen fits");
    let errors: Vec<_> = frames.map(|frame| frame.err()).collect();
    assert_eq!(errors, [None, past(81, 16), None]);
}

// ---- leniencies ----------------------------------------------------------

#[test]
fn a_second_image_is_not_read_and_says_so() {
    let file = gif(
        (2, 1),
        Some(&FOUR),
        0,
        &[
            image(0, 0, 2, 1, None, false, 2, &[1, 2]),
            control(None),
            image(0, 0, 2, 1, None, false, 2, &[3, 3]),
        ],
    );
    let img = gif_decode(&file, &CAP).expect("decodes");
    assert_eq!(indexed(&img).1, [1, 2]);
    assert!(img.warnings.contains(&Warning::GifFramesIgnored));
}

#[test]
fn an_image_past_its_screen_is_clipped_and_says_so() {
    let file = gif(
        (2, 1),
        Some(&FOUR),
        0,
        &[image(1, 0, 2, 1, None, false, 2, &[1, 2])],
    );
    let img = gif_decode(&file, &CAP).expect("decodes");
    assert_eq!(indexed(&img).1, [0, 1]);
    assert!(img.warnings.contains(&Warning::GifFrameOutsideScreen));
}

#[test]
fn an_index_past_the_table_is_black_and_warned() {
    // A two-entry table and a root size of 2, so index 3 exists as a code and
    // not as a colour.
    let file = gif(
        (2, 1),
        Some(&FOUR[..2]),
        0,
        &[image(0, 0, 2, 1, None, false, 2, &[3, 1])],
    );
    let img = gif_decode(&file, &CAP).expect("decodes");
    assert_eq!(img.pixels.rgba_at(0), Some([0, 0, 0, 255]));
    assert!(img.warnings.contains(&Warning::GifPaletteIndexOutOfRange));
}

#[test]
fn damaged_image_data_leaves_a_partial_picture() {
    // A code the table does not hold yet: 7 straight after the first root.
    let mut bits = BitWriter::default();
    for code in [4u32, 1, 7] {
        bits.push(code, 3);
    }
    let mut block = vec![0x2C, 0, 0, 0, 0, 3, 0, 1, 0, 0, 2];
    block.extend_from_slice(&sub_blocks(&bits.finish()));
    let img = gif_decode(&gif((3, 1), Some(&FOUR), 0, &[block]), &CAP).expect("decodes");
    assert!(!img.complete);
    assert!(img.warnings.contains(&Warning::BadLzwCode));
    assert!(img.warnings.contains(&Warning::TruncatedInput));

    // And a stream that simply stops.
    let mut file = gif(
        (4, 1),
        Some(&FOUR),
        0,
        &[image(0, 0, 4, 1, None, false, 2, &[1, 2, 3, 1])],
    );
    file.truncate(file.len() - 5);
    let img = gif_decode(&file, &CAP).expect("decodes");
    assert!(!img.complete);
}

// ---- refusals, every one reached -------------------------------------------

#[test]
fn every_refusal_is_reached_by_name() {
    assert_eq!(gif_decode(b"GIF90a", &CAP), Err(GifError::NotGif));
    assert_eq!(
        gif_decode(b"GIF89a\x01\x00", &CAP),
        Err(GifError::TruncatedHeader)
    );
    // A global table promised and not there.
    assert_eq!(
        gif_decode(b"GIF89a\x01\x00\x01\x00\x87\x00\x00\x00", &CAP),
        Err(GifError::TruncatedHeader)
    );
    // A trailer and nothing before it.
    assert_eq!(
        gif_decode(&gif((1, 1), Some(&FOUR), 0, &[]), &CAP),
        Err(GifError::NoImage)
    );
    assert_eq!(
        gif_decode(
            &gif(
                (1, 1),
                Some(&FOUR),
                0,
                &[image(0, 0, 0, 1, None, false, 2, &[])]
            ),
            &CAP
        ),
        Err(GifError::BadDimensions {
            width: 0,
            height: 1
        })
    );
    assert_eq!(
        gif_decode(
            &gif((1, 1), None, 0, &[image(0, 0, 1, 1, None, false, 2, &[0])]),
            &CAP
        ),
        Err(GifError::NoColourTable)
    );
    let mut bad = image(0, 0, 1, 1, None, false, 2, &[0]);
    bad[10] = 12;
    assert_eq!(
        gif_decode(&gif((1, 1), Some(&FOUR), 0, &[bad]), &CAP),
        Err(GifError::BadCodeSize(12))
    );
    assert_eq!(
        gif_decode(
            &gif(
                (4, 4),
                Some(&FOUR),
                0,
                &[image(0, 0, 4, 4, None, false, 2, &[0; 16])]
            ),
            &Limits::new(15)
        ),
        Err(GifError::ExceedsOutputLimit {
            bytes: 16,
            limit: 15
        })
    );
}

#[test]
fn an_image_past_the_sample_cap_is_refused_before_it_allocates() {
    // A 65 535 square logical screen with a 1 x 1 image carrying a local
    // table: the picture would have to be expanded, so the charge is four
    // components, about 1.7 x 10^10 samples.
    let local = [[1, 2, 3], [4, 5, 6]];
    let file = gif(
        (u16::MAX, u16::MAX),
        None,
        0,
        &[image(0, 0, 1, 1, Some(&local), false, 2, &[1])],
    );
    let Err(GifError::TooManySamples { samples, max }) =
        gif_decode(&file, &Limits::new(usize::MAX))
    else {
        panic!("the sample cap did not fire");
    };
    assert_eq!(max, MAX_GIF_SAMPLES);
    assert_eq!(samples, 65_535 * 65_535 * 4);
    // One component under the same screen is 4 294 836 225 — still past it.
    let whole = gif(
        (u16::MAX, u16::MAX),
        Some(&FOUR),
        0,
        &[image(0, 0, 1, 1, None, false, 2, &[1])],
    );
    assert!(matches!(
        gif_decode(&whole, &Limits::new(usize::MAX)),
        Err(GifError::TooManySamples { .. })
    ));
}

/// The image descriptor's own 16-bit size is a buffer too: the LZW stage
/// writes `width x height` indices before any of them is placed, whatever
/// the screen is. A one-pixel screen does not make a 65 535 x 4 096 image
/// cheap — thirty-five bytes of file asked for 268 million of them.
#[test]
fn an_image_descriptor_past_the_cap_is_refused_before_it_allocates() {
    // §20's descriptor written by hand: its data is one root and the end
    // code, and nothing about the stream is what is being charged.
    let descriptor = |width: u16, height: u16| {
        let mut block = vec![0x2C, 0, 0, 0, 0];
        block.extend_from_slice(&width.to_le_bytes());
        block.extend_from_slice(&height.to_le_bytes());
        block.push(0);
        block.push(2);
        block.extend_from_slice(&sub_blocks(&literal(&[1], 2)));
        block
    };
    let file = gif((1, 1), Some(&FOUR[..2]), 0, &[descriptor(u16::MAX, 4096)]);
    assert_eq!(
        gif_decode(&file, &Limits::new(16)),
        Err(GifError::TooManySamples {
            samples: 65_535 * 4_096,
            max: MAX_GIF_SAMPLES,
        })
    );
    // Under the cap and over the caller's ceiling: the caller's number is the
    // one that answers, as it does for the screen.
    let file = gif((1, 1), Some(&FOUR[..2]), 0, &[descriptor(u16::MAX, 1024)]);
    assert_eq!(
        gif_decode(&file, &Limits::new(16)),
        Err(GifError::ExceedsOutputLimit {
            bytes: 65_535 * 1_024,
            limit: 16,
        })
    );
}

/// A zero logical screen makes the canvas the first image's own extent —
/// `left + width` by `top + height` — so it reaches 131 070 a side, past
/// what two 16-bit screen fields can say, and is charged before it exists.
#[test]
fn a_zero_screen_is_charged_at_the_image_extent() {
    let file = gif(
        (0, 0),
        Some(&FOUR),
        0,
        &[image(u16::MAX, u16::MAX, 1, 1, None, false, 2, &[1])],
    );
    assert_eq!(
        gif_decode(&file, &Limits::new(usize::MAX)),
        Err(GifError::TooManySamples {
            samples: 65_536 * 65_536,
            max: MAX_GIF_SAMPLES,
        })
    );
}
