//! Font subsetting on rewrite: the embedded programs of a document that
//! already exists, cut down to the glyphs that document still draws.
//!
//! The build side has subsetted since it could embed anything — it knows every
//! glyph it placed, because it placed them. A **rewrite** knows nothing of the
//! kind: the text was written by somebody else, and until this existed a
//! rewrite copied every font program through untouched however little of it
//! the page used.
//!
//! That is two different costs, and the second is the one that matters:
//!
//! - **Size.** A page of Latin text over a CJK face carries tens of megabytes
//!   of glyphs nobody looks at. Measured on the vendored Liberation Serif
//!   Regular, 393 576 bytes: ten characters of it is **29 376** bytes after
//!   this pass, and a page drawing none of it at all is 26 428 — which is not
//!   zero, and should not be, since `cmap`, `hmtx`, `OS/2` and the three
//!   hinting tables are copied through for the readers that interpret them.
//! - **Disclosure.** [`crate::redact`] removes the *text*. It does not remove
//!   the **glyphs**, which sit in the font program exactly as they did before,
//!   and a redacted document whose face is a subset of the characters that
//!   were on the page still names them: a program with `glyf` entries for
//!   nothing but `J`, `o`, `h`, `n`, `S`, `m`, `i`, `t` and `h` says what the
//!   redaction was for. This is the reason the row exists, and it is why a
//!   redaction that must not disclose has to run this afterwards — see
//!   [`apply`].
//!
//! # Which glyphs count as used
//!
//! Every wrong answer here has the same shape: a glyph that turns out to be
//! used and is not in the program any more renders as a **blank or a wrong
//! glyph**, not as an error, and nothing in the file says so. So the rule is
//! to include, and to refuse the whole font wherever inclusion cannot be
//! bounded.
//!
//! Counted as used:
//!
//! | Where the glyph is shown | Why it is counted |
//! | --- | --- |
//! | A page's own content stream | the obvious case |
//! | A form XObject the page draws, at any depth | 8.10: a form's content is the page's content |
//! | A Type 3 glyph procedure entered because its own glyph was shown | 9.6.5 runs the procedure as a content stream, and the text *inside* it is drawn with a font of its own |
//! | A tiling pattern's cell a stream paints with, and a soft mask's group a `gs` sets — each in its own `/Resources` or the scope that painted, and a group in both | 8.7.3.2 and 11.6.5.2: both are content the page draws, and the interpreter runs neither — the renderer paints a cell itself, and this walk's device declines a mask. Until October 2026 neither was walked ([`Unrun`]) |
//! | **Every** appearance stream under an annotation's `/AP` — `/N`, `/D` and `/R`, and every state of each, whatever `/AS` currently selects | 12.5.5: a viewer swaps states on its own. The checkbox that is off today is on tomorrow with no edit to the file, and a subset cut to the state that happened to be selected loses the tick |
//! | An appearance of an annotation whose `/F` says hidden | the flag is a viewer's instruction, not a statement that the stream is dead; clearing it is one bit |
//!
//! Not counted as used, and **not subsetted either** — the font passes through
//! whole, named in [`SubsetReport::untouched`]:
//!
//! - **A font named by a form field's `/DA`**, reached through the AcroForm
//!   `/DR` (12.7.3.3). A `/DA` is not a use, it is a *promise about future
//!   uses*: the field's value can be retyped, and the appearance a viewer
//!   generates for it may draw any character the font has. There is no set to
//!   bound, so there is no subset to take. See
//!   [`UntouchedReason::FieldResource`].
//! - **A font whose scope no walk reached**, including one named only by a
//!   form XObject nothing draws. Its resource dictionary was never
//!   interpreted, so "no glyphs were shown through it" is ignorance rather
//!   than a measurement. See [`UntouchedReason::ScopeNotWalked`].
//! - **A font any of whose shown codes resolved only by 9.6.6.4's closing
//!   guess** — read the code as the glyph index — **or by the glyph name a
//!   `post` table gives**, which a subset does not carry. See
//!   [`crate::resources::Selection`], which carries the argument.
//! - **A font named in a Type 3 font's own `/Resources`**. Table 121 (9.6.5)
//!   runs a procedure in its font's resources, as this engine does, and a
//!   reader that does not read them runs it in the *enclosing* scope. This
//!   walk runs it in the enclosing scope, so a `/F1` inside a procedure is
//!   credited to the enclosing `/F1`, which merely gains glyphs it may not
//!   need, and walks it again in the font's resources for what it draws
//!   through them; the Type 3 font's own `/F1` is left whole rather than
//!   cut to what that second walk shows. See
//!   [`UntouchedReason::Type3Resource`].
//!
//! # When subsetting cannot be done
//!
//! Ruling 2: degrade, do not fail. A program the subsetter refuses — a CFF
//! whose charstrings cannot be renumbered without guessing, a Type 1 program
//! [`tinker_pdf_font::subset_type1`] declines by one of its names, bytes that
//! are none of these — is written through **exactly as it arrived**,
//! because a document that renders is worth more than one that is small. A
//! subset that came out no smaller than the face is refused for the same
//! reason the builder refuses it: the whole face is then both smaller and the
//! one the producer tested.
//!
//! Ruling 10: leniency names what it touched. Every font left whole is in
//! [`SubsetReport::untouched`] with its object, its `/BaseFont`, its size and
//! its reason. A caller redacting a document reads that list to find out
//! whether the disclosure above is still in the file.
//!
//! # How the encoding survives
//!
//! This is where a change of this shape usually goes wrong, and the failure
//! renders as the wrong glyphs rather than as an error.
//!
//! It survives because **[`tinker_pdf_font::subset`] does not renumber**. A
//! dropped glyph becomes a zero-length `loca` entry, not a gap the later
//! glyphs shuffle into, so every glyph index in the file still means what it
//! meant. That makes `/FirstChar`, `/LastChar`, `/Widths`, `/W`, `/DW`,
//! `/Encoding`, `/Differences`, `/CIDToGIDMap` and `/ToUnicode` correct after
//! the cut **because they are unchanged** — and this module changes none of
//! them. `font_dictionaries_are_untouched_except_for_the_subset_tag` pins
//! that: the only keys that move are the three that name the font — and, for
//! a Type 1 program, its descriptor's `/CharSet`, below.
//!
//! Three things do have to move, and all three are about the *name*:
//!
//! - `/BaseFont` on the font dictionary gains 9.6.4's six-letter tag and plus
//!   sign, from [`tinker_pdf_cos::subset_tag`] — the same function the builder
//!   names its subsets with, so a document built here and the same document
//!   rewritten here cannot disagree about what a subset of one face is called.
//!   A tag already there is **replaced**, not stacked: the old one named a
//!   different set of glyphs.
//! - `/BaseFont` on a composite font's descendant, which is the face's own name
//!   where the composite font's has that of its CMap after it, as it has over a
//!   CFF (9.7.6.2): `Face` under `Face-Identity-H`.
//! - `/FontName` in the descriptor, which 9.8.1 requires to be the name of the
//!   dictionary that has it: the descendant's, for a composite font.
//!
//! And one thing about the stream: `/Length1` is the *decoded* length of a
//! `/FontFile2` program (Table 126), so it is rewritten to the subset's
//! length. A `/FontFile3` has no `/Length1` — its `/Subtype` is what says what
//! the bytes are — so a stale one is dropped rather than carried. A
//! `/FontFile` program's `/Length1`, `/Length2` and `/Length3` are its
//! subset's clear text, encrypted portion and trailer (ISO 32000-2 Table
//! 125), and a descriptor that lists the face's glyphs in `/CharSet` (Table
//! 120) has it rewritten to the subset's names, or dropped where a name
//! cannot be written as one (`docs/design/subsetting.md`).
//!
//! # A Type 1 program converted, when asked
//!
//! [`crate::write::SaveOptions::type1`] set to
//! [`crate::write::Type1Programs::Convert`] has the pass rewrite each Type 1
//! program it cuts as a CFF (`docs/design/subsetting.md`, *When a save
//! converts*): [`tinker_pdf_font::type1_to_cff`] converts it, every code the
//! pages show through its fonts is read again through a CFF program's route
//! ([`crate::resources::cff_glyph`]) and must reach the glyph the Type 1
//! program drew, and [`tinker_pdf_font::subset_cff`] cuts it to the glyphs
//! drawn. The stream is then `/FontFile3 /Subtype /Type1C`, its `/Length1` to
//! `/Length3` dropped, each descriptor naming it under `/FontFile3`, its
//! `/CharSet` kept — the CFF still names every glyph the program named — and
//! [`Subsetted::converted`] says so. A program the converter refuses, one a
//! code would draw otherwise through the CFF's route, and one whose cut comes
//! out no smaller than the Type 1 program are cut as Type 1 programs instead,
//! and named in [`SubsetReport::unconverted`] with the reason. Nothing is
//! converted by default.
//!
//! # Extending a subset
//!
//! [`extend`] runs the cut the other way, for an editor adding text over a
//! subset font (`docs/design/subsetting.md`, *Extension*): handed the
//! face the program was cut from — which [`tinker_pdf_font::extend_subset`]'s
//! source test proves — it writes the face cut to the subset's glyphs and the
//! ones asked for over the program, every glyph the subset kept drawing as it
//! did, under a new subset tag on every font that names the program. A
//! subset this module wrote extends in place, since no cut renumbers.
//!
//! # Type 3 fonts
//!
//! A Type 3 font has no program (9.6.5): each glyph is a content stream in
//! `/CharProcs`, and those streams are the font's outlines — a face of
//! procedures for nothing but `J`, `o`, `h` and `n` names them as plainly as
//! a `glyf` does — and can show text and draw images besides. A redaction
//! that removes a Type 3 glyph's use leaves its procedure in the font
//! ([`crate::redact`]'s "A Type 3 glyph's procedure" says why), so until
//! October 2026 a procedure that showed the covered words still said them in
//! the file after the default save, and [`crate::SubsetOutcome::removed`]
//! said nothing of it.
//!
//! So the same pass **empties every procedure nothing the document shows
//! runs**, writing `0 0 d0` over the stream in place, and leaves the font
//! dictionary — `/CharProcs`, `/Encoding`, `/Widths` — exactly as it was, for
//! the reason a program is cut without renumbering: every name and code in
//! the file still means what it meant. Which procedures run is learned where
//! the interpreter asks for one: [`Recorded`] wraps the walk's scope and
//! writes down every `(font, code)` [`FontSource::type3_glyph`] answers,
//! since a Type 3 glyph is run rather than shown and no device hears of it.
//! The rules are this module's, toward inclusion: a procedure is kept for
//! **every** name `/Differences` gives a shown code, not only the first one
//! this engine draws; a stream two fonts share is kept if either keeps it;
//! and a font is left whole, in [`SubsetReport::type3_untouched`], for the
//! reasons a program is — no walked scope names it, the AcroForm `/DR` does,
//! a Type 3 font's own `/Resources` does, or it has no object. A font left
//! whole makes [`crate::SubsetOutcome::removed`] `false`, as a program left
//! whole does.
//!
//! A code is shown whether or not this engine ran its procedure. One it
//! could not run — no `/FontMatrix`, which this engine needs six numbers of
//! and another reader defaults; a procedure that does not decode here — is
//! drawn as an ordinary glyph instead, and that glyph is counted too, so its
//! procedure is kept for the reader that does run it. A shown code
//! `/Differences` gives **no** name reaches no procedure this pass can name,
//! and a reader may find one through a base encoding, so the font is left
//! whole as [`UntouchedReason::CodeNotMapped`]. Until October 2026 only a
//! procedure this engine ran counted, and every procedure of a font without
//! a `/FontMatrix` was emptied though its glyphs were on the page.
//!
//! # One program, two font dictionaries
//!
//! Two font dictionaries may point at the same `/FontFile2`. Subsetting it for
//! one of them would take the other's glyphs away, so the unit of work here is
//! the **program stream**, not the font dictionary: every font in the document
//! that names a given stream is found first, their glyph sets are unioned, and
//! the stream is left whole if any one of those fonts is one this module will
//! not bound. That sweep is also what makes [`UntouchedReason::ScopeNotWalked`]
//! sayable at all, since it is the only place the document's fonts are
//! enumerated rather than reached.
//!
//! **Two streams that hold one program are one program as well.** A page
//! brought in from another document ([`DocumentEditor::import_page`]) brings a
//! copy of all it reaches, so two pages of one document bring each of its
//! faces twice; cut each to what its own page draws, they would be two
//! programs where the document they came from has one. Every font of theirs
//! names the first of the streams, the others go, and
//! [`SubsetReport::joined`] names them ([`join_equal`]).
//!
//! # Several programs of one face made one, when asked
//!
//! Documents that were each cut from one face and then merged hold a program
//! for each of them, and no two of those are the same.
//! [`crate::write::SaveOptions::unify_fonts`] has the pass make one of them
//! (`docs/design/optimisation.md`, *One face, several programs*): programs in
//! one format whose fonts state one name but for the subset tag are tried
//! together ([`tinker_pdf_font::Union`]), and are one where every glyph that is
//! drawn is described the same and every code a page shows finds the glyph it
//! found. The codes are those the walk records. What stays apart is cut by
//! itself, as every program is without the option, and
//! [`SubsetReport::apart`] says why.
//!
//! # The recording device, and the one thing it did not give this walk
//!
//! [`tinker_pdf_content::record`] was promoted out of the interpreter's test
//! module as a prerequisite, and its own documentation names six consumers it
//! was promoted for. This is the first of them to land, so the fit is reported
//! rather than assumed.
//!
//! It fits. The walk is [`interpret`] once into a [`RecordingDevice`] and one
//! pass over [`RecordingDevice::events`]; no second interpreter, no device of
//! its own, nothing derived.
//!
//! What did **not** fit is [`Capture::GLYPHS`], the preset that module
//! introduced *for this consumer* — "a `(font_id, code)` pair per glyph, with
//! no state copy and no path, image or bracketing event recorded at all". The
//! bracketing events are exactly what this cannot do without.
//! [`tinker_pdf_content::Glyph::font_id`] is the interned **resource name**,
//! and a resource name is scope-relative: a form XObject with its own
//! `/Resources` may bind `/F1` to a different font from the page that drew it,
//! and the two then carry the same id. Without [`Event::BeginForm`] and
//! [`Event::EndForm`] there is no way to say which `/F1` a glyph meant, and
//! the glyphs of one font would be credited to another — which drops the
//! glyphs the other font needs. So this walk runs under `text` **and**
//! `structure`, and pays for the form brackets.
//!
//! That is a finding about `Capture::GLYPHS` rather than about this module:
//! the preset is right for the other glyph-only consumer that module names,
//! inferred reading order, which wants glyphs in document order and never asks
//! which dictionary a font came from. It is wrong for this one, and the name
//! does not say so. It is left as it is here — renaming a public constant is
//! not this row's change — and the divergence is written down so that the next
//! consumer reading "what the glyph-usage walk that subsetting wants needs"
//! knows it is one preset short.
//!
//! # What is adjudicated, and what is only self-consistency
//!
//! Stated plainly because the distinction is the point (ruling 13):
//!
//! - The **font program** every test cuts down is third-party: Liberation
//!   Serif Regular, the vendored face `bundled-fonts` embeds, read from
//!   `crates/tinker-pdf-font/data/liberation/`. Which of its glyphs are
//!   composite, what they are built from, and where `loca` puts them are
//!   facts about that face and not about anything written here — which is why
//!   `the_components_of_a_shown_composite_glyph_survive` asks the face which
//!   glyph `é` is and which glyphs it is made of rather than asserting a
//!   number. A fixture face written here could be made to pass a subsetter
//!   that drops components; this one cannot.
//! - The **document** around it is this engine's own writer, and that is only
//!   a container: what is being tested is the cut, not the file format. The
//!   claim a self-built document cannot support — "a real producer's encoding
//!   survives this" — is not made here. The corpus-wide version of it belongs
//!   with `crates/tinker-pdf/tests/cff_subset_census.rs`, which already walks
//!   every embedded program in the fetched corpora, and this row does not add
//!   it.
//! - The **render-identical** assertion compares this engine's raster of the
//!   original against this engine's raster of the rewrite. That is
//!   self-consistency, and it is worth having for exactly one thing: it is
//!   sensitive to a glyph that went missing, which is the failure this module
//!   can cause. It says nothing about whether either raster is right.
//! - The **disclosure** assertion — that a removed character's outline is not
//!   in the output — is a statement about bytes in a file, read back through
//!   the program's own `loca` and `glyf`. Measured: a two-line page over the
//!   whole face is 395 534 bytes with the redaction alone and **30 301** with
//!   this pass after it, the program itself 393 576 down to 28 332, and the
//!   six redacted letters' outlines are not among what is left.

pub(crate) mod standard_14;
mod unify;

#[cfg(feature = "html")]
pub(crate) use unify::{face_of as outlines_of, selected};

pub use standard_14::{DroppedProgram, KeptProgram, KeptReason, Standard14Report};

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use tinker_pdf_content::record::{Capture, Event, RecordingDevice};
use tinker_pdf_content::{interpret, FontSource, Matrix};
use tinker_pdf_cos::appearance::streams_of;
use tinker_pdf_cos::{
    font as cos_font, subset_tag, Coder, CosDocument, Dict, DocumentEditor, Name, ObjRef, Object,
    PdfString, Resolve, StreamData,
};

use crate::resources::{Operation, PageResources};
use crate::stats::{Counter, Work};
use crate::Parallelism;

/// Why a Type 1 program is not made one of CFF, why programs are not made one,
/// and why a subset is not given another glyph, as this pass's reasons say it.
pub use tinker_pdf_font::{ExtendRefusal, Type1CffRefusal, UnionRefusal};

/// How many objects the font sweep will look at.
///
/// A document whose cross-reference table claims millions of objects is a
/// document this pass must still return from (ruling 1). Reached only by a
/// file that is lying about its size, since the sweep is one dictionary read
/// per entry.
pub(crate) const MAX_SWEPT_OBJECTS: usize = 1 << 21;

/// Why a font's program was written through whole (ruling 10).
///
/// Not [`tinker_pdf_cos::SubsetRefusal`], and the difference is the point:
/// that enum is the *builder's*, and a builder meets only encodings it wrote
/// itself, so its three reasons are all about the program's bytes. A rewrite
/// meets encodings somebody else wrote, and most of the reasons below are
/// about the document rather than the face.
///
/// Whether a font that stayed as it was is one that somebody can do something about:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{subset, UntouchedReason};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_embedded_font(b"F", b"TwoColours", &face);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A"));
/// # let document = Document::open(builder.finish())?;
/// let what_to_do = |reason: UntouchedReason| match reason {
///     UntouchedReason::FieldResource => Some("Fill in the form for good."),
///     UntouchedReason::NoFontNamesIt => Some("Leave out what nothing leads to."),
///     _ => None,
/// };
/// let report = subset::apply(&mut document.editor());
/// assert_eq!(report.untouched[0].reason, UntouchedReason::SubsetNotSmaller);
/// assert_eq!(what_to_do(report.untouched[0].reason), None);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UntouchedReason {
    /// [`tinker_pdf_font::subset`] or [`tinker_pdf_font::subset_type1`]
    /// would not rebuild the program: a CFF whose charstrings cannot be
    /// renumbered without guessing, a Type 1 program refused by one of
    /// `Type1Refusal`'s names, or bytes that are no sfnt, CFF or Type 1
    /// program.
    ///
    /// Remedy: none is needed: the document is right, and larger. Embed the
    /// font again from a whole copy to have it cut down.
    ProgramNotRebuildable,
    /// The subset came out no smaller than the face, so the face — which is
    /// both smaller and the one the producer tested — is what goes in.
    ///
    /// Remedy: none is needed: the font was cut down already.
    SubsetNotSmaller,
    /// Some code shown through this font resolved to a glyph only by 9.6.6.4's
    /// closing guess, so which glyphs the file needs is not something this
    /// build can state; or only by the name the program's `post` table gives
    /// the glyph, which a subset does not carry, so that a reader of it would
    /// be left the guess. For a Type 3 font (9.6.5): a shown code its
    /// `/Differences` gives no name, so which procedure a reader runs for it
    /// is a guess too.
    ///
    /// Remedy: none is needed: the document is right, and larger.
    CodeNotMapped,
    /// A form field's `/DA` may draw this font at any character the field is
    /// ever given (12.7.3.3), so there is no set of glyphs to bound.
    ///
    /// Remedy: flatten the form to have its font cut down. Until then the field
    /// can take any letter.
    FieldResource,
    /// No walked resource dictionary named this font, so nothing was measured
    /// about it — a font reached only from a form XObject nothing draws, or
    /// from a scope this pass never opened. Every font, when the editor's
    /// state could not be viewed as a document to walk ([`apply`]).
    ///
    /// Remedy: none is needed: no page draws with the font, and it stays as it
    /// is. Take it out of the resources that name it, where nobody wants it.
    ScopeNotWalked,
    /// A Type 3 font's own `/Resources` names this font (9.6.5, Table 121):
    /// a procedure is run in its font's resources by this engine and in the
    /// enclosing scope by a reader that does not read them, and the walk
    /// credits the enclosing scope's fonts with what it shows, so this one is
    /// left whole.
    ///
    /// Remedy: none is needed: the document is right, and larger.
    Type3Resource,
    /// The font is written directly into a resource dictionary rather than by
    /// reference, so there is no object for a rewrite to address.
    ///
    /// Remedy: have the program that made the document write the font as an
    /// object of its own.
    NotAnObject,
    /// A `/FontDescriptor` embeds the program and **no font dictionary in the
    /// document names that descriptor**, so there is no font, no encoding and
    /// no glyph usage — nothing to subset it against.
    ///
    /// It is reported rather than passed over because a rewrite keeps it:
    /// unreferenced objects survive a `Rewrite` unless `garbage_collect` is
    /// asked for, so the file that comes out still carries every outline the
    /// program has. A caller reading this list for disclosure has to see it,
    /// and until the corpus census looked, nothing said it was there — 73
    /// programs across eight documents of the fetched corpora.
    ///
    /// Remedy: leave out what nothing leads to with
    /// `WriteOptions::garbage_collect`.
    NoFontNamesIt,
}

impl core::fmt::Display for UntouchedReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            UntouchedReason::ProgramNotRebuildable => "the font program cannot be rebuilt",
            UntouchedReason::SubsetNotSmaller => "the subset is no smaller than the face",
            UntouchedReason::CodeNotMapped => {
                "a code shown through it selects a glyph by nothing a subset keeps (9.6.5.4, 9.6.5)"
            }
            UntouchedReason::FieldResource => {
                "a form field's /DA may draw it at any character (12.7.3.3)"
            }
            UntouchedReason::ScopeNotWalked => "no walked resource dictionary names it",
            UntouchedReason::Type3Resource => "a Type 3 font's own /Resources names it (9.6.5)",
            UntouchedReason::NotAnObject => "it is written directly into a resource dictionary",
            UntouchedReason::NoFontNamesIt => "no font dictionary in the document names it",
        })
    }
}

/// One font program written through whole, and why (ruling 10).
///
/// A line for each font that was not made smaller:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{subset, Untouched};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_embedded_font(b"F", b"TwoColours", &face);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A"));
/// # let document = Document::open(builder.finish())?;
/// let report = subset::apply(&mut document.editor());
/// let lines: Vec<String> = report.untouched.iter().map(Untouched::to_string).collect();
/// // The document was made with no more of the font than its one letter.
/// assert!(lines[0].ends_with("the subset is no smaller than the face"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Untouched {
    /// The stream the program is in — or, in
    /// [`SubsetReport::type3_untouched`], the Type 3 font dictionary, which
    /// has no program; for one written directly into a resource dictionary,
    /// which has no object either, its first procedure.
    pub program: ObjRef,
    /// The `/BaseFont` of the first font dictionary that names it, as written.
    pub base_font: String,
    /// How many bytes the program carries, which is the size a subset would
    /// have been measured against.
    pub bytes: usize,
    /// Why.
    pub reason: UntouchedReason,
}

impl core::fmt::Display for Untouched {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "/{} left whole ({} bytes): {}",
            self.base_font, self.bytes, self.reason
        )
    }
}

/// One font program that was cut down.
///
/// The font that gave most of what a document lost:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{subset, Subsetted};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.set_subset_fonts(false);
/// # builder.add_embedded_font(b"F", b"TwoColours", &face);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A"));
/// # let document = Document::open(builder.finish())?;
/// let report = subset::apply(&mut document.editor());
/// let gave = |font: &&Subsetted| font.before - font.after;
/// let most = report.subsetted.iter().max_by_key(gave).ok_or("none was cut")?;
/// assert!(most.base_font.ends_with("+TwoColours") && most.glyphs == 1 && gave(&most) > 0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Subsetted {
    /// The stream the program is in.
    pub program: ObjRef,
    /// The `/BaseFont` it is now written with, subset tag included.
    pub base_font: String,
    /// How many bytes the program carried before.
    pub before: usize,
    /// How many it carries now.
    pub after: usize,
    /// How many glyphs were asked for, before the subsetter's own closure over
    /// composite components and `.notdef`.
    pub glyphs: usize,
    /// Whether the program was a Type 1 program the save rewrote as CFF,
    /// `/FontFile3 /Subtype /Type1C` now (`SaveOptions::type1`), its sizes
    /// the Type 1 program's and the cut CFF's.
    pub converted: bool,
}

/// A Type 1 program [`crate::write::Type1Programs::Convert`] asked to convert
/// that stays a Type 1 program, cut as one (`docs/design/subsetting.md`,
/// *When a save converts*).
///
/// A font of the old kind that a save was asked to write as one of the new, and did not:
///
/// ```
/// use tinker_pdf::subset::{Unconverted, UnconvertedReason};
/// use tinker_pdf::ObjRef;
///
/// let font = Unconverted {
///     program: ObjRef::new(9, 0),
///     base_font: "HarbourSans".to_string(),
///     reason: UnconvertedReason::DrawsAnotherGlyph,
/// };
/// assert!(font.to_string().starts_with("/HarbourSans kept Type 1: a code shown through it"));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Unconverted {
    /// The stream the program is in.
    pub program: ObjRef,
    /// The `/BaseFont` of the first font dictionary that names it, as
    /// written.
    pub base_font: String,
    /// Why.
    pub reason: UnconvertedReason,
}

/// Why a Type 1 program stayed one when the save was asked to convert it.
///
/// Whether a font that stays as it is is at fault, or there was only nothing to gain:
///
/// ```
/// use tinker_pdf::subset::UnconvertedReason;
///
/// let is_at_fault = |reason: UnconvertedReason| matches!(reason, UnconvertedReason::Refused(_));
/// assert!(!is_at_fault(UnconvertedReason::NotSmaller));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UnconvertedReason {
    /// [`tinker_pdf_font::type1_to_cff`] refused it, by name.
    Refused(Type1CffRefusal),
    /// A code a page shows through one of its fonts reaches another glyph
    /// through a CFF program's route — the document's name, then the
    /// program's built-in encoding, then the Standard encoding's name — than
    /// the Type 1 program drew by its text, so the converted font would draw
    /// another page.
    ///
    /// Remedy: none is needed: the document keeps the Type 1 program, which
    /// draws the page as it was.
    DrawsAnotherGlyph,
    /// One of its fonts was shown more distinct codes than the walk records,
    /// or could not be read, so not every code could be read again.
    ///
    /// Remedy: none is needed: the document keeps the Type 1 program, which
    /// draws the page as it was.
    CodesUnchecked,
    /// The CFF subsetter declined the converted program, or its cut came out
    /// no smaller than the Type 1 program.
    ///
    /// Remedy: none is needed: the document is as small as it gets.
    NotSmaller,
}

impl core::fmt::Display for UnconvertedReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            UnconvertedReason::Refused(why) => write!(f, "the converter refused it: {why}"),
            UnconvertedReason::DrawsAnotherGlyph => f.write_str(
                "a code shown through it reaches another glyph through a CFF program's route",
            ),
            UnconvertedReason::CodesUnchecked => {
                f.write_str("not every code shown through it could be read again")
            }
            UnconvertedReason::NotSmaller => {
                f.write_str("the converted cut is no smaller than the Type 1 program")
            }
        }
    }
}

impl core::fmt::Display for Unconverted {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "/{} kept Type 1: {}", self.base_font, self.reason)
    }
}

/// One Type 3 font whose unused glyph procedures were emptied (9.6.5).
///
/// A Type 3 font has no program to cut: its glyphs are content streams in
/// `/CharProcs`, one per glyph name, and they disclose what the outlines of
/// an embedded face do — and more, since a procedure can show text. So the
/// pass empties every procedure no glyph the document shows still runs, in
/// place, and leaves the font dictionary as it was ("Type 3 fonts").
///
/// A font whose letters are drawings, the ones that no page shows taken out of it:
///
/// ```
/// # use tinker_pdf::Document;
/// use tinker_pdf::{subset, Type3Subsetted};
///
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R
/// #   /Resources << /Font << /F 5 0 R >> >> >> endobj
/// # 4 0 obj << /Length 33 >> stream
/// # BT /F 12 Tf 20 20 Td (AAA) Tj ET
/// # endstream endobj
/// # 5 0 obj << /Type /Font /Subtype /Type3 /FontBBox [0 0 10 10] /FontMatrix [0.1 0 0 0.1 0 0]
/// #   /FirstChar 65 /LastChar 66 /Widths [10 10] /Resources << >>
/// #   /Encoding << /Differences [65 /sail /wave] >>
/// #   /CharProcs << /sail 6 0 R /wave 7 0 R >> >> endobj
/// # 6 0 obj << /Length 33 >> stream
/// # 10 0 0 0 10 10 d1 0 0 m 5 9 l h f
/// # endstream endobj
/// # 7 0 obj << /Length 33 >> stream
/// # 10 0 0 0 10 10 d1 0 2 m 9 2 l h f
/// # endstream endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// let mut editor = Document::open(&file[..])?.editor();
/// let report = subset::apply(&mut editor);
/// let signs: &Type3Subsetted = report.type3.first().ok_or("it has no such font")?;
/// assert_eq!((signs.kept, signs.emptied), (1, 1));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Type3Subsetted {
    /// The font dictionary.
    pub font: ObjRef,
    /// Its `/BaseFont`, or its `/Name` when it has none, as written; empty
    /// when it has neither, which 9.6.5 permits.
    pub base_font: String,
    /// How many bytes its procedures carried before, decoded.
    pub before: usize,
    /// How many they carry now.
    pub after: usize,
    /// How many procedures were left as they were: one a shown glyph runs,
    /// or one whose stream another font keeps or leaves whole.
    pub kept: usize,
    /// How many were emptied.
    pub emptied: usize,
}

/// One stream that held a program another stream holds, or one that is part of
/// the program another holds now ([`crate::write::SaveOptions::unify_fonts`]),
/// and is gone: the fonts that named it name the other.
///
/// How much a document that was put together from others had twice:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::subset::Joined;
/// use tinker_pdf::write::{save, SaveOptions};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let part = |text: &str| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_embedded_font(b"F", b"TwoColours", &face);
/// #     builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, text));
/// #     Document::open(builder.finish())
/// # };
/// # let (first, second) = (part("A")?, part(" ")?);
/// let mut editor = first.editor();
/// editor.import_page(second.cos(), 0, 1).ok_or("it has no page")?;
/// let options = SaveOptions { unify_fonts: true, ..SaveOptions::default() };
/// let saved = save(&mut editor, &options);
/// let report = saved.fonts.report().ok_or("the fonts were not looked at")?;
/// let twice: usize = report.joined.iter().map(|font: &Joined| font.bytes).sum();
/// assert!(twice > 0 && report.apart.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Joined {
    /// The stream there was.
    pub program: ObjRef,
    /// The stream its fonts draw from now, which [`SubsetReport::subsetted`]
    /// or [`SubsetReport::untouched`] names.
    pub into: ObjRef,
    /// The `/BaseFont` of the first font dictionary that named it, as written.
    pub base_font: String,
    /// How many bytes it carried.
    pub bytes: usize,
}

/// A program whose fonts go by the name of others', and that
/// [`crate::write::SaveOptions::unify_fonts`] made one with none of them. It is
/// cut by itself.
///
/// Two faces that go by one name, in a document that was put together from others, which stay
/// two fonts:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::subset::Apart;
/// use tinker_pdf::write::{save, SaveOptions};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut newer = face.clone();
/// # newer[355] = 90; // Where its letter begins.
/// # let part = |face: &[u8]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_embedded_font(b"F", b"TwoColours", face);
/// #     builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A"));
/// #     Document::open(builder.finish())
/// # };
/// # let (first, second) = (part(&face)?, part(&newer)?);
/// let mut editor = first.editor();
/// editor.import_page(second.cos(), 0, 1).ok_or("it has no page")?;
/// let options = SaveOptions { unify_fonts: true, ..SaveOptions::default() };
/// let saved = save(&mut editor, &options);
/// let report = saved.fonts.report().ok_or("the fonts were not looked at")?;
/// let lines: Vec<String> = report.apart.iter().map(Apart::to_string).collect();
/// assert!(lines[0].ends_with("+TwoColours stays apart: one code finds another glyph in each"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Apart {
    /// The stream the program is in.
    pub program: ObjRef,
    /// The `/BaseFont` of the first font dictionary that names it, as written.
    pub base_font: String,
    /// Why, by the first reason that was met.
    pub reason: ApartReason,
}

/// Why a program is one with no other of its face's name.
///
/// Whether two documents had two faces under one name, or there was only nothing to gain:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::subset::ApartReason;
/// use tinker_pdf::write::{save, SaveOptions};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut newer = face.clone();
/// # newer[355] = 90; // Where its letter begins.
/// # let part = |face: &[u8]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_embedded_font(b"F", b"TwoColours", face);
/// #     builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "A"));
/// #     Document::open(builder.finish())
/// # };
/// # let (first, second) = (part(&face)?, part(&newer)?);
/// # let mut editor = first.editor();
/// # editor.import_page(second.cos(), 0, 1).ok_or("it has no page")?;
/// # let options = SaveOptions { unify_fonts: true, ..SaveOptions::default() };
/// # let saved = save(&mut editor, &options);
/// let are_two_faces = |reason: ApartReason| {
///     matches!(reason, ApartReason::Refused(_) | ApartReason::DrawsAnotherGlyph)
/// };
/// let report = saved.fonts.report().ok_or("the fonts were not looked at")?;
/// assert!(report.apart.iter().all(|font| are_two_faces(font.reason)));
/// assert!(!are_two_faces(ApartReason::NotSmaller));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ApartReason {
    /// [`tinker_pdf_font::Union`] refused it, by name.
    Refused(UnionRefusal),
    /// It is a Type 1 program, which is made one with others as a CFF, and
    /// [`tinker_pdf_font::type1_to_cff`] refused it, by name.
    Unconverted(Type1CffRefusal),
    /// A code that a page shows would find another glyph in the one program.
    ///
    /// Remedy: none is needed: the font stays by itself, and the document is
    /// right.
    DrawsAnotherGlyph,
    /// One of its fonts was shown more distinct codes than the walk records, or
    /// a code finds no glyph the font states, so not every code could be asked
    /// of the one program.
    ///
    /// Remedy: none is needed: the font stays by itself, and the document is
    /// right.
    CodesUnchecked,
    /// The one program is no smaller than the programs cut each by itself.
    ///
    /// Remedy: none is needed: the document is as small as it gets.
    NotSmaller,
}

impl core::fmt::Display for ApartReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ApartReason::Refused(why) => write!(f, "{why}"),
            ApartReason::Unconverted(why) => write!(f, "the converter refused it: {why}"),
            ApartReason::DrawsAnotherGlyph => {
                f.write_str("a code shown through it would find another glyph in one program")
            }
            ApartReason::CodesUnchecked => {
                f.write_str("not every code shown through it could be asked of one program")
            }
            ApartReason::NotSmaller => f.write_str("one program would be no smaller"),
        }
    }
}

impl core::fmt::Display for Apart {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "/{} stays apart: {}", self.base_font, self.reason)
    }
}

/// What a subsetting pass did.
///
/// Whether anybody could still take a letter out of a document's fonts that it does not show:
///
/// ```
/// use tinker_pdf::{ObjRef, SubsetReport, Untouched, UntouchedReason};
///
/// let is_tight = |report: &SubsetReport| {
///     let cut_already = |font: &Untouched| font.reason == UntouchedReason::SubsetNotSmaller;
///     report.untouched.iter().chain(&report.type3_untouched).all(cut_already)
/// };
/// let mut report = SubsetReport::default();
/// assert!(is_tight(&report), "it has no fonts at all");
/// report.untouched.push(Untouched {
///     program: ObjRef::new(9, 0),
///     base_font: "HarbourSans".to_string(),
///     bytes: 90_000,
///     reason: UntouchedReason::FieldResource,
/// });
/// assert!(!is_tight(&report), "a field of its form may need every letter");
/// assert_eq!((report.bytes_before(), report.bytes_after()), (90_000, 90_000));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubsetReport {
    /// Every program cut down, in object order.
    pub subsetted: Vec<Subsetted>,
    /// Every program written through whole, in object order (ruling 10).
    ///
    /// **Not an error list.** A document of standard-14 fonts embeds nothing
    /// and reports nothing here; a document whose every face is already a
    /// tight subset reports every one of them, and is right to.
    pub untouched: Vec<Untouched>,
    /// Every Type 3 font whose procedures were measured against the glyphs
    /// the document shows, in object order — those whose every procedure is
    /// still run included, with nothing emptied.
    pub type3: Vec<Type3Subsetted>,
    /// Every Type 3 font whose procedures were all left as they were, and
    /// why, in object order: [`Untouched::program`] is the font dictionary,
    /// since a Type 3 font has no program stream, and [`Untouched::bytes`] the
    /// procedures' total.
    ///
    /// A list of its own rather than more of [`SubsetReport::untouched`],
    /// whose every entry is a program stream and is read as one; a non-empty
    /// one is what makes [`crate::SubsetOutcome::removed`] `false` for the
    /// same reason an untouched program does — its procedures are in the
    /// file.
    pub type3_untouched: Vec<Untouched>,
    /// Every Type 1 program the save was asked to convert to CFF that it cut
    /// as a Type 1 program instead, and why, in object order. Empty unless
    /// [`crate::write::Type1Programs::Convert`] asked; a program left whole is
    /// in [`SubsetReport::untouched`] and is not converted either.
    pub unconverted: Vec<Unconverted>,
    /// Every stream whose program another holds too, or holds as a part of its
    /// own, and whose fonts name that one now, in object order. It is in no other
    /// list, and not in the file.
    pub joined: Vec<Joined>,
    /// Every program that was tried with others of its face's name and is one
    /// with none of them, or that could not be tried, in object order. One that
    /// those left with nothing to be tried with is not named. Empty unless
    /// [`crate::write::SaveOptions::unify_fonts`] asked; such a program is in
    /// [`SubsetReport::subsetted`] or [`SubsetReport::untouched`] as well.
    pub apart: Vec<Apart>,
}

impl SubsetReport {
    /// How many bytes of font program the document carried before, a Type 3
    /// font's procedures counted as its program.
    #[must_use]
    pub fn bytes_before(&self) -> usize {
        self.subsetted.iter().map(|s| s.before).sum::<usize>()
            + self.untouched.iter().map(|u| u.bytes).sum::<usize>()
            + self.joined.iter().map(|j| j.bytes).sum::<usize>()
            + self.type3.iter().map(|t| t.before).sum::<usize>()
            + self.type3_untouched.iter().map(|u| u.bytes).sum::<usize>()
    }

    /// How many it carries now.
    #[must_use]
    pub fn bytes_after(&self) -> usize {
        self.subsetted.iter().map(|s| s.after).sum::<usize>()
            + self.untouched.iter().map(|u| u.bytes).sum::<usize>()
            + self.type3.iter().map(|t| t.after).sum::<usize>()
            + self.type3_untouched.iter().map(|u| u.bytes).sum::<usize>()
    }
}

/// Cuts every embedded font program down to the glyphs the document draws.
///
/// Whole-document, and it has to be: a font used on page two must keep page
/// two's glyphs however thoroughly page one was redacted, so there is no
/// per-page form of this operation that is not wrong.
///
/// **Run it after every other edit.** It walks the document as the editor now
/// has it — [`DocumentEditor::view`], not the file — so a redaction applied
/// first is a redaction this sees, and the glyphs it removed are glyphs this
/// drops. Run the other way round, it would keep exactly what the redaction
/// was for.
///
/// The view is the whole of the editor's state, not only its rewritten
/// streams: the editor's page order, a page it inserted, and every object it
/// allocated resolve in it, at the numbers the editor gave them. That is what
/// lets the walk enter the **copy of a form** a redaction makes for a
/// placement cut differently from the others ([`crate::redact`]'s
/// "A form drawn twice"): the copy is an object the file never had, named by
/// a resource the file's page never carried, and a glyph drawn only there is
/// a glyph this must keep. Until September 2026 the walk resolved names
/// through the file and substituted the editor's bytes for a stream the
/// editor had rewritten — which saw a form rewritten in place and could not
/// see a copy at all.
///
/// A view that cannot be built — the editor's own update failing to reopen,
/// which is a defect rather than a property of the input — walks nothing, and
/// every program is then written through whole as
/// [`UntouchedReason::ScopeNotWalked`]: the rule here is to include.
///
/// **Save with [`tinker_pdf_cos::WriteMode::Rewrite`]** if the removal has to
/// be real. An incremental save appends, leaving the original program's bytes
/// in the file where anyone scanning it finds them — the same caveat
/// [`crate::redact`] carries, for the same reason.
///
/// **Each stream is decoded once a pass.** The walk and the cut are one
/// operation, whose decoded streams every scope of the walk reads through,
/// keyed by the stream's reference in the view: a program every page draws,
/// its CMaps, a form, a Type 3 procedure, a tiling cell and an appearance are
/// decoded by the first page that reads them, and the cut reads each program
/// the walk read from what the walk decoded. A stream the editor has itself
/// written or deleted ([`DocumentEditor::has_changed`]) — a program this pass
/// has cut, a procedure it has emptied — is read from the editor, never from
/// what was decoded.
///
/// On an editor [`DocumentEditor::count_work`] asked to count, the pass counts
/// into its tally: the page tree's walk, the font dictionaries and forms'
/// scopes each page's scope reads, and every stream it decodes — the content
/// it walks, each program its scopes read glyphs from, and each program it
/// cuts that the walk did not read.
///
/// The fonts of a document cut to the letters that it shows, before it is saved in a way of the
/// program's own:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::subset;
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.set_subset_fonts(false);
/// # builder.add_embedded_font(b"F", b"TwoColours", &face);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, " "));
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// let report = subset::apply(&mut editor);
/// assert_eq!(report.subsetted.len(), 1);
/// assert!(report.bytes_after() < report.bytes_before());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn apply(editor: &mut DocumentEditor) -> SubsetReport {
    let _entry = editor.enter("subset::apply");
    let work = editor.work().cloned();
    apply_counting(
        editor,
        work.as_ref(),
        Parallelism::Serial,
        &BTreeSet::new(),
        Asked::default(),
    )
}

/// What a save asks of the pass beside the cut.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Asked {
    /// [`crate::write::Type1Programs::Convert`]: each Type 1 program cut is
    /// rewritten as CFF where its every shown code reaches the same glyph that
    /// way (*A Type 1 program converted, when asked*).
    pub(crate) convert: bool,
    /// [`crate::write::SaveOptions::unify_fonts`].
    pub(crate) unify: bool,
    /// What the file's streams are compressed with, where they are, for which
    /// the pass measures what is smaller.
    pub(crate) coder: Option<Coder>,
}

impl Asked {
    /// How many bytes the file has of a stream of `bytes`.
    fn stored(self, bytes: &[u8]) -> usize {
        match self.coder {
            Some(coder) => coder.code(bytes).0.len(),
            None => bytes.len(),
        }
    }
}

/// [`apply`], counting into `work` when the operation is counting — the save
/// door's tally, which is the editor's when it is counting and the save's own
/// when it is not — and walking the pages on the threads `parallelism` names
/// ([`collect`]).
///
/// `written` is the programs the save door's embedding pass wrote over this
/// editor (`crate::embed`, `docs/design/font-embedding.md`): faces it has cut
/// to the glyphs drawn already, which this passes over and does not report.
/// Cut again they would come out no smaller, and be named
/// [`UntouchedReason::SubsetNotSmaller`] in a report on the document's own
/// programs. Every other caller hands an empty set.
///
/// The walk records the codes a page shows where what is `asked` is checked by
/// them: the conversion of a Type 1 program and the joining of several.
pub(crate) fn apply_counting(
    editor: &mut DocumentEditor,
    work: Option<&Arc<Work>>,
    parallelism: Parallelism,
    written: &BTreeSet<ObjRef>,
    asked: Asked,
) -> SubsetReport {
    let op = Operation::new(work.cloned());
    // Everything the walk reads, it reads from the view and nothing else: the
    // view's names are the document's table's only while the reopen keeps the
    // document, and a table of its own when it opens whole, so a name from it
    // looked up in a dictionary the editor holds could find nothing (or the
    // wrong thing).
    // What crosses back is object numbers and glyph ids, which the view
    // shares with the editor by construction — and so are the streams the
    // walk decoded, which the view keys by the editor's numbers.
    let usage = match editor.view() {
        Ok(view) => collect(&view, &op, parallelism, asked.convert || asked.unify),
        Err(_) => Usage::default(),
    };
    let doc = editor.shared_document();
    rewrite(editor, &doc, &usage, &op, written, asked)
}

/// A stream's bytes as the editor now has them, read once the pass: one the
/// editor has written or deleted is the editor's, read from it and never from
/// what the walk decoded; any other is the file's, read through the pass's
/// decoded streams, which the walk filled through the view, whose untouched
/// objects are the file's.
fn bytes_of(editor: &DocumentEditor, r: ObjRef, op: &Operation) -> Option<Arc<Vec<u8>>> {
    if editor.has_changed(r) {
        return editor
            .stream_bytes_counted(r, op.work().map(|work| &**work))
            .map(Arc::new);
    }
    op.decoded(editor.document(), r).ok()
}

// ---------------------------------------------------------------------------
// The walk.
// ---------------------------------------------------------------------------

/// How many distinct codes the walk records for one font object
/// ([`Usage::codes`]); a font shown more is in [`Usage::overflow`].
pub(crate) const MAX_DRAWN_CODES: usize = 1 << 16;

/// What the walk learned about one document.
#[derive(Default)]
pub(crate) struct Usage {
    /// The glyphs shown through each font object.
    glyphs: BTreeMap<ObjRef, BTreeSet<u16>>,
    /// Whether the walk records [`Usage::codes`], [`Usage::direct_shown`]
    /// and [`Usage::direct_unstated`], which the font pass does not read: a
    /// walk for it alone does no bookkeeping it does not use.
    wants_codes: bool,
    /// The codes shown through each font object, embedded or not: what the
    /// save door's embedding pass reads a font with no program by
    /// (`crate::embed`), and what is looked up by its outline of a document
    /// whose fonts do not say what their glyphs are
    /// (`crate::outline_matches`). At most [`MAX_DRAWN_CODES`] a font.
    pub(crate) codes: BTreeMap<ObjRef, BTreeSet<u32>>,
    /// The font objects shown more than [`MAX_DRAWN_CODES`] distinct codes,
    /// whose [`Usage::codes`] is therefore not all of them.
    pub(crate) overflow: BTreeSet<ObjRef>,
    /// Fonts written **directly** into a resource dictionary that a walked
    /// stream showed a code through, by `/BaseFont` as written, each with the
    /// first dictionary met under that name. They have no object, so neither
    /// pass can address them; the embedding pass names each it leaves.
    pub(crate) direct_shown: BTreeMap<Vec<u8>, Dict>,
    /// The `/BaseFont`s of those that embed the program their glyphs are
    /// drawn from and showed a code the document states no text for
    /// ([`PageResources::shows_unstated`]): what no correction of the text
    /// can be written to.
    pub(crate) direct_unstated: BTreeSet<Vec<u8>>,
    /// Every font object a walked resource dictionary named.
    seen: BTreeSet<ObjRef>,
    /// Fonts this pass will not bound, and why.
    pub(crate) unbounded: BTreeMap<ObjRef, UntouchedReason>,
    /// Programs embedded by a font written **directly** into a resource
    /// dictionary, against the `/BaseFont` of the first such font that named
    /// them.
    ///
    /// Kept separately from everything above because these have no object to
    /// be keyed by, which is the whole reason they cannot be cut down. The
    /// sweep does not find them either — it walks objects — so without this a
    /// program only a direct font embeds would be left whole and **not
    /// reported**, and one that a direct font and an indirect font share would
    /// be cut to the indirect font's glyphs and lose the direct font's.
    direct: BTreeMap<ObjRef, Vec<u8>>,
    /// The codes shown through each Type 3 font object: every glyph whose
    /// procedure the interpreter ran, which no device is told about
    /// ([`Recorded`]), and every glyph it showed instead because it could
    /// not run one ([`walk_one`]).
    type3: BTreeMap<ObjRef, BTreeSet<u32>>,
    /// Which font objects are Type 3 fonts, as [`Usage::is_type3`] read them.
    kinds: BTreeMap<ObjRef, bool>,
    /// The procedures of each Type 3 font written **directly** into a
    /// resource dictionary, keyed by its first, with its name: for the
    /// reason [`Usage::direct`] is kept, these can be neither cut nor found
    /// by a sweep of objects.
    direct_type3: BTreeMap<ObjRef, (Vec<u8>, Vec<ObjRef>)>,
}

impl Usage {
    fn refuse(&mut self, font: ObjRef, reason: UntouchedReason) {
        self.unbounded.entry(font).or_insert(reason);
    }

    /// Records a code shown through `font`, up to [`MAX_DRAWN_CODES`]
    /// distinct ones; past that the font is in [`Usage::overflow`]. Whether a
    /// font overflows is whether it was shown more distinct codes than the
    /// bound, in whatever order the codes were met, so a walk folded from
    /// pages on threads overflows exactly where the serial one does.
    fn note_code(&mut self, font: ObjRef, code: u32) {
        let codes = self.codes.entry(font).or_default();
        if codes.len() < MAX_DRAWN_CODES || codes.contains(&code) {
            codes.insert(code);
        } else {
            self.overflow.insert(font);
        }
    }

    /// Folds in what a later page's walk learned, as the serial walk would
    /// have met it after everything already here: every set is a union, and
    /// where the walk keeps the first value a key met — a refusal's reason
    /// ([`Usage::refuse`]), the font a direct program is keyed by, a direct
    /// Type 3 font's procedures — the value already here stands. Folded in
    /// page order, the per-page walks are the serial walk exactly.
    fn fold(&mut self, page: Usage) {
        for (font, glyphs) in page.glyphs {
            self.glyphs.entry(font).or_default().extend(glyphs);
        }
        for (font, codes) in page.codes {
            for code in codes {
                self.note_code(font, code);
            }
        }
        self.overflow.extend(page.overflow);
        for (base_font, dict) in page.direct_shown {
            self.direct_shown.entry(base_font).or_insert(dict);
        }
        self.direct_unstated.extend(page.direct_unstated);
        self.seen.extend(page.seen);
        for (font, reason) in page.unbounded {
            self.refuse(font, reason);
        }
        for (program, base_font) in page.direct {
            self.direct.entry(program).or_insert(base_font);
        }
        for (font, codes) in page.type3 {
            self.type3.entry(font).or_default().extend(codes);
        }
        for (font, kind) in page.kinds {
            self.kinds.entry(font).or_insert(kind);
        }
        for (first, procedures) in page.direct_type3 {
            self.direct_type3.entry(first).or_insert(procedures);
        }
    }

    /// Whether a font object is a Type 3 font, read once per object.
    fn is_type3(&mut self, doc: &CosDocument, font: ObjRef) -> bool {
        *self.kinds.entry(font).or_insert_with(|| {
            doc.get(font)
                .ok()
                .and_then(|object| {
                    object
                        .as_dict()
                        .and_then(|d| named_at(doc, d, b"Subtype"))
                        .map(|b| b.as_ref() == b"Type3")
                })
                .unwrap_or(false)
        })
    }
}

/// Walks every content stream the document draws and records what it showed.
///
/// `doc` is the editor's view ([`apply`]), so every page, stream and
/// resource here is the editor's. Every scope serves `op`, the pass: it reads
/// each stream through the pass's decoded streams, so a stream two pages read
/// is decoded once, and counts into its tally when the save is counting, as
/// does the walk of the page tree.
///
/// **On the pool where the save asks for threads.** With
/// `Parallelism::Threads(n)` each page and its annotation appearances are
/// walked on a thread of the engine's pool into a [`Usage`] of its own, and
/// the usages are folded in page order ([`Usage::fold`]) — never in the order
/// the pages finished, because the walk keeps the first refusal reason a font
/// met and keys a direct program by the first font that named it. The pages
/// share the pass's decoded streams, which are single-flight
/// (`tinker_pdf_cos::DecodedStreams`), so a stream two pages read at once is
/// still decoded once, and each page counts where it ran into the pass's
/// tally (`Stats::pool_items_on_workers`). `Serial` walks the pages on the
/// caller into one usage and counts no part.
///
/// `codes` asks the walk to record the codes shown through each font, and the
/// fonts written into a resource dictionary it shows through, as well
/// ([`Usage::codes`], [`Usage::direct_shown`], [`Usage::direct_unstated`]):
/// what the embedding pass and the matching of a document's glyphs by their
/// outlines read, and nothing the font pass does.
pub(crate) fn collect(
    doc: &Arc<CosDocument>,
    op: &Operation,
    parallelism: Parallelism,
    codes: bool,
) -> Usage {
    let pages = crate::stats::pages(doc, op.work());
    let mut usage = Usage {
        wants_codes: codes,
        ..Usage::default()
    };

    if matches!(parallelism, Parallelism::Threads(threads) if threads > 0) {
        let walked = tinker_pdf_pool::map(&parallelism, pages.len(), |index| {
            let here = if tinker_pdf_pool::on_worker() {
                Counter::PoolItemsOnWorkers
            } else {
                Counter::PoolItemsOnCaller
            };
            crate::stats::count(op.work().map(|work| &**work), here);
            let mut page_usage = Usage {
                wants_codes: codes,
                ..Usage::default()
            };
            if let Some(page) = pages.get(index) {
                walk_page(&mut page_usage, doc, page, op);
            }
            page_usage
        });
        for page_usage in walked {
            usage.fold(page_usage);
        }
    } else {
        for page in &pages {
            walk_page(&mut usage, doc, page, op);
        }
    }

    // 12.7.3.3: a field's `/DA` names a font from the AcroForm `/DR`, and what
    // it will be asked to draw is whatever the field is next given.
    for font in default_resource_fonts(doc) {
        usage.refuse(font, UntouchedReason::FieldResource);
    }

    usage
}

/// Walks one page's content, and each of its annotation appearances, into
/// `usage`.
fn walk_page(
    usage: &mut Usage,
    doc: &Arc<CosDocument>,
    page: &tinker_pdf_cos::pages::Page,
    op: &Operation,
) {
    let resources = Arc::new(PageResources::new_in(doc, page, None, op.clone()));
    let content = crate::stats::content(doc, page, op.work());
    walk(usage, doc, &content, resources);

    for appearance in appearances_of(doc, page.reference) {
        let Ok(content) = op.decoded(doc, appearance.stream) else {
            continue;
        };
        let resources = Arc::new(PageResources::from_dict_in(
            doc,
            appearance.resources,
            None,
            op.clone(),
        ));
        walk(usage, doc, &content, resources);
    }
}

/// Interprets one content stream, and every tiling pattern's cell and soft
/// mask's group it paints with, and folds what they showed into `usage`.
///
/// Over [`PageResources`]: a second answer to "what does this code decode
/// to" would be a second engine, and the glyphs kept have to be the glyphs
/// *this* engine draws. A wrapper used to sit between the two to hand the
/// interpreter the editor's bytes for a form the editor had rewritten; the
/// view has those bytes already, and has the forms the editor added, which
/// the wrapper could not give it. The one wrapper here now, [`Recorded`],
/// changes no answer: it writes down the Type 3 glyphs the interpreter runs,
/// which the device is never told about, and the cells and groups the
/// interpreter does not run at all ([`Unrun`]).
///
/// Those are walked after the stream, each as a stream of its own in the
/// scope its names resolve in, and what they paint with is found the same
/// way. Until October 2026 neither was walked: a glyph shown only in a
/// cell or a group was dropped from its program, and a Type 3 procedure
/// shown only there emptied — the pattern drew a blank.
fn walk(usage: &mut Usage, doc: &CosDocument, content: &[u8], root: Arc<PageResources>) {
    let unrun = Arc::new(Mutex::new(Unrun::default()));
    if let Ok(mut unrun) = unrun.lock() {
        unrun.cells(content, &root);
    }
    walk_one(usage, doc, content, root, &unrun);
    loop {
        let next = unrun.lock().ok().and_then(|mut u| u.queue.pop_front());
        let Some((stream, scope)) = next else {
            break;
        };
        let Ok(content) = scope.decoded(stream) else {
            continue;
        };
        if let Ok(mut unrun) = unrun.lock() {
            unrun.cells(&content, &scope);
        }
        walk_one(usage, doc, &content, scope, &unrun);
    }
}

/// Interprets one content stream and folds what it showed into `usage`.
fn walk_one(
    usage: &mut Usage,
    doc: &CosDocument,
    content: &[u8],
    root: Arc<PageResources>,
    unrun: &Arc<Mutex<Unrun>>,
) {
    // Glyphs and the form brackets that say which scope a glyph's font id is
    // relative to — see this module's note on `Capture::GLYPHS`, which is not
    // enough on its own. Nothing else is recorded: no state copies, no paths,
    // no images.
    let mut device = RecordingDevice::with_capture(Capture {
        text: true,
        structure: true,
        ..Capture::NONE
    });
    let ran = Arc::new(Mutex::new(BTreeSet::new()));
    let recorded = Recorded {
        inner: Arc::clone(&root),
        ran: Arc::clone(&ran),
        unrun: Arc::clone(unrun),
    };
    interpret(content, Matrix::IDENTITY, &mut device, &recorded);
    if let Ok(ran) = ran.lock() {
        for &(font, code) in ran.iter() {
            usage.type3.entry(font).or_default().insert(code);
        }
    }

    let mut stack: Vec<Arc<PageResources>> = vec![Arc::clone(&root)];
    note_scope(usage, doc, &root);

    for event in device.events() {
        match event {
            Event::BeginForm { name, entered, .. } => {
                if !*entered {
                    continue;
                }
                let current = stack.last().cloned().unwrap_or_else(|| Arc::clone(&root));
                // 8.10.1: a form without its own `/Resources` keeps the scope
                // that invoked it, which is what `form_scope` returning
                // `None` means and what the interpreter does with it.
                let next = match FontSource::form_scope(&*current, name) {
                    Some(scope) => {
                        note_scope(usage, doc, &scope);
                        scope
                    }
                    None => current,
                };
                stack.push(next);
            }
            Event::EndForm { .. } => {
                if stack.len() > 1 {
                    stack.pop();
                }
            }
            Event::ShowGlyph { glyph, .. } => {
                let Some(scope) = stack.last() else {
                    continue;
                };
                show(usage, doc, scope, glyph.font_id, glyph.code);
                // A Type 3 glyph the interpreter *showed* is one whose
                // procedure it did not run — no `/FontMatrix`, a code
                // `/Differences` does not name, a procedure that does not
                // decode — and still a code shown: a reader that defaults
                // the matrix or decodes the stream runs the procedure.
                if let Some(object) = scope.font_object(glyph.font_id) {
                    if usage.is_type3(doc, object) {
                        usage.type3.entry(object).or_default().insert(glyph.code);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Content a stream draws that the interpreter does not run, or runs where
/// this engine does not, found as it runs ([`Recorded`]) and walked after it
/// ([`walk`]).
///
/// Three kinds. A **Type 3 glyph's procedure** whose font brings
/// `/Resources` of its own is run by this walk in the scope that shows it
/// ([`Recorded::type3_scope`]), and walked again in its font's resources,
/// where this engine runs it (Table 121). A **tiling pattern's cell**
/// (8.7.3.2) is painted by the renderer itself, at every tile of what the
/// pattern fills, from the pattern's own `/Resources` or the scope that
/// painted. A **soft mask's
/// group** (11.6.5.2) is offered to the device, and this walk's device keeps
/// no pixels to make a mask of, so it declines; this engine's interpreter
/// runs an accepted group as it runs a form, in its own `/Resources` where it
/// has them (8.10.1) and in the scope that set it where it has none, and a
/// reader that runs it in the scope that set it draws it there, so a group
/// with resources of its own is walked in both — a reader either way draws
/// it.
///
/// One per [`walk`], and each stream is walked once per scope: a cell drawn
/// at a thousand tiles, or painted with from a thousand forms in one scope,
/// is one walk, and a cell that paints with itself is not walked again.
/// A scope is told by [`PageResources::scope_id`], which a form's kept scope
/// shares with every binding of it the pass's `Do`s are handed; every scope a
/// key names is held until the walk ends, so no identity is reused for
/// another scope while it could match.
#[derive(Default)]
struct Unrun {
    /// Streams to walk, and the scope each is walked in.
    queue: VecDeque<(ObjRef, Arc<PageResources>)>,
    /// What has been queued: the stream's number, and the scope's identity —
    /// or `usize::MAX` for the stream's own `/Resources`, which is one scope
    /// however often it is built.
    queued: HashSet<(u32, usize)>,
    held: Vec<Arc<PageResources>>,
}

impl Unrun {
    fn push(&mut self, stream: ObjRef, scope: Arc<PageResources>, own: bool) {
        let at = if own { usize::MAX } else { scope.scope_id() };
        if self.queued.insert((stream.num, at)) {
            self.held.push(Arc::clone(&scope));
            self.queue.push_back((stream, scope));
        }
    }

    /// Queues the cell of every tiling pattern `content` paints with, by the
    /// name `scn` or `SCN` ends with (8.6.8), resolved in `scope`.
    fn cells(&mut self, content: &[u8], scope: &Arc<PageResources>) {
        for name in pattern_names(content) {
            let Some(cell) = scope.tiling_cell(&name) else {
                continue;
            };
            match scope.own_scope(cell) {
                Some(own) => self.push(cell, Arc::new(own), true),
                None => self.push(cell, Arc::clone(scope), false),
            }
        }
    }

    /// Queues a soft mask's group: in its own `/Resources` when it has them,
    /// where this engine runs it, and in the scope that set it, where it runs
    /// a group with none and where a reader that runs every group there
    /// draws it.
    fn group(&mut self, stream: ObjRef, scope: &Arc<PageResources>) {
        self.push(stream, Arc::clone(scope), false);
        if let Some(own) = scope.own_scope(stream) {
            self.push(stream, Arc::new(own), true);
        }
    }
}

/// Every pattern name a stream paints with: the name `scn` or `SCN` ends
/// with (8.6.8), once each, in the order first met. An inline image's
/// samples are skipped (8.9.7). Linear in the stream: a set answers "met
/// already", so a stream of a million distinct names costs a million
/// lookups rather than their square (ruling 1).
fn pattern_names(content: &[u8]) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = Vec::new();
    let mut met: HashSet<Vec<u8>> = HashSet::new();
    let mut tokens = tinker_pdf_content::Tokenizer::new(content);
    let mut last: Option<Vec<u8>> = None;
    while let Some(token) = tokens.next_token() {
        match token {
            tinker_pdf_content::Token::Operator(op) => {
                match op.as_slice() {
                    b"BI" => {
                        let consumed =
                            tinker_pdf_content::interpret::skip_inline_image(tokens.rest());
                        let at = tokens.position();
                        tokens.seek(at.saturating_add(consumed));
                    }
                    b"scn" | b"SCN" => {
                        if let Some(name) = last.take() {
                            if met.insert(name.clone()) {
                                out.push(name);
                            }
                        }
                    }
                    _ => {}
                }
                last = None;
            }
            tinker_pdf_content::Token::Name(name) => last = Some(name),
            _ => last = None,
        }
    }
    out
}

/// Records that a scope was walked, and what it named.
fn note_scope(usage: &mut Usage, doc: &CosDocument, scope: &PageResources) {
    for font in scope.font_objects() {
        usage.seen.insert(font);
        // 9.6.5: a Type 3 font may carry its own `/Resources`, which this
        // walk does not run a glyph procedure under but where a procedure's
        // second walk shows its text ([`Recorded::type3_scope`]). The fonts
        // there are left whole rather than cut to that walk alone, while the
        // enclosing scope's fonts of the same name are credited with their
        // glyphs.
        for inner in type3_resource_fonts(doc, font) {
            usage.refuse(inner, UntouchedReason::Type3Resource);
        }
    }
    // A font with no object of its own. It cannot be keyed, so its program
    // cannot be cut — and has to be *said*, because a caller reading the
    // report to find out whether a disclosure is still in the file would
    // otherwise be told nothing at all about it.
    for dict in scope.direct_fonts() {
        // A Type 3 font written here is a Type 3 font for what its own
        // `/Resources` name too (Table 121 does not tell it from one this
        // scope refers to), and the fonts there are left whole alike.
        for inner in type3_dict_resource_fonts(doc, &dict) {
            usage.refuse(inner, UntouchedReason::Type3Resource);
        }
        // A Type 3 font has no program, and is said the same way: its
        // procedures are what it carries.
        let procedures = type3_procedures(doc, &dict);
        if let Some(&(first, _)) = procedures.first() {
            let streams = procedures.iter().map(|(r, _)| *r).collect();
            usage
                .direct_type3
                .entry(first)
                .or_insert_with(|| (type3_name(doc, &dict), streams));
            continue;
        }
        let Some(program) = embedded_program(doc, &dict) else {
            continue;
        };
        let base_font = named_at(doc, &dict, b"BaseFont")
            .map(|b| b.to_vec())
            .unwrap_or_default();
        usage.direct.entry(program).or_insert(base_font);
    }
}

/// A Type 3 font's procedure streams with the glyph name each is under, in
/// `/CharProcs` order; empty for any other font, or a Type 3 font with no
/// procedure that is a reference to a stream.
///
/// 9.6.4 Table 110 makes every `/CharProcs` value a content stream. A
/// reference to anything else — a damaged file's entry that names its
/// catalog — is no glyph procedure: nothing draws through it, and emptying it
/// would write a procedure over an object that is not one.
///
/// Through any [`Resolve`] — the view during the walk, the editor in the
/// rewrite — so that both read one dictionary the same way.
fn type3_procedures(doc: &impl Resolve, font: &Dict) -> Vec<(ObjRef, Name)> {
    let names = doc.document();
    let subtype = named_at(doc, font, b"Subtype");
    if subtype.as_deref() != Some(b"Type3".as_slice()) {
        return Vec::new();
    }
    let procs = doc.resolve_key(font, names.intern(b"CharProcs"));
    procs
        .as_dict()
        .map(|procs| {
            procs
                .iter()
                .filter_map(|(name, value)| Some((doc.stream_named(value)?, *name)))
                .collect()
        })
        .unwrap_or_default()
}

/// The bytes of the name `dict` has under `key`, which may be an object of its own (7.3.10).
fn named_at(doc: &(impl Resolve + ?Sized), dict: &Dict, key: &[u8]) -> Option<Arc<[u8]>> {
    let name = doc.resolve_key(dict, doc.intern(key)).as_name()?;
    doc.name_bytes(name)
}

/// The name a Type 3 font is reported by: `/BaseFont`, else `/Name` (9.6.5
/// makes both optional), as written.
fn type3_name(doc: &impl Resolve, font: &Dict) -> Vec<u8> {
    [b"BaseFont".as_slice(), b"Name"]
        .iter()
        .find_map(|key| named_at(doc, font, key))
        .map(|name| name.to_vec())
        .unwrap_or_default()
}

/// [`PageResources`], with every Type 3 glyph the interpreter runs written
/// down as `(font object, code)`.
///
/// A Type 3 glyph is not shown, it is run (9.6.5): the interpreter asks
/// [`FontSource::type3_glyph`] for the procedure and interprets it, and no
/// [`Event::ShowGlyph`] is recorded for the glyph itself — only for whatever
/// the procedure shows. So the one place this walk can learn which
/// procedures the document still draws is that question, asked of the scope
/// that resolves it, and the answer it gets back is passed through
/// unchanged. Every other method is the inner scope's; a form's scope is
/// wrapped again so that a glyph in a form is written down in the form's own
/// scope, where its name means what it says.
///
/// **Every method is forwarded by hand**, and a method the trait gains later
/// with a default would quietly answer with the default here — a form not
/// entered, a colour not resolved — rather than the page's. Forty lines of
/// forwarding is the cost of not changing the interpreter's crate for one
/// consumer.
struct Recorded {
    inner: Arc<PageResources>,
    ran: Arc<Mutex<BTreeSet<(ObjRef, u32)>>>,
    /// The cells and mask groups found as the interpreter went.
    unrun: Arc<Mutex<Unrun>>,
}

impl Recorded {
    /// Queues the cells `content` paints with, resolved in `scope`.
    fn cells(&self, content: &[u8], scope: &Arc<PageResources>) {
        if let Ok(mut unrun) = self.unrun.lock() {
            unrun.cells(content, scope);
        }
    }
}

impl FontSource for Recorded {
    fn limits(&self) -> tinker_pdf_content::ContentLimits {
        FontSource::limits(&*self.inner)
    }

    fn decode(&self, font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
        self.inner.decode(font, bytes)
    }

    fn code_lengths(&self, font: &[u8], bytes: &[u8]) -> Option<Vec<u8>> {
        self.inner.code_lengths(font, bytes)
    }

    fn is_vertical(&self, font: &[u8]) -> bool {
        self.inner.is_vertical(font)
    }

    fn vertical_metrics(&self, font: &[u8], code: u32) -> (f64, f64, f64) {
        self.inner.vertical_metrics(font, code)
    }

    fn font_id(&self, font: &[u8]) -> u64 {
        self.inner.font_id(font)
    }

    fn font_name(&self, font: &[u8]) -> Option<Arc<str>> {
        self.inner.font_name(font)
    }

    fn form(&self, name: &[u8]) -> Option<tinker_pdf_content::Form> {
        let form = self.inner.form(name)?;
        // The form's content runs in its own scope, or this one (8.10.1),
        // and the cells it paints with resolve there.
        let scope =
            FontSource::form_scope(&*self.inner, name).unwrap_or_else(|| Arc::clone(&self.inner));
        self.cells(&form.content, &scope);
        Some(form)
    }

    fn form_scope(&self, name: &[u8]) -> Option<Arc<Self>> {
        let inner = FontSource::form_scope(&*self.inner, name)?;
        Some(Arc::new(Recorded {
            inner,
            ran: Arc::clone(&self.ran),
            unrun: Arc::clone(&self.unrun),
        }))
    }

    fn mask_scope(&self, stream: u64) -> Option<Arc<Self>> {
        let inner = FontSource::mask_scope(&*self.inner, stream)?;
        Some(Arc::new(Recorded {
            inner,
            ran: Arc::clone(&self.ran),
            unrun: Arc::clone(&self.unrun),
        }))
    }

    /// `None`, the one answer that is not the inner scope's: this walk runs
    /// a glyph procedure in the scope that shows it, where a reader that
    /// does not read the font's `/Resources` runs it, so the fonts there are
    /// credited with what the procedure shows; [`Recorded::type3_glyph`]
    /// queues it to be walked again in the font's resources, where this
    /// engine runs it (Table 121), and every font those name directly is
    /// left whole besides ([`UntouchedReason::Type3Resource`]). A reader
    /// either way keeps every glyph it draws.
    fn type3_scope(&self, _font: u64) -> Option<Arc<Self>> {
        None
    }

    fn type3_glyph(&self, font: &[u8], code: u32) -> Option<tinker_pdf_content::Type3Glyph> {
        let procedure = self.inner.type3_glyph(font, code)?;
        // A Type 3 font written directly into the resources has no object;
        // [`note_scope`] names it instead.
        if let Some(object) = self.inner.font_object(self.inner.font_id(font)) {
            if let Ok(mut ran) = self.ran.lock() {
                ran.insert((object, code));
            }
        }
        // The procedure runs in this scope, and paints with what it names.
        self.cells(&procedure.content, &self.inner);
        // Table 121: this engine runs it in its font's own `/Resources`, where
        // the font has them, so it is walked there too, after the stream.
        if let Some(own) = FontSource::type3_scope(&*self.inner, procedure.font) {
            let stream = ObjRef::new(
                u32::try_from(procedure.stream >> 16).unwrap_or(0),
                (procedure.stream & 0xFFFF) as u16,
            );
            if procedure.stream != 0 {
                if let Ok(mut unrun) = self.unrun.lock() {
                    unrun.push(stream, own, false);
                }
            }
        }
        Some(procedure)
    }

    fn resolve_color(
        &self,
        space: &[u8],
        components: &[f64],
        intent: tinker_pdf_content::RenderingIntent,
    ) -> Option<tinker_pdf_content::Rgb> {
        self.inner.resolve_color(space, components, intent)
    }

    fn resolve_color_wide(
        &self,
        space: &[u8],
        components: &[f64],
        intent: tinker_pdf_content::RenderingIntent,
    ) -> Option<(tinker_pdf_content::Rgb, tinker_pdf_content::Rgb16)> {
        self.inner.resolve_color_wide(space, components, intent)
    }

    fn ext_g_state(&self, name: &[u8]) -> Option<Arc<tinker_pdf_content::StateParameters>> {
        let answer = self.inner.ext_g_state(name);
        // 11.6.5.2: the group is content the page draws, and this walk's
        // device declines to run it; it is walked afterwards instead.
        if let Some(tinker_pdf_content::SoftMask::Group(mask)) =
            answer.as_ref().and_then(|set| set.soft_mask.as_ref())
        {
            let stream = ObjRef::new(
                u32::try_from(mask.form.stream >> 16).unwrap_or(0),
                (mask.form.stream & 0xFFFF) as u16,
            );
            if mask.form.stream != 0 {
                if let Ok(mut unrun) = self.unrun.lock() {
                    unrun.group(stream, &self.inner);
                }
            }
        }
        answer
    }

    fn color_components(&self, space: &[u8]) -> Option<usize> {
        self.inner.color_components(space)
    }

    fn resolve_ink(
        &self,
        space: &[u8],
        components: &[f64],
        intent: tinker_pdf_content::RenderingIntent,
    ) -> Option<[u8; 4]> {
        self.inner.resolve_ink(space, components, intent)
    }

    fn color_family(&self, space: &[u8]) -> tinker_pdf_content::ColorFamily {
        self.inner.color_family(space)
    }

    fn initial_color(&self, space: &[u8]) -> Option<Vec<f64>> {
        self.inner.initial_color(space)
    }

    fn device_defaults(&self) -> tinker_pdf_content::DeviceDefaults {
        self.inner.device_defaults()
    }

    fn optional_content(&self, name: &[u8]) -> Option<tinker_pdf_content::Layer> {
        self.inner.optional_content(name)
    }

    fn xobject_optional_content(&self, name: &[u8]) -> Option<tinker_pdf_content::Layer> {
        self.inner.xobject_optional_content(name)
    }

    fn marked_content_properties(&self, name: &[u8]) -> Option<tinker_pdf_content::MarkedProps> {
        self.inner.marked_content_properties(name)
    }
}

/// The program stream a font dictionary embeds, whatever shape it is (9.7.6,
/// 9.9 Table 126).
///
/// The same three-step walk [`sweep`] makes — a Type 0 font's descendant, then
/// the descriptor, then whichever `/FontFile*` it carries — over a dictionary
/// rather than over an object, because a font written directly into a resource
/// dictionary is not an object and `sweep` never sees it.
fn embedded_program(doc: &CosDocument, dict: &Dict) -> Option<ObjRef> {
    let subtype = named_at(doc, dict, b"Subtype");
    let holder = if subtype.as_deref() == Some(b"Type0".as_slice()) {
        let array = doc.resolve_key(dict, doc.intern(b"DescendantFonts"));
        let first = array.as_array().and_then(|items| items.first().cloned())?;
        doc.resolve(&first).as_dict().cloned()?
    } else {
        dict.clone()
    };
    let descriptor = doc.resolve_key(&holder, doc.intern(b"FontDescriptor"));
    let descriptor = descriptor.as_dict()?;
    program_key(doc, descriptor).and_then(|key| {
        let name = match key {
            cos_font::ProgramKey::FontFile => b"FontFile".as_slice(),
            cos_font::ProgramKey::FontFile2 => b"FontFile2",
            cos_font::ProgramKey::FontFile3 => b"FontFile3",
        };
        descriptor.get_ref(doc.intern(name))
    })
}

/// Records one glyph against the font that drew it, and the code it was
/// shown by.
fn show(usage: &mut Usage, doc: &CosDocument, scope: &PageResources, font_id: u64, code: u32) {
    let Some(object) = scope.font_object(font_id) else {
        // A font written directly into the resource dictionary. There is no
        // object to key a glyph against, and `sweep` — which walks objects —
        // never finds it either, so it can only be left whole.
        // [`note_scope`] has already recorded its program as
        // [`UntouchedReason::NotAnObject`], which is what makes that a
        // reported outcome rather than a silent one (ruling 10), and what
        // stops a program it *shares* with a font that does have an object
        // from being cut to the other font's glyphs. The embedding pass
        // cannot address one either, and names each it leaves from here.
        if let Some(dict) = scope.font_dict(font_id).filter(|_| usage.wants_codes) {
            let base_font = named_at(doc, &dict, b"BaseFont")
                .map(|b| b.to_vec())
                .unwrap_or_default();
            if scope.shows_unstated(font_id, code) {
                usage.direct_unstated.insert(base_font.clone());
            }
            usage.direct_shown.entry(base_font).or_insert(dict);
        }
        return;
    };
    usage.seen.insert(object);
    if usage.wants_codes {
        usage.note_code(object, code);
    }

    match scope.selection(font_id, code) {
        Some(chosen) if chosen.stated && !chosen.post => {
            let glyphs = usage.glyphs.entry(object).or_default();
            glyphs.insert(chosen.glyph);
            // A Type 1 code this renderer draws by its text and a reader
            // following 9.6.5.2 by the built-in encoding keeps both
            // (`docs/design/subsetting.md`).
            glyphs.extend(chosen.also);
        }
        Some(_) => usage.refuse(object, UntouchedReason::CodeNotMapped),
        // No embedded program, or one no parser here reads. Nothing here can
        // be subsetted; the sweep reports whatever the subsetter says about
        // the bytes.
        None => {}
    }
}

/// One appearance stream to walk.
struct Appearance {
    stream: ObjRef,
    resources: Dict,
}

/// Every appearance stream an annotation on this page can ever show.
///
/// **Every** state of every one of `/N`, `/D` and `/R`, rather than the one
/// `/AS` selects: 12.5.5 lets a viewer switch states with no edit to the file,
/// so a subset cut to today's state loses tomorrow's tick. [`crate::annots`]
/// picks one because it draws one; this counts them all because it is deciding
/// what the file must still be able to draw.
fn appearances_of(doc: &CosDocument, page: ObjRef) -> Vec<Appearance> {
    let mut out = Vec::new();
    let Ok(page) = doc.get(page) else {
        return out;
    };
    let Some(dict) = page.as_dict() else {
        return out;
    };
    let page_resources = doc
        .resolve_key(dict, Name::RESOURCES)
        .as_dict()
        .cloned()
        .unwrap_or_default();

    let annots = doc.resolve_key(dict, doc.intern(b"Annots"));
    let Some(entries) = annots.as_array() else {
        return out;
    };

    for entry in entries {
        let annotation = doc.resolve(entry);
        let Some(annotation) = annotation.as_dict() else {
            continue;
        };
        let ap = doc.resolve_key(annotation, doc.intern(b"AP"));
        let Some(ap) = ap.as_dict() else { continue };

        for key in [b"N".as_slice(), b"D", b"R"] {
            let Some(value) = ap.get(doc.intern(key)) else {
                continue;
            };
            for (_, stream) in streams_of(doc, value) {
                let resources = doc
                    .get(stream)
                    .ok()
                    .and_then(|o| o.as_dict().cloned())
                    .map(|d| doc.resolve_key(&d, Name::RESOURCES).as_dict().cloned())
                    .unwrap_or_default()
                    // 8.10.1: an appearance without its own `/Resources` names
                    // things in the page's, which is the scope that draws it.
                    .unwrap_or_else(|| page_resources.clone());
                out.push(Appearance { stream, resources });
            }
        }
    }
    out
}

/// Every font the AcroForm `/DR` puts in scope for a `/DA` (12.7.3.3).
fn default_resource_fonts(doc: &CosDocument) -> Vec<ObjRef> {
    let Some(catalog) = doc.catalog() else {
        return Vec::new();
    };
    let form = doc.resolve_key(&catalog, doc.intern(b"AcroForm"));
    form.as_dict()
        .map(|form| default_resource_fonts_in(doc, form))
        .unwrap_or_default()
}

fn default_resource_fonts_in(doc: &CosDocument, form: &Dict) -> Vec<ObjRef> {
    let dr = doc.resolve_key(form, doc.intern(b"DR"));
    let Some(dr) = dr.as_dict() else {
        return Vec::new();
    };
    let fonts = doc.resolve_key(dr, doc.intern(b"Font"));
    fonts
        .as_dict()
        .map(|fonts| fonts.iter().filter_map(|(_, v)| v.as_objref()).collect())
        .unwrap_or_default()
}

/// The fonts a Type 3 font's own `/Resources` names (9.6.5).
fn type3_resource_fonts(doc: &CosDocument, font: ObjRef) -> Vec<ObjRef> {
    let Ok(object) = doc.get(font) else {
        return Vec::new();
    };
    let Some(dict) = object.as_dict() else {
        return Vec::new();
    };
    type3_dict_resource_fonts(doc, dict)
}

/// The fonts the `/Resources` of the Type 3 font `dict` names, a font this
/// scope refers to or one written into it alike (9.6.5, Table 121).
fn type3_dict_resource_fonts(doc: &CosDocument, dict: &Dict) -> Vec<ObjRef> {
    let subtype = named_at(doc, dict, b"Subtype");
    if subtype.as_deref() != Some(b"Type3".as_slice()) {
        return Vec::new();
    }
    let resources = doc.resolve_key(dict, Name::RESOURCES);
    let Some(resources) = resources.as_dict() else {
        return Vec::new();
    };
    let fonts = doc.resolve_key(resources, doc.intern(b"Font"));
    fonts
        .as_dict()
        .map(|fonts| fonts.iter().filter_map(|(_, v)| v.as_objref()).collect())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// The rewrite.
// ---------------------------------------------------------------------------

/// One font dictionary that embeds a program.
#[derive(Clone, Debug)]
struct Site {
    /// The dictionary a resource name points at.
    font: ObjRef,
    /// The descendant CIDFont, for a composite font (9.7.6).
    descendant: Option<ObjRef>,
    /// The descriptor holding `/FontName` (9.8.1).
    descriptor: ObjRef,
    /// `/BaseFont`, as written.
    base_font: Vec<u8>,
    /// The `/BaseFont` of the dictionary that has the descriptor: the
    /// descendant's, for a composite font, and the font's own where it has none.
    face: Vec<u8>,
    /// Which `/FontFile*` key named the program.
    key: cos_font::ProgramKey,
}

/// One program stream, with every font that names it.
#[derive(Default)]
struct Job {
    /// The `/BaseFont` of the first font that names it, as written.
    base_font: Vec<u8>,
    /// Every one of the fonts that is an object.
    sites: Vec<Site>,
    glyphs: BTreeSet<u16>,
    refused: Option<UntouchedReason>,
    /// The program, once it has been read ([`Job::read`]).
    bytes: Option<Arc<Vec<u8>>>,
    /// What a cut makes of it, where that has been asked already.
    reduced: Option<Reduced>,
}

/// The programs that the fonts among the objects `numbers` name, each with what
/// the walk says is drawn through it; those `written` aside. A font with a part
/// of it inside it has that set apart ([`set_apart`]), and is one like any other
/// from then on.
fn jobs_of(
    editor: &mut DocumentEditor,
    doc: &Arc<CosDocument>,
    numbers: &[u32],
    usage: &Usage,
    written: &BTreeSet<ObjRef>,
) -> BTreeMap<ObjRef, Job> {
    let mut found = sweep(editor, doc, numbers, &usage.seen);
    if !found.inline.is_empty() {
        for font in &found.inline {
            set_apart(editor, *font);
        }
        let inline: Vec<u32> = found.inline.iter().map(|font| font.num).collect();
        let apart = sweep(editor, doc, &inline, &usage.seen);
        found.sites.extend(apart.sites);
        crate::sort::by_key(&mut found.sites, |site| site.font.num);
    }
    let editor = &*editor;
    let mut jobs: BTreeMap<ObjRef, Job> = BTreeMap::new();
    for site in found.sites {
        let Some(program) = program_of(editor, doc, &site) else {
            continue;
        };
        // A face the embedding pass wrote is cut to what is drawn already
        // ([`apply_counting`]).
        if written.contains(&program) {
            continue;
        }
        let job = jobs
            .entry(program)
            .or_insert_with(|| Job::named(&site.base_font));

        if let Some(reason) = usage.unbounded.get(&site.font) {
            job.refused.get_or_insert(*reason);
        } else if !usage.seen.contains(&site.font) {
            job.refused.get_or_insert(UntouchedReason::ScopeNotWalked);
        }
        if let Some(glyphs) = usage.glyphs.get(&site.font) {
            job.glyphs.extend(glyphs.iter().copied());
        }
        job.sites.push(site);
    }

    // A program a directly written font embeds. If some other font reaches it
    // by reference it is already a job, and refusing that job is what keeps
    // the direct font's glyphs — they were never counted, and cutting to the
    // other font's set would drop them. If nothing else reaches it one is made
    // solely so that ruling 10 can name it.
    for (program, base_font) in &usage.direct {
        let job = jobs
            .entry(*program)
            .or_insert_with(|| Job::named(base_font));
        job.refused.get_or_insert(UntouchedReason::NotAnObject);
    }
    jobs
}

fn rewrite(
    editor: &mut DocumentEditor,
    doc: &Arc<CosDocument>,
    usage: &Usage,
    op: &Operation,
    written: &BTreeSet<ObjRef>,
    asked: Asked,
) -> SubsetReport {
    let numbers = objects(editor);
    let mut jobs = jobs_of(editor, doc, &numbers, usage, written);

    // Every program some font in the document reaches, before the jobs are
    // consumed below. What is left over is what `orphans` reports.
    let reached = jobs.keys().chain(written.iter());
    let covered: BTreeSet<u32> = crate::sort::set(reached.map(|program| program.num));

    let mut report = SubsetReport {
        joined: join_equal(editor, &mut jobs, usage, op),
        ..SubsetReport::default()
    };
    if asked.unify {
        unify::apply(editor, doc, &mut jobs, usage, asked, op, &mut report);
    }
    for (program, mut job) in jobs {
        let Some(bytes) = job.read(editor, program, op) else {
            continue;
        };
        let base_font = String::from_utf8_lossy(&job.base_font).into_owned();

        let leave = |reason: UntouchedReason, report: &mut SubsetReport| {
            report.untouched.push(Untouched {
                program,
                base_font: base_font.clone(),
                bytes: bytes.len(),
                reason,
            });
        };

        if let Some(reason) = job.refused {
            leave(reason, &mut report);
            continue;
        }
        // A Type 42 program is written whole, under the key and the name it
        // came with: the subsetter rewrites the formats it writes, and a
        // PostScript wrapper around a TrueType face is none of them
        // (`docs/design/type42-and-multiple-master.md`). Asked first, as the
        // renderer asks it, since the Type 1 reader finds `eexec` anywhere and
        // a binary `/sfnts` string can hold it.
        if tinker_pdf_font::Type42::is_type42(&bytes) {
            leave(UntouchedReason::ProgramNotRebuildable, &mut report);
            continue;
        }
        let (cut, unconverted) = match job.reduced.take() {
            Some(reduced) => reduced,
            None => reduced(editor, &bytes, &job, usage, asked.convert),
        };
        if let Some(reason) = unconverted {
            report.unconverted.push(Unconverted {
                program,
                base_font: base_font.clone(),
                reason,
            });
        }
        let Some(reduced) = cut else {
            leave(UntouchedReason::ProgramNotRebuildable, &mut report);
            continue;
        };
        if reduced.bytes.len() >= bytes.len() {
            leave(UntouchedReason::SubsetNotSmaller, &mut report);
            continue;
        }

        let tag = subset_tag(&reduced.bytes);
        let after = reduced.bytes.len();
        let names = reduced.names.clone();
        let is_converted = reduced.converted;
        write_program(editor, program, &job, reduced);
        let named = rename(editor, doc, &job, &tag);
        if let Some(names) = names {
            charset(editor, &job, &names);
        }
        if is_converted {
            point_at(editor, &job, program, true);
        }

        report.subsetted.push(Subsetted {
            program,
            base_font: named,
            before: bytes.len(),
            after,
            glyphs: job.glyphs.len(),
            converted: is_converted,
        });
    }
    report
        .untouched
        .extend(orphans(editor, doc, &numbers, &covered, op));
    type3(editor, &numbers, usage, &mut report, op);

    // Object order, as every field promises: the jobs are in it, and what is
    // found after them is put among them.
    crate::sort::by_key(&mut report.untouched, |u| u.program.num);
    crate::sort::by_key(&mut report.subsetted, |s| s.program.num);
    crate::sort::by_key(&mut report.type3, |t| t.font.num);
    crate::sort::by_key(&mut report.type3_untouched, |u| u.program.num);
    crate::sort::by_key(&mut report.unconverted, |u| u.program.num);
    crate::sort::by_key(&mut report.joined, |j| j.program.num);
    crate::sort::by_key(&mut report.apart, |a| a.program.num);
    report
}

/// What an emptied procedure is written as: the width a `d0` must declare
/// first (9.6.5) and nothing after it, so a code that still reached it
/// would draw nothing and advance by `/Widths`, which is what a Type 3
/// glyph always advances by.
pub(crate) const EMPTY_PROCEDURE: &[u8] = b"0 0 d0";

/// Empties every Type 3 glyph procedure nothing the document shows runs.
///
/// The sweep is [`sweep`]'s — every Type 3 font among the objects there are,
/// read through the editor — and the rule is
/// the module's: include, and leave a font whole wherever inclusion cannot
/// be bounded. A font is left whole for the reasons a program is: the
/// AcroForm `/DR` names it ([`UntouchedReason::FieldResource`]), a Type 3
/// font's own `/Resources` names it ([`UntouchedReason::Type3Resource`]), no
/// walked scope names it ([`UntouchedReason::ScopeNotWalked`]), or it has no
/// object to address ([`UntouchedReason::NotAnObject`]).
///
/// A procedure is kept when a code shown through its font reaches it —
/// through **any** name `/Differences` gives that code, not only the first,
/// which is the one this engine draws: a reader that takes the last is a
/// reader whose glyph this must not empty. A procedure **stream** is kept
/// when any font keeps it, or any font left whole has it, since two fonts
/// may share one, and emptying it for one would blank the other.
///
/// Emptied in place, as a program is cut in place: the object is
/// overwritten, so the old procedure's bytes are not left in the file
/// unreferenced, and the font dictionary — `/CharProcs`, `/Encoding`,
/// `/Widths` — is exactly what it was.
fn type3(
    editor: &mut DocumentEditor,
    numbers: &[u32],
    usage: &Usage,
    report: &mut SubsetReport,
    op: &Operation,
) {
    struct Face {
        font: ObjRef,
        name: Vec<u8>,
        procedures: Vec<(ObjRef, Name)>,
        refused: Option<UntouchedReason>,
        used: HashSet<Name>,
    }
    let mut faces: Vec<Face> = Vec::new();
    for &number in numbers {
        let font = ObjRef::new(number, 0);
        let Some(dict) = editor.get(font).and_then(|o| o.as_dict().cloned()) else {
            continue;
        };
        if !(says_font(editor, &dict) || usage.seen.contains(&font)) {
            continue;
        }
        let procedures = type3_procedures(&*editor, &dict);
        if procedures.is_empty() {
            continue;
        }
        let shown = usage.type3.get(&font);
        let names = names_of(&*editor, &dict);
        // A shown code `/Differences` gives no name reaches no procedure
        // this pass can name — a reader may look it up through a base
        // encoding — so which procedures the font needs is not something
        // this pass can state.
        let named: HashSet<u32> = names.iter().map(|(code, _)| *code).collect();
        let unnamed = shown.is_some_and(|codes| codes.iter().any(|code| !named.contains(code)));
        let refused = usage
            .unbounded
            .get(&font)
            .copied()
            .or_else(|| (!usage.seen.contains(&font)).then_some(UntouchedReason::ScopeNotWalked))
            .or_else(|| unnamed.then_some(UntouchedReason::CodeNotMapped));
        let used = names
            .into_iter()
            .filter(|(code, _)| shown.is_some_and(|codes| codes.contains(code)))
            .map(|(_, name)| name)
            .collect();
        faces.push(Face {
            font,
            name: type3_name(&*editor, &dict),
            procedures,
            refused,
            used,
        });
    }

    // The streams that stay, whichever font asks.
    let mut keep: HashSet<u32> = HashSet::new();
    for face in &faces {
        for (stream, name) in &face.procedures {
            if face.refused.is_some() || face.used.contains(name) {
                keep.insert(stream.num);
            }
        }
    }
    for (_, streams) in usage.direct_type3.values() {
        keep.extend(streams.iter().map(|s| s.num));
    }

    // A procedure the walk ran is measured from what it decoded, and one this
    // pass has emptied from the editor, which holds it now.
    let size = |editor: &DocumentEditor, stream: ObjRef| {
        bytes_of(editor, stream, op).map_or(0, |bytes| bytes.len())
    };
    for face in faces {
        let before: usize = face
            .procedures
            .iter()
            .map(|(stream, _)| size(editor, *stream))
            .sum();
        let base_font = String::from_utf8_lossy(&face.name).into_owned();
        if let Some(reason) = face.refused {
            report.type3_untouched.push(Untouched {
                program: face.font,
                base_font,
                bytes: before,
                reason,
            });
            continue;
        }
        let mut emptied: HashSet<u32> = HashSet::new();
        let mut kept = 0usize;
        for (stream, _) in &face.procedures {
            if keep.contains(&stream.num) {
                kept += 1;
            } else if emptied.insert(stream.num) {
                editor.put_stream(
                    *stream,
                    StreamData {
                        dict: Dict::new(),
                        data: EMPTY_PROCEDURE.to_vec(),
                    },
                );
            }
        }
        let after: usize = face
            .procedures
            .iter()
            .map(|(stream, _)| size(editor, *stream))
            .sum();
        report.type3.push(Type3Subsetted {
            font: face.font,
            base_font,
            before,
            after,
            kept,
            emptied: face.procedures.len().saturating_sub(kept),
        });
    }

    for (first, (name, streams)) in &usage.direct_type3 {
        report.type3_untouched.push(Untouched {
            program: *first,
            base_font: String::from_utf8_lossy(name).into_owned(),
            bytes: streams.iter().map(|s| size(editor, *s)).sum(),
            reason: UntouchedReason::NotAnObject,
        });
    }
}

/// Every `(code, glyph name)` a Type 3 font's `/Differences` assigns, read
/// as the interpreter reads the array (`PageResources::type3_glyph`): an
/// integer or a real sets the code, a name takes it and moves to the next —
/// and **every** assignment kept, where the interpreter stops at the first.
fn names_of(doc: &impl Resolve, font: &Dict) -> Vec<(u32, Name)> {
    let names = doc.document();
    let encoding = doc.resolve_key(font, names.intern(b"Encoding"));
    let Some(encoding) = encoding.as_dict() else {
        return Vec::new();
    };
    let differences = doc.resolve_key(encoding, names.intern(b"Differences"));
    let Some(differences) = differences.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut code = 0u32;
    for item in differences {
        match doc.resolve(item).as_ref() {
            Object::Int(v) => code = u32::try_from(*v).unwrap_or(0),
            Object::Real(v) => code = *v as u32,
            Object::Name(name) => {
                out.push((code, *name));
                code = code.saturating_add(1);
            }
            _ => {}
        }
    }
    out
}

/// The objects a sweep goes over, as far as one does: the file's, and those
/// the editor has written since — a page brought in from another document is
/// nothing but such.
fn objects(editor: &DocumentEditor) -> Vec<u32> {
    let mut numbers = editor.object_numbers();
    numbers.truncate(MAX_SWEPT_OBJECTS);
    numbers
}

/// Whether a dictionary says that it is a font, as 9.5 requires of one.
fn says_font(editor: &DocumentEditor, dict: &Dict) -> bool {
    named_at(editor, dict, b"Type").as_deref() == Some(b"Font".as_slice())
}

/// The fonts that embed a program, as [`sweep`] finds them.
#[derive(Default)]
struct Swept {
    sites: Vec<Site>,
    /// Those whose descendant or descriptor is written inside the dictionary
    /// that has it, so that there is no object of it to name.
    inline: Vec<ObjRef>,
}

/// Every font dictionary among `numbers` that embeds a program: each object
/// that says it is a font, and each of `seen`, which a resource dictionary
/// names as one.
///
/// A sweep of the objects there are rather than a walk of the page tree,
/// because the question it answers is "is there any font naming this program
/// that the walk did not reach" — which a walk cannot answer about itself.
fn sweep(
    editor: &DocumentEditor,
    doc: &Arc<CosDocument>,
    numbers: &[u32],
    seen: &BTreeSet<ObjRef>,
) -> Swept {
    let mut found = Swept::default();
    let mut descendants: HashSet<u32> = HashSet::new();

    for &number in numbers {
        let reference = ObjRef::new(number, 0);
        let Some(object) = editor.get(reference) else {
            continue;
        };
        let Some(dict) = object.as_dict() else {
            continue;
        };
        if !(says_font(editor, dict) || seen.contains(&reference)) {
            continue;
        }
        let subtype = named_at(editor, dict, b"Subtype").map(|b| b.to_vec());

        let base_font = named_at(editor, dict, b"BaseFont")
            .map(|b| b.to_vec())
            .unwrap_or_default();

        // 9.7.6: a Type 0 font has no descriptor of its own; the descendant
        // carries it, and both dictionaries name the face.
        let stated = if subtype.as_deref() == Some(b"Type0".as_slice()) {
            let array = editor.resolve_key(dict, Name::DESCENDANT_FONTS);
            array.as_array().and_then(<[Object]>::first).cloned()
        } else {
            None
        };
        let descendant = stated.as_ref().and_then(|of| editor.object_named(of));
        if let Some(descendant) = descendant {
            descendants.insert(descendant.num);
        }

        let holder = stated.as_ref().map(|of| editor.resolve(of));
        let holder = match &holder {
            Some(holder) => match holder.as_dict() {
                Some(holder) => holder,
                None => continue,
            },
            None => dict,
        };
        let Some(descriptor) = holder.get(Name::FONT_DESCRIPTOR) else {
            continue;
        };
        let face = named_at(editor, holder, b"BaseFont");
        let face = face.map_or_else(|| base_font.clone(), |name| name.to_vec());
        let described = editor.resolve(descriptor);
        let Some(key) = described.as_dict().and_then(|of| program_key(doc, of)) else {
            continue;
        };
        let descriptor = editor.object_named(descriptor);
        let is_apart = descendant.is_some() == stated.is_some();
        let Some(descriptor) = descriptor.filter(|_| is_apart) else {
            found.inline.push(reference);
            continue;
        };

        found.sites.push(Site {
            font: reference,
            descendant,
            descriptor,
            base_font,
            face,
            key,
        });
    }

    // A descendant CIDFont is a font dictionary in its own right and was swept
    // as one. It is not a font any resource dictionary names, so keeping it
    // would make every composite font's program `ScopeNotWalked`.
    let is_named = |font: &ObjRef| !descendants.contains(&font.num);
    found.sites.retain(|site| is_named(&site.font));
    found.inline.retain(is_named);
    found
}

/// Makes the descendant and the descriptor of the font at `font` objects of
/// their own, where they stand inside the dictionary that has them
/// ([`Swept::inline`]), and has that name them.
///
/// Table 121 has the descendant in an array, by a reference or not; a
/// descriptor has to be an object (Tables 111 and 117), and is read where it
/// is none. The program such a font names is cut for what it shows as well, and
/// the font takes the name of the cut.
fn set_apart(editor: &mut DocumentEditor, font: ObjRef) {
    let dict_at = |editor: &DocumentEditor, at: ObjRef| match editor.get(at) {
        Some(Object::Dict(dict)) => Some(dict),
        _ => None,
    };
    let Some(mut dict) = dict_at(editor, font) else {
        return;
    };
    let subtype = named_at(editor, &dict, b"Subtype");
    let is_composite = subtype.as_deref() == Some(b"Type0".as_slice());
    let mut holder = font;
    let stated = dict.get(Name::DESCENDANT_FONTS).cloned();
    if let Some(stated) = stated.filter(|_| is_composite) {
        let array = editor.resolve(&stated);
        let mut array = array.as_array().map(<[Object]>::to_vec).unwrap_or_default();
        match array.first_mut() {
            Some(first @ Object::Dict(_)) => {
                holder = editor.allocate();
                let descendant = std::mem::replace(first, Object::Ref(holder));
                editor.put_stated(holder, descendant);
                match editor.object_named(&stated) {
                    Some(list) => editor.put(list, Object::Array(array)),
                    None => {
                        dict.insert(Name::DESCENDANT_FONTS, Object::Array(array));
                        editor.put(font, Object::Dict(dict));
                    }
                }
            }
            Some(first) => holder = editor.object_named(first).unwrap_or(font),
            None => {}
        }
    }
    let Some(mut dict) = dict_at(editor, holder) else {
        return;
    };
    let descriptor = dict.get(Name::FONT_DESCRIPTOR);
    if let Some(descriptor @ Object::Dict(_)) = descriptor.cloned() {
        let at = editor.allocate();
        editor.put_stated(at, descriptor);
        dict.insert(Name::FONT_DESCRIPTOR, Object::Ref(at));
        editor.put(holder, Object::Dict(dict));
    }
}

/// Font programs the document embeds that no font dictionary reaches.
///
/// [`sweep`] starts at `/Type /Font` and walks down to the program, so a
/// program whose descriptor nothing names is invisible to it — there is no
/// font, so there is no encoding and no glyph usage, and nothing to subset
/// against. That much is correct. What was wrong is that such a program was
/// also **unreported**: a `Rewrite` keeps unreferenced objects unless
/// `garbage_collect` asks otherwise, so the outlines are still in the output
/// and the one list a caller reads to find out did not mention them.
///
/// Found by the corpus census rather than by a fixture (73 programs in eight
/// of the 5 605 fetched documents), which is the half of this a document this
/// project wrote could not have shown: this project's writer does not emit
/// descriptors nothing names.
///
/// The test is "carries a `/FontFile*` reference and is not itself a font
/// dictionary", not "`/Type /FontDescriptor`". The key that names a program is
/// the evidence that there is one; Table 122 requires the `/Type` and real
/// producers omit it, and a descriptor skipped for a missing `/Type` is
/// exactly the disclosure this is here to name.
fn orphans(
    editor: &DocumentEditor,
    doc: &Arc<CosDocument>,
    numbers: &[u32],
    covered: &BTreeSet<u32>,
    op: &Operation,
) -> Vec<Untouched> {
    let mut out: Vec<Untouched> = Vec::new();
    let mut seen: BTreeSet<u32> = BTreeSet::new();

    for &number in numbers {
        let at = ObjRef::new(number, 0);
        let Some(object) = editor.get(at) else {
            continue;
        };
        // A plain dictionary, never a stream: a descriptor is one (9.8.1), and
        // a stream's dictionary carrying a `/FontFile*` would be a stream that
        // embeds a font program, which is not a thing.
        let Object::Dict(dict) = &object else {
            continue;
        };
        if says_font(editor, dict) {
            continue;
        }
        let Some(key) = program_key(doc, dict).filter(|_| !editor.is_stream(at)) else {
            continue;
        };
        let Some(program) = dict.get_ref(doc.intern(file_key(key))) else {
            continue;
        };
        if covered.contains(&program.num) || !seen.insert(program.num) {
            continue;
        }
        let Some(bytes) = bytes_of(editor, program, op) else {
            continue;
        };
        // 9.8.1: the descriptor's own `/FontName`, since there is no font
        // dictionary to take a `/BaseFont` from.
        let base_font = named_at(editor, dict, b"FontName")
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();

        out.push(Untouched {
            program,
            base_font,
            bytes: bytes.len(),
            reason: UntouchedReason::NoFontNamesIt,
        });
    }
    out
}

/// Which `/FontFile*` key a descriptor carries (9.9, Table 126).
fn program_key(doc: &CosDocument, descriptor: &Dict) -> Option<cos_font::ProgramKey> {
    for (key, which) in [
        (b"FontFile2".as_slice(), cos_font::ProgramKey::FontFile2),
        (b"FontFile3", cos_font::ProgramKey::FontFile3),
        (b"FontFile", cos_font::ProgramKey::FontFile),
    ] {
        if descriptor.get_ref(doc.intern(key)).is_some() {
            return Some(which);
        }
    }
    None
}

/// The stream a site's descriptor points at.
fn program_of(editor: &DocumentEditor, doc: &CosDocument, site: &Site) -> Option<ObjRef> {
    let descriptor = editor.get(site.descriptor)?;
    let descriptor = descriptor.as_dict()?;
    descriptor.get_ref(doc.intern(file_key(site.key)))
}

/// The key a descriptor names its program under.
fn file_key(key: cos_font::ProgramKey) -> &'static [u8] {
    match key {
        cos_font::ProgramKey::FontFile => b"FontFile",
        cos_font::ProgramKey::FontFile2 => b"FontFile2",
        cos_font::ProgramKey::FontFile3 => b"FontFile3",
    }
}

/// Makes one job of those whose streams hold one program (*One program, two
/// font dictionaries*): every font of theirs names the first of the streams,
/// and the others go. Where one of them has to stay whole the one there is
/// does, as a stream does that two fonts name.
///
/// Only programs under one name are read for it. A font written into a
/// resource dictionary has no object to be told of another stream, so one that
/// such a font names is the one that stays.
fn join_equal(
    editor: &mut DocumentEditor,
    jobs: &mut BTreeMap<ObjRef, Job>,
    usage: &Usage,
    op: &Operation,
) -> Vec<Joined> {
    /// What says what a stream holds, the `/Subtype` a `/FontFile3` has, and
    /// what it holds, its length first.
    type Held = (Option<Name>, usize, Arc<Vec<u8>>);

    let mut named: BTreeMap<Vec<u8>, Vec<ObjRef>> = BTreeMap::new();
    for (program, job) in jobs.iter() {
        let name = strip_tag(&job.base_font).to_vec();
        named.entry(name).or_default().push(*program);
    }
    let mut joined = Vec::new();
    for programs in named.into_values().filter(|programs| programs.len() > 1) {
        let stays = |program: &ObjRef| usage.direct.contains_key(program);
        let (fixed, others): (Vec<ObjRef>, Vec<ObjRef>) = programs.into_iter().partition(stays);
        let mut first: BTreeMap<Held, ObjRef> = BTreeMap::new();
        for program in fixed.iter().chain(&others).copied() {
            let Some(job) = jobs.get_mut(&program) else {
                continue;
            };
            let Some(bytes) = job.read(editor, program, op) else {
                continue;
            };
            let length = bytes.len();
            let held = (subtype_of(editor, program), length, bytes);
            let into = *first.entry(held).or_insert(program);
            if into == program || fixed.contains(&program) {
                continue;
            }
            let Some(job) = jobs.remove(&program) else {
                continue;
            };
            point_at(editor, &job, into, false);
            editor.delete(program);
            joined.push(Joined {
                program,
                into,
                base_font: String::from_utf8_lossy(&job.base_font).into_owned(),
                bytes: length,
            });
            if let Some(held) = jobs.get_mut(&into) {
                held.sites.extend(job.sites);
                held.glyphs.extend(job.glyphs);
                held.refused = held.refused.or(job.refused);
            }
        }
    }
    joined
}

/// The `/Subtype` of a program's stream, which says what a `/FontFile3` holds.
fn subtype_of(editor: &DocumentEditor, program: ObjRef) -> Option<Name> {
    let stream = editor.get(program)?;
    let dict = stream.as_dict()?;
    editor.resolve_key(dict, Name::SUBTYPE).as_name()
}

/// What a cut makes of a program, `None` where it cannot be rebuilt, and why a
/// Type 1 program that was to be converted is not.
type Reduced = (Option<Cut>, Option<UnconvertedReason>);

/// One job's program cut down to its glyphs. Where `convert` asks for it a Type
/// 1 program is converted and cut as a CFF, and one that cannot be is cut as a
/// Type 1 program, with the reason.
fn reduced(
    editor: &DocumentEditor,
    bytes: &[u8],
    job: &Job,
    usage: &Usage,
    convert: bool,
) -> Reduced {
    let is_type1 = matches!(job.key(), Some(cos_font::ProgramKey::FontFile));
    let converted = match convert && is_type1 {
        true => convert_type1(editor, bytes, job, usage),
        false => None,
    };
    match converted {
        Some(Ok(cut)) => (Some(cut), None),
        Some(Err(reason)) => (cut(bytes, job), Some(reason)),
        None => (cut(bytes, job), None),
    }
}

/// A program cut down, and what its stream and its descriptors state of it.
struct Cut {
    bytes: Vec<u8>,
    /// ISO 32000-2 Table 125's three lengths, for a Type 1 program.
    lengths: Option<[usize; 3]>,
    /// The glyph names a Type 1 subset keeps, for `/CharSet`.
    names: Option<Vec<Vec<u8>>>,
    /// Whether this is a Type 1 program converted to CFF, written as
    /// `/FontFile3 /Subtype /Type1C`.
    converted: bool,
}

/// Cuts one job's program down to its glyphs, or `None` where it cannot be
/// rebuilt.
///
/// A `/FontFile` program goes to [`tinker_pdf_font::subset_type1`]; one it
/// refuses by name stays whole, and a `/FontFile` whose bytes are no Type 1
/// program at all is cut as what they are, as every other program is, by
/// [`tinker_pdf_font::subset`] (`docs/design/subsetting.md`, *Type 1 on
/// save*).
fn cut(bytes: &[u8], job: &Job) -> Option<Cut> {
    if matches!(job.key(), Some(cos_font::ProgramKey::FontFile)) {
        match tinker_pdf_font::subset_type1(bytes, &job.glyphs) {
            Ok(subset) => {
                return Some(Cut {
                    bytes: subset.program,
                    lengths: Some(subset.lengths),
                    names: Some(subset.names),
                    converted: false,
                })
            }
            Err(_) if tinker_pdf_font::Type1::parse(bytes).is_some() => return None,
            Err(_) => {}
        }
    }
    tinker_pdf_font::subset(bytes, &job.glyphs).map(|bytes| Cut {
        bytes,
        lengths: None,
        names: None,
        converted: false,
    })
}

/// One Type 1 job converted to CFF and cut to its glyphs
/// (`docs/design/subsetting.md`, *When a save converts*): `None` for bytes
/// that are no Type 1 program, which are cut as what they are, and otherwise
/// the cut, or why the program stays Type 1.
///
/// Before the cut is taken every code the walk saw shown through the job's
/// fonts is read again, through a CFF program's route
/// ([`crate::resources::cff_glyph`]), against the glyph the Type 1 program
/// drew it by ([`crate::resources::type1_selection`]): the converter draws
/// every glyph as the program does, and this is what says a page reaches the
/// same glyphs.
fn convert_type1(
    editor: &DocumentEditor,
    bytes: &[u8],
    job: &Job,
    usage: &Usage,
) -> Option<Result<Cut, UnconvertedReason>> {
    let type1 = tinker_pdf_font::Type1::parse(bytes)?;
    let converted = match tinker_pdf_font::type1_to_cff(bytes) {
        Ok(converted) => converted,
        Err(why) => return Some(Err(UnconvertedReason::Refused(why))),
    };
    let Some(cff) = tinker_pdf_font::Cff::parse(&converted.program) else {
        return Some(Err(UnconvertedReason::NotSmaller));
    };
    for site in &job.sites {
        if usage.overflow.contains(&site.font) {
            return Some(Err(UnconvertedReason::CodesUnchecked));
        }
        let Some(Object::Dict(dict)) = editor.get(site.font) else {
            return Some(Err(UnconvertedReason::CodesUnchecked));
        };
        let font = cos_font::read_in(editor, &dict);
        for &code in usage.codes.get(&site.font).into_iter().flatten() {
            let drawn = crate::resources::type1_selection(&type1, &font, code)
                .filter(|selection| selection.stated)
                .and_then(|selection| converted.glyphs.get(usize::from(selection.glyph)).copied());
            if drawn.is_none() || crate::resources::cff_glyph(&cff, &font, code) != drawn {
                return Some(Err(UnconvertedReason::DrawsAnotherGlyph));
            }
        }
    }
    let glyphs: BTreeSet<u16> = crate::sort::set(
        job.glyphs
            .iter()
            .filter_map(|glyph| converted.glyphs.get(usize::from(*glyph)).copied()),
    );
    match tinker_pdf_font::subset_cff(&converted.program, &glyphs) {
        Some(cut) if cut.len() < bytes.len() => Some(Ok(Cut {
            bytes: cut,
            lengths: None,
            names: None,
            converted: true,
        })),
        _ => Some(Err(UnconvertedReason::NotSmaller)),
    }
}

/// Has every descriptor of `job` name `program`: under the key it named its
/// own by, or, for a Type 1 program `converted` to a CFF, under `/FontFile3`,
/// where Table 126 puts one, its `/Subtype /Type1C` saying what it is.
fn point_at(editor: &mut DocumentEditor, job: &Job, program: ObjRef, converted: bool) {
    let mut done: HashSet<u32> = HashSet::new();
    for site in &job.sites {
        if !done.insert(site.descriptor.num) {
            continue;
        }
        let Some(Object::Dict(dict)) = editor.get(site.descriptor) else {
            continue;
        };
        let from = editor.intern(file_key(site.key));
        let to = match converted {
            true => editor.intern(b"FontFile3"),
            false => from,
        };
        let mut rebuilt = Dict::with_capacity(dict.len());
        for (name, value) in dict.iter() {
            if *name == from {
                rebuilt.insert(to, Object::Ref(program));
            } else {
                rebuilt.insert(*name, value.clone());
            }
        }
        editor.put(site.descriptor, Object::Dict(rebuilt));
    }
}

/// Replaces the program, keeping the stream's dictionary consistent with it.
fn write_program(editor: &mut DocumentEditor, program: ObjRef, job: &Job, reduced: Cut) {
    let existing = editor
        .get(program)
        .and_then(|o| o.as_dict().cloned())
        .unwrap_or_default();

    let mut dict = Dict::new();
    // `/Subtype` is what a `/FontFile3` *is* (Table 126) — `/Type1C`,
    // `/CIDFontType0C`, `/OpenType` — and the subsetter does not change which.
    // A Type 1 program converted to CFF is `/Type1C` from here on.
    if reduced.converted {
        let type1c = editor.intern(b"Type1C");
        dict.insert(Name::SUBTYPE, Object::Name(type1c));
    } else if let Some(subtype) = editor.resolve_key(&existing, Name::SUBTYPE).as_name() {
        dict.insert(Name::SUBTYPE, Object::Name(subtype));
    }
    // Table 126: `/Length1` is the decoded length of a `/FontFile2` program,
    // so it moves with the program. A `/FontFile3` has none — its `/Subtype`
    // says what the bytes are — and a stale one is dropped rather than
    // carried, because a number that is wrong is worse than one that is
    // absent. A Type 1 program's three — its clear text, its encrypted
    // portion and its trailer (ISO 32000-2 Table 125) — are the subset's.
    //
    // The filter keys are deliberately not copied: `put_stream` is handed the
    // decoded bytes and computes `/Length` for them, so a `/Filter` carried
    // over would declare an encoding these bytes are not in.
    let length = |n: usize| Object::Int(i64::try_from(n).unwrap_or(i64::MAX));
    if let Some([clear, encrypted, fixed]) = reduced.lengths {
        dict.insert(editor.intern(b"Length1"), length(clear));
        dict.insert(editor.intern(b"Length2"), length(encrypted));
        dict.insert(editor.intern(b"Length3"), length(fixed));
    } else if job.is_under(cos_font::ProgramKey::FontFile2) {
        dict.insert(editor.intern(b"Length1"), length(reduced.bytes.len()));
    }

    editor.put_stream(
        program,
        StreamData {
            dict,
            data: reduced.bytes,
        },
    );
}

/// Rewrites the `/CharSet` of every descriptor of `job` that carries one to
/// the names a Type 1 subset keeps (ISO 32000-2 Table 120: each name in PDF
/// syntax, `.notdef` omitted), or drops it where a name cannot be written as
/// a PDF name — one holding a NUL byte, or none at all (7.3.5) — since a
/// `/CharSet` that lists less than the program holds is worse than none. A
/// descriptor with none gains none: PDF 2.0 deprecates the entry, and the
/// face, which was not a subset, carried none.
fn charset(editor: &mut DocumentEditor, job: &Job, names: &[Vec<u8>]) {
    let key = editor.intern(b"CharSet");
    let written = charset_names(names);
    let mut done: HashSet<u32> = HashSet::new();
    for site in &job.sites {
        if !done.insert(site.descriptor.num) {
            continue;
        }
        let Some(Object::Dict(dict)) = editor.get(site.descriptor) else {
            continue;
        };
        if !dict.contains_key(key) {
            continue;
        }
        let mut rebuilt = Dict::with_capacity(dict.len());
        for (name, value) in dict.iter() {
            if *name != key {
                rebuilt.insert(*name, value.clone());
            } else if let Some(written) = &written {
                rebuilt.insert(key, Object::String(PdfString::literal(written.clone())));
            }
        }
        editor.put(site.descriptor, Object::Dict(rebuilt));
    }
}

/// A `/CharSet` string for `names`: each a PDF name, a byte outside 7.3.5's
/// regular characters written as `#` and two hexadecimal digits, `.notdef`
/// omitted; `None` where a name holds a NUL byte or nothing, which no name
/// can spell.
fn charset_names(names: &[Vec<u8>]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for name in names {
        if name.as_slice() == b".notdef" {
            continue;
        }
        if name.is_empty() || name.contains(&0) {
            return None;
        }
        out.push(b'/');
        for &byte in name {
            let regular = (0x21..=0x7E).contains(&byte) && !b"()<>[]{}/%#".contains(&byte);
            if regular {
                out.push(byte);
            } else {
                out.extend_from_slice(format!("#{byte:02X}").as_bytes());
            }
        }
    }
    Some(out)
}

impl Job {
    /// A program that a font of this `/BaseFont` is the first to name.
    fn named(base_font: &[u8]) -> Job {
        Job {
            base_font: base_font.to_vec(),
            ..Job::default()
        }
    }

    /// Whether some font names the program under `key`.
    fn is_under(&self, key: cos_font::ProgramKey) -> bool {
        self.sites.iter().any(|site| site.key == key)
    }

    /// The program's bytes, read the once.
    fn read(
        &mut self,
        editor: &DocumentEditor,
        program: ObjRef,
        op: &Operation,
    ) -> Option<Arc<Vec<u8>>> {
        if self.bytes.is_none() {
            self.bytes = bytes_of(editor, program, op);
        }
        self.bytes.clone()
    }

    /// Which key named the program, when every site agrees.
    fn key(&self) -> Option<cos_font::ProgramKey> {
        let first = self.sites.first()?.key;
        self.sites.iter().all(|s| s.key == first).then_some(first)
    }
}

/// Puts 9.6.4's subset tag on every name that has to carry it, and returns the
/// name it wrote the last font under.
fn rename(editor: &mut DocumentEditor, doc: &CosDocument, job: &Job, tag: &[u8]) -> String {
    let mut written = String::new();
    for site in &job.sites {
        let tagged = |name: &[u8]| [tag, strip_tag(name)].concat();
        let own = tagged(&site.base_font);
        written = String::from_utf8_lossy(&own).into_owned();
        let own = editor.intern(&own);
        set_name(editor, doc, site.font, b"BaseFont", own);
        // The descendant and the descriptor, whose `/FontName` shall be the name
        // of the dictionary that has it (9.8.1), go by the face's own.
        let face = editor.intern(&tagged(&site.face));
        if let Some(descendant) = site.descendant {
            set_name(editor, doc, descendant, b"BaseFont", face);
        }
        set_name(editor, doc, site.descriptor, b"FontName", face);
    }
    written
}

fn set_name(editor: &mut DocumentEditor, doc: &CosDocument, at: ObjRef, key: &[u8], value: Name) {
    let _ = doc;
    let Some(Object::Dict(mut dict)) = editor.get(at) else {
        return;
    };
    dict.insert(editor.intern(key), Object::Name(value));
    editor.put(at, Object::Dict(dict));
}

/// A `/BaseFont` with any 9.6.4 subset tag taken off.
///
/// The tag names *a set of glyphs*, so one already there named the set the
/// producer kept and says nothing true about the set this pass kept. Stacking
/// a second tag in front of it would produce `ABCDEF+GHIJKL+Times`, which is
/// not a name 9.6.4 describes.
///
/// The shape is exact — six upper-case letters then a plus — because anything
/// looser eats a real name: `A+B` is a font called `A+B`.
pub(crate) fn strip_tag(base_font: &[u8]) -> &[u8] {
    if base_font.len() > 7
        && base_font[6] == b'+'
        && base_font[..6].iter().all(|b| b.is_ascii_uppercase())
    {
        return &base_font[7..];
    }
    base_font
}

// ---------------------------------------------------------------------------
// Extending an embedded subset (FT-11.9).
// ---------------------------------------------------------------------------

/// What [`extend`] wrote: the program it extended, the name every font
/// naming it is written under now, and the program's size before and after.
///
/// How much a document grows by a letter that its font did not have:
///
/// ```
/// # use std::collections::BTreeSet;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::subset::{extend, Extension};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_embedded_font(b"F", b"TwoColours", &face);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, " "));
/// # let document = Document::open(builder.finish())?;
/// # let font = document.fonts()[0].reference.ok_or("it has no object")?;
/// # let mut editor = document.editor();
/// # let letters = BTreeSet::from([1]);
/// let grown = |done: &Extension| done.after - done.before;
/// let done = extend(&mut editor, font, &face, &letters)?;
/// assert!((1..100).contains(&grown(&done)), "bytes, for one letter");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Extension {
    /// The stream the program is in.
    pub program: ObjRef,
    /// The `/BaseFont` the font is written with now, its new subset tag
    /// included.
    pub base_font: String,
    /// How many bytes the program carried before.
    pub before: usize,
    /// How many it carries now.
    pub after: usize,
}

/// Why [`extend`] wrote nothing.
///
/// What to say to whoever wrote a letter that a document's font does not have:
///
/// ```
/// # use std::collections::BTreeSet;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::subset::{extend, ExtendError};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "Tides"));
/// # let document = Document::open(builder.finish())?;
/// # let font = document.fonts()[0].reference.ok_or("it has no object")?;
/// # let (mut editor, face, letters) = (document.editor(), b"", BTreeSet::new());
/// let told = match extend(&mut editor, font, face, &letters) {
///     Ok(_) => "It is there now.",
///     Err(ExtendError::NoProgram) => "The document does not bring this font.",
///     Err(_) => "Choose the very font that the document was made with.",
/// };
/// assert_eq!(told, "The document does not bring this font.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ExtendError {
    /// The object is no font dictionary whose descriptor — its descendant's,
    /// for a composite font — embeds a program.
    ///
    /// Remedy: name the object of a font that embeds a program, or embed one.
    NoProgram,
    /// The program's stream does not decode.
    ///
    /// Remedy: get a whole copy of the file, or embed the font again.
    Unreadable,
    /// [`tinker_pdf_font::extend_subset`] refused, by name: most often the
    /// face is not the one the subset was cut from.
    Refused(ExtendRefusal),
}

impl core::fmt::Display for ExtendError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ExtendError::NoProgram => f.write_str("the object is no font that embeds a program"),
            ExtendError::Unreadable => f.write_str("the program's stream does not decode"),
            ExtendError::Refused(why) => write!(f, "the subset was not extended: {why}"),
        }
    }
}

impl std::error::Error for ExtendError {}

/// Adds `glyphs` of `face` to the embedded subset the font at `font` draws
/// with, in place (`docs/design/subsetting.md`, *Extension*): what an editor
/// adding text to a document over a subset font needs.
///
/// `face` must be the face the subset was cut from, which
/// [`tinker_pdf_font::extend_subset`]'s source test proves; the program is
/// then the face cut to the glyphs the subset keeps and to `glyphs` — glyph
/// indices of the face, or for a Type 1 program its charstrings' positions in
/// the face — every glyph the subset kept drawing as it did. It is written
/// over the program's stream, with a TrueType program's `/Length1` and a
/// Type 1 program's three lengths stated, and every font dictionary naming
/// that program, its descendant and its descriptor take a new 9.6.4 subset
/// tag, since the tag names a set of glyphs; a Type 1 descriptor carrying
/// `/CharSet` has it rewritten to the new names. Which codes reach the new
/// glyphs — the font's `/Encoding`, `/Widths`, `/W`, `/ToUnicode` — is the
/// caller's to write, and nothing here touches them.
///
/// A later save cuts the program to the glyphs the pages draw unless it is
/// asked to keep it ([`crate::write::FontPolicy::Keep`]), so a caller adds
/// the text that draws the new glyphs before it saves.
///
/// # Errors
///
/// [`ExtendError::NoProgram`] for an object that is no font embedding a
/// program, [`ExtendError::Unreadable`] for a program that does not decode,
/// and [`ExtendError::Refused`] where the font crate refuses; the editor is
/// then as it was.
///
/// A word that needs a letter which the font of a document was cut without:
///
/// ```
/// # use std::collections::BTreeSet;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::subset::{extend, Extension};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_embedded_font(b"F", b"TwoColours", &face);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, " "));
/// # let document = Document::open(builder.finish())?;
/// let font = document.fonts()[0].reference.ok_or("it has no object")?;
/// let mut editor = document.editor();
/// let letter = tinker_pdf::FontMetrics::from_bytes(face.clone())?.glyph_for_char('A');
/// let letters: BTreeSet<u16> = letter.into_iter().collect();
/// let done: Extension = extend(&mut editor, font, &face, &letters)?;
/// assert!(done.after > done.before && done.base_font.ends_with("+TwoColours"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn extend(
    editor: &mut DocumentEditor,
    font: ObjRef,
    face: &[u8],
    glyphs: &BTreeSet<u16>,
) -> Result<Extension, ExtendError> {
    let _entry = editor.enter("subset::extend");
    let mut sites = Sites::of(editor);
    sites.name(editor, [font]);
    let program = sites.program_of(font).ok_or(ExtendError::NoProgram)?;
    let grown = sites.grown(editor, program, face, glyphs)?;
    Ok(grown.write(editor, &mut Vec::new()))
}

/// The fonts of a document that embed a program: what a program that is written again
/// is renamed in.
#[derive(Debug)]
pub(crate) struct Sites {
    by_program: BTreeMap<ObjRef, Vec<Site>>,
    /// Those that do not say they are fonts, and are because a resource dictionary
    /// names each as one.
    silent: BTreeSet<ObjRef>,
}

impl Sites {
    /// Those `editor` has: the file's, and the ones it has written itself.
    pub(crate) fn of(editor: &DocumentEditor) -> Sites {
        Sites::with(editor, BTreeSet::new())
    }

    fn with(editor: &DocumentEditor, silent: BTreeSet<ObjRef>) -> Sites {
        let doc = editor.shared_document();
        let mut by_program: BTreeMap<ObjRef, Vec<Site>> = BTreeMap::new();
        for site in sweep(editor, &doc, &objects(editor), &silent).sites {
            if let Some(program) = program_of(editor, &doc, &site) {
                by_program.entry(program).or_default().push(site);
            }
        }
        Sites { by_program, silent }
    }

    /// Has `fonts` among them, which resource dictionaries name as fonts, whatever they
    /// say of themselves.
    pub(crate) fn name(
        &mut self,
        editor: &DocumentEditor,
        fonts: impl IntoIterator<Item = ObjRef>,
    ) {
        let is_silent = |font: &ObjRef| {
            let object = editor.get(*font);
            let dict = object.as_ref().and_then(Object::as_dict);
            dict.is_some_and(|dict| !says_font(editor, dict))
        };
        let mut silent = self.silent.clone();
        silent.extend(fonts.into_iter().filter(is_silent));
        if silent != self.silent {
            *self = Sites::with(editor, silent);
        }
    }

    /// The program the font at `font` embeds.
    fn program_of(&self, font: ObjRef) -> Option<ObjRef> {
        let mut sites = self.by_program.iter();
        let names = |sites: &[Site]| sites.iter().any(|site| site.font == font);
        let (program, _) = sites.find(|(_, sites)| names(sites))?;
        Some(*program)
    }

    /// `program` with `glyphs` of `face` as well, as [`extend`] writes it, and nothing
    /// written: for a caller that works an edit out whole before it changes anything.
    ///
    /// # Errors
    ///
    /// [`ExtendError`], as [`extend`]'s.
    pub(crate) fn grown(
        &self,
        editor: &DocumentEditor,
        program: ObjRef,
        face: &[u8],
        glyphs: &BTreeSet<u16>,
    ) -> Result<Grown, ExtendError> {
        // Every font naming the program draws with it, and every one is renamed.
        let sites = self.by_program.get(&program);
        let job = Job {
            sites: sites.ok_or(ExtendError::NoProgram)?.clone(),
            ..Job::default()
        };
        let op = Operation::new(editor.work().cloned());
        let bytes = bytes_of(editor, program, &op).ok_or(ExtendError::Unreadable)?;
        let extended =
            tinker_pdf_font::extend_subset(&bytes, face, glyphs).map_err(ExtendError::Refused)?;
        Ok(Grown {
            program,
            before: bytes.len(),
            listed: listed_cids(editor, &job, &extended.program, face),
            job,
            cut: Cut {
                bytes: extended.program,
                lengths: extended.lengths,
                names: extended.names,
                converted: false,
            },
        })
    }
}

/// A program worked out with more glyphs of the face it was cut from, and not
/// written.
pub(crate) struct Grown {
    program: ObjRef,
    /// The fonts that name it.
    job: Job,
    before: usize,
    cut: Cut,
    /// The streams that list its CIDs, as they are to be.
    listed: Vec<(ObjRef, Vec<u8>)>,
}

impl Grown {
    /// Writes it over the program and has every font that names it say so, telling
    /// `written` of each object that is.
    pub(crate) fn write(self, editor: &mut DocumentEditor, written: &mut Vec<ObjRef>) -> Extension {
        let Grown {
            program,
            job,
            before,
            cut,
            listed,
        } = self;
        let doc = editor.shared_document();
        let tag = subset_tag(&cut.bytes);
        let after = cut.bytes.len();
        let names = cut.names.clone();
        write_program(editor, program, &job, cut);
        let base_font = rename(editor, &doc, &job, &tag);
        if let Some(names) = names {
            charset(editor, &job, &names);
        }
        written.push(program);
        for site in &job.sites {
            let named = [Some(site.font), site.descendant, Some(site.descriptor)];
            for object in named.into_iter().flatten() {
                if !written.contains(&object) {
                    written.push(object);
                }
            }
        }
        for (stream, data) in listed {
            let dict = Dict::new();
            editor.put_stream(stream, StreamData { dict, data });
            written.push(stream);
        }
        Extension {
            program,
            base_font,
            before,
            after,
        }
    }
}

/// The `/CIDSet` of each descriptor of `job` that has one, as it is for `program`, cut
/// from `face` (ISO 32000-2 Table 122): a bit for each CID the program holds a glyph
/// of, the first the highest of its byte.
fn listed_cids(
    editor: &DocumentEditor,
    job: &Job,
    program: &[u8],
    face: &[u8],
) -> Vec<(ObjRef, Vec<u8>)> {
    let key = editor.intern(b"CIDSet");
    let mut listed: Vec<(ObjRef, Vec<u8>)> = Vec::new();
    for site in &job.sites {
        let dict = |at: ObjRef| editor.get(at).and_then(|object| object.as_dict().cloned());
        let set = dict(site.descriptor).and_then(|descriptor| descriptor.get_ref(key));
        let Some((set, font)) = set.zip(dict(site.font)) else {
            continue;
        };
        if listed.iter().any(|(done, _)| *done == set) {
            continue;
        }
        let font = cos_font::read_in(editor, &font);
        let sfnt = tinker_pdf_font::Sfnt::parse(program);
        let table = match &sfnt {
            Some(sfnt) => sfnt.table(u32::from_be_bytes(*b"CFF ")),
            None => Some(program),
        };
        let cff = table.and_then(tinker_pdf_font::Cff::parse);
        let held = tinker_pdf_font::glyphs_kept(program, face).unwrap_or_default();
        listed.push((set, cid_set(&font, cff.as_ref(), &held)));
    }
    listed
}

/// The `/CIDSet` of a font whose program holds the glyphs `held` (ISO 32000-2 Table
/// 122): a bit for each CID that one of them is drawn for, the first the highest of its
/// byte. `cff` is the program, where it is one.
fn cid_set(
    font: &cos_font::Font,
    cff: Option<&tinker_pdf_font::Cff<'_>>,
    held: &BTreeSet<u16>,
) -> Vec<u8> {
    // 9.7.4.2: by the program's own CIDs, by its glyphs' numbers, or by the map from
    // one to the other, which has glyph 0 for a CID it says nothing of.
    let cids: Vec<u16> = match cff {
        Some(cff) if cff.is_cid() => {
            let cids = held.iter().filter_map(|glyph| cff.cid_for_gid(*glyph));
            cids.collect()
        }
        Some(_) => held.iter().copied().collect(),
        None => {
            let glyph = |cid: u16| font.gid_for_cid(u32::from(cid));
            let cids = (0..=u16::MAX).filter(|cid| match glyph(*cid) {
                0 => *cid == 0,
                glyph => held.contains(&glyph),
            });
            cids.collect()
        }
    };
    let mut bits: Vec<u8> = Vec::new();
    for cid in cids {
        let at = usize::from(cid / 8);
        if bits.len() <= at {
            bits.resize(at + 1, 0);
        }
        bits[at] |= 0x80 >> (cid % 8);
    }
    bits
}

// ---------------------------------------------------------------------------
// Tests.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_six_letter_tag_and_a_plus_come_off_a_base_font() {
        assert_eq!(strip_tag(b"ABCDEF+Times-Roman"), b"Times-Roman");
    }

    #[test]
    fn a_name_that_merely_contains_a_plus_is_not_a_tag() {
        // `A+B` is a font called `A+B`, and a looser test would eat the name.
        assert_eq!(strip_tag(b"A+B"), b"A+B");
        assert_eq!(strip_tag(b"abcdef+Times"), b"abcdef+Times");
        assert_eq!(strip_tag(b"ABCDE+Times"), b"ABCDE+Times");
        // Six letters, a plus, and nothing after it is not a name with a tag
        // on it — stripping would leave the font with no name at all.
        assert_eq!(strip_tag(b"ABCDEF+"), b"ABCDEF+");
    }

    #[test]
    fn an_untagged_name_is_returned_whole() {
        assert_eq!(strip_tag(b"Times-Roman"), b"Times-Roman");
        assert_eq!(strip_tag(b""), b"");
    }

    /// Table 120's `/CharSet` names each kept glyph as a PDF name, `.notdef`
    /// left out and every byte outside 7.3.5's regular characters written as
    /// `#` and two hexadecimal digits; a name no PDF name can spell drops the
    /// entry rather than listing less than the program holds.
    #[test]
    fn a_charset_spells_each_name_and_refuses_what_no_name_can_hold() {
        let names = |list: &[&[u8]]| list.iter().map(|n| n.to_vec()).collect::<Vec<_>>();
        assert_eq!(
            charset_names(&names(&[b".notdef", b"A", b"Aacute"])),
            Some(b"/A/Aacute".to_vec())
        );
        assert_eq!(
            charset_names(&names(&[b"a#b", b"x y", b"(p)", b"\xE9"])),
            Some(b"/a#23b/x#20y/#28p#29/#E9".to_vec())
        );
        assert_eq!(charset_names(&names(&[b".notdef"])), Some(Vec::new()));
        assert_eq!(charset_names(&names(&[b"A", b"a\0b"])), None);
        assert_eq!(charset_names(&names(&[b""])), None);
    }

    /// **Pages' usages folded in page order are the serial walk's.** Two
    /// pages that disagree about a font's refusal reason, about the font a
    /// direct program is keyed by and about a direct Type 3 font's
    /// procedures: the fold keeps the first page's, as the walk into one
    /// usage does, and joins every glyph, code and font seen. Folded the
    /// other way round it keeps the other page's, which is why the fold is
    /// in page order and never in the order the pages finished.
    #[test]
    fn a_fold_in_page_order_keeps_what_the_serial_walk_met_first() {
        let (font, program, type3) = (ObjRef::new(5, 0), ObjRef::new(9, 0), ObjRef::new(12, 0));
        let page = |reason, base_font: &[u8], procedures: Vec<ObjRef>, glyph, code| {
            let mut usage = Usage::default();
            usage.refuse(font, reason);
            usage.direct.insert(program, base_font.to_vec());
            usage
                .direct_type3
                .insert(type3, (base_font.to_vec(), procedures));
            usage.glyphs.entry(font).or_default().insert(glyph);
            usage.type3.entry(type3).or_default().insert(code);
            usage.seen.insert(ObjRef::new(u32::from(glyph), 0));
            usage.kinds.insert(type3, true);
            usage
        };
        let first = || {
            page(
                UntouchedReason::Type3Resource,
                b"DirectA",
                vec![ObjRef::new(12, 0)],
                3,
                65,
            )
        };
        let second = || {
            page(
                UntouchedReason::CodeNotMapped,
                b"DirectB",
                vec![ObjRef::new(13, 0)],
                7,
                66,
            )
        };

        // The serial walk: both pages into one usage.
        let mut serial = Usage::default();
        for walked in [first(), second()] {
            for (font, reason) in walked.unbounded {
                serial.refuse(font, reason);
            }
            for (program, base_font) in walked.direct {
                serial.direct.entry(program).or_insert(base_font);
            }
            for (first, procedures) in walked.direct_type3 {
                serial.direct_type3.entry(first).or_insert(procedures);
            }
        }

        let mut folded = Usage::default();
        folded.fold(first());
        folded.fold(second());
        assert_eq!(folded.unbounded, serial.unbounded);
        assert_eq!(folded.unbounded[&font], UntouchedReason::Type3Resource);
        assert_eq!(folded.direct, serial.direct);
        assert_eq!(folded.direct[&program], b"DirectA".to_vec());
        assert_eq!(folded.direct_type3, serial.direct_type3);
        assert_eq!(folded.glyphs[&font], BTreeSet::from([3, 7]));
        assert_eq!(folded.type3[&type3], BTreeSet::from([65, 66]));
        assert_eq!(folded.seen.len(), 2);
        assert!(folded.kinds[&type3], "the kind read is kept");

        let mut backwards = Usage::default();
        backwards.fold(second());
        backwards.fold(first());
        assert_eq!(
            backwards.unbounded[&font],
            UntouchedReason::CodeNotMapped,
            "folded in another order, the report would change"
        );
        assert_eq!(backwards.direct[&program], b"DirectB".to_vec());
    }

    /// The codes the embedding pass reads are joined across pages and bounded
    /// at [`MAX_DRAWN_CODES`] distinct ones a font, and whether a font passes
    /// the bound is the same whatever order its codes were met in: a font
    /// past it overflows on the serial walk and on a fold of pages that are
    /// each under it.
    #[test]
    fn the_codes_a_walk_records_are_bounded_whatever_order_they_are_met_in() {
        let font = ObjRef::new(5, 0);
        let wanting = || Usage {
            wants_codes: true,
            ..Usage::default()
        };
        let bound = u32::try_from(MAX_DRAWN_CODES).expect("the bound is a code count");

        let mut serial = wanting();
        for code in 0..bound {
            serial.note_code(font, code);
        }
        assert!(serial.overflow.is_empty(), "the bound itself is held");
        serial.note_code(font, 7);
        assert!(serial.overflow.is_empty(), "a code met again is no new one");
        serial.note_code(font, bound);
        assert!(serial.overflow.contains(&font), "one past it overflows");
        assert_eq!(serial.codes[&font].len(), MAX_DRAWN_CODES);

        let half = bound / 2 + 1;
        let mut first = wanting();
        for code in 0..half {
            first.note_code(font, code);
        }
        let mut second = wanting();
        for code in half..2 * half {
            second.note_code(font, code);
        }
        assert!(first.overflow.is_empty() && second.overflow.is_empty());
        let mut folded = wanting();
        folded.fold(first);
        folded.fold(second);
        assert!(
            folded.overflow.contains(&font),
            "pages each under the bound are past it together"
        );

        let mut a = wanting();
        a.note_code(font, 65);
        a.note_code(font, 66);
        let mut b = wanting();
        b.note_code(font, 66);
        b.note_code(font, 67);
        let mut joined = wanting();
        joined.fold(a);
        joined.fold(b);
        assert_eq!(joined.codes[&font], BTreeSet::from([65, 66, 67]));
        assert!(joined.overflow.is_empty());
    }
}

/// The validate-on-save helper's facade reading, compiled once for this
/// crate's own test modules, which reach it through [`tests_support`].
///
/// Declared outside any inline module, so that its `#[path]` resolves from
/// this file's own directory, `src/`. Inside `tests_support` it would resolve
/// from `src/subset/tests_support/`, which does not exist: Windows folds the
/// `..` out of such a path by text, and Linux and macOS refuse it.
#[cfg(test)]
#[path = "../tests/written_support/mod.rs"]
pub(crate) mod written_support;

#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;

    pub use tinker_pdf_cos::{DocumentBuilder, WriteMode, WriteOptions};
    pub use tinker_pdf_font::{glyf, Sfnt};

    /// The validate-on-save helper's facade reading: `write.rs`'s and
    /// `redact.rs`'s test modules, and the crate's others, reach it through
    /// here.
    pub(crate) use super::written_support;
    use written_support::{authored, rewritten};

    /// Liberation Serif Regular, read from the directory `bundled-fonts`
    /// embeds it from.
    ///
    /// **Third-party bytes, and that is the point** (ruling 13). Nothing in
    /// this repository decides which of this face's glyphs are composite, how
    /// many contours each carries, or where `loca` puts them. A fixture face
    /// written here could be made to pass a subsetter that drops components;
    /// this one cannot.
    pub fn face() -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf");
        std::fs::read(&path).expect("the vendored Liberation face is readable")
    }

    /// Liberation Sans Regular, for the fixtures that need two faces that are
    /// not the same bytes.
    pub fn sans_face() -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf");
        std::fs::read(&path).expect("the vendored Liberation face is readable")
    }

    pub fn open(bytes: Vec<u8>) -> Arc<CosDocument> {
        Arc::new(CosDocument::open(bytes).expect("it opens"))
    }

    /// The program embedded by the font whose `/BaseFont` ends in `suffix`.
    ///
    /// By name rather than by object order, because "the first program in the
    /// file" is a fact about the writer and this asks a question about the
    /// font.
    pub fn program_named(doc: &CosDocument, suffix: &[u8]) -> Vec<u8> {
        for (_, dict) in font_dicts(doc) {
            if !base_font(doc, &dict).ends_with(suffix) {
                continue;
            }
            let program = embedded_program(doc, &dict).expect("the font embeds a program");
            return doc.stream_decoded(program).expect("the program decodes");
        }
        panic!("no font is named {}", String::from_utf8_lossy(suffix));
    }

    /// The editor's document rewritten, held to the validate-on-save helper as
    /// a rewrite of the bytes the editor was opened over.
    #[track_caller]
    pub fn saved(editor: &DocumentEditor) -> Vec<u8> {
        let out = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        rewritten("a rewrite", editor.document().bytes(), &out);
        out
    }

    /// One page of text, over **the whole face**.
    ///
    /// `set_subset_fonts(false)` is the fixture: what the rewrite has to meet
    /// is a program nothing has cut down, which is what a document from any
    /// other producer hands it.
    #[track_caller]
    pub fn whole_face_document(lines: &[(f64, &str)]) -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(
            builder.add_embedded_font(b"F0", b"LiberationSerif", &face()),
            "the vendored face parses as a TrueType program"
        );
        builder.add_page(300.0, 100.0, |page| {
            for (y, text) in lines {
                page.text(b"F0", 24.0, 20.0, *y, text);
            }
        });
        let bytes = builder.finish();
        authored("one page over the whole face", &bytes);
        bytes
    }

    /// Runs the pass and writes the result whole (9.9), held by [`saved`].
    #[track_caller]
    pub fn subset(bytes: Vec<u8>) -> (Vec<u8>, SubsetReport) {
        let mut editor = DocumentEditor::new(open(bytes));
        let report = apply(&mut editor);
        (saved(&editor), report)
    }

    /// Every embedded program in a document, in object order.
    pub fn program_refs(doc: &CosDocument) -> Vec<ObjRef> {
        let mut out = Vec::new();
        for (number, _) in doc.xref().iter() {
            let Ok(object) = doc.get(ObjRef::new(number, 0)) else {
                continue;
            };
            let Some(dict) = object.as_dict() else {
                continue;
            };
            for key in [b"FontFile2".as_slice(), b"FontFile3", b"FontFile"] {
                if let Some(r) = dict.get_ref(doc.intern(key)) {
                    out.push(r);
                }
            }
        }
        out.sort_by_key(|r| r.num);
        out.dedup_by_key(|r| r.num);
        out
    }

    /// The one program a single-font fixture carries.
    pub fn only_program(doc: &CosDocument) -> Vec<u8> {
        let refs = program_refs(doc);
        assert_eq!(refs.len(), 1, "the fixture embeds exactly one program");
        doc.stream_decoded(refs[0]).expect("the program decodes")
    }

    /// Every `/Type /Font` dictionary, in object order.
    pub fn font_dicts(doc: &CosDocument) -> Vec<(ObjRef, Dict)> {
        let mut out = Vec::new();
        for (number, _) in doc.xref().iter() {
            let reference = ObjRef::new(number, 0);
            let Ok(object) = doc.get(reference) else {
                continue;
            };
            let Some(dict) = object.as_dict() else {
                continue;
            };
            let kind = dict
                .get_name(doc.intern(b"Type"))
                .and_then(|n| doc.name_bytes(n));
            if kind.as_deref() == Some(b"Font".as_slice()) {
                out.push((reference, dict.clone()));
            }
        }
        out.sort_by_key(|(r, _)| r.num);
        out
    }

    /// A dictionary's `/BaseFont`, as written.
    pub fn base_font(doc: &CosDocument, dict: &Dict) -> Vec<u8> {
        dict.get_name(doc.intern(b"BaseFont"))
            .and_then(|n| doc.name_bytes(n))
            .map(|b| b.to_vec())
            .unwrap_or_default()
    }

    /// Page 0, rendered at the default scale.
    pub fn render(bytes: Vec<u8>) -> crate::Bitmap {
        crate::Document::open(bytes)
            .expect("it reopens")
            .page(0)
            .expect("a page")
            .render(&crate::RenderOptions::default())
    }

    /// Whether a program still draws a glyph.
    ///
    /// Through [`glyf::outline`], which **follows a composite's components**,
    /// so a composite whose components were dropped answers `false` here — it
    /// is the blank the reader would get.
    pub fn draws(program: &[u8], glyph: u16) -> bool {
        let sfnt = Sfnt::parse(program).expect("the program is an sfnt");
        !glyf::outline(&sfnt, glyph).expect("an outline").is_empty()
    }

    /// The program with one table's tag renamed in the directory, `xmap` for
    /// `cmap`: four bytes, so every offset in the
    /// file still points where it did and the tables themselves are untouched.
    /// Without its `cmap`, what comes out is a real TrueType program that maps
    /// no character — which is what a producer's own subset frequently is, and
    /// the case 9.6.6.4's closing guess exists for.
    pub fn without_table(program: &[u8], tag: &[u8; 4]) -> Vec<u8> {
        let mut out = program.to_vec();
        let tables = usize::from(u16::from_be_bytes([out[4], out[5]]));
        for index in 0..tables {
            let at = 12 + index * 16;
            if out.get(at..at + 4) == Some(tag.as_slice()) {
                out[at] = b'x';
                return out;
            }
        }
        panic!("the vendored face carries the table to rename");
    }

    /// The glyph a character selects through the face's own `cmap`.
    pub fn glyph_of(program: &[u8], ch: char) -> u16 {
        let sfnt = Sfnt::parse(program).expect("the program is an sfnt");
        sfnt.glyph_for_char(ch)
            .filter(|g| *g != 0)
            .unwrap_or_else(|| panic!("the face carries {ch:?}"))
    }

    /// One form XObject, as an appearance stream drawing `text` through the
    /// page's own font.
    pub fn appearance_stream(editor: &mut DocumentEditor, font: ObjRef, text: &str) -> ObjRef {
        let stream = editor.allocate();
        let mut fonts = Dict::new();
        fonts.insert(editor.intern(b"F0"), Object::Ref(font));
        let mut resources = Dict::new();
        resources.insert(editor.intern(b"Font"), Object::Dict(fonts));
        let mut dict = Dict::new();
        dict.insert(
            editor.intern(b"Subtype"),
            Object::Name(editor.intern(b"Form")),
        );
        dict.insert(
            editor.intern(b"BBox"),
            Object::Array(vec![
                Object::Int(0),
                Object::Int(0),
                Object::Int(80),
                Object::Int(20),
            ]),
        );
        dict.insert(editor.intern(b"Resources"), Object::Dict(resources));
        editor.put_stream(
            stream,
            StreamData {
                dict,
                data: format!("BT /F0 12 Tf 2 2 Td ({text}) Tj ET").into_bytes(),
            },
        );
        stream
    }

    /// Hangs one annotation dictionary off page 0.
    pub fn attach(editor: &mut DocumentEditor, annotation: Dict) {
        let reference = editor.allocate();
        editor.put(reference, Object::Dict(annotation));
        let page = editor.page_refs()[0];
        let Some(Object::Dict(mut page_dict)) = editor.get(page) else {
            panic!("the page is a dictionary");
        };
        page_dict.insert(
            editor.intern(b"Annots"),
            Object::Array(vec![Object::Ref(reference)]),
        );
        editor.put(page, Object::Dict(page_dict));
    }

    /// The annotation shell every appearance test hangs its `/AP` on.
    pub fn widget(editor: &mut DocumentEditor, ap: Dict) -> Dict {
        let mut annot = Dict::new();
        annot.insert(
            editor.intern(b"Type"),
            Object::Name(editor.intern(b"Annot")),
        );
        annot.insert(
            editor.intern(b"Subtype"),
            Object::Name(editor.intern(b"Widget")),
        );
        annot.insert(
            editor.intern(b"Rect"),
            Object::Array(vec![
                Object::Int(10),
                Object::Int(70),
                Object::Int(90),
                Object::Int(90),
            ]),
        );
        annot.insert(editor.intern(b"AP"), Object::Dict(ap));
        annot
    }

    /// The font object a single-font fixture carries.
    pub fn only_font(doc: &CosDocument) -> ObjRef {
        font_dicts(doc)
            .first()
            .map(|(r, _)| *r)
            .expect("the fixture has a font")
    }

    /// The same document with an annotation whose `/N` appearance draws
    /// `text` through the page's own font.
    ///
    /// The font is named by **object**, which is the case that matters: the
    /// appearance's `/F0` and the page's `/F0` are the same font, and a walk
    /// keyed by resource name rather than by object would credit the glyphs to
    /// whichever scope it looked at last.
    pub fn with_appearance_drawing(bytes: Vec<u8>, text: &str) -> Vec<u8> {
        let doc = open(bytes);
        let font = only_font(&doc);
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        let stream = appearance_stream(&mut editor, font, text);
        let mut ap = Dict::new();
        ap.insert(editor.intern(b"N"), Object::Ref(stream));
        let annotation = widget(&mut editor, ap);
        attach(&mut editor, annotation);
        saved(&editor)
    }

    /// The same document with an AcroForm whose `/DR` names the font
    /// (12.7.3.3).
    pub fn with_default_resources(bytes: Vec<u8>) -> Vec<u8> {
        let doc = open(bytes);
        let font = only_font(&doc);
        let mut editor = DocumentEditor::new(Arc::clone(&doc));

        let mut fonts = Dict::new();
        fonts.insert(editor.intern(b"F0"), Object::Ref(font));
        let mut dr = Dict::new();
        dr.insert(editor.intern(b"Font"), Object::Dict(fonts));
        let mut acro = Dict::new();
        acro.insert(editor.intern(b"DR"), Object::Dict(dr));
        acro.insert(editor.intern(b"Fields"), Object::Array(Vec::new()));
        let acro_ref = editor.allocate();
        editor.put(acro_ref, Object::Dict(acro));

        let catalog_ref = doc
            .trailer()
            .get_ref(doc.intern(b"Root"))
            .expect("a catalog reference");
        let Some(Object::Dict(mut catalog)) = editor.get(catalog_ref) else {
            panic!("the catalog is a dictionary");
        };
        catalog.insert(editor.intern(b"AcroForm"), Object::Ref(acro_ref));
        editor.put(catalog_ref, Object::Dict(catalog));
        saved(&editor)
    }
}

/// The two halves of the honest claim: the rewrite draws the same pixels, and
/// the program it draws them from is smaller.
///
/// **What adjudicates what** (ruling 13). The face is third-party and so is
/// every `glyf` entry these assertions count. The bitmap comparison is
/// *self-consistency* — this engine's raster of the original against this
/// engine's raster of the rewrite — and it is kept for exactly one thing: it
/// is sensitive to a glyph that went missing, which is the failure this module
/// can cause. It says nothing about whether either raster is right.
#[cfg(test)]
mod render_and_size {
    use super::tests_support::*;
    use super::*;

    #[test]
    fn the_rewrite_renders_identically_and_the_program_shrinks() {
        let before = whole_face_document(&[(40.0, "Handgloves")]);
        let whole = only_program(&open(before.clone()));
        let (after, report) = subset(before.clone());
        let cut = only_program(&open(after.clone()));

        assert!(
            report.untouched.is_empty(),
            "nothing should be left whole here: {:?}",
            report.untouched
        );
        assert_eq!(report.subsetted.len(), 1, "one program, cut once");
        assert_eq!(report.subsetted[0].before, whole.len());
        assert_eq!(report.subsetted[0].after, cut.len());

        // Ten characters of a face carrying thousands. A ratio rather than a
        // byte count, because the vendored face is allowed to be revised and a
        // byte count would then be a defect in this test rather than in the
        // subsetter.
        assert!(
            cut.len() * 4 < whole.len(),
            "the cut program is {} bytes against the face's {}",
            cut.len(),
            whole.len()
        );

        let original = render(before);
        let rewritten = render(after);
        assert_eq!(
            (original.width, original.height),
            (rewritten.width, rewritten.height)
        );
        assert!(
            original.data == rewritten.data,
            "the rewrite must draw the same pixels as the original"
        );
        assert!(
            original.data.iter().any(|b| *b < 200),
            "the fixture draws ink at all, or the comparison above is vacuous"
        );
    }

    #[test]
    fn every_glyph_the_page_shows_is_still_in_the_program() {
        let before = whole_face_document(&[(40.0, "Handgloves")]);
        let (after, _) = subset(before);
        let cut = only_program(&open(after));
        for ch in "Handgloves".chars() {
            let glyph = glyph_of(&cut, ch);
            assert!(draws(&cut, glyph), "{ch:?} is glyph {glyph} and is gone");
        }
    }

    #[test]
    fn the_subset_tag_is_six_upper_case_letters_and_a_plus() {
        let (after, report) = subset(whole_face_document(&[(40.0, "Handgloves")]));
        let doc = open(after);

        assert_eq!(report.subsetted.len(), 1);
        let named = report.subsetted[0].base_font.clone();
        assert!(
            named.ends_with("+LiberationSerif"),
            "the report names {named:?}"
        );

        let mut descriptors = 0;
        for (reference, dict) in font_dicts(&doc) {
            let _ = reference;
            let name = base_font(&doc, &dict);
            assert!(
                name.len() > 7 && name[6] == b'+',
                "/BaseFont is {:?}, which carries no 9.6.4 tag",
                String::from_utf8_lossy(&name)
            );
            assert!(
                name[..6].iter().all(u8::is_ascii_uppercase),
                "the tag in {:?} is not six upper-case letters",
                String::from_utf8_lossy(&name)
            );
            assert_eq!(&name[7..], b"LiberationSerif", "the face keeps its name");
            assert_eq!(String::from_utf8_lossy(&name), named);
        }

        // 9.8.1: `/FontName` shall be the same as `/BaseFont`.
        for (number, _) in doc.xref().iter() {
            let Ok(object) = doc.get(ObjRef::new(number, 0)) else {
                continue;
            };
            let Some(dict) = object.as_dict() else {
                continue;
            };
            let kind = dict
                .get_name(doc.intern(b"Type"))
                .and_then(|n| doc.name_bytes(n));
            if kind.as_deref() != Some(b"FontDescriptor".as_slice()) {
                continue;
            }
            descriptors += 1;
            let font_name = dict
                .get_name(doc.intern(b"FontName"))
                .and_then(|n| doc.name_bytes(n))
                .expect("a descriptor names its face");
            assert_eq!(String::from_utf8_lossy(&font_name), named);
        }
        assert_eq!(descriptors, 1, "the fixture has one descriptor");
    }

    /// The encoding survives because nothing moves it.
    ///
    /// [`tinker_pdf_font::subset`] does not renumber, so every glyph index in
    /// the file still means what it meant and the arrays that address glyphs
    /// are correct **because they are unchanged**. This pins that: the only
    /// keys this pass may touch are the three that name the font.
    #[test]
    fn font_dictionaries_are_untouched_except_for_the_subset_tag() {
        let before = whole_face_document(&[(40.0, "Handgloves")]);
        let before_doc = open(before.clone());
        let (after, _) = subset(before);
        let after_doc = open(after);

        let old = font_dicts(&before_doc);
        let new = font_dicts(&after_doc);
        assert_eq!(old.len(), new.len(), "no font dictionary appeared or left");
        assert_eq!(old.len(), 1, "the fixture has one font dictionary");

        for ((_, old), (_, new)) in old.iter().zip(new.iter()) {
            let keys = |doc: &CosDocument, dict: &Dict| {
                let mut names: Vec<String> = dict
                    .iter()
                    .filter_map(|(k, _)| doc.name_bytes(*k))
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .collect();
                names.sort();
                names
            };
            assert_eq!(
                keys(&before_doc, old),
                keys(&after_doc, new),
                "the key set of the font dictionary moved"
            );

            for key in [b"FirstChar".as_slice(), b"LastChar"] {
                let old_value = old.get(before_doc.intern(key)).and_then(Object::as_int);
                assert!(
                    old_value.is_some(),
                    "the fixture has /{}",
                    String::from_utf8_lossy(key)
                );
                assert_eq!(
                    old_value,
                    new.get(after_doc.intern(key)).and_then(Object::as_int),
                    "/{} moved",
                    String::from_utf8_lossy(key)
                );
            }

            let widths = |doc: &CosDocument, dict: &Dict| {
                doc.resolve_key(dict, doc.intern(b"Widths"))
                    .as_array()
                    .map(|items| items.iter().filter_map(Object::as_int).collect::<Vec<_>>())
                    .unwrap_or_default()
            };
            let old_widths = widths(&before_doc, old);
            assert!(!old_widths.is_empty(), "the fixture has /Widths at all");
            assert_eq!(
                old_widths,
                widths(&after_doc, new),
                "/Widths moved, which renders as the wrong advances"
            );
        }
    }

    /// `/Length1` is the **decoded** length of a `/FontFile2` (Table 126), so
    /// a stale one describes the face rather than the subset.
    #[test]
    fn length1_describes_the_subset_rather_than_the_face() {
        let (after, report) = subset(whole_face_document(&[(40.0, "Handgloves")]));
        let doc = open(after);
        let program = program_refs(&doc)[0];
        let dict = doc
            .get(program)
            .expect("the program object")
            .as_dict()
            .cloned()
            .expect("a stream dictionary");
        let length1 = dict
            .get(doc.intern(b"Length1"))
            .and_then(Object::as_int)
            .expect("/FontFile2 carries /Length1");
        assert_eq!(
            usize::try_from(length1).expect("a length"),
            report.subsetted[0].after
        );
    }
}

/// The disclosure property, which is why this row matters for redaction.
///
/// A redaction removes the text. Until this module existed it did not remove
/// the **glyphs**, so a program whose `glyf` entries were exactly the letters
/// of a removed name still named it. Adjudicated against the program's own
/// `loca` and `glyf` tables — a statement about bytes in a file, not about a
/// raster.
#[cfg(test)]
mod disclosure {
    use super::tests_support::*;
    use super::*;

    use crate::redact::{apply as redact_apply, Redaction};
    use tinker_pdf_cos::pages::Rect;

    /// The two lines share no letter, so "the removed line's glyphs are gone"
    /// is not weakened by a glyph the kept line needs anyway.
    const KEPT: &str = "bcdfgh";
    const REMOVED: &str = "vwxyzk";

    fn cut_area() -> Redaction {
        Redaction {
            area: Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 300.0,
                y1: 45.0,
            },
            mark: false,
        }
    }

    #[test]
    fn the_glyphs_of_redacted_text_are_not_in_the_output() {
        let built = whole_face_document(&[(60.0, KEPT), (20.0, REMOVED)]);
        let mut editor = DocumentEditor::new(open(built));
        let report = redact_apply(&mut editor, 0, &[cut_area()]).expect("the page exists");
        assert!(
            report.warnings.is_empty(),
            "the redaction measured every run: {:?}",
            report.warnings
        );
        assert_eq!(report.glyphs, REMOVED.chars().count());

        // The order is the whole contract: the walk reads the content the
        // editor now has, so the redaction has to be in the editor first.
        apply(&mut editor);
        let cut = only_program(&open(saved(&editor)));

        for ch in REMOVED.chars() {
            let glyph = glyph_of(&cut, ch);
            assert!(
                !draws(&cut, glyph),
                "{ch:?} was redacted and its outline (glyph {glyph}) is still in the file"
            );
        }
        for ch in KEPT.chars() {
            let glyph = glyph_of(&cut, ch);
            assert!(
                draws(&cut, glyph),
                "{ch:?} is still on the page and its outline (glyph {glyph}) is gone"
            );
        }
    }

    /// The text the redaction left still draws, after the program under it was
    /// cut down. Self-consistency, and sensitive to exactly one failure: a
    /// glyph the page still shows that the subset dropped.
    #[test]
    fn the_surviving_text_renders_the_same_as_before_the_subset() {
        let built = whole_face_document(&[(60.0, KEPT), (20.0, REMOVED)]);
        let mut editor = DocumentEditor::new(open(built));
        redact_apply(&mut editor, 0, &[cut_area()]).expect("the page exists");
        let redacted_only = saved(&editor);
        apply(&mut editor);
        let and_subsetted = saved(&editor);

        let before = render(redacted_only);
        let after = render(and_subsetted);
        assert_eq!((before.width, before.height), (after.width, after.height));
        assert!(
            before.data == after.data,
            "cutting the program changed what the remaining text draws"
        );
        assert!(before.data.iter().any(|b| *b < 200), "there is ink to lose");
    }
}

/// The walk enters the **copies of a form** a redaction makes, which are
/// objects the file never had.
///
/// The fixture is `redact`'s exit fixture for the row: one form drawing
/// `PUBLIC SECRET` in the vendored Liberation Serif, at two placements cut
/// differently — `SECRET` taken from the lower, `PUBLIC` from the upper. No
/// placement is uncut, so the form's own object keeps the lower outcome
/// (`PUBLIC`) and the upper draws a copy holding `SECRET`. `S`, `E`, `R` and
/// `T` are then drawn by the copy and by nothing else: a walk that resolved
/// names through the file, as this one did until September 2026, never enters
/// it, and cuts those four letters out of the program the copy still draws
/// them from — blank glyphs, with nothing in the file saying so.
#[cfg(test)]
mod redacted_copies {
    use super::tests_support::*;
    use super::*;

    use crate::redact::{apply as redact_apply, Redaction};
    use tinker_pdf_cos::pages::Rect;

    fn cuts() -> [Redaction; 2] {
        [
            Redaction {
                area: Rect {
                    x0: 56.0,
                    y0: 45.0,
                    x1: 400.0,
                    y1: 70.0,
                },
                mark: false,
            },
            Redaction {
                area: Rect {
                    x0: 0.0,
                    y0: 195.0,
                    x1: 52.0,
                    y1: 220.0,
                },
                mark: false,
            },
        ]
    }

    #[test]
    fn a_glyph_drawn_only_in_a_copy_survives_the_subset() {
        let built = crate::redact::tests_support::public_secret_twice();
        let mut editor = DocumentEditor::new(open(built));
        let report = redact_apply(&mut editor, 0, &cuts()).expect("the page exists");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(report.glyphs, 12);
        let redacted_only = saved(&editor);

        let subset = apply(&mut editor);
        assert_eq!(subset.subsetted.len(), 1, "the face was cut: {subset:?}");
        let and_subsetted = saved(&editor);

        let program = only_program(&open(and_subsetted.clone()));
        for ch in "PUBLICSERT".chars() {
            let glyph = glyph_of(&program, ch);
            assert!(
                draws(&program, glyph),
                "{ch:?} is still drawn at one placement or the other, and its outline \
                 (glyph {glyph}) is gone"
            );
        }
        for ch in "QXZ".chars() {
            let glyph = glyph_of(&program, ch);
            assert!(
                !draws(&program, glyph),
                "{ch:?} is drawn nowhere and was kept"
            );
        }

        // What that means on the page: both placements draw what they drew
        // before the program was cut.
        let before = render(redacted_only);
        let after = render(and_subsetted);
        assert!(before.data.iter().any(|b| *b < 200), "there is ink to lose");
        assert!(
            before.data == after.data,
            "cutting the program changed what a placement draws"
        );
    }
}

/// Which glyphs count as used, argued one inclusion at a time.
#[cfg(test)]
mod what_counts_as_used {
    use super::tests_support::*;
    use super::*;

    /// An appearance stream is a use. It is not on the page's content stream,
    /// and a walk that stopped at `/Contents` would drop its glyphs — which
    /// renders as a blank annotation, not as an error.
    #[test]
    fn a_glyph_shown_only_in_an_annotation_appearance_is_kept() {
        let page_only = whole_face_document(&[(40.0, "aaa")]);
        let with_annotation = with_appearance_drawing(page_only, "zzz");
        let (after, report) = subset(with_annotation);
        let cut = only_program(&open(after));

        assert!(report.untouched.is_empty(), "{:?}", report.untouched);
        let z = glyph_of(&cut, 'z');
        assert!(
            draws(&cut, z),
            "the appearance draws 'z' (glyph {z}) and the subset dropped it"
        );
        let a = glyph_of(&cut, 'a');
        assert!(draws(&cut, a), "the page's own glyph");
    }

    /// Every state of `/N`, `/D` and `/R`, rather than the one `/AS` selects:
    /// 12.5.5 lets a viewer switch states with no edit to the file, so a
    /// subset cut to today's state loses tomorrow's tick.
    #[test]
    fn a_glyph_in_an_unselected_appearance_state_is_kept() {
        let built = whole_face_document(&[(40.0, "aaa")]);
        let doc = open(built);
        let font = only_font(&doc);
        let mut editor = DocumentEditor::new(Arc::clone(&doc));

        let mut states = Dict::new();
        for (state, text) in [(b"Off".as_slice(), "aaa"), (b"On", "zzz")] {
            let stream = appearance_stream(&mut editor, font, text);
            states.insert(editor.intern(state), Object::Ref(stream));
        }
        let mut ap = Dict::new();
        ap.insert(editor.intern(b"N"), Object::Dict(states));
        let mut annotation = widget(&mut editor, ap);
        // `/AS` names the *other* state, so a walk that honoured it would lose
        // the tick in `/On`.
        annotation.insert(editor.intern(b"AS"), Object::Name(editor.intern(b"Off")));
        attach(&mut editor, annotation);

        let (after, _) = subset(saved(&editor));
        let cut = only_program(&open(after));
        let z = glyph_of(&cut, 'z');
        assert!(
            draws(&cut, z),
            "/AS names /Off, and the tick in /On (glyph {z}) was dropped"
        );
    }

    /// The same thing when `/AP /N` is an **indirect reference** to the state
    /// dictionary rather than the dictionary itself, which is how nearly every
    /// real producer writes it — the states are shared between widgets, so they
    /// get an object.
    ///
    /// The reference has to be resolved and then asked whether what came back
    /// is a stream (one appearance) or a dictionary (a state for each key).
    #[test]
    fn a_glyph_in_an_appearance_state_reached_by_reference_is_kept() {
        for further in [0, 1] {
            a_state_that_references_reach_is_kept(further);
        }
    }

    /// That one, with `further` references more to the states and to each of them.
    fn a_state_that_references_reach_is_kept(further: usize) {
        let named = |editor: &mut DocumentEditor, object: ObjRef| {
            (0..further).fold(object, |object, _| {
                let at = editor.allocate();
                editor.put(at, Object::Ref(object));
                at
            })
        };
        let built = whole_face_document(&[(40.0, "aaa")]);
        let doc = open(built);
        let font = only_font(&doc);
        let mut editor = DocumentEditor::new(Arc::clone(&doc));

        let mut states = Dict::new();
        for (state, text) in [(b"Off".as_slice(), "aaa"), (b"On", "zzz")] {
            let stream = appearance_stream(&mut editor, font, text);
            let stream = named(&mut editor, stream);
            states.insert(editor.intern(state), Object::Ref(stream));
        }
        // The one difference from the test above: the state dictionary is an
        // object, and `/AP /N` names it.
        let states_ref = editor.allocate();
        editor.put(states_ref, Object::Dict(states));
        let states_ref = named(&mut editor, states_ref);
        let mut ap = Dict::new();
        ap.insert(editor.intern(b"N"), Object::Ref(states_ref));
        let mut annotation = widget(&mut editor, ap);
        annotation.insert(editor.intern(b"AS"), Object::Name(editor.intern(b"Off")));
        attach(&mut editor, annotation);

        let (after, _) = subset(saved(&editor));
        let cut = only_program(&open(after));
        let z = glyph_of(&cut, 'z');
        assert!(
            draws(&cut, z),
            "the tick in /On (glyph {z}) was dropped, and /AP /N is a reference"
        );
    }

    /// 12.7.3.3: a `/DA` is a promise about *future* uses — the field's value
    /// can be retyped — so there is no set of glyphs to bound and the program
    /// passes through whole, named (ruling 10).
    #[test]
    fn a_font_the_acroform_default_resources_name_is_left_whole_and_reported() {
        let built = whole_face_document(&[(40.0, "aaa")]);
        let whole = only_program(&open(built.clone()));
        let (after, report) = subset(with_default_resources(built));
        let cut = only_program(&open(after));

        assert_eq!(cut.len(), whole.len(), "the face passed through as it was");
        assert_eq!(report.subsetted, Vec::new());
        assert_eq!(report.untouched.len(), 1);
        assert_eq!(report.untouched[0].reason, UntouchedReason::FieldResource);
        assert_eq!(report.untouched[0].bytes, whole.len());
        assert_eq!(
            report.untouched[0].to_string(),
            format!(
                "/LiberationSerif left whole ({} bytes): a form field's /DA may draw it at any \
                 character (12.7.3.3)",
                whole.len()
            )
        );
    }

    /// A tiling pattern's cell (8.7.3.2) and a soft mask's group (11.6.5.2)
    /// are content streams the page draws, and the interpreter runs neither:
    /// the renderer paints a cell itself, and a mask group is offered to a
    /// device that may decline it. A glyph shown only there is a glyph shown,
    /// and until October 2026 the walk never saw it — the subset dropped it
    /// and the cell drew a blank.
    #[test]
    fn a_glyph_shown_only_in_a_tiling_cell_or_a_mask_group_is_kept() {
        for (paint, what) in [
            (
                "/Pattern cs /P0 scn 100 10 80 80 re f",
                "a tiling pattern's cell",
            ),
            ("/GS0 gs 0 0 300 100 re f", "a soft mask's group"),
        ] {
            let doc = open(whole_face_document(&[(40.0, "aaa")]));
            let font = only_font(&doc);
            let mut editor = DocumentEditor::new(Arc::clone(&doc));

            let mut fonts = Dict::new();
            fonts.insert(editor.intern(b"F0"), Object::Ref(font));
            let mut resources = Dict::new();
            resources.insert(editor.intern(b"Font"), Object::Dict(fonts));
            let number = |n: i64| Object::Int(n);

            let cell = editor.allocate();
            let mut dict = Dict::new();
            for (key, value) in [
                (b"PatternType".as_slice(), number(1)),
                (b"PaintType", number(1)),
                (b"TilingType", number(1)),
                (b"XStep", number(40)),
                (b"YStep", number(40)),
            ] {
                dict.insert(editor.intern(key), value);
            }
            dict.insert(
                editor.intern(b"BBox"),
                Object::Array(vec![number(0), number(0), number(40), number(40)]),
            );
            dict.insert(editor.intern(b"Resources"), Object::Dict(resources.clone()));
            editor.put_stream(
                cell,
                StreamData {
                    dict,
                    data: b"BT /F0 24 Tf 2 10 Td (zzz) Tj ET".to_vec(),
                },
            );

            let group = editor.allocate();
            let mut dict = Dict::new();
            dict.insert(
                editor.intern(b"Subtype"),
                Object::Name(editor.intern(b"Form")),
            );
            dict.insert(
                editor.intern(b"BBox"),
                Object::Array(vec![number(0), number(0), number(300), number(100)]),
            );
            let mut transparency = Dict::new();
            transparency.insert(
                editor.intern(b"S"),
                Object::Name(editor.intern(b"Transparency")),
            );
            dict.insert(editor.intern(b"Group"), Object::Dict(transparency));
            dict.insert(editor.intern(b"Resources"), Object::Dict(resources));
            editor.put_stream(
                group,
                StreamData {
                    dict,
                    data: b"BT /F0 24 Tf 100 10 Td (zzz) Tj ET".to_vec(),
                },
            );
            let mut mask = Dict::new();
            mask.insert(editor.intern(b"S"), Object::Name(editor.intern(b"Alpha")));
            mask.insert(editor.intern(b"G"), Object::Ref(group));
            let mut state = Dict::new();
            state.insert(editor.intern(b"SMask"), Object::Dict(mask));

            assert_eq!(
                editor.add_resource(0, b"Pattern", b"P", Object::Ref(cell)),
                Some(b"P0".to_vec())
            );
            assert_eq!(
                editor.add_resource(0, b"ExtGState", b"GS", Object::Dict(state)),
                Some(b"GS0".to_vec())
            );
            assert!(editor.append_content(0, paint.as_bytes()));

            let (after, report) = subset(saved(&editor));
            assert!(
                report.untouched.is_empty(),
                "{what}: {:?}",
                report.untouched
            );
            let cut = only_program(&open(after));
            let z = glyph_of(&cut, 'z');
            assert!(
                draws(&cut, z),
                "{what} shows 'z' (glyph {z}) and the subset dropped it"
            );
        }
    }

    /// A font a resource dictionary names and nothing draws through keeps
    /// `.notdef` and nothing else. The scope *was* walked, so "no glyphs" is a
    /// measurement rather than ignorance — which is the distinction
    /// [`UntouchedReason::ScopeNotWalked`] exists for.
    #[test]
    fn a_named_but_undrawn_font_is_cut_to_nothing() {
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(b"F0", b"LiberationSerif", &face()));
        builder.add_page(300.0, 100.0, |page| {
            page.text(b"F0", 24.0, 20.0, 40.0, "");
        });
        let built = builder.finish();
        written_support::authored("a named but undrawn font is cut to nothing", &built);
        let whole = only_program(&open(built.clone()));

        let (after, report) = subset(built);
        let cut = only_program(&open(after));
        assert_eq!(report.untouched, Vec::new());
        assert_eq!(report.subsetted.len(), 1);
        assert_eq!(report.subsetted[0].glyphs, 0, "nothing was shown");
        // Not zero bytes, and it should not be: `cmap`, `hmtx`, `OS/2` and the
        // three hinting tables are copied through whatever is drawn, because
        // another reader of the same file interprets them. What goes is
        // `glyf`, which is where the megabytes are.
        assert!(
            cut.len() * 10 < whole.len(),
            "{} bytes against the face's {}",
            cut.len(),
            whole.len()
        );
    }
}

/// The classic TrueType subsetting bug: a composite glyph names its components
/// by index, and dropping them renders as a blank or a wrong glyph rather than
/// as an error.
///
/// Third-party throughout. Which glyph `é` is, whether it is composite, and
/// which glyphs it is built from are all read out of the vendored face.
#[cfg(test)]
mod composite_glyphs {
    use super::tests_support::*;
    use super::*;

    use tinker_pdf_cos::Glyph;

    #[test]
    fn the_components_of_a_shown_composite_glyph_survive() {
        let face = face();
        let sfnt = Sfnt::parse(&face).expect("an sfnt");
        let composite = sfnt.glyph_for_char('é').expect("the face carries e-acute");
        let components = tinker_pdf_font::subset::components(&sfnt, composite);
        assert!(
            !components.is_empty(),
            "e-acute is a composite in this face, or the test proves nothing"
        );
        assert!(
            !components.contains(&composite),
            "a component that is the glyph itself would make the closure vacuous"
        );

        // A composite *font*, because it is the only way to address a glyph
        // index directly: `/Identity-H` with `/CIDToGIDMap /Identity` makes
        // the two-byte code the CID and the CID the glyph (9.7.4.2).
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_cid_font(b"F0", b"LiberationSerif", &face));
        builder.add_page(200.0, 100.0, |page| {
            assert!(page.glyphs(
                b"F0",
                48.0,
                20.0,
                30.0,
                &[Glyph {
                    id: composite,
                    text: "é",
                }],
            ));
        });
        let before = builder.finish();
        written_support::authored("the components of a shown composite glyph survive", &before);
        let (after, report) = subset(before.clone());
        let cut = only_program(&open(after.clone()));

        assert!(report.untouched.is_empty(), "{:?}", report.untouched);
        assert_eq!(report.subsetted.len(), 1);
        assert_eq!(
            report.subsetted[0].glyphs, 1,
            "one glyph was *asked* for; the closure is the subsetter's own"
        );
        for component in &components {
            assert!(
                draws(&cut, *component),
                "component {component} of glyph {composite} was dropped"
            );
        }
        assert!(
            draws(&cut, composite),
            "the composite draws nothing, which is what a lost component looks like"
        );

        let original = render(before);
        let rewritten = render(after);
        assert!(
            original.data == rewritten.data,
            "the composite renders differently after the cut"
        );
        assert!(original.data.iter().any(|b| *b < 200), "there is ink");
    }

    /// **A composite font has a name of its own**: over a CFF, that of its CMap
    /// after its face's (9.7.6.2), which its descendant and the descriptor do not
    /// get with the tag.
    #[test]
    fn each_dictionary_keeps_its_own_name_under_the_tag() {
        let face = face();
        let glyph = Glyph {
            id: glyph_of(&face, 'A'),
            text: "A",
        };
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_cid_font(b"F0", b"LiberationSerif", &face));
        builder.add_page(200.0, 100.0, |page| {
            assert!(page.glyphs(b"F0", 48.0, 20.0, 30.0, &[glyph]));
        });
        let bytes = builder.finish();
        written_support::authored("a composite font", &bytes);
        let doc = open(bytes);
        let mut fonts = font_dicts(&doc).into_iter();
        let is_composite = |dict: &Dict| dict.contains_key(doc.intern(b"DescendantFonts"));
        let font = fonts.find(|(_, dict)| is_composite(dict));
        let (font, _) = font.expect("a composite font");
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        let name = editor.intern(b"ABCDEF+LiberationSerif-Identity-H");
        set_name(&mut editor, &doc, font, b"BaseFont", name);

        let report = apply(&mut editor);
        let after = open(saved(&editor));
        let names = |key: &[u8]| -> BTreeSet<String> {
            let of = |number: u32| {
                let object = after.get(ObjRef::new(number, 0)).ok()?;
                let name = object.as_dict()?.get_name(after.intern(key))?;
                let name = after.name_bytes(name)?;
                Some(String::from_utf8_lossy(&name).into_owned())
            };
            after
                .xref()
                .iter()
                .filter_map(|(number, _)| of(number))
                .collect()
        };
        let written = report.subsetted[0].base_font.clone();
        let face = format!("{}LiberationSerif", &written[..7]);
        assert_eq!(written, format!("{face}-Identity-H"));
        assert_eq!(names(b"BaseFont"), BTreeSet::from([written, face.clone()]));
        assert_eq!(names(b"FontName"), BTreeSet::from([face]));
    }
}

/// Ruling 2 and ruling 10 together: a program that cannot be cut down passes
/// through whole, and says so.
#[cfg(test)]
mod refusals {
    use super::tests_support::*;
    use super::*;

    /// Running the pass twice is the cheapest real refusal there is: the
    /// second pass meets a program with nothing left to remove, and a subset
    /// that is no smaller is refused for the reason the builder refuses it —
    /// the face is both smaller and the one the producer tested.
    #[test]
    fn a_subset_that_is_no_smaller_is_refused_and_named() {
        let (once, _) = subset(whole_face_document(&[(40.0, "Handgloves")]));
        let program = only_program(&open(once.clone()));
        let (twice, report) = subset(once);

        assert_eq!(
            report.subsetted,
            Vec::new(),
            "nothing was cut the second time"
        );
        assert_eq!(report.untouched.len(), 1);
        assert_eq!(
            report.untouched[0].reason,
            UntouchedReason::SubsetNotSmaller
        );
        assert_eq!(
            only_program(&open(twice)).len(),
            program.len(),
            "the refused program went through as it was"
        );
    }

    /// The report accounts for every program either way, which is what a
    /// caller asking "is the disclosure still in the file" reads.
    #[test]
    fn the_report_accounts_for_every_program() {
        let (_, report) = subset(whole_face_document(&[(40.0, "Handgloves")]));
        assert!(report.bytes_after() < report.bytes_before());
        assert_eq!(
            report.bytes_before(),
            report.subsetted.iter().map(|s| s.before).sum::<usize>()
        );

        let (_, none) = subset(with_default_resources(whole_face_document(&[(
            40.0,
            "Handgloves",
        )])));
        assert_eq!(
            none.bytes_before(),
            none.bytes_after(),
            "a document where nothing was cut carries the same bytes"
        );
    }

    /// A document that embeds nothing reports nothing — not an error, and not
    /// a refusal either.
    #[test]
    fn a_document_with_no_embedded_program_reports_nothing() {
        let mut builder = DocumentBuilder::new();
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"Helvetica", 24.0, 20.0, 40.0, "Handgloves");
        });
        let built = builder.finish();
        written_support::authored(
            "a document with no embedded program reports nothing",
            &built,
        );
        let (_, report) = subset(built);
        assert_eq!(report, SubsetReport::default());
    }
}

/// The four refusals that are about the **document** rather than about the
/// face, each with a fixture: a reason nothing can reach is not a guard.
#[cfg(test)]
mod document_refusals {
    use super::tests_support::*;
    use super::*;

    /// A font written straight into `/Resources /Font` has no object, so
    /// nothing can key its glyphs — and a program only it embeds would
    /// otherwise be left whole with the report saying nothing at all about it.
    #[test]
    fn a_font_written_directly_into_the_resources_is_left_whole_and_reported() {
        let built = whole_face_document(&[(40.0, "Handgloves")]);
        let doc = open(built.clone());
        let whole = only_program(&doc).len();
        let font = only_font(&doc);
        let inline = doc
            .get(font)
            .expect("the font object")
            .as_dict()
            .cloned()
            .expect("a dictionary");

        // The same dictionary, by value, and the object itself deleted so that
        // the sweep cannot reach the program the other way.
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        let page = editor.page_refs()[0];
        let Some(Object::Dict(mut page_dict)) = editor.get(page) else {
            panic!("the page is a dictionary");
        };
        let mut fonts = Dict::new();
        fonts.insert(editor.intern(b"F0"), Object::Dict(inline));
        let mut resources = Dict::new();
        resources.insert(editor.intern(b"Font"), Object::Dict(fonts));
        page_dict.insert(editor.intern(b"Resources"), Object::Dict(resources));
        editor.put(page, Object::Dict(page_dict));
        editor.delete(font);

        let (after, report) = subset(saved(&editor));
        assert_eq!(report.subsetted, Vec::new());
        assert_eq!(report.untouched.len(), 1, "{:?}", report.untouched);
        assert_eq!(report.untouched[0].reason, UntouchedReason::NotAnObject);
        assert_eq!(report.untouched[0].bytes, whole);
        assert_eq!(
            only_program(&open(after)).len(),
            whole,
            "the program went through as it was"
        );
    }

    /// A descriptor whose font dictionary is gone.
    ///
    /// There is then no font, no encoding and no glyph usage — nothing to
    /// subset the program against — but a `Rewrite` keeps the object, so
    /// every outline it has is in the output. Ruling 10: it is named.
    ///
    /// **The corpus found this, not this fixture.** 73 programs across eight
    /// of the 5 605 fetched documents are embedded by a descriptor no font
    /// dictionary names, and nothing here emits such a document — which is
    /// why the fixture below has to delete the font by hand, and why the
    /// census in `crates/tinker-pdf/tests/cff_subset_census.rs` is the
    /// evidence that real producers write them.
    #[test]
    fn a_program_no_font_dictionary_names_is_left_whole_and_reported() {
        let built = whole_face_document(&[(40.0, "Handgloves")]);
        let doc = open(built);
        let whole = only_program(&doc).len();
        let font = only_font(&doc);

        // The font dictionary alone. Its descriptor and the program stream
        // stay exactly as they were, which is the shape the corpus has.
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        editor.delete(font);

        // Damage on purpose: the page still names the font it lost.
        let damaged = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        written_support::expecting(
            "the font dictionary deleted by hand",
            &damaged,
            &[written_support::Expected::Defect(
                crate::DefectKind::ResourceUnresolved,
            )],
        );
        let (after, report) = subset(damaged);
        assert_eq!(report.subsetted, Vec::new());
        assert_eq!(report.untouched.len(), 1, "{:?}", report.untouched);
        assert_eq!(report.untouched[0].reason, UntouchedReason::NoFontNamesIt);
        assert_eq!(report.untouched[0].bytes, whole);
        assert_eq!(
            report.untouched[0].base_font, "LiberationSerif",
            "9.8.1: the descriptor's own /FontName, since there is no /BaseFont"
        );
        assert_eq!(
            report.untouched[0].to_string(),
            format!(
                "/LiberationSerif left whole ({whole} bytes): no font dictionary in the \
                 document names it"
            )
        );
        assert_eq!(
            only_program(&open(after)).len(),
            whole,
            "and it is still in the file, which is the reason to say so"
        );
    }

    /// A font object no walked resource dictionary names. "No glyphs were
    /// shown through it" is then ignorance rather than a measurement, and
    /// cutting on it would empty a program some scope this pass never opened
    /// still draws from.
    #[test]
    fn a_font_no_walked_scope_names_is_left_whole_and_reported() {
        let built = whole_face_document(&[(40.0, "Handgloves")]);
        let doc = open(built);
        let whole = only_program(&doc).len();

        // The font object stays, with its descriptor and its program; only the
        // page's reference to it goes.
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        let page = editor.page_refs()[0];
        let Some(Object::Dict(mut page_dict)) = editor.get(page) else {
            panic!("the page is a dictionary");
        };
        let mut resources = Dict::new();
        resources.insert(editor.intern(b"Font"), Object::Dict(Dict::new()));
        page_dict.insert(editor.intern(b"Resources"), Object::Dict(resources));
        editor.put(page, Object::Dict(page_dict));

        let (after, report) = subset(saved(&editor));
        assert_eq!(report.subsetted, Vec::new());
        assert_eq!(report.untouched.len(), 1, "{:?}", report.untouched);
        assert_eq!(report.untouched[0].reason, UntouchedReason::ScopeNotWalked);
        assert_eq!(only_program(&open(after)).len(), whole);
    }

    /// 9.6.5 lets a Type 3 font carry resources for its glyph procedures,
    /// which this engine runs a procedure in (Table 121) and a reader that
    /// does not read them runs it without. The walk credits the enclosing
    /// scope's `/F0` with what a procedure shows, and leaves the Type 3
    /// font's own `/F0` whole, so neither reading loses a glyph — whether the
    /// page refers to the Type 3 font or has it written into its `/Font`.
    #[test]
    fn a_font_a_type3_fonts_own_resources_name_is_left_whole_and_reported() {
        for direct in [false, true] {
            a_type3_fonts_own_font_is_left_whole(direct);
        }
    }

    fn a_type3_fonts_own_font_is_left_whole(direct: bool) {
        let built = whole_face_document(&[(40.0, "Handgloves")]);
        let doc = open(built);
        let whole = only_program(&doc).len();
        let embedded = only_font(&doc);

        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        let procedure = editor.allocate();
        editor.put_stream(
            procedure,
            StreamData {
                dict: Dict::new(),
                data: b"1000 0 d0 BT /F0 10 Tf (a) Tj ET".to_vec(),
            },
        );

        let mut procedures = Dict::new();
        procedures.insert(editor.intern(b"g"), Object::Ref(procedure));
        let mut inner_fonts = Dict::new();
        inner_fonts.insert(editor.intern(b"F0"), Object::Ref(embedded));
        let mut inner_resources = Dict::new();
        inner_resources.insert(editor.intern(b"Font"), Object::Dict(inner_fonts));

        let type3 = editor.allocate();
        let mut dict = Dict::new();
        dict.insert(editor.intern(b"Type"), Object::Name(editor.intern(b"Font")));
        dict.insert(
            editor.intern(b"Subtype"),
            Object::Name(editor.intern(b"Type3")),
        );
        dict.insert(
            editor.intern(b"FontMatrix"),
            Object::Array(vec![
                Object::Real(0.001),
                Object::Int(0),
                Object::Int(0),
                Object::Real(0.001),
                Object::Int(0),
                Object::Int(0),
            ]),
        );
        dict.insert(editor.intern(b"CharProcs"), Object::Dict(procedures));
        dict.insert(editor.intern(b"Resources"), Object::Dict(inner_resources));
        let named = if direct {
            Object::Dict(dict)
        } else {
            editor.put(type3, Object::Dict(dict));
            Object::Ref(type3)
        };

        // The page names the Type 3 font; the embedded face is reachable only
        // through that font's own `/Resources`.
        let page = editor.page_refs()[0];
        let Some(Object::Dict(mut page_dict)) = editor.get(page) else {
            panic!("the page is a dictionary");
        };
        let mut fonts = Dict::new();
        fonts.insert(editor.intern(b"T3"), named);
        let mut resources = Dict::new();
        resources.insert(editor.intern(b"Font"), Object::Dict(fonts));
        page_dict.insert(editor.intern(b"Resources"), Object::Dict(resources));
        editor.put(page, Object::Dict(page_dict));

        let (after, report) = subset(saved(&editor));
        assert_eq!(report.subsetted, Vec::new(), "direct {direct}");
        assert_eq!(
            report.untouched.len(),
            1,
            "direct {direct}: {:?}",
            report.untouched
        );
        assert_eq!(
            report.untouched[0].reason,
            UntouchedReason::Type3Resource,
            "direct {direct}"
        );
        assert_eq!(only_program(&open(after)).len(), whole, "direct {direct}");
    }

    /// 9.6.6.4 ends its selection order with a **guess** — read the code as
    /// the glyph index — which is what every reader does with a subset font
    /// whose producer dropped the `cmap`, and which is not a statement the
    /// font made. Two readers are free to guess differently, so a glyph
    /// dropped on the strength of one guess is a glyph the other reader draws
    /// and no longer has.
    ///
    /// The fixture renames the vendored face's `cmap` and `post` tags in its
    /// table directory: four bytes each, every offset still valid, and the
    /// result is a real TrueType program with no character mapping — which is
    /// exactly what a producer's own subset often is.
    ///
    /// **A name `post` gives is no guess** (9.6.5.4), and a font read by one is
    /// left whole all the same: with its `cmap` gone and its `post` table kept
    /// the face draws what its `cmap` drew, and a subset, which carries no
    /// `post`, would leave a reader the guess.
    #[test]
    fn a_font_whose_codes_resolve_only_by_guess_is_left_whole_and_reported() {
        let sighted = face();
        let named = without_table(&sighted, b"cmap");
        let blinded = without_table(&named, b"post");
        let parsed = |program: &[u8], tag: &[u8; 4]| {
            Sfnt::parse(program)
                .expect("still an sfnt")
                .table(u32::from_be_bytes(*tag))
                .is_some()
        };
        assert!(!parsed(&named, b"cmap") && parsed(&named, b"post"));
        assert!(!parsed(&blinded, b"cmap") && !parsed(&blinded, b"post"));

        let drawn = |program: &[u8], text: &str| {
            let mut builder = DocumentBuilder::new();
            builder.set_subset_fonts(false);
            assert!(builder.add_embedded_font(b"F0", b"Blinded", program));
            builder.add_page(300.0, 100.0, |page| {
                page.text(b"F0", 24.0, 20.0, 40.0, text);
            });
            let built = builder.finish();
            written_support::authored(
                "a font whose codes resolve only by guess is left whole and reported",
                &built,
            );
            built
        };
        for (program, by_name) in [(&named, true), (&blinded, false)] {
            let built = drawn(program, "Handgloves");
            let pixels = render(built.clone()).data;
            let (after, report) = subset(built);
            assert_eq!(report.subsetted, Vec::new());
            assert_eq!(report.untouched.len(), 1, "{:?}", report.untouched);
            assert_eq!(report.untouched[0].reason, UntouchedReason::CodeNotMapped);
            assert_eq!(
                only_program(&open(after.clone())).len(),
                program.len(),
                "the program went through as it was"
            );
            assert!(render(after).data == pixels, "and draws what it drew");
            // One letter, which stands where it does whatever its advance:
            // the builder measures a program with no `cmap` by none.
            assert_eq!(
                render(drawn(&sighted, "H")).data == render(drawn(program, "H")).data,
                by_name,
                "a face read by its names draws what its cmap draws"
            );
        }
    }
}

/// Two things that are only visible when a document has more than one font,
/// or more than one subsetting pass.
#[cfg(test)]
mod identity_and_naming {
    use super::tests_support::*;
    use super::*;

    /// Glyph usage is keyed by the font's **object**, not by the resource name
    /// [`tinker_pdf_content::Glyph::font_id`] carries. Two fonts in one scope
    /// must each keep their own glyphs and neither the other's — merging them
    /// gives one font glyphs it does not need, which is merely wasteful, and
    /// the other none of the ones it does, which is a blank on the page.
    #[test]
    fn two_fonts_in_one_scope_each_keep_their_own_glyphs() {
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(b"F0", b"LiberationSerif", &face()));
        assert!(builder.add_embedded_font(b"F1", b"LiberationSans", &sans_face()));
        builder.add_page(300.0, 100.0, |page| {
            page.text(b"F0", 24.0, 20.0, 60.0, "aaa");
            page.text(b"F1", 24.0, 20.0, 20.0, "zzz");
        });

        let built = builder.finish();
        written_support::authored("two fonts in one scope each keep their own glyphs", &built);
        let (after, report) = subset(built);
        assert_eq!(report.subsetted.len(), 2, "{report:?}");
        let doc = open(after);
        let serif = program_named(&doc, b"LiberationSerif");
        let sans = program_named(&doc, b"LiberationSans");

        assert!(draws(&serif, glyph_of(&serif, 'a')), "the serif drew 'a'");
        assert!(
            !draws(&serif, glyph_of(&serif, 'z')),
            "'z' was never drawn in the serif and its outline is still there"
        );
        assert!(draws(&sans, glyph_of(&sans, 'z')), "the sans drew 'z'");
        assert!(
            !draws(&sans, glyph_of(&sans, 'a')),
            "'a' was never drawn in the sans and its outline is still there"
        );
    }

    /// A `/BaseFont` that already carries a 9.6.4 tag gets that tag
    /// **replaced**, not a second one stacked in front of it: the old tag named
    /// the set of glyphs the producer kept, which is not the set this pass
    /// kept, and `ABCDEF+GHIJKL+Times` is not a name 9.6.4 describes.
    #[test]
    fn an_existing_subset_tag_is_replaced_rather_than_stacked() {
        let built = whole_face_document(&[(40.0, "Handgloves")]);
        let doc = open(built);
        let font = only_font(&doc);

        // The producer's own tag, as a document that arrived already subset
        // would carry it.
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        let tagged = editor.intern(b"AAAAAA+LiberationSerif");
        let Some(Object::Dict(mut dict)) = editor.get(font) else {
            panic!("the font is a dictionary");
        };
        dict.insert(editor.intern(b"BaseFont"), Object::Name(tagged));
        editor.put(font, Object::Dict(dict));

        let (after, report) = subset(saved(&editor));
        let named = report.subsetted[0].base_font.clone();
        assert_eq!(
            named.matches('+').count(),
            1,
            "{named:?} carries more than one tag"
        );
        assert!(named.ends_with("+LiberationSerif"), "{named:?}");
        assert_ne!(&named[..6], "AAAAAA", "the old tag named the old glyph set");

        let doc = open(after);
        for (_, dict) in font_dicts(&doc) {
            let name = base_font(&doc, &dict);
            assert_eq!(String::from_utf8_lossy(&name), named);
        }
    }
}

/// A composite font may have its descendant written in its `/DescendantFonts`
/// (Table 121), and a descriptor, which has to be an object, is read where it is
/// none. Of either there is no object for the pass to name, so it makes one.
#[cfg(test)]
mod parts_inside_a_font {
    use super::tests_support::*;
    use super::*;

    use tinker_pdf_cos::Glyph;

    /// How many references lead to the array that has the descendant, to the
    /// descendant and to the descriptor: none where a part is written where it
    /// is stated, and more than one where an object names the object.
    type Leading = [usize; 3];

    const SHAPES: [Leading; 5] = [[0, 0, 1], [0, 0, 0], [0, 1, 0], [2, 0, 0], [0, 2, 2]];

    /// `value` as its holder is to state it, for so many references to lead to it.
    fn stated(editor: &mut DocumentEditor, value: Object, leading: usize) -> Object {
        (0..leading).fold(value, |value, _| {
            let at = editor.allocate();
            editor.put(at, value);
            Object::Ref(at)
        })
    }

    fn dict_at(editor: &DocumentEditor, at: ObjRef) -> Dict {
        match editor.get(at) {
            Some(Object::Dict(dict)) => dict,
            other => panic!("a dictionary, not {other:?}"),
        }
    }

    /// The font at `font` with its parts led to as `leading` says, and the objects
    /// they were.
    fn led_to(
        editor: &mut DocumentEditor,
        font: ObjRef,
        [list, descendant, descriptor]: Leading,
    ) -> (Dict, Vec<ObjRef>) {
        let mut dict = dict_at(editor, font);
        let descendants = editor.resolve_key(&dict, Name::DESCENDANT_FONTS);
        let of = descendants
            .as_array()
            .and_then(|of| of.first()?.as_objref());
        let mut holder = of.map_or_else(|| dict.clone(), |of| dict_at(editor, of));
        let described = holder.get_ref(Name::FONT_DESCRIPTOR).expect("a descriptor");
        let own = Object::Dict(dict_at(editor, described));
        holder.insert(Name::FONT_DESCRIPTOR, stated(editor, own, descriptor));
        let Some(of) = of else {
            return (holder, vec![described]);
        };
        let of_the_font = stated(editor, Object::Dict(holder), descendant);
        let array = stated(editor, Object::Array(vec![of_the_font]), list);
        dict.insert(Name::DESCENDANT_FONTS, array);
        (dict, vec![of, described])
    }

    /// A page that shows `text` in a composite font over the whole face.
    #[track_caller]
    fn page_of(face: &[u8], text: &str) -> DocumentEditor {
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_cid_font(b"F0", b"LiberationSerif", face));
        let letters: Vec<String> = text.chars().map(String::from).collect();
        let glyphs = letters
            .iter()
            .zip(text.chars())
            .map(|(text, letter)| Glyph {
                id: glyph_of(face, letter),
                text,
            });
        let glyphs: Vec<Glyph<'_>> = glyphs.collect();
        builder.add_page(300.0, 100.0, |page| {
            assert!(page.glyphs(b"F0", 24.0, 20.0, 60.0, &glyphs));
        });
        let bytes = builder.finish();
        written_support::authored("a page in a composite font", &bytes);
        DocumentEditor::new(open(bytes))
    }

    fn composite(editor: &DocumentEditor) -> ObjRef {
        let doc = editor.document();
        let mut fonts = font_dicts(doc).into_iter();
        let font = fonts.find(|(_, dict)| dict.contains_key(Name::DESCENDANT_FONTS));
        font.expect("a composite font").0
    }

    /// The document `own` with its fonts cut: one program for `glyphs` glyphs,
    /// nothing left whole, every font of it under one tag, and the same picture.
    #[track_caller]
    fn cut_for(own: Vec<u8>, glyphs: usize, case: &str) {
        let (after, report) = subset(own.clone());
        assert_eq!(report.untouched, [], "{case}");
        let [cut] = report.subsetted.as_slice() else {
            panic!("one program, {case}: {report:?}");
        };
        assert_eq!(cut.glyphs, glyphs, "{case}");
        assert!(cut.after * 4 < cut.before, "{case}: {cut:?}");
        let (is, was) = (render(after.clone()), render(own));
        assert!(is.data == was.data, "{case}: it draws something else");
        assert!(was.data.iter().any(|byte| *byte < 200), "{case}: no ink");
        let doc = open(after);
        let tag = &cut.base_font.as_bytes()[..7];
        for (at, dict) in font_dicts(&doc) {
            let name = base_font(&doc, &dict);
            assert!(name.starts_with(tag), "{case}: {at:?} is another cut");
        }
    }

    /// A program that two fonts name is cut for what both show, however the parts
    /// of one of them are stated.
    #[test]
    fn a_program_is_cut_for_a_font_with_a_part_inside_it_as_well() {
        let face = face();
        for leading in SHAPES {
            let mut editor = page_of(&face, "agate");
            let first = composite(&editor);
            let (dict, _) = led_to(&mut editor, first, leading);
            let other = editor.allocate();
            editor.put(other, Object::Dict(dict));
            let name = editor.add_resource(0, b"Font", b"F", Object::Ref(other));
            let name = String::from_utf8(name.expect("a name")).expect("ASCII");
            let codes = "onyx".chars().map(|letter| glyph_of(&face, letter));
            let codes: String = codes.map(|code| format!("{code:04X}")).collect();
            let shown = format!("BT /{name} 24 Tf 20 20 Td <{codes}> Tj ET");
            assert!(editor.append_content(0, shown.as_bytes()));
            cut_for(saved(&editor), 8, &format!("{leading:?}"));
        }
    }

    /// The program that such a font alone names is cut for what it shows.
    #[test]
    fn a_font_with_a_part_inside_it_is_cut_like_any_other() {
        let face = face();
        for leading in SHAPES {
            let mut editor = page_of(&face, "agate");
            let font = composite(&editor);
            let (dict, were) = led_to(&mut editor, font, leading);
            editor.put(font, Object::Dict(dict));
            for part in were {
                editor.delete(part);
            }
            cut_for(saved(&editor), 4, &format!("{leading:?}"));
        }
        for descriptor in [0, 2] {
            let mut editor = DocumentEditor::new(open(whole_face_document(&[(40.0, "agate")])));
            let font = only_font(editor.document());
            let (dict, were) = led_to(&mut editor, font, [0, 0, descriptor]);
            editor.put(font, Object::Dict(dict));
            for part in were {
                editor.delete(part);
            }
            cut_for(saved(&editor), 4, &format!("a simple font, {descriptor}"));
        }
    }
}

/// Fonts that no table of the file lists under `/Type /Font`: those of a page
/// brought in from another document, which are objects the editor wrote, and
/// one that does not say what it is.
#[cfg(test)]
mod what_no_table_lists {
    use super::tests_support::*;
    use super::*;

    /// A page a line, all in one font over the whole of `face`.
    #[track_caller]
    fn pages(name: &[u8], face: &[u8], lines: &[&str]) -> Vec<u8> {
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(b"F0", name, face));
        for line in lines {
            builder.add_page(300.0, 100.0, |page| {
                page.text(b"F0", 24.0, 20.0, 40.0, line);
            });
        }
        let bytes = builder.finish();
        written_support::authored("a page a line", &bytes);
        bytes
    }

    /// Every page of a document, drawn.
    fn drawn(bytes: &[u8]) -> Vec<Vec<u8>> {
        let doc = crate::Document::open(bytes.to_vec()).expect("it opens");
        let page = |at| doc.page(at).expect("a page");
        (0..doc.page_count())
            .map(|at| page(at).render(&crate::RenderOptions::default()).data)
            .collect()
    }

    /// An editor of the document `own` with the `count` pages of `other`
    /// brought in after its one.
    #[track_caller]
    fn with_pages_of(own: Vec<u8>, other: Vec<u8>, count: u32) -> DocumentEditor {
        let mut editor = DocumentEditor::new(open(own));
        let source = open(other);
        for page in 0..count {
            editor
                .import_page(&source, page, page + 1)
                .expect("the page is brought in");
        }
        editor
    }

    /// **The programs of pages brought in are cut as the document's own are**,
    /// so nothing their text does not draw is left in the file; and the one two
    /// such pages share, of which each brings a copy, is one program with what
    /// both draw.
    #[test]
    fn the_programs_of_pages_brought_in_are_cut_and_equal_ones_are_one() {
        let own = pages(b"LiberationSerif", &face(), &["agate"]);
        let other = pages(b"LiberationSans", &sans_face(), &["beryl", "onyx"]);
        let before = [drawn(&own), drawn(&other)].concat();
        let mut editor = with_pages_of(own, other, 2);
        let report = apply(&mut editor);
        let after = saved(&editor);

        assert_eq!(report.untouched, []);
        let [serif, sans] = report.subsetted.as_slice() else {
            panic!("one program a face: {report:?}");
        };
        let [copy] = report.joined.as_slice() else {
            panic!("the second page brought another: {report:?}");
        };
        assert_eq!((copy.into, copy.bytes), (sans.program, sans.before));
        assert_eq!(sans.glyphs, 8, "b, e, r, y, l, o, n and x");
        assert_eq!(report.bytes_before(), serif.before + 2 * sans.before);
        assert_eq!(report.bytes_after(), serif.after + sans.after);

        let doc = open(after.clone());
        assert_eq!(program_refs(&doc).len(), 2);
        assert_eq!(doc.get(copy.program).ok().as_deref(), Some(&Object::Null));
        let (sans, whole) = (program_named(&doc, b"LiberationSans"), sans_face());
        for (letter, is_drawn) in [('b', true), ('x', true), ('a', false), ('q', false)] {
            let glyph = glyph_of(&whole, letter);
            assert_eq!(draws(&sans, glyph), is_drawn, "{letter:?}");
        }
        assert!(drawn(&after) == before, "every page draws what it did");
    }

    /// What one of two fonts over equal programs keeps whole, both have whole:
    /// here the form's `/DR` names the document's own.
    #[test]
    fn equal_programs_are_left_whole_together() {
        let own = with_default_resources(whole_face_document(&[(40.0, "agate")]));
        let mut editor = with_pages_of(own, pages(b"LiberationSerif", &face(), &["onyx"]), 1);
        let report = apply(&mut editor);
        let doc = open(saved(&editor));

        assert_eq!(report.subsetted, []);
        let reasons: Vec<_> = report.untouched.iter().map(|left| left.reason).collect();
        assert_eq!(reasons, [UntouchedReason::FieldResource]);
        assert_eq!(report.joined.len(), 1);
        assert_eq!(report.bytes_before(), 2 * report.bytes_after());
        assert_eq!(only_program(&doc), face());
    }

    /// A font without the `/Type` that 9.5 requires is a font where a resource
    /// dictionary names it as one, and its glyphs are kept in a program it
    /// shares with one that says what it is.
    #[test]
    fn a_font_that_does_not_say_it_is_one_keeps_its_glyphs() {
        let doc = open(whole_face_document(&[(60.0, "agate")]));
        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        let Some(Object::Dict(dict)) = editor.get(only_font(&doc)) else {
            panic!("the font is a dictionary");
        };
        let mut silent = Dict::new();
        for (key, value) in dict.iter().filter(|(key, _)| *key != Name::TYPE) {
            silent.insert(*key, value.clone());
        }
        let font = editor.allocate();
        editor.put(font, Object::Dict(silent));
        let name = editor.add_resource(0, b"Font", b"S", Object::Ref(font));
        let name = String::from_utf8(name.expect("a name")).expect("ASCII");
        let shown = format!("BT /{name} 24 Tf 20 20 Td (onyx) Tj ET");
        assert!(editor.append_content(0, shown.as_bytes()));
        let own = saved(&editor);

        let (after, report) = subset(own.clone());
        assert_eq!((report.subsetted.len(), report.untouched.len()), (1, 0));
        assert!(drawn(&after) == drawn(&own));
        assert!(drawn(&own) != drawn(&whole_face_document(&[(60.0, "agate")])));
    }
}

/// Type 3 fonts (9.6.5): procedures nothing shown runs, emptied in place.
///
/// One page, three Type 3 fonts, every procedure a filled box of its own
/// height so a wrongly emptied one shows in the render:
///
/// - `/T3` (object 4): `A` is procedure `a` (object 5, the full em) and `B`
///   is `b` (object 6, half of it), through `differences`;
/// - `/U3` (object 10): `A` is `a` — **the same stream**, object 5 — and `B`
///   is `d` (object 12, a quarter);
/// - `/V3` (object 8): `A` is `c` (object 11), named only by `/Fm0`
///   (object 9), which the page draws only when `content` says so.
///
/// The render is this engine's compared with itself; what is adjudicated is
/// bytes — which streams still hold what they held.
#[cfg(test)]
mod type3_fonts {
    use super::tests_support::*;
    use super::*;

    const A: &str = "1000 0 d0 0 0 1000 1000 re f";
    const B: &str = "1000 0 d0 0 0 1000 500 re f";
    const C: &str = "1000 0 d0 0 0 1000 1000 re f";
    const D: &str = "1000 0 d0 0 0 1000 250 re f";

    fn stream(number: u32, body: &str) -> String {
        format!(
            "{number} 0 obj\n<< /Length {} >>\nstream\n{body}\nendstream\nendobj\n",
            body.len() + 1
        )
    }

    fn face(number: u32, procs: &str, differences: &str) -> String {
        format!(
            "{number} 0 obj\n<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000]\n\
             /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << {procs} >>\n\
             /Encoding << /Type /Encoding /Differences {differences} >>\n\
             /FirstChar 65 /LastChar 66 /Widths [1000 1000] >>\nendobj\n"
        )
    }

    fn document(differences: &str, content: &str) -> Vec<u8> {
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]\n\
             /Resources << /Font << /T3 4 0 R /U3 10 0 R >> /XObject << /Fm0 9 0 R >> >>\n\
             /Contents 7 0 R >>\nendobj\n",
        );
        out.push_str(&face(4, "/a 5 0 R /b 6 0 R", differences));
        out.push_str(&stream(5, A));
        out.push_str(&stream(6, B));
        out.push_str(&stream(7, content));
        out.push_str(&face(8, "/c 11 0 R", "[65 /c]"));
        let form = "BT /V3 20 Tf 100 10 Td (A) Tj ET";
        out.push_str(&format!(
            "9 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 200 100]\n\
             /Resources << /Font << /V3 8 0 R >> >> /Length {} >>\nstream\n{form}\nendstream\nendobj\n",
            form.len() + 1
        ));
        out.push_str(&face(10, "/a 5 0 R /d 12 0 R", "[65 /a /d]"));
        out.push_str(&stream(11, C));
        out.push_str(&stream(12, D));
        out.push_str("trailer\n<< /Size 13 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    /// A procedure's operators, without the end of line [`stream`] writes
    /// before `endstream`.
    fn procedure(doc: &CosDocument, number: u32) -> String {
        String::from_utf8_lossy(
            &doc.stream_decoded(ObjRef::new(number, 0))
                .expect("the procedure decodes"),
        )
        .trim_end()
        .to_string()
    }

    /// The page shows `A` in `/T3` and nothing in `/U3`. `b` and `d` are run
    /// by nothing and are emptied; `a` is kept for `/T3`, and so for `/U3`,
    /// which shares the stream; `/V3` is named only by a form nothing draws
    /// and is left whole, reported. The page renders exactly as it did.
    #[test]
    fn a_procedure_no_shown_glyph_runs_is_emptied_in_place() {
        let bytes = document("[65 /a /b]", "BT /T3 20 Tf 10 10 Td (A) Tj ET");
        let before = render(bytes.clone());
        let (after, report) = subset(bytes);

        let doc = open(after.clone());
        assert_eq!(procedure(&doc, 5), A, "a: shown through /T3");
        assert_eq!(procedure(&doc, 6), "0 0 d0", "b: shown by nothing");
        assert_eq!(procedure(&doc, 12), "0 0 d0", "d: shown by nothing");
        assert_eq!(procedure(&doc, 11), C, "c: its font was never walked");

        let fonts: Vec<(u32, usize, usize)> = report
            .type3
            .iter()
            .map(|t| (t.font.num, t.kept, t.emptied))
            .collect();
        assert_eq!(fonts, vec![(4, 1, 1), (10, 1, 1)]);
        assert_eq!(
            report.type3_untouched,
            vec![Untouched {
                program: ObjRef::new(8, 0),
                base_font: String::new(),
                bytes: C.len() + 1,
                reason: UntouchedReason::ScopeNotWalked,
            }]
        );
        assert!(report.subsetted.is_empty() && report.untouched.is_empty());

        assert_eq!(
            render(after).data,
            before.data,
            "the page renders as it did"
        );
    }

    /// The fonts of a page brought in from another document are objects the
    /// editor wrote, their procedures streams it wrote, and are emptied alike.
    #[test]
    fn a_procedure_of_a_page_brought_in_is_emptied_too() {
        let bytes = document("[65 /a /b]", "BT /T3 20 Tf 10 10 Td (A) Tj ET");
        let before = render(bytes.clone());
        let mut editor = DocumentEditor::new(open(whole_face_document(&[(40.0, "agate")])));
        editor
            .import_page(&open(bytes), 0, 0)
            .expect("the page is brought in");
        let report = apply(&mut editor);
        let after = saved(&editor);

        // `/V3` is only in the resources of a form that the page does not draw.
        let fonts: Vec<(usize, usize)> = report
            .type3
            .iter()
            .map(|font| (font.kept, font.emptied))
            .collect();
        assert_eq!(fonts, vec![(1, 1), (1, 1)], "/T3 and /U3");
        let left: Vec<UntouchedReason> = report
            .type3_untouched
            .iter()
            .map(|font| font.reason)
            .collect();
        assert_eq!(left, vec![UntouchedReason::ScopeNotWalked], "/V3");
        assert_eq!(render(after).data, before.data);
    }

    /// A `/CharProcs` entry that names something other than a stream is no
    /// glyph procedure (9.6.4 Table 110): here `/T3`'s `b` names object 1, the
    /// catalog, as a damaged file's entry can. Nothing draws through it and
    /// nothing is written over it, so the save's catalog is the document's,
    /// its page still there, and the font's one procedure is kept for the `A`
    /// it shows.
    #[test]
    fn a_char_procs_entry_that_names_no_stream_is_no_procedure() {
        let bytes = String::from_utf8(document("[65 /a /b]", "BT /T3 20 Tf 10 10 Td (A) Tj ET"))
            .expect("the fixture is text")
            .replace("/a 5 0 R /b 6 0 R", "/a 5 0 R /b 1 0 R")
            .into_bytes();
        let (after, report) = subset(bytes);

        let doc = open(after);
        let catalog = doc.catalog().expect("the catalog is still one");
        assert_eq!(catalog.get_ref(Name::PAGES), Some(ObjRef::new(2, 0)));
        assert_eq!(tinker_pdf_cos::pages::count(&doc), 1);
        assert_eq!(procedure(&doc, 5), A, "a: shown through /T3");
        let fonts: Vec<(u32, usize, usize)> = report
            .type3
            .iter()
            .map(|t| (t.font.num, t.kept, t.emptied))
            .collect();
        assert_eq!(fonts, vec![(4, 1, 0), (10, 1, 1)], "b is none of /T3's");
    }

    /// `/Differences [65 /a 65 /b]` gives code 65 two names. This engine
    /// draws the first; a reader that takes the last draws `b`. Both are
    /// kept, because emptying the one this engine does not draw would blank
    /// the glyph in that reader.
    #[test]
    fn every_name_a_shown_code_is_given_is_kept() {
        let (after, report) = subset(document("[65 /a 65 /b]", "BT /T3 20 Tf 10 10 Td (A) Tj ET"));
        let doc = open(after);
        assert_eq!(procedure(&doc, 5), A);
        assert_eq!(procedure(&doc, 6), B, "b is code 65's second name");
        assert_eq!(report.type3[0].emptied, 0);
    }

    /// Drawn through the form, `/V3` is walked and cut like the others; a
    /// glyph a form shows is a glyph shown.
    #[test]
    fn a_glyph_a_form_shows_keeps_its_procedure() {
        let (after, report) = subset(document(
            "[65 /a /b]",
            "/Fm0 Do BT /U3 20 Tf 10 10 Td (B) Tj ET",
        ));
        let doc = open(after);
        assert_eq!(procedure(&doc, 11), C, "c, through the form");
        assert_eq!(procedure(&doc, 12), D, "d, through /U3's B");
        assert_eq!(procedure(&doc, 5), "0 0 d0", "a: neither font shows A");
        assert!(
            report.type3_untouched.is_empty(),
            "{:?}",
            report.type3_untouched
        );
    }

    /// A Type 3 font left whole means its procedures are in the file, and the
    /// save door says so: [`crate::SubsetOutcome::removed`] is `false` for
    /// the unwalked `/V3`, as it is for an unwalked program.
    #[test]
    fn a_type3_font_left_whole_means_the_disclosure_is_not_out_of_the_file() {
        let doc = open(document("[65 /a /b]", "BT /T3 20 Tf 10 10 Td (A) Tj ET"));
        let mut editor = DocumentEditor::new(doc);
        let saved = crate::write::save(&mut editor, &crate::SaveOptions::default());
        written_support::rewritten(
            "a Type 3 font left whole",
            editor.document().bytes(),
            &saved.bytes,
        );
        assert!(
            !saved.fonts.removed(),
            "/V3's procedure is still in the file"
        );

        let doc = open(document(
            "[65 /a /b]",
            "/Fm0 Do BT /T3 20 Tf 10 10 Td (A) Tj ET",
        ));
        let mut editor = DocumentEditor::new(doc);
        let saved = crate::write::save(&mut editor, &crate::SaveOptions::default());
        written_support::rewritten(
            "a Type 3 font measured whole",
            editor.document().bytes(),
            &saved.bytes,
        );
        assert!(saved.fonts.removed(), "every procedure was measured");
    }

    /// A page that shows `A` in `/T3` and paints with what `content` names:
    /// `/P0` (object 13) is a tiling pattern whose cell shows `B` in the
    /// same font, and `/GS0`'s soft mask's group (object 14) shows `B` too.
    /// When `own` says so each names the font `/X3` in `/Resources` of its
    /// own, a name the page does not have, so only a walk in that scope
    /// finds it; when not, each says `/T3` and resolves in the page's.
    /// `/Fm0` (object 15), a form with no resources of its own, paints with
    /// `/P0`, and so does `/P1`'s cell (object 16).
    fn unrun_document(content: &str, own: bool) -> Vec<u8> {
        let (resources, font) = if own {
            ("/Resources << /Font << /X3 4 0 R >> >>", "/X3")
        } else {
            ("", "/T3")
        };
        let cell = format!("BT {font} 10 Tf 0 4 Td (B) Tj ET");
        let group = format!("BT {font} 20 Tf 120 10 Td (B) Tj ET");
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]\n\
             /Resources << /Font << /T3 4 0 R >> /Pattern << /P0 13 0 R /P1 16 0 R >>\n\
             /ExtGState << /GS0 << /SMask << /S /Alpha /G 14 0 R >> >> >>\n\
             /XObject << /Fm0 15 0 R >> >>\n\
             /Contents 7 0 R >>\nendobj\n",
        );
        out.push_str(&face(4, "/a 5 0 R /b 6 0 R", "[65 /a /b]"));
        out.push_str(&stream(5, A));
        out.push_str(&stream(6, B));
        out.push_str(&stream(7, content));
        out.push_str(&format!(
            "13 0 obj\n<< /Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1\n\
             /BBox [0 0 20 20] /XStep 20 /YStep 20 {resources} /Length {} >>\n\
             stream\n{cell}\nendstream\nendobj\n",
            cell.len() + 1
        ));
        out.push_str(&format!(
            "14 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 200 100]\n\
             /Group << /S /Transparency >> {resources} /Length {} >>\n\
             stream\n{group}\nendstream\nendobj\n",
            group.len() + 1
        ));
        out.push_str(&format!(
            "15 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 200 100] /Length {} >>\n\
             stream\n{PAINT}\nendstream\nendobj\n",
            PAINT.len() + 1
        ));
        let nested = "/Pattern cs /P0 scn 0 0 20 20 re f";
        out.push_str(&format!(
            "16 0 obj\n<< /Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1\n\
             /BBox [0 0 20 20] /XStep 20 /YStep 20 /Length {} >>\n\
             stream\n{nested}\nendstream\nendobj\n",
            nested.len() + 1
        ));
        out.push_str("trailer\n<< /Size 17 /Root 1 0 R >>\n%%EOF\n");
        out.into_bytes()
    }

    /// What paints with the cell of [`unrun_document`]'s `/P0`.
    const PAINT: &str = "/Pattern cs /P0 scn 100 10 80 80 re f";

    /// `B` is shown only inside a tiling pattern's cell, filled or stroked,
    /// or a soft mask's group, which the interpreter does not run — the
    /// renderer paints a cell itself, and a mask's group is offered to a
    /// device that may decline it. Until October 2026 the walk never saw
    /// either, `b` was emptied as shown by nothing, and the pattern drew a
    /// blank where it had drawn `B`.
    #[test]
    fn a_glyph_shown_only_in_a_tiling_cell_or_a_mask_group_keeps_its_procedure() {
        for own in [true, false] {
            for (paint, what) in [
                (
                    "/Pattern cs /P0 scn 100 10 80 80 re f",
                    "a tiling pattern's cell",
                ),
                (
                    "/Pattern CS /P0 SCN 8 w 100 10 80 80 re S",
                    "a stroking pattern's cell",
                ),
                ("/GS0 gs 0 0 200 100 re f", "a soft mask's group"),
                ("/Fm0 Do", "a tiling pattern's cell a form paints with"),
                (
                    "/Pattern cs /P1 scn 100 10 80 80 re f",
                    "a tiling pattern's cell another cell paints with",
                ),
            ] {
                let bytes =
                    unrun_document(&format!("BT /T3 20 Tf 10 10 Td (A) Tj ET {paint}"), own);
                let before = render(bytes.clone());
                let (after, report) = subset(bytes);
                let doc = open(after.clone());
                assert_eq!(procedure(&doc, 5), A, "{what}, own resources {own}");
                assert_eq!(
                    procedure(&doc, 6),
                    B,
                    "{what}, own resources {own}: b is shown there"
                );
                assert_eq!(report.type3[0].emptied, 0, "{what}, own resources {own}");
                assert_eq!(
                    render(after).data,
                    before.data,
                    "{what}, own resources {own}: the page renders as it did"
                );
            }
        }
    }

    /// A glyph procedure is content too: `a`'s paints with `/P0`, whose cell
    /// shows `B`, so showing `A` keeps `b`.
    #[test]
    fn a_cell_a_glyph_procedure_paints_with_keeps_its_procedure() {
        let painting = format!("1000 0 d0 {PAINT}");
        let bytes = String::from_utf8(unrun_document("BT /T3 20 Tf 10 10 Td (A) Tj ET", true))
            .expect("ASCII")
            .replacen(&stream(5, A), &stream(5, &painting), 1);
        let (after, report) = subset(bytes.into_bytes());
        let doc = open(after);
        assert_eq!(procedure(&doc, 5), painting);
        assert_eq!(
            procedure(&doc, 6),
            B,
            "b is shown in the cell a's procedure paints"
        );
        assert_eq!(report.type3[0].emptied, 0);
    }

    /// A cell nothing paints with is not a use: `/P0` is named and never
    /// selected, so its `B` is shown by nothing and `b` is emptied.
    #[test]
    fn a_tiling_cell_nothing_paints_with_is_not_a_use() {
        let (after, report) = subset(unrun_document("BT /T3 20 Tf 10 10 Td (A) Tj ET", false));
        assert_eq!(procedure(&open(after), 6), "0 0 d0");
        assert_eq!(report.type3[0].emptied, 1);
    }

    /// A code shown through a Type 3 font whose procedure this engine did not
    /// run is still a code shown. With no `/FontMatrix`, or a procedure that
    /// does not decode, the interpreter draws the glyph as an ordinary one —
    /// and a reader that defaults the matrix, or decodes the stream, runs the
    /// procedure. Until October 2026 only a procedure this engine ran was
    /// counted, and every procedure of such a font was emptied.
    #[test]
    fn a_code_shown_without_its_procedure_running_keeps_the_procedure() {
        let content = "BT /T3 20 Tf 10 10 Td (AB) Tj ET";
        let without_matrix = String::from_utf8(document("[65 /a /b]", content))
            .expect("ASCII")
            .replacen("/FontMatrix [0.001 0 0 0.001 0 0] ", "", 1);
        let (after, report) = subset(without_matrix.into_bytes());
        let doc = open(after);
        assert_eq!(procedure(&doc, 5), A, "no /FontMatrix: a");
        assert_eq!(procedure(&doc, 6), B, "no /FontMatrix: b");
        assert_eq!(report.type3[0].emptied, 0);

        let undecodable = String::from_utf8(document("[65 /a /b]", content))
            .expect("ASCII")
            .replacen(
                &stream(6, B),
                "6 0 obj\n<< /Filter /FlateDecode /Length 4 >>\nstream\nnope\nendstream\nendobj\n",
                1,
            );
        // Damage on purpose, copied through: the procedure that does not
        // decode is kept as it was.
        let mut editor = DocumentEditor::new(open(undecodable.into_bytes()));
        let report = apply(&mut editor);
        let out = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        written_support::expecting(
            "an undecodable procedure, subset",
            &out,
            &[written_support::Expected::Defect(
                crate::DefectKind::RepairedWhileReading(crate::WarningKind::Filter(
                    tinker_pdf_filters::Warning::RawDeflateFallback,
                )),
            )],
        );
        assert_eq!(
            (report.type3[0].kept, report.type3[0].emptied),
            (2, 0),
            "an undecodable b is kept"
        );
    }

    /// A code `/Differences` gives no name has no procedure this pass can
    /// say it reaches — a reader may look it up through a base encoding —
    /// so the font is left whole and named, as a program whose codes map
    /// only by guess is.
    #[test]
    fn a_code_with_no_name_leaves_the_font_whole() {
        for (differences, content, what) in [
            (
                "/Differences [65 /a /b] ",
                "BT /T3 20 Tf 10 10 Td (AC) Tj ET",
                "C is not in /Differences",
            ),
            (
                "",
                "BT /T3 20 Tf 10 10 Td (A) Tj ET",
                "there is no /Differences",
            ),
        ] {
            let bytes = String::from_utf8(document("[65 /a /b]", content))
                .expect("ASCII")
                .replacen(
                    "/Encoding << /Type /Encoding /Differences [65 /a /b] >>",
                    &format!("/Encoding << /Type /Encoding {differences}>>"),
                    1,
                );
            let (after, report) = subset(bytes.into_bytes());
            let doc = open(after);
            assert_eq!(procedure(&doc, 5), A, "{what}: a is left with its font");
            assert_eq!(procedure(&doc, 6), B, "{what}: b is left with its font");
            assert!(
                report
                    .type3_untouched
                    .iter()
                    .any(|u| u.program.num == 4 && u.reason == UntouchedReason::CodeNotMapped),
                "{what}: {:?}",
                report.type3_untouched
            );
        }
    }

    /// A Type 3 font written into the page's `/Font` itself has no object
    /// for the sweep to find or for a glyph to be credited to: its
    /// procedures are left as they were, and it is named by its first one.
    /// `/I3`, an object, shares the direct font's `b` and shows nothing; the
    /// stream is kept for the font that cannot be measured.
    #[test]
    fn a_type3_font_written_into_the_resources_is_left_whole_and_reported() {
        let mut out = String::from("%PDF-1.7\n");
        out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.push_str("2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n");
        out.push_str(
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]\n\
             /Resources << /Font << /D3 << /Type /Font /Subtype /Type3 /Name /Direct\n\
             /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0]\n\
             /CharProcs << /a 5 0 R /b 6 0 R >>\n\
             /Encoding << /Type /Encoding /Differences [65 /a /b] >>\n\
             /FirstChar 65 /LastChar 66 /Widths [1000 1000] >> /I3 7 0 R >> >>\n\
             /Contents 4 0 R >>\nendobj\n",
        );
        out.push_str(&stream(4, "BT /D3 20 Tf 10 10 Td (A) Tj ET"));
        out.push_str(&stream(5, A));
        out.push_str(&stream(6, B));
        out.push_str(&face(7, "/b 6 0 R", "[65 /b]"));
        out.push_str("trailer\n<< /Size 8 /Root 1 0 R >>\n%%EOF\n");

        let (after, report) = subset(out.into_bytes());
        let doc = open(after);
        assert_eq!(procedure(&doc, 6), B, "b is shown by nothing and kept");
        assert_eq!(
            report
                .type3
                .iter()
                .map(|t| (t.font.num, t.kept, t.emptied))
                .collect::<Vec<_>>(),
            vec![(7, 1, 0)],
            "/I3 keeps the stream the direct font has"
        );
        assert_eq!(
            report.type3_untouched,
            vec![Untouched {
                program: ObjRef::new(5, 0),
                base_font: "Direct".to_string(),
                bytes: A.len() + B.len() + 2,
                reason: UntouchedReason::NotAnObject,
            }]
        );
    }
}
