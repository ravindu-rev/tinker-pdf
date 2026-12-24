//! ED-36e: the words that were under a rectangle, sought in all there is of the file that a
//! redaction leaves.
//!
//! A case has one place of the document say them, beside the content that shows them. That
//! goes however the redaction is asked for, so each case is redacted twice: with
//! [`Residue::ALL`], which leaves what the place says and so shows that there is something to
//! find, and as it is done by default.
//!
//! The search knows nothing of what a redaction looks at. It has the file as it is, and every
//! object that is in it, with every string and every name of each, every stream as it is and
//! decoded, and the strings of what that is as content; the revisions that the file has; what
//! a viewer finds and extracts; and the pictures of its pages. The words are sought as a text
//! string can spell them (7.9.2.2): in PDFDocEncoding, in UTF-16 and in UTF-8.

use std::collections::BTreeSet;

use tinker_pdf::redact::{self, Redaction, RedactionOptions, RedactionWarning, Residue};
use tinker_pdf::redact::{Scrubbed, TextMode};
use tinker_pdf::{DestKind, Document, DocumentBuilder, DocumentSearchOptions, EmbeddedFile};
use tinker_pdf::{OutlineEntry, PageBuilder, TableAttributes, TableScope, Tag};
use tinker_pdf::{WriteMode, WriteOptions};
use tinker_pdf_content::{Token, Tokenizer};
use tinker_pdf_cos::form::on_state;
use tinker_pdf_cos::{decode_text_string, CosDocument, Dict, ObjRef, Object};
use tinker_pdf_cos::{Action, Destination, FieldValue, Resolver};

mod cbz_support;
mod redact_support;
mod render_support;
mod written_support;
use redact_support::{differing, form, rect, redacted, sheet, streams, FIRST};
use render_support::{curvy_font_objects, raw_pdf, raw_stream};
use written_support::{authored, rewritten};

/// The words, of which one has a letter that the encodings spell differently, and the text
/// that shows them, under [`AREA`].
const WORDS: [&str; 2] = ["Zoë", "Quill"];
const SHOWN: &str = "BT /F0 10 Tf 20 150 Td (Zo\\353 Quill) Tj ET";
const AREA: [f64; 4] = [10.0, 140.0, 190.0, 165.0];

/// The words as a string that says them, in each encoding.
const PDF_DOC: &str = "(Zo\\353 Quill)";
const UTF_16: &str = "<FEFF005A006F00EB0020005100750069006C006C>";
const UTF_8: &str = "<EFBBBF5A6FC3AB205175696C6C>";

/// Another line, which no rectangle is over, with a list that says something of it.
const BESIDE: &str = "/Span << /ActualText (Harbour) /Alt (a harbour at dawn) >> BDC \
                      BT /F0 10 Tf 20 50 Td (Harbour) Tj ET EMC";

/// One more, with no list.
const BAY: &str = "BT /F0 10 Tf 20 90 Td (Bay) Tj ET";

/// The first object of a [`page`] that is the case's own.
const OWN: u32 = FIRST + 3;

/// The font [`SHOWN`] is in, `/F0`, and what it consists of: every letter there is is as wide
/// as the next.
fn face() -> Vec<Vec<u8>> {
    let mut objects = curvy_font_objects();
    let widths = vec!["640"; 256 - 32].join(" ");
    objects[0] = format!(
        "<< /Type /Font /Subtype /TrueType /BaseFont /Curvy /Encoding /WinAnsiEncoding \
         /FirstChar 32 /LastChar 255 /Widths [{widths}] /FontDescriptor 6 0 R >>"
    )
    .into_bytes();
    objects
}

/// A document of one page that draws `content` and [`BESIDE`]. `resources` are the page's
/// beside the font, `entries` its entries beside those, and `objects` stand from [`OWN`] on.
fn page(content: &str, resources: &str, entries: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    let mut all = face();
    all.extend_from_slice(objects);
    let entries = format!("/Resources << /Font << /F0 5 0 R >> {resources} >> {entries}");
    sheet(&format!("{content}\n{BESIDE}"), &entries, &all)
}

/// `content` in a sequence that has the list `list`.
fn marked(list: &str, content: &str) -> String {
    format!("/Span {list} BDC\n{content}\nEMC")
}

/// `file`, a [`page`], with another after it whose content is `parts`, each a stream.
fn and_another(file: &[u8], parts: &[&str]) -> Vec<u8> {
    let mut objects = objects_of(file);
    let number = objects.len() + 1;
    let streams = (1..=parts.len()).map(|at| format!("{} 0 R", number + at));
    let streams: Vec<String> = streams.collect();
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents [{}] \
         /Resources << /Font << /F0 5 0 R >> >> >>",
        streams.join(" ")
    );
    let pages = format!("<< /Type /Pages /Count 2 /Kids [3 0 R {number} 0 R] >>");
    objects[1] = pages.into_bytes();
    objects.push(page.into_bytes());
    objects.extend(parts.iter().map(|part| raw_stream("", part.as_bytes())));
    raw_pdf(&objects)
}

/// One place that says the words.
struct Case {
    place: &'static str,
    file: Vec<u8>,
}

fn case(place: &'static str, file: Vec<u8>) -> Case {
    Case { place, file }
}

/// What the property lists of marked content say of what stands in it (14.6.2, 14.9).
fn marked_content() -> Vec<Case> {
    let says = format!("<< /ActualText {PDF_DOC} >>");
    let in_a_form = |content: &str| form(content, "/Resources << /Font << /F0 5 0 R >> >>");
    let drawn = |objects: &[Vec<u8>], content: &str| {
        page(
            content,
            &format!("/XObject << /X {OWN} 0 R >>"),
            "",
            objects,
        )
    };
    let named = |list: &str| {
        let resources = format!("/Properties << /P1 {OWN} 0 R >>");
        page(&marked("/P1", SHOWN), &resources, "", &[list.into()])
    };
    let grey = "/Type /XObject /Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 \
                /ColorSpace /DeviceGray";
    let picture = "q 100 0 0 20 20 142 cm /X Do Q";
    vec![
        case("the text it is", page(&marked(&says, SHOWN), "", "", &[])),
        case(
            "its description and what it is short for, in UTF-16",
            page(
                &marked(&format!("<< /Alt {UTF_16} /E {UTF_16} /MCID 0 >>"), SHOWN),
                "",
                "",
                &[],
            ),
        ),
        case(
            "its description in UTF-8",
            page(&marked(&format!("<< /Alt {UTF_8} >>"), SHOWN), "", "", &[]),
        ),
        case(
            "what its writer has it say",
            page(
                &marked(&format!("<< /Of << /Whom [1 {PDF_DOC}] >> >>"), SHOWN),
                "",
                "",
                &[],
            ),
        ),
        case("a list that is named", named(&format!("<< /Alt {UTF_16} >>"))),
        case(
            "a list around another",
            page(
                &marked(&says, &format!("/Span BMC {} EMC", marked("<< /MCID 0 >>", SHOWN))),
                "",
                "",
                &[],
            ),
        ),
        case(
            "a point beside it",
            page(&format!("/Note << /Of {PDF_DOC} >> DP {SHOWN}"), "", "", &[]),
        ),
        case(
            "a list in a form",
            drawn(&[in_a_form(&marked(&says, SHOWN))], "/X Do"),
        ),
        case(
            "a list around a form",
            drawn(&[in_a_form(SHOWN)], &marked(&says, "/X Do")),
        ),
        case(
            "a list around a form in a form",
            page(
                &marked(&says, "q /Y Do Q"),
                &format!("/XObject << /Y {} 0 R >>", OWN + 1),
                "",
                &[
                    in_a_form(SHOWN),
                    form("/X Do", &format!("/Resources << /XObject << /X {OWN} 0 R >> >>")),
                ],
            ),
        ),
        case(
            "a list around an image",
            drawn(&[raw_stream(grey, &[9; 4])], &marked(&says, picture)),
        ),
        case(
            "a list around an image that is written there",
            page(
                &marked(
                    &says,
                    "q 100 0 0 20 20 142 cm BI /W 2 /H 2 /BPC 8 /CS /G /F /AHx ID 09090909> EI Q",
                ),
                "",
                "",
                &[],
            ),
        ),
        case(
            "a list around a path",
            page(&marked(&says, "20 142 100 20 re f"), "", "", &[]),
        ),
        case(
            "a list around what a pattern paints",
            page(
                &marked(&says, "q /Pattern cs /P0 scn 0 135 200 40 re f Q"),
                &format!("/Pattern << /P0 {OWN} 0 R >>"),
                "",
                &[raw_stream(
                    "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 200 200] \
                     /XStep 200 /YStep 200 /Resources << /Font << /F0 5 0 R >> >>",
                    SHOWN.as_bytes(),
                )],
            ),
        ),
        case(
            "a list around what a mask lets be seen",
            page(
                &marked(&says, "q /G0 gs 0 100 200 90 re f Q"),
                &format!(
                    "/ExtGState << /G0 << /SMask << /Type /Mask /S /Luminosity /G {OWN} 0 R >> >> >>"
                ),
                "",
                &[form(
                    &format!("1 g {SHOWN}"),
                    "/Resources << /Font << /F0 5 0 R >> >> \
                     /Group << /S /Transparency /CS /DeviceGray >>",
                )],
            ),
        ),
        case(
            "a list in what an annotation shows",
            page(
                "",
                "",
                &format!(
                    "/Annots [<< /Type /Annot /Subtype /Stamp /Rect [0 0 200 200] \
                     /AP << /N {OWN} 0 R >> >>]"
                ),
                &[in_a_form(&marked(&says, SHOWN))],
            ),
        ),
        case(
            "a list in what draws a glyph",
            glyph(&marked(&says, SHOWN), "", &[]),
        ),
        case(
            "a named list in what draws a glyph",
            glyph(
                &marked("/P1", SHOWN),
                &format!("/Properties << /P1 {} 0 R >>", OWN + 2),
                &[format!("<< /Alt {UTF_16} >>").into_bytes()],
            ),
        ),
    ]
}

/// What the property lists say of what no rectangle is over, wherever that is drawn.
fn marked_beside() -> Vec<Case> {
    let says = format!("<< /ActualText {PDF_DOC} >>");
    let beside = |list: &str| format!("{SHOWN}\n{}", marked(list, BAY));
    let own = format!("/XObject << /X {OWN} 0 R >>");
    let with_a_form = |content: &str| {
        let form = form(content, "/Resources << /Font << /F0 5 0 R >> >>");
        page(&format!("{SHOWN} /X Do"), &own, "", &[form])
    };
    let cell = raw_stream(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] \
         /XStep 9 /YStep 9 /Resources << >>",
        marked(&says, "0 0 5 5 re f").as_bytes(),
    );
    let one = page(SHOWN, "", "", &[]);
    let glyphs = format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 50 50] /FontMatrix [.01 0 0 .01 0 0] \
         /CharProcs << /a {} 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 \
         /LastChar 97 /Widths [50] >>",
        OWN + 1
    );
    let procedure = format!("50 0 d0 {}", marked(&says, "0 0 40 40 re f"));
    vec![
        case("a list beside it", page(&beside(&says), "", "", &[])),
        case(
            "a named list beside it",
            page(
                &beside("/P1"),
                &format!("/Properties << /P1 << /Alt {UTF_16} >> >>"),
                "",
                &[],
            ),
        ),
        case(
            "a point beside it, with more in its list",
            page(
                &format!("{SHOWN} /Note << /Of [1 << /Whom {UTF_16} >>] /Lang (en) >> DP"),
                "",
                "",
                &[],
            ),
        ),
        case(
            "a list in a form beside it",
            with_a_form(&marked(&says, BAY)),
        ),
        case(
            "a list in a pattern beside it",
            page(
                &format!("{SHOWN} q /Pattern cs /P0 scn 20 80 40 20 re f Q"),
                &format!("/Pattern << /P0 {OWN} 0 R >>"),
                "",
                &[cell],
            ),
        ),
        case(
            "a list in what draws a glyph beside it",
            replaced(
                &page(
                    &format!("{SHOWN} BT /T3 20 Tf 20 90 Td (a) Tj ET"),
                    "",
                    "",
                    &[glyphs.into_bytes(), raw_stream("", procedure.as_bytes())],
                ),
                "/F0 5 0 R >>",
                &format!("/F0 5 0 R /T3 {OWN} 0 R >>"),
            ),
        ),
        case(
            "a list on another page",
            and_another(&one, &[&marked(&says, BAY)]),
        ),
        case(
            "a list that two streams have",
            and_another(
                &one,
                &[
                    "/Span << /MCID 0 /ActualText",
                    &format!("% (of\n{UTF_8} >> BDC {BAY} EMC"),
                ],
            ),
        ),
    ]
}

/// A page that shows a glyph, under [`AREA`] and once more beside it, whose procedure draws
/// `content`. `resources` are the font's beside the face the words are in, and `objects` stand
/// from [`OWN`] plus two on.
fn glyph(content: &str, resources: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    let font = format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 200 20] /FontMatrix [.01 0 0 .01 0 0] \
         /CharProcs << /a {} 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 \
         /LastChar 97 /Widths [200] /Resources << /Font << /F0 5 0 R >> {resources} >> >>",
        OWN + 1
    );
    let procedure = format!("200 0 d0 1 0 0 1 -20 -150 cm {content}");
    let mut own = vec![font.into_bytes(), raw_stream("", procedure.as_bytes())];
    own.extend_from_slice(objects);
    let mut all = face();
    all.extend(own);
    let entries = format!("/Resources << /Font << /F0 5 0 R /T3 {OWN} 0 R >> >>");
    // A glyph space of a hundred units to the em, in an em of a hundred points.
    let shows = "BT /T3 100 Tf 1 0 0 1 20 150 Tm (a) Tj 1 0 0 1 20 20 Tm (a) Tj ET";
    sheet(&format!("{shows}\n{BESIDE}"), &entries, &all)
}

/// What other programs keep beside the content, and what earlier states of it left (14.5,
/// 12.3.4, 8.10.4, 7.5.6).
fn kept_beside() -> Vec<Case> {
    let pieces =
        format!("/PieceInfo << /App << /LastModified (D:20260101000000Z) /Private {UTF_16} >> >>");
    let of_a_form = |entries: &str| {
        let entries = format!("/Resources << /Font << /F0 5 0 R >> >> {entries}");
        page(
            "/X Do",
            &format!("/XObject << /X {OWN} 0 R >>"),
            "",
            &[form(SHOWN, &entries)],
        )
    };
    let dated = "/LastModified (D:20260101000000Z)";
    let mut catalog = page(SHOWN, "", "", &[]);
    let with = format!("<< /Type /Catalog /Pages 2 0 R {pieces} >>");
    catalog = replaced(&catalog, "<< /Type /Catalog /Pages 2 0 R >>", &with);
    vec![
        case(
            "what a program keeps of the page",
            page(SHOWN, "", &format!("{pieces} {dated}"), &[]),
        ),
        case("what a program keeps of the document", catalog),
        case(
            "what a program keeps of a form",
            of_a_form(&format!("{pieces} {dated}")),
        ),
        case(
            "the file that a form stands for",
            of_a_form(&format!("/Ref << /F (other.pdf) /Page {PDF_DOC} >>")),
        ),
        case(
            "the file that a form is a proof of",
            of_a_form(&format!(
                "/OPI << /1.3 << /Type /OPI /Version 1.3 /F {PDF_DOC} /Size [9 9] \
                 /CropRect [0 0 9 9] /Position [0 0 0 9 9 9 9 0] >> >>"
            )),
        ),
        case(
            "the picture of the page",
            page(
                SHOWN,
                "",
                &format!("/Thumb {OWN} 0 R"),
                &[raw_stream(
                    "/Width 2 /Height 2 /BitsPerComponent 8 /ColorSpace /DeviceGray",
                    &[9; 4],
                )],
            ),
        ),
    ]
}

/// What the elements say that have the content (14.7, 14.9).
fn structure() -> Vec<Case> {
    let numbered = format!("/P << /MCID 0 >> BDC {SHOWN} EMC");
    let of_a_form = |entries: &str, content: &str| {
        let entries = format!("/Resources << /Font << /F0 5 0 R >> >> {entries}");
        form(content, &entries)
    };
    let grey = "/Type /XObject /Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 \
                /ColorSpace /DeviceGray /StructParent 0";
    let picture = "q 100 0 0 20 20 142 cm /X Do Q";
    let drawn = format!("/XObject << /X {OWN} 0 R >>");
    let (first, kids) = (OWN + 1, OWN + 2);
    vec![
        case(
            "the text an element is",
            tagged(
                &page(&numbered, "", "/StructParents 0", &[]),
                &[&format!("/S /P /ActualText {PDF_DOC} /K 0")],
                &format!("0 [{} 0 R]", OWN + 1),
            ),
        ),
        case(
            "the description of an element, and what it is short for",
            tagged(
                &page(&numbered, "", "/StructParents 0", &[]),
                &[&format!("/S /Figure /Alt {UTF_16} /E {UTF_8} /K [0]")],
                &format!("0 [{} 0 R]", OWN + 1),
            ),
        ),
        case(
            "the description of what an element is in",
            tagged(
                &page(&numbered, "", "/StructParents 0", &[]),
                &[
                    &format!("/S /Sect /Alt {PDF_DOC} /K {} 0 R", OWN + 2),
                    "/S /P /K << /Type /MCR /Pg 3 0 R /MCID 0 >>",
                ],
                &format!("0 [{} 0 R]", OWN + 2),
            ),
        ),
        case(
            "the text an element is that has what a form shows",
            tagged(
                &page("/X Do", &drawn, "", &[of_a_form("/StructParents 0", &numbered)]),
                &[&format!(
                    "/S /P /ActualText {UTF_16} \
                     /K << /Type /MCR /Pg 3 0 R /Stm {OWN} 0 R /MCID 0 >>"
                )],
                &format!("0 [{} 0 R]", OWN + 2),
            ),
        ),
        case(
            "the description of a form that an element has whole",
            tagged(
                &page("/X Do", &drawn, "", &[of_a_form("/StructParent 0", SHOWN)]),
                &[&format!(
                    "/S /Figure /Alt {PDF_DOC} /K << /Type /OBJR /Pg 3 0 R /Obj {OWN} 0 R >>"
                )],
                &format!("0 {} 0 R", OWN + 2),
            ),
        ),
        case(
            "the description of an image that an element has whole",
            tagged(
                &page(picture, &drawn, "", &[raw_stream(grey, &[9; 4])]),
                &[&format!(
                    "/S /Figure /Alt {PDF_DOC} /K [<< /Type /OBJR /Pg 3 0 R /Obj {OWN} 0 R >>]"
                )],
                &format!("0 {} 0 R", OWN + 2),
            ),
        ),
        case(
            "the text of an element around another, which has some of its own yet",
            tagged(
                &page(
                    "/Span << /MCID 0 >> BDC BT /F0 10 Tf 112 150 Td (Zo\\353 Quill, a bay) Tj ET EMC",
                    "",
                    "/StructParents 0",
                    &[],
                ),
                &[
                    &format!("/S /P /ActualText {PDF_DOC} /K [{} 0 R]", kids),
                    "/S /Span /K 0 /Pg 3 0 R",
                ],
                &format!("0 [{} 0 R]", first + 1),
            ),
        ),
    ]
}

/// What the annotations of the page say, and the fields of the form: of what is under the
/// rectangle, and wherever they say the words (12.5, 12.7).
fn annotations_and_fields() -> Vec<Case> {
    let annotated =
        |list: &str, objects: &[Vec<u8>]| page(SHOWN, "", &format!("/Annots [{list}]"), objects);
    let own = |after: u32| format!("{} 0 R", OWN + after);
    // One that shows the words itself, in what it looks like, which is the object after it.
    let shown_by = |entries: &str, more: &[Vec<u8>]| {
        let annotation = format!(
            "<< /Type /Annot /Rect [0 0 200 200] /AP << /N {} >> {entries} >>",
            own(1)
        );
        let look = form(SHOWN, "/Resources << /Font << /F0 5 0 R >> >>");
        let mut objects = vec![annotation.into_bytes(), look];
        objects.extend_from_slice(more);
        page("", "", &format!("/Annots [{}]", own(0)), &objects)
    };
    let of_a_form = |file: &[u8], fields: &str| {
        let with = format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{fields}] >> >>");
        replaced(file, "<< /Type /Catalog /Pages 2 0 R >>", &with)
    };
    let field = |entries: &str| {
        let widget = format!("<< /Type /Annot /Subtype /Widget /Rect [20 20 90 40] {entries} >>");
        of_a_form(&annotated(&own(0), &[widget.into_bytes()]), &own(0))
    };
    let rich = "<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>Zo&#xEB; Qu<b>i</b>ll</p></body>";
    vec![
        case(
            "a link on them",
            annotated(
                &format!(
                    "<< /Type /Annot /Subtype /Link /Rect [15 145 100 160] /Contents {UTF_16} \
                     /A << /S /URI /URI (http://example.com/?of=Quill) >> >>"
                ),
                &[],
            ),
        ),
        case(
            "a link of two lines, one of which is under the rectangle",
            annotated(
                "<< /Type /Annot /Subtype /Link /Rect [15 90 100 160] \
                 /QuadPoints [15 160 100 160 15 145 100 145 15 105 100 105 15 90 100 90] \
                 /A << /S /URI /URI (http://example.com/?of=Quill) >> >>",
                &[],
            ),
        ),
        case(
            "a note on them, its window and an answer to it",
            annotated(
                &format!("{} {} {}", own(0), own(1), own(2)),
                &[
                    format!(
                        "<< /Type /Annot /Subtype /Text /Rect [20 145 38 163] /T {PDF_DOC} \
                         /Contents {UTF_16} /Popup {} >>",
                        own(1)
                    )
                    .into_bytes(),
                    format!(
                        "<< /Type /Annot /Subtype /Popup /Rect [100 20 190 60] /Parent {} >>",
                        own(0)
                    )
                    .into_bytes(),
                    format!(
                        "<< /Type /Annot /Subtype /Text /Rect [20 145 38 163] /IRT {} \
                         /Contents {UTF_8} >>",
                        own(0)
                    )
                    .into_bytes(),
                ],
            ),
        ),
        case(
            "the text of a stamp that shows them",
            shown_by(&format!("/Subtype /Stamp /Contents {UTF_16}"), &[]),
        ),
        case(
            "the formatted text of one that writes them",
            shown_by(
                &format!("/Subtype /FreeText /DA (/F0 10 Tf) /RC {}", own(2)),
                &[raw_stream("", rich.as_bytes())],
            ),
        ),
        case(
            "the text of one that looks like nothing",
            annotated(
                &format!(
                    "<< /Type /Annot /Subtype /FreeText /Rect [20 120 190 160] \
                     /DA (/F0 10 Tf) /Contents {UTF_16} >>"
                ),
                &[],
            ),
        ),
        case(
            "a note elsewhere that quotes them",
            annotated(
                &format!(
                    "<< /Type /Annot /Subtype /Text /Rect [20 20 38 38] \
                     /Contents (Ask about zoe-quill's bay) /T {PDF_DOC} /Subj {UTF_8} >>"
                ),
                &[],
            ),
        ),
        case(
            "the formatted text of a note elsewhere",
            annotated(
                &format!(
                    "<< /Type /Annot /Subtype /Text /Rect [20 20 38 38] /RC ({}) >>",
                    rich.replace('(', "\\(")
                ),
                &[],
            ),
        ),
        case(
            "the value of the field that shows them",
            of_a_form(
                &shown_by(
                    &format!("/Subtype /Widget /FT /Tx /T (of) /V {UTF_16} /DV {UTF_8}"),
                    &[],
                ),
                &own(0),
            ),
        ),
        case(
            "the value of a field elsewhere",
            field(&format!(
                "/FT /Tx /T (of) /V {UTF_16} /DV {PDF_DOC} /TU {UTF_8}"
            )),
        ),
        case(
            "the choices of a field elsewhere",
            field(&format!(
                "/FT /Ch /T (of) /V [{PDF_DOC}] /Opt [[(1) {UTF_16}] {UTF_8} (Bay)]"
            )),
        ),
        case(
            "the captions of a button elsewhere",
            field(&format!(
                "/FT /Btn /Ff 65536 /T (of) /MK << /CA {PDF_DOC} /RC {UTF_16} /AC {UTF_8} >>"
            )),
        ),
        case(
            "the value of a field that is on no page",
            of_a_form(
                &page(
                    SHOWN,
                    "",
                    "",
                    &[
                        format!("<< /FT /Tx /T (of) /Kids [{}] >>", own(1)).into_bytes(),
                        format!("<< /T (whom) /Parent {} /V {UTF_16} >>", own(0)).into_bytes(),
                    ],
                ),
                &own(0),
            ),
        ),
    ]
}

/// `file`, a [`page`], with `entries` in its catalog beside those it has.
fn catalogued(file: &[u8], entries: &str) -> Vec<u8> {
    let with = format!("<< /Type /Catalog /Pages 2 0 R {entries} >>");
    replaced(file, "<< /Type /Catalog /Pages 2 0 R >>", &with)
}

/// The object `after` those of a [`page`], as it is referred to.
fn own(after: u32) -> String {
    format!("{} 0 R", OWN + after)
}

/// A [`page`] whose document has the file `data` in it, that `entries` say something of and
/// that is filed as `name` is (7.11.4).
fn attached(name: &str, entries: &str, data: &[u8]) -> Vec<u8> {
    let names = format!(
        "/Names << /EmbeddedFiles << /Names [{name} {}] >> >>",
        own(0)
    );
    // The file comes last, for one that is a document has objects of its own.
    let mut objects = objects_of(&catalogued(&page(SHOWN, "", "", &[]), &names));
    let file = format!("<< /Type /Filespec /EF << /F {} >> {entries} >>", own(1));
    objects.push(file.into_bytes());
    objects.push(raw_stream("/Type /EmbeddedFile", data));
    raw_pdf(&objects)
}

/// What the document says for itself, beside its pages and what stands on them: of its
/// sections and its places, its files, its layers and its scripts, and of itself.
fn document_wide() -> Vec<Case> {
    let with =
        |entries: &str, objects: &[Vec<u8>]| catalogued(&page(SHOWN, "", "", objects), entries);
    let object = |object: String| object.into_bytes();
    let outline = |entries: &str, beside: &str| {
        let root = format!(
            "<< /Type /Outlines /First {0} /Last {0} /Count 1 >>",
            own(1)
        );
        let item = format!("<< /Parent {} {entries} >>", own(0));
        let catalog = format!("/Outlines {} {beside}", own(0));
        with(&catalog, &[object(root), object(item)])
    };
    let one = "/F (one.txt) /UF (one.txt)";
    let noted = |entries: &str, objects: &[Vec<u8>]| {
        let link = format!("<< /Type /Annot /Rect [20 20 90 40] {entries} >>");
        page(SHOWN, "", &format!("/Annots [{link}]"), objects)
    };
    let informed = |entries: &str| {
        let information = format!("<< {entries} /CreationDate (D:20260101000000Z) >>");
        let file = page(SHOWN, "", "", &[object(information)]);
        trailed(&file, &format!("/Info {}", own(0)))
    };
    let wide: Vec<u8> = "Of Zo\u{eb} Quill"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let archive = [
        cbz_support::ZipFile::stored("[Content_Types].xml", b"<Types/>"),
        cbz_support::ZipFile::stored("word/document.xml", b"<w:p><w:t>Quill</w:t></w:p>"),
    ];
    let archive = cbz_support::zip(&archive, cbz_support::Damage::None);
    let packet = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description \
                  xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:our=\"http://example.com/\" \
                  our:client=\"Zo&#235; Quill\"><dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">\
                  Of Quill</rdf:li></rdf:Alt></dc:title></rdf:Description></rdf:RDF></x:xmpmeta>";
    let metadata = raw_stream("/Type /Metadata /Subtype /XML", packet.as_bytes());
    let property = "<rdf:Description xmlns:pdfx=\"http://ns.adobe.com/pdfx/1.3/\" \
                    pdfx:Zoe=\"one\"><pdfx:Quill>two</pdfx:Quill></rdf:Description>";
    let property = raw_stream("/Type /Metadata /Subtype /XML", property.as_bytes());
    let fonts = "/Resources << /Font << /F0 5 0 R >> >>";
    vec![
        case(
            "the title of a section",
            outline(&format!("/Title {UTF_16} /Dest [3 0 R /Fit]"), ""),
        ),
        case(
            "the name of a place, and a section that goes there",
            outline(
                "/Title (There) /Dest (zoe quill)",
                "/Names << /Dests << /Names [(zoe quill) [3 0 R /Fit]] >> >>",
            ),
        ),
        case(
            "the name of a place, and what goes there in the older way",
            catalogued(
                &page(
                    SHOWN,
                    "",
                    "/Annots [<< /Type /Annot /Subtype /Link /Rect [20 20 90 40] \
                     /A << /S /GoTo /D /Zoe.Quill >> >> << /Type /Annot /Subtype /Link \
                     /Rect [20 20 90 40] /Dest /Zoe.Quill >>]",
                    &[],
                ),
                "/Dests << /Zoe.Quill [3 0 R /Fit] >> /OpenAction << /S /GoTo /D /Zoe.Quill >>",
            ),
        ),
        case("a file", attached("(one)", one, b"Ask Zoe Quill of it")),
        case(
            "a file in UTF-16",
            attached("(one)", one, &[&b"\xff\xfe"[..], &wide].concat()),
        ),
        case(
            "a file that has files in it",
            attached("(one)", one, &archive),
        ),
        case(
            "a file that is a document",
            attached("(one)", one, &page(SHOWN, "", "", &[])),
        ),
        case(
            "what a file is called",
            attached("(one)", &format!("/F (Zoe Quill.txt) /UF {UTF_16}"), b"Bay"),
        ),
        case(
            "what a file is filed as",
            attached("(zoe quill)", one, b"Bay"),
        ),
        case(
            "what is said of a file",
            attached("(one)", &format!("{one} /Desc {UTF_16}"), b"Bay"),
        ),
        case(
            "a file that an annotation has",
            noted(
                &format!("/Subtype /FileAttachment /FS {}", own(0)),
                &[
                    object(format!(
                        "<< /Type /Filespec {one} /EF << /F {} >> >>",
                        own(1)
                    )),
                    raw_stream("", b"Ask Zoe Quill of it"),
                ],
            ),
        ),
        case(
            "a file that goes with the page",
            page(
                SHOWN,
                "",
                &format!("/AF [{}]", own(0)),
                &[
                    object(format!(
                        "<< /Type /Filespec {one} /EF << /F {} >> >>",
                        own(1)
                    )),
                    raw_stream("", b"Ask Zoe Quill of it"),
                ],
            ),
        ),
        case(
            "the title of the document",
            informed(&format!("/Title {UTF_16} /Keywords {PDF_DOC}")),
        ),
        case(
            "what the information of the document has of its own",
            informed(&format!("/Client {PDF_DOC}")),
        ),
        case("what that calls it", informed("/Quill (one)")),
        case(
            "the information that the trailer has itself",
            trailed(
                &page(SHOWN, "", "", &[]),
                &format!("/Info << /Title {UTF_16} /Zoe (one) >>"),
            ),
        ),
        case(
            "what the trailer has beside it",
            trailed(
                &page(SHOWN, "", "", &[]),
                &format!("/Acme [<< /Of {PDF_DOC} >>]"),
            ),
        ),
        case(
            "the metadata of the document",
            with(
                &format!("/Metadata {}", own(0)),
                std::slice::from_ref(&metadata),
            ),
        ),
        case(
            "the metadata of the page",
            page(SHOWN, "", &format!("/Metadata {}", own(0)), &[metadata]),
        ),
        case(
            "what the metadata has a property called",
            with(&format!("/Metadata {}", own(0)), &[property]),
        ),
        case(
            "the label of a page",
            with(
                &format!("/PageLabels << /Nums [0 << /P {PDF_DOC} >>] >>"),
                &[],
            ),
        ),
        case(
            "the name of a layer",
            with(
                &format!(
                    "/OCProperties << /OCGs [{0}] /D << /Order [{0}] >> >>",
                    own(0)
                ),
                &[object(format!("<< /Type /OCG /Name {UTF_16} >>"))],
            ),
        ),
        case(
            "the title of an article",
            with(&format!("/Threads [<< /I << /Title {PDF_DOC} >> >>]"), &[]),
        ),
        case(
            "a script",
            with(
                "/Names << /JavaScript << /Names \
                 [(one) << /S /JavaScript /JS (ask\\('Zoe Quill'\\)) >>] >> >>",
                &[],
            ),
        ),
        case(
            "a script in a stream",
            with(
                &format!("/OpenAction << /S /JavaScript /JS {} >>", own(0)),
                &[raw_stream("", b"ask('Zoe Quill')")],
            ),
        ),
        case(
            "a script of a field",
            catalogued(
                &noted(
                    "/Subtype /Widget /FT /Tx /T (of) \
                     /AA << /K << /S /JavaScript /JS (ask\\('Zoe Quill'\\)) >> >>",
                    &[],
                ),
                "/AcroForm << /Fields [] >>",
            ),
        ),
        case(
            "an address",
            noted(
                "/Subtype /Link /A << /S /URI /URI (http://example.com/zoe-quill) >>",
                &[],
            ),
        ),
        case(
            "another file that a link goes to",
            noted(
                "/Subtype /Link /A << /S /GoToR /F (zoe quill.pdf) /D [0 /Fit] >>",
                &[],
            ),
        ),
        case(
            "the form as another format has it",
            with(
                &format!("/AcroForm << /Fields [] /XFA {} >>", own(0)),
                &[raw_stream("", b"<xdp><of>Zoe Quill</of></xdp>")],
            ),
        ),
        case(
            "the name of a field",
            catalogued(
                &noted("/Subtype /Widget /FT /Tx /T (Zoe Quill)", &[]),
                "/AcroForm << /Fields [] >>",
            ),
        ),
        case(
            "the state that a box is in",
            catalogued(
                &noted(
                    &format!(
                        "/Subtype /Widget /FT /Btn /T (of) /V /Zoe.Quill /AS /Zoe.Quill \
                         /AP << /N << /Zoe.Quill {} >> >>",
                        own(0)
                    ),
                    &[form("0 0 200 200 re f", "")],
                ),
                "/AcroForm << /Fields [] >>",
            ),
        ),
        case(
            "what an annotation is found by",
            noted("/Subtype /Square /NM (zoe quill)", &[]),
        ),
        case(
            "the title of an element, and what that is found by",
            replaced(
                &tagged(
                    &page(SHOWN, "", "", &[]),
                    &[&format!("/S /Sect /T {UTF_16} /ID (zoe quill)")],
                    "",
                ),
                "/ParentTree",
                &format!("/IDTree << /Names [(zoe quill) {}] >> /ParentTree", own(1)),
            ),
        ),
        case(
            "what a producer has the document say",
            with(&format!("/Acme << /Of [{PDF_DOC}] >>"), &[]),
        ),
        case(
            "what one has a page say",
            page(SHOWN, "", &format!("/Acme << /ID {PDF_DOC} >>"), &[]),
        ),
        case(
            "what one has the form say",
            with(&format!("/AcroForm << /Fields [] /Acme {PDF_DOC} >>"), &[]),
        ),
        case(
            "a form that nothing draws",
            page(
                SHOWN,
                &format!("/XObject << /X {} >>", own(0)),
                "",
                &[form(SHOWN, fonts)],
            ),
        ),
        case(
            "a page that is none of the document's",
            with(
                &format!("/Names << /Templates << /Names [(one) {}] >> >>", own(0)),
                &[
                    object(format!(
                        "<< /Type /Template /MediaBox [0 0 200 200] /Contents {} {fonts} >>",
                        own(1)
                    )),
                    raw_stream("", SHOWN.as_bytes()),
                ],
            ),
        ),
        case(
            "what draws a glyph that no text shows",
            page(
                SHOWN,
                &format!("/ExtGState << /G0 << /Font [{} 9] >> >>", own(0)),
                "",
                &[
                    object(format!(
                        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 200 20] \
                         /FontMatrix [.01 0 0 .01 0 0] /CharProcs << /a {} >> \
                         /Encoding << /Differences [97 /a] >> /FirstChar 97 /LastChar 97 \
                         /Widths [200] {fonts} >>",
                        own(1)
                    )),
                    raw_stream("", format!("200 0 d0 {SHOWN}").as_bytes()),
                ],
            ),
        ),
        case(
            "what an annotation without a place looks like",
            page(
                SHOWN,
                "",
                &format!(
                    "/Annots [<< /Type /Annot /Subtype /Stamp /Rect [20 20 20 20] \
                     /AP << /N {} >> >>]",
                    own(0)
                ),
                &[form(SHOWN, fonts)],
            ),
        ),
    ]
}

/// `file`, a [`page`], with `entries` in its trailer as well.
fn trailed(file: &[u8], entries: &str) -> Vec<u8> {
    let at = find(file, b"/Root 1 0 R").expect("the trailer");
    [&file[..at], entries.as_bytes(), b" ", &file[at..]].concat()
}

/// `file`, a [`page`], with a structure tree of `elements`, each in the root or, as it says
/// itself, in another. The first is the object after those that `file` has and the root, and
/// `parents` is what the tree of the parents has (14.7.4.4).
fn tagged(file: &[u8], elements: &[&str], parents: &str) -> Vec<u8> {
    let mut objects = objects_of(file);
    let root = objects.len() + 1;
    let tree = format!(
        "<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /StructTreeRoot {root} 0 R >>"
    );
    objects[0] = tree.into_bytes();
    let first = root + 1;
    objects.push(
        format!("<< /Type /StructTreeRoot /K [{first} 0 R] /ParentTree << /Nums [{parents}] >> >>")
            .into_bytes(),
    );
    for (at, element) in elements.iter().enumerate() {
        let above = if at == 0 { root } else { first };
        let element = format!("<< /Type /StructElem /P {above} 0 R /Pg 3 0 R {element} >>");
        objects.push(element.into_bytes());
    }
    raw_pdf(&objects)
}

/// Where `bytes` have `what` first.
fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|at| at == what)
}

/// The objects of `file`, a [`page`], as they are written.
fn objects_of(file: &[u8]) -> Vec<Vec<u8>> {
    let mut objects = Vec::new();
    let mut rest = file;
    while let Some(at) = find(rest, b" 0 obj\n") {
        let from = &rest[at + b" 0 obj\n".len()..];
        let end = find(from, b"\nendobj\n").expect("the object ends");
        objects.push(from[..end].to_vec());
        rest = &from[end..];
    }
    objects
}

/// `file` with `new` in the place of `old`, which it has once, and its cross-reference table
/// for that.
fn replaced(file: &[u8], old: &str, new: &str) -> Vec<u8> {
    let mut objects = objects_of(file);
    let mut holds = objects.iter_mut();
    let holds = holds.find(|object| find(object, old.as_bytes()).is_some());
    let holds = holds.expect("an object has it");
    let at = find(holds, old.as_bytes()).expect("it does");
    holds.splice(at..at + old.len(), new.bytes());
    raw_pdf(&objects)
}

/// Whether `bytes` spell one of `words`.
fn says(bytes: &[u8], words: &[&str]) -> bool {
    let wide = |from: usize, read: fn([u8; 2]) -> u16| {
        let units = bytes.get(from..).unwrap_or_default().chunks_exact(2);
        let units: Vec<u16> = units.map(|unit| read([unit[0], unit[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    let texts = [
        bytes.iter().map(|byte| char::from(*byte)).collect(),
        String::from_utf8_lossy(bytes).into_owned(),
        decode_text_string(bytes),
        wide(0, u16::from_be_bytes),
        wide(1, u16::from_be_bytes),
        wide(0, u16::from_le_bytes),
        wide(1, u16::from_le_bytes),
    ];
    let texts = texts.map(|text: String| text.to_lowercase());
    let mut words = words.iter().map(|word| word.to_lowercase());
    words.any(|word| texts.iter().any(|text| text.contains(&word)))
}

/// Every string in `object`, and every name, the key of an entry as well.
fn strings_of(cos: &CosDocument, object: &Object, out: &mut Vec<Vec<u8>>) {
    let entries = |dict: &Dict, out: &mut Vec<Vec<u8>>| {
        for (key, value) in dict.iter() {
            out.extend(cos.name_bytes(*key).map(|name| name.to_vec()));
            strings_of(cos, value, out);
        }
    };
    match object {
        Object::String(string) => out.push(string.bytes.clone()),
        Object::Name(name) => out.extend(cos.name_bytes(*name).map(|name| name.to_vec())),
        Object::Array(items) => items.iter().for_each(|item| strings_of(cos, item, out)),
        Object::Dict(dict) => entries(dict, out),
        Object::Stream(stream) => entries(&stream.dict, out),
        _ => {}
    }
}

/// The strings and the names of `data` as content, whatever it is.
fn tokens_of(data: &[u8], out: &mut Vec<Vec<u8>>) {
    let mut tokenizer = Tokenizer::new(data);
    while let Some(token) = tokenizer.next_token() {
        if let Token::String(bytes) | Token::Name(bytes) = token {
            out.push(bytes);
        }
    }
}

/// Where `document` says one of `words`, and what else there is of a page as it was.
fn places(document: &Document, words: &[&str]) -> BTreeSet<String> {
    let cos = document.cos();
    let mut found = BTreeSet::new();
    let look = |found: &mut BTreeSet<String>, place: String, bytes: &[u8]| {
        if says(bytes, words) {
            found.insert(place);
        }
    };
    look(&mut found, "the file".into(), cos.bytes());
    let mut strings = Vec::new();
    strings_of(cos, &Object::Dict(cos.trailer().clone()), &mut strings);
    for string in strings {
        look(&mut found, "the trailer".into(), &string);
    }
    for num in 1..=cos.max_object_number() {
        let at = ObjRef::new(num, 0);
        let Ok(object) = cos.get(at) else {
            continue;
        };
        let mut strings = Vec::new();
        strings_of(cos, &object, &mut strings);
        if let Object::Stream(_) = &*object {
            strings.extend(cos.stream_raw(at));
            if let Ok(data) = cos.stream_decoded(at) {
                tokens_of(&data, &mut strings);
                strings.push(data);
            }
        }
        for string in strings {
            look(&mut found, format!("object {num}"), &string);
        }
    }
    for index in 0..document.page_count() {
        let page = document.page(index).expect("a page");
        let text = page.text().plain_text();
        look(
            &mut found,
            format!("the text of page {index}"),
            text.as_bytes(),
        );
        if !matches!(page.thumbnail(), Ok(None)) {
            found.insert(format!("the picture of page {index}"));
        }
    }
    for word in words {
        for hit in document.search(word, &DocumentSearchOptions::default()) {
            found.insert(format!("a search, {:?}", hit.place));
        }
    }
    if cos.revision_count() > 1 {
        found.insert("an earlier revision".into());
    }
    found
}

/// Redacts what is under [`AREA`] of each of `cases`, and leaves nothing that says it, but
/// where that is asked to be left.
#[track_caller]
fn leaves_no_residue(cases: Vec<Case>) {
    let left = RedactionOptions {
        leave: Residue::ALL,
        ..RedactionOptions::default()
    };
    for Case { place, file } in cases {
        let (document, report) = redacted(place, &file, &[AREA], &left);
        let went = report.glyphs + report.images + report.paths;
        assert!(went > 0, "{place}: {report:?}");
        assert_eq!(report.scrubbed, Scrubbed::default(), "{place}");
        assert!(
            !places(&document, &WORDS).is_empty(),
            "{place}: nothing says the words where they are let: {}",
            streams(&document)
        );

        let (document, report) = redacted(place, &file, &[AREA], &RedactionOptions::default());
        let nowhere = BTreeSet::new();
        assert_eq!(places(&document, &WORDS), nowhere, "{place}: {report:?}");
        assert_ne!(report.scrubbed, Scrubbed::default(), "{place}");
        // What stands beside the rectangle, and what is said of that.
        let text = document.page(0).expect("the page").text().plain_text();
        assert!(text.contains("Harbour"), "{place}: {text}");
        assert!(says(document.cos().bytes(), &["at dawn"]), "{place}");
    }
}

#[test]
fn no_residue_anywhere() {
    leaves_no_residue(marked_content());
    leaves_no_residue(marked_beside());
    leaves_no_residue(kept_beside());
    leaves_no_residue(structure());
    leaves_no_residue(annotations_and_fields());
    leaves_no_residue(document_wide());
}

/// What no reader comes to goes with what the redaction takes out, however that is asked
/// for: an operand too many and a comment in the content (7.8.2), and an object that nothing
/// leads to.
#[test]
fn what_nothing_reads_goes_with_the_words() {
    let content = format!("{PDF_DOC} 1 w % Quill\n{SHOWN}");
    let loose = format!("[{PDF_DOC}]").into_bytes();
    for (what, file) in [
        ("in the content", page(&content, "", "", &[])),
        ("beside it", page(SHOWN, "", "", &[loose])),
    ] {
        for leave in [Residue::NONE, Residue::ALL] {
            let options = RedactionOptions {
                leave,
                ..RedactionOptions::default()
            };
            let (document, report) = redacted(what, &file, &[AREA], &options);
            assert_eq!((report.glyphs, report.scrubbed), (9, Scrubbed::default()));
            assert_eq!(places(&document, &WORDS), BTreeSet::new(), "{what}");
        }
    }
}

/// The content of the page, decoded.
fn content_of(document: &Document) -> String {
    let editor = document.editor();
    let page = editor.page_ref(0).expect("the page");
    let data = editor.stream_bytes(editor.page_contents(page)[0]);
    String::from_utf8_lossy(&data.expect("its content")).into_owned()
}

/// What says something of what nothing went of says that yet: a sequence that lost no more
/// than a space, one that has a layer for its list, and one beside the rectangle that names
/// the list of one under it, which has another from then on.
#[test]
fn what_lost_nothing_says_what_it_said() {
    let told = format!("<< /ActualText {PDF_DOC} >>");
    let options = RedactionOptions::default();
    // The space between the words, and neither of them.
    let space = [39.5, 140.0, 45.0, 165.0];
    let file = page(&marked(&told, SHOWN), "", "", &[]);
    let (document, report) = redacted("a space", &file, &[space], &options);
    assert_eq!((report.glyphs, report.scrubbed.marks), (1, 0));
    assert!(content_of(&document).contains("/ActualText"), "{report:?}");

    let layer = format!("/OC /L1 BDC {SHOWN} EMC");
    let resources = format!("/Properties << /L1 {OWN} 0 R >>");
    let group = b"<< /Type /OCG /Name (Bay) >>".to_vec();
    let file = page(&layer, &resources, "", &[group]);
    let (document, report) = redacted("a layer", &file, &[AREA], &options);
    assert_eq!((report.glyphs, report.scrubbed.marks), (9, 0));
    assert!(says(document.cos().bytes(), &["(Bay)"]));

    let beside = "BT /F0 10 Tf 20 90 Td (Quay) Tj ET";
    let content = [marked("/P1", SHOWN), marked("/P1", beside)].join("\n");
    let resources = format!("/Properties << /P1 {OWN} 0 R >>");
    let list = "<< /ActualText (A quay) /MCID 0 >>";
    let file = page(&content, &resources, "", &[list.as_bytes().to_vec()]);
    let (document, report) = redacted("two sequences", &file, &[AREA], &options);
    assert_eq!((report.glyphs, report.scrubbed.marks), (9, 1));
    let content = content_of(&document);
    assert!(content.contains("/Span /P1q BDC"), "{content}");
    assert!(content.contains("/Span /P1 BDC"), "{content}");
    let said = strings_in(&document);
    assert_eq!(said.iter().filter(|said| *said == b"A quay").count(), 1);

    // Nothing is under it, and nothing is touched.
    let program = "/PieceInfo << /App << /Private (Zoo) >> >>";
    let thumb = raw_stream(
        "/Width 2 /Height 2 /BitsPerComponent 8 /ColorSpace /DeviceGray",
        &[9; 4],
    );
    let entries = format!("{program} /Thumb {OWN} 0 R");
    let file = page(&marked(&told, SHOWN), "", &entries, &[thumb]);
    let nothing = [10.0, 100.0, 190.0, 120.0];
    let (document, report) = redacted("nothing", &file, &[nothing], &options);
    assert_eq!((report.glyphs, report.scrubbed), (0, Scrubbed::default()));
    assert!(matches!(
        document.page(0).expect("the page").thumbnail(),
        Ok(Some(_))
    ));
    assert!(says(document.cos().bytes(), &["(Zoo)"]));
}

/// Every string in every object of `document`.
fn strings_in(document: &Document) -> Vec<Vec<u8>> {
    let cos = document.cos();
    let mut strings = Vec::new();
    for num in 1..=cos.max_object_number() {
        if let Ok(object) = cos.get(ObjRef::new(num, 0)) {
            strings_of(cos, &object, &mut strings);
        }
    }
    strings
}

/// A form that two pages draw is cut for the one that is redacted in a copy, and so are its
/// lists; and says nothing any more once both are.
#[test]
fn what_another_page_draws_says_what_it_said_there() {
    let told = marked(&format!("<< /ActualText {PDF_DOC} >>"), SHOWN);
    let page = |contents: u32| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents {contents} 0 R \
             /Resources << /XObject << /X 8 0 R >> >> >>"
        )
    };
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 9 0 R] >>".to_vec(),
        page(4).into_bytes(),
        raw_stream("", b"/X Do"),
    ];
    objects.extend(face());
    objects.extend([
        form(&told, "/Resources << /Font << /F0 5 0 R >> >>"),
        page(4).into_bytes(),
    ]);
    let file = raw_pdf(&objects);
    let mut editor = Document::open(&file[..]).expect("it opens").editor();
    for index in 0..2 {
        let area = Redaction {
            area: rect(AREA),
            mark: false,
        };
        let report = redact::apply(&mut editor, index, &[area]).expect("the page");
        assert_eq!((report.glyphs, report.scrubbed.marks), (9, 1), "{index}");
        let saved = editor.save(&WriteOptions::default());
        let document = rewritten("two pages", &file[..], saved);
        let places = places(&document, &WORDS);
        assert_eq!(places.is_empty(), index == 1, "{index}: {places:?}");
        let text = document.page(1).expect("page two").text().plain_text();
        assert_eq!(text.contains("Quill"), index == 0, "{index}: {text}");
    }
}

/// A save that rewrites the file has none of what it was: not its earlier revisions (7.5.6),
/// and not the streams that its objects were packed in (7.5.7).
#[test]
fn a_rewrite_leaves_what_the_file_was_behind() {
    let list = format!("<< /Alt {UTF_16} >>").into_bytes();
    let resources = format!("/Properties << /P1 {OWN} 0 R >>");
    let file = page(&marked("/P1", SHOWN), &resources, "", &[list]);
    let mut editor = Document::open(&file[..]).expect("it opens").editor();
    let _ = editor.set_title("Bay");
    let updated = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    let packed = editor.save(&WriteOptions {
        object_streams: true,
        compress: true,
        ..WriteOptions::default()
    });
    for (what, file) in [("updated", updated), ("packed", packed)] {
        let input = rewritten(what, &file[..], file.clone());
        assert!(!places(&input, &WORDS).is_empty(), "{what}");
        let (document, _) = redacted(what, &file, &[AREA], &RedactionOptions::default());
        assert_eq!(places(&document, &WORDS), BTreeSet::new(), "{what}");
    }
}

/// An update is appended to the file as it was (7.5.6). So what a redaction took out is in
/// none of what a viewer shows of the last revision, and in the file.
#[test]
fn an_incremental_save_has_what_went_in_the_file_yet() {
    let told = marked(&format!("<< /ActualText {PDF_DOC} >>"), SHOWN);
    let file = page(&told, "", "", &[]);
    let mut editor = Document::open(&file[..]).expect("it opens").editor();
    let area = Redaction {
        area: rect(AREA),
        mark: true,
    };
    let report = redact::apply(&mut editor, 0, &[area]).expect("the page");
    assert_eq!((report.glyphs, report.scrubbed.marks), (9, 1));
    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    assert!(saved.starts_with(&file));
    let document = rewritten("an update", &file[..], saved);
    let left = ["an earlier revision", "the file"].map(String::from);
    assert_eq!(places(&document, &WORDS), BTreeSet::from(left));
}

/// Text that is let stay is said to be what it was, and so is what lost no text that can be
/// seen.
#[test]
fn what_stays_in_another_mode_is_said_yet() {
    let told = format!("<< /ActualText {PDF_DOC} >>");
    let file = page(
        &marked(&told, SHOWN),
        "",
        "/PieceInfo << /App << >> >>",
        &[],
    );
    for text in [TextMode::Keep, TextMode::Invisible] {
        let options = RedactionOptions {
            text,
            ..RedactionOptions::default()
        };
        let (document, report) = redacted("another mode", &file, &[AREA], &options);
        assert_eq!((report.glyphs, report.scrubbed), (0, Scrubbed::default()));
        assert!(content_of(&document).contains("/ActualText"), "{text:?}");
    }
    // The words behind a picture say what they are, and go with that.
    let hidden = SHOWN.replacen("Tf", "Tf 3 Tr", 1);
    let file = page(&marked(&told, &hidden), "", "", &[]);
    let options = RedactionOptions {
        text: TextMode::Invisible,
        ..RedactionOptions::default()
    };
    let (document, report) = redacted("the invisible words", &file, &[AREA], &options);
    assert_eq!((report.glyphs, report.scrubbed.marks), (9, 1));
    assert_eq!(places(&document, &WORDS), BTreeSet::new());
}

/// The lines of [`a_tagged_page`] from the top down, [`LINE`] points apart, each with the
/// elements it is in from the outermost on. The last is what the line itself is.
const LINES: [(&str, &str); 16] = [
    ("H1", "Abacus"),
    ("P", "Bramble"),
    ("H2", "Cormorant"),
    ("P Span", "Dapple"),
    ("H3", "Elbow"),
    ("P", "Fjord"),
    ("Table TR TH", "Gondola"),
    ("Table TR TD", "Hammock"),
    ("L LI LBody", "Igloo"),
    ("L LI LBody", "Jackdaw"),
    ("Figure", "Kettle"),
    ("Sect H2", "Lantern"),
    ("Sect P", "Marzipan"),
    ("Sect Sect H3", "Nutmeg"),
    ("Sect Sect P", "Otter"),
    ("P", "Pebble"),
];
const LINE: f64 = 20.0;

/// A page of one line of each kind of element that PDF/UA has rules for, and more than one
/// where a rule is of what is around it: the headings go down one level at a time, the parts
/// of the table and of the list are in it, and a figure has a description.
fn a_tagged_page() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.set_language("en");
    let height = LINE * (LINES.len() + 2) as f64;
    builder.add_page(200.0, height, |page| {
        // What two lines are in that stand side by side is one element.
        fn draws(page: &mut PageBuilder, lines: &[(Vec<&str>, &str, f64)], depth: usize) {
            let mut rest = lines;
            while let Some((around, text, y)) = rest.first() {
                let Some(kind) = around.get(depth) else {
                    page.text(b"F1", 10.0, 20.0, *y, text);
                    rest = &rest[1..];
                    continue;
                };
                // A row, a cell, an item and a line are one each.
                let is_one = around.len() == depth + 1 || matches!(*kind, "TR" | "LI");
                let of = |line: &&(Vec<&str>, &str, f64)| line.0.get(depth) == Some(kind);
                let its = if is_one {
                    1
                } else {
                    rest.iter().take_while(of).count()
                };
                let tag = Tag::new(kind.as_bytes());
                let tag = match *kind {
                    "Figure" => tag.alt(text),
                    "P" | "Table" | "Sect" => tag.alt(text).title("Part"),
                    "Span" => tag.actual_text(text),
                    "TH" => tag.id(b"head").table(scoped()),
                    "H2" => tag.expansion(text),
                    _ => tag,
                };
                page.tagged_with(&tag, |page| draws(page, &rest[..its], depth + 1));
                rest = &rest[its..];
            }
        }
        let lines = LINES.iter().zip(1..).map(|((around, text), at)| {
            let y = height - LINE * f64::from(at);
            (around.split(' ').collect(), *text, y)
        });
        draws(page, &lines.collect::<Vec<(Vec<&str>, &str, f64)>>(), 0);
    });
    builder.finish()
}

fn scoped() -> TableAttributes {
    let mut attributes = TableAttributes::default();
    attributes.scope = Some(TableScope::Column);
    attributes
}

/// **What is left of a tagged page is tagged as well as it was**: whichever of its lines go,
/// PDF/UA finds nothing in it that it did not find before, every line that stays is in the
/// element it was in, and nothing is in one that is there no more.
#[test]
fn a_tagged_page_passes_what_it_passed() {
    let kinds = |document: &Document| {
        let findings = document.validate_pdfua().findings.into_iter();
        let kinds = findings.map(|finding| format!("{:?}", finding.kind));
        kinds.collect::<BTreeSet<String>>()
    };
    let read = |document: &Document| {
        let tree = document.structure().expect("a tree");
        assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
        let page = document.page(0).expect("the page");
        tree.text_for_page(0, &page.text())
    };
    let file = a_tagged_page();
    let before = authored("a tagged page", file.clone());
    let all = LINES.map(|(_, text)| text);
    assert_eq!(read(&before).plain_text().trim(), all.join("\n"));

    let count = LINES.len();
    let one = (0..count).map(|at| at..at + 1);
    let two = (1..count).map(|at| at - 1..at + 1);
    let from = (1..count).map(|at| at..count);
    let to = (1..=count).map(|at| 0..at);
    for gone in one.chain(two).chain(from).chain(to) {
        let what = format!("without {:?}", &all[gone.clone()]);
        let height = LINE * (count + 2) as f64;
        let above = |line: usize| height - LINE * line as f64 - 5.0;
        let area = [10.0, above(gone.end), 190.0, above(gone.start)];
        let options = RedactionOptions::default();
        let (after, report) = redacted(&what, &file, &[area], &options);
        assert_eq!(
            report.glyphs,
            gone.clone().map(|line| all[line].len()).sum(),
            "{what}"
        );

        let stays = (0..count).filter(|line| !gone.contains(line));
        let stays: Vec<&str> = stays.map(|line| all[line]).collect();
        let text = read(&after);
        assert_eq!(text.plain_text().trim(), stays.join("\n"), "{what}");
        assert_eq!((text.orphans, text.unmarked), (0, 0), "{what}");
        let new: Vec<String> = kinds(&after).difference(&kinds(&before)).cloned().collect();
        assert_eq!(new, [""; 0], "{what}");
        assert_eq!(places(&after, &all[gone]), BTreeSet::new(), "{what}");
    }
}

/// `object` as it would be written, whatever its document calls its names.
fn spelled(cos: &CosDocument, object: &Object) -> String {
    let named = |name| {
        let name = cos.name_bytes(name).unwrap_or_default();
        format!("/{}", String::from_utf8_lossy(&name))
    };
    match object {
        Object::Name(name) => named(*name),
        Object::Array(items) => {
            let items: Vec<String> = items.iter().map(|item| spelled(cos, item)).collect();
            format!("[{}]", items.join(" "))
        }
        Object::Dict(dict) => {
            let entries = dict.iter();
            let entries: BTreeSet<String> = entries
                .map(|(key, value)| format!("{} {}", named(*key), spelled(cos, value)))
                .collect();
            format!("<<{}>>", entries.into_iter().collect::<Vec<_>>().join(" "))
        }
        Object::Stream(stream) => spelled(cos, &Object::Dict(stream.dict.clone())),
        other => format!("{other:?}"),
    }
}

/// An annotation that no rectangle is over and that says nothing of what went is what it was,
/// one that a rectangle is only over the box of as well: a link whose regions are beside it,
/// and a stamp that shows nothing under it.
#[test]
fn annotations_outside_the_areas_are_unchanged() {
    let look = OWN + 5;
    let objects = [
        "<< /Type /Annot /Subtype /Link /Rect [15 40 100 60] /Contents (The bay) \
         /A << /S /URI /URI (http://example.com/bay) >> >>"
            .to_string(),
        "<< /Type /Annot /Subtype /Link /Rect [15 90 100 190] \
         /QuadPoints [15 190 100 190 15 170 100 170 15 105 100 105 15 90 100 90] >>"
            .to_string(),
        "<< /Type /Annot /Subtype /Text /Rect [150 20 168 38] /T (Ann) /Contents (Bay?) >>"
            .to_string(),
        format!(
            "<< /Type /Annot /Subtype /Stamp /Rect [0 0 200 200] /AP << /N {look} 0 R >> \
             /Contents (Seen by Ann) >>"
        ),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (of) /V (Bay) /Rect [120 80 190 99] >>"
            .to_string(),
    ];
    let mut objects: Vec<Vec<u8>> = objects.map(String::into_bytes).to_vec();
    let resources = "/Resources << /Font << /F0 5 0 R >> >>";
    objects.push(form("BT /F0 10 Tf 20 20 Td (Seen) Tj ET", resources));
    let list: Vec<String> = (0..5).map(|at| format!("{} 0 R", OWN + at)).collect();
    let file = page(
        SHOWN,
        "",
        &format!("/Annots [{}]", list.join(" ")),
        &objects,
    );
    let before = Document::open(&file[..]).expect("it opens");
    let (after, report) = redacted("beside", &file, &[AREA], &RedactionOptions::default());
    assert_eq!(report.glyphs, 9);
    assert_eq!(report.scrubbed, Scrubbed::default());
    for num in OWN..=look {
        let [was, is] = [&before, &after].map(|document| {
            let (cos, at) = (document.cos(), ObjRef::new(num, 0));
            let object = cos.get(at).expect("it is there");
            (spelled(cos, &object), cos.stream_decoded(at).ok())
        });
        assert_eq!(is, was, "object {num}");
    }
}

/// A word that nothing showed and that something which went was only said to be stays as long
/// as anything else is said to be that, which may well look like it. One that was shown does
/// not: what is said to be it is no word that anybody sees.
#[test]
fn a_word_stays_that_something_else_is_said_to_be() {
    let says = format!("<< /ActualText {PDF_DOC} >>");
    let outline = format!("/Outlines << /First {0} /Last {0} /Count 1 >>", own(0));
    let titled = |content: &str| {
        let title = b"<< /Title (Of Quill) >>".to_vec();
        catalogued(&page(content, "", "", &[title]), &outline)
    };
    let title = |document: &Document| {
        let outline = document.outline();
        outline.first().expect("a section").title.clone()
    };
    let texts = |document: &Document| content_of(document).matches("Quill").count();
    let options = RedactionOptions::default();
    let boxes = ["20 142 100 20 re f", "20 90 100 20 re f"].map(|path| marked(&says, path));
    let boxes = titled(&boxes.join("\n"));
    let (document, report) = redacted("one of two", &boxes, &[AREA], &options);
    assert_eq!((report.paths, texts(&document)), (1, 1), "{report:?}");
    assert_eq!(title(&document), "Of Quill");
    let both = [10.0, 85.0, 190.0, 165.0];
    let (document, report) = redacted("both of them", &boxes, &[both], &options);
    assert_eq!(
        (report.paths, places(&document, &WORDS)),
        (2, BTreeSet::new())
    );
    assert_eq!(title(&document), "Of [\u{2026}]");

    let shown = titled(&format!("{SHOWN}\n{}", marked(&says, "20 90 100 20 re f")));
    let (document, report) = redacted("a word", &shown, &[AREA], &options);
    assert_eq!((report.scrubbed.marks, texts(&document)), (1, 0));
    assert_eq!(title(&document), "Of [\u{2026}]");
    let mut leave = Residue::NONE;
    leave.structure = true;
    let options = RedactionOptions { leave, ..options };
    let (document, report) = redacted("a word", &shown, &[AREA], &options);
    assert_eq!((report.scrubbed.marks, texts(&document)), (0, 1));
    assert_eq!(title(&document), "Of [\u{2026}]");
}

/// What the redaction of one page wrote is looked through as well once the next is done: a
/// form that three pages draw, and that each has a copy of by the end.
#[test]
fn what_a_redaction_wrote_is_looked_through_after_the_next() {
    let page = |contents: u32| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents {contents} 0 R \
             /Resources << /XObject << /X 4 0 R >> >> >>"
        )
        .into_bytes()
    };
    let list = marked(&format!("<< /ActualText {PDF_DOC} >>"), BAY);
    let fonts = "/Resources << /Font << /F0 5 0 R >> >>";
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 3 /Kids [3 0 R 8 0 R 9 0 R] >>".to_vec(),
        page(10),
        form(&format!("{SHOWN}\n{list}"), fonts),
    ];
    objects.extend(face());
    objects.extend([page(11), page(12)]);
    objects.extend((0..3).map(|_| raw_stream("", b"/X Do")));
    let file = raw_pdf(&objects);
    let mut editor = Document::open(&file[..]).expect("it opens").editor();
    let area = Redaction {
        area: rect(AREA),
        mark: false,
    };
    let marks = [0, 1, 2].map(|page| {
        let report = redact::apply(&mut editor, page, &[area]).expect("the page");
        assert_eq!(report.glyphs, 9, "{page}");
        report.scrubbed.marks
    });
    // The words are on a page yet until the last of them is done.
    assert_eq!(marks, [0, 0, 3]);
    let saved = editor.save(&WriteOptions::default());
    let document = rewritten("three pages", &file, saved);
    assert_eq!(places(&document, &WORDS), BTreeSet::new());
    for index in 0..3 {
        let text = document.page(index).expect("a page").text().plain_text();
        assert_eq!(text.trim(), "[\u{2026}]", "{index}");
    }
}

/// What was written into the document by the same editor, and is in no file yet, is gone over
/// like what the file has: files, metadata, names, the outline and what is drawn.
#[test]
fn what_an_edit_wrote_says_nothing_of_it_either() {
    let packet = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description \
                  xmlns:our=\"http://example.com/\"><our:client>Zo\u{eb} Quill</our:client>\
                  </rdf:Description></rdf:RDF></x:xmpmeta>";
    let beside = marked(&format!("<< /ActualText {PDF_DOC} >>"), BAY);
    let file = page(SHOWN, "", "", &[]);
    for is_left in [true, false] {
        let mut editor = Document::open(&file[..]).expect("it opens").editor();
        for (name, data) in [("one", &b"Ask Zoe Quill of it"[..]), ("two", b"Of the bay")] {
            let file = EmbeddedFile {
                name: name.into(),
                data: data.to_vec(),
                ..EmbeddedFile::default()
            };
            editor.attach_file(&file).expect("it is attached");
        }
        assert!(editor.set_xmp_metadata(packet.as_bytes()).is_some());
        let _ = editor.set_author("Zo\u{eb} Quill");
        assert!(editor.add_named_destination(b"zoe quill", 0, DestKind::Fit));
        assert!(editor.set_outline(&[OutlineEntry {
            title: "Of Zo\u{eb} Quill".into(),
            ..OutlineEntry::default()
        }]));
        assert!(editor.append_content(0, beside.as_bytes()));
        let options = RedactionOptions {
            leave: if is_left { Residue::ALL } else { Residue::NONE },
            ..RedactionOptions::default()
        };
        let area = Redaction {
            area: rect(AREA),
            mark: false,
        };
        let report = redact::apply_with(&mut editor, 0, &[area], &options).expect("the page");
        let saved = editor.save(&WriteOptions::default());
        let document = rewritten("an edited document", &file, saved);
        let found = places(&document, &WORDS);
        assert_eq!(found.is_empty(), !is_left, "{found:?} {report:?}");
        let files: Vec<String> = document
            .attachments()
            .into_iter()
            .map(|file| file.name)
            .collect();
        assert_eq!(files.contains(&"one".to_owned()), is_left, "{files:?}");
        assert!(files.contains(&"two".to_owned()), "{files:?}");
        let packet = document.xmp_metadata().expect("the metadata");
        assert!(says(&packet, &["our:client"]), "{packet:?}");
        if !is_left {
            let scrubbed = report.scrubbed;
            assert_eq!((scrubbed.attachments, scrubbed.outline), (1, 1));
            assert_eq!((scrubbed.destinations, scrubbed.marks), (1, 1));
        }
    }
}

/// Two pages that show `lines`, one each, the second with a note on it that says `said`.
fn two_pages(lines: [&str; 2], said: &str) -> Vec<u8> {
    let page = |contents: u32, entries: &str| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents {contents} 0 R \
             /Resources << /Font << /F0 5 0 R >> >> {entries} >>"
        )
    };
    let shows = |line: &str| raw_stream("", format!("BT /F0 10 Tf 20 150 Td {line} ET").as_bytes());
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 8 0 R] >>".to_vec(),
        page(4, "").into_bytes(),
        shows(lines[0]),
    ];
    objects.extend(face());
    let note = format!(
        "/Annots [<< /Type /Annot /Subtype /Text /Rect [20 20 38 38] /Contents ({said}) >>]"
    );
    objects.extend([page(9, &note).into_bytes(), shows(lines[1])]);
    raw_pdf(&objects)
}

/// What the note of the second page says once the pages `redacted` are, one after another.
fn note_after(file: &[u8], pages: &[u32]) -> String {
    let mut editor = Document::open(file).expect("it opens").editor();
    for page in pages {
        let area = Redaction {
            area: rect(AREA),
            mark: false,
        };
        redact::apply(&mut editor, *page, &[area]).expect("the page");
    }
    let saved = editor.save(&WriteOptions::default());
    let document = rewritten("a note", file, saved);
    let page = document.page(1).expect("the second page");
    let note = page.annotations().into_iter().next();
    note.and_then(|note| note.contents).unwrap_or_default()
}

/// A word is said elsewhere as long as a page shows it, and no longer. And two that each are
/// shown yet, and nowhere side by side any more, are no more said so.
#[test]
fn a_word_is_said_as_long_as_a_page_shows_it() {
    let both = "(Zo\\353 Quill) Tj";
    let one = two_pages([both, "(Quill) Tj"], "Quill and zoe");
    assert_eq!(note_after(&one, &[]), "Quill and zoe");
    assert_eq!(note_after(&one, &[0]), "Quill and [\u{2026}]");
    assert_eq!(note_after(&one, &[1]), "Quill and zoe");
    assert_eq!(note_after(&one, &[1, 0]), "[\u{2026}] and [\u{2026}]");
    assert_eq!(note_after(&one, &[0, 1]), "[\u{2026}] and [\u{2026}]");

    let apart = "(Quill or Zo\\353) Tj";
    let aside = two_pages([both, apart], "Ask Zo\\353 Quill, or Quill of Zo\\353");
    let left = "Ask [\u{2026}], or Quill of Zo\u{eb}";
    assert_eq!(note_after(&aside, &[0]), left);

    // One letter of a word that goes is all of it, and a word that is cut at the end of a line
    // is one as well.
    let part = two_pages(
        ["165 0 Td (Zanzibar) Tj", "() Tj"],
        "Zanzibar, zan or zibar",
    );
    assert_eq!(note_after(&part, &[0]), "[\u{2026}], zan or zibar");
    let cut = "(Zanzi-) Tj 0 -12 Td (bar) Tj";
    let cut = two_pages([cut, "() Tj"], "Zanzibar and zanzi or bar");
    assert_eq!(
        note_after(&cut, &[0]),
        "[\u{2026}] and [\u{2026}] or [\u{2026}]"
    );
}

/// What a page says it shows, where that is not what it shows, is said by it: what stood for
/// the words that went goes elsewhere too.
#[test]
fn a_word_that_stood_for_what_went_goes_elsewhere_too() {
    let shows = format!("/Span << /ActualText {PDF_DOC} >> BDC (#%) Tj EMC");
    let file = two_pages([&shows, "() Tj"], "Zo\\353 Quill");
    assert_eq!(note_after(&file, &[]), "Zo\u{eb} Quill");
    assert_eq!(note_after(&file, &[0]), "[\u{2026}]");
}

/// Left where a caller has it, what the annotations and the fields say is what it was, and
/// counted by its kind where it is not.
#[test]
fn each_kind_is_left_by_its_own_switch() {
    let note = format!("<< /Type /Annot /Subtype /Text /Rect [20 20 38 38] /Contents {UTF_16} >>");
    let link = "<< /Type /Annot /Subtype /Link /Rect [15 145 100 160] >>";
    let value = format!("<< /FT /Tx /T (of) /V {UTF_16} >>").into_bytes();
    let file = page(SHOWN, "", &format!("/Annots [{note} {link}]"), &[value]);
    let with = format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{OWN} 0 R] >> >>");
    let file = replaced(&file, "<< /Type /Catalog /Pages 2 0 R >>", &with);
    let scrubbed = |leave: Residue| {
        let options = RedactionOptions {
            leave,
            ..RedactionOptions::default()
        };
        let (_, report) = redacted("a switch", &file, &[AREA], &options);
        let Scrubbed {
            annotations,
            annotation_text,
            field_values,
            ..
        } = report.scrubbed;
        [annotations, annotation_text, field_values]
    };
    assert_eq!(scrubbed(Residue::NONE), [1, 1, 1]);
    assert_eq!(scrubbed(Residue::ALL), [0, 0, 0]);
    let but = |change: fn(&mut Residue)| {
        let mut leave = Residue::NONE;
        change(&mut leave);
        scrubbed(leave)
    };
    assert_eq!(but(|leave| leave.annotations = true), [0, 1, 1]);
    assert_eq!(but(|leave| leave.annotation_text = true), [1, 0, 1]);
    assert_eq!(but(|leave| leave.field_values = true), [1, 1, 0]);
}

/// What is called by a word that went is called something else from then on, and is found by
/// that wherever it was found: a place that sections and links go to, and a file.
#[test]
fn what_is_called_otherwise_is_found_yet() {
    let names = "/Names << /Dests << /Names [(bay) [3 0 R /Fit] (zoe quill) [3 0 R /FitH 9]] >> \
                 /EmbeddedFiles << /Names [(bay) 10 0 R (of zoe quill) 11 0 R] >> >>";
    let outline = format!("/Outlines {}", own(0));
    let links = "/Annots [<< /Type /Annot /Subtype /Link /Rect [20 20 90 40] /Dest (bay) >> \
                 << /Type /Annot /Subtype /Link /Rect [20 20 90 40] \
                 /A << /S /GoTo /D <7A6F65207175696C6C> >> >>]";
    let file = |stream: &str| format!("<< /Type /Filespec /UF (one.txt) /EF << /F {stream} >> >>");
    let objects = [
        format!(
            "<< /Type /Outlines /First {0} /Last {0} /Count 1 >>",
            own(1)
        )
        .into_bytes(),
        format!("<< /Parent {} /Title (There) /Dest (zoe quill) >>", own(0)).into_bytes(),
        file(&own(4)).into_bytes(),
        file(&own(5)).into_bytes(),
        raw_stream("", b"Bay"),
        raw_stream("", b"Quay"),
    ];
    let file = page(SHOWN, "", links, &objects);
    let file = catalogued(&file, &format!("{outline} {names}"));
    let read = |document: &Document| {
        // Where each leads to, by whatever name.
        let resolver = Resolver::new(document.cos());
        let led = |place: &Destination| match place {
            Destination::Named(name) => resolver.resolve_named(name),
            _ => None,
        };
        let outline = document.outline();
        let first = outline.first().expect("a section");
        let section = first.destination.as_ref().and_then(led).expect("a place");
        let links = document.page(0).expect("the page").links();
        let links = links.iter().filter_map(|link| match &link.target {
            Some(Action::GoTo(place)) => led(place),
            _ => None,
        });
        let links: Vec<Destination> = links.collect();
        let files: Vec<Vec<u8>> = document
            .attachments()
            .iter()
            .filter_map(|file| document.cos().stream_decoded(file.stream?).ok())
            .collect();
        (first.title.clone(), section, links, files)
    };
    let before = Document::open(&file[..]).expect("it opens");
    let was = read(&before);
    assert_eq!((was.2.len(), was.3.len()), (2, 2), "{was:?}");
    let (after, report) = redacted("names", &file, &[AREA], &RedactionOptions::default());
    assert_eq!(places(&after, &WORDS), BTreeSet::new(), "{report:?}");
    assert_eq!(read(&after), was);
    let said: Vec<String> = strings_in(&after)
        .iter()
        .map(|said| decode_text_string(said))
        .collect();
    let of = |name: &str| said.iter().filter(|said| *said == name).count();
    // The key of each tree, and what goes to the place that one of them has it for.
    assert_eq!(of("bay"), 3, "{said:?}");
    assert_eq!(of("redacteda"), 3, "{said:?}");
    assert_eq!(of("of redacteda"), 1, "{said:?}");
}

/// A button is in the state that it was in, and drawn as it was, where that is called by a
/// word that went: its values, the state of a widget and what draws that have the other name.
#[test]
fn a_button_is_in_the_state_that_it_was_in() {
    let widget = |at: u32, on: &str, state: &str| {
        let looks = format!("<< /{on} {} /Off {} >>", own(3), own(4));
        let widget = format!(
            "<< /Type /Annot /Subtype /Widget /Parent {} /Rect [{at} 20 {} 40] /AS /{state} \
             /AP << /N {looks} /D {looks} >> >>",
            own(0),
            at + 20
        );
        widget.into_bytes()
    };
    let field = format!(
        "<< /FT /Btn /Ff 49152 /T (of) /V /Zoe.Quill /DV /Zoe.Quill /Kids [{} {}] >>",
        own(1),
        own(2)
    );
    let objects = [
        field.into_bytes(),
        widget(20, "Zoe.Quill", "Zoe.Quill"),
        widget(60, "Bay", "Off"),
        form("0 0 1 rg 0 0 200 200 re f", ""),
        form("1 0 0 rg 0 0 200 200 re f", ""),
    ];
    let widgets = format!("/Annots [{} {}]", own(1), own(2));
    let file = page(SHOWN, "", &widgets, &objects);
    let file = catalogued(&file, &format!("/AcroForm << /Fields [{}] >>", own(0)));
    let before = Document::open(&file[..]).expect("it opens");
    let (after, report) = redacted("a button", &file, &[AREA], &RedactionOptions::default());
    assert_eq!(places(&after, &WORDS), BTreeSet::new(), "{report:?}");
    let fields = after.form_fields();
    let state = FieldValue::State("redacteda.redactedb".into());
    assert_eq!((&fields[0].value, &fields[0].default), (&state, &state));
    let on = fields[0].widgets.iter().map(|widget| {
        let state = on_state(after.cos(), *widget).expect("a state");
        after.cos().name_bytes(state).expect("its name").to_vec()
    });
    let on: Vec<Vec<u8>> = on.collect();
    assert_eq!(on, [&b"redacteda.redactedb"[..], b"Bay"]);
    assert_eq!(report.scrubbed.field_values, 5, "{report:?}");
    assert_eq!(differing(&before, &after, AREA).1, 0);
}

/// A file goes where it says a word that went, in whatever it has that written, and where
/// that cannot be told; and nothing of it goes where it says none, or is no text at all.
#[test]
fn a_file_is_read_for_the_words() {
    let wide = |text: &str| -> Vec<u8> {
        let units = text.encode_utf16();
        units.flat_map(u16::to_le_bytes).collect()
    };
    let zip = |files: &[cbz_support::ZipFile]| cbz_support::zip(files, cbz_support::Damage::None);
    let deflated = cbz_support::ZipFile::deflated;
    let written = "<w:p><w:r><w:t>Of Qui</w:t></w:r><w:r><w:t>ll</w:t></w:r></w:p>";
    let letter = zip(&[
        deflated("[Content_Types].xml", b"<Types/>"),
        deflated("word/document.xml", written.as_bytes()),
    ]);
    let titled = format!("/Outlines << /First {0} /Last {0} /Count 1 >>", own(0));
    let titled = catalogued(
        &page("", "", "", &[b"<< /Title (Of Quill) >>".to_vec()]),
        &titled,
    );
    let locked = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/encrypted-aes256.pdf"
    );
    let locked = std::fs::read(locked).expect("the fixture");
    let said: Vec<(&str, Vec<u8>)> = vec![
        ("text", b"Ask Zoe Quill of it".to_vec()),
        (
            "text of a byte a character",
            b"Ask Zo\xeb of it, \x93today\x94".to_vec(),
        ),
        (
            "text among what is none",
            [
                &b"\0\x01\x02\xff\0"[..],
                &wide("Ask Quill of it"),
                b"\x01\0",
            ]
            .concat(),
        ),
        ("a letter", letter.clone()),
        (
            "an archive in an archive",
            zip(&[deflated("letter.docx", &letter)]),
        ),
        (
            "the name of what an archive has",
            zip(&[deflated("quill.txt", b"Bay")]),
        ),
        ("a page", page(SHOWN, "", "", &[])),
        ("the outline of a document", titled),
    ];
    let unread: Vec<(&str, Vec<u8>)> = vec![
        ("one that is packed", b"\x1f\x8b\x08\0\0\0\0\0".to_vec()),
        (
            "one with a lock",
            zip(&[deflated("one.txt", b"Bay").encrypted()]),
        ),
        ("a document with a lock", locked),
        ("a document that is none", b"%PDF-1.7\nnothing".to_vec()),
    ];
    let stays: Vec<(&str, Vec<u8>)> = vec![
        (
            "another text",
            b"Ask Ann of the bay, and the harbour".to_vec(),
        ),
        (
            "another letter",
            zip(&[deflated("word/document.xml", b"<w:t>Of the bay</w:t>")]),
        ),
        ("another page", page("", "", "", &[])),
        ("a picture", b"\xff\xd8\xff\xe0 of Quill".to_vec()),
        ("nothing", Vec::new()),
    ];
    let cases = said.iter().map(|case| (case, false, false));
    let cases = cases.chain(unread.iter().map(|case| (case, false, true)));
    let cases = cases.chain(stays.iter().map(|case| (case, true, false)));
    for ((what, data), stays, is_unread) in cases {
        let file = attached("(one)", "/F (one.txt) /UF (one.txt)", data);
        let (document, report) = redacted(what, &file, &[AREA], &RedactionOptions::default());
        let left = document.attachments();
        assert_eq!(left.len(), usize::from(stays), "{what}: {report:?}");
        assert_eq!(report.scrubbed.attachments, usize::from(!stays), "{what}");
        let warnings = match is_unread {
            true => vec![RedactionWarning::UnreadFile {
                name: "one.txt".into(),
            }],
            false => Vec::new(),
        };
        assert_eq!(report.warnings, warnings, "{what}");
        if let Some(stream) = left.first().and_then(|file| file.stream) {
            assert_eq!(&document.cos().stream_decoded(stream).expect("it"), data);
        }
    }
}

/// What is packed by a filter that there is none of is not known to say nothing: a file goes
/// and is named, and a text is counted, and so is content that nothing draws.
#[test]
fn what_cannot_be_unpacked_goes() {
    let options = RedactionOptions::default();
    let file = attached("(one)", "/F (one.txt) /UF (one.txt)", b"Of Quill");
    let packed = "/Type /EmbeddedFile /Filter /Unheard";
    let file = replaced(&file, "/Type /EmbeddedFile", packed);
    let (document, report) = redacted("a packed file", &file, &[AREA], &options);
    assert!(!says(document.cos().bytes(), &WORDS), "{report:?}");
    assert_eq!(
        (document.attachments().len(), report.scrubbed.attachments),
        (0, 1)
    );
    let name = "one.txt".into();
    assert_eq!(report.warnings, [RedactionWarning::UnreadFile { name }]);

    let packed = raw_stream(
        "/Type /Metadata /Subtype /XML /Filter /Unheard",
        b"Of Quill",
    );
    let file = page(SHOWN, "", "", &[packed]);
    let file = catalogued(&file, &format!("/Metadata {}", own(0)));
    let (document, report) = redacted("a packed text", &file, &[AREA], &options);
    assert!(!says(document.cos().bytes(), &WORDS), "{report:?}");
    assert_eq!((report.scrubbed.metadata, report.warnings.len()), (1, 0));

    let packed = "/Resources << /Font << /F0 5 0 R >> >> /Filter /Unheard";
    let drawn = format!("/XObject << /X {} >>", own(0));
    let file = page(SHOWN, &drawn, "", &[form("Of Quill", packed)]);
    let (document, report) = redacted("a packed form", &file, &[AREA], &options);
    assert!(!says(document.cos().bytes(), &WORDS), "{report:?}");
    assert_eq!((report.scrubbed.other_text, report.warnings.len()), (1, 0));
}

/// Each place that says the words is left where a caller has that place left, and no other
/// is; and each counts what it lost.
#[test]
fn each_place_of_a_document_is_left_by_its_own_switch() {
    let entries = format!(
        "/Outlines {} /Metadata {} /PageLabels << /Nums [0 << /P {PDF_DOC} >>] >> /Names << \
         /Dests << /Names [(quill) [3 0 R /Fit]] >> \
         /EmbeddedFiles << /Names [(one) << /Type /Filespec /UF (one.txt) /EF << /F {} >> >>] >> >>",
        own(0),
        own(2),
        own(3)
    );
    let objects = [
        format!(
            "<< /Type /Outlines /First {0} /Last {0} /Count 1 >>",
            own(1)
        )
        .into_bytes(),
        format!(
            "<< /Parent {} /Title {UTF_16} /Dest [3 0 R /Fit] >>",
            own(0)
        )
        .into_bytes(),
        raw_stream("/Type /Metadata /Subtype /XML", b"<x:of>Quill</x:of>"),
        raw_stream("", b"Ask Zoe Quill of it"),
    ];
    let file = catalogued(&page(SHOWN, "", "", &objects), &entries);
    let scrubbed = |leave: Residue| {
        let options = RedactionOptions {
            leave,
            ..RedactionOptions::default()
        };
        let (_, report) = redacted("a switch", &file, &[AREA], &options);
        let Scrubbed {
            outline,
            destinations,
            attachments,
            metadata,
            other_text,
            ..
        } = report.scrubbed;
        [outline, destinations, attachments, metadata, other_text]
    };
    assert_eq!(scrubbed(Residue::NONE), [1; 5]);
    assert_eq!(scrubbed(Residue::ALL), [0; 5]);
    let switches: [fn(&mut Residue); 5] = [
        |leave| leave.outline = true,
        |leave| leave.destinations = true,
        |leave| leave.attachments = true,
        |leave| leave.metadata = true,
        |leave| leave.other_text = true,
    ];
    for (at, switch) in switches.into_iter().enumerate() {
        let mut leave = Residue::NONE;
        switch(&mut leave);
        let mut left = [1; 5];
        left[at] = 0;
        assert_eq!(scrubbed(leave), left, "{at}");
    }
}

/// What a program goes by is changed for a word that tells what it is of and for no other,
/// and what a reader sees for each word that went.
#[test]
fn a_word_that_tells_nothing_is_left_in_a_name() {
    let content = "BT /F0 10 Tf 20 150 Td (Of the 12 to Quill) Tj ET";
    let names = "/Names << /Dests << /Names [(the.12) [3 0 R /Fit] (to.quill) [3 0 R /Fit]] >> >> \
                 /PageLabels << /Nums [0 << /P (the 12 of ) /S /D >>] >>";
    let file = catalogued(&page(content, "", "", &[]), names);
    let (document, report) = redacted("names", &file, &[AREA], &RedactionOptions::default());
    let said = strings_in(&document);
    let says = |name: &[u8]| said.iter().any(|said| said == name);
    assert!(says(b"the.12") && says(b"to.redacteda"), "{report:?}");
    assert_eq!(document.page_labels(), ["[\u{2026}] 1"]);
}
