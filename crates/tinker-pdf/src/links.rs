//! Links written in a page's text: URLs and e-mail addresses, found in what
//! [`Page::text`] extracts and reported with their targets and quads, and
//! written as link annotations.
//!
//! Feature documentation: `docs/features/content-and-text.md`, "Link
//! detection".
//!
//! # What is a link
//!
//! - **A URL with a scheme**: a scheme — a letter, then letters, digits, `+`
//!   and `-`, two characters at least, not preceded by a letter or a digit —
//!   then `://` and a host that begins with a letter or a digit. Its target is
//!   its text.
//! - **A URL from `www.`**: `www.` in any case, not preceded by a letter, a
//!   digit, `.`, `-`, `_`, `/` or `@`, then a domain of two labels at least —
//!   labels of letters, digits, `-` and `_` joined by single dots — and the
//!   path, query and fragment that follow. Its target is `http://` and its
//!   text.
//! - **An e-mail address**: a local part of letters, digits, `.`, `_`, `%`,
//!   `+` and `-`, neither beginning nor ending with a dot, then `@` and a
//!   domain of two labels at least, each of letters, digits and `-` and
//!   neither beginning nor ending with `-`, the last holding a letter and two
//!   characters at least. Its target is `mailto:` and the address; a
//!   `mailto:` written before it is part of the link.
//!
//! Letters and digits are Unicode's, so an internationalised domain or path
//! is found as it is written; a target is the text as written, characters
//! outside ASCII and all.
//!
//! A URL runs over every character but white space, the characters RFC 3986
//! keeps out of a URI (`<`, `>`, `"`, `` ` ``, `{`, `}`, `|`, `\` and `^`),
//! quotation marks and the ideographic punctuation that closes a phrase. Then
//! what ends a sentence is left out, from its end: `.`, `,`, `:`, `;`, `!`,
//! `?`, `'` and `*`, and a closing bracket — `)`, `]` or `}` — the link holds
//! more of than of its opener, so `(see https://example.com/a)` gives
//! `https://example.com/a` and `…/Bracket_(disambiguation)` keeps its own.
//!
//! # Across a soft line break
//!
//! A block's lines are one paragraph, so a link may run on from the end of a
//! line onto the next line of its block, the break itself no part of it. A
//! URL that reaches the end of its line runs on when the line ends in a
//! character a URL goes on past and prose does not end a word with — `-`,
//! `_`, `~`, `&`, `=`, `%`, `+` or `#` — or in `/`, `?` or `:` where the next
//! line's first word is the rest of a path or a query: it holds `/`, `?`,
//! `=`, `&`, `#` or `%`. An address runs on when its line ends at its `@` or
//! at a `-` in its domain, where the next line's first word makes it whole.
//! Nothing else runs on: a dot ends sentences as often as it splits a host,
//! so a URL or an address ending a line before the next sentence stays the
//! link it is, and one broken at a dot is found as far as the break.
//!
//! # Quads
//!
//! A link has a quad for each line it lies on, covering its glyphs there as a
//! search hit's quad covers its glyphs (`TextLine::span_quad`), in user space.
//! A glyph whose text a link holds part of is in its quad whole.
//!
//! # Link annotations
//!
//! [`create_links`] writes a page's detected links as link annotations
//! through a [`DocumentEditor`] (12.5.6.5), each live over its quads: its
//! `/QuadPoints` a quadrilateral a line, the corners counter-clockwise from
//! the lower left as Table 173 orders them, its `/Rect` the smallest rectangle
//! holding them, no border, and a `/URI` action opening its target — `mailto:`
//! and the address for an e-mail address (12.6.4.7), and the URI RFC 3987 maps
//! it to for a target with characters outside ASCII. A link is not written
//! where a link annotation already on the page covers its text: where the
//! centre of any of its quads lies in a region a link makes live, its
//! `/QuadPoints` or, where it has none a reader uses, its `/Rect`. The links
//! it writes count too, so a second run writes nothing. A target with a
//! character no IRI has, U+FFFD for one, stands for no URI, and is reported and
//! not written.

use std::ops::Range;

use tinker_pdf_content::{Quad, TextLine, TextPage};
use tinker_pdf_cos::dest::uri_of;
use tinker_pdf_cos::{DocumentEditor, ObjRef};

use crate::Page;

/// What a detected link is written as.
///
/// ```
/// # use tinker_pdf::{DetectedLinkKind, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(400.0, 100.0, |page| {
/// #     let text = "https://example.com/a and www.example.com/b";
/// #     page.text(b"F1", 12.0, 20.0, 50.0, text);
/// # });
/// # let document = Document::open(builder.finish())?;
/// // Which of a page's addresses do not say themselves how they are reached.
/// let links = document.page(0).ok_or("no page")?.detected_links();
/// let bare: Vec<&str> = links
///     .iter()
///     .filter(|link| link.kind == DetectedLinkKind::Www)
///     .map(|link| link.text.as_str())
///     .collect();
/// assert_eq!(bare, ["www.example.com/b"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DetectedLinkKind {
    /// A URL written with its scheme, `https://…`: its target is its text.
    Url,
    /// A URL written from `www.`: its target is `http://` and its text.
    Www,
    /// An e-mail address, or one written after `mailto:`: its target is
    /// `mailto:` and the address.
    Email,
}

/// A link a page's text writes, as [`Page::detected_links`] finds it.
///
/// ```
/// # use tinker_pdf::{DetectedLink, DetectedLinkKind, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(400.0, 100.0, |page| {
/// #     let text = "See www.example.com/terms, or write to help@example.com.";
/// #     page.text(b"F1", 12.0, 20.0, 50.0, text);
/// # });
/// # let document = Document::open(builder.finish())?;
/// // Of a page that says: See www.example.com/terms, or write to help@example.com.
/// let links: Vec<DetectedLink> = document.page(0).ok_or("no page")?.detected_links();
/// assert_eq!(links[0].target, "http://www.example.com/terms");
/// assert_eq!(links[1].target, "mailto:help@example.com");
/// let of_mail = links.iter().filter(|link| link.kind == DetectedLinkKind::Email);
/// assert_eq!(of_mail.count(), 1);
/// assert_eq!(links[0].quads.len(), 1, "it is on one line");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct DetectedLink {
    /// What it is written as.
    pub kind: DetectedLinkKind,
    /// Its text as the page writes it, a line break it runs across left out.
    pub text: String,
    /// The URI it points at, or the IRI: its characters as the text has them.
    pub target: String,
    /// A quad for each line it lies on, in order, in user space.
    pub quads: Vec<Quad>,
}

impl Page {
    /// The URLs and e-mail addresses the page's text writes, in reading
    /// order, each with its target and its quads (see the module
    /// documentation of `links`).
    ///
    /// Read from [`Page::text`], so each line is in logical order and a span's
    /// stated text stands where its glyphs do.
    ///
    /// Every address that a document says in its text, each of them once:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F1", b"Helvetica");
    /// # for text in ["https://example.com/a", "help@example.com and https://example.com/a"] {
    /// #     builder.add_page(400.0, 100.0, |page| page.text(b"F1", 12.0, 20.0, 50.0, text));
    /// # }
    /// # let document = Document::open(builder.finish())?;
    /// let mut targets = std::collections::BTreeSet::new();
    /// for page in document.pages() {
    ///     targets.extend(page.detected_links().into_iter().map(|link| link.target));
    /// }
    /// let targets: Vec<String> = targets.into_iter().collect();
    /// assert_eq!(targets, ["https://example.com/a", "mailto:help@example.com"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn detected_links(&self) -> Vec<DetectedLink> {
        detect(&self.text())
    }
}

/// What [`create_links`] did with one detected link.
///
/// ```
/// # use tinker_pdf::{create_links, Document, DocumentBuilder, LinkOutcome};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(400.0, 100.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 50.0, "https://example.com/a https://example.com/b");
/// # });
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// # let mut found = document.page(0).ok_or("no page")?.detected_links();
/// # create_links(&mut editor, 0, &found[..1]).ok_or("no page")?;
/// // Of two addresses one is a link already, and something else is wrong with none.
/// let made = create_links(&mut editor, 0, &found).ok_or("no page")?;
/// let count = |is: fn(&LinkOutcome) -> bool| made.iter().filter(|outcome| is(outcome)).count();
/// assert_eq!(count(|outcome| matches!(outcome, LinkOutcome::Created(_))), 1);
/// assert_eq!(count(|outcome| *outcome == LinkOutcome::Covered), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LinkOutcome {
    /// Written: a new link annotation, by its reference.
    Created(ObjRef),
    /// Not written: a link annotation on the page already covers its text —
    /// the centre of one of its quads lies in a region a link makes live.
    Covered,
    /// Not written: its target has a character no IRI has (RFC 3987 2.2) — a
    /// control character, a noncharacter, U+FFFD — and so no form in the 7-bit
    /// ASCII 12.6.4.7 makes a `/URI`.
    NotAscii,
    /// Not written: none of its quads is a box of finite numbers, so nothing
    /// says where it is.
    NoArea,
}

/// Writes `links` — the links [`Page::detected_links`] found on page `page`
/// of the document `editor` edits — as link annotations through `editor`,
/// and says what it did with each, in their order (see the module
/// documentation of `links`): written as a link annotation live over its
/// quads with a `/URI` action, or not written, where a link on the page
/// already covers it, its target stands for no URI, or it has no box.
///
/// `None`, and nothing written, where `editor` has no page `page`.
///
/// The addresses that a document says in its text become ones that can be followed:
///
/// ```
/// # use tinker_pdf::{create_links, Document, DocumentBuilder, LinkOutcome};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(400.0, 100.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 50.0, "See https://example.com/terms.");
/// # });
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// let found = document.page(0).ok_or("no page")?.detected_links();
/// let made = create_links(&mut editor, 0, &found).ok_or("no page")?;
/// assert!(matches!(made[..], [LinkOutcome::Created(_)]));
///
/// // A second time there is nothing to do.
/// let again = create_links(&mut editor, 0, &found).ok_or("no page")?;
/// assert_eq!(again, [LinkOutcome::Covered]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn create_links(
    editor: &mut DocumentEditor,
    page: u32,
    links: &[DetectedLink],
) -> Option<Vec<LinkOutcome>> {
    let _entry = editor.enter("links::create_links");
    let mut regions = editor.link_regions(page)?;
    let mut outcomes = Vec::with_capacity(links.len());
    for link in links {
        let quads: Vec<&Quad> = link.quads.iter().filter(|quad| quad.is_finite()).collect();
        let outcome = if quads.is_empty() {
            LinkOutcome::NoArea
        } else if quads
            .iter()
            .any(|quad| regions.iter().any(|region| holds(region, centre(quad))))
        {
            LinkOutcome::Covered
        } else if uri_of(&link.target).is_none() {
            LinkOutcome::NotAscii
        } else {
            // 12.5.6.5 Table 173: counter-clockwise from the lower left, so
            // the bottom edge is the first two corners.
            let points: Vec<[f64; 8]> = quads
                .iter()
                .map(|q| {
                    [
                        q.ll.0, q.ll.1, q.lr.0, q.lr.1, q.ur.0, q.ur.1, q.ul.0, q.ul.1,
                    ]
                })
                .collect();
            match editor.add_uri_link(page, &points, &link.target) {
                Some(reference) => {
                    regions.extend(quads.iter().map(|q| [q.ll, q.lr, q.ur, q.ul]));
                    LinkOutcome::Created(reference)
                }
                // The page is there, every corner finite and the target
                // writable, so the editor refuses nothing here; were it to,
                // nothing was written.
                None => LinkOutcome::NoArea,
            }
        };
        outcomes.push(outcome);
    }
    Some(outcomes)
}

/// The centre of `quad`: its corners' mean.
fn centre(quad: &Quad) -> (f64, f64) {
    let corners = [quad.ul, quad.ur, quad.ll, quad.lr];
    let x = corners.iter().map(|&(x, _)| x).sum::<f64>() / 4.0;
    let y = corners.iter().map(|&(_, y)| y).sum::<f64>() / 4.0;
    (x, y)
}

/// Whether the quadrilateral `region` holds `point`, its corners in any
/// order: a point of a convex quadrilateral lies in the triangle of some
/// three of its corners (Carathéodory), so the four triangles cover it
/// whichever order a producer wrote its corners in.
pub(crate) fn holds(region: &[(f64, f64); 4], point: (f64, f64)) -> bool {
    let [a, b, c, d] = *region;
    [(a, b, c), (a, b, d), (a, c, d), (b, c, d)]
        .into_iter()
        .any(|(p, q, r)| in_triangle(p, q, r, point))
}

/// Whether the closed triangle `p`, `q`, `r` holds `point`: on the same side
/// of, or on, each of its edges.
fn in_triangle(p: (f64, f64), q: (f64, f64), r: (f64, f64), point: (f64, f64)) -> bool {
    let side = |from: (f64, f64), to: (f64, f64)| {
        (to.0 - from.0) * (point.1 - from.1) - (to.1 - from.1) * (point.0 - from.0)
    };
    let (one, two, three) = (side(p, q), side(q, r), side(r, p));
    let area = (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    area != 0.0
        && ((one >= 0.0 && two >= 0.0 && three >= 0.0)
            || (one <= 0.0 && two <= 0.0 && three <= 0.0))
}

/// Every link `page` writes, block by block.
fn detect(page: &TextPage) -> Vec<DetectedLink> {
    let mut out = Vec::new();
    for block in page.blocks() {
        let lines: Vec<&str> = block.lines.iter().map(|line| line.text.as_str()).collect();
        for found in find(&lines) {
            let quads = found
                .segments
                .iter()
                .filter_map(|(at, range)| quad(block.lines.get(*at)?, range))
                .collect();
            let target = match found.kind {
                DetectedLinkKind::Url => found.text.clone(),
                DetectedLinkKind::Www => format!("http://{}", found.text),
                DetectedLinkKind::Email => {
                    let address = strip_mailto(&found.text).unwrap_or(&found.text);
                    format!("mailto:{address}")
                }
            };
            out.push(DetectedLink {
                kind: found.kind,
                text: found.text,
                target,
                quads,
            });
        }
    }
    out
}

/// The quad of the glyphs of `line` whose text bytes `range` touches.
fn quad(line: &TextLine, range: &Range<usize>) -> Option<Quad> {
    let (mut first, mut last) = (None, None);
    let mut at = 0usize;
    for (i, c) in line.chars.iter().enumerate() {
        let end = at + c.text.len();
        if end > range.start && at < range.end {
            first.get_or_insert(i);
            last = Some(i);
        }
        at = end;
    }
    line.span_quad(first?, last?)
}

/// A link found in a block's lines, before its target is made.
struct Found {
    kind: DetectedLinkKind,
    text: String,
    /// The bytes of each line it lies on, in order.
    segments: Vec<(usize, Range<usize>)>,
}

impl Found {
    /// Where the text after it starts: its last line, and the byte there.
    fn end(&self) -> (usize, usize) {
        self.segments
            .last()
            .map_or((0, 0), |(line, range)| (*line, range.end))
    }
}

/// Every link in a block's `lines`, in order, none overlapping another.
fn find(lines: &[&str]) -> Vec<Found> {
    let mut out = Vec::new();
    // Where the search goes on from: a line, and a byte in it.
    let (mut line, mut from) = (0usize, 0usize);
    while let Some(text) = lines.get(line) {
        let mut starts = candidates(text);
        starts.retain(|(at, _)| *at >= from);
        starts.sort_by_key(|(at, kind)| (*at, *kind as u8));
        let mut next = None;
        for (at, kind) in starts {
            let found = match kind {
                DetectedLinkKind::Url | DetectedLinkKind::Www => url(lines, line, at, kind),
                DetectedLinkKind::Email => email(lines, line, at),
            };
            if let Some(found) = found {
                next = Some(found);
                break;
            }
        }
        match next {
            Some(found) => {
                (line, from) = found.end();
                out.push(found);
            }
            None => {
                line += 1;
                from = 0;
            }
        }
    }
    out
}

/// Where a link may start in `text`: each scheme before a `://`, each
/// `www.`, and each e-mail address's first byte, with what it would be.
fn candidates(text: &str) -> Vec<(usize, DetectedLinkKind)> {
    let mut out = Vec::new();
    let mut search = 0;
    while let Some(found) = text.get(search..).and_then(|rest| rest.find("://")) {
        let colon = search + found;
        let before = text.get(..colon).unwrap_or("");
        let run = before
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '+' || *c == '-')
            .last()
            .map_or(colon, |(at, _)| at);
        // A scheme begins with a letter, so the run's leading digits and
        // signs are what stands before it.
        let scheme = before
            .get(run..)
            .and_then(|scheme| scheme.find(|c: char| c.is_ascii_alphabetic()))
            .map_or(colon, |letter| run + letter);
        out.push((scheme, DetectedLinkKind::Url));
        search = colon + 3;
    }
    for (at, _) in text.char_indices() {
        let www = text
            .get(at..at + 4)
            .is_some_and(|four| four.eq_ignore_ascii_case("www."));
        if www {
            out.push((at, DetectedLinkKind::Www));
        }
    }
    for (at, c) in text.char_indices() {
        if c == '@' {
            if let Some(start) = local_start(text, at) {
                out.push((start, DetectedLinkKind::Email));
            }
        }
    }
    out
}

/// A character a URL runs over.
fn in_url(c: char) -> bool {
    !(c.is_whitespace()
        || matches!(
            c,
            '<' | '>'
                | '"'
                | '`'
                | '{'
                | '}'
                | '|'
                | '\\'
                | '^'
                | '\u{2018}'..='\u{201F}'
                | '\u{AB}'
                | '\u{BB}'
                | '\u{2039}'
                | '\u{203A}'
                | '\u{3001}'
                | '\u{3002}'
                | '\u{3008}'..='\u{3011}'
                | '\u{FF08}'
                | '\u{FF09}'
        ))
}

/// What ends a sentence after a link, and so is not part of it at its end.
fn trailing(c: char) -> bool {
    matches!(c, '.' | ',' | ':' | ';' | '!' | '?' | '\'' | '*')
}

/// `text` with what ends a sentence after it taken off its end, and every
/// closing bracket it holds more of than of the bracket's opener: how many
/// bytes are left.
fn trimmed(text: &str) -> usize {
    let mut end = text.len();
    loop {
        let Some(last) = text.get(..end).and_then(|kept| kept.chars().last()) else {
            return end;
        };
        let unopened = |open: char, close: char| {
            let kept = text.get(..end).unwrap_or("");
            last == close && kept.matches(close).count() > kept.matches(open).count()
        };
        if trailing(last) || unopened('(', ')') || unopened('[', ']') || unopened('{', '}') {
            end -= last.len_utf8();
        } else {
            return end;
        }
    }
}

/// `text` without a leading `mailto:` in any case, if it has one.
fn strip_mailto(text: &str) -> Option<&str> {
    let head = text.get(..7)?;
    head.eq_ignore_ascii_case("mailto:")
        .then(|| text.get(7..))?
}

/// Whether `text` is a URL with a scheme, whole: its scheme two characters
/// at least, then `://` and a host beginning with a letter or a digit.
fn whole_url(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once("://") else {
        return false;
    };
    let mut chars = scheme.chars();
    scheme.chars().count() >= 2
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-')
        && rest.chars().next().is_some_and(char::is_alphanumeric)
}

/// Whether `text` is a URL from `www.`, whole: `www.` and a domain of two
/// labels at least before its path, query, fragment or port.
fn whole_www(text: &str) -> bool {
    let Some(host) = text.get(4..) else {
        return false;
    };
    let domain = host.split(['/', '?', '#', ':']).next().unwrap_or("");
    let labels: Vec<&str> = domain.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
        })
}

/// A URL — with a scheme or from `www.` — starting at byte `at` of line
/// `line`, running on across soft line breaks, trimmed and whole; `None`
/// where there is no whole one.
fn url(lines: &[&str], line: usize, at: usize, kind: DetectedLinkKind) -> Option<Found> {
    let text = lines.get(line)?;
    let before = text.get(..at)?.chars().next_back();
    let starts_here = match kind {
        DetectedLinkKind::Www => {
            !before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '/' | '@'))
        }
        _ => !before.is_some_and(char::is_alphanumeric),
    };
    if !starts_here {
        return None;
    }
    let whole = |candidate: &str| match kind {
        DetectedLinkKind::Www => whole_www(candidate),
        _ => whole_url(candidate),
    };
    let mut segments = Vec::new();
    let mut joined = String::new();
    let (mut at_line, mut start) = (line, at);
    loop {
        let text = lines.get(at_line)?;
        let rest = text.get(start..)?;
        let run = rest.find(|c| !in_url(c)).unwrap_or(rest.len());
        joined.push_str(rest.get(..run)?);
        segments.push((at_line, start..start + run));
        let at_end = start + run == text.len();
        let next = lines.get(at_line + 1).copied();
        match next {
            Some(next) if at_end && runs_on(&joined, next) => {
                at_line += 1;
                start = 0;
            }
            _ => break,
        }
    }
    let keep = trimmed(&joined);
    if !whole(joined.get(..keep)?) {
        return None;
    }
    cut(&mut segments, joined.len() - keep);
    joined.truncate(keep);
    Some(Found {
        kind,
        text: joined,
        segments,
    })
}

/// Whether a URL `so_far`, at the end of its line, runs on onto the line
/// `next` (see the module documentation).
fn runs_on(so_far: &str, next: &str) -> bool {
    let word = next
        .get(..next.find(|c| !in_url(c)).unwrap_or(next.len()))
        .unwrap_or("");
    if word.is_empty() {
        return false;
    }
    let Some(last) = so_far.chars().last() else {
        return false;
    };
    match last {
        '-' | '_' | '~' | '&' | '=' | '%' | '+' | '#' => true,
        '/' | '?' | ':' => word.contains(['/', '?', '=', '&', '#', '%']),
        _ => false,
    }
}

/// `segments` shortened by `bytes` from their end, a segment left empty
/// dropped.
fn cut(segments: &mut Vec<(usize, Range<usize>)>, mut bytes: usize) {
    while bytes > 0 {
        let Some((_, range)) = segments.last_mut() else {
            return;
        };
        let take = bytes.min(range.len());
        range.end -= take;
        bytes -= take;
        if range.start >= range.end {
            segments.pop();
        }
    }
}

/// A character of an address's local part.
fn local_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-')
}

/// A character of a domain's label.
fn label_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-'
}

/// Where the local part before the `@` at byte `at` of `text` starts, if it
/// has one: the run of local-part characters before it, less the dots it
/// begins with.
fn local_start(text: &str, at: usize) -> Option<usize> {
    let before = text.get(..at)?;
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| local_char(*c))
        .last()
        .map(|(start, _)| start)?;
    let local = before.get(start..)?;
    let skipped = local.len() - local.trim_start_matches('.').len();
    let local = local.trim_start_matches('.');
    (!local.is_empty() && !local.ends_with('.')).then_some(start + skipped)
}

/// The length of the domain at the start of `text`: labels joined by single
/// dots, stopping before a dot no label follows.
fn domain_length(text: &str) -> usize {
    let mut end = 0;
    let mut at = 0;
    loop {
        let label = text.get(at..).map_or(0, |rest| {
            rest.find(|c| !label_char(c)).unwrap_or(rest.len())
        });
        if label == 0 {
            return end;
        }
        end = at + label;
        let dot = text.get(end..).is_some_and(|rest| rest.starts_with('.'));
        let after = text
            .get(end + 1..)
            .and_then(|rest| rest.chars().next())
            .is_some_and(label_char);
        if !(dot && after) {
            return end;
        }
        at = end + 1;
    }
}

/// Whether `domain` is an address's whole domain: two labels at least, none
/// beginning or ending with `-`, the last holding a letter and two
/// characters at least.
fn whole_domain(domain: &str) -> bool {
    let labels: Vec<&str> = domain.split('.').collect();
    labels.len() >= 2
        && labels
            .iter()
            .all(|label| !label.is_empty() && !label.starts_with('-') && !label.ends_with('-'))
        && labels
            .last()
            .is_some_and(|last| last.chars().count() >= 2 && last.chars().any(char::is_alphabetic))
}

/// The e-mail address whose local part starts at byte `start` of line `line`,
/// a `mailto:` before it included, its domain running on onto the next line
/// where its line ends before the domain is whole.
fn email(lines: &[&str], line: usize, start: usize) -> Option<Found> {
    let text = lines.get(line)?;
    let at = start + text.get(start..)?.find('@')?;
    let after = text.get(at + 1..)?;
    let mut domain = domain_length(after);
    let mut segments = vec![(line, start..at + 1 + domain)];
    let mut address = text.get(start..at + 1 + domain)?.to_string();
    let mut whole = whole_domain(after.get(..domain)?);
    // The line ends inside the address, at its `@` or at a `-` in its
    // domain, neither of which an address ends with: the next line's domain
    // characters finish it where they make it whole.
    let broken = at + 1 + domain == text.len() && (domain == 0 || text.ends_with('-'));
    if !whole && broken {
        if let Some(next) = lines.get(line + 1) {
            let tail = text.get(at + 1..)?;
            let mut longer = tail.to_string();
            let more = next
                .find(|c: char| !(label_char(c) || c == '.'))
                .unwrap_or(next.len());
            longer.push_str(next.get(..more)?);
            let joined = domain_length(&longer);
            if joined > tail.len() && whole_domain(longer.get(..joined)?) {
                segments = vec![
                    (line, start..text.len()),
                    (line + 1, 0..joined - tail.len()),
                ];
                address = format!("{}{}", text.get(start..at + 1)?, longer.get(..joined)?);
                domain = joined;
                whole = true;
            }
        }
    }
    if !whole || domain == 0 {
        return None;
    }
    // A `mailto:` written before the address is part of the link.
    let mailto = start
        .checked_sub(7)
        .and_then(|from| text.get(from..start))
        .filter(|head| head.eq_ignore_ascii_case("mailto:"))
        .is_some();
    if mailto {
        if let Some((_, range)) = segments.first_mut() {
            range.start -= 7;
        }
        address = format!("{}{address}", text.get(start - 7..start)?);
    }
    Some(Found {
        kind: DetectedLinkKind::Email,
        text: address,
        segments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link as `(kind, text, segments)`.
    type Link = (DetectedLinkKind, String, Vec<(usize, Range<usize>)>);

    /// The links of one block of `lines`.
    fn links(lines: &[&str]) -> Vec<Link> {
        find(lines)
            .into_iter()
            .map(|found| (found.kind, found.text, found.segments))
            .collect()
    }

    fn texts(lines: &[&str]) -> Vec<String> {
        links(lines).into_iter().map(|(_, text, _)| text).collect()
    }

    /// What ends a sentence is left out, and a closing bracket the link did
    /// not open; a bracket it opened is kept.
    #[test]
    fn a_link_ends_before_the_sentence_does() {
        assert_eq!(
            texts(&["see https://example.com."]),
            ["https://example.com"]
        );
        assert_eq!(
            texts(&["(https://example.com/a)."]),
            ["https://example.com/a"]
        );
        assert_eq!(
            texts(&["see https://w.org/wiki/A_(b))."]),
            ["https://w.org/wiki/A_(b)"]
        );
        assert_eq!(texts(&["[www.example.net]"]), ["www.example.net"]);
        assert_eq!(
            texts(&["<https://example.com/a?b=c&d=e#f>!"]),
            ["https://example.com/a?b=c&d=e#f"]
        );
        assert_eq!(
            texts(&["\u{201C}www.example.org\u{201D}"]),
            ["www.example.org"]
        );
        assert_eq!(
            texts(&["is it ftp://files.example.com/pub?"]),
            ["ftp://files.example.com/pub"]
        );
    }

    /// Text that is not a whole link is none.
    #[test]
    fn what_is_not_a_link_is_none() {
        for prose in [
            "the http:// scheme and a www. prefix",
            "user@localhost, x@y and a@b.1",
            "ratio 1:2, 3.5%, e.g. a/b, version 1.2.3, 10:30",
            "sub.www.example.com is no www link",
            "c://drive and 1http://x",
            ".alice.@example.com",
        ] {
            assert_eq!(texts(&[prose]), Vec::<String>::new(), "{prose}");
        }
    }

    /// An address's target is `mailto:` and the address, a written
    /// `mailto:` part of its link.
    #[test]
    fn an_address_is_a_mailto_link() {
        assert_eq!(
            links(&["write alice.b+tag@mail.example.co.uk."]),
            [(
                DetectedLinkKind::Email,
                "alice.b+tag@mail.example.co.uk".to_owned(),
                vec![(0, 6..36)]
            )]
        );
        assert_eq!(
            links(&["or MAILTO:bob@example.org!"]),
            [(
                DetectedLinkKind::Email,
                "MAILTO:bob@example.org".to_owned(),
                vec![(0, 3..25)]
            )]
        );
        let page = TextPage::new(
            Vec::new(),
            std::collections::BTreeMap::new(),
            Vec::new(),
            Vec::new(),
        );
        assert!(detect(&page).is_empty());
        assert_eq!(strip_mailto("mailto:a@b.cd"), Some("a@b.cd"));
    }

    /// A URL runs on across a line break where its line ends inside it, and
    /// nowhere else.
    #[test]
    fn a_link_runs_on_across_a_soft_line_break() {
        assert_eq!(
            links(&["at https://example.com/2024/", "annual/summary.pdf, so"]),
            [(
                DetectedLinkKind::Url,
                "https://example.com/2024/annual/summary.pdf".to_owned(),
                vec![(0, 3..28), (1, 0..18)]
            )]
        );
        assert_eq!(
            texts(&["search https://example.com/s?", "q=a+b&l=en to"]),
            ["https://example.com/s?q=a+b&l=en"]
        );
        assert_eq!(
            texts(&["https://example.com/very-", "long-path here"]),
            ["https://example.com/very-long-path"]
        );
        assert_eq!(
            texts(&["see https://", "example.com/docs today"]),
            ["https://example.com/docs"]
        );
        assert_eq!(
            texts(&["write to alice@", "example.com today"]),
            ["alice@example.com"]
        );
        assert_eq!(
            texts(&["write to alice@mail-", "example.com today"]),
            ["alice@mail-example.com"]
        );
        // A whole link ending its line before the next sentence stays as it is,
        // and a dot ends sentences as often as it splits a host, so nothing
        // runs on across one.
        assert_eq!(
            texts(&["docs at https://example.com/", "Next, read on."]),
            ["https://example.com/"]
        );
        assert_eq!(
            texts(&["docs at https://example.com/", "Next.js docs"]),
            ["https://example.com/"]
        );
        assert_eq!(
            texts(&["see www.", "example.com today"]),
            Vec::<String>::new()
        );
        assert_eq!(
            texts(&["write to alice@example.", "com today"]),
            Vec::<String>::new()
        );
        assert_eq!(texts(&["it is x@y.", "The end."]), Vec::<String>::new());
        assert_eq!(
            texts(&["visit www.google.", "Then wait."]),
            Vec::<String>::new()
        );
        assert_eq!(
            texts(&["is it https://example.com?", "It is."]),
            ["https://example.com"]
        );
        assert_eq!(
            texts(&["mail alice@example.com.", "Then wait."]),
            ["alice@example.com"]
        );
        assert_eq!(
            texts(&["see www.example.com.", "Org charts"]),
            ["www.example.com"]
        );
    }

    /// A quadrilateral holds a point inside it and on its edge, whichever
    /// order its corners come in, and not one outside it; a region with no
    /// area holds nothing.
    #[test]
    fn a_region_holds_the_points_inside_it_in_any_corner_order() {
        let (ll, lr, ur, ul) = ((0.0, 0.0), (10.0, 0.0), (10.0, 4.0), (0.0, 4.0));
        for region in [[ll, lr, ur, ul], [ul, ur, ll, lr], [ur, ll, ul, lr]] {
            assert!(holds(&region, (5.0, 2.0)));
            assert!(holds(&region, (10.0, 4.0)), "a corner");
            assert!(holds(&region, (0.0, 2.0)), "an edge");
            assert!(!holds(&region, (10.5, 2.0)));
            assert!(!holds(&region, (5.0, -0.1)));
        }
        // A turned quadrilateral.
        let turned = [(0.0, 0.0), (8.0, 6.0), (5.0, 10.0), (-3.0, 4.0)];
        assert!(holds(&turned, (2.5, 5.0)));
        assert!(!holds(&turned, (8.0, 0.0)));
        let flat = [(0.0, 0.0), (10.0, 0.0), (10.0, 0.0), (0.0, 0.0)];
        assert!(!holds(&flat, (5.0, 0.0)), "no area, nothing live");
        let quad = Quad {
            ll: (0.0, 0.0),
            lr: (10.0, 0.0),
            ur: (10.0, 4.0),
            ul: (0.0, 4.0),
        };
        assert_eq!(centre(&quad), (5.0, 2.0));
    }

    /// Two links on a line, and a link inside a link counted once.
    #[test]
    fn links_are_found_in_order_and_once() {
        assert_eq!(
            texts(&["https://u@example.com/x and www.a.org, b@c.de"]),
            ["https://u@example.com/x", "www.a.org", "b@c.de"]
        );
        assert_eq!(
            links(&["https://www.example.com"])[0].0,
            DetectedLinkKind::Url
        );
        assert_eq!(
            texts(&["\u{30C6}\u{30B9}\u{30C8}@\u{4F8B}\u{3048}.\u{30C6}\u{30B9}\u{30C8}"]).len(),
            1
        );
    }
}
