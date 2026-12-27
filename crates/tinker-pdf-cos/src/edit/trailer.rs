//! Trailer entries (7.5.5) the editor sets, and the document information
//! dictionary (14.3.3) through them.

use std::sync::Arc;

use super::DocumentEditor;
use crate::name::Name;
use crate::object::{Dict, Object};
use crate::text_string::encode_text_string;

/// Trailer keys the writer computes for every save, which a caller's value
/// could only contradict: `/Size` and `/Prev` (7.5.5 Table 15), `/XRefStm`
/// (7.5.8.4), `/ID` (14.4 — the second string moves with each revision),
/// `/Encrypt` (an update inherits the file's scheme and a rewrite drops it),
/// and the cross-reference stream's own entries (7.5.8.2 Table 17, and
/// 7.3.8.2 Table 5 for the stream itself).
const WRITER_OWNED: [&[u8]; 11] = [
    b"Size",
    b"Prev",
    b"XRefStm",
    b"ID",
    b"Encrypt",
    b"Type",
    b"W",
    b"Index",
    b"Length",
    b"Filter",
    b"DecodeParms",
];

/// What a trailer says of the cross-reference section it ends, and not of the
/// document: the stream that is a hybrid file's other half (7.5.8.4), and, where
/// the section is a stream itself, what its rows are (7.5.8.2 Table 17) and how
/// it is stored (7.3.8.2 Table 5).
const OF_THE_SECTION: [&[u8]; 12] = [
    b"XRefStm",
    b"Type",
    b"W",
    b"Index",
    b"Length",
    b"Filter",
    b"DecodeParms",
    b"DP",
    b"F",
    b"FFilter",
    b"FDecodeParms",
    b"DL",
];

impl DocumentEditor {
    /// The trailer of the document as it is edited: the file's (merged across
    /// its revisions), with every entry this editor has set laid over it.
    ///
    /// An entry set to null is left out: 7.3.9 makes a null value the entry
    /// being absent — this is how [`DocumentEditor::sanitise`] takes `/Info`
    /// out.
    pub(crate) fn merged_trailer(&self) -> Dict {
        let mut trailer = self.doc.trailer().clone();
        for (key, value) in self.trailer.iter() {
            if matches!(value, Object::Null) {
                trailer = super::without(&trailer, *key);
            } else {
                trailer.insert(*key, value.clone());
            }
        }
        trailer
    }

    /// The trailer a rewrite writes: [`Self::merged_trailer`], without what
    /// the file's own said of the sections that they were for.
    ///
    /// A save writes a section of its own. One that named a hybrid file's
    /// stream as if it were its other half would have a reader look there
    /// before it looks in the updates that came after that file (7.5.8.4), and
    /// find what they changed as it was.
    pub(super) fn written_trailer(&self) -> Dict {
        let of_the_section = OF_THE_SECTION.map(|key| self.intern(key));
        let mut trailer = Dict::new();
        for (key, value) in self.merged_trailer().iter() {
            if !of_the_section.contains(key) {
                trailer.insert(*key, value.clone());
            }
        }
        trailer
    }

    /// The trailer an incremental update writes: [`Self::written_trailer`],
    /// with every entry this editor removed written as null where an earlier
    /// revision's trailer has it.
    ///
    /// Left out, the entry would be absent from the update's trailer, which
    /// 7.5.6 makes the whole story — but a reader that merges each revision's
    /// trailer with the ones before it, as this crate's does (newest first,
    /// so a key an update dropped is still found), would find the earlier
    /// revision's value and bring it back: an incremental sanitise left
    /// `/Info` readable whenever something else kept the dictionary alive.
    /// Written as null, the key is present in the newest trailer and 7.3.9
    /// reads it as absent, which both kinds of reader agree on.
    pub(crate) fn update_trailer(&self) -> Dict {
        let mut trailer = self.written_trailer();
        for (key, value) in self.trailer.iter() {
            if matches!(value, Object::Null) && self.doc.trailer().contains_key(*key) {
                trailer.insert(*key, Object::Null);
            }
        }
        trailer
    }

    /// Sets one trailer entry (7.5.5 Table 15), which every save writes —
    /// incremental, rewrite and signed alike.
    ///
    /// Returns false, changing nothing, for a key the writer computes itself
    /// (`/Size`, `/Prev`, `/XRefStm`, `/ID`, `/Encrypt` and the
    /// cross-reference stream's `/Type`, `/W`, `/Index`, `/Length`,
    /// `/Filter`, `/DecodeParms`): a value set here would be overwritten or,
    /// worse, believed.
    ///
    /// [`Object::Null`] **removes** the entry (7.3.9: a null value is the
    /// entry absent): a rewrite leaves the key out, and an incremental update
    /// writes it as null, so a reader that falls back to an earlier
    /// revision's trailer for a missing key does not find the old value
    /// there.
    ///
    /// Part of the editor's state, so a [`crate::edit::EditCheckpoint`] and a
    /// rolled-back [`DocumentEditor::transaction`] restore it.
    ///
    /// A copy to give away says nothing of who made the document, or with what:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     metadata, CosDocument, DocumentBuilder, DocumentEditor, Name, Object, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.set_info(b"Author", "A. Clerk");
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// assert!(editor.set_trailer_entry(Name::INFO, Object::Null));
    /// let options = WriteOptions { garbage_collect: true, ..WriteOptions::default() };
    /// let saved = CosDocument::open(editor.save(&options))?;
    /// assert_eq!(metadata(&saved).author, None);
    ///
    /// // How many objects there are is for the writer to say.
    /// assert!(!editor.set_trailer_entry(Name::SIZE, Object::Int(1)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_trailer_entry(&mut self, key: Name, value: Object) -> bool {
        let _entry = self.enter("set_trailer_entry");
        if !self.may_set_trailer_entry(key) {
            return false;
        }
        Arc::make_mut(&mut self.trailer).insert(key, value);
        true
    }

    /// Whether [`DocumentEditor::set_trailer_entry`] takes `key`: a name of
    /// this document's, and none the writer computes itself.
    pub(super) fn may_set_trailer_entry(&self, key: Name) -> bool {
        self.doc
            .name_bytes(key)
            .is_some_and(|bytes| !WRITER_OWNED.contains(&bytes.as_ref()))
    }

    /// Sets a document information entry (14.3.3), creating `/Info` when the
    /// document has none.
    ///
    /// The value is a text string, encoded for the version the document
    /// declares ([`crate::text_string::encode_text_string`]) — the same
    /// writer [`crate::build::DocumentBuilder::set_info`] uses.
    ///
    /// An existing `/Info` object is updated where it is. One written
    /// directly into the trailer — which 7.5.5 Table 15 says shall be an
    /// indirect reference — is moved into an object of its own, and a
    /// document with none gets a new one, named through
    /// [`DocumentEditor::set_trailer_entry`] so that saving and rolling back
    /// treat it like any other trailer entry.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     decode_text_string, CosDocument, DocumentBuilder, DocumentEditor, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// // An entry of a program's own, beside the title and the others of Table 317.
    /// let mut editor = DocumentEditor::new(document);
    /// editor.set_info(b"Department", "Zahlungsverkehr f\u{fc}r \u{20ac}");
    /// let saved = Arc::new(CosDocument::open(editor.save(&WriteOptions::default()))?);
    /// let entry = DocumentEditor::new(saved).object_at("/Info/Department")?;
    /// let text = entry.as_string().map(|text| decode_text_string(&text.bytes));
    /// assert_eq!(text.as_deref(), Some("Zahlungsverkehr f\u{fc}r \u{20ac}"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_info(&mut self, key: &[u8], value: &str) {
        let _entry = self.enter("set_info");
        let key = self.intern(key);
        let value = Object::String(encode_text_string(value, self.text_version()));
        self.set_info_entry(key, value);
    }

    /// [`DocumentEditor::set_info`] for a value already built: a text string,
    /// or the name `/Trapped` holds (14.3.3 Table 349).
    pub(super) fn set_info_entry(&mut self, key: Name, value: Object) {
        // A reference to something that is not a dictionary is not to an
        // information dictionary; the object is replaced.
        let (mut dict, at) = self.dictionary_in(self.merged_trailer().get(Name::INFO));
        dict.insert(key, value);
        let info = at.unwrap_or_else(|| self.allocate());
        self.put(info, Object::Dict(dict));
        if at.is_none() {
            Arc::make_mut(&mut self.trailer).insert(Name::INFO, Object::Ref(info));
        }
    }
}
