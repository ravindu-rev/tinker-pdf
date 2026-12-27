//! Pages from annotated content text (`docs/features/creation.md`, *Pages from
//! text*): what the directives say of a page, held to the page as the document
//! has it, and every slip a text can have, held to its line.
//!
//! That a text draws what its content draws through the builder is
//! `crates/tinker-pdf/tests/build_text.rs`'s, which has pictures to compare.

mod written_support;

#[cfg(feature = "cmap-predefined")]
use std::sync::Arc;

#[cfg(feature = "cmap-predefined")]
use tinker_pdf_cos::font::CharacterCollection;
use tinker_pdf_cos::{
    pages, ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, ContentTextError,
    ContentTextProblem, CosDocument, DeviceSpace, Dict, DocumentBuilder, FormXObject, Object,
};
#[cfg(feature = "cmap-predefined")]
use tinker_pdf_cos::{CjkFont, ImageData, ObjRef};

/// The files the texts here name.
fn files(name: &str) -> Result<Vec<u8>, String> {
    let beside = |path: &str| {
        let path = format!("{}/../{path}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&path).map_err(|error| format!("{path}: {error}"))
    };
    match name {
        "Serif.ttf" => beside("tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf"),
        "Mono.ttf" => beside("tinker-pdf-font/data/liberation/LiberationMono-Regular.ttf"),
        "photo.jpg" => beside("tinker-pdf/tests/cbz/source/page3.jpg"),
        "plan.gif" => beside("tinker-pdf-filters/tests/images/gif/pillow-palette-13x7.gif"),
        "words.txt" => Ok(b"no font and no image".to_vec()),
        _ => Err("there is none".to_owned()),
    }
}

/// The document a text makes by itself.
fn made(what: &str, text: &str) -> CosDocument {
    let mut builder = DocumentBuilder::new();
    let pages = builder.add_content_text(text.as_bytes(), files);
    let pages = pages.unwrap_or_else(|error| panic!("{what}: {error}"));
    let bytes = builder.finish();
    written_support::authored(what, &bytes);
    let document = CosDocument::open(bytes).expect("it opens");
    assert_eq!(pages::count(&document) as usize, pages, "{what}");
    document
}

/// Why a text makes none.
fn refused(text: &str) -> ContentTextError {
    let mut builder = DocumentBuilder::new();
    match builder.add_content_text(text.as_bytes(), files) {
        Ok(pages) => panic!("{pages} pages of {text:?}"),
        Err(error) => error,
    }
}

/// Each page's content.
fn contents(document: &CosDocument) -> Vec<String> {
    let pages = pages::collect(document);
    let content = pages.iter().map(|page| {
        let bytes = pages::content_bytes(document, page);
        let text = String::from_utf8(bytes).expect("it is text");
        text.trim_end().to_owned()
    });
    content.collect()
}

/// A page's resources of one category, by their names.
fn resources(document: &CosDocument, page: usize, category: &str) -> Vec<(String, Dict)> {
    let pages = pages::collect(document);
    let resources = pages[page].resources.clone().unwrap_or_default();
    let held = document.resolve_key(&resources, document.intern(category.as_bytes()));
    let held = held.as_dict().cloned().unwrap_or_default();
    let mut named: Vec<_> = held
        .entries()
        .iter()
        .map(|(name, value)| {
            let name = document.name_bytes(*name).expect("a name");
            let object = document.resolve(value);
            let dict = dictionary(&object).expect("a dictionary").clone();
            (String::from_utf8_lossy(&name).into_owned(), dict)
        })
        .collect();
    named.sort_by(|a, b| a.0.cmp(&b.0));
    named
}

/// The dictionary `object` is, or a stream's.
fn dictionary(object: &Object) -> Option<&Dict> {
    match object {
        Object::Stream(stream) => Some(&stream.dict),
        object => object.as_dict(),
    }
}

/// The name `dict` has under `key`.
fn name(document: &CosDocument, dict: &Dict, key: &str) -> String {
    let value = dict.get_name(document.intern(key.as_bytes()));
    let value = value.and_then(|value| document.name_bytes(value));
    let value = value.unwrap_or_default();
    String::from_utf8_lossy(&value).into_owned()
}

/// Each font of a page: its resource name, and its `/BaseFont` without a
/// subset's tag (9.6.4).
fn fonts(document: &CosDocument, page: usize) -> Vec<(String, String)> {
    let fonts = resources(document, page, "Font").into_iter();
    fonts
        .map(|(resource, font)| {
            let base = name(document, &font, "BaseFont");
            let base = base
                .split_once('+')
                .map_or(base.as_str(), |tagged| tagged.1);
            (resource, base.to_owned())
        })
        .collect()
}

fn pairs(of: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = of.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned()));
    owned.collect()
}

/// A page's media box, and its turn.
fn page_box(document: &CosDocument, page: usize) -> ([f64; 4], u16) {
    let page = &pages::collect(document)[page];
    let held = page.media_box;
    ([held.x0, held.y0, held.x1, held.y1], page.rotation)
}

/// How many objects of `document` have the name `value` under `key`.
#[cfg(feature = "cmap-predefined")]
fn count(document: &CosDocument, key: &str, value: &str) -> usize {
    let objects = (1..=document.max_object_number()).filter_map(|number| {
        let object = document.get(ObjRef::new(number, 0)).ok()?;
        dictionary(&object).cloned()
    });
    objects
        .filter(|dict| name(document, dict, key) == value)
        .count()
}

/// The file a text makes is the one the same content makes through the
/// builder, byte for byte.
#[cfg(feature = "cmap-predefined")]
#[test]
fn a_text_makes_the_file_its_twin_does() {
    let content = "\
BT /Body 12 Tf 20 280 Td (Words \\251) Tj /Text.1 9 Tf 0 -20 Td <00240025> Tj
/Plain 9 Tf 0 -20 Td (plain) Tj /Text.0 9 Tf 0 -20 Td <65E5672C> Tj ET
q 100 0 0 80 20 40 cm /Photo Do Q";
    let text = format!(
        "\
%@media 210 20 10 320
%@rotate 270
%@font /Body (Serif.ttf)
%@font /Text.1 (Mono.ttf) /Identity-H
%@font /Plain /Courier
%@cjk /Text.0 /Mincho /Japan1 6 /Serif
%@image /Photo (photo.jpg)
%@page
{content}
"
    );
    let mut builder = DocumentBuilder::new();
    let pages = builder.add_content_text(text.as_bytes(), files);
    assert_eq!(pages, Ok(1));

    // Registered in the order of the names, as the pages of a text are given
    // what they use.
    let held = |file: &str| files(file).expect("the file is there");
    let mut twin = DocumentBuilder::new();
    assert!(twin.add_embedded_font(b"Body", b"LiberationSerif", &held("Serif.ttf")));
    assert!(twin.add_base_font(b"Plain", b"Courier"));
    let collection = CharacterCollection {
        registry: "Adobe".to_owned(),
        ordering: "Japan1".to_owned(),
        supplement: Some(6),
    };
    let mincho = CjkFont::new("Mincho", &collection).expect("a collection there is");
    let given = twin.cjk_font(&mincho.with_serifs());
    assert_eq!(given.as_deref(), Some(&b"Text.0"[..]));
    let mono: Arc<[u8]> = held("Mono.ttf").into();
    let given = twin.text_font(b"LiberationMono", &mono);
    assert_eq!(given.as_deref(), Some(&b"Text.1"[..]));
    assert!(twin.add_image(b"Photo", &ImageData::Jpeg(&held("photo.jpg"))));
    let mut page = twin.begin_page(1.0, 1.0);
    assert!(page.set_media_box(10.0, 20.0, 210.0, 320.0));
    assert!(page.set_rotation(-90));
    page.raw(content.as_bytes());
    twin.push_page(page);

    let (built, twin) = (builder.finish(), twin.finish());
    written_support::authored("a text makes the file its twin does", &built);
    assert!(
        built == twin,
        "{}\n----\n{}",
        String::from_utf8_lossy(&built).escape_debug(),
        String::from_utf8_lossy(&twin).escape_debug()
    );
}

/// What a directive says holds for the whole of its page, wherever on it it
/// stands, and for the pages after, until another says it anew.
#[test]
fn a_directive_holds_until_it_is_said_anew() {
    let text = "\
%@font /F (Serif.ttf)
%@media 200 100 0 0
%@page
BT /F 9 Tf (one) Tj ET
%@page
BT /F 9 Tf (two) Tj /G 9 Tf (two) Tj ET
%@media 0 0 50 60
%@rotate -450
%@font /G /Courier-Bold
%@page
%@font /F /Times-Italic
BT /F 9 Tf (three) Tj ET
%@rotate 0
%@page
%@page
0 0 10 10 re f
";
    let document = made("a directive holds until it is said anew", text);
    let boxes: Vec<_> = (0..5).map(|page| page_box(&document, page)).collect();
    assert_eq!(
        boxes,
        [
            ([0.0, 0.0, 200.0, 100.0], 0),
            ([0.0, 0.0, 50.0, 60.0], 270),
            ([0.0, 0.0, 50.0, 60.0], 0),
            ([0.0, 0.0, 50.0, 60.0], 0),
            ([0.0, 0.0, 50.0, 60.0], 0),
        ]
    );
    let serif = "LiberationSerif";
    assert_eq!(fonts(&document, 0), pairs(&[("F", serif)]));
    let both = pairs(&[("F", serif), ("G", "Courier-Bold")]);
    assert_eq!(fonts(&document, 1), both);
    // A page has the names its content uses, and no others.
    assert_eq!(fonts(&document, 2), pairs(&[("F", "Times-Italic")]));
    assert_eq!(fonts(&document, 3), []);
    assert_eq!(
        contents(&document),
        [
            "BT /F 9 Tf (one) Tj ET",
            "BT /F 9 Tf (two) Tj /G 9 Tf (two) Tj ET",
            "BT /F 9 Tf (three) Tj ET",
            "",
            "0 0 10 10 re f",
        ]
    );
}

/// The first page begins at the first operator where nothing says it does, and
/// then has the whole of the text from its start.
#[test]
fn a_text_may_begin_with_its_first_page() {
    let text = "\u{feff}% a note\n%@media 0 0 9 9\n1 w % wide\n%@page\n2 w";
    let document = made("a text may begin with its first page", text);
    assert_eq!(contents(&document), ["% a note\n\n1 w % wide", "2 w"]);

    // What stands before the first page is on none.
    let text = "% a note\n%@media 0 0 9 9\n%@page\n1 w";
    let document = made("a text may begin before its first page", text);
    assert_eq!(contents(&document), ["1 w"]);
}

/// A directive stands wherever a comment can: between the operands of an
/// operator and in an inline image's dictionary, and not in a string or in an
/// image's data. It is not in the content of the page, and other comments are.
#[test]
fn a_directive_stands_where_a_comment_can() {
    let text = "\
%@media 0 0 90 90 % the paper
BT /F %@font /F /Courier
9 Tf (a %@media 1 2 3
4) Tj ET\r%@image /Unused (plan.gif)\r\n% kept
q 9 0 0 9 0 0 cm BI /W 4 /H 1 %@rotate 90
/BPC 8 /CS /G ID %@p\nEI Q";
    let document = made("a directive stands where a comment can", text);
    assert_eq!(
        contents(&document),
        ["BT /F \n9 Tf (a %@media 1 2 3\n4) Tj ET\r\r\n% kept\n\
          q 9 0 0 9 0 0 cm BI /W 4 /H 1 \n/BPC 8 /CS /G ID %@p\nEI Q"]
    );
    assert_eq!(page_box(&document, 0), ([0.0, 0.0, 90.0, 90.0], 90));
    assert_eq!(fonts(&document, 0), pairs(&[("F", "Courier")]));
}

/// A document has each font and each image once, whatever names it goes by and
/// however many pages show it, and none that no page shows; a text asks for a
/// file once for each way it is used.
#[cfg(feature = "cmap-predefined")]
#[test]
fn a_file_is_in_the_document_once() {
    let text = "\
%@media 0 0 90 90
%@font /A (Serif.ttf)
%@font /B (Serif.ttf)
%@font /C (Serif.ttf) /Identity-H
%@font /D (Serif.ttf) 0 /Identity-H
%@font /E /Helvetica
%@font /F /Helvetica
%@cjk /G /Song /GB1 5
%@cjk /H /Song /GB1 5
%@image /I (photo.jpg)
%@image /J (photo.jpg)
%@image /Unused (plan.gif)
%@font /Unused (Mono.ttf)
%@page
BT /A 9 Tf (a) Tj /B 9 Tf (b) Tj /C 9 Tf <0024> Tj /D 9 Tf <0025> Tj
/E 9 Tf (e) Tj /F 9 Tf (f) Tj /G 9 Tf <4E00> Tj /H 9 Tf <4E8C> Tj ET
q 9 0 0 9 0 0 cm /I Do /J Do Q
%@page
BT /A 9 Tf (c) Tj ET q 9 0 0 9 0 0 cm /J Do Q
";
    let mut asked = Vec::new();
    let mut builder = DocumentBuilder::new();
    let pages = builder.add_content_text(text.as_bytes(), |file| {
        asked.push(file.to_owned());
        files(file)
    });
    assert_eq!(pages, Ok(2));
    let once = [
        "Serif.ttf",
        "Serif.ttf",
        "photo.jpg",
        "plan.gif",
        "Mono.ttf",
    ];
    assert_eq!(asked, once);
    // A second text's fonts are the first's where they are the same.
    assert_eq!(builder.add_content_text(text.as_bytes(), files), Ok(2));
    let bytes = builder.finish();
    written_support::authored("a file is in the document once", &bytes);
    let document = CosDocument::open(bytes).expect("it opens");

    assert_eq!(count(&document, "Subtype", "TrueType"), 1);
    assert_eq!(count(&document, "Subtype", "CIDFontType2"), 1);
    assert_eq!(count(&document, "Subtype", "CIDFontType0"), 1);
    let names = |page, category| {
        let held = resources(&document, page, category).into_iter();
        held.map(|(name, _)| name).collect::<Vec<_>>()
    };
    for page in [0, 2] {
        let all = ["A", "B", "C", "D", "E", "F", "G", "H"];
        assert_eq!(names(page, "Font"), all);
        assert_eq!(names(page, "XObject"), ["I", "J"]);
        assert_eq!(names(page + 1, "Font"), ["A"]);
        assert_eq!(names(page + 1, "XObject"), ["J"]);
    }
}

/// The files beside a text are what a function that fetches them hands over,
/// and one that is not among them is a file the caller cannot give.
#[test]
fn files_beside_a_text_are_as_those_a_function_fetches() {
    let text = b"%@media 0 0 90 90\n%@font /A (Serif.ttf)\n%@image /I (photo.jpg)\n%@page\n\
        BT /A 9 Tf (a) Tj ET q 9 0 0 9 0 0 cm /I Do Q\n";
    let beside = ["photo.jpg", "Serif.ttf"].map(|name| {
        let bytes = files(name).expect("it is there");
        (name.to_owned(), bytes)
    });
    let mut fetched = DocumentBuilder::new();
    assert_eq!(fetched.add_content_text(text, files), Ok(1));
    let mut given = DocumentBuilder::new();
    assert_eq!(given.add_content_text_with(text, &beside), Ok(1));
    assert!(given.finish() == fetched.finish(), "the two differ");

    let mut lacking = DocumentBuilder::new();
    let refused = lacking.add_content_text_with(text, &beside[..1]);
    assert_eq!(
        refused.expect_err("a file is missing").to_string(),
        "line 2: the file Serif.ttf cannot be read: no file of that name was given"
    );
}

/// A name a text gives is its own: it stands over the document's on the text's
/// pages, and for nothing on others. A name it does not give is the
/// document's.
#[test]
fn a_text_s_names_are_its_own() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F", b"Helvetica"));
    assert!(builder.add_base_font(b"Own", b"Times-Roman"));
    let form = FormXObject {
        bbox: [0.0, 0.0, 1.0, 1.0],
        matrix: None,
        group: None,
        content: b"0 0 1 1 re f",
    };
    assert!(builder.add_form(b"X", &form));
    let text = "\
%@media 0 0 9 9
%@font /F (Serif.ttf)
%@image /X (photo.jpg)
BT /F 9 Tf (a) Tj /Own 9 Tf (b) Tj ET /X Do";
    assert_eq!(builder.add_content_text(text.as_bytes(), files), Ok(1));
    builder.add_page(9.0, 9.0, |page| {
        page.text(b"F", 9.0, 0.0, 0.0, "a");
        page.form(b"X");
    });
    let bytes = builder.finish();
    written_support::authored("a text's names are its own", &bytes);
    let document = CosDocument::open(bytes).expect("it opens");
    let fonts = |page| fonts(&document, page);
    let own = ("Own", "Times-Roman");
    assert_eq!(fonts(0), pairs(&[("F", "LiberationSerif"), own]));
    assert_eq!(fonts(1), pairs(&[("F", "Helvetica"), own]));
    let kinds = |page| {
        let held = resources(&document, page, "XObject").into_iter();
        let kinds = held.map(|(held, dict)| (held, name(&document, &dict, "Subtype")));
        kinds.collect::<Vec<_>>()
    };
    assert_eq!(kinds(0), pairs(&[("X", "Image")]));
    assert_eq!(kinds(1), pairs(&[("X", "Form")]));
}

/// Every slip is an error that names its line and says what is wrong there.
#[test]
fn a_slip_is_an_error_naming_its_line() {
    let slips = [
        // The text.
        ("", "line 1: the text has no page"),
        (
            "%@media 0 0 9 9\n\n% a note\n",
            "line 4: the text has no page",
        ),
        (
            "% a note\n\n%@page\n1 w",
            "line 3: the page has no media box",
        ),
        (
            "\n1 w\n%@page\n%@media 0 0 9 9",
            "line 2: the page has no media",
        ),
        // What a directive is. A line ends at one byte or at two (7.2.3).
        ("1 w\r\r\n\n%@pages", "line 4: %@pages is no directive"),
        ("%@Page", "line 1: %@Page is no directive"),
        ("%@ page", "line 1: %@ is no directive"),
        ("%@media (", "line 1: this reads only when it is mended"),
        ("%@madia (", "line 1: %@madia is no directive"),
        // What it takes.
        ("\n%@page 1", "line 2: %@page takes nothing"),
        ("%@media 0 0 9", "line 1: %@media takes four numbers"),
        ("%@media 0 0 9 0", "line 1: %@media takes four numbers"),
        ("%@media 0 0 9 .0000001", "line 1: %@media takes four"),
        ("%@media 0 0 9 9 9", "line 1: %@media takes four numbers"),
        ("%@media [0 0 9 9]", "line 1: %@media takes four numbers"),
        ("%@rotate 45", "line 1: %@rotate takes a multiple of 90"),
        ("%@rotate 90.0", "line 1: %@rotate takes"),
        ("%@rotate", "line 1: %@rotate takes"),
        ("%@font F /Courier", "line 1: %@font takes a resource name"),
        ("%@font /F", "line 1: %@font takes"),
        ("%@font /F Courier", "line 1: %@font takes"),
        ("%@font /F /Courier 1", "line 1: %@font takes"),
        ("%@font /F (a) /WinAnsi", "line 1: %@font takes"),
        ("%@font /F (a) -1", "line 1: %@font takes"),
        ("%@font /F (a) 0 1", "line 1: %@font takes"),
        ("%@font /F <FF>", "line 1: %@font takes"),
        ("%@cjk /F /Song /Japan2 0", "line 1: %@cjk takes"),
        ("%@cjk /F /Song /Japan1", "line 1: %@cjk takes"),
        ("%@cjk /F /Song /Japan1 0 /Sans", "line 1: %@cjk takes"),
        ("%@image /I", "line 1: %@image takes"),
        ("%@image /I /photo.jpg", "line 1: %@image takes"),
        // What is said twice of one page.
        (
            "%@media 0 0 9 9\n%@media 0 0 9 9",
            "line 2: %@media is on this page already",
        ),
        (
            "%@rotate 0\n1 w\n%@rotate 90",
            "line 3: %@rotate is on this",
        ),
        (
            "%@font /F /Courier\n%@cjk /F /Song /GB1 0",
            "line 2: %@cjk /F is on this page already",
        ),
        ("%@image /I (a)\n%@image /I (b)", "line 2: %@image /I is on"),
        // Operators and what they take.
        (
            "1 w\n0 0 9 9 rect",
            "line 2: rect is no operator of a page's",
        ),
        ("500 0 d0", "line 1: d0 is no operator of a page's content"),
        ("q\nEI Q", "line 2: EI is no operator of a page's content"),
        ("1 w\n)", "line 2: ) is no operator of a page's content"),
        ("1 w\n0 0 9 re", "line 2: re takes four numbers"),
        ("0 0 9 (9) re", "line 1: re takes four numbers"),
        ("1 q", "line 1: q takes no operand"),
        ("(a) (b) Tj", "line 1: Tj takes a string"),
        ("1 w\n2", "line 2: the page ends after these operands"),
        ("1 w\n2\n%@page\nw", "line 2: the page ends after these"),
        (
            "1 w\n(a\n) Tj (b",
            "line 3: this reads only when it is mended",
        ),
        // What begins and ends.
        ("q\nQ\nQ", "line 3: Q ends what nothing began"),
        ("ET", "line 1: ET ends what nothing began"),
        ("q BT\nEMC", "line 2: EMC ends what nothing began"),
        ("EX", "line 1: EX ends what nothing began"),
        ("q\nq BT Q", "line 1: what q begins here is not ended"),
        ("q\n%@page\nQ", "line 1: what q begins here is not ended"),
        ("1 w\nBT\n\nBT ET", "line 2: what BT begins here is not"),
        ("/A BMC\n/B BMC EMC", "line 1: what BMC begins here is not"),
        ("/A <</MCID 0>> BDC", "line 1: what BDC begins here is"),
        ("BX what", "line 1: what BX begins here is not ended"),
        // An inline image.
        ("1 w\nBI /W 1 /H 1 ID a", "line 2: an inline image is BI"),
        ("BI /W 1 /H ID a EI", "line 1: an inline image is BI"),
        ("BI /W 1 /H 1 EI", "line 1: an inline image is BI"),
        ("BI 1 /W ID a EI", "line 1: an inline image is BI"),
        ("BI /W 1\n%@page\nID a EI", "line 1: an inline image is BI"),
        ("1 BI /W 1 ID a EI", "line 1: BI takes no operand"),
    ];
    for (text, expected) in slips {
        let found = refused(text).to_string();
        assert!(found.starts_with(expected), "{text:?}: {found}");
    }
    assert_eq!(
        refused("1 w\n%@fnt /F (Serif.ttf)"),
        ContentTextError {
            line: 2,
            problem: ContentTextProblem::UnknownDirective {
                name: "fnt".to_owned()
            },
        }
    );
}

/// A resource there is none of, and a file that is none or not what it is
/// taken for, are errors as well, a file's whether or not a page uses it.
#[test]
fn what_a_text_names_has_to_be_there() {
    let slips = [
        (
            "BT /F 9 Tf ET",
            "line 2: /F is no Font resource of this page",
        ),
        (
            "1 w\n/X Do",
            "line 3: /X is no XObject resource of this page",
        ),
        ("/G gs", "line 2: /G is no ExtGState resource of this page"),
        ("/S sh", "line 2: /S is no Shading resource of this page"),
        ("/C cs", "line 2: /C is no ColorSpace resource of this page"),
        ("/C CS", "line 2: /C is no ColorSpace resource of this page"),
        ("/P scn", "line 2: /P is no Pattern resource of this page"),
        ("1 /P SCN", "line 2: /P is no Pattern resource of this page"),
        ("/OC /L BDC EMC", "line 2: /L is no Properties resource of"),
        (
            "/A /L DP",
            "line 2: /L is no Properties resource of this page",
        ),
        (
            "BI /W 1 /H 1 /CS /C /BPC 8 ID a EI",
            "line 2: /C is no ColorSpace resource of this page",
        ),
        // The first of them in the text, and not of the page after.
        (
            "/DeviceRGB cs /Pattern cs /F /Courier\n%@page",
            "line 2: the page ends after these operands",
        ),
        (
            "%@page\n/X Do\n\n/A#42 9 Tf\n%@page\n%@font /AB /Courier",
            "line 3: /X is no XObject resource of this page",
        ),
        (
            "%@page\n/A#42 9 Tf\n%@page\n%@font /AB /Courier",
            "line 3: /AB is no Font resource of this page",
        ),
        (
            "1 w\n%@font /F (none.ttf)",
            "line 3: the file none.ttf cannot be read: there is none",
        ),
        (
            "1 w %@image /I (none.png)",
            "line 2: the file none.png cannot be read: there is none",
        ),
        (
            "1 w %@font /F (words.txt)",
            "line 2: words.txt is no font for this document: ",
        ),
        (
            "1 w %@font /F (photo.jpg) /Identity-H",
            "line 2: photo.jpg is no font for this document: ",
        ),
        (
            "1 w %@font /F (Serif.ttf) 1",
            "line 2: Serif.ttf is no font for this document: ",
        ),
        (
            "1 w %@font /F /Garamond",
            "line 2: Garamond is no font for this document: it is none of",
        ),
        (
            "1 w %@cjk /F /Song /GB1 77",
            "line 2: Song is no font for this document: ",
        ),
        (
            "1 w %@image /I (Serif.ttf)",
            "line 2: Serif.ttf is no image for this document: its first",
        ),
    ];
    for (text, expected) in slips {
        let found = refused(&format!("%@media 0 0 9 9\n{text}")).to_string();
        assert!(found.starts_with(expected), "{text:?}: {found}");
    }
}

/// A page may name as many resources of a kind as a dictionary is read to,
/// those of the document among them, and one more is an error at its line,
/// since whoever reads the page would not find it.
#[test]
fn a_page_names_no_more_than_a_dictionary_is_read_to() {
    let most = tinker_pdf_cos::limits::MAX_DICT_ENTRIES;
    let text = |names: usize| {
        let mut text = String::from("%@media 0 0 9 9\n");
        for name in 0..names {
            text.push_str(&format!("%@font /F{name} /Courier\n"));
        }
        text.push_str("%@page\nBT\n");
        for name in 0..names {
            text.push_str(&format!("/F{name} 9 Tf\n"));
        }
        text + "ET\n%@page\n"
    };
    let document = made("as many fonts as are read", &text(most));
    assert_eq!(resources(&document, 0, "Font").len(), most);
    assert_eq!(resources(&document, 1, "Font").len(), 0);
    let too_many = |line| ContentTextError {
        line,
        problem: ContentTextProblem::TooManyResources { category: "Font" },
    };
    // The media box, the directives, the page and its `BT` stand before.
    let more = most + 1;
    assert_eq!(refused(&text(more)), too_many(1 + more + 2 + more));

    // One of the document's own, which the page has too.
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"Own", b"Helvetica"));
    let found = builder.add_content_text(text(most).as_bytes(), files);
    assert_eq!(found, Err(too_many(1 + most + 2 + most)));
}

/// What stands between `BX` and `EX` may be of a version to come (7.8.2), and
/// scopes of different kinds may overlap (14.6.1).
#[test]
fn what_a_reader_passes_over_by_rule_is_no_slip() {
    let text = "%@media 0 0 9 9\nBX /New (what) shine EX q /A BMC Q EMC /A <</B [1 2]>> BDC EMC";
    let document = made("what a reader passes over by rule is no slip", text);
    assert_eq!(
        contents(&document),
        ["BX /New (what) shine EX q /A BMC Q EMC /A <</B [1 2]>> BDC EMC"]
    );
}

/// A text that is refused leaves nothing in the document; and one that names
/// what an archival document cannot have is refused as the builder refuses it.
#[test]
fn a_refused_text_leaves_nothing_behind() {
    let drawn = |refused: &str| {
        let mut builder = DocumentBuilder::new();
        if !refused.is_empty() {
            assert!(builder.add_content_text(refused.as_bytes(), files).is_err());
        }
        builder.add_page(9.0, 9.0, |page| page.fill_rect(0.0, 0.0, 9.0, 9.0, 0.5));
        builder.finish()
    };
    let text = "\
%@media 0 0 9 9
%@font /F (Serif.ttf)
%@font /G /Courier
%@image /I (photo.jpg)
BT /F 9 Tf (a) Tj /G 9 Tf (b) Tj ET /I Do
%@page
%@image /J (words.txt)";
    assert!(drawn(text) == drawn(""));

    let archival = |text: &str| {
        let mut builder = DocumentBuilder::archival(ArchivalProfile {
            part: ArchivalPart::Two,
            level: Some(ArchivalLevel::B),
            destination_profile: b"a grey one".to_vec(),
            destination_space: DeviceSpace::Gray,
            output_condition: "Grey".to_owned(),
            language: None,
        });
        let made = builder.add_content_text(text.as_bytes(), files);
        (made, builder.refusals().to_vec())
    };
    let embedded = "%@media 0 0 9 9\n%@font /F (Serif.ttf)\nBT /F 9 Tf (a) Tj ET";
    assert_eq!(archival(embedded), (Ok(1), Vec::new()));
    let unembedded = |resource: &[u8]| ArchivalRefusal::UnembeddedFont {
        resource: resource.to_vec(),
    };
    let space = DeviceSpace::Rgb;
    for (line, refusal) in [
        ("%@font /F /Courier", unembedded(b"F")),
        #[cfg(feature = "cmap-predefined")]
        ("%@cjk /K /Song /GB1 0", unembedded(b"K")),
        (
            "%@image /I (plan.gif)",
            ArchivalRefusal::DeviceColour { space },
        ),
    ] {
        let text = format!("%@media 0 0 9 9\n{line}\n%@page");
        let error = ContentTextError {
            line: 2,
            problem: ContentTextProblem::Refused(refusal.clone()),
        };
        assert_eq!(archival(&text), (Err(error), vec![refusal]), "{line}");
    }
}
