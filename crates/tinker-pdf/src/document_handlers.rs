//! Documents of a format the engine does not read, made by the host.
//!
//! Feature documentation: `docs/features/opening.md`, "A format of the host's".
//!
//! A host that reads a format of its own, or one this engine has no reader for,
//! gives [`crate::OpenOptions::handlers`] a [`DocumentHandler`], and
//! [`crate::Document::open_with`] asks it for what no reader here opens. The host
//! answers with a PDF, made with a [`crate::DocumentBuilder`] as it makes any other
//! or by a converter of its own, so that what is opened is a real document, with a
//! catalog, a page tree and fonts, which everything that reads, draws, searches,
//! edits and saves one takes.
//!
//! # When it is asked, and what for
//!
//! Last of all, and only for a file that would be refused: bytes no signature
//! tells and no object is found in, and a container this build knows and cannot
//! open, a RAR 4 or a ZIP that holds no picture, which is how an office document
//! comes. So a handler takes nothing away from a reader that is there, a damaged
//! PDF least of all, and a host may answer for more than it needs to.
//!
//! It is asked with the first [`crate::standalone::SNIFF_WINDOW`] bytes, whether
//! the file may be its own, and only where it says so with all of them. A streamed
//! open fetches a file whole for a handler that says so, and for no other.

use std::sync::Arc;

use crate::standalone::{first, SNIFF_WINDOW};

/// A host that makes the documents of a format.
///
/// ```
/// use std::sync::Arc;
/// use tinker_pdf::{Document, DocumentBuilder, DocumentHandler, OpenOptions};
///
/// /// Cards of a width and a height, one to a line of the file, under `CARDS`.
/// struct Cards;
///
/// impl DocumentHandler for Cards {
///     fn recognises(&self, head: &[u8]) -> bool {
///         head.starts_with(b"CARDS\n")
///     }
///
///     fn document(&self, bytes: &[u8]) -> Option<Vec<u8>> {
///         let mut builder = DocumentBuilder::new();
///         for line in std::str::from_utf8(bytes).ok()?.lines().skip(1) {
///             let (width, height) = line.split_once(' ')?;
///             builder.add_page(width.parse().ok()?, height.parse().ok()?, |_| {});
///         }
///         Some(builder.finish())
///     }
/// }
///
/// let options = OpenOptions::default().with_handler(Arc::new(Cards));
/// let document = Document::open_with(b"CARDS\n240 150\n90 90\n".as_slice(), &options)?;
/// assert_eq!(document.page_count(), 2);
/// assert_eq!(document.handled_by(), Some(0));
/// # Ok::<(), tinker_pdf::OpenError>(())
/// ```
pub trait DocumentHandler: Send + Sync {
    /// Whether the file that begins with `head` may be of this format: its first
    /// [`crate::standalone::SNIFF_WINDOW`] bytes, or all of a shorter one.
    ///
    /// Every file is one where a handler does not say, which has the whole of each
    /// be asked of [`DocumentHandler::document`].
    fn recognises(&self, head: &[u8]) -> bool {
        let _ = head;
        true
    }

    /// The document that the file `bytes` hold is, as a PDF, or `None` where it is
    /// none of this format after all, and the next handler is asked.
    ///
    /// **The bytes are an untrusted file's.** What is made of them is opened as any
    /// other PDF is, and as nothing else: an answer that is none is
    /// [`crate::OpenError::NotAPdf`]. What the file may cost to read is the host's to
    /// bound.
    fn document(&self, bytes: &[u8]) -> Option<Vec<u8>>;
}

/// A function that takes what [`DocumentHandler::document`] is asked is one, asked
/// of every file that nothing else opens.
impl<F: Fn(&[u8]) -> Option<Vec<u8>> + Send + Sync> DocumentHandler for F {
    fn document(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        self(bytes)
    }
}

/// Whether any of `handlers` says that the file beginning with `head` may be its
/// own.
pub(crate) fn any_recognises(handlers: &[Arc<dyn DocumentHandler>], head: &[u8]) -> bool {
    handlers.iter().any(|handler| handler.recognises(head))
}

/// The PDF of the first of `handlers` that makes a document of `bytes`, and the
/// place of that one among them.
pub(crate) fn made(
    handlers: &[Arc<dyn DocumentHandler>],
    bytes: &[u8],
) -> Option<(usize, Vec<u8>)> {
    let head = first(bytes, SNIFF_WINDOW);
    handlers.iter().enumerate().find_map(|(place, handler)| {
        let pdf = handler
            .recognises(head)
            .then(|| handler.document(bytes))
            .flatten()?;
        Some((place, pdf))
    })
}
