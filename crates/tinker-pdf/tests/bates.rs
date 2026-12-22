//! Bates numbers on the pages of a set of documents
//! (`docs/features/editing.md`, *Bates numbers*).
//!
//! Each document is numbered, saved and read back, and what each page bears is
//! held against numbers counted here.

mod epub_support;
mod pagination_support;
mod render_support;
mod written_support;

use pagination_support::{
    band, chars, content, drawn, lines, objects, originals, pages, report, saved, style, DATE, SIZE,
};
use tinker_pdf::bates::BatesNumbering;
use tinker_pdf::pagination::{
    BatesCounter, HeaderFooter, PaginationError, Parity, TokenProblem, Tokens,
};
use tinker_pdf::{Document, DocumentBuilder, WriteMode};
use written_support::authored;

/// Five digits, between a prefix and a suffix, from `start`.
fn counter(start: u64) -> BatesCounter {
    BatesCounter {
        prefix: "ACME-".to_owned(),
        suffix: "/C".to_owned(),
        digits: 5,
        start,
    }
}

/// **The numbers of a set of documents run on from one to the next, and what
/// is said of each document is what its first page and its last bear.**
#[test]
fn numbers_run_on_across_files() {
    let mut numbering = BatesNumbering::new(counter(99_998), DATE);
    let mut next = 99_998;
    for count in [3u32, 1, 4] {
        let document = report("a document to number", count, true);
        let mut editor = document.editor();
        let range = numbering.number(&mut editor, &style()).expect("numbered");
        let end = next + u64::from(count);
        let numbers: Vec<String> = (next..end).map(|n| format!("ACME-{n:05}/C")).collect();
        assert_eq!(range.numbers, next..end);
        assert_eq!(Some(&range.first), numbers.first());
        assert_eq!(Some(&range.last), numbers.last());
        assert_eq!(range.laid.pages, (0..count).collect::<Vec<u32>>());
        assert!(range.laid.without_room.is_empty() && range.laid.missing.is_empty());

        let made = saved(
            "a document numbered",
            &document,
            &editor,
            WriteMode::Rewrite,
        );
        for (index, number) in (0u32..).zip(&numbers) {
            // It is all the page has besides what it had, at the right side of
            // its foot.
            let body = format!("Body {index}");
            assert_eq!(lines(&made, index), [body, number.clone()]);
            let last = chars(&made, index).pop().expect("the number's last");
            let corner = (last.origin.0 + 5.0, last.origin.1);
            assert!((corner.0 - (SIZE.0 - 36.0)).abs() < 0.01, "{corner:?}");
            assert!((corner.1 - 38.0).abs() < 0.01, "{corner:?}");
            assert!(last.artifact);
        }
        assert!(made.validate_pdfua().findings.len() <= document.validate_pdfua().findings.len());
        next = end;
        assert_eq!(numbering.counter, counter(next));
    }
}

/// A number is kept for every page that is to have one, and for no other: the
/// counter does not move for a document with none of them, and a page without
/// room for its number leaves a gap that is named.
#[test]
fn a_number_is_kept_for_each_page_that_is_to_have_one() {
    let mut numbering = BatesNumbering::new(counter(7), DATE);
    numbering.texts.tokens.pages = pages(1, None, Parity::All);
    numbering.texts.header = band("", "Page {page}, {bates}", "");
    let mut number = |label: &str, heights: &[f64]| {
        let mut builder = DocumentBuilder::new();
        for height in heights {
            builder.add_page(300.0, *height, |_| {});
        }
        let document = authored(label, builder.finish());
        let mut editor = document.editor();
        let range = numbering.number(&mut editor, &style()).expect("numbered");
        let made = saved(label, &document, &editor, WriteMode::Rewrite);
        let pages = 0..made.page_count();
        let said: Vec<Vec<String>> = pages.map(|index| lines(&made, index)).collect();
        (range, said, numbering.counter.start)
    };
    let (range, said, next) = number("a cover alone", &[400.0]);
    assert_eq!((range.numbers, next), (0..0, 7));
    assert!(range.first.is_empty() && range.last.is_empty());
    assert_eq!(said, [Vec::<String>::new()]);

    let (range, said, next) = number("a page too low", &[400.0, 400.0, 80.0, 400.0]);
    assert_eq!((range.numbers, next), (7..10, 10));
    assert_eq!(
        (range.first.as_str(), range.last.as_str()),
        ("ACME-00007/C", "ACME-00009/C")
    );
    assert_eq!(
        (range.laid.pages, range.laid.without_room),
        (vec![1, 3], vec![2])
    );
    let both = |page: u32, number: &str| vec![format!("Page {page}, {number}"), number.to_owned()];
    let expected = [
        vec![],
        both(2, "ACME-00007/C"),
        vec![],
        both(4, "ACME-00009/C"),
    ];
    assert_eq!(said, expected);
}

/// Texts that no number stands in, or that no number can be set in, are
/// refused before anything is changed, the counter included.
#[test]
fn a_numbering_that_cannot_be_set_is_refused() {
    let document = report("a document not to number", 2, false);
    let refused = |numbering: &mut BatesNumbering| {
        let had = numbering.clone();
        let mut editor = document.editor();
        let refusal = numbering
            .number(&mut editor, &style())
            .expect_err("refused");
        assert!(!editor.is_dirty(), "{refusal}");
        assert_eq!(*numbering, had, "{refusal}");
        refusal
    };
    let mut numbering = BatesNumbering::new(counter(1), DATE);
    numbering.texts.footer = band("", "Page {page}", "{{bates}}");
    let refusal = refused(&mut numbering);
    assert!(matches!(refusal, PaginationError::NoNumber), "{refusal}");
    numbering.texts.footer = band("", "{bates:x}", "");
    match refused(&mut numbering) {
        PaginationError::Token { error, .. } => {
            assert_eq!(error.problem, TokenProblem::Format("x".to_owned()));
        }
        other => panic!("{other}"),
    }
}

/// The numbers are a header or a footer among a document's artifacts, and what
/// PDF 2.0 calls Bates numbers in a document of that version.
#[test]
fn the_numbers_are_artifacts_of_their_kind() {
    for (version, kind) in [((1, 7), "Footer"), ((2, 0), "Bates")] {
        let mut builder = DocumentBuilder::with_version(version.0, version.1);
        builder.add_page(SIZE.0, SIZE.1, |_| {});
        let document = authored("a page of a version", builder.finish());
        let mut numbering = BatesNumbering::new(counter(1), DATE);
        numbering.texts.header = band("Confidential", "", "");
        let mut editor = document.editor();
        numbering.number(&mut editor, &style()).expect("numbered");
        let made = saved(
            "a page of a version numbered",
            &document,
            &editor,
            WriteMode::Rewrite,
        );
        let content = content(&made, 0).replace(" /", "/");
        for (kind, edge) in [("Header", "Top"), (kind, "Bottom")] {
            let list = format!("/Type/Pagination/Subtype/{kind}/Attached [/{edge}]");
            assert_eq!(content.matches(&list).count(), 1, "{version:?}: {content}");
        }
    }
}

/// **Taken off, the numbers leave every page as it was**: the same picture to
/// the byte, the same content, and in a file written anew the objects it had.
#[test]
fn removal_restores_the_render() {
    for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
        let mut numbering = BatesNumbering::new(counter(1), DATE);
        numbering.texts.margins = [20.0; 4];
        for (name, original) in originals() {
            let count = original.page_count();
            let before = numbering.counter.clone();
            let mut editor = original.editor();
            numbering.number(&mut editor, &style()).expect("numbered");
            let numbered = saved(&format!("{name} numbered"), &original, &editor, mode);
            for index in 0..count {
                let what = format!("{name}, page {index}");
                assert_ne!(
                    drawn(&numbered, index).data,
                    drawn(&original, index).data,
                    "{what}"
                );
            }

            let mut editor = numbered.editor();
            let [recorded] = <[_; 1]>::try_from(BatesNumbering::recorded(&editor)).expect("one");
            assert_eq!(recorded.settings.tokens.bates, Some(before), "{name}");
            assert_eq!(recorded.pages, (0..count).collect::<Vec<u32>>(), "{name}");
            recorded.remove(&mut editor);
            let restored = saved(&format!("{name} restored"), &numbered, &editor, mode);
            assert!(BatesNumbering::recorded(&restored.editor()).is_empty());
            for index in 0..count {
                let what = format!("{name}, page {index}");
                assert_eq!(
                    drawn(&restored, index).data,
                    drawn(&original, index).data,
                    "{what}"
                );
                assert_eq!(
                    content(&restored, index),
                    content(&original, index),
                    "{what}"
                );
            }
            if mode == WriteMode::Rewrite {
                assert_eq!(objects(&restored), objects(&original), "{name}");
            }
        }
    }
}

/// A document's headers and its Bates numbers are found, changed and taken off
/// each without the other.
#[test]
fn numbers_and_headers_are_told_apart() {
    let document = report("a document headed and numbered", 2, false);
    let mut editor = document.editor();
    let mut headers = HeaderFooter::new(Tokens::new(DATE));
    headers.header = band("Report", "", "");
    headers.add(&mut editor, &style()).expect("headed");
    let mut numbering = BatesNumbering::new(counter(1), DATE);
    numbering.number(&mut editor, &style()).expect("numbered");
    let both = saved(
        "a document with both",
        &document,
        &editor,
        WriteMode::Rewrite,
    );
    let said = |document: &Document| [0, 1].map(|index| lines(document, index));
    let page = |index: u32, number: &str| {
        [
            "Report".to_owned(),
            format!("Body {index}"),
            number.to_owned(),
        ]
        .to_vec()
    };
    assert_eq!(
        said(&both),
        [page(0, "ACME-00001/C"), page(1, "ACME-00002/C")]
    );

    let mut editor = both.editor();
    assert_eq!(HeaderFooter::recorded(&editor).len(), 1);
    let recorded = BatesNumbering::recorded(&editor)
        .pop()
        .expect("the numbers");
    // Changed, they are still the numbers.
    let mut settings = recorded.settings.clone();
    settings.tokens.bates = Some(counter(50));
    recorded
        .replace(&mut editor, &settings, &style())
        .expect("changed");
    let changed = saved(
        "a document numbered anew",
        &both,
        &editor,
        WriteMode::Rewrite,
    );
    assert_eq!(
        said(&changed),
        [page(0, "ACME-00050/C"), page(1, "ACME-00051/C")]
    );

    let mut editor = changed.editor();
    assert_eq!(HeaderFooter::recorded(&editor).len(), 1);
    for recorded in BatesNumbering::recorded(&editor) {
        recorded.remove(&mut editor);
    }
    let left = saved(
        "a document headed alone",
        &changed,
        &editor,
        WriteMode::Rewrite,
    );
    let left = said(&left);
    assert_eq!(
        left,
        [0, 1].map(|index| vec!["Report".to_owned(), format!("Body {index}")])
    );
}
