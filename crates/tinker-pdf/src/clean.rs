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
//!
//! # A page's content, put right
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.raw(b"q 0.5 g 0.5 g 20 20 60 40 re f");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::clean::{self, CleanOptions, CleanReport};
//!
//! let mut editor = document.editor();
//! let done: CleanReport =
//!     clean::page(&mut editor, 0, &CleanOptions::default()).ok_or("a page")?;
//! // Something that was opened was not closed, and one colour was set twice.
//! assert_eq!((done.restores_added, done.colours_dropped), (1, 1));
//! // Once it is so there is nothing left to do.
//! let again = clean::apply(&mut editor, &CleanOptions::default());
//! assert_eq!((again.restores_added, again.colours_dropped), (0, 0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! One thing alone, for a caller who wants every other byte as it was:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.raw(b"q 0.5 g 0.5 g 20 20 60 40 re f");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::clean::{self, CleanOptions};
//!
//! let options = CleanOptions { balance: true, ..CleanOptions::NONE };
//! let done = clean::apply(&mut document.editor(), &options);
//! assert_eq!((done.restores_added, done.colours_dropped), (1, 0));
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
    /// Gives every `q` its `Q` (8.4.2): a `Q` that restores nothing goes, and
    /// what is still saved where the content ends is restored there, a path and
    /// a text object of a page's own left open ended first.
    pub balance: bool,
    /// Takes out what sets a colour that nothing is painted in (8.6.8): one that
    /// another follows first, or its `Q`, or the end of the content, and one
    /// that was in force already.
    pub colours: bool,
    /// Has the content of a page leave nothing to what is put after it. Where it
    /// sets anything outside every `q`, all of it goes in one; and what it leaves
    /// open is closed, its marked-content sequences among it (14.6.1). Balances
    /// too, whatever [`CleanOptions::balance`] says.
    ///
    /// Content that saves 64 deep, as deep as this engine follows, stays out of
    /// one `q` more.
    pub isolate: bool,
}

impl CleanOptions {
    /// A cleaning that does nothing, to ask for some of it with.
    pub const NONE: CleanOptions = CleanOptions {
        normalise: false,
        balance: false,
        colours: false,
        isolate: false,
    };
}

impl Default for CleanOptions {
    fn default() -> CleanOptions {
        CleanOptions {
            normalise: true,
            balance: true,
            colours: true,
            isolate: true,
        }
    }
}

/// What a cleaning did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CleanReport {
    /// The objects written: each content stream that changed, or the copy made of
    /// one that other pages draw otherwise, and each page that names such a copy.
    /// Empty where everything was clean.
    pub written: Vec<ObjRef>,
    /// The `Q`s put where the content of a page or of a stream ended with
    /// something saved.
    pub restores_added: usize,
    /// The `Q`s taken out that restored nothing.
    pub restores_dropped: usize,
    /// The operators taken out that set a colour nothing was painted in, or the
    /// one in force.
    pub colours_dropped: usize,
    /// The marked-content sequences ended where a page's content ended.
    pub sequences_ended: usize,
    /// How many pages had their content put in a `q` and a `Q`. Those `Q`s are
    /// not among [`CleanReport::restores_added`].
    pub wrapped: usize,
    /// The pages and the streams left as they were, because they would be more
    /// than 64 MiB longer, or changed in more places than are told apart
    /// ([`tinker_pdf_content::filter::MAX_PLACES`]), or come after as much was written as
    /// may be in all ([`crate::content_filter::MAX_DRAWN_BYTES`]).
    pub left: Vec<ObjRef>,
}

/// Cleans the content of every page, and of every stream the pages name: their
/// forms, their soft masks' groups, their tiling patterns' cells, the procedures
/// of their Type 3 fonts and their annotations' appearances, at any remove.
///
/// Each stream is written where it is and once, for every page that draws it.
pub fn apply(editor: &mut DocumentEditor, options: &CleanOptions) -> CleanReport {
    let _entry = editor.enter("clean::apply");
    run(Pass::new(editor), options)
}

/// [`apply`] by `pass`.
fn run(mut pass: Pass<'_>, options: &CleanOptions) -> CleanReport {
    let cleaning = options.cleaning();
    let mut cleaned = CleanReport::default();
    let applied = pass.filter_every_page(
        false,
        || Cleaner::new(cleaning),
        |page, cleaner, let_through| match let_through {
            Ok(()) => cleaned.count(cleaner),
            Err(_) => cleaned.left.push(page),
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
    let _entry = editor.enter("clean::page");
    let page = editor.page_ref(index)?;
    let cleaning = options.cleaning();
    let mut cleaned = CleanReport::default();
    let mut pass = Pass::new(editor);
    let mut cleaner = Cleaner::new(cleaning);
    let applied = pass.filter_page(index, false, &mut cleaner);
    cleaned.note(page, &cleaner, applied);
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
        let mut cleaner = Cleaner::nested(cleaning);
        let applied = pass.filter_stream(stream, false, &mut cleaner);
        cleaned.note(stream, &cleaner, applied);
    }
}

impl CleanOptions {
    fn cleaning(&self) -> Cleaning {
        Cleaning {
            normalise: self.normalise,
            balance: self.balance,
            colours: self.colours,
            isolate: self.isolate,
        }
    }
}

impl CleanReport {
    /// Notes what came of cleaning the content of `of`.
    fn note(&mut self, of: ObjRef, by: &Cleaner, applied: Result<Applied, FilterError>) {
        match applied {
            Ok(applied) => {
                self.written.extend(applied.written);
                self.count(by);
            }
            Err(FilterError::TooLarge { .. } | FilterError::TooMany) => self.left.push(of),
            // A stream that does not decode draws nothing.
            Err(_) => {}
        }
    }

    /// Counts what `by` did.
    fn count(&mut self, by: &Cleaner) {
        let cleaned = by.cleaned();
        self.restores_added += cleaned.restores_added;
        self.restores_dropped += cleaned.restores_dropped;
        self.colours_dropped += cleaned.colours_dropped;
        self.sequences_ended += cleaned.sequences_ended;
        self.wrapped += usize::from(cleaned.is_wrapped);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content_filter::tests_support::drawing;

    /// A page, or a stream, past what a run may write in all stays as it was and is named:
    /// one content comes out with as many restores as the page left saves before it.
    #[test]
    fn what_is_past_what_a_run_may_write_is_left() {
        let line = "0.0 0 m 1.0 1 l S ".repeat(50);
        let streams = ["q", "q q", "q q q", &line];
        let (mut editor, _) = drawing(&[&[0, 3], &[1, 3], &[2, 3]], &streams);
        let pages = editor.page_refs();
        let most = 2 * line.len();
        let left = |most: usize| {
            let (mut editor, _) = drawing(&[&[0, 3], &[1, 3], &[2, 3]], &streams);
            run(
                Pass::new(&mut editor).within(most),
                &CleanOptions::default(),
            )
            .left
        };
        assert_eq!(left(most), pages[2..]);
        assert_eq!(left(10 * most), []);
        assert_eq!(apply(&mut editor, &CleanOptions::default()).left, []);
    }
}
