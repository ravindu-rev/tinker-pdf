//! The page templates of a document that is being edited.

use super::DocumentEditor;
use crate::templates::{named_pages, PageTemplate};

impl DocumentEditor {
    /// The page templates of the document as this editor has it, as
    /// [`crate::templates::page_templates`] lists a document's.
    #[must_use]
    pub fn page_templates(&self) -> Vec<PageTemplate> {
        named_pages(self, || self.page_refs())
    }
}
