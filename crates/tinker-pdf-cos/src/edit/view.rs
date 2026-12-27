//! The editor's state as a document of its own.

use std::sync::Arc;

use super::DocumentEditor;
use crate::doc::{CosDocument, OpenError};
use crate::work::Work;
use crate::write::{WriteMode, WriteOptions};

impl DocumentEditor {
    /// A [`CosDocument`] in which everything this editor has done resolves:
    /// every object it has put or allocated, every stream it has written,
    /// every deletion (as null), the page order and the trailer entries.
    ///
    /// For a caller that must hand an `Arc<CosDocument>` to something built
    /// over a document — a page's resources, an interpreter — and needs that
    /// thing to see an object this editor has only just allocated.
    /// [`DocumentEditor::shared_document`] is the file as it was opened, and
    /// an editor's new objects are invisible through it; [`crate::Resolve`]
    /// sees them but is not a `CosDocument`.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let added = editor.insert_page(1, 595.0, 842.0).ok_or("not inserted")?;
    /// let view = editor.view()?;
    /// let page = pages::at(&view, 1).ok_or("not in the view")?;
    /// assert_eq!(page.reference, added);
    /// assert_eq!(page.display_size(), (595.0, 842.0));
    /// assert!(pages::at(editor.document(), 1).is_none(), "the file is as it was");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # How
    ///
    /// The update section of the editor is built in memory and the document
    /// reopened over it ([`CosDocument::reopen`]). So object numbers are the
    /// editor's own — a reference the editor handed out means the same object
    /// here — and everything the view reads, it reads through the ordinary
    /// reader, filters and all. An untouched editor answers with the document
    /// it was opened with, and no copy.
    ///
    /// The section is the one [`DocumentEditor::save_update`] writes, but that
    /// what the document says of pages taken out of it is in the view, as it
    /// is in the editor.
    ///
    /// **An encrypted document** is viewed decrypted: the update is sealed
    /// with the file's own key, as a save seals it (7.6.2), and the view is
    /// given the security handler the document was authenticated with, so
    /// the original objects and the new ones decrypt alike. A document that
    /// was never authenticated gives a view that was not either — the same
    /// state, not a better one.
    ///
    /// # Cost
    ///
    /// The section and a read of it, every call: the document's bytes are
    /// neither copied nor walked again, and every object the edits leave
    /// alone is the document's own, parsed once between them. A document the
    /// reopen cannot keep — streamed, linearized, repaired, shifted — is read
    /// whole with the section, as [`CosDocument::reopen`] says. A view is a
    /// snapshot: edits made after it are not in it, so a caller that edits
    /// and then reads again takes another.
    ///
    /// # Errors
    ///
    /// [`OpenError`] when the bytes do not reopen — which for a document
    /// this reader opened, with an update this writer wrote, is a defect in
    /// one of the two rather than a property of the input — and
    /// [`OpenError::SourceUnavailable`] for a streamed document whose bytes
    /// cannot all be fetched.
    pub fn view(&self) -> Result<Arc<CosDocument>, OpenError> {
        self.view_with(None)
    }

    /// [`DocumentEditor::view`], counting what reading the section parsed into
    /// `work`, as [`CosDocument::reopen_counted`] does. An untouched editor's
    /// view reads nothing and counts nothing.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Work};
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..100 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let work = Work::new();
    /// editor.view_counted(&work)?;
    /// assert_eq!(work.stats().xref_entries_read, 0);
    /// editor.rotate_page(40, 90);
    /// editor.view_counted(&work)?;
    /// // The head of the table and the page, of a document of two hundred objects.
    /// assert_eq!(work.stats().xref_entries_read, 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`DocumentEditor::view`].
    pub fn view_counted(&self, work: &Work) -> Result<Arc<CosDocument>, OpenError> {
        self.view_with(Some(work))
    }

    fn view_with(&self, work: Option<&Work>) -> Result<Arc<CosDocument>, OpenError> {
        if !self.is_dirty() {
            return Ok(Arc::clone(&self.doc));
        }
        let update = self.update_section(&WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        });
        let reopened = match work {
            Some(work) => CosDocument::reopen_counted(&self.doc, update, work)?,
            None => CosDocument::reopen(&self.doc, update)?,
        };
        Ok(Arc::new(reopened.document))
    }
}
