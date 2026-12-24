//! A report of twenty pages made in code (`tinker_pdf::layout_api`), and the markup
//! that says the same.
//!
//! The layout group times the one, and in the build of the planning baseline, which has
//! no layout API, the other. `determinism.rs` takes this file alone, by path, as it does
//! `plates.rs`: it holds the two to be one document and hashes the bytes of it. What the
//! report says is by formula, so every target makes the same.

use tinker_pdf::epub::read::{Resources, Unavailable};
use tinker_pdf::epub::Limits;
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::layout_api::{
    Align, Cell, Column, Division, Edges, Font, Image, Layout, Length, List, Marker, Paragraph,
    Row, RowGroup, Rule, Side, Span, Style, Table,
};
#[cfg(not(tinker_planning_baseline))]
use tinker_pdf::Color;
use tinker_pdf::{DocumentBuilder, FromHtml, HtmlReport, PageBox};

/// How many pages the report has in the box that a book is opened at.
pub const PAGES: usize = 20;

/// How many depots it is of, each a chapter that begins a page.
const DEPOTS: usize = 5;

/// What each month's rows are of.
const GOODS: [&str; 6] = ["Timber", "Slate", "Lime", "Rope", "Nails", "Tar"];

/// The months that a chapter's table has a group of rows for.
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// What the report's sentences are made of. A long word says where it may be broken, so
/// that no build needs a dictionary for it.
const WORDS: [&str; 19] = [
    "of",
    "the",
    "stores",
    "that",
    "were",
    "ac\u{ad}count\u{ad}ed",
    "for",
    "in",
    "each",
    "ware\u{ad}house",
    "no",
    "more",
    "than",
    "a",
    "third",
    "is",
    "re\u{ad}place\u{ad}able",
    "by",
    "de\u{ad}liv\u{ad}er\u{ad}ies",
];

/// The files that the report is made of.
#[derive(Clone)]
pub struct Files {
    /// The regular face of the family that it is set in.
    pub regular: Vec<u8>,
    /// The bold one.
    pub bold: Vec<u8>,
    /// The picture at the head of each chapter, half as wide again as it is high.
    pub seal: Vec<u8>,
}

impl Resources for Files {
    fn fetch(
        &mut self,
        _: &str,
        reference: &str,
        _: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        let bytes = match reference {
            "regular.ttf" => &self.regular,
            "bold.ttf" => &self.bold,
            "seal.png" => &self.seal,
            _ => return Err(Unavailable::Missing),
        };
        Ok((reference.to_owned(), bytes.clone()))
    }
}

/// `count` words, others for another `of`.
fn words(of: usize, count: usize) -> String {
    let word = |at: usize| WORDS[(of * 5 + at * 7 + at * at / 3) % WORDS.len()];
    let words: Vec<&str> = (0..count).map(word).collect();
    format!("It is {}.", words.join(" "))
}

/// What a depot had, took in and gave out of one of the goods in a month.
fn counts(depot: usize, month: usize, good: usize) -> [String; 3] {
    let seed = depot * 131 + month * 37 + good * 11;
    [400 + seed * 7 % 550, seed * 13 % 97, seed * 5 % 89].map(|count| count.to_string())
}

/// The report, made in code.
#[cfg(not(tinker_planning_baseline))]
pub fn report(files: &Files) -> Layout {
    let line = || Rule::solid(0.5).color(Color::rgb(96, 104, 112));
    let seal = Image::new(files.seal.clone())
        .alt("The seal of the stores")
        .style(Style::new().float(Side::Right).width(60.0).margin(Edges {
            left: Length::Points(10.0),
            bottom: Length::Points(4.0),
            ..Edges::all(0.0)
        }));
    let figure = |text: String| Cell::new(text).style(Style::new().align(Align::End));
    let shaded = || Style::new().background(Color::rgb(228, 232, 236));
    let chapter = |depot: usize| {
        let text = |at: usize, count: usize| words(depot * 10 + at, count);
        let justified = || Style::new().align(Align::Justify);
        let mut table = Table::new()
            .caption(Paragraph::new(format!("What depot {depot} held")))
            .columns([
                Column::of(Length::Percent(28.0)),
                Column::of(Length::Percent(24.0)),
                Column::of(Length::Percent(16.0)).times(3),
            ])
            .header(Row::new(["Month", "Goods", "Held", "In", "Out"]).style(shaded()))
            .footer(
                Row::new([Cell::new("As counted by the depot itself").span(5, 1)]).style(shaded()),
            )
            .style(
                Style::new()
                    .collapsed_borders()
                    .width(Length::Percent(100.0)),
            )
            .class("held");
        for (month, name) in MONTHS.iter().enumerate() {
            let rows = GOODS.iter().enumerate().map(|(good, goods)| {
                let named = || Cell::new(*name).heading().span(1, GOODS.len() as u32);
                let first = (good == 0).then(named);
                let counts = counts(depot, month, good).map(figure);
                let cells = first.into_iter().chain([Cell::new(*goods)]).chain(counts);
                Row::new(cells)
            });
            table = table.group(RowGroup::new(rows).style(Style::new().keep_together()));
        }
        Division::new()
            .language("en")
            .style(Style::new().break_before())
            .add(Paragraph::heading(2, format!("Depot {depot}")).id(&format!("depot-{depot}")))
            .add(seal.clone())
            .add(
                Paragraph::new(text(0, 70))
                    .add(" ")
                    .add(Span::new("What it held").link(&format!("#held-{depot}")))
                    .add(" is told of below.")
                    .style(justified()),
            )
            .add(Paragraph::new(text(1, 90)).style(justified()))
            .add(List::numbered().items([2, 3, 4].map(|at| text(at, 12))))
            .add(
                Division::new()
                    .style(
                        justified()
                            .columns(2)
                            .column_gap(16.0)
                            .column_rule(line())
                            .border_top(line())
                            .border_bottom(line()),
                    )
                    .add_all([5, 6].map(|at| Paragraph::new(text(at, 80))))
                    .add(
                        List::bulleted()
                            .markers(Marker::Square)
                            .items([7, 8, 9].map(|at| text(at, 5))),
                    ),
            )
            .add(table.id(&format!("held-{depot}")))
    };
    Layout::new()
        .title("Stores by Depot")
        .language("en")
        .font(Font::new("Report", files.regular.clone()))
        .font(Font::new("Report", files.bold.clone()).bold())
        .stylesheet(".held td, .held th { border: 0.5pt solid #606870; padding: 2pt 5pt }")
        .style(
            Style::new()
                .font_family("Report")
                .font_size(10.0)
                .line_height(1.4),
        )
        .add_all((1..=DEPOTS).map(chapter))
}

/// The report's markup: what the elements of [`report`] are in HTML, in their order, with
/// [`FACES`] in its head, and what they say of how they look in [`SHEET`].
pub fn markup() -> String {
    let mut body = String::new();
    for depot in 1..=DEPOTS {
        let text = |at: usize, count: usize| words(depot * 10 + at, count);
        let items = |of: [usize; 3], count: usize| -> String {
            let item = |at: usize| format!("<li>{}</li>", text(at, count));
            of.map(item).concat()
        };
        let mut rows = String::new();
        for (month, name) in MONTHS.iter().enumerate() {
            rows.push_str("<tbody>");
            for (good, goods) in GOODS.iter().enumerate() {
                let first = if good == 0 {
                    let rows = GOODS.len();
                    format!("<th scope=\"row\" rowspan=\"{rows}\">{name}</th>")
                } else {
                    String::new()
                };
                let [held, taken, given] = counts(depot, month, good);
                rows.push_str(&format!(
                    "<tr>{first}<td>{goods}</td><td class=\"n\">{held}</td>\
                     <td class=\"n\">{taken}</td><td class=\"n\">{given}</td></tr>"
                ));
            }
            rows.push_str("</tbody>");
        }
        body.push_str(&format!(
            "<div class=\"depot\" lang=\"en\"><h2 id=\"depot-{depot}\">Depot {depot}</h2>\
             <img src=\"seal.png\" alt=\"The seal of the stores\"/>\
             <p class=\"j\">{} <a href=\"#held-{depot}\">What it held</a> is told of below.</p>\
             <p class=\"j\">{}</p><ol>{}</ol><div class=\"j two\"><p>{}</p><p>{}</p>\
             <ul>{}</ul></div><table class=\"held\" id=\"held-{depot}\">\
             <caption><p>What depot {depot} held</p></caption><colgroup><col class=\"month\"/>\
             <col class=\"goods\"/><col span=\"3\" class=\"count\"/></colgroup>\
             <thead><tr><th scope=\"col\">Month</th><th scope=\"col\">Goods</th>\
             <th scope=\"col\">Held</th><th scope=\"col\">In</th><th scope=\"col\">Out</th></tr>\
             </thead>{rows}<tfoot><tr><td colspan=\"5\">As counted by the depot itself</td></tr>\
             </tfoot></table></div>",
            text(0, 70),
            text(1, 90),
            items([2, 3, 4], 12),
            text(5, 80),
            text(6, 80),
            items([7, 8, 9], 5),
        ));
    }
    format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"en\"><head>\
         <title>Stores by Depot</title><style>{FACES}</style></head><body>{body}</body></html>"
    )
}

/// The faces that [`markup`] is set in.
const FACES: &str = "
    @font-face { font-family: Report; src: url(regular.ttf) }
    @font-face { font-family: Report; font-weight: 700; src: url(bold.ttf) }";

/// The style sheet of [`markup`].
pub const SHEET: &str = "
    body { margin: 0; font-family: Report; font-size: 10pt; line-height: 1.4 }
    .depot { page-break-before: always }
    img { float: right; width: 60pt; margin: 0 0 4pt 10pt }
    .j { text-align: justify }
    .two { column-count: 2; column-gap: 16pt; column-rule: 0.5pt solid #606870;
           border-top: 0.5pt solid #606870; border-bottom: 0.5pt solid #606870 }
    ul { list-style-type: square }
    table { border-collapse: collapse; width: 100% }
    .month { width: 28% } .goods { width: 24% } .count { width: 16% }
    tbody, thead, tfoot { page-break-inside: avoid }
    thead tr, tfoot tr { background: #e4e8ec }
    .n { text-align: right }
    .held td, .held th { border: 0.5pt solid #606870; padding: 2pt 5pt }";

/// The document that the report is laid out into, on pages of `page`, and what laying it
/// out had to pass over.
#[cfg(not(tinker_planning_baseline))]
pub fn written(files: &Files, page: PageBox) -> (Vec<u8>, HtmlReport) {
    let laid = report(files).pages(page);
    let (builder, said) = laid.expect("the report is laid out");
    (builder.finish(), said)
}

/// The planning baseline has no layout API: it lays the report's markup out.
#[cfg(tinker_planning_baseline)]
pub fn written(files: &Files, page: PageBox) -> (Vec<u8>, HtmlReport) {
    from_markup(files, page)
}

/// The document that the report's markup is laid out into.
pub fn from_markup(files: &Files, page: PageBox) -> (Vec<u8>, HtmlReport) {
    let laid = DocumentBuilder::from_html_with(markup(), SHEET, page, &mut files.clone());
    let (builder, said) = laid.expect("the markup is laid out");
    (builder.finish(), said)
}
