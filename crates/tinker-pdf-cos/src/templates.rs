//! The pages that a document has under a name, for others to be made of them (12.7.6 of
//! ISO 32000-1, 12.7.7 of ISO 32000-2): page templates.
//!
//! Feature documentation: `docs/features/forms.md`; a page is made of one by
//! [`crate::DocumentEditor::spawn_page`].

use crate::doc::CosDocument;
use crate::name::Name;
use crate::object::ObjRef;
use crate::pages;
use crate::resolve::Resolve;
use crate::trees::name_tree_of;

/// A page of a document that has a name, to make others of.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PageTemplate {
    /// Its name: the bytes it is filed under, which are what finds it (7.9.6).
    pub name: Vec<u8>,
    /// The object it is.
    pub reference: ObjRef,
    /// Which page of the document it is, counted from 0, or `None` where it is hidden:
    /// on no page a reader is shown, and there only to make others of.
    pub page: Option<u32>,
}

impl PageTemplate {
    /// Whether it is hidden.
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        self.page.is_none()
    }
}

/// The page templates of `doc`: those its `/Names` has under `/Pages`, which are the ones
/// it shows, and then those under `/Templates`, which it does not, each by their names.
///
/// Whether one is hidden is told by the page tree and not by which of the two has it. An
/// entry that is no dictionary, or none of its own, is no page and left out.
#[must_use]
pub fn page_templates(doc: &CosDocument) -> Vec<PageTemplate> {
    named_pages(doc, || pages::references(doc))
}

/// [`page_templates`] of a view whose pages `pages` hands back, asked where there is a
/// name at all.
pub(crate) fn named_pages<R: Resolve + ?Sized>(
    doc: &R,
    pages: impl FnOnce() -> Vec<ObjRef>,
) -> Vec<PageTemplate> {
    let Some(catalog) = doc.catalog() else {
        return Vec::new();
    };
    let names = doc.resolve_key(&catalog, doc.intern(b"Names"));
    let Some(names) = names.as_dict() else {
        return Vec::new();
    };
    let trees = [Name::PAGES, doc.intern(b"Templates")].map(|key| names.get(key));
    let named: Vec<(Vec<u8>, ObjRef)> = trees
        .into_iter()
        .flatten()
        .flat_map(|tree| name_tree_of(doc, tree))
        .filter_map(|(name, page)| Some((name, doc.object_named(&page)?)))
        .filter(|(_, page)| doc.get(*page).is_ok_and(|page| page.as_dict().is_some()))
        .collect();
    if named.is_empty() {
        return Vec::new();
    }
    let shown: std::collections::HashMap<u32, u32> = pages()
        .iter()
        .zip(0..)
        .map(|(page, index)| (page.num, index))
        .collect();
    let named = named.into_iter().map(|(name, reference)| PageTemplate {
        page: shown.get(&reference.num).copied(),
        name,
        reference,
    });
    named.collect()
}
