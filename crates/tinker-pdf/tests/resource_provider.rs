//! What a document names outside itself, answered by its host
//! (`tinker_pdf::host_resources`).
//!
//! The claim is an equality: a file whose style sheets, pictures and faces a
//! host answers for draws as the same file does with them written into it. So
//! each format here is opened twice, once beside a shelf of resources and once
//! as its **self-contained twin**, and every page of the two is compared pixel
//! for pixel, with ink on it, since two blank pages are equal. The rest is what
//! the host may count on: the names it is asked for, that each is asked for
//! once, and that nothing is asked for that is not below the root it serves or
//! a URL of its own; and what a caller may, that a document opened with no
//! host is the document it always was.

#![cfg(feature = "html")]
#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod cbz_support;
mod epub_support;
mod render_support;
mod written_support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use cbz_support::{distinct_pixels, rgb_png, zip, Damage, ZipFile};
#[cfg(feature = "epub")]
use epub_support::remote::{items_unread, RemoteCensus};
use epub_support::{ocf_zip, OcfEntry};
use render_support::{curvy_font, ink};
use tinker_pdf::cbz::ImageDefect;
use tinker_pdf::epub::typeface::FaceDefect;
use tinker_pdf::epub::BookOptionDefect;
use tinker_pdf::{
    ArchiveWarning, Document, DocumentBuilder, FromHtml, HostRefusal, HostResources, OpenOptions,
    PageBox, RenderOptions, ResourceName, ResourceProvider, ShreddedSource, SimpleFontProvider,
    SliceSource,
};
use written_support::{authored, synthesised};

// ---- helpers -----------------------------------------------------------------

/// A host that answers from what it holds, and remembers what it was asked.
#[derive(Default)]
struct Shelf {
    held: BTreeMap<ResourceName, Vec<u8>>,
    asked: Mutex<Vec<ResourceName>>,
}

impl Shelf {
    fn of(held: impl IntoIterator<Item = (ResourceName, Vec<u8>)>) -> Arc<Shelf> {
        Arc::new(Shelf {
            held: held.into_iter().collect(),
            asked: Mutex::default(),
        })
    }

    /// What it was asked for since the last time this was read, in order.
    fn asked(&self) -> Vec<String> {
        let mut asked = self.asked.lock().expect("nothing panics holding it");
        asked.drain(..).map(|name| name.to_string()).collect()
    }
}

impl ResourceProvider for Shelf {
    fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
        self.asked
            .lock()
            .expect("nothing panics holding it")
            .push(name.clone());
        self.held.get(name).cloned()
    }
}

fn beside(path: &str) -> ResourceName {
    ResourceName::Beside(path.to_owned())
}

fn at(url: &str) -> ResourceName {
    ResourceName::Url(url.to_owned())
}

/// Two pictures no resampling makes alike.
fn photo() -> Vec<u8> {
    rgb_png(40, 30, &distinct_pixels(40, 30))
}

fn tile() -> Vec<u8> {
    let cell: Vec<u8> = (0..64u8)
        .flat_map(|i| {
            if (i ^ (i >> 3)) & 1 == 0 {
                [200, 230, 255]
            } else {
                [255, 240, 200]
            }
        })
        .collect();
    rgb_png(8, 8, &cell)
}

/// RFC 4648 §4's base64, so that a twin can carry what its other half names.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let group = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((group >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn data(media: &str, bytes: &[u8]) -> String {
    format!("data:{media};base64,{}", base64(bytes))
}

/// Opened beside `shelf`, and held to what every synthesised document is.
#[track_caller]
fn open_beside(bytes: &[u8], shelf: &Arc<Shelf>) -> Document {
    let options = OpenOptions::default().with_resources(shelf.clone());
    synthesised(
        "a document with a host",
        Document::open_with(bytes.to_vec(), &options).expect("it opens"),
    )
}

/// Opened with nothing beside it.
#[track_caller]
fn open_alone(bytes: &[u8]) -> Document {
    synthesised(
        "a document alone",
        Document::open(bytes.to_vec()).expect("it opens"),
    )
}

fn warnings(document: &Document) -> Vec<ArchiveWarning> {
    document
        .archive()
        .expect("a synthesised document has a report")
        .warnings()
        .to_vec()
}

/// What came of the names a document asked for: answered, unanswered, refused.
fn tally(document: &Document) -> Option<(usize, usize, usize)> {
    let tally = document.archive()?.host_tally()?;
    Some((tally.answered, tally.unanswered, tally.refused))
}

/// Pixels that are not white: what says a comparison compared something.
const LEAST_INK: usize = 200;

/// Every page of the two is the same picture, with something on it, and the
/// same text.
#[track_caller]
fn drawn_alike(what: &str, one: &Document, twin: &Document) {
    // The faces a document does not carry are drawn from one of this test's.
    let faced = |document: &Document| {
        let faces = SimpleFontProvider::new(curvy_font());
        document.clone().with_fonts(Arc::new(faces))
    };
    let (one, twin) = (faced(one), faced(twin));
    assert_eq!(one.page_count(), twin.page_count(), "{what}: pages");
    for at in 0..one.page_count() {
        let page = |document: &Document| document.page(at).expect("a page");
        let (a, b) = (page(&one), page(&twin));
        assert_eq!(a.size(), b.size(), "{what}, page {at}: size");
        assert_eq!(
            a.text().plain_text(),
            b.text().plain_text(),
            "{what}, page {at}: text"
        );
        let options = RenderOptions::default();
        let (a, b) = (a.render(&options), b.render(&options));
        assert!(ink(&a) >= LEAST_INK, "{what}, page {at}: nothing is drawn");
        assert!(a.data == b.data, "{what}, page {at}: the pixels differ");
    }
}

/// A page in HTML that names a sheet and a picture, and through the sheet
/// another sheet, a tile and a face.
const PAGE: &str = concat!(
    "<!DOCTYPE html>\n<html><head><title>A note</title>\n",
    "<link rel=\"stylesheet\" href=\"css/site.css\">\n</head><body>\n",
    "<h1>A heading</h1><p class=\"tile\">Words on a tile</p>\n",
    "<p><img src=\"img/photo.png\"> beside a picture</p>\n",
    "<p class=\"curvy\">In a face of its own</p></body></html>"
);

/// `css/site.css`, whose references are from the folder it is in.
fn site_css(tile: &str, face: &str) -> String {
    format!(
        "@font-face {{ font-family: Curvy; src: url({face}) }}\n\
         .tile {{ background-image: url({tile}); padding: 12px }}\n\
         .curvy {{ font-family: Curvy; font-size: 24px }}\n"
    )
}

const TYPE_CSS: &str = "h1 { color: #004488; font-size: 34px }\n";

/// The resources [`PAGE`] names, under `name`'s spelling of each path.
fn site(name: impl Fn(&str) -> ResourceName) -> Vec<(ResourceName, Vec<u8>)> {
    let sheet = format!(
        "@import \"print/type.css\";\n{}",
        site_css("../img/tile.png", "'../fonts/curvy.ttf'")
    );
    vec![
        (name("css/site.css"), sheet.into_bytes()),
        (name("css/print/type.css"), TYPE_CSS.as_bytes().to_vec()),
        (name("fonts/curvy.ttf"), curvy_font()),
        (name("img/tile.png"), tile()),
        (name("img/photo.png"), photo()),
    ]
}

/// [`PAGE`] with everything it names written into it.
fn page_whole() -> String {
    let sheet = format!(
        "{TYPE_CSS}{}",
        site_css(
            &data("image/png", &tile()),
            &data("font/ttf", &curvy_font())
        )
    );
    PAGE.replace(
        "<link rel=\"stylesheet\" href=\"css/site.css\">",
        &format!("<style>{sheet}</style>"),
    )
    .replace("img/photo.png", &data("image/png", &photo()))
}

/// A page in the XML syntax: the namespace stated and every element closed.
fn xhtml(page: &str) -> String {
    page.replace(
        "<!DOCTYPE html>\n<html>",
        "<html xmlns=\"http://www.w3.org/1999/xhtml\">",
    )
    .replace("site.css\">", "site.css\"/>")
    .replace("\"> beside a picture", "\"/> beside a picture")
}

/// Everything a document names is asked for once; the order is the reader's.
#[track_caller]
fn each_once(asked: Vec<String>, names: &[&str]) {
    let mut asked = asked;
    asked.sort();
    let mut names = names.to_vec();
    names.sort_unstable();
    assert_eq!(asked, names);
}

const SITE: [&str; 5] = [
    "css/site.css",
    "css/print/type.css",
    "fonts/curvy.ttf",
    "img/tile.png",
    "img/photo.png",
];

// ---- each format, against its self-contained twin ------------------------------

/// **A loose HTML file beside its sheet, its picture, its tile and its face
/// draws as the file that carries them**, and so does the XHTML one.
#[test]
fn an_html_file_draws_as_its_self_contained_twin() {
    let shelf = Shelf::of(site(beside));
    for (what, page, twin) in [
        ("html", PAGE.to_owned(), page_whole()),
        ("xhtml", xhtml(PAGE), xhtml(&page_whole())),
    ] {
        let document = open_beside(page.as_bytes(), &shelf);
        each_once(shelf.asked(), &SITE);
        let twin = open_alone(twin.as_bytes());
        assert_eq!(warnings(&document), warnings(&twin), "{what}");
        assert_eq!(tally(&document), Some((5, 0, 0)), "{what}");
        assert_eq!(tally(&twin), None, "{what}");
        drawn_alike(what, &document, &twin);
    }
}

/// **A loose SVG's picture and its sheet's `@import` come from its host**, and
/// a picture whose text has to be measured, which is read twice, asks once.
#[cfg(feature = "svg")]
#[test]
fn an_svg_draws_as_its_self_contained_twin() {
    let svg = |sheet: &str, picture: &str| {
        format!(
            concat!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" ",
                "xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"160\" height=\"80\">",
                "<style>{sheet} text {{ font-size: 18px }}</style>",
                "<rect class=\"a\" width=\"80\" height=\"80\"/>",
                "<image x=\"80\" width=\"80\" height=\"80\" xlink:href=\"{picture}\"/>",
                "<text x=\"40\" y=\"40\" text-anchor=\"middle\">Mid</text></svg>"
            ),
            sheet = sheet,
            picture = picture
        )
    };
    let rule = ".a { fill: #0a7f3f }";
    let shelf = Shelf::of([
        (beside("a.css"), rule.as_bytes().to_vec()),
        (beside("photo.png"), photo()),
    ]);
    let document = open_beside(svg("@import \"a.css\";", "photo.png").as_bytes(), &shelf);
    each_once(shelf.asked(), &["a.css", "photo.png"]);
    let twin = open_alone(svg(rule, &data("image/png", &photo())).as_bytes());
    assert_eq!(warnings(&document), []);
    drawn_alike("svg", &document, &twin);
}

/// **A Markdown file's pictures come from its host.**
#[cfg(feature = "markdown")]
#[test]
fn a_markdown_file_draws_as_its_self_contained_twin() {
    let text = |picture: &str| format!("# A heading\n\nWords.\n\n![A picture]({picture})\n");
    let shelf = Shelf::of([(beside("img/a photo.png"), photo())]);
    let options = OpenOptions::default().with_resources(shelf.clone());
    let open = |text: String, options: &OpenOptions| {
        synthesised(
            "a Markdown file",
            Document::open_markdown(text.into_bytes(), options).expect("it opens"),
        )
    };
    let document = open(text("img/a%20photo.png"), &options);
    assert_eq!(shelf.asked(), ["img/a photo.png"]);
    let twin = open(text(&data("image/png", &photo())), &OpenOptions::default());
    assert_eq!(warnings(&document), []);
    drawn_alike("markdown", &document, &twin);
}

/// **An FB2's pictures are its own `<binary>` elements first, and its host's
/// where it names a file**, loose and in the ZIP it is shipped as. What it
/// names by an `id` it does not hold is asked of nobody.
#[cfg(feature = "fb2")]
#[test]
fn an_fb2_draws_as_its_self_contained_twin() {
    let fb2 = |href: &str, binary: &str| {
        format!(
            concat!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>",
                "<FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\" ",
                "xmlns:l=\"http://www.w3.org/1999/xlink\">",
                "<description><title-info><book-title>T</book-title></title-info></description>",
                "<body><section><p>Words before a picture.</p><image l:href=\"{href}\"/>",
                "<image l:href=\"#own\"/><p>Words after it.</p></section></body>",
                "<binary id=\"own\" content-type=\"image/png\">{own}</binary>{binary}",
                "</FictionBook>"
            ),
            href = href,
            own = base64(&tile()),
            binary = binary
        )
    };
    let shelf = Shelf::of([(beside("photo.png"), photo())]);
    let loose = fb2("photo.png", "");
    let twin = open_alone(
        fb2(
            "#photo",
            &format!(
                "<binary id=\"photo\" content-type=\"image/png\">{}</binary>",
                base64(&photo())
            ),
        )
        .as_bytes(),
    );
    let zipped = zip(
        &[ZipFile::deflated("a.fb2", loose.as_bytes())],
        Damage::None,
    );
    for (what, bytes) in [("fb2", loose.into_bytes()), ("fb2.zip", zipped)] {
        let document = open_beside(&bytes, &shelf);
        assert_eq!(shelf.asked(), ["photo.png"], "{what}");
        assert_eq!(warnings(&document), [], "{what}");
        assert_eq!(tally(&document), Some((1, 0, 0)), "{what}");
        drawn_alike(what, &document, &twin);
    }
    let document = open_beside(fb2("#none", "").as_bytes(), &shelf);
    assert_eq!(shelf.asked(), [""; 0]);
    assert_eq!(
        warnings(&document),
        [ArchiveWarning::ImageNotDrawn {
            item: String::new(),
            defect: ImageDefect::Unresolved,
            images: 1
        }]
    );
}

/// **The creation calls take the same host**, for HTML and for Markdown, and
/// one held across two documents answers the second from what it knows.
#[cfg(feature = "markdown")]
#[test]
fn a_creation_call_takes_a_host() {
    let page = PageBox::new(300.0, 400.0);
    let shelf = Shelf::of(site(beside));
    let mut resources = HostResources::new(shelf.clone());
    let finished = |made: (DocumentBuilder, tinker_pdf::HtmlReport)| {
        assert_eq!(made.1.warnings(), []);
        authored("a document made with a host", made.0.finish())
    };
    let markup = finished(
        DocumentBuilder::from_html_with(xhtml(PAGE), "", page, &mut resources)
            .expect("it lays out"),
    );
    each_once(shelf.asked(), &SITE);
    let whole =
        finished(DocumentBuilder::from_html(xhtml(&page_whole()), "", page).expect("it lays out"));
    drawn_alike("from_html_with", &markup, &whole);

    let text = "# A heading\n\n![](img/photo.png)\n";
    let sheet = "@import \"css/print/type.css\";";
    let made = finished(
        DocumentBuilder::from_markdown_with(text, sheet, page, &mut resources)
            .expect("it lays out"),
    );
    assert_eq!(shelf.asked(), [""; 0], "both were answered already");
    assert_eq!(resources.tally().answered, 5);
    let whole = finished(
        DocumentBuilder::from_markdown(
            &text.replace("img/photo.png", &data("image/png", &photo())),
            TYPE_CSS,
            page,
        )
        .expect("it lays out"),
    );
    drawn_alike("from_markdown_with", &made, &whole);
}

/// **A function is a host**: what it answers is what a type of the host's own does, and what a
/// host knows goes with a copy of it, each asking for itself from then on.
#[test]
fn a_function_is_a_host() {
    let shelf = Shelf::of(site(beside));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let told = asked.clone();
    let held = shelf.clone();
    let served = move |name: &ResourceName| {
        told.lock().expect("nothing panics").push(name.to_string());
        held.held.get(name).cloned()
    };
    let page = PageBox::new(300.0, 400.0);
    let mut resources = HostResources::new(Arc::new(served));
    let made = |resources: &mut HostResources| {
        let made = DocumentBuilder::from_html_with(xhtml(PAGE), "", page, resources);
        let (builder, report) = made.expect("it lays out");
        assert_eq!(report.warnings(), []);
        authored("a document whose host is a function", builder.finish())
    };
    let own = made(&mut resources);
    let whole = DocumentBuilder::from_html(xhtml(&page_whole()), "", page).expect("it lays out");
    let whole = authored("a document that has all it needs", whole.0.finish());
    drawn_alike("a function", &own, &whole);
    let asked = |what: &str| {
        let mut asked = asked.lock().expect("nothing panics");
        each_once(asked.drain(..).collect(), &SITE);
        assert!(asked.is_empty(), "{what}");
    };
    asked("the first document");
    assert_eq!(shelf.asked(), [""; 0], "the function answers");

    // What is known already is asked for by neither, and what is new by one of them.
    let known = resources.tally();
    let mut copy = resources.clone();
    let again = made(&mut copy);
    drawn_alike("a copy", &again, &whole);
    assert_eq!((copy.tally(), resources.tally()), (known, known));
    let other = "<p><img src=\"img/other.png\" alt=\"\"/></p>";
    DocumentBuilder::from_html_with(other, "", page, &mut copy).expect("it lays out");
    assert_eq!(copy.tally().unanswered, known.unanswered + 1);
    assert_eq!(resources.tally(), known);
}

/// An EPUB of one chapter and the files given.
fn book(chapter: &str, files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut held = vec![("c.xhtml", chapter.as_bytes().to_vec())];
    held.extend(files.iter().cloned());
    let chapter = r#"<item id="c" href="c.xhtml" media-type="application/xhtml+xml"/>"#;
    book_of(chapter, &["c"], &held)
}

/// An EPUB whose manifest is `manifest` and whose spine is the items `spine`,
/// holding `files` beside its package document.
fn book_of(manifest: &str, spine: &[&str], files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let container = concat!(
        r#"<?xml version="1.0"?><container version="1.0" "#,
        r#"xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles>"#,
        r#"<rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>"#,
        r#"</rootfiles></container>"#
    );
    let spine: String = spine
        .iter()
        .map(|id| format!(r#"<itemref idref="{id}"/>"#))
        .collect();
    let package = format!(
        concat!(
            r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" "#,
            r#"version="3.0" unique-identifier="id"><metadata "#,
            r#"xmlns:dc="http://purl.org/dc/elements/1.1/">"#,
            r#"<dc:identifier id="id">x</dc:identifier><dc:title>t</dc:title>"#,
            r#"<dc:language>en</dc:language></metadata><manifest>{manifest}</manifest>"#,
            r#"<spine>{spine}</spine></package>"#
        ),
        manifest = manifest,
        spine = spine
    );
    let mut entries = vec![
        OcfEntry::stored("mimetype", b"application/epub+zip"),
        OcfEntry::deflated("META-INF/container.xml", container.as_bytes()),
        OcfEntry::deflated("OEBPS/content.opf", package.as_bytes()),
    ];
    for (name, bytes) in files {
        entries.push(OcfEntry::deflated(&format!("OEBPS/{name}"), bytes));
    }
    let order: Vec<usize> = (0..entries.len()).collect();
    ocf_zip(&entries, &order)
}

/// [`PAGE`] as a book's chapter, naming everything below `root`.
fn chapter(root: &str) -> String {
    xhtml(PAGE)
        .replace("css/site.css", &format!("{root}css/site.css"))
        .replace("img/photo.png", &format!("{root}img/photo.png"))
}

/// **A book's remote resources are its host's to answer, by URL**, what a
/// remote sheet names among them, and the book draws as the one that holds
/// them. What the container could hold is asked of nobody, there or not.
#[cfg(feature = "epub")]
#[test]
fn a_book_s_remote_resources_come_from_its_host() {
    let shelf = Shelf::of(site(|path| at(&format!("https://example.com/{path}"))));
    let document = open_beside(&book(&chapter("https://example.com/"), &[]), &shelf);
    let urls: Vec<String> = SITE
        .iter()
        .map(|path| format!("https://example.com/{path}"))
        .collect();
    let urls: Vec<&str> = urls.iter().map(String::as_str).collect();
    each_once(shelf.asked(), &urls);
    assert_eq!(tally(&document), Some((5, 0, 0)));

    let held: Vec<(ResourceName, Vec<u8>)> = site(beside);
    let files: Vec<(&str, Vec<u8>)> = held
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.clone()))
        .collect();
    let whole = open_beside(&book(&chapter(""), &files), &shelf);
    assert_eq!(shelf.asked(), [""; 0], "the container holds them");
    assert_eq!(tally(&whole), Some((0, 0, 0)));
    assert_eq!(warnings(&document), warnings(&whole));
    drawn_alike("epub", &document, &whole);

    let short = open_beside(&book(&chapter(""), &[]), &shelf);
    assert_eq!(shelf.asked(), [""; 0], "a missing entry is the book's");
    assert_eq!(
        warnings(&short),
        warnings(&open_alone(&book(&chapter(""), &[])))
    );
}

/// **A census of a shelf of books counts those whose host answered for their
/// remote resources apart from those it did not**, and apart from both a book
/// whose remote resources are of a kind nothing here reads, whichever its
/// manifest declares. With no host none is provided, and each stands as it
/// does in the package.
#[cfg(feature = "epub")]
#[test]
fn a_census_counts_the_books_a_host_answered_for_apart_from_the_rest() {
    /// A document of the manifest that says it has remote resources.
    fn item(id: &str, media: &str) -> String {
        format!(
            r#"<item id="{id}" href="{id}" media-type="{media}" properties="remote-resources"/>"#
        )
    }
    let page = |head: &str, body: &str| {
        format!(
            concat!(
                "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title>{}</head>",
                "<body><p>Words.</p>{}</body></html>"
            ),
            head, body
        )
        .into_bytes()
    };
    const XHTML: &str = "application/xhtml+xml";
    let picture = |name: &str| format!("<p><img src=\"https://example.com/{name}\"/></p>");
    let video = "<video src=\"https://example.com/a.mp4\">Words of a film.</video>";
    let face = "@font-face { font-family: Curvy; src: url(https://example.com/f.ttf) }\n\
                p { font-family: Curvy }";

    // Each with how many of its items ask for nothing, with a host.
    let one = |body: &str| book_of(&item("c", XHTML), &["c"], &[("c", page("", body))]);
    let answered = one(&picture("photo.png"));
    let short = one(&(picture("photo.png") + &picture("gone.png")));
    let film = one(video);
    // Its picture is the host's, and its film nobody's, a chapter each.
    let both = book_of(
        &(item("c", XHTML) + &item("d", XHTML)),
        &["c", "d"],
        &[
            ("c", page("", &picture("photo.png"))),
            ("d", page("", video)),
        ],
    );
    // §5.6.2.5: the item that refers to the resource is the one that says so,
    // which here is a sheet.
    let sheet = "<link rel=\"stylesheet\" href=\"s\"/>";
    let faced = book_of(
        &(item("s", "text/css") + &format!(r#"<item id="c" href="c" media-type="{XHTML}"/>"#)),
        &["c"],
        &[("c", page(sheet, "")), ("s", face.as_bytes().to_vec())],
    );
    let plain = book(&String::from_utf8(page("", "")).expect("text"), &[]);
    let shelf = [
        (&answered, 0),
        (&short, 0),
        (&film, 1),
        (&both, 1),
        (&faced, 0),
        (&plain, 0),
    ];

    let host = Shelf::of([
        (at("https://example.com/photo.png"), photo()),
        (at("https://example.com/f.ttf"), curvy_font()),
    ]);
    let (mut hosted, mut alone) = (RemoteCensus::default(), RemoteCensus::default());
    for (book, unread) in shelf {
        let document = open_beside(book, &host);
        let report = document.archive().expect("a book has a report");
        assert_eq!(items_unread(report), unread);
        hosted.count(report);
        alone.count(open_alone(book).archive().expect("a book has a report"));
    }
    assert_eq!(
        hosted,
        RemoteCensus {
            answered: 3,
            short: 1,
            unread: 2
        }
    );
    assert_eq!(
        alone,
        RemoteCensus {
            answered: 0,
            short: 0,
            unread: 5
        }
    );
}

// ---- without one ---------------------------------------------------------------

/// **With no host, and with one that answers nothing, what a document names is
/// missing and named**, as it is by the warnings each reference has.
#[cfg(feature = "svg")]
#[test]
fn without_an_answer_each_reference_is_named_as_missing() {
    let svg = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" ",
        "xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"80\" height=\"40\">",
        "<image width=\"40\" height=\"40\" xlink:href=\"photo.png\"/></svg>"
    );
    let styled = concat!(
        "<html><head><style>@font-face { font-family: F; src: url(f.ttf) } ",
        "p { font-family: F; background-image: url(t.png) }</style></head>",
        "<body><p>Words</p></body></html>"
    );
    let item = String::new;
    let cases: [(&str, Vec<ArchiveWarning>, usize); 3] = [
        (
            PAGE,
            vec![
                ArchiveWarning::StylesheetUnresolved {
                    item: item(),
                    sheets: 1,
                },
                ArchiveWarning::ImageNotDrawn {
                    item: item(),
                    defect: ImageDefect::Unresolved,
                    images: 1,
                },
            ],
            2,
        ),
        (
            svg,
            vec![ArchiveWarning::SvgImageUnresolved {
                item: item(),
                images: 1,
            }],
            1,
        ),
        (
            styled,
            vec![
                ArchiveWarning::FontFace {
                    family: "f".to_owned(),
                    defect: FaceDefect::ResourceMissing,
                    rules: 1,
                },
                ArchiveWarning::BackgroundImageNotDrawn {
                    item: item(),
                    defect: ImageDefect::Unresolved,
                    elements: 1,
                },
            ],
            2,
        ),
    ];
    for (markup, named, names) in cases {
        let alone = open_alone(markup.as_bytes());
        for warning in &named {
            assert!(
                warnings(&alone).contains(warning),
                "{warning:?} is not in {:?}",
                warnings(&alone)
            );
        }
        assert_eq!(tally(&alone), None);
        let unanswered = open_beside(markup.as_bytes(), &Shelf::of([]));
        assert_eq!(warnings(&unanswered), warnings(&alone));
        assert_eq!(tally(&unanswered), Some((0, names, 0)));
        assert_eq!(
            unanswered.cos().bytes(),
            alone.cos().bytes(),
            "asking changed the document"
        );
    }
}

/// **A document that lies in its own file asks for nothing**: a PDF, a bare
/// picture, a comic archive.
#[cfg(feature = "comics")]
#[test]
fn what_names_nothing_outside_itself_asks_for_nothing() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(100.0, 100.0, |_| {});
    let pdf = builder.finish();
    authored("an empty page", &pdf);
    let comic = zip(&[ZipFile::stored("1.png", &photo())], Damage::None);
    let shelf = Shelf::of(site(beside));
    for bytes in [pdf, photo(), comic] {
        let options = OpenOptions::default().with_resources(shelf.clone());
        let document = Document::open_with(bytes, &options).expect("it opens");
        assert_eq!(tally(&document), None);
        assert_eq!(shelf.asked(), [""; 0]);
    }
}

// ---- what a host is asked for ----------------------------------------------------

/// A document of pictures, one for each reference.
fn pictures(head: &str, references: &[&str]) -> String {
    let mut page = format!("<!DOCTYPE html><html><head>{head}</head><body>");
    for reference in references {
        page.push_str(&format!("<img src=\"{reference}\">"));
    }
    page + "</body></html>"
}

/// **A host is asked for paths below its root and for URLs, once each**: what
/// climbs above the root, or names it from a root the host did not place the
/// document below, is never asked for, however it is spelled.
#[test]
fn a_host_is_asked_only_for_names_it_can_answer() {
    let shelf = Shelf::of([]);
    let page = pictures(
        "",
        &[
            "photo.png",
            "./photo.png",
            "img/../photo.png",
            "photo.png?v=2",
            "photo%2Epng",
            "../photo.png",
            "a/../../photo.png",
            "%2e%2e/photo.png",
            "..\\photo.png",
            "/etc/passwd",
            "C:\\photo.png",
            "//example.com/photo.png",
            "https://Example.com:443/a/../photo.png#x",
            "https://example.com/photo.png",
            "https://example.com@evil.example/photo.png",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ],
    );
    let document = open_beside(page.as_bytes(), &shelf);
    assert_eq!(
        shelf.asked(),
        [
            "photo.png",
            // A letter and a colon are a scheme, as a browser reads them.
            "c:%5Cphoto.png",
            "https://example.com/photo.png",
            // The host's to refuse, which it can by its kind.
            "file:///etc/passwd",
        ]
    );
    assert_eq!(tally(&document), Some((0, 4, 0)));
}

/// **Where the document lies is where its references begin**: a path below the
/// host's root, or a URL. One that is neither is named, and the document read
/// as lying at the root.
#[test]
fn an_address_is_where_references_begin() {
    let page = pictures("", &["../a.png", "/b.png", "c.png"]);
    let shelf = Shelf::of([]);
    let asked = |address: &str| {
        let options = OpenOptions::default()
            .with_resources(shelf.clone())
            .with_address(address);
        let document = Document::open_with(page.as_bytes().to_vec(), &options).expect("it opens");
        let unusable = warnings(&document)
            .contains(&ArchiveWarning::UnusableOption(BookOptionDefect::Address));
        (shelf.asked(), unusable)
    };
    let names = |names: [&str; 3]| names.map(str::to_owned).to_vec();
    assert_eq!(
        asked("notes/2026/note.html"),
        (names(["notes/a.png", "b.png", "notes/2026/c.png"]), false)
    );
    assert_eq!(
        asked("https://example.com/notes/2026/note.html"),
        (
            names([
                "https://example.com/notes/a.png",
                "https://example.com/b.png",
                "https://example.com/notes/2026/c.png",
            ]),
            false
        )
    );
    assert_eq!(asked("../note.html"), (vec!["c.png".to_owned()], true));
}

/// **A `<base href>` moves where they begin** (HTML §4.2.3), the first that
/// has an `href`, in every reference the document itself makes, and not in a
/// sheet's.
#[test]
fn a_base_element_is_where_references_begin() {
    let head = concat!(
        "<base target=\"_blank\"><base href=\"site/\"><base href=\"other/\">",
        "<link rel=\"stylesheet\" href=\"a.css\">",
        "<style>p { background-image: url(b.png) }</style>"
    );
    let page = pictures(head, &["c.png"]).replace("</body>", "<p>x</p><h1>y</h1></body>");
    let shelf = Shelf::of([(
        beside("site/a.css"),
        b"h1 { background-image: url(img/d.png) }".to_vec(),
    )]);
    open_beside(page.as_bytes(), &shelf);
    each_once(
        shelf.asked(),
        &["site/a.css", "site/b.png", "site/c.png", "site/img/d.png"],
    );
    // One document's base is not the next one's.
    let mut resources = HostResources::new(shelf.clone());
    for (head, name) in [("<base href=\"site/\">", "site/e.png"), ("", "e.png")] {
        DocumentBuilder::from_html_with(
            pictures(head, &["e.png"]),
            "",
            PageBox::new(200.0, 200.0),
            &mut resources,
        )
        .expect("it lays out");
        assert_eq!(shelf.asked(), [name]);
    }
}

/// **A resource past the bound of one is refused by name**, and the page is
/// set without it.
#[test]
fn a_resource_past_the_bound_is_refused_by_name() {
    let bytes = tinker_pdf_zip::limits::MAX_ZIP_ENTRY_BYTES + 1;
    let shelf = Shelf::of([(beside("large.png"), vec![0; bytes])]);
    let document = open_beside(pictures("", &["large.png"]).as_bytes(), &shelf);
    let found = warnings(&document);
    assert!(
        found.contains(&ArchiveWarning::HostResourceRefused {
            name: beside("large.png"),
            refusal: HostRefusal::TooLarge { bytes },
        }),
        "{found:?}"
    );
    assert!(
        found.contains(&ArchiveWarning::ImageNotDrawn {
            item: String::new(),
            defect: ImageDefect::Unresolved,
            images: 1
        }),
        "{found:?}"
    );
    assert_eq!(tally(&document), Some((0, 0, 1)));
}

/// **A streamed open asks the same host the same names.**
#[test]
fn a_streamed_open_asks_as_a_buffered_one() {
    let shelf = Shelf::of(site(beside));
    let options = OpenOptions::default().with_resources(shelf.clone());
    let source = ShreddedSource::new(SliceSource::new(PAGE.as_bytes().to_vec()));
    let streamed =
        Document::open_streaming_with(Arc::new(source), &options).expect("it opens streamed");
    each_once(shelf.asked(), &SITE);
    let buffered = open_beside(PAGE.as_bytes(), &shelf);
    assert_eq!(streamed.cos().bytes(), buffered.cos().bytes());
}
