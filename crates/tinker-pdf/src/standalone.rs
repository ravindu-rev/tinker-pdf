//! A document that is one file and not a container: a standalone SVG, a bare
//! image, a loose XHTML file (tier 5's formats row).
//!
//! Every reader these need was already in the tree — `tinker-pdf-svg` and
//! `epub::svg` for an SVG, the comic path for a picture, the EPUB cascade,
//! layout and painter for a content document — and each of the three was
//! refused as not-a-PDF because nothing
//! asked whether the bytes were one of them. This module is that question and
//! the routing behind it. It adds no reader of its own: an SVG is a book of one
//! pre-paginated chapter, a loose XHTML file is a book of one reflowable
//! chapter, and a bare image is the comic of its one picture, each built by the
//! code that builds the larger document so the two cannot disagree. For a bare
//! image that is literal: it is paged by `cbz`'s own body, with no archive
//! around its one entry, and `tests/standalone.rs` holds it equal to a
//! one-entry CBZ in every format the comic path reads. Only an animated picture
//! is more than that entry, whose page is its first frame: opened by itself it
//! has a page for each.
//!
//! # What a file is, before it is opened
//!
//! A few bytes tell it, or as many as stand in front of a root element:
//!
//! ```
//! use tinker_pdf::cbz::ImageFormat;
//! use tinker_pdf::standalone::{sniff, Standalone, MAX_PROLOG_BYTES, SNIFF_WINDOW};
//!
//! assert_eq!(sniff(b"<?xml version='1.0'?><svg width='9'/>"), Some(Standalone::Svg));
//! assert_eq!(sniff(b"<!DOCTYPE html><p>Paid"), Some(Standalone::Html));
//! assert_eq!(sniff(b"GIF89a"), Some(Standalone::Image(ImageFormat::Gif)));
//! assert_eq!(sniff(b"%PDF-1.7"), None);
//! // A drawing behind a long comment is found, and behind too long a one is not.
//! let behind = |comment: usize| sniff(format!("<!--{}--><svg/>", " ".repeat(comment)).as_bytes());
//! assert_eq!(behind(2 * SNIFF_WINDOW), Some(Standalone::Svg));
//! assert_eq!(behind(MAX_PROLOG_BYTES), None);
//! ```
//!
//! # An address that has its own bytes
//!
//! What a `data:` URL carries, written as it is or in base64:
//!
//! ```
//! use tinker_pdf::standalone::{base64_decode, data_url};
//!
//! let paid = Some(b"Paid in full".to_vec());
//! assert_eq!(data_url("data:text/plain,Paid%20in%20full"), paid);
//! assert_eq!(data_url("data:text/plain;base64,UGFpZCBpbiBmdWxs"), paid);
//! assert_eq!(data_url("https://example.org/paid.txt"), None);
//! // As a file of a mail or a picture of a book has it, in lines.
//! assert_eq!(base64_decode(b"UGFpZCBp\r\nbiBmdWxs"), paid);
//! ```
//!
//! # The sniff, and why a PDF always wins it
//!
//! [`sniff`] answers `None` for anything carrying `%PDF-` in its first
//! [`tinker_pdf_cos::limits::MAX_HEADER_SCAN`] bytes, which is exactly where
//! the COS parser looks for a header and opens what follows it as the PDF — so
//! a PDF with junk in front of it, and a polyglot that is a PDF and something
//! else, stay PDFs wherever the parser would have read them as one. (7.5.2
//! puts the header first and names no window; 1 024 bytes is Acrobat's
//! implementation note, and the parser's 4 096 is the leniency this build
//! already extends, so it is the one a sniff in front of it must not undercut.)
//! Past that, an image is told by its magic at offset zero, exactly as
//! [`crate::cbz::image_format`] tells a page, and a markup document by the name of its
//! root element once the prolog is skipped: the byte-order mark, white space,
//! the XML declaration and any processing instruction, comments, and the
//! document type declaration with its internal subset — in UTF-8, or in the
//! UTF-16 `tinker-pdf-xml` decodes (see `narrowed`). A root is never searched
//! for: what stands before it is walked, and anything that is no prolog ends
//! the walk, because a sniff that scans is one that finds `<svg` inside a PDF's
//! stream.
//!
//! **Two of its answers are given after the parser, not before it.** A PDF whose
//! header is damaged or gone is still read by the objects in it, and it may
//! begin with anything; so what says little is asked last, of bytes in which
//! the parser found no object (`sniff_last`), and a file that opens as a PDF
//! stays the PDF it is:
//!
//! - **A root past the first [`SNIFF_WINDOW`] bytes**, behind a licence in a
//!   comment, a document type declaration that lists its entities or a page of
//!   blank lines. The walk goes on for [`MAX_PROLOG_BYTES`].
//! - **A BMP.** Its signature is two bytes, `BM`, which is also how a text file
//!   about a car starts. A comic's entries are already known to be pictures, so
//!   [`crate::cbz::image_format`] can afford it alone; here the info header after
//!   it has to be one as well ([`tinker_pdf_filters::is_bmp`]).
//!
//! # What each one becomes
//!
//! - **An SVG** is laid out through [`crate::epub::lay_out_one`] as a
//!   pre-paginated chapter: one page, the size its root states, with the
//!   caller's page box as the viewport a root with no size of its own fills.
//! - **An XHTML or HTML file** is read into the EPUB reader's tree and laid
//!   out as a reflowable chapter at the caller's page box, with
//!   [`crate::epub::PAGE_MARGIN`] inside it. Its `<title>` is the document's
//!   `/Title`. It is read as XML first, in the single-byte encoding its
//!   declaration names if it names one, so a well-formed XHTML file is exactly
//!   an EPUB's chapter; **HTML that is not XML** — tag soup — is read again by
//!   HTML's own parser (`tinker_pdf_xml::html`, WHATWG §13.2), which reads
//!   every input to its end, and [`crate::ArchiveWarning::Markup`] says so
//!   with `MarkupDefect::NotXml` (`epub::xhtml::read_markup_or_html`).
//! - **A bare image** is the comic of that one picture, paged by
//!   [`crate::cbz`]'s own body (`cbz::pages_from_picture`) and not by a copy of
//!   it: one image pixel to one point (8.9.5.2), a JPEG, PNG, TIFF, JPEG 2000,
//!   GIF, WebP or BMP drawn, a multi-page TIFF one page per directory that is a page,
//!   an animated GIF or WebP one page per frame, as the animation shows it, and
//!   a format recognised and not decoded — AVIF — or bytes that will not decode
//!   one placeholder page naming why, exactly as a one-entry comic archive
//!   holding it.
//! - **An FB2** — a root named `FictionBook`, since tier 5's FB2 row — is
//!   translated by [`crate::fb2`] into an XHTML document and laid out as a
//!   loose XHTML file is, with [`crate::fb2::STYLESHEET`] ahead of the book's
//!   own sheet and its pictures answered from its own `<binary>` elements.
//!   `Document::open` also takes the `.fb2.zip` it is shipped as: a ZIP of one
//!   file whose bytes sniff as FB2.
//! - **A plain text** and a Markdown document are none of the sniff's, since nothing
//!   in a text says which of the two it is or that it is either:
//!   [`crate::Document::open_text`] and [`crate::Document::open_markdown`] are their
//!   doors, and each is translated into a tree and laid out as a loose XHTML file is.
//!   So is **a mail**, whose door is [`crate::Document::open_mail`]: each message of it
//!   and each document of markup in it a chapter, and its files the PDF's
//!   ([`crate::mail`]).
//!
//! # References, and what answers for them
//!
//! A stylesheet, a picture or a face a loose file names is not in its bytes.
//! RFC 2397's `data:` URL is the exception, which carries its own and is how a
//! self-contained HTML file embeds a picture: [`DataUrls`] answers those, and
//! hands everything else to whatever stands behind it. That is an FB2's own
//! `<binary>` elements first, and then the host the document was opened with
//! ([`crate::host_resources`]), which is asked for each by its name. Opened
//! with none, the file has nothing beside it, and each reference is named as
//! missing by the warning that is there for it.

use std::borrow::Cow;
#[cfg(feature = "html")]
use std::sync::Arc;

#[cfg(feature = "html")]
use tinker_pdf_cos::{CosDocument, DocumentEditor, EmbeddedFile, WriteOptions};
use tinker_pdf_filters::is_bmp;

use crate::book::BookLayout;
#[cfg(feature = "html")]
use crate::cbz::ArchiveWarning;
use crate::cbz::{image_format, ArchiveRefusal, ArchiveReport, ImageFormat};
#[cfg(feature = "html")]
use crate::epub::read::{Resources, Unavailable};
#[cfg(feature = "html")]
use crate::epub::{self, Loose};
use crate::host_resources::HostResources;
use crate::typography::Typography;
use crate::DocumentLimits;

/// The PDF that a document was made into, and the report of what that took.
pub(crate) type Made = (Vec<u8>, ArchiveReport);

/// How many bytes of a file say what it is before the PDF parser is asked.
///
/// Four kilobytes — the chunk a streamed open reads anyway
/// ([`crate::CHUNK_SIZE`]) — because the root element of a markup document
/// comes after its prolog, and an XML declaration, a generator's comment and a
/// doctype with a small internal subset fit in it. A prolog that does not is
/// walked on, for [`MAX_PROLOG_BYTES`], once the parser has found no PDF in the
/// file. The window is never less than the one a PDF header is looked for in, the
/// COS parser's [`tinker_pdf_cos::limits::MAX_HEADER_SCAN`], which a streamed open
/// relies on: the window it reads for this sniff is the one that header is looked
/// for in.
pub const SNIFF_WINDOW: usize = 4_096;

/// How many bytes of a file are walked for the root element of a markup document:
/// the longest prolog a document may have, with the name of its root, and open as
/// one.
///
/// A drawing program states its entities in the document type declaration, a
/// licence stands in a comment, and a template leaves the blank lines of what it
/// was made from; none of the three is long beside the document it opens. The
/// walk is linear in what it reads and keeps none of it, but for UTF-16, which it
/// copies at a byte a unit, so the cap bounds what is spent on a file that is no
/// document at all and begins as if it were.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends | 1 048 576 (the firing test's root is told by the last byte of it) |
/// | A comic archive, a fixed document or a book | 0: a container is told by its signature, and what its markup is by the names in it |
/// | **This cap** | **1 MiB** |
///
/// Reachable: a prolog is as long as its file, and `sniffing.rs`'s
/// `a_root_past_the_cap_is_no_document` puts one byte more in front of a root than
/// the cap has room for. The file is then refused as not a PDF, as any other is
/// that this build knows nothing of.
pub const MAX_PROLOG_BYTES: usize = 1 << 20;

/// Where a PDF header is looked for before anything else is: the COS parser's
/// own [`tinker_pdf_cos::limits::MAX_HEADER_SCAN`], because a header it would
/// find is a PDF it would open, and a sniff that looked in fewer bytes turned
/// a PDF behind junk that began like a picture or a markup document into a
/// synthesised one.
const PDF_HEADER_WINDOW: usize = tinker_pdf_cos::limits::MAX_HEADER_SCAN;

// The streamed open reads `SNIFF_WINDOW` bytes for this sniff, so a header past
// them would go unseen streamed and be seen buffered.
const _: () = assert!(SNIFF_WINDOW >= PDF_HEADER_WINDOW);
const _: () = assert!(MAX_PROLOG_BYTES > SNIFF_WINDOW);

/// What translating a document written in another language into the EPUB
/// reader's tree had to do, reported as
/// [`ArchiveWarning::Translation`] with a count.
///
/// One vocabulary for both translators, because they answer the same
/// question — *what of the source did not arrive as itself* — and a host
/// that reads one reads the other.
///
/// A text that nothing says the encoding of, read by a guess:
///
/// ```
/// use tinker_pdf::standalone::TranslationDefect;
/// use tinker_pdf::{ArchiveWarning, Document, OpenOptions};
///
/// let document = Document::open_text(b"Caf\xE9, 9 March".to_vec(), &OpenOptions::default())?;
/// let report = document.archive().ok_or("a report")?;
/// let guessed = ArchiveWarning::Translation {
///     item: String::new(),
///     defect: TranslationDefect::EncodingGuessed,
///     count: 1,
/// };
/// assert_eq!(report.warnings(), [guessed]);
/// assert_eq!(document.page(0).ok_or("a page")?.text().plain_text(), "Café, 9 March\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TranslationDefect {
    /// Markdown bytes that are not UTF-8, each malformed sequence read as
    /// U+FFFD.
    ///
    /// Remedy: save the file as UTF-8.
    NotUtf8,
    /// Raw HTML in Markdown, set as the text it is rather than passed through:
    /// a tag that is not well-formed XML would stop the reader and lose the
    /// rest of the document. Counted per tag, or per block, or per piece of one
    /// that a formula divides; a `math` element is a formula and no raw HTML.
    ///
    /// Remedy: write it in Markdown, or open the file as HTML.
    RawHtmlAsText,
    /// A Markdown block quote or list item that would have opened past
    /// [`crate::markdown::MAX_MARKDOWN_NESTING`], read as text instead; or an
    /// emphasis, strong emphasis or link that would have nested its element
    /// past the 202 elements that cap bounds a document to, set without the
    /// element and with its text, or a formula that would have, set as its
    /// source, so that the XML reader is never stopped by depth and nothing
    /// after the nest is lost. Of a mail, a part that has parts or is a message
    /// past [`crate::MAX_MAIL_NESTING`], attached as the file it is.
    ///
    /// Remedy: write the text with fewer quotes and lists inside each other.
    NestingTooDeep,
    /// A Markdown reference link read as the text it is written as, because
    /// the document's references had already copied
    /// [`crate::markdown::MAX_MARKDOWN_REFERENCE_BYTES`] — or the document's
    /// own length, if larger — out of their definitions.
    ///
    /// Remedy: raise `formats.max_markdown_reference_bytes`, of
    /// `OpenOptions::limits`, or write the links in place, or shorter ones.
    ReferenceBudgetSpent,
    /// An FB2 element FictionBook 2.1's schema does not define, or one in
    /// another namespace, read as its content: its text reaches the page and
    /// its structure does not.
    ///
    /// Remedy: none is needed for the text: it is there. Write the element that
    /// the schema has for it.
    UnknownElement,
    /// An FB2 `<binary>` whose base64 would not decode, so the picture that
    /// names it is not drawn.
    ///
    /// Remedy: write the picture into the book again.
    BinaryUnreadable,
    /// Bytes of an FB2, or of a mail's text, that the single-byte encoding it
    /// names leaves unmapped, each read as U+FFFD — the Encoding Standard's own
    /// *replacement* error mode. Counted per byte.
    ///
    /// Remedy: save the file as UTF-8, or name the encoding that it is in.
    UnmappedByte,
    /// Bytes of a plain text, or of a mail's, that are no character of the encoding it
    /// is in, by its byte-order mark, by what the mail says or by all the rest of it:
    /// each such sequence read as U+FFFD.
    ///
    /// Remedy: save the file as UTF-8, or name the encoding that it is in.
    MalformedText,
    /// A plain text, or a mail's that names no encoding, that neither has a byte-order
    /// mark nor is UTF-8, read as windows-1252, which has a character for each byte: a
    /// guess. Counted per byte past ASCII, any of which may be another character in the
    /// encoding the text was written in.
    ///
    /// Remedy: save the file as UTF-8, where a letter is not the one that was
    /// meant.
    EncodingGuessed,
    /// Control characters of a plain text that do nothing on a page, NUL among them,
    /// and code points that are no character: left out. A terminal's control sequence
    /// is counted once.
    ///
    /// Remedy: none is needed: they do nothing on a page.
    ControlDropped,
    /// Parts of a mail whose *Content-Transfer-Encoding* is none that RFC 2045 has:
    /// each taken as the bytes it came in.
    ///
    /// Remedy: save the mail again with the program that has it.
    TransferCodingUnknown,
    /// What of a mail's base64 or quoted-printable is neither: a character that is not
    /// in the alphabet, which is passed over, and an escape that is none, which stands
    /// as it is written.
    ///
    /// Remedy: get the mail again from where it came.
    TransferCodingDamaged,
    /// Texts of a mail in an encoding that is not read here, or that has no such name:
    /// each read as UTF-8 where it is that, and else as windows-1252.
    ///
    /// Remedy: open that part by itself, saved as UTF-8.
    CharsetNotDecoded,
    /// Parts of a mail that are said to have parts and have none that a boundary tells:
    /// each read by the boundary that its lines show, or else as a text.
    ///
    /// Remedy: get the mail again from where it came, or save its parts by
    /// themselves.
    PartsNotFound,
    /// Parts of a mail past [`crate::MAX_MAIL_PARTS`], left out.
    ///
    /// Remedy: raise `formats.max_mail_parts`, of `OpenOptions::limits`, or
    /// save the parts that are left by themselves.
    PartsLeftOut,
}

/// What a one-file document turned out to be.
///
/// Whether a file that was dropped on a window is a picture or a text to read:
///
/// ```
/// use tinker_pdf::standalone::sniff;
/// use tinker_pdf::Standalone;
///
/// let kind = |file: &[u8]| match sniff(file) {
///     Some(Standalone::Image(_) | Standalone::Svg) => "a picture",
///     Some(Standalone::Html | Standalone::Fb2) => "a text",
///     _ => "something else",
/// };
/// assert_eq!(kind(b"\x89PNG\r\n\x1A\n"), "a picture");
/// assert_eq!(kind(b"<html><body>Paid</body></html>"), "a text");
/// assert_eq!(kind(b"%PDF-1.7"), "something else");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Standalone {
    /// An SVG document: the root element's local name is `svg`.
    Svg,
    /// An XHTML or HTML document: the root element is one MIME Sniffing
    /// §7.1 calls HTML — `html`, `head`, `body`, `p`, `div`, `table` and the
    /// rest of its fifteen — in any case, or the document type declaration
    /// names `html`.
    Html,
    /// A FictionBook 2 document: the root element is `FictionBook`.
    Fb2,
    /// An image, by its magic at offset zero.
    Image(ImageFormat),
}

/// The first elements that make a file HTML: MIME Sniffing §7.1's patterns
/// `<HTML`, `<HEAD`, `<SCRIPT`, `<IFRAME`, `<H1`, `<DIV`, `<FONT`, `<TABLE`,
/// `<A`, `<STYLE`, `<TITLE`, `<B`, `<BODY`, `<BR` and `<P`, compared without
/// case. (Its `<!DOCTYPE HTML` and `<!--` patterns are the prolog walk's.)
const HTML_ROOTS: [&str; 15] = [
    "html", "head", "script", "iframe", "h1", "div", "font", "table", "a", "style", "title", "b",
    "body", "br", "p",
];

/// Whether the bytes are a one-file document this build opens, and which.
///
/// Reads at most [`MAX_PROLOG_BYTES`] bytes, and more than [`SNIFF_WINDOW`] of
/// them only where a prolog does not end before that. Answers `None` for anything
/// with `%PDF-` where the COS parser looks for a header — see the module comment
/// for why a PDF always wins, and for the two answers, a BMP and a root past
/// [`SNIFF_WINDOW`], that [`crate::Document::open`] takes only once the parser has
/// found no object in the file.
#[must_use]
pub fn sniff(bytes: &[u8]) -> Option<Standalone> {
    sniff_within(bytes, MAX_PROLOG_BYTES)
}

/// What [`sniff`] says where a prolog is of `most` bytes at the most.
pub(crate) fn sniff_within(bytes: &[u8], most: usize) -> Option<Standalone> {
    sniff_first(bytes).or_else(|| sniff_last(bytes, most))
}

/// What [`sniff`] says of bytes the PDF parser has not seen.
pub(crate) fn sniff_first(bytes: &[u8]) -> Option<Standalone> {
    let head = first(bytes, SNIFF_WINDOW);
    if has_pdf_header(head) {
        return None;
    }
    match image_format(head) {
        // Two bytes of signature; see the module comment.
        Some(ImageFormat::Bmp) | None => {}
        Some(format) => return Some(Standalone::Image(format)),
    }
    markup(head, head.len() < bytes.len()).kind
}

/// What [`sniff`] says of bytes that hold no PDF, which the parser has found out:
/// that they are a BMP, or a markup document whose prolog runs past
/// [`SNIFF_WINDOW`] and is of `most` bytes at the most.
pub(crate) fn sniff_last(bytes: &[u8], most: usize) -> Option<Standalone> {
    if has_pdf_header(bytes) {
        return None;
    }
    if is_bmp(bytes) {
        return Some(Standalone::Image(ImageFormat::Bmp));
    }
    let head = first(bytes, most);
    markup(head, head.len() < bytes.len()).kind
}

/// Whether [`sniff_last`] may say of a file what [`sniff_first`] does not, where
/// `head` is its first [`SNIFF_WINDOW`] bytes and it `goes_on` after them: what a
/// streamed open asks before it hands the file to the parser, since a file the
/// parser refuses is one it has to have whole.
pub(crate) fn may_be_told_last(head: &[u8], goes_on: bool) -> bool {
    !has_pdf_header(head) && (is_bmp(head) || (goes_on && markup(head, goes_on).is_cut))
}

/// The first `len` of the bytes, or all of them.
pub(crate) fn first(bytes: &[u8], len: usize) -> &[u8] {
    bytes.get(..len).unwrap_or(bytes)
}

/// Whether a PDF header stands where the COS parser looks for one.
pub(crate) fn has_pdf_header(bytes: &[u8]) -> bool {
    let window = first(bytes, PDF_HEADER_WINDOW);
    window.windows(5).any(|w| w == b"%PDF-")
}

/// What the beginning of a file says of it as markup.
struct Markup {
    /// The document it is.
    kind: Option<Standalone>,
    /// Whether the walk met the end of the bytes before a root element, so that
    /// more of the file may say what these do not.
    is_cut: bool,
}

/// The markup document the bytes begin, by the root element or the document type
/// declaration they show, where the file `goes_on` after them or does not.
fn markup(head: &[u8], goes_on: bool) -> Markup {
    let narrowed = narrowed(head);
    let Prolog {
        doctype,
        root,
        is_cut,
    } = prolog(&narrowed);
    // A name the bytes end in is whole only where the file ends there too: `<b`
    // is how `<books>` begins.
    let root = root.filter(|_| !(is_cut && goes_on));
    let root = root.map(|name| match name.iter().rposition(|&b| b == b':') {
        Some(colon) => name.get(colon + 1..).unwrap_or_default(),
        None => name,
    });
    let kind = match root {
        Some(b"svg") => Some(Standalone::Svg),
        // HTML lets a document leave out its `<html>`, its `<head>` and its
        // `<body>`, and tag soup often begins with whatever it begins with. The
        // names are WHATWG MIME Sniffing §7.1's HTML patterns — what a browser
        // takes, at the head of a file of no stated type, to mean HTML.
        Some(name)
            if HTML_ROOTS
                .iter()
                .any(|root| name.eq_ignore_ascii_case(root.as_bytes())) =>
        {
            Some(Standalone::Html)
        }
        Some(b"FictionBook") => Some(Standalone::Fb2),
        // Or it leaves out every tag a sniff could tell it by, and says what it
        // is in its doctype instead.
        _ if doctype.is_some_and(|name| name.eq_ignore_ascii_case(b"html")) => {
            Some(Standalone::Html)
        }
        _ => None,
    };
    Markup { kind, is_cut }
}

/// The window as the bytes [`prolog`] walks: UTF-8 as it is, and UTF-16 one
/// byte per code unit.
///
/// UTF-16 is recognised exactly as `tinker-pdf-xml` recognises it — either byte
/// order mark, or Appendix F's unmarked `3C 00` / `00 3C` shape — because
/// every reader behind this sniff is built on that crate and decodes it; a
/// sniff that walked only UTF-8 sent a UTF-16 SVG, XHTML file or FB2 to the
/// PDF parser and `NotAPdf`. A unit past ASCII becomes `0x80`, a byte no name
/// this sniff compares against contains, which is where a UTF-8 walk stops a
/// name too. A UTF-32 mark is left alone: that crate refuses UTF-32 by name, so
/// nothing behind this sniff could read one.
fn narrowed(head: &[u8]) -> Cow<'_, [u8]> {
    if head.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) || head.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
        return Cow::Borrowed(head);
    }
    let (units, big_endian) = if let Some(rest) = head.strip_prefix(&[0xFF, 0xFE]) {
        (rest, false)
    } else if let Some(rest) = head.strip_prefix(&[0xFE, 0xFF]) {
        (rest, true)
    } else {
        match head.get(..2) {
            Some([0x3C, 0x00]) => (head, false),
            Some([0x00, 0x3C]) => (head, true),
            _ => return Cow::Borrowed(head),
        }
    };
    Cow::Owned(
        units
            .chunks_exact(2)
            .map(|pair| {
                let unit = match pair {
                    [a, b] if big_endian => u16::from_be_bytes([*a, *b]),
                    [a, b] => u16::from_le_bytes([*a, *b]),
                    _ => 0x80,
                };
                u8::try_from(unit).ok().filter(u8::is_ascii).unwrap_or(0x80)
            })
            .collect(),
    )
}

/// What a walk of the prolog found.
#[derive(Default)]
struct Prolog<'a> {
    /// The document type declaration's name.
    doctype: Option<&'a [u8]>,
    /// The root element's qualified name.
    root: Option<&'a [u8]>,
    /// Whether the bytes ended before the walk did.
    is_cut: bool,
}

/// The document type declaration's name and the root element's qualified
/// name, as far as the bytes show them.
///
/// XML 1.0 §2.8's prolog: an optional declaration, then any number of
/// comments, processing instructions and white space, with at most one
/// document type declaration among them. Nothing is validated — a construct
/// that does not end inside the bytes ends the walk — and nothing is decoded
/// here: [`narrowed`] has already made UTF-16 the bytes this reads.
fn prolog(head: &[u8]) -> Prolog<'_> {
    let mut found = Prolog::default();
    let mut at = if head.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    loop {
        while head
            .get(at)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        {
            at += 1;
        }
        let rest = head.get(at..).unwrap_or_default();
        let past = if rest.starts_with(b"<?") {
            find(rest, b"?>").map(|end| end + 2)
        } else if rest.starts_with(b"<!--") {
            find(rest.get(4..).unwrap_or_default(), b"-->").map(|end| 4 + end + 3)
        } else if rest
            .get(..9)
            .is_some_and(|open| open.eq_ignore_ascii_case(b"<!DOCTYPE"))
        {
            let name_at = rest
                .iter()
                .skip(9)
                .position(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
                .map_or(rest.len(), |p| p + 9);
            found.doctype = Some(name(rest.get(name_at..).unwrap_or_default()));
            doctype_end(rest).map(|end| end + 1)
        } else {
            if let Some(tag) = rest.strip_prefix(b"<") {
                let root = name(tag);
                found.root = (!root.is_empty()).then_some(root);
                // Or the name may go on, and `<!` be a comment or a declaration.
                found.is_cut = root.len() == tag.len() || (tag.starts_with(b"!") && rest.len() < 9);
            } else {
                found.is_cut = rest.is_empty();
            }
            return found;
        };
        match past {
            Some(past) => at += past,
            None => {
                found.is_cut = true;
                return found;
            }
        }
    }
}

/// The leading run of name characters: XML §2.3's `NameChar`, restricted to
/// ASCII, which is every name this sniff compares against.
fn name(bytes: &[u8]) -> &[u8] {
    let end = bytes
        .iter()
        .position(|&b| !(b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-' | b'.')))
        .unwrap_or(bytes.len());
    bytes.get(..end).unwrap_or_default()
}

/// Where a document type declaration's closing `>` is, past any internal
/// subset in `[` `]` and any quoted literal, or `None` when it does not close
/// inside the bytes.
fn doctype_end(rest: &[u8]) -> Option<usize> {
    let mut quote: Option<u8> = None;
    let mut subset = false;
    for (at, &b) in rest.iter().enumerate() {
        match (quote, b) {
            (Some(q), _) if b == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'[') => subset = true,
            (None, b']') => subset = false,
            (None, b'>') if !subset => return Some(at),
            _ => {}
        }
    }
    None
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Opens one sniffed document as a synthesised PDF and its report.
///
/// `layout` reaches the two markup kinds only: a bare image's page is its own
/// pixels, which is the comic path's rule and is not the caller's number. So
/// does `host`, for a picture names nothing outside itself.
///
/// # Errors
/// [`ArchiveRefusal::TooLarge`] when the synthesised document is past
/// [`crate::cbz::MAX_SYNTHESISED_PDF`]. Nothing else refuses: a document this
/// build recognises and cannot read is a page saying so.
#[cfg_attr(
    not(feature = "html"),
    allow(
        unused_variables,
        reason = "a picture is laid out on nothing and by nobody"
    )
)]
pub(crate) fn synthesise(
    kind: Standalone,
    bytes: &[u8],
    layout: &BookLayout,
    typography: Typography,
    limits: &DocumentLimits,
    host: Option<HostResources>,
) -> Result<Made, ArchiveRefusal> {
    match kind {
        // The comic path's own body, with no archive around its one entry. Its
        // one refusal that is not a bound, `NoImages`, is for bytes
        // `image_format` does not recognise, and the sniff said it did.
        #[cfg(feature = "images")]
        Standalone::Image(_) => crate::cbz::pages_from_picture(bytes, &limits.comics()),
        #[cfg(feature = "svg")]
        Standalone::Svg => laid_out(
            vec![(String::new(), Loose::Svg(bytes))],
            Vec::new(),
            None,
            host,
            Page::plain(layout, typography, limits),
        ),
        #[cfg(feature = "fb2")]
        Standalone::Fb2 => fb2(bytes, layout, typography, limits, host),
        #[cfg(feature = "html")]
        Standalone::Html => laid_out(
            vec![(
                String::new(),
                Loose::Markup(epub::xhtml::read_markup_or_html(bytes, &limits.xml)),
            )],
            Vec::new(),
            None,
            host,
            Page::plain(layout, typography, limits),
        ),
        // What this build was made without is refused by whoever sniffed it.
        #[cfg(not(all(feature = "fb2", feature = "images", feature = "svg")))]
        _ => Err(ArchiveRefusal::NotAZip),
    }
}

/// A Markdown document as a synthesised PDF (tier 5's Markdown row): the
/// bytes read as UTF-8, translated by [`crate::markdown`] into an XHTML
/// document, and laid out as a loose XHTML file is.
///
/// # Errors
/// [`synthesise`]'s.
#[cfg(feature = "markdown")]
pub(crate) fn markdown(
    bytes: &[u8],
    layout: &BookLayout,
    typography: Typography,
    limits: &DocumentLimits,
    host: Option<HostResources>,
) -> Result<Made, ArchiveRefusal> {
    let (text, malformed) = lossy_utf8(bytes);
    let (xhtml, defects) = crate::markdown::to_xhtml_within(&text, limits);
    let not_utf_8 = (malformed > 0).then_some((TranslationDefect::NotUtf8, malformed));
    let before = translated(not_utf_8.into_iter().chain(defects));
    let dom = epub::read::markup(xhtml.as_bytes(), &limits.xml);
    laid_out(
        vec![(String::new(), Loose::Markup(dom))],
        before,
        None,
        host,
        Page::plain(layout, typography, limits),
    )
}

/// A plain text as a synthesised PDF: read and made into a tree by
/// [`crate::plain_text`], and laid out as a loose XHTML file is, by the sheet that
/// comes with it.
///
/// # Errors
/// [`synthesise`]'s, and [`ArchiveRefusal::TooLarge`] for a text past
/// [`crate::MAX_TEXT_CHARACTERS`] or of more pages than one layout has.
#[cfg(feature = "text")]
pub(crate) fn text(
    bytes: &[u8],
    layout: &BookLayout,
    typography: Typography,
    limits: &DocumentLimits,
) -> Result<Made, ArchiveRefusal> {
    let set = crate::plain_text::set(bytes, layout, limits)?;
    laid_out(
        vec![(String::new(), Loose::Markup(set.tree))],
        translated(set.defects),
        set.face.map(|face| Box::new(face) as Box<dyn Resources>),
        None,
        Page {
            sheet: &set.sheet,
            limits: set.limits,
            // Nothing in a text is wrong that it could be a page about: a layout ends
            // where there is too much of one.
            refuses: true,
            ..Page::plain(layout, typography, limits)
        },
    )
}

/// A mail as a synthesised PDF: read and made into trees by [`crate::mail`], laid out as
/// the chapters of a book are, and given its files.
///
/// # Errors
/// [`synthesise`]'s, and those of [`crate::mail::made`].
#[cfg(feature = "mail")]
pub(crate) fn mail(
    bytes: &[u8],
    layout: &BookLayout,
    typography: Typography,
    limits: &DocumentLimits,
) -> Result<Made, ArchiveRefusal> {
    let made = crate::mail::made(bytes, layout, limits)?;
    let chapters = made.chapters.into_iter();
    laid_out(
        chapters
            .map(|(name, tree)| (name, Loose::Markup(tree)))
            .collect(),
        translated(made.defects),
        Some(Box::new(made.parts)),
        None,
        Page {
            sheet: &made.sheet,
            title: made.title.as_deref(),
            author: made.author.as_deref(),
            limits: made.limits,
            files: made.files,
            ..Page::plain(layout, typography, limits)
        },
    )
}

/// The warnings of what a translation had to do, over all of a document.
#[cfg(any(feature = "fb2", feature = "markdown", feature = "text"))]
fn translated(
    defects: impl IntoIterator<Item = (TranslationDefect, usize)>,
) -> Vec<ArchiveWarning> {
    let of = |(defect, count)| ArchiveWarning::Translation {
        item: String::new(),
        defect,
        count,
    };
    defects.into_iter().map(of).collect()
}

/// A FictionBook 2 document as a synthesised PDF (tier 5's FB2 row):
/// translated by [`crate::fb2`] into an XHTML document whose pictures are its
/// own `<binary>` elements, and laid out with the format's reading-system sheet
/// ahead of the book's own.
#[cfg(feature = "fb2")]
fn fb2(
    bytes: &[u8],
    layout: &BookLayout,
    typography: Typography,
    limits: &DocumentLimits,
    host: Option<HostResources>,
) -> Result<Made, ArchiveRefusal> {
    let mut before = Vec::new();
    let translated = match crate::fb2::translate(bytes, &limits.xml) {
        Ok((translated, stopped)) => {
            if stopped {
                before.push(ArchiveWarning::Markup {
                    item: String::new(),
                    defect: epub::xhtml::MarkupDefect::Truncated,
                });
            }
            Some(translated)
        }
        // An encoding the XML reader does not decode, or a character it may
        // not read: no tree at all, which a loose XHTML file says the same way.
        Err(_) => {
            before.push(ArchiveWarning::Markup {
                item: String::new(),
                defect: epub::xhtml::MarkupDefect::Truncated,
            });
            None
        }
    };
    let Some(translated) = translated else {
        return laid_out(
            vec![(String::new(), Loose::Markup(epub::xhtml::Dom::default()))],
            before,
            None,
            host,
            Page::plain(layout, typography, limits),
        );
    };
    before.extend(self::translated(translated.defects.iter().copied()));
    let dom = epub::read::markup(translated.xhtml.as_bytes(), &limits.xml);
    laid_out(
        vec![(String::new(), Loose::Markup(dom))],
        before,
        Some(Box::new(translated.binaries)),
        host,
        Page {
            sheet: crate::fb2::STYLESHEET,
            author: translated.author.as_deref(),
            ..Page::plain(layout, typography, limits)
        },
    )
}

/// The bytes as UTF-8, each malformed sequence read as U+FFFD, and how many
/// there were.
#[cfg(any(feature = "markdown", feature = "text"))]
pub(crate) fn lossy_utf8(bytes: &[u8]) -> (String, usize) {
    let mut text = String::with_capacity(bytes.len());
    let mut malformed = 0;
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        if !chunk.invalid().is_empty() {
            text.push('\u{FFFD}');
            malformed += 1;
        }
    }
    (text, malformed)
}

/// What a loose document is laid out with besides its own markup.
#[cfg(feature = "html")]
struct Page<'a> {
    /// The page box and base font size.
    layout: &'a BookLayout,
    /// How finely the text is set.
    typography: Typography,
    /// A reading system's sheet for the format, ahead of the document's own.
    sheet: &'a str,
    /// `/Title`, where the format names one outside its markup.
    title: Option<&'a str>,
    /// `/Author`, likewise.
    author: Option<&'a str>,
    /// What it may cost.
    limits: epub::Limits,
    /// Whether a document that the layout refuses is refused, and is not a page that
    /// says so.
    refuses: bool,
    /// The files that it has.
    files: Vec<EmbeddedFile>,
}

#[cfg(feature = "html")]
impl<'a> Page<'a> {
    fn plain(layout: &'a BookLayout, typography: Typography, limits: &DocumentLimits) -> Page<'a> {
        Page {
            layout,
            typography,
            sheet: "",
            title: None,
            author: None,
            limits: limits.books(),
            refuses: false,
            files: Vec::new(),
        }
    }
}

/// What a document brings itself — the pictures an FB2 carries, the face a plain
/// text's boxes are drawn in — and behind it the host that answers for everything
/// else.
#[cfg(feature = "html")]
struct HeldOrHost {
    held: Option<Box<dyn Resources>>,
    host: Option<HostResources>,
}

#[cfg(feature = "html")]
impl Resources for HeldOrHost {
    fn fetch(
        &mut self,
        referring: &str,
        reference: &str,
        limits: &epub::Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        let held = self.held.as_deref_mut();
        match held.map(|held| held.fetch(referring, reference, limits)) {
            None | Some(Err(Unavailable::Missing)) => self.host.fetch(referring, reference, limits),
            Some(answer) => answer,
        }
    }

    fn rebase(&mut self, href: Option<&str>, limits: &epub::Limits) {
        self.host.rebase(href, limits);
    }
}

/// Loose content documents laid out as a book, each a chapter of it by its name,
/// written and reported; `before` is what was tolerated on the way to the trees, and
/// `held` and `host` are what [`HeldOrHost`] says.
#[cfg(feature = "html")]
fn laid_out(
    contents: Vec<(String, Loose<'_>)>,
    before: Vec<ArchiveWarning>,
    held: Option<Box<dyn Resources>>,
    host: Option<HostResources>,
    page: Page<'_>,
) -> Result<Made, ArchiveRefusal> {
    let Page {
        layout,
        typography,
        sheet,
        title,
        author,
        limits,
        refuses,
        files,
    } = page;
    let doms = || {
        contents.iter().filter_map(|(_, content)| match content {
            Loose::Markup(dom) => Some(dom),
            Loose::Svg(_) => None,
        })
    };
    let mut builder = epub::builder_for(doms());
    let own = || doms().next().and_then(epub::xhtml::Dom::title);
    if let Some(title) = title.map(str::to_owned).or_else(own) {
        builder.set_info(b"Title", &title);
    }
    if let Some(author) = author {
        builder.set_info(b"Author", author);
    }
    let mut resources = DataUrls(HeldOrHost { held, host });
    let laid = epub::lay_out_all(
        &mut resources,
        &mut builder,
        contents,
        &epub::Sheet {
            author: sheet,
            layout: *layout,
            typography,
            margin: epub::PAGE_MARGIN,
            paginated: true,
        },
        &limits,
    );
    if refuses && laid.defect.is_some() {
        return Err(ArchiveRefusal::TooLarge);
    }
    let pdf = builder.finish();
    if pdf.len() > limits.max_synthesised {
        return Err(ArchiveRefusal::TooLarge);
    }
    let pdf = with_files(pdf, files)?;
    let synthesised_bytes = pdf.len();
    let mut warnings = before;
    warnings.extend(laid.warnings);
    let mut report =
        ArchiveReport::book(warnings, laid.pages, synthesised_bytes, *layout, laid.cost);
    if let Some(host) = &resources.0.host {
        report.answered_by(host);
    }
    Ok((pdf, report))
}

/// `pdf`, a document that was just written, with these files attached to it (ISO 32000-2
/// 7.11.4). They are not of what [`epub::Limits::max_synthesised`] bounds: none of them
/// is made here, so all of them together are no longer than what was opened.
#[cfg(feature = "html")]
fn with_files(pdf: Vec<u8>, files: Vec<EmbeddedFile>) -> Result<Vec<u8>, ArchiveRefusal> {
    if files.is_empty() {
        return Ok(pdf);
    }
    let document = CosDocument::open(pdf).map_err(|_| ArchiveRefusal::Damaged)?;
    let version = document.declared_version();
    let mut editor = DocumentEditor::new(Arc::new(document));
    for file in &files {
        let attached = editor.attach_file(file);
        attached.map_err(|_| ArchiveRefusal::Damaged)?;
    }
    Ok(editor.save(&WriteOptions {
        version,
        ..WriteOptions::default()
    }))
}

// ---- data: URLs --------------------------------------------------------------

/// RFC 2397's `data:` URLs, answered from their own bytes; every other
/// reference handed to the provider behind.
///
/// The path a `data:` URL resolves to is the URL itself, because two of them
/// are one resource exactly when they are one string — which is what
/// [`crate::epub::typeface::load`] deduplicates faces on — and because nothing
/// a `data:` resource refers to can be resolved against it: a relative
/// reference has no base inside one, and the providers behind refuse one with
/// a `data:` URL for its base.
///
/// Of two addresses the host is asked for the one that has nothing in itself:
///
/// ```
/// use std::sync::Arc;
/// use tinker_pdf::epub::read::Resources;
/// use tinker_pdf::epub::Limits;
/// use tinker_pdf::standalone::DataUrls;
/// use tinker_pdf::{HostResources, ResourceName};
///
/// let shelf =
///     |name: &ResourceName| (name.as_str() == "a.css").then(|| b"p { margin: 0 }".to_vec());
/// let mut resources = DataUrls(HostResources::new(Arc::new(shelf)));
/// for address in ["data:text/css,p{margin:0}", "a.css"] {
///     assert!(resources.fetch("", address, &Limits::DEFAULT).is_ok());
/// }
/// assert_eq!(resources.0.tally().answered, 1);
/// ```
#[cfg(feature = "html")]
pub struct DataUrls<R>(pub R);

#[cfg(feature = "html")]
impl<R: Resources> Resources for DataUrls<R> {
    fn fetch(
        &mut self,
        referring: &str,
        reference: &str,
        limits: &epub::Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        carried(reference).unwrap_or_else(|| self.0.fetch(referring, reference, limits))
    }

    fn rebase(&mut self, href: Option<&str>, limits: &epub::Limits) {
        self.0.rebase(href, limits);
    }
}

/// The path and the bytes of a reference that carries its own, which is a
/// `data:` URL, as [`Resources::fetch`] answers them; `None` for any other.
#[cfg(feature = "html")]
pub(crate) fn carried(reference: &str) -> Option<Result<(String, Vec<u8>), Unavailable>> {
    let url = reference.trim();
    let scheme = url.get(..5)?;
    scheme.eq_ignore_ascii_case("data:").then(|| {
        let bytes = data_url(url).ok_or(Unavailable::Unreadable)?;
        Ok((url.to_owned(), bytes))
    })
}

/// The bytes a `data:` URL carries, or `None` when it is not one RFC 2397's
/// grammar admits.
///
/// `data:[<mediatype>][;base64],<data>`: everything before the first comma is
/// the media type and its parameters, and a final `;base64` parameter says the
/// data is RFC 4648 base64. The data is percent-decoded first in both cases,
/// because RFC 2397 §2 writes it as URL characters and a `+` or `/` escaped as
/// `%2B` or `%2F` is still that character.
#[must_use]
pub fn data_url(url: &str) -> Option<Vec<u8>> {
    let rest = url.get(5..)?;
    let (header, data) = rest.split_once(',')?;
    let base64 = header
        .rsplit(';')
        .next()
        .is_some_and(|last| last.trim().eq_ignore_ascii_case("base64"));
    let data = percent_decode(data.as_bytes())?;
    if base64 {
        base64_decode(&data)
    } else {
        Some(data)
    }
}

/// RFC 3986 §2.1's percent-encoding, undone; `None` for a `%` that is not
/// followed by two hexadecimal digits.
fn percent_decode(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&b) = bytes.get(at) {
        if b == b'%' {
            let high = hex(*bytes.get(at + 1)?)?;
            let low = hex(*bytes.get(at + 2)?)?;
            out.push((high << 4) | low);
            at += 3;
        } else {
            out.push(b);
            at += 1;
        }
    }
    Some(out)
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// RFC 4648 §4's base64, decoded.
///
/// White space is skipped wherever it falls, because the two places this build
/// meets base64 — a `data:` URL wrapped by a producer and an FB2 `<binary>`
/// element, which every producer breaks into lines — both put it there, and
/// RFC 4648 §3.3 lets a specification that refers to it say so. Padding is
/// optional and, where present, ends the data; any other character outside the
/// alphabet, or a final group of one character, is `None`.
#[must_use]
pub fn base64_decode(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let mut group: u32 = 0;
    let mut held = 0u8;
    let mut padded = false;
    for &b in text {
        let value = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b' ' | b'\t' | b'\r' | b'\n' | b'\x0C' => continue,
            b'=' => {
                padded = true;
                continue;
            }
            _ => return None,
        };
        // Data after padding is not base64 any more.
        if padded {
            return None;
        }
        group = (group << 6) | u32::from(value);
        held += 1;
        if held == 4 {
            out.extend_from_slice(&[(group >> 16) as u8, (group >> 8) as u8, group as u8]);
            group = 0;
            held = 0;
        }
    }
    match held {
        0 => {}
        // One character carries six bits, which is not a byte.
        1 => return None,
        2 => out.push((group >> 4) as u8),
        _ => out.extend_from_slice(&[(group >> 10) as u8, (group >> 2) as u8]),
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4648 §10's test vectors, every one, and the same with the padding
    /// left off.
    #[test]
    fn base64_is_rfc_4648_s_own_vectors() {
        for (encoded, decoded) in [
            ("", ""),
            ("Zg==", "f"),
            ("Zm8=", "fo"),
            ("Zm9v", "foo"),
            ("Zm9vYg==", "foob"),
            ("Zm9vYmE=", "fooba"),
            ("Zm9vYmFy", "foobar"),
        ] {
            assert_eq!(
                base64_decode(encoded.as_bytes()).as_deref(),
                Some(decoded.as_bytes()),
                "{encoded}"
            );
            let bare = encoded.trim_end_matches('=');
            assert_eq!(
                base64_decode(bare.as_bytes()).as_deref(),
                Some(decoded.as_bytes()),
                "{bare} without its padding"
            );
        }
        assert_eq!(
            base64_decode(b"Zm9v\r\n YmFy").as_deref(),
            Some(b"foobar".as_slice()),
            "white space is skipped"
        );
        assert_eq!(base64_decode(b"Zm9v!"), None, "outside the alphabet");
        assert_eq!(base64_decode(b"Zm9vY"), None, "one character is no byte");
        assert_eq!(base64_decode(b"Zg==Zg=="), None, "data after the padding");
    }

    /// RFC 2397 §4's own examples, with base64 and without.
    ///
    /// The second is printed in the RFC as `%be%fg%be`, and `%fg` is not an
    /// escape under RFC 3986 §2.1 — so the example as printed is refused, and
    /// the same URL with a well-formed middle escape is decoded.
    #[test]
    fn a_data_url_is_rfc_2397_s_grammar() {
        assert_eq!(
            data_url("data:,A%20brief%20note").as_deref(),
            Some(b"A brief note".as_slice())
        );
        assert_eq!(
            data_url("data:text/plain;charset=iso-8859-7,%be%fg%be"),
            None,
            "%fg is not an escape"
        );
        assert_eq!(
            data_url("data:text/plain;charset=iso-8859-7,%be%d3%be").as_deref(),
            Some([0xBE, 0xD3, 0xBE].as_slice())
        );
        assert_eq!(
            data_url("data:image/gif;base64,R0lGODdh").as_deref(),
            Some(b"GIF87a".as_slice())
        );
        assert_eq!(data_url("data:no comma"), None);
    }

    fn kind(text: &str) -> Option<Standalone> {
        sniff(text.as_bytes())
    }

    #[test]
    fn a_markup_document_is_told_by_its_root_past_the_prolog() {
        assert_eq!(kind("<svg/>"), Some(Standalone::Svg));
        assert_eq!(
            kind(concat!(
                "\u{FEFF}<?xml version=\"1.0\"?>\n",
                "<!-- Created with a drawing program -->\n",
                "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" ",
                "\"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\" [\n",
                "  <!ENTITY ns_svg \"http://www.w3.org/2000/svg\">\n",
                "  <!ENTITY gt \">\">\n",
                "]>\n<?xml-stylesheet href=\"a.css\"?>",
                "<svg:svg xmlns:svg=\"http://www.w3.org/2000/svg\"/>"
            )),
            Some(Standalone::Svg),
            "a declaration, a comment, a doctype with an internal subset holding \
             a `>`, a processing instruction and a prefixed root"
        );
        assert_eq!(
            kind("<html xmlns=\"http://www.w3.org/1999/xhtml\"/>"),
            Some(Standalone::Html)
        );
        assert_eq!(
            kind("<!DOCTYPE html>\n<HTML><body>"),
            Some(Standalone::Html)
        );
        assert_eq!(
            kind("<!doctype html><title>no html element</title>"),
            Some(Standalone::Html),
            "HTML may leave its root out, and the doctype says what it is"
        );
        assert_eq!(
            kind("<?xml version=\"1.0\"?>\n<FictionBook xmlns=\"x\"><body/></FictionBook>"),
            Some(Standalone::Fb2)
        );
        assert_eq!(
            kind("<fictionbook/>"),
            None,
            "an FB2 root is case-sensitive"
        );
        assert_eq!(
            kind("<!-- generated -->\n<TABLE><td>cell"),
            Some(Standalone::Html),
            "tag soup that begins with one of MIME Sniffing's HTML elements"
        );
        assert_eq!(kind("<p>a paragraph"), Some(Standalone::Html));
        assert_eq!(kind("<pre>"), None, "not one of the fifteen");
        assert_eq!(kind("<SVG/>"), None, "XML names are case-sensitive");
        assert_eq!(kind("<FixedPage/>"), None, "XML that is none of these");
        assert_eq!(kind("<!-- never closes <svg/>"), None);
        assert_eq!(kind("text <svg/>"), None, "the root is not searched for");
        assert_eq!(kind("this is not a pdf at all"), None);
    }

    #[test]
    fn a_pdf_header_where_the_parser_looks_for_one_wins() {
        assert_eq!(kind("<svg/>%PDF-1.7"), None);
        // The last place a header still ends inside the parser's window.
        let mut edge = String::from("<svg>");
        edge.push_str(&" ".repeat(PDF_HEADER_WINDOW - 5 - "<svg>".len()));
        edge.push_str("%PDF-1.7");
        assert_eq!(kind(&edge), None, "a header the parser would find");
        let mut far = String::from("<svg>");
        far.push_str(&" ".repeat(PDF_HEADER_WINDOW - 4 - "<svg>".len()));
        far.push_str("%PDF-1.7");
        assert_eq!(
            kind(&far),
            Some(Standalone::Svg),
            "a header that does not end inside the parser's window is not one"
        );
        assert_eq!(sniff(b"\xFF\xD8\xFF%PDF-1.4"), None, "a JPEG polyglot");
    }

    /// The first thirty bytes of a bitmap of one pixel.
    const BITMAP: &[u8] =
        b"BM\x3A\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0";

    #[test]
    fn an_image_is_told_by_its_magic_and_a_bmp_by_its_header_too() {
        assert_eq!(
            sniff(b"\x89PNG\r\n\x1A\n...."),
            Some(Standalone::Image(ImageFormat::Png))
        );
        assert_eq!(sniff(b"GIF89a"), Some(Standalone::Image(ImageFormat::Gif)));
        assert_eq!(sniff(b"BMW reports a record year, and so on"), None);
        assert_eq!(sniff(BITMAP), Some(Standalone::Image(ImageFormat::Bmp)));
        assert_eq!(sniff_first(BITMAP), None, "the parser is asked before it");
        let polyglot = [BITMAP, b"%PDF-1.7"].concat();
        assert_eq!(sniff(&polyglot), None, "a PDF header wins");
    }

    /// A root behind `prolog` and `spaces` bytes of white space.
    fn behind(prolog: &str, spaces: usize, root: &str) -> Vec<u8> {
        [prolog.as_bytes(), &vec![b' '; spaces], root.as_bytes()].concat()
    }

    /// **A prolog that runs past the window says so, and one that ends in it says
    /// what follows**, which is what decides whether a file is asked again once
    /// the parser has refused it.
    #[test]
    fn a_prolog_past_the_window_is_told_last() {
        for prolog in [
            "",
            "<?xml version=\"1.0\"?><!-- a licence -->",
            "<!DOCTYPE svg [<!ENTITY ns \"http://www.w3.org/2000/svg\">]>",
        ] {
            let bytes = behind(prolog, SNIFF_WINDOW, "<svg/>");
            assert_eq!(sniff_first(&bytes), None, "{prolog}");
            let told = sniff_last(&bytes, MAX_PROLOG_BYTES);
            assert_eq!(told, Some(Standalone::Svg), "{prolog}");
            assert!(may_be_told_last(first(&bytes, SNIFF_WINDOW), true));
        }
        // Each construct cut at each of its bytes by the window's end.
        for (construct, root) in [
            ("<?xml version=\"1.0\"?>", "<svg/>"),
            ("<!-- <html> > -- -->", "<svg/>"),
            (
                "<!DOCTYPE svg SYSTEM \"a>b\" [<!ENTITY c \"]>\">]>",
                "<svg/>",
            ),
            ("<!-- the root is cut -->", "<svg:svg xmlns:svg=\"s\"/>"),
        ] {
            let whole = [construct, root].concat();
            for cut in 1..whole.len() {
                let bytes = behind("", SNIFF_WINDOW - cut, &whole);
                let head = first(&bytes, SNIFF_WINDOW);
                let told = sniff_first(&bytes);
                let last = told.or_else(|| sniff_last(&bytes, MAX_PROLOG_BYTES));
                assert_eq!(last, Some(Standalone::Svg));
                assert!(
                    told.is_some() || may_be_told_last(head, true),
                    "{whole} cut at {cut} is not asked about again"
                );
            }
        }
        // What has said all it will is not asked about again.
        for done in [
            "text",
            "<pre>",
            "<FixedPage>",
            "<!-- a --> text",
            "<!DOCTYPE a> b",
        ] {
            let bytes = behind(done, SNIFF_WINDOW, "<svg/>");
            assert!(
                !may_be_told_last(first(&bytes, SNIFF_WINDOW), true),
                "{done}"
            );
            assert_eq!(sniff(&bytes), None, "{done}");
        }
        assert!(
            !may_be_told_last(b"<!-- never closes", false),
            "all of a file"
        );
        assert!(may_be_told_last(BITMAP, false), "a bitmap, however short");
    }

    /// `<b` is one of HTML's roots, and the beginning of `<books>`.
    #[test]
    fn a_name_the_window_cuts_is_no_name_yet() {
        let cut = |root: &str, at: usize| behind("", SNIFF_WINDOW - 1 - at, root);
        assert_eq!(sniff(&cut("<books/>", 1)), None);
        assert_eq!(sniff(&cut("<body>", 1)), Some(Standalone::Html));
        assert_eq!(sniff_first(&cut("<body>", 5)), Some(Standalone::Html));
        assert_eq!(sniff_first(b"<b"), Some(Standalone::Html), "where it ends");
    }

    #[test]
    fn utf_16_is_walked_and_utf_32_is_not() {
        let wide = |mark: &[u8], width: usize| -> Vec<u8> {
            let mut out = mark.to_vec();
            for b in "<!-- é --><svg/>".bytes() {
                out.push(b);
                out.extend(std::iter::repeat_n(0, width - 1));
            }
            out
        };
        assert_eq!(sniff(&wide(&[0xFF, 0xFE], 2)), Some(Standalone::Svg));
        assert_eq!(sniff(&wide(&[], 2)), Some(Standalone::Svg), "unmarked");
        // Not decoded by `tinker-pdf-xml`, so not a document anything here reads.
        assert_eq!(sniff(&wide(&[0xFF, 0xFE, 0, 0], 4)), None);
    }
}
