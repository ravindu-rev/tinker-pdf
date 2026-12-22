//! Whether two documents have one thing under a name, or two.

use std::cell::Cell;
use std::collections::HashSet;

use tinker_pdf_cos::{limits, CosDocument, DocumentEditor, ObjRef, Object};

/// What comparing the values of all the documents may still cost.
#[derive(Debug)]
pub(super) struct Fuel(Cell<u64>);

impl Fuel {
    /// For a merge into `document`.
    pub(super) fn of(document: &CosDocument) -> Fuel {
        let fuel = Fuel(Cell::new(limits::MAX_MERGED_COMPARED));
        fuel.add(document);
        fuel
    }

    /// Adds what `document` brings: what is compared grows with the documents,
    /// so what comparing may cost does too.
    pub(super) fn add(&self, document: &CosDocument) {
        let bytes = document.bytes().len() as u64;
        self.0
            .set(self.0.get().saturating_add(bytes.saturating_mul(16)));
    }
}

/// The joined document and a source, whose values are held against each other.
pub(super) struct Alike<'m> {
    pub(super) editor: &'m DocumentEditor,
    pub(super) source: &'m CosDocument,
    /// The pages of the joined document, by their object numbers.
    pub(super) ours: &'m HashSet<u32>,
    /// The source's.
    pub(super) theirs: &'m HashSet<u32>,
    pub(super) fuel: &'m Fuel,
}

impl Alike<'_> {
    /// Whether `ours`, a value here, and `theirs`, one of the source's, are one
    /// thing: they say the same, and neither leads to a page, which is its own
    /// document's however alike the two are. Two that there is no fuel left to
    /// compare are two.
    pub(super) fn are(&self, ours: &Object, theirs: &Object) -> bool {
        let page = |here: bool, r: ObjRef| match here {
            true => self.ours.contains(&r.num),
            false => self.theirs.contains(&r.num),
        };
        let mut fuel = self.fuel.0.get();
        let alike = (self.editor).is_alike(ours, self.source, theirs, &page, &mut fuel);
        self.fuel.0.set(fuel);
        alike
    }
}
