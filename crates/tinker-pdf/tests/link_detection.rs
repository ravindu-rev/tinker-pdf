//! Link detection (ROADMAP row FT-36): the URLs and e-mail addresses a page's
//! text writes, reported with their targets and quads.
//!
//! The pages are Helvetica lines the builder writes at known places, so every
//! link's text, the lines it lies on and where on each it starts are known
//! from the page as it is built: wrapped across a soft line break, in
//! brackets, at a sentence's end, beside an address and after `mailto:`. Every
//! expected quad is computed here from what [`tinker_pdf::Page::text`]
//! reports for those characters — the first one's left edge to the last one's
//! right — and the answer is held to the whole list, so a link the page does
//! not write fails as surely as one it writes and is missed.

mod written_support;

use tinker_pdf::{DetectedLinkKind, Document, Quad, TextLine};
use tinker_pdf_cos::build::DocumentBuilder;

/// `line` as a PDF literal string's body: ASCII as it is, the three
/// characters a literal escapes escaped.
fn escape(line: &str) -> String {
    let mut out = String::new();
    for c in line.chars() {
        assert!(c.is_ascii(), "{c:?} is no character these pages draw");
        if matches!(c, '\\' | '(' | ')') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A document of Helvetica pages: each page its blocks, each block its
/// lines, the lines of a block 14 points apart at 12 points and the blocks
/// 60 apart, far enough for the reader to part them.
fn helvetica(pages: &[&[&[&str]]]) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    for blocks in pages {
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
        builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    }
    let bytes = builder.finish();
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
