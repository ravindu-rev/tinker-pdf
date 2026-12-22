//! The document others are put into, as a merge comes to know it.
//!
//! What is read of it is read once, as the first document is put in: where its
//! pages are, what its catalog names. What the catalog is to hold is kept here
//! and written once, when the merge ends.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_cos::{CosDocument, DocumentEditor, EditCheckpoint, Name, ObjRef, Object, Resolve};

use super::alike::{Alike, Fuel};
use super::catalog::Catalog;
use super::claims::Claims;
use super::copying::Copying;
use super::forms::{self, Forms};
use super::intents::OutputIntents;
use super::labels::Labels;
use super::layers::Layers;
use super::outline::{self, Outline};
use super::report::{MergeWarning, MergeWarningKind, Merged, Report};
use super::rewrite::{Called, Rewriting, Whose};
use super::room::Room;
use super::scripts::Scripts;
use super::structure::{self, Structure};
use super::trees::{self, NameTrees};
use super::MergeOptions;

/// What a merge knows of the document it puts others in.
pub(super) struct Joined {
    /// The editor as it was before the first was put in, which an unfinished
    /// merge puts back.
    pub(super) before: EditCheckpoint,
    /// The document's own pages, by number.
    own_pages: Arc<[ObjRef]>,
    /// The first object number that is not one of the document's own.
    first_new: u32,
    /// The pages there are by now, by their object numbers.
    pages: HashSet<u32>,
    /// Whether the document says its own pages by reference by now.
    by_reference: bool,
    /// Whether what the document says by name has been heard.
    heard: bool,
    /// What says a page by its number and can say it no other way, and which of
    /// the document's own objects are among it.
    counting: Vec<Counting>,
    counted: HashSet<u32>,
    names: NameTrees,
    forms: Forms,
    structure: Structure,
    outline: Outline,
    labels: Labels,
    layers: Layers,
    intents: OutputIntents,
    catalog: Catalog,
    claims: Claims,
    fuel: Fuel,
    /// How many bytes the documents have by now.
    bytes: u64,
}

/// An object that says a page by its number, which is known once every page has
/// come.
struct Counting {
    /// The object, in the joined document.
    holder: ObjRef,
    /// The pages its own document numbers, here.
    pages: Arc<[ObjRef]>,
}

impl Joined {
    /// What there is to know of the document `editor` edits, as it has it.
    pub(super) fn of(editor: &DocumentEditor) -> Joined {
        let own_pages = editor.page_refs();
        let bytes = editor.document().bytes().len() as u64;
        Joined {
            before: editor.checkpoint(),
            pages: own_pages.iter().map(|page| page.num).collect(),
            own_pages: own_pages.into(),
            first_new: editor.upcoming().num,
            by_reference: false,
            heard: false,
            counting: Vec::new(),
            counted: HashSet::new(),
            names: NameTrees::of(editor),
            forms: Forms::of(editor, &Room::of(bytes)),
            structure: Structure::of(editor),
            outline: Outline::default(),
            labels: Labels::of(editor),
            layers: Layers::default(),
            intents: OutputIntents::of(editor),
            catalog: Catalog::of(editor),
            claims: Claims::of(editor),
            fuel: Fuel::of(editor.document()),
            bytes,
        }
    }

    /// Puts `source`, whose pages are `pages`, in at `index` under the name
    /// `label`, and returns the indices its pages have.
    pub(super) fn put_in(
        &mut self,
        editor: &mut DocumentEditor,
        (source, pages): (&Arc<CosDocument>, Arc<[ObjRef]>),
        (label, index): (&str, u32),
        options: &MergeOptions,
        report: &mut Report<'_>,
    ) -> Range<u32> {
        self.fuel.add(source);
        let bytes = source.bytes().len() as u64;
        self.bytes = self.bytes.saturating_add(bytes);
        let room = Room::of(bytes);
        let named = trees::Source::of(source);
        let form = forms::Source::of(source, &room);
        let tagged = structure::Source::of(source, &pages, &room);
        let outlined = outline::Source::of(source, &pages);
        let labels = Labels::of_source(source, u32::try_from(pages.len()).unwrap_or(u32::MAX));
        let moves = index < editor.page_count() && !self.by_reference;
        if moves || !self.heard {
            self.read_own(editor, moves, report.merged);
        }
        if tagged.is_there() {
            let pages = Arc::clone(&self.own_pages);
            self.structure.begin(editor, &pages, report.merged);
        }
        if outlined.is_there(&options.outline) {
            let own = (&self.names, &self.own_pages[..], &self.pages);
            self.outline.begin(editor, own, &options.outline);
        }

        let theirs = pages.iter().map(|page| page.num).collect();
        let alike = Alike {
            editor,
            source,
            ours: &self.pages,
            theirs: &theirs,
            fuel: &self.fuel,
        };
        let call = (options.renaming, &Arc::from(label));
        let renamed = report.merged.renamed.len();
        let (mut called, names) = self.names.settle(&named, call, &alike, report);
        let (of_form, fields) = self.forms.settle(&form, call, (&alike, &room), report);
        called.form = of_form;
        let at = (&alike, &room, index);
        let (of_structure, mut elements) = self.structure.settle(tagged, call, at, report);
        called.structure = of_structure;
        let outlined = self.outline.settle(outlined, label, &alike, report);
        let layers = self.layers.settle(source, call, (&alike, &room), report);
        self.catalog.declare(source, report);
        let on_pages = self.catalog.has_intents_on_pages() && !pages.is_empty();
        let meant = (on_pages, self.claims.is_archival());
        let intents = self.intents.settle(source, meant, (&alike, &room), report);
        let others = self
            .catalog
            .settle(source, &called, (&alike, &room), report);
        let (threads, others) = others;
        called.threads = Some(threads);
        self.claims.settle(source, report);
        let renamed = report.merged.renamed.iter().skip(renamed);
        called.scripts = Scripts::of(renamed);

        let count = pages.len();
        let rewriting = Rewriting::new(&**source, Whose::Source, pages, called, room);
        let mut copying = Copying::of(editor, source, rewriting);
        self.structure.prepare(&mut copying, &mut elements);
        self.outline.prepare(&mut copying, &outlined);
        self.intents.prepare(&mut copying, &intents);
        let copies = copying.pages(count, index);
        self.pages.extend(copies.iter().map(|page| page.num));
        self.names.add(&mut copying, names, report);
        self.forms.add(&mut copying, fields, report);
        self.structure.add(&mut copying, elements, &copies, report);
        let put_in = (&self.names, &copies[..], &self.pages);
        let place = (&options.outline, index);
        self.outline.add(&mut copying, outlined, put_in, place);
        let count = u32::try_from(copies.len()).unwrap_or(u32::MAX - index);
        self.labels
            .add(&mut copying, labels, (index, count), report);
        self.layers.add(&mut copying, layers, report);
        self.intents.add(&mut copying, intents, &copies);
        self.catalog.add(&mut copying, others, report);
        let called = &copying.rewriting.called;
        self.names.heard(called);
        self.forms.heard(&called.form);
        self.structure.heard(&called.structure);
        called.scripts.end(report);
        if copying.rewriting.is_cut() {
            report.warn(MergeWarningKind::NotAllRewritten);
        }

        let copies: Arc<[ObjRef]> = copies.into();
        for holder in copying.end() {
            let pages = Arc::clone(&copies);
            self.counting.push(Counting { holder, pages });
        }
        index..index + count
    }

    /// Reads the document's own objects: hears what they say by name, has what
    /// says a number that no page has say no page, since one that is put in would
    /// have it, and the same of an article thread, and where its pages are about to
    /// have other numbers (`moves`) has what says one by its number say it by
    /// reference.
    fn read_own(&mut self, editor: &mut DocumentEditor, moves: bool, merged: &mut Merged) {
        let pages = Arc::clone(&self.own_pages);
        let room = Room::of(editor.document().bytes().len() as u64);
        let mut called = self.names.own();
        called.form = self.forms.own();
        called.structure = self.structure.own();
        called.threads = Some(self.catalog.own_threads(editor, &room));
        let own = Rewriting::new(editor, Whose::Own { moves }, pages, called, room);
        for num in editor.object_numbers() {
            if num >= self.first_new {
                break;
            }
            let r = ObjRef::new(num, 0);
            let Ok(object) = Resolve::get(editor, r) else {
                continue;
            };
            let new = own.object(editor, Some(r), &object);
            if own.counts_pages(editor, &object) && self.counted.insert(num) {
                let pages = Arc::clone(&self.own_pages);
                self.counting.push(Counting { holder: r, pages });
            }
            if let Some(object) = new {
                replace(editor, r, object);
            }
        }
        self.names.change_own(editor, &own);
        cut(&own, merged);
        self.names.heard(&own.called);
        self.forms.heard(&own.called.form);
        self.structure.heard(&own.called.structure);
        self.heard = true;
        self.by_reference |= moves;
    }

    /// Writes what the document is to hold of them all.
    pub(super) fn write(mut self, editor: &mut DocumentEditor, merged: &mut Merged) {
        self.count_pages(editor, merged);
        let root = Resolve::trailer(editor).get_ref(Name::ROOT);
        let (Some(root), Some(was)) = (root, editor.catalog()) else {
            return;
        };
        self.catalog.write_version(editor, merged);
        let mut catalog = editor.catalog().unwrap_or_else(|| was.clone());
        let mut replaced = Vec::new();
        self.names.write(editor, &mut catalog, &mut replaced);
        self.forms.write(editor, &mut catalog, &mut replaced);
        (self.structure).write(editor, &mut catalog, &mut replaced, merged);
        self.outline.write(editor, &mut catalog);
        self.labels.write(editor, &mut catalog, &mut replaced);
        let orders_all = self.claims.orders_every_layer();
        let written = (&mut replaced, &mut *merged);
        self.layers.write(editor, &mut catalog, orders_all, written);
        self.intents.write(editor, &mut catalog, &mut replaced);
        let own_pages = &self.own_pages;
        (self.catalog).write(editor, &mut catalog, own_pages, &mut replaced);
        if catalog != was {
            editor.put_dict_stated(root, catalog);
        }
        editor.retire_all(&replaced);
    }

    /// Gives what says a page by its number the number the page has now.
    fn count_pages(&mut self, editor: &mut DocumentEditor, merged: &mut Merged) {
        if self.counting.is_empty() {
            return;
        }
        let order = editor.page_refs();
        let mut at: HashMap<u32, i64> = HashMap::with_capacity(order.len());
        for (index, page) in (0..).zip(&order) {
            at.entry(page.num).or_insert(index);
        }
        // One that was no page's is still none's.
        let past = order.len() as i64;
        let (pages, room) = (Arc::from([]), Room::of(self.bytes));
        let whose = Whose::Own { moves: true };
        let ours = Rewriting::new(editor, whose, pages, Called::default(), room);
        for Counting { holder, pages } in std::mem::take(&mut self.counting) {
            let now = |number: usize| {
                let page = pages.get(number);
                page.and_then(|page| at.get(&page.num))
                    .map_or(past, |at| *at)
            };
            let Ok(object) = Resolve::get(editor, holder) else {
                continue;
            };
            let new = ours.recounted(editor, &object, &now);
            if let Some(new) = new.filter(|new| *new != *object) {
                replace(editor, holder, new);
            }
        }
        cut(&ours, merged);
    }
}

/// Tells that there was more of the document itself that `rewriting` was to have
/// say something else than it had room for.
fn cut(rewriting: &Rewriting, merged: &mut Merged) {
    if rewriting.is_cut() {
        let kind = MergeWarningKind::NotAllRewritten;
        merged.warnings.push(MergeWarning { document: 0, kind });
    }
}

/// Puts `object` where `r` stands, whose data, where it is a stream, stays.
/// Every number in it is one a file states.
fn replace(editor: &mut DocumentEditor, r: ObjRef, object: Object) {
    match object {
        Object::Dict(dict) => {
            editor.put_dict_stated(r, dict);
        }
        object => editor.put_stated(r, object),
    }
}
