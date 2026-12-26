//! The classes written by hand whose objects the projected calls take and hand
//! out as well: each holds the facade's own type as every projected class does
//! (`tinker_pdf_values::Holds`).

use std::sync::Arc;

use tinker_pdf::{
    Bitmap, Document, DocumentBuilder, DocumentEditor, EditCheckpoint, PageBuilder, Tag,
    TrustAnchors,
};
use tinker_pdf_values::{Holds, Spent};
use wasm_bindgen::prelude::*;

use crate::projected::sources::PdfByteSource;
use crate::PdfSource;

pub use crate::signatures::PdfTrustAnchors;
pub use crate::tagging::PdfTag;
pub use crate::{PdfBitmap, PdfBuilder, PdfCheckpoint, PdfDocument, PdfEditor, PdfPageBuilder};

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

kept!(PdfDocument, Document);
kept!(PdfCheckpoint, EditCheckpoint);
kept!(PdfTag, Tag);
kept!(PdfTrustAnchors, TrustAnchors);
kept!(PdfBitmap, Bitmap);
consumed!(PdfEditor, DocumentEditor);
consumed!(PdfBuilder, DocumentBuilder);
consumed!(PdfPageBuilder, PageBuilder);

#[wasm_bindgen]
impl PdfSource {
    /// The same as a `PdfByteSource`, wherever one is taken: by a source that
    /// counts what is asked of it, for one. What is fed later is read there as
    /// well.
    #[wasm_bindgen(js_name = asByteSource)]
    #[must_use]
    pub fn as_byte_source(&self) -> PdfByteSource {
        PdfByteSource::holding(Arc::clone(&self.inner) as _)
    }
}
