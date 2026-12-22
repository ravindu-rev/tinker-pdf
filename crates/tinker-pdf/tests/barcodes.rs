//! Barcodes drawn on a builder's page (`docs/design/barcodes.md`, *Drawing*),
//! read back out of the finished document: what the page paints is the
//! symbol's own modules at the scale asked for, with its clear space and its
//! text beside them.
//!
//! That a symbol says what its data does is its encoder's to prove, against
//! the examples its specification publishes (`tinker-pdf-barcode`).

mod written_support;

use tinker_pdf::barcode::{
    self, AustraliaPostFormat, Bar, CustomerInformation, Place, Symbol, SymbolInk, SymbolStyle,
};
use tinker_pdf::{Document, DocumentBuilder, ItemKind, PathItem, PathSegment, VectorOptions};
use written_support::authored;

/// Points to a micrometre, the unit the postal codes' measures are in.
const MICROMETRE: f64 = 72.0 / 25_400.0;

/// `symbol` drawn at (`x`, `y`) on a page of its own.
fn drawn(symbol: &Symbol, x: f64, y: f64, style: &SymbolStyle<'_>) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(400.0, 200.0, |page| {
        assert!(barcode::draw(page, symbol, x, y, style));
    });
    authored("a symbol", builder.finish())
}

/// What the page paints, its text aside.
fn painted(document: &Document) -> Vec<PathItem> {
    let page = document.page(0).expect("the page");
    page.vector_data(&VectorOptions::default()).items
}

/// The rectangles of a path that is nothing but `re`s, each its two corners.
fn rectangles(item: &PathItem) -> Vec<[f64; 4]> {
    item.segments
        .chunks(5)
        .map(|rectangle| match *rectangle {
            [PathSegment::MoveTo { x: x0, y: y0 }, PathSegment::LineTo { x: x1, y: y1 }, PathSegment::LineTo { x: x2, y: y2 }, PathSegment::LineTo { x: x3, y: y3 }, PathSegment::Close] =>
            {
                assert_eq!((y0, x1, y2, x3), (y1, x2, y3, x0), "a rectangle on the axes");
                [x0, y0, x2, y2]
            }
            _ => panic!("a segment that is no part of a rectangle: {rectangle:?}"),
        })
        .collect()
}

#[track_caller]
fn near(got: f64, want: f64, what: &str) {
    assert!((got - want).abs() < 1e-6, "{what}: {got}, not {want}");
}

/// Every symbology's symbol, at several scales, with its text and without:
/// the page paints one path, filled once in black, and its rectangles are the
/// symbol's modules at the scale asked for, inside the clear space the extent
/// includes. The text is the symbol's, from the first bar on, in a line of
/// its own beyond the clear space.
#[test]
fn symbols_draw_their_modules() {
    let mail = barcode::intelligent_mail("01234567094987654321", "01234567891");
    let mail = mail.expect("a mail piece");
    let mut below = mail.clone();
    below.text[0].place = Place::Below;
    let symbols = [
        ("Intelligent Mail", mail),
        ("Intelligent Mail with its text below", below),
        (
            "Australia Post",
            barcode::australia_post(
                "39549554",
                CustomerInformation::Characters("A124B"),
                Some(AustraliaPostFormat::Customer2),
            )
            .expect("a delivery point"),
        ),
        (
            "Japan Post",
            barcode::japan_post("263-0023", "3-20-5-403").expect("an address"),
        ),
    ];
    let (x, y) = (31.0, 47.5);
    for (name, symbol) in &symbols {
        for scale in [0.8, 1.0, 1.15] {
            for font in [None, Some(&b"F1"[..])] {
                let what = format!("{name} at {scale}, text {}", font.is_some());
                let style = SymbolStyle {
                    scale,
                    font,
                    text_size: 9.0,
                    ..SymbolStyle::default()
                };
                let document = drawn(symbol, x, y, &style);

                // Where the symbol's own measures put each part.
                let line = |place| {
                    let any = symbol.text.iter().any(|text| text.place == place);
                    if font.is_some() && any {
                        9.0
                    } else {
                        0.0
                    }
                };
                let clear = symbol.clear_space;
                let clear = [clear.left, clear.right, clear.above, clear.below]
                    .map(|side| f64::from(side) * MICROMETRE);
                let unit = MICROMETRE * scale;
                let (width, height) = symbol.modules.size();
                let left = x + clear[0];
                let bottom = y + line(Place::Below) + clear[3];
                let top = bottom + f64::from(height) * unit;

                let items = painted(&document);
                let [item] = items.as_slice() else {
                    panic!("{what}: {} items, not the one path", items.len());
                };
                assert_eq!(item.kind, ItemKind::Fill, "{what}");
                let fill = item.fill.as_ref().expect("a fill's paint");
                assert_eq!(fill.light, [0, 0, 0], "{what}");
                let (modules, rectangles) = (symbol.modules.rectangles(), rectangles(item));
                assert_eq!(rectangles.len(), modules.len(), "{what}");
                for (got, module) in rectangles.iter().zip(&modules) {
                    let want = [
                        left + f64::from(module.x) * unit,
                        bottom + f64::from(module.y) * unit,
                        left + f64::from(module.x + module.width) * unit,
                        bottom + f64::from(module.y + module.height) * unit,
                    ];
                    for (got, want) in got.iter().zip(want) {
                        near(*got, want, &what);
                    }
                }

                let extent = barcode::extent(symbol, &style);
                let right = left + f64::from(width) * unit + clear[1];
                near(x + extent.0, right, &what);
                near(y + extent.1, top + clear[2] + line(Place::Above), &what);

                let text = document.page(0).expect("the page").text();
                let lines: Vec<_> = text.lines().iter().map(|line| line.text.clone()).collect();
                let texts: Vec<_> = match font {
                    None => Vec::new(),
                    Some(_) => symbol.text.iter().map(|t| t.characters.clone()).collect(),
                };
                assert_eq!(lines, texts, "{what}");
                for (read, text) in text.lines().iter().zip(&symbol.text) {
                    let floor = match text.place {
                        Place::Above => top + clear[2],
                        Place::Below => y,
                    };
                    // A quarter of the line below the baseline and the rest
                    // above it holds a text face's descenders and capitals.
                    near(read.chars[0].origin.0, left, &what);
                    near(read.chars[0].origin.1, floor + 9.0 / 4.0, &what);
                    let end = read.quad.bounds().2;
                    assert!(end <= x + extent.0, "{what}: the line ends at {end}");
                }
            }
        }
    }
}

/// What the page fills with has no say in a symbol unless it is asked for, and
/// a symbol leaves it, and the page's coordinates, as they were.
#[test]
fn a_symbol_takes_the_pages_colour_only_where_asked() {
    let symbol = barcode::australia_post("39549554", CustomerInformation::None, None)
        .expect("a delivery point");
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 100.0, |page| {
        page.raw(b"1 0 0 rg");
        for ink in [SymbolInk::Black, SymbolInk::Page] {
            let style = SymbolStyle {
                ink,
                ..SymbolStyle::default()
            };
            assert!(barcode::draw(page, &symbol, 10.0, 10.0, &style));
        }
        page.raw(b"1 2 3 4 re f");
    });
    let items = painted(&authored("two symbols", builder.finish()));
    let colours: Vec<[u8; 3]> = items
        .iter()
        .map(|item| item.fill.as_ref().expect("a fill's paint").light)
        .collect();
    assert_eq!(colours, [[0, 0, 0], [255, 0, 0], [255, 0, 0]]);
    assert_eq!(rectangles(&items[2]), [[1.0, 2.0, 4.0, 6.0]]);
}

/// A place, a scale or a text size no drawing has draws nothing at all.
#[test]
fn a_symbol_with_no_place_or_no_size_is_refused() {
    let bars = [Bar::Full, Bar::Tracker];
    let symbol = barcode::australia_post("39549554", CustomerInformation::Bars(&bars), None)
        .expect("a delivery point");
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 100.0, |page| {
        let style = SymbolStyle::default();
        assert!(!barcode::draw(page, &symbol, f64::NAN, 0.0, &style));
        assert!(!barcode::draw(page, &symbol, 0.0, f64::INFINITY, &style));
        for size in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let scaled = SymbolStyle {
                scale: size,
                ..style
            };
            assert!(!barcode::draw(page, &symbol, 0.0, 0.0, &scaled));
            let lettered = SymbolStyle {
                text_size: size,
                ..style
            };
            assert!(!barcode::draw(page, &symbol, 0.0, 0.0, &lettered));
        }
    });
    let document = authored("a page of refusals", builder.finish());
    assert!(painted(&document).is_empty());
}
