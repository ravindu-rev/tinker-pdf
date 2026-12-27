//! The text-conservation harness, and the harness's own tests (gap 31,
//! milestone 4).
//!
//! `epub_support/conservation.rs` is the device; this is where it is proved and
//! where it is run. The plan schedules it **here**, against thirteen grey
//! pages, rather than with the first real layout:
//!
//! > *"Built at milestone 8 it would be a test written to pass; built at
//! > milestone 4 against thirteen grey pages it is a test written before there
//! > is anything to make it pass, and every milestone after inherits it as a
//! > constraint rather than acquiring it as a formality."*
//!
//! # An assertion that cannot fail is not an assertion
//!
//! Milestone 4's pages carry no text at all, so a corpus sweep asserting
//! *"conservation holds"* would be `0 == 0` on every book and would pass with
//! the whole harness deleted. Three legs answer that, and none of them is that
//! sweep:
//!
//! 1. **The comparator, against synthetic streams.** Each of the five failure
//!    classes gap 31 names is built by hand and asserted to be *detected*, by
//!    its own name and with its own size. These fail today if the comparator is
//!    wrong.
//! 2. **The paginated side, against a document that really has text.** A
//!    three-page PDF from this repository's own writer, whose words are known,
//!    run through the same [`conservation::paginated_text`] a book will use.
//!    That proves page order, run order and extraction end to end **now**,
//!    which is the half milestone 8 would otherwise be the first to exercise.
//! 3. **The source side, against markup with something to get wrong** — a
//!    `<head>`, a `<style>`, a `<script>`, entities, a CDATA section, and two
//!    elements whose text must not run together.
//!
//! The corpus sweep is the fourth leg and it asserts the two halves that are
//! true at *every* milestone — **nothing extra, and the recorded figure** —
//! with the figure written down in `tests/epub/CONSERVATION.tsv` so a milestone
//! that raises it has to say so in the same commit.

#![cfg(feature = "epub")]

mod epub_support;
mod written_support;

use epub_support::conservation::{
    self, compare, conservation, spine_text, visible_text, Divergence, SpineSource, SpineText,
};
use epub_support::reading::{check, rep, word, Case, Expect, AR, HE, HEN, HEP};
use tinker_pdf::{Document, DocumentBuilder, OpenOptions};
use written_support::{authored, synthesised};

// ---- leg 1: the comparator ---------------------------------------------------

fn source(text: &str) -> SpineText {
    SpineText {
        items: vec![SpineSource {
            path: "EPUB/ch1.xhtml".to_owned(),
            text: text.to_owned(),
        }],
    }
}

/// A book whose pages carry exactly its own characters conserves all of them.
///
/// Whitespace is where the pages are allowed to differ, and this is the
/// assertion that says so: the source is indented the way milestone 1's real
/// books are and the pages are set as lines, and the verdict is perfect.
#[test]
fn a_book_whose_pages_carry_its_own_characters_conserves_every_one() {
    let book = source("  Once upon a time,\n     there were three bears.\n");
    let verdict = compare(
        &book,
        &[
            "Once upon a time, there\n".to_owned(),
            "were three bears.\n".to_owned(),
        ],
    );
    assert!(verdict.holds(), "{verdict:?}");
    assert_eq!(verdict.conserved, verdict.source);
    assert_eq!(verdict.figure(), (verdict.source, verdict.source));
    assert!(verdict.divergences.is_empty());
}

/// **Missing text**: a float that pushed content off the page, or a
/// `display: none` honoured where it should not have been.
#[test]
fn text_a_page_lost_is_reported_as_missing_with_its_size() {
    let book = source("The first sentence. THE MIDDLE ONE IS GONE. The last sentence.");
    let verdict = compare(
        &book,
        &["The first sentence. The last sentence.".to_owned()],
    );
    assert!(!verdict.holds());
    assert_eq!(verdict.extra, 0, "nothing was gained");
    assert_eq!(verdict.missing, "THEMIDDLEONEISGONE.".chars().count());
    // The reported run names the lost material. Its *first* character is where
    // the two streams stopped agreeing rather than where the sentence began —
    // `THE` and `The` share a `T`, so a greedy walk consumes it — and the
    // harness reports what it measured rather than what a reader would have
    // guessed.
    assert!(
        matches!(
            verdict.divergences.first(),
            Some(Divergence::Missing { text, .. }) if text.contains("MIDDLEONEISGONE")
        ),
        "{:?}",
        verdict.divergences
    );
}

/// **Extra text**: a `display: none` *not* honoured, or a page carrying
/// something the book does not have there.
#[test]
fn text_a_page_gained_is_reported_as_extra_with_its_size() {
    let book = source("The first sentence. The last sentence.");
    let verdict = compare(
        &book,
        &["The first sentence. SOMETHING NOBODY WROTE. The last sentence.".to_owned()],
    );
    assert!(!verdict.holds());
    assert_eq!(verdict.missing, 0, "nothing was lost");
    assert_eq!(verdict.extra, "SOMETHINGNOBODYWROTE.".chars().count());
    assert!(matches!(
        verdict.divergences.first(),
        Some(Divergence::Extra { .. })
    ));
}

/// **Duplicated text**: a paragraph that appears at the bottom of one page and
/// again at the top of the next.
///
/// The failure with no pixel: it renders as a printing error and every page
/// count agrees. It is *extra* text, and the repeat resynchronises afterwards,
/// which is why the size is the paragraph's rather than the rest of the book's.
#[test]
fn a_paragraph_repeated_across_a_page_break_is_extra_text() {
    let paragraph = "The paragraph that straddles the boundary of two pages.";
    let book = source(&format!("Before it. {paragraph} After it."));
    let verdict = compare(
        &book,
        &[
            format!("Before it. {paragraph}"),
            format!("{paragraph} After it."),
        ],
    );
    assert!(!verdict.holds());
    assert_eq!(verdict.missing, 0);
    assert_eq!(
        verdict.extra,
        paragraph.chars().filter(|c| !c.is_whitespace()).count()
    );
}

/// **A whole chapter missing**: a spine item whose XHTML failed to parse and
/// was skipped.
///
/// Gap 29's page-renumbering hazard at book scale, and the one the plan calls
/// out as the reason this harness is scheduled before any CSS. The book reads
/// continuously across the hole and every page renders.
#[test]
fn a_spine_item_dropped_is_a_whole_chapter_missing() {
    let book = SpineText {
        items: vec![
            SpineSource {
                path: "a.xhtml".to_owned(),
                text: "Chapter one runs to its own end here.".to_owned(),
            },
            SpineSource {
                path: "b.xhtml".to_owned(),
                text: "Chapter two is the one that vanished entirely.".to_owned(),
            },
            SpineSource {
                path: "c.xhtml".to_owned(),
                text: "Chapter three carries on as though nothing happened.".to_owned(),
            },
        ],
    };
    let verdict = compare(
        &book,
        &[
            "Chapter one runs to its own end here.".to_owned(),
            "Chapter three carries on as though nothing happened.".to_owned(),
        ],
    );
    assert!(!verdict.holds());
    assert_eq!(verdict.extra, 0);
    assert_eq!(
        verdict.missing,
        "Chapter two is the one that vanished entirely."
            .chars()
            .filter(|c| !c.is_whitespace())
            .count()
    );
}

/// **Reordered text**: two chapters that swapped places.
///
/// Neither missing nor extra on its own, and every character present — which is
/// why the invariant is *in order* rather than *as a multiset*. A harness that
/// counted characters would call this book perfect.
#[test]
fn two_chapters_that_swapped_places_are_not_conserved() {
    let one = "Chapter one runs to its own end here.";
    let two = "Chapter two follows it and is entirely different.";
    let book = SpineText {
        items: vec![
            SpineSource {
                path: "a.xhtml".to_owned(),
                text: one.to_owned(),
            },
            SpineSource {
                path: "b.xhtml".to_owned(),
                text: two.to_owned(),
            },
        ],
    };
    let verdict = compare(&book, &[two.to_owned(), one.to_owned()]);
    assert!(!verdict.holds(), "a swapped book is not a conserved book");
    assert!(verdict.missing > 0 && verdict.extra > 0, "{verdict:?}");
}

/// A book whose pages are empty loses everything, and the harness says so.
///
/// **This is milestone 4's own state**, written down as an assertion rather
/// than left as an absence: the placeholder pages carry no characters, so every
/// character of every book is missing and none is extra.
#[test]
fn a_book_of_placeholders_conserves_nothing_and_gains_nothing() {
    let book = source("Every character of this is lost.");
    let verdict = compare(&book, &[String::new(), String::new()]);
    assert_eq!(verdict.conserved, 0);
    assert_eq!(verdict.extra, 0);
    assert_eq!(verdict.missing, verdict.source);
    assert_eq!(verdict.figure(), (0, verdict.source));
}

// ---- leg 2: the paginated side, against a document that has text -------------

/// The half of the harness milestone 4's own books cannot exercise.
///
/// A book at this milestone has no text, so [`conservation::paginated_text`] is
/// never asked to do anything by the sweep below. A PDF from this repository's
/// own writer is, and it proves the whole of the actual side: that pages are
/// walked **in page order**, that a page's runs come back in the order they
/// were drawn, and that extraction reaches the text at all. A build that walked
/// the pages backwards would pass every assertion in this file without it.
#[test]
fn the_paginated_side_reads_a_real_documents_pages_in_order() {
    let words = ["FIRSTPAGE", "SECONDPAGE", "THIRDPAGE"];
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for word in words {
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F1", 12.0, 20.0, 40.0, word);
        });
    }
    let doc = authored(
        "the paginated side reads a real documents pages in order",
        builder.finish(),
    );
    assert_eq!(doc.page_count(), 3);

    let pages = conservation::paginated_text(&doc);
    assert_eq!(pages.len(), 3);
    for (page, word) in pages.iter().zip(words) {
        assert!(page.contains(word), "{page:?} does not carry {word}");
    }

    // And through the comparator, which is the assertion that the two sides
    // meet: a source stream of the same three words is conserved exactly.
    let book = SpineText {
        items: words
            .iter()
            .map(|word| SpineSource {
                path: format!("{word}.xhtml"),
                text: (*word).to_owned(),
            })
            .collect(),
    };
    let verdict = compare(&book, &pages);
    assert!(verdict.holds(), "{verdict:?}");
    assert_eq!(verdict.conserved, "FIRSTPAGESECONDPAGETHIRDPAGE".len());

    // The order half, made to fail: the same pages, read backwards, are not the
    // same book.
    let mut backwards = pages.clone();
    backwards.reverse();
    assert!(!compare(&book, &backwards).holds());
}

// ---- leg 3: the source side --------------------------------------------------

/// Markup removal, over the shapes a content document actually has.
#[test]
fn the_source_side_reads_the_text_and_not_the_markup() {
    let markup = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.1//EN' 'http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd'>"#,
        r#"<html xmlns="http://www.w3.org/1999/xhtml">"#,
        r#"<head><title>Chrome, not text</title>"#,
        r#"<style type="text/css">p { color: red }</style></head>"#,
        r#"<body><!-- a comment --><p>First.</p><p>Second &amp; last &#8212; really.</p>"#,
        r#"<script>var gone = 1;</script>"#,
        // A second stylesheet, in the **body** rather than the head. The one
        // above is inside `<head>`, so the head rule already excludes it and
        // the style rule is never the reason — which the injection matrix
        // proved by deleting `style` from the skip list and watching every
        // test pass. HTML allows `<style>` in flow content and real books use
        // it, so this is not a hostile fixture; it is the ordinary case that
        // separates two rules a comment claimed were separate.
        r#"<style>blockquote { margin: 0 }</style>"#,
        r#"<p><![CDATA[Inside a section.]]></p></body></html>"#
    );
    let text = visible_text(markup);
    let squeezed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(
        squeezed,
        "First. Second & last \u{2014} really. Inside a section."
    );

    // Each exclusion on its own, because a build that dropped one of the three
    // would still pass a test that only looked at the joined string.
    assert!(!text.contains("Chrome"), "the head's title is not the book");
    assert!(
        !text.contains("color"),
        "a stylesheet in the head is not the book"
    );
    assert!(
        !text.contains("blockquote") && !text.contains("margin"),
        "and neither is one in the body, which is the only place the `style` \
         rule is what excludes it"
    );
    assert!(!text.contains("gone"), "a script is not the book");
    assert!(!text.contains("comment"), "a comment is not the book");
    assert!(
        !text.contains("xhtml11.dtd"),
        "a doctype's literals are not the book"
    );
}

/// **A tag boundary is a place two words may not run together.**
///
/// `<p>a</p><p>b</p>` is two words; a stripper that deleted the tags and
/// nothing else produces `ab`, which conserves every character and is a
/// different book. The conserved stream drops whitespace, so this is the one
/// place the source side has to *add* some.
#[test]
fn two_elements_text_does_not_run_together() {
    let text = visible_text("<p>one</p><p>two</p>");
    assert!(
        text.split_whitespace().collect::<Vec<_>>() == ["one", "two"],
        "{text:?}"
    );
}

/// The spine, the manifest and the container, read out of a real book by the
/// harness's own scanners rather than by the engine.
///
/// **The order is one of the claims being checked**, which is why this does not
/// call `epub::package::parse`. The two agree here — the pages the engine
/// reports and the paths the harness resolved are the same list, in the same
/// order — and that agreement is evidence precisely because the two arrived at
/// it separately.
#[test]
fn the_source_side_finds_the_same_spine_the_engine_did() {
    for name in [
        "calibre-book-cover.epub",
        "calibre-book-nocover.epub",
        "pandoc-book-cover.epub",
        "pandoc-book-epub2.epub",
        "pandoc-book-nocover.epub",
        "pandoc-plates.epub",
    ] {
        let bytes = corpus_book(name);
        let doc = synthesised(
            "the source side finds the same spine the engine did",
            Document::open(bytes.clone()).expect(name),
        );
        let harness = spine_text(&bytes);
        // **Distinct consecutive** names, because since milestone 8 a chapter
        // takes as many pages as its text needs and `pages()` has one entry
        // per page. Collapsing runs of the same name is what turns a page list
        // back into a spine — and it is not a weakening: a chapter that
        // appeared twice in the spine at *different* positions still shows as
        // two entries, and a chapter dropped altogether still shows as none.
        let mut engine: Vec<&str> = Vec::new();
        for origin in doc.archive().expect("a report").pages() {
            if engine.last() != Some(&origin.name.as_str()) {
                engine.push(origin.name.as_str());
            }
        }
        let ours: Vec<&str> = harness.items.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(ours, engine, "{name}");
        assert!(
            doc.page_count() as usize >= ours.len(),
            "{name}: a spine item contributes at least one page"
        );
        assert!(
            harness.items.iter().any(|i| !i.text.trim().is_empty()),
            "{name}: the harness read no text out of any chapter"
        );
    }
}

/// The source side drops a `hidden` subtree and keeps everything that only
/// looks like one.
///
/// **Both directions, because a scanner that dropped everything would pass
/// half of this.** `aria-hidden` is on three `<figcaption>`s in the committed
/// corpus and hides nothing; `data-hidden` and a `class="hidden"` are the two
/// spellings a hand-written book uses for something the UA sheet does not act
/// on either. A scan for the substring `hidden` would eat all four.
#[test]
fn the_source_side_drops_hidden_and_keeps_everything_else() {
    let markup = "<body>\
        <nav hidden=\"hidden\"><p>landmarks</p></nav>\
        <p aria-hidden=\"true\">aria</p>\
        <p data-hidden=\"true\">data</p>\
        <p class=\"hidden\">class</p>\
        <div hidden><span>bare</span></div>\
        <div hidden=\"\"><span>empty</span></div>\
        <div hidden = \"hidden\"><span>spaced</span></div>\
        <p>kept</p></body>";
    let text = visible_text(markup);
    for gone in ["landmarks", "bare", "empty", "spaced"] {
        assert!(!text.contains(gone), "{gone} should be hidden: {text:?}");
    }
    for kept in ["aria", "data", "class", "kept"] {
        assert!(text.contains(kept), "{kept} should be kept: {text:?}");
    }
}

/// **The word `hidden` inside an attribute value hides nothing** (gap 31,
/// milestone 13).
///
/// The fifth harness bug, as a fixture. `has_hidden_attribute` searched the
/// start tag as a string, so any value with ` hidden ` in it dropped the
/// element's whole subtree — and the tag that does it is real:
/// `sample-epub30-spec.epub` titles a section *"2.2.4.3 The hidden attribute"*,
/// and the harness reported the 1 757 characters underneath it as text the
/// engine had **invented**.
///
/// Both directions are asserted, because a parser that fixed this by requiring
/// `hidden` to be first, or last, or unquoted would pass a one-sided test.
#[test]
fn a_hidden_word_in_an_attribute_value_is_not_the_hidden_attribute() {
    let text = visible_text(
        "<body>\
         <section title=\"2.2.4.3 The hidden attribute\"><p>spec</p></section>\
         <p title=\"hidden\">exact</p>\
         <p alt=\"a hidden thing\">middle</p>\
         <p data-x=\"x hidden\">last</p>\
         <section title=\"The hidden attribute\" hidden><p>both</p></section>\
         </body>",
    );
    for kept in ["spec", "exact", "middle", "last"] {
        assert!(text.contains(kept), "{kept} should be kept: {text:?}");
    }
    // And a tag that carries **both** a value with the word in it and the real
    // attribute is still hidden: the fix must not overshoot into never seeing
    // one.
    assert!(!text.contains("both"), "{text:?}");
}

/// A hidden element holding a **nested element of its own name** ends at the
/// right `</div>`.
///
/// The depth counter, on its own. No book in either corpus nests one, so a
/// fixture built from the corpus could not tell a counter from a flag — and a
/// flag would let every character after the inner `</div>` back into the
/// stream while the outer element is still open.
#[test]
fn a_hidden_subtree_ends_at_its_own_closing_tag() {
    let text = visible_text("<body><div hidden><div>inner</div>outer</div><p>after</p></body>");
    assert!(!text.contains("inner"), "{text:?}");
    assert!(!text.contains("outer"), "{text:?}");
    assert!(text.contains("after"), "{text:?}");
}

/// The source side decodes UTF-8 and does not transliterate it.
///
/// **This is the assertion milestone 4 owed and did not write**, and milestone
/// 8 is where its absence cost something: `visible_text` pushed one `char` per
/// **byte**, so an em dash became three characters and a kanji three more. No
/// test could see it while every page was empty — the corpus sweep compared a
/// mangled source against no pages at all and reported `0` conserved either
/// way — and the first book that laid out reported 2 454 characters of
/// spurious divergence.
#[test]
fn the_source_side_decodes_and_does_not_transliterate() {
    let text =
        visible_text("<p>an em\u{2014}dash, an ellipsis\u{2026} and \u{65e5}\u{672c}\u{8a9e}</p>");
    assert!(text.contains('\u{2014}'), "{text:?}");
    assert!(text.contains('\u{2026}'), "{text:?}");
    assert!(text.contains("\u{65e5}\u{672c}\u{8a9e}"), "{text:?}");
    assert!(
        !text.contains('\u{00e2}'),
        "UTF-8 read as Latin-1 leaves an a-circumflex behind: {text:?}"
    );
    // And the count is the count of characters, not of bytes: nine characters
    // of text plus the two spaces the tag boundaries add.
    assert_eq!(
        text.chars().filter(|c| !c.is_whitespace()).count(),
        "anem\u{2014}dash,anellipsis\u{2026}and\u{65e5}\u{672c}\u{8a9e}"
            .chars()
            .count()
    );
}

// ---- leg 4: the corpus, and the figure this milestone records ----------------

/// **Every committed book, against the figure written down beside it.**
///
/// Two halves, and only one of them is a number that moves:
///
/// - **nothing extra**, ever. No page of any book may carry a character the
///   book does not have there, and that is true at this milestone and at every
///   one after it.
/// - **the conserved figure**, recorded in `tests/epub/CONSERVATION.tsv`. At
///   milestone 4 it was `0` for every book, because every page was a
///   placeholder; at milestone 8 it is **every character of every book**. A
///   milestone that changes it has to update that file in the same commit,
///   which is what makes this a ratchet rather than a test written to pass —
///   and now that the figure is total, any regression at all moves it.
///
/// **Tier 4 broke "every character of every book", and the exception is worth
/// more than the rule was.** `kcc-fixed-layout.epub` conserves **0 of 6**: KCC
/// puts a `<div style="display:none;">.</div>` in every one of its six content
/// documents, and a full stop that is `display: none` is a source character
/// this build is *right* not to paint. So the invariant as milestone 8 stated
/// it — every character of every content document reaches a page — was never
/// quite the invariant; it was that plus an assumption that no producer writes
/// text it does not mean to show. The first real fixed-layout book in this
/// corpus writes six of them. The two assertions this test actually makes are
/// untouched: nothing extra is on a page, and every character is conserved or
/// missing and nothing else.
#[test]
fn every_committed_book_conserves_the_figure_the_record_states() {
    let recorded = record();
    let mut measured: Vec<String> = Vec::new();
    for name in COMMITTED {
        let bytes = corpus_book(name);
        let doc = synthesised(
            "every committed book conserves the figure the record states",
            Document::open(bytes.clone()).expect(name),
        );
        let verdict = conservation(&bytes, &doc);
        let text = spine_text(&bytes);

        measured.push(format!(
            "{name}\t{}\t{}\t{}\t{}",
            text.items.len(),
            verdict.source,
            verdict.conserved,
            doc.page_count()
        ));

        // True at this milestone and at every one after it: no page carries a
        // character the book does not have there.
        assert_eq!(
            verdict.extra, 0,
            "{name} has {} characters on a page that the book does not have there: {:?}",
            verdict.extra, verdict.divergences
        );
        assert_eq!(
            verdict.missing,
            verdict.source - verdict.conserved,
            "{name}: every character is conserved or missing and nothing else"
        );
        println!(
            "  {name:26} {}/{} characters over {} pages",
            verdict.conserved,
            verdict.source,
            doc.page_count()
        );
    }

    // The record is the file rather than a list in this test, so a milestone
    // that lays text out has to re-measure rather than argue.
    assert_eq!(
        measured, recorded,
        "tests/epub/CONSERVATION.tsv is out of date"
    );
    assert_eq!(recorded.len(), 9, "the committed corpus is nine books");
}

/// The committed corpus, which is the list of books rather than the record of
/// what they measured.
const COMMITTED: &[&str] = &[
    "calibre-book-cover.epub",
    "calibre-book-nocover.epub",
    "calibre-embedded-font.epub",
    "kcc-fixed-layout.epub",
    "pandoc-book-cover.epub",
    "pandoc-book-epub2.epub",
    "pandoc-book-nocover.epub",
    "pandoc-embedded-font.epub",
    "pandoc-plates.epub",
];

/// And the figure does not depend on the page box, which is the claim a
/// reflowable format has to make about its own text.
///
/// A book laid out at 300 × 500 is a different book by page count — or will be,
/// once milestone 7 fragments — and it is the **same** book by text. A build
/// that lost a character at one box and not at another would be a build whose
/// pagination decides its content.
#[test]
fn conservation_does_not_depend_on_the_page_box() {
    let bytes = corpus_book("pandoc-book-cover.epub");
    let wide = synthesised(
        "conservation does not depend on the page box",
        Document::open_with(bytes.clone(), &OpenOptions::at_page(300.0, 500.0)).expect("a book"),
    );
    let tall = synthesised(
        "conservation does not depend on the page box",
        Document::open_with(bytes.clone(), &OpenOptions::at_page(900.0, 1_200.0)).expect("a book"),
    );
    let at_wide = conservation(&bytes, &wide);
    let at_tall = conservation(&bytes, &tall);
    assert_eq!(at_wide.source, at_tall.source);
    assert_eq!(at_wide.figure(), at_tall.figure());
    assert_eq!(at_wide.extra, 0);
    assert_eq!(at_tall.extra, 0);
}

// ---- the price of elongation under `auto` (FT-07e.8a) -----------------------

/// The table [`elongation_price`] writes, committed beside this file: ruling
/// 16 puts a measured figure in data, and `docs/design/shaping.md` (*The
/// price of the default*) names this file and the run each build's rows come
/// from.
const PRICE: &str = include_str!("elongation_price.tsv");

/// The price table's header: the build a row was measured in, the book, and
/// the book's pages, the bytes it is written to and their FNV-1a digest.
const PRICE_HEADER: &str = "build\tbook\tpages\tbytes\tdigest";

/// The builds the census runs in, in the table's order: the default and
/// `bundled-fonts`, each with `auto-elongation` off and on.
const PRICE_BUILDS: [&str; 4] = [
    "default",
    "default, auto-elongation",
    "bundled-fonts",
    "bundled-fonts, auto-elongation",
];

/// The build this binary was compiled as: one of [`PRICE_BUILDS`], read from
/// its features.
fn price_build() -> &'static str {
    match (
        cfg!(feature = "bundled-fonts"),
        cfg!(feature = "auto-elongation"),
    ) {
        (false, false) => PRICE_BUILDS[0],
        (false, true) => PRICE_BUILDS[1],
        (true, false) => PRICE_BUILDS[2],
        (true, true) => PRICE_BUILDS[3],
    }
}

/// The justified books the census prices, in its order: the Arabic book
/// under `auto` and under `inter-character`
/// (`epub_support::book::justified_arabic_book`), and a Latin paragraph
/// justified in the standard 14.
const JUSTIFIED_BOOKS: [&str; 3] = [
    "Arabic justified under auto",
    "Arabic justified under inter-character",
    "Latin justified in the standard 14",
];

/// The justified book [`JUSTIFIED_BOOKS`] names `name`.
fn justified_book(name: &str) -> Vec<u8> {
    use epub_support::book::{justified_arabic_book, styled_book};
    match name {
        "Arabic justified under auto" => justified_arabic_book("auto"),
        "Arabic justified under inter-character" => justified_arabic_book("inter-character"),
        _ => styled_book(
            "en",
            "p { text-align: justify }",
            &format!("<p>{}</p>", ["justified"; 60].join(" ")),
        ),
    }
}

/// Every book the census writes a row for, in its order: the justified ones,
/// then the committed ones.
fn price_books() -> Vec<&'static str> {
    JUSTIFIED_BOOKS.iter().chain(COMMITTED).copied().collect()
}

/// FNV-1a over `bytes`: a written book's digest, which two builds' rows
/// compare by.
fn digest(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// **Every justified book conserves its text, elongated or not**
/// (`docs/design/shaping.md`, *The price of the default*): the Arabic book
/// under `auto` and under `inter-character`, in a face with a tatweel and a
/// `JSTF` whose priority widens the space, and a Latin paragraph in the
/// standard 14. An extender kashida inserts stands for no text, so each book
/// reads every character it holds and nothing else, whether its lines are
/// elongated or spread over their spaces — the `auto` one elongated in a
/// build with `auto-elongation`.
#[test]
fn every_justified_book_conserves_its_text_elongated_or_not() {
    for name in JUSTIFIED_BOOKS {
        let bytes = justified_book(name);
        let doc = synthesised(name, Document::open(bytes.clone()).expect(name));
        let verdict = conservation(&bytes, &doc);
        assert!(verdict.source > 0, "{name} holds no text");
        assert_eq!(
            (verdict.conserved, verdict.extra),
            (verdict.source, 0),
            "{name} does not read as it is typed: {:?}",
            verdict.divergences
        );
    }
}

/// **FT-07e.8a's census**: what elongation under `auto` costs, for H-143,
/// each book's figures printed and this build's rows written to
/// `elongation_price.tsv`, where they are committed (ruling 16), the other
/// builds' rows kept. A row is the build, a book — each of
/// [`JUSTIFIED_BOOKS`], then each committed one — and its pages, the bytes it
/// is written to and their digest, so that which books a build with
/// `auto-elongation` moves stands on the table. Nothing is timed: the time to
/// paginate and render the Arabic book is the benchmark set's
/// (`layout/paginate and render the justified Arabic book, auto` and `…,
/// inter-character`). Run once in each of the four builds:
///
/// ```text
/// cargo test -p tinker-pdf --test epub_conservation -- --ignored elongation_price --exact
/// cargo test -p tinker-pdf --features auto-elongation --test epub_conservation -- --ignored elongation_price --exact
/// cargo test -p tinker-pdf --features bundled-fonts --test epub_conservation -- --ignored elongation_price --exact
/// cargo test -p tinker-pdf --features bundled-fonts,auto-elongation --test epub_conservation -- --ignored elongation_price --exact
/// ```
#[test]
#[ignore = "the census: writes this build's rows of elongation_price.tsv, which is committed"]
fn elongation_price() {
    let build = price_build();
    let mut rows: Vec<(usize, usize, String)> = Vec::new();
    let order = |book: &str| {
        price_books()
            .iter()
            .position(|listed| *listed == book)
            .unwrap_or(usize::MAX)
    };
    let at = |build: &str| {
        PRICE_BUILDS
            .iter()
            .position(|listed| *listed == build)
            .unwrap_or(usize::MAX)
    };
    for book in price_books() {
        let bytes = if JUSTIFIED_BOOKS.contains(&book) {
            justified_book(book)
        } else {
            corpus_book(book)
        };
        let doc = synthesised(book, Document::open(bytes).expect(book));
        let written = doc.cos().bytes();
        let row = format!(
            "{build}\t{book}\t{}\t{}\t{:016x}",
            doc.page_count(),
            written.len(),
            digest(written)
        );
        println!("elongation-price {}", row.replace('\t', ", "));
        rows.push((at(build), order(book), row));
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/elongation_price.tsv");
    // The other builds' rows, as their own runs wrote them.
    if let Ok(text) = std::fs::read_to_string(&path) {
        for line in text.lines().skip(1).filter(|line| !line.is_empty()) {
            let mut fields = line.split('\t');
            let (Some(other), Some(book)) = (fields.next(), fields.next()) else {
                continue;
            };
            if other != build && at(other) != usize::MAX {
                rows.push((at(other), order(book), line.to_owned()));
            }
        }
    }
    rows.sort_by_key(|(build, book, _)| (*build, *book));
    let mut table = format!("{PRICE_HEADER}\n");
    for (_, _, row) in &rows {
        table.push_str(row);
        table.push('\n');
    }
    std::fs::write(&path, table).expect("the table is written beside this file");
    println!(
        "elongation-price: RAN, {build}, {} books",
        price_books().len()
    );
}

/// The committed price table is the census's: its header, and a row for
/// every book of [`price_books`] in each of [`PRICE_BUILDS`], in the
/// census's order, each with its pages, its bytes and a digest of sixteen
/// hexadecimal digits.
#[test]
fn the_committed_price_table_is_the_censuss_shape() {
    let mut lines = PRICE.lines();
    assert_eq!(
        lines.next(),
        Some(PRICE_HEADER),
        "the table's header is the census's"
    );
    let rows: Vec<Vec<&str>> = lines.map(|line| line.split('\t').collect()).collect();
    let books = price_books();
    assert_eq!(
        rows.len(),
        PRICE_BUILDS.len() * books.len(),
        "a row for every book in every build"
    );
    let wanted = PRICE_BUILDS
        .iter()
        .flat_map(|build| books.iter().map(move |book| (*build, *book)));
    for (row, (build, book)) in rows.iter().zip(wanted) {
        assert_eq!(row.len(), 5, "{row:?}: five fields");
        assert_eq!((row[0], row[1]), (build, book), "the census's order");
        assert!(
            row[2].parse::<u32>().is_ok_and(|pages| pages > 0),
            "{row:?}: a count of pages"
        );
        assert!(
            row[3].parse::<u64>().is_ok_and(|bytes| bytes > 0),
            "{row:?}: a count of bytes"
        );
        assert!(
            row[4].len() == 16 && u64::from_str_radix(row[4], 16).is_ok(),
            "{row:?}: a digest of sixteen hexadecimal digits"
        );
    }
}

fn corpus_book(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("epub")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

fn record_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("epub")
        .join("CONSERVATION.tsv")
}

/// The recorded rows of `tests/epub/CONSERVATION.tsv`, header dropped: book,
/// spine items, conservable characters, conserved characters, pages.
fn record() -> Vec<String> {
    let text = std::fs::read_to_string(record_path()).expect("tests/epub/CONSERVATION.tsv");
    let mut lines = text.lines();
    assert_eq!(
        lines.next(),
        Some("book\tspine_items\tsource_characters\tconserved_characters\tpages"),
        "the record's header changed"
    );
    lines
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            assert_eq!(
                line.split('\t').count(),
                5,
                "a row of CONSERVATION.tsv has five cells"
            );
            line.to_owned()
        })
        .collect()
}

/// **A letter in another case is the same letter.** `text-transform` and
/// synthesised small capitals draw the book's `The Swans` as `THE SWANS`,
/// and that is conservation, not a loss and a gain: the fetched
/// `sample-childrens-media-query.epub` read exactly that way once
/// text-transform landed. Only case is forgiven — `ß` drawn `SS` is two
/// characters for one and still diverges.
#[test]
fn a_letter_set_in_another_case_is_conserved_and_nothing_else_is() {
    let verdict = compare(
        &source("The Swans. Ho! pretty swans"),
        &["THE SWANS. Ho! pretty swans".to_owned()],
    );
    assert!(verdict.holds(), "{verdict:?}");
    assert_eq!(verdict.conserved, verdict.source);

    let verdict = compare(&source("Straße"), &["STRASSE".to_owned()]);
    assert!(
        !verdict.holds(),
        "a two-character mapping is not a case change: {verdict:?}"
    );

    let verdict = compare(&source("The Swans"), &["The Swins".to_owned()]);
    assert!(
        !verdict.holds(),
        "a different letter is not a case change: {verdict:?}"
    );
}

/// The same, end to end: a book whose heading is `text-transform: uppercase`
/// is drawn in capitals and conserves.
#[test]
fn a_book_with_an_uppercased_heading_conserves() {
    let bytes = epub_support::book::styled_book(
        "en",
        "h1 { text-transform: uppercase }",
        "<h1>The Swans</h1><p>Ho! pretty swans, do you know?</p>",
    );
    let doc = synthesised(
        "a book with an uppercased heading conserves",
        Document::open(bytes.clone()).expect("the book opens"),
    );
    let pages = conservation::paginated_text(&doc).concat();
    assert!(
        pages.contains("THE SWANS"),
        "the heading is drawn in capitals: {pages:?}"
    );
    let verdict = conservation(&bytes, &doc);
    assert!(verdict.holds(), "{verdict:?}");
}

/// A paragraph of `repeat` sentences, each a filler, a bracketed `inside`
/// and its full stop, and a tail — the shape
/// `sample-regime-anticancer-arabic.epub` holds at character 20 963.
fn bracketed_paragraph(inside: &str, repeat: usize) -> String {
    const FILLERS: [&str; 2] = [
        "إنّ الخلايا السرطانيّة تتكاثر بسرعة كبيرة، ويعتمد ذلك على عوامل عدّة",
        "تتألّف كلّ الموادّ الحيّة على كوكبنا الأرض من خلايا، باستثناء الفيروسات",
    ];
    const TAIL: &str = "وقد أصبحنا نعرف الآن أنّ بعض الموادّ تكبح الهستونات النازعة للأسيتيل، مخفّفة بذلك من نموّ الأورام";
    (0..repeat)
        .map(|i| format!("{} ({inside}). {TAIL}. ", FILLERS[i % 2]))
        .collect()
}

/// `text` with its Arabic marks taken out: a book's mark-free twin.
fn unpointed(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{064B}'..='\u{065F}' | '\u{0670}'))
        .collect()
}

/// **A bracketed run and the full stop after it read as written in
/// right-to-left text.**
///
/// `sample-regime-anticancer-arabic.epub`, a book of the fetched EPUB corpus,
/// holds the shape from character 20 963; read wrong, it reports
/// `Missing ").وقد…"`, `Extra ")وقد…"`. Three mechanisms, none of them where
/// a mark is drawn, hold each shape here, pointed and mark-free alike, in
/// both builds:
///
/// - **The writer draws the punctuation in its level's order.** In a
///   sans-serif book the brackets, the full stop and the spaces are
///   Helvetica's and the Arabic is the overflow font's, so ` (` and `). ` are
///   face segments of their own. On a line that holds a right-to-left
///   character such a standard-14 segment, with no right-to-left character in
///   it, is drawn in its level's order (`paint::coded_order`,
///   `TextRun::bidi_line_rtl`); drawn as typed at a right-to-left level, the
///   page itself shows `عدة( النازعة` and reads `.)وقد`, the verdict above.
/// - **The line is read whole, not in pieces.** Narrowed so that `(histone
///   deacetylase).` opens a line, the `(`, the Latin words and the Arabic
///   are three text objects; the `(` and the Latin hold no right-to-left
///   character, so a join that asks whether either of **two** pieces holds
///   one reads the `(` as a line of its own. The chain the pieces make is
///   joined whole where, read whole, the bracket tie-break turns it
///   (`text_order::rejoin_split_lines`). And justified at `margin: 0 35%`, an
///   Arabic line's word spaces are stretched past half an em, where
///   `TextDevice` cuts a line, and a line cut there reads its words in drawn
///   order, backwards; a word space stretched by `Tw` carries the pen within
///   right-to-left text (`tinker-pdf-content`'s `Stretch`).
/// - **The line is read the way that pairs its brackets.** That narrowed line
///   holds eighteen Latin letters and seventeen Arabic ones, so its majority
///   reads it left to right, `.)histone deacetylase(`: a text a left-to-right
///   paragraph draws as the line stands. The pair is drawn facing outward,
///   which only a pair at a right-to-left level is, and ruling 14's bracket
///   tie-break reads the line in the direction that pairs it.
#[test]
fn a_bracketed_run_and_its_full_stop_in_right_to_left_text_read_as_written() {
    let read = |style: &str, open: &str, text: &str| {
        let bytes = epub_support::book::styled_book("ar", style, &format!("{open}{text}</p>"));
        let doc = synthesised(
            "a bracketed run and its full stop in right to left text read as written",
            Document::open(bytes.clone()).expect("the book opens"),
        );
        (
            conservation(&bytes, &doc),
            conservation::conservation_in_logical_order(&bytes, &doc),
        )
    };
    let rtl = "<p dir=\"rtl\">";
    for (style, open, inside, repeat) in [
        // The narrowed line that opens with the bracketed Latin words.
        ("p { margin: 0 25% }", rtl, "histone deacetylase", 6),
        // CI's shape: the punctuation in a face of its own.
        (
            "body { font-family: sans-serif } p { text-align: justify; margin: 0 15% }",
            rtl,
            "النازعة للأسيتيل",
            1,
        ),
        (
            "body { font-family: sans-serif } p { text-align: justify; margin: 0 15% }",
            rtl,
            "histone deacetylase",
            3,
        ),
        (
            "body { font-family: sans-serif } p { text-align: justify; margin: 0 15% }",
            "<p>",
            "انظر الفصل الثالث",
            6,
        ),
        // Justified narrow enough that word spaces stretch past half an em.
        ("p { text-align: justify; margin: 0 35% }", rtl, "HDAC", 3),
        ("p { text-align: justify; margin: 0 35% }", rtl, "2010", 6),
        (
            "p { text-align: justify; margin: 0 35% }",
            rtl,
            "النازعة للأسيتيل",
            6,
        ),
        // And the plain shapes, which must stay as they were.
        ("", rtl, "HDAC", 1),
        ("p { text-align: justify }", rtl, "2010", 3),
        ("", "<p>", "2010", 1),
        ("", "<p>", "النازعة للأسيتيل", 1),
    ] {
        let text = bracketed_paragraph(inside, repeat);
        for text in [text.clone(), unpointed(&text)] {
            let (content, logical) = read(style, open, &text);
            assert!(
                content.holds() && logical.holds(),
                "{open} {style:?}, ({inside}) x{repeat}: content {content:?}, logical {logical:?}"
            );
        }
    }
}

/// **A dir-less paragraph's line with Arabic at both ends and a Latin run in
/// brackets between reads as written where its page declares its direction,
/// and as the other text UAX #9 draws alike where it does not** — a limit of
/// ruling 14 for a page that declares nothing (`content-and-text.md`'s
/// "Telling apart two texts UAX #9 draws alike"), pinned so that a change to
/// it is noticed.
///
/// With no `dir`, `… عوامل عدّة (HDAC). وقد …` is a left-to-right paragraph:
/// the pair is at its level, drawn facing inward, `(HDAC)`, with the Arabic
/// either side reversed. A right-to-left paragraph whose `/ToUnicode` names
/// the mirrored glyph draws `وقد … (HDAC) … عوامل عدّة` as exactly that line,
/// and nothing on the line says which drew it: both readings draw the line
/// (UAX #9 forwards, asserted here), and the bracket tie-break counts only a
/// pair facing outward. The EPUB writer's page says it: the paragraph's
/// element declares `/WritingMode /LrTb`, and the book conserves. Taken off
/// its structure tree, the page declares nothing; both ends of the line are
/// Arabic, so it reads as the right-to-left paragraph: `(HDAC).` comes back
/// `.)HDAC(`.
#[test]
fn a_dirless_line_with_arabic_at_both_ends_and_latin_in_brackets_reads_as_its_drawn_alike_twin() {
    use tinker_pdf::{Dict, Object, WriteOptions};
    use tinker_pdf_shape::bidi::{logical_order, order_units, BaseDirection};
    let text = unpointed(&bracketed_paragraph("HDAC", 1));
    let bytes = epub_support::book::styled_book("ar", "", &format!("<p>{text}</p>"));
    let book = synthesised("a dirless line with arabic at both ends and latin in brackets reads as its drawn alike twin", Document::open(bytes.clone()).expect("the book opens"));
    assert!(
        conservation::conservation_in_logical_order(&bytes, &book).holds(),
        "the book reads as written in the direction its paragraph declares"
    );
    // The same page with no structure tree, so nothing declares the line's
    // direction.
    let mut editor = book.editor();
    let root = book
        .cos()
        .trailer()
        .get_ref(tinker_pdf_cos::Name::ROOT)
        .expect("a catalog");
    let catalog = editor
        .get(root)
        .and_then(|catalog| catalog.as_dict().cloned())
        .expect("a catalog dictionary");
    let tree = editor.intern(b"StructTreeRoot");
    let mut kept = Dict::new();
    for (key, value) in catalog.iter() {
        if *key != tree {
            kept.insert(*key, value.clone());
        }
    }
    editor.put(root, Object::Dict(kept));
    let doc = authored("a dirless line with arabic at both ends and latin in brackets reads as its drawn alike twin, saved without its structure tree", editor.save(&WriteOptions::default()));
    assert!(
        doc.structure().is_none(),
        "nothing declares the line's direction"
    );
    let page = doc.page(0).expect("a page");
    let page_text = page.text();
    let line = page_text
        .lines()
        .into_iter()
        .find(|line| line.text.contains("HDAC"))
        .expect("the line holding the bracketed run");
    assert!(
        line.text.contains(".)HDAC("),
        "the line reads as the right-to-left twin: {:?}",
        line.text
    );
    // The line as drawn, left to right, and its two readings.
    let mut drawn: Vec<(f64, &str)> = line
        .chars
        .iter()
        .map(|c| (c.quad.bounds().0, c.text.as_str()))
        .collect();
    drawn.sort_by(|a, b| a.0.total_cmp(&b.0));
    let visual: Vec<&str> = drawn.iter().map(|(_, text)| *text).collect();
    let opens = visual.iter().position(|unit| *unit == "(");
    let closes = visual.iter().position(|unit| *unit == ")");
    assert!(
        opens < closes,
        "the pair is drawn facing inward: {visual:?}"
    );
    let read = |direction| -> (String, Vec<&str>) {
        let order = logical_order(&visual, direction);
        let read: Vec<&str> = order.iter().map(|at| visual[*at]).collect();
        let redrawn = order_units(&read, direction)
            .into_iter()
            .map(|at| read[at])
            .collect();
        (read.concat(), redrawn)
    };
    let (left_to_right, drawn_ltr) = read(BaseDirection::LeftToRight);
    let (right_to_left, drawn_rtl) = read(BaseDirection::RightToLeft);
    assert_eq!(
        drawn_ltr, visual,
        "a left-to-right paragraph draws the line"
    );
    assert_eq!(drawn_rtl, visual, "and so does a right-to-left one");
    assert!(left_to_right.contains("(HDAC)."), "{left_to_right:?}");
    assert_eq!(right_to_left, line.text, "ruling 14 reads the second");
}

/// **List markers and glosses in left-to-right text conserve** under
/// ruling 14's bracket tie-break.
///
/// A left-to-right paragraph's `1)` before a parenthesis, or a parenthesis
/// that opens at the end of a line and closes on the next, draws a closing
/// bracket left of an opening one, and a right-to-left paragraph draws the
/// same line for another text in which the two pair facing outward. A
/// tie-break that read every such line from the right would have books like
/// these diverge at their first character: `<p>Step 1) read the word (…)
/// aloud and 2) write it down, then 3) check (…) again.</p>`, Arabic and
/// Hebrew, pointed and not, in both builds, and three glosses wrapped at
/// `margin: 0 25%` with `bundled-fonts`. A reading from the right pairs no
/// more of their brackets than as typed, or pairs them with the spaces that
/// stand outside them inside the pair, so the tie-break asks for more pairs,
/// each set against what it encloses.
#[test]
fn list_markers_and_glosses_in_left_to_right_text_conserve() {
    let words: [(&str, [&str; 4]); 2] = [
        ("ar", ["إنّ ال", "وقد أ", "عوامل عدّة", "الآن"]),
        ("he", ["בְּרֵא", "וַיֹּא", "שָׁלוֹם עוֹלָם", "בַּיִת"]),
    ];
    for (language, [first, second, gloss, word]) in words {
        let paragraphs = [
            format!(
                "Step 1) read the word ({first}) aloud and 2) write it down, then 3) check \
                 ({second}) again."
            ),
            format!(
                "Step 1) open the file ({word}) and 2) close it, then 3) read ({gloss}) once \
                 more and 4) stop here for now."
            ),
            format!(
                "Read peace ({second}) then war ({gloss}) and also ({word}) in this English \
                 sentence that keeps going on."
            ),
        ];
        for style in ["", "p { text-align: justify }", "p { margin: 0 25% }"] {
            for paragraph in &paragraphs {
                for text in [paragraph.clone(), unpointed_hebrew(&unpointed(paragraph))] {
                    let bytes =
                        epub_support::book::styled_book(language, style, &format!("<p>{text}</p>"));
                    let doc = synthesised(
                        "list markers and glosses in left to right text conserve",
                        Document::open(bytes.clone()).expect("the book opens"),
                    );
                    let content = conservation(&bytes, &doc);
                    let logical = conservation::conservation_in_logical_order(&bytes, &doc);
                    assert!(
                        content.holds() && logical.holds(),
                        "{style:?}, {text:?}: content {content:?}, logical {logical:?}"
                    );
                }
            }
        }
    }
}

/// `text` with its Hebrew points taken out.
fn unpointed_hebrew(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{0591}'..='\u{05C7}'))
        .collect()
}

/// Whether `body`, set in `language` under `style`, conserves in content
/// and in logical order, pointed and with every mark taken out.
fn conserves_pointed_and_not(language: &str, style: &str, body: &str) {
    for body in [body.to_owned(), unpointed_hebrew(&unpointed(body))] {
        let bytes = epub_support::book::styled_book(language, style, &body);
        let doc = synthesised(
            "conserves pointed and not",
            Document::open(bytes.clone()).expect("the book opens"),
        );
        let content = conservation(&bytes, &doc);
        let logical = conservation::conservation_in_logical_order(&bytes, &doc);
        assert!(
            content.holds() && logical.holds(),
            "{style:?}, {body}: content {content:?}, logical {logical:?}"
        );
    }
}

/// **Spacing carries a reader's pen only within right-to-left text.**
///
/// The text device takes the pen across a gap `Tw` or `Tc` made where a line
/// closed by `ET` meets the next text object, so that a justified or
/// letter-spaced Arabic line is not cut into words read backwards. Each
/// pointed book here conserves with its line cut at the gap, and not with the
/// pen carried across it: the line so joined, each piece of it read right
/// alone, falls into ruling 14's limits, read by its two Hebrew ends or by its
/// majority as a right-to-left paragraph's. Their mark-free twins are held to
/// conserve too. A carry across every such gap would take the pen:
///
/// - after a right-to-left word into a neutral, the `(` or `⟨` that opens a
///   Latin run, and into the Hebrew after `( ` in an English line;
/// - after a word of neutrals, the `-` of `שָׁלוֹם - (HDAC) - עוֹלָם`, on a
///   line that holds the Latin;
/// - a little further than the spacing reaches, from one table cell into the
///   next, two Hebrew cells read as one word, `גדולספר`.
///
/// So the pen is carried only into a right-to-left glyph that starts where
/// the spacing put it, on a line holding no left-to-right letter or after a
/// right-to-left word (`tinker-pdf-content`'s `Stretch`). And the last, a
/// right-to-left paragraph letter-spaced by half an em, whose `) (` between
/// two Latin runs a reader reads on its own (`bundled-fonts`): such a run of
/// neutrals is drawn as typed (`paint::neutrals_drawn_as_typed`).
#[test]
fn spacing_carries_the_pen_only_within_right_to_left_text() {
    let justified = "p, td { letter-spacing: 0.3em; text-align: justify; margin: 0 25% }";
    let spaced = "p { word-spacing: 0.6em; margin: 0 20% }";
    let cells = "p, td { letter-spacing: 0.5em }";
    for (language, style, body) in [
        ("he", spaced, "<p>שָׁלוֹם - (HDAC) - עוֹלָם מִלְחָמָה.</p>"),
        ("he", justified, "<p>שָׁלוֹם - (HDAC) - עוֹלָם מִלְחָמָה.</p>"),
        ("he", spaced, "<p>שָׁלוֹם עוֹלָם ⟨HDAC⟩. מִלְחָמָה סֵפֶר בַּיִת.</p>"),
        (
            "he",
            spaced,
            "<p>שָׁלוֹם עוֹלָם <b>(HDAC)</b>. מִלְחָמָה סֵפֶר בַּיִת.</p>",
        ),
        (
            "ar",
            justified,
            "<p>عوامل عدّة <b>(HDAC)</b>. وقد أصبحنا نعرف.</p>",
        ),
        (
            "ar",
            justified,
            "<p>عوامل عدّة <i>(histone deacetylase)</i>. وقد أصبحنا نعرف.</p>",
        ),
        (
            "en",
            justified,
            "<p>Note ( שָׁלוֹם ) spaced (x) and ( עוֹלָם מִלְחָמָה ) spaced again in the line.</p>",
        ),
    ] {
        conserves_pointed_and_not(language, style, body);
    }
    // Pointed only: these books' mark-free twins do not conserve in every
    // build, at 9297d2d either.
    let table = "<table style=\"border-spacing: 2px\"><tr><td>שָׁלוֹם</td><td>(HDAC)</td>\
                 <td>עוֹלָם.</td><td>מִלְחָמָה</td></tr><tr><td>סֵפֶר בַּיִת</td>\
                 <td>גָּדוֹל</td><td>(2010)</td><td>x</td></tr></table>";
    let mut pointed = vec![table];
    if cfg!(feature = "bundled-fonts") {
        pointed.push("<p dir=\"rtl\">שָׁלוֹם עוֹלָם (HDAC) (SIRT). מִלְחָמָה סֵפֶר בַּיִת.</p>");
    }
    for body in pointed {
        let bytes = epub_support::book::styled_book("he", cells, body);
        let doc = synthesised(
            "spacing carries the pen only within right to left text",
            Document::open(bytes.clone()).expect("the book opens"),
        );
        let content = conservation(&bytes, &doc);
        let logical = conservation::conservation_in_logical_order(&bytes, &doc);
        assert!(
            content.holds() && logical.holds(),
            "{body}: content {content:?}, logical {logical:?}"
        );
    }
}

/// **A line whose pieces read right apart is read in them.**
///
/// A right-to-left line opening with `(histone deacetylase).` comes to the
/// reader in pieces, and their whole chain is joined so that the bracket
/// tie-break pairs its `(`. The line after it, `deacetylase).
/// מִלְחָמָה סֵפֶר בַּיִת.`, is three pieces too; read as two, `deacetylase`
/// and `). מִלְחָמָה …`, each reads right, and joined whole it falls into the
/// limit of a bracket a line break parted, its Latin letters as many as its
/// Hebrew ones, and reads `.מִלְחָמָה סֵפֶר בַּיִת .)deacetylase`. So a chain
/// is joined whole only where the bracket tie-break turns it read whole
/// (`text_order::rejoin_split_lines`), and otherwise a piece joins the one
/// before it where either holds a right-to-left character.
#[test]
fn a_line_whose_pieces_read_right_apart_is_read_in_them() {
    let style = "body { font-family: monospace } p { margin: 0 22% }";
    let text = "שָׁלוֹם עוֹלָם <i>(histone deacetylase)</i>. מִלְחָמָה סֵפֶר בַּיִת.";
    for body in [
        format!("<p dir=\"rtl\">{text}</p>"),
        format!("<div style=\"direction: rtl\"><p>{text}</p></div>"),
    ] {
        conserves_pointed_and_not("he", style, &body);
    }
}

/// **A neutral the device cut from its line carries no pen into the
/// right-to-left word after it.**
///
/// The text device starts a line afresh at every cut, so an opening mark
/// cut from the Latin text it belongs to — `«`, `"`, `#` or `?!` in a text
/// object of its own, a table cell's `[` — begins a line that holds no
/// left-to-right letter. Carried from it across the spacing into the Hebrew
/// or Arabic word after it, the pen would join a line that reads right to
/// left, its mark at the wrong end: `«שָׁלוֹם עוֹלָם»` letter-spaced by
/// `0.55em` as `שָׁלוֹם עוֹלָם«`, `<td>[שָׁלוֹם]</td>` as `שָׁלוֹם[`, and `<i>?!</i>
/// שָׁלוֹם עוֹלָם` at `word-spacing: 1em` as `שָׁלוֹם עוֹלָם !?`. So after
/// neutrals the pen goes on only on a line that holds a right-to-left letter
/// of its own (`tinker-pdf-content`'s `Stretch`). Each book is held pointed;
/// its mark-free twin does not conserve.
#[test]
fn a_neutral_cut_from_its_line_carries_no_pen_into_the_word_after_it() {
    let spaced = "p, li, td { letter-spacing: 0.55em; text-align: justify; margin: 0 20% }";
    let worded = "p, li { word-spacing: 1em; margin: 0 18% }";
    let table = "<table style=\"border-spacing: 0; letter-spacing: 0.6em\">\
                 <tr><td>שָׁלוֹם</td><td>עוֹלָם</td><td>מִלְחָמָה.</td><td>(HDAC)</td></tr>\
                 <tr><td>סֵפֶר בַּיִת</td><td>גָּדוֹל</td><td>(2010)</td><td>x</td></tr>\
                 <tr><td>«אוֹר»</td><td>יוֹם</td><td>[שָׁלוֹם]</td><td>עוֹלָם</td></tr>\
                 <tr><td>abc</td><td>מִלְחָמָה</td><td>def</td><td>סֵפֶר בַּיִת</td></tr></table>";
    for (language, style, body) in [
        ("he", spaced, "<p><i>«</i>שָׁלוֹם עוֹלָם<i>»</i></p>"),
        ("he", spaced, "<p><b>\"</b>שָׁלוֹם עוֹלָם<b>\"</b></p>"),
        ("he", spaced, "<p><i>#</i>שָׁלוֹם עוֹלָם</p>"),
        ("ar", spaced, "<p><i>«</i>عوامل عدّة<i>»</i></p>"),
        ("he", "", table),
        ("he", worded, "<p><i>?!</i> שָׁלוֹם עוֹלָם</p>"),
        ("ar", worded, "<p><i>(1)</i> عوامل عدّة</p>"),
    ] {
        let bytes = epub_support::book::styled_book(language, style, body);
        let doc = synthesised(
            "a neutral cut from its line carries no pen into the word after it",
            Document::open(bytes.clone()).expect("the book opens"),
        );
        let content = conservation(&bytes, &doc);
        let logical = conservation::conservation_in_logical_order(&bytes, &doc);
        assert!(
            content.holds() && logical.holds(),
            "{style:?}, {body}: content {content:?}, logical {logical:?}"
        );
    }
}

/// **A justified English paragraph quoting Hebrew in brackets reads as
/// written.**
///
/// `Words <b>שָׁלוֹם</b> <i>עוֹלָם</i> (<b>מִלְחָמָה</b>) and more English
/// text,`, five times over with the Hebrew words changing, under `text-align:
/// justify` and under `word-spacing: 0.3em`. A line that opens with a
/// bracketed Hebrew word the line above ended next to — `(הָאָרֶץ) and more
/// English text, Words …` — draws that pair facing outward, since N0 takes
/// its level from the Hebrew word before it, on the line above; read from the
/// right the line pairs it, and a bracket tie-break that counted it would
/// turn the line, fifty Latin letters to fifteen Hebrew ones, and read it
/// backwards. Such a pair is no evidence for the other direction
/// (`tinker-pdf-shape`'s `OpenedBefore`). The paragraph is held in logical
/// order in a default build under both styles, pointed and not, and with
/// `bundled-fonts`, whose wider Hebrew breaks these lines elsewhere, pointed,
/// set in monospace, justified, at `margin: 0 20%`.
#[test]
fn a_bracket_pair_the_line_above_resolved_turns_no_line() {
    let words = [
        "שָׁלוֹם",
        "עוֹלָם",
        "מִלְחָמָה",
        "סֵפֶר",
        "בַּיִת",
        "גָּדוֹל",
        "אוֹר",
        "יוֹם",
        "בְּרֵאשִׁית",
        "בָּרָא",
        "אֱלֹהִים",
        "הָאָרֶץ",
    ];
    let text: Vec<String> = (0..5)
        .map(|k| {
            format!(
                "Words <b>{}</b> <i>{}</i> (<b>{}</b>) and more English text,",
                words[3 * k % 12],
                words[(3 * k + 1) % 12],
                words[(3 * k + 2) % 12]
            )
        })
        .collect();
    let body = format!("<p>{}.</p>", text.join(" "));
    // Each style, and whether its unpointed twin conserved at 9297d2d too.
    let styles: &[(&str, bool)] = if cfg!(feature = "bundled-fonts") {
        &[(
            "body { font-family: monospace } p { text-align: justify; margin: 0 20% }",
            false,
        )]
    } else {
        &[
            ("p { text-align: justify }", true),
            ("p { word-spacing: 0.3em; margin: 0 20% }", true),
        ]
    };
    for &(style, twin) in styles {
        let bodies = if twin {
            vec![body.clone(), unpointed_hebrew(&body)]
        } else {
            vec![body.clone()]
        };
        for body in bodies {
            let bytes = epub_support::book::styled_book("en", style, &body);
            let doc = synthesised(
                "a bracket pair the line above resolved turns no line",
                Document::open(bytes.clone()).expect("the book opens"),
            );
            let logical = conservation::conservation_in_logical_order(&bytes, &doc);
            assert!(logical.holds(), "{style:?}, {body}: {logical:?}");
        }
    }
}

/// **A cut ORNATE PARENTHESIS, or an ARABIC PERCENT SIGN, carries no pen.**
///
/// The text device carries the pen across spacing only into a glyph that
/// reads right to left by its class, and its table of those holds `R`, `AL`
/// and the ARABIC COMMA (`tinker-pdf-content`'s `reads_right_to_left`). A
/// table that took in every punctuation mark of the right-to-left blocks
/// would hold the ORNATE PARENTHESES `﴿` and `﴾`, which are `ON` like `(`:
/// cut into a text object of its own, a `﴿` would begin a line the pen went
/// on from into the Arabic or Hebrew word after it, and `﴿عوامل عدّة﴾`
/// letter-spaced would read `﴾عوامل عدّة﴿`, `عوامل ﴿HDAC﴾ عدّة` at
/// `word-spacing: 1em` `﴾HDAC﴿ عوامل`. And the ARABIC PERCENT SIGN, `ET`,
/// would join a justified line whole that then read the sign at its far end,
/// `٥٠ بيت ٫ كبير٪`. Each book conserves in both builds.
#[test]
fn an_ornate_parenthesis_or_an_arabic_percent_sign_carries_no_pen() {
    let spaced = "p, li, td { letter-spacing: 0.55em; text-align: justify; margin: 0 20% }";
    let worded = "p, li { word-spacing: 1em; margin: 0 18% }";
    let justified = "p { text-align: justify; margin: 0 41% }";
    for (language, style, body) in [
        (
            "ar",
            spaced,
            "<p><i>\u{FD3F}</i>عوامل عدّة<i>\u{FD3E}</i></p>",
        ),
        (
            "he",
            spaced,
            "<p><i>\u{FD3F}</i>שָׁלוֹם עוֹלָם<i>\u{FD3E}</i></p>",
        ),
        ("ar", worded, "<p>عوامل \u{FD3F}HDAC\u{FD3E} عدّة وقد.</p>"),
        (
            "ar",
            justified,
            "<p dir=\"rtl\">الطالب ﴿جميل﴾. جميل <b>٪</b>٥٠ بيت <i>٫</i> كبير ﴿نور﴾.</p>",
        ),
        (
            "ar",
            justified,
            "<p dir=\"rtl\">الطالب ﴿جميل﴾. جميل ٪٥٠ بيت ٫ كبير ﴿نور﴾.</p>",
        ),
    ] {
        let bytes = epub_support::book::styled_book(language, style, body);
        let doc = synthesised(
            "an ornate parenthesis or an arabic percent sign carries no pen",
            Document::open(bytes.clone()).expect("the book opens"),
        );
        let content = conservation(&bytes, &doc);
        let logical = conservation::conservation_in_logical_order(&bytes, &doc);
        assert!(
            content.holds() && logical.holds(),
            "{style:?}, {body}: content {content:?}, logical {logical:?}"
        );
    }
}

/// **A sign after a number that opens a wrapped Arabic line reads after
/// it.**
///
/// `<p dir="rtl">جميل بيت كبير نور 5% يوم</p>` in sans-serif, broken
/// before the `5`. W2 makes the `5` an Arabic number for the Arabic letter on
/// the line above, so the `%` is a neutral at the paragraph's level, in one
/// piece with `يوم`; Helvetica draws it and the overflow font the Arabic, and
/// drawn in its level's order Helvetica's `% ` reads back `%5 يوم`: a reader
/// of the line alone finds no Arabic letter before the `5`, and W5 makes
/// the `%` a European number's. Such a piece's neutrals are drawn as typed
/// (`paint::neutrals_drawn_as_typed`), and each of these books conserves in
/// both builds.
#[test]
fn a_sign_after_a_number_opening_a_wrapped_arabic_line_reads_as_typed() {
    let style = "body { font-family: sans-serif } p { margin: 0 42% }";
    for body in [
        "<p dir=\"rtl\">جميل بيت كبير نور 5% يوم</p>",
        "<p dir=\"rtl\">جميل بيت كبير نور 5‰ يوم</p>",
        "<p dir=\"rtl\">جميل بيت كبير نور 10–20% يوم</p>",
    ] {
        let bytes = epub_support::book::styled_book("ar", style, body);
        let doc = synthesised(
            "a sign after a number opening a wrapped arabic line reads as typed",
            Document::open(bytes.clone()).expect("the book opens"),
        );
        let content = conservation(&bytes, &doc);
        let logical = conservation::conservation_in_logical_order(&bytes, &doc);
        assert!(
            content.holds() && logical.holds(),
            "{body}: content {content:?}, logical {logical:?}"
        );
    }
}

/// **A styled `?!` glued to the word after it, letter-spaced and justified,
/// reads as typed.**
///
/// `كتاب <i>?!</i> مدرسة <b>?!</b>الطالب جميل.` justified at
/// `letter-spacing: 0.25em`: the bold `?!` is drawn against `الطالب` and a
/// stretched word space before it, so a reader reads the two together and,
/// by the comma tie-break, left to right — the `?!` in the order it was
/// drawn. Drawn in its level's order it reads `!?`; drawn as typed it reads
/// `?!` (`paint::Gaps::left_to_right_ends`), and the book conserves in
/// logical order in both builds.
#[test]
fn a_styled_pair_glued_to_the_word_after_it_reads_as_typed_letter_spaced() {
    let style = "p { letter-spacing: 0.25em; text-align: justify; margin: 0 25% }";
    let body = "<p dir=\"rtl\">كتاب <i>?!</i> مدرسة <b>?!</b>الطالب جميل.</p>";
    let bytes = epub_support::book::styled_book("ar", style, body);
    let doc = synthesised(
        "a styled pair glued to the word after it reads as typed letter spaced",
        Document::open(bytes.clone()).expect("the book opens"),
    );
    let logical = conservation::conservation_in_logical_order(&bytes, &doc);
    assert!(logical.holds(), "{body}: {logical:?}");
}

/// **A line of a paragraph with no `dir` that opens with a bracket pair
/// reads its full stop last.**
///
/// `<p>جميل بيت كبير <b>(</b>نور<b>)</b> يوم.</p>`, broken before the
/// bracket: N0 takes the pair's level from the Arabic on the line above, so
/// the second line is drawn `موي )رون(.`, its stop at the right. The comma
/// tie-break reads that left to right; read from the right the line pairs
/// `(نور)`, and a bracket tie-break that counted the pair would turn it and
/// read the stop first, `(نور). يوم` in logical order. A pair with a bracket
/// just left of the mark the comma tie-break took is one the line above
/// resolved, and counts for neither reading (`tinker-pdf-shape`'s
/// `OpenedBefore`). And the line `(١٬٢٣٤), الآن الموادّ تكبح عوامل.`,
/// letter-spaced, in pieces the device cut, would be joined whole for that
/// turn and read `.(١٬٢٣٤), …`. Each book conserves in logical order — the
/// number's book in content order too — in the build it is listed for.
#[test]
fn a_dirless_line_opening_with_a_bracket_pair_reads_its_full_stop_last() {
    let narrow = "p { margin: 0 42% }";
    let books: &[(&str, &str)] = if cfg!(feature = "bundled-fonts") {
        &[
            ("ar", "<p>جميل بيت كبير <b>(</b>نور<b>)</b> يوم.</p>"),
            (
                "he",
                "<p>שלום עולם ספר בית יום אור יום <b>(</b>בית<b>)</b> יום.</p>",
            ),
        ]
    } else {
        &[
            ("ar", "<p>جميل بيت كبير <b>(</b>نور<b>)</b> يوم.</p>"),
            ("he", "<p>שלום עולם ספר <b>(</b>בית<b>)</b> יום.</p>"),
        ]
    };
    for (language, body) in books {
        let bytes = epub_support::book::styled_book(language, narrow, body);
        let doc = synthesised(
            "a dirless line opening with a bracket pair reads its full stop last",
            Document::open(bytes.clone()).expect("the book opens"),
        );
        let logical = conservation::conservation_in_logical_order(&bytes, &doc);
        assert!(logical.holds(), "{body}: {logical:?}");
    }
    let body = "<p>عوامل عدّة وقد (١٬٢٣٤), أصبحنا نعرف الآن الموادّ. عدّة وقد أصبحنا \
                (١٬٢٣٤), نعرف الآن الموادّ تكبح. وقد أصبحنا نعرف (١٬٢٣٤), الآن الموادّ \
                تكبح عوامل. </p>";
    let style = "p, li, td { letter-spacing: 0.5em }";
    let bytes = epub_support::book::styled_book("ar", style, body);
    let doc = synthesised(
        "a dirless line opening with a bracket pair reads its full stop last",
        Document::open(bytes.clone()).expect("the book opens"),
    );
    let content = conservation(&bytes, &doc);
    let logical = conservation::conservation_in_logical_order(&bytes, &doc);
    assert!(
        content.holds() && logical.holds(),
        "content {content:?}, logical {logical:?}"
    );
}

/// **A line of a paragraph with no `dir` that opens with a bracket pair
/// reads its closing quotation marks and its stops last.**
///
/// The test above's pair, which the line above resolved, is passed over
/// where the line opens left of any closing quotation marks and then one stop
/// or more, an ellipsis among them (`tinker-pdf-shape`'s
/// `OpenedBefore::before_its_punctuation`). A rule that asked only whether
/// one of seven marks ends the line, the unit just left of it holding the
/// bracket, would count the pair in
/// `<p>جميل بيت كبير <b>(</b>نور<b>)</b> يوم?!</p>`, broken before the
/// bracket, which draws `موي )رون(?!`, whose rightmost unit is a stop but
/// whose unit just left of it is another: the bracket tie-break would turn
/// the line and read it `!?(نور) يوم`, and turn the lines ending `."`, whose
/// rightmost unit is no stop, and `…`, which is not one of the seven, too.
/// Each book conserves in logical order in the build it is written for.
#[test]
fn a_dirless_line_opening_with_a_bracket_pair_reads_its_closing_quotes_and_stops_last() {
    let narrow = "p { margin: 0 42% }";
    // The Hebrew paragraph that breaks before its bracket at this width: a
    // longer one with `bundled-fonts`, as for the full stop above.
    let hebrew = if cfg!(feature = "bundled-fonts") {
        "שלום עולם ספר בית יום אור יום"
    } else {
        "שלום עולם ספר"
    };
    for end in ["?!", ".\"", "…"] {
        for (language, body) in [
            (
                "ar",
                format!("<p>جميل بيت كبير <b>(</b>نور<b>)</b> يوم{end}</p>"),
            ),
            (
                "he",
                format!("<p>{hebrew} <b>(</b>בית<b>)</b> יום{end}</p>"),
            ),
        ] {
            let bytes = epub_support::book::styled_book(language, narrow, &body);
            let doc = synthesised("a dirless line opening with a bracket pair reads its closing quotes and stops last", Document::open(bytes.clone()).expect("the book opens"));
            let logical = conservation::conservation_in_logical_order(&bytes, &doc);
            assert!(logical.holds(), "{body}: {logical:?}");
        }
    }
}

// ---- the cases: books read as a reader reads them ----------------------------
//
// Each case below, like those of `epub_fallback.rs`, is a row of the test of
// its mechanism, read as `epub_support::reading` reads a book. A case that
// reads right is held to its reading (`Expect::Holds`); a case a limit leaves
// is pinned at what it reads (`Expect::Pinned`) and says which limit, so that
// it fails when the limit closes.

/// **A case holds what it says and a pin holds exactly that** — the
/// harness the cases below rely on (`epub_support::reading::meets`).
///
/// `Holds` asks that the verdicts it names hold and lets the others be;
/// `Pinned` asks that exactly its verdicts hold, so that a gain fails it as a
/// loss does; `Neither` asks nothing. A verdict name it does not know is a
/// mistake in the table, not a reading, and panics. And a book drawn glyph
/// over glyph reads not apart, which no case below can show.
#[test]
fn a_case_holds_what_it_names_and_a_pin_exactly_that() {
    use epub_support::reading::{meets, Reading};
    let reading = Reading {
        cons: false,
        logical: true,
        whole: true,
        found: true,
        overprint: 0,
        text: String::new(),
        turned: Vec::new(),
    };
    assert_eq!(reading.holding(), "logical whole found apart");
    assert!(meets(Expect::Holds("logical found"), &reading).is_ok());
    assert!(meets(Expect::Holds(""), &reading).is_ok());
    assert_eq!(
        meets(Expect::Holds("cons logical"), &reading),
        Err("does not hold cons".to_owned())
    );
    assert!(meets(Expect::Pinned("found apart whole logical"), &reading).is_ok());
    assert_eq!(
        meets(Expect::Pinned("logical whole apart"), &reading),
        Err("pinned at [logical whole apart], reads [logical whole found apart]".to_owned())
    );
    assert!(meets(Expect::Pinned("cons logical whole found apart"), &reading).is_err());
    assert!(meets(Expect::Neither, &reading).is_ok());
    let over = Reading {
        overprint: 2,
        ..reading
    };
    assert_eq!(over.holding(), "logical whole found");
    assert!(meets(Expect::Holds("apart"), &over).is_err());
    assert!(std::panic::catch_unwind(|| meets(Expect::Holds("conserves"), &over)).is_err());
    // A real book drawn glyph over glyph, as its style asks: with a negative
    // letter spacing each letter starts before the one left of it ends (18
    // times here). Every case below reads apart, so this one is what shows
    // that the overprint count is read at all.
    check(&[Case::both(
        "negative letter spacing, each letter over the one before it (the overprint verdict's control)",
        "en",
        "p { letter-spacing: -0.4em }",
        "<p>abcdef ghijkl mnopqr.</p>",
        Expect::Pinned("cons logical whole found"),
    )]);
}

const LETTER_SPACED: &str =
    "p, li, td { letter-spacing: 0.55em; text-align: justify; margin: 0 20% }";
const WORD_SPACED: &str = "p, li { word-spacing: 1em; margin: 0 18% }";
const JUSTIFIED: &str = "p { text-align: justify; margin: 0 41% }";
const NARROW: &str = "p { margin: 0 42% }";

/// **A neutral the pen could carry into the word beside it reads where it
/// was typed** — the table of the glyphs that read right to left by their
/// class (`tinker-pdf-content`'s `reads_right_to_left`).
///
/// The text device carries the pen across spacing only into a glyph that
/// reads right to left by its class. The ORNATE PARENTHESES are `ON`, like
/// `(`; counted as right to left, a cut `﴿` would carry the pen into the word
/// after it, in Arabic, Hebrew, an English sentence quoting Hebrew, at
/// `word-spacing: 1em` and in a table's cells. The ARABIC PERCENT SIGN is
/// `ET`; counted so, it would join a justified line whole, styled or not and
/// whatever letter is the overflow font's code 32. Guillemets guard the
/// shape: a guillemet cut into a line of its own leaves that line no
/// right-to-left letter, so the pen goes on from it into no word
/// (`a_neutral_cut_from_its_line_carries_no_pen_into_the_word_after_it`). And
/// `٪٥٠` opening a wrapped line of a justified paragraph, styled or not, read
/// off the line alone, reads its sign at the line's far end,
/// `٥٠ يوم بيت كبير٪`; in its declared direction it reads as typed.
#[test]
fn a_neutral_the_pen_could_carry_into_a_word_reads_where_it_was_typed() {
    let percent = "<p dir=\"rtl\">الطالب ﴿جميل﴾. جميل <b>٪</b>٥٠ بيت <i>٫</i> كبير ﴿نور﴾.</p>";
    check(&[
        Case::both("ornate, ar, letter-spaced (code F1)", "ar", LETTER_SPACED, "<p><i>\u{FD3F}</i>عوامل عدّة<i>\u{FD3E}</i></p>", Expect::Holds("cons logical whole found apart")),
        Case::both("ornate, he, letter-spaced (code F1)", "he", LETTER_SPACED, "<p><i>\u{FD3F}</i>שָׁלוֹם עוֹלָם<i>\u{FD3E}</i></p>", Expect::Holds("cons logical whole found apart")),
        Case::both(
            "ornate, an English sentence quoting Hebrew (code F1)",
            "en",
            LETTER_SPACED,
            "<p>The verse \u{FD3F}שָׁלוֹם עוֹלָם\u{FD3E} and the words \u{FD3F}<i>מִלְחָמָה</i>\u{FD3E} are quoted in this English sentence here.</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("ornate, ar, word-spaced (code F1)", "ar", WORD_SPACED, "<p>عوامل \u{FD3F}HDAC\u{FD3E} عدّة وقد.</p>", Expect::Holds("cons logical whole found apart")),
        Case::both(
            "ornate, ar, table cells (code F1)",
            "ar",
            LETTER_SPACED,
            "<table style=\"border-spacing: 0\"><tr><td>عوامل</td><td>\u{FD3F}عدّة\u{FD3E}</td><td>وقد</td></tr><tr><td>\u{FD3F}أصبحنا\u{FD3E}</td><td>نعرف</td><td>x</td></tr></table>", Expect::Holds("cons logical whole found apart")),
        Case::both("guillemets, ar, letter-spaced (guard)", "ar", LETTER_SPACED, "<p><i>«</i>عوامل عدّة<i>»</i></p>", Expect::Holds("cons logical whole found apart")),
        Case::both("guillemets, he, letter-spaced (guard)", "he", LETTER_SPACED, "<p><i>«</i>שָׁלוֹם עוֹלָם<i>»</i></p>", Expect::Holds("cons logical whole found apart")),
        Case::both("ARABIC PERCENT SIGN styled, justified (hunt H5)", "ar", JUSTIFIED, percent, Expect::Holds("cons logical whole found apart")),
        Case::both(
            "ARABIC PERCENT SIGN unstyled, justified (hunt H5)",
            "ar",
            JUSTIFIED,
            "<p dir=\"rtl\">الطالب ﴿جميل﴾. جميل ٪٥٠ بيت ٫ كبير ﴿نور﴾.</p>", Expect::Holds("cons logical whole found apart")),
        Case::both(
            "ARABIC PERCENT SIGN styled, justified, BEH at code 32 (hunt H5)",
            "ar",
            JUSTIFIED,
            format!("<p><b>ب</b></p>{percent}"), Expect::Holds("cons logical whole found apart")),
        Case::both(
            "ARABIC PERCENT SIGN styled, opening a justified line (as at every tree)",
            "ar",
            JUSTIFIED,
            "<p dir=\"rtl\">جميل بيت كبير نور <b>٪</b>٥٠ يوم بيت كبير</p>", Expect::Holds("cons logical whole found apart")),
        Case::both(
            "ARABIC PERCENT SIGN unstyled, opening a justified line (as at every tree)",
            "ar",
            JUSTIFIED,
            "<p dir=\"rtl\">جميل بيت كبير نور ٪٥٠ يوم بيت كبير</p>", Expect::Holds("cons logical whole found apart")),
    ]);
}

/// `<br/>`, then `{mark}` before a styled pair, opening a right-to-left line:
/// the price probe's `price/*/brb` book, `{lead}` the index of its first word.
fn price_book(words: &[&'static str], lead: usize, mark: &str, open: &str, close: &str) -> String {
    let s = |i: usize| word(words, i);
    format!(
        "<p dir=\"rtl\">{} {}<br/>{mark}<b>{open}</b>{}<b>{close}</b> {} {}</p>",
        s(lead),
        s(lead + 1),
        s(lead + 2),
        s(lead + 3),
        s(lead + 4)
    )
}

/// **A line that opens with a bracket pair reads its stops where they were
/// typed** — ruling 14's bracket tie-break and the pair the line above
/// resolved (`tinker-pdf-shape`'s `OpenedBefore`), and its price.
///
/// - A dir-less `(W) W.` line with the brackets styled apart, `[ ]` and `?`
///   too, and `(١٬٢٣٤),` opening a letter-spaced line, read their stop last:
///   counted, the pair the line above resolved would turn each and read its
///   stop first. The right-to-left paragraph guards the shape. The unstyled
///   `(W) W.` and `(١٢٣),`, which on a page that declares nothing read as
///   ruling 14 reads a dir-less line alone, `نور) يوم(.`, read as typed in
///   their declared direction.
/// - The same line ending in several stops or closing quotation marks: the
///   line opens just left of them (`OpenedBefore::before_its_punctuation`).
/// - A right-to-left line that opens with `?!`, `!!`, `".` or `'.` before a
///   pair, after a `<br/>` or a soft wrap, reads as the dir-less line does on
///   a page that declares nothing — ruling 14's price — and as typed in its
///   declared direction, the ellipsis ruling 14 names among them.
/// - A run of stops before a styled pair after a `<br/>`: with no spacing,
///   `…`, `?!` and `!!`, which pay the price on a page that declares nothing,
///   and a lone `.`, the price's control, read as typed in their declared
///   direction; a run that mixes the stops, `.!` or `!…`, ends no sentence
///   (ruling 14) and reads as typed. At `word-spacing: 0.6em` all six read
///   right, and so do the `!?` and `?!` books before styled brackets at
///   `0.6em` and `1em`, where the overflow font at `0 Tw` meets the rule: the
///   read-back, reading each line as a reader does, keeps their structure
///   tree's order. And the three `'.` books at `0.5em` hold that order in
///   their declared direction (`docs/design/rtl-read-back.md`, "A page that
///   says how it reads: declared direction and stated text").
/// - Two bracket pairs ending in the ARABIC COMMA in pointed Hebrew,
///   letter-spaced and justified: with `bundled-fonts`, read off the line
///   alone, the line reads from the right whatever the writer draws; in its
///   declared direction it reads right, in both builds.
/// - `(abc ברא) אלהים؟`, ending in a stop outside the rule's, which the reader
///   reads from the right on a page that declares nothing, reads in its
///   declared direction.
#[test]
fn a_line_opening_with_a_bracket_pair_reads_its_stops_where_they_were_typed() {
    let hebrew = if cfg!(feature = "bundled-fonts") {
        "שלום עולם ספר בית יום אור יום"
    } else {
        "שלום עולם ספר"
    };
    let mut cases = vec![
        Case::both("dir-less (W) W. styled, ar (hunt H2)", "ar", NARROW, "<p>جميل بيت كبير <b>(</b>نور<b>)</b> يوم.</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("dir-less (W) W. styled, he (hunt H2)", "he", NARROW, format!("<p>{hebrew} <b>(</b>בית<b>)</b> יום.</p>"), Expect::Holds("cons logical whole found apart")),
        Case::both("dir-less [W] W. styled, ar (hunt H2)", "ar", NARROW, "<p>جميل بيت كبير <b>[</b>نور<b>]</b> يوم.</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("dir-less (W) W? styled, ar (hunt H2)", "ar", NARROW, "<p>جميل بيت كبير <b>(</b>نور<b>)</b> يوم?</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("right-to-left (W) W. styled, ar (guard)", "ar", NARROW, "<p dir=\"rtl\">جميل بيت كبير <b>(</b>نور<b>)</b> يوم.</p>", Expect::Holds("cons logical whole found apart")),
        Case::both(
            "direction: rtl (W) W. styled, ar (guard)",
            "ar",
            NARROW,
            "<div style=\"direction: rtl\"><p>جميل بيت كبير <b>(</b>نور<b>)</b> يوم.</p></div>", Expect::Holds("cons logical whole found apart")),
        Case::both("dir-less (W) W. unstyled, ar (ruling 14's dir-less limit)", "ar", NARROW, "<p>جميل بيت كبير (نور) يوم.</p>", Expect::Holds("cons logical whole found apart")),
        Case::both(
            "dir-less (١٬٢٣٤), opening a letter-spaced line (code F2)",
            "ar",
            "p, li, td { letter-spacing: 0.5em }",
            "<p>عوامل عدّة وقد (١٬٢٣٤), أصبحنا نعرف الآن الموادّ. عدّة وقد أصبحنا (١٬٢٣٤), نعرف الآن الموادّ تكبح. وقد أصبحنا نعرف (١٬٢٣٤), الآن الموادّ تكبح عوامل. </p>", Expect::Holds("cons logical whole found apart")),
        Case::both(
            "dir-less (١٢٣), opening a letter-spaced line (ruling 14's dir-less limit)",
            "ar",
            "p, li, td { letter-spacing: 0.5em }",
            "<p>عوامل عدّة وقد (١٢٣), أصبحنا نعرف الآن الموادّ. عدّة وقد أصبحنا (١٢٣), نعرف الآن الموادّ تكبح. وقد أصبحنا نعرف (١٢٣), الآن الموادّ تكبح عوامل. </p>", Expect::Holds("cons logical whole found apart")),
    ];
    for end in ["...", "?!", "!!", "!?", ".\"", ".»", "…", ".”"] {
        cases.push(Case::both(
            "dir-less (W) W ending several marks, ar (V1)",
            "ar",
            NARROW,
            format!("<p>كتاب مدرسة الطالب <b>(</b>جميل<b>)</b> بيت{end}</p>"),
            Expect::Holds("cons logical whole found apart"),
        ));
        cases.push(Case::both(
            "dir-less (W) W ending several marks, he (V1)",
            "he",
            NARROW,
            format!("<p>{hebrew} <b>(</b>בית<b>)</b> יום{end}</p>"),
            Expect::Holds("cons logical whole found apart"),
        ));
    }
    let wide = "p { margin: 0 30% }";
    for (what, language, body) in [
        (
            "price ?! after a break, ar (CR2, F6)",
            "ar",
            "<p dir=\"rtl\">نور يوم<br/>?!(عوامل) وقد أصبحنا</p>",
        ),
        (
            "price !! after a break, ar (CR2, F6)",
            "ar",
            "<p dir=\"rtl\">يوم عوامل<br/>!!(وقد) أصبحنا نعرف</p>",
        ),
        (
            "price \". after a break, he (CR2, F6)",
            "he",
            "<p dir=\"rtl\">אלהים הארץ<br/>\".(שלום) עולם מלחמה</p>",
        ),
        (
            "price '. styled after a break, he (CR2)",
            "he",
            "<p dir=\"rtl\">עולם מלחמה<br/>'.<b>(</b>ספר<b>)</b> בית גדול</p>",
        ),
        (
            "price … after a break, ar (the ellipsis the owner named)",
            "ar",
            "<p dir=\"rtl\">كتاب مدرسة<br/>\u{2026}(الطالب) جميل بيت</p>",
        ),
    ] {
        cases.push(Case::both(
            what,
            language,
            wide,
            body,
            Expect::Holds("cons logical whole found apart"),
        ));
    }
    cases.push(Case::each(
        "price \". after a soft wrap, he (CR2)",
        "he",
        NARROW,
        "<p dir=\"rtl\">אלהים הארץ שלום \".(עולם) מלחמה ספר. עולם מלחמה ספר \".(בית) גדול אור.</p>",
        Expect::Holds("cons logical whole found apart"),
        Expect::Holds("cons logical whole found apart"),
    ));
    for (language, words) in [("ar", AR), ("he", HE)] {
        let s = |i: usize| word(&words, i);
        for mark in ["…", "?!", "!!", ".", ".!", "!…"] {
            let body = format!(
                "<p dir=\"rtl\">{} {}<br/>{mark}<b>(</b>{}<b>)</b> {} {}</p>",
                s(0),
                s(8),
                s(3),
                s(4),
                s(11)
            );
            // A run that mixes the stops ends no sentence, and reads as typed.
            let (what, expect) = if matches!(mark, ".!" | "!…") {
                (
                    "a run that mixes the stops opening a line after a break, no spacing (H6)",
                    Expect::Holds("cons logical whole found apart"),
                )
            } else {
                (
                    "a run of stops opening a line after a break, no spacing (H6, PRICE-RESIDUAL)",
                    Expect::Holds("cons logical whole found apart"),
                )
            };
            cases.push(Case::both(what, language, "", body.clone(), expect));
            cases.push(Case::both(
                "a run of stops opening a line after a break, word-spaced (H6, PRICE-RESIDUAL)",
                language,
                "p { word-spacing: 0.6em }",
                body,
                Expect::Holds("cons logical whole found apart"),
            ));
        }
    }
    for (style, language, words, lead, mark, expect) in [
        (
            "p { word-spacing: 0.6em; margin: 0 20% }",
            "ar",
            AR,
            8,
            "!?",
            Expect::Holds("cons logical whole found apart"),
        ),
        (
            "p { word-spacing: 1em; margin: 0 20% }",
            "ar",
            AR,
            8,
            "!?",
            Expect::Holds("cons logical whole found apart"),
        ),
        (
            "p { word-spacing: 1em; margin: 0 20% }",
            "he",
            HE,
            6,
            "?!",
            Expect::Holds("cons logical whole found apart"),
        ),
        (
            "p { word-spacing: 0.5em; margin: 0 20% }",
            "ar",
            AR,
            13,
            "'.",
            Expect::Holds("cons logical whole found apart"),
        ),
    ] {
        for (open, close) in [("(", ")"), ("[", "]"), ("{", "}")] {
            cases.push(Case::both(
                "price, before styled brackets under word spacing (PRICE-RESIDUAL)",
                language,
                style,
                price_book(&words, lead, mark, open, close),
                expect,
            ));
        }
    }
    let hep = |i: usize| word(&HEP, i);
    for (open, close) in [("(", ")"), ("[", "]")] {
        let two = rep(2, |i| {
            format!(
                "{} {} <b>{open}</b>{}<b>{close}</b> {open}{}{close} {}\u{60C}",
                hep(i + 6),
                hep(i + 7),
                hep(i + 8),
                hep(i + 9),
                hep(i + 10)
            )
        });
        cases.push(Case::each(
            "two pairs ending ، in pointed Hebrew, letter-spaced (confirm1 F3)",
            "he",
            "p { letter-spacing: 0.5em; text-align: justify; margin: 0 25% }",
            format!("<p>{two}</p>"),
            Expect::Holds("cons logical whole found apart"),
            Expect::Holds("cons logical whole found apart"),
        ));
    }
    for end in ["؟", "\u{6D4}", "\u{5C3}"] {
        cases.push(Case::both(
            "dir-less (abc W) W ending a stop outside the rule's, he (H2-7d)",
            "he",
            "p { word-spacing: 0.6em }",
            format!("<p>(abc ברא) אלהים{end}</p>"),
            Expect::Holds("cons logical whole found apart"),
        ));
    }
    check(&cases);
}

/// **A left-to-right Hebrew paragraph that ends a number and a stop** reads
/// in its declared direction (`docs/design/rtl-read-back.md`, "A page that
/// says how it reads: declared direction and stated text").
///
/// `<p>בראשית. אור ٦٠.</p>` at `word-spacing: 0.5em`, in a default build: the
/// overflow font is written at `0 Tw`, so nothing after its code-32 letter
/// moves and the final stop abuts the right-to-left run; ruling 14's rejoin
/// joins them, and the comma tie-break, which asks for a strong right-to-left
/// character at the line's left end, does not take a line that opens with a
/// number, so on a page that declares nothing the stop is read first. The
/// paragraph's element declares `/LrTb`, so the line is read left to right
/// and conserves, in both builds. With `bundled-fonts` the stand-in draws the
/// Hebrew, and these books are found by search with no glyph drawn over
/// another. Without the number the line reads right; the paragraph alone,
/// its own first letter at code 32, reads right too, a guard. And with them,
/// a right-to-left paragraph of the same words letter-spaced and justified,
/// whose rules' drawing a reader reads with the number run into the word
/// beside it, `٢٠١٠ .۴۵`, reads whole in both builds, the read-back searching
/// on to a drawing that reads its words (ruling 14: a reading is held to the
/// line's words). The same tie-break refuses a closing bracket at the line's
/// left end as it does a number: `<p>שלום.<br/>בראשית (אלהים).</p>`
/// letter-spaced, a number at other spacings, and with `bundled-fonts`
/// Arabic, each of which reads its stop first on a page that declares
/// nothing, read in their declared direction.
#[test]
fn a_left_to_right_hebrew_paragraph_ending_a_number_and_a_stop() {
    let worded = "p { word-spacing: 0.5em }";
    let s = |i: usize| word(&HEN, i);
    let prose = rep(3, |i| {
        format!(
            "{} {} {}, {} {} {}.",
            s(i),
            s(i + 1),
            s(i + 2),
            s(i + 3),
            s(i + 4),
            s(i + 5)
        )
    });
    let mut cases = vec![
        Case::each(
            "ש, then a dir-less paragraph ending ٦٠.",
            "he",
            worded,
            "<p>ש</p><p>בראשית. אור ٦٠.</p>",
            Expect::Holds("cons logical whole found apart"),
            Expect::Holds("cons logical whole found apart"),
        ),
        Case::each(
            "ש, then a dir=ltr paragraph ending ٦٠.",
            "he",
            worded,
            "<p>ש</p><p dir=\"ltr\">בראשית. אור ٦٠.</p>",
            Expect::Holds("cons logical whole found apart"),
            Expect::Holds("cons logical whole found apart"),
        ),
        Case::each(
            "ש, then a dir-less paragraph ending 60.",
            "he",
            worded,
            "<p>ש</p><p>בראשית. אור 60.</p>",
            Expect::Holds("cons logical whole found apart"),
            Expect::Holds("cons logical whole found apart"),
        ),
        Case::each(
            "ש, then a dir-less paragraph ending ٦٠:",
            "he",
            worded,
            "<p>ש</p><p>בראשית. אור ٦٠:</p>",
            Expect::Holds("cons logical whole found apart"),
            Expect::Holds("cons logical whole found apart"),
        ),
        Case::both(
            "a dir-less paragraph ending ٦٠., its own first letter at code 32",
            "he",
            worded,
            "<p>בראשית. אור ٦٠.</p>",
            Expect::Holds("cons logical whole found apart"),
        ),
        Case::both(
            "ש, then a dir-less paragraph ending no number (control)",
            "he",
            worded,
            "<p>ש</p><p>בראשית. אור.</p>",
            Expect::Holds("cons logical whole found apart"),
        ),
        Case::each(
            "breadth A en/dot",
            "he",
            "p, td { word-spacing: 0.5em }",
            "<p>ש</p><p>בראשית ברא. אור גדול 60.</p>",
            Expect::Holds("cons logical whole found apart"),
            Expect::Holds("cons logical whole found apart"),
        ),
    ];
    for attr in ["", " dir=\"ltr\""] {
        cases.push(Case::each(
            "breadth A an/dot",
            "he",
            "p { word-spacing: 0.5em; margin: 0 20% } td { word-spacing: 0.6em }",
            format!("<p>ש</p><p{attr}>בראשית ברא. אור גדול ٦٠.</p>"),
            Expect::Holds("cons logical whole found apart"),
            Expect::Holds("cons logical whole found apart"),
        ));
        cases.push(Case::each(
            "ofscripts hen/prose/nat",
            "he",
            "p { word-spacing: 0.5em; margin: 0 20% }",
            format!("<p{attr}>{prose}</p>"),
            Expect::Holds("cons logical whole found apart"),
            Expect::Holds("cons logical whole found apart"),
        ));
        cases.push(Case::each(
            "ofscripts hen/prose/nat, monospace, justified (conserved at 56dfd93 only)",
            "he",
            "body { font-family: monospace } p { word-spacing: 0.5em; text-align: justify; margin: 0 25% }",
            format!("<p{attr}>{prose}</p>"), Expect::Holds("cons logical whole found apart"), Expect::Holds("cons logical whole found apart")));
    }
    cases.push(Case::each(
        "ofscripts hen/prose/out/rtl, letter-spaced and justified (H4(2))",
        "he",
        "p { letter-spacing: 0.1em; word-spacing: 0.5em; text-align: justify; margin: 0 25% }",
        format!("<p>ף</p><p dir=\"rtl\">{prose}</p>"),
        Expect::Holds("cons logical whole found apart"),
        Expect::Holds("cons logical whole found apart"),
    ));
    // The same class at a closing bracket and at other spacings, and with
    // `bundled-fonts`.
    for (what, language, style, body) in [
        (
            "a dir-less line ending a bracketed word and a stop, letter-spaced (V2)",
            "he",
            "p { letter-spacing: 0.3em; word-spacing: -0.2em }",
            "<p>שלום.<br/>בראשית (אלהים).</p>",
        ),
        (
            "a dir-less line ending ٦٠., letter-spaced 0.15em, word-spaced 0.3em (V2)",
            "he",
            "p { letter-spacing: 0.15em; word-spacing: 0.3em }",
            "<p>שלום.<br/>בראשית ٦٠.</p>",
        ),
        (
            "a dir-less Arabic paragraph of styled words and (W)., letter-spaced (V2)",
            "ar",
            "p { letter-spacing: 0.15em; word-spacing: 0.3em }",
            "<p>كتاب <b>مدرسة</b> الطالب <i>جميل</i>, (بيت). جميل <b>بيت</b> كبير <i>نور</i>, (يوم). نور <b>يوم</b> عوامل <i>وقد</i>, (أصبحنا).</p>",
        ),
    ] {
        cases.push(Case::both(
            what,
            language,
            style,
            body,
            Expect::Holds("cons logical whole found apart"),
        ));
    }
    check(&cases);
}

/// **A dir-less line the reader reads from the right** on a page that
/// declares nothing, and a word space styled apart across a two-em stretch.
///
/// The carry (`Stretch::carries`) joins the right-to-left word after a
/// bracketed gloss to the line, and the line, mostly right to left, is read
/// from the right whatever the writer draws: a Latin gloss before a
/// bracketed Arabic word at `0.5em` and at `12px`, a table cell ending a dash
/// before a `(ספר) בית` cell, and in a default build a bold Greek word before
/// a bracketed Hebrew one in a spanned cell, each read in its declared
/// direction (`docs/design/rtl-read-back.md`, "A page that says how it reads:
/// declared direction and stated text"). A styled Latin, Greek, Cyrillic or
/// Armenian word before a gloss reads right at `12px` by the read-back, which
/// centres the word space styled apart in its stretch; before a bare gloss
/// and a Latin tail at `2em`, `TextDevice` mends the line the word space's
/// stretch cut, since the joined line's ends read left to right, in both
/// builds (`docs/design/rtl-read-back.md`, "A word space styled apart across
/// a two-em stretch"). And two right-to-left cells of a table with no `dir`,
/// touching, at `word-spacing: 1em`, which the reader joins into one line
/// that holds nothing left to right and whose left end is the second cell's
/// `)`, so the comma tie-break does not take it and the stop is read first:
/// read off the line alone they read from the right whatever the writer
/// draws; each cell declares its direction, and they conserve.
#[test]
fn a_dirless_line_with_a_right_to_left_gloss() {
    let px12 = "p { word-spacing: 12px }";
    check(&[
        Case::both("a Latin gloss, styled, before (ספר) בית (H2-7a)", "he", px12, "<p>abc <b>def</b> (ספר) בית</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("a Latin gloss before (كتاب) بيت (H2-7a)", "ar", "p { word-spacing: 0.5em }", "<p>abc def (كتاب) بيت</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("a Latin gloss before (كتاب) بيت at 12px (H2-7a)", "ar", px12, "<p>abc def (كتاب) بيت</p>", Expect::Holds("cons logical whole found apart")),
        Case::both(
            "a cell ending a dash before a (ספר) בית cell (H2-7b)",
            "he",
            "td { word-spacing: 12px }",
            "<table><tr><td>abc —</td><td>(ספר) בית</td></tr></table>", Expect::Holds("cons logical whole found apart")),
        Case::each(
            "a bold Greek word before a (ספר) בית cell, spanned (H2-7b)",
            "he",
            "td, th, caption, div { word-spacing: 12px } table { border-spacing: 2px }",
            "<table><tr><td colspan=\"2\">αλφα <b>βήτα</b> (ספר) בית</td></tr><tr><td>αλφα <b>βήτα</b></td><td>(ספר) בית</td></tr></table>", Expect::Holds("cons logical whole found apart"), Expect::Holds("cons logical whole found apart")),
        Case::both("a bold Greek word before (ספר) בית (H2-2)", "he", px12, "<p>αλφα <b>βήτα</b> (ספר) בית</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("a bold Cyrillic word before (ספר) בית (H2-2)", "he", px12, "<p>книга <b>дом</b> (ספר) בית</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("a bold Greek word before (كتاب) بيت (H2-2)", "ar", px12, "<p>αλφα <b>βήτα</b> (كتاب) بيت</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("a bold Greek word before (ספר) בית, dir=ltr (H2-2)", "he", px12, "<p dir=\"ltr\">αλφα <b>βήτα</b> (ספר) בית</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("a bold Greek word before (ספר) בית at 2em (H2-2)", "he", "p { word-spacing: 2em }", "<p>αλφα <b>βήτα</b> (ספר) בית</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("a bold Armenian word before (ספר) בית (H2-2)", "he", px12, "<p>գիրք <b>տուն</b> (ספר) בית</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("a Greek word before (ספר) בית at 6px (guard)", "he", "p { word-spacing: 6px }", "<p>αλφα <b>βήτα</b> (ספר) בית</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("an unstyled Greek gloss before (ספר) בית (guard)", "he", px12, "<p>αλφα βήτα (ספר) בית</p>", Expect::Holds("cons logical whole found apart")),
        Case::both(
            "a bold Greek word before a bare gloss and a Latin tail at 2em",
            "he",
            "p { word-spacing: 2em }",
            "<p>αλφα <b>βήτα</b> ספר בית xyz.</p>", Expect::Holds("cons logical whole found apart")),
        Case::both("a bold Armenian word before a bare gloss and a Latin tail (H2-2)", "he", px12, "<p>գիրք <b>տուն</b> ספר בית xyz.</p>", Expect::Holds("cons logical whole found apart")),
        // With `bundled-fonts` the Hebrew book conserves at every tree: a
        // guard there.
        Case::each(
            "two touching right-to-left cells, no dir (V3)",
            "he",
            "table { border-spacing: 0 } td, th { padding: 0 } td, th { word-spacing: 1em }",
            "<table><tr><td><b>שלום</b> <i>עולם</i>،</td><td>מלחמה <i>(</i>ספר<i>)</i>.</td></tr></table>",
            Expect::Holds("cons logical whole found apart"),
            Expect::Holds("cons logical whole found apart"),
        ),
        Case::both(
            "two touching right-to-left cells, no dir, Arabic (V3)",
            "ar",
            "table { border-spacing: 0 } td, th { padding: 0 } td, th { word-spacing: 1em }",
            "<table><tr><td><b>كتاب</b> <i>مدرسة</i>،</td><td>الطالب <i>(</i>جميل<i>)</i>.</td></tr></table>",
            Expect::Holds("cons logical whole found apart"),
        ),
    ]);
}

/// **A line a reader reads otherwise in the paragraph it finds round it states
/// its text.** A `<br/>` ends a paragraph for UAX #9 and shows a reader
/// nothing: three lines of like length, one under another, lie as one wrapped
/// paragraph does, so the middle one is read in it (ruling 14, "The
/// paragraph"). `10-20 بيت كبير نور` is drawn as the paragraph of its own it
/// is, its range left to right, and after a line that ends in Arabic a reader
/// takes that for `20-10`; `25 עולם def` in a left-to-right paragraph, after a
/// line that ends in Hebrew, for `עולם 25 def`. The writer reads the page back
/// whole, finds each, and states it (`paint::Fonts::turned_in_paragraphs`), so
/// it reads as typed; a line whose number any paragraph draws alike, and one
/// that opens with a letter, are drawn as they were.
#[test]
fn a_line_after_a_forced_break_reads_as_typed_in_the_paragraph_a_reader_finds() {
    let right = Expect::Holds("cons logical whole found apart");
    let mut cases = Vec::new();
    for dir in ["", " dir=\"rtl\""] {
        for middle in [
            "10-20 بيت كبير نور",
            "$5 بيت كبير نور يوم",
            "(5%-7%) بيت كبير نور",
            "2010 بيت كبير نور يوم",
            "بيت كبير نور يوم 5%",
        ] {
            cases.push(Case::both(
                "an Arabic line after a <br/> and before another",
                "ar",
                "",
                format!(
                    "<p{dir}>كتاب مدرسة الطالب جميل<br/>{middle}<br/>عوامل وقد أصبحنا نعرف</p>"
                ),
                right,
            ));
        }
    }
    cases.push(Case::both(
        "a number after a Hebrew line in a left-to-right paragraph",
        "en",
        "",
        "<p>The word abc שלום<br/>25 עולם is the def<br/>ghi ספר and more jkl</p>",
        right,
    ));
    check(&cases);
}
