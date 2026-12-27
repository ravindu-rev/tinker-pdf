//! Pages made of page templates (12.7.6 of ISO 32000-1, 12.7.7 of ISO 32000-2).
//!
//! A page has its own of what can be of one page only: its annotations, the fields that their
//! widgets are of, and what they do, where that says one of these. What is only drawn, or handed
//! on, is the template's, which both then name: the content, the resources, an appearance, a
//! file.
//!
//! A field is found by its name, so each gets one that no other has, by the scheme that an FDF
//! file's template has for it (`/Rename`, 12.7.7.3.3): in front of what it is called on the
//! template is `P5.REPEAT_0.`, for the page's number, the template's name, and how many of that
//! template's were on a page of that number before. An FDF file may have the fields keep their
//! names instead, and then the page has further widgets of the ones there are ([`kept`]).
//!
//! An FDF file also lays several templates on one page. The first of them is the page then, and
//! what each of the others draws is drawn over that ([`drawn`]).
//!
//! A template may be in another document too, and what a page has of it is copied then
//! ([`other`]).
//!
//! Any number of pages may be asked for, of a form of any number of fields. So the names that the
//! form has are read once for all of them ([`named`]), each template is too ([`read`]), and what
//! is added to a list of the document's is added when all are made.

mod drawn;
mod kept;
mod named;
mod other;
mod read;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use super::forms::{SkippedWidget, MAX_NAME_BYTES};
use super::{without, DocumentEditor};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{integer_at, Resolve};
use crate::templates::{named_pages, PageTemplate};
use crate::text_string::encode_text_string;
use crate::warn::WarningKind;

use drawn::{First, Over};
use kept::{Kept, More, NewField};
use named::{Named, Names};
pub use other::TemplateSource;
use other::{Defaults, Source};
use read::{Kind, Says, Template};

/// A page that was made of a template ([`DocumentEditor::spawn_page`]).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Object, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 };
/// # let text = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField::new("guest", text))?;
/// # let page = editor.page_ref(0).ok_or("no page")?;
/// # let tree = editor.add_name_tree(vec![(b"GUEST".to_vec(), Object::Ref(page))])?;
/// # let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
/// # editor.set_entry("/Root/Names", Object::Dict(names))?;
/// // Another page for a guest, whose fields are found by what stands in front of their names.
/// let made = editor.spawn_page(b"GUEST", 1)?;
/// assert_eq!(editor.page_ref(1), Some(made.page));
/// editor.fill_field(&format!("{}guest", made.prefix), "B. Clerk")?;
/// let names = editor.fields().into_iter().map(|field| field.name);
/// assert!(names.eq(["guest", "P2.GUEST_0.guest"]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnedPage {
    /// The page.
    pub page: ObjRef,
    /// What stands in front of what each of its fields is called on the template, such as
    /// `P5.REPEAT_0.`; empty where the template has no field.
    pub prefix: String,
    /// How many of its scripts say what one of the fields is called on the template, or are
    /// too long to be read for it. A script is not edited: it goes on asking for the
    /// template's field.
    pub scripts: usize,
}

/// Why no page was made of a template.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, SpawnError};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// // The document has no page by this name to make others of.
/// assert_eq!(editor.spawn_page(b"GUEST", 1), Err(SpawnError::NoSuchTemplate));
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpawnError {
    /// The document has no template of this name.
    ///
    /// Remedy: name a template that `Document::page_templates` lists.
    NoSuchTemplate,
    /// The page would stand past the end of the document.
    ///
    /// Remedy: put the page at an index that the document has, or right after
    /// its last.
    PastTheEnd {
        /// How many pages it has.
        pages: u32,
    },
    /// The page's fields would be under one that is a field to fill in, which can have
    /// none under it (12.7.3.2).
    ///
    /// Remedy: rename that field, or the template's.
    NameTaken {
        /// What that field is called.
        field: String,
    },
}

impl std::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpawnError::NoSuchTemplate => f.write_str("there is no page template of this name"),
            SpawnError::PastTheEnd { pages } => {
                write!(
                    f,
                    "a page would stand past the end of the {pages} there are"
                )
            }
            SpawnError::NameTaken { field } => {
                write!(
                    f,
                    "the field {field} is one to fill in and can have none under it"
                )
            }
        }
    }
}

impl std::error::Error for SpawnError {}

/// A template that one of the pages that are made has ([`DocumentEditor::make_pages`]).
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct LaidTemplate {
    /// The place of the document that it is in among the others that there are, or `None` for
    /// one of this.
    pub other: Option<usize>,
    /// The page that it is, or `None` for one that is not there and has a place all the same.
    pub template: Option<ObjRef>,
    /// What it is called.
    pub name: Vec<u8>,
    /// Whether its fields are called otherwise on the page, or are those that there are.
    pub is_renamed: bool,
}

/// What has come of the pages that [`DocumentEditor::make_pages`] was asked for.
#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MadePages {
    /// Each of them.
    pub pages: Vec<MadePage>,
    /// The widgets on them whose look could not be drawn, of those that need another than they
    /// have on the template.
    pub skipped: Vec<SkippedWidget>,
}

/// One of the pages that [`DocumentEditor::make_pages`] makes.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MadePage {
    /// The page, or `None` where none of its templates is on it.
    pub page: Option<ObjRef>,
    /// What has become of each of them.
    pub templates: Vec<Result<MadeTemplate, Unlaid>>,
}

/// What a template is on a page that was made.
#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MadeTemplate {
    /// What stands in front of what the fields are called on the template that have a name of
    /// their own on the page; empty where none has.
    pub prefix: String,
    /// As [`SpawnedPage::scripts`].
    pub scripts: usize,
    /// The fields that were to keep their names and have `prefix` in front of them all the same,
    /// since something else has the name.
    pub moved: Vec<String>,
}

/// Why a template is not on a page.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unlaid {
    /// It is no page.
    NoPage,
    /// Its fields would be under this one, as [`SpawnError::NameTaken`] has it.
    NameTaken { field: String },
    /// There is no room for what the page would have its own of, or there is more to draw than is
    /// read.
    TooMuch,
}

/// How many bytes a template on a page counts for beside what that has its own of.
const LAID: usize = 1024;

/// Something of a document that templates are in: the place of that among those, and the number
/// that it has there.
type Of = (usize, u32);

/// Pages that are being made.
struct Making<'m> {
    /// The documents that templates are in, first the one that the pages are made in.
    sources: Vec<Source<'m>>,
    names: Names,
    /// How many bytes what the fields of the templates are called, and take from those above
    /// them, may come to yet.
    titles: usize,
    defaults: Defaults,
    /// Where each template is that is laid, by the number that it is named by.
    at: HashMap<Of, Option<ObjRef>>,
    /// The templates whose fields keep their names, and the fields that are to be made of
    /// theirs.
    kept: HashMap<Of, Rc<Kept>>,
    new: Vec<NewField>,
    /// Those of these that are calculated, by the document and the place there of what they are
    /// made of.
    kept_calculated: Vec<((usize, usize), ObjRef)>,
    templates: HashMap<Kind, Rc<Template>>,
    /// What each template draws where it is over another: `None` for nothing.
    forms: HashMap<Of, Option<ObjRef>>,
    /// What a page has of each that has something over it.
    firsts: HashMap<Of, Rc<First>>,
    /// How many bytes of script have been read.
    scripts: usize,
    /// What is to be listed: beneath each field, by its number, and by the form.
    kids: BTreeMap<u32, (ObjRef, Vec<ObjRef>)>,
    fields: Vec<ObjRef>,
    calculated: Vec<ObjRef>,
    joined: BTreeMap<u32, (ObjRef, More)>,
    /// The widgets that are to be drawn, by their numbers.
    undrawn: HashSet<u32>,
    /// Whether another document has brought a field to sign.
    signs: bool,
    /// How many bytes may be read and written yet.
    left: usize,
}

impl<'m> Making<'m> {
    fn of(
        editor: &DocumentEditor,
        others: &'m mut [TemplateSource],
        mut room: usize,
    ) -> Making<'m> {
        let own = Source::of(editor);
        let names = Names::of(editor, &own.form);
        // Nothing is added to them of the document's own.
        let defaults = match others.is_empty() {
            true => Defaults::default(),
            false => Defaults::of(editor),
        };
        let mut sources = vec![own];
        for other in others {
            sources.push(Source::other(editor, other, &mut room));
        }
        Making {
            sources,
            names,
            titles: limits::MAX_FIELD_BYTES,
            defaults,
            at: HashMap::new(),
            kept: HashMap::new(),
            new: Vec::new(),
            kept_calculated: Vec::new(),
            templates: HashMap::new(),
            forms: HashMap::new(),
            firsts: HashMap::new(),
            scripts: 0,
            kids: BTreeMap::new(),
            fields: Vec::new(),
            calculated: Vec::new(),
            joined: BTreeMap::new(),
            undrawn: HashSet::new(),
            signs: false,
            left: room,
        }
    }

    /// Takes `cost` from the room there is. There is none any more after what finds too little.
    fn pay(&mut self, cost: usize) -> Result<(), Unlaid> {
        let left = self.left.checked_sub(cost);
        self.left = left.unwrap_or(0);
        left.map(|_| ()).ok_or(Unlaid::TooMuch)
    }

    /// Has `field` be beneath `above`, or beneath none.
    fn beneath(&mut self, above: Option<ObjRef>, field: ObjRef) {
        match above {
            None => self.fields.push(field),
            Some(above) => {
                let kids = self.kids.entry(above.num);
                kids.or_insert_with(|| (above, Vec::new())).1.push(field);
            }
        }
    }
}

/// Which page a template is laid on, and as which of those that this has.
struct Place {
    /// What the page has in the document, 1 for the first there is.
    number: u64,
    ordinal: u64,
    /// Where the page is to be, if something may name it already.
    at: Option<ObjRef>,
}

/// A page that is being made, from its first template on.
struct Page {
    /// Where it is, and what it is, its annotations aside.
    at: ObjRef,
    dict: Dict,
    annotations: Vec<Object>,
    /// The template that it is, and the place of the document that this is in.
    template: ObjRef,
    from: usize,
    /// What is drawn over that, with what it has for that.
    over: Vec<ObjRef>,
    first: Option<Rc<First>>,
}

impl DocumentEditor {
    /// The page templates of the document as this editor has it, as
    /// [`crate::templates::page_templates`] lists a document's.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, Dict, DocumentBuilder, DocumentEditor, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 160 60 re S"));
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let page = editor.page_ref(0).ok_or("no page")?;
    /// # let tree = editor.add_name_tree(vec![(b"GUEST".to_vec(), Object::Ref(page))])?;
    /// # let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
    /// # editor.set_entry("/Root/Names", Object::Dict(names))?;
    /// // A page for each of three more guests.
    /// let template = editor.page_templates().into_iter().next().ok_or("no template")?;
    /// assert_eq!(template.page, Some(0));
    /// for _ in 0..3 {
    ///     editor.spawn_page(&template.name, editor.page_count())?;
    /// }
    /// assert_eq!(editor.page_count(), 4);
    /// assert_eq!(editor.page_templates().len(), 1, "what is made of one is none");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn page_templates(&self) -> Vec<PageTemplate> {
        named_pages(self, || self.page_refs())
    }

    /// Makes a page of the template that is called `name`, and puts it before the page at
    /// `index`, or after the last.
    ///
    /// It is drawn as the template is, by the same content and resources, has a copy of
    /// each of its annotations, and says which template it is of
    /// (`/TemplateInstantiated`). It is no template itself, and has no part in the
    /// document's structure tree, nor in an article that runs through the template.
    ///
    /// Each field of the template is another one there, which has the same value until one
    /// of the two is filled in, and is called what it is on the template with
    /// `P5.REPEAT_0.` in front, for the fifth page and a template called `REPEAT`. The last
    /// number is the least that no field has yet: 0 for the first page of the template that
    /// is made the fifth, and 1 for one that is made the fifth after it. A full stop in the
    /// template's name parts the name of a field as any other does. A field that is
    /// calculated is so after those that were before (`/CO`), one that is signed on the
    /// template is not on the page, and an action that hides, resets or sends one of the
    /// template's fields does that to the page's.
    ///
    /// # Errors
    /// [`SpawnError`], and then nothing was written.
    pub fn spawn_page(&mut self, name: &[u8], index: u32) -> Result<SpawnedPage, SpawnError> {
        let _entry = self.enter("spawn_page");
        let pages = self.page_count();
        let templates = self.page_templates();
        let template = templates.iter().find(|template| template.name == name);
        let template = template.ok_or(SpawnError::NoSuchTemplate)?;
        if index > pages {
            return Err(SpawnError::PastTheEnd { pages });
        }
        let template = LaidTemplate {
            other: None,
            template: Some(template.reference),
            name: name.to_vec(),
            is_renamed: true,
        };
        self.transaction(|editor| {
            let mut making = editor.making(&mut [], usize::MAX);
            let made = editor.make_page(&[template], (index, None), &mut making);
            editor.end(making);
            let laid = made.templates.into_iter().next().ok_or(Unlaid::NoPage);
            match (made.page, laid.and_then(|laid| laid)) {
                (Some(page), Ok(made)) => Ok(SpawnedPage {
                    page,
                    prefix: made.prefix,
                    scripts: made.scripts,
                }),
                (_, Err(Unlaid::NameTaken { field })) => Err(SpawnError::NameTaken { field }),
                _ => Err(SpawnError::NoSuchTemplate),
            }
        })
    }

    /// Makes `pages` of the templates that each is to have, and puts them after the last, as an
    /// FDF file has pages for a document (12.7.7.3.3): of each template there is on it what
    /// [`DocumentEditor::spawn_page`] has on a page, the first of them is what the page is, with
    /// its size and what is done as it is opened, and what the others draw is over that, in the
    /// space of the page, each after the one before.
    ///
    /// The fields of a template that is renamed are under a name that has its place among those
    /// of the page for its number, or the first after that which no field has. Those of another
    /// keep their names: what the page has are further widgets of the fields that there are, and
    /// where there is none of the name one that is made of the template's, with its value. What
    /// cannot be so is under such a name instead: a field to sign, one whose name has something
    /// else than a field of its kind, and a button that is not the one there is where either says
    /// what its states stand for (Table 227 `/Opt`).
    ///
    /// A template may be in one of `others` as well: what the page has of it is copied then, and
    /// what it draws with once for all of them.
    ///
    /// What is read and written for the pages comes to no more than `room` bytes, which has what
    /// is left of it after, and to what the others hold. A template that is no page, or finds no
    /// room, is left out, and so is a page that is left with none.
    #[doc(hidden)]
    pub fn make_pages(
        &mut self,
        pages: &[Vec<LaidTemplate>],
        others: &mut [TemplateSource],
        room: &mut usize,
    ) -> MadePages {
        let _entry = self.enter("make_pages");
        if pages.is_empty() {
            return MadePages::default();
        }
        let made = self.transaction(|editor| {
            let mut making = editor.making(&mut *others, *room);
            editor.keep_names(pages, &mut making);
            let awaited = editor.awaited(pages, &mut making);
            let pages = pages.iter().zip(awaited);
            let made = pages.map(|(page, at)| {
                let index = editor.page_count();
                editor.make_page(page, (index, at), &mut making)
            });
            let pages: Vec<MadePage> = made.collect();
            *room = making.left;
            let skipped = editor.end(making);
            let is_any = pages.iter().any(|page| page.page.is_some());
            let made = MadePages { pages, skipped };
            // What was made ready for pages is not there where there are none.
            match is_any {
                true => Ok(made),
                false => Err(made),
            }
        });
        for other in others {
            other.part_from_pages();
        }
        made.unwrap_or_else(|none| none)
    }

    /// Begins to make pages of the templates of this document and `others`, for which no more
    /// than `room` bytes are read and written.
    fn making<'m>(&mut self, others: &'m mut [TemplateSource], room: usize) -> Making<'m> {
        // First, since what a node above a template says inline then has an object of its
        // own, for a page to name.
        self.ensure_order();
        Making::of(self, others, room)
    }

    /// Where each of `pages` is to be that is the first to have some template of another document,
    /// for what is copied of that to name before it is there.
    fn awaited(&mut self, pages: &[Vec<LaidTemplate>], making: &mut Making) -> Vec<Option<ObjRef>> {
        let mut met = HashSet::new();
        let pages = pages.iter().map(|page| {
            let mut at = None;
            for laid in page {
                let template = self.laid_at(laid, making);
                let new = template.filter(|(from, at)| met.insert((*from, at.num)));
                let map = new.and_then(|(from, template)| Some((making.map(from)?, template)));
                if let Some((map, template)) = map {
                    let at = *at.get_or_insert_with(|| self.allocate());
                    map.set(template, at);
                }
            }
            at
        });
        pages.collect()
    }

    /// Makes the page at `index` of `templates`, where it is awaited if it is.
    fn make_page(
        &mut self,
        templates: &[LaidTemplate],
        (index, at): (u32, Option<ObjRef>),
        making: &mut Making,
    ) -> MadePage {
        making.names.next_page();
        let mut page = None;
        let templates = templates.iter().zip(0..).map(|(laid, ordinal)| {
            let (from, template) = self.laid_at(laid, making).ok_or(Unlaid::NoPage)?;
            let kind = Kind {
                from,
                template,
                is_renamed: laid.is_renamed,
                is_first: page.is_none(),
            };
            let template = self.template_of(kind, making)?;
            let on = Place {
                number: u64::from(index) + 1,
                ordinal,
                at,
            };
            self.lay(&template, &laid.name, on, &mut page, making)
        });
        let templates = templates.collect();
        let page = page.map(|page| {
            let mut dict = page.dict;
            if !page.annotations.is_empty() {
                dict.insert(self.intern(b"Annots"), Object::Array(page.annotations));
            }
            match &page.first {
                Some(first) => {
                    let resources = Object::Dict(first.resources().clone());
                    let resources = self.brought(resources, page.from, making);
                    let resources = resources.as_dict().cloned().unwrap_or_default();
                    self.put_page_over(page.at, dict, (first, resources), &page.over);
                }
                None => self.put_stated(page.at, Object::Dict(dict)),
            }
            self.is_made_of(page.at, page.from, page.template);
            self.ensure_order().insert(index as usize, page.at);
            page.at
        });
        MadePage { page, templates }
    }

    /// Where the template is that `laid` names, after the place of the document that it is in.
    fn laid_at(&self, laid: &LaidTemplate, making: &mut Making) -> Option<(usize, ObjRef)> {
        let from = laid.other.map_or(0, |other| other.saturating_add(1));
        let named = laid.template?;
        let view = making.view(from);
        // One of a document that there is none of is nowhere.
        let there = view.as_deref().or((from == 0).then_some(self))?;
        let at = making.at.entry((from, named.num));
        let at = at.or_insert_with(|| there.object_named(&Object::Ref(named)));
        at.map(|at| (from, at))
    }

    /// The template of this `kind`, read for the first page that is made of it.
    fn template_of(&self, kind: Kind, making: &mut Making) -> Result<Rc<Template>, Unlaid> {
        if let Some(known) = making.templates.get(&kind) {
            return Ok(Rc::clone(known));
        }
        making.pay(1)?;
        let view = making.view(kind.from);
        let there = view.as_deref().unwrap_or(self);
        let version = self.text_version();
        let template = there.read_template(kind, version, making);
        let template = template.ok_or(Unlaid::NoPage)?;
        making.pay(template.weight())?;
        let template = Rc::new(template);
        making.templates.insert(kind, Rc::clone(&template));
        Ok(template)
    }

    /// Lays `template`, which is called `name`, on `page`, or has it be that where there is none
    /// yet.
    fn lay(
        &mut self,
        template: &Template,
        name: &[u8],
        on: Place,
        page: &mut Option<Page>,
        making: &mut Making,
    ) -> Result<MadeTemplate, Unlaid> {
        // All that can come in the way of it, before anything is written.
        let mut parts = Vec::new();
        let mut prefix = String::new();
        if !template.names.is_empty() {
            let apart = making.names.apart(on.number, name, on.ordinal);
            parts = apart.map_err(|field| Unlaid::NameTaken { field })?;
            prefix = parts.join(".") + ".";
        }
        making.pay(template.cost(&parts, &prefix).saturating_add(LAID))?;
        let from = template.from;
        let at = template.own.first().map(|page| page.at);
        let at = at.ok_or(Unlaid::NoPage)?;
        let view = making.view(from);
        let mut over = None;
        if let Some(page) = &mut *page {
            let there = view.as_deref().unwrap_or(self);
            let drawn = there.over((from, at), making)?;
            if page.first.is_none() && !matches!(drawn, Over::Nothing) {
                let view = making.view(page.from);
                let there = view.as_deref().unwrap_or(self);
                let first = there.first((page.from, page.template), making)?;
                making.pay(first.weight())?;
                page.first = Some(first);
            }
            over = Some(drawn);
        }

        let form = over.and_then(|over| self.put_over((from, at), over, making));
        let above = self.groups(&parts, making);
        let to = page.as_ref().map(|page| page.at).or(on.at);
        let mut to = vec![to.unwrap_or_else(|| self.allocate())];
        to.extend(template.own.iter().skip(1).map(|_| self.allocate()));
        let own = |place: usize| to.get(place).copied();
        let mut beneath: HashMap<usize, Option<ObjRef>> = HashMap::new();
        beneath.extend(template.tops.iter().map(|top| (*top, above)));
        // A field that is not there yet is made for the first of its widgets.
        for (place, widget) in &template.joined {
            let joined = template.kept.widgets.get(widget);
            let field = joined.and_then(|joined| self.field_at(joined.field, making));
            let new = joined.zip(field).zip(own(*place));
            if let Some(((joined, field), widget)) = new {
                beneath.insert(*place, Some(field));
                let more = making.joined.entry(field.num);
                let more = more.or_insert_with(|| (field, More::default()));
                more.1.add(widget, joined);
            }
        }
        let mut fields = HashMap::new();
        for (field, stands) in &template.kept.fields {
            let stands = making.stands_at(*stands);
            fields.extend(stands.map(|stands| (*field, stands)));
        }

        if let Some(map) = making.map(from) {
            // Where a copy names something that the page has its own of.
            let fields = fields.iter().map(|(field, stands)| (*field, *stands));
            let places = template.places.iter();
            let places = places.filter_map(|(num, place)| Some((*num, own(*place)?)));
            for (num, here) in fields.chain(places) {
                map.set(ObjRef::new(num, 0), here);
            }
        }

        // What is copied names what the template does until it is.
        let none = HashMap::new();
        let (named, fields) = match view.is_some() {
            true => (&[][..], &none),
            false => (&to[..], &fields),
        };
        let version = self.text_version();
        let mut of_the_page = Dict::new();
        for (place, (own, at)) in template.own.iter().zip(&to).enumerate() {
            let there = view.as_deref().unwrap_or(self);
            let mut says = Says {
                editor: there,
                template,
                to: named,
                fields,
                prefix: &prefix,
                version,
            };
            let object = there.walked(&own.object, own.part, &mut says, 0);
            let object = match self.brought(object, from, making) {
                Object::Dict(page) if place == 0 => {
                    of_the_page = page;
                    continue;
                }
                Object::Dict(mut field) => {
                    if let Some(Some(above)) = beneath.get(&place) {
                        field.insert(Name::PARENT, Object::Ref(*above));
                    }
                    Object::Dict(field)
                }
                object => object,
            };
            self.put_stated(*at, object);
            self.is_made_of(*at, from, own.at);
        }
        for top in template.tops.iter().filter_map(|top| own(*top)) {
            making.beneath(above, top);
        }
        let calculated = template.calculated.iter();
        making
            .calculated
            .extend(calculated.filter_map(|field| own(*field)));
        let undrawn = template.undrawn.iter().filter_map(|widget| own(*widget));
        making.undrawn.extend(undrawn.map(|widget| widget.num));
        making.signs |= template.signs;

        let key = self.intern(b"Annots");
        let mut annotations = match of_the_page.get(key) {
            Some(Object::Array(listed)) => listed.clone(),
            _ => Vec::new(),
        };
        for annotation in &mut annotations {
            if let Object::Dict(annotation) = annotation {
                self.restyle(annotation, from, making);
            }
        }
        match page {
            None => {
                of_the_page = without(&of_the_page, key);
                // One that is text of two bytes a character cannot be said by a name (7.3.5).
                let is_a_name = (1..=MAX_NAME_BYTES).contains(&name.len()) && !name.contains(&0);
                if is_a_name {
                    let key = self.intern(b"TemplateInstantiated");
                    of_the_page.insert(key, self.name_object(name));
                }
                *page = to.first().map(|page| Page {
                    at: *page,
                    dict: of_the_page,
                    annotations,
                    template: at,
                    from,
                    over: Vec::new(),
                    first: None,
                });
            }
            Some(page) => {
                page.annotations.extend(annotations);
                page.over.extend(form);
            }
        }
        Ok(MadeTemplate {
            prefix,
            scripts: template.scripts,
            moved: template.kept.moved.clone(),
        })
    }

    /// The last of the fields that are called `titles` themselves, each beneath the one before
    /// it, for others to be beneath: those there are, and those that are made.
    fn groups(&mut self, titles: &[String], making: &mut Making) -> Option<ObjRef> {
        let mut above = None;
        let mut name = String::new();
        for title in titles {
            if !name.is_empty() {
                name.push('.');
            }
            name.push_str(title);
            if let Some(Named::Group(group)) = making.names.get(&name) {
                above = Some(*group);
                continue;
            }
            let mut dict = Dict::new();
            let title = encode_text_string(title, self.text_version());
            dict.insert(self.intern(b"T"), Object::String(title));
            dict.insert(Name::KIDS, Object::Array(Vec::new()));
            if let Some(above) = above {
                dict.insert(Name::PARENT, Object::Ref(above));
            }
            let group = self.allocate();
            self.put(group, Object::Dict(dict));
            making.beneath(above, group);
            making.names.insert(name.clone(), Named::Group(group));
            above = Some(group);
        }
        above
    }

    /// Notes that `new` is made of the object `at` of the document at `from`.
    fn is_made_of(&mut self, new: ObjRef, from: usize, at: ObjRef) {
        // That of another document is none that a save has to know of.
        if from == 0 {
            self.record_copy(new, at);
        }
    }

    /// Lists what `making` has for the lists of the document, once its pages are there, and has
    /// their widgets be drawn that are to be. Those that could not be.
    fn end(&mut self, mut making: Making) -> Vec<SkippedWidget> {
        if making.titles == 0 {
            // It may have been another document that was told so.
            let document = self.document();
            document.warn_once(None, WarningKind::FieldTreeTruncated);
        }
        for (above, kids) in making.kids.into_values() {
            if let Some((at, mut dict)) = self.dictionary_at(above) {
                let kids = kids.into_iter().map(Object::Ref).collect();
                if self.extend_list(&mut dict, Name::KIDS, kids) {
                    self.put_stated(at, Object::Dict(dict));
                }
            }
        }
        making.kept_calculated.sort_unstable();
        let kept = making.kept_calculated.into_iter().map(|(_, field)| field);
        let calculated = kept.chain(making.calculated).collect();
        let lists: [(&[u8], Vec<ObjRef>); 2] = [(b"Fields", making.fields), (b"CO", calculated)];
        let has_defaults = !making.defaults.is_as_it_was();
        let is_other = lists.iter().any(|(_, more)| !more.is_empty());
        if is_other || has_defaults || making.signs {
            if let Some((home, mut form)) = self.acroform() {
                let mut is_other = has_defaults;
                for (key, more) in lists.into_iter().filter(|(_, more)| !more.is_empty()) {
                    let more = more.into_iter().map(Object::Ref).collect();
                    is_other |= self.extend_list(&mut form, self.intern(key), more);
                }
                if has_defaults {
                    self.extend_defaults(&mut form, making.defaults);
                }
                let key = self.intern(b"SigFlags");
                let flags = integer_at(self, &form, key).unwrap_or(0);
                if making.signs && flags & 1 == 0 {
                    form.insert(key, Object::Int(flags | 1));
                    is_other = true;
                }
                if is_other {
                    self.put_acroform(home, form);
                }
            }
        }
        self.give_widgets(making.joined, &making.undrawn)
    }
}
