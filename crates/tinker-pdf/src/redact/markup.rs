//! What a string of markup says to whoever reads it, and where in it each character of that
//! is written: the rich text of a note or a field (12.7.4.4) and whatever else is XML.
//!
//! It is read as far as that asks for and not as XML: one that no reader of XML takes is
//! shown by some viewer all the same, and is to say no more than another.

use std::ops::Range;

/// The elements that no word ends with. Any other stands between two words.
const IN_A_WORD: [&str; 20] = [
    "a", "abbr", "b", "big", "cite", "code", "del", "em", "font", "i", "ins", "q", "s", "small",
    "span", "strike", "strong", "sub", "sup", "u",
];

/// How long the name of a character is at most.
const MOST_OF_A_NAME: usize = 32;

/// The words of some markup, in order.
#[derive(Debug, Default)]
pub(super) struct Markup {
    pub(super) text: String,
    /// Where each character of that is written, with where it is in the text. What stands
    /// between two words is written nowhere.
    from: Vec<(usize, Range<usize>)>,
}

impl Markup {
    pub(super) fn read(source: &str) -> Markup {
        let mut markup = Markup::default();
        let mut at = 0;
        while let Some(rest) = source.get(at..).filter(|rest| !rest.is_empty()) {
            let tag = rest.starts_with('<').then(|| Tag::read(rest)).flatten();
            let Some(tag) = tag else {
                at += markup.takes(rest, at);
                continue;
            };
            match tag.kind {
                TagKind::Comment => {
                    markup.parts();
                    markup.says(tag.within(rest), at);
                    markup.parts();
                }
                TagKind::Data => markup.says(tag.within(rest), at),
                TagKind::Element(name) => {
                    let name = name.to_ascii_lowercase();
                    if !IN_A_WORD.contains(&&name[..]) {
                        markup.parts();
                    }
                }
                TagKind::Other => {}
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

    /// Takes in what `(said, of)` says as it stands, a part of what is at `at` in the source.
    fn says(&mut self, (said, of): (&str, usize), at: usize) {
        for (from, c) in said.char_indices() {
            let from = at + of + from;
            self.from.push((self.text.len(), from..from + c.len_utf8()));
            self.text.push(c);
        }
    }

    /// Takes in the character that `rest` begins with, which is at `at` in the source, and
    /// says how long that is there.
    fn takes(&mut self, rest: &str, at: usize) -> usize {
        let (c, length) = match character(rest) {
            Some(named) => named,
            None => {
                let c = rest.chars().next().unwrap_or(' ');
                (c, c.len_utf8())
            }
        };
        self.from.push((self.text.len(), at..at + length));
        self.text.push(c);
        length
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
    /// What it says, where it is there for that.
    said: Range<usize>,
    length: usize,
}

enum TagKind<'a> {
    Comment,
    /// Text that is written as it is.
    Data,
    /// The beginning or the end of one, by its name without the prefix.
    Element(&'a str),
    Other,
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
        let from = if rest.starts_with("</") { 2 } else { 1 };
        let is_of_a_name = |c: char| c.is_alphanumeric() || matches!(c, ':' | '_' | '-' | '.');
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
        let length = end.map_or(rest.len(), |(end, _)| from + end + 1);
        let local = name.rsplit(':').next()?;
        Some(Tag {
            kind: TagKind::Element(local),
            said: 0..0,
            length,
        })
    }

    /// What it says of `rest`, which it begins, and where that is there.
    fn within(&self, rest: &'a str) -> (&'a str, usize) {
        let said = rest.get(self.said.clone());
        (said.unwrap_or_default(), self.said.start)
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
            let markup = Markup::read(source);
            assert_eq!(markup.text, says, "of {source}");
            let at = markup.text.find(word).expect("the word");
            let gone = at..at + word.len();
            let gone = std::slice::from_ref(&gone);
            assert_eq!(markup.without(source, gone, "-"), without, "of {source}");
        }
    }
}
