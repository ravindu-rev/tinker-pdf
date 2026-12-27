//! What an FDF file says beside the names and the values of its fields, read (12.7.7.3, Tables
//! 243 to 247).
//!
//! Whoever wrote the file has any number of entries name one object. What is copied is paid for
//! out of a room as large as the one for the names and the values, before it is copied. Once
//! something finds no room nothing further is read, so that none of it is gone through to be left
//! out.

use std::collections::HashMap;
use std::mem::size_of;
use std::sync::Arc;

use tinker_pdf_cos::appearance::IconFit;
use tinker_pdf_cos::embedded::embedded_stream;
use tinker_pdf_cos::{
    decode_text_string, CosDocument, Dict, FieldEvent, FlagChange, Object, Resolve,
};

use super::annotations;
use super::encoding::Encoding;
use super::encrypted::opened;
use super::file::{
    ButtonLooks, FdfData, FdfField, FdfFile, FdfNamedFile, FdfObject, FdfOption, FdfScripts,
};
use super::{file_name, held, read_opened, FormDataError, TextStreams, MAX_FORM_DATA_BYTES};
use crate::copies::{weight, Copies};

/// The entries of a field that are read here (Table 246).
const FIELD_KEYS: [&str; 13] = [
    "Ff", "SetFf", "ClrFf", "F", "SetF", "ClrF", "Opt", "RV", "AP", "APRef", "IF", "A", "AA",
];

/// Whether the entry `key` of a field is read here.
pub(super) fn is_of_a_field(key: &[u8]) -> bool {
    FIELD_KEYS.iter().any(|read| read.as_bytes() == key)
}

/// How much of an entry was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Read {
    All,
    Part,
    Nothing,
}

/// What is done on the events of an additional-actions dictionary, and whether that is all of
/// it.
type Events = (Vec<(FieldEvent, FdfObject)>, bool);

/// A file that is being read whole.
pub(super) struct Whole {
    pub(super) document: Arc<CosDocument>,
    /// What there is left of the room for all of this.
    pub(super) room: Copies,
    streams: TextStreams,
    /// The additional-actions dictionaries that are objects of their own, by their numbers.
    events: HashMap<u32, Option<Events>>,
    pub(super) file: FdfFile,
}

impl FdfFile {
    /// Reads an FDF file, all that [`FdfFile`] has a place for.
    ///
    /// What of the file is not read, or is not as the standard has it, is told by the
    /// [`FormData::warnings`](super::FormData::warnings) of [`FdfFile::data`]. What it says
    /// beside the names and the values of its fields has a room of
    /// [`MAX_FORM_DATA_BYTES`] of its own, and its annotations have the one that
    /// [`read_fdf_annotations`](super::read_fdf_annotations) gives them: what finds none is told
    /// as well, and does not have the file refused.
    ///
    /// # Errors
    ///
    /// As [`read_fdf`](super::read_fdf).
    pub fn read(bytes: &[u8]) -> Result<FdfFile, FormDataError> {
        FdfFile::read_by(bytes, None)
    }

    /// Reads an FDF file that is encrypted as a document is, by the `/Encrypt` entry of its
    /// trailer (7.6), with the user's or the owner's `password`. One that opens without a
    /// password is read whatever this is.
    ///
    /// The password is not kept. [`FdfFile::to_fdf`] writes what was read in the clear.
    ///
    /// ```
    /// # use tinker_pdf::form_data::{FdfFile, FormDataError};
    /// # use tinker_pdf::{CosDocument, DocumentEditor, Encryption, WriteOptions};
    /// # use std::sync::Arc;
    /// # let mut plain = FdfFile::default();
    /// # plain.status = Some("Thank you".to_string());
    /// # let encryption = Encryption {
    /// #     user_password: "open".into(),
    /// #     owner_password: "own".into(),
    /// #     permissions: -1,
    /// #     entropy: [7; 48],
    /// # };
    /// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(plain.to_fdf())?));
    /// # let encryption = Some(encryption);
    /// # let sealed = editor.save(&WriteOptions { encryption, ..WriteOptions::default() });
    /// assert_eq!(FdfFile::read(&sealed), Err(FormDataError::Encrypted));
    /// let wrong = FdfFile::read_with_password(&sealed, "guess");
    /// assert_eq!(wrong, Err(FormDataError::WrongPassword));
    /// let file = FdfFile::read_with_password(&sealed, "open")?;
    /// assert_eq!(file.status.as_deref(), Some("Thank you"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`FdfFile::read`], and [`FormDataError::WrongPassword`] for
    /// [`FormDataError::Encrypted`]: a file says which passwords are its own (7.6.3.4), so that
    /// one that is refused is wrong, unless what the file says of them is damaged.
    pub fn read_with_password(bytes: &[u8], password: &str) -> Result<FdfFile, FormDataError> {
        FdfFile::read_by(bytes, Some(password))
    }

    fn read_by(bytes: &[u8], password: Option<&str>) -> Result<FdfFile, FormDataError> {
        let document = Arc::new(opened(bytes, password)?);
        let answer = read_opened(&document, Some(Whole::new(&document)))?;
        let mut file = answer.whole.map(|whole| whole.file).unwrap_or_default();
        file.data = answer.data;
        Ok(file)
    }
}

impl Whole {
    fn new(document: &Arc<CosDocument>) -> Whole {
        Whole {
            document: Arc::clone(document),
            room: Copies::new(MAX_FORM_DATA_BYTES),
            streams: TextStreams::default(),
            events: HashMap::new(),
            file: FdfFile::default(),
        }
    }

    /// Reads `value`, the entry `key` of the FDF dictionary (Table 243). `None` where it is
    /// none that is read here.
    pub(super) fn entry(&mut self, key: &[u8], value: &Object) -> Option<Read> {
        let doc = Arc::clone(&self.document);
        let is_there = !is_null(&doc, value);
        let read = match key {
            b"F" | b"ID" | b"Status" | b"Target" | b"Differences" | b"EmbeddedFDFs"
            | b"JavaScript" | b"Annots"
                if !is_there =>
            {
                Some(())
            }
            b"F" => self.named_file(value).map(|document| {
                let says_more = document.is_url || document.data.is_some();
                self.file.document = says_more.then_some(document);
            }),
            b"ID" => self.identifier(value).map(|id| self.file.id = Some(id)),
            b"Status" => self.text(value).map(|text| self.file.status = Some(text)),
            b"Target" => self.text(value).map(|text| self.file.target = Some(text)),
            b"Differences" => Resolve::stream_named(&*doc, value)
                .map(|stream| self.file.differences = Some(FdfData::of(&doc, stream))),
            b"EmbeddedFDFs" => return Some(self.embedded(value)),
            b"JavaScript" => return Some(self.scripts(value)),
            b"Annots" => return Some(self.annotations(value)),
            _ => return None,
        };
        Some(read.map_or(Read::Nothing, |()| Read::All))
    }

    /// Reads what `dict`, the dictionary of the field `name`, has beside that and its value,
    /// whose strings are in `encoding`, and answers with what of it is not read.
    pub(super) fn field(
        &mut self,
        dict: &Dict,
        name: &str,
        encoding: Encoding,
    ) -> Vec<(&'static str, Read)> {
        let doc = Arc::clone(&self.document);
        let stated = |key: &str| {
            let value = dict.get(doc.intern(key.as_bytes()));
            value.filter(|value| !is_null(&doc, value))
        };
        let mut unread = Vec::new();
        let mut field = FdfField {
            flags: change(&doc, dict, ["Ff", "SetFf", "ClrFf"], &mut unread),
            widget_flags: change(&doc, dict, ["F", "SetF", "ClrF"], &mut unread),
            ..FdfField::default()
        };
        if let Some(options) = stated("Opt") {
            field.options = told(self.options(options, encoding), "Opt", &mut unread);
        }
        if let Some(text) = stated("RV") {
            field.rich_text = told(self.text(text), "RV", &mut unread);
        }
        if let Some(looks) = stated("AP") {
            let look = |look: &Object| {
                let stream = Resolve::stream_named(&*doc, look)?;
                Some(FdfObject::of(&doc, Object::Ref(stream)))
            };
            field.looks = told(looks_of(&doc, looks, look), "AP", &mut unread);
        } else if let Some(pages) = stated("APRef") {
            let mut is_all = true;
            let look = |look: &Object| {
                let (page, is_whole) = self.named_page(look)?;
                is_all &= is_whole;
                Some(page)
            };
            field.page_looks = told(looks_of(&doc, pages, look), "APRef", &mut unread);
            if field.page_looks.is_some() && !is_all {
                unread.push(("APRef", Read::Part));
            }
        }
        if stated("IF").is_some() {
            field.icon_fit = told(IconFit::stated(&*doc, dict), "IF", &mut unread);
        }
        if let Some(action) = stated("A") {
            field.action = told(self.dictionary(action), "A", &mut unread);
        }
        if let Some(events) = stated("AA") {
            let events = told(self.events(events), "AA", &mut unread);
            field.events = events.map(|(events, is_all)| {
                if !is_all {
                    unread.push(("AA", Read::Part));
                }
                events
            });
        }
        // The file of a value that says it is one, which is read as its name.
        if let Some(value) = stated("V") {
            let is_file = matches!(&*held(&doc, value), Object::Dict(_));
            let file = is_file.then(|| self.named_file(value)).flatten();
            field.file = file.filter(|file| file.data.is_some());
        }
        if field == FdfField::default() {
            return unread;
        }
        if !self
            .room
            .spend(size_of::<FdfField>().saturating_add(name.len()))
        {
            let there = FIELD_KEYS.into_iter().filter(|key| stated(key).is_some());
            return there.map(|key| (key, Read::Nothing)).collect();
        }
        field.name = name.to_owned();
        self.file.fields.push(field);
        unread
    }

    /// A text string (7.9.2.2) or a text stream (7.9.3).
    fn text(&mut self, value: &Object) -> Option<String> {
        if self.room.is_spent() {
            return None;
        }
        let doc = &self.document;
        if let Object::String(text) = &*held(doc, value) {
            let is_paid = self.room.spend(text.bytes.len());
            return is_paid.then(|| decode_text_string(&text.bytes));
        }
        let text = self.streams.text(doc, value, self.room.left())?;
        self.room.spend(text.len()).then(|| text.to_string())
    }

    /// The two strings of a file identifier (14.4).
    fn identifier(&mut self, value: &Object) -> Option<[Vec<u8>; 2]> {
        let doc = Arc::clone(&self.document);
        let parts = held(&doc, value);
        let [first, second] = parts.as_array()? else {
            return None;
        };
        let mut part = |part: &Object| {
            let part = held(&doc, part);
            let bytes = &part.as_string()?.bytes;
            self.room.spend(bytes.len()).then(|| bytes.clone())
        };
        Some([part(first)?, part(second)?])
    }

    /// The file that `specification` is of (7.11.2, 7.11.3).
    pub(super) fn named_file(&mut self, specification: &Object) -> Option<FdfNamedFile> {
        if self.room.is_spent() {
            return None;
        }
        let doc = Arc::clone(&self.document);
        let specification = held(&doc, specification);
        let name = file_name(&doc, &specification)?;
        if !self.room.spend(name.len()) {
            return None;
        }
        let mut file = FdfNamedFile::new(name);
        if let Object::Dict(dict) = &*specification {
            let system = doc.resolve_key(dict, doc.intern(b"FS"));
            let system = system.as_name().and_then(|name| doc.name_bytes(name));
            file.is_url = system.as_deref() == Some(b"URL");
            let stream = embedded_stream(&*doc, dict);
            file.data = stream.map(|stream| FdfData::of(&doc, stream));
        }
        Some(file)
    }

    fn embedded(&mut self, value: &Object) -> Read {
        let doc = Arc::clone(&self.document);
        let files = held(&doc, value);
        let Some(files) = files.as_array() else {
            return Read::Nothing;
        };
        let mut read = Read::All;
        for file in files {
            let file = self.named_file(file);
            let file = file.filter(|_| self.room.spend(size_of::<FdfNamedFile>()));
            match file {
                Some(file) => self.file.embedded.push(file),
                None => read = Read::Part,
            }
        }
        read
    }

    /// The annotations that the file has for the pages of the document (12.7.7.3.4).
    fn annotations(&mut self, value: &Object) -> Read {
        if held(&self.document, value).as_array().is_none() {
            return Read::Nothing;
        }
        let Ok(annotations) = annotations::of_file(&self.document) else {
            return Read::Nothing;
        };
        let read = match annotations.refused().is_empty() {
            true => Read::All,
            false => Read::Part,
        };
        self.file.annotations = Some(annotations);
        read
    }

    /// The scripts of the file (Table 245).
    fn scripts(&mut self, value: &Object) -> Read {
        let doc = Arc::clone(&self.document);
        let value = held(&doc, value);
        let Object::Dict(dict) = &*value else {
            return Read::Nothing;
        };
        let mut scripts = FdfScripts::default();
        let mut read = Read::All;
        for (key, value) in dict.iter() {
            if is_null(&doc, value) {
                continue;
            }
            let key = doc.name_bytes(*key).unwrap_or_default();
            let place = match &*key {
                b"Before" => &mut scripts.before,
                b"After" => &mut scripts.after,
                b"AfterPermsReady" => &mut scripts.after_permissions,
                b"Doc" => {
                    if !self.scripts_of_the_document(value, &mut scripts.document) {
                        read = Read::Part;
                    }
                    continue;
                }
                _ => {
                    read = Read::Part;
                    continue;
                }
            };
            *place = self.text(value);
            if place.is_none() {
                read = Read::Part;
            }
        }
        self.file.scripts = scripts;
        read
    }

    /// The scripts of a `/Doc`, each after its name, put into `out`: whether that is all of
    /// them.
    fn scripts_of_the_document(&mut self, value: &Object, out: &mut Vec<(String, String)>) -> bool {
        let doc = Arc::clone(&self.document);
        let pairs = held(&doc, value);
        let Some(pairs) = pairs.as_array() else {
            return false;
        };
        let mut is_all = true;
        for pair in pairs.chunks(2) {
            let read = match pair {
                [name, script] => self.name_or_text(name).zip(self.text(script)),
                _ => None,
            };
            let read = read.filter(|_| self.room.spend(size_of::<(String, String)>()));
            is_all &= read.is_some();
            out.extend(read);
        }
        is_all
    }

    /// What `value` says, a name or a text string.
    fn name_or_text(&mut self, value: &Object) -> Option<String> {
        let doc = Arc::clone(&self.document);
        let Object::Name(name) = &*held(&doc, value) else {
            return self.text(value);
        };
        let name = doc.name_bytes(*name)?;
        let is_paid = self.room.spend(name.len());
        is_paid.then(|| String::from_utf8_lossy(&name).into_owned())
    }

    /// All that a choice field has to choose from: each a text, or that and the default
    /// appearance string it is drawn by.
    fn options(&mut self, value: &Object, encoding: Encoding) -> Option<Vec<FdfOption>> {
        let doc = Arc::clone(&self.document);
        let list = held(&doc, value);
        let mut options = Vec::new();
        for item in list.as_array()? {
            let item = held(&doc, item);
            let (text, appearance) = match &*item {
                Object::Array(pair) => match &pair[..] {
                    [text, appearance] => (held(&doc, text), Some(held(&doc, appearance))),
                    _ => return None,
                },
                _ => (item, None),
            };
            let text = &text.as_string()?.bytes;
            let appearance = match &appearance {
                Some(appearance) => Some(&appearance.as_string()?.bytes),
                None => None,
            };
            let texts = text.len() + appearance.map_or(0, Vec::len);
            if !self
                .room
                .spend(texts.saturating_add(size_of::<FdfOption>()))
            {
                return None;
            }
            options.push(FdfOption {
                text: encoding.text(text),
                appearance: appearance.cloned(),
            });
        }
        Some(options)
    }

    /// What is done on the events of `value`, an additional-actions dictionary (12.6.3), in
    /// the order of [`FieldEvent::ALL`].
    fn events(&mut self, value: &Object) -> Option<Events> {
        let doc = Arc::clone(&self.document);
        let at = Resolve::object_named(&*doc, value);
        let known = at.and_then(|at| self.events.get(&at.num).cloned());
        let events = known.unwrap_or_else(|| {
            let read = self.events_of(&held(&doc, value));
            if let Some(at) = at {
                self.events.insert(at.num, read.clone());
            }
            read
        });
        events.filter(|(events, _)| {
            let size = size_of::<(FieldEvent, FdfObject)>();
            self.room.spend(events.len().saturating_mul(size))
        })
    }

    /// [`Whole::events`] of the dictionary itself.
    fn events_of(&mut self, value: &Object) -> Option<Events> {
        let doc = Arc::clone(&self.document);
        let Object::Dict(actions) = value else {
            return None;
        };
        if !self.goes_through::<()>(actions.len()) {
            return None;
        }
        let mut is_all = true;
        let mut events = Vec::new();
        for (key, action) in actions.iter().filter(|(_, it)| !is_null(&doc, it)) {
            let key = doc.name_bytes(*key).unwrap_or_default();
            let event = FieldEvent::ALL.into_iter().find(|on| on.key() == &*key);
            match event.zip(self.dictionary(action)) {
                Some(event) => events.push(event),
                None => is_all = false,
            }
        }
        events.sort_by_key(|(event, _)| *event);
        // One that is all wrong is no word of what there is to be done nothing on.
        let is_read = is_all || !events.is_empty();
        is_read.then_some((events, is_all))
    }

    /// The dictionary that `value` is, an action or another, or the one that it refers to.
    pub(super) fn dictionary(&mut self, value: &Object) -> Option<FdfObject> {
        if self.room.is_spent() {
            return None;
        }
        let doc = Arc::clone(&self.document);
        let held = held(&doc, value);
        if !matches!(&*held, Object::Dict(_)) {
            return None;
        }
        if let Some(at) = Resolve::object_named(&*doc, value) {
            return Some(FdfObject::of(&doc, Object::Ref(at)));
        }
        let size = usize::try_from(weight(&held, 0)).unwrap_or(usize::MAX);
        let is_paid = self.room.spend(size);
        is_paid.then(|| FdfObject::of(&doc, held.clone()))
    }
}

/// `read`, and of the entry `key` that none of it was where that is so.
fn told<T>(
    read: Option<T>,
    key: &'static str,
    unread: &mut Vec<(&'static str, Read)>,
) -> Option<T> {
    if read.is_none() {
        unread.push((key, Read::Nothing));
    }
    read
}

pub(super) fn is_null(doc: &CosDocument, value: &Object) -> bool {
    matches!(&*held(doc, value), Object::Null)
}

/// What becomes of flags: those under the first of `keys`, or where it has none those under the
/// second that are turned on and those under the third that are turned off.
fn change(
    doc: &CosDocument,
    dict: &Dict,
    keys: [&'static str; 3],
    unread: &mut Vec<(&'static str, Read)>,
) -> Option<FlagChange> {
    let mut flags = |key: &'static str| {
        let value = held(doc, dict.get(doc.intern(key.as_bytes()))?);
        let is_there = !matches!(&*value, Object::Null);
        is_there.then(|| told(value.as_int(), key, unread))?
    };
    let [all, set, clear] = keys;
    if let Some(flags) = flags(all) {
        return Some(FlagChange::To(flags));
    }
    match (flags(set), flags(clear)) {
        (None, None) => None,
        (set, clear) => Some(FlagChange::By {
            set: set.unwrap_or(0),
            clear: clear.unwrap_or(0),
        }),
    }
}

/// The looks of a dictionary that has for each what `look` reads: a stream (Table 246, `/AP`), or
/// a page by its name (`/APRef`).
fn looks_of<T>(
    doc: &CosDocument,
    value: &Object,
    mut look: impl FnMut(&Object) -> Option<T>,
) -> Option<ButtonLooks<T>> {
    let looks = held(doc, value);
    let Object::Dict(looks) = &*looks else {
        return None;
    };
    // `None` where there is something, and nothing of that kind.
    let mut look = |key: &[u8]| {
        let stated = looks.get(doc.intern(key));
        match stated.filter(|stated| !is_null(doc, stated)) {
            Some(stated) => look(stated).map(Some),
            None => Some(None),
        }
    };
    Some(ButtonLooks {
        normal: look(b"N")??,
        rollover: look(b"R")?,
        down: look(b"D")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form_data::FormDataWarning;

    fn file(fdf: &str, objects: &str) -> Vec<u8> {
        format!(
            "%FDF-1.2\n1 0 obj\n<< /FDF << {fdf} >> >>\nendobj\n{objects}\
             trailer\n<< /Root 1 0 R >>\n%%EOF\n"
        )
        .into_bytes()
    }

    /// What there is no room for is told, and nothing is read after it, while the values are as
    /// they are: each of these fields would have a copy of one text of 32 KiB.
    #[test]
    fn what_there_is_no_room_for_is_told_and_the_values_stay() {
        const FIELDS: usize = 2500;
        let fields = (0..FIELDS).map(|at| format!("<< /T (f{at}) /V (v) /RV 2 0 R >> "));
        let fields: String = fields.collect();
        let text = "t".repeat(32 << 10);
        let read = |fields: &str| {
            let rest = "/Status (after all) /JavaScript << /Before (that) >>";
            let bytes = file(
                &format!("/Fields [{fields}] {rest}"),
                &format!("2 0 obj\n({text})\nendobj\n"),
            );
            FdfFile::read(&bytes).expect("it is one")
        };
        let whole = read(&fields);
        assert_eq!(whole.data.fields.len(), FIELDS);
        let room = MAX_FORM_DATA_BYTES / (text.len() + size_of::<FdfField>() + 5);
        let there = whole
            .fields
            .iter()
            .filter(|field| field.rich_text.is_some());
        let there = there.count();
        assert!((room - 1..=room + 1).contains(&there), "{there} of {room}");
        let told = &whole.data.warnings;
        assert_eq!(told.len(), FIELDS - there);
        let is_untold = |warning: &FormDataWarning| !matches!(warning, FormDataWarning::Unreadable { what, .. } if what == "RV");
        assert_eq!(told.iter().position(is_untold), None);
        // What the file says of itself is read before its fields.
        assert_eq!(whole.status.as_deref(), Some("after all"));
        assert_eq!(whole.scripts.before.as_deref(), Some("that"));
    }

    /// A text stream and a dictionary of actions are read once, however many fields name them.
    #[test]
    fn what_many_fields_name_is_read_once() {
        let bytes = file(
            "/Fields [<< /T (a) /AA 2 0 R /RV 3 0 R >> << /T (b) /AA 2 0 R /RV 3 0 R >> \
             << /T (c) /AA << /E << /S /Named /N /NextPage >> >> >>]",
            "2 0 obj\n<< /E << /S /Named /N /NextPage >> >>\nendobj\n\
             3 0 obj\n<< /Length 4 >>\nstream\ntext\nendstream\nendobj\n",
        );
        let whole = FdfFile::read(&bytes).expect("it is one");
        assert_eq!(whole.data.warnings, []);
        let [a, b, c] = &whole.fields[..] else {
            panic!("{:?}", whole.fields);
        };
        let action = |field: &FdfField| {
            let events = field.events.as_ref().expect("its actions");
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].0, FieldEvent::Enter);
            events[0].1.clone()
        };
        assert!(Arc::ptr_eq(&action(a).value, &action(b).value));
        assert!(!Arc::ptr_eq(&action(a).value, &action(c).value));
        assert_eq!(action(a), action(c));
        assert_eq!((&a.rich_text, &c.rich_text), (&b.rich_text, &None));
        assert_eq!(a.rich_text.as_deref(), Some("text"));
    }
}
