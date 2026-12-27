//! Pages of every format the engine opens put into a PDF
//! (`docs/design/merge.md`).
//!
//! What opens as a document is a PDF already: a book, a comic, a drawing or a
//! picture is laid out into one as it is opened, and `Merge` takes that one as
//! it takes any. What these tests hold is that nothing of a page is lost on the
//! way. Each page put in is held to the page of the opened document it came
//! from, for what it draws, what it says and where its links lead, and the pages
//! around it to what they were.

#![cfg(feature = "full")]

mod cbz_support;
mod embed_support;
mod render_support;
mod written_support;

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use cbz_support::{distinct_pixels, rgb_png, zip, Damage, ZipFile};
use embed_support::{provider, Face};
use render_support::{curvy_font, ink, same_picture};
use tinker_pdf::write::{save, SaveOptions};
use tinker_pdf::{
    Action, Bitmap, DestKind, Destination, Document, FontEmbedding, FontProvider, Merge,
    MergeOptions, MergeWarning, MergeWarningKind, Merged, OpenOptions, OutlineItem, Page,
    RenderOptions, SimpleFontProvider, WriteMode, WriteOptions,
};
use written_support::{rewritten, synthesised};

/// Pixels that are not white: what says that two pictures compared are of
/// something. Two blank pages are equal whatever was to be on them.
const LEAST_INK: usize = 200;

/// The face every text here is drawn in that embeds none. A page set in a face
/// the file does not hold draws no text without one, so without it the pages
/// of the books would be compared blank.
fn face() -> Arc<dyn FontProvider> {
    Arc::new(SimpleFontProvider::new(curvy_font()))
}

fn drawn(page: &Page) -> Bitmap {
    page.render(&RenderOptions::default())
}

/// Where a link or an outline item leads.
#[derive(Clone, Debug, PartialEq)]
enum Leads {
    /// To the page of its own document at the index, shown as said.
    Page(u32, DestKind),
    /// Out of the document, or nowhere.
    Elsewhere(Option<Action>),
}

/// What a page is held to.
struct Says {
    picture: Bitmap,
    text: String,
    links: Vec<([f64; 4], Leads)>,
}

/// A document to put in, and what each page and its outline say.
struct Opened {
    /// What it was read from.
    format: &'static str,
    document: Document,
    pages: Vec<Says>,
    outline: Vec<(u32, String, Leads)>,
    /// Whether its pages are tagged.
    tagged: bool,
}

/// Where `target` leads, `own` saying which page of its own document each page
/// of the document read is.
fn leads(target: Option<&Action>, own: &impl Fn(u32) -> Option<u32>) -> Leads {
    match target {
        Some(Action::GoTo(Destination::Explicit {
            page_index: Some(page),
            kind,
            ..
        })) => match own(*page) {
            Some(page) => Leads::Page(page, *kind),
            None => panic!("it leads to page {page}, which is another document's"),
        },
        other => Leads::Elsewhere(other.cloned()),
    }
}

fn says(page: &Page, own: &impl Fn(u32) -> Option<u32>) -> Says {
    Says {
        picture: drawn(page),
        text: page.text().plain_text(),
        links: page
            .links()
            .iter()
            .map(|link| {
                let area = link.rect;
                let area = [area.x0, area.y0, area.x1, area.y1];
                (area, leads(link.target.as_ref(), own))
            })
            .collect(),
    }
}

/// The items of `document`'s outline that `own` says the page of, in order.
fn outlined(document: &Document, own: &impl Fn(u32) -> Option<u32>) -> Vec<(u32, String, Leads)> {
    OutlineItem::flatten(&document.outline())
        .into_iter()
        .filter_map(|(depth, item)| match &item.destination {
            Some(Destination::Explicit {
                page_index: Some(page),
                kind,
                ..
            }) => own(*page).map(|page| (depth, item.title.clone(), Leads::Page(page, *kind))),
            other => panic!("the item {:?} leads to {other:?}", item.title),
        })
        .collect()
}

impl Opened {
    fn new(format: &'static str, document: Document) -> Opened {
        Opened::with_faces(format, document.with_fonts(face()))
    }

    /// `document` drawn with the faces it has.
    fn with_faces(format: &'static str, document: Document) -> Opened {
        let own = |page| Some(page);
        let pages = (0..document.page_count())
            .map(|page| says(&document.page(page).expect("a page"), &own))
            .collect();
        Opened {
            format,
            pages,
            outline: outlined(&document, &own),
            tagged: document.structure().is_some(),
            document,
        }
    }

    /// Holds the pages of `whole` that `here` says are this document's to what
    /// they are in it.
    fn held(&self, what: &str, whole: &Document, here: &impl Fn(u32) -> Option<u32>) {
        let format = self.format;
        let mut met = 0;
        for at in 0..whole.page_count() {
            let Some(page) = here(at) else {
                continue;
            };
            let what = format!("{what}: {format}, page {page}");
            let read = says(&whole.page(at).expect("a page"), here);
            let said = &self.pages[page as usize];
            assert_eq!(read.picture.warnings, said.picture.warnings, "{what}");
            same_picture(said.picture.clone(), read.picture, &what);
            assert_eq!(read.text, said.text, "{what}");
            assert_eq!(read.links, said.links, "{what}");
            met += 1;
        }
        assert_eq!(met, self.pages.len(), "{what}: {format}");
        assert_eq!(outlined(whole, here), self.outline, "{what}: {format}");
    }
}

/// Words enough for more than one page.
fn words(count: usize) -> String {
    "lorem ipsum dolor sit amet consectetur adipiscing elit ".repeat(count)
}

/// An FB2 book of a chapter that refers to a note.
fn noted_book() -> String {
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
            "<FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\" ",
            "xmlns:l=\"http://www.w3.org/1999/xlink\">\n",
            "<description><title-info><genre>prose</genre>",
            "<author><nickname>Somebody</nickname></author>",
            "<book-title>Noted</book-title><lang>en</lang></title-info></description>",
            "<body><section><title><p>A chapter</p></title>",
            "<p>It says so<a l:href=\"#n1\" type=\"note\">[1]</a>.</p><p>{words}</p>",
            "</section></body>",
            "<body name=\"notes\"><section id=\"n1\"><title><p>1</p></title>",
            "<p>The note itself.</p></section></body></FictionBook>\n"
        ),
        words = words(60)
    )
}

/// A document of each format, each with what its reader can give it: pages
/// enough for a link to lead to another, words, pictures, paint and a face of
/// its own.
fn converted() -> Vec<Opened> {
    let picture = |width, height| rgb_png(width, height, &distinct_pixels(width, height));
    let comic = zip(
        &[
            ZipFile::stored("1.png", &picture(40, 30)),
            ZipFile::deflated("2.png", &picture(24, 50)),
        ],
        Damage::None,
    );
    let drawing = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"120\" height=\"90\">",
        "<linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"#c00\"/>",
        "<stop offset=\"1\" stop-color=\"#00c\"/></linearGradient>",
        "<rect x=\"10\" y=\"10\" width=\"70\" height=\"40\" fill=\"url(#g)\"/>",
        "<circle cx=\"80\" cy=\"45\" r=\"25\" fill=\"#0a0\" opacity=\"0.5\"/>",
        "<text x=\"10\" y=\"80\" font-size=\"14\">Words</text></svg>"
    );
    // No `<html>`, an attribute with no quotes and paragraphs nothing ends:
    // HTML that is not XML.
    let page = format!(
        concat!(
            "<!DOCTYPE html><title>A page</title><h1 id=top>A page</h1>",
            "<p><a href=\"#far\">on</a> and <a href=\"https://example.com/\">out</a>",
            "<p>{words}<p id=far>Far. {words}<p><a href=\"#top\">back</a>"
        ),
        words = words(60)
    );
    let notes = format!(
        "# Notes\n\n{}\n\n## More\n\n{}\n\n[back](#notes), [out](https://example.com/)\n",
        words(60),
        words(60)
    );
    let opens = |bytes: &[u8]| Document::open(bytes).expect("it opens");
    vec![
        ("EPUB", opens(include_bytes!("epub/pandoc-book-cover.epub"))),
        ("XPS", opens(include_bytes!("xps/wpf-three-pages.xps"))),
        (
            "XPS with a face of its own",
            opens(include_bytes!("xps/wpf-image-and-text.xps")),
        ),
        ("CBZ", opens(&comic)),
        ("SVG", opens(drawing.as_bytes())),
        ("HTML", opens(page.as_bytes())),
        (
            "Markdown",
            Document::open_markdown(notes.into_bytes(), &OpenOptions::default()).expect("it opens"),
        ),
        ("FB2", opens(noted_book().as_bytes())),
        ("PNG", opens(&picture(32, 20))),
    ]
    .into_iter()
    .map(|(format, document)| Opened::new(format, synthesised(format, document)))
    .collect()
}

/// The PDF pages are put into: six pages, each a heading of an outline.
fn host() -> (Vec<u8>, Opened) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/outline-3level.pdf");
    let bytes = std::fs::read(path).expect("the fixture is there");
    let document = Document::open(&*bytes).expect("the fixture opens");
    (bytes, Opened::new("the PDF", document))
}

/// Which page of its own document each page of a joined one is, for one put in
/// whose `pages` pages stand from `from` on.
fn put_in(from: u32, pages: u32) -> impl Fn(u32) -> Option<u32> {
    move |page| page.checked_sub(from).filter(|page| *page < pages)
}

/// The same for the document they were put into, those at `others` not its own.
fn around(others: Range<u32>) -> impl Fn(u32) -> Option<u32> {
    move |page| match page {
        page if page < others.start => Some(page),
        page if page >= others.end => Some(page - (others.end - others.start)),
        _ => None,
    }
}

/// What is told of a document put into one that does not say that it is tagged:
/// that this one does, where it does.
fn told(document: usize, opened: &Opened) -> Vec<MergeWarning> {
    let kind = MergeWarningKind::Tagging { marked: true };
    Vec::from_iter(opened.tagged.then_some(MergeWarning { document, kind }))
}

/// **What is put in is the opened document's pages** (ED-42.1): a page of an
/// EPUB, an XPS document, a comic, a drawing, an HTML page, a Markdown document,
/// an FB2 book or a picture draws and says in the PDF what it does in the
/// document it was opened as, its links lead to the pages beside it that they led
/// to, and so does each heading of its outline. The pages it was put between are
/// as they were.
#[test]
fn inserted_pages_render_as_the_opened_document() {
    let (bytes, host) = host();
    let converted = converted();

    // What is compared is something: every document has a page that is not
    // white, and the books' links lead to pages of theirs.
    for opened in &converted {
        let format = opened.format;
        let most = opened.pages.iter().map(|page| ink(&page.picture)).max();
        assert!(most >= Some(LEAST_INK), "{format}: {most:?}");
    }
    let led: Vec<(&str, usize, usize)> = converted
        .iter()
        .map(|opened| {
            let links = || opened.pages.iter().flat_map(|page| &page.links);
            let within = links().filter(|(_, leads)| matches!(leads, Leads::Page(..)));
            (opened.format, within.count(), links().count())
        })
        .filter(|(_, _, links)| *links > 0)
        .collect();
    assert_eq!(
        led,
        [
            ("EPUB", 8, 8),
            ("HTML", 2, 3),
            ("Markdown", 1, 2),
            ("FB2", 1, 1)
        ]
    );

    for opened in &converted {
        let format = opened.format;
        for index in [0, 2, host.document.page_count()] {
            let mut editor = host.document.editor();
            let mut merge = Merge::new(&mut editor, MergeOptions::default());
            let at = merge
                .insert(&opened.document, format, index)
                .expect("it goes in");
            let pages = opened.document.page_count();
            assert_eq!(at, index..index + pages, "{format}");
            let Merged {
                renamed, warnings, ..
            } = merge.finish();
            assert_eq!(renamed, [], "{format}");
            assert_eq!(warnings, told(1, opened), "{format}");

            for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
                let what = format!("at {index}, {mode:?}");
                let options = WriteOptions {
                    mode,
                    ..WriteOptions::default()
                };
                let whole = rewritten(&what, &bytes, editor.save(&options)).with_fonts(face());
                assert_eq!(whole.page_count(), host.document.page_count() + pages);
                opened.held(&what, &whole, &put_in(at.start, pages));
                host.held(&what, &whole, &around(at.clone()));
            }
        }
    }
}

/// **Documents of every format go into one** (ED-42.1): each put in between
/// the same two pages of the PDF, so that each stands before those put in before
/// it, and named alike inside, as the documents one laying-out makes are. Each
/// one's pages are its own.
#[test]
fn documents_of_every_format_go_into_one() {
    let (bytes, host) = host();
    let converted = converted();
    let mut editor = host.document.editor();
    let mut merge = Merge::new(&mut editor, MergeOptions::default());
    for opened in &converted {
        merge
            .insert(&opened.document, opened.format, 1)
            .expect("it goes in");
    }
    let merged = merge.finish();
    assert_eq!(merged.renamed, []);
    let of = converted.iter().enumerate();
    let expected: Vec<MergeWarning> = of.flat_map(|(at, opened)| told(at + 1, opened)).collect();
    assert_eq!(merged.warnings, expected);

    let whole = rewritten("all of them", &bytes, editor.save(&WriteOptions::default()));
    let whole = whole.with_fonts(face());
    let mut from = 1;
    for opened in converted.iter().rev() {
        let pages = opened.document.page_count();
        opened.held("all of them", &whole, &put_in(from, pages));
        from += pages;
    }
    host.held("all of them", &whole, &around(1..from));
}

/// A face of the few letters `text` is written in, each as wide as Times-Roman
/// has it, which is what a page set in the standard serif states.
fn serif() -> Arc<dyn FontProvider> {
    let face = Face::covering("TinkerSerif", " abcde", 500);
    let face = face.with_advance(' ', 250).with_advance('a', 444);
    let face = face.with_advance('c', 444).with_advance('e', 444);
    provider(face.truetype())
}

/// **A save that embeds the face keeps the picture** (ED-42.1): what a page of a
/// document that embeds no face is drawn with is the reader's, before the page is
/// put in and after. A save asked for the face it was drawn with
/// (`SaveOptions::embed`) writes it, and the page draws as it did for a reader
/// that has none.
#[test]
fn inserted_pages_draw_with_the_face_a_save_embeds() {
    let (bytes, host) = host();
    let text = "a bad cad added a bead ".repeat(60);
    let page = format!("<!DOCTYPE html><title>A page</title><p>{text}");
    let options = OpenOptions::at_page(300.0, 200.0).with_fonts(serif());
    let page = Document::open_with(page.into_bytes(), &options).expect("it opens");
    let opened = Opened::with_faces("HTML", synthesised("HTML", page));
    let pages = opened.document.page_count();
    assert!(pages > 1);
    for page in &opened.pages {
        assert_eq!(page.picture.warnings, []);
        assert!(ink(&page.picture) > LEAST_INK);
    }

    let mut editor = host.document.editor();
    let mut merge = Merge::new(&mut editor, MergeOptions::default());
    let at = merge
        .insert(&opened.document, "page", 1)
        .expect("it goes in");
    let _ = merge.finish();
    let saved = save(
        &mut editor,
        &SaveOptions {
            embed: FontEmbedding::Embed(serif()),
            ..SaveOptions::default()
        },
    );
    // What reads it is handed no face.
    let whole = rewritten("the face embedded", &bytes, &saved.bytes);
    opened.held("the face embedded", &whole, &put_in(at.start, pages));
}
