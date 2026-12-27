//! A book's narration, read (EPUB 3.3 §9): which part of the text each clip of it is of,
//! and from when to when in which file.

#![cfg(feature = "epub")]

mod epub_support;
mod written_support;

use epub_support::book::{chapter, packaged_book};
use epub_support::{ocf_zip, OcfEntry};
use tinker_pdf::epub::overlays::{
    MediaOverlay, MediaOverlays, OverlayClip, OverlayDefect, OverlayPhrase, OverlayProblem,
    OverlaySequence, OverlayText,
};
use tinker_pdf::{ArchiveRefusal, Document};
use written_support::synthesised;

/// A media overlay document whose `<body>` has these attributes and holds this.
fn smil(attributes: &str, body: &str) -> Vec<u8> {
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<smil xmlns="http://www.w3.org/ns/SMIL" xmlns:epub="http://www.idpf.org/2007/ops" "#,
            r#"version="3.0"><head><metadata><par xmlns="urn:x"/></metadata></head>"#,
            "<body{}>{}</body></smil>"
        ),
        attributes, body
    )
    .into_bytes()
}

/// A `<par>` of a text and what is heard with it.
fn par(id: &str, text: &str, audio: &str) -> String {
    format!(r#"<par id="{id}"><text src="{text}"/><audio {audio}/></par>"#)
}

const XHTML: &str = "application/xhtml+xml";
const SMIL: &str = "application/smil+xml";

/// A manifest item for each of these, `(id, href, media type, the id of its overlay)`.
fn manifest(items: &[(&str, &str, &str, &str)]) -> String {
    let item = |(id, href, media_type, overlay): &(&str, &str, &str, &str)| {
        let overlay = match *overlay {
            "" => String::new(),
            overlay => format!(r#" media-overlay="{overlay}""#),
        };
        format!(r#"<item id="{id}" href="{href}" media-type="{media_type}"{overlay}/>"#)
    };
    items.iter().map(item).collect()
}

fn text(path: &str, fragment: Option<&str>, found: bool) -> Option<OverlayText> {
    Some(OverlayText {
        path: path.to_owned(),
        fragment: fragment.map(str::to_owned),
        found,
    })
}

fn clip(href: &str, path: &str, begin: f64, end: Option<f64>, found: bool) -> Option<OverlayClip> {
    Some(OverlayClip {
        href: href.to_owned(),
        path: Some(path.to_owned()),
        begin,
        end,
        found,
    })
}

fn defect(item: &str, problem: OverlayProblem, count: usize) -> OverlayDefect {
    OverlayDefect {
        item: item.to_owned(),
        problem,
        count,
    }
}

fn words(words: &str) -> Vec<String> {
    words.split_whitespace().map(str::to_owned).collect()
}

/// **A generated book's overlay reads to its fragments and its clips with their times**, in
/// the order that they are played in, with the sequences that they are in and what the
/// package says of the whole.
#[test]
fn a_books_overlays_read_to_their_fragments_and_clips() {
    let one = chapter(
        "",
        concat!(
            r#"<h1 id="title">One</h1><p id="p1">First <b id="f">figure</b></p>"#,
            r#"<p id="caf&#xE9; 1">Last</p>"#
        ),
    );
    let two = chapter("", r#"<p id="t">Two</p>"#);
    // §9.3.2.1's shape: a chapter that is a sequence, and a figure in it that is one.
    let first = smil(
        r#" id="b" epub:textref="../text/one.xhtml" epub:type="bodymatter chapter""#,
        &format!(
            concat!(
                r#"<seq id="s" epub:textref="../text/one.xhtml#title" epub:type="figure">"#,
                r#"{}<seq epub:textref="../text/one.xhtml#f">{}</seq>"#,
                r#"<par id="spoken" epub:type="pagebreak"><text src="../text/one.xhtml#p1"/></par>"#,
                "</seq>{}"
            ),
            par(
                "one",
                "../text/one.xhtml#title",
                r#"src="a b.mp3" clipBegin="0:23:23.84" clipEnd="0:23:34.221""#
            ),
            par(
                "two",
                "../text/one.xhtml#f",
                r#"src="a%20b.mp3" clipBegin="2345ms""#
            ),
            par(
                "three",
                "../text/one.xhtml#caf%C3%A9%201",
                r#"src="https://example.org/c.mp3" clipEnd="13min""#
            ),
        ),
    );
    let second = smil("", &par("four", "../text/two.xhtml", r#"src="a b.mp3""#));
    let metadata = concat!(
        r##"<meta property="media:duration" refines="#o1">0:32:29</meta>"##,
        r##"<meta property="media:duration" refines="#o2">
            7.5s </meta>"##,
        r##"<meta property="media:duration">1:36:20</meta>"##,
        r##"<meta property="media:narrator">Joe
            Speaker</meta><meta property="media:narrator">Ann Other</meta>"##,
        r##"<meta property="media:active-class">-now</meta>"##,
        r##"<meta property="media:active-class">-second</meta>"##,
        r##"<meta property="media:playback-active-class">-playing</meta>"##,
        r##"<meta property="dcterms:modified">2026-01-01T00:00:00Z</meta>"##,
    );
    let items = manifest(&[
        ("o2", "audio/two.smil", SMIL, ""),
        ("c2", "text/two.xhtml", XHTML, "o2"),
        ("o1", "audio/one.smil", SMIL, ""),
        ("c1", "text/one.xhtml", XHTML, "o1"),
        ("c3", "text/three.xhtml", XHTML, ""),
        ("a", "audio/a%20b.mp3", "audio/mpeg", ""),
    ]);
    let book = with_metadata(
        &packaged_book(
            &items,
            r#"<itemref idref="c1"/><itemref idref="c3"/><itemref idref="c2"/>"#,
            &[
                ("EPUB/text/one.xhtml", &one),
                ("EPUB/text/two.xhtml", &two),
                ("EPUB/text/three.xhtml", &two),
                ("EPUB/audio/one.smil", &first),
                ("EPUB/audio/two.smil", &second),
                ("EPUB/audio/a b.mp3", b"ID3"),
            ],
        ),
        "",
        metadata,
    );

    let read = MediaOverlays::read(&book).expect("a book");
    let (one, mp3) = ("EPUB/text/one.xhtml", "EPUB/audio/a b.mp3");
    let phrase = |id: &str, sequence, text, audio, semantics: &str| OverlayPhrase {
        id: Some(id.to_owned()),
        sequence,
        text,
        audio,
        semantics: words(semantics),
    };
    let sequence =
        |id: Option<&str>, parent, text, semantics: &str, first, after| OverlaySequence {
            id: id.map(str::to_owned),
            parent,
            text,
            semantics: words(semantics),
            first,
            after,
        };
    let remote = OverlayClip {
        href: "https://example.org/c.mp3".to_owned(),
        path: None,
        begin: 0.0,
        end: Some(780.0),
        found: false,
    };
    let expected = MediaOverlays {
        overlays: vec![
            MediaOverlay {
                path: "EPUB/audio/one.smil".to_owned(),
                documents: vec![one.to_owned()],
                duration: Some(1949.0),
                sequences: vec![
                    sequence(
                        Some("b"),
                        None,
                        text(one, None, true),
                        "bodymatter chapter",
                        0,
                        4,
                    ),
                    sequence(
                        Some("s"),
                        Some(0),
                        text(one, Some("title"), true),
                        "figure",
                        0,
                        3,
                    ),
                    sequence(None, Some(1), text(one, Some("f"), true), "", 1, 2),
                ],
                phrases: vec![
                    phrase(
                        "one",
                        1,
                        text(one, Some("title"), true),
                        clip("a b.mp3", mp3, 1403.84, Some(1414.221), true),
                        "",
                    ),
                    phrase(
                        "two",
                        2,
                        text(one, Some("f"), true),
                        clip("a%20b.mp3", mp3, 2.345, None, true),
                        "",
                    ),
                    phrase("spoken", 1, text(one, Some("p1"), true), None, "pagebreak"),
                    phrase(
                        "three",
                        0,
                        text(one, Some("caf\u{E9} 1"), true),
                        Some(remote),
                        "",
                    ),
                ],
            },
            MediaOverlay {
                path: "EPUB/audio/two.smil".to_owned(),
                documents: vec!["EPUB/text/two.xhtml".to_owned()],
                duration: Some(7.5),
                sequences: vec![sequence(None, None, None, "", 0, 1)],
                phrases: vec![phrase(
                    "four",
                    0,
                    text("EPUB/text/two.xhtml", None, true),
                    clip("a b.mp3", mp3, 0.0, None, true),
                    "",
                )],
            },
        ],
        duration: Some(5780.0),
        narrators: vec!["Joe Speaker".to_owned(), "Ann Other".to_owned()],
        active_class: Some("-now".to_owned()),
        playback_active_class: Some("-playing".to_owned()),
        defects: Vec::new(),
    };
    assert_eq!(read, expected);

    // The pages of the book are what they are without its narration.
    let document = synthesised("a narrated book", Document::open(book).expect("a book"));
    assert_eq!(document.page_count(), 3);
    let warnings = document.archive().expect("a report").warnings();
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// The book with `metadata` in its package document's, and these attributes on its root.
fn with_metadata(book: &[u8], attributes: &str, metadata: &str) -> Vec<u8> {
    let entries = epub_support::entries(book);
    let entries: Vec<OcfEntry> = entries
        .iter()
        .map(|entry| {
            let bytes = epub_support::read(book, &entry.name).expect("it reads");
            match entry.name.as_str() {
                "mimetype" => OcfEntry::stored("mimetype", &bytes),
                "EPUB/content.opf" => {
                    let package = String::from_utf8(bytes).expect("text");
                    let package = package.replace("</metadata>", &format!("{metadata}</metadata>"));
                    let package = package.replace("<package ", &format!("<package {attributes} "));
                    OcfEntry::deflated("EPUB/content.opf", package.as_bytes())
                }
                name => OcfEntry::deflated(name, &bytes),
            }
        })
        .collect();
    let directory: Vec<usize> = (0..entries.len()).collect();
    ocf_zip(&entries, &directory)
}

/// **What names something that is not there is still read, and says so**: an element, a
/// content document, an audio file, an overlay itself. A time that is none is as good as
/// none (SMIL 3.0), and a clip that ends before it begins goes on to the end of its file.
#[test]
fn what_an_overlay_names_and_is_not_there_is_named() {
    let page = chapter("", r#"<p id="p">One</p>"#);
    let overlay = smil(
        r#" epub:textref="gone.xhtml""#,
        &[
            par("1", "one.xhtml#none", r#"src="gone.mp3" clipBegin="1s""#),
            par(
                "2",
                "gone.xhtml#p",
                r#"src="a.mp3" clipBegin="1:2:3" clipEnd="soon""#,
            ),
            par(
                "3",
                "one.xhtml#p",
                r#"src="a.mp3" clipBegin="9s" clipEnd="00:09""#,
            ),
            par("4", "one.xhtml#p", r#"src="" clipEnd="1s""#),
            par(
                "5",
                "one.xhtml#p",
                r#"src="a.mp3" clip-begin="npt=2s" clip-end="npt=3s""#,
            ),
            r#"<par id="6"><audio src="a.mp3"/><text src="https://example.org/"/></par>"#
                .to_owned(),
            r#"<par id="7"><video><text src="no.xhtml"/></video><text src="one.xhtml#p"/>"#
                .to_owned(),
            r#"<text src="one.xhtml"/><audio src="a.mp3"/><audio src="gone.mp3"/></par>"#
                .to_owned(),
            r#"<other xmlns="urn:x"><par><text src="one.xhtml"/></par></other>text"#.to_owned(),
        ]
        .concat(),
    );
    let items = manifest(&[
        ("c", "one.xhtml", XHTML, "o"),
        ("d", "two.xhtml", XHTML, "nobody"),
        ("e", "three.xhtml", XHTML, "gone"),
        ("f", "four.xhtml", XHTML, "gone"),
        ("o", "one.smil", SMIL, ""),
        ("gone", "gone.smil", SMIL, ""),
    ]);
    let book = with_metadata(
        &packaged_book(
            &items,
            r#"<itemref idref="c"/>"#,
            &[
                ("EPUB/one.xhtml", &page),
                ("EPUB/one.smil", &overlay),
                ("EPUB/a.mp3", b"ID3"),
            ],
        ),
        "",
        r##"<meta property="media:duration" refines="#o">an hour</meta>"##,
    );
    let read = MediaOverlays::read(&book).expect("a book");
    let one = "EPUB/one.xhtml";
    let mp3 = |begin, end| clip("a.mp3", "EPUB/a.mp3", begin, end, true);
    let p = || text(one, Some("p"), true);
    let expected = [
        (
            text(one, Some("none"), false),
            clip("gone.mp3", "EPUB/gone.mp3", 1.0, None, false),
        ),
        (text("EPUB/gone.xhtml", Some("p"), false), mp3(0.0, None)),
        (p(), mp3(9.0, None)),
        (p(), None),
        (p(), mp3(2.0, Some(3.0))),
        (None, mp3(0.0, None)),
        (p(), mp3(0.0, None)),
    ];
    assert_eq!(read.overlays.len(), 2);
    let phrases = &read.overlays[0].phrases;
    let found: Vec<_> = phrases
        .iter()
        .map(|phrase| (&phrase.text, &phrase.audio))
        .collect();
    let expected: Vec<_> = expected.iter().map(|(text, audio)| (text, audio)).collect();
    assert_eq!(found, expected);
    assert_eq!(read.overlays[0].duration, None);
    let missing = &read.overlays[1];
    assert_eq!(missing.path, "EPUB/gone.smil");
    assert_eq!(missing.documents, ["EPUB/three.xhtml", "EPUB/four.xhtml"]);
    assert!(missing.phrases.is_empty() && missing.sequences.is_empty());
    let overlay = "EPUB/one.smil";
    let mut defects = read.defects;
    defects.sort_by_key(|defect| (defect.item.clone(), format!("{:?}", defect.problem)));
    assert_eq!(
        defects,
        [
            defect("EPUB/gone.smil", OverlayProblem::Missing, 1),
            defect(overlay, OverlayProblem::AudioMissing, 2),
            defect(overlay, OverlayProblem::ClipEndsFirst, 1),
            defect(overlay, OverlayProblem::Clock, 3),
            defect(overlay, OverlayProblem::DocumentMissing, 2),
            defect(overlay, OverlayProblem::ElementMissing, 1),
            defect(overlay, OverlayProblem::NoText, 1),
            defect("EPUB/two.xhtml", OverlayProblem::NoOverlay, 1),
        ]
    );
}

/// An overlay whose markup stops is read as far as it goes, and a file that is no overlay is
/// named and holds nothing. What is read of the first says which phrases its open sequences
/// hold.
#[test]
fn an_overlay_that_does_not_read_is_read_as_far_as_it_does() {
    let page = chapter("", r#"<p id="p">One</p>"#);
    let whole = smil(
        "",
        &format!(
            r#"<seq epub:textref="a.xhtml">{}{}</seq>"#,
            par("1", "a.xhtml#p", r#"src="a.mp3""#),
            par("2", "a.xhtml#p", r#"src="a.mp3""#),
        ),
    );
    let cut = whole.len() - "<audio src=\"a.mp3\"/></par></seq></body></smil>".len();
    let files: [(&str, &[u8]); 6] = [
        ("EPUB/a.xhtml", &page),
        ("EPUB/b.xhtml", &page),
        ("EPUB/a.mp3", b"ID3"),
        ("EPUB/cut.smil", &whole[..cut]),
        ("EPUB/page.smil", &page),
        ("EPUB/bytes.smil", &[0xFF, 0x00, 0x12]),
    ];
    let items = manifest(&[
        ("a", "a.xhtml", XHTML, "cut"),
        ("b", "b.xhtml", XHTML, "page"),
        ("c", "c.xhtml", XHTML, "bytes"),
        ("cut", "cut.smil", SMIL, ""),
        ("page", "page.smil", SMIL, ""),
        ("bytes", "bytes.smil", SMIL, ""),
    ]);
    let book = packaged_book(&items, r#"<itemref idref="a"/>"#, &files);
    let read = MediaOverlays::read(&book).expect("a book");
    let [cut, page, bytes] = &read.overlays[..] else {
        panic!("three overlays: {:?}", read.overlays);
    };
    let ids: Vec<Option<&str>> = cut
        .phrases
        .iter()
        .map(|phrase| phrase.id.as_deref())
        .collect();
    assert_eq!(ids, [Some("1"), Some("2")]);
    assert_eq!(cut.phrases[1].audio, None);
    let held: Vec<(usize, usize)> = cut.sequences.iter().map(|s| (s.first, s.after)).collect();
    assert_eq!(held, [(0, 2), (0, 2)]);
    assert!(page.phrases.is_empty() && bytes.phrases.is_empty());
    let named: Vec<(&str, OverlayProblem, usize)> = read
        .defects
        .iter()
        .map(|defect| (&*defect.item, defect.problem, defect.count))
        .collect();
    assert_eq!(
        named,
        [
            ("EPUB/cut.smil", OverlayProblem::Unreadable, 1),
            ("EPUB/page.smil", OverlayProblem::Unreadable, 1),
            ("EPUB/bytes.smil", OverlayProblem::Unreadable, 1),
        ]
    );
}

/// The properties of an overlay are known by their vocabulary and not by how a package
/// spells its prefix (§D.1.4), and what a duration refines by the item or by its file.
#[test]
fn the_properties_are_known_by_their_vocabulary() {
    let page = chapter("", "<p>One</p>");
    let overlay = smil("", &par("1", "a.xhtml", r#"src="a.mp3""#));
    let items = manifest(&[("a", "a.xhtml", XHTML, "o"), ("o", "o/a.smil", SMIL, "")]);
    let book = packaged_book(
        &items,
        r#"<itemref idref="a"/>"#,
        &[("EPUB/a.xhtml", &page), ("EPUB/o/a.smil", &overlay)],
    );
    let read = |attributes: &str, metadata: &str| {
        let read = MediaOverlays::read(&with_metadata(&book, attributes, metadata));
        let read = read.expect("a book");
        (
            read.duration,
            read.overlays[0].duration,
            read.narrators.len(),
        )
    };
    let mapped = r#"prefix="foaf: http://xmlns.com/foaf/spec/
        mo: http://www.idpf.org/epub/vocab/overlays/# ""#;
    let metadata = concat!(
        r##"<meta property="mo:duration" refines="o/a.smil">9s</meta>"##,
        r##"<meta property="media:duration">8s</meta>"##,
        r##"<meta property="foaf:narrator">Nobody</meta><meta property="narrator">No</meta>"##
    );
    assert_eq!(read(mapped, metadata), (Some(8.0), Some(9.0), 0));
    assert_eq!(read("", metadata), (Some(8.0), None, 0));
    let taken = r#"prefix="media: http://example.org/media/""#;
    assert_eq!(read(taken, metadata), (None, None, 0));
}

/// A book with no narration has none and nothing is wrong with it, and what is no book is
/// refused as it is when it is opened.
#[test]
fn a_book_without_overlays_has_none() {
    let page = chapter("", "<p>One</p>");
    let book = packaged_book(
        &manifest(&[("a", "a.xhtml", XHTML, "")]),
        r#"<itemref idref="a"/>"#,
        &[("EPUB/a.xhtml", &page)],
    );
    assert_eq!(MediaOverlays::read(&book), Ok(MediaOverlays::default()));
    let refused = |bytes: &[u8]| MediaOverlays::read(bytes).err();
    assert_eq!(refused(b"%PDF-1.7"), Some(ArchiveRefusal::NotAZip));
    let comic = ocf_zip(&[OcfEntry::stored("1.png", b"no")], &[0]);
    assert_eq!(refused(&comic), Some(ArchiveRefusal::UnreadableContainer));
}
