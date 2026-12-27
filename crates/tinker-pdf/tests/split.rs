//! A document split into pieces, by each of the ways there is: where the
//! pieces are, what they are named, and that each is a document of its own.

#[path = "../../tinker-pdf-cos/tests/removed_support/mod.rs"]
mod removed_support;
mod render_support;
mod written_support;

use render_support::{raw_pdf, raw_stream};
use tinker_pdf::split::{by_blank_pages, by_count, by_outline, by_size, Piece, Split};
use tinker_pdf::split::{SplitError, SplitWarning};
use tinker_pdf::write::{self, FontPolicy, SaveOptions};
use tinker_pdf::{
    DefectKind, DestKind, Document, DocumentBuilder, FindingKind, OutlineEntry, OutlineItem,
    PdfUaPart, Target, WriteOptions,
};
use tinker_pdf_cos::{CosDocument, ObjRef};
use written_support::Expected;

/// How many pages [`document`] has: the third object is the first of them.
const PAGES: u32 = 8;

/// The numbers of the first page, of the first content stream, and of what
/// comes after those.
const PAGE: u32 = 3;
const CONTENT: u32 = PAGE + PAGES;
const FONT: u32 = CONTENT + PAGES;
const OUTLINE: u32 = FONT + 1;

/// A document of eight pages, each saying which it is, labelled i, ii, 1, 2 and
/// so on, with an outline of
///
/// - *Scope*, on the second page, over *Terms*, on the third by its name;
/// - *Results: 2024/25*, on the fourth by an action;
/// - *Scope* again, on the sixth;
/// - one without a title that goes nowhere, over *Deep*, on the eighth;
/// - *The web*, which goes to an address.
///
/// The first page links to the fourth, and to the third by its name.
fn document() -> Vec<u8> {
    let kids: Vec<String> = (0..PAGES)
        .map(|page| format!("{} 0 R", PAGE + page))
        .collect();
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /Outlines {OUTLINE} 0 R \
             /PageLabels << /Nums [0 << /S /r >> 2 << /S /D >>] >> \
             /Names << /Dests << /Names [(terms) [{} 0 R /Fit]] >> >> >>",
            PAGE + 2
        ),
        format!(
            "<< /Type /Pages /Count {PAGES} /Kids [{}] /MediaBox [0 0 200 100] \
             /Resources << /Font << /F {FONT} 0 R >> >> >>",
            kids.join(" ")
        ),
    ];
    let link = |to: &str, x: u32| {
        format!(
            "<< /Type /Annot /Subtype /Link /Rect [{x} 60 {} 80] /Border [0 0 0] {to} >>",
            x + 20
        )
    };
    for page in 0..PAGES {
        let links = match page {
            0 => format!(
                "/Annots [{} {}]",
                link(&format!("/Dest [{} 0 R /Fit]", PAGE + 3), 20),
                link("/A << /S /GoTo /D (terms) >>", 60)
            ),
            _ => String::new(),
        };
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /Contents {} 0 R {links} >>",
            CONTENT + page
        ));
    }
    let mut objects: Vec<Vec<u8>> = objects.into_iter().map(String::into_bytes).collect();
    for page in 1..=PAGES {
        let says = format!("BT /F 12 Tf 20 20 Td (page {page}) Tj ET");
        objects.push(raw_stream("", says.as_bytes()));
    }
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    let items = OUTLINE + 1;
    objects.push(
        format!(
            "<< /Type /Outlines /First {items} 0 R /Last {} 0 R /Count 7 >>",
            items + 4
        )
        .into_bytes(),
    );
    let under = items + 5;
    let at_top = [
        format!(
            "/Title (Scope) /Dest [{} 0 R /Fit] /First {under} 0 R /Last {under} 0 R /Count 1",
            PAGE + 1
        ),
        format!(
            "/Title (Results: 2024/25) /A << /S /GoTo /D [{} 0 R /XYZ 0 50 0] >>",
            PAGE + 3
        ),
        format!("/Title (Scope) /Dest [{} 0 R /Fit]", PAGE + 5),
        format!("/Title () /First {0} 0 R /Last {0} 0 R /Count 1", under + 1),
        "/Title (The web) /A << /S /URI /URI (https://example.org/) >>".to_string(),
    ];
    let last = items + at_top.len() as u32 - 1;
    for (item, says) in (items..).zip(at_top) {
        let before = match item > items {
            true => format!("/Prev {} 0 R", item - 1),
            false => String::new(),
        };
        let after = match item < last {
            true => format!("/Next {} 0 R", item + 1),
            false => String::new(),
        };
        objects.push(format!("<< {says} /Parent {OUTLINE} 0 R {before} {after} >>").into_bytes());
    }
    objects.push(format!("<< /Title (Terms) /Dest (terms) /Parent {items} 0 R >>").into_bytes());
    objects.push(
        format!(
            "<< /Title (Deep) /Dest [{} 0 R /Fit] /Parent {} 0 R >>",
            PAGE + 7,
            items + 3
        )
        .into_bytes(),
    );
    raw_pdf(&objects)
}

fn open(bytes: &[u8]) -> Document {
    Document::open(bytes.to_vec()).expect("it opens")
}

/// Written as it stands, with no font cut, so that what is in it can be read.
fn plain() -> SaveOptions {
    SaveOptions {
        fonts: FontPolicy::Keep,
        write: WriteOptions {
            compress: false,
            ..WriteOptions::default()
        },
        ..SaveOptions::default()
    }
}

/// The document `piece` of `source` is, held to be a sound one.
fn made(source: &[u8], piece: &Piece) -> Document {
    let saved = piece.save(&open(source), &plain()).expect("it is a piece");
    let made = written_support::rewritten(&piece.name, source, &saved.bytes);
    removed_support::none_is_left(&piece.name, made.cos());
    made
}

/// Each piece's name and its pages, counted from one as a reader does.
fn told(split: &Split) -> Vec<(&str, Vec<u32>)> {
    let pieces = split.pieces.iter();
    pieces
        .map(|piece| {
            (
                piece.name.as_str(),
                piece.pages.iter().map(|page| page + 1).collect(),
            )
        })
        .collect()
}

fn texts(document: &Document) -> Vec<String> {
    let pages = (0..document.page_count()).filter_map(|page| document.page(page));
    pages
        .map(|page| page.text().plain_text().trim().to_string())
        .collect()
}

/// The titles of an outline, those under one behind it in brackets.
fn titles(items: &[OutlineItem]) -> String {
    let titles = items.iter().map(|item| match item.children.is_empty() {
        true => item.title.clone(),
        false => format!("{} ({})", item.title, titles(&item.children)),
    });
    titles.collect::<Vec<_>>().join(", ")
}

/// How many page objects there are in `bytes`, in the page tree or not.
fn page_objects(bytes: &[u8]) -> usize {
    let document = CosDocument::open(bytes.to_vec()).expect("it opens");
    let (kind, page) = (document.intern(b"Type"), document.intern(b"Page"));
    let is_page = |number: &u32| {
        let object = document.get(ObjRef::new(*number, 0)).ok();
        let dict = object.as_ref().and_then(|object| object.as_dict());
        dict.and_then(|dict| dict.get_name(kind)) == Some(page)
    };
    (1..=document.max_object_number()).filter(is_page).count()
}

/// ED-12.1: the pieces of a document by a count of pages and by the items at
/// the top of its outline are the pages and the names they are to be, and each
/// is a document of its own, with what belongs to its pages and with no other
/// page of the one it is of.
#[test]
fn count_and_outline_splits() {
    let source = document();
    let input = open(&source);

    for (count, expected) in [
        (
            3,
            vec![
                ("0001-0003", vec![1, 2, 3]),
                ("0004-0006", vec![4, 5, 6]),
                ("0007-0008", vec![7, 8]),
            ],
        ),
        (
            4,
            vec![
                ("0001-0004", vec![1, 2, 3, 4]),
                ("0005-0008", vec![5, 6, 7, 8]),
            ],
        ),
        (
            7,
            vec![("0001-0007", vec![1, 2, 3, 4, 5, 6, 7]), ("0008", vec![8])],
        ),
        (100, vec![("0001-0008", vec![1, 2, 3, 4, 5, 6, 7, 8])]),
    ] {
        let split = by_count(&input, count).expect("it splits");
        assert_eq!(told(&split), expected, "{count} pages each");
        assert_eq!(split.warnings, []);
    }
    let single = by_count(&input, 1).expect("it splits");
    assert_eq!(single.pieces.len(), 8);
    assert_eq!(by_count(&input, 0), Err(SplitError::Setting("count")));

    // The first page's link to a page goes with that page, and is there with it.
    let links = |document: &Document| document.page(0).expect("a page").links().len();
    assert_eq!(links(&input), 2);
    for (count, there) in [(1, 0), (3, 1), (4, 2)] {
        let split = by_count(&input, count).expect("it splits");
        let piece = made(&source, &split.pieces[0]);
        assert_eq!(links(&piece), there, "{count} pages each");
    }

    let split = by_outline(&input).expect("it splits");
    assert_eq!(
        told(&split),
        [
            ("0001", vec![1]),
            ("Scope", vec![2, 3]),
            ("Results_ 2024_25", vec![4, 5]),
            ("Scope (2)", vec![6, 7]),
            // The fourth item has no title.
            ("4", vec![8]),
        ]
    );
    assert_eq!(
        split.warnings,
        [SplitWarning::ItemWithoutPage {
            item: 4,
            title: "The web".to_string()
        }]
    );

    let of_outline = [
        ("The web", vec!["i"]),
        ("Scope (Terms), The web", vec!["ii", "1"]),
        ("Results: 2024/25, The web", vec!["2", "3"]),
        ("Scope, The web", vec!["4", "5"]),
        (" (Deep), The web", vec!["6"]),
    ];
    for (piece, (outline, labels)) in split.pieces.iter().zip(of_outline) {
        let document = made(&source, piece);
        let says: Vec<String> = piece
            .pages
            .iter()
            .map(|page| format!("page {}", page + 1))
            .collect();
        assert_eq!(texts(&document), says, "{}", piece.name);
        assert_eq!(titles(&document.outline()), outline, "{}", piece.name);
        assert_eq!(document.page_labels(), labels, "{}", piece.name);
        let saved = piece.save(&input, &plain()).expect("it is a piece");
        assert_eq!(
            page_objects(&saved.bytes),
            piece.pages.len(),
            "{}",
            piece.name
        );
    }
}

/// Where several items begin on one page each has it, what is out of the order
/// of the pages is put in it, and an outline that leads nowhere splits nothing.
#[test]
fn an_outline_splits_whatever_its_order() {
    let outlined = |items: &[(&str, Option<u32>)]| {
        let mut builder = DocumentBuilder::new();
        for _ in 0..6 {
            builder.add_page(100.0, 100.0, |_| {});
        }
        let entry = |(title, page): &(&str, Option<u32>)| OutlineEntry {
            title: (*title).to_string(),
            target: page.map(|index| Target::Page {
                index,
                view: DestKind::Fit,
            }),
            open: false,
            children: Vec::new(),
            ..OutlineEntry::default()
        };
        assert!(builder.set_outline(items.iter().map(entry).collect()));
        written_support::authored("an outline over six pages", builder.finish())
    };
    let split = by_outline(&outlined(&[
        ("last", Some(4)),
        ("first", Some(0)),
        ("same", Some(2)),
        ("page", Some(2)),
    ]));
    assert_eq!(
        told(&split.expect("it splits")),
        [
            ("first", vec![1, 2]),
            ("same", vec![3]),
            ("page", vec![3, 4]),
            ("last", vec![5, 6]),
        ]
    );
    for document in [outlined(&[]), outlined(&[("nowhere", None)])] {
        assert_eq!(by_outline(&document), Err(SplitError::NoItems));
    }
}

/// A piece is made of any pages, in any order, and of none it is refused.
#[test]
fn a_piece_is_the_pages_it_names() {
    let source = document();
    let piece = Piece {
        name: "turned round".to_string(),
        pages: vec![7, 2, 1],
    };
    let document = made(&source, &piece);
    assert_eq!(texts(&document), ["page 8", "page 3", "page 2"]);
    assert_eq!(document.page_labels(), ["6", "1", "ii"]);
    assert_eq!(
        titles(&document.outline()),
        "Scope (Terms),  (Deep), The web"
    );

    let refused = |pages: Vec<u32>| {
        let piece = Piece {
            name: String::new(),
            pages,
        };
        let refused = piece.save(&open(&source), &plain());
        refused.map(|_| ()).expect_err("it is no piece")
    };
    assert_eq!(refused(Vec::new()), SplitError::Empty);
    assert_eq!(
        refused(vec![0, 8]),
        SplitError::NoPage { page: 8, count: 8 }
    );
}

/// A document of a page for each of `pages`: what is said of it, its content
/// and what else stands in its dictionary. It has a layer, `L`, that is not
/// shown.
fn of_pages(pages: &[(&str, &str, &str)]) -> Vec<u8> {
    let first = 5;
    let numbers = (first..).step_by(2).take(pages.len());
    let kids: Vec<String> = numbers.map(|page| format!("{page} 0 R")).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R \
          /OCProperties << /OCGs [4 0 R] /D << /OFF [4 0 R] >> >> >>"
            .to_vec(),
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] /MediaBox [0 0 200 100] \
             /Resources << /Font << /F 3 0 R /G << /Type /Font /Subtype /Type1 \
             /BaseFont /Nobodys /Encoding << /Differences [65 /g1 /g2 /space] >> >> >> \
             /Properties << /L 4 0 R >> >> >>",
            pages.len(),
            kids.join(" ")
        )
        .into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /OCG /Name (Answers) >>".to_vec(),
    ];
    for (at, (_, content, entries)) in (first..).step_by(2).zip(pages) {
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /Contents {} 0 R {entries} >>",
            at + 1
        );
        objects.push(page.into_bytes());
        objects.push(raw_stream("", content.as_bytes()));
    }
    raw_pdf(&objects)
}

/// ED-12.3: a document is split at its blank pages, which are in no piece, and
/// at none that has something on it.
#[test]
fn blank_separators_split() {
    let drawn = ("drawn on", "10 10 20 20 re f", "");
    let blank = ("nothing", "", "");
    let source = of_pages(&[
        blank, drawn, drawn, blank, drawn, blank, blank, drawn, drawn, drawn, blank,
    ]);
    let split = by_blank_pages(&open(&source));
    assert_eq!(
        told(&split),
        [
            ("0002-0003", vec![2, 3]),
            ("0005", vec![5]),
            ("0008-0010", vec![8, 9, 10]),
        ]
    );
    assert_eq!(split.warnings, []);
    for piece in &split.pieces {
        let document = made(&source, piece);
        assert_eq!(document.page_count() as usize, piece.pages.len());
    }
    // None is a separator, and all are.
    assert_eq!(
        told(&by_blank_pages(&open(&of_pages(&[drawn, drawn])))),
        [("0001-0002", vec![1, 2])]
    );
    assert_eq!(told(&by_blank_pages(&open(&of_pages(&[blank, blank])))), []);

    for (is_blank, page) in [
        (true, ("only a state", "q 1 0 0 1 5 5 cm Q", "")),
        (true, ("outside what is shown", "300 300 20 20 re f", "")),
        (true, ("a space", "BT /F 12 Tf 20 20 Td ( ) Tj ET", "")),
        (false, ("words", "BT /F 12 Tf 20 20 Td (words) Tj ET", "")),
        (false, ("words that are not shown", "BT 3 Tr /F 12 Tf 20 20 Td (words) Tj ET", "")),
        (
            false,
            (
                "letters that no face is found for and nothing says what they are",
                "BT /G 12 Tf 20 20 Td (AB) Tj ET",
                "",
            ),
        ),
        (true, ("a space of that font", "BT /G 12 Tf 20 20 Td (C) Tj ET", "")),
        (false, ("painted white", "1 g 0 0 200 100 re f", "")),
        (
            false,
            (
                "on a layer that is not shown",
                "/OC /L BDC 10 10 20 20 re f EMC",
                "",
            ),
        ),
        (true, ("such a layer with nothing on it", "/OC /L BDC EMC", "")),
        (
            false,
            (
                "a note",
                "",
                "/Annots [<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /Contents (a note) >>]",
            ),
        ),
    ] {
        let split = by_blank_pages(&open(&of_pages(&[drawn, page, drawn])));
        let pieces = if is_blank { 2 } else { 1 };
        assert_eq!(split.pieces.len(), pieces, "{}", page.0);
    }
}

/// ED-12.2: no piece is written larger than the limit, each has as many pages
/// as it may, and a page that is over it by itself is a piece by itself and is
/// said to be.
#[test]
fn size_splits_stay_under_the_limit() {
    let thousand = |sizes: &[usize]| {
        // No two alike, so that none can be written once for two pages, and
        // none that a filter would make much smaller.
        let mut state = 0x2545_f491u32;
        let mut noise = |count: usize| -> String {
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                char::from(b'!' + (state >> 8) as u8 % 90)
            };
            (0..count).map(|_| next()).collect()
        };
        let contents: Vec<String> = sizes
            .iter()
            .map(|size| format!("%{}\n10 10 20 20 re f", noise(size * 1000)))
            .collect();
        let pages: Vec<_> = contents
            .iter()
            .map(|content| ("", content.as_str(), ""))
            .collect();
        of_pages(&pages)
    };

    // What is not a page's own content is some two thousand bytes at most.
    let source = thousand(&[10, 10, 10, 10, 50, 20, 10, 30, 10]);
    let split = by_size(&open(&source), 35_000, &plain()).expect("it splits");
    assert_eq!(
        told(&split),
        [
            ("0001-0003", vec![1, 2, 3]),
            ("0004", vec![4]),
            ("0005", vec![5]),
            ("0006-0007", vec![6, 7]),
            ("0008", vec![8]),
            ("0009", vec![9]),
        ]
    );
    let over = split.pieces[2]
        .save(&open(&source), &plain())
        .expect("it is a piece");
    assert_eq!(
        split.warnings,
        [SplitWarning::PageOverLimit {
            page: 4,
            bytes: over.bytes.len()
        }]
    );
    for piece in &split.pieces {
        made(&source, piece);
    }
    assert_eq!(
        by_size(&open(&source), 0, &plain()),
        Err(SplitError::Setting("limit"))
    );

    let source = thousand(&[1, 1, 1, 2, 3, 1, 1, 1, 1, 1, 1, 1, 6, 1, 1, 2, 1]);
    let input = open(&source);
    for options in [plain(), SaveOptions::default()] {
        let bytes = |piece: &Piece| {
            let saved = piece.save(&input, &options);
            saved.expect("it is a piece").bytes.len()
        };
        for limit in [1, 2_500, 5_000, 9_000, 100_000] {
            let split = by_size(&input, limit, &options).expect("it splits");
            let all: Vec<u32> = split
                .pieces
                .iter()
                .flat_map(|piece| piece.pages.clone())
                .collect();
            assert_eq!(all, (0..input.page_count()).collect::<Vec<_>>(), "{limit}");
            let mut over = Vec::new();
            for (piece, next) in split
                .pieces
                .iter()
                .zip(split.pieces.iter().skip(1).map(Some).chain([None]))
            {
                let size = bytes(piece);
                if size > limit {
                    assert_eq!(piece.pages.len(), 1, "{limit}: {}", piece.name);
                    over.push(SplitWarning::PageOverLimit {
                        page: piece.pages[0],
                        bytes: size,
                    });
                }
                if let Some(next) = next {
                    let mut more = piece.clone();
                    more.pages.push(next.pages[0]);
                    assert!(bytes(&more) > limit, "{limit}: {}", piece.name);
                }
            }
            assert_eq!(split.warnings, over, "{limit}");
        }
    }
}

/// A document of four pages that is as PDF/UA-1 asks of one, and says so. The
/// first page has a heading and the beginning of a paragraph that ends on the
/// second; the second a heading of its own; the third one of the second level
/// and a link to the fourth, which has a heading and a table.
fn accessible() -> Vec<u8> {
    let packet = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
                  xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description \
                  rdf:about=\"\" xmlns:pdfuaid=\"http://www.aiim.org/pdfua/ns/id/\" \
                  xmlns:dc=\"http://purl.org/dc/elements/1.1/\" pdfuaid:part=\"1\"><dc:title>\
                  <rdf:Alt><rdf:li xml:lang=\"x-default\">Four pages</rdf:li></rdf:Alt>\
                  </dc:title></rdf:Description></rdf:RDF></x:xmpmeta>";
    // A table directory with one entry: all of a program that is looked at.
    let program = b"00010000000100100003000468656164000000000000001C00000036>";
    let widths = "500 ".repeat(26);
    let mut objects: Vec<Vec<u8>> = [
        "<< /Type /Catalog /Pages 2 0 R /Metadata 3 0 R /StructTreeRoot 4 0 R \
         /MarkInfo << /Marked true >> /Lang (en) /ViewerPreferences << /DisplayDocTitle true >> >>",
        "<< /Type /Pages /Count 4 /Kids [9 0 R 10 0 R 11 0 R 12 0 R] /MediaBox [0 0 200 100] \
         /Resources << /Font << /F 6 0 R >> >> >>",
        "",
        "<< /Type /StructTreeRoot /K 18 0 R /ParentTree 5 0 R /ParentTreeNextKey 5 >>",
        "<< /Nums [0 [19 0 R 20 0 R] 1 [20 0 R 21 0 R] 2 [22 0 R 24 0 R] \
         3 [25 0 R 28 0 R 29 0 R] 4 24 0 R] >>",
        &format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /ABCDEF+Acme /FirstChar 65 \
             /LastChar 90 /Widths [{widths}] /Encoding /WinAnsiEncoding /FontDescriptor 7 0 R >>"
        ),
        "<< /Type /FontDescriptor /FontName /ABCDEF+Acme /Flags 32 /FontBBox [0 0 1000 1000] \
         /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 700 /StemV 80 /FontFile2 8 0 R >>",
        "",
    ]
    .map(|object| object.as_bytes().to_vec())
    .into();
    objects[2] = raw_stream("/Type /Metadata /Subtype /XML", packet.as_bytes());
    objects[7] = raw_stream("/Length1 28 /Filter /ASCIIHexDecode", program);
    for page in 0..4 {
        let links = if page == 2 { "/Annots [17 0 R]" } else { "" };
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /Contents {} 0 R /StructParents {page} /Tabs /S {links} >>",
            13 + page
        );
        objects.push(page.into_bytes());
    }
    for says in [
        &["ONE", "ON"][..],
        &["AND ON", "TWO"],
        &["UNDER", "TO FOUR"],
        &["FOUR", "A", "B"],
    ] {
        let lines = says.iter().enumerate().map(|(mcid, says)| {
            let up = 80 - 20 * mcid;
            format!("/P << /MCID {mcid} >> BDC BT /F 9 Tf 9 {up} Td ({says}) Tj ET EMC ")
        });
        objects.push(raw_stream("", lines.collect::<String>().as_bytes()));
    }
    for object in [
        "<< /Type /Annot /Subtype /Link /Rect [9 55 60 70] /Border [0 0 0] /StructParent 4 \
         /Contents (the fourth page) /F 4 /Dest [12 0 R /Fit] >>",
        "<< /Type /StructElem /S /Document /P 4 0 R \
         /K [19 0 R 20 0 R 21 0 R 22 0 R 23 0 R 25 0 R 26 0 R] >>",
        "<< /Type /StructElem /S /H1 /P 18 0 R /Pg 9 0 R /K 0 >>",
        "<< /Type /StructElem /S /P /P 18 0 R /Pg 9 0 R \
         /K [1 << /Type /MCR /Pg 10 0 R /MCID 0 >>] >>",
        "<< /Type /StructElem /S /H1 /P 18 0 R /Pg 10 0 R /K 1 >>",
        "<< /Type /StructElem /S /H2 /P 18 0 R /Pg 11 0 R /K 0 >>",
        "<< /Type /StructElem /S /P /P 18 0 R /K 24 0 R >>",
        "<< /Type /StructElem /S /Link /P 23 0 R /Pg 11 0 R \
         /K [1 << /Type /OBJR /Obj 17 0 R >>] >>",
        "<< /Type /StructElem /S /H1 /P 18 0 R /Pg 12 0 R /K 0 >>",
        "<< /Type /StructElem /S /Table /P 18 0 R /K 27 0 R >>",
        "<< /Type /StructElem /S /TR /P 26 0 R /K [28 0 R 29 0 R] >>",
        "<< /Type /StructElem /S /TH /P 27 0 R /Pg 12 0 R /K 1 \
         /A << /O /Table /Scope /Row >> >>",
        "<< /Type /StructElem /S /TD /P 27 0 R /Pg 12 0 R /K 2 >>",
    ] {
        objects.push(object.as_bytes().to_vec());
    }
    raw_pdf(&objects)
}

/// A tagged document keeps the rules of PDF/UA-1 it kept, whichever of its pages
/// are left of it and whether it is a piece or its pages were taken out: what
/// each page says is in the structure, and nothing else is. A heading goes with
/// its page as well, and no other takes its level.
#[test]
fn a_tagged_split_passes_what_it_passed() {
    let source = accessible();
    let header = Expected::Defect(DefectKind::BinaryCommentMissing);
    let input = written_support::expecting("a document for everyone", &source, &[header]);
    assert_eq!(input.validate_pdfua().part, Some(PdfUaPart::One));

    // The third page begins under a heading of the second.
    let begins_under = [Expected::PdfUa(FindingKind::HeadingLevelSkipped {
        previous: 0,
        level: 2,
    })];
    for (pages, expected) in [
        (&[0, 1, 2][..], &[][..]),
        (&[1, 2, 3], &[]),
        (&[0, 2, 3], &[]),
        (&[0, 1, 3], &[]),
        (&[3, 0], &[]),
        (&[0], &[]),
        (&[1], &[]),
        (&[3], &[]),
        (&[2], &begins_under),
        (&[2, 3], &begins_under),
    ] {
        let mut editor = input.editor();
        assert!(editor.keep_pages(pages));
        let kept = write::save(&mut editor, &plain()).bytes;
        let piece = Piece {
            name: "a tagged piece".to_string(),
            pages: pages.to_vec(),
        };
        let piece = piece.save(&input, &plain()).expect("it is a piece").bytes;
        for (label, bytes) in [("a tagged subset", kept), ("a tagged piece", piece)] {
            let document = written_support::expecting(label, &bytes, expected);
            removed_support::none_is_left(label, document.cos());
            assert_eq!(document.validate_pdfua().part, Some(PdfUaPart::One));
            let tree = document.structure().expect("it is tagged");
            assert_eq!(tree.warnings, [], "{label} {pages:?}");
            for page in 0..document.page_count() {
                let text = document.page(page).expect("a page").text();
                let read = tree.text_for_page(page, &text);
                assert_eq!(
                    (read.orphans, read.warnings.len()),
                    (0, 0),
                    "{label} {pages:?}"
                );
            }
        }
    }
}
