//! The handles written by hand whose objects the projected calls take and hand
//! out as well: each holds the facade's own type as every projected handle does
//! (`tinker_pdf_values::Holds`).

use tinker_pdf::{
    Bitmap, Document, DocumentBuilder, DocumentEditor, EditCheckpoint, PageBuilder, Tag,
    TrustAnchors,
};
use tinker_pdf_values::{Holds, Spent};

use crate::{
    Consumable, TpdfBitmap, TpdfBuilder, TpdfCheckpoint, TpdfDocument, TpdfEditor, TpdfPageBuilder,
    TpdfTag, TpdfTrustAnchors,
};

/// A handle no call uses up: `struct $handle { inner: $of }`. A call that would
/// has a clone, or is one no surface projects.
macro_rules! kept {
    ($handle:ty, $of:ty) => {
        impl Holds for $handle {
            type Of = $of;

            fn holding(inner: $of) -> $handle {
                Self { inner }
            }

            fn lend(&self, _: &str) -> Result<&$of, Spent> {
                Ok(&self.inner)
            }

            fn change(&mut self, _: &str) -> Result<&mut $of, Spent> {
                Ok(&mut self.inner)
            }

            fn spend(&mut self, name: &str, _: &'static str) -> Result<$of, Spent> {
                Err(Spent {
                    name: name.to_owned(),
                    by: "no call",
                })
            }
        }
    };
}

/// One a call uses up: `struct $handle { inner: Consumable<$of> }`.
macro_rules! consumed {
    ($handle:ty, $of:ty) => {
        impl Holds for $handle {
            type Of = $of;

            fn holding(of: $of) -> $handle {
                let inner = Consumable::new(of);
                Self { inner }
            }

            fn lend(&self, name: &str) -> Result<&$of, Spent> {
                let own = self.inner.inner.as_ref();
                own.ok_or_else(|| self.inner.spent(name))
            }

            fn change(&mut self, name: &str) -> Result<&mut $of, Spent> {
                let spent = self.inner.spent(name);
                self.inner.inner.as_mut().ok_or(spent)
            }

            fn spend(&mut self, name: &str, by: &'static str) -> Result<$of, Spent> {
                let spent = self.inner.spent(name);
                let own = self.inner.inner.take().ok_or(spent)?;
                self.inner.spent_by = by;
                Ok(own)
            }
        }
    };
}

impl<T> Consumable<T> {
    fn spent(&self, name: &str) -> Spent {
        Spent {
            name: name.to_owned(),
            by: self.spent_by,
        }
    }
}

kept!(TpdfDocument, Document);
kept!(TpdfCheckpoint, EditCheckpoint);
kept!(TpdfBitmap, Bitmap);
kept!(TpdfTag, Tag);
kept!(TpdfTrustAnchors, TrustAnchors);
consumed!(TpdfEditor, DocumentEditor);
consumed!(TpdfBuilder, DocumentBuilder);
consumed!(TpdfPageBuilder, PageBuilder);
