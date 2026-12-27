//! Serializing objects and documents (7.5).
//!
//! Two shapes of output, and the difference matters more than it looks.
//!
//! A **full rewrite** renumbers and emits everything, which is how a document
//! is compacted or garbage-collected. An **incremental update** appends: the
//! original bytes stay byte-for-byte identical as a prefix and only changed
//! objects are written after them, with a new cross-reference section chained
//! to the old one. That prefix invariance is not a nicety — a digital
//! signature covers a byte range of the original file, so a signed document
//! can only be updated this way, and phase 10's signing support is built on
//! exactly this.
//!
//! The parts both share are modules of their own: how an object is spelled
//! (`syntax`), what a stream's filters say (`chain`) and how they are undone
//! (`undo`), what a stream is for (`roles`), what of the document's metadata is
//! left as it is (`metadata`), what a stream is coded with (`coding`), how it is
//! made ready and serialised (`ready`), the streams that hold objects together
//! (`container`), the encryption an object is sealed with (`sealing`) and the
//! cross-reference information that places it (`xref`). The update is in
//! `update`, and the document written as its objects come in `sink`; what a
//! write is asked for, the set it writes and the rewrite are here.

use std::collections::{BTreeMap, BTreeSet};

use tinker_pdf_filters::DeflateLevel;
use tinker_pdf_pool::Parallelism;

use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::xref::unused_from;

mod chain;
pub(crate) mod coding;
mod container;
mod legacy;
mod metadata;
mod ready;
mod roles;
pub(crate) mod sealing;
mod sink;
mod syntax;
mod undo;
mod update;
mod xref;

pub(crate) use chain::{stating_filters, Clear, Enclosing, Lookup};
pub(crate) use coding::Codings;
pub use coding::{Coder, StreamCoding};
pub use legacy::{EncryptionWeakness, LegacyCipher, LegacyEncryption, LegacyPasswordError};
pub(crate) use metadata::{holders, Metadata, Stated};
pub(crate) use ready::{
    pooled, ready_all, ready_window, seal_window, window_len, write_entry, write_ready, Making,
    Passes, Ready, ReadyStream, Room, SEALED_TOGETHER,
};
pub(crate) use roles::Roles;
pub use roles::StreamRoles;
pub(crate) use sealing::{build_sealing, FreshCipher, Sealing};
pub use sealing::{InheritedCipher, ObjectCipher};
pub use sink::{SinkRefusal, SinkWriter};
#[doc(hidden)]
pub use syntax::write_object_line;
pub(crate) use syntax::{
    long_reals, round_reals, write_own_real, write_real, written_matrix, written_real, Speller,
    Spelling,
};
pub use syntax::{write_literal, write_name, write_object, write_string, ObjectSyntax};
pub(crate) use undo::Kept;
pub use undo::KeptFilters;
#[cfg(test)]
pub(crate) use update::count;
pub use update::{incremental_update, update_section, Prefix, SignaturePlaceholder};
pub(crate) use update::{
    incremental_update_reserving, update_section_reserving, Standing, UpdatePlan,
};

pub(crate) use container::CameIn;
use container::{Group, Packed};
use ready::{write_entries, Serialising};
use xref::{write_classic_xref, write_xref_stream, ClassicRow, Rows, FURTHEST_IN_A_TABLE};

/// How a document should be written.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, WriteMode, WriteOptions};
/// # let mut builder = DocumentBuilder::new();
/// # builder.set_info(b"Author", "A. Clerk");
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let _ = editor.set_author("B. Clerk");
/// let has = |mode, text: &[u8]| {
///     let saved = editor.save(&WriteOptions { mode, ..WriteOptions::default() });
///     saved.windows(text.len()).any(|bytes| bytes == text)
/// };
/// // An update leaves what was there in the file, and a rewrite has only what there is.
/// assert!(has(WriteMode::Incremental, b"A. Clerk"));
/// assert!(!has(WriteMode::Rewrite, b"A. Clerk"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteMode {
    /// Emit every object afresh, each under the number it has.
    Rewrite,
    /// Append changed objects to the original bytes.
    Incremental,
}

/// How a document should be encrypted on save.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     AuthLevel, CosDocument, DocumentBuilder, DocumentEditor, Encryption, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let random = [7; 48];
/// let encryption = Encryption {
///     user_password: "read".to_string(),
///     owner_password: "own".to_string(),
///     // All but printing (7.6.4.2 Table 22: bits 3 and 12).
///     permissions: !(1 << 2 | 1 << 11),
///     entropy: random, // of the system's
/// };
/// let options = WriteOptions { encryption: Some(encryption), ..WriteOptions::default() };
/// let saved = CosDocument::open(editor.save(&options))?;
/// assert_eq!(saved.authenticate("read"), Ok(AuthLevel::User));
/// assert!(!saved.permissions().print() && saved.permissions().copy());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct Encryption {
    /// The password a reader needs to open the document. Empty means none.
    pub user_password: String,
    /// The password that lifts the document's restrictions.
    ///
    /// **Empty means none, and then the user password is the owner's too**
    /// (Algorithm 3 step (a)'s rule for R2 to R4, taken for R6). It is not
    /// written as the empty string: a reader tries the owner password first
    /// and the empty password before any other, so an empty owner password
    /// would open the file with every permission for anybody, and the user
    /// password would protect nothing. The cost of the rule is that whoever
    /// has the user password has the owner's authority, so `permissions`
    /// restrict nobody unless an owner password is given.
    pub owner_password: String,
    /// The permission bits, as `/P` stores them.
    pub permissions: i32,
    /// Forty-eight bytes of randomness: the 32-byte file key and two 8-byte
    /// salts.
    ///
    /// Supplied by the caller because this crate has no opinion about where
    /// randomness comes from, and `wasm32-unknown-unknown` has no source of it
    /// at all. Passing predictable bytes produces a predictably weak document
    /// — which is the caller's decision, and honest, where pretending to have
    /// entropy would not be.
    pub entropy: [u8; 48],
}

impl std::fmt::Debug for Encryption {
    /// Neither password is printed, nor the entropy the file key is.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Encryption")
            .field("permissions", &self.permissions)
            .finish_non_exhaustive()
    }
}

/// Options for writing.
///
/// Every field is about **bytes on disk** — layout, declared version,
/// containers, what is done with the filters of streams, compression and its
/// coding, how objects are spelled, text alone, metadata and what the file is
/// known by, encryption, what is dropped on the way and what is written once
/// instead of twice — but the one about the threads the writer may spend making
/// them, which changes no byte. That is deliberate, and there is one absence
/// worth naming, because it is the field the next person will reach for.
///
/// **There is no font-subsetting switch here, and there must not be.**
/// Subsetting a rewrite's embedded font programs means walking every content
/// stream the document draws — pages, form XObjects at any depth, every state
/// of every `/AP`, Type 3 glyph procedures — through the interpreter, so that
/// the glyphs kept are the glyphs the engine actually shows. That walk lives
/// in the facade (`tinker_pdf::subset`), which depends on this crate and not
/// the other way round; `cargo xtask dag` holds that direction against a
/// declared graph. A `subset_fonts: bool` on this struct would therefore be a
/// flag the crate carrying it cannot act on, and the caller most likely to set
/// it is a caller redacting a document — who would get a file that still
/// carries the removed letters' outlines and nothing saying so.
///
/// The switch is on `tinker_pdf::write::SaveOptions` instead, where the type
/// that carries it is the one that can act on it. This door writes every
/// embedded program through exactly as it arrived, always has, and does not
/// offer to do anything else.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, WriteOptions};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..20 {
/// #     builder.add_page(200.0, 100.0, |page| page.raw(&b"0 0 m 100 50 l S\n".repeat(20)));
/// # }
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let sent = WriteOptions {
///     compress: true,
///     object_streams: true,
///     garbage_collect: true,
///     deduplicate_streams: true,
///     ..WriteOptions::default()
/// };
/// let (sent, plain) = (editor.save(&sent), editor.save(&WriteOptions::default()));
/// assert!(sent.len() * 5 < plain.len());
///
/// // And the form of it that two versions are held against each other in, line by line.
/// let text = editor.save(&WriteOptions::normalised());
/// assert!(text.windows(12).any(|bytes| bytes == b"endobj % was"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct WriteOptions {
    /// Which shape of output.
    pub mode: WriteMode,
    /// Lay the file out for the first page to arrive first (Annex F).
    ///
    /// Off by default. Hints are advisory and most viewers ignore them; the
    /// practical win is HTTP range serving and the workflows that check "fast
    /// web view" as a box.
    ///
    /// It is a request, not a guarantee, and it is quietly dropped in three
    /// cases — each because the alternative is a file that claims
    /// `/Linearized` and is not, which is worse than an ordinary file because
    /// a reader will believe it:
    ///
    /// - **An incremental update**, which by its nature appends to whatever
    ///   layout the original had. (An incremental update to a linearized file
    ///   also de-linearizes it, by nature rather than by bug: the parameter
    ///   dictionary goes stale and validators say so.)
    /// - **A document with no catalog or no pages**, which has no first page
    ///   to put first.
    /// - **A document that has a page at several places**, where the file would
    ///   say where the objects of one of them are (F.4.1). A save of an editor
    ///   gives each place a page of its own
    ///   ([`crate::DocumentEditor::part_page`]), and drops the layout only of
    ///   a document that lists its pages again more than a thousand times, or
    ///   ones with more on them than a save copies.
    ///
    /// Encryption is no such case: the linearized writer encrypts each object
    /// as it serialises it and measures the layout from the ciphertext, so the
    /// padding AES-256-CBC adds is inside every offset the file declares.
    ///
    /// `object_streams` and `keep_object_streams` are ignored when this
    /// succeeds: packing objects into a container would put the first page's
    /// objects in the same blob as everything else, which is the opposite of
    /// the point.
    pub linearize: bool,
    /// The PDF version to declare in the header, on a rewrite, where the document
    /// says that it is of none that is later.
    ///
    /// A document of a later one, by its header (7.5.2) or by its catalog's
    /// `/Version` (7.7.2), is written as of that one: what the version brought is
    /// in the file still. Raised to 2.0 by a rewrite whose document holds a
    /// `/BrotliDecode` stream, coded by it ([`StreamCoding::Brotli`]) or carried
    /// through it: the filter extends that version.
    pub version: (u8, u8),
    /// Pack eligible objects into object streams (7.5.7).
    ///
    /// Smaller files, because the packed objects compress together and their
    /// cross-reference entries shrink. Streams, and anything a reader must
    /// find before decryption, cannot go in one.
    ///
    /// This and [`WriteOptions::keep_object_streams`] say between them what a
    /// rewrite does with object streams; an update reads neither. With neither, the
    /// default, a file has none, whatever the one it is made from had. With this one
    /// every object that can be is packed anew. With that one the objects that came in
    /// a stream are in it again, and no other is in any. With both the others are
    /// packed too, into streams of their own.
    pub object_streams: bool,
    /// Keep each object in the object stream that it came in (7.5.7), on a rewrite of
    /// a document that was read from a file.
    ///
    /// Every object stream of that file is written again, under the number it had and
    /// with those of its objects that the save writes, in the order it had them. What
    /// becomes of an object goes by its number:
    ///
    /// - one that was changed stays in its stream;
    /// - one that is new, or that came in no stream, is written by itself, or packed
    ///   with the others that are where [`WriteOptions::object_streams`] says so;
    /// - one that is left alone in its stream stays in it, and a stream that nothing is
    ///   left of is not written;
    /// - one that can be in no stream any more is written by itself: one that was made a
    ///   stream, and the catalog of a file that is to declare an extension
    ///   ([`WriteOptions::coding`]).
    ///
    /// The streams are the save's own: they are compressed where it compresses
    /// ([`WriteOptions::compress`]), and do not say which other they extend. One that
    /// would hold more than the writer puts into one is followed by another for the rest,
    /// under a new number. A file laid out for its first page has none of them
    /// ([`WriteOptions::linearize`]).
    pub keep_object_streams: bool,
    /// Compress content streams the caller has not already encoded, and those
    /// [`WriteOptions::undo_filters`] has undone.
    pub compress: bool,
    /// What a rewrite codes the streams it compresses with
    /// ([`WriteOptions::compress`]). [`StreamCoding::Flate`] by default, the
    /// one coding here that every reader decodes.
    ///
    /// Read by a rewrite alone. An incremental update and a signature append
    /// to a file whose header they cannot change, and 7.12.3 has the version
    /// an extension extends no later than the header's, so they compress with
    /// Flate whatever this says. A document with no catalog has nowhere to
    /// declare an extension, and is coded with Flate too.
    pub coding: StreamCoding,
    /// How far Flate looks for what it has written before, in every stream the
    /// save compresses with it ([`WriteOptions::compress`]), its containers
    /// among them. [`DeflateLevel::Ratio`] by default; the bytes a stream
    /// decodes to are the same at each.
    ///
    /// Brotli's effort is stated with it ([`StreamCoding::Brotli`]).
    pub effort: DeflateLevel,
    /// Undo the filters the streams come with (7.4), of every stream the save
    /// writes: all of a rewrite's, and those an update or a signature appends.
    ///
    /// Alone it writes the data as it is, so that it can be read in the file:
    /// `/Filter` and `/DecodeParms` go with the filters. With
    /// [`WriteOptions::compress`] the data is compressed anew, as it is or as
    /// the predictor it came with has it, whichever is shorter
    /// ([`WriteOptions::coding`], [`WriteOptions::effort`]), and a stream keeps
    /// what it came with where neither is shorter than that. One that came in
    /// Brotli does not in a save that codes with Flate, so that every reader
    /// has the filters of what it writes.
    ///
    /// An image codec (`/DCTDecode`, `/JPXDecode`, `/JBIG2Decode`,
    /// `/CCITTFaxDecode`) codes samples and not data. It stays here, without
    /// the filters before it; `tinker_pdf::write::save` writes the samples
    /// too. A stream stays as it came where a filter of its is none this
    /// build has, where what a filter leaves is not all of the data or is a
    /// guess at some of it, and once the rest have added
    /// [`limits::MAX_UNDONE_BYTES`] to the file. So does one whose data is in
    /// a file of its own (7.3.8.2). No such stream fails the save, and
    /// `tinker_pdf::write::Saved::filters` names each. In an encrypted file a
    /// `/Crypt` filter stays where it has its stream left in the clear.
    ///
    /// [`limits::MAX_UNDONE_BYTES`]: crate::limits::MAX_UNDONE_BYTES
    pub undo_filters: bool,
    /// Which streams [`WriteOptions::compress`] and
    /// [`WriteOptions::undo_filters`] are of, by what they are for. By default
    /// all of them, [`StreamRoles::ALL`]. One of another role is written with
    /// the filters it came with, or with none: a container of the save's own
    /// too, unless [`StreamRoles::others`] are among them.
    ///
    /// What names a stream for what it is may be anywhere in the document, and
    /// an update reads all of it for that, where it writes a stream and is not
    /// of every role. [`WriteOptions::armour`] is of the file, and puts every
    /// stream in digits whatever this says.
    pub roles: StreamRoles,
    /// How the text of each object the save writes is laid out, a stream's
    /// dictionary and a trailer among them. [`ObjectSyntax::Plain`] by default.
    ///
    /// The file holds the same objects in every one, under the same
    /// identifier (14.4), and written as [`ObjectSyntax::Compact`] it is never
    /// longer than by default. What frames an object, `obj`, `stream` and
    /// `endobj`, has lines of its own in all of them but
    /// [`ObjectSyntax::Line`]. The cross-reference table is the same in all of
    /// them, and so is the dictionary of a signature, which is patched where it
    /// lies once the file is whole.
    pub syntax: ObjectSyntax,
    /// Say after each object, in a comment (7.2.4), what it was in the file that the
    /// document was read from: `endobj % was 12 3`, its number there and its
    /// generation. Off by default.
    ///
    /// A rewrite has every object at generation zero, and one laid out for its first page
    /// ([`WriteOptions::linearize`]) gives each another number too. Nothing is said of an
    /// object that was in no such file, of what the save writes for itself, as the
    /// cross-reference stream, or of an object in an object stream, which has its numbers
    /// ahead of its objects and no comments (7.5.7).
    pub original_numbers: bool,
    /// Write the file as ASCII text: a stream that is not text as the
    /// hexadecimal digits of its bytes, behind `/ASCIIHexDecode` (7.4.2) ahead
    /// of the filters it has, and a string that is not text in digits too.
    ///
    /// For a channel that passes on text alone; it takes two bytes and a
    /// little more for each one it is put to. Two things stay as they are:
    /// 7.5.2's comment after the header, whose bytes are above 127 to say
    /// that a file is to be moved as binary data, and a metadata stream that
    /// has no filter, which is there for tools that read no PDF (14.3.2).
    ///
    /// Nothing is put in digits in an encrypted file. The cipher's bytes stand
    /// outside every filter there, and are not text whatever they are made of.
    pub armour: bool,
    /// End the line that the data of a stream ends on before `endstream`, in every
    /// stream the save writes, its containers and its cross-reference stream among
    /// them. On by default, as 7.3.8.1 has it that there should be an end of line
    /// there and ISO 19005 that there has to be.
    ///
    /// `/Length` counts it in neither case, so a file reads the same without them and
    /// is a byte shorter for each stream. What an update or a signature appends is
    /// written so, and what is there already stays as it is.
    pub newline_before_endstream: bool,
    /// Write the document's metadata as it came: every metadata stream, the
    /// catalog's and those of its other objects (14.3.2), with the filters and
    /// the bytes it has, and the information dictionary (14.3.3) in the text
    /// the document spells it with, as the dictionaries of those streams are.
    ///
    /// It goes before what any other field asks of streams and of the text of
    /// objects: [`WriteOptions::compress`], [`WriteOptions::undo_filters`],
    /// [`WriteOptions::syntax`], [`WriteOptions::deduplicate_streams`], which
    /// then merges metadata with nothing but its own bytes over again, and
    /// [`WriteOptions::armour`], whose file has whatever bytes the metadata has.
    ///
    /// A dictionary is spelled anew, to say the same, where its text would not
    /// say it: one that was edited, one that refers to an object the file has
    /// under another number, one of a stream whose length it states wrongly or
    /// by reference, and one that takes a repair to read. So is one that is
    /// sealed, here or in the document, for its strings are other bytes then;
    /// and a stream is sealed with the rest of an encrypted file.
    pub verbatim_metadata: bool,
    /// What becomes of the file's identifier (14.4). By default
    /// [`FileIdentifier::Revised`], whose strings are kept or made of what the file
    /// says, and of nothing else: one document saved twice by the same options is one
    /// file, whenever and wherever it is saved.
    pub identifier: FileIdentifier,
    /// Encrypt on save. Requires an entropy source at the call site.
    pub encryption: Option<Encryption>,
    /// Encrypt on save as the revisions before 6 do, for readers that know no
    /// newer one: in place of [`WriteOptions::encryption`] where both are asked
    /// for.
    ///
    /// `None` by default, and nothing but this asks for one, since each of them
    /// is weak in ways that its cipher names ([`LegacyCipher::weaknesses`]).
    /// A reader that old may stop at an older [`WriteOptions::version`] too, and
    /// at [`WriteOptions::object_streams`].
    pub legacy_encryption: Option<LegacyEncryption>,
    /// Drop objects nothing reaches from the trailer, on a rewrite.
    ///
    /// Off by default, because "rewrite" has meant "serialize everything"
    /// since the writer was written and some callers rely on it. A redaction
    /// does not inherit from it that what it took out is in no object left
    /// behind: it overwrites what it cuts in place, and has every save of its
    /// editor leave out what nothing reaches, whatever this says.
    pub garbage_collect: bool,
    /// Merge identical streams into one object, on a rewrite.
    ///
    /// Identical means identical: equal dictionaries (`/Length` aside) and
    /// equal content, compared byte for byte — XXH64 only chooses which
    /// streams to compare. Byte-identical encodings merge without a decode;
    /// differing encodings under one dictionary are compared decoded, each
    /// once a save, so two encodings of one content merge too (ruling 23). A
    /// wrong merge silently draws one font with another's program, so nothing
    /// short of equality merges. Only streams are merged, never the
    /// dictionaries whose object number carries identity (pages, annotations,
    /// groups, structure elements, signatures), nor a stream an `/OBJR` names
    /// or a cross-reference or object stream. Runs after
    /// [`WriteOptions::garbage_collect`].
    ///
    /// Off by default: it decodes each stream whose dictionary another shares
    /// under a different encoding to compare it, and a file whose streams all
    /// differ pays that for nothing. Ignored on an incremental update, which
    /// appends and must not rewrite what a signature's revision covers.
    /// Unlike the font-subsetting switch this type's documentation refuses,
    /// this one is acted on here: the pass needs the object set and the
    /// filters, and this crate has both.
    pub deduplicate_streams: bool,
    /// The threads the writer may spend compressing. [`Parallelism::Serial`]
    /// by default.
    ///
    /// With `Threads(n)` and [`WriteOptions::compress`] on, the streams an
    /// output carries are compressed on the engine's own pool a window at a
    /// time — a window's streams side by side, each into a pre-sized slot of
    /// its own, then its objects serialised in their order — for a rewrite,
    /// an incremental update, the object-stream container and the linearized
    /// layout, which compresses every stream before it lays the file out.
    /// Each stream deflates alone and encryption stays after compression and
    /// in object order, so every byte, every IV and every ciphertext is the
    /// serial writer's at any thread count; the extra memory is one window's
    /// compressed streams. `Serial`, and a write that compresses nothing,
    /// write each object in turn.
    pub parallelism: Parallelism,
}

impl WriteOptions {
    /// Whether a rewrite by these options is encrypted.
    ///
    /// Plumbing, for a save that no part of PDF/A lets encrypt.
    #[doc(hidden)]
    #[must_use]
    pub fn encrypts(&self) -> bool {
        self.encryption.is_some() || self.legacy_encryption.is_some()
    }
}

impl Default for WriteOptions {
    fn default() -> Self {
        WriteOptions {
            mode: WriteMode::Rewrite,
            linearize: false,
            version: (1, 7),
            object_streams: false,
            keep_object_streams: false,
            compress: false,
            coding: StreamCoding::Flate,
            effort: DeflateLevel::Ratio,
            undo_filters: false,
            roles: StreamRoles::ALL,
            syntax: ObjectSyntax::Plain,
            original_numbers: false,
            armour: false,
            newline_before_endstream: true,
            verbatim_metadata: false,
            identifier: FileIdentifier::Revised,
            encryption: None,
            legacy_encryption: None,
            garbage_collect: false,
            deduplicate_streams: false,
            parallelism: Parallelism::Serial,
        }
    }
}

impl WriteOptions {
    /// The form of a file that is read, searched, compared and edited as text: every
    /// stream decompressed ([`WriteOptions::undo_filters`]), each object on a line that
    /// loses nothing ([`ObjectSyntax::Line`]) and says what it was
    /// ([`WriteOptions::original_numbers`]), none in an object stream, and the identifier
    /// of the file it is made from ([`FileIdentifier::Kept`]). The rest is by default.
    ///
    /// Read again, the file has the objects that the document has, each equal to the one
    /// it was, but for what says how the data of a stream is stored. A document that was
    /// opened with a password is written without its encryption, and a stream whose
    /// filters cannot be undone keeps them.
    #[must_use]
    pub fn normalised() -> WriteOptions {
        WriteOptions {
            undo_filters: true,
            syntax: ObjectSyntax::Line,
            original_numbers: true,
            identifier: FileIdentifier::Kept,
            ..WriteOptions::default()
        }
    }
}

/// What a save does with the file's identifier, the two strings of the
/// trailer's `/ID` (14.4). A string there is none of to keep is made in every
/// case, so that every file has both.
///
/// One that is made is a hash of what the save writes, before any filter and
/// any cipher, with the entropy an encrypted file is made with. No clock and no path
/// goes into it, so it is the same for the same document on every target.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, FileIdentifier, Name, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.rotate_page(0, 90);
/// let identifier = |identifier| -> Result<Vec<Vec<u8>>, Box<dyn std::error::Error>> {
///     let saved = editor.save(&WriteOptions { identifier, ..WriteOptions::default() });
///     let saved = CosDocument::open(saved)?;
///     let both = saved.trailer().get_array(Name::ID).ok_or("no identifier")?;
///     Ok(both.iter().filter_map(|id| id.as_string()).map(|id| id.bytes.clone()).collect())
/// };
/// // The document is the one it was, by the first, and another version of it, by the second.
/// let revised = identifier(FileIdentifier::Revised)?;
/// assert_ne!(revised[0], revised[1]);
/// // What a test compares is known by nothing of what is in it.
/// assert_eq!(identifier(FileIdentifier::Static)?, [FileIdentifier::STATIC; 2]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FileIdentifier {
    /// The first string, which is the document's through every revision of it,
    /// stays, and the second is made anew.
    ///
    /// A rewrite that encrypts makes both, for a string that was derived from
    /// the document in the clear says in the encrypted file which document it
    /// is of.
    #[default]
    Revised,
    /// Both stay as they were, in a file that is encrypted too.
    Kept,
    /// Both are made, and are the same, as those of a file first written are.
    ///
    /// In an incremental update the first stays, as 14.4 has it for every
    /// update of a file: what the document is encrypted with may be made of
    /// it (7.6.4.3).
    Regenerated,
    /// Both are [`FileIdentifier::STATIC`], whatever the file says.
    ///
    /// For tests, which hold two files to each other but for what they are known
    /// by. An identifier tells one document from another, and every document has
    /// this one: no file is to be handed on with it.
    ///
    /// In an incremental update the first stays where there is one, as it does under
    /// [`FileIdentifier::Regenerated`].
    Static,
}

impl FileIdentifier {
    /// The string that every file has under [`FileIdentifier::Static`]: the sixteen
    /// characters `tinker-pdf/fixed`.
    pub const STATIC: [u8; 16] = *b"tinker-pdf/fixed";
}

/// A stream ready to be written: a dictionary and its already-encoded bytes.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, Name, Object, StreamData,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// // Bytes that are encoded already, and the filter that decodes them (7.4.2).
/// let coded = StreamData {
///     dict: Dict::from_entries([(
///         Name::FILTER,
///         Object::Name(editor.intern(b"ASCIIHexDecode")),
///     )]),
///     data: b"48656C6C6F>".to_vec(),
/// };
/// let hello = editor.allocate();
/// editor.put_stream(hello, coded);
/// assert_eq!(editor.stream_bytes(hello).as_deref(), Some(&b"Hello"[..]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct StreamData {
    /// The stream dictionary, without `/Length`, which is written for it.
    pub dict: Dict,
    /// The encoded bytes.
    pub data: Vec<u8>,
}

/// One thing a writer emits.
#[derive(Clone, Debug)]
pub enum Written {
    /// A plain object.
    Object(Object),
    /// A stream, whose data the writer owns and whose `/Length` it computes.
    Stream(StreamData),
}

/// What a writer emits: object numbers to objects.
#[derive(Clone, Debug, Default)]
pub struct ObjectSet {
    entries: BTreeMap<u32, Written>,
    /// The numbers of those that are copies out of another document, whose
    /// reals [`ObjectSet::round_reals`] leaves.
    copied: BTreeSet<u32>,
    /// Trailer entries a cross-reference stream must carry in its own
    /// dictionary, since such a file has no `trailer` keyword (7.5.8.2).
    trailer_hints: Dict,
    /// The text that some of them came with, for a write that leaves metadata
    /// as it is ([`WriteOptions::verbatim_metadata`]).
    stated: metadata::StatedObjects,
    /// Where those lay that came in an object stream, for a write that keeps them
    /// there ([`WriteOptions::keep_object_streams`]).
    came_in: BTreeMap<u32, CameIn>,
    /// What those were that came out of a file, for a write that says so
    /// ([`WriteOptions::original_numbers`]).
    originals: BTreeMap<u32, ObjRef>,
}

impl ObjectSet {
    /// An empty set.
    #[must_use]
    pub fn new() -> ObjectSet {
        ObjectSet::default()
    }

    /// Adds or replaces an object.
    pub fn insert(&mut self, num: u32, object: Object) {
        self.copied.remove(&num);
        self.entries.insert(num, Written::Object(object));
    }

    /// Adds or replaces a stream.
    pub fn insert_stream(&mut self, num: u32, stream: StreamData) {
        self.copied.remove(&num);
        self.entries.insert(num, Written::Stream(stream));
    }

    /// Adds or replaces an object or a stream copied out of another document,
    /// whose numbers are the ones that document states.
    pub(crate) fn insert_copied(&mut self, num: u32, entry: Written) {
        self.copied.insert(num);
        self.entries.insert(num, entry);
    }

    /// Takes every real the set holds to six decimals, but those of its copies
    /// ([`ObjectSet::insert_copied`]): a set whose other numbers this engine
    /// worked out ([`round_reals`]).
    pub(crate) fn round_reals(&mut self) {
        let copied = &self.copied;
        let own = self
            .entries
            .iter_mut()
            .filter(|(num, _)| !copied.contains(num));
        for (_, entry) in own {
            match entry {
                Written::Object(object) => round_reals(object, &[]),
                Written::Stream(stream) => stream
                    .dict
                    .values_mut()
                    .for_each(|value| round_reals(value, &[])),
            }
        }
    }

    /// States the filters of every stream in its own dictionary, where they are
    /// objects of their own among these ([`stating_filters`]).
    pub(crate) fn state_filters(&mut self, names: &NameTable) {
        let streams = self.entries.iter().filter_map(|(num, entry)| match entry {
            Written::Stream(stream) => Some((*num, &stream.dict)),
            Written::Object(_) => None,
        });
        let stated =
            streams.filter_map(|(num, dict)| Some((num, stating_filters(dict, names, self)?)));
        for (num, dict) in stated.collect::<Vec<_>>() {
            if let Some(Written::Stream(stream)) = self.entries.get_mut(&num) {
                stream.dict = dict;
            }
        }
    }

    /// Records the text that object `num` came with.
    pub(crate) fn state(&mut self, num: u32, stated: Stated) {
        self.stated.insert(num, stated);
    }

    /// Records the object stream that object `num` came in.
    pub(crate) fn state_came_in(&mut self, num: u32, place: CameIn) {
        self.came_in.insert(num, place);
    }

    /// Records what object `num` was in the file it came out of.
    pub(crate) fn state_original(&mut self, num: u32, was: ObjRef) {
        self.originals.insert(num, was);
    }

    /// Takes out every object from number `first` on.
    pub(crate) fn drop_from(&mut self, first: u32) {
        self.entries.split_off(&first);
        self.copied.split_off(&first);
    }

    /// Records a trailer entry for a cross-reference stream to carry.
    pub fn set_trailer_hint(&mut self, key: Name, value: Object) {
        self.trailer_hints.insert(key, value);
    }

    /// How many objects the set holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the set is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Every object number in the set, ascending.
    #[must_use]
    pub fn numbers(&self) -> Vec<u32> {
        self.entries.keys().copied().collect()
    }

    /// One object, by number.
    #[must_use]
    pub fn get(&self, num: u32) -> Option<&Written> {
        self.entries.get(&num)
    }

    /// Every object, in ascending number order.
    pub fn iter(&self) -> impl Iterator<Item = (&u32, &Written)> {
        self.entries.iter()
    }

    /// The highest object number in the set, or zero when it is empty.
    #[must_use]
    pub fn max_number(&self) -> u32 {
        self.entries.keys().next_back().copied().unwrap_or(0)
    }
}

/// The catalog that `trailer` names among `objects`, where it is a dictionary.
pub(crate) fn catalog<'d>(objects: &'d ObjectSet, trailer: &'d Dict) -> Option<&'d Dict> {
    coding::Catalog::of(objects, trailer)?.dict(objects, trailer)
}

/// The trailer with the `/ID` 7.5.5 Table 15 asks for.
///
/// **Required whenever `/Encrypt` is present**, and strongly recommended
/// otherwise — and until this existed no file this engine wrote carried one on
/// any path. An outside reader is what found that; the strict validator is
/// what refuses it now.
///
/// # Where the bytes come from
///
/// A hash of the document, not of the moment. 14.4 suggests deriving the
/// identifier from the time, the path and the file's size; a clock is banned
/// from this engine's output by ruling 4, and a path is not a thing a byte
/// slice has. So the identifier is SHA-256 over the objects as they serialise
/// and over the trailer that names them, truncated to the sixteen bytes
/// everybody writes. Same document in, same identifier out, on every target —
/// which is the property ruling 4 needs and a timestamp cannot give.
///
/// Serialised uncompressed and unencrypted deliberately: the identifier is a
/// property of the *document*, so saving it twice with different options gives
/// the same `/ID[0]`, which is what 14.4 means by a permanent identifier.
///
/// # Why the entropy goes in when there is any
///
/// A plaintext-derived identifier on an encrypted file is a confirmation
/// oracle: anybody holding a candidate document can hash it and check the
/// `/ID` in the clear, without the password. Mixing in the caller's entropy —
/// which is already secret, already fixed for the call, and already what the
/// file key is built from — makes the identifier say "this file" rather than
/// "this content".
///
/// # `/ID[0]` survives, except where keeping it would leak
///
/// This is [`FileIdentifier::Revised`]; the others say what they do.
///
/// 14.4: the first string is the document's permanent identifier and the
/// second changes with each revision. A trailer that already carries a usable
/// first string keeps it, so a rewrite is recognisably the same document it
/// was read from, and only the second half moves.
///
/// **An encrypted write derives both halves.** Inheriting the first would
/// carry a plaintext-derived identifier into the sealed file, and in the
/// ordinary create-then-encrypt flow that plaintext never existed anywhere a
/// reader could see it — so the inherited string would be the one thing in the
/// file that answers "is this that document?" for free. The linkage to the
/// source's identifier is lost, which is a real cost and the smaller one; 14.4
/// suggests a derivation rather than requiring one, and Table 15 requires only
/// that the two strings be there.
///
/// The array may be an object of its own in the source, and so may its strings,
/// which `lookup` finds; Table 15 has them direct in a file that is encrypted,
/// and they are in every one that is written.
///
/// `identity` is the digest of what is written, asked for where a string is made of it.
/// In an update the first string stays that the file has, whatever the choice (14.4).
fn with_identifier(
    trailer: &Dict,
    identity: impl FnOnce() -> Identity,
    names: &NameTable,
    entropy: Option<&[u8; 48]>,
    lookup: &dyn Lookup,
    choice: FileIdentifier,
    is_update: bool,
) -> Dict {
    let stated = trailer.get(Name::ID).map(|stated| lookup.look(stated));
    let inherited = |at: usize| {
        let string = lookup.look(stated.as_ref()?.as_array()?.get(at)?);
        let string = string.as_string().filter(|string| !string.bytes.is_empty());
        string.cloned()
    };
    let constant = || Some(PdfString::hex(FileIdentifier::STATIC.to_vec()));
    let [first, second] = match choice {
        FileIdentifier::Revised if entropy.is_some() => [None, None],
        FileIdentifier::Revised => [inherited(0), None],
        FileIdentifier::Kept => [inherited(0), inherited(1)],
        FileIdentifier::Regenerated => [None, None],
        FileIdentifier::Static => [constant(), constant()],
    };
    let stays = is_update.then(|| inherited(0)).flatten();
    let kept = [stays.or(first), second];
    let is_made = kept.iter().any(Option::is_none);
    let made = is_made.then(|| identity().string(trailer, names, entropy));
    let strings = kept
        .into_iter()
        .flat_map(|kept| kept.or_else(|| made.clone()));

    let mut out = trailer.clone();
    out.insert(
        Name::ID,
        Object::Array(strings.map(Object::String).collect()),
    );
    out
}

/// The digest that identifies what is written ([`with_identifier`]), taken of
/// each object as it goes by.
#[derive(Default)]
struct Identity(tinker_pdf_crypto::sha2::Sha256);

impl Identity {
    /// That of every object of `objects`.
    fn of(objects: &ObjectSet, names: &NameTable) -> Identity {
        let mut identity = Identity::default();
        let mut scratch = Vec::new();
        for (num, entry) in objects.iter() {
            identity.take(*num, entry, names, &mut scratch);
        }
        identity
    }

    /// Takes `entry`, object `num`, as [`write_entry`] spells it where nothing
    /// has it spelled otherwise: into `scratch`, but for a stream's data, which
    /// may be all there is of a document and is read where it is.
    fn take(&mut self, num: u32, entry: &Written, names: &NameTable, scratch: &mut Vec<u8>) {
        scratch.clear();
        let speller = Speller::plain(names);
        match entry {
            Written::Object(_) => {
                write_entry(scratch, num, entry, speller, None);
                self.0.update(scratch);
            }
            Written::Stream(StreamData { dict, data }) => {
                let mut dict = dict.clone();
                dict.insert(Name::LENGTH, Object::Int(data.len() as i64));
                scratch.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
                speller.dict(scratch, &dict);
                scratch.extend_from_slice(b"\nstream\n");
                self.0.update(scratch);
                self.0.update(data);
                self.0.update(b"\nendstream\nendobj\n");
            }
        }
    }

    /// The string made of it, and of `trailer`: two documents with the same
    /// objects and different `/Root` are different documents.
    fn string(
        mut self,
        trailer: &Dict,
        names: &NameTable,
        entropy: Option<&[u8; 48]>,
    ) -> PdfString {
        let mut scratch = Vec::new();
        Speller::plain(names).dict(&mut scratch, trailer);
        self.0.update(&scratch);
        if let Some(entropy) = entropy {
            self.0.update(entropy);
        }
        let digest = self.0.finish();
        PdfString::hex(digest.get(..16).unwrap_or_default().to_vec())
    }
}

/// Writes a whole document afresh.
#[must_use]
pub fn rewrite(
    objects: &ObjectSet,
    trailer: &Dict,
    options: &WriteOptions,
    names: &NameTable,
) -> Vec<u8> {
    rewrite_sealed(
        objects,
        trailer,
        options,
        names,
        Sealing::from_options(options),
        Passes::default(),
    )
}

/// [`rewrite`], sealed with whichever handler `sealing` names, after the
/// `passes` of a save.
pub(crate) fn rewrite_sealed(
    objects: &ObjectSet,
    trailer: &Dict,
    options: &WriteOptions,
    names: &NameTable,
    sealing: Option<Sealing<'_>>,
    passes: Passes<'_>,
) -> Vec<u8> {
    // Before the layout is chosen, so the linearized writer receives the same
    // trailer the ordinary one would.
    let identified = with_identifier(
        trailer,
        || Identity::of(objects, names),
        names,
        sealing.map(Sealing::identifier_entropy),
        objects,
        options.identifier,
        false,
    );
    // 7.5.6: a rewrite is one revision, so it has no earlier section to chain
    // to. Both keys arrive from the *source* document's trailer — every file
    // that was ever incrementally updated carries a `/Prev`, and a hybrid one
    // carries an `/XRefStm` — and both name offsets in a file that no longer
    // exists. The cross-reference-stream path already dropped them; the
    // classic path did not, so a rewrite of any updated document sent every
    // reader to an offset in the middle of the new file's objects. Ours
    // repaired it and opened anyway, which is why nothing here noticed until
    // the strict validator read the sections as written.
    let identified = crate::edit::without(&identified, Name::PREV);
    let identified = crate::edit::without(&identified, Name::XREF_STM);
    let trailer = &identified;

    if options.linearize {
        // A document with no catalog or no pages has no first page to put
        // first, and one with a page at two places no run of objects for
        // each; the ordinary layout is then the only honest one, rather than
        // a file claiming /Linearized and not being. Encryption is no such
        // reason: `linearize` seals what it lays out.
        if let Some(bytes) =
            crate::linearize::linearize_sealed(objects, trailer, options, names, sealing, passes)
        {
            return bytes;
        }
    }

    let mut out = Vec::with_capacity(4096);
    out.extend_from_slice(&header(options.version));

    // 7.6.1: the /Encrypt dictionary is written in the clear and everything
    // else is not. Built first so the cipher exists before the first object.
    let encryption = sealing.and_then(|sealing| build_sealing(sealing, trailer, names));
    let crypt: Option<&dyn ObjectCipher> = encryption
        .as_ref()
        .map(|(_, cipher)| cipher as &dyn ObjectCipher);

    let mut offsets: Vec<(u32, u64)> = Vec::with_capacity(objects.entries.len());

    // The catalog, where a stream may be coded with an extension's filter:
    // the one object whose content waits on what the streams were written
    // with. It is written after them, once it is known whether any was coded
    // so and there is an extension to declare, and never inside the
    // container, which is coded itself: a reader without the filter would
    // then find no catalog rather than one that says what the file needs.
    let roles = Roles::of(options, objects, names);
    let of_catalog = coding::Catalog::of(objects, trailer);
    let given = of_catalog.and_then(|catalog| catalog.dict(objects, trailer));
    let making = Making {
        names,
        codings: Codings::of(options, objects, trailer, names),
        roles: roles.as_ref(),
        metadata: Metadata::of(options, objects, given, names),
        spelling: Spelling::of(options),
        plainly: None,
        enclosing: Enclosing::of_a_rewrite(crypt.is_some()),
        lookup: objects,
        passes,
    };
    let speller = making.speller();
    let catalog = of_catalog.filter(|_| making.codings.may_extend());
    let last = match catalog {
        Some(coding::Catalog::Numbered(num)) => Some(num),
        _ => None,
    };

    // 7.5.7: an object stream holds objects that are not themselves streams.
    // Packing them costs one container and saves each object's own header,
    // and the container compresses them together.
    //
    // Built before anything is written, so that a container's stream is
    // compressed beside the loose objects' streams; it is written after them
    // all, where it always stands.
    let may = |num: u32, entry: &Written| {
        let is_packable = matches!(entry, Written::Object(object) if packable(object));
        is_packable && Some(num) != last && !is_stale(entry, names)
    };
    let packed = Packed::of(Group::of(objects, options, may), speller);

    let hollow = Written::Object(Object::Dict(Dict::new()));

    let mut entries: Vec<(u32, &Written)> = Vec::with_capacity(objects.entries.len() + 1);
    for (num, object) in &objects.entries {
        if packed.places.contains_key(num) || Some(*num) == last {
            continue;
        }
        let is_stale = is_stale(object, names);
        entries.push((*num, if is_stale { &hollow } else { object }));
    }

    // An object stream that is written again has the number it had, unless an
    // edit has put an object there. Zero is the head of the free list.
    let is_free = |num: &u32| *num != 0 && objects.get(*num).is_none();
    let again: Vec<Option<u32>> = packed
        .containers
        .iter()
        .map(|container| container.stream.filter(is_free))
        .collect();
    // The numbers the write itself takes, above every object's and those: the
    // first container's, then the /Encrypt dictionary's, then the further
    // containers'. A gap is not merely untidy: the cross-reference table is
    // sized from the numbers actually used, and a number nobody claims is a
    // free entry a reader will honour.
    let taken = || {
        let again = again.iter().flatten();
        crate::sort::set(objects.entries.keys().chain(again).copied()).into_iter()
    };
    let highest = again.iter().flatten().copied().max();
    let own = unused_from(objects.max_number().max(highest.unwrap_or(0)), taken);
    let above = |by: u32| own.saturating_sub(1).saturating_add(by);
    let encrypt_num = above(2);
    let past_encrypt = u32::from(encryption.is_some());
    let mut added: u32 = 0;
    let containers: Vec<u32> = again
        .iter()
        .map(|again| {
            again.unwrap_or_else(|| {
                added = added.saturating_add(1);
                match added {
                    1 => above(1),
                    nth => above(nth.saturating_add(past_encrypt)),
                }
            })
        })
        .collect();
    let written = packed.containers.iter().map(|container| &container.written);
    entries.extend(containers.iter().copied().zip(written));
    // A container is compressed whenever compression is on at all: packing
    // many small objects together and then leaving the result uncompressed
    // makes the file *larger* than not packing it, which is the opposite of
    // the reason object streams exist.
    let is_coded = making.codings.coder.is_some();
    let plainly = (options.syntax == ObjectSyntax::Compact && is_coded).then(|| {
        let plainly = packed.plainly(objects, speller);
        containers.iter().copied().zip(plainly).collect()
    });
    let extended = write_entries(
        &mut out,
        &mut offsets,
        &entries,
        Serialising {
            making: Making {
                plainly: plainly.as_ref(),
                ..making
            },
            speller,
            crypt,
            parallelism: options.parallelism,
        },
    );

    let mut trailer = trailer.clone();
    if catalog.is_some() {
        let extends = making.codings.extends(extended);
        let stated = given.map(|given| match extends {
            true => coding::declared(given, objects, names),
            false => given.clone(),
        });
        match (stated, last) {
            (Some(stated), Some(num)) => {
                offsets.push((num, out.len() as u64));
                let stated = Written::Object(Object::Dict(stated));
                write_entry(&mut out, num, &stated, speller, crypt);
                // A classic table is written in runs of ascending numbers.
                crate::sort::by_key(&mut offsets, |(num, _)| *num);
            }
            (Some(stated), None) => {
                trailer.insert(Name::ROOT, Object::Dict(stated));
            }
            (None, _) => {}
        }
        if extends {
            raise_header(&mut out, &mut offsets, options.version);
        }
    }

    // 7.6.1: the /Encrypt dictionary is the one object never encrypted, since
    // a reader needs it to decrypt everything else.
    if let Some((dict, _)) = &encryption {
        offsets.push((encrypt_num, out.len() as u64));
        write_entry(
            &mut out,
            encrypt_num,
            &Written::Object(Object::Dict(dict.clone())),
            speller,
            None,
        );
        trailer.insert(
            Name::ENCRYPT,
            Object::Ref(crate::object::ObjRef::new(encrypt_num, 0)),
        );
    }

    let xref_at = out.len() as u64;
    let furthest = offsets.iter().map(|(_, at)| *at).max().unwrap_or(0);
    // Objects inside a container need a cross-reference stream to be found:
    // a classic table can say "free" or "at this offset" and nothing else, and
    // the offset in ten digits.
    if containers.is_empty() && furthest <= FURTHEST_IN_A_TABLE {
        write_classic_xref(&mut out, &offsets);
        // 7.5.5 Table 15: one more than the highest object number *in the
        // file*, which includes the `/Encrypt` dictionary. Taking it from the
        // object set alone understated it on every encrypted file.
        let highest = offsets.iter().map(|(num, _)| *num).max();
        let highest = highest.unwrap_or_else(|| objects.max_number());
        trailer.insert(Name::SIZE, Object::Int(i64::from(highest) + 1));
        out.extend_from_slice(b"trailer\n");
        speller.dict(&mut out, &trailer);
    } else {
        for (key, value) in objects.trailer_hints.iter() {
            trailer.insert(*key, value.clone());
        }
        // A stale /Prev would point at a revision this file does not contain.
        let trailer = crate::edit::without(&trailer, Name::PREV);
        let rows = Rows::of(offsets.iter().copied().map(ClassicRow::first));
        let rows = rows.and_packed(&packed.places, &containers);
        // After the last container and the /Encrypt dictionary, which is never
        // the first of these.
        let taken = added.max(past_encrypt).saturating_add(past_encrypt);
        let num = above(taken.saturating_add(1));
        write_xref_stream(&mut out, (num, xref_at), rows, &trailer, speller);
    }
    out.extend_from_slice(format!("\nstartxref\n{xref_at}\n%%EOF\n").as_bytes());

    out
}

/// Whether `entry` is what a file says of its own layout, and is written with
/// nothing in it.
///
/// F.3.3: the linearization parameter dictionary describes *this file's*
/// layout, and an ordinary rewrite is not that layout. It arrives here from any
/// source that was linearized, nothing references it, and carrying it through
/// makes the new file claim a fast-web-view layout whose hint stream and
/// first-page section are gone. Emptied rather than dropped, so the numbering
/// the rest of the file uses does not move.
fn is_stale(entry: &Written, names: &NameTable) -> bool {
    let linearized = names.lookup(b"Linearized");
    matches!(entry, Written::Object(Object::Dict(dict))
        if linearized.is_some_and(|key| dict.contains_key(key)))
}

/// A file's first two lines, `version` in the first.
pub(crate) fn header((major, minor): (u8, u8)) -> Vec<u8> {
    let mut out = format!("%PDF-{major}.{minor}\n").into_bytes();
    // 7.5.2: four bytes above 127 tell transfer software the file is binary.
    out.extend_from_slice(&[b'%', 0xE2, 0xE3, 0xCF, 0xD3, b'\n']);
    out
}

/// Writes the header of `out` again, as that of a document that uses an
/// extension ([`coding::raised`]) where it was written with `version`, and
/// moves `offsets` by what the header grew or shrank.
fn raise_header(out: &mut Vec<u8>, offsets: &mut [(u32, u64)], version: (u8, u8)) {
    let (before, after) = (header(version), header(coding::raised(version)));
    if before == after {
        return;
    }
    for (_, offset) in offsets {
        *offset = offset
            .saturating_sub(before.len() as u64)
            .saturating_add(after.len() as u64);
    }
    out.splice(..before.len().min(out.len()), after);
}

/// Whether an object may live inside an object stream (7.5.7).
///
/// A stream cannot, because its data lies outside the object. Nor may
/// anything a reader must read before decryption — but this writer packs only
/// what the caller handed it, and the encryption dictionary is never in that
/// set.
fn packable(object: &Object) -> bool {
    !matches!(object, Object::Stream(_))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ObjRef;

    fn names() -> NameTable {
        NameTable::new()
    }

    /// What identifies a file is the digest of its objects as they are spelled
    /// one after another, the data of its streams with them, and of its trailer.
    #[test]
    fn a_file_is_identified_by_its_objects_as_they_are_spelled() {
        let table = names();
        let of = |value: i64| -> Dict { [(Name::COUNT, Object::Int(value))].into_iter().collect() };
        let mut objects = ObjectSet::new();
        objects.insert(1, Object::Dict(of(1)));
        let data = b"0 0 10 10 re f".repeat(20);
        objects.insert_stream(4, StreamData { dict: of(2), data });
        objects.insert(7, Object::Dict(of(3)));

        let speller = Speller::plain(&table);
        let mut spelled = Vec::new();
        for (num, entry) in objects.iter() {
            write_entry(&mut spelled, *num, entry, speller, None);
        }
        speller.dict(&mut spelled, &of(4));
        spelled.extend_from_slice(&[7; 48]);
        let digest = tinker_pdf_crypto::sha2::sha256(&spelled);
        let identity = Identity::of(&objects, &table).string(&of(4), &table, Some(&[7; 48]));
        assert_eq!(identity.bytes, digest[..16]);
    }

    /// The file's permanent identifier stays the document's where the document
    /// has it by reference, whole or a string of it (7.5.5, Table 15): in a
    /// rewrite and in an update, which write it where it belongs.
    #[test]
    fn an_identifier_that_is_an_object_of_its_own_is_kept() {
        let table = names();
        let first = b"\x01\x02\x03";
        let string = |bytes: &[u8]| Object::String(PdfString::literal(bytes.to_vec()));
        let at = |num| Object::Ref(ObjRef::new(num, 0));
        for id in [
            at(3),
            Object::Array(vec![at(4), string(b"second")]),
            Object::Array(vec![string(first), string(b"second")]),
        ] {
            let mut objects = ObjectSet::new();
            let catalog = [(Name::TYPE, Object::Name(table.intern(b"Catalog")))];
            objects.insert(1, Object::Dict(catalog.into_iter().collect()));
            objects.insert(3, Object::Array(vec![at(4), at(4)]));
            objects.insert(4, string(first));
            let mut trailer = Dict::new();
            trailer.insert(Name::ROOT, at(1));
            trailer.insert(Name::ID, id);

            let whole = rewrite(&objects, &trailer, &WriteOptions::default(), &table);
            let mut changed = objects.clone();
            changed.insert(1, Object::Dict(Dict::new()));
            let updated = incremental_update(&whole, &changed, &trailer, 0, &table, false, None);
            for written in [whole, updated] {
                let doc = crate::CosDocument::open(written).expect("it opens");
                let stated = doc.trailer().get_array(Name::ID).expect("two strings");
                let strings: Vec<_> = stated.iter().filter_map(Object::as_string).collect();
                assert_eq!(strings.len(), 2);
                assert_eq!(strings[0].bytes, first);
                assert_ne!(strings[1].bytes, b"second", "the second is of the revision");
            }
        }
    }

    /// **A file whose objects are spelled compactly is never longer, though the
    /// container that holds them is coded**: text that is shorter may come to
    /// more under a filter, and the container is then coded from what the
    /// default spells. Files of a few small objects, where a byte is not made
    /// up for elsewhere.
    #[test]
    fn a_compact_container_takes_no_more_once_it_is_coded() {
        let table = names();
        let parsed = |text: &str| {
            let mut sink = crate::warn::WarningSink::new();
            crate::parse::parse_object_at(text.as_bytes(), 0, &table, &mut sink).object
        };
        // Whether the container of `members` holds what the default spells.
        let is_plain = |members: &[String]| {
            let mut objects = ObjectSet::new();
            for (num, text) in (1..).zip(members) {
                objects.insert(num, parsed(text));
            }
            let mut trailer = Dict::new();
            trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));
            let written = |syntax| {
                let options = WriteOptions {
                    object_streams: true,
                    compress: true,
                    syntax,
                    ..WriteOptions::default()
                };
                let bytes = rewrite(&objects, &trailer, &options, &table);
                let doc = crate::CosDocument::open(bytes.clone()).expect("it opens");
                let container = ObjRef::new(members.len() as u32 + 1, 0);
                (bytes.len(), doc.stream_decoded(container).expect("one"))
            };
            let [plain, compact] = [ObjectSyntax::Plain, ObjectSyntax::Compact].map(written);
            assert!(compact.0 <= plain.0, "{members:?}");
            plain.1 == compact.1
        };
        let shorter_plainly = [
            "<</K0 .25>>",
            "<</K6[]/K3 1.25>>",
            "<</K1 1.75/K4 .5/K8 64>>",
            "<</K3 64/K0/V7>>",
        ];
        assert!(is_plain(&shorter_plainly.map(String::from)));
        for many in 1..60_u32 {
            let one = |num: u32| {
                let at = |of: u32| (num + of) * (num + of) % 7;
                let real = f64::from(num % 5) / 4.0;
                format!(
                    "<</K{}/V{}/K{}[/A/A]/K{} {real}>>",
                    at(0),
                    at(1),
                    at(2),
                    at(3)
                )
            };
            is_plain(&(0..many).map(one).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_rewrite_produces_a_readable_document() {
        let table = names();
        let mut objects = ObjectSet::new();

        let mut catalog = Dict::new();
        catalog.insert(Name::TYPE, Object::Name(table.intern(b"Catalog")));
        objects.insert(1, Object::Dict(catalog));

        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));

        let bytes = rewrite(&objects, &trailer, &WriteOptions::default(), &table);
        crate::written_support::authored("a catalog rewritten", &bytes);
        let text = String::from_utf8_lossy(&bytes);

        assert!(text.starts_with("%PDF-1.7"), "a header");
        assert!(text.contains("1 0 obj"), "the object");
        assert!(text.contains("xref"), "a table");
        assert!(text.contains("/Root 1 0 R"), "a trailer");
        assert!(text.ends_with("%%EOF\n"), "and an end marker");

        // And it reopens.
        let doc = crate::CosDocument::open(bytes.clone()).expect("the output reopens");
        assert!(doc.catalog().is_some(), "with a catalog");
    }
}

#[cfg(test)]
mod objstm_tests {
    use std::sync::Arc;

    use super::*;
    use crate::object::ObjRef;
    use crate::CosDocument;

    /// Objects packed into a container must still be findable, which needs a
    /// cross-reference stream — a classic table cannot express "object N is
    /// inside stream M".
    #[test]
    fn objects_packed_into_a_stream_are_still_readable() {
        let table = NameTable::new();
        let mut objects = ObjectSet::new();

        let mut catalog = Dict::new();
        catalog.insert(Name::TYPE, Object::Name(table.intern(b"Catalog")));
        catalog.insert(Name::PAGES, Object::Ref(ObjRef::new(2, 0)));
        objects.insert(1, Object::Dict(catalog));

        let mut pages = Dict::new();
        pages.insert(Name::TYPE, Object::Name(table.intern(b"Pages")));
        pages.insert(Name::COUNT, Object::Int(0));
        pages.insert(Name::KIDS, Object::Array(Vec::new()));
        objects.insert(2, Object::Dict(pages));
        objects.insert(3, Object::Int(1234));

        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));

        let options = WriteOptions {
            object_streams: true,
            ..WriteOptions::default()
        };
        let bytes = rewrite(&objects, &trailer, &options, &table);
        crate::written_support::authored("a catalog and a number packed", &bytes);

        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/ObjStm"), "a container was written");
        assert!(text.contains("/XRef"), "and a cross-reference stream");
        assert!(
            !text.contains("\ntrailer\n"),
            "which replaces the trailer keyword entirely"
        );

        let doc = CosDocument::open(bytes).expect("the packed document opens");
        assert!(doc.catalog().is_some(), "the catalog is reachable");
        assert_eq!(
            doc.get(ObjRef::new(3, 0)).ok().as_deref(),
            Some(&Object::Int(1234)),
            "and so is an object that only exists inside the container"
        );
    }

    #[test]
    fn streams_are_never_packed() {
        let table = NameTable::new();
        let mut objects = ObjectSet::new();
        objects.insert(1, Object::Int(7));
        objects.insert_stream(
            2,
            StreamData {
                dict: Dict::new(),
                data: b"content".to_vec(),
            },
        );

        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));
        let options = WriteOptions {
            object_streams: true,
            ..WriteOptions::default()
        };
        let bytes = rewrite(&objects, &trailer, &options, &table);

        // A stream's data lies outside its object, so it cannot live in a
        // container; it must still be written at its own offset.
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("2 0 obj"), "the stream kept its own header");
        assert!(text.contains("content"), "and its data");

        let doc = CosDocument::open(bytes).expect("it opens");
        assert_eq!(
            doc.stream_decoded(ObjRef::new(2, 0)).ok(),
            Some(b"content".to_vec())
        );
    }

    /// The two bytes a cross-reference stream states an object's place in its
    /// container with number the objects of one container; the rest go into
    /// further ones, sealed or not, and all of them are found.
    #[test]
    fn more_objects_than_one_container_numbers_are_all_found() {
        let table = NameTable::new();
        let mut objects = ObjectSet::new();
        let mut catalog = Dict::new();
        catalog.insert(Name::TYPE, Object::Name(table.intern(b"Catalog")));
        catalog.insert(Name::PAGES, Object::Ref(ObjRef::new(2, 0)));
        objects.insert(1, Object::Dict(catalog));
        let mut pages = Dict::new();
        pages.insert(Name::TYPE, Object::Name(table.intern(b"Pages")));
        pages.insert(Name::COUNT, Object::Int(0));
        pages.insert(Name::KIDS, Object::Array(Vec::new()));
        objects.insert(2, Object::Dict(pages));
        let last = 2 * (1 << 16) + 9;
        for num in 3..=last {
            objects.insert(num, Object::Int(i64::from(num) * 7));
        }
        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));

        let sealed = Encryption {
            user_password: "open".to_string(),
            owner_password: "owner".to_string(),
            permissions: -1,
            entropy: [9; 48],
        };
        for encryption in [None, Some(sealed)] {
            let options = WriteOptions {
                object_streams: true,
                encryption: encryption.clone(),
                ..WriteOptions::default()
            };
            let bytes = rewrite(&objects, &trailer, &options, &table);
            let key = crate::written_support::Key::Password("open");
            let handed: crate::written_support::Handed<'_> = match encryption {
                Some(_) => crate::written_support::Locked {
                    bytes: bytes.clone(),
                    key,
                }
                .into(),
                None => bytes.clone().into(),
            };
            let what = format!("packed, sealed: {}", encryption.is_some());
            let doc = crate::written_support::authored(&what, handed);
            for num in 3..=last {
                let read = doc.get(ObjRef::new(num, 0)).ok();
                let is = Object::Int(i64::from(num) * 7);
                assert_eq!(read.as_deref(), Some(&is), "{what}: object {num}");
            }
            // Three containers, the dictionary that seals them where there
            // is one, and the stream that places them all, a number after
            // another.
            let own = 3 + i64::from(encryption.is_some()) + 1;
            let size = doc.trailer().get_int(Name::SIZE);
            assert_eq!(size, Some(i64::from(last) + own + 1), "{what}");
            let containers = bytes.windows(7).filter(|at| at == b"/ObjStm");
            assert_eq!(containers.count(), 3, "{what}");
        }
    }

    /// The object an ordinary file has nothing of, what a linearized one says of its own
    /// layout (F.3.3), says nothing in a container either.
    #[test]
    fn a_layout_that_is_gone_is_not_packed() {
        let table = NameTable::new();
        let mut objects = ObjectSet::new();
        let catalog = [(Name::TYPE, Object::Name(table.intern(b"Catalog")))];
        objects.insert(1, Object::Dict(catalog.into_iter().collect()));
        let stale = [(table.intern(b"Linearized"), Object::Int(1))];
        objects.insert(2, Object::Dict(stale.into_iter().collect()));
        objects.insert(3, Object::Int(7));
        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(1, 0)));
        for syntax in [ObjectSyntax::Plain, ObjectSyntax::Compact] {
            for object_streams in [false, true] {
                let options = WriteOptions {
                    object_streams,
                    compress: true,
                    syntax,
                    ..WriteOptions::default()
                };
                let doc = crate::CosDocument::open(rewrite(&objects, &trailer, &options, &table));
                let doc = doc.expect("it opens");
                let read = |num| doc.get(ObjRef::new(num, 0)).expect("it is there");
                assert_eq!(*read(2), Object::Dict(Dict::new()), "{object_streams}");
                assert_eq!(*read(3), Object::Int(7), "{object_streams}");
            }
        }
    }

    /// Objects with the last numbers there are leave none after them, and what the write
    /// adds takes others: every object is in the file under its own number.
    #[test]
    fn what_a_write_adds_beside_the_last_numbers_has_its_own() {
        let table = Arc::new(NameTable::new());
        let named = |name: &[u8]| Object::Name(table.intern(name));
        let catalog = [
            (Name::TYPE, named(b"Catalog")),
            (Name::PAGES, Object::Ref(ObjRef::new(u32::MAX, 0))),
        ];
        let pages = [
            (Name::TYPE, named(b"Pages")),
            (Name::COUNT, Object::Int(0)),
            (Name::KIDS, Object::Array(Vec::new())),
        ];
        let mut objects = ObjectSet::new();
        objects.insert(3, Object::Dict(catalog.into_iter().collect()));
        objects.insert(u32::MAX - 1, Object::Int(5));
        objects.insert(u32::MAX, Object::Dict(pages.into_iter().collect()));
        let mut trailer = Dict::new();
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(3, 0)));

        let sealed = Encryption {
            user_password: "open".to_string(),
            owner_password: "owner".to_string(),
            permissions: -1,
            entropy: [9; 48],
        };
        for encryption in [None, Some(sealed)] {
            for object_streams in [false, true] {
                let options = WriteOptions {
                    object_streams,
                    encryption: encryption.clone(),
                    ..WriteOptions::default()
                };
                let mut files = vec![rewrite(&objects, &trailer, &options, &table)];
                if !object_streams {
                    let sink = SinkWriter::new(Vec::new(), &options, Arc::clone(&table));
                    let mut sink = sink.expect("nothing is refused");
                    for (num, entry) in objects.iter() {
                        sink.write(*num, entry).expect("a vector takes it");
                    }
                    files.push(sink.finish(&trailer).expect("a vector takes it"));
                }
                for bytes in files {
                    let handed: crate::written_support::Handed<'_> = match encryption {
                        Some(_) => crate::written_support::Locked {
                            bytes: bytes.clone(),
                            key: crate::written_support::Key::Password("open"),
                        }
                        .into(),
                        None => bytes.clone().into(),
                    };
                    let what = format!("{} {object_streams}", encryption.is_some());
                    let doc = crate::written_support::authored(&what, handed);
                    let read = |num| doc.get(ObjRef::new(num, 0)).expect("it is there");
                    assert_eq!(*read(u32::MAX - 1), Object::Int(5), "{what}");
                    let pages = read(u32::MAX);
                    let count = pages.as_dict().and_then(|pages| pages.get_int(Name::COUNT));
                    assert_eq!(count, Some(0), "{what}");
                    let size = doc.trailer().get_int(Name::SIZE);
                    assert_eq!(size, Some(i64::from(u32::MAX) + 1), "{what}");
                }
            }
        }
    }

    #[test]
    fn packing_is_off_by_default() {
        let table = NameTable::new();
        let mut objects = ObjectSet::new();
        objects.insert(1, Object::Int(1));
        let trailer = Dict::new();

        let bytes = rewrite(&objects, &trailer, &WriteOptions::default(), &table);
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("/ObjStm"));
        assert!(text.contains("\ntrailer\n"), "a classic table and trailer");
    }
}
