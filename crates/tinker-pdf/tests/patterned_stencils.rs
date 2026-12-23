//! A stencil mask painted with a pattern (8.9.6.2): the current colour an image
//! mask is painted in is a pattern where the current colour space is one
//! (8.7.1), so where the mask paints, the pattern shows, as it does where a path
//! is filled with it.
//!
//! Each sample of the masks here is a whole number of pixels a side, so what one
//! paints is some squares of the page, and every render of it is held to the
//! render of those squares filled in the same state.

use tinker_pdf::{
    Bitmap, Document, ImagePath, PixelFormat, PixelRegion, RenderOptions, RenderWarning,
};

mod render_support;
use render_support::{raw_pdf, raw_stream};

/// The side of a mask in samples, and of one of its samples in units.
const SAMPLES: u32 = 8;
const SAMPLE: u32 = 6;

/// Whether the mask paints its sample `(x, y)`, counted from its upper left.
fn painted(x: u32, y: u32) -> bool {
    (x * 3 + y * 5) % 7 < 4
}

/// The mask's rows: a sample of zero is painted (8.9.6.2).
fn rows() -> Vec<u8> {
    (0..SAMPLES)
        .map(|y| (0..SAMPLES).fold(0, |row, x| row << 1 | u8::from(!painted(x, y))))
        .collect()
}

/// The samples it paints as a path, of `side` a sample, its lower left corner at
/// `at` in both axes.
fn squares(side: u32, at: u32) -> String {
    let every = || (0..SAMPLES).flat_map(|y| (0..SAMPLES).map(move |x| (x, y)));
    every()
        .filter(|&(x, y)| painted(x, y))
        .map(|(x, y)| {
            let (left, low) = (at + x * side, at + (SAMPLES - 1 - y) * side);
            format!("{left} {low} {side} {side} re ")
        })
        .collect::<String>()
        + "f"
}

/// The mask as an inline image over the unit square.
fn inline() -> String {
    let samples: String = rows().iter().map(|row| format!("{row:02X}")).collect();
    format!("BI /W 8 /H 8 /IM true /BPC 1 /F /AHx ID {samples}> EI")
}

const AT: u32 = 8;

/// The operators that put an image where the squares are.
fn over_the_squares() -> String {
    let side = SAMPLES * SAMPLE;
    format!("{side} 0 0 {side} {AT} {AT} cm")
}

/// A 64 by 64 page that `content` draws, `/Fm0` being a form that `group` draws
/// in a knockout group. What it names: `/Im0`, the mask; `/Pic`, a picture of
/// one red sample; `/Axial`, `/Mesh`, `/Cell`, `/Shape` and `/None`, patterns;
/// `/Dyed`, the space of the uncoloured one; graphics states; and `/T3`, a font
/// without resources whose `A` is the mask and whose `B` is the squares.
fn page(content: &str, group: &str) -> Vec<u8> {
    let kind = "/Type /XObject /Subtype";
    let form = format!("{kind} /Form /BBox [0 0 64 64] /Group");
    let axial = "<< /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceRGB \
                 /Coords [0 0 64 64] /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] \
                 /C1 [0 0 1] /N 1 >> /Extend [true true] >> >>";
    let cell = "/PatternType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 \
                /Matrix [1 0 0 1 3 2] /Resources << >>";
    let patterns = "/Axial 6 0 R /Mesh << /PatternType 2 /Shading 7 0 R >> /Cell 8 0 R \
                    /Shape 9 0 R /None << /PatternType 9 >>";
    let states = "/Half << /ca 0.5 >> /Shaped << /ca 0.5 /AIS true >> \
                  /Under << /SMask << /S /Luminosity /G 10 0 R >> >> /Multiply << /BM /Multiply >>";
    let resources = format!(
        "/XObject << /Im0 5 0 R /Fm0 11 0 R /Pic 12 0 R >> /Pattern << {patterns} >> \
         /ExtGState << {states} >> /ColorSpace << /Dyed [/Pattern /DeviceRGB] >> \
         /Font << /T3 13 0 R >>"
    );
    let glyph = |draws: String| raw_stream("", format!("8 0 0 0 8 8 d1 {draws}").as_bytes());
    raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 64 64] /Contents 4 0 R \
             /Resources << {resources} >> >>"
        )
        .into_bytes(),
        raw_stream("", content.as_bytes()),
        raw_stream(
            &format!("{kind} /Image /Width 8 /Height 8 /ImageMask true /BitsPerComponent 1"),
            &rows(),
        ),
        axial.as_bytes().to_vec(),
        raw_stream(
            "/ShadingType 4 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8 \
             /BitsPerFlag 8 /Decode [0 64 0 64 0 1 0 1 0 1] /Filter /ASCIIHexDecode",
            b"000a0aFF0000 00F00a00FF00 0064F00000FF>",
        ),
        raw_stream(
            &format!("{cell} /PaintType 1"),
            b"0 0 1 rg 0 0 5 5 re f 0 1 0 rg 5 5 4 3 re f",
        ),
        raw_stream(
            &format!("{cell} /PaintType 2"),
            b"0 0 5 5 re f 6 6 3 4 re f",
        ),
        raw_stream(
            &format!("{form} << /S /Transparency /CS /DeviceGray /I true >>"),
            b"0.25 g 0 0 64 64 re f 1 g 0 20 64 25 re f",
        ),
        raw_stream(
            &format!("{form} << /S /Transparency /K true >> /Resources << {resources} >>"),
            group.as_bytes(),
        ),
        raw_stream(
            &format!("{kind} /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8"),
            &[255, 0, 0],
        ),
        b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 8 8] /FontMatrix [0.125 0 0 0.125 0 0] \
          /CharProcs << /A 14 0 R /B 15 0 R >> /FirstChar 65 /LastChar 66 /Widths [8 8] \
          /Encoding << /Type /Encoding /Differences [65 /A /B] >> >>"
            .to_vec(),
        glyph(format!("8 0 0 8 0 0 cm {}", inline())),
        glyph(squares(1, 0)),
    ])
}

/// What selects each pattern that paints as the fill colour.
const PATTERNS: [&str; 4] = [
    "/Pattern cs /Axial scn",
    "/Pattern cs /Mesh scn",
    "/Pattern cs /Cell scn",
    "/Dyed cs 1 0.5 0 /Shape scn",
];

fn document(bytes: Vec<u8>) -> Document {
    Document::open(bytes).expect("it opens")
}

fn render(bytes: &[u8], options: &RenderOptions) -> Bitmap {
    let document = document(bytes.to_vec());
    document.page(0).expect("a page").render(options)
}

/// How many pixels of `bitmap` the page under it does not show through whole.
fn drawn(bitmap: &Bitmap) -> usize {
    let empty = &bitmap.data[..bitmap.components()];
    bitmap
        .data
        .chunks_exact(bitmap.components())
        .filter(|pixel| *pixel != empty)
        .count()
}

/// **A stencil painted with a pattern is the pattern where it paints**: a
/// shading, a mesh, a coloured cell and one in the colour it is given, each at
/// the place it has on the page and not in the image's square, drawn as an XObject
/// and inline, clipped, half opaque, under a soft mask, blended, in a knockout
/// group and as an element's shape.
#[test]
fn a_stencil_is_the_pattern_it_is_painted_with() {
    let place = over_the_squares();
    let path = squares(SAMPLE, AT);
    let states = [
        ("plain", ""),
        ("clipped", "20 14 30 21 re W n"),
        ("clipped by a curve", "10 10 m 60 10 60 60 10 60 c h W n"),
        ("half opaque", "/Half gs"),
        ("under a soft mask", "/Under gs"),
        ("blended", "0.2 0.9 0.6 rg 0 0 40 64 re f /Multiply gs"),
    ];
    for paint in PATTERNS {
        for (what, state) in states {
            let set = format!("{state} {paint}");
            let filled = render(
                &page(&format!("{set} {path}"), ""),
                &RenderOptions::default(),
            );
            assert_eq!(filled.warnings, []);
            assert!(drawn(&filled) > 60, "{paint}, {what}: something is drawn");
            for draw in ["/Im0 Do".to_string(), inline()] {
                let stencil = page(&format!("{set} q {place} {draw} Q"), "");
                let stencil = render(&stencil, &RenderOptions::default());
                assert_eq!(stencil.warnings, [], "{paint}, {what}");
                assert!(stencil.data == filled.data, "{paint}, {what}: {draw:.7}");
            }
        }
        for set in ["", "/Half gs", "/Under gs", "/Shaped gs"] {
            let backed = |draws: String| format!("0 0.5 0 rg 0 0 40 40 re f {set} {paint} {draws}");
            let filled = page("0.5 g 0 0 64 30 re f /Fm0 Do", &backed(path.clone()));
            let filled = render(&filled, &RenderOptions::default());
            let stencil = backed(format!("q {place} /Im0 Do Q"));
            let stencil = page("0.5 g 0 0 64 30 re f /Fm0 Do", &stencil);
            let stencil = render(&stencil, &RenderOptions::default());
            assert_eq!(stencil.warnings, []);
            assert!(
                stencil.data == filled.data,
                "{paint}, knocked out by {set:?}"
            );
        }
    }
}

/// **On every page it is as fine as the fill, and a part of the page is the
/// page's**: in ink, at sixteen bits, at half its size where a sample is three
/// pixels, and a rectangle at a time.
#[test]
fn a_patterned_stencil_is_the_same_on_every_page() {
    let place = over_the_squares();
    let path = squares(SAMPLE, AT);
    let pages = [
        RenderOptions::default(),
        RenderOptions {
            format: PixelFormat::CmykA8,
            allow_cmyk: true,
            ..RenderOptions::default()
        },
        RenderOptions {
            format: PixelFormat::Rgba16,
            ..RenderOptions::default()
        },
        RenderOptions {
            scale: 0.5,
            ..RenderOptions::default()
        },
        RenderOptions {
            transparent: true,
            ..RenderOptions::default()
        },
    ];
    for paint in PATTERNS {
        let stencil = page(&format!("{paint} q {place} /Im0 Do Q"), "");
        let filled = page(&format!("{paint} {path}"), "");
        for options in &pages {
            let whole = render(&stencil, options);
            assert_eq!(whole.warnings, []);
            assert!(whole.data == render(&filled, options).data, "{paint}");
            let (across, down) = (whole.width / 2 + 3, whole.height / 2 - 5);
            for (left, top) in [(0, 0), (5, 9), (whole.width / 2, down)] {
                let region = PixelRegion::new(left, top, across, down);
                let part = render(
                    &stencil,
                    &RenderOptions {
                        region: Some(region),
                        ..options.clone()
                    },
                );
                let size = whole.components();
                for y in 0..part.height as usize {
                    let row = (y + top as usize) * whole.stride + left as usize * size;
                    let width = part.width as usize * size;
                    assert!(
                        part.data[y * part.stride..][..width] == whole.data[row..][..width],
                        "{paint}: row {y} of the part at ({left}, {top})"
                    );
                }
            }
        }
    }
}

/// **A glyph that is a stencil shows the pattern the text is painted with**
/// (9.6.5's `d1`: its shape alone, in the current colour), as one drawn as a path
/// does: a bitmap font's text in a gradient.
#[test]
fn a_bitmap_glyph_is_painted_with_the_texts_pattern() {
    for paint in PATTERNS {
        let shown = |code: char| {
            let text = format!("{paint} BT /T3 48 Tf {AT} {AT} Td ({code}) Tj ET");
            render(&page(&text, ""), &RenderOptions::default())
        };
        let (stencil, filled) = (shown('A'), shown('B'));
        assert_eq!(stencil.warnings, []);
        assert!(drawn(&stencil) > 60, "{paint}: something is drawn");
        assert!(stencil.data == filled.data, "{paint}");
    }
}

/// **A pattern that cannot be painted leaves its stencil unpainted and says
/// so**, as it does a fill, and an image that is no mask has its own colours
/// whatever the fill colour is.
#[test]
fn what_a_stencils_pattern_does_not_change() {
    let place = over_the_squares();
    let draw = |paint: &str, name: &str| {
        let content = format!("{paint} q {place} /{name} Do Q");
        render(&page(&content, ""), &RenderOptions::default())
    };
    let unpainted = draw("/Pattern cs /None scn", "Im0");
    let none = RenderWarning::UnsupportedPattern {
        name: "None".to_string(),
    };
    assert_eq!(unpainted.warnings, [none]);
    assert_eq!(drawn(&unpainted), 0);

    let picture = draw("", "Pic");
    assert_eq!(drawn(&picture), 48 * 48);
    for paint in PATTERNS {
        assert!(draw(paint, "Pic").data == picture.data, "{paint}");
    }
}

/// **What the cell of a stencil's pattern draws is on the page**, and is listed
/// as an image of that pattern after the stencil: from an XObject and from an
/// inline image, and not where the image drawn is no mask.
#[test]
fn the_images_of_a_stencils_pattern_are_listed() {
    let place = over_the_squares();
    let pattern = |draw: &str| {
        let content = format!("/Pattern cs /P scn q {place} {draw} Q");
        let picture = "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
                       /ColorSpace /DeviceGray";
        raw_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 64 64] /Contents 4 0 R /Resources \
              << /Pattern << /P 5 0 R >> /XObject << /Im0 6 0 R /Pic 7 0 R >> >> >>"
                .to_vec(),
            raw_stream("", content.as_bytes()),
            raw_stream(
                "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 \
                 /YStep 10 /Resources << /XObject << /Dot 7 0 R >> >>",
                b"q 5 0 0 5 1 1 cm /Dot Do Q",
            ),
            raw_stream(
                "/Type /XObject /Subtype /Image /Width 8 /Height 8 /ImageMask true \
                 /BitsPerComponent 1",
                &rows(),
            ),
            raw_stream(picture, &[90]),
        ])
    };
    let listed = |draw: &str| -> Vec<(Option<u32>, bool)> {
        let document = document(pattern(draw));
        let images = document.page(0).expect("a page").images();
        let of_the_cell = |path: &ImagePath| matches!(path, ImagePath::TilingCell { pattern, .. } if pattern.num == 5);
        images
            .iter()
            .map(|image| {
                (
                    image.reference.map(|reference| reference.num),
                    image.paths.iter().any(of_the_cell),
                )
            })
            .collect()
    };
    assert_eq!(listed("/Im0 Do"), [(Some(6), false), (Some(7), true)]);
    assert_eq!(listed(&inline()), [(None, false), (Some(7), true)]);
    assert_eq!(listed("/Pic Do"), [(Some(7), false)]);
}
