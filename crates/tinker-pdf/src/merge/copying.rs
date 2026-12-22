//! One source being copied into the joined document.

use std::sync::{Arc, Mutex, PoisonError};

use tinker_pdf_cos::{CosDocument, DocumentEditor, GraftMap, ObjRef, Object};

use super::rewrite::Rewriting;

/// A source being copied: its pages first, and then each thing its catalog
/// holds of them, through one map.
pub(super) struct Copying<'c> {
    pub(super) editor: &'c mut DocumentEditor,
    pub(super) rewriting: Arc<Rewriting>,
    map: GraftMap,
    /// The source's objects that say a page by a number, as they are met.
    met: Arc<Mutex<Vec<ObjRef>>>,
    /// The copies of those that are no object there.
    holders: Vec<ObjRef>,
}

impl<'c> Copying<'c> {
    /// `source`, whose objects say here what `rewriting` has them say.
    pub(super) fn of(
        editor: &'c mut DocumentEditor,
        source: &Arc<CosDocument>,
        rewriting: Rewriting,
    ) -> Copying<'c> {
        let rewriting = Arc::new(rewriting);
        let met: Arc<Mutex<Vec<ObjRef>>> = Arc::default();
        let map = GraftMap::of_whole(Arc::clone(source), {
            let (met, rewriting) = (Arc::clone(&met), Arc::clone(&rewriting));
            Arc::new(move |source: &CosDocument, r, object: &Object| {
                if let Some(r) = r.filter(|_| rewriting.counts_pages(source, object)) {
                    met.lock().unwrap_or_else(PoisonError::into_inner).push(r);
                }
                rewriting.object(source, r, object)
            })
        });
        Copying {
            editor,
            rewriting,
            map,
            met,
            holders: Vec::new(),
        }
    }

    /// The document that is copied.
    pub(super) fn source(&self) -> &CosDocument {
        self.map.source()
    }

    /// Copies the first `count` pages of the source to `index`, in order, and
    /// returns them.
    pub(super) fn pages(&mut self, count: usize, index: u32) -> Vec<ObjRef> {
        let mut copies = Vec::with_capacity(count);
        let mut at = index;
        for page in (0..).take(count) {
            // Every page of the index was read to be in it, and is there.
            if let Some(copy) = self.editor.graft_page(&mut self.map, page, at) {
                copies.push(copy);
                at += 1;
            }
        }
        copies
    }

    /// `value`, one of the source's, as it is here. One written in place that
    /// says a page by its number becomes an object, for the number to be given
    /// it in the end.
    pub(super) fn value(&mut self, value: &Object) -> Object {
        let in_place = value.as_objref().is_none();
        let counts = in_place && self.rewriting.counts_pages(self.map.source(), value);
        let value = self.editor.graft(&mut self.map, value);
        if !counts {
            return value;
        }
        let holder = self.editor.allocate();
        self.editor.put_stated(holder, value);
        self.holders.push(holder);
        Object::Ref(holder)
    }

    /// `value`, one of the source's elements or a list of what one holds, as it
    /// is here.
    pub(super) fn element(&mut self, value: &Object) -> Object {
        let there = self.rewriting.element(self.map.source(), value);
        self.value(there.as_ref().unwrap_or(value))
    }

    /// Has `theirs`, an object of the source, be `ours` here: a copy that names
    /// the one names the other.
    pub(super) fn is_here(&mut self, theirs: ObjRef, ours: ObjRef) {
        self.map.set(theirs, ours);
    }

    /// What `value`, one of the source's, names in a table of destinations, as
    /// it is here.
    pub(super) fn named(&mut self, value: &Object) -> Object {
        let there = self.rewriting.named(self.map.source(), value);
        self.value(there.as_ref().unwrap_or(value))
    }

    /// Reads the scripts of `action`, one of the source's that is not copied
    /// since it is here already.
    pub(super) fn read_script(&self, action: &Object) {
        let scripts = &self.rewriting.called.scripts;
        scripts.read_action(self.map.source(), action);
    }

    /// Ends it, and returns the copies that say a page by a number.
    pub(super) fn end(mut self) -> Vec<ObjRef> {
        let met = std::mem::take(&mut *self.met.lock().unwrap_or_else(PoisonError::into_inner));
        for r in met {
            let copy = self.editor.graft(&mut self.map, &Object::Ref(r));
            self.holders.extend(copy.as_objref());
        }
        self.holders
    }
}
