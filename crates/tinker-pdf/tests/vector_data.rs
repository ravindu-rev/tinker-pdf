//! Vector graphics as data (`docs/design/vector-data.md`, ROADMAP row FT-26):
//! what encloses each item, a page the display list does not retain, the cap
//! on what one page's items hold, and the annotations read after the content.
//!
//! Every document here is written by hand, object by object with its
//! cross-reference table, so each page draws exactly the operators its test
//! is about. That an item's fields are its recorded event's is held in
//! `src/vector.rs`, beside the device, where the recorded calls can be read.

use tinker_pdf::{
    Document, ItemKind, MaskKind, PathItem, VectorOptions, VectorPage, VectorScope, VectorWarning,
    DRAWING_PADDING, FRAME_SHARE, MAX_VECTOR_BYTES,
};

/// A document of `objects`, numbered from 1, with a cross-reference table:
/// object 1 is the catalog, 2 the page tree and 3 its one page.
fn pdf(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (at, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", at + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A stream object of `dict`'s entries and `content`.
fn stream(dict: &str, content: &str) -> String {
    format!(
        "<< {dict} /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    )
}

/// What the context page draws, in order: two clips nested in `q`s and a
/// fill under each; a fill its clip leaves nothing of; a form whose `/BBox`
/// cuts its fill; a transparency group invoked at `ca 0.5`; a soft mask
/// installed by a `gs`, its group's fill, and a fill under it; a fill in a
/// layer that is off; and a Type 3 glyph whose procedure fills. `tail` is
/// drawn after all of it.
const CONTEXT: &str = "q 10 10 180 180 re W n\n\
     q 20 20 100 100 re W* n\n\
     30 30 10 10 re f\n\
     Q\n\
     50 150 10 10 re f\n\
     Q\n\
     q 0 0 10 10 re W n 50 50 10 10 re f Q\n\
     /Fm0 Do\n\
     q /Half gs /Gr0 Do Q\n\
     q /Mask gs 105 105 20 20 re f Q\n\
     /OC /L0 BDC 150 10 10 10 re f EMC\n\
     BT /T3 10 Tf 160 160 Td (a) Tj ET\n";

/// The context page, drawing `tail` after [`CONTEXT`], with an annotation
/// whose appearance fills a square.
fn context_page(tail: &str) -> Document {
    let content = format!("{CONTEXT}{tail}");
    Document::open(pdf(&[
        "<< /Type /Catalog /Pages 2 0 R \
         /OCProperties << /OCGs [10 0 R] /D << /OFF [10 0 R] >> >> >>"
            .to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
         /Annots [11 0 R] \
         /Resources << /XObject << /Fm0 5 0 R /Gr0 6 0 R >> \
         /ExtGState << /Half << /ca 0.5 >> \
         /Mask << /SMask << /Type /Mask /S /Luminosity /G 7 0 R >> >> >> \
         /Properties << /L0 10 0 R >> \
         /Font << /T3 8 0 R /F0 13 0 R >> >> >>"
            .to_owned(),
        stream("", &content),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 50 50] /Matrix [1 0 0 1 100 20]",
            "0 0 100 100 re f",
        ),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 200 200] \
             /Group << /S /Transparency >>",
            "0 1 0 rg 60 60 20 20 re f",
        ),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 200 200] \
             /Group << /S /Transparency /CS /DeviceGray >>",
            "1 g 100 100 50 50 re f",
        ),
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
         /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /a 9 0 R >> \
         /Encoding << /Type /Encoding /Differences [97 /a] >> \
         /FirstChar 97 /LastChar 97 /Widths [1000] /Resources << /ProcSet [/PDF] >> >>"
            .to_owned(),
        stream("", "1000 0 0 0 1000 1000 d1 0 0 1000 1000 re f"),
        "<< /Type /OCG /Name (Hidden layer) >>".to_owned(),
        "<< /Type /Annot /Subtype /Square /Rect [170 20 190 40] /F 4 \
         /AP << /N 12 0 R >> >>"
            .to_owned(),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 20 20]",
            "0 0 1 rg 0 0 20 20 re f",
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ]))
    .expect("it opens")
}

/// The page's items, read with `options`.
fn read(doc: &Document, options: &VectorOptions) -> VectorPage {
    doc.page(0).expect("a page").vector_data(options)
}

/// The item that paints `x0, y0` as its first point, of `kind`.
fn at(page: &VectorPage, kind: ItemKind, x: f64, y: f64) -> &PathItem {
    page.items
        .iter()
        .find(|item| {
            item.kind == kind
                && matches!(item.segments.first(),
                    Some(tinker_pdf::PathSegment::MoveTo { x: a, y: b }) if *a == x && *b == y)
        })
        .unwrap_or_else(|| panic!("a {kind:?} item from ({x}, {y}): {:#?}", page.items))
}

/// The scopes `item` names, as the page's table holds them.
fn scopes<'a>(page: &'a VectorPage, item: &PathItem) -> Vec<&'a VectorScope> {
    item.scopes
        .iter()
        .map(|at| page.scopes.get(*at).expect("a scope the table holds"))
        .collect()
}

/// **What encloses each item is named** (FT-26.2): the clips in force,
/// nested in `q`s and cut back by `Q`; a form's `/BBox`, a clip item under
/// the form's scope that cuts what the form draws; a transparency group at
/// `ca 0.5`, whose item reports its own alpha, 1, and whose scope the 0.5 at
/// its `Do`; a soft mask in force, by the scope its group was run in, which
/// encloses that group's own items; a layer that is off, by the scope that
/// hides it; and a Type 3 glyph's paint, flagged and under its font's scope.
#[test]
fn clip_and_group_context_name_what_encloses_each_item() {
    let doc = context_page("");
    let page = read(&doc, &VectorOptions::default());
    assert!(page.warnings.is_empty(), "{:?}", page.warnings);

    // The two clips, and the fills under one and both.
    let outer = at(&page, ItemKind::Clip, 10.0, 10.0);
    let inner = at(&page, ItemKind::Clip, 20.0, 20.0);
    assert!(!outer.even_odd && inner.even_odd);
    let index = |item: &PathItem| {
        page.items
            .iter()
            .position(|i| std::ptr::eq(i, item))
            .expect("an item of the page")
    };
    let (outer, inner) = (index(outer), index(inner));
    assert_eq!(
        page.items[inner].clips,
        [outer],
        "the inner clip is under the outer"
    );
    let deep = at(&page, ItemKind::Fill, 30.0, 30.0);
    assert_eq!(
        deep.clips,
        [outer, inner],
        "under both, the first applied first"
    );
    assert_eq!(deep.visible, Some((30.0, 30.0, 40.0, 40.0)));
    let shallow = at(&page, ItemKind::Fill, 50.0, 150.0);
    assert_eq!(shallow.clips, [outer], "the `Q` cut the inner clip back");
    assert!(shallow.scopes.is_empty());

    // A fill its clip leaves nothing of is kept, showing nothing.
    let hidden = at(&page, ItemKind::Fill, 50.0, 50.0);
    assert_eq!(hidden.bbox, Some((50.0, 50.0, 60.0, 60.0)));
    assert_eq!(hidden.visible, None, "the clip ends at 10");

    // The form: its `/BBox` is a clip item under its scope, and cuts its
    // fill, which the `/Matrix` moved to (100, 20).
    let form_fill = at(&page, ItemKind::Fill, 100.0, 20.0);
    let form_scopes = scopes(&page, form_fill);
    assert!(
        matches!(form_scopes.as_slice(), [VectorScope::Form { name, .. }] if name == b"Fm0"),
        "{form_scopes:?}"
    );
    let bbox_clip = &page.items[*form_fill.clips.last().expect("the form's clip")];
    assert_eq!(bbox_clip.kind, ItemKind::Clip);
    assert_eq!(bbox_clip.scopes, form_fill.scopes, "the clip is the form's");
    assert_eq!(bbox_clip.bbox, Some((100.0, 20.0, 150.0, 70.0)));
    assert_eq!(form_fill.bbox, Some((100.0, 20.0, 200.0, 120.0)));
    assert_eq!(form_fill.visible, Some((100.0, 20.0, 150.0, 70.0)));

    // The group: the item's own alpha is 1, reset inside the group, and the
    // group's scope carries the 0.5 at its `Do`.
    let grouped = at(&page, ItemKind::Fill, 60.0, 60.0);
    assert_eq!(grouped.fill.as_ref().map(|p| p.alpha), Some(1.0));
    let group = scopes(&page, grouped)
        .into_iter()
        .find_map(|scope| match scope {
            VectorScope::Group {
                fill_alpha,
                isolated,
                knockout,
                ..
            } => Some((*fill_alpha, *isolated, *knockout)),
            _ => None,
        })
        .expect("the item is under the group's scope");
    assert_eq!(group, (0.5, false, false));
    assert!(
        matches!(
            scopes(&page, grouped).first(),
            Some(VectorScope::Form { name, .. }) if name == b"Gr0"
        ),
        "the group is the form that carries it"
    );

    // The soft mask: its group's fill is under its scope, and the fill after
    // the `gs` names it as the mask in force.
    let masked = at(&page, ItemKind::Fill, 105.0, 105.0);
    let drawn_in_mask = page
        .items
        .iter()
        .find(|i| {
            i.fill.as_ref().is_some_and(|p| p.light == [255, 255, 255]) && i.kind == ItemKind::Fill
        })
        .expect("the mask group's fill");
    let mask = masked.soft_mask.expect("a mask is in force");
    assert!(masked.soft_masked);
    assert_eq!(
        page.scopes[mask],
        VectorScope::SoftMask {
            kind: MaskKind::Luminosity,
            backdrop: None,
        }
    );
    assert!(drawn_in_mask.scopes.contains(&mask), "it draws the mask");
    assert!(
        !masked.scopes.contains(&mask),
        "the masked fill draws the page"
    );
    assert!(
        page.items
            .iter()
            .filter(|i| !std::ptr::eq(*i, masked) && !i.scopes.contains(&mask))
            .all(|i| i.soft_mask.is_none()),
        "the `Q` after it took the mask off"
    );

    // The layer that is off: its fill is kept, under the scope that hides it.
    let layered = at(&page, ItemKind::Fill, 150.0, 10.0);
    assert!(scopes(&page, layered).iter().any(|scope| matches!(
        scope,
        VectorScope::Marked { tag, visible: false, layer: Some(layer), .. }
            if tag == b"OC" && layer == "Hidden layer"
    )));

    // The Type 3 glyph's procedure: flagged, under its font's scope, and no
    // other item is a glyph's.
    let glyphs: Vec<&PathItem> = page.items.iter().filter(|i| i.glyph).collect();
    assert_eq!(glyphs.len(), 1, "{glyphs:?}");
    assert!(scopes(&page, glyphs[0])
        .iter()
        .any(|scope| matches!(scope, VectorScope::Type3 { .. })));
    assert_eq!(
        glyphs[0].bbox,
        Some((160.0, 160.0, 170.0, 170.0)),
        "a ten-point em"
    );

    // Without the option, no annotation is read.
    assert!(!page
        .scopes
        .iter()
        .any(|scope| matches!(scope, VectorScope::Annotation { .. })));
}

/// **A page the display list does not retain reads the same items** as a
/// list that retains the same drawing: interpreted directly, with the answers
/// its recorder gives, where the other is replayed. The first page is the
/// context page with a line of 160 000 glyphs after it, which the recording
/// keeps at five hundred bytes and more each, past
/// `tinker_pdf_render::MAX_DISPLAY_LIST_BYTES`, and which draws no path; the
/// second is the context page alone. Read with the annotations and without.
#[test]
fn a_page_not_retained_reads_the_same_items() {
    let heavy = context_page(&format!(
        "BT /F0 1 Tf 0 0 Td ({}) Tj ET\n",
        "x".repeat(160_000)
    ));
    let light = context_page("");
    let (heavy_list, light_list) = (
        heavy.page(0).expect("a page").display_list(),
        light.page(0).expect("a page").display_list(),
    );
    assert!(
        !heavy_list.is_retained(),
        "the glyphs pass the recording's budget"
    );
    assert!(light_list.is_retained());
    for annotations in [false, true] {
        let options = VectorOptions {
            annotations,
            ..VectorOptions::default()
        };
        let direct = heavy_list.vector_data(&options);
        let replayed = light_list.vector_data(&options);
        assert!(!direct.items.is_empty());
        assert_eq!(direct, replayed, "annotations {annotations}");
        assert_eq!(
            direct,
            read(&heavy, &options),
            "Page::vector_data is the list's"
        );
    }
}

/// **A page whose items pass the cap is cut and says so**
/// (`MAX_VECTOR_BYTES`, its row in `bounds_ledger.rs`): a page of a hundred
/// fills read under a budget ten of them fit keeps those ten — the first ten,
/// exactly as an uncut read gives them — and `VectorWarning::Truncated`
/// counts the hundred it painted. The budget is the one parameter of the cap,
/// which lowers it and never raises it.
#[test]
fn a_page_past_the_item_cap_is_cut_and_says_so() {
    let content: String = (0..100).map(|i| format!("{i} 0 1 1 re f\n")).collect();
    let doc = Document::open(pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>".to_owned(),
        stream("", &content),
    ]))
    .expect("it opens");
    let whole = read(&doc, &VectorOptions::default());
    assert_eq!(whole.items.len(), 100);
    assert!(whole.warnings.is_empty());

    // An item of five segments, at top level, costs 256 + 5 · 56 bytes.
    let item = 256 + 5 * 56;
    let cut = read(
        &doc,
        &VectorOptions {
            max_bytes: 10 * item + item / 2,
            ..VectorOptions::default()
        },
    );
    assert_eq!(cut.items, whole.items[..10]);
    assert_eq!(
        cut.warnings,
        vec![VectorWarning::Truncated {
            kept: 10,
            painted: 100,
        }]
    );
    assert_eq!(VectorOptions::default().max_bytes, MAX_VECTOR_BYTES);
}

/// Asked for, the annotations a render with the default options draws are
/// read after the content, each item under a scope naming the annotation's
/// position in `/Annots`; and the content's items are those of a read without
/// them.
#[test]
fn annotations_are_read_after_the_content_when_asked() {
    let doc = context_page("");
    let without = read(&doc, &VectorOptions::default());
    let with = read(
        &doc,
        &VectorOptions {
            annotations: true,
            ..VectorOptions::default()
        },
    );
    assert_eq!(with.items[..without.items.len()], without.items[..]);
    let annotation = with
        .scopes
        .iter()
        .position(|scope| *scope == VectorScope::Annotation { index: 0 })
        .expect("the square's scope");
    let drawn: Vec<&PathItem> = with.items[without.items.len()..].iter().collect();
    assert!(!drawn.is_empty(), "the appearance draws");
    assert!(drawn.iter().all(|i| i.scopes.first() == Some(&annotation)));
    let fill = drawn
        .iter()
        .find(|i| i.kind == ItemKind::Fill)
        .expect("its fill");
    assert_eq!(fill.fill.as_ref().map(|p| p.light), Some([0, 0, 255]));
    assert_eq!(
        fill.bbox,
        Some((170.0, 20.0, 190.0, 40.0)),
        "placed on its /Rect"
    );
}

/// A one-page document, 200 by 200, drawing `content`, with a layer that is
/// off for `/OC /Off`.
fn drawn(content: &str) -> Document {
    Document::open(pdf(&[
        "<< /Type /Catalog /Pages 2 0 R \
         /OCProperties << /OCGs [5 0 R] /D << /OFF [5 0 R] >> >> >>"
            .to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
         /Resources << /Properties << /Off 5 0 R >> >> >>"
            .to_owned(),
        stream("", content),
        "<< /Type /OCG /Name (Off) >>".to_owned(),
    ]))
    .expect("it opens")
}

/// The drawings `content` makes, as each one's items.
fn drawings_of(content: &str) -> Vec<Vec<usize>> {
    read(&drawn(content), &VectorOptions::default())
        .drawings
        .into_iter()
        .map(|drawing| drawing.items)
        .collect()
}

/// **Clustering finds the known groups** (FT-26.3): items whose boxes, each
/// padded by 3 points, meet are one drawing, and every other pair is two —
/// over built pages whose figures are known:
///
/// - two diagrams apart, a stroke and a fill each, are two drawings;
/// - squares 5 points apart are one, and 6 apart too, their padded boxes
///   meeting edge on edge, while 7 apart are two;
/// - a dashed line drawn as separate strokes, 4 points apart, is one;
/// - a hairline 2 points over a diagram's edge joins it, one 60 points over
///   it does not;
/// - a page-wide frame and a background, each a page frame, are a drawing
///   each, and join neither the diagrams inside them nor each other, so the
///   diagrams stay two;
/// - a clip, a fill in a layer that is off and a fill its clip leaves nothing
///   of take no part, and the drawings are numbered by their first item.
#[test]
fn clustering_finds_the_known_groups() {
    assert_eq!((DRAWING_PADDING, FRAME_SHARE), (3.0, 0.8));

    let apart = "1 w 10 10 m 50 10 l 50 50 l S 20 20 10 10 re f \
                 100 100 m 140 100 l 140 140 l S 110 110 10 10 re f";
    assert_eq!(
        drawings_of(apart),
        [vec![0, 1], vec![2, 3]],
        "two diagrams apart"
    );
    let page = read(&drawn(apart), &VectorOptions::default());
    assert_eq!(
        page.drawings[0].bbox,
        (9.5, 9.5, 50.5, 50.5),
        "the union of its items' boxes, the stroke's grown by half its width"
    );

    let padding = "10 10 20 20 re f 35 10 20 20 re f 61 10 20 20 re f 88 10 20 20 re f";
    assert_eq!(
        drawings_of(padding),
        [vec![0, 1, 2], vec![3]],
        "5 and 6 points apart join, edges included; 7 apart do not"
    );

    let dashed = "1 w 10 100 m 14 100 l S 18 100 m 22 100 l S 26 100 m 30 100 l S \
                  34 100 m 38 100 l S";
    assert_eq!(
        drawings_of(dashed),
        [vec![0, 1, 2, 3]],
        "a dashed line's pieces"
    );

    let hairline = "50 50 40 40 re f 0 w 50 92 m 90 92 l S 50 150 m 90 150 l S";
    assert_eq!(
        drawings_of(hairline),
        [vec![0, 1], vec![2]],
        "a hairline at a diagram's edge joins it"
    );

    let framed = "0.9 g 0 0 200 200 re f 0 g 1 w 5 5 190 190 re S \
                  20 20 30 30 re f 120 120 30 30 re f";
    assert_eq!(
        drawings_of(framed),
        [vec![0], vec![1], vec![2], vec![3]],
        "a background and a frame are page frames: a drawing each, joining nothing"
    );
    // The same frame shrunk to three quarters of the page is a figure, and
    // takes the diagram it meets with it.
    let small = "1 w 25 25 150 150 re S 20 20 30 30 re f 120 120 30 30 re f";
    assert_eq!(drawings_of(small), [vec![0, 1, 2]], "no frame: one figure");

    let excluded = "q 0 0 200 200 re W n 10 10 20 20 re f Q \
                    /OC /Off BDC 31 10 20 20 re f EMC \
                    q 150 150 1 1 re W n 0 0 10 10 re f Q 35 10 20 20 re f";
    let page = read(&drawn(excluded), &VectorOptions::default());
    let kinds: Vec<ItemKind> = page.items.iter().map(|item| item.kind).collect();
    assert_eq!(
        kinds,
        [
            ItemKind::Clip,
            ItemKind::Fill,
            ItemKind::Fill,
            ItemKind::Clip,
            ItemKind::Fill,
            ItemKind::Fill
        ]
    );
    assert_eq!(page.items[4].visible, None, "its clip leaves nothing of it");
    let drawings: Vec<Vec<usize>> = page.drawings.iter().map(|d| d.items.clone()).collect();
    assert_eq!(
        drawings,
        [vec![1, 5]],
        "the hidden fill between them joins nothing, and clips are no figures"
    );
}
