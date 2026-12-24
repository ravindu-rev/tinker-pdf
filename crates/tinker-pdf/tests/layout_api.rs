//! A layout made in code (`docs/features/creation.md`, *A layout made in code*).
//!
//! Each element is held to the markup that says the same, written as its author would
//! write it with its rules in a sheet: the two are one document, to the byte. Two that
//! are equal may both be wrong, so what a layout is worked out to be by hand is held
//! beside them.

mod epub_support;
mod pagination_support;
mod render_support;
mod written_support;

use std::path::PathBuf;

use epub_support::typeface::Face;
use pagination_support::{chars, content, drawn, report, saved};
use render_support::ink;
use tinker_pdf::epub::read::{Resources, Unavailable};
use tinker_pdf::epub::xhtml::MarkupDefect;
use tinker_pdf::epub::Limits;
use tinker_pdf::layout_api::{
    Align, Block, Break, Division, Edges, Font, Image, Inline, Layout, LayoutError, Length, Line,
    Paragraph, Rule, Span, Style,
};
use tinker_pdf::{
    ArchiveWarning, Color, Document, DocumentBuilder, FromHtml, HtmlBox, LaidHtml, PageBox,
    WriteMode,
};
use written_support::authored;

/// The box on a page that a pair is laid out in as well.
const PLACE: [f64; 4] = [40.0, 90.0, 260.0, 310.0];

const RED: Color = Color::rgb(160, 32, 32);
const BLUE: Color = Color::rgb(32, 96, 192);

/// A face of a family that the repository has.
fn serif(which: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tinker-pdf-font/data/liberation")
        .join(format!("LiberationSerif-{which}.ttf"));
    std::fs::read(path).expect("a committed face")
}

/// A face whose letters are all half an em wide, and reach eight tenths of one above
/// the baseline and two below it.
fn plain() -> Vec<u8> {
    let covers: String = (' '..='~').collect();
    Face::new("Plain", &covers).build()
}

/// A picture of `width` by `height` samples, in three colours.
fn picture(width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (f64::from(width), f64::from(height));
    let mut builder = DocumentBuilder::new();
    builder.add_page(w, h, |page| {
        let third = w / 4.0;
        page.raw(
            format!("1 0 0 rg 0 0 {third} {h} re f 0 0.6 0 rg {third} 0 {third} {h} re f\n")
                .as_bytes(),
        );
        page.raw(format!("0 0 1 rg {} 0 {third} {h} re f\n", 2.0 * third).as_bytes());
    });
    let page = authored("a picture", builder.finish());
    drawn(&page, 0).to_png().expect("a picture")
}

/// What markup and styles may name.
struct Shelf;

impl Resources for Shelf {
    fn fetch(
        &mut self,
        _: &str,
        reference: &str,
        _: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        let bytes = match reference {
            "regular.ttf" => serif("Regular"),
            "bold.ttf" => serif("Bold"),
            "italic.ttf" => serif("Italic"),
            "plain.ttf" => plain(),
            "seal.png" => picture(16, 8),
            "tall.png" => picture(12, 40),
            _ => return Err(Unavailable::Missing),
        };
        Ok((reference.to_owned(), bytes))
    }
}

/// A document of markup: a body, and the attributes of the whole of it.
fn markup(attributes: &str, title: &str, body: &str) -> String {
    format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"{attributes}><head><title>{title}</title>\
         </head><body>{body}</body></html>"
    )
}

/// The same with a style sheet in its head, which is where a layout has its faces.
fn headed(html: &str, sheet: &str) -> String {
    html.replace("</head>", &format!("<style>{sheet}</style></head>"))
}

/// A page with `laid` on it, written.
#[track_caller]
fn placed(laid: &LaidHtml) -> Vec<u8> {
    let page = report("a page to put a box on", 1, false);
    let mut editor = page.editor();
    laid.place(&mut editor, &[0]).expect("it is put there");
    let made = saved("a box on a page", &page, &editor, WriteMode::Rewrite);
    made.cos().bytes().to_vec()
}

/// Holds `layout` to `html` under `css`, a body that says nothing of its margin having
/// none. The two are one document, to the byte: on pages of 220 by 260 points, none of
/// which is blank, and in a box on a page that is there.
#[track_caller]
fn pair(label: &str, layout: &Layout, html: &str, css: &str) -> Document {
    let css = format!("body {{ margin: 0 }} {css}");
    let page = PageBox::new(220.0, 260.0).with_margin(12.0);

    let (builder, report) = layout.pages_with(page, &mut Shelf).expect("it is laid out");
    let made = authored(label, builder.finish());
    let twin = DocumentBuilder::from_html_with(html, &css, page, &mut Shelf);
    let (builder, twin_report) = twin.expect("the markup is laid out");
    let twin = authored(label, builder.finish());
    assert_eq!(report.warnings(), twin_report.warnings(), "{label}");
    assert_eq!(made.page_count(), twin.page_count(), "{label}");
    for index in 0..made.page_count() {
        assert_eq!(
            content(&made, index),
            content(&twin, index),
            "{label}, page {index}"
        );
        // A build with no faces of its own draws nothing for a text that names none.
        assert!(
            !chars(&made, index).is_empty() || ink(&drawn(&made, index)) > 0,
            "{label}, page {index} is blank"
        );
    }
    // Their fonts, pictures and structure trees.
    assert!(
        made.cos().bytes() == twin.cos().bytes(),
        "{label}: past the pages"
    );

    let place = HtmlBox::new(PLACE);
    let boxed = layout
        .in_box_with(&place, &mut Shelf)
        .expect("it is laid out");
    let twin = place.lay_out_with(html, &css, &mut Shelf);
    let twin = twin.expect("the markup is laid out");
    assert_eq!(
        boxed.report().warnings(),
        twin.report().warnings(),
        "{label}"
    );
    assert_eq!(boxed.overflow(), twin.overflow(), "{label}");
    assert!(placed(&boxed) == placed(&twin), "{label}: in a box");
    made
}

/// **A layout made in code is the document that the same layout in HTML is**:
/// paragraphs, headings and what goes in their lines, divisions with their boxes, and
/// pictures and breaks among them.
#[test]
fn blocks_equal_their_html() {
    let bold = || Style::new().bold();
    let words = Layout::new()
        .title("Of <text> & more")
        .language("en")
        .add(Paragraph::heading(1, "One & <two>").id("top"))
        .add(
            Paragraph::new("plain ")
                .add(Span::new("bold").style(bold()))
                .add(", ")
                .add(
                    Span::new("lean ")
                        .style(Style::new().italic())
                        .add(Span::new("and red").style(Style::new().color(RED).underline())),
                )
                .add(Inline::line_break())
                .add("after\n   a &amp; break"),
        )
        .add(
            Paragraph::new(Span::new("a site").link("https://example.org/a?b=1&c=2"))
                .add(" and ")
                .add(Span::new("the top").link("#top")),
        )
        .add("text by itself ")
        .add(Span::new("and part of it").style(bold()))
        .add_all((0..=9).map(|level| Paragraph::heading(level, format!("level {level}"))));
    let html = markup(
        " lang=\"en\"",
        "Of &lt;text&gt; &amp; more",
        "<h1 id=\"top\">One &amp; &lt;two&gt;</h1>\
         <p>plain <span class=\"b\">bold</span>, <span class=\"i\">lean <span class=\"r\">and red\
         </span></span><br/>after a &amp;amp; break</p>\
         <p><a href=\"https://example.org/a?b=1&amp;c=2\">a site</a> and <a href=\"#top\">the top\
         </a></p>text by itself <span class=\"b\">and part of it</span>\
         <h1>level 0</h1><h1>level 1</h1><h2>level 2</h2><h3>level 3</h3><h4>level 4</h4>\
         <h5>level 5</h5><h6>level 6</h6><h6>level 7</h6><h6>level 8</h6><h6>level 9</h6>",
    );
    let css = ".b { font-weight: bold } .i { font-style: italic }
        .r { color: #a02020; text-decoration: underline }";
    let made = pair("paragraphs and headings", &words, &html, css);
    let text = made.page(0).expect("a page").text().plain_text();
    assert!(text.contains("after a &amp; break"), "{text}");
    assert_eq!(made.metadata().title.as_deref(), Some("Of <text> & more"));

    let boxes = Layout::new()
        .style(Style::new().font_size(10.0).line_height(1.25).color(BLUE))
        .add(
            Division::new()
                .style(
                    Style::new()
                        .margin(Edges::sides(6.0, 10.0))
                        .padding(Edges {
                            left: Length::Em(1.5),
                            ..Edges::all(4.0)
                        })
                        .border(Rule::solid(1.5).color(RED))
                        .border_left(Rule::of(Line::Double, 4.5))
                        .background(Color::rgb(244, 240, 224))
                        .rounded(5.0),
                )
                .add(Paragraph::new("first").style(Style::new().align(Align::Center)))
                .add(Paragraph::new("second").style(Style::new().align(Align::End).margin(0.0)))
                .add(Division::new().add("text beside ").add(Span::new("text"))),
        )
        .add(
            Paragraph::new("  kept   as it is\n  written  ").style(
                Style::new()
                    .keep_white_space()
                    .width(Length::Percent(60.0))
                    .centered()
                    .indent(-6.0)
                    .padding(Edges::sides(0.0, 6.0))
                    .border_top(Rule::of(Line::Dotted, 2.0))
                    .border_bottom(Rule::of(Line::Dashed, 1.0)),
            ),
        )
        .add(Division::new().add_all(["one", "two"].map(|text| {
            Paragraph::new(text).style(Style::new().margin_top(9.0).margin_bottom(3.0))
        })))
        .add(
            Division::new().style(
                Style::new()
                    .height(12.0)
                    .max_width(90.0)
                    .margin_left(30.0)
                    .background(BLUE),
            ),
        );
    let html = markup(
        "",
        "",
        "<div class=\"note\"><p class=\"mid\">first</p><p class=\"end\">second</p>\
         <div>text beside <span>text</span></div></div>\
         <p class=\"kept\">  kept   as it is\n  written  </p>\
         <div><p class=\"n\">one</p><p class=\"n\">two</p></div><div class=\"bar\"></div>",
    );
    let css = "body { font-size: 10pt; line-height: 1.25; color: #2060c0 }
        .note { margin: 6pt 10pt; padding: 4pt 4pt 4pt 1.5em; border: 1.5pt solid #a02020;
          border-left: 4.5pt double; background: #f4f0e0; border-radius: 5pt }
        .mid { text-align: center } .end { text-align: end; margin: 0 }
        .kept { white-space: pre-wrap; width: 60%; margin-left: auto; margin-right: auto;
          text-indent: -6pt; padding: 0 6pt; border-top: 2pt dotted; border-bottom: 1pt dashed }
        .n { margin-top: 9pt; margin-bottom: 3pt }
        .bar { height: 12pt; max-width: 90pt; margin-left: 30pt; background: #2060c0 }";
    pair("divisions and their boxes", &boxes, &html, css);

    let (seal, tall) = (Image::new(picture(16, 8)), Image::new(picture(12, 40)));
    let pictures = Layout::new()
        .language("en")
        .add(
            Paragraph::new("a ")
                .add(seal.clone().alt("a seal & more"))
                .add(" b ")
                .add(tall.clone().decorative().style(Style::new().height(12.0))),
        )
        .add(
            seal.clone()
                .alt("a seal")
                .style(Style::new().width(60.0).centered()),
        )
        .add(
            Division::new()
                .add(tall)
                .add("under it")
                .add(seal.decorative()),
        );
    let html = markup(
        " lang=\"en\"",
        "",
        "<p>a <img src=\"seal.png\" alt=\"a seal &amp; more\"/> b <img src=\"tall.png\" alt=\"\" \
         class=\"low\"/></p><img class=\"block wide\" src=\"seal.png\" alt=\"a seal\"/>\
         <div><img class=\"block\" src=\"tall.png\"/>under it<img class=\"block\" src=\"seal.png\" \
         alt=\"\"/></div>",
    );
    let css = ".low { height: 12pt } .block { display: block }
        .wide { width: 60pt; margin-left: auto; margin-right: auto }";
    pair("pictures", &pictures, &html, css);

    let broken = Layout::new()
        .add(Break::Page)
        .add(Paragraph::new("first"))
        .add(Break::Page)
        .add(
            Division::new()
                .style(Style::new().border(Rule::solid(1.0)))
                .add(Paragraph::new("second"))
                .add(Break::Page)
                .add(Paragraph::new("third")),
        )
        .add(Break::Page)
        .add(Break::Page)
        .add("fourth");
    let html = markup(
        "",
        "",
        "<div class=\"new\"></div><p>first</p><div class=\"new\"></div>\
         <div class=\"box\"><p>second</p><div class=\"new\"></div><p>third</p></div>\
         <div class=\"new\"></div><div class=\"new\"></div>fourth",
    );
    let css = ".new { break-before: page } .box { border: 1pt solid }";
    let made = pair("breaks", &broken, &html, css);
    let texts = (0..made.page_count()).map(|page| {
        let text = made.page(page).expect("a page").text().plain_text();
        text.trim().to_owned()
    });
    assert_eq!(
        texts.collect::<Vec<_>>(),
        ["first", "second", "third", "fourth"]
    );
}

/// **A face, a language, a direction, a class and a sheet are those of the markup** that
/// has them.
#[test]
fn what_a_layout_is_set_in_equals_its_html() {
    let named = |family: &str| Style::new().font_family(family);
    let faces = Layout::new()
        .font(Font::new("Own \"serif\" \\ 1", serif("Regular")))
        .font(Font::new("Own \"serif\" \\ 1", serif("Bold")).bold())
        .font(Font::new("Own \"serif\" \\ 1", serif("Italic")).italic())
        .font(Font::new("Heavy", serif("Bold")).weights(500..=900))
        .font(Font::new("Heavy", serif("Regular")))
        .style(named(r#""Own \"serif\" \\ 1", serif"#))
        .add(
            Paragraph::new("regular ")
                .add(Span::new("bold ").style(Style::new().bold()))
                .add(Span::new("italic").style(Style::new().italic())),
        )
        .add_all(
            [400, 600, 900]
                .map(|weight| Paragraph::new("heavy or not").style(named("Heavy").weight(weight))),
        );
    let html = markup(
        "",
        "",
        "<p>regular <span class=\"b\">bold </span><span class=\"i\">italic</span></p>\
         <p class=\"h\" style=\"font-weight: 400\">heavy or not</p>\
         <p class=\"h\" style=\"font-weight: 600\">heavy or not</p>\
         <p class=\"h\" style=\"font-weight: 900\">heavy or not</p>",
    );
    let rules = r#"@font-face { font-family: 'Own "serif" \\ 1'; src: url(regular.ttf) }
        @font-face { font-family: 'Own "serif" \\ 1'; font-weight: bold; src: url(bold.ttf) }
        @font-face { font-family: 'Own "serif" \\ 1'; font-style: italic; src: url(italic.ttf) }
        @font-face { font-family: Heavy; font-weight: 500 900; src: url(bold.ttf) }
        @font-face { font-family: Heavy; src: url(regular.ttf) }"#;
    let css = r#"body { font-family: 'Own "serif" \\ 1', serif } .h { font-family: Heavy }
        .b { font-weight: bold } .i { font-style: italic }"#;
    let made = pair("faces", &faces, &headed(&html, rules), css);
    let fonts = made.fonts();
    assert!(fonts.iter().all(|font| font.is_embedded()), "{fonts:?}");

    let own = || Font::new("Own", serif("Regular"));
    let rule = "@font-face { font-family: Own; src: url(regular.ttf) }";
    let sheet = "p { margin: 0 0 4pt; color: #a02020 } .loud { letter-spacing: 2pt }
        .loud.wide { padding-left: 9pt } #only { background: #e0e040 }
        body { font-family: Own; font-size: 11pt }";
    let known = Layout::new()
        .font(own())
        .language("en-GB")
        .stylesheet(sheet)
        .add(Paragraph::new("plain"))
        .add(Paragraph::new("loud").class("loud"))
        .add(Paragraph::new("loud and wide").class("loud").class("wide"))
        .add(Paragraph::new("the only one").id("other").id("only"))
        .add(
            Paragraph::new("in blue, ")
                .add(Span::new("auf deutsch").language("de"))
                .language("fr")
                .style(Style::new().color(BLUE)),
        )
        .add(
            Division::new()
                .language("he")
                .style(Style::new().right_to_left())
                .add(Paragraph::new("from the right (1)"))
                .add(Paragraph::new("to the left").style(Style::new().align(Align::Left))),
        );
    let html = markup(
        " lang=\"en-GB\"",
        "",
        "<p>plain</p><p class=\"loud\">loud</p><p class=\"loud wide\">loud and wide</p>\
         <p id=\"only\">the only one</p><p lang=\"fr\" class=\"blue\">in blue, <span lang=\"de\">\
         auf deutsch</span></p><div lang=\"he\" dir=\"rtl\"><p>from the right (1)</p>\
         <p class=\"left\">to the left</p></div>",
    );
    let html = headed(&html, rule);
    let css = format!("{sheet} .blue {{ color: #2060c0 }} .left {{ text-align: left }}");
    pair("a sheet, languages and a direction", &known, &html, &css);

    // A property that has no method, and one that the caller's own files are named in.
    let declared = Layout::new().font(own()).style(named("Own")).add(
        Paragraph::new("in capitals")
            .style(
                Style::new()
                    .declare("Text-Transform ", " uppercase")
                    .declare("background-image", "url(seal.png)"),
            )
            .style(Style::new().no_wrap().letter_spacing(Length::Em(0.1))),
    );
    let html = headed(&markup("", "", "<p>in capitals</p>"), rule);
    let css = "body { font-family: Own } p { text-transform: uppercase; white-space: nowrap;
        background-image: url(seal.png); letter-spacing: 0.1em }";
    pair("declarations by name", &declared, &html, css);
}

/// Two that do not say the same are not the same, so that a pair says something.
#[test]
fn what_says_something_else_is_something_else() {
    let page = PageBox::new(220.0, 260.0);
    let layout = |size: f64| {
        let text = Paragraph::new("text").style(Style::new().font_size(size));
        let (builder, _) = Layout::new().add(text).pages(page).expect("it is laid out");
        builder.finish()
    };
    let html = |css: &str| {
        let html = markup("", "", "<p>text</p>");
        let made = DocumentBuilder::from_html(html, css, page).expect("it is laid out");
        made.0.finish()
    };
    let twin = html("body { margin: 0 } p { font-size: 9pt }");
    assert!(layout(9.0) == twin);
    assert!(layout(9.5) != twin);
    assert!(
        html("p { font-size: 9pt }") != twin,
        "a body has a margin in HTML"
    );
    assert!(html("body { margin: 0 } p { font-size: 9px }") != twin);
}

/// The rectangles of the elements of `laid` that have an `id`, in points from the lower
/// left corner of the box, to six decimals.
fn places(laid: &LaidHtml) -> Vec<(String, Vec<[f64; 4]>)> {
    let mut places = Vec::new();
    laid.elements(|element| {
        if let Some(id) = element.id() {
            let near = |side: f64| (side * 1e6).round() / 1e6 + 0.0;
            let rects = element.rects().iter().map(|rect| rect.map(near));
            places.push((id.to_owned(), rects.collect()));
        }
    });
    places
}

/// **Lengths are points, and each element is where CSS has it**: worked out here by hand
/// for letters five points wide on lines of fifteen, in a box 220 points wide and as
/// high.
#[test]
fn a_layout_is_where_it_is_worked_out_to_be() {
    let layout = Layout::new()
        .font(Font::new("Plain", plain()))
        .style(
            Style::new()
                .font_family("Plain")
                .font_size(10.0)
                .line_height(1.5),
        )
        .add(
            Paragraph::heading(1, "aaaa")
                .id("title")
                .style(Style::new().font_size(20.0).margin(0.0)),
        )
        .add(
            Paragraph::new("bbbb cccc").id("text").style(
                Style::new()
                    .margin(Edges::sides(8.0, 10.0))
                    .width(Length::Percent(50.0)),
            ),
        )
        .add(
            Division::new()
                .id("note")
                .style(
                    Style::new()
                        .padding(5.0)
                        .border(Rule::solid(1.0))
                        .margin_top(4.0),
                )
                .add(
                    Paragraph::new("dddd")
                        .add(Inline::line_break())
                        .add(Span::new("ee").id("part"))
                        .id("inner")
                        .style(Style::new().margin(3.0)),
                ),
        )
        .add(
            Image::new(picture(16, 8))
                .id("block")
                .style(Style::new().width(30.0)),
        )
        .add(
            Paragraph::new("f ")
                .add(
                    Image::new(picture(16, 8))
                        .id("line")
                        .style(Style::new().height(15.0)),
                )
                .id("around")
                .style(Style::new().margin(0.0)),
        );
    let laid = layout.in_box(&HtmlBox::new(PLACE)).expect("it is laid out");
    assert_eq!(laid.report().warnings(), []);
    assert_eq!(laid.overflow(), [0.0; 4]);
    let expected = [
        // Half as large again as the font: 30 points for 20.
        ("title", [0.0, 190.0, 220.0, 220.0]),
        // Eight points below it, ten in, and half as wide as the box.
        ("text", [10.0, 167.0, 120.0, 182.0]),
        // The larger of the two margins between them, then a border of one point, a
        // padding of five and the margins of what is in it, which do not leave it.
        ("note", [0.0, 111.0, 220.0, 159.0]),
        ("inner", [9.0, 120.0, 211.0, 150.0]),
        // On the second line, whose baseline is ten and a half points under its top: a
        // quarter of an em below that, and eighty-five hundredths above.
        ("part", [9.0, 122.0, 19.0, 133.0]),
        // As much less high as it is less wide.
        ("block", [0.0, 96.0, 30.0, 111.0]),
        // Fifteen points on the baseline of a line that is four and a half below it.
        ("line", [10.0, 81.0, 40.0, 96.0]),
        ("around", [0.0, 76.5, 220.0, 96.0]),
    ];
    let mut found = places(&laid);
    found.sort_by_key(|(id, _)| expected.iter().position(|(name, _)| name == id));
    let expected = expected.map(|(id, rect)| (id.to_owned(), vec![rect]));
    assert_eq!(found, expected);

    // A page begins at its margin, with nothing of HTML's own round it.
    let page = PageBox::new(200.0, 100.0).with_margin(20.0);
    let (builder, report) = layout.pages(page).expect("it is laid out");
    // Two blocks, the note, and the two pictures: each is as much as sixty points hold.
    assert_eq!(report.pages(), 3);
    let made = authored("a layout by hand", builder.finish());
    let first = chars(&made, 0).first().map(|letter| letter.origin.0);
    assert!(
        first.is_some_and(|left| (left - 20.0).abs() < 1e-6),
        "{first:?}"
    );
}

/// **What CSS does not have is an error of the program that wrote it**, wherever in the
/// layout it is, and what this engine does not have is passed over and said.
#[test]
fn a_declaration_that_css_does_not_have_is_an_error() {
    let page = PageBox::new(200.0, 100.0);
    let wrong = [
        (Style::new().declare("colour", "red"), "colour", "red"),
        (Style::new().declare("width", "wide"), "width", "wide"),
        (
            Style::new().declare("color", "red; margin: 0"),
            "color",
            "red; margin: 0",
        ),
        (Style::new().font_size(f64::NAN), "font-size", "NaNpt"),
        (
            Style::new()
                .width(4.0)
                .height(f64::INFINITY)
                .declare("x", "y"),
            "height",
            "infpt",
        ),
    ];
    for (style, property, value) in wrong {
        let deep = Division::new().add(Paragraph::new(Span::new("text").style(style.clone())));
        for layout in [
            Layout::new().style(style.clone()).add("text"),
            Layout::new().add(deep),
            Layout::new().add(Image::new(picture(4, 4)).style(style.clone())),
        ] {
            for refused in [
                layout.pages(page).err(),
                layout.in_box(&HtmlBox::new(PLACE)).err(),
            ] {
                match refused {
                    Some(LayoutError::Style {
                        property: of,
                        value: found,
                    }) => assert_eq!((&*of, &*found), (property, value)),
                    other => panic!("{property}: {value}: {other:?}"),
                }
            }
        }
    }
    let error = Layout::new()
        .style(Style::new().declare("colour", "red"))
        .pages(page);
    let said = error.err().expect("it is refused").to_string();
    assert_eq!(said, "CSS has no declaration `colour: red`");

    let sideways = Style::new().declare("writing-mode", "vertical-rl");
    let (_, report) = Layout::new()
        .add(Paragraph::new("text").style(sideways))
        .pages(page)
        .expect("it is laid out");
    let passed_over = ArchiveWarning::UnimplementedProperty {
        property: "writing-mode",
        elements: 1,
    };
    assert_eq!(report.warnings(), [passed_over]);

    let nowhere = HtmlBox::new([0.0; 4]);
    let refused = Layout::new().add("text").in_box(&nowhere);
    assert!(matches!(refused, Err(LayoutError::Box(_))), "{refused:?}");
}

/// **A picture is in the document once**, however many elements have it and whether
/// they share it or each has a copy of its own, and one that cannot be read is said.
#[test]
fn a_picture_is_in_the_document_once() {
    let page = PageBox::new(200.0, 300.0);
    let seal = Image::new(picture(16, 8));
    let layout = Layout::new()
        .add_all(std::iter::repeat_n(seal, 3))
        .add(Paragraph::new("a ").add(Image::new(picture(16, 8))))
        .add(Image::new(picture(8, 16)))
        .add(Image::new(*b"no picture"));
    let (builder, report) = layout.pages(page).expect("it is laid out");
    assert!(
        matches!(
            report.warnings(),
            [ArchiveWarning::ImageNotDrawn { images: 1, .. }]
        ),
        "{:?}",
        report.warnings()
    );
    let made = authored("pictures", builder.finish());
    assert_eq!(content(&made, 0).matches(" Do").count(), 5);
    let bytes = made.cos().bytes();
    let images = bytes.windows(15).filter(|at| at == b"/Subtype /Image");
    assert_eq!(images.count(), 2);
}

/// **What is nested deeper than an element can be is in the deepest there is**, as it is
/// of markup, and none of it is lost.
#[test]
fn a_layout_nested_past_the_depth_keeps_its_text() {
    let mut inner = Block::from("in the middle");
    for depth in 0..3000 {
        inner = Division::new()
            .add(if depth % 1000 == 0 { "a " } else { "" })
            .add(inner)
            .into();
    }
    let layout = Layout::new().add(inner).add("after it");
    let page = PageBox::new(200.0, 200.0);
    let (builder, report) = layout.pages(page).expect("it is laid out");
    let deep = report.warnings().iter().any(|warning| {
        matches!(
            warning,
            ArchiveWarning::Markup {
                defect: MarkupDefect::TooDeep,
                ..
            }
        )
    });
    assert!(deep, "{:?}", report.warnings());
    let made = authored("a deep layout", builder.finish());
    let text = made.page(0).expect("a page").text().plain_text();
    let words: Vec<&str> = text.split_whitespace().collect();
    assert_eq!(words.join(" "), "a a a in the middle after it");
}
