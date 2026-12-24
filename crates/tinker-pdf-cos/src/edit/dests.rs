//! Named destinations (12.3.2.3) on an existing document.

use std::collections::BTreeMap;

use super::DocumentEditor;
use crate::dest::DestKind;
use crate::object::{Dict, Object};
use crate::resolve::Resolve;
use crate::trees;

impl DocumentEditor {
    /// Adds a named destination: `name` resolves to the page at zero-based
    /// `page` in this editor's page order, positioned as `view` says.
    ///
    /// The catalog's `/Names /Dests` tree (7.7.4, 7.9.6) is rewritten as a new
    /// tree holding every entry the old one held plus this one, through the
    /// same tree writer [`crate::build::DocumentBuilder`] uses; the old nodes
    /// are left where they are, unreferenced, so an incremental save touches
    /// the `/Names` dictionary and adds the new nodes and changes nothing
    /// else. A `/Names` dictionary that is an indirect object is replaced at
    /// its own number, so a catalog that shares it is not copied.
    ///
    /// The value written is the explicit destination array, with the page as
    /// an indirect reference — which is the only spelling that survives this
    /// editor's own page reordering.
    ///
    /// Returns false, changing nothing, for an empty name, a name the tree
    /// already holds (7.9.6 maps each key to one value, and which of two the
    /// caller meant is theirs to decide), a page that does not exist, a view
    /// that cannot be written ([`DestKind::is_writable`]), a document with no
    /// catalog, or a tree that would outgrow what this repository's own reader
    /// walks, or has: what is not read of it would be gone from the new one.
    pub fn add_named_destination(&mut self, name: &[u8], page: u32, view: DestKind) -> bool {
        let _entry = self.enter("add_named_destination");
        if name.is_empty() || !view.is_writable() {
            return false;
        }
        let Some(page_ref) = self.page_ref(page) else {
            return false;
        };
        let Some(catalog) = self.catalog() else {
            return false;
        };

        let names_key = self.intern(b"Names");
        let dests_key = self.intern(b"Dests");

        // The `/Names` dictionary as it stands, and where it lives.
        let (names_ref, mut names_dict) = match catalog.get(names_key) {
            Some(Object::Ref(r)) => {
                let resolved = Resolve::get(self, *r).ok();
                (
                    Some(*r),
                    resolved
                        .as_deref()
                        .and_then(Object::as_dict)
                        .cloned()
                        .unwrap_or_default(),
                )
            }
            Some(Object::Dict(dict)) => (None, dict.clone()),
            _ => (None, Dict::new()),
        };

        let entries = names_dict.get(dests_key).map_or(Some(Vec::new()), |tree| {
            trees::whole_name_tree_of(self, tree)
        });
        let Some(mut entries) = entries else {
            return false;
        };
        if entries.iter().any(|(key, _)| key.as_slice() == name) {
            return false;
        }
        // The other entries' numbers are the file's, and this one's worked out.
        let mut added = crate::dest::destination_array(self.doc.names_table(), page_ref, &view);
        crate::write::round_reals(&mut added, &[]);
        entries.push((name.to_vec(), added));

        // Every refusal the tree writer can make is made before it writes a
        // node, so an `Err` here leaves the editor exactly as it was.
        let Ok(root) = self.rewrite_name_tree(entries) else {
            return false;
        };
        names_dict.insert(dests_key, Object::Ref(root));
        match names_ref {
            Some(reference) => {
                self.put(reference, Object::Dict(names_dict));
                true
            }
            None => self.update_catalog(|catalog| {
                catalog.insert(names_key, Object::Dict(names_dict));
            }),
        }
    }

    /// Whether one of the document's named destinations, those of the catalog's
    /// `/Names /Dests` tree (12.3.2.3), is `name`: whether a
    /// [`crate::build::Target::Named`] of that name goes anywhere.
    #[must_use]
    pub fn has_named_destination(&self, name: &[u8]) -> bool {
        let find = || {
            let names = Resolve::resolve_key(self, &self.catalog()?, self.intern(b"Names"));
            let dests = names.as_dict()?.get(self.intern(b"Dests"))?;
            trees::name_tree_lookup_of(self, dests, name)
        };
        find().is_some()
    }

    /// The names the catalog's `/Names /Dests` tree holds as this editor has
    /// it, in the shape [`crate::build::Target::write`] asks for.
    ///
    /// Only the keys are consulted there: a named target is written when its
    /// name is held and dropped as dangling when it is not, the rule
    /// [`crate::build::DocumentBuilder`] applies to its own tree. The page and
    /// view filed beside each key here are placeholders for that reason.
    pub(super) fn live_destination_names(&self) -> BTreeMap<Vec<u8>, (u32, DestKind)> {
        let Some(catalog) = self.catalog() else {
            return BTreeMap::new();
        };
        let names_key = self.intern(b"Names");
        let dests_key = self.intern(b"Dests");
        let names = match catalog.get(names_key) {
            Some(Object::Ref(r)) => Resolve::get(self, *r)
                .ok()
                .as_deref()
                .and_then(Object::as_dict)
                .cloned()
                .unwrap_or_default(),
            Some(Object::Dict(d)) => d.clone(),
            _ => Dict::default(),
        };
        let entries = names.get(dests_key);
        let entries = entries.map_or(Vec::new(), |root| trees::name_tree_of(self, root));
        crate::sort::map(
            entries
                .into_iter()
                .map(|(key, _)| (key, (0, DestKind::Fit))),
        )
    }
}
