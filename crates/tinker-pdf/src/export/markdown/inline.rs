//! What a block says, as Markdown has it in a line (CommonMark 0.31.2, §6).
//!
//! # What is text
//!
//! A character a reader takes for its own has a backslash before it (§2.4): one that
//! opens or closes something wherever it stands, an ampersand that begins a character
//! reference, an exclamation mark before a link, and what would open a block where the
//! text begins one ([`crate::markdown_signs::opens_block`]) or would be the end of a
//! heading's marks. White space is one space, and what HTML has no place for, which a
//! reader makes of it, U+FFFD.
//!
//! # What is emphasised
//!
//! A run of asterisks opens an emphasis, or closes one, by the characters on its two
//! sides (§6.2, [`crate::markdown_signs::flanking`]), so a mark is written with asterisks only where
//! they are read as what they are, and as `<em>` and `<strong>` where they are not
//! ([`Line::settle`]). With every asterisk of the text behind a backslash, the runs a
//! reader sees are those written here, and each of these is right:
//!
//! - one that opens can open, and one that closes can close;
//! - none closes one mark and opens another, for a reader would have to take it
//!   apart;
//! - one that opens a mark in another is not read as the end of that. A reader takes
//!   the two for no pair where one of them could both open and close and their lengths
//!   come to a multiple of three, as an asterisk and two do: so only one in a mark whose
//!   own run is three long, which another mark opens with, may not be able to close.

use std::collections::BTreeSet;
use std::ops::Range;

use tinker_pdf_content::serialize::html_char;

use super::super::text::collapses;
use super::super::{ExportFormula, ExportImage, Inline, LinkTarget};
use super::page_name;
use crate::markdown_signs::{flanking, opens_block, opens_reference};

/// What a block says, as it is written.
#[derive(Default)]
pub(super) struct Line {
    out: String,
    /// What is put into it once all of it is known, in the order it stands there.
    put: Vec<(usize, Put)>,
    marks: Vec<Mark>,
    /// Whether white space stands before what is written next.
    space: bool,
    /// What opens there.
    opening: Vec<Opening>,
}

#[derive(Clone, Copy)]
enum Put {
    /// What opens a mark, by its place in [`Line::marks`].
    Open(usize),
    /// What closes it.
    Close(usize),
    /// A backslash.
    Backslash,
    /// One where a character reference begins.
    Reference,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Opening {
    Mark(usize),
    Link,
}

/// An emphasis of the text.
struct Mark {
    strong: bool,
    emphasis: bool,
    /// The mark it is in, both in the text of one link or neither in any.
    around: Option<usize>,
    /// The mark in it that opens with it.
    first: Option<usize>,
    /// Whether it is written in tags.
    tags: bool,
}

/// What a part of the text is in.
#[derive(Clone, Copy, Default)]
struct Within {
    strong: bool,
    emphasis: bool,
    link: bool,
    /// [`Mark::around`] of a mark in it.
    around: Option<usize>,
}

impl Line {
    /// What `content` says.
    pub(super) fn of(content: &[Inline]) -> Line {
        let mut line = Line::default();
        line.parts(content, Within::default());
        line
    }

    fn parts(&mut self, parts: &[Inline], within: Within) {
        for part in parts {
            match part {
                Inline::Text(text) => self.text(text),
                Inline::Image(image) => self.image(image),
                Inline::Formula(formula) => self.formula(formula),
                Inline::Emphasis {
                    strong,
                    emphasis,
                    content,
                } => {
                    let (strong, emphasis) =
                        (*strong && !within.strong, *emphasis && !within.emphasis);
                    if strong || emphasis {
                        self.mark(strong, emphasis, content, within);
                    } else {
                        self.parts(content, within);
                    }
                }
                Inline::Link { target, content } if !within.link => {
                    self.opening.push(Opening::Link);
                    let inside = Within {
                        link: true,
                        around: None,
                        ..within
                    };
                    self.parts(content, inside);
                    if !self.nothing_in(Opening::Link) {
                        self.out.push_str("](");
                        self.out.push_str(&destination(target));
                        self.out.push(')');
                    }
                }
                Inline::Link { content, .. } => self.parts(content, within),
            }
        }
    }

    fn mark(&mut self, strong: bool, emphasis: bool, content: &[Inline], within: Within) {
        let mark = self.marks.len();
        self.marks.push(Mark {
            strong,
            emphasis,
            around: within.around,
            first: None,
            tags: false,
        });
        self.opening.push(Opening::Mark(mark));
        let inside = Within {
            strong: within.strong || strong,
            emphasis: within.emphasis || emphasis,
            around: Some(mark),
            ..within
        };
        self.parts(content, inside);
        if !self.nothing_in(Opening::Mark(mark)) {
            self.put.push((self.out.len(), Put::Close(mark)));
        }
    }

    /// Whether nothing was written since `opening` was to open, which then does not.
    fn nothing_in(&mut self, opening: Opening) -> bool {
        let nothing = self.opening.last() == Some(&opening);
        if nothing {
            self.opening.pop();
        }
        nothing
    }

    /// Writes what stands before the next character: a space, and what opens there.
    fn begin(&mut self) {
        if std::mem::take(&mut self.space) && !self.out.is_empty() {
            self.out.push(' ');
        }
        let mut last = None;
        for opening in std::mem::take(&mut self.opening) {
            match opening {
                Opening::Mark(mark) => {
                    if let Some(around) = last.and_then(|last: usize| self.marks.get_mut(last)) {
                        around.first = Some(mark);
                    }
                    last = Some(mark);
                    self.put.push((self.out.len(), Put::Open(mark)));
                }
                Opening::Link => {
                    // The two would open an image (§6.4).
                    let end = self.out.len();
                    if self.out.ends_with('!') && self.put.last().is_none_or(|(at, _)| *at < end) {
                        self.put.push((end - 1, Put::Backslash));
                    }
                    self.out.push('[');
                    last = None;
                }
            }
        }
    }

    fn text(&mut self, text: &str) {
        for c in text.chars() {
            if collapses(c) {
                self.space = true;
                continue;
            }
            self.begin();
            match c {
                '\\' | '`' | '*' | '_' | '[' | ']' | '<' => self.out.push('\\'),
                '&' => self.put.push((self.out.len(), Put::Reference)),
                _ => {}
            }
            self.out.push(if html_char(c) { c } else { '\u{FFFD}' });
        }
    }

    /// Writes an image: a reference to each that the page draws of it, the first with
    /// its words.
    pub(super) fn image(&mut self, image: &ExportImage) {
        let mut words = image.alt.as_deref().unwrap_or_default();
        for name in names(image) {
            let mut alt = Line::default();
            alt.text(std::mem::take(&mut words));
            let alt = alt.finish();
            self.begin();
            self.out.push_str(&format!("![{alt}]({name})"));
        }
    }

    /// Writes a formula: its element, which stands in a line as any other in HTML does.
    pub(super) fn formula(&mut self, formula: &ExportFormula) {
        if let Some(markup) = formula.zone.mathml() {
            self.begin();
            passed_on(&mut self.out, &markup);
        }
    }

    /// The text as a paragraph's, `hyphen` whether behind the `-` of a list's item.
    pub(super) fn paragraph(self, hyphen: bool) -> String {
        let mut line = self.finish();
        if let Some(at) = opens_block(&line, hyphen) {
            line.insert(at, '\\');
        }
        line
    }

    /// The text as a heading's, which marks behind white space at its end are not of
    /// (§4.2).
    pub(super) fn heading(self) -> String {
        let mut line = self.finish();
        let text = line.trim_end_matches('#');
        if text.len() < line.len() && (text.is_empty() || text.ends_with(' ')) {
            line.insert(text.len(), '\\');
        }
        line
    }

    fn finish(mut self) -> String {
        while self.settle() {}
        let mut out = String::with_capacity(self.out.len() + 2 * self.put.len());
        let mut from = 0;
        for (at, put) in &self.put {
            out.push_str(self.out.get(from..*at).unwrap_or_default());
            from = *at;
            let (mark, opens) = match put {
                Put::Open(mark) => (self.marks.get(*mark), true),
                Put::Close(mark) => (self.marks.get(*mark), false),
                Put::Backslash => {
                    out.push('\\');
                    continue;
                }
                Put::Reference => {
                    if self.out.get(from..).is_some_and(opens_reference) {
                        out.push('\\');
                    }
                    continue;
                }
            };
            out.push_str(mark.map_or("", |mark| mark.delimiter(opens)));
        }
        out.push_str(self.out.get(from..).unwrap_or_default());
        out
    }

    /// Goes over the runs of asterisks, and has a mark written in tags for each that
    /// would not be read as what it is. Says whether there is any: what is written
    /// beside another run is another character then.
    ///
    /// Two marks are the most that are round one text with none of them round all the
    /// other is, so what one mark's tags change is its neighbours' and the mark's round
    /// it, and there is nothing left to change after a few goes.
    fn settle(&mut self) -> bool {
        let mut changed = false;
        let mut from = 0;
        while let Some((at, _)) = self.put.get(from).copied() {
            let here = self.put.iter().skip(from);
            let here = here.take_while(|(other, _)| *other == at).count();
            changed |= self.settle_at(at, from..from + here);
            from += here;
        }
        changed
    }

    /// Goes over the runs at `at`, whose parts are `parts` of what is put in.
    fn settle_at(&mut self, at: usize, parts: Range<usize>) -> bool {
        let (before, after) = self.out.split_at_checked(at).unwrap_or_default();
        let mut before = before.chars().next_back().unwrap_or('\n');
        let after = after.chars().next().unwrap_or('\n');
        let delimiters: Vec<(usize, bool)> = self
            .put
            .get(parts)
            .unwrap_or_default()
            .iter()
            .filter_map(|(_, put)| match put {
                Put::Open(mark) => Some((*mark, true)),
                Put::Close(mark) => Some((*mark, false)),
                Put::Backslash | Put::Reference => None,
            })
            .collect();
        let mut changed = false;
        let mut rest = delimiters.as_slice();
        while let Some((&(first, opens), others)) = rest.split_first() {
            if self.has_tags(first) {
                (before, rest) = ('>', others);
                continue;
            }
            // What opens, or what closes, with asterisks one after another.
            let goes_on = |(mark, kind): &&(usize, bool)| *kind == opens && !self.has_tags(*mark);
            let long = rest.iter().take_while(goes_on).count();
            let (run, others) = rest.split_at(long);
            let next = others.first().map(|(mark, _)| *mark);
            let (can_open, can_close) = flanking(before, if next.is_some() { '<' } else { after });
            let read = if opens {
                can_open && !(can_close && self.closes_what_it_is_in(first))
            } else {
                can_close
            };
            // Of several, the outer one: the others are beside its tag then.
            let outer = if opens { run.first() } else { run.last() };
            let wrong = outer.filter(|_| !read).map(|(mark, _)| *mark);
            for mark in wrong.into_iter().chain(next) {
                if let Some(mark) = self.marks.get_mut(mark) {
                    changed |= !std::mem::replace(&mut mark.tags, true);
                }
            }
            rest = others;
        }
        changed
    }

    fn has_tags(&self, mark: usize) -> bool {
        self.marks.get(mark).is_none_or(|mark| mark.tags)
    }

    /// Whether the run that opens `mark`, if it may close another, closes the one it is
    /// in: one whose own run a mark before it opens with.
    fn closes_what_it_is_in(&self, mark: usize) -> bool {
        let around = self.marks.get(mark).and_then(|mark| mark.around);
        let around = around.and_then(|around| self.marks.get(around));
        let around = around.filter(|around| !around.tags);
        let first = around.and_then(|around| around.first);
        first.is_some_and(|first| first != mark && !self.has_tags(first))
    }
}

impl Mark {
    /// What opens it, or closes it.
    fn delimiter(&self, opens: bool) -> &'static str {
        match (self.tags, self.strong, self.emphasis) {
            (false, true, true) => "***",
            (false, true, false) => "**",
            (false, false, _) => "*",
            (true, strong, emphasis) => tag(strong, emphasis, opens),
        }
    }
}

/// The tags that open what is `strong`, `emphasis` or both, or those that close it.
pub(super) fn tag(strong: bool, emphasis: bool, opens: bool) -> &'static str {
    match (strong, emphasis, opens) {
        (true, true, true) => "<strong><em>",
        (true, true, false) => "</em></strong>",
        (true, false, true) => "<strong>",
        (true, false, false) => "</strong>",
        (false, _, true) => "<em>",
        (false, _, false) => "</em>",
    }
}

/// What names each image that `image` is drawn with, as `tpdf images` names the file it
/// writes for one, after the document's name: its page from 1 and its place among what
/// [`crate::Page::images`] lists of that from 0. One name of nothing where it is drawn
/// with none.
pub(super) fn names(image: &ExportImage) -> Vec<String> {
    let mut met = BTreeSet::new();
    let drawn = image.placements.iter();
    let drawn = drawn.filter(|at| met.insert((at.page, at.image)));
    let mut out: Vec<String> = drawn
        .map(|at| format!("p{:04}-{:03}", u64::from(at.page) + 1, at.image))
        .collect();
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// Where a link goes, as a URI reference (RFC 3986 §4.1).
pub(super) fn reference(target: &LinkTarget) -> String {
    let mut out = String::new();
    match target {
        LinkTarget::Uri(uri) => stated(&mut out, uri),
        LinkTarget::Page { page, .. } => {
            out.push('#');
            out.push_str(&page_name(*page));
        }
        LinkTarget::Remote { file, page, named } => {
            // A file specification may be a URL (ISO 32000 7.11.5).
            let scheme = file.split_once("://").map_or("", |(scheme, _)| scheme);
            let is_url = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
            if is_url {
                stated(&mut out, file);
            } else {
                // A colon in the first part of a path would end a scheme (§4.2).
                component(&mut out, file, "/");
            }
            // RFC 8118, §3.
            if let Some(name) = named {
                out.push_str("#nameddest=");
                component(&mut out, name, "");
            } else if let Some(page) = page {
                out.push_str(&format!("#page={}", u64::from(*page) + 1));
            }
        }
    }
    out
}

/// Writes `uri` as it is stated, but for what no line of HTML has a place for.
fn stated(out: &mut String, uri: &str) {
    for c in uri.chars() {
        if c.is_control() || !html_char(c) {
            percent(out, c);
        } else {
            out.push(c);
        }
    }
}

/// Writes `text` with every character percent-encoded that a URI does not have for
/// itself (RFC 3986 §2.3), nor `kept`.
fn component(out: &mut String, text: &str, kept: &str) {
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || "-._~".contains(c) || kept.contains(c) {
            out.push(c);
        } else {
            percent(out, c);
        }
    }
}

/// Writes `c` percent-encoded, a byte of its UTF-8 after another.
fn percent(out: &mut String, c: char) {
    let mut bytes = [0; 4];
    for byte in c.encode_utf8(&mut bytes).bytes() {
        out.push_str(&format!("%{byte:02X}"));
    }
}

/// Where a link goes as it stands between a link's parentheses (§6.3): a page of the
/// document by its name, and anything else in angle brackets, which leave a reader only
/// themselves, a backslash and a character reference to find.
pub(in super::super) fn destination(target: &LinkTarget) -> String {
    let uri = reference(target);
    if matches!(target, LinkTarget::Page { .. }) {
        return uri;
    }
    let mut out = String::from("<");
    for (at, c) in uri.char_indices() {
        let read = match c {
            '\\' | '<' | '>' => true,
            '&' => uri.get(at..).is_some_and(opens_reference),
            _ => false,
        };
        if read {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('>');
    out
}

/// Writes the element `markup` so that it goes through a line of Markdown as it is: its
/// tags do (§6.6), and what stands between them, which is read as any other text, has a
/// character reference (§2.5) for each character that is a reader's own.
fn passed_on(out: &mut String, markup: &str) {
    let mut tag = false;
    for c in markup.chars() {
        match c {
            '<' | '>' => {
                tag = c == '<';
                out.push(c);
            }
            '\\' | '`' | '*' | '_' | '[' | ']' if !tag => {
                out.push_str(&format!("&#{};", u32::from(c)));
            }
            c if collapses(c) => out.push(' '),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a link goes is a URI reference: one stated is as it is stated, a page is where
    /// it starts, and a file has its name with what a URI would read as its own encoded, but
    /// for one that is stated by its URL.
    #[test]
    fn where_a_link_goes_is_a_reference_a_reader_follows() {
        let uri = |uri: &str| destination(&LinkTarget::Uri(uri.into()));
        assert_eq!(uri("a b?c=(d)&copy=1%20"), "<a b?c=(d)&copy=1%20>");
        assert_eq!(uri("<\\>&copy;\n"), r"<\<\\\>\&copy;%0A>");
        let page = LinkTarget::Page {
            page: 4,
            named: Some("five".into()),
        };
        assert_eq!(destination(&page), "#page-5");
        let file = |file: &str, page: Option<u32>, named: Option<&str>| {
            destination(&LinkTarget::Remote {
                file: file.into(),
                page,
                named: named.map(str::to_string),
            })
        };
        assert_eq!(
            file("../a:b/c d#1.pdf", None, None),
            "<../a%3Ab/c%20d%231.pdf>"
        );
        assert_eq!(file("\u{E9}.pdf", Some(4), None), "<%C3%A9.pdf#page=5>");
        assert_eq!(file("a.pdf", None, Some("a b")), "<a.pdf#nameddest=a%20b>");
        let url = "https://example.com/a%20b.pdf";
        assert_eq!(file(url, Some(0), None), format!("<{url}#page=1>"));
        assert_eq!(file("a b://c", None, None), "<a%20b%3A//c>");
    }
}
