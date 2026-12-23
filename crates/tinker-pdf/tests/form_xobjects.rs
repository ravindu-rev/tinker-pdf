//! Form XObjects are clipped to their bounding box (8.10.2).
//!
//! Forms are how most producers place repeated content — a letterhead, a
//! stamp, a chart drawn once and invoked per page — so a form that paints
//! outside its box paints over the rest of the page, every time it appears.
//! It reads as a defect in the page rather than in the form, which is what
//! makes it expensive to find.
//!
//! This is the same defect as the annotation one, a layer down: an appearance
//! stream *is* a form XObject, and the two were both unclipped.

use tinker_pdf::{Document, RenderOptions};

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

/// The middle of the page's lower-left quarter, in device pixels.
///
/// The page is forty points and the bitmap is whatever the default resolution
/// makes of that, so quarters have to be named as fractions of the bitmap.
/// Reading device pixels as if they were points is how the first version of
/// these tests sampled the wrong quarter entirely.
fn lower_left(bitmap: &tinker_pdf::Bitmap) -> (u32, u32) {
    (bitmap.width / 4, bitmap.height * 3 / 4)
}

/// The middle of the page's upper-right quarter. Device space puts y = 0 at
/// the top, so this is a *small* y.
fn upper_right(bitmap: &tinker_pdf::Bitmap) -> (u32, u32) {
    (bitmap.width * 3 / 4, bitmap.height / 4)
}

/// A 40×40 page invoking a form whose content and box are given.
fn document(bbox: &str, matrix: &str, form_content: &str) -> Vec<u8> {
    let page_content = "q /Fm0 Do Q";
    let page = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
   /Resources << /XObject << /Fm0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{page_content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form {bbox} {matrix}\n\
   /Length {} >>\nstream\n{form_content}\nendstream\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
        page_content.len(),
        form_content.len()
    );
    page.into_bytes()
}

/// The headline: a form that fills the whole page is cut to its box.
#[test]
fn a_form_is_clipped_to_its_bounding_box() {
    let bytes = document("/BBox [0 0 20 20]", "", "1 0 0 rg 0 0 40 40 re f");
    let bitmap = render(bytes);

    let (x, y) = lower_left(&bitmap);
    let inside = pixel(&bitmap, x, y);
    assert!(
        inside.0 > 200 && inside.1 < 60,
        "the form draws inside its box, got {inside:?}"
    );

    let (x, y) = upper_right(&bitmap);
    let outside = pixel(&bitmap, x, y);
    assert!(
        outside.0 > 200 && outside.1 > 200 && outside.2 > 200,
        "and nothing spilled outside it, got {outside:?}"
    );
}

/// The clip is in form space, so `/Matrix` moves it with the content. A clip
/// applied in the wrong space is the subtle version: the form renders, just
/// with the wrong part of it showing.
#[test]
fn the_box_moves_with_the_forms_matrix() {
    // The box covers form-space 0..20, and the matrix shifts everything up
    // and right by 20, so the visible quarter is the top-right one.
    let bytes = document(
        "/BBox [0 0 20 20]",
        "/Matrix [1 0 0 1 20 20]",
        "1 0 0 rg 0 0 40 40 re f",
    );
    let bitmap = render(bytes);

    let (x, y) = upper_right(&bitmap);
    let inside = pixel(&bitmap, x, y);
    assert!(
        inside.0 > 200 && inside.1 < 60,
        "the box moved with the matrix, got {inside:?}"
    );

    let (x, y) = lower_left(&bitmap);
    let outside = pixel(&bitmap, x, y);
    assert!(
        outside.0 > 200 && outside.1 > 200 && outside.2 > 200,
        "and the original quarter is now empty, got {outside:?}"
    );
}

/// 7.3.10: the numbers of a form's box and of its matrix may be objects of their own,
/// as either array may, and it is the first of them that count.
#[test]
fn a_form_is_placed_by_its_numbers_wherever_they_are() {
    const FILL: &str = "1 0 0 rg 0 0 40 40 re f";
    let placed = |bbox: &str, matrix: &str| {
        let bytes = String::from_utf8(document(bbox, matrix, FILL)).expect("it is text");
        let apart = "6 0 obj\n20\nendobj\n\
                     7 0 obj\n[1 0 0 1 6 0 R 6 0 R]\nendobj\n\
                     trailer\n<< /Size 8";
        let bytes = bytes.replace("trailer\n<< /Size 6", apart);
        assert!(bytes.contains("/Size 8"), "the two objects are there");
        render(bytes.into_bytes()).data
    };
    let expected = placed("/BBox [0 0 20 20]", "/Matrix [1 0 0 1 20 20]");
    assert_ne!(expected, placed("/BBox [0 0 20 20]", ""));
    for (bbox, matrix) in [
        ("/BBox [0 0 6 0 R 6 0 R]", "/Matrix [1 0 0 1 20 20]"),
        ("/BBox [0 0 20 20]", "/Matrix [1 0 0 1 6 0 R 6 0 R]"),
        ("/BBox [0 0 20 20]", "/Matrix 7 0 R"),
        ("/BBox [0 0 20 20 /No]", "/Matrix [1 0 0 1 20 20 /No]"),
    ] {
        assert!(placed(bbox, matrix) == expected, "{bbox} {matrix}");
    }
}

/// The clip must not survive the form. A form clipping to its own box and
/// then leaking that clip would erase whatever the page drew afterwards.
#[test]
fn the_clip_does_not_outlive_the_form() {
    let page_content = "q /Fm0 Do Q 0 0 1 rg 20 20 20 20 re f";
    let form_content = "1 0 0 rg 0 0 40 40 re f";
    let bytes = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
   /Resources << /XObject << /Fm0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{page_content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 20 20]\n\
   /Length {} >>\nstream\n{form_content}\nendstream\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
        page_content.len(),
        form_content.len()
    )
    .into_bytes();

    let bitmap = render(bytes);

    // The blue square is drawn after the form, in the quarter the form's clip
    // excluded. If the clip leaked, it would be missing.
    let (x, y) = upper_right(&bitmap);
    let after = pixel(&bitmap, x, y);
    assert!(
        after.2 > 200 && after.0 < 60,
        "what the page drew after the form is still there, got {after:?}"
    );
}

/// Nor may a `q` the form leaves open keep its clip alive. The page invokes
/// the form outside any `q` of its own, and the form's content ends inside
/// one; the renderer keeps one stack for both, so unless the interpreter
/// closes the form's `q` before the form ends, the form's end pops the `q`'s
/// state and the box goes on clipping the rest of the page.
#[test]
fn a_q_the_form_leaves_open_does_not_keep_its_clip() {
    let page_content = "/Fm0 Do 0 0 1 rg 20 20 20 20 re f";
    let form_content = "1 0 0 rg 0 0 40 40 re f q";
    let bytes = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
   /Resources << /XObject << /Fm0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{page_content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 20 20]\n\
   /Length {} >>\nstream\n{form_content}\nendstream\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
        page_content.len(),
        form_content.len()
    )
    .into_bytes();

    let bitmap = render(bytes);
    let (x, y) = upper_right(&bitmap);
    let after = pixel(&bitmap, x, y);
    assert!(
        after.2 > 200 && after.0 < 60,
        "what the page drew after the form is outside the form's box and still there, got {after:?}"
    );
}

/// 8.10.2 makes the box required, but a file that omits it gets an unclipped
/// form rather than no form (ruling 2).
#[test]
fn a_form_without_a_box_still_draws() {
    let bytes = document("", "", "1 0 0 rg 0 0 20 20 re f");
    let bitmap = render(bytes);

    let (x, y) = lower_left(&bitmap);
    let there = pixel(&bitmap, x, y);
    assert!(
        there.0 > 200 && there.1 < 60,
        "it draws where its matrix puts it, got {there:?}"
    );
}

/// 7.9.5: a rectangle's corners may be given in either order, and a box
/// written backwards must clip to the same area rather than to nothing.
#[test]
fn a_backwards_bounding_box_clips_the_same_area() {
    let bytes = document("/BBox [20 20 0 0]", "", "1 0 0 rg 0 0 40 40 re f");
    let bitmap = render(bytes);

    let (x, y) = lower_left(&bitmap);
    let inside = pixel(&bitmap, x, y);
    assert!(
        inside.0 > 200 && inside.1 < 60,
        "normalised rather than treated as empty, got {inside:?}"
    );
    let (x, y) = upper_right(&bitmap);
    let outside = pixel(&bitmap, x, y);
    assert!(
        outside.0 > 200 && outside.1 > 200 && outside.2 > 200,
        "and it still clips, got {outside:?}"
    );
}

/// A degenerate box must not clip everything away silently, nor panic.
#[test]
fn a_degenerate_bounding_box_does_not_panic() {
    for bbox in [
        "/BBox [0 0 0 0]",
        "/BBox [0 0 1e9999 20]",
        "/BBox [1 2 3]",
        "/BBox 7",
    ] {
        let bytes = document(bbox, "", "1 0 0 rg 0 0 20 20 re f");
        let bitmap = render(bytes);
        assert!(!bitmap.data.is_empty(), "for {bbox}");
    }
}

/// **A form resolves names against its own `/Resources`.**
///
/// 8.10.1: a form written beside one document and pasted into another brings
/// the only dictionary its names resolve in. Until this held, a form's
/// `/Resources` were consulted nowhere — a tiling pattern's were, a form's were
/// not — so a form naming an image or a colour space the page had never heard
/// of drew a placeholder.
///
/// The fixture is the shape that made it visible in the corpus: the page
/// defines `/Sp` as one separation and the form defines the *same name* as a
/// different one, so a build that resolved against the page paints the page's
/// colour and one that ignores resources entirely paints nothing. Only reading
/// the form's own dictionary gives the third answer.
#[test]
fn a_form_resolves_names_against_its_own_resources() {
    // The page's `/Sp` is a separation that paints nothing at full tint; the
    // form's `/Sp` is one that paints full black. Same name, same operand.
    let page = "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
   /Resources << /XObject << /Fm0 5 0 R >>\n\
                 /ColorSpace << /Sp [/Separation /All /DeviceGray 8 0 R] >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 11 >>\nstream\nq /Fm0 Do Q\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 40 40]\n\
   /Resources << /ColorSpace << /Sp [/Separation /All /DeviceGray 9 0 R] >> >>\n\
   /Length 34 >>\nstream\n/Sp cs 1 scn 0 0 40 40 re f\nendstream\nendobj\n\
8 0 obj\n<< /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [1] /N 1 >>\nendobj\n\
9 0 obj\n<< /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>\nendobj\n\
trailer\n<< /Size 10 /Root 1 0 R >>\n%%EOF\n";

    let doc = Document::open(page.as_bytes().to_vec()).expect("it opens");
    let bitmap = doc
        .page(0)
        .expect("a page")
        .render(&RenderOptions::at_dpi(72.0));

    let (x, y) = (bitmap.width / 2, bitmap.height / 2);
    let at = (y as usize) * bitmap.stride + (x as usize) * 3;
    let got = bitmap.data[at];
    assert_eq!(
        got, 0,
        "a full tint of the *form's* separation is black; the page's would be \
         white ({got}), and no resources at all would leave the page unpainted"
    );
}

/// Sixteen distinct forms, each drawing the next twice, are no cycle and two
/// to the sixteenth runs inside the depth cap. The nested-content budget
/// stops the tree where its floor and its rate on the content the page holds
/// say, and the render, its display list's replay and the SVG writer each say
/// so — while every form still runs once, so the last of them, which fills
/// the page's lower-left point, draws.
#[test]
fn a_tree_of_forms_past_the_nested_budget_says_so_in_every_reading() {
    use tinker_pdf::{RenderWarning, SvgWarning};

    // Objects 5 to 20, each naming the next as `/N`; the last fills.
    let mut forms = String::new();
    for object in 5..=20 {
        let (resources, content) = if object < 20 {
            (
                format!("/Resources << /XObject << /N {} 0 R >> >>", object + 1),
                "/N Do /N Do",
            )
        } else {
            (String::new(), "0 0 1 1 re f")
        };
        forms.push_str(&format!(
            "{object} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 40 40] {resources}\n\
             /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
            content.len()
        ));
    }
    let page_content = "/N Do";
    let bytes = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
   /Resources << /XObject << /N 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{page_content}\nendstream\nendobj\n\
{forms}\
trailer\n<< /Size 21 /Root 1 0 R >>\n%%EOF\n",
        page_content.len()
    );

    let doc = Document::open(bytes.into_bytes()).expect("it opens");
    let page = doc.page(0).expect("a page");
    let options = RenderOptions::at_dpi(72.0);
    let bitmap = page.render(&options);
    assert!(
        bitmap.warnings.contains(&RenderWarning::NestedBudgetSpent),
        "the render says so: {:?}",
        bitmap.warnings
    );
    assert!(
        !bitmap.warnings.contains(&RenderWarning::RecursiveContent),
        "and nothing in it is a cycle: {:?}",
        bitmap.warnings
    );
    assert_eq!(
        pixel(&bitmap, 0, bitmap.height - 1),
        (0, 0, 0),
        "the last form drew its point"
    );
    assert_eq!(
        page.display_list().render(&options).warnings,
        bitmap.warnings,
        "the replay says it as the render does"
    );
    let svg = page.to_svg(&tinker_pdf::SvgOptions::default());
    assert!(
        svg.warnings
            .iter()
            .any(|w| matches!(w, SvgWarning::Render(RenderWarning::NestedBudgetSpent))),
        "and so does the SVG writer: {:?}",
        svg.warnings
    );
}

/// A page drawing a chain of `depth` forms, objects 5 on, each drawing the
/// next once and the last filling the page's lower-left point.
fn form_chain(depth: u32) -> Vec<u8> {
    let last = 4 + depth;
    let mut forms = String::new();
    for object in 5..=last {
        let (resources, content) = if object < last {
            (
                format!("/Resources << /XObject << /N {} 0 R >> >>", object + 1),
                "/N Do",
            )
        } else {
            (String::new(), "0 0 1 1 re f")
        };
        forms.push_str(&format!(
            "{object} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 40 40] {resources}\n\
             /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
            content.len()
        ));
    }
    let page_content = "/N Do";
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40]\n\
   /Resources << /XObject << /N 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{page_content}\nendstream\nendobj\n\
{forms}\
trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
        page_content.len(),
        last + 1
    )
    .into_bytes()
}

/// **Content nested past the depth cap is named in every reading** (8.10,
/// `MAX_FORM_DEPTH`): a chain of sixteen forms runs whole, its last filling
/// the page's lower-left point, and says nothing of depth; in a chain of
/// seventeen the last is asked for by content already sixteen streams below
/// the page and does not run, so the point stays white — and the render, its
/// display list's replay, its command stream and the SVG writer each say so.
#[test]
fn a_form_nested_past_the_depth_cap_is_named_in_every_reading() {
    use tinker_pdf::{CommandKind, CommandStream, RenderWarning, SvgWarning};

    let options = RenderOptions::at_dpi(72.0);
    let doc = Document::open(form_chain(16)).expect("it opens");
    let bitmap = doc.page(0).expect("a page").render(&options);
    assert_eq!(
        pixel(&bitmap, 0, bitmap.height - 1),
        (0, 0, 0),
        "the sixteenth form drew its point"
    );
    assert!(
        !bitmap.warnings.contains(&RenderWarning::NestedTooDeep),
        "and nothing was too deep: {:?}",
        bitmap.warnings
    );

    let doc = Document::open(form_chain(17)).expect("it opens");
    let page = doc.page(0).expect("a page");
    let bitmap = page.render(&options);
    assert_eq!(
        pixel(&bitmap, 0, bitmap.height - 1),
        (255, 255, 255),
        "the seventeenth form did not run"
    );
    assert!(
        bitmap.warnings.contains(&RenderWarning::NestedTooDeep),
        "the render says so: {:?}",
        bitmap.warnings
    );
    assert_eq!(
        page.display_list().render(&options).warnings,
        bitmap.warnings,
        "the replay says it as the render does"
    );
    let stream = CommandStream::parse(&page.command_stream()).expect("the stream reads");
    assert!(
        stream
            .records()
            .iter()
            .any(|record| record.command_kind() == Some(CommandKind::DepthRefused)),
        "the command stream carries the notice"
    );
    assert_eq!(
        stream.render(&options).warnings,
        bitmap.warnings,
        "and its replay says it as the render does"
    );
    let svg = page.to_svg(&tinker_pdf::SvgOptions::default());
    assert!(
        svg.warnings
            .iter()
            .any(|w| matches!(w, SvgWarning::Render(RenderWarning::NestedTooDeep))),
        "and so does the SVG writer: {:?}",
        svg.warnings
    );
}
