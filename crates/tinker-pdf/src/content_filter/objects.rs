//! What the operators of a stream name in its resources. A filter over what is drawn may
//! have a name stand for something else ([`super::drawn`]).

use std::sync::Arc;

use tinker_pdf_cos::{CosDocument, Name, Object};

use super::drawn::Running;
use crate::DocumentEditor;

/// An entry of a resource dictionary (7.8.3): its category, and its name there.
pub(crate) type Entry<'n> = (&'n [u8], &'n [u8]);

/// What the names of the stream at hand stand for.
pub(crate) struct Objects<'a> {
    pub(super) view: &'a CosDocument,
    pub(super) editor: &'a DocumentEditor,
}

impl Objects<'_> {
    pub(crate) fn intern(&self, bytes: &[u8]) -> Name {
        self.editor.intern(bytes)
    }

    /// What `object` is as the file had it before anything was made of it.
    pub(crate) fn resolve(&self, object: &Object) -> Arc<Object> {
        self.view.resolve(object)
    }

    /// What the resources of the stream at hand had by the name of `entry` before
    /// anything was made of it.
    pub(crate) fn own<H>(&self, at: &Running<H>, (category, name): Entry<'_>) -> Option<Object> {
        at.scope.borrow().own(self.editor, category, name)
    }

    /// The name of `object` in the resources of the stream at hand: that of `entry`, where
    /// nothing else has it. `None` where they can name nothing new.
    pub(crate) fn bind<H>(
        &self,
        at: &mut Running<H>,
        (category, name): Entry<'_>,
        object: Object,
    ) -> Option<Vec<u8>> {
        let mut scope = at.scope.borrow_mut();
        (!at.is_fixed).then(|| scope.bind(self.editor, category, name, object))
    }

    /// Has each thing that the resources of the stream at hand name in `category` be what
    /// `other` says of it, by its name. Where they can be no other they stay what they are.
    pub(crate) fn replace_each<H>(
        &self,
        at: &mut Running<H>,
        category: &[u8],
        other: impl Fn(Name, &Object) -> Option<Object>,
    ) {
        if !at.is_fixed {
            let mut scope = at.scope.borrow_mut();
            scope.replace_each(self.editor, category, other);
        }
    }

    /// Has the resources of the stream at hand name nothing by the name of `entry`, and
    /// hands back what they had. Where they can be no other they go on naming it.
    pub(crate) fn drop_name<H>(
        &self,
        at: &mut Running<H>,
        (category, name): Entry<'_>,
    ) -> Option<Object> {
        let object = self.own(at, (category, name))?;
        if !at.is_fixed {
            let mut scope = at.scope.borrow_mut();
            scope.remove(self.editor, category, name);
        }
        Some(object)
    }
}
