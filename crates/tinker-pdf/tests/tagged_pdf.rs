//! Tagged PDF, from the `BDC` to the reading order (14.6.2, 14.7, 14.9).
//!
//! Everything here is built from bytes rather than from `testdata/`, whose
//! four files are mutool-written, are not to be modified, and carry no
//! structure tree anyway.
//!
//! **Every fixture draws its content in an order the structure tree
//! contradicts.** A page whose stream order and structure order agree is one a
//! build that ignores the structure tree entirely passes, and this whole file
//! exists to tell those two builds apart.

mod written_support;

use tinker_pdf::{Document, ObjRef, StructureWarning, TextOptions, TextSource};

/// A one-page document with a structure tree.
///
/// `catalog` supplies whatever goes beside `/StructTreeRoot 5 0 R`,
/// `structure` the tree root's body, `content` the page's content stream, and
/// `objects` everything the tree points at, numbered from 10 by convention.
/// The page is 100×60 with `/StructParents 0` and a Helvetica at `/F0`.
///
/// The page's `/XObject` table always names `/Fm0` and `/Fm1` at objects 30
/// and 31, which [`form`] writes. A fixture that defines neither leaves two
/// dangling references, which is what a `Do` for an undefined name already
/// means and what every test not about forms wants: nothing.
fn build(catalog: &str, structure: &str, content: &str, objects: &str) -> Vec<u8> {
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R {catalog} >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 60] /StructParents 0\n\
   /Resources << /Font << /F0 4 0 R >> /Properties << /MC9 9 0 R >>\n\
                 /XObject << /Fm0 30 0 R /Fm1 31 0 R >> >>\n\
   /Contents 6 0 R >>\nendobj\n\
4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
5 0 obj\n<< /Type /StructTreeRoot {structure} >>\nendobj\n\
6 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
9 0 obj\n<< /MCID 4 /Alt (a named list) /Lang (cy) >>\nendobj\n\
{objects}\
trailer\n<< /Size 400 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes()
}

fn page(bytes: Vec<u8>) -> tinker_pdf::Page {
    Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
}

/// One marked sequence per line, at descending baselines.
fn marked(mcid: u32, y: u32, text: &str) -> String {
    format!("/P << /MCID {mcid} >> BDC BT /F0 12 Tf 5 {y} Td ({text}) Tj ET EMC\n")
}

/// A form XObject at `number`, running `content` in page space.
///
/// Its `/Resources` name the page's font and both forms, so a form may invoke
/// the other one: 14.7.4.2 numbers a sequence within the stream that wrote it,
/// and nesting is where "which stream" and "which `Do`" come apart.
fn form(number: u32, content: &str) -> String {
    format!(
        "{number} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 100 60]\n\
           /Resources << /Font << /F0 4 0 R >> /XObject << /Fm0 30 0 R /Fm1 31 0 R >> >>\n\
           /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
        content.len()
    )
}

/// **The milestone's first exit criterion.** Content-stream order and
/// structure order disagree, and the structured view follows the structure.
///
/// The stream draws `beta` above `alpha`; the tree says the paragraph holding
/// `alpha` comes first. Flat extraction reports the stream and the structured
/// view reports the tree, and asserting both is the point: a build that
/// returned the flat answer from `structured_text` passes any test that only
/// checks the structured one against a page whose two orders agree.
#[test]
fn a_page_extracts_in_structure_order_and_flatly_in_stream_order() {
    let content = format!("{}{}", marked(0, 40, "beta"), marked(1, 20, "alpha"));
    let page = page(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [12 0 R 11 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /P /Pg 3 0 R /K [0] >>\nendobj\n\
         12 0 obj\n<< /S /P /Pg 3 0 R /K [1] >>\nendobj\n",
    ));

    assert_eq!(
        page.text().plain_text(),
        "beta\nalpha\n",
        "flat extraction is the content stream's order, unchanged"
    );
    let structured = page.structured_text().expect("a structure tree");
    assert_eq!(
        structured.plain_text(),
        "alpha\nbeta\n",
        "and the structured view is the tree's"
    );
    assert_eq!(structured.orphans, 0);
    assert_eq!(structured.unmarked, 0);
    assert_eq!(structured.matched, 9, "`alpha` and `beta`");
    assert!(structured.warnings.is_empty(), "{:?}", structured.warnings);
}

/// An element's content and a child element's content interleave, and reading
/// order runs *through* the child rather than around it.
///
/// `/P [ 0 /Span[1] 2 ]` reads 0, 1, 2. A view that reported one node per
/// element would have to put the span's words after the paragraph's, which is
/// a reordering in the middle of a sentence and reads as a layout opinion
/// rather than as a bug — so the paragraph produces two runs and the span one
/// between them.
#[test]
fn a_child_element_reads_in_the_middle_of_its_parents_content() {
    let content = format!(
        "{}{}{}",
        marked(0, 40, "one "),
        marked(1, 40, "two "),
        marked(2, 40, "three")
    );
    let page = page(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /P /Pg 3 0 R /K [0 12 0 R 2] >>\nendobj\n\
         12 0 obj\n<< /S /Span /Pg 3 0 R /K [1] >>\nendobj\n",
    ));

    let structured = page.structured_text().expect("a structure tree");
    let shape: Vec<(&str, &str)> = structured
        .nodes
        .iter()
        .map(|n| (n.standard_type.as_str(), n.text.as_str()))
        .collect();
    assert_eq!(
        shape,
        vec![("P", "one "), ("Span", "two "), ("P", "three")],
        "three runs, and the span sits between the paragraph's two"
    );
}

/// 14.9.4: `/ActualText` on a structure element replaces everything it
/// encloses, and what it replaced does not become an orphan.
///
/// The element spells the ligature the page draws as `ffi`. Both halves
/// matter: a build that emitted the replacement *and* the glyphs says `ffi`
/// twice, and a build that skipped the subtree without claiming it reports its
/// characters as content nothing accounts for.
#[test]
fn actual_text_replaces_what_it_encloses_without_orphaning_it() {
    let content = format!("{}{}", marked(0, 40, "o"), marked(1, 20, "tail"));
    let page = page(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /Span /Pg 3 0 R /ActualText (ffi) /K [0] >>\nendobj\n\
         12 0 obj\n<< /S /P /Pg 3 0 R /K [1] >>\nendobj\n",
    ));

    let structured = page.structured_text().expect("a structure tree");
    assert_eq!(structured.plain_text(), "ffi\ntail\n");
    assert_eq!(
        structured.nodes[0].source,
        TextSource::ActualText,
        "and the view says the text is not the glyphs"
    );
    assert!(
        structured.nodes[0].chars.is_empty(),
        "there are no glyphs behind an /ActualText to select"
    );
    assert_eq!(
        structured.orphans, 0,
        "the replaced sequence was accounted for, not lost"
    );
}

/// 14.9.4 again, on the *property list* rather than on the element.
///
/// A producer may write the replacement either place and 14.9 treats them
/// alike, so this engine has to as well — which is only possible because the
/// property list crosses the `Device` seam. On a property list it replaces
/// the glyphs in the flat extraction too, which reads what the page states
/// (ruling 14, *What a page says*); on an element it is the structured
/// view's, an element reaching across lines and pages where a line has no
/// place for it.
#[test]
fn actual_text_on_a_property_list_replaces_its_own_sequence() {
    let content = "/Span << /MCID 0 /ActualText (fi) >> BDC \
                   BT /F0 12 Tf 5 40 Td (o) Tj ET EMC\n"
        .to_string()
        + &marked(1, 20, "tail");
    let page = page(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /Span /Pg 3 0 R /K [0] >>\nendobj\n\
         12 0 obj\n<< /S /P /Pg 3 0 R /K [1] >>\nendobj\n",
    ));

    let structured = page.structured_text().expect("a structure tree");
    assert_eq!(structured.plain_text(), "fi\ntail\n");
    assert_eq!(structured.nodes[0].source, TextSource::ActualText);
    assert_eq!(
        page.text().plain_text(),
        "fi\ntail\n",
        "and flat extraction reads the stated text as well"
    );
}

/// **`/ActualText` is ignored when asked** (FT-17.12,
/// `docs/design/extraction-options.md`'s option 4): the pages of
/// `actual_text_replaces_what_it_encloses_without_orphaning_it` and
/// `actual_text_on_a_property_list_replaces_its_own_sequence` read their
/// replacements by default and the drawn glyphs with
/// `TextOptions::ignore_actual_text` — the flat text in logical and in content
/// order, and the structured view through `text_for_page_with`, every run
/// `TextSource::Glyphs` with its glyphs to select — while each character keeps
/// the span it is in and the page its span's text. `orphans` and `unmarked`
/// are alike both ways, and `matched` counts the characters each reading
/// emits: alike for the element's text, which the flat text never places,
/// and one fewer for the property list's two-letter text over one glyph.
#[test]
fn actual_text_is_ignored_when_asked() {
    let ignore = TextOptions {
        ignore_actual_text: true,
        ..TextOptions::default()
    };
    let as_drawn_in_content_order = TextOptions {
        content_order: true,
        ..ignore
    };
    let characters =
        |text: &tinker_pdf::TextPage| -> usize { text.lines().iter().map(|l| l.chars.len()).sum() };

    // On the element: the flat text reads the glyphs either way.
    let doc = Document::open(build(
        "",
        "/K 10 0 R",
        &format!("{}{}", marked(0, 40, "o"), marked(1, 20, "tail")),
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /Span /Pg 3 0 R /ActualText (ffi) /K [0] >>\nendobj\n\
         12 0 obj\n<< /S /P /Pg 3 0 R /K [1] >>\nendobj\n",
    ))
    .expect("it opens");
    let page = doc.page(0).expect("a page");
    let tree = doc.structure().expect("a structure tree");
    let (stated, drawn) = (page.text(), page.text_with(&ignore));
    assert_eq!(stated.plain_text(), "o\ntail\n");
    assert_eq!(drawn.plain_text(), "o\ntail\n");
    let replaced = tree.text_for_page(0, &stated);
    let glyphs = tree.text_for_page_with(0, &drawn, &ignore);
    assert_eq!(replaced.plain_text(), "ffi\ntail\n");
    assert_eq!(glyphs.plain_text(), "o\ntail\n");
    assert_eq!(replaced.nodes[0].source, TextSource::ActualText);
    assert!(glyphs.nodes.iter().all(|n| n.source == TextSource::Glyphs));
    assert_eq!(
        glyphs.nodes[0].chars.len(),
        1,
        "the glyph is there to select"
    );
    assert_eq!(
        (glyphs.matched, glyphs.orphans, glyphs.unmarked),
        (replaced.matched, replaced.orphans, replaced.unmarked)
    );
    assert_eq!(glyphs.orphans, 0);

    // On the property list: the flat text states it by default.
    let content = "/Span << /MCID 0 /ActualText (fi) >> BDC \
                   BT /F0 12 Tf 5 40 Td (o) Tj ET EMC\n"
        .to_string()
        + &marked(1, 20, "tail");
    let doc = Document::open(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /Span /Pg 3 0 R /K [0] >>\nendobj\n\
         12 0 obj\n<< /S /P /Pg 3 0 R /K [1] >>\nendobj\n",
    ))
    .expect("it opens");
    let page = doc.page(0).expect("a page");
    let tree = doc.structure().expect("a structure tree");
    let (stated, drawn) = (page.text(), page.text_with(&ignore));
    assert_eq!(stated.plain_text(), "fi\ntail\n");
    assert_eq!(drawn.plain_text(), "o\ntail\n");
    let in_content_order = TextOptions {
        content_order: true,
        ..TextOptions::default()
    };
    assert_eq!(page.text_with(&in_content_order).plain_text(), "fi\ntail\n");
    assert_eq!(
        page.text_with(&as_drawn_in_content_order).plain_text(),
        "o\ntail\n"
    );
    assert_eq!(drawn.stated, ["fi"], "the span is still recorded");
    let o = &drawn.lines()[0].chars[0];
    assert_eq!((o.text.as_str(), o.stated, o.mcid), ("o", Some(0), Some(0)));
    let replaced = tree.text_for_page(0, &stated);
    let glyphs = tree.text_for_page_with(0, &drawn, &ignore);
    assert_eq!(replaced.plain_text(), "fi\ntail\n");
    assert_eq!(glyphs.plain_text(), "o\ntail\n");
    assert_eq!(replaced.nodes[0].source, TextSource::ActualText);
    assert!(glyphs.nodes.iter().all(|n| n.source == TextSource::Glyphs));
    assert_eq!(
        (glyphs.orphans, glyphs.unmarked),
        (replaced.orphans, replaced.unmarked)
    );
    assert_eq!(replaced.matched, characters(&stated), "f, i and tail");
    assert_eq!(glyphs.matched, characters(&drawn), "o and tail");
    assert_eq!(glyphs.matched + 1, replaced.matched);
}

/// An element's `/ActualText` reads on the page that holds what it replaces
/// and on no other: a two-page document whose second page's `Span` states
/// `ffi` reads it there, and the first page's structured text does not, with
/// nothing orphaned on either.
#[test]
fn an_elements_actual_text_reads_only_on_a_page_that_holds_it() {
    let mut builder = tinker_pdf_cos::build::DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    builder.add_page(200.0, 100.0, |page| {
        page.tagged_with(&tinker_pdf::Tag::new(b"P"), |page| {
            page.text(b"F1", 12.0, 10.0, 50.0, "first");
        });
    });
    builder.add_page(200.0, 100.0, |page| {
        page.tagged_with(&tinker_pdf::Tag::new(b"Span").actual_text("ffi"), |page| {
            page.text(b"F1", 12.0, 10.0, 50.0, "o");
        });
    });
    let doc = Document::open(built(
        "an elements actual text reads only on a page that holds it",
        builder,
    ))
    .expect("it opens");
    let first = doc
        .page(0)
        .expect("page one")
        .structured_text()
        .expect("a structure tree");
    let second = doc
        .page(1)
        .expect("page two")
        .structured_text()
        .expect("a structure tree");
    assert_eq!(first.plain_text(), "first\n", "no ffi on the first page");
    assert_eq!(second.plain_text(), "ffi\n");
    assert_eq!((first.orphans, second.orphans), (0, 0));
}

/// The same page in the structured view: the property list's `/ActualText`
/// stands on the glyphs `Page::text` stands it on, so its run keeps those
/// characters — `fi`, with the quads and `/MCID` flat extraction gives them —
/// and still says its text is not the glyphs', with nothing orphaned.
#[test]
fn a_property_lists_actual_text_stands_on_its_glyphs_in_the_structured_view() {
    let content = "/Span << /MCID 0 /ActualText (fi) >> BDC \
                   BT /F0 12 Tf 5 40 Td (o) Tj ET EMC\n"
        .to_string()
        + &marked(1, 20, "tail");
    let page = page(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /Span /Pg 3 0 R /K [0] >>\nendobj\n\
         12 0 obj\n<< /S /P /Pg 3 0 R /K [1] >>\nendobj\n",
    ));

    let structured = page.structured_text().expect("a structure tree");
    let run = &structured.nodes[0];
    assert_eq!(run.text, "fi");
    assert_eq!(run.source, TextSource::ActualText);
    let spelled: String = run.chars.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(spelled, "fi", "the run's characters spell its text");

    let text = page.text();
    let flat: Vec<&tinker_pdf::TextChar> = text
        .lines()
        .iter()
        .flat_map(|line| line.chars.iter())
        .filter(|c| c.mcid == Some(0))
        .collect();
    assert_eq!(run.chars.len(), flat.len());
    for (structured, flat) in run.chars.iter().zip(flat) {
        assert_eq!(
            (&structured.text, structured.quad, structured.mcid),
            (&flat.text, flat.quad, flat.mcid),
            "the characters flat extraction stands the text on"
        );
    }
    assert_eq!(structured.orphans, 0);
}

/// 14.9.3: a `Figure` describes content that draws no glyphs, and the
/// description surfaces anyway.
///
/// The figure's marked sequence contains a filled rectangle and nothing else,
/// so a view that only emitted nodes with text would report nothing at all for
/// it — which is exactly the content a reader most needs the description of.
#[test]
fn a_figures_alt_text_surfaces_with_no_glyphs_behind_it() {
    let content =
        "/Figure << /MCID 0 >> BDC 10 10 30 30 re f EMC\n".to_string() + &marked(1, 20, "caption");
    let page = page(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /Figure /Pg 3 0 R /Alt (a photograph of a cat) /K [0] >>\nendobj\n\
         12 0 obj\n<< /S /Caption /Pg 3 0 R /K [1] >>\nendobj\n",
    ));

    let structured = page.structured_text().expect("a structure tree");
    let figure = structured
        .nodes
        .iter()
        .find(|n| n.standard_type == "Figure")
        .expect("the figure has a node of its own");
    assert_eq!(figure.alt.as_deref(), Some("a photograph of a cat"));
    assert!(figure.text.is_empty(), "and no text was invented for it");
    assert_eq!(structured.plain_text(), "caption\n");
}

/// 14.9.5's `/E` and 14.9.2's `/Lang`, arriving through the *named* property
/// list rather than from the element.
#[test]
fn a_named_property_list_supplies_the_accessibility_values() {
    let content = "/Span /MC9 BDC BT /F0 12 Tf 5 40 Td (BSI) Tj ET EMC\n";
    let page = page(build(
        "",
        "/K 10 0 R",
        content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /Span /Pg 3 0 R /K [4] >>\nendobj\n",
    ));

    let structured = page.structured_text().expect("a structure tree");
    assert_eq!(structured.plain_text(), "BSI\n");
    assert_eq!(structured.nodes[0].alt.as_deref(), Some("a named list"));
    assert_eq!(structured.nodes[0].lang.as_deref(), Some("cy"));
}

/// Characters the structure tree does not claim are **counted**, not
/// appended — and untagged characters are counted separately again.
///
/// Three sources on one page: a sequence the tree claims, a sequence with an
/// identifier no element names, and text drawn outside every `BDC`. Appending
/// either of the last two would make the structured view a superset of the
/// tagged content that reads like reading order and is not.
#[test]
fn unclaimed_content_is_counted_and_never_appended() {
    let content = format!(
        "{}{}BT /F0 12 Tf 5 5 Td (loose) Tj ET\n",
        marked(0, 45, "kept"),
        marked(7, 25, "lost")
    );
    let page = page(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /P /Pg 3 0 R /K [0] >>\nendobj\n",
    ));

    let structured = page.structured_text().expect("a structure tree");
    assert_eq!(structured.plain_text(), "kept\n");
    assert_eq!(structured.matched, 4);
    assert_eq!(structured.orphans, 4, "`lost` carries an unclaimed /MCID");
    assert_eq!(structured.unmarked, 5, "`loose` carries none at all");
    assert_eq!(
        page.text().plain_text(),
        "kept\nlost\nloose\n",
        "and the flat view still has all three"
    );
}

/// 14.7.4.4: the `/ParentTree` and the `/K` walk disagree, the walk wins, and
/// the disagreement is a warning naming the page and both counts.
///
/// The parent tree claims three content items for the page; the tree names
/// two. A build that trusted the parent tree would report a paragraph nobody
/// wrote, and one that read neither would report nothing at all — so the
/// warning has to carry the numbers, not just the fact. The tree's root is read
/// where it is written in place as where it is an object of its own.
#[test]
fn a_parent_tree_disagreement_is_a_warning_and_the_walk_wins() {
    let content = format!("{}{}", marked(0, 40, "one"), marked(1, 20, "two"));
    for root in ["20 0 R", "<< /Nums [0 [11 0 R 12 0 R 13 0 R]] >>"] {
        let page = page(build(
            "",
            &format!("/K 10 0 R /ParentTree {root}"),
            &content,
            "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /P /Pg 3 0 R /K [0] >>\nendobj\n\
             12 0 obj\n<< /S /P /Pg 3 0 R /K [1] >>\nendobj\n\
             20 0 obj\n<< /Nums [0 [11 0 R 12 0 R 13 0 R]] >>\nendobj\n\
             13 0 obj\n<< /S /P /Pg 3 0 R /K [2] >>\nendobj\n",
        ));

        let structured = page.structured_text().expect("a structure tree");
        assert_eq!(
            structured.plain_text(),
            "one\ntwo\n",
            "the /K walk decided what the page says"
        );
        assert_eq!(
            structured.warnings,
            vec![StructureWarning::ParentTreeDisagreement {
                page: 0,
                walk: 2,
                parent_tree: 3,
            }],
            "{root}"
        );
    }
}

/// And a `/ParentTree` that agrees says nothing, which is what makes the
/// warning above evidence about the file rather than about the check.
#[test]
fn a_parent_tree_that_agrees_is_silent() {
    let content = format!("{}{}", marked(0, 40, "one"), marked(1, 20, "two"));
    let page = page(build(
        "",
        "/K 10 0 R /ParentTree 20 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /P /Pg 3 0 R /K [0] >>\nendobj\n\
         12 0 obj\n<< /S /P /Pg 3 0 R /K [1] >>\nendobj\n\
         20 0 obj\n<< /Nums [0 [11 0 R 12 0 R]] >>\nendobj\n",
    ));

    let structured = page.structured_text().expect("a structure tree");
    assert!(structured.warnings.is_empty(), "{:?}", structured.warnings);
}

/// **The sequences of a form are in the list of its own `/StructParents`**
/// (14.7.4.4), and the page's entry is measured against the page's own alone:
/// one that has them all is no disagreement. A form with no such key has no
/// list, so what it numbers is in its page's.
#[test]
fn a_forms_sequences_are_in_the_forms_own_list() {
    let drawn = format!("{}{}", marked(0, 40, "one"), marked(1, 20, "two"));
    let warnings = |key: &str| {
        let form = form(30, &drawn).replace("/Subtype /Form", &format!("/Subtype /Form {key}"));
        let page = page(build(
            "",
            "/K 10 0 R /ParentTree 20 0 R",
            &format!("{}/Fm0 Do\n", marked(0, 5, "page")),
            &format!(
                "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
                 11 0 obj\n<< /S /P /Pg 3 0 R /K 0 >>\nendobj\n\
                 12 0 obj\n<< /S /P /Pg 3 0 R /K [<< /Type /MCR /MCID 0 /Stm 30 0 R >> \
                 << /Type /MCR /MCID 1 /Stm 30 0 R >>] >>\nendobj\n\
                 20 0 obj\n<< /Nums [0 [11 0 R] 1 [12 0 R 12 0 R]] >>\nendobj\n{form}"
            ),
        ));
        let structured = page.structured_text().expect("a structure tree");
        assert_eq!(structured.plain_text(), "page\nonetwo\n");
        assert_eq!(structured.orphans, 0);
        structured.warnings
    };
    assert_eq!(warnings("/StructParents 1"), []);
    assert_eq!(
        warnings(""),
        [StructureWarning::ParentTreeDisagreement {
            page: 0,
            walk: 2,
            parent_tree: 1,
        }],
    );
}

/// 14.8.2.2: an `/Artifact` written with an *inline* property list is an
/// artifact, and is excluded from the text.
///
/// **This is a behaviour change, and it is the point.** `BDC` takes
/// `tag properties`, and the tag sits before the `<<`; the two-token peek this
/// build used before gap 14 read the flattened dictionary's last *value*
/// instead, so a running head written `/Artifact << /Type /Pagination >> BDC`
/// reported its tag as `Pagination` and was extracted as though the author had
/// written it. Only the reassembly milestone 2 restores can find the `<<`.
#[test]
fn an_artifact_with_an_inline_property_list_is_excluded_from_the_text() {
    let content = "/Artifact << /Type /Pagination /BBox [0 50 100 60] >> BDC \
                   BT /F0 12 Tf 5 50 Td (page 7) Tj ET EMC\n"
        .to_string()
        + &marked(0, 20, "body");
    let page = page(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /P /Pg 3 0 R /K [0] >>\nendobj\n",
    ));

    assert_eq!(
        page.text().plain_text(),
        "body\n",
        "the running head is drawn and not read (14.8.2.2)"
    );
    let structured = page.structured_text().expect("a structure tree");
    assert_eq!(structured.plain_text(), "body\n");
    assert_eq!(
        structured.unmarked, 0,
        "an excluded artifact is not untagged content; it is not content"
    );
}

/// A `BMC` scope, which carries no property list at all, leaves its
/// characters untagged rather than attaching them to whatever `/MCID` was last
/// seen.
#[test]
fn a_bare_bmc_leaves_its_characters_unmarked() {
    let content = format!(
        "{}/Span BMC BT /F0 12 Tf 5 20 Td (plain) Tj ET EMC\n",
        marked(0, 40, "tagged")
    );
    let page = page(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /P /Pg 3 0 R /K [0] >>\nendobj\n",
    ));

    let structured = page.structured_text().expect("a structure tree");
    assert_eq!(structured.plain_text(), "tagged\n");
    assert_eq!(structured.unmarked, 5, "`plain`");
    assert_eq!(structured.orphans, 0);
}

/// The whole surface, on a document that has no structure tree: `None`, twice,
/// and the flat text unchanged.
#[test]
fn an_untagged_document_reports_no_structure_rather_than_an_empty_one() {
    let bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/simple-text.pdf"),
    )
    .expect("the fixture is committed");
    let doc = Document::open(bytes).expect("it opens");

    assert!(doc.structure().is_none());
    let page = doc.page(0).expect("a page");
    assert!(page.structured_text().is_none());
    assert!(
        !page.text().plain_text().is_empty(),
        "and it still has text"
    );
}

/// `Document::structure` reports the tree's own counts, which is what the
/// corpus census in `tagged_corpus.rs` aggregates.
#[test]
fn the_tree_counts_its_three_kinds_of_kid() {
    let content = marked(0, 40, "body");
    let doc = Document::open(build(
        "/MarkInfo << /Marked true /Suspects false >>",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /P /Pg 3 0 R /K [0] >>\nendobj\n\
         12 0 obj\n<< /S /Link /Pg 3 0 R /K [<< /Type /OBJR /Obj 99 0 R >>] >>\nendobj\n",
    ))
    .expect("it opens");

    let tree = doc.structure().expect("a structure tree");
    assert!(tree.marked);
    assert!(!tree.suspects);
    assert_eq!(tree.element_count(), 3);
    assert_eq!(tree.content_count(), 1);
    assert_eq!(tree.object_count(), 1);
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
}

// ---------------------------------------------------------------------------
// 14.7.4.2's `/Stm` and `/StmOwn`: which stream numbered the sequence
// ---------------------------------------------------------------------------

/// **Two form XObjects on one page, each numbering a sequence `/MCID 0`, and
/// each structure element claiming only its own form's text.**
///
/// This is the collision `/Stm` exists to prevent. 14.7.4.2 numbers
/// marked-content sequences *within a content stream*, so `/MCID 0` in `/Fm0`
/// and `/MCID 0` in `/Fm1` are two sequences and not one — and a join keyed on
/// the identifier alone hands both to both elements, producing a page that
/// says everything twice while every count still looks right.
///
/// The two forms' text is distinguishable only by which element claims it,
/// which is what lets the assertion see that: `matched` is 9 either way, and
/// only the node texts tell a `/Stm`-keyed join from an `/MCID`-keyed one.
#[test]
fn two_forms_numbering_the_same_sequence_are_told_apart_by_stm() {
    let page = page(build(
        "",
        "/K 10 0 R",
        "/Fm0 Do\n/Fm1 Do\n",
        &format!(
            "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /P /Pg 3 0 R\n\
                /K [<< /Type /MCR /MCID 0 /Stm 31 0 R >>] >>\nendobj\n\
             12 0 obj\n<< /S /P /Pg 3 0 R\n\
                /K [<< /Type /MCR /MCID 0 /Stm 30 0 R >>] >>\nendobj\n\
             {}{}",
            form(
                30,
                "/P << /MCID 0 >> BDC BT /F0 12 Tf 5 40 Td (alpha) Tj ET EMC"
            ),
            form(
                31,
                "/P << /MCID 0 >> BDC BT /F0 12 Tf 5 20 Td (beta) Tj ET EMC"
            ),
        ),
    ));

    assert_eq!(
        page.text().plain_text(),
        "alpha\nbeta\n",
        "flat extraction is the order the two forms drew in, unchanged"
    );

    let structured = page.structured_text().expect("a structure tree");
    let shape: Vec<&str> = structured.nodes.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(
        shape,
        vec!["beta", "alpha"],
        "each element claimed its own form's sequence, in the tree's order; \
         a join keyed on /MCID alone gives every element both"
    );
    assert_eq!(structured.matched, 9, "`alpha` and `beta`");
    assert_eq!(structured.orphans, 0);
    assert_eq!(structured.unmarked, 0);
    assert!(structured.warnings.is_empty(), "{:?}", structured.warnings);
}

/// The negative, and the case that must not move: an `/MCR` with **no**
/// `/Stm` names the page's own content stream.
///
/// 14.7.4.2 makes `/Stm` present only when the sequence is somewhere other
/// than the page's stream, so its absence is a statement and not a silence.
/// The page here numbers a sequence 0 and so does a form it invokes; the
/// element without a `/Stm` gets the page's, and only the page's.
#[test]
fn an_mcr_without_stm_resolves_against_the_pages_own_stream() {
    let content = format!("/Fm0 Do\n{}", marked(0, 20, "page"));
    let page = page(build(
        "",
        "/K 10 0 R",
        &content,
        &format!(
            "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /P /Pg 3 0 R /K [<< /Type /MCR /MCID 0 >>] >>\nendobj\n\
             12 0 obj\n<< /S /P /Pg 3 0 R\n\
                /K [<< /Type /MCR /MCID 0 /Stm 30 0 R >>] >>\nendobj\n\
             {}",
            form(
                30,
                "/P << /MCID 0 >> BDC BT /F0 12 Tf 5 40 Td (form) Tj ET EMC"
            ),
        ),
    ));

    let structured = page.structured_text().expect("a structure tree");
    let shape: Vec<&str> = structured.nodes.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(
        shape,
        vec!["page", "form"],
        "the bare /MCR took the page's own stream and the /Stm one took the form's"
    );
    assert_eq!(structured.orphans, 0);
    assert!(structured.warnings.is_empty(), "{:?}", structured.warnings);
}

/// A form invoked from inside another form: the **innermost** stream numbers
/// the sequence.
///
/// Both forms write `/MCID 0`, and `/Fm0` draws its own before invoking
/// `/Fm1`. A build that stamped the outermost stream — the one the page's `Do`
/// named — would put both sequences in `/Fm0` and leave `/Fm1`'s element
/// claiming a sequence nothing carries.
#[test]
fn a_nested_form_numbers_its_sequence_in_its_own_stream() {
    let page = page(build(
        "",
        "/K 10 0 R",
        "/Fm0 Do\n",
        &format!(
            "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /P /Pg 3 0 R\n\
                /K [<< /Type /MCR /MCID 0 /Stm 31 0 R >>] >>\nendobj\n\
             12 0 obj\n<< /S /P /Pg 3 0 R\n\
                /K [<< /Type /MCR /MCID 0 /Stm 30 0 R >>] >>\nendobj\n\
             {}{}",
            form(
                30,
                "/P << /MCID 0 >> BDC BT /F0 12 Tf 5 40 Td (outer) Tj ET EMC\n/Fm1 Do"
            ),
            form(
                31,
                "/P << /MCID 0 >> BDC BT /F0 12 Tf 5 20 Td (inner) Tj ET EMC"
            ),
        ),
    ));

    let structured = page.structured_text().expect("a structure tree");
    let shape: Vec<&str> = structured.nodes.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(shape, vec!["inner", "outer"]);
    assert_eq!(structured.orphans, 0);
}

/// 14.7.4.2's `/StmOwn`: a sequence in a stream some *other* object owns is
/// not this page's content, and does not take a form's sequence instead.
///
/// `/StmOwn` names the object the stream belongs to — an annotation whose
/// appearance it is, typically — and one appearance stream may be shared by
/// several annotations, so `/Stm` alone does not always say which of them drew
/// the sequence. Page text extraction runs the page's stream and the forms it
/// invokes and never an annotation's appearance, so a reference carrying an
/// owner names content that is not here. It says so by matching nothing rather
/// than by matching whatever else shares its number.
#[test]
fn an_mcr_with_a_stream_owner_claims_no_content_of_this_page() {
    let content = format!("/Fm0 Do\n{}", marked(1, 20, "page"));
    let page = page(build(
        "",
        "/K 10 0 R",
        &content,
        &format!(
            "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /P /Pg 3 0 R\n\
                /K [<< /Type /MCR /MCID 0 /Stm 30 0 R /StmOwn 40 0 R >>] >>\nendobj\n\
             12 0 obj\n<< /S /P /Pg 3 0 R /K [<< /Type /MCR /MCID 1 >>] >>\nendobj\n\
             40 0 obj\n<< /Type /Annot /Subtype /Widget /Rect [0 0 10 10] >>\nendobj\n\
             {}",
            form(
                30,
                "/P << /MCID 0 >> BDC BT /F0 12 Tf 5 40 Td (owned) Tj ET EMC"
            ),
        ),
    ));

    let structured = page.structured_text().expect("a structure tree");
    assert_eq!(
        structured.plain_text(),
        "page\n",
        "the owned sequence is not in this page's text; ignoring /StmOwn \
         would hand the form's characters to the element that named it"
    );
    assert_eq!(structured.orphans, 5, "`owned` was drawn and never claimed");
    assert_eq!(structured.matched, 4, "`page`");
}

/// A page drawing `page` in its own stream as `/MCID 0`, with two FreeText
/// annotations whose appearances — objects 50 and 51 — each mark their text
/// `/MCID 0` in the appearance stream, and a structure tree whose first `/P`
/// claims `/MCID 0` through `/MCR /Stm {stm} 0 R /StmOwn {owner} 0 R` and
/// whose second claims the page's own `/MCID 0`. Object 52 is an appearance
/// stream no annotation draws.
fn annotated(stm: u32, owner: u32) -> Vec<u8> {
    let content = "/P << /MCID 0 >> BDC BT /F0 12 Tf 5 20 Td (page) Tj ET EMC";
    let appearance = |text: &str| {
        let body = format!("/P << /MCID 0 >> BDC BT /F0 10 Tf 2 5 Td ({text}) Tj ET EMC");
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 80 20] \
             /Resources << /Font << /F0 4 0 R >> >> /Length {} >>\nstream\n{body}\nendstream",
            body.len()
        )
    };
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R /MarkInfo << /Marked true >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 60] /StructParents 0\n\
   /Resources << /Font << /F0 4 0 R >> >> /Annots [40 0 R 41 0 R] /Contents 6 0 R >>\nendobj\n\
4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
5 0 obj\n<< /Type /StructTreeRoot /K 10 0 R >>\nendobj\n\
6 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
11 0 obj\n<< /S /P /Pg 3 0 R /K [<< /Type /MCR /MCID 0 /Stm {stm} 0 R /StmOwn {owner} 0 R >>] >>\nendobj\n\
12 0 obj\n<< /S /P /Pg 3 0 R /K 0 >>\nendobj\n\
40 0 obj\n<< /Type /Annot /Subtype /FreeText /Rect [10 30 90 50] /Contents (note)\n\
   /DA (/F0 10 Tf 0 g) /AP << /N 50 0 R >> >>\nendobj\n\
41 0 obj\n<< /Type /Annot /Subtype /FreeText /Rect [10 5 90 25] /Contents (other)\n\
   /DA (/F0 10 Tf 0 g) /AP << /N 51 0 R >> >>\nendobj\n\
50 0 obj\n{}\nendobj\n\
51 0 obj\n{}\nendobj\n\
52 0 obj\n{}\nendobj\n\
trailer\n<< /Size 400 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        appearance("note"),
        appearance("other"),
        appearance("unseen"),
    )
    .into_bytes()
}

/// **14.7.4.2's `/StmOwn`, naming an annotation the page draws** (FT-27.2):
/// a FreeText annotation's appearance marks its text `/MCID 0` in the
/// appearance stream, and a `/P` claims it through `/MCR /Stm /StmOwn`. The
/// structured view reads it in the tree's order, before the page's own
/// `/MCID 0`, which the tree puts second — although `Page::text`, which reads
/// no annotation, holds the page's text alone — and its characters are the
/// appearance's, each carrying the appearance stream's identity and placed
/// on the annotation's `/Rect`. They count as matched, and the page's counts
/// are its own.
///
/// The same `/MCR` with `/StmOwn` naming the other annotation, which draws
/// its own `/MCID 0` in another stream, claims nothing; and so does one whose
/// `/Stm` names a stream no annotation draws. Neither appearance's text is an
/// orphan of the page.
#[test]
fn an_mcr_owned_by_an_annotation_claims_its_appearance_text() {
    let owned = page(annotated(50, 40));
    assert_eq!(
        owned.text().plain_text(),
        "page\n",
        "the page's text reads no annotation"
    );
    let structured = owned.structured_text().expect("a structure tree");
    let shape: Vec<&str> = structured.nodes.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(shape, vec!["note", "page"], "in the tree's order");
    let note = &structured.nodes[0];
    assert_eq!(note.chars.len(), 4);
    assert!(
        note.chars
            .iter()
            .all(|c| c.stream == 50 << 16 && c.mcid == Some(0)),
        "the appearance stream numbered the sequence"
    );
    assert!(
        note.chars
            .iter()
            .all(|c| c.quad.ll.0 >= 10.0 && c.quad.ur.0 <= 90.0 && c.origin.1 > 30.0),
        "placed on the annotation's /Rect, where the page draws it"
    );
    assert_eq!(structured.matched, 8, "`note` and `page`");
    assert_eq!(structured.orphans, 0);
    assert_eq!(structured.unmarked, 0);
    assert!(structured.warnings.is_empty(), "{:?}", structured.warnings);

    for (stm, owner, why) in [
        (50, 41, "another annotation owns the named stream"),
        (52, 40, "the named stream is no appearance the page draws"),
    ] {
        let other = page(annotated(stm, owner));
        let structured = other.structured_text().expect("a structure tree");
        assert_eq!(structured.plain_text(), "page\n", "{why}: claims nothing");
        assert_eq!(structured.matched, 4, "{why}: `page`");
        assert_eq!(
            structured.orphans, 0,
            "{why}: an appearance is no orphan of the page"
        );
        assert_eq!(structured.unmarked, 0, "{why}");
        assert!(
            structured.warnings.is_empty(),
            "{why}: {:?}",
            structured.warnings
        );
    }
}

/// A producer that puts tagged content in a form and omits the `/Stm` saying
/// so is read leniently — and says which reading it took (ruling 10).
///
/// 14.7.4.2 makes the absent entry mean the page's own stream, and the page's
/// own stream here numbers nothing. Exactly one other stream on the page
/// numbers a sequence 0, so there is one reading rather than a choice between
/// two, and the alternative to taking it is content orphaned for a key the
/// file never wrote.
#[test]
fn a_missing_stm_falls_back_to_the_one_stream_that_has_the_identifier() {
    let page = page(build(
        "",
        "/K 10 0 R",
        "/Fm0 Do\n",
        &format!(
            "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /P /Pg 3 0 R /K [<< /Type /MCR /MCID 0 >>] >>\nendobj\n\
             {}",
            form(
                30,
                "/P << /MCID 0 >> BDC BT /F0 12 Tf 5 40 Td (only) Tj ET EMC"
            ),
        ),
    ));

    let structured = page.structured_text().expect("a structure tree");
    assert_eq!(structured.plain_text(), "only\n");
    assert_eq!(structured.orphans, 0);
    assert_eq!(
        structured.warnings,
        vec![StructureWarning::ContentStreamAssumed { page: 0, mcid: 0 }],
        "the leniency names itself"
    );
}

/// And it is refused when there is a choice: two streams numbering a sequence
/// the same way is the collision `/Stm` exists to resolve, and guessing
/// between them would put a paragraph under the wrong element.
#[test]
fn a_missing_stm_is_refused_when_two_streams_share_the_identifier() {
    let page = page(build(
        "",
        "/K 10 0 R",
        "/Fm0 Do\n/Fm1 Do\n",
        &format!(
            "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /P /Pg 3 0 R /K [<< /Type /MCR /MCID 0 >>] >>\nendobj\n\
             {}{}",
            form(
                30,
                "/P << /MCID 0 >> BDC BT /F0 12 Tf 5 40 Td (alpha) Tj ET EMC"
            ),
            form(
                31,
                "/P << /MCID 0 >> BDC BT /F0 12 Tf 5 20 Td (beta) Tj ET EMC"
            ),
        ),
    ));

    let structured = page.structured_text().expect("a structure tree");
    assert_eq!(
        structured.plain_text(),
        "",
        "neither form's sequence is the one the file named"
    );
    assert_eq!(structured.orphans, 9, "`alpha` and `beta`, both unclaimed");
    assert!(structured.warnings.is_empty(), "{:?}", structured.warnings);
}

/// A `/Stm` that does not name a content stream is a warning naming the
/// element and the object, and the reference is read as though it were absent.
///
/// A stream is always an indirect object (7.3.8), so the font dictionary here
/// names nothing that could hold a marked sequence. Keying the reference on it
/// anyway would make the sequence findable nowhere, which reads as tagging
/// that stopped working rather than as a file that says something impossible.
#[test]
fn a_stm_that_names_no_stream_is_a_warning_and_reads_as_the_page() {
    let content = marked(0, 40, "body");
    let doc = Document::open(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /P /Pg 3 0 R /K [<< /Type /MCR /MCID 0 /Stm 4 0 R >>] >>\nendobj\n",
    ))
    .expect("it opens");

    let tree = doc.structure().expect("a structure tree");
    assert_eq!(
        tree.warnings,
        vec![StructureWarning::ContentStreamNotAStream {
            element: Some(ObjRef::new(11, 0)),
            stream: Some(ObjRef::new(4, 0)),
        }],
    );

    let page = doc.page(0).expect("a page");
    let structured = tree.text_for_page(0, &page.text());
    assert_eq!(
        structured.plain_text(),
        "body\n",
        "and the sequence resolves where an absent /Stm would put it"
    );
    assert_eq!(structured.orphans, 0);
}

/// A `/Stm` should be there only where the sequence is outside the page's own content
/// (Table 324), so one that names a stream of that all the same, wherever the page has its
/// list of them, says what leaving it out would have, and whatever it says owns it.
#[test]
fn a_stm_that_names_the_pages_own_content_reads_as_the_page() {
    let more = marked(1, 20, "more");
    let built = build(
        "",
        "/K 10 0 R",
        &marked(0, 40, "body"),
        &format!(
            "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /P /K << /Type /MCR /MCID 0 /Stm 6 0 R /StmOwn 3 0 R >> >>\nendobj\n\
             12 0 obj\n<< /S /P /K << /Type /MCR /MCID 1 /Stm 40 0 R >> >>\nendobj\n\
             40 0 obj\n<< /Length {} >>\nstream\n{more}\nendstream\nendobj\n\
             41 0 obj\n[6 0 R 40 0 R]\nendobj\n",
            more.len()
        ),
    );
    let built = String::from_utf8(built).expect("it is text");
    for list in ["[6 0 R 40 0 R]", "41 0 R"] {
        let bytes = built.replace("/Contents 6 0 R", &format!("/Contents {list}"));
        let doc = Document::open(bytes.into_bytes()).expect("it opens");
        let tree = doc.structure().expect("a structure tree");
        assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
        let page = doc.page(0).expect("a page");
        let structured = tree.text_for_page(0, &page.text());
        assert_eq!(structured.plain_text(), "body\nmore\n");
        assert_eq!(structured.orphans, 0);
    }
}

/// 14.7.4.2 Table 324 permits `/StmOwn` only beside the `/Stm` it qualifies.
/// One on its own names the owner of a stream nobody named, so it is dropped —
/// with a warning, because dropping it silently would make an unresolvable
/// reference look like an ordinary one.
#[test]
fn a_stream_owner_without_a_stream_is_a_warning_and_is_dropped() {
    let content = marked(0, 40, "body");
    let doc = Document::open(build(
        "",
        "/K 10 0 R",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /P /Pg 3 0 R /K [<< /Type /MCR /MCID 0 /StmOwn 40 0 R >>] >>\nendobj\n\
         40 0 obj\n<< /Type /Annot /Subtype /Widget /Rect [0 0 10 10] >>\nendobj\n",
    ))
    .expect("it opens");

    let tree = doc.structure().expect("a structure tree");
    assert_eq!(
        tree.warnings,
        vec![StructureWarning::StreamOwnerWithoutStream {
            element: Some(ObjRef::new(11, 0)),
            owner: ObjRef::new(40, 0),
        }],
    );

    let page = doc.page(0).expect("a page");
    let structured = tree.text_for_page(0, &page.text());
    assert_eq!(structured.plain_text(), "body\n");
    assert_eq!(structured.orphans, 0);
}

// ---------------------------------------------------------------------------
// ISO 32000-2 14.7.4's namespaces, as another producer may write them
// ---------------------------------------------------------------------------

/// The shapes this crate's writer never produces, read from bytes: a
/// `/RoleMapNS` chain through two namespaces, a bare-name entry, a loop, an
/// `/NS` that is not an indirect reference to a namespace dictionary, and a
/// global `/RoleMap` moving a type that named a namespace, and a type
/// mapped to itself.
///
/// Each answer is either what the errata state or, where they state nothing
/// this build could read, `None` rather than a guess — and each tolerated
/// oddity is named, by the warning its documentation gives it.
#[test]
fn namespaces_another_producer_wrote_are_read_and_their_oddities_named() {
    let content: String = ["a", "b", "c", "d", "e", "f", "g"]
        .iter()
        .enumerate()
        .map(|(at, text)| marked(at as u32, 50 - 8 * at as u32, text))
        .collect();
    let doc = Document::open(build(
        "",
        "/K 10 0 R /Namespaces [20 0 R 21 0 R 22 0 R] /RoleMap << /glob /Sect >>",
        &content,
        "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 17 0 R] >>\nendobj\n\
         11 0 obj\n<< /S /x /NS 20 0 R /Pg 3 0 R /K [0] >>\nendobj\n\
         12 0 obj\n<< /S /bare /NS 20 0 R /Pg 3 0 R /K [1] >>\nendobj\n\
         13 0 obj\n<< /S /loop1 /NS 20 0 R /Pg 3 0 R /K [2] >>\nendobj\n\
         14 0 obj\n<< /S /P /NS << /Type /Namespace /NS (urn:direct) >> /Pg 3 0 R /K [3] >>\nendobj\n\
         15 0 obj\n<< /S /glob /NS 21 0 R /Pg 3 0 R /K [4] >>\nendobj\n\
         16 0 obj\n<< /S /P /NS 23 0 R /Pg 3 0 R /K [5] >>\nendobj\n\
         17 0 obj\n<< /S /same /NS 20 0 R /Pg 3 0 R /K [6] >>\nendobj\n\
         20 0 obj\n<< /Type /Namespace /NS (urn:a)\n\
            /RoleMapNS << /x [/y 21 0 R] /bare /P /loop1 [/loop2 21 0 R] /same [/same 20 0 R] >> >>\nendobj\n\
         21 0 obj\n<< /Type /Namespace /NS (urn:b)\n\
            /RoleMapNS << /y [/H1 22 0 R] /loop2 [/loop1 20 0 R] >> >>\nendobj\n\
         22 0 obj\n<< /Type /Namespace /NS (http://iso.org/pdf/ssn) >>\nendobj\n\
         23 0 obj\n<< /Type /Namespace /RoleMapNS << /P [/H1 22 0 R] >> >>\nendobj\n",
    ))
    .expect("it opens");

    let tree = doc.structure().expect("a structure tree");
    assert_eq!(
        tree.namespaces,
        ["urn:a", "urn:b", "http://iso.org/pdf/ssn"]
    );
    assert_eq!(
        tree.warnings,
        vec![
            StructureWarning::RoleMapLoop {
                role: "loop1".to_string()
            },
            StructureWarning::NamespaceIgnored {
                element: Some(ObjRef::new(14, 0))
            },
            StructureWarning::NamespaceIgnored {
                element: Some(ObjRef::new(16, 0))
            },
        ]
    );

    let by_number = |num: u32| {
        tree.elements()
            .into_iter()
            .find(|element| element.reference == Some(ObjRef::new(num, 0)))
            .cloned()
            .expect("the element was read")
    };
    let read = |num: u32| {
        let element = by_number(num);
        (
            element.namespace,
            element.standard_type,
            element.standard_namespace,
        )
    };
    let some = |uri: &str| Some(uri.to_string());

    // Two hops, `urn:a` to `urn:b` to the 1.7 namespace: EXAMPLE 1's shape.
    assert_eq!(
        read(11),
        (
            some("urn:a"),
            "H1".to_string(),
            some(tinker_pdf::PDF_1_7_NAMESPACE)
        )
    );
    // A bare name: the type is read, the namespace it is in is not said.
    assert_eq!(read(12), (some("urn:a"), "P".to_string(), None));
    // The loop is cut where it closes, as `/RoleMap`'s is.
    assert_eq!(
        read(13),
        (some("urn:a"), "loop2".to_string(), some("urn:b"))
    );
    // A direct dictionary is not Table 355's indirect reference.
    assert_eq!(
        read(14),
        (None, "P".to_string(), some(tinker_pdf::PDF_1_7_NAMESPACE))
    );
    // `urn:b` does not map `glob`; the global map does, into no stated
    // namespace.
    assert_eq!(read(15), (some("urn:b"), "Sect".to_string(), None));
    // A namespace dictionary with no `/NS` names no namespace, and its map
    // maps nothing.
    assert_eq!(
        read(16),
        (None, "P".to_string(), some(tinker_pdf::PDF_1_7_NAMESPACE))
    );
    // Mapped to itself in its own namespace: what it is, and not a loop —
    // the reading `/RoleMap` gives the same entry.
    assert_eq!(read(17), (some("urn:a"), "same".to_string(), some("urn:a")));

    let page = doc.page(0).expect("a page");
    let structured = tree.text_for_page(0, &page.text());
    assert_eq!(structured.plain_text(), "a\nb\nc\nd\ne\nf\ng\n");
    assert_eq!(structured.orphans, 0, "namespaces lose no content");
}

/// **One shared array, read once per element, is an amplification**, and
/// the walk's retention budget is what bounds it: 500 elements naming one
/// `/AF` array of 1 100 entries and 500 naming one `/Headers` array of as many
/// ask for 1 100 000 entries from a file of a few kilobytes. The walk keeps
/// 2^20 of them — the files first, since they come first — says so once, and
/// reads every element all the same.
#[test]
fn shared_header_and_file_arrays_are_retained_within_one_budget() {
    let per_array = 1_100;
    let elements = 500;
    let af: String = "21 0 R ".repeat(per_array);
    let headers: String = "(h) ".repeat(per_array);
    let kids: String = (0..elements)
        .map(|_| "<< /S /P /AF 19 0 R >> ")
        .chain((0..elements).map(|_| "<< /S /TD /A << /O /Table /Headers 20 0 R >> >> "))
        .collect();
    let doc = Document::open(build(
        "",
        "/K 10 0 R",
        "",
        &format!(
            "10 0 obj\n<< /S /Document /K [{kids}] >>\nendobj\n\
             19 0 obj\n[{af}]\nendobj\n\
             20 0 obj\n[{headers}]\nendobj\n\
             21 0 obj\n<< /Type /Filespec /F (x) /AFRelationship /Data >>\nendobj\n"
        ),
    ))
    .expect("it opens");

    let tree = doc.structure().expect("a structure tree");
    assert_eq!(tree.warnings, vec![StructureWarning::ValuesCapped], "once");
    assert_eq!(tree.element_count(), 2 * elements + 1, "every element read");
    let found = tree.elements();
    let files: usize = found.iter().map(|e| e.associated_files.len()).sum();
    let header_ids: usize = found
        .iter()
        .filter_map(|e| e.table.as_ref())
        .map(|t| t.headers.len())
        .sum();
    assert_eq!(files, elements * per_array, "the files came first, and fit");
    assert_eq!(
        files + header_ids,
        1 << 20,
        "exactly the budget, and no more"
    );
}

/// **A shared `/A` array is visited once per element**, and the walk's values
/// budget bounds the visits as it bounds what `/Headers` and `/AF` keep: five
/// elements naming one array of 250 000 attribute objects ask for 1 250 000
/// visits, each a resolution and a look at `/O`, from a file of under 2 MB.
/// The array's one `/Table` object is its last entry, so an element whose
/// visit the budget cut short says so by having no table attributes.
///
/// Before the budget covered `/A`, sixteen elements naming an array of 2^20
/// took nine seconds and said nothing; 2^18 of them would take two days.
#[test]
fn a_shared_attribute_array_is_visited_within_the_walks_values_budget() {
    let per_array = 250_000;
    let elements = 5;
    let layout = "21 0 R ".repeat(per_array - 1);
    let kids: String = (0..elements).map(|_| "<< /S /TH /A 19 0 R >> ").collect();
    let doc = Document::open(build(
        "",
        "/K 10 0 R",
        "",
        &format!(
            "10 0 obj\n<< /S /Table /K [{kids}] >>\nendobj\n\
             19 0 obj\n[{layout} 20 0 R]\nendobj\n\
             20 0 obj\n<< /O /Table /Scope /Row >>\nendobj\n\
             21 0 obj\n<< /O /Layout /Placement /Block >>\nendobj\n"
        ),
    ))
    .expect("it opens");

    let tree = doc.structure().expect("a structure tree");
    assert_eq!(tree.warnings, vec![StructureWarning::ValuesCapped], "once");
    assert_eq!(tree.element_count(), elements + 1, "every element read");
    let scopes: Vec<bool> = tree
        .elements()
        .into_iter()
        .filter(|element| element.raw_type == "TH")
        .map(|element| element.table.is_some())
        .collect();
    let paid = tinker_pdf::structure::MAX_STRUCTURE_VALUES / per_array;
    assert_eq!(paid, 4);
    assert_eq!(
        scopes,
        [true, true, true, true, false],
        "the budget paid for four whole visits and cut the fifth short"
    );
}

/// **A shared namespace URI is copied once per element**, and the walk's copy
/// budget bounds it: seventy elements, each in a namespace dictionary of its
/// own, every one of which names one `/NS` string of a mebibyte — 70 MiB of
/// copies from a file of about one. The walk copies what the budget pays for,
/// says so once naming the element it stopped at, and reads every element's
/// type all the same.
///
/// The seventy dictionaries also share one `/RoleMapNS` of four thousand
/// entries, which the walk used to copy once per dictionary — a 269 KB file
/// asked for 650 MB that way. It is now looked up a type at a time and never
/// copied, so it costs this budget nothing; what the test can see of that is
/// that every element's type still resolves through the map's last entry.
#[test]
fn a_shared_namespace_is_copied_within_the_walks_copy_budget() {
    let elements: u32 = 70;
    let uri_len: usize = 1 << 20;
    let ssn = "http://iso.org/pdf/ssn";
    let map: String = (0..4_000).map(|i| format!("/t{i} [/P 22 0 R] ")).collect();
    let kids: String = (0..elements).map(|i| format!("{} 0 R ", 100 + i)).collect();
    let mut objects = format!(
        "10 0 obj\n<< /S /Document /K [{kids}] >>\nendobj\n\
         20 0 obj\n<< {map}>>\nendobj\n\
         21 0 obj\n({})\nendobj\n\
         22 0 obj\n<< /Type /Namespace /NS ({ssn}) >>\nendobj\n",
        "a".repeat(uri_len)
    );
    for i in 0..elements {
        objects.push_str(&format!(
            "{} 0 obj\n<< /S /t3999 /P 10 0 R /NS {} 0 R >>\nendobj\n\
             {} 0 obj\n<< /Type /Namespace /NS 21 0 R /RoleMapNS 20 0 R >>\nendobj\n",
            100 + i,
            200 + i,
            200 + i,
        ));
    }
    let bytes = build("", "/K 10 0 R /Namespaces [22 0 R 200 0 R]", "", &objects);
    assert!(bytes.len() < 1_200_000, "a file of {} bytes", bytes.len());
    let doc = Document::open(bytes).expect("it opens");

    let tree = doc.structure().expect("a structure tree");
    // Each whole element costs its own namespace's URI and the URI of the
    // namespace its type landed in.
    let whole = tinker_pdf::structure::MAX_STRUCTURE_BYTES / (uri_len + ssn.len());
    assert_eq!(whole, 63);
    assert_eq!(
        tree.warnings,
        vec![StructureWarning::BytesCapped {
            element: Some(ObjRef::new(100 + whole as u32, 0))
        }],
        "once, naming the element the budget ran out at"
    );
    let found = tree.elements();
    let named: Vec<&tinker_pdf::StructElement> = found
        .iter()
        .copied()
        .filter(|element| element.raw_type == "t3999")
        .collect();
    assert_eq!(named.len(), elements as usize, "every element read");
    assert!(
        named.iter().all(|element| element.standard_type == "P"
            && element.standard_namespace.as_deref() == Some(ssn)),
        "every type resolved through the shared map"
    );
    let copied = named
        .iter()
        .filter(|element| element.namespace.is_some())
        .count();
    assert_eq!(copied, whole, "the URIs the budget paid for, and no more");
    assert_eq!(
        tree.namespaces,
        [ssn],
        "the root's list is read within what was left"
    );
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}
