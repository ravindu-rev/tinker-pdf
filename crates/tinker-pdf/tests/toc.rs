//! A table of contents made of a document's outline
//! (`docs/features/editing.md`, *A table of contents*).
//!
//! The contents are read back as a reader of the saved file has them: the
//! text of their pages against the outline's own titles and the places its
//! entries go to, their links against the outline's destinations, and their
//! structure against the rules a tagged document is held to.

use tinker_pdf::toc::{TableOfContents, TocError};
use tinker_pdf::typeset::{TextFont, TextStyle};
use tinker_pdf::{
    Action, ArchivalLevel, ArchivalPart, ArchivalProfile, DestKind, Destination, DeviceSpace,
    Document, DocumentBuilder, DocumentEditor, LabelStyle, OutlineEntry, OutlineItem,
    PageLabelRange, ReadingDirection, RenderOptions, StructKid, Target, TextChar,
    ViewerPreferences, WriteMode, WriteOptions,
};

mod pdfa_support;
mod render_support;
use render_support::pixel;
mod written_support;
use written_support::{authored, rewritten};

/// How large the pages of the documents here are, and how far in the contents
/// start and end.
const SIZE: (f64, f64) = (300.0, 400.0);
const MARGIN: f64 = 36.0;

/// A committed face, whole.
fn face() -> TextFont {
    let path = "../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf";
    let path = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
    TextFont::new(std::fs::read(path).expect("a committed face")).expect("a face")
}

/// Contents in the face at 10 points, with the margins the tests count from.
fn contents() -> TableOfContents {
    let mut contents = TableOfContents::new(&TextStyle::new(&face(), 10.0));
    contents.margins = [MARGIN; 4];
    contents
}

fn entry(title: &str, target: Option<Target>, children: Vec<OutlineEntry>) -> OutlineEntry {
    OutlineEntry {
        title: title.to_owned(),
        target,
        open: false,
        children,
        ..OutlineEntry::default()
    }
}

/// The top of page `index`.
fn to(index: u32) -> Option<Target> {
    let (left, top, zoom) = (Some(0.0), Some(SIZE.1), None);
    let view = DestKind::Xyz { left, top, zoom };
    Some(Target::Page { index, view })
}

/// `count` pages, each saying its number, and `outline`.
fn book(label: &str, count: u32, outline: Vec<OutlineEntry>) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F", b"Helvetica");
    for page in 0..count {
        builder.add_page(SIZE.0, SIZE.1, |drawn| {
            drawn.text(b"F", 12.0, 40.0, 40.0, &format!("Page {page}"));
        });
    }
    assert!(builder.add_named_destination(b"appendix", count - 1, DestKind::Fit));
    assert!(builder.set_outline(outline));
    authored(label, builder.finish())
}

/// Three levels, one entry that only groups those under it, one named
/// destination and one that leaves the document.
fn handbook() -> Vec<OutlineEntry> {
    vec![
        entry("Preface", to(1), vec![]),
        entry(
            "Part One: Überblick",
            None,
            vec![
                entry(
                    "Getting started",
                    to(2),
                    vec![entry("Installation", to(3), vec![])],
                ),
                entry("Méthodes & outils", to(4), vec![]),
            ],
        ),
        entry(
            "Appendix",
            Some(Target::Named(b"appendix".to_vec())),
            vec![],
        ),
        entry(
            "The project's site",
            Some(Target::Uri("https://example.org/".to_owned())),
            vec![],
        ),
    ]
}

/// `editor`'s document saved whole, and read again.
#[track_caller]
fn saved(label: &str, document: &Document, editor: &DocumentEditor) -> Document {
    let options = WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    };
    let input = document.cos().bytes().to_vec();
    rewritten(label, input, editor.save(&options))
}

/// The lines page `index` reads as.
fn lines(document: &Document, index: u32) -> Vec<String> {
    let text = document.page(index).expect("the page").text().plain_text();
    text.lines().map(str::to_owned).collect()
}

/// The characters page `index` draws, without those reading it adds.
fn chars(document: &Document, index: u32) -> Vec<TextChar> {
    let text = document.page(index).expect("the page").text();
    let chars = text.lines().into_iter().flat_map(|line| &line.chars);
    chars.filter(|c| !c.inserted).cloned().collect()
}

/// The outline, each entry with how many it is under.
fn outline(document: &Document) -> Vec<(u32, OutlineItem)> {
    let outline = document.outline();
    let entries = OutlineItem::flatten(&outline).into_iter();
    entries.map(|(depth, item)| (depth, item.clone())).collect()
}

/// The page `destination` is, by its place.
fn place(document: &Document, destination: &Destination) -> Option<u32> {
    let resolver = tinker_pdf_cos::Resolver::new(document.cos());
    let explicit = match destination {
        Destination::Named(name) => resolver.resolve_named(name)?,
        other => other.clone(),
    };
    match explicit {
        Destination::Explicit { page_index, .. } => page_index,
        _ => None,
    }
}

/// From where to where across the page characters are.
fn across<'a>(chars: impl IntoIterator<Item = &'a TextChar>) -> (f64, f64) {
    let bounds = chars.into_iter().map(|c| c.quad.bounds());
    bounds.fold((f64::MAX, f64::MIN), |(from, to), (x0, _, x1, _)| {
        (from.min(x0), to.max(x1))
    })
}

#[test]
fn the_contents_page_reads_as_the_outline() {
    let document = book("a handbook", 6, handbook());
    let mut contents = contents();
    let heading = TextStyle::new(&face(), 16.0);
    contents.heading = Some(("Contents".to_owned(), heading));
    let mut editor = document.editor();
    let inserted = contents.insert(&mut editor, 1).expect("an outline");
    assert_eq!((inserted.pages, inserted.entries), (1..2, 7));
    assert_eq!(inserted.missing, []);

    let made = saved("a handbook with contents", &document, &editor);
    assert_eq!(made.page_count(), 7);
    assert_eq!(lines(&made, 0), ["Page 0"]);
    assert_eq!(lines(&made, 2), ["Page 1"], "after the contents");
    // Each entry as the outline of the file has it now.
    let entries = outline(&made);
    let expected = entries.iter().map(|(_, item)| {
        let place = item.destination.as_ref().and_then(|to| place(&made, to));
        match place {
            Some(page) => format!("{} {}", item.title, page + 1),
            None => item.title.clone(),
        }
    });
    let expected: Vec<String> = [String::from("Contents")]
        .into_iter()
        .chain(expected)
        .collect();
    assert_eq!(lines(&made, 1), expected);
    assert_eq!(
        expected[1..],
        [
            "Preface 3",
            "Part One: Überblick",
            "Getting started 4",
            "Installation 5",
            "Méthodes & outils 6",
            "Appendix 7",
            "The project's site"
        ]
    );

    // An entry starts as far in as its level, and its number ends where the
    // text does; between the two stands a dot every five points.
    let page = made.page(1).expect("the contents");
    let text = page.text();
    let bitmap = page.render(&RenderOptions {
        scale: 4.0,
        ..RenderOptions::default()
    });
    let mut read = text.lines().into_iter();
    assert_eq!(read.next().map(|line| line.text.as_str()), Some("Contents"));
    for (line, (depth, item)) in read.zip(&entries) {
        let drawn: Vec<&TextChar> = line.chars.iter().filter(|c| !c.inserted).collect();
        let start = drawn[0].origin.0;
        assert!(
            (start - (MARGIN + 18.0 * f64::from(*depth))).abs() < 0.01,
            "{start}"
        );
        let numbered = item.destination.as_ref().and_then(|to| place(&made, to));
        let Some(number) = numbered.map(|page| (page + 1).to_string()) else {
            continue;
        };
        let (title, digits) = drawn.split_at(drawn.len() - number.len());
        let (_, ended) = across(title.iter().copied());
        let (from, to) = across(digits.iter().copied());
        assert!((to - (SIZE.0 - MARGIN)).abs() < 0.01, "{to}");
        let up = SIZE.1 - (drawn[0].origin.1 + 0.5);
        let mut dots = 0;
        for step in 1..60 {
            let at = SIZE.0 - MARGIN - 5.0 * f64::from(step);
            if at < ended + 3.5 || at > from - 3.5 {
                continue;
            }
            let dark = |x: f64| pixel(&bitmap, (x * 4.0) as u32, (up * 4.0) as u32).0 < 128;
            assert!(dark(at), "a dot at {at} of {}", item.title);
            assert!(!dark(at + 2.5), "nothing at {} of {}", at + 2.5, item.title);
            dots += 1;
        }
        assert!(dots > 20, "{dots} dots of {}", item.title);
    }
}

/// Where a document has labels, they are the numbers of its pages, and each
/// page has the one it had.
#[test]
fn a_labelled_page_is_named_by_its_label() {
    let plain = book("a book to label", 5, handbook());
    let mut editor = plain.editor();
    let range = |first_page, style, start| PageLabelRange {
        first_page,
        style,
        prefix: None,
        start,
    };
    let ranges = [
        range(0, LabelStyle::None, 1),
        range(1, LabelStyle::RomanLower, 5),
        range(3, LabelStyle::Decimal, 1),
    ];
    editor.set_page_labels(&ranges).expect("writable");
    let document = saved("a labelled book", &plain, &editor);
    assert_eq!(document.page_labels(), ["", "v", "vi", "1", "2"]);

    let mut editor = document.editor();
    contents().insert(&mut editor, 2).expect("an outline");
    let made = saved("a labelled book with contents", &document, &editor);
    assert_eq!(made.page_labels(), ["", "v", "", "vi", "1", "2"]);
    assert_eq!(
        lines(&made, 2),
        [
            "Preface v",
            "Part One: Überblick",
            "Getting started vi",
            "Installation 1",
            "Méthodes & outils 2",
            "Appendix 2",
            "The project's site"
        ]
    );
}

#[test]
fn entries_link_to_their_targets() {
    // Sections enough for three pages of contents before the ninth page: the
    // pages they push on have numbers of three digits where they had two.
    let chapters = (0..30u32).map(|chapter| {
        let sections = (1..4u32).map(|section| {
            let title = format!("Section {}.{section}", chapter + 1);
            entry(&title, to(chapter * 3 + section), vec![])
        });
        let title = format!("Chapter {}", chapter + 1);
        entry(&title, to(chapter * 3 + 1), sections.collect())
    });
    let mut wanted: Vec<OutlineEntry> = chapters.collect();
    wanted.extend(handbook());
    let document = book("a long book", 98, wanted);
    let mut editor = document.editor();
    let inserted = contents().insert(&mut editor, 9).expect("an outline");
    assert_eq!((inserted.pages.clone(), inserted.entries), (9..14, 127));

    let made = saved("a long book with contents", &document, &editor);
    assert_eq!(made.page_count(), 103);
    let entries = outline(&made);
    let mut at = entries.iter();
    for index in inserted.pages {
        let read = chars(&made, index);
        let page = tinker_pdf_cos::pages::at(made.cos(), index).expect("the page");
        for link in tinker_pdf_cos::links(made.cos(), page.reference) {
            // An entry that goes nowhere has no link.
            let (_, item) = at
                .by_ref()
                .find(|(_, item)| item.destination.is_some())
                .expect("a link an entry");
            let destination = item.destination.clone().expect("found by it");
            let numbered = place(&made, &destination);
            let goes_to = match destination {
                Destination::Uri(uri) => Action::Uri(uri),
                other => Action::GoTo(other),
            };
            assert_eq!(link.target, Some(goes_to), "{}", item.title);
            // It covers what the entry says and nothing of its neighbours.
            let (across, up) = (link.rect.x0..=link.rect.x1, link.rect.y0..=link.rect.y1);
            let inside = |c: &&TextChar| {
                let (x0, y0, x1, y1) = c.quad.bounds();
                across.contains(&((x0 + x1) / 2.0)) && up.contains(&((y0 + y1) / 2.0))
            };
            let covered = read.iter().filter(inside).map(|c| c.text.as_str());
            let covered: String = covered.collect();
            let said = match numbered {
                Some(page) => format!("{} {}", item.title, page + 1),
                None => item.title.clone(),
            };
            assert_eq!(covered, said);
        }
    }
    assert_eq!(at.count(), 0, "every entry has its link");
    // Page 9 of the book is the fifteenth of the file, and says so.
    let section = entries.iter().find(|(_, item)| item.title == "Section 3.3");
    let destination = section.and_then(|(_, item)| item.destination.clone());
    assert_eq!(destination.and_then(|to| place(&made, &to)), Some(14));
    assert_eq!(lines(&made, 14), ["Page 9"]);

    // One font on every page of the contents is one font of the file.
    let fonts = |document: &Document| {
        let cos = document.cos();
        let program = cos.intern(b"FontFile2");
        (1..=cos.max_object_number())
            .filter_map(|number| cos.get(tinker_pdf::ObjRef::new(number, 0)).ok())
            .filter(|object| {
                object
                    .as_dict()
                    .is_some_and(|dict| dict.get(program).is_some())
            })
            .count()
    };
    assert_eq!((fonts(&document), fonts(&made)), (0, 1));
}

/// A title longer than a line goes on under where it started, clear of the
/// numbers, and one longer than a page on the next.
#[test]
fn a_long_title_goes_on_under_itself() {
    let words = |count: usize| vec!["words"; count].join(" ");
    let outline = vec![
        entry("Short", to(0), vec![entry(&words(12), to(1), vec![])]),
        entry(&words(1500), to(1), vec![]),
        entry("Last", to(0), vec![]),
    ];
    let document = book("a book of long titles", 2, outline);
    let mut editor = document.editor();
    let inserted = contents().insert(&mut editor, 2).expect("an outline");
    let pages = inserted.pages.clone();
    assert_eq!(pages.start, 2, "after the last page");
    assert!(pages.len() > 2, "{pages:?}");
    let made = saved("a book of long titles with contents", &document, &editor);

    let first = made.page(2).expect("the contents").text();
    let second_level: Vec<String> = first.lines()[1..]
        .iter()
        .take_while(|line| line.chars[0].origin.0 > MARGIN + 17.0)
        .map(|line| line.text.clone())
        .collect();
    assert!(second_level.len() > 1, "{second_level:?}");
    // The space a line is broken at is drawn where it ends.
    assert_eq!(second_level.concat(), format!("{} 2", words(12)));

    // The text of all the pages is the entries, and no letter of a title is in
    // the column of the numbers.
    let mut text = Vec::new();
    for index in pages.clone() {
        let read = chars(&made, index);
        for c in read
            .iter()
            .filter(|c| c.text.chars().all(char::is_alphabetic))
        {
            assert!(across([c]).1 < SIZE.0 - MARGIN - 10.0, "{c:?}");
        }
        text.extend(lines(&made, index));
    }
    let expected = format!("Short 1 {} 2 {} 2 Last 1", words(12), words(1500));
    let read: Vec<&str> = text.iter().map(|line| line.trim_end()).collect();
    assert_eq!(read.join(" "), expected);
    // The part on each page is a link of its own.
    let parts: usize = pages
        .map(|index| made.page(index).expect("the page").links().len())
        .sum();
    assert_eq!(parts, 4 + inserted.pages.len() - 1);
}

/// Read from the right, the titles start at the right and the numbers stand
/// at the left.
#[test]
fn contents_of_a_right_to_left_document_are_mirrored() {
    let outline = vec![entry(
        "מבוא",
        to(0),
        vec![entry("פרק ראשון", to(1), vec![])],
    )];
    let plain = book("a Hebrew book", 2, outline);
    let mut editor = plain.editor();
    let preferences = ViewerPreferences {
        direction: Some(ReadingDirection::RightToLeft),
        ..ViewerPreferences::default()
    };
    assert!(editor.set_viewer_preferences(&preferences));
    let document = saved("a Hebrew book that says so", &plain, &editor);
    let mut editor = document.editor();
    contents().insert(&mut editor, 0).expect("an outline");
    let made = saved("a Hebrew book with contents", &document, &editor);

    let read = chars(&made, 0);
    let of = |wanted: &str| across(read.iter().filter(|c| wanted.contains(&c.text)));
    let right = SIZE.0 - MARGIN;
    assert!((of("מ").1 - right).abs() < 0.01, "{:?}", of("מ"));
    assert!((of("פ").1 - (right - 18.0)).abs() < 0.01, "{:?}", of("פ"));
    for number in ["2", "3"] {
        assert!((of(number).0 - MARGIN).abs() < 0.01, "{:?}", of(number));
    }
    assert_eq!(lines(&made, 0), ["מבוא 2", "פרק ראשון 3"]);
}

/// The contents of a tagged document are in its structure, where they are
/// read, and break none of the rules it kept.
#[test]
fn contents_are_tagged_in_a_tagged_document() {
    let mut builder = DocumentBuilder::new();
    builder.set_language("en");
    builder.add_base_font(b"F", b"Helvetica");
    for page in 0..4 {
        builder.add_page(SIZE.0, SIZE.1, |drawn| {
            drawn.tagged(b"P", |drawn| {
                drawn.text(b"F", 12.0, 40.0, 40.0, &format!("Page {page}"));
            });
        });
    }
    assert!(builder.add_named_destination(b"appendix", 3, DestKind::Fit));
    let mut outline = handbook();
    outline.remove(1).children.truncate(1);
    outline.insert(1, entry("One", to(1), vec![entry("Two", to(2), vec![])]));
    assert!(builder.set_outline(outline));
    let document = authored("a tagged book", builder.finish());
    let kinds = |document: &Document| {
        let findings = document.validate_pdfua().findings.into_iter();
        findings.map(|finding| finding.kind).collect::<Vec<_>>()
    };

    let mut contents = contents();
    let heading = TextStyle::new(&face(), 16.0);
    contents.heading = Some(("Contents".to_owned(), heading));
    let mut editor = document.editor();
    let inserted = contents.insert(&mut editor, 1).expect("an outline");
    assert_eq!(inserted.pages, 1..2);
    let made = saved("a tagged book with contents", &document, &editor);
    assert_eq!(kinds(&made), kinds(&document));

    let tree = made.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    let read = tree.text_for_page(1, &made.page(1).expect("the contents").text());
    assert_eq!((read.orphans, read.warnings.len()), (0, 0));
    let mut order = Vec::new();
    outline_of(&tree.kids, 0, &mut order);
    assert_eq!(
        order,
        [
            "Document",
            " P",
            " TOC",
            "  Caption",
            "  TOCI",
            "   Reference",
            "    Link +",
            "  TOCI",
            "   Reference",
            "    Link +",
            "   TOC",
            "    TOCI",
            "     Reference",
            "      Link +",
            "  TOCI",
            "   Reference",
            "    Link +",
            "  TOCI",
            "   Reference",
            "    Link +",
            " P",
            " P",
            " P"
        ]
    );
}

/// Each element of the tree on a line, set in as far as it is deep, a `+`
/// after one that holds an annotation.
fn outline_of(kids: &[StructKid], depth: usize, out: &mut Vec<String>) {
    for kid in kids {
        let StructKid::Element(element) = kid else {
            continue;
        };
        let annotated = element
            .kids
            .iter()
            .any(|kid| matches!(kid, StructKid::Object(_)));
        let mark = if annotated { " +" } else { "" };
        out.push(format!(
            "{}{}{mark}",
            " ".repeat(depth),
            element.standard_type
        ));
        outline_of(&element.kids, depth + 1, out);
    }
}

/// Contents drawn into a document that claims to be PDF/A leave it one.
#[test]
fn contents_keep_an_archival_claim() {
    for part in [ArchivalPart::One, ArchivalPart::Two] {
        let mut builder = DocumentBuilder::archival(ArchivalProfile {
            part,
            level: Some(ArchivalLevel::B),
            destination_profile: pdfa_support::srgb_like(),
            destination_space: DeviceSpace::Rgb,
            output_condition: "Custom".to_owned(),
            language: None,
        });
        builder.add_page(SIZE.0, SIZE.1, |page| page.raw(b"0 0 1 rg 9 9 9 9 re f"));
        assert!(builder.set_outline(vec![entry("Only", to(0), vec![])]));
        let made = builder.finish_archival().expect("nothing is refused");
        let document = authored("an archival page", made);
        let mut editor = document.editor();
        contents().insert(&mut editor, 0).expect("an outline");
        let made = saved("an archival page with contents", &document, &editor);
        assert_eq!(lines(&made, 0), ["Only 2"]);
        let verdict = made.validate_pdfa();
        assert!(verdict.findings.is_empty(), "{:?}", verdict.findings);
    }
}

/// What cannot be made is refused by name, and changes nothing.
#[test]
fn contents_that_cannot_be_made_are_refused() {
    let refused = |document: &Document, contents: &TableOfContents, index: u32| {
        let mut editor = document.editor();
        let refusal = contents.insert(&mut editor, index).expect_err("refused");
        assert!(!editor.is_dirty(), "{refusal}");
        refusal
    };
    let silent = book("a book with no outline", 1, vec![]);
    assert!(matches!(
        refused(&silent, &contents(), 0),
        TocError::NoOutline
    ));
    let document = book("a handbook", 6, handbook());
    assert!(matches!(
        refused(&document, &contents(), 7),
        TocError::NoSuchPlace { index: 7, pages: 6 }
    ));
    let mut none = contents();
    none.levels = Some(0);
    assert!(matches!(refused(&document, &none, 0), TocError::NoOutline));
    let mut narrow = contents();
    narrow.margins = [150.0; 4];
    assert!(matches!(refused(&document, &narrow, 0), TocError::NoRoom));
    narrow.margins = [130.0; 4];
    assert!(matches!(refused(&document, &narrow, 0), TocError::NoRoom));
    let mut low = contents();
    low.margins = [36.0, 190.0, 36.0, 205.0];
    assert!(matches!(refused(&document, &low, 0), TocError::NoRoom));
    for size in [f64::NAN, 0.0, -1.0] {
        let mut unsized_ = contents();
        unsized_.styles[0].size = size;
        assert!(
            matches!(refused(&document, &unsized_, 0), TocError::NoRoom),
            "{size}"
        );
    }

    // Fewer levels are fewer entries.
    let mut one = contents();
    one.levels = Some(1);
    let mut editor = document.editor();
    assert_eq!(one.insert(&mut editor, 0).expect("an outline").entries, 4);
}
