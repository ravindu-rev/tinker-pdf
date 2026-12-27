//! A book of which only a part is encrypted (OCF, EPUB 3.3 §4.2.6.3.2).
//!
//! OCF encrypts each file of a container by itself and names it in
//! `META-INF/encryption.xml`, so what is not named there is there to be read. A book
//! opens as far as that goes: what is encrypted is drawn as something that the container has
//! not got, and said to be encrypted, and only a book with no page that reads is refused.

#![cfg(feature = "epub")]

mod cbz_support;
mod epub_support;
mod written_support;

use cbz_support::{distinct_pixels, rgb_png};
use epub_support::book::{chapter, packaged_book};
use tinker_pdf::cbz::ImageDefect;
use tinker_pdf::epub::SpineDefect;
use tinker_pdf::{ArchiveRefusal, ArchiveWarning, Document, OpenError, RenderOptions};
use written_support::synthesised;

const AES: &str = "http://www.w3.org/2001/04/xmlenc#aes256-cbc";
const XHTML: &str = "application/xhtml+xml";

/// The `encryption.xml` of a book that has these encrypted, each by the algorithm that is
/// named for it, or by none that is.
fn encryption(resources: &[(&str, Option<&str>)]) -> String {
    let data = resources.iter().map(|(uri, algorithm)| {
        let method = algorithm
            .map(|algorithm| format!(r#"<enc:EncryptionMethod Algorithm="{algorithm}"/>"#));
        format!(
            concat!(
                "<enc:EncryptedData>{}<enc:CipherData>",
                r#"<enc:CipherReference URI="{}"/></enc:CipherData></enc:EncryptedData>"#
            ),
            method.unwrap_or_default(),
            uri
        )
    });
    format!(
        concat!(
            r#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" "#,
            r#"xmlns:enc="http://www.w3.org/2001/04/xmlenc#">"#,
            r#"<enc:EncryptedKey Id="k"><enc:EncryptionMethod "#,
            r#"Algorithm="http://www.w3.org/2001/04/xmlenc#rsa-1_5"/></enc:EncryptedKey>"#,
            "{}</encryption>"
        ),
        data.collect::<String>()
    )
}

/// What an encrypted file is in the container: bytes that are nothing else.
fn sealed(length: usize) -> Vec<u8> {
    (0..length)
        .map(|at| (at.wrapping_mul(167) ^ (at >> 3) ^ 0x5A) as u8)
        .collect()
}

/// A manifest item for each of these, `(id, href, media type, other attributes)`.
fn manifest(items: &[(&str, &str, &str, &str)]) -> String {
    let items = items.iter().map(|(id, href, media_type, more)| {
        format!(r#"<item id="{id}" href="{href}" media-type="{media_type}" {more}/>"#)
    });
    items.collect()
}

fn spine(ids: &[&str]) -> String {
    let refs = ids.iter().map(|id| format!(r#"<itemref idref="{id}"/>"#));
    refs.collect()
}

#[track_caller]
fn open(what: &str, book: Vec<u8>) -> Document {
    synthesised(what, Document::open(book).expect("the book opens"))
}

fn texts(document: &Document) -> Vec<String> {
    let pages = 0..document.page_count();
    let text = |at| document.page(at).expect("a page").text().plain_text();
    pages.map(|at| text(at).trim().to_owned()).collect()
}

fn warnings(document: &Document) -> &[ArchiveWarning] {
    document.archive().expect("a report").warnings()
}

/// Whether nothing is drawn on a page but the ground that stands for a chapter.
fn is_blank(document: &Document, page: u32) -> bool {
    let page = document.page(page).expect("a page");
    let bitmap = page.render(&RenderOptions::default());
    let mut pixels = bitmap.data.chunks_exact(bitmap.components());
    let first = pixels.next().expect("a pixel");
    pixels.all(|pixel| pixel == first)
}

fn encrypted(item: &str) -> ArchiveWarning {
    ArchiveWarning::EncryptedResource {
        item: item.to_owned(),
    }
}

/// **A book with one encrypted chapter opens, with the rest drawn and one warning.**
///
/// The chapter keeps its place: it is a page that says nothing, the outline still goes to
/// it, and the report says of that page that it is encrypted.
#[test]
fn a_book_with_one_encrypted_chapter_opens_with_the_rest() {
    let nav = chapter(
        "",
        concat!(
            r#"<nav epub:type="toc"><ol><li><a href="one.xhtml">One</a></li>"#,
            r#"<li><a href="two.xhtml">Two</a></li><li><a href="three.xhtml">Three</a></li>"#,
            "</ol></nav>"
        ),
    );
    // A ground, for a build that has no face to draw the words in.
    let ground = r#"<style>p { background: #246 }</style>"#;
    let (one, three) = (
        chapter(ground, "<p>The first chapter.</p>"),
        chapter(ground, "<p>The third chapter.</p>"),
    );
    let two = sealed(900);
    let names = encryption(&[("EPUB/two.xhtml", Some(AES))]);
    let items = manifest(&[
        ("nav", "nav.xhtml", XHTML, r#"properties="nav""#),
        ("a", "one.xhtml", XHTML, ""),
        ("b", "two.xhtml", XHTML, ""),
        ("c", "three.xhtml", XHTML, ""),
    ]);
    let document = open(
        "a book with one encrypted chapter",
        packaged_book(
            &items,
            &spine(&["a", "b", "c"]),
            &[
                ("META-INF/encryption.xml", names.as_bytes()),
                ("EPUB/nav.xhtml", &nav),
                ("EPUB/one.xhtml", &one),
                ("EPUB/two.xhtml", &two),
                ("EPUB/three.xhtml", &three),
            ],
        ),
    );
    assert_eq!(
        texts(&document),
        ["The first chapter.", "", "The third chapter."]
    );
    assert!(is_blank(&document, 1));
    assert!(!is_blank(&document, 0) && !is_blank(&document, 2));
    assert_eq!(
        warnings(&document),
        [ArchiveWarning::SpinePage {
            page: 1,
            defect: SpineDefect::Encrypted
        }]
    );
    let outline = document.outline();
    let titles: Vec<&str> = outline.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["One", "Two", "Three"]);
}

/// **Every other resource that is encrypted is named once**, whether anything asks for it or
/// not, and what asks for it is drawn as it is without it. What the container has not got is
/// not named, and an obfuscated font beside them is read as ever.
#[test]
fn each_encrypted_resource_is_named_and_drawn_as_missing() {
    let page = chapter(
        r#"<link rel="stylesheet" href="book.css"/><style>p { margin: 0 }</style>"#,
        r#"<p>One <img src="a.png"/>, <img src="a.png"/> and <img src="b.png"/>.</p>"#,
    );
    let picture = rgb_png(8, 8, &distinct_pixels(8, 8));
    let (sheet, first, unused) = (sealed(300), sealed(700), sealed(40));
    let names = encryption(&[
        ("EPUB/book.css", Some(AES)),
        ("EPUB/a.png", None),
        ("EPUB/gone.png", Some(AES)),
        ("EPUB/a.png", Some(AES)),
        ("EPUB/notes.txt", Some("urn:a-scheme")),
    ]);
    let items = manifest(&[
        ("c", "one.xhtml", XHTML, ""),
        ("s", "book.css", "text/css", ""),
        ("p", "a.png", "image/png", ""),
        ("q", "b.png", "image/png", ""),
    ]);
    let document = open(
        "a book with encrypted resources",
        packaged_book(
            &items,
            &spine(&["c"]),
            &[
                ("META-INF/encryption.xml", names.as_bytes()),
                ("EPUB/one.xhtml", &page),
                ("EPUB/book.css", &sheet),
                ("EPUB/notes.txt", &unused),
                ("EPUB/a.png", &first),
                ("EPUB/b.png", &picture),
            ],
        ),
    );
    assert_eq!(texts(&document), ["One , and ."]);
    assert_eq!(document.page(0).expect("a page").images().len(), 1);
    let item = || "EPUB/one.xhtml".to_owned();
    assert_eq!(
        warnings(&document),
        [
            encrypted("EPUB/book.css"),
            encrypted("EPUB/notes.txt"),
            encrypted("EPUB/a.png"),
            ArchiveWarning::StylesheetUnresolved {
                item: item(),
                sheets: 1
            },
            ArchiveWarning::ImageNotDrawn {
                item: item(),
                defect: ImageDefect::Unresolved,
                images: 2
            },
        ]
    );
}

/// What the manifest has in the place of an encrypted item is drawn (EPUB 3.3 §3.5.1), and
/// the item is still named: a page that reads says nothing of what it is not.
#[test]
fn an_encrypted_item_with_a_fallback_is_drawn_as_that() {
    let page = chapter("", r#"<p>In the open. <img src="a.png"/></p>"#);
    let picture = rgb_png(12, 8, &distinct_pixels(12, 8));
    let (chapter, plate) = (sealed(500), sealed(600));
    let names = encryption(&[("EPUB/sealed.xhtml", Some(AES)), ("EPUB/a.png", Some(AES))]);
    let items = manifest(&[
        ("a", "sealed.xhtml", XHTML, r#"fallback="b""#),
        ("b", "open.xhtml", XHTML, ""),
        ("p", "a.png", "image/png", r#"fallback="q""#),
        ("q", "b.png", "image/png", ""),
    ]);
    let document = open(
        "encrypted items with fallbacks",
        packaged_book(
            &items,
            &spine(&["a"]),
            &[
                ("META-INF/encryption.xml", names.as_bytes()),
                ("EPUB/sealed.xhtml", &chapter),
                ("EPUB/open.xhtml", &page),
                ("EPUB/a.png", &plate),
                ("EPUB/b.png", &picture),
            ],
        ),
    );
    assert_eq!(texts(&document), ["In the open."]);
    let images = document.page(0).expect("a page").images();
    assert_eq!((images.len(), images[0].width), (1, 12));
    assert_eq!(
        warnings(&document),
        [encrypted("EPUB/sealed.xhtml"), encrypted("EPUB/a.png")]
    );
}

/// **A book is refused for its encryption where no page of it reads**: where all that its
/// spine names is encrypted, or what is not is not there, or where its package document is.
/// A table of contents that would read is no page of the book.
#[test]
fn a_book_with_nothing_to_read_is_refused() {
    let nav = chapter("", r#"<nav epub:type="toc"><ol><li>One</li></ol></nav>"#);
    let page = chapter("", "<p>One</p>");
    let secret = sealed(400);
    let items = manifest(&[
        ("nav", "nav.xhtml", XHTML, r#"properties="nav""#),
        ("a", "one.xhtml", XHTML, ""),
        ("b", "two.xhtml", XHTML, ""),
        ("c", "gone.xhtml", XHTML, ""),
    ]);
    let refused = |spine_of: &[&str], sealed_ones: &[(&str, Option<&str>)]| {
        let names = encryption(sealed_ones);
        let of = |path: &str| {
            let is_sealed = sealed_ones.iter().any(|(sealed, _)| *sealed == path);
            if is_sealed {
                &secret
            } else {
                &page
            }
        };
        let book = packaged_book(
            &items,
            &spine(spine_of),
            &[
                ("META-INF/encryption.xml", names.as_bytes()),
                ("EPUB/nav.xhtml", &nav),
                ("EPUB/one.xhtml", of("EPUB/one.xhtml")),
                ("EPUB/two.xhtml", of("EPUB/two.xhtml")),
            ],
        );
        Document::open(book).err()
    };
    let both = [("EPUB/one.xhtml", Some(AES)), ("EPUB/two.xhtml", None)];
    let encrypted = Some(OpenError::UnsupportedArchive(
        ArchiveRefusal::EncryptedResources,
    ));
    assert_eq!(refused(&["a", "b"], &both), encrypted);
    assert_eq!(refused(&["a", "b", "c", "a"], &both), encrypted);
    assert_eq!(refused(&["a", "c"], &both[..1]), encrypted);
    assert_eq!(
        refused(&["a", "b"], &[("EPUB/content.opf", Some(AES))]),
        encrypted
    );
    // One that reads is enough, and a book that is only incomplete is no encrypted one.
    assert_eq!(refused(&["nav", "a", "b"], &both), None);
    assert_eq!(refused(&["a", "b"], &both[..1]), None);
    assert_eq!(refused(&["c"], &both[..1]), None);
}
