//! What the detectors find on the pages of a document (`tinker_pdf::patterns`): what was planted
//! there, where it stands, and nothing on the committed documents but the days that some of them
//! have on their title pages.
//!
//! What each detector is held to is beside the code (`src/patterns/tests.rs`). Where a value is
//! asserted to stand somewhere it is held to the quads that the page's own search reports over the
//! same glyphs.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod committed_support;
mod written_support;

use committed_support::{committed, Source};
use tinker_pdf::patterns::{NationalId, PagePattern, PatternKind, PatternOptions, PhoneRegion};
use tinker_pdf::{Document, DocumentBuilder, Quad};
use written_support::authored;

/// A document of Helvetica pages, each of blocks of lines: the lines of one are 14 points apart
/// at 12 points and the blocks 60, and a tab in a line begins a column 200 points further on.
fn document(label: &str, pages: &[&[&[&str]]]) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    for blocks in pages {
        let mut content = String::from("BT /F0 12 Tf ");
        let mut y = 760.0;
        for block in *blocks {
            for line in *block {
                for (column, text) in line.split('\t').enumerate() {
                    let x = 40 + 200 * column;
                    let text = text.replace('(', "\\(").replace(')', "\\)");
                    content += &format!("1 0 0 1 {x} {y} Tm ({text}) Tj ");
                }
                y -= 14.0;
            }
            y -= 46.0;
        }
        content += "ET";
        builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    }
    authored(label, builder.finish())
}

/// Everything there is a rule for, with the telephone numbers of every region.
fn everything() -> PatternOptions {
    let mut options = PatternOptions::default();
    options.phone_regions = PhoneRegion::ALL.to_vec();
    options
}

/// The quads that a search of page `page` reports for each of `texts`, which are on one line each.
fn searched(document: &Document, page: u32, texts: &[&str]) -> Vec<Quad> {
    let page = document.page(page).expect("a page").text();
    let found = texts.iter().map(|text| {
        let quads = page.search(text);
        let [quad] = quads[..] else {
            panic!("{text:?} is there {} times", quads.len());
        };
        quad
    });
    found.collect()
}

/// A page of a letter with a value of each kind in its lines, one of them written over the end of
/// two, and a second page whose numbers stand in columns.
#[test]
fn what_is_planted_is_found_where_it_stands() {
    let letter: &[&[&str]] = &[
        &[
            "Dear Ms Example, born 12 March 1984 and of 85.07.30-033 28,",
            "your card 4111 1111 1111 1111 was declined; pay from",
            "DE89 3704 0044 0532 0130 00 or write to billing@example.org.",
        ],
        &[
            "The account to pay to in the end is GB29 NWBK 6016",
            "1331 9268 19, and we are at +44 20 7946",
            "0958 or on 192.168.1.20 from Monday on.",
        ],
        &["Clause 7.7.3.3 and order 4111 1111 1111 1112 are none."],
    ];
    let columns: &[&[&str]] = &[&[
        "4111 1111\t1111 1111",
        "Card\t5555 5555 5555 4444",
        "Social Security\t123-45-6789",
        "BSN\t123456782",
    ]];
    let document = document("planted", &[letter, columns]);
    let found = document.patterns(&PatternOptions::default());

    let belgian = PatternKind::NationalId(NationalId::BelgianRegisterNumber);
    let american = PatternKind::NationalId(NationalId::UnitedStatesSsn);
    let dutch = PatternKind::NationalId(NationalId::DutchBsn);
    let planted: [(PatternKind, u32, &[&str], &str); 11] = [
        (PatternKind::Date, 0, &["12 March 1984"], "1984-03-12"),
        (belgian, 0, &["85.07.30-033 28"], "85073003328"),
        (
            PatternKind::CardNumber,
            0,
            &["4111 1111 1111 1111"],
            "4111111111111111",
        ),
        (
            PatternKind::Iban,
            0,
            &["DE89 3704 0044 0532 0130 00"],
            "DE89370400440532013000",
        ),
        (
            PatternKind::Email,
            0,
            &["billing@example.org"],
            "billing@example.org",
        ),
        (
            PatternKind::Iban,
            0,
            &["GB29 NWBK 6016", "1331 9268 19"],
            "GB29NWBK60161331926819",
        ),
        (
            PatternKind::PhoneNumber,
            0,
            &["+44 20 7946", "0958"],
            "+442079460958",
        ),
        (PatternKind::IpAddress, 0, &["192.168.1.20"], "192.168.1.20"),
        (
            PatternKind::CardNumber,
            1,
            &["5555 5555 5555 4444"],
            "5555555555554444",
        ),
        (american, 1, &["123-45-6789"], "123456789"),
        // Its name is in the column beside it.
        (dutch, 1, &["123456782"], "123456782"),
    ];
    let told: Vec<(PatternKind, u32, &str, &str)> = found
        .iter()
        .map(|found| {
            (
                found.kind,
                found.page,
                found.text.as_str(),
                found.value.as_str(),
            )
        })
        .collect();
    let lines: Vec<String> = planted
        .iter()
        .map(|(_, _, lines, _)| lines.join(" "))
        .collect();
    let expected: Vec<_> = planted
        .iter()
        .zip(&lines)
        .map(|((kind, page, _, value), text)| (*kind, *page, text.as_str(), *value))
        .collect();
    assert_eq!(told, expected);
    for (found, (_, page, lines, _)) in found.iter().zip(&planted) {
        assert_eq!(found.quads, searched(&document, *page, lines), "{lines:?}");
    }

    // A page by itself has what the document has of it.
    let second = document
        .page(1)
        .expect("a page")
        .patterns(&PatternOptions::default());
    let of_it: Vec<PagePattern> = found.into_iter().filter(|found| found.page == 1).collect();
    assert_eq!(second, of_it);
    // And what was not asked for is not told.
    let mut cards = PatternOptions::nothing();
    cards.card_numbers = true;
    let kinds: Vec<PatternKind> = document
        .patterns(&cards)
        .iter()
        .map(|found| found.kind)
        .collect();
    assert_eq!(kinds, [PatternKind::CardNumber, PatternKind::CardNumber]);
}

/// **On the committed documents, which plant nothing, nothing is found** with every rule there is
/// but the day that five of the books were made on, which they say on their title pages.
#[cfg(feature = "epub")]
#[test]
fn nothing_is_found_where_nothing_was_planted() {
    let mut days = Vec::new();
    let mut characters = 0;
    for name in committed() {
        let document = Source::open(&name).doc;
        for page in document.pages() {
            characters += page.text().plain_text().chars().count();
        }
        for found in document.patterns(&everything()) {
            assert_eq!(found.kind, PatternKind::Date, "{name}: {found:?}");
            let file = name.rsplit('/').next().expect("a name").to_owned();
            days.push((file, found.text));
        }
    }
    let of = |file: &str, day: &str| (file.to_owned(), day.to_owned());
    assert_eq!(
        days,
        [
            of("pandoc-book-cover.epub", "2026-08-19"),
            of("pandoc-book-epub2.epub", "2026-08-19"),
            of("pandoc-book-nocover.epub", "2026-08-19"),
            of("pandoc-embedded-font.epub", "2026-08-29"),
            of("pandoc-plates.epub", "2026-08-19"),
        ]
    );
    assert!(characters > 10_000, "{characters} characters were read");
}
