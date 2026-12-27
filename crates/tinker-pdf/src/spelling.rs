//! Spell checking of what people type into a document: the values of the fields of its form,
//! and its comments.
//!
//! Feature documentation: `docs/features/forms.md`, *Spell checking*.
//!
//! Which words there are is for the host to say, by a [`Dictionary`] of its own: there is no
//! list of words here. What is here is where the words of a text are, which of them a
//! dictionary can be asked for, and in which other spellings it may have one that it does not
//! know as it stands.
//!
//! ```
//! use std::collections::HashSet;
//! use tinker_pdf::spelling;
//!
//! let known = HashSet::from(["the", "meeting", "is", "on", "Friday"]);
//! let text = "The meetting is on FRIDAY.";
//! let wrong = spelling::misspelled(text, None, &known);
//! assert_eq!(wrong, [4..12]);
//! ```
//!
//! [`of`] checks a document, and [`over`] one that is being edited, with what was typed since:
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
//! # let bytes = std::fs::read(file)?;
//! # let checker = |word: &str, _: &str| ["meeting", "on"].contains(&word);
//! use tinker_pdf::{spelling, Document};
//!
//! let mut editor = Document::open(bytes)?.editor();
//! editor.fill_field("notes", "Meetting on Friday")?;
//! let dictionary = |word: &str, language: Option<&str>| checker(word, language.unwrap_or("en"));
//! let mut wrong = Vec::new();
//! for text in spelling::over(&editor, &dictionary).texts {
//!     wrong.extend(text.words.iter().map(|word| text.text[word.clone()].to_string()));
//! }
//! assert_eq!(wrong, ["Meetting", "Friday"]);
//! # Ok(())
//! # }
//! ```

use std::borrow::Borrow;
use std::collections::HashSet;
use std::hash::{BuildHasher, Hash};
use std::ops::Range;

use tinker_pdf_content::{is_word, word_boundaries};
use tinker_pdf_cos::form::{fields_in, flags, Field, FieldKind, FieldValue, ScriptBudget};
use tinker_pdf_cos::resolve::text_stream;
use tinker_pdf_cos::{decode_text_string, Dict, DocumentEditor, ObjRef, Object, Resolve};
use tinker_pdf_shape::unicode::{
    canonical_composite, default_ignorable, hangul_composition, letter_case, mark_category,
    LetterCase,
};
use tinker_pdf_unicode::unicode::{line_break_class, Class};

use crate::annotations::bytes_of;
use crate::document_search::AnnotationText;
use crate::review::{self, Review};
use crate::{rich_words, Annotation, Document, Page, RichText};

/// Who knows which words there are.
///
/// A set of words does, of one language; and so does a closure that takes what
/// [`Dictionary::knows`] is asked.
///
/// A list of words for each of two languages, one of them of a single word that is spelled apart:
///
/// ```
/// # use tinker_pdf::spelling::{self, Dictionary};
/// struct Words;
///
/// impl Dictionary for Words {
///     fn knows(&self, word: &str, language: Option<&str>) -> bool {
///         match language {
///             Some("en-GB") => ["the", "colour"].contains(&word),
///             _ => ["the", "color"].contains(&word),
///         }
///     }
/// }
///
/// assert_eq!(spelling::misspelled("The colour", None, &Words), [4..10]);
/// assert_eq!(spelling::misspelled("The colour", Some("en-GB"), &Words), []);
/// ```
pub trait Dictionary {
    /// Whether `word` is a word of `language`, spelled as it is there. The language is the tag
    /// (BCP 47) that the document has for the text that the word is in, `None` where it says
    /// nothing of it (14.9.2).
    ///
    /// A word is asked for as the text has it, and is right if it is known so. If it is not, it
    /// is asked for as it may be in a list of words ([`misspelled`]).
    fn knows(&self, word: &str, language: Option<&str>) -> bool;
}

impl<K: Fn(&str, Option<&str>) -> bool> Dictionary for K {
    fn knows(&self, word: &str, language: Option<&str>) -> bool {
        self(word, language)
    }
}

impl<W: Borrow<str> + Eq + Hash, S: BuildHasher> Dictionary for HashSet<W, S> {
    fn knows(&self, word: &str, _: Option<&str>) -> bool {
        self.contains(word)
    }
}

/// What a dictionary does not know of the words of a document.
///
/// ```
/// # use std::collections::HashSet;
/// # use tinker_pdf::spelling::{self, Spelling};
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for said in ["Check this.", "Chekc that."] {
/// #     annotate::add(&mut editor, 0, &Annotation::text((20.0, 20.0, 40.0, 40.0), said))?;
/// # }
/// # let document = Document::open(editor.save(&Default::default()))?;
/// // One of two comments has a word that is none, and all of them were looked at.
/// let known = HashSet::from(["check", "this", "that"]);
/// let Spelling { texts, unread, .. } = spelling::of(&document, &known);
/// assert_eq!((texts.len(), unread), (1, None));
/// assert_eq!(texts[0].text, "Chekc that.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Spelling {
    /// The texts that have such words: the values of fields, in the order that
    /// [`Document::form_fields`] has those, and then what comments say, in the order that
    /// [`review::of`] has them.
    pub texts: Vec<Misspelled>,
    /// The first page whose comments are not checked, where those of a document say more than
    /// is read at once: neither its comments nor those of any page after it are here.
    /// [`of_page`] checks them page by page.
    ///
    /// What is read at once is what [`Review::unread`] says, and [`crate::MAX_ANNOTATION_BYTES`] of
    /// the rich texts that are streams.
    pub unread: Option<u32>,
}

/// A text of a document with words in it that the dictionary does not know.
///
/// ```
/// # use std::collections::HashSet;
/// # use tinker_pdf::spelling::{self, Misspelled};
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # annotate::add(&mut editor, 0, &Annotation::text((20.0, 20.0, 40.0, 40.0), "Chekc that."))?;
/// // What an editor draws a wavy line under, and what it puts there when it is told to.
/// let known = HashSet::from(["that"]);
/// let Misspelled { mut text, words, .. } = spelling::over(&editor, &known).texts.remove(0);
/// assert_eq!(&text[words[0].clone()], "Chekc");
/// text.replace_range(words[0].clone(), "Check");
/// assert_eq!(text, "Check that.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Misspelled {
    /// Where the text is.
    pub place: Place,
    /// The text.
    pub text: String,
    /// The words, by their bytes in the text and in its order.
    pub words: Vec<Range<usize>>,
}

/// Where a text is that is checked.
///
/// ```
/// # use std::collections::HashSet;
/// # use tinker_pdf::spelling::{self, Place};
/// # use tinker_pdf::{annotate, Annotation, Document};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let mut editor = Document::open(std::fs::read(file)?)?.editor();
/// # editor.fill_field("notes", "Tomorow")?;
/// # annotate::add(&mut editor, 0, &Annotation::text((20.0, 20.0, 40.0, 40.0), "Tuseday"))?;
/// // Where somebody is taken who wants to see each word.
/// let known: HashSet<&str> = HashSet::new();
/// let places = spelling::over(&editor, &known).texts.into_iter().map(|text| match text.place {
///     Place::Field { name, .. } => format!("field {name}"),
///     Place::Comment { page, .. } => format!("comment on page {}", page + 1),
///     _ => "elsewhere".to_string(),
/// });
/// assert_eq!(places.collect::<Vec<_>>(), ["field notes", "comment on page 1"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Place {
    /// It is the value of a form's field.
    Field {
        /// The field's fully qualified name.
        name: String,
        /// The widget annotations that draw it.
        widgets: Vec<ObjRef>,
    },
    /// It is what a comment says.
    Comment {
        /// The page that the comment is on, counted from zero.
        page: u32,
        /// Which of the page's annotations it is, counted as [`review::Comment::index`] is.
        index: usize,
        /// Which of its strings: its [`AnnotationText::Contents`], or the characters of its
        /// [`AnnotationText::RichText`], with a line feed after each paragraph.
        text: AnnotationText,
    },
}

/// Checks what is typed into `document`: the value of each text field, and of each combo box
/// whose text is typed ([`flags::EDIT`]) and is none of its options; and the `/Contents` and
/// the rich text of each comment ([`review::of`]).
///
/// What is no text to check is passed over: a password, the path of a file, and the value of a
/// field that says that it is not to be checked ([`flags::DO_NOT_SPELL_CHECK`]); and what a
/// subordinate of a group has for words of its own, whose comment says those of its primary.
///
/// ```
/// # use std::collections::HashSet;
/// # use tinker_pdf::{annotate, spelling, Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.set_language("en");
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # annotate::add(&mut editor, 0, &Annotation::text((20.0, 20.0, 40.0, 40.0), "Chekc that."))?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// // The document says that it is in English, and that is what a dictionary is asked in.
/// let english = |word: &str, language: Option<&str>| {
///     language == Some("en") && ["check", "that"].contains(&word)
/// };
/// let wrong = spelling::of(&document, &english).texts;
/// assert_eq!(wrong.iter().map(|text| text.words.len()).sum::<usize>(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn of(document: &Document, dictionary: &dyn Dictionary) -> Spelling {
    let doc = document.cos();
    let fields = in_fields(doc, dictionary);
    in_comments(doc, fields, review::of(document), dictionary)
}

/// Checks the document that `editor` has, as it has it now ([`of`]).
///
/// ```
/// # use std::collections::HashSet;
/// # use tinker_pdf::{spelling, Document};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let document = Document::open(std::fs::read(file)?)?;
/// let known = HashSet::from(["by", "post"]);
/// let mut editor = document.editor();
/// editor.fill_field("notes", "By psot")?;
/// assert_eq!(spelling::over(&editor, &known).texts.len(), 1);
/// editor.fill_field("notes", "By post")?;
/// assert!(spelling::over(&editor, &known).texts.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn over(editor: &DocumentEditor, dictionary: &dyn Dictionary) -> Spelling {
    let fields = in_fields(editor, dictionary);
    in_comments(editor, fields, review::over(editor), dictionary)
}

/// Checks the comments of one page, as [`of`] does all of them.
///
/// ```
/// # use std::collections::HashSet;
/// # use tinker_pdf::{annotate, spelling, Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # annotate::add(&mut editor, 1, &Annotation::text((20.0, 20.0, 40.0, 40.0), "Chekc that."))?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// let known = HashSet::from(["that"]);
/// let wrong = |page: &tinker_pdf::Page| spelling::of_page(page, &known).texts.len();
/// assert_eq!(document.pages().iter().map(wrong).collect::<Vec<_>>(), [0, 1]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn of_page(page: &Page, dictionary: &dyn Dictionary) -> Spelling {
    in_comments(&*page.doc, Vec::new(), review::of_page(page), dictionary)
}

/// Checks the comments of page `page` as `editor` has it, or is `None` where there is no such
/// page.
///
/// ```
/// # use std::collections::HashSet;
/// # use tinker_pdf::{annotate, spelling, Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let known = HashSet::from(["that"]);
/// annotate::add(&mut editor, 0, &Annotation::text((20.0, 20.0, 40.0, 40.0), "Chekc that."))?;
/// let checked = spelling::over_page(&editor, 0, &known).ok_or("no page")?;
/// assert_eq!(checked.texts.len(), 1);
/// assert!(spelling::over_page(&editor, 1, &known).is_none());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn over_page(
    editor: &DocumentEditor,
    page: u32,
    dictionary: &dyn Dictionary,
) -> Option<Spelling> {
    let review = review::over_page(editor, page)?;
    Some(in_comments(editor, Vec::new(), review, dictionary))
}

/// The language that the document has for a text that has none itself.
fn document_language(doc: &dyn Resolve) -> Option<String> {
    let catalog = doc.catalog()?;
    language_of(doc, &catalog)
}

/// Adds to `texts` what of the comments of `review` is misspelled.
fn in_comments(
    doc: &dyn Resolve,
    texts: Vec<Misspelled>,
    review: Review,
    dictionary: &dyn Dictionary,
) -> Spelling {
    in_comments_within(doc, texts, review, dictionary, bytes_of(doc))
}

/// [`in_comments`], where the rich texts that are streams take no more than `budget` bytes.
fn in_comments_within(
    doc: &dyn Resolve,
    texts: Vec<Misspelled>,
    review: Review,
    dictionary: &dyn Dictionary,
    mut budget: usize,
) -> Spelling {
    let own = document_language(doc);
    let limits = &crate::limits::of(doc.document()).xml;
    let mut spelling = Spelling {
        texts,
        unread: review.unread,
    };
    // How many of the texts are of the pages before the one that `at` is.
    let (mut at, mut before) = (None, 0);
    for comment in review.comments {
        if at.replace(comment.page) != Some(comment.page) {
            before = spelling.texts.len();
        }
        let Annotation {
            contents,
            rich_text: rich,
            language,
            ..
        } = comment.annotation;
        let markup = match rich {
            Some(RichText::Text(markup)) => markup,
            Some(RichText::Stream(stream)) => {
                let bytes = text_stream(doc, stream).unwrap_or_default();
                let Some(left) = budget.checked_sub(bytes.len()) else {
                    // A page is checked whole or not at all, as it is read.
                    spelling.texts.truncate(before);
                    spelling.unread = Some(comment.page);
                    break;
                };
                budget = left;
                decode_text_string(&bytes)
            }
            None => String::new(),
        };
        for (of, text) in [
            (AnnotationText::Contents, contents.unwrap_or_default()),
            (AnnotationText::RichText, rich_words::words(&markup, limits)),
        ] {
            let words = misspelled(&text, language.as_deref().or(own.as_deref()), dictionary);
            if !words.is_empty() {
                let place = Place::Comment {
                    page: comment.page,
                    index: comment.index,
                    text: of,
                };
                spelling.texts.push(Misspelled { place, text, words });
            }
        }
    }
    spelling
}

/// What of the values of the fields is misspelled.
fn in_fields(doc: &dyn Resolve, dictionary: &dyn Dictionary) -> Vec<Misspelled> {
    let mut texts = Vec::new();
    let own = document_language(doc);
    for field in fields_in(doc, &mut ScriptBudget::new()) {
        let Some(value) = typed(&field) else {
            continue;
        };
        let mut widgets = field.widgets.iter();
        let stated = widgets.find_map(|widget| {
            let widget = doc.resolve(&Object::Ref(*widget));
            language_of(doc, widget.as_dict()?)
        });
        let words = misspelled(value, stated.as_deref().or(own.as_deref()), dictionary);
        if !words.is_empty() {
            texts.push(Misspelled {
                text: value.to_owned(),
                words,
                place: Place::Field {
                    name: field.name,
                    widgets: field.widgets,
                },
            });
        }
    }
    texts
}

/// The language that a dictionary states of the text in it, its `/Lang` (14.9.2).
fn language_of(doc: &dyn Resolve, dict: &Dict) -> Option<String> {
    let tag = doc.resolve_key(dict, doc.intern(b"Lang"));
    Some(decode_text_string(&tag.as_string()?.bytes)).filter(|tag| !tag.is_empty())
}

/// The value of `field`, where it is typed by people and is to be checked.
fn typed(field: &Field) -> Option<&str> {
    let FieldValue::Text(value) = &field.value else {
        return None;
    };
    let has = |flag| field.flags & flag != 0;
    let is_typed = match field.kind {
        FieldKind::Text => !has(flags::PASSWORD) && !has(flags::FILE_SELECT),
        FieldKind::ComboBox => has(flags::EDIT) && field.selected.is_empty(),
        _ => false,
    };
    (is_typed && !has(flags::DO_NOT_SPELL_CHECK)).then_some(value)
}

/// The words of `text`, which is in `language`, that `dictionary` does not know, by their
/// bytes and in their order: of a text as it is typed, for one.
///
/// A word is what the default word boundaries of Unicode make one (UAX #29), with a letter in
/// it. These are none that a dictionary is asked for: one with a digit in it; what is in the
/// address of a page, of a mailbox or of a file; and text of a script that has no space between
/// its words, such as Chinese, Japanese, Thai or Khmer, where only a dictionary tells where one
/// ends.
///
/// One that the dictionary does not know as it stands is right all the same if it knows any of
/// these:
///
/// - the word in small letters, where only its first letter is a capital or all of them are,
///   and, for the latter, with a capital first;
/// - the word without the characters that nothing is drawn for, such as a soft hyphen, and with
///   the apostrophe and the hyphen of a typewriter for any others;
/// - that, with each letter and what is on it as one character, where there is one, and with
///   the letters of a syllable of Hangul as it;
/// - the word and the full stop after it, as an abbreviation has it;
/// - each part of one that has a full stop, a colon or a low line inside it, of which only the
///   parts that are not known are misspelled then;
/// - all of the words that hyphens join, as one.
///
/// Where the text says the language of what follows, as a text string of a PDF can
/// (7.9.2.2), that is the one that the dictionary is asked in.
#[must_use]
pub fn misspelled(
    text: &str,
    language: Option<&str>,
    dictionary: &dyn Dictionary,
) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for (part, said) in by_language(text) {
        let language = said.as_deref().or(language);
        let mut start = part.start;
        let part = text.get(part).unwrap_or_default();
        // No rule of UAX #29 looks past white space.
        for run in part.split_inclusive(char::is_whitespace) {
            let checked = Run {
                text: run.trim_end(),
                language,
                dictionary,
            };
            let words = checked.misspelled().into_iter();
            found.extend(words.map(|word| start + word.start..start + word.end));
            start += run.len();
        }
    }
    found
}

/// The parts of `text` that are each in one language, by their bytes, and the language where
/// the text says it, by an escape before the part (7.9.2.2): `U+001B`, two letters for a
/// language and maybe two for a country, and `U+001B` again. The escapes are in no part.
fn by_language(text: &str) -> Vec<(Range<usize>, Option<String>)> {
    const ESCAPE: char = '\u{1B}';
    let after = |at: usize| text.get(at..).unwrap_or_default();
    let is_tag = |tag: &&str| {
        matches!(tag.len(), 2 | 4) && tag.bytes().all(|byte| byte.is_ascii_alphabetic())
    };
    let mut parts = Vec::new();
    let mut said = None;
    let (mut start, mut from) = (0, 0);
    while let Some(open) = after(from).find(ESCAPE).map(|at| from + at) {
        let inside = open + ESCAPE.len_utf8();
        let tag = after(inside).split_once(ESCAPE).map(|(tag, _)| tag);
        from = inside;
        if let Some(tag) = tag.filter(is_tag) {
            let (language, country) = tag.split_at(2);
            let tag = match country {
                "" => language.to_owned(),
                _ => format!("{language}-{country}"),
            };
            parts.push((start..open, said.replace(tag)));
            start = inside + language.len() + country.len() + ESCAPE.len_utf8();
            from = start;
        }
    }
    parts.push((start..text.len(), said));
    parts
}

/// Some text without white space.
struct Run<'a> {
    text: &'a str,
    language: Option<&'a str>,
    dictionary: &'a dyn Dictionary,
}

impl Run<'_> {
    fn misspelled(&self) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        if is_address(self.text) {
            return found;
        }
        let bounds = word_boundaries(self.text);
        let segments = bounds.iter().zip(bounds.iter().skip(1));
        let segments: Vec<Range<usize>> = segments.map(|(start, end)| *start..*end).collect();
        let mut at = 0;
        while let Some(first) = segments.get(at) {
            at += 1;
            if !is_word(self.at(first)) {
                continue;
            }
            // The words that hyphens join to it.
            let mut joined = first.clone();
            let mut unknown = self.unknown(first);
            while let Some([hyphen, word]) = segments.get(at..at + 2) {
                if !matches!(self.at(hyphen), "-" | "\u{2010}" | "\u{2011}")
                    || !is_word(self.at(word))
                {
                    break;
                }
                joined.end = word.end;
                unknown.extend(self.unknown(word));
                at += 2;
            }
            if !unknown.is_empty() && (joined == *first || !self.knows(&joined)) {
                found.extend(unknown);
            }
        }
        found
    }

    fn at(&self, word: &Range<usize>) -> &str {
        self.text.get(word.clone()).unwrap_or_default()
    }

    /// What of the word at `at` is not known: all of it, or some of the parts it has.
    fn unknown(&self, at: &Range<usize>) -> Vec<Range<usize>> {
        let mut unknown = Vec::new();
        let word = self.at(at);
        if !is_asked_for(word) || self.knows(at) {
            return unknown;
        }
        let mut start = at.start;
        for part in word.split(['.', ':', '_']) {
            let there = start..start + part.len();
            start = there.end + 1;
            let is_whole = there == *at;
            if is_whole || (is_asked_for(part) && !self.knows(&there)) {
                unknown.push(there);
            }
        }
        unknown
    }

    /// Whether the dictionary knows the word at `at`, in any of its spellings.
    fn knows(&self, at: &Range<usize>) -> bool {
        let asked = |word: &str| self.dictionary.knows(word, self.language);
        let word = self.at(at);
        if asked(word) {
            return true;
        }
        let drawn = word.chars().filter(|c| !default_ignorable(*c));
        let typed: String = drawn
            .map(|c| match c {
                '\u{2019}' | '\u{2BC}' => '\'',
                '\u{2010}' | '\u{2011}' => '-',
                c => c,
            })
            .collect();
        let composed = Some(composed(&typed)).filter(|composed| *composed != typed);
        let mut others = in_other_cases(word, self.language);
        for other in std::iter::once(typed).chain(composed) {
            if other != word {
                others.extend(in_other_cases(&other, self.language));
                others.push(other);
            }
        }
        if others.iter().any(|other| asked(other)) {
            return true;
        }
        let rest = self.text.get(at.end..).unwrap_or_default();
        others.push(word.to_owned());
        rest.starts_with('.') && others.iter().any(|word| asked(&format!("{word}.")))
    }
}

/// How `word`, which is one of `language`, is written where it begins no sentence and is in no
/// heading: in small letters, where only its first letter is a capital; and where all of them
/// are, in small letters or with a capital first.
fn in_other_cases(word: &str, language: Option<&str>) -> Vec<String> {
    let is_capital = |c: char| c.is_uppercase() || letter_case(c) == Some(LetterCase::Lt);
    let mut letters = word.chars().filter(|c| c.is_alphabetic());
    if !letters.next().is_some_and(is_capital) {
        return Vec::new();
    }
    // Turkish and Azeri have an `i` with a dot and one without, each with a capital of its own
    // (Unicode's `SpecialCasing.txt`).
    let primary = language.and_then(|tag| tag.split('-').next());
    let is = |of: &str| primary.is_some_and(|tag| tag.eq_ignore_ascii_case(of));
    let small = |text: &str| match is("tr") || is("az") {
        true => text
            .replace('I', "\u{131}")
            .replace('\u{130}', "i")
            .to_lowercase(),
        false => text.to_lowercase(),
    };
    let has_capitals = letters.clone().any(is_capital);
    match (has_capitals, letters.any(char::is_lowercase)) {
        (true, true) => Vec::new(),
        (true, false) => {
            let mut rest = word.chars();
            let first: String = rest.next().into_iter().collect();
            vec![small(word), first + &small(rest.as_str())]
        }
        (false, _) => vec![small(word)],
    }
}

/// `word` with each letter and the marks on it as the one character that they are, where there
/// is one, and with the letters of each syllable of Hangul as it.
fn composed(word: &str) -> String {
    let is_mark = |c| mark_category(c).is_some();
    let mut out = String::with_capacity(word.len());
    let mut last: Option<char> = None;
    for c in word.chars() {
        let whole = last.and_then(|last| {
            let marked = is_mark(c) && !is_mark(last);
            let marked = marked.then(|| canonical_composite(&[last, c])).flatten();
            marked.or_else(|| hangul_composition(&[last, c]))
        });
        match whole {
            Some(_) => last = whole,
            None => out.extend(last.replace(c)),
        }
    }
    out.extend(last);
    out
}

/// Whether a dictionary may have `word`: it has a letter, no digit, and nothing of a script
/// that is written without a space between its words.
fn is_asked_for(word: &str) -> bool {
    let is_unspaced = |c| {
        use Class::{AK, AP, AS, CJ, ID, SA};
        matches!(line_break_class(c), AK | AP | AS | CJ | ID | SA)
    };
    let mut letters = word.chars().filter(|c| c.is_alphabetic());
    letters.clone().next().is_some()
        && !letters.any(is_unspaced)
        && !word.chars().any(char::is_numeric)
}

/// Whether `run`, which has no white space in it, is the address of a page, of a mailbox or of
/// a file.
fn is_address(run: &str) -> bool {
    let is_in = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut around = run.split('@').peekable();
    let mut is_mailbox = false;
    while let Some(before) = around.next() {
        let after = around.peek().and_then(|after| after.chars().next());
        is_mailbox |= is_in(before.chars().next_back()) && is_in(after);
    }
    let begins = run.trim_start_matches(|c: char| !c.is_alphanumeric());
    let of_a_page = begins
        .get(..4)
        .is_some_and(|it| it.eq_ignore_ascii_case("www."));
    is_mailbox || of_a_page || run.contains("://") || run.contains('\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The misspelled words of `text` to a dictionary of `known`.
    fn wrong<'t>(text: &'t str, known: &[&'static str]) -> Vec<&'t str> {
        let known: HashSet<&str> = known.iter().copied().collect();
        let words = misspelled(text, None, &known).into_iter();
        words.map(|word| &text[word]).collect()
    }

    #[test]
    fn a_word_is_known_in_the_spellings_that_a_list_may_have_it_in() {
        for (text, known, expected) in [
            ("", &[][..], &[][..]),
            ("the teh the", &["the"], &["teh"]),
            // A capital that a sentence or a heading gives.
            ("The THE tHe THe", &["the"], &["tHe", "THe"]),
            ("friday Friday FRIDAY", &["Friday"], &["friday"]),
            ("McDonald Mcdonald", &["McDonald"], &["Mcdonald"]),
            ("ÉTÉ Été été", &["été"], &[]),
            // The apostrophe of a typewriter, and what nothing is drawn for.
            ("don\u{2019}t don't dont", &["don't"], &["dont"]),
            ("DON\u{2019}T", &["don't"], &[]),
            ("recog\u{AD}nise Recog\u{AD}nise", &["recognise"], &[]),
            ("می\u{200C}خواهم", &["می\u{200C}خواهم"], &[]),
            // A letter with its marks after it, and one that has none that is both.
            ("a\u{308}hnlich A\u{308}HNLICH", &["\u{E4}hnlich"], &[]),
            (
                "Vie\u{323}\u{302}t Vie\u{302}\u{323}t",
                &["Vi\u{1EC7}t"],
                &[],
            ),
            ("x\u{308}y", &["xy"], &["x\u{308}y"]),
            (
                "\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}",
                &["\u{D55C}\u{AE00}"],
                &[],
            ),
            // An abbreviation has its full stop, and one that ends a sentence is its last too.
            ("Etc. etc", &["etc."], &["etc"]),
            ("e.g. E.G. eg.", &["e.g."], &["eg"]),
            ("the end.", &["the", "end"], &[]),
            // Two words that a space is missing between.
            (
                "end.The end.Teh ened.the",
                &["the", "end"],
                &["Teh", "ened"],
            ),
            ("first_name first_nmae", &["first", "name"], &["nmae"]),
            ("k:a", &["k:a"], &[]),
            // A compound, of words or as one.
            (
                "well-known well\u{2010}konwn",
                &["well", "known"],
                &["konwn"],
            ),
            ("co-operate CO\u{2011}OPERATE", &["co-operate"], &[]),
            ("co-oprate", &["co-operate", "co"], &["oprate"]),
            ("COVID-19 covd-19", &["COVID-19"], &["covd"]),
            ("re-re-re", &["re-re"], &["re", "re", "re"]),
        ] {
            assert_eq!(wrong(text, known), expected, "{text:?} by {known:?}");
        }
    }

    /// A capital has the small letter that its language has for it.
    #[test]
    fn small_letters_are_those_of_the_language() {
        let known = HashSet::from([
            "\u{131}\u{15F}\u{131}k",
            "ile",
            "\u{130}zmir",
            "\u{1C6}amija",
        ]);
        for (text, language, wrong) in [
            (
                "I\u{15E}IK \u{130}LE \u{130}ZM\u{130}R \u{130}zmir",
                Some("tr-TR"),
                0,
            ),
            (
                "I\u{15E}IK Ile I\u{307}le I\u{307}ZMI\u{307}R",
                Some("AZ"),
                1,
            ),
            ("I\u{15E}IK Ile ILE \u{1C5}amija", Some("trv"), 1),
            ("I\u{15E}IK Ile ILE \u{1C4}AMIJA", None, 1),
        ] {
            let words = misspelled(text, language, &known);
            assert_eq!(words.len(), wrong, "{text:?} {language:?} {words:?}");
        }
    }

    #[test]
    fn what_no_dictionary_has_is_not_asked_for() {
        for text in [
            "3rd A4 5mm \u{BD} 1,000 v2_Final",
            "https://example.invalid/pgae (www.example.invalid) WWW.Example.Invalid",
            "nmae@example.invalid <nmae@example.invalid>",
            "C:\\Usres\\nmae \\\\srever\\shrae",
            "!? \u{2014} \u{2026} \u{1F600} \u{263A}",
            "\u{65E5}\u{672C}\u{8A9E}\u{306E}\u{30C6}\u{30AD}\u{30B9}\u{30C8}",
            "\u{E20}\u{E32}\u{E29}\u{E32}\u{E44}\u{E17}\u{E22} \u{1797}\u{17B6}\u{179F}\u{17B6}",
            "\u{1B}fr\u{1B}",
        ] {
            let asked = |word: &str, _: Option<&str>| -> bool { panic!("{word:?} of {text:?}") };
            assert_eq!(misspelled(text, None, &asked), []);
        }
        // An `@` with nothing before it begins no address, and a colon alone ends no scheme.
        assert_eq!(wrong("@nmae nmae: nmae/nmae", &[]), ["nmae"; 4]);
    }

    /// The language is the one that the text says, or else the one that it is in.
    #[test]
    fn a_word_is_asked_for_in_the_language_of_its_text() {
        let asked = std::cell::RefCell::new(Vec::new());
        let dictionary = |word: &str, language: Option<&str>| {
            let said = format!("{word} {}", language.unwrap_or("?"));
            asked.borrow_mut().push(said);
            true
        };
        let text = "one \u{1B}de\u{1B}zwei drei\u{1B}ptBR\u{1B}quatro \u{1B}cinco\u{1B} seis";
        assert_eq!(misspelled(text, Some("en-GB"), &dictionary), []);
        assert_eq!(misspelled("sept", None, &dictionary), []);
        let expected = [
            "one en-GB",
            "zwei de",
            "drei de",
            "quatro pt-BR",
            "cinco pt-BR",
            "seis pt-BR",
            "sept ?",
        ];
        assert_eq!(*asked.borrow(), expected);
        let nothing = |_: &str, _: Option<&str>| false;
        let words = misspelled(text, None, &nothing).into_iter();
        let words: Vec<&str> = words.map(|word| &text[word]).collect();
        assert_eq!(words, ["one", "zwei", "drei", "quatro", "cinco", "seis"]);
    }

    /// The rich texts that are streams take what there is a budget for, each as often as a
    /// comment has it, and of a page that it does not do for no comment is checked.
    #[test]
    fn a_page_that_the_budget_does_not_do_for_is_not_checked() {
        let markup = "<p>teh</p>";
        let file = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Annots [5 0 R] >>\nendobj\n\
             4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Annots [5 0 R] >>\nendobj\n\
             5 0 obj\n<< /Subtype /Text /Contents (adn) /RC 6 0 R >>\nendobj\n\
             6 0 obj\n<< /Length {} >>\nstream\n{markup}\nendstream\nendobj\n\
             trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
            markup.len()
        );
        let document = Document::open(file.into_bytes()).expect("it opens");
        let nothing = |_: &str, _: Option<&str>| false;
        let one = markup.len();
        for (budget, unread, checked) in [
            (0, Some(0), &[][..]),
            (one - 1, Some(0), &[]),
            (one, Some(1), &[(0, "adn"), (0, "teh\n")]),
            (2 * one - 1, Some(1), &[(0, "adn"), (0, "teh\n")]),
            (
                2 * one,
                None,
                &[(0, "adn"), (0, "teh\n"), (1, "adn"), (1, "teh\n")],
            ),
        ] {
            let review = review::of(&document);
            let doc = document.cos();
            let spelling = in_comments_within(doc, Vec::new(), review, &nothing, budget);
            let said = spelling.texts.iter().map(|text| match text.place {
                Place::Comment { page, .. } => (page, text.text.as_str()),
                _ => panic!("{:?}", text.place),
            });
            let said: Vec<_> = said.collect();
            assert_eq!((spelling.unread, &said[..]), (unread, checked), "{budget}");
        }
    }

    /// Text of any length is gone over once: a compound of many words is asked for as one
    /// once, and not for each of them.
    #[test]
    fn a_long_text_is_gone_over_once() {
        let asked = std::cell::Cell::new(0_usize);
        let dictionary = |word: &str, _: Option<&str>| {
            asked.set(asked.get() + word.len());
            false
        };
        for joint in ["-", ".", "_", ":", "\u{1B}", "@", " "] {
            asked.set(0);
            let text = "abc".to_owned() + &(joint.to_owned() + "abc").repeat(5_000);
            let words = misspelled(&text, None, &dictionary);
            let is_address = joint == "@";
            assert_eq!(words.len(), if is_address { 0 } else { 5_001 }, "{joint:?}");
            assert!(asked.get() <= 8 * text.len(), "{joint:?}: {}", asked.get());
        }
    }
}
