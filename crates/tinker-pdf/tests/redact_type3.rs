//! ED-35: what the procedure of a Type 3 glyph (9.6.5) says, where one use of the glyph is
//! under a rectangle and another is not: gone from the file, and drawn at the other use as it
//! was.
//!
//! Every fixture shows its words in a face it embeds, whose outlines the procedures are drawn
//! with afterwards in every build, and has each letter that stays on the steps that a mask of
//! it stands on (`docs/features/rendering.md`), where text and its outlines are the same
//! pixels.

use tinker_pdf::redact::{
    ImageMode, LineArtMode, RedactionOptions, RedactionReport, RedactionWarning, TextMode,
};
use tinker_pdf::{Document, RenderOptions};

mod redact_support;
mod render_support;
mod written_support;
use redact_support::{differing, form, redacted, streams, SIZE};
use render_support::{curvy_font_objects, raw_pdf, raw_stream};

/// Where the glyph is shown under a rectangle, with the words that it draws up to the right
/// side of the page; where it is not, on the same page; and the rectangle.
const COVERED: &str = "1 0 0 1 20 150 Tm";
const BESIDE: &str = "1 0 0 1 20 50 Tm";
const AREA: [f64; 4] = [10.0, 140.0, 190.0, 180.0];
const PAGE: [f64; 4] = [0.0, 0.0, SIZE as f64, SIZE as f64];

/// The objects of the caller, after those of a page, its content and the face `/F0`.
const FONT: u32 = 8;
const PROCEDURE: u32 = 9;
const NEXT: u32 = 10;

/// What names the face.
const FACE: &str = "/Resources << /Font << /F0 5 0 R >> >>";

/// The Type 3 font [`FONT`], `/T3`, whose glyph `a` is `procedure` and which has the `entries`
/// as well. A hundred units of a glyph are an em of the text.
fn font(procedure: &str, entries: &str) -> Vec<Vec<u8>> {
    let font = format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 100 100] /FontMatrix [.01 0 0 .01 0 0] \
         /CharProcs << /a {PROCEDURE} 0 R >> /Encoding << /Differences [97 /a] >> \
         /FirstChar 97 /LastChar 97 /Widths [100] {entries} >>"
    );
    vec![font.into_bytes(), raw_stream("", procedure.as_bytes())]
}

/// A document whose pages draw `pages`, each of a content and the entries it has, with
/// `objects` from [`FONT`] on.
fn document(pages: &[(&str, &str)], objects: &[Vec<u8>]) -> Vec<u8> {
    let first = FONT as usize + objects.len();
    let place = |at: usize| match at {
        0 => 3,
        at => first + 2 * (at - 1),
    };
    let kids = (0..pages.len()).map(|at| format!("{} 0 R", place(at)));
    let kids = kids.collect::<Vec<_>>().join(" ");
    let count = pages.len();
    let page = |at: usize| {
        let (content, entries) = pages[at];
        let own = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {SIZE} {SIZE}] /Contents {} 0 R {entries} >>",
            place(at) + 1
        );
        [own.into_bytes(), raw_stream("", content.as_bytes())]
    };
    let mut all = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>").into_bytes(),
    ];
    all.extend(page(0));
    all.extend(curvy_font_objects());
    all.extend_from_slice(objects);
    (1..count).for_each(|at| all.extend(page(at)));
    raw_pdf(&all)
}

fn opened(file: &[u8]) -> Document {
    Document::open(file).expect("the fixture opens")
}

/// How many pixels of page `index` two documents draw differently.
fn apart(one: &Document, other: &Document, index: u32) -> usize {
    let [one, other] = [one, other].map(|document| {
        let page = document.page(index).expect("the page is there");
        page.render(&RenderOptions::default())
    });
    let pixels = one.data.chunks(one.components());
    let others = other.data.chunks(other.components());
    pixels
        .zip(others)
        .filter(|(one, other)| one != other)
        .count()
}

/// `file` with [`AREA`] of its first page redacted, which takes one glyph there: nothing of
/// the file says `HIDDEN` any more, nothing is named, and everything beside the rectangle is
/// drawn as it was, on each of the `pages`.
#[track_caller]
fn cut(what: &str, file: &[u8], pages: u32) -> (Document, RedactionReport) {
    let before = opened(file);
    assert!(streams(&before).contains("HIDDEN"), "{what}: it says it");
    let empty = opened(&document(&[("", "")], &[]));
    let (covered, beside) = differing(&before, &empty, AREA);
    assert!(covered > 50, "{what}: {covered} are drawn under it");
    let others = (1..pages).map(|page| {
        let blank = document(&vec![("", ""); pages as usize], &[]);
        apart(&before, &opened(&blank), page)
    });
    let others: usize = others.sum();
    assert!(beside + others > 50, "{what}: {beside} and {others} beside");

    let (after, report) = redacted(what, file, &[AREA], &RedactionOptions::default());
    let left = streams(&after);
    assert!(!left.contains("HIDDEN"), "{what}: {left}");
    assert_eq!(
        (report.glyphs, report.warnings.len()),
        (1, 0),
        "{what}: {report:?}"
    );
    assert_eq!(differing(&before, &after, AREA).1, 0, "{what}");
    assert_eq!(differing(&after, &empty, AREA).0, 0, "{what}");
    for page in 1..pages {
        assert_eq!(apart(&before, &after, page), 0, "{what}: page {page}");
    }
    for page in 0..pages {
        let text = after.page(page).expect("a page").text().plain_text();
        assert!(!text.contains("HIDDEN"), "{what}: {text}");
    }
    (after, report)
}

/// **The covered words are in no procedure** where a use of the glyph that no rectangle is
/// over shares it, however the procedure shows them and wherever that other use is, and there
/// the glyph is drawn as it was.
#[test]
fn covered_words_leave_every_procedure_stream() {
    let shows = |state: &str, at: &str| format!("BT /T3 12.5 Tf {state} {at} (a) Tj ET");
    let both = format!("{} {}", shows("", COVERED), shows("", BESIDE));
    let names = format!("/Resources << /Font << /T3 {FONT} 0 R /F0 5 0 R >> >>");

    // Every way that a procedure can show them.
    let words = "BT /F0 100 Tf (HIDDEN) Tj ET";
    for (what, procedure) in [
        ("Tj", words),
        ("TJ", "BT /F0 100 Tf [(HIDDEN) -20 (too)] TJ ET"),
        ("'", "BT /F0 100 Tf 0 TL (HIDDEN) ' ET"),
        ("\"", "BT /F0 100 Tf 0 TL 3 2 (HIDDEN) \" ET"),
        ("two lines", "BT /F0 62.5 Tf 0 50 Td (HIDDEN) Tj 0 -50 Td (HIDDEN) Tj ET"),
        ("a stroke", "8 w BT 1 Tr /F0 100 Tf (HIDDEN) Tj ET"),
        ("both", "8 w 1 0 0 RG BT 2 Tr /F0 100 Tf (HIDDEN) Tj ET"),
        ("a clip", "q BT 7 Tr /F0 100 Tf (HIDDEN) Tj ET 0 0 700 40 re f Q 0 90 700 5 re f"),
        ("some of it unseen", "BT /F0 100 Tf (HI) Tj 3 Tr (HIDDEN) Tj 0 Tr (DEN) Tj ET"),
        ("with paths", "0 -9 700 4 re f BT /F0 100 Tf (HIDDEN) Tj ET 0 95 700 4 re f"),
        ("in colours", "1 0 0 rg BT /F0 100 Tf (HIDDEN) Tj 0 0 1 rg (too) Tj ET"),
        (
            "with an image",
            "q 100 0 0 90 600 0 cm BI /W 1 /H 1 /BPC 8 /CS /G ID x EI Q BT /F0 100 Tf (HIDDEN) Tj ET",
        ),
    ] {
        for (own, entries) in [("its own", FACE), ("the page's", "")] {
            for begins in ["100 0 d0", "100 0 0 -20 700 100 d1"] {
                let objects = font(&format!("{begins} {procedure}"), entries);
                let file = document(&[(&both, &names)], &objects);
                let what = format!("{what} by {begins} in {own} names");
                let (after, _) = cut(&what, &file, 1);
                let left = streams(&after);
                assert!(!left.contains("(too)") && !left.contains("(HI)"), "{what}: {left}");
            }
        }
    }

    // In the state that the text shows the glyph in, as far as the procedure sets none.
    let named = |more: &str| format!("/Resources << /Font << /T3 {FONT} 0 R >> {more} >>");
    let half = named("/ExtGState << /Half << /ca .5 /CA .5 >> >>");
    for (what, state, procedure) in [
        (
            "its spacing",
            "4 Tc 50 Tz 1 Ts",
            "100 0 d0 BT /F0 100 Tf (HIDDEN) Tj ET",
        ),
        (
            "its leading",
            "20 TL",
            "100 0 d0 BT /F0 62.5 Tf 0 90 Td (HIDDEN) ' ET",
        ),
        (
            "its pen",
            "8 w 1 Tr",
            "100 0 d0 BT /F0 100 Tf (HIDDEN) Tj ET",
        ),
        (
            "its colour",
            "1 0 0 rg",
            "100 0 0 0 700 100 d1 BT /F0 100 Tf (HIDDEN) Tj ET",
        ),
        (
            "what is under it",
            "1 0 0 rg 20 45 30 10 re f 0 g /Half gs",
            "100 0 d0 BT /F0 100 Tf (HIDDEN) Tj ET",
        ),
    ] {
        let other = format!("q {state} {} Q", shows("", BESIDE));
        let file = document(
            &[(&format!("{} {other}", shows("", COVERED)), &half)],
            &font(procedure, FACE),
        );
        cut(what, &file, 1);
    }

    // Everywhere that the other use can be.
    let plain = font(&format!("100 0 d0 {words}"), FACE);
    let covered = shows("", COVERED);
    let beside = shows("", BESIDE);
    let next = |objects: &[Vec<u8>]| [plain.clone(), objects.to_vec()].concat();
    let cell = format!(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 200 200] \
         /XStep 200 /YStep 200 {}",
        named("")
    );
    let group = format!(
        "{} /Group << /S /Transparency /CS /DeviceGray >>",
        named("")
    );
    let stamp = format!(
        "<< /Type /Annot /Subtype /Stamp /F 4 /Rect [0 0 200 200] /AP << /N {} 0 R >> >>",
        NEXT + 1
    );
    for (what, page, entries, other, objects) in [
        (
            "on another page",
            &covered,
            named(""),
            Some(&beside),
            next(&[]),
        ),
        (
            "in a form",
            &format!("{covered} /Fm Do"),
            named(&format!("/XObject << /Fm {NEXT} 0 R >>")),
            None,
            next(&[form(&beside, &named(""))]),
        ),
        (
            "in the cell of a pattern",
            &format!("{covered} /Pattern cs /Pt scn 0 0 200 100 re f"),
            named(&format!("/Pattern << /Pt {NEXT} 0 R >>")),
            None,
            next(&[raw_stream(&cell, beside.as_bytes())]),
        ),
        (
            "in the group of a mask",
            &format!("{covered} /G gs 0 0 200 100 re f"),
            named(&format!(
                "/ExtGState << /G << /SMask << /S /Luminosity /G {NEXT} 0 R >> >> >>"
            )),
            None,
            next(&[form(&format!("1 g {beside}"), &group)]),
        ),
        (
            "in an appearance",
            &covered,
            format!("{} /Annots [{NEXT} 0 R]", named("")),
            None,
            next(&[stamp.into_bytes(), form(&beside, &named(""))]),
        ),
    ] {
        let mut pages = vec![(page.as_str(), entries.as_str())];
        let of_other = named("");
        pages.extend(other.map(|other| (other.as_str(), of_other.as_str())));
        cut(what, &document(&pages, &objects), pages.len() as u32);
    }
}

/// A glyph whose words come out as something else at each of two uses, for the state that the
/// text shows it in is one the procedure goes by, is one procedure yet; and some words cannot
/// be drawn as outlines. They go there as well, with everything else drawn as it was, and the
/// font is named.
#[test]
fn a_glyph_that_is_shown_in_two_ways_loses_its_words() {
    let shows = |state: &str, at: &str| format!("q {state} BT /T3 12.5 Tf {at} (a) Tj ET Q");
    let names = format!("/Resources << /Font << /T3 {FONT} 0 R >> >>");
    let bar = "0 -30 700 9 re f";
    let lost = RedactionWarning::LostGlyph {
        font: b"T3".to_vec(),
    };
    let names = names.replacen("<<", "<< /ExtGState << /Half << /ca .5 >> >>", 1);
    for (what, procedure, one, other) in [
        ("two spacings", "BT /F0 100 Tf (HIDDEN) Tj ET", "", "5 Tc"),
        ("two modes", "BT /F0 100 Tf (HIDDEN) Tj ET", "", "1 Tr"),
        ("no text object", "/F0 100 Tf (HIDDEN) Tj", "", ""),
        (
            "letters over each other that are seen through",
            "BT /F0 100 Tf -20 Tc (HIDDEN) Tj ET",
            "/Half gs",
            "",
        ),
    ] {
        let page = [
            shows("", COVERED),
            shows(one, BESIDE),
            shows(other, "1 0 0 1 20 90 Tm"),
        ];
        let file = document(
            &[(&page.join(" "), &names)],
            &font(&format!("100 0 d0 {bar} {procedure}"), FACE),
        );
        let (after, report) = redacted(what, &file, &[AREA], &RedactionOptions::default());
        let left = streams(&after);
        assert!(
            !left.contains("HIDDEN") && left.contains(bar),
            "{what}: {left}"
        );
        assert_eq!(
            (report.glyphs, report.warnings),
            (1, vec![lost.clone()]),
            "{what}"
        );
        // The bars of the two others are there, and what stood over them is not.
        let bars = document(
            &[(&format!("{} {}", page[1], page[2]), &names)],
            &font(&format!("100 0 d0 {bar}"), FACE),
        );
        assert_eq!(differing(&after, &opened(&bars), PAGE), (0, 0), "{what}");
    }
}

/// A glyph that no text shows any more says nothing, and one whose words are asked to stay
/// says them yet.
#[test]
fn a_procedure_is_as_the_text_that_is_left_has_it() {
    let shows = |glyph: &str, at: &str| format!("BT /T3 12.5 Tf {at} ({glyph}) Tj ET");
    let names = format!("/Resources << /Font << /T3 {FONT} 0 R >> >>");
    let procedure = "100 0 d0 0 -30 700 9 re f BT /F0 100 Tf (HIDDEN) Tj ET";
    let file = document(&[(&shows("a", COVERED), &names)], &font(procedure, FACE));
    let (after, report) = redacted("one use", &file, &[AREA], &RedactionOptions::default());
    let left = streams(&after);
    assert!(
        left.contains("0 0 d0") && !left.contains("HIDDEN") && !left.contains("700"),
        "{left}"
    );
    assert_eq!((report.glyphs, report.warnings.len()), (1, 0));

    let both = format!("{} {}", shows("a", COVERED), shows("a", BESIDE));
    let file = document(&[(&both, &names)], &font(procedure, FACE));
    let beside = [10.0, 40.0, 15.0, 45.0];
    let keeps = RedactionOptions {
        text: TextMode::Keep,
        images: ImageMode::Keep,
        line_art: LineArtMode::Keep,
        ..RedactionOptions::default()
    };
    for (what, area, options) in [
        ("another place", beside, RedactionOptions::default()),
        ("text that stays", AREA, keeps),
    ] {
        let (after, report) = redacted(what, &file, &[area], &options);
        assert!(streams(&after).contains(procedure), "{what}");
        assert_eq!(report.glyphs, 0, "{what}");
    }
}

/// **What a procedure draws goes with a glyph that a rectangle covers**: what says the words
/// in a form it draws, in the group of a mask that it sets, in the cell of a pattern that it
/// paints with, or by a glyph of another font. Where text shows the glyph yet it is drawn as
/// it was, by copies that say none of it, and where none does nothing of all that is left.
#[test]
fn what_a_procedure_draws_is_cut() {
    let shows = |at: &str| format!("BT /T3 12.5 Tf {at} (a) Tj ET");
    let both = format!("{} {}", shows(COVERED), shows(BESIDE));
    let names = format!("/Resources << /Font << /T3 {FONT} 0 R >> >>");
    let words = "BT /F0 100 Tf (HIDDEN) Tj ET";
    let space = "/BBox [0 -30 700 130]";
    let form = format!("/Type /XObject /Subtype /Form {space} {FACE}");
    let group = format!("{form} /Group << /S /Transparency /CS /DeviceGray >>");
    let cell = format!(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 {space} /XStep 700 /YStep 160 \
         {FACE}"
    );
    let image = "/Type /XObject /Subtype /Image /Width 6 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace /DeviceGray";
    let stream = |entries: &str, content: &str| raw_stream(entries, content.as_bytes());
    let outer = format!(
        "{form} /Resources << /XObject << /In {} 0 R >> >>",
        NEXT + 1
    );
    let of_mask = format!("<< /SMask << /S /Luminosity /G {NEXT} 0 R >> >>");
    let another = format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 100 100] /FontMatrix [.01 0 0 .01 0 0] \
         /CharProcs << /b {} 0 R >> /Encoding << /Differences [98 /b] >> /FirstChar 98 \
         /LastChar 98 /Widths [100] {FACE} >>",
        NEXT + 1
    );

    for (what, procedure, named, objects) in [
        (
            "a form",
            "/Fm Do",
            format!("/XObject << /Fm {NEXT} 0 R >>"),
            vec![stream(&form, words)],
        ),
        (
            "a form in a form",
            "q .75 0 0 .75 0 5 cm /Fm Do Q",
            format!("/XObject << /Fm {NEXT} 0 R >>"),
            vec![
                stream(&outer.replace(FACE, ""), "0 -20 700 5 re f /In Do"),
                stream(&form, words),
            ],
        ),
        (
            "the group of a mask",
            "/Masked gs 0 -20 700 120 re f",
            format!("/ExtGState << /Masked {of_mask} >>"),
            vec![stream(&group, &format!("1 g {words}"))],
        ),
        (
            "the cell of a pattern",
            "/Pattern cs /Words scn 0 -20 700 120 re f",
            format!("/Pattern << /Words {NEXT} 0 R >>"),
            vec![stream(&cell, words)],
        ),
        (
            "a glyph of another font",
            "BT /T4 100 Tf (b) Tj ET",
            format!("/Font << /T4 {NEXT} 0 R >>"),
            vec![
                another.clone().into_bytes(),
                stream(
                    "",
                    &format!("100 0 d0 1 0 0 1 0 0 cm {}", words.replace("100", "75")),
                ),
            ],
        ),
    ] {
        let of_font = format!("/Resources << {named} >>");
        let procedure = format!("100 0 d0 {procedure}");
        let objects = [font(&procedure, &of_font), objects].concat();
        cut(what, &document(&[(&both, &names)], &objects), 1);

        // Where the page draws it too, that has it as it was.
        let has_a_form = named.starts_with("/XObject");
        if has_a_form {
            let content = format!("{both} q .1 0 0 .1 20 100 cm /Fm Do Q");
            let entries = names.replacen("<<", &format!("<< {named}"), 1);
            let file = document(&[(&content, &entries)], &objects);
            let (after, report) = redacted(what, &file, &[AREA], &RedactionOptions::default());
            assert_eq!((report.glyphs, report.warnings.len()), (1, 0), "{what}");
            assert_eq!(streams(&after).matches("HIDDEN").count(), 1, "{what}");
            assert_eq!(differing(&opened(&file), &after, AREA).1, 0, "{what}");
        }

        let file = document(&[(&shows(COVERED), &names)], &objects);
        let (after, report) = redacted(what, &file, &[AREA], &RedactionOptions::default());
        let left = streams(&after);
        assert!(
            !left.contains("HIDDEN") && !left.contains(" re f"),
            "{what}: {left}"
        );
        assert_eq!((report.glyphs, report.warnings.len()), (1, 0), "{what}");
    }

    // An image is drawn where the glyph is shown yet, and goes with the last that shows it.
    let named = format!("/Resources << /XObject << /Im {NEXT} 0 R >> >>");
    let objects = [
        font("100 0 d0 q 600 0 0 90 0 0 cm /Im Do Q", &named),
        vec![raw_stream(image, b"HIDDEN")],
    ]
    .concat();
    for (what, content, stays) in [("both", &both, true), ("one", &shows(COVERED), false)] {
        let file = document(&[(content, &names)], &objects);
        let (after, report) = redacted(what, &file, &[AREA], &RedactionOptions::default());
        assert_eq!((report.glyphs, report.warnings.len()), (1, 0), "{what}");
        assert_eq!(streams(&after).contains("HIDDEN"), stays, "{what}");
        assert_eq!(differing(&opened(&file), &after, AREA).1, 0, "{what}");
        // Where images are asked to stay it does, though the glyph goes.
        let keeps = RedactionOptions {
            images: ImageMode::Keep,
            ..RedactionOptions::default()
        };
        let (after, report) = redacted(what, &file, &[AREA], &keeps);
        assert_eq!((report.glyphs, report.warnings.len()), (1, 0), "{what}");
        assert!(streams(&after).contains("HIDDEN"), "{what}");
    }
}
