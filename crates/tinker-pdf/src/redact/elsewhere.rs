//! What a document says beside its pages, and what of that says a word which went of one.
//!
//! No rectangle is over it, and nothing tells whether it speaks of what was under one but
//! the words: a note on another page that quotes the clause, a field whose value is the
//! name, the title that the outline has for the section. So what a redaction took off a page,
//! and no page shows any more, goes wherever else the document says it.
//!
//! Everything that the catalog leads to is gone over once, and each word that is said there
//! is kept with the objects that say it, for all the pages that are redacted one after
//! another. What there is to look for at each entry is of [`super::places`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

use tinker_pdf_content::splice::{splice, Replacement};
use tinker_pdf_content::{write_token, Token};
use tinker_pdf_cos::limits::MAX_NEST_DEPTH;
use tinker_pdf_cos::trees::name_tree_of;
use tinker_pdf_cos::{
    decode_text_string, encode_text_string, Dict, DocumentEditor, Name, ObjRef, Object, PdfString,
    Resolve, StreamData, WarningKind, WarningSink,
};

use super::files::Reading;
use super::marked::strings_in_lists;
use super::markup::{with_names, Markup, ANYTHING, PACKET, RICH_TEXT};
use super::places::{At, Kind, Place, Sort};
use super::shares::Shares;
use super::showings::look;
use super::words::{is_telling, numbers_in, residue_in, Words};
use super::{note, plain_stream_dict, words_alone, words_of, words_shown};
use super::{RedactionReport, RedactionWarning, Residue};

/// What stands where a word was.
pub(super) const GONE: &str = "[\u{2026}]";

/// What stands for one in an address, in a script and in the name of a file; and what the
/// names begin with that are given to what had one for its own.
const REDACTED: &str = "redacted";

/// What has something said in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Holder {
    /// The trailer, but for the catalog and the information.
    Trailer,
    Catalog,
    /// The document's information, where the trailer has that itself (14.3.3).
    Information,
    Object(ObjRef),
    /// The property lists that stand in the content of a page, or in one that is a stream by
    /// itself (14.6.2).
    Content(ObjRef),
}

/// Whoever goes over what a document says.
trait Hearing {
    /// The places in `said`, which stands at `at`, that are to go.
    fn hears(&mut self, at: At, said: &str) -> Vec<Range<usize>>;

    /// What is to be the name of what is called `name` at `at`, where that is another.
    fn calls(&mut self, at: At, name: &[u8]) -> Option<Vec<u8>>;

    /// The object `named` stands at `at`.
    fn meets(&mut self, named: ObjRef, at: At);

    /// `dict` is met, which stands at `at`.
    fn meets_dict(&mut self, _editor: &DocumentEditor, _dict: &Dict, _at: At) {}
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
    let is_nothing = at.kind == Kind::Unknown && at.sort == Sort::Nothing;
    if is_nothing || depth > MAX_NEST_DEPTH as usize {
        return Became::Same;
    }
    match value {
        Object::String(string) if at.sort == Sort::Key => match hearing.calls(at, &string.bytes) {
            Some(bytes) => Became::Is(Object::String(PdfString {
                bytes,
                hex: string.hex,
            })),
            None => Became::Same,
        },
        // The value of a button is the state that it is in (12.7.5.2.3).
        Object::Name(name) if matches!(at.sort, Sort::Key | Sort::Value) => {
            let name = Resolve::name_bytes(editor, *name).unwrap_or_default();
            match hearing.calls(at, &name) {
                Some(name) => Became::Is(Object::Name(editor.intern(&name))),
                None => Became::Same,
            }
        }
        // A date is one wherever it stands (7.9.4).
        Object::String(string) if string.bytes.starts_with(b"D:") => Became::Same,
        Object::String(string) => match text_after(&text_of(&string.bytes).0, at, hearing) {
            Became::Same => Became::Same,
            Became::Is(said) => {
                let said = encode_text_string(&said, editor.text_version());
                Became::Is(Object::String(said))
            }
            Became::Gone => Became::Gone,
        },
        Object::Array(items) if is_on_a_page(items, at) => {
            // One that is none of the document's may be there for this alone.
            if let Some(Object::Ref(page)) = items.first() {
                hearing.meets(*page, At::a(Kind::Page));
            }
            Became::Same
        }
        Object::Array(items) => {
            let mut left = Vec::with_capacity(items.len());
            let mut is_same = true;
            for (index, item) in items.iter().enumerate() {
                let at = match at.kind {
                    Kind::Pairs if index % 2 == 0 => at.key_of_a_tree(),
                    Kind::Pairs => at.value_of_a_tree(),
                    _ => at,
                };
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
        Object::Dict(dict) => match dict_after(editor, (dict, at), depth, hearing) {
            Some(dict) => Became::Is(Object::Dict(dict)),
            None => Became::Same,
        },
        Object::Ref(named) => {
            hearing.meets(*named, at);
            Became::Same
        }
        _ => Became::Same,
    }
}

/// Whether `items`, which stand at `at`, are a place on a page and what that is shown as
/// (12.3.2.2), neither of which has a name.
fn is_on_a_page(items: &[Object], at: At) -> bool {
    let is_a_goal = at.kind == Kind::Action || at == At::says(Place::Destinations, Sort::Key);
    is_a_goal && matches!(items.get(1), Some(Object::Name(_)))
}

/// What is left of `dict`, which stands at `at`, where that is not all of it as it is.
fn dict_after(
    editor: &DocumentEditor,
    (dict, at): (&Dict, At),
    depth: usize,
    hearing: &mut dyn Hearing,
) -> Option<Dict> {
    let at = at.shown(editor, dict);
    hearing.meets_dict(editor, dict, at);
    let is_field = at.kind == Kind::Annotation && is_a_field(editor, dict);
    let mut left: Vec<(Name, Object)> = Vec::with_capacity(dict.len());
    let mut is_same = true;
    for (key, value) in dict.iter() {
        let name = Resolve::name_bytes(editor, *key).unwrap_or_default();
        let named = at.of_key(&name).and_then(|at| hearing.calls(at, &name));
        is_same &= named.is_none();
        let key = named.map_or(*key, |name| editor.intern(&name));
        let its = at.of(&name, is_field);
        let became = go_over(editor, (value, its), depth + 1, hearing);
        is_same &= matches!(became, Became::Same);
        match became {
            Became::Same => left.push((key, value.clone())),
            Became::Is(value) => left.push((key, value)),
            Became::Gone => {}
        }
    }
    (!is_same).then(|| left.into_iter().collect())
}

/// What is left of the text `said`, which stands at `at`.
fn text_after(said: &str, at: At, hearing: &mut dyn Hearing) -> Became<String> {
    // The document's own properties are called the same there as in its information.
    let renamed = match at.sort {
        Sort::Packet => with_names(said, &mut |name| {
            let name = hearing.calls(At::says(at.place, Sort::Key), name.as_bytes())?;
            String::from_utf8(name).ok()
        }),
        _ => None,
    };
    let said = renamed.as_deref().unwrap_or(said);
    let reads = match at.sort {
        Sort::Markup => Some(RICH_TEXT),
        Sort::Packet => Some(PACKET),
        Sort::OtherForm => Some(ANYTHING),
        Sort::Text | Sort::Replacement | Sort::Value | Sort::Address => None,
        _ => return Became::Same,
    };
    let markup = reads.map(|reads| Markup::read(said, reads));
    let gone = hearing.hears(at, markup.as_ref().map_or(said, |markup| &markup.text));
    if gone.is_empty() {
        return renamed.map_or(Became::Same, Became::Is);
    }
    if matches!(at.sort, Sort::Value | Sort::OtherForm) {
        return Became::Gone;
    }
    if let Some(markup) = markup {
        return Became::Is(markup.without(said, &gone, GONE));
    }
    let with = if at.sort == Sort::Address {
        REDACTED
    } else {
        GONE
    };
    Became::Is(said_without(said, &gone, |_| with))
}

/// Goes over what the property lists say that stand in the content which `streams` are
/// together (7.8.2), and has each of those that is another by that.
fn lists_after(
    editor: &DocumentEditor,
    streams: &[ObjRef],
    hearing: &mut dyn Hearing,
) -> Vec<(ObjRef, Vec<u8>)> {
    let mut content = Vec::new();
    let mut parts: BTreeMap<ObjRef, Range<usize>> = BTreeMap::new();
    for stream in streams {
        let from = content.len();
        content.extend(editor.stream_bytes(*stream).unwrap_or_default());
        parts.insert(*stream, from..content.len());
        content.push(b'\n');
    }
    let mut edits: BTreeMap<ObjRef, Vec<Replacement>> = BTreeMap::new();
    for listed in strings_in_lists(&content) {
        let sort = match listed.is_replacement {
            true => Sort::Replacement,
            false => Sort::Text,
        };
        let said = Object::String(PdfString {
            bytes: listed.bytes,
            hex: false,
        });
        let at = At::says(Place::Marks, sort);
        let said = match go_over(editor, (&said, at), 0, hearing) {
            Became::Same => continue,
            Became::Is(Object::String(said)) => said.bytes,
            _ => Vec::new(),
        };
        let written = listed.at;
        let mut parts = parts.iter();
        let part = parts.find(|(_, part)| part.start <= written.start && written.end <= part.end);
        if let Some((stream, part)) = part {
            let mut with = Vec::new();
            write_token(&mut with, &Token::String(said));
            let span = written.start - part.start..written.end - part.start;
            edits
                .entry(*stream)
                .or_default()
                .push(Replacement { span, with });
        }
    }
    let left = edits.into_iter().filter_map(|(stream, edits)| {
        let content = content.get(parts.get(&stream)?.clone())?;
        let left = splice(content, &edits).ok()?.into_owned();
        Some((stream, left))
    });
    left.collect()
}

/// Goes over what `holder` says that stands at `at`, but for the data of a stream, and leaves
/// it as it is.
fn hear(editor: &DocumentEditor, (holder, at): (Holder, At), hearing: &mut dyn Hearing) {
    match holder {
        Holder::Trailer => {
            dict_after(editor, (&Resolve::trailer(editor), at), 0, hearing);
        }
        Holder::Catalog => {
            if let Some(catalog) = Resolve::catalog(editor) {
                dict_after(editor, (&catalog, at), 0, hearing);
            }
        }
        Holder::Information => {
            let information = Resolve::trailer(editor).get(Name::INFO).cloned();
            if let Some(information) = information {
                go_over(editor, (&information, at), 0, hearing);
            }
        }
        Holder::Object(named) => {
            let Ok(held) = Resolve::get(editor, named) else {
                return;
            };
            match held.as_dict() {
                Some(dict) => {
                    dict_after(editor, (dict, at), 0, hearing);
                }
                None => {
                    go_over(editor, (&held, at), 0, hearing);
                }
            }
        }
        Holder::Content(named) => {
            lists_after(editor, &content_of(editor, named), hearing);
        }
    }
}

/// The streams that are the content of `named`, a page or one of them itself.
fn content_of(editor: &DocumentEditor, named: ObjRef) -> Vec<ObjRef> {
    match Resolve::is_stream(editor, named) {
        true => vec![named],
        false => editor.page_contents(named),
    }
}

/// The data of the stream `named`. None where that is packed by a filter that is not known:
/// what it says then is not read (7.4).
fn unpacked(editor: &DocumentEditor, named: ObjRef) -> Option<Vec<u8>> {
    let held = Resolve::get(editor, named);
    let mut warnings = WarningSink::new();
    let dict = held.as_deref().ok().and_then(Object::as_dict)?;
    editor.document().filter_chain(dict, &mut warnings);
    let mut warnings = warnings.warnings().iter();
    let is_packed = warnings.any(|warning| warning.kind == WarningKind::FilterUnknown);
    let data = (!is_packed).then(|| editor.stream_bytes(named));
    data.flatten()
}

/// `said` with what `with` has for it in each of the places `gone`.
fn said_without<'a>(
    said: &str,
    gone: &[Range<usize>],
    mut with: impl FnMut(&str) -> &'a str,
) -> String {
    let mut left = String::with_capacity(said.len());
    let mut kept = 0;
    for place in gone {
        left.push_str(said.get(kept..place.start).unwrap_or_default());
        left.push_str(with(said.get(place.clone()).unwrap_or_default()));
        kept = place.end;
    }
    left.push_str(said.get(kept..).unwrap_or_default());
    left
}

/// Whether the annotation `dict` is a field, or a part of one.
fn is_a_field(editor: &DocumentEditor, dict: &Dict) -> bool {
    let subtype = Resolve::resolve_key(editor, dict, Name::SUBTYPE).as_name();
    subtype.is_none_or(|subtype| subtype == editor.intern(b"Widget"))
}

/// What the characters of a string or of a name are written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    /// PDFDocEncoding, UTF-16 or UTF-8, as a text string begins with a mark of (7.9.2.2).
    Stated,
    /// UTF-8 without one, as many a producer writes a name.
    Utf8,
}

/// What `bytes` say, and what that is written in.
fn text_of(bytes: &[u8]) -> (String, Encoding) {
    let is_marked = [&b"\xfe\xff"[..], b"\xff\xfe", b"\xef\xbb\xbf"]
        .iter()
        .any(|mark| bytes.starts_with(mark));
    match std::str::from_utf8(bytes) {
        Ok(text) if !is_marked && !text.is_ascii() => (text.to_owned(), Encoding::Utf8),
        _ => (decode_text_string(bytes), Encoding::Stated),
    }
}

/// The words that a document says beside its pages, for the redactions of one after another.
pub(super) struct Elsewhere {
    index: Indexing,
    /// Which of the words the pages show, once that has been asked.
    pages: Option<Pages>,
    /// What each name is called that had a word in it, by what that was as it stood there.
    names: BTreeMap<String, String>,
}

/// A file, a text or content that nothing draws which says more than could be read, or may.
struct Unread {
    named: ObjRef,
    at: At,
    /// What a file is called.
    name: String,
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
    /// Goes over the document from its pages, its catalog and its information. `files` reads
    /// what it has in it.
    pub(super) fn read(
        editor: &mut DocumentEditor,
        shares: &mut Shares,
        files: &mut Reading,
    ) -> Elsewhere {
        let mut index = Indexing::default();
        for page in editor.page_refs() {
            index.in_order.insert(page.num);
            index.meets(page, At::a(Kind::Page));
            index.reads(editor, (Holder::Content(page), At::a(Kind::Drawn)));
        }
        index.reads(editor, (Holder::Trailer, At::a(Kind::Trailer)));
        index.reads(editor, (Holder::Catalog, At::a(Kind::Catalog)));
        index.reads(editor, (Holder::Information, At::a(Kind::Information)));
        index.goes_on(editor, shares, files);
        Elsewhere {
            index,
            pages: None,
            names: BTreeMap::new(),
        }
    }

    /// Takes in what a redaction of `page` made of that, and the streams `written` that it
    /// wrote, some of which there may not have been before.
    pub(super) fn reads_again(
        &mut self,
        editor: &mut DocumentEditor,
        shares: &mut Shares,
        (page, written): (ObjRef, &[ObjRef]),
    ) {
        self.index
            .reads(editor, (Holder::Content(page), At::a(Kind::Drawn)));
        let written = written.iter().map(|stream| (*stream, Kind::Drawn));
        for (named, kind) in std::iter::once((page, Kind::Page)).chain(written) {
            self.index.met.remove(&named.num);
            self.index.meets(named, At::a(kind));
        }
        let mut files = Reading::of(editor);
        self.index.goes_on(editor, shares, &mut files);
    }

    /// Takes in every word that is said. False where a file says more.
    pub(super) fn words(&self, said: &mut BTreeSet<u64>) -> bool {
        said.extend(self.index.said.keys());
        self.index.unread.is_empty()
    }

    /// Has the document say none of `words` that went of `page` and that no page shows,
    /// but where `leave` has it left.
    pub(super) fn scrub(
        &mut self,
        editor: &mut DocumentEditor,
        (page, words): (ObjRef, &Words),
        leave: &Residue,
        report: &mut RedactionReport,
    ) {
        let is_said = |word: &u64| self.index.said.contains_key(word);
        let mut missing: Vec<u64> = words.missing().filter(is_said).collect();
        // What was only said to be a text is one yet where that is said of anything that stays.
        let texts = words.missing_text().filter(is_said);
        missing.extend(texts.filter(|word| !self.index.is_a_text_yet(editor, *word)));
        let mut residue: HashSet<u64> = HashSet::new();
        if !missing.is_empty() {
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
            let is_gone = |word: &u64| !pages.show(*word);
            residue.extend(missing.into_iter().filter(is_gone));
        }
        let mut holders: BTreeSet<Holder> = BTreeSet::new();
        for word in &residue {
            holders.extend(self.index.said.get(word).into_iter().flatten());
        }
        let mut scrubbing = Scrubbing {
            residue: &residue,
            said: &self.index.said,
            names: &mut self.names,
            leave,
            report,
            renames_trees: false,
            drops_other_form: false,
            emptied: Vec::new(),
        };
        // What could not be read says what it may.
        for unread in std::mem::take(&mut self.index.unread) {
            let Unread { named, at, name } = unread;
            if scrubbing.of(at.place).0 {
                self.index.unread.push(Unread { named, at, name });
                continue;
            }
            if at.sort == Sort::File {
                let warning = RedactionWarning::UnreadFile { name };
                note(&mut scrubbing.report.warnings, warning);
            }
            scrubbing.empties(editor, named, at);
        }
        for holder in holders {
            if let Some(at) = self.index.holders.get(&holder) {
                scrub(editor, (holder, *at), &mut scrubbing);
            }
        }
        if scrubbing.renames_trees {
            editor.rename_keys(&mut |tree, key| {
                let place = match tree {
                    b"IDTree" => Place::Structure,
                    _ => At::a(Kind::Names).of(tree, false).place,
                };
                scrubbing.calls_another(place, key)
            });
        }
        if scrubbing.drops_other_form {
            drop_other_form(editor);
        }
        detach(editor, &scrubbing.emptied);
    }
}

/// Those of `procedures`, each with the resources of the font that has it, that show text and
/// that no text shows, with the words of each (9.6.5). None where not all is known that is
/// shown.
fn unshown(
    editor: &mut DocumentEditor,
    procedures: &BTreeMap<ObjRef, Dict>,
) -> BTreeMap<ObjRef, BTreeSet<u64>> {
    let mut said: BTreeMap<ObjRef, BTreeSet<u64>> = BTreeMap::new();
    for (procedure, resources) in procedures {
        let content = editor.stream_bytes(*procedure).unwrap_or_default();
        let words = words_shown(editor, (&content, resources), &[]);
        if words.iter().any(|word| is_telling(*word)) {
            said.insert(*procedure, words);
        }
    }
    if said.is_empty() {
        return said;
    }
    let those = crate::sort::set(said.keys().copied());
    let found = look(editor, &those, &BTreeSet::new());
    said.retain(|procedure, _| !found.is_short && !found.shown.contains_key(procedure));
    said
}

/// Has `holder` say what `scrubbing` leaves of it.
fn scrub(editor: &mut DocumentEditor, (holder, at): (Holder, At), scrubbing: &mut Scrubbing<'_>) {
    let named = match holder {
        Holder::Object(named) => named,
        Holder::Content(named) => {
            for (stream, data) in lists_after(editor, &content_of(editor, named), scrubbing) {
                write(editor, stream, data);
            }
            return;
        }
        Holder::Trailer => {
            let trailer = Resolve::trailer(editor).into_owned();
            let left = dict_after(editor, (&trailer, at), 0, scrubbing);
            for (key, value) in trailer.iter().filter(|_| left.is_some()) {
                let left = left.as_ref().and_then(|left| left.get(*key));
                if left != Some(value) {
                    editor.set_trailer_entry(*key, left.cloned().unwrap_or(Object::Null));
                }
            }
            return;
        }
        Holder::Catalog => {
            let catalog = editor.catalog().unwrap_or_default();
            if let Some(left) = dict_after(editor, (&catalog, at), 0, scrubbing) {
                editor.update_catalog(|catalog| *catalog = left);
            }
            return;
        }
        Holder::Information => {
            let held = Resolve::trailer(editor).get(Name::INFO).cloned();
            let held = held.unwrap_or(Object::Null);
            let its = Resolve::resolve(editor, &held);
            let its = its.as_dict();
            if let Some(left) = its.and_then(|its| dict_after(editor, (its, at), 0, scrubbing)) {
                // It is to be an object of its own (Table 15).
                let named = editor.object_named(&held);
                let named = named.unwrap_or_else(|| editor.allocate());
                editor.put_stated(named, Object::Dict(left));
                editor.set_trailer_entry(Name::INFO, Object::Ref(named));
            }
            return;
        }
    };
    if matches!(at.sort, Sort::File | Sort::Content) {
        return scrubbing.empties(editor, named, at);
    }
    let Some(object) = editor.get(named) else {
        return;
    };
    let is_stream = Resolve::is_stream(editor, named);
    let Some(dict) = object.as_dict().filter(|_| is_stream) else {
        match go_over(editor, (&object, at), 0, scrubbing) {
            Became::Same => {}
            Became::Is(object) => editor.put_stated(named, object),
            Became::Gone => editor.put(named, Object::Null),
        }
        return;
    };
    if let Some(dict) = dict_after(editor, (dict, at), 0, scrubbing) {
        editor.put_dict_stated(named, dict);
    }
    if at.kind == Kind::Drawn {
        return;
    }
    let data = editor.stream_bytes(named).unwrap_or_default();
    let said = text_in_a_stream(&data, at);
    let left = match said.map(|said| text_after(&said, at, scrubbing)) {
        None | Some(Became::Same) => return,
        Some(Became::Is(said)) => said,
        Some(Became::Gone) => {
            scrubbing.drops_other_form |= at.sort == Sort::OtherForm;
            String::new()
        }
    };
    // Metadata is UTF-8, and text is what a text string is of (14.3.2, 7.9.3).
    let data = match at.sort {
        Sort::Packet => left.into_bytes(),
        _ => encode_text_string(&left, editor.text_version()).bytes,
    };
    write(editor, named, data);
}

/// Has the stream `named` have `data`.
fn write(editor: &mut DocumentEditor, named: ObjRef, data: Vec<u8>) {
    let held = editor.get(named);
    let dict = held.as_ref().and_then(Object::as_dict).cloned();
    let dict = plain_stream_dict(editor, &dict.unwrap_or_default());
    editor.put_stream_stated(named, StreamData { dict, data });
}

/// Whether a stream is text by standing at `at`.
fn is_text_there(at: At) -> bool {
    match at.sort {
        Sort::Text | Sort::Address => at.kind != Kind::Other,
        Sort::Markup | Sort::Packet | Sort::Replacement | Sort::Value | Sort::OtherForm => true,
        _ => false,
    }
}

/// What the data of a stream says that stands at `at`, where it is text.
fn text_in_a_stream(data: &[u8], at: At) -> Option<String> {
    // Nothing says of these that they are, but for the bytes themselves.
    let is_like_one = || {
        let is_marked = data.starts_with(b"\xfe\xff") || data.starts_with(b"\xff\xfe");
        let is_text = |c: char| !c.is_control() || c.is_whitespace();
        is_marked || std::str::from_utf8(data).is_ok_and(|text| text.chars().all(is_text))
    };
    let can_be = matches!(at.sort, Sort::Text | Sort::Address);
    let is_one = is_text_there(at) || can_be && is_like_one();
    is_one.then(|| text_of(data).0)
}

/// Whether the stream that `dict` is of has content (7.8.2): a form, or the cell of a pattern,
/// each of which has a box.
fn is_content(editor: &DocumentEditor, dict: &Dict) -> bool {
    let subtype = Resolve::resolve_key(editor, dict, Name::SUBTYPE).as_name();
    let is_form = |subtype: Name| subtype == editor.intern(b"Form");
    dict.contains_key(editor.intern(b"BBox")) && subtype.is_none_or(is_form)
}

/// Takes the form that another format has out of the document's (12.7.8).
fn drop_other_form(editor: &mut DocumentEditor) {
    let [form, other] = [&b"AcroForm"[..], b"XFA"].map(|key| editor.intern(key));
    let Some(catalog) = editor.catalog() else {
        return;
    };
    let held = Resolve::resolve_key(editor, &catalog, form);
    let Some(held) = held.as_dict() else {
        return;
    };
    let left: Dict = held
        .iter()
        .filter(|(key, _)| *key != other)
        .cloned()
        .collect();
    match catalog.get(form).and_then(|form| editor.object_named(form)) {
        Some(named) => editor.put_stated(named, Object::Dict(left)),
        None => {
            editor.update_catalog(|catalog| {
                catalog.insert(form, Object::Dict(left));
            });
        }
    }
}

/// Takes the files whose streams are `emptied` out of the document's own (7.7.4).
fn detach(editor: &mut DocumentEditor, emptied: &[ObjRef]) {
    if emptied.is_empty() {
        return;
    }
    let [names, files, streams] =
        [&b"Names"[..], b"EmbeddedFiles", b"EF"].map(|key| editor.intern(key));
    let its = |editor: &DocumentEditor| {
        let names = Resolve::resolve_key(editor, &editor.catalog()?, names);
        let tree = names.as_dict()?.get(files)?.clone();
        Some(name_tree_of(editor, &tree))
    };
    let is_one = |file: &Object| {
        let file = Resolve::resolve(editor, file);
        let streams = file
            .as_dict()
            .map(|file| Resolve::resolve_key(editor, file, streams));
        let streams = streams.as_ref().and_then(|streams| streams.as_dict());
        let mut streams = streams.into_iter().flat_map(Dict::iter);
        streams.any(|(_, stream)| {
            let stream = editor.stream_named(stream);
            stream.is_some_and(|stream| emptied.contains(&stream))
        })
    };
    let filed = its(editor).unwrap_or_default().into_iter();
    let gone = filed.filter(|(_, file)| is_one(file));
    let gone = crate::sort::set(gone.map(|(name, _)| decode_text_string(&name)));
    let gone: Vec<&str> = gone.iter().map(String::as_str).collect();
    // One that something else has as well stays there, with nothing in it.
    let _ = editor.detach_files(&gone);
}

/// Takes in what a document says.
#[derive(Default)]
struct Indexing {
    /// What says each word, by what stands for that.
    said: HashMap<u64, Vec<Holder>>,
    /// What each of those is.
    holders: HashMap<Holder, At>,
    /// The words that anything drawn was said to be (14.9.4).
    texts: HashSet<u64>,
    /// What is at hand.
    holder: Option<(Holder, At)>,
    /// The pages of the document.
    in_order: HashSet<u32>,
    met: HashSet<u32>,
    /// What there is to go over yet: that of which it is known what it is, and what else there
    /// is, which may be a part of the first by another way.
    waiting: [Vec<(ObjRef, At)>; 2],
    /// What the files are called whose streams were met.
    files: HashMap<u32, String>,
    /// The procedures of the fonts that were met and that have fonts to show text in, each
    /// with the resources of its own.
    procedures: BTreeMap<ObjRef, Dict>,
    unread: Vec<Unread>,
}

impl Indexing {
    fn next(&mut self) -> Option<(ObjRef, At)> {
        loop {
            let [known, others] = &mut self.waiting;
            let (named, at) = known.pop().or_else(|| others.pop())?;
            if self.met.insert(named.num) {
                return Some((named, at));
            }
        }
    }

    /// Reads what `holder` says that stands at `at`.
    fn reads(&mut self, editor: &DocumentEditor, (holder, at): (Holder, At)) {
        self.holder = Some((holder, at));
        hear(editor, (holder, at), self);
    }

    /// Goes over whatever there is to go over yet.
    fn goes_on(&mut self, editor: &mut DocumentEditor, shares: &mut Shares, files: &mut Reading) {
        let mut undrawn: Vec<ObjRef> = Vec::new();
        while let Some((named, at)) = self.next() {
            let Ok(object) = Resolve::get(editor, named) else {
                continue;
            };
            // One that the editor wrote is handed out as its dictionary.
            let is_stream = Resolve::is_stream(editor, named);
            let at = match object.as_dict() {
                Some(_) if is_stream && at.kind == Kind::States => At::a(Kind::Drawn),
                Some(dict) => at.shown(editor, dict),
                None => at,
            };
            let is_page = object.as_dict().is_some() && !is_stream;
            let is_content = || {
                let dict = object.as_dict();
                is_stream && dict.is_some_and(|dict| is_content(editor, dict))
            };
            let (has_content, is_drawn) = match at.kind {
                Kind::Page if is_page => (!self.in_order.contains(&named.num), false),
                Kind::Procedure if is_stream => (true, true),
                Kind::Drawn if is_content() => (true, !shares.is_undrawn(editor, named)),
                _ => (false, false),
            };
            if has_content && !is_drawn {
                undrawn.push(named);
            }
            if has_content {
                let lists = match is_drawn {
                    true => At::a(Kind::Drawn),
                    false => At::says(Place::OtherText, Sort::Content),
                };
                self.reads(editor, (Holder::Content(named), lists));
            }
            self.reads(editor, (Holder::Object(named), at));
            if !is_stream || matches!(at.kind, Kind::Drawn | Kind::Procedure) {
                continue;
            }
            let data = unpacked(editor, named);
            let is_whole = if at.sort == Sort::File {
                let mut said = BTreeSet::new();
                let is_whole = data.is_some_and(|data| files.reads(&data, &mut said));
                // One that has the words every text has says nothing of this.
                said.retain(|word| is_telling(*word));
                self.takes(said);
                is_whole
            } else {
                let is_whole = data.is_some() || !is_text_there(at);
                let said = data.and_then(|data| text_in_a_stream(&data, at));
                if let Some(said) = said {
                    text_after(&said, at, self);
                }
                is_whole
            };
            if !is_whole {
                let name = self.files.get(&named.num).cloned().unwrap_or_default();
                self.unread.push(Unread { named, at, name });
            }
        }
        let alone = undrawn.into_iter().map(|named| {
            let content = content_of(editor, named);
            if content.iter().any(|part| unpacked(editor, *part).is_none()) {
                let at = At::says(Place::OtherText, Sort::Content);
                let name = String::new();
                self.unread.push(Unread { named, at, name });
            }
            let said = match Resolve::is_stream(editor, named) {
                true => words_alone(editor, named),
                false => words_of(editor, named),
            };
            (named, Kind::Drawn, said)
        });
        let mut alone: Vec<(ObjRef, Kind, BTreeSet<u64>)> = alone.collect();
        let procedures = std::mem::take(&mut self.procedures);
        let unshown = unshown(editor, &procedures).into_iter();
        alone.extend(unshown.map(|(named, said)| (named, Kind::Procedure, said)));
        for (named, kind, mut said) in alone {
            said.retain(|word| is_telling(*word));
            let at = At {
                kind,
                ..At::says(Place::OtherText, Sort::Content)
            };
            self.holder = Some((Holder::Object(named), at));
            self.takes(said);
        }
    }

    /// Whether anything that is drawn yet is said to be a text with `word` in it.
    fn is_a_text_yet(&self, editor: &DocumentEditor, word: u64) -> bool {
        let mut seeking = Seeking {
            word,
            is_found: false,
        };
        let holders = self.said.get(&word).filter(|_| self.texts.contains(&word));
        holders.into_iter().flatten().any(|holder| {
            let at = self.holders.get(holder);
            if let Some(at) = at.filter(|at| at.sort != Sort::Content) {
                hear(editor, (*holder, *at), &mut seeking);
            }
            seeking.is_found
        })
    }

    /// What is at hand says `words`.
    fn takes(&mut self, words: BTreeSet<u64>) {
        let Some((holder, at)) = self.holder.filter(|_| !words.is_empty()) else {
            return;
        };
        self.holders.insert(holder, at);
        for word in words {
            let holders = self.said.entry(word).or_default();
            if holders.last() != Some(&holder) {
                holders.push(holder);
            }
        }
    }
}

impl Hearing for Indexing {
    fn hears(&mut self, at: At, said: &str) -> Vec<Range<usize>> {
        let words = numbers_in(said);
        if at.sort == Sort::Replacement {
            self.texts.extend(&words);
        }
        self.takes(words);
        Vec::new()
    }

    fn calls(&mut self, _: At, name: &[u8]) -> Option<Vec<u8>> {
        self.takes(numbers_in(&text_of(name).0));
        None
    }

    fn meets(&mut self, named: ObjRef, at: At) {
        // A page of the document is gone over as one, wherever else it is met.
        let is_known_already = at.kind != Kind::Page && self.in_order.contains(&named.num);
        let is_new = !is_known_already && !self.met.contains(&named.num);
        if at.sort != Sort::Content && is_new {
            let is_known = !matches!(at.kind, Kind::Other | Kind::Unknown);
            self.waiting[usize::from(!is_known)].push((named, at));
        }
    }

    fn meets_dict(&mut self, editor: &DocumentEditor, dict: &Dict, at: At) {
        let entry = |of: &Dict, key: &[u8]| Resolve::resolve_key(editor, of, editor.intern(key));
        let streams = |key: &[u8]| -> Vec<ObjRef> {
            let of = entry(dict, key);
            let of = of.as_dict().into_iter().flat_map(Dict::iter);
            of.filter_map(|(_, stream)| editor.stream_named(stream))
                .collect()
        };
        match at.kind {
            Kind::File => {
                let names = [&b"UF"[..], b"F"].map(|key| entry(dict, key));
                let name = names.iter().find_map(|name| name.as_string());
                let name = name.map(|name| decode_text_string(&name.bytes));
                for stream in streams(b"EF") {
                    let name = || name.clone().unwrap_or_default();
                    self.files.entry(stream.num).or_insert_with(name);
                }
            }
            Kind::Font => {
                let resources = entry(dict, b"Resources");
                let has_fonts = |own: &&Dict| own.contains_key(editor.intern(b"Font"));
                if let Some(own) = resources.as_dict().filter(has_fonts) {
                    let its = streams(b"CharProcs").into_iter();
                    self.procedures
                        .extend(its.map(|procedure| (procedure, own.clone())));
                }
            }
            _ => {}
        }
    }
}

/// Looks for a word in what anything drawn is said to be (14.9.4).
struct Seeking {
    word: u64,
    is_found: bool,
}

impl Hearing for Seeking {
    fn hears(&mut self, at: At, said: &str) -> Vec<Range<usize>> {
        self.is_found |= at.sort == Sort::Replacement && numbers_in(said).contains(&self.word);
        Vec::new()
    }

    fn calls(&mut self, _: At, _: &[u8]) -> Option<Vec<u8>> {
        None
    }

    fn meets(&mut self, _: ObjRef, _: At) {}
}

/// Takes out what is residue.
struct Scrubbing<'a> {
    residue: &'a HashSet<u64>,
    said: &'a HashMap<u64, Vec<Holder>>,
    names: &'a mut BTreeMap<String, String>,
    leave: &'a Residue,
    report: &'a mut RedactionReport,
    /// Whether a name tree has a key that goes.
    renames_trees: bool,
    drops_other_form: bool,
    /// The files that have nothing in them any more.
    emptied: Vec<ObjRef>,
}

impl Scrubbing<'_> {
    /// Whether what stands in `place` is left, and where it is counted that some went.
    fn of(&mut self, place: Place) -> (bool, &mut usize) {
        let (leave, scrubbed) = (self.leave, &mut self.report.scrubbed);
        match place {
            Place::AnnotationText => (leave.annotation_text, &mut scrubbed.annotation_text),
            Place::FieldValues => (leave.field_values, &mut scrubbed.field_values),
            Place::Marks => (leave.structure, &mut scrubbed.marks),
            Place::Structure => (leave.structure, &mut scrubbed.elements),
            Place::Outline => (leave.outline, &mut scrubbed.outline),
            Place::Destinations => (leave.destinations, &mut scrubbed.destinations),
            Place::Attachments => (leave.attachments, &mut scrubbed.attachments),
            Place::Metadata => (leave.metadata, &mut scrubbed.metadata),
            Place::PrivateData => (leave.private_data, &mut scrubbed.private_data),
            Place::OtherText => (leave.other_text, &mut scrubbed.other_text),
        }
    }

    /// The places of `said` that go, of what stands in `place`.
    fn gone(&mut self, place: Place, said: &str, is_named: bool) -> Vec<Range<usize>> {
        let residue = self.residue;
        let (is_left, count) = self.of(place);
        if is_left {
            return Vec::new();
        }
        let gone = residue_in(said, is_named, |word| residue.contains(&word));
        *count += usize::from(!gone.is_empty());
        gone
    }

    /// What is to be the name of what is called `name` and stands in `place`, where that is
    /// another: each word that goes of it has one that stands for it wherever it does.
    fn calls_another(&mut self, place: Place, name: &[u8]) -> Option<Vec<u8>> {
        let (said, encoding) = text_of(name);
        // A field is named by those that it is in as well, each of which says its own
        // (12.7.3.2).
        let parts: Vec<&str> = match place {
            Place::FieldValues => said.split('.').collect(),
            _ => vec![&said],
        };
        let mut is_same = true;
        let mut left: Vec<String> = Vec::with_capacity(parts.len());
        for part in parts {
            let residue = self.residue;
            let (is_left, _) = self.of(place);
            let gone = match is_left {
                true => Vec::new(),
                false => residue_in(part, true, |word| residue.contains(&word)),
            };
            is_same &= gone.is_empty();
            let mut names = |word: &str| self.name_for(word);
            let mut out = String::with_capacity(part.len());
            let mut kept = 0;
            for place in gone {
                out.push_str(part.get(kept..place.start).unwrap_or_default());
                out.push_str(&names(part.get(place.clone()).unwrap_or_default()));
                kept = place.end;
            }
            out.push_str(part.get(kept..).unwrap_or_default());
            left.push(out);
        }
        if is_same {
            return None;
        }
        *self.of(place).1 += 1;
        let left = left.join(".");
        Some(match encoding {
            Encoding::Utf8 => left.into_bytes(),
            Encoding::Stated => {
                // In what it was written in: the same name says the same wherever it stands.
                let is_utf8 = name.starts_with(b"\xef\xbb\xbf");
                let is_utf16 = name.starts_with(b"\xfe\xff") || name.starts_with(b"\xff\xfe");
                match (is_utf8, is_utf16) {
                    (true, _) => [&b"\xef\xbb\xbf"[..], left.as_bytes()].concat(),
                    (_, true) => {
                        let units = left.encode_utf16().flat_map(u16::to_be_bytes);
                        b"\xfe\xff".iter().copied().chain(units).collect()
                    }
                    _ => encode_text_string(&left, (1, 7)).bytes,
                }
            }
        })
    }

    /// What stands for `word` in every name, which nothing else in the document says.
    fn name_for(&mut self, word: &str) -> String {
        if let Some(name) = self.names.get(word) {
            return name.clone();
        }
        let mut nth = self.names.len();
        let name = loop {
            let mut name = String::from(REDACTED);
            let mut left = nth;
            loop {
                name.push(char::from(b'a' + (left % 26) as u8));
                left /= 26;
                if left == 0 {
                    break;
                }
            }
            let is_said = |word: &u64| self.said.contains_key(word);
            if !numbers_in(&name).iter().any(is_said) {
                break name;
            }
            nth += 1;
        };
        self.names.insert(word.to_owned(), name.clone());
        name
    }

    /// Has `named`, which stands at `at` and is a file or content that nothing draws, be
    /// empty.
    fn empties(&mut self, editor: &mut DocumentEditor, named: ObjRef, at: At) {
        let (is_left, count) = self.of(at.place);
        if is_left {
            return;
        }
        *count += 1;
        let held = editor.get(named);
        let Some(dict) = held.as_ref().and_then(Object::as_dict) else {
            return;
        };
        if !Resolve::is_stream(editor, named) {
            // A page that is none of the document's.
            let contents = editor.intern(b"Contents");
            let left = dict.iter().filter(|(key, _)| *key != contents);
            editor.put_stated(named, Object::Dict(left.cloned().collect()));
            return;
        }
        let of_the_bytes = [&b"Params"[..], b"DL"].map(|key| editor.intern(key));
        let dict = plain_stream_dict(editor, dict);
        let dict = dict.iter().filter(|(key, _)| !of_the_bytes.contains(key));
        // The procedure of a glyph is one of what is no wider than nothing.
        let data = match at.kind {
            Kind::Procedure => b"0 0 d0".to_vec(),
            _ => Vec::new(),
        };
        let dict = dict.cloned().collect();
        editor.put_stream_stated(named, StreamData { dict, data });
        if at.place == Place::Attachments {
            self.emptied.push(named);
        }
    }
}

impl Hearing for Scrubbing<'_> {
    fn hears(&mut self, at: At, said: &str) -> Vec<Range<usize>> {
        self.gone(at.place, said, at.sort == Sort::Address)
    }

    fn calls(&mut self, at: At, name: &[u8]) -> Option<Vec<u8>> {
        if at.kind == Kind::Tree {
            self.renames_trees = true;
            return None;
        }
        self.calls_another(at.place, name)
    }

    fn meets(&mut self, _: ObjRef, _: At) {}
}
