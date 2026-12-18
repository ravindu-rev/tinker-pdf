//! CFF and Type 1 hint application in the facade (FT-04c.7,
//! `docs/design/hinting.md`, *Answering the request*): with
//! [`RenderOptions::hinting`] on, a CFF glyph — of a bare program, of an
//! `OTTO` face and of a CID-keyed program through its Font DICT — and a
//! Type 1 glyph, filled in render mode 0 with an axis-aligned, unstretched
//! em-to-device 2x2, are drawn from the outline their declared stems and
//! zones fit at the size, standing on the whole pixel their origin rounds
//! to; with it off, as before.
//!
//! Every expectation is computed here from the design's rules. The face is
//! `postscript_support`'s, built byte by byte, whose stems and zones this
//! file knows: its `I` is a stem from 100 to 180 between bars from 0 to 50
//! and 650 to 700, under `BlueValues` −15 0 500 515 700 715.

mod postscript_support;

use postscript_support::{page, text_page, Program, Run};
use tinker_pdf::{Bitmap, Document, Hinting, PixelFormat, RenderOptions, SubpixelOrder};

/// A bitmap's size and bytes, hashed.
fn fingerprint(bitmap: &Bitmap) -> String {
    let mut input = Vec::with_capacity(bitmap.data.len() + 8);
    input.extend_from_slice(&bitmap.width.to_be_bytes());
    input.extend_from_slice(&bitmap.height.to_be_bytes());
    input.extend_from_slice(&bitmap.data);
    tinker_pdf_crypto::sha2::sha256(&input)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The pixels a page painted, away from white.
fn ink(bitmap: &Bitmap) -> usize {
    bitmap
        .data
        .chunks_exact(bitmap.components())
        .filter(|pixel| pixel.iter().any(|value| *value != 255))
        .count()
}

/// The whole pixel nearest `v`, a half up: the design's rounding.
fn whole(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// The page a stem is measured on, 40 points square: one `I` at `size`
/// points in `program`'s font, its origin on whole points, `(10, 10)`.
fn stem_page(program: Program, size: f64) -> Vec<u8> {
    page(
        &[Run {
            program,
            text: "I",
            size,
            at: (10.0, 10.0),
        }],
        (40.0, 40.0),
    )
}

/// **A hinted stem covers whole pixel columns**: the `I` of `program`, at 9
/// to 16 points from an integral origin, rendered in grey at 1x with
/// `hinting`, inks each row between its bars in exactly the columns the
/// design puts its stem on — S9 centres it, `max(1, round(80 s))` pixels
/// wide, its lower edge at `round(140 s − w/2)` — fully, and every other
/// column not at all; the bars stand where S10 and Z5 put them, the foot
/// on the baseline and the head's top at `round(700 s)`. Drawn unhinted the
/// same rows hold partly inked columns at some size.
fn stems_cover_whole_columns(program: Program) {
    let mut partly = 0;
    for size in 9..=16 {
        let size = f64::from(size);
        let s = size / 1000.0;
        let document = Document::open(stem_page(program, size)).expect("it opens");
        let page = document.page(0).expect("a page");
        let grey = RenderOptions {
            format: PixelFormat::Gray8,
            ..RenderOptions::default()
        };
        for hinting in [Hinting::Font, Hinting::FontOrAuto] {
            let bitmap = page.render(&RenderOptions {
                hinting,
                ..grey.clone()
            });
            assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
            let w = whole(80.0 * s).max(1.0);
            let left = 10 + whole(140.0 * s - w / 2.0) as i32;
            let bar = whole(50.0 * s).max(1.0) as i32;
            let head = whole(700.0 * s) as i32;
            // The baseline is the boundary above row 30, the page being 40
            // pixels tall and the origin 10 up it.
            let (top, bottom) = (30 - head + bar, 30 - bar);
            assert!(top < bottom, "{program:?} at {size}: rows between the bars");
            for row in top..bottom {
                let at = row as usize * bitmap.stride;
                let pixels = &bitmap.data[at..at + bitmap.width as usize];
                let expected: Vec<u8> = (0..bitmap.width as i32)
                    .map(|x| {
                        if x >= left && x < left + w as i32 {
                            0
                        } else {
                            255
                        }
                    })
                    .collect();
                assert_eq!(
                    pixels,
                    &expected[..],
                    "{program:?} {hinting:?} at {size} points, row {row}"
                );
            }
            // The bars' rows: inked fully between the serifs' ends, which
            // move as the stem's edges moved (I1) and alone may stand inside
            // a pixel, and not at all outside them; and nothing above the
            // head or below the baseline.
            let ends = (
                f64::from(left) + (40.0 - 100.0) * s,
                f64::from(left) + w + (240.0 - 180.0) * s,
            );
            let bars = (30 - head..30 - head + bar).chain(30 - bar..30);
            for row in bars {
                let at = row as usize * bitmap.stride;
                for (x, &value) in bitmap.data[at..at + bitmap.width as usize]
                    .iter()
                    .enumerate()
                {
                    let (x0, x1) = (x as f64, x as f64 + 1.0);
                    if x1 <= ends.0 || x0 >= ends.1 {
                        assert_eq!(value, 255, "{program:?} at {size}: ({x}, {row})");
                    } else if x0 >= ends.0 && x1 <= ends.1 {
                        assert_eq!(value, 0, "{program:?} at {size}: ({x}, {row})");
                    }
                }
            }
            for row in [30 - head - 1, 30] {
                let at = row as usize * bitmap.stride;
                assert!(
                    bitmap.data[at..at + bitmap.width as usize]
                        .iter()
                        .all(|&v| v == 255),
                    "{program:?} at {size} points: row {row} is blank"
                );
            }
        }
        let plain = page.render(&grey);
        let mid = (30 - whole(350.0 * s) as i32) as usize * plain.stride;
        if plain.data[mid..mid + plain.width as usize]
            .iter()
            .any(|&v| v != 0 && v != 255)
        {
            partly += 1;
        }
    }
    assert!(
        partly > 0,
        "{program:?}: drawn unhinted, the stem inks a column partly at some size"
    );
}

#[test]
fn a_hinted_cff_stem_covers_whole_pixel_columns() {
    for program in [Program::Cff, Program::OpenType, Program::CidKeyed] {
        stems_cover_whole_columns(program);
    }
}

#[test]
fn a_hinted_type1_stem_covers_whole_pixel_columns() {
    stems_cover_whole_columns(Program::Type1);
}

/// Grey at 1x and 1.5x, RGB stripes at 1x, and grey with anti-aliasing off.
fn renders() -> [(&'static str, RenderOptions); 4] {
    let grey = |scale| RenderOptions {
        scale,
        format: PixelFormat::Gray8,
        ..RenderOptions::default()
    };
    [
        ("grey at 1x", grey(1.0)),
        ("grey at 1.5x", grey(1.5)),
        (
            "RGB stripes at 1x",
            RenderOptions {
                subpixel: Some(SubpixelOrder::Rgb),
                ..RenderOptions::default()
            },
        ),
        (
            "monochrome at 1x",
            RenderOptions {
                antialias: false,
                ..grey(1.0)
            },
        ),
    ]
}

/// **The option off draws what it drew before**: the option is off by
/// default, and off, the text page — `HImi-` in the bare CFF, the `OTTO`
/// face, the CID-keyed CFF and the Type 1 program at each size from 9 to 16
/// points — renders in grey, in stripes and in monochrome the very bytes it
/// rendered before CFF and Type 1 glyphs were fitted, whose fingerprints are
/// pinned here. On, under either hinting value, each render reports nothing
/// and differs from the page drawn off.
#[test]
fn the_option_off_draws_what_it_drew_before() {
    assert_eq!(RenderOptions::default().hinting, Hinting::Off);
    // Recorded from the renderer before CFF and Type 1 glyphs were fitted.
    let pins = [
        "0ff8454373d2707db601a8d6cc32038447ecdefc5a4c009396a424274f50c637",
        "42b3e2e67d9a0babf962461ebf8435fad21f0edbc30aaf7743c03300a4627487",
        "11e81eac557b8daa42434e950c31f9dea7b92057558c0021d9820e82abdd1025",
        "2e93eabda78f0cbf3d9319cd938aea4ca1d622f6ffbede79e0e2c4cb92ae7c5e",
    ];
    let document = Document::open(text_page()).expect("it opens");
    let page = document.page(0).expect("a page");
    for ((what, options), pin) in renders().into_iter().zip(pins) {
        let off = page.render(&options);
        assert!(off.warnings.is_empty(), "{what}: {:?}", off.warnings);
        assert!(ink(&off) > 1500, "{what}: the page draws");
        assert_eq!(
            fingerprint(&off),
            pin,
            "{what}: the text page as it rendered before CFF and Type 1 hinting"
        );
        for hinting in [Hinting::Font, Hinting::FontOrAuto] {
            let on = page.render(&RenderOptions {
                hinting,
                ..options.clone()
            });
            assert!(on.warnings.is_empty(), "{what}: {:?}", on.warnings);
            assert_ne!(on.data, off.data, "{what}: {hinting:?} fits the glyphs");
        }
    }
}
