//! §14.3.5's clipping-path content model past plain shapes: a `<use>` of a
//! shape, and `<text>` — directly or through a `<use>` — and what a `<clipPath>`
//! is itself: the union of its shapes, each by its own rule and cut by its own clip,
//! and cut by a clip of its own.
//!
//! A `<use>` of a shape is that shape, placed by §5.6's rule. Shapes are one outline
//! where one is their union (`src/clip.rs`). Text is never one: a glyph's outline is a
//! font's (ruling 8). So a clip that holds text, and one of shapes that no outline is,
//! is drawn as the mask of its silhouettes — every shape and run in white on a mask's
//! black, the union §14.3.5 asks for.
//!
//! # Counted injection
//!
//! Counted over this file and `crates/tinker-pdf/tests/epub_svg.rs`.
//!
//! | Defect injected | Tests that failed |
//! | --- | ---: |
//! | a `<use>` in a clip is skipped, as it was | 4 |
//! | the `<use>`'s `x` and `y` are not applied | 3 |
//! | the referenced shape's own `transform` is not applied | 1 |
//! | a child the content model refuses is not named | 1 |
//! | a clip's text is skipped, as it was | 6 |
//! | a clip's silhouette keeps the run's own paint | 1 |
//! | a clip's text inherits from the clipped element | 2 |
//! | a `<use>` of text is walked from the `<clipPath>`'s style | 1 |
//! | the clip cycle guard is removed | 1 |
//! | a clip's segments are not spent | 1 |
//! | an element's own mask is lost under a text clip | 1 |
//! | the silhouette mask is bounded by an empty region | 3 |
//! | the clip's shapes are left out of the silhouette | 2 |

use tinker_pdf_svg::path::Segment;
use tinker_pdf_svg::{Colour, FillRule, Limits, Mask, Node, Paint, Refusal, Scene, Warning};

fn read(markup: &str, limits: &Limits) -> Result<Scene, Refusal> {
    tinker_pdf_svg::read(
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" \
             xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"100\" height=\"100\">{markup}</svg>"
        )
        .as_bytes(),
        Some((100.0, 100.0)),
        limits,
    )
}

fn scene(markup: &str) -> Scene {
    read(markup, &Limits::DEFAULT).expect("the document reads")
}

/// The box an outline's points span, as `[min_x, min_y, max_x, max_y]`.
fn span(outline: &tinker_pdf_svg::path::Outline) -> [f64; 4] {
    let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for segment in &outline.segments {
        if let Segment::Move(p) | Segment::Line(p) = segment {
            out = [
                out[0].min(p[0]),
                out[1].min(p[1]),
                out[2].max(p[0]),
                out[3].max(p[1]),
            ];
        }
    }
    out
}

/// The outline of the clip on a scene's one path.
fn clip_span(scene: &Scene) -> [f64; 4] {
    match &scene.nodes[..] {
        [Node::Path {
            clip: Some(clip), ..
        }] => span(&clip.outline),
        other => panic!("one clipped path: {other:?}"),
    }
}

/// The silhouette mask on a scene's one group, and what it masks.
fn silhouette(scene: &Scene) -> (&[Node], &Mask) {
    match &scene.nodes[..] {
        [Node::Group {
            nodes,
            mask: Some(mask),
            clip: None,
            ..
        }] => (nodes, mask),
        other => panic!("one masked group: {other:?}"),
    }
}

const WHITE: Paint = Paint::Solid(Colour { rgb: [1.0; 3] });

// ---- `<use>` -------------------------------------------------------------------

/// §5.6 places a `<use>` as its `transform`, then a translation by `x` and
/// `y`, then the referenced element's own `transform`. A ten-unit square
/// moved one along by its own transform is (1, 0)–(11, 10); the `<use>`'s
/// `x="5" y="7"` makes it (6, 7)–(16, 17), and its `scale(2)` (12, 14)–(32, 34).
#[test]
fn a_use_in_a_clip_is_the_shape_it_names_where_it_places_it() {
    let scene = scene(
        "<defs><rect id=\"r\" width=\"10\" height=\"10\" transform=\"translate(1, 0)\"/></defs>\
         <clipPath id=\"c\"><use xlink:href=\"#r\" x=\"5\" y=\"7\" transform=\"scale(2)\"/></clipPath>\
         <rect width=\"100\" height=\"100\" clip-path=\"url(#c)\"/>",
    );
    assert_eq!(clip_span(&scene), [12.0, 14.0, 32.0, 34.0]);
    assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
}

/// A `<use>` naming a group — an indirect reference, which §14.3.5 calls an
/// error — and a `<g>` child add nothing, and are named; the rest of the clip
/// still applies.
#[test]
fn a_child_the_content_model_refuses_adds_nothing_and_is_named() {
    let scene = scene(
        "<defs><g id=\"g\"><rect width=\"90\" height=\"90\"/></g></defs>\
         <clipPath id=\"c\"><rect width=\"5\" height=\"5\"/><use href=\"#g\"/>\
         <g><rect width=\"80\" height=\"80\"/></g></clipPath>\
         <rect width=\"100\" height=\"100\" clip-path=\"url(#c)\"/>",
    );
    assert_eq!(clip_span(&scene), [0.0, 0.0, 5.0, 5.0]);
    assert!(
        scene.warnings.contains(&Warning::ClipChildIgnored),
        "{:?}",
        scene.warnings
    );
    assert!(
        !scene.warnings.contains(&Warning::ClipPathUnsupported),
        "the clip was found: {:?}",
        scene.warnings
    );
}

/// A clip is rebuilt for every element that names it, and a `<use>` makes one
/// path count once per use — so its segments are spent from the document's
/// budget like any drawn path's. Three uses of a ten-segment path are thirty;
/// the clipped square spends five of its own.
#[test]
fn a_clips_segments_are_spent_from_the_documents_budget() {
    let markup =
        "<defs><path id=\"p\" d=\"M0 0 L1 0 L1 1 L2 1 L2 2 L3 2 L3 3 L4 3 L4 4 Z\"/></defs>\
         <clipPath id=\"c\"><use href=\"#p\"/><use href=\"#p\"/><use href=\"#p\"/></clipPath>\
         <rect width=\"100\" height=\"100\" clip-path=\"url(#c)\"/>";
    let mut limits = Limits::DEFAULT;
    limits.max_segments = 34;
    assert_eq!(read(markup, &limits), Err(Refusal::TooManySegments));
    limits.max_segments = 35;
    assert!(read(markup, &limits).is_ok());
}

// ---- `<text>` ------------------------------------------------------------------

/// A clip of text masks the element by the text's silhouette: the run, white,
/// opaque and unstroked whatever it was painted with, and a mask with no
/// region of its own. The clipped rectangle keeps its own paint and no clip.
#[test]
fn a_clip_of_text_is_a_mask_of_its_silhouette() {
    let scene = scene(
        "<clipPath id=\"c\"><text x=\"10\" y=\"20\" font-size=\"12\" fill=\"none\" \
         stroke=\"red\" fill-opacity=\"0.2\">Hi</text></clipPath>\
         <rect width=\"100\" height=\"100\" fill=\"blue\" clip-path=\"url(#c)\"/>",
    );
    let (nodes, mask) = silhouette(&scene);
    assert_eq!(mask.region, None, "bounded by the backdrop alone");
    let [Node::Text {
        text,
        anchor,
        fill,
        fill_opacity,
        stroke,
        ..
    }] = &mask.nodes[..]
    else {
        panic!("one run in the mask: {:?}", mask.nodes);
    };
    assert_eq!(text, "Hi");
    assert_eq!(*anchor, Some([10.0, 20.0]));
    assert_eq!(*fill, WHITE);
    assert_eq!(*fill_opacity, 1.0);
    assert!(stroke.is_none());
    let [Node::Path {
        fill: Paint::Solid(Colour { rgb }),
        clip: None,
        ..
    }] = nodes
    else {
        panic!("the rectangle, unclipped, under the mask: {nodes:?}");
    };
    assert_eq!(*rgb, [0.0, 0.0, 1.0]);
}

/// §14.3.5's clip is the **union** of its children: a clip of a shape and a
/// run is one mask of both, the shape's outline white beside the run.
#[test]
fn a_clip_of_shapes_and_text_masks_by_their_union() {
    let scene = scene(
        "<clipPath id=\"c\"><rect width=\"50\" height=\"100\"/><text x=\"60\" y=\"50\">A</text>\
         </clipPath><g clip-path=\"url(#c)\"><rect width=\"100\" height=\"100\"/></g>",
    );
    let (_, mask) = silhouette(&scene);
    let [Node::Path { outline, fill, .. }, Node::Text { .. }] = &mask.nodes[..] else {
        panic!("the shapes, then the run: {:?}", mask.nodes);
    };
    assert_eq!(span(outline), [0.0, 0.0, 50.0, 100.0]);
    assert_eq!(*fill, WHITE);
}

/// §14.3.5: a child *"made invisible by … visibility"* does not contribute to
/// the clip. A hidden run in a clip's text is laid out — the run after it is
/// placed past it — and is no silhouette: it stays hidden and unpainted.
#[test]
fn a_hidden_run_in_a_clip_is_no_silhouette() {
    let scene = scene(
        "<clipPath id=\"c\"><text x=\"10\" y=\"20\"><tspan visibility=\"hidden\">A</tspan>B\
         </text></clipPath><rect width=\"100\" height=\"100\" clip-path=\"url(#c)\"/>",
    );
    let (_, mask) = silhouette(&scene);
    let [Node::Text {
        text: first,
        hidden: true,
        fill: hidden_fill,
        ..
    }, Node::Text {
        text: second,
        hidden: false,
        fill,
        ..
    }] = &mask.nodes[..]
    else {
        panic!("the hidden run, then the drawn one: {:?}", mask.nodes);
    };
    assert_eq!((first.as_str(), second.as_str()), ("A", "B"));
    assert_eq!(*hidden_fill, Paint::None);
    assert_eq!(*fill, WHITE);
}

/// §14.3.5: *"properties inherit into the 'clipPath' element from its
/// ancestors; properties do not inherit from the element referencing the
/// 'clipPath' element"*.
#[test]
fn a_clips_text_inherits_from_the_clip_paths_ancestry() {
    let scene = scene(
        "<g font-size=\"40\"><clipPath id=\"c\"><text y=\"50\">A</text></clipPath></g>\
         <g font-size=\"7\"><rect width=\"10\" height=\"10\" clip-path=\"url(#c)\"/></g>",
    );
    let (_, mask) = silhouette(&scene);
    let [Node::Text { font, .. }] = &mask.nodes[..] else {
        panic!("one run: {:?}", mask.nodes);
    };
    assert_eq!(font.size, 40.0);
}

/// A `<use>` of text in a clip places the run by §5.6's rule and styles it
/// from the `<use>`, which is where the generated content sits.
#[test]
fn a_use_of_text_in_a_clip_is_placed_and_styled_by_the_use() {
    let scene = scene(
        "<defs><text id=\"t\" x=\"1\" y=\"2\">A</text></defs>\
         <clipPath id=\"c\"><use href=\"#t\" x=\"10\" y=\"20\" font-size=\"30\"/></clipPath>\
         <rect width=\"100\" height=\"100\" clip-path=\"url(#c)\"/>",
    );
    let (_, mask) = silhouette(&scene);
    let [Node::Text {
        anchor,
        matrix,
        font,
        ..
    }] = &mask.nodes[..]
    else {
        panic!("one run: {:?}", mask.nodes);
    };
    assert_eq!(*anchor, Some([1.0, 2.0]));
    assert_eq!(*matrix, [1.0, 0.0, 0.0, 1.0, 10.0, 20.0]);
    assert_eq!(font.size, 30.0);
}

/// An element with a text clip and a mask of its own is masked by both: a
/// group holds one mask, so the element's own is a group inside the
/// silhouette's.
#[test]
fn a_text_clip_and_a_mask_both_apply() {
    let scene = scene(
        "<mask id=\"m\"><rect width=\"100\" height=\"100\" fill=\"white\"/></mask>\
         <clipPath id=\"c\"><text y=\"50\">A</text></clipPath>\
         <rect width=\"100\" height=\"100\" clip-path=\"url(#c)\" mask=\"url(#m)\"/>",
    );
    let (nodes, outer) = silhouette(&scene);
    assert_eq!(outer.region, None);
    let [Node::Group {
        mask: Some(inner), ..
    }] = nodes
    else {
        panic!("the element's own mask inside: {nodes:?}");
    };
    assert!(inner.region.is_some(), "the `<mask>`'s, with its region");
}

/// A clip whose text wears the same clip would expand without end: refused,
/// as the `<use>` bomb is.
#[test]
fn a_clip_whose_text_wears_it_is_refused() {
    let markup = "<clipPath id=\"c\"><text y=\"50\" clip-path=\"url(#c)\">A</text></clipPath>\
         <rect width=\"10\" height=\"10\" clip-path=\"url(#c)\"/>";
    assert_eq!(read(markup, &Limits::DEFAULT), Err(Refusal::TooManyUses));
}

// ---- a clip's own clip, and its rule --------------------------------------------

/// The clip of each group round what a scene draws, the outermost first, and what
/// is in the innermost.
fn clips_round(scene: &Scene) -> (Vec<[f64; 4]>, &[Node]) {
    let mut nodes = &scene.nodes[..];
    let mut clips = Vec::new();
    while let [Node::Group {
        nodes: inner,
        clip: Some(clip),
        mask: None,
        opacity,
    }] = nodes
    {
        assert_eq!(*opacity, 1.0);
        clips.push(span(&clip.outline));
        nodes = inner;
    }
    (clips, nodes)
}

/// §14.3.5: a `<clipPath>` that has a `clip-path` is what is inside both, and so
/// on up the chain: a shape has its own clip, and a group round it for each
/// further one. Each is in the user space of the `<clipPath>` that names it, its
/// `transform` included: the middle clip's moves what it names by ten.
#[test]
fn a_clip_is_cut_by_the_clip_it_names() {
    let clips = "<clipPath id=\"a\"><rect width=\"30\" height=\"40\"/></clipPath>\
         <clipPath id=\"b\" clip-path=\"url(#a)\" transform=\"translate(10, 0)\">\
         <rect width=\"50\" height=\"60\"/></clipPath>\
         <clipPath id=\"c\" clip-path=\"url(#b)\"><rect width=\"70\" height=\"80\"/></clipPath>";
    let outer = [[10.0, 0.0, 40.0, 40.0], [10.0, 0.0, 60.0, 60.0]];
    let shape = scene(&format!(
        "{clips}<rect width=\"100\" height=\"100\" clip-path=\"url(#c)\"/>"
    ));
    let (round, nodes) = clips_round(&shape);
    assert_eq!(round, outer);
    let [Node::Path {
        clip: Some(clip), ..
    }] = nodes
    else {
        panic!("the shape with its own clip: {nodes:?}");
    };
    assert_eq!(span(&clip.outline), [0.0, 0.0, 70.0, 80.0]);
    // A group and a picture have every clip as a group round them.
    let within = [outer[0], outer[1], [0.0, 0.0, 70.0, 80.0]];
    for (markup, count) in [
        (
            "<g clip-path=\"url(#c)\"><rect width=\"9\" height=\"9\"/>\
             <rect width=\"8\" height=\"8\"/></g>",
            2,
        ),
        (
            "<image href=\"a.png\" width=\"9\" height=\"9\" clip-path=\"url(#c)\"/>",
            1,
        ),
    ] {
        let scene = scene(&format!("{clips}{markup}"));
        let (round, nodes) = clips_round(&scene);
        assert_eq!((&round[..], nodes.len()), (&within[..], count), "{markup}");
    }
    // One that a rule of a style sheet names is no different from an attribute's.
    let styled = scene(
        "<style>#b { clip-path: url(#a) }</style>\
         <clipPath id=\"a\"><rect width=\"30\" height=\"40\"/></clipPath>\
         <clipPath id=\"b\"><rect width=\"50\" height=\"60\"/></clipPath>\
         <rect width=\"100\" height=\"100\" clip-path=\"url(#b)\"/>",
    );
    assert_eq!(clips_round(&styled).0, [[0.0, 0.0, 30.0, 40.0]]);
}

/// A clip that comes to be cut by itself is refused, as the `<use>` bomb is; one
/// that names no clip is cut by none, and named; and one that is cut by text is
/// under the text's silhouette.
#[test]
fn a_chain_of_clips_ends() {
    let markup =
        "<clipPath id=\"a\" clip-path=\"url(#b)\"><rect width=\"9\" height=\"9\"/></clipPath>\
         <clipPath id=\"b\" clip-path=\"url(#a)\"><rect width=\"9\" height=\"9\"/></clipPath>\
         <rect width=\"10\" height=\"10\" clip-path=\"url(#a)\"/>";
    assert_eq!(read(markup, &Limits::DEFAULT), Err(Refusal::TooManyUses));
    let loose = scene(
        "<clipPath id=\"a\" clip-path=\"url(#none)\"><rect width=\"9\" height=\"9\"/></clipPath>\
         <rect width=\"10\" height=\"10\" clip-path=\"url(#a)\"/>",
    );
    assert_eq!(clip_span(&loose), [0.0, 0.0, 9.0, 9.0]);
    assert!(loose.warnings.contains(&Warning::ClipPathUnsupported));
    let text = scene(
        "<clipPath id=\"a\"><text y=\"50\">A</text></clipPath>\
         <clipPath id=\"b\" clip-path=\"url(#a)\"><rect width=\"9\" height=\"9\"/></clipPath>\
         <rect width=\"10\" height=\"10\" clip-path=\"url(#b)\"/>",
    );
    let (nodes, mask) = silhouette(&text);
    assert!(matches!(nodes, [Node::Path { clip: Some(_), .. }]));
    assert!(matches!(&mask.nodes[..], [Node::Text { .. }]));
}

/// §14.3.5: `clip-rule` is a property of the shapes in a clip, by themselves,
/// inherited or through a `<use>`, and means nothing on the element that is
/// clipped.
#[test]
fn a_clip_is_filled_by_the_rule_of_its_shapes() {
    let rule = |markup: &str| {
        let scene = scene(markup);
        match &scene.nodes[..] {
            [Node::Path {
                clip: Some(clip), ..
            }] => clip.rule,
            other => panic!("one clipped path: {other:?}"),
        }
    };
    let shape = "d=\"M0 0H9V9H0ZM3 3H6V6H3Z\"";
    let clipped = "<rect width=\"10\" height=\"10\" clip-path=\"url(#c)\"";
    for (markup, expected) in [
        (
            format!("<clipPath id=\"c\"><path {shape} clip-rule=\"evenodd\"/></clipPath>{clipped}/>"),
            FillRule::EvenOdd,
        ),
        (
            format!("<g clip-rule=\"evenodd\"><clipPath id=\"c\"><path {shape}/></clipPath></g>{clipped}/>"),
            FillRule::EvenOdd,
        ),
        (
            format!(
                "<defs><path id=\"p\" {shape} clip-rule=\"evenodd\"/></defs>\
                 <clipPath id=\"c\"><use href=\"#p\"/></clipPath>{clipped}/>"
            ),
            FillRule::EvenOdd,
        ),
        (
            format!(
                "<defs><path id=\"p\" {shape}/></defs>\
                 <clipPath id=\"c\"><use href=\"#p\" clip-rule=\"evenodd\"/></clipPath>{clipped}/>"
            ),
            FillRule::EvenOdd,
        ),
        (
            format!("<clipPath id=\"c\"><path {shape}/></clipPath>{clipped} clip-rule=\"evenodd\"/>"),
            FillRule::NonZero,
        ),
    ] {
        assert_eq!(rule(&markup), expected, "{markup}");
    }
}

// ---- a clip as a union -----------------------------------------------------------

/// The shapes a silhouette is drawn of: each one's box, its rule and the box of the
/// clip that it carries. All are white.
fn silhouettes(mask: &Mask) -> Vec<([f64; 4], FillRule, Option<[f64; 4]>)> {
    let own = mask.nodes.iter().map(|node| {
        let Node::Path {
            outline,
            rule,
            clip,
            fill,
            stroke: None,
            ..
        } = node
        else {
            panic!("a shape by itself: {node:?}");
        };
        assert_eq!(*fill, WHITE);
        (
            span(outline),
            *rule,
            clip.as_ref().map(|clip| span(&clip.outline)),
        )
    });
    own.collect()
}

/// §14.3.5: a point is inside a clip *"if it is inside any of the children"*, each by
/// its own `clip-rule`. Shapes that lie over one another and are no one outline are a
/// mask of them all; those that are, however they go round, are a clip.
#[test]
fn the_shapes_of_a_clip_are_their_union() {
    let ring = "<path d=\"M0 0H20V20H0ZM5 5H15V15H5Z\" clip-rule=\"evenodd\"/>";
    let clipped = "<rect width=\"100\" height=\"100\" clip-path=\"url(#c)\"/>";
    let scene_of =
        |shapes: &str| scene(&format!("<clipPath id=\"c\">{shapes}</clipPath>{clipped}"));

    let holes = scene_of(&format!(
        "{ring}<rect x=\"4\" y=\"4\" width=\"9\" height=\"9\"/>"
    ));
    let (_, mask) = silhouette(&holes);
    assert_eq!(mask.region, None);
    assert_eq!(
        silhouettes(mask),
        [
            ([0.0, 0.0, 20.0, 20.0], FillRule::EvenOdd, None),
            ([4.0, 4.0, 13.0, 13.0], FillRule::NonZero, None),
        ]
    );
    // One square goes round the other way than the other, so that their windings add
    // up to nothing where they meet.
    let turned = scene_of(
        "<path d=\"M0 0H20V20H0Z\"/><path d=\"M10 10V30H30V10Z\"/>\
         <rect x=\"25\" y=\"5\" width=\"9\" height=\"9\" transform=\"scale(-1, 1) translate(-60, 0)\"/>",
    );
    assert_eq!(clip_span(&turned), [0.0, 0.0, 35.0, 30.0]);
    let [Node::Path {
        clip: Some(clip), ..
    }] = &turned.nodes[..]
    else {
        panic!("one clipped path: {:?}", turned.nodes);
    };
    assert_eq!(clip.rule, FillRule::NonZero);
    let corners: Vec<[f64; 2]> = clip
        .outline
        .segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Move(p) | Segment::Line(p) => Some(*p),
            _ => None,
        })
        .collect();
    let areas = corners.chunks(4).map(|c| {
        let next = c.iter().cycle().skip(1);
        c.iter()
            .zip(next)
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum::<f64>()
    });
    assert!(areas.clone().count() == 3 && areas.clone().all(|area| area > 0.0));
}

/// §14.3.5: a child that has a `clip-path` *"is clipped by the referenced clipping
/// path before OR'ing the silhouette of the child element"* with the others'. By
/// itself in its clip, the shape and what cuts it are clips one in another; among
/// others it is cut where it is drawn. Each is in the child's own user space, and
/// measures the child's own box; and a `<use>` is cut by its own as by the shape's.
#[test]
fn a_shape_in_a_clip_is_cut_by_its_own_clip() {
    let inner = "<clipPath id=\"a\"><rect width=\"10\" height=\"30\"/></clipPath>\
         <clipPath id=\"half\" clipPathUnits=\"objectBoundingBox\">\
         <rect width=\"1\" height=\"0.5\"/></clipPath>\
         <defs><rect id=\"r\" x=\"4\" width=\"40\" height=\"40\" clip-path=\"url(#a)\"/></defs>";
    let clipped = "<rect width=\"100\" height=\"100\" clip-path=\"url(#c)\"/>";
    let clips = |children: &str| {
        let own = scene(&format!(
            "{inner}<clipPath id=\"c\">{children}</clipPath>{clipped}"
        ));
        let (round, nodes) = clips_round(&own);
        let [Node::Path {
            clip: Some(clip), ..
        }] = nodes
        else {
            panic!("the shape with the nearest clip: {nodes:?}");
        };
        (span(&clip.outline), round)
    };
    let square = "width=\"40\" height=\"40\"";
    let (own, round) = clips(&format!(
        "<rect {square} transform=\"translate(5, 0)\" clip-path=\"url(#a)\"/>"
    ));
    assert_eq!(
        (own, &round[..]),
        ([5.0, 0.0, 45.0, 40.0], &[[5.0, 0.0, 15.0, 30.0]][..])
    );
    let (own, round) = clips(&format!(
        "<rect x=\"6\" {square} clip-path=\"url(#half)\"/>"
    ));
    assert_eq!(
        (own, &round[..]),
        ([6.0, 0.0, 46.0, 40.0], &[[6.0, 0.0, 46.0, 20.0]][..])
    );
    let (own, round) = clips("<use href=\"#r\" y=\"8\" clip-path=\"url(#half)\"/>");
    assert_eq!(own, [4.0, 8.0, 44.0, 48.0]);
    assert_eq!(round, [[4.0, 8.0, 44.0, 28.0], [0.0, 8.0, 10.0, 38.0]]);

    let two = scene(&format!(
        "{inner}<clipPath id=\"c\"><rect {square} clip-path=\"url(#a)\"/>\
         <rect x=\"20\" {square}/><rect y=\"50\" {square} clip-path=\"url(#none)\"/></clipPath>{clipped}"
    ));
    let (_, mask) = silhouette(&two);
    assert_eq!(
        silhouettes(mask),
        [
            (
                [0.0, 0.0, 40.0, 40.0],
                FillRule::NonZero,
                Some([0.0, 0.0, 10.0, 30.0])
            ),
            ([20.0, 0.0, 60.0, 40.0], FillRule::NonZero, None),
            ([0.0, 50.0, 40.0, 90.0], FillRule::NonZero, None),
        ]
    );
    // A clip in it that is itself no outline masks the shape in the mask.
    let nested = scene(&format!(
        "<clipPath id=\"b\"><path d=\"M0 0H9V9H0ZM3 3H6V6H3Z\" clip-rule=\"evenodd\"/>\
         <rect width=\"5\" height=\"5\"/></clipPath><clipPath id=\"c\">\
         <rect {square} clip-path=\"url(#b)\"/><rect {square} x=\"50\"/></clipPath>{clipped}"
    ));
    let (_, mask) = silhouette(&nested);
    let [Node::Group {
        mask: Some(own),
        clip: None,
        ..
    }, Node::Path { .. }] = &mask.nodes[..]
    else {
        panic!("a masked shape, and a shape: {:?}", mask.nodes);
    };
    assert_eq!(silhouettes(own).len(), 2);
    // Text is cut by the clip of the `<use>` that names it.
    let text = scene(
        "<defs><text id=\"t\" y=\"9\">A</text></defs>\
         <clipPath id=\"a\"><rect width=\"30\" height=\"40\"/></clipPath>\
         <clipPath id=\"c\"><use href=\"#t\" x=\"7\" clip-path=\"url(#a)\"/></clipPath>\
         <rect width=\"9\" height=\"9\" clip-path=\"url(#c)\"/>",
    );
    let (_, mask) = silhouette(&text);
    let [Node::Group {
        clip: Some(clip),
        nodes,
        ..
    }] = &mask.nodes[..]
    else {
        panic!("the run in a group: {:?}", mask.nodes);
    };
    assert_eq!(span(&clip.outline), [7.0, 0.0, 37.0, 40.0]);
    assert!(matches!(&nodes[..], [Node::Text { .. }]));
}

/// §14.3.5: a child that `display` or `visibility` makes invisible *"does not
/// contribute to the clipping path"*, by itself or by what a `<use>` names.
#[test]
fn an_invisible_child_adds_nothing_to_a_clip() {
    let clipped = "<rect width=\"100\" height=\"100\" clip-path=\"url(#c)\"/>";
    for hidden in [
        "<rect width=\"90\" height=\"90\" display=\"none\"/>",
        "<rect width=\"90\" height=\"90\" style=\"display: none\"/>",
        "<rect width=\"90\" height=\"90\" visibility=\"hidden\"/>",
        "<use href=\"#r\" display=\"none\"/>",
        "<use href=\"#r\" visibility=\"hidden\"/>",
        "<use href=\"#none\"/>",
        "<use href=\"#unseen\"/>",
        "<text y=\"9\" display=\"none\">A</text>",
    ] {
        let scene = scene(&format!(
            "<defs><rect id=\"r\" width=\"90\" height=\"90\"/>\
             <rect id=\"none\" width=\"90\" height=\"90\" display=\"none\"/>\
             <rect id=\"unseen\" width=\"90\" height=\"90\" visibility=\"hidden\"/></defs>\
             <clipPath id=\"c\"><rect width=\"9\" height=\"9\"/>{hidden}</clipPath>{clipped}"
        ));
        assert_eq!(clip_span(&scene), [0.0, 0.0, 9.0, 9.0], "{hidden}");
        assert!(scene.warnings.is_empty(), "{hidden}: {:?}", scene.warnings);
    }
    // One that a `<use>` hides is seen where it says so itself.
    let seen = scene(&format!(
        "<defs><rect id=\"r\" width=\"90\" height=\"90\" visibility=\"visible\"/></defs>\
         <clipPath id=\"c\"><use href=\"#r\" visibility=\"hidden\"/></clipPath>{clipped}"
    ));
    assert_eq!(clip_span(&seen), [0.0, 0.0, 90.0, 90.0]);
}

/// Clips that cut one another end in a scene or in a refusal by name, never in a
/// scene deeper than the document may be: a chain of them, a clip whose shape wears
/// it, and shapes each cut by two that are each cut by two.
#[test]
fn clips_in_clips_are_bounded() {
    let clipped =
        |name: &str| format!("<rect width=\"9\" height=\"9\" clip-path=\"url(#{name})\"/>");
    let chain = |on: &str, length: usize| {
        let clips: String = (0..length)
            .map(|at| {
                let next = at + 1;
                let shape = "<rect width=\"9\" height=\"9\"";
                match on {
                    "clip" => format!(
                        "<clipPath id=\"c{at}\" clip-path=\"url(#c{next})\">{shape}/></clipPath>"
                    ),
                    _ => format!(
                        "<clipPath id=\"c{at}\">{shape} clip-path=\"url(#c{next})\"/></clipPath>"
                    ),
                }
            })
            .collect();
        format!(
            "{clips}<clipPath id=\"c{length}\"><rect width=\"5\" height=\"5\"/></clipPath>{}",
            clipped("c0")
        )
    };
    for on in ["clip", "shape"] {
        let short = read(&chain(on, 40), &Limits::DEFAULT).expect("it is no deeper than it may be");
        assert_eq!(clips_round(&short).0.len(), 40, "{on}");
        assert_eq!(
            read(&chain(on, 3_000), &Limits::DEFAULT),
            Err(Refusal::TooDeep),
            "{on}"
        );
    }
    let worn =
        "<clipPath id=\"c\"><rect width=\"9\" height=\"9\" clip-path=\"url(#c)\"/></clipPath>";
    let worn = format!("{worn}{}", clipped("c"));
    assert_eq!(read(&worn, &Limits::DEFAULT), Err(Refusal::TooManyUses));
    let bomb: String = (0..40)
        .map(|at| {
            let next = at + 1;
            format!(
                "<rect id=\"r{at}\" width=\"9\" height=\"9\" clip-path=\"url(#c{next})\"/>\
                 <clipPath id=\"c{at}\"><use href=\"#r{at}\" clip-path=\"url(#c{next})\"/></clipPath>"
            )
        })
        .collect();
    let bomb = format!("<defs>{bomb}<clipPath id=\"c40\"/></defs>{}", clipped("c0"));
    assert_eq!(read(&bomb, &Limits::DEFAULT), Err(Refusal::TooDeep));
    let wide: String = (0..40)
        .map(|at| {
            let next = at + 1;
            let shape = format!("<rect width=\"9\" height=\"9\" clip-path=\"url(#c{next})\"/>");
            format!("<clipPath id=\"c{at}\">{shape}{shape}</clipPath>")
        })
        .collect();
    let wide = format!("{wide}<clipPath id=\"c40\"/>{}", clipped("c0"));
    let refused = read(&wide, &Limits::DEFAULT);
    assert!(
        matches!(
            refused,
            Err(Refusal::TooManyNodes | Refusal::TooManySegments)
        ),
        "{refused:?}"
    );
}
