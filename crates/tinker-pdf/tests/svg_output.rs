//! **A page written as SVG, read back through this repository's own SVG
//! reader.**
//!
//! `Page::to_svg` is held to `tinker-pdf-svg` — the reader the EPUB path draws
//! a book's pictures with — rather than to any outside program (ruling 13):
//! what the writer says, the reader must hear, for everything the two have in
//! common. And the thing heard is compared with **what the page states**,
//! worked out here from the content stream's own numbers — a rectangle's
//! corners, a glyph's control points from the font program, an image's
//! samples, a gradient's two colours — never with a second rendering of the
//! same output.
//!
//! The reader reports its scene in user units, ninety-six to the inch, and the
//! writer's root is sized in points so the picture keeps the page's physical
//! size, so every coordinate comes back multiplied by the reader's `pt` factor,
//! 96/72. That factor is read off the scene (`size` against the written width)
//! and checked to be exactly that, once, rather than assumed.

#![cfg(feature = "svg")]

mod written_support;

use tinker_pdf::{
    Bitmap, Document, DocumentBuilder, PixelFormat, PixelRegion, Rasterised, RenderOptions,
    RenderWarning, Svg, SvgOptions, SvgWarning,
};
use tinker_pdf_svg::path::Segment;
use tinker_pdf_svg::{Limits, Node, Paint, Scene};

mod render_support;
use render_support::{curvy_font, curvy_font_objects, raw_pdf};

/// A one-page document of `width` x `height` points around `content`, with
/// `resources` and any objects numbered from 5.
fn pdf(content: &str, width: u32, height: u32, resources: &str, objects: &[String]) -> Vec<u8> {
    let mut out = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}]\n\
   /Resources {resources} /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
        content.len()
    );
    for (index, object) in objects.iter().enumerate() {
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 5));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
        objects.len() + 5
    ));
    out.into_bytes()
}

/// A stream object with `body` as its data.
fn stream(dict: &str, body: &str) -> String {
    format!(
        "<< {dict} /Length {} >>\nstream\n{body}\nendstream",
        body.len()
    )
}

/// Writes page 0 of `bytes` as SVG.
fn svg_of(bytes: Vec<u8>) -> Svg {
    let document = Document::open(bytes).expect("it opens");
    let page = document.page(0).expect("a page");
    page.to_svg(&SvgOptions::default())
}

/// Reads an SVG back, and the factor its coordinates come back multiplied by.
fn read_back(svg: &Svg) -> (Scene, f64) {
    let scene = tinker_pdf_svg::read(svg.markup.as_bytes(), None, &Limits::DEFAULT)
        .expect("the writer's output reads back");
    let k = scene.size.0 / svg.width;
    assert!(
        (k - 96.0 / 72.0).abs() < 1e-9,
        "SVG 1.1 §7.10, with a page's px: 1in = 96px, so a pt is 96/72 of a user unit: {k}"
    );
    assert!(
        (scene.size.1 / svg.height - k).abs() < 1e-9,
        "and the same on both axes"
    );
    (scene, k)
}

/// Every point of an outline, divided back into points.
fn points(segments: &[Segment], k: f64) -> Vec<Vec<[f64; 2]>> {
    let at = |p: [f64; 2]| [p[0] / k, p[1] / k];
    segments
        .iter()
        .map(|segment| match *segment {
            Segment::Move(p) | Segment::Line(p) => vec![at(p)],
            Segment::Cubic(a, b, c) => vec![at(a), at(b), at(c)],
            Segment::Close => Vec::new(),
            _ => panic!("a segment kind this test does not know"),
        })
        .collect()
}

/// The kinds of an outline's segments, as letters.
fn kinds(segments: &[Segment]) -> String {
    segments
        .iter()
        .map(|segment| match segment {
            Segment::Move(_) => 'M',
            Segment::Line(_) => 'L',
            Segment::Cubic(..) => 'C',
            Segment::Close => 'Z',
            _ => '?',
        })
        .collect()
}

/// Asserts two point lists agree to the writer's precision: four decimal
/// places, so half of 1e-4 of rounding, and a little for the reader's
/// arithmetic.
#[track_caller]
fn close(actual: &[Vec<[f64; 2]>], expected: &[Vec<[f64; 2]>], what: &str) {
    assert_eq!(actual.len(), expected.len(), "{what}: segment count");
    for (index, (a, e)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(a.len(), e.len(), "{what}: segment {index}'s points");
        for (p, q) in a.iter().zip(e) {
            assert!(
                (p[0] - q[0]).abs() < 1e-4 && (p[1] - q[1]).abs() < 1e-4,
                "{what}: segment {index} is at {p:?}, the page says {q:?}"
            );
        }
    }
}

/// The paths in a scene, in order.
fn paths(scene: &Scene) -> Vec<&Node> {
    scene
        .nodes
        .iter()
        .filter(|node| matches!(node, Node::Path { .. }))
        .collect()
}

fn solid(paint: &Paint) -> [f64; 3] {
    match paint {
        Paint::Solid(colour) => colour.rgb,
        other => panic!("a flat colour, not {other:?}"),
    }
}

/// **Fills and strokes**: a rectangle, an even-odd shape at half alpha, a
/// curve, and a dashed stroke with round caps and bevel joins — each read
/// back with the corners, colour, rule, opacity and pen the page states.
#[test]
fn fills_and_strokes_read_back_as_the_page_states_them() {
    let content = "1 0 0 rg 10 20 30 40 re f\n\
                   /GS0 gs 0 0 1 rg 50 10 m 90 10 l 90 50 l 50 50 l h 60 20 m 80 20 l 80 40 l 60 40 l h f*\n\
                   /GS1 gs 0 0.4 0 rg 100 10 m 110 60 130 60 140 10 c f\n\
                   0.2 0.2 0.2 RG 3 w 1 J 2 j 5 M [4 2] 1 d 20 90 m 180 90 l 180 70 l S";
    let resources = "<< /ExtGState << /GS0 << /ca 0.5 >> /GS1 << /ca 1 >> >> >>";
    let svg = svg_of(pdf(content, 200, 100, resources, &[]));
    assert!(
        svg.warnings.is_empty(),
        "nothing refused: {:?}",
        svg.warnings
    );
    let (scene, k) = read_back(&svg);
    assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
    let nodes = paths(&scene);
    assert_eq!(nodes.len(), 4, "two fills, a curve and a stroke");

    // y runs down from the top of a 100 pt page: y' = 100 - y.
    let Node::Path {
        outline,
        fill,
        rule,
        fill_opacity,
        stroke,
        clip,
    } = nodes[0]
    else {
        unreachable!()
    };
    assert_eq!(kinds(&outline.segments), "MLLLZ");
    close(
        &points(&outline.segments, k),
        &[
            vec![[10.0, 80.0]],
            vec![[40.0, 80.0]],
            vec![[40.0, 40.0]],
            vec![[10.0, 40.0]],
            vec![],
        ],
        "the red rectangle",
    );
    assert_eq!(solid(fill), [1.0, 0.0, 0.0]);
    assert_eq!(*rule, tinker_pdf_svg::FillRule::NonZero);
    assert_eq!(*fill_opacity, 1.0);
    assert!(stroke.is_none() && clip.is_none());

    let Node::Path {
        outline,
        fill,
        rule,
        fill_opacity,
        ..
    } = nodes[1]
    else {
        unreachable!()
    };
    assert_eq!(kinds(&outline.segments), "MLLLZMLLLZ");
    assert_eq!(solid(fill), [0.0, 0.0, 1.0]);
    assert_eq!(*rule, tinker_pdf_svg::FillRule::EvenOdd);
    assert_eq!(*fill_opacity, 0.5);

    let Node::Path { outline, fill, .. } = nodes[2] else {
        unreachable!()
    };
    assert_eq!(kinds(&outline.segments), "MC");
    close(
        &points(&outline.segments, k),
        &[
            vec![[100.0, 90.0]],
            vec![[110.0, 40.0], [130.0, 40.0], [140.0, 90.0]],
        ],
        "the curve",
    );
    // 0.4 of 255 is 102 exactly, and the writer states bytes.
    assert_eq!(solid(fill), [0.0, 102.0 / 255.0, 0.0]);

    let Node::Path {
        outline,
        fill,
        stroke,
        ..
    } = nodes[3]
    else {
        unreachable!()
    };
    assert_eq!(*fill, Paint::None);
    close(
        &points(&outline.segments, k),
        &[vec![[20.0, 10.0]], vec![[180.0, 10.0]], vec![[180.0, 30.0]]],
        "the stroked polyline",
    );
    let stroke = stroke.as_ref().expect("a stroke");
    assert_eq!(solid(&stroke.paint), [51.0 / 255.0; 3]);
    assert_eq!(stroke.width, 3.0, "a user-space width, the page's own");
    assert_eq!(stroke.cap, tinker_pdf_svg::LineCap::Round);
    assert_eq!(stroke.join, tinker_pdf_svg::LineJoin::Bevel);
    assert_eq!(stroke.miter_limit, 5.0);
    assert_eq!(stroke.dashes, vec![4.0, 2.0]);
    assert_eq!(stroke.dash_offset, 1.0);
}

/// A stroked glyph is written with the pen in force, as a stroked path is
/// (9.3.6).
#[test]
fn a_stroked_glyph_is_written_with_the_pen_in_force() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"Curvy", &curvy_font()));
    builder.add_page(200.0, 100.0, |page| {
        page.raw(b"3 w 1 J 2 j 5 M [4 2] 1 d BT /F0 40 Tf 1 Tr 10 20 Td (!) Tj ET 10 20 9 9 re S")
    });
    let svg = svg_of(built("a stroked glyph", builder));
    assert!(svg.warnings.is_empty(), "{:?}", svg.warnings);
    let (scene, _) = read_back(&svg);
    let pens: Vec<_> = paths(&scene)
        .into_iter()
        .map(|node| match node {
            Node::Path { stroke, .. } => stroke.as_ref().expect("a stroke"),
            _ => unreachable!(),
        })
        .collect();
    let [glyph, path] = pens[..] else {
        panic!("the glyph and the path: {pens:?}")
    };
    assert_eq!(glyph.cap, tinker_pdf_svg::LineCap::Round);
    assert_eq!(glyph.join, tinker_pdf_svg::LineJoin::Bevel);
    assert_eq!(glyph.miter_limit, 5.0);
    assert_eq!(glyph.dashes, vec![4.0, 2.0]);
    assert_eq!(glyph, path);
}

/// The `transform` of each stroked `<path>` in `svg`, as six numbers, in
/// order — `None` for one written without.
fn stroke_transforms(svg: &Svg) -> Vec<Option<[f64; 6]>> {
    svg.markup
        .split("<path ")
        .skip(1)
        .filter_map(|element| {
            let element = &element[..element.find("/>")?];
            element.contains(" stroke=\"").then(|| {
                let at = element.find("transform=\"matrix(")?;
                let rest = &element[at + "transform=\"matrix(".len()..];
                let numbers: Vec<f64> = rest[..rest.find(')')?]
                    .split(' ')
                    .map(|n| n.parse().expect("a number"))
                    .collect();
                numbers.try_into().ok()
            })
        })
        .collect()
}

/// How wide a pen of `width` is on the page across a line running along
/// `tangent`, once `m` carries it there: a band of `width` in the pen's
/// space maps to `width × |det m| / |m · tangent|` across its image. This is
/// 8.4.3.2's disc, measured where the clause measures it and carried out by
/// the linear part of the map — computed here from the clause, not from any
/// renderer.
fn across(m: [f64; 6], width: f64, tangent: [f64; 2]) -> f64 {
    let [a, b, c, d, _, _] = m;
    let det = (a * d - b * c).abs();
    let image = (a * tangent[0] + c * tangent[1]).hypot(b * tangent[0] + d * tangent[1]);
    width * det / image
}

/// **A stroke under a transform that is not a similarity** is written where
/// its pen is round. 8.4.3.2 measures the pen in user space, so under
/// `2 0 0 8 0 0 cm` one page width cannot say it — `1 w` is eight points
/// across a line along `x` and two across one along `y`. The writer states
/// the path in user space scaled by the map's largest stretch, 8, with the
/// width and dashes scaled alike, under a `transform` that takes that space
/// to the page — SVG 1.1 §11.4 strokes in the element's user space, which is
/// the clause's reading — and that transform's linear part is the page map
/// over 8: `0.25 0 0 -1`.
///
/// This test used to assert `stroke-width` 4 and dashes `[8 4]` with no
/// transform — the expansion `sqrt(|det|)` the renderer used to stroke at,
/// both ways — and four rows of ink down the renderer's column. By the
/// clause the line is eight rows thick, and the renderer now draws eight.
#[test]
fn a_stroke_under_a_stretching_transform_is_written_with_its_user_space_pen() {
    let content = "q 2 0 0 8 0 0 cm 0 0 1 RG 1 w [2 1] 0.5 d 5 1 m 50 1 l S Q\n\
                   q 2 0 0 8 0 0 cm 0 0 0 RG 1 w 5 5 m 50 5 l S Q";
    let bytes = pdf(content, 200, 100, "<< >>", &[]);
    let svg = svg_of(bytes.clone());
    assert!(svg.warnings.is_empty(), "{:?}", svg.warnings);
    let under = [0.25, 0.0, 0.0, -1.0, 0.0, 100.0];
    assert_eq!(stroke_transforms(&svg), vec![Some(under), Some(under)]);

    let (scene, k) = read_back(&svg);
    let nodes = paths(&scene);
    assert_eq!(nodes.len(), 2, "two strokes");
    let Node::Path {
        outline, stroke, ..
    } = nodes[0]
    else {
        unreachable!()
    };
    close(
        &points(&outline.segments, k),
        &[vec![[10.0, 92.0]], vec![[100.0, 92.0]]],
        "the dashed line, its points through the CTM and the transform",
    );
    let stroke = stroke.as_ref().expect("a stroke");
    assert_eq!(stroke.width, 8.0, "1 w in a space eight times user space");
    assert_eq!(stroke.dashes, vec![16.0, 8.0], "[2 1] in the same");
    assert_eq!(stroke.dash_offset, 4.0, "and the phase");
    // On the page: across the line (along x) the pen is 1 × 8 = 8 points,
    // and the dashes along it are 2 × 2 = 4 and 1 × 2 = 2.
    assert_eq!(across(under, stroke.width, [1.0, 0.0]), 8.0);
    assert_eq!(stroke.dashes[0] * under[0], 4.0);
    assert_eq!(stroke.dashes[1] * under[0], 2.0);

    let Node::Path { stroke, .. } = nodes[1] else {
        unreachable!()
    };
    let stroke = stroke.as_ref().expect("a stroke");
    assert_eq!(stroke.width, 8.0);
    assert!(stroke.dashes.is_empty(), "the second line is solid");

    // The renderer's own pen, counted down column 50 across the solid line:
    // page y 40 is pixel row 60, and the pen covers 56 to 64. Rows 40 to 79
    // only, because the dashed line's ink is in this column too, at row 92.
    let document = Document::open(bytes).expect("it opens");
    let bitmap = document
        .page(0)
        .expect("a page")
        .render(&tinker_pdf::RenderOptions::default());
    let components = bitmap.components();
    let inked = (40..80)
        .filter(|&y| {
            let at = y * bitmap.stride + 50 * components;
            bitmap.data.get(at).is_some_and(|&v| v < 128)
        })
        .count();
    assert_eq!(
        inked as f64,
        across(under, stroke.width, [1.0, 0.0]),
        "the SVG's pen is the renderer's, in rows of ink"
    );
}

/// **The row's circle, in the SVG.** Under `scale(1, 3)` a circle of
/// radius 10 stroked two wide is, by 8.4.3.2, six units across at its top
/// and two at its side — `stroke_parameters.rs` holds the renderer to that in
/// pixels. The writer states it as a circle of radius 30 (user space scaled
/// by the largest stretch, 3) with `stroke-width` 6, under a transform whose
/// linear part is `1/3 0 0 -1`; carried through that, the pen is
/// `6 × (1/3) / (1/3) = 6` across the top, where the tangent runs along `x`,
/// and `6 × (1/3) / 1 = 2` across the side, where it runs along `y`. It used
/// to be written at `2√3 ≈ 3.4641` with no transform, which is that across
/// both.
#[test]
fn a_circle_under_scale_1_3_is_written_six_wide_at_its_top_and_two_at_its_side() {
    let k = 0.552_284_75 * 10.0;
    let content = format!(
        "0 0 0 RG q 1 0 0 3 50.5 50.5 cm 2 w \
         10 0 m 10 {k} {k} 10 0 10 c -{k} 10 -10 {k} -10 0 c \
         -10 -{k} -{k} -10 0 -10 c {k} -10 10 -{k} 10 0 c h S Q"
    );
    let svg = svg_of(pdf(&content, 100, 100, "<< >>", &[]));
    let [Some(under)] = stroke_transforms(&svg)[..] else {
        panic!("one stroke, under a transform: {}", svg.markup)
    };
    assert!((under[0] - 1.0 / 3.0).abs() < 1e-12, "{under:?}");
    assert_eq!(&under[1..], &[0.0, 0.0, -1.0, 50.5, 49.5]);

    let (scene, factor) = read_back(&svg);
    let nodes = paths(&scene);
    let Node::Path {
        outline, stroke, ..
    } = nodes[0]
    else {
        unreachable!()
    };
    // Its points through both maps are the page's ellipse: the side at
    // x = 50.5 + 10, the top at y = 49.5 - 30 (y runs down).
    let page = points(&outline.segments, factor);
    close(&page[..1], &[vec![[60.5, 49.5]]], "the start, at the side");
    close(
        &page[1..2],
        &[vec![[60.5, 49.5 - 3.0 * k], [50.5 + k, 19.5], [50.5, 19.5]]],
        "the first quarter, to the top",
    );
    let width = stroke.as_ref().expect("a stroke").width;
    assert_eq!(width, 6.0, "2 w in a space three times user space");
    assert!(
        (across(under, width, [1.0, 0.0]) - 6.0).abs() < 1e-9,
        "the top"
    );
    assert!(
        (across(under, width, [0.0, 1.0]) - 2.0).abs() < 1e-9,
        "the side"
    );
}

/// **A dash on a sheared line is sheared, in the SVG.** Under
/// `1 0 1 1 0 50 cm` (`x' = x + y`) a dash of a line along `x` is cut
/// square in user space, along `y`, and so along `x' = y` on the page. The
/// writer states the line where its pen is round and leaves the shear to the
/// transform, so the cut — the space's `(0, 1)` — reaches the page along the
/// transform's second column, which is diagonal: as far across as down. It
/// used to be written in page space with a dash array, which SVG cuts square
/// to the line on the page — vertical.
#[test]
fn a_dash_on_a_sheared_line_is_written_sheared() {
    let svg = svg_of(pdf(
        "0 0 0 RG q 1 0 1 1 0 50 cm 6 w [10 20] 0 d 10 0 m 80 0 l S Q",
        100,
        100,
        "<< >>",
        &[],
    ));
    let [Some(under)] = stroke_transforms(&svg)[..] else {
        panic!("one stroke, under a transform: {}", svg.markup)
    };
    // The shear's largest stretch is the golden ratio, so the transform is
    // the page map `1 0 1 -1` over it.
    let phi = (1.0 + 5.0_f64.sqrt()) / 2.0;
    for (got, want) in under.iter().zip([1.0 / phi, 0.0, 1.0 / phi, -1.0 / phi]) {
        assert!((got - want).abs() < 1e-12, "{under:?}");
    }
    // The line runs along the space's x, which the page keeps horizontal;
    // the cut runs along its y, which reaches the page diagonal.
    let (cut_x, cut_y) = (under[2], under[3]);
    assert!(
        (cut_x.abs() - cut_y.abs()).abs() < 1e-12 && cut_x != 0.0,
        "the dash's end is at 45 degrees on the page: ({cut_x}, {cut_y})"
    );
    let (scene, _) = read_back(&svg);
    let Node::Path { stroke, .. } = paths(&scene)[0] else {
        unreachable!()
    };
    let stroke = stroke.as_ref().expect("a stroke");
    assert!((stroke.width - 6.0 * phi).abs() < 1e-3, "{}", stroke.width);
    // And across the line on the page the pen is the clause's six.
    assert!((across(under, stroke.width, [1.0, 0.0]) - 6.0).abs() < 1e-3);
}

/// **A zero-width dashed line under a stretch is cut in user space.**
/// 8.4.3.2's thinnest line is the device's, the same every way, so it is
/// written in page space at the renderer's 0.8; but its dashes are
/// user-space lengths, and under `scale(1, 3)` a dash of five along `y` is
/// fifteen on the page where one along `x` would be five — no one dash
/// array says both. So the writer cuts the dashes in user space, as the
/// renderer does, and writes the pieces: `[5 5]` along `x = 50` from user
/// `y` 2 to 30 is pieces at user `y` 2–7, 12–17 and 22–27, which are page
/// `y` 6–21, 36–51 and 66–81, and SVG `y` (down from the top of 100)
/// 94–79, 64–49 and 34–19. It used to be one path with a dash array of
/// `5√3`.
#[test]
fn a_zero_width_dashed_line_under_a_stretch_is_cut_in_user_space() {
    let svg = svg_of(pdf(
        "0 0 0 RG q 1 0 0 3 0 0 cm 0 w [5 5] 0 d 50 2 m 50 30 l S Q",
        100,
        100,
        "<< >>",
        &[],
    ));
    assert_eq!(stroke_transforms(&svg), vec![None], "a page-space hairline");
    let (scene, k) = read_back(&svg);
    let Node::Path {
        outline, stroke, ..
    } = paths(&scene)[0]
    else {
        unreachable!()
    };
    assert_eq!(kinds(&outline.segments), "MLMLML");
    close(
        &points(&outline.segments, k),
        &[
            vec![[50.0, 94.0]],
            vec![[50.0, 79.0]],
            vec![[50.0, 64.0]],
            vec![[50.0, 49.0]],
            vec![[50.0, 34.0]],
            vec![[50.0, 19.0]],
        ],
        "three pieces, each fifteen points long",
    );
    let stroke = stroke.as_ref().expect("a stroke");
    assert_eq!(stroke.width, 0.8, "the thinnest line");
    assert!(stroke.dashes.is_empty(), "the pieces are the dashes");
}

/// **A point is written where the page's pen draws it.** 8.5.3.2 paints a
/// subpath of no length as a dot under a round cap and not at all under
/// another, and SVG 1.1 §11.4 has a square of one under a square cap. So a dot
/// is written as a line from its point to where it is, however the page put it,
/// and a point under another cap not at all, as a move that nothing follows is
/// under any: neither format draws one of those.
#[test]
fn a_point_is_written_where_a_round_cap_draws_it() {
    let points_of = |setup: &str, path: &str| {
        let content = format!("0 0 0 RG {setup} {path} S");
        let svg = svg_of(pdf(&content, 100, 100, "<< >>", &[]));
        assert!(svg.warnings.is_empty(), "{:?}", svg.warnings);
        let (scene, k) = read_back(&svg);
        let written: Vec<_> = paths(&scene)
            .into_iter()
            .map(|node| match node {
                Node::Path { outline, .. } => {
                    (kinds(&outline.segments), points(&outline.segments, k))
                }
                _ => unreachable!(),
            })
            .collect();
        written
    };
    let dots = "20 20 m h 40 20 m 40 20 l 60 20 m 60 20 60 20 60 20 c h";
    for cap in 0..=2 {
        let setup = format!("6 w {cap} J");
        let among = points_of(&setup, &format!("{dots} 10 50 m 90 50 l 80 20 m"));
        let [(kinds, at)] = &among[..] else {
            panic!("one path: {among:?}")
        };
        let mut wanted = Vec::new();
        if cap == 1 {
            for x in [20.0, 40.0, 60.0] {
                wanted.extend([vec![[x, 80.0]], vec![[x, 80.0]]]);
            }
        }
        wanted.extend([vec![[10.0, 50.0]], vec![[90.0, 50.0]]]);
        assert_eq!(*kinds, "ML".repeat(wanted.len() / 2), "cap {cap}");
        close(at, &wanted, &format!("cap {cap}"));

        let alone = points_of(&setup, dots);
        let drawn = usize::from(cap == 1);
        assert_eq!(
            alone.len(),
            drawn,
            "nothing but points, cap {cap}: {alone:?}"
        );
        assert!(points_of(&setup, "80 20 m").is_empty(), "a move, cap {cap}");
    }

    // A dotted line's dots: in the dash array where one says them, and as
    // points where the dashes are cut.
    let svg = svg_of(pdf(
        "0 0 0 RG 4 w 1 J [0 10] 0 d 10 50 m 90 50 l S",
        100,
        100,
        "<< >>",
        &[],
    ));
    let (scene, _) = read_back(&svg);
    let Node::Path { stroke, .. } = paths(&scene)[0] else {
        unreachable!()
    };
    let stroke = stroke.as_ref().expect("a stroke");
    assert_eq!(stroke.dashes, vec![0.0, 10.0]);
    assert_eq!(stroke.cap, tinker_pdf_svg::LineCap::Round);

    let cut = points_of("1 0 0 3 0 0 cm 0 w 1 J [0 10] 0 d", "50 2 m 50 32 l");
    let [(kinds, at)] = &cut[..] else {
        panic!("one path: {cut:?}")
    };
    assert_eq!(kinds, "MLMLMLML");
    let wanted = [94.0, 64.0, 34.0, 4.0].map(|y| [vec![[50.0, y]], vec![[50.0, y]]]);
    close(at, &wanted.concat(), "four dots, thirty points apart");
}

/// **Dashes of no length are no pieces under a butt cap**, written or drawn:
/// `[0 0.01]` on a zero-width line under a stretch cuts nothing, so the SVG
/// holds no path and the render paints nothing — the two agree. The markup
/// budget has nothing to stop the cutter on there, so it has to know without
/// walking the line (`tinker_pdf_raster::dash`); the cost is pinned where it
/// lives, in the raster crate's
/// `dashes_of_no_length_cut_nothing_without_walking_the_line`.
#[test]
fn dashes_of_no_length_write_no_piece() {
    let mut content = String::from("0 0 0 RG q 1 0 0 3 0 0 cm 0 w [0 0.01] 0 d 0 0 m");
    for _ in 0..40 {
        content.push_str(" 100 0 l 0 0 l");
    }
    content.push_str(" S Q");
    let bytes = pdf(&content, 100, 100, "<< >>", &[]);

    let svg = svg_of(bytes.clone());
    assert!(svg.warnings.is_empty(), "{:?}", svg.warnings);
    let (scene, _) = read_back(&svg);
    assert!(paths(&scene).is_empty(), "{}", svg.markup);

    let bitmap = Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&tinker_pdf::RenderOptions::default());
    assert!(
        bitmap.data.iter().all(|v| *v == 255),
        "the renderer cuts the same nothing"
    );
}

/// **Dashes of no length among others write what the others cut** under a butt
/// cap. One dash of 0.001 padded with 250 of no length and their gaps would
/// cost the cutter 502 steps a piece, each entry being one, run out of the
/// 100 000 steps of a segment a fifth of the way along it, and pass the markup
/// budget, which is asked once a piece, by far. So the cutter takes them out
/// before it walks (`tinker_pdf_raster::dash`), and the page writes exactly
/// what the same dash written plainly, `[0.001 2.51]` at the phase that puts
/// its gap first, writes — every piece of every segment — at that pattern's
/// cost per byte. The step count is pinned where it lives, in the raster
/// crate's `a_dash_of_no_length_costs_no_step_of_the_walk`.
#[test]
fn dashes_of_no_length_among_others_write_what_the_others_cut() {
    let page = |pattern: &str| {
        let mut content = format!("0 0 0 RG q 1 0 0 3 0 0 cm 0 w {pattern} 0 0 m");
        for _ in 0..4 {
            content.push_str(" 1000 0 l 0 0 l");
        }
        content.push_str(" S Q");
        pdf(&content, 100, 100, "<< >>", &[])
    };
    let padded = format!("[{}0.001 0.01] 0 d", "0 0.01 ".repeat(250));
    let padded = svg_of(page(&padded));
    let plain = svg_of(page("[0.001 2.51] 0.011 d"));
    assert!(padded.warnings.is_empty(), "{:?}", padded.warnings);
    assert!(plain.warnings.is_empty(), "{:?}", plain.warnings);
    let (padded_scene, k) = read_back(&padded);
    let (plain_scene, _) = read_back(&plain);
    let outline = |scene: &Scene| match paths(scene).first() {
        Some(Node::Path { outline, .. }) => outline.segments.clone(),
        _ => panic!("a dashed path"),
    };
    let (padded, plain) = (outline(&padded_scene), outline(&plain_scene));
    // 398 pieces a segment, eight segments, two points a piece.
    assert!(plain.len() > 6000, "{} segments", plain.len());
    assert_eq!(kinds(&padded), kinds(&plain), "the same pieces");
    close(
        &points(&padded, k),
        &points(&plain, k),
        "the padded pattern's pieces",
    );
}

/// **Those pieces follow the curve under a large stretch.** The dashes are
/// cut in user space, so the curve is flattened there, at a hundredth of a
/// point over the map's largest stretch. A quarter circle of radius 0.001
/// under `scale(10000, 30000)` is a quarter ellipse of radii 10 and 30 on
/// the page, and that tolerance, 0.01 / 30 000, is under the floor the
/// flattener keeps for a device tolerance, which read it as 0.1 *user*
/// units — a hundred times the radius — so the Bézier was one chord and
/// every piece lay on it, up to nine points inside the ellipse. Every point
/// written must be on the ellipse: its normalised radius within 0.002 of 1,
/// which is the chord's hundredth of a point, the Bézier's own 3e-4 and the
/// writer's four places.
#[test]
fn a_zero_width_dashed_curve_under_a_large_stretch_follows_the_curve() {
    let k = 0.552_284_75 * 0.001;
    let svg = svg_of(pdf(
        &format!(
            "0 0 0 RG q 10000 0 0 30000 50 50 cm 0 w [0.0001 0.0001] 0 d \
             0.001 0 m 0.001 {k} {k} 0.001 0 0.001 c S Q"
        ),
        100,
        100,
        "<< >>",
        &[],
    ));
    let (scene, factor) = read_back(&svg);
    let Node::Path { outline, .. } = paths(&scene)[0] else {
        unreachable!()
    };
    let page: Vec<[f64; 2]> = points(&outline.segments, factor)
        .into_iter()
        .flatten()
        .collect();
    assert!(page.len() > 8, "several pieces: {}", page.len());
    for [x, y] in page {
        // SVG y runs down from the top of a page 100 high.
        let radius = ((x - 50.0) / 10.0).hypot((100.0 - y - 50.0) / 30.0);
        assert!(
            (radius - 1.0).abs() < 0.002,
            "({x:.4}, {y:.4}) is off the ellipse: normalised radius {radius:.4}"
        );
    }
}

/// **A clipped stroke under its user-space pen is clipped in page space.**
/// The stroke carries the pen's `transform`, and SVG 1.1 §14.3.5 reads a
/// `userSpaceOnUse` clip in the user space of the element that names it —
/// its own `transform` included — so a `clip-path` on the `<path>` would
/// carry the page-space clip through `matrix(1/3 0 0 -1 0 100)` and cut the
/// line at page `x` 50/3 instead of 50. The clip is named by a `<g>` around
/// the stroke instead, as an image's is, and reads back as that group's clip
/// in page space: `0 0 50 100 re` is `x` 0 to 50 over the whole height.
#[test]
fn a_clipped_stroke_under_its_pen_transform_is_clipped_in_page_space() {
    let svg = svg_of(pdf(
        "0 0 50 100 re W n q 1 0 0 3 0 0 cm 0 0 0 RG 2 w 10 10 m 90 10 l S Q",
        100,
        100,
        "<< >>",
        &[],
    ));
    assert!(svg.warnings.is_empty(), "{:?}", svg.warnings);
    let [Some(under)] = stroke_transforms(&svg)[..] else {
        panic!("one stroke, under a transform: {}", svg.markup)
    };
    assert!((under[0] - 1.0 / 3.0).abs() < 1e-12, "{under:?}");
    let at = svg.markup.find("<path d=\"M30").expect("the stroke");
    let element = &svg.markup[at..at + svg.markup[at..].find("/>").expect("closed")];
    assert!(
        !element.contains("clip-path"),
        "not on the transformed path: {element}"
    );
    assert!(
        svg.markup[..at].ends_with("<g clip-path=\"url(#c1)\">"),
        "on a group around it: {}",
        svg.markup
    );

    let (scene, k) = read_back(&svg);
    let Some(Node::Group {
        nodes,
        clip: Some(clip),
        ..
    }) = scene.nodes.first()
    else {
        panic!("a clipped group: {:?}", scene.nodes)
    };
    let corners: Vec<[f64; 2]> = points(&clip.outline.segments, k)
        .into_iter()
        .flatten()
        .collect();
    let low = |axis: usize| corners.iter().map(|p| p[axis]).fold(f64::MAX, f64::min);
    let high = |axis: usize| corners.iter().map(|p| p[axis]).fold(f64::MIN, f64::max);
    close(
        &[vec![[low(0), low(1)]], vec![[high(0), high(1)]]],
        &[vec![[0.0, 0.0]], vec![[50.0, 100.0]]],
        "the clip, in page space",
    );
    let Some(Node::Path {
        stroke: Some(_),
        clip: None,
        ..
    }) = nodes.first()
    else {
        panic!("the stroke inside it, unclipped itself: {nodes:?}")
    };
}

/// **A clip** is a `<clipPath>` the element names, and the reader hands back
/// the clip's own rectangle beside the fill it clips.
#[test]
fn a_clip_reads_back_beside_what_it_clips() {
    let content = "q 20 30 60 40 re W n 0 0 1 rg 0 0 200 100 re f Q 1 0 0 rg 150 10 20 20 re f";
    let svg = svg_of(pdf(content, 200, 100, "<< >>", &[]));
    let (scene, k) = read_back(&svg);
    let nodes = paths(&scene);
    assert_eq!(nodes.len(), 2);
    let Node::Path { clip, .. } = nodes[0] else {
        unreachable!()
    };
    let clip = clip.as_ref().expect("the first fill is clipped");
    assert_eq!(clip.rule, tinker_pdf_svg::FillRule::NonZero);
    close(
        &points(&clip.outline.segments, k),
        &[
            vec![[20.0, 70.0]],
            vec![[80.0, 70.0]],
            vec![[80.0, 30.0]],
            vec![[20.0, 30.0]],
            vec![],
        ],
        "the clip",
    );
    let Node::Path { clip, .. } = nodes[1] else {
        unreachable!()
    };
    assert!(clip.is_none(), "`Q` put the clip back");
}

/// **A clip inside a clip** is written as SVG 1.1 §14.3.5's intersection — the
/// inner `<clipPath>` names the outer with its own `clip-path` — and read back as
/// both: the fill under the inner one, in a group under the outer.
#[test]
fn a_clip_inside_a_clip_names_its_parent() {
    let content = "q 10 10 100 50 re W n 50 0 100 100 re W n 1 0 0 rg 0 0 200 100 re f Q";
    let svg = svg_of(pdf(content, 200, 100, "<< >>", &[]));
    assert!(
        svg.markup.contains(
            "<clipPath id=\"c2\" clipPathUnits=\"userSpaceOnUse\" clip-path=\"url(#c1)\">"
        ),
        "the inner clip names the outer: {}",
        svg.markup
    );
    assert!(
        svg.markup.contains("clip-path=\"url(#c2)\"/>"),
        "the fill names the inner"
    );
    let (scene, k) = read_back(&svg);
    let [Node::Group {
        nodes,
        clip: Some(outer),
        ..
    }] = &scene.nodes[..]
    else {
        panic!("one group under the outer clip: {:?}", scene.nodes);
    };
    let [Node::Path {
        clip: Some(inner), ..
    }] = &nodes[..]
    else {
        panic!("the fill under the inner one: {nodes:?}");
    };
    let rectangle = |x0: f64, y0: f64, x1: f64, y1: f64| {
        let corners = [[x0, y1], [x1, y1], [x1, y0], [x0, y0]];
        let mut points: Vec<Vec<[f64; 2]>> = corners.map(|corner| vec![corner]).to_vec();
        points.push(Vec::new());
        points
    };
    close(
        &points(&outer.outline.segments, k),
        &rectangle(10.0, 40.0, 110.0, 90.0),
        "the outer clip",
    );
    close(
        &points(&inner.outline.segments, k),
        &rectangle(50.0, 0.0, 150.0, 100.0),
        "the inner one",
    );
}

/// **A clipped image** sits in a `<g>` that names the clip, because a clip
/// named by the `<image>` would be read through the image's own `transform`
/// (§14.3.5) and land wherever the unit square sends it. The image's
/// placement still reads back exactly, and so — since the reader made a
/// group's clip a node of its own — does the clip, in page space.
#[test]
fn a_clipped_image_is_clipped_in_page_space() {
    let image = stream(
        "/Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceGray \
         /BitsPerComponent 8 /Filter /ASCIIHexDecode",
        "00ff>",
    );
    let svg = svg_of(pdf(
        "q 30 20 20 40 re W n 50 0 0 30 20 10 cm /Im0 Do Q",
        200,
        100,
        "<< /XObject << /Im0 5 0 R >> >>",
        &[image],
    ));
    assert!(svg.warnings.is_empty(), "{:?}", svg.warnings);
    let at = svg.markup.find("<image").expect("an image");
    let element = &svg.markup[at..at + svg.markup[at..].find("/>").expect("closed")];
    assert!(
        !element.contains("clip-path"),
        "not on the image: {element}"
    );
    assert!(
        svg.markup[..at].ends_with("<g clip-path=\"url(#c1)\">"),
        "on a group around it"
    );
    let (scene, k) = read_back(&svg);
    let Some(Node::Group {
        nodes,
        clip: Some(clip),
        ..
    }) = scene.nodes.first()
    else {
        panic!("a clipped group: {:?}", scene.nodes)
    };
    // `30 20 20 40 re` on a page 100 high is x 30 to 50 and, flipped, y 40 to
    // 80 in the SVG's downward space.
    let corners: Vec<[f64; 2]> = points(&clip.outline.segments, k)
        .into_iter()
        .flatten()
        .collect();
    let low = |axis: usize| corners.iter().map(|p| p[axis]).fold(f64::MAX, f64::min);
    let high = |axis: usize| corners.iter().map(|p| p[axis]).fold(f64::MIN, f64::max);
    close(
        &[vec![[low(0), low(1)]], vec![[high(0), high(1)]]],
        &[vec![[30.0, 40.0]], vec![[50.0, 80.0]]],
        "the clip, in page space",
    );
    let Some(Node::Image { matrix, .. }) = nodes.first() else {
        panic!("an image inside it: {nodes:?}")
    };
    let place = |x: f64, y: f64| {
        [
            (matrix[0] * x + matrix[2] * y + matrix[4]) / k,
            (matrix[1] * x + matrix[3] * y + matrix[5]) / k,
        ]
    };
    close(
        &[vec![place(0.0, 0.0)], vec![place(1.0, 1.0)]],
        &[vec![[20.0, 60.0]], vec![[70.0, 90.0]]],
        "the image's corners",
    );
}

/// **An image this build cannot decode** is the renderer's grey placeholder
/// over its unit square, and the renderer's own warning names the codec.
#[test]
fn an_undecodable_image_is_the_renderer_s_placeholder() {
    let image = stream(
        "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8 /Filter /JPXDecode",
        "\u{0}\u{0}\u{0}\u{0}",
    );
    let svg = svg_of(pdf(
        "q 40 0 0 20 10 30 cm /Im0 Do Q",
        200,
        100,
        "<< /XObject << /Im0 5 0 R >> >>",
        &[image],
    ));
    assert!(
        svg.warnings.iter().any(|w| matches!(
            w,
            SvgWarning::Render(RenderWarning::UnsupportedImage { .. })
        )),
        "{:?}",
        svg.warnings
    );
    let (scene, k) = read_back(&svg);
    let nodes = paths(&scene);
    assert_eq!(nodes.len(), 1, "the placeholder");
    let Node::Path { outline, fill, .. } = nodes[0] else {
        unreachable!()
    };
    assert_eq!(solid(fill), [191.0 / 255.0; 3], "0xBF, the renderer's grey");
    close(
        &points(&outline.segments, k),
        &[
            vec![[10.0, 70.0]],
            vec![[50.0, 70.0]],
            vec![[50.0, 50.0]],
            vec![[10.0, 50.0]],
            vec![],
        ],
        "the unit square, placed",
    );
}

/// **Text is written as the glyphs' outlines**: every control point of every
/// glyph, read back, is where the font program and the text matrix put it —
/// computed here from `glyf` with `tinker-pdf-font`, the em scale, the font
/// size and each glyph's advance, with a quadratic raised to its one cubic.
#[test]
fn text_is_written_as_the_glyphs_outlines() {
    let face = curvy_font();
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(builder.add_embedded_font(b"F0", b"Curvy", &face));
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 20.0, 10.0, 30.0, "ab c")
    });
    let svg = svg_of(built("text is written as the glyphs outlines", builder));
    assert!(svg.warnings.is_empty(), "{:?}", svg.warnings);
    let (scene, k) = read_back(&svg);

    let sfnt = tinker_pdf_font::Sfnt::parse(&face).expect("the face parses");
    let em = f64::from(sfnt.units_per_em);
    let mut pen = 10.0;
    let mut expected = Vec::new();
    for c in "ab c".chars() {
        let glyph = sfnt.glyph_for_char(c).expect("mapped");
        let advance = f64::from(sfnt.advance(glyph).expect("an advance")) / em * 20.0;
        let at = |x: f64, y: f64| [pen + x / em * 20.0, 100.0 - (30.0 + y / em * 20.0)];
        if let Some(outline) = tinker_pdf_font::glyf::outline(&sfnt, glyph) {
            if !outline.is_empty() {
                let mut out = Vec::new();
                let (mut last, mut start) = ((0.0, 0.0), (0.0, 0.0));
                for segment in &outline.segments {
                    use tinker_pdf_font::Segment as F;
                    match *segment {
                        F::MoveTo { x, y } => {
                            (last, start) = ((x, y), (x, y));
                            out.push(vec![at(x, y)]);
                        }
                        F::LineTo { x, y } => {
                            last = (x, y);
                            out.push(vec![at(x, y)]);
                        }
                        F::QuadTo { cx, cy, x, y } => {
                            let c1 = (
                                last.0 + (cx - last.0) * 2.0 / 3.0,
                                last.1 + (cy - last.1) * 2.0 / 3.0,
                            );
                            let c2 = (x + (cx - x) * 2.0 / 3.0, y + (cy - y) * 2.0 / 3.0);
                            last = (x, y);
                            out.push(vec![at(c1.0, c1.1), at(c2.0, c2.1), at(x, y)]);
                        }
                        F::CurveTo {
                            c1x,
                            c1y,
                            c2x,
                            c2y,
                            x,
                            y,
                        } => {
                            last = (x, y);
                            out.push(vec![at(c1x, c1y), at(c2x, c2y), at(x, y)]);
                        }
                        F::Close => {
                            last = start;
                            out.push(Vec::new());
                        }
                    }
                }
                expected.push(out);
            }
        }
        pen += advance;
    }
    assert_eq!(expected.len(), 3, "three glyphs draw; the space does not");

    let nodes = paths(&scene);
    assert_eq!(nodes.len(), expected.len(), "one path per glyph");
    for (index, (node, want)) in nodes.iter().zip(&expected).enumerate() {
        let Node::Path { outline, fill, .. } = node else {
            unreachable!()
        };
        assert_eq!(solid(fill), [0.0, 0.0, 0.0]);
        close(
            &points(&outline.segments, k),
            want,
            &format!("glyph {index}"),
        );
    }
}

/// Minimal base64 (RFC 4648 §4) for reading a `data:` URI back.
fn unbase64(text: &str) -> Vec<u8> {
    let value = |c: u8| -> u32 {
        match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("not base64: {c}"),
        }
    };
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        let n = chunk
            .iter()
            .take(4 - pad)
            .fold(0u32, |n, &c| (n << 6) | value(c))
            << (6 * pad);
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..3 - pad]);
    }
    out
}

/// The picture a scene's image node carries.
fn picture(href: &str) -> Bitmap {
    let data = href
        .strip_prefix("data:image/png;base64,")
        .expect("a PNG data URI");
    Bitmap::from_png(&unbase64(data)).expect("the PNG decodes")
}

/// **An image** is its samples, losslessly: the PNG in the `data:` URI
/// decodes to exactly the RGB the page's image holds, and its unit square
/// lands where the image's `cm` puts it.
#[test]
fn an_image_is_its_own_samples_where_the_page_places_it() {
    let (w, h) = (5u32, 3u32);
    let samples: Vec<u8> = (0..w * h * 3).map(|i| (i * 37 % 251) as u8).collect();
    let hex: String = samples
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        + ">";
    let image = stream(
        &format!(
            "/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB \
             /BitsPerComponent 8 /Filter /ASCIIHexDecode"
        ),
        &hex,
    );
    let svg = svg_of(pdf(
        "q 50 0 0 30 20 10 cm /Im0 Do Q",
        200,
        100,
        "<< /XObject << /Im0 5 0 R >> >>",
        &[image],
    ));
    assert!(svg.warnings.is_empty(), "{:?}", svg.warnings);
    let (scene, k) = read_back(&svg);
    let Some(Node::Image {
        href, rect, matrix, ..
    }) = scene.nodes.first()
    else {
        panic!("an image: {:?}", scene.nodes)
    };
    let bitmap = picture(href);
    assert_eq!((bitmap.width, bitmap.height), (w, h));
    let rgb: Vec<u8> = bitmap
        .data
        .chunks_exact(4)
        .flat_map(|p| p[..3].to_vec())
        .collect();
    assert_eq!(rgb, samples, "the samples, exactly");
    assert!(bitmap.data.chunks_exact(4).all(|p| p[3] == 255));
    assert_eq!(*rect, [0.0, 0.0, 1.0, 1.0]);
    // The unit square's top edge (SVG y = 0) is PDF's y = 1: (20, 40) on the
    // page, which is y' = 60; its bottom is y' = 90.
    let place = |x: f64, y: f64| {
        [
            (matrix[0] * x + matrix[2] * y + matrix[4]) / k,
            (matrix[1] * x + matrix[3] * y + matrix[5]) / k,
        ]
    };
    close(
        &[vec![place(0.0, 0.0)], vec![place(1.0, 1.0)]],
        &[vec![[20.0, 60.0]], vec![[70.0, 90.0]]],
        "the image's corners",
    );
}

/// **A stencil mask painted with a pattern is the pixels a render of the page
/// has there** (8.9.6.2), and is named by its pattern, under a shading that a
/// gradient could state as well. One whose pattern cannot be painted is left
/// out, and the pattern named.
#[test]
fn a_patterned_stencil_is_the_pages_pixels() {
    let stencil = stream(
        "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ImageMask true /BitsPerComponent 1 \
         /Filter /ASCIIHexDecode",
        "4080>",
    );
    let cell = stream(
        "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 7 7] /XStep 7 /YStep 7 \
         /Resources << >>",
        "0 0 1 rg 0 0 5 5 re f",
    );
    let patterns = "/T 6 0 R /N << /PatternType 9 >> /A << /PatternType 2 /Shading << \
         /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function << \
         /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> /Extend [true true] >> >>";
    let resources = format!("<< /XObject << /Im 5 0 R >> /Pattern << {patterns} >> >>");
    let page = |pattern: &str| {
        let content = format!("/Pattern cs /{pattern} scn q 40 0 0 20 10 30 cm /Im Do Q");
        pdf(
            &content,
            100,
            60,
            &resources,
            &[stencil.clone(), cell.clone()],
        )
    };
    for pattern in ["A", "T"] {
        let svg = svg_of(page(pattern));
        assert_eq!(
            svg.warnings,
            [SvgWarning::Rasterised {
                what: Rasterised::PatternedStencil,
                name: pattern.to_string(),
            }]
        );
        let (scene, k) = read_back(&svg);
        let [Node::Image { href, matrix, .. }] = &scene.nodes[..] else {
            panic!("one image: {:?}", scene.nodes)
        };
        let [low, far] = [[matrix[4], matrix[5]], [matrix[0], matrix[3]]];
        close(
            &[vec![low.map(|v| v / k)], vec![far.map(|v| v / k)]],
            &[vec![[10.0, 10.0]], vec![[40.0, 20.0]]],
            "the image's square",
        );
        let document = Document::open(page(pattern)).expect("it opens");
        let rendered = document.page(0).expect("a page").render(&RenderOptions {
            scale: 2.0,
            format: PixelFormat::Rgba8,
            transparent: true,
            region: Some(PixelRegion::new(20, 20, 80, 40)),
            ..RenderOptions::default()
        });
        assert!(rendered.data.iter().any(|byte| *byte != 0));
        let drawn = picture(href);
        assert_eq!((drawn.width, drawn.height), (80, 40));
        assert!(drawn.data == rendered.data, "{pattern}: the page's pixels");
    }
    let svg = svg_of(page("N"));
    assert_eq!(
        svg.warnings,
        [SvgWarning::Render(RenderWarning::UnsupportedPattern {
            name: "N".to_string(),
        })]
    );
    assert_eq!(read_back(&svg).0.nodes.len(), 0);
}

/// **An exact shading is a gradient**: an axial RGB ramp with `N` 1 and both
/// ends extended reads back as a linear gradient with the ramp's two colours
/// at 0 and 1 and its axis where the CTM puts it; a radial one whose first
/// circle is a point inside the second, as a radial gradient.
#[test]
fn an_exact_shading_reads_back_as_a_gradient() {
    let axial = "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [10 0 110 0] \
                 /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> \
                 /Extend [true true] >>";
    let radial = "<< /ShadingType 3 /ColorSpace /DeviceGray /Coords [5 5 0 0 0 40] \
                  /Function << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >> \
                  /Extend [true true] >>";
    let svg = svg_of(pdf(
        "q 0 0 100 50 re W n /A sh Q q 1 0 0 1 150 50 cm /R sh Q",
        200,
        100,
        "<< /Shading << /A 5 0 R /R 6 0 R >> >>",
        &[axial.to_string(), radial.to_string()],
    ));
    assert!(svg.warnings.is_empty(), "{:?}", svg.warnings);
    let (scene, k) = read_back(&svg);
    let nodes = paths(&scene);
    assert_eq!(nodes.len(), 2);

    let Node::Path { fill, clip, .. } = nodes[0] else {
        unreachable!()
    };
    assert!(clip.is_some(), "`sh` paints the clip");
    let Paint::Linear {
        from,
        to,
        matrix,
        stops,
        ..
    } = fill
    else {
        panic!("a linear gradient, not {fill:?}")
    };
    let map = |p: [f64; 2]| {
        [
            (matrix[0] * p[0] + matrix[2] * p[1] + matrix[4]) / k,
            (matrix[1] * p[0] + matrix[3] * p[1] + matrix[5]) / k,
        ]
    };
    close(
        &[vec![map(*from)], vec![map(*to)]],
        &[vec![[10.0, 100.0]], vec![[110.0, 100.0]]],
        "the axis",
    );
    let colours: Vec<(f64, [f64; 3])> = stops.iter().map(|s| (s.offset, s.colour.rgb)).collect();
    assert_eq!(
        colours,
        vec![(0.0, [1.0, 0.0, 0.0]), (1.0, [0.0, 0.0, 1.0])]
    );

    let Node::Path { fill, .. } = nodes[1] else {
        unreachable!()
    };
    let Paint::Radial {
        centre,
        radius,
        focus,
        matrix,
        stops,
        ..
    } = fill
    else {
        panic!("a radial gradient, not {fill:?}")
    };
    let map = |p: [f64; 2]| {
        [
            (matrix[0] * p[0] + matrix[2] * p[1] + matrix[4]) / k,
            (matrix[1] * p[0] + matrix[3] * p[1] + matrix[5]) / k,
        ]
    };
    close(
        &[vec![map(*centre)], vec![map(*focus)]],
        &[vec![[150.0, 50.0]], vec![[155.0, 45.0]]],
        "the circle's centre and the focus",
    );
    assert_eq!(*radius, 40.0);
    let colours: Vec<(f64, [f64; 3])> = stops.iter().map(|s| (s.offset, s.colour.rgb)).collect();
    assert_eq!(
        colours,
        vec![(0.0, [1.0, 1.0, 1.0]), (1.0, [0.0, 0.0, 0.0])]
    );
}

/// **What SVG cannot say is named, never dropped, and never written as an
/// element the reader refuses**: a soft mask whose `/TR` is a curve, a blend mode,
/// a knockout group, a mesh and a tiling pattern each produce their warning, the
/// three that are drawable are drawn as embedded pictures, and the markup holds no
/// `<pattern>` or `<filter>` — so the reader reports none of its own refusals.
#[test]
fn what_svg_cannot_say_is_named() {
    let mesh = stream(
        "/ShadingType 4 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8 \
         /BitsPerFlag 8 /Decode [0 200 0 100 0 1 0 1 0 1] /Filter /ASCIIHexDecode",
        "000a0aff0000 00640aff00ff 00326400ff00>",
    );
    let cell = stream(
        "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 \
         /Resources << >>",
        "0 0 1 rg 0 0 5 5 re f",
    );
    let mask_group = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 200 100] /Group << /S /Transparency /CS /DeviceGray >>",
        "0.5 g 0 0 200 100 re f",
    );
    let knockout = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 200 100] /Group << /S /Transparency /K true >>",
        "0 1 0 rg 1 1 5 5 re f",
    );
    let content = "/M sh\n\
                   /Pattern cs /P scn 120 10 40 40 re f\n\
                   q /Soft gs 1 0 0 rg 10 60 30 30 re f Q\n\
                   q /Mul gs 0 0 1 rg 50 60 30 30 re f Q\n\
                   /K Do";
    let resources = "<< /Shading << /M 5 0 R >> /Pattern << /P 6 0 R >> \
         /XObject << /K 8 0 R >> \
         /ExtGState << /Soft << /SMask << /S /Luminosity /G 7 0 R \
         /TR << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 2 >> >> >> \
         /Mul << /BM /Multiply >> >> >>";
    let svg = svg_of(pdf(
        content,
        200,
        100,
        resources,
        &[mesh, cell, mask_group, knockout],
    ));
    // Each names what it touched (ruling 10): the shading and the pattern by
    // resource name, the mask by its `/G` group's reference — object 7 — and
    // the knockout group by the form's resource name. The blend mode names
    // the mode, because a device is handed the state a `gs` made and never
    // the `gs`.
    for expected in [
        SvgWarning::Rasterised {
            what: Rasterised::Shading,
            name: "M".to_string(),
        },
        SvgWarning::Rasterised {
            what: Rasterised::TilingPattern,
            name: "P".to_string(),
        },
        SvgWarning::SoftMaskRasterised {
            group: Some(tinker_pdf::ObjRef { num: 7, gen: 0 }),
        },
        SvgWarning::BlendModeRefused { mode: "Multiply" },
        SvgWarning::KnockoutRefused {
            form: "K".to_string(),
        },
    ] {
        assert!(
            svg.warnings.contains(&expected),
            "{expected:?} is named: {:?}",
            svg.warnings
        );
    }
    for element in ["<pattern", "<filter", "<feBlend"] {
        assert!(!svg.markup.contains(element), "no {element} is written");
    }
    let (scene, _) = read_back(&svg);
    assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
    let images: Vec<&Node> = scene
        .nodes
        .iter()
        .filter(|node| matches!(node, Node::Image { .. }))
        .collect();
    assert_eq!(
        images.len(),
        2,
        "the mesh and the tiling pattern, as pixels"
    );
    // The mesh was drawn, not left transparent: its picture has ink.
    let Node::Image { href, .. } = images[0] else {
        unreachable!()
    };
    let mesh = picture(href);
    assert!(
        mesh.data.chunks_exact(4).filter(|p| p[3] == 255).count() > 100,
        "the rasterised mesh is opaque where it paints"
    );
}

// ---- soft masks -----------------------------------------------------------------

/// The size of a masked page in points.
const MASKED: (u32, u32) = (120, 90);

/// What a masked page draws with: the resources beside its `/ExtGState`, and the
/// objects from 5 on: a font (5 to 7), an image of nine colours, a form that is a
/// group of two squares one over the other, a tiling pattern and an axial shading.
const MASK_RESOURCES: &str = "/Font << /F0 5 0 R >> /XObject << /Im 8 0 R /Pair 9 0 R >> \
     /Pattern << /Dots 10 0 R >> /Shading << /Ramp 11 0 R >>";

/// The first object a mask's group may be.
const FIRST_MASK: usize = 12;

fn masked_objects() -> Vec<Vec<u8>> {
    let mut objects = curvy_font_objects();
    let form = |dict: &str, content: &str| stream(dict, content).into_bytes();
    objects.push(form(
        "/Type /XObject /Subtype /Image /Width 3 /Height 3 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8 /Filter /ASCIIHexDecode",
        "ff0000 00ff00 0000ff ffff00 ffffff 000000 00ffff ff00ff 808080>",
    ));
    objects.push(form(
        "/Type /XObject /Subtype /Form /BBox [0 0 120 90] /Group << /S /Transparency >>",
        "0.9 0.2 0.1 rg 20 20 40 40 re f 0.1 0.3 0.8 rg 40 30 50 45 re f",
    ));
    objects.push(form(
        "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 12 12] /XStep 12 /YStep 12 \
         /Resources << >>",
        "0.8 g 0 0 7 7 re f 0.2 g 7 7 5 5 re f",
    ));
    objects.push(
        b"<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 120 0] /Extend [true true] \
          /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >>"
            .to_vec(),
    );
    assert_eq!(objects.len() + 5, FIRST_MASK);
    objects
}

/// A mask on the page: the entries of its `/SMask` beside its group, what the group
/// draws, and the space it is drawn in, which `/BC` is a colour of.
struct PageMask {
    entries: &'static str,
    content: &'static str,
    space: &'static str,
}

/// A mask whose group is of red, green and blue.
fn mask(entries: &'static str, content: &'static str) -> PageMask {
    PageMask {
        entries,
        content,
        space: "/DeviceRGB",
    }
}

/// A page whose content sets `masks` as `/M0`, `/M1` and so on, each drawn over the
/// box of a group as large as the page less five points, in the page's resources.
fn masked_page(entries: &str, content: &str, masks: &[PageMask]) -> Vec<u8> {
    let states: String = masks
        .iter()
        .enumerate()
        .map(|(i, mask)| {
            let group = FIRST_MASK + i;
            let entries = mask.entries;
            format!("/M{i} << /SMask << /Type /Mask {entries} /G {group} 0 R >> >> ")
        })
        .collect();
    let states = format!(
        "/ExtGState << {states} /None << /SMask /None >> /Half << /ca 0.5 /CA 0.5 >> \
         /Mul << /BM /Multiply >> >>"
    );
    let (width, height) = MASKED;
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents 4 0 R \
             /Resources << {MASK_RESOURCES} {states} >> {entries} >>"
        )
        .into_bytes(),
        stream("", content).into_bytes(),
    ];
    objects.extend(masked_objects());
    for mask in masks {
        let group = stream(
            &format!(
                "/Type /XObject /Subtype /Form /BBox [5 5 115 85] \
                 /Group << /S /Transparency /CS {} >> \
                 /Resources << {MASK_RESOURCES} {states} >>",
                mask.space
            ),
            mask.content,
        );
        objects.push(group.into_bytes());
    }
    raw_pdf(&objects)
}

/// What stands under a mask here: two fills one over the other, a line, a picture
/// and text, all of which reach past the mask's box.
const UNDER: &str = "0.85 0.1 0.1 rg 0 0 70 60 re f 0.1 0.2 0.8 rg 40 30 80 60 re f \
     0 0.5 0.2 RG 6 w 0 88 m 120 40 l S q 30 0 0 30 80 5 cm /Im Do Q \
     0 g BT /F0 26 Tf 8 62 Td (afg) Tj ET";

/// Greys and colours that a mask is made of, some half open.
const VALUES: &str = "0.25 g 0 0 40 90 re f 0.6 g 30 0 40 90 re f 1 0.4 0 rg 60 20 30 70 re f \
     /Half gs 0 0.7 1 rg 20 10 90 30 re f";

const LUMINOSITY: &str = "/S /Luminosity";
const ALPHA: &str = "/S /Alpha";

/// How far a page written as SVG and read back may be from the page, in the levels
/// of a channel of 256: at any pixel but those that one in [`EDGES`] is, and at
/// those, which are where a shape's edge falls in a pixel by coordinates that were
/// written to four places and read in units of a ninety-sixth of an inch.
const APART: u8 = 2;
const EDGES: usize = 400;
const AT_AN_EDGE: u8 = 8;

/// A page beside the same page written as SVG and opened as a document of its own,
/// through this repository's reader: both at two pixels a point.
fn there_and_back(bytes: Vec<u8>) -> (Svg, Bitmap, Bitmap) {
    let document = Document::open(bytes).expect("it opens");
    let page = document.page(0).expect("a page");
    let options = RenderOptions {
        scale: 2.0,
        ..RenderOptions::default()
    };
    let drawn = page.render(&options);
    assert!(drawn.warnings.is_empty(), "{:?}", drawn.warnings);
    let svg = page.to_svg(&SvgOptions::default());
    let again = Document::open(svg.markup.clone().into_bytes()).expect("the SVG opens");
    let read = again.page(0).expect("its page").render(&options);
    assert_eq!((read.width, read.height), (drawn.width, drawn.height));
    assert!(read.warnings.is_empty(), "{:?}", read.warnings);
    (svg, drawn, read)
}

/// Holds the page to within the tolerance of itself written as SVG.
#[track_caller]
fn is_the_page(what: &str, bytes: Vec<u8>) -> Svg {
    let (svg, drawn, read) = there_and_back(bytes);
    let off: Vec<u8> = drawn
        .data
        .chunks_exact(drawn.components())
        .zip(read.data.chunks_exact(read.components()))
        .map(|(a, b)| {
            a.iter()
                .zip(b)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0)
        })
        .collect();
    let edges = off.iter().filter(|off| **off > APART).count();
    let worst = off.iter().copied().max().unwrap_or(0);
    assert!(
        edges * EDGES <= off.len() && worst <= AT_AN_EDGE,
        "{what}: {edges} of {} pixels are past {APART}, the worst by {worst}",
        off.len()
    );
    svg
}

/// **A page with a soft mask, written as SVG and opened again through the in-tree
/// reader, renders within the stated tolerance of the page**: by luminosity and by
/// alpha, with a backdrop, with a transfer function, set under a transform, in a
/// form, on a group, in another mask, on a turned page; and nothing of it is named as
/// said in another way but where the mask is no mean of what its group paints.
#[test]
fn masked_pages_re_opened_render_within_the_tolerance_of_the_page() {
    let under = format!("/M0 gs {UNDER}");
    let one = |entries, content| vec![mask(entries, content)];
    let exact: Vec<(&str, &str, String, Vec<PageMask>)> = vec![
        ("luminosity", "", under.clone(), one(LUMINOSITY, VALUES)),
        (
            "a backdrop",
            "",
            under.clone(),
            one("/S /Luminosity /BC [0.7 0.5 0.9]", VALUES),
        ),
        (
            "a backdrop, inverted",
            "",
            under.clone(),
            one(
                "/S /Luminosity /BC [0.2 0.3 0.1] \
                 /TR << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>",
                VALUES,
            ),
        ),
        ("alpha", "", under.clone(), one(ALPHA, VALUES)),
        (
            "alpha, inverted",
            "",
            under.clone(),
            one(
                "/S /Alpha /TR << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>",
                VALUES,
            ),
        ),
        (
            "part of a straight line",
            "",
            under.clone(),
            one(
                "/S /Luminosity /TR << /FunctionType 2 /Domain [0 1] /C0 [0.2] /C1 [0.7] /N 1 >>",
                VALUES,
            ),
        ),
        (
            "a picture, a ramp, a pattern and text in it",
            "",
            under.clone(),
            one(
                LUMINOSITY,
                "q 0 45 120 45 re W n /Ramp sh Q q 40 0 0 40 5 5 cm /Im Do Q \
                 /Pattern cs /Dots scn 50 5 40 38 re f 1 g BT /F0 40 Tf 85 10 Td (g) Tj ET",
            ),
        ),
        (
            "the same by its alpha",
            "",
            under.clone(),
            one(
                ALPHA,
                "/Half gs q 40 0 0 40 5 5 cm /Im Do Q /Pattern cs /Dots scn 50 5 40 38 re f \
                 1 g BT /F0 40 Tf 60 45 Td (g) Tj ET /Pair Do",
            ),
        ),
        (
            "clips, one in another, inside and out",
            "",
            format!("10 10 90 60 re W n 30 0 60 90 re W n {under}"),
            one(
                LUMINOSITY,
                "0 20 120 50 re W* n 40 0 60 90 re W n 0.8 g 0 0 120 90 re f 0.3 g 50 30 9 9 re f",
            ),
        ),
        (
            "set where the page is turned and drawn under where it isn't",
            "",
            format!("q 0.8 0.3 -0.3 0.8 30 0 cm /M0 gs 1.2 0 0 1.2 -9 4 cm {UNDER} Q 0.5 g 0 0 9 9 re f"),
            one(LUMINOSITY, VALUES),
        ),
        (
            "put back by a restore and taken off by /None",
            "",
            format!("q {under} Q 0 0.6 0.6 rg 90 60 25 25 re f /M0 gs /None gs 5 70 20 15 re f"),
            one(LUMINOSITY, VALUES),
        ),
        (
            "on a group, whose squares meet",
            "",
            "/M0 gs /Half gs /Pair Do 0 g 100 0 20 90 re f".to_owned(),
            one(LUMINOSITY, VALUES),
        ),
        (
            "one mask in another, and a third after it",
            "",
            format!("/M0 gs {UNDER} /M2 gs 0 1 0 rg 60 0 60 50 re f"),
            vec![
                mask(LUMINOSITY, "0.4 g 0 0 60 90 re f /M1 gs 1 g 40 0 80 90 re f"),
                mask(LUMINOSITY, "/Ramp sh"),
                mask(ALPHA, "/Half gs 60 10 40 40 re f"),
            ],
        ),
        (
            "a backdrop of ink",
            "",
            under.clone(),
            vec![PageMask {
                entries: "/S /Luminosity /BC [0.1 0.6 0 0.2]",
                content: "0.2 0 0.7 0.1 k 30 0 60 90 re f 0 0 0 0 k 50 20 50 30 re f",
                space: "/DeviceCMYK",
            }],
        ),
        (
            "a backdrop of grey",
            "",
            under.clone(),
            vec![PageMask {
                entries: "/S /Luminosity /BC [0.4]",
                content: VALUES,
                space: "/DeviceGray",
            }],
        ),
        (
            "a turned page of units of a point and a half",
            "/Rotate 90 /UserUnit 1.5 /CropBox [10 5 110 80]",
            under.clone(),
            one("/S /Luminosity /BC [0.3 0.3 0.3]", VALUES),
        ),
        (
            "a mask that is nowhere on the page",
            "",
            format!("1 0 0 1 500 0 cm /M0 gs 1 0 0 1 -500 0 cm {UNDER}"),
            one(LUMINOSITY, VALUES),
        ),
    ];
    for (what, entries, content, masks) in &exact {
        let svg = is_the_page(what, masked_page(entries, content, masks));
        assert!(svg.markup.contains("<mask "), "{what}");
        let named: Vec<&SvgWarning> = svg
            .warnings
            .iter()
            .filter(|warning| {
                let pattern = Rasterised::TilingPattern;
                !matches!(warning, SvgWarning::Rasterised { what, .. } if *what == pattern)
            })
            .collect();
        assert!(named.is_empty(), "{what}: {named:?}");
    }

    // Where a value is no mean of what is painted, the mask is its values.
    let group = Some(tinker_pdf::ObjRef {
        num: FIRST_MASK as u32,
        gen: 0,
    });
    for (what, mask) in [
        (
            "a curve",
            mask(
                "/S /Luminosity /TR << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 2.2 >>",
                VALUES,
            ),
        ),
        (
            "a curve over the alpha",
            mask(
                "/S /Alpha /TR << /FunctionType 2 /Domain [0 1] /C0 [0.1] /C1 [0.9] /N 3 >>",
                VALUES,
            ),
        ),
        (
            "a blend mode",
            mask(
                LUMINOSITY,
                "0.6 g 0 0 70 90 re f /Mul gs 0.7 0.2 0.9 rg 30 0 80 90 re f",
            ),
        ),
    ] {
        let svg = is_the_page(what, masked_page("", &under, &[mask]));
        let named = SvgWarning::SoftMaskRasterised { group };
        assert_eq!(svg.warnings, [named], "{what}");
        assert_eq!(svg.markup.matches("<image ").count(), 2, "{what}");
    }
}

/// An SVG whose clip is several shapes, one over another and one cut by a clip of its
/// own (SVG 1.1 §14.3.5), is the page it opens as when that is written as SVG again.
#[test]
fn a_clip_of_several_shapes_is_written_and_read_back() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="120">
      <clipPath id="left"><circle cx="30" cy="100" r="40"/></clipPath>
      <clipPath id="c">
        <path d="M0 0H96V96H0ZM32 32H64V64H32Z" clip-rule="evenodd"/>
        <circle cx="90" cy="70" r="36"/>
        <rect y="100" width="160" height="20" clip-path="url(#left)"/>
      </clipPath>
      <g clip-path="url(#c)"><rect width="160" height="120" fill="#c22"/>
        <rect x="40" y="10" width="90" height="105" fill="#22c" opacity="0.5"/></g></svg>"##;
    let written = is_the_page("a clip of several shapes", svg.as_bytes().to_vec());
    assert_eq!(written.warnings, []);
    assert!(written.markup.contains("<mask "), "no one outline is it");
}

/// A mask that is set again is written once, elements that lie apart share a `<g>`
/// that names it, and two that meet have one each, since each is masked by itself.
#[test]
fn a_mask_is_written_once_and_named_for_what_lies_apart() {
    let mask = || mask(LUMINOSITY, VALUES);
    let count = |svg: &Svg, what: &str| svg.markup.matches(what).count();
    let mut content = String::new();
    for i in 0..40 {
        let (x, y) = (i % 10 * 12, i / 10 * 20);
        content.push_str(&format!("q /M0 gs 0.{} g {x} {y} 10 18 re f Q\n", i % 9));
    }
    let svg = is_the_page("forty squares", masked_page("", &content, &[mask()]));
    assert_eq!(count(&svg, "<mask "), 1);
    assert_eq!(count(&svg, "<g mask="), 1);
    let over = "/M0 gs 1 0 0 rg 10 10 50 50 re f 0 0 1 rg 40 40 50 40 re f 0 g 95 5 9 9 re f";
    let svg = is_the_page("two that meet", masked_page("", over, &[mask()]));
    assert_eq!((count(&svg, "<mask "), count(&svg, "<g mask=")), (1, 2));
    // The same group by another transform is another mask, and one that nothing is
    // drawn under is not written.
    let moved = "q /M0 gs 0 0 40 40 re f Q q 1 0 0 1 30 0 cm /M0 gs 0 50 40 40 re f Q \
         /M1 gs /None gs 90 0 9 9 re f";
    let svg = is_the_page("two places", masked_page("", moved, &[mask(), mask()]));
    assert_eq!(count(&svg, "<mask "), 2);
}

/// **A reader draws a mask for each element that names it**, so a page that comes to
/// more than this repository's reads has the rest of its references to a picture of
/// the mask; and a mask whose content is a page's worth by itself is a picture from
/// the first. Either way the file is one the reader takes.
#[test]
fn a_mask_named_often_stops_being_expanded() {
    // Six hundred squares to a fill, five segments to each, ten times over.
    let mut ragged = String::new();
    for grey in 0..10 {
        ragged.push_str(&format!("0.{grey} g\n"));
        for i in 0..600 {
            let (x, y) = ((i * 37 + grey * 5) % 113, (i * 53 + grey * 7) % 83);
            ragged.push_str(&format!("{x} {y} 3 2 re\n"));
        }
        ragged.push_str("f\n");
    }
    let ragged: &'static str = Box::leak(ragged.into_boxed_str());
    // Each square meets the one before it.
    let squares: String = (0..20)
        .map(|i| format!("0.{} g {} {} 30 30 re f\n", i % 9, i * 7 % 90, i * 5 % 60))
        .collect();
    let content = format!("/M0 gs\n{squares}");
    let mask_of_many = mask(LUMINOSITY, ragged);
    let svg = is_the_page("named often", masked_page("", &content, &[mask_of_many]));
    assert_eq!(
        svg.markup.matches("<mask ").count(),
        2,
        "of vectors, and a picture"
    );
    let rasterised = |svg: &Svg| {
        let is = |warning: &&SvgWarning| matches!(warning, SvgWarning::SoftMaskRasterised { .. });
        svg.warnings.iter().filter(is).count()
    };
    assert_eq!(rasterised(&svg), 1);

    // More calls than are kept, so that it is drawn as they come.
    let long: String = (0..9_000)
        .map(|i| {
            format!(
                "0.{} g {} {} 5 5 re f\n",
                i % 9 + 1,
                i * 37 % 113,
                i * 53 % 83
            )
        })
        .collect();
    let long: &'static str = Box::leak(long.into_boxed_str());
    let longer = mask("/S /Luminosity /BC [0.5 0.5 0.5]", long);
    let page = masked_page("", &format!("/M0 gs {UNDER}"), &[longer]);
    let svg = is_the_page("nine thousand squares", page);
    assert_eq!(svg.markup.matches("<mask ").count(), 1);
    assert_eq!(rasterised(&svg), 1);
}

/// The calls that a page's masks are kept as are bounded by the bytes they hold,
/// whether or not anything is drawn under a mask: one set past that is drawn as it
/// comes, so what its content would state is a picture, and is right.
#[test]
fn masks_past_what_is_kept_are_pictures() {
    let squares: String = (0..20_000)
        .map(|i| format!("{} {} 1 1 re\n", i * 37 % 113, i * 53 % 83))
        .collect();
    let squares: &'static str = Box::leak((squares + "f").into_boxed_str());
    // Each time by another transform, so that each is a mask of its own.
    let set: String = (0..13)
        .map(|i| format!("q 1 0 0 1 {i} 0 cm /M0 gs Q\n"))
        .collect();
    let masks = || [mask(LUMINOSITY, squares), mask(LUMINOSITY, VALUES)];
    let group = |num| SvgWarning::SoftMaskRasterised {
        group: Some(tinker_pdf::ObjRef { num, gen: 0 }),
    };
    let svg = is_the_page(
        "past what is kept",
        masked_page("", &format!("{set}/M1 gs {UNDER}"), &masks()),
    );
    let own = u32::try_from(FIRST_MASK + 1).expect("an object's number");
    assert!(svg.warnings.contains(&group(own)), "{:?}", svg.warnings);
    // Before that it is what draws it, and those nothing is under are nothing.
    let svg = is_the_page(
        "within it",
        masked_page("", &format!("/M0 gs /M1 gs {UNDER}"), &masks()),
    );
    assert_eq!(svg.warnings, []);
}

/// A budget that ends in a mask, or among what it masks, leaves a document the reader
/// takes, with all it says of itself.
#[test]
fn a_budget_that_ends_in_a_mask_leaves_a_whole_document() {
    let bytes = masked_page("", &format!("/M0 gs {UNDER}"), &[mask(LUMINOSITY, VALUES)]);
    let document = Document::open(bytes).expect("it opens");
    let page = document.page(0).expect("a page");
    let whole = page.to_svg(&SvgOptions::default()).markup.len();
    for limit in (0..whole).step_by(97) {
        let mut options = SvgOptions::default();
        options.max_bytes = limit;
        let svg = page.to_svg(&options);
        assert!(
            svg.warnings.contains(&SvgWarning::Truncated { limit }) || svg.markup.len() == whole
        );
        read_back(&svg);
    }
}

/// **A knockout group that is an annotation's appearance is named by its annotation**
/// (12.5.5), which no resource name invokes, and a form its appearance paints by the
/// name that does: from the page's list, one recorded for a usage, which is written the
/// direct way, and where `/NoZoom` keeps the appearance to be placed.
#[test]
fn a_knockout_appearance_is_named_by_its_annotation() {
    for flags in [4, 12] {
        let objects = [
            "<< /Type /Annot /Subtype /Square /Rect [10 10 50 50] /F 4 /AP << /N 7 0 R >> >>"
                .to_string(),
            format!(
                "<< /Type /Annot /Subtype /Square /Rect [60 10 90 50] /F {flags} \
                 /AP << /N 8 0 R >> >>"
            ),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 40 40] \
                 /Group << /S /Transparency /I true >>",
                "1 0 0 rg 0 0 40 40 re f",
            ),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 40 40] \
                 /Group << /S /Transparency /K true >> /Resources << /XObject << /In 9 0 R >> >>",
                "0 1 0 rg 0 0 40 40 re f /In Do",
            ),
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 40 40] \
                 /Group << /S /Transparency /K true >>",
                "0 0 1 rg 10 10 20 20 re f",
            ),
        ];
        let file = pdf("", 100, 60, "<< >> /Annots [5 0 R 6 0 R]", &objects);
        let document = Document::open(file).expect("it opens");
        let page = document.page(0).expect("a page");
        let options = SvgOptions::default();
        for svg in [
            page.to_svg(&options),
            page.display_list_for(Some(tinker_pdf::Usage::View))
                .to_svg(&options),
        ] {
            assert_eq!(
                svg.warnings,
                [
                    SvgWarning::AppearanceKnockoutRefused { annotation: 1 },
                    SvgWarning::KnockoutRefused {
                        form: "In".to_string()
                    },
                ],
                "/F {flags}"
            );
        }
    }
}

/// A page's SVG is the same bytes every time, and the same whether the page
/// is written directly or from a display list recorded earlier.
#[test]
fn the_output_is_deterministic_and_the_list_writes_the_same() {
    let content = "1 0 0 rg 10 20 30 40 re f 0.3 w 0 0 1 RG 5 5 m 150 95 l S";
    let document = Document::open(pdf(content, 200, 100, "<< >>", &[])).expect("opens");
    let page = document.page(0).expect("a page");
    let direct = page.to_svg(&SvgOptions::default());
    assert_eq!(direct, page.to_svg(&SvgOptions::default()));
    assert_eq!(direct, page.display_list().to_svg(&SvgOptions::default()));
    assert!(direct
        .markup
        .starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg "));
    assert!(direct
        .markup
        .contains("width=\"200pt\" height=\"100pt\" viewBox=\"0 0 200 100\""));
}

/// **A point that is not finite is dropped, as the renderer drops it** — the
/// rasterizer's path builder discards a verb with a non-finite point and
/// keeps the rest — rather than written as `0`, which made it a spurious
/// corner at the origin. So a clip whose every point overflows installs no
/// clip, as on a render, instead of a clip of no area that hides everything;
/// and a fill with one overflowing vertex is the fill without it.
#[test]
fn a_point_that_is_not_finite_is_dropped_as_the_renderer_drops_it() {
    let content = "q 10 0 0 10 0 0 cm 1e308 1e308 m 1e308 0 l 0 1e308 l W n \
                   1 0 0 rg 0 0 5 5 re f Q\n\
                   q 10 0 0 10 0 0 cm 0 0 1 rg 6 1 m 1e308 1 l 8 1 l 8 3 l h f Q";
    let bytes = pdf(content, 100, 100, "<< >>", &[]);
    let document = Document::open(bytes).expect("it opens");
    let page = document.page(0).expect("a page");
    let bitmap = page.render(&tinker_pdf::RenderOptions::default());
    let red = bitmap
        .data
        .chunks_exact(3)
        .filter(|p| *p == [255, 0, 0])
        .count();
    assert_eq!(
        red, 2_500,
        "the renderer installs no clip: the square paints"
    );

    let svg = page.to_svg(&SvgOptions::default());
    assert!(
        !svg.markup.contains("<clipPath"),
        "no clip, as on the render: {}",
        svg.markup
    );
    let (scene, k) = read_back(&svg);
    let nodes = paths(&scene);
    assert_eq!(nodes.len(), 2);
    let Node::Path { clip, fill, .. } = nodes[0] else {
        unreachable!()
    };
    assert!(clip.is_none(), "the red square is unclipped");
    assert_eq!(solid(fill), [1.0, 0.0, 0.0]);
    let Node::Path { outline, .. } = nodes[1] else {
        unreachable!()
    };
    // (60, 10), then the overflowing vertex dropped, then (80, 10), (80, 30)
    // and back: y' = 100 - y.
    assert_eq!(kinds(&outline.segments), "MLLZ");
    close(
        &points(&outline.segments, k),
        &[
            vec![[60.0, 90.0]],
            vec![[80.0, 90.0]],
            vec![[80.0, 70.0]],
            vec![],
        ],
        "the blue triangle, without a corner at the origin",
    );
}

/// Deterministic noise, `count` bytes of it, as the hex an `ASCIIHexDecode`
/// stream carries — samples no PNG filter can predict, so a picture of them
/// is as large as its pixels.
fn noise_hex(count: usize, seed: u64) -> String {
    let mut state = seed | 1;
    let mut out = String::with_capacity(count * 2 + 1);
    for _ in 0..count {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push_str(&format!("{:02x}", state as u8));
    }
    out.push('>');
    out
}

/// An RGB image XObject of `side` x `side` noisy samples.
fn noisy_image(side: u32, seed: u64) -> String {
    stream(
        &format!(
            "/Type /XObject /Subtype /Image /Width {side} /Height {side} \
             /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode"
        ),
        &noise_hex((side * side * 3) as usize, seed),
    )
}

/// **A picture drawn again is written once.** The review's case, scaled down:
/// one 64 x 64 image of noise drawn four hundred times wrote four hundred
/// copies of its PNG, so the markup grew with the operator count times the
/// image. Now it is one `<image>` in `<defs>` and four hundred `<use>`s, each
/// read back where its `cm` puts it with the image's own samples.
#[test]
fn a_picture_drawn_again_is_written_once() {
    let mut content = String::new();
    for index in 0..400u32 {
        let (x, y) = (index % 20 * 10, index / 20 * 5);
        content.push_str(&format!("q 8 0 0 4 {x} {y} cm /Im0 Do Q\n"));
    }
    let svg = svg_of(pdf(
        &content,
        200,
        100,
        "<< /XObject << /Im0 5 0 R >> >>",
        &[noisy_image(64, 7)],
    ));
    assert!(svg.warnings.is_empty(), "{:?}", svg.warnings);
    assert_eq!(
        svg.markup.matches("data:image/png").count(),
        1,
        "one copy of the picture"
    );
    assert_eq!(svg.markup.matches("<use ").count(), 400, "one use per draw");
    // One 64 x 64 RGBA PNG of noise is 16 640 bytes before base64, so four
    // hundred of them were 8.9 MB; one and four hundred references are not
    // a tenth of one of those megabytes.
    assert!(
        svg.markup.len() < 100_000,
        "{} bytes of markup",
        svg.markup.len()
    );

    let (scene, k) = read_back(&svg);
    assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
    let images: Vec<&Node> = scene
        .nodes
        .iter()
        .filter(|node| matches!(node, Node::Image { .. }))
        .collect();
    assert_eq!(images.len(), 400, "every draw reads back as the image");
    for (index, node) in images.iter().enumerate() {
        let Node::Image { matrix, href, .. } = node else {
            unreachable!()
        };
        let (x, y) = ((index % 20 * 10) as f64, (index / 20 * 5) as f64);
        let place = |u: f64, v: f64| {
            [
                (matrix[0] * u + matrix[2] * v + matrix[4]) / k,
                (matrix[1] * u + matrix[3] * v + matrix[5]) / k,
            ]
        };
        // The unit square's top edge is PDF's y + 4, which is y' = 96 - y.
        close(
            &[vec![place(0.0, 0.0)], vec![place(1.0, 1.0)]],
            &[vec![[x, 96.0 - y]], vec![[x + 8.0, 100.0 - y]]],
            &format!("draw {index}'s corners"),
        );
        if index == 0 {
            let bitmap = picture(href);
            assert_eq!((bitmap.width, bitmap.height), (64, 64));
            let hex = noise_hex(64 * 64 * 3, 7);
            let rgb: String = bitmap
                .data
                .chunks_exact(4)
                .flat_map(|p| p[..3].to_vec())
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(rgb + ">", hex, "the samples, exactly");
        }
    }
}

/// **Small pictures are written in place, and so is any picture once the
/// reader's budget of references is spent**, so a file this writes is never
/// one `tinker-pdf-svg` refuses for its `<use>`s: a 2 x 2 image drawn three
/// times is three `<image>`s, and a 32 x 32 one drawn 4 100 times is 4 096
/// references and four copies.
#[test]
fn references_stop_where_the_reader_s_budget_does() {
    let tiny = stream(
        "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray \
         /BitsPerComponent 8 /Filter /ASCIIHexDecode",
        "00ff00ff>",
    );
    let svg = svg_of(pdf(
        "q 5 0 0 5 0 0 cm /T Do Q q 5 0 0 5 10 0 cm /T Do Q q 5 0 0 5 20 0 cm /T Do Q",
        100,
        100,
        "<< /XObject << /T 5 0 R >> >>",
        &[tiny],
    ));
    assert_eq!(svg.markup.matches("data:image/png").count(), 3);
    assert_eq!(svg.markup.matches("<use ").count(), 0);

    let budget = tinker_pdf_svg::Limits::DEFAULT.max_uses;
    let mut content = String::new();
    for index in 0..budget + 4 {
        content.push_str(&format!("q 1 0 0 1 {} 0 cm /N Do Q\n", index % 90));
    }
    let svg = svg_of(pdf(
        &content,
        100,
        100,
        "<< /XObject << /N 5 0 R >> >>",
        &[noisy_image(32, 11)],
    ));
    assert_eq!(svg.markup.matches("<use ").count(), budget);
    assert_eq!(
        svg.markup.matches("data:image/png").count(),
        1 + 4,
        "the definition, and the four draws past the budget in place"
    );
    let (scene, _) = read_back(&svg);
    assert_eq!(
        scene
            .nodes
            .iter()
            .filter(|node| matches!(node, Node::Image { .. }))
            .count(),
        budget + 4,
        "and the reader takes every one"
    );
}

/// **A rasterised paint drawn again is written once**: a radial shading no
/// gradient can state (`/Extend [false false]`), painted by `sh` three times
/// under the same clip, is one raster and three references to it.
#[test]
fn a_raster_drawn_again_is_written_once() {
    let radial = "<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [50 50 0 50 50 50] \
                  /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> \
                  /Extend [false false] >>";
    let svg = svg_of(pdf(
        "/S sh /S sh /S sh",
        100,
        100,
        "<< /Shading << /S 5 0 R >> >>",
        &[radial.to_string()],
    ));
    assert_eq!(
        svg.warnings,
        vec![SvgWarning::Rasterised {
            what: Rasterised::Shading,
            name: "S".to_string(),
        }]
    );
    assert_eq!(svg.markup.matches("data:image/png").count(), 1);
    assert_eq!(svg.markup.matches("<use ").count(), 3);
    let (scene, k) = read_back(&svg);
    let images: Vec<&Node> = scene
        .nodes
        .iter()
        .filter(|node| matches!(node, Node::Image { .. }))
        .collect();
    assert_eq!(images.len(), 3);
    // Each covers the page: the raster's rectangle is the clip's, which is
    // the page's.
    for node in images {
        let Node::Image { matrix, .. } = node else {
            unreachable!()
        };
        let far = [
            (matrix[0] + matrix[2] + matrix[4]) / k,
            (matrix[1] + matrix[3] + matrix[5]) / k,
        ];
        close(
            &[vec![[matrix[4] / k, matrix[5] / k]], vec![far]],
            &[vec![[0.0, 0.0]], vec![[100.0, 100.0]]],
            "the raster's corners",
        );
    }
}

/// **The markup has a budget, and a page past it is cut short and says so.**
/// Three thousand filled squares under a budget of 4 KiB: what fits is
/// written, the rest is not, the warning names the budget, and the document
/// is still one the reader takes whole. The replay stops where the budget
/// did — the image name the page ends on, which names nothing, is never
/// reached. The default budget is the cap, and a caller can lower it but not
/// raise it.
#[test]
fn markup_past_its_budget_is_cut_short_and_says_so() {
    assert_eq!(SvgOptions::default().max_bytes, tinker_pdf::MAX_SVG_BYTES);
    let mut content = String::new();
    for index in 0..3_000u32 {
        content.push_str(&format!(
            "0 0 1 rg {} {} 1 1 re f\n",
            index % 100,
            index / 100
        ));
    }
    content.push_str("/Nope Do\n");
    let document = Document::open(pdf(&content, 100, 100, "<< >>", &[])).expect("it opens");
    let page = document.page(0).expect("a page");
    let whole = page.to_svg(&SvgOptions::default());
    assert_eq!(
        whole.warnings,
        vec![SvgWarning::Render(RenderWarning::UnsupportedImage {
            codec: "Nope".to_string()
        })],
        "the whole page reaches its last operator"
    );
    assert_eq!(whole.markup.matches("<path ").count(), 3_000 + 1);

    let mut options = SvgOptions::default();
    options.max_bytes = 4_096;
    let cut = page.to_svg(&options);
    assert_eq!(
        cut.warnings,
        vec![SvgWarning::Truncated { limit: 4_096 }],
        "named once, with the budget, and nothing after it was replayed"
    );
    let drawn = cut.markup.matches("<path ").count();
    assert!(
        drawn > 10 && drawn < 3_000,
        "what fitted was written: {drawn} squares"
    );
    // Not a byte short of the budget's worth either: one more square would
    // not have fitted. Every square here is one `<path>` of the same length
    // give or take a digit, so the cut is within one of them of the budget.
    assert!(
        cut.markup.len() + 80 > 4_096,
        "the budget was spent, not abandoned early: {} bytes",
        cut.markup.len()
    );
    // The budget counts the elements; the root, `<defs>`' tags and the
    // closing tags are the few hundred bytes outside it.
    assert!(
        cut.markup.len() <= 4_096 + 400,
        "{} bytes",
        cut.markup.len()
    );
    assert!(
        whole
            .markup
            .starts_with(&cut.markup[..cut.markup.len() - "</svg>\n".len()]),
        "and what was written is the start of the whole document"
    );
    let (scene, _) = read_back(&cut);
    assert_eq!(paths(&scene).len(), drawn);

    // A budget above the cap is read as the cap.
    let mut options = SvgOptions::default();
    options.max_bytes = usize::MAX;
    assert_eq!(page.to_svg(&options), whole);
}

/// **The writer never panics on a hostile page.** Deterministically mutated
/// versions of every page above — bytes flipped, runs deleted, numbers
/// replaced with enormous and non-finite ones — written as SVG; each result
/// must be a document the reader accepts or the writer's own output, and no
/// call may panic (ruling 1). The `render_page` fuzz target writes every page
/// it reaches as SVG too, so the same property runs there without a seed
/// budget.
#[test]
fn a_hostile_page_never_panics_the_writer() {
    let pages: Vec<Vec<u8>> = vec![
        pdf(
            "1 0 0 rg 10 20 30 40 re f q 5 5 50 50 re W n 0 0 1 RG 2 w [3 1] 0 d 0 0 m 99 99 l S Q",
            200,
            100,
            "<< >>",
            &[],
        ),
        pdf(
            "q 1e300 0 0 1e300 0 0 cm /A sh Q /Pattern cs /P scn 0 0 10 10 re f",
            50,
            50,
            "<< /Shading << /A 5 0 R >> /Pattern << /P 6 0 R >> >>",
            &[
                "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 0 0] \
                 /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >>"
                    .to_string(),
                stream(
                    "/PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 0 0] /XStep 0 /YStep 0",
                    "0 0 1 1 re f",
                ),
            ],
        ),
    ];
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut written = 0usize;
    for page in &pages {
        for _ in 0..60 {
            let mut bytes = page.clone();
            for _ in 0..1 + next() % 6 {
                let at = (next() as usize) % bytes.len().max(1);
                match next() % 4 {
                    0 => bytes[at] ^= 1 << (next() % 8),
                    1 => {
                        let end = (at + 1 + next() as usize % 16).min(bytes.len());
                        bytes.drain(at..end);
                    }
                    2 => bytes
                        .splice(at..at, b" 1e308 ".iter().copied())
                        .for_each(drop),
                    _ => bytes
                        .splice(at..at, b" -0 NaN ".iter().copied())
                        .for_each(drop),
                }
                if bytes.is_empty() {
                    bytes.push(b' ');
                }
            }
            let Ok(document) = Document::open(bytes) else {
                continue;
            };
            let Some(page) = document.page(0) else {
                continue;
            };
            let svg = page.to_svg(&SvgOptions::default());
            written += 1;
            // Whatever the page said, the output is a document the reader can
            // take or refuse by name — never one that trips it.
            let _ = tinker_pdf_svg::read(svg.markup.as_bytes(), None, &Limits::DEFAULT);
        }
    }
    assert!(
        written > 30,
        "the campaign reached the writer {written} times"
    );
}

/// A 120 x 40 page of nothing but `/Annots`: each of `annotations` its own
/// entries over a 20 x 20 `/Rect` along the page, sharing one appearance
/// that fills a square. Group `9 0 R` "Notes" is off in `/D`, `10 0 R`
/// "Shown" on.
fn annotated(annotations: &[&str]) -> Vec<u8> {
    let appearance = "0 0 1 rg 0 0 20 20 re f";
    let mut out = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [9 0 R 10 0 R] \
/D << /OFF [9 0 R] >> >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 40] /Annots [{}] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 0 >>\nstream\n\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length {} >>\nstream\n{appearance}\nendstream\nendobj\n\
9 0 obj\n<< /Type /OCG /Name (Notes) >>\nendobj\n\
10 0 obj\n<< /Type /OCG /Name (Shown) >>\nendobj\n",
        (0..annotations.len())
            .map(|at| format!("{} 0 R", 20 + at))
            .collect::<Vec<_>>()
            .join(" "),
        appearance.len(),
    );
    for (at, entries) in annotations.iter().enumerate() {
        let x = 4 + 22 * at;
        out.push_str(&format!(
            "{} 0 obj\n<< /Type /Annot {entries} /Rect [{x} 10 {} 30] /AP << /N 5 0 R >> >>\nendobj\n",
            20 + at,
            x + 20
        ));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
        20 + annotations.len()
    ));
    out.into_bytes()
}

/// **`to_svg` writes the annotations a render naming no usage draws**
/// (RC-13.3): of an `/Invisible` annotation of an unknown subtype, one of a
/// known subtype, one whose `/OC` is off, one whose `/OC` is on, one set
/// `/NoView` and one whose `/Print` is clear, the markup holds exactly what
/// the page holding only the three that draw — the known subtype, the layer
/// that is on and the one `/Print` does not reach on the screen — writes,
/// whether written from the page's list or the direct way from a list
/// recorded for print; and the layer that hid one is named.
#[test]
fn to_svg_writes_the_annotations_the_screen_draws() {
    let all = [
        "/Subtype /Gizmo /F 5",
        "/Subtype /Square /F 5",
        "/Subtype /Square /F 4 /OC 9 0 R",
        "/Subtype /Square /F 4 /OC 10 0 R",
        "/Subtype /Square /F 36",
        "/Subtype /Square",
    ];
    // Placed where they stand on the original, so each draws at its own
    // place: the three that draw, and three that draw nothing anywhere.
    let twin = [
        "/Subtype /Square /F 2",
        "/Subtype /Square /F 5",
        "/Subtype /Square /F 2",
        "/Subtype /Square /F 4",
        "/Subtype /Square /F 2",
        "/Subtype /Square",
    ];
    let options = SvgOptions::default();
    let document = Document::open(annotated(&all)).expect("it opens");
    let page = document.page(0).expect("a page");
    let written = page.to_svg(&options);
    let direct = page
        .display_list_for(Some(tinker_pdf::Usage::Print))
        .to_svg(&options);
    let wanted = svg_of(annotated(&twin));
    assert_eq!(written.markup, wanted.markup, "from the page's list");
    assert_eq!(direct.markup, wanted.markup, "the direct way");
    let notes = SvgWarning::Render(RenderWarning::HiddenOptionalContent {
        layer: "Notes".to_string(),
    });
    for svg in [&written, &direct] {
        assert!(svg.warnings.contains(&notes), "{:?}", svg.warnings);
    }
    assert!(!wanted.warnings.contains(&notes), "{:?}", wanted.warnings);
    let _ = read_back(&written);
    let nothing = svg_of(annotated(&["/Subtype /Square /F 2"; 6]));
    assert_ne!(
        written.markup, nothing.markup,
        "the three squares are written"
    );
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}
