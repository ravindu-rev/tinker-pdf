//! Cleaning content: what a document draws, written plainly
//! (ROADMAP row ED-04).
//!
//! Feature documentation: `docs/features/editing.md`, "Cleaning".
//!
//! [`apply`] rewrites the content of every page of a [`DocumentEditor`], and of
//! every stream the pages name, and [`page`] of one page. Neither changes what
//! is drawn, to the last byte of a render, nor the text that is read.
//!
//! ```
//! use tinker_pdf::clean::{self, CleanOptions};
//! use tinker_pdf::{Document, DocumentBuilder};
//!
//! let mut builder = DocumentBuilder::new();
//! builder.add_page(200.0, 100.0, |page| {
//!     page.raw(b"q 0.50 0 0 .5 0 0 cm % half as large\n 0 0 10.0 10 re f Q");
//! });
//! let document = Document::open(builder.finish())?;
//! let mut editor = document.editor();
//! clean::apply(&mut editor, &CleanOptions::default());
//! let page = editor.page_ref(0).expect("the page");
//! let content = editor.stream_bytes(editor.page_contents(page)[0]).expect("its content");
//! assert_eq!(content, b"q\n0.5 0 0 0.5 0 0 cm\n0 0 10 10 re\nf\nQ\n");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use tinker_pdf_content::clean::{Cleaner, Cleaning};
use tinker_pdf_cos::ObjRef;

use crate::content_filter::{Applied, FilterError, Pass};
use crate::nested::Nested;
use crate::DocumentEditor;

/// What a cleaning does; by default everything it can.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanOptions {
    /// Writes every operator on a line of its own, its operands before it with a
    /// space between each: numbers in their shortest form, names and strings
    /// escaped where they have to be. Comments go, and operands no operator
    /// takes at the end of a stream.
    ///
    /// An inline image keeps its bytes from its `BI` through its `EI`.
    pub normalise: bool,
}

impl Default for CleanOptions {
    fn default() -> CleanOptions {
        CleanOptions { normalise: true }
    }
}

/// What a cleaning did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CleanReport {
    /// The objects written: each content stream that changed, or the copy made of
    /// one that other pages draw otherwise, and each page that names such a copy.
    /// Empty where everything was clean.
    pub written: Vec<ObjRef>,
    /// The pages and the streams left as they were, because written plainly they
    /// would be more than 64 MiB longer.
    pub left: Vec<ObjRef>,
}

/// Cleans the content of every page, and of every stream the pages name: their
/// forms, their soft masks' groups, their tiling patterns' cells, the procedures
/// of their Type 3 fonts and their annotations' appearances, at any remove.
///
/// Each stream is written where it is and once, for every page that draws it.
pub fn apply(editor: &mut DocumentEditor, options: &CleanOptions) -> CleanReport {
    let cleaning = options.cleaning();
    let mut cleaned = CleanReport::default();
    let mut pass = Pass::new(editor);
    let applied = pass.filter_every_page(
        false,
        || Cleaner::new(cleaning),
        |page, _, let_through| {
            if let_through.is_err() {
                cleaned.left.push(page);
            }
        },
    );
    cleaned.written.extend(applied.written);
    let mut nested = Nested::default();
    for index in 0..pass.editor().page_count() {
        clean_nested(&mut pass, index, cleaning, &mut nested, &mut cleaned);
    }
    cleaned
}

/// Cleans the content of page `index`, and of every stream it names, as
/// [`apply`] does. `None` where there is no such page.
pub fn page(
    editor: &mut DocumentEditor,
    index: u32,
    options: &CleanOptions,
) -> Option<CleanReport> {
    let page = editor.page_ref(index)?;
    let cleaning = options.cleaning();
    let mut cleaned = CleanReport::default();
    let mut pass = Pass::new(editor);
    let applied = pass.filter_page(index, false, &mut Cleaner::new(cleaning));
    cleaned.note(page, applied);
    let nested = &mut Nested::default();
    clean_nested(&mut pass, index, cleaning, nested, &mut cleaned);
    Some(cleaned)
}

/// Cleans the streams page `index` names that no page before it did.
fn clean_nested(
    pass: &mut Pass<'_>,
    index: u32,
    cleaning: Cleaning,
    nested: &mut Nested,
    cleaned: &mut CleanReport,
) {
    let Some(page) = pass.editor().page_ref(index) else {
        return;
    };
    for stream in nested.reached_by(pass.editor(), page) {
        let applied = pass.filter_stream(stream, false, &mut Cleaner::new(cleaning));
        cleaned.note(stream, applied);
    }
}

impl CleanOptions {
    fn cleaning(&self) -> Cleaning {
        Cleaning {
            normalise: self.normalise,
        }
    }
}

impl CleanReport {
    /// Notes what came of cleaning the content of `of`.
    fn note(&mut self, of: ObjRef, applied: Result<Applied, FilterError>) {
        match applied {
            Ok(applied) => self.written.extend(applied.written),
            Err(FilterError::TooLarge { .. }) => self.left.push(of),
            // A stream that does not decode draws nothing.
            Err(_) => {}
        }
    }
}
