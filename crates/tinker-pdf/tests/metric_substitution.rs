//! Metric-matched substitution (FT-14, `docs/design/metric-substitution.md`):
//! a face a provider substitutes for a font the document does not embed,
//! with the document's switch on, fitted glyph by glyph to the widths the
//! document states.
//!
//! Every face here is written byte by byte in `matching_support`, and every
//! expected point is computed here from the face's own outline with the
//! design's arithmetic. A page's outlines are read exactly — every bit — out
//! of its command stream, whose `Outline` records are the answers the
//! renderer's glyph source gave (`docs/design/command-stream.md`); its pixels
//! and its SVG are held to a twin that embeds a face whose glyphs already
//! have the transformed shapes, so the renderer and `to_svg` are seen drawing
//! the transformed outline.
//!
//! It also prices the switch (FT-14.5a): every pinned page the other suites
//! draw through a substituted face, drawn here off and on from the builders
//! those suites draw them with, against the design's list of the pins that
//! move.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod embed_support;
mod matching_support;
mod render_support;
mod surface_support;
mod written_support;

use std::sync::Arc;

use tinker_pdf::write::{save, SaveOptions};
use tinker_pdf::{
    Bitmap, CommandKind, CommandStream, Document, Hinting, OpenOptions, PixelFormat, PixelRegion,
    RenderOptions, SimpleFontProvider, SvgOptions,
};
use tinker_pdf::{FontEmbedding, FontProvider};
use tinker_pdf_font::{glyf, Outline, Segment, Sfnt};

use matching_support::{opened, page, rect, truetype, Descriptor, Face, Font, Glyph, Os2};
use render_support::{curvy_font, symbol_face, symbols_page};
#[cfg(feature = "cmap-predefined")]
use render_support::{fallback_face, substituted_cjk_page};

/// The em, in font units, of every face here.
const EM: f64 = 1000.0;

/// Each glyph's em outline as `GlyphSource::outline` answered it on the
/// first page of `document`, by code: the command stream's `Outline`
/// records, read to the bit.
fn outlines(document: &Document) -> Vec<(u32, Outline)> {
    let bytes = document.page(0).expect("a page").command_stream();
    let stream = CommandStream::parse(&bytes).expect("the stream reads");
    let mut out = Vec::new();
    for record in stream.records() {
        if record.command_kind() != Some(CommandKind::Outline) {
            continue;
        }
        let fields = record.read();
        if !fields.flag(3).expect("found") {
            continue;
        }
        let code = fields.unsigned32(2).expect("a code");
        let ops = fields.bytes(4).expect("operators");
        let numbers = fields.reals(5).expect("numbers");
        let mut at = 0usize;
        let mut segments = Vec::new();
        for op in ops.iter() {
            let take = match op {
                0 | 1 => 2,
                2 => 4,
                3 => 6,
                _ => 0,
            };
            let v = &numbers[at..at + take];
            at += take;
            segments.push(match op {
                0 => Segment::MoveTo { x: v[0], y: v[1] },
                1 => Segment::LineTo { x: v[0], y: v[1] },
                2 => Segment::QuadTo {
                    cx: v[0],
                    cy: v[1],
                    x: v[2],
                    y: v[3],
                },
                3 => Segment::CurveTo {
                    c1x: v[0],
                    c1y: v[1],
                    c2x: v[2],
                    c2y: v[3],
                    x: v[4],
                    y: v[5],
                },
                _ => Segment::Close,
            });
        }
        out.push((code, Outline { segments }));
    }
    out.sort_by_key(|(code, _)| *code);
    out.dedup_by_key(|(code, _)| *code);
    out
}

/// Every point of `outline`, on and off the curve, in order.
fn points(outline: &Outline) -> Vec<(f64, f64)> {
    outline
        .segments
        .iter()
        .flat_map(|segment| match *segment {
            Segment::MoveTo { x, y } | Segment::LineTo { x, y } => vec![(x, y)],
            Segment::QuadTo { cx, cy, x, y } => vec![(cx, cy), (x, y)],
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => vec![(c1x, c1y), (c2x, c2y), (x, y)],
            Segment::Close => Vec::new(),
        })
        .collect()
}

/// Glyph `glyph` of `face` as the facade reads a `glyf` face's: its outline
/// in font units, each coordinate times one over the units per em.
fn em_outline(face: &[u8], glyph: u16) -> Outline {
    let sfnt = Sfnt::parse(face).expect("the face parses");
    let outline = glyf::outline(&sfnt, glyph).expect("an outline");
    let factor = 1.0 / EM;
    Outline {
        segments: outline
            .segments
            .iter()
            .map(|segment| match *segment {
                Segment::MoveTo { x, y } => Segment::MoveTo {
                    x: x * factor,
                    y: y * factor,
                },
                Segment::LineTo { x, y } => Segment::LineTo {
                    x: x * factor,
                    y: y * factor,
                },
                Segment::QuadTo { cx, cy, x, y } => Segment::QuadTo {
                    cx: cx * factor,
                    cy: cy * factor,
                    x: x * factor,
                    y: y * factor,
                },
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => Segment::CurveTo {
                    c1x: c1x * factor,
                    c1y: c1y * factor,
                    c2x: c2x * factor,
                    c2y: c2y * factor,
                    x: x * factor,
                    y: y * factor,
                },
                Segment::Close => Segment::Close,
            })
            .collect(),
    }
}

/// A face whose advances differ from the widths [`WIDTHS`] states: `A` a box
/// filling its 500-unit advance, `B` a box inside its 800-unit one, `C` a
/// quadratic lens across its 400-unit one, and `D`, which `/Widths` does not
/// reach, a box in a 400-unit advance.
fn unfitted_face() -> Face {
    Face::of(vec![
        Glyph {
            ch: 'A',
            advance: 500,
            contours: vec![rect(0, 0, 500, 700)],
        },
        Glyph {
            ch: 'B',
            advance: 800,
            contours: vec![rect(40, 0, 760, 700)],
        },
        Glyph {
            ch: 'C',
            advance: 400,
            contours: vec![vec![(0, 0, true), (200, 700, false), (400, 0, true)]],
        },
        Glyph {
            ch: 'D',
            advance: 400,
            contours: vec![rect(100, 0, 300, 700)],
        },
    ])
}

/// The widths the page states for `A`, `B` and `C`, from `/FirstChar 65`;
/// `D` takes `/MissingWidth`, a default and not its width.
const WIDTHS: [f64; 3] = [600.0, 600.0, 500.0];

/// [`unfitted_face`]'s glyphs as the fit leaves them: each fitted glyph's
/// points scaled by its width over its advance — integers in font units — and
/// its advance the width; `D`, which the fit does not reach, as it was.
fn fitted_face() -> Face {
    Face::of(vec![
        Glyph {
            ch: 'A',
            advance: 600,
            contours: vec![rect(0, 0, 600, 700)],
        },
        Glyph {
            ch: 'B',
            advance: 600,
            contours: vec![rect(30, 0, 570, 700)],
        },
        Glyph {
            ch: 'C',
            advance: 500,
            contours: vec![vec![(0, 0, true), (250, 700, false), (500, 0, true)]],
        },
        Glyph {
            ch: 'D',
            advance: 400,
            contours: vec![rect(100, 0, 300, 700)],
        },
    ])
}

/// The page every fit test draws: `ABCD` at `size` points from `(10, 20)`,
/// in an unembedded font stating [`WIDTHS`], or in one embedding `program`.
fn fit_page(size: f64, program: Option<&[u8]>) -> Vec<u8> {
    page(
        &Font {
            base_font: "Fitted",
            first_char: 65,
            widths: &WIDTHS,
            descriptor: Descriptor::default(),
            program,
        },
        &format!("BT /F0 {size} Tf 10 20 Td (ABCD) Tj ET"),
        (100.0, 60.0),
    )
}

/// The first page of `document` rendered with `options`.
fn render(document: &Document, options: &RenderOptions) -> tinker_pdf::Bitmap {
    document.page(0).expect("a page").render(options)
}

/// **Substituted advances equal the widths the document states, exactly**
/// (FT-14.2): with the switch on, every code the page draws through a face
/// whose advances differ from `/Widths` is fitted — each point of its outline
/// at `(x / a) × w`, bit for bit, the advance's end on the stated width
/// exactly and `y` unmoved — and a code whose width is a default is drawn as
/// the face draws it. The render and the SVG are a twin's whose embedded
/// face has the fitted glyphs; with the switch off, they are the twin's that
/// embeds the face itself, as a substitute drew before the switch existed.
#[test]
fn substituted_advances_equal_widths_exactly() {
    let face = truetype(&unfitted_face());
    let unfitted = unfitted_face();
    let bytes = fit_page(20.0, None);
    let on = opened(bytes.clone(), face.clone(), true);
    assert!(on.metric_matching());

    let drawn = outlines(&on);
    let codes: Vec<u32> = drawn.iter().map(|(code, _)| *code).collect();
    assert_eq!(codes, [65, 66, 67, 68], "every code drawn has an outline");
    for (code, outline) in &drawn {
        let at = usize::try_from(code - 65).expect("a letter");
        let glyph = u16::try_from(at + 1).expect("a glyph");
        let face_outline = em_outline(&face, glyph);
        let fit = WIDTHS.get(at).map(|width| {
            let a = f64::from(unfitted.glyphs[at].advance) * (1.0 / EM);
            (a, width / 1000.0)
        });
        let expected: Vec<(f64, f64)> = points(&face_outline)
            .into_iter()
            .map(|(x, y)| match fit {
                Some((a, w)) => ((x / a) * w, y),
                None => (x, y),
            })
            .collect();
        let actual = points(outline);
        assert_eq!(actual.len(), expected.len(), "code {code}");
        for ((x, y), (ex, ey)) in actual.iter().zip(&expected) {
            assert_eq!(
                (x.to_bits(), y.to_bits()),
                (ex.to_bits(), ey.to_bits()),
                "code {code}: ({x}, {y}) is not ({ex}, {ey})"
            );
        }
        if let Some((_, w)) = fit {
            // `A`'s box and `C`'s lens end at their advance: fitted, the end
            // is the width the pen moves by, exactly.
            if *code != 66 {
                let right = actual.iter().map(|(x, _)| *x).fold(f64::MIN, f64::max);
                assert_eq!(right.to_bits(), w.to_bits(), "code {code}'s advance");
            }
        }
    }

    let fitted_twin =
        Document::open(fit_page(20.0, Some(&truetype(&fitted_face())))).expect("it opens");
    let face_twin = Document::open(fit_page(20.0, Some(&face))).expect("it opens");
    let off = opened(bytes.clone(), face.clone(), false);
    assert!(!off.metric_matching());
    let defaults = RenderOptions::default();
    let on_render = render(&on, &defaults);
    assert!(on_render.warnings.is_empty(), "{:?}", on_render.warnings);
    assert_eq!(
        on_render.data,
        render(&fitted_twin, &defaults).data,
        "the fitted glyphs are drawn"
    );
    assert_eq!(
        render(&off, &defaults).data,
        render(&face_twin, &defaults).data,
        "with the switch off a substitute is drawn as its face draws it"
    );
    assert_ne!(on_render.data, render(&off, &defaults).data);
    let svg = |document: &Document| {
        document
            .page(0)
            .expect("a page")
            .to_svg(&SvgOptions::default())
            .markup
    };
    assert_eq!(
        svg(&on),
        svg(&fitted_twin),
        "the SVG draws the fitted glyphs"
    );
    assert_eq!(
        svg(&off),
        svg(&face_twin),
        "and with the switch off, the face's"
    );
    // A document opened without a word about the switch draws as it is off.
    let unasked = Document::open(bytes)
        .expect("it opens")
        .with_fonts(std::sync::Arc::new(tinker_pdf::SimpleFontProvider::new(
            face,
        )));
    assert!(!unasked.metric_matching());
    assert_eq!(
        render(&unasked, &defaults).data,
        render(&off, &defaults).data
    );
}

/// An embedded program is drawn as written, whatever its widths say: the
/// switch moves nothing on a page whose font embeds its face.
#[test]
fn an_embedded_program_is_not_fitted() {
    let face = truetype(&unfitted_face());
    let bytes = fit_page(20.0, Some(&face));
    let off = Document::open(bytes.clone()).expect("it opens");
    let on = off.clone().with_metric_matching(true);
    assert!(on.metric_matching());
    let defaults = RenderOptions::default();
    assert_eq!(render(&on, &defaults).data, render(&off, &defaults).data);
    let segments = |document: &Document| -> Vec<(u32, Vec<Segment>)> {
        outlines(document)
            .into_iter()
            .map(|(code, outline)| (code, outline.segments))
            .collect()
    };
    assert_eq!(segments(&on), segments(&off));
}

/// A glyph the switch changes is drawn from its transformed em outline,
/// unhinted, whatever `RenderOptions::hinting` asks: under the autohinter
/// the fitted page draws as it does unhinted, where the same substitute with
/// the switch off is autohinted.
#[test]
fn a_fitted_glyph_is_drawn_unhinted() {
    let face = truetype(&unfitted_face());
    let content = "BT /F0 17 Tf 10.3 20.6 Td (ABC) Tj ET";
    let bytes = page(
        &Font {
            base_font: "Fitted",
            first_char: 65,
            widths: &WIDTHS,
            descriptor: Descriptor::default(),
            program: None,
        },
        content,
        (100.0, 60.0),
    );
    let auto = RenderOptions {
        hinting: Hinting::FontOrAuto,
        ..RenderOptions::default()
    };
    let unhinted = RenderOptions::default();
    let on = opened(bytes.clone(), face.clone(), true);
    assert_eq!(
        render(&on, &auto).data,
        render(&on, &unhinted).data,
        "a fitted glyph is not hinted"
    );
    let off = opened(bytes, face, false);
    assert_ne!(
        render(&off, &auto).data,
        render(&off, &unhinted).data,
        "the substitute is autohinted with the switch off"
    );
}

/// The fit is per glyph in glyph space and carries no tile origin (ruling
/// 5): the fitted page drawn a tile at a time, at three scales, is the page
/// drawn whole, byte for byte.
#[test]
fn a_fitted_page_tiles_as_it_draws_whole() {
    let face = truetype(&unfitted_face());
    let on = opened(fit_page(20.3, None), face, true);
    let page = on.page(0).expect("a page");
    for scale in [1.0, 1.5, 3.0] {
        let whole = page.render(&RenderOptions {
            scale,
            ..RenderOptions::default()
        });
        let pixel = whole.components();
        for (tile_w, tile_h) in [(37u32, 23u32), (23, 37)] {
            let mut y = 0;
            while y < whole.height {
                let mut x = 0;
                while x < whole.width {
                    let width = tile_w.min(whole.width - x);
                    let height = tile_h.min(whole.height - y);
                    let tile = page.render(&RenderOptions {
                        scale,
                        region: Some(PixelRegion::new(x, y, width, height)),
                        ..RenderOptions::default()
                    });
                    for row in 0..height {
                        let from = (y + row) as usize * whole.stride + x as usize * pixel;
                        let want = &whole.data[from..from + width as usize * pixel];
                        let at = row as usize * tile.stride;
                        let got = &tile.data[at..at + width as usize * pixel];
                        assert_eq!(got, want, "scale {scale}: tile at ({x}, {y}), row {row}");
                    }
                    x += tile_w;
                }
                y += tile_h;
            }
        }
    }
}

// ---- the italic angle and the heights (FT-14.3) ---------------------------

/// The style a shape test's face states: an `OS/2` of `version`, its
/// x-height 500 and cap height 700 where the version carries them, a regular
/// weight, and `selection`; `post`'s italic angle `angle` and `head`'s
/// `macStyle` `mac_style`.
fn styled(version: u16, selection: u16, angle: f64, mac_style: u16) -> Face {
    Face {
        os2: Some(Os2 {
            version,
            weight_class: 400,
            selection,
            x_height: 500,
            cap_height: 700,
        }),
        italic_angle: angle,
        mac_style,
        ..shape_face()
    }
}

/// A face of an `x` 500 units high, an `H` 700 high, a `1` 700 high and a
/// comma below the baseline, each advancing by 600, stating no style.
fn shape_face() -> Face {
    Face::of(vec![
        Glyph {
            ch: 'x',
            advance: 600,
            contours: vec![rect(50, 0, 550, 500)],
        },
        Glyph {
            ch: 'H',
            advance: 600,
            contours: vec![
                rect(60, 0, 140, 700),
                rect(460, 0, 540, 700),
                rect(140, 320, 460, 380),
            ],
        },
        Glyph {
            ch: '1',
            advance: 600,
            contours: vec![rect(260, 0, 340, 700)],
        },
        Glyph {
            ch: ',',
            advance: 600,
            contours: vec![vec![(250, -150, true), (350, 80, false), (330, -150, true)]],
        },
    ])
}

/// The glyph [`shape_face`] draws for `code`.
fn shape_glyph(code: u32) -> u16 {
    match char::from_u32(code) {
        Some('x') => 1,
        Some('H') => 2,
        Some('1') => 3,
        _ => 4,
    }
}

/// A page drawing `xH1,` at 20 points from `(10, 20)` in an unembedded
/// font whose widths are [`shape_face`]'s advances and whose descriptor is
/// `descriptor`.
fn shape_page(descriptor: Descriptor) -> Vec<u8> {
    // `,` is 44, `1` 49, `H` 72 and `x` 120: a width of 600 from 44 to 120.
    let widths = [600.0; 77];
    page(
        &Font {
            base_font: "Shaped",
            first_char: 44,
            widths: &widths,
            descriptor,
            program: None,
        },
        "BT /F0 20 Tf 10 20 Td (xH1,) Tj ET",
        (120.0, 60.0),
    )
}

/// Holds every glyph `document` draws through `face` to the face's own
/// outline under `expected`, which maps a code's point to where it lands,
/// to the bit.
fn holds(document: &Document, face: &[u8], expected: impl Fn(u32, f64, f64) -> (f64, f64)) {
    let drawn = outlines(document);
    assert_eq!(drawn.len(), 4, "every code drawn has an outline");
    for (code, outline) in &drawn {
        let want: Vec<(f64, f64)> = points(&em_outline(face, shape_glyph(*code)))
            .into_iter()
            .map(|(x, y)| expected(*code, x, y))
            .collect();
        let got = points(outline);
        assert_eq!(got.len(), want.len(), "code {code}");
        for ((x, y), (wx, wy)) in got.iter().zip(&want) {
            assert_eq!(
                (x.to_bits(), y.to_bits()),
                (wx.to_bits(), wy.to_bits()),
                "code {code}: ({x}, {y}) is not ({wx}, {wy})"
            );
        }
    }
}

/// **An upright face takes the descriptor's italic angle** (FT-14.3): a face
/// stating no slant, drawn for a font whose `/ItalicAngle` is −12, is sheared
/// about the baseline by `tan(12°)` — `tinker_pdf_math`'s tangent of its
/// `to_radians`, computed here — every point at `x + y × t`, `y` unmoved. A
/// face already italic by any of its four statements — `post`'s angle,
/// `fsSelection`'s `ITALIC` or `OBLIQUE`, `macStyle`'s italic — is not
/// sheared again, nor is any face for an angle of zero or one past 45
/// degrees; and with the switch off nothing is sheared.
#[test]
fn an_upright_face_takes_the_descriptors_italic_angle() {
    let leaning = Descriptor {
        italic_angle: -12.0,
        ..Descriptor::default()
    };
    let t = tinker_pdf_math::tan(tinker_pdf_math::to_radians(12.0));
    let upright = truetype(&styled(4, 1 << 6, 0.0, 0));
    let on = opened(shape_page(leaning), upright.clone(), true);
    holds(&on, &upright, |_, x, y| (x + y * t, y));
    let off = opened(shape_page(leaning), upright.clone(), false);
    holds(&off, &upright, |_, x, y| (x, y));
    assert_ne!(
        render(&on, &RenderOptions::default()).data,
        render(&off, &RenderOptions::default()).data,
        "the shear draws"
    );

    for (italic, why) in [
        (styled(4, 1 << 6, -12.0, 0), "post's angle"),
        (styled(4, 1, 0.0, 0), "fsSelection's ITALIC"),
        (styled(4, 1 << 9, 0.0, 0), "fsSelection's OBLIQUE"),
        (styled(4, 1 << 6, 0.0, 1 << 1), "macStyle's italic"),
    ] {
        let face = truetype(&italic);
        let document = opened(shape_page(leaning), face.clone(), true);
        holds(&document, &face, |_, x, y| (x, y));
        assert!(!why.is_empty());
    }
    for angle in [0.0, -45.5, 60.0] {
        let document = opened(
            shape_page(Descriptor {
                italic_angle: angle,
                ..Descriptor::default()
            }),
            upright.clone(),
            true,
        );
        holds(&document, &upright, |_, x, y| (x, y));
    }
}

/// **x-height and cap height meet the descriptor** (FT-14.3): a lowercase
/// letter is scaled about the baseline by the descriptor's `/XHeight` over
/// the face's, a capital by `/CapHeight` over the face's, and a digit and a
/// comma not at all, each ratio computed here — from `OS/2`'s heights, and
/// from the tops of the face's own `x` and `H` where its `OS/2` is a version
/// before 2, which carries none. A ratio past a factor of two is the
/// descriptor's error and scales nothing, nor does an unstated height; and
/// with the switch off nothing is scaled.
#[test]
fn x_height_and_cap_height_meet_the_descriptor() {
    let stated = Descriptor {
        x_height: Some(450.0),
        cap_height: Some(728.0),
        ..Descriptor::default()
    };
    let scaled = |x_face: f64, cap_face: f64| {
        let x_scale = (450.0 / 1000.0) / x_face;
        let cap_scale = (728.0 / 1000.0) / cap_face;
        move |code: u32, x: f64, y: f64| match char::from_u32(code) {
            Some('x') => (x, y * x_scale),
            Some('H') => (x, y * cap_scale),
            _ => (x, y),
        }
    };
    // `OS/2` version 2 states both heights.
    let stating = truetype(&styled(2, 1 << 6, 0.0, 0));
    let on = opened(shape_page(stated), stating.clone(), true);
    holds(&on, &stating, scaled(500.0 / 1000.0, 700.0 / 1000.0));
    let off = opened(shape_page(stated), stating.clone(), false);
    holds(&off, &stating, |_, x, y| (x, y));
    // Version 1 states neither: the glyphs' own tops, as drawn.
    let silent = truetype(&styled(1, 1 << 6, 0.0, 0));
    let on = opened(shape_page(stated), silent.clone(), true);
    holds(
        &on,
        &silent,
        scaled(500.0 * (1.0 / 1000.0), 700.0 * (1.0 / 1000.0)),
    );
    // A face with no `OS/2` at all reads its tops too.
    let bare = truetype(&shape_face());
    let on = opened(shape_page(stated), bare.clone(), true);
    holds(
        &on,
        &bare,
        scaled(500.0 * (1.0 / 1000.0), 700.0 * (1.0 / 1000.0)),
    );

    for descriptor in [
        Descriptor {
            x_height: Some(1100.0),
            cap_height: Some(300.0),
            ..Descriptor::default()
        },
        Descriptor::default(),
    ] {
        let document = opened(shape_page(descriptor), stating.clone(), true);
        holds(&document, &stating, |_, x, y| (x, y));
    }
}

/// The fit, the heights and the shear compose in the design's order: a
/// glyph scaled vertically by `k`, fitted to `(x / a) × w` and sheared last
/// by `t` over the drawn height lands at `(x / a) × w + (y × k) × t`, `y × k`.
#[test]
fn the_fit_the_heights_and_the_shear_compose_in_the_designs_order() {
    let face = truetype(&styled(2, 1 << 6, 0.0, 0));
    // `x` and `H` stated at 660 against their 600-unit advance; the rest at
    // their advance.
    let mut widths = [600.0; 77];
    widths[usize::from(b'x' - 44)] = 660.0;
    widths[usize::from(b'H' - 44)] = 660.0;
    let bytes = page(
        &Font {
            base_font: "Shaped",
            first_char: 44,
            widths: &widths,
            descriptor: Descriptor {
                italic_angle: -10.0,
                x_height: Some(450.0),
                cap_height: Some(728.0),
                ..Descriptor::default()
            },
            program: None,
        },
        "BT /F0 20 Tf 10 20 Td (xH1,) Tj ET",
        (120.0, 60.0),
    );
    let t = tinker_pdf_math::tan(tinker_pdf_math::to_radians(10.0));
    let a = 600.0 * (1.0 / EM);
    let w = 660.0 / 1000.0;
    let document = opened(bytes, face.clone(), true);
    holds(&document, &face, |code, x, y| {
        let (k, fit) = match char::from_u32(code) {
            Some('x') => ((450.0 / 1000.0) / (500.0 / 1000.0), true),
            Some('H') => ((728.0 / 1000.0) / (700.0 / 1000.0), true),
            _ => (1.0, false),
        };
        let y = if k == 1.0 { y } else { y * k };
        let x = if fit { (x / a) * w } else { x };
        (x + y * t, y)
    });
}

// ---- weight (FT-14.4) -----------------------------------------------------

/// A regular face of `weight_class` whose `l` is a stem 80 units wide, from
/// 100 to 180, in a 280-unit advance, and whose `m` is a box filling its
/// 500-unit advance.
fn weight_face(weight_class: u16) -> Face {
    Face {
        os2: Some(Os2 {
            version: 4,
            weight_class,
            selection: 1 << 6,
            x_height: 500,
            cap_height: 700,
        }),
        ..Face::of(vec![
            Glyph {
                ch: 'l',
                advance: 280,
                contours: vec![rect(100, 0, 180, 720)],
            },
            Glyph {
                ch: 'm',
                advance: 500,
                contours: vec![rect(0, 0, 500, 500)],
            },
        ])
    }
}

/// A page drawing `lm` at 20 points from `(10, 20)`, in an unembedded font
/// named `base_font` whose descriptor is `descriptor`: `l` at its face's
/// advance, `m` at 600 against its 500.
fn weight_page(base_font: &str, descriptor: Descriptor) -> Vec<u8> {
    // `l` is 108 and `m` 109.
    page(
        &Font {
            base_font,
            first_char: 108,
            widths: &[280.0, 600.0],
            descriptor,
            program: None,
        },
        "BT /F0 20 Tf 10 20 Td (lm) Tj ET",
        (60.0, 50.0),
    )
}

/// The width of the stem `outline` draws: its points' horizontal extent, a
/// box's width.
fn extent(outline: &Outline) -> f64 {
    let xs: Vec<f64> = points(outline).into_iter().map(|(x, _)| x).collect();
    xs.iter().copied().fold(f64::MIN, f64::max) - xs.iter().copied().fold(f64::MAX, f64::min)
}

/// Every drawn glyph's origin on the first page of `document`: where the pen
/// stood.
fn origins(document: &Document) -> Vec<(f64, f64)> {
    let text = document.page(0).expect("a page").text();
    text.lines()
        .iter()
        .flat_map(|line| line.chars.iter().map(|c| c.origin))
        .collect()
}

/// **A regular face stands in for a bold font at its stem** (FT-14.4): a
/// face whose own `l` is 80 units wide, drawn for a font whose `/StemV` is
/// 100, is emboldened by 10 units a side — `(min(T, 2S) − S) / 2` — so the
/// drawn stem measured from its outline is the descriptor's `/StemV` within
/// 10⁻⁹ em, nothing moved vertically, while the pen moves by `/Widths` as it
/// did and a glyph the fit reaches is fitted after it is emboldened. A bold
/// name asks for weight 700, a stem in proportion to the weight class; a
/// heavy `/FontWeight` over a light face is held at twice the face's stem; a
/// face as heavy as asked emboldens nothing, and a `/StemV` past half an em
/// asks no stem of its own; and with the switch off nothing is emboldened.
#[test]
fn a_regular_face_stands_in_for_a_bold_font_at_its_stem() {
    let stem = |base_font: &str, descriptor: Descriptor, weight_class: u16| {
        let face = truetype(&weight_face(weight_class));
        let document = opened(weight_page(base_font, descriptor), face, true);
        let drawn = outlines(&document);
        assert_eq!(drawn.len(), 2);
        extent(&drawn[0].1)
    };
    let asked = Descriptor {
        stem_v: 100.0,
        ..Descriptor::default()
    };
    let drawn = stem("Weighted", asked, 400);
    assert!((drawn - 0.1).abs() < 1e-9, "the /StemV stem: {drawn}");
    let bold = stem("Weighted-Bold", Descriptor::default(), 400);
    let weighted = 0.08 * 700.0 / 400.0;
    assert!((bold - weighted).abs() < 1e-9, "a bold name's stem: {bold}");
    let heavy = Descriptor {
        font_weight: Some(900.0),
        ..Descriptor::default()
    };
    let held = stem("Weighted", heavy, 300);
    assert!((held - 0.16).abs() < 1e-9, "twice the face's stem: {held}");
    let as_heavy = Descriptor {
        font_weight: Some(400.0),
        ..Descriptor::default()
    };
    assert_eq!(
        stem("Weighted", as_heavy, 400),
        0.18 - 0.1,
        "as heavy as asked"
    );
    // A `/StemV` past half an em is no stem, and reads as bold all the same
    // (`FontRequest::bold`, a stem of 120 or more): the target is the bold
    // weight's, not twice the face's stem a stem of 600 would ask.
    let past = Descriptor {
        stem_v: 600.0,
        ..Descriptor::default()
    };
    let read = stem("Weighted", past, 400);
    assert!((read - weighted).abs() < 1e-9, "the weight's stem: {read}");

    let face = truetype(&weight_face(400));
    let on = opened(weight_page("Weighted", asked), face.clone(), true);
    let off = opened(weight_page("Weighted", asked), face.clone(), false);
    let h = (0.1 - (0.18 - 0.1)) / 2.0;
    let drawn = outlines(&on);
    // Nothing moves vertically, and the fitted `m` is its emboldened box
    // fitted: `(x / a) × w` of each emboldened point.
    let face_l = em_outline(&face, 1);
    for ((_, y), (_, fy)) in points(&drawn[0].1).iter().zip(points(&face_l)) {
        assert_eq!(*y, fy);
    }
    let a = 500.0 * (1.0 / EM);
    let w = 600.0 / 1000.0;
    let emboldened = em_outline(&face, 2).embolden(h);
    let want: Vec<(f64, f64)> = points(&emboldened)
        .into_iter()
        .map(|(x, y)| ((x / a) * w, y))
        .collect();
    assert_eq!(points(&drawn[1].1), want, "emboldened, then fitted");
    assert_eq!(
        origins(&on),
        origins(&off),
        "the pen moves by /Widths, as it did"
    );
    let unchanged = outlines(&off);
    assert_eq!(extent(&unchanged[0].1), 0.18 - 0.1, "the switch off");
}

/// **`determinism.rs`'s `metric_matched` page takes every transform**
/// (FT-14.6): each glyph of `matching_support::matched_page`, drawn through
/// `matched_face` with the switch on, is the face's emboldened by the stem
/// its `/StemV` asks — 120 reads as bold, so the target is weight 700's stem,
/// 0.14 em over the face's 0.08 — scaled to the descriptor's x-height or cap
/// height, fitted to its `/Widths` entry and sheared by the tangent of its
/// 12 degrees, each within a rounding of the design's arithmetic.
#[test]
fn the_determinism_page_is_emboldened_scaled_fitted_and_sheared() {
    let face = truetype(&matching_support::matched_face());
    let document = opened(matching_support::matched_page(), face.clone(), true);
    let drawn = outlines(&document);
    let t = tinker_pdf_math::tan(tinker_pdf_math::to_radians(12.0));
    let h = (0.14 - 0.08) / 2.0;
    for (code, glyph, advance, width, k) in [
        (u32::from(b'l'), 1, 0.3, 0.33, 0.52 / 0.5),
        (u32::from(b'H'), 2, 0.6, 0.64, 0.73 / 0.7),
        (u32::from(b'o'), 3, 0.56, 0.59, 0.52 / 0.5),
    ] {
        let (_, outline) = drawn
            .iter()
            .find(|(drawn, _)| *drawn == code)
            .unwrap_or_else(|| panic!("code {code} is drawn"));
        let want: Vec<(f64, f64)> = points(&em_outline(&face, glyph).embolden(h))
            .into_iter()
            .map(|(x, y)| ((x / advance) * width + y * k * t, y * k))
            .collect();
        let got = points(outline);
        assert_eq!(got.len(), want.len(), "code {code}");
        for ((x, y), (wx, wy)) in got.iter().zip(&want) {
            assert!(
                (x - wx).abs() < 1e-12 && (y - wy).abs() < 1e-12,
                "code {code}: ({x}, {y}) against ({wx}, {wy})"
            );
        }
    }
}

/// Half a font unit of a face of 1 000 units an em, in em: how far an
/// embedded `glyf` point, rounded to its unit, may stand from the point the
/// document drew.
const HALF_UNIT: f64 = 0.5 / 1000.0 + 1e-12;

/// `outline`'s contours, each its points from its move, a closing point that
/// is the move's again left off: how two drawings of one shape are compared
/// point by point.
fn contours(outline: &Outline) -> Vec<Vec<(f64, f64)>> {
    let mut out: Vec<Vec<(f64, f64)>> = Vec::new();
    for segment in &outline.segments {
        match *segment {
            Segment::MoveTo { x, y } => out.push(vec![(x, y)]),
            Segment::LineTo { x, y } => out.last_mut().expect("a contour").push((x, y)),
            Segment::QuadTo { cx, cy, x, y } => {
                let contour = out.last_mut().expect("a contour");
                contour.extend([(cx, cy), (x, y)]);
            }
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                let contour = out.last_mut().expect("a contour");
                contour.extend([(c1x, c1y), (c2x, c2y), (x, y)]);
            }
            Segment::Close => {}
        }
    }
    for contour in &mut out {
        let (first, last) = (contour[0], contour[contour.len() - 1]);
        if contour.len() > 1
            && (first.0 - last.0).abs() <= HALF_UNIT
            && (first.1 - last.1).abs() <= HALF_UNIT
        {
            contour.pop();
        }
    }
    out
}

/// A page of `Hlo` in an unembedded Type 1 font, `/Boxy-Italic`, whose
/// widths are wider than [`boxy_face`]'s advances and whose descriptor
/// slopes 12 degrees and asks a stem of 200: every glyph fitted, sheared and
/// emboldened.
fn boxy_page() -> Vec<u8> {
    let widths: Vec<&str> = (b'H'..=b'o')
        .map(|code| match code {
            b'H' => "610",
            b'l' => "280",
            b'o' => "540",
            _ => "0",
        })
        .collect();
    embed_support::font_page(
        &format!(
            "/Type /Font /Subtype /Type1 /BaseFont /Boxy-Italic /FirstChar 72 /LastChar 111 \
             /Widths [{}] /Encoding /WinAnsiEncoding /FontDescriptor 5 0 R",
            widths.join(" ")
        ),
        "/Type /FontDescriptor /FontName /Boxy-Italic /Flags 96 /FontBBox [0 -200 1000 800] \
         /ItalicAngle -12 /Ascent 800 /Descent -200 /CapHeight 700 /StemV 200",
        &[],
        "BT /F0 24 Tf 12 30 Td (Hlo) Tj ET",
    )
}

/// The bare CFF [`boxy_page`] is drawn through: `H`, `l` and `o`, glyphs 1
/// to 3, each a box of its own size, each advancing half an em.
fn boxy_face() -> Vec<u8> {
    embed_support::Face::covering("Boxy", "Hlo", 500).cff()
}

/// **An embedding of a fitted face draws as the document drew**
/// (`docs/design/metric-substitution.md`, "An embedding of a fitted face"):
/// `determinism.rs`'s `metric_matched` page, drawn through a TrueType face,
/// and a page drawn through a bare CFF, every glyph of each transformed,
/// saved with the face embedded and `SaveOptions::metric_matching`, draw on
/// reopening with no provider, the switch off and on, each glyph within half
/// a font unit a point of the outline the document drew; the embedded
/// program advances each glyph by the width the document states.
#[test]
fn an_embedding_of_a_fitted_face_draws_as_the_document_drew() {
    let cases = [
        (
            "a TrueType face",
            matching_support::matched_page(),
            truetype(&matching_support::matched_face()),
            [(1, 330.0), (2, 640.0), (3, 590.0)],
        ),
        (
            "a bare CFF",
            boxy_page(),
            boxy_face(),
            [(1, 610.0), (2, 280.0), (3, 540.0)],
        ),
    ];
    for (label, source, face, advances) in cases {
        let provider: Arc<dyn FontProvider> =
            Arc::new(SimpleFontProvider::new(face.clone()).substituting_symbolic());
        let opened = |on: bool| {
            Document::open(source.clone())
                .expect("it opens")
                .with_fonts(Arc::clone(&provider))
                .with_metric_matching(on)
        };
        let document = opened(true);
        let drawn = outlines(&document);
        let plain = outlines(&opened(false));
        assert!(!drawn.is_empty(), "{label}: the page draws");
        for ((code, matched), (_, as_the_face)) in drawn.iter().zip(&plain) {
            assert_ne!(
                matched.segments, as_the_face.segments,
                "{label}: code {code} is transformed"
            );
        }

        let mut editor = document.editor();
        let saved = save(
            &mut editor,
            &SaveOptions {
                embed: FontEmbedding::Embed(Arc::clone(&provider)),
                metric_matching: true,
                ..SaveOptions::default()
            },
        );
        let report = saved.embedded.clone().expect("the pass was asked for");
        assert_eq!(report.left, [], "{label}: nothing is left");
        assert_eq!(report.embedded.len(), 1, "{label}: {report:?}");
        let rewritten = written_support::rewritten(label, &source, &saved.bytes);

        for on in [false, true] {
            let again = outlines(
                &Document::open(saved.bytes.clone())
                    .expect("the rewrite opens")
                    .with_metric_matching(on),
            );
            assert_eq!(again.len(), drawn.len(), "{label}, the switch {on}");
            for ((code, was), (code_again, now)) in drawn.iter().zip(&again) {
                assert_eq!(code, code_again);
                let (was, now) = (contours(was), contours(now));
                assert_eq!(was.len(), now.len(), "{label}: code {code}'s contours");
                for (was, now) in was.iter().zip(&now) {
                    assert_eq!(was.len(), now.len(), "{label}: code {code}'s points");
                    for ((x, y), (nx, ny)) in was.iter().zip(now) {
                        assert!(
                            (x - nx).abs() <= HALF_UNIT && (y - ny).abs() <= HALF_UNIT,
                            "{label}, the switch {on}: code {code} drew ({x}, {y}) and draws \
                             ({nx}, {ny})"
                        );
                    }
                }
            }
        }

        let program = rewritten
            .fonts()
            .into_iter()
            .find(|font| font.is_embedded())
            .and_then(|font| font.program_bytes())
            .expect("the font embeds a program");
        for (glyph, width) in advances {
            let advance = match Sfnt::parse(&program) {
                Some(sfnt) => sfnt.advance(glyph).map(f64::from),
                None => tinker_pdf_font::Cff::parse(&program).and_then(|cff| cff.advance(glyph)),
            };
            assert_eq!(advance, Some(width), "{label}: glyph {glyph}'s advance");
        }
    }
}

// ---- the price (FT-14.5a) ---------------------------------------------------

/// A pinned page the switch is priced over (`docs/design/metric-substitution.md`,
/// *The price*): the suite that pins it and the pin's name there, whether the
/// list says the switch, on, moves it, and what the pin compares of the pages
/// it draws through a substituted face, drawn with the switch off or on.
///
/// A pin that holds two renders to each other — a substitute to the face
/// embedded, a page to its rewrite — draws the other side from a program the
/// document embeds, which the switch never transforms; so the pin moves
/// exactly where its substituted side does, and that side is what is drawn
/// here.
struct Priced {
    /// The suite and the pin.
    pin: &'static str,
    /// Whether the list says the switch moves it.
    moves: bool,
    /// What the pin compares, with the switch as given.
    drawn: fn(bool) -> Vec<Vec<u8>>,
}

/// The list, in the design's order: every pinned page the default and
/// `bundled-fonts` builds draw through a substituted face.
#[cfg(feature = "full")]
const PRICED: &[Priced] = &[
    Priced {
        pin: "determinism.rs `epub`",
        moves: true,
        drawn: epub_book,
    },
    #[cfg(feature = "cmap-predefined")]
    Priced {
        pin: "determinism.rs `substituted_cjk`",
        moves: false,
        drawn: substituted_cjk,
    },
    Priced {
        pin: "determinism.rs `substituted_symbols`",
        moves: false,
        drawn: substituted_symbols,
    },
    Priced {
        pin: "hinting.rs `a_substituted_face_is_fitted_as_the_same_face_embedded_is`",
        moves: true,
        drawn: hinted_sans,
    },
    Priced {
        pin: "surface_goldens.rs `visible-signature`",
        moves: true,
        drawn: visible_signature,
    },
    Priced {
        pin: "surface_goldens.rs `html-page`",
        moves: true,
        drawn: html_page,
    },
    Priced {
        pin: "surface_goldens.rs `markdown-page`",
        moves: true,
        drawn: markdown_page,
    },
    Priced {
        pin: "surface_goldens.rs `fb2-page`",
        moves: true,
        drawn: fb2_page,
    },
    Priced {
        pin: "surface_goldens.rs `svg-page`",
        moves: true,
        drawn: svg_page,
    },
    Priced {
        pin: "embed_missing.rs `a_rewritten_document_draws_as_its_provider_face_drew_it`",
        moves: true,
        drawn: rewritten_truetype,
    },
    Priced {
        pin: "embed_missing.rs `a_cff_answer_is_embedded_as_type1c`",
        moves: false,
        drawn: rewritten_cff,
    },
    Priced {
        pin: "embed_missing.rs `each_width_mismatch_is_a_typed_warning`",
        moves: true,
        drawn: mismatched_truetype,
    },
    Priced {
        pin: "embed_missing.rs `a_cff_faces_widths_are_set_too`",
        moves: false,
        drawn: mismatched_cff,
    },
    Priced {
        pin: "embed_missing.rs `a_symbol_page_draws_as_its_provider_face_drew_it`",
        moves: true,
        drawn: rewritten_symbols,
    },
    Priced {
        pin: "embed_missing.rs `a_cff_face_drawn_by_name_is_written_with_its_names`",
        moves: false,
        drawn: rewritten_greek,
    },
    Priced {
        pin: "embed_missing.rs `a_composite_font_with_a_face_of_its_collection_draws_as_before`",
        moves: false,
        drawn: rewritten_cid,
    },
];

/// The fingerprint `determinism.rs` commits for its fixture `name`, read out
/// of its `FINGERPRINTS` table, so that the page drawn here, the switch off,
/// is held to be the page that file pins.
fn committed_fingerprint(name: &str) -> &'static str {
    const DETERMINISM: &str = include_str!("determinism.rs");
    let table = DETERMINISM
        .split_once("const FINGERPRINTS: &[(&str, &str)] = &[")
        .and_then(|(_, rest)| rest.split_once("\n];"))
        .map(|(table, _)| table)
        .expect("determinism.rs's FINGERPRINTS");
    table
        .split_once(&format!("\"{name}\","))
        .and_then(|(_, row)| row.split('"').nth(1))
        .expect("the fixture's row")
}

/// `bitmap` hashed as `determinism.rs` hashes a fixture's page: its width and
/// height, big-endian, then its samples.
fn fixture_hash(bitmap: &Bitmap) -> String {
    let mut input = Vec::with_capacity(bitmap.data.len() + 8);
    input.extend_from_slice(&bitmap.width.to_be_bytes());
    input.extend_from_slice(&bitmap.height.to_be_bytes());
    input.extend_from_slice(&bitmap.data);
    tinker_pdf_crypto::sha2::sha256(&input)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What `determinism.rs` pins of page `at` of `document` — its render, its
/// SVG and its command stream — with the switch `on`; off, its render held to
/// the fingerprint the fixture `name` commits.
fn fixture(name: &str, document: Document, at: u32, on: bool) -> Vec<Vec<u8>> {
    let document = document.with_metric_matching(on);
    let page = document.page(at).expect("the pinned page");
    let bitmap = page.render(&RenderOptions::default());
    if !on {
        assert_eq!(
            fixture_hash(&bitmap),
            committed_fingerprint(name),
            "{name}: the page drawn here is the page determinism.rs pins"
        );
    }
    vec![
        bitmap.data,
        page.to_svg(&SvgOptions::default()).markup.into_bytes(),
        page.command_stream(),
    ]
}

/// `determinism.rs`'s `epub`: page 4 of the committed book at 432 by 648
/// points, drawn by `book_face`, `curvy_font` as the host's provider.
fn epub_book(on: bool) -> Vec<Vec<u8>> {
    let book = include_bytes!("epub/pandoc-book-cover.epub").to_vec();
    let options = OpenOptions::at_page(432.0, 648.0)
        .with_fonts(Arc::new(SimpleFontProvider::new(curvy_font())));
    let document = Document::open_with(book, &options).expect("the book opens");
    fixture("epub", document, 3, on)
}

/// `determinism.rs`'s `substituted_cjk`: `render_support`'s page of composite
/// fonts that embed nothing, drawn by `fallback_face` with its `cmap` and its
/// `vert`.
#[cfg(feature = "cmap-predefined")]
fn substituted_cjk(on: bool) -> Vec<Vec<u8>> {
    let face = SimpleFontProvider::new(fallback_face(true, true)).substituting_symbolic();
    let options = OpenOptions::default().with_fonts(Arc::new(face));
    let document = Document::open_with(substituted_cjk_page(), &options).expect("it opens");
    fixture("substituted_cjk", document, 0, on)
}

/// `determinism.rs`'s `substituted_symbols`: `render_support`'s page of
/// unembedded Symbol and ZapfDingbats fonts, drawn by `symbol_face`'s names.
fn substituted_symbols(on: bool) -> Vec<Vec<u8>> {
    let face = SimpleFontProvider::new(symbol_face(true, &[])).substituting_symbolic();
    let options = OpenOptions::default().with_fonts(Arc::new(face));
    let document = Document::open_with(symbols_page(), &options).expect("it opens");
    fixture("substituted_symbols", document, 0, on)
}

/// Liberation Sans Regular, the face `hinting.rs` fits as a substitute.
const SANS: &[u8] =
    include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf");

/// `hinting.rs`'s substitute pin, over the cells it draws: `a`, `e`, `g`, `H`,
/// `o` and `s` of Liberation Sans at 9, 10 and 11 points, each origin at a
/// fraction of a point, the font's `/Widths` the face's own advances, drawn
/// hinted by the face's instructions in grey and in monochrome at 1x as a
/// substitute for Arial; off, the bytes the same face embedded draws, which
/// is what that pin holds.
fn hinted_sans(on: bool) -> Vec<Vec<u8>> {
    let sfnt = Sfnt::parse(SANS).expect("Liberation Sans parses");
    let units = f64::from(sfnt.units_per_em);
    let widths: Vec<f64> = (32u8..=126)
        .map(|code| {
            sfnt.glyph_for_char(char::from(code))
                .and_then(|glyph| sfnt.advance(glyph))
                .map_or(0.0, |advance| f64::from(advance) * 1000.0 / units)
        })
        .collect();
    let fractions = [0.1, 0.2, 0.25, 0.4, 0.6, 0.75, 0.8, 0.9];
    let mut content = String::new();
    for (r, size) in [9.0, 10.0, 11.0].into_iter().enumerate() {
        for (c, ch) in ['a', 'e', 'g', 'H', 'o', 's'].into_iter().enumerate() {
            let x = 6.0 + 40.0 * c as f64 + fractions[(r + c) % fractions.len()];
            let y = 400.0 - 34.0 - 40.0 * r as f64 + fractions[(r * 3 + c * 5) % fractions.len()];
            content.push_str(&format!(
                "BT /F0 {size} Tf 1 0 0 1 {x} {y} Tm ({ch}) Tj ET\n"
            ));
        }
    }
    let font = |base_font, program| Font {
        base_font,
        first_char: 32,
        widths: &widths,
        descriptor: Descriptor {
            flags: 32,
            cap_height: Some(729.0),
            stem_v: 80.0,
            ..Descriptor::default()
        },
        program,
    };
    let renders = |document: &Document| -> Vec<Vec<u8>> {
        let page = document.page(0).expect("a page");
        let grey = RenderOptions {
            format: PixelFormat::Gray8,
            hinting: Hinting::Font,
            ..RenderOptions::default()
        };
        let monochrome = RenderOptions {
            antialias: false,
            ..grey.clone()
        };
        [grey, monochrome]
            .iter()
            .map(|options| page.render(options).data)
            .collect()
    };
    let substituted = opened(
        page(&font("Arial", None), &content, (250.0, 400.0)),
        SANS.to_vec(),
        on,
    );
    let drawn = renders(&substituted);
    if !on {
        let embedded = Document::open(page(
            &font("LiberationSans", Some(SANS)),
            &content,
            (250.0, 400.0),
        ))
        .expect("it opens");
        assert_eq!(
            drawn,
            renders(&embedded),
            "off, the substitute is fitted as the face embedded is"
        );
    }
    drawn
}

/// A surface golden's page with the switch as given: what
/// `surface_goldens.rs` holds to its reviewed raster.
fn surface(document: Document, on: bool) -> Vec<Vec<u8>> {
    let document = document.with_metric_matching(on);
    let page = document.page(0).expect("the page");
    vec![page.render(&RenderOptions::default()).data]
}

#[cfg(feature = "full")]
fn visible_signature(on: bool) -> Vec<Vec<u8>> {
    surface(surface_support::visible_signature(), on)
}

#[cfg(feature = "full")]
fn html_page(on: bool) -> Vec<Vec<u8>> {
    surface(surface_support::html_page(), on)
}

#[cfg(feature = "full")]
fn markdown_page(on: bool) -> Vec<Vec<u8>> {
    surface(surface_support::markdown_page(), on)
}

#[cfg(feature = "full")]
fn fb2_page(on: bool) -> Vec<Vec<u8>> {
    surface(surface_support::fb2_page(), on)
}

fn svg_page(on: bool) -> Vec<Vec<u8>> {
    surface(surface_support::svg_page(), on)
}

/// What `embed_missing.rs` holds of the pages it draws with `program` as the
/// host's provider: that the rewrite with the faces embedded, opened with no
/// provider, draws each page as the provider face drew it. With the switch
/// as given at the open and at the save (`SaveOptions::metric_matching`), as
/// a host drawing metric-matched saves; a byte a page, whether it holds, and
/// off held to hold.
fn before_the_rewrite(program: &[u8], pages: &[Vec<u8>], on: bool) -> Vec<Vec<u8>> {
    let face = embed_support::provider(program.to_vec());
    pages
        .iter()
        .map(|source| {
            let document = Document::open(source.clone())
                .expect("it opens")
                .with_fonts(Arc::clone(&face))
                .with_metric_matching(on);
            let before = document
                .page(0)
                .expect("a page")
                .render(&RenderOptions::default());
            let mut editor = document.editor();
            let saved = save(
                &mut editor,
                &SaveOptions {
                    embed: FontEmbedding::Embed(Arc::clone(&face)),
                    metric_matching: on,
                    ..SaveOptions::default()
                },
            );
            let after = written_support::rewritten("the price", source, &saved.bytes)
                .with_metric_matching(on)
                .page(0)
                .expect("a page")
                .render(&RenderOptions::default());
            let holds = (before.width, before.height, &before.data)
                == (after.width, after.height, &after.data);
            if !on {
                assert!(holds, "off, the rewrite draws as the provider face drew it");
            }
            vec![u8::from(holds)]
        })
        .collect()
}

/// `embed_missing.rs`'s standard-14 page and unembedded TrueType page of
/// "Hello World".
fn hello_pages() -> Vec<Vec<u8>> {
    vec![
        embed_support::standard_page("Hello World"),
        embed_support::truetype_page(&embed_support::sans(), "Hello World"),
    ]
}

fn rewritten_truetype(on: bool) -> Vec<Vec<u8>> {
    before_the_rewrite(&embed_support::sans().truetype(), &hello_pages(), on)
}

fn rewritten_cff(on: bool) -> Vec<Vec<u8>> {
    let face = embed_support::sans();
    let mut drawn = before_the_rewrite(&face.cff(), &hello_pages(), on);
    drawn.extend(before_the_rewrite(&face.opentype_cff(), &hello_pages(), on));
    drawn
}

/// `embed_missing.rs`'s face whose `A` and `B` are not as wide as the
/// page's `/Widths` say.
fn mismatched() -> embed_support::Face {
    embed_support::sans()
        .with_advance('A', 650)
        .with_advance('B', 540)
}

/// The page those faces draw: "ABBA CAB" in an unembedded TrueType font
/// with the metric face's widths.
fn mismatched_page() -> Vec<Vec<u8>> {
    vec![embed_support::truetype_page(
        &embed_support::sans(),
        "ABBA CAB",
    )]
}

fn mismatched_truetype(on: bool) -> Vec<Vec<u8>> {
    before_the_rewrite(&mismatched().truetype(), &mismatched_page(), on)
}

fn mismatched_cff(on: bool) -> Vec<Vec<u8>> {
    before_the_rewrite(&mismatched().cff(), &mismatched_page(), on)
}

fn rewritten_symbols(on: bool) -> Vec<Vec<u8>> {
    let pages = [
        embed_support::symbol_page("abba"),
        embed_support::dingbats_page("!\"!"),
    ];
    before_the_rewrite(&embed_support::symbols_face().truetype(), &pages, on)
}

fn rewritten_greek(on: bool) -> Vec<Vec<u8>> {
    let pages = [embed_support::symbol_page("abba")];
    before_the_rewrite(&embed_support::greek_face().cff(), &pages, on)
}

fn rewritten_cid(on: bool) -> Vec<Vec<u8>> {
    let pages = [embed_support::cid_page("Japan1", &[34, 35, 36, 35])];
    let face = embed_support::mincho();
    let japan1 = embed_support::JAPAN1_ABC;
    let mut drawn = before_the_rewrite(&face.cid_cff("Adobe", "Japan1", 6, &japan1), &pages, on);
    drawn.extend(before_the_rewrite(
        &face.opentype_cid_cff("Adobe", "Japan1", 6, &japan1),
        &pages,
        on,
    ));
    drawn
}

/// **The price** (FT-14.5a): every pinned page the list in
/// `docs/design/metric-substitution.md` names, drawn with the switch off and
/// on, moves exactly where the list says — a page it lists as holding that
/// moves, or one it lists as moving that holds, fails this — and each page of
/// `determinism.rs` drawn here off is the page that file's fingerprint pins.
///
/// Ignored: it prices a default the switch does not have (ruling 23 keeps
/// it opt-in), so no pin it lists moves in any build, and it is run when the
/// list is drawn up again.
#[cfg(feature = "full")]
#[test]
#[ignore = "prices the metric-matching switch: every listed pin drawn on and off"]
fn the_listed_pins_are_the_ones_that_move() {
    let mut wrong = Vec::new();
    let mut moved = 0usize;
    for priced in PRICED {
        let moves = (priced.drawn)(false) != (priced.drawn)(true);
        moved += usize::from(moves);
        if moves != priced.moves {
            wrong.push(format!(
                "{}: listed as {}, and it {}",
                priced.pin,
                if priced.moves { "moving" } else { "holding" },
                if moves { "moves" } else { "holds" }
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "the list is not what the switch moves:\n{}",
        wrong.join("\n")
    );
    println!(
        "metric-substitution: RAN {} pinned pages off and on, {moved} moved as listed",
        PRICED.len()
    );
}
