//! The editor a `PdfEditor` holds.
//!
//! With `whole-surface` there are calls that use one up, and every other says so
//! of one that is: without it there are none, and an editor is there as long as
//! its class is.

use tinker_pdf::DocumentEditor;

#[cfg(feature = "whole-surface")]
mod how {
    use wasm_bindgen::JsError;

    use super::DocumentEditor;

    /// The editor, and nothing once a call has used it up.
    pub type Kept = Option<DocumentEditor>;
    /// What a call answers with that fails of nothing else.
    pub type Answer<T> = Result<T, JsError>;

    fn used_up() -> JsError {
        JsError::new("editor: this object was consumed by an earlier call")
    }

    pub fn kept(editor: DocumentEditor) -> Kept {
        Some(editor)
    }

    pub fn changed(own: &mut Kept) -> Result<&mut DocumentEditor, JsError> {
        own.as_mut().ok_or_else(used_up)
    }

    pub fn reading<T>(own: &Kept, ask: impl FnOnce(&DocumentEditor) -> T) -> Answer<T> {
        own.as_ref().ok_or_else(used_up).map(ask)
    }

    pub fn changing<T>(own: &mut Kept, ask: impl FnOnce(&mut DocumentEditor) -> T) -> Answer<T> {
        changed(own).map(ask)
    }
}

#[cfg(not(feature = "whole-surface"))]
mod how {
    use std::convert::Infallible;

    use super::DocumentEditor;

    /// The editor.
    pub type Kept = DocumentEditor;
    /// What a call answers with that fails of nothing else.
    pub type Answer<T> = T;

    pub fn kept(editor: DocumentEditor) -> Kept {
        editor
    }

    pub fn changed(own: &mut Kept) -> Result<&mut DocumentEditor, Infallible> {
        Ok(own)
    }

    pub fn reading<T>(own: &Kept, ask: impl FnOnce(&DocumentEditor) -> T) -> Answer<T> {
        ask(own)
    }

    pub fn changing<T>(own: &mut Kept, ask: impl FnOnce(&mut DocumentEditor) -> T) -> Answer<T> {
        ask(own)
    }
}

pub use how::{changed, changing, kept, reading, Answer, Kept};
