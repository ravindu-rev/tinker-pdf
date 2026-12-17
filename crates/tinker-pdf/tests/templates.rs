//! Templates of named regions (`docs/features/content-and-text.md`,
//! "Templates"), applied to generated families of documents: each member is
//! written by the builder with values generated for it, and a template made
//! once for the family reads each member's values back under their names.
//!
//! The members draw in Helvetica, whose widths a build reads from the font
//! dictionary's standard metrics, so the default and `bundled-fonts` builds
//! read the same text.

mod written_support;

use tinker_pdf::{Document, Template, TemplateWarning, TextRect};
use tinker_pdf_cos::DocumentBuilder;

/// `text` as the inside of a literal string (7.3.4.2).
fn literal(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
}

/// A one-page document, 400 by 300 points, whose content stream is
/// `content`, with Helvetica as `/F0`, held to the validate-on-save helper.
fn page_of(label: &str, content: &str) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    builder.add_page(400.0, 300.0, |page| page.raw(content.as_bytes()));
    let bytes = builder.finish();
    written_support::authored(label, &bytes)
}

/// A one-page document drawing each of `items` — a text, where its baseline
/// starts and its size — as a text object of its own in Helvetica.
fn member(label: &str, items: &[(String, f64, f64, f64)]) -> Document {
    let mut content = String::new();
    for (text, x, y, size) in items {
        let text = literal(text);
        content.push_str(&format!("BT /F0 {size} Tf {x} {y} Td ({text}) Tj ET\n"));
    }
    page_of(label, &content)
}

/// The invoices' customers, one a member.
const CUSTOMERS: [&str; 6] = [
    "Ada Lovelace",
    "Grace Hopper",
    "Alan Turing",
    "Edsger Dijkstra",
    "Barbara Liskov",
    "Donald Knuth",
];

/// One invoice of the family: its values, generated from its place in it.
struct Invoice {
    number: String,
    date: String,
    customer: String,
    street: String,
    city: String,
    amount: String,
}

impl Invoice {
    fn generated(at: usize) -> Invoice {
        Invoice {
            number: format!("INV-{:04}", 17 + at * 113),
            date: format!("2026-{:02}-{:02}", 1 + at, 3 + 4 * at),
            customer: CUSTOMERS[at % CUSTOMERS.len()].to_string(),
            street: format!("{} Analytical Row", 10 + 7 * at),
            city: format!("Cambridge CB{} {}QZ", 1 + at, 2 * at),
            amount: format!("{}.{:02}", 100 + at * 37, (at * 29) % 100),
        }
    }

    /// The page: a label and its value on each line at fixed places, the
    /// address on two lines, and the total's currency and amount as two text
    /// objects with a gap between them, which the text device reads as two
    /// lines of one row.
    fn drawn(&self, at: usize) -> Document {
        let item = |text: &str, x: f64, y: f64| (text.to_string(), x, y, 10.0);
        member(
            &format!("invoice {at}"),
            &[
                item("Invoice", 40.0, 260.0),
                item(&self.number, 120.0, 260.0),
                item("Date", 40.0, 240.0),
                item(&self.date, 120.0, 240.0),
                item("Customer", 40.0, 220.0),
                item(&self.customer, 120.0, 220.0),
                item(&self.street, 120.0, 200.0),
                item(&self.city, 120.0, 188.0),
                item("Total", 240.0, 60.0),
                item("EUR", 290.0, 60.0),
                item(&self.amount, 330.0, 60.0),
            ],
        )
    }
}

/// **Named regions return the generated values** (FT-33.1): one template,
/// a rectangle a field, applied to each of six invoices with generated
/// values at fixed places, returns every member's values under their names
/// and in the template's order — the labels beside them left out, the
/// address's two lines joined by a line feed, and the total's currency and
/// amount, two text objects on one baseline, joined by a space.
#[test]
fn named_regions_return_the_generated_values() {
    let template = Template::new()
        .region("number", TextRect::new(115.0, 255.0, 300.0, 272.0))
        .region("date", TextRect::new(115.0, 235.0, 300.0, 252.0))
        .region("customer", TextRect::new(115.0, 215.0, 380.0, 232.0))
        .region("address", TextRect::new(115.0, 182.0, 380.0, 212.0))
        .region("total", TextRect::new(285.0, 55.0, 390.0, 72.0))
        .region("nothing", TextRect::new(10.0, 100.0, 200.0, 150.0));
    for at in 0..6 {
        let invoice = Invoice::generated(at);
        let doc = invoice.drawn(at);
        let read = template.apply(&doc.page(0).expect("a page"));
        let names: Vec<&str> = read.values.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(
            names,
            ["number", "date", "customer", "address", "total", "nothing"]
        );
        assert_eq!(read.get("number"), Some(invoice.number.as_str()));
        assert_eq!(read.get("date"), Some(invoice.date.as_str()));
        assert_eq!(read.get("customer"), Some(invoice.customer.as_str()));
        assert_eq!(
            read.get("address"),
            Some(format!("{}\n{}", invoice.street, invoice.city).as_str())
        );
        assert_eq!(
            read.get("total"),
            Some(format!("EUR {}", invoice.amount).as_str())
        );
        assert_eq!(read.get("nothing"), Some(""), "a region holding nothing");
        assert_eq!(read.get("missing"), None, "no field of that name");
        assert_eq!(
            read.values[0].region,
            TextRect::new(115.0, 255.0, 300.0, 272.0)
        );
    }
}

/// The statements' payees.
const PAYEES: [&str; 7] = [
    "Coffee beans",
    "Rent",
    "Train ticket",
    "Bookshop",
    "Electricity",
    "Bakery",
    "Insurance",
];

/// Statement `statement`'s lines, generated from its place in the family:
/// each a date, a payee and an amount.
fn entries(statement: usize) -> Vec<[String; 3]> {
    (0..6)
        .map(|at| {
            [
                format!("2026-{:02}-{:02}", 1 + statement, 1 + 5 * at),
                PAYEES[(statement * 3 + at) % PAYEES.len()].to_string(),
                format!(
                    "{}.{:02}",
                    10 + 13 * at + 7 * statement,
                    (17 * at + 3 * statement) % 100
                ),
            ]
        })
        .collect()
}

/// **Column guides split lines into fields** (FT-33.2): one template, a
/// region with guides at x = 100 and x = 290, applied to three generated
/// statements — a header and six lines each, the date at 40, the payee at
/// 110 and the amount at 300, every other line one text object moved along
/// by `Td`, which the text device reads as one line with no space drawn, and
/// the rest three text objects, three lines on one baseline — returns each
/// line's three fields. In the second statement one amount is drawn from
/// 285, so the guide at 290 passes through it: it is read whole into the
/// amount's column, and reported by a typed warning naming the field, the
/// row, the guide and the value, not split.
#[test]
fn column_guides_split_lines_into_fields() {
    let template = Template::new().columns(
        "entries",
        TextRect::new(30.0, 140.0, 390.0, 262.0),
        &[290.0, 100.0, f64::NAN],
    );
    for statement in 0..3 {
        let lines = entries(statement);
        let mut content =
            String::from("BT /F0 10 Tf 40 250 Td (Date) Tj 70 0 Td (Description) Tj ET\n");
        content.push_str("BT /F0 10 Tf 300 250 Td (Amount) Tj ET\n");
        let crossing = (statement == 1).then_some(3);
        for (at, [date, payee, amount]) in lines.iter().enumerate() {
            let y = 230.0 - 14.0 * at as f64;
            let (date, payee, amount) = (literal(date), literal(payee), literal(amount));
            let amount_x = if crossing == Some(at) { 285.0 } else { 300.0 };
            if at % 2 == 0 && crossing != Some(at) {
                content.push_str(&format!(
                    "BT /F0 10 Tf 40 {y} Td ({date}) Tj 70 0 Td ({payee}) Tj \
                     190 0 Td ({amount}) Tj ET\n"
                ));
            } else {
                for (text, x) in [(date, 40.0), (payee, 110.0), (amount, amount_x)] {
                    content.push_str(&format!("BT /F0 10 Tf {x} {y} Td ({text}) Tj ET\n"));
                }
            }
        }
        let doc = page_of(&format!("statement {statement}"), &content);
        let read = template.apply(&doc.page(0).expect("a page"));
        assert_eq!(read.values.len(), 1);
        let mut want = vec![vec![
            "Date".to_string(),
            "Description".to_string(),
            "Amount".to_string(),
        ]];
        want.extend(lines.iter().map(|line| line.to_vec()));
        assert_eq!(read.values[0].rows, want, "statement {statement}");
        match crossing {
            Some(at) => assert_eq!(
                read.warnings,
                [TemplateWarning::Straddles {
                    field: "entries".to_string(),
                    row: at + 1,
                    guide: 290.0,
                    value: lines[at][2].clone(),
                }],
                "statement {statement}"
            ),
            None => assert!(read.warnings.is_empty(), "{:?}", read.warnings),
        }
    }

    // A field read whole is one column: its rows are its text's.
    let invoice = Invoice::generated(2);
    let doc = invoice.drawn(2);
    let read = Template::new()
        .region("address", TextRect::new(115.0, 182.0, 380.0, 212.0))
        .apply(&doc.page(0).expect("a page"));
    assert_eq!(
        read.values[0].rows,
        [vec![invoice.street.clone()], vec![invoice.city.clone()]]
    );
}
