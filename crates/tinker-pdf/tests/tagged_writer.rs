//! Tagged PDF on the write side (14.7): `PageBuilder::tagged` builds a
//! structure tree, and `Document::structure()` reads it back.
//!
//! The pairing is the point. A writer checked only against the specification
//! is checked against one person's reading of it; a writer checked against
//! this repository's own reader is checked against a second reading that was
//! written first, from the other side, and against the 716 corpus documents
//! that reader was measured on. It is not an outside opinion — nothing here
//! escapes ruling 13's limit — but it is not the same reading twice either.
//!
//! These live in the facade's test directory rather than the writer's,
//! because the round trip needs both halves and `tinker-pdf-cos` cannot see
//! the facade — the dependency runs the other way, and ruling 8 keeps it
//! there. So the writer's own tests assert bytes and these assert meaning.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

use tinker_pdf::{Document, DocumentBuilder, StructKid};

// Every document a test here builds is held to the validate-on-save helper:
// the reader's own round trip says the tree means what it should, and the
// helper says the file holds up to ISO 32000 read strictly, which is a
// different claim — a `/K` array of the right shape can still sit in a
// document whose offsets or extents are wrong, and the round trip would never
// notice.
mod mathml_support;
mod written_support;
use written_support::{authored, expecting};

/// The milestone's exit criterion: two paragraphs in, two paragraphs out,
/// both marked-content ids matched to their element and nothing orphaned.
#[test]
fn a_two_paragraph_document_round_trips_with_no_orphans() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "First paragraph.");
        });
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 120.0, "Second paragraph.");
        });
    });

    let doc = authored(
        "a two paragraph document round trips with no orphans",
        builder.finish(),
    );
    let tree = doc.structure().expect("it carries a structure tree");
    assert!(tree.marked, "/MarkInfo /Marked is written");
    assert!(
        tree.warnings.is_empty(),
        "the walk tolerated nothing: {:?}",
        tree.warnings
    );

    // One `/Document` holding two `/P`s.
    assert_eq!(tree.kids.len(), 1);
    let StructKid::Element(document) = &tree.kids[0] else {
        panic!("the root kid is an element");
    };
    assert_eq!(document.standard_type, "Document");
    assert_eq!(document.kids.len(), 2, "two paragraphs");

    let page = doc.page(0).expect("one page");
    let structured = tree.text_for_page(0, &page.text());
    assert_eq!(structured.orphans, 0, "every id is claimed");
    assert_eq!(structured.unmarked, 0, "nothing was drawn outside a tag");
    assert!(structured.matched > 0, "characters reached the tree");
    assert_eq!(
        structured.plain_text().trim(),
        "First paragraph.\nSecond paragraph.",
        "in structure order"
    );
}

/// Content drawn *after* a nested child still belongs to the parent, and
/// reads in the place it was drawn rather than after everything.
///
/// This is what the fresh id on resumption buys. Without it the parent has
/// one sequence spanning the child, and its trailing text reads before the
/// child's — the wrong order, and the kind of wrong that looks right until a
/// document has a footnote in the middle of a sentence.
#[test]
fn text_after_a_nested_element_reads_after_it() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "before");
            page.tagged(b"Span", |page| {
                page.text(b"F1", 12.0, 20.0, 130.0, "inside");
            });
            page.text(b"F1", 12.0, 20.0, 110.0, "after");
        });
    });

    let doc = authored(
        "text after a nested element reads after it",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    let page = doc.page(0).expect("one page");
    let structured = tree.text_for_page(0, &page.text());
    assert_eq!(structured.orphans, 0);
    assert_eq!(
        structured.plain_text().trim(),
        "before\ninside\nafter",
        "the parent resumes after its child rather than before it"
    );
}

/// A `tagged` whose closure draws nothing writes no element and no sequence.
///
/// Both halves matter: an empty `BDC`/`EMC` pair in the content stream would
/// be a marked sequence the reader reports, and an element claiming it would
/// be a node nobody asked for.
#[test]
fn an_element_that_draws_nothing_is_not_written() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "only this");
        });
        page.tagged(b"Figure", |_| {});
    });

    let doc = authored(
        "an element that draws nothing is not written",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    let StructKid::Element(document) = &tree.kids[0] else {
        panic!("the root kid is an element");
    };
    assert_eq!(document.kids.len(), 1, "the empty Figure is not there");
    assert_eq!(tree.content_count(), 1, "and neither is its sequence");
}

/// Untagged drawing beside tagged drawing: the untagged characters are
/// counted as unmarked rather than claimed by whichever element is nearest.
#[test]
fn untagged_content_beside_tagged_content_is_counted_not_claimed() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.text(b"F1", 12.0, 20.0, 170.0, "loose");
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "tagged");
        });
    });

    let doc = authored(
        "untagged content beside tagged content is counted not claimed",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    let page = doc.page(0).expect("one page");
    let structured = tree.text_for_page(0, &page.text());
    assert_eq!(structured.orphans, 0);
    assert_eq!(structured.unmarked, 5, "`loose`");
    assert_eq!(structured.plain_text().trim(), "tagged");
}

/// A tag needing 7.3.5 escaping is escaped rather than refused, and reads
/// back as the bytes it was given.
#[test]
fn a_tag_that_needs_escaping_survives_the_round_trip() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"Odd Tag#1", |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "x");
        });
    });

    let doc = authored(
        "a tag that needs escaping survives the round trip",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    let StructKid::Element(document) = &tree.kids[0] else {
        panic!("the root kid is an element");
    };
    let StructKid::Element(odd) = &document.kids[0] else {
        panic!("one kid");
    };
    assert_eq!(odd.raw_type, "Odd Tag#1");
}

/// Two pages, two `/StructParents` keys, and each page's ids resolved against
/// its own key rather than a document-wide counter.
#[test]
fn each_page_gets_its_own_parent_tree_key() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for word in ["one", "two"] {
        builder.add_page(300.0, 200.0, |page| {
            page.tagged(b"P", |page| {
                page.text(b"F1", 12.0, 20.0, 150.0, word);
            });
        });
    }

    let doc = authored("each page gets its own parent tree key", builder.finish());
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    for (index, expected) in ["one", "two"].iter().enumerate() {
        let index = index as u32;
        let page = doc.page(index).expect("the page");
        let structured = tree.text_for_page(index, &page.text());
        assert_eq!(structured.orphans, 0, "page {index}");
        assert_eq!(structured.plain_text().trim(), *expected);
    }
}

/// An untagged document is written exactly as it was before this feature: no
/// `/StructTreeRoot`, no `/MarkInfo`, no `/StructParents`.
///
/// A document that gains keys it does not use is a document whose bytes moved
/// for a feature it did not ask for, which is what the determinism hashes
/// exist to notice — and this says it here, where the reason is legible,
/// rather than only as a hash that did not change.
#[test]
fn an_untagged_document_gains_nothing() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.text(b"F1", 12.0, 20.0, 150.0, "plain");
    });
    let bytes = builder.finish();
    for key in [&b"StructTreeRoot"[..], b"MarkInfo", b"StructParents"] {
        assert!(
            !bytes.windows(key.len()).any(|window| window == key),
            "an untagged document names /{}",
            String::from_utf8_lossy(key)
        );
    }
    assert!(authored("an untagged document gains nothing", bytes)
        .structure()
        .is_none());
}

// ---- the general tagging API (`Tag`, `open_tag`, `close_tag`) --------------

use tinker_pdf::{StructElement, Tag};

/// Every element in the tree, depth-first.
fn elements(doc: &Document) -> Vec<StructElement> {
    doc.structure()
        .expect("a tree")
        .elements()
        .into_iter()
        .cloned()
        .collect()
}

/// The one element of a type, asserting there is exactly one.
fn only(doc: &Document, kind: &str) -> StructElement {
    let found: Vec<StructElement> = elements(doc)
        .into_iter()
        .filter(|element| element.standard_type == kind)
        .collect();
    assert_eq!(found.len(), 1, "{} elements of type {kind}", found.len());
    found.into_iter().next().expect("asserted above")
}

/// 14.9's four properties and `/T`, written by the builder and read back by
/// the reader as the text they were given.
///
/// Through both encodings a text string can take below 2.0 — PDFDocEncoding
/// for the ASCII ones and UTF-16BE for the ones that need it — and through
/// UTF-8 in a document declaring 2.0, which is 7.9.2.2's third form.
#[test]
fn the_accessibility_properties_are_written_and_read_back() {
    for (major, minor) in [(1u8, 7u8), (2, 0)] {
        let mut builder = DocumentBuilder::with_version(major, minor);
        builder.add_base_font(b"F1", b"Helvetica");
        builder.add_page(300.0, 200.0, |page| {
            page.tagged_with(
                &Tag::new(b"Figure")
                    .alt("Un chat endormi sur un tapis \u{2014} \u{263A}")
                    .title("Plate 1")
                    .lang("fr-CA"),
                |page| page.fill_rect(10.0, 10.0, 50.0, 50.0, 0.5),
            );
            page.tagged_with(
                &Tag::new(b"Span")
                    .actual_text("\u{FB01}sh")
                    .expansion("fish"),
                |page| page.text(b"F1", 12.0, 20.0, 150.0, "fish"),
            );
        });
        let doc = authored(
            "the accessibility properties are written and read back",
            builder.finish(),
        );

        let figure = only(&doc, "Figure");
        assert_eq!(
            figure.alt.as_deref(),
            Some("Un chat endormi sur un tapis \u{2014} \u{263A}"),
            "{major}.{minor}"
        );
        assert_eq!(figure.title.as_deref(), Some("Plate 1"));
        assert_eq!(figure.lang.as_deref(), Some("fr-CA"));
        assert_eq!(figure.actual_text, None, "nothing unstated is written");

        let span = only(&doc, "Span");
        assert_eq!(span.actual_text.as_deref(), Some("\u{FB01}sh"));
        assert_eq!(span.expansion.as_deref(), Some("fish"));
        assert_eq!(span.alt, None);

        // The join: `/ActualText` replaces the glyphs (14.9.4).
        let tree = doc.structure().expect("a tree");
        let structured = tree.text_for_page(0, &doc.page(0).expect("a page").text());
        assert!(
            structured.nodes.iter().any(|node| node.text == "\u{FB01}sh"
                && node.source == tinker_pdf::TextSource::ActualText),
            "{:?}",
            structured.nodes
        );
    }
}

/// **An element that draws nothing is kept when it says something.**
///
/// `an_element_that_draws_nothing_is_not_written` above is the other half and
/// still holds: an empty `Figure` that states nothing is dropped. One that
/// carries an `/Alt` is the case that wants keeping — a picture described in
/// words — and so is a table cell asked to be kept, whose absence would move
/// every cell after it one column left.
#[test]
fn an_empty_element_that_says_something_is_kept() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "only this");
        });
        page.tagged_with(&Tag::new(b"Figure").alt("an empty frame"), |_| {});
        page.tagged_with(&Tag::new(b"TD").keep_empty(), |_| {});
        page.tagged_with(&Tag::new(b"Div"), |_| {});
    });

    let doc = authored(
        "an empty element that says something is kept",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    let StructKid::Element(document) = &tree.kids[0] else {
        panic!("the root kid is an element");
    };
    let kinds: Vec<&str> = document
        .kids
        .iter()
        .filter_map(|kid| match kid {
            StructKid::Element(element) => Some(element.standard_type.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        ["P", "Figure", "TD"],
        "the bare empty Div is dropped"
    );
    let figure = only(&doc, "Figure");
    assert!(figure.kids.is_empty(), "an empty element claims nothing");
    assert_eq!(figure.page, None, "and so states no default page");
    assert_eq!(tree.content_count(), 1, "and writes no sequence");
}

/// `open_tag` and `close_tag` span **content-stream calls and pages**: a
/// paragraph opened on one page and closed on the next is one `/P`, whose
/// kids on its second page carry their own `/Pg`.
#[test]
fn an_element_opened_on_one_page_and_closed_on_the_next_is_one_element() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        assert!(page.open_tag(&Tag::new(b"Sect").title("Chapter")));
        page.tagged(b"H1", |page| page.text(b"F1", 18.0, 20.0, 170.0, "Title"));
        assert!(page.open_tag(&Tag::new(b"P").lang("en")));
        page.text(b"F1", 12.0, 20.0, 150.0, "begins here");
        page.text(b"F1", 12.0, 20.0, 130.0, "and goes on");
        // Left open: the page is pushed with the paragraph and the section
        // both unclosed.
    });
    builder.add_page(300.0, 200.0, |page| {
        page.text(b"F1", 12.0, 20.0, 170.0, "and ends here.");
        assert!(page.close_tag(), "the paragraph");
        page.tagged(b"P", |page| page.text(b"F1", 12.0, 20.0, 150.0, "Next."));
        assert!(page.close_tag(), "the section");
        assert!(!page.close_tag(), "nothing is left open");
    });

    let doc = authored(
        "an element opened on one page and closed on the next is one element",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);

    let section = only(&doc, "Sect");
    assert_eq!(section.title.as_deref(), Some("Chapter"));
    let paragraphs: Vec<StructElement> = elements(&doc)
        .into_iter()
        .filter(|element| element.standard_type == "P")
        .collect();
    assert_eq!(paragraphs.len(), 2, "the broken paragraph is one element");
    let broken = &paragraphs[0];
    assert_eq!(broken.lang.as_deref(), Some("en"), "stated once, kept once");
    let pages: Vec<Option<u32>> = broken
        .kids
        .iter()
        .filter_map(|kid| match kid {
            StructKid::Content { page, .. } => Some(*page),
            _ => None,
        })
        .collect();
    assert_eq!(pages, [Some(0), Some(1)], "one sequence on each page");

    for (index, expected) in [
        (0u32, "Title\nbegins hereand goes on"),
        (1, "and ends here.\nNext."),
    ] {
        let structured = tree.text_for_page(index, &doc.page(index).expect("a page").text());
        assert_eq!(structured.orphans, 0, "page {index}");
        assert_eq!(structured.unmarked, 0, "page {index}");
        assert_eq!(structured.plain_text().trim(), expected, "page {index}");
    }
}

/// A closure's element is the closure's to close: `close_tag` inside it
/// cannot reach it, and what the closure opens and leaves open is closed when
/// it returns.
#[test]
fn a_closure_closes_what_it_opened_and_nothing_outside_it() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"Div", |page| {
            assert!(!page.close_tag(), "the Div is the closure's");
            assert!(page.open_tag(&Tag::new(b"P")));
            page.text(b"F1", 12.0, 20.0, 150.0, "inside");
            // The P is left open, and the closure closes it.
        });
        page.text(b"F1", 12.0, 20.0, 120.0, "outside");
    });

    let doc = authored(
        "a closure closes what it opened and nothing outside it",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    let div = only(&doc, "Div");
    assert!(
        matches!(&div.kids[..], [StructKid::Element(p)] if p.standard_type == "P"),
        "{:?}",
        div.kids
    );
    let structured = tree.text_for_page(0, &doc.page(0).expect("a page").text());
    assert_eq!(structured.plain_text().trim(), "inside");
    assert_eq!(
        structured.unmarked, 7,
        "`outside` is drawn after both closed"
    );
}

/// Past the depth the reader walks, `open_tag` opens nothing and its
/// `close_tag` closes nothing — and the elements below are still closed by
/// their own calls, in order.
///
/// The depth is one less than the reader's cap because the writer puts every
/// page's elements under one `/Document`. This test is what found that the
/// writer's cap used to be the reader's own: an element nested exactly that
/// deep was written and its text came back orphaned under a `DepthCapped`
/// warning — the one thing the cap existed to prevent.
#[test]
fn opens_past_the_depth_cap_are_refused_and_still_paired() {
    let depth = tinker_pdf_cos::limits::MAX_NEST_DEPTH as usize - 1;
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        for _ in 0..depth {
            assert!(page.open_tag(&Tag::new(b"Div")));
        }
        assert!(!page.open_tag(&Tag::new(b"Span")), "past the cap");
        assert!(!page.open_tag(&Tag::new(b"Span")), "still past it");
        page.text(b"F1", 12.0, 20.0, 150.0, "deep");
        assert!(page.close_tag(), "the second refused open");
        assert!(page.close_tag(), "the first");
        for _ in 0..depth {
            assert!(page.close_tag(), "a Div");
        }
        assert!(!page.close_tag());
    });
    let doc = authored(
        "opens past the depth cap are refused and still paired",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    assert_eq!(tree.element_count(), depth + 1, "the Divs and the Document");
    let structured = tree.text_for_page(0, &doc.page(0).expect("a page").text());
    assert_eq!(structured.plain_text().trim(), "deep");
}

/// The catalog's `/Lang` (14.9.2): the language of everything no element
/// states one for.
#[test]
fn the_documents_language_is_written_on_the_catalog() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.set_language("en-GB");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"P", |page| page.text(b"F1", 12.0, 20.0, 150.0, "colour"));
    });
    let doc = authored(
        "the documents language is written on the catalog",
        builder.finish(),
    );
    let cos = doc.cos();
    let catalog = cos.catalog().expect("a catalog");
    let lang = cos.resolve_key(&catalog, cos.intern(b"Lang"));
    let text = lang
        .as_string()
        .map(|s| tinker_pdf_cos::decode_text_string(&s.bytes));
    assert_eq!(text.as_deref(), Some("en-GB"));
}

// ---- `/Link` with its `/OBJR` (14.7.4.3, 14.8.4.4.2) -----------------------

use tinker_pdf::{ObjRef, Target};

/// The structure tree root's `/ParentTree`, as key to value.
fn parent_tree(doc: &Document) -> Vec<(i64, tinker_pdf::Object)> {
    let cos = doc.cos();
    let catalog = cos.catalog().expect("a catalog");
    let root = cos.resolve_key(&catalog, cos.intern(b"StructTreeRoot"));
    let root = root.as_dict().expect("a structure tree root");
    let tree = root
        .get_ref(cos.intern(b"ParentTree"))
        .expect("an indirect parent tree");
    tinker_pdf_cos::number_tree(cos, tree)
}

/// A page's annotations, by reference, each with its `/StructParent`.
fn annotations(doc: &Document, page: u32) -> Vec<(ObjRef, Option<i64>)> {
    let cos = doc.cos();
    let pages = tinker_pdf_cos::pages::collect(cos);
    let page = pages
        .iter()
        .find(|candidate| candidate.index == page)
        .expect("the page");
    let object = cos.get(page.reference).expect("the page object");
    let dict = object.as_dict().expect("a dictionary");
    let annots = cos.resolve_key(dict, cos.intern(b"Annots"));
    let Some(annots) = annots.as_array() else {
        return Vec::new();
    };
    annots
        .iter()
        .map(|entry| {
            let reference = entry.as_objref().expect("an indirect annotation");
            let annotation = cos.resolve(entry);
            let key = annotation
                .as_dict()
                .and_then(|dict| cos.resolve_key(dict, cos.intern(b"StructParent")).as_int());
            (reference, key)
        })
        .collect()
}

/// The object references among an element's kids.
fn objects(element: &StructElement) -> Vec<ObjRef> {
    element
        .kids
        .iter()
        .filter_map(|kid| match kid {
            StructKid::Object(reference) => Some(*reference),
            _ => None,
        })
        .collect()
}

/// **A `/Link` element holds its annotation, and the annotation names the
/// element back.** 14.8.4.4.2's shape: the text the link encloses, and an
/// `/OBJR` to the annotation that makes it go somewhere; 14.7.4.4's other
/// half: the annotation's `/StructParent` is a `/ParentTree` key whose value
/// is that element — a reference, not an array, because an annotation is a
/// content item in its own right.
#[test]
fn a_link_element_holds_its_annotation_and_the_annotation_names_it_back() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "See ");
            page.tagged(b"Link", |page| {
                page.text(b"F1", 12.0, 50.0, 150.0, "the site");
                assert!(page.link(
                    50.0,
                    145.0,
                    100.0,
                    160.0,
                    &Target::Uri("https://example.org/".into())
                ));
            });
        });
        // Outside every element: written as it always was, in no structure.
        assert!(page.link(
            0.0,
            0.0,
            10.0,
            10.0,
            &Target::Uri("https://example.org/b".into())
        ));
    });

    let doc = authored(
        "a link element holds its annotation and the annotation names it back",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);

    let link = only(&doc, "Link");
    let held = objects(&link);
    let annots = annotations(&doc, 0);
    assert_eq!(annots.len(), 2, "both annotations are written");
    assert_eq!(held, [annots[0].0], "the Link holds the first and only it");
    assert_eq!(annots[1].1, None, "the untagged one has no /StructParent");
    let key = annots[0].1.expect("the held one has a /StructParent");
    assert_eq!(key, 1, "after the one page's key");

    let entry = parent_tree(&doc)
        .into_iter()
        .find(|(k, _)| *k == key)
        .expect("a /ParentTree entry under the annotation's key");
    assert_eq!(
        entry.1.as_objref(),
        link.reference,
        "the entry is a reference to the Link element itself"
    );

    // The join is untouched by the annotation: the text still reads in order.
    let structured = tree.text_for_page(0, &doc.page(0).expect("a page").text());
    assert_eq!(structured.orphans, 0);
    assert_eq!(structured.plain_text().trim(), "See \nthe site");
    assert!(structured.warnings.is_empty(), "{:?}", structured.warnings);
}

/// `link_for` attaches an annotation to the element its key names, drawn
/// before or after, on any page — and a link broken across a page break is
/// one `/Link` holding both annotations, each `/OBJR` naming its own page.
#[test]
fn a_keyed_link_holds_its_annotations_on_both_pages() {
    let uri = Target::Uri("https://example.org/".into());
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for (at, word) in ["across", "pages"].iter().enumerate() {
        let uri = uri.clone();
        builder.add_page(300.0, 200.0, move |page| {
            // Before the element is drawn on the first page, after on the
            // second: the key, not the call order, decides.
            if at == 0 {
                assert!(page.link_for(7, 20.0, 145.0, 80.0, 160.0, &uri));
            }
            page.tagged_keyed(b"Link", 7, at as u64, |page| {
                page.text(b"F1", 12.0, 20.0, 150.0, word);
            });
            if at == 1 {
                assert!(page.link_for(7, 20.0, 145.0, 80.0, 160.0, &uri));
                assert!(page.link_for(99, 0.0, 0.0, 5.0, 5.0, &uri), "no element");
            }
        });
    }
    let doc = authored(
        "a keyed link holds its annotations on both pages",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    let link = only(&doc, "Link");
    let first = annotations(&doc, 0);
    let second = annotations(&doc, 1);
    assert_eq!(objects(&link), [first[0].0, second[0].0]);
    assert_eq!(second[1].1, None, "a key naming no element: no structure");
    for (key, _) in [first[0], second[0]].map(|(_, key)| (key.expect("a key"), ())) {
        let (_, value) = parent_tree(&doc)
            .into_iter()
            .find(|(k, _)| *k == key)
            .expect("an entry");
        assert_eq!(value.as_objref(), link.reference);
    }
}

/// A `/Link` with no text of its own — a link over a picture drawn
/// elsewhere — is an element holding only its `/OBJR`: kept, with no
/// marked-content id claimed, and its `/OBJR` carrying the `/Pg` the element
/// has no content to lend it.
///
/// This is the case that found `close_marked` taking back the wrong kid: the
/// element's opening sequence was empty when it closed, and the take-back
/// removed the last kid — which was the annotation's — leaving the element
/// claiming an id the page no longer had.
#[test]
fn a_link_with_no_text_still_holds_its_annotation() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"P", |page| page.text(b"F1", 12.0, 20.0, 150.0, "text"));
        page.tagged(b"Link", |page| {
            assert!(page.link(
                0.0,
                0.0,
                10.0,
                10.0,
                &Target::Uri("https://example.org/".into())
            ));
        });
    });
    let doc = authored(
        "a link with no text still holds its annotation",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    let link = only(&doc, "Link");
    assert_eq!(objects(&link), [annotations(&doc, 0)[0].0]);
    assert_eq!(link.kids.len(), 1, "the annotation and nothing else");
    assert_eq!(tree.content_count(), 1, "only the paragraph's sequence");
    let structured = tree.text_for_page(0, &doc.page(0).expect("a page").text());
    assert_eq!(structured.orphans, 0);
    assert!(structured.warnings.is_empty(), "{:?}", structured.warnings);
}

/// An annotation `finish` does not write — a link naming a destination that
/// never arrives — leaves no `/OBJR`, takes no key, and the element that held
/// it keeps its text.
#[test]
fn a_link_that_is_not_written_leaves_no_object_reference() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"Link", |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "nowhere");
            assert!(page.link(
                20.0,
                145.0,
                80.0,
                160.0,
                &Target::Named(b"never-registered".to_vec())
            ));
        });
    });
    let doc = authored(
        "a link that is not written leaves no object reference",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    assert_eq!(tree.object_count(), 0);
    assert!(annotations(&doc, 0).is_empty());
    assert_eq!(
        parent_tree(&doc).len(),
        1,
        "the page's key and nothing else"
    );
    assert_eq!(only(&doc, "Link").kids.len(), 1, "its text");
}

// ---- table attributes and identifiers (14.8.5.7, 14.7.2) -------------------

use tinker_pdf::{TableAttributes, TableScope};

fn table_attributes(edit: impl FnOnce(&mut TableAttributes)) -> TableAttributes {
    let mut attributes = TableAttributes::default();
    edit(&mut attributes);
    attributes
}

/// A small table: a summary on the table, two column headers with
/// identifiers and a scope, and data cells naming their headers.
fn a_table(builder: &mut DocumentBuilder) {
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        let summary = table_attributes(|t| t.summary = Some("Prices by year".into()));
        page.tagged_with(&Tag::new(b"Table").table(summary), |page| {
            page.tagged(b"TR", |page| {
                for (x, (id, text)) in [(&b"year"[..], "Year"), (b"price", "Price")]
                    .into_iter()
                    .enumerate()
                {
                    let scope = table_attributes(|t| t.scope = Some(TableScope::Column));
                    page.tagged_with(&Tag::new(b"TH").id(id).table(scope), |page| {
                        page.text(b"F1", 12.0, 20.0 + 100.0 * x as f64, 170.0, text);
                    });
                }
            });
            page.tagged(b"TR", |page| {
                for (x, (header, text)) in [(&b"year"[..], "2026"), (b"price", "12")]
                    .into_iter()
                    .enumerate()
                {
                    let headers = table_attributes(|t| {
                        t.headers = vec![header.to_vec()];
                        t.row_span = Some(1);
                        t.col_span = Some(if x == 1 { 2 } else { 0 });
                    });
                    page.tagged_with(&Tag::new(b"TD").table(headers), |page| {
                        page.text(b"F1", 12.0, 20.0 + 100.0 * x as f64, 150.0, text);
                    });
                }
            });
        });
    });
}

/// Table 349's attributes and the identifiers `/Headers` names, written and
/// read back: every data cell's headers resolve, through the identifiers, to
/// the header cells that head it.
#[test]
fn table_attributes_are_written_and_each_header_resolves() {
    let mut builder = DocumentBuilder::new();
    a_table(&mut builder);
    assert!(builder.duplicate_element_ids().is_empty());
    let doc = authored(
        "table attributes are written and each header resolves",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);

    let table = only(&doc, "Table");
    assert_eq!(
        table.table.as_ref().and_then(|t| t.summary.as_deref()),
        Some("Prices by year")
    );
    let headers: Vec<StructElement> = elements(&doc)
        .into_iter()
        .filter(|element| element.standard_type == "TH")
        .collect();
    assert_eq!(headers.len(), 2);
    for header in &headers {
        assert_eq!(
            header.table.as_ref().and_then(|t| t.scope),
            Some(TableScope::Column)
        );
    }
    let cells: Vec<StructElement> = elements(&doc)
        .into_iter()
        .filter(|element| element.standard_type == "TD")
        .collect();
    let resolved: Vec<String> = cells
        .iter()
        .map(|cell| {
            let attributes = cell.table.as_ref().expect("a TD's attributes");
            assert_eq!(attributes.headers.len(), 1);
            let header = tree
                .element_by_id(&attributes.headers[0])
                .expect("the header resolves");
            header.raw_type.clone()
                + ":"
                + &String::from_utf8_lossy(header.id.as_deref().unwrap_or_default())
        })
        .collect();
    assert_eq!(resolved, ["TH:year", "TH:price"]);
    assert_eq!(
        cells[0].table.as_ref().and_then(|t| t.col_span),
        None,
        "a zero span is not written"
    );
    assert_eq!(cells[1].table.as_ref().and_then(|t| t.col_span), Some(2));
    assert_eq!(cells[1].table.as_ref().and_then(|t| t.row_span), Some(1));

    // The `/IDTree` 14.7.2 Table 322 requires once any element has an `/ID`.
    let cos = doc.cos();
    let catalog = cos.catalog().expect("a catalog");
    let root = cos.resolve_key(&catalog, cos.intern(b"StructTreeRoot"));
    let root = root.as_dict().expect("a root");
    let id_tree = root.get_ref(cos.intern(b"IDTree")).expect("an /IDTree");
    let keys: Vec<Vec<u8>> = tinker_pdf_cos::trees::name_tree(cos, id_tree)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(keys, [b"price".to_vec(), b"year".to_vec()]);
}

/// The Layout owner's `/WritingMode` (ISO 32000-2 §14.8.5.4.2) is an
/// attribute object of its own: alone in a paragraph's `/A`, and beside a
/// header cell's Table attributes in an array, which still read back as
/// the cell's. The halves of a keyed element take the one either states.
#[test]
fn a_writing_mode_is_written_alone_and_beside_table_attributes() {
    use tinker_pdf::LayoutWritingMode;
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for at in 0..2u64 {
        builder.add_page(300.0, 200.0, |page| {
            let paragraph = Tag::new(b"P").keyed(1, 0);
            let paragraph = match at {
                0 => paragraph,
                _ => paragraph.writing_mode(LayoutWritingMode::RlTb),
            };
            page.tagged_with(&paragraph, |page| {
                page.text(b"F1", 12.0, 20.0, 170.0, "halves");
            });
            if at == 0 {
                let scope = table_attributes(|t| t.scope = Some(TableScope::Row));
                let cell = Tag::new(b"TH")
                    .table(scope)
                    .writing_mode(LayoutWritingMode::LrTb);
                page.tagged_with(&Tag::new(b"Table"), |page| {
                    page.tagged(b"TR", |page| {
                        page.tagged_with(&cell, |page| {
                            page.text(b"F1", 12.0, 20.0, 150.0, "cell");
                        });
                    });
                });
            }
        });
    }
    let doc = authored(
        "a writing mode is written alone and beside table attributes",
        builder.finish(),
    );
    let header = only(&doc, "TH");
    assert_eq!(
        header.table.as_ref().and_then(|t| t.scope),
        Some(TableScope::Row)
    );
    let cos = doc.cos();
    let owners = |element: &StructElement| -> Vec<String> {
        let dict = cos
            .get(element.reference.expect("indirect"))
            .expect("loads");
        let value = cos.resolve_key(dict.as_dict().expect("a dictionary"), cos.intern(b"A"));
        let objects: Vec<_> = match value.as_array() {
            Some(items) => items.iter().map(|item| cos.resolve(item)).collect(),
            None => vec![value.clone()],
        };
        let name = |object: &tinker_pdf::Object| {
            object
                .as_name()
                .and_then(|name| cos.name_bytes(name))
                .map(|name| String::from_utf8_lossy(&name).into_owned())
                .unwrap_or_default()
        };
        objects
            .iter()
            .filter_map(|object| object.as_dict())
            .map(|attributes| {
                let owner = name(&cos.resolve_key(attributes, cos.intern(b"O")));
                let mode = name(&cos.resolve_key(attributes, cos.intern(b"WritingMode")));
                format!("{owner}{mode}")
            })
            .collect()
    };
    assert_eq!(owners(&header), ["Table", "LayoutLrTb"]);
    assert_eq!(owners(&only(&doc, "P")), ["LayoutRlTb"]);
}

/// A list's numbering (14.8.5.5) and an item's own number are written each
/// under its owner and read back as they were given, and neither keeps an
/// element that drew nothing.
#[test]
fn a_list_s_numbering_is_written_and_read_back() {
    use tinker_pdf::{ListAttributes, ListNumbering};
    let stated = |edit: &dyn Fn(&mut ListAttributes)| {
        let mut attributes = ListAttributes::default();
        edit(&mut attributes);
        attributes
    };
    for numbering in ListNumbering::ALL {
        let list = stated(&|list| {
            list.numbering = Some(numbering);
            list.start = numbering.is_ordered().then_some(-3);
        });
        let item = stated(&|item| item.value = Some(12));
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        builder.add_page(300.0, 200.0, |page| {
            page.tagged_with(&Tag::new(b"L").list(list), |page| {
                page.tagged(b"LI", |page| {
                    page.text(b"F1", 12.0, 20.0, 170.0, "one");
                });
                page.tagged_with(&Tag::new(b"LI").list(item), |page| {
                    page.text(b"F1", 12.0, 20.0, 150.0, "two");
                });
            });
            page.tagged_with(&Tag::new(b"L").list(list), |_| {});
        });
        let doc = authored(
            "a list's numbering is written and read back",
            builder.finish(),
        );
        assert_eq!(only(&doc, "L").list, Some(list), "{numbering:?}");
        let items: Vec<Option<ListAttributes>> = elements(&doc)
            .into_iter()
            .filter(|element| element.standard_type == "LI")
            .map(|element| element.list)
            .collect();
        assert_eq!(items, [None, Some(item)]);
        assert_eq!(ListNumbering::from_name(numbering.name()), Some(numbering));
    }
}

/// A stated span (14.9.4) is no structure element: begun inside one element
/// and ended inside another, it closes the sequence open at each end and
/// continues it inside and after, so each element keeps what is drawn in it
/// in sequences of its own and the span holds them whole; a reader reads
/// the span's text in place of its glyphs, each character on the glyph of
/// its own element. Refused inside an optional-content scope, whose
/// sequence it does not close, and ended where the page is pushed with one
/// still open.
#[test]
fn a_stated_span_holds_whole_sequences_of_the_elements_drawn_in_it() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    let layer = builder.add_layer("Notes", true).expect("a layer");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 170.0, "before");
            assert!(page.begin_stated("two one"));
            page.text(b"F1", 12.0, 20.0, 150.0, "two ");
            page.tagged(b"Span", |page| {
                page.text(b"F1", 12.0, 60.0, 150.0, "one");
                assert!(page.end_stated());
            });
            page.text(b"F1", 12.0, 20.0, 130.0, "after");
        });
        page.tagged(b"P", |page| {
            assert!(page.optional(layer, |page| {
                assert!(!page.begin_stated("refused"));
                page.text(b"F1", 12.0, 20.0, 110.0, "noted");
                assert!(!page.end_stated());
            }));
        });
    });
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"P", |page| {
            assert!(page.begin_stated("left open"));
            page.text(b"F1", 12.0, 20.0, 170.0, "nepo tfel");
        });
    });
    let doc = authored(
        "a stated span holds whole sequences of the elements drawn in it",
        builder.finish(),
    );
    let first = doc.page(0).expect("a page").text();
    assert_eq!(first.stated, ["two one"]);
    assert_eq!(first.plain_text(), "before\ntwo one\nafter\nnoted\n");
    let tree = doc.structure().expect("a tree");
    let structured = tree.text_for_page(0, &first);
    let texts: Vec<(&str, &str)> = structured
        .nodes
        .iter()
        .map(|node| (node.standard_type.as_str(), node.text.trim()))
        .collect();
    assert!(texts.contains(&("Span", "one")), "{texts:?}");
    assert_eq!(structured.unmarked, 0, "nothing drawn outside a sequence");
    let second = doc.page(1).expect("a page").text();
    assert_eq!(second.plain_text(), "left open\n");
}

/// An identifier is one element's. The first in reading order keeps it, a
/// later one is written without it, and `duplicate_element_ids` says so
/// before the document is finished — while the two halves of one keyed
/// element are one element and are not a duplicate.
#[test]
fn an_identifier_given_twice_is_kept_by_the_first_element_and_reported() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for at in 0..2u64 {
        builder.add_page(300.0, 200.0, |page| {
            page.tagged_with(&Tag::new(b"P").id(b"twice"), |page| {
                page.text(b"F1", 12.0, 20.0, 150.0, "anonymous");
            });
            page.tagged_with(&Tag::new(b"Sect").keyed(5, at).id(b"halves"), |page| {
                page.text(b"F1", 12.0, 20.0, 130.0, "keyed");
            });
        });
    }
    assert_eq!(builder.duplicate_element_ids(), [b"twice".to_vec()]);
    let doc = authored(
        "an identifier given twice is kept by the first element and reported",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    let paragraphs: Vec<Option<Vec<u8>>> = elements(&doc)
        .into_iter()
        .filter(|element| element.standard_type == "P")
        .map(|element| element.id)
        .collect();
    assert_eq!(paragraphs, [Some(b"twice".to_vec()), None]);
    let first = tree.element_by_id(b"twice").expect("found");
    assert_eq!(first.page, Some(0));
    assert_eq!(only(&doc, "Sect").id.as_deref(), Some(&b"halves"[..]));
}

/// A value Table 349 does not define is read as absent and **named**: the
/// element and its other attributes are read as usual.
#[test]
fn a_table_attribute_outside_table_349_is_ignored_by_name() {
    let mut builder = DocumentBuilder::new();
    a_table(&mut builder);
    let mut bytes = builder.finish();
    authored("a table, before its attributes are damaged", &bytes);
    // Equal-length rewrites, so every offset in the cross-reference table
    // still holds: a scope that is not a scope, and a span of zero — damage
    // the strict validator has no rule for, so none is expected of it.
    for (from, to) in [
        (&b"/Scope /Column"[..], &b"/Scope /Colum2"[..]),
        (b"/ColSpan 2", b"/ColSpan 0"),
    ] {
        let at = bytes
            .windows(from.len())
            .position(|window| window == from)
            .expect("the attribute is in the file");
        bytes[at..at + from.len()].copy_from_slice(to);
    }
    let doc = expecting("a table attribute outside Table 349", bytes, &[]);
    let tree = doc.structure().expect("a tree");
    let ignored: Vec<String> = tree
        .warnings
        .iter()
        .filter_map(|warning| match warning {
            tinker_pdf::StructureWarning::AttributeIgnored {
                owner,
                key,
                element,
            } => {
                assert!(element.is_some(), "named by its element");
                Some(format!("{owner}/{key}"))
            }
            _ => None,
        })
        .collect();
    assert_eq!(ignored, ["Table/Scope", "Table/ColSpan"]);
    let headers: Vec<Option<TableScope>> = elements(&doc)
        .into_iter()
        .filter(|element| element.standard_type == "TH")
        .map(|element| element.table.and_then(|t| t.scope))
        .collect();
    assert_eq!(headers, [None, Some(TableScope::Column)]);
}

/// `continue_at` splits an element's content so that something drawn
/// elsewhere — before it, in painting order — reads between two of its runs.
#[test]
fn continue_at_lets_an_element_drawn_elsewhere_read_in_the_middle() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        // The picture first, as a painter draws it, keyed into the paragraph
        // and positioned between the paragraph's two runs (orders 10 and 20).
        page.tagged_with(&Tag::new(b"P").keyed(1, 10), |page| {
            page.tagged_with(&Tag::new(b"Figure").keyed(2, 15).alt("x"), |page| {
                page.fill_rect(10.0, 10.0, 5.0, 5.0, 0.0);
            });
        });
        page.tagged_with(&Tag::new(b"P").keyed(1, 10), |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "before");
            assert!(page.continue_at(20));
            page.text(b"F1", 12.0, 20.0, 130.0, "after");
        });
        assert!(!page.continue_at(30), "no element is open");
    });
    let doc = authored(
        "continue at lets an element drawn elsewhere read in the middle",
        builder.finish(),
    );
    let paragraph = only(&doc, "P");
    let shape: Vec<&str> = paragraph
        .kids
        .iter()
        .map(|kid| match kid {
            StructKid::Element(child) => child.standard_type.as_str(),
            _ => "text",
        })
        .collect();
    assert_eq!(shape, ["text", "Figure", "text"]);
}

// ---- `/RoleMap` (14.7.3) ---------------------------------------------------

/// A custom type is written as itself and read as the type it maps to — both
/// names kept, which is the reader's `raw_type`/`standard_type` pair — and a
/// mapping may go through another custom type (ISO 14289-1 7.1).
#[test]
fn a_custom_type_is_written_as_itself_and_read_through_the_role_map() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    assert!(builder.map_role(b"Chapitre", b"Sect"));
    assert!(builder.map_role(b"aside", b"sidebar"));
    assert!(builder.map_role(b"sidebar", b"Note"));
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"Chapitre", |page| {
            page.tagged(b"aside", |page| page.text(b"F1", 12.0, 20.0, 150.0, "x"));
        });
    });
    let doc = authored(
        "a custom type is written as itself and read through the role map",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    let chapter = only(&doc, "Sect");
    assert_eq!(chapter.raw_type, "Chapitre");
    let aside = only(&doc, "Note");
    assert_eq!(aside.raw_type, "aside", "two hops, both followed");
}

/// What `map_role` refuses, each for the reason a reader could not use it.
#[test]
fn a_role_map_entry_a_reader_could_not_use_is_refused() {
    let mut builder = DocumentBuilder::new();
    // ISO 14289-1 7.1: standard tags shall not be remapped.
    assert!(!builder.map_role(b"P", b"Div"));
    assert!(!builder.map_role(b"Figure", b"Span"));
    assert!(!builder.map_role(b"", b"P"), "an empty name");
    assert!(!builder.map_role(b"x", b""), "an empty target");
    assert!(!builder.map_role(b"x", b"x"), "a name mapped to itself");
    assert!(builder.map_role(b"a", b"b"));
    assert!(builder.map_role(b"b", b"c"));
    assert!(!builder.map_role(b"c", b"a"), "a loop through two entries");
    assert!(
        !builder.map_role(b"a", b"Span"),
        "the first statement stands"
    );
    assert!(builder.map_role(b"a", b"b"), "and restating it is accepted");
    assert!(
        builder.map_role(b"c", b"P"),
        "the chain ends at a standard type"
    );

    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"a", |page| page.text(b"F1", 12.0, 20.0, 150.0, "x"));
    });
    let doc = authored(
        "a role map entry a reader could not use is refused",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "no loop reached the file");
    assert_eq!(only(&doc, "P").raw_type, "a");
}

/// A role map is part of a structure tree, and a document without one gains
/// no `/RoleMap` however many mappings were registered.
#[test]
fn a_role_map_without_a_tree_is_not_written() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    assert!(builder.map_role(b"Chapitre", b"Sect"));
    builder.add_page(300.0, 200.0, |page| {
        page.text(b"F1", 12.0, 20.0, 150.0, "plain");
    });
    let bytes = builder.finish();
    authored("a role map without a tree is not written", &bytes);
    assert!(!bytes.windows(7).any(|window| window == b"RoleMap"));
}

/// The shape check the `lang` documentation sends a caller to.
#[test]
fn a_language_tag_has_the_shape_bcp_47_gives_one() {
    for good in ["en", "fr-CA", "zh-Hant-TW", "x-klingon", "ru-petr1708", ""] {
        assert!(tinker_pdf::is_language_tag(good), "{good:?}");
    }
    for bad in [
        "e n",
        "en-",
        "-en",
        "1en",
        "toolongtag",
        "en-toolongsub",
        "\u{430}\u{43D}",
    ] {
        assert!(!tinker_pdf::is_language_tag(bad), "{bad:?}");
    }
}

// ---- PDF 2.0 structure namespaces (ISO 32000-2 14.7.4, 14.8.6) ------------

use tinker_pdf::{
    DeveloperExtension, PdfUaCoverage, StructureWarning, MATHML_NAMESPACE, PDF_1_7_NAMESPACE,
    PDF_2_0_NAMESPACE,
};
#[cfg(feature = "html")]
use tinker_pdf::{FromHtml, PageBox};

/// The one element whose type, as written, is `raw`.
fn written_as(doc: &Document, raw: &str) -> StructElement {
    let found: Vec<StructElement> = elements(doc)
        .into_iter()
        .filter(|element| element.raw_type == raw)
        .collect();
    assert_eq!(found.len(), 1, "{} elements written as {raw}", found.len());
    found.into_iter().next().expect("asserted above")
}

/// An element in a namespace of the caller's own is written as itself with
/// `/NS`, and read through that namespace's `/RoleMapNS` into the namespace
/// each `[type ns]` pair names — across two namespaces when the map goes
/// through one, and into PDF 2.0's own when that is where it ends. An element
/// naming no namespace is read in the default one, ISO 32000-2 14.8.6.1.
#[test]
fn a_namespaced_element_is_read_through_its_namespaces_role_map() {
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    let book = builder.add_namespace("urn:example:book").expect("2.0");
    let other = builder.add_namespace("urn:example:other").expect("2.0");
    let pdf17 = builder.add_namespace(PDF_1_7_NAMESPACE).expect("2.0");
    let pdf20 = builder.add_namespace(PDF_2_0_NAMESPACE).expect("2.0");
    assert!(builder.map_role_in(book, b"section", b"Sect", pdf17));
    assert!(builder.map_role_in(book, b"box", b"Aside", pdf20));
    assert!(builder.map_role_in(book, b"chapter", b"kapitel", other));
    assert!(builder.map_role_in(other, b"kapitel", b"Part", pdf17));
    builder.add_page(300.0, 200.0, |page| {
        page.tagged_with(&Tag::new(b"chapter").namespace(book), |page| {
            page.tagged_with(&Tag::new(b"section").namespace(book), |page| {
                page.tagged_with(&Tag::new(b"box").namespace(book), |page| {
                    page.text(b"F1", 12.0, 20.0, 150.0, "boxed");
                });
                page.tagged(b"P", |page| page.text(b"F1", 12.0, 20.0, 120.0, "plain"));
                // Unmapped in its namespace: read as itself, in it.
                page.tagged_with(&Tag::new(b"aside").namespace(book), |page| {
                    page.text(b"F1", 12.0, 20.0, 90.0, "aside");
                });
            });
        });
    });
    let doc = authored(
        "a namespaced element is read through its namespaces role map",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    assert_eq!(
        tree.namespaces,
        [
            "urn:example:book",
            "urn:example:other",
            PDF_1_7_NAMESPACE,
            PDF_2_0_NAMESPACE
        ],
        "every namespace registered, in the order registered"
    );

    let book_uri = Some("urn:example:book".to_string());
    let section = written_as(&doc, "section");
    assert_eq!(section.namespace, book_uri);
    assert_eq!(section.standard_type, "Sect");
    assert_eq!(
        section.standard_namespace.as_deref(),
        Some(PDF_1_7_NAMESPACE)
    );

    let boxed = written_as(&doc, "box");
    assert_eq!(boxed.namespace, book_uri);
    assert_eq!(boxed.standard_type, "Aside", "a PDF 2.0 type");
    assert_eq!(boxed.standard_namespace.as_deref(), Some(PDF_2_0_NAMESPACE));

    let chapter = written_as(&doc, "chapter");
    assert_eq!(
        chapter.standard_type, "Part",
        "two hops, through urn:example:other"
    );
    assert_eq!(
        chapter.standard_namespace.as_deref(),
        Some(PDF_1_7_NAMESPACE)
    );

    let aside = written_as(&doc, "aside");
    assert_eq!(aside.standard_type, "aside");
    assert_eq!(
        aside.standard_namespace, book_uri,
        "unmapped, still in its own"
    );

    let paragraph = written_as(&doc, "P");
    assert_eq!(paragraph.namespace, None, "no /NS written");
    assert_eq!(
        paragraph.standard_namespace.as_deref(),
        Some(PDF_1_7_NAMESPACE)
    );

    let page = doc.page(0).expect("one page");
    assert_eq!(
        tree.text_for_page(0, &page.text()).plain_text().trim(),
        "boxed\nplain\naside",
        "a namespace changes no reading order"
    );
}

/// ISO/TS 32005's namespace inclusion from a caller's own drawing: a formula
/// tagged as MathML, `math` enclosed by a `/Formula` (ISO 32000-2 14.8.6.3),
/// each element in the namespace with the attributes the namespace defines
/// for it. What was tagged reads back element by element, and the document
/// declares the extension.
#[test]
fn a_tagged_formula_carries_its_mathml_and_declares_the_extension() {
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    let mathml = builder.add_namespace(MATHML_NAMESPACE).expect("2.0");
    let element = |name: &[u8]| Tag::new(name).namespace(mathml);
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"P", |page| page.text(b"F1", 12.0, 20.0, 170.0, "Then"));
        page.tagged_with(&Tag::new(b"Formula").alt("x squared, over 2"), |page| {
            let math = element(b"math")
                .namespace_attribute("display", "inline")
                .namespace_attribute("intent", "power($x,2)/2")
                .namespace_attribute("display", "block");
            page.tagged_with(&math, |page| {
                page.tagged_with(&element(b"mfrac"), |page| {
                    page.tagged_with(&element(b"msup"), |page| {
                        page.tagged_with(
                            &element(b"mi").namespace_attribute("mathvariant", "normal"),
                            |page| page.text(b"F1", 12.0, 20.0, 150.0, "x"),
                        );
                        page.tagged_with(&element(b"mn"), |page| {
                            page.text(b"F1", 8.0, 27.0, 156.0, "2");
                        });
                    });
                    page.tagged_with(&element(b"mn"), |page| {
                        page.text(b"F1", 12.0, 20.0, 130.0, "2");
                    });
                });
                page.tagged_with(
                    &element(b"mspace")
                        .namespace_attribute("width", "1em")
                        .keep_empty(),
                    |_| {},
                );
            });
        });
    });
    let doc = authored("a caller's formula tagged as MathML", builder.finish());
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);

    let formulas = mathml_support::formulas(&doc);
    assert_eq!(formulas.len(), 1);
    assert_eq!(formulas[0].alt.as_deref(), Some("x squared, over 2"));
    assert_eq!(
        formulas[0].namespace, None,
        "a standard type, in no namespace"
    );
    assert_eq!(
        mathml_support::markup(&doc, &formulas[0]),
        "<math display=\"block\" intent=\"power($x,2)/2\"><mfrac><msup>\
         <mi mathvariant=\"normal\">x</mi><mn>2</mn></msup><mn>2</mn></mfrac>\
         <mspace width=\"1em\"/></math>"
    );
    let mi = written_as(&doc, "mi");
    assert_eq!(mi.namespace.as_deref(), Some(MATHML_NAMESPACE));
    assert_eq!(
        mi.namespace_attributes[0].get("mathvariant"),
        Some("normal")
    );
    assert_eq!(mi.namespace_attributes[0].get("display"), None);
    assert_eq!(
        written_as(&doc, "msup").namespace_attributes,
        [],
        "one stating nothing has no attribute object"
    );

    assert_eq!(
        doc.extensions(),
        [DeveloperExtension::namespace_inclusion()],
        "declared because an element is MathML's"
    );
    assert_eq!(
        DeveloperExtension::namespace_inclusion(),
        DeveloperExtension::new("ISO_", (2, 0), 32_005)
            .with_revision(":2023")
            .with_url("https://www.iso.org/standard/45878.html")
    );
}

/// A namespace registered and unused is no inclusion, and an attribute with
/// no namespace to own it is not written.
#[test]
fn a_document_with_no_mathml_element_declares_no_extension() {
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_namespace(MATHML_NAMESPACE).expect("2.0");
    let own = builder.add_namespace("urn:example:book").expect("2.0");
    let foreign = DocumentBuilder::with_version(2, 0)
        .add_namespace(MATHML_NAMESPACE)
        .expect("2.0");
    builder.add_page(300.0, 200.0, |page| {
        for tag in [
            Tag::new(b"P").namespace_attribute("a", "1"),
            Tag::new(b"math")
                .namespace(foreign)
                .namespace_attribute("a", "1"),
            Tag::new(b"verse")
                .namespace(own)
                .namespace_attribute("", "1")
                .namespace_attribute("O", "1")
                .namespace_attribute("NS", "1"),
        ] {
            page.tagged_with(&tag, |page| page.text(b"F1", 12.0, 20.0, 150.0, "x"));
        }
    });
    let doc = authored("no element of the MathML namespace", builder.finish());
    assert!(doc.extensions().is_empty());
    for element in elements(&doc) {
        assert_eq!(element.namespace_attributes, [], "{}", element.raw_type);
    }
}

/// Attributes another producer wrote for a namespace: an object of its own
/// and a stream's dictionary, values of every type an attribute may be read
/// from, one that is none of them, and an owner whose `/NS` names nothing.
#[test]
fn a_namespaces_attributes_are_read_whatever_wrote_them() {
    let bytes = "%PDF-2.0\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >>\n\
   /StructTreeRoot 4 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n\
4 0 obj\n<< /Type /StructTreeRoot /K [5 0 R] /Namespaces [6 0 R] >>\nendobj\n\
5 0 obj\n<< /Type /StructElem /S /mo /NS 6 0 R /P 4 0 R /A [\n\
   << /O /Table /RowSpan 2 >> 0 7 0 R 1 << /O /NSO /form /prefix >> 8 0 R ] >>\nendobj\n\
6 0 obj\n<< /Type /Namespace /NS (http://www.w3.org/1998/Math/MathML) >>\nendobj\n\
7 0 obj\n<< /O /NSO /NS 6 0 R /stretchy true /lspace (0.2em) /minsize 9 0 R\n\
   /maxsize 1.5 /form /infix /bad [1] >>\nendobj\n\
8 0 obj\n<< /O /NSO /NS 6 0 R /symmetric (false) /Length 0 >>\nstream\n\nendstream\nendobj\n\
9 0 obj\n-2\nendobj\n\
trailer\n<< /Size 10 /Root 1 0 R >>\n%%EOF\n";
    let doc = Document::open(bytes.as_bytes().to_vec()).expect("opens");
    let mo = written_as(&doc, "mo");
    assert_eq!(mo.table.as_ref().and_then(|table| table.row_span), Some(2));
    let read: Vec<String> = mo
        .namespace_attributes
        .iter()
        .map(|owned| {
            let mut line = owned.namespace.clone().unwrap_or_default();
            for (name, value) in &owned.entries {
                line.push_str(&format!(" {name}={value}"));
            }
            line
        })
        .collect();
    assert_eq!(
        read,
        [
            format!(
                "{MATHML_NAMESPACE} stretchy=true lspace=0.2em minsize=-2 maxsize=1.5 form=infix"
            ),
            " form=prefix".to_owned(),
            format!("{MATHML_NAMESPACE} symmetric=false Length=0"),
        ]
    );
    assert_eq!(
        doc.structure().expect("a tree").warnings,
        [StructureWarning::AttributeIgnored {
            element: Some(ObjRef::new(5, 0)),
            owner: "NSO".to_owned(),
            key: "bad".to_owned(),
        }]
    );
}

/// The HTML path's `<math>`: a `/Formula` whose `/Alt` is its `alttext`, or
/// the formula in one line, enclosing the source's own elements — the empty
/// ones that hold a script's place among them, and not what a stylesheet
/// hides. The document is a 2.0 one that declares the extension; one with no
/// formula is what it always was.
#[cfg(feature = "html")]
#[test]
fn an_html_formula_is_tagged_as_the_mathml_it_is_written_in() {
    const FRACTION: &str = "<mfrac linethickness=\"0\"><mn>1</mn><mrow><mi>exp</mi>\
        <mo>&#x2061;</mo><mi mathvariant=\"normal\">t</mi></mrow></mfrac>";
    let markup = |body: &str| {
        format!(
            "<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"en\"><head><title>t</title>\
             </head><body>{body}</body></html>"
        )
    };
    let laid = |body: &str| {
        let (builder, report) =
            DocumentBuilder::from_html(markup(body), "", PageBox::new(300.0, 300.0))
                .expect("lays out");
        assert_eq!(report.pages(), 1);
        authored("an HTML document", builder.finish())
    };

    let declared = format!(
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" id=\"e1\" display=\"block\">\
         <mrow>{FRACTION}<mtext style=\"display: none\">hidden</mtext></mrow></math>"
    );
    // Written as HTML writes it, with no namespace declared.
    let undeclared = "<p>so <math alttext=\"six carbon\"><mmultiscripts><mi>Cx</mi><none/>\
        <mrow/><mprescripts/><mn>6</mn><none/></mmultiscripts></math> is</p>";
    let doc = laid(&format!("{declared}{undeclared}"));
    assert_eq!(doc.pdf_version(), "PDF 2.0");
    assert_eq!(
        doc.extensions(),
        [DeveloperExtension::namespace_inclusion()]
    );
    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);

    let formulas = mathml_support::formulas(&doc);
    assert_eq!(formulas.len(), 2);
    assert_eq!(formulas[0].alt.as_deref(), Some("1/(exp t)"));
    assert_eq!(formulas[0].lang.as_deref(), Some("en"));
    assert_eq!(
        written_as(&doc, "mfrac").lang,
        None,
        "inherited, not repeated"
    );
    assert_eq!(
        mathml_support::markup(&doc, &formulas[0]),
        format!(
            "<math display=\"block\"><mrow>{}</mrow></math>",
            FRACTION.replace("&#x2061;", "\u{2061}")
        )
    );
    assert_eq!(formulas[1].alt.as_deref(), Some("six carbon"));
    assert_eq!(
        mathml_support::markup(&doc, &formulas[1]),
        "<math alttext=\"six carbon\"><mmultiscripts><mi>Cx</mi><none/><mrow/><mprescripts/>\
         <mn>6</mn><none/></mmultiscripts></math>"
    );

    // Each element resolves to a type a reader of the standard types knows.
    let kinds = elements(&doc);
    let math: Vec<&StructElement> = kinds
        .iter()
        .filter(|element| element.namespace.is_some())
        .collect();
    assert!(!math.is_empty());
    for element in math {
        assert_eq!(element.standard_type, "Span", "{}", element.raw_type);
        assert_eq!(
            element.standard_namespace.as_deref(),
            Some(PDF_1_7_NAMESPACE)
        );
    }
    let findings = doc.validate_pdfua_with(PdfUaCoverage::STRUCTURE).findings;
    assert!(findings.is_empty(), "{findings:?}");

    let plain = laid("<p>so x is</p>");
    assert_eq!(plain.pdf_version(), "PDF 1.7");
    assert!(plain.extensions().is_empty());
}

/// What `add_namespace` and `map_role_in` refuse, each for the reason given
/// in their documentation.
#[test]
fn namespaces_are_pdf_2_0_and_their_role_maps_obey_the_ua_2_rules() {
    // `/NS` and `/Namespaces` are 2.0 keys.
    assert!(DocumentBuilder::new().add_namespace("urn:x").is_none());
    assert!(DocumentBuilder::with_version(1, 7)
        .add_namespace("urn:x")
        .is_none());

    let mut builder = DocumentBuilder::with_version(2, 0);
    assert!(
        builder.add_namespace("").is_none(),
        "Table 356's /NS is required"
    );
    let own = builder.add_namespace("urn:x").expect("2.0");
    assert_eq!(
        builder.add_namespace("urn:x"),
        Some(own),
        "one URI, one namespace"
    );
    let other = builder.add_namespace("urn:y").expect("2.0");
    let pdf17 = builder.add_namespace(PDF_1_7_NAMESPACE).expect("2.0");
    let pdf20 = builder.add_namespace(PDF_2_0_NAMESPACE).expect("2.0");
    let math = builder.add_namespace(MATHML_NAMESPACE).expect("2.0");

    // veraPDF 8.2.4-3: not within one namespace.
    assert!(!builder.map_role_in(own, b"a", b"b", own));
    // 8.2.4-4: a standard type only to another standard namespace.
    assert!(!builder.map_role_in(pdf20, b"Aside", b"aside", own));
    assert!(!builder.map_role_in(pdf17, b"P", b"math", math));
    assert!(builder.map_role_in(pdf20, b"Aside", b"Note", pdf17));
    // The 1.7 namespace defines exactly its standard types.
    assert!(!builder.map_role_in(own, b"para", b"Paragraph", pdf17));
    assert!(!builder.map_role_in(own, b"", b"P", pdf17), "an empty name");
    assert!(
        !builder.map_role_in(own, b"x", b"", other),
        "an empty target"
    );
    // A loop through two namespaces.
    assert!(builder.map_role_in(own, b"a", b"b", other));
    assert!(!builder.map_role_in(other, b"b", b"a", own));
    // The first statement stands, and restating it is accepted.
    assert!(!builder.map_role_in(own, b"a", b"P", pdf17));
    assert!(builder.map_role_in(own, b"a", b"b", other));

    // Another builder's handle names nothing here.
    let mut stranger = DocumentBuilder::with_version(2, 0);
    let foreign = stranger.add_namespace("urn:x").expect("2.0");
    assert_ne!(foreign, own, "same URI, different builder");
    assert!(!builder.map_role_in(foreign, b"c", b"P", pdf17));
    assert!(!builder.map_role_in(own, b"c", b"P", foreign));

    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged_with(&Tag::new(b"c").namespace(foreign), |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "x");
        });
        // An element in a namespace and empty says nothing about content.
        page.tagged_with(&Tag::new(b"empty").namespace(own), |_| {});
    });
    let doc = authored(
        "namespaces are pdf 2 0 and their role maps obey the ua 2 rules",
        builder.finish(),
    );
    let tree = doc.structure().expect("a tree");
    assert!(
        tree.warnings.is_empty(),
        "no loop reached the file: {:?}",
        tree.warnings
    );
    let c = written_as(&doc, "c");
    assert_eq!(c.namespace, None, "a foreign handle is not written");
    assert!(
        elements(&doc)
            .iter()
            .all(|element| element.raw_type != "empty"),
        "an empty namespaced element is dropped like any empty element"
    );
}

/// A document that registers no namespace gains no `/Namespaces`, and one
/// that registers namespaces but tags nothing gains no namespace dictionary:
/// they are part of the structure tree, as the role map is.
#[test]
fn namespaces_are_written_only_with_a_tree_that_has_them() {
    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.tagged(b"P", |page| page.text(b"F1", 12.0, 20.0, 150.0, "x"));
    });
    let bytes = builder.finish();
    assert!(!bytes.windows(9).any(|window| window == b"Namespace"));
    let doc = authored(
        "namespaces are written only with a tree that has them, PDF 1.7",
        bytes,
    );
    assert!(doc.structure().expect("a tree").namespaces.is_empty());

    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    assert!(builder.add_namespace("urn:x").is_some());
    builder.add_page(300.0, 200.0, |page| {
        page.text(b"F1", 12.0, 20.0, 150.0, "untagged");
    });
    let bytes = builder.finish();
    authored(
        "namespaces are written only with a tree that has them, PDF 2.0 and untagged",
        &bytes,
    );
    assert!(!bytes.windows(9).any(|window| window == b"Namespace"));
}

/// **A role map stops at what a reader keeps.** `/RoleMap` and each
/// namespace's `/RoleMapNS` are one dictionary each, and this crate's parser
/// keeps `MAX_DICT_ENTRIES` entries of one — so `map_role` and `map_role_in`
/// refuse the next, every mapping they accepted reads back, and the first
/// they refused reads as itself rather than as a mapping that was written
/// and then dropped. The review of the tagged-writing lane mapped five
/// thousand names and read the last back as a type no standard defines, in
/// a document claiming `/Marked true`.
#[test]
fn a_role_map_stops_at_the_entries_a_reader_keeps() {
    let cap = tinker_pdf_cos::limits::MAX_DICT_ENTRIES;
    let name = |i: usize| format!("c{i:05}");
    let (last, refused) = (name(cap - 1), name(cap));

    let mut builder = DocumentBuilder::with_version(2, 0);
    builder.add_base_font(b"F1", b"Helvetica");
    let accepted = (0..cap + 10)
        .filter(|i| builder.map_role(name(*i).as_bytes(), b"P"))
        .count();
    assert_eq!(accepted, cap, "/RoleMap: as many as a reader keeps");
    assert!(
        builder.map_role(name(0).as_bytes(), b"P"),
        "restating a mapping is still accepted"
    );
    let mine = builder.add_namespace("urn:example:mine").expect("2.0");
    let pdf17 = builder.add_namespace(PDF_1_7_NAMESPACE).expect("2.0");
    let accepted = (0..cap + 10)
        .filter(|i| builder.map_role_in(mine, name(*i).as_bytes(), b"Div", pdf17))
        .count();
    assert_eq!(accepted, cap, "/RoleMapNS: the same");

    builder.add_page(300.0, 200.0, |page| {
        page.tagged(last.as_bytes(), |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "a")
        });
        page.tagged(refused.as_bytes(), |page| {
            page.text(b"F1", 12.0, 20.0, 130.0, "b")
        });
        page.tagged_with(&Tag::new(last.as_bytes()).namespace(mine), |page| {
            page.text(b"F1", 12.0, 20.0, 110.0, "c")
        });
        page.tagged_with(&Tag::new(refused.as_bytes()).namespace(mine), |page| {
            page.text(b"F1", 12.0, 20.0, 90.0, "d")
        });
    });
    let doc = authored(
        "a role map stops at the entries a reader keeps",
        builder.finish(),
    );
    let read: Vec<(String, String, Option<String>)> = elements(&doc)
        .into_iter()
        .filter(|element| element.raw_type.starts_with('c'))
        .map(|element| (element.raw_type, element.standard_type, element.namespace))
        .collect();
    let mine_uri = Some("urn:example:mine".to_string());
    assert_eq!(
        read,
        [
            (last.clone(), "P".to_string(), None),
            (refused.clone(), refused.clone(), None),
            (last.clone(), "Div".to_string(), mine_uri.clone()),
            (refused.clone(), refused.clone(), mine_uri),
        ],
        "every accepted mapping reads back, and a refused one as itself"
    );
}

/// **The `/ParentTree` is a balanced number tree once it outgrows one leaf**,
/// written through the same tree writer as the `/IDTree` and the named
/// destinations: seventy tagged pages are seventy keys, past the writer's
/// sixty-four to a node, so the root names its leaves under `/Kids` and every
/// page's `/StructParents` key is still found. It used to be one flat `/Nums`
/// of any length — legal (7.9.7), but a lookup another reader makes is then a
/// scan of every key, and nothing compared its size with the cap the tree
/// writer keeps.
#[test]
fn a_parent_tree_past_one_leaf_is_written_as_a_balanced_tree() {
    let pages = 70;
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    for page in 0..pages {
        builder.add_page(200.0, 100.0, |builder_page| {
            builder_page.tagged(b"P", |p| {
                p.text(b"F1", 12.0, 20.0, 50.0, &format!("page {page}"));
            });
        });
    }
    let doc = authored(
        "a parent tree past one leaf is written as a balanced tree",
        builder.finish(),
    );
    let cos = doc.cos();
    let root = cos
        .catalog()
        .map(|catalog| cos.resolve_key(&catalog, cos.intern(b"StructTreeRoot")))
        .expect("a catalog");
    let root = root.as_dict().expect("a structure tree root");
    let tree = cos.resolve_key(root, cos.intern(b"ParentTree"));
    let tree = tree.as_dict().expect("a /ParentTree");
    assert!(
        tree.get(cos.intern(b"Kids")).is_some() && tree.get(cos.intern(b"Nums")).is_none(),
        "seventy keys are a tree of leaves, not one leaf"
    );

    let structure = doc.structure().expect("a tree");
    assert!(structure.warnings.is_empty(), "{:?}", structure.warnings);
    for page in [0, pages - 1] {
        let text = structure.text_for_page(page, &doc.page(page).expect("a page").text());
        assert_eq!(text.plain_text().trim(), format!("page {page}"));
        assert_eq!(text.unmarked, 0, "page {page}");
    }
}
