//! Rich text (ISO 32000-1 12.7.3.4), as `docs/features/editing.md` has it under *Rich text*.

#![cfg(feature = "html")]

mod look_support;
mod render_support;
mod written_support;

use look_support::{
    curvy_objects, edited, page_file, pdf_file, stream_object, unlooked, Look, FIRST_OBJECT,
};
use render_support::curvy_font;
use tinker_pdf::epub::read::{Resources, Unavailable};
use tinker_pdf::epub::Limits;
use tinker_pdf::layout_api::Align;
use tinker_pdf::rich_text::{
    FontStretch, RichTextError, RichTextNode, RichTextStyle, RichTextTree, RichTextWarning,
};
use tinker_pdf::{
    field_flags, Bitmap, Color, Document, DocumentEditor, FillError, HtmlBox, LaidHtml, ObjRef,
    RenderOptions, RichTextFault, SkippedWidget, StampPlacement, TextChar, TextPage, WarningKind,
    WriteMode, WriteOptions,
};
use written_support::rewritten;

/// The start of a rich text as those that write one have it, up to the end of the start tag of
/// its `<body>`, which `style` is in.
fn body(style: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><body xmlns=\"http://www.w3.org/1999/xhtml\" \
         xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\" xfa:contentType=\"text/html\" \
         xfa:APIVersion=\"Writer:1.0\" xfa:spec=\"2.4\"{style}>"
    )
}

/// What a style is, in the words of the expectations below: the families, the size, what the
/// letters are where they are not regular ones, the colour where it is not black, and the edge.
fn look(style: &RichTextStyle) -> String {
    let mut out = format!(
        "{} {}",
        style.families.join("/"),
        (style.size * 100.0).round() / 100.0
    );
    if style.weight != 400 {
        out += &format!(" w{}", style.weight);
    }
    if style.italic {
        out += " italic";
    }
    if style.stretch != FontStretch::Normal {
        out += &format!(" {:?}", style.stretch);
    }
    if style.colour != Color::BLACK {
        let Color { r, g, b, .. } = style.colour;
        out += &format!(" #{r:02x}{g:02x}{b:02x}");
    }
    if style.rise != 0.0 {
        out += &format!(" {:+}", (style.rise * 100.0).round() / 100.0);
    }
    for (is, name) in [
        (style.underline, "under"),
        (style.overline, "over"),
        (style.line_through, "through"),
    ] {
        if is {
            out += &format!(" {name}");
        }
    }
    let edge = match style.align {
        Align::Left => "left",
        Align::Right => "right",
        Align::Center => "center",
        Align::Justify => "justify",
        _ => "elsewhere",
    };
    format!("{out} {edge}")
}

/// Every text of `tree` that has more than white space in it: the elements that it is in, from
/// the root, its words, and what it looks like.
fn texts(tree: &RichTextTree) -> Vec<[String; 3]> {
    fn walk(tree: &RichTextTree, at: RichTextNode, inside: &str, out: &mut Vec<[String; 3]>) {
        if let Some(text) = tree.text(at) {
            let words: Vec<&str> = text.split_whitespace().collect();
            if !words.is_empty() {
                let style = tree.style(at).expect("a text has a style");
                assert_eq!(
                    tree.parent(at).and_then(|parent| tree.style(parent)),
                    Some(style)
                );
                out.push([inside.to_owned(), words.join(" "), look(style)]);
            }
            return;
        }
        let name = tree.name(at).expect("what is no text is an element");
        let inside = format!("{inside}/{name}");
        for child in tree.children(at) {
            assert!(tree.parent(child).is_some());
            walk(tree, child, &inside, out);
        }
    }
    let mut out = Vec::new();
    assert_eq!(tree.parent(tree.root()), None);
    walk(tree, tree.root(), "", &mut out);
    out
}

/// A rich text, its default style, and its texts as [`texts`] has them.
type Case = (String, Option<&'static str>, Vec<[&'static str; 3]>);

/// AN-16.1's exit: each of these is the elements and the styles that a person reads in it, and a
/// property that is not honoured is told.
#[test]
fn rich_text_parses_to_its_tree() {
    let cases: Vec<Case> = vec![
        // 12.7.3.4's own example, with its namespace as it is spelled there.
        (
            "<?xml version=\"1.0\"?>\n<body xmlns=\"http://www.w3.org/1999/xtml\" \
             xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\" xfa:contentType=\"text/html\" \
             xfa:APIVersion=\"Writer:8.0.0\" xfa:spec=\"2.4\">\n  <p style=\"text-align:left\">\n   \
             <b>\n <i>\n Here is some bold italic text\n </i>\n </b>\n </p>\n \
             <p style=\"font-size:16pt\">\n This text uses default text state parameters but \
             changes the font size to 16.\n </p>\n</body>"
                .to_owned(),
            Some("font: 18pt Arial"),
            vec![
                ["/body/p/b/i", "Here is some bold italic text", "Arial 18 w700 italic left"],
                [
                    "/body/p",
                    "This text uses default text state parameters but changes the font size to 16.",
                    "Arial 16 left",
                ],
            ],
        ),
        // Every property of Table 226, on the elements of Table 224.
        (
            body(" style=\"font-size:12.0pt;text-align:right;color:#E52237;font-weight:normal;\
                  font-style:normal;font-family:Helvetica,sans-serif;font-stretch:normal\"")
                + "<p dir=\"ltr\">a<span style=\"font:italic bold 10pt 'Courier New',monospace\">b\
                   <span style=\"color:rgb(0,128,255);font-weight:200\">c</span></span></p>\
                   <p style=\"text-align:center;font-stretch:ultra-condensed\">d\
                   <span style=\"vertical-align:+4.0pt\">e<i style=\"vertical-align:-1pt\">f</i>\
                   </span><span style=\"vertical-align:-3pt;font-stretch:semi-expanded\">g</span></p>\
                   <p style=\"text-decoration:underline\">h<b style=\"text-decoration:line-through\">i\
                   </b></p></body>",
            None,
            vec![
                ["/body/p", "a", "Helvetica/sans-serif 12 #e52237 right"],
                ["/body/p/span", "b", "Courier New/monospace 10 w700 italic #e52237 right"],
                [
                    "/body/p/span/span",
                    "c",
                    "Courier New/monospace 10 w200 italic #0080ff right",
                ],
                ["/body/p", "d", "Helvetica/sans-serif 12 UltraCondensed #e52237 center"],
                [
                    "/body/p/span",
                    "e",
                    "Helvetica/sans-serif 12 UltraCondensed #e52237 +4 center",
                ],
                [
                    "/body/p/span/i",
                    "f",
                    "Helvetica/sans-serif 12 italic UltraCondensed #e52237 +3 center",
                ],
                [
                    "/body/p/span",
                    "g",
                    "Helvetica/sans-serif 12 SemiExpanded #e52237 -3 center",
                ],
                ["/body/p", "h", "Helvetica/sans-serif 12 #e52237 under right"],
                [
                    "/body/p/b",
                    "i",
                    "Helvetica/sans-serif 12 w700 #e52237 under through right",
                ],
            ],
        ),
        // The default style is under all that the text says, the size and the family of one
        // `font` in the order that some have them in.
        (
            body("") + "<p>a</p><p style=\"color:#000\">b</p></body>",
            Some("font: Helvetica,sans-serif 14.0pt; text-align:center; color:#E52237"),
            vec![
                ["/body/p", "a", "Helvetica/sans-serif 14 #e52237 center"],
                ["/body/p", "b", "Helvetica/sans-serif 14 center"],
            ],
        ),
        // Nothing says anything: CSS's own style, set to where the text begins.
        (
            body("") + "<p>a</p><p dir=\"rtl\">\u{5D0}</p></body>",
            None,
            vec![["/body/p", "a", "serif 12 left"], ["/body/p", "\u{5D0}", "serif 12 right"]],
        ),
        // Elements that 12.7.3.4 has none of, a text round a `<body>` and one with none.
        (
            "<html><body><h1>a</h1><ul><li>b<u>c</u></li></ul></body></html>".to_owned(),
            Some("font-family:Arial"),
            vec![
                ["/html/body/h1", "a", "Arial 24 w700 left"],
                ["/html/body/ul/li", "b", "Arial 12 left"],
                ["/html/body/ul/li/u", "c", "Arial 12 under left"],
            ],
        ),
        ("<span>a <b>b</b></span>".to_owned(), Some("font: 9pt Arial"), vec![
            ["/span", "a", "Arial 9 left"],
            ["/span/b", "b", "Arial 9 w700 left"],
        ]),
    ];
    for (rich, default_style, expected) in &cases {
        let tree = RichTextTree::read(rich, *default_style).expect("a rich text");
        assert_eq!(texts(&tree), *expected, "{rich}");
        assert_eq!(tree.warnings(), [], "{rich}");
    }

    let tree = RichTextTree::read(
        &(body("")
            + "<p style=\"tab-stops:12pt;kerning-mode:pair\">a<span style=\"xfa-spacerun:yes\">\u{A0}\
               </span><span style=\"tab-stops:1pt;font-size:huge\">b</span></p></body>"),
        Some("orphan; color:#12345;tab-stops:3pt"),
    )
    .expect("a rich text");
    let unsupported = |property: &str, declarations| RichTextWarning::PropertyUnsupported {
        property: property.to_owned(),
        declarations,
    };
    let unreadable = |property: &str| RichTextWarning::DeclarationUnreadable {
        property: property.to_owned(),
        declarations: 1,
    };
    assert_eq!(
        tree.warnings(),
        [
            unsupported("tab-stops", 3),
            unreadable("orphan"),
            unreadable("color"),
            unsupported("kerning-mode", 1),
            unsupported("font-size", 1),
        ]
    );
}

/// A text that is not well-formed XML has all of its words, and is told. What is before the
/// markup says nothing of it.
#[test]
fn rich_text_that_is_no_xml_is_read_as_html() {
    for (rich, expected) in [
        (
            "<body style='color:red'><p>a & b<p>c",
            ["/html/body/p", "a & b", "serif 12 #ff0000 left"],
        ),
        // A prefix that nothing binds, and a reference that only a DTD has.
        (
            "<body xfa:spec='2.0'><p>a&nbsp;b</p></body>",
            ["/html/body/p", "a b", "serif 12 left"],
        ),
        ("a <b>b</b>", ["/html/body", "a", "serif 12 left"]),
    ] {
        let tree = RichTextTree::read(rich, None).expect("a rich text");
        assert_eq!(texts(&tree)[0], expected, "{rich}");
        assert_eq!(tree.warnings(), [RichTextWarning::NotXml], "{rich}");
    }
    // Characters that are known are not read again in what the file they were in was in.
    for before in [
        "\u{FEFF}\r\n",
        "<?xml version='1.1' encoding='UTF-16'?>\r\n",
    ] {
        let rich = format!("{before}<body><p>\u{e9}\u{4e2d}</p></body>");
        let tree = RichTextTree::read(&rich, None).expect("a rich text");
        assert_eq!(texts(&tree)[0][1], "\u{e9}\u{4e2d}");
        assert_eq!(tree.warnings(), []);
    }
    for nothing in ["", " \r\n", "\u{FEFF}", "<?xml version='1.0'?> "] {
        let read = RichTextTree::read(nothing, Some("font: 9pt Arial"));
        assert_eq!(read.map(|_| ()), Err(RichTextError::Empty), "{nothing:?}");
    }
}

/// What an element has besides its style, and what the rules of a `<style>` come to.
#[test]
fn a_rich_text_is_asked_for_its_attributes_and_its_sheets() {
    let rich = "<html><head><style>p { tab-stops: 3pt; color: blue }</style></head>\
                <body xfa:spec=\"2.4\" xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\">\
                <p style=\"tab-stops:9pt\">a</p><p>b</p></body></html>";
    let tree = RichTextTree::read(rich, None).expect("a rich text");
    let body = tree.children(tree.root()).last().expect("a body");
    assert_eq!(tree.attribute(body, "xfa:spec"), Some("2.4"));
    assert_eq!(tree.attribute(body, "style"), None);
    let paragraph = tree.children(body).next().expect("a paragraph");
    assert_eq!(tree.attribute(paragraph, "style"), Some("tab-stops:9pt"));
    let text = tree.children(paragraph).next().expect("a text");
    assert_eq!(
        (tree.name(text), tree.attribute(text, "style")),
        (None, None)
    );
    assert_eq!(tree.children(text).count(), 0);
    assert_eq!(
        tree.style(text).map(|style| style.colour),
        Some(Color::rgb(0, 0, 255))
    );
    let property = "tab-stops".to_owned();
    let unsupported = RichTextWarning::PropertyUnsupported {
        property,
        declarations: 3,
    };
    assert_eq!(tree.warnings(), [unsupported]);
}

/// A text of more elements than are read of one is refused, and one that is nested deeper than
/// is read is read as far as that.
#[test]
fn a_rich_text_has_its_bounds() {
    let many = "<body>".to_owned() + &"<b/>".repeat(66_000) + "</body>";
    let read = RichTextTree::read(&many, None);
    assert_eq!(read.map(|_| ()), Err(RichTextError::TooLarge));
    let deep = "<body>".to_owned() + &"<b>".repeat(400) + "a" + &"</b>".repeat(400) + "</body>";
    let tree = RichTextTree::read(&deep, None).expect("a rich text");
    assert_eq!(tree.warnings(), [RichTextWarning::Truncated]);
}

/// The page that a rich text is shown on, the box of its annotation, which has no border, and
/// the one that its text is in, two units from that box's edges (12.5.6.6).
const SHEET: (f64, f64) = (240.0, 160.0);
const BOX: &str = "/Rect [20 20 220 140] /BS << /W 0 >>";
const INNER: [f64; 4] = [22.0, 22.0, 218.0, 138.0];

/// `text` as a text string of a file (7.9.2.2).
fn string(text: &str) -> String {
    let units = text.encode_utf16();
    let hex: String = units.map(|unit| format!("{unit:04X}")).collect();
    format!("<FEFF{hex}>")
}

/// The page with a free text annotation on it that has `entries` beside its box, as an editor
/// adds it and has it drawn, and what the document says then of its rich text. `objects` are
/// those from [`FIRST_OBJECT`] on, and the annotation comes after them.
fn free_text(what: &str, entries: &str, objects: &[Vec<u8>]) -> (Document, Vec<RichTextFault>) {
    let dict = format!("<< /Type /Annot /Subtype /FreeText {BOX} {entries} >>");
    annotated(what, &dict, objects)
}

/// The page with the annotation of `dict` on it, drawn by an editor, over `objects`; and what the
/// document says then of its rich text.
fn annotated(what: &str, dict: &str, objects: &[Vec<u8>]) -> (Document, Vec<RichTextFault>) {
    let mut objects = objects.to_vec();
    let annotation = FIRST_OBJECT + objects.len() as u32;
    objects.push(dict.as_bytes().to_vec());
    let before = Document::open(page_file(SHEET, "", &objects)).expect("the fixture opens");
    let mut editor = before.editor();
    let dict = unlooked(&editor, annotation);
    editor
        .add_annotation(0, dict)
        .expect("the annotation is added");
    (saved(what, &before, &editor), faults(&before))
}

/// What `editor` saves of `before`, opened again.
fn saved(what: &str, before: &Document, editor: &DocumentEditor) -> Document {
    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    });
    rewritten(what, before.cos().bytes(), &saved);
    Document::open(saved).expect("the saved file opens")
}

/// What `document` says of the rich texts that were drawn of it.
fn faults(document: &Document) -> Vec<RichTextFault> {
    let warnings = document.warnings().into_iter();
    let faults = warnings.filter_map(|warning| match warning.kind {
        WarningKind::RichText(fault) => Some(fault),
        _ => None,
    });
    faults.collect()
}

/// The tests' face, by the name that a style sheet of a [`twin`] has it under.
struct Faces;

impl Resources for Faces {
    fn fetch(
        &mut self,
        _: &str,
        reference: &str,
        _: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        assert_eq!(reference, "curvy.ttf");
        Ok(("font/ttf".to_owned(), curvy_font()))
    }
}

/// The style sheet that a rich text is XHTML by whose own styles are over `style`.
fn sheet(style: &str) -> String {
    format!(
        "@font-face {{ font-family: Curvy; src: url(curvy.ttf) }} \
         :root {{ {style} }} body, p {{ margin: 0 }}"
    )
}

/// `markup` in `place` of a page of its own, set over `style` as any XHTML is in a box.
fn laid(markup: &str, style: &str, place: [f64; 4]) -> LaidHtml {
    let markup = markup.replace(FONT, LONGHANDS);
    let laid = HtmlBox::new(place).lay_out_with(markup, &sheet(style), &mut Faces);
    laid.expect("it is laid out")
}

/// A `font`, which a rich text may have, and what says the same in a style of XHTML, whose
/// sheets are read without one.
const FONT: &str = "font:italic bold 10pt 'Courier New',monospace";
const LONGHANDS: &str =
    "font-style:italic;font-weight:bold;font-size:10pt;font-family:'Courier New',monospace";

/// The page with that on it.
fn twin(what: &str, laid: &LaidHtml) -> Document {
    edited(what, page_file(SHEET, "", &[]), |editor| {
        laid.place(editor, &[0]).expect("it is on the page");
    })
}

/// The page of `document` at four pixels a point.
fn picture(document: &Document) -> Bitmap {
    let page = document.page(0).expect("the page");
    page.render(&RenderOptions::at_dpi(72.0 * Look::SCALE))
}

/// Holds two pages to one picture, and the first to having something on it where there is a
/// face at hand that draws it.
fn holds_to(what: &str, shown: &Document, twin: &Document, is_drawn: bool) {
    holds_near(what, shown, twin, 0);
    let is_blank = picture(shown).data.iter().all(|part| *part == 255);
    assert_eq!(is_blank, !is_drawn, "{what}");
}

/// Holds two pages to one picture, with no part of a colour more than `apart` from the
/// other's.
fn holds_near(what: &str, shown: &Document, twin: &Document, apart: u8) {
    let (shown, twin) = (picture(shown), picture(twin));
    assert_eq!(
        (shown.width, shown.height, shown.stride),
        (twin.width, twin.height, twin.stride)
    );
    let mut other = shown.data.iter().zip(&twin.data).enumerate();
    let other = other.find(|(_, (shown, twin))| shown.abs_diff(**twin) > apart);
    let place = other.map(|(at, _)| (at % shown.stride / shown.components(), at / shown.stride));
    assert_eq!(place, None, "{what}: the first pixel that is another");
}

/// Whether what is set in a standard font has a face to be drawn in: one of this build's that
/// stands in for it, or the one that it has for the script.
const DRAWS_THE_STANDARD_FONTS: bool =
    cfg!(any(feature = "bundled-fonts", feature = "fallback-scripts"));

/// Holds the letters of a page's one annotation to those of its [`twin`]: each is what the
/// other is, as large, in the same font and in the same place, whether or not a build has a
/// face to draw it in.
fn set_as(what: &str, shown: &Document, twin: &Document) {
    let page = shown.page(0).expect("the page");
    let shown = page.annotation_text(0).expect("it is drawn");
    same_letters(what, &shown, &twin.page(0).expect("the page").text());
}

/// Holds the letters of `shown` to be those of `twin`, in the same fonts, as large, and where
/// those are.
fn same_letters(what: &str, shown: &TextPage, twin: &TextPage) {
    same_places(what, shown, twin);
    for (shown, twin) in letters(shown).iter().zip(&letters(twin)) {
        let font_of = |letter: &TextChar| {
            let font = letter.font.as_deref().unwrap_or_default();
            let font = font.split_once('+').map_or(font, |(_, font)| font);
            font.to_owned()
        };
        assert_eq!(font_of(shown), font_of(twin), "{what}: {:?}", shown.text);
    }
}

/// Holds the letters of `shown` to be those of `twin`, as large, and where those are.
fn same_places(what: &str, shown: &TextPage, twin: &TextPage) {
    let (shown, twin) = (letters(shown), letters(twin));
    assert_eq!(shown.len(), twin.len(), "{what}");
    for (shown, twin) in shown.iter().zip(&twin) {
        assert_eq!(shown.text, twin.text, "{what}");
        let far = [
            shown.origin.0 - twin.origin.0,
            shown.origin.1 - twin.origin.1,
            shown.size - twin.size,
        ];
        let is_there = far.iter().all(|by| by.abs() < 1e-3);
        assert!(is_there, "{what}: {:?} is {far:?} off", shown.text);
    }
}

fn letters(text: &TextPage) -> Vec<TextChar> {
    let lines = text.lines().into_iter();
    lines.flat_map(|line| line.chars.clone()).collect()
}

/// What the page's one annotation reads as, its words with a space between them.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn read(document: &Document) -> String {
    let page = document.page(0).expect("the page");
    page.annotation_text(0).expect("it is drawn").plain_text()
}

/// A rich text of an annotation, and what its page is to show.
struct Shown {
    what: &'static str,
    rich: String,
    /// What the annotation has beside it: its `/DS`, its `/DA` and its `/Q`.
    beside: &'static str,
    /// The same, as a style says it.
    sheet: &'static str,
    /// What it reads as.
    reads: &'static str,
    /// Whether some of it is drawn where the standard fonts are not: in the form's own font,
    /// or a line under a word.
    is_drawn: bool,
}

fn shown() -> Vec<Shown> {
    vec![
        Shown {
            what: "12.7.3.4's own example",
            rich: "<?xml version=\"1.0\"?>\n<body xmlns=\"http://www.w3.org/1999/xhtml\" \
                   xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\" xfa:contentType=\"text/html\" \
                   xfa:APIVersion=\"Writer:8.0.0\" xfa:spec=\"2.4\">\n  <p style=\"text-align:left\">\n   \
                   <b>\n <i>\n Here is some bold italic text\n </i>\n </b>\n </p>\n \
                   <p style=\"font-size:16pt\">\n This text uses default text state parameters but \
                   changes the font size to 16.\n </p>\n</body>"
                .to_owned(),
            beside: "/DA (/Helv 9 Tf 1 0 0 rg) /DS (font: 18pt Arial; color: #000)",
            sheet: "font-size: 18pt; font-family: Arial, Helvetica; color: #000",
            reads: "Here is some bold italic text This text uses default text state parameters \
                    but changes the font size to 16.",
            is_drawn: false,
        },
        Shown {
            what: "every property of Table 226",
            rich: body(
                " style=\"font-size:12.0pt;text-align:right;color:#E52237;font-weight:normal;\
                 font-style:normal;font-family:Helvetica,sans-serif;font-stretch:normal\"",
            ) + &format!("<p dir=\"ltr\">One<span style=\"{FONT}\">two")
                + "<span style=\"color:rgb(0,128,255);font-weight:200\">three</span></span></p>\
                 <p style=\"text-align:center\">four<span style=\"vertical-align:+4.0pt\">five\
                 <i style=\"vertical-align:-1pt\">six</i></span><span style=\"vertical-align:-3pt\">\
                 seven</span></p><p style=\"text-decoration:underline\">eight\
                 <b style=\"text-decoration:line-through\">nine</b></p></body>",
            beside: "/DA (/TiRo 30 Tf 0 g) /Q 1",
            sheet: "",
            reads: "Onetwothree fourfivesixseven eightnine",
            is_drawn: true,
        },
        // What the text says nothing of is as its `/DA` and its `/Q` say it, in the font of the
        // form's that the one names.
        Shown {
            what: "a text that says nothing of its looks",
            rich: body("") + "<p>AA A</p><p>A</p></body>",
            beside: "/DA (/Cv 20 Tf 0 0.4 0.8 rg) /Q 2",
            sheet: "font-size: 20pt; font-family: Curvy, Helvetica; color: rgb(0, 102, 204); \
                    text-align: right",
            reads: "AA A A",
            is_drawn: true,
        },
        // The form's fonts are the first that a family is looked for among.
        Shown {
            what: "a family that the form has a font of",
            rich: body("") + "<p>A<span style=\"font-family:'Curvy',serif;color:#00f\">A</span>A</p>\
                 </body>",
            beside: "/DA (/TiBI 30 Tf 0.5 g) /DS (text-align:center)",
            sheet: "font-size: 30pt; font-family: Times; font-weight: bold; font-style: italic; \
                    color: rgb(128, 128, 128); text-align: center",
            reads: "AAA",
            is_drawn: true,
        },
        Shown {
            what: "what 12.7.3.4 has no element for",
            rich: "<html><head><style>em { color: green }</style></head><body><h2>Heading</h2>\
                   <ul><li>one<sup>2</sup></li><li><u>two<sub>3</sub></u> <em>four</em></li></ul>\
                   </body></html>"
                .to_owned(),
            beside: "/DA (/Helv 11 Tf 0 g)",
            sheet: "font-size: 11pt; font-family: Helvetica",
            reads: "Heading one2 two3 four",
            is_drawn: true,
        },
        // More of it than the box has room for is cut at the box's edge, and is there all the
        // same; and a word that is wider than the box goes on past the side.
        Shown {
            what: "a text that is longer than its box",
            rich: body("")
                + "<p style=\"font-size:40pt\">Immeasurably long is what this is, and longer</p>\
                   </body>",
            beside: "/DA (/TiRo 12 Tf 0 g)",
            sheet: "font-size: 12pt; font-family: Times",
            reads: "Immeasurably long is what this is, and longer",
            is_drawn: false,
        },
        Shown {
            what: "a text that is no XML",
            rich: "<body style='color:red'><p>a & b<p>c&nbsp;d<br>e".to_owned(),
            beside: "/DA (/CoBO 14 Tf 0 g)",
            sheet: "font-size: 14pt; font-family: Courier; font-weight: bold; font-style: italic",
            reads: "a & b c d e",
            is_drawn: false,
        },
    ]
}

/// AN-16.2's exit: a free text annotation shows its rich text as the same XHTML is in its box,
/// and reads as that says.
#[test]
fn rich_free_text_renders_as_its_xhtml() {
    for case in shown() {
        let Shown {
            what,
            rich,
            beside,
            sheet,
            reads,
            is_drawn,
        } = case;
        let entries = format!("{beside} /Contents (Something else) /RC {}", string(&rich));
        let (shown, faults) = free_text(what, &entries, &[]);
        let twin = twin(what, &laid(&rich, sheet, INNER));
        let is_drawn = DRAWS_THE_STANDARD_FONTS || is_drawn;
        holds_to(what, &shown, &twin, is_drawn);
        set_as(what, &shown, &twin);
        assert_eq!(words(&read(&shown)), reads, "{what}");
        let page = twin.page(0).expect("the page");
        assert_eq!(read(&shown), page.text().plain_text(), "{what}");
        let is_xml = !rich.contains("&nbsp;");
        let expected = if is_xml {
            vec![]
        } else {
            vec![RichTextFault::NotXml]
        };
        assert_eq!(faults, expected, "{what}");

        // The text may be a stream (7.9.3).
        let stream = [0xEF, 0xBB, 0xBF].into_iter().chain(rich.bytes());
        let stream = stream_object("", &stream.collect::<Vec<u8>>());
        let entries = format!("{beside} /Contents (Something else) /RC {FIRST_OBJECT} 0 R");
        let (streamed, _) = free_text(what, &entries, &[stream]);
        holds_to(what, &streamed, &twin, is_drawn);
    }
}

/// A `/DA` with no size has the text be the largest that is all in its box, by whole points
/// from twelve to four, and what says its own size is that.
#[test]
fn a_rich_text_with_no_size_is_as_large_as_its_box_has_it() {
    let sentence = "How large this is comes of how much there is of it. ";
    let mut sizes = Vec::new();
    for (many, own) in [(1, ""), (7, ""), (12, ""), (60, ""), (3, "font-size:9pt")] {
        let words = sentence.repeat(many);
        let rich = body("") + &format!("<p style=\"{own}\">{words}</p></body>");
        let entries = format!("/DA (/Helv 0 Tf 0 g) /RC {}", string(&rich));
        let (shown, faults) = free_text("a size of none", &entries, &[]);
        assert_eq!(faults, []);
        let mut largest = (4..=12).rev().map(|size| {
            let sheet = format!("font-size: {size}pt; font-family: Helvetica");
            (size, laid(&rich, &sheet, INNER))
        });
        let fits = |laid: &LaidHtml| laid.overflow().iter().all(|past| *past < 1e-6);
        let (size, laid) = largest
            .by_ref()
            .find(|(size, laid)| fits(laid) || *size == 4)
            .expect("the smallest");
        let what = format!("{many} at {size}");
        let twin = twin("sized", &laid);
        holds_to(&what, &shown, &twin, DRAWS_THE_STANDARD_FONTS);
        set_as(&what, &shown, &twin);
        sizes.push(size);
    }
    assert_eq!((sizes[0], sizes[3], sizes[4]), (12, 4, 12), "{sizes:?}");
    assert!(
        sizes[1] < 12 && sizes[2] < sizes[1] && sizes[2] > 4,
        "{sizes:?}"
    );
}

/// A paragraph with nothing in it is a line, whichever way what wrote it has it.
#[test]
fn a_paragraph_with_nothing_in_it_is_a_line() {
    let lines = |blank: &str| body("") + &format!("<p>AA</p>{blank}<p>A</p></body>");
    let sheet = "font-size: 20pt; font-family: Curvy, Helvetica";
    let twin = twin("a blank line", &laid(&lines("<p><br/></p>"), sheet, INNER));
    for blank in [
        "<p></p>",
        "<p/>",
        "<p>&#13;</p>",
        "<p><span> \n </span></p>",
    ] {
        let entries = format!("/DA (/Cv 20 Tf 0 g) /RC {}", string(&lines(blank)));
        let (shown, faults) = free_text(blank, &entries, &[]);
        assert_eq!(faults, [], "{blank}");
        holds_to(blank, &shown, &twin, true);
        set_as(blank, &shown, &twin);
    }
}

/// The box, its border, its callout and how opaque the annotation is are what they are round a
/// text that is not rich.
#[test]
fn a_rich_text_is_in_the_look_that_its_annotation_has() {
    let rich = body("")
        + "<p>A<span style=\"color:#00f\">A</span></p>\
                           <p style=\"opacity:0.5\">AA</p></body>";
    let look = "/DA (/Cv 24 Tf 0 0.5 0 rg) /C [1 1 0.6] /CA 0.5 /IT /FreeTextCallout \
                /CL [30 150 60 145 100 120] /LE /ClosedArrow /RD [10 10 10 30] \
                /BS << /W 3 /S /D /D [6 3] >> /BE << /S /C /I 1 >>";
    let entries = format!("{look} /RC {}", string(&rich));
    let (shown, faults) = free_text("a rich text in a box", &entries, &[]);
    assert_eq!(faults, []);
    let inner = {
        // The box that the text is cut at, as the look has it.
        let content = Look::of(&shown).content;
        let cut = content.split(" re\nW n\n").next().expect("a box");
        let cut = cut.lines().last().expect("its numbers");
        let numbers: Vec<f64> = cut
            .split(' ')
            .map(|n| n.parse().expect("a number"))
            .collect();
        [
            numbers[0],
            numbers[1],
            numbers[0] + numbers[2],
            numbers[1] + numbers[3],
        ]
    };
    let (rest, _) = free_text("the box alone", look, &[]);
    let laid = {
        let mut place = HtmlBox::new(inner);
        place.opacity = 0.5;
        let style = "font-size: 24pt; font-family: Curvy, Helvetica; color: rgb(0, 128, 0)";
        let laid = place.lay_out_with(&rich, &sheet(style), &mut Faces);
        laid.expect("it is laid out")
    };
    let mut editor = rest.editor();
    assert_eq!(editor.flatten_annotations(0), Some(1));
    laid.place(&mut editor, &[0]).expect("it is on the page");
    let twin = saved("a rich text on the box", &rest, &editor);
    // A page has the box put on it as a group, whose colours are rounded once more.
    holds_near("a rich text in a box", &shown, &twin, 1);
}

/// Where there is no rich text to show the plain one is shown as it is without one, and the
/// document says why.
#[test]
fn a_rich_text_that_cannot_be_set_leaves_the_plain_one() {
    let plain = "/DA (/Cv 20 Tf 0 0.4 0.8 rg) /Q 1 /Contents (AA)";
    let (expected, faults) = free_text("the plain text", plain, &[]);
    assert_eq!(faults, []);
    let nothing = body("") + "<p> </p></body>";
    let private = body("") + "<p>A\u{E000}</p></body>";
    let deep = "<body>".to_owned() + &"<b>".repeat(400) + "A" + &"</b>".repeat(400) + "</body>";
    for (what, rich, fault) in [
        ("none", String::new(), None),
        ("an empty one", "()".to_owned(), None),
        ("a null", "null".to_owned(), None),
        (
            "no text at all",
            "12".to_owned(),
            Some(RichTextFault::Unread),
        ),
        ("no words", string(&nothing), Some(RichTextFault::Empty)),
        (
            "a character that no font has",
            string(&private),
            Some(RichTextFault::Undrawn('\u{E000}')),
        ),
        (
            "one that is nested too deep",
            string(&deep),
            Some(RichTextFault::Unread),
        ),
    ] {
        let rich = match rich.as_str() {
            "" => String::new(),
            rich => format!("/RC {rich}"),
        };
        let (shown, faults) = free_text(what, &format!("{plain} {rich}"), &[]);
        holds_to(what, &shown, &expected, true);
        assert_eq!(read(&shown).trim_end(), "AA", "{what}");
        assert_eq!(faults, Vec::from_iter(fault), "{what}");
    }

    // What is not as the text says is told, of a text that is shown.
    let rich = body("")
        + "<p style=\"tab-stops:12pt;font-stretch:condensed\">A\
           <img src=\"http://localhost/a.png\" alt=\"\"/></p></body>";
    let entries = format!("{plain} /RC {}", string(&rich));
    let (shown, faults) = free_text("what is not honoured", &entries, &[]);
    assert_eq!(read(&shown).trim_end(), "A");
    assert_eq!(
        faults,
        [RichTextFault::Styles(2), RichTextFault::Pictures(1)]
    );
}

/// A field of rich text on a page of its own: what its widget and it have, in which box, and
/// what it is filled with.
struct Field {
    what: &'static str,
    /// Its flags beside [`field_flags::RICH_TEXT`].
    flags: i64,
    rect: [f64; 4],
    entries: &'static str,
    value: &'static str,
    rich: String,
}

impl Field {
    /// The page with it on it, filled, and what the document says then of its rich text.
    fn shown(&self) -> (Document, Vec<RichTextFault>) {
        self.filled(field_flags::RICH_TEXT, |editor| {
            editor.fill_rich_text("f", self.value, &self.rich)
        })
    }

    /// The page with it on it as one of plain text, filled with its value.
    fn shown_plainly(&self) -> Document {
        self.filled(0, |editor| editor.fill_field("f", self.value))
            .0
    }

    fn filled(
        &self,
        flags: i64,
        fill: impl FnOnce(&mut DocumentEditor) -> Result<Vec<SkippedWidget>, FillError>,
    ) -> (Document, Vec<RichTextFault>) {
        let mut bodies: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [7 0 R] \
              /DR << /Font << /Cv 4 0 R >> >> >> >>"
                .to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << >> \
                 /Annots [7 0 R] >>",
                SHEET.0, SHEET.1
            )
            .into_bytes(),
        ];
        bodies.extend(curvy_objects());
        let [x0, y0, x1, y1] = self.rect;
        let field = format!(
            "<< /Type /Annot /Subtype /Widget /F 4 /FT /Tx /T (f) /Ff {} /Rect [{x0} {y0} {x1} \
             {y1}] {} >>",
            self.flags | flags,
            self.entries
        );
        bodies.push(field.into_bytes());
        let before = Document::open(pdf_file(&bodies)).expect("the fixture opens");
        let mut editor = before.editor();
        assert_eq!(fill(&mut editor), Ok(Vec::new()), "{}", self.what);
        let warnings = before.warnings().into_iter();
        for warning in warnings.filter(|warning| matches!(warning.kind, WarningKind::RichText(_))) {
            assert_eq!(warning.object.map(|of| of.num), Some(7), "{}", self.what);
        }
        (saved(self.what, &before, &editor), faults(&before))
    }
}

/// How far up and how large the first of the largest letters on the page of `document` are.
fn largest(document: &Document) -> (f64, f64) {
    let text = document.page(0).expect("the page").text();
    let mut largest = (0.0, 0.0);
    for c in text.lines().into_iter().flat_map(|line| &line.chars) {
        if c.size > largest.1 && !c.text.trim().is_empty() {
            largest = (c.origin.1, c.size);
        }
    }
    largest
}

/// `rich` over `style` in `room` as one line by itself is there: with the capitals of its
/// largest letters as far from the foot of the room as from the head.
fn in_the_middle(what: &str, rich: &str, style: &str, room: [f64; 4]) -> Document {
    let style = format!("{style}; white-space: nowrap");
    let (baseline, size) = largest(&twin(what, &laid(rich, &style, room)));
    let [x0, y0, x1, y1] = room;
    let up = (y0 + y1 - 0.72 * size) / 2.0 - baseline;
    twin(what, &laid(rich, &style, [x0, y0 + up, x1, y1 + up]))
}

/// The box of a field of several lines, and that of one of one line; and the room that the
/// text of that is in, two units from the edges.
const LINES: [f64; 4] = [20.0, 20.0, 220.0, 140.0];
const LINE: [f64; 4] = [20.0, 60.0, 220.0, 90.0];
const IN_LINE: [f64; 4] = [22.0, 62.0, 218.0, 88.0];

/// AN-16.3's exit: a field of rich text shows that as the same XHTML is in its widget's box, or
/// where it is of one line, the first of it in the middle of that, and reads as it says.
#[test]
fn rich_fields_render_as_their_xhtml() {
    let of_two = "<p>One <b>two</b> <span style=\"font-size:15pt;color:#00f\">three</span></p>";
    let styled = body("") + of_two + "<p>four</p></body>";
    let first = body("") + of_two + "</body>";
    for (flags, entries, style, is_drawn) in [
        // What nothing says is as the `/DA` and the `/Q` have it.
        (
            field_flags::MULTILINE,
            "/DA (/Helv 11 Tf 1 0 0 rg) /Q 1",
            "font-size: 11pt; font-family: Helvetica; color: #f00; text-align: center",
            false,
        ),
        // The default style is over those.
        (
            field_flags::MULTILINE,
            "/DA (/Helv 11 Tf 1 0 0 rg) /Q 1 \
             /DS (font:italic 13pt 'Times New Roman';text-align:right;color:green)",
            "font-size: 13pt; font-family: Times; font-style: italic; color: green; \
             text-align: right",
            false,
        ),
        // One line is the first, and is broken nowhere.
        (
            0,
            "/DA (/Cv 9 Tf 0 0.4 0.8 rg) /Q 2",
            "font-size: 9pt; font-family: Curvy, Helvetica; color: rgb(0, 102, 204); \
             text-align: right",
            true,
        ),
        (
            0,
            "/DA (/TiRo 8 Tf 0 g) /DS (font-weight:bold;font-style:italic)",
            "font-size: 8pt; font-family: Times; font-weight: bold; font-style: italic",
            false,
        ),
    ] {
        let of_lines = flags == field_flags::MULTILINE;
        let what = format!("{entries} in {}", if of_lines { "lines" } else { "a line" });
        let field = Field {
            what: "a field of rich text",
            flags,
            rect: if of_lines { LINES } else { LINE },
            entries,
            value: "One two three\nfour",
            rich: styled.clone(),
        };
        let (shown, faults) = field.shown();
        assert_eq!(faults, [], "{what}");
        let (twin, reads) = if of_lines {
            (
                twin(&what, &laid(&styled, style, INNER)),
                "One two three four",
            )
        } else {
            (
                in_the_middle(&what, &first, style, IN_LINE),
                "One two three",
            )
        };
        holds_to(&what, &shown, &twin, DRAWS_THE_STANDARD_FONTS || is_drawn);
        set_as(&what, &shown, &twin);
        assert_eq!(words(&read(&shown)), reads, "{what}");
        let page = twin.page(0).expect("the page");
        assert_eq!(read(&shown), page.text().plain_text(), "{what}");
    }
}

/// A field whose `/DA` has no size has its rich text be as large as fits, as a plain one is: by
/// half points from twelve, or from the size whose capitals are as high as a line's room.
#[test]
fn a_rich_field_with_no_size_is_as_large_as_its_box_has_it() {
    let fits = |laid: &LaidHtml| laid.overflow().iter().all(|past| *past < 1e-6);
    let style = |size: f64| format!("font-size: {size}pt; font-family: Helvetica");
    let mut sizes = Vec::new();
    for many in [1, 9, 30] {
        let words = "As many of these as there are. ".repeat(many);
        let rich = body("") + &format!("<p>{words}<i>And one</i></p></body>");
        let field = Field {
            what: "a field with no size",
            flags: field_flags::MULTILINE,
            rect: LINES,
            entries: "/DA (/Helv 0 Tf 0 g)",
            value: "As many",
            rich: rich.clone(),
        };
        let halves = (2..=24).rev().map(|half| f64::from(half) / 2.0);
        let mut laid = halves.map(|size| (size, laid(&rich, &style(size), INNER)));
        let (size, laid) = laid.find(|(_, laid)| fits(laid)).expect("one fits");
        let (shown, faults) = field.shown();
        assert_eq!(faults, []);
        let what = format!("{many} at {size}");
        let twin = twin("sized", &laid);
        holds_to(&what, &shown, &twin, DRAWS_THE_STANDARD_FONTS);
        set_as(&what, &shown, &twin);
        sizes.push(size);
    }
    assert!(
        sizes[0] == 12.0 && sizes[1] < 12.0 && sizes[2] < sizes[1],
        "{sizes:?}"
    );

    let mut sizes = Vec::new();
    for (text, height) in [
        ("Short", 30.0),
        ("Short", 14.0),
        ("Far too long to be of its size", 30.0),
    ] {
        let rich = body("") + &format!("<p>{}<b>.</b></p></body>", text.repeat(2));
        let [x0, y0, x1, _] = LINE;
        let field = Field {
            what: "a line with no size",
            flags: 0,
            rect: [x0, y0, x1, y0 + height],
            entries: "/DA (/Helv 0 Tf 0 g)",
            value: "Short",
            rich: rich.clone(),
        };
        let room = [x0 + 2.0, y0 + 2.0, x1 - 2.0, y0 + height - 2.0];
        let mut size = ((height - 4.0) * 0.72).min(12.0);
        let is_across = |size| {
            let style = style(size) + "; white-space: nowrap";
            let [left, _, right, _] = laid(&rich, &style, room).overflow();
            left.max(right) < 1e-6
        };
        while !is_across(size) {
            size -= 0.5;
        }
        let (shown, faults) = field.shown();
        assert_eq!(faults, []);
        let what = format!("{text} at {size}");
        let twin = in_the_middle("a line with no size", &rich, &style(size), room);
        holds_to(&what, &shown, &twin, DRAWS_THE_STANDARD_FONTS);
        set_as(&what, &shown, &twin);
        sizes.push(size);
    }
    assert!(
        sizes[0] == 12.0 && sizes[1] < 8.0 && sizes[2] < 12.0,
        "{sizes:?}"
    );
}

/// What says its own size is that whatever its box has room for, and what does not is then as
/// large as it can be: no smaller for a word that is past the edge at any size.
#[test]
fn what_is_too_large_by_itself_makes_nothing_smaller() {
    let rich = body("") + "<p>A <span style=\"font-size:60pt\">AAAAAAAAA</span></p><p>A</p></body>";
    let field = Field {
        what: "a word of its own size",
        flags: field_flags::MULTILINE,
        rect: LINES,
        entries: "/DA (/Cv 0 Tf 0 g)",
        value: "A",
        rich: rich.clone(),
    };
    let (shown, faults) = field.shown();
    assert_eq!(faults, []);
    let style = "font-size: 12pt; font-family: Curvy, Helvetica";
    let laid = laid(&rich, style, INNER);
    assert!(laid.overflow()[2] > 1.0, "{:?}", laid.overflow());
    let twin = twin("a word of its own size", &laid);
    holds_to("a word of its own size", &shown, &twin, true);
}

/// The ground, the border and the turn of a widget are those that it has round a value that is
/// not rich, and the text is cut at the room that a value has.
#[test]
fn a_rich_field_is_in_the_box_that_its_widget_has() {
    let rich = body("") + "<p>A<span style=\"color:#00f\">A</span></p></body>";
    let content = |rect, entries, is_rich: bool| {
        let field = Field {
            what: "a field in a box",
            flags: 0,
            rect,
            entries,
            value: "AA",
            rich: rich.clone(),
        };
        let shown = if is_rich {
            let (shown, faults) = field.shown();
            assert_eq!(faults, []);
            shown
        } else {
            field.shown_plainly()
        };
        let content = Look::of(&shown).content;
        let (face, text) = content.split_once("/Tx BMC\n").expect("a value");
        (face.to_owned(), text.to_owned())
    };
    let upright = "/DA (/Cv 12 Tf 0 0.5 0 rg) /MK << /BG [1 1 0.6] /BC [1 0 0] >> \
                   /BS << /W 3 /S /B >>";
    let turned = "/DA (/Cv 12 Tf 0 0.5 0 rg) /MK << /BG [1 1 0.6] /BC [1 0 0] /R 90 >> \
                  /BS << /W 3 /S /B >>";
    let (face, text) = content([20.0, 20.0, 130.0, 90.0], upright, true);
    let (plain, _) = content([20.0, 20.0, 130.0, 90.0], upright, false);
    assert_eq!(face, plain);
    assert!(face.contains("1 1 0.6 rg"), "{face}");
    // The border and its band are six units, and the text is twice as far in.
    assert!(text.starts_with("q\n12 12 86 46 re\nW n\n"), "{text}");
    // What is in a widget that is turned is laid out in its box as that then stands.
    let on_end = content([20.0, 20.0, 90.0, 130.0], turned, true);
    assert_eq!(on_end, (face, text));
}

/// A field says its value where its rich text says no more, and where that cannot be set,
/// which the document says of the field.
#[test]
fn a_rich_field_that_cannot_be_set_says_its_value() {
    let plain = body("") + "<p>AA</p></body>";
    let private = body("") + "<p>A\u{E000}</p></body>";
    let nothing = body("") + "<p> </p></body>";
    let marked = body("") + "<p><b>AA</b></p></body>";
    for (what, flags, rich, fault) in [
        (
            "a character that no font has",
            0,
            &private,
            RichTextFault::Undrawn('\u{E000}'),
        ),
        ("no words", 0, &nothing, RichTextFault::Empty),
        ("a comb", field_flags::COMB, &marked, RichTextFault::Unset),
    ] {
        let field = Field {
            what,
            flags,
            rect: LINE,
            entries: "/DA (/Cv 12 Tf 0 0.4 0.8 rg) /MaxLen 4",
            value: "AA",
            rich: rich.clone(),
        };
        let (shown, faults) = field.shown();
        let plainly = field.shown_plainly();
        assert_eq!(
            Look::of(&shown).content,
            Look::of(&plainly).content,
            "{what}"
        );
        assert_eq!(faults, [fault], "{what}");
    }
    // One that says its value alone is laid out as rich text is where a style is beside it, and
    // as plain text is where there is none, whoever wrote it.
    let field = |entries| Field {
        what: "no more than its value",
        flags: 0,
        rect: LINE,
        entries,
        value: "AA",
        rich: plain.clone(),
    };
    let styled = "/DA (/Cv 12 Tf 0 0.4 0.8 rg) /DS (color:red)";
    let (shown, _) = field(styled).shown();
    let twin = in_the_middle(
        "a style beside it",
        &plain,
        "font-size: 12pt; font-family: Curvy, Helvetica; color: red",
        IN_LINE,
    );
    holds_to("a style beside it", &shown, &twin, true);
    // What an editor writes for a value that it is given is that value.
    let unstyled = field("/DA (/Cv 12 Tf 0 0.4 0.8 rg)");
    let (filled, faults) = unstyled.filled(field_flags::RICH_TEXT, |editor| {
        editor.fill_field("f", "AA")
    });
    assert_eq!(faults, []);
    let plainly = unstyled.shown_plainly();
    assert_eq!(Look::of(&filled).content, Look::of(&plainly).content);
}

/// Where a line of a page is: how far up the first of its largest letters are, and how large
/// those are.
type LineAt = (f64, f64);

/// How far over a line the first baseline of what stands by it is, by where the first of its
/// lines is in a box, and the last.
type Up = fn([LineAt; 2]) -> f64;

/// The middle of a line that is drawn, and how many degrees it is turned by.
type Middle = ([f64; 2], f64);

/// The first and the last of the lines on the page of `document`.
fn outer_lines(document: &Document) -> [LineAt; 2] {
    let text = document.page(0).expect("the page").text();
    let mut lines = text.lines().into_iter().map(|line| {
        let mut largest = (0.0, 0.0);
        for c in line.chars.iter().filter(|c| !c.text.trim().is_empty()) {
            if c.size > largest.1 {
                largest = (c.origin.1, c.size);
            }
        }
        largest
    });
    let first = lines.next().expect("a line");
    [first, lines.next_back().unwrap_or(first)]
}

/// `rich` over `style` in lines of its own, each centred over the one below: in a box that has
/// room for them, turned by `turn` degrees with the line that it is on, whose middle it is over
/// or about at `at`, with its first baseline `up` over the line.
fn on_a_line(what: &str, (rich, style): (&str, &str), (at, turn): Middle, up: Up) -> Document {
    let sheet = sheet(&format!("{style}; white-space: nowrap; text-align: center"));
    let laid = |place: &HtmlBox| {
        let laid = place.lay_out_with(rich, &sheet, &mut Faces);
        laid.expect("it is laid out")
    };
    let measured = laid(&HtmlBox::new([0.0, 0.0, 1.0, 1.0]));
    let [left, foot, right, top] = measured.overflow();
    // A point more on every side than they take: a letter at the edge of a box is cut there.
    let (width, height) = (3.0 + left + right, 3.0 + foot + top);
    let alone = laid(&HtmlBox::new([0.0, 0.0, width, height]));
    let ends = outer_lines(&twin(what, &alone));
    // How far the middle of the box is over the line.
    let over = up(ends) - ends[0].0 + height / 2.0;
    let (sin, cos) = turn.to_radians().sin_cos();
    let middle = [at[0] - over * sin, at[1] + over * cos];
    let mut place = HtmlBox::new([
        middle[0] - width / 2.0,
        middle[1] - height / 2.0,
        middle[0] + width / 2.0,
        middle[1] + height / 2.0,
    ]);
    place.rotation = turn;
    twin(what, &laid(&place))
}

/// How far over a line the first baseline of what is about it is: as much of the capitals of
/// the first line, or of what is from there to the last baseline, is over it as under it.
fn about([first, last]: [LineAt; 2]) -> f64 {
    ((first.0 - last.0) - 0.72 * first.1) / 2.0
}

/// How far over a line the first baseline of what stands on top of it is: the last is a quarter
/// of its size over it.
fn on_top([first, last]: [LineAt; 2]) -> f64 {
    0.25 * last.1 + first.0 - last.0
}

/// AN-16.2c's exit: what a line, a dimension and a pop-up's window say is their rich text, as
/// the same XHTML is laid out by itself, and reads as that says.
#[test]
fn rich_captions_and_windows_render_as_their_xhtml() {
    let rich = body("")
        + "<p>AA <b style=\"font-size:15pt;color:#00f\">A</b></p>\
           <p>A<span style=\"text-decoration:underline\">AAA</span>\
           <span style=\"font-size:7pt\">A</span></p></body>";
    let da = "/DA (/Cv 10 Tf 0 0.4 0.8 rg)";
    let style = "font-size: 10pt; font-family: Curvy, Helvetica; color: rgb(0, 102, 204)";
    let slanted = 100f64.atan2(200.0).to_degrees();
    let line = |l: &str| format!("/Subtype /Line /L [{l}] /Cap true");
    let cases: [(&str, String, Middle, Up); 5] = [
        (
            "in a line",
            line("20 80 220 80"),
            ([120.0, 80.0], 0.0),
            about,
        ),
        (
            "on top of a line that is drawn upward",
            line("120 20 120 140") + " /CP /Top",
            ([120.0, 80.0], 90.0),
            on_top,
        ),
        // It reads up the line, whichever way that was drawn; and is moved as it reads.
        (
            "on a slope",
            line("220 130 20 30") + " /CO [0 6]",
            ([120.0, 80.0], slanted),
            |ends| about(ends) + 6.0,
        ),
        (
            "over a dimension's longest side",
            "/Subtype /PolyLine /IT /PolyLineDimension /Vertices [20 20 20 60 220 60]".to_owned(),
            ([120.0, 60.0], 0.0),
            on_top,
        ),
        (
            "in a dimension's middle",
            "/Subtype /Polygon /IT /PolygonDimension /Vertices [20 20 220 20 220 100 20 100]"
                .to_owned(),
            ([120.0, 60.0], 0.0),
            about,
        ),
    ];
    for (what, shape, place, up) in cases {
        // The line itself is not drawn: it has no width.
        let dict = format!(
            "<< /Type /Annot {shape} /Rect [0 0 240 160] /BS << /W 0 >> {da} \
             /Contents (Something else) /RC {} >>",
            string(&rich)
        );
        let (shown, faults) = annotated(what, &dict, &[]);
        assert_eq!(faults, [], "{what}");
        let twin = on_a_line(what, (&rich, style), place, up);
        holds_near(what, &shown, &twin, 1);
        set_as(what, &shown, &twin);
        assert_eq!(words(&read(&shown)), "AA A AAAAA", "{what}");
    }
    holds_a_window();
}

/// The page with the window of a pop-up in `rect` on it, over a note that has `note`, and what
/// the document says then of its rich text.
fn window(what: &str, rect: [f64; 4], note: &str) -> (Document, Vec<RichTextFault>) {
    let [x0, y0, x1, y1] = rect;
    let note = format!("<< /Type /Annot /Subtype /Text /Rect [0 0 20 20] /T (AAA) {note} >>");
    let popup = format!(
        "<< /Type /Annot /Subtype /Popup /Rect [{x0} {y0} {x1} {y1}] /Parent {FIRST_OBJECT} 0 R >>"
    );
    let objects = [note.into_bytes(), popup.into_bytes()];
    let file = page_file(SHEET, "/DA (/Cv 20 Tf 1 0 0 rg)", &objects);
    let before = Document::open(file).expect("the fixture opens");
    let mut editor = before.editor();
    let popup = ObjRef {
        num: FIRST_OBJECT + 1,
        gen: 0,
    };
    let window = editor.add_popup_window(popup).expect("it has a window");
    editor
        .stamp(0, window, StampPlacement::Over)
        .expect("the window is on the page");
    (saved(what, &before, &editor), faults(&before))
}

/// Holds the window of a pop-up to having the rich text of its note where it would have its
/// `/Contents`.
fn holds_a_window() {
    let rich = body("")
        + "<p>AA <b style=\"font-size:15pt;color:#00f\">A</b> \
           <span style=\"font-family:'Times New Roman'\">of the note</span></p><ul><li>AAAA</li></ul>\
           <p style=\"text-align:right\">A</p></body>";
    let rect = [20.0, 20.0, 220.0, 140.0];
    // Four units in from its sides and from the bar at its head, which is sixteen high, and one
    // from its foot.
    let room = [24.0, 21.0, 216.0, 120.0];
    let note = format!("/Contents (Something else) /RC {}", string(&rich));
    let (shown, said) = window("a window", rect, &note);
    assert_eq!(said, []);
    let style = "font-size: 9pt; font-family: Curvy, Helvetica";
    let (rest, _) = window("a window with nothing in it", rect, "");
    let mut editor = rest.editor();
    let laid = laid(&rich, style, room);
    laid.place(&mut editor, &[0]).expect("it is on the page");
    let twin = saved("a window with a box on it", &rest, &editor);
    holds_near("a window", &shown, &twin, 1);
    let text = |document: &Document| document.page(0).expect("the page").text();
    same_letters("a window", &text(&shown), &text(&twin));
    assert_eq!(
        words(&text(&shown).plain_text()),
        "AAA AA A of the note AAAA A"
    );
}

/// The same words in the same font are where they would be if they were not rich; and one that
/// cannot be set leaves the `/Contents`, in a window too.
#[test]
fn a_rich_caption_is_where_a_plain_one_is() {
    let line = |rich: &str| {
        let dict = format!(
            "<< /Type /Annot /Subtype /Line /L [30 40 210 130] /Rect [0 0 240 160] /Cap true \
             /DA (/Cv 12 Tf 1 0 0 rg) /Contents (AAAA\\nAA) {rich} >>"
        );
        annotated("a caption", &dict, &[])
    };
    let text = |document: &Document| {
        let page = document.page(0).expect("the page");
        page.annotation_text(0).expect("it is drawn")
    };
    let (plain, _) = line("");
    let content = |document: &Document| Look::of(document).content;
    // A line ends where its paragraph does, or at a line feed where those are kept.
    for lines in [
        "<p><span>AAAA</span></p><p>AA</p>",
        "<p>AAAA<br/>AA</p>",
        "<p style=\"white-space:pre\">AAAA\nAA</p>",
        "<p style=\"white-space:pre-line\">AA<i>AA \t\n</i>  A<b>A</b></p>",
    ] {
        let rich = string(&(body("") + lines + "</body>"));
        // The lines of plain text are 1.15 of its size apart.
        let (shown, faults) = line(&format!("/DS (line-height:1.15) /RC {rich}"));
        assert_eq!(faults, [], "{lines}");
        // Its font is the same program, which a rich text has a part of under a name of its own.
        same_places(lines, &text(&shown), &text(&plain));
        // The line has the same gap in it.
        let gap = |document: &Document| content(document).split("S\n").next().map(str::to_owned);
        assert_eq!(gap(&shown), gap(&plain), "{lines}");
    }

    let private = body("") + "<p>A\u{E000}</p></body>";
    let nothing = body("") + "<p> </p></body>";
    for (rich, fault) in [
        (&private, RichTextFault::Undrawn('\u{E000}')),
        (&nothing, RichTextFault::Empty),
    ] {
        let (shown, faults) = line(&format!("/RC {}", string(rich)));
        assert_eq!(content(&shown), content(&plain));
        assert_eq!(faults, [fault]);
        let note = format!("/Contents (AAAA) /RC {}", string(rich));
        let rect = [20.0, 20.0, 220.0, 140.0];
        let (shown, _) = window("a window", rect, &note);
        let (plain, _) = window("a window", rect, "/Contents (AAAA)");
        assert_eq!(Look::stamped(&shown).content, Look::stamped(&plain).content);
    }
}
