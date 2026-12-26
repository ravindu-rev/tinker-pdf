//! The classes written by hand whose objects the projected calls take and hand
//! out as well: each holds the facade's own type as every projected class does
//! (`tinker_pdf_values::Holds`).

use tinker_pdf::{Document, DocumentBuilder, DocumentEditor, EditCheckpoint, PageBuilder};
use tinker_pdf_values::{Holds, Spent};

pub use crate::{
    PyBuilder as PyDocumentBuilder, PyCheckpoint, PyDocument, PyEditor, PyPageBuilder,
};

/// A class whose object no call uses up: `struct $class { inner: $of }`.
macro_rules! kept {
    ($class:ty, $of:ty) => {
        impl Holds for $class {
            type Of = $of;

            fn holding(inner: $of) -> $class {
                Self { inner }
            }

            fn lend(&self, _: &str) -> Result<&$of, Spent> {
                Ok(&self.inner)
            }

            fn change(&mut self, _: &str) -> Result<&mut $of, Spent> {
                Ok(&mut self.inner)
            }

            fn spend(&mut self, name: &str, _: &'static str) -> Result<$of, Spent> {
                Err(spent(name))
            }
        }
    };
}

/// One a call uses up: `struct $class { inner: Option<$of> }`.
macro_rules! consumed {
    ($class:ty, $of:ty) => {
        impl Holds for $class {
            type Of = $of;

            fn holding(of: $of) -> $class {
                Self { inner: Some(of) }
            }

            fn lend(&self, name: &str) -> Result<&$of, Spent> {
                self.inner.as_ref().ok_or_else(|| spent(name))
            }

            fn change(&mut self, name: &str) -> Result<&mut $of, Spent> {
                self.inner.as_mut().ok_or_else(|| spent(name))
            }

            fn spend(&mut self, name: &str, _: &'static str) -> Result<$of, Spent> {
                self.inner.take().ok_or_else(|| spent(name))
            }
        }
    };
}

/// These classes keep no record of the call that used their object up.
fn spent(name: &str) -> Spent {
    Spent {
        name: name.to_owned(),
        by: "an earlier call",
    }
}

kept!(PyDocument, Document);
kept!(PyEditor, DocumentEditor);
kept!(PyCheckpoint, EditCheckpoint);
consumed!(PyDocumentBuilder, DocumentBuilder);
consumed!(PyPageBuilder, PageBuilder);
