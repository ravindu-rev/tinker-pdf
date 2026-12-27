//! The editor as a [`Resolve`] view, and the catalog as it sees it.
//!
//! Every read the editor makes of its own state goes through here: the
//! overlay first, the file underneath. A read that goes to the document
//! directly sees the file as it was opened, and the second edit that starts
//! from it discards the first.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use super::DocumentEditor;
use crate::appearance::{RichTexts, StandIns};
use crate::compare::Stored;
use crate::doc::{CosDocument, CosError};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::write::Written;

impl Resolve for DocumentEditor {
    fn document(&self) -> &CosDocument {
        &self.doc
    }

    /// The overlay's object, the file's, or null for one this editor deleted.
    ///
    /// A stream this editor wrote comes back as its dictionary, as
    /// [`DocumentEditor::get`] returns it: its data is not in the file, so
    /// there is no [`crate::object::StreamObj`] extent to describe it with.
    /// [`Resolve::stream_decoded`] is how its bytes are read.
    fn get(&self, r: ObjRef) -> Result<Arc<Object>, CosError> {
        if self.deleted.contains(&r.num) {
            return Ok(Arc::new(Object::Null));
        }
        match self.overlay.get(&r.num) {
            Some(Written::Object(object)) => Ok(Arc::new(object.clone())),
            Some(Written::Stream(stream)) => Ok(Arc::new(Object::Dict(stream.dict.clone()))),
            None => self.doc.get(r),
        }
    }

    fn is_stream(&self, r: ObjRef) -> bool {
        if self.deleted.contains(&r.num) {
            return false;
        }
        match self.overlay.get(&r.num) {
            Some(Written::Object(_)) => false,
            Some(Written::Stream(_)) => true,
            None => Resolve::is_stream(&*self.doc, r),
        }
    }

    /// Nothing is copied to be asked: any number of references may end at one object.
    fn object_named(&self, object: &Object) -> Option<ObjRef> {
        let mut at = object.as_objref()?;
        for _ in 0..limits::MAX_RESOLVE_DEPTH {
            let further = match self.overlay.get(&at.num) {
                _ if self.deleted.contains(&at.num) => None,
                Some(Written::Object(object)) => object.as_objref(),
                Some(Written::Stream(_)) => None,
                None => self.doc.get(at).ok()?.as_objref(),
            };
            match further {
                Some(further) => at = further,
                None => return Some(at),
            }
        }
        None
    }

    fn trailer(&self) -> Cow<'_, Dict> {
        if self.trailer.is_empty() {
            Cow::Borrowed(self.doc.trailer())
        } else {
            Cow::Owned(self.merged_trailer())
        }
    }

    fn stream_decoded(&self, r: ObjRef) -> Result<Vec<u8>, CosError> {
        self.stream_bytes(r).ok_or(CosError::NotAStream(r))
    }

    fn unused_number(&self) -> u32 {
        self.next
    }

    fn stand_ins(&self) -> Option<&dyn StandIns> {
        self.stand_ins.as_deref()
    }

    fn rich_texts(&self) -> Option<&dyn RichTexts> {
        self.rich_texts.as_deref()
    }
}

/// The file as it was opened, with whoever the editor has to draw looks by: what a look that
/// the file has is drawn again over to see whether it is one of this engine's.
pub(super) struct AsOpened<'e>(pub(super) &'e DocumentEditor);

impl Resolve for AsOpened<'_> {
    fn document(&self) -> &CosDocument {
        &self.0.doc
    }

    fn get(&self, r: ObjRef) -> Result<Arc<Object>, CosError> {
        self.document().get(r)
    }

    fn trailer(&self) -> Cow<'_, Dict> {
        Cow::Borrowed(self.document().trailer())
    }

    fn stream_decoded(&self, r: ObjRef) -> Result<Vec<u8>, CosError> {
        self.document().stream_decoded(r)
    }

    fn resolve(&self, object: &Object) -> Arc<Object> {
        self.document().resolve(object)
    }

    fn resolve_key(&self, dict: &Dict, key: Name) -> Arc<Object> {
        self.document().resolve_key(dict, key)
    }

    fn catalog(&self) -> Option<Arc<Dict>> {
        self.document().catalog()
    }

    fn stand_ins(&self) -> Option<&dyn StandIns> {
        self.0.stand_ins()
    }

    fn rich_texts(&self) -> Option<&dyn RichTexts> {
        self.0.rich_texts()
    }
}

impl Stored for DocumentEditor {
    fn stored(&self, r: ObjRef) -> Option<Vec<u8>> {
        if self.deleted.contains(&r.num) {
            return None;
        }
        self.stored_data(r).ok().flatten()
    }

    fn lies(&self, r: ObjRef) -> Option<Range<u64>> {
        let is_edited = self.deleted.contains(&r.num) || self.overlay.contains_key(&r.num);
        self.doc.lies(r).filter(|_| !is_edited)
    }
}

impl DocumentEditor {
    /// What `read` makes of the dictionary at `r` as this editor has it, with
    /// nothing of it copied: the node of a flat page tree names every page there
    /// is, and each page asks it something.
    ///
    /// `None` where no dictionary is there.
    pub(super) fn reading<T>(&self, r: ObjRef, read: impl FnOnce(&Dict) -> T) -> Option<T> {
        if self.deleted.contains(&r.num) {
            return None;
        }
        let own;
        let object = match self.overlay.get(&r.num) {
            Some(Written::Object(object)) => object,
            Some(Written::Stream(stream)) => return Some(read(&stream.dict)),
            None => {
                own = self.doc.get(r).ok()?;
                &*own
            }
        };
        match object {
            Object::Dict(dict) => Some(read(dict)),
            _ => None,
        }
    }

    /// `dict`, a stream's, with its filters and their parameters direct, as this editor
    /// has them: a stream copied in may name either by an object of its own, which the
    /// document's own reading of a chain would look for in the file.
    pub(super) fn with_direct_filters(&self, dict: &Dict) -> Dict {
        let mut out = dict.clone();
        for key in [Name::FILTER, Name::DECODE_PARMS] {
            if let Some(value) = dict.get(key) {
                // An entry of a filter's parameters, in an array of them.
                out.insert(key, self.made_direct(value, 2));
            }
        }
        out
    }

    /// `value` with each reference in it followed, `levels` of arrays and dictionaries
    /// down. One to a stream stays.
    pub(super) fn made_direct(&self, value: &Object, levels: u32) -> Object {
        match self.resolve(value).as_ref() {
            Object::Stream(_) => value.clone(),
            Object::Dict(_) if matches!(value, Object::Ref(r) if self.is_stream(*r)) => {
                value.clone()
            }
            Object::Array(items) if levels > 0 => {
                let direct = |item| self.made_direct(item, levels - 1);
                Object::Array(items.iter().map(direct).collect())
            }
            Object::Dict(dict) if levels > 0 => {
                let mut out = Dict::with_capacity(dict.len());
                for (key, item) in dict.iter() {
                    out.insert(*key, self.made_direct(item, levels - 1));
                }
                Object::Dict(out)
            }
            other => other.clone(),
        }
    }

    /// The number of every object this editor has, ascending: the document's
    /// and those written here, without those deleted.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its
    /// reason: the facade's merge and its font pass read them.
    #[doc(hidden)]
    #[must_use]
    pub fn object_numbers(&self) -> Vec<u32> {
        let document = self.doc.xref().iter().map(|(num, _)| num);
        let there = document.chain(self.overlay.keys());
        let there = there.filter(|num| *num > 0 && !self.deleted.contains(num));
        crate::sort::set(there).into_iter().collect()
    }

    /// The dictionary `r` names, with where it is, as [`Resolve::object_behind`]
    /// has it; `None` for a stream's.
    pub(super) fn dictionary_at(&self, r: ObjRef) -> Option<(ObjRef, Dict)> {
        let r = self.object_named(&Object::Ref(r))?;
        if self.is_stream(r) {
            return None;
        }
        Some((r, self.reading(r, Dict::clone)?))
    }

    /// The dictionary that `value` is or leads to, with the object it is where it is
    /// one of its own.
    pub(super) fn dictionary_of(&self, value: &Object) -> Option<(Option<ObjRef>, Dict)> {
        match value {
            Object::Dict(dict) => Some((None, dict.clone())),
            other => {
                let (at, dict) = self.dictionary_at(other.as_objref()?)?;
                Some((Some(at), dict))
            }
        }
    }

    /// [`DocumentEditor::dictionary_of`] for whoever puts something into it: one with
    /// nothing in it where there is none, for the place of what is there.
    pub(super) fn dictionary_in(&self, value: Option<&Object>) -> (Dict, Option<ObjRef>) {
        let there = value.and_then(|value| self.dictionary_of(value));
        match there {
            Some((at, dict)) => (dict, at),
            None => (Dict::new(), value.and_then(Object::as_objref)),
        }
    }

    /// The list that `value` is or leads to, as [`DocumentEditor::dictionary_in`] has a
    /// dictionary.
    pub(super) fn list_in(&self, value: Option<&Object>) -> (Vec<Object>, Option<ObjRef>) {
        let own = value.and_then(Object::as_objref);
        let there = own.and_then(|own| self.object_behind(own));
        match (value.and_then(Object::as_array), there) {
            (Some(items), _) => (items.to_vec(), None),
            (None, Some((at, there))) if there.as_array().is_some() => {
                let items = there.as_array().unwrap_or_default();
                (items.to_vec(), Some(at))
            }
            _ => (Vec::new(), own),
        }
    }

    /// The catalog's reference: the trailer's `/Root` (7.5.5).
    fn root(&self) -> Option<ObjRef> {
        Resolve::trailer(self).get_ref(Name::ROOT)
    }

    /// The catalog (7.7.2) **as this editor has it**: every change made to it
    /// so far included.
    ///
    /// `None` when the trailer has no `/Root` or it is not a dictionary.
    ///
    /// What the relative links of a document start at (12.6.4.7) is an entry of its catalog:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, Object, PdfString,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let base = PdfString::literal(b"https://example.com/manual/".to_vec());
    /// let links = Dict::from_entries([(editor.intern(b"Base"), Object::String(base.clone()))]);
    ///
    /// let mut catalog = editor.catalog().ok_or("no catalog")?;
    /// catalog.insert(editor.intern(b"URI"), Object::Dict(links));
    /// assert!(editor.set_catalog(catalog));
    /// assert_eq!(editor.object_at("/Root/URI/Base")?, Object::String(base));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn catalog(&self) -> Option<Dict> {
        match DocumentEditor::get(self, self.root()?)? {
            Object::Dict(dict) => Some(dict),
            _ => None,
        }
    }

    /// Changes the catalog in place: `change` is handed the catalog as this
    /// editor has it, and what it leaves is written back.
    ///
    /// The one door every catalog edit in this crate goes through, so two
    /// edits compose. They did not before: `/Perms`, `/AcroForm` and the
    /// `/NeedAppearances` clean-up each re-read the catalog their own way, and
    /// the last of them read it from the *file*, so clearing the flag after
    /// another edit had changed the catalog wrote the original catalog back
    /// over it.
    ///
    /// Returns false, changing nothing, when there is no catalog to change.
    ///
    /// A document is made one of PDF 2.0, whose text strings may be UTF-8:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// assert_eq!(editor.text_version(), (1, 7));
    /// let (version, two) = (editor.intern(b"Version"), editor.intern(b"2.0"));
    /// editor.update_catalog(|catalog| {
    ///     catalog.insert(version, Object::Name(two));
    /// });
    /// assert_eq!(editor.text_version(), (2, 0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn update_catalog(&mut self, change: impl FnOnce(&mut Dict)) -> bool {
        let _entry = self.enter("update_catalog");
        let (Some(root), Some(mut catalog)) = (self.root(), self.catalog()) else {
            return false;
        };
        change(&mut catalog);
        self.put(root, Object::Dict(catalog));
        true
    }

    /// Puts `catalog` in place of the catalog, for a caller that changed the
    /// one [`DocumentEditor::catalog`] handed out and wrote it back:
    /// [`DocumentEditor::update_catalog`] without a function to call.
    ///
    /// Returns false, changing nothing, when there is no catalog to change.
    pub fn set_catalog(&mut self, catalog: Dict) -> bool {
        let _entry = self.enter("set_catalog");
        self.update_catalog(|own| *own = catalog)
    }

    /// The version of PDF the document declares, its catalog as edited: what
    /// a later version brought is not to be written into it.
    #[doc(hidden)]
    #[must_use]
    pub fn declared_version(&self) -> (u8, u8) {
        self.text_version()
    }

    /// The version text strings this editor writes are encoded for
    /// (7.9.2.2): the one the document declares — the header's, or this
    /// editor's catalog `/Version` when that is later (7.7.2) — and 1.7 when
    /// it declares none.
    #[must_use]
    pub fn text_version(&self) -> (u8, u8) {
        crate::outline::text_version(self)
    }
}
