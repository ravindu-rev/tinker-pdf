//! What a string of markup says to whoever reads it, and where in it each character of that
//! is written: the rich text of a note or a field (12.7.4.4), the packet of a document's
//! metadata (14.3.2), and whatever else is XML.
//!
//! It is read as far as that asks for and not as XML: one that no reader of XML takes is
//! shown by some viewer all the same, and is to say no more than another.

use std::collections::BTreeMap;
use std::ops::Range;

use super::places::is_of_a_standard;

/// The elements that no word ends with. Any other stands between two words.
const IN_A_WORD: [&str; 20] = [
    "a", "abbr", "b", "big", "cite", "code", "del", "em", "font", "i", "ins", "q", "s", "small",
    "span", "strike", "strong", "sub", "sup", "u",
];

/// How long the name of a character is at most.
const MOST_OF_A_NAME: usize = 32;

/// How deep the elements are followed whose text is none.
const MOST_DEEP: usize = 1 << 10;

/// What of some markup is there to be read.
#[derive(Clone, Copy, Debug)]
pub(super) struct Reads {
    /// Whether the text in the element of this name is.
    pub(super) text_in: fn(&str) -> bool,
    /// Whether the value of the attribute of this name is.
    pub(super) value_of: fn(&str) -> bool,
    /// Whether the element of this name, in small letters and without the space it is of,
    /// stands between two words.
    pub(super) parts: fn(&str) -> bool,
}

/// What none of the elements does that is of how a word looks.
fn parts_words(name: &str) -> bool {
    !IN_A_WORD.contains(&name)
}

/// Formatted text, which a viewer shows (12.7.4.4).
pub(super) const RICH_TEXT: Reads = Reads {
    text_in: |name| !["script", "style"].contains(&name),
    value_of: |name| ["alt", "href", "title"].contains(&name),
    parts: parts_words,
};

/// The metadata of a document, but for what a program goes by: when and with what it was
/// made, what identifies it, and what it is held to.
pub(super) const PACKET: Reads = Reads {
    text_in: |name| {
        const NOT_READ: [&str; 6] = [
            "dc:date",
            "dc:format",
            "dc:language",
            "xmp:CreateDate",
            "xmp:MetadataDate",
            "xmp:ModifyDate",
        ];
        !NOT_READ.contains(&name) && value_in_a_packet(name)
    },
    value_of: |name| {
        const NOT_READ: [&str; 3] = ["xmp:CreateDate", "xmp:MetadataDate", "xmp:ModifyDate"];
        !NOT_READ.contains(&name) && !name.starts_with("rdf:") && value_in_a_packet(name)
    },
    parts: |_| true,
};

fn value_in_a_packet(name: &str) -> bool {
    const NOT_READ: [&str; 8] = [
        "xmlns",
        "xml",
        "xmpMM",
        "stEvt",
        "stRef",
        "pdfaid",
        "pdfuaid",
        "pdfaExtension",
    ];
    let (space, local) = name.split_once(':').unwrap_or((name, ""));
    !NOT_READ.contains(&space) && !is_of_a_standard(local.as_bytes())
}

/// What the properties begin with that a document has of its own: the rest is the key that its
/// information has each by (14.3.3).
const OF_ITS_OWN: &str = "pdfx:";

/// What stands before the number of a character that a key can have and a name of XML cannot,
/// as the producers of these write one.
const BY_NUMBER: char = '\u{2182}';

/// The key that `name` is of, which begins with [`OF_ITS_OWN`] no more.
fn key_of(name: &str) -> String {
    let mut parts = name.split(BY_NUMBER);
    let mut key = String::from(parts.next().unwrap_or_default());
    for part in parts {
        let number = part.get(..4).and_then(|c| u32::from_str_radix(c, 16).ok());
        match number.and_then(char::from_u32) {
            Some(c) => {
                key.push(c);
                key.push_str(part.get(4..).unwrap_or_default());
            }
            None => {
                key.push(BY_NUMBER);
                key.push_str(part);
            }
        }
    }
    key
}

/// What the property is called that has the key `key`.
fn name_of(key: &str) -> String {
    let mut name = String::with_capacity(key.len());
    for c in key.chars() {
        match is_of_a_name(c) && c != ':' {
            true => name.push(c),
            false => name.push_str(&format!("{BY_NUMBER}{:04X}", u32::from(c))),
        }
    }
    name
}

/// The packet `said` with each of the properties that the document has of its own called what
/// `calls` says of its key, which is asked once of each. `None` where that is another for none
/// of them.
pub(super) fn with_names(
    said: &str,
    calls: &mut dyn FnMut(&str) -> Option<String>,
) -> Option<String> {
    let mut called: BTreeMap<&str, Option<String>> = BTreeMap::new();
    let mut out = String::new();
    let mut kept = 0;
    let mut at = 0;
    while let Some(rest) = said.get(at..).filter(|rest| !rest.is_empty()) {
        let tag = rest.starts_with('<').then(|| Tag::read(rest)).flatten();
        let Some(tag) = tag else {
            let next = rest.char_indices().skip(1).find(|(_, c)| *c == '<');
            at += next.map_or(rest.len(), |(next, _)| next);
            continue;
        };
        let is_an_element = matches!(tag.kind, TagKind::Element(_));
        let written = rest.get(..tag.length).filter(|_| is_an_element);
        for (from, _) in written.unwrap_or_default().match_indices(OF_ITS_OWN) {
            let before = rest
                .get(..from)
                .and_then(|before| before.chars().next_back());
            let begins = before.is_some_and(|c| c.is_whitespace() || matches!(c, '<' | '/'));
            let from = from + OF_ITS_OWN.len();
            let name = rest.get(from..).unwrap_or_default();
            let name = name.split(|c| !is_of_a_name(c)).next().unwrap_or_default();
            if !begins || is_of_a_standard(name.as_bytes()) {
                continue;
            }
            let called = called.entry(name);
            let called = called.or_insert_with(|| Some(name_of(&calls(&key_of(name))?)));
            if let Some(called) = called {
                out.push_str(said.get(kept..at + from).unwrap_or_default());
                out.push_str(called);
                kept = at + from + name.len();
            }
        }
        at += tag.length;
    }
    (kept > 0).then(|| out + said.get(kept..).unwrap_or_default())
}

/// Whether a name can have `c` in it.
fn is_of_a_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, ':' | '_' | '-' | '.')
}

/// Whatever it is there for.
pub(super) const ANYTHING: Reads = Reads {
    text_in: |_| true,
    value_of: |_| true,
    parts: parts_words,
};

/// The text alone, with no element between two words of it: an office program has a word in as
/// many elements as it was written in goes.
pub(super) const CLOSED_UP: Reads = Reads {
    text_in: |_| true,
    value_of: |_| false,
    parts: |_| false,
};

/// The words of some markup, in order.
#[derive(Debug, Default)]
pub(super) struct Markup {
    pub(super) text: String,
    /// Where each character of that is written, with where it is in the text. What stands
    /// between two words is written nowhere.
    from: Vec<(usize, Range<usize>)>,
}

impl Markup {
    pub(super) fn read(source: &str, reads: Reads) -> Markup {
        let mut markup = Markup::default();
        // The elements that are open within one whose text is not read, that one the first.
        let mut unread: Vec<&str> = Vec::new();
        let mut at = 0;
        while let Some(rest) = source.get(at..).filter(|rest| !rest.is_empty()) {
            let tag = rest.starts_with('<').then(|| Tag::read(rest)).flatten();
            let Some(tag) = tag else {
                at += markup.takes(rest, at, unread.is_empty());
                continue;
            };
            let said = rest.get(tag.said.clone()).unwrap_or_default();
            match tag.kind {
                TagKind::Comment => {
                    markup.parts();
                    markup.says(said, at + tag.said.start);
                    markup.parts();
                }
                TagKind::Data if unread.is_empty() => markup.says(said, at + tag.said.start),
                TagKind::Element(name) => {
                    let local = name.rsplit(':').next().unwrap_or(name);
                    if (reads.parts)(&local.to_ascii_lowercase()) {
                        markup.parts();
                    }
                    markup.takes_values(said, at + tag.said.start, reads);
                    match tag.part {
                        Part::Opens if unread.is_empty() && (reads.text_in)(name) => {}
                        Part::Opens if unread.len() < MOST_DEEP => unread.push(name),
                        Part::Closes if unread.last() == Some(&name) => {
                            unread.pop();
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            at += tag.length;
        }
        markup
    }

    /// Has what stands before this and what stands after it be no one word.
    fn parts(&mut self) {
        if !self.text.ends_with(char::is_whitespace) {
            self.text.push(' ');
        }
    }

    /// Takes in what `said` says as it stands, which is at `at` in the source.
    fn says(&mut self, said: &str, at: usize) {
        for (from, c) in said.char_indices() {
            let from = at + from;
            self.from.push((self.text.len(), from..from + c.len_utf8()));
            self.text.push(c);
        }
    }

    /// Takes in the character that `rest` begins with, which is at `at` in the source, where
    /// `is_read`, and says how long that is there.
    fn takes(&mut self, rest: &str, at: usize, is_read: bool) -> usize {
        let (c, length) = match character(rest) {
            Some(named) => named,
            None => {
                let c = rest.chars().next().unwrap_or(' ');
                (c, c.len_utf8())
            }
        };
        if is_read {
            self.from.push((self.text.len(), at..at + length));
            self.text.push(c);
        }
        length
    }

    /// Takes in what the attributes `written` say, which are at `at` in the source.
    fn takes_values(&mut self, written: &str, at: usize, reads: Reads) {
        let mut from = 0;
        while let Some(equals) = written.get(from..).and_then(|rest| rest.find('=')) {
            let equals = from + equals;
            let name = written.get(from..equals).unwrap_or_default().trim();
            let name = name.rsplit(char::is_whitespace).next().unwrap_or_default();
            let after = written.get(equals + 1..).unwrap_or_default();
            let blank = after.len() - after.trim_start().len();
            let value = after.trim_start();
            let start = equals + 1 + blank;
            let (start, end) = match value.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let within = value.get(1..).unwrap_or_default();
                    let end = within.find(quote).unwrap_or(within.len());
                    (start + 1, start + 1 + end)
                }
                _ => {
                    let end = value.find(char::is_whitespace).unwrap_or(value.len());
                    (start, start + end)
                }
            };
            if (reads.value_of)(name) {
                self.parts();
                let mut next = start;
                while let Some(rest) = written.get(next..end).filter(|rest| !rest.is_empty()) {
                    next += self.takes(rest, at + next, true);
                }
                self.parts();
            }
            // Past the mark that ends it.
            from = (end + 1).min(written.len());
            if !written.is_char_boundary(from) {
                break;
            }
        }
    }

    /// `source`, which this was read from, with each of the places `gone` of the text said by
    /// `with`, which needs no markup.
    pub(super) fn without(&self, source: &str, gone: &[Range<usize>], with: &str) -> String {
        let mut out = String::with_capacity(source.len());
        let mut kept = 0;
        for place in gone {
            let first = self.from.partition_point(|(at, _)| *at < place.start);
            let written = self.from.get(first..).unwrap_or_default().iter();
            let written = written.take_while(|(at, _)| *at < place.end);
            for (nth, (_, from)) in written.enumerate() {
                out.push_str(source.get(kept..from.start).unwrap_or_default());
                if nth == 0 {
                    out.push_str(with);
                }
                kept = from.end;
            }
        }
        out.push_str(source.get(kept..).unwrap_or_default());
        out
    }
}

/// The character that `rest` begins with where it is one by its number or its name, and how
/// long that is.
fn character(rest: &str) -> Option<(char, usize)> {
    let named = rest.strip_prefix('&')?;
    let end = named.bytes().take(MOST_OF_A_NAME).position(|c| c == b';')?;
    let name = named.get(..end)?;
    let c = match name.strip_prefix('#') {
        Some(number) => {
            let number = match number.strip_prefix(['x', 'X']) {
                Some(number) => u32::from_str_radix(number, 16),
                None => number.parse(),
            };
            char::from_u32(number.ok()?)?
        }
        None => tinker_pdf_xml::xhtml_entity(name)?,
    };
    Some((c, end + 2))
}

/// One thing between pointed brackets.
struct Tag<'a> {
    kind: TagKind<'a>,
    part: Part,
    /// Where it says something: its attributes, where it is of an element.
    said: Range<usize>,
    length: usize,
}

enum TagKind<'a> {
    Comment,
    /// Text that is written as it is.
    Data,
    /// Of an element, by its name.
    Element(&'a str),
    Other,
}

/// Which part of an element a tag is.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Opens,
    Closes,
    /// All of one that has nothing in it.
    Whole,
}

impl<'a> Tag<'a> {
    /// What `rest` begins with, which is a pointed bracket. One that is not closed goes on to
    /// the end; one that no name comes after is text.
    fn read(rest: &'a str) -> Option<Tag<'a>> {
        let between = |kind: TagKind<'a>, from: usize, end: &str| {
            let to = rest.get(from..).and_then(|rest| rest.find(end));
            let to = to.map_or(rest.len(), |to| from + to);
            Tag {
                kind,
                part: Part::Whole,
                said: from..to,
                length: (to + end.len()).min(rest.len()),
            }
        };
        if rest.starts_with("<!--") {
            return Some(between(TagKind::Comment, 4, "-->"));
        }
        if rest.starts_with("<![CDATA[") {
            return Some(between(TagKind::Data, 9, "]]>"));
        }
        if rest.starts_with("<?") {
            return Some(between(TagKind::Other, 2, "?>"));
        }
        if rest.starts_with("<!") {
            return Some(between(TagKind::Other, 2, ">"));
        }
        let closes = rest.starts_with("</");
        let from = if closes { 2 } else { 1 };
        let after = rest.get(from..)?;
        let name = after.split(|c| !is_of_a_name(c)).next()?;
        if !name.starts_with(char::is_alphabetic) {
            return None;
        }
        // A bracket in the value of an attribute is none.
        let mut quote = None;
        let end = after.char_indices().find(|(_, c)| match quote {
            Some(open) => {
                if *c == open {
                    quote = None;
                }
                false
            }
            None => {
                if matches!(c, '"' | '\'') {
                    quote = Some(*c);
                }
                *c == '>'
            }
        });
        let end = end.map_or(rest.len(), |(end, _)| from + end);
        let said = from + name.len()..end;
        let is_whole = rest
            .get(said.clone())
            .is_some_and(|said| said.ends_with('/'));
        Some(Tag {
            kind: TagKind::Element(name),
            part: match (closes, is_whole) {
                (true, _) => Part::Closes,
                (false, true) => Part::Whole,
                (false, false) => Part::Opens,
            },
            said,
            length: (end + 1).min(rest.len()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is said is the character data and no more, a word of which goes on over the
    /// elements that are a part of a line; and what stands for a place of it stands where that
    /// was written, in as many pieces.
    #[test]
    fn what_markup_says_is_found_where_it_is_written() {
        for (source, says, word, without) in [
            (
                "<p>one <b>two</b></p><p>three</p>",
                " one two three ",
                "two",
                "<p>one <b>-</b></p><p>three</p>",
            ),
            ("<p>Qu<i>il</i>l</p>", " Quill ", "Quill", "<p>-<i></i></p>"),
            (
                "Zo&#xEB; &amp; Qui&#108;l",
                "Zo\u{eb} & Quill",
                "Quill",
                "Zo&#xEB; &amp; -",
            ),
            ("Zo&#235; there", "Zo\u{eb} there", "Zo\u{eb}", "- there"),
            (
                "<x a='>Quill'>one</x>",
                " one ",
                "one",
                "<x a='>Quill'>-</x>",
            ),
            ("a<!-- Quill -->b", "a  Quill b", "Quill", "a<!-- - -->b"),
            (
                "<![CDATA[a < Quill]]>",
                "a < Quill",
                "Quill",
                "<![CDATA[a < -]]>",
            ),
            (
                "<?xml version='1.0'?><!DOCTYPE p>one",
                "one",
                "one",
                "<?xml version='1.0'?><!DOCTYPE p>-",
            ),
            (
                "1 < 2 &nosuch; Quill",
                "1 < 2 &nosuch; Quill",
                "Quill",
                "1 < 2 &nosuch; -",
            ),
            ("<p", " ", " ", "<p"),
            ("", "", "", ""),
        ] {
            let markup = Markup::read(source, RICH_TEXT);
            assert_eq!(markup.text, says, "of {source}");
            let at = markup.text.find(word).expect("the word");
            let gone = at..at + word.len();
            let gone = std::slice::from_ref(&gone);
            assert_eq!(markup.without(source, gone, "-"), without, "of {source}");
        }
    }

    /// Of metadata that is said which tells of the document, and not what a program goes by;
    /// of formatted text what a viewer shows and where a link in it leads; of a file whatever it
    /// has, and once more with a word in one piece that an office program has in several.
    #[test]
    fn what_there_is_to_read_depends_on_what_it_is_of() {
        let says = |source: &str, reads: Reads| Markup::read(source, reads).text;
        let packet = "<rdf:li xmlns:our='http://example.com/' our:client='Zo&#235; Quill' \
                      xmpMM:DocumentID='uuid:9'><dc:title>On <b>Quill</b></dc:title>\
                      <xmp:CreateDate>2026-01-01</xmp:CreateDate></rdf:li>";
        assert_eq!(says(packet, PACKET), " Zo\u{eb} Quill On Quill ");
        let all = says(packet, ANYTHING);
        for said in [
            "http://example.com/",
            "Zo\u{eb} Quill",
            "uuid:9",
            "2026-01-01",
        ] {
            assert!(all.contains(said), "{said} in {all}");
        }
        let note = "<body><style>Quill {}</style><a href='quill.html'>One</a></body>";
        assert_eq!(says(note, RICH_TEXT), " quill.html One ");
        let letter = "<w:r><w:t>Of Qui</w:t></w:r><w:r><w:t>ll</w:t></w:r>";
        assert_eq!(says(letter, CLOSED_UP), "Of Quill");
        assert_eq!(says(letter, ANYTHING), " Of Qui ll ");
    }

    /// A property that a document has of its own is called by its key, with what no name has in
    /// XML written by its number, wherever a tag has it; and one that a standard has by none.
    #[test]
    fn a_property_is_called_by_its_key() {
        let packet = "<rdf:Description pdfx:Of\u{2182}0020Quill='one' pdfx:GTS_PDFX='two'>\
                      <pdfx:Quill>pdfx:Quill</pdfx:Quill></rdf:Description>";
        let mut asked = Vec::new();
        let left = with_names(packet, &mut |key| {
            asked.push(key.to_owned());
            key.contains("Quill").then(|| key.replace("Quill", "a 9"))
        });
        assert_eq!(asked, ["Of Quill", "Quill"]);
        assert_eq!(
            left.as_deref(),
            Some(
                "<rdf:Description pdfx:Of\u{2182}0020a\u{2182}00209='one' pdfx:GTS_PDFX='two'>\
                 <pdfx:a\u{2182}00209>pdfx:Quill</pdfx:a\u{2182}00209></rdf:Description>"
            )
        );
        assert_eq!(with_names(packet, &mut |_| None), None);
        for key in ["Of Quill", "a:b", "\u{2182}", "\u{2182}zz", "Zo\u{eb}", ""] {
            assert_eq!(key_of(&name_of(key)), key);
        }
    }
}
