//! Saving a document, with the font policy attached to the save rather than
//! left to the caller's memory.
//!
//! [`crate::subset`] does the work and has since it landed; what it did not
//! have is a door that runs it without being asked. Nothing on
//! [`tinker_pdf_cos::WriteOptions`], on [`DocumentEditor::save`] or in `tpdf`
//! ran it, so a redaction that must not disclose had to *remember* to — and a
//! redacted document whose embedded face still carries the removed letters'
//! outlines says what the redaction was for. That is the gap this module
//! closes: [`save`] subsets by **default**, and keeping the programs whole is
//! the thing a caller asks for.
//!
//! # Why the switch is not on `WriteOptions`
//!
//! It is the obvious place and it cannot work, for a reason that is about the
//! crate graph rather than about taste.
//!
//! [`tinker_pdf_cos::WriteOptions`] lives in `tinker-pdf-cos`.
//! [`crate::subset::apply`] lives here, in the facade, because it is driven by
//! the **interpreter's own glyph walk** — it is one `interpret` into a
//! recording device over this crate's own page-resource resolver, so that the
//! glyphs kept are the glyphs this engine actually draws. `tinker-pdf-cos`
//! depends on neither the interpreter nor this crate, and `cargo xtask dag`
//! enforces that direction against a declared graph. So a
//! `WriteOptions::subset_fonts: bool` would be a flag the crate that carries
//! it cannot act on: every caller who wrote through [`DocumentEditor::save`] —
//! which is the documented door, the one `docs/features/writing.md` shows —
//! would set it, get no subsetting, and be told nothing. **A silent flag on
//! the disclosure path is worse than no flag**, because the caller who reaches
//! for it is by definition the caller who needs it.
//!
//! Three ways out were weighed:
//!
//! - **The flag on `WriteOptions`, honoured here, ignored there.** Rejected
//!   for the paragraph above. A flag whose meaning depends on which door you
//!   used is a flag that lies through one of them.
//! - **Move the subsetting down into `tinker-pdf-cos`.** It would make the
//!   flag honest and it costs the thing that makes the pass correct: the walk
//!   is `tinker_pdf_content::interpret` over `PageResources`, which resolves
//!   `/Encoding`, `/Differences`, CMaps and Type 3 procedures, descends into
//!   form XObjects at any depth and reads every state of every `/AP`. Moving
//!   it down means moving the interpreter down, or writing a second glyph
//!   resolver in `tinker-pdf-cos` — and a second answer to "what does this
//!   code decode to" is a second engine, which is exactly what
//!   [`crate::subset`]'s own walk exists to avoid. The cost is not worth a
//!   field.
//! - **The switch on the facade's own save path**, which is this module. The
//!   type that carries the flag is then the one that can act on it, and
//!   `WriteOptions` stays a description of *bytes on disk* — layout, version,
//!   compression, encryption — which is all it has ever been.
//!
//! # What stops a caller believing they subsetted when they did not
//!
//! Two things, and neither is a convention.
//!
//! 1. **The cos door offers nothing to believe in.**
//!    [`tinker_pdf_cos::WriteOptions`] has no font field at all, and its own
//!    documentation says so and points here. A caller writing through
//!    [`DocumentEditor::save`] cannot set a switch, so there is no switch to
//!    be wrong about. `the_two_doors_differ_and_the_difference_is_pinned`
//!    holds the two apart as a tested fact rather than a claim in prose.
//! 2. **This door states what it did.** [`save`] returns [`Saved`], which is
//!    `#[must_use]`, and its [`Saved::fonts`] is a [`SubsetOutcome`] rather
//!    than a `bool` — so "nothing was asked for", "the programs were cut and
//!    the originals are gone" and "the programs were cut and the originals
//!    are **still in the file**" are three different values a caller must
//!    match on. The third is not hypothetical: see below.
//!
//! # The incremental save, which is the second silent failure
//!
//! An incremental update appends (7.5.6): the original bytes survive
//! byte-for-byte as a prefix, the *original font programs included*. Subsetting
//! before one of those is worse than not subsetting at all — the file grows by
//! a second copy of every face, and the outlines the caller thought they had
//! removed are still there, at their original offsets, where anyone scanning
//! the bytes finds them.
//!
//! This is not refused, and the choice is worth defending, because refusing
//! would be the tidier-looking answer. Declining to run a pass the caller
//! asked for — on the grounds that this door thinks it pointless — is this
//! module second-guessing the caller, and a caller may legitimately want a
//! viewer to *use* the smaller program while the signature over the prefix
//! survives. The house style is to do what was asked and name the consequence
//! (ruling 10), not to quietly not do it. So it is **named**: that save
//! returns
//! [`SubsetOutcome::CutButTheOriginalsRemain`], which carries the same report
//! and cannot be mistaken for [`SubsetOutcome::Cut`].
//! [`SubsetOutcome::removed`] is the one-call form of the question
//! "is the disclosure out of this file".
//!
//! # `tpdf`'s flag arrived with its write half
//!
//! The roadmap row this module closes asked for a `tpdf` flag as well, and
//! when it closed there was no place for one: every subcommand was read-only.
//! The flag waited for the CLI's write half, its own roadmap row, rather than
//! arriving before the door it wraps — ruling 11 makes a subcommand a wrapper
//! over this function with no logic of its own. That half has landed: `merge`,
//! `split`, `rotate`, `encrypt`, `decrypt`, `attach`, `stamp` and `sanitise`
//! all save through [`save`] and all take `--font-policy subset|keep`, whose
//! default is this module's (`tools/tpdf/src/writing.rs`). The other
//! `DocumentEditor::save` calls inside `tpdf` — `probe`'s rotate-and-crop
//! relations and `check --strict` — still rewrite **in memory to measure**,
//! and take no policy: one there would change what they measure rather than
//! what a user gets, and `check --strict` in particular has to validate the
//! document the reader saw and not a smaller one.
//!
//! # Images, the second pass on this door
//!
//! [`SaveOptions::images`] recodes and downsamples image XObjects, and is
//! **off by default**: [`ImagePolicy::Keep`] never enters the pass, so a
//! default save writes every image stream through as the file stored it.
//! The switch is here and not on a `WriteOptions::images` for the fonts'
//! reason and one of its own — a resolution is a property of where an image
//! is *drawn*, which only the interpreter's walk can say — and `recode.rs`'s
//! header sets both out. It runs before the font pass and reports on
//! [`Saved::images`] in the same shape as [`Saved::fonts`], including the
//! incremental case: an appended save leaves every original image stream in
//! the prefix, so a smaller file is not what it produces, and
//! [`ImageOutcome::RecodedButTheOriginalsRemain`] says so.
//!
//! # Missing fonts, embedded when asked
//!
//! [`SaveOptions::embed`] is a [`FontEmbedding`], **off by default** as the
//! image pass is: [`FontEmbedding::Leave`] never enters the pass, so a save
//! writes what it wrote before the pass existed. Asked with a provider, the
//! save embeds, for each font the pages draw whose dictionary embeds no
//! program, the face that provider answers — the face the page was drawn
//! with — cut to the glyphs drawn, and reports each font embedded or left,
//! with its reason, on [`Saved::embedded`] (`docs/design/font-embedding.md`,
//! `crate::embed`). It runs between the image pass and the font pass: it
//! reads content streams, as the font pass does, and writes none, and the
//! programs it writes are cut already, so the font pass is handed them and
//! passes over them, whatever [`SaveOptions::fonts`] says of the document's
//! own. An incremental save appends them with the dictionaries that name
//! them; the original file embedded none, so nothing of the pass's is left
//! in its prefix.
//!
//! # Streams in other files, taken in when asked
//!
//! [`SaveOptions::external`] is an [`ExternalStreams`], **off by default** as
//! the passes above are: [`ExternalStreams::Keep`] writes a stream whose bytes
//! are in another file (7.3.8.2) as the document has it, still in that file.
//! Asked with an [`ExternalFiles`], the save asks its host for each such file
//! and writes the bytes in the stream's own place, and reports each stream
//! taken in or left, with its reason, on [`Saved::external`]
//! (`crate::external`). It runs before every other pass, which then find a
//! document whose streams are its own: a content stream taken in is walked for
//! its fonts, and an image is recoded as any image is. An incremental save
//! appends the streams with their bytes over the ones that had none.
//!
//! # Type 1 programs as CFF, when asked
//!
//! [`SaveOptions::type1`] is a [`Type1Programs`], **`Keep` by default**: a
//! Type 1 program stays one, cut as [`SaveOptions::fonts`] says. Asked to
//! [`Type1Programs::Convert`], the font pass rewrites each Type 1 program it
//! cuts as `/FontFile3 /Subtype /Type1C` and cuts that with the CFF
//! subsetter, where the conversion draws every glyph as the program did and
//! every code the pages show reaches the same glyph through a CFF program's
//! route (`crate::subset`, *A Type 1 program converted, when asked*); one
//! that cannot be is cut as a Type 1 program and named, with its reason, in
//! [`SubsetReport::unconverted`]. [`FontPolicy::Keep`] runs no font pass, so
//! it converts nothing.
//!
//! # One face, one program, when asked
//!
//! [`SaveOptions::unify_fonts`] has the font pass make one program of those that
//! were cut from one face, which is what a merge of documents holds, wherever no
//! glyph and no code a page shows is another in it (`crate::subset`, *Several
//! programs of one face made one, when asked*). Each stream that went is in
//! [`SubsetReport::joined`], and each program that is one with no other of its
//! name in [`SubsetReport::apart`], with its reason. [`FontPolicy::Keep`] joins
//! none, as it cuts none.
//!
//! # Programs of the standard fonts, dropped when asked
//!
//! [`SaveOptions::standard_14`] is a [`Standard14Programs`], **`Keep` by
//! default** and in every preset. Asked to [`Standard14Programs::Drop`], the save
//! takes out each program embedded under the name of one of the fourteen
//! standard fonts (9.6.2.2) where every glyph that a page shows through it is
//! one the standard font has at the same width, and leaves the font a reference
//! to that (`docs/design/optimisation.md`, *A standard font's program*). What a
//! page looks like is then the shapes of whatever face its reader has. It runs
//! after the embedding pass and before the font pass, whatever
//! [`SaveOptions::fonts`] says, and [`Saved::standard_14`] names each program
//! that went and each that stays, with its reason.
//!
//! # Content in fewer bytes, when asked
//!
//! [`SaveOptions::content`] is a [`ContentPolicy`], **`Keep` by default**. Asked to
//! [`ContentPolicy::Minify`], the save writes every stream of content that a page
//! reaches in fewer bytes, where the file then has fewer of it, and changes nothing
//! that is drawn or read of it (`docs/design/optimisation.md`, *Content*). It runs
//! before every other pass, all of which read content, and [`Saved::content`] names
//! each stream that was written anew and each that was not.
//!
//! # Presets
//!
//! A [`Preset`] is a bundle of these options under the name of what a document
//! is made ready for (`docs/design/optimisation.md`). It has no path of its own
//! through a save: [`Preset::options`] answers with the [`SaveOptions`] it
//! stands for, any of which a caller changes before saving. None of the four
//! loses anything but resolution, and each says how much of that.
//!
//! # A PDF/A, or why it is none
//!
//! [`save_archival`] is [`save`] under a profile of ISO 19005
//! (`docs/features/pdfa.md`). It has a result of its own, since a document may be none
//! that the profile has: the file, which this build's validator finds nothing against,
//! or every reason with its clause, [`NotArchival`]. No option asks for it, because
//! [`save`] has nowhere to say no.
//!
//! # Appending, and reading what was appended
//!
//! [`append`] is the edit-and-reopen door (`docs/design/performance.md`,
//! P-17): it writes an editor's edits as the update section an incremental
//! save appends ([`DocumentEditor::save_update`]), and reopens the document the
//! editor was made from over that section
//! ([`CosDocument::reopen`](crate::CosDocument::reopen)), so the caller holds
//! the bytes to append and the document they make, read as a fresh open of
//! the whole file reads it. Neither costs the document: nothing
//! of its bytes is copied, its cross-reference chain is not walked again and
//! its entries are not probed again, and every object the edits leave alone is
//! its own parse, kept. It runs neither pass [`save`] runs. Both would cut
//! programs and images whose originals an update leaves in the file (7.5.6),
//! as [`SubsetOutcome::CutButTheOriginalsRemain`] says of [`save`] under
//! [`WriteMode::Incremental`]; a caller who wants the smaller programs drawn
//! saves through [`save`] and opens what it wrote.
//!
//! # What this module is not
//!
//! It is not a second serializer. Every byte still comes from
//! [`DocumentEditor::save`] or [`DocumentEditor::save_update`]; this runs its
//! passes over the editor first and then calls one. Signing
//! ([`DocumentEditor::save_signed`]) has no door here on purpose: it is
//! incremental by definition, so what the incremental save's section says
//! applies to all of it, and a caller who wants a signed document with subset
//! fonts subsets, rewrites, reopens and signs that.
//!
//! # A document, saved
//!
//! What came of a document's fonts is said beside its bytes, for a caller who
//! has to know whether letters that are drawn nowhere any more are out of them
//! too:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
//! # let program = std::fs::read(path)?;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_embedded_font(b"F1", b"TwoColours-Regular", &program);
//! # builder.add_page(200.0, 100.0, |page| page.text(b"F1", 24.0, 20.0, 40.0, "AA"));
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::write::{save, SaveOptions, Saved, SubsetOutcome};
//!
//! let saved: Saved = save(&mut document.editor(), &SaveOptions::default());
//! assert!(saved.bytes.starts_with(b"%PDF-"));
//! let SubsetOutcome::Cut(report) = &saved.fonts else { return Err("the pass ran")? };
//! // A font that would come out no shorter is left as it was, and may have some.
//! assert_eq!((report.subsetted.len(), report.untouched.len()), (0, 1));
//! assert!(!saved.fonts.removed());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! One that keeps them whole for somebody who goes on writing in them:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
//! # let program = std::fs::read(path)?;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_embedded_font(b"F1", b"TwoColours-Regular", &program);
//! # builder.add_page(200.0, 100.0, |page| page.text(b"F1", 24.0, 20.0, 40.0, "AA"));
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::write::{save, FontPolicy, SaveOptions, SubsetOutcome};
//!
//! let options = SaveOptions { fonts: FontPolicy::Keep, ..SaveOptions::default() };
//! let saved = save(&mut document.editor(), &options);
//! assert_eq!(saved.fonts, SubsetOutcome::Kept);
//! assert!(saved.fonts.report().is_none() && !saved.fonts.removed());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # In fewer bytes
//!
//! What each pass did is told by itself, and one that nobody asked for did
//! nothing:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.raw(b"q  1.000 0 0 1.000 0 0 cm  0.500 g   20.000 20.00 100.00 60.00 re   f  Q");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::write::{save, ContentOutcome, ContentPolicy, ImageOutcome, SaveOptions};
//!
//! let options = SaveOptions { content: ContentPolicy::Minify, ..SaveOptions::default() };
//! let saved = save(&mut document.editor(), &options);
//! assert!(matches!(saved.content, ContentOutcome::Minified(_)));
//! assert_eq!(saved.content.report().map(|report| report.minified.len()), Some(1));
//! assert_eq!(saved.images, ImageOutcome::Kept);
//! assert!(saved.images.report().is_none());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! For readers that have the fourteen standard fonts themselves, and with the
//! fonts of the oldest format in a shorter one:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
//! #     page.text(b"F1", 12.0, 20.0, 150.0, "Water is 31.20.");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::write::{
//!     save, SaveOptions, Standard14Outcome, Standard14Programs, Type1Programs,
//! };
//!
//! let mut options = SaveOptions::default();
//! options.standard_14 = Standard14Programs::Drop;
//! options.type1 = Type1Programs::Convert;
//! let saved = save(&mut document.editor(), &options);
//! // This document names one and has no program of it, so that there was none to drop.
//! assert!(matches!(saved.standard_14, Standard14Outcome::Dropped(_)));
//! assert!(saved.standard_14.report().is_some());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What a document is for, by a name in somebody's settings, and an option of
//! theirs beside it:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
//! # let picture = std::fs::read(path)?;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_image(b"Im", &tinker_pdf::PictureFile::read(&picture)?.picture(0)?.image());
//! # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 12.0, 8.0));
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::write::{save, Preset};
//!
//! assert_eq!(Preset::ALL.map(Preset::name), ["screen", "ebook", "print", "prepress"]);
//! let preset = Preset::named("screen").ok_or("there is none of that name")?;
//! let mut options = preset.options();
//! options.write.linearize = true;
//! let saved = save(&mut document.editor(), &options);
//! // Its picture had three times the samples that a screen shows of it.
//! let report = saved.images.report().ok_or("a preset looks at the pictures")?;
//! assert_eq!((report.recoded[0].size, report.recoded[0].resized), ((48, 32), (16, 10)));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # While a document is edited
//!
//! What an edit adds to the file, and the document as it is then, without the
//! file being read again:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
//! #     page.text(b"F1", 12.0, 20.0, 150.0, "Water is 31.20.");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::write::{append, AppendOptions, Appended};
//! use tinker_pdf::{annotate, Annotation, RenderOptions};
//!
//! let options = RenderOptions::default();
//! let mut picture = document.page(0).ok_or("a page")?.render(&options);
//! let mut editor = document.editor();
//! let note = Annotation::text((200.0, 150.0, 220.0, 170.0), "Is this right?");
//! annotate::add(&mut editor, 0, &note)?;
//! let appended: Appended = append(&document, &editor, &AppendOptions::default())?;
//! // Behind the file as it is, these bytes are the document with the note.
//! assert!(appended.update.len() < 2_000);
//!
//! // Only the part of the page that changed is drawn again.
//! let patch = appended.patch(0, &mut picture, &options);
//! assert!(patch.is_some());
//! let whole = appended.document.page(0).ok_or("a page")?.render(&options);
//! assert_eq!(picture.data, whole.data);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! An editor of another document has nothing to add to this one:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
//! #     page.text(b"F1", 12.0, 20.0, 150.0, "Water is 31.20.");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::write::{append, AppendError, AppendOptions};
//!
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_page(200.0, 100.0, |_| {});
//! # let other = tinker_pdf::Document::open(builder.finish())?;
//! let refused = append(&document, &other.editor(), &AppendOptions::default()).err();
//! assert_eq!(refused, Some(AppendError::NotThisDocument));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What was left as it was
//!
//! Of a document whose streams are all to be written anew, those that nobody
//! here can read:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_page(200.0, 100.0, |page| page.fill_rect(20.0, 20.0, 60.0, 40.0, 0.5));
//! # let mut editor = tinker_pdf::Document::open(builder.finish())?.editor();
//! # let mut dict = tinker_pdf::Dict::new();
//! # let filter = tinker_pdf::Object::Name(editor.intern(b"OwnDecode"));
//! # dict.insert(editor.intern(b"Filter"), filter);
//! # let seal = editor.allocate();
//! # editor.put_stream(seal, tinker_pdf::StreamData { dict, data: b"sealed".to_vec() });
//! # editor.set_entry("/Root/Seal", tinker_pdf::Object::Ref(seal))?;
//! use tinker_pdf::write::{save, FilterReport, KeptStream, KeptStreamReason, SaveOptions};
//!
//! // It holds a stream that a program made with a filter of its own.
//! let mut options = SaveOptions::default();
//! options.write.undo_filters = true;
//! let report: FilterReport = save(&mut editor, &options).filters.ok_or("it was asked for")?;
//! let unknown = |one: &&KeptStream| matches!(one.reason, KeptStreamReason::UnknownFilter { .. });
//! assert_eq!(report.kept.iter().filter(unknown).count(), 1);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::sync::Arc;

use tinker_pdf_cos::{
    limits, ArchivalProfile, Coder, DocumentEditor, EncryptionWeakness, FullOpen, WriteMode,
    WriteOptions,
};

use crate::archival::Claim;
pub use crate::archival::NotArchival;
pub use crate::embed::{
    EmbedReport, EmbedWarning, EmbeddedFont, EmbeddedFormat, FontEmbedding, LeftFont, LeftReason,
};
pub use crate::external::{
    ExternalFile, ExternalFiles, ExternalRefusal, ExternalReport, ExternalStreams,
    InternalisedStream, LeftExternal,
};
pub use crate::kept::{FilterReport, KeptStream, KeptStreamReason};
pub use crate::minify::{ContentReport, MinifiedStream};
/// Why an editor does not take a stream in that is in a file of its own
/// ([`DocumentEditor::internalise_stream`]).
pub use tinker_pdf_cos::InternaliseError;

pub use crate::recode::{
    BilevelCodec, ContinuousCodec, ImageCoding, ImagePolicy, ImageRecoding, ImageReport,
    JpegHuffman, JpegPreset, JpegProcess, JpegTables, MeasuredAt, Recoded, Resampling,
    UntouchedImage, UntouchedImageReason,
};
use crate::stats::{self, Stats};
use crate::subset::{self, Standard14Report, SubsetReport};
use crate::Parallelism;

/// What a save does to the document's embedded font programs.
///
/// Deliberately not a `bool`. The two answers are not "on" and "off" — one of
/// them removes glyph outlines from the file and the other does not — and a
/// stray `!` in front of a `bool` is not a thing that should be able to put
/// somebody's redacted text back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontPolicy {
    /// Cut every embedded program down to the glyphs the document still
    /// draws, immediately before serialising. **The default**, because the
    /// caller who needed it was the caller who forgot.
    ///
    /// It is [`crate::subset::apply`], with everything that module documents:
    /// pages, form XObjects at any depth and every state of every `/AP` count
    /// as uses; a program that cannot be bounded is written through whole and
    /// named in the report (ruling 10); and no glyph identifier moves, so the
    /// document's encoding is correct afterwards because it is unchanged.
    #[default]
    Subset,
    /// Write every embedded program through exactly as it arrived.
    ///
    /// The right answer when the document is going to be edited again — the
    /// glyphs a later edit adds are glyphs a subset taken now does not have —
    /// and when the caller has already subsetted and does not want the walk
    /// run twice.
    Keep,
}

/// What the font pass does with the Type 1 programs it cuts
/// (`docs/design/subsetting.md`, *When a save converts*).
///
/// Opt-in, because a save that rewrote every Type 1 program's format would
/// change what other readers are handed without being asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Type1Programs {
    /// A Type 1 program stays one, cut as [`SaveOptions::fonts`] says.
    /// **The default.**
    #[default]
    Keep,
    /// Each Type 1 program the font pass cuts is rewritten as a CFF —
    /// `/FontFile3 /Subtype /Type1C`, `/Length1` to `/Length3` dropped — by
    /// [`tinker_pdf_font::type1_to_cff`], and cut by the CFF subsetter, where
    /// every code the pages show through its fonts reaches the glyph it drew
    /// through a CFF program's route as well. One that cannot be converted so
    /// is cut as a Type 1 program and named in
    /// [`SubsetReport::unconverted`]; under [`FontPolicy::Keep`] nothing is
    /// converted, since every program is written through as it arrived.
    Convert,
}

/// What a save does with the programs embedded under the names of the fourteen
/// standard fonts (`docs/design/optimisation.md`, *A standard font's program*).
///
/// Opt-in, and in no [`Preset`]: what a page looks like is then its reader's to
/// say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Standard14Programs {
    /// They stay, cut as [`SaveOptions::fonts`] says. **The default.**
    #[default]
    Keep,
    /// One goes, and each of its fonts is a reference to the standard font, where
    /// nothing but the shapes of its glyphs goes with it: every code that a page
    /// shows through it draws a glyph that has a name, that the standard font
    /// has, and that is as wide there as the font and the program say; and the
    /// document claims no conformance that has it embed its fonts.
    Drop,
}

/// What a save does with the content of the document's pages
/// (`docs/design/optimisation.md`, *Content*).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum ContentPolicy {
    /// Every stream of content is written through as it is. **The default.**
    #[default]
    Keep,
    /// Each stream of content that a page reaches is written in fewer bytes, where the
    /// file then has fewer of it, and a page draws and reads what it did, to the last
    /// bit: the content of the pages themselves, forms, the groups of soft masks, the
    /// cells of tiling patterns, the procedures of Type 3 glyphs and the appearances of
    /// annotations.
    ///
    /// What is written goes by the operators that take the fewest bytes for it, so that
    /// text one operator showed may be shown with its neighbours by one, and what
    /// follows the operators themselves finds others ([`crate::page_objects`],
    /// [`crate::ModelOptions::unmerged_spans`]).
    Minify,
    /// [`ContentPolicy::Minify`], and coordinates with fewer decimals besides: the points
    /// of paths, where lines of text begin and what adjusts the places of glyphs, each
    /// with as few as leave it within this many points on the page of where it was, the
    /// corners of the pen that strokes a path among them. A hundredth is a hundredth of a
    /// pixel at 72 dots an inch, and a twelfth of one at 600.
    ///
    /// Nothing else is rounded: not a matrix, a size, a spacing or a width, by which what
    /// follows is scaled, nor a path that is dashed. A stream that several places draw is
    /// held to the largest it is drawn at, and one whose size on the page is not known —
    /// the cell of a pattern, an appearance, and what those may draw — keeps its numbers
    /// ([`MinifiedStream::is_rounded`]).
    ///
    /// What is no positive number is no distance, and rounds nothing.
    MinifyWithin(f64),
}

/// Options for [`save`].
///
/// [`WriteOptions`] verbatim, plus the two decisions it cannot make (see this
/// module's documentation), and whether to count what the save does.
#[derive(Clone, Debug, Default)]
pub struct SaveOptions {
    /// How the bytes are laid out: mode, version, linearization, object
    /// streams, compression, encryption and garbage collection.
    pub write: WriteOptions,
    /// What happens to the streams whose bytes are in other files (7.3.8.2),
    /// before anything else does. [`ExternalStreams::Keep`] — the default —
    /// leaves each in its file; [`ExternalStreams::Internalise`] names the host
    /// that is asked for the files, and writes each stream with its bytes.
    pub external: ExternalStreams,
    /// What happens to the content of the pages, before everything below, which
    /// reads it. [`ContentPolicy::Keep`] — the default — leaves every stream of it
    /// as the file stored it.
    pub content: ContentPolicy,
    /// What happens to the embedded font programs before any of that.
    pub fonts: FontPolicy,
    /// Whether the font pass rewrites the Type 1 programs it cuts as CFF.
    /// [`Type1Programs::Keep`] — the default — keeps every Type 1 program a
    /// Type 1 program.
    pub type1: Type1Programs,
    /// Whether the font pass makes one program of those whose fonts go by one
    /// name but for the subset tag, where none that a page shows is drawn
    /// otherwise by it: what several documents cut from one face and then merged
    /// hold. A Type 1 program becomes a CFF for it, whatever
    /// [`SaveOptions::type1`] says of one that stands alone. Off by default, and
    /// nothing under [`FontPolicy::Keep`].
    pub unify_fonts: bool,
    /// Whether the programs embedded under the names of the fourteen standard
    /// fonts go, before the font pass and whatever [`SaveOptions::fonts`] says.
    /// [`Standard14Programs::Keep`] — the default — keeps them.
    pub standard_14: Standard14Programs,
    /// What happens to the image XObjects, before the fonts. [`ImagePolicy::Keep`]
    /// — the default — leaves every image stream as the file stored it.
    pub images: ImagePolicy,
    /// What happens to the fonts the pages draw and the document embeds no
    /// program for, after the images and before the font pass.
    /// [`FontEmbedding::Leave`] — the default — embeds nothing;
    /// [`FontEmbedding::Embed`] names the provider whose faces are embedded,
    /// each cut to the glyphs drawn (`docs/design/font-embedding.md`).
    pub embed: FontEmbedding,
    /// Whether the faces [`SaveOptions::embed`] embeds are written as a
    /// document opened with metric matching draws them
    /// ([`crate::OpenOptions::with_metric_matching`],
    /// `docs/design/metric-substitution.md`, "An embedding of a fitted
    /// face"): on, each drawn glyph a transform reaches is written into the
    /// program as the transforms leave it — a `glyf` point at the nearest
    /// font unit, a CFF operand at 16.16 — its advance the width the document
    /// states, so the rewritten document draws as the document drew. Off by
    /// default, as the document's switch is, and a save from a document drawn
    /// metric-matched asks for it as the document was opened.
    pub metric_matching: bool,
    /// Count what the save does and hand it back as [`Saved::stats`]: the
    /// streams the content pass reads, the image and font passes' walks of the
    /// page tree, the images the image pass decodes, the font dictionaries and
    /// forms' scopes the font pass reads, and every stream the passes and the
    /// serializer decode. On an editor [`DocumentEditor::count_work`] asked to
    /// count, the count is everything counted over the editor since, this save
    /// included.
    ///
    /// Off by default. A counted save writes the same bytes and reports the
    /// same passes as an uncounted one.
    pub stats: bool,
    /// The threads the save may spend. [`Parallelism::Serial`] by default.
    ///
    /// Spent on the font pass's walk of the pages: with `Threads(n)` each
    /// page and its annotation appearances are walked on a thread of the
    /// engine's own pool, and what they show is folded in page order, so the
    /// programs cut, the [`SubsetReport`] and every saved byte are the serial
    /// save's; and on the decode of each JPEG 2000 image the image pass
    /// recodes. A counted save then counts where each page was walked
    /// ([`crate::Stats::pool_items_on_workers`]); a save asked for no threads
    /// walks on the calling thread and counts no part. Handed to the writer
    /// too, in place of [`WriteOptions::parallelism`], which then compresses
    /// the streams it writes on the same threads; with `Serial` here the
    /// writer's own setting stands.
    pub parallelism: Parallelism,
}

/// What a document is made ready for: a bundle of [`SaveOptions`] with a name
/// (`docs/design/optimisation.md`).
///
/// Each is a rewrite that compresses what is not, drops what nothing reaches,
/// writes streams that are the same once and content in fewer bytes
/// ([`ContentPolicy::Minify`]). **None loses anything but
/// resolution**: no image is coded with a loss, one that keeps its samples has
/// the ones it had, and one that is brought down shows, at every place it is
/// drawn, something between the least and the greatest that the document
/// showed no further off than three samples at the resolution it is left at.
///
/// ```
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
/// # let picture = std::fs::read(path)?;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_image(b"Im", &tinker_pdf::PictureFile::read(&picture)?.picture(0)?.image());
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 12.0, 8.0));
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// # let before = document.cos().bytes().len();
/// use tinker_pdf::write::{save, Preset};
///
/// // The preset's options, and one more: every object where a reader of a
/// // slow connection wants it.
/// let mut options = Preset::Ebook.options();
/// options.write.linearize = true;
/// let saved = save(&mut document.editor(), &options);
/// assert!(saved.bytes.len() < before);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Preset {
    /// For a display. An image of more than 144 samples an inch is left at 96,
    /// so what it shows moves by a thirty-second of an inch at the most.
    Screen,
    /// For a page held in the hand. One of more than 225 is left at 150, for
    /// a fiftieth of an inch.
    Ebook,
    /// For a printer. One of more than 450 is left at 300, for a hundredth of
    /// an inch; and nothing is written that a reader older than PDF 1.5 cannot
    /// take: no object streams, and a fax coding of images of one bit.
    Print,
    /// For a press: every image and every font program is left in the bytes it
    /// is in, since both may be what was proofed.
    Prepress,
}

impl Preset {
    /// Every preset, the lowest resolution first.
    pub const ALL: [Preset; 4] = [
        Preset::Screen,
        Preset::Ebook,
        Preset::Print,
        Preset::Prepress,
    ];

    /// The name a command line or a settings file spells it by.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Preset::Screen => "screen",
            Preset::Ebook => "ebook",
            Preset::Print => "print",
            Preset::Prepress => "prepress",
        }
    }

    /// The preset of that name.
    #[must_use]
    pub fn named(name: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|preset| preset.name() == name)
    }

    /// The options it stands for.
    #[must_use]
    pub fn options(self) -> SaveOptions {
        // An image drawn at several sizes is measured where it is largest, so
        // that no place it is drawn at is left with less than the preset says.
        let left_at = |ppi: f64, threshold: f64, bilevel| {
            ImagePolicy::Recode(
                ImageRecoding::new(ContinuousCodec::Flate, bilevel)
                    .with_max_ppi(ppi)
                    .with_threshold_ppi(threshold)
                    .with_measured_at(MeasuredAt::Largest)
                    .with_resampling(Resampling::Average),
            )
        };
        let (images, object_streams) = match self {
            Preset::Screen => (left_at(96.0, 144.0, BilevelCodec::Jbig2Symbols), true),
            Preset::Ebook => (left_at(150.0, 225.0, BilevelCodec::Jbig2Symbols), true),
            Preset::Print => (left_at(300.0, 450.0, BilevelCodec::CcittG4), false),
            Preset::Prepress => (ImagePolicy::Keep, false),
        };
        let (fonts, type1, unify_fonts) = match self {
            Preset::Prepress => (FontPolicy::Keep, Type1Programs::Keep, false),
            _ => (FontPolicy::Subset, Type1Programs::Convert, true),
        };
        SaveOptions {
            write: WriteOptions {
                compress: true,
                garbage_collect: true,
                deduplicate_streams: true,
                object_streams,
                ..WriteOptions::default()
            },
            content: ContentPolicy::Minify,
            fonts,
            type1,
            unify_fonts,
            images,
            ..SaveOptions::default()
        }
    }
}

/// What came of [`SaveOptions::content`], reported by [`save`]:
/// [`SubsetOutcome`]'s three values, for the same reasons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContentOutcome {
    /// [`ContentPolicy::Keep`]: the pass did not run.
    Kept,
    /// The pass ran and this was a [`WriteMode::Rewrite`], so the streams the report
    /// says were written anew replaced those there were.
    Minified(ContentReport),
    /// The pass ran and the save **appended** (7.5.6), so every stream is still in the
    /// file's prefix as it was: a reader reads the shorter ones, and the file is
    /// larger, not smaller.
    MinifiedButTheOriginalsRemain(ContentReport),
}

impl ContentOutcome {
    /// The report, when the pass ran.
    #[must_use]
    pub fn report(&self) -> Option<&ContentReport> {
        match self {
            ContentOutcome::Kept => None,
            ContentOutcome::Minified(report)
            | ContentOutcome::MinifiedButTheOriginalsRemain(report) => Some(report),
        }
    }
}

/// What the image pass did, reported by [`save`]: [`SubsetOutcome`]'s three
/// values, for the same reasons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageOutcome {
    /// [`ImagePolicy::Keep`]: the pass did not run.
    Kept,
    /// The pass ran and this was a [`WriteMode::Rewrite`], so the recoded
    /// streams replaced the originals.
    Recoded(ImageReport),
    /// The pass ran and the save **appended** (7.5.6), so every original
    /// image stream is still in the file's prefix: a reader draws the recoded
    /// ones, and the file is larger, not smaller.
    RecodedButTheOriginalsRemain(ImageReport),
}

impl ImageOutcome {
    /// The report, when the pass ran.
    #[must_use]
    pub fn report(&self) -> Option<&ImageReport> {
        match self {
            ImageOutcome::Kept => None,
            ImageOutcome::Recoded(report) | ImageOutcome::RecodedButTheOriginalsRemain(report) => {
                Some(report)
            }
        }
    }
}

/// What the font pass did, reported by [`save`].
///
/// Three values rather than an `Option<SubsetReport>`, because the third one
/// is a different fact from the second and an `Option` has nowhere to put it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubsetOutcome {
    /// [`FontPolicy::Keep`]: nothing was asked for, so nothing was done and
    /// there is nothing to report.
    Kept,
    /// The pass ran and this was a [`WriteMode::Rewrite`], so nothing of an
    /// old program survives except what the report says was left whole.
    ///
    /// Not the same as "the disclosure is gone": the report's `untouched` is
    /// the list of programs that went through entire, and it is frequently
    /// non-empty for good reasons. [`SubsetOutcome::removed`] is the question
    /// with that folded in.
    Cut(SubsetReport),
    /// The programs were cut down, and the save **appended** rather than
    /// rewrote, so every original program is still in the file's prefix
    /// (7.5.6).
    ///
    /// The smaller programs are what a reader resolves, so the document
    /// *renders* from the subsets — but nothing has been removed from the
    /// bytes, and a document that must not disclose is not finished.
    CutButTheOriginalsRemain(SubsetReport),
}

impl SubsetOutcome {
    /// The report, when a pass ran.
    ///
    /// `None` only for [`SubsetOutcome::Kept`] — never as a stand-in for a
    /// pass that ran and found nothing, which is an empty report and says so.
    #[must_use]
    pub fn report(&self) -> Option<&SubsetReport> {
        match self {
            SubsetOutcome::Kept => None,
            SubsetOutcome::Cut(report) | SubsetOutcome::CutButTheOriginalsRemain(report) => {
                Some(report)
            }
        }
    }

    /// Whether **every** embedded program in this file was cut down to the
    /// glyphs the document still draws.
    ///
    /// The question [`crate::redact`] leaves a caller holding, and the reason
    /// it is this question rather than "did the pass run": a pass that ran and
    /// left one program whole leaves that program's every outline in the file,
    /// including the ones a redaction just removed the text of. So a
    /// non-empty [`SubsetReport::untouched`] is `false` here, whatever the
    /// reason in it — a form field's `/DA` that may draw any character, a
    /// program this build cannot rebuild, a subset that came out no smaller,
    /// a descriptor no font names. Each of those is a good reason to keep a
    /// program and none of them is a reason to tell a caller the disclosure is
    /// gone. A Type 3 font whose procedures went through whole
    /// ([`SubsetReport::type3_untouched`]) is `false` for the same reason:
    /// its procedures are its outlines, and can show text besides.
    ///
    /// False for [`SubsetOutcome::Kept`], because nothing was cut, and false
    /// for [`SubsetOutcome::CutButTheOriginalsRemain`], because the originals
    /// are still there.
    ///
    /// `false` is not a failure and is frequently the only correct answer —
    /// it is an instruction to read [`SubsetOutcome::report`], which names
    /// every program still whole and why (ruling 10). Over the fetched
    /// corpora it is the answer for most documents: 4 950 of 10 832 programs
    /// went through whole, and 3 406 of those because a rebuild came out no
    /// smaller than the producer's own subset.
    #[must_use]
    pub fn removed(&self) -> bool {
        matches!(
            self,
            SubsetOutcome::Cut(report)
                if report.untouched.is_empty() && report.type3_untouched.is_empty()
        )
    }
}

/// What came of [`SaveOptions::standard_14`], reported by [`save`]:
/// [`SubsetOutcome`]'s three values, for the same reasons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standard14Outcome {
    /// [`Standard14Programs::Keep`]: the pass did not run.
    Kept,
    /// The pass ran and this was a [`WriteMode::Rewrite`], so the programs the
    /// report says went are not in the file.
    Dropped(Standard14Report),
    /// The pass ran and the save **appended** (7.5.6), so every program is still
    /// in the file's prefix, though no font names those that went.
    DroppedButTheOriginalsRemain(Standard14Report),
}

impl Standard14Outcome {
    /// The report, when the pass ran.
    #[must_use]
    pub fn report(&self) -> Option<&Standard14Report> {
        match self {
            Standard14Outcome::Kept => None,
            Standard14Outcome::Dropped(report)
            | Standard14Outcome::DroppedButTheOriginalsRemain(report) => Some(report),
        }
    }
}

/// A saved document, and what happened to its fonts on the way out.
///
/// `#[must_use]`: the bytes are half of it. Dropping this on the floor is
/// dropping the answer to "is the disclosure out of the file", which is the
/// question this whole module exists for.
#[derive(Clone, Debug, PartialEq)]
#[must_use]
pub struct Saved {
    /// The file.
    pub bytes: Vec<u8>,
    /// What [`SaveOptions::external`] asked for, and what came of it: `None`
    /// for [`ExternalStreams::Keep`], which runs nothing, and otherwise every
    /// stream whose bytes were in another file, taken in or left there, with its
    /// reason — an empty report where there was none.
    pub external: Option<ExternalReport>,
    /// What [`SaveOptions::content`] asked for, and what came of it.
    pub content: ContentOutcome,
    /// What [`SaveOptions::fonts`] asked for, and what came of it.
    pub fonts: SubsetOutcome,
    /// What [`SaveOptions::standard_14`] asked for, and what came of it. A
    /// program that went is in no list of [`Saved::fonts`].
    pub standard_14: Standard14Outcome,
    /// What [`SaveOptions::images`] asked for, and what came of it.
    pub images: ImageOutcome,
    /// What [`SaveOptions::embed`] asked for, and what came of it: `None`
    /// for [`FontEmbedding::Leave`], which runs nothing, and otherwise every
    /// font the pages draw that embeds no program, embedded or left, with its
    /// reason — an empty report where there was none.
    pub embedded: Option<EmbedReport>,
    /// What [`WriteOptions::undo_filters`] asked for, and what came of it:
    /// `None` for a save that was to undo none, and otherwise every stream of
    /// the file that has a filter which was to go, with its reason — an empty
    /// report where there is none. None of them fails the save: a stream that
    /// would not decode is written with the bytes, the filters and the
    /// parameters it came with.
    ///
    /// In a save that compresses as well, neither an image's codec was to go
    /// nor what is shorter than the stream is coded any other way, and neither
    /// is named.
    pub filters: Option<FilterReport>,
    /// What is weak about the encryption the file was written with, the worst
    /// first: empty where it has none and where it has revision 6, which is
    /// what [`WriteOptions::encryption`] writes, and never empty where
    /// [`WriteOptions::legacy_encryption`] wrote it.
    ///
    /// An incremental update is sealed as the file it is of was, whatever the
    /// options say, so nothing is said of one here:
    /// [`crate::Document::encryption`] says what that file has.
    pub encryption_weaknesses: Vec<EncryptionWeakness>,
    /// What [`SaveOptions::stats`] asked to be counted: `None` unless it
    /// asked.
    pub stats: Option<Stats>,
}

/// Saves a document, subsetting its embedded fonts unless asked not to.
///
/// This is the facade's save door and the only place the font policy can be
/// named. [`DocumentEditor::save`] is still there, still correct and still
/// what this calls — it writes the bytes, and it does not subset, and it does
/// not pretend to.
///
/// ```
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let program = std::fs::read(path)?;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_embedded_font(b"F1", b"TwoColours-Regular", &program);
/// # builder.add_page(200.0, 100.0, |page| page.text(b"F1", 24.0, 20.0, 40.0, "AA"));
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::write::{save, SaveOptions};
///
/// let mut editor = document.editor();
/// // ... edits, a redaction, whatever ...
/// let saved = save(&mut editor, &SaveOptions::default());
/// if !saved.fonts.removed() {
///     // Not a failure: some program went through whole, and the report says
///     // which and why (ruling 10). For a document that must not disclose,
///     // this is the list to read.
///     let whole = saved.fonts.report().into_iter().flat_map(|report| &report.untouched);
///     let whole: Vec<String> = whole.map(|one| one.to_string()).collect();
///     assert_eq!(whole.len(), 1);
/// }
/// # assert!(!saved.fonts.removed());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// **Order.** The pass runs after every edit and before the serializer,
/// which is the only order that is right: it reads the content streams as the
/// editor now has them, so a redaction applied first is a redaction it sees,
/// and the glyphs that redaction removed are glyphs it drops. Run the other
/// way round it would keep exactly what the redaction was for.
pub fn save(editor: &mut DocumentEditor, options: &SaveOptions) -> Saved {
    let _entry = editor.enter("write::save");
    save_claiming(editor, options, None)
}

/// Saves the document as one of ISO 19005's (PDF/A), of the part and the level that `profile`
/// states, or says why it is none.
///
/// The file says so of itself as one that [`DocumentBuilder::archival`] writes: with the
/// profile's output intent, its metadata and its language. It is a rewrite, by `options` but for
/// what the part has another word on: it is of the part's version, or of the later one that the
/// document says it is of; under part 1 it has no object streams; its streams are coded with
/// Flate, and one that came behind LZW or Brotli is too; and a JPEG 2000 image that the part
/// does not have as its file is written as its samples. Each is what the builder writes. What the
/// document does not lead to is left out.
///
/// What the document says of itself stays: every property of its metadata but the claim and
/// what the information dictionary states another value for, and an output intent for another
/// purpose, PDF/X's for one, that is for the same device.
///
/// A document this returns is one that [`Document::validate_pdfa`] went through to its end, however
/// many pages it has, and finds nothing against. That is this build's reading of the standard, and
/// [`PDFA_STAGED`] is what it does not read.
///
/// # Errors
///
/// Every reason the document is none, with the clause of each ([`NotArchival`]): what
/// [`DocumentBuilder`] refuses at a call, found in a document that no such call has made, and
/// whatever else the validator finds in the file that was to be written. And what of the file the
/// validator did not get to ([`NotArchival::unreached`]), for a claim is one of the whole. The
/// editor is as it was then, whatever the passes of the save did to the document.
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tinker_pdf::write::{save_archival, SaveOptions};
/// use tinker_pdf::{ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, DeviceSpace};
///
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 50.0, "of no archive");
/// # });
/// let document = tinker_pdf::Document::open(builder.finish())?;
/// let profile = ArchivalProfile {
///     part: ArchivalPart::Two,
///     level: Some(ArchivalLevel::B),
///     destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
///     destination_space: DeviceSpace::Rgb,
///     output_condition: "sRGB IEC 61966-2-1".to_string(),
///     language: None,
/// };
/// // Its text is in a font that is not in the file (6.3.4).
/// let refused = save_archival(&mut document.editor(), &SaveOptions::default(), &profile);
/// let refused = refused.err().ok_or("it was written")?;
/// let resource = b"F1".to_vec();
/// assert_eq!(refused.refusals, [ArchivalRefusal::UnembeddedFont { resource }]);
/// # Ok(())
/// # }
/// ```
///
/// [`Document::validate_pdfa`]: crate::Document::validate_pdfa
/// [`DocumentBuilder`]: crate::DocumentBuilder
/// [`DocumentBuilder::archival`]: crate::DocumentBuilder::archival
/// [`PDFA_STAGED`]: crate::PDFA_STAGED
pub fn save_archival(
    editor: &mut DocumentEditor,
    options: &SaveOptions,
    profile: &ArchivalProfile,
) -> Result<Saved, NotArchival> {
    let _entry = editor.enter("write::save_archival");
    crate::archival::save(editor, options, profile)
}

/// [`save`], of a file that says it is of a profile where `claim` is one.
pub(crate) fn save_claiming(
    editor: &mut DocumentEditor,
    options: &SaveOptions,
    claim: Option<&Claim<'_>>,
) -> Saved {
    // The editor's tally when it is counting, so that a merge's save reports
    // what was counted over the editor since `count_work`; the save's own
    // when it is not and the caller asked. Either way both passes and the
    // serializer count.
    let work = editor
        .work()
        .cloned()
        .or_else(|| stats::tally(options.stats));
    // What is in other files before anything is read of a stream. A rewrite
    // that collects no garbage writes the streams nothing reaches too.
    let external = match &options.external {
        ExternalStreams::Keep => None,
        ExternalStreams::Internalise(files) => {
            let reached =
                options.write.garbage_collect || options.write.mode == WriteMode::Incremental;
            Some(crate::external::apply(editor, files, reached))
        }
    };
    // Content before what reads it: no pass after this one writes any.
    let minify = |editor: &mut DocumentEditor, within: Option<f64>| {
        let report = crate::minify::apply(editor, within, &options.write, work.as_ref());
        match options.write.mode {
            WriteMode::Rewrite => ContentOutcome::Minified(report),
            WriteMode::Incremental => ContentOutcome::MinifiedButTheOriginalsRemain(report),
        }
    };
    let content = match options.content {
        ContentPolicy::Keep => ContentOutcome::Kept,
        ContentPolicy::Minify => minify(editor, None),
        ContentPolicy::MinifyWithin(distance) => minify(editor, Some(distance)),
    };
    // Then the images: the font pass reads content streams, and nothing this
    // pass writes is one, so the order is free — and this way a later reader
    // of this function meets the passes in the order `SaveOptions` lists
    // them after `write`.
    let images = match &options.images {
        ImagePolicy::Keep => ImageOutcome::Kept,
        ImagePolicy::Recode(recoding) => {
            let report = crate::recode::apply(
                editor,
                recoding,
                options.write.effort,
                work.as_ref(),
                options.parallelism,
            );
            match options.write.mode {
                WriteMode::Rewrite => ImageOutcome::Recoded(report),
                WriteMode::Incremental => ImageOutcome::RecodedButTheOriginalsRemain(report),
            }
        }
    };
    // The images' codecs, where the writer is to undo every filter and has no
    // reader of images: last of what an image is put through.
    let WriteOptions {
        undo_filters,
        compress,
        roles,
        ..
    } = options.write;
    let undone = match undo_filters && !compress && roles.images {
        true => crate::recode::undo(
            editor,
            &options.write,
            limits::MAX_UNDONE_BYTES,
            work.as_ref(),
            options.parallelism,
        ),
        false => crate::recode::UndoneImages::default(),
    };
    if let Some(claim) = claim {
        let effort = options.write.effort;
        let parallelism = options.parallelism;
        crate::recode::as_archived(editor, claim.profile, effort, work.as_ref(), parallelism);
    }
    // Missing fonts next, so the font pass's walk sees what this wrote: the
    // programs it hands back are cut already, and the font pass passes over
    // them whatever `options.fonts` says of the document's own.
    let (embedded, written) = match &options.embed {
        FontEmbedding::Leave => (None, BTreeSet::new()),
        FontEmbedding::Embed(provider) => {
            let (report, written) = crate::embed::apply(
                editor,
                provider,
                options.metric_matching,
                work.as_ref(),
                options.parallelism,
            );
            (Some(report), written)
        }
    };
    // The standard fonts' programs before the font pass, which would cut what
    // is not to stay.
    let standard_14 = match options.standard_14 {
        Standard14Programs::Keep => Standard14Outcome::Kept,
        Standard14Programs::Drop => {
            let is_embedding = matches!(options.embed, FontEmbedding::Embed(_));
            let report = subset::standard_14::apply(
                editor,
                is_embedding,
                work.as_ref(),
                options.parallelism,
            );
            match options.write.mode {
                WriteMode::Rewrite => Standard14Outcome::Dropped(report),
                WriteMode::Incremental => Standard14Outcome::DroppedButTheOriginalsRemain(report),
            }
        }
    };
    let fonts = match options.fonts {
        FontPolicy::Keep => SubsetOutcome::Kept,
        FontPolicy::Subset => {
            let report = subset::apply_counting(
                editor,
                work.as_ref(),
                options.parallelism,
                &written,
                subset::Asked {
                    convert: options.type1 == Type1Programs::Convert,
                    unify: options.unify_fonts,
                    coder: Coder::of(&options.write).filter(|_| roles.fonts),
                },
            );
            match options.write.mode {
                WriteMode::Rewrite => SubsetOutcome::Cut(report),
                // 7.5.6: the original bytes are the output's prefix, the
                // original programs with them. So the cut happened and the
                // uncut programs are still in the file, which is the one
                // case `Cut` would be a lie about — a caller who redacted
                // and then appended would be told the outlines were gone
                // while they sit in the prefix.
                WriteMode::Incremental => SubsetOutcome::CutButTheOriginalsRemain(report),
            }
        }
    };
    // The save's threads are handed to the writer, which compresses the
    // streams it writes on them, where the save asks for any; otherwise the
    // writer's own `WriteOptions::parallelism` stands.
    let mut write = options.write.clone();
    if matches!(options.parallelism, Parallelism::Threads(threads) if threads > 0) {
        write.parallelism = options.parallelism;
    }
    let (bytes, kept) = match claim {
        Some(claim) => {
            let claim = (claim.profile, claim.packet);
            editor.save_claiming(&write, claim, work.as_deref(), undone.added)
        }
        None => editor.save_undone(&write, work.as_deref(), undone.added),
    };
    let filters = undo_filters.then(|| FilterReport::of(editor, kept, undone.kept));
    Saved {
        bytes,
        external,
        content,
        fonts,
        standard_14,
        images,
        embedded,
        filters,
        encryption_weaknesses: match &write.legacy_encryption {
            Some(legacy) if write.mode == WriteMode::Rewrite => legacy.cipher().weaknesses(),
            _ => Vec::new(),
        },
        stats: work.filter(|_| options.stats).map(|work| work.stats()),
    }
}

/// Writes what [`save`] would write of the document as it stands, and leaves the editor as
/// it was: for saving in the middle of a session.
///
/// The passes of a save change the document they save, which an editor that goes on is left
/// with: a font cut down to what the pages draw now has nothing for what is written next.
/// This takes back what they did, so that what is edited after it, and what is undone
/// ([`DocumentEditor::undo`]), is the document that was edited, and it is no entry of the
/// journal. The bytes are those [`save`] returns.
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tinker_pdf::write::{self, SaveOptions};
///
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// let document = tinker_pdf::Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// editor.keep_journal();
/// editor.rotate_page(0, 90);
/// let halfway = write::snapshot(&mut editor, &SaveOptions::default());
/// editor.rotate_page(0, 180);
/// let whole = write::save(&mut editor, &SaveOptions::default());
/// assert!(halfway.bytes != whole.bytes);
///
/// // The way back is still the whole of it.
/// while editor.undo().is_some() {}
/// assert_eq!(editor.journal().map(|journal| journal.undone.len()), Some(2));
/// # Ok(())
/// # }
/// ```
pub fn snapshot(editor: &mut DocumentEditor, options: &SaveOptions) -> Saved {
    let taken_back: Result<Infallible, Box<Saved>> =
        editor.transaction(|editor| Err(Box::new(save(editor, options))));
    match taken_back {
        Ok(never) => match never {},
        Err(saved) => *saved,
    }
}

/// Options for [`append`].
///
/// The two [`WriteOptions`] fields that an edit asks for which is shown as it
/// is made, and whether to count the reopen. An update that is to be written by
/// the others that one reads — its effort, its filters undone, as text — is
/// [`DocumentEditor::save_update`]'s. The rest do not apply to an update: its
/// layout, version, containers and encryption are the document's, and it
/// collects and merges nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppendOptions {
    /// Compress the streams the update carries that the caller has not
    /// already encoded, as [`WriteOptions::compress`] does. Off by default.
    pub compress: bool,
    /// The threads the writer may spend compressing them, as
    /// [`WriteOptions::parallelism`] spends them: every byte is the serial
    /// writer's. [`Parallelism::Serial`] by default.
    pub parallelism: Parallelism,
    /// Count what the reopen reads and hand it back as [`Appended::stats`]:
    /// the section's tokens, its cross-reference rows and the objects it
    /// parses, and all a full open reads when the reopen opens whole. On an
    /// editor [`DocumentEditor::count_work`] asked to count, the count is
    /// everything counted over the editor since, this reopen included.
    ///
    /// Off by default. A counted append writes the same bytes and reopens the
    /// same document as an uncounted one.
    pub stats: bool,
}

/// An editor's edits written as an incremental update, and the document
/// reopened over it, by [`append`].
///
/// `#[must_use]`: the update is bytes a caller has to append to the file it
/// holds, and the document is what those two make.
#[derive(Clone)]
#[must_use]
pub struct Appended {
    /// The update section: the bytes an incremental save appends to the
    /// document's own, its offsets counted from the document's start, so the
    /// document's bytes followed by these are the save
    /// [`DocumentEditor::save`] writes under [`WriteMode::Incremental`], byte
    /// for byte. Shared with [`Appended::document`], which reads them where
    /// they are.
    pub update: Arc<[u8]>,
    /// The document's bytes followed by [`Appended::update`], as
    /// [`Document::open`] reads the two joined: the same objects, pages,
    /// pixels and text, and the warnings the document had and then the
    /// update's own. It carries the font provider and the archive report the
    /// document had, and the security it was authenticated with; and, where
    /// the document keeps a cache ([`Document::cache_limits`]), a cache of its
    /// own under the same budget, since what the document's kept was drawn
    /// from the objects before the edit.
    ///
    /// [`Document::open`]: crate::Document::open
    /// [`Document::cache_limits`]: crate::Document::cache_limits
    pub document: crate::Document,
    /// Why the reopen read the whole document again rather than the update
    /// alone, when it did ([`FullOpen`]); `None` when it read only the
    /// update.
    pub full_open: Option<FullOpen>,
    /// The numbers of the objects the update writes, ascending
    /// ([`DocumentEditor::changed_numbers`]): what the reopen parses afresh.
    pub changed: Vec<u32>,
    /// What [`AppendOptions::stats`] asked to be counted: `None` unless it
    /// asked.
    pub stats: Option<Stats>,
    /// The document the update was written over, whose pages
    /// [`Appended::patch`] compares with the reopened document's.
    base: crate::Document,
}

impl Appended {
    /// Re-renders page `index` of [`Appended::document`] over `previous`, the
    /// bitmap [`crate::Page::render`] gave the same page of the document
    /// before the update under the same `options`, rendering only the
    /// rectangle the update changed (`docs/design/performance.md`, P-17).
    ///
    /// The page is patched when the update changed nothing it draws but its
    /// annotations. The rectangle is each changed, added or removed
    /// annotation's `/Rect`, before the edit and after it, where 12.5.5's fit
    /// and its `/BBox` clip confine what it draws, carried through the
    /// render's page transform, their hull rounded outward and widened by a
    /// pixel; it is rendered through [`crate::RenderOptions::region`] and
    /// written over `previous`, and ruling 5 makes that region the full
    /// render's own pixels. The one decision a region cannot see past its
    /// edge — whether an image joins an image run, ruling 5's named exception
    /// — is reported by the region's render, and the rectangle grows around
    /// it until the render sees it. Afterwards `previous` is the bitmap
    /// [`crate::Page::render`] gives the page after the update, pixels and
    /// warnings: an update that changed no pixel leaves it as it was, and a
    /// page that cannot be patched is rendered whole into it, and
    /// [`Patch::fallback`](crate::Patch::fallback) says why
    /// ([`crate::PatchFallback`]). When `options` asks for counts,
    /// `previous.stats` is what the patch counted — the renders of its
    /// rectangle, or the whole page's — and nothing for a patch that rendered
    /// nothing.
    ///
    /// `previous` must be clean: a bitmap with warnings is rendered over
    /// whole, since a render of a rectangle raises only what that part of the
    /// page raises. The fields of `self` are read as [`append`] made them.
    ///
    /// `None` when the reopened document has no page `index`, and then
    /// `previous` is as it was.
    pub fn patch(
        &self,
        index: u32,
        previous: &mut crate::Bitmap,
        options: &crate::RenderOptions,
    ) -> Option<crate::Patch> {
        crate::patch::patch(
            &self.base,
            &self.document,
            &self.changed,
            index,
            previous,
            options,
        )
    }
}

impl core::fmt::Debug for Appended {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The update's bytes are a document's, which is not what a caller
        // printing this wants to read; their length is.
        f.debug_struct("Appended")
            .field("update", &self.update.len())
            .field("document", &self.document)
            .field("full_open", &self.full_open)
            .field("changed", &self.changed)
            .field("stats", &self.stats)
            .finish()
    }
}

/// Why [`append`] handed back no [`Appended`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AppendError {
    /// The editor edits another document than the one handed in: an
    /// update's offsets count from its own document's start, and its trailer
    /// chains to that document's last section, so read after another
    /// document's bytes it names nothing that is there. "The same" is the
    /// same object layer — [`Document::editor`], or a [`DocumentEditor`] over
    /// [`Document::cos`]'s own handle — and not equal bytes opened again.
    ///
    /// [`Document::editor`]: crate::Document::editor
    /// [`Document::cos`]: crate::Document::cos
    ///
    /// Remedy: hand in the document that the editor was made of
    /// (`Document::editor`).
    NotThisDocument,
    /// The document and its update did not reopen: only a reopen that opens
    /// the whole document again can fail, as [`crate::Document::open`] fails,
    /// and a streamed document whose bytes cannot all be fetched for it is
    /// [`crate::OpenError::SourceUnavailable`], naming the range.
    Reopen(crate::OpenError),
}

impl core::fmt::Display for AppendError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            AppendError::NotThisDocument => {
                f.write_str("the editor edits another document than the one handed in")
            }
            AppendError::Reopen(why) => write!(f, "the update did not reopen: {why}"),
        }
    }
}

impl std::error::Error for AppendError {}

/// Writes an editor's edits as an incremental update and reopens the
/// document over it (`docs/design/performance.md`, P-17).
///
/// `editor` must edit `document` itself ([`AppendError::NotThisDocument`]).
/// The update is [`DocumentEditor::save_update`]'s section: what
/// [`DocumentEditor::save`] appends under [`WriteMode::Incremental`], written
/// from the document's length and its last byte, so none of its bytes is
/// copied; on an encrypted document it is sealed with the document's own key
/// (7.6.2), and [`DocumentEditor::check_save`] under that mode is the question
/// of whether it writes anything in the clear. The document is then reopened
/// over the section ([`CosDocument::reopen`](crate::CosDocument::reopen)),
/// which reads the section's `startxref`, its cross-reference data and trailer
/// and the header of each object it places, and keeps the document's entries,
/// parsed objects, object streams and security for every number the section
/// leaves alone. A document the reopen cannot keep that way — linearized and
/// opened from its head, streamed, repaired, shifted, or reopened too deep —
/// or an update that does not chain to it is read whole with the section, and
/// [`Appended::full_open`] says why.
///
/// The update and the document it makes are handed back together with the
/// numbers the update writes and, when [`AppendOptions::stats`] asked, what
/// the reopen read: where it read the section alone, the section's rows and
/// no others, and of whole objects only a cross-reference stream's own, which
/// a classic section has none of. The editor is left as it was; an editor
/// over [`Appended::document`] makes the update that follows this one, and
/// its append reads that update alone in turn.
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
/// #     page.text(b"F1", 12.0, 20.0, 150.0, "Water is 31.20.");
/// # });
/// # let original = builder.finish();
/// # let document = tinker_pdf::Document::open(original.clone())?;
/// use tinker_pdf::write::{append, AppendOptions};
/// use tinker_pdf::Document;
///
/// let mut editor = document.editor();
/// assert!(editor.rotate_page(0, 90));
/// let appended = append(&document, &editor, &AppendOptions::default())?;
/// // The turned page, read without opening the file again.
/// assert_eq!(appended.document.page(0).map(|page| page.rotation()), Some(90));
/// // The file is what it was, with this behind it.
/// let file = [&original[..], &appended.update[..]].concat();
/// assert_eq!(Document::open(file)?.page(0).map(|page| page.rotation()), Some(90));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`AppendError::NotThisDocument`] when `editor` edits another document, and
/// [`AppendError::Reopen`] when a reopen that opens the whole document again
/// fails.
pub fn append(
    document: &crate::Document,
    editor: &DocumentEditor,
    options: &AppendOptions,
) -> Result<Appended, AppendError> {
    if !document.cos().is_edited_as(editor.document()) {
        return Err(AppendError::NotThisDocument);
    }
    // The editor's tally when it is counting, as `save` takes it, and the
    // call's own when it is not and the caller asked.
    let work = editor
        .work()
        .cloned()
        .or_else(|| stats::tally(options.stats));
    // The update and its numbers are asked of one editor, which is without the
    // pages taken out of this one where any were.
    let settled = editor.without_removed_pages();
    let editor = settled.as_ref().unwrap_or(editor);
    let update: Arc<[u8]> = editor
        .save_update(&WriteOptions {
            mode: WriteMode::Incremental,
            compress: options.compress,
            parallelism: options.parallelism,
            ..WriteOptions::default()
        })
        .into();
    let reopened = stats::reopen(&document.inner, Arc::clone(&update), work.as_ref())
        .map_err(|error| AppendError::Reopen(reopen_error(error)))?;
    Ok(Appended {
        update,
        document: document.with_inner(reopened.document),
        full_open: reopened.full_open,
        changed: editor.changed_numbers(),
        stats: work.filter(|_| options.stats).map(|work| work.stats()),
        base: document.clone(),
    })
}

/// The facade's reading of a reopen's refusal, as a streamed open reads one.
fn reopen_error(error: tinker_pdf_cos::OpenError) -> crate::OpenError {
    match error {
        tinker_pdf_cos::OpenError::SourceUnavailable(miss) => {
            crate::OpenError::SourceUnavailable(miss)
        }
        tinker_pdf_cos::OpenError::NoObjects => crate::OpenError::NotAPdf,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;

    use tinker_pdf_cos::CosDocument;

    use crate::subset::tests_support::written_support::authored;
    use crate::subset::tests_support::{
        draws, face, glyph_of, only_program, open, program_named, whole_face_document,
    };
    use crate::subset::{Untouched, UntouchedReason};

    fn editor_over(bytes: Vec<u8>) -> DocumentEditor {
        DocumentEditor::new(Arc::new(CosDocument::open(bytes).expect("it opens")))
    }

    /// The whole vendored face, as the fixture embeds it.
    fn whole_face_bytes() -> usize {
        face().len()
    }

    #[test]
    fn the_default_save_cuts_the_programs_down() {
        let source = whole_face_document(&[(40.0, "Hello")]);
        let mut editor = editor_over(source);
        let saved = save(&mut editor, &SaveOptions::default());
        authored("the whole face, saved by default", &saved.bytes);

        assert!(saved.fonts.removed(), "a rewrite removes them");
        let report = saved.fonts.report().expect("a pass ran");
        assert_eq!(report.subsetted.len(), 1, "the one embedded program");
        assert!(report.bytes_after() < report.bytes_before());

        let out = Arc::new(CosDocument::open(saved.bytes).expect("the output opens"));
        let program = program_named(&out, b"LiberationSerif");
        assert!(
            program.len() < whole_face_bytes(),
            "{} is not smaller than the face's {}",
            program.len(),
            whole_face_bytes()
        );
    }

    #[test]
    fn keeping_is_asked_for_by_name_and_reported_as_kept() {
        let source = whole_face_document(&[(40.0, "Hello")]);
        let mut editor = editor_over(source);
        let saved = save(
            &mut editor,
            &SaveOptions {
                fonts: FontPolicy::Keep,
                ..SaveOptions::default()
            },
        );

        authored("the whole face, kept", &saved.bytes);
        assert_eq!(saved.fonts, SubsetOutcome::Kept);
        assert!(saved.fonts.report().is_none(), "no pass ran, so no report");
        assert!(
            !saved.fonts.removed(),
            "nothing was cut, so nothing was removed"
        );

        let out = Arc::new(CosDocument::open(saved.bytes).expect("the output opens"));
        assert_eq!(
            program_named(&out, b"LiberationSerif").len(),
            whole_face_bytes(),
            "the face goes through whole"
        );
    }

    /// The pin that holds the two doors apart.
    ///
    /// `tinker-pdf-cos` has no font switch and this asserts what that means:
    /// the same editor written through [`DocumentEditor::save`] carries the
    /// whole face, and written through [`save`] does not. If somebody ever
    /// adds a `WriteOptions` field that quietly does nothing, the two halves
    /// of this test still disagree and the field is still a lie — so this is
    /// not the guard against that. The guard against that is that the field
    /// does not exist, and `WriteOptions`' own documentation says why.
    #[test]
    fn the_two_doors_differ_and_the_difference_is_pinned() {
        let source = whole_face_document(&[(40.0, "Hello")]);

        let through_cos = {
            let editor = editor_over(source.clone());
            editor.save(&WriteOptions::default())
        };
        let through_facade = {
            let mut editor = editor_over(source);
            save(&mut editor, &SaveOptions::default()).bytes
        };

        authored("the whole face, through the cos door", &through_cos);
        authored("the whole face, through the facade door", &through_facade);
        let cos_out = Arc::new(CosDocument::open(through_cos).expect("it opens"));
        let facade_out = Arc::new(CosDocument::open(through_facade).expect("it opens"));
        assert_eq!(
            program_named(&cos_out, b"LiberationSerif").len(),
            whole_face_bytes(),
            "the cos door writes the face through whole, and always has"
        );
        assert!(
            program_named(&facade_out, b"LiberationSerif").len() < whole_face_bytes(),
            "the facade door cuts it down"
        );
    }

    /// 7.5.6, and the reason [`SubsetOutcome`] has three values.
    #[test]
    fn an_incremental_save_says_the_originals_are_still_in_the_file() {
        let source = whole_face_document(&[(40.0, "Hello")]);
        let mut editor = editor_over(source.clone());
        let saved = save(
            &mut editor,
            &SaveOptions {
                write: WriteOptions {
                    mode: WriteMode::Incremental,
                    ..WriteOptions::default()
                },
                ..SaveOptions::default()
            },
        );

        authored("the whole face, cut in an update", &saved.bytes);
        assert!(
            matches!(saved.fonts, SubsetOutcome::CutButTheOriginalsRemain(_)),
            "an append cannot remove anything: {:?}",
            saved.fonts
        );
        assert!(
            !saved.fonts.removed(),
            "and `removed` has to say so, because this is the question"
        );
        assert!(
            saved.fonts.report().is_some(),
            "the pass did run; what it did not do is take the originals away"
        );
        assert!(
            saved.bytes.starts_with(&source),
            "the prefix invariant, which is exactly why the originals remain"
        );
        assert!(
            saved.bytes.len() > source.len(),
            "a second, smaller copy of the face was appended to the first"
        );
    }

    /// The whole row, in one test: **nobody asked**.
    ///
    /// A redaction and then an ordinary save. No `subset::apply`, no policy
    /// named, no flag — `SaveOptions::default()`. The letters the redaction
    /// removed have no outline in the file that comes out, and the letters it
    /// left do. Adjudicated against the output program's own `loca` and
    /// `glyf`, as `subset.rs`'s own disclosure test is: a statement about
    /// bytes in a file, not about a raster.
    #[test]
    fn a_redaction_saved_the_ordinary_way_does_not_carry_the_removed_glyphs() {
        use crate::redact::{apply as redact_apply, Redaction};
        use tinker_pdf_cos::pages::Rect;

        /// Disjoint, so "the removed line's glyphs are gone" is not weakened
        /// by a glyph the kept line needs anyway.
        const KEPT: &str = "bcdfgh";
        const REMOVED: &str = "vwxyzk";

        let mut editor = editor_over(whole_face_document(&[(60.0, KEPT), (20.0, REMOVED)]));
        let report = redact_apply(
            &mut editor,
            0,
            &[Redaction {
                area: Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 300.0,
                    y1: 45.0,
                },
                mark: false,
            }],
        )
        .expect("the page exists");
        assert_eq!(report.glyphs, REMOVED.chars().count());

        let saved = save(&mut editor, &SaveOptions::default());
        authored("a redacted page, saved by default", &saved.bytes);
        assert!(
            saved.fonts.removed(),
            "the one program was cut and nothing was left whole: {:?}",
            saved.fonts.report()
        );

        let cut = only_program(&open(saved.bytes));
        for ch in REMOVED.chars() {
            let glyph = glyph_of(&cut, ch);
            assert!(
                !draws(&cut, glyph),
                "{ch:?} was redacted, nobody asked for a subset, and its \
                 outline (glyph {glyph}) is still in the file"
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

    /// The counterfactual, and the sentence the roadmap row ended on.
    ///
    /// The same redaction written through the door that does not subset. The
    /// removed letters' outlines are still there — which is what every save
    /// did before this module, and is why the default is the other way round.
    #[test]
    fn keeping_the_programs_leaves_the_redacted_letters_outlines_in_the_file() {
        use crate::redact::{apply as redact_apply, Redaction};
        use tinker_pdf_cos::pages::Rect;

        const REMOVED: &str = "vwxyzk";

        let mut editor = editor_over(whole_face_document(&[(60.0, "bcdfgh"), (20.0, REMOVED)]));
        redact_apply(
            &mut editor,
            0,
            &[Redaction {
                area: Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 300.0,
                    y1: 45.0,
                },
                mark: false,
            }],
        )
        .expect("the page exists");

        let saved = save(
            &mut editor,
            &SaveOptions {
                fonts: FontPolicy::Keep,
                ..SaveOptions::default()
            },
        );
        assert!(!saved.fonts.removed());
        authored("a redacted page, its programs kept", &saved.bytes);

        let whole = only_program(&open(saved.bytes));
        for ch in REMOVED.chars() {
            let glyph = glyph_of(&whole, ch);
            assert!(
                draws(&whole, glyph),
                "{ch:?} is redacted text whose outline this door was asked to \
                 keep, so it has to still be there or this test proves nothing"
            );
        }
    }

    /// `removed()` is about the **file**, not about whether the pass ran.
    ///
    /// A `Cut` whose report names a program left whole is a file that still
    /// carries that program's every outline, so answering `true` would be the
    /// exact lie this module exists to prevent. Built rather than measured:
    /// the outcome is constructed from a report, because what is under test is
    /// the predicate and not the pass.
    #[test]
    fn a_program_left_whole_means_the_disclosure_is_not_out_of_the_file() {
        let mut report = crate::subset::SubsetReport::default();
        assert!(
            SubsetOutcome::Cut(report.clone()).removed(),
            "an empty report is a rewrite that cut everything it found"
        );

        report.untouched.push(Untouched {
            program: tinker_pdf_cos::ObjRef::new(7, 0),
            base_font: "ABCDEF+Helvetica".to_string(),
            bytes: 12_345,
            reason: UntouchedReason::FieldResource,
        });
        assert!(
            !SubsetOutcome::Cut(report.clone()).removed(),
            "a form field's /DA may draw any character, so that face went \
             through entire and the redacted letters are in it"
        );
        assert!(
            SubsetOutcome::Cut(report.clone()).report().is_some(),
            "and the list naming it is what `removed` sends a caller to"
        );
        assert!(!SubsetOutcome::CutButTheOriginalsRemain(report).removed());
        assert!(!SubsetOutcome::Kept.removed());
    }

    /// A reopen's refusal reads as a streamed open's: a source that could not
    /// supply the bytes names the range it was asked for, and bytes with no
    /// objects are not a PDF.
    #[test]
    fn a_reopen_refusal_reads_as_an_open_refusal() {
        let miss = tinker_pdf_cos::SourceMiss::at(3..9);
        assert_eq!(
            reopen_error(tinker_pdf_cos::OpenError::SourceUnavailable(miss.clone())),
            crate::OpenError::SourceUnavailable(miss)
        );
        assert_eq!(
            reopen_error(tinker_pdf_cos::OpenError::NoObjects),
            crate::OpenError::NotAPdf
        );
        let error = AppendError::Reopen(crate::OpenError::NotAPdf);
        assert!(error.to_string().contains("not a PDF"), "{error}");
    }
}
