//! A layout made in code (`docs/features/creation.md`, *A layout made in code*).
//!
//! Each element is held to the markup that says the same, written as its author would
//! write it with its rules in a sheet: the two are one document, to the byte. Two that
//! are equal may both be wrong, so what a layout is worked out to be by hand is held
//! beside them. A table that is given its rows one at a time is held to the one that has
//! them all.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]
#![cfg(feature = "html")]

mod epub_support;
mod guard_support;
mod pagination_support;
mod render_support;
mod written_support;

use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};

use epub_support::typeface::Face;
use guard_support::{held_by, Counting, Held};
use pagination_support::{chars, content, drawn, lines, report, saved};
use render_support::ink;
use tinker_pdf::epub::read::{Resources, Unavailable};
use tinker_pdf::epub::xhtml::MarkupDefect;
use tinker_pdf::epub::Limits;
use tinker_pdf::layout_api::{
    Align, Block, Break, Cell, Column, Division, Edges, Font, HeldTableStream, Hyphens, Image,
    Inline, Item, Layout, LayoutError, Length, Line, List, Marker, NotStreamed, Paragraph, Row,
    RowGroup, Rule, Side, Span, Style, Table, VerticalAlign,
};
use tinker_pdf::{
    Action, ArchiveWarning, Color, Destination, Document, DocumentBuilder, FromHtml, HtmlBox,
    LaidHtml, PageBox, WriteMode, WriteOptions,
};
use written_support::authored;

#[global_allocator]
static COUNTING: Counting = Counting;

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
/// none and a table's header and footer being on each page that it is on, where the
/// markup says nothing of them. The two are one document, to the byte: on pages of 220 by
/// 260 points, none of which is blank, and in a box on a page that is there.
#[track_caller]
fn pair(label: &str, layout: &Layout, html: &str, css: &str) -> Document {
    let css = format!("body {{ margin: 0 }} thead, tfoot {{ break-inside: avoid }} {css}");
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

/// **Lists and tables are those of HTML**: every kind of marker, lists in lists and the
/// numbers they go on from, and a table's caption, columns, header, groups and footer,
/// with cells over many columns and rows, in both of the ways that borders are drawn.
#[test]
fn lists_and_tables_equal_their_html() {
    let lists = Layout::new()
        .language("en")
        .add(
            List::bulleted()
                .item("one")
                .item(
                    Item::new("two")
                        .add(List::bulleted().items(["a", "b"]))
                        .add("after"),
                )
                .item(
                    Item::new(Paragraph::new("three"))
                        .add(List::numbered().item("i").item("ii"))
                        .style(Style::new().color(RED)),
                ),
        )
        .add(
            List::numbered_from(8)
                .items(["eight", "nine", "ten"])
                .item(Item::new("twenty").value(20))
                .item("twenty-one")
                .style(Style::new().margin(4.0).padding(Edges {
                    left: Length::Points(30.0),
                    ..Edges::all(0.0)
                })),
        )
        .add_all(
            [
                Marker::None,
                Marker::Circle,
                Marker::Square,
                Marker::LowerAlpha,
                Marker::UpperAlpha,
                Marker::LowerRoman,
                Marker::UpperRoman,
            ]
            .map(|marker| {
                let mut list = List::numbered_from(4).markers(marker).item("other");
                if marker == Marker::Square {
                    list = list.style(Style::new().marker_inside());
                }
                list.item(Item::new("its own").style(Style::new().marker(Marker::Decimal)))
            }),
        );
    let kinds = [
        "none",
        "circle",
        "square",
        "lower-alpha",
        "upper-alpha",
        "lower-roman",
        "upper-roman",
    ];
    let of = |kind: &str| {
        format!(
            "<ol start=\"4\" class=\"{kind}\"><li>other</li><li class=\"own\">its own</li></ol>"
        )
    };
    let html = markup(
        " lang=\"en\"",
        "",
        &format!(
            "<ul><li>one</li><li>two<ul><li>a</li><li>b</li></ul>after</li>\
             <li class=\"red\"><p>three</p><ol><li>i</li><li>ii</li></ol></li></ul>\
             <ol start=\"8\" class=\"in\"><li>eight</li><li>nine</li><li>ten</li>\
             <li value=\"20\">twenty</li><li>twenty-one</li></ol>{}",
            kinds.map(of).concat()
        ),
    );
    let mut css = ".red { color: #a02020 } .in { margin: 4pt; padding: 0 0 0 30pt }
        .own { list-style-type: decimal } .square { list-style-position: inside } "
        .to_owned();
    for kind in kinds {
        css.push_str(&format!(".{kind} {{ list-style-type: {kind} }} "));
    }
    let made = pair("lists", &lists, &html, &css);
    let all: Vec<String> = (0..made.page_count())
        .flat_map(|page| lines(&made, page))
        .collect();
    let all = all.join("\n");
    for said in [
        "8.", "9.", "10.", "20.", "21.", "d.", "D.", "iv.", "IV.", "5.",
    ] {
        assert!(all.contains(said), "{said} is not in {all}");
    }

    let figure = |text: &str| Cell::new(text).style(Style::new().align(Align::End));
    let table = Table::new()
        .caption(Paragraph::new("Of the year").style(Style::new().italic().margin(2.0)))
        .summary("A row for each month, and two to a quarter")
        .columns([
            Column::of(60.0).style(Style::new().background(Color::rgb(240, 240, 208))),
            Column::new(),
        ])
        .columns([Column::of(Length::Percent(20.0)).times(2)])
        .header(Row::new(["Month"]).cell(Cell::new("Sums").span(3, 1)))
        .header(Row::new(["", "In", "Out", "Left"]))
        .row(
            Row::new([Cell::new("January").heading()])
                .cell(figure("12"))
                .cell(figure("4"))
                .cell(
                    figure("8")
                        .span(1, 2)
                        .style(Style::new().vertical_align(VerticalAlign::Middle)),
                ),
        )
        .row(
            Row::new([Cell::new("February").heading()])
                .cell(figure("1"))
                .cell(figure("9")),
        )
        .group(
            RowGroup::new([Row::new([Cell::new("March").heading()])
                .cell(Cell::new("nothing in all of it, and so no more is said here").span(3, 0))])
            .row(Row::new([Cell::new("April").heading()]))
            .row(Row::new([Cell::new("May").heading()]).style(Style::new().background(BLUE)))
            .class("late")
            .style(Style::new().color(RED)),
        )
        .rows(["June", "July"].map(|month| Row::new([month, "1", "2", "3"])))
        .footer(Row::new(["All"]).cell(figure("19").span(3, 1)))
        .id("months");
    let html = "<table id=\"months\" summary=\"A row for each month, and two to a quarter\">\
        <caption><p>Of the year</p></caption>\
        <colgroup><col class=\"first\"/><col/><col span=\"2\" class=\"fifth\"/></colgroup>\
        <thead><tr><th scope=\"col\">Month</th><th scope=\"col\" colspan=\"3\">Sums</th></tr>\
        <tr><th scope=\"col\"></th><th scope=\"col\">In</th><th scope=\"col\">Out</th>\
        <th scope=\"col\">Left</th></tr></thead>\
        <tbody><tr><th scope=\"row\">January</th><td class=\"n\">12</td><td class=\"n\">4</td>\
        <td class=\"n mid\" rowspan=\"2\">8</td></tr>\
        <tr><th scope=\"row\">February</th><td class=\"n\">1</td><td class=\"n\">9</td></tr></tbody>\
        <tbody class=\"late\"><tr><th scope=\"row\">March</th>\
        <td colspan=\"3\" rowspan=\"0\">nothing in all of it, and so no more is said here</td></tr>\
        <tr><th scope=\"row\">April</th></tr><tr class=\"may\"><th scope=\"row\">May</th></tr></tbody>\
        <tbody><tr><td>June</td><td>1</td><td>2</td><td>3</td></tr>\
        <tr><td>July</td><td>1</td><td>2</td><td>3</td></tr></tbody>\
        <tfoot><tr><td>All</td><td class=\"n\" colspan=\"3\">19</td></tr></tfoot></table>";
    let html = markup("", "", html);
    let css = "caption p { font-style: italic; margin: 2pt } .n { text-align: end }
        .first { width: 60pt; background: #f0f0d0 } .fifth { width: 20% }
        .mid { vertical-align: middle } .late { color: #a02020 } .may { background: #2060c0 } ";
    let made = pair("a table", &Layout::new().add(table.clone()), &html, css);
    let tree = made.structure().expect("a structure tree");
    let elements = tree.elements();
    let kinds: Vec<&str> = elements
        .iter()
        .map(|of| of.standard_type.as_str())
        .collect();
    let count = |kind: &str| kinds.iter().filter(|of| **of == kind).count();
    // The empty cell over the months is in no structure, having nothing in it to read.
    assert_eq!(
        (
            count("Table"),
            count("Caption"),
            count("TR"),
            count("TH"),
            count("TD")
        ),
        (1, 1, 10, 10, 16),
        "{kinds:?}"
    );

    // With lines, first each its own and then those that meet as one.
    let line = || {
        Style::new()
            .border(Rule::solid(0.75))
            .padding(Edges::sides(2.0, 4.0))
    };
    let lined = table.style(
        Style::new()
            .border(Rule::of(Line::Double, 3.0))
            .width(180.0),
    );
    let grid = Table::new()
        .row(Row::new([1u32, 2, 3].map(|number| {
            Cell::new(number.to_string())
                .span(1, 4 - number)
                .style(line())
        })))
        .row(Row::new([Cell::new("under the last")
            .span(1, 2)
            .style(line())]))
        .row(Row::new(
            [Cell::new("d"), Cell::new("e")].map(|cell| cell.style(line())),
        ));
    let rules = "td, th { border: 0.75pt solid; padding: 2pt 4pt }";
    let twin = "<table class=\"grid\"><tbody><tr><td rowspan=\"3\">1</td><td rowspan=\"2\">2</td>\
        <td>3</td></tr><tr><td rowspan=\"2\">under the last</td></tr>\
        <tr><td>d</td><td>e</td></tr></tbody></table>";
    for (label, own, collapse) in [
        (
            "borders apart",
            Style::new().cell_spacing(3.0),
            "border-spacing: 3pt",
        ),
        (
            "borders as one",
            Style::new().collapsed_borders(),
            "border-collapse: collapse",
        ),
    ] {
        let layout = Layout::new()
            .stylesheet(rules)
            .add(lined.clone().style(own.clone()))
            .add(grid.clone().style(own));
        let html = html.replace("</body>", &format!("{twin}</body>"));
        let css = format!(
            "{css} {rules} table {{ {collapse} }} #months {{ border: 3pt double; width: 180pt }}"
        );
        pair(label, &layout, &html, &css);
    }

    // One in a cell of another and in an item of a list, and one with no rows.
    let small = || Table::new().header(Row::new(["a"])).row(Row::new(["b"]));
    let nested = Layout::new()
        .add(Table::new().header(Row::new([Cell::new(small())]).cell("beside")))
        .add(List::bulleted().item(small()))
        .add(Table::new())
        .add("after them");
    let small = "<table><thead><tr><th scope=\"col\">a</th></tr></thead><tbody><tr><td>b</td></tr>\
        </tbody></table>";
    let html = markup(
        "",
        "",
        &format!(
            "<table><thead><tr><th scope=\"col\">{small}</th><th scope=\"col\">beside</th></tr>\
             </thead></table><ul><li>{small}</li></ul><table></table>after them"
        ),
    );
    pair("tables in others", &nested, &html, "");
}

/// The text of each page.
fn texts(document: &Document) -> Vec<String> {
    let text = |page| document.page(page).expect("a page").text().plain_text();
    let words = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
    (0..document.page_count()).map(text).map(words).collect()
}

/// **Pages end where those of the markup end**: in a paragraph, between two boxes that are
/// kept together or apart, and among the rows of a table, with its header over them on
/// each page and its footer under them.
#[test]
fn pagination_equals_its_html() {
    let text = "a line of it is as long as the page is wide, and there are many of them ";
    let text = text.repeat(9);
    let paragraphs = Layout::new()
        .style(Style::new().font_size(11.0))
        .add_all((1..=5).flat_map(|part| {
            let heading = Paragraph::heading(2, format!("Part {part}"));
            let body = Paragraph::new(text.clone());
            [
                heading.style(Style::new().keep_with_next()),
                body.style(Style::new().orphans(3).widows(4)),
            ]
        }))
        .add(
            Division::new()
                .style(Style::new().keep_together().border(Rule::solid(1.0)))
                .add_all(["a", "b", "c", "d", "e"].map(Paragraph::new)),
        )
        .add(Paragraph::new("under them").style(Style::new().keep_with_previous()))
        .add(Paragraph::new("by itself").style(Style::new().break_before().break_after()))
        .add("the end");
    let part = |part: usize| format!("<h2>Part {part}</h2><p class=\"long\">{text}</p>");
    let html = markup(
        "",
        "",
        &format!(
            "{}<div><p>a</p><p>b</p><p>c</p><p>d</p><p>e</p></div><p class=\"under\">under them\
             </p><p class=\"alone\">by itself</p>the end",
            (1..=5).map(part).collect::<String>()
        ),
    );
    let css = "body { font-size: 11pt } h2 { break-after: avoid } .long { orphans: 3; widows: 4 }
        div { break-inside: avoid; border: 1pt solid } .under { break-before: avoid }
        .alone { break-before: page; break-after: page }";
    let made = pair("paragraphs over pages", &paragraphs, &html, css);
    let pages = texts(&made);
    assert_eq!(pages[pages.len() - 2..], ["by itself", "the end"]);
    assert!(pages.len() > 6, "{pages:?}");
    for page in &pages {
        assert!(!page.ends_with(|c: char| c.is_ascii_digit()), "{page}");
    }

    // A cell over two rows at every fifth, one of the rows higher than a page, four that
    // are together, one that begins a page and one that is with the next.
    let row = |number: usize| {
        let row = Row::new([number.to_string(), format!("row {number}")]);
        match (number, number % 5) {
            (17, _) => row.cell(Cell::new(text.repeat(2))),
            (20, _) => row.style(Style::new().break_before()),
            (28, _) => row.style(Style::new().keep_with_next()),
            (_, 0) => row.cell(Cell::new("over two").span(1, 2)),
            _ => row,
        }
    };
    let table = Table::new()
        .caption("Forty of them")
        .header(Row::new(["Number", "Name", "Beside it"]))
        .footer(Row::new([Cell::new("No more than these").span(3, 1)]))
        .rows((1..=11).map(row))
        .group(RowGroup::new((12..=15).map(row)).style(Style::new().keep_together()))
        .rows((16..=40).map(row));
    let lines = |numbers: std::ops::RangeInclusive<usize>| -> String {
        let line = |number: usize| {
            let (class, beside) = match (number, number % 5) {
                (17, _) => ("", format!("<td>{}</td>", text.repeat(2))),
                (20, _) => (" class=\"new\"", String::new()),
                (28, _) => (" class=\"with\"", String::new()),
                (_, 0) => ("", "<td rowspan=\"2\">over two</td>".to_owned()),
                _ => ("", String::new()),
            };
            format!("<tr{class}><td>{number}</td><td>row {number}</td>{beside}</tr>")
        };
        numbers.map(line).collect()
    };
    let html = markup(
        "",
        "",
        &format!(
            "before it<div><table><caption>Forty of them</caption><thead><tr>\
             <th scope=\"col\">Number</th><th scope=\"col\">Name</th><th scope=\"col\">Beside it\
             </th></tr></thead><tbody>{}</tbody><tbody class=\"whole\">{}</tbody><tbody>{}\
             </tbody><tfoot><tr><td colspan=\"3\">No more than these</td></tr></tfoot></table>\
             </div>after it",
            lines(1..=11),
            lines(12..=15),
            lines(16..=40)
        ),
    );
    let rules = "td, th { border: 0.5pt solid; padding: 2pt } thead { background: #e0e0f0 }";
    let kinds: [(&str, Table, &str, usize); 3] = [
        (
            "a table over pages",
            table.clone().style(
                Style::new()
                    .cell_spacing(3.0)
                    .border(Rule::of(Line::Double, 3.0)),
            ),
            "table { border: 3pt double; border-spacing: 3pt }",
            2,
        ),
        (
            "a table over pages, its borders as one",
            table.clone().style(Style::new().collapsed_borders()),
            "table { border-collapse: collapse }",
            2,
        ),
        (
            "a table over pages, its header on one of them",
            table.repeat_header(false),
            "thead { break-inside: auto }",
            1,
        ),
    ];
    for (label, table, css, copies) in kinds {
        let around = Style::new()
            .border(Rule::solid(2.0))
            .padding(4.0)
            .rounded(6.0)
            .declare("overflow", "hidden");
        let layout = Layout::new()
            .stylesheet(rules)
            .add("before it")
            .add(Division::new().style(around).add(table))
            .add("after it");
        let css = format!(
            "{rules} {css} .whole {{ break-inside: avoid }} .new {{ break-before: page }}
             .with {{ break-after: avoid }} div {{ border: 2pt solid; padding: 4pt;
             border-radius: 6pt; overflow: hidden }}"
        );
        let made = pair(label, &layout, &html, &css);
        let pages = texts(&made);
        let all = pages.concat();
        assert_eq!(all.matches("Beside it").count(), 1, "{all}");
        assert_eq!(all.matches("No more than these").count(), 1, "{all}");
        let on = |with: &str| pages.iter().position(|page| page.contains(with));
        assert_eq!(on("row 12"), on("row 15"), "{pages:?}");
        assert_eq!(on("row 28"), on("row 29"), "{pages:?}");
        assert!(on("row 19") < on("row 20"), "{pages:?}");
        // What is there again is on every page that the table goes on to, and on from.
        let further = on("No more than these").expect("the footer");
        let artifact = "/Artifact <</Type /Pagination>> BDC";
        let again = (0..made.page_count()).map(|page| content(&made, page));
        let again: usize = again.map(|page| page.matches(artifact).count()).sum();
        assert_eq!(again, copies * further, "{label}");
    }
}

/// **A table that goes on to another page has its header and its footer there as they are
/// on the first**, to the pixel, with everything that they are drawn in, and they are in
/// the text of the document and in its structure once.
///
/// Rows of fifteen points on ninety, worked out by hand: the header, four of them and the
/// footer.
#[test]
fn a_tables_header_is_drawn_again_on_each_page_and_read_once() {
    // Ten points less wide than the table, which it cuts.
    let around = Style::new()
        .width(140.0)
        .declare("overflow", "hidden")
        .declare("transform", "translate(6pt, 0)")
        .declare("opacity", "0.5");
    let table = Table::new()
        .style(Style::new().cell_spacing(0.0).width(150.0))
        .header(Row::new(["Head", "of it"]).style(Style::new().declare(
            "background-image",
            "linear-gradient(90deg, #a02020, #2060c0)",
        )))
        .footer(
            Row::new(["Foot", "of it"])
                .style(Style::new().declare("text-shadow", "1pt 1pt #a02020")),
        )
        .rows((1..=12).map(|row| Row::new([format!("r{row}"), "x".to_owned()])));
    let layout = Layout::new()
        .font(Font::new("Plain", plain()))
        .stylesheet("td, th { padding: 0 }")
        .style(
            Style::new()
                .font_family("Plain")
                .font_size(10.0)
                .line_height(1.5),
        )
        .add(Division::new().style(around).add(table));
    let page = PageBox::new(200.0, 100.0).with_margin(5.0);
    let (builder, report) = layout.pages(page).expect("it is laid out");
    let wide = ArchiveWarning::Layout {
        warning: tinker_pdf_layout::Warning::ContentOverflowedPage,
        count: 1,
    };
    assert_eq!(report.warnings(), [wide]);
    let made = authored("a table over three pages", builder.finish());
    assert_eq!(
        texts(&made),
        [
            "Head of it r1 x r2 x r3 x r4 x",
            "r5 x r6 x r7 x r8 x",
            "r9 x r10 x r11 x r12 x Foot of it"
        ]
    );
    let tree = made.structure().expect("a structure tree");
    let rows = tree.elements();
    let rows = rows.iter().filter(|of| of.standard_type == "TR");
    assert_eq!(rows.count(), 14);

    // The five points of the margin and a line, and the last line over the margin.
    let strip = |page: u32, from: usize, to: usize| {
        let mut drawn = drawn(&made, page);
        let stride = drawn.stride;
        drawn.data = drawn.data[from * stride..to * stride].to_vec();
        drawn.height = (to - from) as u32;
        assert!(ink(&drawn) > 0, "page {page}, {from} to {to}");
        drawn.data
    };
    let (head, foot) = (strip(0, 5, 20), strip(2, 80, 95));
    assert!(strip(1, 5, 20) == head && strip(2, 5, 20) == head);
    assert!(strip(0, 80, 95) == foot && strip(1, 80, 95) == foot);
    let first = chars(&made, 1).first().map(|letter| letter.origin.1);
    let expected = 100.0 - 5.0 - 15.0 - 10.5;
    assert!(
        first.is_some_and(|baseline| (baseline - expected).abs() < 1e-6),
        "{first:?}"
    );
}

/// **Boxes at a side and columns are those of the markup**: pictures and divisions with
/// text beside them, in a paragraph and out of one, side by side and over pages; and
/// columns by their number and by their width, balanced and filled, with a rule between
/// them, a heading over them, and a list, a table and a box at a side in them.
#[test]
fn floats_and_columns_equal_their_html() {
    let seal = || Image::new(picture(16, 8)).alt("a seal");
    let text = "text that is beside a box, and goes on under it where that ends ".repeat(6);
    let side = |side: Side| Style::new().float(side);
    let floats = Layout::new()
        .language("en")
        .style(Style::new().font_size(10.0))
        .add(seal().style(side(Side::Left).width(48.0).margin(Edges {
            right: Length::Points(6.0),
            bottom: Length::Points(2.0),
            ..Edges::all(0.0)
        })))
        .add(Paragraph::new(text.clone()))
        .add(
            Division::new()
                .style(
                    side(Side::Right)
                        .width(Length::Percent(40.0))
                        .border(Rule::solid(1.0))
                        .padding(3.0),
                )
                .add(Paragraph::new("an aside").style(Style::new().margin(0.0)))
                .add("in two parts"),
        )
        .add(Paragraph::new(text.clone()))
        .add(Paragraph::new("under both").style(Style::new().clear()))
        .add(
            Paragraph::new("a ")
                .add(seal().style(side(Side::Right).height(20.0)))
                .add(text.clone())
                .add(Span::new("first").style(side(Side::Left))),
        )
        .add_all((1..=9).map(|number| {
            let square = side(Side::Left).width(50.0).height(40.0).background(BLUE);
            Division::new().add(number.to_string()).style(square)
        }))
        .add(
            Division::new()
                .style(Style::new().clear())
                .add("under all of them"),
        );
    let squares: String = (1..=9)
        .map(|number| format!("<div class=\"square\">{number}</div>"))
        .collect();
    let html = markup(
        " lang=\"en\"",
        "",
        &format!(
            "<img class=\"seal\" src=\"seal.png\" alt=\"a seal\"/><p>{text}</p>\
             <div class=\"aside\"><p>an aside</p>in two parts</div><p>{text}</p>\
             <p class=\"under\">under both</p>\
             <p>a <img class=\"in\" src=\"seal.png\" alt=\"a seal\"/>{text}\
             <span>first</span></p>{squares}<div class=\"under\">under all of them</div>"
        ),
    );
    let css = "body { font-size: 10pt } .seal { float: left; width: 48pt; margin: 0 6pt 2pt 0 }
        .aside { float: right; width: 40%; border: 1pt solid; padding: 3pt }
        .aside p { margin: 0 } .under { clear: both } .in { float: right; height: 20pt }
        span { float: left } .square { float: left; width: 50pt; height: 40pt;
        background: #2060c0 }";
    pair("boxes at a side", &floats, &html, css);

    let columns = Layout::new()
        .style(Style::new().font_size(9.0))
        .add(
            Division::new()
                .style(
                    Style::new()
                        .columns(3)
                        .column_gap(9.0)
                        .column_rule(Rule::solid(0.5).color(RED)),
                )
                .add(Paragraph::new("before it"))
                .add(Paragraph::heading(2, "Over all of them").style(Style::new().span_columns()))
                .add(seal().style(side(Side::Left).width(20.0)))
                .add(Paragraph::new(text.repeat(9)))
                .add(List::bulleted().items(["one", "two", "three"]))
                .add(
                    Table::new()
                        .header(Row::new(["a", "b"]))
                        .row(Row::new(["c", "d"])),
                ),
        )
        .add(
            Division::new()
                .style(Style::new().column_width(80.0))
                .add(Paragraph::new(text.clone())),
        )
        .add(
            Division::new()
                .style(
                    Style::new()
                        .columns(2)
                        .height(60.0)
                        .fill_columns()
                        .background(Color::rgb(240, 240, 208)),
                )
                .add_all(["a", "b", "c"].map(Paragraph::new)),
        );
    let html = markup(
        "",
        "",
        &format!(
            "<div class=\"three\"><p>before it</p><h2>Over all of them</h2>\
             <img src=\"seal.png\" alt=\"a seal\"/><p>{}</p>\
             <ul><li>one</li><li>two</li><li>three</li></ul><table><thead><tr>\
             <th scope=\"col\">a</th><th scope=\"col\">b</th></tr></thead><tbody><tr><td>c</td>\
             <td>d</td></tr></tbody></table></div><div class=\"wide\"><p>{text}</p></div>\
             <div class=\"filled\"><p>a</p><p>b</p><p>c</p></div>",
            text.repeat(9)
        ),
    );
    let css = "body { font-size: 9pt } h2 { column-span: all } img { float: left; width: 20pt }
        .three { column-count: 3; column-gap: 9pt; column-rule: 0.5pt solid #a02020 }
        .wide { column-width: 80pt }
        .filled { column-count: 2; height: 60pt; column-fill: auto; background: #f0f0d0 }";
    let made = pair("columns", &columns, &html, css);
    assert!(made.page_count() > 2, "{} pages", made.page_count());
}

/// **A box at a side and the columns of a box are where CSS has them**, worked out here by
/// hand for letters five points wide on lines of fifteen, in a box of 220 points each way.
#[test]
fn floats_and_columns_are_where_they_are_worked_out_to_be() {
    let line = |id: &str| Paragraph::new("x").id(id);
    // Words of twenty points, five apart: six of them in the 160 points beside a box of 60.
    let word = |id: &str| Span::new("aaaa").id(id);
    let words = Paragraph::new(word("beside"))
        .add(" aaaa".repeat(11))
        .add(" ")
        .add(word("under"))
        .id("text");
    let laid = Layout::new()
        .font(Font::new("Plain", plain()))
        .stylesheet("p { margin: 0 }")
        .style(
            Style::new()
                .font_family("Plain")
                .font_size(10.0)
                .line_height(1.5),
        )
        .add(
            Division::new()
                .id("left")
                .style(Style::new().float(Side::Left).width(60.0).height(30.0)),
        )
        .add(words)
        .add(
            Division::new()
                .id("right")
                .style(Style::new().float(Side::Right).width(40.0).height(15.0)),
        )
        .add(line("below").style(Style::new().clear()))
        .add(
            Division::new()
                .id("columns")
                .style(Style::new().columns(2).column_gap(20.0))
                .add_all(["a", "b", "c", "d"].map(line))
                .add(line("over").style(Style::new().span_columns()))
                .add_all(["e", "f"].map(line)),
        )
        .add(
            Division::new()
                .style(
                    Style::new()
                        .columns(3)
                        .column_gap(5.0)
                        .height(30.0)
                        .fill_columns(),
                )
                .add_all(["g", "h", "i"].map(line)),
        )
        .in_box(&HtmlBox::new(PLACE))
        .expect("it is laid out");
    assert_eq!(laid.report().warnings(), []);
    let found = places(&laid);
    for (id, rect) in [
        ("left", [0.0, 190.0, 60.0, 220.0]),
        // The box of a paragraph is as wide as if nothing were beside it: its lines are not.
        ("text", [0.0, 175.0, 220.0, 220.0]),
        ("beside", [60.0, 207.0, 80.0, 218.0]),
        ("under", [0.0, 177.0, 20.0, 188.0]),
        ("right", [180.0, 160.0, 220.0, 175.0]),
        ("below", [0.0, 145.0, 220.0, 160.0]),
        // Two columns of 100 points, two lines high, a line over both, and one line more.
        ("columns", [0.0, 85.0, 220.0, 145.0]),
        ("a", [0.0, 130.0, 100.0, 145.0]),
        ("b", [0.0, 115.0, 100.0, 130.0]),
        ("c", [120.0, 130.0, 220.0, 145.0]),
        ("d", [120.0, 115.0, 220.0, 130.0]),
        ("over", [0.0, 100.0, 220.0, 115.0]),
        ("e", [0.0, 85.0, 100.0, 100.0]),
        ("f", [120.0, 85.0, 220.0, 100.0]),
        // Three of 70, of which the first two are filled, and the third has nothing.
        ("g", [0.0, 70.0, 70.0, 85.0]),
        ("h", [0.0, 55.0, 70.0, 70.0]),
        ("i", [75.0, 70.0, 145.0, 85.0]),
    ] {
        let rects = found
            .iter()
            .find(|(of, _)| of == id)
            .map(|(_, rects)| rects);
        assert_eq!(rects, Some(&vec![rect]), "{id}");
    }
}

/// **Lines set to both edges and words broken by their language are those of the markup**,
/// in a build that knows the languages and in one that does not: in a paragraph, a column
/// and a cell, in a script whose letters are joined, and with soft hyphens in the text.
#[test]
fn justified_and_hyphenated_text_equals_its_html() {
    let text = "Notwithstanding considerable international disagreement, representatives of \
        neighbouring municipalities enthusiastically recommended comprehensive reorganisation \
        of interdepartmental administration. ";
    let dutch = "Verantwoordelijkheidsgevoel en aandachtstrekkers, volgens \
        ziekenhuisadministratie en verzekeringsmaatschappijen. ";
    let arabic = "\u{643}\u{62a}\u{627}\u{628} \u{643}\u{628}\u{64a}\u{631} \
        \u{639}\u{644}\u{649} \u{627}\u{644}\u{637}\u{627}\u{648}\u{644}\u{629} "
        .repeat(5);
    let soft = "in\u{ad}ter\u{ad}na\u{ad}tion\u{ad}al reorgani\u{ad}sation ".repeat(4);
    let set = |hyphens: Hyphens| Style::new().align(Align::Justify).hyphens(hyphens);
    let layout = Layout::new()
        .language("en-GB")
        .style(Style::new().font_size(11.0))
        .add(Paragraph::new(text.repeat(2)).style(set(Hyphens::Auto)))
        .add(
            Paragraph::new(dutch.repeat(2))
                .language("nl")
                .style(set(Hyphens::Auto)),
        )
        .add(
            Paragraph::new(text)
                .add(Inline::line_break())
                .add("a line by itself")
                .style(set(Hyphens::Manual)),
        )
        .add_all([Hyphens::None, Hyphens::Manual].map(|hyphens| {
            let narrow = set(hyphens).width(90.0);
            Paragraph::new(soft.clone()).style(narrow)
        }))
        .add(
            Division::new()
                .language("ar")
                .style(set(Hyphens::Manual).right_to_left())
                .add(Paragraph::new(arabic.clone())),
        )
        .add(
            Division::new()
                .style(set(Hyphens::Auto).columns(2).column_gap(8.0))
                .add(Paragraph::new(text).style(Style::new().margin(0.0)))
                .add(Table::new().row(Row::new([text, "beside it"]))),
        );
    let html = markup(
        " lang=\"en-GB\"",
        "",
        &format!(
            "<p class=\"auto\">{}</p><p class=\"auto\" lang=\"nl\">{}</p>\
             <p class=\"manual\">{text}<br/>a line by itself</p>\
             <p class=\"none narrow\">{soft}</p><p class=\"manual narrow\">{soft}</p>\
             <div class=\"manual\" lang=\"ar\" dir=\"rtl\"><p>{arabic}</p></div>\
             <div class=\"auto two\"><p>{text}</p><table><tbody><tr><td>{text}</td>\
             <td>beside it</td></tr></tbody></table></div>",
            text.repeat(2),
            dutch.repeat(2)
        ),
    );
    let css = "body { font-size: 11pt } .auto, .manual, .none { text-align: justify }
        .auto { hyphens: auto } .manual { hyphens: manual } .none { hyphens: none }
        .narrow { width: 90pt } .two { column-count: 2; column-gap: 8pt }
        .two p { margin: 0 }";
    pair("justified and hyphenated", &layout, &html, css);

    // What a build has no table for is counted, and is broken where it says so alone.
    let laid = |hyphens: Hyphens| {
        let paragraph = Paragraph::new(text).style(set(hyphens));
        let layout = Layout::new().language("en-GB").add(paragraph);
        let page = PageBox::new(220.0, 260.0);
        let (builder, report) = layout.pages(page).expect("it is laid out");
        (builder.finish(), report.warnings().to_vec())
    };
    let ((auto, counted), (manual, none)) = (laid(Hyphens::Auto), laid(Hyphens::Manual));
    let uncounted = ArchiveWarning::UnimplementedProperty {
        property: "hyphens",
        elements: 1,
    };
    let known = cfg!(feature = "hyphenation");
    assert_eq!(counted, if known { vec![] } else { vec![uncounted] });
    assert_eq!(none, []);
    assert_eq!(auto != manual, known);
}

/// **A justified line ends at its box's edge, and a broken word has its hyphen**, worked out
/// here by hand for letters five points wide.
#[test]
fn a_justified_line_is_as_wide_as_its_box() {
    let word = |id: &str| Span::new("aaaa").id(id);
    let paragraph = |id: &str, text: &str, hyphens: Hyphens, width: f64| {
        let style = Style::new().hyphens(hyphens).width(width);
        Paragraph::new(text).id(id).style(style)
    };
    let laid = Layout::new()
        .font(Font::new("Plain", plain()))
        .stylesheet("p { margin: 0 }")
        .language("en-GB")
        .style(
            Style::new()
                .font_family("Plain")
                .font_size(10.0)
                .line_height(1.5),
        )
        .add(
            Paragraph::new(word("first"))
                .add(" ")
                .add(word("second"))
                .add(" ")
                .add(word("last"))
                .style(Style::new().align(Align::Justify).width(60.0)),
        )
        // Room for six letters: four, a hyphen, and the four that are left.
        .add(paragraph("soft", "aaaa\u{ad}bbbb", Hyphens::Manual, 30.0))
        .add(paragraph("whole", "aaaa\u{ad}bbbb", Hyphens::None, 30.0))
        // `uni-ver-sity`, in room for eight.
        .add(paragraph("auto", "university", Hyphens::Auto, 40.0))
        .in_box(&HtmlBox::new(PLACE))
        .expect("it is laid out");
    let broken = cfg!(feature = "hyphenation");
    let found = places(&laid);
    for (id, rect) in [
        ("first", [0.0, 207.0, 20.0, 218.0]),
        // The line has fifteen points more than its two words and the space need.
        ("second", [40.0, 207.0, 60.0, 218.0]),
        ("last", [0.0, 192.0, 20.0, 203.0]),
        ("soft", [0.0, 160.0, 30.0, 190.0]),
        ("whole", [0.0, 145.0, 30.0, 160.0]),
        (
            "auto",
            [0.0, if broken { 115.0 } else { 130.0 }, 40.0, 145.0],
        ),
    ] {
        let rects = found
            .iter()
            .find(|(of, _)| of == id)
            .map(|(_, rects)| rects);
        assert_eq!(rects, Some(&vec![rect]), "{id}");
    }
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

/// **A table's cells are where CSS 2.2 §17.5 has them**, worked out by hand for the same
/// letters: two columns as wide as they are told to be and one as its cells need, rows as
/// high as the most of their cells, and a cell over two rows and one over two columns.
#[test]
fn a_table_is_where_it_is_worked_out_to_be() {
    let cell = |id: &str, text: &str| Cell::new(text).id(id);
    let table = Table::new()
        .columns([40.0, 60.0])
        .row(Row::new([
            cell("over", "a").span(1, 2),
            cell("first", "b"),
            cell("wide", "cccc cccc"),
        ]))
        .row(
            Row::new([Cell::new("d").add(Paragraph::new("e")).id("second")])
                .cell(cell("low", "f").style(Style::new().vertical_align(VerticalAlign::Bottom)))
                .id("row"),
        )
        .row(Row::new([
            cell("across", "g").span(2, 1),
            cell("last", "h"),
        ]))
        .id("table");
    let layout = |table: Table| {
        Layout::new()
            .font(Font::new("Plain", plain()))
            .stylesheet("p { margin: 0 } td { padding: 0 }")
            .style(
                Style::new()
                    .font_family("Plain")
                    .font_size(10.0)
                    .line_height(1.5),
            )
            .add(table)
    };
    let laid = |table: Table| {
        let laid = layout(table).in_box(&HtmlBox::new(PLACE));
        places(&laid.expect("it is laid out"))
    };
    let expected = |expected: &[(&str, [f64; 4])], found: Vec<(String, Vec<[f64; 4]>)>| {
        assert_eq!(found.len(), expected.len(), "{found:?}");
        for (id, rect) in expected {
            let rects = found
                .iter()
                .find(|(of, _)| of == id)
                .map(|(_, rects)| rects);
            assert_eq!(rects, Some(&vec![*rect]), "{id}");
        }
    };
    // Nine letters of five points: 45 beside the 40 and the 60 that are stated.
    expected(
        &[
            ("table", [0.0, 160.0, 145.0, 220.0]),
            ("over", [0.0, 175.0, 40.0, 220.0]),
            ("first", [40.0, 205.0, 100.0, 220.0]),
            ("wide", [100.0, 205.0, 145.0, 220.0]),
            ("row", [0.0, 175.0, 145.0, 205.0]),
            ("second", [40.0, 175.0, 100.0, 205.0]),
            ("low", [100.0, 175.0, 145.0, 205.0]),
            ("across", [0.0, 160.0, 100.0, 175.0]),
            ("last", [100.0, 160.0, 145.0, 175.0]),
        ],
        laid(table.clone().style(Style::new().cell_spacing(0.0))),
    );
    // Four points between the cells and round them, and none in a cell over two.
    expected(
        &[
            ("table", [0.0, 144.0, 161.0, 220.0]),
            ("over", [4.0, 167.0, 44.0, 216.0]),
            ("first", [48.0, 201.0, 108.0, 216.0]),
            ("wide", [112.0, 201.0, 157.0, 216.0]),
            ("row", [4.0, 167.0, 157.0, 197.0]),
            ("second", [48.0, 167.0, 108.0, 197.0]),
            ("low", [112.0, 167.0, 157.0, 197.0]),
            ("across", [4.0, 148.0, 108.0, 163.0]),
            ("last", [112.0, 148.0, 157.0, 163.0]),
        ],
        laid(table.style(Style::new().cell_spacing(4.0))),
    );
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

/// What a document is written to, which sends on whatever comes.
struct Wire(Sender<Vec<u8>>);

impl Write for Wire {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.send(bytes.to_vec()).expect("it is read");
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What a page of a document has: what is drawn, its text, and where its links lead.
fn shown(document: &Document, index: u32) -> (Vec<u8>, String, Vec<String>) {
    let page = document.page(index).expect("a page");
    let links = page.links().into_iter().map(|link| match link.target {
        Some(Action::GoTo(Destination::Explicit {
            page_index, kind, ..
        })) => format!("{page_index:?} {kind:?}"),
        target => format!("{target:?}"),
    });
    let text = page.text().plain_text();
    (drawn(document, index).data, text, links.collect())
}

/// What each element of a document's structure says of itself, in the order they are read.
fn tagged(document: &Document) -> Vec<String> {
    let tree = document.structure().expect("a structure tree");
    let told = tree.elements().into_iter().map(|element| {
        let kids = element.kids.len();
        let (kind, page, alt) = (&element.raw_type, element.page, &element.alt);
        let text = &element.actual_text;
        format!(
            "{kind} {page:?} {alt:?} {text:?} {:?} of {kids}",
            element.table
        )
    });
    told.collect()
}

/// **A table that is given its rows one at a time is on the pages that it would be on were
/// it given all of them**, where its columns are as wide as that says: as much of it as is
/// laid out at once as that is, with the text over it and under it, a header, a footer and a
/// caption, cells over rows, groups, breaks and rows that stay together, borders that are one
/// where they meet, pictures and links.
#[test]
fn a_table_given_its_rows_one_at_a_time_is_the_whole_one() {
    let row = |number: usize| {
        let seal = Image::new(picture(16, 8))
            .alt("a seal")
            .style(Style::new().width(12.0));
        let next = Span::new("the next").link(&format!("#line-{}", number + 1));
        let name = format!("line {number}, of an invoice that has so many of them");
        let row = Row::new([Cell::new(number.to_string())]);
        let row = match number % 9 {
            0 => row.cell(Cell::new(name).span(1, 3)),
            1 | 2 => row,
            3 => row.cell(Cell::new(name).add(seal)),
            _ => row.cell(name),
        };
        let row = row.cell(next).id(&format!("line-{number}"));
        match number % 40 {
            7 => row.style(Style::new().keep_with_next()),
            23 => row.style(Style::new().background(RED).break_before()),
            _ => row,
        }
    };
    let table = Table::new()
        .caption("Every line of it")
        .columns([
            Column::of(24.0),
            Column::new(),
            Column::of(Length::Percent(25.0)),
        ])
        .header(Row::new(["No.", "What", "Then"]))
        .footer(Row::new(["", "carried over", ""]))
        .style(Style::new().collapsed_borders().border(Rule::solid(0.75)));
    let layout = || {
        let own = Style::new().font_family("Own").font_size(8.0);
        Layout::new()
            .title("Every line")
            .language("en")
            .font(Font::new("Own", serif("Regular")))
            .stylesheet(".whole { table-layout: fixed; width: 100% }")
            .style(own)
            .add(Paragraph::heading(1, "An invoice"))
    };
    let under = || Paragraph::new("and no more than that").style(Style::new().keep_with_previous());
    let page = PageBox::new(220.0, 260.0).with_margin(12.0);
    let group = |rows: std::ops::Range<usize>| {
        RowGroup::new(rows.map(row)).style(Style::new().keep_together().background(BLUE))
    };

    let whole = table.clone().rows((1..140).map(row)).group(group(140..146));
    let whole = whole
        .group(RowGroup::new((146..220).map(row)))
        .class("whole");
    let whole = layout().add(whole).add(under());
    let (builder, told) = whole.pages(page).expect("it is laid out");
    let whole = authored("a table with all of its rows", builder.finish());

    let (wire, written) = channel();
    let builder = DocumentBuilder::new().stream_to(Wire(wire), &WriteOptions::default());
    let mut builder = builder.expect("nothing is refused");
    let stream = layout().stream_table(table, page, &mut builder);
    let mut stream = stream.expect("it is begun");
    stream.rows((1..140).map(row)).expect("they are rows");
    stream.group(group(140..146)).expect("they are rows");
    let mut file: Vec<u8> = written.try_iter().flatten().collect();
    let boxes = file.windows(9).filter(|at| at == b"/MediaBox").count();
    assert!(boxes > 3, "{boxes} pages are written before the last rows");
    let begun = stream.begin_group(RowGroup::new([]));
    begun.expect("it has nothing in it");
    stream.rows((146..220).map(row)).expect("they are rows");
    stream.below(under()).expect("it is under it");
    let report = stream.finish().expect("it is laid out");
    builder.finish().expect("the wire takes it");
    file.extend(written.try_iter().flatten());
    let streamed = authored("a table given its rows one at a time", file);

    assert_eq!(
        (report.pages(), report.warnings()),
        (told.pages(), told.warnings())
    );
    assert!(told.pages() > 15, "{} pages", told.pages());
    assert_eq!(streamed.page_count(), whole.page_count());
    for index in 0..whole.page_count() {
        let [ours, theirs] = [&streamed, &whole].map(|document| shown(document, index));
        assert!(ours.0 == theirs.0, "page {index} is another picture");
        assert_eq!((ours.1, ours.2), (theirs.1, theirs.2), "page {index}");
    }
    assert_eq!(tagged(&streamed), tagged(&whole));
    let title = |document: &Document| document.metadata().title;
    assert_eq!(
        (title(&streamed), title(&whole)),
        (Some("Every line".to_owned()), Some("Every line".to_owned()))
    );
}

/// **A stream that has its builder for its own writes what one that is lent it does**, one
/// table after another, and says so where a row comes before a table or after its end. It may
/// go from thread to thread, as what a host in another language holds does.
#[test]
fn a_stream_that_has_its_builder_writes_the_same() {
    fn apart<T: Send + Sync>(one: T) -> T {
        one
    }
    let row = |number: usize| Row::new([number.to_string(), format!("line {number}")]);
    let head = |name: &str| Layout::new().add(Paragraph::heading(1, name));
    let table = || Table::new().header(Row::new(["No.", "What"]));
    let page = PageBox::new(220.0, 160.0).with_margin(12.0);
    let kept = |rows: std::ops::Range<usize>| {
        RowGroup::new(rows.map(row)).style(Style::new().keep_together())
    };

    let mut builder = DocumentBuilder::new();
    let mut pages = Vec::new();
    for name in ["One", "Two"] {
        let mut stream = head(name)
            .stream_table(table(), page, &mut builder)
            .expect("begun");
        stream.rows((0..30).map(row)).expect("rows");
        stream.group(kept(30..34)).expect("rows");
        stream
            .begin_group(RowGroup::new([]))
            .expect("nothing in it");
        stream.row(row(34)).expect("a row");
        stream.end_group();
        stream.below(Paragraph::new("under it")).expect("under it");
        pages.push(stream.finish().expect("laid out").pages());
    }
    let lent = authored("tables of a builder that is lent", builder.finish());

    let mut stream = apart(HeldTableStream::new(DocumentBuilder::new()));
    let unbegun = |refused: Result<(), LayoutError>| match refused {
        Err(LayoutError::Table { why, .. }) => assert_eq!(why, NotStreamed::NotBegun),
        other => panic!("{other:?}"),
    };
    let mut held = Vec::new();
    for name in ["One", "Two"] {
        unbegun(stream.row(row(0)));
        unbegun(stream.rows([row(0)]));
        unbegun(stream.group(kept(0..1)));
        unbegun(stream.begin_group(RowGroup::new([])));
        unbegun(stream.below("nothing is over it"));
        unbegun(stream.finish().map(|_| ()));
        stream.begin(head(name), table(), page).expect("begun");
        stream.rows((0..30).map(row)).expect("rows");
        stream.group(kept(30..34)).expect("rows");
        stream
            .begin_group(RowGroup::new([]))
            .expect("nothing in it");
        stream.row(row(34)).expect("a row");
        stream.end_group();
        stream.below(Paragraph::new("under it")).expect("under it");
        held.push(stream.finish().expect("laid out").pages());
    }
    let own = authored(
        "tables of a builder that is held",
        stream.into_builder().finish(),
    );
    assert_eq!(held, pages);
    assert!(own.cos().bytes() == lent.cos().bytes(), "another document");
}

/// A table of `rows` rows, streamed to where nothing is kept of it: how many pages it is on,
/// what is held of the document once the table is all there, and the most that was at any
/// time.
fn streamed(rows: usize) -> (usize, Held) {
    let row = |number: usize| {
        let place = format!("{:05}", number * 7_919 % 100_000);
        Row::new([
            format!("{number:06}"),
            format!("a line of a long list, in place {place}"),
        ])
    };
    let layout = Layout::new()
        .title("Every line")
        .language("en")
        .font(Font::new("Own", serif("Regular")))
        .style(Style::new().font_family("Own").font_size(9.0))
        .add(Paragraph::heading(1, "Every line of it"));
    let table = Table::new()
        .header(Row::new(["No.", "What"]))
        .footer(Row::new(["", "carried over"]));
    let page = PageBox::new(220.0, 260.0).with_margin(12.0);
    let ((_, pages), held) = held_by(|| {
        let builder = DocumentBuilder::new().stream_to(std::io::sink(), &WriteOptions::default());
        let mut builder = builder.expect("nothing is refused");
        let stream = layout.stream_table(table, page, &mut builder);
        let mut stream = stream.expect("it is begun");
        stream.rows((0..rows).map(row)).expect("they are rows");
        let report = stream.finish().expect("it is laid out");
        // The elements that a page ends go out with the next.
        builder.add_page(220.0, 260.0, |_| {});
        (builder, report.pages())
    });
    (pages, held)
}

/// **What is in memory of a table that is written as its rows come is as much for many of
/// them as for some**: the most at any time is within the tolerance that a peak has (MS-05),
/// and what is left of each row that is done is the number that its element has in the file
/// and, of that and of each in it, how far on it begins, which are a few bytes and no block
/// of its own; and of each page what a document that is streamed keeps of one.
#[test]
fn a_streamed_table_stays_in_its_band() {
    const ROWS: [usize; 2] = [600, 1_200];
    let [(few_pages, few), (pages, many)] = ROWS.map(streamed);
    let more = ROWS[1] - ROWS[0];
    let more_pages = pages - few_pages;
    assert!(
        more_pages > 60 && more > 7 * more_pages,
        "{more_pages} pages more"
    );
    assert!(
        many.most * 100 <= few.most * 102,
        "{} bytes at once for {} rows, and {} for {}",
        many.most,
        ROWS[1],
        few.most,
        ROWS[0]
    );
    let of = |each: usize, page: usize| (each * more + page * more_pages) as i64;
    let left = (many.blocks - few.blocks, many.bytes - few.bytes);
    assert!(left.0 <= of(0, 1), "{} blocks more", left.0);
    assert!(left.1 <= of(4 + 3 * 2, 128), "{} bytes more", left.1);
}
