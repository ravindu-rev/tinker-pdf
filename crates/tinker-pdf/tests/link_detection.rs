//! Link detection (`docs/features/content-and-text.md`, "Link detection"):
//! the URLs and e-mail addresses a page's text writes, reported with their
//! targets and quads, and written as link annotations.
//!
//! The pages are Helvetica lines the builder writes at known places, so every
//! link's text, the lines it lies on and where on each it starts are known
//! from the page as it is built: wrapped across a soft line break, in
//! brackets, at a sentence's end, beside an address and after `mailto:`. Every
//! expected quad is computed here from what [`tinker_pdf::Page::text`]
//! reports for those characters — the first one's left edge to the last one's
//! right — and the answer is held to the whole list, so a link the page does
//! not write fails as surely as one it writes and is missed. The links
//! written as annotations are read back from the saved file by the reader's
//! own link and annotation listings.

mod written_support;

use tinker_pdf::{
    create_links, Action, AnnotationPayload, DetectedLink, DetectedLinkKind, Document, LinkOutcome,
    Quad, Target, TextLine, WriteOptions,
};
use tinker_pdf_cos::build::DocumentBuilder;

/// `line` as a PDF literal string's body in `WinAnsiEncoding`: ASCII as it
/// is, the three characters a literal escapes escaped, and a Latin-1 letter
/// by its code as an octal escape (`\374` is `ü`).
fn escape(line: &str) -> String {
    let mut out = String::new();
    for c in line.chars() {
        match c {
            '\\' | '(' | ')' => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            '\u{A0}'..='\u{FF}' => out.push_str(&format!("\\{:03o}", u32::from(c))),
            other => panic!("{other:?} is no character these pages draw"),
        }
    }
    out
}

/// A link annotation a page carries from its producer: the page's index, its
/// rectangle and its URI.
type OwnLink<'a> = (usize, [f64; 4], &'a str);

/// The bytes of a document of Helvetica pages: each page its blocks, each
/// block its lines, the lines of a block 14 points apart at 12 points and
/// the blocks 60 apart, far enough for the reader to part them; and the link
/// annotations `links` names, as their producer wrote them.
fn helvetica_bytes(pages: &[&[&[&str]]], links: &[OwnLink<'_>]) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    for (index, blocks) in pages.iter().enumerate() {
        let mut content = String::from("BT /F0 12 Tf ");
        let mut y = 760.0;
        for block in *blocks {
            for line in *block {
                content.push_str(&format!("1 0 0 1 40 {y} Tm ({}) Tj ", escape(line)));
                y -= 14.0;
            }
            y -= 46.0;
        }
        content.push_str("ET");
        builder.add_page(612.0, 792.0, |page| {
            page.raw(content.as_bytes());
            for &(at, [x0, y0, x1, y1], uri) in links {
                if at == index {
                    assert!(page.link(x0, y0, x1, y1, &Target::Uri(uri.to_owned())));
                }
            }
        });
    }
    builder.finish()
}

/// A document of Helvetica pages, as [`helvetica_bytes`] writes them with no
/// link of their own.
fn helvetica(pages: &[&[&[&str]]]) -> Document {
    let bytes = helvetica_bytes(pages, &[]);
    written_support::authored("the link pages", &bytes)
}

/// The page with links: one block of every kind of link and every way one
/// ends, and a block whose URL ends its line before the next sentence.
const LINKS: &[&[&str]] = &[
    &[
        "Read https://example.com/docs/guide.html for details.",
        "Or visit www.example.org/start, then write to alice@example.com.",
        "(See https://en.example.org/wiki/Bracket_(disambiguation).) And",
        "[www.example.net] and <https://example.com/a?b=c&d=e#f>.",
        "The archive moved to https://archive.example.com/2024/reports/",
        "annual/summary.pdf, so update your bookmarks.",
        "Is the mirror at ftp://files.example.com/pub? Write mailto:bob@example.org!",
        "Search https://example.com/search?",
        "q=link+detection&lang=en or try https://example.com/very-long-",
        "address-here if it is gone.",
    ],
    &["Docs live at https://example.com/", "Next, read the notes."],
];

/// The page of prose that writes no link: a scheme with no host, `www.` with
/// no domain, an address with no domain, ratios, numbers and a `www` inside a
/// host.
const PROSE: &[&[&str]] = &[&[
    "Prices rose 3.5% in Q2; see note 4, e.g. a/b or x@y.",
    "The http:// scheme, the www. prefix and user@localhost",
    "name no link, nor do 10:30, 1.2.3 or sub.www.example.com.",
]];

/// One link the page writes: what it is, its text and its target, and the
/// lines of its block it lies on with the text it holds on each.
struct Expected {
    kind: DetectedLinkKind,
    text: &'static str,
    target: &'static str,
    block: usize,
    pieces: &'static [(usize, &'static str)],
}

fn expected() -> Vec<Expected> {
    use DetectedLinkKind::{Email, Url, Www};
    vec![
        Expected {
            kind: Url,
            text: "https://example.com/docs/guide.html",
            target: "https://example.com/docs/guide.html",
            block: 0,
            pieces: &[(0, "https://example.com/docs/guide.html")],
        },
        Expected {
            kind: Www,
            text: "www.example.org/start",
            target: "http://www.example.org/start",
            block: 0,
            pieces: &[(1, "www.example.org/start")],
        },
        Expected {
            kind: Email,
            text: "alice@example.com",
            target: "mailto:alice@example.com",
            block: 0,
            pieces: &[(1, "alice@example.com")],
        },
        // The bracket the link opened is kept, and the one it did not and the
        // full stop between them are left out.
        Expected {
            kind: Url,
            text: "https://en.example.org/wiki/Bracket_(disambiguation)",
            target: "https://en.example.org/wiki/Bracket_(disambiguation)",
            block: 0,
            pieces: &[(2, "https://en.example.org/wiki/Bracket_(disambiguation)")],
        },
        Expected {
            kind: Www,
            text: "www.example.net",
            target: "http://www.example.net",
            block: 0,
            pieces: &[(3, "www.example.net")],
        },
        Expected {
            kind: Url,
            text: "https://example.com/a?b=c&d=e#f",
            target: "https://example.com/a?b=c&d=e#f",
            block: 0,
            pieces: &[(3, "https://example.com/a?b=c&d=e#f")],
        },
        // Wrapped after a `/`, the next line's word the rest of the path.
        Expected {
            kind: Url,
            text: "https://archive.example.com/2024/reports/annual/summary.pdf",
            target: "https://archive.example.com/2024/reports/annual/summary.pdf",
            block: 0,
            pieces: &[
                (4, "https://archive.example.com/2024/reports/"),
                (5, "annual/summary.pdf"),
            ],
        },
        // A question ends after the URL; an address after `mailto:` and
        // before an exclamation.
        Expected {
            kind: Url,
            text: "ftp://files.example.com/pub",
            target: "ftp://files.example.com/pub",
            block: 0,
            pieces: &[(6, "ftp://files.example.com/pub")],
        },
        Expected {
            kind: Email,
            text: "mailto:bob@example.org",
            target: "mailto:bob@example.org",
            block: 0,
            pieces: &[(6, "mailto:bob@example.org")],
        },
        // Wrapped after a `?`, the next line's word a query.
        Expected {
            kind: Url,
            text: "https://example.com/search?q=link+detection&lang=en",
            target: "https://example.com/search?q=link+detection&lang=en",
            block: 0,
            pieces: &[
                (7, "https://example.com/search?"),
                (8, "q=link+detection&lang=en"),
            ],
        },
        // Wrapped after a hyphen, which the URL keeps.
        Expected {
            kind: Url,
            text: "https://example.com/very-long-address-here",
            target: "https://example.com/very-long-address-here",
            block: 0,
            pieces: &[(8, "https://example.com/very-long-"), (9, "address-here")],
        },
        // A URL ending its line before the next sentence stays itself.
        Expected {
            kind: Url,
            text: "https://example.com/",
            target: "https://example.com/",
            block: 1,
            pieces: &[(0, "https://example.com/")],
        },
    ]
}

/// The quad of `piece`, found in `line` once, from its first character's
/// left edge to its last one's right, as the page's text reports them.
fn quad_of(line: &TextLine, piece: &str) -> Quad {
    let start = line.text.find(piece).expect("the piece is on its line");
    assert_eq!(
        line.text.matches(piece).count(),
        1,
        "{piece:?} is on its line once"
    );
    let end = start + piece.len();
    let mut covered = Vec::new();
    let mut at = 0usize;
    for c in &line.chars {
        let next = at + c.text.len();
        if next > start && at < end {
            covered.push(c);
        }
        at = next;
    }
    let (first, last) = (covered[0], covered[covered.len() - 1]);
    Quad {
        ul: first.quad.ul,
        ll: first.quad.ll,
        ur: last.quad.ur,
        lr: last.quad.lr,
    }
}

/// **The links a page writes are reported, and nothing else**: every URL
/// with a scheme, every one from `www.` and every e-mail address on a page of
/// them — wrapped across a soft line break after a `/`, a `?` and a hyphen,
/// in brackets, at a sentence's end, after `mailto:` — with exactly its
/// kind, text, target and a quad a line, in reading order; and a page of
/// prose that writes none reports none.
#[test]
fn known_links_are_reported_and_nothing_else() {
    let document = helvetica(&[LINKS, PROSE]);
    let page = document.page(0).expect("the page with links");
    let text = page.text();
    let blocks = text.blocks();
    assert_eq!(blocks.len(), LINKS.len(), "the page's blocks are its own");
    for (block, lines) in blocks.iter().zip(LINKS) {
        let read: Vec<&str> = block.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(&read, lines, "each line read as written");
    }

    let found = page.detected_links();
    let expected = expected();
    let texts: Vec<&str> = found.iter().map(|link| link.text.as_str()).collect();
    let wanted: Vec<&str> = expected.iter().map(|link| link.text).collect();
    assert_eq!(texts, wanted, "the links, in reading order, and no other");
    for (link, want) in found.iter().zip(&expected) {
        assert_eq!(link.kind, want.kind, "{}", want.text);
        assert_eq!(link.target, want.target, "{}", want.text);
        let quads: Vec<Quad> = want
            .pieces
            .iter()
            .map(|(line, piece)| quad_of(&blocks[want.block].lines[*line], piece))
            .collect();
        assert_eq!(link.quads, quads, "{}", want.text);
        // A piece a line, and the pieces are the text.
        let pieces: String = want.pieces.iter().map(|(_, piece)| *piece).collect();
        assert_eq!(pieces, want.text);
    }

    let prose = document.page(1).expect("the page of prose");
    let read: Vec<String> = prose.text().blocks()[0]
        .lines
        .iter()
        .map(|l| l.text.clone())
        .collect();
    assert_eq!(read, PROSE[0], "the prose read as written");
    assert_eq!(prose.detected_links(), Vec::new(), "prose writes no link");
}

/// The page of a link whose host is not ASCII, beside one that is.
const IRI: &[&[&str]] =
    &[&["Read https://b\u{fc}cher.example/katalog or write to info@example.com today."]];

/// The quadrilaterals a link annotation's `/QuadPoints` hold for `link`, as
/// 12.5.6.5 Table 173 orders a link's: counter-clockwise from the lower left.
fn quad_points(link: &DetectedLink) -> Vec<[f64; 8]> {
    link.quads
        .iter()
        .map(|q| {
            [
                q.ll.0, q.ll.1, q.lr.0, q.lr.1, q.ur.0, q.ur.1, q.ul.0, q.ul.1,
            ]
        })
        .collect()
}

/// `written` within the six decimals the writer keeps of `wanted`.
#[track_caller]
fn close(written: &[f64], wanted: &[f64]) {
    assert_eq!(written.len(), wanted.len());
    for (a, b) in written.iter().zip(wanted) {
        assert!((a - b).abs() <= 1e-6, "{written:?} against {wanted:?}");
    }
}

/// **Created links validate and read back**: the link page, a page of an
/// address beside a URL whose host is not ASCII, and the page of prose, with a
/// link of the producer's own over `www.example.net`, have their detected
/// links written as link annotations through the editor — every one but the
/// link the page's own covers. The saved file passes the strict validator, its
/// annotations read back as links whose `/URI` actions are the detected
/// targets, the one that is not ASCII as the URI RFC 3987 maps it to, each live
/// over its quads in `/QuadPoints` inside a `/Rect` holding them, and running
/// it again — on the same editor, and on the saved file — writes nothing. A
/// target with a character no IRI has is reported and not written.
#[test]
fn created_links_validate_and_read_back() {
    let pages: &[&[&[&str]]] = &[LINKS, IRI, PROSE];
    // Where `www.example.net` stands, for the producer's own link over it.
    let plain = helvetica(pages);
    let net = plain
        .page(0)
        .expect("the link page")
        .detected_links()
        .into_iter()
        .find(|link| link.text == "www.example.net")
        .expect("the bracketed link");
    let (x0, y0, x1, y1) = net.quads[0].bounds();
    let own = [x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0];
    let input = helvetica_bytes(pages, &[(0, own, "http://www.example.net/")]);
    let document = written_support::authored("the link pages with a link of their own", &input);

    let mut editor = document.editor();
    let mut detected = Vec::new();
    for index in 0..document.page_count() {
        let links = document.page(index).expect("a page").detected_links();
        let outcomes = create_links(&mut editor, index, &links).expect("the page is there");
        assert_eq!(outcomes.len(), links.len());
        detected.push((links, outcomes));
    }
    assert_eq!(create_links(&mut editor, 3, &[]), None, "no fourth page");

    // The link page: every link written but the one its own link covers.
    let (links, outcomes) = &detected[0];
    assert_eq!(links.len(), expected().len());
    for (link, outcome) in links.iter().zip(outcomes) {
        if link.text == "www.example.net" {
            assert_eq!(*outcome, LinkOutcome::Covered);
        } else {
            assert!(matches!(outcome, LinkOutcome::Created(_)), "{}", link.text);
        }
    }
    // The address and the URL whose host is not ASCII are both written; that
    // host as U+FFFD stands for no URI, and is reported.
    let (links, outcomes) = &detected[1];
    let read: Vec<(&str, LinkOutcome)> = links
        .iter()
        .map(|link| link.text.as_str())
        .zip(outcomes.iter().copied())
        .collect();
    assert_eq!(read[0].0, "https://b\u{fc}cher.example/katalog");
    assert_eq!(read[1].0, "info@example.com");
    assert_eq!(read.len(), 2);
    assert!(read
        .iter()
        .all(|(_, outcome)| matches!(outcome, LinkOutcome::Created(_))));
    let mut lost = links[0].clone();
    lost.target = "https://b\u{fffd}cher.example/katalog".to_owned();
    let mut other = document.editor();
    assert_eq!(
        create_links(&mut other, 1, &[lost]),
        Some(vec![LinkOutcome::NotAscii])
    );
    assert!(!other.is_dirty(), "and nothing is written for it");
    assert!(detected[2].0.is_empty(), "prose writes no link");

    // Twice on one editor: nothing more.
    for (index, (links, _)) in detected.iter().enumerate() {
        let again = create_links(&mut editor, index as u32, links).expect("the page");
        assert!(
            again.iter().all(|o| !matches!(o, LinkOutcome::Created(_))),
            "page {index}: {again:?}"
        );
    }

    let saved = editor.save(&WriteOptions::default());
    let reopened =
        written_support::rewritten("the link pages with their links written", &input, &saved);

    // Read back: each page's links are its own and those written, in the
    // order written, each a `/URI` action to its detected target, live over
    // its quads inside its `/Rect`.
    for (index, (links, outcomes)) in detected.iter().enumerate() {
        let page = reopened.page(index as u32).expect("a page");
        let mut wanted: Vec<(String, Vec<[f64; 8]>)> = Vec::new();
        if index == 0 {
            wanted.push(("http://www.example.net/".to_owned(), Vec::new()));
        }
        for (link, outcome) in links.iter().zip(outcomes) {
            if matches!(outcome, LinkOutcome::Created(_)) {
                let uri = link.target.replace('\u{fc}', "%C3%BC");
                wanted.push((uri, quad_points(link)));
            }
        }
        let read = page.links();
        assert_eq!(read.len(), wanted.len(), "page {index}'s links");
        let annotations = page.annotations();
        assert_eq!(
            annotations.len(),
            wanted.len(),
            "page {index}'s annotations"
        );
        for ((link, annotation), (target, quads)) in read.iter().zip(&annotations).zip(&wanted) {
            assert_eq!(
                link.target,
                Some(Action::Uri(target.as_bytes().to_vec())),
                "page {index}"
            );
            let AnnotationPayload::Link { quads: written, .. } = &annotation.payload else {
                panic!("a link annotation: {:?}", annotation.payload);
            };
            close(&written.concat(), &quads.concat());
            for quad in written {
                for corner in quad.chunks_exact(2) {
                    let (x, y) = (corner[0], corner[1]);
                    assert!(
                        link.rect.x0 <= x
                            && x <= link.rect.x1
                            && link.rect.y0 <= y
                            && y <= link.rect.y1,
                        "a corner of {target}'s quads outside its /Rect"
                    );
                }
            }
        }
        // Every link the page writes now has its annotation.
        if index == 0 {
            assert_eq!(read.len(), links.len());
        }
    }

    // And on the saved file: nothing more.
    let mut again = reopened.editor();
    for index in 0..reopened.page_count() {
        let links = reopened.page(index).expect("a page").detected_links();
        let outcomes = create_links(&mut again, index, &links).expect("the page");
        assert!(
            outcomes
                .iter()
                .all(|o| !matches!(o, LinkOutcome::Created(_))),
            "page {index}: {outcomes:?}"
        );
    }
    assert!(!again.is_dirty(), "a second run writes nothing");
}
