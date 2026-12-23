//! Adding to what a font says its codes stand for (9.10.3):
//! `DocumentEditor::add_to_unicode`, over a simple font, a composite one whose
//! `/ToUnicode` another font shares, and one whose codes are of one byte and
//! of two, read back from the file each save writes.

mod written_support;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tinker_pdf_cos::{
    font, CosDocument, DocumentEditor, ObjRef, ToUnicodeError, WriteMode, WriteOptions,
};

const MODES: [WriteMode; 2] = [WriteMode::Incremental, WriteMode::Rewrite];

/// The fonts of [`document`].
const SIMPLE: ObjRef = ObjRef::new(4, 0);
const FIRST: ObjRef = ObjRef::new(5, 0);
const SECOND: ObjRef = ObjRef::new(6, 0);
const MIXED: ObjRef = ObjRef::new(7, 0);
/// The descendant the composite ones share, and the `/ToUnicode` two do.
const DESCENDANT: ObjRef = ObjRef::new(8, 0);
const SHARED: ObjRef = ObjRef::new(9, 0);

/// A stream object of `data`.
fn stream(data: &str) -> String {
    format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len())
}

/// A CMap of `sections`.
fn cmap(sections: &str) -> String {
    stream(&format!(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /Sent def\n\
         {sections}endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"
    ))
}

/// One page whose resources name four fonts: a simple one, symbolic, whose
/// `/Differences` name one character and one glyph's number; two composite
/// ones under `/Identity-H` with one `/ToUnicode` between them, `to_unicode`
/// its sections; and one under a CMap whose codes are of one byte and of two.
fn document(to_unicode: &str) -> Vec<u8> {
    let composite = |rest: &str| {
        format!("<< /Type /Font /Subtype /Type0 /BaseFont /Sent /DescendantFonts [8 0 R] {rest} >>")
    };
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font \
         << /S 4 0 R /A 5 0 R /B 6 0 R /M 7 0 R >> >> >>"
            .to_owned(),
        "<< /Type /Font /Subtype /TrueType /BaseFont /Sent /FirstChar 65 /LastChar 67 \
         /Widths [500 500 500] /FontDescriptor 11 0 R \
         /Encoding << /Type /Encoding /Differences [65 /bullet /g17] >> >>"
            .to_owned(),
        composite("/Encoding /Identity-H /ToUnicode 9 0 R"),
        composite("/Encoding /Identity-H /ToUnicode 9 0 R"),
        composite("/Encoding 10 0 R"),
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Sent /DW 500 /CIDToGIDMap /Identity \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
         /FontDescriptor 11 0 R >>"
            .to_owned(),
        cmap(to_unicode),
        cmap(
            "2 begincodespacerange\n<8140> <9FFC>\n<00> <80>\nendcodespacerange\n\
             2 begincidrange\n<41> <5A> 34\n<8140> <817E> 700\nendcidrange\n",
        ),
        "<< /Type /FontDescriptor /FontName /Sent /Flags 4 /FontBBox [0 -200 1000 800] \
         /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 700 /StemV 80 >>"
            .to_owned(),
    ];
    let mut out = String::from("%PDF-1.7\n");
    let mut offsets = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", at + 1));
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.push_str(&format!("xref\n0 {size}\n0000000000 65535 f \n"));
    for offset in &offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    ));
    out.into_bytes()
}

/// The two codes the shared `/ToUnicode` maps: `A`, and a ligature.
const TWO: &str = "1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n\
                   2 beginbfchar\n<0003> <0041>\n<0104> <00660069>\nendbfchar\n";

fn editor(bytes: &[u8]) -> DocumentEditor {
    DocumentEditor::new(Arc::new(
        CosDocument::open(bytes.to_vec()).expect("it opens"),
    ))
}

/// The document `editor` saves in `mode` over `input`, held to the strict
/// validator.
#[track_caller]
fn saved(editor: &DocumentEditor, input: &[u8], mode: WriteMode) -> CosDocument {
    let bytes = editor.save(&WriteOptions {
        mode,
        ..WriteOptions::default()
    });
    written_support::rewritten(&format!("a /ToUnicode added to, {mode:?}"), input, &bytes)
}

fn texts(pairs: &[(u32, &str)]) -> BTreeMap<u32, String> {
    let owned = |&(code, text): &(u32, &str)| (code, text.to_owned());
    pairs.iter().map(owned).collect()
}

/// The text the font `font` of `doc` states for each of `codes`, empty where
/// it states none.
fn states(doc: &CosDocument, font: ObjRef, codes: &[u32]) -> Vec<String> {
    let font = font::at(doc, font).expect("the font reads");
    let stated = codes.iter().map(|code| font.stated_text(*code));
    stated.map(Option::unwrap_or_default).collect()
}

/// The `/ToUnicode` stream of the font `font` of `doc`, and where it is.
fn to_unicode(doc: &CosDocument, font: ObjRef) -> (ObjRef, String) {
    let object = doc.get(font).expect("the font reads");
    let dict = object.as_dict().expect("a dictionary");
    let at = dict.get_ref(doc.intern(b"ToUnicode")).expect("one");
    let bytes = doc.stream_decoded(at).expect("it decodes");
    (at, String::from_utf8(bytes).expect("it is text"))
}

/// **A code the font states no text of is given one, and what it states
/// stays**: a simple font's `/Differences` name, written into the `/ToUnicode`
/// beside what is added, and a composite font's mapped codes, a ligature
/// among them. Text offered for a code that has some is not taken; a stream
/// two fonts share is left to the other; and the CMap's codespaces are the
/// encoding's, each code written in its own width. A second run writes
/// nothing.
#[test]
fn a_font_is_given_the_text_it_does_not_state() {
    let input = document(TWO);
    for mode in MODES {
        let mut editor = editor(&input);
        let done = editor
            .add_to_unicode(SIMPLE, &texts(&[(65, "x"), (66, "b"), (67, "\u{1D11E}")]))
            .expect("it is a font");
        assert_eq!(done.added, BTreeSet::from([66, 67]));
        assert_eq!(done.undefined, BTreeSet::new());
        let done = editor
            .add_to_unicode(FIRST, &texts(&[(3, "Z"), (4, "B"), (5, "")]))
            .expect("it is a font");
        assert_eq!(done.added, BTreeSet::from([4]));
        let done = editor
            .add_to_unicode(MIXED, &texts(&[(0x41, "a"), (0x90, "?"), (0x8140, "日")]))
            .expect("it is a font");
        assert_eq!(done.added, BTreeSet::from([0x41, 0x8140]));
        assert_eq!(done.undefined, BTreeSet::from([0x90]));

        let doc = saved(&editor, &input, mode);
        assert_eq!(
            states(&doc, SIMPLE, &[65, 66, 67]),
            ["\u{2022}", "b", "\u{1D11E}"]
        );
        assert_eq!(states(&doc, FIRST, &[3, 4, 0x104]), ["A", "B", "fi"]);
        assert_eq!(states(&doc, SECOND, &[3, 4, 0x104]), ["A", "", "fi"]);
        assert_eq!(states(&doc, MIXED, &[0x41, 0x8140]), ["a", "日"]);

        let (_, simple) = to_unicode(&doc, SIMPLE);
        assert!(simple.contains("\n1 begincodespacerange\n<00> <FF>\n"));
        assert!(
            simple.contains("\n3 beginbfchar\n<41> <2022>\n<42> <0062>\n<43> <D834DD1E>\n"),
            "{simple}"
        );
        let (_, mixed) = to_unicode(&doc, MIXED);
        assert!(
            mixed.contains(
                "\n2 begincodespacerange\n<00> <80>\n<8140> <9FFC>\nendcodespacerange\n\
                 2 beginbfchar\n<41> <0061>\n<8140> <65E5>\nendbfchar\n"
            ),
            "{mixed}"
        );
        let ((first, _), (second, shared)) = (to_unicode(&doc, FIRST), to_unicode(&doc, SECOND));
        assert_ne!(first, second, "it has a stream of its own");
        assert!(shared.contains("<0003> <0041>\n<0104> <00660069>"));

        let mut again = DocumentEditor::new(Arc::new(doc));
        for (font, codes) in [(SIMPLE, [66, 67]), (FIRST, [3, 4]), (MIXED, [0x41, 0x8140])] {
            let offered = texts(&[(codes[0], "other"), (codes[1], "other")]);
            let done = again.add_to_unicode(font, &offered).expect("it is a font");
            assert_eq!(done, Default::default());
        }
        assert!(!again.is_dirty());
    }
}

/// **Nothing is written where nothing is added**: a code the font states, one
/// given no text, and one no string of the font can show.
#[test]
fn a_font_nothing_is_added_to_is_left_as_it_is() {
    let mut editor = editor(&document(TWO));
    for (font, offered, undefined) in [
        (SIMPLE, texts(&[(65, "x"), (66, "")]), vec![]),
        (SIMPLE, texts(&[(0x100, "x")]), vec![0x100]),
        (FIRST, texts(&[]), vec![]),
        (FIRST, texts(&[(0x0001_0000, "x")]), vec![0x0001_0000]),
        (MIXED, texts(&[(0x8110, "x")]), vec![0x8110]),
    ] {
        let done = editor.add_to_unicode(font, &offered).expect("it is a font");
        assert_eq!(done.added, BTreeSet::new(), "{offered:?}");
        assert_eq!(done.undefined, undefined.into_iter().collect());
    }
    assert!(!editor.is_dirty());
}

/// **What no content stream selects is refused**: a page, a composite font's
/// descendant, a stream and an object that is not there; and so is a composite
/// font under a name that is no CMap's, whose codes nothing tells.
#[test]
fn what_is_no_font_is_refused() {
    let mut editor = editor(&document(TWO));
    for object in [ObjRef::new(3, 0), DESCENDANT, SHARED, ObjRef::new(99, 0)] {
        assert_eq!(
            editor.add_to_unicode(object, &texts(&[(4, "B")])),
            Err(ToUnicodeError::NotAFont),
            "{object:?}"
        );
    }
    assert!(!editor.is_dirty());

    // A name as long, so that every object is where the table has it.
    let named = String::from_utf8(document(TWO)).expect("it is text");
    let mut unread = self::editor(named.replace("/Identity-H", "/Identity-X").as_bytes());
    assert_eq!(
        unread.add_to_unicode(FIRST, &texts(&[(4, "B")])),
        Err(ToUnicodeError::EncodingUnread)
    );
    assert!(!unread.is_dirty());
}

/// **What one `/ToUnicode` would not hold is refused**: more text than a
/// million UTF-16 units; and what is stated already where finding it out is
/// too dear, each of its codes looked for among ranges out of order.
#[test]
fn more_than_one_cmap_holds_is_refused() {
    let mut long = editor(&document(TWO));
    let half = "a".repeat(1 << 19);
    let refused = Err(ToUnicodeError::TooLarge);
    assert_eq!(
        long.add_to_unicode(FIRST, &texts(&[(4, &half), (5, &half)])),
        refused
    );
    assert!(!long.is_dirty());
    assert!(long
        .add_to_unicode(FIRST, &texts(&[(4, &half), (5, "b")]))
        .is_ok());

    let ranges: String = (0..12_000u32)
        .rev()
        .map(|code| format!("<{code:04X}> <{code:04X}> <0041>\n"))
        .collect();
    let mut dear = editor(&document(&format!(
        "1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n\
         12000 beginbfrange\n{ranges}endbfrange\n"
    )));
    assert_eq!(
        dear.add_to_unicode(FIRST, &texts(&[(0xFF00, "b")])),
        refused
    );
    assert!(!dear.is_dirty());
}

/// **What would be added is told with nothing written**: which codes, and the stream
/// the font would name, which is the one that is written where it is asked for.
#[test]
fn what_would_be_added_is_told_first() {
    let mut editor = editor(&document(TWO));
    let offered = texts(&[(3, "Z"), (4, "B"), (0x0001_0000, "x")]);
    let (told, stream) = editor
        .to_unicode_with(FIRST, &offered)
        .expect("it is a font");
    assert_eq!(told.added, BTreeSet::from([4]));
    assert_eq!(told.undefined, BTreeSet::from([0x0001_0000]));
    let stream = stream.expect("a code is added");
    assert!(!editor.is_dirty());
    assert_eq!(editor.add_to_unicode(FIRST, &offered), Ok(told));
    let font = editor.get(FIRST).expect("the font");
    let key = editor.intern(b"ToUnicode");
    let at = font.as_dict().and_then(|font| font.get_ref(key));
    assert_eq!(editor.stream_bytes(at.expect("one")), Some(stream.data));

    let (told, stream) = editor
        .to_unicode_with(FIRST, &texts(&[(3, "Z"), (4, "C")]))
        .expect("it is a font");
    assert_eq!(told, Default::default());
    assert!(stream.is_none());
    let refused = editor.to_unicode_with(DESCENDANT, &offered);
    assert_eq!(refused.err(), Some(ToUnicodeError::NotAFont));
}

/// **A control character is no text an encoding gives a code** (Annex D): such a code is
/// given the text it is offered, and nothing is said of the ones beside it. One a
/// `/ToUnicode` gives a code stays.
#[test]
fn a_code_no_encoding_names_is_given_a_text() {
    let encoded = |rest: &str| {
        let named = "/Encoding << /Type /Encoding /Differences [65 /bullet /g17] >>";
        // As long, so that every object is where the table has it.
        let win = format!(
            "{:<width$}",
            format!("/Encoding /WinAnsiEncoding{rest}"),
            width = named.len()
        );
        let document = String::from_utf8(document(TWO)).expect("it is text");
        document.replace(named, &win).into_bytes()
    };
    let input = encoded("");
    let mut editor = editor(&input);
    let offered = texts(&[(1, "\u{3B1}"), (0x81, "\u{3B2}"), (65, "x")]);
    let done = editor
        .add_to_unicode(SIMPLE, &offered)
        .expect("it is a font");
    assert_eq!(done.added, BTreeSet::from([1, 0x81]));
    let doc = saved(&editor, &input, WriteMode::Rewrite);
    let states = states(&doc, SIMPLE, &[1, 0x81, 65]);
    assert_eq!(states, ["\u{3B1}", "\u{3B2}", "A"]);
    let (_, cmap) = to_unicode(&doc, SIMPLE);
    assert!(cmap.contains("\n<01> <03B1>\n<20> <0020>\n"), "{cmap}");

    let input = encoded(" /ToUnicode 9 0 R");
    let mut editor = self::editor(&input);
    let done = editor.add_to_unicode(SIMPLE, &texts(&[(3, "x"), (4, "y")]));
    assert_eq!(done.expect("it is a font").added, BTreeSet::from([4]));
}
