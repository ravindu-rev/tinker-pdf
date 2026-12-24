//! ED-36f: the words that a page has and nobody sees, taken out of it.
//!
//! Every fixture shows its words in a face it embeds, so that a word that moved, went or
//! came is seen on the page in every build.

use tinker_pdf::redact::{
    self, ImageMode, LineArtMode, Redaction, RedactionOptions, RedactionReport, RedactionWarning,
    Residue, TextMode,
};
use tinker_pdf::{Document, WriteOptions};

mod redact_support;
mod render_support;
mod written_support;
use redact_support::{differing, form, redacted, sheet, streams};
use render_support::{curvy_font_objects, raw_stream};
use written_support::{rewritten, Handed};

/// What takes the invisible text out of a page and nothing else.
const INVISIBLE: RedactionOptions = RedactionOptions {
    text: TextMode::Invisible,
    images: ImageMode::Keep,
    line_art: LineArtMode::Keep,
    leave: Residue::NONE,
};

const PAGE: [f64; 4] = [0.0, 0.0, 200.0, 200.0];

/// The first object after those of the face, `/F0`.
const NEXT: u32 = 8;

const FACE: &str = "/Resources << /Font << /F0 5 0 R >> >>";

/// One text object with words that are seen and words that are not, one after the other and
/// shown by every operator there is, with 41 glyphs that nobody sees.
const MIXED: &str = "BT /F0 12 Tf 14 TL 20 150 Td (shown) Tj 3 Tr (HIDDENA) Tj 0 Tr \
     [(ag) -120 (ain)] TJ 3 Tr [(HIDDENB) 30 (HIDDENC)] TJ 0 Tr (after) Tj 3 Tr (HIDDEND) ' \
     0 Tr (below) Tj 3 Tr 2 1 (HIDDEN) \" 0 Tr (spaced out) Tj 1 Tr T* (outline) Tj 3 Tr \
     (HIDDENE) Tj 0 Tr (last) Tj ET";

const SHOWN: [&str; 8] = [
    "(shown)",
    "(ag)",
    "(ain)",
    "(after)",
    "(below)",
    "(spaced out)",
    "(outline)",
    "(last)",
];

/// `file` with the invisible text gone from all of its first page, held as a save of it.
#[track_caller]
fn unseen(what: &str, file: &[u8]) -> (Document, RedactionReport) {
    let mut editor = Document::open(file).expect("the fixture opens").editor();
    let report = redact::apply_with(&mut editor, 0, &[Redaction::everywhere()], &INVISIBLE);
    let saved = editor.save(&WriteOptions::default());
    let handed = Handed::from(saved).with_copies(editor.copies());
    let document = rewritten(what, file, handed);
    (document, report.expect("the page is there"))
}

/// **Only invisible text goes**: of the text that is shown in one text object with it, in
/// the page and in everything a page draws, exactly what can be seen stays, and the page
/// looks as it did.
#[test]
fn only_invisible_text_goes() {
    let cell = "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 200 200] \
                /XStep 200 /YStep 200";
    let names = format!(
        "/Resources << /Font << /F0 5 0 R >> /XObject << /Fm {NEXT} 0 R >> \
         /Pattern << /Pt {NEXT} 0 R >> \
         /ExtGState << /G << /SMask << /S /Luminosity /G {NEXT} 0 R >> >> >> >>"
    );
    let group = format!("{FACE} /Group << /S /Transparency /CS /DeviceGray >>");
    let stamp = format!(
        "<< /Type /Annot /Subtype /Stamp /F 4 /Rect [0 0 200 200] /AP << /N {} 0 R >> >>",
        NEXT + 1
    );
    let annotated = format!("{names} /Annots [{NEXT} 0 R]");
    for (what, content, entries, objects) in [
        ("the page", MIXED, &names, vec![]),
        ("a form", "/Fm Do", &names, vec![form(MIXED, FACE)]),
        (
            "a cell",
            "/Pattern cs /Pt scn 0 0 200 200 re f",
            &names,
            vec![raw_stream(&format!("{cell} {FACE}"), MIXED.as_bytes())],
        ),
        (
            "the group of a mask",
            "/G gs 0 0 200 200 re f",
            &names,
            vec![form(&format!("1 g {MIXED}"), &group)],
        ),
        (
            "an appearance",
            "",
            &annotated,
            vec![stamp.into_bytes(), form(MIXED, FACE)],
        ),
    ] {
        let objects = [curvy_font_objects(), objects].concat();
        let file = sheet(content, entries, &objects);
        let before = Document::open(file.clone()).expect("it opens");
        assert_eq!(streams(&before).matches("HIDDEN").count(), 6, "{what}");
        let empty = Document::open(sheet("", "", &[])).expect("it opens");
        assert!(
            differing(&before, &empty, PAGE).0 > 500,
            "{what}: it is seen"
        );

        let (after, report) = unseen(what, &file);
        let left = streams(&after);
        assert!(!left.contains("HIDDEN"), "{what}: {left}");
        for shown in SHOWN {
            assert_eq!(left.matches(shown).count(), 1, "{what}: {shown}");
        }
        assert_eq!(differing(&before, &after, PAGE), (0, 0), "{what}");
        let took = RedactionReport {
            operations: 5,
            glyphs: 41,
            ..RedactionReport::default()
        };
        assert_eq!(report, took, "{what}");
        let text = |document: &Document| document.page(0).expect("a page").text().plain_text();
        assert!(!text(&after).contains("HIDDEN"), "{what}");
        if what == "the page" {
            let seen = text(&before).replace("HIDDEN", "");
            let letters = |text: &str| -> String {
                let letters = text.chars().filter(|letter| letter.is_ascii_lowercase());
                letters.collect()
            };
            assert_eq!(letters(&text(&after)), letters(&seen));
        }
    }
}

/// The mode is the state's that the words are shown in, wherever that was set: around the
/// text object, before a `q`, and before the form that shows them, which is one thing under
/// each of two modes.
#[test]
fn a_word_is_as_invisible_as_the_state_it_is_shown_in() {
    let words = "BT /F0 12 Tf 20 100 Td (word) Tj ET";
    let entries = format!("/Resources << /Font << /F0 5 0 R >> /XObject << /Fm {NEXT} 0 R >> >>");
    for (content, of_form, left, glyphs) in [
        (format!("3 Tr {words}"), "", 0, 4),
        (format!("q 3 Tr Q {words}"), "", 1, 0),
        (format!("3 Tr q {words} Q"), "", 0, 4),
        (format!("3 Tr q 0 Tr {words} Q {words}"), "", 1, 4),
        // 9.3.6 has no such mode, and one that is not there is the first.
        (format!("3 Tr 9 Tr {words}"), "", 1, 0),
        (format!("3.9 Tr {words}"), "", 0, 4),
        (format!("3 Tr (x) Tr {words}"), "", 0, 4),
        ("/Fm Do".to_string(), words, 1, 0),
        ("3 Tr /Fm Do".to_string(), words, 0, 4),
        ("q 3 Tr /Fm Do Q /Fm Do".to_string(), words, 1, 4),
        ("/Fm Do 3 Tr /Fm Do".to_string(), words, 1, 4),
    ] {
        let mut objects = curvy_font_objects();
        objects.push(form(of_form, FACE));
        let file = sheet(&content, &entries, &objects);
        let what = format!("{content} | {of_form}");
        let before = Document::open(file.clone()).expect("it opens");
        let (after, report) = unseen(&what, &file);
        assert_eq!(streams(&after).matches("(word)").count(), left, "{what}");
        assert_eq!(
            (report.glyphs, report.warnings.len()),
            (glyphs, 0),
            "{what}"
        );
        assert_eq!(differing(&before, &after, PAGE), (0, 0), "{what}");
    }
}

/// Inside rectangles only what is under them goes, and only the invisible of that. What the
/// other modes say of images and paths is theirs.
#[test]
fn the_invisible_text_of_a_rectangle_goes_alone() {
    let content = "BT /F0 12 Tf 20 100 Td (seen) Tj 3 Tr (under) Tj 0 -40 Td (beside) Tj ET \
                   30.31007 95 20 20 re f";
    let file = sheet(content, FACE, &curvy_font_objects());
    let area = [10.0, 90.0, 190.0, 120.0];
    for (line_art, path) in [(LineArtMode::Keep, true), (LineArtMode::Covered, false)] {
        let options = RedactionOptions {
            line_art,
            ..INVISIBLE
        };
        let (after, report) = redacted("a rectangle", &file, &[area], &options);
        let left = streams(&after);
        let is_left = ["(seen)", "(under)", "(beside)", "31007"].map(|what| left.contains(what));
        assert_eq!(is_left, [true, false, true, path], "{line_art:?}");
        assert_eq!((report.glyphs, report.paths), (5, usize::from(!path)));
        assert_eq!(report.warnings, Vec::new());
    }
}

/// What cannot be placed is under a rectangle that has no end all the same, and goes with
/// it; under another it stays and is named, where it is not seen. A Type 3 glyph is seen in
/// every mode, and stays.
#[test]
fn what_has_no_place_goes_from_the_whole_page() {
    let huge = format!("1{} 0 0 1 20 100 Tm", "0".repeat(300));
    let type3 = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 10 10] /FontMatrix [.1 0 0 .1 0 0] \
                 /CharProcs << /a 9 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 \
                 /LastChar 97 /Widths [10] /Resources << >> >>";
    let entries = format!("/Resources << /Font << /F0 5 0 R /T3 {NEXT} 0 R >> >>");
    let area = [10.0, 90.0, 190.0, 120.0];
    let unknown = RedactionWarning::UnknownFont {
        font: b"None".to_vec(),
        bytes: 5,
    };
    let nowhere = RedactionWarning::UnmeasurableFrame {
        font: b"F0".to_vec(),
        bytes: 5,
    };
    for (shows, named) in [
        ("/None 12 Tf 20 100 Td".to_string(), unknown),
        (format!("/F0 1{} Tf {huge}", "0".repeat(300)), nowhere),
    ] {
        let content = format!("BT 3 Tr {shows} (words) Tj ET BT 0 Tr {shows} (other) Tj ET");
        let mut objects = curvy_font_objects();
        objects.extend([
            type3.as_bytes().to_vec(),
            raw_stream("", b"10 0 d0 0 0 9 9 re f"),
        ]);
        let file = sheet(&content, &entries, &objects);
        let (after, report) = unseen(&shows, &file);
        let is_left = |document: &Document| {
            let left = streams(document);
            ["(words)", "(other)"].map(|what| left.contains(what))
        };
        assert_eq!(is_left(&after), [false, true], "{shows}");
        assert_eq!((report.glyphs, report.warnings), (5, Vec::new()), "{shows}");
        let (after, report) = redacted(&shows, &file, &[area], &INVISIBLE);
        assert_eq!(is_left(&after), [true, true], "{shows}");
        assert_eq!(
            (report.glyphs, report.warnings),
            (0, vec![named]),
            "{shows}"
        );
    }

    let mut objects = curvy_font_objects();
    objects.extend([
        type3.as_bytes().to_vec(),
        raw_stream("", b"10 0 d0 0 0 9 9 re f"),
    ]);
    let content = "BT 3 Tr /T3 30 Tf 20 100 Td (aaa) Tj /F0 12 Tf (words) Tj ET";
    let file = sheet(content, &entries, &objects);
    let before = Document::open(file.clone()).expect("it opens");
    let (after, report) = unseen("a Type 3 font", &file);
    let left = streams(&after);
    assert!(
        left.contains("(aaa)") && !left.contains("(words)"),
        "{left}"
    );
    assert_eq!(report.glyphs, 5);
    assert_eq!(differing(&before, &after, PAGE), (0, 0));
}

/// **All there is stands under a rectangle that has no end**, seen or not, and what stands
/// nowhere with it. It goes by the modes that are asked for, and nothing is named, for nothing
/// had to be measured.
#[test]
fn a_rectangle_without_an_end_is_over_all_there_is() {
    let huge = format!("1{}", "0".repeat(300));
    let words = format!(
        "q 9 9 1 1 re W n (unknown) Tj BT /None 12 Tf 20 100 Td (WORDA) Tj ET \
         BT /F0 {huge} Tf {huge} 0 0 1 20 100 Tm (WORDB) Tj ET \
         BT /F0 12 Tf 20 100 Td (WORDC) Tj ET \
         BI /W 1 /H 1 /BPC 8 /CS /G ID x EI q .7 .7 -.7 .7 0 0 cm /Im Do Q Q"
    );
    let paths = format!(
        "5 5 l 31.007 9 l S 0 0 m {huge} 31.007 l S 0 0 m 31.007 31.007 l n \
         q 0 0 0 0 re W n 0 0 m 31.007 31.007 l S Q /Sh sh"
    );
    let names = format!(
        "/Resources << /Font << /F0 5 0 R >> /Shading << /Sh << /ShadingType 2 \
         /ColorSpace /DeviceGray /Coords [0 0 9 9] /Function << /FunctionType 2 /Domain [0 1] \
         /N 1 >> >> >> /XObject << /Im {NEXT} 0 R >> >>"
    );
    let image = "/Type /XObject /Subtype /Image /Width 2 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace /DeviceGray";
    let cell = "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] \
                /XStep 9 /YStep 9";
    let own = format!(
        "/Resources << /XObject << /Fm {} 0 R >> /Pattern << /Pt {} 0 R >> >>",
        NEXT + 1,
        NEXT + 2
    );
    let page = "/Fm Do /Pattern cs /Pt scn 0 0 200 200 re f";
    let mut objects = curvy_font_objects();
    objects.extend([
        raw_stream(image, b"IM"),
        form(&format!("{words} {paths}"), &names),
        raw_stream(&format!("{cell} {names}"), words.as_bytes()),
    ]);
    let file = sheet(page, &own, &objects);
    for (images, line_art) in [
        (ImageMode::Remove, LineArtMode::Covered),
        (ImageMode::Blank, LineArtMode::Touched),
    ] {
        let options = RedactionOptions {
            images,
            line_art,
            ..RedactionOptions::default()
        };
        let what = format!("{images:?} {line_art:?}");
        let mut editor = Document::open(file.clone()).expect("it opens").editor();
        let report = redact::apply_with(&mut editor, 0, &[Redaction::everywhere()], &options);
        let saved = editor.save(&WriteOptions::default());
        let handed = Handed::from(saved).with_copies(editor.copies());
        let left = streams(&rewritten(&what, &file, handed));
        for gone in ["WORD", "unknown", "31.007", "sh\n", "IM", "ID x"] {
            assert!(!left.contains(gone), "{what}: {gone} in {left}");
        }
        let report = report.expect("the page is there");
        assert_eq!(report.warnings, Vec::new(), "{what}");
        // The one that is painted with the pattern, and the shading.
        assert_eq!((report.glyphs, report.paths), (2 * 22, 1 + 4 + 1), "{what}");
    }
}
