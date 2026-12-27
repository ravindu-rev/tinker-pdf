//! What this engine lays on the pages of a document so that it can be found
//! again: headers and footers, Bates numbers, watermarks, a printer's marks.
//!
//! Each piece is one form XObject, and the form carries the record of it: a
//! page-piece dictionary (14.5), which Table 95 gives a form as Table 30 gives
//! it a page, under this engine's own key. The page's own dictionary gets
//! none, so what it carries there for another producer stays that producer's;
//! and one that rewrites the page's content carries the form along, record and
//! all, for as long as it carries what the form draws.
//!
//! ```text
//! /LastModified (D:20260309070504Z)
//! /PieceInfo << /TinkerPDF <<
//!     /LastModified (D:20260309070504Z)
//!     /Private << /Part /Header /Set 12 0 R >>
//! >> >>
//! ```
//!
//! `/Set` is one dictionary for everything that was laid in one go, whatever
//! page it is on: its `/Kind`, and all that it takes to lay it again but the
//! programs of its fonts. `/Part` is which piece of the set this form is.
//!
//! What a set says is read back from a document anyone may have written, so
//! each entry is read as what it should be or not at all, and [`Said`] has no
//! way to fail.

use std::collections::HashMap;
use std::sync::Arc;

use tinker_pdf_cos::edit::pdf_date;
use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{
    decode_text_string, encode_text_string, parse_date, Date, Dict, DocumentEditor, ObjRef, Object,
    Resolve,
};

use crate::typeset::{BaseDirection, TextFont, TextStyle};

/// The name this engine keeps its records under (14.5).
const OWNER: &[u8] = b"TinkerPDF";

/// One form that was laid on a page.
#[derive(Clone, Debug)]
pub(crate) struct Mark {
    /// The place of the page it is on.
    pub(crate) index: u32,
    /// Which piece of its set it is.
    pub(crate) part: Vec<u8>,
    pub(crate) form: ObjRef,
    pub(crate) by: DrawnBy,
}

/// What of a page draws a form that was laid on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DrawnBy {
    /// Its content, by this name.
    Content(Vec<u8>),
    /// An annotation of its own.
    Annotation(ObjRef),
}

/// Everything that was laid in one go.
#[derive(Clone, Debug)]
pub(crate) struct Set {
    /// The dictionary that says how.
    pub(crate) made: Dict,
    /// Its pieces, in the order of the pages.
    pub(crate) marks: Vec<Mark>,
}

impl Set {
    /// The places of the pages it is on.
    pub(crate) fn pages(&self) -> Vec<u32> {
        let pages = self.marks.iter().map(|mark| mark.index);
        crate::sort::set(pages).into_iter().collect()
    }

    /// The pieces it has by now, wherever their pages have gone since it was
    /// read.
    pub(crate) fn again(&self, editor: &DocumentEditor) -> Vec<Mark> {
        let kind = self.made.get_name(editor.intern(b"Kind"));
        let kind = kind.and_then(|kind| Resolve::name_bytes(editor, kind));
        let sets = kind.map(|kind| sets(editor, &kind)).unwrap_or_default();
        let set = sets.into_iter().find(|set| set.made == self.made);
        set.map(|set| set.marks).unwrap_or_default()
    }

    /// Takes all of it off the pages, and out of the document what only it
    /// reached.
    pub(crate) fn remove(&self, editor: &mut DocumentEditor) {
        let gone = lift(editor, &self.again(editor));
        editor.delete_unreached(&gone);
    }
}

/// What a form's dictionary has that is laid as `part` of the set at `set`.
pub(crate) fn record(editor: &DocumentEditor, set: ObjRef, part: &[u8], date: Date) -> Dict {
    let mut form = Entries::new(editor);
    form.date(b"LastModified", date);
    form.within(b"PieceInfo", |pieces| {
        pieces.within(OWNER, |piece| {
            piece.date(b"LastModified", date);
            piece.within(b"Private", |private| {
                private.name(b"Part", part);
                private.put(b"Set", Object::Ref(set));
            });
        });
    });
    form.dict
}

/// Everything on the pages of `editor`'s document that was laid as `kind`, a
/// set for each time it was, in the order of the pages the first piece of
/// each is on.
pub(crate) fn sets(editor: &DocumentEditor, kind: &[u8]) -> Vec<Set> {
    let mut sets: Vec<Set> = Vec::new();
    // Each form's record: one form may be on many pages.
    let mut records: HashMap<ObjRef, Option<Record>> = HashMap::new();
    // Where in `sets` each set's object is, and what says the same: two that
    // do are one set another writer has made two of.
    let mut known: HashMap<ObjRef, Option<usize>> = HashMap::new();
    let mut alike: HashMap<Vec<u8>, usize> = HashMap::new();
    for (index, page) in (0u32..).zip(editor.page_refs()) {
        let forms = editor.page_forms(index).into_iter();
        let drawn = forms.map(|(name, form)| (DrawnBy::Content(name), form));
        let noted = annotations(editor, page).into_iter();
        let noted = noted.map(|(annotation, form)| (DrawnBy::Annotation(annotation), form));
        for (by, form) in drawn.chain(noted) {
            let record = records.entry(form);
            let Some(record) = record.or_insert_with(|| Record::of(editor, form)) else {
                continue;
            };
            let place = *known.entry(record.set).or_insert_with(|| {
                let object = Resolve::get(editor, record.set).ok()?;
                let made = object.as_dict()?;
                if made.get_name(editor.intern(b"Kind")) != Some(editor.intern(kind)) {
                    return None;
                }
                let mut says = Vec::new();
                write_object(&mut says, &object, editor.document().names_table());
                Some(*alike.entry(says).or_insert_with(|| {
                    sets.push(Set {
                        made: made.clone(),
                        marks: Vec::new(),
                    });
                    sets.len() - 1
                }))
            });
            if let Some(set) = place.and_then(|place| sets.get_mut(place)) {
                set.marks.push(Mark {
                    index,
                    part: record.part.clone(),
                    form,
                    by,
                });
            }
        }
    }
    sets
}

/// Takes `marks` off their pages: of a page at several places, off all of
/// them. Returns those pages' objects that are no longer theirs, for
/// [`DocumentEditor::delete_unreached`].
pub(crate) fn lift(editor: &mut DocumentEditor, marks: &[Mark]) -> Vec<ObjRef> {
    let mut gone = Vec::new();
    for mark in marks {
        match &mark.by {
            DrawnBy::Content(name) => {
                let taken = editor.unstamp(mark.index, name);
                gone.extend(taken.into_iter().flatten());
            }
            DrawnBy::Annotation(annotation) => {
                if without_annotation(editor, mark.index, *annotation) {
                    gone.push(*annotation);
                }
            }
        }
    }
    gone
}

/// What a form's record says.
struct Record {
    set: ObjRef,
    part: Vec<u8>,
}

impl Record {
    fn of(editor: &DocumentEditor, form: ObjRef) -> Option<Record> {
        let object = Resolve::get(editor, form).ok()?;
        let form = match object.as_ref() {
            Object::Stream(stream) => &stream.dict,
            other => other.as_dict()?,
        };
        let private = |said: &Said<'_>| {
            Some(Record {
                set: said.dict.get_ref(editor.intern(b"Set"))?,
                part: said.name(b"Part")?,
            })
        };
        let piece = |said: &Said<'_>| said.within(b"Private", private)?;
        let pieces = |said: &Said<'_>| said.within(OWNER, piece)?;
        Said::of(editor, form).within(b"PieceInfo", pieces)?
    }
}

/// The watermark annotations of `page` (12.5.6.22) and its printer's marks
/// (12.5.6.20), each with the form that is its normal appearance.
fn annotations(editor: &DocumentEditor, page: ObjRef) -> Vec<(ObjRef, ObjRef)> {
    let key = |bytes: &[u8]| editor.intern(bytes);
    let Some(Object::Dict(page)) = editor.get(page) else {
        return Vec::new();
    };
    let list = Resolve::resolve_key(editor, &page, key(b"Annots"));
    let list = list.as_array().unwrap_or_default();
    let of = |entry: &Object| {
        let annotation = entry.as_objref()?;
        let object = Resolve::get(editor, annotation).ok()?;
        let subtype = object.as_dict()?.get_name(key(b"Subtype"))?;
        let is_laid = [&b"Watermark"[..], b"PrinterMark"]
            .map(key)
            .contains(&subtype);
        let states = Resolve::resolve_key(editor, object.as_dict()?, key(b"AP"));
        let form = states.as_dict()?.get_ref(key(b"N"))?;
        is_laid.then_some((annotation, form))
    };
    list.iter().filter_map(of).collect()
}

/// Takes `annotation` out of the `/Annots` of the page at `index`, which goes
/// with its last.
fn without_annotation(editor: &mut DocumentEditor, index: u32, annotation: ObjRef) -> bool {
    let key = editor.intern(b"Annots");
    let Some(page) = editor.page_ref(index) else {
        return false;
    };
    let Some(Object::Dict(dict)) = editor.get(page) else {
        return false;
    };
    let list = Resolve::resolve_key(editor, &dict, key);
    let list = list.as_array().unwrap_or_default();
    let mut left = list.to_vec();
    left.retain(|entry| entry.as_objref() != Some(annotation));
    if left.len() == list.len() {
        return false;
    }
    let mut kept = Dict::new();
    for (name, value) in dict.iter() {
        if *name != key {
            kept.insert(*name, value.clone());
        } else if !left.is_empty() {
            kept.insert(key, Object::Array(left.clone()));
        }
    }
    editor.put(page, Object::Dict(kept));
    true
}

/// A dictionary being made, an entry at a time.
pub(crate) struct Entries<'a> {
    editor: &'a DocumentEditor,
    pub(crate) dict: Dict,
}

impl<'a> Entries<'a> {
    pub(crate) fn new(editor: &'a DocumentEditor) -> Entries<'a> {
        Entries {
            editor,
            dict: Dict::new(),
        }
    }

    pub(crate) fn put(&mut self, key: &[u8], value: Object) {
        self.dict.insert(self.editor.intern(key), value);
    }

    /// A dictionary in this one.
    pub(crate) fn within(&mut self, key: &[u8], fill: impl FnOnce(&mut Entries<'_>)) {
        let mut entries = Entries::new(self.editor);
        fill(&mut entries);
        self.put(key, Object::Dict(entries.dict));
    }

    pub(crate) fn name(&mut self, key: &[u8], name: &[u8]) {
        self.put(key, Object::Name(self.editor.intern(name)));
    }

    pub(crate) fn text(&mut self, key: &[u8], text: &str) {
        self.put(key, Object::String(encode_text_string(text, (1, 7))));
    }

    pub(crate) fn texts<'t>(&mut self, key: &[u8], texts: impl IntoIterator<Item = &'t str>) {
        let texts = texts.into_iter();
        let texts = texts.map(|text| Object::String(encode_text_string(text, (1, 7))));
        self.put(key, Object::Array(texts.collect()));
    }

    pub(crate) fn numbers(&mut self, key: &[u8], numbers: &[f64]) {
        let numbers = numbers.iter().map(|number| Object::Real(*number));
        self.put(key, Object::Array(numbers.collect()));
    }

    /// `date` with each field in the range a date has digits for (7.9.4), which is what
    /// [`parse_date`] makes of one that is not.
    pub(crate) fn date(&mut self, key: &[u8], date: Date) {
        const LAST_OFFSET: i32 = 24 * 60 - 1;
        let zone = date.utc_offset_minutes;
        let date = Date {
            year: date.year.clamp(0, 9999),
            month: date.month.clamp(1, 12),
            day: date.day.clamp(1, 31),
            hour: date.hour.min(23),
            minute: date.minute.min(59),
            second: date.second.min(59),
            utc_offset_minutes: zone.map(|zone| zone.clamp(-LAST_OFFSET, LAST_OFFSET)),
        };
        if let Some(date) = pdf_date(&date, (2, 0)) {
            self.text(key, &date);
        }
    }

    /// The entries of what text is set in ([`RecordedStyle`]).
    pub(crate) fn style(&mut self, style: &TextStyle) {
        let names: Vec<_> = style.fonts.iter().map(TextFont::name).collect();
        self.texts(b"Fonts", names.iter().map(AsRef::as_ref));
        self.put(b"Size", Object::Real(style.size));
        match style.direction {
            BaseDirection::Auto => {}
            BaseDirection::LeftToRight => self.name(b"Direction", b"L2R"),
            BaseDirection::RightToLeft => self.name(b"Direction", b"R2L"),
        }
        if let Some(leading) = style.leading {
            self.put(b"Leading", Object::Real(leading));
        }
    }
}

/// What a dictionary says, each entry as what it should be or not at all.
pub(crate) struct Said<'a> {
    editor: &'a DocumentEditor,
    dict: &'a Dict,
}

impl<'a> Said<'a> {
    pub(crate) fn of(editor: &'a DocumentEditor, dict: &'a Dict) -> Said<'a> {
        Said { editor, dict }
    }

    fn value(&self, key: &[u8]) -> Arc<Object> {
        Resolve::resolve_key(self.editor, self.dict, self.editor.intern(key))
    }

    /// What `read` makes of a dictionary in this one.
    pub(crate) fn within<T>(&self, key: &[u8], read: impl FnOnce(&Said<'_>) -> T) -> Option<T> {
        let value = self.value(key);
        Some(read(&Said::of(self.editor, value.as_dict()?)))
    }

    pub(crate) fn name(&self, key: &[u8]) -> Option<Vec<u8>> {
        let name = self.value(key).as_name()?;
        Some(Resolve::name_bytes(self.editor, name)?.to_vec())
    }

    pub(crate) fn text(&self, key: &[u8]) -> Option<String> {
        text(&self.value(key))
    }

    /// The texts of an array, one that is none empty.
    pub(crate) fn texts(&self, key: &[u8]) -> Vec<String> {
        let list = self.value(key);
        let list = list.as_array().unwrap_or_default().iter();
        let read = list.map(|entry| text(&Resolve::resolve(self.editor, entry)));
        read.map(Option::unwrap_or_default).collect()
    }

    pub(crate) fn number(&self, key: &[u8]) -> Option<f64> {
        self.value(key).as_number()
    }

    /// An array of `N` numbers.
    pub(crate) fn numbers<const N: usize>(&self, key: &[u8]) -> Option<[f64; N]> {
        let list = self.value(key);
        let list = list.as_array()?.iter();
        let read = list.map(|entry| Resolve::resolve(self.editor, entry).as_number());
        read.collect::<Option<Vec<f64>>>()?.try_into().ok()
    }

    pub(crate) fn whole<T: TryFrom<i64>>(&self, key: &[u8]) -> Option<T> {
        T::try_from(self.value(key).as_int()?).ok()
    }

    pub(crate) fn date(&self, key: &[u8]) -> Option<Date> {
        parse_date(&self.text(key)?)
    }

    pub(crate) fn style(&self) -> RecordedStyle {
        RecordedStyle {
            fonts: self.texts(b"Fonts"),
            size: self.number(b"Size").unwrap_or_default(),
            direction: match self.name(b"Direction").as_deref() {
                Some(b"L2R") => BaseDirection::LeftToRight,
                Some(b"R2L") => BaseDirection::RightToLeft,
                _ => BaseDirection::Auto,
            },
            leading: self.number(b"Leading"),
        }
    }
}

fn text(object: &Object) -> Option<String> {
    Some(decode_text_string(&object.as_string()?.bytes))
}

/// What text on a document's pages was set in when it was put there, as its
/// record says: a [`TextStyle`] but for its fonts' programs, of which it has
/// the names.
///
/// What a document's page numbers are set in is told of them, but for the program of the font,
/// which whoever sets them again has to have:
///
/// ```
/// # use tinker_pdf::pagination::RecordedStyle;
/// # use tinker_pdf::typeset::{TextFont, TextStyle};
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
/// let mut recorded = RecordedStyle::new(vec!["Ryumin-Light".to_string()], 9.0);
/// recorded.leading = Some(12.0);
/// // `font` is the one that is called so here.
/// assert_eq!(recorded.fonts, [font.name().as_ref()]);
/// let style: TextStyle = recorded.with_fonts(vec![font]);
/// assert_eq!((style.size, style.leading), (9.0, Some(12.0)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct RecordedStyle {
    /// The names of the fonts ([`TextFont::name`]), the first choice first.
    pub fonts: Vec<String>,
    /// [`TextStyle::size`].
    pub size: f64,
    /// [`TextStyle::direction`].
    pub direction: BaseDirection,
    /// [`TextStyle::leading`].
    pub leading: Option<f64>,
}

impl RecordedStyle {
    /// A record of text in the fonts called `fonts`, the first choice first, at `size`
    /// points, as [`TextStyle::new`] has a style otherwise.
    #[must_use]
    pub fn new(fonts: Vec<String>, size: f64) -> RecordedStyle {
        RecordedStyle {
            fonts,
            size,
            direction: BaseDirection::default(),
            leading: None,
        }
    }

    /// The style again, in `fonts`.
    #[must_use]
    pub fn with_fonts(&self, fonts: Vec<TextFont>) -> TextStyle {
        TextStyle {
            fonts,
            size: self.size,
            direction: self.direction,
            leading: self.leading,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;

    /// A document of two pages, of which `first` and `second` are the rest of
    /// the dictionaries, and `objects` from 5 on.
    fn editor(first: &str, second: &str, objects: &[&str]) -> DocumentEditor {
        let mut bytes = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 9 9] >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R {first} >>\nendobj\n\
             4 0 obj\n<< /Type /Page /Parent 2 0 R {second} >>\nendobj\n"
        );
        for (number, object) in (5..).zip(objects) {
            bytes.push_str(&format!("{number} 0 obj\n{object}\nendobj\n"));
        }
        bytes.push_str("trailer\n<< /Size 40 /Root 1 0 R >>\n%%EOF\n");
        Document::open(bytes.into_bytes())
            .expect("it opens")
            .editor()
    }

    /// A form with `more` in its dictionary.
    fn form(more: &str) -> String {
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Length 1 {more} >>\n\
             stream\nn\nendstream"
        )
    }

    /// The record of a piece of the set `set`.
    fn piece(set: &str) -> String {
        form(&format!(
            "/PieceInfo << /TinkerPDF << /Private << /Part /P /Set {set} >> >> >>"
        ))
    }

    fn entry(editor: &DocumentEditor, page: u32, key: &[u8]) -> Option<Object> {
        let page = editor.page_ref(page)?;
        let page = editor.get(page)?;
        page.as_dict()?.get(editor.intern(key)).cloned()
    }

    /// What an annotation draws is found with what the page's content draws,
    /// and goes from the page's list, which goes with the last there is.
    #[test]
    fn a_watermark_annotation_is_found_and_lifted() {
        let watermark = |form: u32| {
            format!(
                "<< /Type /Annot /Subtype /Watermark /Rect [0 0 9 9] /AP << /N {form} 0 R >> >>"
            )
        };
        let mut editor = editor(
            "/Annots 10 0 R /Resources << /XObject << /Fm 5 0 R >> >> /Contents 11 0 R",
            "/Annots [8 0 R]",
            &[
                &piece("12 0 R"),
                &form(""),
                &watermark(5),
                &watermark(5),
                &watermark(6),
                "[7 0 R 9 0 R null]",
                "<< /Length 6 >>\nstream\n/Fm Do\nendstream",
                "<< /Kind /K >>",
            ],
        );
        let sets = sets(&editor, b"K");
        let [set] = sets.as_slice() else {
            panic!("{sets:?}");
        };
        let at = |number| ObjRef::new(number, 0);
        let found: Vec<(u32, &DrawnBy)> = set
            .marks
            .iter()
            .map(|mark| (mark.index, &mark.by))
            .collect();
        assert_eq!(
            found,
            [
                (0, &DrawnBy::Content(b"Fm".to_vec())),
                (0, &DrawnBy::Annotation(at(7))),
                (1, &DrawnBy::Annotation(at(8))),
            ]
        );
        assert!(set.marks.iter().all(|mark| mark.part == b"P"));
        assert_eq!(set.pages(), [0, 1]);
        assert!(super::sets(&editor, b"Other").is_empty());

        set.remove(&mut editor);
        let left = entry(&editor, 0, b"Annots").expect("the other one's");
        assert_eq!(
            left.as_array(),
            Some(&[Object::Ref(at(9)), Object::Null][..])
        );
        assert_eq!(entry(&editor, 1, b"Annots"), None);
        assert_eq!(entry(&editor, 0, b"Contents"), None);
        let gone = |number| !matches!(editor.get(at(number)), Some(object) if !object.is_null());
        // The other form is the other annotation's.
        let deleted: Vec<u32> = (5..13).filter(|number| gone(*number)).collect();
        assert_eq!(deleted, [5, 7, 8, 11, 12]);
    }

    /// A record is one or it is none: what is written in its place by anyone
    /// else, or cut short, is not read as one, and nothing there makes reading
    /// fail.
    #[test]
    fn what_is_no_record_is_none() {
        let on = |name: &str| format!("/Resources << /XObject << /Fm {name} >> >>");
        let page = on("5 0 R");
        for object in [
            form("/PieceInfo 5"),
            form("/PieceInfo 5 0 R"),
            form("/PieceInfo << /TinkerPDF [] >>"),
            form("/PieceInfo << /TinkerPDF << /Private (x) >> >>"),
            form("/PieceInfo << /Other << /Private << /Part /P /Set 6 0 R >> >> >>"),
            piece("6"),
            piece("<< /Kind /K >>"),
            piece("7 0 R"),
            piece("8 0 R"),
            piece("9 0 R"),
            piece("5 0 R"),
            piece("6 0 R").replace("/Part /P", ""),
            piece("6 0 R").replace("/Part /P", "/Part (P)"),
        ] {
            let set = "<< /Kind /K >>";
            let editor = editor(
                &page,
                &page,
                &[&object, set, "<< /Kind (K) >>", "[/Kind /K]"],
            );
            assert!(sets(&editor, b"K").is_empty(), "{object}");
        }
        let whole = piece("6 0 R");
        let editor = editor(&page, &on("7 0 R"), &[&whole, "<< /Kind /K >>", "<< >>"]);
        let [set] = <[Set; 1]>::try_from(sets(&editor, b"K")).expect("one");
        assert_eq!(set.marks.len(), 1);
    }

    /// A date that no string has digits for is written as the nearest that one has.
    #[test]
    fn a_date_is_written_as_one_that_reads() {
        let editor = editor("", "", &[]);
        let mut made = Entries::new(&editor);
        made.date(
            b"Date",
            Date {
                year: 12_026,
                month: 0,
                day: 40,
                hour: 24,
                minute: 60,
                second: 61,
                utc_offset_minutes: Some(i32::MIN),
            },
        );
        let nearest = Date {
            year: 9999,
            month: 1,
            day: 31,
            hour: 23,
            minute: 59,
            second: 59,
            utc_offset_minutes: Some(-(23 * 60 + 59)),
        };
        assert_eq!(Said::of(&editor, &made.dict).date(b"Date"), Some(nearest));
    }

    /// Each entry reads as what it should be or not at all.
    #[test]
    fn an_entry_is_what_it_should_be_or_nothing() {
        let editor = editor(
            "",
            "",
            &[
                "<< /Name /N /Text (text) /Number 1.5 /Whole 7 /Big 300 /List [1 2.5 6 0 R] \
                 /Texts [(a) /b 7 0 R] /Date (D:20260309070504Z) /In << /Whole 6 0 R >> \
                 /Fonts [(One) (Two)] /Size 9 /Direction /R2L /Leading 12 >>",
                "3",
                "(c)",
            ],
        );
        let made = editor.get(ObjRef::new(5, 0)).expect("it is there");
        let said = Said::of(&editor, made.as_dict().expect("a dictionary"));
        assert_eq!(said.name(b"Name").as_deref(), Some(&b"N"[..]));
        assert_eq!(said.text(b"Text").as_deref(), Some("text"));
        assert_eq!(said.number(b"Number"), Some(1.5));
        assert_eq!(said.number(b"Whole"), Some(7.0));
        assert_eq!(said.whole::<u8>(b"Whole"), Some(7));
        assert_eq!(said.numbers(b"List"), Some([1.0, 2.5, 3.0]));
        assert_eq!(said.texts(b"Texts"), ["a", "", "c"]);
        assert_eq!(said.date(b"Date").map(|date| date.day), Some(9));
        let within = said.within(b"In", |said| said.whole::<u32>(b"Whole"));
        assert_eq!(within, Some(Some(3)));
        let style = said.style();
        assert_eq!(style.fonts, ["One", "Two"]);
        assert_eq!((style.size, style.leading), (9.0, Some(12.0)));
        assert_eq!(style.direction, BaseDirection::RightToLeft);

        assert_eq!(said.whole::<u8>(b"Big"), None, "no number of the kind");
        assert_eq!(said.whole::<u32>(b"Number"), None);
        assert_eq!(said.numbers::<2>(b"List"), None, "another count of them");
        assert_eq!(said.numbers::<3>(b"Texts"), None);
        for key in [&b"Absent"[..], b"List", b"In"] {
            assert_eq!(said.name(key), None);
            assert_eq!(said.text(key), None);
            assert_eq!(said.number(key), None);
            assert_eq!(said.date(key), None);
        }
        assert_eq!(said.date(b"Text"), None);
        assert!(said.texts(b"Name").is_empty());
        assert!(said.within(b"Name", |_| ()).is_none());
        let nothing = Dict::new();
        let style = Said::of(&editor, &nothing).style();
        assert_eq!(
            (style.fonts.len(), style.size, style.leading),
            (0, 0.0, None)
        );
    }
}
