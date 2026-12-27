//! Serialising the edits: an incremental update or a whole rewrite.

use std::collections::{BTreeMap, HashSet};

use super::archival::Claim;
use super::{without, DocumentEditor};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::work::Work;
use crate::write::{self, KeptFilters, ObjectSet, StreamData, WriteMode, WriteOptions, Written};
use tinker_pdf_crypto::Permissions;
use tinker_pdf_filters::DeflateLevel;

/// Every indirect reference inside `value`, not following any, nested no
/// deeper than [`limits::MAX_NEST_DEPTH`].
pub(super) fn refs_in(value: &Object, out: &mut Vec<ObjRef>, depth: u32) {
    if depth > limits::MAX_NEST_DEPTH {
        return;
    }
    match value {
        Object::Ref(r) => out.push(*r),
        Object::Array(items) => {
            for item in items {
                refs_in(item, out, depth + 1);
            }
        }
        Object::Dict(dict) => {
            for (_, item) in dict.iter() {
                refs_in(item, out, depth + 1);
            }
        }
        Object::Stream(stream) => {
            for (_, item) in stream.dict.iter() {
                refs_in(item, out, depth + 1);
            }
        }
        _ => {}
    }
}

/// Every indirect reference inside an object, pushed onto `queue`.
fn references_of(object: &Object, queue: &mut Vec<ObjRef>) {
    match object {
        Object::Ref(r) => queue.push(*r),
        Object::Array(items) => {
            for item in items {
                references_of(item, queue);
            }
        }
        Object::Dict(dict) => {
            for (_, value) in dict.iter() {
                references_of(value, queue);
            }
        }
        Object::Stream(stream) => {
            for (_, value) in stream.dict.iter() {
                references_of(value, queue);
            }
        }
        _ => {}
    }
}

impl DocumentEditor {
    /// Every object a save of this editor reaches from `trailer`, reading each
    /// object as `pending` has it where it has it, and as the editor does
    /// otherwise — for an edit deciding what it may delete.
    ///
    /// The page order counts. A page [`DocumentEditor::insert_page`] or
    /// [`DocumentEditor::import_page`] put in it is in the document, though
    /// only a save writes it into `/Kids` ([`DocumentEditor::page_tree_updates`]),
    /// and a walk that read `/Kids` as the editor has it found that page, and
    /// everything it draws, nowhere — which is how sanitising once deleted an
    /// imported page's content. A page the order dropped is still found
    /// through the old `/Kids`, so the answer can hold more than a save keeps
    /// and never less: the safe side for a caller deciding what to delete.
    pub(super) fn reached(&self, trailer: &Dict, pending: &BTreeMap<u32, Object>) -> HashSet<u32> {
        let mut live = HashSet::new();
        let mut queue = Vec::new();
        for (_, value) in trailer.iter() {
            refs_in(value, &mut queue, 0);
        }
        if let Some(order) = &self.page_order {
            queue.extend(order.iter().copied());
        }
        while let Some(r) = queue.pop() {
            if !live.insert(r.num) {
                continue;
            }
            match pending.get(&r.num) {
                Some(object) => refs_in(object, &mut queue, 0),
                None => {
                    if let Ok(object) = Resolve::get(self, r) {
                        refs_in(&object, &mut queue, 0);
                    }
                }
            }
        }
        live
    }

    /// Keeps only the objects something reaches from the trailer.
    ///
    /// A mark from the trailer's own references, then a sweep. Without it a
    /// rewrite is a serializer rather than a rewrite: an object detached from
    /// the page tree is still written, still numbered, and still readable by
    /// anyone who scans the file rather than following it — which is how
    /// "deleted" content stays recoverable.
    fn reachable(&self, all: &ObjectSet, trailer: &Dict) -> ObjectSet {
        let mut live: HashSet<u32> = HashSet::new();
        let mut queue: Vec<ObjRef> = Vec::new();

        for (_, value) in trailer.iter() {
            references_of(value, &mut queue);
        }

        while let Some(r) = queue.pop() {
            if !live.insert(r.num) {
                continue;
            }
            let Some(entry) = all.get(r.num) else {
                continue;
            };
            let dict = match entry {
                Written::Object(object) => {
                    references_of(object, &mut queue);
                    continue;
                }
                Written::Stream(stream) => &stream.dict,
            };
            for (_, value) in dict.iter() {
                references_of(value, &mut queue);
            }
        }

        let mut kept = ObjectSet::new();
        for (num, entry) in all.iter() {
            if !live.contains(num) {
                continue;
            }
            match entry {
                Written::Object(object) => kept.insert(*num, object.clone()),
                Written::Stream(stream) => kept.insert_stream(*num, stream.clone()),
            }
        }
        kept
    }

    /// Whether a save with `options` would undo what encryption protects
    /// without being asked to, or with less authority than that takes — the
    /// two decisions `tpdf` used to make on its own, made here so that every
    /// surface can ask the same question.
    ///
    /// [`DocumentEditor::save`] does not ask it: a save returns bytes, and
    /// whether the save door itself refuses is a change to that door's
    /// contract, which the ROADMAP's CLI row leaves to the owner. This is the
    /// question, for a caller that wants the answer before it writes.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentEditor, SaveRefusal, WriteMode, WriteOptions};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
    /// # let document = CosDocument::open(std::fs::read(file)?)?;
    /// document.authenticate("open-sesame")?;
    /// let editor = DocumentEditor::new(Arc::new(document));
    /// // A rewrite that says nothing of encryption would be in the clear.
    /// let rewrite = WriteOptions::default();
    /// assert_eq!(editor.check_save(&rewrite), Err(SaveRefusal::WouldDecrypt));
    /// let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// assert_eq!(editor.check_save(&update), Ok(()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// - [`SaveRefusal::WouldDecrypt`] when the save is a rewrite asking for
    ///   no encryption of a document that is encrypted, or that anything was
    ///   copied into from an encrypted one — the rewrite drops `/Encrypt` and
    ///   writes the plaintext — or an incremental update of a document that
    ///   something was copied into from an encrypted one and that holds no
    ///   key that seals it. An update is sealed with the key the document
    ///   was opened with (7.6.2) and with nothing else:
    ///   [`WriteOptions::encryption`] is not read for one, so it seals
    ///   nothing there; a document that is not encrypted, or was opened
    ///   without its password, has no key; and a key whose `/StmF`, `/StrF` or
    ///   `/EFF` is `/Identity` passes those streams, strings or embedded files
    ///   through unchanged (7.6.5), as the document's own are stored, and so does an
    ///   AES method under a key AES does not take — `/AESV2` with a 40-bit
    ///   key gets a ten-byte one from Algorithm 1 (7.6.2) — which
    ///   [`tinker_pdf_crypto::FileKey::seals`] asks of the encryption itself. So
    ///   too an update with an embedded file, where the document encrypts those
    ///   for recipients that whoever opened it is none of (7.6.5, Table 27); and
    ///   any update of a document whose strings and streams its host decrypts
    ///   ([`crate::Unlocked::PerObject`]), which nothing here can encrypt;
    /// - [`SaveRefusal::OwnerAuthorityNeeded`] when the document is encrypted,
    ///   was opened with the user's authority, the owner withholds permissions
    ///   from that user (7.6.4.2, Table 22), and the save is a rewrite that
    ///   replaces the encryption — which lifts what the owner withheld. An
    ///   incremental update leaves the document's own `/Encrypt` standing,
    ///   whatever encryption it was asked for. Permissions are
    ///   advisory and this crate reports rather than enforces them
    ///   ([`crate::CosDocument::permissions`]); this is the one operation that
    ///   would erase them, and it honours them instead.
    ///
    /// Decrypting on purpose is [`DocumentEditor::check_decrypt`]'s question.
    pub fn check_save(&self, options: &WriteOptions) -> Result<(), SaveRefusal> {
        let encrypted = self.doc.is_encrypted();
        // Held to what `save_with` does, arm by arm.
        let would_decrypt = match options.mode {
            // A rewrite drops `/Encrypt` and is sealed with the encryption it
            // is asked for or with none, so replacing the document's own
            // encryption is the one place the owner's authority is needed.
            WriteMode::Rewrite => {
                if encrypted && options.encrypts() {
                    self.owner_authority()?;
                }
                !options.encrypts() && (encrypted || self.encrypted_source)
            }
            // An update is sealed with the key the document was opened with
            // and with nothing else: it reads no `WriteOptions::encryption`,
            // and with no key it writes in the clear. So it replaces no
            // encryption and lifts nothing the owner withheld, and what it
            // can write decrypted is only what was copied in — the
            // document's own objects it writes as they were read, which for
            // one opened without its password is still ciphertext. Counting
            // the encryption asked of an update as a seal, or the document's
            // `/Encrypt` as one whatever key it was opened with, answered
            // `Ok` to updates that wrote an encrypted source's plaintext; so
            // did counting any key as one, when a key whose stream or string
            // method is `/Identity` writes that half in the clear, and so did
            // counting any key whose methods are ciphers, when AES under a
            // key it does not take hands back what it was given.
            // And an update of a document its host decrypts has nobody to
            // encrypt it, so what it writes is in the clear in a file whose
            // every reader decrypts it.
            WriteMode::Incremental => {
                self.encrypted_source && !self.doc.file_key().is_some_and(|key| key.seals())
                    || self.doc.keeps_its_files_shut() && self.writes_a_file()
                    || self.doc.is_decrypted_by_its_host()
            }
        };
        if would_decrypt {
            return Err(SaveRefusal::WouldDecrypt);
        }
        Ok(())
    }

    /// Whether an embedded file stream is among what a save writes of this
    /// editor's own.
    fn writes_a_file(&self) -> bool {
        let names = self.doc.names_table();
        self.overlay.iter().any(|(_, written)| match written {
            Written::Stream(stream) => crate::embedded::is_file_stream(&stream.dict, names),
            Written::Object(_) => false,
        })
    }

    /// Has [`DocumentEditor::check_save`] count what was brought into this
    /// document as an encrypted one's, whose plaintext a save may write. An
    /// import from one is counted without this: it is for what comes by way of
    /// a document that is not encrypted itself, as a built one that a page of
    /// one is placed in ([`crate::DocumentBuilder::holds_encrypted`]), or that
    /// a caller read from one and wrote here.
    ///
    /// A rollback to before it was said undoes it.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     metadata, CosDocument, DocumentBuilder, DocumentEditor, SaveRefusal, WriteOptions,
    /// # };
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
    /// # let secret = CosDocument::open(std::fs::read(file)?)?;
    /// # secret.authenticate("open-sesame")?;
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// // What an encrypted document is called is written into one that is not.
    /// let title = metadata(&secret).title.unwrap_or_default();
    /// let _ = editor.set_title(&title);
    /// editor.note_encrypted_source();
    /// let saved = editor.check_save(&WriteOptions::default());
    /// assert_eq!(saved, Err(SaveRefusal::WouldDecrypt));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn note_encrypted_source(&mut self) {
        let _entry = self.enter("note_encrypted_source");
        self.encrypted_source = true;
    }

    /// Whether this document may be written decrypted on purpose: it is
    /// encrypted, and whoever opened it holds the owner's authority or was
    /// withheld nothing (7.6.4.2).
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentEditor, WriteOptions};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/permissions-noprint.pdf");
    /// # let file = std::fs::read(file)?;
    /// let open = |password: &str| -> Result<DocumentEditor, Box<dyn std::error::Error>> {
    ///     let document = CosDocument::open(file.clone())?;
    ///     document.authenticate(password)?;
    ///     Ok(DocumentEditor::new(Arc::new(document)))
    /// };
    /// assert!(open("user")?.check_decrypt().is_err(), "its owner has not allowed all of it");
    /// let editor = open("owner")?;
    /// editor.check_decrypt()?;
    /// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// assert!(!saved.is_encrypted());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`SaveRefusal::NotEncrypted`] for a document with nothing to decrypt,
    /// and [`SaveRefusal::OwnerAuthorityNeeded`] as
    /// [`DocumentEditor::check_save`] gives it: removing the encryption
    /// lifts what the owner withheld.
    pub fn check_decrypt(&self) -> Result<(), SaveRefusal> {
        if !self.doc.is_encrypted() {
            return Err(SaveRefusal::NotEncrypted);
        }
        self.owner_authority()
    }

    /// The owner's authority, or a user the owner withheld nothing from.
    fn owner_authority(&self) -> Result<(), SaveRefusal> {
        // `permissions()` answers "everything" for the owner, so nothing is
        // withheld exactly when the owner's authority is what opened it, or
        // the owner restricted the user in nothing.
        let permissions = self.doc.permissions();
        if withheld(permissions).is_empty() {
            Ok(())
        } else {
            Err(SaveRefusal::OwnerAuthorityNeeded { permissions })
        }
    }

    /// Saves the edits.
    ///
    /// An incremental save appends only what changed, leaving the original
    /// bytes untouched — the only way to modify a signed document without
    /// breaking the signature over it.
    ///
    /// Where nothing was edited it appends a section that changes nothing, but
    /// for a document rolled back to a revision ([`CosDocument::roll_back`]),
    /// whose own bytes are what there is to save.
    ///
    /// Where [`DocumentEditor::delete_page`] or [`DocumentEditor::keep_pages`]
    /// took a page out, nothing that is written leads to it. An item of the
    /// outline that went there is left out, those under it in its place; what
    /// a named destination, a link, a form field, an article, a structure
    /// element or an action says of the page goes, and so does each of them
    /// that has nothing left. Every object the document reaches is read for
    /// it. The editor itself keeps what it says of the page, which is as it
    /// was if it is put back.
    ///
    /// It writes what it is asked to: [`DocumentEditor::check_save`] is the
    /// question of whether that undoes an encryption. And it writes what there
    /// is: a document whose bytes have not all come is saved whole or not at
    /// all in [`DocumentEditor::if_arrived`].
    ///
    /// On an editor asked to count, the streams the serializer decodes count
    /// into its tally.
    ///
    /// [`CosDocument::roll_back`]: crate::CosDocument::roll_back
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, WriteMode, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..20 {
    /// #     builder.add_page(200.0, 100.0, |page| page.raw(&b"0 0 m 100 50 l S\n".repeat(50)));
    /// # }
    /// # let original = builder.finish();
    /// let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(original.clone())?));
    /// editor.rotate_page(0, 90);
    /// // What was there and the page that is changed, as a signature over the file asks.
    /// let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// let updated = editor.save(&update);
    /// assert!(updated.starts_with(&original));
    ///
    /// // Or the document written anew, and smaller.
    /// let small = WriteOptions { compress: true, ..WriteOptions::default() };
    /// assert!(editor.save(&small).len() < original.len());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn save(&self, options: &WriteOptions) -> Vec<u8> {
        self.save_counted(options, self.work.as_deref())
    }

    /// [`DocumentEditor::save`], counting the streams the serializer decodes
    /// — the contents it compares to deduplicate them — into `work` when the
    /// save is counting: a save asked for its stats over an editor that was
    /// not asked to count carries a tally of its own.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Work, WriteOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    /// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let work = Work::new();
    /// let options = WriteOptions { deduplicate_streams: true, ..WriteOptions::default() };
    /// let saved = editor.save_counted(&options, Some(&work));
    /// // There were no two streams to decode and hold against each other.
    /// assert_eq!(work.stats().streams_decoded, 0);
    /// assert_eq!(saved, editor.save(&options));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn save_counted(&self, options: &WriteOptions, work: Option<&Work>) -> Vec<u8> {
        self.save_undone(options, work, 0).0
    }

    /// [`DocumentEditor::save_counted`] of a save whose passes have undone
    /// filters of the document's streams that the writer leaves
    /// ([`WriteOptions::undo_filters`]), and so added `undone` bytes to the
    /// file, out of the [`limits::MAX_UNDONE_BYTES`] one save may add.
    ///
    /// Beside the file, each stream of it that has filters still which it was
    /// to be rid of, by its number in the document, with the reason. None of
    /// them fails the save: what cannot be undone is written as it was.
    ///
    /// Plumbing, for the crate that has the readers those filters take.
    #[doc(hidden)]
    #[must_use]
    pub fn save_undone(
        &self,
        options: &WriteOptions,
        work: Option<&Work>,
        undone: usize,
    ) -> (Vec<u8>, BTreeMap<u32, KeptFilters>) {
        self.save_as(options, None, work, undone)
    }

    /// [`DocumentEditor::save_undone`], of a rewrite that has the file say that it is of a
    /// profile where `claim` is one.
    pub(super) fn save_as(
        &self,
        options: &WriteOptions,
        claim: Option<&Claim<'_>>,
        work: Option<&Work>,
        undone: usize,
    ) -> (Vec<u8>, BTreeMap<u32, KeptFilters>) {
        let settled = self.to_be_saved(options);
        let editor = settled.as_ref().unwrap_or(self);
        let kept = write::Kept::default();
        let passes = write::Passes {
            work,
            undone,
            kept: Some(&kept),
        };
        let sealing = write::Sealing::from_options(options);
        let bytes = editor.save_with(options, sealing, passes, claim);
        (bytes, kept.into_streams())
    }

    /// This editor as a save with `options` writes it, where that is not as it is: without
    /// what the document says of pages that are gone
    /// ([`DocumentEditor::without_removed_pages`]), and in a linearized file with a page at
    /// one place alone ([`DocumentEditor::with_pages_apart`]).
    fn to_be_saved(&self, options: &WriteOptions) -> Option<DocumentEditor> {
        let settled = self.without_removed_pages();
        let is_linearized = options.linearize && options.mode == WriteMode::Rewrite;
        let editor = settled.as_ref().unwrap_or(self);
        let apart = is_linearized.then(|| editor.with_pages_apart()).flatten();
        apart.or(settled)
    }

    /// The update an incremental save of these edits appends, **alone**: the
    /// bytes [`DocumentEditor::save`] writes after the document's own under
    /// [`WriteMode::Incremental`], whatever `options.mode` says — the same
    /// objects, the same trailer and the same inherited encryption, with
    /// [`WriteOptions::compress`], [`WriteOptions::undo_filters`],
    /// [`WriteOptions::roles`], [`WriteOptions::syntax`],
    /// [`WriteOptions::armour`], [`WriteOptions::verbatim_metadata`],
    /// [`WriteOptions::identifier`] and [`WriteOptions::parallelism`] read as
    /// that save reads them.
    ///
    /// Every offset in it counts from the document's start, so the document's
    /// bytes followed by these are that save, byte for byte; and nothing of
    /// the document's own bytes is read or copied to write it — its length
    /// and its last byte are all an update needs ([`CosDocument::prefix`]),
    /// so a streamed document is not fetched for it. One that pages were
    /// taken out of is read for what names them, and one whose streams are
    /// changed by what they are for ([`WriteOptions::roles`]) for what does;
    /// an object whose bytes there are none of is left as it is.
    /// [`CosDocument::open_appended`] opens the document's bytes and these
    /// together without joining them.
    ///
    /// [`CosDocument::prefix`]: crate::CosDocument::prefix
    /// [`CosDocument::open_appended`]: crate::CosDocument::open_appended
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor, WriteOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..50 {
    /// #     builder.add_page(200.0, 100.0, |page| page.raw(&b"0 0 m 100 50 l S\n".repeat(50)));
    /// # }
    /// # let original = builder.finish();
    /// let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(original.clone())?));
    /// editor.rotate_page(0, 90);
    /// // What is to be sent to whoever has the document already.
    /// let update = editor.save_update(&WriteOptions::default());
    /// assert!(update.len() < 1000);
    /// let theirs = CosDocument::open_appended(original, update)?;
    /// assert_eq!(pages::at(&theirs, 0).map(|page| page.rotation), Some(90));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn save_update(&self, options: &WriteOptions) -> Vec<u8> {
        let settled = self.without_removed_pages();
        settled.as_ref().unwrap_or(self).update_section(options)
    }

    /// The update of this editor as it is ([`DocumentEditor::save_update`]),
    /// what it says of pages that are gone with it.
    pub(super) fn update_section(&self, options: &WriteOptions) -> Vec<u8> {
        if self.is_as_rolled_back() {
            return Vec::new();
        }
        let parts = self.update_to_write(options);
        let key = self.doc.file_key();
        let cipher = key.as_ref().map(|key| write::InheritedCipher { key });
        write::update_section_reserving(
            self.doc.prefix(),
            &parts.set,
            &parts.trailer,
            parts.previous,
            &write::UpdatePlan {
                names: self.doc.names_table(),
                codings: write::Codings::of_an_update(options, self.doc.names_table()),
                roles: parts.roles.as_ref(),
                metadata: parts.metadata(options, self.doc.names_table()),
                identifier: options.identifier,
                spelling: write::Spelling::of(options),
                crypt: cipher.as_ref().map(|c| c as &dyn write::ObjectCipher),
                enclosing: write::Enclosing::of_an_update(&self.doc),
                lookup: self,
                reserved: None,
                parallelism: options.parallelism,
                passes: write::Passes::counting(self.work.as_deref()),
                standing: &parts.standing,
            },
        )
        .0
    }

    /// What a save by `options` makes of `stream` before its cipher seals it:
    /// rid of its filters, coded and in digits, as they ask of a stream of a
    /// role they are of ([`WriteOptions::roles`]).
    ///
    /// Plumbing, for a pass of a save that measures what the save will write. A
    /// save makes nothing more of what this made.
    #[doc(hidden)]
    #[must_use]
    pub fn as_written(&self, stream: StreamData, options: &WriteOptions) -> StreamData {
        let names = self.doc.names_table();
        let enclosing = match options.mode {
            WriteMode::Rewrite => write::Enclosing::of_a_rewrite(options.encrypts()),
            WriteMode::Incremental => write::Enclosing::of_an_update(&self.doc),
        };
        write::Making {
            names,
            codings: write::Codings::of_a_stream(options, names),
            roles: None,
            metadata: None,
            spelling: write::Spelling::of(options),
            plainly: None,
            enclosing,
            lookup: self,
            passes: write::Passes::counting(self.work.as_deref()),
        }
        .alone(stream)
    }

    /// The numbers of the objects [`DocumentEditor::save_update`]'s section
    /// writes, ascending: every object this editor has put or written, every
    /// one it has deleted, each page-tree node a page operation rewrites and
    /// each object that said something of a page one took out — and, over a
    /// document the repair scanner rebuilt, each member of an object stream
    /// the section writes out, and the catalog it writes for a document that
    /// has none. They are the numbers a reopen over that section parses afresh
    /// ([`crate::CosDocument::reopen`]); object zero's free head, which its
    /// table also states, is not one.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..3 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// assert!(editor.changed_numbers().is_empty());
    /// let pages = editor.page_refs();
    /// editor.rotate_page(2, 90);
    /// editor.rotate_page(0, 90);
    /// assert_eq!(editor.changed_numbers(), [pages[0].num, pages[2].num]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn changed_numbers(&self) -> Vec<u32> {
        if self.is_as_rolled_back() {
            return Vec::new();
        }
        let settled = self.without_removed_pages();
        settled
            .as_ref()
            .unwrap_or(self)
            .update_parts()
            .set
            .numbers()
    }

    /// Whether an update of this editor is its document's bytes and nothing
    /// after them: it was rolled back to a revision, and nothing has been
    /// edited since.
    fn is_as_rolled_back(&self) -> bool {
        self.left_out.is_some() && !self.is_edited()
    }

    /// Saves the edits as a document **sealed to recipients** rather than to
    /// a password (ISO 32000-2 7.6.5): a rewrite whose `/Encrypt` is the
    /// public-key handler's, `/Recipients` the envelopes `sealed` carries, and
    /// whose strings and streams are encrypted under the key derived from
    /// them, exactly as a password-encrypted rewrite's are under its own.
    ///
    /// Beside [`DocumentEditor::save`] rather than inside
    /// [`WriteOptions`], for two reasons recorded in
    /// `docs/features/encryption.md`: `Encryption` is a struct its callers
    /// build by its fields, so a second scheme in it would break every one
    /// of them; and `save` has no error to return, where a sealed save has
    /// two that are the caller's to hear about. The sealing itself — every
    /// certificate read, every envelope written — happened in
    /// [`crate::PublicKeyEncryption::seal`], before this was called.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, EntropySource, PublicKeyEncryption,
    /// #     SealError, WriteMode, WriteOptions,
    /// # };
    /// # /// A certificate in DER, of a key too short for any other use.
    /// # const CERTIFICATE: &str = "\
    /// #     3081ce3081b8020107300d06092a864886f70d01010b050030133111300f06035504030c0841\
    /// #     2e20436c65726b301e170d3235303130313030303030305a170d333530313031303030303030\
    /// #     5a30133111300f06035504030c08412e20436c65726b305a300d06092a864886f70d01010105\
    /// #     000349003046024100ba5dd41a98d218d10538b469383d245084e55af16e1fdbcaf03dc168cf\
    /// #     6239351cd82da7c6b68dc0c7c8219494f1fedd4bdacc5be5f22399041973c24d5d0afb020103\
    /// #     300d06092a864886f70d01010b050003020000";
    /// # fn bytes(hex: &str) -> Vec<u8> {
    /// #     let pairs = (0..hex.len()).step_by(2).map(|at| &hex[at..at + 2]);
    /// #     pairs.map(|pair| u8::from_str_radix(pair, 16).unwrap()).collect()
    /// # }
    /// # struct Random;
    /// # impl EntropySource for Random {
    /// #     fn fill(&mut self, out: &mut [u8]) -> bool {
    /// #         out.fill(7);
    /// #         true
    /// #     }
    /// # }
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let certificates = [bytes(CERTIFICATE)];
    /// // `certificates` are those of the people who may open it, in DER.
    /// let sealed = PublicKeyEncryption::seal(&certificates, -4, &mut Random)?;
    /// let file = editor.save_sealed(&WriteOptions::default(), &sealed)?;
    /// let report = CosDocument::open(file)?.encryption().ok_or("not encrypted")?;
    /// assert_eq!(report.handler, "Adobe.PubSec");
    ///
    /// let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// assert_eq!(editor.save_sealed(&update, &sealed), Err(SealError::NotRewrite));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`crate::SealError::NotRewrite`] for an incremental save, and
    /// [`crate::SealError::PasswordAlsoRequested`] when
    /// [`WriteOptions::encryption`] or [`WriteOptions::legacy_encryption`] is
    /// set too.
    pub fn save_sealed(
        &self,
        options: &WriteOptions,
        sealed: &crate::pubsec::PublicKeyEncryption,
    ) -> Result<Vec<u8>, crate::pubsec::SealError> {
        if options.mode != WriteMode::Rewrite {
            return Err(crate::pubsec::SealError::NotRewrite);
        }
        if options.encrypts() {
            return Err(crate::pubsec::SealError::PasswordAlsoRequested);
        }
        let settled = self.to_be_saved(options);
        Ok(settled.as_ref().unwrap_or(self).save_with(
            options,
            Some(write::Sealing::PublicKey(sealed)),
            write::Passes::counting(self.work.as_deref()),
            None,
        ))
    }

    /// Whether `dict` is the dictionary of an object stream or of a cross-reference stream
    /// (7.5.7, 7.5.8). Those are how a file is written and nothing its document has: a save
    /// writes its own, and one that came with the file holds what lay in it as it was
    /// before any edit.
    pub(super) fn is_container(&self, dict: &Dict) -> bool {
        let kind = Resolve::resolve_key(self, dict, Name::TYPE);
        let kind = kind.as_name().and_then(|name| self.name_bytes(name));
        matches!(kind.as_deref(), Some(b"XRef" | b"ObjStm"))
    }

    /// Writes this editor as it is, what it says of pages that are gone with
    /// it: every door here takes that out first
    /// ([`DocumentEditor::without_removed_pages`]).
    fn save_with(
        &self,
        options: &WriteOptions,
        sealing: Option<write::Sealing<'_>>,
        passes: write::Passes<'_>,
        claim: Option<&Claim<'_>>,
    ) -> Vec<u8> {
        match options.mode {
            WriteMode::Incremental if self.is_as_rolled_back() => self.doc.bytes().to_vec(),
            WriteMode::Incremental => {
                // With every entry removed here written as null, so an earlier
                // revision's trailer does not bring it back; over a document
                // the repair scanner rebuilt, the section states every object
                // and chains to nothing (`update_parts`).
                let parts = self.update_to_write(options);
                // 7.6.2: the update is sealed with the key the document was
                // opened with, because it appends into a file whose /Encrypt
                // still stands. An unencrypted document, or one never
                // authenticated, has no key and writes in the clear as before;
                // a key whose stream or string method is `/Identity` writes
                // that half in the clear, as the file stores its own
                // (`check_save` names what that writes of an import).
                let key = self.doc.file_key();
                let cipher = key.as_ref().map(|key| write::InheritedCipher { key });
                write::incremental_update_reserving(
                    self.doc.bytes(),
                    &parts.set,
                    &parts.trailer,
                    parts.previous,
                    &write::UpdatePlan {
                        names: self.doc.names_table(),
                        codings: write::Codings::of_an_update(options, self.doc.names_table()),
                        roles: parts.roles.as_ref(),
                        metadata: parts.metadata(options, self.doc.names_table()),
                        identifier: options.identifier,
                        spelling: write::Spelling::of(options),
                        crypt: cipher.as_ref().map(|c| c as &dyn write::ObjectCipher),
                        enclosing: write::Enclosing::of_an_update(&self.doc),
                        lookup: self,
                        reserved: None,
                        parallelism: options.parallelism,
                        passes,
                        standing: &parts.standing,
                    },
                )
                .0
            }
            WriteMode::Rewrite => {
                // 7.6.1: a rewrite decrypts on the way through — `stream_raw`
                // hands back plaintext once a decryptor is installed, and the
                // strings were decrypted when they were parsed. So the output
                // is a plaintext file, and carrying `/Encrypt` forward would
                // advertise encryption over it: every reader would then try to
                // decrypt bytes that are already clear and get garbage.
                //
                // Encrypt-on-save is a separate, unbuilt feature. Until it
                // exists, writing a readable file is the honest outcome, and
                // it is what `WriteOptions::encryption` will replace.
                let encrypt = self.intern(b"Encrypt");
                let mut trailer = without(&self.written_trailer(), encrypt);
                let encrypt_num = self.doc.trailer().get_ref(encrypt).map(|r| r.num);

                // A rewrite must carry everything, not only the changes.
                //
                // Over the object numbers the document **has**, not over the
                // range its numbering allows. This walked `1..=max_object_
                // number()`, which is the same thing for almost every file and
                // two thousand million lookups for
                // `pdfjs/test/pdfs/bug1980958.pdf` — 219 bytes, four objects,
                // the last of them numbered `i32::MAX`. A save over it had not
                // returned after three minutes. The reader was hardened
                // against exactly this shape years ago (`limits::MAX_XREF_
                // SLOTS`, dense below the cap and a map above it); the editor
                // never was, and nothing noticed because the corpus runner
                // reads a hang as a slow file.
                //
                // `XrefTable::iter` yields ascending object numbers across
                // both halves of that table, so the objects are visited in the
                // same order as before and the bytes a rewrite produces are
                // unchanged for every file whose numbering is dense.
                //
                // Everything but the streams the file was written in: what an
                // edit changed or deleted lies in them as it was.
                let containers: HashSet<u32> = self
                    .doc
                    .xref()
                    .iter()
                    .filter_map(|(_, entry)| match entry {
                        crate::XrefEntry::InStream { stream_num, .. } => Some(stream_num),
                        _ => None,
                    })
                    .collect();
                let mut all = ObjectSet::new();
                for (num, _) in self.doc.xref().iter() {
                    if num == 0 {
                        // Object zero is the head of the free list, never a
                        // real object; the old range started at one.
                        continue;
                    }
                    let r = ObjRef::new(num, 0);
                    if self.deleted.contains(&num) || containers.contains(&num) {
                        continue;
                    }
                    // The encryption dictionary itself goes with the entry
                    // that named it; left behind it is an orphan describing a
                    // scheme the file no longer uses.
                    if encrypt_num == Some(num) {
                        continue;
                    }
                    match self.overlay.get(&num) {
                        // Written below.
                        Some(_) => {}
                        None => {
                            if let Ok(object) = self.doc.get(r) {
                                if matches!(object.as_ref(), Object::Null) {
                                    continue;
                                }
                                // A stream must carry its data, which the
                                // parsed object does not hold.
                                if let Object::Stream(stream) = object.as_ref() {
                                    if self.is_container(&stream.dict) {
                                        continue;
                                    }
                                    if let Ok(data) = self.doc.stream_raw(r) {
                                        all.insert_stream(
                                            num,
                                            StreamData {
                                                dict: stream.dict.clone(),
                                                data,
                                            },
                                        );
                                        continue;
                                    }
                                }
                                all.insert(num, (*object).clone());
                            }
                        }
                    }
                }
                // An edit of every stream puts those back as well. What it adds is the
                // document's own, whatever that says it is.
                let is_left = |num: u32, dict: &Dict| {
                    self.is_container(dict) && self.doc.xref().get(num).is_some()
                };
                for (num, entry) in self.overlay.iter() {
                    match entry {
                        Written::Stream(stream) if is_left(num, &stream.dict) => {}
                        Written::Object(object) => all.insert(num, object.clone()),
                        Written::Stream(stream) => all.insert_stream(num, stream.clone()),
                    }
                }
                // The page tree as it was reordered, which `update_parts` folds
                // into the set an update writes: left out of either, that save
                // would drop every page operation, keeping the original /Kids.
                for (num, object) in self.page_tree_updates() {
                    all.insert(num, object);
                }
                self.catalog_stated(&mut all, &mut trailer, &mut Vec::new());
                // Before what nothing leads to goes, for what the claim is put in place of
                // may be led to by nothing else.
                if let Some(claim) = claim {
                    self.state_claim(&mut all, &mut trailer, claim);
                }
                if options.garbage_collect {
                    all = self.reachable(&all, &trailer);
                }
                if claim.is_some() {
                    self.leave_filters(&mut all, options.effort);
                }
                if options.deduplicate_streams {
                    let names = self.doc.names_table();
                    let catalog = write::catalog(&all, &trailer);
                    let metadata = write::Metadata::of(options, &all, catalog, names);
                    let content = |num: u32, stream: &StreamData| {
                        let is_left = |metadata: write::Metadata<'_>| {
                            metadata.takes(num, &stream.dict, names)
                        };
                        match metadata.is_some_and(is_left) {
                            true => crate::dedup::Content::Stored(stream.data.clone()),
                            false => self.dedup_content(num, stream, passes.work),
                        }
                    };
                    let (merged, redirected, _) = crate::dedup::deduplicate(
                        &all,
                        &trailer,
                        self.doc.names_table(),
                        &content,
                        &tinker_pdf_filters::xxh64,
                    );
                    all = merged;
                    trailer = redirected;
                }
                let catalog = write::catalog(&all, &trailer).cloned();
                self.state_metadata(&mut all, &trailer, catalog.as_ref(), options);
                if options.keep_object_streams {
                    self.state_object_streams(&mut all);
                }
                if options.original_numbers {
                    for num in all.numbers() {
                        if let Some(was) = write::Lookup::original(self, num) {
                            all.state_original(num, was);
                        }
                    }
                }
                let version = self.version_of_a_rewrite(&mut all, &mut trailer, options.version);
                let options = &WriteOptions {
                    version,
                    ..options.clone()
                };
                write::rewrite_sealed(
                    &all,
                    &trailer,
                    options,
                    self.doc.names_table(),
                    sealing,
                    passes,
                )
            }
        }
    }

    /// A stream's content as stream deduplication compares it: decoded
    /// through its whole `/Filter` chain when that is exact
    /// ([`CosDocument::decode_exact`]), and its stored bytes when it is not.
    ///
    /// Asked only of a stream whose dictionary another shares under a
    /// different encoding, and of each at most once a save (ruling 23): a
    /// byte-identical copy is merged without asking.
    fn dedup_content(
        &self,
        num: u32,
        stream: &StreamData,
        work: Option<&Work>,
    ) -> crate::dedup::Content {
        use crate::dedup::Content;
        // Keyed as the rewrite reads the object, at generation zero.
        let r = ObjRef::new(num, 0);
        match self.doc.decode_exact(&stream.data, &stream.dict, r, work) {
            Some(decoded) => Content::Decoded(decoded),
            None => Content::Stored(stream.data.clone()),
        }
    }

    /// What an incremental update of these edits writes, the objects it
    /// states where they lie, and the cross-reference section it chains to.
    ///
    /// Every incremental path takes it — [`DocumentEditor::save`],
    /// [`DocumentEditor::save_update`] and the signer's — so the three write
    /// one section.
    ///
    /// An update chains to the document's newest section, which states every
    /// object the update does not write (7.5.6). A document the repair
    /// scanner rebuilt has no section that does: its objects are where the
    /// scan found them, and whatever tables it was opened over were
    /// discarded. Chained to one of those, or to nothing, an update stating
    /// only what changed leaves every other object unreachable, so a filled
    /// form reopens with its catalog and none of its pages. Its section is
    /// then the file's only table and states every object (7.5.4): each one
    /// the scan found in the document's own bytes where it lies, under the
    /// generation its header gives, and each member of an object stream,
    /// which a classic table cannot place, written into the update; it names
    /// no `/Prev`, and it gives a document that has no catalog one
    /// ([`DocumentEditor::catalog_stated`]), since no earlier table places a
    /// root for it.
    fn update_parts(&self) -> UpdateParts {
        let mut set = self.changed_set();
        let mut trailer = self.update_trailer();
        if self.doc.ladder_level() != crate::LadderLevel::Rescan {
            return UpdateParts {
                set,
                standing: Vec::new(),
                previous: self.doc.last_startxref(),
                trailer,
                roles: None,
                catalog: None,
            };
        }
        let mut standing = Vec::new();
        for (num, entry) in self.doc.xref().iter() {
            if num == 0 || set.get(num).is_some() {
                continue;
            }
            match entry {
                crate::XrefEntry::Offset { offset, gen } => {
                    standing.push(write::Standing { num, offset, gen })
                }
                crate::XrefEntry::InStream { .. } => {
                    if let Ok(object) = self.doc.get(ObjRef::new(num, 0)) {
                        if !matches!(object.as_ref(), Object::Null) {
                            set.insert(num, (*object).clone());
                        }
                    }
                }
                crate::XrefEntry::Free { .. } => {}
            }
        }
        self.catalog_stated(&mut set, &mut trailer, &mut standing);
        UpdateParts {
            set,
            standing,
            previous: 0,
            trailer,
            roles: None,
            catalog: None,
        }
    }

    /// [`DocumentEditor::update_parts`], with no stream among them that the
    /// document would have to say more of itself for
    /// ([`DocumentEditor::without_extension`]), and what of them each stream is
    /// for where `options` ask.
    pub(super) fn update_to_write(&self, options: &WriteOptions) -> UpdateParts {
        let mut parts = self.update_parts();
        self.without_extension(&mut parts.set, options.effort);
        parts.roles = self.roles_in(&parts.set, options);
        if options.verbatim_metadata {
            parts.catalog = self.catalog();
            let UpdateParts {
                set,
                trailer,
                catalog,
                ..
            } = &mut parts;
            self.state_metadata(set, trailer, catalog.as_ref(), options);
        }
        parts
    }

    /// Has `set`, what a save by `options` writes under `trailer`, keep the
    /// text that the dictionaries of the document's metadata came with, where
    /// the save leaves metadata as it is ([`WriteOptions::verbatim_metadata`]).
    fn state_metadata(
        &self,
        set: &mut ObjectSet,
        trailer: &Dict,
        catalog: Option<&Dict>,
        options: &WriteOptions,
    ) {
        let names = self.doc.names_table();
        let holders = write::Metadata::of(options, set, catalog, names)
            .map(|metadata| write::holders(set, trailer, &metadata, names));
        for num in holders.into_iter().flatten() {
            if let Some(stated) = self.doc.stated(num) {
                set.state(num, stated);
            }
        }
    }

    /// The version of PDF that a rewrite of `set` under `trailer` declares, which was asked for
    /// `asked`: that one, and the one the document says it is of where that is later (7.5.2,
    /// 7.7.2). What the later version brought is in the file still, and its text strings are
    /// encoded for it. The catalog's own `/Version` is no earlier then, where it has one.
    fn version_of_a_rewrite(
        &self,
        set: &mut ObjectSet,
        trailer: &mut Dict,
        asked: (u8, u8),
    ) -> (u8, u8) {
        let stated = crate::outline::stated_version(self);
        let Some(version) = stated.filter(|stated| *stated > asked) else {
            return asked;
        };
        let names = self.doc.names_table();
        let catalog = write::catalog(set, trailer);
        let raised =
            catalog.and_then(|catalog| write::coding::raised_to(catalog, version, set, names));
        if let Some(catalog) = raised.map(Object::Dict) {
            match trailer.get_ref(Name::ROOT) {
                Some(root) => set.insert(root.num, catalog),
                None => {
                    trailer.insert(Name::ROOT, catalog);
                }
            }
        }
        version
    }

    /// Has `set`, what a rewrite of this document writes, say which object stream each of
    /// them lies in there, where it lies in one ([`WriteOptions::keep_object_streams`]).
    /// An object is known by its number, whatever an edit has made of it.
    fn state_object_streams(&self, set: &mut ObjectSet) {
        for num in set.numbers() {
            let entry = self.doc.xref().get(num);
            if let Some(crate::XrefEntry::InStream { stream_num, idx }) = entry {
                let place = write::CameIn {
                    stream: stream_num,
                    index: idx,
                };
                set.state_came_in(num, place);
            }
        }
    }

    /// What the streams of `set` are for, objects of this document as an update
    /// by `options` writes them, where that is not of every role: by what names
    /// them, among them or among the rest of the document, which is read for it.
    fn roles_in(&self, set: &ObjectSet, options: &WriteOptions) -> Option<write::Roles> {
        let mut roles = write::Roles::unread(options)?;
        let mut entries = set.iter();
        if entries.any(|(_, entry)| matches!(entry, Written::Stream(_))) {
            let names = self.doc.names_table();
            roles.read_set(set, names);
            for (num, _) in self.doc.xref().iter() {
                if set.get(num).is_some() || self.deleted.contains(&num) {
                    continue;
                }
                if let Ok(object) = self.doc.get(ObjRef::new(num, 0)) {
                    roles.read(&object, names);
                }
            }
        }
        Some(roles)
    }

    /// Codes with Flate each stream of `set` that came with the filter of an extension
    /// the document does not declare, as a page brought from one that does has them.
    ///
    /// An update cannot declare the extension itself: it follows a header it cannot
    /// raise, and 7.12.3 has the version an extension extends no later than the
    /// header's. A stream whose filters do not undo whole is written as it came.
    fn without_extension(&self, set: &mut ObjectSet, effort: DeflateLevel) {
        let names = &self.doc.names.table;
        let declared = |catalog: Dict| write::coding::declares(&catalog, names);
        if !self.catalog().is_some_and(declared) {
            self.put_behind_flate(set, &[write::coding::FILTER], effort);
        }
    }

    /// Has each stream of `set` that is behind one of the filters `named` behind Flate instead,
    /// coded with `effort`: every byte of it is the same. One whose filters do not undo whole is
    /// written as it came.
    pub(super) fn put_behind_flate(
        &self,
        set: &mut ObjectSet,
        named: &[&[u8]],
        effort: DeflateLevel,
    ) {
        let names = &self.doc.names.table;
        if named.iter().all(|name| names.lookup(name).is_none()) {
            return;
        }
        // A chain that is an object of its own is read once, however many streams
        // name it.
        let mut shared: BTreeMap<u32, bool> = BTreeMap::new();
        let is = |filter: &Object| {
            let filter = self.made_direct(filter, 1);
            write::coding::is_among(&filter, named, names)
        };
        let mut is_behind = |filter: &Object| match filter {
            Object::Ref(chain) => *shared.entry(chain.num).or_insert_with(|| is(filter)),
            _ => is(filter),
        };
        let coded: Vec<u32> = set
            .iter()
            .filter(|(_, entry)| match entry {
                Written::Stream(stream) => {
                    stream.dict.get(Name::FILTER).is_some_and(&mut is_behind)
                }
                Written::Object(_) => false,
            })
            .map(|(num, _)| *num)
            .collect();
        for num in coded {
            let Some(Written::Stream(stream)) = set.get(num) else {
                continue;
            };
            let dict = self.with_direct_filters(&stream.dict);
            let plain = write::coding::behind_flate(stream, &dict, named, &self.doc, effort);
            if let Some(plain) = plain {
                set.insert_stream(num, plain);
            }
        }
    }

    /// Gives a save of a document that has no catalog one of its own: an
    /// empty document's, `<< /Type /Catalog /Pages p >>` over a page tree of
    /// no pages, named by the trailer's `/Root`.
    ///
    /// The trailer and the table under it are the writer's (Table 15: `/Root`
    /// is required, an indirect reference to the catalog, and 7.7.2's catalog
    /// names its page tree). A document has no catalog when its trailer names
    /// no root, or names one it reads as null (7.3.10): no object at the
    /// number, which is what a damaged file whose catalog's header the scan
    /// could not read leaves, or a null one. Written as it stands, such a
    /// trailer names nothing the table places, and a reader finds no catalog
    /// through it and rescans the file. The catalog written in its place says
    /// what the document says — that it has no pages — at the number the
    /// trailer names where it names one under generation zero, and at new
    /// numbers otherwise. A root the document reads as anything else is its
    /// own catalog, whatever that says about itself, and is copied through.
    ///
    /// `set` is what the save writes and `standing` what it states where it
    /// lies, the row of a root it replaces among them.
    fn catalog_stated(
        &self,
        set: &mut ObjectSet,
        trailer: &mut Dict,
        standing: &mut Vec<write::Standing>,
    ) {
        let named = match trailer.get(Name::ROOT) {
            Some(Object::Dict(_)) => return,
            Some(Object::Ref(root)) => Some(*root),
            _ => None,
        };
        if let Some(root) = named {
            let written = match set.get(root.num) {
                Some(Written::Object(Object::Null)) => false,
                Some(_) => true,
                None => {
                    standing.iter().any(|row| row.num == root.num)
                        && self
                            .doc
                            .get(root)
                            .is_ok_and(|object| !matches!(object.as_ref(), Object::Null))
                }
            };
            if written {
                return;
            }
        }
        // Above every number the document, the save and this editor's
        // allocations use: a signature's dictionary is allocated and
        // written by the signer, outside `set`, and what is deleted may be a
        // number that no object has.
        let unused = crate::xref::unused_past(set.max_number(), self.next);
        let catalog = match named {
            Some(root) if root.num > 0 && root.gen == 0 => root.num,
            _ => unused,
        };
        let pages = if catalog == unused {
            unused.saturating_add(1)
        } else {
            unused
        };
        let mut tree = Dict::new();
        tree.insert(Name::TYPE, Object::Name(Name::PAGES));
        tree.insert(Name::KIDS, Object::Array(Vec::new()));
        tree.insert(Name::COUNT, Object::Int(0));
        let mut root = Dict::new();
        root.insert(Name::TYPE, Object::Name(self.intern(b"Catalog")));
        root.insert(Name::PAGES, Object::Ref(ObjRef::new(pages, 0)));
        set.insert(catalog, Object::Dict(root));
        set.insert(pages, Object::Dict(tree));
        standing.retain(|row| row.num != catalog && row.num != pages);
        trailer.insert(Name::ROOT, Object::Ref(ObjRef::new(catalog, 0)));
    }

    /// The overlay, deletions and page-tree rewrites as one object set.
    ///
    /// Factored out of [`DocumentEditor::save`] so that signing writes exactly
    /// the same objects an ordinary incremental save would, rather than a
    /// second assembly of them that could drift.
    pub(super) fn changed_set(&self) -> ObjectSet {
        let mut set = ObjectSet::new();
        for (num, entry) in self.overlay.iter() {
            match entry {
                Written::Object(object) => set.insert(num, object.clone()),
                Written::Stream(stream) => set.insert_stream(num, stream.clone()),
            }
        }
        for num in self.deleted.iter() {
            set.insert(num, Object::Null);
        }
        for (num, object) in &self.page_tree_updates() {
            set.insert(*num, object.clone());
        }
        set
    }
}

/// What an incremental update writes ([`DocumentEditor::update_parts`]).
pub(super) struct UpdateParts {
    /// The objects the section writes.
    pub(super) set: ObjectSet,
    /// The objects it states where they lie in the document's bytes.
    pub(super) standing: Vec<write::Standing>,
    /// The section it chains to through `/Prev`, zero for none.
    pub(super) previous: u64,
    /// Its trailer.
    pub(super) trailer: Dict,
    /// What the streams among them are for, where the save asks.
    pub(super) roles: Option<write::Roles>,
    /// The document's catalog, where the save asks which of them are metadata.
    catalog: Option<Dict>,
}

impl UpdateParts {
    /// What of the document's metadata a save by `options` leaves as it is.
    pub(super) fn metadata<'a>(
        &'a self,
        options: &WriteOptions,
        names: &crate::NameTable,
    ) -> Option<write::Metadata<'a>> {
        write::Metadata::of(options, &self.set, self.catalog.as_ref(), names)
    }
}

#[cfg(test)]
mod gc_tests {
    use std::sync::Arc;

    use super::*;
    use crate::build::DocumentBuilder;
    use crate::doc::CosDocument;
    use crate::pages;
    use crate::written_support::authored;

    fn document_with_orphan() -> (Arc<CosDocument>, ObjRef) {
        let mut builder = DocumentBuilder::new();
        builder.add_page(100.0, 100.0, |page| {
            page.fill_rect(0.0, 0.0, 10.0, 10.0, 0.0);
        });
        let doc = Arc::new(authored("a filled square", builder.finish()));

        let mut editor = DocumentEditor::new(Arc::clone(&doc));
        let orphan = editor.allocate();
        editor.put_stream(
            orphan,
            StreamData {
                dict: Dict::new(),
                data: b"THIS-IS-UNREFERENCED".to_vec(),
            },
        );
        let saved = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        (
            Arc::new(authored("a filled square and an orphan", saved)),
            orphan,
        )
    }

    /// The default is unchanged: a rewrite serializes everything, which is
    /// what callers that overwrite objects in place depend on.
    #[test]
    fn a_rewrite_keeps_orphans_by_default() {
        let (doc, orphan) = document_with_orphan();
        let editor = DocumentEditor::new(Arc::clone(&doc));
        let saved = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        authored("an orphan rewritten", &saved);
        let text = String::from_utf8_lossy(&saved).into_owned();
        assert!(
            text.contains("THIS-IS-UNREFERENCED"),
            "orphan {orphan:?} kept"
        );
    }

    /// With collection on, nothing the trailer cannot reach survives. An
    /// object detached from the page tree is still readable by anyone who
    /// scans the file rather than following it.
    #[test]
    fn collection_drops_what_nothing_references() {
        let (doc, _) = document_with_orphan();
        let editor = DocumentEditor::new(Arc::clone(&doc));
        let saved = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            garbage_collect: true,
            ..WriteOptions::default()
        });
        authored("an orphan collected", &saved);

        let text = String::from_utf8_lossy(&saved).into_owned();
        assert!(
            !text.contains("THIS-IS-UNREFERENCED"),
            "the orphan survived collection"
        );

        // And the document is still whole.
        let reopened = CosDocument::open(saved).expect("it reopens");
        let pages = pages::collect(&reopened);
        assert_eq!(pages.len(), 1);
        assert!(!pages::content_bytes(&reopened, &pages[0]).is_empty());
    }

    /// Collection must follow references through arrays and nested
    /// dictionaries, not only through the trailer's direct entries.
    #[test]
    fn collection_follows_references_through_nesting() {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        builder.add_page(100.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, "reachable");
        });
        let doc = Arc::new(authored("a line of text", builder.finish()));

        let editor = DocumentEditor::new(Arc::clone(&doc));
        let saved = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            garbage_collect: true,
            ..WriteOptions::default()
        });
        authored("a line of text collected", &saved);

        let reopened = CosDocument::open(saved).expect("it reopens");
        let pages = pages::collect(&reopened);
        assert_eq!(pages.len(), 1, "the page tree survived");
        // The font is reached only through the page's /Resources /Font.
        let resources = pages[0].resources.as_ref().expect("resources survived");
        let fonts = reopened.resolve_key(resources, reopened.intern(b"Font"));
        assert!(
            fonts.as_dict().is_some_and(|d| !d.is_empty()),
            "a font reached through two levels of nesting was collected"
        );
    }
}

/// Why [`DocumentEditor::check_save`] or [`DocumentEditor::check_decrypt`]
/// answers no.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentEditor, SaveRefusal};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/permissions-noprint.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// // Opened with the password that lets somebody read a document and not print it.
/// document.authenticate("user")?;
/// let editor = DocumentEditor::new(Arc::new(document));
/// let Err(refusal) = editor.check_decrypt() else {
///     return Err("its owner withholds nothing".into());
/// };
/// assert!(matches!(refusal, SaveRefusal::OwnerAuthorityNeeded { .. }));
/// assert!(refusal.withheld().contains(&"print"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveRefusal {
    /// The save would write an encrypted document's plaintext — or what was
    /// copied in from one — with no encryption, without being asked to
    /// decrypt.
    ///
    /// Remedy: give the save an encryption (`WriteOptions::encryption`). Where
    /// it is to be decrypted, ask `DocumentEditor::check_decrypt` first.
    WouldDecrypt,
    /// The save would replace or remove the encryption of a document opened
    /// with the user's authority, from whom the owner withholds permissions:
    /// `permissions` is what the user holds, and [`SaveRefusal::withheld`]
    /// names the rest.
    ///
    /// Remedy: authenticate with the owner's password.
    OwnerAuthorityNeeded {
        /// The permissions the user holds (Table 22).
        permissions: Permissions,
    },
    /// [`DocumentEditor::check_decrypt`] on a document that is not
    /// encrypted.
    ///
    /// Remedy: none is needed: there is nothing to decrypt.
    NotEncrypted,
}

impl SaveRefusal {
    /// The Table 22 permissions the owner withholds, by name, in the
    /// table's order; empty for every other refusal.
    #[must_use]
    pub fn withheld(&self) -> Vec<&'static str> {
        match self {
            SaveRefusal::OwnerAuthorityNeeded { permissions } => withheld(*permissions),
            _ => Vec::new(),
        }
    }
}

impl std::fmt::Display for SaveRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveRefusal::WouldDecrypt => f.write_str(
                "the save would write an encrypted document decrypted without being asked to",
            ),
            SaveRefusal::OwnerAuthorityNeeded { .. } => write!(
                f,
                "opened as its user, from whom the owner withholds {}; changing the \
                 encryption would lift that, so it needs the owner password",
                self.withheld().join(", ")
            ),
            SaveRefusal::NotEncrypted => f.write_str("the document is not encrypted"),
        }
    }
}

impl std::error::Error for SaveRefusal {}

/// Every named bit of Table 22 a set of permissions does not grant.
fn withheld(p: Permissions) -> Vec<&'static str> {
    [
        ("print", p.print()),
        ("modify", p.modify()),
        ("copy", p.copy()),
        ("annotate", p.annotate()),
        ("fill forms", p.fill_forms()),
        ("extract for accessibility", p.accessibility()),
        ("assemble", p.assemble()),
        ("print at high resolution", p.print_high_res()),
    ]
    .into_iter()
    .filter(|(_, granted)| !granted)
    .map(|(name, _)| name)
    .collect()
}
