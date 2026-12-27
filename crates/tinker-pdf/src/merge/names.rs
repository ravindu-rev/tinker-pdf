//! The renaming policy: one for every name a merge finds taken.
//!
//! - A name keeps its bytes unless it is taken: unless the joined document has
//!   it for something else already.
//! - The same thing under the same name is one thing, and nothing is renamed.
//! - A taken name is renamed in the source, never in the document.
//! - A name that something says and that names nothing goes on naming nothing:
//!   it is not left to another document's thing of that name.
//!
//! What a source has is held against the last thing the same name was given to
//! as well as against the first, so that a hundred documents that agree with
//! each other and not with the first share one new name.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use tinker_pdf_cos::{decode_text_string, encode_text_string, Object, PdfString};

/// What a source's name is called in the joined document where the name is
/// taken.
///
/// ```
/// # use tinker_pdf::{Dict, Document, DocumentBuilder, DestKind, Merge, MergeOptions, Renaming};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_named_destination(b"intro", 0, DestKind::Fit);
/// # let document = Document::open(builder.finish())?;
/// // Two documents with a place that is called `intro`, and what the second one's is then.
/// let renamed = |renaming: Renaming| -> Result<String, Box<dyn std::error::Error>> {
///     let mut editor = document.editor();
///     let options = MergeOptions { renaming, ..MergeOptions::default() };
///     let mut merge = Merge::new(&mut editor, options);
///     merge.append(&document, "annex")?;
///     Ok(merge.finish().renamed[0].new_text())
/// };
/// assert_eq!(renamed(Renaming::Numbered)?, "intro_2");
/// assert_eq!(renamed(Renaming::Named)?, "annex_intro");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Renaming {
    /// Itself with a number after it: `chapter` is `chapter_2`, or has the next
    /// number that neither the documents put in so far nor its own uses.
    #[default]
    Numbered,
    /// Itself with its document's name before it: `chapter` of a document put
    /// in as `annex` is `annex_chapter`, and is numbered where that is taken
    /// too. The names of a document put in under no name are numbered.
    Named,
}

/// What a name is a name of.
///
/// ```
/// # use tinker_pdf::{DestKind, Document, DocumentBuilder, EmbeddedFile, Merge, NameKind};
/// # let document = |data: &[u8]| -> Result<Document, Box<dyn std::error::Error>> {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(200.0, 100.0, |_| {});
/// #     builder.add_named_destination(b"intro", 0, DestKind::Fit);
/// #     let mut editor = Document::open(builder.finish())?.editor();
/// #     let (name, filename) = ("data".to_string(), "data.csv".to_string());
/// #     let data = data.to_vec();
/// #     editor.attach_file(&EmbeddedFile { name, filename, data, ..EmbeddedFile::default() })?;
/// #     Ok(Document::open(editor.save(&Default::default()))?)
/// # };
/// # let mut editor = document(b"1")?.editor();
/// # let mut merge = Merge::new(&mut editor, Default::default());
/// # merge.append(&document(b"2")?, "annex")?;
/// # let merged = merge.finish();
/// // Which of the files that a document came with are called something else now.
/// let files = merged.renamed.iter().filter(|renamed| renamed.kind == NameKind::EmbeddedFile);
/// assert_eq!(files.map(|file| file.new_text()).collect::<Vec<_>>(), ["data_2"]);
/// assert!(merged.renamed.iter().any(|renamed| renamed.kind == NameKind::Destination));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NameKind {
    /// A destination (12.3.2.3), which links, outline items and actions say.
    Destination,
    /// An embedded file (7.11.4).
    EmbeddedFile,
    /// A script that runs as the document opens (12.6.4.16).
    Script,
    /// An appearance stream filed by name.
    Appearance,
    /// A page a form names (12.7.6).
    Page,
    /// An invisible page a form makes pages of (12.7.6).
    Template,
    /// A rendition (13.2.3).
    Rendition,
    /// An alternate presentation (13.5).
    Presentation,
    /// A form's field (12.7.3.2): the first part of its name, before the first
    /// full stop, which every field in it has.
    Field,
    /// A default resource of a form (12.7.2), by its category: `Font`.
    Resource(String),
    /// A type of structure element that is not a standard one (14.7.3).
    StructureType,
    /// A class of attributes of structure elements (14.7.6.2).
    AttributeClass,
    /// What tells a structure element from every other (14.7.2).
    ElementId,
    /// A configuration of a document's layers (8.11.4.3).
    LayerConfiguration,
    /// What another tree holds, by the key that the dictionary it is in has for
    /// it: one of the name dictionary's (7.7.4), or the parent tree of the
    /// structure (14.7.4.4).
    Other(String),
}

impl fmt::Display for NameKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NameKind::Destination => "destination",
            NameKind::EmbeddedFile => "embedded file",
            NameKind::Script => "script",
            NameKind::Appearance => "appearance",
            NameKind::Page => "page",
            NameKind::Template => "template",
            NameKind::Rendition => "rendition",
            NameKind::Presentation => "presentation",
            NameKind::Field => "field",
            NameKind::Resource(category) => return write!(f, "/{category} resource"),
            NameKind::StructureType => "structure type",
            NameKind::AttributeClass => "attribute class",
            NameKind::ElementId => "structure element",
            NameKind::LayerConfiguration => "layer configuration",
            NameKind::Other(key) => return write!(f, "/{key} entry"),
        })
    }
}

/// A name of one document that is another in the joined one, because something
/// else there had it.
///
/// ```
/// # use tinker_pdf::{DestKind, Document, DocumentBuilder, Merge, Renamed};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_named_destination(b"intro", 0, DestKind::Fit);
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// # let mut merge = Merge::new(&mut editor, Default::default());
/// # merge.append(&document, "annex")?;
/// # let merged = merge.finish();
/// // What whoever links to a place of the second document from outside has to say now.
/// let renamed: &Renamed = &merged.renamed[0];
/// assert_eq!(renamed.document, 1);
/// assert_eq!((renamed.old_text().as_str(), renamed.new_text().as_str()), ("intro", "intro_2"));
/// assert_eq!(renamed.to_string(), "destination \"intro\" is \"intro_2\"");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renamed {
    /// Whose name it is: 1 for the first document put in, 2 for the second, and
    /// 0 for the one they were put into, of which only a structure type is
    /// renamed, that another document has for a standard one or a namespace's.
    pub document: usize,
    /// What it is a name of.
    pub kind: NameKind,
    /// The name in its own document: its bytes, but a field's and a layer
    /// configuration's, which is the text its bytes say, in UTF-8.
    pub old: Vec<u8>,
    /// The name in the joined one.
    pub new: Vec<u8>,
}

impl Renamed {
    /// The name in its own document, as text.
    #[must_use]
    pub fn old_text(&self) -> String {
        Spelled::of(&self.kind).text(&self.old)
    }

    /// The name in the joined document, as text.
    #[must_use]
    pub fn new_text(&self) -> String {
        Spelled::of(&self.kind).text(&self.new)
    }
}

impl fmt::Display for Renamed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (old, new) = (self.old_text(), self.new_text());
        write!(f, "{} {old:?} is {new:?}", self.kind)
    }
}

/// What a name is written as, which what is added to it is written as too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Spelled {
    /// A string, which a reader shows as text (7.9.2.2).
    Text,
    /// A name object, whose bytes are UTF-8 where they are text (7.3.5).
    Name,
    /// Part of a string: the text it is, in UTF-8.
    Part,
}

impl Spelled {
    fn of(kind: &NameKind) -> Spelled {
        match kind {
            NameKind::Destination
            | NameKind::EmbeddedFile
            | NameKind::Script
            | NameKind::Appearance
            | NameKind::Page
            | NameKind::Template
            | NameKind::Rendition
            | NameKind::Presentation
            | NameKind::ElementId
            | NameKind::Other(_) => Spelled::Text,
            NameKind::Resource(_) | NameKind::StructureType | NameKind::AttributeClass => {
                Spelled::Name
            }
            NameKind::Field | NameKind::LayerConfiguration => Spelled::Part,
        }
    }

    fn text(self, name: &[u8]) -> String {
        match self {
            Spelled::Text => decode_text_string(name),
            Spelled::Name | Spelled::Part => String::from_utf8_lossy(name).into_owned(),
        }
    }
}

/// How many bytes a name object has at most (Table C.1).
const MAX_NAME: usize = 127;

/// How a source's names are called where they are taken.
#[derive(Clone, Debug)]
pub(super) struct Call {
    pub(super) renaming: Renaming,
    /// What the source is called.
    pub(super) label: Arc<str>,
    pub(super) spelled: Spelled,
}

/// The names of one kind that the joined document uses.
#[derive(Debug, Default)]
pub(super) struct Names {
    /// Each, with whether it names something that what says it and has nothing
    /// of the name does not mean.
    used: HashMap<Vec<u8>, bool>,
    /// What each taken name was last renamed to.
    given: HashMap<Vec<u8>, Vec<u8>>,
    /// The number each name is tried with next.
    next: HashMap<Vec<u8>, u64>,
}

impl Names {
    /// Whether `name` names something that what says it and has nothing of the
    /// name does not mean.
    fn has(&self, name: &[u8]) -> bool {
        self.used.get(name) == Some(&true)
    }

    /// Whether `name` is in use: it names something, or something says it.
    pub(super) fn is_used(&self, name: &[u8]) -> bool {
        self.used.contains_key(name)
    }

    /// Notes that `name` names something.
    pub(super) fn take(&mut self, name: &[u8]) {
        self.used.insert(name.to_vec(), true);
    }

    /// Notes that something says `name`, whatever it names.
    pub(super) fn say(&mut self, name: &[u8]) {
        self.used.entry(name.to_vec()).or_insert(false);
    }

    /// Notes that `name` names what is meant by it where nothing has the name.
    pub(super) fn pass(&mut self, name: &[u8]) {
        self.used.insert(name.to_vec(), false);
    }

    /// Notes that nothing has `name` any more, nor says it.
    pub(super) fn free(&mut self, name: &[u8]) {
        self.used.remove(name);
    }

    /// Has `name`, which names nothing here, be free for what is meant by it
    /// where nothing has the name.
    pub(super) fn unsay(&mut self, name: &[u8]) {
        if !self.has(name) {
            self.used.remove(name);
        }
    }

    /// A name for `name`, which is taken, to be called instead: one that is not
    /// in use here nor is `theirs`, one that its own document has.
    pub(super) fn fresh(
        &mut self,
        name: &[u8],
        call: &Call,
        theirs: &dyn Fn(&[u8]) -> bool,
    ) -> Vec<u8> {
        let free = |names: &Names, name: &[u8]| !names.is_used(name) && !theirs(name);
        let named = match call.renaming {
            Renaming::Named if !call.label.is_empty() => {
                let named = extended(name, &format!("{}_", call.label), "", call.spelled);
                // One that is longer than a name can be is numbered.
                let fits = call.spelled != Spelled::Name || named.len() <= MAX_NAME;
                fits.then_some(named)
            }
            _ => None,
        };
        if let Some(named) = named.as_ref().filter(|named| free(self, named)) {
            return named.clone();
        }
        let base = named.unwrap_or_else(|| name.to_vec());
        loop {
            let next = self.next.entry(base.clone()).or_insert(2);
            let new = extended(&base, "", &format!("_{next}"), call.spelled);
            *next += 1;
            if free(self, &new) {
                return new;
            }
        }
    }

    /// What `name`, one of a source's, is called here, and whether what it
    /// names is here already; `same` says of a name here whether that is so.
    pub(super) fn settle(
        &mut self,
        name: &[u8],
        call: &Call,
        theirs: &dyn Fn(&[u8]) -> bool,
        same: &dyn Fn(&[u8]) -> bool,
    ) -> (Vec<u8>, bool) {
        if !self.is_used(name) {
            self.take(name);
            return (name.to_vec(), false);
        }
        let given = self.given.get(name).map(Vec::as_slice);
        if let Some(here) = [Some(name), given].into_iter().flatten().find(|n| same(n)) {
            return (here.to_vec(), true);
        }
        let new = self.fresh(name, call, theirs);
        self.take(&new);
        self.given.insert(name.to_vec(), new.clone());
        (new, false)
    }
}

/// `name` with `front` before it and `back` after, both written as it is: the
/// bytes of the name stay as they are, but where it is a string that cannot
/// hold a character added to it, which is then written over in one that can.
fn extended(name: &[u8], front: &str, back: &str, spelled: Spelled) -> Vec<u8> {
    const UTF_16: &[u8] = &[0xFE, 0xFF];
    const UTF_8: &[u8] = &[0xEF, 0xBB, 0xBF];
    let utf_16 = |text: &str| -> Vec<u8> {
        let units = text.encode_utf16();
        units.flat_map(u16::to_be_bytes).collect()
    };
    if spelled != Spelled::Text {
        return [front.as_bytes(), name, back.as_bytes()].concat();
    }
    if let Some(text) = name.strip_prefix(UTF_16) {
        return [UTF_16, &utf_16(front), text, &utf_16(back)].concat();
    }
    if let Some(text) = name.strip_prefix(UTF_8) {
        return [UTF_8, front.as_bytes(), text, back.as_bytes()].concat();
    }
    // PDFDocEncoding, where every character added has a code there, which a
    // string in hexadecimal does not say.
    let [before, after] = [front, back].map(|text| encode_text_string(text, (1, 7)));
    if before.hex || after.hex {
        let text = format!("{front}{}{back}", decode_text_string(name));
        return encode_text_string(&text, (1, 7)).bytes;
    }
    [&before.bytes[..], name, &after.bytes].concat()
}

/// The first part of a field's name, which has a full stop between its parts
/// (12.7.3.2).
pub(super) fn first_part(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

/// `name`, whose first part is `old`, with `new`, which is `old` with something
/// added, for it. Its bytes stay but where there is more of it than
/// that, since what is added may be in another encoding than it is.
pub(super) fn retitled(name: &PdfString, old: &str, new: &str) -> PdfString {
    let text = decode_text_string(&name.bytes);
    let added = new.find(old).map(|at| new.split_at(at));
    let added = added.and_then(|(front, rest)| Some((front, rest.strip_prefix(old)?)));
    match added {
        Some((front, back)) if text == old => PdfString {
            bytes: extended(&name.bytes, front, back, Spelled::Text),
            hex: name.hex,
        },
        _ => {
            let rest = text.strip_prefix(old).unwrap_or_default();
            encode_text_string(&format!("{new}{rest}"), (1, 7))
        }
    }
}

/// `value`, which says something by its name or is an array of what does, with
/// each name as `rule` has it; `None` where every one stays. `read` reads one
/// that is an object of its own.
pub(super) fn each_said(
    value: &Object,
    read: &dyn Fn(&Object) -> Arc<Object>,
    rule: &dyn Fn(&Object) -> Option<Object>,
) -> Option<Object> {
    let Some(items) = value.as_array() else {
        return rule(value);
    };
    let mut new: Option<Vec<Object>> = None;
    for (at, item) in items.iter().enumerate() {
        let Some(name) = rule(&read(item)) else {
            continue;
        };
        let new = new.get_or_insert_with(|| items.to_vec());
        if let Some(item) = new.get_mut(at) {
            *item = name;
        }
    }
    new.map(Object::Array)
}

/// What a table has under each name: a name tree's entries, or a dictionary's.
pub(super) type Entries = Vec<(Vec<u8>, Object)>;

/// What the joined document has under one key that others have a table of names
/// under: a tree of its name dictionary, or a category of default resources.
pub(super) enum Held {
    Named {
        names: Names,
        table: Table,
    },
    /// Something that is no table, with whether it is a source's.
    Whole {
        value: Object,
        new: bool,
    },
}

impl Held {
    /// The document's `entries`, which can be `most`.
    pub(super) fn named(entries: Entries, most: usize) -> Held {
        let table = Table::of(entries, most);
        let mut names = Names::default();
        table.name(&mut names);
        Held::Named { names, table }
    }
}

/// What the joined document has under each name of one table.
#[derive(Debug, Default)]
pub(super) struct Table {
    /// The document's entries before each source's.
    entries: Entries,
    /// Where in them each name's is.
    at: HashMap<Vec<u8>, usize>,
    /// How many are the document's.
    own: usize,
    /// How many the table can have.
    most: usize,
    /// Whether they are other than what the document says.
    changed: bool,
}

impl Table {
    /// The document's, whose reader stops at `most` entries and takes the first
    /// of two of one name.
    pub(super) fn of(entries: Entries, most: usize) -> Table {
        let mut table = Table {
            most,
            ..Table::default()
        };
        for (name, value) in entries {
            if !table.at.contains_key(&name) {
                table.at.insert(name.clone(), table.entries.len());
                table.entries.push((name, value));
            }
        }
        table.own = table.entries.len();
        table
    }

    /// Notes each name it has.
    pub(super) fn name(&self, names: &mut Names) {
        for (name, _) in &self.entries {
            names.take(name);
        }
    }

    /// Whether `count` more entries can be added. None can to a table that was
    /// read to its limit, which may have had more.
    pub(super) fn has_room(&self, count: usize) -> bool {
        self.own < self.most && self.entries.len() + count <= self.most
    }

    /// Adds `value` as `name`, which is not here yet; false where there is no
    /// room for it.
    pub(super) fn add(&mut self, name: Vec<u8>, value: Object) -> bool {
        let room = self.has_room(1);
        if room {
            self.changed = true;
            self.at.insert(name.clone(), self.entries.len());
            self.entries.push((name, value));
        }
        room
    }

    /// What `name` stands for.
    pub(super) fn get(&self, name: &[u8]) -> Option<&Object> {
        let at = self.at.get(name)?;
        self.entries.get(*at).map(|(_, value)| value)
    }

    /// Has `name` stand for `value` instead; false where the table was read to
    /// its limit, so that it cannot be written again.
    pub(super) fn set(&mut self, name: &[u8], value: Object) -> bool {
        let entry = self.at.get(name).and_then(|at| self.entries.get_mut(*at));
        match entry.filter(|_| self.own < self.most) {
            Some((_, held)) => {
                *held = value;
                self.changed = true;
                true
            }
            None => false,
        }
    }

    /// Has each entry of the document's own be what `rule` makes of it, where
    /// that is not what it is and the table can be written again.
    pub(super) fn change_own(&mut self, rule: impl Fn(&Object) -> Option<Object>) {
        if self.own >= self.most {
            return;
        }
        for (_, value) in self.entries.iter_mut().take(self.own) {
            if let Some(new) = rule(value) {
                *value = new;
                self.changed = true;
            }
        }
    }

    /// The entries, where they are not what the document says.
    pub(super) fn changed(self) -> Option<Entries> {
        self.changed.then_some(self.entries)
    }
}

/// What a document's names of one kind are called here, for what it says by them
/// as its objects are read.
#[derive(Debug, Default)]
pub(super) struct Sayings {
    /// What each name that names something there is called.
    here: HashMap<Vec<u8>, Vec<u8>>,
    /// How the names are called; `None` for the document's own, which stay.
    call: Option<Call>,
    lent: Mutex<Lent>,
}

/// The names of the joined document while one that is put in it is being read.
#[derive(Debug, Default)]
struct Lent {
    names: Names,
    /// What those that name nothing there are called, where they would name
    /// something here.
    lost: HashMap<Vec<u8>, Vec<u8>>,
}

impl Sayings {
    /// Those of a source whose names are called as `here` has them, in a
    /// document that uses `names`.
    pub(super) fn of(here: HashMap<Vec<u8>, Vec<u8>>, call: Call, names: Names) -> Sayings {
        Sayings {
            here,
            call: Some(call),
            ..Sayings::own(names)
        }
    }

    /// Those of the document itself, which only hears what it says.
    pub(super) fn own(names: Names) -> Sayings {
        let lost = HashMap::new();
        Sayings {
            lent: Mutex::new(Lent { names, lost }),
            ..Sayings::default()
        }
    }

    /// Whether `name` names something there.
    pub(super) fn names(&self, name: &[u8]) -> bool {
        self.here.contains_key(name)
    }

    /// What `name`, which something says there, is called here; `None` where
    /// that is what it is.
    pub(super) fn called(&self, name: &[u8]) -> Option<Vec<u8>> {
        if let Some(here) = self.here.get(name) {
            return (here != name).then(|| here.clone());
        }
        let mut lent = self.lent.lock().unwrap_or_else(PoisonError::into_inner);
        let Lent { names, lost } = &mut *lent;
        let call = self.call.as_ref().filter(|_| names.has(name));
        let Some(call) = call else {
            names.say(name);
            return None;
        };
        if let Some(new) = lost.get(name) {
            return Some(new.clone());
        }
        let new = names.fresh(name, call, &|name| self.here.contains_key(name));
        names.say(&new);
        lost.insert(name.to_vec(), new.clone());
        Some(new)
    }

    /// The names of the joined document, those said and naming nothing among
    /// them, once everything has been read.
    pub(super) fn end(&self) -> Names {
        let mut lent = self.lent.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut lent.names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(renaming: Renaming, label: &str) -> Call {
        Call {
            renaming,
            label: label.into(),
            spelled: Spelled::Text,
        }
    }

    /// `name` renamed as a taken one is.
    fn renamed(names: &mut Names, name: &[u8], call: &Call, theirs: &[&[u8]]) -> String {
        let (new, here) = names.settle(name, call, &|name| theirs.contains(&name), &|_| false);
        assert!(!here);
        String::from_utf8(new).expect("ASCII")
    }

    /// The next number neither document uses, a name something says and that
    /// names nothing among them; and a number once given is not given again.
    #[test]
    fn a_taken_name_is_numbered_past_both_documents() {
        let mut names = Names::default();
        for name in [&b"a"[..], b"a_2", b"a_4"] {
            names.take(name);
        }
        names.say(b"a_5");
        let numbered = call(Renaming::Numbered, "annex");
        assert_eq!(renamed(&mut names, b"a", &numbered, &[b"a_3"]), "a_6");
        assert_eq!(renamed(&mut names, b"a", &numbered, &[]), "a_7");
        assert_eq!(renamed(&mut names, b"a_2", &numbered, &[]), "a_2_2");
        assert_eq!(renamed(&mut names, b"b", &numbered, &[]), "b");
        assert_eq!(renamed(&mut names, b"b", &numbered, &[]), "b_2");
    }

    #[test]
    fn a_taken_name_takes_its_documents_name() {
        let mut names = Names::default();
        names.take(b"a");
        names.take(b"b");
        let named = call(Renaming::Named, "annex");
        assert_eq!(renamed(&mut names, b"a", &named, &[]), "annex_a");
        assert_eq!(renamed(&mut names, b"a", &named, &[]), "annex_a_2");
        assert_eq!(
            renamed(&mut names, b"b", &named, &[b"annex_b"]),
            "annex_b_2"
        );
        // One with no name of its own is numbered.
        let nameless = call(Renaming::Named, "");
        assert_eq!(renamed(&mut names, b"a", &nameless, &[]), "a_2");
    }

    /// What is added is written as the name is, and the name's bytes stay but
    /// where its encoding has no code for what is added.
    #[test]
    fn a_name_keeps_its_bytes_and_its_encoding() {
        let text = |name: &[u8], front: &str| extended(name, front, "_2", Spelled::Text);
        assert_eq!(text(b"caf\xE9", "\u{e9}t\u{e9}_"), b"\xE9t\xE9_caf\xE9_2");
        assert_eq!(text(b"\xC3\xA9", ""), b"\xC3\xA9_2");
        assert_eq!(
            text(b"\xFE\xFF\x03\xB1", "\u{3b2}"),
            b"\xFE\xFF\x03\xB2\x03\xB1\0_\x002"
        );
        assert_eq!(
            text(b"\xEF\xBB\xBF\xCE\xB1", "\u{3b2}"),
            b"\xEF\xBB\xBF\xCE\xB2\xCE\xB1_2"
        );
        let wide = text(b"a", "\u{3b2}");
        assert_eq!(wide, b"\xFE\xFF\x03\xB2\0a\0_\x002");
        assert_eq!(decode_text_string(&wide), "\u{3b2}a_2");
        let name = extended(b"P\xCE\xB1", "\u{3b2}", "_2", Spelled::Name);
        assert_eq!(name, b"\xCE\xB2P\xCE\xB1_2");
    }

    /// A field's name is the text of its first part, and its bytes stay but where
    /// there is more of it, which a name of one part has not.
    #[test]
    fn a_field_is_called_by_the_first_part_of_its_name() {
        assert_eq!(["a.b.c", "a", "", ".b"].map(first_part), ["a", "a", "", ""]);
        let titled = |bytes: &[u8], old: &str, new: &str| {
            let hex = true;
            let bytes = bytes.to_vec();
            retitled(&PdfString { bytes, hex }, old, new)
        };
        let new = titled(b"\xE9", "\u{e9}", "x_\u{e9}_2");
        assert_eq!((&new.bytes[..], new.hex), (&b"x_\xE9_2"[..], true));
        let new = titled(b"\xFE\xFF\0a", "a", "a_2");
        assert_eq!(new.bytes, b"\xFE\xFF\0a\0_\x002");
        let new = titled(b"\xFE\xFF\0a\0.\x03\xB1", "a", "a_a");
        assert_eq!(decode_text_string(&new.bytes), "a_a.\u{3b1}");
        assert_eq!(titled(b"a.a", "a", "a_2").bytes, b"a_2.a");
    }

    /// A name object is not made longer than one can be: it has a number where
    /// its document's name does not fit.
    #[test]
    fn a_label_a_name_has_no_room_for_is_a_number() {
        let long = vec![b'n'; 120];
        for (label, spelled, expected) in [
            ("label_", Spelled::Name, [b"label__", &long[..]].concat()),
            ("label_x", Spelled::Name, [&long[..], b"_2"].concat()),
            ("label_x", Spelled::Text, [b"label_x_", &long[..]].concat()),
        ] {
            let mut names = Names::default();
            names.take(&long);
            let call = Call {
                spelled,
                ..call(Renaming::Named, label)
            };
            let (new, _) = names.settle(&long, &call, &|_| false, &|_| false);
            assert_eq!(new, expected, "{label}, {spelled:?}");
        }
    }

    /// A name that is what is meant by it where nothing has it is in use, and
    /// what says it and has nothing of the name says it still.
    #[test]
    fn a_name_that_means_what_is_there_goes_on_being_said() {
        let mut names = Names::default();
        names.pass(b"known");
        names.take(b"other");
        names.say(b"said");
        for name in [&b"known"[..], b"other", b"said"] {
            names.unsay(name);
        }
        let numbered = call(Renaming::Numbered, "");
        assert_eq!(renamed(&mut names, b"said", &numbered, &[]), "said");
        assert_eq!(renamed(&mut names, b"other", &numbered, &[]), "other_2");
        names.pass(b"known");
        let sayings = Sayings::of(HashMap::new(), numbered.clone(), names);
        assert_eq!(sayings.called(b"known"), None);
        assert_eq!(sayings.called(b"other"), Some(b"other_3".to_vec()));
        let mut names = sayings.end();
        assert_eq!(renamed(&mut names, b"known", &numbered, &[]), "known_2");
    }

    /// One thing under one name is one, and documents that agree with each
    /// other and not with the first share the name the first of them was given.
    #[test]
    fn documents_that_agree_share_a_name() {
        let entries = [
            (b"a".to_vec(), Object::Int(1)),
            (b"a".to_vec(), Object::Int(9)),
        ];
        let mut table = Table::of(entries.to_vec(), 4);
        let mut names = Names::default();
        table.name(&mut names);
        assert_eq!(table.get(b"a"), Some(&Object::Int(1)), "the first of two");
        let numbered = call(Renaming::Numbered, "");
        let mut put = |value: i64| {
            let value = Object::Int(value);
            let same = |name: &[u8]| table.get(name) == Some(&value);
            let (name, here) = names.settle(b"a", &numbered, &|_| false, &same);
            assert!(here || table.add(name.clone(), value));
            (String::from_utf8(name).expect("ASCII"), here)
        };
        let answer = |name: &str, here: bool| (name.to_string(), here);
        assert_eq!(put(1), answer("a", true));
        assert_eq!(put(2), answer("a_2", false));
        assert_eq!(put(2), answer("a_2", true));
        assert_eq!(put(3), answer("a_3", false));
        assert_eq!(put(3), answer("a_3", true));
        assert_eq!(put(1), answer("a", true));
        assert_eq!(table.changed().map(|entries| entries.len()), Some(3));
    }

    /// A table takes what it has room for, and one its reader stopped in takes
    /// nothing and is not written again: what it has past that is not known.
    #[test]
    fn a_table_read_to_its_limit_is_left_as_it_is() {
        let entry = |name: u8| (vec![name], Object::Int(i64::from(name)));
        let mut table = Table::of(vec![entry(1), entry(2)], 3);
        assert!(table.has_room(1) && !table.has_room(2));
        assert!(table.add(vec![3], Object::Null));
        assert!(!table.add(vec![4], Object::Null));
        assert!(table.set(&[1], Object::Null) && !table.set(&[4], Object::Null));

        let mut full = Table::of(vec![entry(1), entry(2)], 2);
        assert!(!full.has_room(0) && !full.set(&[1], Object::Null));
        full.change_own(|_| Some(Object::Null));
        assert_eq!(full.changed(), None);
    }

    /// A name that names nothing where it is said names nothing here, whatever
    /// another document has under it, and one that no document has stays.
    #[test]
    fn a_name_that_names_nothing_goes_on_naming_nothing() {
        let mut names = Names::default();
        for name in [&b"ours"[..], b"lost"] {
            names.take(name);
        }
        let here = HashMap::from([(b"ours".to_vec(), b"ours_2".to_vec())]);
        names.take(b"ours_2");
        let sayings = Sayings::of(here, call(Renaming::Numbered, ""), names);
        assert_eq!(sayings.called(b"ours"), Some(b"ours_2".to_vec()));
        for _ in 0..2 {
            assert_eq!(sayings.called(b"lost"), Some(b"lost_2".to_vec()));
            assert_eq!(sayings.called(b"nobody's"), None);
        }
        assert_eq!(sayings.called(b"ours_2"), Some(b"ours_2_2".to_vec()));
        // The next document's are not what these say.
        let mut names = sayings.end();
        let numbered = call(Renaming::Numbered, "");
        assert_eq!(
            renamed(&mut names, b"nobody's", &numbered, &[]),
            "nobody's_2"
        );
        assert_eq!(renamed(&mut names, b"lost_2", &numbered, &[]), "lost_2_2");
    }
}
