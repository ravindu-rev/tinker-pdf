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

use tinker_pdf::{Document, ImageData, RenderOptions, RenderWarning, Usage};

mod look_support;
mod render_support;
mod written_support;
use look_support::{between, bytes, edited, near, page_file, unlooked, Look, FIRST_OBJECT, WHITE};
use render_support::{placed_page, PLACED_FIT, PLACED_RECT};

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

/// Each icon of Tables 172, 184 and 185 but the note.
#[rustfmt::skip]
const ICONS: [Pictured; 12] = [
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
];

/// **Icons** (12.5.6.4, .15 and .16, "Icons" of the design): each name Tables
/// 172, 184 and 185 list gets an appearance whose body is its `/C`, or the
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
