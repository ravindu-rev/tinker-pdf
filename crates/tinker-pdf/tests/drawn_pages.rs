//! Drawing on the pages of an opened document with a builder of its own
//! (`docs/features/editing.md`, *Drawing on a page*).
//!
//! What is drawn is compared with the same calls made on a new page as large
//! as the old one is shown, whatever box and turn the old one has: that is
//! where `Stamps` says it stands.

use tinker_pdf::typeset::{SetText, TextFont, TextStyle};
use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, Artwork, DeviceSpace, Document,
    DocumentBuilder, ExtGState, ImageData, ObjRef, Object, PageBuilder, RenderOptions, SaveRefusal,
    StampPlacement, Stamps, WriteMode, WriteOptions,
};

mod pdfa_support;
#[path = "../../tinker-pdf-cos/tests/removed_support/mod.rs"]
mod removed_support;
mod render_support;
use render_support::{ink, naming_again, pixel, same_picture};
mod written_support;
use written_support::{authored, rewritten};

/// A committed face, whole.
fn face() -> TextFont {
    let path = "../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf";
    let path = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
    TextFont::new(std::fs::read(path).expect("a committed face")).expect("a face")
}

/// Page `index` at one pixel a point.
fn drawn(document: &Document, index: u32) -> tinker_pdf::Bitmap {
    let page = document.page(index).expect("the page");
    page.render(&RenderOptions::default())
}

/// `count` pages of `width` by `height`, each saying its number.
fn numbered(label: &str, count: u32, width: f64, height: f64) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F", b"Helvetica");
    for page in 0..count {
        builder.add_page(width, height, |drawn| {
            drawn.text(b"F", 12.0, 10.0, 10.0, &format!("Page {page}"));
        });
    }
    authored(label, builder.finish())
}

/// Something no turn and no mirror of it looks like: a corner, a path, an
/// image, and a line of text.
fn sign(builder: &mut DocumentBuilder, page: &mut PageBuilder, font: &TextFont) {
    page.fill_rect(0.0, 0.0, 16.0, 8.0, 0.5);
    page.raw(b"q 0.8 0.1 0.1 RG 3 w 20 12 m 60 12 l 60 40 l S Q\n");
    page.image(b"Dots", 70.0, 4.0, 24.0, 12.0);
    let style = TextStyle::new(font, 14.0);
    let line = builder.set_text(page, &style, 20.0, 50.0, "Seen & signed");
    assert!(line.is_some());
}

fn dots(builder: &mut DocumentBuilder) {
    let samples = [
        [255, 0, 0],
        [0, 160, 0],
        [0, 0, 255],
        [0, 0, 0],
        [255, 200, 0],
        [90, 90, 90],
    ];
    let dots = ImageData::Rgb8 {
        width: 3,
        height: 2,
        data: &samples.concat(),
    };
    assert!(builder.add_image(b"Dots", &dots));
}

/// The objects of `document` whose dictionary has `/key /value`.
fn with(document: &Document, key: &[u8], value: &[u8]) -> usize {
    let cos = document.cos();
    let (key, value) = (cos.intern(key), Object::Name(cos.intern(value)));
    (1..=cos.max_object_number())
        .filter_map(|number| cos.get(ObjRef::new(number, 0)).ok())
        .filter(|object| object.as_dict().and_then(|dict| dict.get(key)) == Some(&value))
        .count()
}

/// The operators page `index` runs.
fn content(document: &Document, index: u32) -> String {
    let cos = document.cos();
    let page = tinker_pdf_cos::pages::at(cos, index).expect("the page");
    String::from_utf8_lossy(&tinker_pdf_cos::pages::content_bytes(cos, &page)).into_owned()
}

#[test]
fn what_is_drawn_stands_where_the_page_is_shown() {
    let font = face();
    let (width, height) = (120.0, 80.0);
    let mut twin = DocumentBuilder::new();
    dots(&mut twin);
    let mut page = twin.begin_page(width, height);
    sign(&mut twin, &mut page, &font);
    twin.push_page(page);
    let twin = authored("a new page signed", twin.finish());
    assert!(ink(&drawn(&twin, 0)) > 0);

    for turn in [0, 90, 180, 270] {
        for (x, y) in [(0.0, 0.0), (12.0, 30.0)] {
            let (across, up) = match turn {
                90 | 270 => (height, width),
                _ => (width, height),
            };
            let mut blank = DocumentBuilder::new();
            blank.add_page(across + 40.0, up + 40.0, |_| {});
            let blank = authored("a blank page", blank.finish());
            let mut editor = blank.editor();
            assert!(editor.set_crop_box(0, x, y, x + across, y + up));
            assert!(editor.rotate_page(0, turn));
            let mut stamps = Stamps::new(&editor).expect("it reads");
            assert_eq!(stamps.page_size(0), Some((width, height)));
            dots(stamps.builder());
            assert!(stamps.draw(0, StampPlacement::Over, |builder, page| {
                sign(builder, page, &font);
            }));
            assert!(stamps.apply(&mut editor));
            let what = format!("a page turned by {turn}, cropped from {x} {y}");
            let input = blank.cos().bytes().to_vec();
            let signed = rewritten(&what, input, editor.save(&WriteOptions::default()));
            same_picture(drawn(&signed, 0), drawn(&twin, 0), &what);
            let text = signed.page(0).expect("the page").text().plain_text();
            assert_eq!(text.trim(), "Seen & signed", "{what}");
        }
    }
}

/// Every page's drawing brings nothing another has brought, and two alike
/// are one form.
/// **Pages in hand are drawn as a function draws them**: what a builder made for the document
/// has on its pages is the same file, byte for byte, as the same calls made of `Stamps::draw`.
#[test]
fn pages_in_hand_are_drawn_as_a_function_draws_them() {
    let font = face();
    let document = numbered("two pages", 2, 120.0, 80.0);
    let places = [
        (1, StampPlacement::Over),
        (0, StampPlacement::Under),
        (1, StampPlacement::Under),
    ];

    let mut by_function = document.editor();
    let mut stamps = Stamps::new(&by_function).expect("it reads");
    dots(stamps.builder());
    for (index, placement) in places {
        assert!(stamps.draw(index, placement, |builder, page| sign(builder, page, &font)));
    }
    assert!(stamps.apply(&mut by_function));

    let mut in_hand = document.editor();
    let mut builder = Stamps::builder_for(&in_hand).expect("it reads");
    dots(&mut builder);
    for _ in places {
        let mut page = builder.begin_page(120.0, 80.0);
        sign(&mut builder, &mut page, &font);
        builder.push_page(page);
    }
    let stamps = Stamps::of_builder(&in_hand, builder, &places).expect("it reads");
    assert!(stamps.expect("a page for each place").apply(&mut in_hand));

    let [ours, theirs] = [in_hand, by_function].map(|editor| editor.save(&WriteOptions::default()));
    assert!(ours == theirs, "another file");
    let input = document.cos().bytes().to_vec();
    let signed = rewritten("pages in hand", input, ours);
    assert!(ink(&drawn(&signed, 0)) > ink(&drawn(&document, 0)));

    // A place for each page, and a page of the document for each place.
    let editor = document.editor();
    for places in [&places[..0], &[(2, StampPlacement::Over)]] {
        let mut builder = Stamps::builder_for(&editor).expect("it reads");
        builder.add_page(120.0, 80.0, |_| {});
        let stamps = Stamps::of_builder(&editor, builder, places).expect("it reads");
        assert!(stamps.is_none(), "{places:?}");
    }
}

#[test]
fn what_drawings_share_is_brought_once() {
    let font = face();
    let document = numbered("four pages", 4, 200.0, 100.0);
    let mut editor = document.editor();
    let mut stamps = Stamps::new(&editor).expect("it reads");
    dots(stamps.builder());
    for page in 0..4 {
        let line = if page < 3 { "Alike" } else { "Unlike" };
        assert!(stamps.draw(page, StampPlacement::Over, |builder, page| {
            page.image(b"Dots", 150.0, 10.0, 30.0, 20.0);
            let style = TextStyle::new(&font, 12.0);
            assert!(builder.set_text(page, &style, 20.0, 80.0, line).is_some());
        }));
    }
    assert!(stamps.apply(&mut editor));
    // The document's own bytes stay where they are, and what is added is the
    // drawings and the pages that draw them.
    let input = document.cos().bytes().to_vec();
    let incremental = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let output = editor.save(&incremental);
    assert!(output.starts_with(&input));
    let signed = rewritten("four pages drawn on", input, output);
    assert_eq!(with(&signed, b"Subtype", b"Form"), 2);
    assert_eq!(with(&signed, b"Subtype", b"Image"), 1);
    assert_eq!(with(&signed, b"Type", b"FontDescriptor"), 1);
    for page in 0..4 {
        let text = signed.page(page).expect("the page").text().plain_text();
        let line = if page < 3 { "Alike" } else { "Unlike" };
        assert!(text.contains(&format!("Page {page}")), "{text}");
        assert!(text.contains(line), "{text}");
    }
}

/// Over the page and under it, and one drawing over another, each where the
/// order they were drawn in puts it.
#[test]
fn drawings_are_laid_in_the_order_they_were_drawn() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(50.0, 10.0, |page| page.raw(b"0 1 0 rg 10 0 30 10 re f"));
    let document = authored("a green bar", builder.finish());
    let mut editor = document.editor();
    let mut stamps = Stamps::new(&editor).expect("it reads");
    for (placement, operators) in [
        (StampPlacement::Under, &b"0 0 1 rg 0 0 50 10 re f"[..]),
        (StampPlacement::Over, b"1 0 0 rg 20 0 20 10 re f"),
        (StampPlacement::Under, b"0 1 1 rg 0 0 50 10 re f"),
        (StampPlacement::Over, b"1 1 0 rg 30 0 20 10 re f"),
    ] {
        assert!(stamps.draw(0, placement, |_, page| page.raw(operators)));
    }
    assert!(stamps.apply(&mut editor));
    let input = document.cos().bytes().to_vec();
    let drawn_on = rewritten(
        "a bar drawn on",
        input,
        editor.save(&WriteOptions::default()),
    );
    let bitmap = drawn(&drawn_on, 0);
    let expected = [
        (5, (0, 0, 255), "blue is under the page and over cyan"),
        (15, (0, 255, 0), "the page"),
        (25, (255, 0, 0), "red is over the page"),
        (45, (255, 255, 0), "yellow is over red"),
    ];
    for (x, colour, what) in expected {
        assert_eq!(pixel(&bitmap, x, 5), colour, "{what}");
    }
}

/// 14.8.2.2: in a document whose content is marked, what is drawn on a page
/// is an artifact; in any other it is content like the rest.
#[test]
fn what_is_drawn_on_a_marked_document_is_an_artifact() {
    for tagged in [false, true] {
        let mut builder = DocumentBuilder::new();
        builder.add_page(60.0, 60.0, |page| match tagged {
            true => page.tagged(b"P", |page| page.fill_rect(10.0, 10.0, 20.0, 20.0, 0.0)),
            false => page.fill_rect(10.0, 10.0, 20.0, 20.0, 0.0),
        });
        let document = authored("a page to draw on", builder.finish());
        let mut editor = document.editor();
        let mut stamps = Stamps::new(&editor).expect("it reads");
        assert!(stamps.draw(0, StampPlacement::Over, |_, page| {
            page.fill_rect(40.0, 40.0, 10.0, 10.0, 0.5);
        }));
        assert!(stamps.apply(&mut editor));
        let input = document.cos().bytes().to_vec();
        let output = editor.save(&WriteOptions::default());
        let drawn_on = rewritten("a page drawn on", input, output);
        let content = content(&drawn_on, 0);
        assert_eq!(
            content.contains("/Artifact BMC\n/Stamp0 Do\nEMC"),
            tagged,
            "{content}"
        );
        assert!(content.contains("/Stamp0 Do"), "{content}");
    }
}

/// A document that claims to be PDF/A is drawn on under its claim.
#[test]
fn a_document_that_claims_to_be_archival_stays_what_it_claims() {
    let font = face();
    let archival = |part| ArchivalProfile {
        part,
        level: Some(ArchivalLevel::B),
        destination_profile: pdfa_support::srgb_like(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "Custom".to_owned(),
        language: None,
    };
    for part in [ArchivalPart::One, ArchivalPart::Two] {
        let mut builder = DocumentBuilder::archival(archival(part));
        builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 1 rg 9 9 9 9 re f"));
        let made = builder.finish_archival().expect("nothing is refused");
        let document = authored("an archival page", made);
        let conforms = |document: &Document| {
            let verdict = document.validate_pdfa();
            assert!(verdict.findings.is_empty(), "{:?}", verdict.findings);
        };
        conforms(&document);

        let mut editor = document.editor();
        let mut stamps = Stamps::new(&editor).expect("it reads");
        assert!(stamps.draw(0, StampPlacement::Over, |builder, page| {
            page.raw(b"1 0 0 rg 20 20 9 9 re f");
            let style = TextStyle::new(&font, 12.0);
            assert!(builder.set_text(page, &style, 20.0, 60.0, "Kept").is_some());
        }));
        assert!(stamps.builder().refusals().is_empty());
        assert!(stamps.apply(&mut editor));
        let input = document.cos().bytes().to_vec();
        let output = editor.save(&WriteOptions::default());
        conforms(&rewritten("an archival page drawn on", input, output));

        // What the part forbids is refused as the builder refuses it.
        let mut stamps = Stamps::new(&document.editor()).expect("it reads");
        let builder = stamps.builder();
        assert!(!builder.add_base_font(b"F", b"Helvetica"));
        let half = ExtGState {
            fill_alpha: Some(0.5),
            ..ExtGState::default()
        };
        assert_eq!(
            builder.add_ext_gstate(b"Half", &half),
            part != ArchivalPart::One
        );
        let refused = builder.refusals().iter();
        let refused = refused.filter(|refusal| match refusal {
            ArchivalRefusal::UnembeddedFont { .. } => true,
            ArchivalRefusal::Transparency { .. } => part == ArchivalPart::One,
            _ => false,
        });
        let expected = if part == ArchivalPart::One { 2 } else { 1 };
        assert_eq!(refused.count(), expected, "{:?}", builder.refusals());
    }
}

/// A drawing is on the page it was drawn on, wherever that page has gone, and
/// nowhere once it is gone.
#[test]
fn a_drawing_goes_with_its_page() {
    let document = numbered("three pages", 3, 100.0, 50.0);
    let mut editor = document.editor();
    let mut stamps = Stamps::new(&editor).expect("it reads");
    for page in 0..3u8 {
        assert!(
            stamps.draw(u32::from(page), StampPlacement::Over, |_, drawn| {
                drawn.fill_rect(f64::from(page) * 20.0, 30.0, 10.0, 10.0, 0.0);
            })
        );
    }
    assert!(!stamps.draw(3, StampPlacement::Over, |_, _| panic!("no such page")));
    assert_eq!(stamps.page_size(3), None);
    assert!(editor.move_page(0, 2));
    assert!(editor.delete_page(0));
    assert!(!stamps.apply(&mut editor), "page 1 is gone");
    let input = document.cos().bytes().to_vec();
    let output = editor.save(&WriteOptions::default());
    let drawn_on = rewritten("two pages of three", input, output);
    removed_support::none_is_left("two pages of three", drawn_on.cos());
    assert_eq!(drawn_on.page_count(), 2);
    for (index, page) in [(0, 2u8), (1, 0)] {
        let text = drawn_on.page(index).expect("the page").text().plain_text();
        assert_eq!(text.trim(), format!("Page {page}"));
        let bitmap = drawn(&drawn_on, index);
        for other in 0..3u8 {
            let expected = if other == page {
                (0, 0, 0)
            } else {
                (255, 255, 255)
            };
            let at = u32::from(other) * 20 + 5;
            assert_eq!(pixel(&bitmap, at, 15), expected, "{page} at {other}");
        }
    }

    // Nothing drawn is nothing changed.
    let mut editor = document.editor();
    let stamps = Stamps::new(&editor).expect("it reads");
    assert!(stamps.apply(&mut editor));
    assert!(!editor.is_dirty());
}

/// What is drawn on a page the document names at several places is at the one
/// it was drawn on, wherever in the document that is by now.
#[test]
fn a_drawing_is_at_one_place_of_a_page_at_several() {
    let document = naming_again(&numbered("two pages", 2, 100.0, 50.0), &[0, 1, 0, 0]);
    let mut editor = document.editor();
    let mut stamps = Stamps::new(&editor).expect("it reads");
    for place in [0u8, 1, 3] {
        assert!(
            stamps.draw(u32::from(place), StampPlacement::Over, |_, drawn| {
                drawn.fill_rect(f64::from(place) * 20.0, 30.0, 10.0, 10.0, 0.0);
            })
        );
    }
    assert!(editor.move_page(1, 3));
    assert!(stamps.apply(&mut editor));
    let input = document.cos().bytes().to_vec();
    let output = editor.save(&WriteOptions::default());
    let drawn_on = rewritten("four pages", input, output);
    for (index, page, place) in [
        (0, 0, Some(0u8)),
        (1, 0, None),
        (2, 0, Some(3)),
        (3, 1, Some(1)),
    ] {
        let text = drawn_on.page(index).expect("the page").text().plain_text();
        assert_eq!(text.trim(), format!("Page {page}"));
        let bitmap = drawn(&drawn_on, index);
        for other in 0..4u8 {
            let expected = match place == Some(other) {
                true => (0, 0, 0),
                false => (255, 255, 255),
            };
            let at = u32::from(other) * 20 + 5;
            assert_eq!(pixel(&bitmap, at, 15), expected, "{index} at {other}");
        }
    }
}

/// A page of an encrypted document that is drawn here is its plaintext, and the
/// editor knows it as it knows of a page it imports.
#[test]
fn a_page_drawn_of_an_encrypted_document_is_known_for_it() {
    let sealed = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/encrypted-aes256.pdf"
    );
    let sealed = Document::open(std::fs::read(sealed).expect("the fixture")).expect("it opens");
    sealed.authenticate("open-sesame").expect("its password");
    let clear = numbered("a page for a letterhead", 1, 100.0, 50.0);
    for (source, refused) in [(&clear, None), (&sealed, Some(SaveRefusal::WouldDecrypt))] {
        let artwork = Artwork::page(source, 0).expect("a page");
        let mut editor = clear.editor();
        let mut stamps = Stamps::new(&editor).expect("it reads");
        assert!(artwork.add_to(stamps.builder(), b"Letterhead"));
        assert!(stamps.draw(0, StampPlacement::Under, |_, page| {
            page.image(b"Letterhead", 0.0, 0.0, 100.0, 50.0);
        }));
        assert!(stamps.apply(&mut editor));
        let answer = editor.check_save(&WriteOptions::default());
        assert_eq!(answer.err(), refused);
    }
}
