//! A journal as a file, kept beside the document it is of, and an editor that goes on from
//! one.
//!
//! [`DocumentEditor::save_journal`] writes where an editor stands and every state it can be
//! undone to and done again to, and [`DocumentEditor::resume`] makes that editor of it
//! again. A journal belongs to bytes, not to a name: it says how many there are and their
//! digest, and is refused beside any others.
//!
//! **What it belongs to is the file the editor was opened over, or an update of that**
//! ([`crate::WriteMode::Incremental`]). Every state is of changes to that file, and an
//! update has the whole of it in front, so an editor that resumes stands over the very
//! bytes the first one did, and undoes to the same saves. A rewrite holds nothing of what
//! there was, so a journal cannot go back from one, and is not written for one.
//!
//! **In the file** is a head, and then the states. The head is [`MARK`], whose last byte is
//! the version of all of this; whether the states are sealed; how many bytes the document
//! has, with their SHA-256; how many of the first of them are the file the editor was over,
//! and how many bytes of a longer one that left out ([`CosDocument::roll_back`]); and a
//! digest of all of this and of the states. The states are the first of them as what it
//! changed of the file, and after each operation's name what it changed of the one before.
//! A value that two states share is there once, and a number that is counted is in groups of
//! seven bits, the lowest first.
//!
//! **It is sealed as its document is.** What an encrypted document holds is read in the
//! clear, and so is in the states; there they are encrypted (AES-256 in CBC mode) under a
//! key that is derived from the document's own, and the digest is one that cannot be made
//! without that key (HMAC). The vector the cipher begins with is that digest, so one journal
//! is always the same file, and two that differ in anything begin otherwise.
//!
//! **What is read back is not believed.** Whoever gives the document may have given the
//! journal. An object is read within the bounds the parser reads one of a document within,
//! the numbers an editor is to hand out are past every one the document uses, and what it
//! all takes in memory beside its own bytes is bounded ([`limits::MAX_JOURNAL_STRUCTURE`]).
//! What it says of the pages and of the looks of annotations is taken as what a document
//! says of them is: an editor goes by it, and finds what there is. Every other file is a
//! [`JournalError`].

use std::any::Any;
use std::collections::hash_map::Entry as Slot;
use std::collections::HashMap;
use std::sync::Arc;

use tinker_pdf_crypto::handler::constant_time_eq;
use tinker_pdf_crypto::sha2::{hmac_sha256, sha256, Sha256};
use tinker_pdf_crypto::{aes, FileKey};

use super::super::shared::{Part, Shared, COUNTS};
use super::{Entry, Kept};
use crate::doc::CosDocument;
use crate::edit::{DocumentEditor, EditCheckpoint};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::write::{StreamData, Written};

/// What a journal's file begins with. The last byte is its version.
const MARK: &[u8; 16] = b"tinker-journal\n\x01";

/// How many bytes the head has: [`MARK`], whether the states are sealed, the length of the
/// document and its digest, how much of it the editor was over and what that left out, and
/// the digest of it all.
const HEAD: usize = 16 + 1 + 8 + 32 + 8 + 8 + 32;

/// Why a journal is not written or not read.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, JournalError, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let file = builder.finish();
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(file.clone())?));
/// editor.keep_journal();
/// editor.rotate_page(0, 90);
/// assert!(editor.save_journal(&file).is_ok());
/// // A rewrite holds nothing of what there was, so there is no going back from one.
/// let rewritten = editor.save(&WriteOptions::default());
/// assert_eq!(editor.save_journal(&rewritten), Err(JournalError::OtherBytes));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum JournalError {
    /// The editor keeps no journal ([`DocumentEditor::keep_journal`]).
    ///
    /// Remedy: ask for one with `DocumentEditor::keep_journal` before the
    /// edits.
    NotKept,
    /// An operation has begun and not ended.
    ///
    /// Remedy: end the operation that was begun (`DocumentEditor::operation`),
    /// then write the journal.
    Unfinished,
    /// The journal is not one of these bytes. To write: they are neither what the editor's
    /// document was opened from nor an update of it. To read: they are not the ones the
    /// journal was written for.
    ///
    /// Remedy: give the bytes of the document that the journal was written for.
    OtherBytes,
    /// It would write what came out of an encrypted document in the clear, beside a
    /// document that is not encrypted, or was not opened with its password.
    ///
    /// Remedy: encrypt the journal's document too, or decrypt the document it
    /// is of and begin again.
    WouldDecrypt,
    /// It is encrypted, and the document has not been opened with its password; or it was
    /// written of a document that had not been, and this one is.
    ///
    /// Remedy: authenticate the document as it was when the journal was
    /// written, then read it.
    Locked,
    /// It is no journal.
    ///
    /// Remedy: give what `DocumentEditor::save_journal` wrote.
    NotAJournal,
    /// It is one of another version, this one.
    ///
    /// Remedy: read the journal with the version of the engine that wrote it.
    Version(u8),
    /// It is not whole, or not as it was written.
    ///
    /// Remedy: get a whole copy of the journal. The document it is of is as it
    /// was.
    Damaged,
    /// It holds more than is read of one: an object larger than one of a document may be,
    /// or more objects than [`limits::MAX_JOURNAL_STRUCTURE`] lets it come to.
    ///
    /// Remedy: keep less of what was undone with
    /// `DocumentEditor::limit_journal`, or save the document and begin a new
    /// journal.
    TooLarge,
    /// The bytes of the document, which is streamed, cannot all be had from its source.
    ///
    /// Remedy: fetch the ranges that the source was asked for, and ask again.
    SourceUnavailable,
}

impl std::fmt::Display for JournalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            JournalError::NotKept => "the editor keeps no journal",
            JournalError::Unfinished => "an operation has begun and not ended",
            JournalError::OtherBytes => {
                "the journal belongs to other bytes: the file that was opened, or an update of it"
            }
            JournalError::WouldDecrypt => {
                "the journal would hold what came out of an encrypted document in the clear"
            }
            JournalError::Locked => {
                "the journal was written of its document unlocked, and that is locked, or the \
                 other way round"
            }
            JournalError::NotAJournal => "this is no journal",
            JournalError::Version(version) => {
                return write!(
                    f,
                    "this is a journal of version {version}, which is not read here"
                )
            }
            JournalError::Damaged => "the journal is damaged",
            JournalError::TooLarge => "the journal holds more than is read of one",
            JournalError::SourceUnavailable => "the document cannot be read whole",
        })
    }
}

impl std::error::Error for JournalError {}

/// The bytes a journal belongs to, and what of them its editor was over.
struct Whereof {
    /// How many there are, and their digest.
    length: u64,
    digest: [u8; 32],
    /// How many of the first of them are the file the editor was over.
    front: u64,
    /// One more than what that file left out of a longer one, and nothing where it did not.
    left_out: u64,
}

impl Whereof {
    /// The head of the file, but for the digest at its end.
    fn head(&self, is_sealed: bool) -> Vec<u8> {
        let mut head = Vec::with_capacity(HEAD);
        head.extend_from_slice(MARK);
        head.push(u8::from(is_sealed));
        head.extend_from_slice(&self.length.to_be_bytes());
        head.extend_from_slice(&self.digest);
        head.extend_from_slice(&self.front.to_be_bytes());
        head.extend_from_slice(&self.left_out.to_be_bytes());
        head
    }
}

/// The two keys a journal is sealed with, both of the document's own.
struct Seal {
    /// What the states are encrypted under.
    key: [u8; 32],
    /// What the digest is made with.
    mark: [u8; 32],
}

impl Seal {
    fn of(key: &FileKey) -> Self {
        let derived = |of: &[u8]| hmac_sha256(key.key(), &[b"tinker-journal", of]);
        Seal {
            key: derived(b"states"),
            mark: derived(b"digest"),
        }
    }
}

/// The digest of a journal, which with a seal nobody makes who has not the document's key.
fn digest_of(head: &[u8], states: &[u8], seal: Option<&Seal>) -> [u8; 32] {
    if let Some(seal) = seal {
        return hmac_sha256(&seal.mark, &[head, states]);
    }
    let mut digest = Sha256::new();
    digest.update(head);
    digest.update(states);
    digest.finish()
}

/// The vector the states are encrypted from.
fn vector(digest: &[u8; 32]) -> [u8; 16] {
    std::array::from_fn(|at| digest[at])
}

/// The file of `states`, which are of `whereof`.
fn sealed(
    whereof: &Whereof,
    states: Vec<u8>,
    seal: Option<&Seal>,
) -> Result<Vec<u8>, JournalError> {
    let mut file = whereof.head(seal.is_some());
    let digest = digest_of(&file, &states, seal);
    file.extend_from_slice(&digest);
    match seal {
        None => file.extend_from_slice(&states),
        Some(seal) => {
            let sealed = aes::cbc_encrypt_with_iv_prefix(&seal.key, &vector(&digest), &states);
            let sealed = sealed.ok_or(JournalError::Damaged)?;
            // The vector it begins with is in the head.
            file.extend_from_slice(sealed.get(16..).unwrap_or_default());
        }
    }
    Ok(file)
}

/// The states in `file` with what they are of, where it is the journal of `document`.
fn unsealed(document: &CosDocument, file: &[u8]) -> Result<(Whereof, Vec<u8>), JournalError> {
    let (version, mark) = MARK.split_last().ok_or(JournalError::NotAJournal)?;
    let rest = file.strip_prefix(mark).ok_or(JournalError::NotAJournal)?;
    match rest.first() {
        None => return Err(JournalError::Damaged),
        Some(other) if other != version => return Err(JournalError::Version(*other)),
        Some(_) => {}
    }
    let (head, states) = file.split_at_checked(HEAD).ok_or(JournalError::Damaged)?;
    let (head, digest) = head.split_at(HEAD - 32);
    let mut fields = Reader::new(document, head.get(MARK.len()..).unwrap_or_default());
    let is_sealed = fields.flag()?;
    let whereof = Whereof {
        length: fields.long()?,
        digest: fields.array()?,
        front: fields.long()?,
        left_out: fields.long()?,
    };
    let bytes = document.bytes();
    if whereof.length != bytes.len() as u64 || whereof.digest != sha256(bytes) {
        return Err(JournalError::OtherBytes);
    }
    let (seal, states) = match (is_sealed, document.file_key()) {
        (false, None) => (None, states.to_vec()),
        (true, None) | (false, Some(_)) => return Err(JournalError::Locked),
        (true, Some(key)) => {
            let seal = Seal::of(&key);
            let from = [digest.get(..16).unwrap_or_default(), states].concat();
            let (states, notes) = aes::cbc_decrypt_with_iv_prefix(&seal.key, &from);
            if !notes.is_empty() {
                return Err(JournalError::Damaged);
            }
            (Some(seal), states)
        }
    };
    if !constant_time_eq(&digest_of(head, &states, seal.as_ref()), digest) {
        return Err(JournalError::Damaged);
    }
    Ok((whereof, states))
}

/// What a state is made of, as a journal's file has it.
pub(in crate::edit) trait Stored: Sized {
    /// Writes this, and refuses what [`Stored::read`] would.
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError>;

    /// Reads what [`Stored::write`] wrote.
    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError>;
}

/// What may yet be made of a journal's file beside the bytes in it. The one who writes it
/// counts as the one who reads it does, so that whatever is written is read.
struct Room(usize);

impl Room {
    /// Takes `bytes` for `count` things each.
    fn take(&mut self, count: usize, bytes: usize) -> Result<(), JournalError> {
        let taken = count.checked_mul(bytes);
        let left = taken.and_then(|taken| self.0.checked_sub(taken));
        self.0 = left.ok_or(JournalError::TooLarge)?;
        Ok(())
    }

    /// Takes the nodes of a map to `V` that lead to `number` and not to the one before it.
    fn take_nodes<V>(&mut self, before: Option<u32>, number: u32) -> Result<(), JournalError> {
        let parts = |before: u32| (u32::BITS - (before ^ number).leading_zeros()).div_ceil(4);
        // The numbers under one leaf differ in their lowest four bits alone.
        let nodes = before.map_or(u32::BITS / 4, |before| parts(before).saturating_sub(1));
        self.take(nodes as usize, Shared::<V>::NODE)
    }
}

/// What a name takes in the table of the document it is of.
const NAME: usize = 96;

/// Writes the states of an editor.
pub(in crate::edit) struct Writer<'a> {
    out: Vec<u8>,
    document: &'a CosDocument,
    /// The number of each name that is in the file.
    names: HashMap<Name, u64>,
    /// The number of each value that is, by where it is held.
    held: HashMap<*const (), u64>,
    room: Room,
}

impl<'a> Writer<'a> {
    fn new(document: &'a CosDocument) -> Self {
        Writer {
            out: Vec::new(),
            document,
            names: HashMap::new(),
            held: HashMap::new(),
            room: Room(limits::MAX_JOURNAL_STRUCTURE),
        }
    }

    pub(in crate::edit) fn byte(&mut self, byte: u8) {
        self.out.push(byte);
    }

    pub(in crate::edit) fn flag(&mut self, flag: bool) {
        self.byte(u8::from(flag));
    }

    pub(in crate::edit) fn bytes(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    pub(in crate::edit) fn number(&mut self, mut number: u64) {
        while number >= 0x80 {
            self.byte(0x80 | (number & 0x7f) as u8);
            number >>= 7;
        }
        self.byte(number as u8);
    }

    /// Writes `real`, or zero where it is no number, as a save does.
    pub(in crate::edit) fn real(&mut self, real: f64) {
        let real = if real.is_finite() { real } else { 0.0 };
        self.bytes(&real.to_bits().to_be_bytes());
    }

    /// Says that `count` things follow, each of `size` bytes when it is read.
    fn count(&mut self, count: usize, size: usize) -> Result<(), JournalError> {
        self.room.take(count, size)?;
        self.number(count as u64);
        Ok(())
    }

    fn data(&mut self, data: &[u8]) {
        self.number(data.len() as u64);
        self.bytes(data);
    }

    fn name(&mut self, name: Name) -> Result<(), JournalError> {
        let next = self.names.len() as u64;
        match self.names.entry(name) {
            Slot::Occupied(known) => {
                let known = *known.get();
                self.number(known);
            }
            Slot::Vacant(unknown) => {
                unknown.insert(next);
                self.number(next);
                // A save writes one that is of no name in this document so.
                let bytes = self.document.name_bytes(name).unwrap_or_default();
                if bytes.len() > limits::MAX_NAME_LEN {
                    return Err(JournalError::TooLarge);
                }
                self.room.take(1, NAME)?;
                self.data(&bytes);
            }
        }
        Ok(())
    }

    fn dict(&mut self, dict: &Dict, depth: u32) -> Result<(), JournalError> {
        if dict.len() > limits::MAX_DICT_ENTRIES {
            return Err(JournalError::TooLarge);
        }
        self.count(dict.len(), size_of::<(Name, Object)>())?;
        for (key, value) in dict.iter() {
            self.name(*key)?;
            self.object(value, depth + 1)?;
        }
        Ok(())
    }

    fn object(&mut self, object: &Object, depth: u32) -> Result<(), JournalError> {
        match object {
            // A save writes what is deeper as null, and a stream that has no data as what it
            // says of it.
            _ if depth > limits::MAX_NEST_DEPTH => self.byte(NULL),
            Object::Null => self.byte(NULL),
            Object::Bool(false) => self.byte(FALSE),
            Object::Bool(true) => self.byte(TRUE),
            Object::Int(int) => {
                self.byte(INT);
                // One close to zero on either side is a small number.
                self.number((int << 1 ^ int >> 63) as u64);
            }
            Object::Real(real) => {
                self.byte(REAL);
                self.real(*real);
            }
            Object::String(string) => {
                self.byte(if string.hex { HEX } else { STRING });
                self.data(&string.bytes);
            }
            Object::Name(name) => {
                self.byte(NAMED);
                self.name(*name)?;
            }
            Object::Ref(r) => {
                self.byte(REF);
                r.write(self)?;
            }
            Object::Array(items) => {
                self.byte(ARRAY);
                if items.len() > limits::MAX_ARRAY_LEN {
                    return Err(JournalError::TooLarge);
                }
                self.count(items.len(), size_of::<Object>())?;
                for item in items {
                    self.object(item, depth + 1)?;
                }
            }
            Object::Dict(dict) => {
                self.byte(DICT);
                self.dict(dict, depth)?;
            }
            Object::Stream(stream) => {
                self.byte(DICT);
                self.dict(&stream.dict, depth)?;
            }
        }
        Ok(())
    }

    /// Writes what `is` holds that `was` does not.
    pub(in crate::edit) fn changes<V: Part + Stored>(
        &mut self,
        was: &Shared<V>,
        is: &Shared<V>,
    ) -> Result<(), JournalError> {
        let mut changed = Vec::new();
        was.differ(is, |number, _, is| changed.push((number, is)));
        self.number(changed.len() as u64);
        let mut before = None;
        for (number, is) in changed {
            self.room.take_nodes::<V>(before, number)?;
            before = Some(number);
            self.number(u64::from(number));
            self.flag(is.is_some());
            if let Some(is) = is {
                is.write(self)?;
            }
        }
        Ok(())
    }

    /// Writes what `is` is, where it is not what `was` is.
    pub(in crate::edit) fn change<V: Part + Stored>(
        &mut self,
        was: &V,
        is: &V,
    ) -> Result<(), JournalError> {
        let is_other = !is.is_same(was);
        self.flag(is_other);
        match is_other {
            true => is.write(self),
            false => Ok(()),
        }
    }
}

/// Reads the states of an editor.
pub(in crate::edit) struct Reader<'a> {
    rest: &'a [u8],
    document: &'a CosDocument,
    names: Vec<Name>,
    held: Vec<Arc<dyn Any + Send + Sync>>,
    room: Room,
}

impl<'a> Reader<'a> {
    fn new(document: &'a CosDocument, rest: &'a [u8]) -> Self {
        Reader {
            rest,
            document,
            names: Vec::new(),
            held: Vec::new(),
            room: Room(limits::MAX_JOURNAL_STRUCTURE),
        }
    }

    pub(in crate::edit) fn bytes(&mut self, count: usize) -> Result<&'a [u8], JournalError> {
        let (bytes, rest) = self
            .rest
            .split_at_checked(count)
            .ok_or(JournalError::Damaged)?;
        self.rest = rest;
        Ok(bytes)
    }

    pub(in crate::edit) fn array<const N: usize>(&mut self) -> Result<[u8; N], JournalError> {
        let bytes = self.bytes(N)?;
        bytes.try_into().map_err(|_| JournalError::Damaged)
    }

    pub(in crate::edit) fn byte(&mut self) -> Result<u8, JournalError> {
        let [byte] = self.array()?;
        Ok(byte)
    }

    pub(in crate::edit) fn flag(&mut self) -> Result<bool, JournalError> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(JournalError::Damaged),
        }
    }

    fn long(&mut self) -> Result<u64, JournalError> {
        self.array().map(u64::from_be_bytes)
    }

    pub(in crate::edit) fn number(&mut self) -> Result<u64, JournalError> {
        let mut number = 0u64;
        for shift in (0..u64::BITS).step_by(7) {
            let byte = self.byte()?;
            let bits = u64::from(byte & 0x7f);
            if bits << shift >> shift != bits {
                break;
            }
            number |= bits << shift;
            if byte < 0x80 {
                return Ok(number);
            }
        }
        Err(JournalError::Damaged)
    }

    pub(in crate::edit) fn real(&mut self) -> Result<f64, JournalError> {
        let real = f64::from_bits(self.long()?);
        real.is_finite()
            .then_some(real)
            .ok_or(JournalError::Damaged)
    }

    /// How many things follow. There is a byte of each at least.
    fn length(&mut self) -> Result<usize, JournalError> {
        let count = usize::try_from(self.number()?).ok();
        let count = count.filter(|count| *count <= self.rest.len());
        count.ok_or(JournalError::Damaged)
    }

    /// How many things follow, `most` of them at most and each of `size` bytes in memory.
    fn count(&mut self, most: usize, size: usize) -> Result<usize, JournalError> {
        let count = self.length()?;
        if count > most {
            return Err(JournalError::TooLarge);
        }
        self.room.take(count, size)?;
        Ok(count)
    }

    fn data(&mut self) -> Result<&'a [u8], JournalError> {
        let length = self.length()?;
        self.bytes(length)
    }

    fn name(&mut self) -> Result<Name, JournalError> {
        let number = usize::try_from(self.number()?).map_err(|_| JournalError::Damaged)?;
        if let Some(name) = self.names.get(number) {
            return Ok(*name);
        }
        if number != self.names.len() {
            return Err(JournalError::Damaged);
        }
        let bytes = self.data()?;
        if bytes.len() > limits::MAX_NAME_LEN {
            return Err(JournalError::TooLarge);
        }
        self.room.take(1, NAME)?;
        let name = self.document.intern(bytes);
        self.names.push(name);
        Ok(name)
    }

    fn dict(&mut self, depth: u32) -> Result<Dict, JournalError> {
        let count = self.count(limits::MAX_DICT_ENTRIES, size_of::<(Name, Object)>())?;
        let mut dict = Dict::with_capacity(count);
        for _ in 0..count {
            let key = self.name()?;
            let value = self.object(depth + 1)?;
            if dict.insert(key, value) {
                return Err(JournalError::Damaged);
            }
        }
        Ok(dict)
    }

    fn object(&mut self, depth: u32) -> Result<Object, JournalError> {
        let kind = self.byte()?;
        if depth > limits::MAX_NEST_DEPTH && kind != NULL {
            return Err(JournalError::Damaged);
        }
        Ok(match kind {
            NULL => Object::Null,
            FALSE => Object::Bool(false),
            TRUE => Object::Bool(true),
            INT => {
                let number = self.number()?;
                Object::Int((number >> 1) as i64 ^ -((number & 1) as i64))
            }
            REAL => Object::Real(self.real()?),
            STRING => Object::String(PdfString::literal(self.data()?.to_vec())),
            HEX => Object::String(PdfString::hex(self.data()?.to_vec())),
            NAMED => Object::Name(self.name()?),
            REF => Object::Ref(ObjRef::read(self)?),
            ARRAY => {
                let count = self.count(limits::MAX_ARRAY_LEN, size_of::<Object>())?;
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(self.object(depth + 1)?);
                }
                Object::Array(items)
            }
            DICT => Object::Dict(self.dict(depth)?),
            _ => return Err(JournalError::Damaged),
        })
    }

    /// Makes `map` what [`Writer::changes`] was given it to be.
    pub(in crate::edit) fn changes<V: Part + Stored>(
        &mut self,
        map: &mut Shared<V>,
    ) -> Result<(), JournalError> {
        self.each_change(|_, number, is| match is {
            Some(is) => {
                map.insert(number, is);
                Ok(())
            }
            None => map.remove(&number).map(drop).ok_or(JournalError::Damaged),
        })
    }

    /// Hands `take` each number that [`Writer::changes`] wrote, with what is held for it.
    pub(in crate::edit) fn each_change<V: Stored>(
        &mut self,
        mut take: impl FnMut(&mut Self, u32, Option<V>) -> Result<(), JournalError>,
    ) -> Result<(), JournalError> {
        let mut before = None;
        for _ in 0..self.length()? {
            let number = u32::read(self)?;
            if before.is_some_and(|before| before >= number) {
                return Err(JournalError::Damaged);
            }
            self.room.take_nodes::<V>(before, number)?;
            before = Some(number);
            let is = match self.flag()? {
                true => Some(V::read(self)?),
                false => None,
            };
            take(self, number, is)?;
        }
        Ok(())
    }

    /// Makes `value` what [`Writer::change`] was given it to be.
    pub(in crate::edit) fn change<V: Stored>(&mut self, value: &mut V) -> Result<(), JournalError> {
        if self.flag()? {
            *value = V::read(self)?;
        }
        Ok(())
    }
}

// What an object is.
const NULL: u8 = 0;
const FALSE: u8 = 1;
const TRUE: u8 = 2;
const INT: u8 = 3;
const REAL: u8 = 4;
const STRING: u8 = 5;
const HEX: u8 = 6;
const NAMED: u8 = 7;
const REF: u8 = 8;
const ARRAY: u8 = 9;
const DICT: u8 = 10;

impl Stored for () {
    fn write(&self, _: &mut Writer<'_>) -> Result<(), JournalError> {
        Ok(())
    }

    fn read(_: &mut Reader<'_>) -> Result<Self, JournalError> {
        Ok(())
    }
}

impl Stored for u32 {
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        out.number(u64::from(*self));
        Ok(())
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError> {
        u32::try_from(from.number()?).map_err(|_| JournalError::Damaged)
    }
}

impl Stored for ObjRef {
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        out.number(u64::from(self.num));
        out.number(u64::from(self.gen));
        Ok(())
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError> {
        let num = u32::read(from)?;
        let gen = u16::try_from(from.number()?).map_err(|_| JournalError::Damaged)?;
        Ok(ObjRef::new(num, gen))
    }
}

impl<T: Stored> Stored for Vec<T> {
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        out.count(self.len(), size_of::<T>())?;
        self.iter().try_for_each(|item| item.write(out))
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError> {
        let count = from.count(usize::MAX, size_of::<T>())?;
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            items.push(T::read(from)?);
        }
        Ok(items)
    }
}

impl<T: Stored> Stored for Option<T> {
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        out.flag(self.is_some());
        self.as_ref().map_or(Ok(()), |held| held.write(out))
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError> {
        match from.flag()? {
            true => T::read(from).map(Some),
            false => Ok(None),
        }
    }
}

impl<T: Stored + Any + Send + Sync> Stored for Arc<T> {
    /// A value that is in the file already is told by which it was, counted from one.
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        let place = Arc::as_ptr(self).cast::<()>();
        if let Some(known) = out.held.get(&place) {
            let known = *known;
            out.number(known);
            return Ok(());
        }
        out.number(0);
        out.room.take(1, COUNTS + size_of::<T>())?;
        (**self).write(out)?;
        let next = out.held.len() as u64 + 1;
        out.held.insert(place, next);
        Ok(())
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError> {
        let known = usize::try_from(from.number()?).map_err(|_| JournalError::Damaged)?;
        if let Some(known) = known.checked_sub(1) {
            let known = from.held.get(known).ok_or(JournalError::Damaged)?;
            let known = Arc::clone(known).downcast::<T>();
            return known.map_err(|_| JournalError::Damaged);
        }
        from.room.take(1, COUNTS + size_of::<T>())?;
        let read = Arc::new(T::read(from)?);
        from.held.push(Arc::<T>::clone(&read));
        Ok(read)
    }
}

impl Stored for Dict {
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        out.dict(self, 0)
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError> {
        from.dict(0)
    }
}

impl Stored for Written {
    fn write(&self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        match self {
            Written::Object(object) => {
                out.flag(false);
                out.object(object, 0)
            }
            Written::Stream(stream) => {
                out.flag(true);
                stream.dict.write(out)?;
                out.data(&stream.data);
                Ok(())
            }
        }
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, JournalError> {
        if !from.flag()? {
            return from.object(0).map(Written::Object);
        }
        let dict = Dict::read(from)?;
        let data = from.data()?.to_vec();
        Ok(Written::Stream(StreamData { dict, data }))
    }
}

impl EditCheckpoint {
    /// Writes what this state has that `was` has not. Which maps ([`crate::GraftMap`]) the
    /// objects of other documents came by is the session's own, and is not in it.
    fn write_after(&self, was: &Self, out: &mut Writer<'_>) -> Result<(), JournalError> {
        let EditCheckpoint {
            overlay,
            deleted,
            next,
            page_order,
            removed_pages,
            sheds_loose,
            trailer,
            encrypted_source,
            copies,
            grafted: _,
            drawings,
        } = self;
        out.changes(was.overlay.map(), overlay.map())?;
        out.changes(was.deleted.map(), deleted.map())?;
        next.write(out)?;
        out.change(&was.page_order, page_order)?;
        out.changes(was.removed_pages.map(), removed_pages.map())?;
        out.flag(*sheds_loose);
        out.change(&was.trailer, trailer)?;
        out.flag(*encrypted_source);
        out.changes(&was.copies, copies)?;
        drawings.write_after(&was.drawings, out)
    }

    /// Makes this state what [`EditCheckpoint::write_after`] was called on. The numbers it
    /// hands out are past every one the document uses, as an editor's are.
    fn read_after(&mut self, from: &mut Reader<'_>) -> Result<(), JournalError> {
        from.changes(self.overlay.map_mut())?;
        from.changes(self.deleted.map_mut())?;
        self.next = u32::read(from)?;
        if self.next < from.document.unused_number() {
            return Err(JournalError::Damaged);
        }
        from.change(&mut self.page_order)?;
        from.changes(self.removed_pages.map_mut())?;
        self.sheds_loose = from.flag()?;
        from.change(&mut self.trailer)?;
        self.encrypted_source = from.flag()?;
        from.changes(&mut self.copies)?;
        self.drawings.read_after(from)
    }
}

/// The states of a journal, the first of them first, from the one that all of them were
/// made of to the last that is undone.
impl Kept {
    /// Writes them, where the editor is in `now`, over a document that begins as `opened`
    /// does.
    fn write(
        &self,
        opened: &EditCheckpoint,
        now: &EditCheckpoint,
        out: &mut Writer<'_>,
    ) -> Result<(), JournalError> {
        let stand = self.done.iter().map(|entry| (&*entry.name, &entry.state));
        // Each that stands has the state before it, and each that is undone the one after.
        let (names, before): (Vec<&str>, Vec<&EditCheckpoint>) = stand.unzip();
        let undone = self.undone.iter().rev();
        let after = undone.clone().map(|entry| &entry.state);
        let states: Vec<&EditCheckpoint> = before.into_iter().chain([now]).chain(after).collect();
        let names = names.into_iter().chain(undone.map(|entry| &*entry.name));

        out.number(self.forgotten);
        out.count(self.done.len(), size_of::<Entry>())?;
        out.count(self.undone.len(), size_of::<Entry>())?;
        let mut was = opened;
        let mut states = states.into_iter();
        if let Some(first) = states.next() {
            first.write_after(was, out)?;
            was = first;
        }
        for (name, state) in names.zip(states) {
            out.data(name.as_bytes());
            state.write_after(was, out)?;
            was = state;
        }
        Ok(())
    }

    /// Reads what [`Kept::write`] wrote, with the state the editor is in.
    fn read(
        opened: EditCheckpoint,
        from: &mut Reader<'_>,
    ) -> Result<(Self, EditCheckpoint), JournalError> {
        let mut kept = Kept::new();
        kept.forgotten = from.number()?;
        let done = from.count(usize::MAX, size_of::<Entry>())?;
        let undone = from.count(usize::MAX, size_of::<Entry>())?;
        let mut state = opened;
        state.read_after(from)?;
        for _ in 0..done {
            let name = operation_name(from)?;
            let before = state.clone();
            state.read_after(from)?;
            kept.done.push_back(Entry::new(name.into(), before, &state));
        }
        let now = state.clone();
        for _ in 0..undone {
            let name = operation_name(from)?;
            let before = state.clone();
            state.read_after(from)?;
            kept.undone
                .push_front(Entry::new(name.into(), state.clone(), &before));
        }
        if !from.rest.is_empty() {
            return Err(JournalError::Damaged);
        }
        let entries = kept.done.iter().chain(&kept.undone);
        kept.held = entries.map(|entry| entry.weight).sum();
        // One that was let hold more than is usual is not to lose any of it here.
        kept.most = kept.most.max(kept.held);
        Ok((kept, now))
    }

    /// Whether a file of it, where the editor is in `now`, would have in the clear what
    /// came out of an encrypted document, beside a `document` that nobody asks a password of.
    fn would_decrypt(&self, now: &EditCheckpoint, document: &CosDocument) -> bool {
        let entries = self.done.iter().chain(&self.undone);
        let mut states = entries.map(|entry| &entry.state).chain([now]);
        document.file_key().is_none() && states.any(|state| state.encrypted_source)
    }
}

fn operation_name(from: &mut Reader<'_>) -> Result<String, JournalError> {
    let name = from.data()?;
    if name.len() > limits::MAX_OPERATION_NAME {
        return Err(JournalError::Damaged);
    }
    String::from_utf8(name.to_vec()).map_err(|_| JournalError::Damaged)
}

impl DocumentEditor {
    /// The journal this editor keeps as a file, to be kept beside `file`: where the editor
    /// stands, and all it can undo and do again. [`DocumentEditor::resume`] goes on from
    /// it, once `file` is opened again.
    ///
    /// `file` is what this editor's document was opened from, or an update of that which
    /// it saved ([`crate::WriteMode::Incremental`]), signed or not: the journal belongs to
    /// those bytes, and is read beside no others. What is edited after that update was
    /// saved is in the journal all the same.
    ///
    /// **It holds what was taken out of the document**, as any of its states does, whether
    /// it was deleted, sanitised or redacted: it goes with the file only to whoever may have
    /// that. It is encrypted where the document is and was opened with its password, under
    /// the document's own key, and is in the clear otherwise.
    ///
    /// The same journal beside the same bytes is the same file.
    ///
    /// A program that is closed and opened again goes on where it was:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, WriteMode, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// editor.keep_journal();
    /// editor.delete_page(1);
    /// let options = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// let file = editor.save(&options);
    /// let journal = editor.save_journal(&file)?;
    ///
    /// let document = Arc::new(CosDocument::open(file)?);
    /// let mut editor = DocumentEditor::resume(document, &journal)?;
    /// assert_eq!(editor.page_count(), 1);
    /// assert_eq!(editor.undo().as_deref(), Some("delete_page"));
    /// assert_eq!(editor.page_count(), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`JournalError::NotKept`] and [`JournalError::Unfinished`], where there is no journal
    /// or an operation has not ended; [`JournalError::OtherBytes`] for a `file` that is
    /// neither, a rewrite of the document say; [`JournalError::WouldDecrypt`] where it would
    /// be in the clear and has what came out of an encrypted document, in the state the
    /// document is in or in any other; [`JournalError::TooLarge`]; and
    /// [`JournalError::SourceUnavailable`].
    pub fn save_journal(&self, file: &[u8]) -> Result<Vec<u8>, JournalError> {
        self.doc
            .hold_whole()
            .map_err(|_| JournalError::SourceUnavailable)?;
        let front = self.doc.bytes();
        if !file.starts_with(front) {
            return Err(JournalError::OtherBytes);
        }
        let states = self.journal_states()?;
        let whereof = Whereof {
            length: file.len() as u64,
            digest: sha256(file),
            front: front.len() as u64,
            left_out: self.left_out.map_or(0, |bytes| bytes.saturating_add(1)),
        };
        let seal = self.doc.file_key().map(|key| Seal::of(&key));
        sealed(&whereof, states, seal.as_ref())
    }

    /// The states [`DocumentEditor::save_journal`] writes, without what says whose they are.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is: for the tests and the fuzz
    /// target that damage them.
    #[doc(hidden)]
    pub fn journal_states(&self) -> Result<Vec<u8>, JournalError> {
        let journal = self.journal.as_ref().ok_or(JournalError::NotKept)?;
        if journal.is_within() {
            return Err(JournalError::Unfinished);
        }
        let (kept, now) = journal.as_settled(self.checkpoint());
        if kept.would_decrypt(&now, &self.doc) {
            return Err(JournalError::WouldDecrypt);
        }
        let opened = DocumentEditor::new(Arc::clone(&self.doc)).checkpoint();
        let mut out = Writer::new(&self.doc);
        kept.write(&opened, &now, &mut out)?;
        Ok(out.out)
    }

    /// The editor whose journal `journal` is, over `document`, the bytes it was written for:
    /// it stands where that stood, and undoes and does again what that would have.
    ///
    /// The document it edits is the file the first one was opened over, whatever update of it
    /// `document` is: an update that it saves is one of that file, with every edit since, as
    /// the first editor's would be.
    ///
    /// # Errors
    /// [`JournalError::OtherBytes`] for any other document; [`JournalError::Locked`] where
    /// the journal is encrypted and `document` has not been opened with its password;
    /// [`JournalError::NotAJournal`], [`JournalError::Version`], [`JournalError::Damaged`]
    /// and [`JournalError::TooLarge`] for one that is not read; and
    /// [`JournalError::SourceUnavailable`].
    pub fn resume(
        document: Arc<CosDocument>,
        journal: &[u8],
    ) -> Result<DocumentEditor, JournalError> {
        document
            .hold_whole()
            .map_err(|_| JournalError::SourceUnavailable)?;
        let (whereof, states) = unsealed(&document, journal)?;
        let document = match whereof.length.checked_sub(whereof.front) {
            None => return Err(JournalError::Damaged),
            Some(0) => document,
            Some(_) => {
                let front = document.front(whereof.front);
                Arc::new(front.map_err(|_| JournalError::Damaged)?)
            }
        };
        let mut editor = DocumentEditor::resume_from(document, &states)?;
        editor.left_out = whereof.left_out.checked_sub(1);
        Ok(editor)
    }

    /// [`DocumentEditor::resume`], of `states` that [`DocumentEditor::journal_states`] gave
    /// over the file `document` itself.
    #[doc(hidden)]
    pub fn resume_from(
        document: Arc<CosDocument>,
        states: &[u8],
    ) -> Result<DocumentEditor, JournalError> {
        let mut editor = DocumentEditor::new(document);
        let opened = editor.checkpoint();
        let mut from = Reader::new(&editor.doc, states);
        let (kept, now) = Kept::read(opened, &mut from)?;
        // There is none that does.
        if kept.would_decrypt(&now, &editor.doc) {
            return Err(JournalError::Damaged);
        }
        editor.put_back(&now);
        editor.journal = Some(Box::new(kept));
        Ok(editor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened() -> Arc<CosDocument> {
        let file = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
            2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 9 9] >>\nendobj\n\
            3 0 obj\n<< /Type /Page /Parent 2 0 R /Resources << >> >>\nendobj\n\
            trailer\n<< /Root 1 0 R >>\n%%EOF\n";
        Arc::new(CosDocument::open(file.to_vec()).expect("it opens"))
    }

    /// What a journal comes to is counted by the one who writes it as by the one who reads
    /// it, so that whatever is written is read; and one that comes to more is refused.
    #[test]
    fn a_journal_is_counted_alike_as_it_is_written_and_read() {
        let mut editor = DocumentEditor::new(opened());
        editor.keep_journal();
        let _ = editor.set_title("A title");
        let mut annotation = Dict::new();
        for (key, value) in [
            (&b"Subtype"[..], Object::Name(editor.intern(b"Square"))),
            (
                b"Rect",
                Object::Array([1, 1, 8, 8].map(Object::Int).to_vec()),
            ),
            (b"C", Object::Array(vec![Object::Real(0.5)])),
        ] {
            annotation.insert(editor.intern(key), value);
        }
        let added = editor.add_annotation(0, annotation).expect("a square");
        assert!(editor.insert_page(1, 9.0, 9.0).is_some());
        assert!(editor.delete_page(0));
        let far = ObjRef::new(1 << 22, 0);
        let (dict, data) = (Dict::new(), vec![7; 100]);
        editor.put_stream(far, StreamData { dict, data });
        editor.delete(added);
        assert!(editor.undo().is_some());

        let journal = editor.journal.as_ref().expect("it keeps one");
        let (kept, now) = journal.as_settled(editor.checkpoint());
        let opened = DocumentEditor::new(Arc::clone(&editor.doc)).checkpoint();
        let mut out = Writer::new(&editor.doc);
        kept.write(&opened, &now, &mut out).expect("it is written");
        let read = |room: usize| {
            let mut from = Reader {
                room: Room(room),
                ..Reader::new(&editor.doc, &out.out)
            };
            let read = Kept::read(opened.clone(), &mut from).map(|(kept, _)| kept);
            (read.map(|kept| kept.done.len()), from.room.0)
        };
        let most = limits::MAX_JOURNAL_STRUCTURE;
        assert_eq!(read(most), (Ok(5), out.room.0));
        let taken = most - out.room.0;
        assert_eq!(read(taken), (Ok(5), 0));
        assert_eq!(read(taken - 1).0, Err(JournalError::TooLarge));
    }

    /// Every number there is comes back, and what is no number is none.
    #[test]
    fn numbers_are_read_as_they_are_written() {
        let document = opened();
        let mut out = Writer::new(&document);
        let numbers = [0, 1, 127, 128, 1 << 35, u64::MAX - 1, u64::MAX];
        let ints = [0, 1, -1, 63, -64, 64, i64::MAX, i64::MIN];
        for number in numbers {
            out.number(number);
        }
        for int in ints {
            out.object(&Object::Int(int), 0).expect("it is written");
        }
        out.real(-0.5);
        out.real(f64::NAN);
        let mut from = Reader::new(&document, &out.out);
        for number in numbers {
            assert_eq!(from.number(), Ok(number));
        }
        for int in ints {
            assert_eq!(from.object(0), Ok(Object::Int(int)));
        }
        assert_eq!((from.real(), from.real()), (Ok(-0.5), Ok(0.0)));
        assert!(from.rest.is_empty());

        // One of more than sixty-four bits, one that does not end, and one that is not there.
        for bytes in [&[0xff; 10][..], &[0x80; 11], &[0x80], &[]] {
            let read = Reader::new(&document, bytes).number();
            assert_eq!(read, Err(JournalError::Damaged));
        }
        let infinite = f64::INFINITY.to_bits().to_be_bytes();
        let read = Reader::new(&document, &infinite).real();
        assert_eq!(read, Err(JournalError::Damaged));
    }
}
