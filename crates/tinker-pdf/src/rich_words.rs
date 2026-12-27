//! What a rich text says (ISO 32000-1 12.7.3.4), without how it looks: the words of an
//! annotation's `/RC` and of a field's `/RV`, for what searches them, spells them and holds
//! them against the plain text beside them.
//!
//! How one looks is the module `rich_text`'s, which reads it by the cascade that a book is read
//! by. What it says is read here, of the markup alone and by the same two parsers, so that it is
//! the same in a build without the other.

use tinker_pdf_xml::html::{self, NodeData};
use tinker_pdf_xml::{Doctype, Error, Event, Limits, Source};

/// The elements whose end ends a line of rich text: XHTML's blocks and its
/// line break.
const BLOCKS: [&str; 13] = [
    "p", "div", "li", "br", "h1", "h2", "h3", "h4", "h5", "h6", "tr", "dt", "dd",
];

/// The elements that no text of is shown.
const NO_WORDS: [&str; 4] = ["head", "script", "style", "title"];

/// The text of a rich text: the character data of its XHTML (Table 170), each end of a
/// block element or a line break a line's end; text that does not parse as
/// XML, as it stands.
pub(crate) fn plain_text(markup: &str, limits: &Limits) -> String {
    let Ok(source) = Source::new(markup.as_bytes()) else {
        return markup.to_string();
    };
    let mut out = String::new();
    for event in source.reader(limits) {
        match event {
            Ok(Event::Text(text) | Event::Cdata(text)) => {
                out.push_str(&text);
            }
            Ok(Event::End(name)) if BLOCKS.contains(&name.local()) => {
                out.push('\n');
            }
            Ok(_) => {}
            Err(_) => return markup.to_string(),
        }
    }
    out
}

/// The markup of a rich text, whose characters are known already: without a byte order mark
/// or white space before it, and without the XML declaration, which says what the characters
/// of a file are written in.
pub(crate) fn markup_of(rich: &str) -> &str {
    let blank = |c: char| c == '\u{FEFF}' || c.is_ascii_whitespace();
    let markup = rich.trim_matches(blank);
    let declaration = markup
        .strip_prefix("<?xml")
        .filter(|rest| rest.starts_with(|c: char| c.is_ascii_whitespace()));
    match declaration.and_then(|rest| rest.split_once("?>")) {
        Some((_, rest)) => rest.trim_start_matches(blank),
        None => markup,
    }
}

/// The words that a rich text says: its characters, with a line feed where a paragraph or a line
/// ends, and nothing of what is in a `<style>`. One that is not well-formed is read as HTML.
pub(crate) fn words(markup: &str, limits: &Limits) -> String {
    let markup = markup_of(markup).as_bytes();
    let Ok(source) = Source::with_declared_encoding(markup) else {
        return words_of_html(&html::parse_bytes(markup, limits), limits);
    };
    let mut said = Said::default();
    for event in source.reader_with(limits, Doctype::SkipExternalId) {
        match event {
            Ok(Event::Start(element)) => said.begin(element.local()),
            Ok(Event::End(_)) => said.end(),
            Ok(Event::Text(text) | Event::Cdata(text)) => said.text(&text),
            Ok(_) => {}
            // HTML's reader would stop at the same bound.
            Err(Error::DepthCap | Error::AttributeCap | Error::NameCap | Error::TokenCap) => break,
            Err(_) => return words_of_html(&html::parse(source.text(), limits), limits),
        }
    }
    said.whole()
}

/// [`words`] of a tree that HTML's parser made.
fn words_of_html(document: &html::Document, limits: &Limits) -> String {
    /// What is next: a node, so many elements deep, or the end of an element.
    enum Next {
        Node(usize, usize),
        End,
    }
    let mut said = Said::default();
    let mut next: Vec<Next> = Vec::new();
    next.extend(document.document_element().map(|root| Next::Node(root, 1)));
    while let Some(now) = next.pop() {
        let Next::Node(at, depth) = now else {
            said.end();
            continue;
        };
        let Some(node) = document.node(at) else {
            continue;
        };
        match &node.data {
            NodeData::Text(text) => said.text(text),
            NodeData::Element(element) => {
                // One that is too deep is not an element of what is read, and its text is
                // its parent's.
                let is_one = depth <= limits.max_depth;
                if is_one {
                    said.begin(&element.name);
                    next.push(Next::End);
                }
                let depth = depth + usize::from(is_one);
                let inner = node.children.iter().rev();
                next.extend(inner.map(|child| Next::Node(*child, depth)));
            }
            _ => {}
        }
    }
    said.whole()
}

/// What has been said so far, and by which elements that are still open.
#[derive(Default)]
struct Said {
    out: String,
    /// Of each element that is open, whether a line ends with it and whether what is in it is
    /// shown.
    open: Vec<(bool, bool)>,
}

impl Said {
    fn begin(&mut self, name: &str) {
        let is_shown = match self.open.last() {
            Some((_, is_shown)) => *is_shown && !NO_WORDS.contains(&name),
            None => true,
        };
        self.open.push((BLOCKS.contains(&name), is_shown));
    }

    fn text(&mut self, text: &str) {
        if self.open.last().is_some_and(|(_, is_shown)| *is_shown) {
            self.out.push_str(text);
        }
    }

    fn end(&mut self) {
        if let Some((true, true)) = self.open.pop() {
            self.out.push('\n');
        }
    }

    /// All of it, each element ended that a text which stops short leaves open.
    fn whole(mut self) -> String {
        while !self.open.is_empty() {
            self.end();
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text of `markup`, read under the engine's own limits.
    fn plain_text(markup: &str) -> String {
        super::plain_text(markup, &Limits::DEFAULT)
    }

    /// The words of `markup`, read under the engine's own limits.
    fn words(markup: &str) -> String {
        super::words(markup, &Limits::DEFAULT)
    }

    /// A rich text's text is its character data, a block or a line break a line's
    /// end, references resolved; text that is not XML is read as it stands.
    #[test]
    fn a_rich_text_has_its_character_data_a_block_a_line() {
        assert_eq!(
            plain_text("<body><p>One <b>two</b></p><p>three</p></body>"),
            "One two\nthree\n"
        );
        assert_eq!(plain_text("<body>a<br/>b</body>"), "a\nb");
        assert_eq!(plain_text("<p>fish &amp; chips</p>"), "fish & chips\n");
        assert_eq!(plain_text("not <xml"), "not <xml");
        assert_eq!(plain_text("<p>unclosed"), "<p>unclosed");
    }

    /// The words of a rich text are what is read of it by a person: in their order, whatever
    /// elements they are in, one that is a style or the title of a page has none, and one that
    /// is not well-formed has them all the same.
    #[test]
    fn a_rich_text_says_the_words_that_are_shown_of_it() {
        for (markup, said) in [
            ("", ""),
            ("plain", "plain"),
            (
                "<body><p>One <b>tw</b>o</p><p>three</p></body>",
                "One two\nthree\n",
            ),
            ("<?xml version=\"1.0\"?><body>a<br/>b</body>", "a\nb"),
            ("<p>fish &amp; chips</p>", "fish & chips\n"),
            (
                "<html><head><title>No</title><style>p { color: red }</style></head>\
                 <body><style>b {}</style><p>shown</p></body></html>",
                "shown\n",
            ),
            ("<p>unclosed & <b>loose", "unclosed & loose\n"),
        ] {
            assert_eq!(words(markup), said, "{markup:?}");
        }
        // Elements in elements, as deep as they are read, are gone through and not into.
        let deep = "<i>".repeat(10_000) + "x" + &"</i>".repeat(10_000);
        assert!(words(&deep).len() <= deep.len());
    }

    /// **The words are those of the tree** that a rich text is drawn from, over markup that is
    /// well-formed and markup that is not.
    #[cfg(feature = "html")]
    #[test]
    fn the_words_are_those_of_the_tree() {
        use crate::epub::xhtml::{self, Child};

        fn of_the_tree(markup: &str) -> String {
            let markup = markup_of(markup).as_bytes();
            let read = xhtml::read_markup_or_html(markup, &Limits::DEFAULT).taken_as_xhtml();
            let mut out = String::new();
            let mut open: Vec<(usize, usize)> =
                read.root.map(|root| (root, 0)).into_iter().collect();
            while let Some((element, next)) = open.pop() {
                let node = &read.nodes[element];
                match node.children.get(next) {
                    None if BLOCKS.contains(&node.name.as_str()) => out.push('\n'),
                    None => {}
                    Some(child) => {
                        open.push((element, next + 1));
                        match child {
                            Child::Text(text) => out.push_str(text),
                            Child::Element(inner) => {
                                if !NO_WORDS.contains(&read.nodes[*inner].name.as_str()) {
                                    open.push((*inner, 0));
                                }
                            }
                        }
                    }
                }
            }
            out
        }
        const PIECES: [&str; 24] = [
            "<p>",
            "</p>",
            "<b>",
            "</b>",
            "<i>",
            "</i>",
            "<br/>",
            "<br>",
            "<div>",
            "</div>",
            "<span>",
            "</span>",
            "<style>",
            "</style>",
            "<title>",
            "</title>",
            "<body>",
            "</body>",
            "one ",
            "two",
            "&amp;",
            "&nbsp;",
            "<![CDATA[x]]>",
            "<tr><td>",
        ];
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        for _ in 0..4_000 {
            let mut markup = String::new();
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let mut left = seed;
            for _ in 0..1 + seed % 12 {
                left = left.rotate_left(11).wrapping_mul(0x2545_F491_4F6C_DD1D);
                markup.push_str(PIECES[(left % PIECES.len() as u64) as usize]);
            }
            assert_eq!(words(&markup), of_the_tree(&markup), "{markup:?}");
            let whole = format!("<body>{markup}</body>");
            assert_eq!(words(&whole), of_the_tree(&whole), "{whole:?}");
        }
        let deep = "<i>".repeat(400) + "x<p>y" + &"</i>".repeat(3);
        assert_eq!(words(&deep), of_the_tree(&deep));
    }
}
