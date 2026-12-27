//! `::before` and `::after`, from a stylesheet to a box on a page.
//!
//! `crates/tinker-pdf-css/src/tests/pseudo.rs` is the cascade half — what the
//! box inherits, when it exists, that the originating element is still not
//! styled. This is the other half, and the half that could not be written on
//! the CSS side at all: **layout has no selector engine**, so the box has to be
//! generated before layout sees anything, and the seam is
//! `StyleTree::pseudo(element, which)` called from `epub::read::build`.
//!
//! # What is generated, and what is refused by name
//!
//! `content` reads **strings**, **`attr()`**, `counter()` and `counters()`, the four
//! quote keywords, a **`url()`**, which is a picture among the text, and any
//! concatenation of them. What is refused is refused as
//! `Unsupported { property: "content" }`, so a book that asks is counted rather than
//! quietly given an empty box: an image that is not a `url()`, the alternative text after
//! a `/`, and a counter in a style that this build does not format.
//!
//! `::first-line` still generates nothing and is still counted by
//! `Warning::PseudoElementUnsupported`: it is not generated content but selects
//! the part of an *already laid out* box on its first line, so honouring it
//! means a second layout pass. `::first-letter` is a box round its letter
//! (`epub_reftest.rs`) and generates no content of its own. `::marker`,
//! `::placeholder` and `::selection` are not parsed at all — `::selection` for
//! the reason row 142 already gives for the seven pseudo-classes, that it
//! names a state of a reading session and a paginated document has none.
//!
//! # Generated content is not conserved text, and the harness is right
//!
//! `epub_conservation.rs` compares the page against the source markup and
//! counts anything on the page that is not in the source as **extra**.
//! Generated content is exactly that, by definition. It is not a defect in
//! either the harness or this feature, and
//! [`generated_content_is_extra_and_the_harness_says_so`] pins it — because
//! the alternative is the first book that writes a `::before` moving a ratchet
//! nobody expected to move.
//!
//! **No committed book uses a pseudo-element**, so no recorded figure moves
//! today. That is the same shape as the WOFF caveat and is stated in
//! `docs/features/epub.md` rather than left to be inferred.
//!
//! # Counted injections
//!
//! **Seven defects, reintroduced one at a time and measured with
//! `--no-fail-fast` across this file and `tinker-pdf-css`'s `pseudo.rs` and
//! `selector.rs` together** — because a defect on this seam breaks tests on
//! both sides of it, and counting one side would understate it. Every number
//! was measured; not one is the number that was expected before it was run.
//!
//! | injected | tests fired |
//! | --- | --- |
//! | `::before` inserted after the children instead of before | 3 |
//! | `::after` inserted before the children instead of after | 2 |
//! | the box inheriting from the parent rather than the originating element | 2 |
//! | a box generated even when `content` is absent | 1 |
//! | a box generated when `content: none` | 1 |
//! | `matches` letting a pseudo-element selector style its own element | 4 |
//! | `attr()` on a missing attribute generating no box rather than an empty one | 1 |
//!
//! **None fires zero.** Three fire once, and the reason differs between them
//! in a way worth writing down rather than averaging away:
//!
//! * The two `content` injections both land on
//!   `tinker-pdf-css`'s `a_box_exists_exactly_when_content_does`, which
//!   is one table-driven test asserting four cases. One test, four assertions,
//!   and the count is tests — so *one* here is not thinner evidence than
//!   *four* elsewhere, it is the same evidence reported by a different unit.
//! * The `attr()` injection fires once because exactly one fixture asks for an
//!   attribute the element does not carry. That is the whole of §2.4's
//!   empty-string rule, and it has one fixture because it is one sentence.
//!
//! Two tests here fire under **no** injection at all, and that is deliberate:
//! [`every_shape_here_renders`] is ruling 1's sweep, and
//! [`generated_content_is_extra_and_the_harness_says_so`] pins an *interaction*
//! rather than discriminating an answer. Neither is evidence about this
//! feature's correctness and neither is counted as if it were.

mod cbz_support;
mod epub_support;
mod written_support;

use epub_support::{ocf_zip, OcfEntry};
use tinker_pdf::{Document, RenderOptions};

// ---- fixtures ---------------------------------------------------------------

const CONTAINER_XML: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8"?>"#,
    r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">"#,
    r#"<rootfiles><rootfile full-path="EPUB/content.opf" media-type="application/oebps-package+xml"/>"#,
    r#"</rootfiles></container>"#
);

const PACKAGE: &str = concat!(
    r#"<?xml version="1.0" encoding="utf-8"?>"#,
    r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id">"#,
    r#"<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">"#,
    r#"<dc:identifier id="pub-id">urn:uuid:1f0c2c1e-0000-4000-8000-00000000000b</dc:identifier>"#,
    r#"<dc:title>A Book With Generated Content</dc:title>"#,
    r#"<dc:language>en</dc:language>"#,
    r#"<dc:creator>The tinker-pdf authors</dc:creator>"#,
    r#"</metadata><manifest>"#,
    r#"<item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/>"#,
    r#"</manifest><spine><itemref idref="c1"/></spine></package>"#
);

/// A one-paragraph book, set by `style`, whose paragraph markup is `body`.
fn book(style: &str, body: &str) -> Vec<u8> {
    let chapter = format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>A Chapter</title>"#,
            r#"<style>{}</style></head><body>{}</body></html>"#
        ),
        style, body
    );
    let entries = vec![
        OcfEntry::stored("mimetype", b"application/epub+zip"),
        OcfEntry::deflated("META-INF/container.xml", CONTAINER_XML.as_bytes()),
        OcfEntry::deflated("EPUB/content.opf", PACKAGE.as_bytes()),
        OcfEntry::deflated("EPUB/ch1.xhtml", chapter.as_bytes()),
    ];
    let directory: Vec<usize> = (0..entries.len()).collect();
    ocf_zip(&entries, &directory)
}

/// The first page's text, with the line breaks removed.
///
/// Where the lines fell is a different claim, and one
/// [`a_block_generated_box_takes_its_own_line`] makes deliberately.
fn text_of(style: &str, body: &str) -> String {
    let doc = converted(
        "text of",
        Document::open(book(style, body)).expect("a book"),
    );
    doc.page(0)
        .expect("a page")
        .text()
        .plain_text()
        .replace('\n', "")
}

/// The same, keeping the lines.
fn lines_of(style: &str, body: &str) -> Vec<String> {
    let doc = converted(
        "lines of",
        Document::open(book(style, body)).expect("a book"),
    );
    doc.page(0)
        .expect("a page")
        .text()
        .plain_text()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

// ---- the box reaches the page ------------------------------------------------

/// **The claim the row closed on: a `::before` puts text on the page.**
///
/// Asserted on the extracted text and not on the absence of a warning. A book
/// that generated nothing reports nothing either, and that is exactly the state
/// this replaces.
#[test]
fn a_before_and_an_after_reach_the_page_in_order() {
    let text = text_of(
        "p::before { content: \"[\" } p::after { content: \"]\" }",
        "<p>middle</p>",
    );
    assert_eq!(
        text, "[middle]",
        "the generated boxes are not in document order around the element's own text"
    );
}

/// §12.1 puts the generated box **inside** the originating element, as its
/// first and last child.
///
/// The distinguishing fixture is a sibling: if `::before` were inserted beside
/// the `<p>` rather than inside it, its text would land outside the paragraph
/// and this ordering would still read the same — so the assertion is made
/// against a second paragraph, where "inside" and "beside" give different
/// orders.
#[test]
fn a_generated_box_is_inside_its_originating_element() {
    let text = text_of("p::after { content: \"!\" }", "<p>one</p><p>two</p>");
    assert_eq!(
        text, "one!two!",
        "each `::after` belongs to its own paragraph"
    );
}

/// `display` on the generated box is the box's own, so a `block` one takes a
/// line and the default `inline` one does not.
#[test]
fn a_block_generated_box_takes_its_own_line() {
    let inline = lines_of("p::before { content: \"tag\" }", "<p>body</p>");
    assert_eq!(inline, vec!["tagbody"], "an inline box shares the line");

    let block = lines_of(
        "p::before { content: \"tag\"; display: block }",
        "<p>body</p>",
    );
    assert_eq!(block, vec!["tag", "body"], "a block box takes its own");
}

/// `attr()` reads the originating element, on the page and not only in the
/// cascade.
#[test]
fn attr_reaches_the_page() {
    let text = text_of(
        "p::before { content: attr(data-label) \": \" }",
        r#"<p data-label="Note">body</p>"#,
    );
    assert_eq!(text, "Note: body");
}

/// No `content` is no box, all the way to the page.
#[test]
fn a_styled_but_unfilled_pseudo_element_puts_nothing_on_the_page() {
    let text = text_of("p::before { color: #ff0000 }", "<p>body</p>");
    assert_eq!(text, "body");

    let none = text_of("p::before { content: none }", "<p>body</p>");
    assert_eq!(none, "body");
}

/// The originating element is not styled by the rule — the failure the old
/// behaviour existed to prevent, asserted where it would show: on the page.
#[test]
fn the_paragraph_is_not_styled_by_its_own_pseudo_element_rule() {
    // `display: none` on the generated box must not take the paragraph away.
    let text = text_of("p::before { content: \"x\"; display: none }", "<p>body</p>");
    assert_eq!(
        text, "body",
        "the paragraph inherited its generated box's `display: none`"
    );
}

// ---- pictures ----------------------------------------------------------------

/// A book whose one chapter has `body`, set by `sheet`, which is in a folder of its own,
/// with two pictures of 24 by 12 in another: `a.png` and `b.png`, of which no part is as any
/// of the other.
fn pictured(sheet: &str, body: &str) -> Document {
    let chapter = format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>A Chapter</title>"#,
            r#"<link rel="stylesheet" href="css/style.css"/></head><body>{}</body></html>"#
        ),
        body
    );
    let picture = |of: [u8; 3]| {
        let pixel = |at: u32| of.map(|part| part.wrapping_add((at / 24 * 9 + at % 24 * 3) as u8));
        cbz_support::rgb_png(24, 12, &(0..24 * 12).flat_map(pixel).collect::<Vec<u8>>())
    };
    let (a, b) = (picture([180, 0, 0]), picture([0, 0, 180]));
    let entries = vec![
        OcfEntry::stored("mimetype", b"application/epub+zip"),
        OcfEntry::deflated("META-INF/container.xml", CONTAINER_XML.as_bytes()),
        OcfEntry::deflated("EPUB/content.opf", PACKAGE.as_bytes()),
        OcfEntry::deflated("EPUB/ch1.xhtml", chapter.as_bytes()),
        OcfEntry::deflated("EPUB/css/style.css", sheet.as_bytes()),
        OcfEntry::stored("EPUB/img/a.png", &a),
        OcfEntry::stored("EPUB/img/b.png", &b),
    ];
    let directory: Vec<usize> = (0..entries.len()).collect();
    let document = Document::open(ocf_zip(&entries, &directory));
    converted("pictures", document.expect("a book"))
}

fn drawn(document: &Document) -> Vec<u8> {
    let page = document.page(0).expect("a page");
    page.render(&RenderOptions::default()).data
}

/// **A `::before` and an `::after` draw a picture each**, which is an anonymous inline box
/// among the text of its own (`css-content-3` §2.2): the page is the one that an `<img>` in
/// each place makes, wherever the box is and whatever is done to the element that it is in —
/// its opacity, its transform and its clip are the picture's, and in a paragraph from the
/// right what is before the text is at the right of it.
///
/// The mismatch has the two pictures in each other's place.
#[test]
fn a_before_and_an_after_draw_a_picture_each() {
    let both = |rest: &str, before: &str, after: &str| {
        format!(
            "p {{ font-size: 20px; {rest} }} .k {{ display: block }} \
             p.t::before {{ content: {before} }} p.t::after {{ content: {after} }}"
        )
    };
    let [a, b] = ["url(../img/a.png)", "url('../img/b.png')"];
    let [one, other] = ["a", "b"].map(|name| format!(r#"<img src="img/{name}.png"/>"#));
    for (what, sheet, body, written) in [
        (
            "either side",
            both("", a, b),
            "body",
            format!("{one}body{other}"),
        ),
        (
            "among text",
            both("", &format!("'x' {a} 'y'{b}{a}'z'"), &format!("{b} ' end'")),
            "body",
            format!("x{one}y{other}{one}zbody{other} end"),
        ),
        (
            "in a block of its own",
            both(
                "",
                &format!("{a} {a}; display: block; text-align: right"),
                b,
            ),
            "body",
            format!(r#"<span class="k" style="text-align: right">{one}{one}</span>body{other}"#),
        ),
        ("with no text", both("", a, b), "", format!("{one}{other}")),
        (
            "from the right",
            both("direction: rtl", a, b),
            "body",
            format!("{one}body{other}"),
        ),
        (
            "faded",
            both("opacity: 0.4", a, b),
            "body",
            format!("{one}body{other}"),
        ),
        (
            "turned",
            both(
                "transform: rotate(8deg) scale(1.5); width: 200px; margin: 40px",
                a,
                b,
            ),
            "body",
            format!("{one}body{other}"),
        ),
        (
            "clipped",
            both(
                "overflow: hidden; height: 8px; width: 60px; white-space: nowrap",
                a,
                b,
            ),
            "body",
            format!("{one}body{other}"),
        ),
    ] {
        let generated = pictured(&sheet, &format!(r#"<p class="t">{body}</p><p>after</p>"#));
        let report = generated.archive().expect("a report");
        assert_eq!(report.warnings(), [], "{what}");
        let same = pictured(&sheet, &format!("<p>{written}</p><p>after</p>"));
        assert!(drawn(&generated) == drawn(&same), "{what}");
    }
    let page = |sheet: &str| drawn(&pictured(sheet, r#"<p class="t">body</p>"#));
    assert!(page(&both("", a, b)) != page(&both("", b, a)));
}

/// Each of many paragraphs has its own pictures, and one that is in a list of boxes has them
/// at its own place in it: what is drawn is found by which box it is in and not by which
/// element that is of.
#[test]
fn many_elements_have_pictures_of_their_own() {
    let sheet = "p { margin: 0 } li { list-style: none } \
                 .a::before { content: url(../img/a.png) } .b::before { content: url(../img/b.png) } \
                 .a::after { content: url(../img/b.png) ' ' url(../img/a.png) }";
    let class = |at: usize| ["a", "b", "a b"][at % 3];
    let pictures = |at: usize| {
        let [a, b] = ["a", "b"].map(|name| format!(r#"<img src="img/{name}.png" alt=""/>"#));
        let before = if at % 3 == 0 { &a } else { &b };
        let after = if at % 3 == 1 {
            String::new()
        } else {
            format!("{b} {a}")
        };
        (before.clone(), after)
    };
    let (mut generated, mut written) = (String::new(), String::new());
    for at in 0..14 {
        let (before, after) = pictures(at);
        generated += &format!(r#"<p class="{}">line {at}<b>x</b></p>"#, class(at));
        written += &format!("<p>{before}line {at}<b>x</b>{after}</p>");
    }
    let [generated, written] = [generated, written].map(|body| pictured(sheet, &body));
    assert!(drawn(&generated) == drawn(&written));
    let text = |document: &Document| document.page(0).expect("a page").text().plain_text();
    assert_eq!(text(&generated), text(&written));
}

/// **It is decoration**: the structure of a tagged page has no figure for it, as it has none
/// for an `<img>` whose `alt` is empty; and in a link it is a part of that.
#[test]
fn a_generated_picture_is_no_figure_and_leads_where_its_link_does() {
    let sheet = "a.t::before { content: url(../img/a.png) }";
    let body = |class: &str, picture: &str| {
        format!(
            r##"<p id="top">see <a class="{class}" href="#top">{picture}there</a></p>
                <p><img src="img/b.png" alt="a sea"/></p>"##
        )
    };
    let generated = pictured(sheet, &body("t", ""));
    let written = pictured(sheet, &body("", r#"<img src="img/a.png" alt=""/>"#));
    let kinds = |document: &Document| -> Vec<String> {
        let tree = document.structure().expect("a structure");
        let elements = tree.elements().into_iter();
        elements.map(|element| element.raw_type.clone()).collect()
    };
    assert_eq!(kinds(&generated), kinds(&written));
    let figures = kinds(&generated)
        .iter()
        .filter(|kind| *kind == "Figure")
        .count();
    assert_eq!(figures, 1, "that of the picture that the document has");
    let links = |document: &Document| -> Vec<tinker_pdf::Rect> {
        let page = document.page(0).expect("a page");
        page.links().into_iter().map(|link| link.rect).collect()
    };
    assert_eq!(links(&generated), links(&written));
    assert_eq!(links(&generated).len(), 2, "the picture's and the word's");
}

/// One that is not there *"represents nothing"* (§2.2): the text is as if it were not named,
/// and the report has it by the element that asks.
#[test]
fn a_generated_picture_that_is_not_there_is_left_out_by_name() {
    use tinker_pdf::cbz::ImageDefect;
    use tinker_pdf::ArchiveWarning;
    let sheet = "p::before { content: 'x' url(none.png) 'y' url(style.css) }";
    let document = pictured(sheet, "<p>body</p><p>more</p>");
    let without = pictured("p::before { content: 'xy' }", "<p>body</p><p>more</p>");
    assert!(drawn(&document) == drawn(&without));
    let report = document.archive().expect("a report");
    let told = report.warnings().iter().map(|warning| match warning {
        ArchiveWarning::ImageNotDrawn { defect, images, .. } => (*defect, *images),
        other => panic!("{other:?}"),
    });
    let told: Vec<(ImageDefect, usize)> = told.collect();
    assert_eq!(
        told,
        [(ImageDefect::Unknown, 2), (ImageDefect::Unresolved, 2)]
    );
}

// ---- what is refused, by name ------------------------------------------------

/// The `content` values this build does not read, each counted as a gap in
/// `content` rather than silently producing an empty box.
///
/// **`counter()` and `counters()` left this list on 3 October 2026** with
/// `css-lists-3`'s counters, and what stays of them is a counter in a
/// `<counter-style>` this build does not format: a Greek list numbered in
/// Latin digits would be a plausible wrong page.
/// [`counter_and_counters_number_the_generated_boxes`] is their positive half.
///
/// **The four quote keywords left it the same day** with `quotes`, and what is
/// left of them is counted against `quotes` rather than `content`:
/// [`a_quote_keyword_under_quotes_auto_is_a_gap_in_quotes`].
#[test]
fn the_refused_content_families_are_named() {
    use tinker_pdf::ArchiveWarning;
    let mut refused = 0usize;
    for value in [
        "linear-gradient(red, blue)",
        "url(a.png) / \"a star\"",
        "counter(chapter, lower-greek)",
        "counters(section, \".\", armenian)",
    ] {
        let source = format!("p::before {{ content: {value} }}");
        let doc = converted(
            "the refused content families are named",
            Document::open(book(&source, "<p>body</p>")).expect("a book"),
        );
        let warnings = doc.archive().expect("a report").warnings().to_vec();
        assert!(
            warnings.iter().any(|w| matches!(
                w,
                ArchiveWarning::UnimplementedProperty { property, .. } if *property == "content"
            )),
            "{value} was not counted as a gap in `content`: {warnings:?}"
        );
        // And nothing reached the page.
        let text = doc
            .page(0)
            .expect("a page")
            .text()
            .plain_text()
            .replace('\n', "");
        assert_eq!(text, "body", "{value} put something on the page");
        refused += 1;
    }
    assert_eq!(
        refused, 4,
        "a gradient, an alternative, and two counters by their style"
    );
}

/// **`quotes: auto` is the one value of `quotes` this build does not
/// resolve**, and a quote keyword that meets it is counted against `quotes`
/// and draws nothing — the marks are a per-language table this build does not
/// carry, and English marks in a French book are a plausible wrong page.
#[test]
fn a_quote_keyword_under_quotes_auto_is_a_gap_in_quotes() {
    use tinker_pdf::ArchiveWarning;
    let doc = converted(
        "a quote keyword under quotes auto is a gap in quotes",
        Document::open(book("p { margin: 0 }", "<p><q>body</q></p>")).expect("a book"),
    );
    let warnings = doc.archive().expect("a report").warnings().to_vec();
    assert!(
        warnings.iter().any(|w| matches!(
            w,
            ArchiveWarning::UnimplementedProperty { property, elements: 2 } if *property == "quotes"
        )),
        "a `<q>`'s two marks under `auto` were not counted against `quotes`: {warnings:?}"
    );
    assert_eq!(text_of("p { margin: 0 }", "<p><q>body</q></p>"), "body");
    // A book that says which marks it wants gets them.
    assert_eq!(
        text_of("q { quotes: \"\u{ab}\" \"\u{bb}\" }", "<p><q>body</q></p>"),
        "\u{ab}body\u{bb}"
    );
}

/// **`counter()` and `counters()` read `css-lists-3` §4's counter tree**, on
/// the page: a heading counter incremented by its own `::before`, and a nested
/// one reset per section and joined with `counters()`.
#[test]
fn counter_and_counters_number_the_generated_boxes() {
    let sheet = "body { counter-reset: chapter } \
                 h1::before { counter-increment: chapter; content: counter(chapter, upper-roman) \". \" } \
                 div { counter-reset: part } \
                 p::before { counter-increment: part; content: counters(part, \"-\") \" \" }";
    let body = "<h1>One</h1><div><p>a</p><div><p>b</p><p>c</p></div></div><h1>Two</h1>";
    let text = text_of(sheet, body);
    assert_eq!(text, "I. One1 a1-1 b1-2 cII. Two");
}

/// `::first-line` and `::first-letter` generate no content: `content` on
/// either puts nothing on the page. (`::first-letter` is a box round the
/// letter, which `epub_reftest.rs` holds; `content` is not one of the
/// properties that apply to it.)
///
/// That `::first-line` is still **named** is asserted in
/// `tinker-pdf-css`'s `tests/selector.rs`, where the warning lives: a
/// `Warning::PseudoElementUnsupported` is a stylesheet's report and does not
/// travel out through `ArchiveWarning`, so this side can only assert the
/// behaviour. Both halves exist and neither pretends to be the other.
#[test]
fn the_two_remaining_pseudo_elements_generate_nothing() {
    for selector in ["p::first-line", "p::first-letter"] {
        let source = format!("{selector} {{ content: \"x\"; color: #ff0000 }}");
        assert_eq!(
            text_of(&source, "<p>body</p>"),
            "body",
            "{selector} put something on the page"
        );
    }
}

// ---- the conservation interaction --------------------------------------------

/// **Generated content is text the source document does not contain, and the
/// conservation harness reports it as `extra`.**
///
/// Pinned rather than worked around. The harness compares the page against the
/// source markup; generated content is on one side and not the other, and
/// there is no reading of "conserved" under which it should be. What would be
/// wrong is for a future book with a `::before` to move `CONSERVATION.tsv`
/// with nobody expecting it, which is what this test exists to stop.
///
/// No committed book generates any, so no recorded figure moves today.
#[test]
fn generated_content_is_extra_and_the_harness_says_so() {
    use epub_support::conservation::{compare, paginated_text, spine_text};

    let control = book("p { color: #000000 }", "<p>body</p>");
    let generated = book("p::before { content: \"XX\" }", "<p>body</p>");

    let control_doc = converted(
        "generated content is extra and the harness says so",
        Document::open(control.clone()).expect("a book"),
    );
    let verdict = compare(&spine_text(&control), &paginated_text(&control_doc));
    assert!(
        verdict.holds(),
        "the control book does not conserve, so the comparison below says nothing: {verdict:?}"
    );

    let generated_doc = converted(
        "generated content is extra and the harness says so",
        Document::open(generated.clone()).expect("a book"),
    );
    let verdict = compare(&spine_text(&generated), &paginated_text(&generated_doc));
    assert_eq!(
        verdict.extra, 2,
        "the two generated characters were not reported as extra: {verdict:?}"
    );
    assert_eq!(verdict.missing, 0, "nothing from the source was lost");
    assert!(
        !verdict.holds(),
        "conservation cannot hold over text the source does not have"
    );
}

/// And the render path does not panic on any of it (ruling 1).
#[test]
fn every_shape_here_renders() {
    for (style, body) in [
        ("p::before { content: \"x\" }", "<p>body</p>"),
        ("p::after { content: attr(id) }", "<p id=\"a\">body</p>"),
        ("p::before { content: \"\" }", "<p>body</p>"),
        ("p::before { content: attr(nope) }", "<p>body</p>"),
        (
            "p::before { content: \"x\"; display: block; margin: 4px }",
            "<p>body</p>",
        ),
        ("* ::before { content: \"z\" }", "<p>body</p>"),
    ] {
        let doc = converted(
            "every shape here renders",
            Document::open(book(style, body)).expect("a book"),
        );
        for index in 0..doc.page_count() {
            let page = doc.page(index).expect("a page");
            let _ = page.text().plain_text();
            let _ = page.render(&RenderOptions::default());
        }
    }
}

/// `document`, and what `Document::open` synthesised for it held to the
/// validate-on-save helper. A PDF is opened, not written, and is handed back
/// as it is.
#[track_caller]
fn converted(label: &str, document: tinker_pdf::Document) -> tinker_pdf::Document {
    if document.archive().is_some() {
        written_support::synthesised(label, document)
    } else {
        document
    }
}
