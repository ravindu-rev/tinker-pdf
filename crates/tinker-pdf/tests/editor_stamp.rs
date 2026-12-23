//! Watermarks and stamps on existing pages: `DocumentEditor::add_resource`,
//! `add_form`, `import_page_as_form` and `stamp`, drawn by this repository's
//! renderer and read back through its reader.
//!
//! Every fixture is a 60-point page, one pixel a point at the default
//! resolution, so a colour at a user-space position is a colour at a pixel.
//! The stamp is a red horizontal stripe from y = 25 to y = 35 across the
//! whole page, and the pages underneath draw in blue and green, so which of
//! them is on top at a point is a question with one-channel answers.

use tinker_pdf::{
    Dict, Document, DocumentBuilder, DocumentEditor, FormXObject, ImageData, ObjRef, Object,
    PageForm, StampPlacement, WriteMode, WriteOptions,
};

mod render_support;
use render_support::{pixel, placed_page, same_picture};
mod written_support;
use written_support::{authored, rewritten};

const PAGE: f64 = 60.0;
const WHITE: (u8, u8, u8) = (255, 255, 255);
const RED: (u8, u8, u8) = (255, 0, 0);
const GREEN: (u8, u8, u8) = (0, 255, 0);
const BLUE: (u8, u8, u8) = (0, 0, 255);
const YELLOW: (u8, u8, u8) = (255, 255, 0);

/// The pixel whose centre is at `(x, y)` in user space on page `index`.
fn at(document: &Document, index: u32, x: f64, y: f64) -> (u8, u8, u8) {
    let bitmap = document
        .page(index)
        .expect("the page")
        .render(&tinker_pdf::RenderOptions::default());
    pixel(&bitmap, x as u32, (PAGE - y) as u32)
}

fn incremental(editor: &DocumentEditor) -> Vec<u8> {
    editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    })
}

/// The red stripe, as a form over the whole page.
fn stripe(editor: &mut DocumentEditor) -> ObjRef {
    editor
        .add_form(
            &FormXObject {
                bbox: [0.0, 0.0, PAGE, PAGE],
                matrix: None,
                group: None,
                content: b"1 0 0 rg 0 25 60 10 re f",
            },
            tinker_pdf::Dict::new(),
        )
        .expect("a form")
}

/// A one-page document drawing a blue square from 10 to 50, inside `q`/`Q`.
fn blue_square() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_page(PAGE, PAGE, |page| {
        page.raw(b"q 0 0 1 rg 10 10 40 40 re f Q")
    });
    builder.finish()
}

/// The streams page `index`'s `/Contents` names.
fn contents(document: &Document, index: u32) -> Vec<ObjRef> {
    let cos = document.cos();
    let pages = tinker_pdf_cos::pages::collect(cos);
    tinker_pdf_cos::pages::contents(cos, &pages[index as usize])
}

/// Over paints on top of the page, under paints beneath it, and outside the
/// page's own drawing both show.
#[test]
fn a_stamp_over_paints_on_top_and_one_under_paints_beneath() {
    for (placement, inside) in [(StampPlacement::Over, RED), (StampPlacement::Under, BLUE)] {
        let document = authored("a blue square", blue_square());
        let mut editor = document.editor();
        let form = stripe(&mut editor);
        assert_eq!(
            editor.stamp(0, form, placement).as_deref(),
            Some(&b"Stamp0"[..])
        );
        let stamped = authored(
            "a stamp over paints on top and one under paints beneath",
            incremental(&editor),
        );
        assert_eq!(
            at(&stamped, 0, 30.0, 30.0),
            inside,
            "{placement:?}, on the square"
        );
        assert_eq!(at(&stamped, 0, 5.0, 30.0), RED, "{placement:?}, beside it");
        assert_eq!(
            at(&stamped, 0, 30.0, 15.0),
            BLUE,
            "{placement:?}, below the stripe"
        );
        assert_eq!(
            at(&stamped, 0, 5.0, 5.0),
            WHITE,
            "{placement:?}, the corner"
        );
    }
}

/// The page's own content streams are the same objects with the same bytes:
/// the update does not redefine them, the page still names them, and the
/// file the update was appended to is its prefix.
#[test]
fn the_original_content_streams_are_unchanged_in_the_saved_file() {
    let original = blue_square();
    let document = authored("a blue square", original.clone());
    let before = contents(&document, 0);
    assert_eq!(before.len(), 1);
    let mut editor = document.editor();
    let form = stripe(&mut editor);
    assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
    let saved = incremental(&editor);

    assert!(saved.starts_with(&original), "an incremental save appends");
    let update = String::from_utf8_lossy(&saved[original.len()..]).into_owned();
    let redefined = format!("\n{} {} obj", before[0].num, before[0].gen);
    assert!(
        !update.contains(&redefined),
        "the update does not redefine the content stream: {update}"
    );

    let stamped = authored(
        "the original content streams are unchanged in the saved file",
        saved,
    );
    let after = contents(&stamped, 0);
    assert_eq!(
        after.len(),
        2,
        "a balanced page is not bracketed: its stream, then the stamp"
    );
    assert_eq!(after[0], before[0], "the page still names its own stream");
    assert_eq!(
        stamped.cos().stream_decoded(after[0]).expect("it decodes"),
        document
            .cos()
            .stream_decoded(before[0])
            .expect("it decodes"),
    );
}

/// Two pages sharing one indirect `/Resources` dictionary, which already
/// names a `Stamp0`: stamping one page copies the dictionary onto that page
/// and leaves the other — and the shared object — alone, and the new name
/// does not take the old one's place.
#[test]
fn two_pages_sharing_one_resources_dictionary_are_stamped_independently() {
    let written = shared_resources();
    // A rewrite first, so the file the stamps are appended to has a clean
    // cross-reference table of its own and the validator below judges the
    // stamps rather than the fixture's hand-made framing.
    let normalised = Document::open(written)
        .expect("the fixture opens")
        .editor()
        .save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
    let document = authored(
        "two pages sharing one resources dictionary are stamped independently",
        normalised,
    );
    let shared = page_resources(&document, 0);
    assert!(matches!(shared, Some(Object::Ref(_))), "the fixture shares");
    assert_eq!(shared, page_resources(&document, 1));

    let mut editor = document.editor();
    let red = stripe(&mut editor);
    assert_eq!(
        editor.stamp(0, red, StampPlacement::Over).as_deref(),
        Some(&b"Stamp1"[..]),
        "Stamp0 is taken"
    );
    let once = authored(
        "two pages sharing one resources dictionary are stamped independently",
        incremental(&editor),
    );
    assert_eq!(at(&once, 0, 5.0, 30.0), RED, "page 0 is stamped");
    assert_eq!(at(&once, 1, 5.0, 30.0), WHITE, "page 1 is not");
    assert_eq!(
        at(&once, 1, 2.0, 2.0),
        GREEN,
        "and still draws its own Stamp0"
    );
    assert_eq!(page_resources(&once, 1), shared, "page 1 still shares");
    assert!(
        !matches!(page_resources(&once, 0), Some(Object::Ref(_))),
        "page 0 has its own copy"
    );

    let yellow = editor
        .add_form(
            &FormXObject {
                bbox: [0.0, 0.0, PAGE, PAGE],
                matrix: None,
                group: None,
                content: b"1 1 0 rg 25 0 10 60 re f",
            },
            tinker_pdf::Dict::new(),
        )
        .expect("a form");
    assert_eq!(
        editor.stamp(1, yellow, StampPlacement::Over).as_deref(),
        Some(&b"Stamp1"[..]),
        "page 1's own copy is independent of page 0's"
    );
    let twice = authored(
        "two pages sharing one resources dictionary are stamped independently",
        incremental(&editor),
    );
    assert_eq!(at(&twice, 0, 5.0, 30.0), RED);
    assert_eq!(at(&twice, 0, 30.0, 50.0), BLUE, "no yellow bar on page 0");
    assert_eq!(at(&twice, 1, 30.0, 50.0), YELLOW, "page 1's bar");
    assert_eq!(at(&twice, 1, 5.0, 30.0), WHITE, "no red stripe on page 1");
    assert_eq!(
        at(&twice, 1, 2.0, 2.0),
        GREEN,
        "page 1's Stamp0 still draws"
    );
    assert_eq!(at(&twice, 0, 2.0, 2.0), GREEN, "and page 0's");
}

/// Two pages, one `/Resources 5 0 R` between them, which already names a
/// `Stamp0` — a green 5-point square in the corner both pages draw.
fn shared_resources() -> Vec<u8> {
    let content = "q 0 0 1 rg 10 10 40 40 re f Q /Stamp0 Do";
    let corner = "0 1 0 rg 0 0 5 5 re f";
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 60] /Resources 5 0 R /Contents 6 0 R >>\nendobj\n\
4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 60] /Resources 5 0 R /Contents 7 0 R >>\nendobj\n\
5 0 obj\n<< /XObject << /Stamp0 8 0 R >> >>\nendobj\n\
6 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
7 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
8 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 60 60] /Length {} >>\nstream\n{corner}\nendstream\nendobj\n\
trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        content.len(),
        corner.len(),
    )
    .into_bytes()
}

/// The `/Resources` entry of page `index`'s own dictionary, as written.
fn page_resources(document: &Document, index: u32) -> Option<Object> {
    let cos = document.cos();
    let pages = tinker_pdf_cos::pages::collect(cos);
    let object = cos.get(pages[index as usize].reference).ok()?;
    object.as_dict()?.get(tinker_pdf::Name::RESOURCES).cloned()
}

/// A page whose content ends with its state changed — a `cm` outside any
/// `q` — has its streams bracketed, so the stamp is drawn at the page's
/// scale and not the content's.
#[test]
fn a_page_that_leaves_its_state_changed_is_bracketed() {
    let mut builder = DocumentBuilder::new();
    // Twice the size, and the colour left set: an over-stamp run straight
    // after this would draw its stripe from y = 50 to y = 70.
    builder.add_page(PAGE, PAGE, |page| {
        page.raw(b"2 0 0 2 0 0 cm 0 0 1 rg 5 5 10 10 re f")
    });
    let document = authored(
        "a page that leaves its state changed is bracketed",
        builder.finish(),
    );
    let before = contents(&document, 0);
    let mut editor = document.editor();
    let form = stripe(&mut editor);
    assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
    let stamped = authored(
        "a page that leaves its state changed is bracketed",
        incremental(&editor),
    );

    let after = contents(&stamped, 0);
    assert_eq!(after.len(), 3, "q, the page's stream, then Q and the stamp");
    assert_eq!(after[1], before[0], "the page's own stream in the middle");
    assert_eq!(
        stamped.cos().stream_decoded(after[0]).expect("q"),
        b"q\n".to_vec()
    );
    assert_eq!(
        at(&stamped, 0, 45.0, 30.0),
        RED,
        "the stripe at the page's scale"
    );
    assert_eq!(
        at(&stamped, 0, 45.0, 55.0),
        WHITE,
        "and not at the content's"
    );
    assert_eq!(at(&stamped, 0, 20.0, 20.0), BLUE, "the page's own square");
}

/// The last stream of page `index`'s `/Contents`, decoded: the stamp's.
fn last_stream(document: &Document, index: u32) -> String {
    let parts = contents(document, index);
    let last = *parts.last().expect("a content stream");
    String::from_utf8_lossy(&document.cos().stream_decoded(last).expect("it decodes")).into_owned()
}

/// A state change before a `q` the page never closes: the stamp's stream
/// closes the page's `q` **and** the bracket's, so the `cm` is undone too.
/// One `Q` would restore only what the page's own `q` saved, which already
/// had the scale in it.
#[test]
fn a_change_before_an_unclosed_q_is_undone_as_well() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(PAGE, PAGE, |page| {
        page.raw(b"2 0 0 2 0 0 cm q 0 0 1 rg 5 5 10 10 re f")
    });
    let document = authored(
        "a change before an unclosed q is undone as well",
        builder.finish(),
    );
    let before = contents(&document, 0);
    let mut editor = document.editor();
    let form = stripe(&mut editor);
    assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
    let stamped = authored(
        "a change before an unclosed q is undone as well",
        incremental(&editor),
    );

    let after = contents(&stamped, 0);
    assert_eq!(
        after.len(),
        3,
        "q, the page's stream, then Q Q and the stamp"
    );
    assert_eq!(after[1], before[0]);
    assert_eq!(last_stream(&stamped, 0), "\nQ\nQ\n/Stamp0 Do\n");
    assert_eq!(
        at(&stamped, 0, 45.0, 30.0),
        RED,
        "the stripe at the page's scale"
    );
    assert_eq!(
        at(&stamped, 0, 45.0, 55.0),
        WHITE,
        "and not at the content's"
    );
    assert_eq!(at(&stamped, 0, 20.0, 20.0), BLUE, "the page's own square");
}

/// A marked-content sequence the page opens and never closes — here a hidden
/// layer's — is closed before the stamp, which would otherwise be drawn
/// inside it and hide with the layer.
#[test]
fn a_layer_the_page_leaves_open_does_not_hide_the_stamp() {
    let mut builder = DocumentBuilder::new();
    builder.add_layer("Hidden", false).expect("a layer");
    builder.add_page(PAGE, PAGE, |page| {
        // The builder's own `optional` always closes its sequence; this is
        // the page a producer that forgot the `EMC` writes. `OC0` is the
        // first layer's `/Properties` key.
        page.raw(b"/OC /OC0 BDC 0 0 1 rg 5 5 10 10 re f");
    });
    let document = authored(
        "a layer the page leaves open does not hide the stamp",
        builder.finish(),
    );
    assert_eq!(at(&document, 0, 10.0, 10.0), WHITE, "the square is hidden");
    let mut editor = document.editor();
    let form = stripe(&mut editor);
    assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
    let stamped = authored(
        "a layer the page leaves open does not hide the stamp",
        incremental(&editor),
    );

    assert_eq!(last_stream(&stamped, 0), "\nEMC\nQ\n/Stamp0 Do\n");
    assert_eq!(at(&stamped, 0, 45.0, 30.0), RED, "the stamp is not hidden");
    assert_eq!(
        at(&stamped, 0, 10.0, 10.0),
        WHITE,
        "and the page's square still is"
    );
}

/// A source page drawing a 10-point red square as the glyph of a Type 3
/// font, positioned with `T*` — so where it lands depends on the text
/// leading the stamp inherits.
fn leading_sensitive_source() -> Vec<u8> {
    let content = "BT /F1 10 Tf 25 40 Td T* (A) Tj ET";
    let glyph = "1000 0 d0 1 0 0 rg 0 0 1000 1000 re f";
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 60] \
/Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
/FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /sq 6 0 R >> \
/Encoding << /Type /Encoding /Differences [65 /sq] >> \
/FirstChar 65 /LastChar 65 /Widths [1000] /Resources << >> >>\nendobj\n\
6 0 obj\n<< /Length {} >>\nstream\n{glyph}\nendstream\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        glyph.len()
    )
    .into_bytes()
}

/// Table 108: `TD` is `-ty TL tx ty Td`, so a page whose text object used it
/// leaves a leading behind it that `ET` does not reset. A stamp using `T*`
/// over it lands 20 points low unless the page is bracketed; over the same
/// page with `Td`, which sets nothing, no bracket is needed and none is added.
#[test]
fn a_td_on_the_page_is_bracketed_and_a_td_that_sets_nothing_is_not() {
    let source = Document::open(leading_sensitive_source()).expect("the source opens");
    for (page_content, parts) in [(&b"BT 0 -20 TD ET"[..], 3), (&b"BT 0 -20 Td ET"[..], 2)] {
        let mut builder = DocumentBuilder::new();
        builder.add_page(PAGE, PAGE, |page| page.raw(page_content));
        let document = authored(
            "a td on the page is bracketed and a td that sets nothing is not",
            builder.finish(),
        );
        let mut editor = document.editor();
        let form = editor
            .import_page_as_form(source.cos(), 0, None)
            .expect("the source page");
        assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
        let stamped = authored(
            "a td on the page is bracketed and a td that sets nothing is not, stamped",
            incremental(&editor),
        );
        let what = String::from_utf8_lossy(page_content).into_owned();
        assert_eq!(contents(&stamped, 0).len(), parts, "{what}");
        assert_eq!(
            at(&stamped, 0, 30.0, 45.0),
            RED,
            "{what}: the square where the stamp put it"
        );
        assert_eq!(
            at(&stamped, 0, 30.0, 25.0),
            WHITE,
            "{what}: not a leading below"
        );
    }
}

/// Resources inherited from the page tree are copied onto the page, with
/// what they already held, and the tree node is not part of the update.
#[test]
fn inherited_resources_are_copied_onto_the_page() {
    let corner = "0 1 0 rg 0 0 5 5 re f";
    let content = "/G Do";
    let written = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] /Resources << /XObject << /G 5 0 R >> >> >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 60] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 60 60] /Length {} >>\nstream\n{corner}\nendstream\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        corner.len()
    );
    let normalised = Document::open(written.into_bytes())
        .expect("the fixture opens")
        .editor()
        .save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
    let document = authored(
        "inherited resources are copied onto the page",
        normalised.clone(),
    );
    assert!(page_resources(&document, 0).is_none(), "the page inherits");
    let mut editor = document.editor();
    let form = stripe(&mut editor);
    assert!(editor.stamp(0, form, StampPlacement::Under).is_some());
    let saved = incremental(&editor);
    let stamped = authored(
        "inherited resources are copied onto the page",
        saved.clone(),
    );
    assert_eq!(
        at(&stamped, 0, 2.0, 2.0),
        GREEN,
        "the inherited form still draws"
    );
    assert_eq!(at(&stamped, 0, 30.0, 30.0), RED, "and so does the stamp");
    assert!(
        matches!(page_resources(&stamped, 0), Some(Object::Dict(_))),
        "the page carries its own copy now"
    );
    let update = String::from_utf8_lossy(&saved[normalised.len()..]).into_owned();
    let tree = stamped.cos().trailer().get_ref(tinker_pdf::Name::ROOT);
    let tree_num = tree
        .and_then(|root| stamped.cos().get(root).ok())
        .and_then(|catalog| catalog.as_dict()?.get_ref(tinker_pdf::Name::PAGES))
        .expect("a page tree")
        .num;
    assert!(
        !update.contains(&format!("\n{tree_num} 0 obj")),
        "the page tree node is not rewritten: {update}"
    );
}

/// A page of another document, stamped as a form: its drawing and the
/// resources it draws with come across.
#[test]
fn a_page_of_another_document_stamps_as_a_form() {
    let mut letterhead = DocumentBuilder::new();
    assert!(letterhead.add_image(
        b"Logo",
        &ImageData::Rgb8 {
            width: 1,
            height: 1,
            data: &[0, 255, 0],
        },
    ));
    letterhead.add_page(PAGE, PAGE, |page| {
        page.image(b"Logo", 45.0, 45.0, 10.0, 10.0)
    });
    let source = authored(
        "a page of another document stamps as a form",
        letterhead.finish(),
    );

    let document = authored("a blue square", blue_square());
    let mut editor = document.editor();
    let form = editor
        .import_page_as_form(source.cos(), 0, None)
        .expect("the source page");
    assert!(editor.import_page_as_form(source.cos(), 1, None).is_none());
    assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
    let stamped = authored(
        "a page of another document stamps as a form",
        incremental(&editor),
    );
    assert_eq!(at(&stamped, 0, 50.0, 50.0), GREEN, "the letterhead's logo");
    assert_eq!(at(&stamped, 0, 30.0, 30.0), BLUE, "the page's own square");
}

/// 11.4.7: a page that is imposed on another is the transparency group its `/Group`
/// says it is, whose elements blend with the page under it unless that is isolated, and
/// with one another unless it is a knockout group. One that says nothing is no group.
#[test]
fn a_page_stamped_as_a_form_is_the_group_it_was() {
    const BLACK: (u8, u8, u8) = (0, 0, 0);
    let over_yellow = |group: &str| {
        // Blue from 10 to 40 and then green from 20 to 50, each multiplied.
        let content = "/M gs 0 0 1 rg 10 10 30 30 re f 0 1 0 rg 20 20 30 30 re f";
        let source = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 60] {group} \
/Resources << /ExtGState << /M << /BM /Multiply >> >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n",
            content.len()
        );
        let source = Document::open(source.into_bytes()).expect("the source opens");
        let mut builder = DocumentBuilder::new();
        builder.add_page(PAGE, PAGE, |page| page.raw(b"1 1 0 rg 0 0 60 60 re f"));
        let document = authored("a yellow page", builder.finish());
        let mut editor = document.editor();
        let form = editor
            .import_page_as_form(source.cos(), 0, None)
            .expect("the source page");
        assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
        let stamped = authored(
            "a page stamped as a form is the group it was",
            incremental(&editor),
        );
        // On the blue alone, on both, on the green alone, and beside them.
        [15.0, 30.0, 45.0, 55.0].map(|side| at(&stamped, 0, side, side))
    };
    for (group, seen) in [
        ("", [BLACK, BLACK, GREEN, YELLOW]),
        (
            "/Group << /S /Transparency >>",
            [BLACK, BLACK, GREEN, YELLOW],
        ),
        (
            "/Group << /S /Transparency /K true >>",
            [BLACK, GREEN, GREEN, YELLOW],
        ),
        (
            "/Group << /S /Transparency /I true >>",
            [BLUE, BLACK, GREEN, YELLOW],
        ),
        (
            "/Group << /S /Transparency /I true /K true >>",
            [BLUE, GREEN, GREEN, YELLOW],
        ),
        ("/Group (none)", [BLACK, BLACK, GREEN, YELLOW]),
    ] {
        assert_eq!(over_yellow(group), seen, "{group}");
    }
}

/// What cannot be stamped is refused before anything changes.
#[test]
fn what_is_not_a_form_or_a_page_is_refused_and_changes_nothing() {
    let document = authored("a blue square", blue_square());
    let content = contents(&document, 0)[0];
    let mut editor = document.editor();
    assert!(
        editor.stamp(0, content, StampPlacement::Over).is_none(),
        "a content stream is not a form"
    );
    assert!(!editor.is_dirty());
    let form = stripe(&mut editor);
    let checkpoint = editor.checkpoint();
    assert!(
        editor.stamp(1, form, StampPlacement::Over).is_none(),
        "no page 1"
    );
    assert!(
        editor
            .add_form(
                &FormXObject {
                    bbox: [0.0, 0.0, 0.0, 10.0],
                    matrix: None,
                    group: None,
                    content: b"",
                },
                tinker_pdf::Dict::new(),
            )
            .is_none(),
        "a form with no area"
    );
    assert_eq!(
        format!("{:?}", editor.checkpoint()),
        format!("{checkpoint:?}")
    );
}

/// `add_resource` on its own: any category, a fresh name past the ones the
/// page has, and the object stored under it.
#[test]
fn add_resource_picks_a_name_the_page_does_not_use() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_ext_gstate(
        b"GS0",
        &tinker_pdf::ExtGState {
            fill_alpha: Some(0.5),
            ..tinker_pdf::ExtGState::default()
        },
    ));
    builder.add_page(PAGE, PAGE, |page| assert!(page.set_ext_gstate(b"GS0")));
    let document = authored(
        "add resource picks a name the page does not use",
        builder.finish(),
    );
    let mut editor = document.editor();
    let mut state = tinker_pdf::Dict::new();
    state.insert(editor.intern(b"ca"), Object::Real(0.25));
    assert_eq!(
        editor
            .add_resource(0, b"ExtGState", b"GS", Object::Dict(state))
            .as_deref(),
        Some(&b"GS1"[..])
    );
    assert!(editor.add_resource(0, b"", b"GS", Object::Null).is_none());
    assert!(editor
        .add_resource(3, b"ExtGState", b"GS", Object::Null)
        .is_none());
    let saved = authored(
        "add resource picks a name the page does not use",
        incremental(&editor),
    );
    let cos = saved.cos();
    let pages = tinker_pdf_cos::pages::collect(cos);
    let table = cos.resolve_key(
        pages[0].resources.as_ref().expect("resources"),
        cos.intern(b"ExtGState"),
    );
    let table = table.as_dict().expect("an /ExtGState table");
    assert!(
        table.get(cos.intern(b"GS0")).is_some(),
        "the old entry stays"
    );
    assert!(
        table.get(cos.intern(b"GS1")).is_some(),
        "the new one is added"
    );
}

/// 14.6: a stamp drawn in a marked-content sequence of its own, outside
/// whatever the page left open, its property list written out where it
/// stands.
#[test]
fn a_stamp_is_drawn_in_a_sequence_of_its_own() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(PAGE, PAGE, |page| {
        page.raw(b"/P BMC 0 0 1 rg 10 10 40 40 re f")
    });
    let document = authored("a page that leaves a sequence open", builder.finish());
    let mut editor = document.editor();
    let form = stripe(&mut editor);
    let mut kind = Dict::new();
    let pagination = Object::Name(editor.intern(b"Pagination"));
    kind.insert(tinker_pdf::Name::TYPE, pagination);
    let artifact = Some((&b"Artifact"[..], &kind));
    let name = editor.stamp_marked(0, form, StampPlacement::Over, artifact);
    assert_eq!(name.as_deref(), Some(&b"Stamp0"[..]));
    let nothing = Dict::new();
    let name = editor.stamp_marked(0, form, StampPlacement::Over, Some((b"Span", &nothing)));
    assert_eq!(name.as_deref(), Some(&b"Stamp1"[..]));

    // 7.8.2: a content stream says no reference, so one is refused before
    // anything changes.
    let checkpoint = format!("{:?}", editor.checkpoint());
    let mut refers = Dict::new();
    refers.insert(
        editor.intern(b"MCR"),
        Object::Array(vec![Object::Ref(form)]),
    );
    let refused = Some((&b"Artifact"[..], &refers));
    assert!(editor
        .stamp_marked(0, form, StampPlacement::Over, refused)
        .is_none());
    assert_eq!(format!("{:?}", editor.checkpoint()), checkpoint);

    let stamped = authored("two stamps in sequences", incremental(&editor));
    assert_eq!(last_stream(&stamped, 0), "\n/Span BMC\n/Stamp1 Do\nEMC\n");
    let parts = contents(&stamped, 0);
    let first = stamped.cos().stream_decoded(parts[parts.len() - 2]);
    assert_eq!(
        String::from_utf8_lossy(&first.expect("it decodes")),
        "\nEMC\nQ\n/Artifact <</Type /Pagination>> BDC\n/Stamp0 Do\nEMC\n"
    );
    assert_eq!(at(&stamped, 0, 5.0, 30.0), RED);
}

/// A stamp is found in the saved file by the form the page draws, has another
/// form drawn where it was, and is taken off again, which leaves the page as
/// it was and nothing of the stamp in the file.
#[test]
fn a_stamp_is_changed_and_taken_off_again() {
    let document = authored("a blue square", blue_square());
    let rewrite = |editor: &DocumentEditor| editor.save(&WriteOptions::default());
    let bar = |editor: &mut DocumentEditor, content: &'static [u8]| {
        let form = FormXObject {
            bbox: [0.0, 0.0, PAGE, PAGE],
            matrix: None,
            group: None,
            content,
        };
        editor.add_form(&form, Dict::new()).expect("a form")
    };
    let mut editor = document.editor();
    let red = stripe(&mut editor);
    let green = bar(&mut editor, b"0 1 0 rg 25 0 10 60 re f");
    for (form, placement) in [(red, StampPlacement::Over), (green, StampPlacement::Under)] {
        assert!(editor.stamp(0, form, placement).is_some());
    }
    let stamped = authored("a page with two stamps", rewrite(&editor));
    assert_eq!(at(&stamped, 0, 30.0, 30.0), RED, "over the square");
    assert_eq!(at(&stamped, 0, 30.0, 5.0), GREEN, "under it");

    let mut editor = stamped.editor();
    let forms = editor.page_forms(0);
    let names: Vec<&[u8]> = forms.iter().map(|(name, _)| name.as_slice()).collect();
    assert_eq!(names, [b"Stamp0", b"Stamp1"]);
    let yellow = bar(&mut editor, b"1 1 0 rg 0 25 60 10 re f");
    let gone = editor.restamp(0, names[0], yellow, None).expect("drawn");
    assert_eq!(
        editor.delete_unreached(&gone),
        2,
        "the form and its drawing"
    );
    let changed = rewritten(
        "another stamp",
        stamped.cos().bytes().to_vec(),
        rewrite(&editor),
    );
    assert_eq!(at(&changed, 0, 30.0, 30.0), YELLOW, "where the red one was");
    assert_eq!(at(&changed, 0, 30.0, 5.0), GREEN, "and the other as it was");

    let mut editor = changed.editor();
    let mut gone = Vec::new();
    for name in names {
        gone.extend(editor.unstamp(0, name).expect("a stamp"));
    }
    assert!(editor.page_forms(0).is_empty());
    assert_eq!(editor.delete_unreached(&gone), 4);
    let restored = rewritten("no stamp", changed.cos().bytes().to_vec(), rewrite(&editor));
    let drawn = |document: &Document| {
        let page = document.page(0).expect("the page");
        page.render(&tinker_pdf::RenderOptions::default())
    };
    same_picture(
        drawn(&restored),
        drawn(&document),
        "a page with its stamps gone",
    );
    assert_eq!(contents(&restored, 0).len(), 1);
    let size = |document: &Document| document.cos().xref().iter().count();
    assert_eq!(size(&restored), size(&document), "nothing of them is left");
}

/// The content of the form XObject at `form`, and the names in its dictionary
/// and its resources', all of them.
fn said_by(document: &Document, form: ObjRef) -> (String, String) {
    fn names(document: &Document, value: &Object, seen: &mut Vec<u32>, out: &mut String) {
        let cos = document.cos();
        if let Some(r) = value.as_objref() {
            if seen.contains(&r.num) {
                return;
            }
            seen.push(r.num);
        }
        let value = cos.resolve(value);
        if let Some(name) = value.as_name().and_then(|name| cos.name_bytes(name)) {
            out.push_str(&String::from_utf8_lossy(&name));
            out.push(' ');
        }
        for item in value.as_array().unwrap_or_default() {
            names(document, item, seen, out);
        }
        for (key, item) in value.as_dict().iter().flat_map(|dict| dict.iter()) {
            names(document, &Object::Name(*key), seen, out);
            names(document, item, seen, out);
        }
    }
    let content = document.cos().stream_decoded(form).expect("it decodes");
    let mut out = String::new();
    names(document, &Object::Ref(form), &mut Vec::new(), &mut out);
    (String::from_utf8_lossy(&content).into_owned(), out)
}

/// What names an element of the structure a page is in, or says what is an
/// artifact of it, means nothing where the page is a form.
#[test]
fn a_page_made_a_form_leaves_its_structure_behind() {
    let mut builder = DocumentBuilder::new();
    let square = FormXObject {
        bbox: [0.0, 0.0, 10.0, 10.0],
        matrix: None,
        group: None,
        content: b"/P <</MCID 7>> BDC 0 1 0 rg 0 0 10 10 re f EMC",
    };
    assert!(builder.add_form(b"Square", &square));
    builder.add_page(PAGE, PAGE, |page| {
        page.tagged(b"P", |page| page.raw(b"1 0 0 rg 10 10 20 20 re f"));
        page.raw(b"/Artifact BMC /Square Do EMC\n");
    });
    let source = Document::open(builder.finish()).expect("it opens");
    let own = contents(&source, 0)[0];
    let own = source.cos().stream_decoded(own).expect("it decodes");
    assert!(String::from_utf8_lossy(&own).contains("MCID"));

    let document = authored("a blue square", blue_square());
    let mut editor = document.editor();
    let form = editor
        .import_page_as_form(source.cos(), 0, None)
        .expect("the source page");
    assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
    let stamped = authored("a tagged page stamped", incremental(&editor));
    let (content, names) = said_by(&stamped, form);
    assert!(!content.contains("MCID"), "{content}");
    assert!(!content.contains("Artifact"), "{content}");
    assert!(!names.contains("StructParent"), "{names}");
    let square = tinker_pdf::Name::RESOURCES;
    let cos = stamped.cos();
    let dict = cos.get(form).expect("the form");
    let dict = dict.as_dict().expect("a form");
    let forms = cos.resolve_key(dict, square);
    let forms = cos.resolve_key(forms.as_dict().expect("resources"), cos.intern(b"XObject"));
    let forms = forms.as_dict().expect("forms");
    let square = forms.get_ref(cos.intern(b"Square")).expect("the square");
    let (content, _) = said_by(&stamped, square);
    assert!(!content.contains("MCID"), "{content}");
    assert_eq!(at(&stamped, 0, 25.0, 25.0), RED);
    assert_eq!(at(&stamped, 0, 5.0, 5.0), GREEN);
    assert_eq!(at(&stamped, 0, 40.0, 40.0), BLUE);
}

/// `pages` pages of two layers, the second hidden: green on the left, red on
/// the right.
fn layered(pages: usize) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    let shown = builder.add_layer("Left", true).expect("a layer");
    let hidden = builder.add_layer("Right", false).expect("a layer");
    for _ in 0..pages {
        builder.add_page(PAGE, PAGE, |page| {
            page.optional(shown, |page| page.raw(b"0 1 0 rg 0 0 20 60 re f"));
            page.optional(hidden, |page| page.raw(b"1 0 0 rg 40 0 20 60 re f"));
        });
    }
    builder.finish()
}

/// What a panel lists of a document's layers, and whether each is shown.
fn listed(document: &Document) -> Vec<(String, bool)> {
    let layers = document.layers();
    layers
        .iter()
        .map(|layer| (layer.name.clone(), layer.visible))
        .collect()
}

/// 8.11.4.2: a group no `/OCProperties` lists is shown whatever it was meant
/// to be, so the layers a page is drawn in are listed where it is brought,
/// beside those already there.
#[test]
fn a_layer_comes_with_a_page_made_a_form() {
    let source = authored("two layers", layered(1));
    for own in [None, Some("Own")] {
        let mut builder = DocumentBuilder::new();
        let layer = own.map(|name| builder.add_layer(name, false).expect("a layer"));
        builder.add_page(PAGE, PAGE, |page| {
            let bar = b"0 0 1 rg 20 0 20 60 re f";
            match layer {
                Some(layer) => assert!(page.optional(layer, |page| page.raw(bar))),
                None => page.raw(bar),
            }
        });
        let document = authored("a page to stamp", builder.finish());
        let mut editor = document.editor();
        let form = editor
            .import_page_as_form(source.cos(), 0, None)
            .expect("the source page");
        assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
        let stamped = authored("two layers stamped", incremental(&editor));
        assert_eq!(at(&stamped, 0, 10.0, 30.0), GREEN);
        assert_eq!(at(&stamped, 0, 50.0, 30.0), WHITE, "the hidden layer");
        let middle = if own.is_some() { WHITE } else { BLUE };
        assert_eq!(at(&stamped, 0, 30.0, 30.0), middle);
        let mut expected: Vec<(String, bool)> =
            own.iter().map(|name| ((*name).to_owned(), false)).collect();
        expected.push(("Left".to_owned(), true));
        expected.push(("Right".to_owned(), false));
        assert_eq!(listed(&stamped), expected);
    }

    // A page of the document's own draws in the layers it has already.
    let mut editor = source.editor();
    let form = editor
        .import_page_as_form(source.cos(), 0, None)
        .expect("its own page");
    assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
    let stamped = authored("a page over itself", incremental(&editor));
    assert_eq!(listed(&stamped), listed(&source));
}

/// So are the layers of a page brought as a page, once for all those brought
/// together, and those of whatever else is copied.
#[test]
fn a_layer_comes_with_the_pages_drawn_in_it() {
    type Bring = fn(&mut DocumentEditor, &Document);
    let apart: Bring = |editor, source| {
        for page in 0..2 {
            assert!(editor.import_page(source.cos(), page, page).is_some());
        }
    };
    let together: Bring = |editor, source| {
        assert!(editor.import_pages(source.cos(), &[0, 1], 0).is_some());
    };
    let through_a_map: Bring = |editor, source| {
        let mut map = source.graft_map();
        for page in 0..2 {
            assert!(editor.graft_page(&mut map, page, page).is_some());
        }
    };
    let source = authored("two pages of two layers", layered(2));
    for (what, bring, times) in [
        ("pages brought apart", apart, 2),
        ("pages brought together", together, 1),
        ("pages brought through a map", through_a_map, 1),
    ] {
        let document = authored("a blue square", blue_square());
        let mut editor = document.editor();
        bring(&mut editor, &source);
        let brought = authored(what, incremental(&editor));
        for page in 0..2 {
            assert_eq!(at(&brought, page, 10.0, 30.0), GREEN, "{what}");
            let hidden = at(&brought, page, 50.0, 30.0);
            assert_eq!(hidden, WHITE, "{what}: the hidden layer");
        }
        assert_eq!(at(&brought, 2, 30.0, 30.0), BLUE, "{what}");
        let layers = vec![listed(&source); times].concat();
        assert_eq!(listed(&brought), layers, "{what}");
    }

    let document = authored("a blue square", blue_square());
    let mut editor = document.editor();
    let hidden = Object::Ref(source.layers()[1].reference);
    let copy = editor.graft(&mut source.graft_map(), &hidden);
    let copy = copy.as_objref().expect("a layer");
    let told = authored("a layer alone", incremental(&editor));
    assert_eq!(listed(&told), [("Right".to_owned(), false)]);
    assert_eq!(told.layers()[0].reference, copy);
}

/// A copy of one of the document's own pages is drawn in the layers there are, and so
/// is an annotation on it.
#[test]
fn a_page_copied_is_drawn_in_the_layers_there_are() {
    let source = authored("two layers", layered(1));
    let hidden = source.layers()[1].reference;
    let mut editor = source.editor();
    let rect = tinker_pdf::Rect {
        x0: 24.0,
        y0: 24.0,
        x1: 36.0,
        y1: 36.0,
    };
    let red = tinker_pdf_cos::annot::Color {
        r: 1.0,
        g: 0.0,
        b: 0.0,
    };
    let mut note = tinker_pdf_cos::annot::square(source.cos(), rect, red, 8.0);
    note.insert(editor.intern(b"OC"), Object::Ref(hidden));
    assert!(editor.add_annotation(0, note).is_some());
    let source = authored("a note in a hidden layer", incremental(&editor));

    let mut editor = source.editor();
    assert!(editor.import_page(source.cos(), 0, 1).is_some());
    for (visible, colour) in [(false, WHITE), (true, RED)] {
        assert!(editor.set_layer_visible(hidden, visible));
        let copied = authored("a page and its copy", incremental(&editor));
        assert_eq!(copied.layers().len(), 2);
        for page in 0..2 {
            assert_eq!(at(&copied, page, 10.0, 30.0), GREEN);
            assert_eq!(at(&copied, page, 26.0, 30.0), colour, "the note");
            assert_eq!(at(&copied, page, 50.0, 30.0), colour, "the bar");
        }
    }
}

/// Pages brought in together bring what they share once, and two that come
/// out alike are one form.
#[test]
fn pages_brought_in_together_share_what_they_draw_with() {
    let mut builder = DocumentBuilder::new();
    let pixel = ImageData::Rgb8 {
        width: 1,
        height: 1,
        data: &[0, 255, 0],
    };
    assert!(builder.add_image(b"Dot", &pixel));
    for x in [0.0, 0.0, 30.0] {
        builder.add_page(PAGE, PAGE, |page| page.image(b"Dot", x, 0.0, 30.0, 30.0));
    }
    let source = authored("three pages of one image", builder.finish());
    let document = authored("a blue square", blue_square());
    let mut editor = document.editor();
    let mut named = Dict::new();
    let name = Object::Name(editor.intern(b"Kept"));
    named.insert(editor.intern(b"TINK_Note"), name);
    let page = |page, matrix, entries: &Dict| PageForm {
        page,
        matrix,
        entries: entries.clone(),
    };
    let none = Dict::new();
    let half = Some([0.5, 0.0, 0.0, 0.5, 0.0, 0.0]);
    let wanted = [
        page(0, None, &none),
        page(1, None, &none),
        page(2, None, &none),
        page(1, half, &none),
        page(0, None, &named),
        page(1, half, &none),
    ];
    let forms = editor
        .import_pages_as_forms(source.cos(), &wanted)
        .expect("three pages");
    let first = |form: &ObjRef| forms.iter().position(|other| other == form);
    let first: Vec<_> = forms.iter().map(first).map(Option::unwrap).collect();
    assert_eq!(first, [0, 0, 2, 3, 4, 3]);
    let past = [page(0, None, &none), page(3, None, &none)];
    assert!(editor.import_pages_as_forms(source.cos(), &past).is_none());
    for form in [forms[0], forms[2]] {
        assert!(editor.stamp(0, form, StampPlacement::Over).is_some());
    }
    let stamped = authored("two pages of three", incremental(&editor));
    assert_eq!(at(&stamped, 0, 15.0, 15.0), GREEN);
    assert_eq!(at(&stamped, 0, 45.0, 15.0), GREEN);
    let cos = stamped.cos();
    let subtype = cos.intern(b"Subtype");
    let image = Object::Name(cos.intern(b"Image"));
    let images = (1..=cos.max_object_number())
        .filter_map(|number| cos.get(ObjRef::new(number, 0)).ok())
        .filter(|object| object.as_dict().and_then(|dict| dict.get(subtype)) == Some(&image));
    assert_eq!(images.count(), 1);
    let kept = cos.get(forms[4]).expect("the form");
    let kept = kept
        .as_dict()
        .and_then(|dict| dict.get(cos.intern(b"TINK_Note")));
    assert_eq!(kept, Some(&Object::Name(cos.intern(b"Kept"))));
}

/// Flattening a page changes nothing of how it looks: the appearance stays
/// where 12.5.5 puts it, upright on a turned page where `NoRotate` asks for
/// it (12.5.3), and in the layer its annotation was in.
#[test]
fn a_flattened_page_looks_as_it_did() {
    let picture = |document: &Document| {
        let page = document.page(0).expect("the page");
        page.render(&tinker_pdf::RenderOptions::default())
    };
    let quarter = Some([0.0, 2.0, -1.0, 0.0, 5.0, 5.0]);
    for turn in [0, 90, 180, 270] {
        for flags in [0, 4, 16, 2, 32] {
            for matrix in [None, quarter] {
                let what = format!("turned {turn}, /F {flags}, {matrix:?}");
                let bytes = placed_page(turn, flags, [20.0, 30.0, 80.0, 60.0], matrix);
                let document = Document::open(bytes.clone()).expect("it opens");
                let mut editor = document.editor();
                let drawn = if flags & 34 == 0 { 1 } else { 0 };
                assert_eq!(editor.flatten_annotations(0), Some(drawn), "{what}");
                let flat = rewritten(&what, bytes, editor.save(&WriteOptions::default()));
                same_picture(picture(&flat), picture(&document), &what);
            }
        }
    }
}

/// 8.11.3.3: an annotation is shown and hidden with the layer its `/OC` names,
/// and what flattening draws in its place is content of that layer.
#[test]
fn a_flattened_annotation_stays_in_its_layer() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_layer("Notes", false).is_some());
    builder.add_page(PAGE, PAGE, |_| {});
    let document = authored("a page and a layer", builder.finish());
    let layer = document.layers()[0].reference;
    let mut editor = document.editor();
    let rect = tinker_pdf::Rect {
        x0: 10.0,
        y0: 10.0,
        x1: 50.0,
        y1: 50.0,
    };
    let red = tinker_pdf_cos::annot::Color {
        r: 1.0,
        g: 0.0,
        b: 0.0,
    };
    let mut square = tinker_pdf_cos::annot::square(document.cos(), rect, red, 8.0);
    square.insert(editor.intern(b"OC"), Object::Ref(layer));
    assert!(editor.add_annotation(0, square).is_some());
    assert_eq!(editor.flatten_annotations(0), Some(1));
    for (visible, colour) in [(false, WHITE), (true, RED)] {
        assert!(editor.set_layer_visible(layer, visible));
        let flat = authored("a note flattened in its layer", incremental(&editor));
        assert_eq!(at(&flat, 0, 13.0, 30.0), colour, "shown: {visible}");
    }
}
