//! Named destinations (12.3.2.3) on an existing document.

use std::collections::BTreeSet;

use super::DocumentEditor;
use crate::dest::DestKind;
use crate::object::Object;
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
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DestKind, Destination, DocumentBuilder, DocumentEditor, Resolver,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// assert!(editor.add_named_destination(b"terms", 1, DestKind::Fit));
    /// assert!(editor.has_named_destination(b"terms"));
    /// assert!(!editor.add_named_destination(b"terms", 0, DestKind::Fit), "it is taken");
    ///
    /// let view = editor.view()?;
    /// let there = Resolver::new(&view).resolve_named(b"terms");
    /// assert!(matches!(there, Some(Destination::Explicit { page_index: Some(1), .. })));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_named_destination(&mut self, name: &[u8], page: u32, view: DestKind) -> bool {
        let _entry = self.enter("add_named_destination");
        if name.is_empty() || !view.is_writable() {
            return false;
        }
        let Some(page_ref) = self.page_ref(page) else {
            return false;
        };
        if self.catalog().is_none() {
            return false;
        }
        let dests_key = self.intern(b"Dests");
        let (names, _) = self.names_dictionary();
        let entries = names.get(dests_key).map_or(Some(Vec::new()), |tree| {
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
        self.set_names_entry(dests_key, Some(Object::Ref(root)))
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
    /// it. A named target is written when its name is among them and dropped as
    /// dangling when it is not, the rule [`crate::build::DocumentBuilder`]
    /// applies to its own tree.
    pub(super) fn live_destination_names(&self) -> BTreeSet<Vec<u8>> {
        let (names, _) = self.names_dictionary();
        let entries = names.get(self.intern(b"Dests"));
        let entries = entries.map_or(Vec::new(), |root| trees::name_tree_of(self, root));
        crate::sort::set(entries.into_iter().map(|(key, _)| key))
    }
}
