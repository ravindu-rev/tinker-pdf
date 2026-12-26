//! The classes written by hand whose objects the projected calls take and hand
//! out as well: each holds the facade's own type as every projected class does
//! (`tinker_pdf_values::Holds`).

use std::ops::Range;
use std::sync::Arc;

use pyo3::prelude::*;
use tinker_pdf::{
    Bitmap, ByteSource, Document, DocumentBuilder, DocumentEditor, EditCheckpoint, PageBuilder,
    SourceMiss, Tag, TrustAnchors,
};
use tinker_pdf_values::{Holds, Spent};

use crate::projected::sources::PyByteSource;
use crate::values::static_method;

pub use crate::signatures::PyTrustAnchors;
pub use crate::{
    PyBitmap, PyBuilder as PyDocumentBuilder, PyCheckpoint, PyDocument, PyEditor, PyPageBuilder,
    PyTag,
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
kept!(PyCheckpoint, EditCheckpoint);
kept!(PyTag, Tag);
kept!(PyTrustAnchors, TrustAnchors);
kept!(PyBitmap, Bitmap);
consumed!(PyEditor, DocumentEditor);
consumed!(PyDocumentBuilder, DocumentBuilder);
consumed!(PyPageBuilder, PageBuilder);

/// A source Python implements.
struct HostSource {
    own: Py<PyAny>,
    /// Asked for once: it is fixed for the life of the source.
    len: u64,
}

impl ByteSource for HostSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        // End of file is a fact of the document's, which no source answers past.
        let start = range.start.min(self.len);
        let end = range.end.min(self.len);
        if start >= end {
            return Ok(Arc::from(&[][..]));
        }
        Python::attach(|py| {
            let own = self.own.bind(py);
            let read = own.call_method1("read", (start, end - start));
            let bytes = read.and_then(|bytes| bytes.extract::<Option<Vec<u8>>>());
            match bytes {
                Ok(Some(bytes)) => Ok(Arc::from(bytes)),
                Ok(None) => Err(SourceMiss::at(range)),
                // Nothing here can raise it: it is shown, and the range is not
                // here.
                Err(error) => {
                    error.write_unraisable(py, Some(own));
                    Err(SourceMiss::at(range))
                }
            }
        })
    }
}

/// A source the host implements: an object with a length, `len(source)`, and
/// `read(offset, size)`, which answers with at most that many bytes from there,
/// or with None where the range is not here, and the open or the read that
/// wanted it fails naming it. It is asked from whatever thread the engine works
/// on, one at a time.
#[pyfunction]
#[pyo3(name = "of")]
fn source_of(source: Bound<'_, PyAny>) -> PyResult<PyByteSource> {
    let len = u64::try_from(source.len()?)?;
    let own = source.unbind();
    let own: Arc<dyn ByteSource> = Arc::new(HostSource { own, len });
    Ok(PyByteSource::holding(own))
}

/// Hangs what is written by hand on the projected classes.
pub fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let of = wrap_pyfunction!(source_of, module)?.into_any();
    static_method(module, "ByteSource", "of", of)
}
