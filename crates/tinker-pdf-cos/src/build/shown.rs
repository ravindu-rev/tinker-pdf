//! What the text-showing operators of content a caller wrote show (9.3.1,
//! 9.4.3): the codes each font is asked to draw, so that an embedded program
//! keeps every glyph that content draws.
//!
//! The builder records what its own text calls place as it writes them. The
//! operators a caller writes itself — [`super::PageBuilder::raw`], a form's,
//! a tiling pattern's and a colour glyph's content — are read here the way a
//! reader reads a content stream: `Tf` selects a font resource; `q` and `Q`
//! save and restore it with the rest of the graphics state (8.4.2), an
//! unmatched `Q` restoring nothing; and `Tj`, `'`, `"` and `TJ` show their
//! strings' codes in the font selected. An inline image's data is passed over
//! to its `EI` (8.9.7), by the rule this repository's interpreter reads it
//! with, so bytes inside it are never taken for operators.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::FontNumber;
use crate::lexer::{Lexer, TokenKind};
use crate::operators::inline_image_end;
use crate::warn::WarningSink;

/// Which of a content stream's text-showing operators are read, and the font
/// the stream starts in.
pub(super) enum Read<'a> {
    /// A page's content, which the builder's own calls and
    /// [`super::PageBuilder::raw`] wrote together. The builder recorded what
    /// its calls drew, so only the operators starting inside these byte
    /// ranges, the ones `raw` appended, are read; every operator still moves
    /// the font. A page starts with no font selected, and text shown before
    /// one is drawn in none.
    Page(&'a [Range<usize>]),
    /// Content a caller wrote whole: a form's, a tiling pattern's or a colour
    /// glyph's. It starts in the font it is drawn in, which is not known
    /// where it is written.
    Whole,
}

/// The font text is shown in at a point of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Current {
    /// None selected, or a name that stands for none.
    Unset,
    /// The font the stream is drawn in.
    Inherited,
    /// The font a `Tf` named, by its place among those read.
    Font(usize),
}

/// How a font's strings are read as codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Strings {
    /// A byte is a code (9.4.3): a simple font's.
    Bytes,
    /// Two bytes are a code, the high one first: those of a composite font
    /// under `/Identity-H`, whose codespace is two bytes throughout
    /// (9.7.5.2).
    Pairs,
    /// The text itself in UTF-16: those of a CJK font the document names
    /// ([`super::DocumentBuilder::cjk_font`]).
    Utf16,
}

impl Strings {
    /// Adds what `string` shows to `codes`: each code, or each character of a
    /// font whose codes are its characters'.
    fn read(self, string: &[u8], codes: &mut BTreeSet<u32>) {
        let pairs = string
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]));
        match self {
            Strings::Bytes => codes.extend(string.iter().map(|&code| u32::from(code))),
            Strings::Pairs => codes.extend(pairs.map(u32::from)),
            Strings::Utf16 => codes.extend(char::decode_utf16(pairs).flatten().map(u32::from)),
        }
    }
}

/// What a stream's text-showing operators showed.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Shown {
    /// What each font was asked to draw, as its strings are read
    /// ([`Strings`]).
    pub(super) codes: BTreeMap<FontNumber, BTreeSet<u32>>,
    /// Where text was shown in the font the stream is drawn in, the
    /// characters it is in a font of UTF-16 codes.
    pub(super) inherited: Option<BTreeSet<u32>>,
}

/// Reads `content` as [`Read`] says, `named` answering which font each
/// resource name stands for there and how its strings are read: none for a name
/// that stands for no font, in which nothing is recorded.
pub(super) fn shown(
    content: &[u8],
    read: Read<'_>,
    named: impl Fn(&[u8]) -> Option<(FontNumber, Strings)>,
) -> Shown {
    let (spans, mut current) = match read {
        Read::Page(spans) => (Some(spans), Current::Unset),
        Read::Whole => (None, Current::Inherited),
    };
    // Each font named, once, with how its strings are read and the codes shown
    // in it; and where each name's font is, so a saved state is a number
    // rather than a name.
    let mut fonts: Vec<(FontNumber, Strings, BTreeSet<u32>)> = Vec::new();
    let mut places: BTreeMap<Vec<u8>, Current> = BTreeMap::new();
    let mut inherited: Option<BTreeSet<u32>> = None;
    let mut saved: Vec<Current> = Vec::new();
    // The operands since the last operator that an operator here reads: the
    // last name, `Tf`'s font, and the strings, `TJ`'s array's or the last.
    let mut name: Option<Vec<u8>> = None;
    let mut operands: Vec<Vec<u8>> = Vec::new();
    // The first of `spans` not ending at or before the operator read.
    let mut span = 0usize;
    let mut lexer = Lexer::new(content);
    let mut sink = WarningSink::new();
    loop {
        let token = lexer.next_token(&mut sink);
        let start = usize::try_from(token.start).unwrap_or(usize::MAX);
        let end = usize::try_from(token.end).unwrap_or(usize::MAX);
        match token.kind {
            TokenKind::Eof => break,
            TokenKind::Name(read) => name = Some(read),
            TokenKind::String(read) => operands.push(read.bytes),
            TokenKind::Unknown => {
                let operator = content.get(start..end).unwrap_or_default();
                match operator {
                    b"Tf" => {
                        if let Some(name) = name.take() {
                            current = *places.entry(name).or_insert_with_key(|name| {
                                let Some((font, strings)) = named(name) else {
                                    return Current::Unset;
                                };
                                let held = fonts.iter().position(|(held, ..)| *held == font);
                                Current::Font(held.unwrap_or_else(|| {
                                    fonts.push((font, strings, BTreeSet::new()));
                                    fonts.len() - 1
                                }))
                            });
                        }
                    }
                    b"q" => saved.push(current),
                    b"Q" => {
                        if let Some(restored) = saved.pop() {
                            current = restored;
                        }
                    }
                    b"Tj" | b"'" | b"\"" | b"TJ" => {
                        let read = match spans {
                            None => true,
                            Some(spans) => {
                                while spans.get(span).is_some_and(|range| range.end <= start) {
                                    span += 1;
                                }
                                spans.get(span).is_some_and(|range| range.start <= start)
                            }
                        };
                        let shows = if operator == b"TJ" {
                            &operands[..]
                        } else {
                            operands
                                .last()
                                .map(std::slice::from_ref)
                                .unwrap_or_default()
                        };
                        let into = match current {
                            _ if !read || shows.is_empty() => None,
                            Current::Unset => None,
                            Current::Inherited => {
                                Some((Strings::Utf16, inherited.get_or_insert_default()))
                            }
                            Current::Font(at) => {
                                fonts.get_mut(at).map(|(_, read, codes)| (*read, codes))
                            }
                        };
                        if let Some((how, codes)) = into {
                            for string in shows {
                                how.read(string, codes);
                            }
                        }
                    }
                    b"BI" => {
                        let rest = content.get(end..).unwrap_or_default();
                        lexer.seek(u64::try_from(end + inline_image_end(rest)).unwrap_or(u64::MAX));
                    }
                    _ => {}
                }
                name = None;
                operands.clear();
            }
            _ => {}
        }
    }
    Shown {
        codes: crate::sort::map(
            fonts
                .into_iter()
                .filter(|(.., codes)| !codes.is_empty())
                .map(|(font, _, codes)| (font, codes)),
        ),
        inherited,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fonts of these tests: `F0`, which is `Same` too, and `F1`, a byte a
    /// code; `C0`, whose codes are two bytes; and `U0`, whose strings are
    /// UTF-16.
    fn named(name: &[u8]) -> Option<(FontNumber, Strings)> {
        match name {
            b"F0" | b"Same" => Some((10, Strings::Bytes)),
            b"F1" => Some((11, Strings::Bytes)),
            b"C0" => Some((20, Strings::Pairs)),
            b"U0" => Some((30, Strings::Utf16)),
            _ => None,
        }
    }

    /// `content` read whole.
    fn whole(content: &[u8]) -> Shown {
        shown(content, Read::Whole, named)
    }

    fn codes(pairs: &[(&[u8], &[u32])]) -> BTreeMap<FontNumber, BTreeSet<u32>> {
        let mut found: BTreeMap<FontNumber, BTreeSet<u32>> = BTreeMap::new();
        for (name, codes) in pairs {
            let (font, _) = named(name).expect("one of these tests' fonts");
            found.entry(font).or_default().extend(*codes);
        }
        found
    }

    /// **Each text-showing operator shows its strings in the font `Tf` left
    /// selected**: `Tj` and `'` their string, `"` the string after its two
    /// spacings, `TJ` every string of its array and none of its numbers; a
    /// two-byte font's strings two bytes a code, high byte first, and a font's
    /// of UTF-16 codes a character a code, one past U+FFFF its two surrogates.
    #[test]
    fn each_operator_shows_its_strings_in_the_selected_font() {
        let found = whole(
            b"BT /F0 12 Tf (AB) Tj (C) ' 1 2 (D) \" [(E) -120 (F)] TJ \
              /C0 9 Tf <00410102> Tj /U0 9 Tf <4EBAD842DF9FDF9F0041> Tj ET",
        );
        assert_eq!(
            found.codes,
            codes(&[
                (b"F0", &[65, 66, 67, 68, 69, 70]),
                (b"C0", &[0x41, 0x0102]),
                (b"U0", &[0x4EBA, 0x2_0B9F, 0x41]),
            ])
        );
        assert_eq!(found.inherited, None);
    }

    /// **`q` and `Q` save and restore the font**, and a `Q` with nothing
    /// saved restores nothing.
    #[test]
    fn the_font_is_saved_and_restored_with_the_graphics_state() {
        let found = whole(
            b"/F0 12 Tf q /F1 12 Tf (a) Tj Q (b) Tj Q (c) Tj \
              q q /C0 1 Tf Q (d) Tj Q",
        );
        assert_eq!(
            found.codes,
            codes(&[(b"F0", &[98, 99, 100]), (b"F1", &[97])])
        );
    }

    /// **Text shown before any `Tf` is in the font the content is drawn
    /// in** for content read whole, and in no font on a page.
    #[test]
    fn text_before_a_font_is_the_inherited_font_or_none() {
        let content = b"BT <4EBA0041> Tj ET";
        let found = whole(content);
        // The font it is drawn in may be any: read by a byte it is drawn
        // whole, and by a character it is the characters drawn.
        assert_eq!(found.inherited, Some([0x4EBA, 0x41].into()));
        assert!(found.codes.is_empty());
        let all = 0..content.len();
        let page = shown(content, Read::Page(std::slice::from_ref(&all)), named);
        assert_eq!(page, Shown::default(), "a page's first font is none");
        // A `Q` past everything saved leaves the font as it is.
        assert!(whole(b"q /F0 1 Tf Q Q (x) Tj").inherited.is_some());
    }

    /// **What is not an operator is not read as one**: a comment, a string
    /// spelling an operator, a name spelling one, and an inline image's data,
    /// which runs to its `EI`.
    #[test]
    fn strings_comments_names_and_inline_images_are_not_operators() {
        let found = whole(
            b"/F0 12 Tf % (no) Tj\n\
              (Tf) /Tj (yes) Tj \
              BI /W 6 /H 1 /CS /G /BPC 8 ID (G) Tj EI (after) Tj",
        );
        let shown: Vec<u32> = b"yesafter".iter().map(|&b| u32::from(b)).collect();
        assert_eq!(found.codes, codes(&[(b"F0", &shown)]));
        // The data runs to the end where no `EI` closes it.
        assert!(whole(b"/F0 1 Tf BI /W 1 ID (x) Tj").codes.is_empty());
    }

    /// **A page reads only the operators `raw` wrote**, while every operator
    /// moves the font: the builder's own `Tf` selects the font a raw `Tj`
    /// after it shows in, and the builder's own `Tj` is not read again.
    #[test]
    fn a_page_reads_only_its_raw_spans() {
        let builder = b"BT /F0 12 Tf (A) Tj ET\n".as_slice();
        let raw = b"BT (B) Tj ET".as_slice();
        let mut content = builder.to_vec();
        content.extend_from_slice(raw);
        let raw_span = builder.len()..content.len();
        let found = shown(&content, Read::Page(std::slice::from_ref(&raw_span)), named);
        assert_eq!(found.codes, codes(&[(b"F0", &[66])]));
        assert_eq!(found.inherited, None);
    }

    /// **A name operand is `Tf`'s only when it is the font's operand**: the
    /// last name before the operator, read afresh after every operator.
    #[test]
    fn a_font_is_the_name_before_tf() {
        let found = whole(b"/F0 12 Tf /Span <</MCID 0>> BDC (x) Tj EMC /F1 Tf (y) Tj");
        assert_eq!(found.codes, codes(&[(b"F0", &[120]), (b"F1", &[121])]));
        // `Tf` with no name operand selects nothing new.
        let found = whole(b"/F0 12 Tf 12 Tf (z) Tj");
        assert_eq!(found.codes, codes(&[(b"F0", &[122])]));
    }

    /// **A font is one font by whatever name it is selected**, and a name that
    /// stands for none selects none, not the font before it.
    #[test]
    fn a_font_is_the_one_its_name_stands_for() {
        let found = whole(b"/F0 12 Tf (a) Tj /Same 12 Tf (b) Tj /None 12 Tf (c) Tj");
        assert_eq!(found.codes, codes(&[(b"F0", &[97, 98])]));
        assert_eq!(found.inherited, None);
    }
}
