//! The autohinter in the facade (FT-04d.6, `docs/design/hinting.md`, "An
//! autohinter"): with [`RenderOptions::hinting`] at [`Hinting::FontOrAuto`],
//! a glyph of a face that carries no hints — a TrueType face with no `fpgm`,
//! no `prep` and no glyph program, and a CFF or Type 1 glyph that declares no
//! stem — filled in render mode 0 with an axis-aligned, unstretched
//! em-to-device 2x2, is drawn from the outline the autohinter fits at its
//! size, standing on the whole pixel its origin rounds to; a glyph of a face
//! that carries hints is fitted by them, as under [`Hinting::Font`]; and with
//! the option off every byte is what it was.
//!
//! Every expectation is computed here from the design's rules. The face is
//! `autohint_support`'s, built byte by byte in five forms, whose glyphs this
//! file knows: its `l` a stem from 100 to 180, its `n` stems from 60 to 140
//! and 360 to 440, its x-height 500, its standard stems 80 and 60, at 1 000
//! units an em.

mod autohint_support;
mod postscript_support;

use autohint_support::{page, page_with, text_page, truetype, Program, Run, TrueType, TEXT_PAGE};
use tinker_pdf::{Bitmap, Document, Hinting, PixelFormat, RenderOptions, SubpixelOrder};

/// Liberation Sans Regular, a committed face whose `fpgm`, `prep`, `cvt `
/// and glyph programs hint it.
const SANS: &[u8] =
    include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf");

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

/// `options` with `hinting`.
fn hinted(options: &RenderOptions, hinting: Hinting) -> RenderOptions {
    RenderOptions {
        hinting,
        ..options.clone()
    }
}

/// Grey at 1x, the render each glyph is measured on.
fn grey() -> RenderOptions {
    RenderOptions {
        format: PixelFormat::Gray8,
        ..RenderOptions::default()
    }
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

/// The page a glyph is measured on, 40 points square: `text` at `size`
/// points in `program`'s font, its origin on whole points, `(10, 10)`. The
/// baseline is the boundary above row 30 of a render at 1x.
fn glyph_page(program: Program, text: &str, size: f64) -> Vec<u8> {
    page(
        &[Run {
            program,
            text: text.to_owned(),
            size,
            at: (10.0, 10.0),
        }],
        (40.0, 40.0),
    )
}

/// The row of a 1x render of a [`glyph_page`] `height` whole pixels above
/// the baseline, counting the row just above it as 1.
fn row_above(bitmap: &Bitmap, height: i32) -> &[u8] {
    let row = (30 - height) as usize;
    &bitmap.data[row * bitmap.stride..][..bitmap.width as usize]
}

/// Whether `pixels` is black in each of `columns`, each its leftmost column
/// and its width, and white everywhere else.
fn only(pixels: &[u8], columns: &[(i32, i32)]) -> bool {
    pixels.iter().enumerate().all(|(x, &value)| {
        let x = x as i32;
        let inside = columns
            .iter()
            .any(|&(left, width)| x >= left && x < left + width);
        value == if inside { 0 } else { 255 }
    })
}

/// **An unhinted face's stems cover whole pixels** (the row's first
/// property): the `l` and the `n` of each of the face's five programs, at 8
/// to 16 points from an integral origin, rendered in grey at 1x with
/// `FontOrAuto`, ink every row their stems alone cross in exactly the
/// columns the design puts each stem on — `max(1, round(80 s))` pixels
/// wide, its standard width, its lower edge at `round(c s − w/2)` for its
/// centre `c` (S6, S7, S9) — fully, and every other column not at all, the
/// glyph's origin at the pixel it rounds to. The rows looked at are those
/// from the baseline up — from the second, for the CID-keyed program, whose
/// glyphs meet no zone, so that its feet stand where the stems' fit moved
/// them, under a pixel from the baseline. Drawn unhinted, the same rows hold
/// partly inked columns at some size, and under `Font`, which never
/// autohints, the glyphs draw as unhinted.
#[test]
fn an_unhinted_faces_stems_cover_whole_pixels() {
    for program in Program::ALL {
        let lowest = if program.named() { 1 } else { 2 };
        let mut partly = 0;
        for size in 8..=16 {
            let size = f64::from(size);
            let s = size / 1000.0;
            let w = whole(80.0 * s).max(1.0);
            let stem = |centre: f64| (10 + whole(centre * s - w / 2.0) as i32, w as i32);
            for (text, columns, rows) in [
                ("l", vec![stem(140.0)], (500.0 * s) as i32 - 1),
                ("n", vec![stem(100.0), stem(400.0)], (440.0 * s) as i32 - 1),
            ] {
                let document = Document::open(glyph_page(program, text, size)).expect("it opens");
                let page = document.page(0).expect("a page");
                let auto = page.render(&hinted(&grey(), Hinting::FontOrAuto));
                assert!(auto.warnings.is_empty(), "{:?}", auto.warnings);
                assert!(
                    rows >= lowest,
                    "{program:?} {text} at {size}: rows to look at"
                );
                for height in lowest..=rows {
                    assert!(
                        only(row_above(&auto, height), &columns),
                        "{program:?} {text} at {size} points, {height} pixels up: {:?} \
                         against the stems {columns:?}",
                        row_above(&auto, height)
                    );
                }
                let plain = page.render(&grey());
                let font = page.render(&hinted(&grey(), Hinting::Font));
                assert_eq!(
                    font.data, plain.data,
                    "{program:?} {text} at {size}: Font draws a face with no hints unhinted"
                );
                if (lowest..=rows).any(|height| {
                    row_above(&plain, height)
                        .iter()
                        .any(|&value| value != 0 && value != 255)
                }) {
                    partly += 1;
                }
            }
        }
        assert!(
            partly > 0,
            "{program:?}: drawn unhinted, a stem inks a column partly at some size"
        );
    }
}

/// **Its x-height ends on a pixel row** (the row's second property): the
/// `x`, `z`, `n` and `o` of each program whose glyphs reach the Latin
/// writing system — every one but the CID-keyed program, which names no
/// glyph — at 8 to 16 points from an integral origin, rendered in grey at 1x
/// with `FontOrAuto`, ink nothing above the row whose top is the x-height on
/// its whole pixel, `round(500 s)` pixels up, and ink that row; the `z`'s
/// and the `n`'s top bars ink it fully across their middle. Drawn unhinted,
/// the `z`'s top bar inks a row partly at some size.
#[test]
fn its_x_height_ends_on_a_pixel_row() {
    for program in Program::ALL.into_iter().filter(|program| program.named()) {
        let mut partly = 0;
        for size in 8..=16 {
            let size = f64::from(size);
            let s = size / 1000.0;
            let x_height = whole(500.0 * s) as i32;
            for (text, middle) in [
                ("x", None),
                ("z", Some(240.0)),
                ("n", Some(250.0)),
                ("o", None),
            ] {
                let document = Document::open(glyph_page(program, text, size)).expect("it opens");
                let page = document.page(0).expect("a page");
                let auto = page.render(&hinted(&grey(), Hinting::FontOrAuto));
                assert!(auto.warnings.is_empty(), "{:?}", auto.warnings);
                for height in x_height + 1..30 {
                    assert!(
                        row_above(&auto, height).iter().all(|&value| value == 255),
                        "{program:?} {text} at {size} points: ink {height} pixels up, above \
                         the x-height at {x_height}"
                    );
                }
                let top = row_above(&auto, x_height);
                assert!(
                    top.iter().any(|&value| value != 255),
                    "{program:?} {text} at {size} points: the x-height row, {x_height} up, \
                     is blank"
                );
                if let Some(middle) = middle {
                    let column = 10 + (middle * s) as usize;
                    assert_eq!(
                        top[column], 0,
                        "{program:?} {text} at {size} points: the top bar's middle at the \
                         x-height row, {top:?}"
                    );
                }
                if text == "z" {
                    let plain = page.render(&grey());
                    let column = 10 + (240.0 * s) as usize;
                    let rows = (500.0 * s).ceil() as i32;
                    if (1..=rows).any(|height| {
                        let value = row_above(&plain, height)[column];
                        value != 0 && value != 255
                    }) {
                        partly += 1;
                    }
                }
            }
        }
        assert!(
            partly > 0,
            "{program:?}: drawn unhinted, the z's top bar inks a row partly at some size"
        );
    }
}

/// A page `width` by `height` points of Liberation Sans, embedded as a
/// TrueType font under `WinAnsiEncoding`, showing `text` on a line at each
/// size from 8 to 16 points, each origin at a fraction of a point.
fn sans_page(text: &str) -> Vec<u8> {
    let mut content = String::new();
    for (line, size) in (8..=16).enumerate() {
        let y = 170.0 - 18.0 * line as f64 + 0.13 * line as f64;
        content.push_str(&format!(
            "BT 0 g /F0 {size} Tf {} {y} Td ({text}) Tj ET\n",
            4.0 + 0.29 * line as f64
        ));
    }
    let widths = vec!["600"; 95].join(" ");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 180] \
         /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R >>"
            .to_owned(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    let mut add = |out: &mut Vec<u8>, number: usize, body: &[u8]| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    for (index, body) in objects.iter().enumerate() {
        add(&mut out, index + 1, body.as_bytes());
    }
    let stream = |dict: &str, data: &[u8]| {
        let mut body = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        body
    };
    add(&mut out, 4, &stream("", content.as_bytes()));
    add(
        &mut out,
        5,
        format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /LiberationSans \
             /Encoding /WinAnsiEncoding /FirstChar 32 /LastChar 126 /Widths [{widths}] \
             /FontDescriptor 6 0 R >>"
        )
        .as_bytes(),
    );
    add(
        &mut out,
        6,
        b"<< /Type /FontDescriptor /FontName /LiberationSans /Flags 32 \
          /FontBBox [-203 -303 1050 910] /ItalicAngle 0 /Ascent 905 /Descent -212 \
          /CapHeight 729 /StemV 80 /FontFile2 7 0 R >>",
    );
    add(
        &mut out,
        7,
        &stream(&format!("/Length1 {}", SANS.len()), SANS),
    );
    let xref = out.len();
    out.extend_from_slice(b"xref\n0 8\n0000000000 65535 f \n");
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    out
}

/// `text` in the TrueType face that `carries` what it says, on a line at
/// each size from 8 to 16 points, each origin at a fraction of a point.
fn truetype_page(carries: TrueType, text: &str) -> Vec<u8> {
    let runs: Vec<Run> = (8..=16)
        .enumerate()
        .map(|(line, size)| Run {
            program: Program::TrueType,
            text: text.to_owned(),
            size: f64::from(size),
            at: (
                4.0 + 0.31 * line as f64,
                TEXT_PAGE.1 - 16.0 - 17.0 * line as f64 + 0.17 * line as f64,
            ),
        })
        .collect();
    page_with(&truetype(carries), &runs, TEXT_PAGE)
}

/// The faces a render measured for the autohinter.
fn analysed(bitmap: &Bitmap) -> u64 {
    bitmap
        .stats
        .as_ref()
        .map_or(u64::MAX, |stats| stats.faces_analysed)
}

/// **A hinted face is not autohinted** (`docs/design/hinting.md`, "Which
/// glyphs are unhinted"): under `FontOrAuto` a glyph of a face that carries
/// hints draws exactly what `Font` draws, in grey, in stripes and in
/// monochrome, and its face is never measured — Liberation Sans, whose
/// `fpgm`, `prep` and glyph programs fit it; the test face carrying a `prep`
/// and no other program; the test face's `l` carrying a program of its own
/// in a face with neither `fpgm` nor `prep`; and `postscript_support`'s CFF
/// and Type 1 glyphs, which declare stems. The test face's other glyphs,
/// beside that `l`, are the autohinter's, and its face is measured for them.
#[test]
fn a_hinted_face_is_not_autohinted() {
    let pages = [
        ("Liberation Sans", sans_page("Hamburg")),
        (
            "a face with a prep",
            truetype_page(TrueType::WithPrep, "Hlnoxz"),
        ),
        (
            "an l with a program",
            truetype_page(TrueType::ProgramOnL, "l"),
        ),
        ("declared stems", postscript_support::text_page()),
    ];
    for (what, bytes) in pages {
        let document = Document::open(bytes).expect("it opens");
        let page = document.page(0).expect("a page");
        for (how, options) in renders() {
            let options = RenderOptions {
                stats: true,
                ..options
            };
            let font = page.render(&hinted(&options, Hinting::Font));
            let auto = page.render(&hinted(&options, Hinting::FontOrAuto));
            assert!(
                auto.warnings.is_empty(),
                "{what}, {how}: {:?}",
                auto.warnings
            );
            assert!(ink(&auto) > 0, "{what}, {how}: the page draws");
            assert_eq!(
                fingerprint(&auto),
                fingerprint(&font),
                "{what}, {how}: FontOrAuto draws what Font draws"
            );
            assert_eq!(analysed(&auto), 0, "{what}, {how}: no face is measured");
            let plain = page.render(&hinted(&options, Hinting::Off));
            assert_ne!(
                font.data, plain.data,
                "{what}, {how}: the face's hints fit it"
            );
        }
    }
    let document = Document::open(truetype_page(TrueType::ProgramOnL, "Hnoxz")).expect("it opens");
    let page = document.page(0).expect("a page");
    let options = RenderOptions {
        stats: true,
        ..grey()
    };
    let auto = page.render(&hinted(&options, Hinting::FontOrAuto));
    let font = page.render(&hinted(&options, Hinting::Font));
    assert_ne!(
        auto.data, font.data,
        "the glyphs carrying no program are autohinted beside the l"
    );
    assert_eq!(analysed(&auto), 1, "and their face is measured, once");
}

/// A page of 500 glyphs in `program`'s font: ten lines of fifty, `Hlnoxz`
/// over and over, a line at each size from 8 to 12 points twice over.
fn crowded_page(program: Program) -> Vec<u8> {
    let line: String = "Hlnoxz".chars().cycle().take(50).collect();
    let runs: Vec<Run> = (0..10)
        .map(|at| Run {
            program,
            text: line.clone(),
            size: f64::from(8 + at % 5),
            at: (2.0 + 0.1 * at as f64, 290.0 - 14.0 * at as f64),
        })
        .collect();
    page(&runs, (400.0, 300.0))
}

/// **The face is analysed once per page**: a page of 500 glyphs of the
/// face, in each of its five programs, at five sizes, rendered with
/// `FontOrAuto` and counting its work, draws its 500 glyphs and measures the
/// face once (`Stats::faces_analysed`), however many of its glyphs and
/// sizes are fitted, and each render of the page once again; a display list
/// of the page measures it at its first render and keeps it for every one
/// after, which measures nothing; under `Font` and with the option off,
/// nothing is measured at all.
#[test]
fn the_face_is_analysed_once_per_page() {
    for program in Program::ALL {
        let document = Document::open(crowded_page(program)).expect("it opens");
        let page = document.page(0).expect("a page");
        let counted = |hinting| {
            page.render(&RenderOptions {
                stats: true,
                hinting,
                ..grey()
            })
        };
        let first = counted(Hinting::FontOrAuto);
        assert!(
            first.warnings.is_empty(),
            "{program:?}: {:?}",
            first.warnings
        );
        let stats = first.stats.expect("counted");
        assert_eq!(
            stats.drawn_glyphs, 500,
            "{program:?}: the page draws 500 glyphs"
        );
        assert_eq!(
            stats.faces_analysed, 1,
            "{program:?}: the face is measured once"
        );
        let again = counted(Hinting::FontOrAuto);
        assert_eq!(
            analysed(&again),
            1,
            "{program:?}: each render measures it once"
        );
        assert_eq!(again.data, first.data, "{program:?}: and fits it alike");
        let list = page.display_list();
        let listed = |hinting| {
            list.render(&RenderOptions {
                stats: true,
                hinting,
                ..grey()
            })
        };
        let recorded = listed(Hinting::FontOrAuto);
        assert_eq!(
            recorded.data, first.data,
            "{program:?}: the list draws the page"
        );
        assert_eq!(
            analysed(&recorded),
            1,
            "{program:?}: the list measures it once"
        );
        assert_eq!(
            analysed(&listed(Hinting::FontOrAuto)),
            0,
            "{program:?}: a render of the list finds it measured"
        );
        for hinting in [Hinting::Font, Hinting::Off] {
            assert_eq!(
                analysed(&counted(hinting)),
                0,
                "{program:?}: {hinting:?} measures nothing"
            );
        }
    }
}

/// **The option off draws what it drew before**: the option is off by
/// default, and off, the text page — `Hlnoxz` in each of the face's five
/// programs at each size from 8 to 16 points — renders in grey, in stripes
/// and in monochrome the very bytes it rendered before the autohinter was
/// reached, whose fingerprints are pinned here; `Font`, which never
/// autohints, draws the same bytes, the face carrying no hints. `FontOrAuto`
/// reports nothing and differs from the page drawn off.
#[test]
fn the_option_off_draws_what_it_drew_before() {
    assert_eq!(RenderOptions::default().hinting, Hinting::Off);
    // Recorded from the renderer before the autohinter was reached.
    let pins = [
        "34d798fab89a246e50d048f91522f8bc27c4a7b25cfe4dac128339d330a78e27",
        "c5c7e5add052c27faa42bcf5637e922057d71231890b7aac7f528ea80face1ed",
        "2d317ceea9d5fbdabefdd1dc858be9fe305eb73927cf649811ad484703d55ff5",
        "520c4ce1656f88ccb95d3a98a806052211d4b4868f03e02886289c546b0033ff",
    ];
    let document = Document::open(text_page()).expect("it opens");
    let page = document.page(0).expect("a page");
    for ((what, options), pin) in renders().into_iter().zip(pins) {
        let off = page.render(&options);
        assert!(off.warnings.is_empty(), "{what}: {:?}", off.warnings);
        assert!(ink(&off) > 3000, "{what}: the page draws");
        assert_eq!(
            fingerprint(&off),
            pin,
            "{what}: the text page as it rendered before the autohinter was reached"
        );
        let font = page.render(&hinted(&options, Hinting::Font));
        assert_eq!(
            fingerprint(&font),
            pin,
            "{what}: Font draws a face that carries no hints unhinted"
        );
        let auto = page.render(&hinted(&options, Hinting::FontOrAuto));
        assert!(auto.warnings.is_empty(), "{what}: {:?}", auto.warnings);
        assert_ne!(auto.data, off.data, "{what}: FontOrAuto fits the glyphs");
    }
}
