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

mod matching_support;

use tinker_pdf::{
    CommandKind, CommandStream, Document, Hinting, PixelRegion, RenderOptions, SvgOptions,
};
use tinker_pdf_font::{glyf, Outline, Segment, Sfnt};

use matching_support::{opened, page, rect, truetype, Descriptor, Face, Font, Glyph};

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
