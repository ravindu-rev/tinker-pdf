//! Redaction: what stands under a rectangle is taken out of the file.
//!
//! The whole point is that the content is **gone**, not covered. A black
//! rectangle drawn over text leaves the text in the content stream, where any
//! extractor finds it — that is how redaction failures reach the news.
//!
//! So this rewrites the content itself: every text-showing operator whose
//! glyphs stand inside a rectangle has those glyphs removed and is re-emitted
//! with a displacement in their place, so the surviving text on the line keeps
//! its position. It lives in the facade because deciding *which* glyphs a
//! rectangle covers needs both the content tokenizer and the font metrics, and
//! the leaf crates do not depend on each other (ruling 8).
//!
//! What holds it is two tests together: decompress every stream of the output
//! and assert that the words are in none, and render the page and assert that
//! no ink is inside the rectangle. A stream check alone would pass a build that
//! left the glyph drawn by something it did not look at, and an ink check alone
//! would pass the black rectangle.
//!
//! # What is cut
//!
//! Everything the page draws, wherever it says it ([`Walk`]): its own content;
//! every form a `Do` draws, at every place it is drawn at; the group of every
//! soft mask a `gs` sets (11.6.5.2), which is a form drawn where the state is
//! set; the cell of every tiling pattern it paints with (8.7.3.1), at every tile
//! of its lattice under a rectangle; and every appearance an annotation on the
//! page can show (12.5.5) — each of `/N`, `/R` and `/D`, every state of each,
//! those of a hidden annotation too, since a viewer switches states and a flag
//! with no edit to the file. An annotation loses what is under the rectangle and
//! stays, but for one that is all under it, and a link that is under any of it
//! ([`annotated`]).
//!
//! An image goes whole as soon as a rectangle touches it, at every place that
//! draws it ([`scrub_image`]), or a caller has it lose the samples that are under one, and
//! no more, or stay where what is under one is clipped away ([`ImageMode`], [`images`]).
//!
//! Text goes unless a caller has it stay, which is a page that is marked, or asks for that
//! alone which is drawn and not seen ([`TextMode`]).
//!
//! A path goes whole as well, one that the rectangles cover, or one that they touch, or
//! none: a caller says which ([`LineArtMode`]), and [`line_art`] where a path is.
//!
//! # The cut happens in the run's own frame
//!
//! A rectangle is given in page space and a glyph is placed in *text* space, by
//! the text matrix and the transformation matrix in force, which carry rotation
//! and skew as readily as a translation. Both are carried whole ([`Matrix`]), so:
//!
//! - **Coverage is exact.** A glyph's box is a parallelogram in page space, and
//!   whether it meets the rectangle is a separating-axis test
//!   ([`quad_meets_rect`]).
//! - **The displacement needs no frame of its own.** A `TJ` number displaces the
//!   pen along the *baseline* — 9.4.3 applies it before the text matrix — so the
//!   gap a removed glyph leaves turns with the run.
//! - **Nothing is re-anchored.** The surviving sub-runs keep the run's text
//!   matrix byte for byte ([`emit_array`] says why not a fresh `Tm` for each).
//!
//! Vertical writing (9.4.4) walks the pen along text-space y by `/W2`'s `w1`, and
//! stands the glyph's box on end about its position vector ([`Pen::glyph_box`]).
//! A Type 3 font measures its widths and draws its glyphs in a glyph space of its
//! own, which its `/FontMatrix` maps to text space ([`GlyphSpace`]).
//!
//! # One stream, several places
//!
//! A form is one stream however often it is drawn (8.10), and so is a mask's
//! group, a cell and an appearance two annotations share. [`Walk`] measures every
//! placement of one against the stream as it was, and [`Settling`] then gives each
//! distinct outcome a stream: a copy, cut in that placement's frame, which what
//! draws it there names by a name of its own ([`with_names`]), an annotation by an
//! `/AP` of its own ([`show_instead`]).
//!
//! **What another page draws is left to it.** A stream that something this page's
//! walk does not follow draws as well — a content stream another page names, a form,
//! a group or a cell another page, its annotations or a glyph procedure draw — keeps
//! what it says, and this page draws a copy ([`Shares`]). *Draws*, not *names*: one
//! `/Resources` that every page shares names every form of every page, and a form only
//! named would be left in the file with what the rectangle covered and nothing drawing
//! it. Redacting one page redacts no other; words two pages draw are gone from the file
//! once both are redacted.
//!
//! An image that is blanked in part is a stream here as well, which draws nothing.
//!
//! A form that draws itself, one drawn at more places than are measured
//! ([`MAX_PLACEMENTS`]) and one whose copies would take more memory than is given to
//! them ([`MAX_FORM_COPY_BYTES`]) are cut at all their places at once, with everything
//! they draw, and so is a cell, whose tiles all run the one stream. That is wider than
//! the rectangles ask for, and it is named ([`RedactionWarning::RepeatedForm`]).
//!
//! # The state a stream begins in
//!
//! A form is drawn in the graphics state at its `Do` (8.10.1), the group of a soft mask in
//! the one at its `gs`, and a glyph's procedure in the one that shows the glyph: the
//! spacings, the scale, the rise and the font set there are in force in the stream until it
//! sets its own, and its words stand where they put them. So each is measured in it
//! ([`Pen::within`]), and one that is drawn at the same place in two states, of which it
//! goes by what differs, is two placements ([`Parts`]).
//!
//! An operator is read as the renderer reads it, one it cannot read among them: a `cm` or a
//! `Td` short of a number does nothing, no more `q`s are open than it has open, and none
//! saves the text matrices ([`Cutter`]).
//!
//! # A Type 3 glyph's procedure
//!
//! 9.6.5: a Type 3 glyph is drawn by running its procedure, which can show text in
//! another font or draw an image anywhere, not only inside the box the glyph is
//! measured by. A use of a glyph whose procedure can draw either is measured through
//! it, and one whose procedure draws under a rectangle is **removed whole**. What the
//! procedure says is in the file yet, and every other use says it: there the words are the
//! outlines of their glyphs from then on, and where text shows the glyph no more it is
//! emptied, with everything it drew by that nothing else does ([`procedures`]). A glyph
//! whose words have no outlines loses them everywhere, and is named
//! ([`RedactionWarning::LostGlyph`]).
//!
//! # What says it elsewhere
//!
//! What was under a rectangle may be said beside the content that drew it, where nothing
//! has a place to compare with one: in the property lists of marked content ([`marked`]) and
//! the elements of the structure tree that have it (`DocumentEditor::leave_items`), and in what
//! other programs and earlier states of the file keep of the page ([`residue`]). It goes with
//! what it says, unless a caller has the place left as it is ([`Residue`]).
//!
//! An annotation says in its own dictionary what it shows ([`annotated`]), and anything else
//! may speak of what went: on another page, or on none. That is told by the words alone. Those
//! that went off a page ([`words`]), and that no page shows any more, go wherever the document
//! says them ([`elsewhere`]).
//!
//! # A page that is left as an image
//!
//! What a redaction leaves of a page says what it says in all the ways that a file can. Where
//! nothing is to be left but what can be seen, the page is made one image of that
//! ([`flatten_to_image`], [`flattened`]).
//!
//! # What cannot be measured is named
//!
//! A redaction that silently fails to redact is worse than one that refuses: the
//! caller believes the content is gone and distributes the file. A run in a font the
//! resources do not have has no metrics, and one whose position is no number is
//! nowhere: either is left whole and named rather than cut from positions that are
//! approximately right ([`RedactionWarning::UnknownFont`],
//! [`RedactionWarning::UnmeasurableFrame`]). So is a `Do` past what one stream's walk
//! follows ([`RedactionWarning::TooManyXObjects`]). A warning says that something was
//! not tested against the rectangles, and so there is none where there is no rectangle.
//!
//! # What this module does not remove
//!
//! The outline of a removed glyph, in the font program the document embeds, and the
//! procedure of a Type 3 glyph nothing shows any more, where that is a shape and says
//! nothing. [`crate::subset::apply`] cuts both out, and [`crate::write::save`] runs it unless
//! it is asked not to, so the ordinary way of writing a redacted document out does not carry
//! them ([`crate::SubsetOutcome::removed`] tells). Saving through
//! [`tinker_pdf_cos::DocumentEditor::save`] does not run it.
//!
//! # A name, taken out
//!
//! Wherever a search finds it, with a black bar where it stood:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Paid by Anna Mills");
//! #     page.text(b"F1", 12.0, 20.0, 150.0, "on 9 March 2026.");
//! # });
//! # let entry = tinker_pdf::OutlineEntry {
//! #     title: "Anna Mills".to_owned(),
//! #     target: Some(tinker_pdf::Target::Page { index: 0, view: tinker_pdf::DestKind::Fit }),
//! #     ..Default::default()
//! # };
//! # builder.set_outline(vec![entry]);
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::redact::{self, Redaction, RedactionReport};
//! use tinker_pdf::{
//!     Document, DocumentSearchOptions, HitPlace, Quad, SearchSources, WriteOptions,
//! };
//!
//! let corners = |q: &Quad| [q.ul.0, q.ul.1, q.ur.0, q.ur.1, q.ll.0, q.ll.1, q.lr.0, q.lr.1];
//! let options = DocumentSearchOptions { sources: SearchSources::PAGES, ..Default::default() };
//! let mut editor = document.editor();
//! for hit in document.search("Anna Mills", &options) {
//!     let HitPlace::Pages(pages) = hit.place else { continue };
//!     for one in pages {
//!         let quads: Vec<[f64; 8]> = one.quads.iter().map(corners).collect();
//!         let areas = Redaction::over(&quads, true);
//!         let done: RedactionReport =
//!             redact::apply(&mut editor, one.page, &areas).ok_or("a page")?;
//!         assert_eq!((done.glyphs, done.warnings.len()), (10, 0));
//!         // The outline named them as well, and does no more.
//!         assert_eq!(done.scrubbed.outline, 1);
//!     }
//! }
//! let document = Document::open(editor.save(&WriteOptions::default()))?;
//! let left = document.page(0).ok_or("a page")?.text().plain_text();
//! assert_eq!(left, "Paid by \non 9 March 2026.\n");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What a document says of what went, beside the page that it was on, may be
//! left where that is no secret:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Paid by Anna Mills");
//! #     page.text(b"F1", 12.0, 20.0, 150.0, "on 9 March 2026.");
//! # });
//! # let entry = tinker_pdf::OutlineEntry {
//! #     title: "Anna Mills".to_owned(),
//! #     target: Some(tinker_pdf::Target::Page { index: 0, view: tinker_pdf::DestKind::Fit }),
//! #     ..Default::default()
//! # };
//! # builder.set_outline(vec![entry]);
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::redact::{self, Redaction, RedactionOptions, Residue, Scrubbed};
//! use tinker_pdf::Rect;
//!
//! let area = Rect { x0: 60.0, y0: 165.0, x1: 200.0, y1: 185.0 };
//! let areas = [Redaction { area, mark: true }];
//! let scrubbed = |leave: Residue| -> Option<Scrubbed> {
//!     let options = RedactionOptions { leave, ..RedactionOptions::default() };
//!     Some(redact::apply_with(&mut document.editor(), 0, &areas, &options)?.scrubbed)
//! };
//! assert_eq!(scrubbed(Residue::NONE).map(|one| one.outline), Some(1));
//! assert_eq!(
//!     scrubbed(Residue { outline: true, ..Residue::NONE }).map(|one| one.outline),
//!     Some(0)
//! );
//! assert_eq!(scrubbed(Residue::ALL), Some(Scrubbed::default()));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What stands under a rectangle
//!
//! The text of a plan stays, and what is drawn there goes, all of it that a
//! rectangle touches:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Plan of the mains");
//! #     page.raw(b"0.5 g 40 40 60 60 re f 200 40 60 60 re f");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::redact::{self, ImageMode, LineArtMode, Redaction, RedactionOptions, TextMode};
//! use tinker_pdf::Rect;
//!
//! let area = Rect { x0: 0.0, y0: 0.0, x1: 60.0, y1: 200.0 };
//! let options = RedactionOptions {
//!     text: TextMode::Keep,
//!     images: ImageMode::Keep,
//!     line_art: LineArtMode::Touched,
//!     ..RedactionOptions::default()
//! };
//! let mut editor = document.editor();
//! let areas = [Redaction { area, mark: false }];
//! let done = redact::apply_with(&mut editor, 0, &areas, &options).ok_or("a page")?;
//! assert_eq!((done.glyphs, done.paths), (0, 1));
//! // And of a page that nobody is to see anything of, everything goes.
//! let done = redact::apply(&mut editor, 0, &[Redaction::everywhere()]).ok_or("a page")?;
//! assert_eq!((done.glyphs, done.paths), (17, 1));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What could not be done exactly
//!
//! A run in a font that the page does not have cannot be measured, so it stays
//! and is named, for whoever has to look at the page:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.raw(b"BT /F9 12 Tf 20 170 Td (Anna Mills) Tj ET");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::redact::{self, Redaction, RedactionWarning};
//! use tinker_pdf::Rect;
//!
//! let area = Rect { x0: 0.0, y0: 150.0, x1: 300.0, y1: 200.0 };
//! let areas = [Redaction { area, mark: true }];
//! let done = redact::apply(&mut document.editor(), 0, &areas).ok_or("a page")?;
//! let warning: &RedactionWarning = &done.warnings[0];
//! assert!(matches!(warning, RedactionWarning::UnknownFont { .. }));
//! assert_eq!((warning.font(), warning.bytes()), (&b"F9"[..], 10));
//! assert_eq!((warning.resource(), warning.placements()), (&b"F9"[..], 0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A form that is drawn in many places is cut for each of them by itself, as
//! far as this many. One that is drawn in more is cut in all of them at once,
//! and that is said:
//!
//! ```
//! # const PLACES: usize = tinker_pdf::redact::MAX_PLACEMENTS + 1;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # let form = tinker_pdf::FormXObject {
//! #     bbox: [0.0, 0.0, 20.0, 10.0],
//! #     matrix: None,
//! #     group: None,
//! #     content: b"0 0 20 10 re f 5 2 4 4 re f",
//! # };
//! # builder.add_form(b"Fm", &form);
//! # builder.add_page(300.0, 200.0, |page| {
//! #     for n in 0..PLACES {
//! #         page.raw(format!("q 1 0 0 1 {} {} cm ", n % 12 * 25, n / 12 * 15).as_bytes());
//! #         page.form(b"Fm");
//! #         page.raw(b" Q ");
//! #     }
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::redact::{self, LineArtMode, Redaction, RedactionOptions, RedactionWarning};
//! use tinker_pdf::redact::{MAX_FORM_COPY_BYTES, MAX_PLACEMENTS};
//! use tinker_pdf::Rect;
//!
//! // A page with one form a time more than that, and a rectangle over the first of them.
//! let area = Rect { x0: 0.0, y0: 0.0, x1: 22.0, y1: 12.0 };
//! let options = RedactionOptions { line_art: LineArtMode::Touched, ..Default::default() };
//! let areas = [Redaction { area, mark: false }];
//! let done = redact::apply_with(&mut document.editor(), 0, &areas, &options).ok_or("a page")?;
//! let warning = done.warnings.first().ok_or("more went than was asked for")?;
//! assert!(matches!(warning, RedactionWarning::RepeatedForm { .. }));
//! assert_eq!(warning.placements(), MAX_PLACEMENTS);
//! // It was not for want of room: its content is of 27 bytes, and a copy for each of the places
//! // would have been far from this.
//! assert!(27 * MAX_PLACEMENTS < MAX_FORM_COPY_BYTES);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Marks that say why
//!
//! Somebody marks what is to go and says by which rule, and somebody else
//! decides:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Paid by Anna Mills");
//! #     page.text(b"F1", 12.0, 20.0, 150.0, "on 9 March 2026.");
//! # });
//! # let entry = tinker_pdf::OutlineEntry {
//! #     title: "Anna Mills".to_owned(),
//! #     target: Some(tinker_pdf::Target::Page { index: 0, view: tinker_pdf::DestKind::Fit }),
//! #     ..Default::default()
//! # };
//! # builder.set_outline(vec![entry]);
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::redact::{self, RedactionOptions, FOIA_CODES, PRIVACY_ACT_CODES};
//! use tinker_pdf::{annotate, Annotation};
//!
//! let mut mark = Annotation::redact(&[[68.0, 182.0, 126.0, 182.0, 68.0, 166.0, 126.0, 166.0]]);
//! mark.set_redaction_codes(&[FOIA_CODES[7], PRIVACY_ACT_CODES[4]]);
//! let mut editor = document.editor();
//! annotate::add(&mut editor, 0, &mark)?;
//!
//! let marks = redact::marks(&editor, 0).ok_or("a page")?;
//! assert_eq!(marks[0].redaction_codes(), ["(b)(6)", "(k)(2)"]);
//! let done = redact::apply_marks(&mut editor, 0, &RedactionOptions::default()).ok_or("a page")?;
//! assert_eq!(done.applied, 1);
//! assert!(redact::marks(&editor, 0).ok_or("a page")?.is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # A page, made a picture
//!
//! Nothing is left of what it was made of, for a page that nobody can answer
//! for otherwise:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Paid by Anna Mills");
//! #     page.text(b"F1", 12.0, 20.0, 150.0, "on 9 March 2026.");
//! # });
//! # let entry = tinker_pdf::OutlineEntry {
//! #     title: "Anna Mills".to_owned(),
//! #     target: Some(tinker_pdf::Target::Page { index: 0, view: tinker_pdf::DestKind::Fit }),
//! #     ..Default::default()
//! # };
//! # builder.set_outline(vec![entry]);
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::redact::{flatten_to_image, FlattenError, FlattenedPage};
//! use tinker_pdf::{Document, WriteOptions};
//!
//! let mut editor = document.editor();
//! let made: Vec<FlattenedPage> = flatten_to_image(&document, &mut editor, &[0], 72.0)?;
//! assert_eq!((made[0].page, made[0].width, made[0].height), (0, 300, 200));
//! let flat = Document::open(editor.save(&WriteOptions::default()))?;
//! assert!(flat.page(0).ok_or("a page")?.text().plain_text().is_empty());
//!
//! let refused = flatten_to_image(&document, &mut document.editor(), &[3], 72.0).err();
//! assert_eq!(refused, Some(FlattenError::NoSuchPage { page: 3, pages: 1 }));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod annotated;
mod cells;
mod elsewhere;
mod files;
mod flattened;
mod images;
mod line_art;
mod marked;
mod marks;
mod markup;
mod overlay;
mod places;
mod procedures;
mod regions;
mod residue;
mod settle;
mod shares;
mod showings;
mod state;
mod walk;
mod words;

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use tinker_pdf_content::filter::{self, Edits, Filter, Operations};
use tinker_pdf_content::interpret::skip_inline_image;
use tinker_pdf_content::{
    write_number, write_operation, write_token, GraphicsState, LineCap, LineJoin, Operation,
    TextObjects, TextRenderMode, Token, Tokenizer, MAX_SAVED_STATES,
};
use tinker_pdf_cos::appearance::{form_space, streams_of};
use tinker_pdf_cos::edit::drawn_over;
use tinker_pdf_cos::{
    first_numbers_at, font as cos_font, Dict, DocumentEditor, Font, Name, ObjRef, Object, Rect,
    Resolve, StreamData,
};

use crate::annotations::AnnotationFlags;
use crate::annots::{flags_of, Placement};
use crate::content_filter::{bounds_of, corners, meet, Bounds, EVERYWHERE};
use crate::drawers::{Drawers, Way};
use annotated::{listed, silence, under, Under};
use cells::resolve_tiling_cell;
use elsewhere::Elsewhere;
pub use flattened::{flatten_to_image, FlattenError, FlattenedPage};
use images::{inline_blanked, Covered};
use line_art::{nib_of_state, shading_box, Drawing, Nib, Paths};
use marked::{opening, quieted, telling, Fate, Part, Sequences};
pub use marks::{apply_marks, marks, FOIA_CODES, PRIVACY_ACT_CODES};
use overlay::{blacked, drawn_by_name};
use procedures::{cell_says, DrawnBy, GoneGlyphs};
use residue::{shed_document, shed_page};
pub use residue::{Residue, Scrubbed};
use settle::{renames_of, with_names, Settling, Target};
use shares::Shares;
use state::{state_key, GoneBy, Parts, StateKey};
#[cfg(test)]
use tinker_pdf_cos::CosDocument;
use walk::{Depth, Frame, Walk, Within, OF_THE_PAGE, PAGE};
use words::{Reading, Words};

/// What a redaction covers and how it is marked.
#[derive(Clone, Copy, Debug)]
pub struct Redaction {
    /// The area to clear, in unrotated page space, by any two of its opposite corners.
    /// A side that is not finite, or no number at all, has no end.
    pub area: Rect,
    /// Whether to paint the area black after clearing it.
    ///
    /// Cosmetic: the content is already gone by the time this draws. Its value
    /// is telling a reader that something was removed, rather than leaving a
    /// gap that reads as though nothing was ever there.
    pub mark: bool,
}

impl Redaction {
    /// All there is, on the page and beside it: what is removed goes wherever it stands, and
    /// nothing has to be measured to tell. It has no mark.
    #[must_use]
    pub fn everywhere() -> Redaction {
        Redaction {
            area: Rect {
                x0: f64::MIN,
                y0: f64::MIN,
                x1: f64::MAX,
                y1: f64::MAX,
            },
            mark: false,
        }
    }

    /// The area by its lower left corner and its upper right one, all numbers there is
    /// arithmetic on: infinity times nothing is none.
    fn rect(&self) -> Rect {
        let Rect { x0, y0, x1, y1 } = self.area;
        let span = |a: f64, b: f64| {
            if a.is_nan() || b.is_nan() {
                return (f64::MIN, f64::MAX);
            }
            let finite = |at: f64| at.clamp(f64::MIN, f64::MAX);
            (finite(a.min(b)), finite(a.max(b)))
        };
        let ((x0, x1), (y0, y1)) = (span(x0, x1), span(y0, y1));
        Rect { x0, y0, x1, y1 }
    }
}

/// What becomes of the paths under the rectangles of a redaction (8.5), and of the
/// shadings that are painted as they are (8.7.4.2).
///
/// A path is one operation however many lines it is made of, and goes whole or stays. It is
/// where it is painted: a fill as far as its rule has it, a stroke with its width, its
/// joins and its caps. One that is neither painted nor a clip is seen nowhere, and goes
/// where a rectangle touches it, in both of the modes that remove any.
///
/// What is painted *with* is judged by what is painted: the cell of a tiling pattern keeps
/// its paths, and so does the procedure of a Type 3 glyph, which goes with the glyph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineArtMode {
    /// Every path stays where it is. A word that is drawn as the outlines of its letters
    /// can still be read there, and out of the file where a mark is over it.
    Keep,
    /// A path goes where the rectangles cover all of it, or all that its clip lets be seen
    /// of it, and reach that. One that is seen beside them stays whole, what is under them
    /// included — a frame around a word, a rule through it, the ground of the page — and is
    /// counted ([`RedactionReport::paths_left`]).
    #[default]
    Covered,
    /// A path goes, all of it, where a rectangle touches any of it, whether its clip lets
    /// that be seen or not. In the group of a soft mask, through which what stands beside
    /// the rectangles is painted as well, one goes where they cover it.
    Touched,
}

/// What becomes of the text under the rectangles of a redaction (9.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextMode {
    /// All of it stays, and nothing is said of it. The words under a rectangle can still be
    /// searched for, copied and read out of the file, where a mark is over them as well: a
    /// page whose text is kept is marked and not redacted. So nothing that says the words
    /// elsewhere goes either, nor does an annotation.
    Keep,
    /// Every glyph goes that any of a rectangle covers and that is drawn invisibly, in text
    /// rendering mode 3 (9.3.6): the words that lie behind the picture of a scanned page. The
    /// page looks as it did, and with [`Redaction::everywhere`] it has no such word left.
    ///
    /// The words that can be seen stay in the file under the rectangles, and so do those
    /// that are hidden by anything else: by what is painted over them, by a clip, a layer that
    /// is off or a colour. A glyph of a Type 3 font is painted in every mode, and stays with
    /// all that its procedure draws. The annotations stay, and what the document says of the
    /// words anywhere else.
    Invisible,
    /// Every glyph goes that any of a rectangle covers.
    #[default]
    Remove,
}

/// What becomes of an image under the rectangles of a redaction (8.9), one that is an
/// object as much as one that is written in the content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageMode {
    /// Every image stays, and none is looked at: a picture of words under a rectangle can be
    /// taken out of the file as it was, where a mark is over it as well.
    Keep,
    /// What is under the rectangles is blanked, to the sample: every sample that any of a
    /// rectangle covers is white, or of no ink, and lets nothing be seen in the masks of the
    /// image, and every other is as it was. It is written without loss, whatever it was
    /// coded in before, so it can take more room.
    ///
    /// Each place that draws it differently covered draws an image of its own, and what
    /// another page draws stays as it was there. One that cannot be read goes whole, and is
    /// named ([`RedactionWarning::WholeImage`]).
    Blank,
    /// An image goes whole where a rectangle touches it, wherever else it is drawn, on
    /// another page as well. One that is turned or skewed goes where it is on the page that
    /// is redacted, however far from every rectangle.
    #[default]
    Remove,
    /// An image goes whole, as with [`ImageMode::Remove`], where a rectangle covers any of it
    /// that can be seen, and stays where all that is covered is clipped away.
    ///
    /// So what a clip hides under a rectangle stays in the file, for whoever takes the image
    /// out of it. What can be seen is told by the box around each clip: one that lets less be
    /// seen than its box, an image behind another thing and one that is painted without
    /// opacity are taken to be seen.
    RemoveUnlessInvisible,
}

/// What a redaction does with what stands under its rectangles, for [`apply_with`].
///
/// By default it removes: a mode that leaves something there is asked for by its name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RedactionOptions {
    /// What becomes of the text.
    pub text: TextMode,
    /// What becomes of the images.
    pub images: ImageMode,
    /// What becomes of the paths.
    pub line_art: LineArtMode,
    /// What is left of what the document says elsewhere of what went.
    pub leave: Residue,
}

/// Something a redaction could not do exactly, named rather than left silent
/// (ruling 10).
///
/// Four are of something **left**, because it could not be measured: a run in a font
/// nothing is known of ([`RedactionWarning::UnknownFont`]), one at a position that is no
/// number ([`RedactionWarning::UnmeasurableFrame`]), the `Do`s past what one stream's
/// walk follows ([`RedactionWarning::TooManyXObjects`]), and a mark that is at no place
/// ([`RedactionWarning::UnplacedMark`]). What a run costs is said in
/// `bytes` rather than glyphs: a run whose font is unknown cannot be decoded into glyphs
/// at all.
///
/// Five are of more **removed** than the rectangles cover:
/// [`RedactionWarning::RepeatedForm`], a stream cut at several places at once,
/// [`RedactionWarning::UnboundedProcedure`], a glyph whose procedure took too much
/// measuring, [`RedactionWarning::UnmeasuredPaths`], paths that are nowhere,
/// [`RedactionWarning::WholeImage`], an image that could not be blanked in part, and
/// [`RedactionWarning::JoinedRegions`], marks that cover too many places to tell apart.
/// [`RedactionWarning::PatternOrMask`] is of a cell that was cut without its
/// tiles being told, and of a mask of a glyph's procedure that was not measured whole.
/// [`RedactionWarning::LostGlyph`] is of glyphs that lost what they say beside the
/// rectangles too. And [`RedactionWarning::UndrawnOverlay`] is of what stands there now.
///
/// Warnings with the same cause and the same resource are merged, so a page of text in a
/// font that is not in scope yields one entry per font rather than one per operator.
///
/// Closed rather than `#[non_exhaustive]`, for `WarningKind`'s reason: a new
/// class this module will not do exactly is a deliberate change to documented
/// behaviour, and a caller matching exhaustively should be made to notice it
/// rather than fall through an arm that says "some other reason".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RedactionWarning {
    /// The `Tf` in force named a font that the resource dictionary in scope
    /// does not contain, so the run has no metrics and no glyph can be
    /// placed. `font` is empty when no `Tf` preceded the showing operator.
    ///
    /// Remedy: look at the page: text in that font could not be placed, and may
    /// still be there. Redact the whole of what it is in.
    UnknownFont {
        /// The resource name the `Tf` named.
        font: Vec<u8>,
        /// How many bytes of showing operand were left in place.
        bytes: usize,
    },
    /// The text rendering matrix carries a non-finite entry, or the pen has
    /// run away to a position that is no longer a number. Nothing can be
    /// measured against a rectangle from there.
    ///
    /// The whole showing operand is left, never half of it: a run this module
    /// abandons part-way through would be a run cut from positions it had
    /// already decided it could not trust.
    ///
    /// Remedy: look at the page: what is drawn from there on could not be
    /// placed, and may still be there.
    UnmeasurableFrame {
        /// The resource name of the font.
        font: Vec<u8>,
        /// How many bytes of showing operand were left in place.
        bytes: usize,
    },
    /// One stream was cut for several of the places that draw it at once, so the cut is
    /// **wider** than the rectangles ask for: what one covers at one place is gone at the
    /// others too.
    ///
    /// A form is ordinarily cut exactly, each placement that cuts differently drawing a
    /// copy of it. Three kinds are cut in one stream, with everything they draw: a form
    /// that draws itself, directly or through another; one drawn at more than
    /// [`MAX_PLACEMENTS`] places; and one whose copies would take more than
    /// [`MAX_FORM_COPY_BYTES`]. `placements` counts the redacted page's, and is at most
    /// [`MAX_PLACEMENTS`]: a form drawn at more places than that is measured at none of
    /// the ones past them, which is the one case where this warning means that text may
    /// have **survived** under a rectangle, and a count at that bound is how to tell (a
    /// form measured whole at exactly that many places reads the same, the safe way to be
    /// wrong).
    ///
    /// A **tiling pattern's cell** (8.7.3.1) that was cut is named too, under the
    /// pattern's resource name with the tiles measured as `placements`: every tile,
    /// wherever the pattern paints, runs the cell's one stream, and so is what it draws. A
    /// cell measured at no more than some of its tiles is named
    /// [`RedactionWarning::PatternOrMask`] as well.
    ///
    /// An **image** is named where it was blanked at several places at once
    /// ([`ImageMode::Blank`]), as a form that takes too much is.
    ///
    /// And a stream cut for the one place that draws it on the redacted page is named
    /// where whether another page draws it could not be told, a document asking for more
    /// reading than is done to know: a form, and as `Contents` a page's own content that
    /// says it is one.
    ///
    /// Remedy: look at the other places that the form stands at: they lost what
    /// this one did.
    RepeatedForm {
        /// The resource name the `Do` gave the form or the image, or the pattern's.
        form: Vec<u8>,
        /// How many distinct placements of it were measured: for a form,
        /// saturating at [`MAX_PLACEMENTS`]; for a cell and what is in it, the tiles cut;
        /// for an image, those at which something else goes of it.
        placements: usize,
    },
    /// One content stream invoked more XObjects than this module follows in
    /// one stream (4 096, a private bound), and the `Do`s past it were **not
    /// followed**: an image they draw was tested against no rectangle, and a
    /// form was not entered. A `gs` whose graphics state sets a soft mask
    /// counts toward the bound as a `Do` does — once per name and transform
    /// — and one past it is counted here, its group not measured; one whose
    /// state sets no mask draws nothing and counts for nothing.
    ///
    /// The bound is on what one stream's walk holds (ruling 1).
    /// Raised only when there is a rectangle, as every warning here is.
    ///
    /// Remedy: redact the page as a picture (`redact::flatten_to_image`): some
    /// of what it draws was not looked at.
    TooManyXObjects {
        /// How many `Do`s went unfollowed, summed over every pass that
        /// reached the cap — a form's stream counted once at each of its
        /// placements, since each is a pass over it.
        skipped: usize,
    },
    /// A stream painted with a **tiling pattern** (8.7.3.1) whose cell shows text or
    /// draws an image, and whose tiles under the rectangles could not be told: there are
    /// more than [`MAX_PLACEMENTS`] of them over every space its lattice is anchored to,
    /// or its `/Matrix`, `/BBox` or steps place no lattice. The cell is cut as if a
    /// rectangle covered it whole, so nothing it shows is left.
    ///
    /// And a **Type 3 glyph's procedure** set the group of a soft mask, under the
    /// `/ExtGState` name that set it, whose measurement ran past what one use of a glyph may
    /// run ([`RedactionWarning::UnboundedProcedure`]): what it draws past there was not met,
    /// and stays in the file.
    ///
    /// Remedy: look at the page: the pattern may have lost more than was asked
    /// for.
    PatternOrMask {
        /// The `/Pattern` or `/ExtGState` resource name.
        resource: Vec<u8>,
    },
    /// Measuring a Type 3 glyph's procedure ran past the [`MAX_PLACEMENTS`]
    /// streams one use of a glyph may run — a procedure that shows glyphs
    /// whose procedures show glyphs, or one that shows its own — and either
    /// the use was **removed as though covered**, whatever its procedure
    /// draws, or what the procedure draws past where the budget stopped was
    /// **measured against nothing** and is in no soft mask's group named
    /// for it ([`RedactionWarning::PatternOrMask`]), whatever removed the use.
    ///
    /// Remedy: look at the page: glyphs may have gone that no rectangle covers.
    UnboundedProcedure {
        /// The resource name of the Type 3 font the use was shown in.
        font: Vec<u8>,
        /// How many uses were removed this way, summed over every pass.
        uses: usize,
    },
    /// Paths that begin at no point, with a line and not with an `m` or an `re` (8.5.2.1),
    /// or that go to a place too far off to be told from another, were **removed**
    /// wherever they are: nothing says whether a rectangle covers them. Not in the mode that
    /// keeps every path ([`LineArtMode::Keep`]).
    ///
    /// Remedy: look at the page: lines may have gone that no rectangle covers.
    /// `redact::LineArtMode::Keep` leaves every path.
    UnmeasuredPaths {
        /// How many, summed over every pass.
        paths: usize,
    },
    /// What glyphs of a Type 3 font say went with some that a rectangle covers, or may have,
    /// and is gone **wherever they are shown**. Its words become the outlines of their glyphs
    /// in a procedure that text goes on showing (9.6.5), and these have none: their font is
    /// not embedded and no face of this build stands for it, they are shown in a way that no
    /// path repeats, or in more ways than are told apart. Or something of the document could
    /// not be read, and whether that shows the glyphs is not known.
    ///
    /// Remedy: look at the other places that the font is used at: the same
    /// glyph is gone there.
    LostGlyph {
        /// The resource name of the font.
        font: Vec<u8>,
    },
    /// An image that was to lose what is under the rectangles and no more
    /// ([`ImageMode::Blank`]) went **whole**: its samples or those of a mask of it could not
    /// be read, or are in a coding that says more than a stream of samples can.
    ///
    /// Remedy: none is needed for what is to go: it is gone, with the rest of
    /// the picture.
    WholeImage {
        /// The resource name that draws it, and none for one that is written in the
        /// content.
        image: Vec<u8>,
        /// How many.
        images: usize,
    },
    /// A file that the document has in it (7.11.4) could not be read whole, so that whether
    /// it says what went is not known, and **went** ([`Residue::attachments`]): it is
    /// encrypted or damaged, is packed in a way that this engine does not undo, or has too
    /// much in it.
    ///
    /// Remedy: attach the file again, once somebody has looked at what it says.
    UnreadFile {
        /// What it is called.
        name: String,
    },
    /// Marks of a redaction that are nowhere ([`apply_marks`]): they state neither a
    /// rectangle nor quadrilaterals, or no numbers for one. What they were to cover is not
    /// known, and they are **left** on the page.
    ///
    /// Remedy: draw the mark again with a rectangle, and apply it.
    UnplacedMark {
        /// How many.
        marks: usize,
    },
    /// Marks that say what is to stand where they were, for which that could not be drawn
    /// ([`apply_marks`]): an entry of theirs cannot be read, no face there is has the letters
    /// of their words, or a page is asked for more than is drawn for one. What they covered
    /// is **black**.
    ///
    /// Remedy: none is needed for what is to go: it is gone. Write the words
    /// over the black by hand.
    UndrawnOverlay {
        /// How many.
        marks: usize,
    },
    /// The marks of a page cover more regions than are gone through for each thing that is
    /// drawn there (4 096, a private bound; [`apply_marks`]). Those that follow one another
    /// were taken together, and what stands between them **went** with what they cover.
    ///
    /// Remedy: redact the page in two passes, each with a half of the marks.
    JoinedRegions {
        /// How many there are.
        regions: usize,
    },
}

impl RedactionWarning {
    /// The resource name of the font the run was showing in.
    ///
    /// Empty for [`RedactionWarning::RepeatedForm`], which is about a form
    /// XObject and not about a font, and for
    /// [`RedactionWarning::TooManyXObjects`], which is about a stream.
    /// [`RedactionWarning::resource`] is the accessor that answers for every
    /// variant.
    #[must_use]
    pub fn font(&self) -> &[u8] {
        match self {
            RedactionWarning::UnknownFont { font, .. }
            | RedactionWarning::UnmeasurableFrame { font, .. }
            | RedactionWarning::UnboundedProcedure { font, .. }
            | RedactionWarning::LostGlyph { font } => font,
            RedactionWarning::RepeatedForm { .. }
            | RedactionWarning::TooManyXObjects { .. }
            | RedactionWarning::PatternOrMask { .. }
            | RedactionWarning::UnmeasuredPaths { .. }
            | RedactionWarning::WholeImage { .. }
            | RedactionWarning::UnreadFile { .. }
            | RedactionWarning::UnplacedMark { .. }
            | RedactionWarning::UndrawnOverlay { .. }
            | RedactionWarning::JoinedRegions { .. } => &[],
        }
    }

    /// The resource name this warning is about — a font for the two run
    /// variants, a form XObject for [`RedactionWarning::RepeatedForm`], a
    /// pattern or a graphics state for [`RedactionWarning::PatternOrMask`],
    /// an image for [`RedactionWarning::WholeImage`], where it has one,
    /// the name of a file for [`RedactionWarning::UnreadFile`],
    /// and nothing for [`RedactionWarning::TooManyXObjects`], whose `Do`s past
    /// the cap were never resolved to a resource at all, and for
    /// [`RedactionWarning::UnmeasuredPaths`] and those that are about the marks of a page,
    /// which have no name.
    ///
    /// This is what distinguishes two warnings of the same kind, so it is
    /// never empty except where there is no name to quote.
    #[must_use]
    pub fn resource(&self) -> &[u8] {
        match self {
            RedactionWarning::RepeatedForm { form, .. } => form,
            RedactionWarning::PatternOrMask { resource } => resource,
            RedactionWarning::WholeImage { image, .. } => image,
            RedactionWarning::UnreadFile { name } => name.as_bytes(),
            other => other.font(),
        }
    }

    /// How many bytes of showing operand this warning accounts for.
    ///
    /// Zero for [`RedactionWarning::RepeatedForm`], which leaves no operand
    /// in place — it counts placements instead
    /// ([`RedactionWarning::placements`]) — and for
    /// [`RedactionWarning::TooManyXObjects`], which counts `Do`s.
    #[must_use]
    pub fn bytes(&self) -> usize {
        match self {
            RedactionWarning::UnknownFont { bytes, .. }
            | RedactionWarning::UnmeasurableFrame { bytes, .. } => *bytes,
            RedactionWarning::RepeatedForm { .. }
            | RedactionWarning::TooManyXObjects { .. }
            | RedactionWarning::PatternOrMask { .. }
            | RedactionWarning::UnboundedProcedure { .. }
            | RedactionWarning::LostGlyph { .. }
            | RedactionWarning::UnmeasuredPaths { .. }
            | RedactionWarning::WholeImage { .. }
            | RedactionWarning::UnreadFile { .. }
            | RedactionWarning::UnplacedMark { .. }
            | RedactionWarning::UndrawnOverlay { .. }
            | RedactionWarning::JoinedRegions { .. } => 0,
        }
    }

    /// How many distinct placements this warning accounts for, and zero for
    /// every variant that is about a run rather than about a form.
    #[must_use]
    pub fn placements(&self) -> usize {
        match self {
            RedactionWarning::RepeatedForm { placements, .. } => *placements,
            _ => 0,
        }
    }

    /// Whether two warnings are the same cause over the same resource.
    fn same_cause(&self, other: &RedactionWarning) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
            && self.resource() == other.resource()
    }

    /// Folds another warning of the same cause into this one.
    ///
    /// Each variant absorbs its own count — operand bytes for the two run
    /// classes, placements for a form, `Do`s for a stream past the cap —
    /// because a single `usize` that means bytes in one arm and placements in
    /// another is a number nobody can read.
    fn absorb(&mut self, other: &RedactionWarning) {
        match self {
            RedactionWarning::UnknownFont { bytes, .. }
            | RedactionWarning::UnmeasurableFrame { bytes, .. } => {
                *bytes = bytes.saturating_add(other.bytes());
            }
            RedactionWarning::RepeatedForm { placements, .. } => {
                *placements = placements
                    .saturating_add(other.placements())
                    .min(MAX_PLACEMENTS);
            }
            RedactionWarning::TooManyXObjects { skipped } => {
                if let RedactionWarning::TooManyXObjects { skipped: more } = other {
                    *skipped = skipped.saturating_add(*more);
                }
            }
            RedactionWarning::UnboundedProcedure { uses, .. } => {
                if let RedactionWarning::UnboundedProcedure { uses: more, .. } = other {
                    *uses = uses.saturating_add(*more);
                }
            }
            RedactionWarning::UnmeasuredPaths { paths } => {
                if let RedactionWarning::UnmeasuredPaths { paths: more } = other {
                    *paths = paths.saturating_add(*more);
                }
            }
            RedactionWarning::WholeImage { images, .. } => {
                if let RedactionWarning::WholeImage { images: more, .. } = other {
                    *images = images.saturating_add(*more);
                }
            }
            RedactionWarning::UnplacedMark { marks } => {
                if let RedactionWarning::UnplacedMark { marks: more } = other {
                    *marks = marks.saturating_add(*more);
                }
            }
            RedactionWarning::UndrawnOverlay { marks } => {
                if let RedactionWarning::UndrawnOverlay { marks: more } = other {
                    *marks = marks.saturating_add(*more);
                }
            }
            RedactionWarning::JoinedRegions { regions } => {
                if let RedactionWarning::JoinedRegions { regions: more } = other {
                    *regions = regions.saturating_add(*more);
                }
            }
            // A name, and nothing to count: one entry says it of the resource, however
            // often that is drawn.
            RedactionWarning::PatternOrMask { .. }
            | RedactionWarning::LostGlyph { .. }
            | RedactionWarning::UnreadFile { .. } => {}
        }
    }
}

impl fmt::Display for RedactionWarning {
    /// What was left, or taken out beside what the rectangles cover, and why.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let one = |count: usize, one: &'static str, many: &'static str| match count {
            1 => one,
            _ => many,
        };
        let name = self.resource().escape_ascii();
        match self {
            RedactionWarning::UnknownFont { font, bytes } => {
                match font.is_empty() {
                    true => f.write_str("text in no font")?,
                    false => write!(f, "text in the font /{name}")?,
                }
                let unit = one(*bytes, "byte", "bytes");
                write!(
                    f,
                    " was left whole, {bytes} {unit} of it: nothing is known of the font, so no \
                     glyph of it can be placed"
                )
            }
            RedactionWarning::UnmeasurableFrame { bytes, .. } => {
                let unit = one(*bytes, "byte", "bytes");
                write!(
                    f,
                    "text in the font /{name} was left whole, {bytes} {unit} of it: it stands \
                     at no place that can be measured"
                )
            }
            RedactionWarning::RepeatedForm { placements, .. } => match *placements {
                MAX_PLACEMENTS => write!(
                    f,
                    "/{name} was cut for {MAX_PLACEMENTS} of its places at once: where it is \
                     drawn at more, what it shows there was not measured"
                ),
                0 | 1 => write!(
                    f,
                    "/{name} was cut wherever it is drawn: what is under a rectangle at one \
                     place is gone at any other"
                ),
                placements => write!(
                    f,
                    "/{name} was cut for its {placements} places at once: what is under a \
                     rectangle at one is gone at each"
                ),
            },
            RedactionWarning::TooManyXObjects { skipped } => {
                let uses = one(*skipped, "form or image", "forms and images");
                write!(
                    f,
                    "{skipped} {uses} drawn after the first {MAX_XOBJECT_USES} of a stream \
                     were left whole"
                )
            }
            RedactionWarning::PatternOrMask { .. } => write!(
                f,
                "/{name} is painted with at places that could not be told: a pattern's cell was \
                 cut whole, and what a glyph is painted through was left"
            ),
            RedactionWarning::LostGlyph { .. } => write!(
                f,
                "words that glyphs of the font /{name} say went wherever those are shown, or \
                 may have: they could not be drawn as outlines there"
            ),
            RedactionWarning::UnboundedProcedure { uses, .. } => {
                let glyphs = one(*uses, "glyph", "glyphs");
                write!(
                    f,
                    "{uses} {glyphs} of the font /{name} went without being measured: what each \
                     draws takes too long to follow"
                )
            }
            RedactionWarning::UnmeasuredPaths { paths } => {
                let them = one(*paths, "path", "paths");
                write!(
                    f,
                    "{paths} {them} went without being measured: nothing says where they are"
                )
            }
            RedactionWarning::WholeImage { image, images } => {
                match image.is_empty() {
                    true => {
                        let them = one(*images, "image", "images");
                        write!(f, "{images} {them} written in the content")?;
                    }
                    false => write!(f, "the image /{name}")?,
                }
                f.write_str(
                    " went whole: the samples cannot be read, or not written as they are coded",
                )
            }
            RedactionWarning::UnreadFile { name } => write!(
                f,
                "the attached file {name:?} went: it could not be read, so whether it says \
                 what was redacted is not known"
            ),
            RedactionWarning::UnplacedMark { marks } => {
                let them = one(*marks, "mark is", "marks are");
                write!(
                    f,
                    "{marks} {them} left: no place is stated that could be redacted for it"
                )
            }
            RedactionWarning::UndrawnOverlay { marks } => {
                let them = one(*marks, "mark asks", "marks ask");
                write!(
                    f,
                    "what {marks} {them} to stand on the page could not be drawn, and it is \
                     black there"
                )
            }
            RedactionWarning::JoinedRegions { regions } => write!(
                f,
                "{regions} regions of the marks were taken for fewer, so what stands between \
                 some of them went as well"
            ),
        }
    }
}

/// How many `Do`s of one content stream a redaction follows.
///
/// What the walk holds per stream is a use per `Do` — a name, a transform and
/// where it was written — and a content stream may be as large as
/// `MAX_DECODED_STREAM`, so without a bound six bytes of `/a Do` a use would
/// buy a hundred (ruling 1). The `Do`s past it are written back as they were
/// and not followed, and [`RedactionWarning::TooManyXObjects`] says how many.
/// A page of more than four thousand XObject placements is a map or a tiled
/// scan, and one that wants them all measured has to be told it did not get
/// that, rather than left to believe it did.
const MAX_XOBJECT_USES: usize = 4096;

/// How many distinct warnings one redaction keeps.
///
/// A few causes times the resources of a page: a document that reaches this bound
/// has a resource dictionary a caller is not going to read through anyway, and
/// the counts of the ones past it are lost rather than the list growing with
/// the file (ruling 1).
const MAX_WARNINGS: usize = 64;

/// How many distinct placements of one XObject a redaction measures.
///
/// A form drawn at more than this many *different* transforms has the
/// placements past the cap measured against nothing, and
/// [`RedactionWarning::RepeatedForm`] then reports a count saturated at this
/// value, which is what tells a caller the difference.
///
/// The cap is what bounds the work, and it has to be a cap rather than a
/// float comparison. Two transforms that differ in the last ulp are not the
/// same placement and are not treated as one ([`placement_key`]), so a form
/// that invokes itself under a matrix that changes by a hair each time
/// generates a fresh placement every round; [`MAX_FORM_DEPTH`] bounds one
/// such chain and this bounds the rest (ruling 1).
///
/// It is also how many streams one use of a Type 3 glyph may run while its
/// procedure is measured — the procedure, and every form, soft mask's group
/// and glyph procedure below it, each a placement of a stream under a
/// transform — past which the use is removed as covered ([`draws_under`])
/// and what went unmeasured is named: a group as
/// [`RedactionWarning::PatternOrMask`], anything else as
/// [`RedactionWarning::UnboundedProcedure`].
pub const MAX_PLACEMENTS: usize = 64;

/// How many bytes of cut form content one redaction holds before it writes
/// any.
///
/// [`Walk`] measures every placement of a form against the form as it was,
/// and keeps each distinct outcome until [`Settling::settle`] has decided which
/// placements share a stream. That is up to [`MAX_PLACEMENTS`] copies of a stream that
/// may be `MAX_DECODED_STREAM` long, held in the walk and again in the
/// editor, for every form on the page, asked for by a file of a few hundred kilobytes
/// (ruling 1). So the walk spends one budget on every cut it holds, and a form whose
/// next distinct cut the budget cannot pay for lets its cuts go and is cut for all its
/// placements at once, a transient buffer at a time, with
/// [`RedactionWarning::RepeatedForm`] naming the widened cut when it has
/// two placements or more. Nothing a rectangle covers survives either way;
/// what the bound costs is exactness, and it is said.
///
/// An image that is blanked in part ([`ImageMode::Blank`]) is written anew for every
/// distinct outcome as well, and each counts a byte for each of its pixels.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 32 MiB |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **32 MiB** |
///
/// The three zeros are facts about the paths: none of the container formats redacts.
/// A page's forms are kilobytes in the ordinary case, and one that is not — a page
/// imported as a form, a map — goes over the budget only when it is placed several times
/// and cut differently at each.
pub const MAX_FORM_COPY_BYTES: usize = 32 << 20;

/// Records a warning, merging it into one with the same cause and resource.
fn note(warnings: &mut Vec<RedactionWarning>, warning: RedactionWarning) {
    for existing in warnings.iter_mut() {
        if existing.same_cause(&warning) {
            existing.absorb(&warning);
            return;
        }
    }
    if warnings.len() < MAX_WARNINGS {
        warnings.push(warning);
    }
}

/// What a redaction did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedactionReport {
    /// How many text-showing operations had glyphs removed.
    pub operations: usize,
    /// How many glyphs were removed in total.
    pub glyphs: usize,
    /// How many images lost anything, whole or in part ([`ImageMode`]). One that several
    /// places draw is one, and one more for each copy that loses something else.
    pub images: usize,
    /// How many paths were removed, and shadings that `sh` paints; a path that is a clip as
    /// well, and stays one, among them ([`LineArtMode`]).
    pub paths: usize,
    /// How many paths and shadings a rectangle touches that stay, at every place they are
    /// drawn at, because they are seen beside the rectangles as well
    /// ([`LineArtMode::Covered`]). In the mode that keeps every path none is looked at.
    pub paths_left: usize,
    /// What was taken out beside the rectangles, because it says what was under them.
    pub scrubbed: Scrubbed,
    /// How many marks were applied, and are on the page no more ([`apply_marks`]).
    pub applied: usize,
    /// What this redaction could not do exactly: what it left because it could not be
    /// measured, and what it took that no rectangle covers.
    ///
    /// Empty is the answer a caller wants. Where the list says that something was left,
    /// that was never tested against the rectangles at all, so whether the redaction is
    /// complete is not something this report can say.
    pub warnings: Vec<RedactionWarning>,
}

impl RedactionReport {
    /// Counts what `cut` took out as well.
    fn count(&mut self, cut: &RedactionReport) {
        self.operations += cut.operations;
        self.glyphs += cut.glyphs;
        self.images += cut.images;
        self.paths += cut.paths;
        self.scrubbed.count(&cut.scrubbed);
    }

    /// Whether anything was taken out.
    fn took(&self) -> bool {
        self.glyphs > 0 || self.images > 0 || self.paths > 0
    }
}

/// A two-dimensional affine transform, `[a b c d e f]` as PDF writes one.
///
/// 8.3.4's row-vector convention: a point `(x, y)` is `[x y 1]`, so it maps to
/// `(a·x + c·y + e, b·x + d·y + f)`, and `m.then(n)` is the matrix that
/// applies `m` and then `n`. That is the order every concatenation in this
/// file needs: 8.3.4 says a new transformation is **premultiplied** with the
/// one in force, which is what `cm` (8.4.4) and a form's `/Matrix` (8.10.1)
/// do, and 9.4.4 composes the text rendering matrix
/// `[Tfs·Th 0 0; 0 Tfs 0; 0 Trise 1] × Tm × CTM` the same way.
///
/// 8.3.4 and not 8.3.3: 8.3.3 is "Common transformations", which gives the
/// four named matrices, and 8.3.4 is "Transformation matrices", which is where
/// the vector form and the multiplication order are. The numbering is the same
/// in ISO 32000-1:2008 and ISO 32000-2:2020.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Matrix {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Matrix {
    const IDENTITY: Matrix = Matrix {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// A pure translation, which is what `Td` and `T*` concatenate (9.4.2).
    fn translate(tx: f64, ty: f64) -> Matrix {
        Matrix {
            e: tx,
            f: ty,
            ..Matrix::IDENTITY
        }
    }

    /// Six numbers as an operator wrote them.
    fn from_operands(v: &[f64]) -> Option<Matrix> {
        match v {
            [a, b, c, d, e, f, ..] => Some(Matrix {
                a: *a,
                b: *b,
                c: *c,
                d: *d,
                e: *e,
                f: *f,
            }),
            _ => None,
        }
    }

    /// `self`, then `other`.
    fn then(self, other: Matrix) -> Matrix {
        Matrix {
            a: self.a * other.a + self.b * other.c,
            b: self.a * other.b + self.b * other.d,
            c: self.c * other.a + self.d * other.c,
            d: self.c * other.b + self.d * other.d,
            e: self.e * other.a + self.f * other.c + other.e,
            f: self.e * other.b + self.f * other.d + other.f,
        }
    }

    /// Where a point lands.
    fn apply(self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    /// Whether every entry is a number.
    fn is_finite(self) -> bool {
        self.a.is_finite()
            && self.b.is_finite()
            && self.c.is_finite()
            && self.d.is_finite()
            && self.e.is_finite()
            && self.f.is_finite()
    }

    /// Whether the transform rotates or skews.
    fn is_turned(self) -> bool {
        self.b.abs() > 1e-9 || self.c.abs() > 1e-9
    }

    /// The same, as a content stream's.
    fn of_content(self) -> tinker_pdf_content::Matrix {
        let Matrix { a, b, c, d, e, f } = self;
        tinker_pdf_content::Matrix { a, b, c, d, e, f }
    }
}

/// Applies redactions to one page of an open editor, with everything taken out that is
/// taken out by default ([`RedactionOptions`]).
///
/// Returns what was removed, or `None` when the page does not exist. Applying
/// an empty list, or one that covers nothing, is a no-op that still reports
/// success — a redaction that finds nothing is not an error.
///
/// `None` too, with nothing changed, for a document of which something that is to be read
/// for this has not arrived ([`Document::open_streaming`](crate::Document::open_streaming)):
/// what cannot be read cannot be taken out, nor said to be there yet.
/// [`DocumentEditor::if_arrived`] tells it from the other and has the range.
pub fn apply(
    editor: &mut DocumentEditor,
    page: u32,
    areas: &[Redaction],
) -> Option<RedactionReport> {
    let _entry = editor.enter("redact::apply");
    apply_with(editor, page, areas, &RedactionOptions::default())
}

/// [`apply`], with what stands under the rectangles treated as `options` say.
pub fn apply_with(
    editor: &mut DocumentEditor,
    page: u32,
    areas: &[Redaction],
    options: &RedactionOptions,
) -> Option<RedactionReport> {
    let _entry = editor.enter("redact::apply_with");
    let asked = Asked {
        areas,
        ..Asked::default()
    };
    let applied =
        editor.if_arrived(|editor| apply_reading(editor, page, &asked, options, Drawers::read));
    applied.ok()?
}

/// What a page is redacted for.
#[derive(Clone, Copy, Default)]
struct Asked<'a> {
    areas: &'a [Redaction],
    /// The marks that ask for those, which go: by their places among the annotations of the
    /// page, in turn.
    marks: &'a [usize],
    /// The forms that are drawn over the page then.
    overlays: &'a [ObjRef],
}

/// [`apply_with`] for what is `asked`, with what draws each form of the document read by
/// `read`.
fn apply_reading(
    editor: &mut DocumentEditor,
    page: u32,
    asked: &Asked<'_>,
    options: &RedactionOptions,
    read: fn(&DocumentEditor) -> Drawers,
) -> Option<RedactionReport> {
    let Asked {
        areas,
        marks,
        overlays,
    } = *asked;
    let mut reference = editor.page_ref(page)?;
    let shares = editor.take_note::<Shares>();
    let mut shares = shares.unwrap_or_else(|| Shares::of(editor, read));
    // A page object that stands at two places is redacted at the one that was asked for.
    if !areas.is_empty() && shares.has_twice(reference) {
        reference = editor.part_page(page)?;
        shares = Shares::of(editor, read);
    }
    // The page **as this editor has it**: its place in the editor's page
    // order, its content as the editor now holds it, and its resources read
    // through the editor ([`EditorPage`]).
    let EditorPage {
        content,
        existing,
        resources,
    } = EditorPage::read(editor, reference)?;
    let fonts = fonts_in(editor, &resources);

    let media = editor.page_box(page);
    let seen = media.map_or(EVERYWHERE, |media| [media.x0, media.y0, media.x1, media.y1]);
    let mut walk = Walk::new(areas, seen, options);
    let mut measured = Vec::new();
    let begins = walk.root(PAGE);
    let StreamPass {
        data,
        mut report,
        uses,
        marks: sequences,
        gone,
        mut words,
        ..
    } = cut_stream(
        editor,
        &resources,
        &content,
        &walk.frames[PAGE],
        &fonts,
        &begins,
        &mut measured,
    );
    for warning in measured {
        note(&mut report.warnings, warning);
    }
    walk.gone.join(gone);

    // 8.10: a form XObject holds content like any other, and a redaction that
    // stops at the page stream leaves whatever a form drew exactly where it
    // was. Images the redaction covers are scrubbed for the same reason: a
    // black rectangle over a photograph removes nothing.
    //
    // Measured first and written after: every placement of a form is cut
    // from the form as it was, and only once all of them are known is it
    // decided which placements share a stream and which need a copy of their
    // own ([`Settling::settle`]).
    let within = Within {
        begins,
        frame: PAGE,
        depth: Depth::default(),
        named_in: OF_THE_PAGE,
        cell: None,
    };
    let children = walk.uses(editor, &resources, &uses, &within, &mut report);

    // 12.5.5: every appearance stream an annotation on the page can show —
    // each of `/N`, `/R` and `/D`, every state — is a form XObject the page
    // draws over itself, placed where the algorithm in 12.5.5 fits it onto
    // `/Rect`. Measured as a placement like any `Do`, so a stream two
    // annotations share is cut exactly at each, the covered one drawing a
    // copy. Hidden ones too: a flag is one bit a viewer or a caller can
    // clear, and printing ignores `NoView`.
    let mut appearances = appearances_on(editor, reference);
    if !marks.is_empty() {
        // What a mark looks like is nothing of the page's, and is not there any more.
        let theirs = listed(editor, reference).into_iter().enumerate();
        let theirs = theirs.filter(|(place, _)| marks.binary_search(place).is_ok());
        let theirs: HashSet<AnnotationAt> = theirs.map(|(_, (at, _))| at).collect();
        appearances.retain(|look| !theirs.contains(&look.annotation));
    }
    let rotation = editor.page_rotation(page).unwrap_or(0);
    let shown: Vec<Option<usize>> = appearances
        .iter()
        .map(|appearance| walk.appearance(editor, appearance, rotation, &resources, &mut report))
        .collect();

    // What an annotation says and is beside what it looks like goes with the words.
    let removes_words = options.text == TextMode::Remove;
    let beneath = (areas, &appearances[..]);
    let Under {
        gone: mut under,
        mut silent,
        mut spoken,
        said: drawn_by_viewers,
    } = match removes_words {
        true => under(editor, reference, beneath, &options.leave),
        false => Under::default(),
    };
    under.retain(|place| marks.binary_search(place).is_err());
    let is_one_under = !under.is_empty();
    // The marks go whatever becomes of the annotations.
    under.extend_from_slice(marks);
    crate::sort::ascending(&mut under);

    let mut settling = Settling {
        editor,
        walk: &walk,
        shares: &mut shares,
        page: reference,
        report: &mut report,
        written: Vec::new(),
        picture: None,
        items: BTreeMap::new(),
        said: Vec::new(),
    };
    let (targets, fates) = settling.settle();
    let Settling {
        written,
        mut items,
        mut said,
        ..
    } = settling;
    let looks = appearances.iter().zip(&shown).filter(|_| removes_words);
    let looks = looks.filter(|(_, node)| node.is_some_and(|node| fates.has_lost(node)));
    silent.extend(looks.map(|(look, _)| look.annotation));
    spoken.extend(silent.iter().filter_map(|at| at.object()));
    let copies = appearances
        .into_iter()
        .zip(shown)
        .filter_map(|(shown, node)| {
            let target = node.and_then(|node| targets.get(node))?;
            match target {
                Target::Copy(copy) => Some((shown, *copy)),
                Target::Original => None,
            }
        });
    let copies: Vec<(AppearanceAt, ObjRef)> = copies.collect();
    show_instead(editor, reference, &copies);

    // What the page itself draws by a copy it names by a resource name it did not
    // have, so the page gets a resources dictionary of its own that carries one, and it
    // does where a list of its marked content is another now.
    let renames = renames_of(&children, &uses, &targets);
    let drawn = |used: usize| {
        let of = uses.get(used).zip(children.get(used));
        let fate = of.map(|(used, child)| fates.of(editor, &walk, &resources, &used.named, *child));
        fate.unwrap_or_default()
    };
    let became = match options.leave.structure {
        true => Vec::new(),
        false => sequences.fates(drawn, false),
    };
    let is_image_gone = walk.scrubbed().next().is_some();
    let is_any_lost = is_image_gone || became.iter().any(|fate| fate.lost) || !spoken.is_empty();
    if is_any_lost && !options.leave.structure {
        shares.read_holders(editor);
    }
    let is_held = |number| shares.holds((reference.num, Some(number)));
    let marks_of = (&data[..], &sequences);
    let told = telling(editor, &resources, marks_of, (&became, &is_held));
    let quiet = quieted(editor, &resources, marks_of, &told);
    report.scrubbed.marks += told.quiet.len();
    said.extend(told.said);
    let its = told.items.iter();
    items.extend(its.map(|(number, is_gone)| ((reference.num, Some(*number)), *is_gone)));
    if !options.leave.structure {
        items.extend(walk.scrubbed().map(|image| ((image, None), true)));
        let mut are = |annotations: Vec<ObjRef>, is_gone: bool| {
            let its = annotations.iter();
            items.extend(its.map(|annotation| ((annotation.num, None), is_gone)));
        };
        let gone = editor.annotations_with(reference, &under);
        are(spoken, false);
        are(gone, true);
    }
    let (mut data, scope) = with_names(editor, data, &resources, &renames, quiet);

    // Painted last, so they cover whatever remains beneath them, and in the state the
    // page began in: its content may end in a space of its own, or in a clip.
    let black = media.and_then(|media| blacked(areas, media));
    let mut over = black.unwrap_or_default();
    let mut scope = scope;
    if !overlays.is_empty() {
        let names = scope.get_or_insert_with(|| resources.clone());
        over.extend(drawn_by_name(editor, names, overlays));
    }
    if !over.is_empty() {
        data = drawn_over(&data, &over);
    }

    let content_ref = content_to_write(editor, &mut shares, &existing, &mut report);
    editor.put_stream(
        content_ref,
        StreamData {
            dict: Dict::new(),
            data,
        },
    );

    let Some(Object::Dict(mut dict)) = editor.get(reference) else {
        return None;
    };
    let contents = editor.intern(b"Contents");
    dict.insert(contents, Object::Ref(content_ref));
    // Direct, and on this page alone: the dictionary it replaces may be
    // inherited from the page tree or shared by other pages (7.7.3.4), none
    // of which draws the copies. Its numbers stay the ones the file states.
    if let Some(scope) = scope {
        dict.insert(Name::RESOURCES, Object::Dict(scope));
    }
    let is_any_gone = report.took() || is_one_under || !silent.is_empty();
    let is_private_seen_to = is_any_gone && !options.leave.private_data;
    if is_private_seen_to {
        report.scrubbed.private_data += shed_page(editor, &mut dict);
    }
    editor.put_stated(reference, Object::Dict(dict));

    silence(
        editor,
        reference,
        &silent,
        (&options.leave, &mut report.scrubbed),
    );
    if let Some(holders) = shares.holders.as_mut().filter(|_| !items.is_empty()) {
        let left = editor.leave_items(holders, &items);
        report.scrubbed.elements += left.elements;
        said.extend(left.texts);
    }
    if !under.is_empty() {
        let gone = editor.take_annotations(reference, &under);
        report.scrubbed.annotations += gone.saturating_sub(marks.len());
    }
    shares.update(editor, reference, &existing, &written);
    words.join(&fates.words);
    for said in &drawn_by_viewers {
        words.loses(said);
    }
    for said in &said {
        words.unsays(said);
    }
    // What stands over the page is shown by it from now on.
    if words.is_any_missing() {
        for overlay in overlays {
            words.shown.extend(words_alone(editor, *overlay));
        }
    }
    let mut elsewhere = shares.elsewhere.take();
    if let Some(elsewhere) = &mut elsewhere {
        elsewhere.reads_again(editor, &mut shares, (reference, &written));
    }
    if options.leave.asks_for_words() && removes_words && words.is_any_missing() {
        let mut files = files::Reading::of(editor);
        let mut said =
            elsewhere.unwrap_or_else(|| Elsewhere::read(editor, &mut shares, &mut files));
        let went = (reference, &words);
        said.scrub(editor, went, &options.leave, &mut report);
        elsewhere = Some(said);
    }
    shares.elsewhere = elsewhere;
    let is_shared_yet = !walk.gone.is_empty();
    if is_shared_yet {
        procedures::see_to(editor, &walk.gone, options, &mut report);
    }
    if is_private_seen_to {
        report.scrubbed.private_data += shed_document(editor);
    }
    // What went was named by something, and earlier states of the document may have left it
    // behind before that; and a save writes every object there is, named or not.
    if is_any_gone || !marks.is_empty() {
        editor.shed_loose();
    }

    // What the procedures draw by now is read anew.
    if !is_shared_yet {
        editor.leave_note(shares);
    }
    Some(report)
}

/// The words that the page `reference` shows, each by what stands for it.
fn words_of(editor: &mut DocumentEditor, reference: ObjRef) -> BTreeSet<u64> {
    let Some(page) = EditorPage::read(editor, reference) else {
        return BTreeSet::new();
    };
    let looks = appearances_on(editor, reference);
    words_shown(editor, (&page.content, &page.resources), &looks)
}

/// Those that the content of `stream` would show if anything drew that.
fn words_alone(editor: &mut DocumentEditor, stream: ObjRef) -> BTreeSet<u64> {
    let held = editor.get(stream);
    let Some(dict) = held.as_ref().and_then(Object::as_dict) else {
        return BTreeSet::new();
    };
    let own = Resolve::resolve_key(editor, dict, Name::RESOURCES);
    let own = own.as_dict().cloned().unwrap_or_default();
    let content = editor.stream_bytes(stream).unwrap_or_default();
    words_shown(editor, (&content, &own), &[])
}

/// Those that `content` shows, whose names stand in `resources`, and that the appearances
/// `looks` do.
fn words_shown(
    editor: &mut DocumentEditor,
    (content, resources): (&[u8], &Dict),
    looks: &[AppearanceAt],
) -> BTreeSet<u64> {
    let fonts = fonts_in(editor, resources);
    let mut walk = Walk::reading(EVERYWHERE);
    let begins = walk.root(PAGE);
    let frame = &walk.frames[PAGE];
    let mut said = Vec::new();
    let pass = cut_stream(
        editor, resources, content, frame, &fonts, &begins, &mut said,
    );
    let within = Within {
        begins,
        frame: PAGE,
        depth: Depth::default(),
        named_in: OF_THE_PAGE,
        cell: None,
    };
    let mut report = RedactionReport::default();
    walk.uses(editor, resources, &pass.uses, &within, &mut report);
    for look in looks {
        walk.appearance(editor, look, 0, resources, &mut report);
    }
    let mut shown = walk.shown;
    shown.extend(pass.words.shown);
    shown
}

/// The object the redacted content of a page is written in, whose streams were
/// `existing`.
///
/// It **overwrites** the first of those that are the page's own, and any further ones
/// are deleted outright: a freshly allocated object would leave the original
/// bytes sitting in the file, unreferenced but perfectly readable. A stream another page
/// draws as well, or that is drawn as a form, is not the page's own: it stays as it is
/// for what else draws it, and a page that has no stream of its own is given one.
///
/// One that says it is an XObject, in a document with more to read than is read, may be
/// drawn as a form. It is overwritten all the same, and named.
fn content_to_write(
    editor: &mut DocumentEditor,
    shares: &mut Shares,
    existing: &[ObjRef],
    report: &mut RedactionReport,
) -> ObjRef {
    let mut named: HashMap<u32, usize> = HashMap::new();
    for stream in existing {
        *named.entry(stream.num).or_insert(0) += 1;
    }
    let mut own: Vec<ObjRef> = Vec::new();
    for &stream in existing {
        // Each once, where it is named first.
        let Some(times) = named.remove(&stream.num) else {
            continue;
        };
        let is_own = shares.is_own(editor, stream, times);
        if is_own.is_none() {
            note(
                &mut report.warnings,
                RedactionWarning::RepeatedForm {
                    form: b"Contents".to_vec(),
                    placements: 1,
                },
            );
        }
        if is_own != Some(false) {
            own.push(stream);
        }
    }
    let Some((first, rest)) = own.split_first() else {
        let made = editor.allocate();
        if let Some(copied) = existing.first() {
            editor.record_copy(made, *copied);
        }
        return made;
    };
    for &stale in rest {
        editor.delete(stale);
    }
    *first
}

/// One page, read through the editor rather than out of the file: another redaction of
/// it, or any other edit, is one this must keep; its place in the page order is the
/// editor's; and its resources may be inherited from the page tree (7.7.3.4).
struct EditorPage {
    /// The content streams, decoded and joined as the editor has them. What is not
    /// read of them is not measured, and the redacted page goes without it.
    content: Vec<u8>,
    /// The streams `/Contents` names, in order.
    existing: Vec<ObjRef>,
    /// `/Resources`, inherited through `/Parent` when the page has none.
    resources: Dict,
}

impl EditorPage {
    fn read(editor: &DocumentEditor, reference: ObjRef) -> Option<EditorPage> {
        let Some(Object::Dict(dict)) = editor.get(reference) else {
            return None;
        };

        let content = editor.joined_contents(reference);
        let existing = content.parts.into_iter().map(|(stream, _)| stream);
        Some(EditorPage {
            content: content.bytes,
            existing: existing.collect(),
            resources: inherited_resources(editor, &dict),
        })
    }
}

/// A page's `/Resources`, or the nearest ancestor's (7.7.3.4), read through
/// the editor.
///
/// The walk up `/Parent` is bounded by the same depth the page-tree walker
/// uses, so a cycle of parents ends rather than spinning.
fn inherited_resources(editor: &DocumentEditor, page: &Dict) -> Dict {
    let mut node = page.clone();
    for _ in 0..tinker_pdf_cos::limits::MAX_NEST_DEPTH {
        let resources = Resolve::resolve_key(editor, &node, Name::RESOURCES);
        if let Some(dict) = resources.as_dict() {
            return dict.clone();
        }
        let parent = Resolve::resolve_key(editor, &node, Name::PARENT);
        match parent.as_dict() {
            Some(dict) => node = dict.clone(),
            None => break,
        }
    }
    Dict::new()
}

/// A font in scope, and what this module knows about measuring it.
struct RunFont {
    font: Arc<Font>,
    /// 9.6.5: a Type 3 font's glyph space, which its `/FontMatrix` maps into
    /// text space. `None` for every other kind, whose widths are thousandths
    /// of text space by definition (9.2.4).
    glyph_space: Option<GlyphSpace>,
    /// A Type 3 font's glyph procedures that can draw text or an image, or
    /// paint with a pattern or a mask that might ([`carries`]), by code: the
    /// only things this module redacts, or names, that a procedure could put
    /// outside its glyph's box. A procedure that only paints paths is not
    /// here, because nothing it draws is anything a redaction removes.
    procedures: GlyphProcedures,
    /// A Type 3 font's own `/Resources`, when it has any entry: where 9.6.5
    /// puts what a glyph procedure names, and where this engine's interpreter
    /// looks. A reader may look in the scope that shows the glyph instead, so a
    /// procedure is measured in both ([`procedure_draws_under`]).
    own: Option<Dict>,
    /// The fonts `own` puts in scope, read the first time a procedure of
    /// this font is measured there.
    own_fonts: OnceLock<HashMap<Vec<u8>, Arc<RunFont>>>,
}

/// A Type 3 font's glyph procedures, by the code that shows each.
type GlyphProcedures = HashMap<u32, GlyphProcedure>;

/// A glyph's procedure: the object it is, and its content.
#[derive(Clone)]
struct GlyphProcedure {
    stream: ObjRef,
    content: Arc<[u8]>,
}

/// A Type 3 font's glyph space (9.6.5): where its `/Widths` are measured and
/// its glyph procedures draw, and the matrix that carries both into text
/// space.
///
/// The matrix is read whole, because it need not be the conventional 1/1000:
///
/// - **The advance** is the horizontal component of the width carried
///   through the matrix, `w0 · a`. The PDF reference's note on a Type 3
///   font's `/Widths` says so ("if `FontMatrix` specifies a rotation, only
///   the horizontal component of the transformed width is used"), and it is
///   what this engine's interpreter advances a Type 3 glyph by.
/// - **The box** is a rectangle in glyph space — `0` to `w0` along the
///   baseline, [`GlyphSpace::low`] to [`GlyphSpace::high`] across it —
///   carried through the *whole* matrix, translation included, which is how
///   the interpreter places a glyph procedure (`font_matrix.then(transform)`).
///   A skewed matrix slants the glyph and a rotated one turns it about its
///   origin, and the ink goes where the matrix sends it whichever way the
///   advance points, so a box built from `a` alone would cut the neighbour of
///   the glyph a rectangle actually covers.
#[derive(Clone, Copy)]
struct GlyphSpace {
    matrix: Matrix,
    /// The bottom of the glyph box, in glyph space: `/FontBBox`'s bottom
    /// when that is below the baseline, and the baseline otherwise.
    low: f64,
    /// The top of the glyph box, in glyph space: one em up the glyph space's
    /// own y axis — the length the matrix carries to one unit of text space,
    /// `1 / |(c, d)|`, which is 1000 for the conventional matrix — or
    /// `/FontBBox`'s top when that is higher.
    ///
    /// Joined with the em rather than taken from `/FontBBox` alone because a
    /// bounding box a producer wrote too small would shrink the box under
    /// the ink, which is the one direction a redaction may not err in; one
    /// written too large over-removes, which is the direction this module
    /// errs in everywhere.
    high: f64,
}

impl GlyphSpace {
    /// 9.6.5's conventional glyph space, the one every other font kind has
    /// implicitly.
    const DEFAULT_MATRIX: Matrix = Matrix {
        a: 0.001,
        b: 0.0,
        c: 0.0,
        d: 0.001,
        e: 0.0,
        f: 0.0,
    };

    /// The conventional glyph space with nothing known about the glyphs'
    /// extent: one em, from the baseline up.
    const DEFAULT: GlyphSpace = GlyphSpace {
        matrix: GlyphSpace::DEFAULT_MATRIX,
        low: 0.0,
        high: 1000.0,
    };

    /// Reads one font dictionary's `/FontMatrix` and `/FontBBox`.
    ///
    /// A `/FontMatrix` that is absent, or whose first six entries are not all
    /// numbers, is read as the default. 9.6.5 requires the entry, so either
    /// is malformed, and the default is how this engine's renderer reads it
    /// too: its Type 3 path (`PageResources::type3_glyph`) needs six numbers,
    /// and a font without them is advanced by `w0 / 1000` like any other — so
    /// reading it that way measures the run where it is drawn.
    fn read<R: Resolve + ?Sized>(doc: &R, font: &Dict) -> GlyphSpace {
        let matrix = first_numbers_at::<6, R>(doc, font, doc.intern(b"FontMatrix"))
            .and_then(|v| Matrix::from_operands(&v))
            .unwrap_or(GlyphSpace::DEFAULT_MATRIX);

        let em = 1.0 / (matrix.c * matrix.c + matrix.d * matrix.d).sqrt();
        let em = if em.is_finite() && em > 0.0 {
            em
        } else {
            1000.0
        };
        // Table 112: four zeros mean "no assumptions are made based on the
        // font bounding box", which is the same as having none.
        let across = first_numbers_at::<4, R>(doc, font, doc.intern(b"FontBBox"))
            .filter(|v| v.iter().any(|x| *x != 0.0));
        let (low, high) = match across {
            Some([_, y0, _, y1]) => (y0.min(y1).min(0.0), y0.max(y1).max(em)),
            None => (0.0, em),
        };
        GlyphSpace { matrix, low, high }
    }
}

/// The fonts one resource dictionary puts in scope, by the raw name bytes.
///
/// Re-keyed by the bytes rather than by an interned [`Name`] because the
/// rewrite matches against what the `Tf` operator literally says, and it has
/// no document to intern with.
///
/// **Read through the editor**, every object a font reaches — its
/// dictionary, descriptor, widths, encoding, CMaps, a Type 3 face's
/// `/CharProcs` and `/Resources` — as the pages, resources and XObjects
/// around it are ([`EditorPage`]): a run may be in a font the file does not have, that
/// of a page [`DocumentEditor::import_page`] copied in, or one a caller wrote.
fn fonts_in(editor: &DocumentEditor, resources: &Dict) -> HashMap<Vec<u8>, Arc<RunFont>> {
    let mut spaces = glyph_spaces(editor, resources);
    cos_font::from_resources_in(editor, resources)
        .into_iter()
        .filter_map(|(name, font)| {
            let bytes = Resolve::name_bytes(editor, name)?.to_vec();
            let (glyph_space, procedures, own) = if font.kind() == cos_font::FontKind::Type3 {
                let (space, procedures, own) =
                    spaces
                        .remove(&name)
                        .unwrap_or((GlyphSpace::DEFAULT, HashMap::new(), None));
                (Some(space), procedures, own)
            } else {
                (None, HashMap::new(), None)
            };
            Some((
                bytes,
                Arc::new(RunFont {
                    font,
                    glyph_space,
                    procedures,
                    own,
                    own_fonts: OnceLock::new(),
                }),
            ))
        })
        .collect()
}

/// The font a reserved text-font name spells (`fonts::state_font`): the font
/// a graphics state selects by reference where the scope's `/Font` does not
/// name it, read as [`fonts_in`] reads a font there.
fn reserved_font(editor: &DocumentEditor, name: &[u8]) -> Option<Arc<RunFont>> {
    let reference = crate::fonts::reserved_reference(name)?;
    let object = editor.get(reference)?;
    let dict = object.as_dict()?;
    let font = Arc::new(cos_font::read_in(editor, dict));
    let (glyph_space, procedures, own) = if font.kind() == cos_font::FontKind::Type3 {
        let own = Resolve::resolve_key(editor, dict, Name::RESOURCES)
            .as_dict()
            .filter(|own| !own.is_empty())
            .cloned();
        (
            Some(GlyphSpace::read(editor, dict)),
            carrying_procedures(editor, dict),
            own,
        )
    } else {
        (None, HashMap::new(), None)
    };
    Some(Arc::new(RunFont {
        font,
        glyph_space,
        procedures,
        own,
        own_fonts: OnceLock::new(),
    }))
}

/// [`reserved_font`], read once per object for one stream's walk.
struct ReservedFonts<'a> {
    editor: &'a DocumentEditor,
    read: std::cell::RefCell<HashMap<Vec<u8>, Option<Arc<RunFont>>>>,
}

impl<'a> ReservedFonts<'a> {
    fn new(editor: &'a DocumentEditor) -> Self {
        ReservedFonts {
            editor,
            read: std::cell::RefCell::new(HashMap::new()),
        }
    }

    fn get(&self, name: &[u8]) -> Option<Arc<RunFont>> {
        if let Some(hit) = self.read.borrow().get(name) {
            return hit.clone();
        }
        let font = reserved_font(self.editor, name);
        self.read.borrow_mut().insert(name.to_vec(), font.clone());
        font
    }
}

/// What the scopes a stream runs in answer about the names it uses, for
/// [`rewrite`]: whether a graphics state sets a soft mask ([`Followed`]), the
/// text font and size one sets (`fonts::font_of_state`), and the font a
/// text-font name the scopes' `/Font` maps lack stands for — a reserved name
/// a graphics state gave (`fonts::reserved_reference`).
struct ScopeAnswers<'a> {
    /// What of the state at its `gs` the group of the mask can go by; `None` of a state
    /// that sets none.
    sets_mask: &'a dyn Fn(&[u8]) -> Option<Parts>,
    /// Whether a pattern is a tiling one, whose cell what paints with it draws.
    is_cell: &'a dyn Fn(&[u8]) -> bool,
    state_font: &'a dyn Fn(&[u8]) -> Option<TextFont>,
    /// The width, the cap, the join and the miter limit that a graphics state sets.
    state_nib: &'a dyn Fn(&[u8]) -> [Option<f64>; 4],
    /// The box that a shading is painted in, where it has one.
    shading_box: &'a dyn Fn(&[u8]) -> Option<Rect>,
    /// The inline image of these entries and samples with this of it blanked, where it can
    /// be read.
    inline_image: &'a WritesImage<'a>,
    text_font: &'a dyn Fn(&[u8]) -> Option<Arc<RunFont>>,
}

/// What writes an inline image of the entries and the samples it is given without what is
/// covered of it.
type WritesImage<'a> = dyn Fn((&[u8], &[u8]), &Covered) -> Option<Vec<u8>> + 'a;

/// A text font's name and size, as `Tf` takes them.
type TextFont = (Vec<u8>, f64);

/// The glyph space each font in `/Font` declares (9.6.5), its glyph
/// procedures that can draw text or an image, and its own `/Resources` when
/// they name anything.
///
/// Read here rather than through `cos_font::Font`, which carries neither
/// `/FontMatrix`, `/FontBBox` nor `/CharProcs`: this module is the only
/// caller that builds a glyph box from them. Only a Type 3 font's answer is
/// ever used.
fn glyph_spaces<R: Resolve + ?Sized>(
    doc: &R,
    resources: &Dict,
) -> HashMap<Name, (GlyphSpace, GlyphProcedures, Option<Dict>)> {
    let mut out = HashMap::new();
    let value = doc.resolve_key(resources, doc.intern(b"Font"));
    let Some(fonts) = value.as_dict() else {
        return out;
    };

    for (key, entry) in fonts.iter() {
        let resolved = doc.resolve(entry);
        let Some(dict) = resolved.as_dict() else {
            continue;
        };
        let own = doc
            .resolve_key(dict, Name::RESOURCES)
            .as_dict()
            .filter(|own| !own.is_empty())
            .cloned();
        out.insert(
            *key,
            (
                GlyphSpace::read(doc, dict),
                carrying_procedures(doc, dict),
                own,
            ),
        );
    }
    out
}

/// A Type 3 font's glyph procedures that show text or draw an image, by code.
///
/// A code reaches its procedure the way the interpreter reaches it
/// (`PageResources::type3_glyph`): `/Encoding`'s `/Differences` names it and
/// `/CharProcs` holds the stream under that name — there is no built-in
/// encoding for a font whose glyphs the document invented. At most 256
/// codes, one read each.
fn carrying_procedures<R: Resolve + ?Sized>(doc: &R, font: &Dict) -> GlyphProcedures {
    let mut out = HashMap::new();
    let subtype = doc
        .resolve_key(font, Name::SUBTYPE)
        .as_name()
        .and_then(|n| doc.name_bytes(n));
    if subtype.as_deref() != Some(b"Type3".as_slice()) {
        return out;
    }
    let procs = doc.resolve_key(font, doc.intern(b"CharProcs"));
    let Some(procs) = procs.as_dict() else {
        return out;
    };
    let encoding = doc.resolve_key(font, doc.intern(b"Encoding"));
    let Some(encoding) = encoding.as_dict() else {
        return out;
    };
    let differences = doc.resolve_key(encoding, doc.intern(b"Differences"));
    let Some(differences) = differences.as_array() else {
        return out;
    };

    // Read exactly as the interpreter reads it, number for number: the first
    // name a code is given is the one it draws, and a real is truncated (a
    // negative or a NaN to zero, which is what `as` does).
    let mut named: HashSet<u32> = HashSet::new();
    let mut code = 0u32;
    for item in differences {
        match doc.resolve(item).as_ref() {
            Object::Int(v) => code = u32::try_from(*v).unwrap_or(0),
            Object::Real(v) => code = *v as u32,
            Object::Name(name) => {
                if code <= 0xff && named.insert(code) {
                    let content = procs
                        .get_ref(*name)
                        .and_then(|r| Some((r, doc.stream_decoded(r).ok()?)));
                    let every = RedactionOptions::default();
                    if let Some((stream, content)) = content.filter(|(_, c)| carries(c, &every)) {
                        let content = Arc::from(content.as_slice());
                        out.insert(code, GlyphProcedure { stream, content });
                    }
                }
                code = code.saturating_add(1);
            }
            _ => {}
        }
    }
    out
}

/// Whether content shows text, draws an image, or paints with a pattern or
/// a graphics state that might: an operator this module would have to
/// measure, were it in a page. What the `options` keep is none.
///
/// `scn` and `SCN` count only with a name last, which is a pattern
/// (8.6.6.2) — a colour's components are numbers, and a glyph that sets one
/// draws nothing more than its paths. `gs` always names a state, and the
/// state may set a mask.
fn carries(content: &[u8], options: &RedactionOptions) -> bool {
    let images = options.images;
    // What sets no mode shows nothing invisibly: nothing it is in does either.
    let mut shows = options.text == TextMode::Remove;
    let mut tokens = Tokenizer::new(content);
    let mut named = false;
    while let Some(token) = tokens.next_token() {
        match token {
            Token::Operator(op) => {
                match op.as_slice() {
                    b"Tr" => shows |= options.text == TextMode::Invisible,
                    b"Tj" | b"TJ" | b"'" | b"\"" if shows => return true,
                    b"BI" if images != ImageMode::Keep => return true,
                    // 8.9.7: the samples are not tokens.
                    b"BI" => {
                        let consumed = skip_inline_image(tokens.rest());
                        tokens.seek(tokens.position().saturating_add(consumed));
                    }
                    b"Do" | b"gs" => return true,
                    b"scn" | b"SCN" if named => return true,
                    _ => {}
                }
                named = false;
            }
            Token::Name(_) => named = true,
            _ => named = false,
        }
    }
    false
}

/// The group of the soft mask the graphics state `name` sets in `scope`
/// (11.6.5.2's `/G`, a form XObject), and its stream dictionary — `None` for
/// `/SMask /None` and for a state that sets no mask. Through the editor, as
/// [`resolve_xobject`] reads a `Do`'s.
fn resolve_mask_group(
    editor: &DocumentEditor,
    scope: &Dict,
    name: &[u8],
) -> Option<(ObjRef, Dict)> {
    let table = Resolve::resolve_key(editor, scope, editor.intern(b"ExtGState"));
    let state = table.as_dict()?.get(editor.intern(name))?.clone();
    let state = Resolve::resolve(editor, &state);
    let mask = Resolve::resolve_key(editor, state.as_dict()?, editor.intern(b"SMask"));
    let group = mask.as_dict()?.get_ref(editor.intern(b"G"))?;
    let object = editor.get(group)?;
    Some((group, object.as_dict()?.clone()))
}

/// How deep form XObjects may nest before recursion is refused (8.10).
///
/// **At least as deep as this engine draws.** The interpreter enters a form
/// whose `Do` is made at a depth below its own `MAX_FORM_DEPTH`, 16
/// (`interpret.rs`): sixteen levels of forms under a page, and a form that is drawn and
/// not measured would keep its text under the rectangle. The walk's test is `depth >`
/// this, one level looser than the interpreter's `>=`, so a chain under an
/// annotation's appearance, which the renderer runs as content rather than
/// through a `Do`, is measured as deep as it is drawn too; a page's chain is
/// measured one level deeper than it is drawn, which removes nothing the
/// renderer would have shown.
const MAX_FORM_DEPTH: u32 = 16;

/// One placement of an XObject: the six entries of the transform in force,
/// bit for bit.
///
/// **Bitwise, and deliberately not a tolerance.** Two transforms that differ
/// in the last ulp place a form in two slightly different spots, so they are
/// two placements and each has to be measured against the rectangles; a
/// tolerance that called them one would decide, by arithmetic nobody
/// specified, that a glyph a rectangle covers at one of them need not be cut.
/// Bitwise equality is exact, total and free of that judgement — and it is
/// safe to use for a *cycle guard* only because termination does not rest on
/// it: [`MAX_PLACEMENTS`] bounds how many distinct placements of one object
/// are ever entered, so a matrix that creeps by an ulp a round stops at the
/// cap rather than running forever.
///
/// `+ 0.0` normalises `-0.0` to `0.0` — the same point, two bit patterns —
/// and is exact for every other value, so it costs nothing under ruling 4.
type PlacementKey = [u64; 6];

fn placement_key(m: Matrix) -> PlacementKey {
    [
        (m.a + 0.0).to_bits(),
        (m.b + 0.0).to_bits(),
        (m.c + 0.0).to_bits(),
        (m.d + 0.0).to_bits(),
        (m.e + 0.0).to_bits(),
        (m.f + 0.0).to_bits(),
    ]
}

/// The `/Matrix` of a form that content draws, which its content is drawn under
/// before the transform in force at the `Do` (8.10.2), as the renderer reads it: the
/// first six items of the array, and the identity where one of them is no number.
fn form_matrix(editor: &DocumentEditor, dict: &Dict) -> Matrix {
    first_numbers_at::<6, _>(editor, dict, editor.intern(b"Matrix"))
        .and_then(|numbers| Matrix::from_operands(&numbers))
        .unwrap_or(Matrix::IDENTITY)
}

/// The box of a form, or of the group of a mask, that all it draws is clipped to (8.10.1);
/// none where it has none that holds anything, as the renderer reads it.
fn form_box(editor: &DocumentEditor, dict: &Dict) -> Option<Rect> {
    let own = Rect::read(editor, dict, editor.intern(b"BBox"));
    own.filter(|own| own.x0 < own.x1 && own.y0 < own.y1)
}

/// Cuts one content stream: [`rewrite`], and then again without the paths that go, and
/// with every Type 3 glyph removed whose procedure draws text or an image under a
/// rectangle.
///
/// # A glyph goes whole, and its procedure is seen to afterwards
///
/// 9.6.5: a Type 3 glyph is drawn by running its procedure, and the
/// procedure can show text in a font of its own or draw an image — anywhere,
/// not only inside the box [`Pen::glyph_box`] measures. So every use of such
/// a glyph is measured through its procedure, under the transform the
/// interpreter runs it with ([`draws_under`]), and a use whose procedure
/// draws under a rectangle is **removed whole**, the way a glyph partly under
/// one is.
///
/// Nothing is cut out of the procedure for that. A procedure is the font's: every use of
/// that glyph, on this page and every other, runs the same stream, and what is cut out of
/// it is gone at every one of those. A bitmap face draws each glyph as an inline image a
/// shade larger than its advance, so a rectangle beside a word would blank that letter
/// throughout the document. Removed per use, what goes is what the rectangle covers at that
/// use and nothing else. What the procedure says is still in the font then, and what goes
/// of that is said by all that went on the page together ([`GoneGlyphs`],
/// [`procedures`]).
///
/// A use its own box put under a rectangle is gone after [`rewrite`]
/// whatever its procedure draws, and is measured all the same: what it is drawn by goes
/// with it. That decides nothing about the use, and what the budget cut short of it is
/// named as at any other use ([`Budget`]).
///
/// The stream begins in the state `begins`, whose transform is its own space to its
/// root's.
fn cut_stream(
    editor: &DocumentEditor,
    scope: &Dict,
    content: &[u8],
    frame: &Frame,
    fonts: &HashMap<Vec<u8>, Arc<RunFont>>,
    begins: &Pen,
    warnings: &mut Vec<RedactionWarning>,
) -> StreamPass {
    let sets_mask = |name: &[u8]| frame.gone_by().of_mask(editor, scope, name);
    let is_cell = |name: &[u8]| resolve_tiling_cell(editor, scope, name).is_some();
    let state_font = |name: &[u8]| crate::fonts::font_of_state(editor, scope, name);
    let reserved = ReservedFonts::new(editor);
    let text_font = |name: &[u8]| reserved.get(name);
    let answers = ScopeAnswers {
        sets_mask: &sets_mask,
        is_cell: &is_cell,
        state_font: &state_font,
        state_nib: &|name| nib_of_state(editor, scope, name),
        shading_box: &|name| shading_box(editor, scope, name),
        inline_image: &|image, covered| {
            inline_blanked(editor, frame.readers(), scope, image, covered)
        },
        text_font: &text_font,
    };
    let mut procedures = Procedures::default();
    let mut paths = Paths::default();
    let pass = |procedures: &mut Procedures, paths: &mut Paths| {
        rewrite(
            content,
            frame,
            &[fonts],
            begins,
            procedures,
            paths,
            &answers,
        )
    };
    let first = pass(&mut procedures, &mut paths);
    let paths = paths.found();
    if procedures.found.is_empty() && paths.is_none() {
        return first;
    }
    let measure = Measure {
        editor,
        scopes: vec![scope],
        fonts: vec![fonts],
        frame,
        cells: 0,
        paints: false,
    };
    let of_paint = OnceCell::new();
    let (mut drop, mut gone) = (HashSet::new(), GoneGlyphs::default());
    let mut of_glyphs = Words::default();
    for glyph in &procedures.found {
        // Per use: one glyph's procedures cannot spend another's.
        let mut budget = Budget::of_one_use();
        let mut drawn = procedure_draws_under(&measure, glyph, warnings, &mut budget);
        if !drawn && !glyph.covered && budget.paints_words {
            // What a cell says is under a rectangle where anything is that is painted with
            // it, for all that is known.
            let painted = Measure {
                scopes: measure.scopes.clone(),
                fonts: measure.fonts.clone(),
                frame: of_paint.get_or_init(|| frame.of_all_that_is_painted()),
                paints: true,
                ..measure
            };
            let mut budget = Budget::of_one_use();
            drawn = procedure_draws_under(&painted, glyph, &mut Vec::new(), &mut budget);
        }
        let removed = drawn && !glyph.covered;
        if removed {
            drop.insert(glyph.index);
        }
        let said = std::mem::take(&mut budget.drawn.words);
        if drawn || glyph.covered {
            of_glyphs.loses_all(said);
            gone.takes(budget.drawn, &glyph.font_name);
        } else {
            of_glyphs.join(&said);
        }
        // Named when the use was removed because the measurement could not
        // finish, not because anything was found under a rectangle — wider
        // than asked — and when what its procedure draws went unmeasured
        // past where the budget stopped, in no group named for it, whatever
        // removed the use: what is drawn there was not met, and stays.
        if (removed && budget.spent) || budget.unnamed {
            note(
                warnings,
                RedactionWarning::UnboundedProcedure {
                    font: glyph.font_name.clone(),
                    uses: 1,
                },
            );
        }
    }
    if drop.is_empty() && paths.is_none() {
        let mut first = StreamPass { gone, ..first };
        first.words.join(&of_glyphs);
        return first;
    }
    let mut again = Procedures {
        drop,
        ..Procedures::default()
    };
    let mut last = pass(&mut again, &mut paths.unwrap_or_default());
    // What the paths were judged by was asked in the pass that judged them.
    last.goes_by |= first.goes_by;
    last.gone = gone;
    last.words.join(&of_glyphs);
    last
}

/// How many streams one use of a Type 3 glyph may still run while its
/// procedure is measured, and whether it ran out.
///
/// Nothing a measurement spends is given back: the budget is what bounds the
/// work (ruling 1), so a measurement made only for what a use is drawn by
/// spends it as one that decides the use does, and whatever is
/// measured after the budget is gone is measured against nothing. That is
/// said, never absorbed: a soft mask's group the budget cut short is named
/// ([`RedactionWarning::PatternOrMask`], [`draws_under`]), and anything
/// else it cut short is `unnamed`.
struct Budget {
    /// What the use is drawn by, as far as it was measured.
    drawn: DrawnBy,
    /// Whether anything is painted with a pattern whose cell says something
    /// ([`cell_says`]).
    paints_words: bool,
    left: usize,
    /// The budget ran out, and the answer *covered* was given for that
    /// reason rather than for anything measured.
    spent: bool,
    /// The budget ran out somewhere no group named for it covers: what lay
    /// past that point — a group set there among it — was measured against
    /// nothing and is named by nothing else, so [`cut_stream`] names the use
    /// ([`RedactionWarning::UnboundedProcedure`]) whatever removed it.
    unnamed: bool,
}

impl Budget {
    fn of_one_use() -> Budget {
        Budget {
            drawn: DrawnBy::default(),
            paints_words: false,
            left: MAX_PLACEMENTS,
            spent: false,
            unnamed: false,
        }
    }

    /// Whether the budget is gone, marking that it was found so: a stream
    /// that would run now is measured against nothing.
    fn exhausted(&mut self) -> bool {
        if self.left == 0 {
            self.spent = true;
            self.unnamed = true;
            self.drawn.says = true;
            return true;
        }
        false
    }

    /// Takes one stream, or says the budget is gone and marks that.
    fn take(&mut self) -> bool {
        if self.exhausted() {
            return false;
        }
        self.left -= 1;
        true
    }
}

/// What [`draws_under`] measures in.
struct Measure<'a> {
    editor: &'a DocumentEditor,
    /// The resource dictionaries a name is resolved in, the first that has
    /// it winning: the scope that showed the glyph, and — for a procedure of a
    /// Type 3 font with `/Resources` of its own, which is where this engine's
    /// interpreter runs it — those too, in the order
    /// [`procedure_draws_under`] says.
    scopes: Vec<&'a Dict>,
    /// The fonts the same scopes put in scope, in the same order.
    fonts: Vec<&'a HashMap<Vec<u8>, Arc<RunFont>>>,
    frame: &'a Frame,
    /// How many cells of patterns it is in, inside the glyph.
    cells: u32,
    /// Whether a path counts that is under a rectangle, and what a cell is painted with does
    /// not.
    paints: bool,
}

/// Whether one use of a Type 3 glyph draws under a rectangle, its procedure
/// measured where either reader of 9.6.5 runs it.
///
/// 9.6.5 (Table 112) puts a procedure's resources in the font's own
/// `/Resources`, and this engine's interpreter runs it there where the font has
/// them; a reader may run it in the scope that shows the glyph. So a font with
/// `/Resources` of its own has each procedure measured twice — names
/// resolved in the enclosing scope first and then the font's, and then the
/// other way round — and a use either measurement finds under a rectangle
/// is removed: a name only one scope has resolves in both passes, and a
/// name the two bind differently is measured as each binds it.
///
/// The second pass reads the same names as the first, so a warning it
/// raises for a cause and a resource the first already named is dropped
/// rather than counted twice. It runs even when the first decided the use:
/// what the font's own resources bind is met there and nowhere else, and
/// goes with the use ([`GoneGlyphs`]).
///
/// The first pass is held one stream short of the budget, so the second
/// always reads the procedure itself — a group it sets there is measured,
/// or named as measured against nothing — rather than finding the budget
/// gone and leaving the whole of what the font's own resources bind unread
/// ([`Budget::unnamed`]).
fn procedure_draws_under(
    measure: &Measure<'_>,
    glyph: &GlyphUse,
    warnings: &mut Vec<RedactionWarning>,
    budget: &mut Budget,
) -> bool {
    let content = &glyph.procedure.content;
    budget.drawn.procedures.insert(glyph.procedure.stream);
    let Some(own) = glyph.font.own.as_ref() else {
        return draws_under(measure, content, &glyph.begins, warnings, budget);
    };
    let own_fonts = glyph
        .font
        .own_fonts
        .get_or_init(|| fonts_in(measure.editor, own));

    let mut scopes = measure.scopes.clone();
    scopes.push(own);
    let mut fonts = measure.fonts.clone();
    fonts.push(own_fonts);
    let enclosing = Measure {
        scopes,
        fonts,
        ..*measure
    };
    let reserve = budget.left.min(1);
    budget.left -= reserve;
    let begins = &glyph.begins;
    let first = draws_under(&enclosing, content, begins, warnings, budget);
    budget.left += reserve;
    // Whether the answer is already one given for want of budget; a second
    // pass run only to name what it finds decides nothing, so the budget it
    // spends does not make the answer that. What it leaves unmeasured is
    // still said (`unnamed` is not put back).
    let spent = budget.spent;

    let mut scopes = vec![own];
    scopes.extend(measure.scopes.iter().copied());
    let mut fonts = vec![own_fonts];
    fonts.extend(measure.fonts.iter().copied());
    let theirs = Measure {
        scopes,
        fonts,
        ..*measure
    };
    let mut more = Vec::new();
    let drawn = draws_under(&theirs, content, begins, &mut more, budget);
    if first {
        budget.spent = spent;
    }
    for warning in more {
        if !warnings.iter().any(|w| w.same_cause(&warning)) {
            note(warnings, warning);
        }
    }
    first || drawn
}

/// Whether content that is drawn in the state `begins` puts text or an image under
/// a rectangle. Measured only: nothing is written.
///
/// Text and inline images are what [`rewrite`] measures; an XObject is
/// followed as the walk follows one — an image by its unit square, a form
/// into its content — and a Type 3 glyph the content shows into its own
/// procedure. A cell it paints with is asked what it says, wherever it is
/// ([`cell_says`]).
///
/// Every stream run spends one of `budget`, which [`cut_stream`] sets to
/// [`MAX_PLACEMENTS`] for each use of a glyph: procedures that show glyphs
/// whose procedures show glyphs branch at every level, a procedure can show
/// its own glyph, and either would otherwise make the work exponential or
/// endless. The budget is per use rather than per stream because a page of a
/// benign two-level face — a glyph whose procedure draws a form, or shows a
/// word in another Type 3 face — spends a few runs on every use, and a budget
/// for the stream would run out a few dozen uses in and remove every use
/// after (`every_use_of_a_glyph_has_a_budget_of_its_own`: two runs a use, so
/// thirty-two). Past it the answer is *yes*, the direction that removes a
/// glyph rather than leaving one, and `budget` records that it was spent so
/// [`cut_stream`] can name the use ([`RedactionWarning::UnboundedProcedure`]);
/// only a face that recurses ever reaches it.
///
/// Once the answer is *yes* nothing decides more, but what the content
/// draws is still followed, because it goes with the use as well
/// ([`Budget::drawn`]): every form, soft mask's group, cell and glyph
/// procedure, whatever comes before it in the content.
///
/// A group the budget cut short is named, measured against nothing as
/// it was ([`Budget`]): what it draws was not met.
fn draws_under(
    measure: &Measure<'_>,
    content: &[u8],
    begins: &Pen,
    warnings: &mut Vec<RedactionWarning>,
    budget: &mut Budget,
) -> bool {
    if !budget.take() {
        return true;
    }

    let sets_mask = |name: &[u8]| {
        let mut scopes = measure.scopes.iter();
        let gone_by = measure.frame.gone_by();
        scopes.find_map(|scope| gone_by.of_mask(measure.editor, scope, name))
    };
    let state_font = |name: &[u8]| {
        measure
            .scopes
            .iter()
            .find_map(|scope| crate::fonts::font_of_state(measure.editor, scope, name))
    };
    let is_cell = |name: &[u8]| {
        let mut scopes = measure.scopes.iter();
        scopes.any(|scope| resolve_tiling_cell(measure.editor, scope, name).is_some())
    };
    // Only where a path of it is looked at.
    let of_paths = || measure.scopes.iter().filter(|_| measure.paints);
    let state_nib = |name: &[u8]| {
        let mut nibs = of_paths().map(|scope| nib_of_state(measure.editor, scope, name));
        let nib = nibs.find(|nib| nib.iter().any(Option::is_some));
        nib.unwrap_or_default()
    };
    let box_of_shading =
        |name: &[u8]| of_paths().find_map(|scope| shading_box(measure.editor, scope, name));
    let reserved = ReservedFonts::new(measure.editor);
    let text_font = |name: &[u8]| reserved.get(name);
    let answers = ScopeAnswers {
        sets_mask: &sets_mask,
        is_cell: &is_cell,
        state_font: &state_font,
        state_nib: &state_nib,
        shading_box: &box_of_shading,
        // The use goes, and none of it is written.
        inline_image: &|_, _| Some(Vec::new()),
        text_font: &text_font,
    };
    let (mut procedures, mut paths) = (Procedures::default(), Paths::default());
    let StreamPass {
        report: pass,
        uses,
        shows_text,
        words,
        ..
    } = rewrite(
        content,
        measure.frame,
        &measure.fonts,
        begins,
        &mut procedures,
        &mut paths,
        &answers,
    );
    for warning in pass.warnings {
        note(warnings, warning);
    }
    budget.drawn.says |= shows_text;
    budget.drawn.words.join(&words);
    let mut drawn = pass.glyphs > 0 || pass.images > 0;
    drawn |= measure.paints && paths.found().is_some();

    for XObjectUse { named, pen } in &uses {
        let (name, is_mask) = (&named.name, named.way == Way::Masks);
        if named.way == Way::Cell {
            if !measure.paints {
                budget.paints_words |= cell_says(measure, name, warnings, budget);
            }
            continue;
        }
        let resolved = measure.scopes.iter().find_map(|scope| {
            if is_mask {
                resolve_mask_group(measure.editor, scope, name)
            } else {
                resolve_xobject(measure.editor, scope, name)
            }
        });
        let Some((reference, dict)) = resolved else {
            continue;
        };
        budget.drawn.streams.insert(reference);
        let subtype =
            Resolve::resolve_key(measure.editor, &dict, measure.editor.intern(b"Subtype"))
                .as_name()
                .and_then(|n| measure.editor.document().name_bytes(n));
        // Once the answer is yes, what is measured is measured only to name
        // what it paints with, so the budget it spends does not make the
        // answer one given for want of budget.
        let decided = drawn;
        let spent = budget.spent;
        // What a group's own measurement leaves unmeasured is the group's,
        // and naming the group says it; the flag is put back after.
        let unnamed = budget.unnamed;
        if is_mask {
            budget.unnamed = false;
        }
        let found = match subtype.as_deref() {
            // An image paints with nothing, so after the answer it has
            // nothing left to say.
            Some(b"Image") => {
                budget.drawn.says = true;
                !decided && !measure.frame.goes_of_image(pen).is_nothing()
            }
            Some(b"Form") => {
                // With no stream left the form is measured against nothing,
                // as `draws_under` would say, without decoding it or loading
                // its fonts: every form after the answer is followed now, and
                // a stream of four thousand `Do`s would otherwise decode and
                // load them all for nothing. A form whose stream does not
                // decode draws nothing; neither is a `continue`, so a
                // group's flag is put back below.
                let content = if budget.exhausted() {
                    None
                } else {
                    Some(measure.editor.stream_bytes(reference))
                };
                match content {
                    None => true,
                    Some(None) => false,
                    Some(Some(inner_content)) => {
                        // 8.10.1, as the walk reads it: the form's own
                        // resources, or the scopes that drew it.
                        let own = Resolve::resolve_key(measure.editor, &dict, Name::RESOURCES)
                            .as_dict()
                            .cloned();
                        let begins = &pen.within(form_matrix(measure.editor, &dict), None);
                        match &own {
                            Some(resources) => {
                                let fonts = fonts_in(measure.editor, resources);
                                let inner = Measure {
                                    scopes: vec![resources],
                                    fonts: vec![&fonts],
                                    ..*measure
                                };
                                draws_under(&inner, &inner_content, begins, warnings, budget)
                            }
                            None => draws_under(measure, &inner_content, begins, warnings, budget),
                        }
                    }
                }
            }
            _ => false,
        };
        if is_mask {
            // A mask's group is the procedure's, as what the procedure shows
            // is: the use goes, and what the group says is taken out with what
            // the procedure does ([`GoneGlyphs`]). One the budget cut short may
            // draw anything that was not met, and is named.
            if budget.unnamed {
                note(
                    warnings,
                    RedactionWarning::PatternOrMask {
                        resource: name.clone(),
                    },
                );
            }
            budget.unnamed = unnamed;
        }
        if found {
            drawn = true;
        }
        if decided {
            budget.spent = spent;
        }
    }

    // A glyph this content shows draws what its procedure draws, measured
    // the same way: after the answer, only for what it is drawn by.
    for glyph in &procedures.found {
        let decided = drawn;
        let spent = budget.spent;
        if procedure_draws_under(measure, glyph, warnings, budget) {
            drawn = true;
        }
        if decided {
            budget.spent = spent;
        }
    }
    drawn
}

/// Where an annotation's dictionary is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AnnotationAt {
    /// An object of its own, which is how nearly every file writes one.
    Object(ObjRef),
    /// Written into `/Annots` itself, at this index.
    Inline(usize),
}

impl AnnotationAt {
    fn object(self) -> Option<ObjRef> {
        match self {
            AnnotationAt::Object(object) => Some(object),
            AnnotationAt::Inline(_) => None,
        }
    }
}

/// One appearance stream an annotation on the page can show, and where
/// 12.5.5 puts it.
pub(crate) struct AppearanceAt {
    annotation: AnnotationAt,
    /// The annotation's dictionary as the walk read it, which is where an
    /// inline one is edited from.
    annotation_dict: Dict,
    /// `N`, `R` or `D`.
    key: &'static [u8],
    /// The state, when the entry is a dictionary of them.
    state: Option<Name>,
    pub(crate) stream: ObjRef,
    /// The stream's dictionary.
    pub(crate) dict: Dict,
    /// The form's own `/Matrix`, as an appearance is drawn by it.
    matrix: Matrix,
    /// 12.5.5's matrix **A**: what maps the form's space, after its own
    /// `/Matrix`, onto the page. The walk composes the two, as it does for any
    /// form.
    fit: Matrix,
    /// The `/Rect` that is, whose upper left corner is what the flags leave in place.
    rect: Rect,
    /// The annotation's, as the renderer reads them ([`flags_of`]).
    flags: AnnotationFlags,
}

impl AppearanceAt {
    /// Where it is seen after `fit` on a page that is shown turned by `rotation`: where
    /// `/Rect` puts it, as a viewer that reads no flags has it, and, where it stays upright
    /// (12.5.3, `/NoRotate`), turned as the renderer turns it ([`Placement::matrix`]).
    fn views(&self, rotation: u16) -> Vec<Matrix> {
        let turned = Placement::new(1.0, rotation);
        let turned = turned.matrix(self.rect, false, self.flags.no_rotate());
        let turned = turned.map(|turned| Matrix {
            a: turned.a,
            b: turned.b,
            c: turned.c,
            d: turned.d,
            e: turned.e,
            f: turned.f,
        });
        std::iter::once(Matrix::IDENTITY).chain(turned).collect()
    }

    /// The point about which it is seen at every size there is, each the one it has at one
    /// magnification, where it keeps its own at all of them (12.5.3, `/NoZoom`).
    fn seen_about(&self) -> Option<(f64, f64)> {
        let is_kept = self.flags.no_zoom();
        is_kept.then(|| Placement::pivot(self.rect))
    }
}

/// Every appearance stream every annotation on a page can show, read through
/// the editor.
///
/// All of `/N`, `/R` and `/D`, and every state of each — not only the one
/// `/AS` selects, because a viewer switches states with no edit to the file,
/// and the state that is off today draws tomorrow. An annotation without a
/// `/Rect` enclosing any area, or an appearance whose `/BBox` 12.5.5 cannot
/// fit onto it, is drawn nowhere by this engine's renderer
/// (`annots::prepare`) and is not measured either.
pub(crate) fn appearances_on(editor: &DocumentEditor, page: ObjRef) -> Vec<AppearanceAt> {
    let mut out = Vec::new();
    let Some(Object::Dict(page)) = editor.get(page) else {
        return out;
    };
    let annots = Resolve::resolve_key(editor, &page, editor.intern(b"Annots"));
    let Some(entries) = annots.as_array() else {
        return out;
    };

    for (index, entry) in entries.iter().enumerate() {
        let at = match editor.object_named(entry) {
            Some(object) => AnnotationAt::Object(object),
            None => AnnotationAt::Inline(index),
        };
        let annotation = Resolve::resolve(editor, entry);
        let Some(annotation) = annotation.as_dict().cloned() else {
            continue;
        };
        let rect = Rect::read(editor, &annotation, editor.intern(b"Rect"));
        let Some(rect) = rect.filter(|r| !r.is_empty()) else {
            continue;
        };
        let ap = Resolve::resolve_key(editor, &annotation, editor.intern(b"AP"));
        let Some(ap) = ap.as_dict() else {
            continue;
        };
        let flags = flags_of(editor, &annotation);

        for key in [b"N".as_slice(), b"R", b"D"] {
            let Some(value) = ap.get(editor.intern(key)) else {
                continue;
            };
            for (state, stream) in streams_of(editor, value) {
                let Some(dict) = editor.get(stream).and_then(|o| o.as_dict().cloned()) else {
                    continue;
                };
                let Some((matrix, fit)) = appearance_fit(editor, &dict, rect) else {
                    continue;
                };
                out.push(AppearanceAt {
                    annotation: at,
                    annotation_dict: annotation.clone(),
                    key,
                    state,
                    stream,
                    dict,
                    matrix,
                    fit,
                    rect,
                    flags,
                });
            }
        }
    }
    out
}

/// The `/Matrix` of the appearance `form`, and 12.5.5's matrix **A**, as
/// `annots::fit` computes it for the renderer: the form's `/BBox` carried
/// through that `/Matrix`, and the axis-aligned box of the result scaled and
/// moved onto `/Rect`. The box and the `/Matrix` are the renderer's too
/// ([`form_space`]).
///
/// `None` where the renderer draws nothing: a box with no extent, or one
/// that is not finite. A form with no `/BBox` has nothing to fit and is drawn
/// where its own matrix puts it, so **A** is the identity.
fn appearance_fit(editor: &DocumentEditor, form: &Dict, rect: Rect) -> Option<(Matrix, Matrix)> {
    let (bbox, [a, b, c, d, e, f]) = form_space(editor, form);
    let matrix = Matrix { a, b, c, d, e, f };
    let Some(bbox) = bbox else {
        return Some((matrix, Matrix::IDENTITY));
    };
    if bbox.is_empty() {
        return None;
    }
    let corners = [
        matrix.apply(bbox.x0, bbox.y0),
        matrix.apply(bbox.x1, bbox.y0),
        matrix.apply(bbox.x1, bbox.y1),
        matrix.apply(bbox.x0, bbox.y1),
    ];
    if corners
        .iter()
        .any(|(x, y)| !x.is_finite() || !y.is_finite())
    {
        return None;
    }
    let (mut x0, mut y0) = corners[0];
    let (mut x1, mut y1) = corners[0];
    for (x, y) in corners {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    let (dx, dy) = (x1 - x0, y1 - y0);
    if dx <= f64::EPSILON || dy <= f64::EPSILON {
        return None;
    }
    let sx = (rect.x1 - rect.x0) / dx;
    let sy = (rect.y1 - rect.y0) / dy;
    let onto_rect = Matrix {
        a: sx,
        b: 0.0,
        c: 0.0,
        d: sy,
        e: rect.x0 - x0 * sx,
        f: rect.y0 - y0 * sy,
    };
    Some((matrix, onto_rect))
}

/// Has the annotations on `page` show each of `copies` in place of the appearance beside
/// it, and hands back what was written.
///
/// The annotation's `/AP` is written as a direct dictionary of its own — and
/// the state dictionary under it, when the entry is one — because either may
/// be an object other annotations share, none of which draws the copy. An annotation
/// written into `/Annots` itself rather than as an object is edited where it sits.
pub(crate) fn show_instead(
    editor: &mut DocumentEditor,
    page: ObjRef,
    copies: &[(AppearanceAt, ObjRef)],
) -> Vec<ObjRef> {
    let mut edited: Vec<(AnnotationAt, Dict)> = Vec::new();
    let mut slots: HashMap<AnnotationAt, usize> = HashMap::new();
    for (appearance, copy) in copies {
        let slot = match slots.get(&appearance.annotation) {
            Some(slot) => *slot,
            None => {
                let dict = match appearance.annotation {
                    AnnotationAt::Object(r) => editor.get(r).and_then(|o| o.as_dict().cloned()),
                    AnnotationAt::Inline(_) => Some(appearance.annotation_dict.clone()),
                };
                let Some(dict) = dict else {
                    continue;
                };
                slots.insert(appearance.annotation, edited.len());
                edited.push((appearance.annotation, dict));
                edited.len() - 1
            }
        };
        let Some((_, annotation)) = edited.get_mut(slot) else {
            continue;
        };

        let ap_key = editor.intern(b"AP");
        let key = editor.intern(appearance.key);
        let mut ap = Resolve::resolve_key(editor, annotation, ap_key)
            .as_dict()
            .cloned()
            .unwrap_or_default();
        match appearance.state {
            None => {
                ap.insert(key, Object::Ref(*copy));
            }
            Some(state) => {
                let mut states = Resolve::resolve_key(editor, &ap, key)
                    .as_dict()
                    .cloned()
                    .unwrap_or_default();
                states.insert(state, Object::Ref(*copy));
                ap.insert(key, Object::Dict(states));
            }
        }
        annotation.insert(ap_key, Object::Dict(ap));
    }
    put_annotations(editor, page, edited)
}

/// Writes the annotations `edited` of the page `page` where each is, and returns the objects
/// that were written.
fn put_annotations(
    editor: &mut DocumentEditor,
    page: ObjRef,
    edited: Vec<(AnnotationAt, Dict)>,
) -> Vec<ObjRef> {
    let mut written = Vec::new();
    let mut inline = Vec::new();
    for (at, annotation) in edited {
        match at {
            AnnotationAt::Object(object) => {
                editor.put_stated(object, Object::Dict(annotation));
                written.push(object);
            }
            AnnotationAt::Inline(index) => inline.push((index, annotation)),
        }
    }
    if inline.is_empty() {
        return written;
    }
    let key = editor.intern(b"Annots");
    let Some(Object::Dict(mut dict)) = editor.get(page) else {
        return written;
    };
    let stated = dict.get(key).cloned().unwrap_or(Object::Null);
    let object = editor.object_named(&stated);
    let Some(mut items) = editor.resolve(&stated).as_array().map(<[Object]>::to_vec) else {
        return written;
    };
    for (index, annotation) in inline {
        if let Some(slot) = items.get_mut(index) {
            *slot = Object::Dict(annotation);
        }
    }
    // Where the array is.
    let holder = object.unwrap_or(page);
    match object {
        Some(array) => editor.put_stated(array, Object::Array(items)),
        None => {
            dict.insert(key, Object::Array(items));
            editor.put_stated(page, Object::Dict(dict));
        }
    }
    written.push(holder);
    written
}

/// A stream dictionary made fit for bytes this module wrote.
///
/// [`StreamData::data`] is the stream's *encoded* bytes, and what a rewrite
/// hands over is plain operators. So every key that describes an encoding the
/// data is no longer in goes (7.3.8.2, Table 5): `/Filter` and `/DecodeParms`,
/// which the engine reads as Table 6's `/DP` too,
/// `/DL` (the decoded length of bytes that are gone), `/Length` (the writer
/// computes it), and the three external-file keys `/F`, `/FFilter` and
/// `/FDecodeParms`, since the data now lives in the stream rather than in a
/// file they name. Everything else — `/BBox`, `/Matrix`, `/Resources`,
/// `/Group` — is the form's and stays.
pub(crate) fn plain_stream_dict(editor: &DocumentEditor, dict: &Dict) -> Dict {
    let encoding: Vec<Name> = [
        b"Filter".as_slice(),
        b"DecodeParms",
        b"DP",
        b"DL",
        b"Length",
        b"F",
        b"FFilter",
        b"FDecodeParms",
    ]
    .iter()
    .map(|key| editor.intern(key))
    .collect();
    dict.iter()
        .filter(|(key, _)| !encoding.contains(key))
        .cloned()
        .collect()
}

/// The reference and dictionary a resource name selects from `/XObject`.
///
/// The caller supplies the resource dictionary that is *in scope*, which is
/// the whole correctness condition here: `/Im0` is the commonest name there is, and
/// looked up in the resources of another page it is another page's image.
fn resolve_xobject(
    editor: &DocumentEditor,
    resources: &Dict,
    name: &[u8],
) -> Option<(ObjRef, Dict)> {
    // Through the editor, like every read here: an XObject a redaction has
    // already rewritten is the editor's, not the file's.
    let table = Resolve::resolve_key(editor, resources, editor.intern(b"XObject"));
    let reference = table.as_dict()?.get_ref(editor.intern(name))?;
    let object = editor.get(reference)?;
    Some((reference, object.as_dict()?.clone()))
}

/// Writes at `reference` a single blank sample, as the image `dict` was of.
///
/// The samples are what has to go, so the stream is rewritten rather than
/// covered: a rectangle painted over a photograph removes nothing, and the
/// original bytes stay in the file for anyone who decompresses it.
fn scrub_image(editor: &mut DocumentEditor, reference: ObjRef, dict: &Dict) {
    // 8.9.6.2, and 8.9.6.3, 8.9.6.4, 11.6.5.3 and 11.6.5.2: a stencil, and an image that is
    // masked, by another or by its own.
    let value = |key: &[u8]| editor.resolve_key(dict, editor.intern(key));
    let is_masked = |key: &&[u8]| !matches!(*value(key), Object::Null | Object::Name(_));
    let is_seen_through = value(b"ImageMask").as_bool() == Some(true)
        || [b"SMask".as_slice(), b"Mask"].iter().any(is_masked)
        || value(b"SMaskInData").as_int().is_some_and(|own| own > 0);

    let mut replacement = Dict::new();
    replacement.insert(Name::TYPE, Object::Name(editor.intern(b"XObject")));
    replacement.insert(
        editor.intern(b"Subtype"),
        Object::Name(editor.intern(b"Image")),
    );
    replacement.insert(editor.intern(b"Width"), Object::Int(1));
    replacement.insert(editor.intern(b"Height"), Object::Int(1));

    // Nothing else carries over — no /Filter, no /DecodeParms, no /SMask, no
    // /Decode. Every one of them describes bytes that no longer exist.
    if is_seen_through {
        // A blank sample would hide what is behind it. And a stencil keeps its flag: one
        // carrying a colour space is malformed, and a viewer may reject the page over it.
        replacement.insert(editor.intern(b"ImageMask"), Object::Bool(true));
        replacement.insert(editor.intern(b"BitsPerComponent"), Object::Int(1));
        editor.put_stream(
            reference,
            StreamData {
                dict: replacement,
                // A set bit paints nothing (8.9.6.2).
                data: vec![0x80],
            },
        );
        return;
    }

    replacement.insert(editor.intern(b"BitsPerComponent"), Object::Int(8));
    replacement.insert(
        editor.intern(b"ColorSpace"),
        Object::Name(editor.intern(b"DeviceGray")),
    );
    editor.put_stream(
        reference,
        StreamData {
            dict: replacement,
            data: vec![0xFF],
        },
    );
}

/// A name a rewritten stream draws something by, and everywhere it says it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Named {
    /// How it draws: a `Do` of an XObject, a `gs` whose state sets a soft mask
    /// ([`resolve_mask_group`]), or a `scn` or `SCN` that selects a tiling pattern.
    way: Way,
    /// The name, in `/XObject`, `/ExtGState` or `/Pattern`.
    name: Vec<u8>,
    /// Where the rewritten stream wrote it, `/` included, so that it can be pointed at a
    /// copy of what it draws afterwards.
    at: Vec<Range<usize>>,
}

/// One thing a stream draws, and the state it is drawn in.
struct XObjectUse {
    named: Named,
    /// Its transform maps the XObject's space to its root's — for a `gs`,
    /// it is the one its mask's group is drawn under, before the group's own
    /// `/Matrix` (11.6.5.2: the group is drawn *now*, at the `gs`). A pattern's cell is
    /// drawn in none of the stream's (8.7.2, 8.7.3.1), and has the first in force where it
    /// was selected.
    pen: Pen,
}

/// What one pass of [`rewrite`] follows: every `Do`, every `gs` whose
/// graphics state sets a soft mask, under the one bound
/// [`MAX_XOBJECT_USES`], and as many tiling patterns. Everything it holds but the places
/// of what it recorded is held per use, so nothing else in
/// it outgrows that bound however long the stream (ruling 1).
struct Followed<'a> {
    uses: Vec<XObjectUse>,
    /// The name of every `gs` recorded, the transform and what else its group can go by, and
    /// which use it is, so that a state set again where it was set before is one placement
    /// of its mask. Entered only beside a use, so it holds no more than `uses` does.
    states: HashMap<(Vec<u8>, PlacementKey, StateKey), usize>,
    /// Which use each tiling pattern is, by its name: 8.7.2 anchors its lattice to the
    /// stream, so it is one placement wherever the stream selects it.
    cells: HashMap<Vec<u8>, usize>,
    /// Whether a state name sets a soft mask, asked of `sets_mask` once each
    /// while there are few enough names to remember; past that a name is
    /// asked every time, which costs a lookup and not memory.
    masking: HashMap<Vec<u8>, Option<Parts>>,
    /// Whether the graphics state a `gs` names sets a mask whose group the
    /// walk would enter ([`resolve_mask_group`]), and what that can go by: the stream's
    /// resources are the caller's, and [`rewrite`] has none.
    sets_mask: &'a dyn Fn(&[u8]) -> Option<Parts>,
    /// Whether a pattern is a tiling one ([`resolve_tiling_cell`]).
    is_cell: &'a dyn Fn(&[u8]) -> bool,
    /// The use the operation being read is.
    current: Option<usize>,
    /// `Do`s, mask states and patterns past the bound, written back and not followed.
    unfollowed: usize,
}

impl<'a> Followed<'a> {
    fn new(
        sets_mask: &'a dyn Fn(&[u8]) -> Option<Parts>,
        is_cell: &'a dyn Fn(&[u8]) -> bool,
    ) -> Followed<'a> {
        Followed {
            uses: Vec::new(),
            states: HashMap::new(),
            cells: HashMap::new(),
            masking: HashMap::new(),
            sets_mask,
            is_cell,
            current: None,
            unfollowed: 0,
        }
    }

    /// Records a `Do` of `name` in the state `pen`, or counts it unfollowed past
    /// the bound.
    fn xobject(&mut self, name: &[u8], pen: &Pen) {
        self.current = self.record(Way::Invoked, name, pen);
    }

    /// Records a `gs` of `name` in the state `pen` when it sets a soft mask
    /// and was not recorded already where the mask's group draws the same, or counts it
    /// unfollowed past the bound.
    ///
    /// A state that sets no mask draws nothing, and is not a use: recorded
    /// as one, every `gs` at a distinct transform — an alpha set per object
    /// — would spend the bound the `Do`s share.
    fn state(&mut self, name: &[u8], pen: &Pen) {
        let Some(parts) = self.sets_mask(name) else {
            return;
        };
        let key = (name.to_vec(), placement_key(pen.ctm), state_key(pen, parts));
        self.current = self.states.get(&key).copied();
        if self.current.is_some() {
            return;
        }
        self.current = self.record(Way::Masks, name, pen);
        if let Some(at) = self.current {
            self.states.insert(key, at);
        }
    }

    /// Records that the stream paints with the pattern `name`, where that is a tiling
    /// one.
    fn pattern(&mut self, name: &[u8], pen: &Pen) {
        self.current = self.cells.get(name).copied();
        if self.current.is_some() || !(self.is_cell)(name) {
            return;
        }
        if self.cells.len() >= MAX_XOBJECT_USES {
            self.unfollowed = self.unfollowed.saturating_add(1);
            return;
        }
        self.current = Some(self.uses.len());
        self.cells.insert(name.to_vec(), self.uses.len());
        self.push(Way::Cell, name, pen);
    }

    /// The use a `Do` or a `gs` is, where there is room for another.
    fn record(&mut self, way: Way, name: &[u8], pen: &Pen) -> Option<usize> {
        if self.uses.len() - self.cells.len() >= MAX_XOBJECT_USES {
            self.unfollowed = self.unfollowed.saturating_add(1);
            return None;
        }
        self.push(way, name, pen);
        Some(self.uses.len() - 1)
    }

    fn push(&mut self, way: Way, name: &[u8], pen: &Pen) {
        let named = Named {
            way,
            name: name.to_vec(),
            at: Vec::new(),
        };
        let pen = pen.clone();
        self.uses.push(XObjectUse { named, pen });
    }

    /// Has the operation being read written its name at `at`, where it is a use.
    fn written(&mut self, at: Range<usize>) {
        let used = self.current.take().and_then(|used| self.uses.get_mut(used));
        if let Some(used) = used {
            used.named.at.push(at);
        }
    }

    fn sets_mask(&mut self, name: &[u8]) -> Option<Parts> {
        if let Some(&known) = self.masking.get(name) {
            return known;
        }
        let answer = (self.sets_mask)(name);
        if self.masking.len() < MAX_XOBJECT_USES {
            self.masking.insert(name.to_vec(), answer);
        }
        answer
    }
}

/// The text state needed to place a glyph: everything in 9.4.4's displacement
/// formula, and nothing else.
///
/// Positions live in **unscaled text space** — the space the text matrix maps
/// *out of*. That is the run's own frame: `along` is how far the pen has
/// walked along the run's own axis, whatever direction that axis points on
/// the page, and the glyph box's other two sides are measured across it in
/// the same units. A `TJ` displacement is defined in exactly this space
/// (9.4.3), which is why a rewritten run needs no new matrix of its own.
///
/// **The axis is the font's writing mode** (9.7.4.3). Horizontal text walks
/// text-space x, by `w0` and the horizontal scale; vertical text walks
/// text-space y, by `/W2`'s `w1`, which is signed — negative, down the page —
/// and has no horizontal scale in it. A `TJ` number displaces along the same
/// axis in both. One number therefore carries both, and [`Pen::vertical`]
/// says which axis it is.
///
/// The rest of the state a `q` saves (8.4.2) and the two text matrices, which it does not
/// (9.4.1), are one here ([`Pen::restore`]).
#[derive(Clone)]
struct Pen {
    /// How far along the run's axis the pen has walked since the text matrix
    /// was last set, in unscaled text space: text-space x for horizontal
    /// writing, text-space y for vertical.
    along: f64,
    /// The text matrix, `T_m` (9.4.2).
    text: Matrix,
    /// The text line matrix, `T_lm`. `Td`, `TD` and `T*` are relative to
    /// this one rather than to `text`, which is why both are carried.
    line: Matrix,
    /// The transformation matrix in force, whole.
    ///
    /// A redaction rectangle is given in *page* space, so content drawn under
    /// a `cm` has to be mapped into it. Ignoring the transform measures every
    /// glyph in the wrong space: `q 2 0 0 2 0 0 cm` halves every computed
    /// position, so the rectangle covers the wrong half of the line.
    ctm: Matrix,
    /// The font in force, when the `Tf` named one in scope.
    font: Option<Arc<RunFont>>,
    /// The resource name the last `Tf` gave, whether or not it resolved.
    ///
    /// Carried so that a refusal can name the font a caller would have to go
    /// and look at, including the case where the name resolved to nothing.
    font_name: Vec<u8>,
    size: f64,
    char_spacing: f64,
    word_spacing: f64,
    horizontal_scale: f64,
    leading: f64,
    rise: f64,
    /// How glyphs are painted, and whether they are a clip (9.3.6).
    mode: TextRenderMode,
    /// What lines are drawn with.
    nib: Nib,
    /// A box that all is in that the clip lets be seen, in the root's space; none where that
    /// is nothing.
    clip: Option<Bounds>,
    /// What becomes of the paths. It is none of the renderer's state: it changes with what
    /// is drawn, from the stream of the page to the group of a mask.
    art: LineArtMode,
    /// What of it the stream has set itself, and does not have of the state it began in.
    own: Parts,
    /// Whether the stream is run where another draws it. An `ET` that ends no text object of
    /// that stream does nothing there, and at a root it ends what was shown so far.
    is_inner: bool,
}

impl Default for Pen {
    fn default() -> Pen {
        Pen {
            along: 0.0,
            text: Matrix::IDENTITY,
            line: Matrix::IDENTITY,
            ctm: Matrix::IDENTITY,
            font: None,
            font_name: Vec::new(),
            size: 0.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            horizontal_scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            mode: TextRenderMode::Fill,
            nib: Nib::default(),
            clip: Some(EVERYWHERE),
            art: LineArtMode::Keep,
            own: Parts::NONE,
            is_inner: false,
        }
    }
}

impl Pen {
    /// The state a stream begins in that is drawn in this one, whose space `matrix` maps
    /// into the one in force, and which is clipped to the box `own` there (8.10.1): this, but
    /// for the transform and the clip. A transform that would be no number changes nothing,
    /// as when it is drawn.
    fn within(&self, matrix: Matrix, own: Option<Rect>) -> Pen {
        let ctm = matrix.then(self.ctm);
        let ctm = if ctm.is_finite() { ctm } else { self.ctm };
        let own = own.and_then(|Rect { x0, y0, x1, y1 }| {
            bounds_of(corners([x0, y0, x1, y1]).map(|(x, y)| ctm.apply(x, y)))
        });
        let clip = match own {
            Some(own) => self.clip.and_then(|clip| meet(clip, own)),
            None => self.clip,
        };
        Pen {
            ctm,
            clip,
            own: Parts::NONE,
            is_inner: true,
            ..self.clone()
        }
    }

    /// The state that a `Q` brings back, `saved`, with the text matrices as they are.
    fn restore(&mut self, saved: Pen) {
        let own = saved.own.but(Parts::MATRICES) | self.own.of(Parts::MATRICES);
        *self = Pen {
            along: 0.0,
            text: self.text_matrix(),
            line: self.line,
            own,
            ..saved
        };
    }

    /// Sets the number `part` to `value`, where that is one.
    fn set(&mut self, part: Parts, value: Option<f64>) {
        let Some(value) = value else {
            return;
        };
        let parameter = match part {
            Parts::CHAR_SPACING => &mut self.char_spacing,
            Parts::WORD_SPACING => &mut self.word_spacing,
            Parts::SCALE => &mut self.horizontal_scale,
            Parts::LEADING => &mut self.leading,
            Parts::RISE => &mut self.rise,
            _ => return,
        };
        *parameter = value;
        self.own |= part;
    }

    /// Sets what `part` is of what lines are drawn with to `value`, where that is one it
    /// can be (8.4.3).
    fn set_nib(&mut self, part: Parts, value: Option<f64>) {
        let Some(value) = value.filter(|value| value.is_finite()) else {
            return;
        };
        let nib = &mut self.nib;
        match part {
            Parts::WIDTH if value >= 0.0 => nib.width = value,
            Parts::CAP => nib.cap = LineCap::from_operand(value),
            Parts::JOIN => nib.join = LineJoin::from_operand(value),
            Parts::MITER_LIMIT if value >= 1.0 => nib.miter_limit = value,
            _ => return,
        }
        self.own |= part;
    }

    /// The text matrix where the pen is now.
    fn text_matrix(&self) -> Matrix {
        let walked = match self.vertical() {
            true => Matrix::translate(0.0, self.along),
            false => Matrix::translate(self.along, 0.0),
        };
        walked.then(self.text)
    }

    /// Has `font` in force, by `name` and in `size`. The pen stays where it is, on the axis
    /// that the font writes along.
    fn set_font(&mut self, name: Vec<u8>, font: Option<Arc<RunFont>>, size: f64) {
        self.text = self.text_matrix();
        self.along = 0.0;
        (self.font_name, self.font, self.size) = (name, font, size);
        self.own |= Parts::FONT;
    }

    /// Both text matrices are `line`.
    fn set_line(&mut self, line: Matrix) {
        (self.line, self.text, self.along) = (line, line, 0.0);
        self.own |= Parts::MATRICES;
    }

    /// Starts a new line at an offset from the current one, per `Td`.
    ///
    /// 9.4.2: relative to the text **line** matrix, not the text matrix, so
    /// the displacement a showing operator accumulated does not carry over.
    fn offset(&mut self, tx: f64, ty: f64) {
        self.set_line(Matrix::translate(tx, ty).then(self.line));
    }

    /// Moves to the next line, per `T*`.
    fn next_line(&mut self) {
        self.offset(0.0, -self.leading);
    }

    /// The transform from the run's own frame to page space.
    fn frame(&self) -> Matrix {
        self.text.then(self.ctm)
    }

    /// Whether the font in force writes vertically (9.7.4.3): `/WMode 1` in
    /// its encoding CMap, which only a composite font has.
    fn vertical(&self) -> bool {
        self.font.as_ref().is_some_and(|f| f.font.is_vertical())
    }

    /// Whether the font in force is a Type 3 one, whose glyphs are painted in every mode and
    /// are no clip in any (9.3.6).
    fn is_type3(&self) -> bool {
        self.font.as_ref().is_some_and(|f| f.glyph_space.is_some())
    }

    /// The displacement of one decoded code along the run's axis, per 9.4.4.
    ///
    /// In unscaled text space: the text matrix is *not* in it, because that
    /// is what [`Pen::frame`] applies and what a `TJ` number is measured
    /// before.
    ///
    /// The two branches are 9.4.4's two formulas, and they differ in more
    /// than the axis:
    ///
    /// - horizontal, `tx = (w0 · Tfs / 1000 + Tc + Tw) · Th`;
    /// - vertical, `ty = w1 · Tfs / 1000 + Tc + Tw`, where `w1` is the CID's
    ///   `/W2` entry (or `/DW2`'s) and is **signed** — a run that goes down
    ///   the page has a negative one, added rather than subtracted — and
    ///   there is no `Th`, because horizontal scaling scales horizontal
    ///   motion and a vertical run has none.
    ///
    /// `w0` is in thousandths of text space for every font but a Type 3 one,
    /// whose `/Widths` are in its own glyph space: there the width in text
    /// space is `w0 · a`, the horizontal component of the width carried
    /// through `/FontMatrix` ([`GlyphSpace`]).
    fn advance(&self, code: &tinker_pdf_cos::DecodedCode) -> f64 {
        let word = if code.takes_word_spacing() {
            self.word_spacing
        } else {
            0.0
        };
        if let Some(selected) = self.font.as_ref().filter(|f| f.font.is_vertical()) {
            let (_, _, w1) = selected.font.vertical_metrics(code.cid);
            return w1 / 1000.0 * self.size + self.char_spacing + word;
        }
        (self.width(code) + self.char_spacing + word) * self.horizontal_scale
    }

    /// How far a glyph itself goes along the run, without the spacing after it and before the
    /// run is scaled.
    fn width(&self, code: &tinker_pdf_cos::DecodedCode) -> f64 {
        let selected = self.font.as_ref();
        if let Some(selected) = selected.filter(|f| f.font.is_vertical()) {
            let (_, _, w1) = selected.font.vertical_metrics(code.cid);
            return w1 / 1000.0 * self.size;
        }
        match selected.and_then(|f| f.glyph_space) {
            Some(space) => code.width * space.matrix.a * self.size,
            None => code.width / 1000.0 * self.size,
        }
    }

    /// The box one glyph occupies, as four corners in unscaled text space,
    /// with the pen at `along` on the run's axis.
    ///
    /// Horizontal: from the pen to the pen plus the advance along x, and from
    /// the rise to one em above it across — the em box, approximated from
    /// the advance and the font size rather than from an outline, which errs
    /// toward removal ([`redact_string`] says why that is right).
    ///
    /// Vertical, the same box stood on end (9.7.4.3). The glyph is drawn with
    /// its horizontal origin at *minus* the position vector `v`, so across
    /// the column it spans `-v_x` to `w0 - v_x` — centred on the pen for the
    /// default `v_x = w0 / 2`. Along it the box is the glyph's cell, from the
    /// pen to the pen plus the (negative) advance, joined with the cell a
    /// vertical glyph's outline fills measured from that horizontal origin,
    /// `v_y` below the pen ([`DEFAULT_V_Y`]); both are shifted by the rise,
    /// which 9.4.4 puts in text-space y in both modes. For the default
    /// metrics the two are one cell. That is where this engine's interpreter
    /// puts a vertical glyph (`translate(-v_x, -v_y)` inside the size), and
    /// the ideographic em cell a CJK face fills.
    ///
    /// Type 3, a rectangle in the font's own glyph space carried through its
    /// `/FontMatrix` and then scaled as any text-space point is (9.4.4):
    /// `0` to `w0` along, [`GlyphSpace::low`] to [`GlyphSpace::high`] across.
    /// Without the character and word spacing the other two boxes take from
    /// the advance, because the glyph procedure draws the glyph and spacing is
    /// only where the pen goes next.
    fn glyph_box(&self, code: &tinker_pdf_cos::DecodedCode, along: f64) -> [(f64, f64); 4] {
        if let Some(space) = self.font.as_ref().and_then(|f| f.glyph_space) {
            let w0 = code.width;
            return [
                (0.0, space.low),
                (w0, space.low),
                (w0, space.high),
                (0.0, space.high),
            ]
            .map(|(x, y)| {
                let (x, y) = space.matrix.apply(x, y);
                (
                    along + x * self.size * self.horizontal_scale,
                    self.rise + y * self.size,
                )
            });
        }
        let advance = self.advance(code);
        if let Some(selected) = self.font.as_ref().filter(|f| f.font.is_vertical()) {
            let (v_x, v_y, _) = selected.font.vertical_metrics(code.cid);
            let unit = self.size / 1000.0 * self.horizontal_scale;
            let (x0, x1) = (-v_x * unit, (code.width - v_x) * unit);
            // Along the column: the glyph's own cell, one advance from the
            // pen, joined with the cell a glyph drawn for vertical writing
            // fills measured from its **horizontal origin** — `v_y` below
            // the pen (9.4.4 sends `v` through the size, and not through
            // `Th`) — which is where its outline is. Table 115's default
            // `/DW2 [880 -1000]` places that cell `-120..880` from the
            // origin, so for the default metrics the two coincide and the
            // box is the cell; a `v_y` that is not 880 moves the glyph, and
            // the box follows it rather than staying under the pen.
            let pen = along + self.rise;
            let em = self.size / 1000.0;
            let origin = pen - v_y * em;
            let ends = [
                pen,
                pen + advance,
                origin + (DEFAULT_V_Y - 1000.0) * em,
                origin + DEFAULT_V_Y * em,
            ];
            let y0 = ends.iter().copied().fold(f64::INFINITY, f64::min);
            let y1 = ends.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            return [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        }
        let (y0, y1) = (self.rise, self.rise + self.size);
        [
            (along, y0),
            (along + advance, y0),
            (along + advance, y1),
            (along, y1),
        ]
    }

    /// The displacement of a whole string.
    fn advance_of(&self, bytes: &[u8]) -> f64 {
        let Some(selected) = self.font.as_ref() else {
            return 0.0;
        };
        selected
            .font
            .decode(bytes)
            .iter()
            .map(|c| self.advance(c))
            .sum()
    }

    /// The unit a `TJ` number is measured in: one thousandth of this moves the
    /// pen by one (9.4.3).
    ///
    /// `Tfs · Th` along a horizontal run and `Tfs` alone along a vertical one:
    /// 9.4.4's `ty` subtracts `Tj / 1000` inside the product with `Tfs` and
    /// has no `Th` to multiply by.
    fn thousandth(&self) -> f64 {
        if self.vertical() {
            self.size
        } else {
            self.size * self.horizontal_scale
        }
    }
}

/// The vertical component of 9.7.4.3's default position vector, Table 115's
/// `/DW2 [880 -1000]`: how far above a glyph's horizontal baseline its
/// vertical origin sits when nothing says otherwise, in thousandths of an
/// em — and so where the top of the cell a vertical glyph fills is,
/// measured from the origin its outline is drawn at.
const DEFAULT_V_Y: f64 = 880.0;

/// The Type 3 glyphs one pass over a stream showed through a procedure that
/// can draw text or an image, and those a second pass is to remove.
///
/// Counted by occurrence, in stream order: a pass is deterministic, so the
/// `n`th such glyph of the first pass is the `n`th of the second.
#[derive(Default)]
struct Procedures {
    /// Occurrences to remove whatever their box says.
    drop: HashSet<usize>,
    /// The next occurrence's index.
    next: usize,
    /// Every occurrence the pass showed and was not told to remove, with
    /// where its procedure runs: the ones it kept, and the ones their own
    /// box removed ([`GlyphUse::covered`]).
    found: Vec<GlyphUse>,
}

/// One Type 3 glyph shown, and the state its procedure begins in: the one that shows it,
/// under the font matrix, then the text rendering matrix at the glyph's origin (9.4.4),
/// then the transform in force — where the interpreter runs it.
struct GlyphUse {
    index: usize,
    procedure: GlyphProcedure,
    begins: Pen,
    /// The font, for its own `/Resources` ([`procedure_draws_under`]).
    font: Arc<RunFont>,
    /// The resource name the `Tf` gave it, for a report that has to name
    /// it.
    font_name: Vec<u8>,
    /// The glyph's own box met a rectangle, so the pass removed the use
    /// already. Its procedure is measured all the same, for what it draws
    /// with, which is to go as well ([`procedures`]), and the measurement
    /// decides nothing about the use ([`cut_stream`]).
    covered: bool,
}

/// What a pass over a stream came to.
struct StreamPass {
    /// The stream with what was cut of it gone.
    data: Vec<u8>,
    report: RedactionReport,
    /// What it draws.
    uses: Vec<XObjectUse>,
    /// What it goes by itself of the state it began in.
    goes_by: Parts,
    /// Whether it shows text, by however little.
    shows_text: bool,
    /// Its marked-content sequences.
    marks: Sequences,
    /// What the glyphs that went of it were drawn by.
    gone: GoneGlyphs,
    /// Its words, where they are read.
    words: Words,
}

/// Rewrites a content stream that begins in the state `begins`, with redacted glyphs
/// removed, and the paths that `paths` has go.
///
/// A glyph is measured by its box. The Type 3 glyph occurrences `procedures`
/// names are removed whatever their box says, and the other Type 3 glyphs
/// whose procedures could draw beyond it are recorded in it, for
/// [`cut_stream`] to measure. `scope` answers whether the graphics state a
/// `gs` names sets a soft mask, whose group is then a use ([`Followed`]), and
/// which font it selects, if any, as a `Tf` would.
fn rewrite(
    content: &[u8],
    frame: &Frame,
    fonts: &[&HashMap<Vec<u8>, Arc<RunFont>>],
    begins: &Pen,
    procedures: &mut Procedures,
    paths: &mut Paths,
    scope: &ScopeAnswers<'_>,
) -> StreamPass {
    let mut cutter = Cutter {
        frame,
        fonts,
        procedures,
        paths,
        drawing: Drawing::default(),
        scope,
        followed: Followed::new(scope.sets_mask, scope.is_cell),
        pen: begins.clone(),
        saved: Vec::new(),
        words: TextObjects::default(),
        report: RedactionReport::default(),
        goes_by: Parts::NONE,
        shows_text: false,
        marks: Sequences::default(),
        reading: frame.is_read.then(Reading::new),
    };
    // What the font in force is called names one of the stream's own to the renderer; and
    // where that has none, it is what it was where it was set.
    if let Some(own) = cutter.find_font(&begins.font_name) {
        cutter.pen.font = Some(own);
    }
    // Every operand of every operator, those this engine's interpreter would
    // not read with them: another reader shows what they say. And as much
    // written as there is to write, for a cut that was refused would leave
    // what it was to remove.
    let mut edits = Edits::new().unbounded();
    filter::read(Operations::whole(content), &mut edits, &mut cutter);
    let Cutter {
        followed,
        mut report,
        goes_by,
        shows_text,
        marks,
        paths,
        reading,
        ..
    } = cutter;
    report.paths_left = paths.left;
    if paths.unmeasured > 0 {
        note(
            &mut report.warnings,
            RedactionWarning::UnmeasuredPaths {
                paths: paths.unmeasured,
            },
        );
    }
    if followed.unfollowed > 0 && !frame.is_empty() {
        note(
            &mut report.warnings,
            RedactionWarning::TooManyXObjects {
                skipped: followed.unfollowed,
            },
        );
    }
    // Nothing is refused of edits that are unbounded.
    let written = edits.stream(content).map(Cow::into_owned);
    StreamPass {
        data: written.unwrap_or_default(),
        report,
        uses: followed.uses,
        goes_by,
        shows_text,
        marks,
        gone: GoneGlyphs::default(),
        words: reading.map_or_else(Words::default, Reading::finish),
    }
}

/// What [`rewrite`] runs over a stream: a [`Filter`] that writes every
/// operation anew, so that nothing of the stream is left but what an operator
/// reads — its comments, stray delimiters and operands of no operator can hold
/// anything — and that cuts what falls under a rectangle as it goes.
///
/// An operator moves its state as it moves the interpreter's, and what does nothing there
/// does nothing here: one whose operands are not there, or are no numbers, and a `q` past
/// those that are held ([`MAX_SAVED_STATES`]), for which the next `Q` brings back the state
/// before. What a rectangle covers is what is drawn under it.
struct Cutter<'a> {
    frame: &'a Frame,
    fonts: &'a [&'a HashMap<Vec<u8>, Arc<RunFont>>],
    procedures: &'a mut Procedures,
    paths: &'a mut Paths,
    drawing: Drawing,
    scope: &'a ScopeAnswers<'a>,
    followed: Followed<'a>,
    pen: Pen,
    saved: Vec<Pen>,
    /// What the text object at hand has shown for a clip.
    words: TextObjects<ClipOfWords>,
    report: RedactionReport,
    /// What of the state it began in the stream has gone by so far.
    goes_by: Parts,
    /// Whether it has shown any text.
    shows_text: bool,
    /// The marked-content sequences there are so far.
    marks: Sequences,
    /// Its text so far, where that is read.
    reading: Option<Reading>,
}

/// The glyphs a text object has shown that are a clip from its end on (9.3.6), which what is
/// painted then is seen through alone.
#[derive(Default)]
struct ClipOfWords {
    /// Whether any went.
    went: bool,
    /// Whether any stays that lets something be seen.
    stays: bool,
}

impl Cutter<'_> {
    /// `parts` of the state in force are gone by now.
    fn reads(&mut self, parts: Parts) {
        self.goes_by |= parts.but(self.pen.own);
    }

    /// `T*` (9.4.2).
    fn next_line(&mut self) {
        self.reads(Parts::LINE | Parts::LEADING);
        self.pen.next_line();
    }

    /// What is left of `bytes`, a string that is shown here.
    fn shown(&mut self, bytes: &[u8]) -> Cut {
        self.shows_text |= !bytes.is_empty();
        self.reads(Parts::GLYPH);
        let measured = self.procedures.next;
        let cut = redact_string(bytes, &self.pen, self.frame, self.procedures);
        if self.procedures.next != measured {
            // A glyph's procedure begins in the state that shows it, and what it shows can
            // go by any of it.
            self.reads(Parts::TEXT_STATE);
        }
        if self.pen.mode.clips() && !self.pen.is_type3() {
            let words = self.words.gathered();
            words.went |= cut.removed > 0;
            words.stays |= cut.shows;
        }
        if let Some(reading) = &mut self.reading {
            reading.shows(bytes, &self.pen, &cut.gone);
        }
        self.marks.came(Fate {
            lost: cut.went,
            stays: cut.shows,
        });
        cut
    }

    /// The text object ends with the `ET` at hand (9.4.1). Whether what stands for that is
    /// said.
    ///
    /// Where every glyph went that was a clip, one that lets nothing be seen is one in their
    /// place: with none, all that was seen through them would be seen whole. A path that is
    /// under construction ends with it, and would be painted where nothing is seen.
    fn ends_text(&mut self, edits: &mut Edits) -> bool {
        if self.pen.is_inner && !self.words.is_open() {
            return false;
        }
        let ClipOfWords { went, stays } = self.words.end();
        let is_gone = went && !stays;
        if is_gone {
            edits.write(&[], b"ET");
            self.clips_all(edits);
            self.drawing.lets_go();
        }
        is_gone
    }

    /// The font a text-font name stands for: the scopes' `/Font` maps, then a
    /// reserved name's object (`fonts::reserved_reference`).
    fn find_font(&self, name: &[u8]) -> Option<Arc<RunFont>> {
        self.fonts
            .iter()
            .find_map(|scope| scope.get(name))
            .map(Arc::clone)
            .or_else(|| (self.scope.text_font)(name))
    }
}

impl Filter for Cutter<'_> {
    fn operation(
        &mut self,
        operation: &Operation<'_>,
        _state: Option<&GraphicsState>,
        edits: &mut Edits,
    ) {
        let Operation {
            operator, operands, ..
        } = *operation;
        // Operands are counted from the end, because that is where the
        // operator's own arguments are regardless of what preceded them.
        let operand = |back: usize| {
            let index = operands.len().checked_sub(back + 1);
            index.and_then(|index| operands.get(index))
        };
        let number = |back: usize| match operand(back) {
            Some(Token::Number(value)) if value.is_finite() => Some(*value),
            _ => None,
        };
        let matrix = || {
            Some(Matrix {
                a: number(5)?,
                b: number(4)?,
                c: number(3)?,
                d: number(2)?,
                e: number(1)?,
                f: number(0)?,
            })
        };

        if self.draws(operation, edits) {
            return;
        }
        match operator {
            // The stream's end: what is left over is of no operator.
            b"" => return edits.remove(),
            b"BI" => return self.cuts_image(operation, edits),
            b"Do" => {
                // 8.8: the operand names an XObject. Which kind it is, and
                // what to do about it, is the caller's business — this crate
                // has the transform, and the caller has the dictionaries.
                if let Some(Token::Name(name)) = operands.last() {
                    self.followed.xobject(name, &self.pen);
                    match self.followed.current {
                        Some(used) => self.marks.draws(used),
                        None => self.marks.came(Fate::STAYS),
                    }
                }
            }
            b"gs" => {
                // 11.6.5.2: a state that sets a soft mask draws the mask's
                // group now, in the state in force here — a placement
                // of a form like a `Do`'s, which the walk measures. Recorded
                // once where the group draws the same, since a stream that sets one
                // state at every text object draws one mask, and under the
                // same bound as the `Do`s: a state past it is not followed,
                // and `TooManyXObjects` counts it with them. A state that
                // sets no mask is not a use at all ([`Followed::state`]).
                if let Some(Token::Name(name)) = operands.last() {
                    let [width, cap, join, limit] = (self.scope.state_nib)(name);
                    self.pen.set_nib(Parts::WIDTH, width);
                    self.pen.set_nib(Parts::CAP, cap);
                    self.pen.set_nib(Parts::JOIN, join);
                    self.pen.set_nib(Parts::MITER_LIMIT, limit);
                    // 8.4.5: a state that sets `/Font [font size]` selects
                    // the text font and size as `Tf` does.
                    let selected = (self.scope.state_font)(name);
                    if let Some((font, size)) = selected.filter(|(_, size)| size.is_finite()) {
                        let known = self.find_font(&font);
                        self.pen.set_font(font, known, size);
                    }
                    self.followed.state(name, &self.pen);
                    if let Some(used) = self.followed.current {
                        self.marks.selects(Part::Mask, Some(used));
                    }
                }
            }
            b"scn" | b"SCN" => {
                // 8.6.6.2: a name last is a pattern's. One with a cell draws it at every
                // tile of its lattice.
                if let Some(Token::Name(name)) = operands.last() {
                    self.followed.pattern(name, &self.pen);
                    if let Some(used) = self.followed.current {
                        let part = if operator == b"scn" {
                            Part::Fills
                        } else {
                            Part::Strokes
                        };
                        self.marks.selects(part, Some(used));
                    }
                }
            }
            b"g" | b"rg" | b"k" | b"G" | b"RG" | b"K" => {
                let (part, count) = match operator {
                    b"g" => (Part::Fills, 1),
                    b"rg" => (Part::Fills, 3),
                    b"k" => (Part::Fills, 4),
                    b"G" => (Part::Strokes, 1),
                    b"RG" => (Part::Strokes, 3),
                    _ => (Part::Strokes, 4),
                };
                if (0..count).all(|back| number(back).is_some()) {
                    self.marks.selects(part, None);
                }
            }
            b"BMC" | b"BDC" | b"EMC" | b"DP" => self.marks.reads(operator),
            b"cm" => {
                // Composed with whatever is already in force, because `cm`
                // concatenates rather than replaces (8.4.4).
                let ctm = matrix().map(|matrix| matrix.then(self.pen.ctm));
                if let Some(ctm) = ctm.filter(|ctm| ctm.is_finite()) {
                    self.pen.ctm = ctm;
                }
            }
            b"q" => {
                if self.saved.len() < MAX_SAVED_STATES {
                    self.saved.push(self.pen.clone());
                    self.words.save();
                    self.marks.save();
                }
            }
            b"Q" => {
                if let Some(saved) = self.saved.pop() {
                    self.pen.restore(saved);
                    self.words.restore();
                    self.marks.restore();
                }
            }
            b"w" => self.pen.set_nib(Parts::WIDTH, number(0)),
            b"J" => self.pen.set_nib(Parts::CAP, number(0)),
            b"j" => self.pen.set_nib(Parts::JOIN, number(0)),
            b"M" => self.pen.set_nib(Parts::MITER_LIMIT, number(0)),
            // The text matrices reset; the text *state* does not.
            b"BT" => {
                self.pen.set_line(Matrix::IDENTITY);
                self.words.begin();
                if let Some(reading) = &mut self.reading {
                    reading.begins_text();
                }
            }
            b"ET" => {
                if let Some(reading) = &mut self.reading {
                    reading.ends_text();
                }
                if self.ends_text(edits) {
                    return;
                }
            }
            b"Tr" => {
                if let Some(Token::Number(mode)) = operand(0) {
                    self.pen.mode = TextRenderMode::from_i64(*mode as i64);
                    self.pen.own |= Parts::MODE;
                }
            }
            b"Tf" => {
                if let (Some(Token::Name(name)), Some(size)) = (operand(1), number(0)) {
                    let font = self.find_font(name);
                    self.pen.set_font(name.clone(), font, size);
                }
            }
            b"Tc" => self.pen.set(Parts::CHAR_SPACING, number(0)),
            b"Tw" => self.pen.set(Parts::WORD_SPACING, number(0)),
            b"Tz" => {
                let scale = number(0).map(|percent| percent / 100.0);
                self.pen.set(Parts::SCALE, scale);
            }
            b"TL" => self.pen.set(Parts::LEADING, number(0)),
            b"Ts" => self.pen.set(Parts::RISE, number(0)),
            b"Td" | b"TD" => {
                if let (Some(tx), Some(ty)) = (number(1), number(0)) {
                    if operator == b"TD" {
                        self.pen.set(Parts::LEADING, Some(-ty));
                    }
                    self.reads(Parts::LINE);
                    self.pen.offset(tx, ty);
                }
            }
            b"Tm" => {
                // 9.4.2: the matrix *replaces* both text matrices, and it
                // scales, rotates and skews the glyph space as well as
                // placing it.
                if let Some(matrix) = matrix() {
                    self.pen.set_line(matrix);
                }
            }
            b"T*" => self.next_line(),
            b"Tj" | b"'" | b"\"" => {
                // `aw ac string "` sets both spacings before showing.
                let spacings = number(2).zip(number(1)).filter(|_| operator == b"\"");
                if let Some((word, character)) = spacings {
                    self.pen.set(Parts::WORD_SPACING, Some(word));
                    self.pen.set(Parts::CHAR_SPACING, Some(character));
                }
                if operator != b"Tj" {
                    self.next_line();
                }
                if let Some(Token::String(bytes)) = operands.last() {
                    let cut = self.shown(bytes);
                    if let Some(warning) = cut.warning {
                        note(&mut self.report.warnings, warning);
                    }
                    let pen = &mut self.pen;
                    if cut.removed > 0 {
                        self.report.operations += 1;
                        self.report.glyphs += cut.removed;
                        // 9.4.3: `'` is `T*` then `Tj`, and `" ` is
                        // `aw Tw ac Tc` then `'`. A cut run is re-emitted as
                        // `TJ`, which is only the showing half — so the
                        // halves that are not the showing are written out
                        // first. Dropping them moves every surviving glyph
                        // of the run onto the previous line, which is a cut
                        // that is approximately right.
                        edits.write_with(|out| {
                            if let Some((word, character)) = spacings {
                                write_number(out, word);
                                out.extend_from_slice(b" Tw ");
                                write_number(out, character);
                                out.extend_from_slice(b" Tc\n");
                            }
                            if operator != b"Tj" {
                                out.extend_from_slice(b"T*\n");
                            }
                            emit_array(out, &cut.runs, pen.thousandth());
                        });
                    }
                    pen.along += pen.advance_of(bytes);
                    if cut.removed > 0 {
                        return;
                    }
                }
            }
            b"TJ" => {
                // Built once rather than probed and rebuilt: the pen ends in
                // the same place either way, and a second pass would raise
                // every refusal twice.
                let mut runs: Vec<Run> = Vec::new();
                let mut removed = 0usize;
                let opens = |token: &Token| matches!(token, Token::ArrayOpen);
                let array = operands.rsplit(opens).next().unwrap_or_default();
                for token in array {
                    match token {
                        Token::String(s) => {
                            let cut = self.shown(s);
                            if let Some(warning) = cut.warning {
                                note(&mut self.report.warnings, warning);
                            }
                            removed += cut.removed;
                            runs.extend(cut.runs);
                            self.pen.along += self.pen.advance_of(s);
                        }
                        Token::Number(v) if v.is_finite() => {
                            // 9.4.3: the number moves the pen *backwards* by
                            // its value in thousandths, along the baseline.
                            runs.push(Run::Adjustment(*v));
                            self.pen.along += -v / 1000.0 * self.pen.thousandth();
                        }
                        _ => {}
                    }
                }
                if removed > 0 {
                    self.report.operations += 1;
                    self.report.glyphs += removed;
                    edits.write_with(|out| emit_array(out, &runs, self.pen.thousandth()));
                    return;
                }
            }
            _ => {}
        }

        let is_text_kept = self.frame.is_empty() || self.frame.options.text == TextMode::Keep;
        let said = match is_text_kept {
            true => 0..operands.len(),
            false => strings_read(operator, operands),
        };
        let nothing = Token::String(Vec::new());
        edits.write_with(|out| {
            let begins = out.len();
            let mut last = 0..0;
            for (at, operand) in operands.iter().enumerate() {
                let start = out.len();
                let is_idle = matches!(operand, Token::String(_)) && !said.contains(&at);
                write_token(out, if is_idle { &nothing } else { operand });
                last = start..out.len();
                out.push(b' ');
            }
            // What names something it draws is never rewritten, so its name is always
            // written here, and it is the last operand. Every operation being
            // written anew, what was written so far is the stream up to here.
            self.followed.written(last);
            out.extend_from_slice(operator);
            out.push(b'\n');
            self.marks.written(begins..out.len());
        });
    }
}

/// Which of `operands` hold the strings that `operator` reads: what it shows (9.4.3), or a
/// property list (14.6.2). One among the others is shown by nothing, and says what it says all
/// the same.
fn strings_read(operator: &[u8], operands: &[Token]) -> Range<usize> {
    let end = operands.len();
    let from = match operator {
        b"Tj" | b"'" | b"\"" => end.checked_sub(1),
        b"TJ" => operands
            .iter()
            .rposition(|operand| matches!(operand, Token::ArrayOpen)),
        b"BDC" | b"DP" => opening(operands),
        _ => None,
    };
    from.unwrap_or(end)..end
}

/// A piece of a rewritten showing operation.
enum Run {
    /// Bytes that survived.
    Text(Vec<u8>),
    /// A number the original `TJ` array already held, which is written back as
    /// it was.
    Adjustment(f64),
    /// Displacement along the baseline, in unscaled text space, where the removed
    /// glyphs stood.
    Gap(f64),
}

/// How many elements an array has at most: the limit ISO 32000-1 Annex C gives
/// a reader, and one a document of PDF/A-1 keeps (ISO 19005-1 6.1.12).
const MAX_ELEMENTS: usize = 8_191;

/// Writes runs as a `TJ` array — or as several one after another, which show
/// the same (9.4.3), where one would hold more than [`MAX_ELEMENTS`]: a cut
/// splits a string in two, and an array near the limit would otherwise be cut
/// past it.
///
/// Everything becomes `TJ` because that is the only showing operator that can
/// express "move by this much without drawing", which is exactly what a
/// removed glyph leaves behind.
///
/// # Why no new text matrix
///
/// The surviving sub-runs are emitted into the text matrix the original run
/// was already using. Giving each sub-run a fresh `Tm` at its own origin is
/// the answer that looks plausible on screen and is wrong four ways:
///
/// - `Tm` replaces the text **line** matrix as well as the text matrix, so
///   any later `Td`, `TD` or `T*` in the same `BT` — all of which are
///   relative to the line matrix — would be measured from the last sub-run's
///   origin instead of from the line's.
/// - The six numbers would have to be *reconstructed*, and the rotation among
///   them rounded; neighbouring sub-runs rounded differently sit on baselines
///   that no longer line up.
/// - The position a run is at need not have come from a `Tm` at all. It can
///   be a `Td` chain from a matrix set in an earlier `BT`, so reconstructing
///   one means writing out a matrix that was only ever inferred.
/// - After the operation the text matrix has to have advanced by the whole
///   string's displacement, because that is what the next operator expects.
///   `TJ` does that natively.
///
/// So the only numbers this writes are displacements along the baseline, and
/// 9.4.3 measures those in unscaled text space — the run's own frame —
/// whatever the run's matrix does to the page. That is the whole of what
/// "cut along its own baseline" costs.
///
/// `thousandth` is `Tfs · Th`: one thousandth of it is what a `TJ` number of
/// one moves the pen by. When it is zero no `TJ` number can express any
/// displacement at all — but a run with a zero font size or a zero horizontal
/// scale draws a glyph box of zero area, so there is nothing whose position
/// the lost gap could disturb.
fn emit_array(out: &mut Vec<u8>, runs: &[Run], thousandth: f64) {
    let pieces: Vec<Token> = runs
        .iter()
        .filter_map(|run| match run {
            Run::Text(bytes) => (!bytes.is_empty()).then(|| Token::String(bytes.clone())),
            Run::Adjustment(number) => Some(Token::Number(*number)),
            Run::Gap(shift) => {
                if thousandth.abs() <= f64::EPSILON || !shift.is_finite() {
                    return None;
                }
                // To a thousandth of the unit the number is measured in, which
                // is a millionth of the font's size.
                let number = (-shift / thousandth * 1_000_000.0).round() / 1000.0;
                (number != 0.0).then_some(Token::Number(number))
            }
        })
        .collect();
    let mut chunks = pieces.chunks(MAX_ELEMENTS);
    let mut chunk = chunks.next().unwrap_or_default();
    loop {
        let mut operands = Vec::with_capacity(chunk.len() + 2);
        operands.push(Token::ArrayOpen);
        operands.extend_from_slice(chunk);
        operands.push(Token::ArrayClose);
        write_operation(out, &operands, b"TJ");
        match chunks.next() {
            Some(next) => chunk = next,
            None => break,
        }
    }
}

/// The result of cutting one string.
struct Cut {
    runs: Vec<Run>,
    removed: usize,
    /// Whether each of its glyphs went, up to the last that did.
    gone: Vec<bool>,
    /// Whether a glyph went that is not known to be blank.
    went: bool,
    /// Whether one stays.
    shows: bool,
    /// Why the string was left whole, when it was.
    warning: Option<RedactionWarning>,
}

/// Removes the glyphs of `bytes` that fall inside a redaction.
///
/// The glyph box is measured in the run's own frame — along the run's axis
/// by the advance, across it by the em ([`Pen::glyph_box`], which stands the
/// box on end for vertical writing) — and carried into page space by
/// [`Pen::frame`], which is the text matrix and the transformation matrix
/// composed. A rotated or skewed matrix turns that box into a parallelogram
/// rather than making it unmeasurable, and [`quad_meets_rect`] answers
/// exactly.
///
/// A glyph the rectangle covers **partly** is removed. There is no third
/// option: a content stream can show a glyph or not show it, so the choice is
/// between removing a glyph that was partly visible and leaving one that was
/// partly covered — and only one of those two can leak. The visible cost is a
/// `mark`ed rectangle with a bite of blank page beside it where the
/// over-removed glyph was, which is a thing a reader can see rather than a
/// thing an extractor can find.
///
/// A Type 3 glyph whose procedure can draw text or an image
/// ([`RunFont::procedures`]) is counted in `procedures`: removed when a
/// previous pass found its procedure drawing under a rectangle, and otherwise
/// recorded, with the transform its procedure runs under, for that pass to
/// measure ([`cut_stream`]) — a use its own box removes as well, marked
/// [`GlyphUse::covered`], since what its procedure draws with is named by
/// that measurement and by nothing else.
fn redact_string(bytes: &[u8], pen: &Pen, seen: &Frame, procedures: &mut Procedures) -> Cut {
    let whole = |warning: Option<RedactionWarning>| Cut {
        runs: vec![Run::Text(bytes.to_vec())],
        removed: 0,
        gone: Vec::new(),
        went: false,
        shows: !bytes.is_empty(),
        warning,
    };

    let stays = match seen.options.text {
        TextMode::Keep => true,
        TextMode::Remove => false,
        TextMode::Invisible => pen.mode != TextRenderMode::Invisible || pen.is_type3(),
    };
    // No rectangle, nothing to be uncertain about: a refusal warning says
    // "this run was not tested against your rectangles", and with no
    // rectangles that sentence has no content. Nor where the run stays.
    if seen.is_empty() || stays {
        return whole(None);
    }

    let font = || crate::fonts::shown(&pen.font_name);
    let left = bytes.len();
    // Where everything goes there is nothing to measure.
    let is_everything = seen.covers_all();

    let Some(selected) = pen.font.as_ref() else {
        if is_everything {
            // It shows nothing, and moves nothing.
            return Cut {
                runs: Vec::new(),
                removed: left,
                gone: Vec::new(),
                went: left > 0,
                shows: false,
                warning: None,
            };
        }
        return whole(Some(RedactionWarning::UnknownFont {
            font: font(),
            bytes: left,
        }));
    };
    let frame = pen.frame();
    let is_placed = frame.is_finite()
        && pen.along.is_finite()
        && pen.size.is_finite()
        && pen.rise.is_finite()
        && pen.horizontal_scale.is_finite();
    if !is_placed && !is_everything {
        return whole(Some(RedactionWarning::UnmeasurableFrame {
            font: font(),
            bytes: left,
        }));
    }

    // Measured in full before anything is cut, so that a run which turns out
    // to be unmeasurable part-way along is left whole rather than half-cut.
    let codes = selected.font.decode(bytes);
    let mut boxes: Vec<([(f64, f64); 4], f64)> = Vec::with_capacity(codes.len());
    let mut origins: Vec<f64> = Vec::with_capacity(codes.len());
    let mut along = pen.along;
    for code in &codes {
        origins.push(along);
        let advance = pen.advance(code);
        // The glyph's box, approximated from its advance and the font size.
        // Approximating is right here: an exact outline would let a descender
        // poking one hundredth of a point into the box decide the redaction,
        // and erring towards removal is the safe direction anyway.
        let quad = pen.glyph_box(code, along).map(|(x, y)| frame.apply(x, y));
        let is_placed =
            advance.is_finite() && quad.iter().all(|p| p.0.is_finite() && p.1.is_finite());
        if !is_placed && !is_everything {
            return whole(Some(RedactionWarning::UnmeasurableFrame {
                font: font(),
                bytes: left,
            }));
        }
        boxes.push((quad, advance));
        along += advance;
    }

    let mut runs: Vec<Run> = Vec::new();
    let mut kept: Vec<u8> = Vec::new();
    let mut gap = 0.0f64;
    let mut gone: Vec<bool> = Vec::new();
    let (mut went, mut shows) = (false, false);

    let placed = codes.iter().zip(&boxes).zip(&origins);
    for (at, ((code, (quad, advance)), origin)) in placed.enumerate() {
        let is_blank = !code.text.is_empty() && code.text.chars().all(char::is_whitespace);
        let mut inside = seen.covers(quad);

        // 9.6.5: the procedure is what the glyph draws, and it can draw
        // beyond the box — text in a font of its own, an image. A use whose
        // procedure draws under a rectangle goes whole, as a glyph partly
        // under one does; what the procedure says itself, which every use of
        // the glyph shares, is seen to once the page is written.
        if let (Some(space), Some(procedure)) =
            (selected.glyph_space, selected.procedures.get(&code.code))
        {
            let index = procedures.next;
            procedures.next += 1;
            if procedures.drop.contains(&index) {
                inside = true;
            } else {
                // A use its own box put under a rectangle is recorded too:
                // it goes whatever its procedure draws, and with it goes what
                // that says, which its measurement tells.
                let placed = Matrix {
                    a: pen.size * pen.horizontal_scale,
                    b: 0.0,
                    c: 0.0,
                    d: pen.size,
                    e: *origin,
                    f: pen.rise,
                };
                procedures.found.push(GlyphUse {
                    index,
                    procedure: procedure.clone(),
                    begins: Pen {
                        along: *origin,
                        ctm: space.matrix.then(placed).then(frame),
                        // What it paints is the glyph, and goes with that.
                        art: LineArtMode::Keep,
                        own: Parts::NONE,
                        ..pen.clone()
                    },
                    font: Arc::clone(selected),
                    font_name: pen.font_name.clone(),
                    covered: inside,
                });
            }
        }

        if inside {
            gone.resize(at, false);
            gone.push(true);
            went |= !is_blank;
            if !kept.is_empty() {
                runs.push(Run::Text(std::mem::take(&mut kept)));
            }
            gap += advance;
        } else {
            if gap != 0.0 {
                runs.push(Run::Gap(std::mem::take(&mut gap)));
            }
            encode_code(&mut kept, code.code, code.bytes);
            shows |= !is_blank;
        }
    }

    if !kept.is_empty() {
        runs.push(Run::Text(kept));
    }
    if gap != 0.0 {
        // A trailing gap still matters: it holds the pen's position for
        // whatever the next operator shows.
        runs.push(Run::Gap(gap));
    }

    Cut {
        runs,
        removed: gone.iter().filter(|gone| **gone).count(),
        gone,
        went,
        shows,
        warning: None,
    }
}

/// Whether a convex quadrilateral and an axis-aligned rectangle overlap.
///
/// The separating-axis theorem: two convex shapes miss each other exactly when
/// some direction separates their projections. For a rectangle and a
/// parallelogram the candidate directions are four — the rectangle's two axes
/// and the parallelogram's two edge normals — and a direction along which one
/// shape's projection ends where the other's begins is a separation, so a
/// glyph box that merely *touches* the rectangle is not covered.
///
/// Where one ends is a sum of many numbers, and whoever took a rectangle from the
/// text of the page summed them in another order. So an overlap that is no more than
/// the rounding of such a sum is none: it would take the neighbours of what the
/// rectangle is for, by what digit comes last where they stand.
///
/// Projections are taken over the corners as given, so a rectangle written
/// with its corners the wrong way round — `x0` greater than `x1` — describes
/// the same area rather than an empty one.
///
/// A degenerate quadrilateral is handled rather than special-cased: a zero
/// advance collapses one edge, whose normal is then skipped, and the test
/// reduces to a segment against the rectangle. Both edges collapsing reduces
/// it to a point.
fn quad_meets_rect(quad: &[(f64, f64); 4], area: Rect) -> bool {
    /// How far two sums for one place are apart at most, for each unit that the place is
    /// away from the origin.
    const ROUNDING: f64 = 1e-11;
    // Of a `start` that has no end the sum is no number, and nothing ends by that.
    let ends_by = |end: f64, start: f64| end <= start + ROUNDING * start.abs().max(1.0);

    let corners = [
        (area.x0, area.y0),
        (area.x1, area.y0),
        (area.x1, area.y1),
        (area.x0, area.y1),
    ];

    let edges = [
        (quad[1].0 - quad[0].0, quad[1].1 - quad[0].1),
        (quad[2].0 - quad[1].0, quad[2].1 - quad[1].1),
    ];
    let axes = [
        (1.0, 0.0),
        (0.0, 1.0),
        (-edges[0].1, edges[0].0),
        (-edges[1].1, edges[1].0),
    ];

    for axis in axes {
        let length = (axis.0 * axis.0 + axis.1 * axis.1).sqrt();
        if !length.is_finite() || length <= 1e-9 {
            continue;
        }
        let unit = (axis.0 / length, axis.1 / length);
        let span = |points: &[(f64, f64)]| {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for point in points {
                let at = point.0 * unit.0 + point.1 * unit.1;
                lo = lo.min(at);
                hi = hi.max(at);
            }
            (lo, hi)
        };
        let (glyph_lo, glyph_hi) = span(quad);
        let (area_lo, area_hi) = span(&corners);
        if ends_by(glyph_hi, area_lo) || ends_by(area_hi, glyph_lo) {
            return false;
        }
    }

    true
}

/// Re-encodes a code as the bytes it was decoded from.
fn encode_code(out: &mut Vec<u8>, code: u32, width: u8) {
    let width = width.clamp(1, 4);
    for shift in (0..width).rev() {
        out.push(((code >> (u32::from(shift) * 8)) & 0xFF) as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_cos::{DocumentBuilder, WriteMode, WriteOptions};

    fn document(text: &str) -> Arc<CosDocument> {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(400.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, text);
        });
        Arc::new(CosDocument::open(super::tests_support::built(builder)).expect("it opens"))
    }

    /// Every stream in a document, decompressed. The acceptance test for a
    /// redaction is that the needle is absent from all of them — not from the
    /// one stream we happen to look at.
    fn all_streams(doc: &CosDocument) -> String {
        let mut out = Vec::new();
        for (number, _) in doc.xref().iter() {
            if let Ok(bytes) = doc.stream_decoded(ObjRef::new(number, 0)) {
                out.extend_from_slice(&bytes);
                out.push(b'\n');
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn redact(doc: Arc<CosDocument>, areas: &[Redaction]) -> (Vec<u8>, RedactionReport) {
        let mut editor = DocumentEditor::new(doc);
        let report = apply(&mut editor, 0, areas).expect("the page exists");
        let bytes = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        super::tests_support::held(&editor, &bytes);
        (bytes, report)
    }

    /// Redacts, reopens, and returns every stream the result contains.
    fn redact_to_streams(doc: Arc<CosDocument>, areas: &[Redaction]) -> (String, RedactionReport) {
        let (bytes, report) = redact(doc, areas);
        let reopened = CosDocument::open(bytes).expect("it reopens");
        (all_streams(&reopened), report)
    }

    /// Covers the second word of `PUBLIC SECRET` and nothing else.
    ///
    /// `PUBLIC` ends at about x=55.3 in 12pt Helvetica, so the band starts
    /// past that. A glyph that merely touches the band is removed, which is
    /// the safe direction but does mean the boundary is not arbitrary.
    fn second_word() -> Redaction {
        Redaction {
            area: Rect {
                x0: 57.0,
                y0: 45.0,
                x1: 400.0,
                y1: 70.0,
            },
            mark: false,
        }
    }

    /// What the text of a page has as the box of a glyph covers that glyph and neither of
    /// those beside it, wherever on the page they stand and however large they are.
    #[test]
    fn the_box_of_a_glyph_covers_that_glyph_alone() {
        const LINE: &str = "Quillworts grow in shallow water";
        for (size, x) in [(12.0, 20.0), (9.7, 33.3), (11.05, 71.9), (7.3, 100.1)] {
            let mut builder = DocumentBuilder::new();
            builder.add_base_font(b"F0", b"Helvetica");
            builder.add_page(400.0, 100.0, |page| page.text(b"F0", size, x, 50.3, LINE));
            let document = crate::Document::open(builder.finish()).expect("it opens");
            let text = document.page(0).expect("a page").text();
            let mut count = 0;
            for glyph in text.lines().iter().flat_map(|line| &line.chars) {
                let quad = glyph.quad;
                let area = Rect {
                    x0: quad.ll.0,
                    y0: quad.ll.1,
                    x1: quad.ur.0,
                    y1: quad.ur.1,
                };
                let mut editor = document.editor();
                let report = apply(&mut editor, 0, &[Redaction { area, mark: false }]);
                let gone = report.map(|report| report.glyphs);
                assert_eq!(gone, Some(1), "{:?} at {x}, {size} high", glyph.text);
                count += 1;
            }
            assert_eq!(count, LINE.len());
        }
    }

    /// The test that matters.
    #[test]
    fn redacted_bytes_are_absent_from_every_stream() {
        let doc = document("PUBLIC SECRET");
        assert!(
            all_streams(&doc).contains("SECRET"),
            "the needle starts out present, or the test proves nothing"
        );

        let (streams, report) = redact_to_streams(doc, &[second_word()]);

        assert!(report.glyphs > 0, "glyphs were removed");
        assert!(
            !streams.contains("SECRET"),
            "the redacted bytes must be gone from the file, got: {streams}"
        );
    }

    /// A page drawing `content` under `resources`, with 12pt Helvetica as
    /// object 4: `content` selects it and shows `PUBLIC SECRET` at (10, 50),
    /// where [`second_word`] covers the second word.
    fn raw_page(resources: &str, content: &str) -> Arc<CosDocument> {
        let pdf = format!(
            "%PDF-1.7\n\
             1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 100] \
             /Resources {resources} /Contents 5 0 R >>\nendobj\n\
             4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
             5 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
             trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
            content.len()
        );
        Arc::new(CosDocument::open(pdf.into_bytes()).expect("it opens"))
    }

    /// How many elements each array of the first page's content has.
    fn arrays_shown(bytes: &[u8]) -> Vec<usize> {
        let doc = CosDocument::open(bytes.to_vec()).expect("it reopens");
        let page = tinker_pdf_cos::pages::at(&doc, 0).expect("the page");
        let content = tinker_pdf_cos::pages::content_bytes(&doc, &page);
        let mut tokens = Tokenizer::new(&content);
        let (mut out, mut open) = (Vec::new(), None);
        while let Some(token) = tokens.next_token() {
            match (token, &mut open) {
                (Token::ArrayOpen, _) => open = Some(0),
                (Token::ArrayClose, _) => out.extend(open.take()),
                (_, Some(elements)) => *elements += 1,
                _ => {}
            }
        }
        out
    }

    /// Every string of the first page's content, as the redacted file holds it.
    fn strings_shown(bytes: &[u8]) -> Vec<Vec<u8>> {
        let doc = CosDocument::open(bytes.to_vec()).expect("it reopens");
        let page = tinker_pdf_cos::pages::at(&doc, 0).expect("the page");
        let content = tinker_pdf_cos::pages::content_bytes(&doc, &page);
        let mut tokens = Tokenizer::new(&content);
        let mut out = Vec::new();
        while let Some(token) = tokens.next_token() {
            if let Token::String(shown) = token {
                out.push(shown);
            }
        }
        out
    }

    /// **A name the page spells with an escape is written back with one**
    /// (7.3.5): a font whose resource name holds a space, a parenthesis or a
    /// `#` still resolves after a redaction of the page, beside the run that
    /// was cut and in it. Every operator of a redacted page is written again,
    /// so a name written bare lost its text on any page a redaction touched.
    #[test]
    fn an_escaped_name_survives_the_rewrite() {
        let doc = raw_page(
            "<< /Font << /F#20A 4 0 R /F#28B 4 0 R /F#23#2F 4 0 R >> >>",
            "BT /F#20A 12 Tf 10 50 Td (PUBLIC SECRET) Tj ET \
             BT /F#28B 12 Tf 10 20 Td (KEPT) Tj /F#23#2F 9 Tf ( AS IT WAS) Tj ET",
        );
        let (bytes, report) = redact(doc, &[second_word()]);
        assert_eq!(report.glyphs, 6, "SECRET, and nothing of the other fonts'");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);

        let page = crate::Document::open(bytes)
            .expect("it opens")
            .page(0)
            .expect("the page");
        let text = page.text();
        assert!(text.warnings.is_empty(), "{:?}", text.warnings);
        let plain = text.plain_text();
        assert!(
            plain.contains("PUBLIC") && plain.contains("KEPT AS IT WAS"),
            "every font still resolves: {plain}"
        );
        assert!(!plain.contains("SECRET"));
    }

    /// **A code that is a carriage return is shown again as one** (7.3.4.2):
    /// between parentheses a bare carriage return reads as a line feed, which
    /// is another glyph, so it is written `\r` — in a run the rectangle leaves
    /// alone, and in what is left of the one it cuts.
    #[test]
    fn a_carriage_return_code_survives_the_rewrite() {
        let doc = raw_page(
            "<< /Font << /F0 4 0 R >> >>",
            "BT /F0 12 Tf 10 50 Td <0D505542> Tj 47 0 Td (SECRET) Tj ET \
             BT /F0 12 Tf 10 20 Td <0D> Tj [<410D42> -20 <0D0A285C>] TJ ET",
        );
        let covered = Redaction {
            // The first string's U ends at x = 30.0 and its B at 38.0: this
            // takes the B, and the second string whole.
            area: Rect {
                x0: 31.0,
                ..second_word().area
            },
            ..second_word()
        };
        let (bytes, report) = redact(doc, &[covered]);
        assert_eq!(report.glyphs, 7, "B and SECRET");
        assert_eq!(
            strings_shown(&bytes),
            [
                b"\x0dPU".to_vec(),
                b"\x0d".to_vec(),
                b"\x41\x0d\x42".to_vec(),
                b"\x0d\x0a(\\".to_vec(),
            ]
        );
    }

    /// An array a reader takes is still one after a cut, which splits a string
    /// and adds a number to it: past the elements an array may have, the rest
    /// is a `TJ` of its own, showing on from the last.
    #[test]
    fn an_array_a_cut_makes_too_long_is_written_as_several() {
        // A string and a number to a pair of glyphs: as many pairs as leave
        // room for one element more.
        let mut array = String::from("BT /F0 0.05 Tf 10 50 Td [");
        for (at, letter) in (0..MAX_ELEMENTS / 2).zip(('a'..='z').cycle()) {
            array.push_str(&format!("({letter}{letter}) {} ", 1 + at % 7));
        }
        array.push_str("] TJ (!) Tj ET");
        let shown = |bytes: Vec<u8>| -> Vec<(String, (f64, f64))> {
            let page = crate::Document::open(bytes)
                .expect("it opens")
                .page(0)
                .expect("the page");
            let text = page.text();
            text.lines()
                .into_iter()
                .flat_map(|line| &line.chars)
                .map(|c| (c.text.clone(), c.origin))
                .collect()
        };
        let doc = raw_page("<< /Font << /F0 4 0 R >> >>", &array);
        let read = shown(doc.bytes().to_vec());
        assert_eq!(read.len(), MAX_ELEMENTS);
        // The first glyph of three pairs, each cut leaving its pair a number
        // and a string.
        let cut = [20, 40, 300];
        let areas = cut.map(|at: usize| {
            let (x, y) = read[at].1;
            Redaction {
                area: Rect {
                    x0: x + 0.002,
                    y0: y,
                    x1: x + 0.004,
                    y1: y + 0.01,
                },
                mark: false,
            }
        });
        let (bytes, report) = redact(doc, &areas);
        assert_eq!(report.glyphs, 3);
        assert_eq!(arrays_shown(&bytes), [MAX_ELEMENTS, 2]);
        let kept = shown(bytes);
        assert_eq!(
            kept.len(),
            read.len() - 3,
            "every other glyph is still shown"
        );
        let expected = read.iter().enumerate().filter(|(at, _)| !cut.contains(at));
        for ((_, was), is) in expected.zip(&kept) {
            assert_eq!(was.0, is.0);
            assert!(
                (was.1 .0 - is.1 .0).abs() < 1e-5 && (was.1 .1 - is.1 .1).abs() < 1e-9,
                "{was:?} is at {is:?}"
            );
        }
    }

    /// **Text whose font a `gs` set is redacted as text a `Tf` set** (8.4.5's
    /// `/Font [font size]`), whether the scope's `/Font` names the object or
    /// not: a font a redaction cannot see is text it leaves behind.
    #[test]
    fn text_whose_font_gs_set_is_redacted_as_tf_text() {
        let tf = raw_page(
            "<< /Font << /F0 4 0 R >> >>",
            "BT /F0 12 Tf 10 50 Td (PUBLIC SECRET) Tj ET",
        );
        let (streams, twin) = redact_to_streams(tf, &[second_word()]);
        assert!(
            !streams.contains("SECRET") && streams.contains("PUBLIC"),
            "the `Tf` twin is redacted: {streams}"
        );
        assert!(twin.glyphs > 0);
        for (label, resources) in [
            (
                "named in /Font",
                "<< /Font << /F0 4 0 R >> /ExtGState << /G << /Font [4 0 R 12] >> >> >>",
            ),
            (
                "named only by the state",
                "<< /ExtGState << /G << /Font [4 0 R 12] >> >> >>",
            ),
        ] {
            let doc = raw_page(resources, "/G gs BT 10 50 Td (PUBLIC SECRET) Tj ET");
            let (streams, report) = redact_to_streams(doc, &[second_word()]);
            assert!(
                !streams.contains("SECRET"),
                "{label}: the redacted bytes survive: {streams}"
            );
            assert!(streams.contains("PUBLIC"), "{label}: {streams}");
            assert_eq!(report.glyphs, twin.glyphs, "{label}");
            assert!(
                !report
                    .warnings
                    .iter()
                    .any(|w| matches!(w, RedactionWarning::UnknownFont { .. })),
                "{label}: {:?}",
                report.warnings
            );
        }
    }

    #[test]
    fn text_outside_the_area_survives() {
        let doc = document("PUBLIC SECRET");
        let (streams, _) = redact_to_streams(doc, &[second_word()]);
        assert!(
            streams.contains("PUBLIC"),
            "text outside the rectangle is untouched"
        );
    }

    /// Reading the page back through the engine's own extractor, which is how
    /// anyone looking for the secret would read it.
    #[test]
    fn extraction_no_longer_finds_it() {
        let doc = document("PUBLIC SECRET");
        let (bytes, _) = redact(doc, &[second_word()]);

        let reopened = crate::Document::open(bytes).expect("it reopens");
        let page = reopened.page(0).expect("the page is there");
        let text = page.text().plain_text();
        assert!(
            !text.contains("SECRET"),
            "the extractor must not find it either, got: {text:?}"
        );
        assert!(
            text.contains("PUBLIC"),
            "but it still finds the rest, got: {text:?}"
        );
    }

    #[test]
    fn a_redaction_covering_nothing_removes_nothing() {
        let doc = document("PUBLIC SECRET");
        let (streams, report) = redact_to_streams(
            doc,
            &[Redaction {
                area: Rect {
                    x0: 1000.0,
                    y0: 1000.0,
                    x1: 1100.0,
                    y1: 1100.0,
                },
                mark: false,
            }],
        );

        assert_eq!(report, RedactionReport::default());
        assert!(streams.contains("PUBLIC SECRET"));
    }

    #[test]
    fn an_empty_redaction_list_is_a_no_op() {
        let doc = document("PUBLIC SECRET");
        let (streams, report) = redact_to_streams(doc, &[]);
        assert_eq!(report, RedactionReport::default());
        assert!(streams.contains("PUBLIC SECRET"));
    }

    #[test]
    fn a_marked_redaction_paints_the_area() {
        let doc = document("PUBLIC SECRET");
        let area = Redaction {
            mark: true,
            ..second_word()
        };
        let (streams, _) = redact_to_streams(doc, &[area]);

        assert!(streams.contains(" re f"), "a rectangle is painted");
        assert!(streams.contains("0 g"), "in black");
        assert!(!streams.contains("SECRET"), "and the text is still gone");
    }

    /// Builds a page whose text is placed by a scaling `Tm` rather than by
    /// `Td` with a sized font — `/F0 1 Tf` plus `12 0 0 12 x y Tm` is an
    /// ordinary way to write twelve-point text.
    fn scaled_document(text: &str) -> Arc<CosDocument> {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(400.0, 100.0, |page| {
            page.raw(
                format!(
                    "BT /F0 1 Tf 12 0 0 12 10 50 Tm ({text}) Tj ET
"
                )
                .as_bytes(),
            );
        });
        Arc::new(CosDocument::open(super::tests_support::built(builder)).expect("it opens"))
    }

    /// Reading only `Tm`'s translation left every advance twelve times too
    /// small, so the positions drifted further wrong across the line and the
    /// rectangle cut the wrong glyphs — or none at all.
    #[test]
    fn a_scaling_text_matrix_places_the_glyphs() {
        let doc = scaled_document("PUBLIC SECRET");
        assert!(all_streams(&doc).contains("SECRET"));

        let (streams, report) = redact_to_streams(doc, &[second_word()]);
        assert!(report.glyphs > 0, "something was found to cut");
        assert!(
            !streams.contains("SECRET"),
            "the second word is gone: {streams}"
        );
        assert!(streams.contains("PUBLIC"), "and the first survives");
    }

    /// A redaction rectangle is in page space. Content drawn under a `cm` is
    /// in some other space, and ignoring the transform measured every glyph in
    /// the wrong one — so the rectangle covered the wrong part of the line, or
    /// nothing at all.
    #[test]
    fn a_transform_is_mapped_into_page_space() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(400.0, 200.0, |page| {
            // Everything at double scale: the text is written at (5, 25) in
            // its own space, which is (10, 50) on the page.
            page.raw(
                b"q 2 0 0 2 0 0 cm BT /F0 6 Tf 5 25 Td (PUBLIC SECRET) Tj ET Q
",
            );
        });
        let doc =
            Arc::new(CosDocument::open(super::tests_support::built(builder)).expect("it opens"));
        assert!(all_streams(&doc).contains("SECRET"));

        // In page space the text starts at x = 10 and is 12pt tall. `PUBLIC`
        // ends near x = 65, so a band from 57 rightwards takes the second word.
        let band = Redaction {
            area: Rect {
                x0: 57.0,
                y0: 45.0,
                x1: 400.0,
                y1: 70.0,
            },
            mark: false,
        };

        let (streams, report) = redact_to_streams(doc, &[band]);
        assert!(report.glyphs > 0, "the transform was followed");
        assert!(!streams.contains("SECRET"), "got: {streams}");
        assert!(streams.contains("PUBLIC"), "and the first word survives");
    }

    /// The transform is restored by `Q`, so a rectangle over content outside
    /// the `q`/`Q` pair is not measured through it.
    #[test]
    fn a_transform_does_not_outlive_its_q() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(400.0, 200.0, |page| {
            page.raw(
                b"q 2 0 0 2 0 0 cm BT /F0 6 Tf 5 60 Td (SCALED) Tj ET Q
                  BT /F0 12 Tf 10 30 Td (PLAIN) Tj ET
",
            );
        });
        let doc =
            Arc::new(CosDocument::open(super::tests_support::built(builder)).expect("it opens"));

        // A band over the lower line only, in page space.
        let band = Redaction {
            area: Rect {
                x0: 0.0,
                y0: 25.0,
                x1: 400.0,
                y1: 45.0,
            },
            mark: false,
        };
        let (streams, report) = redact_to_streams(doc, &[band]);
        assert!(report.glyphs > 0);
        assert!(!streams.contains("PLAIN"), "the lower line went");
        assert!(
            streams.contains("SCALED"),
            "and the scaled line, which sits higher, stayed: {streams}"
        );
    }

    /// A form XObject holds content like any other. A redaction that stopped
    /// at the page stream left everything a form drew exactly where it was —
    /// and forms are how most producers place repeated content, so this was a
    /// hole a redaction could drive through.
    #[test]
    fn text_inside_a_form_xobject_is_redacted() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200]\n\
   /Resources << /XObject << /Fm0 5 0 R >> /Font << /F0 6 0 R >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 24 >>\nstream\n\
q 1 0 0 1 0 0 cm /Fm0 Do Q\n\
endstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 200]\n\
   /Resources << /Font << /F0 6 0 R >> >> /Length 46 >>\nstream\n\
BT /F0 12 Tf 10 50 Td (PUBLIC SECRET) Tj ET\n\
endstream\nendobj\n\
6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n";

        let doc = Arc::new(CosDocument::open(bytes).expect("it opens"));
        assert!(
            all_streams(&doc).contains("SECRET"),
            "the needle starts present"
        );

        let (streams, report) = redact_to_streams(doc, &[second_word()]);
        assert!(report.glyphs > 0, "the form was followed into");
        assert!(
            !streams.contains("SECRET"),
            "and the text inside it is gone from every stream: {streams}"
        );
        assert!(streams.contains("PUBLIC"), "the rest survives");
    }

    /// One form drawing `SECRET`, invoked at page y 50 and again at y 200.
    fn twice_placed_form() -> &'static [u8] {
        b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300]\n\
   /Resources << /XObject << /Fm0 5 0 R >> /Font << /F0 6 0 R >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 56 >>\nstream\n\
q 1 0 0 1 0 0 cm /Fm0 Do Q q 1 0 0 1 0 150 cm /Fm0 Do Q\n\
endstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 300]\n\
   /Resources << /Font << /F0 6 0 R >> >> /Length 39 >>\nstream\n\
BT /F0 12 Tf 10 50 Td (SECRET) Tj ET\n\
endstream\nendobj\n\
6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n"
    }

    /// A form drawn twice is measured at *both* placements and cut **only** at
    /// the one the rectangle covers.
    ///
    /// The form draws `SECRET` at page y 50 and again at page y 200; the
    /// rectangle covers the second placement only. That one draws a copy of the
    /// form cut at its own frame, and the uncovered one draws the form as it
    /// was. So, together:
    ///
    /// - the page draws no ink inside the rectangle, and the form object that
    ///   still carries `SECRET` is the one the *first* placement draws;
    /// - the first placement still draws its text, where it was;
    /// - nothing is reported, because nothing was cut wider than asked.
    #[test]
    fn a_form_drawn_twice_is_cut_at_the_placement_the_rectangle_covers() {
        let doc = Arc::new(CosDocument::open(twice_placed_form()).expect("it opens"));
        assert!(
            all_streams(&doc).contains("SECRET"),
            "the needle starts present"
        );

        // The second placement's baseline is page y 200; the first's is y 50.
        let over_the_second = Redaction {
            area: Rect {
                x0: 0.0,
                y0: 190.0,
                x1: 400.0,
                y1: 230.0,
            },
            mark: false,
        };

        let (bytes, report) = redact(doc, &[over_the_second]);
        assert_eq!(
            report.glyphs, 6,
            "the second placement was measured: every glyph of SECRET went"
        );
        assert!(
            report.warnings.is_empty(),
            "and nothing was cut wider than asked: {:?}",
            report.warnings
        );

        // The stream check on its own would pass a build that left the glyph
        // in a second, unreferenced copy. The page has to draw nothing there.
        let bitmap = super::tests_support::render(bytes.clone());
        assert_eq!(
            super::tests_support::ink_in(&bitmap, 300.0, over_the_second.area),
            0,
            "the page draws no ink inside the rectangle"
        );
        // Helvetica is not embedded and this build carries no standard
        // faces, so the page draws no glyph of it anywhere: the ink check
        // above is the stream check's partner, not evidence of what stayed.
        // Extraction is that evidence.
        assert_eq!(
            super::tests_support::lines_of(bytes.clone()),
            vec![(50.0, "SECRET".to_string())],
            "the first placement, which no rectangle covered, still shows SECRET, \
             and only there"
        );

        // The page now draws the second placement from a copy: its content
        // names the copy, and the form object itself is untouched.
        let reopened = CosDocument::open(bytes).expect("it reopens");
        let page = super::tests_support::page_content(&reopened);
        assert!(
            page.contains("/Fm0 Do") && page.contains("/Rd"),
            "one `Do` names the form and the other its copy: {page}"
        );
    }

    /// A form drawn twice under the **same** transform is still one
    /// measurement, because it is one placement.
    ///
    /// This is the half the old `visited` set got right, and the half a fix
    /// that copied a form per `Do` unconditionally would have broken: two
    /// invocations in the same frame are the same rectangle test over the
    /// same geometry, so a second pass has nothing to find and a second copy
    /// would bloat every ordinary file for no gain. No `RepeatedForm` either
    /// — the output is exactly what the rectangles asked for.
    #[test]
    fn a_form_drawn_twice_under_one_transform_is_measured_once() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300]\n\
   /Resources << /XObject << /Fm0 5 0 R >> /Font << /F0 6 0 R >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 56 >>\nstream\n\
q 1 0 0 1 0 150 cm /Fm0 Do Q q 1 0 0 1 0 150 cm /Fm0 Do Q\n\
endstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 300]\n\
   /Resources << /Font << /F0 6 0 R >> >> /Length 39 >>\nstream\n\
BT /F0 12 Tf 10 50 Td (SECRET) Tj ET\n\
endstream\nendobj\n\
6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n";

        let doc = Arc::new(CosDocument::open(bytes).expect("it opens"));
        let band = Redaction {
            area: Rect {
                x0: 0.0,
                y0: 190.0,
                x1: 400.0,
                y1: 230.0,
            },
            mark: false,
        };

        let (streams, report) = redact_to_streams(doc, &[band]);
        assert_eq!(report.glyphs, 6, "the six glyphs of SECRET, counted once");
        assert_eq!(
            report.operations, 1,
            "one showing operator was rewritten, not the same one twice"
        );
        assert!(!streams.contains("SECRET"), "got: {streams}");
        assert!(
            report.warnings.is_empty(),
            "one placement is exact, so nothing is reported: {:?}",
            report.warnings
        );
    }

    /// Both placements covered: each is measured in its own frame, and the
    /// report counts the glyphs each one removed rather than one placement's
    /// twice.
    ///
    /// The rectangle is the full height of the page, so it takes `SECRET` at
    /// page y 50 and at page y 200. The first pass removes all six; the
    /// second pass rewrites what the first left and finds nothing, which is
    /// the arithmetic that keeps `glyphs` a count of glyphs rather than of
    /// passes.
    #[test]
    fn a_form_drawn_twice_with_both_placements_covered_is_cut_at_both() {
        let doc = Arc::new(CosDocument::open(twice_placed_form()).expect("it opens"));
        let whole_page = Redaction {
            area: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 400.0,
                y1: 300.0,
            },
            mark: false,
        };

        let (bytes, report) = redact(doc, &[whole_page]);
        let reopened = CosDocument::open(bytes.clone()).expect("it reopens");
        assert!(
            !all_streams(&reopened).contains("SECRET"),
            "the text is gone from every stream"
        );
        assert_eq!(report.glyphs, 6, "six glyphs, not twelve");

        let bitmap = super::tests_support::render(bytes);
        assert_eq!(
            super::tests_support::ink_in(&bitmap, 300.0, whole_page.area),
            0,
            "and neither placement draws anything"
        );
    }

    /// A form drawn twice that no rectangle touches is exact, so it raises no
    /// warning.
    ///
    /// The guard this pins is that `RepeatedForm` reports a *widened cut*
    /// rather than the mere existence of a second placement. A warning on
    /// every repeated form would fire on most real files, where a header or a
    /// logo is placed on every page, and a warning that is always present is
    /// one nobody reads.
    #[test]
    fn a_form_drawn_twice_that_nothing_is_cut_from_raises_no_warning() {
        let doc = Arc::new(CosDocument::open(twice_placed_form()).expect("it opens"));
        // Between the two baselines: page y 50 and page y 200 are both clear
        // of it.
        let between = Redaction {
            area: Rect {
                x0: 0.0,
                y0: 100.0,
                x1: 400.0,
                y1: 120.0,
            },
            mark: false,
        };

        let (streams, report) = redact_to_streams(doc, &[between]);
        assert_eq!(report.glyphs, 0, "the rectangle covers neither placement");
        assert!(
            streams.contains("SECRET"),
            "so the text stays, at both placements"
        );
        assert!(
            report.warnings.is_empty(),
            "and there is nothing to report: {:?}",
            report.warnings
        );
    }

    /// A form inside a form, the outer one drawn at two placements.
    ///
    /// The inner form is where the text is, and the rectangle covers it only
    /// through the outer form's second placement. Both the transform composed
    /// down through two levels and the guard at the inner level have to be
    /// right for this to be found: the inner form is reached twice, under two
    /// different composed transforms, and the second reach is a placement of
    /// its own.
    ///
    /// And cut there only: the inner form's second placement is a copy, and
    /// the outer form's second placement, whose `Do` has to name that copy,
    /// is a copy too — a copy of a form is a different outcome for every form
    /// that draws it. The first placement of both is the file's own objects,
    /// untouched, and still draws `SECRET`.
    #[test]
    fn a_nested_form_is_measured_at_every_placement_of_its_parent() {
        let doc = Arc::new(CosDocument::open(bytes_of_nested()).expect("it opens"));
        assert!(
            all_streams(&doc).contains("SECRET"),
            "the needle starts present"
        );

        let over_the_second = Redaction {
            area: Rect {
                x0: 0.0,
                y0: 190.0,
                x1: 400.0,
                y1: 230.0,
            },
            mark: false,
        };

        let (bytes, report) = redact(doc, &[over_the_second]);
        assert_eq!(report.glyphs, 6, "the inner form was measured at depth two");
        assert!(
            report.warnings.is_empty(),
            "and cut exactly: {:?}",
            report.warnings
        );

        let bitmap = super::tests_support::render(bytes.clone());
        assert_eq!(
            super::tests_support::ink_in(&bitmap, 300.0, over_the_second.area),
            0,
            "no ink under the rectangle"
        );
        assert_eq!(
            super::tests_support::lines_of(bytes.clone()),
            vec![(50.0, "SECRET".to_string())],
            "the first placement still draws SECRET, where it was"
        );

        // Two copies: the inner form's, and the outer form's that names it.
        let after = CosDocument::open(bytes).expect("it reopens");
        assert_eq!(
            super::tests_support::forms_in(&after),
            4,
            "the two forms and one copy of each, and no more"
        );
    }

    fn area(x0: f64, y0: f64, x1: f64, y1: f64) -> Redaction {
        Redaction {
            area: Rect { x0, y0, x1, y1 },
            mark: false,
        }
    }

    /// A form whose two placements are cut differently is cut exactly at each: one rectangle over `SECRET` at
    /// the lower placement, another over `PUBLIC` at the upper, and each
    /// placement loses exactly the word its own rectangle covered.
    ///
    /// No placement is uncut, so the form's own object takes the first
    /// placement's outcome and the second draws a copy. Nothing anywhere
    /// holds `PUBLIC SECRET` whole: an object no placement draws would still
    /// be in the file, and a copy for every placement would have left the
    /// original exactly that.
    #[test]
    fn a_form_whose_placements_are_cut_differently_is_cut_exactly_at_each() {
        let lower = area(56.0, 45.0, 400.0, 70.0);
        let upper = area(0.0, 195.0, 52.0, 220.0);

        let (bytes, report) = redact(
            Arc::new(
                CosDocument::open(super::tests_support::public_secret_twice()).expect("it opens"),
            ),
            &[lower, upper],
        );
        assert_eq!(report.glyphs, 12, "SECRET below and PUBLIC above");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);

        let lines = super::tests_support::lines_of(bytes.clone());
        assert_eq!(
            lines,
            vec![(50.0, "PUBLIC".to_string()), (200.0, "SECRET".to_string())],
            "each placement kept exactly what its own rectangle did not cover"
        );

        let bitmap = super::tests_support::render(bytes.clone());
        for (covered, what) in [(lower, "SECRET below"), (upper, "PUBLIC above")] {
            assert_eq!(
                super::tests_support::ink_in(&bitmap, 300.0, covered.area),
                0,
                "no ink where {what} was"
            );
        }
        let kept_below = Rect {
            x0: 11.0,
            y0: 51.0,
            x1: 51.0,
            y1: 58.0,
        };
        let kept_above = Rect {
            x0: 57.0,
            y0: 201.0,
            x1: 99.0,
            y1: 208.0,
        };
        for (kept, what) in [(kept_below, "PUBLIC below"), (kept_above, "SECRET above")] {
            assert!(
                super::tests_support::ink_in(&bitmap, 300.0, kept) > 20,
                "{what} is still drawn"
            );
        }

        let streams = all_streams(&CosDocument::open(bytes).expect("it reopens"));
        assert!(
            !streams.contains("PUBLIC SECRET"),
            "no stream holds the uncut text: {streams}"
        );
    }

    /// Placements whose outcomes are the same share one stream: a copy is
    /// per distinct outcome, not per `Do`.
    ///
    /// Three placements, at page y 50, 125 and 200; one tall rectangle takes
    /// `SECRET` from the upper two, which cut identically. The lowest is
    /// uncut and keeps the form's own object, and the upper two share one
    /// copy — one object more than the file had, not two.
    #[test]
    fn placements_that_cut_the_same_share_one_copy() {
        let bytes = super::tests_support::public_secret_drawn_by(
            "q 1 0 0 1 0 0 cm /Fm0 Do Q q 1 0 0 1 0 75 cm /Fm0 Do Q \
             q 1 0 0 1 0 150 cm /Fm0 Do Q",
        );
        let (after, report) = redact(open_arc(bytes), &[area(56.0, 120.0, 400.0, 215.0)]);
        assert_eq!(report.glyphs, 6, "one copy's six, not twelve");
        assert_eq!(
            super::tests_support::lines_of(after.clone()),
            vec![
                (50.0, "PUBLIC SECRET".to_string()),
                (125.0, "PUBLIC".to_string()),
                (200.0, "PUBLIC".to_string()),
            ]
        );
        let reopened = CosDocument::open(after).expect("it reopens");
        assert_eq!(
            super::tests_support::forms_in(&reopened),
            2,
            "the form and one copy for the two placements that cut the same"
        );
    }

    fn open_arc(bytes: Vec<u8>) -> Arc<CosDocument> {
        Arc::new(CosDocument::open(bytes).expect("it opens"))
    }

    /// A second redaction of the page keeps the copies the first one made,
    /// and cuts them where they are drawn.
    ///
    /// The first takes `SECRET` from the lower placement, which gets a copy;
    /// the second takes `PUBLIC` from the upper, which draws the form's own
    /// object. Read back, each placement has lost what its rectangle covered
    /// and nothing else — the same answer as the two rectangles at once.
    #[test]
    fn a_second_redaction_keeps_the_copies_the_first_made() {
        let mut editor = DocumentEditor::new(open_arc(super::tests_support::public_secret_twice()));
        let first = apply(&mut editor, 0, &[area(56.0, 45.0, 400.0, 70.0)]).expect("page 0");
        let second = apply(&mut editor, 0, &[area(0.0, 195.0, 52.0, 220.0)]).expect("page 0");
        assert_eq!((first.glyphs, second.glyphs), (6, 6));
        assert!(first.warnings.is_empty() && second.warnings.is_empty());

        let bytes = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        super::tests_support::held(&editor, &bytes);
        assert_eq!(
            super::tests_support::lines_of(bytes),
            vec![(50.0, "PUBLIC".to_string()), (200.0, "SECRET".to_string())]
        );
    }

    /// A second redaction reaches a copy the first one made, and cuts it.
    ///
    /// The first takes `SECRET` from the lower placement, which is given a
    /// copy holding `PUBLIC`; the second takes `PUBLIC` from the same
    /// placement, which is to say from the copy — an object only the editor
    /// has, so a walk that read forms out of the file would not find it and
    /// would leave `PUBLIC` under the second rectangle.
    #[test]
    fn a_second_redaction_cuts_the_copy_the_first_made() {
        let mut editor = DocumentEditor::new(open_arc(super::tests_support::public_secret_twice()));
        let first = apply(&mut editor, 0, &[area(56.0, 45.0, 400.0, 70.0)]).expect("page 0");
        let second = apply(&mut editor, 0, &[area(0.0, 45.0, 52.0, 70.0)]).expect("page 0");
        assert_eq!((first.glyphs, second.glyphs), (6, 6));

        let bytes = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        super::tests_support::held(&editor, &bytes);
        assert_eq!(
            super::tests_support::lines_of(bytes),
            vec![(200.0, "PUBLIC SECRET".to_string())],
            "the lower placement lost both words, the upper neither"
        );
    }

    /// A second redaction of a form cut in place keeps the first cut: it
    /// reads the form as the editor has it, not as the file had it.
    #[test]
    fn a_second_redaction_of_a_form_keeps_the_first_cut() {
        let mut editor = DocumentEditor::new(open_arc(
            super::tests_support::public_secret_drawn_by("/Fm0 Do"),
        ));
        apply(&mut editor, 0, &[area(56.0, 45.0, 400.0, 70.0)]).expect("page 0");
        apply(&mut editor, 0, &[area(0.0, 45.0, 52.0, 70.0)]).expect("page 0");

        let bytes = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        super::tests_support::held(&editor, &bytes);
        let streams = all_streams(&CosDocument::open(bytes.clone()).expect("it reopens"));
        assert!(
            !streams.contains("PUBLIC") && !streams.contains("SECRET"),
            "neither word is anywhere: {streams}"
        );
        assert!(super::tests_support::lines_of(bytes).is_empty());
    }

    /// When a placement on the page is uncut, the form's own object is left
    /// exactly as it was — so another page that draws the same form still
    /// draws all of it.
    ///
    /// Page one draws the form at y 50 and y 200, page two once at y 50. The
    /// rectangle takes `SECRET` from page one's **first** placement, so the
    /// placement that could keep the form's object is the second: choosing by
    /// order rather than by "uncut" would write page one's cut into the object
    /// page two draws, and page two would lose a word no rectangle on it
    /// covered.
    #[test]
    fn a_form_another_page_draws_is_left_whole_when_a_placement_here_is_uncut() {
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(
            b"F0",
            b"LiberationSerif",
            &crate::subset::tests_support::face()
        ));
        assert!(builder.add_form(
            b"Fm0",
            &tinker_pdf_cos::FormXObject {
                bbox: [0.0, 0.0, 400.0, 300.0],
                matrix: None,
                group: None,
                content: b"BT /F0 12 Tf 10 50 Td (PUBLIC SECRET) Tj ET",
            }
        ));
        builder.add_page(400.0, 300.0, |p| {
            p.raw(b"q 1 0 0 1 0 0 cm /Fm0 Do Q q 1 0 0 1 0 150 cm /Fm0 Do Q");
        });
        builder.add_page(400.0, 300.0, |p| p.raw(b"/Fm0 Do"));

        let (bytes, report) = redact(
            open_arc(super::tests_support::built(builder)),
            &[area(56.0, 45.0, 400.0, 70.0)],
        );
        assert_eq!(report.glyphs, 6);
        assert_eq!(
            super::tests_support::lines_of(bytes.clone()),
            vec![
                (50.0, "PUBLIC".to_string()),
                (200.0, "PUBLIC SECRET".to_string())
            ]
        );
        assert_eq!(
            super::tests_support::lines_on(bytes, 1),
            vec![(50.0, "PUBLIC SECRET".to_string())],
            "page two was not redacted and lost nothing"
        );
    }

    /// A form placed more times than [`MAX_PLACEMENTS`] is cut in its one
    /// stream — and so is **every form it draws**.
    ///
    /// The text is in `Fm1`, drawn only through `Fm0`, and `Fm0` is placed
    /// past the cap, so `Fm0`'s placements share one stream whose `/Fm1 Do`
    /// is never pointed at a copy. Were `Fm1` cut exactly, its covered
    /// placement would get a copy nothing draws, and the stream every `Fm0`
    /// placement draws would still name `Fm1`'s own object — uncut, because
    /// most of its placements are. So it is not: `Fm1` is cut in place too,
    /// `SECRET` is in no stream, and both forms are named.
    #[test]
    fn a_form_drawn_by_one_placed_past_the_cap_is_cut_with_it() {
        let placements = MAX_PLACEMENTS + 2;
        let mut content = String::new();
        for i in 0..placements {
            content.push_str(&format!("q 1 0 0 1 0 {} cm /Fm0 Do Q\n", i * 4));
        }
        let inner = "BT /F0 12 Tf 10 50 Td (SECRET) Tj ET";
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 600]\n\
             /Resources << /XObject << /Fm0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
        );
        out.push_str(&super::tests_support::stream_object(4, &content));
        out.push_str(
            "5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 600]\n\
             /Resources << /XObject << /Fm1 7 0 R >> >> /Length 8 >>\nstream\n\
             /Fm1 Do\nendstream\nendobj\n",
        );
        out.push_str("6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n");
        out.push_str(&format!(
            "7 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 600]\n\
             /Resources << /Font << /F0 6 0 R >> >> /Length {} >>\nstream\n\
             {inner}\nendstream\nendobj\n",
            inner.len() + 1
        ));
        out.push_str("trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n");

        let (streams, report) =
            redact_to_streams(open_arc(out.into_bytes()), &[area(0.0, 45.0, 400.0, 65.0)]);
        assert!(!streams.contains("SECRET"), "got: {streams}");
        assert_eq!(
            report.warnings,
            vec![
                RedactionWarning::RepeatedForm {
                    form: b"Fm0".to_vec(),
                    placements: MAX_PLACEMENTS,
                },
                RedactionWarning::RepeatedForm {
                    form: b"Fm1".to_vec(),
                    placements: MAX_PLACEMENTS,
                },
            ]
        );
    }

    /// `SECRET` in `Fm1`, drawn only through `Fm0`, which the page draws at
    /// page y 0 and again 150 points up.
    fn bytes_of_nested() -> Vec<u8> {
        b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300]\n\
   /Resources << /XObject << /Fm0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 56 >>\nstream\n\
q 1 0 0 1 0 0 cm /Fm0 Do Q q 1 0 0 1 0 150 cm /Fm0 Do Q\n\
endstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 300]\n\
   /Resources << /XObject << /Fm1 7 0 R >> >> /Length 10 >>\nstream\n\
/Fm1 Do\n\
endstream\nendobj\n\
6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
7 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 300]\n\
   /Resources << /Font << /F0 6 0 R >> >> /Length 39 >>\nstream\n\
BT /F0 12 Tf 10 50 Td (SECRET) Tj ET\n\
endstream\nendobj\n\
trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n"
            .to_vec()
    }

    /// An image drawn twice and covered only at its **second** placement is
    /// scrubbed.
    ///
    /// The same `visited` set caused this, and it is the same silent failure
    /// — `images: 0`, reading exactly like a rectangle over nothing. An image
    /// needs no copy to fix it: it is replaced whole or not at all, so every
    /// placement is tested and the first covered one scrubs it, once.
    #[test]
    fn an_image_drawn_twice_is_scrubbed_from_its_second_placement() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"%PDF-1.7\n");
        bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        bytes.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        bytes.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300]\n\
              /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
        );
        // The first placement sits at page y 10..40, the second at y 210..240.
        let content = b"q 30 0 0 30 60 10 cm /Im0 Do Q q 30 0 0 30 60 210 cm /Im0 Do Q\n";
        bytes.extend_from_slice(
            format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes(),
        );
        bytes.extend_from_slice(content);
        bytes.extend_from_slice(b"endstream\nendobj\n");
        bytes.extend_from_slice(
            b"5 0 obj\n<< /Type /XObject /Subtype /Image /Width 2 /Height 2\n\
              /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 4 >>\nstream\n",
        );
        bytes.extend_from_slice(&[0x11, 0x22, 0x33, 0x44]);
        bytes.extend_from_slice(b"\nendstream\nendobj\n");
        bytes.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n");

        let doc = Arc::new(CosDocument::open(bytes).expect("it opens"));
        let over_the_second = Redaction {
            area: Rect {
                x0: 50.0,
                y0: 200.0,
                x1: 120.0,
                y1: 250.0,
            },
            mark: false,
        };

        let (_, report) = redact(doc, &[over_the_second]);
        assert_eq!(
            report.images, 1,
            "the second placement was tested and the samples went"
        );
    }

    /// A form that invokes itself must not recurse forever.
    #[test]
    fn a_self_referential_form_terminates() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200]\n\
   /Resources << /XObject << /Fm0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 10 >>\nstream\n\
/Fm0 Do\n\
endstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 200]\n\
   /Resources << /XObject << /Fm0 5 0 R >> >> /Length 10 >>\nstream\n\
/Fm0 Do\n\
endstream\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n";

        let doc = Arc::new(CosDocument::open(bytes).expect("it opens"));
        let (_, report) = redact_to_streams(doc, &[second_word()]);
        assert_eq!(report.glyphs, 0, "there is no text, and it terminated");
    }

    /// A page drawing `/Fm1`, which draws `/Fm2`, and so on down to
    /// `/Fm{levels}`, which draws `PUBLIC SECRET` in Helvetica at 12 points
    /// from (10, 50) — the line [`document`] draws, at the bottom of a chain.
    fn nested(levels: u32) -> Arc<CosDocument> {
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 100]\n\
             /Resources << /XObject << /Fm1 10 0 R >> >> /Contents 4 0 R >>\nendobj\n",
        );
        out.push_str("4 0 obj\n<< /Length 8 >>\nstream\n/Fm1 Do\nendstream\nendobj\n");
        out.push_str("5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n");
        for level in 1..=levels {
            let body = if level == levels {
                "BT /F0 12 Tf 10 50 Td (PUBLIC SECRET) Tj ET".to_string()
            } else {
                format!("/Fm{} Do", level + 1)
            };
            out.push_str(&format!(
                "{} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 100]\n\
                 /Resources << /XObject << /Fm{} {} 0 R >> /Font << /F0 5 0 R >> >>\n\
                 /Length {} >>\nstream\n{body}\nendstream\nendobj\n",
                9 + level,
                level + 1,
                10 + level,
                body.len() + 1
            ));
        }
        out.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
            10 + levels
        ));
        Arc::new(CosDocument::open(out.into_bytes()).expect("it opens"))
    }

    fn plain_text(bytes: Vec<u8>) -> String {
        crate::Document::open(bytes)
            .expect("it opens")
            .page(0)
            .expect("the page")
            .text()
            .plain_text()
    }

    /// Text sixteen forms down — as deep as this engine's interpreter draws
    /// — is redacted.
    #[test]
    fn text_as_deep_in_forms_as_the_renderer_draws_is_redacted() {
        let doc = nested(16);
        let before = plain_text(doc.bytes().to_vec());
        assert!(
            before.contains("PUBLIC SECRET"),
            "the renderer draws all sixteen levels: {before:?}"
        );
        let (bytes, report) = redact(doc, &[second_word()]);
        assert_eq!(report.glyphs, 6, "SECRET, sixteen forms down");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let text = plain_text(bytes.clone());
        assert!(
            text.contains("PUBLIC") && !text.contains("SECRET"),
            "{text:?}"
        );
        let streams = all_streams(&CosDocument::open(bytes).expect("it reopens"));
        assert!(!streams.contains("SECRET"), "{streams}");
    }

    /// The other side of the same line, pinned so that the two limits cannot
    /// drift apart unseen: seventeen levels down the interpreter draws
    /// nothing, and the walk still measures — the one level it goes past the
    /// renderer, toward removal — so a renderer that one day draws deeper
    /// fails this before it leaves a redaction behind.
    #[test]
    fn the_renderer_draws_no_deeper_than_the_walk_measures() {
        let doc = nested(17);
        let before = plain_text(doc.bytes().to_vec());
        assert!(
            !before.contains("SECRET"),
            "the interpreter stops at sixteen: {before:?}"
        );
        let (_, report) = redact(doc, &[second_word()]);
        assert_eq!(report.glyphs, 6, "the walk measured the seventeenth level");
    }

    /// A form that invokes itself under a transform that **moves each round**
    /// must terminate too, and this is the case the object-number guard used
    /// to cover for free.
    ///
    /// Every round is a genuinely different placement — the form lands ten
    /// points further up the page each time — so no comparison of matrices
    /// may call two of them one, and none does. What stops it is a pair of
    /// counts: `MAX_FORM_DEPTH` bounds a chain that recurses, which is this
    /// one, and `MAX_PLACEMENTS` bounds one that spreads
    /// (`a_form_placed_more_times_than_the_cap_saturates_its_count`). That is
    /// the whole reason the placement key is bitwise rather than a tolerance:
    /// a tolerance would have to be loose enough to stop this, and would then
    /// be loose enough to call two real placements one and leave one of them
    /// uncut.
    ///
    /// Each round is a `Do` inside the form, so the chain is bounded by the
    /// depth and the count is `MAX_FORM_DEPTH` placements plus the one the
    /// page itself made.
    #[test]
    fn a_self_referential_form_under_a_moving_transform_terminates() {
        let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200]\n\
   /Resources << /XObject << /Fm0 5 0 R >> /Font << /F0 6 0 R >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 10 >>\nstream\n\
/Fm0 Do\n\
endstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 200]\n\
   /Resources << /XObject << /Fm0 5 0 R >> /Font << /F0 6 0 R >> >>\n\
   /Length 60 >>\nstream\n\
BT /F0 12 Tf 10 50 Td (SECRET) Tj ET\n\
q 1 0 0 1 0 10 cm /Fm0 Do Q\n\
endstream\nendobj\n\
6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n";

        let doc = Arc::new(CosDocument::open(bytes).expect("it opens"));
        let band = Redaction {
            area: Rect {
                x0: 0.0,
                y0: 45.0,
                x1: 400.0,
                y1: 65.0,
            },
            mark: false,
        };

        let (streams, report) = redact_to_streams(doc, &[band]);
        assert_eq!(
            report.glyphs, 6,
            "the placement under the rectangle was measured"
        );
        assert!(!streams.contains("SECRET"), "and cut: {streams}");
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::RepeatedForm {
                form: b"Fm0".to_vec(),
                placements: MAX_FORM_DEPTH as usize + 1,
            }],
            "the page's placement and one per level of depth, and then it stops"
        );
    }

    /// A form placed more times than [`MAX_PLACEMENTS`] has the placements
    /// past the cap measured against nothing, and the saturated count in the
    /// warning is what says so.
    ///
    /// This is the one case where `RepeatedForm` still means content may have
    /// *survived* under a rectangle rather than only that too much went, so
    /// the two have to be tellable apart from the report alone — a count
    /// equal to the cap is the signal, and it is why the field is a count
    /// rather than a flag.
    #[test]
    fn a_form_placed_more_times_than_the_cap_saturates_its_count() {
        let placements = MAX_PLACEMENTS + 6;
        let mut content = String::new();
        for i in 0..placements {
            // Each one four points further up: every placement distinct, and
            // all of them clear of the rectangle except the first.
            content.push_str(&format!("q 1 0 0 1 0 {} cm /Fm0 Do Q\n", i * 4));
        }

        let form = "BT /F0 12 Tf 10 50 Td (SECRET) Tj ET";
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 600]\n\
             /Resources << /XObject << /Fm0 5 0 R >> /Font << /F0 6 0 R >> >>\n\
             /Contents 4 0 R >>\nendobj\n",
        );
        out.push_str(&format!(
            "4 0 obj\n<< /Length {} >>\nstream\n{content}endstream\nendobj\n",
            content.len()
        ));
        out.push_str(&format!(
            "5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 600]\n\
             /Resources << /Font << /F0 6 0 R >> >> /Length {} >>\nstream\n\
             {form}\nendstream\nendobj\n",
            form.len() + 1
        ));
        out.push_str("6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n");
        out.push_str("trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n");

        let doc = Arc::new(CosDocument::open(out.into_bytes()).expect("it opens"));
        let over_the_first = Redaction {
            area: Rect {
                x0: 0.0,
                y0: 45.0,
                x1: 400.0,
                y1: 65.0,
            },
            mark: false,
        };

        let (streams, report) = redact_to_streams(doc, &[over_the_first]);
        assert!(!streams.contains("SECRET"), "got: {streams}");
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::RepeatedForm {
                form: b"Fm0".to_vec(),
                placements: MAX_PLACEMENTS,
            }],
            "the count saturates at the cap rather than reporting {placements}"
        );
    }

    /// A form, as object `number`, showing `glyphs` boxed glyphs one point
    /// wide along y 50 — glyph `j` at x `j` — and then an inline image of
    /// `filler` samples well clear of any rectangle near the origin, which
    /// every cut carries back whole: so each cut is as large as `filler`
    /// says.
    fn wide_form(number: u32, glyphs: usize, filler: usize) -> Vec<u8> {
        let mut form = Vec::new();
        for j in 0..glyphs {
            form.extend_from_slice(format!("BT /F0 1 Tf {j} 50 Td (A) Tj ET\n").as_bytes());
        }
        form.extend_from_slice(
            format!("q 1 0 0 1 190 190 cm BI /W {filler} /H 1 /CS /G /BPC 8 ID ").as_bytes(),
        );
        form.extend(std::iter::repeat_n(0u8, filler));
        form.extend_from_slice(b" EI Q");
        let mut out = format!(
            "{number} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [-50 0 250 200]\n\
             /Resources << /Font << /F0 4 0 R >> >> /Length {} >>\nstream\n",
            form.len()
        )
        .into_bytes();
        out.extend_from_slice(&form);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        out
    }

    /// A page drawing `/Fm0` `placements` times, placement `i` moved `i`
    /// points left, so a rectangle over x 0.25..0.75 covers the form's glyph
    /// `i` at placement `i` and no other: as many distinct cuts as
    /// placements, of `filler` bytes or so each ([`wide_form`]), and every
    /// one the same length. With `second`, the page then draws `/Fm1` — two
    /// glyphs and that many samples — twice, cut at a different glyph at
    /// each.
    fn forty_cuts(placements: usize, filler: usize, second: Option<usize>) -> (Vec<u8>, Redaction) {
        let mut page: String = (0..placements)
            .map(|i| format!("q 1 0 0 1 -{i} 0 cm /Fm0 Do Q\n"))
            .collect();
        if second.is_some() {
            page.push_str("/Fm1 Do q 1 0 0 1 -1 0 cm /Fm1 Do Q\n");
        }

        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.7\n");
        out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
              /Resources << /Font << /F0 4 0 R >> /XObject << /Fm0 8 0 R /Fm1 9 0 R >> >>\n\
              /Contents 7 0 R >>\nendobj\n",
        );
        out.extend_from_slice(
            super::tests_support::boxed_font(4, super::tests_support::DEFAULT_FONT_MATRIX)
                .as_bytes(),
        );
        out.extend_from_slice(
            super::tests_support::stream_object(5, super::tests_support::BOX_PROCEDURE).as_bytes(),
        );
        out.extend_from_slice(super::tests_support::stream_object(7, &page).as_bytes());
        out.extend_from_slice(&wide_form(8, 40, filler));
        if let Some(filler) = second {
            out.extend_from_slice(&wide_form(9, 2, filler));
        }
        out.extend_from_slice(b"trailer\n<< /Size 10 /Root 1 0 R >>\n%%EOF\n");

        let over = Redaction {
            area: Rect {
                x0: 0.25,
                y0: 49.5,
                x1: 0.75,
                y1: 51.5,
            },
            mark: false,
        };
        (out, over)
    }

    /// [`MAX_FORM_COPY_BYTES`] fires: forty cuts of a mebibyte each are more
    /// than a redaction holds, so the form lets its cuts go and is cut in
    /// place, every placement's glyph gone from the one stream and the
    /// widened cut named. What it let go is given back: `/Fm1`, drawn after
    /// it with two cuts of three quarters of a mebibyte, is still cut
    /// exactly, a copy for its second placement. Below the budget the first
    /// page is cut exactly too, a copy per placement, and nothing is named.
    #[test]
    fn a_walk_past_its_copy_budget_cuts_the_form_in_place() {
        let (bytes, over) = forty_cuts(40, 1 << 20, Some(768 << 10));
        let (after, report) = redact(open_arc(bytes), &[over]);
        assert_eq!(report.glyphs, 42, "glyph i at placement i, forty-two times");
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::RepeatedForm {
                form: b"Fm0".to_vec(),
                placements: 40,
            }]
        );
        let doc = CosDocument::open(after).expect("it reopens");
        assert_eq!(
            super::tests_support::forms_in(&doc),
            3,
            "/Fm0 cut in place, /Fm1 and its copy"
        );

        let (bytes, over) = forty_cuts(40, 1 << 10, None);
        let (after, report) = redact(open_arc(bytes), &[over]);
        assert_eq!(report.glyphs, 40);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let doc = CosDocument::open(after).expect("it reopens");
        assert_eq!(
            super::tests_support::forms_in(&doc),
            40,
            "a copy per placement"
        );
    }

    /// The budget is held to the cut: forty cuts that fit in
    /// [`MAX_FORM_COPY_BYTES`] are cut exactly, and forty that pass it by
    /// less than one cut are not — the fortieth is the one it cannot pay
    /// for, and is refused before it is held rather than after.
    ///
    /// Every cut of [`forty_cuts`] is the same length, `filler` plus what
    /// the forty glyph runs rewrite to, and that overhead is measured here
    /// rather than assumed: one placement's cut, written back in place, is
    /// one cut. The probe's filler has as many digits as the two below, so
    /// `/W` writes the same width in all three.
    #[test]
    fn the_copy_budget_is_held_to_the_cut() {
        let probe = 500_000;
        let (bytes, over) = forty_cuts(1, probe, None);
        let (after, _) = redact(open_arc(bytes), &[over]);
        let doc = CosDocument::open(after).expect("it reopens");
        let cut = doc
            .stream_decoded(ObjRef::new(8, 0))
            .expect("the form decodes")
            .len();
        let overhead = cut - probe;

        // Forty cuts of exactly the budget's fortieth, and forty of one byte
        // more than its fortieth: the first fits, the second passes it in
        // its fortieth cut and in nothing before.
        let fits = MAX_FORM_COPY_BYTES / 40;
        let passes = MAX_FORM_COPY_BYTES / 40 + 1;
        assert!(39 * passes <= MAX_FORM_COPY_BYTES && 40 * passes > MAX_FORM_COPY_BYTES);
        for (each, named) in [(fits, false), (passes, true)] {
            let (bytes, over) = forty_cuts(40, each - overhead, None);
            let (_, report) = redact(open_arc(bytes), &[over]);
            assert_eq!(report.glyphs, 40);
            assert_eq!(
                !report.warnings.is_empty(),
                named,
                "cuts of {each} bytes: {:?}",
                report.warnings
            );
        }
    }

    /// An image under a redaction is scrubbed, not covered. A rectangle
    /// painted over a photograph removes nothing at all: the samples stay in
    /// the file for anyone who decompresses it.
    #[test]
    fn an_image_under_a_redaction_is_scrubbed() {
        let doc = image_page();
        assert!(
            all_streams(&doc).contains("SECRETPIXEL"),
            "the samples start present"
        );

        // The image occupies 60..160 by 50..150 on the page.
        let over_the_image = Redaction {
            area: Rect {
                x0: 80.0,
                y0: 70.0,
                x1: 120.0,
                y1: 110.0,
            },
            mark: false,
        };
        let (streams, report) = redact_to_streams(doc, &[over_the_image]);

        assert_eq!(report.images, 1, "the image was scrubbed");
        assert!(
            !streams.contains("SECRETPIXEL"),
            "and its samples are gone from every stream: {streams}"
        );
    }

    /// The four numbers of a rectangle are two of its corners, whichever two they are
    /// (7.9.5), and one that is given from any of them covers the images that it covers from
    /// the lower left, as it covers the text: an image that is an object, and an inline one.
    #[test]
    fn a_rectangle_covers_an_image_from_whichever_corner_it_is_given() {
        let inline = inline_image_page("/W 2 /H 2 /CS /G /BPC 8");
        let inline = Arc::new(CosDocument::open(inline).expect("it opens"));
        for [x0, y0, x1, y1] in [
            [5.0, 5.0, 120.0, 110.0],
            [120.0, 5.0, 5.0, 110.0],
            [5.0, 110.0, 120.0, 5.0],
            [120.0, 110.0, 5.0, 5.0],
        ] {
            let over = Redaction {
                area: Rect { x0, y0, x1, y1 },
                mark: false,
            };
            let (streams, report) = redact_to_streams(image_page(), &[over]);
            assert_eq!(report.images, 1, "{over:?}");
            assert!(!streams.contains("SECRETPIXEL"), "{over:?}: {streams}");
            let (streams, report) = redact_to_streams(Arc::clone(&inline), &[over]);
            assert_eq!((report.glyphs, report.images), (6, 1), "{over:?}");
            assert!(!streams.contains("\u{10} 0@"), "{over:?}: {streams:?}");
        }
    }

    /// A page that draws an image of sixteen gray samples, which spell a text, at
    /// x 60..160, y 50..150.
    fn image_page() -> Arc<CosDocument> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"%PDF-1.7\n");
        bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        bytes.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        bytes.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200]\n\
              /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
        );
        let content = b"q 100 0 0 100 60 50 cm /Im0 Do Q\n";
        bytes.extend_from_slice(
            format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes(),
        );
        bytes.extend_from_slice(content);
        bytes.extend_from_slice(b"endstream\nendobj\n");

        // Recognisable samples, so their absence is checkable.
        let samples = b"SECRETPIXELDATA!";
        bytes.extend_from_slice(
            format!(
                "5 0 obj\n<< /Type /XObject /Subtype /Image /Width 4 /Height 4\n\
                 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length {} >>\nstream\n",
                samples.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(samples);
        bytes.extend_from_slice(b"\nendstream\nendobj\n");
        bytes.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n");
        Arc::new(CosDocument::open(bytes).expect("it opens"))
    }

    /// A page with an inline image of four gray samples at x 100..150,
    /// y 100..150, and `SECRET` in the boxed Type 3 font at x 10..70, y 10..20.
    fn inline_image_page(dictionary: &str) -> Vec<u8> {
        let mut content = format!("q 50 0 0 50 100 100 cm BI {dictionary} ID ").into_bytes();
        content.extend_from_slice(&[0x10, 0x20, 0x30, 0x40]);
        content.extend_from_slice(b" EI Q BT /F0 10 Tf 10 10 Td (SECRET) Tj ET");
        let body = String::from_utf8(content).expect("ASCII");
        super::tests_support::boxed_glyph_document(
            200.0,
            200.0,
            super::tests_support::DEFAULT_FONT_MATRIX,
            &body,
        )
    }

    /// An inline image on a redacted page comes back **byte for byte**.
    ///
    /// 8.9.7's samples are not tokens. These four — a control byte, a space, a
    /// `0` and an `@` — read as tokens and written back would be three bytes.
    #[test]
    fn an_inline_image_is_carried_through_a_rewrite_byte_for_byte() {
        let bytes = inline_image_page("/W 2 /H 2 /CS /G /BPC 8");
        let text = Rect {
            x0: 0.0,
            y0: 5.0,
            x1: 200.0,
            y1: 25.0,
        };
        let before = super::tests_support::render(bytes.clone());

        let (after, report) = redact(
            Arc::new(CosDocument::open(bytes).expect("it opens")),
            &[Redaction {
                area: text,
                mark: false,
            }],
        );
        assert_eq!((report.glyphs, report.images), (6, 0));
        let streams = all_streams(&CosDocument::open(after.clone()).expect("it reopens"));
        assert!(
            streams.contains("ID \u{10} 0@ EI"),
            "the samples are there as they were: {streams:?}"
        );
        assert_eq!(
            super::tests_support::differing_outside(
                &before,
                &super::tests_support::render(after),
                200.0,
                text
            ),
            0,
            "and the image draws exactly as it did"
        );
    }

    /// An inline image under a rectangle is scrubbed, as an XObject image is:
    /// whole, to one blank sample, and counted.
    #[test]
    fn an_inline_image_under_a_redaction_is_scrubbed() {
        for (dictionary, what) in [
            ("/W 2 /H 2 /CS /G /BPC 8", "an image"),
            ("/IM true /W 2 /H 2 /BPC 1", "a stencil mask"),
        ] {
            let bytes = inline_image_page(dictionary);
            let over = Rect {
                x0: 120.0,
                y0: 120.0,
                x1: 130.0,
                y1: 130.0,
            };
            let image = Rect {
                x0: 101.0,
                y0: 101.0,
                x1: 149.0,
                y1: 149.0,
            };
            assert!(
                super::tests_support::ink_in(
                    &super::tests_support::render(bytes.clone()),
                    200.0,
                    image
                ) > 0,
                "{what} starts inked"
            );

            let (after, report) = redact(
                Arc::new(CosDocument::open(bytes).expect("it opens")),
                &[Redaction {
                    area: over,
                    mark: false,
                }],
            );
            assert_eq!((report.glyphs, report.images), (0, 1), "{what}");
            let streams = all_streams(&CosDocument::open(after.clone()).expect("it reopens"));
            assert!(
                !streams.contains("\u{10} 0@"),
                "{what}'s samples are gone: {streams:?}"
            );
            // A stencil stays a stencil: a gray sample in its place would
            // paint a white square over whatever the mask left showing.
            assert_eq!(
                streams.contains("BI /IM true /W 1 /H 1 /BPC 1 ID"),
                dictionary.starts_with("/IM"),
                "{what} is replaced by its own kind: {streams:?}"
            );
            assert_eq!(
                super::tests_support::ink_in(&super::tests_support::render(after), 200.0, image),
                0,
                "{what} draws nothing"
            );
        }
    }

    /// A page whose form `/Fm0` (object 8) draws a two-by-two inline image
    /// over (100, 100)–(150, 150) of its own space, then `form_tail`. The
    /// page's content is `page`, and `page_extra` is written into the page
    /// dictionary — an `/Annots` array that shows the same form as an
    /// appearance, for one.
    fn inline_image_form_document(page: &str, form_tail: &str, page_extra: &str) -> Vec<u8> {
        let mut form = b"q 50 0 0 50 100 100 cm BI /W 2 /H 2 /CS /G /BPC 8 ID ".to_vec();
        form.extend_from_slice(&[0x10, 0x20, 0x30, 0x40]);
        form.extend_from_slice(b" EI Q ");
        form.extend_from_slice(form_tail.as_bytes());

        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.7\n");
        out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.extend_from_slice(
            format!(
                "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
                 /Resources << /XObject << /Fm0 8 0 R >> >> /Contents 7 0 R {page_extra} >>\n\
                 endobj\n"
            )
            .as_bytes(),
        );
        out.extend_from_slice(super::tests_support::stream_object(7, page).as_bytes());
        out.extend_from_slice(
            format!(
                "8 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 200 200]\n\
                 /Resources << /XObject << /Fm0 8 0 R >> >> /Length {} >>\nstream\n",
                form.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(&form);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        out.extend_from_slice(b"trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n");
        out
    }

    /// An inline image a **form** draws is scrubbed when a rectangle covers
    /// it — at a form drawn once, at one drawn twice with both placements
    /// covered, in an annotation's appearance, and in a form that draws
    /// itself, whose placements are cut together. No glyph goes with it, so the
    /// image alone is what makes the form one that has to be written.
    #[test]
    fn an_inline_image_a_form_draws_under_a_redaction_is_scrubbed() {
        let annotation = "/Annots [<< /Type /Annot /Subtype /Square /Rect [0 0 200 200] \
                          /AP << /N 8 0 R >> >>]";
        for (page, tail, extra, what) in [
            ("/Fm0 Do", "", "", "a form drawn once"),
            (
                "/Fm0 Do q 1 0 0 1 0.5 0 cm /Fm0 Do Q",
                "",
                "",
                "a form drawn twice, both placements covered",
            ),
            ("", "", annotation, "an annotation's appearance"),
            ("/Fm0 Do", "/Fm0 Do", "", "a form that draws itself"),
        ] {
            let bytes = inline_image_form_document(page, tail, extra);
            let over = Rect {
                x0: 120.0,
                y0: 120.0,
                x1: 130.0,
                y1: 130.0,
            };
            let image = Rect {
                x0: 101.0,
                y0: 101.0,
                x1: 149.0,
                y1: 149.0,
            };
            assert!(
                super::tests_support::ink_in(
                    &super::tests_support::render(bytes.clone()),
                    200.0,
                    image
                ) > 0,
                "{what}: the image starts inked"
            );

            let (after, report) = redact(
                Arc::new(CosDocument::open(bytes).expect("it opens")),
                &[Redaction {
                    area: over,
                    mark: false,
                }],
            );
            assert_eq!(report.images, 1, "{what}: {report:?}");
            let streams = all_streams(&CosDocument::open(after.clone()).expect("it reopens"));
            assert!(
                !streams.contains("\u{10} 0@"),
                "{what}: the samples are gone: {streams:?}"
            );
            assert_eq!(
                super::tests_support::ink_in(&super::tests_support::render(after), 200.0, image),
                0,
                "{what}: the image draws nothing"
            );
        }
    }

    /// An inline image already scrubbed is not scrubbed again: a second
    /// redaction over it reports nothing removed, because nothing was.
    #[test]
    fn an_inline_image_already_blank_is_not_counted_again() {
        let bytes = inline_image_page("/W 2 /H 2 /CS /G /BPC 8");
        let over = Redaction {
            area: Rect {
                x0: 120.0,
                y0: 120.0,
                x1: 130.0,
                y1: 130.0,
            },
            mark: false,
        };
        let (once, first) = redact(
            Arc::new(CosDocument::open(bytes).expect("it opens")),
            &[over],
        );
        let (_, second) = redact(
            Arc::new(CosDocument::open(once).expect("it reopens")),
            &[over],
        );
        assert_eq!((first.images, second.images), (1, 0));
    }

    /// An image the redaction does not touch is left alone. Scrubbing every
    /// image on a page would destroy content nobody asked to remove.
    #[test]
    fn an_image_outside_the_redaction_survives() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"%PDF-1.7\n");
        bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        bytes.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        bytes.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200]\n\
              /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
        );
        let content = b"q 20 0 0 20 5 5 cm /Im0 Do Q\n";
        bytes.extend_from_slice(
            format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes(),
        );
        bytes.extend_from_slice(content);
        bytes.extend_from_slice(b"endstream\nendobj\n");

        let samples = b"KEEPTHESEPIXELS!";
        bytes.extend_from_slice(
            format!(
                "5 0 obj\n<< /Type /XObject /Subtype /Image /Width 4 /Height 4\n\
                 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length {} >>\nstream\n",
                samples.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(samples);
        bytes.extend_from_slice(b"\nendstream\nendobj\n");
        bytes.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n");

        let doc = Arc::new(CosDocument::open(bytes).expect("it opens"));

        // Far from the image, which sits at 5..25 on both axes.
        let elsewhere = Redaction {
            area: Rect {
                x0: 300.0,
                y0: 150.0,
                x1: 380.0,
                y1: 190.0,
            },
            mark: false,
        };
        let (streams, report) = redact_to_streams(doc, &[elsewhere]);

        assert_eq!(report.images, 0);
        assert!(
            streams.contains("KEEPTHESE"),
            "an untouched image keeps its samples"
        );
    }

    #[test]
    fn a_page_that_does_not_exist_is_refused() {
        let doc = document("text");
        let mut editor = DocumentEditor::new(doc);
        assert!(apply(&mut editor, 9, &[second_word()]).is_none());
    }

    /// Removing the middle of a line must not shift what follows it: the gap
    /// is re-emitted as a `TJ` displacement.
    #[test]
    fn surviving_text_keeps_its_position() {
        let doc = document("AAA BBB CCC");
        let (streams, report) = redact_to_streams(
            doc,
            &[Redaction {
                // A band over the middle word only. In 12pt Helvetica
                // `AAA ` ends at 37.35 and ` CCC` starts at 61.36, so this
                // takes all three Bs and neither space.
                area: Rect {
                    x0: 37.5,
                    y0: 45.0,
                    x1: 61.0,
                    y1: 70.0,
                },
                mark: false,
            }],
        );

        assert!(report.glyphs > 0);
        assert!(streams.contains("] TJ"), "re-emitted as an array");
        assert_eq!(report.glyphs, 3, "the three Bs and nothing else");
        assert!(
            streams.contains("AAA") && streams.contains("CCC"),
            "the outer words survive: {streams}"
        );
        assert!(!streams.contains("BBB"), "the middle word is gone");
    }

    /// A form whose content was **compressed** is written back as a stream
    /// that decodes.
    ///
    /// The rewrite hands the writer plain operators. With the file's own stream
    /// dictionary over them a `/FlateDecode` form would keep its `/Filter` on
    /// bytes that were never deflated, a stream no reader can decode: the form
    /// would draw nothing, the text nobody asked to remove included, and the
    /// strict validator names it (7.4). It would show at every level, and every one
    /// is asserted: the validator, the streams, extraction and the ink. With both
    /// writer settings too, since `compress` encodes plain bytes and so would hide
    /// it.
    #[test]
    fn a_compressed_form_is_written_back_as_a_stream_that_decodes() {
        use super::tests_support::{compressed_form_document, ink_in, open, render};

        // Ten-point boxes one em wide from x 20: `PUBLIC` is x 20..80 and
        // `SECRET` is x 80..140, all on y 100..110. The Helvetica line below
        // is for the extractor: `PUBLIC ` ends near x 59 at ten point.
        let doc = open(compressed_form_document(
            "BT /F0 10 Tf 20 100 Td (PUBLICSECRET) Tj ET \
             BT /F1 10 Tf 20 50 Td (PUBLIC SECRET) Tj ET",
        ));
        assert!(
            all_streams(&doc).contains("PUBLICSECRET"),
            "the needle starts present, compressed"
        );
        let band = Redaction {
            area: Rect {
                x0: 82.0,
                y0: 95.0,
                x1: 150.0,
                y1: 115.0,
            },
            mark: false,
        };

        let line = Redaction {
            area: Rect {
                x0: 60.0,
                y0: 45.0,
                x1: 150.0,
                y1: 65.0,
            },
            mark: false,
        };

        for compress in [false, true] {
            let mut editor = DocumentEditor::new(Arc::clone(&doc));
            let report = apply(&mut editor, 0, &[band, line]).expect("the page exists");
            assert_eq!(report.glyphs, 12, "SECRET twice, measured inside the form");
            let bytes = editor.save(&WriteOptions {
                mode: WriteMode::Rewrite,
                compress,
                ..WriteOptions::default()
            });
            super::tests_support::held(&editor, &bytes);

            let reopened = CosDocument::open(bytes.clone()).expect("it reopens");
            let defects = tinker_pdf_cos::validate(&reopened);
            assert!(
                defects.is_empty(),
                "the saved file is clean (compress: {compress}): {defects:?}"
            );
            let streams = all_streams(&reopened);
            assert!(!streams.contains("SECRET"), "got: {streams}");
            assert!(streams.contains("PUBLIC"), "got: {streams}");

            let text = crate::Document::open(bytes.clone())
                .expect("it reopens")
                .page(0)
                .expect("a page")
                .text()
                .plain_text();
            assert!(
                text.contains("PUBLIC") && !text.contains("SECRET"),
                "the form still draws what it kept (compress: {compress}): {text:?}"
            );

            let bitmap = render(bytes);
            assert_eq!(ink_in(&bitmap, 200.0, band.area), 0, "no ink under it");
            assert!(
                ink_in(
                    &bitmap,
                    200.0,
                    Rect {
                        x0: 22.0,
                        y0: 102.0,
                        x1: 78.0,
                        y1: 108.0,
                    }
                ) > 100,
                "and the first word still renders (compress: {compress})"
            );
        }
    }

    /// A content stream the tokenizer cannot make sense of must come back
    /// intact rather than truncated — never fail the page (ruling 2).
    #[test]
    fn garbage_content_survives_the_rewrite() {
        let fonts = HashMap::new();
        let content = b"q 1 0 0 1 0 0 cm ) ) ) >> BI garbage EI Q";
        let pass = rewrite(
            content,
            &Frame::page(&[second_word()], EVERYWHERE, &RedactionOptions::default()),
            &[&fonts],
            &Pen::default(),
            &mut Procedures::default(),
            &mut Paths::default(),
            &ScopeAnswers {
                sets_mask: &|_| None,
                is_cell: &|_| false,
                state_font: &|_| None,
                state_nib: &|_| [None; 4],
                shading_box: &|_| None,
                inline_image: &|_, _| None,
                text_font: &|_| None,
            },
        );
        assert_eq!(pass.report, RedactionReport::default());
        assert!(pass.data.contains(&b'q'), "the operators survive");
    }

    /// The page `import_page` copied in, its font numbered past everything
    /// the file has: the font object is the editor's alone.
    ///
    /// The font is no standard face, so its only metrics are its `/Widths`,
    /// and they are an object of their own: a reader that resolved the font
    /// dictionary through the editor and what it reaches through the file
    /// would place every glyph at the run's start, and cut nothing.
    fn editor_with_an_imported_page() -> (DocumentEditor, ObjRef) {
        let content = "BT /F9 12 Tf 10 50 Td (PUBLIC SECRET) Tj ET";
        let widths = vec!["1000"; 59].join(" ");
        let source = format!(
            "%PDF-1.7\n\
             1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 100]\n\
             /Resources << /Font << /F9 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
             4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
             5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Monospaced\n\
             /FirstChar 32 /LastChar 90 /Widths 6 0 R >>\nendobj\n\
             6 0 obj\n[{widths}]\nendobj\n\
             trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
            content.len() + 1
        );
        let source = CosDocument::open(source.into_bytes()).expect("it opens");
        let mut editor = DocumentEditor::new(document("PUBLIC"));
        editor
            .import_page(&source, 0, 1)
            .expect("the page is imported");
        let page = editor.page_refs()[1];
        let page = editor.get(page).expect("the imported page");
        let resources =
            Resolve::resolve_key(&editor, page.as_dict().expect("a page"), Name::RESOURCES);
        let fonts = Resolve::resolve_key(
            &editor,
            resources.as_dict().expect("resources"),
            editor.intern(b"Font"),
        );
        let font = fonts
            .as_dict()
            .and_then(|fonts| fonts.get_ref(editor.intern(b"F9")))
            .expect("the font is an object of its own");
        (editor, font)
    }

    /// A run in a font only the editor holds is measured through the editor and
    /// cut.
    #[test]
    fn a_run_in_a_font_only_the_editor_holds_is_cut() {
        let (mut editor, font) = editor_with_an_imported_page();
        assert!(
            editor
                .document()
                .get(font)
                .map_or(true, |object| object.is_null()),
            "the file does not have the font, or the test proves nothing"
        );
        // At its own widths, one em each, `SECRET` stands from x = 94 to 166
        // and `PUBLIC` ends at 82; at any other a reader would substitute,
        // the word starts well left of this band and part of it survives.
        let band = Redaction {
            area: Rect {
                x0: 92.0,
                y0: 45.0,
                x1: 400.0,
                y1: 70.0,
            },
            mark: false,
        };
        let report = apply(&mut editor, 1, &[band]).expect("the page exists");
        assert!(report.glyphs > 0, "glyphs were removed");
        assert!(
            report.warnings.is_empty(),
            "nothing left unmeasured: {:?}",
            report.warnings
        );
        let bytes = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        super::tests_support::held(&editor, &bytes);
        let reopened = CosDocument::open(bytes.clone()).expect("it reopens");
        let streams = all_streams(&reopened);
        assert_eq!(streams.matches("PUBLIC").count(), 2, "{streams}");
        // Every string either page's stream still shows, `PUBLIC` taken out
        // of it: no letter of `SECRET` in any piece of any spelling.
        let rest = super::tests_support::literals(&streams).replace("PUBLIC", "");
        assert!(
            !rest.chars().any(|c| "SECRET".contains(c)),
            "no letter of it survives: {rest:?} in {streams}"
        );
        let text = crate::Document::open(bytes)
            .expect("it reopens")
            .page(1)
            .expect("the imported page")
            .text()
            .plain_text();
        assert_eq!(text.trim(), "PUBLIC", "the extractor reads what is left");
    }

    /// The same run through the file's own font reader names the font it
    /// cannot find: the difference the editor's view makes, pinned from both
    /// sides.
    #[test]
    fn the_file_alone_does_not_have_the_imported_font() {
        let (editor, _) = editor_with_an_imported_page();
        let page = editor.page_refs()[1];
        let page = editor.get(page).expect("the imported page");
        let resources =
            Resolve::resolve_key(&editor, page.as_dict().expect("a page"), Name::RESOURCES);
        let resources = resources.as_dict().expect("resources");
        assert!(cos_font::from_resources(editor.document(), resources).is_empty());
        assert_eq!(fonts_in(&editor, resources).len(), 1);
    }
}

/// Runs whose text matrix rotates or skews.
///
/// # What is adjudicated by what
///
/// Nothing here is checked against another implementation, and nothing needs
/// to be: the third-party data is **the standard itself** — ISO 32000-1's
/// 9.4.2 (the text and text line matrices), 9.4.3 (`TJ`'s displacement, and
/// what `'` and `\"` expand to) and 9.4.4 (the glyph displacement formula and
/// the text rendering matrix), all three carrying the same numbers in ISO
/// 32000-2 — and the fixtures are arithmetic done by hand from
/// those clauses and written into the assertions as expected page-space
/// coordinates. A fixture says "glyph six of this run occupies page x 90..100,
/// y 80..90", which is a claim about the specification that a reader can check
/// with a pencil, not a claim that two of this repository's own components
/// agree with each other.
///
/// The one link that is **self-consistency and is labelled as such**: the ink
/// assertions read this repository's own renderer. That the renderer draws
/// glyph six where the specification puts it is not proved here, and stating
/// where it *is* proved is part of labelling this link honestly:
/// `crates/tinker-pdf/tests/render_analytic.rs` holds the renderer to formulas
/// ISO 32000-1 publishes as expressions, and `render_differential.rs` holds
/// pairs of documents that must draw the same picture. What the ink assertions
/// add is orthogonal to all of that and is the reason they exist: a redaction
/// that removed the bytes from one stream while the page still draws the glyph
/// from another passes a check of that stream and fails the ink check. Neither
/// level is the safety property on its own.
#[cfg(test)]
mod rotated_runs {
    use super::tests_support::*;
    use super::*;

    /// A quarter turn: the run walks **up** the page.
    ///
    /// `0 1 -1 0 100 20 Tm` maps unscaled text space `(x, y)` to page
    /// `(100 - y, 20 + x)`. With a ten-point font whose every glyph is one em
    /// wide, glyph `k` therefore occupies page x 90..100 and page
    /// y `20 + 10k` .. `30 + 10k`. `PUBLIC` is glyphs 0..5, page y 20..80;
    /// `SECRET` is glyphs 6..11, page y 80..140.
    fn quarter_turn() -> Vec<u8> {
        boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /F0 10 Tf 0 1 -1 0 100 20 Tm (PUBLICSECRET) Tj ET",
        )
    }

    /// The band over `SECRET` and nothing else.
    ///
    /// Two points of clearance below glyph six's box rather than a boundary
    /// sitting exactly on glyph five's edge, so that the ink assertion is not
    /// reading an antialiased pixel of the glyph that survived.
    fn upper_band() -> Redaction {
        Redaction {
            area: Rect {
                x0: 85.0,
                y0: 82.0,
                x1: 105.0,
                y1: 145.0,
            },
            mark: false,
        }
    }

    /// The headline: a rotated run is cut, and cut along its own baseline rather
    /// than along the page's.
    ///
    /// Both levels of the safety property are asserted here, because either
    /// alone passes a build the other fails: the bytes are gone from **every**
    /// decompressed stream in the file, and the redacted page **draws no ink**
    /// inside the rectangle.
    #[test]
    fn a_rotated_run_is_cut_along_its_own_baseline() {
        let doc = open(quarter_turn());
        assert!(
            all_streams(&doc).contains("SECRET"),
            "the needle starts out present, or the test proves nothing"
        );

        let (bytes, report) = redact(doc, &[upper_band()]);
        assert_eq!(report.glyphs, 6, "the six glyphs of the second word");
        assert!(report.warnings.is_empty(), "nothing was refused");

        let reopened = CosDocument::open(bytes.clone()).expect("it reopens");
        let streams = all_streams(&reopened);
        assert!(
            !streams.contains("SECRET"),
            "the covered glyphs' codes are gone from every stream: {streams}"
        );
        assert!(
            streams.contains("PUBLIC"),
            "and the first word is still there: {streams}"
        );

        let bitmap = render(bytes);
        assert_eq!(
            ink_in(&bitmap, 200.0, upper_band().area),
            0,
            "no ink survives inside the redacted rectangle"
        );
        assert!(
            ink_in(
                &bitmap,
                200.0,
                Rect {
                    x0: 90.0,
                    y0: 21.0,
                    x1: 100.0,
                    y1: 79.0,
                }
            ) > 100,
            "and the part of the run nobody redacted still draws"
        );
    }

    /// The run's matrix is the original bytes, untouched, and there is still
    /// exactly one of them.
    ///
    /// Re-anchoring each surviving sub-run with a `Tm` of its own is the
    /// plausible-looking wrong answer; [`emit_array`] gives the four reasons.
    #[test]
    fn a_cut_rotated_run_keeps_the_text_matrix_it_had() {
        let (bytes, _) = redact(open(quarter_turn()), &[upper_band()]);
        let streams = all_streams(&CosDocument::open(bytes).expect("it reopens"));

        assert!(
            streams.contains("0 1 -1 0 100 20 Tm"),
            "the original matrix is re-emitted verbatim: {streams}"
        );
        assert_eq!(
            streams.matches("Tm").count(),
            1,
            "and no second one was invented: {streams}"
        );
    }

    /// Removing a glyph from the middle must leave everything after it where
    /// it was on the page — which, for a rotated run, means further **up**,
    /// not further right.
    ///
    /// The band covers glyph three (`L`, page y 50..60) and nothing else. If
    /// the removed glyph's displacement were dropped, every later glyph would
    /// slide ten points back down the baseline toward the run's origin: the
    /// sample at the tail would go blank and the sample inside the cut would
    /// light up. Both are asserted, so that neither a shift nor a leak passes.
    #[test]
    fn removing_a_rotated_glyph_leaves_the_tail_where_it_was() {
        let band = Redaction {
            area: Rect {
                x0: 85.0,
                y0: 51.0,
                x1: 105.0,
                y1: 59.0,
            },
            mark: false,
        };

        let (bytes, report) = redact(open(quarter_turn()), &[band]);
        assert_eq!(report.glyphs, 1, "glyph three alone");

        let bitmap = render(bytes);
        assert_eq!(
            ink_in(&bitmap, 200.0, band.area),
            0,
            "the cut glyph is gone"
        );
        // Glyph four, which follows the cut, is still at page y 60..70.
        assert!(
            ink_in(
                &bitmap,
                200.0,
                Rect {
                    x0: 92.0,
                    y0: 62.0,
                    x1: 98.0,
                    y1: 68.0,
                }
            ) > 20,
            "the glyph after the cut did not slide back down the baseline"
        );
        // And the last glyph is still at page y 130..140.
        assert!(
            ink_in(
                &bitmap,
                200.0,
                Rect {
                    x0: 92.0,
                    y0: 132.0,
                    x1: 98.0,
                    y1: 138.0,
                }
            ) > 20,
            "nor did the end of the run"
        );
    }

    /// A glyph the rectangle covers only partly goes, because the only other
    /// choice is leaving a glyph that was partly covered — and only one of
    /// those two can leak.
    ///
    /// The band is a seven-by-four sliver straddling the boundary between
    /// glyphs three and four, clipping a corner of each. Neither is contained.
    #[test]
    fn a_partly_covered_rotated_glyph_is_removed() {
        let sliver = Redaction {
            area: Rect {
                x0: 85.0,
                y0: 58.0,
                x1: 92.0,
                y1: 62.0,
            },
            mark: false,
        };

        let (bytes, report) = redact(open(quarter_turn()), &[sliver]);
        assert_eq!(report.glyphs, 2, "both partly covered glyphs went");

        let streams = all_streams(&CosDocument::open(bytes).expect("it reopens"));
        assert!(
            !streams.contains("LI"),
            "glyphs three and four are both gone: {streams}"
        );
    }

    /// A rotation that is not a multiple of a quarter turn, where every glyph
    /// box is a square standing on a corner and no axis-aligned reading of the
    /// run can come close.
    ///
    /// `0.6 0.8 -0.8 0.6 20 20 Tm` maps `(x, y)` to
    /// `(0.6x - 0.8y + 20, 0.8x + 0.6y + 20)`. Glyph `k` of a ten-point run
    /// therefore has corners at `(6k+20, 8k+20)`, `(6k+26, 8k+28)`,
    /// `(6k+18, 8k+34)` and `(6k+12, 8k+26)` — a square of side ten rotated
    /// 53 degrees, stepping ten points up the diagonal per glyph.
    ///
    /// The rectangle starts at `x = 73, y = 107`. Glyph eleven lies wholly
    /// inside it; glyph ten reaches it at the corner `(78, 114)`; glyph nine's
    /// highest corner is `(72, 106)`, a point below the rectangle's floor. So
    /// exactly two glyphs go, and the last of them only because the test
    /// followed the rotation.
    #[test]
    fn an_obliquely_rotated_run_is_cut_along_its_own_baseline() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /F0 10 Tf 0.6 0.8 -0.8 0.6 20 20 Tm (PUBLICSECRET) Tj ET",
        ));
        assert!(all_streams(&doc).contains("PUBLICSECRET"));

        let corner = Redaction {
            area: Rect {
                x0: 73.0,
                y0: 107.0,
                x1: 200.0,
                y1: 200.0,
            },
            mark: false,
        };

        let (bytes, report) = redact(doc, &[corner]);
        assert_eq!(report.glyphs, 2, "the last two glyphs and no others");

        let streams = all_streams(&CosDocument::open(bytes.clone()).expect("it reopens"));
        assert!(
            !streams.contains("PUBLICSECRET"),
            "the run was cut: {streams}"
        );
        assert!(
            streams.contains("PUBLICSECR"),
            "and cut in exactly one place: {streams}"
        );

        assert_eq!(
            ink_in(&render(bytes), 200.0, corner.area),
            0,
            "no ink survives inside the redacted rectangle"
        );
    }

    /// A skew, where the two edges of a glyph box are not perpendicular and
    /// the box's own extent is not its bounding box.
    ///
    /// `1 0 2 1 20 100 Tm` leans the em box two units right for every one up:
    /// glyph `k` of a ten-point run spans page x `10k+20 .. 10k+30` at its
    /// baseline and `10k+40 .. 10k+50` at its top. The rectangle is the
    /// quarter-plane `x >= 62, y >= 105`. Glyphs four and five reach it even
    /// if the lean is ignored; glyphs two and three reach it **only** through
    /// the lean — their upright boxes stop at x 50 and x 60. Four glyphs go,
    /// and a build that read the box upright would cut two.
    #[test]
    fn a_skewed_run_is_cut_along_its_own_baseline() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /F0 10 Tf 1 0 2 1 20 100 Tm (SECRET) Tj ET",
        ));
        assert!(all_streams(&doc).contains("SECRET"));

        let leaning = Redaction {
            area: Rect {
                x0: 62.0,
                y0: 105.0,
                x1: 200.0,
                y1: 200.0,
            },
            mark: false,
        };

        let (bytes, report) = redact(doc, &[leaning]);
        assert_eq!(
            report.glyphs, 4,
            "the four glyphs whose leaning boxes reach the rectangle"
        );

        let streams = all_streams(&CosDocument::open(bytes.clone()).expect("it reopens"));
        assert!(!streams.contains("CRET"), "got: {streams}");

        assert_eq!(
            ink_in(&render(bytes), 200.0, leaning.area),
            0,
            "no ink survives inside the redacted rectangle"
        );
    }

    /// A rotated run is measured through the `cm` in force as well as through
    /// its own matrix, because the rectangle is in page space and neither
    /// matrix alone gets there.
    ///
    /// The same quarter turn as above, drawn under `1 0 0 1 0 -60 cm`, which
    /// slides the whole run sixty points down the page. `SECRET` occupies page y
    /// 20..80, and the band that takes it without the `cm` takes nothing.
    #[test]
    fn a_rotated_run_is_measured_through_the_transform_too() {
        let shifted = boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "q 1 0 0 1 0 -60 cm BT /F0 10 Tf 0 1 -1 0 100 20 Tm (PUBLICSECRET) Tj ET Q",
        );

        let (_, high) = redact(open(shifted.clone()), &[upper_band()]);
        assert_eq!(high.glyphs, 0, "the run moved out from under the band");

        let lowered = Redaction {
            area: Rect {
                x0: 85.0,
                y0: 22.0,
                x1: 105.0,
                y1: 85.0,
            },
            mark: false,
        };
        let (bytes, low) = redact(open(shifted), &[lowered]);
        assert_eq!(low.glyphs, 6, "and is under the band that followed it");
        let streams = all_streams(&CosDocument::open(bytes).expect("it reopens"));
        assert!(!streams.contains("SECRET"), "got: {streams}");
    }

    /// The rotation can live in the `cm` while the `Tm` is perfectly ordinary,
    /// and the run is still rotated on the page.
    ///
    /// This is the hole the old refusal had. It carried one `skewed` flag,
    /// `cm` could only set it and `Tm` *assigned* it — so a rotated `cm`
    /// followed by an axis-aligned `Tm` cleared the flag and the run was cut
    /// by a pen walking along the page's x axis under a quarter turn. Not a
    /// refusal that was too broad: a refusal that was not there, on a run it
    /// then cut from positions ninety degrees out.
    ///
    /// `0 1 -1 0 200 0 cm` maps `(x, y)` to `(200 - y, x)` and the `Tm` puts
    /// the run's origin at text `(20, 20)`, so unscaled text space `(x, y)`
    /// lands at page `(180 - y, x + 20)`: the run climbs the page at
    /// x 170..180, glyph `k` at y `20 + 10k` .. `30 + 10k`, and `SECRET` is
    /// y 80..140 again.
    #[test]
    fn a_rotation_that_lives_in_the_transform_is_followed_too() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "q 0 1 -1 0 200 0 cm BT /F0 10 Tf 1 0 0 1 20 20 Tm (PUBLICSECRET) Tj ET Q",
        ));

        let band = Redaction {
            area: Rect {
                x0: 165.0,
                y0: 82.0,
                x1: 185.0,
                y1: 145.0,
            },
            mark: false,
        };

        let (bytes, report) = redact(doc, &[band]);
        assert_eq!(report.glyphs, 6, "the six glyphs of the second word");
        assert!(report.warnings.is_empty(), "nothing was refused");

        let streams = all_streams(&CosDocument::open(bytes.clone()).expect("it reopens"));
        assert!(!streams.contains("SECRET"), "got: {streams}");
        assert!(streams.contains("PUBLIC"), "got: {streams}");

        assert_eq!(
            ink_in(&render(bytes), 200.0, band.area),
            0,
            "no ink survives inside the redacted rectangle"
        );
    }

    /// A `TJ` number in a rotated run keeps its own meaning, and a `Tm` that
    /// carries the font size does not multiply into the replacement gap.
    ///
    /// `/F0 1 Tf` with `0 10 -10 0 100 20 Tm` is the same ten-point quarter
    /// turn written the other ordinary way: the size is in the matrix rather
    /// than in the `Tf`. 9.4.3 measures a `TJ` number in thousandths of
    /// `Tfs · Th` — which is one here, not ten — so a gap re-emitted with the
    /// matrix's scale folded in would be ten times too long and the tail of
    /// the run would fly off the page.
    #[test]
    fn a_gap_is_re_emitted_in_the_runs_own_units() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /F0 1 Tf 0 10 -10 0 100 20 Tm (PUBLICSECRET) Tj ET",
        ));

        // Glyph three again: page y 50..60, exactly as in the `10 Tf` form.
        let band = Redaction {
            area: Rect {
                x0: 85.0,
                y0: 51.0,
                x1: 105.0,
                y1: 59.0,
            },
            mark: false,
        };
        let (bytes, report) = redact(doc, &[band]);
        assert_eq!(report.glyphs, 1, "the matrix placed the glyphs");

        let bitmap = render(bytes);
        assert_eq!(
            ink_in(&bitmap, 200.0, band.area),
            0,
            "the cut glyph is gone"
        );
        assert!(
            ink_in(
                &bitmap,
                200.0,
                Rect {
                    x0: 92.0,
                    y0: 132.0,
                    x1: 98.0,
                    y1: 138.0,
                }
            ) > 20,
            "and the end of the run is still on the page where it was"
        );
    }

    /// The font is part of the graphics state `q` saves, so a `Tf` inside a
    /// `q`/`Q` pair does not survive the `Q`.
    ///
    /// The size was already being restored and the face was not, which meant
    /// the advances after a `Q` were computed from one font's widths at
    /// another font's size — positions that are wrong by however much the two
    /// faces differ, which is the "approximately right" cut this whole module
    /// refuses.
    ///
    /// Inside the pair the font is a Type 3 face whose glyph space is ten
    /// times the conventional one, so each of its glyphs is ten ems wide. The
    /// run after the `Q` names no font of its own — the `Tf` before the `q`
    /// is the one that still applies — so a selection that leaked past the
    /// `Q` would measure the outer run a hundred points a glyph, and the band
    /// over `SECRET` would take `P` and `U` instead.
    #[test]
    fn a_font_selected_inside_a_q_does_not_outlive_it() {
        let doc = open(two_font_document(
            "/F0 10 Tf
             q /F1 10 Tf BT 10 150 Td (INSIDE) Tj ET Q
             BT 0 1 -1 0 100 20 Tm (PUBLICSECRET) Tj ET",
        ));

        let (bytes, report) = redact(doc, &[upper_band()]);
        assert_eq!(report.glyphs, 6, "the outer run was measured and cut");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let streams = all_streams(&CosDocument::open(bytes).expect("it reopens"));
        assert!(
            streams.contains("PUBLIC") && !streams.contains("SECRET"),
            "the six it cut were SECRET's: {streams}"
        );
        assert!(
            streams.contains("INSIDE"),
            "and the inner run, whose ten-em glyphs start above the band, is whole"
        );
    }
}

/// Runs redaction still refuses to measure, each left whole and named.
///
/// A redaction that silently fails to redact is worse than one that refuses:
/// the caller believes the content is gone and distributes the file. So the
/// question each of these asks is the same — was the text left **and** was the
/// caller told — and both halves are asserted, because a refusal nobody hears
/// is an under-redaction with a clean report.
#[cfg(test)]
mod refusals {
    use super::tests_support::*;
    use super::*;

    /// Everything on the page, so that nothing escapes by being outside.
    fn everywhere() -> Redaction {
        Redaction {
            area: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 200.0,
                y1: 200.0,
            },
            mark: false,
        }
    }

    /// A `Tf` naming a font the resource dictionary does not have leaves the
    /// run with no metrics at all.
    ///
    /// This was silent: the run was kept, nothing was counted, and the report
    /// was indistinguishable from a page where the rectangle covered nothing.
    #[test]
    fn a_run_whose_font_is_not_in_scope_is_left_uncut_and_reported() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /Missing 10 Tf 10 100 Td (SECRET) Tj ET",
        ));

        let (bytes, report) = redact(doc, &[everywhere()]);
        assert_eq!(report.glyphs, 0);
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::UnknownFont {
                font: b"Missing".to_vec(),
                bytes: 6,
            }]
        );
        assert!(all_streams(&CosDocument::open(bytes).expect("it reopens")).contains("SECRET"));
    }

    /// A text rendering matrix with an entry that is not a number.
    ///
    /// A single operand cannot deliver one: every operand this module reads is
    /// rejected unless it is finite. It arrives instead the way a real file
    /// would deliver it, out of the *composition* — a text matrix scaled by
    /// 10^300 under a `cm` scaled by 10^300, each perfectly readable on its
    /// own, whose product is not a number. Nothing can be measured against a
    /// rectangle from there, and the run is left **whole**: one abandoned
    /// part-way through would be a run cut from positions this module had
    /// already decided it could not trust.
    #[test]
    fn a_non_finite_text_matrix_is_left_uncut_and_reported() {
        let huge = format!("1{}", "0".repeat(300));
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            &format!(
                "q {huge} 0 0 {huge} 0 0 cm \
                 BT /F0 10 Tf {huge} 0 0 {huge} 10 100 Tm (SECRET) Tj ET Q"
            ),
        ));

        let (bytes, report) = redact(doc, &[everywhere()]);
        assert_eq!(report.glyphs, 0, "nothing was cut");
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::UnmeasurableFrame {
                font: b"F0".to_vec(),
                bytes: 6,
            }]
        );
        assert!(all_streams(&CosDocument::open(bytes).expect("it reopens")).contains("SECRET"));
    }

    /// A refusal is about a rectangle, so with no rectangles there is nothing
    /// to refuse. Warning on every unmeasurable run of every page a caller
    /// merely opened would make the list say nothing.
    #[test]
    fn nothing_is_refused_when_there_is_nothing_to_redact() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /Missing 10 Tf 100 100 Td (SECRET) Tj ET",
        ));
        let (_, report) = redact(doc, &[]);
        assert_eq!(report, RedactionReport::default());
    }

    /// Warnings with the same cause and the same font merge, so a page of
    /// text in a font that is not in scope yields one entry rather than one
    /// per operator.
    #[test]
    fn refusals_of_the_same_cause_and_font_merge() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /Missing 10 Tf 100 100 Td (SECRET) Tj 0 -12 Td (AGAIN) Tj ET",
        ));
        let (_, report) = redact(doc, &[everywhere()]);
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::UnknownFont {
                font: b"Missing".to_vec(),
                bytes: 11,
            }],
            "one entry, carrying both runs' operand lengths"
        );
    }
}

/// Vertical runs (9.7.4.3).
///
/// # What is adjudicated by what
///
/// The fixture's font writes every one of its metrics out — `/W`, `/W2` with
/// one glyph of a different height — so the expected column is arithmetic
/// from 9.4.4 and 9.7.4.3 done by hand and written into the comments: glyph
/// by glyph, where each box starts and ends. What reads the result back is
/// this engine's own extractor, and the positions it reports are compared
/// **with themselves**, before and after the cut: the property is that every
/// glyph the redaction kept is exactly where it was. That is
/// self-consistency and is labelled as such — it says the rewrite moved
/// nothing, and it is the interpreter's placement (`interpret.rs`, `show`)
/// that says where "where it was" is. The font has no program, so there is no
/// ink to read; the needle bytes are read out of every decoded stream as
/// everywhere else in this file.
#[cfg(test)]
mod vertical_runs {
    use super::tests_support::*;
    use super::*;

    fn band(x0: f64, y0: f64, x1: f64, y1: f64) -> Redaction {
        Redaction {
            area: Rect { x0, y0, x1, y1 },
            mark: false,
        }
    }

    /// `PUBLICSECRET` down a column from page (100, 180), ten point.
    ///
    /// Each glyph advances ten points down and `I` five, so the boxes run
    /// P 170..180, U 160..170, B 150..160, L 140..150, **I 135..140**,
    /// C 125..135, S 115..125, E 105..115, C 95..105, R 85..95, E 75..85,
    /// T 65..75 — all at x 95..105.
    fn column(prefix: &str) -> Vec<u8> {
        cid_vertical_document(&format!(
            "BT /F0 10 Tf {prefix} 100 180 Td {} Tj ET",
            cid_hex("PUBLICSECRET")
        ))
    }

    /// The needle as it sits in a stream: two bytes a code.
    fn wide(text: &str) -> String {
        text.chars().flat_map(|c| ['\0', c]).collect()
    }

    /// What survived, in order, with where it was drawn.
    fn kept_positions(before: &[(String, (f64, f64))], kept: &str) -> Vec<(String, (f64, f64))> {
        let mut out = Vec::new();
        let mut wanted = kept.chars().peekable();
        for (text, origin) in before {
            if wanted.peek().map(|c| c.to_string()) == Some(text.clone()) {
                wanted.next();
                out.push((text.clone(), *origin));
            }
        }
        out
    }

    fn assert_same_places(after: &[(String, (f64, f64))], expected: &[(String, (f64, f64))]) {
        assert_eq!(
            after.iter().map(|(t, _)| t.as_str()).collect::<String>(),
            expected.iter().map(|(t, _)| t.as_str()).collect::<String>(),
            "the kept glyphs, in order"
        );
        for ((text, got), (_, want)) in after.iter().zip(expected) {
            assert!(
                (got.0 - want.0).abs() < 1e-6 && (got.1 - want.1).abs() < 1e-6,
                "{text} moved from {want:?} to {got:?}"
            );
        }
    }

    /// A run of `Identity-V` with nothing but `/DW` is measured and cut, and
    /// nothing is reported, because nothing was left unmeasured.
    #[test]
    fn a_vertical_run_is_measured_rather_than_refused() {
        let doc = open(vertical_document("BT /F0 10 Tf 100 100 Td (SECRET) Tj ET"));
        assert!(all_streams(&doc).contains("SECRET"));

        let (bytes, report) = redact(doc, &[band(0.0, 0.0, 200.0, 200.0)]);
        assert_eq!(report.glyphs, 3, "three two-byte codes: SE, CR and ET");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let streams = all_streams(&CosDocument::open(bytes).expect("it reopens"));
        assert!(!streams.contains("SECRET"), "got: {streams}");
    }

    /// A rectangle over part of a column cuts exactly the glyphs it covers, and
    /// every glyph it does not cover is still drawn exactly where it was.
    ///
    /// The band is y 64..124: `T`'s box (65..75) is inside it and `S`'s
    /// (115..125) reaches into it; `C`'s (125..135) stops a point above its
    /// top. So `SECRET` goes and `PUBLIC` stays — and a build that walked the
    /// column horizontally would find every glyph at y 180 and cut nothing.
    #[test]
    fn a_vertical_run_is_cut_exactly_at_the_covered_glyphs() {
        let bytes = column("");
        let before = extracted(bytes.clone());
        assert_eq!(
            before.iter().map(|(t, _)| t.as_str()).collect::<String>(),
            "PUBLICSECRET",
            "the extractor reads the column before the cut"
        );

        let secret = band(90.0, 64.0, 110.0, 124.0);
        let (after_bytes, report) = redact(open(bytes), &[secret]);
        assert_eq!(report.glyphs, 6, "S, E, C, R, E and T");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);

        let streams = all_streams(&CosDocument::open(after_bytes.clone()).expect("it reopens"));
        assert!(!streams.contains(&wide("SECRET")), "the codes are gone");
        assert!(
            streams.contains(&wide("PUBLIC")),
            "the kept codes are there"
        );

        let after = extracted(after_bytes);
        assert_same_places(&after, &kept_positions(&before, "PUBLIC"));
    }

    /// A cut in the middle of the column leaves the tail where it was, which
    /// is only true if the gap was emitted **down** the column and in the
    /// vertical thousandth.
    ///
    /// The band (y 136..149) takes `L` (140..150) and the short `I`
    /// (135..140) and neither neighbour: the gap is fifteen points, not
    /// twenty, so a gap computed from `/W` or from a uniform `w1` puts the
    /// tail five points off. The run is at `50 Tz` as well, which 9.4.4 puts
    /// in `tx` and not in `ty`: a gap divided by `Tfs · Th` rather than `Tfs`
    /// is emitted twice as long.
    #[test]
    fn removing_a_vertical_glyph_leaves_the_tail_where_it_was() {
        let bytes = column("50 Tz");
        let before = extracted(bytes.clone());

        // At `50 Tz` the box is x 97.5..102.5; the band still spans it.
        let (after_bytes, report) = redact(open(bytes), &[band(90.0, 136.0, 110.0, 149.0)]);
        assert_eq!(report.glyphs, 2, "L and I");

        let after = extracted(after_bytes);
        assert_same_places(&after, &kept_positions(&before, "PUBCSECRET"));
    }

    /// **A word space moves a column on as it is drawn** (9.3.3, 9.4.4): in a
    /// font whose CMap reads one byte a code, the pen goes on by `Tw` after a
    /// code 32, and what follows is cut where that puts it.
    ///
    /// `PUBLIC` takes fifty-five points and the space ten, so at `-7 Tw` the `S`
    /// is y 98..108, its box, and the band (99..107) takes it alone: a pen that
    /// left the word spacing out would find it at 105..115 and the `E` at
    /// 95..105, and take both. The space itself reads as nothing: the font's
    /// `/ToUnicode` has the letters alone.
    #[test]
    fn a_word_space_moves_a_vertical_run_as_it_is_drawn() {
        let content = "BT /F0 10 Tf -7 Tw 100 180 Td (PUBLIC SECRET) Tj ET";
        let cmap = stream_object(
            8,
            "/WMode 1 def\n1 begincodespacerange <00> <FF> endcodespacerange\n\
             1 begincidrange <00> <FF> 0 endcidrange",
        );
        let bytes = String::from_utf8(cid_vertical_document(content)).expect("it is text");
        let bytes = bytes
            .replace("/Encoding /Identity-V", "/Encoding 8 0 R")
            .replace("trailer\n<< /Size 8", &format!("{cmap}trailer\n<< /Size 9"));
        let before = extracted(bytes.clone().into_bytes());

        let (after_bytes, report) =
            redact(open(bytes.into_bytes()), &[band(90.0, 99.0, 110.0, 107.0)]);
        assert_eq!(report.glyphs, 1, "the S alone");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let after = extracted(after_bytes);
        assert_same_places(&after, &kept_positions(&before, "PUBLICECRET"));
    }

    /// A `TJ` number in a vertical run displaces **down** the column, and one
    /// the array already carried keeps its sign and its size.
    ///
    /// `[P 500 SECRET]`: the adjustment carries the pen five points further
    /// down after `P`, so `S` is 165..160 — its box 155..165 — and the band
    /// (y 156..164) takes it alone.
    #[test]
    fn a_tj_number_in_a_vertical_run_keeps_its_axis() {
        let bytes = cid_vertical_document(&format!(
            "BT /F0 10 Tf 100 180 Td [{} 500 {}] TJ ET",
            cid_hex("P"),
            cid_hex("SECRET")
        ));
        let before = extracted(bytes.clone());

        let (after_bytes, report) = redact(open(bytes), &[band(90.0, 156.0, 110.0, 164.0)]);
        assert_eq!(report.glyphs, 1, "the S alone");
        let streams = all_streams(&CosDocument::open(after_bytes.clone()).expect("it reopens"));
        assert!(
            streams.contains("500"),
            "the adjustment came back: {streams}"
        );

        let after = extracted(after_bytes);
        assert_same_places(&after, &kept_positions(&before, "PECRET"));
    }

    /// A vertical glyph is drawn centred on its pen — its horizontal origin
    /// at minus the position vector, `v_x = 500` — so a rectangle over the
    /// left half of the column covers it.
    ///
    /// The band is x 94..99 over `S` (y 116..124): all of it left of the
    /// pen at x 100. A box measured from the pen rightward, as a horizontal
    /// glyph's is, starts at x 100 and misses it.
    #[test]
    fn a_vertical_glyph_is_centred_on_its_pen() {
        let (after_bytes, report) = redact(open(column("")), &[band(94.0, 116.0, 99.0, 124.0)]);
        assert_eq!(report.glyphs, 1, "the S");
        let after = extracted(after_bytes);
        assert_eq!(
            after.iter().map(|(t, _)| t.as_str()).collect::<String>(),
            "PUBLICECRET"
        );
    }

    /// A vertical glyph is drawn with its horizontal origin at the pen minus
    /// the position vector **`v` whole** (9.7.4.3), and its box goes with
    /// it: `v_y` moves the glyph along the column as `v_x` moves it across.
    ///
    /// CID 80, `P`, is given its own `/W2` entry. At `v_y = 0` its
    /// horizontal origin is the pen, (95, 100) at ten point, so the glyph
    /// stands *above* the pen; at `v_y = 1500` its origin is fifteen points
    /// below it. A box one advance below the pen, which is right for the default
    /// 880, would be over neither. And the cell under the pen counts too: a
    /// two-em glyph (`w1 = -2000`, a long dash) at the
    /// default `v_y` fills twenty points of column, ten more than the cell
    /// measured from its origin.
    #[test]
    fn a_vertical_glyph_is_measured_where_its_position_vector_puts_it() {
        // At `50 Tz` the glyph narrows about the pen and `v_y` does not
        // shrink with it: 9.4.4 scales `v` by `Tfs`, and `Th` only across.
        for (w1, v_y, scale, area, at) in [
            (
                -1000,
                0,
                100,
                band(96.0, 101.0, 104.0, 109.0),
                (95.0, 100.0),
            ),
            (
                -1000,
                1500,
                100,
                band(96.0, 80.0, 104.0, 89.0),
                (95.0, 85.0),
            ),
            (-1000, 1500, 50, band(98.0, 80.0, 102.0, 89.0), (97.5, 85.0)),
            (-2000, 880, 100, band(96.0, 82.0, 104.0, 88.0), (95.0, 91.2)),
        ] {
            let what = format!("w1 {w1}, v_y {v_y} at {scale} Tz");
            let bytes = String::from_utf8(cid_vertical_document(&format!(
                "BT /F0 10 Tf {scale} Tz 100 100 Td {} Tj ET",
                cid_hex("P")
            )))
            .expect("ASCII")
            .replacen(
                "74 90 -1000 500 880]",
                &format!("74 79 -1000 500 880 80 80 {w1} 500 {v_y} 81 90 -1000 500 880]"),
                1,
            )
            .into_bytes();
            let before = extracted(bytes.clone());
            assert_eq!(before.len(), 1, "{what}");
            let (text, origin) = &before[0];
            assert!(
                text == "P" && (origin.0 - at.0).abs() < 1e-9 && (origin.1 - at.1).abs() < 1e-9,
                "{what}: drawn at {origin:?}"
            );

            let (after, report) = redact(open(bytes), &[area]);
            assert_eq!(report.glyphs, 1, "{what}: the P");
            assert!(extracted(after).is_empty(), "{what}");
        }
    }

    /// A column turned a quarter turn runs **left to right** across the
    /// page, and is cut along its own axis all the same.
    ///
    /// `0 1 -1 0 20 100 Tm` maps text `(x, y)` to page `(20 - y, 100 + x)`,
    /// so a pen walking text-space y downward walks page x rightward: glyph
    /// boxes P 20..30, U 30..40, B 40..50, L 50..60, I 60..65, C 65..75 and
    /// then S 75..85 onwards, all at page y 95..105.
    #[test]
    fn a_turned_vertical_run_is_cut_along_its_own_axis() {
        let bytes = cid_vertical_document(&format!(
            "BT /F0 10 Tf 0 1 -1 0 20 100 Tm {} Tj ET",
            cid_hex("PUBLICSECRET")
        ));
        let before = extracted(bytes.clone());

        let (after_bytes, report) = redact(open(bytes), &[band(76.0, 90.0, 200.0, 110.0)]);
        assert_eq!(report.glyphs, 6, "SECRET");
        let after = extracted(after_bytes);
        assert_same_places(&after, &kept_positions(&before, "PUBLIC"));
    }
}

/// A Type 3 font's own glyph space (9.6.5), whose `/FontMatrix` need not be the
/// 1/1000 default.
///
/// # What is adjudicated by what
///
/// Each fixture's glyph procedure fills a known rectangle of glyph space, so
/// where every glyph's ink lands is arithmetic from 9.4.4 and the font matrix,
/// done by hand in each test's comment. The render is this engine's own and
/// is compared **with itself**: the property is that the redacted page draws
/// nothing inside the rectangle, draws every pixel outside the removed
/// glyphs' own boxes exactly as it did before the cut, and that the codes
/// removed are the ones the arithmetic says were covered. A box built from
/// the matrix's `a` alone — the plausible half-fix — cuts the neighbour of
/// the covered glyph in the skewed and rotated fixtures, and each of those
/// says which neighbour.
#[cfg(test)]
mod type3_glyph_space {
    use super::tests_support::*;
    use super::*;

    fn area(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    fn band(area: Rect) -> Redaction {
        Redaction { area, mark: false }
    }

    /// A glyph space in hundredths: `/FontMatrix [0.01 0 0 0.01 0 0]`, each
    /// glyph 100 units wide and filling `0 0 100 100` — one em square.
    ///
    /// At `10 Tf` from `10 100 Td`, glyph `k` of `PUBLICSECRET` is page
    /// x `10 + 10k` .. `20 + 10k`, y 100..110; `SECRET` is x 70..130. The
    /// band (x 72..125) reaches into `S` and `T` and covers the four between.
    /// `width / 1000` would put all twelve glyphs in x 10..22 and cut none.
    #[test]
    fn a_glyph_space_in_hundredths_is_cut_exactly_at_the_covered_glyphs() {
        let bytes = type3_document(
            200.0,
            "[0.01 0 0 0.01 0 0]",
            "/FontBBox [0 0 100 100]",
            100,
            "100 0 d0 0 0 100 100 re f",
            "BT /F0 10 Tf 10 100 Td (PUBLICSECRET) Tj ET",
        );
        let over = area(72.0, 95.0, 125.0, 115.0);
        let before = render(bytes.clone());
        assert!(ink_in(&before, 200.0, over) > 0, "the band starts inked");

        let (after_bytes, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 6, "S, E, C, R, E and T");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let streams = all_streams(&CosDocument::open(after_bytes.clone()).expect("it reopens"));
        assert!(
            streams.contains("PUBLIC") && !streams.contains("SECRET"),
            "{streams}"
        );

        let after = render(after_bytes);
        assert_eq!(ink_in(&after, 200.0, over), 0, "no ink under the band");
        assert_eq!(
            differing_outside(&before, &after, 200.0, area(70.0, 100.0, 130.0, 110.0)),
            0,
            "PUBLIC renders exactly as it did"
        );
    }

    /// A skewed glyph space: `/FontMatrix [0.001 0 0.0005 0.001 0 0]` slants
    /// each glyph half an em to the right over its height.
    ///
    /// At `20 Tf` from `10 100 Td` glyph `k`'s pen is at x `10 + 20k` and
    /// its ink is the parallelogram whose bottom edge is pen..pen+20 at
    /// y 100 and whose top edge is pen+10..pen+30 at y 120. `S` (k = 6, pen
    /// 130) spans x 137.5..157.5 at y 115 and 139.5..159.5 at y 119; the
    /// band x 151..157, y 115..119 is inside it. `E` (pen 150) starts at
    /// x 157.5 at y 115, past the band. An upright box from `a` alone puts
    /// `S` at x 130..150 and `E` at 150..170 — and cuts `E`.
    #[test]
    fn a_skewed_glyph_space_is_cut_at_the_glyph_its_slant_carries_under_the_band() {
        let bytes = type3_document(
            300.0,
            "[0.001 0 0.0005 0.001 0 0]",
            "/FontBBox [0 0 1500 1000]",
            1000,
            "1000 0 d0 0 0 1000 1000 re f",
            "BT /F0 20 Tf 10 100 Td (PUBLICSECRET) Tj ET",
        );
        let over = area(151.0, 115.0, 157.0, 119.0);
        let before = render(bytes.clone());
        assert!(ink_in(&before, 200.0, over) > 0, "the band starts inked");

        let (after_bytes, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 1, "S alone");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let streams = all_streams(&CosDocument::open(after_bytes.clone()).expect("it reopens"));
        assert!(
            streams.contains("PUBLIC") && streams.contains("ECRET") && !streams.contains("SECRET"),
            "{streams}"
        );

        let after = render(after_bytes);
        assert_eq!(ink_in(&after, 200.0, over), 0, "no ink under the band");
        assert!(
            ink_in(&after, 200.0, area(159.0, 115.0, 162.0, 119.0)) > 0,
            "E, the glyph an upright box would have cut, is still drawn beside it"
        );
        assert_eq!(
            differing_outside(&before, &after, 200.0, area(130.0, 100.0, 160.0, 120.0)),
            0,
            "every other glyph renders exactly as it did"
        );
    }

    /// A rotated glyph space: `/FontMatrix [0.0008 0.0006 -0.0006 0.0008 0 0]`
    /// turns each glyph about 36.87° about its origin, at the conventional
    /// scale.
    ///
    /// Table 112's advance is the horizontal component of the transformed
    /// width, `1000 · 0.0008`: sixteen points at `20 Tf`, so glyph `k`'s pen
    /// is at x `30 + 16k`. Its ink is the square with corners pen + (0, 0),
    /// (16, 12), (4, 28) and (−12, 16) at baseline y 100. The band
    /// x 127..133, y 122..126 sits under `S`'s top corner (k = 6, pen 126,
    /// the corner at 130, 128): `S` spans x 122..134.5 at y 122, `E` (pen
    /// 142) starts at x 138 there and `C` (pen 110) ends at 118.5. An upright
    /// box from `a` alone reaches y 120 and cuts nothing at all.
    #[test]
    fn a_rotated_glyph_space_is_cut_where_its_glyphs_are_turned_to() {
        let bytes = type3_document(
            300.0,
            "[0.0008 0.0006 -0.0006 0.0008 0 0]",
            "/FontBBox [0 0 1000 1000]",
            1000,
            "1000 0 d0 0 0 1000 1000 re f",
            "BT /F0 20 Tf 30 100 Td (PUBLICSECRET) Tj ET",
        );
        let over = area(127.0, 122.0, 133.0, 126.0);
        let before = render(bytes.clone());
        assert!(ink_in(&before, 200.0, over) > 0, "the band starts inked");

        let (after_bytes, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 1, "S alone");
        let streams = all_streams(&CosDocument::open(after_bytes.clone()).expect("it reopens"));
        assert!(
            streams.contains("PUBLIC") && streams.contains("ECRET") && !streams.contains("SECRET"),
            "{streams}"
        );

        let after = render(after_bytes);
        assert_eq!(ink_in(&after, 200.0, over), 0, "no ink under the band");
        // S's own bounding box: x 114..142, y 100..128.
        assert_eq!(
            differing_outside(&before, &after, 200.0, area(114.0, 100.0, 142.0, 128.0)),
            0,
            "every other glyph renders exactly as it did"
        );
    }

    /// A glyph space with a translation: `/FontMatrix [0.001 0 0 0.001 0.5 0]`
    /// draws every glyph half an em to the right of its pen, and advances it
    /// by the width alone — a width is a displacement, which a translation
    /// does not move.
    ///
    /// At `10 Tf` glyph `k`'s pen is x `10 + 10k` and its ink x `15 + 10k` ..
    /// `25 + 10k`. The band x 81..84 is inside `S`'s ink (75..85); a box that
    /// dropped the translation puts `S` at 70..80 and `E` at 80..90, and cuts
    /// `E`.
    #[test]
    fn a_translated_glyph_space_is_cut_where_it_is_drawn() {
        let bytes = type3_document(
            200.0,
            "[0.001 0 0 0.001 0.5 0]",
            "/FontBBox [0 0 1000 1000]",
            1000,
            "1000 0 d0 0 0 1000 1000 re f",
            "BT /F0 10 Tf 10 100 Td (PUBLICSECRET) Tj ET",
        );
        let over = area(81.0, 101.0, 84.0, 109.0);
        let before = render(bytes.clone());
        assert!(ink_in(&before, 200.0, over) > 0, "the band starts inked");

        let (after_bytes, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 1, "S alone");
        let after = render(after_bytes);
        assert_eq!(ink_in(&after, 200.0, over), 0, "no ink under the band");
        assert_eq!(
            differing_outside(&before, &after, 200.0, area(75.0, 100.0, 85.0, 110.0)),
            0,
            "E, the glyph a box without the translation would have cut, and \
             every other glyph render exactly as they did"
        );
    }

    /// `/FontMatrix [0.01 0 0 0.01 0 0]` over thousand-unit widths, so that each
    /// glyph is ten ems wide, is measured and cut, and nothing is reported.
    ///
    /// At `10 Tf` from x 10 the glyphs of `SECRET` are a hundred points each:
    /// `S` x 10..110 and `E` x 110..210 meet a rectangle over the whole
    /// 200-point page, and the four after them are past its edge.
    #[test]
    fn a_rescaled_type3_font_is_measured_rather_than_refused() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            "[0.01 0 0 0.01 0 0]",
            "BT /F0 10 Tf 10 100 Td (SECRET) Tj ET",
        ));
        let (bytes, report) = redact(doc, &[band(area(0.0, 0.0, 200.0, 200.0))]);
        assert_eq!(report.glyphs, 2, "the two on the page");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let streams = all_streams(&CosDocument::open(bytes).expect("it reopens"));
        assert!(
            streams.contains("CRET") && !streams.contains("SE"),
            "{streams}"
        );
    }

    /// The conventional matrix is the same arithmetic as before any of this:
    /// every glyph one em, cut where the rectangle is.
    #[test]
    fn a_type3_font_with_the_conventional_matrix_is_cut() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /F0 10 Tf 10 100 Td (SECRET) Tj ET",
        ));
        let (_, report) = redact(doc, &[band(area(0.0, 0.0, 200.0, 200.0))]);
        assert_eq!(report.glyphs, 6);
        assert!(report.warnings.is_empty());
    }

    /// A `/FontMatrix` this engine cannot read — here three numbers — is read
    /// as the default, which is where the renderer places the run too: its
    /// Type 3 path needs six numbers, and without them it advances each code
    /// by `w0 / 1000` like any other font.
    ///
    /// Read that way `SECRET` is x 70..130 at `10 Tf`, and the band over it
    /// takes exactly those six.
    #[test]
    fn a_font_matrix_that_cannot_be_read_is_measured_as_the_default() {
        for matrix in ["[0.01 0 0]", "(not an array)"] {
            let doc = open(boxed_glyph_document(
                200.0,
                200.0,
                matrix,
                "BT /F0 10 Tf 10 100 Td (PUBLICSECRET) Tj ET",
            ));
            let (bytes, report) = redact(doc, &[band(area(72.0, 95.0, 125.0, 115.0))]);
            assert_eq!(report.glyphs, 6, "{matrix}");
            let streams = all_streams(&CosDocument::open(bytes).expect("it reopens"));
            assert!(
                streams.contains("PUBLIC") && !streams.contains("SECRET"),
                "{matrix}"
            );
        }
    }

    /// A `/FontBBox` that reaches below the baseline carries the box down
    /// with it: these glyphs are drawn from half an em below the baseline to
    /// one em above it, and a band under the baseline alone covers their
    /// descenders.
    ///
    /// `S` is x 70..80 at `10 Tf`; its descender is y 95..100. The band
    /// x 72..78, y 96..99 is inside that and nowhere else. An em box from the
    /// baseline up misses it and leaves the ink.
    #[test]
    fn a_bounding_box_below_the_baseline_carries_the_glyph_box_down() {
        let bytes = type3_document(
            200.0,
            DEFAULT_FONT_MATRIX,
            "/FontBBox [0 -500 1000 1000]",
            1000,
            "1000 0 d0 0 -500 1000 1500 re f",
            "BT /F0 10 Tf 10 100 Td (PUBLICSECRET) Tj ET",
        );
        let under = area(72.0, 96.0, 78.0, 99.0);
        assert!(ink_in(&render(bytes.clone()), 200.0, under) > 0);

        let (after, report) = redact(open(bytes), &[band(under)]);
        assert_eq!(report.glyphs, 1, "S, by its descender");
        assert_eq!(ink_in(&render(after), 200.0, under), 0);
    }

    /// A `/FontBBox` written too small does not shrink the box under the
    /// ink: the box is joined with one em, because a bounding box that
    /// understates the glyphs would leave exactly the ink a rectangle
    /// covered.
    ///
    /// These glyphs fill the whole em square and the font claims a tenth of
    /// it. The band x 72..78, y 105..109 is over the top half of `S`.
    #[test]
    fn a_bounding_box_written_too_small_does_not_shrink_the_glyph_box() {
        let bytes = type3_document(
            200.0,
            DEFAULT_FONT_MATRIX,
            "/FontBBox [0 0 1000 100]",
            1000,
            "1000 0 d0 0 0 1000 1000 re f",
            "BT /F0 10 Tf 10 100 Td (PUBLICSECRET) Tj ET",
        );
        let top = area(72.0, 105.0, 78.0, 109.0);
        assert!(ink_in(&render(bytes.clone()), 200.0, top) > 0);

        let (after, report) = redact(open(bytes), &[band(top)]);
        assert_eq!(report.glyphs, 1, "S");
        assert_eq!(ink_in(&render(after), 200.0, top), 0);
    }
}

/// A cut run is re-emitted as `TJ`, and what the original operator did
/// *besides* showing has to survive that.
///
/// Every failure here is the same one, and it is the failure the rest of this
/// module exists to refuse: a redaction that removed the right glyphs and
/// moved the wrong ones. The needle-bytes-absent check cannot see it, because
/// the bytes that had to go are gone; what catches it is where the rest of the
/// run lands, which each of these asserts twice — once in the rewritten
/// stream and once in the ink.
#[cfg(test)]
mod showing_operators {
    use super::tests_support::*;
    use super::*;

    /// `'` is `T*` then `Tj` (9.4.3). The line advance has to survive the cut.
    #[test]
    fn a_cut_quote_keeps_its_line_advance() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /F0 10 Tf 20 TL 20 150 Td (PUBLIC) Tj (SECRET) ' ET",
        ));

        // Glyph zero of the second line: page x 20..30, y 130..140. The
        // first line's baseline is twenty points above it.
        let first_glyph = Redaction {
            area: Rect {
                x0: 18.0,
                y0: 131.0,
                x1: 29.0,
                y1: 139.0,
            },
            mark: false,
        };

        let (bytes, report) = redact(doc, &[first_glyph]);
        assert_eq!(report.glyphs, 1, "the S of the second line alone");

        let streams = all_streams(&CosDocument::open(bytes.clone()).expect("it reopens"));
        assert!(!streams.contains("SECRET"), "the glyph went: {streams}");
        assert!(
            streams.contains("T*"),
            "and the line advance stayed: {streams}"
        );

        let bitmap = render(bytes);
        assert_eq!(
            ink_in(&bitmap, 200.0, first_glyph.area),
            0,
            "no ink where the cut glyph was"
        );
        // The E that followed it, still on the second line rather than
        // wherever the first line's pen had got to.
        assert!(
            ink_in(
                &bitmap,
                200.0,
                Rect {
                    x0: 31.0,
                    y0: 131.0,
                    x1: 39.0,
                    y1: 139.0,
                }
            ) > 20,
            "the rest of the run is still on its own line"
        );
    }

    /// `aw ac string "` is `aw Tw ac Tc` then `'` (9.4.3). Both spacings have
    /// to survive the cut, and the character spacing is visible in the
    /// geometry: at `5 Tc` the run's glyphs stand fifteen points apart rather
    /// than ten, so the last of six sits twenty points further along.
    #[test]
    fn a_cut_double_quote_keeps_both_spacings() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /F0 10 Tf 20 TL 20 150 Td (PUBLIC) Tj 1 5 (SECRET) \" ET",
        ));

        let first_glyph = Redaction {
            area: Rect {
                x0: 18.0,
                y0: 131.0,
                x1: 29.0,
                y1: 139.0,
            },
            mark: false,
        };

        let (bytes, report) = redact(doc, &[first_glyph]);
        assert_eq!(report.glyphs, 1);

        let streams = all_streams(&CosDocument::open(bytes.clone()).expect("it reopens"));
        assert!(!streams.contains("SECRET"), "got: {streams}");
        assert!(
            streams.contains("1 Tw 5 Tc"),
            "both spacings were re-emitted: {streams}"
        );

        // Glyph five of the second line: page x 95..105 at `5 Tc`, and
        // x 75..85 without it.
        assert!(
            ink_in(
                &render(bytes),
                200.0,
                Rect {
                    x0: 97.0,
                    y0: 131.0,
                    x1: 103.0,
                    y1: 139.0,
                }
            ) > 20,
            "the character spacing placed the tail of the run"
        );
    }

    /// An adjustment the original `TJ` array already carried is re-emitted
    /// with its own sign and its own magnitude.
    ///
    /// 9.4.3 makes a `TJ` number move the pen *backwards* by its value in
    /// thousandths, so `-2000` is twenty points forward at ten point. A
    /// rewrite that re-emits it as `2000` moves twenty points back instead,
    /// and every glyph after it lands forty points from where it was — which
    /// is a redaction that cut the right glyph and relocated the rest of the
    /// line.
    #[test]
    fn an_existing_tj_adjustment_keeps_its_sign_and_size() {
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /F0 10 Tf 20 100 Td [(PUB) -2000 (SECRET)] TJ ET",
        ));

        // `PUB` is page x 20..50; the adjustment carries the pen to x 70, so
        // `SECRET` is x 70..130 and its S is x 70..80.
        let first_glyph = Redaction {
            area: Rect {
                x0: 68.0,
                y0: 101.0,
                x1: 79.0,
                y1: 109.0,
            },
            mark: false,
        };

        let (bytes, report) = redact(doc, &[first_glyph]);
        assert_eq!(report.glyphs, 1, "the S alone");

        let streams = all_streams(&CosDocument::open(bytes.clone()).expect("it reopens"));
        assert!(!streams.contains("SECRET"), "got: {streams}");
        assert!(
            streams.contains("-2000"),
            "the original adjustment came back as it went in: {streams}"
        );

        let bitmap = render(bytes);
        assert_eq!(
            ink_in(&bitmap, 200.0, first_glyph.area),
            0,
            "no ink where the cut glyph was"
        );
        // The T that ends the run, still at page x 120..130.
        assert!(
            ink_in(
                &bitmap,
                200.0,
                Rect {
                    x0: 122.0,
                    y0: 102.0,
                    x1: 128.0,
                    y1: 108.0,
                }
            ) > 20,
            "the tail of the run did not move"
        );
    }
}

/// Fixtures whose glyphs are boxes, so that measured geometry and drawn ink
/// are the same rectangle.
///
/// A Type 3 font is what makes the ink assertions possible without a font
/// file: its glyphs are content streams, so `1000 0 d0 0 0 1000 1000 re f`
/// fills the whole em square and a ten-point glyph is exactly a ten-point
/// black box. With `/FontMatrix [0.001 0 0 0.001 0 0]` — 9.6.5's conventional
/// glyph space, and the one every other font kind has implicitly — a
/// `/Widths` entry of 1000 is one em, which is the same arithmetic redaction
/// does for a Type 1 or TrueType face. So the fixture is not a special case
/// of the code under test; it is the ordinary case with visible geometry.
///
/// Redaction rewrites the *page's* showing operators, so the glyph procedures
/// are never entered for a code that was removed. Text drawn **inside** a
/// glyph procedure is a different question and is still refused — see
/// `docs/features/editing.md`.
#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;

    use crate::subset::tests_support::written_support::{authored, rewritten};

    /// What a builder finished, held to the validate-on-save helper as a
    /// document this engine wrote from nothing it did not write.
    #[track_caller]
    pub fn built(builder: tinker_pdf_cos::DocumentBuilder) -> Vec<u8> {
        let bytes = builder.finish();
        authored("a built document", &bytes);
        bytes
    }

    /// A save of `editor`, held to the validate-on-save helper as a rewrite of
    /// the bytes the editor was opened over: no worse than they were, and with
    /// a clean input, clean.
    #[track_caller]
    pub fn held(editor: &DocumentEditor, bytes: &[u8]) {
        rewritten(
            "a redacted document, saved",
            editor.document().bytes(),
            bytes,
        );
    }

    /// 9.6.5's conventional Type 3 glyph space, and the one every other font
    /// kind has implicitly.
    pub const DEFAULT_FONT_MATRIX: &str = "[0.001 0 0 0.001 0 0]";

    pub fn open(bytes: Vec<u8>) -> Arc<CosDocument> {
        Arc::new(CosDocument::open(bytes).expect("it opens"))
    }

    pub fn all_streams(doc: &CosDocument) -> String {
        let mut out = Vec::new();
        for (number, _) in doc.xref().iter() {
            if let Ok(bytes) = doc.stream_decoded(ObjRef::new(number, 0)) {
                out.extend_from_slice(&bytes);
                out.push(b'\n');
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Every literal string `content` holds, the parentheses taken off, in
    /// order and run together: what is left of a covered word in the raw
    /// decoded bytes whatever spelling — a `Tj`, a `TJ` array of pieces —
    /// the cut wrote it in. The fixtures write no hex strings.
    pub fn literals(content: &str) -> String {
        let mut out = String::new();
        let mut depth = 0usize;
        let mut escaped = false;
        for c in content.chars() {
            if depth == 0 {
                if c == '(' {
                    depth = 1;
                }
                continue;
            }
            if escaped {
                escaped = false;
                out.push(c);
                continue;
            }
            match c {
                '\\' => escaped = true,
                '(' => {
                    depth += 1;
                    out.push(c);
                }
                ')' => {
                    depth -= 1;
                    if depth > 0 {
                        out.push(c);
                    }
                }
                _ => out.push(c),
            }
        }
        out
    }

    pub fn redact(doc: Arc<CosDocument>, areas: &[Redaction]) -> (Vec<u8>, RedactionReport) {
        let mut editor = DocumentEditor::new(doc);
        let report = apply(&mut editor, 0, areas).expect("the page exists");
        (saved_whole(&editor), report)
    }

    /// `editor` saved as a file of its own ([`held`]).
    pub fn saved_whole(editor: &DocumentEditor) -> Vec<u8> {
        let bytes = editor.save(&tinker_pdf_cos::WriteOptions {
            mode: tinker_pdf_cos::WriteMode::Rewrite,
            ..tinker_pdf_cos::WriteOptions::default()
        });
        super::tests_support::held(editor, &bytes);
        bytes
    }

    pub fn render(bytes: Vec<u8>) -> crate::Bitmap {
        crate::Document::open(bytes)
            .expect("it reopens")
            .page(0)
            .expect("a page")
            .render(&crate::RenderOptions::default())
    }

    /// How many inked pixels fall inside a page-space rectangle.
    ///
    /// The render is one pixel per point with the page origin at the bottom
    /// left, so device rows count down from the page height. A pixel is
    /// counted by its centre, which keeps a rectangle's own edge from
    /// deciding the answer.
    pub fn ink_in(bitmap: &crate::Bitmap, page_height: f64, area: Rect) -> usize {
        let mut inked = 0;
        for y in 0..bitmap.height {
            let py = page_height - (f64::from(y) + 0.5);
            if py < area.y0 || py > area.y1 {
                continue;
            }
            for x in 0..bitmap.width {
                let px = f64::from(x) + 0.5;
                if px < area.x0 || px > area.x1 {
                    continue;
                }
                let at = (y as usize) * bitmap.stride + (x as usize) * bitmap.components();
                if bitmap.data.get(at).copied().unwrap_or(255) < 200 {
                    inked += 1;
                }
            }
        }
        inked
    }

    /// The `/Differences` and `/Widths` for codes 65..=90, every one of them
    /// the same box-filling procedure one em wide.
    fn every_letter() -> (String, String) {
        (
            format!("[65 {}]", ["/g"; 26].join(" ")),
            ["1000"; 26].join(" "),
        )
    }

    /// The boxed Type 3 font as object `number`, drawing every letter with
    /// the procedure in object 5 (which the caller writes, with
    /// [`stream_object`] and [`BOX_PROCEDURE`]).
    pub fn boxed_font(number: u32, font_matrix: &str) -> String {
        let (differences, widths) = every_letter();
        format!(
            "{number} 0 obj\n<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000]\n\
             /FontMatrix {font_matrix}\n\
             /CharProcs << /g 5 0 R >>\n\
             /Encoding << /Type /Encoding /Differences {differences} >>\n\
             /FirstChar 65 /LastChar 90 /Widths [{widths}]\n\
             /Resources << >> >>\nendobj\n"
        )
    }

    /// The glyph procedure every letter of [`boxed_font`] draws: its whole em
    /// square, filled.
    pub const BOX_PROCEDURE: &str = "1000 0 d0 0 0 1000 1000 re f";

    pub fn stream_object(number: u32, body: &str) -> String {
        format!(
            "{number} 0 obj\n<< /Length {} >>\nstream\n{body}\nendstream\nendobj\n",
            body.len() + 1
        )
    }

    /// How many pixels differ between two renders of one page, counting only
    /// those whose centre lies **outside** a page-space rectangle.
    ///
    /// What says a cut was exact: everything a redaction did not remove
    /// renders as it did before, bit for bit, so every pixel outside the
    /// removed glyphs' own boxes is unchanged.
    pub fn differing_outside(
        before: &crate::Bitmap,
        after: &crate::Bitmap,
        page_height: f64,
        area: Rect,
    ) -> usize {
        assert_eq!(
            (before.width, before.height),
            (after.width, after.height),
            "the same page"
        );
        let mut differ = 0;
        for y in 0..before.height {
            let py = page_height - (f64::from(y) + 0.5);
            for x in 0..before.width {
                let px = f64::from(x) + 0.5;
                if (area.x0..=area.x1).contains(&px) && (area.y0..=area.y1).contains(&py) {
                    continue;
                }
                let at = (y as usize) * before.stride + (x as usize) * before.components();
                if before.data.get(at) != after.data.get(at) {
                    differ += 1;
                }
            }
        }
        differ
    }

    /// How far apart two renders of one page are at most outside a page-space rectangle, in
    /// levels of 255.
    ///
    /// What was text and is its outlines is drawn less than a twentieth of a pixel from where
    /// it was (`docs/features/editing.md`), and what was left alone is where it was.
    pub fn farthest_outside(
        before: &crate::Bitmap,
        after: &crate::Bitmap,
        page_height: f64,
        area: Rect,
    ) -> u8 {
        let size = (before.width, before.height, before.stride);
        assert_eq!(size, (after.width, after.height, after.stride), "one page");
        let mut farthest = 0;
        for (at, (one, other)) in before.data.iter().zip(&after.data).enumerate() {
            let column = at % before.stride / before.components();
            let (px, py) = (
                column as f64 + 0.5,
                page_height - ((at / before.stride) as f64 + 0.5),
            );
            let is_in = (area.x0..=area.x1).contains(&px) && (area.y0..=area.y1).contains(&py);
            if !is_in {
                farthest = farthest.max(one.abs_diff(*other));
            }
        }
        farthest
    }

    /// A one-page document, `width` by 200 points, whose one font `/F0` is a
    /// Type 3 face in the glyph space `font_matrix` declares.
    ///
    /// Codes 65..=90 are each `em` wide in that glyph space and drawn by
    /// `procedure` (object 5); `font_bbox` is written as given, so a test can
    /// make it honest, too small or absent.
    pub fn type3_document(
        width: f64,
        font_matrix: &str,
        font_bbox: &str,
        em: u32,
        procedure: &str,
        content: &str,
    ) -> Vec<u8> {
        let widths = vec![em.to_string(); 26].join(" ");
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(&format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 200]\n\
             /Resources << /Font << /F0 4 0 R >> >> /Contents 7 0 R >>\nendobj\n"
        ));
        out.push_str(&format!(
            "4 0 obj\n<< /Type /Font /Subtype /Type3 {font_bbox}\n\
             /FontMatrix {font_matrix}\n\
             /CharProcs << /g 5 0 R >>\n\
             /Encoding << /Type /Encoding /Differences [65 {}] >>\n\
             /FirstChar 65 /LastChar 90 /Widths [{widths}]\n\
             /Resources << >> >>\nendobj\n",
            ["/g"; 26].join(" ")
        ));
        out.push_str(&stream_object(5, procedure));
        out.push_str(&stream_object(7, content));
        out.push_str("trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    /// A one-page document with one Type 3 font whose every glyph fills its em
    /// square, and `content` as the page's content stream.
    pub fn boxed_glyph_document(
        width: f64,
        height: f64,
        font_matrix: &str,
        content: &str,
    ) -> Vec<u8> {
        let (differences, widths) = every_letter();
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(&format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}]\n\
             /Resources << /Font << /F0 4 0 R >> >> /Contents 7 0 R >>\nendobj\n"
        ));
        out.push_str(&format!(
            "4 0 obj\n<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000]\n\
             /FontMatrix {font_matrix}\n\
             /CharProcs << /g 5 0 R >>\n\
             /Encoding << /Type /Encoding /Differences {differences} >>\n\
             /FirstChar 65 /LastChar 90 /Widths [{widths}]\n\
             /Resources << >> >>\nendobj\n"
        ));
        out.push_str(&stream_object(5, "1000 0 d0 0 0 1000 1000 re f"));
        out.push_str(&stream_object(7, content));
        out.push_str("trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    /// The same page with a second font, `/F1`, whose glyph space is ten
    /// times the conventional one (`/FontMatrix [0.01 0 0 0.01 0 0]` over the
    /// same thousand-unit widths and procedure), so each of its glyphs is ten
    /// ems wide and which font is in force shows in where a cut lands.
    pub fn two_font_document(content: &str) -> Vec<u8> {
        let (differences, widths) = every_letter();
        let font = |number: u32, matrix: &str| {
            format!(
                "{number} 0 obj\n<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000]\n\
                 /FontMatrix {matrix}\n\
                 /CharProcs << /g 5 0 R >>\n\
                 /Encoding << /Type /Encoding /Differences {differences} >>\n\
                 /FirstChar 65 /LastChar 90 /Widths [{widths}]\n\
                 /Resources << >> >>\nendobj\n"
            )
        };

        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
             /Resources << /Font << /F0 4 0 R /F1 8 0 R >> >> /Contents 7 0 R >>\nendobj\n",
        );
        out.push_str(&font(4, DEFAULT_FONT_MATRIX));
        out.push_str(&stream_object(5, "1000 0 d0 0 0 1000 1000 re f"));
        out.push_str(&stream_object(7, content));
        out.push_str(&font(8, "[0.01 0 0 0.01 0 0]"));
        out.push_str("trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    /// A one-page document drawing `/Fm0`, a form XObject whose content is
    /// `form` **compressed** (`/FlateDecode`). Two fonts are in its scope:
    /// `/F0`, a Type 3 font whose every glyph fills its em square, for the
    /// ink, and `/F1`, Helvetica, for extraction — this engine's extractor
    /// reports no glyph for a Type 3 font, whose procedure it runs instead.
    pub fn compressed_form_document(form: &str) -> Vec<u8> {
        let letters: Vec<String> = (b'A'..=b'Z').map(|c| format!("/{}", c as char)).collect();
        let procs: Vec<String> = (b'A'..=b'Z')
            .map(|c| format!("/{} 5 0 R", c as char))
            .collect();
        let packed = tinker_pdf_filters::zlib_compress(form.as_bytes());

        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.7\n");
        out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
              /Resources << /XObject << /Fm0 8 0 R >> >> /Contents 7 0 R >>\nendobj\n",
        );
        out.extend_from_slice(
            format!(
                // `/BaseFont` is not a Type 3 entry (Table 112); it is here
                // because the strict validator asks every simple font for
                // one, and this fixture is held to that validator.
                "4 0 obj\n<< /Type /Font /Subtype /Type3 /BaseFont /Boxed\n\
                 /FontBBox [0 0 1000 1000]\n\
                 /FontMatrix {DEFAULT_FONT_MATRIX}\n/CharProcs << {} >>\n\
                 /Encoding << /Type /Encoding /Differences [65 {}] >>\n\
                 /FirstChar 65 /LastChar 90 /Widths [{}]\n/Resources << >> >>\nendobj\n",
                procs.join(" "),
                letters.join(" "),
                ["1000"; 26].join(" ")
            )
            .as_bytes(),
        );
        out.extend_from_slice(stream_object(5, "1000 0 d0 0 0 1000 1000 re f").as_bytes());
        out.extend_from_slice(
            b"6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n",
        );
        out.extend_from_slice(stream_object(7, "q /Fm0 Do Q").as_bytes());
        out.extend_from_slice(
            format!(
                "8 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 200 200]\n\
                 /Resources << /Font << /F0 4 0 R /F1 6 0 R >> >>\n\
                 /Filter /FlateDecode /Length {} >>\nstream\n",
                packed.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(&packed);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        out.extend_from_slice(b"trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n");
        out
    }

    /// A one-page document with an `/Identity-V` font whose metrics are all
    /// written out, and a `/ToUnicode` so that extraction reads letters back.
    ///
    /// CIDs 65..=90 are the capital letters, each `/W` 1000. `/W2` gives each
    /// `w1 = -1000` and the position vector `(500, 880)` — except CID 73,
    /// `I`, whose `w1` is `-500`, so the column is not a lattice and a gap of
    /// the wrong length moves every glyph after it. At `10 Tf` a glyph's box
    /// is x `-5..5` about the pen and one advance tall below it.
    pub fn cid_vertical_document(content: &str) -> Vec<u8> {
        let to_unicode = "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
            /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
            /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
            1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n\
            1 beginbfrange\n<0041> <005A> <0041>\nendbfrange\n\
            endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend";
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
             /Resources << /Font << /F0 4 0 R >> >> /Contents 7 0 R >>\nendobj\n",
        );
        out.push_str(
            "4 0 obj\n<< /Type /Font /Subtype /Type0 /BaseFont /Column\n\
             /Encoding /Identity-V /DescendantFonts [5 0 R] /ToUnicode 6 0 R >>\nendobj\n",
        );
        out.push_str(
            "5 0 obj\n<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Column\n\
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>\n\
             /DW 1000 /W [65 90 1000]\n\
             /W2 [65 72 -1000 500 880 73 [-500 500 880] 74 90 -1000 500 880] >>\nendobj\n",
        );
        out.push_str(&stream_object(6, to_unicode));
        out.push_str(&stream_object(7, content));
        out.push_str("trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    /// Two-byte `Identity` codes for capital letters, as a hex string.
    pub fn cid_hex(text: &str) -> String {
        let mut out = String::from("<");
        for c in text.chars() {
            out.push_str(&format!("{:04X}", c as u32));
        }
        out.push('>');
        out
    }

    /// Each line the facade's extractor reads on page zero: the page y of its
    /// first character's baseline, rounded to a hundredth, and its text with
    /// the ends trimmed — bottom to top.
    ///
    /// Extraction reports PDF user space, y upward, so the y is the page's.
    pub fn lines_of(bytes: Vec<u8>) -> Vec<(f64, String)> {
        lines_on(bytes, 0)
    }

    /// [`lines_of`] for any page.
    pub fn lines_on(bytes: Vec<u8>, page: u32) -> Vec<(f64, String)> {
        let doc = crate::Document::open(bytes).expect("it reopens");
        let text = doc.page(page).expect("a page").text();
        let mut out: Vec<(f64, String)> = text
            .lines()
            .into_iter()
            .filter_map(|line| {
                let y = line.chars.first()?.origin.1;
                Some(((y * 100.0).round() / 100.0, line.text.trim().to_string()))
            })
            .filter(|(_, text)| !text.is_empty())
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }

    /// One form drawing `PUBLIC SECRET` in 12-point Liberation Serif from
    /// x 10, at page y 50 and again at page y 200.
    ///
    /// The face is embedded — the vendored third-party bytes the subsetting
    /// tests use — so the page both draws ink and extracts, and neither is
    /// this repository's arithmetic about its own fixture. Its widths are
    /// Times', so `PUBLIC` is x 10..52.67, the space 52.67..55.67 and `SECRET`
    /// 55.67..100.35.
    pub fn public_secret_twice() -> Vec<u8> {
        public_secret_drawn_by("q 1 0 0 1 0 0 cm /Fm0 Do Q q 1 0 0 1 0 150 cm /Fm0 Do Q")
    }

    /// The same form, drawn by `page`.
    pub fn public_secret_drawn_by(page: &str) -> Vec<u8> {
        let mut builder = tinker_pdf_cos::DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(
            b"F0",
            b"LiberationSerif",
            &crate::subset::tests_support::face()
        ));
        assert!(builder.add_form(
            b"Fm0",
            &tinker_pdf_cos::FormXObject {
                bbox: [0.0, 0.0, 400.0, 300.0],
                matrix: None,
                group: None,
                content: b"BT /F0 12 Tf 10 50 Td (PUBLIC SECRET) Tj ET",
            }
        ));
        builder.add_page(400.0, 300.0, |p| p.raw(page.as_bytes()));
        built(builder)
    }

    /// How many form XObjects a document holds.
    pub fn forms_in(doc: &CosDocument) -> usize {
        doc.xref()
            .iter()
            .filter_map(|(number, _)| doc.get(ObjRef::new(number, 0)).ok())
            .filter(|object| {
                object
                    .as_dict()
                    .and_then(|d| d.get_name(doc.intern(b"Subtype")))
                    .and_then(|n| doc.name_bytes(n))
                    .as_deref()
                    == Some(b"Form".as_slice())
            })
            .count()
    }

    /// Page zero's content, decoded, as text.
    pub fn page_content(doc: &CosDocument) -> String {
        let pages = tinker_pdf_cos::pages::collect(doc);
        let page = pages.first().expect("a page");
        String::from_utf8_lossy(&tinker_pdf_cos::pages::content_bytes(doc, page)).into_owned()
    }

    /// Every character the facade's extractor reports on page zero, with the
    /// origin it placed it at.
    pub fn extracted(bytes: Vec<u8>) -> Vec<(String, (f64, f64))> {
        let doc = crate::Document::open(bytes).expect("it reopens");
        let text = doc.page(0).expect("a page").text();
        text.lines()
            .into_iter()
            .flat_map(|line| line.chars.iter())
            .map(|c| (c.text.clone(), c.origin))
            .collect()
    }

    /// A one-page document whose font writes vertically (`/Identity-V`).
    ///
    /// A composite font, because writing mode is a property of the encoding
    /// CMap and only a composite font has one. `/DW` supplies the horizontal
    /// widths, which is exactly the trap: they are present and plausible, so
    /// a redaction that does not ask about the writing mode measures the run
    /// along the wrong axis and finds an answer.
    pub fn vertical_document(content: &str) -> Vec<u8> {
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
             /Resources << /Font << /F0 4 0 R >> >> /Contents 7 0 R >>\nendobj\n",
        );
        out.push_str(
            "4 0 obj\n<< /Type /Font /Subtype /Type0 /BaseFont /Boxed\n\
             /Encoding /Identity-V /DescendantFonts [5 0 R] >>\nendobj\n",
        );
        out.push_str(
            "5 0 obj\n<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Boxed\n\
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>\n\
             /DW 1000 >>\nendobj\n",
        );
        out.push_str(&stream_object(7, content));
        out.push_str("trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }
}

/// A redaction reads the page the **editor** has, not the page the file had.
///
/// Each of these failed before [`EditorPage`], and each failure was an
/// under-redaction with a report that looked like success.
#[cfg(test)]
mod editor_reads {
    use super::tests_support::*;
    use super::*;

    #[track_caller]
    fn saved(editor: &DocumentEditor) -> Vec<u8> {
        let bytes = editor.save(&tinker_pdf_cos::WriteOptions {
            mode: tinker_pdf_cos::WriteMode::Rewrite,
            ..tinker_pdf_cos::WriteOptions::default()
        });
        super::tests_support::held(editor, &bytes);
        bytes
    }

    fn area(x0: f64, y0: f64, x1: f64, y1: f64) -> Redaction {
        Redaction {
            area: Rect { x0, y0, x1, y1 },
            mark: false,
        }
    }

    /// Two redactions of one page, one after the other, both hold.
    ///
    /// The second reads what the first left. From the file's content, cut at its
    /// own rectangle and written over the stream the first wrote, `SECRET` would
    /// be back.
    #[test]
    fn a_second_redaction_of_a_page_keeps_the_first() {
        // `PUBLICSECRET` in ten-point boxes from x 20: `PUB` is x 20..50 and
        // `SECRET` x 80..140, on y 100..110.
        let doc = open(boxed_glyph_document(
            200.0,
            200.0,
            DEFAULT_FONT_MATRIX,
            "BT /F0 10 Tf 20 100 Td (PUBLICSECRET) Tj ET",
        ));
        let secret = area(82.0, 95.0, 150.0, 115.0);
        let pub_ = area(15.0, 95.0, 48.0, 115.0);

        let mut editor = DocumentEditor::new(doc);
        let first = apply(&mut editor, 0, &[secret]).expect("the page exists");
        assert_eq!(first.glyphs, 6);
        let second = apply(&mut editor, 0, &[pub_]).expect("the page exists");
        assert_eq!(second.glyphs, 3, "P, U and B");

        let bytes = saved(&editor);
        let streams = all_streams(&CosDocument::open(bytes.clone()).expect("it reopens"));
        assert!(
            !streams.contains("SECRET") && !streams.contains("SECR"),
            "the first redaction survived the second: {streams}"
        );
        assert!(
            !streams.contains("PUB"),
            "and the second happened: {streams}"
        );
        assert!(streams.contains("LIC"), "and the rest is there: {streams}");

        let bitmap = render(bytes);
        assert_eq!(ink_in(&bitmap, 200.0, secret.area), 0);
        assert_eq!(ink_in(&bitmap, 200.0, pub_.area), 0);
    }

    /// Two pages of boxed text, `AAAA` on the first and `BBBB` on the second.
    fn two_pages() -> Vec<u8> {
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 6 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
             /Resources << /Font << /F0 4 0 R >> >> /Contents 7 0 R >>\nendobj\n",
        );
        out.push_str(&boxed_font(4, DEFAULT_FONT_MATRIX));
        out.push_str(&stream_object(5, BOX_PROCEDURE));
        out.push_str(
            "6 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
             /Resources << /Font << /F0 4 0 R >> >> /Contents 8 0 R >>\nendobj\n",
        );
        out.push_str(&stream_object(7, "BT /F0 10 Tf 20 100 Td (AAAA) Tj ET"));
        out.push_str(&stream_object(8, "BT /F0 10 Tf 20 100 Td (BBBB) Tj ET"));
        out.push_str("trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    /// A page the editor has moved is redacted where the editor has it.
    ///
    /// The file's page zero is not the editor's page zero after `move_page`.
    /// Reading the file, the redaction of the editor's page zero cut the
    /// *file's* page zero and wrote the result over that page's stream, then
    /// pointed the page it was asked about at it: `BBBB` stayed in the file,
    /// unreferenced and readable, and `AAAA` was gone from a page nobody
    /// redacted.
    #[test]
    fn a_moved_page_is_redacted_where_the_editor_has_it() {
        let mut editor = DocumentEditor::new(open(two_pages()));
        assert!(editor.move_page(1, 0), "BBBB is now first");

        let report =
            apply(&mut editor, 0, &[area(0.0, 0.0, 200.0, 200.0)]).expect("the page exists");
        assert_eq!(report.glyphs, 4, "the four Bs");

        let bytes = saved(&editor);
        let streams = all_streams(&CosDocument::open(bytes.clone()).expect("it reopens"));
        assert!(!streams.contains("BBBB"), "got: {streams}");
        assert!(
            streams.contains("AAAA"),
            "the other page is untouched: {streams}"
        );

        let reopened = crate::Document::open(bytes).expect("it reopens");
        let second = reopened
            .page(1)
            .expect("two pages")
            .render(&crate::RenderOptions::default());
        assert!(
            ink_in(&second, 200.0, area(22.0, 102.0, 58.0, 108.0).area) > 100,
            "and still draws its text"
        );
    }

    /// A page whose `/Resources` live on the page tree node above it
    /// (7.7.3.4) has its forms and images followed and its fonts measured.
    ///
    /// Read from the page dictionary alone, the resources were empty: the run
    /// was refused as `UnknownFont`, which at least said so, and the image was
    /// **not followed at all**, which said nothing.
    #[test]
    fn inherited_resources_are_read() {
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.7\n");
        out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.extend_from_slice(
            b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R]\n\
              /Resources << /Font << /F0 4 0 R >> /XObject << /Im0 6 0 R >> >> >>\nendobj\n",
        );
        out.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200]\n\
              /Contents 7 0 R >>\nendobj\n",
        );
        out.extend_from_slice(boxed_font(4, DEFAULT_FONT_MATRIX).as_bytes());
        out.extend_from_slice(stream_object(5, BOX_PROCEDURE).as_bytes());
        let samples = b"SECRETPIXELDATA!";
        out.extend_from_slice(
            format!(
                "6 0 obj\n<< /Type /XObject /Subtype /Image /Width 4 /Height 4\n\
                 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length {} >>\nstream\n",
                samples.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(samples);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        out.extend_from_slice(
            stream_object(
                7,
                "q 40 0 0 40 120 20 cm /Im0 Do Q BT /F0 10 Tf 20 100 Td (SECRET) Tj ET",
            )
            .as_bytes(),
        );
        out.extend_from_slice(b"trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n");

        let doc = open(out);
        assert!(all_streams(&doc).contains("SECRETPIXEL"));
        let mut editor = DocumentEditor::new(doc);
        let report =
            apply(&mut editor, 0, &[area(0.0, 0.0, 200.0, 200.0)]).expect("the page exists");
        assert_eq!(report.images, 1, "the inherited /Im0 was followed");
        assert_eq!(report.glyphs, 6, "and the inherited /F0 measured");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);

        let streams = all_streams(&CosDocument::open(saved(&editor)).expect("it reopens"));
        assert!(!streams.contains("SECRET"), "got: {streams}");
    }

    /// A page and a form given resources of their own, to draw a cut copy by
    /// its new name, keep in them every number as the ones they were copied
    /// from state it: a white point of seven decimals, on the page tree node
    /// for the page and in an object of its own for the form.
    #[test]
    fn resources_written_for_a_cut_copy_keep_the_numbers_the_file_states() {
        const WHITE: &str = "[0.9504559 1.0000001 1.0890578]";
        let calibrated = format!("/ColorSpace << /Cal [/CalRGB << /WhitePoint {WHITE} >>] >>");
        let form = |num: u32, resources: &str, content: &str| {
            format!(
                "{num} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 200 200] \
                 /Resources {resources} /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
                content.len()
            )
        };
        let mut out = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 6 0 R] /MediaBox [0 0 200 200] \
             /Resources << /XObject << /Fm1 9 0 R >> {calibrated} >> >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>\nendobj\n\
             6 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 8 0 R >>\nendobj\n\
             10 0 obj\n<< /XObject << /Fm0 11 0 R >> {calibrated} >>\nendobj\n"
        );
        out.push_str(&boxed_font(4, DEFAULT_FONT_MATRIX));
        out.push_str(&stream_object(5, BOX_PROCEDURE));
        let twice = "q /Fm1 Do Q q 1 0 0 1 0 100 cm /Fm1 Do Q";
        out.push_str(&stream_object(7, twice));
        out.push_str(&stream_object(8, "/Fm1 Do"));
        out.push_str(&form(9, "10 0 R", "/Fm0 Do"));
        let shown = "BT /F0 10 Tf 20 40 Td (SECRET) Tj ET";
        out.push_str(&form(11, "<< /Font << /F0 4 0 R >> >>", shown));
        out.push_str("trailer\n<< /Size 12 /Root 1 0 R >>\n%%EOF\n");

        let mut editor = DocumentEditor::new(open(out.into_bytes()));
        let report =
            apply(&mut editor, 0, &[area(0.0, 0.0, 200.0, 60.0)]).expect("the page exists");
        assert_eq!(report.glyphs, 6, "the lower placement's");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let bytes = editor.save(&tinker_pdf_cos::WriteOptions {
            mode: tinker_pdf_cos::WriteMode::Rewrite,
            compress: false,
            object_streams: false,
            ..tinker_pdf_cos::WriteOptions::default()
        });
        super::tests_support::held(&editor, &bytes);
        let text = String::from_utf8_lossy(&bytes);
        // The tree node's, the form's own, and the copy written of each.
        assert_eq!(text.matches(WHITE).count(), 4, "{text}");
    }
}

#[cfg(test)]
mod page_scope_tests {
    use super::*;
    use std::sync::Arc;
    use tinker_pdf_cos::CosDocument;

    /// Two pages, each with an image under the same resource name `/Im0`,
    /// and a redaction covering the whole of page one.
    fn two_pages() -> Vec<u8> {
        let content = "q 100 0 0 100 0 0 cm /Im0 Do Q";
        format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 6 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100]\n\
   /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {len} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Image /Width 2 /Height 2\n\
   /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 4 >>\n\
stream\nPAGE\nendstream\nendobj\n\
6 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100]\n\
   /Resources << /XObject << /Im0 8 0 R >> >> /Contents 7 0 R >>\nendobj\n\
7 0 obj\n<< /Length {len} >>\nstream\n{content}\nendstream\nendobj\n\
8 0 obj\n<< /Type /XObject /Subtype /Image /Width 2 /Height 2\n\
   /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 4 >>\n\
stream\nSECR\nendstream\nendobj\n\
trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n",
            len = content.len()
        )
        .into_bytes()
    }

    /// Redacting page one must remove page one's image.
    ///
    /// This failed in the worst possible way: resource names were resolved
    /// against page *zero*, so redacting page one scrubbed page zero's `/Im0`
    /// — a name so common that the collision is the normal case — reported
    /// `images: 1`, and left the secret on page one untouched. It looked like
    /// it had worked.
    #[test]
    fn redacting_the_second_page_removes_the_second_pages_image() {
        let doc = Arc::new(CosDocument::open(two_pages()).expect("it opens"));
        let mut editor = DocumentEditor::new(doc);

        let report = apply(
            &mut editor,
            1,
            &[Redaction {
                area: tinker_pdf_cos::Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 100.0,
                    y1: 100.0,
                },
                mark: false,
            }],
        )
        .expect("it redacts");
        assert_eq!(report.images, 1, "it found page one's image");

        let saved = editor.save(&tinker_pdf_cos::WriteOptions {
            mode: tinker_pdf_cos::WriteMode::Rewrite,
            compress: false,
            object_streams: false,
            ..tinker_pdf_cos::WriteOptions::default()
        });
        super::tests_support::held(&editor, &saved);
        let text = String::from_utf8_lossy(&saved);

        assert!(
            !text.contains("SECR"),
            "page one's samples are gone from the file"
        );
        assert!(
            text.contains("PAGE"),
            "and page zero's image, which nobody asked about, is untouched"
        );
    }

    /// The mirror: redacting page zero must not reach page one.
    #[test]
    fn redacting_the_first_page_leaves_the_second_alone() {
        let doc = Arc::new(CosDocument::open(two_pages()).expect("it opens"));
        let mut editor = DocumentEditor::new(doc);

        apply(
            &mut editor,
            0,
            &[Redaction {
                area: tinker_pdf_cos::Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 100.0,
                    y1: 100.0,
                },
                mark: false,
            }],
        )
        .expect("it redacts");

        let saved = editor.save(&tinker_pdf_cos::WriteOptions {
            mode: tinker_pdf_cos::WriteMode::Rewrite,
            compress: false,
            object_streams: false,
            ..tinker_pdf_cos::WriteOptions::default()
        });
        super::tests_support::held(&editor, &saved);
        let text = String::from_utf8_lossy(&saved);

        assert!(!text.contains("PAGE"), "page zero's samples are gone");
        assert!(text.contains("SECR"), "page one is untouched");
    }
}

/// Annotation appearance streams (12.5.5), cut where 12.5.5 draws them.
///
/// Every fixture is one 400 by 300 page whose font is the vendored Liberation
/// Serif, embedded whole, so an appearance both renders and — flattened into
/// the page, which is how an extractor that does not read annotations comes
/// to read one — extracts. The standard appearance draws `PUBLIC SECRET` at
/// 24 points in a `/BBox` of `0 0 400 40`, and 12.5.5 fits that box onto a
/// `/Rect` half its size, so on the page the words are 12 points tall:
/// `PUBLIC` x 10..52.67, the space to 55.67 and `SECRET` to 100.35, on a
/// baseline 5 points above the rectangle's bottom. None of that is in page
/// space until the fit is applied, so a walk that drew an appearance where its
/// form space lands — at the origin, twice the size — cuts nothing at all.
///
/// The positions read back are this engine's extractor and renderer compared
/// with themselves before and after the cut: self-consistency, as the other
/// modules here label it.
#[cfg(test)]
mod appearance_streams {
    use super::tests_support::*;
    use super::*;

    fn area(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    fn band(area: Rect) -> Redaction {
        Redaction { area, mark: false }
    }

    /// Over `SECRET` where the standard appearance puts it on a `/Rect`
    /// whose bottom is y 40, and clear of the space before it.
    fn over_secret_at(bottom: f64) -> Rect {
        area(56.0, bottom, 400.0, bottom + 30.0)
    }

    fn numbers(values: &[f64]) -> Object {
        Object::Array(values.iter().map(|v| Object::Real(*v)).collect())
    }

    /// The page: `KEEP` in Liberation Serif at the top, drawn by the builder
    /// so the font is registered, and nothing else. Returns it opened, with
    /// the font's object.
    fn page() -> (Arc<CosDocument>, ObjRef) {
        let mut builder = tinker_pdf_cos::DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(
            b"F0",
            b"LiberationSerif",
            &crate::subset::tests_support::face()
        ));
        builder.add_page(400.0, 300.0, |p| p.text(b"F0", 12.0, 300.0, 280.0, "KEEP"));
        let doc = open(super::tests_support::built(builder));
        let font = crate::subset::tests_support::only_font(&doc);
        (doc, font)
    }

    /// An appearance stream drawing `content` in `/F0`, the page's font.
    fn appearance(
        editor: &mut DocumentEditor,
        font: ObjRef,
        bbox: [f64; 4],
        content: &str,
    ) -> ObjRef {
        let mut fonts = Dict::new();
        fonts.insert(editor.intern(b"F0"), Object::Ref(font));
        let mut resources = Dict::new();
        resources.insert(editor.intern(b"Font"), Object::Dict(fonts));
        let mut dict = Dict::new();
        dict.insert(
            editor.intern(b"Type"),
            Object::Name(editor.intern(b"XObject")),
        );
        dict.insert(
            editor.intern(b"Subtype"),
            Object::Name(editor.intern(b"Form")),
        );
        dict.insert(editor.intern(b"BBox"), numbers(&bbox));
        dict.insert(Name::RESOURCES, Object::Dict(resources));
        let stream = editor.allocate();
        editor.put_stream(
            stream,
            StreamData {
                dict,
                data: content.as_bytes().to_vec(),
            },
        );
        stream
    }

    /// The standard appearance: `PUBLIC SECRET` at 24 points in a box twice
    /// the size of the `/Rect` it is fitted onto.
    fn public_secret(editor: &mut DocumentEditor, font: ObjRef) -> ObjRef {
        appearance(
            editor,
            font,
            [0.0, 0.0, 400.0, 40.0],
            "BT /F0 24 Tf 0 10 Td (PUBLIC SECRET) Tj ET",
        )
    }

    /// The `/Rect` the standard appearance is fitted onto, with its bottom at
    /// `bottom`.
    fn rect_at(bottom: f64) -> [f64; 4] {
        [10.0, bottom, 210.0, bottom + 20.0]
    }

    /// An annotation dictionary of `subtype` whose `/AP` is `ap`.
    fn annotation(editor: &DocumentEditor, subtype: &[u8], rect: [f64; 4], ap: Object) -> Dict {
        let mut dict = Dict::new();
        dict.insert(
            editor.intern(b"Type"),
            Object::Name(editor.intern(b"Annot")),
        );
        dict.insert(
            editor.intern(b"Subtype"),
            Object::Name(editor.intern(subtype)),
        );
        dict.insert(editor.intern(b"Rect"), numbers(&rect));
        dict.insert(editor.intern(b"AP"), ap);
        dict
    }

    /// `/AP << /N stream >>`, direct.
    fn normal(editor: &DocumentEditor, stream: ObjRef) -> Object {
        let mut ap = Dict::new();
        ap.insert(editor.intern(b"N"), Object::Ref(stream));
        Object::Dict(ap)
    }

    /// An annotation as an object of its own.
    fn object(editor: &mut DocumentEditor, annotation: Dict) -> Object {
        let reference = editor.allocate();
        editor.put(reference, Object::Dict(annotation));
        Object::Ref(reference)
    }

    /// Page zero's `/Annots`, set to `entries`.
    fn annots(editor: &mut DocumentEditor, entries: Vec<Object>) {
        let page = editor.page_refs()[0];
        let Some(Object::Dict(mut dict)) = editor.get(page) else {
            panic!("the page is a dictionary");
        };
        dict.insert(editor.intern(b"Annots"), Object::Array(entries));
        editor.put(page, Object::Dict(dict));
    }

    #[track_caller]
    fn saved(editor: &DocumentEditor) -> Vec<u8> {
        let bytes = editor.save(&tinker_pdf_cos::WriteOptions {
            mode: tinker_pdf_cos::WriteMode::Rewrite,
            ..tinker_pdf_cos::WriteOptions::default()
        });
        super::tests_support::held(editor, &bytes);
        bytes
    }

    /// What the extractor reads once page zero's annotations are flattened
    /// into its content (12.5.5's fit, as `flatten_annotations` writes it),
    /// bottom to top.
    fn flattened_lines(bytes: Vec<u8>) -> Vec<(f64, String)> {
        let mut editor = DocumentEditor::new(open(bytes));
        editor.flatten_annotations(0).expect("page zero");
        lines_of(saved(&editor))
    }

    /// The annotation at `index` in page zero's `/Annots`, resolved.
    fn annotation_at(doc: &CosDocument, index: usize) -> Dict {
        let pages = tinker_pdf_cos::pages::collect(doc);
        let page = doc.get(pages[0].reference).expect("the page");
        let annots = doc.resolve_key(page.as_dict().expect("a dict"), doc.intern(b"Annots"));
        let entry = annots.as_array().expect("an array")[index].clone();
        doc.resolve(&entry).as_dict().expect("a dict").clone()
    }

    /// The stream an annotation's `/AP` `/N` names.
    fn normal_of(doc: &CosDocument, annotation: &Dict) -> ObjRef {
        let ap = doc.resolve_key(annotation, doc.intern(b"AP"));
        ap.as_dict()
            .expect("an /AP")
            .get_ref(doc.intern(b"N"))
            .expect("an /N stream")
    }

    /// A FreeText annotation whose appearance draws `PUBLIC SECRET`, and a
    /// rectangle over `SECRET` where 12.5.5 puts it on the page.
    ///
    /// `SECRET` is gone from every stream, from the extractor and from the
    /// render; `PUBLIC` is in all three, and renders exactly as it did. The
    /// appearance is cut **in place**: one annotation draws it, so it needs
    /// no copy, and its object is the one the annotation still names.
    #[test]
    fn an_appearance_under_a_redaction_is_cut_where_its_annotation_draws_it() {
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        let stream = public_secret(&mut editor, font);
        let ap = normal(&editor, stream);
        let note = annotation(&editor, b"FreeText", rect_at(40.0), ap);
        let entry = object(&mut editor, note);
        annots(&mut editor, vec![entry]);
        let bytes = saved(&editor);

        assert_eq!(
            flattened_lines(bytes.clone()),
            vec![
                (45.0, "PUBLIC SECRET".to_string()),
                (280.0, "KEEP".to_string())
            ],
            "the fixture draws what its comment says, where it says"
        );
        let before = render(bytes.clone());
        let over = over_secret_at(40.0);
        assert!(ink_in(&before, 300.0, over) > 20, "SECRET starts inked");

        let (after, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 6, "S, E, C, R, E and T");
        assert_eq!(report.operations, 1);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);

        assert_eq!(
            flattened_lines(after.clone()),
            vec![(45.0, "PUBLIC".to_string()), (280.0, "KEEP".to_string())]
        );
        let rendered = render(after.clone());
        assert_eq!(ink_in(&rendered, 300.0, over), 0, "no ink under the band");
        assert_eq!(
            differing_outside(&before, &rendered, 300.0, area(55.0, 40.0, 101.0, 60.0)),
            0,
            "PUBLIC, and everything else, renders exactly as it did"
        );

        let reopened = CosDocument::open(after).expect("it reopens");
        let streams = all_streams(&reopened);
        assert!(
            streams.contains("PUBLIC") && !streams.contains("SECRET"),
            "{streams}"
        );
        let annotation = annotation_at(&reopened, 0);
        let drawn = reopened
            .stream_decoded(normal_of(&reopened, &annotation))
            .expect("the appearance decodes");
        assert!(
            String::from_utf8_lossy(&drawn).contains("PUBLIC"),
            "the annotation still names the stream that was cut"
        );
        assert_eq!(forms_in(&reopened), 1, "and no copy was made");
    }

    /// Gives the form `stream` the entry `key`.
    fn with_entry(editor: &mut DocumentEditor, stream: ObjRef, key: &[u8], value: Object) {
        let form = editor.get(stream).expect("the form");
        let mut dict = form.as_dict().expect("its dictionary").clone();
        assert!(!dict.contains_key(Name::FILTER), "its content is plain");
        dict.insert(editor.intern(key), value);
        let data = editor.stream_bytes(stream).expect("its content");
        editor.put_stream(stream, StreamData { dict, data });
    }

    /// The corners of the two rectangles that place an appearance may be objects of
    /// their own (7.3.10), and it is cut where it is drawn all the same.
    #[test]
    fn an_appearance_is_cut_wherever_its_corners_are_said() {
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        let stream = public_secret(&mut editor, font);
        let [wide, right] = [400, 210].map(|corner| {
            let apart = editor.allocate();
            editor.put(apart, Object::Int(corner));
            Object::Ref(apart)
        });
        let corners = [Object::Int(0), Object::Int(0), wide, Object::Int(40)];
        with_entry(
            &mut editor,
            stream,
            b"BBox",
            Object::Array(corners.to_vec()),
        );
        let ap = normal(&editor, stream);
        let mut note = annotation(&editor, b"FreeText", rect_at(40.0), ap);
        let corners = [Object::Int(10), Object::Int(40), right, Object::Int(60)];
        note.insert(editor.intern(b"Rect"), Object::Array(corners.to_vec()));
        let entry = object(&mut editor, note);
        annots(&mut editor, vec![entry]);
        let bytes = saved(&editor);

        let over = over_secret_at(40.0);
        let before = render(bytes.clone());
        assert!(ink_in(&before, 300.0, over) > 20, "SECRET starts inked");

        let (after, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 6, "SECRET, and not PUBLIC");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(
            flattened_lines(after.clone()),
            vec![(45.0, "PUBLIC".to_string()), (280.0, "KEEP".to_string())]
        );
        let rendered = render(after);
        assert_eq!(ink_in(&rendered, 300.0, over), 0, "no ink under the band");
        assert_eq!(
            differing_outside(&before, &rendered, 300.0, area(55.0, 40.0, 101.0, 60.0)),
            0,
            "PUBLIC renders exactly as it did"
        );
    }

    /// A form is measured by the matrix it is drawn by, and one with a `/Matrix` that is
    /// not six numbers is drawn by none (8.10.2): an appearance whose array has a seventh,
    /// and a page's form, whose first six items are read, where one of them is no number.
    #[test]
    fn a_form_is_cut_by_the_matrix_it_is_drawn_by() {
        let with_a_word = |editor: &DocumentEditor, numbers: [i64; 7]| {
            let mut items = numbers.map(Object::Int);
            items[1] = Object::Name(editor.intern(b"No"));
            Object::Array(items.to_vec())
        };
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        let stream = public_secret(&mut editor, font);
        let turned = with_a_word(&editor, [0, 1, -1, 0, 0, 0, 9]);
        with_entry(&mut editor, stream, b"Matrix", turned);
        let ap = normal(&editor, stream);
        let note = annotation(&editor, b"FreeText", rect_at(40.0), ap);
        let entry = object(&mut editor, note);
        annots(&mut editor, vec![entry]);
        let shown = saved(&editor);

        let mut editor = DocumentEditor::new(open(public_secret_drawn_by("/Fm0 Do")));
        let page = editor.get(editor.page_refs()[0]).expect("the page");
        let page = page.as_dict().expect("a dictionary");
        let resources = Resolve::resolve_key(&editor, page, Name::RESOURCES);
        let resources = resources.as_dict().expect("a dictionary");
        let forms = Resolve::resolve_key(&editor, resources, editor.intern(b"XObject"));
        let forms = forms.as_dict().expect("a dictionary");
        let form = forms.get_ref(editor.intern(b"Fm0")).expect("the form");
        let doubled = with_a_word(&editor, [2, 0, 0, 0, 2, 0, 0]);
        with_entry(&mut editor, form, b"Matrix", doubled);
        let drawn = saved(&editor);
        // How far up it is moved is an object of its own (7.3.10).
        let up = editor.allocate();
        editor.put(up, Object::Int(100));
        let mut items = [1, 0, 0, 1, 0, 0].map(Object::Int);
        items[5] = Object::Ref(up);
        with_entry(&mut editor, form, b"Matrix", Object::Array(items.to_vec()));
        let moved = saved(&editor);

        for (bytes, bottom) in [(shown, 40.0), (drawn, 45.0), (moved, 145.0)] {
            only_the_secret_is_cut(bytes, bottom);
        }
    }

    /// Redacts `SECRET` out of `bytes`, which draws it `bottom` up the page as
    /// [`over_secret_at`] has it, and holds what is drawn beside it to what was.
    fn only_the_secret_is_cut(bytes: Vec<u8>, bottom: f64) {
        let over = over_secret_at(bottom);
        let before = render(bytes.clone());
        assert!(ink_in(&before, 300.0, over) > 20, "SECRET starts inked");
        let (after, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 6, "SECRET, and not PUBLIC");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let rendered = render(after);
        assert_eq!(ink_in(&rendered, 300.0, over), 0, "no ink under the band");
        let around = area(55.0, bottom, 101.0, bottom + 20.0);
        let differing = differing_outside(&before, &rendered, 300.0, around);
        assert_eq!(differing, 0, "PUBLIC renders exactly as it did");
    }

    /// A reference may lead to another one, to an annotation and to its appearance, and it
    /// is cut where it is drawn: the object at the end, whatever else names that.
    #[test]
    fn an_appearance_is_cut_however_far_references_lead_to_it() {
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        let stream = public_secret(&mut editor, font);
        let further = |editor: &mut DocumentEditor, to: Object| {
            let at = editor.allocate();
            editor.put(at, to);
            Object::Ref(at)
        };
        let form = further(&mut editor, Object::Ref(stream));
        let ap = Dict::from_iter([(editor.intern(b"N"), form)]);
        let note = annotation(&editor, b"FreeText", rect_at(40.0), Object::Dict(ap));
        let own = object(&mut editor, note);
        let entry = further(&mut editor, own.clone());
        let other = annotation(
            &editor,
            b"FreeText",
            rect_at(140.0),
            normal(&editor, stream),
        );
        let other = object(&mut editor, other);
        annots(&mut editor, vec![entry, other]);
        only_the_secret_is_cut(saved(&editor), 40.0);

        // The annotation itself is given a copy, not what refers to it.
        apply(&mut editor, 0, &[band(over_secret_at(40.0))]).expect("the page exists");
        let own = Resolve::resolve(&editor, &own);
        let own = own.as_dict().expect("the annotation");
        let ap = Resolve::resolve_key(&editor, own, editor.intern(b"AP"));
        let shown = ap
            .as_dict()
            .and_then(|ap| editor.stream_named(ap.get(Name::N)?));
        assert!(shown.is_some_and(|shown| shown != stream), "{shown:?}");
    }

    /// 12.5.5 maps the form's `/BBox` **through its `/Matrix`** before
    /// fitting it, so an appearance turned a quarter turn runs up the page.
    ///
    /// `/Matrix [0 1 -1 0 0 0]` turns form (x, y) to (−y, x); the box
    /// 0 0 400 40 turns to x −40..0, y 0..400, and fitted onto
    /// `[300 10 320 210]` that is a halving and a move: page
    /// (320 − y/2, 10 + x/2). `PUBLIC` runs up from y 10 to 52.67 and
    /// `SECRET` from 55.67 to 100.35, both between x 303 and 315. A fit that
    /// ignored the matrix squeezes the 400-wide box into 20 points across and
    /// stretches it five times up, and cuts something else entirely. A seventh
    /// number in the array is none of the matrix's.
    #[test]
    fn a_turned_appearance_is_cut_where_its_matrix_turns_it() {
        let turned = [0.0, 1.0, -1.0, 0.0, 0.0, 0.0, 9.0];
        for matrix in [&turned[..6], &turned[..]] {
            a_turned_one_is_cut(numbers(matrix));
        }
    }

    /// That one, turned by `matrix`.
    fn a_turned_one_is_cut(matrix: Object) {
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        let stream = appearance(
            &mut editor,
            font,
            [0.0, 0.0, 400.0, 40.0],
            "BT /F0 24 Tf 0 10 Td (PUBLIC SECRET) Tj ET",
        );
        with_entry(&mut editor, stream, b"Matrix", matrix);
        let ap = normal(&editor, stream);
        let stamp = annotation(&editor, b"Stamp", [300.0, 10.0, 320.0, 210.0], ap);
        let entry = object(&mut editor, stamp);
        annots(&mut editor, vec![entry]);
        let bytes = saved(&editor);

        let over = area(295.0, 56.0, 325.0, 120.0);
        let before = render(bytes.clone());
        assert!(ink_in(&before, 300.0, over) > 20, "SECRET starts inked");

        let (after, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 6, "SECRET, and not PUBLIC");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);

        let rendered = render(after.clone());
        assert_eq!(ink_in(&rendered, 300.0, over), 0, "no ink under the band");
        assert_eq!(
            differing_outside(&before, &rendered, 300.0, area(300.0, 55.0, 318.0, 101.0)),
            0,
            "PUBLIC renders exactly as it did"
        );
        let streams = all_streams(&CosDocument::open(after).expect("it reopens"));
        assert!(
            streams.contains("PUBLIC") && !streams.contains("SECRET"),
            "{streams}"
        );
    }

    /// Every stream a viewer can show is cut, not only the one it shows
    /// today: both states of `/N` and of `/D`, the single `/R`, and the
    /// appearance of an annotation flagged hidden.
    ///
    /// A checkbox's off state is what `/AS` selects; its on state draws on the
    /// next click with no edit to the file, and a hidden annotation is one
    /// bit from being drawn. Six streams, six glyphs each. Turned on after
    /// the cut, the checkbox still draws nothing under the band.
    #[test]
    fn every_appearance_a_viewer_can_show_is_cut() {
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        let states = |editor: &mut DocumentEditor| {
            let on = public_secret(editor, font);
            let off = public_secret(editor, font);
            let mut dict = Dict::new();
            dict.insert(editor.intern(b"On"), Object::Ref(on));
            dict.insert(editor.intern(b"Off"), Object::Ref(off));
            Object::Dict(dict)
        };
        let n = states(&mut editor);
        let d = states(&mut editor);
        let r = public_secret(&mut editor, font);
        let mut ap = Dict::new();
        ap.insert(editor.intern(b"N"), n);
        ap.insert(editor.intern(b"D"), d);
        ap.insert(editor.intern(b"R"), Object::Ref(r));
        let mut checkbox = annotation(&editor, b"Widget", rect_at(40.0), Object::Dict(ap));
        checkbox.insert(editor.intern(b"AS"), Object::Name(editor.intern(b"Off")));
        let checkbox = object(&mut editor, checkbox);

        let hidden_stream = public_secret(&mut editor, font);
        let ap = normal(&editor, hidden_stream);
        let mut hidden = annotation(&editor, b"FreeText", rect_at(40.0), ap);
        hidden.insert(editor.intern(b"F"), Object::Int(2));
        let hidden = object(&mut editor, hidden);
        annots(&mut editor, vec![checkbox, hidden]);
        let bytes = saved(&editor);

        let over = over_secret_at(40.0);
        let (after, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 36, "six streams, SECRET from each");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let reopened = CosDocument::open(after.clone()).expect("it reopens");
        let streams = all_streams(&reopened);
        assert!(!streams.contains("SECRET"), "{streams}");
        assert_eq!(forms_in(&reopened), 6, "each cut in place, no copies");

        // Ticked: the state that was not drawn when the page was redacted.
        let mut editor = DocumentEditor::new(open(after));
        let page_ref = editor.page_refs()[0];
        let Some(Object::Dict(page)) = editor.get(page_ref) else {
            panic!("the page is a dictionary");
        };
        let checkbox = Resolve::resolve_key(&editor, &page, editor.intern(b"Annots"))
            .as_array()
            .and_then(|a| a.first().and_then(Object::as_objref))
            .expect("the checkbox is an object");
        let Some(Object::Dict(mut dict)) = editor.get(checkbox) else {
            panic!("the checkbox is a dictionary");
        };
        dict.insert(editor.intern(b"AS"), Object::Name(editor.intern(b"On")));
        editor.put(checkbox, Object::Dict(dict));
        let ticked = render(saved(&editor));
        assert_eq!(ink_in(&ticked, 300.0, over), 0, "the on state is cut too");
        assert!(
            ink_in(&ticked, 300.0, area(11.0, 46.0, 51.0, 53.0)) > 20,
            "and still draws PUBLIC"
        );
    }

    /// One appearance stream, and one `/AP` dictionary, shared by two
    /// annotations — one under the band and one not.
    ///
    /// Both are fitted onto `/Rect`s of the same size, at y 40 and y 190, so
    /// they are one form at two placements and are cut exactly at each: the
    /// covered annotation is given a copy, cut, through an `/AP` of its own,
    /// and the other keeps the shared dictionary and the stream exactly as
    /// they were. Writing the copy into the shared `/AP` would cut both.
    #[test]
    fn an_appearance_two_annotations_share_is_cut_only_where_it_is_covered() {
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        let stream = public_secret(&mut editor, font);
        let shared_ap = editor.allocate();
        let ap = normal(&editor, stream);
        editor.put(shared_ap, ap);
        let lower = annotation(&editor, b"FreeText", rect_at(40.0), Object::Ref(shared_ap));
        let upper = annotation(&editor, b"FreeText", rect_at(190.0), Object::Ref(shared_ap));
        let lower = object(&mut editor, lower);
        let upper = object(&mut editor, upper);
        annots(&mut editor, vec![lower, upper]);
        let bytes = saved(&editor);

        let over = over_secret_at(40.0);
        let before = render(bytes.clone());
        let (after, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 6, "one placement's SECRET");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);

        assert_eq!(
            flattened_lines(after.clone()),
            vec![
                (45.0, "PUBLIC".to_string()),
                (195.0, "PUBLIC SECRET".to_string()),
                (280.0, "KEEP".to_string())
            ],
            "each annotation lost what its own placement put under the band"
        );
        let rendered = render(after.clone());
        assert_eq!(ink_in(&rendered, 300.0, over), 0, "no ink under the band");
        assert_eq!(
            differing_outside(&before, &rendered, 300.0, area(55.0, 40.0, 101.0, 60.0)),
            0,
            "the upper annotation, and the lower's PUBLIC, render as they did"
        );

        let reopened = CosDocument::open(after).expect("it reopens");
        let (lower, upper) = (annotation_at(&reopened, 0), annotation_at(&reopened, 1));
        let (cut, whole) = (normal_of(&reopened, &lower), normal_of(&reopened, &upper));
        assert_ne!(cut, whole, "the covered annotation draws a copy");
        let text = |r: ObjRef| {
            String::from_utf8_lossy(&reopened.stream_decoded(r).expect("it decodes")).into_owned()
        };
        assert!(text(whole).contains("PUBLIC SECRET"), "{}", text(whole));
        assert!(
            text(cut).contains("PUBLIC") && !text(cut).contains("SECRET"),
            "{}",
            text(cut)
        );
        assert!(
            matches!(upper.get(reopened.intern(b"AP")), Some(Object::Ref(_))),
            "the uncovered annotation still names the shared /AP"
        );
    }

    /// The covered annotation is written **into** `/Annots` rather than as an
    /// object, and shares its appearance with one that is not covered. It is
    /// pointed at its copy where it sits, in the page's own array.
    #[test]
    fn an_annotation_written_into_annots_itself_is_pointed_at_its_copy() {
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        let stream = public_secret(&mut editor, font);
        let ap = normal(&editor, stream);
        let lower = annotation(&editor, b"FreeText", rect_at(40.0), ap.clone());
        let upper = annotation(&editor, b"FreeText", rect_at(190.0), ap);
        let upper = object(&mut editor, upper);
        annots(&mut editor, vec![Object::Dict(lower), upper]);
        let bytes = saved(&editor);

        let over = over_secret_at(40.0);
        let (after, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 6);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);

        let rendered = render(after.clone());
        assert_eq!(ink_in(&rendered, 300.0, over), 0, "no ink under the band");
        assert!(
            ink_in(&rendered, 300.0, area(57.0, 196.0, 99.0, 203.0)) > 20,
            "the upper annotation still draws SECRET"
        );
        let reopened = CosDocument::open(after).expect("it reopens");
        let (lower, upper) = (annotation_at(&reopened, 0), annotation_at(&reopened, 1));
        assert_ne!(normal_of(&reopened, &lower), normal_of(&reopened, &upper));
    }

    /// A rectangle that covers no appearance writes no appearance: every
    /// stream, every `/AP` and every annotation is the object it was, and
    /// nothing is copied.
    #[test]
    fn an_appearance_no_rectangle_touches_is_left_as_it_was() {
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        let stream = public_secret(&mut editor, font);
        let ap = normal(&editor, stream);
        let note = annotation(&editor, b"FreeText", rect_at(40.0), ap);
        let note = object(&mut editor, note);
        annots(&mut editor, vec![note]);
        let bytes = saved(&editor);
        let original = open(bytes.clone());
        let was = annotation_at(&original, 0);

        let mut editor = DocumentEditor::new(Arc::clone(&original));
        let report =
            apply(&mut editor, 0, &[band(area(0.0, 100.0, 400.0, 150.0))]).expect("page zero");
        assert_eq!(report, RedactionReport::default());
        let reopened = CosDocument::open(saved(&editor)).expect("it reopens");
        let is = annotation_at(&reopened, 0);
        let (before, after) = (normal_of(&original, &was), normal_of(&reopened, &is));
        assert_eq!(
            original.stream_decoded(before).expect("it decodes"),
            reopened.stream_decoded(after).expect("it decodes"),
            "the appearance is byte for byte what it was"
        );
        assert_eq!(forms_in(&reopened), 1, "and was not copied");
    }

    /// An appearance with no `/Resources` of its own names its font in the
    /// page's (8.10.1), as the renderer draws it, and is measured there — not left
    /// as a run in a font no scope has.
    #[test]
    fn an_appearance_without_resources_is_measured_in_the_pages() {
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        let stream = public_secret(&mut editor, font);
        let Some(Object::Dict(dict)) = editor.get(stream) else {
            panic!("the appearance has a dictionary");
        };
        let dict: Dict = dict
            .iter()
            .filter(|(key, _)| *key != Name::RESOURCES)
            .cloned()
            .collect();
        let data = editor
            .stream_bytes(stream)
            .expect("the appearance's content");
        editor.put_stream(stream, StreamData { dict, data });
        let ap = normal(&editor, stream);
        let note = annotation(&editor, b"FreeText", rect_at(40.0), ap);
        let note = object(&mut editor, note);
        annots(&mut editor, vec![note]);

        let ink = |bytes: &[u8]| ink_in(&render(bytes.to_vec()), 300.0, over_secret_at(40.0));
        let before = saved(&editor);
        assert!(ink(&before) > 10, "SECRET is drawn in the page's font");
        let (after, report) = redact(open(before), &[band(over_secret_at(40.0))]);
        assert_eq!(report.glyphs, 6);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(ink(&after), 0);
        let streams = all_streams(&CosDocument::open(after).expect("it reopens"));
        assert!(
            streams.contains("PUBLIC") && !streams.contains("SECRET"),
            "{streams}"
        );
    }

    /// An annotation of `stream` whose `/Rect` is 200 points right of its upper left
    /// corner and 20 below, and whose `/F` is `flags`.
    fn cornered(editor: &DocumentEditor, stream: ObjRef, corner: (f64, f64), flags: i64) -> Dict {
        let (x, y) = corner;
        let rect = [x, y - 20.0, x + 200.0, y];
        let mut note = annotation(editor, b"FreeText", rect, normal(editor, stream));
        note.insert(editor.intern(b"F"), Object::Int(flags));
        note
    }

    /// Table 165's bit 5.
    const NO_ROTATE: i64 = 16;

    /// `SECRET` where the standard appearance has it on the `/Rect` with that corner, which
    /// is from 46 points right of it to the end and all of its height, and where it is seen
    /// once that is turned about the corner on a page that is shown turned by `rotation`:
    /// 46 to 200 points up from the corner, left of it, or down, and 20 to its side.
    fn secret_of(corner: (f64, f64), rotation: i64) -> (Rect, Rect) {
        let (x, y) = corner;
        let seen = match rotation {
            90 => area(x, y + 46.0, x + 20.0, y + 200.0),
            180 => area(x - 200.0, y, x - 46.0, y + 20.0),
            _ => area(x - 20.0, y - 200.0, x, y - 46.0),
        };
        (area(x + 46.0, y - 20.0, x + 200.0, y), seen)
    }

    /// Where a render of the page turned clockwise by `rotation` has `area` of it, as
    /// [`ink_in`] counts one from the bottom, and how tall that render is.
    fn shown(area: Rect, rotation: i64) -> (Rect, f64) {
        let Rect { x0, y0, x1, y1 } = area;
        let rect = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
        match rotation {
            90 => (rect(y0, 400.0 - x1, y1, 400.0 - x0), 400.0),
            180 => (rect(400.0 - x1, 300.0 - y1, 400.0 - x0, 300.0 - y0), 300.0),
            _ => (rect(300.0 - y1, x0, 300.0 - y0, x1), 400.0),
        }
    }

    /// The corner of a `/Rect` that is on the page whole, as what is on it is when it is
    /// turned.
    fn corner_on(rotation: i64) -> (f64, f64) {
        match rotation {
            90 => (100.0, 80.0),
            180 => (200.0, 100.0),
            _ => (100.0, 250.0),
        }
    }

    /// An annotation that stays upright on a page that is shown turned (12.5.3,
    /// `/NoRotate`) is seen turned about the upper left corner of its `/Rect`, and its
    /// appearance is cut where it is seen. It is cut where `/Rect` puts it as well, where a
    /// viewer that does not read the flag shows it.
    #[test]
    fn an_appearance_that_stays_upright_is_cut_where_it_is_seen() {
        for rotation in [90, 180, 270] {
            let (doc, font) = page();
            let mut editor = DocumentEditor::new(doc);
            assert!(editor.rotate_page(0, rotation));
            let stream = public_secret(&mut editor, font);
            let note = cornered(&editor, stream, corner_on(rotation), NO_ROTATE);
            let note = object(&mut editor, note);
            annots(&mut editor, vec![note]);
            let bytes = saved(&editor);

            let (stated, seen) = secret_of(corner_on(rotation), rotation);
            let (view, tall) = shown(seen, rotation);
            let before = render(bytes.clone());
            assert!(ink_in(&before, tall, view) > 20, "SECRET is seen there");

            // One that has no end the way the text goes covers it too.
            let mut endless = seen;
            match rotation {
                90 => endless.y1 = f64::INFINITY,
                180 => endless.x0 = f64::NEG_INFINITY,
                _ => endless.y0 = f64::NEG_INFINITY,
            }
            for over in [seen, endless, stated] {
                let (after, report) = redact(open(bytes.clone()), &[band(over)]);
                assert_eq!(report.glyphs, 6, "SECRET, {rotation}, {over:?}");
                assert!(report.warnings.is_empty(), "{:?}", report.warnings);
                let rendered = render(after.clone());
                assert_eq!(ink_in(&rendered, tall, view), 0, "{rotation}, {over:?}");
                assert_eq!(
                    differing_outside(&before, &rendered, tall, view),
                    0,
                    "PUBLIC renders exactly as it did, {rotation}"
                );
                let streams = all_streams(&CosDocument::open(after).expect("it reopens"));
                assert!(
                    streams.contains("PUBLIC") && !streams.contains("SECRET"),
                    "{streams}"
                );
            }
        }
    }

    /// `area` as it is seen at `size` times its own about `corner`.
    fn sized(area: Rect, corner: (f64, f64), size: f64) -> Rect {
        let x = |at: f64| corner.0 + (at - corner.0) * size;
        let y = |at: f64| corner.1 + (at - corner.1) * size;
        Rect {
            x0: x(area.x0),
            y0: y(area.y0),
            x1: x(area.x1),
            y1: y(area.y1),
        }
    }

    /// An annotation that keeps its size however far the page is zoomed (12.5.3,
    /// `/NoZoom`) is seen at every size of the page's about the upper left corner of its
    /// `/Rect`, and its appearance is cut where any zoom shows it. A sticky note is one,
    /// and stays upright too, whatever its flags say (12.5.6.4).
    #[test]
    fn an_appearance_that_keeps_its_size_is_cut_where_any_zoom_shows_it() {
        /// Table 165's bit 4.
        const NO_ZOOM: i64 = 8;
        for (subtype, flags, rotation) in [
            (b"FreeText".as_slice(), NO_ZOOM, 0),
            (b"FreeText", NO_ZOOM | NO_ROTATE, 90),
            (b"Text", 0, 0),
            (b"Text", 0, 90),
        ] {
            let (doc, font) = page();
            let mut editor = DocumentEditor::new(doc);
            assert!(editor.rotate_page(0, rotation));
            let stream = public_secret(&mut editor, font);
            let corner = if rotation == 0 {
                (100.0, 250.0)
            } else {
                corner_on(90)
            };
            let mut note = cornered(&editor, stream, corner, flags);
            note.insert(Name::SUBTYPE, Object::Name(editor.intern(subtype)));
            let note = object(&mut editor, note);
            annots(&mut editor, vec![note]);
            let bytes = saved(&editor);

            for magnification in [0.5, 2.0] {
                let seen = match rotation {
                    0 => secret_of(corner, 90).0,
                    _ => secret_of(corner, 90).1,
                };
                let seen = sized(seen, corner, 1.0 / magnification);
                let (view, tall) = match rotation {
                    0 => (seen, 300.0),
                    _ => shown(seen, rotation),
                };
                let ink = |bytes: Vec<u8>| {
                    let options = crate::RenderOptions {
                        magnification,
                        ..crate::RenderOptions::default()
                    };
                    let document = crate::Document::open(bytes).expect("it opens");
                    ink_in(
                        &document.page(0).expect("a page").render(&options),
                        tall,
                        view,
                    )
                };
                let of = format!("{subtype:?} {rotation} {magnification}");
                assert!(ink(bytes.clone()) > 10, "SECRET is seen there, {of}");
                let (after, report) = redact(open(bytes.clone()), &[band(seen)]);
                assert!(report.glyphs >= 6, "SECRET at the least, {of}");
                assert!(report.warnings.is_empty(), "{:?}", report.warnings);
                assert_eq!(ink(after.clone()), 0, "{of}");
                let streams = all_streams(&CosDocument::open(after).expect("it reopens"));
                assert!(!literals(&streams).contains("SECRET"), "{streams}");
            }

            // Above the corner and left of it, turned or not, no zoom shows it, and far off
            // in the direction the last letters are in one does.
            let (x, y) = corner;
            for beside in [area(0.0, y, x, 300.0), area(0.0, 0.0, x - 20.0, y)] {
                let (_, report) = redact(open(bytes.clone()), &[band(beside)]);
                assert_eq!(report, RedactionReport::default(), "{subtype:?} {rotation}");
            }
            let far = area(x + 200.0, y - 11.0, x + 240.0, y - 1.0);
            let (after, report) = redact(open(bytes), &[band(far)]);
            assert!(report.glyphs > 0 && report.glyphs < 6, "{report:?}");
            let streams = all_streams(&CosDocument::open(after).expect("it reopens"));
            assert!(literals(&streams).contains("PUBLIC"), "{streams}");
        }
    }

    /// The cell of a pattern that such an appearance paints with is seen at every size with
    /// it, and is cut whole and named.
    #[test]
    fn a_cell_an_appearance_that_keeps_its_size_paints_with_is_cut_whole() {
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        let bbox = [0.0, 0.0, 400.0, 40.0];
        let stream = appearance(
            &mut editor,
            font,
            bbox,
            "/Pattern cs /Fm0 scn 0 0 400 40 re f",
        );
        let cell = public_secret(&mut editor, font);
        for (key, value) in [
            (b"PatternType".as_slice(), 1),
            (b"PaintType", 1),
            (b"TilingType", 1),
            (b"XStep", 400),
            (b"YStep", 40),
        ] {
            with_entry(&mut editor, cell, key, Object::Int(value));
        }
        with_resource(&mut editor, stream, (b"Pattern", b"Fm0"), cell);
        let note = cornered(&editor, stream, (100.0, 250.0), 8);
        let note = object(&mut editor, note);
        annots(&mut editor, vec![note]);
        let over = band(area(300.0, 200.0, 310.0, 210.0));
        let (after, report) = redact(open(saved(&editor)), &[over]);
        assert_eq!(report.glyphs, 13, "{:?}", report.warnings);
        assert!(
            matches!(
                report.warnings[..],
                [RedactionWarning::PatternOrMask { .. }, ..]
            ),
            "{:?}",
            report.warnings
        );
        let streams = all_streams(&CosDocument::open(after).expect("it reopens"));
        assert!(!literals(&streams).contains("PUBLIC"), "{streams}");
    }

    /// `editor`'s `stream` with `what` as `name` in the `kind` of its resources.
    fn with_resource(
        editor: &mut DocumentEditor,
        stream: ObjRef,
        (kind, name): (&[u8], &[u8]),
        what: ObjRef,
    ) {
        let form = editor.get(stream).expect("the form");
        let form = form.as_dict().expect("its dictionary");
        let resources = form.get(Name::RESOURCES).and_then(Object::as_dict);
        let mut resources = resources.expect("it has some").clone();
        let mut named = Dict::new();
        named.insert(editor.intern(name), Object::Ref(what));
        resources.insert(editor.intern(kind), Object::Dict(named));
        with_entry(editor, stream, b"Resources", Object::Dict(resources));
    }

    /// What an appearance that stays upright draws by others is cut where it is seen as its
    /// own text is: a form, an image, the cell of a pattern (8.7.3.1), and one that draws
    /// itself, which is cut in its one stream.
    #[test]
    fn what_an_upright_appearance_draws_by_others_is_cut_where_it_is_seen() {
        const TEXT: &str = "BT /F0 24 Tf 0 10 Td (PUBLIC SECRET) Tj ET";
        let bbox = [0.0, 0.0, 400.0, 40.0];
        let (stated, seen) = secret_of(corner_on(90), 90);
        for (what, content) in [
            ("form", "/Fm0 Do"),
            ("image", "q 200 0 0 40 200 0 cm /Fm0 Do Q"),
            ("cell", "/Pattern cs /Fm0 scn 0 0 400 40 re f"),
            ("itself", &format!("{TEXT} /Fm0 Do")),
        ] {
            let (doc, font) = page();
            let mut editor = DocumentEditor::new(doc);
            assert!(editor.rotate_page(0, 90));
            let stream = appearance(&mut editor, font, bbox, content);
            let kind = if what == "cell" { "Pattern" } else { "XObject" };
            let drawn = match what {
                "itself" => stream,
                "image" => {
                    let image = editor.allocate();
                    let named = |key: &[u8]| Object::Name(editor.intern(key));
                    let dict: Dict = [
                        (Name::SUBTYPE, named(b"Image")),
                        (editor.intern(b"Width"), Object::Int(2)),
                        (editor.intern(b"Height"), Object::Int(1)),
                        (editor.intern(b"BitsPerComponent"), Object::Int(8)),
                        (editor.intern(b"ColorSpace"), named(b"DeviceGray")),
                    ]
                    .into_iter()
                    .collect();
                    let data = vec![0, 0];
                    editor.put_stream(image, StreamData { dict, data });
                    image
                }
                _ => appearance(&mut editor, font, bbox, TEXT),
            };
            if what == "cell" {
                for (key, value) in [
                    (b"PatternType".as_slice(), 1),
                    (b"PaintType", 1),
                    (b"TilingType", 1),
                    (b"XStep", 400),
                    (b"YStep", 40),
                ] {
                    with_entry(&mut editor, drawn, key, Object::Int(value));
                }
            }
            with_resource(&mut editor, stream, (kind.as_bytes(), b"Fm0"), drawn);
            let note = cornered(&editor, stream, corner_on(90), NO_ROTATE);
            let note = object(&mut editor, note);
            annots(&mut editor, vec![note]);
            let bytes = saved(&editor);

            let (view, tall) = shown(seen, 90);
            let before = render(bytes.clone());
            assert!(ink_in(&before, tall, view) > 20, "{what} is seen there");
            for over in [seen, stated] {
                let (after, report) = redact(open(bytes.clone()), &[band(over)]);
                // A cell loses what is covered where the page's own lattice has it as well.
                let glyphs = report
                    .glyphs
                    .min(if what == "cell" { 6 } else { usize::MAX });
                let cut = if what == "image" { (0, 1) } else { (6, 0) };
                assert_eq!((glyphs, report.images), cut, "{what}, {over:?}");
                assert_eq!(ink_in(&render(after.clone()), tall, view), 0, "{what}");
                let streams = all_streams(&CosDocument::open(after).expect("it reopens"));
                assert!(!streams.contains("SECRET"), "{what}: {streams}");
            }
        }
    }

    /// Two annotations have one appearance on one `/Rect`, of which one stays upright: it
    /// is one form under one transform, seen in two places by the one and in one by the
    /// other, and what a rectangle covers where only the first is seen goes from that one
    /// alone.
    #[test]
    fn an_upright_appearance_is_told_from_one_that_turns_with_the_page() {
        let (doc, font) = page();
        let mut editor = DocumentEditor::new(doc);
        assert!(editor.rotate_page(0, 90));
        let stream = public_secret(&mut editor, font);
        let entries = [NO_ROTATE, 0].map(|flags| {
            let note = cornered(&editor, stream, corner_on(90), flags);
            object(&mut editor, note)
        });
        annots(&mut editor, entries.to_vec());
        let bytes = saved(&editor);

        let (stated, seen) = secret_of(corner_on(90), 90);
        let (after, report) = redact(open(bytes), &[band(seen)]);
        assert_eq!(report.glyphs, 6);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let rendered = render(after.clone());
        let ink = |area| {
            let (view, tall) = shown(area, 90);
            ink_in(&rendered, tall, view)
        };
        assert_eq!(ink(seen), 0, "the upright one has lost it");
        assert!(ink(stated) > 20, "and the other shows it");
        let reopened = CosDocument::open(after).expect("it reopens");
        let words = [0, 1].map(|index| {
            let drawn = normal_of(&reopened, &annotation_at(&reopened, index));
            let drawn = reopened.stream_decoded(drawn).expect("it decodes");
            String::from_utf8_lossy(&drawn).contains("SECRET")
        });
        assert_eq!(words, [false, true]);
    }
}

/// Type 3 glyph procedures (9.6.5) that draw text or an image, measured at
/// each use and removed at the use that draws under a rectangle.
///
/// The fixture's face, `/T3`, has glyphs one point wide at `1 Tf` whose
/// procedures draw far outside that point: `A` shows `SECRET` and `B`
/// `PUBLIC` in 12-point Liberation Serif from the glyph's origin, `C` draws
/// a twelve-point square as an inline image, `D` draws `/Fm0` — a form
/// showing `SECRET` — `E` shows its own glyph twice, and `F` shows text in a
/// font no scope has. `G`, `H` and `I` name what only the font's own
/// `/Resources` has, or has differently: `G` draws `/Im0`, a fifty-point
/// image, `H` shows `SECRET` in `/Own`, and `I` draws `/Fm1`, which the page
/// binds to an empty form and the font to `/Fm0`'s. So a rectangle over a procedure's text, clear of the
/// glyph's own one-point box, is a rectangle only the procedure's
/// measurement can see, and every test here puts one there.
///
/// The extractor reads a Type 3 glyph by running its procedure, so what it
/// reads back is the procedure's text: this engine's extractor and renderer,
/// compared with themselves before and after.
#[cfg(test)]
mod glyph_procedures {
    use super::tests_support::*;
    use super::*;

    fn area(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    fn band(area: Rect) -> Redaction {
        Redaction { area, mark: false }
    }

    /// How far apart text and its outlines are at most here, in levels of 255.
    const CLOSE: u8 = 40;

    /// Each glyph's procedure, by its name in `/CharProcs`, in code order
    /// from 65 (`A`).
    const PROCEDURES: [(&str, &[u8]); 9] = [
        ("secret", b"1000 0 d0 BT /F0 12000 Tf 0 0 Td (SECRET) Tj ET"),
        ("public", b"1000 0 d0 BT /F0 12000 Tf 0 0 Td (PUBLIC) Tj ET"),
        (
            "square",
            b"1000 0 d0 q 12000 0 0 12000 0 0 cm BI /W 1 /H 1 /CS /G /BPC 8 ID \x00 EI Q",
        ),
        ("form", b"1000 0 d0 /Fm0 Do"),
        ("itself", b"1000 0 d0 BT /T3 1000 Tf (EE) Tj ET"),
        ("lost", b"1000 0 d0 BT /Nowhere 12000 Tf (SECRET) Tj ET"),
        ("image", b"1000 0 d0 q 50000 0 0 50000 0 0 cm /Im0 Do Q"),
        ("own", b"1000 0 d0 BT /Own 12000 Tf 0 0 Td (SECRET) Tj ET"),
        ("theirs", b"1000 0 d0 /Fm1 Do"),
    ];

    fn stream(editor: &mut DocumentEditor, dict: Dict, data: &[u8]) -> ObjRef {
        let reference = editor.allocate();
        editor.put_stream(
            reference,
            StreamData {
                dict,
                data: data.to_vec(),
            },
        );
        reference
    }

    /// A 400 by 300 page drawing `content` with `/T3` in scope, and `/F0`
    /// (Liberation Serif, embedded whole) and `/Fm0` beside it — in the
    /// page's scope, which is where this engine runs a procedure, and in the
    /// Type 3 font's own `/Resources`, which is where 9.6.5 says to look.
    fn document(content: &str) -> Vec<u8> {
        let mut builder = tinker_pdf_cos::DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(
            b"F0",
            b"LiberationSerif",
            &crate::subset::tests_support::face()
        ));
        builder.add_page(400.0, 300.0, |p| p.text(b"F0", 12.0, 300.0, 280.0, "KEEP"));
        let doc = open(super::tests_support::built(builder));
        let font = crate::subset::tests_support::only_font(&doc);
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        let name = |editor: &DocumentEditor, n: &str| editor.intern(n.as_bytes());

        let mut fonts = Dict::new();
        fonts.insert(name(&editor, "F0"), Object::Ref(font));
        let mut form_resources = Dict::new();
        form_resources.insert(name(&editor, "Font"), Object::Dict(fonts.clone()));
        let mut form = Dict::new();
        form.insert(
            name(&editor, "Subtype"),
            Object::Name(name(&editor, "Form")),
        );
        form.insert(
            name(&editor, "BBox"),
            Object::Array(
                [0, 0, 60000, 15000]
                    .iter()
                    .map(|v| Object::Int(*v))
                    .collect(),
            ),
        );
        form.insert(Name::RESOURCES, Object::Dict(form_resources));
        let empty = stream(&mut editor, form.clone(), b"");
        let form = stream(&mut editor, form, b"BT /F0 12000 Tf 0 0 Td (SECRET) Tj ET");
        let mut image = Dict::new();
        for (key, value) in [
            ("Subtype", Object::Name(name(&editor, "Image"))),
            ("Width", Object::Int(1)),
            ("Height", Object::Int(1)),
            ("ColorSpace", Object::Name(name(&editor, "DeviceGray"))),
            ("BitsPerComponent", Object::Int(8)),
        ] {
            image.insert(name(&editor, key), value);
        }
        let image = stream(&mut editor, image, &[0]);

        let mut procs = Dict::new();
        let mut differences = vec![Object::Int(65)];
        for (glyph, body) in PROCEDURES {
            let procedure = stream(&mut editor, Dict::new(), body);
            procs.insert(name(&editor, glyph), Object::Ref(procedure));
            differences.push(Object::Name(name(&editor, glyph)));
        }
        let mut xobjects = Dict::new();
        xobjects.insert(name(&editor, "Fm0"), Object::Ref(form));
        let mut own = Dict::new();
        let mut own_fonts = fonts.clone();
        own_fonts.insert(name(&editor, "Own"), Object::Ref(font));
        own.insert(name(&editor, "Font"), Object::Dict(own_fonts));
        let mut own_xobjects = xobjects.clone();
        own_xobjects.insert(name(&editor, "Im0"), Object::Ref(image));
        own_xobjects.insert(name(&editor, "Fm1"), Object::Ref(form));
        own.insert(name(&editor, "XObject"), Object::Dict(own_xobjects));
        xobjects.insert(name(&editor, "Fm1"), Object::Ref(empty));

        let mut encoding = Dict::new();
        encoding.insert(name(&editor, "Differences"), Object::Array(differences));
        let mut type3 = Dict::new();
        for (key, value) in [
            ("Type", Object::Name(name(&editor, "Font"))),
            ("Subtype", Object::Name(name(&editor, "Type3"))),
            ("FontMatrix", {
                let m = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0];
                Object::Array(m.iter().map(|v| Object::Real(*v)).collect())
            }),
            (
                "FontBBox",
                Object::Array([0, 0, 1000, 1000].iter().map(|v| Object::Int(*v)).collect()),
            ),
            ("CharProcs", Object::Dict(procs)),
            ("Encoding", Object::Dict(encoding)),
            ("FirstChar", Object::Int(65)),
            ("LastChar", Object::Int(73)),
            ("Widths", Object::Array(vec![Object::Int(1000); 9])),
            ("Resources", Object::Dict(own)),
        ] {
            type3.insert(name(&editor, key), value);
        }
        let type3_ref = editor.allocate();
        editor.put(type3_ref, Object::Dict(type3));

        let mut page_fonts = fonts;
        page_fonts.insert(name(&editor, "T3"), Object::Ref(type3_ref));
        let mut resources = Dict::new();
        resources.insert(name(&editor, "Font"), Object::Dict(page_fonts));
        resources.insert(name(&editor, "XObject"), Object::Dict(xobjects));
        let content = stream(&mut editor, Dict::new(), content.as_bytes());
        let page_ref = editor.page_refs()[0];
        let Some(Object::Dict(mut page)) = editor.get(page_ref) else {
            panic!("the page is a dictionary");
        };
        page.insert(Name::RESOURCES, Object::Dict(resources));
        page.insert(Name::CONTENTS, Object::Ref(content));
        editor.put(page_ref, Object::Dict(page));
        let bytes = editor.save(&tinker_pdf_cos::WriteOptions {
            mode: tinker_pdf_cos::WriteMode::Rewrite,
            ..tinker_pdf_cos::WriteOptions::default()
        });
        super::tests_support::held(&editor, &bytes);
        bytes
    }

    /// The decoded procedure `/CharProcs` names `glyph` by.
    fn procedure(doc: &CosDocument, glyph: &str) -> Vec<u8> {
        for (_, dict) in crate::subset::tests_support::font_dicts(doc) {
            let procs = doc.resolve_key(&dict, doc.intern(b"CharProcs"));
            if let Some(r) = procs
                .as_dict()
                .and_then(|p| p.get_ref(doc.intern(glyph.as_bytes())))
            {
                return doc.stream_decoded(r).expect("the procedure decodes");
            }
        }
        panic!("no procedure is named {glyph}");
    }

    /// `A`, whose procedure shows `SECRET`, at y 125 and again at y 200, and `B`,
    /// whose procedure shows `PUBLIC`, at y 50; a band over the middle `SECRET`
    /// from x 20, ten points clear of the glyph's own box (x 10..11).
    ///
    /// That use is removed — one glyph, gone from the extractor and the
    /// render — and the other use of the same glyph, and `B`, are not. The
    /// procedure, which both uses of `A` run, says the word no more: the other use
    /// draws it as outlines, where it stood, and `B`'s is byte for byte what it was.
    #[test]
    fn a_glyph_whose_procedure_shows_text_under_a_rectangle_is_removed_at_that_use() {
        let bytes = document("BT /T3 1 Tf 10 50 Td (B) Tj 0 75 Td (A) Tj 0 75 Td (A) Tj ET");
        assert_eq!(
            lines_of(bytes.clone()),
            vec![
                (50.0, "PUBLIC".to_string()),
                (125.0, "SECRET".to_string()),
                (200.0, "SECRET".to_string()),
            ],
            "the fixture draws what its comment says, where it says"
        );
        let over = area(20.0, 120.0, 80.0, 140.0);
        let before = render(bytes.clone());
        assert!(ink_in(&before, 300.0, over) > 20, "SECRET starts inked");

        let (after, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 1, "the one use of A under the band");
        assert_eq!(report.operations, 1);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);

        assert_eq!(
            lines_of(after.clone()),
            vec![(50.0, "PUBLIC".to_string())],
            "the other use of A is no text any more"
        );
        let rendered = render(after.clone());
        assert_eq!(ink_in(&rendered, 300.0, over), 0, "no ink under the band");
        let cut = area(9.0, 120.0, 60.0, 140.0);
        assert!(farthest_outside(&before, &rendered, 300.0, cut) < CLOSE);
        assert_eq!(
            differing_outside(&before, &rendered, 300.0, area(9.0, 60.0, 400.0, 300.0)),
            0,
            "PUBLIC renders exactly as it did"
        );
        let reopened = CosDocument::open(after).expect("it reopens");
        let secret = String::from_utf8(procedure(&reopened, "secret")).expect("it is ASCII");
        assert!(
            secret.starts_with("1000 0 d0") && secret.contains(" c\n") && !secret.contains("Tj"),
            "{secret}"
        );
        assert_eq!(procedure(&reopened, "public"), PROCEDURES[1].1);
    }

    /// `C`'s procedure draws a twelve-point square as an inline image, the
    /// way a bitmap face draws every glyph. Two uses in one `TJ`, the second
    /// moved a hundred points along by the array's number, so it is a pen
    /// position along the run rather than a line start; the band takes the
    /// corner of the second square, not the glyph's own box (x 110..111).
    /// That use goes, and the first square — the same procedure — stays.
    #[test]
    fn a_glyph_whose_procedure_draws_an_image_under_a_rectangle_is_removed_at_that_use() {
        let bytes = document("BT /T3 1 Tf 10 50 Td [(C) -99000 (C)] TJ ET");
        let over = area(116.0, 55.0, 130.0, 70.0);
        let second = area(109.0, 49.0, 123.0, 63.0);
        let before = render(bytes.clone());
        assert!(ink_in(&before, 300.0, over) > 20, "the square starts inked");
        assert!(
            ink_in(&before, 300.0, area(9.0, 49.0, 23.0, 63.0)) > 100,
            "and so does the first"
        );

        let (after, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 1);
        assert_eq!(report.images, 0, "nothing was scrubbed: a use was removed");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let rendered = render(after);
        assert_eq!(ink_in(&rendered, 300.0, second), 0);
        assert_eq!(
            differing_outside(&before, &rendered, 300.0, second),
            0,
            "the first square renders exactly as it did"
        );
    }

    /// Forty uses of `D`, each of whose measurements runs two streams — the
    /// procedure and the form it draws — and a band nowhere near any of
    /// them. Nothing is removed: the budget is each use's, so a page of an
    /// ordinary two-level face does not run a shared one out a few dozen
    /// glyphs in and remove every use after.
    #[test]
    fn every_use_of_a_glyph_has_a_budget_of_its_own() {
        let uses = "D".repeat(40);
        let bytes = document(&format!("BT /T3 1 Tf 10 50 Td ({uses}) Tj ET"));
        let (_, report) = redact(open(bytes), &[band(area(300.0, 0.0, 400.0, 10.0))]);
        assert_eq!(report, RedactionReport::default());
    }

    /// `D`'s procedure draws a form, and the form shows `SECRET`: measured
    /// through the form, under the transform the procedure draws it with. The other use
    /// of `D` draws a copy of the form, in which the word is outlines.
    #[test]
    fn a_glyph_whose_procedure_draws_a_form_is_measured_through_the_form() {
        let bytes = document("BT /T3 1 Tf 10 50 Td (D) Tj 0 150 Td (D) Tj ET");
        assert_eq!(
            lines_of(bytes.clone()),
            vec![(50.0, "SECRET".to_string()), (200.0, "SECRET".to_string())]
        );
        let over = area(20.0, 45.0, 80.0, 65.0);
        let before = render(bytes.clone());
        let (after, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 1);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(lines_of(after.clone()), Vec::new());
        let rendered = render(after);
        assert_eq!(ink_in(&rendered, 300.0, over), 0);
        let cut = area(9.0, 45.0, 60.0, 65.0);
        assert!(farthest_outside(&before, &rendered, 300.0, cut) < CLOSE);
    }

    /// `E`'s procedure shows `E` twice, so measuring it never bottoms out.
    /// It ends — the budget is spent — and the use is removed, which is the
    /// direction a measurement that could not finish errs in, and named,
    /// because a caller cannot tell that removal from a covered one by
    /// `glyphs`. A face that draws itself is not one a reader is looking at, and
    /// what is left of it, which no text shows, draws nothing.
    #[test]
    fn a_glyph_procedure_that_shows_its_own_glyph_ends_and_errs_toward_removal() {
        let bytes = document("BT /T3 1 Tf 10 50 Td (E) Tj 100 0 Td (B) Tj ET");
        let far = area(300.0, 0.0, 400.0, 10.0);
        let (after, report) = redact(open(bytes), &[band(far)]);
        assert_eq!(report.glyphs, 1, "E, and not B");
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::UnboundedProcedure {
                font: b"T3".to_vec(),
                uses: 1,
            }]
        );
        assert_eq!(
            lines_of(after.clone()),
            vec![(50.0, "PUBLIC".to_string())],
            "B's PUBLIC is still read"
        );
        let reopened = CosDocument::open(after).expect("it reopens");
        assert_eq!(procedure(&reopened, "itself"), b"0 0 d0");
    }

    /// `F`'s procedure shows text in `/Nowhere`, which no scope has: its run
    /// cannot be measured, so it is named — under the name the procedure
    /// gave — and the glyph is left, as every unmeasurable run is. The
    /// renderer draws nothing for it either.
    #[test]
    fn a_procedure_showing_text_in_a_font_no_scope_has_is_reported_and_left() {
        let bytes = document("BT /T3 1 Tf 10 50 Td (F) Tj ET");
        let (_, report) = redact(open(bytes), &[band(area(20.0, 45.0, 80.0, 65.0))]);
        assert_eq!(report.glyphs, 0);
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::UnknownFont {
                font: b"Nowhere".to_vec(),
                bytes: 6,
            }]
        );
    }

    /// 9.6.5 puts a procedure's resources in the font's own `/Resources`,
    /// and this engine runs a procedure in the enclosing scope instead. A
    /// reader either way draws the glyph, so a procedure is measured in
    /// both: `G`'s `/Im0` and `H`'s `/Own` are only in the font's, and `I`'s
    /// `/Fm1` is an empty form in the page's and `SECRET` in the font's.
    /// Each use under its band goes, and nothing is reported, because
    /// nothing was left unmeasured.
    #[test]
    fn a_procedure_is_measured_in_the_fonts_own_resources_too() {
        for (glyph, over, what) in [
            (
                "G",
                area(30.0, 70.0, 40.0, 80.0),
                "an image only the font names",
            ),
            (
                "H",
                area(20.0, 45.0, 80.0, 65.0),
                "text in a font only the font names",
            ),
            (
                "I",
                area(20.0, 45.0, 80.0, 65.0),
                "a form the font binds differently",
            ),
        ] {
            let bytes = document(&format!("BT /T3 1 Tf 10 50 Td ({glyph}) Tj ET"));
            let (_, report) = redact(open(bytes), &[band(over)]);
            assert_eq!(report.glyphs, 1, "{what}");
            assert!(report.warnings.is_empty(), "{what}: {:?}", report.warnings);
        }
    }

    /// A procedure is emptied once a redaction removed its last use. `A` is shown
    /// once, under the band, and `B` once beside it: `A`'s procedure is the empty one
    /// and no longer says `SECRET`, `B`'s still says `PUBLIC`, and the page reads as
    /// the redaction left it. [`crate::write::save`] with its defaults empties those
    /// that nothing showed before.
    #[test]
    fn a_procedure_whose_last_use_was_redacted_is_emptied() {
        let bytes = document("BT /T3 1 Tf 10 50 Td (B) Tj 0 75 Td (A) Tj ET");
        let mut editor = DocumentEditor::new(open(bytes));
        let report = apply(&mut editor, 0, &[band(area(20.0, 120.0, 80.0, 140.0))])
            .expect("the page exists");
        assert_eq!(report.glyphs, 1);
        let redacted = CosDocument::open(saved_whole(&editor)).expect("it reopens");
        assert_eq!(procedure(&redacted, "secret"), b"0 0 d0");
        assert_eq!(procedure(&redacted, "itself"), PROCEDURES[4].1);
        let saved = crate::write::save(&mut editor, &crate::SaveOptions::default());
        super::tests_support::held(&editor, &saved.bytes);
        let subset = saved.fonts.report().expect("the pass ran");
        assert_eq!(
            subset.type3.iter().map(|t| t.kept).collect::<Vec<_>>(),
            vec![1],
            "of the six procedures, B's alone is still run"
        );

        let reopened = CosDocument::open(saved.bytes.clone()).expect("it reopens");
        for glyph in ["secret", "itself"] {
            assert_eq!(procedure(&reopened, glyph).trim_ascii_end(), b"0 0 d0");
        }
        assert_eq!(procedure(&reopened, "public"), PROCEDURES[1].1);
        assert_eq!(lines_of(saved.bytes), vec![(50.0, "PUBLIC".to_string())]);
    }

    /// The procedure's measurement composes with every transform above it: a
    /// use of `A` inside a form placed twice is measured where each placement
    /// draws it — the walk's placements, with a procedure under each.
    #[test]
    fn a_glyph_in_a_form_drawn_twice_is_measured_at_each_placement() {
        let mut editor = DocumentEditor::new(open(document("")));
        let page_ref = editor.page_refs()[0];
        let Some(Object::Dict(mut page)) = editor.get(page_ref) else {
            panic!("the page is a dictionary");
        };
        let resources = Resolve::resolve_key(&editor, &page, Name::RESOURCES)
            .as_dict()
            .cloned()
            .expect("resources");
        let mut form = Dict::new();
        form.insert(
            editor.intern(b"Subtype"),
            Object::Name(editor.intern(b"Form")),
        );
        form.insert(
            editor.intern(b"BBox"),
            Object::Array([0, 0, 400, 100].iter().map(|v| Object::Int(*v)).collect()),
        );
        form.insert(Name::RESOURCES, Object::Dict(resources.clone()));
        let form_ref = stream(&mut editor, form, b"BT /T3 1 Tf 10 50 Td (A) Tj ET");
        let mut xobjects = Resolve::resolve_key(&editor, &resources, editor.intern(b"XObject"))
            .as_dict()
            .cloned()
            .expect("an /XObject");
        xobjects.insert(editor.intern(b"Twice"), Object::Ref(form_ref));
        let mut resources = resources;
        resources.insert(editor.intern(b"XObject"), Object::Dict(xobjects));
        page.insert(Name::RESOURCES, Object::Dict(resources));
        let content = stream(
            &mut editor,
            Dict::new(),
            b"/Twice Do q 1 0 0 1 0 150 cm /Twice Do Q",
        );
        page.insert(Name::CONTENTS, Object::Ref(content));
        editor.put(page_ref, Object::Dict(page));
        let bytes = editor.save(&tinker_pdf_cos::WriteOptions {
            mode: tinker_pdf_cos::WriteMode::Rewrite,
            ..tinker_pdf_cos::WriteOptions::default()
        });
        super::tests_support::held(&editor, &bytes);
        assert_eq!(
            lines_of(bytes.clone()),
            vec![(50.0, "SECRET".to_string()), (200.0, "SECRET".to_string())]
        );

        let over = area(20.0, 195.0, 80.0, 215.0);
        let before = render(bytes.clone());
        let (after, report) = redact(open(bytes), &[band(over)]);
        assert_eq!(report.glyphs, 1, "the upper placement's A");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(lines_of(after.clone()), Vec::new(), "the lower is outlines");
        let rendered = render(after);
        assert_eq!(ink_in(&rendered, 300.0, over), 0);
        let cut = area(9.0, 195.0, 60.0, 215.0);
        assert!(farthest_outside(&before, &rendered, 300.0, cut) < CLOSE);
    }
}

/// A form the redacted page shares with something else, cut at **every**
/// placement on the redacted page.
///
/// Every fixture is two pages over one form, `/Fm0`, drawing `PUBLIC SECRET`
/// in the vendored Liberation Serif at y 50 (the form of
/// [`tests_support::public_secret_drawn_by`]). Page one draws it at y 50 and
/// at y 200, and the two rectangles take `SECRET` from the lower placement
/// and `PUBLIC` from the upper, so no placement on page one is uncut. Page
/// two draws the form some other way, or only names it.
#[cfg(test)]
mod forms_elsewhere {
    use super::tests_support::*;
    use super::*;

    fn band(x0: f64, y0: f64, x1: f64, y1: f64) -> Redaction {
        Redaction {
            area: Rect { x0, y0, x1, y1 },
            mark: false,
        }
    }

    /// `SECRET` from the lower placement, `PUBLIC` from the upper.
    fn bands() -> [Redaction; 2] {
        [band(56.0, 45.0, 400.0, 70.0), band(0.0, 195.0, 52.0, 220.0)]
    }

    const PAGE_ONE: &[u8] = b"q 1 0 0 1 0 0 cm /Fm0 Do Q q 1 0 0 1 0 150 cm /Fm0 Do Q";

    /// Two pages: `/Fm0`, then `/Fm1` drawing `/Fm0` (registered after it, so
    /// its resources name it), page one as above, and page two drawing
    /// `page_two`.
    fn two_pages(page_two: &[u8]) -> Vec<u8> {
        let mut builder = tinker_pdf_cos::DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(
            b"F0",
            b"LiberationSerif",
            &crate::subset::tests_support::face()
        ));
        for (name, content) in [
            (
                b"Fm0".as_slice(),
                b"BT /F0 12 Tf 10 50 Td (PUBLIC SECRET) Tj ET".as_slice(),
            ),
            (b"Fm1", b"/Fm0 Do"),
        ] {
            assert!(builder.add_form(
                name,
                &tinker_pdf_cos::FormXObject {
                    bbox: [0.0, 0.0, 400.0, 300.0],
                    matrix: None,
                    group: None,
                    content,
                }
            ));
        }
        builder.add_page(400.0, 300.0, |p| p.raw(PAGE_ONE));
        builder.add_page(400.0, 300.0, |p| p.raw(page_two));
        super::tests_support::built(builder)
    }

    /// Page `index`, rendered with its annotations.
    fn render_page(bytes: Vec<u8>, index: u32) -> crate::Bitmap {
        crate::Document::open(bytes)
            .expect("it reopens")
            .page(index)
            .expect("the page")
            .render(&crate::RenderOptions::default())
    }

    /// Page one lost exactly what its rectangles covered, at each placement.
    fn page_one_is_cut_exactly(bytes: &[u8], report: &RedactionReport) {
        assert_eq!(report.glyphs, 12, "SECRET below and PUBLIC above");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(
            lines_of(bytes.to_vec()),
            vec![(50.0, "PUBLIC".to_string()), (200.0, "SECRET".to_string())]
        );
        let rendered = render_page(bytes.to_vec(), 0);
        for redaction in bands() {
            assert_eq!(ink_in(&rendered, 300.0, redaction.area), 0);
        }
    }

    #[track_caller]
    fn saved(editor: &DocumentEditor) -> Vec<u8> {
        let bytes = editor.save(&tinker_pdf_cos::WriteOptions {
            mode: tinker_pdf_cos::WriteMode::Rewrite,
            ..tinker_pdf_cos::WriteOptions::default()
        });
        super::tests_support::held(editor, &bytes);
        bytes
    }

    /// Page two draws `/Fm0` itself, and still draws all of it once page one is
    /// redacted. The form's own object is left as it was, for page two, and each
    /// of page one's placements draws a copy of its own.
    #[test]
    fn a_form_another_page_draws_is_left_whole_when_every_placement_here_is_cut() {
        let bytes = two_pages(b"/Fm0 Do");
        let before = render_page(bytes.clone(), 1);
        let (after, report) = redact(open(bytes), &bands());
        page_one_is_cut_exactly(&after, &report);

        assert_eq!(
            lines_on(after.clone(), 1),
            vec![(50.0, "PUBLIC SECRET".to_string())],
            "page two was not redacted and lost nothing"
        );
        assert_eq!(
            differing_outside(
                &before,
                &render_page(after.clone(), 1),
                300.0,
                Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 0.0,
                    y1: 0.0
                }
            ),
            0,
            "page two renders exactly as it did"
        );
        let reopened = CosDocument::open(after).expect("it reopens");
        assert_eq!(
            forms_in(&reopened),
            4,
            "Fm0 and Fm1 as they were, and a copy for each placement on page one"
        );
    }

    /// Page two draws `/Fm0` only through `/Fm1`: drawn at a depth is drawn.
    #[test]
    fn a_form_another_page_draws_through_a_form_of_its_own_is_left_whole() {
        let (after, report) = redact(open(two_pages(b"/Fm1 Do")), &bands());
        page_one_is_cut_exactly(&after, &report);
        assert_eq!(
            lines_on(after, 1),
            vec![(50.0, "PUBLIC SECRET".to_string())]
        );
    }

    /// Page two draws `/Fm0` as an annotation's appearance, not from its
    /// content: 12.5.5 draws it there all the same.
    #[test]
    fn a_form_an_annotation_on_another_page_shows_is_left_whole() {
        let bytes = two_pages(b"");
        let mut editor = DocumentEditor::new(open(bytes));
        let page_two = editor.page_refs()[1];
        let Some(Object::Dict(page)) = editor.get(page_two) else {
            panic!("page two is a dictionary");
        };
        let resources = inherited_resources(&editor, &page);
        let (form, _) = resolve_xobject(&editor, &resources, b"Fm0").expect("Fm0 is in scope");
        let mut ap = Dict::new();
        ap.insert(editor.intern(b"N"), Object::Ref(form));
        let mut annotation = Dict::new();
        annotation.insert(
            editor.intern(b"Subtype"),
            Object::Name(editor.intern(b"Stamp")),
        );
        annotation.insert(
            editor.intern(b"Rect"),
            Object::Array([0, 0, 400, 300].iter().map(|v| Object::Int(*v)).collect()),
        );
        annotation.insert(editor.intern(b"AP"), Object::Dict(ap));
        let mut page = page;
        page.insert(
            editor.intern(b"Annots"),
            Object::Array(vec![Object::Dict(annotation)]),
        );
        editor.put(page_two, Object::Dict(page));
        let bytes = saved(&editor);
        let before = render_page(bytes.clone(), 1);
        assert!(
            ink_in(
                &before,
                300.0,
                Rect {
                    x0: 57.0,
                    y0: 51.0,
                    x1: 99.0,
                    y1: 58.0
                }
            ) > 20,
            "page two's stamp draws SECRET"
        );

        let (after, report) = redact(open(bytes), &bands());
        page_one_is_cut_exactly(&after, &report);
        assert_eq!(
            differing_outside(
                &before,
                &render_page(after, 1),
                300.0,
                Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 0.0,
                    y1: 0.0
                }
            ),
            0,
            "page two's stamp renders exactly as it did"
        );
    }

    /// Page two draws `/Fm0` from a Type 3 glyph's procedure, which runs it
    /// in page two's scope: a glyph shown is a form drawn.
    #[test]
    fn a_form_a_glyph_procedure_on_another_page_draws_is_left_whole() {
        let bytes = two_pages(b"");
        let mut editor = DocumentEditor::new(open(bytes));
        let page_two = editor.page_refs()[1];
        let Some(Object::Dict(mut page)) = editor.get(page_two) else {
            panic!("page two is a dictionary");
        };
        let procedure = editor.allocate();
        editor.put_stream(
            procedure,
            StreamData {
                dict: Dict::new(),
                data: b"1000 0 d0 1000 0 0 1000 0 0 cm /Fm0 Do".to_vec(),
            },
        );
        let mut face = Dict::new();
        let mut procs = Dict::new();
        procs.insert(editor.intern(b"a"), Object::Ref(procedure));
        let mut encoding = Dict::new();
        encoding.insert(
            editor.intern(b"Differences"),
            Object::Array(vec![Object::Int(65), Object::Name(editor.intern(b"a"))]),
        );
        for (key, value) in [
            (b"Type".as_slice(), Object::Name(editor.intern(b"Font"))),
            (b"Subtype", Object::Name(editor.intern(b"Type3"))),
            (
                b"FontMatrix",
                Object::Array(
                    [0.001, 0.0, 0.0, 0.001, 0.0, 0.0]
                        .iter()
                        .map(|v| Object::Real(*v))
                        .collect(),
                ),
            ),
            (
                b"FontBBox",
                Object::Array([0, 0, 1000, 1000].iter().map(|v| Object::Int(*v)).collect()),
            ),
            (b"CharProcs", Object::Dict(procs)),
            (b"Encoding", Object::Dict(encoding)),
            (b"FirstChar", Object::Int(65)),
            (b"LastChar", Object::Int(65)),
            (b"Widths", Object::Array(vec![Object::Int(1000)])),
        ] {
            face.insert(editor.intern(key), value);
        }
        let face_ref = editor.allocate();
        editor.put(face_ref, Object::Dict(face));

        let mut resources = inherited_resources(&editor, &page);
        let mut fonts = Resolve::resolve_key(&editor, &resources, editor.intern(b"Font"))
            .as_dict()
            .cloned()
            .unwrap_or_default();
        fonts.insert(editor.intern(b"T3"), Object::Ref(face_ref));
        resources.insert(editor.intern(b"Font"), Object::Dict(fonts));
        page.insert(Name::RESOURCES, Object::Dict(resources));
        let content = editor.allocate();
        editor.put_stream(
            content,
            StreamData {
                dict: Dict::new(),
                data: b"BT /T3 1 Tf 0 0 Td (A) Tj ET".to_vec(),
            },
        );
        page.insert(Name::CONTENTS, Object::Ref(content));
        editor.put(page_two, Object::Dict(page));
        let bytes = saved(&editor);
        assert_eq!(
            lines_on(bytes.clone(), 1),
            vec![(50.0, "PUBLIC SECRET".to_string())],
            "page two's one glyph draws the form"
        );

        let (after, report) = redact(open(bytes), &bands());
        page_one_is_cut_exactly(&after, &report);
        assert_eq!(
            lines_on(after, 1),
            vec![(50.0, "PUBLIC SECRET".to_string())]
        );
    }

    /// [`two_pages`] and a third. Pages two and three draw one form that brings
    /// no resources, and what it draws under one name is an empty form on page
    /// two and `/Fm0` on page three (8.10.1).
    fn drawn_through_one_without_resources() -> Vec<u8> {
        let mut editor = DocumentEditor::new(open(two_pages(b"")));
        let [page_one, page_two] = editor.page_refs()[..] else {
            panic!("two pages");
        };
        let Some(Object::Dict(page)) = editor.get(page_one) else {
            panic!("page one is a dictionary");
        };
        let resources = inherited_resources(&editor, &page);
        let (secret, _) = resolve_xobject(&editor, &resources, b"Fm0").expect("Fm0 is in scope");
        let mut dict = Dict::new();
        dict.insert(Name::SUBTYPE, Object::Name(editor.intern(b"Form")));
        dict.insert(
            editor.intern(b"BBox"),
            Object::Array([0, 0, 400, 300].iter().map(|v| Object::Int(*v)).collect()),
        );
        let mut add = |content: &[u8]| {
            let form = editor.allocate();
            let (dict, data) = (dict.clone(), content.to_vec());
            editor.put_stream(form, StreamData { dict, data });
            form
        };
        let (shared, empty) = (add(b"/X Do"), add(b""));
        editor.insert_page(2, 400.0, 300.0).expect("page three");
        for (at, drawn) in [(page_two, empty), (editor.page_refs()[2], secret)] {
            let Some(Object::Dict(mut page)) = editor.get(at) else {
                panic!("a page is a dictionary");
            };
            let mut forms = Dict::new();
            forms.insert(editor.intern(b"Fs"), Object::Ref(shared));
            forms.insert(editor.intern(b"X"), Object::Ref(drawn));
            let mut resources = Dict::new();
            resources.insert(Name::XOBJECT, Object::Dict(forms));
            page.insert(Name::RESOURCES, Object::Dict(resources));
            let content = editor.allocate();
            editor.put_stream(
                content,
                StreamData {
                    dict: Dict::new(),
                    data: b"/Fs Do".to_vec(),
                },
            );
            page.insert(Name::CONTENTS, Object::Ref(content));
            editor.put(at, Object::Dict(page));
        }
        saved(&editor)
    }

    /// Read in the scope of one page alone, that form draws nothing, and page
    /// three's `/Fm0` is missed.
    #[test]
    fn a_form_another_page_draws_through_one_without_resources_is_left_whole() {
        let bytes = drawn_through_one_without_resources();
        let drawn = vec![(50.0, "PUBLIC SECRET".to_string())];
        assert_eq!(lines_on(bytes.clone(), 2), drawn);

        let (after, report) = redact(open(bytes), &bands());
        page_one_is_cut_exactly(&after, &report);
        assert_eq!(lines_on(after, 2), drawn, "page three lost nothing");
    }

    /// Where there was more to read than is read, whether another page draws the
    /// form is not known: it is cut in place, so that nothing covered stays in a
    /// stream nothing draws, and the cut is named for the drawer it may reach.
    #[test]
    fn a_form_whose_drawers_were_not_all_read_is_cut_in_place_and_named() {
        let bytes = drawn_through_one_without_resources();
        let mut editor = DocumentEditor::new(open(bytes));
        let nothing_twice = |editor: &DocumentEditor| Drawers::read_at_most(editor, 0);
        let options = RedactionOptions::default();
        let asked = Asked {
            areas: &bands(),
            ..Asked::default()
        };
        let report = apply_reading(&mut editor, 0, &asked, &options, nothing_twice);
        let report = report.expect("page one");
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::RepeatedForm {
                form: b"Fm0".to_vec(),
                placements: 2,
            }]
        );
        let after = saved(&editor);
        assert_eq!(
            lines_of(after.clone()),
            vec![(50.0, "PUBLIC".to_string()), (200.0, "SECRET".to_string())]
        );
        let first = vec![(50.0, "PUBLIC".to_string())];
        assert_eq!(lines_on(after, 2), first, "the first placement's cut");
    }

    /// Page two paints with a pattern whose cell draws `/Fm0` (8.7.3.1).
    #[test]
    fn a_form_a_pattern_on_another_page_paints_is_left_whole() {
        let mut editor =
            DocumentEditor::new(open(two_pages(b"/Pattern cs /P scn 0 0 400 300 re f")));
        let page_two = editor.page_refs()[1];
        let Some(Object::Dict(mut page)) = editor.get(page_two) else {
            panic!("page two is a dictionary");
        };
        let mut resources = inherited_resources(&editor, &page);
        let (form, _) = resolve_xobject(&editor, &resources, b"Fm0").expect("Fm0 is in scope");
        let numbers =
            |values: &[i64]| Object::Array(values.iter().map(|v| Object::Int(*v)).collect());
        let named = |category: Name, name: &[u8], object: ObjRef| {
            let mut table = Dict::new();
            table.insert(editor.intern(name), Object::Ref(object));
            let mut resources = Dict::new();
            resources.insert(category, Object::Dict(table));
            resources
        };
        let mut dict = Dict::new();
        for (key, value) in [
            (b"PatternType".as_slice(), Object::Int(1)),
            (b"PaintType", Object::Int(1)),
            (b"TilingType", Object::Int(1)),
            (b"BBox", numbers(&[0, 0, 400, 300])),
            (b"XStep", Object::Int(400)),
            (b"YStep", Object::Int(300)),
            (
                b"Resources",
                Object::Dict(named(Name::XOBJECT, b"Fm0", form)),
            ),
        ] {
            dict.insert(editor.intern(key), value);
        }
        let cell = editor.allocate();
        let data = b"/Fm0 Do".to_vec();
        editor.put_stream(cell, StreamData { dict, data });
        let mut patterns = Dict::new();
        patterns.insert(editor.intern(b"P"), Object::Ref(cell));
        resources.insert(Name::PATTERN, Object::Dict(patterns));
        page.insert(Name::RESOURCES, Object::Dict(resources));
        editor.put(page_two, Object::Dict(page));
        let bytes = saved(&editor);
        let before = render_page(bytes.clone(), 1);
        let secret = Rect {
            x0: 57.0,
            y0: 51.0,
            x1: 99.0,
            y1: 58.0,
        };
        assert!(ink_in(&before, 300.0, secret) > 20, "the cell draws SECRET");

        let (after, report) = redact(open(bytes), &bands());
        page_one_is_cut_exactly(&after, &report);
        let nowhere = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 0.0,
            y1: 0.0,
        };
        assert_eq!(
            differing_outside(&before, &render_page(after, 1), 300.0, nowhere),
            0,
            "page two's pattern renders exactly as it did"
        );
    }

    /// [`two_pages`] with page one drawing `/Fs` instead, a form that draws
    /// `/Fm0` and then itself — so `/Fs` and everything it draws go the old
    /// way, each with a single placement.
    fn drawn_by_a_form_that_draws_itself(page_two: &[u8]) -> Vec<u8> {
        let mut editor = DocumentEditor::new(open(two_pages(page_two)));
        let page_one = editor.page_refs()[0];
        let Some(Object::Dict(mut page)) = editor.get(page_one) else {
            panic!("page one is a dictionary");
        };
        let mut resources = inherited_resources(&editor, &page);
        let (fm0, _) = resolve_xobject(&editor, &resources, b"Fm0").expect("Fm0 is in scope");
        let fs = editor.allocate();
        let mut xobjects = Dict::new();
        xobjects.insert(editor.intern(b"Fm0"), Object::Ref(fm0));
        xobjects.insert(editor.intern(b"Fs"), Object::Ref(fs));
        let mut own = Dict::new();
        own.insert(editor.intern(b"XObject"), Object::Dict(xobjects.clone()));
        let mut dict = Dict::new();
        dict.insert(
            editor.intern(b"Subtype"),
            Object::Name(editor.intern(b"Form")),
        );
        dict.insert(
            editor.intern(b"BBox"),
            Object::Array([0, 0, 400, 300].iter().map(|v| Object::Int(*v)).collect()),
        );
        dict.insert(Name::RESOURCES, Object::Dict(own));
        editor.put_stream(
            fs,
            StreamData {
                dict,
                data: b"/Fm0 Do /Fs Do".to_vec(),
            },
        );
        resources.insert(editor.intern(b"XObject"), Object::Dict(xobjects));
        page.insert(Name::RESOURCES, Object::Dict(resources));
        let content = editor.allocate();
        editor.put_stream(
            content,
            StreamData {
                dict: Dict::new(),
                data: b"/Fs Do".to_vec(),
            },
        );
        page.insert(Name::CONTENTS, Object::Ref(content));
        editor.put(page_one, Object::Dict(page));
        saved(&editor)
    }

    /// A form whose placements are cut together is written in a copy where another page
    /// draws it: page two draws `/Fm0`, which page one draws through a
    /// form that draws itself, and that one draws the copy. When page two draws nothing,
    /// the cut is made in place. Either is exact, and nothing is named.
    #[test]
    fn a_form_cut_together_that_another_page_draws_is_cut_in_a_copy() {
        let bytes = drawn_by_a_form_that_draws_itself(b"/Fm0 Do");
        assert_eq!(
            lines_on(bytes.clone(), 1),
            vec![(50.0, "PUBLIC SECRET".to_string())]
        );
        let secret = band(56.0, 45.0, 400.0, 70.0);
        let (after, report) = redact(open(bytes), &[secret]);
        assert_eq!(report.glyphs, 6, "SECRET");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(
            lines_on(after.clone(), 0),
            vec![(50.0, "PUBLIC".to_string())]
        );
        let whole = vec![(50.0, "PUBLIC SECRET".to_string())];
        assert_eq!(lines_on(after, 1), whole, "page two lost nothing");

        let (after, report) = redact(open(drawn_by_a_form_that_draws_itself(b"")), &[secret]);
        assert_eq!(report.glyphs, 6, "SECRET");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!(
            !all_streams(&open(after)).contains("SECRET"),
            "in no stream"
        );
    }

    /// A form first met deep in another page's forms and then shallow is
    /// read the second time. Page two draws a chain of sixteen forms whose
    /// last draws `/Fm1`, one level past where the read stops, and then
    /// draws `/Fm1` itself, which draws `/Fm0`. Remembered from the deep visit,
    /// which does not read it, `/Fm1` would not be read at the shallow one, and
    /// `/Fm0` would count as drawn by nothing else.
    #[test]
    fn a_form_met_deep_and_then_shallow_on_another_page_is_read() {
        let mut builder = tinker_pdf_cos::DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(
            b"F0",
            b"LiberationSerif",
            &crate::subset::tests_support::face()
        ));
        let mut forms: Vec<(Vec<u8>, Vec<u8>)> = vec![
            (
                b"Fm0".to_vec(),
                b"BT /F0 12 Tf 10 50 Td (PUBLIC SECRET) Tj ET".to_vec(),
            ),
            (b"Fm1".to_vec(), b"/Fm0 Do".to_vec()),
        ];
        for level in (1..=16).rev() {
            let next = if level == 16 {
                "Fm1".to_string()
            } else {
                format!("C{}", level + 1)
            };
            forms.push((
                format!("C{level}").into_bytes(),
                format!("/{next} Do").into_bytes(),
            ));
        }
        for (name, content) in &forms {
            assert!(builder.add_form(
                name,
                &tinker_pdf_cos::FormXObject {
                    bbox: [0.0, 0.0, 400.0, 300.0],
                    matrix: None,
                    group: None,
                    content,
                }
            ));
        }
        builder.add_page(400.0, 300.0, |p| p.raw(PAGE_ONE));
        builder.add_page(400.0, 300.0, |p| p.raw(b"/C1 Do /Fm1 Do"));
        let bytes = super::tests_support::built(builder);
        assert!(
            lines_on(bytes.clone(), 1)
                .iter()
                .any(|(_, text)| text.contains("SECRET")),
            "page two draws SECRET"
        );

        let (after, report) = redact(open(bytes), &bands());
        page_one_is_cut_exactly(&after, &report);
        assert!(
            lines_on(after, 1)
                .iter()
                .any(|(_, text)| text.contains("PUBLIC SECRET")),
            "page two still draws all of /Fm0"
        );
    }

    /// Page two's resources **name** `/Fm0` and its content never draws it.
    /// Named is not drawn: the form's own object takes page one's first
    /// outcome, as it does when nothing else names it, so the uncut text is
    /// in no stream — leaving it whole for a page that never draws it would
    /// have left it in the file with nothing drawing it.
    #[test]
    fn a_form_another_page_only_names_is_still_cut_in_place() {
        let bytes = two_pages(b"");
        let doc = open(bytes.clone());
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        let page_two = editor.page_refs()[1];
        let Some(Object::Dict(page)) = editor.get(page_two) else {
            panic!("page two is a dictionary");
        };
        let resources = inherited_resources(&editor, &page);
        assert!(
            resolve_xobject(&editor, &resources, b"Fm0").is_some(),
            "the fixture: page two's resources name the form"
        );

        let report = apply(&mut editor, 0, &bands()).expect("page one");
        let after = saved(&editor);
        page_one_is_cut_exactly(&after, &report);
        let reopened = CosDocument::open(after).expect("it reopens");
        let streams = all_streams(&reopened);
        assert!(
            !streams.contains("PUBLIC SECRET"),
            "no stream holds the uncut text: {streams}"
        );
        assert_eq!(forms_in(&reopened), 3, "Fm0, Fm1 and one copy");
    }
}

/// [`MAX_XOBJECT_USES`], at the line and one past it.
#[cfg(test)]
mod xobject_cap {
    use super::tests_support::*;
    use super::*;

    /// A page whose content draws `/Im0` — two by two gray samples spelling
    /// `SECR` — `placements` times: every placement but the last at
    /// (300, 300), clear of the rectangle, and the last at the origin, under
    /// it.
    fn many(placements: usize) -> Vec<u8> {
        let mut content = "q 10 0 0 10 300 300 cm /Im0 Do Q\n".repeat(placements - 1);
        content.push_str("q 10 0 0 10 0 0 cm /Im0 Do Q\n");
        page(&content)
    }

    /// One page drawing `content`, with `/Im0` the image [`many`] draws and
    /// `/GS1` a graphics state that sets a constant alpha and no soft mask.
    fn page(content: &str) -> Vec<u8> {
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 400]\n\
             /Resources << /XObject << /Im0 5 0 R >> /ExtGState << /GS1 << /CA 0.5 >> >> >>\n\
             /Contents 4 0 R >>\nendobj\n",
        );
        out.push_str(&stream_object(4, content));
        out.push_str(
            "5 0 obj\n<< /Type /XObject /Subtype /Image /Width 2 /Height 2\n\
             /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 4 >>\n\
             stream\nSECR\nendstream\nendobj\n",
        );
        out.push_str("trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    fn under() -> Redaction {
        Redaction {
            area: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 20.0,
                y1: 20.0,
            },
            mark: false,
        }
    }

    /// Exactly as many `Do`s as the walk follows: the last is followed, and
    /// the image it draws under the rectangle is scrubbed.
    #[test]
    fn as_many_xobjects_as_the_walk_follows_are_all_followed() {
        let (bytes, report) = redact(open(many(MAX_XOBJECT_USES)), &[under()]);
        assert_eq!(report.images, 1);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!(!all_streams(&open(bytes)).contains("SECR"));
    }

    /// One more, and the one past the cap is the one under the rectangle. It
    /// is not followed and the image is not scrubbed — and the report says so.
    #[test]
    fn a_stream_of_more_xobjects_than_the_walk_follows_is_reported() {
        let (bytes, report) = redact(open(many(MAX_XOBJECT_USES + 1)), &[under()]);
        assert_eq!(report.images, 0, "the last Do was not followed");
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::TooManyXObjects { skipped: 1 }]
        );
        assert!(
            all_streams(&open(bytes)).contains("SECR"),
            "which is what the warning is for"
        );
    }

    /// A `gs` whose state sets no soft mask draws nothing and is not a use.
    /// As many of them as the walk follows `Do`s, each at a transform of its
    /// own — an alpha set per object — and then the image under the
    /// rectangle: it is followed and scrubbed, and nothing is reported.
    /// Recorded as uses, the states spent the bound and the image was the
    /// one past it: `images: 0`, `TooManyXObjects { skipped: 1 }`, its
    /// samples still in the file, where before soft masks were measured at
    /// all it was removed.
    #[test]
    fn a_state_that_sets_no_mask_does_not_spend_the_bound() {
        let mut content: String = (0..MAX_XOBJECT_USES)
            .map(|i| format!("q 1 0 0 1 {i} 0 cm /GS1 gs Q\n"))
            .collect();
        content.push_str("q 10 0 0 10 0 0 cm /Im0 Do Q\n");
        let (bytes, report) = redact(open(page(&content)), &[under()]);
        assert_eq!(report.images, 1, "{:?}", report.warnings);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!(!all_streams(&open(bytes)).contains("SECR"));
    }

    /// What one pass remembers of the states it met is bounded by what it
    /// records: three times the bound of mask states at distinct transforms
    /// records the bound and counts the rest unfollowed, and remembers no
    /// more placements than it recorded: an entry for every one, recorded or
    /// not, would be a set as long as the stream. A state set again where it was
    /// recorded is still one placement, past the bound
    /// too; and as many names as the bound are asked about and remembered,
    /// the rest asked every time.
    #[test]
    fn what_a_pass_remembers_of_its_states_is_bounded() {
        let masks = |_: &[u8]| Some(Parts::NONE);
        let mut followed = Followed::new(&masks, &|_| true);
        let at = |x: usize| Pen {
            ctm: Matrix::translate(x as f64, 0.0),
            ..Pen::default()
        };
        for x in 0..3 * MAX_XOBJECT_USES {
            followed.state(b"A", &at(x));
        }
        assert_eq!(followed.uses.len(), MAX_XOBJECT_USES);
        assert_eq!(followed.unfollowed, 2 * MAX_XOBJECT_USES);
        assert_eq!(followed.states.len(), MAX_XOBJECT_USES);
        followed.state(b"A", &at(1));
        assert_eq!(followed.current, Some(1), "already recorded");
        assert_eq!(followed.uses.len(), MAX_XOBJECT_USES);
        assert_eq!(followed.unfollowed, 2 * MAX_XOBJECT_USES);

        let mut followed = Followed::new(&|_| None, &|_| false);
        for n in 0..3 * MAX_XOBJECT_USES {
            followed.state(format!("S{n}").as_bytes(), &at(n));
            assert_eq!(followed.current, None);
        }
        assert!(followed.uses.is_empty());
        assert_eq!(
            followed.unfollowed, 0,
            "a state that sets no mask is no use"
        );
        assert!(followed.states.is_empty());
        assert_eq!(followed.masking.len(), MAX_XOBJECT_USES);
    }

    /// No rectangle, nothing to be uncertain about, as for every warning.
    #[test]
    fn the_cap_raises_nothing_when_there_is_no_rectangle() {
        let (_, report) = redact(open(many(MAX_XOBJECT_USES + 1)), &[]);
        assert_eq!(report, RedactionReport::default());
    }

    /// A form whose content is past the cap, drawn at two placements: each
    /// placement is a pass over the stream, each leaves one `Do` unfollowed,
    /// and the one warning sums them.
    #[test]
    fn a_form_past_the_cap_counts_at_each_placement() {
        let form = "/Im0 Do\n".repeat(MAX_XOBJECT_USES + 1);
        let page = "/Fm0 Do q 1 0 0 1 0 50 cm /Fm0 Do Q";
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 400]\n\
             /Resources << /XObject << /Fm0 6 0 R >> >> /Contents 4 0 R >>\nendobj\n",
        );
        out.push_str(&stream_object(4, page));
        out.push_str(
            "5 0 obj\n<< /Type /XObject /Subtype /Image /Width 2 /Height 2\n\
             /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 4 >>\n\
             stream\nSECR\nendstream\nendobj\n",
        );
        out.push_str(&format!(
            "6 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 400]\n\
             /Resources << /XObject << /Im0 5 0 R >> >> /Length {} >>\n\
             stream\n{form}\nendstream\nendobj\n",
            form.len() + 1
        ));
        out.push_str("trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n");

        let (_, report) = redact(open(out.into_bytes()), &[under()]);
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::TooManyXObjects { skipped: 2 }]
        );
    }
}

/// Tiling patterns and soft masks: not read, and named when what they draw is
/// text or an image ([`RedactionWarning::PatternOrMask`]).
///
/// One page, in Helvetica: `/P0`, a tiling pattern whose cell shows `SECRET`,
/// and `/P1`, one whose cell is a filled square; `/GS0`, a graphics state
/// whose luminosity mask's group shows `SECRET`, `/GS1` setting
/// `/SMask /None`, and `/GS2` — by reference — a mask whose group is a filled
/// square; and `/Fm0`, a form with resources of its own that paints with its
/// own `/Q0`, the same cell as `/P0`.
#[cfg(test)]
mod patterns_and_masks {
    use super::cells::cell_tiles;
    use super::tests_support::*;
    use super::*;

    fn document(content: &str) -> Vec<u8> {
        let text_cell = "BT /F0 12 Tf 0 5 Td (SECRET) Tj ET";
        let square = "0 0 25 10 re f";
        let mask_text = "BT /F0 48 Tf 10 10 Td (SECRET) Tj ET";
        let form = "/Pattern cs /Q0 scn 0 0 100 100 re f";
        let pattern = |number: u32, body: &str| {
            format!(
                "{number} 0 obj\n<< /Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1\n\
                 /BBox [0 0 50 20] /XStep 50 /YStep 20 /Resources << /Font << /F0 6 0 R >> >>\n\
                 /Length {} >>\nstream\n{body}\nendstream\nendobj\n",
                body.len() + 1
            )
        };
        let group = |number: u32, body: &str| {
            format!(
                "{number} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 400]\n\
                 /Group << /S /Transparency /CS /DeviceGray >>\n\
                 /Resources << /Font << /F0 6 0 R >> >> /Length {} >>\n\
                 stream\n{body}\nendstream\nendobj\n",
                body.len() + 1
            )
        };
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 400]\n\
             /Resources << /Font << /F0 6 0 R /T3 13 0 R >> /Pattern << /P0 7 0 R /P1 8 0 R >>\n\
             /ExtGState << /GS0 << /SMask << /S /Luminosity /G 9 0 R >> >>\n\
             /GS1 << /SMask /None >> /GS2 10 0 R >>\n\
             /XObject << /Fm0 11 0 R >> >> /Contents 4 0 R >>\nendobj\n",
        );
        out.push_str(&stream_object(4, content));
        out.push_str("6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n");
        out.push_str(&pattern(7, text_cell));
        out.push_str(&pattern(8, square));
        out.push_str(&group(9, mask_text));
        out.push_str(
            "10 0 obj\n<< /Type /ExtGState /SMask << /S /Luminosity /G 12 0 R >> >>\nendobj\n",
        );
        out.push_str(&format!(
            "11 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 400]\n\
             /Resources << /Pattern << /Q0 7 0 R >> >> /Length {} >>\n\
             stream\n{form}\nendstream\nendobj\n",
            form.len() + 1
        ));
        out.push_str(&group(12, square));
        out.push_str(
            "13 0 obj\n<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000]\n\
             /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /p 14 0 R /q 15 0 R >>\n\
             /Encoding << /Type /Encoding /Differences [65 /p /q] >>\n\
             /FirstChar 65 /LastChar 66 /Widths [1000 1000] >>\nendobj\n",
        );
        out.push_str(&stream_object(
            14,
            "1000 0 d0 /Pattern cs /P0 scn 0 0 1000 1000 re f",
        ));
        out.push_str(&stream_object(15, "1000 0 d0 /GS0 gs 0 0 1000 1000 re f"));
        out.push_str("trailer\n<< /Size 16 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    fn anywhere() -> Redaction {
        Redaction {
            area: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 400.0,
                y1: 400.0,
            },
            mark: false,
        }
    }

    fn warnings(content: &str, areas: &[Redaction]) -> Vec<RedactionWarning> {
        redact(open(document(content)), areas).1.warnings
    }

    /// [`redact`] with the content that no page draws left as it is. It says the word that
    /// the rest does and is empty by default for that; left, it shows that a cut did not
    /// reach it.
    fn redact_drawn(doc: Arc<CosDocument>, areas: &[Redaction]) -> (Vec<u8>, RedactionReport) {
        let mut editor = DocumentEditor::new(doc);
        let options = RedactionOptions {
            leave: Residue {
                other_text: true,
                ..Residue::NONE
            },
            ..RedactionOptions::default()
        };
        let report = apply_with(&mut editor, 0, areas, &options).expect("the page exists");
        (saved_whole(&editor), report)
    }

    fn named(resource: &[u8]) -> RedactionWarning {
        RedactionWarning::PatternOrMask {
            resource: resource.to_vec(),
        }
    }

    /// Everything the facade's extractor reads on page zero, one line each,
    /// bottom to top.
    ///
    /// The extractor never reads a tiling cell or a mask's group, so for
    /// these fixtures it reads nothing before a redaction as after, and only
    /// [`shown`], the raw decoded bytes, says what a cut kept. It is asserted
    /// all the same, as every redaction fixture's is.
    fn text_of(bytes: Vec<u8>) -> String {
        lines_of(bytes)
            .into_iter()
            .map(|(_, line)| line)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Every string every stream of `bytes` still shows, run together in
    /// object order ([`literals`]): what a search of the raw decoded bytes
    /// for a covered letter looks through, whatever spelling a cut wrote.
    fn shown(bytes: &[u8]) -> String {
        let doc = CosDocument::open(bytes.to_vec()).expect("it reopens");
        literals(&all_streams(&doc))
    }

    /// Past [`MAX_PLACEMENTS`] tiles a cell is not measured: the page-sized
    /// rectangle meets 220 of `/P0`'s 50 by 20 tiles, so it is named.
    #[test]
    fn a_tiling_pattern_whose_cell_shows_text_is_named() {
        assert_eq!(
            warnings(
                "/Pattern cs /P0 scn 0 0 200 200 re f /P0 scn",
                &[anywhere()]
            ),
            vec![named(b"P0")],
            "once, however often it is painted with"
        );
    }

    /// A tiling pattern's cell is cut at every tile of its lattice a rectangle
    /// meets (8.7.3.1). `/P0`'s cell shows `SECRET` at (0, 5) in a 50 by 20 cell,
    /// so tile (1, 1) draws it from x = 50 at y = 25; the band covers that
    /// tile's `ECRE` and nothing of tiles (1, 0) and (1, 2), which it also
    /// meets. In the cell's one stream, so at every tile, and named.
    #[test]
    fn a_tiling_cell_whose_text_is_under_a_rectangle_is_cut_at_its_tiles() {
        let (bytes, report) = redact_drawn(
            open(document("/Pattern cs /P0 scn 0 0 200 200 re f")),
            &[band(60.0, 20.0, 90.0, 40.0)],
        );
        assert_eq!(report.glyphs, 4, "E, C, R and E: {:?}", report.warnings);
        assert_eq!(
            report.warnings,
            vec![RedactionWarning::RepeatedForm {
                form: b"P0".to_vec(),
                placements: 3,
            }]
        );
        // The fixture's other `SECRET` is `/GS0`'s group, which this page
        // does not set; of the cell's, `S` and `T` are left and nothing the
        // band covered, in whatever pieces the cut wrote it.
        let shown = shown(&bytes);
        assert_eq!(shown.matches("SECRET").count(), 1, "{shown:?}");
        assert_eq!(shown.replacen("SECRET", "", 1), "ST", "{shown:?}");
        assert_eq!(text_of(bytes), "");
    }

    /// A pattern a form paints with is measured where 8.7.2 anchors it —
    /// the form's space at its `Do`, where this engine's renderer does — as
    /// well as where a page-anchored reader does, the page's. The form is
    /// drawn ten points up, so its lattice's
    /// rows of text stand at y = 15 to 27 and 35 to 47 where the page's stand
    /// at 5 to 17 and 25 to 37: the band from 18 to 24 meets only the
    /// form's.
    #[test]
    fn a_cell_a_form_paints_with_is_measured_in_the_forms_space_too() {
        let (bytes, report) = redact_drawn(
            open(document("q 1 0 0 1 0 10 cm /Fm0 Do Q")),
            &[band(0.0, 18.0, 400.0, 24.0)],
        );
        assert!(report.glyphs > 0, "{:?}", report.warnings);
        assert!(report
            .warnings
            .iter()
            .any(|w| matches!(w, RedactionWarning::RepeatedForm { form, .. } if form == b"Q0")));
        // The band spans every column of the form's rows, so the whole word
        // goes from the cell's one stream: what is left is `/GS0`'s group's,
        // which this page does not set.
        let shown = shown(&bytes);
        assert_eq!(shown, "SECRET", "only the group's");
        assert_eq!(text_of(bytes), "");
    }

    /// One cell is measured at no more than [`MAX_PLACEMENTS`] tiles, over
    /// every space its lattice is anchored to. Sixty-four anchorings, each a
    /// lattice of 50 by 20 tiles of which the band meets about fifty: the
    /// first anchoring's tiles are measured, and every anchoring whose tiles
    /// would take the cell past the bound is not, and says so. Bounded per
    /// anchoring alone, the cell ran 3 465 passes.
    #[test]
    fn a_cell_is_measured_at_no_more_tiles_than_the_bound_over_all_its_anchorings() {
        let bases: Vec<Matrix> = (0..MAX_PLACEMENTS)
            .map(|i| Matrix::translate(i as f64 * 0.37, i as f64 * 0.11))
            .collect();
        let mut seen = HashSet::new();
        let (placed, is_measured) = cell_tiles(
            Matrix::IDENTITY,
            &bases,
            [0.0, 0.0, 50.0, 20.0],
            (50.0, 20.0),
            &[band(0.0, 0.0, 350.0, 100.0).area],
            &mut seen,
        );
        assert!(
            !placed.is_empty() && placed.len() <= MAX_PLACEMENTS,
            "{}",
            placed.len()
        );
        assert!(!is_measured, "the anchorings past the bound are said to be");
        assert_eq!(seen.len(), placed.len());

        // The bound is the cell's, whatever of it is measured first: with what was
        // measured before, no other anchoring is.
        let (placed, is_measured) = cell_tiles(
            Matrix::IDENTITY,
            &bases[1..2],
            [0.0, 0.0, 50.0, 20.0],
            (50.0, 20.0),
            &[band(0.0, 0.0, 350.0, 100.0).area],
            &mut seen,
        );
        assert!(placed.is_empty() && !is_measured);

        // One anchoring within the bound is measured whole — nine columns by
        // seven rows, the tiles that only touch the band's edges among them
        // — and nothing is left unmeasured.
        let (placed, is_measured) = cell_tiles(
            Matrix::IDENTITY,
            &bases[..1],
            [0.0, 0.0, 50.0, 20.0],
            (50.0, 20.0),
            &[band(0.0, 0.0, 350.0, 100.0).area],
            &mut HashSet::new(),
        );
        assert_eq!(placed.len(), 9 * 7);
        assert!(is_measured);
    }

    /// The same through a page: `/Fm0`, which paints with `/Q0`, drawn at
    /// sixty-four transforms, under the same band. The cell is cut at
    /// the tiles it was measured at — `RepeatedForm` counts them, and they
    /// are no more than the bound — and named, because the tiles of the
    /// anchorings past it were measured against nothing.
    #[test]
    fn a_cell_anchored_past_its_bound_is_cut_where_measured_and_named() {
        let content: String = (0..MAX_PLACEMENTS)
            .map(|i| format!("q 1 0 0 1 {} {} cm /Fm0 Do Q\n", i * 3, i * 2))
            .collect();
        let (_, report) = redact(open(document(&content)), &[band(0.0, 0.0, 350.0, 100.0)]);
        assert!(report.glyphs > 0, "{:?}", report.warnings);
        let placements = report
            .warnings
            .iter()
            .find_map(|w| match w {
                RedactionWarning::RepeatedForm { form, placements } if form == b"Q0" => {
                    Some(*placements)
                }
                _ => None,
            })
            .expect("the cell was cut");
        assert!(
            placements > 0 && placements <= MAX_PLACEMENTS,
            "{placements}"
        );
        assert!(
            report.warnings.contains(&named(b"Q0")),
            "the anchorings past the bound: {:?}",
            report.warnings
        );
    }

    #[test]
    fn a_stroking_pattern_is_named_too() {
        assert_eq!(
            warnings("/Pattern CS /P0 SCN 0 0 m 100 100 l S", &[anywhere()]),
            vec![named(b"P0")]
        );
    }

    #[test]
    fn a_tiling_pattern_of_paths_is_not_named() {
        assert_eq!(
            warnings("/Pattern cs /P1 scn 0 0 200 200 re f", &[anywhere()]),
            Vec::new()
        );
    }

    fn band(x0: f64, y0: f64, x1: f64, y1: f64) -> Redaction {
        Redaction {
            area: Rect { x0, y0, x1, y1 },
            mark: false,
        }
    }

    /// A soft mask's group (11.6.5.2) is a form drawn at the `gs` that sets its
    /// state, and it is measured there and cut.
    #[test]
    fn a_soft_mask_whose_group_shows_text_under_a_rectangle_is_cut() {
        let masked = || open(document("/GS0 gs 0 0 200 200 re f"));
        let (bytes, report) = redact_drawn(masked(), &[anywhere()]);
        assert!(report.glyphs > 0, "the group's glyphs went");
        assert_eq!(report.warnings, Vec::new(), "nothing left unmeasured");
        // The fixture's other `SECRET` is `/P0`'s cell, which this page does
        // not paint with: every string any stream shows is that one, so no
        // letter of the group's is left in any spelling.
        assert_eq!(shown(&document("/GS0 gs 0 0 200 200 re f")), "SECRETSECRET");
        assert_eq!(shown(&bytes), "SECRET");
        assert_eq!(text_of(bytes), "");
        // Which says the word that went, and is drawn by no page.
        let (bytes, _) = redact(masked(), &[anywhere()]);
        assert_eq!(shown(&bytes), "");
    }

    /// The group is drawn under the transform in force at the `gs`, not at
    /// the identity: half size at (200, 200), `SECRET` stands about
    /// x = 205 to 290, y = 205 to 225. A band there cuts it; a band where it
    /// would stand at the identity, and only there, does not.
    #[test]
    fn a_soft_mask_group_is_measured_where_its_gs_places_it() {
        let placed = "q 0.5 0 0 0.5 200 200 cm /GS0 gs Q 0 0 400 400 re f";
        let under = [band(200.0, 200.0, 400.0, 400.0)];
        let (bytes, report) = redact_drawn(open(document(placed)), &under);
        assert!(report.glyphs > 0);
        assert_eq!(shown(&bytes), "SECRET", "only /P0's cell");
        assert_eq!(text_of(bytes), "");

        let (bytes, report) = redact(open(document(placed)), &[band(0.0, 0.0, 190.0, 190.0)]);
        assert_eq!(report.glyphs, 0, "the identity's place is not the group's");
        assert_eq!(shown(&bytes), "SECRETSECRET");
    }

    /// One group two pages draw through one graphics state: page one draws a copy
    /// that is cut, and page two the group as it was — which needs the read of what
    /// else draws a form to follow `gs`.
    #[test]
    fn a_mask_group_another_page_draws_is_cut_in_a_copy() {
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 5 0 R] >>\nendobj\n");
        for (page, content) in [(3, 4), (5, 7)] {
            out.push_str(&format!(
                "{page} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 400]\n\
                 /Resources << /ExtGState << /GS0 << /SMask << /S /Luminosity /G 9 0 R >> >> >> >>\n\
                 /Contents {content} 0 R >>\nendobj\n"
            ));
            out.push_str(&stream_object(content, "/GS0 gs 0 0 400 400 re f"));
        }
        out.push_str("6 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n");
        let body = "BT /F0 48 Tf 10 10 Td (SECRET) Tj ET";
        out.push_str(&format!(
            "9 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 400]\n\
             /Group << /S /Transparency /CS /DeviceGray >>\n\
             /Resources << /Font << /F0 6 0 R >> >> /Length {} >>\n\
             stream\n{body}\nendstream\nendobj\n",
            body.len() + 1
        ));
        out.push_str("trailer\n<< /Size 10 /Root 1 0 R >>\n%%EOF\n");
        let (bytes, report) = redact(open(out.into_bytes()), &[anywhere()]);
        assert!(report.glyphs > 0);
        assert_eq!(
            report.warnings,
            Vec::new(),
            "nothing is wider than was asked"
        );
        assert_eq!(shown(&bytes), "SECRET", "page two's");
        let doc = open(bytes);
        let group = doc.stream_decoded(ObjRef::new(9, 0)).expect("the group");
        assert_eq!(literals(&String::from_utf8_lossy(&group)), "SECRET");
        let mut editor = DocumentEditor::new(doc);
        assert!(apply(&mut editor, 1, &[anywhere()]).is_some());
        assert_eq!(shown(&saved_whole(&editor)), "", "nor page two's any more");
    }

    #[test]
    fn no_mask_and_a_mask_of_paths_are_not_named() {
        assert_eq!(
            warnings("/GS1 gs /GS2 gs 0 0 200 200 re f", &[anywhere()]),
            Vec::new()
        );
    }

    /// The name resolves in the resources of the stream that painted: the
    /// page has no `/Q0`, the form does.
    #[test]
    fn a_pattern_a_form_paints_with_is_named_in_the_forms_scope() {
        assert_eq!(warnings("/Fm0 Do", &[anywhere()]), vec![named(b"Q0")]);
    }

    /// `/T3`'s `A` fills its em with `/P0` and its `B` under `/GS0`: each is measured by
    /// what it paints, and not by where the cell and the group say what they do. The band
    /// is clear of both, so the uses stay with all they are drawn by, and nothing is named.
    #[test]
    fn what_a_glyph_procedure_paints_with_is_measured() {
        let bytes = document("BT /T3 10 Tf 10 10 Td (AB) Tj ET");
        let before = shown(&bytes);
        let (after, report) = redact(open(bytes), &[band(200.0, 200.0, 400.0, 400.0)]);
        assert_eq!(report, RedactionReport::default());
        assert_eq!(shown(&after), before);
    }

    /// A glyph procedure that sets a soft mask draws the mask's group, and a
    /// use whose group draws text under a rectangle is removed like one
    /// whose procedure shows the text itself. `B`'s procedure is rewritten
    /// here — the same length, so the fixture's `/Length` holds — to draw
    /// the group at a hundred times glyph space: one point to the unit, its
    /// `SECRET` from about (20, 20) to (210, 55), well clear of the glyph's
    /// own box at (10, 10) to (20, 20).
    ///
    /// Nothing draws the group any more, so it goes with the use: its
    /// `SECRET` — whose `C`, `R`, `E` and `T` the band covers at this use — is
    /// in the file no more, and nothing is named.
    #[test]
    fn a_glyph_whose_procedure_masks_text_under_a_rectangle_is_removed() {
        let original = b"1000 0 d0 /GS0 gs 0 0 1000 1000 re f";
        let scaled = b"1000 0 d0 100 0 0 100 0 0 cm /GS0 gs";
        assert_eq!(original.len(), scaled.len());
        let mut bytes = document("BT /T3 10 Tf 10 10 Td (B) Tj ET");
        let at = bytes
            .windows(original.len())
            .position(|w| w == original)
            .expect("the procedure");
        bytes[at..at + scaled.len()].copy_from_slice(scaled);
        let (after, report) = redact(open(bytes), &[band(100.0, 25.0, 300.0, 60.0)]);
        assert_eq!(report.glyphs, 1, "the use went: {:?}", report.warnings);
        assert_eq!(report.warnings, Vec::new());
        let streams = all_streams(&CosDocument::open(after.clone()).expect("it reopens"));
        assert!(
            !streams.contains("(B) Tj"),
            "the use is gone from the page: {streams}"
        );
        assert!(!streams.contains(MASK_TEXT), "and the group: {streams}");
        assert_eq!(text_of(after), "", "nothing on the page reads");
    }

    /// The same procedure, and a band clear of where the group draws: the
    /// use is not under a rectangle and stays, and nothing is named, since
    /// nothing the group shows was covered.
    #[test]
    fn a_procedure_mask_clear_of_the_rectangles_is_not_named() {
        let original = b"1000 0 d0 /GS0 gs 0 0 1000 1000 re f";
        let scaled = b"1000 0 d0 100 0 0 100 0 0 cm /GS0 gs";
        let mut bytes = document("BT /T3 10 Tf 10 10 Td (B) Tj ET");
        let at = bytes
            .windows(original.len())
            .position(|w| w == original)
            .expect("the procedure");
        bytes[at..at + scaled.len()].copy_from_slice(scaled);
        let (after, report) = redact(open(bytes), &[band(300.0, 300.0, 400.0, 400.0)]);
        assert_eq!(report, RedactionReport::default());
        let streams = all_streams(&CosDocument::open(after).expect("it reopens"));
        assert!(streams.contains("(B) Tj"), "{streams}");
    }

    /// [`document`] showing `content`, with `B`'s procedure replaced by
    /// `procedure`, the Type 3 font given `resources` of its own (empty for
    /// none), and `objects` added. The fixture has no cross-reference table,
    /// so an object may change length.
    fn with_procedure(content: &str, procedure: &str, resources: &str, objects: &str) -> Vec<u8> {
        let original = stream_object(15, "1000 0 d0 /GS0 gs 0 0 1000 1000 re f");
        let fixture = String::from_utf8(document(content)).expect("the fixture is ASCII");
        assert!(fixture.contains(&original), "B's procedure");
        fixture
            .replace(&original, &stream_object(15, procedure))
            .replace("/FirstChar 65", &format!("{resources} /FirstChar 65"))
            .replace(
                "trailer\n<< /Size 16",
                &format!("{objects}trailer\n<< /Size 17"),
            )
            .into_bytes()
    }

    /// `B` drawing `/GS0`'s group at one point to the unit, from its origin
    /// at (10, 10): `SECRET` from about (20, 20) to (210, 55).
    const MASKS: &str = "1000 0 d0 100 0 0 100 0 0 cm /GS0 gs";

    /// What the group of `/GS0` shows.
    const MASK_TEXT: &str = "BT /F0 48 Tf 10 10 Td (SECRET) Tj ET";

    /// A band over the glyph's own box and over the group's `SECRET`
    /// alike, as a band over a Type 3 word usually is. The box alone removes the
    /// use, and the procedure is measured all the same, for what it leaves in the
    /// file: the group goes as it does where the box is clear.
    #[test]
    fn a_covered_glyph_whose_procedure_masks_text_under_a_rectangle_loses_the_group() {
        let bytes = with_procedure("BT /T3 10 Tf 10 10 Td (B) Tj ET", MASKS, "", "");
        let (after, report) = redact(open(bytes), &[band(0.0, 0.0, 300.0, 60.0)]);
        assert_eq!(report.glyphs, 1, "the use went: {:?}", report.warnings);
        assert_eq!(report.warnings, Vec::new());
        let streams = all_streams(&CosDocument::open(after.clone()).expect("it reopens"));
        assert!(!streams.contains("(B) Tj"), "{streams}");
        assert!(!streams.contains(MASK_TEXT), "{streams}");
        assert_eq!(text_of(after), "", "nothing on the page reads");
    }

    /// A procedure that shows text of its own under the rectangle, `X` at
    /// about (150, 25), as well as setting the group: what it shows decides
    /// the use, and the group is met all the same, for what it would leave in the
    /// file.
    #[test]
    fn a_procedure_whose_own_text_removed_the_use_still_loses_its_group() {
        let procedure = format!("{MASKS} BT /F0 10 Tf 140 15 Td (X) Tj ET");
        let bytes = with_procedure("BT /T3 10 Tf 10 10 Td (B) Tj ET", &procedure, "", "");
        let (after, report) = redact(open(bytes), &[band(100.0, 25.0, 300.0, 60.0)]);
        assert_eq!(report.glyphs, 1, "the use went: {:?}", report.warnings);
        assert_eq!(report.warnings, Vec::new());
        let streams = all_streams(&CosDocument::open(after).expect("it reopens"));
        assert!(!streams.contains("(B) Tj"), "{streams}");
        assert!(!streams.contains(MASK_TEXT), "{streams}");
        assert!(!streams.contains("(X) Tj"), "{streams}");
    }

    /// The font's own `/Resources` bind `/GS0` to a second group, whose
    /// `OTHER` stands at about (20, 310) to (200, 345), under the band; the
    /// page's `/GS0` group is clear of it. The procedure's own `X`, at about
    /// (150, 300), is under the band too, so the first measurement — names
    /// resolved in the page's scope first — removes the use. The second,
    /// the font's own resources first, is where `/GS0` is the group under
    /// the band, and it is run all the same.
    #[test]
    fn a_group_the_fonts_own_resources_bind_is_measured_when_the_first_reading_removed_the_use() {
        let procedure = format!("{MASKS} BT /F0 10 Tf 140 290 Td (X) Tj ET");
        let resources = "/Resources << /Font << /F0 6 0 R >>\n\
                         /ExtGState << /GS0 << /SMask << /S /Luminosity /G 16 0 R >> >> >> >>";
        let other = "BT /F0 48 Tf 10 300 Td (OTHER) Tj ET";
        let group = format!(
            "16 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 400]\n\
             /Group << /S /Transparency /CS /DeviceGray >>\n\
             /Resources << /Font << /F0 6 0 R >> >> /Length {} >>\n\
             stream\n{other}\nendstream\nendobj\n",
            other.len() + 1
        );
        let bytes = with_procedure(
            "BT /T3 10 Tf 10 10 Td (B) Tj ET",
            &procedure,
            resources,
            &group,
        );
        let (after, report) = redact(open(bytes), &[band(100.0, 290.0, 400.0, 400.0)]);
        assert_eq!(report.glyphs, 1, "the use went: {:?}", report.warnings);
        assert_eq!(report.warnings, Vec::new());
        let streams = all_streams(&CosDocument::open(after).expect("it reopens"));
        assert!(!streams.contains("(OTHER) Tj"), "cut: {streams}");
    }

    /// A group measured after its procedure's own `X` decided the use is
    /// measured to be named, and the budget it spends is not why the use
    /// went. Here the group, bound by the font's own `/GS9`, shows `B`
    /// again, whose procedure sets it again: the measurement recurses until
    /// the use's budget runs out. Every level found its `X` under the band
    /// before that, so the use was decided by measurement and is not
    /// `UnboundedProcedure`; and the group, which shows `B` and so that `X`,
    /// is named. Counting the budget the naming spent as the reason the use
    /// went — in `draws_under`, or in `procedure_draws_under`'s second
    /// reading, which then finds the budget gone — names the font instead.
    #[test]
    fn a_group_measured_only_to_be_named_does_not_make_the_use_unbounded() {
        let procedure = "1000 0 d0 100 0 0 100 0 0 cm /GS9 gs BT /F0 10 Tf 140 15 Td (X) Tj ET";
        let resources = "/Resources << /Font << /F0 6 0 R >>\n\
                         /ExtGState << /GS9 << /SMask << /S /Luminosity /G 16 0 R >> >> >> >>";
        let again = "BT /T3 10 Tf 0 0 Td (B) Tj ET";
        let group = format!(
            "16 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 400]\n\
             /Group << /S /Transparency /CS /DeviceGray >>\n\
             /Resources << /Font << /F0 6 0 R /T3 13 0 R >> >> /Length {} >>\n\
             stream\n{again}\nendstream\nendobj\n",
            again.len() + 1
        );
        let bytes = with_procedure(
            "BT /T3 10 Tf 10 10 Td (B) Tj ET",
            procedure,
            resources,
            &group,
        );
        let (_, report) = redact(open(bytes), &[band(100.0, 25.0, 300.0, 60.0)]);
        assert_eq!(report.glyphs, 1, "the use went: {:?}", report.warnings);
        assert_eq!(report.warnings, vec![named(b"GS9")]);
    }

    /// A group that shows `B` again — so a measurement of it that recurses
    /// until the use's budget is gone — as object 16, and `/Fm9`, a form
    /// that does the same, as object 17. `B` stands at (300, 300) in each,
    /// far from every band below, so neither ever finds anything under a
    /// rectangle: each is cut short by the budget, and by nothing else.
    const RECURSES: &str = "BT /T3 10 Tf 300 300 Td (B) Tj ET";

    fn recursing_objects() -> String {
        let mut objects = String::new();
        for (number, extra) in [
            (16, "/Group << /S /Transparency /CS /DeviceGray >>\n"),
            (17, ""),
        ] {
            objects.push_str(&format!(
                "{number} 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 400]\n{extra}\
                 /Resources << /Font << /F0 6 0 R /T3 13 0 R >> >> /Length {} >>\n\
                 stream\n{RECURSES}\nendstream\nendobj\n",
                RECURSES.len() + 1
            ));
        }
        objects
    }

    /// [`with_procedure`] showing `content` with `B`'s procedure replaced by
    /// `procedure`, the font's own `/Resources` binding `/GS7` to the
    /// recursing group and `/Fm9` to the recursing form, and both objects
    /// added.
    fn recursing(content: &str, procedure: &str) -> Vec<u8> {
        let resources = "/Resources << /Font << /F0 6 0 R >>\n\
             /ExtGState << /GS7 << /SMask << /S /Luminosity /G 16 0 R >> >> >>\n\
             /XObject << /Fm9 17 0 R >> >>";
        let bytes = with_procedure(content, procedure, resources, &recursing_objects());
        String::from_utf8(bytes)
            .expect("the fixture is ASCII")
            .replace("trailer\n<< /Size 17", "trailer\n<< /Size 18")
            .into_bytes()
    }

    /// `B`'s own `X` is under the band and decides the use; then `/GS7`'s group,
    /// measured only to be named, recurses until the use's budget is gone; then
    /// `/GS0`'s group, whose `SECRET` the band covers, is measured against what is
    /// left — nothing. Each group the budget cut short is named — it was not measured
    /// whole — and the use, which the `X` decided, is not unbounded. Nothing draws
    /// either group any more, so what they show goes, measured or not.
    #[test]
    fn a_group_after_a_naming_that_spent_the_budget_is_named() {
        let bytes = recursing(
            "BT /T3 10 Tf 10 10 Td (B) Tj ET",
            "1000 0 d0 100 0 0 100 0 0 cm BT /F0 10 Tf 140 15 Td (X) Tj ET /GS7 gs /GS0 gs",
        );
        let (after, report) = redact(open(bytes), &[band(100.0, 25.0, 300.0, 60.0)]);
        assert_eq!(report.glyphs, 1, "the use went: {:?}", report.warnings);
        assert_eq!(report.warnings, vec![named(b"GS7"), named(b"GS0")]);
        let streams = all_streams(&CosDocument::open(after).expect("it reopens"));
        assert!(!streams.contains(MASK_TEXT), "{streams}");
        assert!(!streams.contains("(X) Tj"), "{streams}");
    }

    /// A use its own box removed, whose procedure draws `/Fm9` — which recurses
    /// until the budget is gone — and then sets `/GS0`, whose `SECRET` the band
    /// covers. The group is named, and so is the font: what `/Fm9` draws past
    /// where the budget stopped it was measured against nothing, and is in no
    /// group named for it.
    #[test]
    fn a_covered_use_whose_measurement_ran_out_says_so() {
        let procedure = "1000 0 d0 q 100 0 0 100 0 0 cm /Fm9 Do Q 100 0 0 100 0 0 cm /GS0 gs";
        let bytes = recursing("BT /T3 10 Tf 10 10 Td (B) Tj ET", procedure);
        let (_, report) = redact(open(bytes), &[band(0.0, 0.0, 300.0, 60.0)]);
        assert_eq!(report.glyphs, 1, "the use went: {:?}", report.warnings);
        assert_eq!(
            report.warnings,
            vec![
                named(b"GS0"),
                RedactionWarning::UnboundedProcedure {
                    font: b"T3".to_vec(),
                    uses: 1,
                },
            ]
        );

        // The same use with the band clear of its box: removed as though
        // covered, as before, and the group named all the same.
        let bytes = recursing("BT /T3 10 Tf 10 10 Td (B) Tj ET", procedure);
        let (_, report) = redact(open(bytes), &[band(100.0, 25.0, 300.0, 60.0)]);
        assert_eq!(report.glyphs, 1, "{:?}", report.warnings);
        assert_eq!(
            report.warnings,
            vec![
                named(b"GS0"),
                RedactionWarning::UnboundedProcedure {
                    font: b"T3".to_vec(),
                    uses: 1,
                },
            ]
        );
    }

    /// `B`'s own `X` decides the use, and then it draws `/Fm8`, a form whose own
    /// `/ExtGState` sets `/GS0`, whose `SECRET` the band covers. A form, and a
    /// glyph's procedure, is followed after the answer as well, for what it sets to go
    /// with it.
    #[test]
    fn what_a_form_or_a_glyph_drawn_after_the_answer_paints_with_goes_with_it() {
        let procedure = "1000 0 d0 100 0 0 100 0 0 cm BT /F0 10 Tf 140 15 Td (X) Tj ET /Fm8 Do";
        let resources = "/Resources << /Font << /F0 6 0 R >> /XObject << /Fm8 16 0 R >> >>";
        let body = "/GS0 gs";
        let form = format!(
            "16 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 400 400]\n\
             /Resources << /ExtGState << /GS0 << /SMask << /S /Luminosity /G 9 0 R >> >> >> >>\n\
             /Length {} >>\nstream\n{body}\nendstream\nendobj\n",
            body.len() + 1
        );
        let bytes = with_procedure(
            "BT /T3 10 Tf 10 10 Td (B) Tj ET",
            procedure,
            resources,
            &form,
        );
        let (after, report) = redact_drawn(open(bytes), &[band(100.0, 25.0, 300.0, 60.0)]);
        assert_eq!(report.glyphs, 1, "the use went: {:?}", report.warnings);
        assert_eq!(report.warnings, Vec::new());
        assert_eq!(shown(&after), "SECRET", "the cell's, which nothing drew");

        // A glyph the procedure shows after its `X` is followed the same
        // way: `A`, at about (10, 10), clear of the band, whose procedure
        // fills its em with `/P0`.
        let procedure = "1000 0 d0 100 0 0 100 0 0 cm BT /F0 10 Tf 140 15 Td (X) Tj ET \
                         BT /T3 1 Tf 0 0 Td (A) Tj ET";
        let bytes = with_procedure("BT /T3 10 Tf 10 10 Td (B) Tj ET", procedure, "", "");
        let (after, report) = redact_drawn(open(bytes), &[band(100.0, 25.0, 300.0, 60.0)]);
        assert_eq!(report.glyphs, 1, "the use went: {:?}", report.warnings);
        assert_eq!(report.warnings, Vec::new());
        assert_eq!(shown(&after), "SECRET", "the group's, which nothing drew");
    }

    /// The cell that a covered glyph's procedure paints with goes with the glyph, where
    /// nothing else paints with it, and stays for what does.
    #[test]
    fn what_a_covered_glyphs_procedure_paints_with_goes_with_it() {
        let glyph = "BT /T3 10 Tf 10 10 Td (A) Tj ET";
        // Over the glyph, and between the rows of what the page paints with the cell.
        let over = [band(12.0, 18.5, 14.0, 19.5)];
        let (after, report) = redact(open(document(glyph)), &over);
        assert_eq!((report.glyphs, report.warnings), (1, Vec::new()));
        assert_eq!(shown(&after), "SECRET", "the group's, which nothing drew");

        let fill = "/Pattern cs /P0 scn 200 200 100 100 re f";
        let (after, report) = redact(open(document(&format!("{glyph} {fill}"))), &over);
        assert_eq!((report.glyphs, report.warnings), (1, Vec::new()));
        assert_eq!(shown(&after), "SECRETSECRET");
    }

    /// A stream that sets one state at every text object sets it under one
    /// transform thousands of times, and that is one placement of one mask:
    /// it is recorded once, and does not spend the bound `Do`s and states
    /// share. Recorded every time, five thousand `gs`es would pass it and be
    /// reported as unfollowed. `/GS2`, whose mask is a group of paths: a
    /// state that sets no mask is no use at all, and would pin nothing here.
    #[test]
    fn a_state_set_again_under_one_transform_is_one_placement() {
        let content = "/GS2 gs ".repeat(5_000);
        assert_eq!(warnings(&content, &[anywhere()]), Vec::new());
    }

    #[test]
    fn nothing_is_named_without_a_rectangle() {
        assert_eq!(
            warnings("/Pattern cs /P0 scn /GS0 gs 0 0 200 200 re f", &[]),
            Vec::new()
        );
    }
}

/// Ruling 1 over everything a redaction reads: annotation appearances
/// and their states, Type 3 glyph procedures that show text, draw a form or
/// paint with a pattern, forms drawn twice and on a second page, tiling
/// patterns and soft masks — in one small file, put through deterministic
/// damage and then redacted, subsetted and saved. Nothing is asserted but
/// that nothing panics; `tests/hostile_input.rs` does the same for the
/// reading surface, and this is the editing one.
#[cfg(test)]
mod hostile {
    use super::*;

    /// xorshift64, as `tests/hostile_input.rs` has it: the same damage on
    /// every machine (ruling 4).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, bound: usize) -> usize {
            if bound == 0 {
                0
            } else {
                (self.next() % bound as u64) as usize
            }
        }
    }

    fn stream(number: u32, dict: &str, body: &str) -> String {
        format!(
            "{number} 0 obj\n<< {dict} /Length {} >>\nstream\n{body}\nendstream\nendobj\n",
            body.len() + 1
        )
    }

    /// Two pages over everything the walk and its reads follow.
    fn everything() -> Vec<u8> {
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 2 /Kids [3 0 R 20 0 R] >>\nendobj\n");
        let resources = "/Resources << /Font << /F0 5 0 R /T3 6 0 R >>\n\
             /XObject << /Fm0 9 0 R /Im0 10 0 R >> /Pattern << /P0 11 0 R >>\n\
             /ExtGState << /GS0 << /SMask << /S /Luminosity /G 12 0 R >> >> >> >>";
        out.push_str(&format!(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300]\n{resources}\n\
             /Annots [13 0 R << /Subtype /FreeText /Rect [10 100 210 120]\n\
             /AP << /N 15 0 R >> >>] /Contents 4 0 R >>\nendobj\n"
        ));
        out.push_str(&stream(
            4,
            "",
            "q 1 0 0 1 0 0 cm /Fm0 Do Q q 1 0 0 1 0 150 cm /Fm0 Do Q\n\
             BT /T3 1 Tf 10 50 Td (ABC) Tj 0 20 Td [(A) -5000 (B)] TJ ET\n\
             /Pattern cs /P0 scn /GS0 gs 0 0 50 50 re f\n\
             q 20 0 0 20 300 200 cm /Im0 Do Q\n\
             q 10 0 0 10 350 250 cm BI /W 1 /H 1 /CS /G /BPC 8 ID \x7f EI Q",
        ));
        out.push_str("5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n");
        out.push_str(
            "6 0 obj\n<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000]\n\
             /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /a 7 0 R /b 8 0 R /c 16 0 R >>\n\
             /Encoding << /Type /Encoding /Differences [65 /a /b /c] >>\n\
             /FirstChar 65 /LastChar 67 /Widths [1000 1000 1000]\n\
             /Resources << /Font << /F0 5 0 R >> >> >>\nendobj\n",
        );
        out.push_str(&stream(
            7,
            "",
            "1000 0 d0 BT /F0 12000 Tf 0 0 Td (SECRET) Tj ET",
        ));
        out.push_str(&stream(8, "", "1000 0 d0 /Fm0 Do /Pattern cs /P0 scn"));
        out.push_str(&stream(
            9,
            "/Type /XObject /Subtype /Form /BBox [0 0 400 300]\n\
             /Resources << /Font << /F0 5 0 R >> /XObject << /Im0 10 0 R >> >>",
            "BT /F0 12 Tf 10 60 Td (PUBLIC SECRET) Tj ET q 5 0 0 5 200 60 cm /Im0 Do Q",
        ));
        out.push_str(
            "10 0 obj\n<< /Type /XObject /Subtype /Image /Width 2 /Height 2\n\
             /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 4 >>\n\
             stream\nSECR\nendstream\nendobj\n",
        );
        out.push_str(&stream(
            11,
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 50 20]\n\
             /XStep 50 /YStep 20 /Resources << /Font << /F0 5 0 R >> >>",
            "BT /F0 12 Tf 0 5 Td (SECRET) Tj ET",
        ));
        out.push_str(&stream(
            12,
            "/Type /XObject /Subtype /Form /BBox [0 0 400 300] /Group << /S /Transparency >>\n\
             /Resources << /Font << /F0 5 0 R >> >>",
            "BT /F0 48 Tf 10 10 Td (SECRET) Tj ET",
        ));
        out.push_str(
            "13 0 obj\n<< /Type /Annot /Subtype /Widget /Rect [10 200 90 220] /AS /Off\n\
             /AP << /N << /On 14 0 R /Off 15 0 R >> /D 14 0 R >> /F 2 >>\nendobj\n",
        );
        out.push_str(&stream(
            14,
            "/Type /XObject /Subtype /Form /BBox [0 0 80 20] /Matrix [0 1 -1 0 0 0]\n\
             /Resources << /Font << /F0 5 0 R >> >>",
            "BT /F0 10 Tf 2 2 Td (SECRET) Tj ET /Fm0 Do",
        ));
        out.push_str(&stream(
            15,
            "/Type /XObject /Subtype /Form /BBox [0 0 400 40]\n\
             /Resources << /Font << /F0 5 0 R /T3 6 0 R >> /XObject << /Fm0 9 0 R >> >>",
            "BT /F0 24 Tf 0 10 Td (PUBLIC SECRET) Tj /T3 1000 Tf (A) Tj ET",
        ));
        out.push_str(&stream(16, "", "1000 0 d0 BT /T3 1000 Tf (CC) Tj ET"));
        out.push_str(&format!(
            "20 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300]\n{resources}\n\
             /Contents 21 0 R >>\nendobj\n"
        ));
        out.push_str(&stream(21, "", "/Fm0 Do BT /T3 1 Tf 10 10 Td (B) Tj ET"));
        out.push_str("trailer\n<< /Size 22 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    /// One deterministic injury: flipped bytes, a deleted span, a repeated
    /// span, or a digit run replaced with a large or negative number.
    fn mutate(original: &[u8], rng: &mut Rng) -> Vec<u8> {
        let mut bytes = original.to_vec();
        match rng.below(4) {
            0 => {
                for _ in 0..1 + rng.below(8) {
                    let at = rng.below(bytes.len());
                    if let Some(b) = bytes.get_mut(at) {
                        *b ^= 1 << rng.below(8);
                    }
                }
            }
            1 => {
                let at = rng.below(bytes.len());
                let end = (at + 1 + rng.below(64)).min(bytes.len());
                bytes.drain(at..end);
            }
            2 => {
                let at = rng.below(bytes.len());
                let end = (at + 1 + rng.below(64)).min(bytes.len());
                let span: Vec<u8> = bytes.get(at..end).map(<[u8]>::to_vec).unwrap_or_default();
                let _ = bytes.splice(at..at, span);
            }
            _ => {
                let digits: Vec<usize> = bytes
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| b.is_ascii_digit())
                    .map(|(i, _)| i)
                    .collect();
                if let Some(&at) = digits.get(rng.below(digits.len())) {
                    let with: &[u8] = match rng.below(4) {
                        0 => b"99999999999",
                        1 => b"-1",
                        2 => b"0",
                        _ => b"1e308",
                    };
                    let _ = bytes.splice(at..at + 1, with.iter().copied());
                }
            }
        }
        bytes
    }

    /// What [`exercise`] read, what it wrote, and the copies the redaction
    /// recorded.
    type Exercised = (Vec<u8>, Vec<u8>, Vec<(ObjRef, ObjRef)>);

    /// Redacts and saves a damaged document, and hands back what was read,
    /// what was written and the copies of forms the redaction recorded, for
    /// the validate-on-save helper to hold outside the `catch_unwind` that
    /// asks whether the pass panicked.
    fn exercise(bytes: Vec<u8>) -> Option<Exercised> {
        let Ok(doc) = CosDocument::open(bytes.clone()) else {
            return None;
        };
        let mut editor = DocumentEditor::new(Arc::new(doc));
        let areas = [
            Redaction {
                area: Rect {
                    x0: 56.0,
                    y0: 40.0,
                    x1: 400.0,
                    y1: 70.0,
                },
                mark: true,
            },
            Redaction {
                area: Rect {
                    x0: 0.0,
                    y0: 190.0,
                    x1: 120.0,
                    y1: 230.0,
                },
                mark: false,
            },
        ];
        for page in 0..2 {
            let _ = apply(&mut editor, page, &areas);
        }
        let _ = apply(&mut editor, 0, &areas[..1]);
        let saved = crate::write::save(&mut editor, &crate::SaveOptions::default());
        let _ = saved.fonts.removed();
        Some((bytes, saved.bytes, editor.copies()))
    }

    #[test]
    fn the_fixture_redacts_cleanly_before_it_is_damaged() {
        let doc = Arc::new(CosDocument::open(everything()).expect("it opens"));
        let mut editor = DocumentEditor::new(doc);
        let report = apply(
            &mut editor,
            0,
            &[Redaction {
                area: Rect {
                    x0: 56.0,
                    y0: 40.0,
                    x1: 400.0,
                    y1: 70.0,
                },
                mark: false,
            }],
        )
        .expect("page zero");
        assert!(report.glyphs > 0, "{report:?}");
    }

    #[test]
    fn damaged_fixtures_never_panic_through_redaction_and_the_save() {
        let original = everything();
        let mut rng = Rng(0x00C0_FFEE_D1CE_4003);
        for case in 0..300 {
            let mutated = mutate(&original, &mut rng);
            let result = std::panic::catch_unwind(|| exercise(mutated));
            assert!(result.is_ok(), "case {case} panicked");
            // A rewrite of somebody else's damaged file owns its structure and
            // leaves the rest no worse than it was; a copy of a damaged form
            // the redaction made for a placement owes what the form owes.
            if let Ok(Some((input, output, copies))) = result {
                crate::subset::tests_support::written_support::rewritten(
                    &format!("damaged case {case}, redacted and saved"),
                    &input,
                    crate::subset::tests_support::written_support::Handed::from(output)
                        .with_copies(copies),
                );
            }
        }
    }
}
