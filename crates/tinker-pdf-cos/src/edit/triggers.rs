//! What a document has done, and on what: its actions set where they are set off (12.6.3), and
//! the scripts that are run as it is opened (12.6.4.16).
//!
//! An action is written where it is set off, inside the dictionary that has it, and not as an
//! object that others could come to name. A dictionary of additional actions that several pages,
//! fields or annotations share stays as it is for the others: the one that is changed has a copy
//! of it from then on. An action or a script that nothing has any more is deleted, so that a
//! rewrite has none of it.

use core::fmt;

use super::{without, DocumentEditor, FieldEvent};
use crate::dest::{Action, Resolver, UnwritableAction, Writer};
use crate::doc::CosDocument;
use crate::form::{self, DocumentScript, ScriptBudget};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::text_string::{decode_text_string, encode_text_string};
use crate::trees::{self, TreeWriteError};

/// What is done to a document that it can have an action for (12.6.3 Table 197). The action has
/// to be a script.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     Action, ActionPlace, CosDocument, DocumentBuilder, DocumentEditor, DocumentEvent, Script,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let event = DocumentEvent::WillPrint;
/// let script = Script::Source("this.getField(\"printed\").value = \"yes\";".to_string());
/// editor.set_actions(&ActionPlace::Document(event), &[Action::JavaScript(script)])?;
/// // Where the catalog has it, among its additional actions.
/// let key = String::from_utf8_lossy(event.key());
/// assert!(editor.object_at(&format!("/Root/AA/{key}")).is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DocumentEvent {
    /// It is about to be closed: `/WC`.
    WillClose,
    /// It is about to be saved: `/WS`.
    WillSave,
    /// It was saved: `/DS`.
    DidSave,
    /// It is about to be printed: `/WP`.
    WillPrint,
    /// It was printed: `/DP`.
    DidPrint,
}

impl DocumentEvent {
    /// The key that its action is under in the catalog's additional-actions dictionary.
    #[must_use]
    pub fn key(self) -> &'static [u8] {
        match self {
            DocumentEvent::WillClose => b"WC",
            DocumentEvent::WillSave => b"WS",
            DocumentEvent::DidSave => b"DS",
            DocumentEvent::WillPrint => b"WP",
            DocumentEvent::DidPrint => b"DP",
        }
    }
}

/// What is done to a page that it can have an action for (12.6.3 Table 195).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     Action, ActionPlace, CosDocument, DestKind, Destination, DocumentBuilder, DocumentEditor,
/// #     PageEvent,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// // The first page is one that sends its reader on to the last.
/// let opened = ActionPlace::Page { page: 0, event: PageEvent::Opened };
/// editor.set_actions(&opened, &[Action::Named(b"LastPage".to_vec())])?;
/// let key = String::from_utf8_lossy(PageEvent::Opened.key());
/// assert!(editor.object_at(&format!("/Root/Pages/Kids/0/AA/{key}")).is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PageEvent {
    /// It is opened, by going to it or as the first that is shown: `/O`.
    Opened,
    /// It is closed, by going to another: `/C`.
    Closed,
}

impl PageEvent {
    /// The key that its action is under in the page's additional-actions dictionary.
    #[must_use]
    pub fn key(self) -> &'static [u8] {
        match self {
            PageEvent::Opened => b"O",
            PageEvent::Closed => b"C",
        }
    }
}

/// Where a document has an action, which is what sets it off (12.6.3).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     actions_at, Action, ActionPlace, CosDocument, DocumentBuilder, DocumentEditor,
/// #     DocumentEvent, PageEvent, Script,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let script = Action::JavaScript(Script::Source("1;".to_string()));
/// # editor.set_actions(&ActionPlace::Document(DocumentEvent::WillSave), &[script])?;
/// # editor.set_actions(&ActionPlace::Open, &[Action::Named(b"LastPage".to_vec())])?;
/// # let document = editor.view()?;
/// // What a document does by itself, before anybody has touched a field of it.
/// let places = [
///     ActionPlace::Open,
///     ActionPlace::Document(DocumentEvent::WillSave),
///     ActionPlace::Page { page: 0, event: PageEvent::Opened },
/// ];
/// let counts = places.map(|place| actions_at(&document, &place).len());
/// assert_eq!(counts, [1, 1, 0]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ActionPlace {
    /// The document is opened: the catalog's `/OpenAction` (7.7.2 Table 28).
    Open,
    /// Something is done to the document: the catalog's `/AA`.
    Document(DocumentEvent),
    /// A page is opened or closed: its `/AA`.
    Page {
        /// Which page, from zero.
        page: u32,
        /// What is done to it.
        event: PageEvent,
    },
    /// Something is done to a field: its `/AA`, or, for what is done to an annotation, that of
    /// each of its widgets.
    Field {
        /// The field's fully qualified name (12.7.3.2).
        name: String,
        /// What is done to it.
        event: FieldEvent,
    },
    /// An annotation is activated: the `/A` of a link, a widget or a screen, or a link's `/Dest`.
    Annotation(ObjRef),
    /// Something else is done to an annotation: the `/AA` of a widget or a screen.
    AnnotationEvent {
        /// The annotation.
        annotation: ObjRef,
        /// What is done to it: one of those that are not a field's
        /// ([`FieldEvent::is_of_the_field`]).
        event: FieldEvent,
    },
}

/// Why actions were not set ([`DocumentEditor::set_actions`]), or a script of the document was
/// not ([`DocumentEditor::set_document_script`]). Nothing is changed then.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     Action, ActionError, ActionPlace, CosDocument, DocumentBuilder, DocumentEditor,
/// #     DocumentEvent,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// // What is done as a document is closed can be a script, and nothing else.
/// let closing = ActionPlace::Document(DocumentEvent::WillClose);
/// let refused = editor.set_actions(&closing, &[Action::Named(b"LastPage".to_vec())]);
/// assert_eq!(refused, Err(ActionError::NotAScript("Named".to_string())));
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ActionError {
    /// The document has no catalog to say it in.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or open a
    /// whole copy of it.
    NoCatalog,
    /// It has no page at this place.
    ///
    /// Remedy: name a page that the document has. Pages count from 0.
    NoSuchPage(u32),
    /// It has no field of this name.
    ///
    /// Remedy: name a field by the name that `DocumentEditor::fields` lists.
    NoSuchField(String),
    /// The object is no annotation, or one of a type that has no action of the kind.
    ///
    /// Remedy: name an annotation of a type that has such an action.
    NotThere(ObjRef),
    /// The link would do nothing (12.5.6.5): one that is to do nothing is taken out.
    ///
    /// Remedy: remove the link with `DocumentEditor::remove_annotation`, where
    /// it is to do nothing.
    LinkToNothing(ObjRef),
    /// An annotation has no action for this: it is done to a field.
    ///
    /// Remedy: name the field, and not one of its widgets.
    OfAField(FieldEvent),
    /// What is done to the document, and what a field is formatted, changed, validated and
    /// calculated by, can be a script alone (Tables 196 and 197), and this is the type of an
    /// action that is none.
    ///
    /// Remedy: write what is to be done there as a script.
    NotAScript(String),
    /// An action says less than its type asks for, or what no reader would find.
    ///
    /// Remedy: give the action all that its type asks for (12.6.4).
    Unwritable(UnwritableAction),
    /// The scripts of the document cannot be written again as a tree (7.9.6): there would be more
    /// than are read, or not all that there are can be, and those would be lost.
    Scripts(TreeWriteError),
}

impl fmt::Display for ActionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ActionError::NoCatalog => f.write_str("the document has no catalog"),
            ActionError::NoSuchPage(page) => write!(f, "the document has no page {page}"),
            ActionError::NoSuchField(name) => write!(f, "no field named {name:?}"),
            ActionError::NotThere(object) => {
                write!(f, "{object} is no annotation that has such an action")
            }
            ActionError::LinkToNothing(link) => write!(f, "the link {link} would do nothing"),
            ActionError::OfAField(event) => {
                let key = String::from_utf8_lossy(event.key()).into_owned();
                write!(
                    f,
                    "an annotation has no action for /{key}, which is a field's"
                )
            }
            ActionError::NotAScript(subtype) => {
                write!(
                    f,
                    "a script alone can be done here, and not a /{subtype} action"
                )
            }
            ActionError::Unwritable(why) => why.fmt(f),
            ActionError::Scripts(why) => why.fmt(f),
        }
    }
}

impl std::error::Error for ActionError {}

impl From<UnwritableAction> for ActionError {
    fn from(why: UnwritableAction) -> ActionError {
        ActionError::Unwritable(why)
    }
}

impl From<TreeWriteError> for ActionError {
    fn from(why: TreeWriteError) -> ActionError {
        ActionError::Scripts(why)
    }
}

/// The entry of a dictionary that has an action.
#[derive(Clone, Copy)]
enum Entry {
    /// One of the dictionary's own.
    Own(&'static [u8]),
    /// One of its `/AA`.
    Additional(&'static [u8]),
}

impl ActionPlace {
    fn entry(&self) -> Entry {
        match self {
            ActionPlace::Open => Entry::Own(b"OpenAction"),
            ActionPlace::Document(event) => Entry::Additional(event.key()),
            ActionPlace::Page { event, .. } => Entry::Additional(event.key()),
            ActionPlace::Field { event, .. } => Entry::Additional(event.key()),
            ActionPlace::Annotation(_) => Entry::Own(b"A"),
            ActionPlace::AnnotationEvent { event, .. } => Entry::Additional(event.key()),
        }
    }

    /// Whether what is done here is a script and nothing else.
    fn is_for_scripts(&self) -> bool {
        match self {
            ActionPlace::Document(_) => true,
            ActionPlace::Field { event, .. } => event.is_of_the_field(),
            _ => false,
        }
    }

    /// The dictionaries that have what is set off here: more than one only for what is done to
    /// the annotations of a field that has several.
    fn owners<R: Resolve + ?Sized>(
        &self,
        doc: &R,
        fields: impl FnOnce() -> Vec<form::Field>,
        page: impl FnOnce(u32) -> Option<ObjRef>,
    ) -> Result<Vec<ObjRef>, ActionError> {
        let typed = |annotation: ObjRef, types: &[&[u8]]| {
            let own = typed(doc, annotation, types).map(|own| vec![own]);
            own.ok_or(ActionError::NotThere(annotation))
        };
        match self {
            ActionPlace::Open | ActionPlace::Document(_) => {
                let root = doc.trailer().get_ref(Name::ROOT);
                root.map(|root| vec![root]).ok_or(ActionError::NoCatalog)
            }
            ActionPlace::Page { page: at, .. } => page(*at)
                .map(|page| vec![page])
                .ok_or(ActionError::NoSuchPage(*at)),
            ActionPlace::Field { name, event } => {
                let field = fields().into_iter().find(|field| field.name == *name);
                let field = field.ok_or_else(|| ActionError::NoSuchField(name.clone()))?;
                Ok(match event.is_of_the_field() {
                    true => vec![field.reference],
                    false => field.widgets,
                })
            }
            ActionPlace::Annotation(annotation) => {
                typed(*annotation, &[b"Link", b"Widget", b"Screen"])
            }
            ActionPlace::AnnotationEvent { event, .. } if event.is_of_the_field() => {
                Err(ActionError::OfAField(*event))
            }
            ActionPlace::AnnotationEvent { annotation, .. } => {
                typed(*annotation, &[b"Widget", b"Screen"])
            }
        }
    }
}

/// The object that `annotation` leads to, where that is an annotation of one of `types`.
fn typed<R: Resolve + ?Sized>(doc: &R, annotation: ObjRef, types: &[&[u8]]) -> Option<ObjRef> {
    let (at, object) = doc.object_behind(annotation)?;
    let subtype = doc.resolve_key(object.as_dict()?, doc.intern(b"Subtype"));
    let subtype = doc.name_bytes(subtype.as_name()?)?;
    types.contains(&subtype.as_ref()).then_some(at)
}

/// What `place` of `doc` sets off, in the order in which it is performed (12.6.2): one action,
/// and what follows it; and nothing where the document has none there, or has no such place.
///
/// Of a field whose widgets differ in what is done to each, it is that of the first that has
/// something done.
#[must_use]
pub fn actions_at(doc: &CosDocument, place: &ActionPlace) -> Vec<Action> {
    let page = |at| crate::pages::references(doc).get(at as usize).copied();
    let owners = place.owners(doc, || form::fields(doc), page);
    let resolver = Resolver::new(doc);
    let done = |owner: ObjRef| {
        let owner = doc.get(owner).ok()?;
        let owner = owner.as_dict()?;
        let actions = match place.entry() {
            Entry::Own(b"A") => resolver.actions_of(owner),
            Entry::Own(key) => resolver.chain(owner.get(doc.intern(key))?),
            Entry::Additional(key) => {
                let all = doc.resolve_key(owner, doc.intern(b"AA"));
                resolver.chain(all.as_dict()?.get(doc.intern(key))?)
            }
        };
        (!actions.is_empty()).then_some(actions)
    };
    let owners = owners.unwrap_or_default();
    owners.into_iter().find_map(done).unwrap_or_default()
}

impl DocumentEditor {
    /// Has `place` set off `actions`, one after the other (12.6.2), and nothing else, or, with
    /// none, nothing at all. [`crate::actions_at`] reads them back.
    ///
    /// A link that went to a place or did something else does what it is given now, and has to
    /// do something. The form's
    /// order of calculation (12.7.2 Table 218) has a field that comes to be calculated after all
    /// the others, and no longer has one that is calculated no more.
    ///
    /// Nothing is performed, and a script is not looked into: whether the engine's own
    /// interpreter has what it calls is said when it is run.
    ///
    /// A document opens at its last page:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     actions_at, Action, ActionPlace, CosDocument, DestKind, Destination, DocumentBuilder,
    /// #     DocumentEditor, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let last = Action::GoTo(Destination::Explicit {
    ///     page_index: Some(1),
    ///     page_ref: editor.page_ref(1),
    ///     kind: DestKind::Fit,
    /// });
    /// editor.set_actions(&ActionPlace::Open, &[last.clone()])?;
    /// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// assert_eq!(actions_at(&saved, &ActionPlace::Open), [last]);
    ///
    /// editor.set_actions(&ActionPlace::Open, &[])?;
    /// assert!(actions_at(&*editor.view()?, &ActionPlace::Open).is_empty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`ActionError`], with nothing changed.
    pub fn set_actions(
        &mut self,
        place: &ActionPlace,
        actions: &[Action],
    ) -> Result<(), ActionError> {
        let _entry = self.enter("set_actions");
        let owners = place.owners(self, || self.fields(), |at| self.page_ref(at))?;
        let is_script = |action: &&Action| matches!(action, Action::JavaScript(_));
        if place.is_for_scripts() {
            if let Some(other) = actions.iter().find(|action| !is_script(action)) {
                let subtype = String::from_utf8_lossy(other.subtype()).into_owned();
                return Err(ActionError::NotAScript(subtype));
            }
        }
        if let (ActionPlace::Annotation(link), []) = (place, actions) {
            if typed(self, *link, &[b"Link"]).is_some() {
                return Err(ActionError::LinkToNothing(*link));
            }
        }
        let page = |at| self.page_ref(at);
        let writer = Writer {
            names: self.document().names_table(),
            version: self.text_version(),
            page: &page,
        };
        let action = writer.sequence(actions)?.map(Object::Dict);
        let mut left = Vec::new();
        for owner in &owners {
            let Some((at, dict)) = self.dictionary_at(*owner) else {
                continue;
            };
            let now = self.with_action(&dict, place.entry(), action.clone());
            let others = dict.iter().filter(|(key, was)| now.get(*key) != Some(was));
            left.extend(others.flat_map(|(_, was)| self.referred(was, Some(at))));
            self.put_stated(at, Object::Dict(now));
        }
        if let ActionPlace::Field {
            event: FieldEvent::Calculate,
            ..
        } = place
        {
            let calculated = owners.iter().map(|field| (*field, action.is_some()));
            let calculated: Vec<(ObjRef, bool)> = calculated.collect();
            self.calculate_these(&calculated);
        }
        if !left.is_empty() {
            self.let_go(left);
        }
        Ok(())
    }

    /// `dict` with `action` in its `entry`, or without one.
    fn with_action(&self, dict: &Dict, entry: Entry, action: Option<Object>) -> Dict {
        let with = |dict: &Dict, key: &[u8], value: Option<Object>| {
            let key = self.intern(key);
            let mut dict = match &value {
                Some(_) => dict.clone(),
                None => without(dict, key),
            };
            if let Some(value) = value {
                dict.insert(key, value);
            }
            dict
        };
        match entry {
            // Table 173: a link that has the one has not the other.
            Entry::Own(b"A") => with(&without(dict, self.intern(b"Dest")), b"A", action),
            Entry::Own(key) => with(dict, key, action),
            Entry::Additional(key) => {
                let (all, _) = self.dictionary_in(dict.get(self.intern(b"AA")));
                let all = with(&all, key, action);
                let all = (!all.is_empty()).then_some(Object::Dict(all));
                with(dict, b"AA", all)
            }
        }
    }

    /// The scripts that are run as the document is opened (`/Names /JavaScript`, 7.7.4), as this
    /// editor has them, in the order of their names, which is the order they are run in.
    /// [`crate::form::document_scripts`] is a document's.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// editor.set_document_script("rates", "function rate() { return 0.19; }")?;
    /// editor.set_document_script("greeting", "app.alert(\"Welcome\");")?;
    /// // The rate has changed, and nobody is to be greeted any more.
    /// editor.set_document_script("rates", "function rate() { return 0.25; }")?;
    /// assert!(editor.remove_document_script("greeting")?);
    /// let scripts = editor.document_scripts();
    /// assert_eq!(scripts.len(), 1);
    /// assert_eq!(scripts[0].script.source(), Some("function rate() { return 0.25; }"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn document_scripts(&self) -> Vec<DocumentScript> {
        form::document_scripts_in(self, &mut ScriptBudget::new())
    }

    /// Has the document run `script` as it is opened (7.7.4, 12.6.4.16), under `name`: in the
    /// place of the one that it has under it, or beside those that it has. The functions it
    /// defines are there for every other script of the document.
    ///
    /// The scripts are run in the order of their names (7.9.6), compared as bytes.
    ///
    /// # Errors
    ///
    /// [`ActionError`], with nothing changed: a document with no catalog, a script that is longer
    /// than one that is read, and scripts of the document that cannot be written again.
    pub fn set_document_script(&mut self, name: &str, script: &str) -> Result<(), ActionError> {
        let _entry = self.enter("set_document_script");
        if self.catalog().is_none() {
            return Err(ActionError::NoCatalog);
        }
        let action = Action::JavaScript(form::Script::Source(script.to_owned()));
        let writer = Writer {
            names: self.document().names_table(),
            version: self.text_version(),
            page: &|_| None,
        };
        let written = writer.sequence(std::slice::from_ref(&action))?;
        self.restate_script(name, written.map(Object::Dict))
            .map(drop)
    }

    /// Has the document no longer run the script called `name` as it is opened, and says whether
    /// it did.
    ///
    /// # Errors
    ///
    /// [`ActionError::Scripts`] where not all the scripts of the document can be read, so that
    /// writing them again without the one would lose others. Nothing is changed then.
    pub fn remove_document_script(&mut self, name: &str) -> Result<bool, ActionError> {
        let _entry = self.enter("remove_document_script");
        self.restate_script(name, None)
    }

    /// Has the tree of the document's scripts say `action` for `name`, or nothing. Whether it
    /// said something for it.
    fn restate_script(&mut self, name: &str, action: Option<Object>) -> Result<bool, ActionError> {
        let key = self.intern(b"JavaScript");
        let old = self.names_dictionary().0.get(key).cloned();
        let entries = old.as_ref().map_or(Some(Vec::new()), |tree| {
            trees::whole_name_tree_of(self, tree)
        });
        let mut entries = entries.ok_or(TreeWriteError::ReadShort)?;
        let is_it = |own: &[u8]| decode_text_string(own) == name;
        // One that it has twice is one under that name, said twice.
        let holder = old.as_ref().and_then(Object::as_objref);
        let gone = entries.iter().filter(|(own, _)| is_it(own));
        let gone = gone.map(|(_, script)| self.referred(script, holder));
        let gone: Vec<Vec<ObjRef>> = gone.collect();
        let was_there = !gone.is_empty();
        entries.retain(|(own, _)| !is_it(own));
        if !was_there && action.is_none() {
            return Ok(false);
        }
        // What the tree is refused for is found as it is written.
        self.transaction(|editor| {
            if let Some(action) = action {
                let at = editor.allocate();
                editor.put_stated(at, action);
                let own = encode_text_string(name, editor.text_version()).bytes;
                entries.push((own, Object::Ref(at)));
            }
            let tree = match entries.is_empty() {
                true => None,
                false => Some(Object::Ref(editor.rewrite_name_tree(entries)?)),
            };
            editor.set_names_entry(key, tree);
            if let Some(old) = &old {
                editor.retire(old, &[Name::KIDS]);
            }
            let left = gone.concat();
            if !left.is_empty() {
                editor.let_go(left);
            }
            Ok(was_there)
        })
    }
}
