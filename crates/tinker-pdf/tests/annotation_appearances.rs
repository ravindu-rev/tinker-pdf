//! Annotation appearance streams reach the page correctly (12.5.5, 8.10.2).
//!
//! An appearance stream is a form XObject, and a form XObject is clipped to
//! its `/BBox`. Plenty of real appearance streams paint outside theirs —
//! the box is often the *intended* extent rather than the drawn one — so
//! without the clip an annotation spills across the page over content that
//! has nothing to do with it. It looks like a rendering bug in the page, not
//! in the annotation, which is why it takes so long to find.
//!
//! And an annotation draws only where its flags and its `/OC` say, for the
//! render's usage (12.5.3, `docs/design/render-usage.md`): each case is held
//! to its twin — the page with the annotation dropped where the usage hides
//! it, and with its flags cleared but for `/Print` where it draws — byte for
//! byte, directly and from a display list.
//!
//! And an annotation with no appearance is given the look
//! `docs/design/annotation-looks.md` states for it, where the standard names a
//! picture and draws none: each is held to the geometry that document gives,
//! computed again here from its numbers and the dictionary's entries.

use tinker_pdf::{
    Band, BandSink, BandedPage, Bitmap, BlendMode, CommandStream, Cull, Document, ImageData,
    ItemKind, LayerOptions, NotDrawn, Parallelism, RenderOptions, RenderPartError, RenderWarning,
    SeparationOptions, StampPlacement, SvgOptions, SvgWarning, Usage, VectorOptions, VectorScope,
};
use tinker_pdf_cos::{Dict, Name, ObjRef, Object, Rect};

mod look_support;
mod render_support;
mod written_support;
use look_support::{
    between, bytes, curvy_objects, edited, near, page_file, pdf_file, stream_object, unlooked,
    Look, FIRST_OBJECT, WHITE,
};
use render_support::{placed_page, raw_pdf, raw_stream, same_picture, PLACED_FIT, PLACED_RECT};

fn render(bytes: Vec<u8>) -> tinker_pdf::Bitmap {
    Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default())
}

fn pixel(bitmap: &tinker_pdf::Bitmap, x: u32, y: u32) -> (u8, u8, u8) {
    let at = (y as usize) * bitmap.stride + (x as usize) * bitmap.components();
    let p = bitmap.data.get(at..at + 3).unwrap_or(&[255, 255, 255]);
    (p[0], p[1], p[2])
}

/// A 40×40 page with one annotation in the lower-left 20×20, whose appearance
/// stream fills a rectangle four times the size of its own bounding box.
fn document(appearance_fill: &str, bbox: &str, rect: &str) -> Vec<u8> {
    let stream = format!("1 0 0 rg {appearance_fill}");
    let page = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
   /Annots [5 0 R] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 0 >>\nstream\n\nendstream\nendobj\n\
5 0 obj\n<< /Type /Annot /Subtype /Square /Rect [{rect}]\n\
   /AP << /N 6 0 R >> >>\nendobj\n\
6 0 obj\n<< /Type /XObject /Subtype /Form /BBox [{bbox}]\n\
   /Length {} >>\nstream\n{stream}\nendstream\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
        stream.len()
    );
    page.into_bytes()
}

/// The headline: paint outside the box, and none of it reaches the page.
///
/// The appearance fills 0..40 in form space while its box is 0..20. Fitting
/// maps the *box* onto `/Rect`, so without a clip the fill covers four times
/// the annotation's rectangle — the whole page, here.
#[test]
fn an_appearance_stream_is_clipped_to_its_bounding_box() {
    let bytes = document("0 0 40 40 re f", "0 0 20 20", "0 0 20 20");
    let bitmap = render(bytes);

    // Inside the annotation's rectangle, which is the lower-left quarter.
    // Device space puts y=0 at the top, so the lower-left of the page is the
    // bottom-left of the bitmap.
    let inside = pixel(&bitmap, 10, bitmap.height - 10);
    assert!(
        inside.0 > 200 && inside.1 < 60,
        "the annotation draws inside its rectangle, got {inside:?}"
    );

    // Outside it — the upper-right quarter — must be untouched.
    let outside = pixel(&bitmap, 30, 10);
    assert!(
        outside.0 > 200 && outside.1 > 200 && outside.2 > 200,
        "and nothing spilled outside, got {outside:?}"
    );
}

/// A stream that stays inside its box is unaffected, which is what says the
/// clip is a clip and not a crop of the annotation itself.
#[test]
fn an_appearance_stream_inside_its_box_is_untouched() {
    let bytes = document("0 0 20 20 re f", "0 0 20 20", "0 0 20 20");
    let bitmap = render(bytes);

    for (x, y) in [(2u32, 2u32), (10, 10), (17, 17)] {
        let there = pixel(&bitmap, x, bitmap.height - 1 - y);
        assert!(
            there.0 > 200 && there.1 < 60,
            "({x}, {y}) is inside the box and inside the rectangle: {there:?}"
        );
    }
}

/// The clip is in *form* space, so it has to survive the fitting transform
/// that maps the box onto a rectangle of a different size. Clipping in the
/// wrong space is the subtle version of this bug: the annotation renders,
/// just with the wrong part of it showing.
#[test]
fn the_clip_survives_being_fitted_to_a_different_rectangle() {
    // A 10-unit box scaled up onto a 20-unit rectangle.
    let bytes = document("0 0 40 40 re f", "0 0 10 10", "0 0 20 20");
    let bitmap = render(bytes);

    let inside = pixel(&bitmap, 10, bitmap.height - 10);
    assert!(
        inside.0 > 200 && inside.1 < 60,
        "the annotation still fills its rectangle after scaling, got {inside:?}"
    );

    let outside = pixel(&bitmap, 30, 10);
    assert!(
        outside.0 > 200 && outside.1 > 200 && outside.2 > 200,
        "and still does not spill, got {outside:?}"
    );
}

/// A form with no bounding box has nothing to clip to, and refusing to draw
/// it would lose annotations that render fine everywhere else (ruling 2).
#[test]
fn an_appearance_without_a_box_still_draws() {
    let bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
   /Annots [5 0 R] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 0 >>\nstream\n\nendstream\nendobj\n\
5 0 obj\n<< /Type /Annot /Subtype /Square /Rect [0 0 20 20]\n\
   /AP << /N 6 0 R >> >>\nendobj\n\
6 0 obj\n<< /Type /XObject /Subtype /Form /Length 22 >>\n\
stream\n1 0 0 rg 0 0 20 20 re f\nendstream\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n";

    let bitmap = render(bytes.to_vec());
    let there = pixel(&bitmap, 10, bitmap.height - 10);
    assert!(
        there.0 > 200 && there.1 < 60,
        "it draws where its own matrix puts it, got {there:?}"
    );
}

/// A bounding box holding an infinity or a NaN must not be written into a
/// content stream: `NaN` is not a number to a PDF lexer, it is a syntax error
/// that throws away everything after it.
#[test]
fn a_degenerate_bounding_box_does_not_corrupt_the_stream() {
    for bbox in ["0 0 1e9999 20", "0 0 20 20", "-1e9999 0 20 20"] {
        let bytes = document("0 0 20 20 re f", bbox, "0 0 20 20");
        let bitmap = render(bytes);
        assert_eq!(bitmap.data.len() % bitmap.stride, 0, "for /BBox [{bbox}]");
    }
}

// ---- what a stream leaves set --------------------------------------------------

/// A 40 x 40 page with two annotations: the first's appearance is `first` and has no box,
/// and the second's is `second`, in a box of 20 by 20 that lands in the page's upper right.
fn two_annotated(first: &str, second: &str) -> Document {
    let font =
        "/Resources << /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >>";
    let annotation = |rect: &str, form: u32| {
        format!("<< /Type /Annot /Subtype /Stamp /Rect [{rect}] /AP << /N {form} 0 R >> >>")
    };
    let form = |entries: &str, content: &str| {
        let entries = format!("/Type /XObject /Subtype /Form {entries} {font}");
        raw_stream(&entries, content.as_bytes())
    };
    let bytes = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Annots [{} {}] >>",
            annotation("0 0 20 20", 4),
            annotation("20 20 40 40", 5),
        )
        .into_bytes(),
        form("", first),
        form("/BBox [0 0 20 20]", second),
    ]);
    Document::open(bytes).expect("it opens")
}

/// The elements of an SVG, each clip one names written out in place of its id:
/// a clip nothing is drawn under is defined where it was set and nowhere else.
fn elements(markup: &str) -> Vec<String> {
    let (defined, body) = markup.split_once("</defs>").unwrap_or(("", markup));
    let clips: Vec<(&str, &str)> = defined
        .lines()
        .filter_map(|line| line.strip_prefix("<clipPath id=\"")?.split_once('"'))
        .collect();
    let written_out = |line: &str| {
        let latest_first = clips.iter().rev();
        latest_first.fold(line.to_string(), |line, (id, clip)| {
            line.replace(&format!("#{id})"), clip)
        })
    };
    body.lines().map(written_out).collect()
}

/// What each door makes of the page: a render, a replay of its display list and
/// of its command stream, all three without its text too, its SVG, its vector data and
/// its marks.
#[track_caller]
fn drawn_alike(left: &Document, closed: &Document, what: &str) {
    let page = |document: &Document| document.page(0).expect("a page");
    let (left, closed) = (page(left), page(closed));
    let red = |bitmap: &tinker_pdf::Bitmap| {
        let pixels = bitmap.data.chunks_exact(bitmap.components());
        pixels.filter(|pixel| pixel[..] == [255, 0, 0]).count()
    };
    let list = left.display_list();
    let stream = CommandStream::parse(&left.command_stream()).expect("it reads");
    for cull in [Cull::NONE, Cull::NO_TEXT] {
        let options = RenderOptions {
            cull,
            ..RenderOptions::default()
        };
        let expected = closed.render(&options);
        assert!(red(&expected) > 300, "{what}: both annotations are drawn");
        let stepped = list.render_progressively(&options);
        for (door, drawn) in [
            ("rendered", left.render(&options)),
            ("replayed", list.render(&options)),
            ("replayed in steps", stepped.finish()),
            ("replayed from its stream", stream.render(&options)),
        ] {
            let what = format!("{what}, {door} without {cull:?}");
            same_picture(drawn, expected.clone(), &what);
        }
    }
    let options = RenderOptions::default();
    assert_eq!(left.analysis(&options), closed.analysis(&options), "{what}");
    let svg = |page: &tinker_pdf::Page| elements(&page.to_svg(&SvgOptions::default()).markup);
    assert_eq!(svg(&left), svg(&closed), "{what}");
    let clips = |page: &tinker_pdf::Page| {
        let data = page.vector_data(&VectorOptions::default());
        let items = data
            .items
            .into_iter()
            .filter(|item| item.kind == ItemKind::Fill);
        let items = items.map(|item| (item.clips.len(), item.soft_mask, item.glyph));
        items.collect::<Vec<_>>()
    };
    assert_eq!(clips(&left), clips(&closed), "{what}");
}

/// 8.4.1 begins a page in a state of its own, and an appearance is painted over the page
/// (12.5.5): what another appearance left clipped or open when it ended says nothing of
/// it, as what the page's content left does not.
#[test]
fn what_an_appearance_leaves_set_does_not_reach_the_next() {
    let red = "1 0 0 rg 0 0 20 20 re f";
    let text = "BT /F 9 Tf 3 3 Td (abc) Tj ET 1 0 0 rg 4 0 16 20 re f";
    for (left, close) in [
        ("0 0 5 5 re W n", ""),
        ("0 0 5 5 re W* n q", " Q"),
        ("BT /F 20 Tf 7 Tr 1 1 Td (x) Tj", " ET"),
        ("q BT /F 20 Tf 7 Tr 1 1 Td (x) Tj", " ET Q"),
        ("BT /F 20 Tf 7 Tr 1 1 Td (x) Tj ET", ""),
    ] {
        let page = |content: &str| two_annotated(&format!("{red} {content}"), text);
        let closed = page(&format!("q {left}{close} Q"));
        drawn_alike(&page(left), &closed, &format!("an appearance's {left:?}"));
    }
}

/// A `Q` with no `q` restores nothing (8.4.2), and 8.10.2's clip to the form's
/// box is not the content's to take off.
#[test]
fn an_appearance_s_own_restores_leave_its_box_in_force() {
    let fills = "1 0 0 rg -9 -9 60 60 re f";
    let red = "1 0 0 rg 0 0 20 20 re f";
    for stray in ["Q", "Q Q", "q Q Q"] {
        let stray = two_annotated(red, &format!("0 g {stray} {fills}"));
        let none = two_annotated(red, &format!("0 g {fills}"));
        drawn_alike(&stray, &none, "a restore too many");
    }
}

/// **An appearance that brings no resources names things in the page's**, as a form that
/// the page draws does (7.8.3, 8.10.1): a form, a space and a font, at every door. One that
/// brings some has those alone, if there is nothing in them.
#[test]
fn an_appearance_that_brings_no_resources_draws_in_the_pages() {
    let names = "/Resources << /XObject << /Fm 6 0 R >> /ColorSpace << /Red [/Separation /Red \
        /DeviceRGB << /FunctionType 2 /Domain [0 1] /N 1 /C0 [1 1 1] /C1 [1 0 0] >>] >> \
        /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >>";
    let document = |page: &str, appearance: &str| {
        let content = "/Fm Do /Red cs 1 scn 20 0 20 20 re f BT /F 9 Tf 2 24 Td (abc) Tj ET";
        let form = |entries: &str, content: &str| {
            let entries = format!("/Type /XObject /Subtype /Form /BBox [0 0 40 40] {entries}");
            raw_stream(&entries, content.as_bytes())
        };
        let bytes = raw_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Annots [4 0 R] {page} >>")
                .into_bytes(),
            b"<< /Type /Annot /Subtype /Stamp /Rect [0 0 40 40] /AP << /N 5 0 R >> >>".to_vec(),
            form(appearance, content),
            form("", "1 0 0 rg 0 0 20 20 re f"),
        ]);
        Document::open(bytes).expect("it opens")
    };
    let none = "/Resources << >>";
    let (lacks, brings) = (document(names, ""), document(none, names));
    drawn_alike(&lacks, &brings, "the names of the page");
    let options = RenderOptions::default();
    let alone = |document: &Document| {
        let page = document.page(0).expect("a page");
        page.render_annotation(0, &options).expect("it draws")
    };
    same_picture(alone(&lacks), alone(&brings), "by itself");

    let has_none = document(names, none)
        .page(0)
        .expect("a page")
        .render(&options);
    let mut pixels = has_none.data.chunks_exact(has_none.components());
    assert!(pixels.all(|pixel| pixel[..] != [255, 0, 0]));
}

// ---- the flags and the usage (RC-13.3) ----------------------------------------

/// A 60 x 40 page with a grey bar of its own and, where `annotation` is
/// some, one annotation over its right half — `annotation` its own entries,
/// `/Subtype`, `/F` and `/OC` among them — whose appearance fills a red
/// square. The catalog lists two groups, `7 0 R` "Notes", which `/D` turns
/// off, and `8 0 R` "Shown", which it leaves on.
fn flagged_page(annotation: Option<&str>) -> Vec<u8> {
    let content = "0.5 g 2 2 20 10 re f";
    let appearance = "1 0 0 rg 0 0 20 20 re f";
    let annots = if annotation.is_some() {
        "/Annots [5 0 R]"
    } else {
        ""
    };
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [7 0 R 8 0 R] \
/D << /OFF [7 0 R] >> >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 40] {annots} /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /Annot {} /Rect [30 10 50 30] /AP << /N 6 0 R >> >>\nendobj\n\
6 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length {} >>\n\
stream\n{appearance}\nendstream\nendobj\n\
7 0 obj\n<< /Type /OCG /Name (Notes) >>\nendobj\n\
8 0 obj\n<< /Type /OCG /Name (Shown) >>\nendobj\n\
trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        annotation.unwrap_or_default(),
        appearance.len(),
    )
    .into_bytes()
}

/// The usages a render can name, and none.
const USAGES: [Option<Usage>; 4] = [
    None,
    Some(Usage::View),
    Some(Usage::Print),
    Some(Usage::Export),
];

/// **Each flag draws as its usage says** (12.5.3 Table 167, as
/// `docs/design/render-usage.md` reads it): `/Hidden`, `/Print`, `/NoView`,
/// `/Print` with `/NoView`, `/Print` clear, `/Invisible` on a known subtype,
/// an unknown one and none, and an `/OC` on and off, each in every usage —
/// no usage, view, print and export — equal to its twin byte for byte: the
/// page with the annotation dropped where the usage hides it, and with its
/// flags cleared but for `/Print` and its `/OC` taken off where it draws;
/// directly and from a display list recorded for that usage, whose warnings
/// are the direct render's. A view, an export and no usage draw alike, a
/// print render only what `/Print` sets, and an annotation its layer hides is
/// reported by the layer's name.
#[test]
fn each_flag_draws_as_its_usage_says() {
    // (what, the annotation's entries, drawn on the screen, drawn in print)
    let cases = [
        ("Hidden", "/Subtype /Square /F 6", false, false),
        ("Print", "/Subtype /Square /F 4", true, true),
        ("NoView", "/Subtype /Square /F 32", false, false),
        ("Print with NoView", "/Subtype /Square /F 36", false, true),
        ("Print clear", "/Subtype /Square", true, false),
        (
            "Invisible on a known subtype",
            "/Subtype /Square /F 5",
            true,
            true,
        ),
        (
            "Invisible on an unknown subtype",
            "/Subtype /Gizmo /F 5",
            false,
            false,
        ),
        ("Invisible with no subtype", "/F 5", false, false),
        ("an /OC on", "/Subtype /Square /F 4 /OC 8 0 R", true, true),
        (
            "an /OC off",
            "/Subtype /Square /F 4 /OC 7 0 R",
            false,
            false,
        ),
    ];
    let open = |bytes: Vec<u8>| Document::open(bytes).expect("it opens");
    let dropped = open(flagged_page(None));
    let plain = open(flagged_page(Some("/Subtype /Square /F 4")));
    let options = |usage| RenderOptions {
        usage,
        ..RenderOptions::default()
    };
    for usage in USAGES {
        let shown = plain.page(0).expect("a page").render(&options(usage));
        let none = dropped.page(0).expect("a page").render(&options(usage));
        assert_ne!(
            shown.data, none.data,
            "{usage:?}: the twins differ by the annotation"
        );
    }
    let notes = RenderWarning::HiddenOptionalContent {
        layer: "Notes".to_string(),
    };
    for (what, entries, screen, print) in cases {
        let document = open(flagged_page(Some(entries)));
        let page = document.page(0).expect("a page");
        for usage in USAGES {
            let options = options(usage);
            let draws = if usage == Some(Usage::Print) {
                print
            } else {
                screen
            };
            let twin_document = if draws { &plain } else { &dropped };
            let twin = twin_document.page(0).expect("a page").render(&options);
            let direct = page.render(&options);
            assert!(
                direct.data == twin.data,
                "{what}, {usage:?}: the page is not its twin, which {} the annotation",
                if draws { "draws" } else { "drops" }
            );
            let listed = page.display_list_for(usage).render(&options);
            assert!(
                listed.data == twin.data,
                "{what}, {usage:?}: the display list is not the twin"
            );
            assert_eq!(listed.warnings, direct.warnings, "{what}, {usage:?}");
            assert_eq!(
                direct.warnings.contains(&notes),
                what == "an /OC off",
                "{what}, {usage:?}: only the hidden layer is reported: {:?}",
                direct.warnings
            );
        }
    }
}

// ---- `/NoZoom` and `/NoRotate` (RC-13.4) --------------------------------------

/// `m` and then `n`, as matrices compose in PDF's row-vector order.
fn then(m: [f64; 6], n: [f64; 6]) -> [f64; 6] {
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    ]
}

/// What 12.5.3 places an appearance on `rect` by, from the clause: about
/// `P`, `rect`'s upper-left corner in default user space, `/NoZoom` scaled by
/// `1 / magnification` and `/NoRotate` turned counter-clockwise by the page's
/// `/Rotate` — `P` moved to the origin, scaled and turned there, and moved
/// back. A quarter turn's cosine and sine are written out, not computed.
fn placement(
    rect: [f64; 4],
    magnification: f64,
    rotation: u16,
    zoom: bool,
    turn: bool,
) -> [f64; 6] {
    let s = if zoom { 1.0 / magnification } else { 1.0 };
    let (cos, sin) = match (turn, rotation) {
        (true, 90) => (0.0, 1.0),
        (true, 180) => (-1.0, 0.0),
        (true, 270) => (0.0, -1.0),
        _ => (1.0, 0.0),
    };
    let (px, py) = (rect[0], rect[3]);
    let there = [1.0, 0.0, 0.0, 1.0, -px, -py];
    let turned = [s * cos, s * sin, -s * sin, s * cos, 0.0, 0.0];
    let back = [1.0, 0.0, 0.0, 1.0, px, py];
    then(then(there, turned), back)
}

/// The axis-aligned box `[x0, y0, x1, y1]` of `[0 0 40 40]` through `m`.
fn bounds(m: [f64; 6]) -> [f64; 4] {
    let corners = [(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)]
        .map(|(x, y)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]));
    corners.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[x0, y0, x1, y1], &(x, y)| [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
    )
}

/// **`/NoZoom` and `/NoRotate` keep their fixed corner** (12.5.3, RC-13.4):
/// at magnifications 0.5, 1 and 2, on a page whose `/Rotate` is 0, 90, 180
/// and 270, an annotation flagged `/NoZoom`, `/NoRotate` or both equals its
/// twin — an unflagged one whose `/Matrix` is the fit composed with the
/// placement the clause gives there and whose `/Rect` is that placement's box
/// — byte for byte, directly, from a display list, and alone through
/// `render_annotation`, whose viewport is the placed box. Where the flags
/// move nothing — magnification 1 for `/NoZoom`, an unturned page for
/// `/NoRotate` — the flagged page is the unflagged one, and so is every page
/// at every magnification where nothing is flagged.
#[test]
fn no_zoom_and_no_rotate_keep_their_fixed_corner() {
    let open = |bytes: Vec<u8>| Document::open(bytes).expect("it opens");
    for rotation in [0u16, 90, 180, 270] {
        let unflagged = open(placed_page(rotation, 4, PLACED_RECT, None));
        let unflagged = unflagged.page(0).expect("a page");
        let plain = unflagged.render(&RenderOptions::default());
        for magnification in [0.5, 1.0, 2.0] {
            let options = RenderOptions {
                magnification,
                ..RenderOptions::default()
            };
            assert!(
                unflagged.render(&options).data == plain.data,
                "/Rotate {rotation}: an unflagged page at magnification {magnification}"
            );
            for (what, flags, zoom, turn) in [
                ("NoZoom", 8, true, false),
                ("NoRotate", 16, false, true),
                ("NoZoom and NoRotate", 24, true, true),
            ] {
                let case = format!("{what}, /Rotate {rotation}, magnification {magnification}");
                let placed = then(
                    PLACED_FIT,
                    placement(PLACED_RECT, magnification, rotation, zoom, turn),
                );
                let flagged = open(placed_page(rotation, 4 | flags, PLACED_RECT, None));
                let flagged = flagged.page(0).expect("a page");
                let twin = open(placed_page(rotation, 4, bounds(placed), Some(placed)));
                let twin = twin.page(0).expect("a page");
                let want = twin.render(&options);
                let direct = flagged.render(&options);
                assert!(direct.data == want.data, "{case}: the page is not its twin");
                let listed = flagged.display_list().render(&options);
                assert!(
                    listed.data == want.data,
                    "{case}: the display list is not the twin"
                );
                let alone = flagged
                    .render_annotation(0, &options)
                    .unwrap_or_else(|why| panic!("{case}: {why}"));
                let twin_alone = twin
                    .render_annotation(0, &options)
                    .unwrap_or_else(|why| panic!("{case}: the twin, {why}"));
                assert_eq!(
                    (alone.width, alone.height),
                    (twin_alone.width, twin_alone.height),
                    "{case}: the part's viewport is the placed box"
                );
                assert!(
                    alone.data == twin_alone.data,
                    "{case}: the part is not its twin's"
                );
                let moves = (zoom && magnification != 1.0) || (turn && rotation != 0);
                assert_eq!(
                    direct.data != plain.data,
                    moves,
                    "{case}: the flags move the annotation exactly where the clause moves it"
                );
            }
        }
    }
}

/// **A text annotation, a sticky note, keeps its size and stands upright** whatever its
/// flags say (12.5.6.4: it behaves as if `NoZoom` and `NoRotate` were always set): it is
/// drawn as another annotation that has both is, on its page, from a display list and
/// alone. Its flags are read as they are stated.
#[test]
fn a_text_annotation_keeps_its_size_and_stands_upright() {
    for rotation in [0u16, 90, 180, 270] {
        let page = |flags: i64| placed_page(rotation, flags, PLACED_RECT, None);
        let flagged = Document::open(page(4 | 8 | 16)).expect("it opens");
        let flagged = flagged.page(0).expect("a page");
        let note = String::from_utf8(page(4)).expect("ASCII");
        let note = note.replacen("/Subtype /Square", "/Subtype /Text  ", 1);
        let note = Document::open(note.into_bytes()).expect("it opens");
        let note = note.page(0).expect("a page");
        let stated = note.annotations();
        assert_eq!(stated[0].flags.raw(), 4, "/Rotate {rotation}");
        for magnification in [0.5, 1.0, 2.0] {
            let options = RenderOptions {
                magnification,
                ..RenderOptions::default()
            };
            let case = format!("/Rotate {rotation}, magnification {magnification}");
            let want = flagged.render(&options);
            assert!(note.render(&options).data == want.data, "{case}");
            let listed = note.display_list().render(&options);
            assert!(listed.data == want.data, "{case}: from a display list");
            let [note, flagged] = [&note, &flagged].map(|page| {
                let alone = page.render_annotation(0, &options);
                let alone = alone.unwrap_or_else(|why| panic!("{case}: {why}"));
                (alone.width, alone.height, alone.data)
            });
            assert!(note == flagged, "{case}: alone");
        }
    }
}

// ---- blend modes (ISO 32000-2 12.5.5) -------------------------------------------

/// The page's ground, and the two colours an appearance paints: the first on its left,
/// the second on its right, and the second over the first in the middle.
const GROUND: [f64; 3] = [0.4, 0.8, 0.6];
const FIRST: [f64; 3] = [0.6, 0.4, 0.8];
const SECOND: [f64; 3] = [0.2, 1.0, 0.4];

/// A 60 by 40 page of the ground, and an annotation in [10 10 50 30] whose appearance
/// paints past its `/BBox` on every side: the annotation has `entries` besides, the
/// form has `form`, and the second colour is painted in the graphics state `state`.
fn blended_page(entries: &str, form: &str, state: &str) -> Vec<u8> {
    let resources = graphics_state(state);
    ground_page(
        "/Resources << >> /Annots [5 0 R]",
        "",
        &[
            format!(
                "<< /Type /Annot /Subtype /Square /Rect [10 10 50 30] /AP << /N 6 0 R >> \
                 {entries} >>"
            )
            .into_bytes(),
            stream_object(
                &format!("/Type /XObject /Subtype /Form /BBox [0 0 40 20] {form} {resources}"),
                painted().as_bytes(),
            ),
        ],
    )
}

/// The page [`blended_page`] is where its appearance is its elements: each of them
/// painted on the page itself.
fn page_of_elements(state: &str) -> Vec<u8> {
    let elements = format!("q 1 0 0 1 10 10 cm 0 0 40 20 re W n {} Q", painted());
    ground_page(&graphics_state(state), &elements, &[])
}

/// A 60 by 40 page of `entries` that paints the ground and then `content`, and
/// `objects`, from object 5 on.
fn ground_page(entries: &str, content: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    let content = format!("{} rg 0 0 60 40 re f {content}", operands(GROUND));
    let mut all = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 40] /Contents 4 0 R {entries} >>")
            .into_bytes(),
        stream_object("", content.as_bytes()),
    ];
    all.extend_from_slice(objects);
    pdf_file(&all)
}

/// The operands `rg` sets a colour by.
fn operands(colour: [f64; 3]) -> String {
    colour.map(|part| part.to_string()).join(" ")
}

/// Resources whose `/GS` is `state`.
fn graphics_state(state: &str) -> String {
    format!("/Resources << /ExtGState << /GS << {state} >> >> >>")
}

/// The first colour, and the second over it in `/GS`.
fn painted() -> String {
    format!(
        "{} rg -30 -30 60 200 re f\n/GS gs {} rg 20 -30 200 200 re f",
        operands(FIRST),
        operands(SECOND)
    )
}

/// The rows a render in bands hands over, one after another.
#[derive(Default)]
struct Rows(Vec<u8>);

impl BandSink for Rows {
    fn begin(&mut self, _: &BandedPage) -> std::io::Result<()> {
        Ok(())
    }

    fn band(&mut self, band: &Band<'_>) -> std::io::Result<()> {
        self.0.extend_from_slice(band.data);
        Ok(())
    }

    fn end(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The page of `file`, which every way there is of drawing it draws alike, and says the
/// same of: whole, on threads, a step at a time and in bands, from the page and from its
/// display list, and from its command stream.
#[track_caller]
fn drawn_every_way(file: &[u8], what: &str) -> Bitmap {
    let document = Document::open(file.to_vec()).expect("it opens");
    let page = document.page(0).expect("a page");
    let list = page.display_list();
    let options = RenderOptions::default();
    let threads = RenderOptions {
        parallelism: Parallelism::Threads(4),
        ..options.clone()
    };
    let direct = page.render(&options);
    let stream = CommandStream::parse(&page.command_stream()).expect("it parses");
    let mut ways = vec![
        ("on threads", page.render(&threads)),
        ("in steps", page.render_progressively(&options).finish()),
        ("listed", list.render(&options)),
        ("listed, on threads", list.render(&threads)),
        (
            "listed, in steps",
            list.render_progressively(&options).finish(),
        ),
        ("from its command stream", stream.render(&options)),
    ]
    .into_iter()
    .map(|(way, bitmap)| (way, bitmap.data, bitmap.warnings))
    .collect::<Vec<_>>();
    let [mut bands, mut listed] = [Rows::default(), Rows::default()];
    let banded = page.render_into(&options, 7, &mut bands).expect("its rows");
    let replayed = list
        .render_into(&options, 7, &mut listed)
        .expect("its rows");
    ways.extend([
        ("in bands", bands.0, banded.warnings),
        ("listed, in bands", listed.0, replayed.warnings),
    ]);
    for (way, data, warnings) in ways {
        assert!(data == direct.data, "{what}: {way}");
        assert_eq!(warnings, direct.warnings, "{what}: {way}");
    }
    direct
}

/// **An appearance is painted as one object in the blend mode its annotation's
/// dictionary gives** (12.5.5): the page under each of its colours is mixed with the
/// one on top alone, by the mode's own formula (11.3.5), and nothing is drawn outside
/// its `/BBox`. `Normal`, its other name, no name and one no table lists replace the
/// page.
///
/// The form's `/Group` says whether what is inside it starts from the page: a colour
/// that is itself multiplied multiplies nothing in an isolated group, and the page in
/// another, before the group does. Every way of drawing the page does so, and where a
/// flag places the annotation too.
#[test]
fn an_annotation_is_painted_in_its_blend_mode() {
    type Mode = fn(f64, f64) -> f64;
    let normal: Mode = |_, s| s;
    let multiply: Mode = |b, s| b * s;
    let is_painted = |entries: &str, form: &str, state: &str, mode: Mode, second: Mode| {
        let what = format!("{entries} {form} {state}");
        let bitmap = drawn_every_way(&blended_page(entries, form, state), &what);
        let mixed = |mode: Mode, under: [f64; 3], over: [f64; 3]| {
            [0, 1, 2].map(|part| mode(under[part], over[part]))
        };
        let first = mixed(mode, GROUND, FIRST);
        let both = if state.is_empty() {
            SECOND
        } else {
            mixed(second, FIRST, SECOND)
        };
        let alone = if state.is_empty() || form.contains("/I true") {
            SECOND
        } else {
            mixed(second, GROUND, SECOND)
        };
        for (at, want) in [
            ((5, 20), GROUND),
            ((55, 20), GROUND),
            ((20, 5), GROUND),
            ((40, 35), GROUND),
            ((12, 12), first),
            ((28, 28), first),
            ((32, 12), mixed(mode, GROUND, both)),
            ((38, 28), mixed(mode, GROUND, both)),
            ((42, 12), mixed(mode, GROUND, alone)),
            ((48, 28), mixed(mode, GROUND, alone)),
        ] {
            let (r, g, b) = pixel(&bitmap, at.0, at.1);
            assert!(
                near([r, g, b], bytes(want), 1),
                "{what}: {at:?} is {:?}, and it is {want:?}",
                [r, g, b]
            );
        }
    };

    for entries in [
        "",
        "/BM /Normal",
        "/BM /Compatible",
        "/BM /Sideways",
        "/BM [/Multiply]",
        "/BM 7",
    ] {
        is_painted(entries, "", "", normal, normal);
    }
    let modes: [(&str, Mode); 6] = [
        ("Multiply", multiply),
        ("Screen", |b, s| b + s - b * s),
        ("Darken", f64::min),
        ("Lighten", f64::max),
        ("Difference", |b, s| (b - s).abs()),
        ("Exclusion", |b, s| b + s - 2.0 * b * s),
    ];
    for (name, mode) in modes {
        // As it is, and with `/NoZoom`, which has it placed when it is drawn.
        for flags in ["", "/F 8"] {
            is_painted(&format!("/BM /{name} {flags}"), "", "", mode, normal);
        }
        for form in [
            "",
            "/Group << /S /Transparency >>",
            "/Group << /S /Transparency /I true >>",
        ] {
            is_painted(
                &format!("/BM /{name}"),
                form,
                "/BM /Multiply",
                mode,
                multiply,
            );
        }
    }
}

/// **A highlight is blended once.** The look this engine gives one multiplies by itself,
/// and leaves that to whoever draws it where the annotation's `/BM` names a mode
/// (12.5.5): the page under it is mixed with its colour by the one formula, and as far
/// as its opacity goes.
#[test]
fn a_highlight_is_blended_once() {
    type Mode = fn(f64, f64) -> f64;
    let multiply: Mode = |b, s| b * s;
    let modes: [(&str, Mode); 7] = [
        ("", multiply),
        ("/BM /Normal", multiply),
        ("/BM /Sideways", multiply),
        ("/BM /Multiply", multiply),
        ("/BM /Darken", f64::min),
        ("/BM /Screen", |b, s| b + s - b * s),
        ("/BM /Difference", |b, s| (b - s).abs()),
    ];
    for (entries, mode) in modes {
        for opacity in [1.0, 0.5] {
            let highlight = format!(
                "<< /Type /Annot /Subtype /Highlight /Rect [10 10 50 30] /C [{}] /CA {opacity} \
                 /QuadPoints [10 30 50 30 10 10 50 10] {entries} >>",
                operands(FIRST)
            );
            let file = ground_page("/Resources << >>", "", &[highlight.clone().into_bytes()]);
            let document = edited(&highlight, file, |editor| {
                let dict = unlooked(editor, 5);
                editor.add_annotation(0, dict).expect("it is added");
            });
            let bitmap = drawn_every_way(document.cos().bytes(), &highlight);
            let want = [0, 1, 2].map(|part| {
                let under = GROUND[part];
                under + opacity * (mode(under, FIRST[part]) - under)
            });
            for (at, want) in [((5, 20), GROUND), ((12, 12), want), ((48, 28), want)] {
                let (r, g, b) = pixel(&bitmap, at.0, at.1);
                assert!(
                    near([r, g, b], bytes(want), 1),
                    "{highlight}: {at:?} is {:?}, and it is {want:?}",
                    [r, g, b]
                );
            }
        }
    }
}

/// An annotation's `/BM` is an entry of ISO 32000-2, and is read whatever version the
/// document declares.
#[test]
fn a_blend_mode_is_read_in_every_version() {
    let file = blended_page("/BM /Multiply", "", "");
    let drawn = render(file.clone()).data;
    assert!(drawn != render(blended_page("", "", "")).data, "it shows");
    for version in ["1.3", "2.0"] {
        let mut file = file.clone();
        file[5..8].copy_from_slice(version.as_bytes());
        assert!(render(file).data == drawn, "PDF {version}");
    }
}

/// **An appearance is the group its form's `/Group` says it is** (12.5.5), whether or
/// not its annotation has a blend mode. The second colour is painted in a graphics
/// state over the first and over the page: in an isolated group it meets nothing but
/// the first, and in a knockout group nothing but what is under the group (11.4.5,
/// 11.4.6). Each colour here is worked out from 11.4 by hand.
#[test]
fn an_appearance_is_painted_as_the_group_its_form_says_it_is() {
    const MULTIPLY: &str = "/BM /Multiply";
    const HALF: &str = "/ca 0.5";
    const BOTH: &str = "/BM /Multiply /ca 0.5";
    // The second colour multiplied with the page, and with the first; and half of it
    // over each, and half of the first product over the page.
    let page = [0.08, 0.8, 0.24];
    let first = [0.12, 0.4, 0.32];
    let half = [0.3, 0.9, 0.5];
    let half_first = [0.4, 0.7, 0.6];
    let half_page = [0.24, 0.8, 0.42];
    // The annotation's mode, the group, the second colour's state; and the colour of
    // the first alone, of the second over the first, and of the second alone.
    let cases = [
        ("", "/I true", MULTIPLY, [FIRST, first, SECOND]),
        ("", "/K true", MULTIPLY, [FIRST, page, page]),
        ("", "/I true /K true", MULTIPLY, [FIRST, SECOND, SECOND]),
        ("", "/I true", HALF, [FIRST, half_first, half]),
        ("", "/K true", HALF, [FIRST, half, half]),
        ("", "/I true /K true", HALF, [FIRST, half, half]),
        ("", "/K true", BOTH, [FIRST, half_page, half_page]),
        ("", "/I true /K true", BOTH, [FIRST, half, half]),
        // Each group's result multiplied with the page: where it is opaque all of it,
        // and where it is half there half of what the page then is.
        (
            MULTIPLY,
            "/I true",
            MULTIPLY,
            [[0.24, 0.32, 0.48], [0.048, 0.32, 0.192], page],
        ),
        (
            MULTIPLY,
            "/K true",
            MULTIPLY,
            [
                [0.24, 0.32, 0.48],
                [0.032, 0.64, 0.144],
                [0.032, 0.64, 0.144],
            ],
        ),
        (
            MULTIPLY,
            "/I true /K true",
            HALF,
            [[0.24, 0.32, 0.48], half_page, half_page],
        ),
    ];
    for (mode, flags, state, [left, middle, right]) in cases {
        let form = format!("/Group << /S /Transparency {flags} >>");
        // As it is, and with `/NoZoom`, which has it placed when it is drawn.
        for entries in [mode.to_owned(), format!("{mode} /F 8")] {
            let what = format!("{entries} {flags} {state}");
            let bitmap = drawn_every_way(&blended_page(&entries, &form, state), &what);
            for (at, want) in [
                ((5, 20), GROUND),
                ((55, 20), GROUND),
                ((20, 5), GROUND),
                ((40, 35), GROUND),
                ((12, 12), left),
                ((28, 28), left),
                ((32, 12), middle),
                ((38, 28), middle),
                ((42, 12), right),
                ((48, 28), right),
            ] {
                let (r, g, b) = pixel(&bitmap, at.0, at.1);
                assert!(
                    near([r, g, b], bytes(want), 1),
                    "{what}: {at:?} is {:?}, and it is {want:?}",
                    [r, g, b]
                );
            }
        }
    }
}

/// **An appearance that is neither isolated nor a knockout group is its elements,
/// painted one by one** (12.5.5), to the byte: one whose form has no `/Group`, one that
/// says neither or says it by no boolean, and one whose `/Group` is of another kind.
#[test]
fn an_appearance_that_is_no_group_of_its_own_is_its_elements() {
    for state in ["", "/BM /Multiply /ca 0.5"] {
        let elements = render(page_of_elements(state)).data;
        for form in [
            "",
            "/Group << /S /Transparency >>",
            "/Group << /S /Transparency /CS /DeviceCMYK /I false /K false >>",
            "/Group << /S /Transparency /I /true /K 1 >>",
            "/Group << /S /Reference /I true /K true >>",
            "/Group << /I true /K true >>",
        ] {
            let what = format!("{form} {state}");
            let drawn = drawn_every_way(&blended_page("", form, state), &what);
            assert!(drawn.data == elements, "{what}");
        }
    }
}

/// So are the looks this engine makes, a highlight's, which selects its blend mode
/// itself, and those with an opacity among them: each is the page its form's own
/// operators paint.
#[test]
fn the_looks_this_engine_makes_are_their_elements() {
    let annotations = [
        "/Subtype /Highlight /Rect [10 10 90 40] /C [1 1 0] \
         /QuadPoints [10 40 90 40 10 10 90 10]",
        "/Subtype /Square /Rect [10 10 90 90] /C [1 0 0] /IC [0 0 1] /CA 0.5 /BS << /W 9 >>",
        "/Subtype /Ink /Rect [10 10 90 90] /C [0 0.5 0] /CA 0.4 /BS << /W 9 >> \
         /InkList [[20 20 80 80 20 80 80 20]]",
        "/Subtype /Text /Rect [20 20 60 60] /Name /Comment",
        "/Subtype /FreeText /Rect [10 10 90 60] /Contents (AB) /DA (/Cv 20 Tf 0 0 1 rg)",
        "/Subtype /Stamp /Rect [10 10 90 60] /Name /Draft /CA 0.7",
    ];
    for annotation in annotations {
        let mut drawn = Vec::new();
        for is_kept in [true, false] {
            let file = page_file(
                (100.0, 100.0),
                "",
                &[format!("<< /Type /Annot {annotation} >>").into_bytes()],
            );
            let document = edited(annotation, file, |editor| {
                let ground = b"0.9 0.8 0.6 rg 0 0 100 50 re f".to_vec();
                assert!(editor.append_content(0, &ground));
                let dict = unlooked(editor, FIRST_OBJECT);
                let added = editor.add_annotation(0, dict).expect("it is added");
                if is_kept {
                    return;
                }
                // Its form's operators and resources in the page's own place.
                let intern = |name: &[u8]| editor.intern(name);
                let (ap, n, annots) = (intern(b"AP"), intern(b"N"), intern(b"Annots"));
                let added = editor.get(added).and_then(|a| a.as_dict().cloned());
                let look = added.and_then(|a| a.get_dict(ap).and_then(|ap| ap.get_ref(n)));
                let look = look.expect("it has a look");
                let form = editor.get(look).and_then(|f| f.as_dict().cloned());
                let form = form.expect("a form");
                let bbox = form.get(intern(b"BBox")).and_then(Object::as_array);
                let bbox = bbox.and_then(Rect::from_array).expect("its box");
                let (width, height) = (bbox.x1 - bbox.x0, bbox.y1 - bbox.y0);
                let mut operators =
                    format!("q {} {} {width} {height} re W n ", bbox.x0, bbox.y0).into_bytes();
                operators.extend(editor.stream_bytes(look).expect("its operators"));
                operators.extend(b" Q");
                let page = editor.page_ref(0).expect("the page");
                let dict = editor.get(page).and_then(|page| page.as_dict().cloned());
                let dict = dict.expect("its dictionary");
                let entries = dict.iter().filter(|(key, _)| *key != annots);
                let mut dict: Dict = entries.cloned().collect();
                let resources = form.get(Name::RESOURCES).cloned();
                dict.insert(Name::RESOURCES, resources.expect("its resources"));
                editor.put(page, Object::Dict(dict));
                assert!(editor.append_content(0, &operators));
            });
            assert_eq!(
                document.page(0).expect("the page").annotations().len(),
                usize::from(is_kept)
            );
            drawn.push(
                document
                    .page(0)
                    .expect("the page")
                    .render(&RenderOptions::default()),
            );
        }
        assert!(drawn[0].data == drawn[1].data, "{annotation}");
    }
}

/// **What a page's content leaves in force at its end reaches no annotation**: an
/// appearance is composited with the page under "a soft mask of None" (ISO 32000-2
/// 12.5.5), in the graphics state its own stream sets. A page that leaves a clip, a soft
/// mask, a text object that clips by its glyphs or one that knocks out what is painted in
/// it is, every way it is drawn and read, the page that ends each before its annotation.
#[test]
fn what_the_page_leaves_in_force_reaches_no_annotation() {
    let page = |content: &str| {
        let state = graphics_state("/ca 0.5");
        ground_page(
            "/Resources << /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> \
             /T3 8 0 R >> /ExtGState << /Half << /ca 0.5 >> \
             /Masked << /SMask << /S /Luminosity /G 7 0 R >> >> >> >> /Annots [5 0 R]",
            content,
            &[
                b"<< /Type /Annot /Subtype /Square /Rect [10 10 50 30] /AP << /N 6 0 R >> >>"
                    .to_vec(),
                stream_object(
                    &format!("/Type /XObject /Subtype /Form /BBox [0 0 40 20] {state}"),
                    format!("BT ET {}", painted()).as_bytes(),
                ),
                stream_object(
                    "/Type /XObject /Subtype /Form /BBox [0 0 20 40] \
                     /Group << /S /Transparency /CS /DeviceGray >>",
                    b"1 g 0 0 20 40 re f",
                ),
                b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 40 40] \
                  /FontMatrix [1 0 0 1 0 0] /FirstChar 97 /LastChar 97 /Widths [40] \
                  /Encoding << /Type /Encoding /Differences [97 /a] >> \
                  /CharProcs << /a 9 0 R >> /Resources << >> >>"
                    .to_vec(),
                stream_object("", b"40 0 0 0 40 40 d1 5 5 30 30 re f"),
            ],
        )
    };
    let written = |file: &[u8]| {
        let document = Document::open(file.to_vec()).expect("it opens");
        let page = document.page(0).expect("a page");
        let options = SvgOptions::default();
        [page.to_svg(&options), page.display_list().to_svg(&options)].map(|svg| svg.markup)
    };
    let read = |file: &[u8]| {
        let document = Document::open(file.to_vec()).expect("it opens");
        let page = document.page(0).expect("a page");
        let list = page.display_list();
        let options = RenderOptions::default();
        let vectors = VectorOptions {
            annotations: true,
            ..VectorOptions::default()
        };
        [
            ("vector data", format!("{:?}", page.vector_data(&vectors))),
            ("a list's", format!("{:?}", list.vector_data(&vectors))),
            ("the analysis", format!("{:?}", page.analysis(&options))),
            ("a list's", format!("{:?}", list.analysis(&options))),
        ]
    };
    let clean = render(page(""));
    // What the content leaves in force, and what ends it.
    for (left, end) in [
        ("0 0 25 40 re W n", ""),
        ("/Masked gs", ""),
        ("BT /F 20 Tf 7 Tr 100 100 Td (A) Tj ET", ""),
        ("BT /F 20 Tf 7 Tr 100 100 Td (A) Tj", "ET"),
        ("/Half gs BT /T3 1 Tf (a) Tj", "ET"),
    ] {
        let open = page(left);
        let ended = page(&format!("q {left} {end} Q"));
        let drawn = drawn_every_way(&open, left);
        assert!(drawn.data == render(ended.clone()).data, "{left}");
        for at in [(48, 12), (48, 28)] {
            let [is, was] = [&drawn, &clean].map(|page| pixel(page, at.0, at.1));
            assert_eq!(is, was, "{left}: the annotation at {at:?}");
        }
        for ((what, open), (_, ended)) in read(&open).into_iter().zip(read(&ended)) {
            assert_eq!(open, ended, "{left}: {what}");
        }
        // An `ET` that the content does not have would write a clip of its own.
        let ended = page(&format!("q {left} Q"));
        assert_eq!(written(&open), written(&ended), "{left}");
    }
}

/// **What reads a page rather than drawing it is told of the group an appearance is and
/// of its mode**: the SVG writer, which has no blend mode but `Normal` and no knockout
/// group, refuses each by name; vector data has the group in it; and an analysis finds
/// the page transparent. An annotation rendered alone is painted so over the paper.
#[test]
fn the_group_an_appearance_is_reaches_every_reading_of_its_page() {
    let vectors = VectorOptions {
        annotations: true,
        ..VectorOptions::default()
    };
    let mode = SvgWarning::BlendModeRefused { mode: "Difference" };
    let knockout = SvgWarning::AppearanceKnockoutRefused { annotation: 0 };
    let difference = BlendMode::Difference;
    let cases = [
        ("", "", vec![], None),
        ("/BM /Normal", "/S /Transparency", vec![], None),
        (
            "/BM /Difference",
            "",
            vec![mode.clone()],
            Some((false, false, difference)),
        ),
        (
            "",
            "/S /Transparency /I true",
            vec![],
            Some((true, false, BlendMode::Normal)),
        ),
        (
            "",
            "/S /Transparency /K true",
            vec![knockout.clone()],
            Some((false, true, BlendMode::Normal)),
        ),
        (
            "/BM /Difference",
            "/S /Transparency /I true /K true",
            vec![mode, knockout],
            Some((true, true, difference)),
        ),
    ];
    for (entries, group, refused, read) in cases {
        let what = format!("{entries} {group}");
        let form = format!("/Group << {group} >>");
        let document = Document::open(blended_page(entries, &form, "")).expect("it opens");
        let page = document.page(0).expect("a page");
        for svg in [
            page.to_svg(&SvgOptions::default()),
            page.display_list().to_svg(&SvgOptions::default()),
        ] {
            assert_eq!(svg.warnings, refused, "{what}");
        }
        let scopes = page.vector_data(&vectors).scopes;
        let groups: Vec<_> = scopes
            .into_iter()
            .filter_map(|scope| match scope {
                VectorScope::Group {
                    isolated,
                    knockout,
                    blend,
                    ..
                } => Some((isolated, knockout, blend)),
                _ => None,
            })
            .collect();
        assert_eq!(groups, Vec::from_iter(read), "{what}");
        // One that is neither isolated nor a knockout group is painted as its elements
        // are, and is a group all the same.
        let analysis = page.analysis(&RenderOptions::default());
        let is_transparent = read.is_some() || !group.is_empty();
        assert_eq!(analysis.transparency, is_transparent, "{what}");

        // Alone, its rectangle from (10, 10): each colour over white.
        let alone = page
            .render_annotation(0, &RenderOptions::default())
            .expect("it draws");
        let is_mixed = matches!(read, Some((_, _, BlendMode::Difference)));
        for (x, colour) in [(5, FIRST), (35, SECOND)] {
            let over = |part: f64| if is_mixed { 1.0 - part } else { part };
            let (r, g, b) = pixel(&alone, x, 10);
            assert!(
                near([r, g, b], bytes(colour.map(over)), 1),
                "{what}: {x} is {:?}",
                [r, g, b]
            );
        }
    }
}

// ---- the layers an annotation is in (Table 166, Table 95, 8.11.3.3) -------------

/// A 60 x 40 page with a grey bar of its own and one annotation on its right half, which
/// has `entries`: its appearance, a form that has `form`, draws a red square, and an image
/// and a letter on it. The groups 7, `Notes`, and 9, `Drafts`, are off, and 8, `Shown`, is
/// on.
fn layered_page(entries: &str, form: &str) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [7 0 R 8 0 R 9 0 R] \
          /D << /OFF [7 0 R 9 0 R] /Order [7 0 R 8 0 R 9 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 40] /Resources << >> \
          /Contents 10 0 R /Annots [11 0 R] >>"
            .to_vec(),
    ];
    objects.extend(curvy_objects());
    let group = |name: &str| format!("<< /Type /OCG /Name ({name}) >>").into_bytes();
    objects.extend(["Notes", "Shown", "Drafts"].map(group));
    objects.extend([
        stream_object("", b"0.5 g 2 2 20 10 re f"),
        format!(
            "<< /Type /Annot /Subtype /Square /Rect [30 10 50 30] /AP << /N 12 0 R >> \
             {entries} >>"
        )
        .into_bytes(),
        stream_object(
            &format!(
                "/Type /XObject /Subtype /Form /BBox [0 0 20 20] {form} \
                 /Resources << /Font << /Cv 4 0 R >> /XObject << /Im 13 0 R >> >>"
            ),
            b"1 0 0 rg 0 0 20 20 re f q 6 0 0 6 12 2 cm /Im Do Q \
              0 g BT /Cv 10 Tf 2 9 Td (A) Tj ET",
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
             /ColorSpace /DeviceRGB",
            &[0, 0, 255],
        ),
    ]);
    pdf_file(&objects)
}

/// **An annotation is drawn where the layer it is in and the layer its appearance is in
/// both let it** (Table 166, Table 95, 8.11.3.3), in every way there is of drawing its page
/// and of reading it. Where either is off the page is the one that has the annotation
/// hidden by its flags, and the layer that hides it is reported as content's is, the
/// annotation's own where both are off; where both are on it is the page of an annotation
/// in no layer.
#[test]
fn an_annotation_is_drawn_where_both_of_its_layers_let_it() {
    let open = |file: Vec<u8>| Document::open(file).expect("it opens");
    let [plain, hidden] = ["/F 4", "/F 2"].map(|flags| open(layered_page(flags, "")));
    let [plain, hidden] = [plain, hidden].map(|document| document.page(0).expect("a page"));
    let default = RenderOptions::default();
    let (svg, vectors) = (
        SvgOptions::default(),
        VectorOptions {
            annotations: true,
            ..VectorOptions::default()
        },
    );
    assert_eq!((plain.images().len(), hidden.images().len()), (1, 0));

    let (all, any) = (
        "/OC << /Type /OCMD /OCGs [7 0 R 8 0 R] /P /AllOn >>",
        "/OC << /Type /OCMD /OCGs [7 0 R 8 0 R] /P /AnyOn >>",
    );
    for (own, form, layer) in [
        ("", "", None),
        ("", "/OC 8 0 R", None),
        ("", any, None),
        ("/OC 8 0 R", "/OC 8 0 R", None),
        ("", "/OC 7 0 R", Some("Notes")),
        ("", all, Some("OC")),
        ("/OC 8 0 R", "/OC 7 0 R", Some("Notes")),
        ("/OC 7 0 R", "/OC 8 0 R", Some("Notes")),
        ("/OC 9 0 R", "/OC 7 0 R", Some("Drafts")),
    ] {
        let what = format!("an annotation with {own:?}, its form with {form:?}");
        let file = layered_page(&format!("/F 4 {own}"), form);
        let page = open(file.clone()).page(0).expect("a page");
        let twin = if layer.is_some() { &hidden } else { &plain };
        let reported = Vec::from_iter(layer.map(|layer| RenderWarning::HiddenOptionalContent {
            layer: layer.to_string(),
        }));

        let drawn = drawn_every_way(&file, &what);
        assert!(drawn.data == twin.render(&default).data, "{what}");
        assert_eq!(drawn.warnings, reported, "{what}");
        for usage in USAGES {
            let options = RenderOptions {
                usage,
                ..default.clone()
            };
            let want = twin.render(&options).data;
            for (way, drawn) in [
                ("direct", page.render(&options)),
                ("listed", page.display_list_for(usage).render(&options)),
            ] {
                assert!(drawn.data == want, "{what}, {usage:?}: {way}");
                assert_eq!(drawn.warnings, reported, "{what}, {usage:?}: {way}");
            }
        }
        let on = RenderOptions {
            layers: LayerOptions {
                overrides: [7, 8, 9].map(|num| (ObjRef::new(num, 0), true)).to_vec(),
                ..LayerOptions::default()
            },
            ..default.clone()
        };
        let shown = page.render(&on);
        assert!(shown.data == plain.render(&default).data, "{what}: all on");
        assert_eq!(shown.warnings, [], "{what}: all on");

        // Alone, and its text.
        let alone = page.render_annotation(0, &default);
        let text = page.annotation_text(0);
        if layer.is_none() {
            let want = twin.render_annotation(0, &default).expect("it draws");
            assert!(alone.expect("it draws").data == want.data, "{what}: alone");
            let text = text.expect("it has text").plain_text();
            assert_eq!(text.trim(), "A", "{what}");
        } else {
            let refused = Some(RenderPartError::AnnotationNotDrawn {
                index: 0,
                why: NotDrawn::OptionalContentOff,
            });
            assert_eq!(
                (alone.err(), text.err()),
                (refused.clone(), refused),
                "{what}"
            );
        }

        // And read, not drawn.
        for (written, want) in [
            (page.to_svg(&svg), twin.to_svg(&svg)),
            (
                page.display_list().to_svg(&svg),
                twin.display_list().to_svg(&svg),
            ),
        ] {
            assert_eq!(written.markup, want.markup, "{what}");
            let named = reported.iter().cloned().map(SvgWarning::Render);
            let warnings: Vec<_> = want.warnings.into_iter().chain(named).collect();
            assert_eq!(written.warnings, warnings, "{what}");
        }
        let (read, want) = (page.vector_data(&vectors), twin.vector_data(&vectors));
        assert_eq!(read.items, want.items, "{what}");
        assert_eq!(page.images(), twin.images(), "{what}");
        assert_eq!(page.analysis(&default), twin.analysis(&default), "{what}");
    }
}

// ---- entries that are objects of their own (7.3.10) ----------------------------

/// A 60 by 40 page shown a quarter turned, with an annotation that has `flags` and is
/// drawn red and, in a state it is not in, green. The entries `apart` names, those of the
/// annotation and its form's `/BBox`, are objects of their own, or have a number that is;
/// and what `/Annots`, `/N` or `/On` names is another reference first.
fn described_page(flags: i64, apart: &[&str]) -> Vec<u8> {
    let flags = flags.to_string();
    let entry = |key: &str, own: &str, elsewhere: &str| {
        let value = if apart.contains(&key) { elsewhere } else { own };
        format!("{key} {value}")
    };
    let annotation = [
        entry("/Subtype", "/Square", "8 0 R"),
        entry("/F", &flags, "9 0 R"),
        entry("/AS", "/On", "10 0 R"),
        entry("/Rect", "[10 0 30 10]", "[10 0 11 0 R 10]"),
    ]
    .join(" ");
    let form = |colour: &str| {
        let bbox = entry("/BBox", "[0 0 10 20]", "[0 0 10 12 0 R]");
        stream_object(
            &format!("/Type /XObject /Subtype /Form {bbox}"),
            format!("{colour} rg -30 -30 99 99 re f 0 0 1 rg 0 0 3 4 re f").as_bytes(),
        )
    };
    let states = format!("<< {} /Off 7 0 R >>", entry("/On", "6 0 R", "15 0 R"));
    let normal = entry("/N", &states, "14 0 R");
    let annots = entry("/Annots", "[5 0 R]", "[13 0 R]");
    ground_page(
        &format!("/Rotate 90 /Resources << >> {annots}"),
        "",
        &[
            format!("<< /Type /Annot {annotation} /AP << {normal} >> >>").into_bytes(),
            form("1 0 0"),
            form("0 1 0"),
            b"/Square".to_vec(),
            flags.into_bytes(),
            b"/On".to_vec(),
            b"30".to_vec(),
            b"20".to_vec(),
            b"5 0 R".to_vec(),
            b"16 0 R".to_vec(),
            b"6 0 R".to_vec(),
            states.into_bytes(),
        ],
    )
}

/// **What says how an annotation is drawn may be an object of its own** (7.3.10): its
/// `/Subtype`, `/F` and `/AS`, and the corners of its `/Rect` and of its form's `/BBox`;
/// and what names it, its states or its form may name another reference to it. In every
/// usage and every way of drawing its page it is drawn, or not, as the one whose
/// entries are in place, which is what the listing says of it, and it is flattened alike.
#[test]
fn an_annotation_may_be_described_by_objects_of_their_own() {
    let entries = [
        "/Subtype", "/F", "/AS", "/Rect", "/BBox", "/Annots", "/N", "/On",
    ];
    let mut cases = entries.map(|key| vec![key]).to_vec();
    cases.push(entries.to_vec());
    let page = |file: &[u8]| {
        let document = Document::open(file.to_vec()).expect("it opens");
        document.page(0).expect("a page")
    };
    // Invisible, Print and NoRotate, which this subtype and this page make visible,
    // printed and upright; hidden; not on screen; not on paper; and none.
    for (flags, seen) in [(21, true), (2, false), (36, false), (0, true)] {
        let own = described_page(flags, &[]);
        let want = drawn_every_way(&own, "entries in place");
        let twin = page(&own);
        let red = want
            .data
            .chunks_exact(4)
            .any(|pixel| pixel[..3] == [255, 0, 0]);
        assert_eq!(red, seen, "/F {flags}");
        if flags == 21 {
            // The upper left corner stays, 10 across and 10 down, and it is upright.
            assert_eq!(pixel(&want, 28, 12), (255, 0, 0));
            assert_eq!(pixel(&want, 12, 18), (0, 0, 255));
            let ground = bytes(GROUND);
            for (x, y) in [(20, 8), (8, 15), (32, 15), (20, 22)] {
                let (r, g, b) = pixel(&want, x, y);
                assert!(near([r, g, b], ground, 1), "{x}, {y}");
            }
        }
        let flat = |file: &[u8], what: &str| {
            let flat = edited(what, file.to_vec(), |editor| {
                // What only paper or only a screen shows is painted in a layer for it.
                let painted = Some(usize::from(flags != 2));
                assert_eq!(editor.flatten_annotations(0), painted, "{what}");
            });
            let page = flat.page(0).expect("a page");
            page.render(&RenderOptions::default()).data
        };
        let flattened = flat(&own, "entries in place");
        for apart in &cases {
            let file = described_page(flags, apart);
            let what = format!("/F {flags}, objects of their own: {apart:?}");
            assert!(drawn_every_way(&file, &what).data == want.data, "{what}");
            assert!(flat(&file, &what) == flattened, "{what}, flattened");
            let read = page(&file);
            assert_eq!(read.annotations(), twin.annotations(), "{what}");
            for usage in USAGES {
                let options = RenderOptions {
                    usage,
                    ..RenderOptions::default()
                };
                let [drawn, want] = [&read, &twin].map(|page| page.render(&options).data);
                assert!(drawn == want, "{what}, {usage:?}");
            }
        }
    }
}

// ---- the looks this engine states (docs/design/annotation-looks.md) -----------

/// The standard's fourteen stamps (12.5.6.12 Table 181), and the words each
/// one says.
const STAMPS: [(&str, &str); 14] = [
    ("Approved", "Approved"),
    ("AsIs", "As_Is"),
    ("Confidential", "Confidential"),
    ("Departmental", "Departmental"),
    ("Draft", "Draft"),
    ("Experimental", "Experimental"),
    ("Expired", "Expired"),
    ("Final", "Final"),
    ("ForComment", "For_Comment"),
    ("ForPublicRelease", "For_Public_Release"),
    ("NotApproved", "Not_Approved"),
    ("NotForPublicRelease", "Not_For_Public_Release"),
    ("Sold", "Sold"),
    ("TopSecret", "Top_Secret"),
];

/// **Rubber stamps** (12.5.6.12, "Rubber stamps" of the design): each standard
/// name gets an appearance the size of its `/Rect`, all of it in the ink its
/// `/C` gives or the design's red, its frame where the design puts it, and its
/// words centred in the frame and as large as go; and an image stamp gets its
/// image, as large as fits `/Rect` in the image's proportions, over its `/C`.
#[test]
fn stamps_are_drawn() {
    // (the rectangle, its /C, the ink that is)
    let cases: [([f64; 4], &str, [f64; 3]); 4] = [
        ([10.0, 10.0, 170.0, 60.0], "", [0.70, 0.10, 0.12]),
        ([20.0, 5.0, 80.0, 65.0], "/C [0.1 0.3 0.6]", [0.1, 0.3, 0.6]),
        ([10.0, 10.0, 150.0, 30.0], "/C [0.2]", [0.2; 3]),
        ([15.0, 5.0, 40.0, 75.0], "/C [0 1 1 0.5]", [0.5, 0.0, 0.0]),
    ];
    let stamp = |rect: [f64; 4], entries: &str| {
        let [x0, y0, x1, y1] = rect;
        let text =
            format!("<< /Type /Annot /Subtype /Stamp /Rect [{x0} {y0} {x1} {y1}] {entries} >>");
        Look::alone((180.0, 80.0), &[], &text)
    };
    for (rect, colour, ink) in cases {
        let ink = bytes(ink);
        let [x0, y0, x1, y1] = rect;
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let side = (x1 - x0).min(y1 - y0);
        let rule = (side / 20.0).clamp(0.75, 3.0);
        let mut pages: Vec<Vec<u8>> = Vec::new();
        for (name, words) in STAMPS {
            let what = format!("/{name} in {rect:?}");
            let look = stamp(rect, &format!("/Name /{name} {colour}"));
            assert_eq!(look.bbox, rect, "{what}: it is sized by /Rect");
            for ((x, y), pixel) in look.pixels([0.0, 0.0, 180.0, 80.0]) {
                let inside = (x0..x1).contains(&x) && (y0..y1).contains(&y);
                assert!(
                    pixel == WHITE || (inside && between(pixel, WHITE, ink)),
                    "{what}: ({x}, {y}) is {pixel:?}, and the ink is {ink:?}"
                );
            }

            // The frame, in from the middle of each side: a rule, paper, a
            // thinner rule, paper.
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let inwards = |by: f64| {
                    look.at(
                        cx - dx * ((x1 - x0) / 2.0 - by),
                        cy - dy * ((y1 - y0) / 2.0 - by),
                    )
                };
                assert!(near(inwards(rule / 2.0), ink, 2), "{what}: the outer rule");
                assert_eq!(inwards(1.45 * rule), WHITE, "{what}: the gap");
                assert_ne!(inwards(2.0 * rule), WHITE, "{what}: the inner rule");
                assert_eq!(inwards(2.8 * rule), WHITE, "{what}: the margin");
            }
            for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
                let corner = (
                    x + (cx - x).signum() * side / 40.0,
                    y + (cy - y).signum() * side / 40.0,
                );
                assert_eq!(
                    look.at(corner.0, corner.1),
                    WHITE,
                    "{what}: the corners are round"
                );
            }

            // The words, in the box three and a half rules inside. The inner
            // rule's round corners come within three of the outside.
            let margin = 3.2 * rule;
            let margin = [x0 + margin, y0 + margin, x1 - margin, y1 - margin];
            let lettered = look.drawn_in(margin, WHITE).expect("the words");
            let room = 3.5 * rule;
            let left = lettered[0] - (x0 + room);
            let below = lettered[1] - (y0 + room);
            let right = (x1 - room) - lettered[2];
            let above = (y1 - room) - lettered[3];
            // A pixel, and what an edge laid on a pixel's own may spill.
            let pixel = 1.5 / Look::SCALE;
            assert!(
                left > -pixel && below > -pixel,
                "{what}: the words stay in their box: {left} {right} {below} {above}"
            );
            assert!(
                (left - right).abs() <= pixel && (below - above).abs() <= pixel,
                "{what}: the words are centred: {left} {right} {below} {above}"
            );
            assert!(
                left.min(below) <= pixel,
                "{what}: the words are as large as go: {left}, {below}"
            );

            let spelled = stamp(rect, &format!("/Name /{words} {colour}"));
            assert_eq!(look.content, spelled.content, "{what} says its words");
            assert!(
                !pages.contains(&look.bitmap.data),
                "{what} says something of its own"
            );
            pages.push(look.bitmap.data);
        }
    }

    // Table 181's default, and a stamp half as opaque.
    let rect = [10.0, 10.0, 170.0, 60.0];
    assert_eq!(stamp(rect, "").content, stamp(rect, "/Name /Draft").content);
    let faint = stamp(rect, "/C [0 0 1] /CA 0.5");
    assert!(
        near(faint.at(90.0, 11.25), [127, 127, 255], 1),
        "/CA is the opacity of its ink"
    );

    // An image stamp: two samples side by side, and two one on the other.
    let image = |rect: [f64; 4], size: (u32, u32), samples: &[u8; 6], entries: &str| {
        let [x0, y0, x1, y1] = rect;
        let annotation =
            format!("<< /Contents (seal) /Rect [{x0} {y0} {x1} {y1}] {entries} >>").into_bytes();
        let file = page_file((180.0, 80.0), "", &[annotation]);
        Look::of(&edited("an image stamp", file, |editor| {
            let samples = ImageData::Rgb8 {
                width: size.0,
                height: size.1,
                data: samples,
            };
            let image = editor.add_image(&samples).expect("the image is added");
            let annotation = unlooked(editor, FIRST_OBJECT);
            editor
                .add_image_stamp(0, annotation, image)
                .expect("the stamp is added");
        }))
    };
    let red_and_blue = [255, 0, 0, 0, 0, 255];
    let (red, blue) = ([255, 0, 0], [0, 0, 255]);
    // Twice as wide as high in a square: the middle half of its height.
    let look = image([20.0, 10.0, 80.0, 70.0], (2, 1), &red_and_blue, "");
    assert_eq!(look.bbox, [20.0, 10.0, 80.0, 70.0]);
    for (x, y, want) in [
        (21.0, 26.0, red),
        (30.0, 54.0, red),
        (70.0, 26.0, blue),
        (79.0, 54.0, blue),
        (50.0, 24.5, WHITE),
        (50.0, 55.5, WHITE),
        (19.5, 40.0, WHITE),
        (80.5, 40.0, WHITE),
    ] {
        assert_eq!(look.at(x, y), want, "at ({x}, {y})");
    }
    // Twice as high as wide in the same square, over grey.
    let look = image(
        [20.0, 10.0, 80.0, 70.0],
        (1, 2),
        &red_and_blue,
        "/C [0.5] /Name /Approved",
    );
    let grey = bytes([0.5; 3]);
    for (x, y, want) in [
        (36.0, 69.0, red),
        (64.0, 55.0, red),
        (36.0, 25.0, blue),
        (64.0, 11.0, blue),
        (34.5, 40.0, grey),
        (65.5, 40.0, grey),
        (20.5, 10.5, grey),
        (19.5, 40.0, WHITE),
    ] {
        assert!(near(look.at(x, y), want, 1), "at ({x}, {y})");
    }
}

/// What a point of a picture shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shows {
    /// The body, in `/C`; paper where that is empty.
    Body,
    /// The outline, in black.
    Line,
    /// A mark on the body, in black or white, whichever shows on `/C`.
    Mark,
    /// Nothing: the page.
    Paper,
}
use Shows::{Body, Line, Mark, Paper};

/// A picture: its annotation's subtype, its name, and what the design's
/// numbers put at points of its square, in twenty-fourths of its side from its
/// lower left.
type Pictured = (&'static str, &'static str, &'static [(f64, f64, Shows)]);

/// Each icon of Tables 172, 184 and 185 but the note, and a projection's, which
/// has no name for the one here to change.
#[rustfmt::skip]
const ICONS: [Pictured; 13] = [
    ("Text", "Comment", &[
        // The box from (2, 7) to (22, 21), its corners of radius 3, and its tail.
        (2.0, 14.0, Line), (22.0, 14.0, Line), (12.0, 21.0, Line), (15.0, 7.0, Line),
        (7.0, 4.7, Line), (9.0, 4.75, Line), (8.2, 5.6, Body), (2.3, 20.7, Paper),
        (21.7, 7.3, Paper), (14.0, 4.5, Paper),
        // Its two ruled lines, the second the shorter.
        (12.0, 16.0, Mark), (10.0, 12.0, Mark), (17.0, 12.0, Body), (12.0, 19.0, Body),
    ]),
    ("Text", "Key", &[
        // The bow and its hole, the blade, the teeth and the gap between them.
        (7.5, 17.0, Line), (2.5, 12.0, Line), (7.5, 7.0, Line), (9.5, 12.0, Line),
        (4.0, 12.0, Body), (7.5, 12.0, Paper), (22.0, 12.0, Line), (14.0, 13.0, Line),
        (14.0, 11.0, Line), (14.0, 12.0, Body), (12.0, 12.0, Body), (17.25, 9.5, Body),
        (17.25, 8.0, Line), (18.75, 9.5, Paper), (20.25, 9.5, Body), (15.0, 9.0, Paper),
    ]),
    ("Text", "Help", &[
        (2.0, 12.0, Line), (12.0, 22.0, Line), (19.071, 4.929, Line), (3.0, 3.0, Paper),
        (12.0, 19.0, Mark), (8.5, 15.5, Mark), (15.5, 15.5, Mark), (12.0, 9.5, Mark),
        (12.0, 6.0, Mark), (12.0, 7.75, Body), (12.0, 16.0, Body), (5.0, 12.0, Body),
    ]),
    ("Text", "NewParagraph", &[
        (2.0, 12.0, Line), (22.0, 12.0, Line), (12.0, 2.0, Line), (1.0, 12.0, Paper),
        // The end of one paragraph, the arrowhead, the start of the next.
        (17.0, 18.5, Mark), (9.0, 15.0, Mark), (17.0, 15.0, Body), (6.5, 9.5, Mark),
        (9.8, 9.5, Body), (15.0, 9.5, Mark), (12.0, 5.0, Mark), (12.0, 12.5, Body),
    ]),
    ("Text", "Paragraph", &[
        (2.0, 12.0, Line), (12.0, 22.0, Line), (23.0, 12.0, Paper),
        // Seven eighths of a unit is a sixteenth of the pilcrow, whose lower
        // left is at (7.84375, 5): its stems, its bar and its bowl.
        (11.344, 8.0, Mark), (14.844, 8.0, Mark), (15.719, 18.5625, Mark), (9.375, 15.94, Mark),
        (13.094, 10.0, Body), (9.375, 10.25, Body), (15.719, 16.0, Body),
    ]),
    ("Text", "Insert", &[
        (17.0, 12.0, Line), (7.0, 12.0, Line), (9.75, 7.25, Line), (19.0, 3.0, Line),
        (12.0, 16.0, Body), (5.8, 5.0, Body), (18.2, 5.0, Body), (12.0, 6.0, Paper),
        (4.0, 12.0, Paper),
    ]),
    ("FileAttachment", "PushPin", &[
        // The needle, the collar, the body and the cap.
        (12.0, 5.0, Line), (10.0, 5.0, Paper), (5.0, 10.25, Line), (7.0, 10.25, Body),
        (12.0, 9.0, Line), (12.0, 15.0, Body), (9.0, 15.25, Line), (15.0, 15.25, Line),
        (7.5, 15.0, Paper), (12.0, 20.5, Body), (6.5, 20.5, Line), (12.0, 22.0, Line),
        (12.0, 19.0, Line), (5.1, 20.5, Paper),
    ]),
    ("FileAttachment", "Paperclip", &[
        // The wire, its colour along its middle and black at its edges.
        (14.0, 12.0, Body), (14.95, 12.0, Line), (9.0, 12.0, Body), (8.05, 12.0, Line),
        (17.0, 12.0, Body), (17.95, 12.0, Line), (6.0, 11.0, Body), (5.05, 11.0, Line),
        (11.5, 5.5, Body), (13.0, 21.0, Body), (13.0, 21.95, Line), (11.5, 1.5, Body),
        (11.5, 12.0, Paper), (4.0, 12.0, Paper), (19.0, 12.0, Paper),
    ]),
    ("FileAttachment", "Graph", &[
        (3.0, 12.0, Line), (20.7, 3.0, Line), (7.5, 5.5, Body), (7.5, 8.0, Line),
        (7.5, 10.0, Paper), (12.5, 9.0, Body), (12.5, 13.0, Line), (12.5, 15.0, Paper),
        (17.5, 14.0, Body), (17.5, 18.0, Line), (17.5, 20.0, Paper), (10.0, 5.0, Paper),
    ]),
    ("FileAttachment", "Tag", &[
        (22.0, 12.0, Line), (15.0, 19.0, Line), (15.0, 5.0, Line), (5.0, 15.5, Line),
        (7.5, 12.0, Paper), (7.5, 13.6, Line), (4.5, 12.0, Body), (3.0, 18.0, Paper),
        (15.0, 14.0, Mark), (15.0, 10.0, Mark), (15.0, 12.0, Body), (15.0, 17.0, Body),
    ]),
    ("Sound", "Speaker", &[
        (2.0, 12.0, Line), (13.0, 16.0, Line), (10.0, 6.25, Line), (4.5, 12.0, Body),
        (10.0, 12.0, Body), (4.5, 17.0, Paper), (15.0, 12.0, Paper), (17.0, 12.0, Line),
        (19.0, 12.0, Paper), (21.0, 12.0, Line), (18.657, 17.657, Line), (15.0, 18.0, Paper),
    ]),
    ("Sound", "Mic", &[
        (8.5, 16.0, Line), (15.5, 16.0, Line), (12.0, 22.0, Line), (12.0, 10.0, Line),
        (12.0, 16.0, Body), (9.0, 21.5, Paper), (5.0, 13.0, Line), (19.0, 13.0, Line),
        (12.0, 6.0, Line), (12.0, 8.0, Paper), (7.0506, 8.0506, Line), (12.0, 4.0, Line),
        (8.5, 2.5, Line), (15.5, 2.5, Line), (6.5, 18.0, Paper),
    ]),
    ("Projection", "Unnamed", &[
        // The cube's outline, its three faces and the edges between them.
        (5.0, 14.0, Line), (19.0, 14.0, Line), (8.5, 20.0, Line), (15.5, 8.0, Line),
        (12.0, 18.0, Body), (8.5, 12.0, Body), (15.5, 12.0, Body), (12.0, 10.0, Mark),
        (8.5, 16.0, Mark), (15.5, 16.0, Mark), (5.0, 21.0, Paper), (19.0, 7.0, Paper),
        // The dimension line and its ticks.
        (12.0, 2.5, Line), (5.0, 1.5, Line), (19.0, 3.5, Line), (12.0, 4.5, Paper),
    ]),
];

/// **Icons** (12.5.6.4, .15 and .16 and ISO 32000-2's 12.5.6.24, "Icons" of the
/// design): each name Tables 172, 184 and 185 list gets an appearance whose body is its `/C`, or the
/// design's colour for its subtype, or nothing where `/C` is empty; whose
/// outline is black and whose marks show on the body; drawn in the largest
/// square its `/Rect` has room for, at the points the design gives.
#[test]
fn icons_are_drawn() {
    let steel = [0.55, 0.70, 0.86];
    let defaults = [
        ("Text", [1.0, 0.82, 0.0]),
        ("FileAttachment", steel),
        ("Sound", [0.62, 0.80, 0.62]),
        ("Projection", [1.0, 0.82, 0.0]),
    ];
    // Rectangles that have room for a square 48 on a side: one that is it, one
    // wider and one higher.
    let rects: [[f64; 4]; 3] = [
        [20.0, 10.0, 68.0, 58.0],
        [10.0, 20.0, 110.0, 68.0],
        [30.0, 5.0, 78.0, 85.0],
    ];
    // (/C, the body it is, the colour its marks show in)
    let colours = [
        ("/C [0.9 0.9 0.5]", Some([0.9, 0.9, 0.5]), [0u8; 3]),
        ("/C [0.1 0.2 0.4]", Some([0.1, 0.2, 0.4]), [255; 3]),
        ("/C []", None, [0; 3]),
    ];
    let icon = |subtype: &str, rect: [f64; 4], entries: &str| {
        let [x0, y0, x1, y1] = rect;
        let text =
            format!("<< /Type /Annot /Subtype /{subtype} /Rect [{x0} {y0} {x1} {y1}] {entries} >>");
        let look = Look::alone((120.0, 90.0), &[], &text);
        assert_eq!(look.bbox, rect, "{subtype} {entries}: it is sized by /Rect");
        look
    };

    for (subtype, name, points) in ICONS {
        let unlisted = defaults
            .iter()
            .find(|(of, _)| *of == subtype)
            .map(|(_, colour)| ("", Some(*colour), [0; 3]))
            .expect("a default for the subtype");
        for (rect, (entry, body, mark)) in rects
            .iter()
            .cycle()
            .zip(colours.into_iter().chain([unlisted]))
        {
            let look = icon(subtype, *rect, &format!("/Name /{name} {entry}"));
            let [x0, y0, x1, y1] = *rect;
            let square = [(x0 + x1) / 2.0 - 24.0, (y0 + y1) / 2.0 - 24.0];
            let what = format!("{subtype} /{name} {entry} in {rect:?}");
            for &(x, y, shows) in points {
                let at = (square[0] + 2.0 * x, square[1] + 2.0 * y);
                let want = match shows {
                    Body => body.map_or(WHITE, bytes),
                    Line => [0; 3],
                    Mark => mark,
                    Paper => WHITE,
                };
                // A wire with no colour of its own is black through.
                let want = if name == "Paperclip" && shows == Body && body.is_none() {
                    [0; 3]
                } else {
                    want
                };
                let got = look.at(at.0, at.1);
                assert!(
                    near(got, want, 2),
                    "{what}: ({x}, {y}) is {got:?}, and {shows:?} is {want:?}"
                );
            }
            let inked = look
                .drawn_in([0.0, 0.0, 120.0, 90.0], WHITE)
                .expect("it is drawn");
            assert!(
                inked[0] >= square[0]
                    && inked[1] >= square[1]
                    && inked[2] <= square[0] + 48.0
                    && inked[3] <= square[1] + 48.0,
                "{what} keeps to its square: {inked:?}"
            );
        }
    }

    // The note fills its rectangle, a unit in: its sheet, its two lines at
    // 0.35 and 0.6 of its height and a fifth of its width in.
    let look = icon(
        "Text",
        [10.0, 20.0, 110.0, 68.0],
        "/Name /Note /C [0.9 0.9 0.5]",
    );
    let (yellow, black) = (bytes([0.9, 0.9, 0.5]), [0; 3]);
    let at = |fx: f64, fy: f64| look.at(11.0 + 98.0 * fx, 21.0 + 46.0 * fy);
    for (x, y, want) in [
        (0.001, 0.5, black),
        (0.5, 0.999, black),
        (0.5, 0.35, black),
        (0.5, 0.6, black),
        (0.5, 0.48, yellow),
        (0.15, 0.35, yellow),
        (0.85, 0.6, yellow),
    ] {
        assert!(near(at(x, y), want, 2), "the note at ({x}, {y})");
    }
    assert_eq!(look.at(10.1, 44.0), WHITE, "the note is a unit in");

    // Half as opaque: a body and an outline half their colour.
    let faint = icon("Sound", rects[0], "/C [0 0 1] /CA 0.5");
    assert!(near(
        faint.at(20.0 + 2.0 * 10.0, 10.0 + 2.0 * 12.0),
        [127, 127, 255],
        1
    ));
    assert!(near(
        faint.at(20.0 + 2.0 * 17.0, 10.0 + 2.0 * 12.0),
        [127; 3],
        1
    ));
}

/// How far each character of the tests' face moves the pen, and a space, in
/// ems (`render_support::curvy_font`).
const ADVANCE: f64 = 0.64;
const SPACE: f64 = 0.32;
/// The box of its `A` from the pen, in ems: a wedge standing on the baseline,
/// solid towards its lower left.
const WEDGE: (f64, f64) = (0.56, 0.70);

/// The box a run of `count` `A`s inks, set at `size` with its pen at `x` on
/// `baseline`.
fn run_of(count: usize, size: f64, x: f64, baseline: f64) -> [f64; 4] {
    let last = (count - 1) as f64 * ADVANCE + WEDGE.0;
    [x, baseline, x + last * size, baseline + WEDGE.1 * size]
}

/// Asserts that two boxes are the same to a pixel and what an edge laid on a
/// pixel's own may spill.
fn same_box(got: Option<[f64; 4]>, want: [f64; 4], what: &str) {
    let got = got.unwrap_or_else(|| panic!("{what}: nothing is drawn"));
    let close = got
        .iter()
        .zip(want)
        .all(|(got, want)| (got - want).abs() <= 1.5 / Look::SCALE);
    assert!(close, "{what}: drawn in {got:?}, and it is {want:?}");
}

/// The page these tests of windows, marks and watermarks draw on.
const SHEET: (f64, f64) = (240.0, 140.0);
/// Its form's `/DA`, which names the tests' face, and a size and a colour for
/// the form's fields that no look takes.
const FORM_DA: &str = "/DA (/Cv 20 Tf 1 0 0 rg)";

/// The window of a pop-up in `rect` over a note with the entries `note`, on a
/// page whose form's `/DA` names the tests' face. The pop-up itself must be
/// given no appearance: 12.5.6.14 has it "have no appearance stream".
fn window(rect: [f64; 4], popup: &str, note: &str) -> Look {
    let [x0, y0, x1, y1] = rect;
    let objects = [
        format!("<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] {note} >>").into_bytes(),
        format!(
            "<< /Type /Annot /Subtype /Popup /Rect [{x0} {y0} {x1} {y1}] \
             /Parent {FIRST_OBJECT} 0 R {popup} >>"
        )
        .into_bytes(),
    ];
    let file = page_file(SHEET, FORM_DA, &objects);
    let document = edited("a pop-up's window", file, |editor| {
        let popup = unlooked(editor, FIRST_OBJECT + 1);
        let popup = editor.add_annotation(0, popup).expect("it is added");
        let window = editor.add_popup_window(popup).expect("it has a window");
        editor
            .stamp(0, window, StampPlacement::Over)
            .expect("the window is on the page");
    });
    let annotations = document.page(0).expect("the page").annotations();
    assert!(annotations.iter().all(|a| !a.has_appearance), "{note}");
    let look = Look::stamped(&document);
    assert_eq!(look.bbox, rect, "the window is sized by /Rect");
    look
}

/// What a redaction with the entries `entries` leaves, on a page of its own:
/// the rollover appearance it was given, stamped where the annotation is, with
/// the annotation itself hidden (`/F` 2).
fn left_by(rect: [f64; 4], objects: &[Vec<u8>], entries: &str) -> Look {
    let [x0, y0, x1, y1] = rect;
    let mut objects = objects.to_vec();
    objects.push(
        format!("<< /Type /Annot /Subtype /Redact /F 2 /Rect [{x0} {y0} {x1} {y1}] {entries} >>")
            .into_bytes(),
    );
    let redaction = FIRST_OBJECT + objects.len() as u32 - 1;
    let document = edited(
        "what a redaction leaves",
        page_file(SHEET, FORM_DA, &objects),
        |editor| {
            let dict = unlooked(editor, redaction);
            let added = editor.add_annotation(0, dict).expect("it is added");
            let overlay = editor
                .get(added)
                .and_then(|o| o.as_dict().cloned())
                .and_then(|d| d.get_dict(editor.intern(b"AP")).cloned())
                .and_then(|ap| ap.get_ref(editor.intern(b"R")))
                .expect("its rollover appearance");
            editor
                .stamp(0, overlay, StampPlacement::Over)
                .expect("the overlay is on the page");
        },
    );
    let look = Look::stamped(&document);
    assert_eq!(look.bbox, rect, "{entries}: it is sized by /Rect");
    look
}

/// **A pop-up's window, a redaction and a watermark** (12.5.6.14, .23 and .22,
/// the design's sections of those names), each drawn from its dictionary's
/// entries: the window from its parent's `/T`, `/M`, `/Contents` and `/C`; the
/// redaction's mark from its regions and `/C`, and the overlay it leaves from
/// `/IC`, `/OverlayText`, `/DA`, `/Q` and `/Repeat`, or from `/RO`; the
/// watermark from its `/Contents`, `/C` and `/Rect`.
#[test]
fn popups_redact_overlays_and_watermarks_are_drawn() {
    a_popup_is_a_window();
    a_redaction_is_marked();
    a_redaction_leaves_its_overlay();
    a_watermark_lies_along_the_diagonal();
}

fn a_popup_is_a_window() {
    let words = |count: usize| vec!["AAAA"; count].join(" ");
    // (the window, its /C, the bar's colour, the colour that shows on it)
    let cases = [
        ([20.0, 20.0, 200.0, 130.0], "", [1.0, 0.82, 0.0], [0.0; 3]),
        (
            [5.0, 30.0, 215.0, 90.0],
            "/C [0.2 0.4 0.8]",
            [0.2, 0.4, 0.8],
            [1.0; 3],
        ),
        ([30.0, 10.0, 230.0, 40.0], "/C []", [1.0; 3], [0.0; 3]),
    ];
    for (rect, colour, ground, shows) in cases {
        let what = format!("a window in {rect:?} {colour}");
        let note = format!(
            "{colour} /T (AAA) /M (AAAA) /Contents ({}) /CA 0.3",
            words(90)
        );
        let look = window(rect, "/T (No) /M (No) /C [1 0 0] /Contents (No)", &note);
        let [x0, y0, x1, y1] = rect;
        let bar = f64::min(16.0, (y1 - y0) / 3.0);
        let foot = y1 - bar;
        let (line, ground, shows) = (bytes(ground.map(|c| c / 2.0)), bytes(ground), bytes(shows));

        // The frame, the line under the bar and the two grounds, at no
        // annotation's opacity; and nothing outside.
        let middle = (x0 + x1) / 2.0;
        for (x, y, want) in [
            (x0 + 0.5, y0 + 2.0, line),
            (x1 - 0.5, foot + 3.0, line),
            (middle, y0 + 0.5, line),
            (middle, y1 - 0.5, line),
            (middle, foot + 0.5, line),
            (middle, y1 - 1.5, ground),
            (middle, foot + 1.5, ground),
            (middle, foot - 1.0, WHITE),
            (x0 + 2.0, foot - 5.0, WHITE),
            (x0 - 0.5, y1 - 5.0, WHITE),
            (middle, y0 - 0.5, WHITE),
            (middle, y1 + 0.5, WHITE),
        ] {
            assert!(near(look.at(x, y), want, 1), "{what}: ({x}, {y})");
        }

        // The title at the left of the bar and the date at its right, 0.6 of it
        // high, their capitals in its middle.
        let size = 0.6 * bar;
        let baseline = foot + (bar - 0.72 * size) / 2.0;
        let inside = [x0 + 1.5, foot + 1.5, middle, y1 - 1.5];
        let title = run_of(3, size, x0 + 4.0, baseline);
        same_box(look.drawn_in(inside, ground), title, &format!("{what}: /T"));
        assert!(near(
            look.at(title[0] + 0.2 * size, baseline + 0.2 * size),
            shows,
            1
        ));
        let date = run_of(4, size, x1 - 4.0 - 4.0 * ADVANCE * size, baseline);
        let inside = [middle, inside[1], x1 - 1.5, inside[3]];
        same_box(look.drawn_in(inside, ground), date, &format!("{what}: /M"));

        // The note, nine high and black, broken where the window's width says,
        // and cut at its foot.
        let (word, gap) = (4.0 * ADVANCE * 9.0, SPACE * 9.0);
        let room = x1 - x0 - 8.0;
        let fit = ((room + gap) / (word + gap)).floor();
        let wide = fit * word + (fit - 1.0) * gap;
        let mut lines = 0;
        loop {
            let baseline = foot - 4.0 - 0.85 * 9.0 - 1.15 * 9.0 * f64::from(lines);
            // One the window's foot cuts is not whole enough to measure.
            if baseline < y0 + 1.5 {
                break;
            }
            let below = (baseline - 1.0).max(y0 + 1.5);
            let within = [x0 + 1.5, below, x1 - 1.5, baseline + 7.0];
            let run = [
                x0 + 4.0,
                baseline,
                x0 + 4.0 + wide - (ADVANCE - WEDGE.0) * 9.0,
                baseline + WEDGE.1 * 9.0,
            ];
            let what = format!("{what}: line {lines}");
            same_box(look.drawn_in(within, WHITE), run, &what);
            assert!(
                near(look.at(run[0] + 1.5, baseline + 1.5), [0; 3], 1),
                "{what}"
            );
            lines += 1;
        }
        assert!(
            (0..240).all(|x| look.at(f64::from(x), y0 - 0.5) == WHITE),
            "{what}: the note is cut at the window"
        );
    }

    // A date string is written out in its own zone, and one that has no room
    // beside the title is left out.
    let rect = [20.0, 20.0, 200.0, 130.0];
    let dated = |modified: &str| window(rect, "", &format!("/T (AAA) /M ({modified})")).content;
    assert_eq!(dated("D:20260131093015-08'00'"), dated("2026-01-31 09:30"));
    assert_ne!(dated("D:20260131093015Z"), dated(""));
    assert_eq!(dated(&"A".repeat(26)), dated(""), "there is no room for it");
}

fn a_redaction_is_marked() {
    let marked = |rect: [f64; 4], entries: &str| {
        let [x0, y0, x1, y1] = rect;
        let text =
            format!("<< /Type /Annot /Subtype /Redact /Rect [{x0} {y0} {x1} {y1}] {entries} >>");
        let look = Look::alone(SHEET, &[], &text);
        assert_eq!(look.bbox, rect, "{entries}: it is sized by /Rect");
        look
    };
    // The corners of a region, the lower left of its text first and then
    // counter-clockwise: all of /Rect; and quads, one of them turned.
    let level = [(30.0, 80.0), (130.0, 80.0), (130.0, 100.0), (30.0, 100.0)];
    let turned = [(60.0, 20.0), (100.0, 50.0), (88.0, 66.0), (48.0, 36.0)];
    let whole = [(20.0, 10.0), (140.0, 10.0), (140.0, 110.0), (20.0, 110.0)];
    let quad = |[ll, lr, ur, ul]: [(f64, f64); 4]| {
        [ul, ur, ll, lr].map(|(x, y)| format!("{x} {y}")).join(" ")
    };
    let quads = format!("/QuadPoints [{} {}]", quad(level), quad(turned));
    let cases = [
        (String::new(), vec![whole], [0.85, 0.10, 0.10]),
        (
            format!("{quads} /C [0 0.3 0.8] /IC [0 0 0] /OverlayText (AAA)"),
            vec![level, turned],
            [0.0, 0.3, 0.8],
        ),
    ];
    for (entries, regions, ink) in cases {
        let look = marked([20.0, 10.0, 140.0, 110.0], &entries);
        let ink = bytes(ink);
        for corners in &regions {
            let what = format!("{corners:?} {entries}");
            let centre = corners
                .iter()
                .fold((0.0, 0.0), |at, c| (at.0 + c.0 / 4.0, at.1 + c.1 / 4.0));
            // From the middle of each edge inwards: a unit of ink, and what is
            // under the mark; and outwards, nothing.
            for (from, to) in corners.iter().zip(corners.iter().cycle().skip(1)) {
                let middle = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
                let (dx, dy) = (centre.0 - middle.0, centre.1 - middle.1);
                let away = (dx * dx + dy * dy).sqrt();
                let inwards =
                    |by: f64| look.at(middle.0 + dx / away * by, middle.1 + dy / away * by);
                assert!(near(inwards(0.5), ink, 2), "{what}: its edge");
                assert_eq!(inwards(2.0), WHITE, "{what}: what is marked is read");
                assert_eq!(inwards(-0.5), WHITE, "{what}: no wider than its region");
            }
            // Both diagonals, half as thick, and nothing between them.
            for corner in corners {
                for part in [0.25, 0.5, 0.75] {
                    let at = (
                        corner.0 + (centre.0 - corner.0) * part,
                        corner.1 + (centre.1 - corner.1) * part,
                    );
                    assert_ne!(look.at(at.0, at.1), WHITE, "{what}: crossed at {at:?}");
                }
            }
        }
    }
    let faint = marked([20.0, 10.0, 140.0, 110.0], "/C [0 0 1] /CA 0.5");
    assert!(near(faint.at(20.5, 60.0), [127, 127, 255], 1), "/CA");
}

fn a_redaction_leaves_its_overlay() {
    let rect = [20.0, 20.0, 120.0, 60.0];
    let ground = bytes([0.1, 0.1, 0.3]);
    let ink = bytes([1.0, 1.0, 0.0]);
    // The fill is the region and nothing else, and /Q says where the text is.
    for (quadding, offset) in [("", 0.0), ("/Q 1", 0.5), ("/Q 2", 1.0)] {
        let look = left_by(
            rect,
            &[],
            &format!(
                "/IC [0.1 0.1 0.3] /OverlayText (AAA) /DA (/Cv 10 Tf 1 1 0 rg) {quadding} /CA 0.4"
            ),
        );
        let what = format!("an overlay {quadding}");
        same_box(look.drawn_in([0.0, 0.0, 240.0, 140.0], WHITE), rect, &what);
        assert_eq!(
            look.at(20.5, 20.5),
            ground,
            "{what} is as opaque as the page"
        );
        let x = 20.0 + offset * (100.0 - 3.0 * ADVANCE * 10.0);
        let run = run_of(3, 10.0, x, 60.0 - 8.5);
        same_box(look.drawn_in(rect, ground), run, &what);
        assert!(near(look.at(run[0] + 1.5, run[1] + 1.5), ink, 1), "{what}");
    }

    // With no /DA of its own the text is in the form's face, as large as fits
    // and in the colour that shows on the fill.
    for (fill, ground, shows) in [
        ("/IC [0.1 0.1 0.3]", [0.1, 0.1, 0.3], [1.0; 3]),
        ("/IC [1 1 0]", [1.0, 1.0, 0.0], [0.0; 3]),
        ("", [1.0; 3], [0.0; 3]),
    ] {
        let look = left_by(rect, &[], &format!("{fill} /OverlayText (AAA)"));
        let run = run_of(3, 12.0, 20.0, 60.0 - 0.85 * 12.0);
        let what = format!("an overlay {fill}");
        same_box(look.drawn_in(rect, bytes(ground)), run, &what);
        let shown = look.at(run[0] + 1.5, run[1] + 1.5);
        assert!(near(shown, bytes(shows), 1), "{what}: {shown:?}");
    }

    // Each quad is a region of its own, its text along its own baseline.
    let quads = "/QuadPoints [30 100 130 100 30 80 130 80 48 36 88 66 60 20 100 50]";
    let look = left_by(
        [20.0, 10.0, 140.0, 110.0],
        &[],
        &format!("{quads} /IC [0.1 0.1 0.3] /OverlayText (AAA) /DA (/Cv 10 Tf 1 1 0 rg)"),
    );
    for letter in 0..3 {
        // A point of the letter, and one of the gap after it, in the region's
        // frame: along its foot, and up.
        let pen = ADVANCE * 10.0 * f64::from(letter);
        for (along, up, want) in [(pen + 1.5, 1.5, ink), (pen + 6.0, 1.5, ground)] {
            let level = look.at(30.0 + along, 80.0 + 20.0 - 8.5 + up);
            assert!(near(level, want, 1), "letter {letter}: {level:?}");
            let up = 20.0 - 8.5 + up;
            let turned = look.at(60.0 + 0.8 * along - 0.6 * up, 20.0 + 0.6 * along + 0.8 * up);
            assert!(near(turned, want, 1), "letter {letter}, turned: {turned:?}");
        }
    }
    assert_eq!(look.at(30.0, 40.0), WHITE, "between its regions, the page");
    assert_eq!(look.at(85.0, 30.0), WHITE, "between its regions, the page");

    // Repeated: as many on a line as go, a space between, and lines until the
    // region is full.
    let look = left_by(
        rect,
        &[],
        "/IC [0.1 0.1 0.3] /OverlayText (AA) /DA (/Cv 10 Tf 1 1 0 rg) /Repeat true",
    );
    let (word, gap) = (2.0 * ADVANCE * 10.0, SPACE * 10.0);
    let fit = ((100.0 + gap) / (word + gap)).floor();
    for line in 0..3 {
        let baseline = 60.0 - 8.5 - 11.5 * f64::from(line);
        let run = [
            20.0,
            baseline,
            20.0 + fit * (word + gap) - gap - (ADVANCE - WEDGE.0) * 10.0,
            baseline + WEDGE.1 * 10.0,
        ];
        let within = [20.0, baseline - 1.0, 120.0, baseline + 8.0];
        same_box(look.drawn_in(within, ground), run, &format!("line {line}"));
        for word_at in 0..fit as u32 {
            let x = 20.0 + f64::from(word_at) * (word + gap);
            assert!(near(look.at(x + 1.5, baseline + 1.5), ink, 1));
            assert_eq!(look.at(x + word + 1.0, baseline + 1.5), ground);
        }
    }
    // The fourth begins inside the region, and is cut where the region ends.
    assert!(near(look.at(21.5, 20.5), ink, 1));
    assert_eq!(look.at(21.5, 19.5), WHITE);

    // No size is the largest whole one at which every line fits: over forty by
    // twenty, two words go on one line at nine, and at ten want a second that
    // there is no room for.
    let look = left_by(
        [20.0, 20.0, 60.0, 40.0],
        &[],
        "/OverlayText (AAA AAA) /DA (/Cv 0 Tf 0 0 1 rg)",
    );
    let run = [
        20.0,
        40.0 - 0.85 * 9.0,
        20.0 + (6.0 * ADVANCE + SPACE - (ADVANCE - WEDGE.0)) * 9.0,
        40.0 - 0.15 * 9.0 - (0.7 - WEDGE.1) * 9.0,
    ];
    same_box(
        look.drawn_in([0.0, 0.0, 240.0, 140.0], WHITE),
        run,
        "at nine",
    );

    // /RO, its origin at the lower left of /Rect, before every other entry.
    let form = stream_object(
        "/Type /XObject /Subtype /Form /BBox [0 0 30 10]",
        b"0 0.4 0.2 rg 0 0 60 10 re f",
    );
    let look = left_by(
        rect,
        &[form],
        &format!("/RO {FIRST_OBJECT} 0 R /IC [0 0 0] /OverlayText (AAA)"),
    );
    let drawn = look.drawn_in([0.0, 0.0, 240.0, 140.0], WHITE);
    same_box(drawn, [20.0, 20.0, 50.0, 30.0], "/RO");
    assert_eq!(look.at(35.0, 25.0), bytes([0.0, 0.4, 0.2]));
}

fn a_watermark_lies_along_the_diagonal() {
    let marked = |rect: [f64; 4], entries: &str| {
        let [x0, y0, x1, y1] = rect;
        let text = format!(
            "<< /Type /Annot /Subtype /Watermark /Rect [{x0} {y0} {x1} {y1}] \
             /DA (/Cv 5 Tf 0 1 0 rg) {entries} >>"
        );
        let look = Look::alone(SHEET, &[], &text);
        assert_eq!(look.bbox, rect, "{entries}: it is sized by /Rect");
        look
    };
    // (the rectangle, /Contents, how many letters each of its lines has)
    let cases: [([f64; 4], &str, &[usize]); 3] = [
        ([10.0, 10.0, 130.0, 100.0], "AAAA", &[4]),
        ([20.0, 5.0, 70.0, 135.0], "\\n AAAAA", &[5]),
        ([5.0, 40.0, 235.0, 120.0], "AA\\rAAAA\\nA", &[2, 4, 1]),
    ];
    for (rect, contents, lines) in cases {
        let [x0, y0, x1, y1] = rect;
        let look = marked(rect, &format!("/Contents ({contents})"));
        let (width, height) = (x1 - x0, y1 - y0);
        let diagonal = (width * width + height * height).sqrt();
        let (cos, sin) = (width / diagonal, height / diagonal);
        // The lines' rectangle, in sizes, and the size at which it goes in.
        let longest = lines.iter().copied().max().unwrap_or(0) as f64;
        let wide = longest * ADVANCE;
        let high = 0.85 + 1.15 * (lines.len() as f64 - 1.0) + 0.25;
        let size = (width / (wide * cos + high * sin)).min(height / (wide * sin + high * cos));
        let at = |along: f64, down: f64| {
            let (along, up) = ((along - wide / 2.0) * size, (high / 2.0 - down) * size);
            (
                (x0 + x1) / 2.0 + cos * along - sin * up,
                (y0 + y1) / 2.0 + sin * along + cos * up,
            )
        };
        let what = format!("{contents:?} in {rect:?}");
        for along in [0.0, wide] {
            for down in [0.0, high] {
                let (x, y) = at(along, down);
                assert!(
                    x > x0 - 1e-6 && x < x1 + 1e-6 && y > y0 - 1e-6 && y < y1 + 1e-6,
                    "{what}: the words' rectangle is inside /Rect"
                );
            }
        }

        let grey = bytes([0.75; 3]);
        let mut bounds = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for (index, &letters) in lines.iter().enumerate() {
            let baseline = 0.85 + 1.15 * index as f64;
            let start = (wide - letters as f64 * ADVANCE) / 2.0;
            for letter in 0..letters {
                let pen = start + letter as f64 * ADVANCE;
                let inside = at(pen + 0.15, baseline - 0.15);
                assert!(
                    near(look.at(inside.0, inside.1), grey, 1),
                    "{what}: a letter"
                );
                let under = at(pen + 0.15, baseline + 0.12);
                assert_eq!(look.at(under.0, under.1), WHITE, "{what}: its foot");
                // The wedge's outline: its foot, its back, and the curve from
                // the one to the other by way of its upper right.
                for step in 0..=16 {
                    let t = f64::from(step) / 16.0;
                    let (u, v) = (1.0 - t, t);
                    let x = WEDGE.0 * (u * u + 2.0 * u * v);
                    let y = WEDGE.1 * (v * v + 2.0 * u * v);
                    for (x, y) in [(x, y), (0.0, y), (x, 0.0)] {
                        let (x, y) = at(pen + x, baseline - y);
                        bounds = [
                            bounds[0].min(x),
                            bounds[1].min(y),
                            bounds[2].max(x),
                            bounds[3].max(y),
                        ];
                    }
                }
            }
        }
        same_box(
            look.drawn_in([0.0, 0.0, 240.0, 140.0], WHITE),
            bounds,
            &what,
        );
    }

    // /C is its ink, /CA how strong it is, and /FixedPrint says where a printer
    // puts it and not what it looks like.
    let rect = [10.0, 10.0, 130.0, 100.0];
    let look = marked(rect, "/Contents (A) /C [0 0 1] /CA 0.5");
    assert!(look
        .pixels(rect)
        .iter()
        .any(|(_, colour)| near(*colour, [127, 127, 255], 1)));
    assert_eq!(
        marked(rect, "/Contents (AAAA)").content,
        marked(
            rect,
            "/Contents (AAAA) /FixedPrint << /Type /FixedPrint /H 0.5 /V 0.5 >>"
        )
        .content
    );
}

/// The design's ground for a poster that names none.
const SLATE: [f64; 3] = [0.20, 0.22, 0.26];

/// An annotation of `subtype` in `rect` with the entries `entries`, alone on
/// [`SHEET`], its appearance held to be the size of `rect`.
fn alone(subtype: &str, rect: [f64; 4], objects: &[Vec<u8>], entries: &str) -> Look {
    let [x0, y0, x1, y1] = rect;
    let text =
        format!("<< /Type /Annot /Subtype /{subtype} /Rect [{x0} {y0} {x1} {y1}] {entries} >>");
    let look = Look::alone(SHEET, objects, &text);
    assert_eq!(look.bbox, rect, "{subtype} {entries}: it is sized by /Rect");
    look
}

/// A mark of the design's posters, by what it puts at points of its square, in
/// twenty-fourths of its side.
type Marked = &'static [(f64, f64, Shows)];

#[rustfmt::skip]
const PLAY: Marked = &[
    (2.0, 12.0, Mark), (12.0, 22.0, Mark), (22.0, 12.0, Mark), (12.0, 2.0, Mark),
    (9.0, 12.0, Mark), (17.0, 12.0, Mark), (9.0, 17.0, Mark), (9.0, 7.0, Mark),
    (15.0, 17.0, Body), (15.0, 7.0, Body), (6.0, 12.0, Body), (20.0, 12.0, Body),
    (0.5, 12.0, Body), (3.0, 3.0, Body),
];
#[rustfmt::skip]
const SPEAKER: Marked = &[
    (4.5, 12.0, Mark), (10.0, 12.0, Mark), (12.5, 5.0, Mark), (17.0, 12.0, Mark),
    (21.0, 12.0, Mark), (15.0, 12.0, Body), (19.0, 12.0, Body), (4.5, 17.0, Body),
];
#[rustfmt::skip]
const CUBE: Marked = &[
    (5.0, 12.0, Mark), (19.0, 12.0, Mark), (8.5, 18.0, Mark), (15.5, 6.0, Mark),
    (12.0, 8.0, Mark), (8.5, 14.0, Mark), (15.5, 14.0, Mark), (12.0, 16.0, Body),
    (8.5, 10.0, Body), (15.5, 10.0, Body), (12.0, 2.0, Body), (3.0, 12.0, Body),
];

/// Reads `mark` in the middle of `within`, on a square half its shorter side,
/// turned counter-clockwise by `quarters`, on `ground`.
fn is_marked(
    look: &Look,
    mark: Marked,
    within: [f64; 4],
    quarters: u32,
    ground: [f64; 3],
    what: &str,
) {
    let [x0, y0, x1, y1] = within;
    let unit = (x1 - x0).min(y1 - y0) / 48.0;
    let light = 0.299 * ground[0] + 0.587 * ground[1] + 0.114 * ground[2] >= 0.5;
    let ink = if light { [0u8; 3] } else { [255; 3] };
    for &(x, y, shows) in mark {
        let (mut dx, mut dy) = (x - 12.0, y - 12.0);
        for _ in 0..quarters {
            (dx, dy) = (-dy, dx);
        }
        let got = look.at((x0 + x1) / 2.0 + unit * dx, (y0 + y1) / 2.0 + unit * dy);
        let want = if shows == Mark { ink } else { bytes(ground) };
        assert!(
            near(got, want, 2),
            "{what}: ({x}, {y}) is {got:?}, not {want:?}"
        );
    }
}

/// Reads a poster's ground and the border just inside its edges, `width` thick
/// in `edge`.
fn is_framed(
    look: &Look,
    rect: [f64; 4],
    ground: [f64; 3],
    edge: [f64; 3],
    width: f64,
    what: &str,
) {
    let [x0, y0, x1, y1] = rect;
    let (x, y) = (x0 + 7.0, y0 + 7.0);
    for (at, want) in [
        ((x, y0 + width / 2.0), edge),
        ((x, y1 - width / 2.0), edge),
        ((x0 + width / 2.0, y), edge),
        ((x1 - width / 2.0, y), edge),
        ((x, y0 + width + 0.5), ground),
        ((x1 - width - 0.5, y), ground),
        ((x0 - 0.5, y), [1.0; 3]),
        ((x, y1 + 0.5), [1.0; 3]),
    ] {
        let got = look.at(at.0, at.1);
        assert!(near(got, bytes(want), 1), "{what}: {at:?} is {got:?}");
    }
}

/// **Posters and printer's marks** (12.5.6.17, .18 and .20, 13.6.2, and ISO
/// 32000-2's 13.7.2, the design's sections of those names): each subtype gets an
/// appearance from its dictionary's entries — a movie from its movie
/// dictionary's `/Poster`, `/Aspect` and `/Rotate`; a screen from its `/MK`'s
/// `/BG`, `/BC`, `/I`, `/IF` and `/R`; a 3D artwork from the view it opens with
/// and its view box; rich media from its configuration; a printer's mark from
/// `/MN` — and all of them from `/C`, `/BS` and `/Rect`.
#[test]
fn posters_and_print_marks_are_drawn() {
    a_movie_shows_its_poster();
    a_screen_shows_its_icon();
    a_3d_artwork_shows_its_background();
    rich_media_shows_what_it_plays();
    a_printers_mark_is_ink_on_the_sheet();
}

fn a_movie_shows_its_poster() {
    let rect = [20.0, 20.0, 140.0, 116.0];
    for (entries, ground, quarters) in [
        ("/Movie << /F (a.mpg) >>", SLATE, 0),
        (
            "/Movie << /F (a.mpg) /Poster true >> /C [0.9 0.9 0.8]",
            [0.9, 0.9, 0.8],
            0,
        ),
        // A quarter clockwise is three the other way.
        ("/Movie << /F (a.mpg) /Rotate 90 >>", SLATE, 3),
        ("/Movie << /F (a.mpg) /Rotate 180 >> /C []", [1.0; 3], 2),
    ] {
        let look = alone("Movie", rect, &[], entries);
        is_framed(&look, rect, ground, [0.0; 3], 1.0, entries);
        is_marked(&look, PLAY, rect, quarters, ground, entries);
    }

    // Two samples side by side, and what the border leaves: 112 by 88.
    let samples = stream_object(
        "/Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8",
        &[255, 0, 0, 0, 0, 255],
    );
    let samples = [samples];
    let poster = |more: &str| {
        let movie = format!("/Movie << /F (a.mpg) /Poster {FIRST_OBJECT} 0 R {more} >>");
        alone("Movie", rect, &samples, &format!("{movie} /BS << /W 4 >>"))
    };
    let (red, blue) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let middle = (80.0, 68.0);
    // (the entries, half its size on the page, and what is a quarter of the
    // way in from its left, its right, its foot and its head)
    let mixed = None;
    for (more, half, left, right, foot, head) in [
        ("", (56.0, 28.0), Some(red), Some(blue), mixed, mixed),
        (
            "/Aspect [1 1]",
            (44.0, 44.0),
            Some(red),
            Some(blue),
            mixed,
            mixed,
        ),
        (
            "/Aspect [112 22]",
            (56.0, 11.0),
            Some(red),
            Some(blue),
            mixed,
            mixed,
        ),
        // On its end, its left at the head: 88 high and 44 across.
        (
            "/Rotate 90",
            (22.0, 44.0),
            mixed,
            mixed,
            Some(blue),
            Some(red),
        ),
        (
            "/Rotate 270",
            (22.0, 44.0),
            mixed,
            mixed,
            Some(red),
            Some(blue),
        ),
        (
            "/Rotate 180",
            (56.0, 28.0),
            Some(blue),
            Some(red),
            mixed,
            mixed,
        ),
    ] {
        let look = poster(more);
        let what = format!("a poster {more}");
        for ((dx, dy), want) in [
            ((-0.5, 0.0), left),
            ((0.5, 0.0), right),
            ((0.0, -0.5), foot),
            ((0.0, 0.5), head),
        ] {
            let got = look.at(middle.0 + dx * half.0, middle.1 + dy * half.1);
            if let Some(want) = want {
                assert_eq!(got, bytes(want), "{what}: at ({dx}, {dy})");
            }
        }
        // Its edges: the picture inside them, and outside them the ground, or
        // the border where it goes that far.
        for (dx, dy, spare) in [
            (half.0, 3.0, 56.0 - half.0),
            (-half.0, 3.0, 56.0 - half.0),
            (3.0, half.1, 44.0 - half.1),
            (3.0, -half.1, 44.0 - half.1),
        ] {
            let at = |by: f64| {
                let (sx, sy) = if dx.abs() == half.0 {
                    (dx.signum(), 0.0)
                } else {
                    (0.0, dy.signum())
                };
                look.at(middle.0 + dx + by * sx, middle.1 + dy + by * sy)
            };
            let inside = at(-0.5);
            assert!(
                inside == bytes(red) || inside == bytes(blue),
                "{what}: {inside:?}"
            );
            let outside = if spare > 1.0 { SLATE } else { [0.0; 3] };
            assert_eq!(at(0.5), bytes(outside), "{what}: outside its edge");
        }
    }
}

fn a_screen_shows_its_icon() {
    let rect = [20.0, 20.0, 140.0, 116.0];
    // Without an icon: the characteristics' colours, and the mark turned
    // counter-clockwise by /R.
    let look = alone(
        "Screen",
        rect,
        &[],
        "/MK << /BG [0.9 0.8 0.7] /BC [0 0.5 0] /R 90 >> /BS << /W 3 >> /C [0 0 1]",
    );
    is_framed(
        &look,
        rect,
        [0.9, 0.8, 0.7],
        [0.0, 0.5, 0.0],
        3.0,
        "/BG and /BC",
    );
    is_marked(&look, PLAY, rect, 1, [0.9, 0.8, 0.7], "/R 90");
    let look = alone("Screen", rect, &[], "");
    is_framed(&look, rect, SLATE, [0.0; 3], 1.0, "a bare screen");
    is_marked(&look, PLAY, rect, 0, SLATE, "a bare screen");

    // An icon thirty by twelve whose left third is red and whose foot is green.
    let icon = stream_object(
        "/Type /XObject /Subtype /Form /BBox [100 100 130 112]",
        b"0 0 1 rg 100 100 30 12 re f 1 0 0 rg 100 100 10 12 re f 0 1 0 rg 110 100 20 6 re f",
    );
    let icon = [icon];
    let (red, green, blue) = ([255, 0, 0], [0, 255, 0], [0, 0, 255]);
    // (/IF, /R, the rest of /MK, where the icon is, and the corner of it that
    // its left and its foot meet at: 0 the lower left, and round from there)
    let inside = [24.0, 24.0, 136.0, 112.0];
    for (fit, turn, more, want) in [
        // In proportion inside a border four thick: 112 by 44.8.
        ("", 0, "/BC [0]", [24.0, 45.6, 136.0, 90.4]),
        ("/S /A", 0, "/BC [0]", inside),
        ("/S /A /FB true", 0, "/BC [0]", rect),
        ("/SW /N", 0, "/BC [0]", [65.0, 62.0, 95.0, 74.0]),
        ("/SW /B /A [0 0]", 0, "/BC [0]", [24.0, 24.0, 54.0, 36.0]),
        ("/SW /S /A [1 1]", 0, "/BC [0]", [24.0, 67.2, 136.0, 112.0]),
        // No border is drawn that /BC does not colour, and it takes no room.
        ("/SW /N /A [1 0]", 0, "", [110.0, 20.0, 140.0, 32.0]),
        // Turned, its left is at the foot and its foot at the right.
        ("/SW /N /A [0 0]", 1, "", [128.0, 20.0, 140.0, 50.0]),
        ("/SW /N", 2, "", [65.0, 62.0, 95.0, 74.0]),
        ("/SW /N /A [0 0]", 3, "", [20.0, 86.0, 32.0, 116.0]),
    ] {
        let what = format!("/IF << {fit} >> /R {} {more}", 90 * turn);
        let looks = format!(
            "/MK << /I {FIRST_OBJECT} 0 R /IF << {fit} >> /R {} {more} >> /BS << /W 4 >>",
            90 * turn
        );
        let look = alone("Screen", rect, &icon, &looks);
        let coloured: Vec<[f64; 4]> = look
            .pixels(rect)
            .into_iter()
            .filter(|(_, colour)| [red, green, blue].contains(colour))
            .map(|((x, y), _)| [x - 0.125, y - 0.125, x + 0.125, y + 0.125])
            .collect();
        let covered = coloured.iter().copied().reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        same_box(covered, want, &what);
        // A sixth in from its left, and past the third its foot and its head.
        let [x0, y0, x1, y1] = want;
        let at = |along: f64, up: f64| {
            let (fx, fy) = match turn {
                0 => (along, up),
                1 => (1.0 - up, along),
                2 => (1.0 - along, 1.0 - up),
                _ => (up, 1.0 - along),
            };
            look.at(x0 + (x1 - x0) * fx, y0 + (y1 - y0) * fy)
        };
        assert_eq!(at(1.0 / 6.0, 0.25), red, "{what}: its left");
        assert_eq!(at(1.0 / 6.0, 0.75), red, "{what}: its left");
        assert_eq!(at(2.0 / 3.0, 0.25), green, "{what}: its foot");
        assert_eq!(at(2.0 / 3.0, 0.75), blue, "{what}: its head");
        // Nothing is drawn round it that is not said.
        let (outside, edge) = (look.at(26.0, 26.0), look.at(21.0, 100.0));
        if more.is_empty() {
            assert!([outside, edge]
                .iter()
                .all(|c| *c == WHITE || *c == red || *c == green));
        } else if !fit.contains("/FB") {
            assert_eq!(edge, [0; 3], "{what}: its border");
        }
    }
}

fn a_3d_artwork_shows_its_background() {
    let rect = [20.0, 20.0, 140.0, 116.0];
    let view = |name: &str, colour: &str, more: &str| {
        format!("<< /Type /3DView /XN ({name}) /IN ({name}) /BG << /C [{colour}] {more} >> >>")
    };
    let artwork = stream_object(
        &format!(
            "/Type /3D /Subtype /U3D /DV 1 /VA [{} {} {}]",
            view("front", "1 0.9 0.8", ""),
            view("back", "0.1 0.3 0.2", ""),
            view("whole", "0.8 0.9 1", "/EA true")
        ),
        b"U3D",
    );
    let artwork = [artwork];
    let shown = |entries: &str| {
        let entries = format!("/3DD {FIRST_OBJECT} 0 R {entries}");
        alone("3D", rect, &artwork, &entries)
    };
    let (front, back, whole) = ([1.0, 0.9, 0.8], [0.1, 0.3, 0.2], [0.8, 0.9, 1.0]);
    for (entries, ground) in [
        ("", back),
        ("/3DV 0", front),
        ("/3DV (whole)", whole),
        ("/3DV /L", whole),
        ("/3DV << /BG << >> >>", [1.0; 3]),
        ("/3DV << >> /C [0.4 0.4 0.4]", [0.4; 3]),
        ("/3DV << >>", SLATE),
    ] {
        let look = shown(entries);
        is_framed(&look, rect, ground, [0.0; 3], 1.0, entries);
        is_marked(&look, CUBE, rect, 0, ground, entries);
    }
    // A view box of 60 by 60 whose middle is (-20, 10) from /Rect's.
    let around = [30.0, 48.0, 90.0, 108.0];
    let boxed = "/3DB [-50 -20 10 40]";
    let look = shown(&format!("/3DV (front) {boxed} /C [0 0 0.6]"));
    is_framed(&look, rect, [0.0, 0.0, 0.6], [0.0; 3], 1.0, boxed);
    is_marked(&look, CUBE, around, 0, front, boxed);
    for (x, y, want) in [
        (30.5, 48.5, front),
        (89.5, 107.5, front),
        (29.5, 48.5, [0.0, 0.0, 0.6]),
        (90.5, 107.5, [0.0, 0.0, 0.6]),
    ] {
        assert_eq!(look.at(x, y), bytes(want), "the view box at ({x}, {y})");
    }
    let look = shown(&format!("/3DV (whole) {boxed} /C [0 0 0.6]"));
    is_framed(&look, rect, whole, [0.0; 3], 1.0, "/EA true");
    is_marked(&look, CUBE, around, 0, whole, "/EA true");
}

fn rich_media_shows_what_it_plays() {
    let rect = [20.0, 20.0, 140.0, 116.0];
    let content = "/RichMediaContent << /Configurations [<< /Subtype /Sound >>] \
                   /Views [<< /BG << /C [1 1 0.8] >> >>] >>";
    let settings =
        |entries: &str| format!("{content} /RichMediaSettings << /Activation << {entries} >> >>");
    for (entries, mark, ground) in [
        (content.to_owned(), SPEAKER, SLATE),
        (settings("/Condition /XA"), SPEAKER, SLATE),
        (
            settings("/Configuration << /Subtype /Video >>"),
            PLAY,
            SLATE,
        ),
        (
            settings("/Configuration << /Subtype /3D >>"),
            CUBE,
            [1.0, 1.0, 0.8],
        ),
        (
            settings("/Configuration << /Subtype /3D >> /View << >>") + " /C [0.3 0 0]",
            CUBE,
            [0.3, 0.0, 0.0],
        ),
        (String::from("/C [0.8 1 0.8]"), PLAY, [0.8, 1.0, 0.8]),
    ] {
        let look = alone("RichMedia", rect, &[], &entries);
        is_framed(&look, rect, ground, [0.0; 3], 1.0, &entries);
        is_marked(&look, mark, rect, 0, ground, &entries);
    }
}

fn a_printers_mark_is_ink_on_the_sheet() {
    let black = [0u8; 3];
    // A target: a square of 96 in the middle, a ring of radius 32 and a cross,
    // 0.96 thick, whatever /C says.
    let rect = [20.0, 20.0, 140.0, 116.0];
    for entries in ["/MN /RegistrationTarget", "/C [1 0 0]"] {
        let look = alone("PrinterMark", rect, &[], entries);
        let diagonal = 32.0 * 0.5f64.sqrt();
        for (dx, dy, want) in [
            (32.0, 0.0, black),
            (0.0, -32.0, black),
            (diagonal, diagonal, black),
            (-diagonal, diagonal, black),
            (47.0, 0.0, black),
            (-47.0, 0.0, black),
            (0.0, 47.0, black),
            (0.0, 0.0, black),
            (10.0, 10.0, WHITE),
            (30.0, 5.0, WHITE),
            (40.0, 1.0, WHITE),
            (49.0, 0.0, WHITE),
        ] {
            let got = look.at(80.0 + dx, 68.0 + dy);
            assert!(near(got, want, 2), "{entries}: ({dx}, {dy}) is {got:?}");
        }
    }

    // A colour bar, along its rectangle's longer side.
    let patches = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 1.0, 0.0],
        [1.0, 0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0, 0.0],
        [1.0, 1.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 0.75],
        [0.0, 0.0, 0.0, 0.5],
        [0.0, 0.0, 0.0, 0.25],
    ];
    let across = alone(
        "PrinterMark",
        [10.0, 20.0, 230.0, 40.0],
        &[],
        "/MN /ColorBar",
    );
    let down = alone(
        "PrinterMark",
        [10.0, 10.0, 20.0, 131.0],
        &[],
        "/MN /ColorBar",
    );
    for (index, [c, m, y, k]) in patches.into_iter().enumerate() {
        let want = bytes([c, m, y].map(|v| (1.0 - v) * (1.0 - k)));
        let from = index as f64;
        for part in [0.05, 0.95] {
            let got = across.at(10.0 + 20.0 * (from + part), 30.0);
            assert!(near(got, want, 1), "patch {index} across: {got:?}");
            let got = down.at(15.0, 131.0 - 11.0 * (from + part));
            assert!(near(got, want, 1), "patch {index} down: {got:?}");
        }
    }

    // Any other name lettered: `CROP MARKS` is wider than it is high for these
    // two, so it is as wide as the one and as high as the other.
    for (rect, wide) in [
        ([20.0, 20.0, 80.0, 60.0], true),
        ([20.0, 20.0, 230.0, 30.0], false),
    ] {
        let look = alone("PrinterMark", rect, &[], "/MN /CropMarks");
        let drawn = look.drawn_in(rect, WHITE).expect("its words are drawn");
        let [x0, y0, x1, y1] = rect;
        let filled = if wide {
            (drawn[2] - drawn[0]) / (x1 - x0)
        } else {
            (drawn[3] - drawn[1]) / (y1 - y0)
        };
        assert!((0.97..=1.0).contains(&filled), "{rect:?}: {filled}");
        let (cx, cy) = ((drawn[0] + drawn[2]) / 2.0, (drawn[1] + drawn[3]) / 2.0);
        assert!((cx - (x0 + x1) / 2.0).abs() < 0.5 && (cy - (y0 + y1) / 2.0).abs() < 0.5);
        assert!(look
            .pixels(rect)
            .iter()
            .all(|(_, c)| between(*c, WHITE, black)));
    }

    // The target is on every plate the page has, a spot colorant's too.
    let target = b"<< /Type /Annot /Subtype /PrinterMark /Rect [20 20 140 116] >>".to_vec();
    let document = edited(
        "a target on every plate",
        page_file(SHEET, "", &[target]),
        |editor| {
            let tint = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0.5 1 0] /N 1 >>";
            let space = format!("[/Separation /Orange /DeviceCMYK {tint}]");
            let mut sink = tinker_pdf_cos::WarningSink::new();
            let space = tinker_pdf_cos::parse_object_at(
                space.as_bytes(),
                0,
                editor.document().names_table(),
                &mut sink,
            );
            let name = editor
                .add_resource(0, b"ColorSpace", b"Or", space.object)
                .expect("the page has the space");
            let name = String::from_utf8(name).expect("a name of letters");
            let square = format!("/{name} cs 1 scn 0 0 10 10 re f");
            assert!(editor.append_content(0, square.as_bytes()));
            let dict = unlooked(editor, FIRST_OBJECT);
            editor.add_annotation(0, dict).expect("the mark is added");
        },
    );
    let options = SeparationOptions {
        render: RenderOptions::at_dpi(72.0 * Look::SCALE),
        ..SeparationOptions::default()
    };
    let plates = document.page(0).expect("the page").separations(&options);
    assert_eq!(plates.plates.len(), 5, "four process plates and a spot");
    for plate in &plates.plates {
        let name = String::from_utf8_lossy(&plate.name).into_owned();
        let row = (plates.height as f64 - 68.0 * Look::SCALE) as usize;
        let tint = |x: f64| plate.tints[row * plates.width as usize + (x * Look::SCALE) as usize];
        assert_eq!(tint(40.0), 255, "{name}: the cross is solid ink");
        assert_eq!(tint(15.0), 0, "{name}: and there is none beside it");
    }
}
