//! What a document says beside its pages, and what of that says a word which went of one.
//!
//! No rectangle is over it, and nothing tells whether it speaks of what was under one but
//! the words: a note on another page that quotes the clause, a field whose value is the
//! name. So what a redaction took off a page, and no page shows any more, goes wherever else
//! the document says it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

use tinker_pdf_cos::limits::MAX_NEST_DEPTH;
use tinker_pdf_cos::{
    decode_text_string, encode_text_string, Dict, DocumentEditor, Name, ObjRef, Object, Resolve,
    StreamData,
};

use super::markup::Markup;
use super::words::{numbers_in, residue_in, Words};
use super::{plain_stream_dict, words_of, Residue, Scrubbed};

/// What stands where a word was.
pub(super) const GONE: &str = "[\u{2026}]";

/// Which of the places something stands in that a redaction may leave as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    AnnotationText,
    FieldValues,
}

/// What a string is there for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    /// To be read by someone.
    Text,
    /// The same, with how it looks written into it.
    Markup,
    /// To be the value of something, which is none without a word of it.
    Value,
    /// For a program.
    Nothing,
}

/// What a dictionary is, as far as what stands in it goes by that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Catalog,
    Page,
    Form,
    /// An annotation or a field, both of which one that is a widget can be (12.5.6.19).
    Annotation,
    /// What a widget is drawn from (Table 192).
    Look,
    /// One that nothing is looked for in.
    Unknown,
}

/// What stands at an entry of a dictionary: what a string is there, and what a dictionary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct At {
    place: Place,
    sort: Sort,
    kind: Kind,
}

/// What is known of an object that the catalog leads to, and of the catalog.
type Held = (Option<ObjRef>, At);

impl At {
    const UNKNOWN: At = At::a(Kind::Unknown);

    const fn a(kind: Kind) -> At {
        At {
            place: Place::AnnotationText,
            sort: Sort::Nothing,
            kind,
        }
    }

    const fn says(place: Place, sort: Sort) -> At {
        At {
            place,
            sort,
            kind: Kind::Unknown,
        }
    }

    /// What stands at the entry `key` of a dictionary that is a `kind`, and a field where
    /// `is_field`.
    fn of(kind: Kind, key: &[u8], is_field: bool) -> At {
        use Place::{AnnotationText, FieldValues};
        match (kind, key) {
            (Kind::Catalog, b"AcroForm") => At::a(Kind::Form),
            (Kind::Page, b"Annots") | (Kind::Form, b"Fields") => At::a(Kind::Annotation),
            (Kind::Annotation, b"Kids") => At::a(Kind::Annotation),
            (Kind::Annotation, b"MK") => At::a(Kind::Look),
            (Kind::Annotation, b"Contents" | b"Subj") => At::says(AnnotationText, Sort::Text),
            (Kind::Annotation, b"RC") => At::says(AnnotationText, Sort::Markup),
            // Whose note it is; and what a field is found by.
            (Kind::Annotation, b"T") if !is_field => At::says(AnnotationText, Sort::Text),
            (Kind::Annotation, b"V" | b"RV" | b"DV") => At::says(FieldValues, Sort::Value),
            (Kind::Annotation, b"TU" | b"Opt") => At::says(FieldValues, Sort::Text),
            (Kind::Look, b"CA" | b"RC" | b"AC") => At::says(FieldValues, Sort::Text),
            _ => At::UNKNOWN,
        }
    }
}

/// Whoever goes over what a document says.
trait Hearing {
    /// The places in `said`, which stands at `at`, that are to go.
    fn hears(&mut self, at: At, said: &str) -> Vec<Range<usize>>;

    /// The object `named` stands at `at`.
    fn meets(&mut self, named: ObjRef, at: At);
}

/// What something comes to that is gone over.
enum Became<T> {
    Same,
    Is(T),
    Gone,
}

/// Goes over what `value` says, which stands at `at`, `depth` objects deep in another.
fn go_over(
    editor: &DocumentEditor,
    (value, at): (&Object, At),
    depth: usize,
    hearing: &mut dyn Hearing,
) -> Became<Object> {
    if at == At::UNKNOWN || depth > MAX_NEST_DEPTH as usize {
        return Became::Same;
    }
    match value {
        Object::String(string) => {
            match text_after(&decode_text_string(&string.bytes), at, hearing) {
                Became::Same => Became::Same,
                Became::Is(said) => {
                    let said = encode_text_string(&said, editor.text_version());
                    Became::Is(Object::String(said))
                }
                Became::Gone => Became::Gone,
            }
        }
        Object::Array(items) => {
            let mut left = Vec::with_capacity(items.len());
            let mut is_same = true;
            for item in items {
                let became = go_over(editor, (item, at), depth + 1, hearing);
                is_same &= matches!(became, Became::Same);
                match became {
                    Became::Same => left.push(item.clone()),
                    Became::Is(item) => left.push(item),
                    Became::Gone => {}
                }
            }
            match is_same {
                true => Became::Same,
                false if left.is_empty() => Became::Gone,
                false => Became::Is(Object::Array(left)),
            }
        }
        Object::Dict(dict) => {
            let is_field = at.kind == Kind::Annotation && is_a_field(editor, dict);
            let mut left: Vec<(Name, Object)> = Vec::with_capacity(dict.len());
            let mut is_same = true;
            for (key, value) in dict.iter() {
                let name = Resolve::name_bytes(editor, *key);
                let at = At::of(at.kind, name.as_deref().unwrap_or_default(), is_field);
                let became = go_over(editor, (value, at), depth + 1, hearing);
                is_same &= matches!(became, Became::Same);
                match became {
                    Became::Same => left.push((*key, value.clone())),
                    Became::Is(value) => left.push((*key, value)),
                    Became::Gone => {}
                }
            }
            match is_same {
                true => Became::Same,
                false => Became::Is(Object::Dict(left.into_iter().collect())),
            }
        }
        Object::Ref(named) => {
            hearing.meets(*named, at);
            Became::Same
        }
        _ => Became::Same,
    }
}

/// What is left of the text `said`, which stands at `at`.
fn text_after(said: &str, at: At, hearing: &mut dyn Hearing) -> Became<String> {
    if at.sort == Sort::Nothing {
        return Became::Same;
    }
    let markup = (at.sort == Sort::Markup).then(|| Markup::read(said));
    let gone = hearing.hears(at, markup.as_ref().map_or(said, |markup| &markup.text));
    if gone.is_empty() {
        return Became::Same;
    }
    if at.sort == Sort::Value {
        return Became::Gone;
    }
    if let Some(markup) = markup {
        return Became::Is(markup.without(said, &gone, GONE));
    }
    let mut left = String::with_capacity(said.len());
    let mut kept = 0;
    for place in gone {
        left.push_str(said.get(kept..place.start).unwrap_or_default());
        left.push_str(GONE);
        kept = place.end;
    }
    left.push_str(said.get(kept..).unwrap_or_default());
    Became::Is(left)
}

/// Whether the annotation `dict` is a field, or a part of one.
fn is_a_field(editor: &DocumentEditor, dict: &Dict) -> bool {
    let subtype = Resolve::resolve_key(editor, dict, Name::SUBTYPE).as_name();
    subtype.is_none_or(|subtype| subtype == editor.intern(b"Widget"))
}

/// The words that a document says beside its pages, for the redactions of one after another.
#[derive(Default)]
pub(super) struct Elsewhere {
    /// The objects that say each, by what stands for that.
    said: HashMap<u64, Vec<Option<ObjRef>>>,
    /// What those objects are.
    holders: HashMap<Option<ObjRef>, At>,
    /// Which of the words the pages show, once that has been asked.
    pages: Option<Pages>,
}

/// Which words each page shows, of those that are said elsewhere.
#[derive(Default)]
struct Pages {
    shown: HashMap<ObjRef, Vec<u64>>,
    /// How many pages show each.
    count: HashMap<u64, usize>,
}

impl Pages {
    /// Has `page` show `words` and no other.
    fn put(&mut self, page: ObjRef, words: Vec<u64>) {
        for word in &words {
            *self.count.entry(*word).or_default() += 1;
        }
        for word in self.shown.insert(page, words).unwrap_or_default() {
            if let Some(count) = self.count.get_mut(&word) {
                *count = count.saturating_sub(1);
            }
        }
    }

    fn show(&self, word: u64) -> bool {
        self.count.get(&word).is_some_and(|count| *count > 0)
    }
}

impl Elsewhere {
    /// Goes over the document from its pages and from its form.
    pub(super) fn read(editor: &DocumentEditor) -> Elsewhere {
        let mut reading = Indexing {
            said: HashMap::new(),
            holders: HashMap::new(),
            holder: (None, At::a(Kind::Catalog)),
            met: HashSet::new(),
            waiting: Vec::new(),
        };
        for page in editor.page_refs() {
            reading.meets(page, At::a(Kind::Page));
        }
        if let Some(catalog) = editor.catalog() {
            let catalog = Object::Dict(catalog);
            go_over(editor, (&catalog, At::a(Kind::Catalog)), 0, &mut reading);
        }
        while let Some((named, at)) = reading.waiting.pop() {
            let Ok(object) = Resolve::get(editor, named) else {
                continue;
            };
            reading.holder = (Some(named), at);
            match &*object {
                Object::Stream(_) => {
                    let said = editor.stream_bytes(named).unwrap_or_default();
                    text_after(&decode_text_string(&said), at, &mut reading);
                }
                object => {
                    go_over(editor, (object, at), 0, &mut reading);
                }
            }
        }
        Elsewhere {
            said: reading.said,
            holders: reading.holders,
            pages: None,
        }
    }

    /// Has the document say none of `words` that went of `page` and that no page shows,
    /// but where `leave` has it left.
    pub(super) fn scrub(
        &mut self,
        editor: &mut DocumentEditor,
        (page, words): (ObjRef, &Words),
        leave: &Residue,
        scrubbed: &mut Scrubbed,
    ) {
        let is_said = |word: &u64| self.said.contains_key(word);
        let missing: Vec<u64> = words.missing().filter(is_said).collect();
        if missing.is_empty() {
            return;
        }
        let pages = self.pages.get_or_insert_with(|| {
            let mut pages = Pages::default();
            for other in editor.page_refs() {
                if other != page && !pages.shown.contains_key(&other) {
                    let shown = words_of(editor, other).into_iter();
                    pages.put(other, shown.filter(is_said).collect());
                }
            }
            pages
        });
        pages.put(page, words.shown.iter().copied().filter(is_said).collect());
        let residue: HashSet<u64> = missing
            .into_iter()
            .filter(|word| !pages.show(*word))
            .collect();
        let mut holders: BTreeSet<Option<ObjRef>> = BTreeSet::new();
        for word in &residue {
            holders.extend(self.said.get(word).into_iter().flatten());
        }
        let mut scrubbing = Scrubbing {
            residue: &residue,
            leave,
            scrubbed,
        };
        for held in holders {
            if let Some(at) = self.holders.get(&held) {
                scrub_object(editor, (held, *at), &mut scrubbing);
            }
        }
    }
}

/// Has `held` say what `scrubbing` leaves of it.
fn scrub_object(editor: &mut DocumentEditor, (held, at): Held, scrubbing: &mut Scrubbing<'_>) {
    let Some(held) = held else {
        let catalog = Object::Dict(editor.catalog().unwrap_or_default());
        if let Became::Is(Object::Dict(left)) = go_over(editor, (&catalog, at), 0, scrubbing) {
            editor.update_catalog(|catalog| *catalog = left);
        }
        return;
    };
    let Some(object) = editor.get(held) else {
        return;
    };
    let Object::Stream(stream) = &object else {
        match go_over(editor, (&object, at), 0, scrubbing) {
            Became::Same => {}
            Became::Is(object) => editor.put_stated(held, object),
            Became::Gone => editor.put(held, Object::Null),
        }
        return;
    };
    let said = editor.stream_bytes(held).unwrap_or_default();
    let said = match text_after(&decode_text_string(&said), at, scrubbing) {
        Became::Same => return,
        Became::Is(said) => said,
        Became::Gone => String::new(),
    };
    let stream = StreamData {
        dict: plain_stream_dict(editor, &stream.dict),
        data: encode_text_string(&said, editor.text_version()).bytes,
    };
    editor.put_stream_stated(held, stream);
}

/// Takes in what a document says.
struct Indexing {
    said: HashMap<u64, Vec<Option<ObjRef>>>,
    holders: HashMap<Option<ObjRef>, At>,
    /// The object at hand.
    holder: Held,
    met: HashSet<u32>,
    waiting: Vec<(ObjRef, At)>,
}

impl Hearing for Indexing {
    fn hears(&mut self, _: At, said: &str) -> Vec<Range<usize>> {
        let (holder, at) = self.holder;
        for word in numbers_in(said) {
            let holders = self.said.entry(word).or_default();
            if holders.last() != Some(&holder) {
                holders.push(holder);
            }
            self.holders.insert(holder, at);
        }
        Vec::new()
    }

    fn meets(&mut self, named: ObjRef, at: At) {
        if self.met.insert(named.num) {
            self.waiting.push((named, at));
        }
    }
}

/// Takes out what is residue.
struct Scrubbing<'a> {
    residue: &'a HashSet<u64>,
    leave: &'a Residue,
    scrubbed: &'a mut Scrubbed,
}

impl Hearing for Scrubbing<'_> {
    fn hears(&mut self, at: At, said: &str) -> Vec<Range<usize>> {
        let (is_left, count) = match at.place {
            Place::AnnotationText => (
                self.leave.annotation_text,
                &mut self.scrubbed.annotation_text,
            ),
            Place::FieldValues => (self.leave.field_values, &mut self.scrubbed.field_values),
        };
        if is_left {
            return Vec::new();
        }
        let gone = residue_in(said, false, |word| self.residue.contains(&word));
        *count += usize::from(!gone.is_empty());
        gone
    }

    fn meets(&mut self, _: ObjRef, _: At) {}
}
